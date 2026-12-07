//! ステータスバーのモード表示の色: 今のモード（表表示なら表のモード）の色で描き、Vim が OFF なら色を付けない。
//!
//! 色の決め方（設定 → テーマファイル → 組み込みの色、文字の色）は `crate::theme` と
//! `zz_core::config::mode_colors` のテストで確かめている。ここでは画面とのつなぎ込みを確かめる。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::mode_colors::Badge;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{TABLE, keys, mode, open, without_vim};

/// ステータスバーが描くモード表示の色
fn badge(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<Badge> {
    view.read_with(cx, DocumentView::mode_badge)
}

/// 今の配色で、そのモードに決まっている色
fn badge_of(wanted: ModeKind, cx: &mut VisualTestContext) -> Option<Badge> {
    cx.update(|_, cx| crate::theme::mode_badge(wanted, cx))
}

#[gpui_kit::test]
fn badge_takes_the_color_of_each_vim_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\nthree\n", |_| {});
    let mut seen = Vec::new();
    for (typed, expected) in [
        ("", ModeKind::Normal),
        ("i", ModeKind::Insert),
        ("<esc>R", ModeKind::Replace),
        ("<esc>v", ModeKind::Visual),
        ("<esc>V", ModeKind::VisualLine),
        ("<esc><c-v>", ModeKind::VisualBlock),
        ("<esc>:", ModeKind::CommandLine),
    ] {
        keys(cx, typed);
        assert_eq!(mode(&view, cx), expected);
        let shown = badge(&view, cx);
        assert!(shown.is_some(), "{expected}");
        assert_eq!(shown, badge_of(expected, cx), "{expected}");
        seen.push(shown);
    }
    // 既定のテーマ（zz）では、どのモードも違う色
    seen.sort_by_key(|badge| badge.map(|badge| badge.background.to_u32()));
    seen.dedup();
    assert_eq!(seen.len(), 7);
}

#[gpui_kit::test]
fn badge_in_a_table_follows_the_table_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, |config| config.csv.table = true);
    assert_eq!(badge(&view, cx), badge_of(ModeKind::Normal, cx));
    keys(cx, "v");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(badge(&view, cx), badge_of(ModeKind::Visual, cx));
    keys(cx, "<esc>:");
    assert_eq!(badge(&view, cx), badge_of(ModeKind::CommandLine, cx));
}

#[gpui_kit::test]
fn badge_has_no_color_when_vim_is_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\n", without_vim);
    assert!(badge_of(ModeKind::Normal, cx).is_some());
    assert_eq!(badge(&view, cx), None);
}

#[gpui_kit::test]
fn badge_has_no_color_when_mode_colors_are_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\n", |config| {
        config.vim.mode_colors = false;
    });
    assert_eq!(badge(&view, cx), None);
    keys(cx, "i");
    assert_eq!(badge(&view, cx), None);
}
