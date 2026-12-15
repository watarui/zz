//! `:norm` と `:g/…/norm`: キーは Core の画面のないエディタが押し、テキストのタブは結果を受ける

use gpui_kit::{TestAppContext, VisualTestContext};
use zz_core::vim::ModeKind;

use super::super::super::testing::summary;
use super::super::{mode, text};
use super::{BLOCKED, ReadOnlyEntry, check_read_only, error, notice, open};
use crate::actions::ToggleReadOnly;
use crate::test_support::{act, clipboard, keys, set_clipboard};

/// `:norm` は Core が行ごとにキーを押し、テキストのタブはその結果を 1 回で受ける（付帯情報に渡す版も 1 回）
#[gpui_kit::test]
fn norm_tells_the_text_change_once(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "a\nb\nc\n");
    let generation =
        |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).document.generation());
    let before = generation(cx);
    keys(cx, ":%norm Ax<enter>");
    assert_eq!(text(&tab, cx), "ax\nbx\ncx\n");
    assert_eq!(generation(cx), before + 1);
    assert_eq!(notice(&tab, cx), None, "{}", summary(&tab, cx));
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "a\nb\nc\n");
    assert_eq!(generation(cx), before + 2);
}

#[gpui_kit::test]
fn read_only_blocks_the_norm_command(cx: &mut TestAppContext) {
    check_read_only(
        cx,
        &ReadOnlyEntry {
            before: |_, _| {},
            after: |_, cx| keys(cx, ":%norm Ax<enter>"),
        },
    );
}

/// 読み取り専用で `:normal` の編集を止めたら、その行の残りのキーは打たない（`A` を止めたあとの `ye` で、
/// レジスタと OS のクリップボードを書き換えない）
#[gpui_kit::test]
fn read_only_stops_the_rest_of_a_normal_command(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc def\n");
    act(cx, ToggleReadOnly);
    set_clipboard(cx, "keep");
    keys(cx, ":norm Ayes<enter>");
    assert_eq!(text(&tab, cx), "abc def\n");
    assert_eq!(clipboard(cx).as_deref(), Some("keep"));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(notice(&tab, cx), Some(error(BLOCKED)));
}
