//! 保存と、名前を付けて保存。
//!
//! 読み取り専用のタブは、自分のファイルに書かない（`!` を付けた `:w!` などは書く）。
//! 別のファイルへの名前を付けて保存は通す（[`Document::judge_write`](zz_core::app::document::Document::judge_write)）。

use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui_kit::{Context, Window};
use zz_core::app::document::{Changes, DocumentEvent, DocumentNotice, Verdict, WriteTarget};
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
    /// スクラッチパッドなら保存先を尋ねる。読み取り専用なら書かない
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Overwrite::Guarded, window, cx);
    }

    /// 保存する（`:w` `:w!` `:wa` `:wa!`）。`Overwrite::Forced` なら読み取り専用でも書く
    pub fn write(&mut self, overwrite: Overwrite, window: &mut Window, cx: &mut Context<Self>) {
        self.save_then(AfterSave::Stay, overwrite, window, cx);
    }

    /// 保存して、保存できたら `after` をする。保存先を尋ねるときは、選んで書き終えてからする。
    /// 尋ねるのをやめたとき・書けなかったときはしない（閉じると中身を失うので）
    pub(super) fn save_then(
        &mut self,
        after: AfterSave,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            self.ask_and_save(after, overwrite, window, cx);
            return;
        };
        // `:wq` `:x` `ZZ` で、読み取り専用で書けないが、書くもの（保存していない変更）もないなら、書かずに閉じる
        // （Vim の `:x` `ZZ` は変更がなければ書かない）
        if after == AfterSave::Close
            && self.document.changes() == Changes::Saved
            && self.judge_write(&path, overwrite) == Verdict::Block
        {
            Self::after_save(after, cx);
            return;
        }
        if self.write_to(path, overwrite, window, cx) {
            Self::after_save(after, cx);
        }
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
                self.send_document(
                    DocumentEvent::Saved {
                        path,
                        revision,
                        encoding,
                        original_line_endings,
                        detected,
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

    /// 読み取り専用のタブを `:wa` で保存するか（自分のファイルへの上書きを止めないか）
    pub fn judge_overwrite(&self, overwrite: Overwrite) -> Verdict {
        self.document.judge_write(WriteTarget::OwnFile, overwrite)
    }
}
