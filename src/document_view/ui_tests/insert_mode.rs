//! Insert モードを本物のエディタコンポーネントで動かす: `jk` で抜ける・手を付けていない自動の字下げを消す・
//! Tab と Backspace の字下げの幅。

use std::time::Duration;

use gpui_kit::TestAppContext;
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::{mode, open, open_restored, selected, text};
use crate::test_support::keys;

/// `jk` で Insert モードを抜けると、打った `j` を消し、Esc と同じくカーソルを 1 文字左（打った最後の文字）に置く
#[gpui_kit::test]
fn leaving_insert_mode_with_jk_erases_the_j(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "lixyjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "axybc\n");
    assert_eq!(selected(&view, cx), 2..2);
}

/// `jk` の待ち時間（既定 200 ms）は GPUI の時計で測る。テストの機械が遅くて `j` と `k` の間に本物の時間が過ぎても
/// 抜け、テストの時計を進めたときだけ抜けずに 2 文字とも打つ
#[gpui_kit::test]
fn the_jk_wait_is_measured_with_the_gpui_clock(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ij");
    std::thread::sleep(Duration::from_millis(300));
    keys(cx, "k");
    assert_eq!(
        mode(&view, cx),
        ModeKind::Normal,
        "本物の時間では待ち切らない"
    );
    assert_eq!(text(&view, cx), "abc\n");
    keys(cx, "ij");
    cx.executor().advance_clock(Duration::from_millis(300));
    keys(cx, "k");
    assert_eq!(
        mode(&view, cx),
        ModeKind::Insert,
        "テストの時計を進めると待ち切る"
    );
    assert_eq!(text(&view, cx), "jkabc\n");
}

/// `o` で入れた字下げに何も打たずに `jk` で抜けると、`j` と字下げを消し、カーソルは空の行の頭
#[gpui_kit::test]
fn leaving_an_untouched_auto_indent_with_jk_removes_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\nd\n", |_| {});
    keys(cx, "ojk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "    abc\n\nd\n");
    assert_eq!(selected(&view, cx), 8..8);
}

/// Insert モードの Enter でエディタが入れた字下げも、何も打たずに抜けたら消す
#[gpui_kit::test]
fn leaving_right_after_enter_removes_the_new_line_indent(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "A<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n");
    keys(cx, "A<enter><esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n\n");
}

/// 自動で入れた字下げに何も打たずに Enter を押すと、その行の字下げを消す（字下げは新しい行へ移り、
/// 空の行に空白を残さない。Vim と同じ）
#[gpui_kit::test]
fn breaking_an_untouched_auto_indent_leaves_no_blanks_on_the_empty_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "o<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n\n    x\n");
    // エディタが Enter で入れた字下げも同じ
    keys(cx, "A<enter><enter>y<esc>");
    assert_eq!(text(&view, cx), "    abc\n\n    x\n\n    y\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 矩形選択の `I` を `jk` で抜けても、ほかの行に同じ文字列が入り、`j` はどの行にも残らない
#[gpui_kit::test]
fn leaving_a_block_insert_with_jk_replicates_without_the_j(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\n", |_| {});
    keys(cx, "l<c-v>jjI-jk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "a-b\nc-d\ne-f\n");
    assert_eq!(selected(&view, cx), 1..1);
}

/// `:set ts` で決めたタブの幅は付帯情報に残り、戻したタブでも Insert モードの Tab と `>>` に効く
#[gpui_kit::test]
fn restores_the_tab_width_set_for_the_tab(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::config::TabWidth;

    let mut document = Document::untitled();
    let two = TabWidth::new(2).unwrap();
    document.handle(DocumentEvent::SetTabWidth(two), &AppConfig::default());
    let (view, cx) = open_restored(cx, document.snapshot(), "a\nb\n", 0);
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n  b\n");
}

/// Insert モードの Tab は次の字下げの幅の倍数の列まで空白を入れる（Neovim の既定の `smarttab`）
#[gpui_kit::test]
fn insert_mode_tab_fills_up_to_the_next_tab_stop(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n", |_| {});
    keys(cx, "A<tab>x<tab>y<esc>");
    assert_eq!(text(&view, cx), "ab  x   y\n");
}

/// 字下げの中の Backspace は、1 つ前の字下げの幅の倍数の列まで消す。字下げの外では 1 文字
#[gpui_kit::test]
fn insert_mode_backspace_removes_one_indent_level(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "      ab\n", |_| {});
    keys(cx, "I<bs><esc>");
    assert_eq!(text(&view, cx), "    ab\n");
    keys(cx, "I<bs><bs>x<esc>");
    assert_eq!(text(&view, cx), "xab\n");
    keys(cx, "A<bs><esc>");
    assert_eq!(text(&view, cx), "xa\n");
}

/// Insert モードの下の矢印は、改行で終わるテキストの最後の行から、その後ろの空の行へ動かない（Neovim と同じ）。
/// エディタコンポーネントに渡さない
#[gpui_kit::test]
fn down_on_the_last_line_stays_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jA");
    crate::test_support::press(cx, "down");
    keys(cx, "Z");
    crate::test_support::press(cx, "escape");
    assert_eq!(text(&view, cx), "abc\ndefZ\n");
}

/// Insert モードの Delete は Vim が消すので、`.` で繰り返せる（Neovim と同じ）。選択があればエディタが選んだところを消す
#[gpui_kit::test]
fn delete_in_insert_mode_is_repeated_by_dot(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcdef\n", |_| {});
    keys(cx, "ix");
    crate::test_support::press(cx, "delete");
    keys(cx, "y");
    crate::test_support::press(cx, "escape");
    keys(cx, "l.");
    assert_eq!(text(&view, cx), "xyxycdef\n");
}

/// Insert モードのまま行へ跳ぶ（差分の一覧の行・次の変更）と、矢印やマウスで動いたときと同じく入力を区切る。
/// `.` は跳んだあとに打った分だけを繰り返し、元に戻すも跳んだあとに打った分から戻す
#[gpui_kit::test]
fn going_to_a_row_in_insert_mode_starts_a_new_input(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\ngh\n", |_| {});
    keys(cx, "iX");
    cx.update(|window, cx| view.update(cx, |view, cx| view.go_to_row(2, window, cx)));
    cx.run_until_parked();
    keys(cx, "Y<esc>");
    assert_eq!(text(&view, cx), "Xab\ncd\nYef\ngh\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, "j.");
    assert_eq!(text(&view, cx), "Xab\ncd\nYef\nYgh\n");
    keys(cx, "uu");
    assert_eq!(text(&view, cx), "Xab\ncd\nef\ngh\n");
}
