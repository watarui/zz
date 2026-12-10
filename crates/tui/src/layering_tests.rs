//! ターミナル版のモジュールの層（依存の向き）を、ソースを読んで確かめる（Core と GUI の層のテストと同じ読み方:
//! `zz_core::layering`）。
//!
//! 純粋なモジュール（[`PURE`]）は IO も時計も持たない: 外界（ファイル・プロセス・環境変数・時計）と端末の入出力・
//! 描画のライブラリを名指しせず（[`FORBIDDEN`]）、`crate::…` では純粋なモジュールだけを使う。描くモジュール
//! （[`DRAW`]）も同じだが、描画のライブラリのうちセルに書く所（[`DRAWING`]）だけは名指ししてよく、`crate::…` では
//! 絵（[`PICTURES`]）だけを使う（端末の出力・アプリの状態には触らず、絵を書き写すだけ）。外界に触るのは Shell の
//! モジュール（[`SHELL`]）と、crate の根の `main.rs`（ここでは見ない）。
//!
//! 見るのは製品のコードだけ（`#[cfg(test)]` を付けたテストのコードは除く）。モジュールのファイルは `mod name;` の
//! 宣言をたどって集める。

use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::{code_only, crate_references, declared_modules, paths, without_test_items};

/// 純粋なモジュール（IO も時計も持たない）
const PURE: &[&str] = &["app", "keys", "picture", "rope"];

/// 描くモジュール（純粋なモジュールの作った絵を、描画のライブラリのセルに書き写す）
const DRAW: &[&str] = &["widgets"];

/// 描くモジュールが使ってよい、この crate のモジュール（状態機械は読まない）
const PICTURES: &[&str] = &["picture"];

/// 外界に触るモジュール（Shell）
const SHELL: &[&str] = &["host", "shell", "terminal"];

/// 描くモジュールだけが名指ししてよい、描画のライブラリの所（パスの頭）: セル・領域・見た目・描く部品の型
const DRAWING: &[&[&str]] = &[
    &["ratatui", "buffer"],
    &["ratatui", "layout"],
    &["ratatui", "style"],
    &["ratatui", "widgets"],
];

/// 純粋なモジュールが名指ししないもの（パスの頭）: ファイル・プロセス・環境変数・時計、端末の入出力、描画
const FORBIDDEN: &[&[&str]] = &[
    &["std", "fs"],
    &["std", "process"],
    &["std", "env"],
    &["std", "time", "Instant"],
    &["std", "time", "SystemTime"],
    &["crossterm", "terminal"],
    &["crossterm", "execute"],
    &["crossterm", "queue"],
    &["crossterm", "cursor"],
    &["crossterm", "event", "poll"],
    &["crossterm", "event", "read"],
    &["ratatui"],
];

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// テストのコードを除いたコード
fn production_code(file: &Path) -> String {
    without_test_items(&code_only(&fs::read_to_string(file).unwrap()))
}

/// モジュールの製品のファイル（`name.rs` と、そこから `mod` の宣言でたどれるもの。テストのモジュールは除く）
fn files_of(module: &str) -> Vec<PathBuf> {
    let src = src();
    let mut files = Vec::new();
    let mut pending = vec![src.join(format!("{module}.rs"))];
    while let Some(file) = pending.pop() {
        let dir = file.with_extension("");
        for child in declared_modules(&production_code(&file)) {
            let flat = dir.join(format!("{child}.rs"));
            pending.push(if flat.is_file() {
                flat
            } else {
                dir.join(&child).join("mod.rs")
            });
        }
        files.push(file);
    }
    files
}

/// コードのうち、名指ししないものを名指しした所（`行: パス`）。`allowed` の頭で始まるものは除く
fn forbidden_paths(code: &str, allowed: &[&[&str]]) -> Vec<String> {
    let starts_with = |segments: &[String], head: &[&str]| {
        head.len() <= segments.len() && head.iter().zip(segments).all(|(a, b)| a == b)
    };
    paths(code)
        .into_iter()
        .filter(|path| {
            FORBIDDEN
                .iter()
                .any(|head| starts_with(&path.segments, head))
                && !allowed.iter().any(|head| starts_with(&path.segments, head))
        })
        .map(|path| format!("{}: {}", path.line, path.segments.join("::")))
        .collect()
}

/// モジュールたちが、`allowed` のほかの名指ししないものを名指しせず、`crate::…` では `uses` のモジュールだけを
/// 使うか。破った所と、見たパスの数
fn violations(modules: &[&str], allowed: &[&[&str]], uses: &[&str]) -> (Vec<String>, usize) {
    let mut violations = Vec::new();
    let mut checked = 0;
    for &module in modules {
        for file in files_of(module) {
            let code = production_code(&file);
            let name = file
                .strip_prefix(src())
                .unwrap_or(&file)
                .display()
                .to_string();
            checked += paths(&code).len();
            violations.extend(
                forbidden_paths(&code, allowed)
                    .into_iter()
                    .map(|found| format!("{name}:{found}")),
            );
            violations.extend(
                crate_references(&code)
                    .into_iter()
                    .filter(|(_, used)| !uses.contains(&used.as_str()))
                    .map(|(line, used)| format!("{name}:{line}: {module} → {used}")),
            );
        }
    }
    (violations, checked)
}

#[test]
fn every_module_is_in_one_layer() {
    let mut declared = declared_modules(&production_code(&src().join("main.rs")));
    declared.sort();
    let mut layered: Vec<String> = PURE
        .iter()
        .chain(DRAW)
        .chain(SHELL)
        .map(|&module| module.to_string())
        .collect();
    layered.sort();
    assert_eq!(
        declared, layered,
        "main.rs のモジュールを PURE・DRAW・SHELL のどれか 1 か所に置く（テストのモジュールは置かない）"
    );
}

#[test]
fn pure_modules_do_not_reach_the_outside() {
    let (violations, checked) = violations(PURE, &[], PURE);
    assert!(checked > 10, "パスを拾えていない（{checked} 件）");
    assert!(
        violations.is_empty(),
        "純粋なモジュールは外界・端末・描画を名指しせず、純粋なモジュールだけを使う:\n{}",
        violations.join("\n")
    );
}

#[test]
fn drawing_modules_only_copy_pictures_into_cells() {
    let (violations, checked) = violations(DRAW, DRAWING, PICTURES);
    assert!(checked > 3, "パスを拾えていない（{checked} 件）");
    assert!(
        violations.is_empty(),
        "描くモジュールは描画のライブラリのセルに書く所だけを名指しし、絵だけを使う:\n{}",
        violations.join("\n")
    );
}

/// 名指しの見張りは、まとめて書いたもの・式の中のものも拾い、コメント・文字列・テストのコードは拾わない
#[test]
fn the_watch_finds_outside_names_only_in_production_code() {
    let source = r#"
use std::{fs, path::Path};
use crossterm::event::{KeyEvent, poll};
// std::process::exit(1)
fn size() -> u16 {
    let _ = "ratatui::Frame";
    std::env::var("A").ok();
    ratatui::layout::Rect::default().width
}
#[cfg(test)]
mod tests {
    use std::time::Instant;
}
"#;
    let code = without_test_items(&code_only(source));
    assert_eq!(
        forbidden_paths(&code, &[]),
        [
            "2: std::fs",
            "3: crossterm::event::poll",
            "7: std::env::var",
            "8: ratatui::layout::Rect::default",
        ]
    );
    // 描くモジュールには、セルに書く所だけを許す
    assert_eq!(
        forbidden_paths(&code, DRAWING),
        [
            "2: std::fs",
            "3: crossterm::event::poll",
            "7: std::env::var"
        ]
    );
    let terminal = "fn f() { ratatui::Terminal::new(b); ratatui::buffer::Buffer::empty(a); }";
    assert_eq!(
        forbidden_paths(&code_only(terminal), DRAWING),
        ["1: ratatui::Terminal::new"]
    );
}
