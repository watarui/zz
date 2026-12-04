//! システムのクリップボード（アプリのショートカットやメニューのコピー・カット・貼り付け）。
//! 書いている途中は入力欄に任せる。

use super::{Command, Step};
use crate::sheet::edit;

impl Step<'_, '_> {
    /// 選んでいる範囲（なければカーソルのセル）の見えている行を、タブ区切りで置く
    pub(super) fn copy(&mut self) {
        if self.editing() {
            return;
        }
        let rect = self.target().rect;
        let rows = self.visible(rect.rows());
        let values = edit::values(self.sheet(), self.view.text, &rows, &rect.columns());
        self.out.push(Command::Copy(edit::to_clipboard(&values)));
    }

    pub(super) fn cut(&mut self) {
        if self.editing() || !self.editable() {
            return;
        }
        self.copy();
        self.clear_target();
    }

    pub(super) fn paste_clipboard(&mut self, text: &str) {
        if self.editing() || !self.editable() {
            return;
        }
        let values = edit::from_clipboard(text);
        self.put(&values, self.target().rect);
    }
}
