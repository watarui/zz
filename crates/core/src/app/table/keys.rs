//! キーの振り分けと、どちらの流儀（[`KeyStyle`]）でも同じキー（矢印・Tab・Enter・Delete・Esc）。
//!
//! 書いている途中のキーは `editing.rs`、Vim の文字のキーは `vim_keys.rs` が扱う。
//! Vim を使わないときは表計算ソフトと同じで、打った文字でそのまま書き始める。

use super::motion::Motion;
use super::{Caret, KeyStyle, Mode, Pending, Shape, Step};
use crate::key::{Key, KeyInput, Modifier};

impl Step<'_, '_> {
    /// キー 1 回。受け取らなかったら `false`（入力欄やアプリのショートカットに任せる）
    pub(super) fn key(&mut self, input: KeyInput) -> bool {
        // アプリのショートカット（Cmd）は使わない（Shell も渡さない）
        if input.modifier == Modifier::Platform {
            return false;
        }
        if self.editing() {
            return self.editing_key(input);
        }
        match self.table.settings.keymap {
            KeyStyle::Vim => self.vim_key(input),
            KeyStyle::Plain => self.plain_key(input),
        }
    }

    /// Vim を使わないとき: 打った文字でそのまま書き始める
    fn plain_key(&mut self, input: KeyInput) -> bool {
        match (input.key, input.modifier) {
            (Key::Char(ch), Modifier::None | Modifier::Shift) if !ch.is_control() => {
                self.collapse();
                self.start_editing(Some(ch.to_string()), Caret::End);
                true
            }
            // Ctrl と文字はアプリのショートカットに任せる
            (Key::Char(_), _) => false,
            (key, modifier) => self.special_key(key, modifier, None),
        }
    }

    /// 文字でないキー（矢印・Tab・Enter など）。どちらの流儀でも同じ
    pub(super) fn special_key(
        &mut self,
        key: Key,
        modifier: Modifier,
        count: Option<usize>,
    ) -> bool {
        let shift = modifier == Modifier::Shift;
        let motion = match key {
            Key::Left => Motion::Left,
            Key::Right => Motion::Right,
            Key::Up => Motion::Up,
            Key::Down => Motion::Down,
            Key::Home => Motion::RowStart,
            Key::End => Motion::RowEnd,
            Key::PageUp => Motion::PageUp,
            Key::PageDown => Motion::PageDown,
            Key::Tab if shift => Motion::PreviousCell,
            Key::Tab => Motion::NextCell,
            Key::Enter | Key::F2 => {
                self.collapse();
                self.start_editing(None, Caret::End);
                return true;
            }
            Key::Delete | Key::Backspace => {
                self.clear_target();
                return true;
            }
            Key::Escape => {
                self.escape();
                return true;
            }
            Key::Char(_) => return false,
        };
        if shift && key != Key::Tab {
            // Shift と矢印: 範囲を選ぶ
            if self.table.mode == Mode::Normal {
                self.table.mode = Mode::Visual {
                    anchor: self.table.cursor,
                    shape: Shape::Cells,
                };
            }
        } else if !self.vim() {
            // 表計算ソフトと同じく、動いたら選択を外す
            self.collapse();
        }
        self.move_by(motion, count);
        true
    }

    /// Esc: 打ちかけのキーを捨て、選択を外す
    pub(super) fn escape(&mut self) {
        self.table.pending = Pending::default();
        self.collapse();
    }
}
