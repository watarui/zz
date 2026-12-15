//! 本文の画面だけを見えないウインドウに出し、描いた描くものの列と Core の状態を、ヘルパー（[`super::testing`]）越しに
//! 確かめるテスト

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _,
    Render, ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window, div,
    point, px,
};
use zz_core::app::diff::{LineInfo, LineKind, ListingLabels};
use zz_core::layout::gutter::{Gutter, LineNumbers, MarkStrip, number_digits};
use zz_core::layout::row_labels::{FillKind, LabelDigits, RowBackground, RowLabels as _, RowSign};
use zz_core::layout::scroll::{LineRow, SoftWrap};

use super::{Current, PaneEvent, PaneOptions, Reach, TextPane};
use crate::test_support::{press, render};

/// 画面の幅と高さ（px）
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 200.0;

/// 本文の画面を、決まった大きさの入れ物に入れる
struct Frame {
    pane: Entity<TextPane>,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .text_size(px(10.))
            .child(self.pane.clone())
    }
}

/// テキスト `text`（言語はパス `path` から）を出した本文の画面
fn open<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    soft_wrap: SoftWrap,
    reach: Reach,
) -> (Entity<TextPane>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let language = crate::languages::detect_path(Path::new(path));
    let text = gpui_kit::base::input::Rope::from(text);
    let (frame, cx) = cx.add_window_view(|_, cx| {
        let pane = cx.new(|cx| {
            let options = PaneOptions {
                soft_wrap,
                ..PaneOptions::reading()
            };
            let mut pane = TextPane::new(options, reach, cx);
            pane.replace(text, &language, cx);
            pane
        });
        Frame { pane }
    });
    let pane = cx.update(|_, cx| frame.read(cx).pane.clone());
    cx.run_until_parked();
    render(cx);
    (pane, cx)
}

/// `count` 行のテキスト（`line 1` から）
fn numbered(count: usize) -> String {
    (1..=count)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn shown(pane: &Entity<TextPane>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| pane.read(cx).shown_text())
}

fn top(pane: &Entity<TextPane>, cx: &mut VisualTestContext) -> LineRow {
    cx.update(|_, cx| pane.read(cx).top())
}

/// 画面の真ん中でホイールを `lines` 行分回す（下へは正）
fn wheel(cx: &mut VisualTestContext, lines: f32) {
    cx.simulate_event(ScrollEvent {
        position: point(px(WIDTH / 2.0), px(HEIGHT / 2.0)),
        delta: ScrollDelta::Lines(point(0.0, -lines)),
        ..ScrollEvent::default()
    });
    render(cx);
}

/// 見えている行が、行番号を付けて上から出る。主のカーソルは頭にあり、その行を現在行として描く
#[gpui_kit::test]
fn the_text_appears_with_line_numbers(cx: &mut TestAppContext) {
    let (pane, cx) = open(
        cx,
        "a.txt",
        "alpha\nbeta\n\ngamma",
        SoftWrap::Off,
        Reach::Wheel,
    );
    let rows = cx.update(|_, cx| pane.read(cx).shown_rows());
    let numbered: Vec<(Option<usize>, &str)> = rows
        .iter()
        .map(|row| (row.number, row.text.as_str()))
        .collect();
    assert_eq!(
        numbered,
        [
            (Some(1), "alpha"),
            (Some(2), "beta"),
            (Some(3), ""),
            (Some(4), "gamma"),
        ]
    );
    let (cursor, rect) = cx.update(|_, cx| pane.read(cx).cursor());
    assert_eq!(cursor, 0);
    assert_eq!(rect.map(|rect| rect.y), Some(0.0));
    let current = cx.update(|_, cx| pane.read(cx).current_line());
    assert_eq!(current.map(|rect| rect.y), Some(0.0));
}

/// 置き換えると、新しいテキストを頭から出す
#[gpui_kit::test]
fn replacing_the_text_shows_the_new_text_from_the_top(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(100), SoftWrap::Off, Reach::Scrolling);
    wheel(cx, 10.0);
    assert_eq!(top(&pane, cx).line, 10);
    cx.update(|_, cx| {
        let language = crate::languages::detect_path(Path::new("b.txt"));
        pane.update(cx, |pane, cx| {
            pane.replace(gpui_kit::base::input::Rope::from("other"), &language, cx);
        });
    });
    render(cx);
    assert_eq!(top(&pane, cx), LineRow::default());
    assert_eq!(shown(&pane, cx), ["other"]);
}

/// 折り返すと、長い行の続きは行番号のない画面の行に出る
#[gpui_kit::test]
fn wrapped_rows_continue_without_numbers(cx: &mut TestAppContext) {
    let long = "word ".repeat(40);
    let (pane, cx) = open(
        cx,
        "a.txt",
        &format!("{long}\nend"),
        SoftWrap::On,
        Reach::Wheel,
    );
    let rows = cx.update(|_, cx| pane.read(cx).shown_rows());
    assert!(rows.len() > 2, "{rows:?}");
    assert_eq!((rows[0].line, rows[0].number), (0, Some(1)));
    assert_eq!((rows[1].line, rows[1].number), (0, None));
    let joined: String = rows
        .iter()
        .filter(|row| row.line == 0)
        .map(|row| row.text.as_str())
        .collect();
    assert_eq!(joined, long);
    assert_eq!(rows.last().map(|row| row.number), Some(Some(2)));
}

/// ホイールを回すと、見えている行が変わる。頭より上へは行かない
#[gpui_kit::test]
fn the_wheel_changes_the_visible_lines(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(100), SoftWrap::Off, Reach::Scrolling);
    assert_eq!(shown(&pane, cx).first().map(String::as_str), Some("line 1"));
    wheel(cx, 3.0);
    assert_eq!(top(&pane, cx), LineRow { line: 3, row: 0 });
    assert_eq!(shown(&pane, cx).first().map(String::as_str), Some("line 4"));
    wheel(cx, -10.0);
    assert_eq!(top(&pane, cx), LineRow::default());
}

/// ホイールだけを受ける画面は、スクロールバーの溝の上を押して引いても動かない
#[gpui_kit::test]
fn a_wheel_only_pane_ignores_dragging_on_the_track(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(100), SoftWrap::Off, Reach::Wheel);
    let x = cx
        .update(|_, cx| pane.read(cx).track_x())
        .unwrap_or_default();
    cx.simulate_mouse_down(point(px(x), px(10.0)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(px(x), px(HEIGHT - 10.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(x), px(HEIGHT - 10.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    render(cx);
    assert_eq!(top(&pane, cx), LineRow::default());
}

/// 上下の矢印で 1 行、Page Down で画面 1 つ分（1 行を残す）送る
#[gpui_kit::test]
fn keys_scroll_by_rows_and_pages(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(100), SoftWrap::Off, Reach::Scrolling);
    cx.update(|window, cx| pane.update(cx, |pane, cx| pane.focus(window, cx)));
    press(cx, "down");
    render(cx);
    assert_eq!(top(&pane, cx).line, 1);
    let rows = shown(&pane, cx).len();
    press(cx, "pagedown");
    render(cx);
    // 一部だけ見えている下の端の画面の行と、残す 1 行の分
    assert_eq!(top(&pane, cx).line, 1 + rows - 2);
    press(cx, "up");
    render(cx);
    assert_eq!(top(&pane, cx).line, rows - 2);
}

/// スクロールバーのつまみを下の端まで引くと、最後の行がいちばん上に来る
#[gpui_kit::test]
fn dragging_the_thumb_scrolls_to_the_end(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(100), SoftWrap::Off, Reach::Scrolling);
    let (thumb, x) = cx.update(|_, cx| {
        let pane = pane.read(cx);
        (pane.thumb(), pane.track_x())
    });
    let thumb = thumb.unwrap_or_default();
    let x = x.unwrap_or_default();
    assert!(thumb.end > thumb.start, "スクロールバーがない");
    let grab = point(px(x), px(thumb.start + 2.0));
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(px(x), px(HEIGHT + 50.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(x), px(HEIGHT + 50.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    render(cx);
    assert_eq!(top(&pane, cx), LineRow { line: 99, row: 0 });
    assert_eq!(shown(&pane, cx), ["line 100"]);
    // 離したあとに動かしても、もう引かない
    cx.simulate_mouse_move(point(px(x), px(10.0)), None, Modifiers::none());
    render(cx);
    assert_eq!(top(&pane, cx).line, 99);
}

/// つまみのない溝を押すと、つまみの真ん中が押した所に来るまでスクロールする
#[gpui_kit::test]
fn pressing_the_empty_track_brings_the_thumb_there(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(400), SoftWrap::Off, Reach::Scrolling);
    let x = cx
        .update(|_, cx| pane.read(cx).track_x())
        .unwrap_or_default();
    let pressed = HEIGHT * 0.6;
    let at = point(px(x), px(pressed));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    render(cx);
    assert_ne!(top(&pane, cx), LineRow::default(), "スクロールしていない");
    let thumb = cx
        .update(|_, cx| pane.read(cx).thumb())
        .expect("the text scrolls");
    let middle = f32::midpoint(thumb.start, thumb.end);
    assert!((middle - pressed).abs() <= 1.0, "{thumb:?} {pressed}");
}

/// Tree-sitter の言語は、裏で解析し終えてから色が付く
#[gpui_kit::test]
fn grammar_colors_arrive_from_the_background(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let language = crate::languages::detect_path(Path::new("a.rs"));
    let (frame, cx) = cx.add_window_view(|_, cx| {
        let pane = cx.new(|cx| TextPane::new(PaneOptions::reading(), Reach::Wheel, cx));
        Frame { pane }
    });
    let pane = cx.update(|_, cx| frame.read(cx).pane.clone());
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            let text = gpui_kit::base::input::Rope::from("fn main() {}\n// note");
            pane.replace(text, &language, cx);
        });
    });
    assert!(cx.update(|_, cx| pane.read(cx).is_parsing()));
    assert_eq!(cx.update(|_, cx| pane.read(cx).line_colors(0, cx)), []);
    cx.run_until_parked();
    render(cx);
    assert!(!cx.update(|_, cx| pane.read(cx).is_parsing()));
    let colors = cx.update(|_, cx| pane.read(cx).line_colors(0, cx));
    assert!(
        colors.iter().any(|(range, _)| *range == (0..2)),
        "{colors:?}"
    );
    assert_eq!(shown(&pane, cx), ["fn main() {}", "// note"]);
}

/// CSV の列の色は、裏で解析せずに付く
#[gpui_kit::test]
fn csv_columns_are_colored_without_a_worker(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.csv", "a,b,c\n1,2,3", SoftWrap::Off, Reach::Wheel);
    assert!(!cx.update(|_, cx| pane.read(cx).is_parsing()));
    let colors = cx.update(|_, cx| pane.read(cx).line_colors(1, cx));
    let ranges: Vec<_> = colors.iter().map(|(range, _)| range.clone()).collect();
    assert_eq!(ranges, [0..1, 2..3, 4..5]);
    assert_ne!(colors[0].1, colors[1].1);
}

/// 大きいテキストでは、Tree-sitter のワーカーを作らず、色を付けない
#[gpui_kit::test]
fn large_text_has_no_grammar_worker(cx: &mut TestAppContext) {
    let line = "let x = 1;\n";
    let big = line.repeat(zz_core::app::document::LARGE_TEXT_BYTES / line.len() + 1);
    let (pane, cx) = open(cx, "a.rs", &big, SoftWrap::Off, Reach::Wheel);
    assert!(!cx.update(|_, cx| pane.read(cx).is_parsing()));
    assert_eq!(cx.update(|_, cx| pane.read(cx).line_colors(0, cx)), []);
    assert_eq!(
        shown(&pane, cx).first().map(String::as_str),
        Some("let x = 1;")
    );
}

/// 行番号の色はテーマの行番号の色（現在行は現在行の行番号の色）。テーマになければ、文字の色と薄い文字の色
#[gpui_kit::test]
fn line_numbers_take_the_theme_colors(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, "a.txt", "one\ntwo", SoftWrap::Off, Reach::Wheel);
    let (current, other) = (gpui_kit::red(), gpui_kit::blue());
    cx.update(|_, cx| {
        let style = &mut std::sync::Arc::make_mut(&mut Theme::global_mut(cx).highlight_theme).style;
        style.editor_active_line_number = Some(current);
        style.editor_line_number = Some(other);
    });
    let colors = cx.update(|_, cx| {
        (
            super::number_color(Current::Yes, cx),
            super::number_color(Current::No, cx),
        )
    });
    assert_eq!(colors, (current, other));
    cx.update(|_, cx| {
        let style = &mut std::sync::Arc::make_mut(&mut Theme::global_mut(cx).highlight_theme).style;
        style.editor_active_line_number = None;
        style.editor_line_number = None;
    });
    let theme = cx.update(|_, cx| (cx.theme().foreground, cx.theme().muted_foreground));
    let colors = cx.update(|_, cx| {
        (
            super::number_color(Current::Yes, cx),
            super::number_color(Current::No, cx),
        )
    });
    assert_eq!(colors, theme);
}

/// 差分の一覧の行の飾り（変更前 1 行を消して 2 行に変えた、上下の一覧）を出した本文の画面
#[expect(
    clippy::single_range_in_vec_init,
    reason = "変わった所が 1 つだけの行の範囲をそのまま書く"
)]
fn open_labeled(
    cx: &mut TestAppContext,
    line_numbers: fn(LabelDigits) -> LineNumbers,
) -> (Entity<TextPane>, &mut VisualTestContext) {
    let (pane, cx) = open(
        cx,
        "a.txt",
        "same\nold\nnew one\nnew two",
        SoftWrap::Off,
        Reach::Scrolling,
    );
    let line = |kind, old, new, changed: Vec<Range<usize>>| LineInfo {
        kind,
        old,
        new,
        changed,
    };
    let labels = ListingLabels::new(Rc::from(vec![
        line(LineKind::Same, Some(1), Some(1), Vec::new()),
        line(LineKind::Removed, Some(2), None, vec![5..8]),
        line(LineKind::Added, None, Some(2), vec![9..12, 13..16]),
        line(LineKind::Added, None, Some(3), Vec::new()),
    ]));
    let digits = labels.digits();
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            let options = PaneOptions {
                line_numbers: line_numbers(digits),
                ..pane.options
            };
            pane.set_options(options, cx);
            pane.label_rows(Some(Rc::new(labels)), cx);
        });
    });
    render(cx);
    (pane, cx)
}

/// 行番号の代わりに行の飾りの欄を出すと、画面の行ごとに飾りを描き、変わった文字を画面の行ごとの四角で塗る
#[gpui_kit::test]
fn row_labels_replace_the_line_numbers(cx: &mut TestAppContext) {
    let (pane, cx) = open_labeled(cx, LineNumbers::Labeled);
    let labels = cx.update(|_, cx| pane.read(cx).drawn_labels());
    let drawn: Vec<(Option<usize>, Option<usize>, RowSign, RowBackground)> = labels
        .iter()
        .filter_map(|(_, _, label)| *label)
        .map(|label| (label.old, label.new, label.sign, label.background))
        .collect();
    assert_eq!(
        drawn,
        [
            (Some(1), Some(1), RowSign::Blank, RowBackground::Plain),
            (Some(2), None, RowSign::Minus, RowBackground::Removed),
            (None, Some(2), RowSign::Plus, RowBackground::Added),
            (None, Some(3), RowSign::Plus, RowBackground::Added),
        ]
    );
    let fills: Vec<(FillKind, f32)> = cx.update(|_, cx| {
        pane.read(cx)
            .drawn_fills()
            .into_iter()
            .map(|(kind, rect)| (kind, rect.y))
            .collect()
    });
    let row = cx.update(|_, cx| {
        pane.read(cx)
            .drawn_screen()
            .map(|screen| screen.line_height)
    });
    let row = row.unwrap_or_default();
    assert_eq!(
        fills,
        [
            (FillKind::Removed, row),
            (FillKind::Added, 2.0 * row),
            (FillKind::Added, 2.0 * row),
        ]
    );
}

/// ガターの幅は欄の並び（数字 1 つの幅を 1 マス）。行番号を出す見せ方に戻すと、飾りも塗りも描かない
#[gpui_kit::test]
fn row_labels_are_drawn_only_while_line_numbers_are_labeled(cx: &mut TestAppContext) {
    let (pane, cx) = open_labeled(cx, LineNumbers::Labeled);
    let labeled = cx.update(|_, cx| pane.read(cx).gutter_width());
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            let options = PaneOptions {
                line_numbers: LineNumbers::Shown,
                ..pane.options
            };
            pane.set_options(options, cx);
        });
    });
    render(cx);
    let shown = cx
        .update(|_, cx| pane.read(cx).gutter_width())
        .unwrap_or_default();
    // 行番号の欄の幅から、数字 1 つの幅を求める
    let digits = f32::from(u16::try_from(number_digits(4)).unwrap_or(u16::MAX));
    let digit =
        (shown - Gutter::of(LineNumbers::Shown, MarkStrip::Released, 4, 0.0).width) / digits;
    let expected = Gutter::of(
        LineNumbers::Labeled(LabelDigits { old: 1, new: 1 }),
        MarkStrip::Released,
        4,
        digit,
    );
    assert_eq!(labeled, Some(expected.width));
    let labels = cx.update(|_, cx| pane.read(cx).drawn_labels());
    assert!(
        labels.iter().all(|(_, _, label)| label.is_none()),
        "{labels:?}"
    );
    assert_eq!(cx.update(|_, cx| pane.read(cx).drawn_fills()), []);
}

/// 行の飾りを渡しても、行番号を出す見せ方のままなら描かない
#[gpui_kit::test]
fn row_labels_need_the_labeled_line_numbers(cx: &mut TestAppContext) {
    let (pane, cx) = open_labeled(cx, |_| LineNumbers::Shown);
    let labels = cx.update(|_, cx| pane.read(cx).drawn_labels());
    assert!(
        labels.iter().all(|(_, _, label)| label.is_none()),
        "{labels:?}"
    );
    assert_eq!(cx.update(|_, cx| pane.read(cx).drawn_fills()), []);
}

/// いちばん上に見えている行が変わると、描いたときに持ち主に知らせる（変わらなければ知らせない）
#[gpui_kit::test]
fn scrolling_tells_the_owner(cx: &mut TestAppContext) {
    let (pane, cx) = open(cx, "a.txt", &numbered(100), SoftWrap::Off, Reach::Scrolling);
    let told = Rc::new(std::cell::Cell::new(0));
    let _subscription = cx.update(|_, cx| {
        let told = told.clone();
        cx.subscribe(&pane, move |_, event: &PaneEvent, _| {
            if *event == PaneEvent::Scrolled {
                told.set(told.get() + 1);
            }
        })
    });
    cx.update(|_, cx| pane.update(cx, |_, cx| cx.notify()));
    render(cx);
    assert_eq!(told.get(), 0);
    wheel(cx, 3.0);
    assert_eq!(told.get(), 1);
    assert_eq!(top(&pane, cx).line, 3);
    cx.update(|_, cx| pane.update(cx, |pane, cx| pane.scroll_to_line(40, cx)));
    render(cx);
    assert_eq!(told.get(), 2);
}
