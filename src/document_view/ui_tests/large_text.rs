//! 開いたときのテキストが大きい（[`LARGE_TEXT_BYTES`] を超える）タブは、折り返さずに開く。
//!
//! 決めるのは Core（`Document`。上限ちょうどの境目と、設定・このタブの切り替えとの優先は Core のテスト）。
//! ここでは、開く・読み直す・セッションから戻すの道がそれを通り、エディタコンポーネントの折り返しが本当に切れている
//! （長い 1 行目が 1 段のまま）ことと、`:set wrap` で入ることを確かめる。
//!
//! あとから折り返しを入れるときは、先に知らせを出し、折り返しは知らせを描いたあと（次の次のフレームの頭）で入れる。
//! テストのウインドウは自分ではフレームを進めないので、[`next_frame`] で 1 フレームずつ（`settle_frames` で
//! 仕事がなくなるまで）進めて確かめる

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, LARGE_TEXT_BYTES};

use super::super::DocumentView;
use super::{keys, message, open, open_in, open_restored, text};
use crate::actions::ToggleSoftWrap;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, settle_frames};

/// 大きいテキストに折り返しを入れる前の知らせ（英語の文）
const SLOW_SOFT_WRAP: &str = "Large text: wrapping lines may take a while";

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
    assert_eq!(message(&view, cx).0, "", "開いたときは知らせない");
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

/// 待っている間に読み直したら（`:e!`）、読み直したテキストで決め直す。大きいままなら、知らせを出し直して
/// 読み直したテキストを折り返す（`:e!` のキーで知らせは一度消える）。普通の大きさになったら、その場で折り返す
#[gpui_kit::test]
fn reading_the_file_again_while_waiting_decides_with_the_new_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &large_text()));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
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

/// 読み直して大きくなるときは、置き換える前に折り返しを切る（折り返したまま置き換えると、エディタコンポーネントは
/// 新しい全文をその場で折り返す）。置き換えたあとの見た目は切る順によらないので、置き換えた直後に折り返していたかを
/// 見る。小さいまま読み直すときは折り返したまま置き換え、小さくなるときは置き換えたあとで折り返す
#[gpui_kit::test]
fn the_soft_wrap_is_cut_before_a_large_text_replaces_the_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &long_first_line()));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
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
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &long_first_line()));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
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
