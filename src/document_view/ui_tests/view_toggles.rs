//! 表示の切り替え（折り返し・行番号・不可視文字・読み取り専用）: ショートカット・メニューの Action と `:set`。
//!
//! 切り替えたものは付帯情報（このタブだけの上書き）に入り、エディタコンポーネントの表示に反映される。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{TABLE, act, keys, message, open, press, table};
use crate::actions::{ToggleInvisibles, ToggleLineNumbers, ToggleReadOnly, ToggleSoftWrap};
use crate::host::memory::MemoryHost;

/// 表示の切り替えのショートカット（macOS は Ctrl-Cmd、Linux は Ctrl-Alt。`keymap` と同じ）
fn toggle_key(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("ctrl-cmd-{key}")
    } else {
        format!("ctrl-alt-{key}")
    }
}

/// 1 行目が長く、2 行目が短いテキスト（折り返すと 2 行目が下にずれる）
fn long_first_line() -> String {
    format!("{}\nend\n", "word ".repeat(400))
}

fn soft_wraps(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.soft_wraps())
}

fn shows_line_numbers(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.document.shows_line_numbers(&view.config))
}

fn shows_invisibles(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.document.shows_invisibles())
}

/// 描き直したあとの、エディタコンポーネントが置いた `offset` の位置
fn position_of(
    view: &Entity<DocumentView>,
    offset: usize,
    cx: &mut VisualTestContext,
) -> gpui_kit::Point<Pixels> {
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .origin
    })
}

/// 描き直したあとの、本文の左端からテキストの左端までの幅（行番号を出すと広がる）
fn text_origin(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Pixels {
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        view.read(cx)
            .editor
            .read(cx)
            .text_origin_offset()
            .expect("the editor is laid out")
    })
}

// MARK: ショートカット（メニューの Action）

#[gpui_kit::test]
fn wrap_shortcut_lays_a_long_line_out_on_one_row_and_back(cx: &mut TestAppContext) {
    let text = long_first_line();
    let second_line = text.find("end").unwrap_or_default();
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    assert!(soft_wraps(&view, cx));
    let wrapped = position_of(&view, second_line, cx).y;
    press(cx, &toggle_key("w"));
    assert!(!soft_wraps(&view, cx));
    let unwrapped = position_of(&view, second_line, cx).y;
    assert!(unwrapped < wrapped, "{unwrapped:?} < {wrapped:?}");
    press(cx, &toggle_key("w"));
    assert!(soft_wraps(&view, cx));
    assert_eq!(position_of(&view, second_line, cx).y, wrapped);
}

/// 最初に描く前に決めた折り返し（差分の一覧の切り替え・設定と違う向きの `set_wrap`）は、最初の描画から効く。
/// 開いたままの設定の折り返しと同じ配置になる
#[gpui_kit::test]
fn wrapping_chosen_before_the_first_draw_is_laid_out_from_the_start(cx: &mut TestAppContext) {
    let text = long_first_line();
    let second_line = text.find("end").unwrap_or_default();
    // 設定のとおりに開いたときの、2 行目の位置（折り返す / 折り返さない）
    let mut expected = Vec::new();
    for soft_wrap in [true, false] {
        let (view, cx) = open(cx, "a.txt", &text, |config| {
            config.editor.soft_wrap = soft_wrap;
        });
        assert_eq!(soft_wraps(&view, cx), soft_wrap);
        expected.push(position_of(&view, second_line, cx).y);
    }
    assert!(expected[1] < expected[0], "{expected:?}");
    // 設定と逆の向きを、描く前に決める
    for (soft_wrap, expected) in [(false, expected[0]), (true, expected[1])] {
        let mut config = AppConfig::default();
        config.editor.soft_wrap = soft_wrap;
        let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
        let text = text.clone();
        let (view, cx) = super::show(cx, config, |config, window, cx| {
            let mut view = DocumentView::untitled(config, host, text, window, cx);
            view.set_soft_wrap(!soft_wrap, window, cx);
            view
        });
        assert_eq!(soft_wraps(&view, cx), !soft_wrap);
        assert_eq!(position_of(&view, second_line, cx).y, expected);
    }
}

/// CSV は既定で折り返さない（`csv.soft_wrap`）。ショートカットで折り返せる。設定で既定を折り返しにもできる
#[gpui_kit::test]
fn csv_is_not_wrapped_by_default_and_can_be_wrapped(cx: &mut TestAppContext) {
    let text = format!("{}\nend\n", "word,".repeat(400));
    let second_line = text.find("end").unwrap_or_default();
    let text_view = |config: &mut AppConfig| config.csv.table = false;
    let (view, cx) = open(cx, "a.csv", &text, text_view);
    assert!(!soft_wraps(&view, cx));
    let unwrapped = position_of(&view, second_line, cx).y;
    press(cx, &toggle_key("w"));
    assert!(soft_wraps(&view, cx));
    let wrapped = position_of(&view, second_line, cx).y;
    assert!(unwrapped < wrapped, "{unwrapped:?} < {wrapped:?}");
}

#[gpui_kit::test]
fn csv_wraps_from_the_start_when_the_setting_says_so(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", |config| {
        config.csv.table = false;
        config.csv.soft_wrap = true;
    });
    assert!(soft_wraps(&view, cx));
}

/// 表で開いても、下に置いたテキストのエディタは折り返さない（大きな CSV を開くときに折り返しを計算しない）
#[gpui_kit::test]
fn table_keeps_the_text_underneath_unwrapped(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", |_| {});
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert!(!soft_wraps(&view, cx));
}

#[gpui_kit::test]
fn line_numbers_shortcut_hides_and_shows_the_gutter(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    assert!(shows_line_numbers(&view, cx));
    let with_numbers = text_origin(&view, cx);
    press(cx, &toggle_key("l"));
    assert!(!shows_line_numbers(&view, cx));
    let without = text_origin(&view, cx);
    assert!(without < with_numbers, "{without:?} < {with_numbers:?}");
    press(cx, &toggle_key("l"));
    assert_eq!(text_origin(&view, cx), with_numbers);
}

/// 不可視文字は開いたときから見せていて、ショートカットで隠し、もう一度押すと見せる
#[gpui_kit::test]
fn invisibles_shortcut_hides_and_shows_invisible_characters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a b\n", |_| {});
    assert!(shows_invisibles(&view, cx));
    assert!(view.read_with(cx, |view, _| view.invisibles.is_shown()));
    press(cx, &toggle_key("i"));
    assert!(!shows_invisibles(&view, cx));
    assert!(!view.read_with(cx, |view, _| view.invisibles.is_shown()));
    press(cx, &toggle_key("i"));
    assert!(shows_invisibles(&view, cx));
    assert!(view.read_with(cx, |view, _| view.invisibles.is_shown()));
}

/// メニューの Action でも同じ（Vim を使わないとき、エディタにフォーカスがあっても届く）
#[gpui_kit::test]
fn menu_actions_toggle_the_view_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", super::without_vim);
    act(cx, ToggleSoftWrap);
    act(cx, ToggleLineNumbers);
    act(cx, ToggleInvisibles);
    assert!(!soft_wraps(&view, cx));
    assert!(!shows_line_numbers(&view, cx));
    assert!(!shows_invisibles(&view, cx));
}

#[gpui_kit::test]
fn read_only_toggle_tells_which_way_it_switched(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    act(cx, ToggleReadOnly);
    assert_eq!(
        message(&view, cx),
        ("Switched to read-only".to_string(), false)
    );
    act(cx, ToggleReadOnly);
    assert_eq!(
        message(&view, cx),
        ("Switched to editable".to_string(), false)
    );
}

// MARK: `:set`

#[gpui_kit::test]
fn set_nowrap_and_set_wrap_choose_wrapping(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, ":set nowrap<enter>");
    assert!(!soft_wraps(&view, cx));
    keys(cx, ":set wrap<enter>");
    assert!(soft_wraps(&view, cx));
}

#[gpui_kit::test]
fn set_wrap_with_bang_or_inv_flips_wrapping(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, ":set wrap!<enter>");
    assert!(!soft_wraps(&view, cx));
    keys(cx, ":set invwrap<enter>");
    assert!(soft_wraps(&view, cx));
}

#[gpui_kit::test]
fn set_nonu_and_set_number_choose_line_numbers(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    let with_numbers = text_origin(&view, cx);
    keys(cx, ":set nonu<enter>");
    assert!(!shows_line_numbers(&view, cx));
    assert!(text_origin(&view, cx) < with_numbers);
    keys(cx, ":set number<enter>");
    assert!(shows_line_numbers(&view, cx));
    assert_eq!(text_origin(&view, cx), with_numbers);
}

#[gpui_kit::test]
fn set_list_and_set_nolist_choose_invisibles(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, ":set nolist<enter>");
    assert!(!shows_invisibles(&view, cx));
    keys(cx, ":set list<enter>");
    assert!(shows_invisibles(&view, cx));
}

#[gpui_kit::test]
fn set_with_an_unknown_option_is_reported(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, ":set nowrapx<enter>");
    let (shown, error) = message(&view, cx);
    assert!(error, "{shown}");
    assert!(shown.contains("set nowrapx"), "{shown}");
    assert!(soft_wraps(&view, cx));
}

/// このタブで切り替えたものは、設定ファイルを読み直しても保つ
#[gpui_kit::test]
fn options_switched_in_the_tab_survive_a_settings_reload(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, ":set nowrap<enter>:set nonu<enter>:set nolist<enter>");
    let with_numbers_hidden = text_origin(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!soft_wraps(&view, cx));
    assert!(!shows_line_numbers(&view, cx));
    assert!(!shows_invisibles(&view, cx));
    assert_eq!(text_origin(&view, cx), with_numbers_hidden);
}

/// 切り替えていないものは、読み直した設定ファイルに従う
#[gpui_kit::test]
fn options_left_alone_follow_the_reloaded_settings(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            config.editor.soft_wrap = false;
            config.editor.line_numbers = false;
            view.set_config(config, window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!soft_wraps(&view, cx));
    assert!(!shows_line_numbers(&view, cx));
    assert!(shows_invisibles(&view, cx));
}

// MARK: ステータスバー

#[gpui_kit::test]
fn status_bar_toggles_read_only_and_wrap(cx: &mut TestAppContext) {
    use zz_core::app::document::Access;

    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    let access = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.document.access());
    let soft_wraps = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.soft_wraps());
    assert_eq!(access(cx), Access::Editable);
    cx.update(|window, cx| window.click("read-only", cx));
    cx.run_until_parked();
    assert_eq!(access(cx), Access::ReadOnly);
    cx.update(|window, cx| window.click("read-only", cx));
    cx.run_until_parked();
    assert_eq!(access(cx), Access::Editable);
    let before = soft_wraps(cx);
    cx.update(|window, cx| window.click("wrap", cx));
    cx.run_until_parked();
    assert_eq!(soft_wraps(cx), !before);
}

#[gpui_kit::test]
fn table_view_hides_wrap_button(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("read-only").is_some());
        assert!(window.try_find("wrap").is_none());
    });
}
