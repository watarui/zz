//! 狭いウインドウのステータスバー: 幅が足りなければ、キーガイドの案内を隠す → 知らせを切り詰める → レコードの
//! 案内を切り詰める、の順で収める。ボタン（読み取り専用・折り返し・言語・改行コード・文字コード）は縮めず、
//! ウインドウの中に残る。
//!
//! 何をどこまで出すかの決め方は `zz-core`（`layout::status_fit`）の単体テストで確かめている。ここでは画面との
//! つなぎ込み（描いたフレームで幅を測り、次に描くときにそれで収めること）を確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Pixels, TestAppContext, VisualTestContext, px, size};
use zz_core::i18n::Message;

use super::super::notices::Shown;
use super::super::records::STATUS_ID;
use super::super::status_bar::{FIXED_ID, KEY_GUIDE_HINT_ID, MODE_BADGE_ID, RIGHT_ID};
use super::open;
use super::records::open_records;
use crate::test_support::{render, summary};

/// 縮めないボタン
const BUTTONS: [&str; 5] = ["read-only", "wrap", "language", "line-ending", "encoding"];

/// 縮めない物のほかに要る幅（左のモード表示と知らせの間 8・左と右の間 16・右端の余白 12）
const SPACING: Pixels = px(36.);

const TEXT: &str = "first line\nsecond line\n";

/// ステータスバーの要素の場所（描いたあと）
struct Placed {
    /// ウインドウの幅
    window: Pixels,
    badge: Bounds<Pixels>,
    /// 右側全体
    right: Bounds<Pixels>,
    /// 位置・ボタン・レコードの案内
    fixed: Bounds<Pixels>,
    hint: Option<Bounds<Pixels>>,
    records: Option<Bounds<Pixels>>,
    buttons: Vec<Bounds<Pixels>>,
}

/// 2 度描いてから、ステータスバーの要素の場所を読む（1 度目に描いたフレームで測った幅で、2 度目の収め方が決まる）
fn placed(cx: &mut VisualTestContext) -> Placed {
    render(cx);
    render(cx);
    cx.update(|window, _| Placed {
        window: window.viewport_size().width,
        badge: window.find(MODE_BADGE_ID).bounds(),
        right: window.find(RIGHT_ID).bounds(),
        fixed: window.find(FIXED_ID).bounds(),
        hint: window.try_find(KEY_GUIDE_HINT_ID).map(|hint| hint.bounds()),
        records: window.try_find(STATUS_ID).map(|records| records.bounds()),
        buttons: BUTTONS
            .iter()
            .map(|button| window.find(*button).bounds())
            .collect(),
    })
}

/// ボタンは縮まず（広いウインドウと同じ大きさ）、どれもウインドウの中にある
fn assert_buttons_inside(narrow: &Placed, wide: &Placed, what: &str) {
    for ((button, before), name) in narrow.buttons.iter().zip(&wide.buttons).zip(BUTTONS) {
        assert_eq!(button.size, before.size, "{what}: {name}");
        assert!(
            button.left() >= px(0.) && button.right() <= narrow.window,
            "{what}: {name} {button:?} {:?}",
            narrow.window
        );
    }
    assert!(
        narrow.fixed.right() <= narrow.window,
        "{what}: {:?}",
        narrow.fixed
    );
    assert!(
        narrow.right.right() <= narrow.window,
        "{what}: {:?}",
        narrow.right
    );
}

fn resize(cx: &mut VisualTestContext, width: Pixels) {
    cx.simulate_resize(size(width, px(400.)));
}

/// 広いウインドウでは全部を出す。ボタンとキーガイドの案内が入るだけの幅がなくなると、まず案内を隠す（ボタンは
/// 残る）。広げ直すと、また出す
#[gpui_kit::test]
fn a_narrow_window_hides_the_key_guide_hint_first(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let wide = placed(cx);
    let hint = wide.hint.expect("広いウインドウでは案内を出す");
    assert!(hint.right() <= wide.window);
    // 案内を隠せば入り、案内を出すと入らない幅（案内は右端の余白より広い）
    assert!(hint.size.width > SPACING, "{hint:?}");
    resize(
        cx,
        wide.badge.size.width + wide.fixed.size.width + hint.size.width,
    );
    let narrow = placed(cx);
    assert_eq!(narrow.hint, None, "{}", summary(&view, cx));
    assert_buttons_inside(&narrow, &wide, "案内を隠した");
    // 広げ直すと、また出す（高さは変えたので、横の場所と大きさで比べる）
    resize(cx, wide.window);
    let again = placed(cx);
    let across = |bounds: Bounds<Pixels>| (bounds.left(), bounds.size);
    assert_eq!(again.hint.map(across), Some(across(hint)));
    assert_eq!(across(again.fixed), across(wide.fixed));
}

/// 長い知らせ（ウインドウより広い）は、終わりを切り詰める。位置とボタンは押し出されず、ウインドウの中に残る
#[gpui_kit::test]
fn a_long_notice_is_truncated_and_keeps_the_buttons_inside(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    resize(cx, px(1280.));
    let wide = placed(cx);
    // 知らせの文は `'static` の文字列で作る（テストの 1 回だけなので、手放さなくてよい）
    let long: &'static str = String::leak(
        ["Cannot open /nonexistent/zz/a/very/long/path/to/a/file.txt"; 40].join(" / "),
    );
    view.update(cx, |view, _| {
        view.show_notice(Shown::error(&Message::from(long)));
    });
    let narrow = placed(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.notice_text().map(str::to_string)),
        Some(long.to_string()),
        "知らせの文は切り詰めない（描くときだけ切り詰める）"
    );
    assert_eq!(narrow.hint, None, "先に案内を隠す");
    assert_buttons_inside(&narrow, &wide, "長い知らせ");
    assert!(narrow.fixed.left() > narrow.badge.right());
}

/// レコードの案内は、案内を隠し、知らせを切り詰めても入らないときに、最後に切り詰める。ボタンは残る
#[gpui_kit::test]
fn the_records_readout_is_truncated_last(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    let wide = placed(cx);
    let records = wide.records.expect("レコードのタブでは案内を出す");
    assert!(wide.hint.is_some());
    // 案内を隠し、レコードの案内の半分ほどが入る幅
    let fixed = wide.fixed.size.width - records.size.width;
    resize(
        cx,
        wide.badge.size.width + SPACING + fixed + records.size.width / 2.,
    );
    let narrow = placed(cx);
    assert_eq!(narrow.hint, None, "{}", summary(&view, cx));
    let truncated = narrow.records.expect("切り詰めても描く");
    assert!(
        truncated.size.width < records.size.width && truncated.size.width > px(0.),
        "{truncated:?} {records:?}"
    );
    assert!(truncated.right() <= narrow.window, "{truncated:?}");
    assert_buttons_inside(&narrow, &wide, "レコードの案内を切り詰めた");
}
