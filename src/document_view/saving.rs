//! 保存と、名前を付けて保存。
//!
//! 自分のファイルへの保存（保存・`:w`・`:wq`・`:wa`、名前を付けて保存で今のファイルを選んだとき）を通すかは、付帯情報が 1 か所で決める
//! （[`Document::judge_save`](zz_core::app::document::Document::judge_save)）: 読み取り専用のタブは書かず、
//! 読んだあと（保存したあと）にほかで書き換えられていたら書かずに止めて知らせる。押し切るのは、`!` を付けた
//! `:w!` など（両方）と、パレットの「保存（ほかの変更を上書き）」（ほかの変更だけ）。
//! 別のファイルへの名前を付けて保存は、読み取り専用のタブでも通し、ほかで書き換えられたかも確かめない
//! （[`Document::judge_write`](zz_core::app::document::Document::judge_write)）。
//!
//! 設定で、本文の末尾に改行を足して書く（[`Document::adds_final_newline`](zz_core::app::document::Document::adds_final_newline)）。
//! 本文に足すのは書けたあと（止めた保存・書けなかった保存では本文を変えない）。

use std::borrow::Cow;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui_kit::{Context, Window};
use zz_core::app::document::{
    Changes, CloseCheck, DiskStamp, DocumentEvent, DocumentNotice, SaveForce, SaveVerdict, Verdict,
    WriteTarget,
};
use zz_core::message;
use zz_core::text::history::EmptyLastLine;
use zz_core::vim::{ModeKind, Overwrite};

use super::editor::TextChange;
use super::notices::Shown;
use super::{DocumentView, DocumentViewEvent};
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

impl DocumentView {
    /// 今の文字コード・改行コードで保存する（保存のショートカット・メニュー・パレット）。
    /// 無題のタブなら保存先を尋ねる。読み取り専用なら書かない
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Overwrite::Guarded, window, cx);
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
        cx.defer_in(window, move |this, window, cx| {
            match this.close_check(cx) {
                // 読んだ・保存したことのあるファイルがほかで消えていたら、作り直さずに、知らせて閉じる
                CloseCheck::Close if this.file_gone() => {
                    log::debug!("file.exit_unwritten reason=gone");
                    cx.emit(DocumentViewEvent::CloseWithNotice(
                        DocumentNotice::ClosedFileGone,
                    ));
                }
                CloseCheck::Close => cx.emit(DocumentViewEvent::CloseRequested),
                CloseCheck::Confirm(_) => this.save_then(AfterSave::Close, overwrite, window, cx),
            }
        });
    }

    /// 読んだ・保存したことのあるファイルが、今はディスクにない（[`Document::file_gone`](zz_core::app::document::Document::file_gone)）
    fn file_gone(&self) -> bool {
        let now = self
            .document
            .path()
            .and_then(|path| self.host.disk_stamp(path));
        self.document.file_gone(now)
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
        let (verdict, now) = self.judge_save_now(force);
        // `:wq` で、読み取り専用・ほかで書き換えられていて書けないが、書くもの（保存していない変更）もないなら、
        // 書かずに閉じる（`:x` `ZZ` は変更がなければここへ来ずに閉じる。ディスクのほかの変更はそのまま残る）
        if after == AfterSave::Close
            && self.document.changes() == Changes::Saved
            && !verdict.writes()
        {
            Self::after_save(after, cx);
            return;
        }
        if self.refuse_save(verdict, &path, now) {
            return;
        }
        // 固定長のレコードの形を確かめて尋ねたなら、答えるまでの間にほかで書き換えられたかもしれないので、
        // 書く直前の印でもう 1 度決める
        let write = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.judge_then_write(path, after, force, window, cx);
        };
        self.confirm_records_then(force.overwrite(), write, window, cx);
    }

    /// ディスクの今の印で決め直して、書けるなら `path` に書き、書けたら `after` をする（書けないなら知らせる）
    fn judge_then_write(
        &mut self,
        path: PathBuf,
        after: AfterSave,
        force: SaveForce,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (verdict, now) = self.judge_save_now(force);
        if self.refuse_save(verdict, &path, now) {
            return;
        }
        if self.write_to(path, force.overwrite(), window, cx) {
            if verdict == SaveVerdict::WriteOverOtherChanges {
                log::debug!("external_change.overwritten");
            }
            Self::after_save(after, cx);
        }
    }

    /// 読み取り専用・ほかで書き換えられていて書かないなら、知らせて真（`now` は判定に使ったディスクの今の印）
    fn refuse_save(&mut self, verdict: SaveVerdict, path: &Path, now: Option<DiskStamp>) -> bool {
        match verdict {
            SaveVerdict::ReadOnly => self.show_notice(&DocumentNotice::SaveBlocked),
            SaveVerdict::ChangedElsewhere => self.show_changed_on_disk(path, now),
            SaveVerdict::Write | SaveVerdict::WriteOverOtherChanges => return false,
        }
        true
    }

    /// このタブのファイルに保存するか（ディスクの今の印を 1 度だけ取って、付帯情報が決める。`:wa` も使う）
    pub fn judge_save(&self, force: SaveForce) -> SaveVerdict {
        self.judge_save_now(force).0
    }

    /// [`Self::judge_save`] と、比べたディスクの今の印（止めたときにログに書く）。
    ///
    /// 印は画面のスレッドで取る（タブに戻ったときの確かめと違い、裏に回さない）: 書く直前の印と比べないと、その間の
    /// ほかの書き換えを黙って上書きする。タブに戻ったときに裏で取り始めた印は待たず、ここで取り直す。固定長のレコードの
    /// 形を尋ねたときは、答えを待つ間があくので、書く前にもう 1 度取る（[`Self::judge_then_write`]）。
    /// 押し切る保存では、印は押し切ったかを debug のログに書くためだけに要るので、ログが debug でなければ取らない
    /// （印がないので、押し切ったと判定されることがあるが、書くことに変わりはなく、ログにも書かれない）
    fn judge_save_now(&self, force: SaveForce) -> (SaveVerdict, Option<DiskStamp>) {
        let needs_stamp = force.stops_for_other_changes() || log::log_enabled!(log::Level::Debug);
        let now = self
            .document
            .path()
            .filter(|_| needs_stamp)
            .and_then(|path| self.host.disk_stamp(path));
        (self.document.judge_save(force, now), now)
    }

    /// ほかで書き換えられていたので書かなかった、と知らせる（ログにも残す。`now` は判定に使ったディスクの今の印。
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
        self.ask_and_save(AfterSave::Stay, Overwrite::Guarded, window, cx);
    }

    /// 保存先を尋ねて保存し、保存できたら `after` をする
    fn ask_and_save(
        &mut self,
        after: AfterSave,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self.base_directory();
        let suggested = self.document.suggested_name(
            &RopeText(self.editor.read(cx).text()),
            crate::i18n::language(),
        );
        let answer = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = answer.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                // 今のファイル（別の名前で指していても）を選んだら、保存と同じ段取りで書く（ほかで書き換えられて
                // いれば、書かずに止める。`:sav` で今のファイルを指したときと同じ）
                if this.write_target(&path) == WriteTarget::OwnFile {
                    this.save_then(after, overwrite, window, cx);
                    return;
                }
                let write = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    if this.write_to(path, overwrite, window, cx) {
                        Self::after_save(after, cx);
                    }
                };
                this.confirm_records_then(overwrite, write, window, cx);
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

    /// 新しいファイルのタブを自分のファイルへ保存するなら、親のフォルダを作る（途中のフォルダも。あれば何もしない）。
    /// 読んだことのあるファイルと、別のファイルへの保存（名前を付けて保存）は作らない（なければ書けずに失敗する）
    fn make_parent_of_new_file(&self, path: &Path) -> Result<(), crate::file::SaveError> {
        let own_new_file = self.document.is_new_file() && self.document.path() == Some(path);
        match path.parent() {
            Some(parent) if own_new_file && !parent.as_os_str().is_empty() => self
                .host
                .create_dir(parent)
                .map_err(crate::file::SaveError::Io),
            _ => Ok(()),
        }
    }

    /// `path` に書く。書けたら true（書けなければステータスバーに知らせる。
    /// 読み取り専用のタブのファイルへは、`Overwrite::Forced` でなければ書かない）
    pub(super) fn write_to(
        &mut self,
        path: PathBuf,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.judge_write(&path, overwrite) == Verdict::Block {
            self.show_notice(&DocumentNotice::SaveBlocked);
            return false;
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
        // 伝える Event の行に、パスを出さない）。機微なファイルを指すシンボリックリンクへの保存も同じ。タブが
        // 機微になったかは、あとの見直しが正しい値にする
        let detected = crate::languages::detect_path_resolving(&path);
        if detected.is_sensitive() {
            crate::logger::set_sensitive_open(true);
        }
        // 書くバイト列を作り、そのバイト列から次の「もと」の記録を作る（書いたあとに符号化し直さない。
        // 記録は書けたときだけ使い、書けなければ捨てる）
        let saved = match zz_core::encoding::encode_with(&written, encoding, &line_endings, &bytes)
        {
            Ok(encoded) => {
                let record = self.document.after_save_bytes(&encoded, &written, &bytes);
                self.make_parent_of_new_file(&path)
                    .and_then(|()| self.host.save_file(&path, &encoded))
                    .map(|()| record)
            }
            Err(error) => Err(crate::file::SaveError::Encode(error)),
        };
        match saved {
            Ok(original_bytes) => {
                // 本文を書いた中身にそろえる。保存した版は、足した改行まで入れた版
                let revision = if final_newline {
                    self.append_final_newline(window, cx);
                    // 足した改行が最後の行の終わりの印になる（数えていた終わりの空の行は、その前の行になった）
                    self.vim.machine.final_newline_added();
                    self.seal_history(cx)
                } else {
                    revision
                };
                let original_line_endings = self.document.after_save(&written, &line_endings);
                let standardized = bytes.standardized();
                // 読んだときのバイト列のまま書いた行があれば、数だけを残す（字・符号・行の番号・名前は出さない）
                if let Some(kept) = original_bytes.as_ref().map(|kept| kept.counts().lines) {
                    log::debug!("file.kept_bytes lines={kept} standardized={standardized}");
                }
                self.show_notice(Shown::info(&saved_notice(&path, standardized)));
                // 次の保存は、いま書いたものと比べる
                let disk = self.host.disk_stamp(&path);
                self.send_document(
                    DocumentEvent::Saved {
                        path: path.into(),
                        revision,
                        encoding,
                        original_line_endings,
                        original_bytes,
                        detected,
                        disk,
                    },
                    window,
                    cx,
                );
                self.refresh_file_mode();
                self.refresh_git(window, cx);
                true
            }
            Err(error) => {
                self.show_notice(Shown::error(&message!("Cannot save: {}", error)));
                false
            }
        }
    }

    /// テキストを `path`（このタブのファイルでない）に書く。書けたら true（書けなければステータスバーに知らせる）。
    ///
    /// 書くバイト列は保存と同じ（末尾に足す改行・改行コード・文字コード）。このタブのファイル・保存した版・
    /// 元に戻す履歴・本文は変えない（末尾の改行も、書いたものにだけ足す）。`:w ファイル`
    pub(super) fn write_copy_to(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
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
        let saved = zz_core::encoding::encode_with(
            &written,
            self.document.encoding(),
            &line_endings,
            &bytes,
        )
        .map_err(crate::file::SaveError::Encode)
        .and_then(|encoded| self.host.save_file(path, &encoded).map(|()| encoded.len()));
        match saved {
            Ok(written_bytes) => {
                // 機微な定義に当たる名前へ書いたなら、知らせの全文をログに出さない（タブが機微かは、あとの見直しが
                // 正しい値に戻す）
                if crate::languages::detect_path_resolving(path).is_sensitive() {
                    crate::logger::set_sensitive_open(true);
                }
                log::debug!("file.copy_written bytes={written_bytes}");
                self.show_notice(Shown::info(&saved_notice(path, bytes.standardized())));
                true
            }
            Err(error) => {
                self.show_notice(Shown::error(&message!("Cannot save: {}", error)));
                false
            }
        }
    }

    /// 書けたあとで、本文の末尾にも改行を足す（ふつうの編集なので元に戻せる。Vim の Insert モードの途中なら、
    /// 打っている段に入る: Vim の外の書き換え（[`Self::change_text_outside_vim`]）としない）。
    ///
    /// 選択とカーソルは動かさない: 末尾に足すので位置はずれないが、エディタコンポーネントは編集した所へカーソルを
    /// 寄せて選択を 1 つにするので、足す前の選択に戻す。エディタコンポーネントから選択の一覧は読めないので、戻せる
    /// のは今の選択（向きも）と、zz が覚えている矩形選択・次の同じ語を選んで足した選択。
    /// Vim の外でカーソルが動いたことにもしない（Insert モードの回数と `.` の記録を、保存の前後でつなぐ）
    fn append_final_newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (end, current, reversed) = {
            let state = self.editor.read(cx);
            (
                state.text().len(),
                state.selected_range(),
                state.is_selection_reversed(),
            )
        };
        let others = self.other_selections(&current);
        let change = TextChange::Replace {
            range: end..end,
            text: "\n",
        };
        if self.change_text(change, window, cx) == Verdict::Block {
            return;
        }
        self.editor.update(cx, |state, cx| {
            state.set_selected_range_with_direction(current, reversed, cx);
            for range in others {
                state.add_selection(range, cx);
            }
        });
        log::debug!("file.final_newline_added");
    }

    /// 今の選択 `current` のほかに、zz が覚えている選択（Visual モードの矩形選択の行ごとの範囲・次の同じ語を選んで
    /// 足した選択。足した選択は、今の選択がその 1 つのときだけ: [`Self::keep_occurrences_with`]）
    fn other_selections(&mut self, current: &Range<usize>) -> Vec<Range<usize>> {
        let known = if self.active_vim_mode() == Some(ModeKind::VisualBlock) {
            &self.vim.block
        } else {
            self.keep_occurrences_with(current);
            &self.occurrences
        };
        known
            .iter()
            .filter(|range| *range != current)
            .cloned()
            .collect()
    }

    /// `path` に書くのを通すか（読み取り専用のタブのファイルへの上書きを止める）
    fn judge_write(&self, path: &Path, overwrite: Overwrite) -> Verdict {
        self.document
            .judge_write(self.write_target(path), overwrite)
    }

    /// `path` がこのタブのファイルか。別の名前（`..` を含むパス・シンボリックリンク）で指していても、
    /// 同じファイルならこのタブのファイル
    pub(super) fn write_target(&self, path: &Path) -> WriteTarget {
        let Some(own) = self.document.path() else {
            return WriteTarget::OtherFile;
        };
        let same = own == path || {
            let canonical = self.host.canonical_path(path);
            canonical.is_some() && canonical == self.host.canonical_path(own)
        };
        if same {
            WriteTarget::OwnFile
        } else {
            WriteTarget::OtherFile
        }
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
    pub(super) fn confirm_records_then(
        &mut self,
        overwrite: Overwrite,
        write: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let (wrong_length, unencodable, encoding, line_ending) = concern_counts(&concerns);
        log::debug!(
            "records.save_asked wrong_length={wrong_length} unencodable={unencodable} \
             encoding={encoding} line_ending={line_ending} ms={}",
            started.elapsed().as_millis()
        );
        let detail = records_save_detail(
            &concerns,
            self.document.language().records(),
            self.document.encoding(),
            crate::i18n::language(),
        );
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

    /// `:wa` から: 固定長のレコードの形に合わない所があれば書かずに偽を返す（尋ねない。飛ばしたことは `:wa` が
    /// まとめて知らせる）。なければ・`Overwrite::Forced` なら書いて真（確かめ済み・`!` は確かめないので、書く前に
    /// もう 1 度は全行を測らない。読み取り専用・ほかで書き換えられた、は書く直前に決め直す）
    pub fn write_in_batch(
        &mut self,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let started = Instant::now();
        if overwrite == Overwrite::Guarded
            && let Some(concerns) = self.records_save_concerns(started, cx)
        {
            let (wrong_length, unencodable, encoding, line_ending) = concern_counts(&concerns);
            log::debug!(
                "records.save_skipped wrong_length={wrong_length} unencodable={unencodable} \
                 encoding={encoding} line_ending={line_ending} ms={}",
                started.elapsed().as_millis()
            );
            return false;
        }
        match self.document.path().map(Path::to_path_buf) {
            Some(path) => self.judge_then_write(
                path,
                AfterSave::Stay,
                SaveForce::from(overwrite),
                window,
                cx,
            ),
            // `:wa` は無題のタブを渡さない
            None => self.write(overwrite, window, cx),
        }
        true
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
