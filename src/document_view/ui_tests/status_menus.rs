//! ステータスバーの右側のメニュー（言語・改行コード・文字コード）。
//!
//! 項目を押して選ぶ。メニューの項目の ID は、メニューの中での並び（区切りや見出しも 1 つと数える）。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, ScrollDelta, TestAppContext, VisualTestContext, point, px};
use zz_core::encoding::{LineEnding, TextEncoding};

use super::super::DocumentView;
use super::{keys, open, open_in, open_with_host, save, table, text};
use crate::host::memory::MemoryHost;

/// 改行コードのメニューの並び
const LINE_ENDINGS: [LineEnding; 3] = LineEnding::ALL;

/// 文字コードのメニュー: 見出し（0）のあとに保存する文字コード（開き直す項目は、テキストのタブの `ui_tests::reopen`）
fn save_encoding_item(encoding: TextEncoding) -> usize {
    1 + index_of(&TextEncoding::ALL, encoding)
}

fn index_of<T: PartialEq + Copy>(items: &[T], item: T) -> usize {
    items
        .iter()
        .position(|candidate| *candidate == item)
        .expect("the item is in the menu")
}

/// ステータスバーの `button` を押してメニューを開き、`item` 番目の項目を押す
fn choose(cx: &mut VisualTestContext, button: &'static str, item: usize) {
    cx.update(|window, cx| window.click(button, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(item, cx));
    cx.run_until_parked();
}

fn line_ending(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> LineEnding {
    view.read_with(cx, |view, _| view.document.line_endings().line)
}

fn encoding(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> TextEncoding {
    view.read_with(cx, |view, _| view.document.encoding())
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

// MARK: 改行コード・文字コード

#[gpui_kit::test]
fn the_line_ending_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "a\nb\n", |_| {});
    choose(cx, "line-ending", index_of(&LINE_ENDINGS, LineEnding::Crlf));
    assert_eq!(line_ending(&view, cx), LineEnding::Crlf);
    assert!(
        unsaved(&view, cx),
        "ファイルと違う形になったので、保存し直す"
    );
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\n".to_vec()));
}

#[gpui_kit::test]
fn the_encoding_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "あ\n", |_| {});
    choose(cx, "encoding", save_encoding_item(TextEncoding::ShiftJis));
    assert_eq!(encoding(&view, cx), TextEncoding::ShiftJis);
    assert!(unsaved(&view, cx));
    assert_eq!(text(&view, cx), "あ\n", "中身は変えない");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(vec![0x82, 0xA0, b'\n']));
}

/// 文字コードの項目のツールチップ。描いたボタンの説明（マウスを載せると出る文）として読む
fn encoding_tooltip(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| window.find("encoding").description().map(str::to_string))
}

/// 文字コードの項目のツールチップは、保存する文字コードだと言う 1 行
#[gpui_kit::test]
fn the_encoding_tooltip_says_it_is_the_encoding_for_saving(cx: &mut TestAppContext) {
    let (_, _view, cx) = open_with_host(cx, "/w/a.txt", "あ\n", |_| {});
    assert_eq!(encoding_tooltip(cx).as_deref(), Some("Encoding for saving"));
}

/// ステータスバーの改行コードのボタンの文字
fn line_ending_button(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| window.find("line-ending").label().map(str::to_string))
}

/// 改行コードの混在の記録があるときのメニュー: 先頭に今の状態、そのあとに LF / CRLF / CR
fn mixed_line_ending_item(line_ending: LineEnding) -> usize {
    1 + index_of(&LINE_ENDINGS, line_ending)
}

/// Excel / スプレッドシート型の CSV（行は CRLF・セルの中は LF）。セルの中の改行がなくても同じ。
/// 表でセルを編集して保存すると、行は CRLF・セルの中は LF で書き、ほかの改行は変わらない
#[gpui_kit::test]
fn an_excel_style_csv_keeps_crlf_rows_and_lf_in_cells(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/plain.csv", "a,b\r\nc,d\r\n")
            .with_file("/w/cells.csv", "a,\"p\nq\"\r\nc,d\r\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/plain.csv", table);
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF / LF"));
    keys(cx, "lsx1<s-enter>x2<esc>");
    assert_eq!(text(&view, cx), "a,\"x1\nx2\"\nc,d\n");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/plain.csv"),
        Some(b"a,\"x1\nx2\"\r\nc,d\r\n".to_vec())
    );

    let (view, cx) = open_in(cx, &host, "/w/cells.csv", table);
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF / LF"));
    keys(cx, "jsz<s-enter>w<esc>");
    assert_eq!(text(&view, cx), "a,\"p\nq\"\n\"z\nw\",d\n");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/cells.csv"),
        Some(b"a,\"p\nq\"\r\n\"z\nw\",d\r\n".to_vec())
    );
}

/// 改行コードがばらばらのファイル: 足した行だけ既定（多いほう）で書き、ほかの行は元のまま
#[gpui_kit::test]
fn a_mixed_file_keeps_each_line_ending_and_adds_the_majority(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"a\r\nb\nc\r\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF (mixed)"));
    keys(cx, "oX<esc>");
    assert_eq!(text(&view, cx), "a\nX\nb\nc\n");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nX\r\nb\nc\r\n".to_vec()));
    // 保存した内容が次の元になる（まだ混在している）
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF (mixed)"));
}

/// 混在したファイルでメニューから CRLF を選んで保存すると、すべて CRLF になる
#[gpui_kit::test]
fn choosing_crlf_for_a_mixed_file_makes_every_line_crlf(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"a\r\nb\nc\r\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "line-ending", mixed_line_ending_item(LineEnding::Crlf));
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF"));
    assert!(unsaved(&view, cx));
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\nc\r\n".to_vec()));
}

/// メニューで選んだあとも、キーは本文（Vim）に届く
#[gpui_kit::test]
fn keys_reach_the_text_again_after_choosing_from_a_menu(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    choose(cx, "line-ending", index_of(&LINE_ENDINGS, LineEnding::Crlf));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\n");
}

// MARK: 言語

/// 言語のメニューを開き、`label` の項目を見える所まで巻いてから押す。言語のメニューは長いのでスクロールでき、
/// 開くと選んでいる項目が上の端に来る（それより上の項目や、下のほうの項目は、巻かないと押せない）
fn choose_language(cx: &mut VisualTestContext, label: &str) {
    cx.update(|window, cx| window.click("language", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let middle = window.find("popup-menu").bounds().center();
        let item = window.within("popup-menu").find_by_label(label);
        let delta = point(px(0.), middle.y - item.bounds().center().y);
        window.scroll("popup-menu", ScrollDelta::Pixels(delta), cx);
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
}

/// CSV は、表で見せるもの（CSV）と色分けしたテキストで見せるもの（CSV (Text View)）を言語のメニューで選ぶ
#[gpui_kit::test]
fn the_language_menu_switches_a_csv_between_table_and_text_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    choose_language(cx, "CSV (Text View)");
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    choose_language(cx, "CSV");
    assert!(view.read_with(cx, |view, _| view.shows_table()));
}

/// ほかの言語を選ぶと、その言語として色を付け直す（中身は変えない）
#[gpui_kit::test]
fn the_language_menu_changes_the_language_of_the_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "notes.txt", "{\"a\": 1}\n", |_| {});
    choose_language(cx, "JSON");
    let language = view.read_with(cx, |view, _| view.document.language().name().to_string());
    assert_eq!(language, "JSON");
    assert_eq!(text(&view, cx), "{\"a\": 1}\n");
}
