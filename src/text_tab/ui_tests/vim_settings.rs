//! 付帯情報から決まる Vim の設定を、付帯情報が変わったら当て直す: 言語を替えたら、リストの項目を続けるか・`gc` の
//! 注釈の記号。名前を付けて保存したら `"%` のファイルの名前。セッションから戻したタブの `:set ts` の幅

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, DocumentEvent, LanguageChoice};
use zz_core::app::status_notice::Severity;
use zz_core::config::{AppConfig, KeyStyle, TabWidth};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_file, text, untitled_session};
use crate::host::memory::MemoryHost;
use crate::test_support::keys;

/// 言語のメニューで `name` の言語にする
fn choose(tab: &Entity<TextTab>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current().by_name(name).unwrap();
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            let choice = LanguageChoice::of(&language, false);
            tab.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 言語が Markdown でなければ、Enter は項目を続けない。言語のメニューで Markdown にすれば続け、Markdown でない
/// 言語に戻せば続けない
#[gpui_kit::test]
fn choosing_markdown_continues_list_items(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "- cat\n", text_pane_config());
    keys(cx, "A<enter>dog<esc>");
    assert_eq!(text(&tab, cx), "- cat\ndog\n", "{}", summary(&tab, cx));
    choose(&tab, cx, "Markdown");
    keys(cx, "A<enter>owl<esc>");
    assert_eq!(
        text(&tab, cx),
        "- cat\ndog\nowl\n",
        "項目でない行は続けない"
    );
    keys(cx, "ggA<enter>owl<esc>");
    assert_eq!(
        text(&tab, cx),
        "- cat\n- owl\ndog\nowl\n",
        "{}",
        summary(&tab, cx)
    );
    choose(&tab, cx, "Plain Text");
    keys(cx, "ggA<enter>emu<esc>");
    assert_eq!(text(&tab, cx), "- cat\nemu\n- owl\ndog\nowl\n");
}

/// Vim を切っているときも、言語のメニューで Markdown にすれば項目を続ける
#[gpui_kit::test]
fn choosing_markdown_continues_list_items_without_vim(cx: &mut TestAppContext) {
    let config = AppConfig {
        keymap: KeyStyle::Plain,
        ..text_pane_config()
    };
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "- cat\n", config);
    keys(cx, "<end><enter>dog");
    assert_eq!(text(&tab, cx), "- cat\ndog\n", "{}", summary(&tab, cx));
    choose(&tab, cx, "Markdown");
    keys(cx, "<up><end><enter>owl");
    assert_eq!(
        text(&tab, cx),
        "- cat\n- owl\ndog\n",
        "{}",
        summary(&tab, cx)
    );
}

/// Vim の `gc` は言語の行のコメントの記号で付け外しする。記号のない言語（Markdown）では知らせて何もしない（誤りの
/// 色にしない）。言語を切り替えたら合わせる
#[gpui_kit::test]
fn gc_uses_the_line_comment_mark_of_the_language(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.py", "x = 1\n", text_pane_config());
    keys(cx, "gcc");
    assert_eq!(text(&tab, cx), "# x = 1\n", "{}", summary(&tab, cx));
    let (_, _, tab, cx) = open_file(cx, "/w/a.md", "# T\n", text_pane_config());
    keys(cx, "gcc");
    assert_eq!(text(&tab, cx), "# T\n");
    let notice = cx.update(|_, cx| tab.read(cx).message_text());
    let expected = "This language has no line comment, so gc does nothing".to_string();
    assert_eq!(notice, Some((expected, Severity::Info)));
    choose(&tab, cx, "Rust");
    keys(cx, "gcc");
    assert_eq!(text(&tab, cx), "// # T\n", "{}", summary(&tab, cx));
}

/// `"%` はファイルの名前（絶対パス）。名前を付けて保存したら新しい名前になる
#[gpui_kit::test]
fn percent_register_follows_the_file_name(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "x\n", text_pane_config());
    keys(cx, "\"%p");
    assert_eq!(text(&tab, cx), "x/w/a.txt\n", "{}", summary(&tab, cx));
    keys(cx, ":sav b.txt<enter>");
    cx.run_until_parked();
    keys(cx, "0\"%P");
    assert_eq!(
        text(&tab, cx),
        "/w/b.txtx/w/a.txt\n",
        "{}",
        summary(&tab, cx)
    );
}

/// `:set ts` で決めたタブの幅は付帯情報に残り、セッションから戻したタブでも Insert モードの Tab と `>>` に効く
#[gpui_kit::test]
fn restores_the_tab_width_set_for_the_tab(cx: &mut TestAppContext) {
    let mut document = Document::untitled();
    let two = TabWidth::new(2).unwrap();
    document.handle(DocumentEvent::SetTabWidth(two), &AppConfig::default());
    let mut session = untitled_session("a\nb\n");
    session.tabs[0].snapshot = document.snapshot();
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&tab, cx), "  a\n  b\n", "{}", summary(&tab, cx));
}
