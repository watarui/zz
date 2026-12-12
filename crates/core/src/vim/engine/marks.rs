//! 印（`m{a-z}` で付け、`'a` `` `a `` で飛ぶ。`:marks` で一覧）と、ジャンプリスト（`Ctrl-O` `Ctrl-I`）
//!
//! `'<` `'>` は直前の Visual モードの選択の始まり・終わり（選択から決める。`m<` では付けられない）。
//! `'^` は最後に Insert モードを抜けた位置（`gi` もここから入力を始める）。
//! 印は行番号と行頭からのバイト数で覚える（テキストを編集しても動かさない）。
//!
//! 飛ぶ移動（`G` `gg` `%` `{` `}` `(` `)` `H` `M` `L`、検索、印へ、括弧・タグ・文のテキストオブジェクト、Ex の `:s` `:&`
//! `:g` `:d` `:>` `:<`）の前の位置は、印 `'` に覚えて `''`（またはバッククォートを 2 つ）で戻り、ジャンプリスト
//! （[`crate::vim::jumplist`]）にも足して `Ctrl-O` `Ctrl-I` でたどる（どちらも Neovim の `setpcmark` と同じ所。
//! `:10` は飛ぶ移動ではない）。
//! ジャンプリストの位置も、印と同じく編集で動かさない。

use std::ops::Range;

use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::effect::{Notice, VimEffect};
use crate::vim::jumplist::KeptJumps;
use crate::vim::keymap::Motion;
use crate::vim::state::{Mark, MarkJump, Mode, Visual, VisualKind};

use super::Step;

/// 飛ぶ前の位置の印の名前
const CONTEXT_MARK: char = '\'';

/// 最後に Insert モードを抜けた位置の印の名前（`gi` で戻る）
const INSERT_MARK: char = '^';

/// バッククォートの印は `'` と同じ印（どちらで戻っても同じ位置）
const fn context_mark(name: char) -> char {
    if name == '`' { CONTEXT_MARK } else { name }
}

/// 行の `column` バイト目に一番近い、それより前の文字の頭。行が短くなっていれば行末
fn char_start_at_or_before(content: &str, column: usize) -> usize {
    let mut column = column.min(content.len());
    while !content.is_char_boundary(column) {
        column -= 1;
    }
    column
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `m{char}`: カーソルの位置に印を付ける（`a`〜`z` と、飛ぶ前の位置の `'` `` ` ``）。`m'` はジャンプリストにも
    /// 足す（Neovim は `setpcmark` で付ける）
    pub(super) fn set_mark(&mut self, name: char) {
        let name = context_mark(name);
        if !(name.is_ascii_lowercase() || name == CONTEXT_MARK) {
            return;
        }
        let cursor = self.cursor();
        if name == CONTEXT_MARK {
            self.record_jumps(&[cursor]);
        }
        self.put_mark(name, cursor);
    }

    fn put_mark(&mut self, name: char, at: usize) {
        let mark = self.mark_at(at);
        self.vim.memory.marks.insert(name, mark);
    }

    /// Insert モードを抜けた位置を覚える（`gi` でそこから入力を始める）
    pub(super) fn remember_insert(&mut self, at: usize) {
        self.put_mark(INSERT_MARK, at);
    }

    /// 最後に Insert モードを抜けた位置（行が短くなっていれば行末）
    pub(super) fn last_insert_position(&self) -> Option<usize> {
        self.mark_position(INSERT_MARK, MarkJump::Exact)
    }

    /// `:g/pattern/norm` の始める前の位置 `from` を飛ぶ前の位置として覚える: ジャンプリストに足し、`''` にする（Neovim の
    /// `setpcmark`）。キーのあとのカーソルは Shell がキーを押してから決まるので、ここでは比べない（[`Self::settle_jumps`] の
    /// `checkpcmark` をしない）。
    ///
    /// 返すのは、Shell がキーを押し終えたら戻す `''` とジャンプリスト。覚える前の `''` を決めていないものとして持ち、
    /// 最初の行の最初のコマンドを打ち終えたときのカーソルで決める（[`KeptJumps::settle`]）
    pub(super) fn remember_global_jump(&mut self, from: usize) -> KeptJumps {
        let previous = self.vim.memory.marks.get(&CONTEXT_MARK).copied();
        self.record_jumps(&[from]);
        self.put_mark(CONTEXT_MARK, from);
        let mut kept = self.vim.kept_jumps();
        kept.previous_context = previous;
        kept
    }

    /// 1 つのコマンドの中で飛ぶ前の位置として覚えた位置（`jumps`。古い順で、このコマンドを始める前のテキストの
    /// 位置）を、ジャンプリストに足し、コマンドのあとの `''` を決める（[`Self::settle_context_mark`]）。
    /// Neovim の `setpcmark` を順に呼び、最後に `checkpcmark` するのと同じ
    pub(super) fn settle_jumps(&mut self, jumps: &[usize], since: usize) {
        self.record_jumps(jumps);
        self.settle_context_mark(jumps, since);
    }

    /// `:d`（`lines` を消した）のあとで、始める前の位置 `from` を飛ぶ前の位置として覚える。`from` の行を消したなら
    /// ジャンプリストにだけ足す（Neovim は消えた行の `''` を消して前のものに戻すが、ジャンプリストには残す）
    pub(super) fn remember_ex_jump(&mut self, from: usize, since: usize, lines: &Range<usize>) {
        if lines.contains(&self.text.line(from)) {
            self.record_jumps(&[from]);
        } else {
            self.settle_jumps(&[from], since);
        }
    }

    /// 元に戻す・やり直す前のカーソル `from` を飛ぶ前の位置として覚える: ジャンプリストに足し、`''` にする（Neovim は
    /// 戻す段ごとに `setpcmark` し、戻したカーソルが `''` と同じなら `checkpcmark` で前の `''` に戻す）。戻したカーソルは
    /// エディタが置くので、`''` を決めるのは、置いたと知らせを受けたとき（打つモードなら次の Normal モードのキー。
    /// [`Self::settle_jump_after_insert`]）。回数があっても、覚えるのは最初の段の前のカーソルだけ（あとの段の前の
    /// カーソルは、エディタが戻すまで分からない）
    pub(super) fn remember_rewind_jump(&mut self, from: usize) {
        let previous = self.vim.memory.marks.get(&CONTEXT_MARK).copied();
        self.record_jumps(&[from]);
        self.put_mark(CONTEXT_MARK, from);
        self.vim.memory.previous_context = previous;
    }

    /// Ex コマンドを始めたときのカーソル（`:` を開く前の位置。[`Self::restore_cursor`] が戻した所）。
    /// Normal モードの `&` など、`:` で確定したのでなければ今のカーソル
    pub(super) fn ex_cursor(&self) -> usize {
        self.ex_origin.unwrap_or_else(|| self.cursor())
    }

    /// 飛ぶ前の位置をジャンプリストにだけ足す（`''` は変えない）。行単位の `d` `c` で飛ぶ前の行ごと消すときにも
    /// 使う（Neovim は `''` を前のものに戻すが、ジャンプリストには残す）
    pub(super) fn record_jumps(&mut self, jumps: &[usize]) {
        for &at in jumps {
            let place = self.mark_at(at);
            self.vim.memory.jumps.push(place);
        }
    }

    /// `jumps`（[`Self::settle_jumps`]）から、コマンドのあとの `''` を決める（Neovim の `checkpcmark`）。
    /// 最後に覚えた位置がコマンドのあとのカーソル（`self.out` の `since` から後ろの依頼を当てたあと）と同じなら、
    /// 1 つ前に覚えた位置（なければ前の `''`）にする。前の `''` もなければ、最後に覚えた位置のまま。
    /// `c` で Insert モードに入ったなら、比べるのは Insert モードを抜けてから（[`Self::settle_jump_after_insert`]）
    fn settle_context_mark(&mut self, jumps: &[usize], since: usize) {
        let Some((&last, earlier)) = jumps.split_last() else {
            return;
        };
        let last = self.mark_at(last);
        let previous = earlier
            .last()
            .map(|&at| self.mark_at(at))
            .or_else(|| self.vim.memory.marks.get(&CONTEXT_MARK).copied());
        if matches!(self.vim.mode, Mode::Insert(_)) {
            self.vim.memory.marks.insert(CONTEXT_MARK, last);
            self.vim.memory.previous_context = previous;
            return;
        }
        let settled = match previous {
            Some(previous) if self.cursor_after(since) == Some(last) => previous,
            _ => last,
        };
        self.vim.memory.marks.insert(CONTEXT_MARK, settled);
    }

    /// `c)` `cas` などの Insert モードを抜けたあとの最初の Normal / Visual モードのキーで、[`Self::settle_context_mark`] が
    /// 後回しにした `''` を決める（抜けたあとのカーソルが `''` と同じなら、1 つ前の `''` に戻す。
    /// [`crate::vim::Vim::settle_jump`]）。元に戻す・やり直すのあと、エディタが戻したカーソルを置いたと知らせたときも、
    /// 同じように決める（[`Self::remember_rewind_jump`]）
    pub(super) fn settle_jump_after_insert(&mut self) {
        let cursor = self.cursor();
        self.vim.settle_jump(self.view.text, cursor);
    }

    /// 位置の行と、行頭からのバイト数
    fn mark_at(&self, at: usize) -> Mark {
        let line = self.text.line(at);
        Mark {
            line,
            column: at - self.text.line_range(line).start,
        }
    }

    /// `self.out` の `since` から後ろの依頼を当てたあとのカーソルの行と列。置き換えが 2 つ以上あれば `None`
    /// （オペレータの置き換えは 1 つだけ）
    fn cursor_after(&self, since: usize) -> Option<Mark> {
        if let Some(visual) = self.vim.mode.visual() {
            return Some(self.mark_at(visual.head));
        }
        let effects = self.out.get(since..).unwrap_or_default();
        let target = effects
            .iter()
            .rev()
            .find_map(|effect| match effect {
                VimEffect::MoveCursor(target) => Some(*target),
                _ => None,
            })
            .unwrap_or_else(|| self.cursor());
        let mut replaced = effects.iter().filter_map(|effect| match effect {
            VimEffect::Replace { range, text, .. } => Some((range, text)),
            _ => None,
        });
        match (replaced.next(), replaced.next()) {
            (None, _) => Some(self.mark_at(target)),
            (Some((range, text)), None) => Some(self.after(range.clone(), text, |after| {
                let line = after.line(target);
                Mark {
                    line,
                    column: target - after.line_range(line).start,
                }
            })),
            (Some(_), Some(_)) => None,
        }
    }

    /// `'a` `` `a ``。印がなければ知らせる（E20）。オペレータのあとならその範囲に当てる
    /// （`d'a` は行単位、`` d`a `` は文字単位。Vim と同じ）
    pub(super) fn jump_to_mark(&mut self, mark: char, jump: MarkJump) {
        let mark = context_mark(mark);
        if self.mark_position(mark, jump).is_none() {
            self.notify(Notice::MarkNotSet);
            self.clear_pending();
            return;
        }
        self.apply_motion(Motion::Mark { name: mark, jump }, None);
    }

    /// 印の位置。`'a` はその行の最初の空白でない文字、`` `a `` は付けた位置（[`Self::place_position`]）
    pub(super) fn mark_position(&self, mark: char, jump: MarkJump) -> Option<usize> {
        let place = match mark {
            '<' | '>' => self.visual_mark(mark == '<')?,
            _ => self.vim.memory.marks.get(&mark).copied()?,
        };
        Some(match jump {
            MarkJump::Line => self
                .text
                .first_non_blank(place.line.min(self.text.last_line())),
            MarkJump::Exact => self.place_position(place),
        })
    }

    /// 覚えた行と列の位置。行がなくなっていれば最後の行、行が短くなっていれば行末（列は文字の頭に丸める）
    fn place_position(&self, Mark { line, column }: Mark) -> usize {
        let line = line.min(self.text.last_line());
        let content = self.text.line_text(line);
        self.text.line_range(line).start + char_start_at_or_before(&content, column)
    }

    /// `Ctrl-O`（`Backward`）`Ctrl-I`（`Forward`）: ジャンプリストを回数分たどり、その位置へ動く（Neovim の
    /// `nv_pcmark`）。たどれなければ何もしない（失敗。マクロは止まる）。行き先は `` `a `` と同じく覚えた位置
    /// （行が短くなっていれば最後の文字）で、上下に動くときの列は着いた所の列にする。飛ぶ移動ではないので `''` は
    /// 変えないが、先端から戻るときは今の位置をジャンプリストに覚えるので、`''` もそこにする（Neovim の `setpcmark`）
    pub(super) fn go_through_jumps(&mut self, direction: Direction) {
        let count = self.take_count();
        let since = self.out.len();
        let cursor = self.cursor();
        let went = self
            .vim
            .memory
            .jumps
            .go(direction, count, self.mark_at(cursor));
        match went.to {
            Some(place) => {
                let target = self.text.clamp_normal(self.place_position(place));
                self.vim.memory.desired_column = None;
                self.move_cursor(target);
            }
            None => self.vim.failed = true,
        }
        if went.remembered {
            self.settle_context_mark(&[cursor], since);
        }
    }

    /// `'<` `'>`: 直前の Visual モードの選択（`gv` で選び直すもの）の始まり・終わり。行単位なら、始まりは行頭、
    /// 終わりは行末（Neovim の `getmark` と同じ）
    fn visual_mark(&self, start: bool) -> Option<Mark> {
        let Visual { kind, anchor, head } = self.vim.memory.last_visual?.selection;
        let at = if start {
            anchor.min(head)
        } else {
            anchor.max(head)
        };
        let mut mark = self.mark_at(at.min(self.text.len()));
        if kind == VisualKind::Line {
            mark.column = if start { 0 } else { usize::MAX };
        }
        Some(mark)
    }

    /// `:marks`: テキストの中にある印を、行番号（1 始まり）と行の中身を添えて知らせる
    pub(super) fn list_marks(&mut self) {
        let last = self.text.last_line();
        let marks = self
            .vim
            .memory
            .marks
            .iter()
            .filter(|(_, mark)| mark.line <= last)
            .map(|(name, mark)| {
                let text = self.text.line_text(mark.line).trim().into();
                (*name, mark.line + 1, mark.column, text)
            })
            .collect();
        self.notify(Notice::Marks(marks));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn mark_column_moves_back_to_the_start_of_a_character() {
        // 「あ」は 3 バイト
        assert_eq!(char_start_at_or_before("aあb", 2), 1);
        assert_eq!(char_start_at_or_before("aあb", 4), 4);
        assert_eq!(char_start_at_or_before("ab", 10), 2);
    }

    proptest! {
        /// 返す位置は文字の頭で、元の位置と行末を越えない
        #[test]
        fn mark_column_is_a_char_boundary_not_after_the_column(
            content in "[aあ😀]{0,8}",
            column in 0usize..40,
        ) {
            let at = char_start_at_or_before(&content, column);
            prop_assert!(content.is_char_boundary(at));
            prop_assert!(at <= column.min(content.len()));
        }
    }
}
