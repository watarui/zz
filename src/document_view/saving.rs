//! 保存と、名前を付けて保存。
//!
//! 自分のファイルへの保存（保存・`:w`・`:wq`・`:wa`）を通すかは、付帯情報が 1 か所で決める
//! （[`Document::judge_save`](zz_core::app::document::Document::judge_save)）: 読み取り専用のタブは書かず、
//! 読んだあと（保存したあと）にほかで書き換えられていたら書かずに止めて知らせる。押し切るのは、`!` を付けた
//! `:w!` など（両方）と、パレットの「保存（ほかの変更を上書き）」（ほかの変更だけ）。
//! 別のファイルへの名前を付けて保存は、読み取り専用のタブでも通し、ほかで書き換えられたかも確かめない
//! （[`Document::judge_write`](zz_core::app::document::Document::judge_write)）。
//!
//! 設定で、書く前に本文の末尾に改行を足す（[`Document::adds_final_newline`](zz_core::app::document::Document::adds_final_newline)）。
//! 足すのは書くと決めたあと（止めた保存では本文を変えない）。

use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui_kit::{Context, Window};
use zz_core::app::document::{
    Changes, DocumentEvent, DocumentNotice, SaveForce, SaveVerdict, Verdict, WriteTarget,
};
use zz_core::sheet::line_endings;
use zz_core::vim::Overwrite;

use super::notices::Severity;
use super::{DocumentView, DocumentViewEvent};
use crate::i18n::tf;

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
        let verdict = self.judge_save(force);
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
            SaveVerdict::ChangedElsewhere => self.show_changed_on_disk(&path),
            SaveVerdict::Write | SaveVerdict::WriteOverOtherChanges => {
                if self.write_to(path, force.overwrite(), window, cx) {
                    if verdict == SaveVerdict::WriteOverOtherChanges {
                        log::debug!("external change: saved over the changes made elsewhere");
                    }
                    Self::after_save(after, cx);
                }
            }
        }
    }

    /// このタブのファイルに保存するか（ディスクの今の印を 1 度だけ取って、付帯情報が決める。`:wa` も使う）
    pub fn judge_save(&self, force: SaveForce) -> SaveVerdict {
        let now = self
            .document
            .path()
            .and_then(|path| self.host.disk_stamp(path));
        self.document.judge_save(force, now)
    }

    /// ほかで書き換えられていたので書かなかった、と知らせる（ログにも残す。ログはふだんも残る info の行なので、
    /// ファイルの名前だけにしてフォルダの名前は書かない）
    fn show_changed_on_disk(&mut self, path: &Path) {
        log::info!(
            "external change: not saved, {} was changed elsewhere since it was read (read {:?}, now {:?})",
            crate::logger::name_of(path),
            self.document.disk(),
            self.host.disk_stamp(path)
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
        let suggested = match self.document.path().and_then(std::path::Path::file_name) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => format!("{}.txt", self.title(cx)),
        };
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
        // 末尾に改行を足す設定なら、書く前に本文にも足す（ふつうの編集の 1 段なので元に戻せ、書いた中身と画面が
        // そろう。カーソルは動かさない）
        if self
            .document
            .adds_final_newline(&self.text(cx), &self.config)
            && self.rewrite_text(|text| format!("{text}\n"), window, cx) == Verdict::Allow
        {
            log::debug!("save: added a newline at the end of the text");
        }
        let encoding = self.document.encoding();
        // 保存の前と後の打鍵を 1 段にまとめない（保存した版を履歴に残し、元に戻して保存した時に戻れるように）
        let revision = self.seal_history(cx);
        let text = self.text(cx);
        // 変わっていない行は、読み込んだときの改行コードのまま書く（比べるのは上限の時刻まで）
        let deadline = Instant::now() + line_endings::TIME_LIMIT;
        let line_endings = self.document.save_line_endings(&text, Some(deadline));
        match self.host.save_file(&path, &text, encoding, &line_endings) {
            Ok(()) => {
                let original_line_endings = self.document.after_save(&text, &line_endings);
                self.show_notice_text(tf!("Saved {}", path.display()), Severity::Info);
                let detected = crate::languages::detect_path(&path);
                // 次の保存は、いま書いたものと比べる
                let disk = self.host.disk_stamp(&path);
                self.send_document(
                    DocumentEvent::Saved {
                        path,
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
                self.show_notice_text(tf!("Cannot save: {}", error), Severity::Error);
                false
            }
        }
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
