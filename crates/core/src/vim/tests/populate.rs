//! 読み込み中のタブ（仮の画面）に、読んだ中身を入れたとき（[`crate::vim::Vim::text_populated`]）。
//!
//! 画面を作り直さないので、空の中身で始めたモード・打ちかけのキー・開いているコマンドラインは、読んだ中身で続く。
//! 空の中身で覚えた場所（マーク・ジャンプの一覧・直前の Visual の選択）は捨てる。

use super::Harness;
use crate::text::StringText;
use crate::vim::jumplist::JumpList;
use crate::vim::{Event, ModeKind, VimEffect};

/// Shell と同じく、中身を入れてカーソルを置き、Vim に知らせて、返ったカーソルか選択に置く（返った依頼を返す）
fn populate(vim: &mut Harness, text: &str, cursor: usize) -> Vec<VimEffect> {
    let text = StringText::new(text.to_string());
    vim.text = text.clone();
    vim.selection = cursor..cursor;
    let effects = vim.vim.text_populated(&text, cursor);
    for effect in &effects {
        match effect {
            VimEffect::MoveCursor(at) => vim.selection = *at..*at,
            VimEffect::Select(range) => vim.selection = range.clone(),
            VimEffect::SelectBlock(ranges) => {
                vim.selection = ranges[0].clone();
                vim.block_selections.clone_from(ranges);
            }
            _ => {}
        }
    }
    effects
}

/// 打ちかけのオペレータは続く: 読み込み中に `d`、読み終えて `w` で、読んだ中身の頭の語を消す
#[test]
fn a_pending_operator_carries_over_to_the_populated_text() {
    let mut vim = Harness::new("|");
    vim.keys("d");
    assert_eq!(vim.vim.pending_keys(), "d");
    assert_eq!(
        populate(&mut vim, "foo bar\n", 0),
        [VimEffect::MoveCursor(0)]
    );
    assert_eq!(vim.vim.pending_keys(), "d");
    assert_eq!(vim.mode(), ModeKind::Normal);
    vim.keys("w");
    assert_eq!(vim.marked(), "|bar\n");
}

/// Visual モードは続き、選択は入れたあとのカーソルの 1 文字から: 読み込み中に `v`、読み終えて `ly` で 2 文字を
/// ヤンクする
#[test]
fn visual_mode_carries_over_from_the_populated_cursor() {
    let mut vim = Harness::new("|");
    vim.keys("v");
    assert_eq!(populate(&mut vim, "abcd\n", 1), [VimEffect::Select(1..2)]);
    assert_eq!(vim.mode(), ModeKind::Visual);
    vim.keys("ly");
    assert_eq!(vim.mode(), ModeKind::Normal);
    let yanked = vim.vim.memory.registers.unnamed.as_ref().unwrap();
    assert_eq!(yanked.text, "bc");
    assert_eq!(vim.marked(), "a|bcd\n");
}

/// Visual モード（文字・行・矩形）の選択は、読んだ中身で入れたあとのカーソルからそのモードに入ったときと同じ
#[test]
fn visual_modes_select_what_entering_them_at_the_populated_cursor_selects() {
    for (keys, text, cursor) in [
        ("v", "ab\ncd\n", 4),
        ("v", "\nab\n", 0),
        ("V", "ab\ncd\n", 4),
        ("<C-v>", "ab\ncd\n", 4),
        ("<C-v>", "\nab\n", 0),
        ("<C-v>", "a\tb\n", 1),
    ] {
        let mut vim = Harness::new("|");
        vim.keys(keys);
        populate(&mut vim, text, cursor);
        let mut entered = Harness::new(&format!("{}|{}", &text[..cursor], &text[cursor..]));
        entered.keys(keys);
        assert_eq!(vim.mode(), entered.mode(), "{keys} {text:?}");
        assert_eq!(vim.selection, entered.selection, "{keys} {text:?}");
        assert_eq!(
            vim.block_selections, entered.block_selections,
            "{keys} {text:?}"
        );
    }
}

/// 開いている `/` のコマンドラインは続き、起点（探し始める所・取り消したときに戻る所）は入れたあとのカーソル
#[test]
fn an_open_search_line_starts_from_the_populated_cursor() {
    let mut vim = Harness::new("|");
    vim.keys("/");
    assert_eq!(vim.mode(), ModeKind::CommandLine);
    assert_eq!(populate(&mut vim, "ao bo\n", 3), [VimEffect::MoveCursor(3)]);
    assert_eq!(vim.mode(), ModeKind::CommandLine);
    vim.command_line("o");
    assert_eq!(vim.marked(), "ao b|o\n");

    let mut vim = Harness::new("|");
    vim.keys("/");
    populate(&mut vim, "ao bo\n", 3);
    vim.handle(Event::CommandLineChanged("o".into()));
    vim.handle(Event::CommandLineCancelled);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "ao |bo\n");
}

/// Visual モードから開いたコマンドラインは、覚えている Visual も入れたあとのカーソルに置き直し、その選択を出す。
/// 取り消せば、その Visual モードに戻る
#[test]
fn a_command_line_opened_from_visual_mode_keeps_the_visual_at_the_populated_cursor() {
    let mut vim = Harness::new("|");
    vim.keys("v/");
    assert_eq!(vim.mode(), ModeKind::CommandLine);
    assert_eq!(populate(&mut vim, "abc\n", 1), [VimEffect::Select(1..2)]);
    vim.handle(Event::CommandLineCancelled);
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selection, 1..2);
}

/// 空の中身で覚えた場所（マーク・飛ぶ前の位置・最後に Insert モードを抜けた位置・直前の Visual の選択・ジャンプの
/// 一覧・`U` で戻す行・保ちたい列）は捨てる。レジスタ・検索の語・直前の変更は残す
#[test]
fn places_remembered_in_the_empty_text_are_forgotten() {
    let mut vim = Harness::new("|");
    vim.keys("mav<Esc>Gggj/x<CR>");
    assert!(!vim.vim.memory.marks.is_empty());
    assert!(vim.vim.memory.last_visual.is_some());
    assert_ne!(vim.vim.memory.jumps, JumpList::default());
    let registers = vim.vim.memory.registers.clone();
    let search = vim.vim.memory.last_search.clone();
    assert!(search.is_some());
    populate(&mut vim, "ab\nx\n", 0);
    assert!(vim.vim.memory.marks.is_empty());
    assert_eq!(vim.vim.memory.last_visual, None);
    assert_eq!(vim.vim.memory.jumps, JumpList::default());
    assert_eq!(vim.vim.memory.line_undo.saved, None);
    assert_eq!(vim.vim.memory.desired_column, None);
    assert_eq!(vim.vim.memory.registers, registers);
    assert_eq!(vim.vim.memory.last_search, search);
    // 付けていないマークへは飛ばない。検索の語は読んだ中身で使える
    vim.keys("`a");
    assert_eq!(vim.marked(), "|ab\nx\n");
    vim.keys("n");
    assert_eq!(vim.marked(), "ab\n|x\n");
}

/// Normal モードのカーソルは、置ける位置に丸める（改行の上なら行の最後の文字、終わりの空の行なら最後の行の頭）
#[test]
fn the_populated_cursor_lands_where_normal_mode_can_be() {
    for (cursor, expected) in [(0, 0), (2, 1), (3, 3), (4, 3)] {
        let mut vim = Harness::new("|");
        assert_eq!(
            populate(&mut vim, "ab\nc\n", cursor),
            [VimEffect::MoveCursor(expected)],
            "{cursor}"
        );
    }
}

/// 空の中身で終わりの空の行を行として覚えていても、読んだ中身では忘れる（`G` は最後の行へ）
#[test]
fn the_empty_last_line_remembered_in_the_empty_text_is_forgotten() {
    let mut vim = Harness::new("|");
    vim.keys("o<Esc>");
    populate(&mut vim, "ab\nc\n", 0);
    vim.keys("G");
    assert_eq!(vim.marked(), "ab\n|c\n");
}
