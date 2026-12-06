//! Shell のモジュールの層（依存の向き）を、ソースを読んで確かめる（Core の `layering_tests` と同じ考え方）。
//!
//! 層は下から順に [`LAYERS`] に並べる。どのモジュールも、自分より下の層のモジュールだけを
//! `crate::…` で使ってよい（同じ層のモジュールどうしも使わない）。これで依存に輪ができない。
//! `main.rs` は crate の根なので、どれを使ってもよい（ここでは見ない）。
//!
//! 見るのは製品のコードだけ。テストのコード（`#[cfg(test)]` を付けたモジュール・関数など）は、画面を組み立てるために
//! 上の層（キーの割り当てなど）を使うので見ない。ソースの読み方は Core と同じもの（`zz_core::layering`）。
//! モジュールのファイルは `mod name;` の宣言をたどって集める（テストのモジュールの宣言はたどらない）。

use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::{code_only, crate_references, declared_modules, without_test_items};

/// モジュールの層（下から順）
const LAYERS: &[&[&str]] = &[
    // 土台（ほかのモジュールを使わない）: Action の定義・同梱の資産・訳・ログインシェルの PATH・
    // 開くよう頼まれた URL・フォルダの場所・Rope を読む型・計装
    &[
        "actions",
        "assets",
        "i18n",
        "login_path",
        "open_urls",
        "paths",
        "rope_text",
        "telemetry",
    ],
    // コマンドの表（Action と、タブの画面のキーの文脈の名前だけを使う。タブの画面からも読めるよう、その下に置く）
    &["registry"],
    // 外界の層（ファイル・git・外部コマンド・設定ファイル）・定義の読み込み（言語・テーマ）・ログ・差分の上のバー
    &[
        "config_file",
        "diff_toolbar",
        "file",
        "git",
        "languages",
        "logger",
        "shell_command",
        "theme",
    ],
    // 2 の層を使うもの: AI の外部コマンド・最近使ったファイル・セッション・色分け・AI のバーに埋め込む差分の一覧
    &[
        "ai_process",
        "diff_rows",
        "highlight",
        "recent_file",
        "session",
    ],
    // 外界への入口（Host）
    &["host"],
    // タブ 1 つ分の画面
    &["document_view"],
    // タブの画面を使うもの: 差分のタブ（タブの画面を並べる）
    &["diff_view"],
    // タブの入れ物・コマンドの表から作るもの（キーの割り当て・パレットの項目・メニューバー）
    &["keymap", "menus", "palette", "pane"],
    // パレット（項目を受け取って並べる）
    &["palette_view"],
    // ウインドウ
    &["workspace"],
];

fn layer_of(module: &str) -> Option<usize> {
    LAYERS.iter().position(|layer| layer.contains(&module))
}

/// テストのコードを除いたコード
fn production_code(file: &Path) -> String {
    without_test_items(&code_only(&fs::read_to_string(file).unwrap()))
}

/// 子のモジュールのファイルを置くフォルダ（`a.rs` なら `a/`、`a/mod.rs` なら `a/`）
fn children_dir(file: &Path) -> PathBuf {
    let parent = file.parent().unwrap_or(Path::new(""));
    match file.file_stem().and_then(|stem| stem.to_str()) {
        Some("mod" | "main") | None => parent.to_path_buf(),
        Some(stem) => parent.join(stem),
    }
}

/// モジュールの製品のファイル（`name.rs` と、そこから `mod` の宣言でたどれるもの。テストのモジュールは除く）
fn files_of(src: &Path, module: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![src.join(format!("{module}.rs"))];
    while let Some(file) = pending.pop() {
        let dir = children_dir(&file);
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
    files.sort();
    files
}

/// `main.rs` で宣言した製品のモジュール（テストのモジュールは除く）
fn production_modules(src: &Path) -> Vec<String> {
    let mut modules = declared_modules(&production_code(&src.join("main.rs")));
    modules.sort();
    modules
}

#[test]
fn every_module_has_exactly_one_layer() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut layered: Vec<String> = LAYERS
        .iter()
        .flat_map(|layer| layer.iter().map(|&module| module.to_string()))
        .collect();
    layered.sort();
    assert_eq!(
        layered,
        production_modules(&src),
        "main.rs のモジュールを LAYERS のどこか 1 か所に置く（テストのモジュールは置かない）"
    );
}

#[test]
fn modules_use_only_lower_layers() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut violations = Vec::new();
    let mut checked = 0;
    let mut files = 0;
    for (own, layer) in LAYERS.iter().enumerate() {
        for &module in *layer {
            for file in files_of(&src, module) {
                files += 1;
                for (line, used) in crate_references(&production_code(&file)) {
                    checked += 1;
                    if used == module || layer_of(&used).is_some_and(|layer| layer < own) {
                        continue;
                    }
                    let file = file.strip_prefix(&src).unwrap_or(&file).display();
                    violations.push(format!("{file}:{line}: {module} → {used}"));
                }
            }
        }
    }
    assert!(
        files > 80,
        "モジュールのファイルをたどれていない（{files} 個）"
    );
    assert!(checked > 200, "参照を拾えていない（{checked} 件）");
    assert!(
        violations.is_empty(),
        "下の層のモジュールだけを使う（層は LAYERS）:\n{}",
        violations.join("\n")
    );
}

/// 宣言をたどると、テストのモジュール（`ui_tests` など）のファイルは入らず、入れ子のモジュールは入る
#[test]
fn module_files_follow_declarations_but_not_tests() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files: Vec<String> = files_of(&src, "document_view")
        .iter()
        .map(|file| file.strip_prefix(&src).unwrap().display().to_string())
        .collect();
    assert!(files.contains(&"document_view/grid/render.rs".to_string()));
    assert!(
        files.iter().all(|file| !file.contains("ui_tests")),
        "{files:?}"
    );
}
