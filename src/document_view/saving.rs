//! 保存と、名前を付けて保存。
//!
//! 自分のファイルへの保存（保存・`:w`・`:wq`・`:wa`）を通すかは、付帯情報が 1 か所で決める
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
    Changes, DiskStamp, DocumentEvent, DocumentNotice, SaveForce, SaveVerdict, Verdict, WriteTarget,
};
use zz_core::message;
use zz_core::sheet::line_endings;
use zz_core::text::history::EmptyLastLine;
use zz_core::vim::{ModeKind, Overwrite};

use super::editor::TextChange;
use super::notices::Shown;
use super::{DocumentView, DocumentViewEvent};
use crate::rope_text::RopeText;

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
        // `:wq` `:x` `ZZ` で、読み取り専用・ほかで書き換えられていて書けないが、書くもの（保存していない変更）も
        // ないなら、書かずに閉じる（Vim の `:x` `ZZ` は変更がなければ書かない。ディスクのほかの変更はそのまま残る）
        if after == AfterSave::Close
            && self.document.changes() == Changes::Saved
            && !verdict.writes()
        {
            Self::after_save(after, cx);
            return;
        }
        match verdict {
            SaveVerdict::ReadOnly => self.show_notice(&DocumentNotice::SaveBlocked),
            SaveVerdict::ChangedElsewhere => self.show_changed_on_disk(&path, now),
            SaveVerdict::Write | SaveVerdict::WriteOverOtherChanges => {
                if self.write_to(path, force.overwrite(), window, cx) {
                    if verdict == SaveVerdict::WriteOverOtherChanges {
                        log::debug!("external_change.overwritten");
                    }
                    Self::after_save(after, cx);
                }
            }
        }
    }

    /// このタブのファイルに保存するか（ディスクの今の印を 1 度だけ取って、付帯情報が決める。`:wa` も使う）
    pub fn judge_save(&self, force: SaveForce) -> SaveVerdict {
        self.judge_save_now(force).0
    }

    /// [`Self::judge_save`] と、比べたディスクの今の印（止めたときにログに書く）。
    ///
    /// 印は画面のスレッドで取る（タブに戻ったときの確かめと違い、裏に回さない）: 書く直前の印と比べないと、その間の
    /// ほかの書き換えを黙って上書きする。タブに戻ったときに裏で取り始めた印は待たず、ここで取り直す
    fn judge_save_now(&self, force: SaveForce) -> (SaveVerdict, Option<DiskStamp>) {
        let now = self
            .document
            .path()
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

    /// 保存先を尋ねて保存する。読み取り専用なら、このタブのファイルは選んでも書かない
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
                if this.write_to(path, overwrite, window, cx) {
                    Self::after_save(after, cx);
                }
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
        // 変わっていない行は、読み込んだときの改行コードのまま書く（比べるのは上限の時刻まで）
        let deadline = Instant::now() + line_endings::TIME_LIMIT;
        let line_endings = self.document.save_line_endings(&written, Some(deadline));
        // 機微な定義に当たる名前へ保存するなら、書く前にログを切り替える（保存の知らせの全文・保存したことを
        // 伝える Event の行に、パスを出さない）。タブが機微になったかは、あとの見直しが正しい値にする
        let detected = crate::languages::detect_path(&path);
        if detected.is_sensitive() {
            crate::logger::set_sensitive_open(true);
        }
        match self
            .host
            .save_file(&path, &written, encoding, &line_endings)
        {
            Ok(()) => {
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
                self.show_notice(Shown::info(&message!("Saved {}", path.display())));
                // 次の保存は、いま書いたものと比べる
                let disk = self.host.disk_stamp(&path);
                self.send_document(
                    DocumentEvent::Saved {
                        path: path.into(),
                        revision,
                        encoding,
                        original_line_endings,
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
    fn write_target(&self, path: &Path) -> WriteTarget {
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
