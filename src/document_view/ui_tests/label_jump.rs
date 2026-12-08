//! 2 文字で跳ぶ（`gs`）を、本物のエディタコンポーネントで: 札の数と位置が候補と合う・折り返した段の候補にも出る・
//! 跳んだあと・やめたあと・Insert モードで札が残らない・選択の動かないテキストの変更でやめる・表表示と Vim を
//! 使わない設定では出ない・設定で切れて、読み直しで効く。タブを替えて戻ったときは、ウインドウのテスト
//! （`workspace` の `tabs_tests`）が見る。
//!
//! 候補と札の決まり・跳ぶ途中のキーの受け方は `zz-core` のテスト（`vim/label_jump.rs` と `vim/tests/label_jump.rs`）が
//! 見る。ここでは画面とのつなぎ込み（見えている行を渡すこと・描く所・設定）を見る。

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::vim::{KEY_GUIDE_DELAY, ModeKind};

use super::super::DocumentView;
use super::{TABLE, keys, message, mode, open, table, text, text_cursor, without_vim};

const TEXT: &str = "foo bar\nbaz bar\n";

/// 描き直してから、描く札とその枠
fn places(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(char, Bounds<Pixels>)> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx).label_places(window, cx)
    })
}

/// 今の候補（頭のオフセットと札。札がなければ `-`）
fn targets(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(usize, char)> {
    view.read_with(cx, |view, _| {
        view.vim
            .machine
            .jump_targets()
            .iter()
            .map(|target| (target.range.start, target.label.unwrap_or('-')))
            .collect()
    })
}

/// 描き直したあとの、`offset` の文字の頭の位置（ウインドウの座標）
fn origin_of(
    view: &Entity<DocumentView>,
    offset: usize,
    cx: &mut VisualTestContext,
) -> gpui_kit::Point<Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .origin
    })
}

/// ステータスバーの、モード表示の右の文字（打ちかけのキー）
fn status(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::status)
}

/// `g` のあとのキーガイドに `s` が出るか（間を空けて出してから読む）
fn guide_lists_s(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    keys(cx, "g");
    cx.executor()
        .advance_clock(KEY_GUIDE_DELAY + Duration::from_millis(1));
    cx.run_until_parked();
    let listed = view.read_with(cx, |view, cx| {
        let hints = view.shown_key_guide(cx).expect("the key guide is shown");
        hints.entries.iter().any(|entry| entry.keys == "s")
    });
    keys(cx, "<esc>");
    listed
}

/// 札は候補ごとに 1 つ、一致のすぐ後ろの文字の上に出る。打った文字はステータスバーに出る。跳んだら札は消える
#[gpui_kit::test]
fn labels_sit_on_the_character_after_each_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsba");
    assert_eq!(status(&view, cx), "gsba");
    let found = targets(&view, cx);
    assert_eq!(found, [(4, 's'), (8, 'd'), (12, 'f')]);
    let shown = places(&view, cx);
    assert_eq!(shown.len(), found.len());
    for ((start, label), (shown_label, bounds)) in found.iter().zip(&shown) {
        assert_eq!(label, shown_label);
        // 「ba」の後ろの文字の頭
        assert_eq!(bounds.origin, origin_of(&view, start + 2, cx), "{label}");
    }
    keys(cx, "d");
    assert_eq!(text_cursor(&view, cx), 8);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
}

/// 候補がなくなる文字は受け取らず、見つからないとエラーの色で知らせる（跳ぶ途中のまま）
#[gpui_kit::test]
fn a_character_that_leaves_no_target_is_told(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsbx");
    assert_eq!(
        message(&view, cx),
        ("E486: Pattern not found: bx".to_string(), true)
    );
    assert_eq!(places(&view, cx).len(), 3);
}

/// 折り返した行は、続きの段の候補にも札が出て、そこへ跳べる
#[gpui_kit::test]
fn targets_on_wrapped_rows_get_labels(cx: &mut TestAppContext) {
    let content = format!("{}zq{}\nend\n", "x ".repeat(150), " x".repeat(50));
    let (view, cx) = open(cx, "a.txt", &content, |_| {});
    let at = content.find("zq").unwrap();
    // 続きの段にある（1 段目より下に描く）
    assert!(origin_of(&view, at, cx).y > origin_of(&view, 0, cx).y);
    keys(cx, "gszq");
    let found = targets(&view, cx);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, at);
    let shown = places(&view, cx);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].1.origin, origin_of(&view, at + 2, cx));
    keys(cx, &shown[0].0.to_string());
    assert_eq!(text_cursor(&view, cx), at);
    assert_eq!(places(&view, cx), []);
}

/// やめたあと・跳んだあと・Insert モードに入ったあとは、札が残らない
#[gpui_kit::test]
fn no_label_is_left_after_stopping_jumping_or_inserting(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    keys(cx, "<esc>");
    assert_eq!(places(&view, cx), []);
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "vgsbf");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(places(&view, cx), []);
    keys(cx, "<esc>gsb<esc>i");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(places(&view, cx), []);
    assert_eq!(text(&view, cx), TEXT);
}

/// 選択の動かないテキストの変更（カーソルより後ろだけが変わる。ここではウインドウからの書き換え）でも、跳ぶ途中を
/// やめる。古い候補の所（字の途中のことも）に札を残さない。次のキーはふつうのキー
#[gpui_kit::test]
fn a_text_change_that_keeps_the_selection_stops_the_jump(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.rewrite_text(|text| text.replace("baz", "q"), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "foo bar\nq bar\n");
    assert_eq!(text_cursor(&view, cx), 0);
    assert_eq!(targets(&view, cx), []);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
    keys(cx, "w");
    assert_eq!(text_cursor(&view, cx), 4);
}

/// 表表示（CSV）と Vim を使わない設定では効かない
#[gpui_kit::test]
fn not_in_the_table_or_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "gs");
    assert_eq!(targets(&view, cx), []);
    assert_eq!(places(&view, cx), []);
    assert_eq!(text(&view, cx), TABLE);

    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    keys(cx, "gsb");
    assert_eq!(places(&view, cx), []);
    assert_eq!(text(&view, cx), format!("gsb{TEXT}"));
}

/// 設定（`vim.label_jump`）で切ると、`gs` は打ちかけを捨てるだけで、`g` のあとのキーガイドにも出ない。
/// 設定ファイルを読み直したとき（`set_config`）に効く
#[gpui_kit::test]
fn the_setting_turns_it_off_and_on(cx: &mut TestAppContext) {
    let off = |config: &mut AppConfig| config.vim.label_jump = false;
    let (view, cx) = open(cx, "a.txt", TEXT, off);
    assert!(!guide_lists_s(&view, cx));
    keys(cx, "gsw");
    // `gs` を捨てたので、`w` は次の単語へ
    assert_eq!(targets(&view, cx), []);
    assert_eq!(text_cursor(&view, cx), 4);
    assert_eq!(status(&view, cx), "");

    let set = |view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext| {
        let mut config = AppConfig::default();
        config.vim.label_jump = on;
        cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
        cx.run_until_parked();
    };
    set(&view, true, cx);
    assert!(guide_lists_s(&view, cx));
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    // 跳ぶ途中に切ったら、跳ぶ途中もやめる
    set(&view, false, cx);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
    assert!(!guide_lists_s(&view, cx));
}
