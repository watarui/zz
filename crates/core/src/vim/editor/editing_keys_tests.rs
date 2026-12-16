//! 画面のないエディタの編集のキー: OS ごとの表・語の境目（日本語・絵文字・結合文字）・行頭と行末・テキストの頭と
//! 終わり・ページの上下・選択を広げる・消す・字下げ・複数のカーソル・元に戻す・Vim のモードと読み取り専用

use std::ops::Range;

use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation as _;

use super::{Editing, EditingKey, EditingMotion as Motion, Editor, Erasure, Held, Os, Taken};
use crate::config::{KeyStyle, TabWidth};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::layout::screen::Viewport;
use crate::text::{RopeText, Selection, Selections, TextSource as _};
use crate::vim::{ModeKind, Settings};

fn editor(text: &str, cursor: usize) -> Editor {
    Editor::new(RopeText::new(text), cursor, Settings::default())
}

/// Vim を切った画面のないエディタ
fn plain(text: &str, cursor: usize) -> Editor {
    let mut editor = editor(text, cursor);
    editor.set_key_style(KeyStyle::Plain);
    editor
}

fn text(editor: &Editor) -> String {
    editor.text().rope().to_string()
}

/// 全部の選択（`anchor`・`head` の組）
fn selections(editor: &Editor) -> Vec<(usize, usize)> {
    editor
        .buffer()
        .selections()
        .as_slice()
        .iter()
        .map(|selection| (selection.anchor(), selection.head()))
        .collect()
}

/// 全部のカーソルの位置
fn heads(editor: &Editor) -> Vec<usize> {
    editor
        .buffer()
        .selections()
        .as_slice()
        .iter()
        .map(|selection| selection.head())
        .collect()
}

/// カーソルの一覧
fn cursors(at: &[usize]) -> Selections {
    let all = at.iter().map(|&at| Selection::cursor(at)).collect();
    Selections::new(all, 0).unwrap()
}

fn type_key(editor: &mut Editor, key: EditingKey) -> Taken {
    editor.type_editing_key(key).taken
}

/// macOS の表で `key` を `held` と押したときの操作
fn mac_os(key: Key, held: Held) -> Option<EditingKey> {
    EditingKey::of(Os::MacOs, key, held)
}

/// Linux の表で `key` を `held` と押したときの操作
fn linux(key: Key, held: Held) -> Option<EditingKey> {
    EditingKey::of(Os::Linux, key, held)
}

// ---- OS ごとの表 ----

/// macOS は Option-←→ で語ごと、Cmd-←→ で行頭・行末、Cmd-↑↓ でテキストの頭・終わりへ動く
#[test]
fn mac_os_moves_by_word_with_option_and_by_line_and_text_with_command() {
    use EditingKey::Move;
    assert_eq!(mac_os(Key::Left, Held::Alt), Some(Move(Motion::WordStart)));
    assert_eq!(mac_os(Key::Right, Held::Alt), Some(Move(Motion::WordEnd)));
    assert_eq!(
        mac_os(Key::Left, Held::Command),
        Some(Move(Motion::LineStart))
    );
    assert_eq!(
        mac_os(Key::Right, Held::Command),
        Some(Move(Motion::LineEnd))
    );
    assert_eq!(
        mac_os(Key::Up, Held::Command),
        Some(Move(Motion::TextStart))
    );
    assert_eq!(
        mac_os(Key::Down, Held::Command),
        Some(Move(Motion::TextEnd))
    );
    // Linux の語ごとのキーは、macOS では効かない
    assert_eq!(mac_os(Key::Left, Held::Control), None);
    assert_eq!(mac_os(Key::Home, Held::Control), None);
}

/// macOS の Shift の組は、選択を広げる
#[test]
fn mac_os_shift_combinations_extend_the_selection() {
    use EditingKey::Select;
    assert_eq!(
        mac_os(Key::Left, Held::AltShift),
        Some(Select(Motion::WordStart))
    );
    assert_eq!(
        mac_os(Key::Right, Held::CommandShift),
        Some(Select(Motion::LineEnd))
    );
    assert_eq!(
        mac_os(Key::Up, Held::CommandShift),
        Some(Select(Motion::TextStart))
    );
    assert_eq!(
        mac_os(Key::Char('a'), Held::ControlShift),
        Some(Select(Motion::LineStart))
    );
}

/// macOS の消すキー: Option-Backspace・Option-Delete は語、Cmd-Backspace・Cmd-Delete・Ctrl-K は行頭・行末まで
#[test]
fn mac_os_erases_by_word_and_to_the_line_edges() {
    use EditingKey::Erase;
    assert_eq!(
        mac_os(Key::Backspace, Held::Alt),
        Some(Erase(Erasure::PreviousWord))
    );
    assert_eq!(
        mac_os(Key::Delete, Held::Alt),
        Some(Erase(Erasure::NextWord))
    );
    assert_eq!(
        mac_os(Key::Backspace, Held::Command),
        Some(Erase(Erasure::LineStart))
    );
    assert_eq!(
        mac_os(Key::Delete, Held::Command),
        Some(Erase(Erasure::LineEnd))
    );
    assert_eq!(
        mac_os(Key::Char('k'), Held::Control),
        Some(Erase(Erasure::LineEnd))
    );
    // Ctrl-Backspace は 1 文字（Linux では語）
    assert_eq!(
        mac_os(Key::Backspace, Held::Control),
        Some(Erase(Erasure::PreviousChar))
    );
}

/// macOS の文字入力の Emacs 風のキー（Ctrl と文字）
#[test]
fn mac_os_has_the_emacs_like_control_keys() {
    use EditingKey::{Erase, Move};
    assert_eq!(
        mac_os(Key::Char('a'), Held::Control),
        Some(Move(Motion::LineStart))
    );
    assert_eq!(
        mac_os(Key::Char('e'), Held::Control),
        Some(Move(Motion::LineEnd))
    );
    assert_eq!(
        mac_os(Key::Char('b'), Held::Control),
        Some(Move(Motion::Left))
    );
    assert_eq!(
        mac_os(Key::Char('f'), Held::Control),
        Some(Move(Motion::Right))
    );
    assert_eq!(
        mac_os(Key::Char('p'), Held::Control),
        Some(Move(Motion::Up))
    );
    assert_eq!(
        mac_os(Key::Char('n'), Held::Control),
        Some(Move(Motion::Down))
    );
    assert_eq!(
        mac_os(Key::Char('h'), Held::Control),
        Some(Erase(Erasure::PreviousChar))
    );
    assert_eq!(
        mac_os(Key::Char('d'), Held::Control),
        Some(Erase(Erasure::NextChar))
    );
    // Linux の Ctrl の文字はアプリのショートカット
    assert_eq!(linux(Key::Char('a'), Held::Control), None);
    assert_eq!(linux(Key::Char('k'), Held::Control), None);
}

/// Linux は Ctrl-←→ で語ごと、Ctrl-Home・End でテキストの頭・終わり、Ctrl-Backspace・Ctrl-Delete で語を消す
#[test]
fn linux_uses_control_for_words_and_the_text_edges() {
    use EditingKey::{Erase, Move, Select};
    assert_eq!(
        linux(Key::Left, Held::Control),
        Some(Move(Motion::WordStart))
    );
    assert_eq!(
        linux(Key::Right, Held::Control),
        Some(Move(Motion::WordEnd))
    );
    assert_eq!(
        linux(Key::Right, Held::ControlShift),
        Some(Select(Motion::WordEnd))
    );
    assert_eq!(
        linux(Key::Home, Held::Control),
        Some(Move(Motion::TextStart))
    );
    assert_eq!(linux(Key::End, Held::Control), Some(Move(Motion::TextEnd)));
    assert_eq!(
        linux(Key::End, Held::ControlShift),
        Some(Select(Motion::TextEnd))
    );
    assert_eq!(
        linux(Key::Backspace, Held::Control),
        Some(Erase(Erasure::PreviousWord))
    );
    assert_eq!(
        linux(Key::Delete, Held::Control),
        Some(Erase(Erasure::NextWordOrBlanks))
    );
    // macOS の Option・Cmd の組は、Linux では効かない（Shift と Alt の語の選択はどちらでも）
    assert_eq!(linux(Key::Left, Held::Alt), None);
    assert_eq!(linux(Key::Left, Held::Command), None);
    assert_eq!(
        linux(Key::Left, Held::AltShift),
        Some(Select(Motion::WordStart))
    );
}

/// どの OS でも、矢印・Home・End・ページの上下とその Shift の組、Backspace・Delete、Shift-Enter・Shift-Tab
#[test]
fn both_systems_share_the_plain_keys() {
    use EditingKey::{Erase, Move, Newline, Outdent, Select};
    for os in [Os::MacOs, Os::Linux] {
        let of = |key, held| EditingKey::of(os, key, held);
        assert_eq!(of(Key::Home, Held::Nothing), Some(Move(Motion::LineStart)));
        assert_eq!(of(Key::End, Held::Shift), Some(Select(Motion::LineEnd)));
        assert_eq!(
            of(Key::PageDown, Held::Nothing),
            Some(Move(Motion::PageDown))
        );
        assert_eq!(of(Key::Up, Held::Shift), Some(Select(Motion::Up)));
        assert_eq!(
            of(Key::Backspace, Held::Shift),
            Some(Erase(Erasure::PreviousChar))
        );
        assert_eq!(
            of(Key::Delete, Held::Nothing),
            Some(Erase(Erasure::NextChar))
        );
        assert_eq!(of(Key::Enter, Held::Shift), Some(Newline));
        assert_eq!(of(Key::Tab, Held::Shift), Some(Outdent));
        // Shift-Delete は切り取り、Enter と Tab はエディタの打鍵とリストに任せる
        assert_eq!(of(Key::Delete, Held::Shift), None, "{os:?}");
        assert_eq!(of(Key::Enter, Held::Nothing), None, "{os:?}");
        assert_eq!(of(Key::Tab, Held::Nothing), None, "{os:?}");
    }
}

/// 字下げのキーは、macOS が Cmd-] Cmd-[、Linux が Ctrl-] Ctrl-[
#[test]
fn indent_keys_follow_the_system() {
    assert_eq!(
        mac_os(Key::Char(']'), Held::Command),
        Some(EditingKey::Indent)
    );
    assert_eq!(
        mac_os(Key::Char('['), Held::Command),
        Some(EditingKey::Outdent)
    );
    assert_eq!(
        linux(Key::Char(']'), Held::Control),
        Some(EditingKey::Indent)
    );
    assert_eq!(
        linux(Key::Char('['), Held::Control),
        Some(EditingKey::Outdent)
    );
    assert_eq!(mac_os(Key::Char(']'), Held::Control), None);
}

// ---- 語の境目 ----

/// 語の終わりへ動くときは、間の空白を飛ばし、同じ種類の文字の並び（英数字と `_`・記号）の終わりで止まる
#[test]
fn word_end_skips_blanks_and_stops_where_the_kind_changes() {
    let mut editor = plain("foo_1  bar.baz", 0);
    let mut stops = Vec::new();
    for _ in 0..5 {
        type_key(&mut editor, EditingKey::Move(Motion::WordEnd));
        stops.push(editor.shown_cursor());
    }
    assert_eq!(stops, [5, 10, 11, 14, 14]);
}

/// 語の頭へ動くときも、間の空白と改行を飛ばす
#[test]
fn word_start_skips_blanks_and_line_breaks() {
    let mut editor = plain("one two\n  three", 15);
    let mut stops = Vec::new();
    for _ in 0..5 {
        type_key(&mut editor, EditingKey::Move(Motion::WordStart));
        stops.push(editor.shown_cursor());
    }
    assert_eq!(stops, [10, 4, 0, 0, 0]);
}

/// 日本語は、漢字・ひらがな・カタカナの並びごとに語になる
#[test]
fn japanese_words_change_with_the_kind_of_character() {
    let mut editor = plain("日本語のテキスト", 0);
    let mut stops = Vec::new();
    for _ in 0..3 {
        type_key(&mut editor, EditingKey::Move(Motion::WordEnd));
        stops.push(editor.shown_cursor());
    }
    assert_eq!(
        stops,
        ["日本語".len(), "日本語の".len(), "日本語のテキスト".len()]
    );
    type_key(&mut editor, EditingKey::Move(Motion::WordStart));
    assert_eq!(editor.shown_cursor(), "日本語の".len());
}

/// 絵文字（肌の色の付いたもの）と結合文字は、書記素ごとに動き、途中に止まらない
#[test]
fn emoji_and_combining_marks_move_as_whole_graphemes() {
    let mut editor = plain("e\u{301}e\u{301} 👍🏽👍🏽 x", 0);
    type_key(&mut editor, EditingKey::Move(Motion::WordEnd));
    assert_eq!(editor.shown_cursor(), "e\u{301}e\u{301}".len());
    type_key(&mut editor, EditingKey::Move(Motion::WordEnd));
    assert_eq!(editor.shown_cursor(), "e\u{301}e\u{301} 👍🏽👍🏽".len());
    type_key(&mut editor, EditingKey::Move(Motion::Left));
    assert_eq!(editor.shown_cursor(), "e\u{301}e\u{301} 👍🏽".len());
    type_key(&mut editor, EditingKey::Erase(Erasure::PreviousWord));
    assert_eq!(text(&editor), "e\u{301}e\u{301} 👍🏽 x");
}

// ---- 行とテキストの端・ページ ----

/// 行頭・行末へ動き、Shift の組では動かない側の端を残して選択を広げる
#[test]
fn line_edges_move_and_select() {
    let mut editor = plain("abc\ndefg\n", 6);
    type_key(&mut editor, EditingKey::Move(Motion::LineEnd));
    assert_eq!(editor.shown_cursor(), 8);
    type_key(&mut editor, EditingKey::Select(Motion::LineStart));
    assert_eq!(selections(&editor), [(8, 4)]);
    assert_eq!(editor.selected_text(), "defg");
}

/// テキストの頭・終わりへ動き、Shift の組では選択を広げる
#[test]
fn text_edges_move_and_select() {
    let mut editor = plain("abc\ndef\nghi", 5);
    type_key(&mut editor, EditingKey::Select(Motion::TextEnd));
    assert_eq!(selections(&editor), [(5, 11)]);
    type_key(&mut editor, EditingKey::Move(Motion::TextStart));
    assert_eq!(selections(&editor), [(0, 0)]);
}

/// ページの上下は、見えている行の数だけ上下の行の、同じ見た目の列へ動く。続けて押す間は列を保ち、端の行で止まる
#[test]
fn pages_move_by_the_visible_lines_and_keep_the_column() {
    let lines: Vec<String> = (0..10)
        .map(|n| {
            if n == 3 {
                "x".to_string()
            } else {
                "abcdef".to_string()
            }
        })
        .collect();
    let mut editor = plain(&lines.join("\n"), 4);
    editor.viewport = Viewport {
        page_lines: 3,
        ..Viewport::default()
    };
    type_key(&mut editor, EditingKey::Move(Motion::PageDown));
    // 3 行目は短いので行末
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 3);
    type_key(&mut editor, EditingKey::Move(Motion::PageDown));
    let cursor = editor.shown_cursor();
    assert_eq!(editor.text().line_of(cursor), 6);
    assert_eq!(cursor - editor.text().line_start(6), 4, "列を保つ");
    type_key(&mut editor, EditingKey::Move(Motion::PageDown));
    type_key(&mut editor, EditingKey::Move(Motion::PageDown));
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 9);
    type_key(&mut editor, EditingKey::Move(Motion::PageUp));
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 6);
}

// ---- 消す ----

/// 行頭まで消す。行頭なら前の改行を消して行をつなぐ
#[test]
fn erasing_to_the_line_start_joins_lines_at_the_start() {
    let mut editor = plain("abc\ndef", 6);
    type_key(&mut editor, EditingKey::Erase(Erasure::LineStart));
    assert_eq!(text(&editor), "abc\nf");
    type_key(&mut editor, EditingKey::Erase(Erasure::LineStart));
    assert_eq!(text(&editor), "abcf");
    assert_eq!(editor.shown_cursor(), 3);
}

/// 行末まで消す。行末なら改行を消して行をつなぐ
#[test]
fn erasing_to_the_line_end_joins_lines_at_the_end() {
    let mut editor = plain("abc\ndef", 1);
    type_key(&mut editor, EditingKey::Erase(Erasure::LineEnd));
    assert_eq!(text(&editor), "a\ndef");
    type_key(&mut editor, EditingKey::Erase(Erasure::LineEnd));
    assert_eq!(text(&editor), "adef");
}

/// 語を消すのは、語へ動くのと同じ所まで
#[test]
fn erasing_words_reaches_where_word_moves_stop() {
    let mut editor = plain("foo  bar baz", 8);
    type_key(&mut editor, EditingKey::Erase(Erasure::PreviousWord));
    assert_eq!(text(&editor), "foo   baz");
    type_key(&mut editor, EditingKey::Erase(Erasure::NextWord));
    assert_eq!(text(&editor), "foo  ");
}

/// Linux の Ctrl-Delete は、後ろが改行ならそれだけ、空白ならその並びだけを消す
#[test]
fn linux_word_delete_stops_at_blanks_and_line_breaks() {
    let mut editor = plain("ab  \ncd", 2);
    type_key(&mut editor, EditingKey::Erase(Erasure::NextWordOrBlanks));
    assert_eq!(text(&editor), "ab\ncd");
    type_key(&mut editor, EditingKey::Erase(Erasure::NextWordOrBlanks));
    assert_eq!(text(&editor), "abcd");
    type_key(&mut editor, EditingKey::Erase(Erasure::NextWordOrBlanks));
    assert_eq!(text(&editor), "ab");
}

/// 選択があれば、どの消すキーも選択を消す
#[test]
fn erasing_with_a_selection_erases_the_selection() {
    let mut editor = plain("one two three", 0);
    let _ = editor.select(&Selections::single(Selection::new(4, 7)));
    type_key(&mut editor, EditingKey::Erase(Erasure::LineStart));
    assert_eq!(text(&editor), "one  three");
}

// ---- 複数のカーソルと元に戻す ----

/// どのカーソルにも当て、元に戻す 1 回で、テキストとカーソルの全部が前に戻る
#[test]
fn every_cursor_erases_a_word_and_one_undo_restores_them() {
    let mut editor = plain("foo bar\nfoo bar\n", 0);
    let _ = editor.select(&cursors(&[7, 15]));
    type_key(&mut editor, EditingKey::Erase(Erasure::PreviousWord));
    assert_eq!(text(&editor), "foo \nfoo \n");
    assert_eq!(heads(&editor), [4, 9]);
    let _ = editor.undo_outside_vim();
    assert_eq!(text(&editor), "foo bar\nfoo bar\n");
    assert_eq!(heads(&editor), [7, 15]);
}

/// どのカーソルも語ごとに動き、Shift の組ではそれぞれの選択を広げる
#[test]
fn every_cursor_moves_and_extends_by_word() {
    let mut editor = plain("ab cd\nef gh\n", 0);
    let _ = editor.select(&cursors(&[0, 6]));
    type_key(&mut editor, EditingKey::Select(Motion::WordEnd));
    assert_eq!(selections(&editor), [(0, 2), (6, 8)]);
    type_key(&mut editor, EditingKey::Move(Motion::LineEnd));
    assert_eq!(heads(&editor), [5, 11]);
}

/// Shift-Enter はどのカーソルでも改行し、字下げを続ける
#[test]
fn newline_keeps_the_indent_at_every_cursor() {
    let mut editor = plain("  ab\n  cd", 4);
    let _ = editor.select(&cursors(&[4, 9]));
    type_key(&mut editor, EditingKey::Newline);
    assert_eq!(text(&editor), "  ab\n  \n  cd\n  ");
}

// ---- 字下げ ----

/// 字下げを深くするのは選択のかかる行の頭、浅くするのは字下げの幅の空白で始まる行だけ。カーソルも動く
#[test]
fn indent_and_outdent_shift_the_selected_lines() {
    let mut editor = plain("a\n    b\nc\n", 0);
    let _ = editor.select(&Selections::single(Selection::new(0, 5)));
    type_key(&mut editor, EditingKey::Indent);
    assert_eq!(text(&editor), "    a\n        b\nc\n");
    assert_eq!(selections(&editor), [(4, 13)]);
    type_key(&mut editor, EditingKey::Outdent);
    type_key(&mut editor, EditingKey::Outdent);
    assert_eq!(text(&editor), "a\nb\nc\n");
    assert_eq!(selections(&editor), [(0, 2)]);
}

/// 範囲のないカーソルはその行だけ。字下げの中のカーソルは行頭へ
#[test]
fn outdent_moves_a_cursor_inside_the_indent_to_the_line_start() {
    let mut editor = plain("x\n      ab\n", 4);
    type_key(&mut editor, EditingKey::Outdent);
    assert_eq!(text(&editor), "x\n  ab\n");
    assert_eq!(heads(&editor), [2]);
    // 字下げの幅に足りない行は変えない
    type_key(&mut editor, EditingKey::Outdent);
    assert_eq!(text(&editor), "x\n  ab\n");
}

// ---- Vim のモードと読み取り専用 ----

/// Normal・Visual では当てない（エディタの打鍵は打つモードの間だけ）
#[test]
fn normal_mode_takes_no_editing_key() {
    let mut editor = editor("one two", 0);
    assert_eq!(
        type_key(&mut editor, EditingKey::Move(Motion::WordEnd)),
        Taken::Nobody
    );
    assert_eq!(
        type_key(&mut editor, EditingKey::Erase(Erasure::LineEnd)),
        Taken::Nobody
    );
    assert_eq!(text(&editor), "one two");
    assert_eq!(editor.shown_cursor(), 0);
}

/// Insert モードでは当てる。動いたら打つモードの元に戻す段を区切るので、`u` は動いたあとに打った分だけを戻す
#[test]
fn insert_mode_takes_editing_keys_and_a_move_cuts_the_undo_step() {
    let mut editor = editor("one two\n", 0);
    let _ = editor.press(KeyInput::plain(Key::Char('i'), Millis(0)));
    let _ = editor.press(KeyInput::plain(Key::Char('X'), Millis(0)));
    assert_eq!(
        type_key(&mut editor, EditingKey::Move(Motion::LineEnd)),
        Taken::Editor
    );
    let _ = editor.press(KeyInput::plain(Key::Char('Y'), Millis(0)));
    let _ = editor.press(KeyInput::plain(Key::Escape, Millis(0)));
    assert_eq!(text(&editor), "Xone twoY\n");
    let _ = editor.press(KeyInput::plain(Key::Char('u'), Millis(0)));
    assert_eq!(text(&editor), "Xone two\n");
}

/// Vim に渡るキーは、Vim が受けなかったときだけ当てる（Insert モードの `Ctrl-D` は Vim の字下げで、macOS の
/// 1 文字消すにはならない。`Cmd-←` は Vim が受けないので行頭へ）
#[test]
fn vim_keys_win_over_editing_keys() {
    let mut editor = editor("    ab", 6);
    let _ = editor.press(KeyInput::plain(Key::Char('A'), Millis(0)));
    let control_d = KeyInput {
        key: Key::Char('d'),
        modifier: Modifier::Control,
        at: Millis(0),
    };
    let pressed = editor.press_with(control_d, mac_os(Key::Char('d'), Held::Control));
    assert_eq!(pressed.taken, Taken::Vim);
    assert_eq!(text(&editor), "ab");
    let command_left = KeyInput {
        key: Key::Left,
        modifier: Modifier::Primary,
        at: Millis(0),
    };
    let pressed = editor.press_with(command_left, mac_os(Key::Left, Held::Command));
    assert_eq!(pressed.taken, Taken::Editor);
    assert_eq!(editor.shown_cursor(), 0);
    assert_eq!(editor.mode(), ModeKind::Insert);
}

/// Insert モードの Shift と矢印は、Vim が受けないので選択を広げる（Insert モードのまま）
#[test]
fn shift_arrows_extend_the_selection_in_insert_mode() {
    let mut editor = editor("abcd", 0);
    let _ = editor.press(KeyInput::plain(Key::Char('i'), Millis(0)));
    let shift_right = KeyInput {
        key: Key::Right,
        modifier: Modifier::Shift,
        at: Millis(0),
    };
    for _ in 0..2 {
        let _ = editor.press_with(shift_right, mac_os(Key::Right, Held::Shift));
    }
    assert_eq!(editor.selection(), 0..2);
    assert_eq!(editor.mode(), ModeKind::Insert);
}

/// Insert モードの Shift-Enter（Vim には Enter として渡る）は、Vim が受けなければ編集のキーの改行のまま: カーソルの
/// 後ろの空白を残し、行の字下げを次の行にも入れる（Enter は空白を消す）
#[test]
fn shift_enter_in_insert_mode_keeps_the_blanks_after_the_cursor() {
    let mut editor = editor("  a  b", 3);
    let _ = editor.press(KeyInput::plain(Key::Char('i'), Millis(0)));
    let enter = KeyInput::plain(Key::Enter, Millis(0));
    let pressed = editor.press_with(enter, mac_os(Key::Enter, Held::Shift));
    assert_eq!(pressed.taken, Taken::Editor);
    assert_eq!(text(&editor), "  a\n    b");
}

/// 読み取り専用なら、消す・改行・字下げは止め、動く・選ぶは通す
#[test]
fn read_only_blocks_the_editing_keys_that_edit() {
    let mut editor = plain("ab cd", 5);
    editor.set_editing(Editing::Blocked);
    for key in [
        EditingKey::Erase(Erasure::PreviousWord),
        EditingKey::Erase(Erasure::PreviousChar),
        EditingKey::Newline,
        EditingKey::Indent,
        EditingKey::Outdent,
    ] {
        assert_eq!(type_key(&mut editor, key), Taken::Blocked, "{key:?}");
    }
    assert_eq!(text(&editor), "ab cd");
    assert_eq!(
        type_key(&mut editor, EditingKey::Select(Motion::WordStart)),
        Taken::Editor
    );
    assert_eq!(editor.selected_text(), "cd");
}

/// 上下に動く編集のキーは保ちたい列を覚えたまま、ほかのキーは忘れる
#[test]
fn only_vertical_keys_keep_the_column() {
    let mut editor = plain("abcdef\nx\nabcdef\n", 4);
    type_key(&mut editor, EditingKey::Move(Motion::Down));
    type_key(&mut editor, EditingKey::Move(Motion::Down));
    assert_eq!(editor.shown_cursor(), 13, "短い行を越えても列を保つ");
    let mut editor = plain("abcdef\nx\nabcdef\n", 4);
    type_key(&mut editor, EditingKey::Move(Motion::Down));
    type_key(&mut editor, EditingKey::Move(Motion::LineStart));
    type_key(&mut editor, EditingKey::Move(Motion::Down));
    assert_eq!(editor.shown_cursor(), 9, "行頭へ動いたら列を忘れる");
}

// ---- 法則 ----

/// 編集のキーの操作の全部
fn every_editing_key() -> Vec<EditingKey> {
    let motions = [
        Motion::Left,
        Motion::Right,
        Motion::Up,
        Motion::Down,
        Motion::WordStart,
        Motion::WordEnd,
        Motion::LineStart,
        Motion::LineEnd,
        Motion::TextStart,
        Motion::TextEnd,
        Motion::PageUp,
        Motion::PageDown,
    ];
    let erasures = [
        Erasure::PreviousChar,
        Erasure::NextChar,
        Erasure::PreviousWord,
        Erasure::NextWord,
        Erasure::NextWordOrBlanks,
        Erasure::LineStart,
        Erasure::LineEnd,
    ];
    motions
        .iter()
        .map(|&motion| EditingKey::Move(motion))
        .chain(motions.iter().map(|&motion| EditingKey::Select(motion)))
        .chain(erasures.iter().map(|&erasure| EditingKey::Erase(erasure)))
        .chain([EditingKey::Newline, EditingKey::Indent, EditingKey::Outdent])
        .collect()
}

/// 書記素ひとつずつの部品でできたテキスト（結合文字は前の字と一緒の部品にし、部品の間で書記素がつながらない）
fn text_of_graphemes() -> impl Strategy<Value = String> {
    let pieces = prop::sample::select(vec![
        "a", "Z", "_", "1", ".", "-", " ", "  ", "\t", "\n", "日", "本", "の", "テ", "ｶ",
        "e\u{301}", "👍🏽", "🇯🇵", "　",
    ]);
    prop::collection::vec(pieces, 0..24).prop_map(|pieces| pieces.concat())
}

/// テキストの書記素の境目（頭と終わりを含む）
fn grapheme_boundaries(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect()
}

/// テキストと、書記素の境目に置いたカーソルの一覧（1〜3 個）
fn text_and_cursors() -> impl Strategy<Value = (String, Vec<usize>)> {
    text_of_graphemes().prop_flat_map(|text| {
        let boundaries = grapheme_boundaries(&text);
        let cursors = prop::collection::vec(prop::sample::select(boundaries), 1..4);
        (Just(text), cursors)
    })
}

/// 選択の両端（範囲）
fn ends(editor: &Editor) -> Vec<Range<usize>> {
    editor
        .buffer()
        .selections()
        .as_slice()
        .iter()
        .map(|selection| selection.anchor()..selection.head())
        .collect()
}

proptest! {
    /// どの編集のキーを続けて押したあとも、どの選択の両端も書記素の境目にある
    #[test]
    fn selections_stay_on_grapheme_boundaries(
        (initial, at) in text_and_cursors(),
        keys in prop::collection::vec(prop::sample::select(every_editing_key()), 1..6),
    ) {
        let mut editor = plain(&initial, 0);
        editor.set_settings(Settings { shift_width: TabWidth::new(2).unwrap(), ..Settings::default() });
        let _ = editor.select(&cursors(&at));
        for key in keys {
            type_key(&mut editor, key);
            let now = text(&editor);
            let boundaries = grapheme_boundaries(&now);
            for range in ends(&editor) {
                prop_assert!(boundaries.contains(&range.start), "{key:?} {now:?} {range:?}");
                prop_assert!(boundaries.contains(&range.end), "{key:?} {now:?} {range:?}");
            }
        }
    }

    /// 消す・改行・字下げのキーを押してから元に戻すと、テキストも選択の一覧も前と同じ
    #[test]
    fn an_edit_and_its_undo_restore_the_text_and_the_selections(
        (initial, at) in text_and_cursors(),
        key in prop::sample::select(every_editing_key()),
    ) {
        let mut editor = plain(&initial, 0);
        let _ = editor.select(&cursors(&at));
        let before = (text(&editor), ends(&editor));
        type_key(&mut editor, key);
        if text(&editor) != before.0 {
            let _ = editor.undo_outside_vim();
        }
        if !matches!(key, EditingKey::Move(_) | EditingKey::Select(_)) {
            prop_assert_eq!((text(&editor), ends(&editor)), before, "{:?}", key);
        }
    }
}
