//! 読む関数（[`super::parse`]）のテスト

use std::ops::Range;

use proptest::prelude::*;

use super::super::mark::{Mark, Marks};
use super::super::state::{CaseRule, Occurrences};
use super::*;
use crate::pattern::CaseSensitivity;

/// カーソルが `current` 行目、最後の行が `last` 行目（どれも 0 始まり）で、印も選択もない様子で読む
fn parse_at(input: &str, current: usize, last: usize) -> Result<ExCommand, Notice> {
    let marks = Marks::default();
    let scene = Scene {
        current,
        last,
        marks: &marks,
        selected: None,
    };
    parse(input, &scene)
}

/// カーソルが先頭の行、最後の行が 10 行目で、`'a` が 2 行目、`'b` が 4 行目、`''` が 6 行目、直前の選択が 2〜4 行目
/// の様子で読む
fn parse_marked(input: &str) -> Result<ExCommand, Notice> {
    let mut marks = Marks::default();
    marks.set_letter('a', Mark { line: 1, column: 0 });
    marks.set_letter('b', Mark { line: 3, column: 2 });
    marks.set_context(Mark { line: 5, column: 0 });
    let scene = Scene {
        current: 0,
        last: 9,
        marks: &marks,
        selected: Some(1..4),
    };
    parse(input, &scene)
}

fn unknown(input: &str) -> Result<ExCommand, Notice> {
    Err(Notice::NotAnEditorCommand(input.into()))
}

const fn app(request: AppRequest) -> ExCommand {
    ExCommand::App(request)
}

const fn tabs(request: TabRequest) -> ExCommand {
    app(AppRequest::Tabs(request))
}

fn keys(text: &str) -> Arc<[KeyInput]> {
    typed_keys(text)
}

/// 1 つの例から 1 つの `#[test]` を作る: `input` を、カーソルの行と最後の行（0 始まり）で読むと `expected` になる
macro_rules! reads {
    ($($name:ident: $input:literal at ($current:expr, $last:expr) => $expected:expr;)*) => {
        $(
            #[test]
            fn $name() {
                assert_eq!(parse_at($input, $current, $last), $expected, ":{}", $input);
            }
        )*
    };
}

/// 1 つの例から 1 つの `#[test]` を作る: `input` を、印と選択のある様子（[`parse_marked`]）で読むと `expected`
macro_rules! reads_marked {
    ($($name:ident: $input:literal => $expected:expr;)*) => {
        $(
            #[test]
            fn $name() {
                assert_eq!(parse_marked($input), $expected, ":{}", $input);
            }
        )*
    };
}

// 範囲

reads! {
    two_numbers_make_a_range: "3,5d" at (2, 9) => Ok(ExCommand::Delete(2..5));
    percent_is_the_whole_text: "%y" at (2, 9) => Ok(ExCommand::Yank(0..10));
    dot_and_dollar_are_the_cursor_and_the_last_line: ".,$d" at (2, 9) => Ok(ExCommand::Delete(2..10));
    a_number_alone_goes_to_that_line: "10" at (2, 9) => Ok(ExCommand::Goto(9));
    a_dollar_alone_goes_to_the_last_line: "$" at (2, 9) => Ok(ExCommand::Goto(9));
    a_reversed_range_is_turned_around: "5,3d" at (2, 9) => Ok(ExCommand::Delete(2..5));
    an_empty_input_does_nothing: "" at (2, 9) => Ok(ExCommand::Nothing);
    spaces_alone_do_nothing: "  " at (2, 9) => Ok(ExCommand::Nothing);
    an_unknown_name_is_not_an_editor_command: "foo" at (2, 9) => unknown("foo");
    the_unknown_input_is_shown_without_its_spaces: "  foo " at (2, 9) => unknown("foo");
    plus_counts_from_the_cursor_line: ".,+2d" at (4, 9) => Ok(ExCommand::Delete(4..7));
    bare_minus_and_plus_are_one_line: "-,+d" at (4, 9) => Ok(ExCommand::Delete(3..6));
    minus_counts_from_the_last_line: "$-1,$d" at (4, 9) => Ok(ExCommand::Delete(8..10));
    plus_counts_from_a_number: "2+3d" at (4, 9) => Ok(ExCommand::Delete(4..5));
    offsets_add_up: ".+1-2d" at (4, 9) => Ok(ExCommand::Delete(3..4));
    a_number_after_an_address_adds_to_it: ".2" at (4, 9) => Ok(ExCommand::Goto(6));
    numbers_after_an_address_add_up: ".1+1d" at (4, 9) => Ok(ExCommand::Delete(6..7));
    a_bare_plus_goes_to_the_next_line: "+" at (4, 9) => Ok(ExCommand::Goto(5));
    an_omitted_first_address_is_the_cursor_line: ",+1d" at (4, 9) => Ok(ExCommand::Delete(4..6));
    the_last_two_of_three_addresses_are_the_range: "1,2,3d" at (4, 9) => Ok(ExCommand::Delete(1..3));
    a_semicolon_counts_the_third_address_from_the_second: "1,3;+1d" at (4, 9) => Ok(ExCommand::Delete(2..4));
    the_last_two_of_four_addresses_are_the_range: "1,2,3,5d" at (4, 9) => Ok(ExCommand::Delete(2..5));
    both_omitted_addresses_are_the_cursor_line: ",d" at (4, 9) => Ok(ExCommand::Delete(4..5));
    an_omitted_first_address_before_the_last_line: ",$d" at (4, 9) => Ok(ExCommand::Delete(4..10));
    an_omitted_second_address_is_the_cursor_line: "2,d" at (4, 9) => Ok(ExCommand::Delete(1..5));
    an_omitted_address_may_come_after: ",2d" at (4, 9) => Ok(ExCommand::Delete(1..5));
    a_semicolon_counts_from_the_cursor_line_when_the_first_is_omitted: ";+1d" at (4, 9) => Ok(ExCommand::Delete(4..6));
    a_semicolon_counts_from_the_first_address: "2;+1d" at (4, 9) => Ok(ExCommand::Delete(1..3));
    a_comma_counts_from_the_cursor_line: "2,+1d" at (4, 9) => Ok(ExCommand::Delete(1..6));
    an_omitted_address_after_a_semicolon_is_the_first: "3;d" at (4, 9) => Ok(ExCommand::Delete(2..3));
    line_zero_is_the_first_line_in_a_range: "0d" at (4, 9) => Ok(ExCommand::Delete(0..1));
}

// 範囲の誤り（E16・E481・E140・E20）

reads! {
    a_range_beyond_the_last_line_is_invalid: "4d" at (0, 2) => Err(Notice::InvalidRange);
    a_move_beyond_the_last_line_is_invalid: "m4" at (0, 2) => Err(Notice::InvalidRange);
    a_copy_beyond_the_last_line_is_invalid: "t4" at (0, 2) => Err(Notice::InvalidRange);
    a_range_up_to_the_last_line_is_valid: "3d" at (0, 2) => Ok(ExCommand::Delete(2..3));
    a_line_beyond_the_last_goes_to_the_last: "99" at (0, 2) => Ok(ExCommand::Goto(2));
    an_unknown_name_after_a_range_beyond_is_unknown: "4foo" at (0, 2) => unknown("4foo");
    a_range_before_the_first_line_is_invalid: "-9d" at (4, 9) => Err(Notice::InvalidRange);
    a_line_before_the_first_does_not_go_to_the_first: "-5" at (1, 2) => Err(Notice::InvalidRange);
    a_second_address_before_the_first_line_is_invalid: "2,-5d" at (1, 2) => Err(Notice::InvalidRange);
    a_semicolon_after_a_line_before_the_first_is_invalid: "-5;+1d" at (1, 2) => Err(Notice::InvalidRange);
    an_unknown_name_after_a_range_before_the_first_is_unknown: "-5foo" at (1, 2) => unknown("-5foo");
    no_range_allowed_comes_before_a_range_before_the_first: "-5noh" at (1, 2) => Err(Notice::NoRangeAllowed);
    a_range_before_the_first_comes_before_a_partial_write: "-5w" at (1, 2) => Err(Notice::InvalidRange);
    a_range_on_nohlsearch_is_refused: "1,2noh" at (0, 3) => Err(Notice::NoRangeAllowed);
    a_range_on_revert_is_refused: "1,2e!" at (0, 3) => Err(Notice::NoRangeAllowed);
    a_range_on_set_is_refused: "2set ic" at (0, 3) => Err(Notice::NoRangeAllowed);
    a_range_on_registers_is_refused: "%reg" at (0, 3) => Err(Notice::NoRangeAllowed);
    a_range_on_write_all_is_refused: "1,2wa" at (0, 3) => Err(Notice::NoRangeAllowed);
    a_range_on_discard_is_refused: "1,2q!" at (0, 3) => Err(Notice::NoRangeAllowed);
    no_range_allowed_comes_before_an_invalid_range: "1,9noh" at (0, 3) => Err(Notice::NoRangeAllowed);
    a_partial_range_on_write_is_refused: "1,2w" at (0, 3) => Err(Notice::PartialWrite);
    a_partial_range_on_forced_write_is_refused: "1,2w!" at (0, 3) => Err(Notice::PartialWrite);
    one_line_on_write_is_refused: "2write" at (0, 3) => Err(Notice::PartialWrite);
    a_partial_range_on_write_and_close_is_refused: "1,2wq" at (0, 3) => Err(Notice::PartialWrite);
    a_partial_range_on_exit_is_refused: "1,2x" at (0, 3) => Err(Notice::PartialWrite);
    an_invalid_range_comes_before_a_partial_write: "1,9w" at (0, 3) => Err(Notice::InvalidRange);
    the_whole_range_on_write_writes: "%w" at (0, 3) => Ok(app(AppRequest::Write(Overwrite::Unforced)));
    the_whole_range_on_forced_write_writes: "1,$w!" at (0, 3) => Ok(app(AppRequest::Write(Overwrite::Forced)));
    the_whole_range_on_write_and_close: "%wq" at (0, 3) => Ok(app(AppRequest::WriteAndClose(Overwrite::Unforced)));
    the_whole_range_on_exit: "%x" at (0, 3) => Ok(app(AppRequest::Exit(Overwrite::Unforced)));
    an_unset_selection_is_not_a_range: "'<,'>d" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_selection_start_is_not_a_range: "'<d" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_selection_end_is_not_a_line: "'>" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_mark_after_a_comma_is_not_a_range: ".,'zd" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_mark_before_a_semicolon_is_not_a_range: "'z;+1d" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_mark_with_an_offset_is_not_a_range: "'z+1d" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_mark_is_refused_before_the_command_is_read: "'zfoo" at (2, 9) => Err(Notice::MarkNotSet);
    an_unset_mark_as_a_target_is_unknown: "m'z" at (2, 9) => unknown("m'z");
    a_move_into_itself_is_refused: "1,3m2" at (0, 4) => Err(Notice::MoveIntoItself);
    a_move_to_the_last_line_of_itself_is_refused: "1,3m1" at (0, 4) => Err(Notice::MoveIntoItself);
}

// 印と直前の選択

reads_marked! {
    a_mark_is_a_line: "'ad" => Ok(ExCommand::Delete(1..2));
    two_marks_make_a_range: "'b,'ad" => Ok(ExCommand::Delete(1..4));
    an_unset_letter_is_not_a_range: "'zd" => Err(Notice::MarkNotSet);
    the_context_mark_is_a_line: "''d" => Ok(ExCommand::Delete(5..6));
    the_selection_marks_are_its_lines: "'<,'>d" => Ok(ExCommand::Delete(1..4));
    the_selection_start_is_its_first_line: "'<d" => Ok(ExCommand::Delete(1..2));
    the_selection_end_is_its_last_line: "'>d" => Ok(ExCommand::Delete(3..4));
    a_selection_mark_takes_an_offset: "'>+1d" => Ok(ExCommand::Delete(4..5));
    a_number_after_a_mark_adds_to_it: "'>1d" => Ok(ExCommand::Delete(4..5));
    an_address_after_the_selection_marks_ends_the_range: "'<,'>,5d" => Ok(ExCommand::Delete(3..5));
    a_selection_mark_is_a_target: "m'>" => Ok(ExCommand::Move { lines: 0..1, before: 4 });
    a_mark_alone_goes_to_its_line: "'b" => Ok(ExCommand::Goto(3));
}

// 行を変えるコマンド

reads! {
    delete_defaults_to_the_cursor_line: "d" at (2, 9) => Ok(ExCommand::Delete(2..3));
    delete_takes_no_argument: "d x" at (2, 9) => unknown("d x");
    yank_has_a_long_name: "yank" at (2, 9) => Ok(ExCommand::Yank(2..3));
    join_on_one_line_joins_the_next: "j" at (2, 9) => Ok(ExCommand::Join { lines: 2..4, joining: Joining::Spaced, alone: Alone::Fails });
    join_with_a_bang_joins_raw: "j!" at (2, 9) => Ok(ExCommand::Join { lines: 2..4, joining: Joining::Raw, alone: Alone::Fails });
    join_on_the_last_line_has_nothing_to_join: "$j" at (2, 9) => Ok(ExCommand::Join { lines: 9..10, joining: Joining::Spaced, alone: Alone::Fails });
    join_the_same_line_twice_stays: "3,3j" at (2, 9) => Ok(ExCommand::Join { lines: 2..3, joining: Joining::Spaced, alone: Alone::Stays });
    join_takes_a_range: "1,4join" at (2, 9) => Ok(ExCommand::Join { lines: 0..4, joining: Joining::Spaced, alone: Alone::Stays });
    indent_shifts_once: "2,4>" at (2, 9) => Ok(ExCommand::Shift { lines: 1..4, direction: Shift::Indent, times: 1 });
    repeated_indent_shifts_more: ">>" at (2, 9) => Ok(ExCommand::Shift { lines: 2..3, direction: Shift::Indent, times: 2 });
    outdent_shifts_back: "<" at (2, 9) => Ok(ExCommand::Shift { lines: 2..3, direction: Shift::Outdent, times: 1 });
    mixed_shifts_are_unknown: "><" at (2, 9) => unknown("><");
    move_to_the_top: "m0" at (2, 9) => Ok(ExCommand::Move { lines: 2..3, before: 0 });
    move_below_the_last_line: "m$" at (2, 9) => Ok(ExCommand::Move { lines: 2..3, before: 10 });
    move_to_the_same_place: "m." at (2, 9) => Ok(ExCommand::Move { lines: 2..3, before: 3 });
    move_with_a_relative_target: "move-2" at (2, 9) => Ok(ExCommand::Move { lines: 2..3, before: 1 });
    move_needs_a_target: "m" at (2, 9) => unknown("m");
    copy_below_the_cursor_line: "t." at (2, 9) => Ok(ExCommand::Copy { lines: 2..3, before: 3 });
    copy_has_other_names: "1,2co0" at (2, 9) => Ok(ExCommand::Copy { lines: 0..2, before: 0 });
    sort_defaults_to_the_whole_text: "sort" at (2, 9) => Ok(ExCommand::Sort(0..10, SortOptions {
        order: SortOrder::Ascending,
        key: SortKey::Text,
        case: CaseSensitivity::Sensitive,
        duplicates: Duplicates::Kept,
    }));
    sort_reads_its_flags: "sort! nu" at (2, 9) => Ok(ExCommand::Sort(0..10, SortOptions {
        order: SortOrder::Descending,
        key: SortKey::Number,
        case: CaseSensitivity::Sensitive,
        duplicates: Duplicates::Removed,
    }));
    sort_ignores_case_with_i: "2,3sor i" at (2, 9) => Ok(ExCommand::Sort(1..3, SortOptions {
        order: SortOrder::Ascending,
        key: SortKey::Text,
        case: CaseSensitivity::Insensitive,
        duplicates: Duplicates::Kept,
    }));
    sort_with_an_unknown_flag_is_unknown: "sort x" at (2, 9) => unknown("sort x");
    retab_defaults_to_the_whole_text: "retab" at (2, 9) => Ok(ExCommand::Retab { lines: 0..10, width: None });
    retab_takes_a_width: "ret! 2" at (2, 9) => Ok(ExCommand::Retab { lines: 0..10, width: TabWidth::new(2) });
    retab_with_a_zero_width_is_unknown: "retab 0" at (2, 9) => unknown("retab 0");
}

// ほかのコマンド

reads! {
    undo_has_a_short_name: "u" at (0, 0) => Ok(ExCommand::Undo);
    undo_has_a_long_name: "undo" at (0, 0) => Ok(ExCommand::Undo);
    undo_takes_no_count: "u 2" at (0, 0) => unknown("u 2");
    redo_has_a_short_name: "red" at (0, 0) => Ok(ExCommand::Redo);
    redo_has_a_long_name: "redo" at (0, 0) => Ok(ExCommand::Redo);
    nohlsearch_has_a_short_name: "noh" at (0, 0) => Ok(ExCommand::NoHighlight);
    nohlsearch_has_names_in_between: "nohl" at (0, 0) => Ok(ExCommand::NoHighlight);
    nohlsearch_has_a_long_name: "nohlsearch" at (0, 0) => Ok(ExCommand::NoHighlight);
    a_shorter_name_than_noh_is_unknown: "no" at (0, 0) => unknown("no");
    a_longer_name_than_nohlsearch_is_unknown: "nohlsearchx" at (0, 0) => unknown("nohlsearchx");
    nohlsearch_takes_no_argument: "noh 1" at (0, 0) => unknown("noh 1");
    normal_takes_the_rest_as_keys: "norm Ab" at (2, 9) => Ok(ExCommand::Normal { lines: None, keys: keys("Ab") });
    normal_with_a_range_and_a_bang: "%norm! x" at (2, 9) => Ok(ExCommand::Normal { lines: Some(0..10), keys: keys("x") });
    normal_needs_keys: "norm" at (2, 9) => unknown("norm");
    registers_take_names: "reg a 0" at (0, 0) => Ok(ExCommand::Registers("a0".into()));
    display_lists_registers: "di" at (0, 0) => Ok(ExCommand::Registers("".into()));
    marks_are_listed: "marks" at (0, 0) => Ok(ExCommand::Marks);
    ignorecase_is_set: "set ic" at (0, 0) => Ok(ExCommand::SetCase(CaseOption::IgnoreCase, Toggle::On));
    smartcase_is_turned_off: "se nosmartcase" at (0, 0) => Ok(ExCommand::SetCase(CaseOption::SmartCase, Toggle::Off));
    ignorecase_is_flipped: "set ic!" at (0, 0) => Ok(ExCommand::SetCase(CaseOption::IgnoreCase, Toggle::Flip));
    set_without_an_option_is_unknown: "set" at (0, 0) => unknown("set");
    textwidth_is_not_an_option: "set tw=79" at (0, 0) => unknown("set tw=79");
}

// 置換と `:g`

fn substitute(
    lines: Range<usize>,
    pattern: &str,
    replacement: &str,
    occurrences: Occurrences,
    case: CaseRule,
) -> ExCommand {
    ExCommand::Substitute {
        lines,
        what: SubstituteArgs {
            pattern: pattern.into(),
            replacement: replacement.into(),
            occurrences,
            case,
        },
    }
}

fn global(
    lines: Range<usize>,
    pattern: &str,
    matching: Matching,
    command: GlobalCommand,
) -> ExCommand {
    ExCommand::Global {
        lines,
        pattern: pattern.into(),
        matching,
        command,
    }
}

reads! {
    substitute_on_the_cursor_line: "s/a/b/" at (2, 9) => Ok(substitute(2..3, "a", "b", Occurrences::First, CaseRule::Options));
    substitute_with_flags: "%s/a\\/b/c/gI" at (2, 9) => Ok(substitute(0..10, "a/b", "c", Occurrences::All, CaseRule::Fixed(CaseSensitivity::Sensitive)));
    substitute_ignoring_case: "s/a/b/i" at (0, 0) => Ok(substitute(0..1, "a", "b", Occurrences::First, CaseRule::Fixed(CaseSensitivity::Insensitive)));
    substitute_with_an_empty_pattern_uses_the_last_search: "s//c/" at (0, 0) => Ok(substitute(0..1, "", "c", Occurrences::First, CaseRule::Options));
    substitute_keeps_the_backslash_before_the_delimiter_in_the_replacement: "s/a/b\\/c/" at (0, 0) => Ok(substitute(0..1, "a", "b\\/c", Occurrences::First, CaseRule::Options));
    substitute_skips_spaces_before_the_delimiter: "s /a/b/" at (0, 0) => Ok(substitute(0..1, "a", "b", Occurrences::First, CaseRule::Options));
    substitute_with_another_delimiter: "s#a#b#g" at (0, 0) => Ok(substitute(0..1, "a", "b", Occurrences::All, CaseRule::Options));
    substitute_without_a_replacement_deletes: "s/a" at (0, 0) => Ok(substitute(0..1, "a", "", Occurrences::First, CaseRule::Options));
    substitute_with_an_unknown_flag_is_unknown: "s/a/b/x" at (0, 0) => unknown("s/a/b/x");
    substitute_with_a_delimiter_after_the_flags_is_unknown: "s/a/b/g/" at (0, 0) => unknown("s/a/b/g/");
    substitute_cannot_use_a_letter_as_the_delimiter: "s1a1b1" at (0, 0) => unknown("s1a1b1");
    substitute_cannot_use_a_backslash_as_the_delimiter: "s\\a\\b\\" at (0, 0) => unknown("s\\a\\b\\");
    bare_substitute_repeats_without_flags: "s" at (2, 9) => Ok(ExCommand::RepeatSubstitute { lines: 2..3, flags: Flags::Dropped });
    ampersand_repeats_without_flags: "&" at (2, 9) => Ok(ExCommand::RepeatSubstitute { lines: 2..3, flags: Flags::Dropped });
    double_ampersand_repeats_with_flags: "%&&" at (2, 9) => Ok(ExCommand::RepeatSubstitute { lines: 0..10, flags: Flags::Kept });
    ampersand_with_more_is_unknown: "&x" at (0, 0) => unknown("&x");
    global_runs_an_ex_command: "g/a/s/x/y/" at (0, 3) => Ok(global(0..4, "a", Matching::Matching, GlobalCommand::Ex("s/x/y/".into())));
    vglobal_runs_on_other_lines: "v/a/ m0" at (0, 3) => Ok(global(0..4, "a", Matching::NotMatching, GlobalCommand::Ex("m0".into())));
    inverted_global_runs_normal_keys: "g!/a/norm A;" at (0, 3) => Ok(global(0..4, "a", Matching::NotMatching, GlobalCommand::Normal(keys("A;"))));
    global_delete_deletes_at_once: "2,3g/a/delete" at (0, 3) => Ok(global(1..3, "a", Matching::Matching, GlobalCommand::Delete));
    global_reads_its_command_anywhere_on_the_last_line: "g/x/m+1" at (3, 3) => Ok(global(0..4, "x", Matching::Matching, GlobalCommand::Ex("m+1".into())));
    global_reads_its_range_anywhere_on_the_last_line: "g/x/.,+1d" at (3, 3) => Ok(global(0..4, "x", Matching::Matching, GlobalCommand::Ex(".,+1d".into())));
    global_reads_its_command_anywhere_on_the_first_line: "g/x/m-2" at (0, 3) => Ok(global(0..4, "x", Matching::Matching, GlobalCommand::Ex("m-2".into())));
    global_with_a_ranged_normal_runs_it_as_ex: "g/x/.+1norm A;" at (3, 3) => Ok(global(0..4, "x", Matching::Matching, GlobalCommand::Ex(".+1norm A;".into())));
    global_inside_global_is_refused: "g/x/g/y/d" at (0, 3) => Err(Notice::NotInGlobal("g/x/g/y/d".into()));
    global_refuses_a_request_to_the_app: "g/x/w" at (0, 3) => Err(Notice::NotInGlobal("g/x/w".into()));
    global_refuses_undo: "g/x/u" at (0, 3) => Err(Notice::NotInGlobal("g/x/u".into()));
    global_refuses_a_yank: "g/x/y" at (0, 3) => Err(Notice::NotInGlobal("g/x/y".into()));
    global_with_an_unknown_command_is_unknown: "g/x/+1zzz" at (3, 3) => unknown("g/x/+1zzz");
    global_without_a_command_is_unknown: "g/x/" at (0, 3) => unknown("g/x/");
    global_cannot_use_a_letter_as_the_delimiter: "gaxad" at (0, 3) => unknown("gaxad");
}

#[test]
fn reads_the_replacement_string() {
    use crate::pattern::{
        CaseChange, Replacement,
        ReplacementPiece::{Case, Group, Text},
    };
    let read = substitute::replacement;
    let pieces = Replacement::from_pieces;
    assert_eq!(
        read(r"\1-&"),
        pieces(vec![Group(1), Text("-".into()), Group(0)])
    );
    assert_eq!(read(r"\&$"), pieces(vec![Text("&$".into())]));
    assert_eq!(read(r"a\nb\t\r"), pieces(vec![Text("a\nb\t\n".into())]));
    assert_eq!(read(r"\\"), pieces(vec![Text(r"\".into())]));
    assert_eq!(read("x\\"), pieces(vec![Text(r"x\".into())]), "末尾の \\");
    assert_eq!(
        read(r"\12"),
        pieces(vec![Group(1), Text("2".into())]),
        "数字は 1 桁"
    );
    assert_eq!(
        read("a~b"),
        pieces(vec![Text("a~b".into())]),
        "`~` はただの文字"
    );
    assert_eq!(
        read(r"\u\l\U\L\e\Ex"),
        pieces(vec![
            Case(CaseChange::UpperNext),
            Case(CaseChange::LowerNext),
            Case(CaseChange::Upper),
            Case(CaseChange::Lower),
            Case(CaseChange::End),
            Case(CaseChange::End),
            Text("x".into()),
        ])
    );
    assert_eq!(read(""), pieces(Vec::new()));
}

// Shell に頼むもの

reads! {
    write: "w" at (0, 3) => Ok(app(AppRequest::Write(Overwrite::Unforced)));
    write_to_another_file: "w! a b.txt" at (0, 3) => Ok(app(AppRequest::WriteCopy {
        name: "a b.txt".into(),
        overwrite: Overwrite::Forced,
    }));
    write_to_a_command_is_unknown: "w !cat" at (0, 3) => unknown("w !cat");
    write_some_lines_to_a_file_is_unknown: "1,2w a.txt" at (0, 3) => unknown("1,2w a.txt");
    save_as: "sav! b.txt" at (0, 3) => Ok(app(AppRequest::SaveAs { name: "b.txt".into(), overwrite: Overwrite::Forced }));
    save_as_needs_a_name: "saveas" at (0, 3) => unknown("saveas");
    close: "q" at (0, 3) => Ok(app(AppRequest::Close));
    close_has_other_names: "bdelete" at (0, 3) => Ok(app(AppRequest::Close));
    discard_needs_the_bang_right_after_the_name: "q !" at (0, 3) => Ok(app(AppRequest::Close));
    discard: "q!" at (0, 3) => Ok(app(AppRequest::Discard));
    write_and_close: "wq!" at (0, 3) => Ok(app(AppRequest::WriteAndClose(Overwrite::Forced)));
    exit: "xit" at (0, 3) => Ok(app(AppRequest::Exit(Overwrite::Unforced)));
    revert: "e!" at (0, 3) => Ok(app(AppRequest::Revert));
    write_all: "wa" at (0, 3) => Ok(tabs(TabRequest::WriteAll(Overwrite::Unforced)));
    close_all: "qa" at (0, 3) => Ok(tabs(TabRequest::CloseAll));
    discard_all: "qall!" at (0, 3) => Ok(tabs(TabRequest::DiscardAll));
    write_and_close_all: "wqa" at (0, 3) => Ok(tabs(TabRequest::WriteAndCloseAll(Overwrite::Unforced)));
    exit_all_with_a_bang: "xa!" at (0, 3) => Ok(tabs(TabRequest::WriteAndCloseAll(Overwrite::Forced)));
    list_tabs: "ls" at (0, 0) => Ok(tabs(TabRequest::List));
    list_buffers: "buffers" at (0, 0) => Ok(tabs(TabRequest::List));
    next_buffer: "bn" at (0, 0) => Ok(tabs(TabRequest::Next));
    next_tab: "tabn" at (0, 0) => Ok(tabs(TabRequest::Next));
    previous_buffer: "bp" at (0, 0) => Ok(tabs(TabRequest::Previous));
    a_buffer_number_is_a_zero_based_tab: "b 3" at (0, 0) => Ok(tabs(TabRequest::Go(2)));
    a_tab_number_is_a_zero_based_tab: "tabn 1" at (0, 0) => Ok(tabs(TabRequest::Go(0)));
    buffer_zero_is_unknown: "b 0" at (0, 0) => unknown("b 0");
    the_alternate_buffer: "b#" at (0, 0) => Ok(tabs(TabRequest::Alternate));
    the_alternate_buffer_after_a_space: "b #" at (0, 0) => Ok(tabs(TabRequest::Alternate));
    the_alternate_file: "e#" at (0, 0) => Ok(tabs(TabRequest::Alternate));
    the_alternate_file_after_a_space: "edit #" at (0, 0) => Ok(tabs(TabRequest::Alternate));
    a_new_buffer: "enew" at (0, 0) => Ok(tabs(TabRequest::New));
    a_new_tab: "tabnew" at (0, 0) => Ok(tabs(TabRequest::New));
    edit_a_file: "e ~/memo.txt" at (0, 0) => Ok(tabs(TabRequest::Edit("~/memo.txt".into())));
    edit_a_file_with_spaces: "tabe a b.md" at (0, 0) => Ok(tabs(TabRequest::Edit("a b.md".into())));
    edit_needs_a_file: "e" at (0, 0) => unknown("e");
    help_opens_the_keys: "help" at (0, 0) => Ok(tabs(TabRequest::Keys));
    short_help_opens_the_keys: "h" at (0, 0) => Ok(tabs(TabRequest::Keys));
    help_ignores_its_topic: "help dd" at (0, 0) => Ok(tabs(TabRequest::Keys));
    set_wrap: "set wrap" at (0, 0) => Ok(app(AppRequest::SetOption(VimOption::Wrap, Toggle::On)));
    set_nowrap: "set nowrap" at (0, 0) => Ok(app(AppRequest::SetOption(VimOption::Wrap, Toggle::Off)));
    set_invlist: "set invlist" at (0, 0) => Ok(app(AppRequest::SetOption(VimOption::Invisibles, Toggle::Flip)));
    set_tabstop: "set ts=8" at (0, 0) => Ok(app(AppRequest::SetTabWidth(TabWidth::new(8).unwrap_or_default())));
    set_shiftwidth: "se shiftwidth=2" at (0, 0) => Ok(app(AppRequest::SetTabWidth(TabWidth::new(2).unwrap_or_default())));
    a_zero_width_is_unknown: "set sw=0" at (0, 0) => unknown("set sw=0");
    read_a_file_below_the_cursor_line: "r memo.txt" at (2, 9) => Ok(app(AppRequest::InsertLines {
        source: InsertSource::File("memo.txt".into()),
        at: 3,
    }));
    read_a_command_at_the_top: "0r !date" at (2, 9) => Ok(app(AppRequest::InsertLines {
        source: InsertSource::External("date".into()),
        at: 0,
    }));
    read_below_a_range: "2,3r x" at (2, 9) => Ok(app(AppRequest::InsertLines {
        source: InsertSource::File("x".into()),
        at: 3,
    }));
    read_needs_a_source: "r" at (2, 9) => unknown("r");
    read_needs_a_command_after_the_bang: "r !" at (2, 9) => unknown("r !");
    run_a_command: "!ls -a" at (2, 9) => Ok(app(AppRequest::RunExternal("ls -a".into())));
    filter_lines: ".,+1!sort" at (2, 9) => Ok(app(AppRequest::Filter { lines: 2..4, command: "sort".into() }));
    a_bang_needs_a_command: "!" at (2, 9) => unknown("!");
}

#[test]
fn commands_that_change_the_text_run_in_global() {
    assert!(parse_at("d", 0, 3).is_ok_and(|command| command.runs_in_global()));
    assert!(parse_at("m0", 1, 3).is_ok_and(|command| command.runs_in_global()));
    assert!(parse_at("s/a/b/", 1, 3).is_ok_and(|command| command.runs_in_global()));
    assert!(parse_at("norm x", 0, 3).is_ok_and(|command| command.runs_in_global()));
}

#[test]
fn commands_that_leave_the_text_do_not_run_in_global() {
    assert!(parse_at("y", 0, 3).is_ok_and(|command| !command.runs_in_global()));
    assert!(parse_at("r x", 0, 3).is_ok_and(|command| !command.runs_in_global()));
    assert!(parse_at("g/a/d", 0, 3).is_ok_and(|command| !command.runs_in_global()));
}

/// 範囲・コマンド名・区切りになる文字に寄せて作る、打つ文字列
fn ex_input() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        Just("%".to_string()),
        Just(".".to_string()),
        Just("$".to_string()),
        Just(",".to_string()),
        Just(";".to_string()),
        Just("'a".to_string()),
        Just("''".to_string()),
        Just("'<".to_string()),
        Just("'>".to_string()),
        Just("+".to_string()),
        Just("-".to_string()),
        Just("!".to_string()),
        Just("/".to_string()),
        Just("\\".to_string()),
        Just(" ".to_string()),
        Just("&&".to_string()),
        Just("18446744073709551616".to_string()),
        prop::sample::select(vec![
            "s", "g", "v", "d", "y", "j", "m", "t", "sort", "retab", "norm", "r", "w", "q", "wq",
            "x", "e", "b", "set", "noh", ">", "<", "ts=", "wrap", "reg", "marks",
        ])
        .prop_map(str::to_string),
        "[0-9]{1,3}",
        "[a-zé表]{1,3}",
        any::<char>().prop_map(String::from),
    ];
    proptest::collection::vec(piece, 0..12).prop_map(|pieces| pieces.concat())
}

/// `range` が、最後の行が `last` のテキストの中の、空でない行の範囲か
fn inside(range: &Range<usize>, last: usize) -> bool {
    range.start < range.end && range.end <= last + 1
}

/// 読んだコマンドの行（範囲・行き先・動く先）が、どれもテキストの中にあるか
fn lines_inside(command: &ExCommand, last: usize) -> bool {
    match command {
        ExCommand::Goto(line) => *line <= last,
        ExCommand::Delete(lines)
        | ExCommand::Yank(lines)
        | ExCommand::Join { lines, .. }
        | ExCommand::Shift { lines, .. }
        | ExCommand::Sort(lines, _)
        | ExCommand::Retab { lines, .. }
        | ExCommand::Substitute { lines, .. }
        | ExCommand::RepeatSubstitute { lines, .. }
        | ExCommand::Global { lines, .. }
        | ExCommand::App(AppRequest::Filter { lines, .. }) => inside(lines, last),
        ExCommand::Move { lines, before } | ExCommand::Copy { lines, before } => {
            inside(lines, last) && *before <= last + 1
        }
        ExCommand::Normal { lines, .. } => lines.as_ref().is_none_or(|lines| inside(lines, last)),
        ExCommand::App(AppRequest::InsertLines { at, .. }) => *at <= last + 1,
        ExCommand::Nothing
        | ExCommand::NoHighlight
        | ExCommand::Undo
        | ExCommand::Redo
        | ExCommand::SetCase(..)
        | ExCommand::Registers(_)
        | ExCommand::Marks
        | ExCommand::App(_) => true,
    }
}

proptest! {
    /// 利用者が打つものなので、どんな文字列でも落ちない。読めたなら、行はどれもテキストの中にある（印と選択が
    /// テキストの外の行を指していても）
    #[test]
    fn parsed_lines_are_inside_the_text(
        input in ex_input(),
        current in 0usize..20,
        last in 0usize..20,
        mark in 0usize..30,
        selected in proptest::option::of((0usize..30, 1usize..5)),
    ) {
        let mut marks = Marks::default();
        marks.set_letter('a', Mark { line: mark, column: 0 });
        marks.set_context(Mark { line: mark / 2, column: 0 });
        let scene = Scene {
            current: current.min(last),
            last,
            marks: &marks,
            selected: selected.map(|(start, length)| start..start + length),
        };
        if let Ok(command) = parse(&input, &scene) {
            prop_assert!(lines_inside(&command, last), ":{} → {:?}", input, command);
        }
    }
}
