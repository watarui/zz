//! ほかで書き換えられたファイルに、タブに戻ったときに気づく（タブを選んだ・ウインドウにフォーカスが戻った）。
//! `:e!`・パレットの「ファイルを読み直す」・文字コードを指定して開き直す（ステータスバーとパレット）で読み直す。
//!
//! 書き換えられたか・どうするか（保存していない変更がなければ読み直す・あれば知らせる。
//! やり直せる段があれば、読んだ中身が違うときだけ置き換えずに知らせる）は付帯情報が決める
//! （[`DocumentEvent::Returned`]）。ここはディスクの今の印と、やり直せる段があるかを渡し、頼まれたら読んで渡す。
//! 印を取るのも読むのも I/O ワーカーで、結果には取り始めたときの世代を添え、届くまでに保存・読み直し・編集を
//! 挟んでいたら捨てる（[`Document::is_current`](zz_core::app::document::Document::is_current)）。
//!
//! 日本語入力の変換の途中に届いた、タブに戻ったときの印とほかで書き換えられたときの読み直しは、当てずに 1 つだけ
//! 預かり、変換が終わったら今届いたものとして決め直す（[`QueuedExternalChange`]。取り消したなら当て、確定したなら
//! 捨てる）。`:e!` などで頼んだ読み込みは、変換の途中に届いたら捨てる（もう 1 度頼む）。

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use zz_core::app::document::{
    Changes, CursorKeeping, DiskStamp, DiskTicket, DocumentEffect, DocumentEvent, KeptCursor,
    QueuedExternalChange, Reading,
};
use zz_core::config::KeyStyle;
use zz_core::encoding::{DecodedFile, TextEncoding};
use zz_core::i18n::Message;
use zz_core::layout::scroll::Placement;
use zz_core::message;
use zz_core::prompt::Choices;
use zz_core::syntax::Language;
use zz_core::text::{Selection, Selections, TextSource as _};
use zz_core::vim::ModeKind;

use super::{TextTab, TextTabEvent};
use crate::host::{Answer, FileRead, LoadError, ReadAs};
use crate::notices::Shown;
use crate::rope_text::same_text;
use crate::status_parts::FileOp;

impl TextTab {
    /// タブに戻った: git の情報を読み直す（ほかでコミットしたかもしれない）。ファイルのタブなら、ディスクの今の印を
    /// I/O ワーカーで取り、届いたら付帯情報に渡す
    pub fn returned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_git(window, cx);
        let Some(path) = self.document.path() else {
            return;
        };
        // 読み書きの途中は取らない（付帯情報も応じず、読み終えた・書き終えたときに印を覚え直す）
        if self.document.file_work().is_some() {
            log::debug!("external_change.stamp_skipped reason=busy view=text_tab");
            return;
        }
        let ticket = self.document.disk_ticket();
        let stamp = self.host.check_stamp(path);
        cx.spawn_in(window, async move |this, cx| {
            let answer = stamp.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Answer::Done(disk) => this.stamp_arrived(disk, ticket, window, cx),
                Answer::Merged => log::debug!("external_change.stamp_merged view=text_tab"),
            });
        })
        .detach();
    }

    /// ファイルに触れる操作（パレットの「ファイルを読み直す」・ステータスバーとパレットの「文字コードを指定して開き
    /// 直す」）: 保存していない変更がなければ読み直し、あれば捨ててよいか尋ねてから読み直す。無題の
    /// タブには読み直すファイルがないと知らせる
    pub fn file_op(&mut self, op: FileOp, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.path().is_none() {
            self.notice_not_saved();
            cx.notify();
            return;
        }
        let encoding = match op {
            FileOp::Reopen(encoding) => encoding,
            FileOp::Reload => self.document.encoding(),
        };
        if self.document.changes() == Changes::Saved {
            self.reopen(encoding, window, cx);
            return;
        }
        let answer = crate::prompt::ask(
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

    /// `:e!`: 保存していない変更を捨てて、今の文字コードでファイルを読み直す（カーソルの行と列は保つ）
    pub(super) fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.path().is_none() {
            self.notice_not_saved();
            return;
        }
        self.reopen(self.document.encoding(), window, cx);
    }

    /// 無題のタブには、読み直すファイルがないと知らせる
    fn notice_not_saved(&mut self) {
        self.set_notice(Shown::error(&Message::new("The file has not been saved")));
    }

    /// 保存していない変更を捨てて、`encoding` でファイルを読み直す（`:e!`・ファイルを読み直す・文字コードを指定して
    /// 開き直す。カーソルの行と列は保つ）。読み終えるまでは編集と保存を止め、読んでいる間にもう 1 度頼んだら、前の
    /// 読み込みは捨てる
    fn reopen(&mut self, encoding: TextEncoding, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return;
        };
        // 書いている途中と、読み込み中のタブでは読み直さない
        if let Some(notice) = self.document.reread_blocked() {
            self.notice(notice);
            cx.notify();
            return;
        }
        // 読み終えるまで、テキストを変える編集と保存を止める
        self.send_document(DocumentEvent::ReadStarted, window, cx);
        let Some(ticket) = self.document.read_ticket() else {
            return;
        };
        let reading = self.host.read_file(&path, ReadAs::Exactly(encoding));
        cx.spawn_in(window, async move |this, cx| {
            let FileRead { stamp, file } = reading.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // あとでもう 1 度頼んだなら、そちらを待つ
                if this.document.read_ticket() != Some(ticket) {
                    log::debug!("file.read_dropped reason=superseded view=text_tab");
                    return;
                }
                if this.editor.composition().is_some() {
                    log::debug!("file.read_dropped reason=composing view=text_tab");
                    this.send_document(DocumentEvent::ReadFailed, window, cx);
                    return;
                }
                match file {
                    Ok(document) => {
                        // 知らせとログは読んだ結果の文字コードで（UTF-8 の BOM のあり・なしは、指定よりファイルに
                        // 従う）。ほかで書き換えられていたかは、読む前に取った印と比べる
                        let read_as = document.encoding.display_name();
                        let changed = this.document.changed_elsewhere(stamp);
                        log::debug!(
                            "external_change.reloaded_as encoding={} changed_elsewhere={changed} view=text_tab",
                            crate::logger::value(read_as)
                        );
                        let reading = Reading::Asked {
                            cursor: this.kept_cursor(),
                        };
                        this.apply_reading(path, document, stamp, reading, window, cx);
                        this.set_notice(Shown::info(&message!("Reopened with {}", read_as)));
                    }
                    Err(error) => {
                        this.send_document(DocumentEvent::ReadFailed, window, cx);
                        this.set_notice(Shown::error(&message!("Cannot reopen: {}", error)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// タブに戻ったときに取ったディスクの印 `disk` が届いた（`ticket` は取り始めたときの世代）: 古ければ捨て、変換の
    /// 途中なら預かり、ほかは付帯情報に渡す
    fn stamp_arrived(
        &mut self,
        disk: Option<DiskStamp>,
        ticket: DiskTicket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(ticket, "disk_stamp") {
            return;
        }
        if self.editor.composition().is_some() {
            self.queue_external_change(QueuedExternalChange::Stamp { disk, ticket });
            return;
        }
        let can_redo = self.editor.redo_steps() > 0;
        self.send_document(DocumentEvent::Returned { disk, can_redo }, window, cx);
    }

    /// ほかで書き換えられた、保存していない変更のないタブのファイルを、今の文字コードで読み直す（付帯情報の
    /// [`DocumentEffect::ReadAgain`]）。`disk` は読む前に取った印、`ticket` は頼まれたときの世代
    fn read_again(
        &mut self,
        disk: DiskStamp,
        ticket: DiskTicket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path() else {
            return;
        };
        let loading = self
            .host
            .read_file(path, ReadAs::Exactly(self.document.encoding()));
        cx.spawn_in(window, async move |this, cx| {
            let loaded = loading.await.file;
            let _ = this.update_in(cx, |this, window, cx| {
                this.read_again_arrived(loaded, disk, ticket, window, cx);
            });
        })
        .detach();
    }

    /// ほかで書き換えられたので読み直した中身 `loaded` が届いた（`disk` は読む前の印、`ticket` は頼まれたときの世代）:
    /// 古ければ捨て、変換の途中なら（読めていれば）預かり、ほかは当てる。読めなかったと知らせるのは、変換の途中でも
    /// すぐ（テキストは変えない）
    fn read_again_arrived(
        &mut self,
        loaded: Result<DecodedFile, LoadError>,
        disk: DiskStamp,
        ticket: DiskTicket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(ticket, "reload") {
            return;
        }
        // 世代が同じなら、頼んだときと同じファイル（名前を付けて保存すると、世代が進む）
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return;
        };
        match loaded {
            Ok(file) if self.editor.composition().is_some() => {
                self.queue_external_change(QueuedExternalChange::ReadAgain { file, disk, ticket });
            }
            loaded => self.apply_read_again(path, loaded, disk, window, cx),
        }
    }

    /// 変換の途中に届いた、外の変更を確かめた結果 `change` を、変換が終わるまで預かる（預かっていれば重ねて 1 つに
    /// する: [`QueuedExternalChange::merged`]）
    fn queue_external_change(&mut self, change: QueuedExternalChange) {
        let what = match change {
            QueuedExternalChange::Stamp { .. } => "disk_stamp",
            QueuedExternalChange::ReadAgain { .. } => "reload",
        };
        log::debug!("external_change.held what={what} reason=composing view=text_tab");
        self.queued_external_change = Some(match self.queued_external_change.take() {
            Some(queued) => queued.merged(change),
            None => change,
        });
    }

    /// 変換の途中に預かった、外の変更を確かめた結果を、変換が終わっていれば今届いたものとして決め直す: 尋ね始めたあとに
    /// 保存・読み直し・編集がなければ（変換を取り消した）当て、あれば（確定した）捨てる。捨てても覚えている印は古い
    /// ままなので、ほかで書き換えられた扱いが続く（保存は止まり、次に戻ったときに知らせる）
    pub(super) fn settle_external_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.composition().is_some() {
            return;
        }
        match self.queued_external_change.take() {
            None => {}
            Some(QueuedExternalChange::Stamp { disk, ticket }) => {
                self.stamp_arrived(disk, ticket, window, cx);
            }
            Some(QueuedExternalChange::ReadAgain { file, disk, ticket }) => {
                self.read_again_arrived(Ok(file), disk, ticket, window, cx);
            }
        }
    }

    /// 裏で読み直したものでテキストを置き換える。テキストが今のものと同じなら、置き換えずに印だけを渡す
    fn apply_read_again(
        &mut self,
        path: PathBuf,
        loaded: Result<DecodedFile, LoadError>,
        disk: DiskStamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            Ok(document) if same_text(self.editor.text().rope(), &document.text) => {
                log::debug!("external_change.stamp_only view=text_tab");
                self.apply_reading(path, document, Some(disk), Reading::Unchanged, window, cx);
            }
            Ok(document) => {
                log::debug!("external_change.reloaded view=text_tab");
                let reading = Reading::ChangedElsewhere {
                    cursor: self.kept_cursor(),
                };
                self.apply_reading(path, document, Some(disk), reading, window, cx);
            }
            Err(error) => {
                log::debug!("external_change.reload_failed view=text_tab");
                self.set_notice(Shown::error(&message!(
                    "Cannot reload the file changed elsewhere: {}",
                    error
                )));
                cx.notify();
            }
        }
    }

    /// 裏で尋ねた結果（`what`）が、尋ね始めたあとの保存・読み直し・編集で古くなっていないか（古ければログに書く）
    fn is_current(&self, ticket: DiskTicket, what: &str) -> bool {
        let current = self.document.is_current(ticket);
        if !current {
            log::debug!("external_change.dropped what={what} reason=superseded view=text_tab");
        }
        current
    }

    /// 読み直しても保つ、今のカーソルの行と列。Normal モードなら文字の上に置き、Vim を使わないなら終わりの空の行も
    /// 行に数える
    fn kept_cursor(&self) -> KeptCursor {
        let keeping = match (self.editor.key_style(), self.editor.mode()) {
            (KeyStyle::Plain, _) => CursorKeeping::Plain,
            (KeyStyle::Vim, ModeKind::Normal) => CursorKeeping::VimOnChar,
            (KeyStyle::Vim, _) => CursorKeeping::Vim,
        };
        KeptCursor::at(self.editor.text(), self.editor.shown_cursor(), keeping)
    }

    /// 読んだファイルを付帯情報に渡し、テキストを置き換えてもらう。`disk` は読む前に取ったディスクの印。言語は、
    /// ファイルの名前と読んだ中身から決めたものと、読む前の中身から決めたものを渡し、どちらにするかは付帯情報が
    /// 決める（言語のメニューで選んだものは保つ）
    fn apply_reading(
        &mut self,
        path: PathBuf,
        document: DecodedFile,
        disk: Option<DiskStamp>,
        reading: Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = crate::languages::detect(&path, &document.text);
        let detected_before = self.detected_before(&path, &language);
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
    }

    /// 読む前の中身から決めた言語: 読んだ中身から決めた言語 `detected` が今の言語と同じならそれ、違えば今の
    /// テキストの 1 行目の頭（言語の判定が見る所だけ）から決め直す
    fn detected_before(&self, path: &Path, detected: &Language) -> Language {
        if self.document.language() == detected {
            return detected.clone();
        }
        let text = self.editor.text();
        let head = zz_core::syntax::registry::first_line_head(text);
        crate::languages::detect(path, &text.slice(head))
    }

    /// 付帯情報に `event` を渡し、返った依頼を実行する（テキストの置き換え・カーソル・知らせ・読み直し・残し直す・
    /// 色付けし直す）。終わったら、Vim の設定を当て直し、変わったテキストと選択と見せ方を本文の画面に渡す（パレットの
    /// 見せ方の切り替え・言語のメニュー・保存も、ここを通る）
    pub fn send_document(
        &mut self,
        event: DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Event → Effect の行（`document.handled`）。打つたび・動くたびに来るもの（テキストが
        // 変わった・カーソルが動いた）は trace、ほかは debug。Event は渡すと無くなるので、形は渡す前に取る
        let quiet = matches!(
            event,
            DocumentEvent::TextChanged(_) | DocumentEvent::CursorMoved(_)
        );
        let level = if quiet {
            log::Level::Trace
        } else {
            log::Level::Debug
        };
        let shown = crate::logger::shape_at(level, &event);
        let effects = self.document.handle(event, &self.config);
        // 書式を `log::trace!`・`log::debug!` に直に書く（シナリオが探す出来事の名前を、テストが書式から集める）
        match shown {
            Some(event) if quiet => log::trace!(
                "document.handled {event} -> {} view=text_tab",
                crate::logger::shape(&effects)
            ),
            Some(event) => log::debug!(
                "document.handled {event} -> {} view=text_tab",
                crate::logger::shape(&effects)
            ),
            None => {}
        }
        let (mut reveal, mut highlight) = (false, false);
        // 読み直しで入力を区切ったときに Vim が返した依頼（最後に実行する）
        let mut requests = Vec::new();
        for effect in effects {
            match effect {
                // 読み直した中身で全体を置き換える（読み取り専用でも通す）。置き換えた版を付帯情報に渡す
                // （読み直しの結果の変化なので、保存していない変更にしない）
                DocumentEffect::Reload { text } => {
                    requests.extend(self.editor.reload(&text));
                    // 付帯情報は、次に届く版を読み直しの結果として待つので、読んだ中身が今と同じで版が変わらなくても
                    // 渡す（渡さないと、次の利用者の編集を読み直しの結果として保存済みにしてしまう）
                    self.tell_revision(self.editor.revision());
                    self.show_text(cx);
                    // 変更箇所の印の保存済みの中身を、読んだ中身にする（保存済みの中身と比べていれば比べ直す）
                    let read = self.editor.text().clone();
                    self.pane
                        .update(cx, |pane, cx| pane.saved_changed(read, cx));
                }
                DocumentEffect::MoveCursor(offset) => {
                    let offset = zz_core::text::floor_char_boundary(
                        self.editor.text(),
                        offset.min(self.editor.text().len()),
                    );
                    let cursor = Selections::single(Selection::new(offset, offset));
                    // Vim の外で置いたカーソル（返る依頼はカーソルの形だけで、描くときに読む）
                    let _ = self.editor.select(&cursor);
                    reveal = true;
                }
                DocumentEffect::CenterCursorLine => {
                    self.pane
                        .update(cx, |pane, cx| pane.place_cursor_line(Placement::Center, cx));
                }
                DocumentEffect::ReadAgain { disk, ticket } => {
                    self.read_again(disk, ticket, window, cx);
                }
                DocumentEffect::Persist => cx.emit(TextTabEvent::PersistRequested),
                DocumentEffect::Notify(notice) => self.notice(notice),
                // 言語が変わった: 本文の画面に今の言語で色を付け直してもらう
                DocumentEffect::Highlight => highlight = true,
            }
        }
        if highlight {
            self.send_text(cx);
        }
        // Vim の設定は付帯情報から決まるので、当て直す（言語を替えたらリストを続けるかと `gc` の注釈の記号、名前を
        // 付けて保存したら `"%` のファイルの名前、`:set ts` なら `>>` と Insert モードの Tab の幅）
        let settings = self
            .document
            .vim_settings(&self.config, crate::registry::leader(&self.config));
        self.editor.set_settings(settings);
        // プレビュー・表で見せるか（言語・表示の切り替え）を合わせる
        self.sync_body(window, cx);
        self.show_selections(cx);
        if reveal {
            self.pane.update(cx, super::TextPane::reveal_cursor);
        }
        let options = self.pane_options();
        self.pane
            .update(cx, |pane, cx| pane.set_options(options, cx));
        if !requests.is_empty() {
            self.run_requests(requests, window, cx);
        }
        cx.notify();
    }
}
