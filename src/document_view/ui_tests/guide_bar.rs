//! 案内バー: CSV / TSV と JSON のテキストのタブで、本文の下に、カーソルの所の列の名前・キーの経路を出す。
//!
//! 中身（`GuideKind::of`・`table_guide`・`json_guide`）は `zz-core`（`app::guide`・`json_outline`）、文は
//! `document_view::guide_bar` のテストで確かめている。ここでは画面とのつなぎ込み（出すタブと出さないタブ・設定・
//! 本文の高さ・裏で作る索引と打ってから待つこと・JSON Lines・大きい JSON・言語の切り替え）を確かめる。固定長の
//! レコードの種類は `records.rs` と `field_edit.rs` のテストで確かめている。

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext, px};
use zz_core::app::document::{DocumentEvent, LARGE_TEXT_BYTES};
use zz_core::app::guide::INDEX_DELAY;
use zz_core::config::AppConfig;
use zz_core::syntax::{Language, Languages};

use super::super::DocumentView;
use super::super::guide_bar::{GUIDE_BAR_ID, GuideText, Tone};
use super::records::open_records;
use super::{open, text_view};
use crate::actions::ToggleTable;
use crate::test_support::{act, capture_log, keys};

/// 見出しのある 3 列の CSV（2 行目の 2 列目は `12`）
const CSV: &str = "name,amount,note\nx,12,y\n";

/// 入れ子の JSON（`"a"` は `servers › 0 › name` の値）
const JSON: &str = r#"{"servers": [{"name": "a"}]}"#;

/// 描いてから、案内バーの文を読む（出していなければ `None`）
fn shown(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<GuideText> {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    let placed = cx.update(|window, _| window.try_find(GUIDE_BAR_ID).is_some());
    placed.then(|| {
        view.read_with(cx, |view, _| {
            view.guide_bar
                .drawn()
                .map_or_else(GuideText::default, |(_, text)| text.clone())
        })
    })
}

/// 描いてから、案内バーの左の文を読む（出していなければ `None`）
fn left(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    shown(view, cx).map(|text| text.left)
}

/// カーソルを `offset` に置く
fn put_cursor(view: &Entity<DocumentView>, offset: usize, cx: &mut VisualTestContext) {
    cx.update(|_, cx| view.update(cx, |view, cx| view.restore_cursor(offset, cx)));
}

/// 言語を替える
fn set_language(view: &Entity<DocumentView>, language: Language, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 設定の `window.guide_bar` を替える
fn set_guide_bar(view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext) {
    let mut config = view.read_with(cx, |view, _| view.config.clone());
    config.window.guide_bar = on;
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    cx.run_until_parked();
}

/// 本文（エディタコンポーネント）の高さ
fn body_height(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Pixels {
    cx.update(TestWindowExt::render_frame);
    view.read_with(cx, |view, cx| {
        view.editor.read(cx).input_bounds().size.height
    })
}

fn guide_bar_off(config: &mut AppConfig) {
    config.window.guide_bar = false;
}

/// CSV のテキスト表示では、左に列の名前と英字、右に列の番号とこの行のセルの数を出す
#[gpui_kit::test]
fn a_csv_text_view_shows_the_column_name_and_letter(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", CSV, text_view);
    put_cursor(&view, CSV.find("12").unwrap(), cx);
    let text = shown(&view, cx).unwrap();
    assert_eq!(
        (text.left.as_str(), text.right.as_str(), text.right_warns),
        ("amount · B", "2 / 3", false)
    );
}

/// 表表示では出さない（列の名前は表の上に見えている）。テキストに戻すと出す
#[gpui_kit::test]
fn the_table_view_has_no_guide_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", CSV, |_| {});
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(left(&view, cx), None);
    act(cx, ToggleTable);
    assert!(left(&view, cx).is_some());
}

/// 設定を切ると、CSV では出さない
#[gpui_kit::test]
fn turning_the_setting_off_hides_the_csv_guide(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", CSV, |config| {
        text_view(config);
        guide_bar_off(config);
    });
    assert_eq!(left(&view, cx), None);
}

/// 設定を切ると、JSON では出さない
#[gpui_kit::test]
fn turning_the_setting_off_hides_the_json_guide(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", JSON, guide_bar_off);
    assert_eq!(left(&view, cx), None);
}

/// 設定を切っても、固定長のレコードでは出す（行の長さを確かめるための表示）
#[gpui_kit::test]
fn turning_the_setting_off_keeps_the_records_guide(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, guide_bar_off);
    assert!(left(&view, cx).is_some());
}

/// 案内バーの分だけ、本文の高さが 24 px 減る。設定を切れば戻る
#[gpui_kit::test]
fn the_guide_bar_takes_24_px_from_the_body(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", CSV, text_view);
    let with_bar = body_height(&view, cx);
    set_guide_bar(&view, false, cx);
    let without_bar = body_height(&view, cx);
    assert_eq!(without_bar - with_bar, px(24.));
    set_guide_bar(&view, true, cx);
    assert_eq!(body_height(&view, cx), with_bar);
}

/// 打ったら、打ち終えて待ってから索引を作り直す。待つ間は前の案内のまま（消えない）
#[gpui_kit::test]
fn typing_updates_the_guide_after_the_delay(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", CSV, text_view);
    assert_eq!(left(&view, cx).as_deref(), Some("name · A"));
    keys(cx, "iZ<esc>");
    assert!(!view.read_with(cx, |view, _| view.guide_bar.is_indexed()));
    assert_eq!(left(&view, cx).as_deref(), Some("name · A"));
    cx.executor().advance_clock(INDEX_DELAY);
    assert_eq!(left(&view, cx).as_deref(), Some("Zname · A"));
}

/// 索引を作り終えたら、種類と大きさと時間だけをログに書く（列の名前は書かない）
#[gpui_kit::test]
fn indexing_logs_only_the_kind_and_size(cx: &mut TestAppContext) {
    let logged = capture_log(|| {
        let (view, cx) = open(cx, "a.csv", CSV, text_view);
        let _ = left(&view, cx);
    });
    let guide: Vec<&str> = logged
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("guide."))
        .collect();
    assert_eq!(guide.len(), 2, "{guide:?}");
    assert_eq!(guide[0], "guide.placed kind=table");
    assert!(
        guide[1].starts_with(&format!("guide.indexed kind=table bytes={} ms=", CSV.len())),
        "{guide:?}"
    );
    assert!(!guide.iter().any(|text| text.contains("amount")));
}

/// JSON は、根からカーソルの所までのキーと配列の番号の経路を出す。右はなし
#[gpui_kit::test]
fn json_shows_the_key_path(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", JSON, |_| {});
    put_cursor(&view, JSON.find("\"a\"").unwrap(), cx);
    let text = shown(&view, cx).unwrap();
    assert_eq!(
        (text.left.as_str(), text.right.as_str()),
        ("servers › 0 › name", "")
    );
}

/// 壊れた JSON でも止めない。壊れた所より前では経路を出し、後ろでは空
#[gpui_kit::test]
fn a_broken_json_shows_the_path_before_the_break(cx: &mut TestAppContext) {
    let broken = r#"{"ok": 1, "bad" "x"}"#;
    let (view, cx) = open(cx, "a.json", broken, |_| {});
    put_cursor(&view, broken.find('1').unwrap(), cx);
    assert_eq!(left(&view, cx).as_deref(), Some("ok"));
    put_cursor(&view, broken.find("\"x\"").unwrap(), cx);
    assert_eq!(left(&view, cx).as_deref(), Some(""));
}

/// 本文が 1 MiB を超える JSON は、索引を作らず、薄い色の文を出す
#[gpui_kit::test]
fn a_large_json_shows_a_faint_note(cx: &mut TestAppContext) {
    let large = format!("[{}1]", "1,".repeat(LARGE_TEXT_BYTES / 2));
    assert!(large.len() > LARGE_TEXT_BYTES);
    let (view, cx) = open(cx, "big.json", &large, |_| {});
    let text = shown(&view, cx).unwrap();
    assert_eq!(
        (text.left.as_str(), text.left_tone),
        ("Path not shown for a text over 1 MiB", Tone::Faint)
    );
}

/// JSON Lines は、カーソルの行だけから経路を求める（全文の索引は作らない）
#[gpui_kit::test]
fn json_lines_read_only_the_cursor_line(cx: &mut TestAppContext) {
    let lines = "{\"a\": 1}\n{\"b\": {\"c\": 2}}\n";
    let (view, cx) = open(cx, "a.jsonl", lines, |_| {});
    put_cursor(&view, lines.find('2').unwrap(), cx);
    assert_eq!(left(&view, cx).as_deref(), Some("b › c"));
    assert!(!view.read_with(cx, |view, _| view.guide_bar.is_indexed()));
    put_cursor(&view, lines.find('1').unwrap(), cx);
    assert_eq!(left(&view, cx).as_deref(), Some("a"));
}

/// 言語を JSON に替えると出し、プレーンテキストに戻すと消す
#[gpui_kit::test]
fn changing_the_language_places_and_removes_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", JSON, |_| {});
    assert_eq!(left(&view, cx), None);
    let json = Languages::builtin().by_name("JSON").unwrap();
    set_language(&view, json, cx);
    put_cursor(&view, JSON.find("\"a\"").unwrap(), cx);
    assert_eq!(left(&view, cx).as_deref(), Some("servers › 0 › name"));
    set_language(&view, Languages::builtin().plain(), cx);
    assert_eq!(left(&view, cx), None);
}
