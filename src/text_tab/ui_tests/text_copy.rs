//! 全文の写し: 同じ世代なら何度借りても 1 回しか写さず、テキストが変わったら（編集・元に戻す）写し直す。保存も
//! 同じ写しを借りる

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::TextTab;
use super::super::testing::{summary, text_pane_config};
use super::{open_file, open_text};
use crate::test_support::keys;

/// 今の世代の全文を借りる
fn borrow(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Arc<str> {
    cx.update(|_, cx| tab.read(cx).whole_text())
}

/// これまでに写した回数
fn copies(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).text_copy.copies())
}

#[gpui_kit::test]
fn borrowing_twice_in_one_generation_copies_once(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    let before = copies(&tab, cx);
    let first = borrow(&tab, cx);
    let second = borrow(&tab, cx);
    assert_eq!(&*first, "abc");
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(copies(&tab, cx), before + 1);
}

#[gpui_kit::test]
fn an_edit_and_an_undo_copy_again(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    let before = copies(&tab, cx);
    borrow(&tab, cx);
    keys(cx, "x");
    assert_eq!(&*borrow(&tab, cx), "bc", "{}", summary(&tab, cx));
    keys(cx, "u");
    assert_eq!(&*borrow(&tab, cx), "abc", "{}", summary(&tab, cx));
    assert_eq!(copies(&tab, cx), before + 3);
}

#[gpui_kit::test]
fn writing_lends_the_copy_to_later_borrowers(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x:w<enter>");
    cx.run_until_parked();
    let written = copies(&tab, cx);
    assert!(written >= 1, "{}", summary(&tab, cx));
    assert_eq!(&*borrow(&tab, cx), "ne\n");
    assert_eq!(copies(&tab, cx), written, "{}", summary(&tab, cx));
}
