//! 元に戻す・やり直す: 本文のテキストに起きた編集を Core の履歴（[`EditHistory`]）に記録し、元に戻す・やり直すを
//! その履歴で当てる（[`DocumentView::undo_or_redo`]）。
//!
//! エディタコンポーネント（上流）も自分の履歴を持つが、本文では使わない。本文に届く元に戻す・やり直すのキーと
//! アクションは、どれもここへ回す（`vim_input` の `route`・[`DocumentView::with_edit_actions`]・表）。
//!
//! - **記録の口は 2 つ**:
//!   - **zz が当てた編集**（`change_text`・元に戻す・やり直す）は、当てた直後に同期で追いつく
//!     （[`DocumentView::catch_up_history`]: 写しと今のテキストの差分を 1 回の編集として記録する）。範囲を頼んだ
//!     置き換えは、差分ではなく頼んだ置き換えとして記録する（[`DocumentView::catch_up_replaced`]。元に戻したカーソルを
//!     置く行と、Vim を使わないときに置く所を、置き換えた所の頭から決めるため。差分は前と後で同じ頭の文字を削る）。同じ更新の中で
//!     編集と元に戻すが続いても（`:norm xu`・`u` を含むマクロ）、元に戻すときの履歴はテキストに追いついている
//!   - **エディタコンポーネントが直に書いた編集**（打鍵・IME の確定・Backspace・改行・貼り付け・カット）は、範囲つきの
//!     変化の知らせ（`InputEditsEvent`）から記録する。知らせの編集ごとの範囲から、直前に持っていたテキストの写し
//!     （Rope の写しは安い）の範囲だけを切り出してパッチにする。1 つの知らせに複数の編集（複数のカーソル）があれば、
//!     当てた順（後ろの位置から）に並び、それぞれの編集の後のテキストが付いてくるので、前の編集の後のテキストから
//!     次の編集の前の文字列を切り出す
//! - **追いついたあとの古い知らせは読み飛ばす**: 知らせは今の更新が終わってから届く。同期で追いついたなら、それまでに
//!   出た知らせの編集はもう記録してある。追いついたときに後回しの仕事で印を積み（後回しの仕事と知らせは同じ列に、
//!   積んだ順に並ぶ）、印が流れるまでに届いた知らせは記録しない（[`EditRecorder::stale`]）。印より後に出た知らせは、
//!   印が流れてから届くので記録する
//! - **大きな範囲は縮める**: IME の確定・ファイルの読み直し・すべて置換は、全文の範囲で知らせが来る。範囲が
//!   [`SHRINK_ABOVE`] より大きければ、前後のテキストの先頭と末尾の同じ所を削ってから記録する（[`diff_patch`]）。
//!   zz が当てる大きな置き換えと元に戻すパッチも、エディタコンポーネントには同じ所を削った所だけを当てる
//!   （[`TextPatch::changed`]。記録するパッチは削らない）
//! - **変える前のカーソル**: 編集は、当てる直前のカーソルと一緒に記録する（段が覚え、元に戻したカーソルを置く所を
//!   決める。Neovim と同じきまり: [`zz_core::text::history::CursorTracker`]）。zz が当てた置き換えは頼む前のカーソル、
//!   エディタコンポーネントが直に書いた編集は最後に見たカーソル（版が違えばパッチの頭）。Vim が
//!   [`zz_core::vim::VimEffect::CursorBeforeChange`] で別の所を伝えたなら、開いている段のまとまりに預け、まとまりの段は
//!   それを覚える（[`EditHistory::set_cursor_before`]）
//! - **段の区切り**: 明示の区切り（開く・閉じるも同期。どちらも先に追いつく）は、`change_text` 1 回、Vim に渡した
//!   キー 1 つで当てる依頼の全部（`send_to_vim`）、`:norm` の全部の行、Insert・置換モードに入ってから抜けるまで（その中で
//!   Vim の外でカーソルを動かしたら、区切りは開いたまま段を切る。Neovim と同じ。Shell が Vim の外から書き換えたときも
//!   前後で切る: `change_text_outside_vim`）。区切りの外の編集（Vim を
//!   使わないときの打鍵など）は、Core の打鍵の自動結合の規則でまとめ、テキストを変えずにカーソルが動いたら切る。
//!   保存したときも切る
//! - **当てる前に確かめる**: 元に戻すパッチの、置き換える所の文字列が今のテキストと違えば（記録し損ねた編集がある）、
//!   当てずに履歴を捨てて知らせる。黙って違うテキストにしない
//! - **置いたカーソルを追従させる**: 記録した編集と、当てた元に戻す・やり直すのパッチを、記録した順に Vim に知らせる
//!   （[`follow_edit`]。Vim の `Q` で置いたカーソルが同じ字の上に残る）。Vim が頼んだ置き換え（`VimEffect::Replace`）を
//!   当てている間（[`super::vim_effects::VimSide::replacing`]）の置き換えだけは知らせない（Vim が自分で数える）
//! - **Vim にも渡す**: Vim にキーを渡すとき、今のテキストに追いついた履歴を渡す（`send_to_vim`）。マクロ・`:g` の再生の
//!   中の `u` `Ctrl-R` は、Vim が履歴の写しで同じように戻し、続きのキーを戻した後のテキストで動かす
//!   （`zz_core::vim::View::history`）。ここが当てる元に戻すと、写しで当てた元に戻すは同じテキストになる
//!
//! 打鍵 1 回あたりの仕事は編集の大きさに比例する: 知らせは範囲の分だけ Rope から写し、全文を写さない。追いつくときと
//! 縮めるときは前後の Rope を比べるが、片方を写してから編集した Rope どうしは編集の外の塊を共有していて、中身を
//! 比べずに済む（比べるのはほぼ塊の数だけ。10 MB のテキストで 0.2 ms ほど。Vim にキーを渡すたびに 1 回は追いつく）。

use std::ops::Range;

use gpui_kit::base::input::{Rope, RopeExt as _};
use gpui_kit::component::input::InputEdit;
use gpui_kit::{Context, Window};
use zz_core::app::document::Verdict;
use zz_core::i18n::Message;
use zz_core::text::TextSource as _;
use zz_core::text::history::{
    CursorAfter, CursorBefore, EditHistory, EmptyLastLine, PatchError, Replay, Revision,
    SavedLines, TextPatch,
};
use zz_core::vim::{StepCut, UndoGroups, Vim};

use super::DocumentView;
use super::editor::replace_in;
use super::notices::Shown;
use crate::rope_text::{RopeText, diff_patch};

/// 知らせの範囲（置き換える前と後の長さの和）がこれより大きければ、前後のテキストを比べて縮めてから記録する。
///
/// 小さい範囲は、そのまま写しても数 KB（比べるより安い）。大きい範囲は全文のこともあり（IME の確定は 1 文字でも
/// 全文の範囲で来る）、そのまま写すと 10 MB のファイルで 1 文字確定するたびに 20 MB 写すことになる。比べるのは、
/// 共有している塊なら中身を見ずに済む
pub(super) const SHRINK_ABOVE: usize = 4 * 1024;

/// 元に戻すパッチが今のテキストに当てられず、履歴を捨てたときの知らせ（英語。対訳表のキー）
const HISTORY_CLEARED: &str = zz_core::text!(
    "The undo history did not match the text, so it was cleared (nothing was undone)"
);

/// 記録した編集（当てた元に戻す・やり直すのパッチも）を Vim に知らせ、置いたカーソルと前の組を追従させる
/// （どちらもなければ知らせない）
fn follow_edit(vim: &mut Vim, patch: &TextPatch) {
    if vim.follows_edits() {
        vim.text_edited(&patch.old_range(), patch.old_text(), patch.new_text());
    }
}

/// 元に戻すか、やり直すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UndoDirection {
    Undo,
    Redo,
}

/// 本文のテキストに起きた編集を記録する係
pub(super) struct EditRecorder {
    history: EditHistory,
    /// 履歴が知っている最後のテキスト（次の知らせの、置き換える前の文字列を切り出す。追いつくときに比べる）
    last: Rope,
    /// 同期で追いついたときに積んだ印のうち、まだ流れていないものの数。0 でなければ、届いた知らせはもう記録した
    /// 編集のものなので読み飛ばす
    stale: usize,
    /// 最後に見たカーソルと、そのときの版（テキストを変えずにカーソルが動いたかを見る）
    cursor: Option<(Revision, usize)>,
    /// Vim で動かすときの段のまとまり（キー 1 つの依頼・Insert・置換モードの間。[`DocumentView::begin_vim_effects`]）
    groups: UndoGroups,
    /// 知らせの範囲が写しと合わず、写しとの差分で記録し直した回数（記録し損ねた編集がある印。テストでは 0）
    resynced: usize,
    /// テキストが変わったことを最後に配った版（[`Self::revision_to_distribute`]。同じ版を 2 度配らない）
    distributed: Option<Revision>,
}

impl EditRecorder {
    /// `text` から始める
    pub(super) fn new(text: Rope) -> Self {
        Self {
            history: EditHistory::new(),
            last: text,
            stale: 0,
            cursor: None,
            groups: UndoGroups::default(),
            resynced: 0,
            distributed: None,
        }
    }

    /// 変化の知らせを受けたあとのカーソル（その編集で動いたもの）を覚える
    pub(super) fn edited_at(&mut self, cursor: usize) {
        self.cursor = Some((self.history.revision(), cursor));
    }

    /// エディタコンポーネントの状態が変わった（`text` と `cursor` は今のもの）。テキストを変えずにカーソルが動いたら、
    /// 打鍵のつながりを切る（Vim を使わないときに、離れた所へ動いてから戻って打った文字を、前の打鍵とまとめない）。
    ///
    /// 状態の変化の知らせは、テキストの変化の知らせより先に届くことがある（同じ更新の中の知らせは 1 つにまとまる）。
    /// テキストの長さが写しと違えば、まだ記録していない編集で動いたカーソルなので切らない。
    ///
    /// テキストを変えずに動いたなら、動く前のカーソルを返す（Vim の Insert・置換モードでは、区切りの中でも段を
    /// 切る。[`DocumentView::moved_while_typing`]）
    pub(super) fn moved(&mut self, cursor: usize, text: &Rope) -> Option<usize> {
        if text.len() != self.last.len() {
            return None;
        }
        let revision = self.history.revision();
        let seen = self.cursor.replace((revision, cursor));
        let (_, from) = seen.filter(|&(before, at)| before == revision && at != cursor)?;
        self.history.seal();
        Some(from)
    }

    /// 履歴が知っている最後のテキストの版
    pub(super) fn revision(&self) -> Revision {
        self.history.revision()
    }

    /// テキストが変わったことを機能に配るなら、その版（今の版を配ったと覚える）。前に配った版と同じなら、
    /// テキストも同じなので `None`（`:norm` は行ごとに変化の知らせが来るが、届く前に履歴は全部の行に追いついている）。
    /// 版が同じならテキストも同じ、に頼るので、[`Self::unchanged_since_distributed`] なら追いついてから尋ねる
    pub(super) fn revision_to_distribute(&mut self) -> Option<Revision> {
        let revision = self.history.revision();
        (self.distributed.replace(revision) != Some(revision)).then_some(revision)
    }

    /// 前に配った版のままで、同期で追いついたあとの古い知らせを読み飛ばしている途中でもない。変化の知らせが来たのに
    /// こうなら、記録し損ねた編集がないかを、追いついて確かめてから配るのを省く（読み飛ばしている途中なら、履歴は
    /// 追いついたときのテキストにあり、そのあとの編集の知らせはまだ届いていないだけなので、確かめなくてよい。
    /// `:g` は行ごとに変化の知らせが来るので、そのたびに全文を比べない）
    pub(super) fn unchanged_since_distributed(&self) -> bool {
        self.stale == 0 && self.distributed == Some(self.history.revision())
    }

    /// 配った版を忘れる（次の変化の知らせは、版が同じでも配る）。テキストを変えずに変化を配りたいとき
    /// （同じ中身を読み直した）と、版のテキストが今のテキストと違うかもしれないとき（元に戻した結果が履歴と違った）
    pub(super) fn forget_distributed(&mut self) {
        self.distributed = None;
    }

    /// 変化の知らせ 1 つ（当てた順の編集と、それぞれの後のテキスト）を、1 回の編集として記録する。
    /// 同期で追いついたあとの古い知らせなら、もう記録してあるので読み飛ばす
    /// 次の変化の知らせを、エディタコンポーネントが直に書いた編集として記録するなら、その前のテキスト（写し）。
    /// zz が当てて、もう記録した編集の知らせなら `None`（入力の記録が、打鍵で説明のつかない編集を見る）
    pub(super) fn direct_before(&self) -> Option<&Rope> {
        (self.stale == 0).then_some(&self.last)
    }

    /// 変化の知らせを記録する（決まりは [`Self::direct_before`] の上の説明）。記録するパッチは、当てた順に
    /// `recorded` にも渡す（置いたカーソルを追従させる）
    pub(super) fn record(&mut self, edits: &[(InputEdit, Rope)], recorded: impl FnMut(&TextPatch)) {
        if self.stale > 0 {
            return;
        }
        let _span = crate::instrument::span("history.record");
        let mut before = self.last.clone();
        let mut patches = Vec::with_capacity(edits.len());
        for (edit, after) in edits {
            patches.extend(self.patch(&before, edit, after));
            before = after.clone();
        }
        patches.iter().for_each(recorded);
        let cursor = patches
            .first()
            .map_or_else(CursorBefore::default, |first| self.cursor_before(first));
        self.history.record_edit(patches, cursor);
        self.last = before;
    }

    /// エディタコンポーネントが直に書いた編集（最初のパッチが `patch`）を当てる前のカーソル（写しのテキストで）:
    /// 最後に見たカーソルが今の版のものならそれ。違えばパッチの頭（消しただけのパッチは消した所の終わり。
    /// Backspace で消す前のカーソル）
    fn cursor_before(&self, patch: &TextPatch) -> CursorBefore {
        let revision = self.history.revision();
        let at = self
            .cursor
            .filter(|&(seen, _)| seen == revision)
            .map_or_else(
                || {
                    if patch.new_text().is_empty() {
                        patch.old_range().end
                    } else {
                        patch.offset()
                    }
                },
                |(_, at)| at,
            );
        CursorBefore::at(&RopeText(&self.last), at)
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
        log::warn!("history.missed_change");
        diff_patch(before, after)
    }

    /// 写しと `text` の差分を 1 回の編集として記録し、`text` を写しにする。差分がなければ記録せずに false。
    /// 記録したパッチは `recorded` にも渡す
    fn catch_up(&mut self, text: &Rope, recorded: impl FnOnce(&TextPatch)) -> bool {
        self.catch_up_from(text, None, recorded)
    }

    /// [`Self::catch_up`] と同じ。変える前のカーソルは `cursor`（写しのテキストで。`None` なら
    /// [`Self::cursor_before`]）
    fn catch_up_from(
        &mut self,
        text: &Rope,
        cursor: Option<usize>,
        recorded: impl FnOnce(&TextPatch),
    ) -> bool {
        let _span = crate::instrument::span("history.catch_up");
        let Some(patch) = diff_patch(&self.last, text) else {
            self.last = text.clone();
            return false;
        };
        let cursor = cursor.map_or_else(
            || self.cursor_before(&patch),
            |at| CursorBefore::at(&RopeText(&self.last), at),
        );
        self.last = text.clone();
        recorded(&patch);
        self.history.record(patch, cursor);
        true
    }

    /// 写しの `range` を `text` に置き換える置き換え（[`TextPatch::replacing`]: 頼んだ所から。`saved` は段が保存する
    /// 行）。写しが今のテキストに追いついているときに作る（[`DocumentView::begin_history_step`] のあと）
    pub(super) fn replacing(
        &self,
        range: Range<usize>,
        text: &str,
        saved: SavedLines,
    ) -> Result<TextPatch, PatchError> {
        TextPatch::replacing(&RopeText(&self.last), range, text, saved)
    }

    /// 写しに `patch`（[`Self::replacing`] で作ったもの）を当てて `now` になったなら、それを 1 回の編集として記録し
    /// （`cursor` は置き換える前のカーソル）、`now` を写しにする。パッチがない（頼んだ範囲が文字の途中だった）か、
    /// 頼んだとおりの変化でなければ差分で記録する（[`Self::catch_up`]）。記録したなら true。記録したパッチは
    /// `recorded` にも渡す
    fn catch_up_replaced(
        &mut self,
        now: &Rope,
        patch: Option<TextPatch>,
        cursor: usize,
        recorded: impl FnOnce(&TextPatch),
    ) -> bool {
        let _span = crate::instrument::span("history.catch_up");
        let patch = patch.filter(|patch| {
            // 写しを頼んだとおりに置き換えたものと比べる（写しから作った Rope どうしは塊を共有していて、安い）
            let mut expected = self.last.clone();
            expected.replace(patch.old_range(), patch.new_text());
            diff_patch(&expected, now).is_none()
        });
        let Some(patch) = patch else {
            log::debug!("history.replacement_differed");
            return self.catch_up_from(now, Some(cursor), recorded);
        };
        let cursor = CursorBefore::at(&RopeText(&self.last), cursor);
        self.last = now.clone();
        let changed = !patch.is_noop();
        if changed {
            recorded(&patch);
        }
        // 何も変えない置き換えも渡す（履歴は記録しないが、段を始める前なら、そのカーソルで段を始める。
        // [`EditHistory::record_edit`]）
        self.history.record(patch, cursor);
        changed
    }

    /// 最後の段を元に戻す（やり直す）。当てるパッチの列と、それを今のテキスト `text`（追いついたもの）に当てた後の
    /// テキストと、カーソルを置く所（`cursor` は今のカーソル、`empty_last_line` は終わりの空の行を行に数えるか。
    /// [`zz_core::text::history::CursorTracker`]）を返す（戻す段がなければ `None`）。当てられないパッチがあれば、
    /// 履歴を捨てて、そのわけを返す
    fn step(
        &mut self,
        direction: UndoDirection,
        text: &Rope,
        (cursor, empty_last_line): (usize, EmptyLastLine),
    ) -> Result<Option<(Replay, Rope, CursorAfter)>, PatchError> {
        let _span = crate::instrument::span("history.step");
        let replay = match direction {
            UndoDirection::Undo => self.history.undo(),
            UndoDirection::Redo => self.history.redo(),
        };
        let Some(replay) = replay else {
            return Ok(None);
        };
        let mut after = text.clone();
        let mut tracker = replay.cursor_tracker(&RopeText(text), cursor, empty_last_line);
        for patch in replay.patches() {
            if let Err(error) = patch.check(&RopeText(&after)) {
                self.history.clear();
                return Err(error);
            }
            tracker.before_patch(patch, &RopeText(&after));
            after.replace(patch.old_range(), patch.new_text());
        }
        let landing = tracker.finish(&RopeText(&after));
        Ok(Some((replay, after, landing)))
    }

    /// 元に戻すパッチをエディタコンポーネントに当て終えた（`actual` が当てた後のテキスト）。履歴はもう当てた後の版に
    /// あるので、記録せずに写しにする。当てた後のテキストが `expected` と違えば記録し損ねたものとして数え、false
    fn applied(&mut self, expected: &Rope, actual: Rope) -> bool {
        let _span = crate::instrument::span("history.applied");
        let differs = diff_patch(expected, &actual).is_some();
        if differs {
            self.resynced += 1;
            log::warn!("history.undo_mismatch");
            // 版のテキストと今のテキストが違う。同じ版でも配る
            self.forget_distributed();
        }
        self.last = actual;
        !differs
    }

    /// 記録した履歴（Vim に渡す。マクロの中の `u` を写しで当てる）
    pub(super) fn history(&self) -> &EditHistory {
        &self.history
    }

    /// テストが確かめる、記録し直した回数（記録し損ねた編集があれば 1 以上）
    #[cfg(test)]
    pub(super) fn resynced(&self) -> usize {
        self.resynced
    }

    /// テストで、テキストに起きていない編集を履歴にだけ記録する（履歴とテキストが食い違った所を作る）
    #[cfg(test)]
    pub(super) fn record_phantom(&mut self, patch: TextPatch) {
        self.history.record(patch, CursorBefore::default());
        self.history.seal();
    }
}

/// 記録と段の区切り
impl DocumentView {
    /// エディタコンポーネントに当てる前に、前と後で同じ頭と末尾を削るほど大きな置き換えか（`bytes` は置き換える
    /// 範囲と文字列のバイト数の和。[`SHRINK_ABOVE`] より大きい。記録するときに縮めるのと同じ大きさ）
    pub(super) const fn shrinks_before_applying(bytes: usize) -> bool {
        bytes > SHRINK_ABOVE
    }

    /// 履歴を今のテキストに追いつかせる（zz が当てた編集を、当てた直後に記録する。エディタコンポーネントが直に書いて
    /// まだ知らせが届いていない編集も、ここで記録する）。記録したなら、それまでに出た変化の知らせは、届いても
    /// 読み飛ばす（差分がなければ、まだ届いていない知らせがあっても、合わせて何も変えない編集なので、届いたら
    /// そのまま記録してよい）
    pub(super) fn catch_up_history(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).text().clone();
        let vim = &mut self.vim.machine;
        if self
            .history
            .catch_up(&text, |patch| follow_edit(vim, patch))
        {
            self.skip_queued_notices(cx);
        }
    }

    /// エディタコンポーネントの範囲つきの変化の知らせ（[`EditRecorder::record`]）を記録し、置いたカーソルを追従させる
    pub(super) fn record_notice(&mut self, edits: &[(InputEdit, Rope)]) {
        let vim = &mut self.vim.machine;
        self.history.record(edits, |patch| follow_edit(vim, patch));
    }

    /// 頼んだ置き換え `patch`（[`EditRecorder::replacing`]）を当てた（[`Self::change_text`]。`cursor` は置き換える前の
    /// カーソル）: 履歴をその置き換えとして今のテキストに
    /// 追いつかせる（[`EditRecorder::catch_up_replaced`]。頼む前に追いついていること）。記録したなら、それまでに出た
    /// 変化の知らせは、届いても読み飛ばす
    pub(super) fn catch_up_replaced(
        &mut self,
        patch: Option<TextPatch>,
        cursor: usize,
        cx: &mut Context<Self>,
    ) {
        let now = self.editor.read(cx).text().clone();
        // Vim が頼んだ置き換えなら、置いたカーソルは Vim が自分で追う
        let (vim, follows) = (&mut self.vim.machine, !self.vim.replacing);
        let recorded = |patch: &TextPatch| {
            if follows {
                follow_edit(vim, patch);
            }
        };
        if self
            .history
            .catch_up_replaced(&now, patch, cursor, recorded)
        {
            self.skip_queued_notices(cx);
        }
    }

    /// 今までに出た変化の知らせを、届いても読み飛ばす（印を後回しの仕事で積み、流れたら下ろす。知らせと同じ列に
    /// 並ぶので、印より前に出た知らせだけが読み飛ばされる）
    fn skip_queued_notices(&mut self, cx: &mut Context<Self>) {
        self.history.stale += 1;
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |this, _| this.history.stale -= 1);
        });
    }

    /// 明示の区切りを開く。それまでの編集は区切りの外のものとして、先に記録する
    pub(super) fn begin_history_step(&mut self, cx: &mut Context<Self>) {
        self.catch_up_history(cx);
        self.history.history.begin_group();
    }

    /// 明示の区切りを閉じる。区切りの中の編集を記録してから閉じる
    pub(super) fn commit_history_step(&mut self, cx: &mut Context<Self>) {
        self.catch_up_history(cx);
        self.history.history.end_group();
    }

    /// Vim に渡したキーの依頼を当てる前に、段のまとまりを開く（[`UndoGroups::before_effects`]。`edits` は依頼に
    /// テキストを変えるものがあるか、`cut` は Vim が知らせた段を切る所）。それまでの編集は、まとまりの外のものとして
    /// 先に記録する
    pub(super) fn begin_vim_effects(
        &mut self,
        edits: bool,
        cut: Option<StepCut>,
        cx: &mut Context<Self>,
    ) {
        self.catch_up_history(cx);
        let mode = self.active_vim_mode();
        let recorder = &mut self.history;
        recorder.groups.before_effects(
            &mut recorder.history,
            mode,
            edits,
            cut,
            self.vim.machine.placed_cursors_before_key(),
        );
    }

    /// Vim に渡したキーの依頼を当てたあとに、段のまとまりを閉じる（[`UndoGroups::after_effects`]）。まとまりの中の
    /// 編集を記録してから閉じる
    pub(super) fn end_vim_effects(
        &mut self,
        edits: bool,
        cut: Option<StepCut>,
        cx: &mut Context<Self>,
    ) {
        self.catch_up_history(cx);
        let mode = self.active_vim_mode();
        let recorder = &mut self.history;
        recorder.groups.after_effects(
            &mut recorder.history,
            mode,
            edits,
            cut,
            self.vim.machine.placed_cursors(),
        );
    }

    /// Vim が伝えた変える前のカーソル（[`zz_core::vim::VimEffect::CursorBeforeChange`]。打ち始めのカーソルなど）を、
    /// 開いている段のまとまりに預ける（まだ段を始めていなければ、その段が覚える。
    /// [`EditHistory::set_cursor_before`]）。それまでの編集は先に記録する
    pub(super) fn set_cursor_before(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.catch_up_history(cx);
        let recorder = &mut self.history;
        let cursor = CursorBefore::at(&RopeText(&recorder.last), offset);
        recorder.history.set_cursor_before(cursor);
    }

    /// Vim が何も変えない変更をした（[`zz_core::vim::VimEffect::DropRedo`]）: 履歴を今のテキストに追いつかせてから、
    /// やり直せる段を捨てる（Neovim は何も変えなくても段を作り、やり直せる段を捨てる）
    pub(super) fn drop_redo(&mut self, cx: &mut Context<Self>) {
        self.catch_up_history(cx);
        self.history.history.drop_redo();
    }

    /// Vim の Insert・置換モードを抜けた（Vim を使わない設定に切り替えた）なら、開いている打つモードのまとまりを
    /// 閉じる。まとまりの中の編集を記録してから閉じる
    pub(super) fn close_typing_step(&mut self, cx: &mut Context<Self>) {
        self.catch_up_history(cx);
        let mode = self.active_vim_mode();
        let recorder = &mut self.history;
        recorder.groups.leave_typing(&mut recorder.history, mode);
    }

    /// Vim の Insert・置換モードで、Vim の外（矢印キー・マウス）でテキストを変えずにカーソルが `from` から動いた:
    /// 元に戻す段を切る（まとまりは開いたまま、次の編集から新しい段。Neovim と同じく、動く前と後の入力は別々に
    /// 戻る）。Vim にも知らせる（Insert モードなら `.` の記録を区切り、置換モードなら入力を始め直す）
    pub(super) fn moved_while_typing(&mut self, from: usize, cx: &mut Context<Self>) {
        let recorder = &mut self.history;
        if !recorder.groups.cut(&mut recorder.history) {
            return;
        }
        log::debug!("history.step_cut reason=moved_in_insert from={from}");
        self.tell_vim_insert_moved(from, cx);
    }

    /// Vim の Insert・置換モードで打っている途中（まとまりを開いている）なら、次の編集から新しい段にする
    /// （まとまりは開いたまま。[`DocumentView::change_text_outside_vim`] が、Vim の外の書き換えのあとに打つ分を
    /// 書き換えと別の段にする）
    pub(super) fn cut_typing_step(&mut self) {
        let recorder = &mut self.history;
        recorder.groups.cut(&mut recorder.history);
    }

    /// 今のテキストの版（履歴を今のテキストに追いつかせてから読む。区切りは付けない）
    pub(super) fn current_revision(&mut self, cx: &mut Context<Self>) -> Revision {
        self.catch_up_history(cx);
        self.history.revision()
    }

    /// 次の編集を新しい段にする（保存した。区切りの中では何もしない）。それまでの編集を記録してから切り、
    /// 今の版を返す（保存したテキストの版）
    pub(super) fn seal_history(&mut self, cx: &mut Context<Self>) -> Revision {
        self.catch_up_history(cx);
        self.history.history.seal();
        self.history.revision()
    }
}

/// 元に戻す・やり直す
impl DocumentView {
    /// 元に戻す / やり直す（Core の履歴で）。カーソルは段が覚えた変える前のカーソルか、変わった行に置く（Neovim と
    /// 同じきまり: [`zz_core::text::history::CursorTracker`]）。変わった行の列は、Vim のキーで動かしているなら
    /// 元に戻すキーを打ったときの保ちたい列（[`zz_core::vim::Vim::cursor_after_rewind`]。打つモードでなければ、
    /// 置いたことを Vim に知らせ、Normal モードで置ける位置に直してもらう）、Vim を使わないなら変更の始まり
    /// （[`Replay::change_start`]）。表を見せている間は、隠れたカーソルを変更の始まりに置くだけ。置いたカーソルは、
    /// 上下に余白を空けて見せる（Vim の `u` でも、メニュー・Cmd-Z でも。[`DocumentView::reveal_cursor`]）。
    ///
    /// 読み取り専用のタブ・プレビューの間と、日本語の変換中は戻さない。当てる前に、履歴を今のテキストに追いつかせる。
    ///
    /// 履歴のとおりに当てた（戻す段がなかったときも）なら true。戻さなかった・履歴と違うテキストになったなら false
    /// （Vim の依頼の続きは、戻した後のテキストで求めたものなので当てない。[`DocumentView::send_to_vim`]）
    pub(super) fn undo_or_redo(
        &mut self,
        direction: UndoDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.admit_edit(cx) == Verdict::Block {
            return false;
        }
        let _span = crate::instrument::span("history.undo");
        // 変換中の文字はテキストに入っているが、確定するまで知らせが出ない。戻すと変換が壊れる
        if self.editor.read(cx).is_composing() {
            return false;
        }
        self.catch_up_history(cx);
        let text = self.editor.read(cx).text().clone();
        let cursor = self.editor.read(cx).cursor();
        // Vim を使わないときは、終わりの空の行を行に数えない（最後の改行は最後の行の終わりの印）
        let empty_last_line = self
            .active_vim()
            .map_or(EmptyLastLine::Uncounted, zz_core::vim::Vim::empty_last_line);
        let found = self
            .history
            .step(direction, &text, (cursor, empty_last_line));
        let (replay, expected, landing) = match found {
            Ok(Some(found)) => found,
            Ok(None) => return true,
            Err(error) => {
                log::warn!(
                    "history.cleared reason=apply_failed direction={direction:?} error={}",
                    crate::logger::value(error)
                );
                self.show_notice(Shown::error(&Message::new(HISTORY_CLEARED)));
                cx.notify();
                return false;
            }
        };
        self.forget_text_copy();
        self.editor.update(cx, |state, cx| {
            let _span = crate::instrument::span("editor.replace");
            for patch in replay.patches() {
                // 大きいパッチは、前と後で同じ頭と末尾を削って当てる（変わらない所まで入れ直させない）
                let (range, text) = if Self::shrinks_before_applying(patch.bytes()) {
                    match patch.changed() {
                        Some(changed) => changed,
                        None => continue,
                    }
                } else {
                    (patch.old_range(), patch.new_text())
                };
                // カーソルは、当て終えてから置く
                replace_in(state, range, text, window, cx);
            }
        });
        let placed = self.vim.machine.placed_cursors().to_vec();
        for patch in replay.patches() {
            follow_edit(&mut self.vim.machine, patch);
        }
        if let Some(restored) = replay.restored_placed(&placed) {
            self.vim.machine.restore_placed_cursors(restored);
        }
        let actual = self.editor.read(cx).text().clone();
        let as_expected = self.history.applied(&expected, actual);
        // 当てた編集の知らせは、もう履歴に入っている（元に戻した版）
        self.skip_queued_notices(cx);
        let offset = match (self.active_vim(), landing) {
            _ if self.editor_is_covered_by_table() => replay.change_start(),
            (Some(vim), landing) => Some(vim.cursor_after_rewind(&RopeText(&expected), landing)),
            (None, CursorAfter::At(at) | CursorAfter::Unmoved(at)) => Some(at),
            (None, CursorAfter::OnLine(_)) => replay.change_start(),
        };
        if let Some(offset) = offset {
            self.place_cursor(offset, cx);
            if self.vim_places_cursor() {
                self.send_to_vim(zz_core::vim::Event::SelectionChanged, window, cx);
            }
            // Vim が直したあとの所を見せる
            self.reveal_cursor(cx);
        }
        cx.notify();
        as_expected
    }

    /// Vim のキーを通さずに（メニュー・Cmd-Z・エディタコンポーネントの割り当てのキーで）元に戻す / やり直す。
    /// Vim で動かしているなら、変わった行に置くときの列を、今のカーソルの保ちたい列にしてから（`u` と同じ。
    /// [`zz_core::vim::Vim::prepare_rewind`]）
    pub(super) fn undo_or_redo_outside_vim(
        &mut self,
        direction: UndoDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 断る（読み取り専用・プレビュー・変換中）なら、上下に動くときに保つ列を取り出さない（断ったあとも保つ）
        if self.active_vim_mode().is_some()
            && self.document.judge_edit() == Verdict::Allow
            && !self.editor.read(cx).is_composing()
        {
            let state = self.editor.read(cx);
            let (text, cursor) = (state.text().clone(), state.cursor());
            self.vim.machine.prepare_rewind(&RopeText(&text), cursor);
        }
        self.undo_or_redo(direction, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        recorder.record(&[first, second.clone()], |_| {});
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
        recorder.record(&[(whole, after)], |_| {});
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
        recorder.record(&[edit], |_| {});
        assert_eq!(recorder.resynced(), 1);
        assert_eq!(undone(&recorder), "abc\n");
    }

    /// 追いついたあとに届いた古い知らせは記録しない（同じ編集を 2 度記録しない）。印が流れたあとの知らせは記録する
    #[test]
    fn notices_queued_before_catching_up_are_skipped() {
        let text = Rope::from("abc\n");
        let mut recorder = EditRecorder::new(text.clone());
        let (edit, after) = edited(&text, 0..1, "");
        recorder.catch_up(&after, |_| {});
        recorder.stale += 1;
        recorder.record(&[(edit, after.clone())], |_| {});
        recorder.stale -= 1;
        assert_eq!(
            recorder.history().clone().undo().unwrap().patches().len(),
            1
        );
        let later = edited(&after, 0..0, "x");
        recorder.record(&[later], |_| {});
        assert_eq!(recorder.last.to_string(), "xbc\n");
        assert_eq!(undone(&recorder), "abc\n");
        assert_eq!(recorder.resynced(), 0);
    }

    /// 元に戻すパッチが今のテキストと合わなければ、当てずに履歴を捨てる（黙って違うテキストにしない）
    #[test]
    fn a_patch_that_does_not_match_clears_the_history() {
        let text = Rope::from("abc\n");
        let mut recorder = EditRecorder::new(text.clone());
        let (_, after) = edited(&text, 0..1, "X");
        recorder.catch_up(&after, |_| {});
        // 記録し損ねた編集（履歴は `Xbc` だと思っているが、本当は `Ybc`）
        let (_, missed) = edited(&after, 0..1, "Y");
        let result = recorder.step(UndoDirection::Undo, &missed, (0, EmptyLastLine::Uncounted));
        assert!(matches!(result, Err(PatchError::Mismatch)));
        assert_eq!(recorder.history().undo_steps(), 0);
        assert!(!recorder.history().can_redo());
    }
}
