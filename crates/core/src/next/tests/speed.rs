//! 行の多いテキストで、行ごとに流す Ex と置換にかかる時間を測る（手で動かす）。
//!
//! ```sh
//! ./x cargo test --release -p zz-core --lib next::tests::speed -- --ignored --nocapture --test-threads 1
//! ```

use std::time::{Duration, Instant};

use crate::next::harness::Harness;

/// 測るテキストの行数
const LINES: usize = 100_000;

/// `line` を [`LINES`] 行並べたテキスト
fn same(line: &str) -> String {
    format!("{line}\n").repeat(LINES)
}

/// `text` で `:input` を打ち、当てた時間と、そのあとの `u` の時間を出す。`u` で元に戻ることも確かめる
fn measure(text: &str, input: &str) -> (Duration, Duration) {
    let mut vim = Harness::new(&format!("|{text}"));
    vim.keys(&format!(":{input}"));
    let started = Instant::now();
    vim.keys("<CR>");
    let applied = started.elapsed();
    assert_ne!(vim.text(), text, ":{input}");
    let started = Instant::now();
    vim.keys("u");
    let undone = started.elapsed();
    assert_eq!(vim.text(), text, ":{input} のあとの u");
    eprintln!("{LINES} 行の :{input}: {applied:.2?}、そのあとの u: {undone:.2?}");
    (applied, undone)
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn global_normal_delete() {
    measure(&same("x"), "g/x/norm dd");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn normal_on_every_line() {
    measure(&same("a"), "%norm Ax");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn global_delete() {
    measure(&same("x"), "g/x/d");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn substitute_on_every_line() {
    measure(&same("a a"), "%s/a/b/g");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn global_move_to_the_top() {
    let numbered = (0..LINES)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    measure(&numbered, "g/^/m0");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn global_substitute() {
    measure(&same("x"), "g/x/s/x/y/");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn global_move_to_the_end() {
    // 最後の行だけ一致させず、全部を動かしたあとのテキストを前と変える
    let numbered = (1..LINES)
        .map(|line| format!("x{line}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\na\n";
    measure(&numbered, "g/x/m$");
}

/// `text` で `keys` を打ってから `:input` を打ち、当てた時間を出す（テキストを変えないコマンドを測る）
fn measure_moves(text: &str, keys: &str, input: &str) -> Duration {
    let mut vim = Harness::new(&format!("|{text}"));
    vim.keys(keys);
    vim.keys(&format!(":{input}"));
    let started = Instant::now();
    vim.keys("<CR>");
    let applied = started.elapsed();
    assert_eq!(vim.text(), text, ":{input}");
    eprintln!("{LINES} 行の {keys} のあとの :{input}: {applied:.2?}");
    applied
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn search_next_on_every_line() {
    measure_moves(&same("x"), "/x<CR>", "%norm n");
}

#[test]
#[ignore = "時間を測る（リリースビルドで手で動かす）"]
fn search_previous_on_every_line() {
    measure_moves(&same("x"), "/x<CR>", "%norm N");
}
