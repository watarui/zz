//! Markdown のリスト: 言語を変えたら、Enter が項目を続けるかを合わせる（本物のエディタコンポーネントで確かめる）。
//!
//! 行の置き換えの仕様は `zz_core::transform::lists`、Vim の経路（`.`・マクロ・回数）は Core のテスト、テキストの
//! タブでのキーからのつなぎは `text_tab` の `ui_tests::markdown_lists`。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{DocumentEvent, LanguageChoice};

use super::super::DocumentView;
use super::{open, text, without_vim};
use crate::test_support::{keys, summary};

/// 言語のメニューで `name` の言語にする
fn choose(view: &Entity<DocumentView>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current().by_name(name).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&language, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 言語が Markdown でなければ、Enter と Tab は今までどおり。言語のメニューで Markdown にすれば続ける
#[gpui_kit::test]
fn other_languages_keep_the_plain_keys_until_markdown_is_chosen(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "- cat\n", |_| {});
    keys(cx, "A<enter>dog<esc>");
    assert_eq!(text(&view, cx), "- cat\ndog\n", "{}", summary(&view, cx));
    choose(&view, cx, "Markdown");
    keys(cx, "A<enter>owl<esc>");
    assert_eq!(
        text(&view, cx),
        "- cat\ndog\nowl\n",
        "項目でない行は続けない"
    );
    keys(cx, "ggA<enter>owl<esc>");
    assert_eq!(
        text(&view, cx),
        "- cat\n- owl\ndog\nowl\n",
        "{}",
        summary(&view, cx)
    );
    // Markdown でない言語に戻せば、続けない
    choose(&view, cx, "Plain Text");
    keys(cx, "ggA<enter>emu<esc>");
    assert_eq!(text(&view, cx), "- cat\nemu\n- owl\ndog\nowl\n");
    // Vim を使わないときも同じ
    let (view, cx) = open(cx, "a.txt", "- cat\n", without_vim);
    keys(cx, "<end><enter>dog");
    assert_eq!(text(&view, cx), "- cat\ndog\n", "{}", summary(&view, cx));
}
