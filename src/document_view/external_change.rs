//! ほかで書き換えられたファイルに、タブに戻ったときに気づく（タブを選んだ・ウインドウにフォーカスが戻った・
//! 起動して選んでいるタブを見せた）。
//!
//! 書き換えられたか・どうするか（保存していない変更がなければ読み直す・あれば知らせる）は付帯情報が決める
//! （[`DocumentEvent::Returned`]。比べ方は保存の前の判定と同じ）。ここはディスクの今の印を取って渡し、
//! 頼まれたら読み直す。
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

use gpui_kit::{Context, Window};
use zz_core::app::document::{DiskStamp, DiskTicket, DocumentEvent, Reading};
use zz_core::encoding::DecodedFile;

use super::DocumentView;
use super::notices::Severity;
use crate::file::LoadError;
use crate::i18n::tf;
use crate::rope_text::RopeText;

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
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.is_stale(ticket, "disk stamp") {
                    this.send_document(DocumentEvent::Returned { disk }, window, cx);
                }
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
            Ok(document) if *self.text(cx) == *document.text => {
                log::debug!("external change: only the disk stamp changed, the text is the same");
                self.apply_reading(path, document, Some(disk), Reading::Unchanged, window, cx);
            }
            Ok(document) => {
                log::debug!("external change: reloaded a tab without unsaved changes");
                let cursor = {
                    let editor = self.editor.read(cx);
                    zz_core::cli::position_at(&RopeText(editor.text()), editor.cursor())
                };
                let reading = Reading::ChangedElsewhere { cursor };
                self.apply_reading(path, document, Some(disk), reading, window, cx);
            }
            Err(error) => {
                log::debug!("external change: cannot reload a tab without unsaved changes");
                self.show_notice_text(
                    tf!("Cannot reload the file changed elsewhere: {}", error),
                    Severity::Error,
                );
                cx.notify();
            }
        }
    }

    /// 裏で尋ねた結果（`what`）が、尋ね始めたあとの保存・読み直し・編集で古くなったか（決めるのは付帯情報。
    /// 古ければ捨てるので、ログに書く）
    fn is_stale(&self, ticket: DiskTicket, what: &str) -> bool {
        let stale = !self.document.is_current(ticket);
        if stale {
            log::debug!(
                "external change: dropped the {what} asked before a save, a reload or an edit"
            );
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
        // テキストが同じなら言語はそのまま（付帯情報も今の言語を使う）なので、判定し直さない
        let language = match reading {
            Reading::Unchanged => self.document.language().clone(),
            Reading::Asked | Reading::ChangedElsewhere { .. } => {
                crate::languages::detect(&path, &document.text)
            }
        };
        self.send_document(
            DocumentEvent::Loaded {
                path,
                document,
                language,
                disk,
                reading,
            },
            window,
            cx,
        );
        self.log_soft_wrap_off_for_size(cx);
        self.refresh_file_mode();
    }
}
