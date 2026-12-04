//! 保存と、名前を付けて保存。

use std::path::PathBuf;

use gpui_kit::{Context, Window};
use zz_core::app::document::DocumentEvent;

use super::DocumentView;
use super::messages::Severity;
use crate::file;
use crate::i18n::tf;

impl DocumentView {
    /// 今の文字コード・改行コードで保存する。スクラッチパッドなら保存先を尋ねる
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.document.path().map(std::path::Path::to_path_buf) {
            Some(path) => self.write_to(path, window, cx),
            None => self.save_as(window, cx),
        }
    }

    /// 保存先を尋ねて保存する
    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            let _ = this.update_in(cx, |this, window, cx| this.write_to(path, window, cx));
        })
        .detach();
    }

    pub(super) fn write_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let encoding = self.document.encoding();
        let line_ending = self.document.line_ending();
        let text = self.state.read(cx).text().to_string();
        match file::save(&path, &text, encoding, line_ending) {
            Ok(()) => {
                self.notify_message(tf!("Saved {}", path.display()), Severity::Info);
                let detected = crate::languages::detect_path(&path);
                self.send_document(
                    DocumentEvent::Saved {
                        path,
                        encoding,
                        line_ending,
                        detected,
                    },
                    window,
                    cx,
                );
                self.refresh_file_mode();
                self.refresh_git(cx);
            }
            Err(error) => self.notify_message(tf!("Cannot save: {}", error), Severity::Error),
        }
    }
}
