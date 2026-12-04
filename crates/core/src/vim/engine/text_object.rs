//! テキストオブジェクト（`iw` `aw` `i"` `a(` `i{` `it` …）
//!
//! 範囲の計算は [`crate::vim::text::VimText`] の `*_object` にあり、ここはオペレータか Visual モードの選択に渡す。

use crate::text::TextSource;
use crate::vim::state::{Scope, Visual, VisualKind};

use super::Step;
use super::motion::MotionKind;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `diw` `ci"` `ya(` `vi{` など。`i` `a` のあとのキー
    pub(super) fn text_object(&mut self, scope: Scope, ch: char) {
        let around = scope == Scope::Around;
        let cursor = self.cursor();
        let text = &self.text;
        let range = match ch {
            'w' | 'W' => text.word_object(cursor, around, ch == 'W'),
            '"' | '\'' | '`' => text.quote_object(cursor, ch, around),
            '(' | ')' | 'b' => text.bracket_object(cursor, '(', ')', around),
            '[' | ']' => text.bracket_object(cursor, '[', ']', around),
            '{' | '}' | 'B' => text.bracket_object(cursor, '{', '}', around),
            '<' | '>' => text.bracket_object(cursor, '<', '>', around),
            't' => text.tag_object(cursor, around),
            _ => None,
        };
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let Some(range) = range else {
            return;
        };
        if self.vim.mode.visual().is_some() {
            if !range.is_empty() {
                let head = self.text.previous(range.end);
                self.set_visual(Visual {
                    kind: VisualKind::Char,
                    anchor: range.start,
                    head,
                });
            }
            return;
        }
        if let Some(operator) = operator {
            self.apply_operator(
                operator,
                range.start,
                range.end,
                MotionKind::Exclusive,
                false,
            );
        }
    }
}
