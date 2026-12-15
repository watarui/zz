//! 入力欄を呼ぶ側が持つコマンドライン（`:` のパレット・検索バーで打つ `/` `?`）: 打った文字列を渡す入口
//! （`change_command_line`）と確定する入口（`submit_command_line`）、開いている `/` `?` のパターンを検索バーで決めた
//! 読み方で読むこと（`read_typed_searches`）、`.` とマクロで繰り返すときの読み方。どれも、キーで打ったときと同じ
//! Vim の決まりで動くことを確かめる

use super::{Editing, HeadlessEditor, Pressed, Taken};
use crate::key::{Key, KeyInput, Millis};
use crate::pattern::{CaseSensitivity, PatternKind};
use crate::text::{RopeText, StringText};
use crate::vim::{CommandLineKind, ModeKind, Settings, VimSearchReading};

fn editor(text: &str, cursor: usize) -> HeadlessEditor {
    HeadlessEditor::new(RopeText::new(text), cursor, Settings::default())
}

fn text(editor: &HeadlessEditor) -> String {
    editor.text().rope().to_string()
}

/// 文字を 1 つずつ押す（`\u{1b}` は Esc）
fn type_keys(editor: &mut HeadlessEditor, keys: &str) {
    for ch in keys.chars() {
        let key = match ch {
            '\u{1b}' => Key::Escape,
            ch => Key::Char(ch),
        };
        editor.press(KeyInput::plain(key, Millis(0)));
    }
}

/// `opener`（`/` `d/` `3?` など）で開いたコマンドラインに、入力欄で打ったときと同じく 1 文字ずつ渡してから確定する
fn submit_typed(editor: &mut HeadlessEditor, opener: &str, typed: &str) -> Pressed {
    type_keys(editor, opener);
    change_and_submit(editor, typed)
}

/// `opener` で開いた `/` `?` のパターンを `reading` で読むと決めてから（検索バーのボタンを押した）、
/// [`submit_typed`] と同じく打って確定する
fn submit_read(
    editor: &mut HeadlessEditor,
    opener: &str,
    typed: &str,
    reading: VimSearchReading,
) -> Pressed {
    type_keys(editor, opener);
    editor.read_typed_searches(reading);
    change_and_submit(editor, typed)
}

/// 開いているコマンドラインに `typed` を 1 文字ずつ渡してから確定する
fn change_and_submit(editor: &mut HeadlessEditor, typed: &str) -> Pressed {
    let mut ends: Vec<usize> = typed.char_indices().map(|(at, _)| at).skip(1).collect();
    ends.push(typed.len());
    for end in ends {
        editor.change_command_line(&typed[..end]);
    }
    editor.submit_command_line(typed)
}

/// 文字どおりに、大文字小文字を区別せずに読む（検索バーで、正規表現のボタンを切った）
const LITERAL: VimSearchReading = VimSearchReading::Fixed {
    kind: PatternKind::Literal,
    case: CaseSensitivity::Insensitive,
};

// ---- `:` ----

/// 入力欄で決めた Ex コマンドは、Enter で決めたのと同じく実行し、コマンドラインを閉じる
#[test]
fn submitting_runs_the_ex_command_like_enter() {
    let mut editor = editor("one\ntwo\nthree\n", 0);
    let pressed = submit_typed(&mut editor, ":", "2d");
    assert_eq!(pressed.taken, Taken::CommandLine);
    assert_eq!(text(&editor), "one\nthree\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.command_line(), None);
}

/// 読み取り専用なら、Enter と同じく止めて（[`Taken::Blocked`]）、コマンドラインを閉じて Normal モードに戻る
#[test]
fn submitting_an_edit_is_refused_like_enter_when_read_only() {
    let mut editor = editor("one\ntwo\n", 0);
    editor.set_editing(Editing::Blocked);
    let pressed = submit_typed(&mut editor, ":", "d");
    assert_eq!(pressed.taken, Taken::Blocked);
    assert_eq!(text(&editor), "one\ntwo\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

/// コマンドラインのモードでなければ、渡しても確定しても何もしない
#[test]
fn submitting_outside_the_command_line_does_nothing() {
    let mut editor = editor("one\n", 0);
    assert_eq!(editor.change_command_line("d"), []);
    assert_eq!(editor.submit_command_line("d").taken, Taken::Nobody);
    assert_eq!(text(&editor), "one\n");
}

/// Visual モードから開いた `:` は `'<,'>` から打ち始め、確定したものは `":` と `@:` が覚える（キーで打ったときと
/// 同じ）
#[test]
fn a_command_from_visual_mode_is_remembered_for_at_colon() {
    let mut editor = editor("a\na\na\na\n", 0);
    type_keys(&mut editor, "Vj:");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "'<,'>")));
    editor.submit_command_line("'<,'>s/a/b/");
    assert_eq!(text(&editor), "b\nb\na\na\n");
    type_keys(&mut editor, "u");
    type_keys(&mut editor, "@:");
    assert_eq!(text(&editor), "b\nb\na\na\n");
}

/// 回数を付けた `:` は、範囲を入れて開く（呼ぶ側の入力欄は、これを初めの文字にする）
#[test]
fn a_counted_colon_opens_with_its_range() {
    let mut editor = editor("a\nb\nc\nd\n", 0);
    type_keys(&mut editor, "3:");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, ".,.+2")));
    editor.submit_command_line(".,.+2d");
    assert_eq!(text(&editor), "d\n");
}

// ---- `/` `?` ----

/// 打った文字列を渡すたびに、開いた所の後ろの一致へ動く（キーで打ったときと同じ）。取り消せば、開く前の所へ戻る
#[test]
fn changing_a_search_moves_to_the_match_and_cancelling_goes_back() {
    let mut editor = editor("one two three\n", 0);
    type_keys(&mut editor, "/");
    editor.change_command_line("t");
    assert_eq!(editor.selection(), 4..5);
    editor.change_command_line("th");
    assert_eq!(editor.selection(), 8..10);
    assert_eq!(
        editor.command_line(),
        Some((CommandLineKind::SearchForward, "th"))
    );
    editor.cancel_command_line();
    assert_eq!(editor.selection(), 0..0);
    assert_eq!(editor.mode(), ModeKind::Normal);
}

/// 確定した検索は Vim の最後の検索になり、`n` `N` がそのパターンと向きで続ける
#[test]
fn n_and_capital_n_continue_a_search_submitted_from_outside() {
    let mut editor = editor("a1 a2 a3 a4\n", 0);
    submit_typed(&mut editor, "/", "a");
    assert_eq!(editor.shown_cursor(), 3);
    type_keys(&mut editor, "n");
    assert_eq!(editor.shown_cursor(), 6);
    type_keys(&mut editor, "N");
    assert_eq!(editor.shown_cursor(), 3);
}

/// `?` は後ろ向きに探し、`n` も後ろ向きに続ける
#[test]
fn a_backward_search_from_outside_goes_back_and_n_keeps_going_back() {
    let mut editor = editor("a1 a2 a3 a4\n", 9);
    submit_typed(&mut editor, "?", "a");
    assert_eq!(editor.shown_cursor(), 6);
    type_keys(&mut editor, "n");
    assert_eq!(editor.shown_cursor(), 3);
}

/// 決めなければ Vim の読み方（正規表現で、smartcase）
#[test]
fn a_search_is_read_like_vim_unless_the_bar_says_otherwise() {
    let mut editor = editor("abc a.c\n", 0);
    submit_typed(&mut editor, "/", "a.c");
    assert_eq!(editor.shown_cursor(), 4);
    type_keys(&mut editor, "n");
    assert_eq!(editor.shown_cursor(), 0);
}

/// 文字どおりに読むと決めたら、`.` などは文字のまま探す（`n` もそのまま続ける）。大文字小文字を区別しないなら、
/// 大文字の一致にも当たる
#[test]
fn a_search_is_read_literally_when_the_bar_says_so() {
    let mut editor = editor("abc a.c A.C\n", 0);
    submit_read(&mut editor, "/", "a.c", LITERAL);
    assert_eq!(editor.shown_cursor(), 4);
    type_keys(&mut editor, "n");
    assert_eq!(editor.shown_cursor(), 8);
}

/// 正規表現で読み、大文字小文字を区別すると決めたら、smartcase によらず区別する（区別しないと決めたら、大文字を
/// 含んでも区別しない）
#[test]
fn a_search_follows_the_case_the_bar_says() {
    let mut editor = editor("x A a\n", 0);
    let sensitive = VimSearchReading::Fixed {
        kind: PatternKind::Regex,
        case: CaseSensitivity::Sensitive,
    };
    submit_read(&mut editor, "/", "[a]", sensitive);
    assert_eq!(editor.shown_cursor(), 4);
    let mut editor = self::editor("x a A\n", 0);
    let insensitive = VimSearchReading::Fixed {
        kind: PatternKind::Regex,
        case: CaseSensitivity::Insensitive,
    };
    submit_read(&mut editor, "/", "A", insensitive);
    assert_eq!(editor.shown_cursor(), 2);
}

/// `/` `?` は、いつも Vim の読み方で始まる: 前の `/` を文字どおりに読んでも、次の `/` は正規表現で読む
#[test]
fn every_search_starts_with_the_vim_reading() {
    let mut editor = editor("x abc a.c\n", 0);
    submit_read(&mut editor, "/", "a.c", LITERAL);
    assert_eq!(editor.shown_cursor(), 6);
    submit_typed(&mut editor, "/", "a.c");
    assert_eq!(editor.shown_cursor(), 2);
}

/// 読み方は、開いている `/` `?` にだけ効く（開く前に決めても、開いた `/` は Vim の読み方で読む）
#[test]
fn a_reading_given_outside_a_search_is_not_used() {
    let mut editor = editor("x abc a.c\n", 0);
    editor.read_typed_searches(LITERAL);
    submit_typed(&mut editor, "/", "a.c");
    assert_eq!(editor.shown_cursor(), 2);
}

/// オペレータのあとの検索（`d/foo`）は、確定したら一致までに当てる
#[test]
fn an_operator_before_a_search_from_outside_applies_up_to_the_match() {
    let mut editor = editor("one two three\n", 0);
    submit_typed(&mut editor, "d/", "three");
    assert_eq!(text(&editor), "three\n");
    let mut editor = self::editor("a b c b c\n", 0);
    submit_typed(&mut editor, "d/", "c");
    assert_eq!(text(&editor), "c b c\n");
}

/// 回数を付けた `/`（`3/a`）は、3 つ目の一致へ
#[test]
fn a_counted_search_from_outside_goes_to_that_match() {
    let mut editor = editor("a1 a2 a3 a4\n", 0);
    submit_typed(&mut editor, "3/", "a");
    assert_eq!(editor.shown_cursor(), 9);
}

/// 区切りの後ろのオフセット（`/foo/e`）は、キーで打ったときと同じく読む
#[test]
fn an_offset_from_outside_is_read_like_vim() {
    let mut editor = editor("x foo y\n", 0);
    submit_typed(&mut editor, "/", "foo/e");
    assert_eq!(editor.shown_cursor(), 4);
    let mut editor = self::editor("x\nfoo\ny\n", 0);
    submit_typed(&mut editor, "/", "foo/+1");
    assert_eq!(editor.shown_cursor(), 6);
}

/// `"/` は確定したパターン（打ったとおり）を持つ
#[test]
fn the_search_register_holds_the_pattern_from_outside() {
    let mut editor = editor("a.c\n\n", 0);
    submit_typed(&mut editor, "/", "a.c");
    type_keys(&mut editor, "j\"/p");
    assert_eq!(text(&editor), "a.c\na.c\n");
}

/// 空のパターンの `:s` は、確定した検索のパターンを、その読み方のまま使う（文字どおりなら `.` は文字の `.`）
#[test]
fn substitute_with_an_empty_pattern_reads_the_search_from_outside() {
    let mut editor = editor("abc a.c\n", 0);
    submit_read(&mut editor, "/", "a.c", LITERAL);
    submit_typed(&mut editor, ":", "s//x/");
    assert_eq!(text(&editor), "abc x\n");
}

/// 検索の強調も、確定した検索をその読み方で塗る（文字どおりなら `abc` は塗らない）
#[test]
fn the_search_highlight_reads_the_search_from_outside() {
    let mut editor = editor("abc a.c\n", 0);
    submit_read(&mut editor, "/", "a.c", LITERAL);
    let highlight = editor.vim().search_highlight().expect("a search");
    let text = StringText::new("abc a.c\n");
    assert_eq!(highlight.ranges(&text, 0..1, 10), vec![4..7]);
}

// ---- `.` とマクロで繰り返す `/` ----

/// オペレータのあとの検索（`d/a.c` を入力欄で打って確定）を `.` で繰り返すときも、Vim の読み方で読む: 正規表現
/// （`.` は任意の 1 文字）で、小文字だけのパターンは大文字小文字を区別しない（ignorecase と smartcase）
#[test]
fn dot_repeats_a_search_from_outside_read_like_vim() {
    let mut editor = editor("1 aXc\n2 AYC\n", 0);
    submit_typed(&mut editor, "d/", "a.c");
    assert_eq!(text(&editor), "aXc\n2 AYC\n");
    type_keys(&mut editor, "j0.");
    assert_eq!(text(&editor), "aXc\nAYC\n");
}

/// 大文字を含むパターンは、`.` で繰り返すときも大文字小文字を区別する（smartcase。`aYc` を飛ばして `AYc` まで）
#[test]
fn dot_repeats_a_search_from_outside_with_smartcase() {
    let mut editor = editor("1 aXc AXc\n2 aYc AYc\n", 0);
    submit_typed(&mut editor, "d/", "A.c");
    assert_eq!(text(&editor), "AXc\n2 aYc AYc\n");
    type_keys(&mut editor, "j0.");
    assert_eq!(text(&editor), "AXc\nAYc\n");
}

/// マクロ（`qa…q`）に記録した、入力欄で打った `/` も、`@a` で打ち直すときは Vim の読み方で読む
#[test]
fn a_macro_replays_a_search_from_outside_read_like_vim() {
    let mut editor = editor("1 aXc\n2 AYC\n", 0);
    type_keys(&mut editor, "qa");
    submit_typed(&mut editor, "d/", "a.c");
    type_keys(&mut editor, "q");
    assert_eq!(text(&editor), "aXc\n2 AYC\n");
    type_keys(&mut editor, "j0@a");
    assert_eq!(text(&editor), "aXc\nAYC\n");
}

/// 大文字を含むパターンは、マクロで打ち直すときも大文字小文字を区別する（smartcase）
#[test]
fn a_macro_replays_a_search_from_outside_with_smartcase() {
    let mut editor = editor("1 aXc AXc\n2 aYc AYc\n", 0);
    type_keys(&mut editor, "qa");
    submit_typed(&mut editor, "d/", "A.c");
    type_keys(&mut editor, "q");
    assert_eq!(text(&editor), "AXc\n2 aYc AYc\n");
    type_keys(&mut editor, "j0@a");
    assert_eq!(text(&editor), "AXc\nAYc\n");
}

/// 見つからなければ、開く前の所に残り、知らせる
#[test]
fn a_search_from_outside_that_finds_nothing_stays_and_tells() {
    let mut editor = editor("one two\n", 0);
    let pressed = submit_typed(&mut editor, "/", "zzz");
    assert_eq!(editor.shown_cursor(), 0);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert!(
        pressed
            .requests
            .iter()
            .any(|effect| matches!(effect, crate::vim::VimEffect::Notify(_))),
        "{:?}",
        pressed.requests
    );
}
