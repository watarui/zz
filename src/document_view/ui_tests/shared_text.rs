//! 今の版の全文を貸す口（`DocumentView::text`）: 版が同じなら同じ写しを貸し、変わったら新しい中身を貸す

use std::sync::Arc;

use gpui_kit::TestAppContext;
use gpui_kit::base::input::Undo;

use super::{open_scratch, text};
use crate::actions::ShowFind;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, press};

use super::super::DocumentView;
use super::super::editor::TextChange;

fn lent(view: &gpui_kit::Entity<DocumentView>, cx: &mut gpui_kit::VisualTestContext) -> Arc<str> {
    view.read_with(cx, DocumentView::text)
}

/// カーソルを動かしただけでは写さない（同じ `Arc`）。打てば新しい版の写しを 1 つ作り、また共有する
#[gpui_kit::test]
fn moving_the_cursor_lends_the_same_copy(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "alpha\nbeta\n");
    let first = lent(&view, cx);
    keys(cx, "jll");
    press(cx, "right");
    assert!(
        Arc::ptr_eq(&first, &lent(&view, cx)),
        "カーソルだけで写した"
    );
    keys(cx, "iX");
    press(cx, "escape");
    let edited = lent(&view, cx);
    assert!(!Arc::ptr_eq(&first, &edited));
    assert_eq!(&*edited, "alpha\nbetXa\n");
    assert!(Arc::ptr_eq(&edited, &lent(&view, cx)));
}

/// 自分で置き換えた直後（変化の知らせが届いて版が上がる前）に借りても、古い写しを貸さない。
/// 元に戻す（エディタに送るアクション）も同じ
#[gpui_kit::test]
fn a_copy_lent_right_after_a_replacement_has_the_new_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "abc");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let before = view.text(cx);
            let replace = |range, text| TextChange::Replace { range, text };
            view.change_text(replace(1..2, "X"), window, cx);
            assert_eq!(&*view.text(cx), "aXc");
            // 長さの変わらない置き換えでも
            view.change_text(replace(0..1, "Y"), window, cx);
            assert_eq!(&*view.text(cx), "YXc");
            view.change_text(TextChange::Action(&Undo), window, cx);
            assert_ne!(&*view.text(cx), "YXc");
            assert!(!Arc::ptr_eq(&before, &view.text(cx)));
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), lent(&view, cx).as_ref());
}

/// 変わったテキストは、検索バーにも保存にも新しい版で届く（写しを共有しても古い中身で探さない・書かない）
#[gpui_kit::test]
fn the_find_bar_and_saving_see_the_latest_version(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one two\n"));
    let (view, cx) = super::open_in(cx, &host, "/w/a.txt", super::without_vim);
    act(cx, ShowFind);
    keys(cx, "two");
    let matches = |view: &gpui_kit::Entity<DocumentView>, cx: &mut gpui_kit::VisualTestContext| {
        view.read_with(cx, |view, _| view.find.machine().matches().len())
    };
    assert_eq!(matches(&view, cx), 1);
    let lent_before = lent(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let change = TextChange::Replace {
                range: 0..0,
                text: "two ",
            };
            view.change_text(change, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(matches(&view, cx), 2, "{}", super::summary(&view, cx));
    assert!(!Arc::ptr_eq(&lent_before, &lent(&view, cx)));
    super::save(&view, cx);
    assert_eq!(
        host.bytes("/w/a.txt").as_deref(),
        Some(&b"two one two\n"[..])
    );
}
