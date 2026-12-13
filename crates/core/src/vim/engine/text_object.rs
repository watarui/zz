//! テキストオブジェクト（`iw` `aw` `i"` `a(` `i{` `it` `ip` `is` `il` …）
//!
//! 範囲の計算は [`crate::vim::text::VimText`] の `*_object` にあり、ここはオペレータか Visual モードの選択に渡す。
//! 段落（`ip` `ap`）とテキストの全部の行（`al`）は行単位で渡す。括弧の内側（`i{` など）は、閉じ括弧の前が
//! 字下げだけなら閉じ括弧の行の頭までを排他的に渡す（中身が行全体なら、排他的なモーションの規則で行単位になる）。
//! 回数を付けると（`3daw` `d2i(` `2ip`）、単語・文・段落はその数だけ続けて選び、括弧・タグはその数だけ外側の組を
//! 選び、`i"` は引用符も含める（Neovim と同じ）。Visual モードで重ねると、文・単語・括弧・段落・タグは今の選択を
//! 広げる（Neovim と同じ。[`VimText::grow_word`](crate::vim::text::VimText::grow_word) など）。引用符は、`i"` で
//! 引用符も含め、`a"` で次の文字列まで広げる。
//! 括弧・タグ・文は、選ぶ前の位置を `''` とジャンプリストに覚える（Neovim と同じ。[`Step::settle_jumps`]）。

use std::ops::Range;

use crate::text::TextSource;
use crate::vim::state::{Operator, Scope, Visual, VisualKind};
use crate::vim::text::{InnerBlock, ParagraphGrowth, SentenceObject};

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
        if ch == 's' {
            self.sentence_object(scope);
            return;
        }
        let count = self.take_count();
        if ch == 'p' {
            self.paragraph_object(scope, count);
            return;
        }
        // 行は回数を使わない（Neovim と同じ）
        if ch == 'l' {
            self.line_object(scope);
            return;
        }
        // 括弧・タグは、選ぶ前の位置を飛ぶ前の位置として覚える（見つからなくても。Neovim の `current_block`
        // `current_tagblock` の `setpcmark`）。選択が 1 文字より広い Visual で広げるときは覚えない
        let widens = self
            .vim
            .mode
            .visual()
            .is_some_and(|visual| visual.anchor != visual.head);
        if !widens
            && matches!(
                ch,
                '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' | '<' | '>' | 't'
            )
        {
            let cursor = self.cursor();
            let since = self.out.len();
            self.object(scope, ch, count);
            self.settle_jumps(&[cursor], since);
        } else {
            self.object(scope, ch, count);
        }
    }

    /// 文・段落のほかのテキストオブジェクト（[`Self::text_object`]）
    fn object(&mut self, scope: Scope, ch: char, count: usize) {
        let brackets = match ch {
            '(' | ')' | 'b' => Some(('(', ')')),
            '[' | ']' => Some(('[', ']')),
            '{' | '}' | 'B' => Some(('{', '}')),
            '<' | '>' => Some(('<', '>')),
            _ => None,
        };
        let cursor = self.cursor();
        let visual = self.vim.mode.visual();
        // 選択が 1 文字より広い Visual（単語・括弧・タグは、今の選択から広げる）
        let wide = visual.filter(|visual| visual.anchor != visual.head);
        if let Some(visual) = wide {
            match ch {
                'w' | 'W' => return self.grow_word(visual, scope, ch == 'W', count),
                't' => return self.grow_tag(visual, scope, count),
                '"' | '\'' | '`' => return self.grow_quote(visual, scope, ch, count),
                _ => {}
            }
        }
        if matches!(ch, 'w' | 'W') && count > 1 {
            self.counted_word(scope, ch == 'W', count);
            return;
        }
        let text = &self.text;
        let range = if let Some((open, close)) = brackets {
            let pair = match wide {
                Some(visual) => text.visual_bracket_pair(visual.lower(), open, close, count),
                None => text.counted_bracket_pair(cursor, open, close, count),
            };
            let Some((open_at, close_at)) = pair else {
                self.clear_pending();
                return;
            };
            if scope == Scope::Inner {
                let block = text.inner_block(open_at, close_at);
                self.inner_block_object(block, open, close);
                return;
            }
            Some(open_at..text.next(close_at))
        } else {
            match ch {
                'w' | 'W' => text.word_object(cursor, scope, ch == 'W'),
                // 回数を付けた `i"` は引用符も含める（空白は含めない。Neovim と同じ）
                '"' | '\'' | '`' => text.quote_object(cursor, ch, scope).map(|range| {
                    if count > 1 && scope == Scope::Inner {
                        text.previous(range.start)..text.next(range.end)
                    } else {
                        range
                    }
                }),
                't' => text.tag_object(cursor, scope, count),
                _ => None,
            }
        };
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let Some(range) = range else {
            return;
        };
        if let Some(visual) = visual {
            self.select_object(visual, (scope, ch, count), range);
            return;
        }
        if let Some(operator) = operator {
            // 空の引用符・タグの `di"` `dit` も、Neovim は段を作り、やり直せる段を捨てる（空の行の `diw` は作らない）
            if operator == Operator::Delete && range.is_empty() && ch != 'w' && ch != 'W' {
                self.drop_redo();
            }
            // 引用符は、行の終わりで終わるのでなければ、範囲の後ろの文字の手前までの排他的な範囲（オペレータの
            // あとの `v` で、その文字まで含める。回数のない `di"` なら閉じる引用符まで。Neovim と同じ）
            let line_end = self.text.line_range(self.text.line(range.start)).end;
            if matches!(ch, '"' | '\'' | '`') && range.end < line_end {
                self.apply_operator(
                    operator,
                    range.start,
                    range.end,
                    MotionKind::Exclusive,
                    false,
                );
            } else {
                self.apply_to_object(operator, range.start, range.end);
            }
        }
    }

    /// Visual モードで、テキストオブジェクト（`scope` `ch`、回数 `count`）の範囲 `range` を選ぶ
    fn select_object(
        &mut self,
        visual: Visual,
        (scope, ch, count): (Scope, char, usize),
        mut range: Range<usize>,
    ) {
        let cursor = self.cursor();
        if ch == 't' && scope == Scope::Inner {
            // 中身がカーソルの 1 文字だけなら（カーソルが閉じタグの頭で、中身がないときも）タグごと、
            // 中身がなければ閉じタグの頭の 1 文字を選ぶ（Neovim の `current_tagblock`）
            let only_cursor = range.is_empty() || range.end == self.text.next(cursor);
            if range.start == cursor && only_cursor {
                range = self
                    .text
                    .tag_object(cursor, Scope::Around, count)
                    .unwrap_or(range);
            } else if range.is_empty() {
                range = range.start..self.text.next(range.start);
            }
        }
        // 空の行の `iw` は、その行（の改行）を選ぶ（行単位の選択も文字単位になる。Neovim と同じ）
        let empty_line_word = range.is_empty() && matches!(ch, 'w' | 'W');
        if range.is_empty() && !empty_line_word {
            return;
        }
        let head = if empty_line_word {
            range.start
        } else {
            self.text.previous(range.end)
        };
        // 単語と引用符は矩形選択のまま（Neovim と同じ）
        let block = visual.kind == VisualKind::Block && matches!(ch, 'w' | 'W' | '"' | '\'' | '`');
        self.set_visual(Visual {
            kind: if block {
                VisualKind::Block
            } else {
                VisualKind::Char
            },
            anchor: range.start,
            head,
        });
    }

    /// テキストオブジェクトの範囲 `start..end`（排他的）にオペレータを当てる。オペレータのあとの `v` `Ctrl-V` で
    /// 範囲の形を決めていたら、Neovim と同じく最後の文字までの包含として渡す（`v` はそこから排他的に入れ替える。
    /// 次の行の頭で終わる範囲は、Neovim も排他的に持つのでそのまま）
    fn apply_to_object(&mut self, operator: Operator, start: usize, end: usize) {
        let line_start = self.text.line_range(self.text.line(end)).start;
        if matches!(self.force, Some(VisualKind::Char | VisualKind::Block))
            && end > start
            && end != line_start
        {
            let last = self.text.previous(end);
            self.apply_operator(operator, start, last, MotionKind::Inclusive, false);
        } else {
            self.apply_operator(operator, start, end, MotionKind::Exclusive, false);
        }
    }

    /// 括弧の内側（`i(` `i{`）。閉じ括弧の前が字下げだけなら、オペレータには閉じ括弧の行の頭までを排他的に渡す
    /// （`{` が行末にあれば行単位になり、`di{` は間の行ごと消し、`ci{` は字下げを残して入力に入る。`{` の後ろに
    /// 文字があれば、閉じ括弧の行の前の改行を残す）。Visual モードではその改行まで選ぶ。中身が今の選択より
    /// 広くなければ外側の組の中身を選び、外側の組がなければ何もしない。中身がなく、選ぶ改行もなければ何もしない
    /// （どれも Neovim と同じ）
    fn inner_block_object(&mut self, block: InnerBlock, open: char, close: char) {
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        if let Some(visual) = self.vim.mode.visual() {
            if block.is_empty() && !block.to_line_break {
                return;
            }
            let Some(block) =
                self.text
                    .widen_inner_block(block, visual.lower(), visual.upper(), open, close)
            else {
                return;
            };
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
            // 空の括弧の `di(` も、Neovim は段を作り、やり直せる段を捨てる（`oap->empty`。`ci(` は `c` が捨てる）
            if operator == Operator::Delete && end == block.start {
                self.drop_redo();
            }
            self.apply_to_object(operator, block.start, end);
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

    /// `iw` `aw` `iW` `aW` に 2 以上の回数を付ける（[`VimText::counted_word`](crate::vim::text::VimText::counted_word)）:
    /// オペレータのあとなら選んだ範囲に当て、Visual（選択が 1 文字）なら選び直す。回数の分だけ選べなければ、
    /// 止まった所へカーソルを動かして失敗する（Visual では途中まで選ぶ。どれも Neovim と同じ）
    fn counted_word(&mut self, scope: Scope, big: bool, count: usize) {
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let word = self.text.counted_word(self.cursor(), scope, big, count);
        self.vim.failed |= !word.complete;
        if let Some(visual) = self.vim.mode.visual() {
            // 行単位の Visual は、選び切れたときだけ文字単位に変わる（Neovim も失敗では `V` のまま）
            let kind = if visual.kind == VisualKind::Line && word.complete {
                VisualKind::Char
            } else {
                visual.kind
            };
            self.set_visual(Visual {
                kind,
                anchor: word.start,
                head: word.end,
            });
            return;
        }
        if !word.complete {
            self.vim.memory.desired_column = None;
            let target = self.text.clamp_normal(word.end);
            self.move_cursor(target);
            return;
        }
        if let Some(operator) = operator {
            let kind = if word.inclusive {
                MotionKind::Inclusive
            } else {
                MotionKind::Exclusive
            };
            self.apply_operator(operator, word.start, word.end, kind, false);
        }
    }

    /// `ip` `ap`: 段落の行にオペレータを行単位で当てる。Visual モードなら、その行を行単位で選ぶ。選択が複数の行に
    /// わたるか、行単位の選択の行から段落が始まるなら、動く側の端を段落 1 つ分広げる。回数を付けたら、段落と
    /// 空白の行のかたまりをその数だけ選ぶ・広げる（どれも Neovim と同じ）
    fn paragraph_object(&mut self, scope: Scope, count: usize) {
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        if let Some(visual) = self.vim.mode.visual() {
            let linewise = visual.kind == VisualKind::Line;
            let text = &self.text;
            let growth = text.grow_paragraph(visual.anchor, visual.head, linewise, scope, count);
            let visual = match growth {
                ParagraphGrowth::Extend { line, complete } => {
                    // 端に着いて回数が残ったら、動いたまま失敗する（Neovim と同じ）
                    self.vim.failed |= !complete;
                    Visual {
                        head: text.line_range(line).start,
                        ..visual
                    }
                }
                ParagraphGrowth::Select { first, last } => Visual {
                    kind: VisualKind::Line,
                    anchor: if text.line(visual.anchor) == first {
                        visual.anchor
                    } else {
                        text.line_range(first).start
                    },
                    head: text.line_range(last).start,
                },
                ParagraphGrowth::Fail => return,
            };
            self.set_visual(visual);
            return;
        }
        let lines = if count > 1 {
            let line = self.text.line(self.cursor());
            self.text.paragraph_lines(line, scope, count)
        } else {
            self.text.paragraph_object(self.cursor(), scope)
        };
        let Some((first, last)) = lines else {
            return;
        };
        let start = self.text.line_range(first).start;
        let end = self.text.line_range(last).start;
        if let Some(operator) = operator {
            self.apply_operator(operator, start, end, MotionKind::Linewise, false);
        }
    }

    /// `il` `al`。`il` はカーソルの行の前後の空白を除いた中身（空の行・空白だけの行では何もしない）で、オペレータには
    /// 文字単位で渡し、Visual では文字単位で選び直す。`al` はテキストの全部の行で、オペレータには行単位で渡し
    /// （`yal` はカーソルを動かさない）、Visual では行単位で選び直す（どれも Neovim の `current_line` と同じ）
    fn line_object(&mut self, scope: Scope) {
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let visual = self.vim.mode.visual().is_some();
        if scope == Scope::Inner {
            let Some(range) = self.text.inner_line_object(self.cursor()) else {
                return;
            };
            if visual {
                self.set_visual(Visual {
                    kind: VisualKind::Char,
                    anchor: range.start,
                    head: self.text.previous(range.end),
                });
            } else if let Some(operator) = operator {
                self.apply_to_object(operator, range.start, range.end);
            }
            return;
        }
        let last = self.text.line_range(self.text.last_line()).start;
        if visual {
            self.set_visual(Visual {
                kind: VisualKind::Line,
                anchor: 0,
                head: last,
            });
            return;
        }
        let Some(operator) = operator else {
            return;
        };
        let cursor = self.cursor();
        self.apply_operator(operator, 0, last, MotionKind::Linewise, false);
        if operator == Operator::Yank {
            self.remove_cursor_moves();
            self.move_cursor(cursor);
        }
    }

    /// `iw` `aw` `iW` `aW` を、選択が 1 文字より広い Visual で重ねる: 動く側の端を、単語か空白のかたまり 1 つ分
    /// （回数を付けたらその数だけ）広げる。行単位の選択は文字単位になる。広げられなければ、途中まで動いた端に
    /// 残り、種類はそのまま（Neovim と同じ）
    fn grow_word(&mut self, visual: Visual, scope: Scope, big: bool, count: usize) {
        self.clear_pending();
        let (head, grown) = self
            .text
            .grow_word(visual.anchor, visual.head, scope, big, count);
        let kind = if grown && visual.kind == VisualKind::Line {
            VisualKind::Char
        } else {
            visual.kind
        };
        self.set_visual(Visual {
            kind,
            head,
            ..visual
        });
    }

    /// `i"` `a"` などを、選択が 1 文字より広い Visual で重ねる（[`VimText::grow_quote`](crate::vim::text::VimText::grow_quote)）:
    /// `i"` は引用符も含め、`a"` は次の文字列まで広げる。行単位の選択は文字単位になる。選べなければ何もしない
    /// （Neovim と同じ）
    fn grow_quote(&mut self, visual: Visual, scope: Scope, quote: char, count: usize) {
        self.clear_pending();
        let grown = self
            .text
            .grow_quote(visual.anchor, visual.head, quote, scope, count);
        let Some((anchor, head)) = grown else {
            return;
        };
        let kind = if visual.kind == VisualKind::Line {
            VisualKind::Char
        } else {
            visual.kind
        };
        self.set_visual(Visual { kind, anchor, head });
    }

    /// `it` `at` を、選択が 1 文字より広い Visual で重ねる: 選択を囲むタグの組（回数を付けたら、その数だけ外側）の
    /// 中身（`it` で中身が今の選択と同じならタグごと）を文字単位で選ぶ。囲む組がなければ何もしない
    /// （Neovim と同じ）
    fn grow_tag(&mut self, visual: Visual, scope: Scope, count: usize) {
        self.clear_pending();
        let grown = self
            .text
            .grow_tag(visual.lower(), visual.upper(), scope, count);
        let Some((anchor, head)) = grown else {
            return;
        };
        self.set_visual(Visual {
            kind: VisualKind::Char,
            anchor,
            head,
        });
    }
}
