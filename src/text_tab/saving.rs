//! 保存と、名前を付けて保存。
//!
//! 決まりは文書の画面と同じで、判定と書くバイト列は付帯情報が決める: 自分のファイルへの保存を通すかは
//! [`Document::judge_save`](zz_core::app::document::Document::judge_save)、書いてよい条件は
//! [`Document::write_if`](zz_core::app::document::Document::write_if)、書くバイト列（末尾の改行・改行コード・
//! 文字コード）は [`Document::save_bytes`](zz_core::app::document::Document::save_bytes)。書くのは I/O ワーカー
//! （[`Host::save_file`](crate::host::Host::save_file)）で、書く直前にほかで書き換えられていないかを確かめる。
//!
//! 書いている間の編集は通し、書き終えてもその編集は保存していない変更のまま（末尾の改行は、書いている間に編集
//! しなかったときだけ本文に足す）。書いている間・日本語入力の変換の途中に頼まれたこのタブのファイルへの保存は 1 つだけ
//! 預かり（[`QueuedSave`]）、書き終えて変換も終わってから、段取りをはじめからする。
//!
//! 保存先が自分のファイルかは、パスの字面で比べる（別の名前で同じファイルを指していても、別のファイルとして書く）。
//!
//! 書いている間にタブを閉じても、書くことは書く。書けなかったこと・書かなかったことは、閉じたあとにウインドウが
//! 知らせる（書いている保存と写しを [`WriteWatches`](crate::host::WriteWatches) で覚え、閉じるときに渡す）。

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Context, Window};
use zz_core::app::document::{
    AfterSave, Changes, DocumentEvent, DocumentNotice, FileWork, FinalNewlineAdded,
    NOT_CLOSED_TEXT_CHANGED, NotWritten, QueuedSave, SaveBytes, SaveForce, SaveVerdict, Verdict,
    WriteIf, WriteTarget, saved_notice,
};
use zz_core::config::KeyStyle;
use zz_core::encoding::{OriginalLineEndings, TextEncoding};
use zz_core::message;
use zz_core::text::RopeText;
use zz_core::text::history::{EmptyLastLine, Revision};
use zz_core::vim::Overwrite;

use super::{TextTab, TextTabEvent};
use crate::host::{
    HostFuture, NotSaved, ParentFolder, SaveHow, SessionText, WriteOutcome, WriteWatch, Written,
};
use crate::notices::Shown;
use crate::text_pane::ChangeBase;

/// 裏で書いている保存: 書き始めたときに決めて、書き終えたときに使うもの（[`TextTab::write_ended`]）
pub(super) struct Writing {
    path: PathBuf,
    /// 書いたテキストの版（書き終えたときの版と比べて、書いている間に編集したかを見る）
    revision: Revision,
    encoding: TextEncoding,
    final_newline: FinalNewlineAdded,
    original_line_endings: Option<OriginalLineEndings>,
    after: AfterSave,
    /// 書く条件（押し切って書いたなら、ほかの変更を上書きしたかをログに書く）
    condition: WriteIf,
    outcome: WriteOutcome,
    /// `:wa` で書いているなら、ほかで書き換えられていて書かなかったことを知らせる先（このタブでは知らせない）
    changed_elsewhere: Option<ChangedElsewhere>,
    /// 書き終えたことの合図（[`TextTab::write_finished`]）。送る側は送らずに、書き終えて `Writing` を捨てるときに
    /// 一緒に落ちて、受け口を閉じる。受け口は、待つ側に写しを渡すために持つ
    finished: (smol::channel::Sender<()>, smol::channel::Receiver<()>),
    /// 書いたテキスト（末尾に足した改行は入れない。書けたら、変更箇所の印の比べる相手にする）
    text: RopeText,
}

/// `:wa` で、ほかで書き換えられていて書かなかったことを知らせる先
pub type ChangedElsewhere = Box<dyn FnOnce()>;

impl TextTab {
    /// 保存する（保存のショートカット・メニュー・パレット）。無題のタブなら保存先を尋ねる
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_checked(AfterSave::Stay, SaveForce::Unforced, window, cx);
    }

    /// 保存する。読んだあとにほかで書き換えられていても上書きする（パレットの「保存（ほかの変更を上書き）」）
    pub fn save_overwriting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_checked(AfterSave::Stay, SaveForce::OtherChanges, window, cx);
    }

    /// 保存先を尋ねて保存する（差分の一覧なら止める）
    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses_to_save() {
            cx.notify();
            return;
        }
        self.ask_and_save(AfterSave::Stay, Overwrite::Unforced, window, cx);
    }

    /// `:wa` から書く。ほかで書き換えられていて書かなかったら、このタブでは知らせずに `changed_elsewhere` を呼ぶ
    pub fn write_in_batch(
        &mut self,
        overwrite: Overwrite,
        changed_elsewhere: ChangedElsewhere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let writing_before = self.writing.is_some();
        self.save_checked(AfterSave::Stay, SaveForce::from(overwrite), window, cx);
        if !writing_before && let Some(writing) = self.writing.as_mut() {
            writing.changed_elsewhere = Some(changed_elsewhere);
        }
    }

    /// 書いている保存と写しの合図と結果を渡す（タブを閉じるとき。ウインドウが、書けなかったら知らせる）
    pub fn take_write_watches(&mut self) -> Vec<WriteWatch> {
        self.write_watches.take()
    }

    /// 裏で書いている途中の保存と `:w ファイル` の写しの結果の置き場（終了するとき・ウインドウを閉じるときに
    /// Workspace が待つ）
    pub fn writes_in_flight(&self) -> impl Iterator<Item = WriteOutcome> + '_ {
        self.write_watches.in_flight()
    }

    /// 終了するとき・ウインドウを閉じるときに、セッションに残す中身（[`Self::session_parts`] と同じだが、保存して
    /// いない変更として本文ごと残す。裏で書いている保存を書き終える前にプロセスが終わると、ファイルが書きかけになり
    /// うるため）。残さないタブは `None`
    pub fn session_parts_while_writing(
        &self,
    ) -> Option<(zz_core::app::document::Snapshot, Option<SessionText>, usize)> {
        let (mut snapshot, text, cursor) = self.session_parts()?;
        snapshot.changes = Changes::Unsaved;
        let text = text.unwrap_or_else(|| self.session_text());
        Some((snapshot, Some(text), cursor))
    }

    /// 裏で書いている保存を書き終えたら（書けなかったときも、タブを閉じたときも）終わる Future。書いていなければ
    /// `None`。書き終えてから、閉じるかを決め直すのに使う（[`CloseCheck::AfterWriting`]。Workspace）。終わるのは、
    /// 書き終えた処理（[`Self::write_ended`]）を済ませたあとの、次の仕事の番
    ///
    /// [`CloseCheck::AfterWriting`]: zz_core::app::document::CloseCheck::AfterWriting
    pub fn write_finished(&self) -> Option<impl Future<Output = ()> + use<>> {
        let finished = self.writing.as_ref()?.finished.1.clone();
        Some(async move {
            // 送る側は送らずに落ちるだけなので、`recv` は書き終えたときに `Err` で終わる
            let _ = finished.recv().await;
        })
    }

    /// 終了する・ウインドウを閉じるとき（裏の保存を待ったあと）: 書けた保存を付帯情報にだけ当て、セッションに保存済みの
    /// ファイルとして残す。本文・画面・知らせは変えない
    pub fn settle_write_on_quit(&mut self) {
        let Some(writing) = self.writing.take() else {
            return;
        };
        let Some(Ok(written)) = writing.outcome.take() else {
            return;
        };
        log::debug!("file.write_settled_on_quit view=text_tab");
        let detected = crate::languages::detect_path(&writing.path);
        let _ = self.document.handle(
            DocumentEvent::Saved {
                path: writing.path.into(),
                revision: writing.revision,
                encoding: writing.encoding,
                original_line_endings: writing.original_line_endings,
                detected,
                disk: written.disk,
            },
            &self.config,
        );
    }

    /// 保存して、保存できたら `after` をする（Vim の `!` は、ほかで書き換えられていても書く）
    pub(super) fn save_then(
        &mut self,
        after: AfterSave,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_checked(after, SaveForce::from(overwrite), window, cx);
    }

    /// `:x` `ZZ` で失うものがないときに閉じる。読んだ・保存したことのあるファイルがほかで消えていたら、作り直さずに、
    /// 知らせて閉じる（[`Document::file_gone`](zz_core::app::document::Document::file_gone)）。消えたかは調べる仕事で
    /// 確かめ、届いてから閉じる（印を覚えていないタブは、調べずにすぐ閉じる）。待っている間に本文が変わったら、
    /// 閉じずに `:x` をやめる（打った文字を失わない）
    pub(super) fn close_unless_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .document
            .path()
            .filter(|_| self.document.disk().stamp().is_some())
            .map(Path::to_path_buf);
        let Some(path) = path else {
            cx.emit(TextTabEvent::CloseRequested);
            return;
        };
        let probed = self.host.probe(&path);
        let generation = self.document.generation();
        cx.spawn_in(window, async move |this, cx| {
            let probed = probed.await;
            let _ = this.update(cx, |this, cx| {
                if this.document.generation() != generation {
                    log::debug!("file.exit_dropped reason=text_changed view=text_tab");
                    return;
                }
                if this.document.file_gone(probed.stamp()) {
                    log::debug!("file.exit_unwritten reason=gone view=text_tab");
                    cx.emit(TextTabEvent::CloseWithNotice(
                        DocumentNotice::ClosedFileGone,
                    ));
                } else {
                    cx.emit(TextTabEvent::CloseRequested);
                }
            });
        })
        .detach();
    }

    /// 保存して、保存できたら `after` をする。保存先がなければ尋ねる。書いている途中・変換の途中なら預かる。
    /// 差分の一覧なら書かない（`:wq` は、失うものがないので閉じる）
    fn save_checked(
        &mut self,
        after: AfterSave,
        force: SaveForce,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_diff_listing() && after == AfterSave::Close {
            cx.emit(TextTabEvent::CloseRequested);
            return;
        }
        if self.refuses_to_save() {
            cx.notify();
            return;
        }
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            self.ask_and_save(after, force.overwrite(), window, cx);
            return;
        };
        let verdict = self.document.judge_save(force);
        if verdict == SaveVerdict::AfterWriting || self.editor.composition().is_some() {
            self.queue_save(QueuedSave { after, force });
            return;
        }
        // `:wq` で、読み取り専用・読み込み中で書けないが、書くもの（保存していない変更）もないなら、書かずに閉じる
        if after == AfterSave::Close
            && self.document.changes() == Changes::Saved
            && !verdict.writes()
        {
            cx.emit(TextTabEvent::CloseRequested);
            return;
        }
        match verdict {
            SaveVerdict::ReadOnly => self.notice(DocumentNotice::SaveBlocked),
            SaveVerdict::Reading => self.notice(DocumentNotice::FileLoading),
            SaveVerdict::AfterWriting => self.queue_save(QueuedSave { after, force }),
            SaveVerdict::Write => {
                let condition = self.document.write_if(force);
                self.write_to(path, condition, force.overwrite(), after, window, cx);
            }
        }
        cx.notify();
    }

    /// 書いている間・変換の途中に頼まれた保存を預かる（預かっていれば重ねる）
    fn queue_save(&mut self, queued: QueuedSave) {
        log::debug!("file.save_queued view=text_tab");
        self.queued_save = Some(match self.queued_save {
            Some(earlier) => earlier.merged(queued),
            None => queued,
        });
    }

    /// 預かった保存があり、書いている途中でも変換の途中でもなければ、段取りをはじめからする
    pub(super) fn run_queued_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing.is_some() || self.editor.composition().is_some() {
            return;
        }
        if let Some(queued) = self.queued_save.take() {
            self.save_checked(queued.after, queued.force, window, cx);
        }
    }

    /// 保存先を尋ねて保存し、保存できたら `after` をする。今のファイルを選んだら、保存と同じ段取りで書く。ダイアログの
    /// 始めのフォルダは、基準のフォルダ（[`crate::host::base_directory`]）が届いてから決まる（それまでダイアログは
    /// 出さない。文書の画面と同じ）
    fn ask_and_save(
        &mut self,
        after: AfterSave,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = crate::host::base_directory(self.host.as_ref(), self.document.path());
        let suggested = self.document.suggested_name(self.editor.text());
        cx.spawn_in(window, async move |this, cx| {
            let directory = directory.await;
            let Ok(answer) = this.update(cx, |_, cx| {
                cx.prompt_for_new_path(&directory, Some(&suggested))
            }) else {
                return;
            };
            let Ok(Ok(Some(path))) = answer.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.save_to_path(path, WriteIf::Always, overwrite, after, window, cx);
            });
        })
        .detach();
    }

    /// `:sav ファイル`: そのファイルに書いて、このタブをそのファイルにする（名前をパスにしてから続ける）
    pub(super) fn save_as_name(
        &mut self,
        name: &str,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuses_to_save() {
            return;
        }
        let condition = WriteIf::vacant_unless_forced(overwrite);
        self.with_resolved_name(
            name,
            move |this, path, window, cx| {
                this.save_to_path(path, condition, overwrite, AfterSave::Stay, window, cx);
            },
            window,
            cx,
        );
    }

    /// `:w ファイル`: このタブの名前・保存した版を変えずに、テキストをそのファイルに書く。今のファイルなら `:w` と
    /// 同じ。無題のタブなら `:sav` と同じ
    pub(super) fn write_copy_named(
        &mut self,
        name: &str,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuses_to_save() {
            return;
        }
        if self.document.path().is_none() {
            self.save_as_name(name, overwrite, window, cx);
            return;
        }
        self.with_resolved_name(
            name,
            move |this, path, window, cx| {
                if this.document.path() == Some(path.as_path()) {
                    this.save_then(AfterSave::Stay, overwrite, window, cx);
                    return;
                }
                this.write_copy_to(path, overwrite, cx);
            },
            window,
            cx,
        );
    }

    /// 名前を付けて保存の、パスが決まったあと: 今のファイルなら保存と同じ段取りで、ほかの名前なら `condition` で書く
    fn save_to_path(
        &mut self,
        path: PathBuf,
        condition: WriteIf,
        overwrite: Overwrite,
        after: AfterSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.path() == Some(path.as_path()) {
            self.save_then(after, overwrite, window, cx);
            return;
        }
        if self.refuse_while_busy() {
            cx.notify();
            return;
        }
        self.write_to(path, condition, overwrite, after, window, cx);
        cx.notify();
    }

    /// `:e` `:sav` `:w` に書かれた名前をパスにする（[`crate::host::resolve_name`]。`:r` と同じ。相対パスは、今のファイルの
    /// フォルダがあればそこから、なければホームのフォルダから。基準のフォルダは、届いてから決まる）
    pub fn resolve_name(&self, name: &str) -> HostFuture<PathBuf> {
        crate::host::resolve_name(self.host.as_ref(), self.document.path(), name)
    }

    /// 書かれた名前をパスにし（[`Self::resolve_name`]）、届いたら `then` をする（閉じたタブには何もしない）
    fn with_resolved_name(
        &self,
        name: &str,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resolving = self.resolve_name(name);
        cx.spawn_in(window, async move |this, cx| {
            let path = resolving.await;
            let _ = this.update_in(cx, |this, window, cx| then(this, path, window, cx));
        })
        .detach();
    }

    /// 書いている・読んでいる途中なら、知らせて真（別の名前への保存は、書き終えるまで・読み終えるまで止める）
    fn refuse_while_busy(&mut self) -> bool {
        match self.document.file_work() {
            Some(FileWork::Writing) => self.notice(DocumentNotice::FileSaving),
            Some(FileWork::Reading) => self.notice(DocumentNotice::FileLoading),
            None => return false,
        }
        true
    }

    /// 本文を書くバイト列にする（`Err` なら、その文字コードで書けない字があると知らせてある）
    fn bytes_to_write(
        &mut self,
    ) -> Option<(Arc<[u8]>, FinalNewlineAdded, Option<OriginalLineEndings>)> {
        let text = self.whole_text();
        // 空にしてから入れ直したテキストは、Vim が行として数えている終わりの空の行にも改行を付ける
        let counts_trailing_line = match self.editor.key_style() {
            KeyStyle::Vim => self.editor.vim().empty_last_line() == EmptyLastLine::Counted,
            KeyStyle::Plain => false,
        };
        let saved = match self
            .document
            .save_bytes(&text, counts_trailing_line, &self.config)
        {
            Ok(saved) => saved,
            Err(error) => {
                let error = crate::host::SaveError::Encode(error);
                self.set_notice(Shown::error(&message!("Cannot save: {}", error)));
                return None;
            }
        };
        let SaveBytes {
            bytes,
            final_newline,
            original_line_endings,
        } = saved;
        let encoded = match bytes {
            Cow::Owned(encoded) => Some(encoded),
            Cow::Borrowed(_) => None,
        };
        // 変えるものがなければ、全文の写しをそのまま渡す（写し直さない）
        let payload: Arc<[u8]> = match encoded {
            Some(encoded) => Arc::from(encoded),
            None => Arc::<[u8]>::from(text),
        };
        Some((payload, final_newline, original_line_endings))
    }

    /// `path` に裏で書き始め、書けたら `after` をする（読み取り専用のタブのファイルへは、`Overwrite::Forced` で
    /// なければ書かない）。I/O ワーカーが、書く直前に `condition` を確かめる
    fn write_to(
        &mut self,
        path: PathBuf,
        condition: WriteIf,
        overwrite: Overwrite,
        after: AfterSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = if self.document.path() == Some(path.as_path()) {
            WriteTarget::OwnFile
        } else {
            WriteTarget::OtherFile
        };
        if self.document.judge_write(target, overwrite) == Verdict::Block {
            self.notice(DocumentNotice::SaveBlocked);
            return;
        }
        if self.refuse_while_busy() {
            return;
        }
        // 保存の前と後の打鍵を 1 段にまとめない（保存した版を履歴に残し、元に戻して保存した時に戻れるように）
        let revision = self.editor.seal();
        let Some((payload, final_newline, original_line_endings)) = self.bytes_to_write() else {
            return;
        };
        // 新しいファイルのタブを自分のファイルへ保存するなら、親のフォルダを作る
        let parent = if self.document.is_new_file() && target == WriteTarget::OwnFile {
            ParentFolder::Create
        } else {
            ParentFolder::Existing
        };
        self.send_document(DocumentEvent::WriteStarted(revision), window, cx);
        let outcome = WriteOutcome::default();
        let watched = self.write_watches.watch(&path, &outcome);
        let how = SaveHow { condition, parent };
        let written = self.host.save_file(&path, payload, how, outcome.clone());
        self.writing = Some(Writing {
            path,
            revision,
            encoding: self.document.encoding(),
            final_newline,
            original_line_endings,
            after,
            condition,
            outcome,
            changed_elsewhere: None,
            finished: smol::channel::bounded(1),
            text: self.editor.text().clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            written.await;
            drop(watched);
            // タブを閉じていれば何もしない（書くことは書いた。書けなかったらウインドウが知らせる）
            let _ = this.update_in(cx, Self::write_ended);
        })
        .detach();
    }

    /// 裏で書き終えた: 書けたら保存済みにして `after` をし、書けなければ知らせる。預かった保存があれば、そのあとで
    /// 段取りをはじめからする
    fn write_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 終了するときに当てたあと（[`Self::settle_write_on_quit`]）なら、何もしない
        let Some(writing) = self.writing.take() else {
            return;
        };
        let edited = self.editor.revision() != writing.revision;
        match writing.outcome.take() {
            Some(Ok(written)) => {
                self.log_overwritten(&writing, &written);
                // 本文を書いた中身にそろえる（書いている間に編集していたら足さない: 打っている所の後ろを変えない）
                let revision = if writing.final_newline == FinalNewlineAdded::Added && !edited {
                    self.editor.append_final_newline();
                    let revision = self.editor.seal();
                    self.show_text(cx);
                    self.show_selections(cx);
                    revision
                } else {
                    writing.revision
                };
                // 変更箇所の印の保存済みの中身を、書いた中身にする（足した改行も入れる。保存済みの中身と比べて
                // いれば比べ直し、HEAD と比べていれば印はそのまま）。保存先が変わったら（無題のタブ・名前を付けて
                // 保存）、場所が変わったとして、git の情報を待ち直す（文書の画面と同じ）
                let saved = match (writing.final_newline, edited) {
                    (FinalNewlineAdded::Unchanged, _) => writing.text,
                    (FinalNewlineAdded::Added, false) => self.editor.text().clone(),
                    (FinalNewlineAdded::Added, true) => {
                        RopeText::new(&format!("{}\n", writing.text.rope()))
                    }
                };
                let same_file = self.document.path() == Some(writing.path.as_path());
                self.pane.update(cx, |pane, cx| {
                    if same_file {
                        pane.saved_changed(saved, cx);
                    } else {
                        pane.compare_with(ChangeBase::Text(saved), cx);
                    }
                });
                self.set_notice(Shown::info(&saved_notice(&writing.path)));
                let detected = crate::languages::detect_path(&writing.path);
                self.send_document(
                    DocumentEvent::Saved {
                        path: writing.path.into(),
                        revision,
                        encoding: writing.encoding,
                        original_line_endings: writing.original_line_endings,
                        detected,
                        disk: written.disk,
                    },
                    window,
                    cx,
                );
                // 保存先のパスで git の情報を読み直す（ほかでブランチを替えた・リポジトリから外したかもしれない）
                self.refresh_git(window, cx);
                cx.emit(TextTabEvent::PersistRequested);
                match writing.after {
                    // 書いている間に打った文字があれば、閉じて失わない
                    AfterSave::Close if edited => {
                        log::debug!("file.close_dropped reason=text_changed view=text_tab");
                        self.set_notice(Shown::error(&NOT_CLOSED_TEXT_CHANGED));
                    }
                    AfterSave::Close => cx.emit(TextTabEvent::CloseRequested),
                    AfterSave::Stay => {}
                }
            }
            // 書く直前の確かめで書かなかった: 覚えている印は覚え直さない（次の保存も止める）
            Some(Err(NotSaved::Refused { reason, now })) => {
                self.send_document(DocumentEvent::WriteFailed { disk: None }, window, cx);
                match (writing.changed_elsewhere, reason) {
                    // `:wa` がまとめて知らせる
                    (Some(report), NotWritten::ChangedElsewhere) => {
                        log_skipped_in_batch(&writing.path);
                        report();
                    }
                    (_, NotWritten::ChangedElsewhere)
                        if writing.after == AfterSave::Close
                            && !edited
                            && self.document.changes() == Changes::Saved =>
                    {
                        cx.emit(TextTabEvent::CloseRequested);
                    }
                    (_, NotWritten::ChangedElsewhere) => {
                        log::info!(
                            "external_change.save_refused name={} now={}",
                            crate::logger::file_value(&writing.path),
                            crate::logger::value(format_args!("{now:?}"))
                        );
                        self.notice(DocumentNotice::ChangedOnDisk(self.config.keymap));
                    }
                    (_, NotWritten::Exists) => {
                        log::debug!("file.save_as_refused reason=exists view=text_tab");
                        self.notice(DocumentNotice::FileExists);
                    }
                }
            }
            Some(Err(NotSaved::Failed { error, disk })) => {
                // このタブのファイルに書こうとしたときだけ、書けなかったあとの印を覚え直す
                let own = self.document.path() == Some(writing.path.as_path());
                let disk = disk.filter(|_| own);
                self.send_document(DocumentEvent::WriteFailed { disk }, window, cx);
                self.set_notice(Shown::error(&message!("Cannot save: {}", error)));
            }
            // 置き場は書き終えてから Future が終わるので、ここへは来ない（来たら書けなかったものとして扱う）
            None => {
                log::warn!("file.write_outcome_missing view=text_tab");
                self.send_document(DocumentEvent::WriteFailed { disk: None }, window, cx);
            }
        }
        cx.notify();
        self.run_queued_save(window, cx);
    }

    /// テキストを `path`（このタブのファイルでない）に裏で書く。このタブのファイル・保存した版・本文は変えない。
    /// `!` がなければ、書く直前に名前にもう何かあれば書かない（Neovim の E13）
    fn write_copy_to(&mut self, path: PathBuf, overwrite: Overwrite, cx: &mut Context<Self>) {
        let Some((payload, _, _)) = self.bytes_to_write() else {
            cx.notify();
            return;
        };
        let outcome = WriteOutcome::default();
        let watched = self.write_watches.watch(&path, &outcome);
        let how = SaveHow {
            condition: WriteIf::vacant_unless_forced(overwrite),
            parent: ParentFolder::Existing,
        };
        let writing = self.host.save_file(&path, payload, how, outcome.clone());
        cx.spawn(async move |this, cx| {
            writing.await;
            drop(watched);
            // タブを閉じていれば何もしない（書けなかったらウインドウが知らせる）
            let _ = this.update(cx, |this, cx| {
                match outcome.take() {
                    None => {}
                    Some(Ok(_)) => {
                        this.set_notice(Shown::info(&saved_notice(&path)));
                    }
                    // 知らせとログに名前を出さない
                    Some(Err(NotSaved::Refused { .. })) => {
                        log::debug!("file.copy_refused reason=exists view=text_tab");
                        this.notice(DocumentNotice::FileExists);
                    }
                    Some(Err(NotSaved::Failed { error, .. })) => {
                        this.set_notice(Shown::error(&message!("Cannot save: {}", error)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 押し切って書いた保存が、ほかの変更を上書きしたなら、ログに書く（文書の画面と同じ行。比べるのは、書く直前の
    /// 印と、まだ保存済みにしていない付帯情報が覚えている状態）
    fn log_overwritten(&self, writing: &Writing, written: &Written) {
        if writing.condition == WriteIf::Always
            && self.document.path() == Some(writing.path.as_path())
            && self.document.changed_elsewhere(written.before)
        {
            log::debug!("external_change.overwritten view=text_tab");
        }
    }

    /// 付帯情報の知らせを、ステータスバーに出す（ログには文のひな形を書く）
    pub(super) fn notice(&mut self, notice: DocumentNotice) {
        self.set_notice(Shown::of(&notice));
    }
}

/// `:wa` で、ほかで書き換えられていたので書かなかったことを、ログに書く（文書の画面と同じ行。知らせは `:wa` が
/// まとめて出す）
fn log_skipped_in_batch(path: &Path) {
    log::debug!(
        "file.save_skipped name={} reason=changed_elsewhere",
        crate::logger::file_value(path)
    );
}
