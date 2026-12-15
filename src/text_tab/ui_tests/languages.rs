//! 言語: 定義ファイルのルールで色を付ける言語・言語を替えたときの字下げの線・定義を読み直したときの差し替えと、
//! 言語を選んだときのログ。
//!
//! 言語を替えたときの Vim の設定（`gc` の記号・リストの続き）は `vim_settings.rs`、言語のメニューは
//! `status_bar.rs`。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{DocumentEvent, LanguageChoice};

use super::super::TextTab;
use super::super::testing::{summary, text_pane_config};
use super::{open_file, text};
use crate::test_support::{LogLine, capture_log, keys, render};

/// 言語のメニューで `name` の言語にする
fn choose(tab: &Entity<TextTab>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current()
        .by_name(name)
        .expect("a built-in language");
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            let choice = LanguageChoice::of(&language, false);
            tab.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 定義ファイルのルールで色を付ける言語（Config）でも、描けて、編集できる。言語のメニューで切り替えても同じ
#[gpui_kit::test]
fn a_rule_highlighted_language_is_drawn_and_edited(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/my.conf", "# c\nport = 1\n", text_pane_config());
    assert_eq!(tab.read_with(cx, |tab, _| tab.language_name()), "Config");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), " c\nport = 1\n", "{}", summary(&tab, cx));
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "# c\nport = 1\n", text_pane_config());
    choose(&tab, cx, "Config");
    keys(cx, "jx");
    render(cx);
    assert_eq!(text(&tab, cx), "# c\nort = 1\n", "{}", summary(&tab, cx));
}

/// 字下げの線は、言語を plain text から替えたら引き、plain text に戻したら消す
#[gpui_kit::test]
fn indent_guides_follow_the_chosen_language(cx: &mut TestAppContext) {
    let guides = |tab: &Entity<TextTab>, cx: &mut VisualTestContext| {
        render(cx);
        cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_guides().len())
    };
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "a {\n    b\n}\n", text_pane_config());
    assert_eq!(guides(&tab, cx), 0, "plain text では引かない");
    choose(&tab, cx, "Rust");
    assert_ne!(guides(&tab, cx), 0, "ほかの言語にしたら引く");
    choose(&tab, cx, zz_core::syntax::PLAIN_NAME);
    assert_eq!(guides(&tab, cx), 0, "plain text に戻したら消す");
}

/// 定義ファイルを読み直して設定を当てると、開いているタブは同じ名前の新しい定義に差し替える（編集もできる）
#[gpui_kit::test]
fn a_reloaded_definition_replaces_the_language_of_an_open_tab(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/.env", "A=1\n", text_pane_config());
    let before = tab.read_with(cx, |tab, _| tab.document.language().clone());
    assert_eq!(before.name(), "Env");
    // 読み直した（中身は組み込みと同じでも、別の読み込みで作った定義になる）
    crate::languages::install(zz_core::syntax::Languages::builtin());
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| tab.set_config(text_pane_config(), window, cx));
    });
    cx.run_until_parked();
    let after = tab.read_with(cx, |tab, _| tab.document.language().clone());
    assert!(
        !after.same_definition(&before),
        "新しい定義に差し替えていない"
    );
    assert_eq!(after.name(), "Env");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "=1\n");
}

/// 文書の Event → Effect の行（`document.handled`）: 状態が変わる Event（言語を選ぶ）は debug に書き、打つたびに
/// 来るもの（テキストが変わった・カーソルが動いた）は debug に書かない
#[gpui_kit::test]
fn choosing_a_language_is_logged_at_debug_and_typing_is_not(cx: &mut TestAppContext) {
    let handled_at_debug = |lines: &[LogLine]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| {
                line.level == log::Level::Debug && line.text.starts_with("document.handled ")
            })
            .map(|line| line.text.clone())
            .collect()
    };
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    let typed = capture_log(|| keys(cx, "ix<esc>"));
    assert_eq!(text(&tab, cx), "xone\n");
    assert_eq!(handled_at_debug(&typed), Vec::<String>::new());
    let chosen = capture_log(|| choose(&tab, cx, "Rust"));
    assert_eq!(
        handled_at_debug(&chosen),
        [
            "document.handled Choose(LanguageChoice { language: Language(Rust), layout: Plain }) -> [Highlight, Persist] view=text_tab"
        ]
    );
}
