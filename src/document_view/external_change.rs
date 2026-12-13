//! ほかで書き換えられたファイルに、タブに戻ったときに気づく（タブを選んだ・ウインドウにフォーカスが戻った・
//! 起動して選んでいるタブを見せた）。
//!
//! 書き換えられたか・どうするか（保存していない変更がなければ読み直す・あれば知らせる。やり直せる段があれば、読んだ
//! 中身が違うときだけ置き換えずに知らせる）は付帯情報が決める（[`DocumentEvent::Returned`]。比べ方は書く直前の
//! 確かめと同じ）。ここはディスクの今の印と、元に戻す履歴にやり直せる段があるかを渡し、頼まれたら読んで中身を比べて渡す。
//!
//! ファイルの見張り（watcher）は使わない。印を取る（stat する）のは、ファイルのタブに戻るたびに 1 回。印を取るのも
//! 読み直すのも I/O ワーカーでする（つながらないネットワークのファイルシステムでも、ウインドウを切り替えるだけで
//! 画面が止まらない）。結果には取り始めたときの付帯情報の世代（[`DiskTicket`]）を添え、届くまでに保存・読み直し・
//! 編集を挟んでいたら捨てる（保存の前に取った印を保存のあとで比べると、保存した自分の書き込みをほかの書き換えと
//! 見誤る。読み直しが届くまでに打った文字を、読み直しで消してしまう）。古いかを決めるのは付帯情報
//! （[`Document::is_current`](zz_core::app::document::Document::is_current)。読み直しの世代も付帯情報が頼むときに
//! 添える）で、捨てた読み直しには応じていないことになり、次に戻ったときに同じ書き換えでもやり直す。
//!
//! 保存は、ここで取った印では決めない: 書く仕事が、書く直前の印で書いてよい条件を確かめる（その間のほかの書き換えを
//! 上書きしない。`saving` の段取り）。`:` のパレットを閉じたときは、ここで確かめ始めてから Ex のコマンドを当てる順の
//! まま。同じファイルのレーンなので、`:w` の書く仕事は、先に頼んだ印を取る仕事のあとに実行される。

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::{AsyncWindowContext, Context, WeakEntity, Window};
use zz_core::app::document::{
    CursorKeeping, DiskStamp, DiskTicket, DocumentEvent, KeptCursor, Reading,
};
use zz_core::encoding::DecodedFile;
use zz_core::message;
use zz_core::syntax::Language;
use zz_core::text::{TextSource as _, line_end};
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::notices::Shown;
use crate::host::{Answer, LoadError, ReadAs};
use crate::rope_text::{RopeText, same_text};

/// タブに戻ったときに取るディスクの印を、裏で取っている途中か。取っている途中に戻っても新しく取り始めず、届いて
/// から 1 回だけ取り直す（応答しないファイルシステムの上のファイルで、戻るたびに呼び出しを積み重ねない。届いた印は
/// 戻る前のものかもしれないので、取り直さないと、その間の書き換えを次に戻るまで見落とす）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StampCheck {
    Idle,
    Taking,
    /// 取っている途中にまた戻った（届いたら取り直す）
    TakingThenAgain,
}

impl DocumentView {
    /// タブに戻った: ファイルのタブなら、ディスクの今の印を I/O ワーカーで取り、届いたら付帯情報に渡す（取っている
    /// 途中なら、届いてから取り直す。[`StampCheck`]）。同じファイルの印を取る仕事がまだ終わっていなければ（同じ
    /// ファイルのほかのタブ）、I/O ワーカーは仕事を足さずにまとめたことを返すので、何も渡さない
    /// （[`Answer::Merged`]。次に戻ったときに確かめる）
    pub(super) fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path() else {
            return;
        };
        // 読み書きの途中は取らない（付帯情報も応じず、読み終えた・書き終えたときに印を覚え直す）。応じない印を取る
        // 仕事を、同じファイルのレーンの読み書きの後ろに積まない
        if self.document.file_work().is_some() {
            log::debug!("external_change.stamp_skipped reason=busy");
            return;
        }
        if self.stamp_check != StampCheck::Idle {
            log::debug!("external_change.stamp_pending");
            self.stamp_check = StampCheck::TakingThenAgain;
            return;
        }
        self.stamp_check = StampCheck::Taking;
        let ticket = self.document.disk_ticket();
        let stamp = self.host.check_stamp(path);
        cx.spawn_in(window, async move |this, cx| {
            let answer = stamp.await;
            // タブを閉じていれば何もしない
            let held = || log::debug!("external_change.held what=disk_stamp reason=composing");
            if !composition_ended(&this, held, cx).await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let again = this.stamp_check == StampCheck::TakingThenAgain;
                this.stamp_check = StampCheck::Idle;
                match answer {
                    Answer::Done(disk) if !this.is_stale(ticket, "disk_stamp") => {
                        let can_redo = this.history.history().can_redo();
                        this.send_document(DocumentEvent::Returned { disk, can_redo }, window, cx);
                    }
                    Answer::Done(_) => {}
                    Answer::Merged => log::debug!("external_change.stamp_merged"),
                }
                if again {
                    this.check_disk(window, cx);
                }
            });
        })
        .detach();
    }

    /// ほかで書き換えられた、保存していない変更のないタブのファイルを、今の文字コードで I/O ワーカーで読み直す
    /// （[`DocumentEffect::ReadAgain`](zz_core::app::document::DocumentEffect::ReadAgain)）。`disk` は読む前に
    /// 取った印、`ticket` は頼まれたときの世代
    pub(super) fn read_again(
        &mut self,
        disk: DiskStamp,
        ticket: DiskTicket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return;
        };
        let loading = self
            .host
            .read_file(&path, ReadAs::Exactly(self.document.encoding()));
        cx.spawn_in(window, async move |this, cx| {
            let loaded = loading.await.file;
            let held = || log::debug!("external_change.held what=reload reason=composing");
            if !composition_ended(&this, held, cx).await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.is_stale(ticket, "reload") {
                    this.apply_read_again(path, loaded, disk, window, cx);
                }
            });
        })
        .detach();
    }

    /// 裏で読み直したものでテキストを置き換える。カーソルの行と列は、置き換える直前のものを付帯情報が保つ。
    /// テキストが今のものと同じなら（`touch` だけ）、置き換えずに印だけを渡す（[`Reading::Unchanged`]）。
    /// 読めなければ誤りとして知らせる（同じ書き換えには、もう読み直そうとしない）
    fn apply_read_again(
        &mut self,
        path: PathBuf,
        loaded: Result<DecodedFile, LoadError>,
        disk: DiskStamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            // 全文を写さずに、Rope の塊と読んだ中身を前から比べる（違った所で止める）
            Ok(document) if same_text(self.editor.read(cx).text(), &document.text) => {
                log::debug!("external_change.stamp_only");
                self.apply_reading(path, document, Some(disk), Reading::Unchanged, window, cx);
            }
            Ok(document) => {
                log::debug!("external_change.reloaded");
                let reading = Reading::ChangedElsewhere {
                    cursor: self.kept_cursor(cx),
                };
                self.apply_reading(path, document, Some(disk), reading, window, cx);
            }
            Err(error) => {
                log::debug!("external_change.reload_failed");
                self.show_notice(Shown::error(&message!(
                    "Cannot reload the file changed elsewhere: {}",
                    error
                )));
                cx.notify();
            }
        }
    }

    /// 読み直しても保つ、今のカーソルの行と列（`:e!` もほかで書き換えられたときの読み直しも同じ）。Normal モードなら
    /// 文字の上に置き、Vim を使わないなら終わりの空の行も行に数える。カーソルは Vim のもの（Visual モードなら選択の動かしていた側の端、検索バーが一致を選んだ
    /// ままなら一致の頭。[`Self::shown_cursor`]）で、エディタコンポーネントのカーソル（選択の後ろの端）ではない
    pub(super) fn kept_cursor(&self, cx: &Context<Self>) -> KeptCursor {
        let editor = self.editor.read(cx);
        let keeping = match self.active_vim_mode() {
            None => CursorKeeping::Plain,
            Some(ModeKind::Normal) => CursorKeeping::VimOnChar,
            Some(_) => CursorKeeping::Vim,
        };
        KeptCursor::at(&RopeText(editor.text()), self.shown_cursor(cx), keeping)
    }

    /// 裏で尋ねた結果（`what`）が、尋ね始めたあとの保存・読み直し・編集・新しい読み直しの依頼で古くなったか（決める
    /// のは付帯情報。古ければ捨てるので、ログに書く）
    fn is_stale(&self, ticket: DiskTicket, what: &str) -> bool {
        let stale = !self.document.is_current(ticket);
        if stale {
            // 尋ね始めたあとに、保存・読み直し・編集・新しい読み直しの依頼があった
            log::debug!("external_change.dropped what={what} reason=superseded");
        }
        stale
    }

    /// 読む前の中身から決めた言語（[`DocumentEvent::Loaded`] の `detected_before`。今の言語を言語のメニューで選んだか
    /// を、付帯情報がこれで見分ける）。`read` は読んだ中身、`detected` はファイルの名前と読んだ中身から決めた言語。
    ///
    /// 決め直すのに読む前のテキストの 1 行目の頭を写すのは、`detected` が今の言語と違い、1 行目も読んだ中身の
    /// 1 行目と違うときだけ。とても長い 1 行のファイルを、読み直すたびに丸ごと写さないため。どちらかが同じなら、
    /// 写さずに `detected` を返す: 1 行目が同じなら、決め直した言語は `detected` そのもの。`detected` が今の言語と
    /// 同じ名前なら、付帯情報は `detected_before` によらず同じ名前の言語のままにする（どちらを渡しても名前は
    /// 変わらない。`detected` を渡すと、言語の定義を読み直したあとでも、読んだときの今の定義になる）
    fn detected_before(
        &self,
        path: &Path,
        read: &str,
        detected: &Language,
        cx: &Context<Self>,
    ) -> Language {
        if self.document.language() == detected {
            return detected.clone();
        }
        let rope = self.editor.read(cx).text();
        let text = RopeText(rope);
        let first_line = 0..line_end(&text, 0);
        let read_first_line = read.split('\n').next().unwrap_or_default();
        // 塊ごとに比べるので写さない
        if rope.slice(first_line.clone()) == read_first_line {
            return detected.clone();
        }
        #[cfg(test)]
        FIRST_LINE_COPIES.with(|copies| copies.set(copies.get() + 1));
        // 写すのは、言語の判定が見る 1 行目の頭だけ
        let head = zz_core::syntax::registry::first_line_head(&text);
        crate::languages::detect(path, &text.slice(head))
    }

    /// 読んだファイルを付帯情報に渡し、テキストを置き換える（`:e!`・文字コードを指定して開き直す・ほかで
    /// 書き換えられたときの読み直し）。`disk` は読む前に取ったディスクの印
    pub(super) fn apply_reading(
        &mut self,
        path: PathBuf,
        document: DecodedFile,
        disk: Option<DiskStamp>,
        reading: Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 言語は、ファイルの名前と読んだ中身から決めたものと、読む前の中身から決めたもの（中身で見るのは 1 行目
        // だけ）を渡し、どちらにするかは付帯情報が決める（言語のメニューで選んだものは保つ）。名前は字面と、読む
        // 仕事が解いて表に覚えた解いたパスで当て、ファイルシステムには触らない
        let language = crate::languages::detect(&path, &document.text);
        let detected_before = self.detected_before(&path, &document.text, &language, cx);
        self.send_document(
            DocumentEvent::Loaded {
                path: path.into(),
                document,
                language,
                detected_before,
                disk,
                reading,
            },
            window,
            cx,
        );
        self.log_weight(cx);
        self.refresh_file_mode(cx);
    }
}

#[cfg(test)]
thread_local! {
    /// このスレッドで、読み直すときに読む前のテキストの 1 行目を写した回数（とても長い 1 行を写していないかを数える）
    static FIRST_LINE_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// このスレッドで、読み直すときに読む前のテキストの 1 行目を写した回数
#[cfg(test)]
pub(super) fn first_line_copies() -> usize {
    FIRST_LINE_COPIES.with(std::cell::Cell::get)
}

/// 変換が終わったかを見直す間隔（[`composition_ended`]）
const COMPOSITION_POLL: Duration = Duration::from_millis(100);

/// 本文で日本語入力の変換をしている途中なら、終わる（確定するか取り消す）まで待つ。タブを閉じたら false。
/// 待ち始めるときに 1 度だけ `held` を呼ぶ（待ったことをログに書く）。
///
/// 変換中の文字はテキストに入っているが、付帯情報にも履歴にもまだ入っていない。その間に裏で尋ねた結果で
/// テキストを置き換えると、エディタコンポーネントは頼んだ範囲ではなく変換中の範囲を置き換えるので、
/// 変換中の文字と入れ替わる。待ったあとは、ふつうどおり世代で古いかを決める: 確定したなら編集で世代が進んで
/// いるので捨て（応じていないことになる）、取り消したなら世代はそのままなので当てる。保存も変換の終わりを待つ
/// （[`DocumentView::after_composition`]）。
///
/// 見るのは印があるかだけで、フォーカスは見ない（[`DocumentView::is_composing`] と違う）。上流はフォーカスが
/// 外れても印を消さず、印が残っていれば、置き換えはフォーカスによらず印の範囲に当たるため
pub(super) async fn composition_ended(
    this: &WeakEntity<DocumentView>,
    held: impl FnOnce(),
    cx: &mut AsyncWindowContext,
) -> bool {
    let mut held = Some(held);
    loop {
        let Ok(composing) = this.read_with(cx, |this, cx| this.editor.read(cx).is_composing())
        else {
            return false;
        };
        if !composing {
            return true;
        }
        if let Some(held) = held.take() {
            held();
        }
        cx.background_executor().timer(COMPOSITION_POLL).await;
    }
}
