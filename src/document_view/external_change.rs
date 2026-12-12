//! ほかで書き換えられたファイルに、タブに戻ったときに気づく（タブを選んだ・ウインドウにフォーカスが戻った・
//! 起動して選んでいるタブを見せた）。
//!
//! 書き換えられたか・どうするか（保存していない変更がなければ読み直す・あれば知らせる。やり直せる段があれば、読んだ
//! 中身が違うときだけ置き換えずに知らせる）は付帯情報が決める（[`DocumentEvent::Returned`]。比べ方は保存の前の判定と
//! 同じ）。ここはディスクの今の印と、元に戻す履歴にやり直せる段があるかを渡し、頼まれたら読んで中身を比べて渡す。
//!
//! ファイルの見張り（watcher）は使わない。印を取る（stat する）のは、ファイルのタブに戻るたびに 1 回。印を取るのも
//! 読み直すのも裏のスレッドでする（つながらないネットワークのファイルシステムでも、ウインドウを切り替えるだけで
//! 画面が止まらない）。結果には取り始めたときの付帯情報の世代（[`DiskTicket`]）を添え、届くまでに保存・読み直し・
//! 編集を挟んでいたら捨てる（保存の前に取った印を保存のあとで比べると、保存した自分の書き込みをほかの書き換えと
//! 見誤る。読み直しが届くまでに打った文字を、読み直しで消してしまう）。古いかを決めるのは付帯情報
//! （[`Document::is_current`](zz_core::app::document::Document::is_current)。読み直しの世代も付帯情報が頼むときに
//! 添える）で、捨てた読み直しには応じていないことになり、次に戻ったときに同じ書き換えでもやり直す。
//!
//! 保存の前の判定（`judge_save`）だけは画面のスレッドで印を取る: 書く直前の印と比べないと、その間のほかの書き換えを
//! 上書きする。`:` のパレットを閉じたときは、ここで確かめ始めてから Ex のコマンドを当てる順のまま。`:w` は届いて
//! いない確かめの結果を待たず、自分で今の印を取って決める（古い判定で書かない）。

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::{AsyncWindowContext, Context, WeakEntity, Window};
use zz_core::app::document::{DiskStamp, DiskTicket, DocumentEvent, KeptCursor, Reading};
use zz_core::encoding::DecodedFile;
use zz_core::message;
use zz_core::text::{TextSource as _, line_end};
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::notices::Shown;
use crate::file::LoadError;
use crate::rope_text::{RopeText, same_text};

impl DocumentView {
    /// タブに戻った: ファイルのタブなら、ディスクの今の印を裏で取り、届いたら付帯情報に渡す
    pub(super) fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path() else {
            return;
        };
        let ticket = self.document.disk_ticket();
        let stamp = self.host.disk_stamp_in_background(path);
        cx.spawn_in(window, async move |this, cx| {
            let disk = stamp.await;
            // タブを閉じていれば何もしない
            if !composition_ended(&this, "disk_stamp", cx).await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.is_stale(ticket, "disk_stamp") {
                    let can_redo = this.history.history().can_redo();
                    this.send_document(DocumentEvent::Returned { disk, can_redo }, window, cx);
                }
            });
        })
        .detach();
    }

    /// zz 自身がこのタブのファイル（設定ファイル）に値を書いた（初期設定・テーマの選択。保存していない変更のない
    /// タブ）: ディスクの今の印を取ってから中身を裏で読み、届いたら置き換える。知らせは書いた側が出すので、ここは
    /// 「ほかで書き換えられた」と知らせない（[`Reading::OwnWrite`]）。届くまでに編集などを挟んでいたら捨てる（次に
    /// タブに戻ったときに、ほかの書き換えとして扱う）
    pub fn read_own_write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return;
        };
        let ticket = self.document.disk_ticket();
        let encoding = self.document.encoding();
        let host = self.host.clone();
        let stamp = host.disk_stamp_in_background(&path);
        cx.spawn_in(window, async move |this, cx| {
            let disk = stamp.await;
            let loaded = host.load_file_as_in_background(&path, encoding).await;
            if !composition_ended(&this, "own_write", cx).await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if this.is_stale(ticket, "own_write") {
                    return;
                }
                let (Some(disk), Ok(document)) = (disk, loaded) else {
                    log::debug!("external_change.own_write_unread");
                    return;
                };
                let reading = if same_text(this.editor.read(cx).text(), &document.text) {
                    Reading::Unchanged
                } else {
                    Reading::OwnWrite {
                        cursor: this.kept_cursor(cx),
                    }
                };
                log::debug!("external_change.own_write_read");
                this.apply_reading(path, document, Some(disk), reading, window, cx);
            });
        })
        .detach();
    }

    /// ほかで書き換えられた、保存していない変更のないタブのファイルを、今の文字コードで裏で読み直す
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
            .load_file_as_in_background(&path, self.document.encoding());
        cx.spawn_in(window, async move |this, cx| {
            let loaded = loading.await;
            if !composition_ended(&this, "reload", cx).await {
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
    /// 文字の上に置く。カーソルは Vim のもの（Visual モードなら選択の動かしていた側の端、検索バーが一致を選んだ
    /// ままなら一致の頭。[`Self::shown_cursor`]）で、エディタコンポーネントのカーソル（選択の後ろの端）ではない
    pub(super) fn kept_cursor(&self, cx: &Context<Self>) -> KeptCursor {
        let editor = self.editor.read(cx);
        let on_char = self.active_vim_mode() == Some(ModeKind::Normal);
        KeptCursor::at(&RopeText(editor.text()), self.shown_cursor(cx), on_char)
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
        // だけ）を渡し、どちらにするかは付帯情報が決める（言語のメニューで選んだものは保つ）
        let language = crate::languages::detect(&path, &document.text);
        let detected_before = {
            let text = RopeText(self.editor.read(cx).text());
            crate::languages::detect(&path, &text.slice(0..line_end(&text, 0)))
        };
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
        self.refresh_file_mode();
    }
}

/// 変換が終わったかを見直す間隔（[`composition_ended`]）
const COMPOSITION_POLL: Duration = Duration::from_millis(100);

/// 本文で日本語入力の変換をしている途中なら、終わる（確定するか取り消す）まで待つ。タブを閉じたら false。
///
/// 変換中の文字はテキストに入っているが、付帯情報にも履歴にもまだ入っていない。その間に裏で尋ねた結果
/// （`what`）でテキストを置き換えると、エディタコンポーネントは頼んだ範囲ではなく変換中の範囲を置き換えるので、
/// 変換中の文字と入れ替わる。待ったあとは、ふつうどおり世代で古いかを決める: 確定したなら編集で世代が進んで
/// いるので捨て（応じていないことになる）、取り消したなら世代はそのままなので当てる。
///
/// 見るのは印があるかだけで、フォーカスは見ない（[`DocumentView::is_composing`] と違う）。上流はフォーカスが
/// 外れても印を消さず、印が残っていれば、置き換えはフォーカスによらず印の範囲に当たるため
async fn composition_ended(
    this: &WeakEntity<DocumentView>,
    what: &str,
    cx: &mut AsyncWindowContext,
) -> bool {
    let mut told = false;
    loop {
        let Ok(composing) = this.read_with(cx, |this, cx| this.editor.read(cx).is_composing())
        else {
            return false;
        };
        if !composing {
            return true;
        }
        if !told {
            log::debug!("external_change.held what={what} reason=composing");
            told = true;
        }
        cx.background_executor().timer(COMPOSITION_POLL).await;
    }
}
