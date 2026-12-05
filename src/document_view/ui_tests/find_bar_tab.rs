//! 検索・置換バーの Tab / Shift-Tab: 置換の欄を出しているときは、検索の欄の Tab で置換の欄へ、置換の欄の
//! Shift-Tab で検索の欄へ移る。置換の欄がないとき・端から先へは移らず、欄にタブの文字も入れない。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::{DocumentView, ShowFind, ShowReplace};
use super::{act, keys, open, press, text, without_vim};

/// フォーカスのある欄と、2 つの欄の中身（検索語・置換文字列）
fn fields(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> (Option<&'static str>, String, String) {
    cx.update(|window, cx| view.read(cx).find.fields(window, cx))
}

#[gpui_kit::test]
fn tab_moves_between_the_find_and_replace_fields(cx: &mut TestAppContext) {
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
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "two".into(), "2".into()),
        "置換の欄の Tab では移らない"
    );
    press(cx, "shift-tab");
    keys(cx, "!");
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "two!".into(), "2".into())
    );
    press(cx, "shift-tab");
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "two!".into(), "2".into()),
        "検索の欄の Shift-Tab では移らない"
    );
    assert_eq!(text(&view, cx), "one two\n");
}

/// 置換の欄がなければ、Tab でも Shift-Tab でも検索の欄のまま（タブの文字も入れない）
#[gpui_kit::test]
fn tab_does_nothing_without_the_replace_field(cx: &mut TestAppContext) {
    for configure in [|_: &mut _| {}, without_vim as fn(&mut _)] {
        let (view, cx) = open(cx, "a.txt", "one two\n", configure);
        act(cx, ShowFind);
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
