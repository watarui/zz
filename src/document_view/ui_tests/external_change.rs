//! 残す理由: 変換の途中に届いた読み直しを、変換を取り消したときに当てる仕組みが、テキストのタブにまだない。
//!
//! 日本語入力で変換している途中にほかのアプリが書き換えたファイルの読み直しを、変換を取り消したら当てる。
//! 外界は記憶だけの [`MemoryHost`]。タブに戻ったことは [`DocumentView::returned`] を呼んで確かめる。

use std::time::Duration;

use gpui_kit::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{message, open_with_host, text};
use crate::host::memory::MemoryHost;

/// 日本語入力で `marked` を変換中にする
fn mark(view: &Entity<DocumentView>, cx: &mut VisualTestContext, marked: &str) {
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, marked, None, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 戻ったときに読み直した知らせ
const RELOADED: &str = "Reloaded: the file was changed elsewhere";

/// タブ（ウインドウ）に戻った
fn return_to(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
}

/// 止めている `/w/a.txt` のレーンの先頭の仕事だけを実行して結果を渡す（レーンは止めたまま）
fn release_next(host: &MemoryHost, cx: &mut VisualTestContext) {
    assert!(host.release_next("/w/a.txt"));
    cx.run_until_parked();
}

/// 変換している途中か
fn composing(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, cx| view.editor.read(cx).is_composing())
}

/// 変換を取り消す（確定せずに変換中の文字を消す。日本語入力で Esc を押した）
fn cancel_composition(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    use gpui_kit::EntityInputHandler as _;
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "", None, window, cx);
            state.unmark_text(window, cx);
        });
    });
    cx.run_until_parked();
}

/// 変換が終わったかを見直すまで時計を進める
fn after_composition_poll(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
}

/// 変換している途中に戻ったときの読み直しは、変換を取り消したら（テキストは変えていない）当てる
#[gpui_kit::test]
fn returning_while_composing_reloads_once_the_composition_is_cancelled(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    super::keys(cx, "A");
    mark(&view, cx, "ね");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abcね\n");
    cancel_composition(&view, cx);
    after_composition_poll(cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
}

/// 読み直しを頼んだあと、読んだものが届く前に変換を始めても、置き換えない。取り消したら当てる（届いたものを
/// 捨てると、付帯情報の世代は変わらないので、その書き換えにはもう応じたことになり、次に戻っても読み直さない）
#[gpui_kit::test]
fn a_reload_that_arrives_while_composing_is_applied_once_the_composition_is_cancelled(
    cx: &mut TestAppContext,
) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.hold_lane("/w/a.txt");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    // 印が届き、読み直しを頼む（読んだものはまだ待たせている）
    release_next(&host, cx);
    super::keys(cx, "A");
    mark(&view, cx, "ね");
    release_next(&host, cx);
    assert_eq!(text(&view, cx), "abcね\n");
    assert!(composing(&view, cx));
    cancel_composition(&view, cx);
    after_composition_poll(cx);
    assert_eq!(text(&view, cx), "from vim\n");
}
