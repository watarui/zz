//! 変更箇所の印の帯（行番号の左）。設定が ON なら、差分の一覧のほかのタブで帯の場所を取る。

use std::sync::Arc;

use gpui_kit::{AppContext as _, Entity, Pixels, TestAppContext, VisualTestContext, px};
use zz_core::app::diff::DiffInput;
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{keys, open, open_untitled, table};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::test_support::render;

/// 帯の幅（3 px）と、行番号との間（4 px）
const STRIP_WIDTH: Pixels = px(7.);

fn has_strip(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.change_marks.has_strip())
}

/// 描き直したあとの、本文の左端からテキストの左端までの幅（行番号の欄と帯を含む）
fn text_origin(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Pixels {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.editor
            .read(cx)
            .text_origin_offset()
            .expect("the editor is laid out")
    })
}

fn set_change_marks(view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext) {
    let mut config = view.read_with(cx, |view, _| view.config.clone());
    config.editor.change_marks = on;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    cx.run_until_parked();
}

fn off(config: &mut AppConfig) {
    config.editor.change_marks = false;
}

// MARK: 帯の場所

/// 設定が ON なら、開いたファイルは印がなくても帯の場所を取り、テキストが 7 px 右に寄る。OFF にすると帯を放して
/// 戻り、ON に戻すとまた取る
#[gpui_kit::test]
fn the_strip_takes_seven_pixels_while_the_setting_is_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    assert!(has_strip(&view, cx));
    let with_strip = text_origin(&view, cx);
    set_change_marks(&view, false, cx);
    assert!(!has_strip(&view, cx));
    let without = text_origin(&view, cx);
    assert_eq!(with_strip - without, STRIP_WIDTH);
    set_change_marks(&view, true, cx);
    assert!(has_strip(&view, cx));
    assert_eq!(text_origin(&view, cx), with_strip);
}

/// 行番号を消しても、帯は場所を取ったまま（テキストの左に残る）
#[gpui_kit::test]
fn the_strip_stays_without_line_numbers(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", off);
    keys(cx, ":set nonu<enter>");
    let without = text_origin(&view, cx);
    set_change_marks(&view, true, cx);
    assert!(has_strip(&view, cx));
    assert_eq!(text_origin(&view, cx) - without, STRIP_WIDTH);
}

/// 設定を切って開いたタブには帯がない
#[gpui_kit::test]
fn a_tab_opened_with_the_setting_off_has_no_strip(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", off);
    assert!(!has_strip(&view, cx));
}

/// 無題のタブも帯の場所を取る（比べる相手がないので印は出ないが、保存したら出る。そのとき本文が動かない）
#[gpui_kit::test]
fn an_untitled_tab_reserves_the_strip(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "abc\n");
    assert!(has_strip(&view, cx));
}

/// 表で開いても帯を取ったまま（テキストに戻ったとき本文が動かない）
#[gpui_kit::test]
fn a_table_keeps_the_strip(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    assert!(view.read_with(cx, |view, _| view.body.table().is_some()));
    assert!(has_strip(&view, cx));
}

/// 差分の一覧は帯を取らない（行番号の左に自分で記号を描く）
#[gpui_kit::test]
fn the_diff_listing_has_no_strip(cx: &mut TestAppContext) {
    let side = |title: &str, text: &str| DiffInput {
        title: title.to_string(),
        text: text.into(),
    };
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    let diff = cx.update(|window, cx| {
        let (old, new) = (side("old.txt", "a\nb\n"), side("new.txt", "a\nc\n"));
        let config = AppConfig::default();
        let view = cx.new(|cx| DiffView::new(old, new, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    let listings = diff.read_with(cx, |diff, _| diff.listing_views());
    assert_ne!(listings.len(), 0);
    for listing in &listings {
        assert!(listing.read_with(cx, |listing, _| listing.is_diff_listing()));
        assert!(!has_strip(listing, cx));
    }
}
