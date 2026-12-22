//! セルの入力欄: 開く・確定する（Enter・Tab・Esc・`jk`）・取り消す（Vim を使わないときの Esc）。
//!
//! 入力欄の中身は画面が持ち、[`View::draft`](super::View::draft) で読む。確定はセルの値の置き換え
//! （`sync.rs` の `replace`）で頼む。

use super::motion::Motion;
use super::sync::After;
use super::{Caret, Draft, Mode, Pending, Settings, Step, TableEffect};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::next::ESCAPE_TIMEOUT_MS;
use crate::sheet::edit;

/// 入力欄を閉じたあとの行き先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Stay,
    Down,
    Right,
    Left,
}

impl Settings {
    /// 1 文字目 `pending` を待っているところへ、時刻 `at` に `ch` を打った。抜ける 2 文字がそろったら、その 1 文字目
    fn completes_escape(
        &self,
        pending: Option<(char, Millis)>,
        ch: char,
        at: Millis,
    ) -> Option<char> {
        let (first, since) = pending?;
        let in_time = at.0.saturating_sub(since.0) <= ESCAPE_TIMEOUT_MS;
        let known = self
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == first && sequence.second() == ch);
        (in_time && known).then_some(first)
    }

    /// `ch` が抜ける 2 文字の 1 文字目になれるか
    fn starts_escape(&self, ch: char) -> bool {
        self.escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch)
    }
}

/// 入力欄に入ってしまった 1 文字目（カーソルの直前の `first`）を取り除いた中身。直前が `first` でなければ `None`
fn without_typed(draft: Draft<'_>, first: char) -> Option<String> {
    let Draft { text, caret } = draft;
    let head = text.get(..caret)?.strip_suffix(first)?;
    Some(format!("{head}{}", text.get(caret..).unwrap_or_default()))
}

impl Step<'_, '_> {
    /// カーソルのセルに入力欄を開く。`text` が `None` なら今の値から始める
    pub(super) fn start_editing(&mut self, text: Option<String>, caret: Caret) {
        if !self.editable() {
            return;
        }
        let text = text.unwrap_or_else(|| {
            self.sheet()
                .value(self.view.text, self.table.cursor)
                .into_owned()
        });
        self.table.pending = Pending::default();
        self.table.mode = Mode::Editing {
            pending_escape: None,
        };
        self.out.push(TableEffect::OpenCellEditor {
            text: text.into(),
            caret,
        });
    }

    /// 書いている途中のキー。受け取らなかったら `false`（入力欄に任せる）
    pub(super) fn editing_key(&mut self, input: KeyInput) -> bool {
        let draft = self.view.draft.text;
        let vim = self.vim();
        match (input.key, input.modifier) {
            (Key::Enter, Modifier::None) => self.commit(draft, Next::Down),
            (Key::Tab, Modifier::None) => self.commit(draft, Next::Right),
            (Key::Tab, Modifier::Shift) => self.commit(draft, Next::Left),
            (Key::Escape, _) | (Key::Char('['), Modifier::Control) if vim => {
                self.commit(draft, Next::Stay);
            }
            // 表計算ソフトと同じく、Esc は書いたものを捨てる
            (Key::Escape, _) => {
                self.table.mode = Mode::Normal;
                self.out.push(TableEffect::CloseCellEditor);
            }
            (Key::Char(ch), Modifier::None) if vim => return self.escape_sequence(ch, input.at),
            // そのほかは入力欄に任せる（Shift と Enter は改行を入れる）
            _ => {
                if let Mode::Editing { pending_escape } = &mut self.table.mode {
                    *pending_escape = None;
                }
                return false;
            }
        }
        true
    }

    /// `jk` などで抜ける。2 文字目なら、入力欄に入った 1 文字目を取り除いて確定する
    fn escape_sequence(&mut self, ch: char, at: Millis) -> bool {
        let Mode::Editing { pending_escape } = self.table.mode else {
            return false;
        };
        let settings = &self.table.settings;
        let starts = settings.starts_escape(ch);
        let value = settings
            .completes_escape(pending_escape, ch, at)
            .and_then(|first| without_typed(self.view.draft, first));
        if let Some(value) = value {
            self.commit(&value, Next::Stay);
            return true;
        }
        self.table.mode = Mode::Editing {
            pending_escape: starts.then_some((ch, at)),
        };
        false
    }

    /// 入力欄を閉じて、書いた値をセルに入れる。Vim のキーでは、Enter・Tab で動いた先も続けて書く
    /// （Insert モードが Esc まで続くのと同じ）
    fn commit(&mut self, value: &str, next: Next) {
        let pos = self.table.cursor;
        let moved = match next {
            Next::Stay => None,
            Next::Down => Some(self.destination(Motion::Down, None)),
            Next::Right => Some(self.destination(Motion::NextCell, None)),
            Next::Left => Some(self.destination(Motion::PreviousCell, None)),
        }
        .filter(|target| *target != pos);
        self.table.mode = Mode::Normal;
        self.out.push(TableEffect::CloseCellEditor);
        // 書いている間に読み取り専用にされたら、書いたものは入れない
        if !self.editable() {
            return;
        }
        let after = match moved {
            Some(target) if self.vim() => After::Edit(target),
            Some(target) => After::Cursor(target),
            None => After::Cursor(pos),
        };
        let replacement = edit::set_cell(self.sheet(), self.view.text, pos, value);
        self.replace(replacement, after);
    }

    /// 書いている途中なら、書いた値をセルに入れて閉じる
    pub(super) fn finish_editing(&mut self) {
        if self.editing() {
            self.commit(self.view.draft.text, Next::Stay);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn escape_completes_only_in_order_and_in_time() {
        let settings = Settings::default();
        let jk = |pending, ch, at| settings.completes_escape(pending, ch, Millis(at));
        assert_eq!(jk(Some(('j', Millis(100))), 'k', 300), Some('j'));
        assert_eq!(
            jk(Some(('j', Millis(100))), 'k', 301),
            None,
            "待ち時間を過ぎた"
        );
        assert_eq!(jk(Some(('j', Millis(100))), 'j', 150), None);
        assert_eq!(jk(None, 'k', 150), None);
        assert!(settings.starts_escape('j'));
        assert!(!settings.starts_escape('x'));
    }

    #[test]
    fn typed_first_is_removed_only_right_before_the_caret() {
        let draft = |text, caret| Draft { text, caret };
        assert_eq!(without_typed(draft("abjc", 3), 'j').as_deref(), Some("abc"));
        assert_eq!(without_typed(draft("abjc", 2), 'j'), None);
        assert_eq!(without_typed(draft("あj", 1), 'j'), None, "文字の途中");
    }

    proptest! {
        #[test]
        fn removing_the_typed_first_restores_the_draft(
            head in ".{0,8}",
            tail in ".{0,8}",
            first in any::<char>(),
        ) {
            let text = format!("{head}{first}{tail}");
            let caret = head.len() + first.len_utf8();
            let restored = without_typed(Draft { text: &text, caret }, first);
            prop_assert_eq!(restored, Some(format!("{head}{tail}")));
        }
    }
}
