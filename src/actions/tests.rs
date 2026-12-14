//! 宣言した Action（名前空間 `zz`）が、コマンドの表（[`crate::registry`]）に行を持ち、受け口（`on_action` などで
//! 受ける所）を持つことを確かめる。
//!
//! どちらも、ないのが正しい Action は理由つきの許しの表（[`WITHOUT_ROW`]・[`WITHOUT_LISTENER`]）に載せる。
//! 許しの表に載っているのに、行や受け口がある・宣言がない（許しの行が要らなくなった）ときも落ちる。
//!
//! 型で分かることは型に任せる: 宣言した Action は GPUI が集めた一覧（`actions!` と `#[derive(Action)]` のどちらも
//! 入る）から、表の Action は表の行の値（`impl Action`）から、名前で引く。型で見えないのは受け口だけなので、そこだけ
//! ソースを読む（読み方は層のテストと同じ `zz_core::layering`。コメントと文字列と、テストのコードは見ない）。
//! 受け口として数えるのは、製品のコードで Action の型の名前を次のように書いた所:
//!
//! - 引数の型 `_: &Save`（`on_action(cx.listener(|this, _: &Save, ..| ..))` と、`on_action(cx.listener(Self::save))`
//!   で渡すメソッドの引数）
//! - 受け口を作る関数（型引数に `Action` を書き、中で `on_action` か `capture_action` を呼ぶ関数）の
//!   型引数 `on::<OpenSort>(..)`
//! - 受け口を作るマクロ（中で `on_action` か `capture_action` を呼ぶ `macro_rules!`）に渡した名前
//!   `select_tab_actions!(root, cx, [SelectTab1 => 0])`
//!
//! 引数の型と渡したメソッドは、受け口を付ける呼び出し（`on_action` `capture_action`）の引数の中だけを
//! 見る。受け口のメソッドを渡す所（`.on_action(cx.listener(Self::save))`）を消すと、メソッドが残っていても数えない。
//! 表の行の Action のうち上流のもの（`Undo` `Copy` など。
//! 名前空間が [`NAMESPACE`] でないもの）は、受け口が上流のコンポーネントにあるので見ない。テストのコードで Action を宣言する
//! ときは、名前空間を `zz` にしない。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::{code_only, declared_modules, without_test_items};

use crate::registry;

/// 列ごとの並べ替え（値で増える項目）が表に行を持たないわけ
const SORT_BY_VALUE: &str = "列ごとの並べ替えは、パレットと表のセルの右クリックメニューに、値の一覧（`sort_items`）から並べる";

/// コマンドの表に行がなくてよい Action と、そのわけ
const WITHOUT_ROW: &[(&str, &str)] = &[
    ("SortAscending", SORT_BY_VALUE),
    ("SortDescending", SORT_BY_VALUE),
    ("SortAToZ", SORT_BY_VALUE),
    ("SortZToA", SORT_BY_VALUE),
    ("SortSmallestFirst", SORT_BY_VALUE),
    ("SortLargestFirst", SORT_BY_VALUE),
    ("SortOldestFirst", SORT_BY_VALUE),
    ("SortNewestFirst", SORT_BY_VALUE),
    ("SortShortestFirst", SORT_BY_VALUE),
    ("SortLongestFirst", SORT_BY_VALUE),
    (
        "ChooseTabStyle",
        "スタイルを値に持つ。タブの右クリックメニューの入れ子のメニューに、スタイルごとに作る",
    ),
    (
        "OpenRecent",
        "パスを値に持つ。メニューバーの最近使ったファイルに、ファイルごとに作る",
    ),
    (
        "OpenDiffHere",
        "押した印の行を値に持つ。変更箇所の印の右クリックメニューに、押すたびに作る",
    ),
    (
        "RevertChangeHere",
        "押した印の行を値に持つ。変更箇所の印の右クリックメニューに、押すたびに作る（パレットからは、カーソルの行の `RevertChange`）",
    ),
];

/// 受け口がなくてよい Action と、そのわけ（今はない。送るだけで上流のコンポーネントが受ける Action などを
/// 宣言したら、ここにわけを書く）
const WITHOUT_LISTENER: &[(&str, &str)] = &[];

/// zz の Action の名前の頭（`zz::Save`。`actions!` の名前空間）。ほかの名前空間の Action（元に戻す・コピー・
/// 一覧の上下・入力欄のキーなど）は上流のコンポーネントのもので、受け口も上流にある
const NAMESPACE: &str = "zz::";

/// 宣言した zz の Action の名前（名前空間を除く）
fn declared() -> BTreeSet<&'static str> {
    gpui_kit::generate_list_of_all_registered_actions()
        .filter_map(|action| action.name.strip_prefix(NAMESPACE))
        .collect()
}

/// 許しの表の名前（同じ名前を 2 行に書いていない）
fn allowed(table: &[(&'static str, &str)]) -> BTreeSet<&'static str> {
    let names: BTreeSet<&str> = table.iter().map(|&(name, _)| name).collect();
    assert_eq!(names.len(), table.len(), "許しの表に同じ名前が 2 行ある");
    assert!(
        table.iter().all(|(_, reason)| !reason.trim().is_empty()),
        "許しの表の行にはわけを書く"
    );
    names
}

/// `missing`（行や受け口のない Action）が、許しの表 `allowed` とちょうど同じでなければ、食い違いの文
fn mismatches(
    missing: &BTreeSet<&str>,
    allowed: &BTreeSet<&str>,
    what: &str,
    table: &str,
) -> Vec<String> {
    let unexpected = missing
        .difference(allowed)
        .map(|name| format!("{what}がない（足すか、{table} にわけを書く）: {name}"));
    let stale = allowed
        .difference(missing)
        .map(|name| format!("{table} の行が要らない（{what}がある・宣言がない）: {name}"));
    unexpected.chain(stale).collect()
}

/// 宣言した Action は、表に行を持つか、表の外で作るわけ（[`WITHOUT_ROW`]）がある
#[test]
fn every_declared_action_has_a_row_or_a_reason() {
    let declared = declared();
    // `actions!` の 2 か所（ウインドウ・タブの画面と、列ごとの並べ替え）と `#[derive(Action)]` を拾えている
    for name in ["Save", "OpenFind", "SortAscending", "ChooseTabStyle"] {
        assert!(declared.contains(name), "宣言を拾えていない: {name}");
    }
    let rows: BTreeSet<&str> = registry::commands()
        .iter()
        .filter_map(|command| command.action.name().strip_prefix(NAMESPACE))
        .collect();
    let without_row: BTreeSet<&str> = declared.difference(&rows).copied().collect();
    let problems = mismatches(
        &without_row,
        &allowed(WITHOUT_ROW),
        "コマンドの表の行",
        "WITHOUT_ROW",
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// 宣言した Action は、製品のコードに受け口を持つか、持たないわけ（[`WITHOUT_LISTENER`]）がある
#[test]
fn every_declared_action_has_a_listener_or_a_reason() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = production_files(&src);
    assert!(
        files.len() > 100,
        "ソースをたどれていない（{} 個）",
        files.len()
    );
    let codes: Vec<String> = files.iter().map(|file| production_code(file)).collect();
    let listened = listeners(&codes);
    let without_listener: BTreeSet<&str> = declared()
        .into_iter()
        .filter(|name| !listened.contains(*name))
        .collect();
    let problems = mismatches(
        &without_listener,
        &allowed(WITHOUT_LISTENER),
        "受け口",
        "WITHOUT_LISTENER",
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// MARK: ソースを読む

/// テストのコード・コメント・文字列を除いたコード
fn production_code(file: &Path) -> String {
    without_test_items(&code_only(&fs::read_to_string(file).unwrap()))
}

/// 製品のコードのファイル（`main.rs` から `mod name;` の宣言をたどる。テストのモジュールの宣言はたどらない）
fn production_files(src: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![src.join("main.rs")];
    while let Some(file) = pending.pop() {
        // 子のモジュールのファイルを置くフォルダ（`main.rs` と `mod.rs` は同じフォルダ、`a.rs` は `a/`）
        let parent = file.parent().unwrap_or(src).to_path_buf();
        let dir = match file.file_stem().and_then(|stem| stem.to_str()) {
            Some("main" | "mod") | None => parent,
            Some(stem) => parent.join(stem),
        };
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

/// コードの字句: 識別子（とキーワード・数）、`::`、ほかの記号 1 字。空白は捨てる
fn tokens(code: &str) -> Vec<&str> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = Vec::new();
    let mut rest = code.trim_start();
    while let Some(c) = rest.chars().next() {
        let len = if word(c) {
            rest.find(|c: char| !word(c)).unwrap_or(rest.len())
        } else if rest.starts_with("::") {
            2
        } else {
            c.len_utf8()
        };
        found.push(&rest[..len]);
        rest = rest[len..].trim_start();
    }
    found
}

fn is_identifier(token: &str) -> bool {
    token
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
}

/// `tokens[open]` の括弧（`(` `[` `{` `<`）に対応する閉じ括弧の位置（閉じていなければ末尾）
fn closing(tokens: &[&str], open: usize) -> usize {
    let (opening, closing) = match tokens[open] {
        "(" => ("(", ")"),
        "[" => ("[", "]"),
        "<" => ("<", ">"),
        _ => ("{", "}"),
    };
    let mut depth = 0usize;
    for (at, &token) in tokens.iter().enumerate().skip(open) {
        if token == opening {
            depth += 1;
        } else if token == closing {
            if depth <= 1 {
                return at;
            }
            depth -= 1;
        }
    }
    tokens.len()
}

/// 中で受け口を作るか（`on_action` か `capture_action` を呼ぶ）
fn makes_listeners(body: &[&str]) -> bool {
    body.iter().any(|&token| is_listener_call(token))
}

/// `tokens[at]` の名前の前のパス（`actions::` `crate::actions::`）を飛ばした位置
fn path_start(tokens: &[&str], mut at: usize) -> usize {
    while at >= 2 && tokens[at - 1] == "::" && is_identifier(tokens[at - 2]) {
        at -= 2;
    }
    at
}

/// 受け口を付ける呼び出しの名前か（`on_action` `capture_action`）
fn is_listener_call(call: &str) -> bool {
    matches!(call, "on_action" | "capture_action")
}

/// `fn` の型引数・引数・本体の位置（[`fn_parts`]）。どれも開き括弧と閉じ括弧の位置
struct FnParts {
    /// 型引数（`<` から `>` まで。なければ `None`）
    generics: Option<(usize, usize)>,
    /// 引数（`(` から `)` まで）
    parameters: (usize, usize),
    /// 本体（`{` から `}` まで。宣言だけなら `None`）
    body: Option<(usize, usize)>,
}

/// `tokens[at]` の `fn` の型引数・引数・本体の位置
fn fn_parts(tokens: &[&str], at: usize) -> Option<FnParts> {
    let generics = (tokens.get(at + 2) == Some(&"<")).then(|| (at + 2, closing(tokens, at + 2)));
    let from = generics.map_or(at + 2, |(_, end)| end);
    let open = from + tokens.get(from..)?.iter().position(|&token| token == "(")?;
    let close = closing(tokens, open);
    let body = tokens
        .get(close..)?
        .iter()
        .position(|&token| token == "{" || token == ";")
        .map(|offset| close + offset)
        .filter(|&start| tokens[start] == "{")
        .map(|start| (start, closing(tokens, start)));
    Some(FnParts {
        generics,
        parameters: (open, close),
        body,
    })
}

/// `tokens[from..to]` の中で、引数の型に書いた名前（`_: &Save` の `Save`。パスの終わりの名前）
fn parameter_types<'a>(tokens: &[&'a str], from: usize, to: usize) -> Vec<&'a str> {
    (from..to.min(tokens.len()))
        .filter(|&at| is_identifier(tokens[at]) && tokens.get(at + 1) != Some(&"::"))
        .filter(|&at| {
            let start = path_start(tokens, at);
            start >= 2 && tokens[start - 1] == "&" && tokens[start - 2] == ":"
        })
        .map(|at| tokens[at])
        .collect()
}

/// コード（ファイルごと）で、受け口に書いた Action の名前。見るのは、受け口を付ける呼び出し（[`is_listener_call`]）の
/// 引数の中の、引数の型（`_: &Save`）と渡したメソッド（`Self::open_find`。同じ名前のメソッドの引数の型から引く）と、
/// 受け口を作る関数（型引数に `Action` を書いたもの）とマクロに渡した名前
fn listeners(codes: &[String]) -> BTreeSet<String> {
    let files: Vec<Vec<&str>> = codes.iter().map(|code| tokens(code)).collect();
    // メソッドの名前 → 引数の型に書いた名前
    let mut methods: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    // 受け口を作る関数・マクロの名前
    let mut functions: BTreeSet<&str> = BTreeSet::new();
    let mut macros: BTreeSet<&str> = BTreeSet::new();
    for tokens in &files {
        for at in 0..tokens.len() {
            match tokens[at..] {
                ["fn", name, ..] => {
                    let Some(parts) = fn_parts(tokens, at) else {
                        continue;
                    };
                    let (open, close) = parts.parameters;
                    methods
                        .entry(name)
                        .or_default()
                        .extend(parameter_types(tokens, open, close));
                    let generic_action = parts
                        .generics
                        .is_some_and(|(start, end)| tokens[start..end].contains(&"Action"));
                    if generic_action
                        && let Some((start, end)) = parts.body
                        && makes_listeners(&tokens[start..end])
                    {
                        functions.insert(name);
                    }
                }
                ["macro_rules", "!", name, "{", ..]
                    if makes_listeners(&tokens[at + 3..closing(tokens, at + 3)]) =>
                {
                    macros.insert(name);
                }
                _ => {}
            }
        }
    }
    let mut found = BTreeSet::new();
    for tokens in &files {
        for (at, &token) in tokens.iter().enumerate() {
            if is_listener_call(token) && tokens.get(at + 1) == Some(&"(") {
                let (open, close) = (at + 1, closing(tokens, at + 1));
                found.extend(
                    parameter_types(tokens, open, close)
                        .into_iter()
                        .map(str::to_string),
                );
                // 渡したメソッド `Self::open_find`（呼ばずに渡したもの）
                let passed: Vec<String> = (open + 1..close)
                    .filter(|&inner| {
                        tokens[inner - 1] == "::" && tokens.get(inner + 1) != Some(&"(")
                    })
                    .filter_map(|inner| methods.get(tokens[inner]))
                    .flatten()
                    .map(|name| (*name).to_string())
                    .collect();
                found.extend(passed);
            } else if functions.contains(token)
                && tokens.get(at + 1..at + 3) == Some(&["::", "<"][..])
                && let Some(&name) = tokens.get(at + 3)
            {
                // 受け口を作る関数の型引数 `on::<OpenSort>`
                found.insert(name.to_string());
            } else if macros.contains(token)
                && tokens.get(at + 1) == Some(&"!")
                && tokens
                    .get(at + 2)
                    .is_some_and(|&open| matches!(open, "(" | "[" | "{"))
            {
                // 受け口を作るマクロに渡した名前 `select_tab_actions!(root, cx, [SelectTab1 => 0])`
                let end = closing(tokens, at + 2);
                let names = tokens[at + 2..end]
                    .iter()
                    .copied()
                    .filter(|name| is_identifier(name));
                found.extend(names.map(str::to_string));
            }
        }
    }
    found
}

/// 受け口として数える書き方と、数えない書き方（送る・型で見分ける・`match` の枝・受け口に渡していないメソッドの
/// 引数の型）
#[test]
fn listeners_are_read_from_parameters_helpers_and_macros() {
    let code = code_only(
        "fn on<A: Action>(element: Div) -> Div { element.on_action(|_: &A, _| {}) }\n\
         fn not_a_listener<T: Clone>(value: T) -> T { value }\n\
         macro_rules! each { ($root:expr, [$($a:ident),*]) => { $root$(.on_action(|_: &$a| {}))* }; }\n\
         impl View { fn open_find(&mut self, _: &OpenFind, window: &mut Window) {} }\n\
         fn render(root: Div) -> Div {\n\
             root.on_action(|this, _: &actions::Save, _, _| {})\n\
                 .on_action(cx.listener(Self::open_find))\n\
                 .on_action(|_, action: &crate::actions::OpenRecent, _, _| {})\n\
                 .capture_action(cx.listener(|_, _: &Undo, _, _| {}));\n\
             let root = on::<OpenSort>(root);\n\
             each!(root, [Quit, CloseTab]);\n\
             not_a_listener::<Copied>(x);\n\
             menu.downcast_ref::<Chosen>();\n\
             dispatch(Box::new(Sent));\n\
             match op { TableOp::Matched => 1 };\n\
             // fn on_comment(_: &Commented) {}\n\
             let text = \"_: &Quoted\";\n\
         }\n\
         impl View { fn reopen(&mut self, _: &Unregistered) {} }\n",
    );
    let names = listeners(&[code]);
    for name in [
        "Save",
        "OpenFind",
        "OpenRecent",
        "Undo",
        "OpenSort",
        "Quit",
        "CloseTab",
    ] {
        assert!(names.contains(name), "{name}: {names:?}");
    }
    for name in [
        "Copied",
        "Chosen",
        "Sent",
        "Matched",
        "Commented",
        "Quoted",
        "Unregistered",
        "Window",
    ] {
        assert!(!names.contains(name), "{name}: {names:?}");
    }
}
