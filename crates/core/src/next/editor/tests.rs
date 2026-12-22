//! `Editor` の入口: だれがキーを受けたか・呼ぶ側に頼むもの・設定と画面・保存と読み直し・IME・モードの切り替え・ログの
//! 口。Vim のキーの動きは `next::tests` にある

use std::cell::Cell;

use super::{Editing, Editor, KeyStyle, Taken, VimHandled, VimInput};
use crate::config::{EscapeSequence, TabWidth};
use crate::key::Millis;
use crate::layout::screen::{ScreenRows, Viewport, VisibleLines};
use crate::layout::soft_wrap::ScreenRow;
use crate::layout::view::{CursorShape, SelectionShape};
use crate::mode::ModeKind;
use crate::next::command::CommandLineKind;
use crate::next::ex::{AppRequest, Overwrite};
use crate::next::machine;
use crate::next::notice::Notice;
use crate::next::parse::tests::inputs;
use crate::next::state::Settings;
use crate::next::step::Effect;
use crate::text::history::Revision;
use crate::text::{RopeText, Selection, Selections, TextChanges, TextSource as _};

/// `|` の所にカーソルを置いた、Vim の Normal モードのエディタ
pub(super) fn editor(marked: &str) -> Editor {
    editor_with(marked, Settings::default())
}

pub(super) fn editor_with(marked: &str, settings: Settings) -> Editor {
    let cursor = marked.find('|').unwrap_or(0);
    Editor::new(
        RopeText::new(&marked.replacen('|', "", 1)),
        cursor,
        settings,
    )
}

/// Vim を切ったエディタ
pub(super) fn plain(marked: &str) -> Editor {
    let mut editor = editor(marked);
    editor.set_key_style(KeyStyle::Plain);
    // Vim の Normal モードでは置けない所（行末）にも置く
    editor.place_cursor(marked.find('|').unwrap_or(0));
    editor
}

/// Vim の書き方のキーの列を押し、最後のキーをだれが受けたかを返す
pub(super) fn keys(editor: &mut Editor, keys: &str) -> Taken {
    let mut taken = Taken::Nobody;
    for input in inputs(keys) {
        taken = editor.press(input).taken;
    }
    taken
}

/// Vim の書き方のキーの列を押し、呼ぶ側に頼まれたものを集める
pub(super) fn requests(editor: &mut Editor, keys: &str) -> Vec<Effect> {
    let pressed = inputs(keys).into_iter();
    pressed
        .flat_map(|input| editor.press(input).requests)
        .collect()
}

pub(super) fn text(editor: &Editor) -> String {
    editor.text().whole().into_owned()
}

/// 描くカーソルの所に `|` を入れたテキスト
pub(super) fn marked(editor: &Editor) -> String {
    let mut text = text(editor);
    text.insert(editor.shown_cursor(), '|');
    text
}

/// 選択の一覧の両端（起点・動く側）
pub(super) fn ends(selections: &Selections) -> Vec<(usize, usize)> {
    let all = selections.as_slice().iter();
    all.map(|one| (one.anchor(), one.head())).collect()
}

/// カーソルの一覧
pub(super) fn cursors(at: &[usize]) -> Selections {
    let all = at.iter().map(|&at| Selection::cursor(at)).collect();
    Selections::new(all, 0).expect("カーソルが 1 つ以上ある")
}

pub(super) fn one(anchor: usize, head: usize) -> Selections {
    Selections::single(Selection::new(anchor, head))
}

// MARK: キーと頼みごと

#[test]
fn a_write_command_comes_back_as_a_request() {
    let mut editor = editor("|abc\n");
    keys(&mut editor, ":w");
    assert_eq!(
        requests(&mut editor, "<CR>"),
        [
            Effect::App(AppRequest::Write(Overwrite::Unforced)),
            Effect::CloseCommandLine,
        ]
    );
}

#[test]
fn a_search_that_finds_nothing_comes_back_as_a_notice() {
    let mut editor = editor("|abc\n");
    keys(&mut editor, "/x");
    assert!(
        requests(&mut editor, "<CR>")
            .contains(&Effect::Notify(Notice::PatternNotFound("x".into())))
    );
}

/// クリップボードに写すものには、ヤンクした範囲を添える（差分の一覧が、写さない行を除く）
#[test]
fn a_yank_tells_where_the_copied_text_comes_from() {
    let mut editor = editor("ab |cd\nef\n");
    assert_eq!(
        requests(&mut editor, "\"+yy"),
        [Effect::CopyToClipboard {
            text: "ab cd\n".into(),
            from: vec![0..5; 1],
        }]
    );
}

#[test]
fn a_block_yank_tells_the_range_on_every_line() {
    let mut editor = editor("a|bc\ndef\n");
    assert_eq!(
        requests(&mut editor, "<C-v>j\"+y"),
        [Effect::CopyToClipboard {
            text: "b\ne".into(),
            from: vec![1..2, 5..6],
        }]
    );
}

#[test]
fn vim_takes_normal_and_typed_keys() {
    let mut editor = editor("|abc\n");
    assert_eq!(keys(&mut editor, "x"), Taken::Vim);
    assert_eq!(keys(&mut editor, "ia"), Taken::Vim);
    assert_eq!(text(&editor), "abc\n");
}

#[test]
fn the_command_line_takes_its_keys() {
    let mut editor = editor("|abc\n");
    assert_eq!(keys(&mut editor, ":"), Taken::Vim);
    assert_eq!(keys(&mut editor, "a"), Taken::CommandLine);
    assert_eq!(keys(&mut editor, "<Left>"), Taken::CommandLine);
    assert_eq!(keys(&mut editor, "<D-s>"), Taken::Nobody);
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "a")));
}

#[test]
fn nobody_takes_a_key_without_a_meaning() {
    let mut editor = editor("|abc\n");
    assert_eq!(keys(&mut editor, "<Del>"), Taken::Nobody);
    keys(&mut editor, "i");
    assert_eq!(keys(&mut editor, "<D-s>"), Taken::Nobody);
    assert_eq!(marked(&editor), "|abc\n");
}

/// Normal モードの Shift と矢印は、選択を始めて広げる
#[test]
fn shift_arrows_select_in_normal_mode() {
    let mut editor = editor("|abcd\n");
    assert_eq!(keys(&mut editor, "<S-Right>"), Taken::Vim);
    assert_eq!(editor.mode(), ModeKind::Visual);
    assert_eq!(editor.selection(), 0..2);
    keys(&mut editor, "<S-Right>");
    assert_eq!(editor.selection(), 0..3);
}

#[test]
fn shift_arrows_after_an_operator_are_not_taken() {
    let mut editor = editor("|abcd\n");
    keys(&mut editor, "d");
    assert_eq!(keys(&mut editor, "<S-Right>"), Taken::Nobody);
    assert_eq!(text(&editor), "abcd\n");
}

#[test]
fn the_key_guide_waits_for_the_next_key() {
    let mut editor = editor("|abc\n");
    assert_eq!(editor.key_guide(), None);
    keys(&mut editor, "g");
    assert!(editor.key_guide().is_some());
}

// MARK: ログの口

thread_local! {
    static HANDLED: Cell<usize> = const { Cell::new(0) };
    static RAN: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// 渡したものごとに 1 回だけ、前後のモードと、当たった Ex コマンドの決まった名前を知らせる
#[test]
fn every_input_is_told_with_the_modes_and_the_command_that_ran() {
    fn record(handled: &VimHandled<'_>) {
        HANDLED.set(HANDLED.get() + 1);
        if matches!(handled.input, VimInput::CommandLineSubmitted(_)) {
            assert_eq!(handled.before, ModeKind::CommandLine);
            assert_eq!(handled.after, ModeKind::Normal);
            assert_eq!(handled.command_line, Some(CommandLineKind::Ex));
            assert_eq!(handled.outcome.taken, machine::Taken::Done);
            RAN.set(handled.ran_ex);
        }
    }
    let mut editor = editor("|one\ntwo\n");
    editor.on_vim_handled(record);
    keys(&mut editor, ":");
    editor.submit_command_line("s/one/1/");
    assert_eq!(HANDLED.get(), 2);
    assert_eq!(RAN.get(), Some("s"));
}

// MARK: 描く選択とカーソル

#[test]
fn a_visual_selection_is_drawn_from_the_anchor_to_the_cursor() {
    let mut editor = editor("|あいう\n");
    keys(&mut editor, "vl");
    assert_eq!(editor.selection(), 0..6);
    assert_eq!(ends(&editor.drawn_selections()), [(0, 3)]);
    assert_eq!(editor.selection_shape(), SelectionShape::Inclusive);
    assert_eq!(editor.shown_cursor(), 3);
}

#[test]
fn a_linewise_selection_is_drawn_as_lines() {
    let mut editor = editor("a|b\ncd\n");
    keys(&mut editor, "Vj");
    assert_eq!(ends(&editor.drawn_selections()), [(1, 4)]);
    assert_eq!(editor.selection_shape(), SelectionShape::Lines);
}

/// 矩形は行ごと。カーソルの側が動く側の端で、矩形に届かない行は描かない
#[test]
fn a_block_is_drawn_on_the_lines_it_reaches() {
    let mut editor = editor("ab|cd\n\nabcd\n");
    keys(&mut editor, "<C-v>jjh");
    assert_eq!(ends(&editor.drawn_selections()), [(2, 1), (8, 7)]);
    assert_eq!(editor.shown_cursor(), 7);
    assert_eq!(editor.block_selections(), [1..3, 7..9]);
    assert_eq!(editor.copied_text().as_deref(), Some("bc\nbc"));
}

/// 矩形のカーソルが空の行にあれば、そこにもカーソルを描く
#[test]
fn a_block_draws_the_cursor_on_an_empty_line() {
    let mut editor = editor("a|b\n\n");
    keys(&mut editor, "<C-v>j");
    let drawn = editor.drawn_selections();
    assert_eq!(drawn.primary(), Selection::cursor(3));
}

/// Visual モードから開いた `:` の間も、選んだ行を塗ったままにする
#[test]
fn the_selection_stays_drawn_while_a_command_line_is_open() {
    let mut editor = editor("|ab\ncd\n");
    keys(&mut editor, "Vj:");
    assert_eq!(editor.selection_shape(), SelectionShape::Lines);
    assert_eq!(ends(&editor.drawn_selections()), [(0, 3)]);
}

#[test]
fn the_cursor_shape_follows_the_mode() {
    let mut editor = editor("|ab\n");
    assert_eq!(editor.cursor_shape(), CursorShape::Block);
    keys(&mut editor, "i");
    assert_eq!(editor.cursor_shape(), CursorShape::Bar);
    keys(&mut editor, "<Esc>R");
    assert_eq!(editor.cursor_shape(), CursorShape::Underline);
    editor.set_key_style(KeyStyle::Plain);
    assert_eq!(editor.cursor_shape(), CursorShape::Bar);
}

// MARK: 設定と画面

#[test]
fn changed_settings_take_effect_from_the_next_key() {
    let mut editor = editor("|a");
    editor.set_settings(Settings {
        shift_width: TabWidth::new(2).expect("幅の範囲の中"),
        ..Settings::default()
    });
    keys(&mut editor, ">>");
    assert_eq!(text(&editor), "  a");
}

/// Vim を切ると、打っていた分を閉じてその所で打ち続け、戻すと Normal モードから始まる
#[test]
fn switching_the_key_style_keeps_the_cursor() {
    let mut editor = editor("a|bc\n");
    keys(&mut editor, "iX");
    editor.set_key_style(KeyStyle::Plain);
    keys(&mut editor, "Y");
    assert_eq!(marked(&editor), "aXY|bc\n");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "aXbc\n");
    editor.set_key_style(KeyStyle::Vim);
    assert_eq!(editor.mode(), ModeKind::Normal);
}

#[test]
fn bracket_c_moves_to_the_change_starts_given() {
    let mut editor = editor("|a\nb\nc\nd\n");
    editor.set_change_starts(vec![1, 3]);
    keys(&mut editor, "]c]c");
    assert_eq!(marked(&editor), "a\nb\nc\n|d\n");
    keys(&mut editor, "[c");
    assert_eq!(marked(&editor), "a\n|b\nc\nd\n");
}

#[test]
fn the_screen_sets_the_lines_h_and_l_reach() {
    let mut editor = editor(&"x\n".repeat(20));
    let viewport = Viewport {
        visible_lines: VisibleLines::from_rows(5..=9, false),
        page_lines: 5,
        scroll_margin: 0,
    };
    editor.set_screen(viewport, None);
    keys(&mut editor, "L");
    assert_eq!(editor.shown_cursor(), 18);
    keys(&mut editor, "H");
    assert_eq!(editor.shown_cursor(), 10);
}

/// 4 文字ごとの段
struct FourColumns;

impl ScreenRows for FourColumns {
    fn rows(&self, _line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let starts = (0..text.len().max(1)).step_by(4);
        Some(starts.map(|start| ScreenRow { start, indent: 0 }).collect())
    }
}

#[test]
fn the_screen_rows_drive_gj() {
    let mut editor = editor("|abcdefgh\nx");
    editor.set_screen(Viewport::default(), Some(Box::new(FourColumns)));
    keys(&mut editor, "gj");
    assert_eq!(editor.shown_cursor(), 4);
}

/// 変更の一覧は、当てた編集を、取り出すまでためる
#[test]
fn take_changes_lists_the_edits_since_the_last_take() {
    let mut editor = editor("one\n|two\n");
    keys(&mut editor, "x");
    let count = |changes| match changes {
        TextChanges::Each(changes) => Some(changes.len()),
        TextChanges::All => None,
    };
    assert_eq!(count(editor.take_changes()), Some(1));
    assert_eq!(count(editor.take_changes()), Some(0));
}

// MARK: 保存と読み直し

/// 呼ぶ側の保存と同じ順で、終わりに改行を足して保存したことにする。保存した版を返す
fn save_adding_final_newline(editor: &mut Editor) -> Revision {
    editor.seal();
    editor.append_final_newline();
    editor.seal()
}

/// 保存で足した終わりの改行は、前の編集と別の 1 段で、カーソルは動かない。保存した版は、足した改行まで入れた版
#[test]
fn the_added_final_newline_is_one_step() {
    let mut editor = editor("ab\n|cd");
    keys(&mut editor, "xggl");
    let saved = save_adding_final_newline(&mut editor);
    assert_eq!(marked(&editor), "a|b\nd\n");
    assert_eq!(editor.revision(), saved);
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "ab\nd");
    assert_ne!(editor.revision(), saved);
    keys(&mut editor, "<C-r>");
    assert_eq!(editor.revision(), saved);
}

#[test]
fn the_added_final_newline_keeps_every_selection_and_its_direction() {
    let mut editor = plain("aa bb cc dd");
    let list = vec![
        Selection::new(0, 2),
        Selection::new(5, 3),
        Selection::new(9, 11),
    ];
    let selections = Selections::new(list, 1).expect("選択がある");
    editor.select(&selections);
    save_adding_final_newline(&mut editor);
    assert_eq!(text(&editor), "aa bb cc dd\n");
    assert_eq!(editor.buffer().selections(), &selections);
}

/// 打っている途中の保存で足した改行は、打っている段に入り、`.` で繰り返す入力も区切らない
#[test]
fn saving_while_typing_keeps_the_step_and_the_repeat() {
    let mut editor = editor("|x");
    keys(&mut editor, "3Aab");
    save_adding_final_newline(&mut editor);
    assert_eq!(marked(&editor), "xab|\n");
    keys(&mut editor, "c<Esc>");
    assert_eq!(text(&editor), "xabcabcabc\n");
    keys(&mut editor, ".");
    assert_eq!(text(&editor), "xabcabcabcabcabcabc\n");
    keys(&mut editor, "uu");
    assert_eq!(text(&editor), "x");
}

/// 読み直しは、読み取り専用でも全体を置き換える 1 段
#[test]
fn reloading_replaces_the_whole_text_in_one_step() {
    let mut editor = editor("|ab\ncd");
    keys(&mut editor, "x");
    editor.set_editing(Editing::Blocked);
    editor.reload("new\n");
    assert_eq!(text(&editor), "new\n");
    editor.set_editing(Editing::Allowed);
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "b\ncd");
}

/// 打っている途中の読み直しは、前後に打った分と別の段で、入力もそこで区切る
#[test]
fn reloading_while_typing_is_a_step_of_its_own() {
    let mut editor = editor("|one\n");
    keys(&mut editor, "iabc");
    editor.reload("two\n");
    editor.place_cursor(3);
    keys(&mut editor, "x<Esc>");
    assert_eq!(text(&editor), "twox\n");
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "two\n");
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "abcone\n");
}

/// 読み直しても、印は同じ行に残る
#[test]
fn reloading_keeps_the_marks_on_their_lines() {
    let mut editor = editor("a\n|b\nc\n");
    keys(&mut editor, "magg");
    editor.reload("x\ny\nz\n");
    editor.place_cursor(0);
    keys(&mut editor, "'a");
    assert_eq!(marked(&editor), "x\n|y\nz\n");
}

/// コマンドラインを打っている途中に読み直しても、閉じない
#[test]
fn reloading_keeps_the_command_line_open() {
    let mut editor = editor("|a\n");
    keys(&mut editor, ":ab");
    editor.reload("x\ny\n");
    editor.place_cursor(2);
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "ab")));
    keys(&mut editor, "<Esc>x");
    assert_eq!(text(&editor), "x\n\n");
}

// MARK: IME

/// 変換中の文字はテキストに見せるだけで、確定した文字が打った文字になる
#[test]
fn a_composition_is_typed_when_committed() {
    let mut editor = editor("|ab\n");
    keys(&mut editor, "a");
    editor.compose("か");
    assert_eq!(marked(&editor), "aか|b\n");
    editor.commit("火", Millis(0));
    assert!(editor.composition().is_none());
    keys(&mut editor, "<Esc>");
    assert_eq!(text(&editor), "a火b\n");
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "ab\n");
}

#[test]
fn a_cancelled_composition_leaves_nothing() {
    let mut editor = editor("|ab\n");
    keys(&mut editor, "i");
    editor.compose("か");
    editor.cancel_composition();
    assert_eq!(marked(&editor), "|ab\n");
}

/// 変換の途中なら、保存の終わりの改行を足さず、変換もそのまま
#[test]
fn no_final_newline_is_added_while_composing() {
    let mut editor = editor("a|b");
    keys(&mut editor, "A");
    editor.compose("か");
    editor.append_final_newline();
    assert_eq!(text(&editor), "abか");
    editor.cancel_composition();
    assert_eq!(text(&editor), "ab");
}

/// 変換中にほかのキーを押したら、先に確定する
#[test]
fn a_key_commits_the_composition_first() {
    let mut editor = editor("|ab\n");
    keys(&mut editor, "i");
    editor.compose("か");
    keys(&mut editor, "<Esc>");
    assert_eq!(text(&editor), "かab\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
}

/// 抜ける 2 文字の 2 文字目を確定したら、打つモードを抜け、残りは打たない
#[test]
fn an_escape_sequence_in_a_commit_drops_the_rest() {
    let settings = Settings {
        escape_sequences: vec![EscapeSequence::new('j', 'k')],
        ..Settings::default()
    };
    let mut editor = editor_with("|ab\n", settings);
    keys(&mut editor, "ij");
    editor.commit("kx", Millis(100));
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(text(&editor), "ab\n");
}

/// 抜ける 2 文字を 1 回で確定しても、打ったのと同じに抜ける
#[test]
fn an_escape_sequence_committed_at_once_leaves_typing() {
    let settings = Settings {
        escape_sequences: vec![EscapeSequence::new('j', 'k')],
        ..Settings::default()
    };
    let mut editor = editor_with("|ab\n", settings);
    keys(&mut editor, "i");
    editor.commit("jk", Millis(100));
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(text(&editor), "ab\n");
}

#[test]
fn normal_mode_takes_no_composition() {
    let mut editor = editor("|ab\n");
    assert!(!editor.accepts_composition());
    editor.compose("か");
    editor.commit("か", Millis(0));
    assert_eq!(text(&editor), "ab\n");
}

/// 止めたら、変換中の文字を取り消す
#[test]
fn blocking_the_edits_cancels_the_composition() {
    let mut editor = editor("|ab\n");
    keys(&mut editor, "i");
    editor.compose("か");
    editor.set_editing(Editing::Blocked);
    assert_eq!(text(&editor), "ab\n");
    assert!(!editor.accepts_composition());
}

// MARK: Normal モードに戻す

#[test]
fn returning_to_normal_drops_a_pending_operator() {
    let mut editor = editor("|one two\n");
    keys(&mut editor, "3d");
    editor.return_to_normal();
    keys(&mut editor, "w");
    assert_eq!(marked(&editor), "one |two\n");
}

#[test]
fn returning_to_normal_leaves_visual_mode() {
    let mut editor = editor("one |two\n");
    keys(&mut editor, "vl");
    editor.return_to_normal();
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert!(editor.selection().is_empty());
}

#[test]
fn returning_to_normal_closes_the_command_line() {
    let mut editor = editor("|ab\n");
    keys(&mut editor, ":abc");
    assert_eq!(editor.return_to_normal(), [Effect::CloseCommandLine]);
    assert_eq!(editor.mode(), ModeKind::Normal);
    keys(&mut editor, ":");
    assert_eq!(editor.command_line(), Some((CommandLineKind::Ex, "")));
}

/// 打っている途中なら、そこまでを 1 段として閉じる
#[test]
fn returning_to_normal_closes_the_typed_step() {
    let mut editor = editor("|one\n");
    keys(&mut editor, "Aab");
    editor.return_to_normal();
    assert_eq!(editor.mode(), ModeKind::Normal);
    keys(&mut editor, "xu");
    assert_eq!(text(&editor), "oneab\n");
    keys(&mut editor, "u");
    assert_eq!(text(&editor), "one\n");
}

/// 止めているなら、打つモードを抜けるときに `o` が入れた字下げを消さない（テキストを変えない）
#[test]
fn returning_to_normal_while_blocked_keeps_the_text() {
    let mut editor = editor("  |a\n");
    keys(&mut editor, "o");
    editor.set_editing(Editing::Blocked);
    editor.return_to_normal();
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(text(&editor), "  a\n  \n");
}

/// `Ctrl-O` のあとでも、打つモードに戻らない
#[test]
fn returning_to_normal_after_ctrl_o_does_not_resume_typing() {
    let mut editor = editor("|one\n");
    keys(&mut editor, "i<C-o>v");
    editor.return_to_normal();
    assert_eq!(editor.mode(), ModeKind::Normal);
}
