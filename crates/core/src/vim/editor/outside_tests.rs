//! 画面のないエディタの、キーのほかの入口: 変更の一覧・画面の大きさ・Vim の外で置く選択・選択の入れ替え（貼り付けと
//! 切り取り）・Vim の外での元に戻す・変更箇所の印の変更を戻す・Vim を切ったときの打鍵・読み取り専用・複数のカーソルの
//! 打鍵・コマンドラインの読み口と取り消し・Normal モードに戻す

use super::{Editing, Editor, GraphemeWrap, RestoredCursor, Taken};
use crate::config::{KeyStyle, TabWidth};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::layout::screen::{Viewport, VisibleLines};
use crate::text::{RopeText, Selection, Selections, TextChanges, TextSource as _};
use crate::vim::{CommandLineKind, Event, ModeKind, Settings};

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

fn press(editor: &mut Editor, key: Key) -> Taken {
    editor.press(KeyInput::plain(key, Millis(0))).taken
}

fn press_with(editor: &mut Editor, key: Key, modifier: Modifier) -> Taken {
    editor
        .press(KeyInput {
            key,
            modifier,
            at: Millis(0),
        })
        .taken
}

/// 文字を 1 つずつ押す（`\u{1b}` は Esc、`\r` は Enter）
fn type_keys(editor: &mut Editor, keys: &str) {
    for ch in keys.chars() {
        let key = match ch {
            '\u{1b}' => Key::Escape,
            '\r' => Key::Enter,
            ch => Key::Char(ch),
        };
        press(editor, key);
    }
}

/// カーソルの一覧
fn cursors(at: &[usize]) -> Selections {
    let all = at.iter().map(|&at| Selection::cursor(at)).collect();
    Selections::new(all, 0).unwrap()
}

fn ranges(editor: &Editor) -> Vec<std::ops::Range<usize>> {
    editor.block_selections()
}

// ---- 変更の一覧と画面の大きさ ----

/// 変更の一覧は、当てた編集の行を、取り出すまでためる
#[test]
fn take_changes_lists_the_edits_since_the_last_take() {
    let mut editor = editor("one\ntwo\n", 4);
    type_keys(&mut editor, "x");
    let lines = |changes: TextChanges| match changes {
        TextChanges::Each(changes) => Some(
            changes
                .iter()
                .map(|change| change.start_position().line)
                .collect::<Vec<_>>(),
        ),
        TextChanges::All => None,
    };
    assert_eq!(lines(editor.take_changes()), Some(vec![1]));
    assert_eq!(lines(editor.take_changes()), Some(vec![]));
}

/// 渡した見えている行で `H` `L` が動く
#[test]
fn the_screen_sets_the_lines_h_and_l_reach() {
    let lines = (0..20)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = editor(&lines, 0);
    let viewport = Viewport {
        visible_lines: VisibleLines::from_rows(5..=9, false),
        page_lines: 5,
        scroll_margin: 0,
    };
    editor.set_screen(viewport, None);
    type_keys(&mut editor, "L");
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 9);
    type_keys(&mut editor, "H");
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 5);
}

/// 渡した折り返しの段で `gj` が動く
#[test]
fn the_screen_rows_drive_gj() {
    let mut editor = editor("abcdefgh\nx", 0);
    let rows = GraphemeWrap {
        columns: 4,
        tab_width: TabWidth::DEFAULT,
    };
    editor.set_screen(Viewport::default(), Some(Box::new(rows)));
    type_keys(&mut editor, "gj");
    assert_eq!(editor.shown_cursor(), 4);
}

// ---- Vim の外で置く選択 ----

/// 範囲のある選択を置くと、Vim は Visual モードに入る
#[test]
fn selecting_a_range_enters_visual_mode() {
    let mut editor = editor("abcdef", 0);
    editor.select(&Selections::single(Selection::new(1, 4)));
    assert_eq!(editor.mode(), ModeKind::Visual);
    assert_eq!(editor.selection(), 1..4);
}

/// 空の選択を置くと、Vim は Visual モードを抜けて、カーソルを置ける所に直す
#[test]
fn selecting_a_cursor_leaves_visual_mode() {
    let mut editor = editor("abc\ndef", 0);
    type_keys(&mut editor, "vl");
    editor.select(&Selections::cursor(3));
    assert_eq!(editor.mode(), ModeKind::Normal);
    // Normal モードでは改行の上に置けないので、行の最後の文字へ
    assert_eq!(editor.shown_cursor(), 2);
}

/// ほかのタブへ移ったら、Visual モードを抜けて、カーソルは動かしていた側の端。Visual の `gt` と同じく、上下に動く
/// ときの列を保つ（`$` で動いたなら、戻って `k` を打つと行末へ）
#[test]
fn leaving_visual_mode_for_another_tab_keeps_the_column() {
    let mut editor = editor("abc def\nghi\n", 0);
    type_keys(&mut editor, "lvj$");
    editor.leave_visual_for_tab();
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.shown_cursor(), 10);
    type_keys(&mut editor, "k");
    assert_eq!(editor.shown_cursor(), 6);
}

/// Insert モードの `Ctrl-O` から入った Visual モードなら、ほかのタブへ移ったら Insert モードへ戻る（カーソルは
/// 動かしていた側の端）
#[test]
fn leaving_visual_mode_entered_with_ctrl_o_for_another_tab_returns_to_insert_mode() {
    let mut editor = editor("abc def\nghi\n", 0);
    type_keys(&mut editor, "li");
    press_with(&mut editor, Key::Char('o'), Modifier::Control);
    type_keys(&mut editor, "vj");
    assert_eq!(editor.mode(), ModeKind::Visual);
    editor.leave_visual_for_tab();
    assert_eq!(editor.mode(), ModeKind::Insert);
    assert_eq!(editor.shown_cursor(), 9);
}

/// Visual モードでなければ、ほかのタブへ移っても何も変えない
#[test]
fn leaving_for_another_tab_outside_visual_mode_changes_nothing() {
    let mut editor = editor("abc def\nghi\n", 0);
    type_keys(&mut editor, "$");
    editor.leave_visual_for_tab();
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.shown_cursor(), 6);
    type_keys(&mut editor, "j");
    assert_eq!(editor.shown_cursor(), 10);
}

/// Insert モードでは、範囲を置いても Insert モードのまま
#[test]
fn selecting_in_insert_mode_keeps_insert_mode() {
    let mut editor = editor("abcdef", 0);
    type_keys(&mut editor, "i");
    editor.select(&Selections::single(Selection::new(1, 3)));
    assert_eq!(editor.mode(), ModeKind::Insert);
    assert_eq!(editor.selection(), 1..3);
}

/// Insert モードの途中でカーソルを置いたら、入力を区切る（置く前と後の入力は、別々に戻る）
#[test]
fn selecting_while_typing_cuts_the_undo_step() {
    let mut editor = editor("", 0);
    type_keys(&mut editor, "iab");
    editor.select(&Selections::cursor(0));
    type_keys(&mut editor, "c");
    assert_eq!(text(&editor), "cab");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "ab");
}

/// Vim を切っていれば、選択を置くだけ
#[test]
fn selecting_with_vim_off_only_places_the_selection() {
    let mut editor = plain("abcdef", 0);
    editor.select(&Selections::single(Selection::new(1, 3)));
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.selection(), 1..3);
}

// ---- 選択の入れ替え（貼り付け・切り取り） ----

/// 全部の選択を入れ替え、元に戻す 1 回で戻る
#[test]
fn replacing_the_selections_is_one_undo_step() {
    let mut editor = editor("ab ab ab", 0);
    type_keys(&mut editor, "i");
    editor.select(&Selections::new(vec![Selection::new(0, 2), Selection::new(6, 8)], 0).unwrap());
    let taken = editor.replace_selections("X").taken;
    assert_eq!(taken, Taken::Editor);
    assert_eq!(text(&editor), "X ab X");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "ab ab ab");
}

/// 切り取り: Visual モードの選択を写す文字列にし、消すと Visual モードを抜ける
#[test]
fn cutting_a_visual_selection_leaves_visual_mode() {
    let mut editor = editor("abcd", 0);
    type_keys(&mut editor, "vl");
    assert_eq!(editor.copied_text().as_deref(), Some("ab"));
    editor.selection_copied();
    editor.replace_selections("");
    assert_eq!(text(&editor), "cd");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

/// 写す文字列: 空の選択だけなら `None`、ほかは空でない選択を改行でつなぐ
#[test]
fn copied_text_joins_the_selections_with_newlines() {
    let mut editor = plain("ab cd ef", 0);
    assert_eq!(editor.copied_text(), None);
    editor.select(&Selections::new(vec![Selection::new(0, 2), Selection::new(6, 8)], 0).unwrap());
    assert_eq!(editor.copied_text().as_deref(), Some("ab\nef"));
}

/// Normal モードの貼り付けは、カーソルの文字の後ろに入れ、貼った最後の文字の上に置く。元に戻す 1 回で戻る
#[test]
fn pasting_in_normal_mode_goes_after_the_cursor() {
    let mut editor = editor("abc", 1);
    editor.paste("xy");
    assert_eq!(text(&editor), "abxyc");
    assert_eq!(editor.shown_cursor(), 3);
    assert_eq!(editor.mode(), ModeKind::Normal);
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "abc");
}

/// 選択の数と行の数が同じなら、選択ごとに 1 行ずつ貼る
#[test]
fn pasting_lines_gives_one_line_to_each_selection() {
    let mut editor = plain("a\nb", 0);
    editor.select(&cursors(&[1, 3]));
    editor.paste("1\n2\n");
    assert_eq!(text(&editor), "a1\nb2");
}

/// 貼る文字列の CR LF は LF にそろえる
#[test]
fn pasted_line_endings_become_lf() {
    let mut editor = plain("", 0);
    editor.paste("a\r\nb");
    assert_eq!(text(&editor), "a\nb");
}

/// Normal モードの空の行では行頭に入れる。改行で終わるものを貼ったら、次の行の頭に置く（Neovim の `nvim_paste` と
/// 同じ）
#[test]
fn pasting_in_normal_mode_on_an_empty_line_and_with_a_final_newline() {
    let mut empty_line = editor("\nabc\n", 0);
    empty_line.paste("xy");
    assert_eq!(text(&empty_line), "xy\nabc\n");
    assert_eq!(empty_line.shown_cursor(), 1);
    let mut final_newline = editor("xy\nabc\n", 3);
    final_newline.paste("z\n");
    assert_eq!(text(&final_newline), "xy\naz\nbc\n");
    assert_eq!(final_newline.shown_cursor(), 6);
}

/// 貼る文字列の CR だけの改行も LF にそろえる
#[test]
fn pasted_carriage_returns_become_lf() {
    let mut editor = editor("abc\n", 0);
    editor.paste("x\ry\r\nz");
    assert_eq!(text(&editor), "ax\ny\nzbc\n");
}

/// 空の文字列は貼らない
#[test]
fn pasting_nothing_changes_nothing() {
    let mut editor = editor("abc", 0);
    assert_eq!(editor.paste("").taken, Taken::Nobody);
    assert_eq!(editor.undo_steps(), 0);
}

// ---- Vim の外での元に戻す・やり直す ----

/// Normal モードで戻し、やり直す（Vim のキーの `u` と同じ所にカーソルを置く）
#[test]
fn undo_and_redo_outside_vim_in_normal_mode() {
    let mut editor = editor("abc", 0);
    type_keys(&mut editor, "x");
    assert_eq!(editor.undo_outside_vim().taken, Taken::Editor);
    assert_eq!(text(&editor), "abc");
    assert_eq!(editor.shown_cursor(), 0);
    assert_eq!(editor.redo_outside_vim().taken, Taken::Editor);
    assert_eq!(text(&editor), "bc");
}

/// Insert モードのまま戻せる（Normal モードのキーに直さない）
#[test]
fn undo_outside_vim_in_insert_mode_keeps_insert_mode() {
    let mut editor = editor("abc", 0);
    type_keys(&mut editor, "x");
    type_keys(&mut editor, "A");
    assert_eq!(editor.undo_outside_vim().taken, Taken::Editor);
    assert_eq!(text(&editor), "abc");
    assert_eq!(editor.mode(), ModeKind::Insert);
}

/// 戻す段がなければ、だれも受けない
#[test]
fn undo_outside_vim_with_nothing_to_undo() {
    let mut editor = editor("abc", 0);
    assert_eq!(editor.undo_outside_vim().taken, Taken::Nobody);
}

/// Vim を切っていれば、戻した段の前の選択の一覧に戻る（複数のカーソルも戻る）
#[test]
fn undo_with_vim_off_restores_every_cursor() {
    let mut editor = plain("ab\ncd", 0);
    editor.select(&cursors(&[1, 4]));
    press(&mut editor, Key::Char('X'));
    assert_eq!(text(&editor), "aXb\ncXd");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "ab\ncd");
    assert_eq!(ranges(&editor), [1..1, 4..4]);
}

// ---- 変更箇所の印の変更を戻す ----

/// 戻すと、カーソルは戻した行の頭へ動く。元に戻す 1 回で前に戻る
#[test]
fn restoring_puts_the_lines_back_as_one_undo_step() {
    let mut editor = editor("a\nX\nc\n", 3);
    let pressed = editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(pressed.taken, Taken::Editor);
    assert_eq!(text(&editor), "a\nb\nc\n");
    assert_eq!(editor.shown_cursor(), 2);
    assert_eq!(editor.mode(), ModeKind::Normal);
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "a\nX\nc\n");
}

/// 改行で終わらないテキストの終わりへ消した行を戻すと（頭に改行を足す）、カーソルは足した改行の後ろの戻した行へ
#[test]
fn restoring_after_the_last_line_puts_the_cursor_on_the_restored_line() {
    let mut editor = editor("a\nb", 0);
    editor.restore(3..3, "\nc", RestoredCursor::LineStart);
    assert_eq!(text(&editor), "a\nb\nc");
    assert_eq!(editor.shown_cursor(), 4);
}

/// 残すカーソルは、置き換えた所より前ならそのまま、後ろなら置き換えた長さの差だけずらし、中なら戻した行の頭
#[test]
fn a_kept_cursor_stays_on_its_character() {
    for (cursor, kept) in [(0, 0), (5, 4), (3, 2)] {
        let mut editor = editor("a\nXY\nc\n", cursor);
        editor.restore(2..5, "b\n", RestoredCursor::Kept);
        assert_eq!(text(&editor), "a\nb\nc\n");
        assert_eq!(editor.shown_cursor(), kept, "{cursor}");
    }
}

/// Visual モードで戻すと、Visual モードを抜ける
#[test]
fn restoring_leaves_visual_mode() {
    let mut editor = editor("a\nX\nc\n", 0);
    type_keys(&mut editor, "vj");
    editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.selection(), 2..2);
}

/// Insert モードで打っている途中に戻すと、打った分と別の段になる（元に戻す 1 回で、戻したことだけを取り消す）。
/// Insert モードのまま
#[test]
fn restoring_while_typing_is_its_own_undo_step() {
    let mut editor = editor("a\nX\nc\n", 0);
    type_keys(&mut editor, "Aw");
    editor.restore(3..5, "b\n", RestoredCursor::LineStart);
    assert_eq!(text(&editor), "aw\nb\nc\n");
    assert_eq!(editor.mode(), ModeKind::Insert);
    type_keys(&mut editor, "\u{1b}u");
    assert_eq!(text(&editor), "aw\nX\nc\n");
}

/// Vim を切っていても、戻して、元に戻す 1 回で前に戻る
#[test]
fn restoring_with_vim_off() {
    let mut editor = plain("a\nX\nc\n", 0);
    editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(text(&editor), "a\nb\nc\n");
    assert_eq!(editor.selection(), 2..2);
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "a\nX\nc\n");
}

// ---- Vim を切ったときの打鍵 ----

/// 文字はそのまま入り、Vim のモードは変わらない
#[test]
fn vim_off_types_characters() {
    let mut editor = plain("", 0);
    for ch in "ix".chars() {
        assert_eq!(press(&mut editor, Key::Char(ch)), Taken::Editor);
    }
    assert_eq!(text(&editor), "ix");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert!(editor.accepts_composition());
}

/// 矢印・Home・End で動く
#[test]
fn vim_off_moves_with_arrows_home_and_end() {
    let mut editor = plain("abc\ndef", 1);
    press(&mut editor, Key::Down);
    assert_eq!(editor.shown_cursor(), 5);
    press(&mut editor, Key::End);
    assert_eq!(editor.shown_cursor(), 7);
    press(&mut editor, Key::Home);
    assert_eq!(editor.shown_cursor(), 4);
    press(&mut editor, Key::Left);
    assert_eq!(editor.shown_cursor(), 3);
}

/// Backspace・Delete・Enter（字下げを続ける）・Tab（字下げの幅の空白）
#[test]
fn vim_off_edits_with_backspace_delete_enter_and_tab() {
    let mut editor = plain("  ab", 3);
    press(&mut editor, Key::Backspace);
    assert_eq!(text(&editor), "  b");
    press(&mut editor, Key::Delete);
    assert_eq!(text(&editor), "  ");
    press(&mut editor, Key::Enter);
    assert_eq!(text(&editor), "  \n  ");
    press(&mut editor, Key::Tab);
    assert_eq!(text(&editor), "  \n      ");
}

/// Shift を押しながらの矢印で、選択を広げる
#[test]
fn vim_off_shift_arrows_extend_the_selection() {
    let mut editor = plain("abc", 0);
    press_with(&mut editor, Key::Right, Modifier::Shift);
    press_with(&mut editor, Key::Right, Modifier::Shift);
    assert_eq!(editor.selection(), 0..2);
    press_with(&mut editor, Key::Home, Modifier::Shift);
    assert_eq!(editor.selection(), 0..0);
    press_with(&mut editor, Key::End, Modifier::Shift);
    assert_eq!(editor.copied_text().as_deref(), Some("abc"));
}

/// Esc は受けない（Vim のモードにしない）
#[test]
fn vim_off_leaves_escape_alone() {
    let mut editor = plain("abc", 0);
    assert_eq!(press(&mut editor, Key::Escape), Taken::Nobody);
}

// ---- 読み取り専用 ----

fn read_only(text: &str) -> Editor {
    let mut editor = editor(text, 0);
    editor.set_editing(Editing::Blocked);
    editor
}

/// Normal モードのキーの編集を止める
#[test]
fn read_only_blocks_a_normal_mode_edit() {
    let mut editor = read_only("abc");
    assert_eq!(press(&mut editor, Key::Char('x')), Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

/// Insert モードに入るのを止める
#[test]
fn read_only_blocks_entering_insert_mode() {
    let mut editor = read_only("abc");
    assert_eq!(press(&mut editor, Key::Char('i')), Taken::Blocked);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert!(!editor.accepts_composition());
}

/// 確定した Ex コマンドの編集を止め、コマンドラインを閉じる
#[test]
fn read_only_blocks_an_ex_edit_and_closes_the_command_line() {
    let mut editor = read_only("abc");
    type_keys(&mut editor, ":s/a/b/");
    assert_eq!(press(&mut editor, Key::Enter), Taken::Blocked);
    assert_eq!(text(&editor), "abc");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

/// カーソルの移動は通す
#[test]
fn read_only_lets_motions_through() {
    let mut editor = read_only("abc");
    assert_eq!(press(&mut editor, Key::Char('l')), Taken::Vim);
    assert_eq!(editor.shown_cursor(), 1);
}

/// 入れ替え（貼り付け・切り取り）を止める
#[test]
fn read_only_blocks_replacing_the_selections() {
    let mut editor = read_only("abc");
    editor.select(&Selections::single(Selection::new(0, 2)));
    assert_eq!(editor.replace_selections("").taken, Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

/// 貼り付けを止める
#[test]
fn read_only_blocks_pasting() {
    let mut editor = read_only("abc");
    assert_eq!(editor.paste("Z").taken, Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

/// Vim の外での元に戻すを止める
#[test]
fn read_only_blocks_undo_outside_vim() {
    let mut editor = editor("abc", 0);
    type_keys(&mut editor, "x");
    editor.set_editing(Editing::Blocked);
    assert_eq!(editor.undo_outside_vim().taken, Taken::Blocked);
    assert_eq!(text(&editor), "bc");
}

/// 変更箇所の印の変更を戻すのを止める
#[test]
fn read_only_blocks_restoring() {
    let mut editor = read_only("a\nX\n");
    let pressed = editor.restore(2..4, "b\n", RestoredCursor::LineStart);
    assert_eq!(pressed.taken, Taken::Blocked);
    assert_eq!(text(&editor), "a\nX\n");
}

/// Vim の `u` を止める
#[test]
fn read_only_blocks_vim_undo() {
    let mut editor = editor("abc", 0);
    type_keys(&mut editor, "x");
    editor.set_editing(Editing::Blocked);
    assert_eq!(press(&mut editor, Key::Char('u')), Taken::Blocked);
    assert_eq!(text(&editor), "bc");
}

/// IME の確定は受けない（受け口も登録しない）
#[test]
fn read_only_ignores_a_committed_composition() {
    let mut editor = editor("abc", 0);
    type_keys(&mut editor, "i");
    editor.set_editing(Editing::Blocked);
    editor.compose("か");
    editor.commit("か", Millis(0));
    assert_eq!(text(&editor), "abc");
}

/// Insert モードに入ったあとで止めたら、打った文字を止める
#[test]
fn read_only_blocks_typing_in_insert_mode() {
    let mut editor = editor("abc", 0);
    type_keys(&mut editor, "i");
    editor.set_editing(Editing::Blocked);
    assert_eq!(press(&mut editor, Key::Char('x')), Taken::Blocked);
    assert_eq!(press(&mut editor, Key::Delete), Taken::Blocked);
    assert_eq!(text(&editor), "abc");
}

/// Vim を切っていても、打った文字を止める。矢印は通す
#[test]
fn read_only_with_vim_off_blocks_typing_but_not_arrows() {
    let mut editor = plain("abc", 0);
    editor.set_editing(Editing::Blocked);
    assert_eq!(press(&mut editor, Key::Char('x')), Taken::Blocked);
    assert_eq!(press(&mut editor, Key::Right), Taken::Editor);
    assert_eq!(text(&editor), "abc");
    assert_eq!(editor.shown_cursor(), 1);
}

// ---- 複数のカーソルの打鍵 ----

/// Backspace はどのカーソルにも当たる
#[test]
fn backspace_reaches_every_cursor() {
    let mut editor = editor("ab\ncd", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[1, 4]));
    press(&mut editor, Key::Backspace);
    assert_eq!(text(&editor), "b\nd");
    assert_eq!(ranges(&editor), [0..0, 2..2]);
}

/// Vim の Insert モードの Delete は、Vim が主のカーソルで決めた消し方を、どのカーソルにも当てる（行末なら次の行を
/// つなぐ）
#[test]
fn vim_insert_delete_reaches_every_cursor() {
    let mut editor = editor("ab\ncd", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[0, 3]));
    press(&mut editor, Key::Delete);
    assert_eq!(text(&editor), "b\nd");
    assert_eq!(ranges(&editor), [0..0, 2..2]);
    editor.select(&cursors(&[1, 2]));
    press(&mut editor, Key::Delete);
    assert_eq!(text(&editor), "b");
    assert_eq!(ranges(&editor), vec![1..1]);
}

/// 入力の始まりより前を消す Insert モードの Backspace も、どのカーソルにも当たる
#[test]
fn vim_insert_backspace_before_typing_reaches_every_cursor() {
    let mut editor = editor("ab\ncd", 1);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[1, 4]));
    press(&mut editor, Key::Backspace);
    assert_eq!(text(&editor), "b\nd");
    assert_eq!(ranges(&editor), [0..0, 2..2]);
}

/// Insert モードの字下げの中の Backspace は、どのカーソルでも 1 つ前の字下げの幅の倍数の列まで消す
#[test]
fn vim_insert_backspace_in_indent_reaches_every_cursor() {
    let mut editor = editor("        a\n      b", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[8, 16]));
    press(&mut editor, Key::Backspace);
    assert_eq!(text(&editor), "    a\n    b");
    assert_eq!(ranges(&editor), [4..4, 10..10]);
}

/// Insert モードの Tab は、どのカーソルにも、そのカーソルから次の字下げの位置までの空白を入れる
#[test]
fn vim_insert_tab_reaches_every_cursor() {
    let mut editor = editor("a\nbc", 0);
    type_keys(&mut editor, "a");
    editor.select(&cursors(&[1, 4]));
    press(&mut editor, Key::Tab);
    assert_eq!(text(&editor), "a   \nbc  ");
    assert_eq!(ranges(&editor), [4..4, 9..9]);
}

/// 自動で入れた字下げに何も打たずに Insert モードで改行したら、どのカーソルでも、改行した行の字下げを消す
#[test]
fn vim_insert_enter_strips_the_indent_at_every_cursor() {
    let mut editor = editor("  a\n  b", 0);
    type_keys(&mut editor, "A");
    editor.select(&cursors(&[3, 7]));
    type_keys(&mut editor, "\r");
    assert_eq!(text(&editor), "  a\n  \n  b\n  ");
    assert_eq!(ranges(&editor), [6..6, 13..13]);
    type_keys(&mut editor, "\r");
    assert_eq!(text(&editor), "  a\n\n  \n  b\n\n  ");
    assert_eq!(ranges(&editor), [7..7, 15..15]);
}

/// 主のカーソルの行が字下げだけでも、行の途中で改行したカーソルの行の字下げは消さない（1 つのカーソルで行の途中で
/// 改行したときと同じ）
#[test]
fn vim_insert_enter_keeps_the_indent_where_the_line_goes_on() {
    let mut editor = editor("  foo\n  foo.bar\n", 2);
    type_keys(&mut editor, "i");
    let words = vec![Selection::new(2, 5), Selection::new(8, 11)];
    editor.select(&Selections::new(words, 0).expect("two selections"));
    type_keys(&mut editor, "\r\rx");
    assert_eq!(text(&editor), "  \n\n  x\n  \n  \n  x.bar\n");
}

/// Insert モードの Enter は、どのカーソルでも、カーソルの後ろの空白を消してから改行する（字下げはカーソルの前まで）
#[test]
fn vim_insert_enter_removes_the_blanks_after_every_cursor() {
    let mut editor = editor("a  b\n  c  d", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[1, 8]));
    type_keys(&mut editor, "\r");
    assert_eq!(text(&editor), "a\nb\n  c\n  d");
    assert_eq!(ranges(&editor), [2..2, 10..10]);
}

/// Insert モードの `Ctrl-W` は、どのカーソルでも、そのカーソルの前の 1 語を消す。1 回の元に戻すで全部戻る
#[test]
fn vim_insert_ctrl_w_reaches_every_cursor() {
    let mut editor = editor("foo bar\nbaz qux", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[7, 15]));
    press_with(&mut editor, Key::Char('w'), Modifier::Control);
    assert_eq!(text(&editor), "foo \nbaz ");
    assert_eq!(ranges(&editor), [4..4, 9..9]);
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "foo bar\nbaz qux");
}

/// Insert モードの `Ctrl-W` は、どのカーソルでも、そのカーソルの前に打った所で 1 度止まり、もう 1 度押せばその先も
/// 消す
#[test]
fn vim_insert_ctrl_w_stops_where_typing_started_at_every_cursor() {
    let mut editor = editor("ab\ncd", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[2, 5]));
    type_keys(&mut editor, "xy");
    assert_eq!(text(&editor), "abxy\ncdxy");
    press_with(&mut editor, Key::Char('w'), Modifier::Control);
    assert_eq!(text(&editor), "ab\ncd");
    assert_eq!(ranges(&editor), [2..2, 5..5]);
    press_with(&mut editor, Key::Char('w'), Modifier::Control);
    assert_eq!(text(&editor), "\n");
    assert_eq!(ranges(&editor), [0..0, 1..1]);
}

/// Insert モードの `Ctrl-U` は、どのカーソルでも、その行で打った分を消し、打った分がなければ字下げの終わり（字下げの
/// 中なら行頭）まで消す。1 回の元に戻すで、全部のカーソルの分が戻る
#[test]
fn vim_insert_ctrl_u_reaches_every_cursor() {
    let mut editor = editor("  ab\n  cd", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[4, 9]));
    type_keys(&mut editor, "x");
    press_with(&mut editor, Key::Char('u'), Modifier::Control);
    assert_eq!(text(&editor), "  ab\n  cd");
    assert_eq!(ranges(&editor), [4..4, 9..9]);
    press_with(&mut editor, Key::Char('u'), Modifier::Control);
    assert_eq!(text(&editor), "  \n  ");
    assert_eq!(ranges(&editor), [2..2, 5..5]);
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "  ab\n  cd");
}

/// Insert モードを抜ける打鍵（`jk`）は、どのカーソルの前からも打った 1 文字目を消し、カーソルを 1 つにする
#[test]
fn an_escape_sequence_erases_at_every_cursor() {
    let mut editor = editor("ab\ncd", 0);
    type_keys(&mut editor, "i");
    editor.select(&cursors(&[0, 3]));
    type_keys(&mut editor, "jk");
    assert_eq!(text(&editor), "ab\ncd");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(ranges(&editor).len(), 1);
}

/// Delete はどのカーソルにも当たる（Vim を切っているとき）
#[test]
fn delete_reaches_every_cursor() {
    let mut editor = plain("ab\ncd", 0);
    editor.select(&cursors(&[0, 3]));
    press(&mut editor, Key::Delete);
    assert_eq!(text(&editor), "b\nd");
}

/// Enter はどのカーソルでも改行し、その行の字下げを続ける（Vim を切っているとき）
#[test]
fn enter_reaches_every_cursor() {
    let mut editor = plain(" a\n b", 0);
    editor.select(&cursors(&[2, 5]));
    press(&mut editor, Key::Enter);
    assert_eq!(text(&editor), " a\n \n b\n ");
}

/// Vim を切っているときの Enter は、カーソルの後ろの空白を残し、行の字下げを次の行にも入れる
#[test]
fn vim_off_enter_keeps_the_blanks_after_the_cursor() {
    let mut editor = plain("  a  b", 3);
    press(&mut editor, Key::Enter);
    assert_eq!(text(&editor), "  a\n    b");
}

/// 矢印はどのカーソルも動かす
#[test]
fn arrows_move_every_cursor() {
    let mut editor = plain("ab\ncd", 0);
    editor.select(&cursors(&[1, 4]));
    press(&mut editor, Key::Left);
    assert_eq!(ranges(&editor), [0..0, 3..3]);
}

// ---- コマンドラインの読み口と取り消し ----

/// `:` のあとに打った文字列を、種類と一緒に読める
#[test]
fn command_line_reads_what_is_typed_after_a_colon() {
    let mut editor = editor("a,b\n", 0);
    type_keys(&mut editor, ":B11");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "B11")));
}

/// 検索のコマンドラインも、種類で `:` と見分けられる
#[test]
fn command_line_reads_a_search_with_its_kind() {
    let mut editor = editor("ab\n", 0);
    type_keys(&mut editor, "/ab");
    assert_eq!(
        editor.command_line(),
        Some((CommandLineKind::SearchForward, "ab"))
    );
}

/// Visual モードの `:` は、Vim が入れておく範囲から打ち始める
#[test]
fn command_line_starts_from_the_range_put_in_visual_mode() {
    let mut editor = editor("ab\n", 0);
    type_keys(&mut editor, "v:");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "'<,'>")));
}

/// コマンドラインのモードでなければ、読めるものはない
#[test]
fn command_line_is_none_outside_the_command_line() {
    let mut editor = editor("ab\n", 0);
    assert_eq!(editor.command_line(), None);
    type_keys(&mut editor, ":ab\u{1b}");
    assert_eq!(editor.command_line(), None);
    type_keys(&mut editor, "i");
    assert_eq!(editor.command_line(), None);
}

/// 取り消すと、打ったコマンドを実行せずに閉じ、Normal モードに戻る
#[test]
fn cancel_command_line_closes_without_running_it() {
    let mut editor = editor("one\ntwo\n", 0);
    type_keys(&mut editor, ":d");
    let requests = editor.cancel_command_line();
    assert_eq!(text(&editor), "one\ntwo\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.command_line(), None);
    assert_eq!(requests, []);
}

/// 検索の途中で取り消すと、探す前の所にカーソルが戻る（Esc と同じ）
#[test]
fn cancel_command_line_puts_the_cursor_back_after_a_search() {
    let mut editor = editor("one two three\n", 0);
    type_keys(&mut editor, "/two");
    editor.cancel_command_line();
    assert_eq!(editor.selection(), 0..0);
}

/// 取り消したあとの `:` は、空から打ち始める
#[test]
fn cancel_command_line_forgets_what_was_typed() {
    let mut editor = editor("ab\n", 0);
    type_keys(&mut editor, ":abc");
    editor.cancel_command_line();
    type_keys(&mut editor, ":");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "")));
}

/// コマンドラインのモードでなければ、取り消しても何も変えない
#[test]
fn cancel_command_line_outside_the_command_line_does_nothing() {
    let mut editor = editor("one two\n", 4);
    type_keys(&mut editor, "vl");
    let requests = editor.cancel_command_line();
    assert_eq!(requests, []);
    assert_eq!(editor.mode(), ModeKind::Visual);
    assert_eq!(editor.selection(), 4..6);
}

// ---- Normal モードに戻す（`Event::Activated`） ----

/// 打ちかけの回数を捨てる
#[test]
fn activated_drops_a_pending_count() {
    let mut editor = editor("one two\n", 0);
    type_keys(&mut editor, "3");
    let _ = editor.handle(Event::Activated);
    type_keys(&mut editor, "x");
    assert_eq!(text(&editor), "ne two\n");
}

/// 打ちかけのオペレータを捨てる
#[test]
fn activated_drops_a_pending_operator() {
    let mut editor = editor("one two\n", 0);
    type_keys(&mut editor, "d");
    let _ = editor.handle(Event::Activated);
    type_keys(&mut editor, "w");
    assert_eq!(text(&editor), "one two\n");
    assert_eq!(editor.selection(), 4..4);
}

/// Visual モードを抜け、選択をなくす
#[test]
fn activated_leaves_visual_mode() {
    let mut editor = editor("one two\n", 4);
    type_keys(&mut editor, "vl");
    let _ = editor.handle(Event::Activated);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert!(editor.selection().is_empty());
}

/// コマンドラインを閉じる（打った文字列は残らない）
#[test]
fn activated_closes_the_command_line() {
    let mut editor = editor("ab\n", 0);
    type_keys(&mut editor, ":abc");
    let _ = editor.handle(Event::Activated);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.command_line(), None);
    type_keys(&mut editor, ":");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "")));
}

/// Insert モードの途中なら、そこまでの入力を 1 回の編集として閉じる（このあとの編集とは別の段）
#[test]
fn activated_closes_insert_input_as_one_edit() {
    let mut editor = editor("one\n", 0);
    type_keys(&mut editor, "Aab");
    let _ = editor.handle(Event::Activated);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(text(&editor), "oneab\n");
    type_keys(&mut editor, "x");
    type_keys(&mut editor, "u");
    assert_eq!(text(&editor), "oneab\n");
    type_keys(&mut editor, "u");
    assert_eq!(text(&editor), "one\n");
}
