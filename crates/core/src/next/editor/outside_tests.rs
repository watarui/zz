//! Vim の外の操作: マウスの選択・検索バーの一致・貼り付けと切り取り・元に戻す・変更箇所の印の変更を戻す・読み取り専用

use super::tests::{cursors, editor, ends, keys, marked, one, plain, text};
use super::{Editing, Editor, RestoredCursor, Taken};
use crate::key::Millis;
use crate::mode::ModeKind;
use crate::next::step::Effect;
use crate::text::{Selection, Selections};

fn read_only(marked: &str) -> Editor {
    let mut editor = editor(marked);
    editor.set_editing(Editing::Blocked);
    editor
}

// MARK: 選択を置く

#[test]
fn selecting_a_range_enters_visual_mode() {
    let mut editor = editor("|abcdef");
    editor.select(&one(1, 4));
    assert_eq!(editor.mode(), ModeKind::Visual);
    assert_eq!(editor.selection(), 1..4);
}

/// 下から上へ全部を選んでも、カーソルは選んだ先の頭にある
#[test]
fn selecting_everything_backward_keeps_the_cursor_at_the_start() {
    let mut editor = editor("|abc\ndef\n");
    editor.select(&one(8, 0));
    assert_eq!(editor.mode(), ModeKind::Visual);
    assert_eq!(editor.shown_cursor(), 0);
    assert_eq!(editor.selection(), 0..8);
}

/// 頭から終わりへ全部を選んでも、文字単位のまま（コピーに終わりの改行を入れない）
#[test]
fn selecting_everything_forward_stays_characterwise() {
    let mut editor = editor("|abc\ndef\n");
    editor.select(&one(0, 7));
    assert_eq!(editor.mode(), ModeKind::Visual);
    assert_eq!(editor.selection(), 0..7);
}

/// もう同じ範囲を文字単位で選んでいても、行単位にする（`d` でテキストが空になる）
#[test]
fn select_all_turns_a_selection_of_everything_linewise() {
    let mut editor = editor("|abc\ndef\n");
    keys(&mut editor, "vG$");
    editor.select_all();
    assert_eq!(editor.mode(), ModeKind::VisualLine);
    keys(&mut editor, "d");
    assert_eq!(text(&editor), "");
}

/// 打つモードで次の同じ語を選ぶと、打つモードのまま選択として見せ、次に打った文字がどれも置き換える。消したのも
/// 打ったのも、元に戻す 1 段
#[test]
fn typing_replaces_every_selected_occurrence() {
    let mut editor = editor("|ab x ab y");
    keys(&mut editor, "i");
    let both = Selections::new(vec![Selection::new(0, 2), Selection::new(5, 7)], 0).unwrap();
    editor.select_occurrences(&both);
    assert_eq!(editor.mode(), ModeKind::Insert);
    assert_eq!(*editor.buffer().selections(), both);
    keys(&mut editor, "YZ");
    assert_eq!(text(&editor), "YZ x YZ y");
    keys(&mut editor, "<Esc>u");
    assert_eq!(text(&editor), "ab x ab y");
}

/// 打つモードで Shift と矢印で作った選択からも、次の同じ語を選べて、打つモードに戻る
#[test]
fn occurrences_after_a_selection_made_while_typing_return_to_typing() {
    let mut editor = editor("|ab x ab");
    keys(&mut editor, "i");
    editor.select(&one(0, 2));
    assert!(editor.selects_directly());
    let both = Selections::new(vec![Selection::new(0, 2), Selection::new(5, 7)], 0).unwrap();
    editor.select_occurrences(&both);
    keys(&mut editor, "Z");
    assert_eq!(text(&editor), "Z x Z");
    assert_eq!(editor.mode(), ModeKind::Insert);
}

/// Normal モードと Vim のキーで入った Visual モードでは、次の同じ語を選べない
#[test]
fn vim_visual_mode_takes_no_occurrences() {
    let mut editor = editor("|ab x ab");
    assert!(!editor.selects_directly());
    keys(&mut editor, "v");
    assert!(!editor.selects_directly());
}

/// 行の終わりまでを切り取ったら、カーソルは残った最後の文字の上
#[test]
fn cutting_to_the_line_end_puts_the_cursor_on_the_last_character() {
    let mut editor = editor("|abc def\n");
    keys(&mut editor, "wv$");
    editor.replace_selections("");
    assert_eq!(marked(&editor), "abc| ");
    assert_eq!(editor.selection(), 3..3);
}

/// 空の選択を置くと Visual モードを抜け、カーソルを置ける所に直す
#[test]
fn selecting_a_cursor_leaves_visual_mode() {
    let mut editor = editor("|abc\ndef");
    keys(&mut editor, "vl");
    editor.select(&Selections::cursor(3));
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(marked(&editor), "ab|c\ndef");
}

/// 開いていたコマンドラインは閉じ、呼ぶ側にも閉じるよう頼む
#[test]
fn selecting_closes_the_command_line() {
    let mut editor = editor("|abc def\n");
    keys(&mut editor, "/d");
    assert_eq!(
        editor.select(&Selections::cursor(2)),
        [Effect::CloseCommandLine]
    );
    assert_eq!(marked(&editor), "ab|c def\n");
}

/// Insert モードで範囲を選ぶと Visual モードになり、選択をなくすと Insert モードに戻る
#[test]
fn a_selection_made_while_typing_returns_to_typing_when_it_is_gone() {
    let mut editor = editor("|abcdef");
    keys(&mut editor, "i");
    editor.select(&one(1, 3));
    assert_eq!(editor.mode(), ModeKind::Visual);
    editor.select(&Selections::cursor(4));
    assert_eq!(editor.mode(), ModeKind::Insert);
    keys(&mut editor, "X");
    assert_eq!(text(&editor), "abcdXef");
}

/// Insert モードの途中でカーソルを置いたら、入力を区切る（置く前と後の入力は、別々に戻る）
#[test]
fn selecting_while_typing_cuts_the_undo_step() {
    let mut editor = editor("|");
    keys(&mut editor, "iab");
    editor.select(&Selections::cursor(0));
    keys(&mut editor, "c");
    assert_eq!(text(&editor), "cab");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "ab");
}

#[test]
fn selecting_with_vim_off_only_places_the_selection() {
    let mut editor = plain("|abcdef");
    editor.select(&one(1, 3));
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.selection(), 1..3);
}

/// ほかのタブへ移ったら Visual モードを抜け、上下に動くときの列を保つ（`$` で動いたなら、`k` で行末へ）
#[test]
fn leaving_visual_mode_for_another_tab_keeps_the_column() {
    let mut editor = editor("|abc def\nghi\n");
    keys(&mut editor, "lvj$");
    editor.leave_visual_for_tab();
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(marked(&editor), "abc def\ngh|i\n");
    keys(&mut editor, "k");
    assert_eq!(marked(&editor), "abc de|f\nghi\n");
}

#[test]
fn leaving_visual_mode_entered_with_ctrl_o_for_another_tab_returns_to_insert_mode() {
    let mut editor = editor("a|bc def\nghi\n");
    keys(&mut editor, "i<C-o>vj");
    assert_eq!(editor.mode(), ModeKind::Visual);
    editor.leave_visual_for_tab();
    assert_eq!(editor.mode(), ModeKind::Insert);
    assert_eq!(marked(&editor), "abc def\ng|hi\n");
}

#[test]
fn leaving_for_another_tab_outside_visual_mode_changes_nothing() {
    let mut editor = editor("|abc def\nghi\n");
    keys(&mut editor, "$d");
    editor.leave_visual_for_tab();
    keys(&mut editor, "h");
    assert_eq!(text(&editor), "abc df\nghi\n");
}

// MARK: 検索バーの一致

/// Normal モードで一致を選ぶと、選択は一致、カーソルは一致の頭で、次のキーはそこに効く
#[test]
fn selecting_a_match_in_normal_mode_puts_the_cursor_at_its_head() {
    let mut editor = editor("|one\nthree two\n");
    editor.select_match(10..13);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.selection(), 10..13);
    assert_eq!(editor.shown_cursor(), 10);
    keys(&mut editor, "x");
    assert_eq!(text(&editor), "one\nthree wo\n");
}

/// Visual モードから一致を選ぶと Normal モードになる。`gv` は、抜ける前の選択を選び直す
#[test]
fn selecting_a_match_from_visual_mode_returns_to_normal_mode() {
    let mut editor = editor("|one\nx\nthree two\n");
    keys(&mut editor, "Vj");
    editor.select_match(12..15);
    assert_eq!(editor.mode(), ModeKind::Normal);
    keys(&mut editor, "gv");
    assert_eq!(editor.mode(), ModeKind::VisualLine);
    assert_eq!(editor.selection(), 0..6);
}

/// Insert モードの `Ctrl-O` から入った Visual モードなら Insert モードへ戻り、打つ文字は一致を置き換える（元に戻す 1 段）
#[test]
fn selecting_a_match_from_visual_mode_entered_with_ctrl_o_returns_to_insert_mode() {
    let mut editor = editor("|one\nthree two\n");
    keys(&mut editor, "i<C-o>vj");
    editor.select_match(10..13);
    assert_eq!(editor.mode(), ModeKind::Insert);
    assert_eq!(editor.selection(), 10..13);
    keys(&mut editor, "ZZ<Esc>");
    assert_eq!(text(&editor), "one\nthree ZZ\n");
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "one\nthree two\n");
}

/// Insert モードで `one` を選んだ
fn match_selected_while_typing() -> Editor {
    let mut editor = editor("|one two\n");
    keys(&mut editor, "i");
    editor.select_match(0..3);
    editor
}

#[test]
fn composing_replaces_the_selected_match() {
    let mut editor = match_selected_while_typing();
    editor.compose("か");
    assert_eq!(text(&editor), "か two\n");
    editor.commit("火", Millis(0));
    assert_eq!(text(&editor), "火 two\n");
}

#[test]
fn backspace_erases_only_the_selected_match() {
    let mut editor = match_selected_while_typing();
    assert_eq!(keys(&mut editor, "<BS>"), Taken::Editor);
    assert_eq!(marked(&editor), "| two\n");
}

#[test]
fn pasting_replaces_the_selected_match() {
    let mut editor = match_selected_while_typing();
    editor.paste("1");
    assert_eq!(marked(&editor), "1| two\n");
}

/// ほかのキーは一致の選択をなくすだけで、続けて打つ文字は置き換えない
#[test]
fn an_arrow_forgets_the_selected_match() {
    let mut editor = match_selected_while_typing();
    keys(&mut editor, "<Left>x");
    assert_eq!(text(&editor), "onxe two\n");
}

#[test]
fn read_only_keeps_the_selected_match() {
    let mut editor = match_selected_while_typing();
    editor.set_editing(Editing::Blocked);
    assert_eq!(keys(&mut editor, "x"), Taken::Blocked);
    assert_eq!(text(&editor), "one two\n");
}

#[test]
fn selecting_a_match_with_vim_off_puts_the_cursor_after_it() {
    let mut editor = plain("|one two\n");
    editor.select_match(4..7);
    assert_eq!(ends(editor.buffer().selections()), [(4, 7)]);
    assert_eq!(editor.shown_cursor(), 7);
}

#[test]
fn replacing_a_match_is_one_undo_step() {
    let mut editor = editor("|x cat\n");
    assert_eq!(editor.replace_match(2..5, "dog").taken, Taken::Editor);
    assert_eq!(marked(&editor), "x do|g\n");
    keys(&mut editor, "u");
    assert_eq!(marked(&editor), "x |cat\n");
}

#[test]
fn replacing_a_match_from_visual_mode_returns_to_normal_mode() {
    let mut editor = editor("x |cat\n");
    keys(&mut editor, "viw");
    editor.replace_match(2..5, "dog");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(marked(&editor), "x do|g\n");
}

/// 改行で終わるテキストの後ろの空の行には、カーソルを置かない
#[test]
fn replacing_a_match_keeps_the_cursor_off_the_trailing_line() {
    let mut editor = editor("|cat\n");
    editor.replace_match(2..4, "\n");
    assert_eq!(marked(&editor), "c|a\n");
}

#[test]
fn replacing_a_match_with_vim_off_puts_the_cursor_after_it() {
    let mut editor = plain("|x cat\n");
    editor.replace_match(2..5, "dog");
    assert_eq!(marked(&editor), "x dog|\n");
}

/// 打っている途中に置き換えても、前後に打った分と別の段で、`.` は置き換えたあとに打った分だけを繰り返す
#[test]
fn replacing_while_typing_repeats_only_what_was_typed_after_it() {
    let mut editor = editor("|foo bar\nbaz\n");
    keys(&mut editor, "Axy");
    editor.replace_match(0..3, "fooooo");
    editor.select_match(0..0);
    keys(&mut editor, "z<Esc>j.");
    assert_eq!(text(&editor), "zfooooo barxy\nzbaz\n");
    keys(&mut editor, "uu");
    assert_eq!(text(&editor), "fooooo barxy\nbaz\n");
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "foo barxy\nbaz\n");
}

/// 外で編集しても、印は同じ行に付いてくる
#[test]
fn marks_follow_an_edit_made_outside() {
    let mut editor = editor("a\n|b\n");
    keys(&mut editor, "ma");
    editor.replace_match(0..1, "x\ny");
    keys(&mut editor, "gg'a");
    assert_eq!(marked(&editor), "x\ny\n|b\n");
}

/// コマンドラインを打っている途中に外で編集しても、閉じず、取り消したときに戻る所も編集に合わせて動く
#[test]
fn an_edit_outside_keeps_the_command_line_open() {
    let mut editor = editor("ab\n|cd ef\n");
    keys(&mut editor, "/ef");
    editor.replace_match(0..2, "abcd");
    assert_eq!(editor.mode(), ModeKind::CommandLine);
    editor.cancel_command_line();
    assert_eq!(marked(&editor), "abcd\n|cd ef\n");
}

// MARK: 貼り付けと切り取り

#[test]
fn replacing_the_selections_is_one_undo_step() {
    let mut editor = plain("|ab ab ab");
    editor.select(
        &Selections::new(vec![Selection::new(0, 2), Selection::new(6, 8)], 0).expect("選択がある"),
    );
    assert_eq!(editor.replace_selections("X").taken, Taken::Editor);
    assert_eq!(text(&editor), "X ab X");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "ab ab ab");
}

#[test]
fn cutting_a_visual_selection_leaves_visual_mode() {
    let mut editor = editor("|abcd");
    keys(&mut editor, "vl");
    assert_eq!(editor.copied_text().as_deref(), Some("ab"));
    editor.replace_selections("");
    assert_eq!(text(&editor), "cd");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

/// アプリのコピーで写した行単位の選択は、`p` でも行として貼る（呼ぶ側がクリップボードを読み直しても）
#[test]
fn a_linewise_selection_copied_by_the_app_is_put_as_lines() {
    let mut editor = editor("|ab\ncd\n");
    keys(&mut editor, "V");
    editor.selection_copied();
    let copied = editor.copied_text().expect("写す文字列がある");
    keys(&mut editor, "<Esc>l");
    editor.clipboard_read(&copied);
    keys(&mut editor, "\"+p");
    assert_eq!(text(&editor), "ab\nab\ncd\n");
}

#[test]
fn copied_text_joins_the_selections_with_newlines() {
    let mut editor = plain("|ab cd ef");
    assert_eq!(editor.copied_text(), None);
    editor.select(
        &Selections::new(vec![Selection::new(0, 2), Selection::new(6, 8)], 0).expect("選択がある"),
    );
    assert_eq!(editor.copied_text().as_deref(), Some("ab\nef"));
}

/// Normal モードの貼り付けは、カーソルの文字の後ろに入れ、貼った最後の文字の上に置く
#[test]
fn pasting_in_normal_mode_goes_after_the_cursor() {
    let mut editor = editor("a|bc");
    editor.paste("xy");
    assert_eq!(marked(&editor), "abx|yc");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "abc");
}

#[test]
fn pasting_in_normal_mode_on_an_empty_line_goes_to_its_start() {
    let mut editor = editor("|\nabc\n");
    editor.paste("xy");
    assert_eq!(marked(&editor), "x|y\nabc\n");
}

/// 改行で終わるものを Normal モードで貼ったら、次の行の頭に置く
#[test]
fn pasting_a_final_newline_in_normal_mode_goes_to_the_next_line() {
    let mut editor = editor("|abc\n");
    editor.paste("z\n");
    assert_eq!(marked(&editor), "az\n|bc\n");
}

#[test]
fn pasting_in_insert_mode_goes_to_the_cursor_and_is_not_repeated() {
    let mut editor = editor("a|b\n");
    keys(&mut editor, "ix");
    editor.paste("--");
    keys(&mut editor, "y<Esc>");
    assert_eq!(text(&editor), "ax--yb\n");
    keys(&mut editor, "0.");
    assert_eq!(text(&editor), "yax--yb\n");
}

#[test]
fn pasting_lines_gives_one_line_to_each_selection() {
    let mut editor = plain("|a\nb");
    editor.select(&cursors(&[1, 3]));
    editor.paste("1\n2\n");
    assert_eq!(text(&editor), "a1\nb2");
}

/// 矩形に貼ると、矩形に届かない行には入れない
#[test]
fn pasting_over_a_block_skips_the_lines_it_does_not_reach() {
    let mut editor = editor("a|b\n\ncd\n");
    keys(&mut editor, "<C-v>jj");
    editor.paste("X");
    assert_eq!(text(&editor), "aX\n\ncX\n");
}

#[test]
fn pasted_line_endings_become_lf() {
    let mut editor = editor("|abc\n");
    editor.paste("x\ry\r\nz");
    assert_eq!(text(&editor), "ax\ny\nzbc\n");
}

#[test]
fn pasting_nothing_changes_nothing() {
    let mut editor = editor("|abc");
    let before = editor.revision();
    assert_eq!(editor.paste("").taken, Taken::Nobody);
    assert_eq!(editor.revision(), before);
}

// MARK: 元に戻す

/// Vim の `u` と同じく、戻した変更の頭にカーソルを置く
#[test]
fn undo_and_redo_outside_vim_go_to_the_change() {
    let mut editor = editor("ab|c\nd\n");
    keys(&mut editor, "xj");
    assert_eq!(editor.undo_outside_vim().taken, Taken::Editor);
    assert_eq!(marked(&editor), "ab|c\nd\n");
    assert_eq!(editor.redo_outside_vim().taken, Taken::Editor);
    assert_eq!(text(&editor), "ab\nd\n");
}

#[test]
fn undo_outside_vim_in_insert_mode_keeps_insert_mode() {
    let mut editor = editor("|abc");
    keys(&mut editor, "xA");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "abc");
    assert_eq!(editor.mode(), ModeKind::Insert);
}

/// 戻す段がなければ、だれも受けず、Visual モードも抜けない
#[test]
fn undo_outside_vim_with_nothing_to_undo() {
    let mut editor = editor("|abc");
    keys(&mut editor, "v");
    assert_eq!(editor.undo_outside_vim().taken, Taken::Nobody);
    assert_eq!(editor.mode(), ModeKind::Visual);
}

/// Vim を切っていれば、戻した段の前の選択の一覧に戻る
#[test]
fn undo_with_vim_off_restores_every_cursor() {
    let mut editor = plain("|ab\ncd");
    editor.select(&cursors(&[1, 4]));
    keys(&mut editor, "X");
    assert_eq!(text(&editor), "aXb\ncXd");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "ab\ncd");
    assert_eq!(editor.block_selections(), [1..1, 4..4]);
}

// MARK: 変更箇所の印の変更を戻す

#[test]
fn restoring_puts_the_lines_back_as_one_undo_step() {
    let mut editor = editor("a\nX|\nc\n");
    let restored = editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(restored.taken, Taken::Editor);
    assert_eq!(marked(&editor), "a\n|b\nc\n");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "a\nX\nc\n");
}

/// 改行で終わらないテキストの終わりへ戻すと（頭に改行を足す）、カーソルは足した改行の後ろ
#[test]
fn restoring_after_the_last_line_puts_the_cursor_on_the_restored_line() {
    let mut editor = editor("|a\nb");
    editor.restore(3..3, "\nc", RestoredCursor::LineStart);
    assert_eq!(marked(&editor), "a\nb\n|c");
}

#[test]
fn a_kept_cursor_before_the_change_stays() {
    let mut editor = editor("|a\nXY\nc\n");
    editor.restore(2..5, "b\n", RestoredCursor::Kept);
    assert_eq!(marked(&editor), "|a\nb\nc\n");
}

#[test]
fn a_kept_cursor_after_the_change_moves_with_its_character() {
    let mut editor = editor("a\nXY\n|c\n");
    editor.restore(2..5, "b\n", RestoredCursor::Kept);
    assert_eq!(marked(&editor), "a\nb\n|c\n");
}

#[test]
fn a_kept_cursor_inside_the_change_goes_to_the_restored_line() {
    let mut editor = editor("a\nX|Y\nc\n");
    editor.restore(2..5, "b\n", RestoredCursor::Kept);
    assert_eq!(marked(&editor), "a\n|b\nc\n");
}

/// 打っている途中に戻しても別の段で、Insert モードのまま
#[test]
fn restoring_while_typing_is_its_own_undo_step() {
    let mut editor = editor("|a\nX\nc\n");
    keys(&mut editor, "Aw");
    editor.restore(3..5, "b\n", RestoredCursor::LineStart);
    assert_eq!(editor.mode(), ModeKind::Insert);
    keys(&mut editor, "<Esc>u");
    assert_eq!(text(&editor), "aw\nX\nc\n");
}

#[test]
fn restoring_with_vim_off() {
    let mut editor = plain("|a\nX\nc\n");
    editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(marked(&editor), "a\n|b\nc\n");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "a\nX\nc\n");
}

// MARK: 読み取り専用

#[test]
fn read_only_blocks_a_vim_edit() {
    let mut editor = read_only("|abc");
    assert_eq!(keys(&mut editor, "x"), Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

#[test]
fn read_only_blocks_an_ex_edit_and_closes_the_command_line() {
    let mut editor = read_only("|abc");
    assert_eq!(keys(&mut editor, ":s/a/b/<CR>"), Taken::Blocked);
    assert_eq!(text(&editor), "abc");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

#[test]
fn read_only_blocks_replacing_the_selections() {
    let mut editor = read_only("|abc");
    editor.select(&one(0, 2));
    assert_eq!(editor.replace_selections("").taken, Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

#[test]
fn read_only_blocks_pasting() {
    let mut editor = read_only("|abc");
    assert_eq!(editor.paste("Z").taken, Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

#[test]
fn read_only_blocks_undo_outside_vim() {
    let mut editor = editor("|abc");
    keys(&mut editor, "x");
    editor.set_editing(Editing::Blocked);
    assert_eq!(editor.undo_outside_vim().taken, Taken::Blocked);
    assert_eq!(text(&editor), "bc");
}

#[test]
fn read_only_blocks_restoring() {
    let mut editor = read_only("|a\nX\n");
    let restored = editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(restored.taken, Taken::Blocked);
    assert_eq!(text(&editor), "a\nX\n");
}

/// 止めていれば一致を置き換えず、選択も動かさない
#[test]
fn read_only_blocks_replacing_a_match() {
    let mut editor = editor("|cat cat\n");
    editor.select_match(0..3);
    editor.set_editing(Editing::Blocked);
    assert_eq!(editor.replace_match(0..3, "dog").taken, Taken::Blocked);
    assert_eq!(editor.selection(), 0..3);
}

/// Insert モードに入ったあとで止めたら、打った文字を止める
#[test]
fn read_only_blocks_typing_in_insert_mode() {
    let mut editor = editor("|abc");
    keys(&mut editor, "i");
    editor.set_editing(Editing::Blocked);
    assert_eq!(keys(&mut editor, "x"), Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

#[test]
fn read_only_with_vim_off_blocks_typing_but_not_arrows() {
    let mut editor = plain("|abc");
    editor.set_editing(Editing::Blocked);
    assert_eq!(keys(&mut editor, "x"), Taken::Blocked);
    assert_eq!(keys(&mut editor, "<Right>"), Taken::Editor);
    assert_eq!(marked(&editor), "a|bc");
}
