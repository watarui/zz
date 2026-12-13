//! モジュールの層（依存の向き）を、ソースを読んで確かめる。
//!
//! 層は下から順に [`LAYERS`] に並べる。どのモジュールも、自分より下の層のモジュールだけを
//! `crate::…` で使ってよい（同じ層のモジュールどうしも使わない）。これで依存に輪ができない。
//!
//! 見るのはコードだけ（ソースの読み方は [`crate::layering`]。Shell の層のテストも同じものを使う）。
//! `super` で crate の根まで上がって隣のモジュールを使う書き方はしない（ほかのモジュールは `crate::` で書く）ので見ない。

use std::fs;
use std::path::{Path, PathBuf};

use crate::layering::{code_only, crate_references, declared_modules};

/// モジュールの層（下から順）
const LAYERS: &[&[&str]] = &[
    // 利用者の文字を包む型（ほかのモジュールを使わない。Event と Effect の欄に使うので、どの層からも使えるよう一番下に置く）
    &["user_text"],
    // 土台（利用者の文字の型だけを使う）。`mode` はステータスバーに出すモード（外からは `vim::ModeKind`）、
    // `key` は Vim と表が共に使うキーの語彙、`real_path` はリンクを解いたパスの組み立て、`json_outline` は
    // 案内バーが使う JSON の値の範囲の表
    &[
        "text",
        "encoding",
        "i18n",
        "mode",
        "jsonc",
        "json_outline",
        "metrics",
        "env_path",
        "key",
        "real_path",
    ],
    // アプリの操作の識別子（`key` と `i18n` だけを使う）・確かめの問いのボタンの役割とキー（`text!` の目印だけを使う）
    &["command", "prompt"],
    // 設定の解析・パターン（`pattern`）・git の読み方・コマンドラインの引数の読み方・固定長のレコード（`records`。
    // テキストと文字コードだけを使う。言語の定義（`syntax`）が `[records]` を読んでこの形にする）
    &["config", "pattern", "git", "cli", "records"],
    // テキストの変換（置き換え・差分・外部コマンドの出力の当て方）・表示の計算（設定を読む）
    &["transform", "layout"],
    // CSV / TSV の索引（`pattern` と変換を使う）
    &["sheet"],
    // 言語の定義と色分け（CSV / TSV の区切りは表と同じものを使う）
    &["syntax"],
    // Vim の状態機械
    &["vim"],
    // 機能ごとの状態機械
    &["app"],
];

/// crate の根に置いた、モジュールをまたぐテストと、層のテストの道具（層には入れない。どのモジュールからも使わない）
const CRATE_TESTS: &[&str] = &[
    "robustness_tests",
    "layering_tests",
    "layering",
    "user_text_fields_tests",
];

/// モジュールのソース（`name.rs` と `name/` の下の `.rs` すべて）
fn files_of(src: &Path, module: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }
    let mut files = Vec::new();
    let file = src.join(format!("{module}.rs"));
    if file.is_file() {
        files.push(file);
    }
    let dir = src.join(module);
    if dir.is_dir() {
        walk(&dir, &mut files);
    }
    files
}

fn layer_of(module: &str) -> Option<usize> {
    LAYERS.iter().position(|layer| layer.contains(&module))
}

#[test]
fn every_module_has_exactly_one_layer() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut declared: Vec<String> =
        declared_modules(&fs::read_to_string(src.join("lib.rs")).unwrap())
            .into_iter()
            .filter(|module| !CRATE_TESTS.contains(&module.as_str()))
            .collect();
    declared.sort();
    let mut layered: Vec<String> = LAYERS
        .iter()
        .flat_map(|layer| layer.iter().map(|&module| module.to_string()))
        .collect();
    layered.sort();
    assert_eq!(
        layered, declared,
        "lib.rs のモジュールを LAYERS のどこか 1 か所に置く"
    );
}

#[test]
fn modules_use_only_lower_layers() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut violations = Vec::new();
    let mut checked = 0;
    for (own, layer) in LAYERS.iter().enumerate() {
        for &module in *layer {
            for file in files_of(&src, module) {
                let code = code_only(&fs::read_to_string(&file).unwrap());
                for (line, used) in crate_references(&code) {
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
    assert!(checked > 100, "参照を拾えていない（{checked} 件）");
    assert!(
        violations.is_empty(),
        "下の層のモジュールだけを使う（層は LAYERS）:\n{}",
        violations.join("\n")
    );
}
