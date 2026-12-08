//! 言語の定義（定義ファイルのルールで色を付ける言語・定義の読み直し）と、設定の読み直しで入れ直すもの。

use gpui_kit::{TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::{TABLE, message, open, table, text};
use crate::test_support::keys;

/// 定義ファイルのルールで色を付ける言語（Config）でも、描けて、編集できる
#[gpui_kit::test]
fn rule_highlighted_language_renders_and_edits(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let (view, cx) = open(cx, "my.conf", "# c\nport = 1\n", |_| {});
    assert_eq!(
        view.read_with(cx, |view, _| view.document.language().name().to_string()),
        "Config"
    );
    keys(cx, "x");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), " c\nport = 1\n");
    // 言語のメニューでルールの言語に切り替えても同じ
    let (view, cx) = open(cx, "a.txt", "# c\nport = 1\n", |_| {});
    let config = crate::languages::current().by_name("Config").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&config, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, "jx");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "# c\nort = 1\n");
}

/// インデントの線は、言語が plain text なら出さず、ほかの言語なら出す。言語を切り替えたら合わせる
/// （エディタコンポーネントから読み出す窓口がないので、zz が入れた値を見る。線そのものは人が見る）
#[gpui_kit::test]
fn indent_guides_are_shown_except_for_plain_text(cx: &mut TestAppContext) {
    use gpui_kit::Entity;
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    use super::super::DocumentView;

    let guides = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.applied.indent_guides())
    };
    let choose = |view: &Entity<DocumentView>, cx: &mut VisualTestContext, name: &str| {
        let language = crate::languages::current().by_name(name).unwrap();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let choice = LanguageChoice::of(&language, false);
                view.send_document(DocumentEvent::Choose(choice), window, cx);
            });
        });
        cx.run_until_parked();
    };
    let (view, cx) = open(cx, "a.txt", "a\n    b\n", |_| {});
    assert!(!guides(&view, cx), "plain text では出さない");
    choose(&view, cx, "Rust");
    assert!(guides(&view, cx), "ほかの言語にしたら出す");
    choose(&view, cx, zz_core::syntax::PLAIN_NAME);
    assert!(!guides(&view, cx), "plain text に戻したら消す");
    let (view, cx) = open(cx, "a.rs", "fn f() {\n    g();\n}\n", |_| {});
    assert!(
        guides(&view, cx),
        "ほかの言語のファイルは開いたときから出す"
    );
}

/// 言語を plain text に替えたら、前の言語の折りたたみの候補（行番号の横の印）を残さない。
/// ほかの言語に戻したら、その言語の候補がまた入る
#[gpui_kit::test]
fn plain_text_drops_the_folds_of_the_previous_language(cx: &mut TestAppContext) {
    use gpui_kit::Entity;
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    use super::super::DocumentView;

    let folds = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| view.editor.read(cx).fold_candidates().len())
    };
    let choose = |view: &Entity<DocumentView>, cx: &mut VisualTestContext, name: &str| {
        let language = crate::languages::current().by_name(name).unwrap();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let choice = LanguageChoice::of(&language, false);
                view.send_document(DocumentEvent::Choose(choice), window, cx);
            });
        });
        cx.run_until_parked();
    };
    let (view, cx) = open(cx, "a.rs", "fn f() {\n    g();\n}\n", |_| {});
    assert!(folds(&view, cx) > 0, "Rust の関数は折りたためる");
    choose(&view, cx, zz_core::syntax::PLAIN_NAME);
    assert_eq!(folds(&view, cx), 0, "plain text にしたら印を残さない");
    choose(&view, cx, "Rust");
    assert!(folds(&view, cx) > 0, "Rust に戻したら、また折りたためる");
}

/// Vim の `gc` は言語の行のコメントの記号で付け外しする。記号のない言語（plain text・Markdown）では知らせて
/// 何もしない（誤りの色にしない）。言語を切り替えたら合わせる
#[gpui_kit::test]
fn gc_uses_the_line_comment_mark_of_the_language(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let (view, cx) = open(cx, "a.py", "x = 1\n", |_| {});
    keys(cx, "gcc");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "# x = 1\n");
    let (view, cx) = open(cx, "a.md", "# T\n", |_| {});
    keys(cx, "gcc");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "# T\n");
    let notice = "This language has no line comment, so gc does nothing".to_string();
    assert_eq!(message(&view, cx), (notice, false));
    let rust = crate::languages::current().by_name("Rust").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&rust, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, "gcc");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "// # T\n");
}

/// 定義ファイルを読み直して設定を当てると、開いているタブは同じ名前の新しい定義で色を付け直す
#[gpui_kit::test]
fn reloaded_definition_replaces_the_open_tab_language(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, ".env", "A=1\n", |_| {});
    let before = view.read_with(cx, |view, _| view.applied.language().clone());
    assert_eq!(before.name(), "Env");
    // 読み直した（中身は組み込みと同じでも、別の読み込みで作った定義になる）
    crate::languages::install(zz_core::syntax::Languages::builtin());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    let (document, highlighted) = view.read_with(cx, |view, _| {
        (
            view.document.language().clone(),
            view.applied.language().clone(),
        )
    });
    assert!(!highlighted.same_definition(&before));
    assert!(highlighted.same_definition(&document));
    assert_eq!(highlighted.name(), "Env");
    // 編集もできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "=1\n");
}

// MARK: 設定の読み直し

/// 入力欄の案内（プレースホルダ）は、設定を読み直したときに今の言語で入れ直す
#[gpui_kit::test]
fn placeholders_are_set_again_when_the_config_is_reloaded(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let placeholders =
        |cx: &mut VisualTestContext| view.read_with(cx, super::super::DocumentView::placeholders);
    let fresh = placeholders(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.overwrite_placeholders(window, cx);
        });
    });
    assert!(
        placeholders(cx)
            .iter()
            .all(|placeholder| placeholder == "stale")
    );
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            table(&mut config);
            view.set_config(config, window, cx);
        });
    });
    assert_eq!(placeholders(cx), fresh);
}
