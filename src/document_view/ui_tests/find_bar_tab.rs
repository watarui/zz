//! 検索・置換バーの Tab / Shift-Tab: 置換の欄を出しているときは、どちらのキーでも 2 つの欄の間をめぐる
//! （本文へは出ない）。置換の欄がないときは移らず、欄にタブの文字も入れない。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{act, keys, open, press, text, without_vim};
use crate::actions::{OpenFind, ShowReplace};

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
    act(cx, ShowReplace);
    keys(cx, "two");
    press(cx, "tab");
    keys(cx, "2");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "two".into(), "2".into())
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

/// 置換の欄がなければ、Tab でも Shift-Tab でも検索の欄のまま（タブの文字も入れない）
#[gpui_kit::test]
fn tab_does_nothing_without_the_replace_field(cx: &mut TestAppContext) {
    for configure in [|_: &mut _| {}, without_vim as fn(&mut _)] {
        let (view, cx) = open(cx, "a.txt", "one two\n", configure);
        act(cx, OpenFind);
        keys(cx, "two");
        press(cx, "tab");
        press(cx, "shift-tab");
        assert_eq!(
            fields(&view, cx),
            (Some("pattern"), "two".into(), String::new())
        );
        assert_eq!(text(&view, cx), "one two\n");
    }
}
