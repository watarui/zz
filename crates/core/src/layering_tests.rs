//! モジュールの層（依存の向き）を、ソースを読んで確かめる。
//!
//! 層は下から順に [`LAYERS`] に並べる。どのモジュールも、自分より下の層のモジュールだけを
//! `crate::…` で使ってよい（同じ層のモジュールどうしも使わない）。これで依存に輪ができない。
//!
//! 見るのはコードだけ。コメント（doc コメントのリンクを含む）と文字列は、上の層の名前が出てきても
//! コードの依存にはならないので除く。`super` で crate の根まで上がって隣のモジュールを使う書き方はしない
//! （ほかのモジュールは `crate::` で書く）ので見ない。依存を増やさないよう、構文の解析は自前の小さなものにした。

use std::fs;
use std::path::{Path, PathBuf};

/// モジュールの層（下から順）
const LAYERS: &[&[&str]] = &[
    // 土台（ほかのモジュールを使わない）。`mode` はステータスバーに出すモード（外からは `vim::ModeKind`）、
    // `key` は Vim と表が共に使うキーの語彙
    &[
        "text", "encoding", "i18n", "mode", "jsonc", "metrics", "env_path", "key",
    ],
    // 設定の解析・検索・git の読み方・コマンドラインの引数の読み方
    &["config", "search", "git", "cli"],
    // テキストの変換（AI の結果の当て方・差分）・表示の計算（設定を読む）
    &["transform", "layout"],
    // CSV / TSV の索引（検索と変換を使う）
    &["sheet"],
    // 言語の定義と色分け（CSV / TSV の区切りは表と同じものを使う）
    &["syntax"],
    // Vim の状態機械
    &["vim"],
    // 機能ごとの状態機械
    &["app"],
];

/// crate の根に置いた、モジュールをまたぐテスト（層には入れない。どのモジュールからも使わない）
const CRATE_TESTS: &[&str] = &["robustness_tests", "layering_tests"];

fn is_identifier(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// コメントと文字列・文字のリテラルを空白にしたもの（改行は残すので、行番号は元のまま）
fn code_only(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let at = |index: usize| chars.get(index).copied();
    let mut code = String::with_capacity(source.len());
    let blank = |code: &mut String, from: usize, to: usize| {
        for &c in &chars[from..to.min(chars.len())] {
            code.push(if c == '\n' { '\n' } else { ' ' });
        }
    };
    let mut index = 0;
    while let Some(c) = at(index) {
        let previous = index.checked_sub(1).and_then(at);
        let start = index;
        if c == '/' && at(index + 1) == Some('/') {
            while at(index).is_some_and(|c| c != '\n') {
                index += 1;
            }
            blank(&mut code, start, index);
        } else if c == '/' && at(index + 1) == Some('*') {
            // ブロックコメントは入れ子にできる
            let mut depth = 0;
            loop {
                match (at(index), at(index + 1)) {
                    (Some('/'), Some('*')) => {
                        depth += 1;
                        index += 2;
                    }
                    (Some('*'), Some('/')) => {
                        depth -= 1;
                        index += 2;
                        if depth == 0 {
                            break;
                        }
                    }
                    (Some(_), _) => index += 1,
                    (None, _) => break,
                }
            }
            blank(&mut code, start, index);
        } else if c == '"' {
            index += 1;
            while let Some(c) = at(index) {
                index += if c == '\\' { 2 } else { 1 };
                if c == '"' {
                    break;
                }
            }
            blank(&mut code, start, index);
        } else if c == 'r'
            && !previous.is_some_and(|p| is_identifier(p) && p != 'b')
            && raw_string_hashes(&chars, index + 1).is_some()
        {
            // r"…" r#"…"#（b のあとも）。r#type のような識別子は `"` が続かないので当たらない
            let hashes = raw_string_hashes(&chars, index + 1).unwrap_or(0);
            index += 2 + hashes;
            while at(index).is_some() {
                let closes = at(index) == Some('"')
                    && (1..=hashes).all(|offset| at(index + offset) == Some('#'));
                index += 1;
                if closes {
                    index += hashes;
                    break;
                }
            }
            blank(&mut code, start, index);
        } else if c == '\'' && at(index + 1) == Some('\\') {
            // '\n' '\'' '\u{…}'
            index += 3;
            while at(index).is_some_and(|c| c != '\'') {
                index += 1;
            }
            index += 1;
            blank(&mut code, start, index);
        } else if c == '\'' && at(index + 2) == Some('\'') {
            index += 3;
            blank(&mut code, start, index);
        } else {
            // ライフタイム（'a）もそのまま
            code.push(c);
            index += 1;
        }
    }
    code
}

/// `from` から `#` が並び、そのあとに `"` が来れば `#` の数
fn raw_string_hashes(chars: &[char], from: usize) -> Option<usize> {
    let hashes = chars.get(from..)?.iter().take_while(|&&c| c == '#').count();
    (chars.get(from + hashes) == Some(&'"')).then_some(hashes)
}

/// `crate::` のあとの最初の名前（使っている crate の根のモジュール）と、その行番号。
/// `crate::{a::X, b}` はまとめて書いた名前をすべて。`crate::message!` のようなマクロは除く
/// （crate の根に出したマクロは土台の `i18n` のもの）
fn crate_references(code: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (at, _) in code.match_indices("crate::") {
        if code[..at].chars().next_back().is_some_and(is_identifier) {
            continue;
        }
        let line = code[..at].matches('\n').count() + 1;
        let rest = code[at + "crate::".len()..].trim_start();
        if let Some(group) = rest.strip_prefix('{') {
            found.extend(
                group_heads(group)
                    .into_iter()
                    .map(|name| (line, name.to_string())),
            );
        } else {
            let name: String = rest.chars().take_while(|&c| is_identifier(c)).collect();
            let is_macro = rest[name.len()..].trim_start().starts_with('!');
            if !name.is_empty() && !is_macro {
                found.push((line, name));
            }
        }
    }
    found
}

/// `{` のあと、対応する `}` までにまとめて書いた項目の、それぞれ最初の名前（`self` は除く）
fn group_heads(group: &str) -> Vec<&str> {
    let mut heads = Vec::new();
    let mut depth = 1;
    let mut item_start = Some(0);
    for (at, c) in group.char_indices() {
        if let Some(start) = item_start.take() {
            let item = group[start..].trim_start();
            let head = &item[..item.find(|c| !is_identifier(c)).unwrap_or(item.len())];
            if !head.is_empty() && head != "self" {
                heads.push(head);
            }
        }
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => break,
            '}' => depth -= 1,
            ',' if depth == 1 => item_start = Some(at + 1),
            _ => {}
        }
    }
    heads
}

/// `lib.rs` で宣言したモジュールの名前
fn declared_modules(lib: &str) -> Vec<String> {
    code_only(lib)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().skip_while(|&word| word != "mod");
            words.next()?;
            Some(words.next()?.strip_suffix(';')?.to_string())
        })
        .collect()
}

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

#[test]
fn reads_crate_paths_from_code_only() {
    let source = r##"
use crate::{a::X, b::{Y, Z}, self, c};
use crate::d;
// use crate::comment;
/// [`crate::doc`]
/* use crate::block; /* nested */ crate::still_block; */
let s = "crate::string"; let r = r#"crate::raw " still"#;
let q = '"'; let e = '\''; fn f<'a>(x: &'a str) {}
crate::message!("x"); zz_crate::not_ours; $crate::e::f();
"##;
    let names: Vec<(usize, String)> = crate_references(&code_only(source));
    assert_eq!(
        names,
        [(2, "a"), (2, "b"), (2, "c"), (3, "d"), (9, "e")]
            .map(|(line, name)| (line, name.to_string()))
    );
}

#[test]
fn reads_declared_modules() {
    let lib = "//! doc mod x;\npub mod a;\nmod b;\n#[cfg(test)]\nmod c;\npub(crate) mod d;\n";
    assert_eq!(declared_modules(lib), ["a", "b", "c", "d"]);
}
