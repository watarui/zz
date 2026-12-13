//! 保存と、名前を付けて保存。
//!
//! 自分のファイルへの保存（保存・`:w`・`:wq`・`:wa`、名前を付けて保存で今のファイルを選んだとき）を通すかは、付帯情報が 1 か所で決める
//! （[`Document::judge_save`](zz_core::app::document::Document::judge_save)。ディスクを見ずに決まる）: 読み取り専用の
//! タブは書かない。読んだあと（保存したあと）にほかで書き換えられていたら、書く仕事が書く直前に確かめて書かずに返し、
//! 止めたと知らせる（[`Document::write_if`](zz_core::app::document::Document::write_if)）。押し切るのは、`!` を付けた
//! `:w!` など（両方）と、パレットの「保存（ほかの変更を上書き）」（ほかの変更だけ）。画面のスレッドではディスクの印を
//! 取らない（尋ねてから書くときも、印は調べる仕事で取る）。
//! 別のファイルへの名前を付けて保存は、読み取り専用のタブでも通し、ほかで書き換えられたかも確かめない
//! （[`Document::judge_write`](zz_core::app::document::Document::judge_write)）。
//!
//! 設定で、本文の末尾に改行を足して書く（[`Document::adds_final_newline`](zz_core::app::document::Document::adds_final_newline)）。
//! 本文に足すのは書けたあと（止めた保存・書けなかった保存では本文を変えない）。
//!
//! 書くのは I/O ワーカー（[`Host::save_file`](crate::host::Host::save_file)）。書くバイト列は画面のスレッドで作り、
//! 書いてよい条件（[`WriteIf`]）を添えて頼む。I/O ワーカーが書く直前のディスクの印で条件を確かめ、合わなければ
//! 書かずに返す（ほかで書き換えられていれば知らせる）。書き終えたら保存済みにする（付帯情報の `WriteStarted` から
//! `Saved` まで）。書いている間の操作:
//!
//! - 編集は通す。書き終えても、その編集は保存していない変更のまま（末尾の改行は、書いている間に編集しなかったときだけ
//!   本文に足す）。
//! - このタブのファイルへの保存（保存・`:w`・`:wq`・`:x`・`:wa`）は 1 つだけ預かり、書き終えてから段取りをはじめから
//!   する（判定はそのときのディスクの印で）。名前を付けて保存は、書き終えるまで止めて知らせる。
//! - `:wq` で書いている間に編集していたら、書き終えても閉じずに知らせる（打った文字を失わない）。
//! - タブに戻ったときのほかの書き換えの確かめはしない（自分の書き込みで印が変わっていく）。
//! - 閉じようとしたとき（`:q`・タブを閉じる・ウインドウを閉じる）、書けたら保存していない変更がなくなるなら、尋ねずに
//!   書き終えるのを待ってから決め直す（[`CloseCheck::AfterWriting`]。待つのは Workspace）。
//! - タブを閉じても、書くことは書く（結果は知らせない）。終了するときは書き終えるのを待つ（Workspace）。

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, Window};
use zz_core::app::document::{
    Changes, CloseCheck, DiskStamp, DocumentEvent, DocumentNotice, FileWork, NotWritten, SaveForce,
    SaveVerdict, Verdict, WriteIf, WriteTarget,
};
use zz_core::encoding::{OriginalBytes, OriginalLineEndings};
use zz_core::message;
use zz_core::syntax::Sensitivity;
use zz_core::text::history::EmptyLastLine;
use zz_core::text::history::Revision;
use zz_core::vim::Overwrite;

use super::editor::TextChange;
use super::external_change::composition_ended;
use super::notices::Shown;
use super::{DocumentView, DocumentViewEvent};
use crate::host::{HostFuture, NotSaved, ParentFolder, Probed, SaveHow, WriteOutcome};
use crate::paths::RealPath;
use crate::rope_text::RopeText;

// 固定長のレコードの保存の前の確かめ（ファイルの終わりの塊）
use gpui_kit::App;
use zz_core::app::records::SaveConcerns;
use zz_core::encoding::TextEncoding;
use zz_core::i18n::{Message, UiLanguage};
use zz_core::prompt::Choices;
use zz_core::records::RecordLayout;

use crate::i18n::t;
use crate::prompt;

/// 保存できたあとにすること（`:wq` `:x` は閉じる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterSave {
    Stay,
    Close,
}

/// 書いている間に頼まれた、このタブのファイルへの保存（書き終えてから、保存の段取りをはじめからする）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QueuedSave {
    after: AfterSave,
    force: SaveForce,
}

impl QueuedSave {
    /// 預かっている依頼に、あとの依頼を重ねる: 押し切り方はあとの依頼のもの、閉じるかは、どちらかが閉じるなら閉じる
    fn merged(self, later: Self) -> Self {
        let after = if self.after == AfterSave::Close {
            AfterSave::Close
        } else {
            later.after
        };
        Self {
            after,
            force: later.force,
        }
    }
}

/// 書き始めたときに決めて、書き終えたときに使うもの（[`DocumentView::write_ended`]）
struct Writing {
    path: PathBuf,
    /// 書いたテキストの版（書き終えたときの版と比べて、書いている間に編集したかを見る）
    revision: Revision,
    encoding: zz_core::encoding::TextEncoding,
    /// 末尾に改行を足して書いた（本文にも足す）
    final_newline: bool,
    original_line_endings: Option<OriginalLineEndings>,
    original_bytes: Option<OriginalBytes>,
    /// 標準の符号に書き換えた字の数（知らせに添える）
    standardized: usize,
    /// 書いてよい条件（押し切って書いたなら、ほかの変更を上書きしたかをログに書く）
    condition: WriteIf,
    after: AfterSave,
    /// `:wa` で書いているなら、書かなかったことを送る口（ほかで書き換えられていて書かなかったら、このタブでは
    /// 知らせずに `:wa` がまとめて知らせる）
    report: Option<BatchReport>,
}

/// `:wa` で書かなかったタブ（理由ごと。名前はタブの名前）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skipped {
    ReadOnly(String),
    ChangedElsewhere(String),
    Loading(String),
    /// 固定長のレコードの形に合わない（`:wa!` なら書く）
    Unmatched(String),
}

/// `:wa` で書かなかったタブを、まとめて知らせる所へ送る口。`:wa` で書くタブ（まだ画面を作っていないタブの読み込みも）
/// が、書き終えるまで写しを持つ。写しが全部落ちたら（全部のタブを書き終えた・書かなかった）、受け口が閉じる。
/// 送るものには、タブの並びの順を添える（書き終える順は、タブの並びの順と限らない）
#[derive(Debug, Clone)]
pub struct BatchReport {
    sender: smol::channel::Sender<(usize, Skipped)>,
    order: usize,
}

impl BatchReport {
    /// 送る口と、書かなかったタブを受け取る口
    pub fn new() -> (Self, smol::channel::Receiver<(usize, Skipped)>) {
        let (sender, receiver) = smol::channel::unbounded();
        (Self { sender, order: 0 }, receiver)
    }

    /// タブの並びで `order` 番目のタブの口
    #[must_use]
    pub fn for_tab(&self, order: usize) -> Self {
        Self {
            sender: self.sender.clone(),
            order,
        }
    }

    /// 書かなかったタブを送る（受け取る側がもういなければ捨てる）
    pub fn skip(&self, skipped: Skipped) {
        let _ = self.sender.try_send((self.order, skipped));
    }
}

/// 裏で書いている保存: 書き始めたときに決めたものと、結果の置き場（[`DocumentView::write_ended`]・
/// [`DocumentView::settle_write_on_quit`]）
pub(super) struct InFlight {
    writing: Writing,
    outcome: WriteOutcome,
    /// 書き終えたことの合図（[`DocumentView::write_finished`]）。送る側は送らずに、書き終えて（タブを閉じて）
    /// `InFlight` を捨てるときに一緒に落ちて、受け口を閉じる。受け口は、待つ側に写しを渡すために持つ
    finished: (smol::channel::Sender<()>, smol::channel::Receiver<()>),
}

/// 裏で書いている保存（`:w ファイル` の写しも）の書く先と、書き終えた合図と結果。書いている間にタブを閉じたら、
/// 書けなかったことを Workspace が知らせるのに使う（[`DocumentView::take_write_watches`]）
pub struct WriteWatch {
    pub path: PathBuf,
    pub outcome: WriteOutcome,
    /// 書き終えたら閉じる受け口（送る側は、書き終えたときに落ちる）。タブの画面がまだあれば、そちらが先に結果を
    /// 取り出して知らせる（Workspace には残らない）
    pub written: smol::channel::Receiver<()>,
}

impl DocumentView {
    /// 書いている保存と写しの合図と結果を渡す（タブを閉じるとき。Workspace が、書けなかったら知らせる）
    pub fn take_write_watches(&mut self) -> Vec<WriteWatch> {
        std::mem::take(&mut self.write_watches)
    }

    /// 裏で書いている途中の保存と写しの結果の置き場（終了するとき・ウインドウを閉じるときに Workspace が待つ）
    pub fn writes_in_flight(&self) -> impl Iterator<Item = WriteOutcome> + '_ {
        self.write_watches
            .iter()
            .filter(|watch| watch.outcome.is_writing())
            .map(|watch| watch.outcome.clone())
    }

    /// `path` への保存が機微か: 機微なタブの保存か、機微な定義に当たる名前への保存（保存の一時ファイルのパスを
    /// セッションに書かない: [`WriteOutcome::session_temporary`]）。名前は字面と解いたパスの表で当て、まだ解いて
    /// いない名前は、機微な定義が 1 つでもあれば機微に倒す（[`crate::paths::matches_sensitive`]。ファイルシステムには
    /// 触らない）
    fn save_sensitivity(&self, path: &Path) -> Sensitivity {
        if self.is_sensitive()
            || crate::paths::matches_sensitive(&crate::languages::current(), path)
        {
            Sensitivity::Sensitive
        } else {
            Sensitivity::Ordinary
        }
    }

    /// 書く先 `path` と結果の置き場 `outcome` を、書き終えるまで覚える。書き終えたら落とす送る側を返す
    fn watch_write(&mut self, path: &Path, outcome: &WriteOutcome) -> smol::channel::Sender<()> {
        // 書き終えたものは忘れる
        self.write_watches
            .retain(|watch| !watch.written.is_closed());
        let (sender, written) = smol::channel::bounded(1);
        self.write_watches.push(WriteWatch {
            path: path.to_path_buf(),
            outcome: outcome.clone(),
            written,
        });
        sender
    }
}

/// `:wq` で、書いている間に本文が変わったので閉じなかった、の知らせ（英語。対訳表のキー）
const NOT_CLOSED_TEXT_CHANGED: &str = zz_core::text!("Not closed: the text changed while saving");

impl DocumentView {
    /// 今の文字コード・改行コードで保存する（保存のショートカット・メニュー・パレット）。
    /// 無題のタブなら保存先を尋ねる。読み取り専用なら書かない
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Overwrite::Unforced, window, cx);
    }

    /// 保存する（`:w` `:w!` `:wa` `:wa!`）。`Overwrite::Forced` なら、読み取り専用でも、ほかで書き換えられていても書く
    pub fn write(&mut self, overwrite: Overwrite, window: &mut Window, cx: &mut Context<Self>) {
        self.save_then(AfterSave::Stay, overwrite, window, cx);
    }

    /// 保存する。読んだあとにほかで書き換えられていても上書きする（パレットの「保存（ほかの変更を上書き）」）。
    /// 読み取り専用は押し切らない（`:w!` と違う。読み取り専用を解くのは鍵のボタンなどで）
    pub fn save_overwriting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_checked(AfterSave::Stay, SaveForce::OtherChanges, window, cx);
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

    /// `:x` `ZZ`: 閉じても失うものがなければ（ファイルは保存していない変更がない・無題のタブは空）書かずに閉じる。
    /// あれば `:wq` と同じく、書けてから閉じる（無題のタブは保存先を尋ねる）。
    ///
    /// 決めるのは、今の処理が終わって変化の知らせが届いてから（`:norm xZZ`・マクロの `xZZ` は、編集と同じ処理の
    /// 中で来る。その場で決めると、付帯情報の版がまだ古く、変更がないとして書かずに閉じる）
    pub(super) fn exit(overwrite: Overwrite, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, move |this, window, cx| match this.close_check(cx) {
            CloseCheck::Close => this.close_unless_gone(window, cx),
            CloseCheck::Confirm(_) | CloseCheck::AfterWriting(_) => {
                this.save_then(AfterSave::Close, overwrite, window, cx);
            }
        });
    }

    /// `:x` `ZZ` で失うものがないときに閉じる。読んだ・保存したことのあるファイルがほかで消えていたら、作り直さずに、
    /// 知らせて閉じる（[`Document::file_gone`](zz_core::app::document::Document::file_gone)）。消えたかは調べる仕事で
    /// 確かめ、届いてから閉じる（印を覚えていないタブは、調べずにすぐ閉じる）。待っている間に本文が変わったら、
    /// 閉じずに `:x` をやめる（打った文字を失わない）
    fn close_unless_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .document
            .path()
            .filter(|_| self.document.disk().stamp().is_some())
            .map(Path::to_path_buf);
        let Some(path) = path else {
            cx.emit(DocumentViewEvent::CloseRequested);
            return;
        };
        let probed = self.host.probe(&path);
        let generation = self.document.generation();
        cx.spawn_in(window, async move |this, cx| {
            let probed = probed.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.document.generation() != generation {
                    log::debug!("file.exit_dropped reason=text_changed");
                    return;
                }
                if this.document.file_gone(probed.stamp()) {
                    log::debug!("file.exit_unwritten reason=gone");
                    cx.emit(DocumentViewEvent::CloseWithNotice(
                        DocumentNotice::ClosedFileGone,
                    ));
                } else {
                    cx.emit(DocumentViewEvent::CloseRequested);
                }
            });
        })
        .detach();
    }

    /// `:wq`: 書けてから閉じる。変更がなく書けないなら書かずに閉じる（[`Self::save_checked`]）が、変更があるかを
    /// 見るのは [`Self::exit`] と同じく、変化の知らせが届いてから（マクロの `x:wq`）
    pub(super) fn write_quit(overwrite: Overwrite, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, move |this, window, cx| {
            this.save_then(AfterSave::Close, overwrite, window, cx);
        });
    }

    /// 保存して、保存できたら `after` をする。保存先を尋ねるときは、選んで書き終えてからする。
    /// 尋ねるのをやめたとき・書けなかったとき・止めたときはしない（閉じると中身を失うので）。
    /// 何を押し切るかは `force`
    fn save_checked(
        &mut self,
        after: AfterSave,
        force: SaveForce,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            self.ask_and_save(after, force.overwrite(), window, cx);
            return;
        };
        let verdict = self.document.judge_save(force);
        // 書いている間なら、書き終えてからはじめからする（閉じるかもそのとき決める）
        if verdict == SaveVerdict::AfterWriting {
            self.queue_save(QueuedSave { after, force });
            return;
        }
        // `:wq` で、読み取り専用・読み込み中で書けないが、書くもの（保存していない変更）もないなら、書かずに閉じる
        // （`:x` `ZZ` は変更がなければここへ来ずに閉じる。ほかで書き換えられていたときは、書く仕事が書かずに返して
        // から閉じる: [`Self::refused`]）
        if after == AfterSave::Close
            && self.document.changes() == Changes::Saved
            && !verdict.writes()
        {
            Self::after_save(after, cx);
            return;
        }
        if self.refuse_save(verdict, QueuedSave { after, force }) {
            return;
        }
        // 固定長のレコードの形を確かめて尋ねるなら、その前に調べる仕事で、ほかで書き換えられていないかを確かめる
        // （書かないと決まっているファイルについて尋ねない）。答えるまでの間の書き換えは、書く仕事が書く直前に確かめる
        let checked = (path.clone(), self.document.write_if(force));
        let write = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.judge_then_write(path, after, force, window, cx);
        };
        self.confirm_records_then(force.overwrite(), Some(checked), write, window, cx);
    }

    /// 決め直して（尋ねている間に読み取り専用にした・書き始めたなどを拾う）、書けるなら `path` に書き、書けたら
    /// `after` をする（書けないなら知らせる）。ほかで書き換えられたかは、書く仕事が書く直前に確かめる
    fn judge_then_write(
        &mut self,
        path: PathBuf,
        after: AfterSave,
        force: SaveForce,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let verdict = self.document.judge_save(force);
        if self.refuse_save(verdict, QueuedSave { after, force }) {
            return;
        }
        let condition = self.document.write_if(force);
        self.write_to(path, condition, force.overwrite(), after, window, cx);
    }

    /// 読み取り専用・読んでいる途中で書かないなら、知らせて真。書いている途中なら、`queued` を預かって真（書き終えて
    /// から、はじめからする）
    fn refuse_save(&mut self, verdict: SaveVerdict, queued: QueuedSave) -> bool {
        match verdict {
            SaveVerdict::ReadOnly => self.show_notice(&DocumentNotice::SaveBlocked),
            SaveVerdict::Reading => self.show_notice(&DocumentNotice::FileLoading),
            SaveVerdict::AfterWriting => self.queue_save(queued),
            SaveVerdict::Write => return false,
        }
        true
    }

    /// 書いている間に頼まれた保存を預かる（預かっていれば重ねる。[`QueuedSave::merged`]）
    fn queue_save(&mut self, queued: QueuedSave) {
        log::debug!("file.save_queued");
        self.queued_save = Some(match self.queued_save {
            Some(earlier) => earlier.merged(queued),
            None => queued,
        });
    }

    /// このタブのファイルに保存するか（付帯情報が、ディスクを見ずに決める。`:wa` も使う）
    pub fn judge_save(&self, force: SaveForce) -> SaveVerdict {
        self.document.judge_save(force)
    }

    /// ほかで書き換えられていたので書かなかった、と知らせる（ログにも残す。`now` は確かめたディスクの今の印。
    /// ログはふだんも残る info の行なので、ファイルの名前だけにしてフォルダの名前は書かない）
    fn show_changed_on_disk(&mut self, path: &Path, now: Option<DiskStamp>) {
        log::info!(
            "external_change.save_refused name={} read={} now={}",
            crate::logger::file_value(path),
            crate::logger::value(format_args!("{:?}", self.document.disk())),
            crate::logger::value(format_args!("{now:?}"))
        );
        self.show_notice(&DocumentNotice::ChangedOnDisk(self.config.keymap));
    }

    /// 保存先を尋ねて保存する。このタブのファイルを選んだら、保存と同じく確かめる（読み取り専用なら書かず、
    /// ほかで書き換えられていれば止める）
    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_and_save(AfterSave::Stay, Overwrite::Unforced, window, cx);
    }

    /// 保存先を尋ねて保存し、保存できたら `after` をする
    fn ask_and_save(
        &mut self,
        after: AfterSave,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // ダイアログの始めのフォルダは、基準のフォルダが届いてから決まる（それまでダイアログは出さない）
        let directory = self.base_directory();
        let suggested = self.document.suggested_name(
            &RopeText(self.editor.read(cx).text()),
            crate::i18n::language(),
        );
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
                if this.document.path() != Some(path.as_path()) && this.refuse_while_busy() {
                    return;
                }
                // 今のファイル（別の名前で指していても）を選んだら、保存と同じ段取りで書く（ほかで書き換えられて
                // いれば、書かずに止める。`:sav` で今のファイルを指したときと同じ）
                let named = path.clone();
                let then = move |this: &mut Self,
                                 target: WriteTarget,
                                 window: &mut Window,
                                 cx: &mut Context<Self>| {
                    if target == WriteTarget::OwnFile {
                        this.save_then(after, overwrite, window, cx);
                        return;
                    }
                    // 名前にもう何かあれば、保存先のダイアログが上書きするかを尋ねた
                    let write =
                        move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            this.write_to(path, WriteIf::Always, overwrite, after, window, cx);
                        };
                    this.confirm_records_then(overwrite, None, write, window, cx);
                };
                this.with_write_target(&named, then, window, cx);
            });
        })
        .detach();
    }

    fn after_save(after: AfterSave, cx: &mut Context<Self>) {
        match after {
            AfterSave::Stay => {}
            AfterSave::Close => cx.emit(DocumentViewEvent::CloseRequested),
        }
    }

    /// 書く先 `path` の親のフォルダを作るか: 新しいファイルのタブを自分のファイルへ保存するなら作る（途中のフォルダも）。
    /// 読んだことのあるファイルと、別のファイルへの保存（名前を付けて保存）は作らない（なければ書けずに失敗する）
    fn parent_folder(&self, path: &Path) -> ParentFolder {
        if self.document.is_new_file() && self.document.path() == Some(path) {
            ParentFolder::Create
        } else {
            ParentFolder::Existing
        }
    }

    /// 書いている・読んでいる途中なら、知らせて真（名前を付けて保存は、書き終えるまで・読み終えるまで止める）。
    /// 別の名前に保存するときは、自分のファイルかを調べる前に確かめる（自分のファイルを調べる仕事は、同じレーンで
    /// 書いている・読んでいる仕事のあとに並ぶので、待たずに知らせる）
    pub(super) fn refuse_while_busy(&mut self) -> bool {
        match self.document.file_work() {
            Some(FileWork::Writing) => self.show_notice(&DocumentNotice::FileSaving),
            Some(FileWork::Reading) => self.show_notice(&DocumentNotice::FileLoading),
            None => return false,
        }
        true
    }

    /// `path` に裏で書き始め、書けたら `after` をする（書けなければステータスバーに知らせる。
    /// 読み取り専用のタブのファイルへは、`Overwrite::Forced` でなければ書かない）。書くバイト列はここで作り、
    /// 保存済みにするのは書き終えてから（[`Self::write_ended`]）。I/O ワーカーが、書く直前に `condition` を確かめる
    pub(super) fn write_to(
        &mut self,
        path: PathBuf,
        condition: WriteIf,
        overwrite: Overwrite,
        after: AfterSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.judge_write(&path, overwrite) == Verdict::Block {
            self.show_notice(&DocumentNotice::SaveBlocked);
            return;
        }
        // 書いている・読んでいる途中は、名前を付けて保存も止める（このタブのファイルへの保存は、判定で預かる）
        if self.refuse_while_busy() {
            return;
        }
        let encoding = self.document.encoding();
        // 保存の前と後の打鍵を 1 段にまとめない（保存した版を履歴に残し、元に戻して保存した時に戻れるように）
        let revision = self.seal_history(cx);
        let text = self.text(cx);
        // 末尾に改行を足す設定なら、足したものを書く。本文に足すのは書けたあと（書けなければ本文を変えない）
        // 空にしてから入れ直したテキストは、Vim が行として数えている終わりの空の行にも改行を付ける
        let counts_trailing_line = self
            .active_vim()
            .is_some_and(|vim| vim.empty_last_line() == EmptyLastLine::Counted);
        let final_newline =
            self.document
                .adds_final_newline(&text, counts_trailing_line, &self.config);
        let written: Cow<'_, str> = if final_newline {
            Cow::Owned(format!("{text}\n"))
        } else {
            Cow::Borrowed(&text)
        };
        // 変わっていない行は、読み込んだときの改行コードのまま書く（読み込んだときの行とは最後まで比べる）
        let line_endings = self.document.save_line_endings(&written);
        // 変えていない行は、読んだとき・保存したときのバイト列のまま書く（Shift_JIS・EUC-JP のときだけ計画がある）
        let bytes = self.document.save_bytes(&written);
        // 機微な定義に当たる名前へ保存するなら、書く前にログを切り替える（保存の知らせの全文・保存したことを
        // 伝える Event の行に、パスを出さない）。機微なファイルを指すシンボリックリンクへの保存も同じ（解いたパスの
        // 表で当てる）。まだ解いていない名前は、機微な定義があれば切り替えておく。タブが機微になったかは、あとの
        // 見直しが正しい値にする
        if crate::paths::matches_sensitive(&crate::languages::current(), &path) {
            crate::logger::set_sensitive_open(true);
        }
        // 書くバイト列を作り、そのバイト列から次の「もと」の記録を作る（書いたあとに符号化し直さない。
        // 記録は書けたときだけ使い、書けなければ捨てる）
        let encoded =
            match zz_core::encoding::encode_with(&written, encoding, &line_endings, &bytes) {
                Ok(encoded) => encoded,
                Err(error) => {
                    let error = crate::host::SaveError::Encode(error);
                    self.show_notice(Shown::error(&message!("Cannot save: {}", error)));
                    return;
                }
            };
        let original_bytes = self.document.after_save_bytes(&encoded, &written, &bytes);
        let original_line_endings = self.document.after_save(&written, &line_endings);
        let parent = self.parent_folder(&path);
        let encoded = match encoded {
            Cow::Owned(encoded) => Some(encoded),
            Cow::Borrowed(_) => None,
        };
        // UTF-8・LF で末尾に足すものもなければ、全文の写しをそのまま渡す（写し直さない）
        let payload: Arc<[u8]> = match (encoded, written) {
            (Some(encoded), _) => Arc::from(encoded),
            (None, Cow::Owned(written)) => Arc::from(written.into_bytes()),
            (None, Cow::Borrowed(_)) => Arc::<[u8]>::from(text),
        };
        let writing = Writing {
            revision,
            encoding,
            final_newline,
            original_line_endings,
            original_bytes,
            standardized: bytes.standardized(),
            condition,
            after,
            report: None,
            path,
        };
        self.send_document(DocumentEvent::WriteStarted(revision), window, cx);
        let outcome = WriteOutcome::new(self.save_sensitivity(&writing.path));
        let watched = self.watch_write(&writing.path, &outcome);
        // 名前を伏せるかは今決める（書き終える前にタブを閉じると、ログの切り替えが戻っていることがある）
        let how = SaveHow {
            condition,
            parent,
            logged_name: crate::logger::file_value(&writing.path),
        };
        let written = self
            .host
            .save_file(&writing.path, payload, how, outcome.clone());
        self.in_flight = Some(InFlight {
            writing,
            outcome,
            finished: smol::channel::bounded(1),
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            written.await;
            drop(watched);
            // タブを閉じていれば何もしない（書くことは書いた。書けなかったら Workspace が知らせる）
            let _ = this.update_in(cx, Self::write_ended);
        })
        .detach();
    }

    /// 終了する・ウインドウを閉じるとき（裏で書いている保存を待ったあと。画面のスレッドの続きはもう動かない）:
    /// 書けた保存を付帯情報にだけ当て、セッションに保存済みのファイルとして残す（書いている間に編集していれば、
    /// その編集は保存していない変更のまま残す）。本文・画面・知らせは変えない（このあと消える）。書けなかった保存は、
    /// 保存していない変更のまま残す
    pub fn settle_write_on_quit(&mut self) {
        let Some(InFlight {
            writing, outcome, ..
        }) = self.in_flight.take()
        else {
            return;
        };
        let Some(Ok(written)) = outcome.take() else {
            return;
        };
        log::debug!("file.write_settled_on_quit");
        let detected = crate::languages::detect_path_with_real_path(&writing.path);
        let _ = self.document.handle(
            DocumentEvent::Saved {
                path: writing.path.into(),
                revision: writing.revision,
                encoding: writing.encoding,
                original_line_endings: writing.original_line_endings,
                original_bytes: writing.original_bytes,
                detected,
                disk: written.disk,
            },
            &self.config,
        );
    }

    /// 裏で書いている保存を書き終えたら（書けなかったときも、タブを閉じたときも）終わる Future。書いていなければ
    /// `None`。書き終えてから、閉じるかを決め直すのに使う（[`CloseCheck::AfterWriting`]。Workspace）。終わるのは、
    /// 書き終えた処理（[`Self::write_ended`]）を済ませたあとの、次の仕事の番
    pub fn write_finished(&self) -> Option<impl Future<Output = ()> + use<>> {
        let finished = self.in_flight.as_ref()?.finished.1.clone();
        Some(async move {
            // 送る側は送らずに落ちるだけなので、`recv` は書き終えたときに `Err` で終わる
            let _ = finished.recv().await;
        })
    }

    /// 裏で書き終えた: 書けたら保存済みにして `after` をし、書けなければ知らせる。書いている間に頼まれた保存があれば、
    /// そのあとで段取りをはじめからする
    fn write_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 終了するときに当てたあと（[`Self::settle_write_on_quit`]）なら、何もしない
        let Some(InFlight {
            writing, outcome, ..
        }) = self.in_flight.take()
        else {
            return;
        };
        // 書いている間に編集したか: 今のテキストの版が、書いた版と違うか（同じ処理の中の編集と保存（マクロの
        // `x:w`）は、編集の知らせが書き始めたあとに届いても、版は書いた版と同じ）
        let edited = self.current_revision(cx) != writing.revision;
        match outcome.take() {
            Some(Ok(written)) => {
                // 押し切って書いたなら、ほかの変更を上書きしたかをログに書く（比べるのは、書く直前の印と、まだ
                // 保存済みにしていない付帯情報が覚えている状態）
                if writing.condition == WriteIf::Always
                    && self.document.path() == Some(writing.path.as_path())
                    && self.document.changed_elsewhere(written.before)
                {
                    log::debug!("external_change.overwritten");
                }
                // 本文を書いた中身にそろえる。保存した版は、足した改行まで入れた版（書いている間に編集していたら
                // 足さない: 打っている所の後ろを変えない。その編集は保存していない変更のまま）
                let revision = if writing.final_newline && !edited {
                    self.append_final_newline(window, cx);
                    // 足した改行が最後の行の終わりの印になる（数えていた終わりの空の行は、その前の行になった）
                    self.vim.machine.final_newline_added();
                    self.seal_history(cx)
                } else {
                    writing.revision
                };
                // 読んだときのバイト列のまま書いた行があれば、数だけを残す（字・符号・行の番号・名前は出さない）
                if let Some(kept) = writing
                    .original_bytes
                    .as_ref()
                    .map(|kept| kept.counts().lines)
                {
                    log::debug!(
                        "file.kept_bytes lines={kept} standardized={}",
                        writing.standardized
                    );
                }
                self.show_notice(Shown::info(&saved_notice(
                    &writing.path,
                    writing.standardized,
                )));
                // 次の保存は、いま書いたものと比べる（印は書いたあとに裏で取った）。言語は保存先のパスで決め直す
                // （書く仕事が、書いた先のパスを解いて表に覚えた。機微なファイルを指すリンクへ保存したタブも機微にする）
                let detected = crate::languages::detect_path_with_real_path(&writing.path);
                self.send_document(
                    DocumentEvent::Saved {
                        path: writing.path.into(),
                        revision,
                        encoding: writing.encoding,
                        original_line_endings: writing.original_line_endings,
                        original_bytes: writing.original_bytes,
                        detected,
                        disk: written.disk,
                    },
                    window,
                    cx,
                );
                self.file_mode = written.mode;
                self.refresh_git(window, cx);
                match writing.after {
                    // 書いている間に打った文字があれば、閉じて失わない
                    AfterSave::Close if edited => {
                        log::debug!("file.close_dropped reason=text_changed");
                        self.show_notice(Shown::error(&Message::new(NOT_CLOSED_TEXT_CHANGED)));
                    }
                    after => Self::after_save(after, cx),
                }
            }
            // 書く直前の確かめで書かなかった: 覚えている印は覚え直さない（次の保存も止める）
            Some(Err(NotSaved::Refused { reason, now })) => {
                self.send_document(DocumentEvent::WriteFailed { disk: None }, window, cx);
                match (&writing.report, reason) {
                    // `:wa` がまとめて知らせる
                    (Some(report), NotWritten::ChangedElsewhere) => {
                        log::debug!(
                            "file.save_skipped name={} reason=changed_elsewhere",
                            crate::logger::file_value(&writing.path)
                        );
                        report.skip(Skipped::ChangedElsewhere(self.title(cx)));
                    }
                    _ => self.refused(reason, &writing, now, edited, cx),
                }
            }
            Some(Err(NotSaved::Failed { error, disk })) => {
                // このタブのファイルに書こうとしたときだけ、書けなかったあとの印を覚え直す
                let own = self.document.path() == Some(writing.path.as_path());
                let disk = disk.filter(|_| own);
                self.send_document(DocumentEvent::WriteFailed { disk }, window, cx);
                self.show_notice(Shown::error(&message!("Cannot save: {}", error)));
            }
            // 置き場は書き終えてから Future が終わるので、ここへは来ない（来たら書けなかったものとして扱う）
            None => {
                log::warn!("file.write_outcome_missing");
                self.send_document(DocumentEvent::WriteFailed { disk: None }, window, cx);
            }
        }
        cx.notify();
        if let Some(queued) = self.queued_save.take() {
            self.save_checked(queued.after, queued.force, window, cx);
        }
    }

    /// 書く直前の確かめで書かなかった保存を知らせる。ほかで書き換えられていたら止めたと知らせる（`now` は確かめた印）。
    /// ただし `:wq` で、書くもの（保存していない変更）もなければ、書かずに閉じる（ディスクのほかの変更はそのまま
    /// 残る）。名前にもう何かあれば、`!` なしでは書かないと知らせる（知らせとログに名前を出さない）
    fn refused(
        &mut self,
        reason: NotWritten,
        writing: &Writing,
        now: Option<DiskStamp>,
        edited: bool,
        cx: &mut Context<Self>,
    ) {
        match reason {
            NotWritten::ChangedElsewhere
                if writing.after == AfterSave::Close
                    && !edited
                    && self.document.changes() == Changes::Saved =>
            {
                Self::after_save(AfterSave::Close, cx);
            }
            NotWritten::ChangedElsewhere => self.show_changed_on_disk(&writing.path, now),
            NotWritten::Exists => {
                log::debug!("file.save_as_refused reason=exists");
                self.show_notice(&DocumentNotice::FileExists);
            }
        }
    }

    /// テキストを `path`（このタブのファイルでない）に裏で書く（書けなければステータスバーに知らせる）。
    ///
    /// 書くバイト列は保存と同じ（末尾に足す改行・改行コード・文字コード）。このタブのファイル・保存した版・
    /// 元に戻す履歴・本文は変えない（末尾の改行も、書いたものにだけ足す）。`:w ファイル`。`!` がなければ、書く直前に
    /// 名前にもう何かあれば書かない（Neovim の E13）
    pub(super) fn write_copy_to(
        &mut self,
        path: PathBuf,
        overwrite: Overwrite,
        cx: &mut Context<Self>,
    ) {
        let text = self.text(cx);
        let counts_trailing_line = self
            .active_vim()
            .is_some_and(|vim| vim.empty_last_line() == EmptyLastLine::Counted);
        let written: Cow<'_, str> =
            if self
                .document
                .adds_final_newline(&text, counts_trailing_line, &self.config)
            {
                Cow::Owned(format!("{text}\n"))
            } else {
                Cow::Borrowed(&text)
            };
        let line_endings = self.document.save_line_endings(&written);
        let bytes = self.document.save_bytes(&written);
        let encoded = match zz_core::encoding::encode_with(
            &written,
            self.document.encoding(),
            &line_endings,
            &bytes,
        ) {
            Ok(encoded) => Arc::<[u8]>::from(encoded.as_ref()),
            Err(error) => {
                let error = crate::host::SaveError::Encode(error);
                self.show_notice(Shown::error(&message!("Cannot save: {}", error)));
                return;
            }
        };
        let standardized = bytes.standardized();
        let written_bytes = encoded.len();
        let outcome = WriteOutcome::new(self.save_sensitivity(&path));
        let watched = self.watch_write(&path, &outcome);
        let how = SaveHow {
            condition: match overwrite {
                Overwrite::Unforced => WriteIf::Vacant,
                Overwrite::Forced => WriteIf::Always,
            },
            parent: ParentFolder::Existing,
            // 名前を伏せるかは今決める（機微な定義に当たる名前なら、パスで伏せる）
            logged_name: crate::logger::file_value(&path),
        };
        let writing = self.host.save_file(&path, encoded, how, outcome.clone());
        cx.spawn(async move |this, cx| {
            writing.await;
            drop(watched);
            // タブを閉じていれば何もしない（書けなかったら Workspace が知らせる）
            let _ = this.update(cx, |this, cx| {
                match outcome.take() {
                    // 置き場は書き終えてから Future が終わるので、`None` にはならない
                    None => {}
                    Some(Ok(_)) => {
                        // 機微な定義に当たる名前へ書いたなら、知らせの全文をログに出さない（書く仕事が、書いた先の
                        // パスを解いて表に覚えた。タブが機微かは、あとの見直しが正しい値に戻す）
                        if crate::languages::detect_path_with_real_path(&path).is_sensitive() {
                            crate::logger::set_sensitive_open(true);
                        }
                        log::debug!("file.copy_written bytes={written_bytes}");
                        this.show_notice(Shown::info(&saved_notice(&path, standardized)));
                    }
                    // 知らせとログに名前を出さない
                    Some(Err(NotSaved::Refused { .. })) => {
                        log::debug!("file.copy_refused reason=exists");
                        this.show_notice(&DocumentNotice::FileExists);
                    }
                    Some(Err(NotSaved::Failed { error, .. })) => {
                        this.show_notice(Shown::error(&message!("Cannot save: {}", error)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 書けたあとで、本文の末尾にも改行を足す（ふつうの編集なので元に戻せる。Vim の Insert モードの途中なら、
    /// 打っている段に入る: Vim の外の書き換え（[`Self::change_text_outside_vim`]）としない）。
    ///
    /// 選択とカーソルは動かさない: 末尾に足すので位置はずれないが、エディタコンポーネントは編集した所へカーソルを
    /// 寄せて選択を 1 つにするので、足す前の選択に戻す。エディタコンポーネントから選択の一覧は読めないので、戻せる
    /// のは今の選択（向きも）と、zz が覚えている矩形選択・次の同じ語を選んで足した選択。
    /// Vim の外でカーソルが動いたことにもしない（Insert モードの回数と `.` の記録を、保存の前後でつなぐ）
    fn append_final_newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 選択の一覧（主の選択・次の同じ語で足した選択・矩形選択の行ごとの範囲。向きも）は、末尾に改行を足す前と
        // 同じ所に戻す（末尾より前は動かないので、そのまま戻せる）
        let (end, selections) = {
            let state = self.editor.read(cx);
            (state.text().len(), state.selections())
        };
        let change = TextChange::Replace {
            range: end..end,
            text: "\n",
        };
        if self.change_text(change, window, cx) == Verdict::Block {
            return;
        }
        self.editor
            .update(cx, |state, cx| state.set_selections(selections, cx));
        log::debug!("file.final_newline_added");
    }

    /// `path` に書くのを通すか（読み取り専用のタブのファイルへの上書きを止める）。このタブのファイルを別の名前で
    /// 指していれば、呼ぶ前に保存の段取りへ回している（[`Self::with_write_target`]）ので、字面で比べる
    fn judge_write(&self, path: &Path, overwrite: Overwrite) -> Verdict {
        let target = if self.document.path() == Some(path) {
            WriteTarget::OwnFile
        } else {
            WriteTarget::OtherFile
        };
        self.document.judge_write(target, overwrite)
    }

    /// 本文で日本語入力の変換をしている途中の保存: 変換が終わる（確定するか取り消す）のを待ってから `then`（保存の
    /// 続き）をする。待っている間にタブを閉じたら何もしない。
    ///
    /// 変換中の文字はテキストに入っているが、まだ確定していない。そのまま書くと、確定していない文字がファイルに入り、
    /// 末尾に足す改行は変換中の文字と入れ替わる（エディタコンポーネントは、頼んだ範囲ではなく変換中の範囲を置き換える）。
    /// ほかで書き換えられたファイルの読み直しが変換の終わりを待つのと同じ形（[`composition_ended`]）。待っている保存は
    /// 書いている保存ではないので、終了するときには待たない（変更は保存していない変更としてセッションに残る）
    fn after_composition(
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let held = || log::debug!("file.save_held reason=composing");
            if !composition_ended(&this, held, cx).await {
                return;
            }
            let _ = this.update_in(cx, then);
        })
        .detach();
    }

    /// `path` がこのタブのファイルかを確かめてから `then` をする。別の名前（`..` を含むパス・シンボリックリンク）で
    /// 指していても、同じファイルならこのタブのファイル。字面で同じならすぐ決まり、違えば調べる仕事で `path` を解き、
    /// 届いてから続ける（待っている間にタブを閉じたら何もしない）。
    ///
    /// 自分のファイルは、解いたパスの表の値（読む・書く仕事が覚えた）と比べ、自分のレーンを待たない（自分のファイルの
    /// レーンが止まっていても、別のファイルへの保存は進む）。表にまだなければ、自分のファイルも調べる仕事で解く。
    /// 解けなかったなら、別のファイルとみなす
    pub(super) fn with_write_target(
        &mut self,
        path: &Path,
        then: impl FnOnce(&mut Self, WriteTarget, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = match self.document.path() {
            None => return then(self, WriteTarget::OtherFile, window, cx),
            Some(own) if own == path => return then(self, WriteTarget::OwnFile, window, cx),
            Some(own) => own.to_path_buf(),
        };
        let own = match crate::paths::real_path(&own) {
            RealPath::Resolved(real) => OwnReal::Known(Some(real)),
            RealPath::Unresolvable => OwnReal::Known(None),
            RealPath::Unknown => OwnReal::Probing(self.host.probe(&own)),
        };
        let probed = self.host.probe(path);
        cx.spawn_in(window, async move |this, cx| {
            let resolved = probed.await.resolved;
            let own = match own {
                OwnReal::Known(real) => real,
                OwnReal::Probing(probing) => probing.await.resolved,
            };
            let target = same_file(resolved.as_deref(), own.as_deref());
            let _ = this.update_in(cx, |this, window, cx| then(this, target, window, cx));
        })
        .detach();
    }
}

/// 保存先が自分のファイルかを比べる、自分のファイルの解いたパス（[`DocumentView::with_write_target`]）
enum OwnReal {
    /// 解いたパスの表にあった（解けなかったなら `None`）
    Known(Option<PathBuf>),
    /// 表になかったので、調べる仕事で解いている
    Probing(HostFuture<Probed>),
}

/// 解いた 2 つのパスが同じファイルか（どちらも解けて、同じ）
fn same_file(path: Option<&Path>, own: Option<&Path>) -> WriteTarget {
    match (path, own) {
        (Some(path), Some(own)) if path == own => WriteTarget::OwnFile,
        _ => WriteTarget::OtherFile,
    }
}

/// 保存できたことの知らせ。標準の符号に書き換えた字があれば、その数を添える（利用者が直していないバイトが変わるのは
/// そこだけなので、数だけを知らせる。何も書き換えていなければ、今までどおり名前だけ）
fn saved_notice(path: &Path, standardized: usize) -> Message {
    if standardized == 0 {
        return message!("Saved {}", path.display());
    }
    message!(
        "Saved {} ({} characters written in the standard code)",
        path.display(),
        standardized
    )
}

/// 固定長のレコードの形に合わないまま書く前に尋ねるダイアログの題（英語。対訳表のキー。説明は
/// [`records_save_detail`]）
const SAVE_UNMATCHED_RECORDS: &str = zz_core::text!("Save without matching the record layout?");

/// 尋ねている間に本文が変わったので書かなかった、の知らせ（英語。対訳表のキー）
const NOT_SAVED_TEXT_CHANGED: &str = zz_core::text!("Not saved: the text changed while asking");

/// 固定長のレコードの保存の前の確かめ: 形に合わない所（長さの違う行・定義の文字コードで書けない字のある行・文字コード
/// や改行が定義と違う）があれば、書く前に尋ねる。`!` は尋ねずに押し切り、`:wa` は尋ねずにそのタブを飛ばす。
/// 保存していない変更がなければ確かめない（形の合わないファイルを、直さずに書き戻すだけなら尋ねない）。
/// 何が合わないかは Core が決める
/// （[`Document::records_save_concerns`](zz_core::app::document::Document::records_save_concerns)）。
/// 尋ねる文とログには数・真偽・行の番号・文字コードと改行の名前だけを出し、項目の名前・値・ファイルの名前は出さない
/// （機微なタブでも同じ）
impl DocumentView {
    /// 固定長のレコードの形に合わない所があれば尋ね、「保存する」なら `write` をする。なければ・押し切る
    /// （`Overwrite::Forced`）なら、すぐ `write` をする。「キャンセル」なら何もしない（`:wq` も閉じない）。
    /// 尋ねている間に本文が変わったら、確かめた中身が古いので書かずに知らせる
    ///
    /// 本文で日本語入力の変換をしている途中なら、変換が終わってから確かめて書く（[`Self::after_composition`]。ここは
    /// 書くどの保存も通る）。
    ///
    /// `checked`（書く先と、書いてよい条件）があれば、尋ねる前に調べる仕事でディスクの印を取って条件を確かめ、合わ
    /// なければ尋ねずに止めて知らせる（書かないと決まっているファイルについて尋ねない）
    pub(super) fn confirm_records_then(
        &mut self,
        overwrite: Overwrite,
        checked: Option<(PathBuf, WriteIf)>,
        write: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.read(cx).is_composing() {
            let then = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.confirm_records_then(overwrite, checked, write, window, cx);
            };
            Self::after_composition(then, window, cx);
            return;
        }
        // `!` は尋ねずに押し切るので、全行を測らない
        if overwrite == Overwrite::Forced {
            write(self, window, cx);
            return;
        }
        let started = Instant::now();
        let Some(concerns) = self.records_save_concerns(started, cx) else {
            write(self, window, cx);
            return;
        };
        match checked {
            Some((path, condition)) if condition != WriteIf::Always => {
                let probed = self.host.probe(&path);
                let generation = self.document.generation();
                cx.spawn_in(window, async move |this, cx| {
                    let now = probed.await.stamp();
                    let _ = this.update_in(cx, |this, window, cx| {
                        // 調べている間に打った・読み直したなら、確かめた中身は古いので、はじめから確かめ直す
                        if this.document.generation() != generation {
                            log::debug!("records.save_rechecked reason=text_changed");
                            let checked = Some((path, condition));
                            this.confirm_records_then(overwrite, checked, write, window, cx);
                            return;
                        }
                        match condition.check(now) {
                            Ok(()) => this.ask_records(&concerns, started, write, window, cx),
                            Err(NotWritten::ChangedElsewhere) => {
                                this.show_changed_on_disk(&path, now);
                            }
                            Err(NotWritten::Exists) => {
                                log::debug!("records.save_refused reason=exists");
                                this.show_notice(&DocumentNotice::FileExists);
                            }
                        }
                    });
                })
                .detach();
            }
            Some(_) | None => self.ask_records(&concerns, started, write, window, cx),
        }
    }

    /// 固定長のレコードの形に合わない所 `concerns` を尋ね、「保存する」なら `write` をする（[`Self::confirm_records_then`]）
    fn ask_records(
        &mut self,
        concerns: &SaveConcerns,
        started: Instant,
        write: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (wrong_length, unencodable, encoding, line_ending) = concern_counts(concerns);
        log::debug!(
            "records.save_asked wrong_length={wrong_length} unencodable={unencodable} \
             encoding={encoding} line_ending={line_ending} ms={}",
            started.elapsed().as_millis()
        );
        let detail = records_save_detail(
            concerns,
            self.document.language().records(),
            self.document.encoding(),
            crate::i18n::language(),
        );
        // 問いは、出した時のフォーカスへ答えたあとに戻す。`:w` `:sav` は `:` のパレット（か浮かせたバー）を閉じた
        // 同じ処理の中で来て、フォーカスはまだ閉じた入力欄にあるので、先に本文へ移す（`:q` の問いと同じ）
        self.sync_focus(window, cx);
        let answer = prompt::ask(
            t(SAVE_UNMATCHED_RECORDS),
            Some(&detail),
            &Choices::affirm_or_cancel(zz_core::text!("Save Anyway")),
            window,
            cx,
        );
        let generation = self.document.generation();
        cx.spawn_in(window, async move |this, cx| {
            let save = answer.await.affirms();
            // タブを閉じていれば何もしない
            let _ = this.update_in(cx, |this, window, cx| {
                log::debug!("records.save_answered save={save}");
                if !save {
                    return;
                }
                // 尋ねている間に読み直した・打ったなら、確かめた中身は古い
                if this.document.generation() != generation {
                    log::debug!("records.save_dropped reason=text_changed");
                    this.show_notice(Shown::error(&Message::new(NOT_SAVED_TEXT_CHANGED)));
                    return;
                }
                write(this, window, cx);
            });
        })
        .detach();
    }

    /// `:wa` から: 固定長のレコードの形に合わない所があれば書かずに `report` へ送る（尋ねない。飛ばしたことは `:wa` が
    /// まとめて知らせる）。なければ・`Overwrite::Forced` なら書く（確かめ済み・`!` は確かめないので、書く前に
    /// もう 1 度は全行を測らない。読み取り専用は書く前に決め直し、ほかで書き換えられたかは書く仕事が書く直前に
    /// 確かめる。書かなかったら、このタブでは知らせずに `report` へ送る）
    pub fn write_in_batch(
        &mut self,
        overwrite: Overwrite,
        report: BatchReport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 本文で日本語入力の変換をしている途中なら、変換が終わってから `:w` と同じ段取りで書く（固定長のレコードの形は
        // そのときに確かめ、合わなければ尋ねる。変換が終わると本文が変わるので、ここでは確かめない）
        if self.editor.read(cx).is_composing() {
            let then = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.write(overwrite, window, cx);
            };
            Self::after_composition(then, window, cx);
            return;
        }
        let started = Instant::now();
        if overwrite == Overwrite::Unforced
            && let Some(concerns) = self.records_save_concerns(started, cx)
        {
            let (wrong_length, unencodable, encoding, line_ending) = concern_counts(&concerns);
            log::debug!(
                "records.save_skipped wrong_length={wrong_length} unencodable={unencodable} \
                 encoding={encoding} line_ending={line_ending} ms={}",
                started.elapsed().as_millis()
            );
            report.skip(Skipped::Unmatched(self.title(cx)));
            return;
        }
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            // `:wa` は無題のタブを渡さない
            self.write(overwrite, window, cx);
            return;
        };
        let writing_before = self.in_flight.is_some();
        let force = SaveForce::from(overwrite);
        self.judge_then_write(path, AfterSave::Stay, force, window, cx);
        // 書き始めたら、書かなかったときに `:wa` へ送れるよう、口の写しを持たせる（書いている途中のタブは、書き
        // 終えてからの保存を預かる。その保存は、このタブで知らせる）
        if !writing_before && let Some(in_flight) = self.in_flight.as_mut() {
            in_flight.writing.report = Some(report);
        }
    }

    /// 今の本文が固定長のレコードの形に合わない所（レコードの言語でない・合わない所がなければ `None`）。レコードの
    /// 言語で合っていれば、`started` から測り終えるまでの時間をログに残す（合わなければ、尋ねる・飛ばす行に残す）
    fn records_save_concerns(&self, started: Instant, cx: &App) -> Option<SaveConcerns> {
        // 保存していない変更がなければ確かめない（開いたときから形の合わないファイルを、直さずに書き戻すだけなら
        // 今までどおり書く。直して元に戻し、保存した版に戻ったときも同じ）
        if self.document.changes() == Changes::Saved {
            if self.document.language().records().is_some() {
                log::debug!("records.save_unchecked reason=no_changes");
            }
            return None;
        }
        let concerns = self
            .document
            .records_save_concerns(&RopeText(self.editor.read(cx).text()));
        if concerns.is_none() && self.document.language().records().is_some() {
            log::debug!("records.save_checked ms={}", started.elapsed().as_millis());
        }
        concerns
    }
}

/// ログに書く、合わない所の数と真偽: 長さの違う行の数・書けない字のある行の数・文字コードが違うか・改行が違うか
/// （数と真偽だけ。行の番号・名前・値は書かない）
const fn concern_counts(concerns: &SaveConcerns) -> (usize, usize, bool, bool) {
    let lines = concerns.lines();
    (
        lines.wrong_length,
        lines.unencodable,
        concerns.expected_encoding().is_some(),
        concerns.expected_line_ending().is_some(),
    )
}

/// 尋ねるダイアログの説明: 当たる所を 1 行ずつ（長さの違う行の数・書けない字のある行の数・その最初の行・文字コード・
/// 改行）。`layout` は今の定義（幅と、書けない字を数えた文字コード）、`encoding` は文書の文字コード
fn records_save_detail(
    concerns: &SaveConcerns,
    layout: Option<&RecordLayout>,
    encoding: TextEncoding,
    language: UiLanguage,
) -> String {
    let lines = concerns.lines();
    let mut detail = Vec::new();
    if lines.wrong_length > 0
        && let Some(layout) = layout
    {
        detail.push(message!(
            "Lines that are not {} long: {}",
            layout.width(),
            lines.wrong_length
        ));
    }
    if lines.unencodable > 0
        && let Some(expected) = layout.and_then(RecordLayout::encoding)
    {
        detail.push(message!(
            "Lines with characters that are not in {}: {}",
            expected.display_name(),
            lines.unencodable
        ));
    }
    if let Some(first) = concerns.first_line() {
        detail.push(message!("The first one is line {}", first));
    }
    if let Some(expected) = concerns.expected_encoding() {
        detail.push(message!(
            "The encoding is {}, but the layout expects {}",
            encoding.display_name(),
            expected.display_name()
        ));
    }
    if let Some(expected) = concerns.expected_line_ending() {
        detail.push(message!(
            "The line endings are not all {}",
            expected.display_name()
        ));
    }
    detail
        .iter()
        .map(|line| line.render(language))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 書いている間に預かった保存に、あとの依頼を重ねる: 閉じる依頼はどちらからでも残り、押し切り方はあとの依頼のもの
    #[test]
    fn queued_saves_keep_closing_and_take_the_later_force() {
        let stay = |force| QueuedSave {
            after: AfterSave::Stay,
            force,
        };
        let close = |force| QueuedSave {
            after: AfterSave::Close,
            force,
        };
        assert_eq!(
            close(SaveForce::Forced).merged(stay(SaveForce::Unforced)),
            close(SaveForce::Unforced)
        );
        assert_eq!(
            stay(SaveForce::Unforced).merged(close(SaveForce::Forced)),
            close(SaveForce::Forced)
        );
        assert_eq!(
            stay(SaveForce::Forced).merged(stay(SaveForce::OtherChanges)),
            stay(SaveForce::OtherChanges)
        );
    }

    /// 標準の符号に書き換えた字があったときだけ、保存の知らせに数を添える（英語と日本語）
    #[test]
    fn the_saved_notice_counts_the_characters_written_in_the_standard_code() {
        let path = Path::new("/w/a.txt");
        let notice = |standardized, language| saved_notice(path, standardized).render(language);
        assert_eq!(notice(0, UiLanguage::En), "Saved /w/a.txt");
        assert_eq!(notice(0, UiLanguage::Ja), "/w/a.txt を保存しました");
        assert_eq!(
            notice(2, UiLanguage::En),
            "Saved /w/a.txt (2 characters written in the standard code)"
        );
        assert_eq!(
            notice(2, UiLanguage::Ja),
            "/w/a.txt を保存しました（2 字を標準の符号で書きました）"
        );
    }
}
