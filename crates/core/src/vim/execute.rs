//! 打ち終えたコマンド（[`Command`]）を当てた結果を、値（[`Step`]）で返す（[`execute`]）。
//!
//! `execute` は Vim もテキストも書き換えない純粋な関数で、コマンドの種類ごとに振り分ける。ここには、カーソルを
//! 動かすだけのコマンド（動き・印・ジャンプリスト・スクロール）も置く。テキストを変えるコマンドは `operate`
//! （オペレータ）と `edit`（貼り付けと短い編集）、Visual は `visual`、テキストオブジェクトは `object`、打つモードに
//! 入るコマンドは `insert`、`.` とマクロは `repeat`、コマンドラインは `command_line`、検索は `search`、`&`
//! （`:&&` と同じ）は `ex` にある。

use super::command::{Command, CommandKind, Count, MarkName, Motion, PageSize, Scroll, TabMove};
use super::command_line;
use super::ex::{self, AppRequest, Overwrite, TabRequest};
use super::mark::Mark;
use super::motion::{Moved, Screen};
use super::notice::Notice;
use super::state::{Highlight, Vim};
use super::step::{Change, Effect, Failed, Place, Remember, Step};
use super::text::VimText;
use crate::layout::screen::VisibleLines;
use crate::pattern::Direction;
use crate::text::RopeText;

/// `command` を当てた結果。`vim` と `text` は読むだけ
pub(super) fn execute(vim: &Vim, command: Command, text: &RopeText, screen: Screen<'_>) -> Step {
    let text = VimText::new(text);
    let mut step = by_kind(vim, command, &text, screen);
    let size = vim.acted_size(command.kind, &text);
    step.remember.extend(size.map(Remember::Size));
    step
}

/// `command` の種類ごとの結果
fn by_kind(vim: &Vim, command: Command, text: &VimText<'_, RopeText>, screen: Screen<'_>) -> Step {
    let count = command.count;
    match command.kind {
        CommandKind::Move(motion) => vim.move_by(motion, count, text, screen),
        CommandKind::Operate(operation) => vim.operate(operation, command, text, screen),
        CommandKind::SelectObject(object) => vim.select_object(object, count, text),
        CommandKind::Put(put) => vim.put(put, command, text),
        CommandKind::ReplaceChar(ch) => vim.replace_char(ch, count, text),
        CommandKind::ToggleCaseChar => vim.toggle_case_char(count, text),
        CommandKind::Join(joining) => vim.join(joining, count, text),
        CommandKind::Increment(increment) => vim.increment(increment, count, text),
        CommandKind::BlankLines(direction) => vim.blank_lines(direction, count, text),
        CommandKind::Visual(kind) => match count {
            Some(count) if vim.visual().is_none() => vim.sized_visual(kind, count, text, screen),
            _ => vim.toggle_visual(kind, text),
        },
        CommandKind::Reselect => vim.reselect(text),
        CommandKind::SwapEnds(swap) => vim.swap_ends(swap, text),
        CommandKind::Undo | CommandKind::Redo => {
            let times = count.map_or(1, Count::get);
            Step {
                change: if command.kind == CommandKind::Undo {
                    Change::Undo(times)
                } else {
                    Change::Redo(times)
                },
                place: Place::Change,
                column: None,
                ..Step::stay(vim)
            }
        }
        CommandKind::SetMark(name) => vim.set_mark(name, text),
        CommandKind::Jump(direction) => vim.jump(direction, count, text),
        CommandKind::Scroll(scroll) => vim.scroll(scroll, count, text, screen),
        CommandKind::Tab(tab) => {
            let mut step = Step::stay(vim);
            step.leave_visual(vim, text);
            step.effects.extend(
                tab_requests(tab, count.map(Count::get))
                    .into_iter()
                    .map(|request| Effect::App(AppRequest::Tabs(request))),
            );
            step
        }
        // `ZZ` は `:x`、`ZQ` は `:q!` と同じ
        CommandKind::SaveAndClose => {
            asking(vim, Effect::App(AppRequest::Exit(Overwrite::Unforced)))
        }
        CommandKind::CloseWithoutSaving => asking(vim, Effect::App(AppRequest::Discard)),
        CommandKind::App(id) => asking(vim, Effect::RunApp(id)),
        CommandKind::CharacterCode | CommandKind::CharacterBytes => {
            let line_end = text.line_range(text.line(vim.cursor)).end;
            let character = if vim.cursor < line_end {
                text.substring(vim.cursor..text.next(vim.cursor))
            } else {
                String::new()
            };
            let notice = if command.kind == CommandKind::CharacterCode {
                Notice::CharacterCode(character.into())
            } else {
                Notice::CharacterBytes(character.into())
            };
            asking(vim, Effect::Notify(notice))
        }
        CommandKind::Insert(at) => vim.insert(at, command, text),
        CommandKind::BlockInsert(edge) => vim.block_insert(edge, command, text),
        CommandKind::OpenLine(direction) => vim.open_line(direction, command, text),
        CommandKind::ReplaceMode => vim.replace_mode(command),
        CommandKind::Repeat => vim.repeat(count),
        CommandKind::Record(name) => vim.record(name),
        CommandKind::StopRecording => vim.stop_recording(),
        CommandKind::Play(replay) => vim.play(replay, count, text),
        CommandKind::CommandLine(kind, _) => command_line::open(vim, command, kind, text),
        CommandKind::SearchSelection(direction) => vim.search_selection(direction, count, text),
        CommandKind::SelectMatch(direction) => vim.select_match(direction, count, text),
        CommandKind::NoHighlight => {
            let mut step = Step::stay(vim);
            step.remember.push(Remember::Highlight(Highlight::Hidden));
            step
        }
        CommandKind::RepeatSubstitute => {
            ex::repeat_substitution(vim, count.map_or(1, Count::get), text)
        }
    }
}

/// `Esc`: Visual モードを抜け、保ちたい列を捨てる（次の上下の動きはカーソルの列から。Neovim と同じ）。Normal
/// モードでは何もしない
pub(super) fn escape(vim: &Vim, text: &RopeText) -> Step {
    let mut step = Step::stay(vim);
    if vim.visual().is_some() {
        step.leave_visual(vim, &VimText::new(text));
        step.column = None;
    }
    step
}

/// タブを選ぶキーの頼み: `{N}gt` `{N}]B` `{N}[B` `{N}Ctrl-^` は N 番目のタブ、回数なしの `gt` は次のタブ、
/// `{N}gT` `{N}[b` は N 個前のタブ、`{N}]b` は N 個先のタブ（端で反対へ回る）、回数なしの `]B` は最後のタブ、
/// `[B` は最初のタブ、`Ctrl-^` は前に選んでいたタブ
#[must_use]
pub fn tab_requests(tab: TabMove, count: Option<usize>) -> Vec<TabRequest> {
    let times = count.unwrap_or(1);
    match (tab, count) {
        (
            TabMove::Neighbor(Direction::Forward) | TabMove::End(_) | TabMove::Alternate,
            Some(number),
        ) => vec![TabRequest::Go(number.saturating_sub(1))],
        (TabMove::Alternate, None) => vec![TabRequest::Alternate],
        (TabMove::Neighbor(Direction::Forward), None) => vec![TabRequest::Next],
        (TabMove::Neighbor(Direction::Backward) | TabMove::Cycle(Direction::Backward), _) => {
            vec![TabRequest::Previous; times]
        }
        (TabMove::Cycle(Direction::Forward), _) => vec![TabRequest::Next; times],
        (TabMove::End(Direction::Forward), None) => vec![TabRequest::Last],
        (TabMove::End(Direction::Backward), None) => vec![TabRequest::Go(0)],
    }
}

/// Shell に頼むだけで、ほかは変えない
fn asking(vim: &Vim, effect: Effect) -> Step {
    Step {
        effects: vec![effect],
        ..Step::stay(vim)
    }
}

impl Vim {
    /// `Move`: カーソル（Visual なら動く側の端）を動かす
    fn move_by(
        &self,
        motion: Motion,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
        screen: Screen<'_>,
    ) -> Step {
        let mut step = Step::stay(self);
        let moving = self.moving(text, screen, self.mover());
        let kept = moving.column;
        let moved = self
            .resolve(&moving, motion, count, &mut step.remember)
            .unwrap_or_else(|notice| {
                step.notify(notice);
                Moved::Failed
            });
        let (to, wanted) = match moved {
            Moved::To(reach) => (reach.to, reach.column),
            Moved::Partly { to, column } => {
                step.result = Err(Failed);
                (to, column)
            }
            Moved::Failed => {
                step.result = Err(Failed);
                return step;
            }
        };
        step.place = Place::At(to);
        step.column = wanted.kept(kept);
        if motion.is_jump() {
            step.remember.extend(self.jumped(text, self.cursor, to));
        }
        step
    }

    /// `m{a-z}` `m'`（`m<` `m>` `m^` は表が受け付けない）
    fn set_mark(&self, name: MarkName, text: &VimText<'_, RopeText>) -> Step {
        let mut step = Step::stay(self);
        let mark = Mark::at(text, self.cursor);
        match name {
            MarkName::Letter(letter) => step.remember.push(Remember::Mark(letter, mark)),
            MarkName::Context => step
                .remember
                .extend([Remember::Context(mark), Remember::Jump(mark)]),
            MarkName::LastSelection(_) | MarkName::LastInsert => {}
        }
        step
    }

    /// `Ctrl-O` `Ctrl-I`: ジャンプリストを回数分たどる。たどれなくても、詰めたジャンプリストは覚える。`''` は、
    /// 先端から戻って別の所に着いたときだけ今の位置にする。着いた位置の行が最後の行より後ろ（消えた行に寄せた
    /// 位置）なら、たどった所は進めたまま、動かずに失敗する（どれも Neovim と同じ）
    fn jump(
        &self,
        direction: Direction,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let here = Mark::at(text, self.cursor);
        let mut jumps = self.memory.jumps.clone();
        let from_tip = jumps.at_tip();
        let to = jumps.go(direction, count.map_or(1, Count::get), here);
        let mut step = Step::stay(self);
        step.remember.push(Remember::Jumps(jumps));
        let Some(to) = to else {
            step.result = Err(Failed);
            return step;
        };
        if to.line > text.last_line() {
            step.result = Err(Failed);
            step.notify(Notice::MarkPastTheEnd);
            return step;
        }
        let to = to.offset(text);
        // 着いた所が戻る前の位置なら覚えない（Neovim の `checkpcmark`）
        if from_tip && to != self.cursor {
            step.remember.push(Remember::Context(here));
        }
        step.place = Place::At(to);
        step.column = None;
        step
    }

    /// `Ctrl-E` `Ctrl-Y` `Ctrl-D` `Ctrl-U` `Ctrl-F` `Ctrl-B` `zt` `zz` `zb`
    fn scroll(
        &self,
        scroll: Scroll,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
        screen: Screen<'_>,
    ) -> Step {
        let mut step = Step::stay(self);
        let line = text.line(self.cursor);
        let last_line = text.last_line();
        let (lines, target_line) = match scroll {
            Scroll::CursorTo(position) => {
                step.effects.push(Effect::ScrollCursorTo(position));
                return step;
            }
            // 表示とカーソルを同じ行数だけ動かす
            Scroll::Page { size, direction } => {
                let lines = page_lines(size, screen.viewport.page_lines, count);
                let target = match direction {
                    Direction::Forward => (line + lines).min(last_line),
                    Direction::Backward => line.saturating_sub(lines),
                };
                if target == line {
                    return step;
                }
                (signed(lines, direction), target)
            }
            Scroll::Lines(direction) => {
                let times = count.map_or(1, Count::get);
                match scroll_lines(screen, line, last_line, times, direction) {
                    Scrolled::Unknown => {
                        step.effects
                            .push(Effect::ScrollLines(signed(times, direction)));
                        return step;
                    }
                    Scrolled::Not => return step,
                    Scrolled::By { lines, target } => (lines, target),
                }
            }
        };
        if target_line != line {
            let column = self.kept_column(text);
            step.column = Some(column);
            step.place =
                Place::At(text.display_offset(target_line, column, self.settings.tab_width));
        }
        step.effects.push(Effect::ScrollLines(lines));
        step
    }
}

/// `Ctrl-E` `Ctrl-Y` のスクロール
enum Scrolled {
    /// 見えている行を知らない（行数だけ頼む）
    Unknown,
    /// もう動けない
    Not,
    /// 表示を `lines` 行動かし、カーソルを `target` 行へ
    By { lines: isize, target: usize },
}

/// `Ctrl-E` `Ctrl-Y`: 表示だけを動かす。カーソルは、見える所（エディタが上下に残す行の内側）から外れるときだけ、
/// 内側の端の行へ動かす。最後の行が一番上に来たら、それより下へはスクロールしない
fn scroll_lines(
    screen: Screen<'_>,
    line: usize,
    last_line: usize,
    times: usize,
    direction: Direction,
) -> Scrolled {
    let Some(visible) = screen
        .viewport
        .visible_lines
        .as_ref()
        .map(VisibleLines::lines)
    else {
        return Scrolled::Unknown;
    };
    let (top, bottom) = (*visible.start(), *visible.end());
    let new_top = match direction {
        Direction::Forward => (top + times).min(last_line.max(top)),
        Direction::Backward => top.saturating_sub(times),
    };
    let moved = new_top.abs_diff(top);
    if moved == 0 {
        return Scrolled::Not;
    }
    let margin = screen.viewport.scroll_margin;
    let target = match direction {
        Direction::Forward => line.max((new_top + margin).min(last_line)),
        Direction::Backward => {
            let new_bottom = bottom.saturating_sub(moved);
            let highest = if new_bottom >= last_line {
                last_line
            } else {
                new_bottom.saturating_sub(margin)
            };
            line.min(highest.max(new_top))
        }
    };
    Scrolled::By {
        lines: signed(moved, direction),
        target,
    }
}

/// `Ctrl-D` `Ctrl-U`（半画面）と `Ctrl-F` `Ctrl-B`（1 画面）で動かす行数。`page` は 1 画面の行数。
/// 半画面は回数があればその行数、1 画面は上下 2 行を重ねて残した行数を回数倍する
fn page_lines(size: PageSize, page: usize, count: Option<Count>) -> usize {
    let page = page.max(2);
    match size {
        PageSize::Half => count.map_or((page / 2).max(1), Count::get),
        PageSize::Full => (page - 2).max(1) * count.map_or(1, Count::get),
    }
}

fn signed(lines: usize, direction: Direction) -> isize {
    let lines = isize::try_from(lines).unwrap_or(isize::MAX);
    match direction {
        Direction::Forward => lines,
        Direction::Backward => -lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_page_scrolls_half_a_page_or_the_count() {
        assert_eq!(page_lines(PageSize::Half, 30, None), 15);
        assert_eq!(page_lines(PageSize::Half, 30, Count::new(4)), 4);
        assert_eq!(page_lines(PageSize::Half, 0, None), 1);
    }

    #[test]
    fn full_page_keeps_two_lines_of_context_and_multiplies_by_the_count() {
        assert_eq!(page_lines(PageSize::Full, 30, None), 28);
        assert_eq!(page_lines(PageSize::Full, 30, Count::new(2)), 56);
        assert_eq!(page_lines(PageSize::Full, 1, None), 1);
    }
}
