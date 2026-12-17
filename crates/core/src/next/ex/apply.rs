//! 読んだ Ex コマンドを当てる（[`apply`]。パターンを使わないもの）。
//!
//! どれも、ほかのコマンドと同じく `Step` を返すだけで、Vim と本文の型を書き換えない。当てたあとのカーソル・
//! レジスタ・知らせ・飛ぶ前の位置は、Neovim（`nvim --clean --headless`）と同じ。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::super::command::Joining;
use super::super::edit::join;
use super::super::mark::Mark;
use super::super::notice::Notice;
use super::super::register::{RegisterOne, RegisterSource, Removal};
use super::super::span::Span;
use super::super::state::{Mode, Vim};
use super::super::step::{Change, Effect, Failed, Place, Remember, Step};
use super::super::text::VimText;
use super::super::text::indent::{Shift, shift_line};
use super::{AppRequest, Duplicates, ExCommand, SortKey, SortOptions, SortOrder, Within};
use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::pattern::CaseSensitivity;
use crate::text::{Edit, RopeText};
use crate::user_text::UserText;

/// これより多くの行を変えたら知らせる（Neovim の 'report' の既定）
const REPORT: usize = 2;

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
        ExCommand::Join { lines, joining } => join_lines(vim, &lines, joining, &text, &mut step),
        ExCommand::Shift {
            lines,
            direction,
            times,
        } => shift(vim, &lines, direction, times, within, &text, &mut step),
        ExCommand::Move { lines, before } => {
            move_lines(vim, &lines, before, within, &text, &mut step);
        }
        ExCommand::Copy { lines, before } => {
            let column = vim.kept_column(&text);
            let copied = text.substring(text.lines_content(lines.start, lines.end - 1));
            let landed = before + lines.len() - 1;
            step.edit(
                &text,
                vec![added_lines(&text, before, &copied)],
                Place::Column {
                    line: landed,
                    column,
                },
            );
            step.column = Some(column);
            if typed && lines.len() > REPORT {
                step.notify(Notice::MoreLines(lines.len()));
            }
        }
        ExCommand::Sort(lines, options) => {
            let contents = lines.clone().map(|line| text.line_text(line)).collect();
            let sorted = sorted(contents, options);
            let removed = lines.len() - sorted.len();
            let range = text.lines_content(lines.start, lines.end - 1);
            step.edit(
                &text,
                vec![Edit::new(range, sorted.join("\n"))],
                Place::FirstNonBlank { line: lines.start },
            );
            step.column = None;
            if typed && removed > REPORT {
                step.notify(Notice::FewerLines(removed));
            }
        }
        ExCommand::Retab { lines, width } => {
            let tab_width = vim.settings.tab_width;
            let expanded: Vec<String> = lines
                .clone()
                .map(|line| expand_tabs(&text.line_text(line), tab_width))
                .collect();
            let range = text.lines_content(lines.start, lines.end - 1);
            // カーソルの行は動かさず、保っていた列へ（Neovim と同じ）
            let column = vim.kept_column(&text);
            let line = text.line(vim.cursor);
            step.edit(
                &text,
                vec![Edit::new(range, expanded.join("\n"))],
                Place::Column { line, column },
            );
            step.column = Some(column);
            if let Some(width) = width {
                step.effects
                    .push(Effect::App(AppRequest::SetTabWidth(width)));
            }
        }
        ExCommand::Undo => rewind(Change::Undo(1), &mut step),
        ExCommand::Redo => rewind(Change::Redo(1), &mut step),
        ExCommand::Registers(names) => step.notify(Notice::Registers(registers(vim, &names))),
        ExCommand::Marks => step.notify(Notice::Marks(marks(vim, &text))),
        ExCommand::App(request) => step.effects.push(Effect::App(request)),
        // 検索の強調・大文字小文字の設定・`:norm` は、まだ当てない（覚える所と、`:norm` のキーを当てる枠がまだない）
        ExCommand::NoHighlight | ExCommand::SetCase(..) | ExCommand::Normal { .. } => {
            step.result = Err(Failed);
        }
    }
    step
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
    // 消した行の数（終わりの空の行は数えない。`dd` と同じ）
    let removed = edits
        .iter()
        .map(|edit| text.substring(edit.range.clone()).matches('\n').count())
        .sum::<usize>()
        .min(text.last_line());
    step.edit(text, edits, Place::FirstNonBlank { line: first });
    step.column = None;
    if within == Within::Global {
        return;
    }
    if removed > REPORT {
        step.notify(Notice::FewerLines(removed));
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

/// 行 `first` から `last` までを消す編集（テキストが空なら何もしない）。改行で終わらない最後の行まで消すなら、
/// 前の行の改行も消す
fn removed_lines(text: &VimText<'_, RopeText>, first: usize, last: usize) -> Vec<Edit> {
    if text.is_empty() {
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

/// `:j` `:j!`: カーソルはつないだ行の最初の空白でない文字。つなぐ行がなければ（最後の行の `:j`）、その行の同じ
/// バイトの列へ動いて失敗する（Neovim と同じく、マクロはそこで止まる）
fn join_lines(
    vim: &Vim,
    lines: &Range<usize>,
    joining: Joining,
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
        step.result = Err(Failed);
        return;
    }
    let (joined, _) = join(
        text.line_text(first),
        (first + 1..=last).map(|line| text.line_text(line)),
        joining,
    );
    step.edit(
        text,
        vec![Edit::new(text.lines_content(first, last), joined)],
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

/// `:sort n`: 行の中の最初の整数（`-` がすぐ前にあれば負。数がなければ `None`。i64 に収まらなければ端の値）
fn first_number(line: &str) -> Option<i64> {
    let start = line.find(|ch: char| ch.is_ascii_digit())?;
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
    let file_name = vim.settings.file_name.clone().unwrap_or_default();
    let read_only = [('.', vim.memory.last_inserted.clone()), ('%', file_name)]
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
