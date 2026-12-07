//! 表を Markdown の表としてコピーする: パレットと右クリックメニューのアクションから。選択が 1 セルだけなら
//! 表のすべて、2 セル以上ならその矩形。絞り込みで隠れた行は入れない。テキストは変えないので、読み取り専用の
//! タブでも使え、保存の印も付かない。
//!
//! 表の形（エスケープ・寄せ方・幅）は `zz_core::sheet::markdown`、範囲と見出しの決め方は
//! `zz_core::app::table` のテストで確かめている。ここでは画面とのつなぎ込みを確かめる。
//!
//! 右クリックメニューは OS のもので、画面を出さないテストでは開けない。選んだ項目のアクションはフォーカスの
//! ある所へ送られるので、右クリックしてから同じアクションを送って確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{
    PEOPLE, act, body, cell, clipboard, cursor, keys, message, open, selection, table, text,
    text_view,
};
use crate::actions::{CopyAsMarkdown, OpenFilter, ToggleReadOnly};
use crate::palette_entries::{PaletteGroupScope, Run, entries};

/// [`PEOPLE`] のすべて
const ALL_PEOPLE: &str = "\
| name | city  |
| ---- | ----- |
| ann  | tokyo |
| bob  | osaka |
| cid  | tokyo |
| dan  | kyoto |
| eve  | tokyo |
";

const PRICES: &str = "name,price,note\nann,120,a|b\nbob,80,\n山田,5,x\n";

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

/// コマンドパレットの項目を選ぶ（パレットは、選んでいるタブにフォーカスを戻してからアクションを送る）
fn run_palette(cx: &mut VisualTestContext, english: &str) {
    let action = entries(PaletteGroupScope::Document { others: &[] })
        .into_iter()
        .filter(|entry| entry.name == english)
        .find_map(|entry| match entry.run {
            Run::Action(action) => Some(action),
            _ => None,
        })
        .expect("the palette has the action");
    cx.update(|window, cx| window.dispatch_action(action, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn palette_copies_the_whole_table_when_one_cell_is_selected(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PRICES, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    run_palette(cx, "table: copy as markdown");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some(
            "| name | price | note |\n\
             | ---- | ----: | ---- |\n\
             | ann  |   120 | a\\|b |\n\
             | bob  |    80 |      |\n\
             | 山田 |     5 | x    |\n"
        )
    );
    // テキストもカーソルも変わらず、保存の印も付かない。知らせも出さない（ふつうのコピーと同じ）
    assert_eq!(text(&view, cx), PRICES);
    assert_eq!(cursor(&view, cx), (2, 1));
    assert!(!unsaved(&view, cx));
    assert_eq!(message(&view, cx).0, "");
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (3, 1), "キーは表に届く");
}

#[gpui_kit::test]
fn palette_entry_is_named_in_both_languages(cx: &mut TestAppContext) {
    let (_view, _cx) = open(cx, "p.csv", PRICES, table);
    let entry = entries(PaletteGroupScope::Document { others: &[] })
        .into_iter()
        .find(|entry| entry.name == "table: copy as markdown")
        .expect("the palette has the entry");
    assert_eq!(entry.label, "Table: Copy as Markdown");
    assert!(
        entry
            .search_terms()
            .any(|term| term == "表: Markdown の表としてコピー"),
        "日本語の名前でも探せる"
    );
}

#[gpui_kit::test]
fn right_click_menu_copies_the_selected_rect(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PRICES, table);
    // 2〜3 行目の 1〜2 列目を選び、その中を右クリックしてメニューから選ぶ
    keys(cx, "jvjl");
    cx.update(|window, cx| window.right_click(cell(2, 1), cx));
    cx.run_until_parked();
    assert_eq!(selection(&view, cx), Some((1, 0, 2, 1)));
    act(cx, CopyAsMarkdown);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some(
            "| name | price |\n\
             | ---- | ----: |\n\
             | ann  |   120 |\n\
             | bob  |    80 |\n"
        ),
        "見出しは、見出しの行の同じ列"
    );
    assert_eq!(selection(&view, cx), Some((1, 0, 2, 1)), "選択はそのまま");
    assert_eq!(text(&view, cx), PRICES);
    // 選んでいる範囲の外を右クリックすると、そのセルだけになる → 表のすべて
    cx.update(|window, cx| window.right_click(cell(3, 2), cx));
    cx.run_until_parked();
    act(cx, CopyAsMarkdown);
    assert_eq!(
        clipboard(cx).map(|copied| copied.lines().count()),
        Some(5),
        "見出し・区切り・本文の 3 行"
    );
}

#[gpui_kit::test]
fn filtered_rows_are_left_out(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, CopyAsMarkdown);
    assert_eq!(clipboard(cx).as_deref(), Some(ALL_PEOPLE));
    act(cx, OpenFilter);
    keys(cx, "tokyo<enter>");
    assert_eq!(body(&view, cx), [1, 3, 5]);
    let shown = "\
| name | city  |
| ---- | ----- |
| ann  | tokyo |
| cid  | tokyo |
| eve  | tokyo |
";
    act(cx, CopyAsMarkdown);
    assert_eq!(clipboard(cx).as_deref(), Some(shown));
    // 行を選んでも、隠れた行は入らない
    keys(cx, "ggjVG");
    assert_eq!(selection(&view, cx), Some((1, 0, 5, 1)));
    act(cx, CopyAsMarkdown);
    assert_eq!(clipboard(cx).as_deref(), Some(shown));
    assert_eq!(text(&view, cx), PEOPLE);
}

#[gpui_kit::test]
fn read_only_tab_can_copy(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ToggleReadOnly);
    act(cx, CopyAsMarkdown);
    assert_eq!(clipboard(cx).as_deref(), Some(ALL_PEOPLE));
    assert!(!message(&view, cx).1, "止めない: {:?}", message(&view, cx));
    assert_eq!(text(&view, cx), PEOPLE);
    assert!(!unsaved(&view, cx));
    // パレットからも同じ
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
    keys(cx, "jvl");
    run_palette(cx, "table: copy as markdown");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("| name | city  |\n| ---- | ----- |\n| ann  | tokyo |\n")
    );
}

#[gpui_kit::test]
fn text_view_does_not_copy(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, text_view);
    act(cx, CopyAsMarkdown);
    assert_eq!(clipboard(cx), None);
    assert_eq!(
        message(&view, cx),
        ("Only available in the table view".to_string(), true)
    );
    assert_eq!(text(&view, cx), PEOPLE);
}

/// セルを書いている途中は、書きかけを確定も破棄もしない（ふつうのコピーと同じく、表のコピーはしない）
#[gpui_kit::test]
fn editing_a_cell_is_not_disturbed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "ix");
    act(cx, CopyAsMarkdown);
    assert_eq!(clipboard(cx), None);
    assert_eq!(super::draft(&view, cx).as_deref(), Some("xname"));
    assert_eq!(text(&view, cx), PEOPLE);
}
