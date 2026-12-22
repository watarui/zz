//! 呼ぶ側の入力欄（`:` のパレット・検索バーで打つ `/` `?`）から打つコマンドライン: 文字列を渡す・確定する・取り消す・
//! 検索バーで決めた読み方で読む

use super::tests::{editor, keys, marked, text};
use super::{Editing, Editor, Pressed, Taken};
use crate::mode::ModeKind;
use crate::next::command::CommandLineKind;
use crate::next::state::{CaseRule, SearchReading, Syntax};
use crate::pattern::CaseSensitivity;
use crate::text::TextSource as _;

/// 文字どおりに、大文字小文字を区別せずに読む
const LITERAL: SearchReading = SearchReading {
    syntax: Syntax::Literal,
    case: CaseRule::Fixed(CaseSensitivity::Insensitive),
};

/// `opener`（`/` `d/` `3?` など）で開いたコマンドラインに、入力欄で打ったときと同じく 1 文字ずつ渡してから確定する
fn submit_typed(editor: &mut Editor, opener: &str, typed: &str) -> Pressed {
    keys(editor, opener);
    change_and_submit(editor, typed)
}

/// [`submit_typed`] と同じ。開いたあとで、パターンを `reading` で読むと決める
fn submit_read(editor: &mut Editor, opener: &str, typed: &str, reading: SearchReading) {
    keys(editor, opener);
    editor.read_typed_searches(reading);
    change_and_submit(editor, typed);
}

fn change_and_submit(editor: &mut Editor, typed: &str) -> Pressed {
    for (at, ch) in typed.char_indices() {
        editor.change_command_line(&typed[..at + ch.len_utf8()]);
    }
    editor.submit_command_line(typed)
}

// MARK: `:`

#[test]
fn submitting_runs_the_ex_command_like_enter() {
    let mut editor = editor("|one\ntwo\nthree\n");
    let pressed = submit_typed(&mut editor, ":", "2d");
    assert_eq!(pressed.taken, Taken::CommandLine);
    assert_eq!(text(&editor), "one\nthree\n");
    assert_eq!(editor.command_line(), None);
}

#[test]
fn submitting_an_edit_is_blocked_when_read_only() {
    let mut editor = editor("|one\ntwo\n");
    editor.set_editing(Editing::Blocked);
    assert_eq!(submit_typed(&mut editor, ":", "d").taken, Taken::Blocked);
    assert_eq!(text(&editor), "one\ntwo\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

#[test]
fn submitting_outside_the_command_line_does_nothing() {
    let mut editor = editor("|one\n");
    assert_eq!(editor.change_command_line("d"), []);
    assert_eq!(editor.submit_command_line("d").taken, Taken::Nobody);
    assert_eq!(text(&editor), "one\n");
}

/// Visual モードの `:` は範囲を入れて開き、確定したものは `@:` が覚える
#[test]
fn a_command_from_visual_mode_is_remembered_for_at_colon() {
    let mut editor = editor("|a\na\na\n");
    keys(&mut editor, "Vj:");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "'<,'>")));
    editor.submit_command_line("'<,'>s/a/b/");
    assert_eq!(text(&editor), "b\nb\na\n");
    keys(&mut editor, "u@:");
    assert_eq!(text(&editor), "b\nb\na\n");
}

/// 取り消すと、打ったコマンドを実行せずに閉じ、次の `:` は空から打ち始める
#[test]
fn cancelling_closes_without_running_it() {
    let mut editor = editor("|one\ntwo\n");
    keys(&mut editor, ":d");
    editor.cancel_command_line();
    assert_eq!(text(&editor), "one\ntwo\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
    keys(&mut editor, ":");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "")));
}

#[test]
fn cancelling_outside_the_command_line_does_nothing() {
    let mut editor = editor("one |two\n");
    keys(&mut editor, "vl");
    assert_eq!(editor.cancel_command_line(), []);
    assert_eq!(editor.mode(), ModeKind::Visual);
}

// MARK: `/` `?`

/// 渡すたびに、開いた所の後ろの一致へ動く。取り消せば、開く前の所へ戻る
#[test]
fn changing_a_search_moves_to_the_match_and_cancelling_goes_back() {
    let mut editor = editor("|one two three\n");
    keys(&mut editor, "/");
    editor.change_command_line("t");
    assert_eq!(editor.selection(), 4..5);
    assert_eq!(editor.shown_cursor(), 4);
    editor.change_command_line("th");
    assert_eq!(editor.selection(), 8..10);
    editor.cancel_command_line();
    assert_eq!(marked(&editor), "|one two three\n");
}

#[test]
fn n_continues_a_search_submitted_from_outside() {
    let mut editor = editor("a1 a2 a3 |a4\n");
    submit_typed(&mut editor, "?", "a");
    assert_eq!(editor.shown_cursor(), 6);
    keys(&mut editor, "n");
    assert_eq!(editor.shown_cursor(), 3);
}

/// 文字どおりに読むと決めたら、`.` は文字のまま探し、`n` と検索の強調もその読み方で続ける
#[test]
fn a_search_is_read_literally_when_the_bar_says_so() {
    let mut editor = editor("|abc a.c A.C\n");
    submit_read(&mut editor, "/", "a.c", LITERAL);
    assert_eq!(editor.shown_cursor(), 4);
    keys(&mut editor, "n");
    assert_eq!(editor.shown_cursor(), 8);
    let vim = editor.vim().expect("Vim で動いている");
    let search = vim.search_highlight().expect("強調");
    let marks = search.marks(editor.text(), 0..editor.text().line_count());
    assert_eq!(marks.len(), 2);
}

/// 打ったあとで読み方を替えたら、その読み方で探し直す
#[test]
fn a_reading_given_after_typing_searches_again() {
    let mut editor = editor("|x abc a.c\n");
    keys(&mut editor, "/");
    editor.change_command_line("a.c");
    assert_eq!(editor.shown_cursor(), 2);
    editor.read_typed_searches(LITERAL);
    assert_eq!(editor.shown_cursor(), 6);
}

/// 大文字小文字を区別すると決めたら、smartcase によらず区別する
#[test]
fn a_search_follows_the_case_the_bar_says() {
    let mut editor = editor("|x A a\n");
    let sensitive = SearchReading {
        syntax: Syntax::Regex,
        case: CaseRule::Fixed(CaseSensitivity::Sensitive),
    };
    submit_read(&mut editor, "/", "[a]", sensitive);
    assert_eq!(editor.shown_cursor(), 4);
}

/// `/` `?` は、いつも Vim の読み方で始まる
#[test]
fn every_search_starts_with_the_vim_reading() {
    let mut editor = editor("|x abc a.c\n");
    submit_read(&mut editor, "/", "a.c", LITERAL);
    assert_eq!(editor.shown_cursor(), 6);
    submit_typed(&mut editor, "/", "a.c");
    assert_eq!(editor.shown_cursor(), 2);
}

/// 開く前に決めた読み方は使わない
#[test]
fn a_reading_given_outside_a_search_is_not_used() {
    let mut editor = editor("|x abc a.c\n");
    editor.read_typed_searches(LITERAL);
    submit_typed(&mut editor, "/", "a.c");
    assert_eq!(editor.shown_cursor(), 2);
}

#[test]
fn a_reading_given_on_an_ex_command_line_changes_nothing() {
    let mut editor = editor("|x\n");
    keys(&mut editor, ":ab");
    assert_eq!(editor.read_typed_searches(LITERAL), []);
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "ab")));
}

/// オペレータのあとの検索は、確定したら一致までに当て、`.` では Vim の読み方で繰り返す
#[test]
fn an_operator_with_a_search_from_outside_is_repeated_like_vim() {
    let mut editor = editor("|1 aXc\n2 AYC\n");
    submit_typed(&mut editor, "d/", "a.c");
    assert_eq!(text(&editor), "aXc\n2 AYC\n");
    keys(&mut editor, "j0.");
    assert_eq!(text(&editor), "aXc\nAYC\n");
}

/// マクロに記録した、入力欄で打った `/` も、打ち直せる
#[test]
fn a_macro_replays_a_search_from_outside() {
    let mut editor = editor("|1 aXc\n2 AYC\n");
    keys(&mut editor, "qa");
    submit_typed(&mut editor, "d/", "a.c");
    keys(&mut editor, "qj0@a");
    assert_eq!(text(&editor), "aXc\nAYC\n");
}

/// 空のパターンの `:s` は、確定した検索を、その読み方のまま使う
#[test]
fn substitute_with_an_empty_pattern_reads_the_search_from_outside() {
    let mut editor = editor("|abc a.c\n");
    submit_read(&mut editor, "/", "a.c", LITERAL);
    submit_typed(&mut editor, ":", "s//x/");
    assert_eq!(text(&editor), "abc x\n");
}
