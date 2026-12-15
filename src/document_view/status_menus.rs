//! ステータスバーの右側の項目（言語・改行コード・文字コード・読み取り専用）。部品はテキストのタブと共に使う
//! [`crate::status_parts`]。
//!
//! それぞれクリックするとメニューが開き、選ぶと変えられる。同じ操作はコマンドパレットにも並べる。
//! 付帯情報（言語・改行コード・文字コード・読み取り専用）は [`DocumentEvent`] で付帯情報の状態機械に渡す。
//! 開き直しはファイルに触れるので、ここ（Shell）で I/O ワーカーに頼み、届いてから当てる。

use gpui_kit::{AnyElement, Context, Window};
use zz_core::app::document::{Changes, DiskStamp, DocumentEvent, ReadTicket, Reading};
use zz_core::encoding::{DecodedFile, TextEncoding};
use zz_core::i18n::Message;
use zz_core::message;
use zz_core::prompt::Choices;

use super::notices::Shown;
use super::{Body, DocumentView};
use crate::host::LoadError;
use crate::prompt;
use crate::status_parts::{Reopen, StatusBody};

/// ファイルに触れる操作（メニューとコマンドパレットから）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    /// 文字コードを指定して開き直す
    Reopen(TextEncoding),
    /// 今の文字コードで読み直す（パレットの「ファイルを読み直す」。Vim の `:e!` と違い、保存していない変更が
    /// あれば確かめる）
    Reload,
}

impl DocumentView {
    pub fn file_op(&mut self, op: FileOp, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.path().is_none() {
            self.show_notice(Shown::error(&Message::new("The file has not been saved")));
            cx.notify();
            return;
        }
        match op {
            FileOp::Reopen(encoding) => self.confirm_reopen(encoding, window, cx),
            FileOp::Reload => self.confirm_reopen(self.document.encoding(), window, cx),
        }
        cx.notify();
    }

    /// 保存していない変更があれば確かめてから開き直す
    fn confirm_reopen(
        &mut self,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.changes() == Changes::Saved {
            self.reopen(encoding, window, cx);
            return;
        }
        let answer = prompt::ask(
            &format!("Reopen with {}?", encoding.display_name()),
            Some("Unsaved changes will be lost."),
            &Choices::lose_or_cancel("Reopen"),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.affirms() {
                let _ = this.update_in(cx, |this, window, cx| this.reopen(encoding, window, cx));
            }
        })
        .detach();
    }

    /// 開いたばかりの仮の画面で、裏で読み始めた（読み終えたら、同じ画面に読んだものを入れる。それまでは読み込み中と
    /// 出し、編集と保存と読み直しを止める）。読み終えたときに確かめる、この読み込みの番号を返す
    pub fn start_loading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ReadTicket> {
        self.send_document(DocumentEvent::OpeningStarted, window, cx);
        cx.notify();
        self.document.read_ticket()
    }

    /// 今待っている読み込みの番号（[`Document::read_ticket`](zz_core::app::document::Document::read_ticket)）
    pub fn read_ticket(&self) -> Option<ReadTicket> {
        self.document.read_ticket()
    }

    /// `encoding` で裏で読み直す（`:e!`・パレットの「ファイルを読み直す」・文字コードを指定して開き直す）。読み終える
    /// までは編集と保存を止め、読んだら置き換える。読んでいる間にもう 1 度頼んだら、前の読み込みは捨てる
    pub(super) fn reopen(
        &mut self,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            return;
        };
        // 書いている途中（書き終えてから頼んでもらう）と、読み込み中のタブでは読み直さない
        if let Some(notice) = self.document.reread_blocked() {
            self.show_notice(&notice);
            cx.notify();
            return;
        }
        // 読み終えるまで、テキストを変える編集と保存を止める（ステータスバーに読み込み中と出す）
        self.send_document(DocumentEvent::ReadStarted, window, cx);
        let Some(ticket) = self.document.read_ticket() else {
            return;
        };
        // ディスクの印は読む前に取る（次の保存は、読み直したものと比べる）
        let reading = self
            .host
            .read_file(&path, crate::host::ReadAs::Exactly(encoding));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let crate::host::FileRead {
                stamp: disk,
                file: loaded,
                ..
            } = reading.await;
            // タブを閉じていれば何もしない
            let held = || log::debug!("external_change.held what=reopen reason=composing");
            if !super::external_change::composition_ended(&this, held, cx).await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                // あとでもう 1 度頼んだなら、そちらを待つ
                if this.document.read_ticket() != Some(ticket) {
                    log::debug!("file.read_dropped reason=superseded");
                    return;
                }
                this.apply_reopen(path, disk, loaded, window, cx);
            });
        })
        .detach();
    }

    /// 裏で読んだもので開き直す（読めなければ知らせる）。`disk` は読む前に取った印
    fn apply_reopen(
        &mut self,
        path: std::path::PathBuf,
        disk: Option<DiskStamp>,
        loaded: Result<DecodedFile, LoadError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            Ok(document) => {
                // 読んだあとにほかで書き換えられていたか（ログに書く）。読む前に取った印と比べる（取り直すと、
                // 間に書き換えられたとき、読み直しの印とログの値が食い違う）
                let changed = self.document.changed_elsewhere(disk);
                // 知らせとログは読んだ結果の文字コードで（UTF-8 の BOM のあり・なしは、指定よりファイルに従う）
                let read_as = document.encoding.display_name();
                log::debug!(
                    "external_change.reloaded_as encoding={} changed_elsewhere={changed}",
                    crate::logger::value(read_as)
                );
                // カーソルは、読み終えたときのもの（読んでいる間に動かしたなら、動かした所）を保つ
                let reading = Reading::Asked {
                    cursor: self.kept_cursor(cx),
                };
                self.apply_reading(path, document, disk, reading, window, cx);
                self.show_notice(Shown::info(&message!("Reopened with {}", read_as)));
            }
            Err(error) => {
                self.send_document(DocumentEvent::ReadFailed, window, cx);
                self.show_notice(Shown::error(&message!("Cannot reopen: {}", error)));
            }
        }
        cx.notify();
    }

    /// ステータスバーの右側のメニュー（読み取り専用・言語・改行コード・文字コード）
    pub(super) fn render_status_menus(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // 差分の一覧は保存するファイルではないので、言語・改行コード・文字コードは出さない
        if self.is_diff_listing() {
            return Vec::new();
        }
        let body = match self.body {
            Body::Table(_) => StatusBody::Table,
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => StatusBody::Text,
        };
        let reopen = Reopen::Offered(|view: &mut Self, encoding, window, cx| {
            view.file_op(FileOp::Reopen(encoding), window, cx);
        });
        crate::status_parts::document_items(
            &self.document,
            &self.config,
            body,
            reopen,
            Self::send_document,
            cx,
        )
    }
}
