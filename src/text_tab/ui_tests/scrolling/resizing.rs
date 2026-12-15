//! 本文の画面の大きさが変わったとき（ウインドウの大きさを変えた・検索バーを開け閉めした）も、見えていたカーソルの
//! 上下に [`SCROLL_MARGIN`] 段を空けて見せ続ける。検索バーを閉じて本文が高くなったら、最後の行の下の空きのうち、
//! カーソルの下の 3 段より余分な所を詰める（カーソルが動かなくても）。幅を変えても、いちばん上の行は保つ（広げて
//! 折り返しが減っても、カーソルは上の端の外へ出ない）。
//!
//! 見せ直すかと、どれだけ動かすかは Core の `layout::scroll` のテストにある。ここでは、本文の画面が大きさの変化に
//! 気づいて見せ直すことと、検索バーの開け閉めのあとに詰めることを確かめる。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::app::screen::SCROLL_MARGIN;
use zz_core::layout::scroll::LineRow;

use super::super::super::TextTab;
use super::super::super::testing::summary;
use super::{Side, assert_revealed, numbered, open, room, top_line, wheel, with_marks};
use crate::actions::OpenFind;
use crate::test_support::{act, keys, render};

// MARK: 検索バー

fn bar_state(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> BarState {
    tab.read_with(cx, |tab, _| tab.find().machine().state())
}

/// いちばん上に見えている画面の行（行と、その行の中の画面の行）
fn top(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> LineRow {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).top())
}

/// 描き直してから、`line` 行目（0 始まり）を描いた画面の行の数（描いていなければ 0）
fn rows_of(tab: &Entity<TextTab>, cx: &mut VisualTestContext, line: usize) -> usize {
    render(cx);
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .shown_rows()
            .iter()
            .filter(|row| row.line == line)
            .count()
    })
}

/// 検索バーを開いて、最後の一致へ動く（検索欄で Shift-Enter。打って探した先頭の一致から戻って最後へ）
fn bar_at_the_last_match(cx: &mut VisualTestContext) {
    act(cx, OpenFind);
    keys(cx, "mark");
    keys(cx, "<s-enter>");
}

/// 画面に収まる短いファイルで、検索バーを開いたまま最後の一致へ動くと、バーの分だけ低い本文で最後の行の下に
/// 3 段を空けるためスクロールする。カーソルを動かさずにバーを閉じると、本文が高くなって最後の行より下に余分な
/// 空きができるので、詰めてファイルの頭から見せる（カーソルの下の 3 段は残す。頭が見えるので上には余白を空けない）
#[gpui_kit::test]
fn closing_the_bar_in_a_short_file_shows_the_head_again(cx: &mut TestAppContext) {
    // 最後の行の下に 3 段を空けると、バーを閉じた本文にちょうど収まる長さ（バーを開いた本文には収まらない）にする。
    // 長さは同じウインドウで測り、余る行を消す（テストのためにウインドウを 2 つ開くと、アプリのキーの割り当てが
    // 重なり、検索欄の Enter が 2 度届く）
    let marks: Vec<usize> = (0..200).collect();
    let (tab, cx) = open(cx, &with_marks(200, &marks), |_| {});
    let lines = room(&tab, cx).below + 1 - SCROLL_MARGIN;
    keys(cx, &format!("{}GdGgg", lines + 1));
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.text()),
        "mark\n".repeat(lines)
    );
    bar_at_the_last_match(cx);
    let opened = room(&tab, cx);
    // バーの分だけ低い本文では、最後の一致の下に 3 段を空けるとファイルの頭が隠れる（この確かめの前提）
    assert!(
        opened.line == lines - 1 && opened.top > 0,
        "バーを開いたまま: {opened:?}\n{}",
        summary(&tab, cx)
    );
    keys(cx, "<esc>");
    assert_eq!(bar_state(&tab, cx), BarState::Hidden);
    let closed = room(&tab, cx);
    assert_eq!(
        (closed.line, top(&tab, cx)),
        (lines - 1, LineRow::default()),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&tab, cx)
    );
    assert!(closed.below >= SCROLL_MARGIN, "{closed:?}");
}

/// 長いファイルの終わりで同じことをすると、カーソルの下にちょうど 3 段を残すところまで詰める
/// （閉じて本文が高くなっても、最後の行の下の空きが広がらない）
#[gpui_kit::test]
fn closing_the_bar_at_the_end_of_a_long_file_keeps_just_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &with_marks(200, &[10, 199]), |_| {});
    bar_at_the_last_match(cx);
    assert_revealed(&tab, cx, "バーを開いて最後の一致へ", 199, Side::Below);
    keys(cx, "<esc>");
    assert_revealed(&tab, cx, "バーを閉じる", 199, Side::Below);
}

/// 最後の行より下の空きへホイールで自分でスクロールしてから（スクロールの位置だけを動かす）バーを閉じると、
/// 詰めるのは閉じて本文が高くなった分だけ。自分で空けた分は残す（閉じただけで引き戻さない）
#[gpui_kit::test]
fn closing_the_bar_keeps_the_space_scrolled_to_by_hand(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &with_marks(200, &[10, 199]), |_| {});
    bar_at_the_last_match(cx);
    assert_revealed(&tab, cx, "バーを開いて最後の一致へ", 199, Side::Below);
    let by_hand: u8 = 5;
    wheel(&tab, cx, -f32::from(by_hand));
    let scrolled = room(&tab, cx);
    assert_eq!(
        scrolled.below,
        SCROLL_MARGIN + usize::from(by_hand),
        "{scrolled:?}"
    );
    keys(cx, "<esc>");
    let closed = room(&tab, cx);
    assert_eq!(
        (closed.line, closed.below),
        (scrolled.line, scrolled.below),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&tab, cx)
    );
}

/// 本文の途中でバーを閉じても、最後の行より下に空きはできないので動かさない
#[gpui_kit::test]
fn closing_the_bar_in_the_middle_of_a_long_file_does_not_scroll(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &with_marks(200, &[100]), |_| {});
    act(cx, OpenFind);
    keys(cx, "mark");
    let found = room(&tab, cx);
    assert_eq!(found.line, 100, "{found:?}");
    keys(cx, "<esc>");
    let closed = room(&tab, cx);
    assert_eq!(
        (closed.line, closed.top),
        (found.line, found.top),
        "バーを閉じたあと: {closed:?}"
    );
}

/// 折り返した長い行のある文書の終わりで同じことをしても、画面の行で数えて、カーソルの下にちょうど 3 段を残す
/// ところまで詰める（最後の行も折り返していて、カーソルはその頭の画面の行にある）
#[gpui_kit::test]
fn closing_the_bar_at_the_end_of_wrapped_lines_keeps_just_the_margin(cx: &mut TestAppContext) {
    let lines: Vec<String> = (1..=120)
        .map(|line| format!("l{line} {}", "wrapping words ".repeat(20)))
        .collect();
    let content = lines.join("\n") + "\n";
    let (tab, cx) = open(cx, &content, |_| {});
    act(cx, OpenFind);
    keys(cx, "l120 ");
    let opened = room(&tab, cx);
    // カーソルは最後の行の頭の画面の行で、その下に最後の行の続きの画面の行がある（この確かめの前提）
    assert!(
        opened.line == 119 && rows_of(&tab, cx, 119) > 1 && opened.below == SCROLL_MARGIN,
        "バーを開いたまま: {opened:?}\n{}",
        summary(&tab, cx)
    );
    keys(cx, "<esc>");
    let closed = room(&tab, cx);
    assert_eq!(
        (closed.line, closed.below),
        (opened.line, SCROLL_MARGIN),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&tab, cx)
    );
}

/// 画面に収まる、折り返した長い行のある短いファイルで、バーを開いたまま最後の一致へ動いてから閉じると、画面の行で
/// 数えて詰め、ファイルの頭から見せる（[`closing_the_bar_in_a_short_file_shows_the_head_again`] の、頭に折り返した
/// 行があるもの）
#[gpui_kit::test]
fn closing_the_bar_in_a_short_file_with_wrapped_lines_shows_the_head_again(
    cx: &mut TestAppContext,
) {
    let head = format!("head {}\n", "wrapping words ".repeat(20));
    let marks: Vec<usize> = (0..200).collect();
    let (tab, cx) = open(cx, &(head.clone() + &with_marks(200, &marks)), |_| {});
    // バーを閉じた本文の画面の行の数と、頭の折り返した行の画面の行の数を測る
    let rows = room(&tab, cx).below + 1;
    let head_rows = rows_of(&tab, cx, 0);
    assert!(head_rows > 1, "頭の行が折り返していない");
    // 最後の行の下に 3 段を空けると、バーを閉じた本文にちょうど収まる画面の行の数にする（余る行を消す）
    let short = rows - SCROLL_MARGIN - head_rows;
    keys(cx, &format!("{}GdGgg", short + 2));
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.text()),
        head + &"mark\n".repeat(short)
    );
    bar_at_the_last_match(cx);
    let opened = room(&tab, cx);
    assert!(
        opened.line == short && top(&tab, cx) > LineRow::default(),
        "バーを開いたまま: {opened:?}\n{}",
        summary(&tab, cx)
    );
    keys(cx, "<esc>");
    let closed = room(&tab, cx);
    assert_eq!(
        (closed.line, top(&tab, cx)),
        (short, LineRow::default()),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&tab, cx)
    );
    assert!(closed.below >= SCROLL_MARGIN, "{closed:?}");
}

/// 検索バーを開いて本文が低くなったときも、画面の下のほうのカーソルは下に 3 段を空けて見えたまま
#[gpui_kit::test]
fn opening_the_find_bar_keeps_the_cursor_in_view(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "120G");
    let before = room(&tab, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    act(cx, OpenFind);
    let after = room(&tab, cx);
    assert_eq!(after.line, before.line, "{after:?}");
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
}

// MARK: ウインドウの大きさ

/// 今のウインドウの高さを `ratio` 倍にする（幅はそのまま）
fn lower_window(cx: &mut VisualTestContext, ratio: f32) {
    resize_window(cx, 1.0, ratio);
}

/// 今のウインドウの幅を `width` 倍、高さを `height` 倍にする（1 度に変える）
fn resize_window(cx: &mut VisualTestContext, width: f32, height: f32) {
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(gpui_kit::size(
        viewport.width * width,
        viewport.height * height,
    ));
}

/// `l1`〜`l{count}` に、折り返す長さの語を続けた行（最後に改行）
fn long_lines(count: usize) -> String {
    let lines: Vec<String> = (1..=count)
        .map(|line| format!("l{line} {}", "wrapping words ".repeat(8)))
        .collect();
    lines.join("\n") + "\n"
}

/// 描き直してから、カーソルの画面の行が全部見えているか
fn cursor_in_view(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        let pane = tab.pane().read(cx);
        let Some(screen) = pane.drawn_screen() else {
            return false;
        };
        pane.cursor_rect(tab.text_cursor()).is_some_and(|rect| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "画面の中の行の番号は小さい正の数"
            )]
            let index = (rect.y / screen.line_height).round() as usize;
            index < screen.rows()
        })
    })
}

/// ウインドウを低くしても、見えていたカーソルは上下に 3 段を空けて見えたまま（Vim は画面の大きさが変わっても
/// カーソルを見せる）
#[gpui_kit::test]
fn lowering_the_window_keeps_the_cursor_in_view(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "120G");
    let before = room(&tab, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    lower_window(cx, 0.6);
    let after = room(&tab, cx);
    assert_eq!(after.line, before.line, "{after:?}");
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
}

/// ホイールでカーソルを画面の外へ出していたときは、ウインドウを低くしてもカーソルへ戻らない
#[gpui_kit::test]
fn lowering_the_window_leaves_a_cursor_scrolled_away(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "G");
    wheel(&tab, cx, 300.);
    assert_eq!(top_line(&tab, cx), 0, "いちばん上まで戻っていない");
    lower_window(cx, 0.6);
    render(cx);
    assert_eq!(top(&tab, cx), LineRow::default(), "カーソルへ戻った");
}

/// 低くなって隠れるのは下の端だけなので、カーソルの下の余白が残っていれば、上の余白のために動かさない
/// （ホイールでカーソルを一番上の画面の行に置いたあと、ウインドウを少し低くしても上へスクロールしない）
#[gpui_kit::test]
fn lowering_the_window_does_not_scroll_for_the_margin_above(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "100G");
    // カーソルの行（99）を一番上に置く（ホイールで動かしたときは、余白を空けない）
    let shown = room(&tab, cx);
    wheel(&tab, cx, -f32::from(u16::try_from(shown.above).unwrap()));
    let before = room(&tab, cx);
    assert_eq!((before.line, before.above), (99, 0), "{before:?}");
    lower_window(cx, 0.9);
    let after = room(&tab, cx);
    assert_eq!((after.top, after.above), (before.top, 0), "{after:?}");
}

/// 幅と高さを 1 度に変えて折り返しが増え、カーソルが下へ動いても、見えていたカーソルは下に 3 段を空けて
/// 見えたまま。前に見えていたかは、前の描画で覚えたもので決める
#[gpui_kit::test]
fn narrowing_and_lowering_the_window_keeps_a_wrapped_cursor_in_view(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &long_lines(200), |_| {});
    keys(cx, "60G");
    let before = room(&tab, cx);
    let wrapped = rows_of(&tab, cx, 59);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    resize_window(cx, 0.3, 0.9);
    let after = room(&tab, cx);
    assert!(
        rows_of(&tab, cx, 59) > wrapped,
        "折り返しで画面の行が増えていない: {after:?}"
    );
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
}

/// 幅と高さを 1 度に変えて折り返しが減り、画面の外へ出していたカーソルが画面の内に入っても、前の描画で
/// 見えていなかったのでカーソルへ戻らない
#[gpui_kit::test]
fn widening_and_lowering_the_window_leaves_a_wrapped_cursor_scrolled_away(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &long_lines(200), |_| {});
    resize_window(cx, 0.3, 1.0);
    let rows = room(&tab, cx);
    let rows = rows.below + rows.above + 1;
    // 広げると（1 行 1 画面の行）カーソルが、少し低くした画面の下の余白にかかる行。狭い今は 2 画面の行以上に折り返す
    let line = rows - 2;
    keys(cx, &format!("{line}G"));
    wheel(&tab, cx, 300.);
    assert!(
        !cursor_in_view(&tab, cx),
        "カーソルが画面の内にある（前提）"
    );
    resize_window(cx, 1.0 / 0.3, 0.95);
    assert_eq!(
        rows_of(&tab, cx, line - 1),
        1,
        "1 行 1 画面の行に戻っていない（前提）"
    );
    assert_eq!(top(&tab, cx), LineRow::default(), "カーソルへ戻った");
}

/// 高さを変えずに幅だけ狭めて折り返しが増え、カーソルが下へ動いても、見えていたカーソルは下に 3 段を空けて
/// 見えたまま
#[gpui_kit::test]
fn narrowing_the_window_keeps_a_wrapped_cursor_in_view(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &long_lines(200), |_| {});
    keys(cx, "60G");
    let before = room(&tab, cx);
    let wrapped = rows_of(&tab, cx, 59);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    resize_window(cx, 0.3, 1.0);
    let after = room(&tab, cx);
    assert!(
        rows_of(&tab, cx, 59) > wrapped,
        "折り返しで画面の行が増えていない: {after:?}"
    );
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
}

/// 幅だけ広げて折り返しが減り、画面の外へ出していたカーソルが画面の下の余白に入っても、前の描画で見えて
/// いなかったのでカーソルへ戻らない
#[gpui_kit::test]
fn widening_the_window_leaves_a_wrapped_cursor_scrolled_away(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &long_lines(200), |_| {});
    resize_window(cx, 0.3, 1.0);
    let rows = room(&tab, cx);
    let rows = rows.below + rows.above + 1;
    // 広げると（1 行 1 画面の行）カーソルが、下から 2 番目の画面の行（下の余白の中）に来る行。狭い今は 2 画面の行
    // 以上に折り返す
    let line = rows - 1;
    keys(cx, &format!("{line}G"));
    wheel(&tab, cx, 300.);
    assert!(
        !cursor_in_view(&tab, cx),
        "カーソルが画面の内にある（前提）"
    );
    resize_window(cx, 1.0 / 0.3, 1.0);
    assert_eq!(
        rows_of(&tab, cx, line - 1),
        1,
        "1 行 1 画面の行に戻っていない（前提）"
    );
    assert_eq!(top(&tab, cx), LineRow::default(), "カーソルへ戻った");
}

/// 折り返さないタブでは、幅を変えても画面の行は動かないので、縦にスクロールしない（ホイールでカーソルを一番上の
/// 画面の行に置いていても、上の余白のために動かさない）
#[gpui_kit::test]
fn narrowing_the_window_does_not_scroll_an_unwrapped_tab(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &long_lines(200), |config| {
        config.editor.soft_wrap = false;
    });
    keys(cx, "100G");
    // カーソルの行（99）を一番上に置く（ホイールで動かしたときは、余白を空けない）
    let shown = room(&tab, cx);
    wheel(&tab, cx, -f32::from(u16::try_from(shown.above).unwrap()));
    let before = room(&tab, cx);
    assert_eq!((before.line, before.above), (99, 0), "{before:?}");
    resize_window(cx, 0.3, 1.0);
    let after = room(&tab, cx);
    assert_eq!(
        (after.line, after.top, after.above),
        (99, 99, 0),
        "{after:?}"
    );
}
