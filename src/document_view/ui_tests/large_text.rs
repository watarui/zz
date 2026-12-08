//! 開いたときのテキストが大きい（[`LARGE_TEXT_BYTES`] を超える）タブは、折り返さずに開く。
//!
//! 決めるのは Core（`Document`。上限ちょうどの境目と、設定・このタブの切り替えとの優先は Core のテスト）。
//! ここでは、開く・読み直す・セッションから戻すの道がそれを通り、エディタコンポーネントの折り返しが本当に切れている
//! （長い 1 行目が 1 段のまま）ことと、`:set wrap` で入ることを確かめる

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, LARGE_TEXT_BYTES};

use super::super::DocumentView;
use super::{keys, open, open_in, open_restored, text};
use crate::host::memory::MemoryHost;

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

/// 大きいファイルは、設定が折り返す（既定）でも折り返さずに開く。`:set wrap` で折り返す。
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
    keys(cx, ":set wrap<enter>");
    assert!(soft_wraps(&view, cx));
    assert!(first_line_rows(&view, cx) > 1);
}

/// 読み直す（`:e!`）たびに、読んだテキストの大きさで決め直す。大きくなったら折り返しを切り、小さくなったら戻す
#[gpui_kit::test]
fn reading_the_file_again_decides_again(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &long_first_line()));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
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

/// セッションから戻したタブも、戻したテキストの大きさで決める（このタブで切り替えていなければ）
#[gpui_kit::test]
fn a_large_tab_restored_from_the_session_opens_without_wrapping(cx: &mut TestAppContext) {
    let snapshot = Document::untitled().snapshot();
    let (view, cx) = open_restored(cx, snapshot, &large_text(), 0);
    assert!(!soft_wraps(&view, cx));
    assert_eq!(first_line_rows(&view, cx), 1);
}
