//! 検索・置換バーの Tab / Shift-Tab: 開いていれば（検索で開いても置換で開いても）、どちらのキーでも 2 つの欄の
//! 間をめぐる（本文へは出ない。欄にタブの文字も入れない）。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{act, keys, open, press, text, without_vim};
use crate::actions::{OpenFind, OpenReplace};

/// フォーカスのある欄と、2 つの欄の中身（検索語・置換文字列）
fn fields(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> (Option<&'static str>, String, String) {
    cx.update(|window, cx| view.read(cx).find.fields(window, cx))
}

#[gpui_kit::test]
fn tab_cycles_through_the_find_and_replace_fields(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    act(cx, OpenFind);
    keys(cx, "two");
    press(cx, "tab");
    keys(cx, "2");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "two".into(), "2".into()),
        "検索で開いても、Tab で置換の欄へ移る"
    );
    press(cx, "tab");
    keys(cx, "!");
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "two!".into(), "2".into()),
        "置換の欄の Tab で検索の欄へめぐる"
    );
    press(cx, "shift-tab");
    keys(cx, "3");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "two!".into(), "23".into()),
        "検索の欄の Shift-Tab で置換の欄へめぐる"
    );
    press(cx, "shift-tab");
    keys(cx, "?");
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "two!?".into(), "23".into())
    );
    assert_eq!(text(&view, cx), "one two\n", "本文へは出ない");
}

/// 置換で開くと置換の欄から始まり、Tab でも Shift-Tab でも検索の欄へ移る（Vim を使うときも使わないときも。
/// タブの文字は入れない）
#[gpui_kit::test]
fn tab_moves_out_of_the_replace_field_when_opened_for_replace(cx: &mut TestAppContext) {
    for configure in [|_: &mut _| {}, without_vim as fn(&mut _)] {
        let (view, cx) = open(cx, "a.txt", "one two\n", configure);
        act(cx, OpenReplace);
        keys(cx, "2");
        press(cx, "tab");
        keys(cx, "two");
        assert_eq!(
            fields(&view, cx),
            (Some("pattern"), "two".into(), "2".into())
        );
        press(cx, "shift-tab");
        assert_eq!(
            fields(&view, cx),
            (Some("replacement"), "two".into(), "2".into())
        );
        assert_eq!(text(&view, cx), "one two\n");
    }
}
