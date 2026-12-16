//! モーション（カーソルの行き先）とスクロール
//!
//! 行き先の計算は [`Step::target`] の 1 つの match に並べる。文字や単語の境界を探す細かい計算は
//! [`crate::vim::text::VimText`] にある。

use std::ops::RangeInclusive;

use crate::layout::screen::{ScreenRows, VisibleLines, Wrap};
use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::effect::VimEffect;
use crate::vim::keymap::{Motion, ScreenLine};
use crate::vim::state::{CharFindStop, MarkJump, Operator, Visual, VisualKind};
use crate::vim::text::{CharClass, Column, DisplayColumn, ScreenMove};

use super::Step;

impl Motion {
    /// 前の位置を `''` で戻れるよう覚える移動（Vim の jump-motions。覚え方は [`Step::apply_motion`]）
    const fn is_jump(self) -> bool {
        matches!(
            self,
            Self::FirstLine(_)
                | Self::LastLine(_)
                | Self::Screen(_)
                | Self::MatchingBracket
                | Self::Percent(_)
                | Self::Paragraph(_)
                | Self::Sentence(_)
                | Self::Mark { .. }
                | Self::DiffChange(_)
                | Self::Unclosed { .. }
        )
    }

    /// 行を移っても列を保つ移動（Neovim の `curswant`）。`G` `gg` `H` `M` `L` `{N}%` は既定の `nostartofline` で
    /// 列を保つ。保ちたい列は次の移動まで覚えておく
    const fn keeps_column(self) -> bool {
        matches!(
            self,
            Self::Up
                | Self::Down
                | Self::ScreenRow(_)
                | Self::FirstLine(_)
                | Self::LastLine(_)
                | Self::Screen(_)
                | Self::Percent(_)
        )
    }

    /// このモーションで消したものは、1 行の中でも `"1` へ入れる（括弧・文・段落・`` ` `` の印。Neovim の
    /// `use_reg_one`。[`crate::vim::state::Removal::numbered`]）
    const fn deletes_to_register_one(self) -> bool {
        matches!(
            self,
            Self::MatchingBracket
                | Self::Sentence(_)
                | Self::Paragraph(_)
                | Self::Mark {
                    jump: MarkJump::Exact,
                    ..
                }
        )
    }
}

/// モーションの範囲の扱い
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MotionKind {
    /// 終点の文字を含まない（`w` `h` `l` など）
    Exclusive,
    /// 終点の文字を含む（`e` `$`）
    Inclusive,
    /// 行単位（`j` `k` `gg` `G`）
    Linewise,
}

impl ScreenLine {
    /// 見えている行（`visible`。両端を含む）のうち、行き先の行。テキストの最終行（`last_line`）より下は数えない。
    ///
    /// total function: 見えている行が逆さでも、回数が 0 でも行番号を返す。
    fn line(self, visible: &RangeInclusive<usize>, last_line: usize) -> usize {
        let top = (*visible.start()).min(last_line);
        let bottom = (*visible.end()).min(last_line);
        match self {
            Self::Top(number) => (top + number.saturating_sub(1)).min(bottom),
            Self::Middle => top.midpoint(bottom),
            Self::Bottom(number) => (bottom + 1).saturating_sub(number).max(top),
        }
    }
}

/// `H` `M` `L` の行き先（`line`）を、見えている行（`visible`）の上下に `margin` 段を残す内側へ寄せる
/// （Neovim の 'scrolloff' の `cursor_correct`）。余白は、エディタと同じく段（折り返したあとの画面の行）で数える。
/// 見えている一番上がテキストの頭（1 行目の頭）なら上には残さず、最後の行（`last_line`）が見えていれば下には
/// 残さない。頭が上の端より上に隠れた一番上の行は、上の余白に数えるだけで、行き先にしない。畳んで隠れた行（段の
/// ない行）も行き先にせず、その上の段のある行（畳んだ所の頭の行）へ寄せる。
///
/// 行の切れ目で上下に余白を残せる行があれば、その内側へ（Neovim と同じ行）。見えている段が足りなければ、下と上から
/// 1 行ずつ交互に削って残った所へ寄せる（Neovim と同じ順）。ただし、折り返した長い行が余白にかかって行の切れ目では
/// 残せないときは、頭の段の上下に余白が残る行へ寄せる（エディタはカーソルの段から余白を数えるので、行の終わりが
/// 下の余白にかかってもスクロールしない）。
///
/// 回すのは段のある行だけ（見えている段の数まで）。
/// total function: 見えている行がテキストの外でも、`margin` が見えている段より多くても行番号を返す。
fn keep_margin(line: usize, visible: &VisibleLines, last_line: usize, margin: usize) -> usize {
    let shown = visible.shown();
    let lines = visible.lines();
    let (first, last) = (*lines.start(), *lines.end());
    let rows = |at: usize| shown.get(at).map_or(0, |&(_, rows)| rows);
    // 行き先にできる行（テキストの中にあり、頭が見えている）の番号の範囲（`shown` の何番目か）
    let in_text = shown
        .iter()
        .take_while(|&&(shown_line, _)| shown_line <= last_line)
        .count();
    let low_end = usize::from(visible.head_hidden());
    if in_text <= low_end {
        // テキストの後ろだけか、頭の隠れた行だけが見えている
        return shown
            .first()
            .map_or(last_line, |&(shown_line, _)| shown_line.min(last_line));
    }
    let high_end = in_text - 1;
    let above_wanted = if first == 0 && !visible.head_hidden() {
        0
    } else {
        margin
    };
    let below_wanted = if last >= last_line { 0 } else { margin };
    let (mut low, mut high) = (low_end, high_end);
    // 頭の隠れた一番上の行の段は上の余白に、テキストの後ろの段は下の余白に数える
    let mut above = if visible.head_hidden() { rows(0) } else { 0 };
    let mut below: usize = (in_text..shown.len()).map(rows).sum();
    while (above < above_wanted || below < below_wanted) && low < high {
        if below < below_wanted && (below <= above || above >= above_wanted) {
            below += rows(high);
            high -= 1;
        } else {
            above += rows(low);
            low += 1;
        }
    }
    // `low`〜`high` 番目の行のうち、行き先に近い行（行き先が畳んで隠れた行なら、その上の段のある行）
    let nearest = |low: usize, high: usize| {
        let at = (low..=high)
            .rev()
            .find(|&at| {
                shown
                    .get(at)
                    .is_some_and(|&(shown_line, _)| shown_line <= line)
            })
            .unwrap_or(low);
        shown.get(at).map_or(line, |&(shown_line, _)| shown_line)
    };
    if above >= above_wanted && below >= below_wanted {
        return nearest(low, high);
    }
    // 頭の段（見えている段の一番上から数える）の上下に余白が残る行
    let total: usize = shown.iter().map(|&(_, rows)| rows).sum();
    if above_wanted + below_wanted < total {
        let room = above_wanted..=total - 1 - below_wanted;
        let mut head = 0;
        let mut fitting = None::<(usize, usize)>;
        for at in 0..=high_end {
            if at >= low_end && room.contains(&head) {
                fitting = Some(fitting.map_or((at, at), |(top, _)| (top, at)));
            }
            head += rows(at);
        }
        if let Some((top, bottom)) = fitting {
            return nearest(top, bottom);
        }
    }
    nearest(low, high)
}

/// `Ctrl-D` `Ctrl-U`（`half`）と `Ctrl-F` `Ctrl-B` で動かす行数。`page` は 1 画面の行数。
///
/// 半画面は回数があればその行数、1 画面は上下 2 行を重ねて残した行数を回数倍する。
fn scroll_lines(half: bool, page: usize, count: Option<usize>) -> usize {
    let page = page.max(2);
    if half {
        count.unwrap_or((page / 2).max(1))
    } else {
        (page - 2).max(1) * count.unwrap_or(1)
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 行番号として使う回数（`G` `gg` `H` `L` `{count}%`）。オペレータの前の回数も掛ける
    /// （`2dG` は `d2G` と同じ。Vim と同じ）。どちらもなければ `None`
    pub(super) fn line_number(&self) -> Option<usize> {
        let operator = self.vim.pending.operator.and_then(|(_, count)| count);
        match (operator, self.vim.pending.count) {
            (None, None) => None,
            (operator, motion) => Some(operator.unwrap_or(1) * motion.unwrap_or(1)),
        }
    }

    /// 表から引いたモーションに、回数とその場の様子を入れる: `G` `gg` は行番号、`{count}%` は割合、
    /// `H` `L` は上下から何行目か。`gj` `gk` は、折り返さないなら `j` `k` と同じ（Neovim の `nowrap` と同じ）
    pub(super) fn placed(&self, motion: Motion) -> Motion {
        let count = self.line_number();
        match motion {
            Motion::LastLine(None) => Motion::LastLine(count),
            Motion::FirstLine(None) => Motion::FirstLine(count),
            Motion::MatchingBracket => count.map_or(Motion::MatchingBracket, Motion::Percent),
            Motion::LineMiddle(None) => Motion::LineMiddle(count),
            Motion::Screen(ScreenLine::Top(1)) => {
                Motion::Screen(ScreenLine::Top(count.unwrap_or(1)))
            }
            Motion::Screen(ScreenLine::Bottom(1)) => {
                Motion::Screen(ScreenLine::Bottom(count.unwrap_or(1)))
            }
            Motion::ScreenRow(direction) => match (self.view.wrap, direction) {
                (Wrap::Off, Direction::Forward) => Motion::Down,
                (Wrap::Off, Direction::Backward) => Motion::Up,
                (Wrap::On(_), direction) => Motion::ScreenRow(direction),
            },
            other => other,
        }
    }

    /// モーションでカーソルを動かす。オペレータ（入力途中のもの、または `explicit`）があれば、その範囲に当てる。
    ///
    /// 飛ぶ移動（`G` `gg` `%` `{` `}` `(` `)`、印へ飛ぶ `'a` `` `a `` `''` など）は、動く前の位置を `''` に覚える。
    /// ただしコマンドのあとのカーソルがその位置なら、前の `''` のまま（Neovim の `setpcmark` と `checkpcmark`。
    /// 最後の行での `G`、今の行の最初の空白でない文字の上で打った `''` は変えない）。
    ///
    /// オペレータを付けても同じ（`yG` は `''` を変えず、`ygg` `y'a` は変える）。ただし `d` `c` を付けたときに
    /// 覚えるのは、文字単位の `(` `)` と `` `a `` だけ（`d)` は `''` を変えず、`d(` は変える）。ほかは、行単位で
    /// 消すと動く前の行ごと消えるので覚えない（Neovim は消えた行の印を消して、前の `''` に戻す。`dG` `d'a`）。
    ///
    /// ジャンプリストには、`d` `c` を付けたときも動く前の位置を足す（Neovim はジャンプリストの位置を消さない）
    pub(super) fn apply_motion(&mut self, motion: Motion, explicit: Option<Operator>) {
        // `Ctrl-O` のあとの `0` `^` は、行末で押したことを忘れる（1 文字の行で、その文字の上から戻っても行末へ
        // 行かない。Neovim の `nv_beginline` が `ins_at_eol` を消す）
        if matches!(motion, Motion::LineStart | Motion::FirstNonBlank)
            && let Some(one) = &mut self.vim.one_command
        {
            one.end_of_line = None;
        }
        if !motion.is_jump() {
            self.move_by(motion, explicit);
            return;
        }
        let operator = explicit.or(self.vim.pending.operator.map(|(operator, _)| operator));
        let remembers = match motion {
            Motion::Sentence(_)
            | Motion::Unclosed { .. }
            | Motion::Mark {
                jump: MarkJump::Exact,
                ..
            } => true,
            _ => !matches!(operator, Some(Operator::Delete | Operator::Change)),
        };
        let since = self.out.len();
        let from = self.cursor();
        self.move_by(motion, explicit);
        if self.vim.failed {
            return;
        }
        if remembers {
            self.settle_jumps(&[from], since);
        } else {
            self.record_jumps(&[from]);
        }
    }

    /// [`Self::apply_motion`] の本体
    fn move_by(&mut self, motion: Motion, explicit: Option<Operator>) {
        // `d_` `y_` は `dd` `yy` と同じ（ヤンクのあとカーソルが動かないのも同じ。Vim と同じ）
        if motion == Motion::CurrentLineFirstNonBlank
            && explicit.is_none()
            && let Some((operator, _)) = self.vim.pending.operator
        {
            self.apply_to_lines(operator);
            self.clear_pending();
            return;
        }
        let operator = explicit.or(self.vim.pending.operator.map(|(operator, _)| operator));
        let count = self.take_count();
        let from = self.cursor();
        // 列を保つ移動は、保ちたい列を覚える（`j` で短い行を通っても、`G` で丸めても、次の移動で元の列へ戻る）
        if motion.keeps_column() {
            self.vim.memory.desired_column = Some(self.kept_column(from));
        }
        let Some((mut target, mut kind)) = self.target(motion, from, count, operator) else {
            // 見つからない（`f` の文字がない、`%` の括弧がないなど）ときは何もしない（マクロの再生は止める）
            self.vim.failed = true;
            // ただし段の `gj` `gk`、回数付きの `g$` `b` `ge` などは、動けるだけ動く（オペレータは当てない。Neovim と同じ）
            if let Some((offset, column)) = self.partial_move(motion, from, count, operator) {
                self.vim.memory.desired_column = column;
                match self.vim.mode.visual() {
                    Some(visual) if visual.kind != VisualKind::Line => self.set_visual(Visual {
                        head: offset,
                        ..visual
                    }),
                    _ => self.move_cursor_or_head(offset),
                }
            }
            self.clear_pending();
            return;
        };
        let ran_out = self.ran_out_of_words(motion, from, target);
        if operator.is_none() && ran_out {
            self.vim.failed = true;
            // Visual では、テキストの終わり（最後の文字の後ろ）に着く（Neovim と同じ。`$vWh` は最後の文字へ戻る）
            if self.vim.mode.visual().is_some() {
                target = self.text.content_end();
            }
        }
        // オペレータがあれば、保ちたい列は `apply_operator` が行単位の `d` `>` `<` のあとの列に使ってから忘れる
        if operator.is_none() && !motion.keeps_column() {
            self.vim.memory.desired_column = self
                .sticks_to_end(motion, count)
                .then_some(DisplayColumn::End);
        }
        if let Some(operator) = operator {
            // `cw` は単語の末尾までを変更する（後ろの空白は残す）
            if operator == Operator::Change
                && let Motion::WordForward { big } = motion
                && !matches!(self.text.class(from), CharClass::Blank | CharClass::Newline)
            {
                target = if self.text.is_word_end(from, big) {
                    from
                } else {
                    self.text.word_end(from, big)
                };
                for _ in 1..count {
                    target = self.text.word_end(target, big);
                }
                kind = MotionKind::Inclusive;
            }
            // `>` `<` の着地は、`$` `g_` `{N}|` なら動いた先の列、ほかは動く前の列（Neovim の `curswant` を
            // 決めるモーションと決めないモーション）。`d` は、行をまたいで行単位になった `2D` も、ほかの行単位の
            // `d` と同じく動く前の列（Neovim は文字単位のモーションの `>` `<` には `nostartofline` の列を使わず、
            // 行単位になった `d` には使う）。オペレータのあとの `V` で行単位にしたなら動く前の列（`>V$`）
            if super::operator::shift_direction(operator).is_some()
                && self.force != Some(VisualKind::Line)
                && let Some(column) = self.shift_landing(motion, count, target)
            {
                self.vim.memory.desired_column = Some(column);
            }
            self.register_one = motion.deletes_to_register_one();
            // 動かない排他的なモーション（行頭の `d0`、空の行の `x`）の `d` も、Neovim は段を作り、やり直せる段を
            // 捨てる（`oap->empty`。包含的なモーションで空の行を消す `D` と、空の行の `diw` は段を作らない）
            if operator == Operator::Delete && kind == MotionKind::Exclusive && from == target {
                self.drop_redo();
            }
            self.apply_operator(operator, from, target, kind, false);
            self.clear_pending();
            return;
        }
        match self.vim.mode.visual() {
            // Visual では、改行の位置にも置く（Neovim と同じ）: 上下に動いて短い行に着いたとき
            // （`vkd` は上の行の最後の文字を残して改行から消す）、`$` と `$` のあとの上下（改行まで選ぶ）、
            // 行の最後の文字からの `l`、次の単語がないままテキストの終わりへ進んだ `w` `e`、最後の行の行末に着いた `)`。
            // 改行の上で動かなかったときもそのまま。行単位の Visual でも同じ（選ぶ行は変わらないが、そのあとの `h` や
            // 行単位の `d` のあとの列がそこの列になる）
            Some(visual)
                if matches!(motion, Motion::Sentence(_))
                    || ran_out
                    || target == from
                    || matches!(motion, Motion::Right | Motion::LineEnd)
                    || matches!(motion, Motion::ScreenRowEnd | Motion::LineMiddle(_))
                    || matches!(
                        motion,
                        Motion::Mark {
                            jump: MarkJump::Exact,
                            ..
                        }
                    )
                    || motion.keeps_column() && self.vim.memory.desired_column.is_some() =>
            {
                self.set_visual(Visual {
                    head: target,
                    ..visual
                });
            }
            _ => self.move_cursor_or_head(target),
        }
        self.clear_pending();
    }

    /// 次の単語がなくテキストの終わりまで来た `w` と、最後の文字からの `e` は、動くが失敗する（マクロが止まる。
    /// Vim と同じ。空の最後の行に止まった `w` は次の単語と同じ。オペレータの `dw` は最後の単語を消す）
    fn ran_out_of_words(&self, motion: Motion, from: usize, target: usize) -> bool {
        let content_end = self.text.content_end();
        match motion {
            Motion::WordForward { .. } => {
                target == content_end && !self.text.line_range(self.text.line(target)).is_empty()
            }
            // 先に単語がなければ、`word_end` は最後の文字（空白のことも）・空の最後の行か元の位置を返す
            Motion::WordEnd { .. } => {
                target == from
                    || target == content_end
                    || matches!(self.text.class(target), CharClass::Blank)
            }
            _ => false,
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "モーションごとの行き先を 1 つの match に並べて見比べられるようにする"
    )]
    fn target(
        &mut self,
        motion: Motion,
        from: usize,
        count: usize,
        operator: Option<Operator>,
    ) -> Option<(usize, MotionKind)> {
        let text = &self.text;
        let line = text.line(from);
        let line_range = text.line_range(line);
        let past_end = self.past_end(operator);
        let repeat =
            |start: usize, step: &dyn Fn(usize) -> usize| (0..count).fold(start, |at, _| step(at));
        Some(match motion {
            // 1 文字ずつ動かし、行の端で止める（行をまたがない）。オペレータなしで 1 文字も動けなければ
            // 失敗する（上下に動くときの列を忘れない、マクロが止まる。Vim と同じ。行頭の `>h` は行をずらす）
            Motion::Left => {
                let target = repeat(from, &|at| text.previous(at).max(line_range.start));
                if target == from && operator.is_none() {
                    return None;
                }
                (target, MotionKind::Exclusive)
            }
            Motion::Right => {
                // Normal では最後の文字まで。Visual で改行の上にいるときは、そこから戻らない
                let limit = if operator.is_none() && !past_end {
                    text.last_char_start(line).max(from)
                } else {
                    line_range.end
                };
                let target = repeat(from, &|at| text.next(at).min(limit));
                // 最後の文字の `dl`（`x`）は、その文字を消す
                if target == from && operator.is_none() {
                    return None;
                }
                (target, MotionKind::Exclusive)
            }
            Motion::Up | Motion::Down => {
                // 最初の行の `k`・最後の行の `j` は失敗する（`dj` なども何もしない。Vim と同じ。
                // 途中の行からなら、回数が多すぎても端の行で止まる）
                let edge = if motion == Motion::Up {
                    0
                } else {
                    text.last_line()
                };
                // カーソルが乗った後ろの空の行（改行で終わらないテキストで `o<Esc>` と足した行など）は行として
                // 数え、そこが最後の行（[`VimText::at_cursor`]）なので、そこからの `j` も失敗する
                if line == edge {
                    return None;
                }
                let column = self.kept_column(from);
                let target_line = if motion == Motion::Up {
                    line.saturating_sub(count)
                } else {
                    (line + count).min(text.last_line())
                };
                (
                    text.display_offset(target_line, column, self.tab_width()),
                    MotionKind::Linewise,
                )
            }
            // 回数分を動き切れなければ失敗（動けるだけ動くのは `move_by` の失敗の分岐）。オペレータは排他的な
            // 文字単位、`$` のあとは包含（Neovim と同じ）
            Motion::ScreenRow(direction) => {
                let moved = self.screen_move(direction, from, count, operator)?;
                if !moved.complete {
                    return None;
                }
                self.vim.memory.desired_column = Some(moved.column);
                let kind = if moved.column == DisplayColumn::End {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                };
                (moved.offset, kind)
            }
            Motion::WordForward { big } => {
                let mut offset = from;
                for index in 0..count {
                    let next = text.word_forward(offset, big);
                    // オペレータの最後の 1 回で次の行へ進む場合は、行末で止める（`dw` で改行を消さない）。空の行
                    // からなら次の行の頭で止める（Neovim の `fwd_word` は最初の 1 文字で行をまたいだら止まる。
                    // 次の行が字下げしてあっても、空の行の `dw` はその行だけを消す）
                    offset = if operator.is_some()
                        && index == count - 1
                        && text.line(next) > text.line(offset)
                    {
                        let end = text.line_range(text.line(offset)).end;
                        if end > offset { end } else { end + 1 }
                    } else {
                        next
                    };
                }
                (offset, MotionKind::Exclusive)
            }
            // テキストの先頭からは戻れないので失敗する（`>b` も何もしない。Vim と同じ）
            Motion::WordBackward { .. } | Motion::WordEndBackward { .. } if from == 0 => {
                return None;
            }
            // 回数の途中で、1 行目の空の行（単語として止まる）に着いてからさらに戻ろうとすると失敗する。
            // オペレータは何もしない（`3db`）が、カーソルは先頭まで動く（[`Self::partial_move`]）。単語や空白を
            // たどる途中で先頭に着いたときは、そこで止まって成功（Neovim の `bck_word`）
            Motion::WordBackward { big } => {
                let mut at = from;
                for _ in 0..count {
                    if at == 0 {
                        if text.char_at(0) == Some('\n') {
                            return None;
                        }
                        break;
                    }
                    at = text.word_backward(at, big);
                }
                (at, MotionKind::Exclusive)
            }
            Motion::WordEnd { big } => (
                repeat(from, &|at| text.word_end(at, big)),
                MotionKind::Inclusive,
            ),
            // 回数の途中で、先頭の単語の終わり（`a b` の `a`）か 1 行目の空の行に着いてからさらに戻ろうとすると
            // 失敗する。オペレータは何もしない（`d3ge`）が、カーソルは先頭まで動く（[`Self::partial_move`]）。
            // 単語や空白をたどる途中で先頭に着いたときは、そこで止まって成功（Neovim の `bckend_word`）
            Motion::WordEndBackward { big } => {
                let stops_at_start = match text.char_at(0) {
                    Some('\n') => true,
                    Some(ch) if !ch.is_whitespace() => text.is_word_end(0, big),
                    _ => false,
                };
                let mut at = from;
                for _ in 0..count {
                    if at == 0 {
                        if stops_at_start {
                            return None;
                        }
                        break;
                    }
                    at = text.word_end_backward(at, big);
                }
                (at, MotionKind::Inclusive)
            }
            Motion::LineStart => (line_range.start, MotionKind::Exclusive),
            Motion::FirstNonBlank => (text.first_non_blank(line), MotionKind::Exclusive),
            // 端の行からは失敗する（`j` `k` と同じ）
            Motion::LineFirstNonBlank(direction) => {
                let target_line = match direction {
                    Direction::Forward if line < text.last_line() => {
                        (line + count).min(text.last_line())
                    }
                    Direction::Backward if line > 0 => line.saturating_sub(count),
                    _ => return None,
                };
                (text.first_non_blank(target_line), MotionKind::Linewise)
            }
            // 最後の行で回数を付けると失敗する（`$` と同じ）
            Motion::CurrentLineFirstNonBlank | Motion::LastNonBlank => {
                if count > 1 && line == text.last_line() {
                    return None;
                }
                let target_line = (line + count - 1).min(text.last_line());
                if motion == Motion::CurrentLineFirstNonBlank {
                    (text.first_non_blank(target_line), MotionKind::Linewise)
                } else {
                    (text.last_non_blank(target_line), MotionKind::Inclusive)
                }
            }
            Motion::Column => (
                text.clamp_normal(text.offset(line, Column::At(count - 1))),
                MotionKind::Exclusive,
            ),
            Motion::Mark { name, jump } => {
                let at = self.mark_position(name, jump)?;
                match jump {
                    MarkJump::Line => (at, MotionKind::Linewise),
                    // 行末（`v$` の `'>`、`A` のあとの `'^`、短くなった行）なら、Visual モードでなければ最後の
                    // 文字へ（オペレータのあとも。Neovim の `check_cursor`）
                    MarkJump::Exact if past_end => (at, MotionKind::Exclusive),
                    MarkJump::Exact => (text.clamp_normal(at), MotionKind::Exclusive),
                }
            }
            Motion::LineEnd => {
                // `3$` は 2 行下の行末。最後の行で回数を付けると失敗する（Vim と同じ）
                if count > 1 && line == text.last_line() {
                    return None;
                }
                let target_line = (line + count - 1).min(text.last_line());
                let end = if past_end {
                    text.line_range(target_line).end
                } else {
                    text.last_char_start(target_line)
                };
                (end, MotionKind::Inclusive)
            }
            // `G` `gg` `H` `M` `L` `{N}%` は列を保つ（Neovim の既定 `nostartofline`）
            Motion::FirstLine(number) | Motion::LastLine(number) => {
                let default = if matches!(motion, Motion::FirstLine(_)) {
                    0
                } else {
                    text.last_line()
                };
                let target_line = number.map_or(default, |number| {
                    number.saturating_sub(1).min(text.last_line())
                });
                (
                    text.display_offset(target_line, self.kept_column(from), self.tab_width()),
                    MotionKind::Linewise,
                )
            }
            Motion::FindChar {
                find,
                target,
                repeated,
            } => {
                let forward = find.direction == Direction::Forward;
                let till = find.stop == CharFindStop::Before;
                // `;` `,` で `t` `T` を回数なしで繰り返すときだけ、すぐ隣の文字を飛ばす（カーソルは前の
                // 行き先の手前にいるので、飛ばさないと同じ場所に止まり続ける）。回数があれば隣も数える（Vim と同じ）
                let skip_adjacent = till && repeated && count == 1;
                let mut offset = from;
                for _ in 0..count {
                    offset = text.find_char(target, offset, forward, skip_adjacent)?;
                }
                if till {
                    offset = if forward {
                        text.previous(offset)
                    } else {
                        text.next(offset)
                    };
                }
                let kind = if forward {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                };
                (offset, kind)
            }
            Motion::Screen(screen) => {
                let visible = self.view.viewport.visible_lines.as_ref()?;
                let last_line = text.last_line();
                let mut target_line = screen.line(&visible.lines(), last_line);
                // オペレータがなければ、エディタが上下に残す段の内側へ寄せる（寄せないと、エディタが残す段の分だけ
                // スクロールする）。`dH` `yL` は寄せない（Neovim と同じ）
                if operator.is_none() {
                    let margin = self.view.viewport.scroll_margin;
                    target_line = keep_margin(target_line, visible, last_line, margin);
                }
                (
                    text.display_offset(target_line, self.kept_column(from), self.tab_width()),
                    MotionKind::Linewise,
                )
            }
            Motion::MatchingBracket => (text.matching_bracket(from)?, MotionKind::Inclusive),
            // 最後の文の後ろへ進むと、最後の行の行末へ着く（Normal モードでは最後の文字に戻し、オペレータは
            // 最後の文字まで当てる。Visual モードでは行末に置く。Neovim と同じ）
            Motion::Sentence(direction) => (
                text.sentence_start(from, direction == Direction::Forward, count)?,
                MotionKind::Exclusive,
            ),
            Motion::DiffChange(direction) => {
                let target_line =
                    crate::vim::change_line(self.view.changes, line, direction, count)?;
                (text.line_range(target_line).start, MotionKind::Exclusive)
            }
            // 折り返さないなら、行全体を 1 段とみなす（Neovim は画面に見えている列の端。zz は画面の幅と横の
            // スクロールを知らない）
            Motion::ScreenRowStart { first_non_blank } => {
                let (start, _) = text.screen_row_bounds(self.screen_rows(), from, past_end);
                let mut target = start;
                // 空白を飛ばす（次の段へ進むこともある。行の最後の文字で止まる）
                while first_non_blank
                    && matches!(text.char_at(target), Some(' ' | '\t'))
                    && text.next(target) < line_range.end
                {
                    target = text.next(target);
                }
                (target, MotionKind::Exclusive)
            }
            // 回数があれば、折り返すなら回数 - 1 段下の段の終わり（段の終わりを保つ）、折り返さないなら回数 - 1 行下
            // （動けるだけ）の行末
            Motion::ScreenRowEnd if count > 1 => match self.view.wrap {
                Wrap::On(_) => {
                    let moved = self.screen_row_end_move(from, count, operator);
                    if !moved.complete {
                        return None;
                    }
                    (moved.offset, MotionKind::Inclusive)
                }
                Wrap::Off => {
                    let target_line = (line + count - 1).min(text.last_line());
                    let end = if past_end {
                        text.line_range(target_line).end
                    } else {
                        text.last_char_start(target_line)
                    };
                    (end, MotionKind::Inclusive)
                }
            },
            Motion::ScreenRowEnd => {
                let (_, end) = text.screen_row_bounds(self.screen_rows(), from, past_end);
                (end, MotionKind::Inclusive)
            }
            // 行より右の列なら行末（Visual では改行の位置。Neovim の `coladvance`）
            Motion::LineMiddle(percent) => {
                let width = text.display_column(line_range.end, self.tab_width());
                let column = match percent {
                    Some(percent @ 1..=100) => width * percent / 100,
                    _ => width / 2,
                };
                let target = text.display_offset(line, DisplayColumn::At(column), self.tab_width());
                let target = if target == line_range.end && !past_end {
                    text.last_char_start(line)
                } else {
                    target
                };
                (target, MotionKind::Exclusive)
            }
            // 回数分を探し切れなければ、最後に見つけた括弧へ（1 つもなければ失敗。Neovim と同じ）
            Motion::Unclosed {
                open,
                close,
                direction,
            } => {
                let forward = direction == Direction::Forward;
                let mut found = None;
                for _ in 0..count {
                    let at = found.unwrap_or(from);
                    let Some(next) = text.unclosed_bracket(at, open, close, forward) else {
                        break;
                    };
                    found = Some(next);
                }
                (found?, MotionKind::Exclusive)
            }
            Motion::Percent(percent) => {
                // 行は切り上げ（`100%` は必ず最終行）。100 を超えると失敗する（Vim と同じ）
                if percent > 100 {
                    return None;
                }
                let lines = text.last_line() + 1;
                let target_line = (lines * percent).div_ceil(100).clamp(1, lines) - 1;
                (
                    text.display_offset(target_line, self.kept_column(from), self.tab_width()),
                    MotionKind::Linewise,
                )
            }
            Motion::Paragraph(direction) => {
                let forward = direction == Direction::Forward;
                let mut current = line;
                for index in 0..count {
                    current = match text.paragraph_boundary(current, forward) {
                        Ok(boundary) => boundary,
                        // 端まで来たら、最後の 1 回だけ端で止まる。回数が残っていれば失敗（Vim と同じ）
                        Err(edge) if index + 1 == count => edge,
                        Err(_) => return None,
                    };
                }
                if forward && current == text.last_line() && !text.line_range(current).is_empty() {
                    // 最後の段落なら末尾まで
                    let end = if operator.is_none() {
                        text.last_char_start(current)
                    } else {
                        text.content_end()
                    };
                    (end, MotionKind::Exclusive)
                } else {
                    (text.line_range(current).start, MotionKind::Exclusive)
                }
            }
        })
    }

    /// Visual では、改行の位置（行の最後の文字の後ろ）にも置ける（Neovim と同じ。`v$d` `vld` は
    /// 改行まで消して次の行とつなぐ。行単位の Visual でも置ける）
    fn past_end(&self, operator: Option<Operator>) -> bool {
        operator.is_none() && self.vim.mode.visual().is_some()
    }

    /// 失敗しても動けるだけ動くモーションの、動けた所と保ちたい列。段の `gj` `gk` と回数付きの `g$` は回数分を
    /// 動き切れなかったとき。回数付きの `b` `B` `ge` `gE` は回数の途中でテキストの先頭に着き、さらに戻ろうとして
    /// 失敗したとき（先頭に残る。Neovim の `bck_word` `bckend_word`）
    fn partial_move(
        &self,
        motion: Motion,
        from: usize,
        count: usize,
        operator: Option<Operator>,
    ) -> Option<(usize, Option<DisplayColumn>)> {
        let moved = match motion {
            Motion::ScreenRow(direction) => self.screen_move(direction, from, count, operator)?,
            Motion::ScreenRowEnd => self.screen_row_end_move(from, count, operator),
            Motion::WordBackward { .. } | Motion::WordEndBackward { .. } if from > 0 => {
                return Some((0, None));
            }
            _ => return None,
        };
        Some((moved.offset, Some(moved.column)))
    }

    /// 動いたあと、保ちたい列を行末にするか（`$` と、折り返すときの回数付きの `g$`。Neovim の `MAXCOL`）
    fn sticks_to_end(&self, motion: Motion, count: usize) -> bool {
        motion == Motion::LineEnd
            || motion == Motion::ScreenRowEnd && count > 1 && matches!(self.view.wrap, Wrap::On(_))
    }

    /// `>` `<` の着地の列を決めるモーションなら、その列（`$` `g_` `g$` `{N}|`。Neovim の `curswant` を決める
    /// モーション。回数のない `g$` は着いた列（`Ctrl-O` のコマンドで行の最後の段なら行末の後ろの列）、折り返すときの
    /// 回数付きの `g$` は行末）
    fn shift_landing(&self, motion: Motion, count: usize, target: usize) -> Option<DisplayColumn> {
        match motion {
            Motion::LineEnd | Motion::LastNonBlank => Some(DisplayColumn::End),
            Motion::ScreenRowEnd if self.sticks_to_end(motion, count) => Some(DisplayColumn::End),
            // Insert モードの `Ctrl-O` のコマンドでは、行の最後の段なら行末の後ろの列（Neovim の `g$` の `coladvance` は、
            // Insert モードへ戻るまで行末の後ろにも置ける。`iZ<C-o>>g$` は字下げした行の、もとの行末の列へ）
            Motion::ScreenRowEnd => {
                let end = if self.vim.one_command.is_some() {
                    self.text
                        .screen_row_bounds(self.screen_rows(), target, true)
                        .1
                } else {
                    target
                };
                Some(DisplayColumn::At(
                    self.text.display_column(end, self.tab_width()),
                ))
            }
            Motion::Column => Some(DisplayColumn::At(count - 1)),
            _ => None,
        }
    }

    /// 段の区切り（折り返さないなら `None`）
    fn screen_rows(&self) -> Option<&dyn ScreenRows> {
        match self.view.wrap {
            Wrap::On(rows) => Some(rows),
            Wrap::Off => None,
        }
    }

    /// 回数付きの `g$` の行き先: 回数 - 1 段下の段の終わり（[`Self::screen_move`] と同じく、動けた所まで返す。
    /// 1 段も動けなくても、今の段の終わりへは動く。Neovim と同じ）
    fn screen_row_end_move(
        &self,
        from: usize,
        count: usize,
        operator: Option<Operator>,
    ) -> ScreenMove {
        let past_end = self.past_end(operator);
        let moved = self.text.screen_move(
            self.screen_rows(),
            from,
            DisplayColumn::End,
            count - 1,
            true,
            past_end,
            self.tab_width(),
        );
        let (_, end) = self
            .text
            .screen_row_bounds(self.screen_rows(), from, past_end);
        moved.unwrap_or(ScreenMove {
            offset: end,
            column: DisplayColumn::End,
            complete: false,
        })
    }

    /// `gj` `gk` の行き先（[`crate::vim::text::VimText::screen_move`]）。回数分を動き切れなくても、動けた所まで返す
    fn screen_move(
        &self,
        direction: Direction,
        from: usize,
        count: usize,
        operator: Option<Operator>,
    ) -> Option<ScreenMove> {
        let rows = match self.view.wrap {
            Wrap::On(rows) => Some(rows),
            Wrap::Off => None,
        };
        self.text.screen_move(
            rows,
            from,
            self.kept_column(from),
            count,
            direction == Direction::Forward,
            self.past_end(operator),
            self.tab_width(),
        )
    }

    /// `Ctrl-E`（`down`）`Ctrl-Y`: 表示を回数分（既定は 1 行）スクロールする。カーソルは、見える所（エディタが
    /// 上下に残す行の内側）から外れるときだけ、内側の端の行へ動かす（列は保つ。Vim と同じ）。
    /// 最後の行が一番上に来たら、それより下へはスクロールしない
    pub(super) fn scroll_view(&mut self, down: bool) {
        let count = self.vim.pending.count.take().unwrap_or(1);
        let last_line = self.text.last_line();
        let Some(visible) = self
            .view
            .viewport
            .visible_lines
            .as_ref()
            .map(VisibleLines::lines)
        else {
            let signed = isize::try_from(count).unwrap_or(isize::MAX);
            self.out
                .push(VimEffect::ScrollLines(if down { signed } else { -signed }));
            return;
        };
        let (top, bottom) = (*visible.start(), *visible.end());
        let new_top = if down {
            (top + count).min(last_line.max(top))
        } else {
            top.saturating_sub(count)
        };
        let moved = new_top.abs_diff(top);
        if moved == 0 {
            return;
        }
        let margin = self.view.viewport.scroll_margin;
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let target_line = if down {
            // 上に `margin` 行を残す
            line.max((new_top + margin).min(last_line))
        } else {
            // 最後の行が見えていれば、下には残さない
            let new_bottom = bottom.saturating_sub(moved);
            let highest = if new_bottom >= last_line {
                last_line
            } else {
                new_bottom.saturating_sub(margin)
            };
            line.min(highest.max(new_top))
        };
        // カーソルを先に動かす（エディタはカーソルを動かすと、スクロールする前の表示で見える所へ寄せ直すので、
        // あとから動かすとスクロールが戻る）
        if target_line != line {
            let column = self.kept_column(cursor);
            self.vim.memory.desired_column = Some(column);
            let target = self
                .text
                .display_offset(target_line, column, self.tab_width());
            self.move_cursor_or_head(target);
        }
        let signed = isize::try_from(moved).unwrap_or(isize::MAX);
        self.out
            .push(VimEffect::ScrollLines(if down { signed } else { -signed }));
    }

    /// `Ctrl-D` `Ctrl-U`（`half`。半画面）、`Ctrl-F` `Ctrl-B`（1 画面）。表示とカーソルを同じ行数だけ動かす。
    pub(super) fn scroll_page(&mut self, half: bool, direction: Direction) {
        let count = self.vim.pending.count.take();
        let lines = scroll_lines(half, self.view.viewport.page_lines, count);
        let down = direction == Direction::Forward;
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let target_line = if down {
            (line + lines).min(self.text.last_line())
        } else {
            line.saturating_sub(lines)
        };
        if target_line == line {
            return;
        }
        let target =
            self.text
                .display_offset(target_line, self.kept_column(cursor), self.tab_width());
        // カーソルを先に動かす（`scroll_view` と同じ。あとから動かすとエディタがスクロールを戻す）
        self.move_cursor_or_head(target);
        let signed = isize::try_from(lines).unwrap_or(isize::MAX);
        self.out
            .push(VimEffect::ScrollLines(if down { signed } else { -signed }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn screen_lines_count_from_the_top_and_bottom_of_the_visible_lines() {
        let visible = 10..=19;
        assert_eq!(ScreenLine::Top(1).line(&visible, 100), 10);
        assert_eq!(ScreenLine::Top(3).line(&visible, 100), 12);
        assert_eq!(ScreenLine::Middle.line(&visible, 100), 14);
        assert_eq!(ScreenLine::Bottom(1).line(&visible, 100), 19);
        assert_eq!(ScreenLine::Bottom(3).line(&visible, 100), 17);
        // 回数が見えている行より多ければ反対の端で止まる
        assert_eq!(ScreenLine::Top(50).line(&visible, 100), 19);
        assert_eq!(ScreenLine::Bottom(50).line(&visible, 100), 10);
    }

    #[test]
    fn screen_lines_ignore_lines_past_the_end_of_the_text() {
        // テキストが 15 行目で終わるなら、`L` は 15 行目
        assert_eq!(ScreenLine::Bottom(1).line(&(10..=19), 15), 15);
        assert_eq!(ScreenLine::Middle.line(&(10..=19), 15), 12);
    }

    #[test]
    fn screen_lines_keep_the_margin_inside_the_visible_lines() {
        let visible = VisibleLines::uniform(10..=31);
        assert_eq!(keep_margin(10, &visible, 99, 3), 13);
        assert_eq!(keep_margin(31, &visible, 99, 3), 28);
        assert_eq!(keep_margin(20, &visible, 99, 3), 20);
        // 残す行がなければ動かさない
        assert_eq!(keep_margin(10, &visible, 99, 0), 10);
        // 見えている一番上がテキストの頭なら上には、最後の行が見えていれば下には残さない
        assert_eq!(keep_margin(0, &VisibleLines::uniform(0..=21), 99, 3), 0);
        assert_eq!(keep_margin(99, &VisibleLines::uniform(79..=100), 99, 3), 99);
        // 見えている行が足りなければ、下と上から交互に削った所（5 行なら真ん中）
        assert_eq!(keep_margin(10, &VisibleLines::uniform(10..=14), 99, 3), 12);
        assert_eq!(keep_margin(14, &VisibleLines::uniform(10..=14), 99, 3), 12);
    }

    /// `first` 行から、行ごとに `rows` 段ずつ見える（0 段の行は畳んで隠れた行。`head_hidden` は、段のある一番上の
    /// 行の頭が隠れているか）
    fn shown(first: usize, rows: &[usize], head_hidden: bool) -> VisibleLines {
        let lines = rows
            .iter()
            .enumerate()
            .flat_map(|(index, &count)| std::iter::repeat_n(first + index, count));
        VisibleLines::from_rows(lines, head_hidden).expect("some line has rows")
    }

    /// 段のある行だけを持つ（畳んで隠れた行は持たない）
    #[test]
    fn visible_lines_hold_only_the_lines_with_rows() {
        let visible = VisibleLines::from_rows([5, 5, 6, 1_000_000, 1_000_001, 1_000_001], false)
            .expect("rows are given");
        assert_eq!(
            visible.shown(),
            [(5, 2), (6, 1), (1_000_000, 1), (1_000_001, 2)]
        );
        assert_eq!(visible.lines(), 5..=1_000_001);
        assert_eq!(VisibleLines::from_rows([], false), None);
    }

    /// 畳んで隠れた行へは動かない。畳んだ所は頭の行の 1 段だけを余白に数え、行き先が畳んだ所の中なら頭の行へ寄せる
    #[test]
    fn screen_lines_skip_the_folded_lines() {
        // `first` 行目から 100 行目、100 行目を頭に 2100 行目まで畳んだ所、2101 行目から `last` 行目までが
        // 1 段ずつ見える
        let folded = |first: usize, last: usize| {
            VisibleLines::from_rows((first..=100).chain(2101..=last), false)
                .expect("rows are given")
        };
        // `H`: 上の余白の 3 段は 98・99・100 行目。畳んだ中の 101 行目ではなく、そのあとの 2101 行目
        assert_eq!(keep_margin(98, &folded(98, 2120), 9999, 3), 2101);
        // `L`: 下の余白の 3 段は 100・2101・2102 行目。畳んだ中の 2100 行目ではなく、その前の 99 行目
        assert_eq!(keep_margin(2102, &folded(80, 2102), 9999, 3), 99);
        // 行き先が畳んだ所の中なら、その頭の行（頭の行が余白にかかれば、余白の内側の一番上の行）
        assert_eq!(keep_margin(500, &folded(90, 2120), 9999, 3), 100);
        assert_eq!(keep_margin(500, &folded(98, 2120), 9999, 3), 2101);
    }

    #[test]
    fn screen_lines_count_the_margin_in_screen_rows() {
        // 一番上の 8 段の行だけで上の余白が足りる（23 段の画面で、Neovim の `H` と同じ 2 行目）
        let mut rows = vec![8];
        rows.extend([1; 15]);
        assert_eq!(keep_margin(49, &shown(49, &rows, false), 199, 3), 50);
        // 一番下の 8 段の行だけで下の余白が足りる（Neovim の `L` と同じ、下から 2 行目）
        let mut rows = vec![1; 15];
        rows.push(8);
        assert_eq!(keep_margin(64, &shown(49, &rows, false), 199, 3), 63);
    }

    #[test]
    fn a_line_whose_head_is_hidden_counts_only_as_the_margin_above() {
        // 1 行目の途中から見えているなら、上には余白を残し、1 行目へは動かない
        let mut rows = vec![5];
        rows.extend([1; 41]);
        assert_eq!(keep_margin(0, &shown(0, &rows, true), 199, 3), 1);
        // 長い行の終わりの 19 段と、短い 4 行が見える: 下に 3 段を残す 1 行目の短い行
        let rows = [19, 1, 1, 1, 1];
        assert_eq!(keep_margin(50, &shown(50, &rows, true), 199, 3), 51);
        assert_eq!(keep_margin(54, &shown(50, &rows, true), 199, 3), 51);
    }

    #[test]
    fn a_long_line_over_the_margin_is_kept_by_the_rows_around_its_head() {
        // 短い 3 行と、下の余白にかかる 20 段の行（23 段の画面）。行の切れ目では上下に 3 段を残せないので、頭の段の
        // 上に 3 段が残る長い行へ（エディタはカーソルの段から数えるので、スクロールしない）
        let rows = [1, 1, 1, 20];
        assert_eq!(keep_margin(49, &shown(49, &rows, false), 199, 3), 52);
        assert_eq!(keep_margin(52, &shown(49, &rows, false), 199, 3), 52);
        // どの行の頭の段の上下にも余白が残らなければ、下と上から交互に削った所（Neovim と同じ）
        let rows = [20, 1, 1, 1];
        assert_eq!(keep_margin(49, &shown(49, &rows, false), 199, 3), 50);
        assert_eq!(keep_margin(52, &shown(49, &rows, false), 199, 3), 50);
    }

    #[test]
    fn half_page_scrolls_half_a_page_or_the_count() {
        assert_eq!(scroll_lines(true, 30, None), 15);
        assert_eq!(scroll_lines(true, 30, Some(4)), 4);
        assert_eq!(scroll_lines(true, 0, None), 1);
    }

    #[test]
    fn full_page_keeps_two_lines_of_context_and_multiplies_by_the_count() {
        assert_eq!(scroll_lines(false, 30, None), 28);
        assert_eq!(scroll_lines(false, 30, Some(2)), 56);
        assert_eq!(scroll_lines(false, 1, None), 1);
    }

    proptest! {
        /// `H` `M` `L` の行き先は、見えている行（テキストの中にある分）から出ない
        #[test]
        fn screen_line_stays_within_the_visible_lines(
            start in 0usize..200,
            height in 0usize..100,
            last_line in 0usize..300,
            number in 1usize..150,
        ) {
            let visible = start..=start + height;
            let top = start.min(last_line);
            let bottom = (start + height).min(last_line);
            for screen in [ScreenLine::Top(number), ScreenLine::Middle, ScreenLine::Bottom(number)] {
                let line = screen.line(&visible, last_line);
                prop_assert!((top..=bottom).contains(&line), "{screen:?} → {line}");
            }
        }

        /// 寄せた行き先は、見えている段のある行（テキストの中にある分）のどれか
        #[test]
        fn keeping_the_margin_lands_on_a_line_with_rows(
            start in 0usize..200,
            rows in prop::collection::vec(0usize..12, 1..60),
            head_hidden: bool,
            last_line in 0usize..300,
            line in 0usize..300,
            margin in 0usize..20,
        ) {
            prop_assume!(rows.iter().any(|&count| count > 0));
            let visible = shown(start, &rows, head_hidden);
            let kept = keep_margin(line, &visible, last_line, margin);
            // 段のある行（畳んで隠れた行には動かない）。テキストより後ろの行だけが見えていれば最後の行
            let in_text: Vec<usize> = visible
                .shown()
                .iter()
                .map(|&(shown_line, _)| shown_line)
                .filter(|&shown_line| shown_line <= last_line)
                .collect();
            if in_text.is_empty() {
                prop_assert_eq!(kept, last_line, "{} → {}", line, kept);
            } else {
                prop_assert!(in_text.contains(&kept), "{line} → {kept}");
            }
        }

        /// 頭の段（見えている段の一番上から数える）の上下に余白が残る行があれば、行き先の頭の段の上下にも残る
        /// （エディタが余白を空けるためにスクロールしない）。畳んで隠れた行（0 段）には動かない
        #[test]
        fn keeping_the_margin_leaves_the_margin_when_some_line_can(
            start in 1usize..200,
            rows in prop::collection::vec(0usize..12, 1..60),
            head_hidden: bool,
            line in 0usize..300,
            margin in 0usize..5,
        ) {
            let total: usize = rows.iter().sum();
            prop_assume!(2 * margin < total);
            let visible = shown(start, &rows, head_hidden);
            let head = |target: usize| rows[..target - start].iter().sum::<usize>();
            let room = margin..=total - 1 - margin;
            // 行き先にできる行: 段があり、頭の隠れた一番上の行でない
            let top = *visible.lines().start();
            let landable = |target: usize| {
                (start..start + rows.len()).contains(&target)
                    && rows[target - start] > 0
                    && !(head_hidden && target == top)
            };
            prop_assume!((start..start + rows.len())
                .any(|candidate| landable(candidate) && room.contains(&head(candidate))));
            let kept = keep_margin(line, &visible, 999, margin);
            prop_assert!(landable(kept), "{line} → {kept}");
            prop_assert!(room.contains(&head(kept)), "{line} → {kept}（頭は {} 段目）", head(kept));
        }

        /// 回数を付けなければ、スクロールは少なくとも 1 行動く
        #[test]
        fn scrolling_without_a_count_moves_at_least_one_line(page in 0usize..500, half: bool) {
            prop_assert!(scroll_lines(half, page, None) >= 1);
        }
    }
}
