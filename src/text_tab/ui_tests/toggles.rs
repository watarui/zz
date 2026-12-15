//! メニューバー・ショートカット・ステータスバーの表示と読み取り専用の切り替え（Action）: パレットから選んだときと
//! 同じく、付帯情報に渡して本文の画面の見せ方を変える

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::layout::gutter::LineNumbers;
use zz_core::layout::scroll::SoftWrap;
use zz_core::layout::view::Invisibles;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::untitled_session;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, input, keys, press, render, set_clipboard};

fn open(cx: &mut TestAppContext) -> (Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(
        cx,
        &host,
        Some(untitled_session("one\n")),
        text_pane_config(),
    );
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 本文の画面の今の見せ方
fn options(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> crate::text_pane::PaneOptions {
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        super::super::pane_options(&tab.document, &tab.config)
    })
}

#[gpui_kit::test]
fn toggle_soft_wrap_action_flips_wrapping(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).soft_wrap;
    act(cx, crate::actions::ToggleSoftWrap);
    let after = options(&tab, cx).soft_wrap;
    assert_ne!(after, before, "{}", summary(&tab, cx));
    let expected = match before {
        SoftWrap::On => SoftWrap::Off,
        SoftWrap::Off => SoftWrap::On,
    };
    assert_eq!(after, expected);
}

#[gpui_kit::test]
fn toggle_line_numbers_action_flips_line_numbers(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).line_numbers;
    act(cx, crate::actions::ToggleLineNumbers);
    let expected = match before {
        LineNumbers::Shown => LineNumbers::Hidden,
        LineNumbers::Hidden => LineNumbers::Shown,
        LineNumbers::Labeled(_) => unreachable!("ファイルのタブは行の飾りを出さない"),
    };
    assert_eq!(
        options(&tab, cx).line_numbers,
        expected,
        "{}",
        summary(&tab, cx)
    );
}

#[gpui_kit::test]
fn toggle_invisibles_action_flips_invisibles(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).invisibles;
    act(cx, crate::actions::ToggleInvisibles);
    let expected = match before {
        Invisibles::Shown => Invisibles::Hidden,
        Invisibles::Hidden => Invisibles::Shown,
    };
    assert_eq!(
        options(&tab, cx).invisibles,
        expected,
        "{}",
        summary(&tab, cx)
    );
}

#[gpui_kit::test]
fn toggle_highlight_action_flips_highlighting(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let highlights =
        |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).document.highlights());
    let before = highlights(cx);
    act(cx, crate::actions::ToggleHighlight);
    assert_ne!(highlights(cx), before, "{}", summary(&tab, cx));
}

// ---- 色付け ----

/// ファイル `path`（中身 `text`）をテキストのタブで開き、裏の解析を済ませる
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(std::path::Path::new(path), window, cx);
        });
    });
    cx.run_until_parked();
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 本文の画面が 1 行目に付けている色の数（裏の解析を済ませてから数える）
fn colored(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|_, cx| tab.read(cx).pane().read(cx).line_colors(0, cx).len())
}

const RUST: &str = "fn main() {}\n";

/// メニューバー・ショートカットの色付けの切り替えで、本文の画面の色が消え、もう 1 度で戻る
#[gpui_kit::test]
fn toggle_highlight_action_turns_the_colors_off_and_on(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.rs", RUST);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    act(cx, crate::actions::ToggleHighlight);
    assert_eq!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    act(cx, crate::actions::ToggleHighlight);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// パレットの「Toggle Syntax Highlighting」でも、本文の画面の色が消える
#[gpui_kit::test]
fn the_palette_turns_the_colors_off(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.rs", RUST);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    act(cx, crate::actions::ToggleSearchEverywhere);
    input(cx, ">edit: toggle syntax highlighting");
    press(cx, "enter");
    assert_eq!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// 開いたときに大きいテキストは色を付けず、切り替えれば付ける（文書の画面と同じ決まり）
#[gpui_kit::test]
fn a_large_text_is_colored_only_when_turned_on(cx: &mut TestAppContext) {
    let big = RUST.repeat(zz_core::app::document::LARGE_TEXT_BYTES / RUST.len() + 1);
    let (tab, cx) = open_file(cx, "/w/a.rs", &big);
    assert_eq!(colored(&tab, cx), 0);
    act(cx, crate::actions::ToggleHighlight);
    assert_ne!(colored(&tab, cx), 0);
}

/// 色を付けるかは開いたときの大きさで決まり、貼って大きくなっても色は消えない
#[gpui_kit::test]
fn a_text_that_grows_large_keeps_its_colors(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.rs", RUST);
    assert_ne!(colored(&tab, cx), 0);
    let big = "// x\n".repeat(zz_core::app::document::LARGE_TEXT_BYTES / 5 + 1);
    set_clipboard(cx, &big);
    keys(cx, "Gp");
    assert!(
        cx.update(|_, cx| tab.read(cx).text().len()) > zz_core::app::document::LARGE_TEXT_BYTES
    );
    assert_ne!(colored(&tab, cx), 0);
}

#[gpui_kit::test]
fn toggle_read_only_action_makes_the_tab_read_only(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    assert!(!cx.update(|_, cx| tab.read(cx).is_read_only()));
    act(cx, crate::actions::ToggleReadOnly);
    assert!(
        cx.update(|_, cx| tab.read(cx).is_read_only()),
        "{}",
        summary(&tab, cx)
    );
}

// MARK: ショートカット・ステータスバー

/// 表示の切り替えのショートカット（macOS は Ctrl-Cmd、Linux は Ctrl-Alt。`keymap` と同じ）
fn toggle_key(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("ctrl-cmd-{key}")
    } else {
        format!("ctrl-alt-{key}")
    }
}

/// 中身 `text` の無題のタブを、設定を `configure` で変えて開く
fn open_with<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = text_pane_config();
    configure(&mut config);
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), config);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 描いた画面の行の数
fn drawn_rows(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_rows().len())
}

/// 描いたガターの幅
fn gutter_width(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).gutter_width())
        .expect("the pane is drawn")
}

/// 描いた不可視文字の数
fn drawn_invisibles(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_invisibles().len())
}

/// 折り返しのショートカットで、長い 1 行を 1 つの画面の行に並べ、もう一度押すと折り返す
#[gpui_kit::test]
fn the_wrap_shortcut_lays_a_long_line_out_on_one_row_and_back(cx: &mut TestAppContext) {
    let (tab, cx) = open_with(cx, &format!("{}\nend\n", "word ".repeat(400)), |_| {});
    let wrapped = drawn_rows(&tab, cx);
    press(cx, &toggle_key("w"));
    assert_eq!(drawn_rows(&tab, cx), 2, "{}", summary(&tab, cx));
    press(cx, &toggle_key("w"));
    assert_eq!(drawn_rows(&tab, cx), wrapped);
}

/// CSV をテキストで見せるときは折り返さない（設定 `editor.soft_wrap` に従わない）。ショートカットで折り返せる
#[gpui_kit::test]
fn csv_is_not_wrapped_by_default_and_can_be_wrapped(cx: &mut TestAppContext) {
    const PATH: &str = "/w/a.csv";
    let text = format!("{}\nend\n", "word,".repeat(400));
    let host = Arc::new(MemoryHost::default().with_file(PATH, &text));
    let mut config = text_pane_config();
    config.csv.table = false;
    let (workspace, cx) = open_window(cx, &host, None, config);
    super::open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    assert_eq!(drawn_rows(&tab, cx), 2, "{}", summary(&tab, cx));
    press(cx, &toggle_key("w"));
    assert!(drawn_rows(&tab, cx) > 2, "{}", summary(&tab, cx));
}

/// 行番号のショートカットで、ガターの行番号を隠し、もう一度押すと見せる
#[gpui_kit::test]
fn the_line_numbers_shortcut_hides_and_shows_the_gutter(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let with_numbers = gutter_width(&tab, cx);
    press(cx, &toggle_key("l"));
    let without = gutter_width(&tab, cx);
    assert!(without < with_numbers, "{without} < {with_numbers}");
    press(cx, &toggle_key("l"));
    assert!((gutter_width(&tab, cx) - with_numbers).abs() < f32::EPSILON);
}

/// 不可視文字のショートカットで、記号を隠し、もう一度押すと見せる
#[gpui_kit::test]
fn the_invisibles_shortcut_hides_and_shows_invisible_characters(cx: &mut TestAppContext) {
    let (tab, cx) = open_with(cx, "a b\n", |_| {});
    assert_ne!(drawn_invisibles(&tab, cx), 0);
    press(cx, &toggle_key("i"));
    assert_eq!(drawn_invisibles(&tab, cx), 0);
    press(cx, &toggle_key("i"));
    assert_ne!(drawn_invisibles(&tab, cx), 0);
}

/// Vim を使わないとき（本文にフォーカスがあっても）も、メニューの Action が届く
#[gpui_kit::test]
fn menu_actions_toggle_the_view_without_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open_with(cx, "a b\n", |config| config.keymap = KeyStyle::Plain);
    let before = options(&tab, cx);
    act(cx, crate::actions::ToggleSoftWrap);
    act(cx, crate::actions::ToggleLineNumbers);
    act(cx, crate::actions::ToggleInvisibles);
    let after = options(&tab, cx);
    assert_ne!(after.soft_wrap, before.soft_wrap);
    assert_ne!(after.line_numbers, before.line_numbers);
    assert_ne!(after.invisibles, before.invisibles);
}

/// 読み取り専用の切り替えは、どちらへ切り替えたかを知らせる
#[gpui_kit::test]
fn the_read_only_toggle_tells_which_way_it_switched(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    act(cx, crate::actions::ToggleReadOnly);
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.message()).as_deref(),
        Some("Switched to read-only")
    );
    act(cx, crate::actions::ToggleReadOnly);
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.message()).as_deref(),
        Some("Switched to editable")
    );
}

/// ステータスバーの折り返しの切り替えを押すと、折り返しが替わる
#[gpui_kit::test]
fn the_status_bar_toggles_wrapping(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).soft_wrap;
    cx.update(|window, cx| window.click("wrap", cx));
    cx.run_until_parked();
    assert_ne!(options(&tab, cx).soft_wrap, before, "{}", summary(&tab, cx));
}

/// 表を出している間は、ステータスバーに折り返しの切り替えを出さない（読み取り専用の切り替えは出す）
#[gpui_kit::test]
fn the_table_hides_the_wrap_button(cx: &mut TestAppContext) {
    const PATH: &str = "/w/a.csv";
    let host = Arc::new(MemoryHost::default().with_file(PATH, "a,b\nc,d\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    super::open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    assert!(tab.read_with(cx, |tab, _| tab.shows_table()));
    render(cx);
    cx.update(|window, _| {
        assert!(window.try_find("read-only").is_some());
        assert!(window.try_find("wrap").is_none());
    });
}
