//! 読んだ Ex コマンドを当てる（[`apply`]）。`:s` は `substitute.rs`、`:g` は `global.rs` にある。
//!
//! どれも、ほかのコマンドと同じく `Step` を返すだけで、Vim と本文の型を書き換えない。当てたあとのカーソル・
//! レジスタ・知らせ・飛ぶ前の位置は、Neovim（`nvim --clean --headless`）と同じ。`:norm` と `:g` は、行ごとに流す
//! 枠を返す。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::super::command::Joining;
use super::super::edit::{join, join_edit};
use super::super::mark::Mark;
use super::super::notice::Notice;
use super::super::register::{RegisterOne, RegisterSource, Removal};
use super::super::renumber::{OnRemoved, Renumbering};
use super::super::span::Span;
use super::super::state::{CaseOptions, CaseRule, Highlight, Mode, Vim};
use super::super::step::{
    Change, Effect, Failed, Feed, OnFail, Origin, Place, Queued, Remember, Rounds, Step,
};
use super::super::text::VimText;
use super::super::text::indent::{Shift, shift_line};
use super::global::global;
use super::substitute::{
    pattern, repeat_substitution as repeat, substitute, substitution, with_global_pattern,
};
use super::{
    Alone, AppRequest, CaseOption, Duplicates, ExCommand, Flags, SortKey, SortOptions, SortOrder,
    Toggle, Within,
};
use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::pattern::CaseSensitivity;
use crate::text::{Edit, RopeText};
use crate::user_text::UserText;

/// これより多くの行を変えたら知らせる（Neovim の 'report' の既定）
pub(super) const REPORT: usize = 2;

/// 一度にまとめて写す行の数（[`for_each_line`]）。テストでは小さくして、まとまりの境目を通す
#[cfg(not(test))]
const LINES_AT_ONCE: usize = 4096;
#[cfg(test)]
const LINES_AT_ONCE: usize = 3;

/// `command` を、今のテキスト `text` に当てる。`within` が [`Within::Global`] なら、行ごとの知らせを出さず、飛ぶ前の
/// 位置を覚えない。当てたあとは Normal モード
pub(in crate::next) fn apply(
    vim: &Vim,
    command: ExCommand,
    within: Within,
    text: &RopeText,
) -> Step {
    let text = VimText::new(text);
    let mut step = Step {
        mode: Mode::Normal,
        ..Step::stay(vim)
    };
    let typed = within == Within::Typed;
    match command {
        ExCommand::Nothing => {}
        ExCommand::Goto(line) => {
            let column = vim.kept_column(&text);
            step.place = Place::Column { line, column };
            step.column = Some(column);
        }
        ExCommand::Delete(lines) => delete(vim, &lines, within, &text, &mut step),
        ExCommand::Yank(lines) => {
            let span = Span::Lines {
                first: lines.start,
                last: lines.end - 1,
            };
            step.store(
                None,
                span.register(&text, vim.settings.tab_width),
                RegisterSource::Yank,
            );
            if typed && lines.len() > REPORT {
                step.notify(Notice::LinesYanked(lines.len()));
            }
        }
        ExCommand::Join {
            lines,
            joining,
            alone,
        } => join_lines(vim, &lines, joining, alone, &text, &mut step),
        ExCommand::Shift {
            lines,
            direction,
            times,
        } => shift(vim, &lines, direction, times, within, &text, &mut step),
        ExCommand::Move { lines, before } => {
            move_lines(vim, &lines, before, within, &text, &mut step);
        }
        ExCommand::Copy { lines, before } => {
            copy_lines(vim, &lines, before, within, &text, &mut step);
        }
        ExCommand::Sort(lines, options) => sort_lines(&lines, options, within, &text, &mut step),
        ExCommand::Retab { lines, width } => retab(vim, &lines, width, &text, &mut step),
        ExCommand::Undo => rewind(Change::Undo(1), &mut step),
        ExCommand::Redo => rewind(Change::Redo(1), &mut step),
        ExCommand::Registers(names) => step.notify(Notice::Registers(registers(vim, &names))),
        ExCommand::Marks => step.notify(Notice::Marks(marks(vim, &text))),
        ExCommand::App(request) => step.effects.push(Effect::App(request)),
        ExCommand::NoHighlight => step.remember.push(Remember::Highlight(Highlight::Hidden)),
        ExCommand::SetCase(option, toggle) => {
            step.remember
                .push(Remember::Case(set_case(vim.memory.case, option, toggle)));
        }
        ExCommand::Normal { lines, keys } => {
            // 回の頭で行頭へ動いても、上下に動くときに保つ列は、打つ前のまま（Neovim と同じ）
            step.column = Some(vim.kept_column(&text));
            step.feeds.push(Feed {
                items: keys.iter().map(|&key| Queued::Key(key)).collect(),
                rounds: lines.map_or(Rounds::Times(1), |lines| Rounds::Lines(lines.collect())),
                origin: Origin::Macro,
                on_fail: OnFail::SkipRound,
            });
        }
        ExCommand::Substitute { lines, what } => match substitution(vim, &what, &mut step) {
            Ok(what) => {
                substitute(vim, &lines, &what, within, &text, &mut step);
                step.remember.push(Remember::Substitution(what));
            }
            Err(Failed) => step.result = Err(Failed),
        },
        ExCommand::RepeatSubstitute { lines, flags } => {
            repeat(vim, &lines, flags, within, &text, &mut step);
        }
        ExCommand::Global {
            lines,
            pattern: source,
            matching,
            command,
        } => match pattern(vim, source.as_str(), CaseRule::Options, &mut step) {
            Ok(pattern) => {
                let mut remember = std::mem::take(&mut step.remember);
                // パターンは直前の置換のパターンにもなる（中のコマンドが置換すれば、それがあとで上書きする）
                if let Some(last) = &vim.memory.last_substitution {
                    let Ok(substitution) = with_global_pattern(vim, last, &pattern, &mut step)
                    else {
                        step.result = Err(Failed);
                        return step;
                    };
                    remember.push(Remember::Substitution(substitution));
                }
                step = global(vim, &lines, &pattern, matching, command, &text);
                step.remember.splice(0..0, remember);
            }
            Err(Failed) => step.result = Err(Failed),
        },
    }
    step
}

/// `:t`: 範囲の行を、`before` 行目の前に写す。カーソルは写した最後の行で、保っていた列へ
fn copy_lines(
    vim: &Vim,
    lines: &Range<usize>,
    before: usize,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let column = vim.kept_column(text);
    let copied = text.substring(text.lines_content(lines.start, lines.end - 1));
    let landed = before + lines.len() - 1;
    step.edit(
        text,
        vec![added_lines(text, before, &copied)],
        Place::Column {
            line: landed,
            column,
        },
    );
    step.column = Some(column);
    if within == Within::Typed && lines.len() > REPORT {
        step.notify(Notice::MoreLines(lines.len()));
    }
}

/// `:sort`: 範囲の行を並べ替える。カーソルは範囲の最初の行の最初の空白でない文字。範囲が 1 行なら、カーソルも
/// 動かさずに何もしない（Neovim と同じ）
fn sort_lines(
    lines: &Range<usize>,
    options: SortOptions,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    if lines.len() <= 1 {
        return;
    }
    let contents = lines.clone().map(|line| text.line_text(line)).collect();
    let sorted = sorted(contents, options);
    let removed = lines.len() - sorted.len();
    let range = text.lines_content(lines.start, lines.end - 1);
    step.edit(
        text,
        vec![Edit::new(range, sorted.join("\n"))],
        Place::FirstNonBlank { line: lines.start },
    );
    step.column = None;
    if within == Within::Typed && removed > REPORT {
        step.notify(Notice::FewerLines(removed));
    }
}

/// テキスト `text`（消す前）から行を `removed` 行消した知らせ。全部の行を消したら、行の数によらず行がないこと、
/// ほかは 3 行以上なら消した行の数（Neovim と同じ）。テキストが空（0 バイト）なら知らせない（Neovim は行のない
/// バッファでは何もしない）
pub(in crate::next) fn removed_notice(
    removed: usize,
    text: &VimText<'_, RopeText>,
) -> Option<Notice> {
    if text.is_empty() {
        None
    } else if removed > text.last_line() {
        Some(Notice::NoLinesInBuffer)
    } else {
        (removed > REPORT).then_some(Notice::FewerLines(removed))
    }
}

/// `:retab`: 範囲の行のタブを空白に直す（今のタブの幅で）。幅を書いたら、Shell にタブの幅を変えるよう頼む
fn retab(
    vim: &Vim,
    lines: &Range<usize>,
    width: Option<TabWidth>,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let tab_width = vim.settings.tab_width;
    let expanded: Vec<String> = lines
        .clone()
        .map(|line| expand_tabs(&text.line_text(line), tab_width))
        .collect();
    let range = text.lines_content(lines.start, lines.end - 1);
    // カーソルの行は動かさず、保っていた列へ（Neovim と同じ）
    let column = vim.kept_column(text);
    let line = text.line(vim.cursor);
    step.edit(
        text,
        vec![Edit::new(range, expanded.join("\n"))],
        Place::Column { line, column },
    );
    step.column = Some(column);
    if let Some(width) = width {
        step.effects
            .push(Effect::App(AppRequest::SetTabWidth(width)));
    }
}

/// Normal の `&`（`:&&` と同じ。回数があれば、カーソルの行から回数分の行）
pub(in crate::next) fn repeat_substitution(
    vim: &Vim,
    count: usize,
    text: &VimText<'_, RopeText>,
) -> Step {
    let mut step = Step {
        mode: Mode::Normal,
        ..Step::stay(vim)
    };
    let first = text.line(vim.cursor);
    let lines = first..first + count.max(1);
    if lines.end > text.last_line() + 1 {
        step.notify(Notice::InvalidRange);
        step.result = Err(Failed);
        return step;
    }
    repeat(vim, &lines, Flags::Kept, Within::Typed, text, &mut step);
    step
}

/// `:set ic` `:set noscs` `:set ic!` を当てた設定
fn set_case(case: CaseOptions, option: CaseOption, toggle: Toggle) -> CaseOptions {
    let toggled = |on: bool| match toggle {
        Toggle::On => true,
        Toggle::Off => false,
        Toggle::Flip => !on,
    };
    match option {
        CaseOption::IgnoreCase => CaseOptions {
            ignore_case: toggled(case.ignore_case),
            ..case
        },
        CaseOption::SmartCase => CaseOptions {
            smart_case: toggled(case.smart_case),
            ..case
        },
    }
}

/// 飛ぶ前の位置 `from`（編集の前のテキスト `text` の位置）を、編集 `edits` を当てたあとの位置で覚える `Remember`
/// （Neovim は、覚えてから編集で動かす）。`from` の行が消えたなら `''` には覚えず、ジャンプリストには消えた所の行で
/// 覚える。当てたあとの `from` を `stays` が当てたあとのカーソルと同じとみたら、ジャンプリストにだけ覚える
/// （Neovim の `setpcmark` と `checkpcmark`）
pub(super) fn followed_jumps(
    from: Mark,
    edits: &[Edit],
    text: &VimText<'_, RopeText>,
    stays: impl FnOnce(Mark) -> bool,
) -> Vec<Remember> {
    let renumbering = Renumbering::new(edits, text.source());
    let context = renumbering
        .mark(from, OnRemoved::Dropped)
        .filter(|mark| !stays(*mark));
    let jump = renumbering.mark(from, OnRemoved::Kept);
    context
        .map(Remember::Context)
        .into_iter()
        .chain(jump.map(Remember::Jump))
        .collect()
}

/// 範囲の行を前から順に、行の番号と頭の位置と中身（改行を含まない）で `visit` に渡す。1 行ずつ読むと（Rope では
/// 行ごとに木をたどる）、行の多いテキストの `:%s` で、それがいちばん重いので、[`LINES_AT_ONCE`] 行ずつまとめて
/// 写し、改行で切る
pub(super) fn for_each_line(
    text: &VimText<'_, RopeText>,
    lines: Range<usize>,
    mut visit: impl FnMut(usize, usize, &str),
) {
    let mut first = lines.start;
    while first < lines.end {
        let end = first.saturating_add(LINES_AT_ONCE).min(lines.end);
        let start = text.line_range(first).start;
        let block = text.substring(start..text.line_range(end - 1).end);
        let mut offset = start;
        for (line, content) in (first..end).zip(block.split('\n')) {
            visit(line, offset, content);
            offset += content.len() + 1;
        }
        first = end;
    }
}

/// `:u` `:red`: `u` `Ctrl-R` と同じく、カーソルは戻した・やり直した変更の頭
fn rewind(change: Change, step: &mut Step) {
    step.change = change;
    step.place = Place::Change;
    step.column = None;
}

/// `:d`: 行を消して `"1` と名前のないレジスタに入れる。カーソルは範囲の最初の行（消したあとのテキストの、
/// その行の最初の空白でない文字。範囲がテキストの終わりまでなら、残った最後の行）
fn delete(
    vim: &Vim,
    lines: &Range<usize>,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let (first, last) = (lines.start, lines.end - 1);
    let span = Span::Lines { first, last };
    let register = span.register(text, vim.settings.tab_width);
    let removal = Removal::of(register.kind, &register.text, RegisterOne::Lines);
    step.store(None, register, RegisterSource::Delete(removal));
    let edits = removed_lines(text, first, last);
    step.edit(text, edits, Place::FirstNonBlank { line: first });
    step.column = None;
    if within == Within::Global {
        return;
    }
    if let Some(notice) = removed_notice(lines.len(), text) {
        step.notify(notice);
    }
    // 飛ぶ前の位置は、消したあとのテキストの行で覚える。カーソルの行を消したなら、ジャンプリストにだけ範囲の
    // 最初の行で（Neovim は `''` を前のものに戻すが、ジャンプリストには残す）
    let from = Mark::at(text, vim.cursor);
    if lines.contains(&from.line) {
        step.remember.push(Remember::Jump(Mark {
            line: first,
            column: from.column,
        }));
        return;
    }
    let followed = Mark {
        line: if from.line > last {
            from.line - lines.len()
        } else {
            from.line
        },
        ..from
    };
    // 当てたあとのカーソルの行の、消す前の行（範囲の次の行。なければ前の行）
    let landed = if last < text.last_line() {
        last + 1
    } else {
        first.saturating_sub(1)
    };
    let landed_column = text.first_non_blank(landed) - text.line_range(landed).start;
    step.remember.extend(jumped(
        followed,
        (from.line, from.column) == (landed, landed_column),
    ));
}

/// 飛ぶ前の位置 `from` を覚える `Remember`。当てたあとのカーソルが `from` と同じなら（`stays`）、ジャンプリスト
/// にだけ覚える（Neovim の `setpcmark` と `checkpcmark`）
fn jumped(from: Mark, stays: bool) -> Vec<Remember> {
    if stays {
        vec![Remember::Jump(from)]
    } else {
        vec![Remember::Context(from), Remember::Jump(from)]
    }
}

/// 行 `first` から `last` までを消す編集。改行で終わらない最後の行まで消すなら、前の行の改行も消す。テキストが空の
/// 1 行だけなら何もしない（`dd` と同じ。Neovim の `del_lines` は空のバッファでは何もしない）
pub(super) fn removed_lines(text: &VimText<'_, RopeText>, first: usize, last: usize) -> Vec<Edit> {
    if text.last_line() == 0 && text.line_range(0).is_empty() {
        return Vec::new();
    }
    let start = text.line_range(first).start;
    let end = text.line_range_with_newline(last).end;
    let start = if end == text.line_range(last).end && start > 0 {
        start - 1
    } else {
        start
    };
    vec![Edit::new(start..end, "")]
}

/// 行 `before` の前（0 〜 行数）に `lines`（行の中身を改行でつないだもの。最後の改行は含まない）を足す編集
fn added_lines(text: &VimText<'_, RopeText>, before: usize, lines: &str) -> Edit {
    if before == 0 {
        return Edit::new(0..0, format!("{lines}\n"));
    }
    let above = text.line_range_with_newline(before - 1);
    if above.end > text.line_range(before - 1).end {
        Edit::new(above.end..above.end, format!("{lines}\n"))
    } else {
        // 改行で終わらない最後の行の後ろ
        Edit::new(above.end..above.end, format!("\n{lines}"))
    }
}

/// `:j` `:j!`: カーソルはつないだ行の最初の空白でない文字。つなぐ行がなければ、その行の同じバイトの列へ動く。
/// 最後の行の `:j` なら失敗する（[`Alone`]。Neovim と同じく、マクロはそこで止まる）
fn join_lines(
    vim: &Vim,
    lines: &Range<usize>,
    joining: Joining,
    alone: Alone,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let (first, last) = (lines.start, lines.end - 1);
    if last <= first {
        let column = vim.cursor - text.line_range(text.line(vim.cursor)).start;
        step.place = Place::Bytes {
            line: first,
            column,
        };
        if alone == Alone::Fails {
            step.result = Err(Failed);
        }
        return;
    }
    let (joined, _) = join(
        text.line_text(first),
        (first + 1..=last).map(|line| text.line_text(line)),
        joining,
    );
    step.edit(
        text,
        vec![join_edit(text, first, last, joined)],
        Place::FirstNonBlank { line: first },
    );
    step.column = None;
}

/// `:>` `:<`: 範囲の行の字下げを、字下げの幅の `times` 回分ずらす。カーソルは範囲の最後の行で、列は Neovim と
/// 同じく、最初の行の保っていた列から始めて、字下げを変えた行ごとにその字下げの後ろ（空の行なら行頭）へ置き
/// 直したもの（バイトの列のまま次の行へ持ち越す）
fn shift(
    vim: &Vim,
    lines: &Range<usize>,
    direction: Shift,
    times: usize,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let (first, last) = (lines.start, lines.end - 1);
    let width = vim.settings.shift_width;
    let start = text.line_range(first).start;
    let mut column =
        text.display_offset(first, vim.kept_column(text), vim.settings.tab_width) - start;
    let mut shifted = Vec::with_capacity(lines.len());
    for line in first..=last {
        let content = text.line_text(line);
        let changed = (0..times).fold(content.clone(), |content, _| {
            shift_line(&content, direction, width)
        });
        if content.is_empty() {
            column = 0;
        } else if changed != content {
            column = changed.len() - changed.trim_start_matches([' ', '\t']).len();
        }
        shifted.push(changed);
    }
    let landed = settled_column(shifted.last().map_or("", String::as_str), column);
    step.edit(
        text,
        vec![Edit::new(
            text.lines_content(first, last),
            shifted.join("\n"),
        )],
        Place::Bytes { line: last, column },
    );
    step.column = None;
    if within == Within::Global {
        return;
    }
    if lines.len() > REPORT {
        step.notify(Notice::LinesShifted {
            lines: lines.len(),
            direction,
            times,
        });
    }
    // 行は動かないので、飛ぶ前の位置は当てる前と同じ
    let from = Mark::at(text, vim.cursor);
    step.remember
        .extend(jumped(from, (from.line, from.column) == (last, landed)));
}

/// 行 `content` のバイトの列 `column` を、Normal モードでカーソルを置ける所へ寄せた列（その文字の頭。行末より
/// 後ろなら最後の文字の頭）
fn settled_column(content: &str, column: usize) -> usize {
    content
        .grapheme_indices(true)
        .map(|(at, _)| at)
        .take_while(|&at| at <= column)
        .last()
        .unwrap_or(0)
}

/// `:m`: 移す先に足す編集と、元の行を消す編集の 2 つ（どれも当てる前の座標）。カーソルは移した最後の行の、保って
/// いた列。移す先が今の所と同じなら（`:m.` `:m-2`）テキストを変えず、カーソルだけをそこへ動かす（Neovim と同じ）
fn move_lines(
    vim: &Vim,
    lines: &Range<usize>,
    before: usize,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let column = vim.kept_column(text);
    let count = lines.len();
    let landed = if before <= lines.start {
        before + count - 1
    } else {
        before - 1
    };
    step.place = Place::Column {
        line: landed,
        column,
    };
    step.column = Some(column);
    if before == lines.start || before == lines.end {
        return;
    }
    let moved = text.substring(text.lines_content(lines.start, lines.end - 1));
    // 足す所と消す範囲の頭が同じになる（空の行の後ろの、改行で終わらない最後の行を上へ移す）ときは、消してから
    // 足す（同じ頭の編集は並べた順に当たる）
    let mut edits = removed_lines(text, lines.start, lines.end - 1);
    edits.push(added_lines(text, before, &moved));
    let place = step.place;
    step.edit(text, edits, place);
    if within == Within::Typed && count > REPORT {
        step.notify(Notice::LinesMoved(count));
    }
}

/// `:sort` で並べた行
fn sorted(mut lines: Vec<String>, options: SortOptions) -> Vec<String> {
    let folded = |line: &str| match options.case {
        CaseSensitivity::Insensitive => line.to_lowercase(),
        CaseSensitivity::Sensitive => line.to_string(),
    };
    // どれも安定に並べるので、同じ値の行は元の順
    match options.key {
        SortKey::Text => lines.sort_by_cached_key(|line| folded(line)),
        // 数のない行は前へ
        SortKey::Number => lines.sort_by_cached_key(|line| first_number(line)),
    }
    if options.order == SortOrder::Descending {
        lines.reverse();
    }
    if options.duplicates == Duplicates::Removed {
        // 並べたあとで、残した前の行と同じ行を除く（数で並べても、比べるのは行の文字列。Neovim と同じ）
        lines.dedup_by(|line, kept| folded(line) == folded(kept));
    }
    lines
}

/// `:sort n`: 行の中の最初の整数（`-` がすぐ前にあれば負。数がなければ `None`。i64 に収まらなければ端の値）。
/// 数字のない行でも、行末が `-` なら 0（Neovim と同じ。`-` を数の頭として読む）
fn first_number(line: &str) -> Option<i64> {
    let Some(start) = line.find(|ch: char| ch.is_ascii_digit()) else {
        return line.ends_with('-').then_some(0);
    };
    let digits = &line[start..];
    let end = digits
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(digits.len());
    let negative = line[..start].ends_with('-');
    let magnitude: i64 = digits[..end].parse().unwrap_or(i64::MAX);
    Some(if negative { -magnitude } else { magnitude })
}

/// タブを、次のタブの位置までの空白に直す（列は見た目の幅で数える）
fn expand_tabs(line: &str, tab_width: TabWidth) -> String {
    let mut expanded = String::with_capacity(line.len());
    let mut column = 0;
    for grapheme in line.graphemes(true) {
        let width = grapheme_cells(grapheme, column, tab_width);
        if grapheme == "\t" {
            expanded.extend(std::iter::repeat_n(' ', width));
        } else {
            expanded.push_str(grapheme);
        }
        column += width;
    }
    expanded
}

/// `:reg` に並べるレジスタ（`names` が空でなければ、そこに書いた名前だけ）: `"` `0` `1`〜`9` `a`〜`z` `-` `+` と、
/// 読むだけのレジスタ `.` `%`
fn registers(vim: &Vim, names: &UserText) -> Vec<(char, UserText)> {
    let wanted = |key: char| names.is_empty() || names.contains(key);
    let stored = ['"', '0']
        .into_iter()
        .chain('1'..='9')
        .chain('a'..='z')
        .chain(['-', '+'])
        .filter_map(|key| Some((key, vim.register(key)?.text.clone())));
    let memory = &vim.memory;
    let file_name = vim.settings.file_name.clone().unwrap_or_default();
    let last_ex = memory
        .last_ex
        .as_ref()
        .map_or_default(|input| input.as_str().to_string());
    let last_search = memory
        .last_search
        .as_ref()
        .map_or_default(|last| last.pattern.source().to_string());
    // Neovim と同じ順（`.` `:` `%` `/`）
    let read_only = [
        ('.', memory.last_inserted.clone()),
        (':', last_ex),
        ('%', file_name),
        ('/', last_search),
    ]
    .into_iter()
    .filter(|(_, text)| !text.is_empty());
    stored
        .chain(read_only)
        .filter(|(key, _)| wanted(*key))
        .map(|(key, text)| (key, text.into()))
        .collect()
}

/// `:marks` に並べる印: `'` と `a`〜`z`（行がテキストの中にあるもの）。行は 1 始まりで、その行の前後の空白を
/// 除いた中身を添える
fn marks(vim: &Vim, text: &VimText<'_, RopeText>) -> Vec<(char, usize, usize, UserText)> {
    let marks = &vim.memory.marks;
    let letters = ('a'..='z').filter_map(|letter| Some((letter, marks.letter(letter)?)));
    marks
        .context()
        .map(|mark| ('\'', mark))
        .into_iter()
        .chain(letters)
        .filter(|(_, mark)| mark.line <= text.last_line())
        .map(|(name, mark)| {
            let content = text.line_text(mark.line).trim().into();
            (name, mark.line + 1, mark.column, content)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn options(
        order: SortOrder,
        key: SortKey,
        case: CaseSensitivity,
        duplicates: Duplicates,
    ) -> SortOptions {
        SortOptions {
            order,
            key,
            case,
            duplicates,
        }
    }

    fn strings(lines: &[&str]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn first_number_reads_the_first_integer_with_its_minus_sign() {
        assert_eq!(first_number("x-3"), Some(-3));
        assert_eq!(first_number("x1.5"), Some(1));
        assert_eq!(first_number("a 10 20"), Some(10));
        assert_eq!(first_number("none"), None);
        assert_eq!(first_number("99999999999999999999"), Some(i64::MAX));
    }

    #[test]
    fn first_number_reads_a_minus_sign_at_the_line_end_as_zero() {
        assert_eq!(first_number("a-"), Some(0));
        assert_eq!(first_number("a- x"), None);
    }

    #[test]
    fn numeric_sort_puts_lines_without_numbers_first_and_keeps_equal_numbers_in_order() {
        let numeric = options(
            SortOrder::Ascending,
            SortKey::Number,
            CaseSensitivity::Sensitive,
            Duplicates::Kept,
        );
        assert_eq!(
            sorted(strings(&["x1.5", "x1.2", "y", "x-3", "b1", "a1"]), numeric),
            strings(&["y", "x-3", "x1.5", "x1.2", "b1", "a1"])
        );
    }

    #[test]
    fn unique_numeric_sort_removes_only_adjacent_equal_lines() {
        let numeric = options(
            SortOrder::Ascending,
            SortKey::Number,
            CaseSensitivity::Sensitive,
            Duplicates::Removed,
        );
        assert_eq!(
            sorted(strings(&["a1", "b1", "a1"]), numeric),
            strings(&["a1", "b1", "a1"])
        );
    }

    #[test]
    fn unique_sort_ignoring_case_keeps_the_first_of_equal_lines() {
        let ignoring = options(
            SortOrder::Ascending,
            SortKey::Text,
            CaseSensitivity::Insensitive,
            Duplicates::Removed,
        );
        assert_eq!(
            sorted(strings(&["b", "a", "b", "a", "B"]), ignoring),
            strings(&["a", "b"])
        );
    }

    #[test]
    fn expand_tabs_fills_to_the_next_tab_stop() {
        let width = TabWidth::DEFAULT;
        assert_eq!(expand_tabs("\tx", width), "    x");
        assert_eq!(expand_tabs("b\t c", width), "b    c");
        assert_eq!(expand_tabs("  \tx", width), "    x");
        // 幅 2 の文字のあとは、見た目の列で数える
        assert_eq!(expand_tabs("あ\tx", width), "あ  x");
    }

    proptest! {
        /// 並べ直しても、もう 1 度並べると変わらない（逆順は、同じ値の行の順が入れ替わるので除く）
        #[test]
        fn sorting_is_idempotent(
            lines in proptest::collection::vec("[aAb1-]{0,4}", 0..8),
            numeric in any::<bool>(),
            ignoring in any::<bool>(),
            unique in any::<bool>(),
        ) {
            let options = options(
                SortOrder::Ascending,
                if numeric { SortKey::Number } else { SortKey::Text },
                if ignoring { CaseSensitivity::Insensitive } else { CaseSensitivity::Sensitive },
                if unique { Duplicates::Removed } else { Duplicates::Kept },
            );
            let once = sorted(lines, options);
            prop_assert_eq!(sorted(once.clone(), options), once);
        }

        #[test]
        fn expanded_lines_have_no_tabs(line in "[\ta-cあ ]{0,12}", width in 1usize..=16) {
            let width = TabWidth::new(width).unwrap_or_default();
            prop_assert!(!expand_tabs(&line, width).contains('\t'));
        }
    }
}
