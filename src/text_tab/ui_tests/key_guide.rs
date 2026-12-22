//! キーガイド: 続きのキーを待ったまま間が空いたときだけ、本文の端に帯で出る。F1・`<Leader>?` では、基本のキーの
//! 一覧をすぐ出す。
//!
//! 並べる中身は Core のテスト（`next/guide/tests.rs` と、表・プレビューのもの）が確かめる。ここでは画面との
//! つなぎ（間を待つタイマー・次のキーや Esc で消えること・出さないとき・描く所）を確かめる。

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::config::KeyStyle;
use zz_core::next::ModeKind;
use zz_core::next::guide::{KEY_GUIDE_DELAY, KeyGuide, LEADER_GUIDE_DELAY};

use super::super::TextTab;
use super::super::key_guide::BAND_ID;
use super::super::testing::vim_config;
use super::{cursor, message, mode, open_file, open_plain, open_text, text};
use crate::actions::{OpenFind, TogglePreview, ToggleTable};
use crate::test_support::{act, capture_log, keys, render};

const CSV: &str = "a,b\nc,d\ne,f\n";

fn wait(cx: &mut VisualTestContext, duration: Duration) {
    render(cx);
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

/// キーガイドが出るだけの間を空ける
fn pause(cx: &mut VisualTestContext) {
    wait(cx, KEY_GUIDE_DELAY + Duration::from_millis(1));
}

/// 描いているキーガイド（帯を描いていなければ `None`）
fn shown(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<KeyGuide> {
    render(cx);
    let drawn = cx.update(|window, _| window.try_find(BAND_ID).is_some());
    let guide = tab.read_with(cx, TextTab::shown_key_guide);
    assert_eq!(drawn, guide.is_some(), "帯を描くのは、出しているときだけ");
    guide
}

/// 基本のキーの一覧（見出しつき）を描いているか
fn lists_basic_keys(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    shown(tab, cx).is_some_and(|guide| !guide.sections.is_empty())
}

/// 並べている項目に `keys` があるか
fn lists(guide: &KeyGuide, keys: &str) -> bool {
    guide.entries.iter().any(|entry| entry.keys == keys)
}

// MARK: 続きのキー

#[gpui_kit::test]
fn pausing_after_g_shows_the_keys_that_can_follow(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "g");
    assert_eq!(shown(&tab, cx), None, "打った直後は出さない");
    wait(cx, KEY_GUIDE_DELAY * 9 / 10);
    assert_eq!(shown(&tab, cx), None);
    wait(cx, KEY_GUIDE_DELAY / 5);
    let guide = shown(&tab, cx).expect("キーガイド");
    assert!(lists(&guide, "g"), "{guide:?}");
}

/// `<Leader>` のあとは、ほかの待ちより早く出す
#[gpui_kit::test]
fn the_keys_after_the_leader_come_sooner(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "<space>");
    wait(cx, LEADER_GUIDE_DELAY + Duration::from_millis(1));
    let guide = shown(&tab, cx).expect("キーガイド");
    assert!(lists(&guide, "?"), "{guide:?}");
}

#[gpui_kit::test]
fn the_next_key_hides_the_guide_and_works(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\n");
    keys(cx, "jg");
    pause(cx);
    assert!(shown(&tab, cx).is_some());
    keys(cx, "g");
    assert_eq!(shown(&tab, cx), None);
    assert_eq!(cursor(&tab, cx), 0);
}

#[gpui_kit::test]
fn escape_hides_the_guide(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "d");
    pause(cx);
    assert!(shown(&tab, cx).is_some());
    keys(cx, "<esc>");
    assert_eq!(shown(&tab, cx), None);
}

/// 同じオペレータの途中でも、キーを打つたびに間を数え直す
#[gpui_kit::test]
fn each_key_restarts_the_pause(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "d");
    wait(cx, KEY_GUIDE_DELAY * 3 / 4);
    keys(cx, "2");
    wait(cx, KEY_GUIDE_DELAY * 3 / 4);
    assert_eq!(shown(&tab, cx), None);
    wait(cx, KEY_GUIDE_DELAY / 2);
    assert!(shown(&tab, cx).is_some());
}

/// レジスタの待ちでは、中身のあるものを中身つきで先に並べる
#[gpui_kit::test]
fn pausing_after_a_quote_shows_what_the_registers_hold(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "\"ayw\"");
    pause(cx);
    let guide = shown(&tab, cx).expect("キーガイド");
    let held = guide.contents.iter().find(|content| content.key == 'a');
    assert_eq!(held.map(|content| content.text.as_str()), Some("abc"));
}

#[gpui_kit::test]
fn nothing_is_shown_without_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc\n");
    keys(cx, "g");
    pause(cx);
    assert_eq!(shown(&tab, cx), None);
    keys(cx, "<f1>");
    assert_eq!(shown(&tab, cx), None);
}

/// 検索バーへ移ったら消す
#[gpui_kit::test]
fn moving_the_focus_away_hides_the_guide(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "g");
    pause(cx);
    assert!(shown(&tab, cx).is_some());
    act(cx, OpenFind);
    assert_eq!(shown(&tab, cx), None);
}

#[gpui_kit::test]
fn the_table_shows_the_keys_it_takes(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.csv", CSV, vim_config());
    keys(cx, "g");
    pause(cx);
    let guide = shown(&tab, cx).expect("キーガイド");
    assert!(lists(&guide, "g"), "{guide:?}");
    // `gu`（小文字にする）は、表では受け付けない
    assert!(!lists(&guide, "u"), "{guide:?}");
}

/// プレビューのキーは Vim によらないので、Vim を切っていても出す
#[gpui_kit::test]
fn the_preview_shows_its_keys_without_vim(cx: &mut TestAppContext) {
    let mut config = vim_config();
    config.keymap = KeyStyle::Plain;
    let (_, _, tab, cx) = open_file(cx, "/w/a.md", "# Title\n", config);
    act(cx, TogglePreview);
    keys(cx, "g");
    pause(cx);
    assert!(shown(&tab, cx).is_some());
    keys(cx, "<esc><f1>");
    assert!(lists_basic_keys(&tab, cx));
}

// MARK: 描く所

/// カーソルが上半分にあれば、帯は下の端に出る
#[gpui_kit::test]
fn the_band_sits_at_the_bottom_when_the_cursor_is_high(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, &"line\n".repeat(200));
    keys(cx, "<f1>");
    render(cx);
    let (band, body) = band_and_body(&tab, cx);
    assert!((band.bottom() - body.bottom()).abs() <= gpui_kit::px(1.));
    assert!(cursor_row(&tab, cx).bottom() <= band.top());
}

/// カーソルが下半分にあれば、帯は上の端に出て、カーソルの行を隠さない
#[gpui_kit::test]
fn the_band_sits_at_the_top_when_the_cursor_is_low(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, &"line\n".repeat(200));
    keys(cx, "G<f1>");
    render(cx);
    let (band, body) = band_and_body(&tab, cx);
    assert!((band.top() - body.top()).abs() <= gpui_kit::px(1.));
    assert!(cursor_row(&tab, cx).top() >= band.bottom());
}

/// 表でも、カーソルの行が下半分にあれば上の端に出る
#[gpui_kit::test]
fn the_band_sits_at_the_top_when_the_table_cursor_is_low(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.csv", &"a,b\n".repeat(200), vim_config());
    render(cx);
    keys(cx, "<f1>");
    render(cx);
    let high = cx.update(|window, _| window.find(BAND_ID).bounds());
    keys(cx, "<f1>G");
    render(cx);
    keys(cx, "<f1>");
    assert!(lists_basic_keys(&tab, cx));
    let low = cx.update(|window, _| window.find(BAND_ID).bounds());
    assert!(low.bottom() <= high.top(), "{low:?} {high:?}");
}

type Bounds = gpui_kit::Bounds<gpui_kit::Pixels>;

fn band_and_body(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (Bounds, Bounds) {
    let band = cx.update(|window, _| window.find(BAND_ID).bounds());
    let body = tab.read_with(cx, |tab, cx| tab.pane().read(cx).drawn_bounds());
    (band, body.expect("本文を描いてある"))
}

fn cursor_row(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Bounds {
    tab.read_with(cx, |tab, cx| tab.pane().read(cx).cursor_bounds())
        .expect("カーソルが見えている")
}

// MARK: 基本のキーの一覧

#[gpui_kit::test]
fn f1_opens_and_closes_the_basic_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "<f1>");
    assert!(lists_basic_keys(&tab, cx));
    keys(cx, "<f1>");
    assert_eq!(shown(&tab, cx), None);
}

#[gpui_kit::test]
fn leader_question_mark_opens_and_closes_the_basic_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "<space>?");
    assert!(lists_basic_keys(&tab, cx));
    keys(cx, "<space>?");
    assert_eq!(shown(&tab, cx), None);
    keys(cx, "<space>?");
    assert!(lists_basic_keys(&tab, cx), "閉じたあとは、また開く");
}

#[gpui_kit::test]
fn leader_question_mark_opens_and_closes_the_basic_keys_of_the_table(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.csv", CSV, vim_config());
    keys(cx, "<space>?");
    assert!(lists_basic_keys(&tab, cx));
    keys(cx, "<space>?");
    assert_eq!(shown(&tab, cx), None);
}

/// 一覧を閉じた `<Leader>` のあとの、ほかのコマンドは効く
#[gpui_kit::test]
fn another_leader_command_closes_the_basic_keys_and_runs(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "<f1><space>/");
    assert_eq!(shown(&tab, cx), None);
    let bar = tab.read_with(cx, |tab, _| tab.find().machine().state());
    assert_eq!(bar, BarState::Open);
}

/// Esc は一覧を閉じるだけ（Visual は抜けない）
#[gpui_kit::test]
fn escape_only_closes_the_basic_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "v<f1><esc>");
    assert_eq!(shown(&tab, cx), None);
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
}

#[gpui_kit::test]
fn another_key_closes_the_basic_keys_and_works(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "<f1>x");
    assert_eq!(shown(&tab, cx), None);
    assert_eq!(text(&tab, cx), "bc\n");
}

/// Insert モードで開いても、打った文字は本文に入る
#[gpui_kit::test]
fn typing_closes_the_basic_keys_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "i<f1>");
    assert!(lists_basic_keys(&tab, cx));
    keys(cx, "x");
    assert_eq!(shown(&tab, cx), None);
    assert_eq!(text(&tab, cx), "xabc\n");
}

/// キーを通さずに本文を表に替えたら、前の本文の一覧を残さない
#[gpui_kit::test]
fn switching_to_the_table_closes_the_basic_keys(cx: &mut TestAppContext) {
    let mut config = vim_config();
    config.csv.table = false;
    let (_, _, tab, cx) = open_file(cx, "/w/a.csv", CSV, config);
    keys(cx, "<f1>");
    assert!(lists_basic_keys(&tab, cx));
    act(cx, ToggleTable);
    assert_eq!(shown(&tab, cx), None);
}

/// 一覧を閉じたキーは、ログの `key_guide.` の行に書かない
#[gpui_kit::test]
fn the_key_that_closed_the_basic_keys_is_not_logged(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    let lines = capture_log(|| keys(cx, "<f1>x"));
    let guide: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|line| line.starts_with("key_guide."))
        .collect();
    assert_eq!(
        guide,
        [
            "key_guide.overview_opened reader=Text",
            "key_guide.overview_closed by=key",
        ]
    );
    assert_eq!(message(&tab, cx), None);
}
