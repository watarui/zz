//! 保存と、名前を付けて保存。

use std::path::PathBuf;

use gpui_kit::{Context, Window};
use zz_core::app::document::DocumentEvent;

use super::messages::Severity;
use super::{DocumentView, ViewEvent};
use crate::i18n::tf;

/// 保存できたあとにすること（`:wq` `:x` は閉じる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterSave {
    Stay,
    Close,
}

impl DocumentView {
    /// 今の文字コード・改行コードで保存する。スクラッチパッドなら保存先を尋ねる
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_then(AfterSave::Stay, window, cx);
    }

    /// 保存して、保存できたら `after` をする。保存先を尋ねるときは、選んで書き終えてからする。
    /// 尋ねるのをやめたとき・書けなかったときはしない（閉じると中身を失うので）
    pub(super) fn save_then(
        &mut self,
        after: AfterSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.document.path().map(std::path::Path::to_path_buf) {
            Some(path) => {
                if self.write_to(path, window, cx) {
                    Self::after_save(after, cx);
                }
            }
            None => self.ask_and_save(after, window, cx),
        }
    }

    /// 保存先を尋ねて保存する
    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_and_save(AfterSave::Stay, window, cx);
    }

    /// 保存先を尋ねて保存し、保存できたら `after` をする
    fn ask_and_save(&mut self, after: AfterSave, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self
            .document
            .path()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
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
                if this.write_to(path, window, cx) {
                    Self::after_save(after, cx);
                }
            });
        })
        .detach();
    }

    fn after_save(after: AfterSave, cx: &mut Context<Self>) {
        match after {
            AfterSave::Stay => {}
            AfterSave::Close => cx.emit(ViewEvent::CloseRequested),
        }
    }

    /// `path` に書く。書けたら true（書けなければステータスバーに知らせる）
    pub(super) fn write_to(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let encoding = self.document.encoding();
        let text = self.state.read(cx).text().to_string();
        // 変わっていない行は、読み込んだときの改行コードのまま書く
        let line_endings = self.document.save_line_endings(&text);
        match self.host.save_file(&path, &text, encoding, &line_endings) {
            Ok(()) => {
                let original_line_endings = self.document.after_save(&text, &line_endings);
                self.notify_message(tf!("Saved {}", path.display()), Severity::Info);
                let detected = crate::languages::detect_path(&path);
                self.send_document(
                    DocumentEvent::Saved {
                        path,
                        encoding,
                        original_line_endings,
                        detected,
                    },
                    window,
                    cx,
                );
                self.refresh_file_mode();
                self.refresh_git(cx);
                true
            }
            Err(error) => {
                self.notify_message(tf!("Cannot save: {}", error), Severity::Error);
                false
            }
        }
    }
}
