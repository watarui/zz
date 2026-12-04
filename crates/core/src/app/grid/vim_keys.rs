//! Vim のキー。回数・オペレータ（`d` `y` `c`）・`g` の前置きを [`Pending`] に貯めて、
//! 動き（`motion.rs`）や操作（`operator.rs` `paste.rs` `actions.rs`）に直す。

use std::iter;

use super::motion::{Motion, first_row, last_row};
use super::operator::Operator;
use super::{Caret, Command, FindRequest, Grid, Key, KeyInput, Mode, Modifier, Place, Shape, Step};
use crate::sheet::CellPos;

/// 回数の上限（`99999` まで）
const MAX_COUNT: usize = 99_999;

/// 次のキーの意味を変える前置き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Prefix {
    /// `g`
    G,
}

/// 入力途中のキー（`2d3` `dg` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Pending {
    count: Option<usize>,
    /// オペレータと、その前に入力した回数
    operator: Option<(Operator, Option<usize>)>,
    prefix: Option<Prefix>,
}

impl Grid {
    /// ステータスバーに出す入力途中のキー（例: `2d`）
    #[must_use]
    pub fn pending_keys(&self) -> String {
        let mut keys = String::new();
        if let Some((operator, count)) = self.pending.operator {
            keys.extend(count.map(|count| count.to_string()));
            keys.push(operator.key());
        }
        keys.extend(self.pending.count.map(|count| count.to_string()));
        if self.pending.prefix == Some(Prefix::G) {
            keys.push('g');
        }
        keys
    }
}

/// 回数どうしを掛ける（`2d3d` は 6 行）
fn total(before: Option<usize>, count: Option<usize>) -> Option<usize> {
    match (before, count) {
        (None, None) => None,
        (before, count) => Some(
            before
                .unwrap_or(1)
                .saturating_mul(count.unwrap_or(1))
                .min(MAX_COUNT),
        ),
    }
}

/// 回数を打ちかけのところに 1 桁足す
fn push_digit(count: Option<usize>, digit: u32) -> usize {
    let digit = usize::try_from(digit).unwrap_or(0);
    count
        .unwrap_or(0)
        .saturating_mul(10)
        .saturating_add(digit)
        .min(MAX_COUNT)
}

/// 文字 1 つで動くキー
const fn motion(ch: char) -> Option<Motion> {
    match ch {
        'h' => Some(Motion::Left),
        'j' => Some(Motion::Down),
        'k' => Some(Motion::Up),
        'l' => Some(Motion::Right),
        'w' => Some(Motion::NextCell),
        'b' => Some(Motion::PreviousCell),
        '0' | '^' => Some(Motion::RowStart),
        '$' => Some(Motion::RowEnd),
        'G' => Some(Motion::LastRow),
        _ => None,
    }
}

impl Step<'_, '_> {
    pub(super) fn vim_key(&mut self, input: KeyInput) -> bool {
        match (input.key, input.modifier) {
            (Key::Escape, _) | (Key::Char('['), Modifier::Control) => {
                self.escape();
                true
            }
            (Key::Char(ch), Modifier::Control) => self.control(ch),
            (Key::Char(ch), _) => {
                self.vim_char(ch);
                true
            }
            (key, modifier) => {
                // 文字でないキーは、打ちかけのオペレータを取り消してから扱う
                let count = self.take_count();
                self.grid.pending = Pending::default();
                self.special_key(key, modifier, count)
            }
        }
    }

    fn take_count(&mut self) -> Option<usize> {
        self.grid.pending.count.take()
    }

    /// Ctrl と文字。使わないものはアプリのショートカットに任せる
    fn control(&mut self, ch: char) -> bool {
        let motion = match ch {
            'd' => Some(Motion::HalfPageDown),
            'u' => Some(Motion::HalfPageUp),
            'f' => Some(Motion::PageDown),
            'b' => Some(Motion::PageUp),
            _ => None,
        };
        let count = self.take_count();
        self.grid.pending = Pending::default();
        match (motion, ch) {
            (Some(motion), _) => self.move_by(motion, count),
            (None, 'r') => self
                .out
                .extend(iter::repeat_n(Command::Redo, count.unwrap_or(1))),
            (None, 'v') => self.toggle_visual(Shape::Cells),
            (None, _) => return false,
        }
        true
    }

    fn vim_char(&mut self, ch: char) {
        if let Some(digit) = ch.to_digit(10)
            && (digit != 0 || self.grid.pending.count.is_some())
        {
            self.grid.pending.count = Some(push_digit(self.grid.pending.count, digit));
            return;
        }
        let pending = self.grid.pending;
        if pending.prefix == Some(Prefix::G) {
            self.g_key(ch, pending);
            return;
        }
        if ch == 'g' {
            self.grid.pending.prefix = Some(Prefix::G);
            return;
        }
        if let Some((operator, before)) = pending.operator {
            self.operator_key(operator, before, ch);
            return;
        }
        let count = self.take_count();
        if let Some(motion) = motion(ch) {
            self.move_by(motion, count);
            return;
        }
        match self.grid.mode {
            Mode::Normal => self.normal_char(ch, count),
            Mode::Visual { anchor, shape } => self.visual_char(ch, anchor, shape),
            Mode::Editing { .. } => {}
        }
    }

    /// `g` のあとのキー。`gg` だけを使う
    fn g_key(&mut self, ch: char, pending: Pending) {
        let count = total(
            pending.operator.and_then(|(_, before)| before),
            pending.count,
        );
        self.grid.pending = Pending::default();
        if ch != 'g' {
            return;
        }
        match pending.operator {
            Some((operator, _)) => {
                let span = self.rows(first_row(self.view, count), self.grid.cursor.row);
                self.operate(operator, span);
            }
            None => self.move_by(Motion::FirstRow, count),
        }
    }

    /// オペレータ（`d` `y` `c`）のあとのキー
    fn operator_key(&mut self, operator: Operator, before: Option<usize>, ch: char) {
        let count = total(before, self.grid.pending.count);
        self.grid.pending = Pending::default();
        let row = self.grid.cursor.row;
        let times = count.unwrap_or(1);
        let span = match ch {
            // `cc` はセルを書き直す（行は消さない）
            'c' if operator == Operator::Change => self.cells(1),
            _ if ch == operator.key() => self.lines(times),
            'l' | 'w' | 'e' => self.cells(times),
            '$' => self.cells(self.sheet().last().column + 1),
            'j' => self.rows(row, self.shown().below(row, times)),
            'k' => self.rows(self.shown().above(row, times), row),
            'G' => self.rows(row, last_row(self.view, count)),
            _ => return,
        };
        self.operate(operator, span);
    }

    fn normal_char(&mut self, ch: char, count: Option<usize>) {
        match ch {
            'i' | 'I' => self.start_editing(None, Caret::Start),
            'a' | 'A' => self.start_editing(None, Caret::End),
            's' | 'S' | 'C' => self.operate(Operator::Change, self.cells(1)),
            'x' => self.operate(Operator::Delete, self.cells(count.unwrap_or(1))),
            'D' => self.operate(Operator::Delete, self.cells(self.sheet().last().column + 1)),
            'Y' => self.operate(Operator::Yank, self.lines(count.unwrap_or(1))),
            'p' => self.paste(Place::After, count),
            'P' => self.paste(Place::Before, count),
            'o' => self.open_row(Place::After, count),
            'O' => self.open_row(Place::Before, count),
            'u' => self
                .out
                .extend(iter::repeat_n(Command::Undo, count.unwrap_or(1))),
            'v' => self.toggle_visual(Shape::Cells),
            'V' => self.toggle_visual(Shape::Rows),
            _ => {
                if let Some(operator) = Operator::from_key(ch) {
                    self.grid.pending.operator = Some((operator, count));
                } else {
                    self.shared_char(ch);
                }
            }
        }
    }

    fn visual_char(&mut self, ch: char, anchor: CellPos, shape: Shape) {
        let span = self.target();
        match ch {
            // 起点とカーソルを入れ替える
            'o' | 'O' => {
                self.grid.mode = Mode::Visual {
                    anchor: self.grid.cursor,
                    shape,
                };
                self.grid.cursor = anchor;
            }
            'v' => self.toggle_visual(Shape::Cells),
            'V' => self.toggle_visual(Shape::Rows),
            'y' => self.operate(Operator::Yank, span),
            'd' | 'x' | 'X' | 'D' => self.operate(Operator::Delete, span),
            'c' | 's' | 'C' | 'S' => self.operate(Operator::Change, span),
            'p' | 'P' => self.paste_over(span),
            _ => self.shared_char(ch),
        }
    }

    /// Normal でも Visual でも同じ意味のキー（検索とコマンドライン）
    fn shared_char(&mut self, ch: char) {
        let command = match ch {
            '/' | '?' => Command::Find(FindRequest::Open),
            'n' => Command::Find(FindRequest::Next),
            'N' => Command::Find(FindRequest::Previous),
            ':' => Command::OpenCommandLine,
            _ => return,
        };
        self.collapse();
        self.out.push(command);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn total_is_none_only_without_any_count() {
        assert_eq!(total(None, None), None);
        assert_eq!(total(Some(2), None), Some(2));
        assert_eq!(total(None, Some(3)), Some(3));
        assert_eq!(total(Some(2), Some(3)), Some(6));
    }

    #[test]
    fn digits_build_a_count_up_to_the_limit() {
        let count = "123".chars().fold(None, |count, ch| {
            Some(push_digit(count, ch.to_digit(10).unwrap_or(0)))
        });
        assert_eq!(count, Some(123));
        assert_eq!(push_digit(Some(MAX_COUNT), 9), MAX_COUNT);
    }

    proptest! {
        #[test]
        fn total_is_commutative_and_bounded(
            before in proptest::option::of(1..=MAX_COUNT),
            count in proptest::option::of(1..=MAX_COUNT),
        ) {
            prop_assert_eq!(total(before, count), total(count, before));
            prop_assert!(total(before, count).is_none_or(|total| (1..=MAX_COUNT).contains(&total)));
        }
    }
}
