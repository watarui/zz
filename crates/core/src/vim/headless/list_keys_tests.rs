//! 画面のないエディタで Vim を切っているときの Markdown のリスト: Enter が項目を続け（記号だけの項目では浅くするか
//! 終え）、Tab・Shift-Tab が字下げを変える。置き換えそのものの仕様は `transform::lists`、Vim の Insert モードの経路は
//! `vim::tests::lists`

use super::{Editing, HeadlessEditor, Taken};
use crate::config::KeyStyle;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::{RopeText, Selection, Selections};
use crate::transform::lists::Lists;
use crate::vim::Settings;

/// Vim を切った、言語が `lists` のエディタ（カーソルは `cursor`）
fn plain_with(text: &str, cursor: usize, lists: Lists) -> HeadlessEditor {
    let settings = Settings {
        lists,
        ..Settings::default()
    };
    let mut editor = HeadlessEditor::new(RopeText::new(text), cursor, settings);
    editor.set_key_style(KeyStyle::Plain);
    editor
}

/// Vim を切った、言語が Markdown のエディタ
fn markdown(text: &str, cursor: usize) -> HeadlessEditor {
    plain_with(text, cursor, Lists::Markdown)
}

fn text(editor: &HeadlessEditor) -> String {
    editor.text().rope().to_string()
}

fn press(editor: &mut HeadlessEditor, key: Key, modifier: Modifier) -> Taken {
    editor
        .press(KeyInput {
            key,
            modifier,
            at: Millis(0),
        })
        .taken
}

/// キーを順に押す（`<end>` `<down>` `<enter>` `<tab>` `<s-tab>` は 1 つのキー、ほかは文字）
fn keys(editor: &mut HeadlessEditor, keys: &str) {
    let mut rest = keys;
    while !rest.is_empty() {
        let named = [
            ("<end>", Key::End, Modifier::None),
            ("<down>", Key::Down, Modifier::None),
            ("<enter>", Key::Enter, Modifier::None),
            ("<tab>", Key::Tab, Modifier::None),
            ("<s-tab>", Key::Tab, Modifier::Shift),
        ]
        .into_iter()
        .find(|(name, _, _)| rest.starts_with(name));
        if let Some((name, key, modifier)) = named {
            press(editor, key, modifier);
            rest = &rest[name.len()..];
        } else {
            let ch = rest.chars().next().unwrap();
            press(editor, Key::Char(ch), Modifier::None);
            rest = &rest[ch.len_utf8()..];
        }
    }
}

/// Enter は項目を続け（番号は進める）、Tab・Shift-Tab は字下げを変え、記号だけの項目の Enter は項目を終える
#[test]
fn enter_and_tabs_work_on_items() {
    let mut editor = markdown("1. cat\n", 0);
    keys(&mut editor, "<end><enter>dog");
    assert_eq!(text(&editor), "1. cat\n2. dog\n");
    keys(&mut editor, "<tab>");
    assert_eq!(text(&editor), "1. cat\n   2. dog\n");
    assert_eq!(editor.selection(), 16..16);
    keys(&mut editor, "<s-tab>");
    assert_eq!(text(&editor), "1. cat\n2. dog\n");
    assert_eq!(editor.selection(), 13..13);
    keys(&mut editor, "<enter><enter>");
    assert_eq!(text(&editor), "1. cat\n2. dog\n\n");
    // 記号だけの項目を終えた行で Enter を押すと、ふつうの改行
    keys(&mut editor, "<enter>");
    assert_eq!(text(&editor), "1. cat\n2. dog\n\n\n");
}

/// 字下げのある記号だけの項目で Enter を押すと、1 段浅くする
#[test]
fn enter_on_an_indented_empty_item_makes_it_shallower() {
    let mut editor = markdown("- cat\n", 0);
    keys(&mut editor, "<end><enter><tab>");
    assert_eq!(text(&editor), "- cat\n  - \n");
    keys(&mut editor, "<enter>");
    assert_eq!(text(&editor), "- cat\n- \n");
}

/// 字下げの行き先は上の項目で決まる（`1. ` の下は 3。自分の記号の幅の 2 ではない）
#[test]
fn the_item_above_decides_how_deep_tab_goes() {
    let mut editor = markdown("1. cat\n- dog\n", 0);
    keys(&mut editor, "<down><end><tab>");
    assert_eq!(text(&editor), "1. cat\n   - dog\n");
    keys(&mut editor, "<s-tab>");
    assert_eq!(text(&editor), "1. cat\n- dog\n");
}

/// `1.` `1.` と同じ番号が続いていれば、次の項目も同じ番号にする（最初の項目では下の兄弟を見る）
#[test]
fn enter_repeats_the_number_of_items_numbered_alike() {
    let mut editor = markdown("1. cat\n1. dog\n", 0);
    keys(&mut editor, "<down><end><enter>owl");
    assert_eq!(text(&editor), "1. cat\n1. dog\n1. owl\n");
    let mut editor = markdown("1. cat\n1. dog\n", 0);
    keys(&mut editor, "<end><enter>owl");
    assert_eq!(text(&editor), "1. cat\n1. owl\n1. dog\n");
}

/// 柵で囲んだコードブロックの中では、項目に見える行でも Enter はふつうの改行
#[test]
fn enter_in_a_fenced_code_block_does_not_continue_items() {
    let mut editor = markdown("```\n- cat\n```\n", 0);
    keys(&mut editor, "<down><end><enter>dog");
    assert_eq!(text(&editor), "```\n- cat\ndog\n```\n");
}

/// 言語が Markdown でなければ、Enter と Tab は今までどおり
#[test]
fn other_languages_keep_the_plain_keys() {
    let mut editor = plain_with("- cat\n", 0, Lists::Off);
    keys(&mut editor, "<end><enter>dog");
    assert_eq!(text(&editor), "- cat\ndog\n");
}

/// 項目を続ける置き換えは 1 つの編集で、元に戻す 1 回で続ける前に戻る
#[test]
fn a_list_key_is_undone_at_once() {
    let mut editor = markdown("- cat\n", 0);
    keys(&mut editor, "<end><enter>");
    assert_eq!(text(&editor), "- cat\n- \n");
    assert_eq!(editor.undo_outside_vim().taken, Taken::Editor);
    assert_eq!(text(&editor), "- cat\n");
}

/// 当てるのは主のカーソルの行だけで、ほかのカーソルは消える。選択があれば、ふつうのキー
#[test]
fn only_the_primary_cursor_continues_the_item() {
    let mut editor = markdown("- a\n- b\n", 0);
    let cursors = Selections::new(vec![Selection::cursor(3), Selection::cursor(7)], 1).unwrap();
    let _ = editor.select(&cursors);
    keys(&mut editor, "<enter>");
    assert_eq!(text(&editor), "- a\n- b\n- \n");
    assert_eq!(editor.buffer().selections().as_slice().len(), 1);
    let mut editor = markdown("- cat\n", 0);
    let _ = editor.select(&Selections::single(Selection::new(2, 5)));
    keys(&mut editor, "<enter>");
    assert_eq!(text(&editor), "- \n\n");
}

/// 読み取り専用なら、項目の行の Enter・Tab を止める
#[test]
fn read_only_blocks_list_keys() {
    let mut editor = markdown("- cat\n", 5);
    editor.set_editing(Editing::Blocked);
    assert_eq!(
        press(&mut editor, Key::Enter, Modifier::None),
        Taken::Blocked
    );
    assert_eq!(press(&mut editor, Key::Tab, Modifier::None), Taken::Blocked);
    assert_eq!(text(&editor), "- cat\n");
}
