//! モーションの行き先: カーソルの位置と回数から、動く先とオペレータに渡すときの形を決める（純粋な関数）。
//!
//! 文字や単語の境界を探す細かい計算は [`super::text::VimText`] にある。印（`'a`）・`;` `,`・検索は、覚えている
//! ことを読むので、当てる側が行き先を決めてからここの形にする。

use std::ops::RangeInclusive;

use super::command::{
    CharFind, CharFindStop, Count, MarkJump, Motion, Operator, ScreenLine, WordKind,
};
use super::register::RegisterOne;
use super::text::{CharClass, CursorEnd, DisplayColumn, VimText};
use crate::config::TabWidth;
use crate::layout::screen::{ScreenRows, Viewport, Wrap};
use crate::pattern::Direction;
use crate::text::TextSource;

/// 画面の様子（`H` `M` `L`・`gj`・`Ctrl-D` などが読む）
#[derive(Debug, Clone, Copy)]
pub struct Screen<'a> {
    pub viewport: &'a Viewport,
    pub wrap: Wrap<'a>,
    /// 変更の始まりの行（0 始まり、昇順）。`]c` `[c` で飛ぶ先
    pub changes: &'a [usize],
}

impl Screen<'_> {
    /// 段の区切り（折り返さないなら `None`）
    const fn rows(&self) -> Option<&dyn ScreenRows> {
        match self.wrap {
            Wrap::On(rows) => Some(rows),
            Wrap::Off => None,
        }
    }
}

/// モーションの範囲の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaching {
    /// 行き先の文字を含まない（`w` `h` `l` など）
    Exclusive,
    /// 行き先の文字を含む（`e` `$` `f`）
    Inclusive,
    /// 行単位（`j` `k` `gg` `G`）
    Lines,
}

/// 動いたあと、上下に動くときに保つ列（Neovim の `curswant`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// 動く前の列のまま（`j` `k` `G` `H` は短い行を通っても元の列へ戻る）
    Kept,
    /// 動いた先の列（ほとんどのモーション）
    Cursor,
    /// この列（`$` は行末、`gj` は段の上の列）
    Set(DisplayColumn),
}

impl Wanted {
    /// 動いたあとに保つ列（`kept` は動く前に保っていた列）。`None` ならカーソルの列
    #[must_use]
    pub const fn kept(self, kept: DisplayColumn) -> Option<DisplayColumn> {
        match self {
            Self::Kept => Some(kept),
            Self::Cursor => None,
            Self::Set(column) => Some(column),
        }
    }
}

/// モーションで動いた先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    pub to: usize,
    pub kind: Reaching,
    pub column: Wanted,
}

/// モーションの結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    To(Reach),
    /// 失敗したが、動けるだけ動く（オペレータは当てない。マクロは止まる。回数分を動き切れない `gj`、
    /// テキストの頭に着いた `3b`、次の単語がない `w`）
    Partly {
        to: usize,
        column: Wanted,
    },
    /// 動けない（`f` の文字がない、`%` の括弧がないなど）
    Failed,
}

/// モーションで動かすもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mover {
    /// Normal モードのカーソル（行末では最後の文字まで）
    Normal,
    /// Visual モードの動く側の端（行末では改行の位置まで。`v$d` は改行まで消す）
    Visual,
    /// オペレータを当てる範囲の行き先
    Operator(Operator),
}

impl Mover {
    /// 行末でどこまで置けるか
    #[must_use]
    pub const fn end(self) -> CursorEnd {
        match self {
            Self::Visual => CursorEnd::Newline,
            Self::Normal | Self::Operator(_) => CursorEnd::LastChar,
        }
    }

    /// カーソル（Visual の動く側の端も）を動かすか（オペレータの行き先でない）
    #[must_use]
    pub const fn moves_cursor(self) -> bool {
        !matches!(self, Self::Operator(_))
    }
}

/// モーションを読むときの様子
pub struct Moving<'a, 'b, T: TextSource + ?Sized> {
    pub text: &'a VimText<'b, T>,
    pub screen: Screen<'a>,
    pub tab_width: TabWidth,
    /// 上下に動くときに保つ列（動く前のもの）
    pub column: DisplayColumn,
    pub mover: Mover,
}

impl Motion {
    /// 動く前の位置を `''` とジャンプリストに覚える移動（Vim の jump-motions）
    #[must_use]
    pub const fn is_jump(self) -> bool {
        matches!(
            self,
            Self::FirstLine
                | Self::LastLine
                | Self::ScreenLine(_)
                | Self::MatchingBracket
                | Self::Paragraph(_)
                | Self::Mark { .. }
                | Self::DiffChange(_)
                | Self::Unclosed { .. }
                | Self::SearchAgain(_)
                | Self::SearchWord { .. }
        )
    }

    /// 回数を行の番号（`G` `gg` `{N}%`）・何行目か（`H` `L`）・列（`|`）として読むか。回数がないときの意味が、
    /// 1 回と違うもの
    #[must_use]
    pub const fn reads_count_as_place(self) -> bool {
        matches!(
            self,
            Self::FirstLine
                | Self::LastLine
                | Self::ScreenLine(_)
                | Self::MatchingBracket
                | Self::LineMiddle
        )
    }

    /// このモーションで消したものを `"1` へ入れるか: 括弧・段落・`` ` `` の印・検索なら 1 行の中でも入れる（Neovim
    /// の `use_reg_one`）
    #[must_use]
    pub const fn register_one(self) -> RegisterOne {
        match self {
            Self::MatchingBracket
            | Self::Paragraph(_)
            | Self::Mark {
                jump: MarkJump::Exact,
                ..
            }
            | Self::SearchAgain(_)
            | Self::SearchWord { .. } => RegisterOne::Always,
            _ => RegisterOne::Lines,
        }
    }
}

impl<T: TextSource + ?Sized> Moving<'_, '_, T> {
    /// `motion` で `from` から動いた先。`count` は打った回数（`None` なら打っていない）。
    ///
    /// 印（`Mark`）・`;` `,`（`RepeatFind`）・検索（`SearchAgain`・`SearchWord`）は、当てる側が覚えていることから
    /// 行き先を決める（[`Self::mark`]・[`Self::find`]）。ここでは [`Moved::Failed`]
    #[expect(
        clippy::too_many_lines,
        reason = "モーションごとの行き先を 1 つの match に並べて見比べられるようにする"
    )]
    pub fn resolve(&self, motion: Motion, from: usize, count: Option<Count>) -> Moved {
        let text = self.text;
        let times = count.map_or(1, Count::get);
        let line = text.line(from);
        let line_range = text.line_range(line);
        let reach = |to: usize, kind: Reaching| {
            Moved::To(Reach {
                to,
                kind,
                column: Wanted::Cursor,
            })
        };
        let kept = |to: usize| {
            Moved::To(Reach {
                to,
                kind: Reaching::Lines,
                column: Wanted::Kept,
            })
        };
        let repeat =
            |start: usize, step: &dyn Fn(usize) -> usize| (0..times).fold(start, |at, _| step(at));
        match motion {
            // 1 文字ずつ動かし、行の端で止める（行をまたがない）。オペレータなしで 1 文字も動けなければ失敗する
            // （行頭の `>h` は行をずらす）
            Motion::Left => {
                let to = repeat(from, &|at| text.previous(at).max(line_range.start));
                if to == from && self.mover.moves_cursor() {
                    return Moved::Failed;
                }
                reach(to, Reaching::Exclusive)
            }
            Motion::Right => {
                // Normal では最後の文字まで。最後の文字の `dl`（`x`）は、その文字を消す
                let limit = match self.mover {
                    Mover::Normal => text.last_char_start(line).max(from),
                    Mover::Visual | Mover::Operator(_) => line_range.end,
                };
                let to = repeat(from, &|at| text.next(at).min(limit));
                if to == from && self.mover.moves_cursor() {
                    return Moved::Failed;
                }
                reach(to, Reaching::Exclusive)
            }
            // 最初の行の `k`・最後の行の `j` は失敗する。途中の行からなら、回数が多すぎても端の行で止まる
            Motion::Up | Motion::Down => {
                let target = match motion {
                    Motion::Up if line > 0 => line.saturating_sub(times),
                    Motion::Down if line < text.last_line() => (line + times).min(text.last_line()),
                    _ => return Moved::Failed,
                };
                kept(text.display_offset(target, self.column, self.tab_width))
            }
            // 折り返さないなら `j` `k` と同じ（Neovim の `nowrap` と同じ）。回数分を動き切れなければ、動けるだけ
            // 動いて失敗。オペレータは排他的な文字単位、`$` のあとは包含
            Motion::ScreenRow(direction) => {
                if matches!(self.screen.wrap, Wrap::Off) {
                    let vertical = match direction {
                        Direction::Forward => Motion::Down,
                        Direction::Backward => Motion::Up,
                    };
                    return self.resolve(vertical, from, count);
                }
                let Some(moved) = text.screen_move(
                    self.screen.rows(),
                    from,
                    self.column,
                    times,
                    direction,
                    self.mover.end(),
                    self.tab_width,
                ) else {
                    return Moved::Failed;
                };
                let column = Wanted::Set(moved.column);
                if !moved.complete {
                    return Moved::Partly {
                        to: moved.offset,
                        column,
                    };
                }
                let kind = if moved.column == DisplayColumn::End {
                    Reaching::Inclusive
                } else {
                    Reaching::Exclusive
                };
                Moved::To(Reach {
                    to: moved.offset,
                    kind,
                    column,
                })
            }
            Motion::WordForward(kind) => self.word_forward(kind, from, times),
            // テキストの頭からは戻れない（`>b` も何もしない）
            Motion::WordBackward(_) | Motion::WordEndBackward(_) if from == 0 => Moved::Failed,
            // 回数の途中で、1 行目の空の行（単語として止まる）に着いてからさらに戻ろうとすると失敗する。カーソルは
            // 頭まで動く。単語や空白をたどる途中で頭に着いたときは、そこで止まって成功（Neovim の `bck_word`）
            Motion::WordBackward(kind) => {
                let mut at = from;
                for _ in 0..times {
                    if at == 0 {
                        if text.char_at(0) == Some('\n') {
                            return Moved::Partly {
                                to: 0,
                                column: Wanted::Cursor,
                            };
                        }
                        break;
                    }
                    at = text.word_backward(at, kind);
                }
                reach(at, Reaching::Exclusive)
            }
            Motion::WordEnd(kind) => {
                let mut to = from;
                let mut stuck = false;
                for _ in 0..times {
                    let next = text.word_end(to, kind);
                    stuck |= next == to;
                    to = next;
                }
                // 先に単語がなければ、`word_end` は最後の文字（空白のことも）・空の最後の行か元の位置を返す。
                // 回数の途中でそうなっても、オペレータなしなら動くが失敗する（マクロが止まる。Vim と同じ）
                let ran_out = stuck
                    || to == text.content_end()
                    || text.word_class(to, kind) == CharClass::Blank;
                // Visual では、最後の行の行末（改行の位置）まで動く（Neovim の `end_word` はそこで止まり、Normal
                // でだけ最後の文字へ戻す）
                match (ran_out, self.mover) {
                    (true, Mover::Normal) => Moved::Partly {
                        to,
                        column: Wanted::Cursor,
                    },
                    (true, Mover::Visual) => Moved::Partly {
                        to: self.row_end(text.last_line()),
                        column: Wanted::Cursor,
                    },
                    _ => reach(to, Reaching::Inclusive),
                }
            }
            // 回数の途中で、頭の単語の終わり（`a b` の `a`）か 1 行目の空の行に着いてからさらに戻ろうとすると
            // 失敗する。カーソルは頭まで動く（Neovim の `bckend_word`）
            Motion::WordEndBackward(kind) => {
                let stops_at_start = match text.char_at(0) {
                    Some('\n') => true,
                    Some(ch) if !ch.is_whitespace() => {
                        let next = text.next(0);
                        next >= text.len()
                            || text.word_class(next, kind) != text.word_class(0, kind)
                    }
                    _ => false,
                };
                let mut at = from;
                for _ in 0..times {
                    if at == 0 {
                        if stops_at_start {
                            return Moved::Partly {
                                to: 0,
                                column: Wanted::Cursor,
                            };
                        }
                        break;
                    }
                    at = text.word_end_backward(at, kind);
                }
                reach(at, Reaching::Inclusive)
            }
            Motion::LineStart => reach(line_range.start, Reaching::Exclusive),
            Motion::FirstNonBlank => reach(text.first_non_blank(line), Reaching::Exclusive),
            // 端の行からは失敗する（`j` `k` と同じ）
            Motion::LineFirstNonBlank(direction) => {
                let target = match direction {
                    Direction::Forward if line < text.last_line() => {
                        (line + times).min(text.last_line())
                    }
                    Direction::Backward if line > 0 => line.saturating_sub(times),
                    _ => return Moved::Failed,
                };
                reach(text.first_non_blank(target), Reaching::Lines)
            }
            // 回数で下の行へ。最後の行で回数を付けると失敗する（`$` と同じ）
            Motion::CurrentLineFirstNonBlank | Motion::LastNonBlank | Motion::LineEnd => {
                if times > 1 && line == text.last_line() {
                    return Moved::Failed;
                }
                let target = (line + times - 1).min(text.last_line());
                match motion {
                    // `y_` は `yy` と同じくカーソルを動かさない（下の行へは保つ列で。Neovim の `nv_lineop`）
                    Motion::CurrentLineFirstNonBlank
                        if self.mover == Mover::Operator(Operator::Yank) =>
                    {
                        kept(text.display_offset(target, self.column, self.tab_width))
                    }
                    Motion::CurrentLineFirstNonBlank => {
                        reach(text.first_non_blank(target), Reaching::Lines)
                    }
                    // オペレータに渡すときは、保つ列を行末にする（`>g_` は行末に着き、`d<C-v>g_` はどの行も
                    // 行末まで。Neovim の `curswant` が `MAXCOL`）
                    Motion::LastNonBlank if !self.mover.moves_cursor() => Moved::To(Reach {
                        to: text.last_non_blank(target),
                        kind: Reaching::Inclusive,
                        column: Wanted::Set(DisplayColumn::End),
                    }),
                    Motion::LastNonBlank => reach(text.last_non_blank(target), Reaching::Inclusive),
                    _ => Moved::To(Reach {
                        to: self.row_end(target),
                        kind: Reaching::Inclusive,
                        column: Wanted::Set(DisplayColumn::End),
                    }),
                }
            }
            // 見た目の列（Neovim と同じ）
            Motion::Column => {
                let column = DisplayColumn::At(times - 1);
                let to = text.display_offset(line, column, self.tab_width);
                Moved::To(Reach {
                    to: self.clamped(to),
                    kind: Reaching::Exclusive,
                    column: Wanted::Set(column),
                })
            }
            // `G` `gg` `H` `M` `L` `{N}%` は列を保つ（Neovim の既定 `nostartofline`）
            Motion::FirstLine | Motion::LastLine => {
                let default = if motion == Motion::FirstLine {
                    0
                } else {
                    text.last_line()
                };
                let target =
                    count.map_or(default, |number| (number.get() - 1).min(text.last_line()));
                kept(text.display_offset(target, self.column, self.tab_width))
            }
            Motion::ScreenLine(screen) => {
                let Some(visible) = self.screen.viewport.visible_lines.as_ref() else {
                    return Moved::Failed;
                };
                let last_line = text.last_line();
                let mut target = screen_line(screen, times, &visible.lines(), last_line);
                // オペレータがなければ、エディタが上下に残す段の内側へ寄せる（寄せないと、エディタが残す段の分だけ
                // スクロールする）。`dH` `yL` は寄せない（Neovim と同じ）
                if self.mover.moves_cursor() {
                    target =
                        visible.keep_margin(target, last_line, self.screen.viewport.scroll_margin);
                }
                kept(text.display_offset(target, self.column, self.tab_width))
            }
            // 行は切り上げ（`100%` は必ず最後の行）。100 を超えると失敗する（Vim と同じ）
            Motion::MatchingBracket => match count {
                Some(percent) if percent.get() > 100 => Moved::Failed,
                Some(percent) => {
                    let lines = text.last_line() + 1;
                    let target = (lines * percent.get()).div_ceil(100).clamp(1, lines) - 1;
                    kept(text.display_offset(target, self.column, self.tab_width))
                }
                None => text
                    .matching_bracket(from)
                    .map_or(Moved::Failed, |to| reach(to, Reaching::Inclusive)),
            },
            Motion::Paragraph(direction) => self.paragraph(direction, line, times),
            Motion::DiffChange(direction) => {
                change_line(self.screen.changes, line, direction, times)
                    .map_or(Moved::Failed, |target| {
                        reach(text.line_range(target).start, Reaching::Exclusive)
                    })
            }
            // 折り返さないなら、行全体を 1 段とみなす（Neovim は画面に見えている列の端。zz は画面の幅と横の
            // スクロールを知らない）
            Motion::ScreenRowStart | Motion::ScreenRowFirstNonBlank => {
                let (start, _) = text.screen_row_bounds(self.screen.rows(), from, self.mover.end());
                let mut to = start;
                // 空白を飛ばす（次の段へ進むこともある。行の最後の文字で止まる）
                while motion == Motion::ScreenRowFirstNonBlank
                    && matches!(text.char_at(to), Some(' ' | '\t'))
                    && text.next(to) < line_range.end
                {
                    to = text.next(to);
                }
                reach(to, Reaching::Exclusive)
            }
            Motion::ScreenRowEnd => self.screen_row_end(from, times),
            // 行より右の列なら行末（Visual では改行の位置。Neovim の `coladvance`）
            Motion::LineMiddle => {
                let width = text.display_column(line_range.end, self.tab_width);
                let column = match count.map(Count::get) {
                    Some(percent @ 1..=100) => width * percent / 100,
                    _ => width / 2,
                };
                let to = text.display_offset(line, DisplayColumn::At(column), self.tab_width);
                reach(self.clamped(to), Reaching::Exclusive)
            }
            // 回数分を探し切れなければ、最後に見つけた括弧へ（1 つもなければ失敗。Neovim と同じ）
            Motion::Unclosed { pair, direction } => {
                let (open, close) = pair.chars();
                let mut found = None;
                for _ in 0..times {
                    let at = found.unwrap_or(from);
                    let Some(next) = text.unclosed_bracket(at, open, close, direction) else {
                        break;
                    };
                    found = Some(next);
                }
                found.map_or(Moved::Failed, |to| reach(to, Reaching::Exclusive))
            }
            Motion::FindChar { find, target } => {
                self.find(find, target, from, times, Repeat::First)
            }
            Motion::Mark { .. }
            | Motion::RepeatFind(_)
            | Motion::SearchAgain(_)
            | Motion::SearchWord { .. } => Moved::Failed,
        }
    }

    /// `f` `F` `t` `T` と、それを繰り返す `;` `,`（`repeat`）。`;` `,` で `t` `T` を回数なしで繰り返すときだけ、
    /// すぐ隣の文字を飛ばす（カーソルは前の行き先の手前にいるので、飛ばさないと同じ所に止まり続ける。回数があれば
    /// 隣も数える。Vim と同じ）
    #[must_use]
    pub fn find(
        &self,
        find: CharFind,
        target: char,
        from: usize,
        times: usize,
        repeat: Repeat,
    ) -> Moved {
        let text = self.text;
        let till = find.stop == CharFindStop::Before;
        let mut at = from;
        if till && repeat == Repeat::Again && times == 1 {
            let line = text.line_range(text.line(from));
            at = match find.direction {
                Direction::Forward if from < line.end => text.next(from),
                Direction::Backward if from > line.start => text.previous(from),
                Direction::Forward | Direction::Backward => return Moved::Failed,
            };
        }
        for _ in 0..times {
            match text.find_char(target, at, find.direction) {
                Some(found) => at = found,
                None => return Moved::Failed,
            }
        }
        let (to, kind) = match (find.direction, till) {
            (Direction::Forward, false) => (at, Reaching::Inclusive),
            (Direction::Forward, true) => (text.previous(at), Reaching::Inclusive),
            (Direction::Backward, false) => (at, Reaching::Exclusive),
            (Direction::Backward, true) => (text.next(at), Reaching::Exclusive),
        };
        Moved::To(Reach {
            to,
            kind,
            column: Wanted::Cursor,
        })
    }

    /// 印へ飛ぶ（`'a` は行の最初の空白でない文字、`` `a `` はその位置）。`at` は当てる側が丸めた印の位置
    #[must_use]
    pub fn mark(&self, at: usize, jump: MarkJump) -> Moved {
        let text = self.text;
        if jump == MarkJump::Line {
            let line = text.line(at);
            return Moved::To(Reach {
                to: text.first_non_blank(line),
                kind: Reaching::Lines,
                column: Wanted::Cursor,
            });
        }
        Moved::To(Reach {
            to: self.clamped(at),
            kind: Reaching::Exclusive,
            column: Wanted::Cursor,
        })
    }

    /// `w`: オペレータの最後の 1 回で次の行へ進む場合は、行末で止める（`dw` で改行を消さない）。空の行からなら
    /// 次の行の頭で止める（Neovim の `fwd_word` は最初の 1 文字で行をまたいだら止まる）。最後の単語をたどって
    /// テキストの終わりに着いたら成功し、最後の文字から進もうとしたら失敗する（空の最後の行に止まった `w` は次の
    /// 単語と同じ）
    fn word_forward(&self, kind: WordKind, from: usize, times: usize) -> Moved {
        let text = self.text;
        let end = text.content_end();
        let last_line = text.last_line();
        let last_line_empty = text.line_range(last_line).is_empty();
        let mut at = from;
        for index in 0..times {
            // カーソルの動きで、最後の行の最後の文字か終わりの空の行から進もうとしたら失敗（Visual は終わりまで
            // 動く。マクロはそこで止まる。Neovim の `fwd_word`）
            if self.mover.moves_cursor() && text.line(at) == last_line && text.next(at) >= end {
                let to = if self.mover == Mover::Visual { end } else { at };
                if to == from {
                    return Moved::Failed;
                }
                return Moved::Partly {
                    to,
                    column: Wanted::Cursor,
                };
            }
            let next = text.word_forward(at, kind);
            at = if !self.mover.moves_cursor()
                && index + 1 == times
                && text.line(next) > text.line(at)
            {
                let end = text.line_range(text.line(at)).end;
                if end > at { end } else { end + 1 }
            } else {
                next
            };
            // 最後の単語をたどって終わりに着いたら、残りの回数を数えずに成功
            if next == end && !last_line_empty {
                break;
            }
        }
        Moved::To(Reach {
            to: at,
            kind: Reaching::Exclusive,
            column: Wanted::Cursor,
        })
    }

    /// `}` `{`: 端まで来たら、最後の 1 回だけ端で止まる。回数が残っていれば失敗（Vim と同じ）。最後の段落の
    /// `}` は終わりまで
    fn paragraph(&self, direction: Direction, line: usize, times: usize) -> Moved {
        let text = self.text;
        let mut current = line;
        for index in 0..times {
            current = match text.paragraph_boundary(current, direction) {
                Ok(boundary) => boundary,
                Err(edge) if index + 1 == times => edge,
                Err(_) => return Moved::Failed,
            };
        }
        let to = if direction == Direction::Forward
            && current == text.last_line()
            && !text.line_range(current).is_empty()
        {
            match self.mover {
                Mover::Normal | Mover::Visual => text.last_char_start(current),
                Mover::Operator(_) => text.content_end(),
            }
        } else {
            text.line_range(current).start
        };
        Moved::To(Reach {
            to,
            kind: Reaching::Exclusive,
            column: Wanted::Cursor,
        })
    }

    /// `g$`: 段の最後の文字（保つ列はその文字の列。`>g$` もそこに着く。Neovim と同じ）。回数があれば、折り返すなら
    /// 回数 - 1 段下の段の終わり（段の終わりを保つ。動き切れなければ動けるだけ動いて失敗）、折り返さないなら `$` と
    /// 同じ
    fn screen_row_end(&self, from: usize, times: usize) -> Moved {
        let text = self.text;
        if times == 1 {
            let (_, end) = text.screen_row_bounds(self.screen.rows(), from, self.mover.end());
            let column = text.cursor_display_column(end, self.tab_width);
            return Moved::To(Reach {
                to: end,
                kind: Reaching::Inclusive,
                column: Wanted::Set(DisplayColumn::At(column)),
            });
        }
        if matches!(self.screen.wrap, Wrap::Off) {
            return self.resolve(Motion::LineEnd, from, Count::new(times));
        }
        let moved = text.screen_move(
            self.screen.rows(),
            from,
            DisplayColumn::End,
            times - 1,
            Direction::Forward,
            self.mover.end(),
            self.tab_width,
        );
        match moved {
            Some(moved) if moved.complete => Moved::To(Reach {
                to: moved.offset,
                kind: Reaching::Inclusive,
                column: Wanted::Set(DisplayColumn::End),
            }),
            Some(moved) => Moved::Partly {
                to: moved.offset,
                column: Wanted::Set(DisplayColumn::End),
            },
            None => Moved::Partly {
                to: text
                    .screen_row_bounds(self.screen.rows(), from, self.mover.end())
                    .1,
                column: Wanted::Set(DisplayColumn::End),
            },
        }
    }

    /// 行 `line` の行末（Visual なら改行の位置、ほかは最後の文字）
    fn row_end(&self, line: usize) -> usize {
        match self.mover.end() {
            CursorEnd::Newline => self.text.line_range(line).end,
            CursorEnd::LastChar => self.text.last_char_start(line),
        }
    }

    /// Visual でなければ、改行の上から最後の文字へ寄せる
    fn clamped(&self, at: usize) -> usize {
        match self.mover.end() {
            CursorEnd::Newline => at,
            CursorEnd::LastChar => self.text.clamp_normal(at),
        }
    }
}

/// `f` などを初めて打ったか、`;` `,` で繰り返したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    First,
    Again,
}

/// `H` `M` `L` の行き先: 見えている行（`visible`。両端を含む）の上（下）から `number` 行目、または真ん中。
/// テキストの最後の行（`last_line`）より下は数えない。見えている行が逆さでも、回数が多すぎても行番号を返す
fn screen_line(
    screen: ScreenLine,
    number: usize,
    visible: &RangeInclusive<usize>,
    last_line: usize,
) -> usize {
    let top = (*visible.start()).min(last_line);
    let bottom = (*visible.end()).min(last_line);
    match screen {
        ScreenLine::Top => (top + number.saturating_sub(1)).min(bottom),
        ScreenLine::Middle => top.midpoint(bottom),
        ScreenLine::Bottom => (bottom + 1).saturating_sub(number).max(top),
    }
}

/// `]c` `[c`: 変更の始まりの行（`changes`。昇順）を、`line` から回数分たどった行。途中で尽きたらそこで止まる。
/// 1 つも動けなければ `None`（Neovim の差分モードと同じ。変更の中にいるときの `[c` は、その変更の始まりへ）
fn change_line(
    changes: &[usize],
    line: usize,
    direction: Direction,
    times: usize,
) -> Option<usize> {
    let mut at = line;
    for _ in 0..times {
        let next = match direction {
            Direction::Forward => changes.get(changes.partition_point(|&start| start <= at)),
            Direction::Backward => changes[..changes.partition_point(|&start| start < at)].last(),
        };
        match next {
            Some(&next) => at = next,
            None => break,
        }
    }
    (at != line).then_some(at)
}

#[cfg(test)]
mod tests;
