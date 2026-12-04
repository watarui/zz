//! テキストオブジェクト（`iw` `aw` `i"` `a(` `i{` `it` `ip` …）
//!
//! 範囲の計算は [`crate::vim::text::VimText`] の `*_object` にあり、ここはオペレータか Visual モードの選択に渡す。
//! 段落（`ip` `ap`）と、中身が行全体の括弧の内側（`i{` など）は行単位で渡す。

use crate::text::TextSource;
use crate::vim::state::{Operator, Scope, Visual, VisualKind};

use super::Step;
use super::motion::MotionKind;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `diw` `ci"` `ya(` `vi{` など。`i` `a` のあとのキー
    pub(super) fn text_object(&mut self, scope: Scope, ch: char) {
        let around = scope == Scope::Around;
        if ch == 'p' {
            self.paragraph_object(around);
            return;
        }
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
        // `{` が行末にあり `}` の前が字下げだけなら、`i{` の中身は行全体で、行単位で当てる
        // （`di{` は間の行ごと消し、`ci{` は字下げを残して入力に入る。Vim と同じ）
        let is_bracket = matches!(
            ch,
            '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' | '<' | '>'
        );
        if !around && is_bracket && self.text.is_whole_lines(range.clone()) {
            self.whole_lines_object(range, operator);
            return;
        }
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

    /// 行全体の範囲（[`Self::text_object`]）を、オペレータには行単位で渡す。Visual モードなら改行まで選ぶ
    fn whole_lines_object(&mut self, range: std::ops::Range<usize>, operator: Option<Operator>) {
        if self.vim.mode.visual().is_some() {
            self.set_visual(Visual {
                kind: VisualKind::Char,
                anchor: range.start,
                head: range.end,
            });
            return;
        }
        if let Some(operator) = operator {
            self.apply_operator(
                operator,
                range.start,
                range.end,
                MotionKind::Linewise,
                false,
            );
        }
    }

    /// `ip` `ap`: 段落の行にオペレータを行単位で当てる。Visual モードなら、その行を行単位で選ぶ（Vim と同じ）
    fn paragraph_object(&mut self, around: bool) {
        let lines = self.text.paragraph_object(self.cursor(), around);
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let Some((first, last)) = lines else {
            return;
        };
        let start = self.text.line_range(first).start;
        let end = self.text.line_range(last).start;
        if self.vim.mode.visual().is_some() {
            self.set_visual(Visual {
                kind: VisualKind::Line,
                anchor: start,
                head: end,
            });
            return;
        }
        if let Some(operator) = operator {
            self.apply_operator(operator, start, end, MotionKind::Linewise, false);
        }
    }
}
