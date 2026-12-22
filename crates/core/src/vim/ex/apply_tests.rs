//! 当てる関数（[`super::apply()`]）のテスト。どれも、読む関数で読んだコマンドを当てる関数で `Step` にし、テスト用の
//! `Vim::apply` で当てて確かめる。期待値は Neovim（`nvim --clean --headless`、`shiftwidth=4 tabstop=4
//! expandtab`）で確かめたもの

use super::super::harness::Harness;
use super::super::machine::{Outcome, Taken};
use super::super::mark::Mark;
use super::super::state::{CaseOptions, Highlight};
use super::super::step::{Change, Effect, Feed, OnFail, Origin, Queued, Remember, Rounds};
use super::super::text::VimText;
use super::*;
use crate::text::RopeText;

/// `harness` のカーソルと印と直前の選択で `input` を読み、`within` で当てる。知らせと頼みごとは `harness` にためる
fn run_within(harness: &mut Harness, input: &str, within: Within) {
    let text = harness.buffer.text().clone();
    let lines = VimText::new(&text);
    let selected = harness.vim.memory.last_visual.as_ref().map(|last| {
        let (anchor, head) = (last.anchor.line, last.head.line);
        anchor.min(head)..anchor.max(head) + 1
    });
    let scene = Scene {
        current: lines.line(harness.vim.cursor),
        last: lines.last_line(),
        marks: &harness.vim.memory.marks,
        selected,
    };
    let command = match parse(input, &scene) {
        Ok(command) => command,
        Err(notice) => {
            harness.messages.push(notice.to_string());
            harness.last = Taken::Failed;
            return;
        }
    };
    let step = apply(&harness.vim, command, within, &text);
    let Outcome { taken, effects } = harness.vim.apply(step, &mut harness.buffer);
    // キーで当てたときと同じく（`Vim::press` の最後）、Normal モードでカーソルを置ける所へ寄せる
    let text = VimText::new(harness.buffer.text());
    harness.vim.cursor = text.char_start(text.clamp_normal(harness.vim.cursor.min(text.len())));
    harness.last = taken;
    for effect in effects {
        match effect {
            Effect::Notify(notice) => harness.messages.push(notice.to_string()),
            other => harness.effects.push(other),
        }
    }
}

/// `marked` のテキストで、`setup` のキーを押してから `:input` を打つ
fn ex_after(marked: &str, setup: &str, input: &str) -> Harness {
    let mut harness = Harness::new(marked);
    harness.keys(setup);
    run_within(&mut harness, input, Within::Typed);
    harness
}

fn ex(marked: &str, input: &str) -> Harness {
    ex_after(marked, "", input)
}

/// 1 つの例から 1 つの `#[test]` を作る: `before` で `:input` を打つと、テキストとカーソルが `after` になる
macro_rules! applies {
    ($($name:ident: $before:literal, $input:literal => $after:literal;)*) => {
        $(
            #[test]
            fn $name() {
                assert_eq!(ex($before, $input).marked(), $after, ":{}", $input);
            }
        )*
    };
}

// 行へ動く

applies! {
    goto_keeps_the_wanted_column: "abc|d\nx\nyyyy", "3" => "abcd\nx\nyyy|y";
    goto_beyond_the_last_line_goes_to_the_last: "a|b\nc", "9" => "ab\n|c";
    goto_line_zero_goes_to_the_first: "a\nb|c", "0" => "|a\nbc";
    goto_the_first_line: "a\nb|c", "1" => "|a\nbc";
}

#[test]
fn goto_keeps_the_wanted_column_for_the_next_motion() {
    let mut harness = ex("abc|d\nx\nyyyy\nzzzzz", "2");
    harness.keys("j");
    assert_eq!(harness.marked(), "abcd\nx\nyyy|y\nzzzzz");
}

#[test]
fn goto_does_not_remember_where_it_came_from() {
    let harness = ex("abc|d\nx\nyyyy", "3");
    assert_eq!(harness.vim.memory.marks.context(), None);
}

// 消す・写す

applies! {
    delete_lands_on_the_first_non_blank_of_the_next_line: "a\n  b\n  c|c\nd", "2d" => "a\n  |cc\nd";
    delete_the_cursor_line: "    abc def\n  gh|ij kl\n        mnop", "d" => "    abc def\n        |mnop";
    delete_above_the_cursor: "a\nb\nc|c\nd", "1d" => "|b\ncc\nd";
    delete_the_last_line_without_a_newline: "a\n|b\nc", "3d" => "a\n|b";
    delete_up_to_the_last_line: "a\nb|", "$d" => "|a";
    delete_a_range: "|a\nb\nc\nd", "1,3d" => "|d";
    delete_everything: "|a\nb", "%d" => "|";
    yank_does_not_move_the_cursor: "a\nb|c\nd", "%y" => "a\nb|c\nd";
}

#[test]
fn delete_stores_the_lines_in_the_unnamed_and_numbered_registers() {
    let harness = ex("a\n|b\nc", "1,2d");
    assert_eq!(harness.register('"').as_deref(), Some("a\nb\n"));
    assert_eq!(harness.register('1').as_deref(), Some("a\nb\n"));
    assert_eq!(harness.register('0'), None);
}

#[test]
fn delete_on_an_empty_text_stores_an_empty_line() {
    let harness = ex("|", "d");
    assert_eq!(harness.register('"').as_deref(), Some("\n"));
    assert_eq!(harness.marked(), "|");
}

#[test]
fn delete_of_more_than_two_lines_says_how_many() {
    let harness = ex("|a\nb\nc\nd", "1,3d");
    assert_eq!(harness.messages, ["3 fewer lines"]);
}

/// 全部の行を消したら、消した行の数でなく、行がないことを知らせる（Neovim と同じ。行の数によらない）
#[test]
fn delete_of_every_line_says_there_are_no_lines() {
    let harness = ex("|a\nb\nc\nd", "%d");
    assert_eq!(harness.messages, ["--No lines in buffer--"]);
}

#[test]
fn delete_of_every_line_of_a_short_text_says_there_are_no_lines() {
    let harness = ex("|a\nb\n", "%d");
    assert_eq!(harness.messages, ["--No lines in buffer--"]);
}

/// 空の 1 行だけのテキストの `:d` は、テキストを変えないが、行がないことを知らせる（Neovim と同じ）
#[test]
fn delete_on_the_only_empty_line_says_there_are_no_lines() {
    let harness = ex("|\n", "d");
    assert_eq!(harness.messages, ["--No lines in buffer--"]);
}

#[test]
fn delete_of_two_lines_says_nothing() {
    let harness = ex("|a\nb\nc\nd", "1,2d");
    assert_eq!(harness.messages, Vec::<String>::new());
}

#[test]
fn delete_away_from_the_cursor_remembers_where_it_was() {
    let harness = ex("a\nb\nc|c\nd", "1d");
    assert_eq!(
        harness.vim.memory.marks.context(),
        Some(Mark { line: 1, column: 1 })
    );
}

#[test]
fn delete_of_the_cursor_line_keeps_the_context_mark() {
    let harness = ex("a\nbc|d\ncccc", "2d");
    assert_eq!(harness.vim.memory.marks.context(), None);
}

#[test]
fn delete_that_lands_where_the_cursor_was_keeps_the_context_mark() {
    let harness = ex("a\n|b\nc", "3d");
    assert_eq!(harness.vim.memory.marks.context(), None);
}

#[test]
fn delete_within_global_says_nothing_and_remembers_nothing() {
    let mut harness = Harness::new("a\nb\nc|c\nd\ne");
    run_within(&mut harness, "1,3d", Within::Global);
    assert_eq!(harness.marked(), "|d\ne");
    assert_eq!(harness.messages, Vec::<String>::new());
    assert_eq!(harness.vim.memory.marks.context(), None);
}

#[test]
fn yank_stores_the_lines_in_the_unnamed_and_zero_registers() {
    let harness = ex("a\n|b\nc", "2,3y");
    assert_eq!(harness.register('"').as_deref(), Some("b\nc\n"));
    assert_eq!(harness.register('0').as_deref(), Some("b\nc\n"));
}

#[test]
fn yank_of_more_than_two_lines_says_how_many() {
    let harness = ex("|a\nb\nc\nd", "%y");
    assert_eq!(harness.messages, ["4 lines yanked"]);
}

#[test]
fn yank_of_one_line_says_nothing() {
    let harness = ex("|a\nb", "2y");
    assert_eq!(harness.messages, Vec::<String>::new());
}

#[test]
fn a_range_from_the_last_selection_deletes_its_lines() {
    let harness = ex_after("a\n|b\nc\nd", "Vj<Esc>gg", "'<,'>d");
    assert_eq!(harness.marked(), "a\n|d");
}

// つなぐ

applies! {
    join_lands_on_the_first_non_blank: "|  \nx\ny", "1j" => "  |x\ny";
    join_a_range: "|a\nb\nc", "1,3j" => "|a b c";
    join_raw_keeps_the_spaces: "|a\n  b", "j!" => "|a  b";
    join_on_the_last_line_goes_to_it: "a\n|b\nc", "$j" => "a\nb\n|c";
    join_on_the_last_line_keeps_the_byte_column: "ab|cd\nx\nyyyy", "$j" => "abcd\nx\nyy|yy";
}

#[test]
fn join_on_the_last_line_fails() {
    let harness = ex("a\n|b\nc", "$j");
    assert_eq!(harness.last, Taken::Failed);
}

// 同じ行を 2 つ書いた範囲（`:2,2j`・先頭の行の `:.-1,.j`・1 行のテキストの `:%j`）は、つながずにその行へ動く
// （行頭からのバイト数は保つ。Neovim と同じ）

applies! {
    join_the_same_line_twice_goes_to_it: "abcd|ef
d
ghi", "2,2j" => "abcdef
|d
ghi";
    join_from_line_zero_to_the_first_line_does_nothing: "ab|c
d", ".-1,.j" => "ab|c
d";
    join_the_whole_of_one_line_does_nothing: "a|bc", "%j!" => "a|bc";
}

#[test]
fn join_the_same_line_twice_succeeds() {
    let harness = ex("abcd|ef\nd\nghi", "2,2j");
    assert_eq!(harness.last, Taken::Done);
}

// 字下げをずらす

applies! {
    indent_one_line: "    abc def\n  gh|ij kl\n        mnop", ">" => "    abc def\n      |ghij kl\n        mnop";
    indent_lands_on_the_last_line: "a\n|b\nc", "2,3>" => "a\n    b\n    |c";
    outdent_without_indent_keeps_the_column: "fo|o", "<" => "fo|o";
    outdent_keeps_the_byte_column_on_unchanged_lines: "a|b\ncd", "1,2<" => "ab\nc|d";
    outdent_moves_to_the_indent_of_a_changed_line: "    a|b\ncd", "1,2<" => "ab\n|cd";
    outdent_moves_to_the_start_of_an_empty_line: "a|b\n\ncd", "1,2<" => "ab\n|\ncd";
    shift_twice: "|a", ">>" => "        |a";
}

#[test]
fn shift_of_more_than_two_lines_says_how_many() {
    let harness = ex("|a\nb\nc", "%>");
    assert_eq!(harness.messages, ["3 lines >ed 1 time"]);
}

#[test]
fn shift_away_from_the_cursor_remembers_where_it_was() {
    let harness = ex("a\nb|cd\nc", "2>");
    assert_eq!(
        harness.vim.memory.marks.context(),
        Some(Mark { line: 1, column: 1 })
    );
}

#[test]
fn shift_that_leaves_the_cursor_in_place_keeps_the_context_mark() {
    let harness = ex("a\nbc|d\nc", "2<");
    assert_eq!(harness.vim.memory.marks.context(), None);
}

// 移す・写す

applies! {
    move_to_the_top: "    abc def\n  gh|ij kl\n        mnop", "m0" => "  gh|ij kl\n    abc def\n        mnop";
    move_down: "|a\nb\nc\nd", "m2" => "b\n|a\nc\nd";
    move_a_range_to_the_end: "|a\nb\nc\nd", "1,3m$" => "d\na\nb\n|c";
    move_the_last_line_without_a_newline_up: "a\nb\n|c", "m0" => "|c\na\nb";
    move_to_the_end_without_a_newline: "|a\nb\nc", "m$" => "b\nc\n|a";
    move_the_last_line_below_an_empty_line: "a\n\n|c", "m1" => "a\n|c\n";
    move_to_the_same_place_goes_to_the_line: "|a\nbc\nd", "2m1" => "a\n|bc\nd";
    move_below_itself_changes_nothing: "a\n|b\nc", "m." => "a\n|b\nc";
    copy_below_the_cursor_line: "    abc def\n  gh|ij kl\n        mnop", "t." => "    abc def\n  ghij kl\n  gh|ij kl\n        mnop";
    copy_to_the_top: "a\n|b", "t0" => "|b\na\nb";
    copy_below_the_last_line_without_a_newline: "|a", "t$" => "a\n|a";
    copy_a_range: "|a\nb\nc", "1,3t$" => "a\nb\nc\na\nb\n|c";
}

#[test]
fn move_of_more_than_two_lines_says_how_many() {
    let harness = ex("|a\nb\nc\nd", "1,3m$");
    assert_eq!(harness.messages, ["3 lines moved"]);
}

#[test]
fn move_makes_two_edits() {
    let text = RopeText::new("a\nb\nc\nd");
    let vim = Harness::new("|a\nb\nc\nd").vim;
    let command = ExCommand::Move {
        lines: 0..1,
        before: 3,
    };
    let step = apply(&vim, command, Within::Typed, &text);
    assert_eq!(step.change.edits().len(), 2);
}

#[test]
fn move_beyond_the_last_line_is_an_invalid_range() {
    let harness = ex_after("    |x1", "A<Esc>", "m+1");
    assert_eq!(harness.marked(), "    x|1");
    assert_eq!(harness.messages, ["E16: Invalid range"]);
    assert_eq!(harness.last, Taken::Failed);
}

#[test]
fn copy_of_more_than_two_lines_says_how_many() {
    let harness = ex("|a\nb\nc", "1,3t$");
    assert_eq!(harness.messages, ["3 more lines"]);
}

// 並べる・タブを直す

applies! {
    sort_lands_on_the_first_line: "a\n  c\n  |b", "2,3sort" => "a\n  |b\n  c";
    sort_unique: "|b\na\nb\na\nc\na", "sort u" => "|a\nb\nc";
    sort_by_number: "|x10\nx9\ny", "sort n" => "|y\nx9\nx10";
    sort_by_number_reads_a_minus_sign_at_the_line_end: "|a-\nb\nc -1", "sort n" => "|b\nc -1\na-";
    sort_in_reverse: "|a\nc\nb", "sort!" => "|c\nb\na";
    sort_of_one_line_stays: "a\n  b|c", "2sort" => "a\n  b|c";
    retab_expands_tabs: "\t|x", "retab" => "    |x";
    retab_keeps_the_cursor_line: "\tx\n|y", "1retab" => "    x\n|y";
    retab_uses_the_old_width: "\t|x", "retab 8" => "    |x";
}

#[test]
fn sort_that_removes_more_than_two_lines_says_how_many() {
    let harness = ex("|b\na\nb\na\nc\na", "sort u");
    assert_eq!(harness.messages, ["3 fewer lines"]);
}

#[test]
fn retab_with_a_width_asks_to_change_the_tab_width() {
    let harness = ex("\t|x", "retab 8");
    let width = TabWidth::new(8).unwrap_or_default();
    assert_eq!(
        harness.effects,
        [Effect::App(AppRequest::SetTabWidth(width))]
    );
}

// 元に戻す・やり直す

#[test]
fn undo_takes_back_the_last_change() {
    let harness = ex_after("a\n|b\nc", "dd", "u");
    assert_eq!(harness.marked(), "a\n|b\nc");
}

#[test]
fn redo_makes_the_change_again() {
    let harness = ex_after("a\n|b\nc", "ddu", "redo");
    assert_eq!(harness.marked(), "a\n|c");
}

// 一覧

#[test]
fn registers_are_listed_on_one_line() {
    let harness = ex_after("|one\ntwo", "yy", "reg");
    assert_eq!(harness.messages, ["\"\"  one^J   \"0  one^J"]);
}

#[test]
fn registers_are_filtered_by_name() {
    let harness = ex_after("|one\ntwo", "\"ayyj\"byy", "reg b");
    assert_eq!(harness.messages, ["\"b  two^J"]);
}

#[test]
fn no_registers_are_listed_as_empty() {
    let harness = ex("|one", "reg");
    assert_eq!(harness.messages, ["Registers: (empty)"]);
}

#[test]
fn no_marks_are_reported() {
    let harness = ex("|one\ntwo", "marks");
    assert_eq!(harness.messages, ["E283: No marks set"]);
}

#[test]
fn marks_are_listed_with_their_lines() {
    let harness = ex_after("|one\ntwo", "majlmb", "marks");
    assert_eq!(harness.messages, ["a 1:0 one   b 2:1 two"]);
}

// Shell に頼むもの・まだ当てないもの

#[test]
fn write_asks_the_app() {
    let harness = ex("|a", "w");
    assert_eq!(
        harness.effects,
        [Effect::App(AppRequest::Write(Overwrite::Unforced))]
    );
    assert_eq!(harness.last, Taken::Done);
}

#[test]
fn nohlsearch_hides_the_highlight() {
    let vim = Harness::new("|a").vim;
    let step = apply(
        &vim,
        ExCommand::NoHighlight,
        Within::Typed,
        &RopeText::new("a"),
    );
    assert_eq!(step.remember, [Remember::Highlight(Highlight::Hidden)]);
}

#[test]
fn set_ignorecase_flips_only_that_option() {
    let vim = Harness::new("|a").vim;
    let command = ExCommand::SetCase(CaseOption::IgnoreCase, Toggle::Flip);
    let step = apply(&vim, command, Within::Typed, &RopeText::new("a"));
    let case = CaseOptions {
        ignore_case: false,
        smart_case: true,
    };
    assert_eq!(step.remember, [Remember::Case(case)]);
}

/// 範囲付きの `:norm` は、範囲の行の列を持つ枠を 1 つ返す（失敗した行は残りを捨てて次の行へ）
#[test]
fn ranged_normal_feeds_the_keys_on_each_line() {
    let vim = Harness::new("|a\nb\nc").vim;
    let command = ExCommand::Normal {
        lines: Some(1..3),
        keys: typed_keys("x"),
    };
    let step = apply(&vim, command, Within::Typed, &RopeText::new("a\nb\nc"));
    assert_eq!(step.change, Change::None);
    assert_eq!(
        step.feeds,
        [Feed {
            items: typed_keys("x")
                .iter()
                .map(|&key| Queued::Key(key))
                .collect(),
            rounds: Rounds::Lines(vec![1, 2]),
            origin: Origin::Macro,
            on_fail: OnFail::SkipRound,
        }]
    );
}

/// 範囲のない `:norm` は、回数 1 の枠（行を動かさない）
#[test]
fn normal_without_a_range_feeds_the_keys_once() {
    let vim = Harness::new("|a").vim;
    let command = ExCommand::Normal {
        lines: None,
        keys: typed_keys("x"),
    };
    let step = apply(&vim, command, Within::Typed, &RopeText::new("a"));
    assert_eq!(
        step.feeds
            .iter()
            .map(|feed| &feed.rounds)
            .collect::<Vec<_>>(),
        [&Rounds::Times(1)]
    );
}

/// `:g/pat/d` は、一致した行をまとめて 1 つの `Step` で消す（行ごとに流さない）
#[test]
fn global_delete_is_one_step() {
    let vim = Harness::new("|x\na\nx").vim;
    let text = RopeText::new("x\na\nx");
    let command = parse("g/x/d", &Scene::of(&vim, &VimText::new(&text)));
    let step = command.map(|command| apply(&vim, command, Within::Typed, &text));
    assert!(step.as_ref().is_ok_and(|step| step.feeds.is_empty()));
    assert!(step.is_ok_and(|step| step.change.edits().len() == 2));
}
