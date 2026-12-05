//! セッションの中身を作る時間（`session.snapshot`）を測る（落とさない。スパンの表を出すだけ）。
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

use super::{input, open_with, scratch, session, wait_for_persist, without_vim};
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
    eprintln!("3 scratchpads of {} bytes", text.len());
    let host = Arc::new(MemoryHost::default());
    let saved = session(
        vec![scratch(1, &text), scratch(2, &text), scratch(3, &text)],
        1,
    );
    let (_workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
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
    eprintln!("{}", crate::telemetry::report());
}
