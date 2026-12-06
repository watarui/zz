//! テキストオブジェクト（`iw` `aw` `i"` `a(` `i{` `it` `ip` `is` …）
//!
//! 範囲の計算は [`crate::vim::text::VimText`] の `*_object` にあり、ここはオペレータか Visual モードの選択に渡す。
//! 段落（`ip` `ap`）は行単位で渡す。括弧の内側（`i{` など）は、閉じ括弧の前が字下げだけなら閉じ括弧の行の頭までを
//! 排他的に渡す（中身が行全体なら、排他的なモーションの規則で行単位になる）。
//! 文（`is` `as`）だけは回数を使い、Visual モードでは今の選択を広げる（Neovim と同じ）。

use crate::text::TextSource;
use crate::vim::state::{Scope, Visual, VisualKind};
use crate::vim::text::{InnerBlock, SentenceObject};

use super::Step;
use super::motion::MotionKind;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `diw` `ci"` `ya(` `vi{` など。`i` `a` のあとのキー
    pub(super) fn text_object(&mut self, scope: Scope, ch: char) {
        // Visual モードでは、選べても選べなくても、上下に動くときに保つ列を忘れる（`$vis` のあとの `j` は
        // 行末へ行かない。Neovim の `nv_object` の `w_set_curswant`）。オペレータのあとは、行単位の `d` `>` の
        // 着地に使うので `apply_operator` が忘れる
        if self.vim.mode.visual().is_some() {
            self.vim.memory.desired_column = None;
        }
        if ch == 'p' {
            self.paragraph_object(scope);
            return;
        }
        if ch == 's' {
            self.sentence_object(scope);
            return;
        }
        let brackets = match ch {
            '(' | ')' | 'b' => Some(('(', ')')),
            '[' | ']' => Some(('[', ']')),
            '{' | '}' | 'B' => Some(('{', '}')),
            '<' | '>' => Some(('<', '>')),
            _ => None,
        };
        let cursor = self.cursor();
        let text = &self.text;
        let range = if let Some((open, close)) = brackets {
            let Some((open, close)) = text.bracket_pair(cursor, open, close) else {
                self.clear_pending();
                return;
            };
            if scope == Scope::Inner {
                let block = text.inner_block(open, close);
                self.inner_block_object(block);
                return;
            }
            Some(open..text.next(close))
        } else {
            match ch {
                'w' | 'W' => text.word_object(cursor, scope, ch == 'W'),
                '"' | '\'' | '`' => text.quote_object(cursor, ch, scope),
                't' => text.tag_object(cursor, scope),
                _ => None,
            }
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

    /// 括弧の内側（`i(` `i{`）。閉じ括弧の前が字下げだけなら、オペレータには閉じ括弧の行の頭までを排他的に渡す
    /// （`{` が行末にあれば行単位になり、`di{` は間の行ごと消し、`ci{` は字下げを残して入力に入る。`{` の後ろに
    /// 文字があれば、閉じ括弧の行の前の改行を残す）。Visual モードではその改行まで選ぶ（Neovim と同じ）
    fn inner_block_object(&mut self, block: InnerBlock) {
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        if let Some(visual) = self.vim.mode.visual() {
            let (lower, upper) = (
                visual.anchor.min(visual.head),
                visual.anchor.max(visual.head),
            );
            // 選択が中身をもう覆っているとき、Neovim は外側の組へ広げる（なければ失敗する）。広げないので、何もしない。
            // 中身がなく、選ぶ改行もないときも何もしない
            let covered = block.start >= lower && block.last <= upper && block.start != block.last;
            if covered || (block.is_empty() && !block.to_line_break) {
                return;
            }
            let head = block.visual_head(&self.text);
            self.set_visual(Visual {
                kind: VisualKind::Char,
                anchor: block.start,
                head,
            });
            return;
        }
        if let Some(operator) = operator {
            let end = block.end(&self.text);
            self.apply_operator(operator, block.start, end, MotionKind::Exclusive, false);
        }
    }

    /// `is` `as`: 回数分の文にオペレータを当てる。Visual モードなら、選択が 1 文字だけなら文を文字単位で選び直し、
    /// そうでなければ動く側の端を文の単位で広げる（種類はそのまま）。中で文を探すたびに `''` を覚える
    /// （Neovim と同じ。[`Step::settle_jumps`]）
    fn sentence_object(&mut self, scope: Scope) {
        let count = self.take_count();
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let since = self.out.len();
        let visual = self.vim.mode.visual();
        let mut jumps = Vec::new();
        let object = self.text.sentence_object(
            self.cursor(),
            visual.map(|visual| visual.anchor),
            count,
            scope,
            &mut jumps,
        );
        match (object, visual, operator) {
            (
                SentenceObject::Visual {
                    anchor,
                    head,
                    charwise,
                },
                Some(visual),
                _,
            ) => self.set_visual(Visual {
                kind: if charwise {
                    VisualKind::Char
                } else {
                    visual.kind
                },
                anchor,
                head,
            }),
            (
                SentenceObject::Operator {
                    start,
                    end,
                    inclusive,
                },
                None,
                Some(operator),
            ) => {
                let kind = if inclusive {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                };
                self.apply_operator(operator, start, end, kind, false);
            }
            // Visual でもオペレータのあとでもなければ、ここへは来ない
            _ => {}
        }
        self.settle_jumps(&jumps, since);
    }

    /// `ip` `ap`: 段落の行にオペレータを行単位で当てる。Visual モードなら、その行を行単位で選ぶ（Vim と同じ）
    fn paragraph_object(&mut self, scope: Scope) {
        let lines = self.text.paragraph_object(self.cursor(), scope);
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
