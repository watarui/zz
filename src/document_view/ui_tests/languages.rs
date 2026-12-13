//! 言語の定義（定義ファイルのルールで色を付ける言語・定義の読み直し）と、設定の読み直しで入れ直すもの。

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{TABLE, message, open, table, text};
use crate::test_support::{LogLine, capture_log, keys};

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
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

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

/// 1 行目（Rust の関数の頭）を畳む
fn fold_the_first_line(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    let folded = view.update(cx, |view, cx| {
        view.editor
            .update(cx, |state, cx| state.set_folded(0, true, cx))
    });
    assert!(folded, "1 行目は折りたためる");
}

/// 1 行目を畳んでいるかと、描く段の数（畳んだ行の中は描かない）
fn folded_rows(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (bool, usize) {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let map = view.editor.read(cx).display_map();
        (map.is_folded_at(0), map.display_row_count())
    })
}

/// 言語を plain text に替えたら、前の言語の折りたたみの候補（行番号の横の印）を残さず、畳んでいた行も見せる。
/// ほかの言語に戻したら、その言語の候補がまた入る
#[gpui_kit::test]
fn plain_text_drops_the_folds_of_the_previous_language(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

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
    let (_, rows) = folded_rows(&view, cx);
    fold_the_first_line(&view, cx);
    assert!(folded_rows(&view, cx).1 < rows, "畳んだ行の中は描かない");
    choose(&view, cx, zz_core::syntax::PLAIN_NAME);
    assert_eq!(folds(&view, cx), 0, "plain text にしたら印を残さない");
    assert_eq!(
        folded_rows(&view, cx),
        (false, rows),
        "畳んでいた行も見せる"
    );
    choose(&view, cx, "Rust");
    assert!(folds(&view, cx) > 0, "Rust に戻したら、また折りたためる");
}

/// 定義を読み直して設定を当てても（config.toml を保存した・パレットでテーマを選んだ）、言語の名前が変わらなければ、
/// 利用者が畳んだ所は畳んだまま
#[gpui_kit::test]
fn reloading_the_definitions_keeps_the_folds(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.rs", "fn f() {\n    g();\n}\n", |_| {});
    fold_the_first_line(&view, cx);
    let folded = folded_rows(&view, cx);
    assert!(folded.0);
    let before = view.read_with(cx, |view, _| view.applied.language().clone());
    crate::languages::install(zz_core::syntax::Languages::builtin());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    let after = view.read_with(cx, |view, _| view.applied.language().clone());
    assert!(!after.same_definition(&before), "新しい定義に差し替えた");
    assert_eq!(folded_rows(&view, cx), folded, "畳んだまま");
}

/// 設定を読み直して言語を引き直すとき、今のテキストから写すのは、言語の判定が見る 1 行目の頭（`FIRST_LINE_BYTES`）
/// だけ（設定を保存するたびに、とても長い 1 行のファイルを丸ごと写さない）。1 行目の頭で決まる言語はそのまま
#[gpui_kit::test]
fn reloading_the_config_copies_only_the_head_of_a_long_first_line(cx: &mut TestAppContext) {
    use zz_core::syntax::registry::FIRST_LINE_BYTES;

    use super::super::sync::detection_copied_bytes;

    fn language(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| view.document.language().name().to_string())
    }

    let text = format!("#!/bin/sh {}\necho", "x".repeat(200_000));
    let (view, cx) = open(cx, "run", &text, |_| {});
    assert_eq!(language(&view, cx), "Shell");
    let before = detection_copied_bytes();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let config = view.config.clone();
            view.set_config(config, window, cx);
        });
    });
    assert_eq!(detection_copied_bytes() - before, FIRST_LINE_BYTES);
    assert_eq!(language(&view, cx), "Shell");
}

/// エディタコンポーネントが Tree-sitter の木を描く前に作らない大きさ（256 KiB を超える）のファイルでも、定義を
/// 読み直して設定を当てると、利用者が畳んだ所は畳んだまま（作り直すと、木ができるまで折りたたみの候補が空になり、
/// 畳んだ所が消える。裏で木ができて候補が戻っても、畳んだ所は戻らない）
#[gpui_kit::test]
fn reloading_the_definitions_keeps_the_folds_of_a_large_file(cx: &mut TestAppContext) {
    use std::time::Duration;

    // 裏で木を作るのを待つ（エディタコンポーネントは 150 ms 待ってから作る）
    let parse_in_background = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
    };
    let filler = "// 折りたたみの候補を描く前に作らない大きさにする\n".repeat(6000);
    let text = format!("fn f() {{\n    g();\n}}\n{filler}");
    assert!(text.len() > 256 * 1024);
    let (view, cx) = open(cx, "a.rs", &text, |_| {});
    parse_in_background(cx);
    fold_the_first_line(&view, cx);
    let folded = folded_rows(&view, cx);
    assert!(folded.0);
    crate::languages::install(zz_core::syntax::Languages::builtin());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    assert_eq!(folded_rows(&view, cx), folded, "当てた直後も畳んだまま");
    parse_in_background(cx);
    assert_eq!(
        folded_rows(&view, cx),
        folded,
        "裏で木ができたあとも畳んだまま"
    );
}

/// 読み直した定義で文法が替わっていれば（言語の名前は同じ）、エディタコンポーネントに新しい文法の名前を渡す
#[gpui_kit::test]
fn a_reloaded_definition_with_another_grammar_is_applied(cx: &mut TestAppContext) {
    use zz_core::app::document::DocumentEvent;
    use zz_core::syntax::{LanguageDefinition, Languages};

    let editor_language = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.editor.read(cx).language_name().to_string()
        })
    };
    let (view, cx) = open(cx, "a.rs", "fn f() {\n    g();\n}\n", |_| {});
    assert_eq!(editor_language(&view, cx), "rust");
    // ほかのテストが見る言語の一覧は替えず、このタブにだけ読み直した定義を渡す
    let mut languages = Languages::builtin();
    let definition = "name = \"Rust\"\nextensions = [\"rs\"]\ngrammar = \"python\"\n";
    languages.add(LanguageDefinition::parse(definition).unwrap());
    let reloaded = languages.by_name("Rust").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::DefinitionReloaded(reloaded), window, cx);
        });
    });
    assert_eq!(editor_language(&view, cx), "python");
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

/// 文書の Event → Effect の行（`document.handled`）: 状態が変わる Event（言語を選ぶ）は debug に書き、打つたび・
/// 動くたびに来るもの（テキストが変わった・カーソルが動いた）は trace にだけ書く
#[gpui_kit::test]
fn choosing_a_language_is_logged_at_debug_and_typing_only_at_trace(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let handled = |lines: &[LogLine], level: log::Level| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.level == level && line.text.starts_with("document.handled "))
            .map(|line| line.text.clone())
            .collect()
    };
    let (view, cx) = open(cx, "a.txt", "one\n", |_| {});
    let typed = capture_log(|| keys(cx, "ix<esc>"));
    assert_eq!(text(&view, cx), "xone\n");
    // 開いたときに裏で読んだもの（ディスクの印・git の状態）は、届いたここで debug に書く
    let debug = handled(&typed, log::Level::Debug);
    let trace = handled(&typed, log::Level::Trace);
    for event in ["TextChanged(", "CursorMoved("] {
        let head = format!("document.handled {event}");
        assert!(
            !debug.iter().any(|text| text.starts_with(&head)),
            "{debug:#?}"
        );
        assert!(
            trace.iter().any(|text| text.starts_with(&head)),
            "{typed:#?}"
        );
    }
    let rust = crate::languages::current().by_name("Rust").unwrap();
    let chosen = capture_log(|| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let choice = LanguageChoice::of(&rust, false);
                view.send_document(DocumentEvent::Choose(choice), window, cx);
            });
        });
        cx.run_until_parked();
    });
    assert_eq!(
        handled(&chosen, log::Level::Debug),
        [
            "document.handled Choose(LanguageChoice { language: Language(Rust), layout: Plain }) -> [Highlight, Persist]"
        ]
    );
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
