//! セッションの中身を作る時間（`session.snapshot`）と、セッションから戻す時間（`session.restore`）を測る
//! （落とさない。スパンの表を出すだけ）。
//!
//! 保存していない大きなスクラッチパッドを 3 つ並べ、1 つに打つたびにセッションを書き出す。
//! 直す前と後の値を比べるためのもの。速さを見るので release で動かす:
//!
//! ```sh
//! cargo test --release -p zz measure_session_snapshot -- --ignored --nocapture
//! ```

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::TestAppContext;

use super::{file, input, open_with, session, untitled, wait_for_persist, without_vim};
use crate::host::memory::MemoryHost;

/// 10 MB ほどのテキスト
fn large_text() -> String {
    let line = "the quick brown fox jumps over the lazy dog 0123456789\n";
    line.repeat(10 * 1024 * 1024 / line.len())
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_session_snapshot(cx: &mut TestAppContext) {
    let text = large_text();
    eprintln!("3 untitled tabs of {} bytes", text.len());
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, &text), untitled(2, &text), untitled(3, &text)],
        1,
    );
    let (_workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    wait_for_persist(cx);
    let written = host.sessions().len();
    let started = Instant::now();
    for _ in 0..10 {
        input(cx, "x");
        wait_for_persist(cx);
    }
    eprintln!(
        "10 edits with {} session writes: {:?}",
        host.sessions().len() - written,
        started.elapsed()
    );
    eprintln!("{}", crate::instrument::report());
}

/// セッションから戻す時間（`session.restore`）を測る。10 MB の保存済みのファイル 3 つと、保存していない
/// 10 MB のスクラッチパッド 3 つを並べ、1 つ目を選んでいるセッションから戻す
///
/// ```sh
/// cargo test --release -p zz measure_session_restore -- --ignored --nocapture
/// ```
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_session_restore(cx: &mut TestAppContext) {
    let text = large_text();
    eprintln!("3 files and 3 untitled tabs of {} bytes", text.len());
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/1.txt", &text)
            .with_file("/w/2.txt", &text)
            .with_file("/w/3.txt", &text),
    );
    let session = session(
        vec![
            file(1, "/w/1.txt"),
            file(2, "/w/2.txt"),
            file(3, "/w/3.txt"),
            untitled(4, &text),
            untitled(5, &text),
            untitled(6, &text),
        ],
        1,
    );
    let started = Instant::now();
    let (_workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    cx.run_until_parked();
    eprintln!("restored and drawn: {:?}", started.elapsed());
    eprintln!("{}", crate::instrument::report());
}
