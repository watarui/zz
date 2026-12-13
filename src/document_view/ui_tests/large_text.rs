//! 開いたときのテキストが大きい（[`LARGE_TEXT_BYTES`] を超える）タブは、折り返さず、色を付けずに開き、そう知らせる。
//!
//! 決めるのは Core（`Document`。上限ちょうどの境目と、設定・このタブの切り替えとの優先は Core のテスト）。
//! ここでは、開く・読み直す・セッションから戻すの道がそれを通り、エディタコンポーネントの折り返しが本当に切れている
//! （長い 1 行目が 1 段のまま）ことと、`:set wrap` で入ること、エディタコンポーネントに渡る言語がプレーンテキストに
//! なり（折りたたみの候補もない）、`:set syntax` で元の言語に戻ることを確かめる。
//!
//! あとから折り返しを入れるときは、先に知らせを出し、折り返しは知らせを描いたあと（次の次のフレームの頭）で入れる。
//! テストのウインドウは自分ではフレームを進めないので、[`next_frame`] で 1 フレームずつ（`settle_frames` で
//! 仕事がなくなるまで）進めて確かめる

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, KnownDisk, LARGE_TEXT_BYTES};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::super::editor::TextChange;
use super::{
    keys, message, open, open_restored, open_untitled, open_with_host, show, text, without_vim,
};
use crate::actions::{ToggleHighlight, ToggleSoftWrap};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, settle_frames};

/// 大きいテキストに折り返しを入れる前の知らせ（英語の文）
const SLOW_SOFT_WRAP: &str = "Large text: wrapping lines may take a while";

/// 大きいテキストを開いたときの知らせ（英語の文。Vim を使うとき。色のある言語）
const LARGE_TEXT: &str = "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: :set wrap, :set list, :set syntax";

/// 同じ（プレーンテキスト。色はもともとないので挙げない）
const LARGE_PLAIN_TEXT: &str =
    "Large text: soft wrap and invisibles are off. To turn on: :set wrap, :set list";

/// 長い 1 行目（折り返せば何段にもなる）と短い 2 行目
fn long_first_line() -> String {
    format!("{}\nend\n", "word ".repeat(400))
}

/// 長い 1 行目で始まり、全体で [`LARGE_TEXT_BYTES`] を超えるテキスト
fn large_text() -> String {
    let mut text = long_first_line();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("line of text\n");
    }
    text
}

/// 付帯情報が折り返すとしているか
fn soft_wraps(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.soft_wraps())
}

/// 描き直したあとの、エディタコンポーネントが 1 行目を描く段の数（折り返していなければ 1）
fn first_line_rows(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        view.editor
            .read(cx)
            .display_map()
            .buffer_line_to_display_row_range(0)
            .map_or(0, |rows| rows.len())
    })
}

/// 次のフレームを 1 つ進める。本物のフレームと同じく、先に次のフレームの仕事を動かしてから描く
/// （GPUI の `on_request_frame`）
fn next_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

/// 大きいファイルは、設定が折り返す（既定）でも折り返さずに開く（知らせも出さない）。`:set wrap` で折り返す。
/// 小さいファイルは今までどおり折り返す
#[gpui_kit::test]
fn a_large_file_opens_without_wrapping_until_set_wrap(cx: &mut TestAppContext) {
    {
        let (small, cx) = open(cx, "small.txt", &long_first_line(), |_| {});
        assert!(soft_wraps(&small, cx));
        assert!(first_line_rows(&small, cx) > 1);
    }
    let (view, cx) = open(cx, "large.txt", &large_text(), |config| {
        assert!(config.editor.soft_wrap);
    });
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(
        message(&view, cx),
        (LARGE_PLAIN_TEXT.to_string(), false),
        "切ったものと戻し方を知らせる"
    );
    keys(cx, ":set wrap<enter>");
    assert!(soft_wraps(&view, cx));
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
}

/// 大きいテキストに `:set wrap` で折り返しを入れると、まず知らせを出し、その場では折り返さない。
/// 知らせを描くフレーム（次のフレーム）でもまだ折り返さず、その次のフレームの頭で折り返す
/// （次のフレームの仕事は、そのフレームを描く前に動くので、1 回待つだけでは知らせより先に折り返して止まる）
#[gpui_kit::test]
fn wrapping_a_large_text_shows_a_notice_before_wrapping(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "large.txt", &large_text(), |_| {});
    keys(cx, ":set wrap<enter>");
    assert!(soft_wraps(&view, cx), "ステータスバーの印はすぐ変わる");
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(message(&view, cx), (SLOW_SOFT_WRAP.to_string(), false));
    next_frame(cx);
    assert_eq!(first_line_rows(&view, cx), 1, "知らせを描くフレーム");
    next_frame(cx);
    assert!(first_line_rows(&view, cx) > 1);
    // 折り返したあとは、待っている仕事は残らない
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
}

/// ステータスバー・メニュー・パレットの切り替え（`ToggleSoftWrap`）も、`:set wrap` と同じく知らせてから折り返す。
/// 切るときは知らせず、その場で切る
#[gpui_kit::test]
fn the_wrap_toggle_on_a_large_text_also_shows_the_notice_first(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "large.txt", &large_text(), |_| {});
    act(cx, ToggleSoftWrap);
    assert!(soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(message(&view, cx).0, SLOW_SOFT_WRAP);
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
    keys(cx, "<esc>");
    act(cx, ToggleSoftWrap);
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1, "切るのはその場で");
    assert_eq!(message(&view, cx).0, "");
}

/// 普通の大きさのテキストは、知らせを出さずにその場で折り返す（今までどおり）
#[gpui_kit::test]
fn an_ordinary_text_wraps_at_once_without_a_notice(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "small.txt", &long_first_line(), |config| {
        config.editor.soft_wrap = false;
    });
    assert_eq!(first_line_rows(&view, cx), 1);
    keys(cx, ":set wrap<enter>");
    assert!(
        first_line_rows(&view, cx) > 1,
        "フレームを進めなくても折り返す"
    );
    assert_eq!(message(&view, cx).0, "");
}

/// 待っている間に `:set nowrap` を打てば、待っていた折り返しは入れない。そのあとの `:set wrap` はまた知らせて折り返す
#[gpui_kit::test]
fn set_nowrap_while_waiting_keeps_the_lines_unwrapped(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "large.txt", &large_text(), |_| {});
    keys(cx, ":set wrap<enter>");
    keys(cx, ":set nowrap<enter>");
    settle_frames(cx);
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
    keys(cx, ":set wrap<enter>");
    assert_eq!(message(&view, cx).0, SLOW_SOFT_WRAP);
    assert_eq!(first_line_rows(&view, cx), 1);
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
}

/// 知らせを描くのを待つ間にタブを離れたら、離れている間は折り返さない。タブを選んだときに知らせを出し直してから
/// 折り返す（選ばれていないタブで折り返すと、知らせを見ないまま、戻ったタブで止まる）
#[gpui_kit::test]
fn wrapping_waits_until_the_tab_is_selected_again(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "large.txt", &large_text(), |_| {});
    keys(cx, ":set wrap<enter>");
    cx.update(|window, cx| view.update(cx, |view, cx| view.on_left(window, cx)));
    settle_frames(cx);
    assert_eq!(first_line_rows(&view, cx), 1, "離れている間は折り返さない");
    view.update(cx, |view, _| view.clear_notice());
    cx.update(|window, cx| view.update(cx, |view, cx| view.on_selected(window, cx)));
    assert_eq!(message(&view, cx).0, SLOW_SOFT_WRAP, "選んだら知らせ直す");
    assert_eq!(first_line_rows(&view, cx), 1);
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
}

/// 先に知らせるかは、今のテキストの大きさで決める。小さく開いた無題のタブに大きいテキストを貼ってから
/// `:set wrap` を打っても、知らせてから折り返す
#[gpui_kit::test]
fn wrapping_a_large_text_pasted_into_an_untitled_tab_shows_the_notice(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "a\n");
    keys(cx, ":set nowrap<enter>");
    let large = large_text();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let change = TextChange::Replace {
                range: 0..2,
                text: &large,
            };
            let _verdict = view.change_text(change, window, cx);
        });
    });
    keys(cx, "gg:set wrap<enter>");
    assert_eq!(message(&view, cx).0, SLOW_SOFT_WRAP);
    assert_eq!(first_line_rows(&view, cx), 1);
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
}

/// 待っている間に読み直したら（`:e!`）、読み直したテキストで決め直す。大きいままなら、知らせを出し直して
/// 読み直したテキストを折り返す（`:e!` のキーで知らせは一度消える）。普通の大きさになったら、その場で折り返す
#[gpui_kit::test]
fn reading_the_file_again_while_waiting_decides_with_the_new_text(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &large_text(), |_| {});
    keys(cx, ":set wrap<enter>");
    let larger = format!("{}more\n", large_text());
    host.write_file("/w/a.txt", &larger);
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx).len(), larger.len());
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(message(&view, cx).0, SLOW_SOFT_WRAP);
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);

    keys(cx, ":set nowrap<enter>");
    keys(cx, ":set wrap<enter>");
    host.write_file("/w/a.txt", &long_first_line());
    keys(cx, ":e!<enter>");
    assert!(first_line_rows(&view, cx) > 1, "普通の大きさならその場で");
    settle_frames(cx);
    assert!(first_line_rows(&view, cx) > 1);
}

/// 読み直す（`:e!`）たびに、読んだテキストの大きさで決め直す。大きくなったら折り返しを切り、小さくなったら戻す
#[gpui_kit::test]
fn reading_the_file_again_decides_again(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &long_first_line(), |_| {});
    assert!(first_line_rows(&view, cx) > 1);

    let large = large_text();
    host.write_file("/w/a.txt", &large);
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx).len(), large.len());
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);

    host.write_file("/w/a.txt", &long_first_line());
    keys(cx, ":e!<enter>");
    assert!(soft_wraps(&view, cx));
    assert!(first_line_rows(&view, cx) > 1);
}

/// 読み直して大きくなるときは、置き換える前に折り返しを切る（折り返したまま置き換えると、エディタコンポーネントは
/// 新しい全文をその場で折り返す）。置き換えたあとの見た目は切る順によらないので、置き換えた直後に折り返していたかを
/// 見る。小さいまま読み直すときは折り返したまま置き換え、小さくなるときは置き換えたあとで折り返す
#[gpui_kit::test]
fn the_soft_wrap_is_cut_before_a_large_text_replaces_the_text(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &long_first_line(), |_| {});
    assert!(first_line_rows(&view, cx) > 1);

    host.write_file("/w/a.txt", &format!("{}more\n", long_first_line()));
    keys(cx, ":e!<enter>");
    host.write_file("/w/a.txt", &large_text());
    keys(cx, ":e!<enter>");
    host.write_file("/w/a.txt", &long_first_line());
    keys(cx, ":e!<enter>");
    let reloads = view.read_with(cx, |view, _| view.applied.reloads().to_vec());
    assert_eq!(reloads, [true, false, false]);
    assert!(first_line_rows(&view, cx) > 1);
}

/// タブに戻ったときに、ほかで大きく書き換えられていたので読み直したときも、読んだテキストの大きさで決め直す
/// （折り返しを切ってから置き換える）。また小さくなれば戻す
#[gpui_kit::test]
fn reading_again_on_return_decides_again(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &long_first_line(), |_| {});
    assert!(first_line_rows(&view, cx) > 1);
    let return_to = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
        cx.run_until_parked();
    };

    let large = large_text();
    host.write_file("/w/a.txt", &large);
    return_to(cx);
    assert_eq!(text(&view, cx).len(), large.len());
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);

    host.write_file("/w/a.txt", &long_first_line());
    return_to(cx);
    assert!(soft_wraps(&view, cx));
    assert!(first_line_rows(&view, cx) > 1);
}

/// セッションから戻したタブも、戻したテキストの大きさで決める（このタブで切り替えていなければ）
#[gpui_kit::test]
fn a_large_tab_restored_from_the_session_opens_without_wrapping(cx: &mut TestAppContext) {
    let snapshot = Document::untitled().snapshot();
    let (view, cx) = open_restored(cx, snapshot, &large_text(), 0);
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
}

/// 読み込み中のタブ（仮の画面）を出して描いてから、外界の `path` のファイル（中身 `text`）を読んだものを入れる
/// （裏で読み終えたときと同じ順）
fn populated<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let shared: Arc<dyn crate::host::Host> = host.clone();
    let placeholder = super::super::file_placeholder(PathBuf::from(path));
    let (view, cx) = show(cx, AppConfig::default(), move |config, window, cx| {
        let mut view = DocumentView::placeholder(config, shared, placeholder, window, cx);
        view.start_loading(window, cx);
        view
    });
    let (path, loaded) = crate::host::Host::load_file(host.as_ref(), Path::new(path))
        .expect("the file is in the memory host");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.populate_file(path, loaded, KnownDisk::Unknown, None, window, cx);
        });
    });
    cx.run_until_parked();
    (view, cx)
}

/// 大きいテキストを開く途中（読み込み中のタブを描いたあと）で読み終えると、折り返しを切ってから中身を入れ、色を
/// 付けずに、そう知らせる。普通の大きさのテキストは、折り返したまま入れる
#[gpui_kit::test]
fn a_large_text_read_into_a_loading_tab_goes_in_without_wrapping(cx: &mut TestAppContext) {
    {
        let (small, cx) = populated(cx, "/w/small.txt", &long_first_line());
        let populates = small.read_with(cx, |view, _| view.applied.populates().to_vec());
        assert_eq!(populates, [true], "折り返したまま入れる");
        assert!(soft_wraps(&small, cx));
    }
    let large = format!("// {}{}", long_first_line(), large_rust());
    let (view, cx) = populated(cx, "/w/large.rs", &large);
    let populates = view.read_with(cx, |view, _| view.applied.populates().to_vec());
    assert_eq!(populates, [false], "折り返しを切ってから入れる");
    assert_eq!(text(&view, cx).len(), large.len());
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(message(&view, cx), (LARGE_TEXT.to_string(), false));
}

// MARK: 色付け

/// 1 行目から 3 行目が折りたためる Rust の関数で、全体で [`LARGE_TEXT_BYTES`] を超えるテキスト
fn large_rust() -> String {
    let mut text = "fn f() {\n    g();\n}\n".to_string();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("// a line of a comment\n");
    }
    text
}

/// [`large_rust`] の頭だけ（普通の大きさ）
const SMALL_RUST: &str = "fn f() {\n    g();\n}\n";

/// エディタコンポーネントに渡した言語の名前（色を付けないなら文法の一覧にない `zz-plain:` で始まる名前）
fn editor_language(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.applied.highlighter(),
            view.editor.read(cx).language_name().as_ref(),
            "渡した名前を覚えている"
        );
        view.editor.read(cx).language_name().to_string()
    })
}

/// 折りたたみの候補の数。エディタコンポーネントが裏で木を作るのを待ってから数える（256 KiB を超えると、150 ms
/// 待ってから裏で作る）
fn folds(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    cx.update(TestWindowExt::render_frame);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    view.read_with(cx, |view, cx| view.editor.read(cx).fold_candidates().len())
}

/// 大きいファイルは、言語の色を付けずに開く（エディタコンポーネントに渡すのは文法の一覧にない名前で、文法が
/// ないので折りたたみの候補もない）。`:set syntax` で元の言語に戻り、`:set nosyntax` でまた切れる。普通の大きさの
/// ファイルは今までどおり色を付け、知らせない
#[gpui_kit::test]
fn a_large_file_opens_without_highlighting_until_set_syntax(cx: &mut TestAppContext) {
    {
        let (small, cx) = open(cx, "small.rs", SMALL_RUST, |_| {});
        assert_eq!(editor_language(&small, cx), "rust");
        assert!(folds(&small, cx) > 0);
        assert_eq!(message(&small, cx).0, "");
    }
    let (view, cx) = open(cx, "large.rs", &large_rust(), |_| {});
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(folds(&view, cx), 0);
    assert_eq!(message(&view, cx).0, LARGE_TEXT);
    keys(cx, ":set syntax<enter>");
    assert_eq!(editor_language(&view, cx), "rust");
    assert!(
        folds(&view, cx) > 0,
        "Rust の木ができて、関数を折りたためる"
    );
    keys(cx, ":set nosyntax<enter>");
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(folds(&view, cx), 0, "前の言語の候補を残さない");
}

/// `name` のファイル（本文 `body`）の頭の上に行を開いて `typed` を打って抜け、足した所（本文の前）を返す
fn typed_on_top(cx: &mut TestAppContext, name: &str, body: &str, typed: &str) -> String {
    let (view, cx) = open(cx, name, body, |_| {});
    keys(cx, &format!("ggO{typed}<esc>"));
    let text = text(&view, cx);
    text.strip_suffix(body)
        .expect("本文の前に足した")
        .to_string()
}

/// 1 行が短い（整形した）JSON で、全体で [`LARGE_TEXT_BYTES`] を超えるもの
fn large_json() -> String {
    let mut text = "[\n".to_string();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("  1,\n");
    }
    text.push_str("  1\n]\n");
    text
}

/// 色を切った大きいテキストでも、括弧・引用符を補い、`{` のあとの Enter で字下げする（同じ言語の普通の大きさの
/// テキストと同じ編集の決まり。JSON は `(` を補わない）
#[gpui_kit::test]
fn a_large_text_still_closes_brackets_and_indents(cx: &mut TestAppContext) {
    for (name, small, large, typed) in [
        ("a.rs", SMALL_RUST.to_string(), large_rust(), "f({<enter>x"),
        ("a.json", "[]\n".to_string(), large_json(), "{<enter>(\"k"),
    ] {
        let expected = typed_on_top(cx, name, &small, typed);
        assert!(
            expected.contains('}') && expected.contains("\n    "),
            "{name}: 普通の大きさなら補って字下げする: {expected:?}"
        );
        assert_eq!(typed_on_top(cx, name, &large, typed), expected, "{name}");
    }
}

/// メニュー・パレットの切り替え（`ToggleHighlight`）も `:set syntax!` と同じ。Vim を使わないときの知らせは、戻し方を
/// コマンドパレットの項目で書く
#[gpui_kit::test]
fn the_highlight_toggle_turns_highlighting_back_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "large.rs", &large_rust(), without_vim);
    assert!(
        message(&view, cx)
            .0
            .contains("\"Toggle Syntax Highlighting\"")
    );
    act(cx, ToggleHighlight);
    assert_eq!(editor_language(&view, cx), "rust");
    act(cx, ToggleHighlight);
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
}

/// 正規表現のルールで色を付ける言語も、大きければ差し込まずに開き、`:set syntax` で差し込む
#[gpui_kit::test]
fn a_large_file_of_a_rule_language_opens_without_rules(cx: &mut TestAppContext) {
    let mut text = String::new();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("# comment\nport = 1\n");
    }
    let (view, cx) = open(cx, "large.conf", &text, |_| {});
    assert_eq!(editor_language(&view, cx), "zz-plain:zz-rules:Config");
    keys(cx, ":set syntax<enter>");
    assert_eq!(editor_language(&view, cx), "zz-rules:Config");
}

/// CSV / TSV の列の色は、見えている行にだけ付けるので、大きくても付けたまま開く（不可視文字は切る。折り返しは
/// CSV の設定 `csv.soft_wrap` が折り返すときだけ切る）。知らせは切ったものだけを挙げ、色付けには触れない
#[gpui_kit::test]
fn a_large_csv_keeps_its_column_colors(cx: &mut TestAppContext) {
    let mut text = String::new();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("a,b,c\n");
    }
    let (view, cx) = open(cx, "large.csv", &text, |config| {
        config.csv.table = false;
        assert!(!config.csv.soft_wrap);
    });
    assert_eq!(editor_language(&view, cx), "csv");
    assert_eq!(
        message(&view, cx).0,
        "Large text: invisibles are off. To turn on: :set list"
    );
    let (view, cx) = open(cx, "large.csv", &text, |config| {
        config.csv.table = false;
        config.csv.soft_wrap = true;
    });
    assert_eq!(
        message(&view, cx).0,
        "Large text: soft wrap and invisibles are off. To turn on: :set wrap, :set list"
    );
}

/// 読み直す（`:e!`・タブに戻ったらほかで書き換えられていた）たびに、読んだテキストの大きさで色付けを決め直す。
/// タブに戻って読み直し、大きくなったら知らせる（`:e!` は、頼まれたとおり開き直したという知らせを残す）
#[gpui_kit::test]
fn reading_the_file_again_decides_the_highlighting_again(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.rs", SMALL_RUST, |_| {});
    assert_eq!(editor_language(&view, cx), "rust");

    host.write_file("/w/a.rs", &large_rust());
    keys(cx, ":e!<enter>");
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(folds(&view, cx), 0);
    assert_eq!(message(&view, cx).0, "Reopened with UTF-8");

    host.write_file("/w/a.rs", SMALL_RUST);
    keys(cx, ":e!<enter>");
    assert_eq!(editor_language(&view, cx), "rust");
    assert!(folds(&view, cx) > 0);

    host.write_file("/w/a.rs", &large_rust());
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(message(&view, cx).0, LARGE_TEXT, "重くなったので知らせる");
}

/// 読み直して大きくなるときは、置き換える前に色付けを切る（色を付けたまま置き換えると、エディタコンポーネントは
/// 新しい全文を解析する）。置き換えたあとの見た目は切る順によらないので、置き換えた直後にエディタコンポーネントへ
/// 渡してあった言語の名前を見る。小さいまま読み直すときは色を付けたまま置き換え、小さくなるときは置き換えたあとで
/// 色付けを戻す
#[gpui_kit::test]
fn the_highlighting_is_cut_before_a_large_text_replaces_the_text(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.rs", SMALL_RUST, |_| {});
    host.write_file("/w/a.rs", &format!("{SMALL_RUST}// more\n"));
    keys(cx, ":e!<enter>");
    host.write_file("/w/a.rs", &large_rust());
    keys(cx, ":e!<enter>");
    host.write_file("/w/a.rs", SMALL_RUST);
    keys(cx, ":e!<enter>");
    let names = view.read_with(cx, |view, _| view.applied.reload_highlighters().to_vec());
    assert_eq!(names, ["rust", "zz-plain:rust", "zz-plain:rust"]);
    assert_eq!(editor_language(&view, cx), "rust");
}

/// 設定を読み直しても（config.toml を保存した・テーマを選んだ。言語の定義も読み直す）、大きさで切った色付けは
/// 戻らない。`:set syntax` で選んだものも保つ
#[gpui_kit::test]
fn reloading_the_settings_keeps_the_highlighting(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "large.rs", &large_rust(), |_| {});
    let reload_settings = |cx: &mut VisualTestContext| {
        crate::languages::install(zz_core::syntax::Languages::builtin());
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_config(AppConfig::default(), window, cx);
            });
        });
        cx.run_until_parked();
    };
    reload_settings(cx);
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(folds(&view, cx), 0);
    keys(cx, ":set syntax<enter>");
    reload_settings(cx);
    assert_eq!(editor_language(&view, cx), "rust");
}

/// セッションから戻した大きいタブも、色を付けずに開いて知らせる
#[gpui_kit::test]
fn a_large_tab_restored_from_the_session_opens_without_highlighting(cx: &mut TestAppContext) {
    let rust = crate::languages::current().by_name("Rust").unwrap();
    let snapshot = zz_core::app::document::Snapshot {
        language: rust,
        ..Document::untitled().snapshot()
    };
    let (view, cx) = open_restored(cx, snapshot, &large_rust(), 0);
    assert_eq!(editor_language(&view, cx), "zz-plain:rust");
    assert_eq!(message(&view, cx).0, LARGE_TEXT);
}

// MARK: 長い行

/// 長い行のあるテキストを開いたときの知らせ（英語の文。Vim を使うとき。JSON の言語でも同じ）
const LONG_LINE: &str = "Long lines: soft wrap is off. To wrap: :set wrap";

/// [`zz_core::layout::LONG_LINE_BYTES`] を超える 1 行目（語の並び。折り返せば何段にもなる）と短い 2 行目。
/// 全体は [`LARGE_TEXT_BYTES`] よりずっと小さい
fn long_line() -> String {
    let line = "word ".repeat(zz_core::layout::LONG_LINE_BYTES / 5 + 1);
    assert!(line.len() > zz_core::layout::LONG_LINE_BYTES);
    format!("{line}\nend\n")
}

/// 長い行のあるファイルは、1 MiB 未満でも、設定が折り返す（既定）でも折り返さずに開き、そう知らせる。不可視文字と
/// 色付けは切らない。`:set wrap` で、知らせを待たずにその場で折り返す
#[gpui_kit::test]
fn a_file_with_a_long_line_opens_without_wrapping_until_set_wrap(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &long_line(), |config| {
        assert!(config.editor.soft_wrap);
    });
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(message(&view, cx), (LONG_LINE.to_string(), false));
    assert!(view.read_with(cx, |view, _| view.document.shows_invisibles()));
    keys(cx, ":set wrap<enter>");
    assert!(first_line_rows(&view, cx) > 1, "その場で折り返す");
    assert_eq!(message(&view, cx).0, "");
}

/// JSON の言語でも、長い行の知らせはほかの言語と同じ（整形は勧めない）。色付けは切らない
#[gpui_kit::test]
fn a_json_file_with_a_long_line_tells_only_how_to_wrap(cx: &mut TestAppContext) {
    let json = format!(
        "[{}1]\n",
        "1, ".repeat(zz_core::layout::LONG_LINE_BYTES / 3 + 1)
    );
    let (view, cx) = open(cx, "a.json", &json, |_| {});
    assert_eq!(message(&view, cx).0, LONG_LINE);
    assert_eq!(editor_language(&view, cx), "json");
    assert_eq!(first_line_rows(&view, cx), 1);
}

/// 大きくて長い行もあるファイルは、長い行の知らせを出す（大きいので切ったものはログに書く）
#[gpui_kit::test]
fn a_large_file_with_a_long_line_tells_about_the_long_line(cx: &mut TestAppContext) {
    let text = format!("{}{}", long_line(), large_text());
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    assert_eq!(message(&view, cx).0, LONG_LINE);
    assert!(!view.read_with(cx, |view, _| view.document.shows_invisibles()));
}

/// 読み直して（`:e!`・タブに戻ったらほかで書き換えられていた）長い行ができたら、置き換える前に折り返しを切る。
/// タブに戻って読み直したときは知らせる。長い行がなくなれば戻す
#[gpui_kit::test]
fn reading_a_long_line_again_turns_off_wrapping(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &long_first_line(), |_| {});
    assert!(first_line_rows(&view, cx) > 1);

    host.write_file("/w/a.txt", &long_line());
    keys(cx, ":e!<enter>");
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);

    host.write_file("/w/a.txt", &long_first_line());
    keys(cx, ":e!<enter>");
    assert!(first_line_rows(&view, cx) > 1);

    host.write_file("/w/a.txt", &long_line());
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
    assert_eq!(first_line_rows(&view, cx), 1);
    assert_eq!(message(&view, cx).0, LONG_LINE);
    let reloads = view.read_with(cx, |view, _| view.applied.reloads().to_vec());
    assert_eq!(reloads, [false, false, false], "置き換える前に切る");
}

// MARK: 計測

/// 5 MB ほどの本文（`block` を番号を変えて並べる）
fn five_megabytes(block: impl Fn(usize) -> String) -> String {
    let mut text = String::new();
    let mut index = 0;
    while text.len() < 5 * 1024 * 1024 {
        text.push_str(&block(index));
        index += 1;
    }
    text
}

/// 5 MB の Markdown・Rust・JSON（整形した短い行）を開いて 1 字打つ時間を、色付けを切ったまま（今の既定）と、
/// `:set syntax` で入れたとき（切る前と同じ）で比べる。1 字は「Insert モードで 1 字打ち、上流が解析し直すまで
/// 時計を 200 ms 進め、裏の仕事が終わるまで待ち、1 フレーム描く」。テストの実行環境は裏の仕事も同じスレッドで
/// 流すので、色付けありの値は画面の止まりの上限。速さを見るので release で動かす:
///
/// ```sh
/// cargo test --release -p zz typing_in_large_texts_with_and_without_highlighting -- --ignored --nocapture
/// ```
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn typing_in_large_texts_with_and_without_highlighting(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};

    const ROUNDS: usize = 7;
    let markdown = five_megabytes(|i| {
        format!(
            "# Heading {i}\n\nSome *emphasis* and **strong** text with `code` and a [link](https://example.com/{i}).\n\n- item one\n- item two with `inline`\n\n```rust\nfn f{i}() -> u32 {{ {i} }}\n```\n\n"
        )
    });
    let rust = five_megabytes(|i| {
        format!(
            "/// Doc comment {i}\npub fn function_{i}(x: u32) -> u32 {{\n    let y = x.wrapping_mul({i});\n    if y > 10 {{ y - 1 }} else {{ y + 1 }}\n}}\n\n"
        )
    });
    let mut json = String::from("[\n");
    json.push_str(&five_megabytes(|i| {
        format!(
            "  {{\n    \"id\": {i},\n    \"name\": \"item {i}\",\n    \"tags\": [\"a\", \"b\"],\n    \"value\": 1.5\n  }},\n"
        )
    }));
    json.push_str("  {}\n]\n");
    // 1 字打って、上流が待ってから解析し直すまで時計を進め、描く。中央値を返す
    let type_one = |cx: &mut VisualTestContext| {
        keys(cx, "i");
        let mut times: Vec<Duration> = (0..ROUNDS)
            .map(|_| {
                let started = Instant::now();
                keys(cx, "a");
                cx.executor().advance_clock(Duration::from_millis(200));
                cx.run_until_parked();
                cx.update(TestWindowExt::render_frame);
                started.elapsed()
            })
            .collect();
        keys(cx, "<esc>");
        times.sort();
        times[ROUNDS / 2]
    };
    let mut report = Vec::new();
    for (name, body) in [("a.md", &markdown), ("a.rs", &rust), ("a.json", &json)] {
        let started = Instant::now();
        let (view, cx) = open(cx, name, body, |_| {});
        let opened = started.elapsed();
        let language = editor_language(&view, cx);
        let plain = type_one(cx);
        let started = Instant::now();
        keys(cx, ":set syntax<enter>");
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
        let colored_in = started.elapsed();
        let highlighted = editor_language(&view, cx);
        let colored = type_one(cx);
        report.push(format!(
            "{name} ({} bytes): open {opened:?}; 1 char without highlighting ({language}) {plain:?}; :set syntax until colored {colored_in:?}; 1 char with highlighting ({highlighted}) {colored:?}",
            body.len()
        ));
    }
    for line in report {
        eprintln!("{line}");
    }
}
