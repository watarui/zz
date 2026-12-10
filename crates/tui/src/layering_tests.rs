//! ターミナル版のモジュールの層（依存の向き）を、ソースを読んで確かめる（Core と GUI の層のテストと同じ読み方:
//! `zz_core::layering`）。
//!
//! 純粋なモジュール（[`PURE`]）は IO も時計も持たない: 外界（ファイル・入出力・ネットワーク・プロセス・スレッド・
//! 環境変数・時計・OS ごとの口・シグナル）と端末・描画のライブラリを名指しせず（[`FORBIDDEN`]。端末のライブラリの
//! うちキーのイベントの型（[`KEY_EVENTS`]）だけはよいが、イベントを待つ・読む口（[`NEVER`]）は使わない）、ファイルを
//! 調べるパスのメソッド（[`FILE_METHODS`]）と標準出力・標準エラーに書くマクロ（[`PRINTING`]）も使わず、`crate::…`
//! （`super::…` で crate の根から指すものも）では純粋なモジュールだけを使う。描くモジュール（[`DRAW`]）も同じだが、
//! 描画のライブラリのうちセルに書く所（[`DRAWING`]）だけは名指ししてよく、この crate では絵（[`PICTURES`]）だけを
//! 使う（端末の出力・アプリの状態には触らず、絵を書き写すだけ）。外界に触るのは Shell のモジュール（[`SHELL`]）と
//! crate の根の `main.rs` で、`main.rs` が使うこの crate のモジュールは Shell のものだけ。
//!
//! `use std::path;` のようにモジュールを取り込んでから `path::absolute` と書いたものは、取り込んだパスにつないで
//! 読む。見るのは製品のコードだけ（`#[cfg(test)]` を付けたテストのコードは除く）。モジュールのファイルは
//! `mod name;` の宣言をたどって集める。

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

/// 純粋なモジュールが名指ししないもの（パスの頭）: ファイル・入出力・ネットワーク・プロセス・スレッド・環境変数・
/// 時計・OS ごとの口・カレントフォルダから見たパス、シグナル、端末と描画のライブラリ
const FORBIDDEN: &[&[&str]] = &[
    &["std", "fs"],
    &["std", "io"],
    &["std", "net"],
    &["std", "process"],
    &["std", "thread"],
    &["std", "env"],
    &["std", "os"],
    &["std", "path", "absolute"],
    &["std", "time", "Instant"],
    &["std", "time", "SystemTime"],
    &["signal_hook"],
    &["crossterm"],
    &["ratatui"],
];

/// 純粋なモジュールが名指ししてよい、端末のライブラリの所: キーのイベントの型（写すだけ）
const KEY_EVENTS: &[&[&str]] = &[&["crossterm", "event"]];

/// 許した所の中でも、どのモジュールも名指ししないもの: イベントを待つ・読む口
const NEVER: &[&[&str]] = &[
    &["crossterm", "event", "poll"],
    &["crossterm", "event", "read"],
    &["crossterm", "event", "EventStream"],
];

/// ファイルを調べるパスのメソッド（`.exists()` のように呼ぶ）
const FILE_METHODS: &[&str] = &[
    "exists",
    "try_exists",
    "metadata",
    "symlink_metadata",
    "canonicalize",
    "read_dir",
    "read_link",
    "is_file",
    "is_dir",
    "is_symlink",
];

/// 標準出力・標準エラーに書くマクロ
const PRINTING: &[&str] = &["print", "println", "eprint", "eprintln", "dbg"];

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

/// `segments` が `head` で始まるか
fn starts_with(segments: &[String], head: &[&str]) -> bool {
    head.len() <= segments.len() && head.iter().zip(segments).all(|(a, b)| a == b)
}

/// コードに書いたパスを、取り込んだモジュールにつないだもの（`use std::path;` のあとの `path::absolute` は
/// `std::path::absolute`）。つなげないものはそのまま
fn resolved_paths(code: &str) -> Vec<(usize, Vec<String>)> {
    let found = paths(code);
    found
        .iter()
        .map(|path| {
            let imported = found.iter().find(|other| {
                other.segments.len() >= 2
                    && other.line != path.line
                    && path.segments.len() >= 2
                    && other
                        .alias
                        .as_ref()
                        .or(other.segments.last())
                        .is_some_and(|local| *local == path.segments[0])
            });
            let segments = match imported {
                Some(imported) => imported
                    .segments
                    .iter()
                    .chain(&path.segments[1..])
                    .cloned()
                    .collect(),
                None => path.segments.clone(),
            };
            (path.line, segments)
        })
        .collect()
}

/// コードのうち、名指ししないものを名指しした所（`行: パス`）。`allowed` の頭で始まるものは除く（[`NEVER`] は除かない）
fn forbidden_paths(code: &str, allowed: &[&[&str]]) -> Vec<String> {
    resolved_paths(code)
        .into_iter()
        .filter(|(_, segments)| {
            let forbidden = FORBIDDEN.iter().any(|head| starts_with(segments, head))
                && !allowed.iter().any(|head| starts_with(segments, head));
            forbidden || NEVER.iter().any(|head| starts_with(segments, head))
        })
        .map(|(line, segments)| format!("{line}: {}", segments.join("::")))
        .collect()
}

/// コードのうち、ファイルを調べるメソッド（[`FILE_METHODS`]）と書くマクロ（[`PRINTING`]）を使った所（`行: 名前`）
fn forbidden_calls(code: &str) -> Vec<String> {
    let line_of = |at: usize| code[..at].matches('\n').count() + 1;
    let mut found = Vec::new();
    for method in FILE_METHODS {
        for (at, _) in code.match_indices(&format!(".{method}(")) {
            found.push((line_of(at), format!(".{method}()")));
        }
    }
    for name in PRINTING {
        let call = format!("{name}!");
        for (at, _) in code.match_indices(&call) {
            let before = code[..at].chars().next_back();
            if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                found.push((line_of(at), call.clone()));
            }
        }
    }
    found.sort();
    found
        .into_iter()
        .map(|(line, name)| format!("{line}: {name}"))
        .collect()
}

/// `super::…` で crate の根から指したモジュール（`行, 名前`）。`depth` はファイルの、crate の根からの深さ
/// （`app.rs` は 0、`app/x.rs` は 1）。自分のモジュールの中を指すものは数えない
fn super_references(code: &str, depth: usize) -> Vec<(usize, String)> {
    paths(code)
        .into_iter()
        .filter_map(|path| {
            let ups = path.segments.iter().take_while(|s| *s == "super").count();
            (ups > depth)
                .then(|| path.segments.get(ups).cloned())
                .flatten()
                .map(|name| (path.line, name))
        })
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
                    .chain(forbidden_calls(&code))
                    .map(|found| format!("{name}:{found}")),
            );
            let depth = file.strip_prefix(src()).map_or(0, |relative| {
                relative.components().count().saturating_sub(1)
            });
            violations.extend(
                crate_references(&code)
                    .into_iter()
                    .chain(super_references(&code, depth))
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
    let (violations, checked) = violations(PURE, KEY_EVENTS, PURE);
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
    // 純粋なモジュールには、キーのイベントの型だけを許す
    assert_eq!(
        forbidden_paths(&code, KEY_EVENTS),
        [
            "2: std::fs",
            "3: crossterm::event::poll",
            "7: std::env::var",
            "8: ratatui::layout::Rect::default",
        ]
    );
    // 描くモジュールには、セルに書く所だけを許す（端末のライブラリは名指ししない）
    assert_eq!(
        forbidden_paths(&code, DRAWING),
        [
            "2: std::fs",
            "3: crossterm::event::KeyEvent",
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

/// 取り込んだモジュールから書いたもの（別名も）・許した所の中の待つ口・ファイルを調べるメソッド・書くマクロ・
/// `super::` で crate の根から指したモジュールも拾う
#[test]
fn the_watch_follows_imports_methods_macros_and_super() {
    let source = r#"
use std::io;
use std::path;
use std::thread as t;
use crossterm::event::{KeyEvent, EventStream};
fn f(p: &std::path::Path) {
    io::stdout();
    path::absolute(p);
    t::spawn(|| {});
    std::os::unix::fs::symlink(p, p);
    signal_hook::flag::register(1, a);
    crossterm::style::Print("x");
    p.exists();
    println!("{}", 1);
    super::host::OsHost;
}
"#;
    let code = without_test_items(&code_only(source));
    assert_eq!(
        forbidden_paths(&code, KEY_EVENTS),
        [
            "2: std::io",
            "4: std::thread",
            "5: crossterm::event::EventStream",
            "7: std::io::stdout",
            "8: std::path::absolute",
            "9: std::thread::spawn",
            "10: std::os::unix::fs::symlink",
            "11: signal_hook::flag::register",
            "12: crossterm::style::Print",
        ]
    );
    assert_eq!(forbidden_calls(&code), ["13: .exists()", "14: println!"]);
    assert_eq!(super_references(&code, 0), [(15, "host".to_owned())]);
    assert_eq!(super_references(&code, 1), []);
}

/// crate の根（`main.rs`）が使うこの crate のモジュールは、Shell のものだけ（状態機械・絵を飛ばして使わない）
#[test]
fn the_crate_root_only_starts_the_shell() {
    let code = production_code(&src().join("main.rs"));
    let declared = declared_modules(&code);
    let used: Vec<(usize, String)> = paths(&code)
        .into_iter()
        .filter_map(|path| {
            let segments = match path.segments.first() {
                Some(head) if head == "crate" => &path.segments[1..],
                _ => &path.segments[..],
            };
            (segments.len() >= 2 && declared.contains(&segments[0]))
                .then(|| (path.line, segments[0].clone()))
        })
        .collect();
    assert!(
        !used.is_empty(),
        "main.rs のモジュールの使い方を拾えていない"
    );
    let outside: Vec<_> = used
        .iter()
        .filter(|(_, module)| !SHELL.contains(&module.as_str()))
        .collect();
    assert!(
        outside.is_empty(),
        "main.rs は Shell のモジュールだけを使う: {outside:?}"
    );
}
