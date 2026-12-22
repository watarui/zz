//! 開発のツール。場面を流す動作確認（`shot`）と、重い操作の時間を測る道具（`perf`）。
//!
//! ```sh
//! cargo xtask shot    # scenes/ の場面を zz のプロセスの中で、ウインドウを出さずに流し、絵とログを target/shots/ に出す（shot.rs）
//! cargo xtask perf    # scenes/perf/ の重い操作の場面を流して時間を取り、中央値の表を出す（perf.rs）
//! ```
//!
//! 配布物は flake のパッケージ（`nix build`）が作る。

#![expect(clippy::disallowed_methods, reason = "開発のツール")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[cfg(test)]
mod log_text;
mod perf;
mod shot;

const USAGE: &str = "usage: cargo xtask <shot|perf>";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let task = args.next();
    let args: Vec<String> = args.collect();
    match task.as_deref() {
        Some("shot") => shot(&args),
        Some("perf") => perf(&args),
        _ => {
            eprintln!("xtask: {USAGE}");
            ExitCode::FAILURE
        }
    }
}

/// ウインドウを出さずに zz のプロセスの中で場面を流す。場面が全部通れば成功
fn shot(args: &[String]) -> ExitCode {
    match shot::run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// 重い操作の場面を流して時間を取り、基準と比べる。終了コードは 0 = 戻りなし・1 = 戻りあり・2 = 測れなかった
fn perf(args: &[String]) -> ExitCode {
    match perf::run(args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::from(2)
        }
    }
}

/// リポジトリの根（この crate の 1 つ上）
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
