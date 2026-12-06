//! 影の履歴: エディタコンポーネントのテキストに起きた編集を、Core の履歴（[`EditHistory`]）に記録する。
//!
//! 元に戻す・やり直すは、まだエディタコンポーネント（上流）の履歴で動かしている。Core の履歴に切り替える前に、
//! 記録だけを並べて走らせ、上流の履歴と食い違わないか（記録し損ねた編集がないか）を UI テストで突き合わせる
//! （`ui_tests/edit_history.rs`）。運用時も記録だけはする（元に戻すには使わない）。
//!
//! - **記録の口は 1 つ**: エディタコンポーネントの、範囲つきの変化の知らせ（`InputEditsEvent`）。zz が当てた編集も、
//!   エディタコンポーネントが直に書いた編集（打鍵・IME の確定・Backspace・改行・貼り付け・カット）も、ここから入る。
//!   知らせの編集ごとの範囲から、直前に持っていたテキストの写し（Rope の写しは安い）の範囲だけを切り出して
//!   パッチにする。1 つの知らせに複数の編集（複数のカーソル）があれば、当てた順（後ろの位置から）に並び、
//!   それぞれの編集の後のテキストが付いてくるので、前の編集の後のテキストから次の編集の前の文字列を切り出す。
//! - **大きな範囲は縮める**: IME の確定・ファイルの読み直し・すべて置換は、全文の範囲で知らせが来る。範囲が
//!   [`SHRINK_ABOVE`] より大きければ、前後のテキストの先頭と末尾の同じ所を削ってから記録する（[`diff_patch`]）。
//! - **段の区切り**: zz がテキストを変える頼み（`change_text`）1 回を 1 段にする（上流と同じ粒度）。変化の知らせは
//!   今の更新が終わってから届くので、区切りの開閉も後回しにして、知らせと同じ列に並べる
//!   （[`DocumentView::open_history_group_later`]）。区切りの外の編集（エディタコンポーネントが直に書いたもの）は、
//!   Core の打鍵の自動結合の規則でまとめる。
//! - **上流の Undo / Redo**: それで起きた変更も、ほかの編集と同じく新しい段として記録する（Emacs の undo と同じ形）。
//!   影の履歴は上流の履歴を真似ないので、上流の Undo を何度走らせても、影の履歴を全部戻せば最初のテキストに戻る。
//!   切り替えたら上流の Undo は走らないので、この扱いは要らなくなる（消すコードはない）。
//!
//! 打鍵 1 回あたりの仕事は編集の大きさに比例する: 範囲の分だけ Rope から写し、全文を比べない・全文を写さない。
//! 縮めるときだけ前後の Rope を比べるが、片方を写してから編集した Rope どうしは編集の外の塊を共有していて、
//! 中身を比べずに済む（比べるのはほぼ塊の数だけ）。

use gpui_kit::Context;
use gpui_kit::base::input::Rope;
use gpui_kit::component::input::InputEdit;
use zz_core::text::TextSource as _;
use zz_core::text::history::{EditHistory, TextPatch};

use super::DocumentView;
use crate::rope_text::{RopeText, diff_patch};

/// 知らせの範囲（置き換える前と後の長さの和）がこれより大きければ、前後のテキストを比べて縮めてから記録する。
///
/// 小さい範囲は、そのまま写しても数 KB（比べるより安い）。大きい範囲は全文のこともあり（IME の確定は 1 文字でも
/// 全文の範囲で来る）、そのまま写すと 10 MB のファイルで 1 文字確定するたびに 20 MB 写すことになる。比べるのは、
/// 共有している塊なら中身を見ずに済む
pub(super) const SHRINK_ABOVE: usize = 4 * 1024;

/// エディタコンポーネントのテキストに起きた編集を記録する係
pub(super) struct EditRecorder {
    history: EditHistory,
    /// 最後に届いた知らせの後のテキスト（次の知らせの、置き換える前の文字列を切り出す）
    last: Rope,
    /// 知らせの範囲が写しと合わず、写しとの差分で記録し直した回数（記録し損ねた編集がある印。テストでは 0）
    resynced: usize,
}

impl EditRecorder {
    /// `text` から始める
    pub(super) fn new(text: Rope) -> Self {
        Self {
            history: EditHistory::new(),
            last: text,
            resynced: 0,
        }
    }

    /// 変化の知らせ 1 つ（当てた順の編集と、それぞれの後のテキスト）を、1 回の編集として記録する
    pub(super) fn record(&mut self, edits: &[(InputEdit, Rope)]) {
        let _span = crate::telemetry::span("history.record");
        let mut before = self.last.clone();
        let mut patches = Vec::with_capacity(edits.len());
        for (edit, after) in edits {
            patches.extend(self.patch(&before, edit, after));
            before = after.clone();
        }
        self.history.record_edit(patches);
        self.last = before;
    }

    /// `before` に `edit` を当てて `after` になった編集のパッチ（何も変えていなければ `None`）
    fn patch(&mut self, before: &Rope, edit: &InputEdit, after: &Rope) -> Option<TextPatch> {
        let InputEdit {
            start_byte: start,
            old_end_byte: old_end,
            new_end_byte: new_end,
            ..
        } = *edit;
        let fits = start <= old_end
            && start <= new_end
            && old_end <= before.len()
            && new_end <= after.len()
            && before.len() - (old_end - start) == after.len() - (new_end - start);
        if !fits {
            return self.resync(before, after);
        }
        if (old_end - start) + (new_end - start) > SHRINK_ABOVE {
            return diff_patch(before, after);
        }
        let replacement = RopeText(after).slice(start..new_end);
        TextPatch::new(&RopeText(before), start..old_end, replacement)
            .ok()
            .or_else(|| self.resync(before, after))
    }

    /// 知らせの範囲が写しと合わない（前の知らせのあとに、知らせのない変更があった）。写しと今のテキストの差分を
    /// 1 つのパッチとして記録し、履歴をテキストと合わせ続ける
    fn resync(&mut self, before: &Rope, after: &Rope) -> Option<TextPatch> {
        self.resynced += 1;
        log::warn!("the edit history missed a change; recording the difference instead");
        diff_patch(before, after)
    }

    /// 明示の区切りを開く / 閉じる（[`DocumentView::open_history_group_later`] が、知らせのあとに呼ぶ）
    fn begin(&mut self) {
        self.history.begin();
    }

    fn commit(&mut self) {
        self.history.commit();
    }

    /// テストが突き合わせる、記録した履歴
    #[cfg(test)]
    pub(super) fn history(&self) -> &EditHistory {
        &self.history
    }

    /// テストが確かめる、記録し直した回数（記録し損ねた編集があれば 1 以上）
    #[cfg(test)]
    pub(super) fn resynced(&self) -> usize {
        self.resynced
    }
}

/// 影の履歴の段の区切り
impl DocumentView {
    /// 影の履歴の区切りを、今までに出た変化の知らせを記録したあとで開く。変化の知らせは今の更新が終わってから
    /// 届くので、すぐに開くと、前に出た知らせまで区切りに入る。後回しの仕事は知らせと同じ列に並ぶので、
    /// 開く・テキストを変える・閉じる（[`Self::close_history_group_later`]）の順に呼べば、その間の知らせだけが入る
    pub(super) fn open_history_group_later(cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |this, _| this.history.begin());
        });
    }

    /// 影の履歴の区切りを、今までに出た変化の知らせを記録したあとで閉じる（[`Self::open_history_group_later`]）
    pub(super) fn close_history_group_later(cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |this, _| this.history.commit());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::input::RopeExt as _;

    /// 編集（置き換える範囲と文字列）を当てた後のテキストと、その知らせ
    fn edited(text: &Rope, range: std::ops::Range<usize>, new: &str) -> (InputEdit, Rope) {
        let mut after = text.clone();
        after.replace(range.clone(), new);
        let edit = InputEdit {
            start_byte: range.start,
            old_end_byte: range.end,
            new_end_byte: range.start + new.len(),
            start_position: text.offset_to_point(range.start),
            old_end_position: text.offset_to_point(range.end),
            new_end_position: after.offset_to_point(range.start + new.len()),
        };
        (edit, after)
    }

    /// 記録した段を全部戻したテキスト
    fn undone(recorder: &EditRecorder) -> String {
        let mut history = recorder.history().clone();
        let mut text = recorder.last.to_string();
        while let Some(replay) = history.undo() {
            replay.apply(&mut text).unwrap();
        }
        text
    }

    /// 複数のカーソルの知らせ（後ろの位置から当て、編集ごとに後のテキストが付く）は、1 回の編集として 1 段になる
    #[test]
    fn edits_of_one_notice_are_one_edit() {
        let text = Rope::from("ab\ncd\n");
        let mut recorder = EditRecorder::new(text.clone());
        let first = edited(&text, 5..5, "!");
        let second = edited(&first.1, 2..2, "!");
        recorder.record(&[first, second.clone()]);
        assert_eq!(recorder.last.to_string(), "ab!\ncd!\n");
        assert_eq!(undone(&recorder), "ab\ncd\n");
        let replay = recorder.history().clone().undo().unwrap();
        assert_eq!(replay.patches().len(), 2);
        assert_eq!(recorder.resynced(), 0);
    }

    /// 10 MB ほどのファイルで IME の確定（全文の範囲の知らせ）が 1 文字入れても、記録するのは数バイト
    #[test]
    fn a_whole_text_notice_is_shrunk_to_the_change() {
        let line = "line of text あ\n";
        let text = Rope::from(line.repeat(600_000).as_str());
        let mut recorder = EditRecorder::new(text.clone());
        let at = 300_000 * line.len();
        let mut after = text.clone();
        after.replace(at..at, "猫");
        let whole = InputEdit {
            start_byte: 0,
            old_end_byte: text.len(),
            new_end_byte: after.len(),
            start_position: text.offset_to_point(0),
            old_end_position: text.offset_to_point(text.len()),
            new_end_position: after.offset_to_point(after.len()),
        };
        let started = std::time::Instant::now();
        recorder.record(&[(whole, after)]);
        let elapsed = started.elapsed();
        assert_eq!(recorder.history().bytes(), "猫".len());
        assert_eq!(recorder.resynced(), 0);
        // 共有している塊は中身を比べないので、全文を比べるより十分に速い（遅い CI でも落ちない程度に緩く）
        assert!(elapsed < std::time::Duration::from_secs(1), "{elapsed:?}");
    }

    /// 知らせの範囲が写しと合わなければ（知らせのない変更があった）、写しとの差分で記録し、テキストと合わせ続ける
    #[test]
    fn a_notice_that_does_not_fit_is_recorded_as_the_difference() {
        let text = Rope::from("abc\n");
        let mut recorder = EditRecorder::new(text.clone());
        // 知らせのない変更（`set_value` など）
        let (_, silent) = edited(&text, 0..1, "XY");
        let edit = edited(&silent, 4..4, "d");
        recorder.record(&[edit]);
        assert_eq!(recorder.resynced(), 1);
        assert_eq!(undone(&recorder), "abc\n");
    }
}
