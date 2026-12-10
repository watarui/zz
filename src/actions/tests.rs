//! 宣言した Action（名前空間 `zz`）が、コマンドの表（[`crate::registry`]）に行を持ち、受け口（`on_action` などで
//! 受ける所）を持つことを確かめる。表の Action の受け口は、使用回数を数える形（`on_command`）で付いていることも
//! 確かめる（[`listeners_of_commands_count_their_uses`]）。
//!
//! どちらも、ないのが正しい Action は理由つきの許しの表（[`WITHOUT_ROW`]・[`WITHOUT_LISTENER`]）に載せる。
//! 許しの表に載っているのに、行や受け口がある・宣言がない（許しの行が要らなくなった）ときも落ちる。
//!
//! 型で分かることは型に任せる: 宣言した Action は GPUI が集めた一覧（`actions!` と `#[derive(Action)]` のどちらも
//! 入る）から、表の Action は表の行の値（`impl Action`）から、名前で引く。型で見えないのは受け口だけなので、そこだけ
//! ソースを読む（読み方は層のテストと同じ `zz_core::layering`。コメントと文字列と、テストのコードは見ない）。
//! 受け口として数えるのは、製品のコードで Action の型の名前を次のように書いた所:
//!
//! - 引数の型 `_: &Save`（`on_command(cx.listener(|this, _: &Save, ..| ..))` と、`on_command(cx.listener(Self::save))`
//!   で渡すメソッドの引数）
//! - 受け口を作る関数（型引数に `Action` を書き、中で `on_command` か `on_action` か `capture_action` を呼ぶ関数）の
//!   型引数 `on::<OpenSort>(..)`
//! - 受け口を作るマクロ（中で `on_command` か `on_action` か `capture_action` を呼ぶ `macro_rules!`）に渡した名前
//!   `select_tab_actions!(root, cx, [SelectTab1 => 0])`
//!
//! 使用回数を数える受け口（`on_command`）か、数えない受け口（`on_action` `capture_action`）かも、同じ所で見分ける
//! （[`listeners_by_kind`]。受け口を作る関数とマクロは、中で呼ぶもので決める）。
//!
//! 受け口のメソッドを渡す所（`.on_action(cx.listener(Self::save))`）を消しても、メソッドが残っていれば数えてしまう
//! （使われないメソッドは、clippy の `dead_code` が見つける）。表の行の Action のうち上流のもの（`Undo` `Copy` など。
//! 名前空間が [`NAMESPACE`] でないもの。どれが上流かは [`registry::CommandRow::handled_upstream`] と同じ見分け方で、
//! 使用回数はこれを数えない）は、受け口が上流のコンポーネントにあるので見ない。テストのコードで Action を宣言する
//! ときは、名前空間を `zz` にしない。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::{code_only, declared_modules, without_test_items};

use super::NAMESPACE;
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

/// コマンドの表の Action のうち、使用回数を数えない形（`on_action`）の受け口も持ってよいものと、そのわけ
const UNCOUNTED_LISTENERS: &[(&str, &str)] = &[(
    "Quit",
    "アプリの受け口（`main.rs`）が、ウインドウの受け口（数える）から流れてきたものを受けて終わる。ここでも数えると 2 回になる",
)];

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
    let listened = listened(&codes);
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

/// コマンドの表の Action（上流のものを除く）は、使用回数を数える形（[`registry::OnCommand::on_command`]）の受け口を
/// 持ち、数えない形（`on_action` `capture_action`）の受け口を持たない（持ってよいものは [`UNCOUNTED_LISTENERS`]）。
/// 受け口を `on_action` に戻したり、新しいコマンドの受け口を `on_action` で付けたりすると落ちる
#[test]
fn listeners_of_commands_count_their_uses() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let codes: Vec<String> = production_files(&src)
        .iter()
        .map(|file| production_code(file))
        .collect();
    let (counting, uncounted) = listeners_by_kind(&codes);
    let commands: BTreeSet<&str> = registry::commands()
        .iter()
        .filter(|command| !command.handled_upstream())
        .filter_map(|command| command.action.name().strip_prefix(NAMESPACE))
        .collect();
    assert!(
        commands.len() > 80,
        "表の Action を拾えていない（{} 個）",
        commands.len()
    );
    let mut problems: Vec<String> = commands
        .iter()
        .filter(|name| !counting.contains(**name))
        .map(|name| format!("使用回数を数える受け口（on_command）がない: {name}"))
        .collect();
    let allowed = allowed(UNCOUNTED_LISTENERS);
    let uncounted: BTreeSet<&str> = commands
        .iter()
        .copied()
        .filter(|name| uncounted.contains(*name))
        .collect();
    problems.extend(uncounted.difference(&allowed).map(|name| {
        format!("数えない受け口（on_action）がある（on_command にするか、UNCOUNTED_LISTENERS にわけを書く）: {name}")
    }));
    problems.extend(
        allowed.difference(&uncounted).map(|name| {
            format!("UNCOUNTED_LISTENERS の行が要らない（数えない受け口がない）: {name}")
        }),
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

/// 中で受け口を作るか（`on_action` か `capture_action` か、使用回数を数える `on_command` を呼ぶ）
fn makes_listeners(body: &[&str]) -> bool {
    body.iter().any(|&token| counts_uses(token).is_some())
}

/// 受け口を作る関数（型引数に `Action` を書き、中で受け口を作る関数）と、受け口を作るマクロの名前
fn listener_helpers<'a>(tokens: &[&'a str]) -> (BTreeSet<&'a str>, BTreeSet<&'a str>) {
    let mut functions = BTreeSet::new();
    let mut macros = BTreeSet::new();
    for at in 0..tokens.len() {
        match tokens[at..] {
            ["fn", name, "<", ..] => {
                let generics = at + 2;
                let generics_end = closing(tokens, generics);
                let Some(body) = tokens[generics_end..]
                    .iter()
                    .position(|&token| token == "{")
                    .map(|offset| generics_end + offset)
                else {
                    continue;
                };
                if tokens[generics..generics_end].contains(&"Action")
                    && makes_listeners(&tokens[body..closing(tokens, body)])
                {
                    functions.insert(name);
                }
            }
            ["macro_rules", "!", name, "{", ..] => {
                let body = at + 3;
                if makes_listeners(&tokens[body..closing(tokens, body)]) {
                    macros.insert(name);
                }
            }
            _ => {}
        }
    }
    (functions, macros)
}

/// `tokens[at]` の名前の前のパス（`actions::` `crate::actions::`）を飛ばした位置
fn path_start(tokens: &[&str], mut at: usize) -> usize {
    while at >= 2 && tokens[at - 1] == "::" && is_identifier(tokens[at - 2]) {
        at -= 2;
    }
    at
}

/// コード（ファイルごと）で、受け口として書いた名前（このファイルの先頭の 3 つの書き方）
fn listened(codes: &[String]) -> BTreeSet<String> {
    let files: Vec<Vec<&str>> = codes.iter().map(|code| tokens(code)).collect();
    let (mut functions, mut macros) = (BTreeSet::new(), BTreeSet::new());
    for tokens in &files {
        let (more_functions, more_macros) = listener_helpers(tokens);
        functions.extend(more_functions);
        macros.extend(more_macros);
    }
    let mut names = BTreeSet::new();
    for tokens in &files {
        for (at, &token) in tokens.iter().enumerate() {
            // パスの終わりの名前だけを見る（`actions::Save` の `Save`）
            if !is_identifier(token) || tokens.get(at + 1) == Some(&"::") {
                continue;
            }
            let start = path_start(tokens, at);
            let before = |back: usize| start.checked_sub(back).map(|index| tokens[index]);
            // 引数の型 `_: &Save`
            let parameter = before(1) == Some("&") && before(2) == Some(":");
            // 受け口を作る関数の型引数 `on::<Save>`
            let generic = before(1) == Some("<")
                && before(2) == Some("::")
                && before(3).is_some_and(|name| functions.contains(name))
                && tokens.get(at + 1) == Some(&">");
            // 受け口を作るマクロに渡した名前 `each!(root, [Save])`
            let passed = tokens.get(at + 1).is_some_and(|&next| next == "!")
                && macros.contains(token)
                && tokens
                    .get(at + 2)
                    .is_some_and(|&open| matches!(open, "(" | "[" | "{"));
            if parameter || generic {
                names.insert(token.to_string());
            } else if passed {
                let end = closing(tokens, at + 2);
                names.extend(
                    tokens[at + 2..end]
                        .iter()
                        .filter(|name| is_identifier(name))
                        .map(|name| (*name).to_string()),
                );
            }
        }
    }
    names
}

/// 受け口を付ける呼び出しの名前なら、使用回数を数えるか（`on_command` は数える。`on_action` `capture_action` は
/// 数えない）
fn counts_uses(call: &str) -> Option<bool> {
    match call {
        "on_command" => Some(true),
        "on_action" | "capture_action" => Some(false),
        _ => None,
    }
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

/// 中で付ける受け口の形（`on_command` があれば数える、`on_action` か `capture_action` だけなら数えない）。受け口を
/// 付けなければ `None`
fn kind_of_body(body: &[&str]) -> Option<bool> {
    if body.contains(&"on_command") {
        Some(true)
    } else if makes_listeners(body) {
        Some(false)
    } else {
        None
    }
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

/// 受け口に書いた Action の名前を、使用回数を数える受け口と数えない受け口に分けたもの
#[derive(Default)]
struct ListenerKinds {
    counting: BTreeSet<String>,
    uncounted: BTreeSet<String>,
}

impl ListenerKinds {
    fn add<'a>(&mut self, names: impl IntoIterator<Item = &'a str>, counts: bool) {
        let set = if counts {
            &mut self.counting
        } else {
            &mut self.uncounted
        };
        set.extend(names.into_iter().map(str::to_string));
    }
}

/// コード（ファイルごと）で、受け口に書いた Action の名前を、使用回数を数える受け口と数えない受け口に分ける
/// （数える・数えない）。見るのは、受け口を付ける呼び出し（[`counts_uses`]）の引数の中の、引数の型（`_: &Save`）と
/// 渡したメソッド（`Self::open_find`。同じ名前のメソッドの引数の型から引く）と、受け口を作る関数（型引数に
/// `Action` を書いたもの）とマクロに渡した名前（中で付ける受け口の形に従う）
fn listeners_by_kind(codes: &[String]) -> (BTreeSet<String>, BTreeSet<String>) {
    let files: Vec<Vec<&str>> = codes.iter().map(|code| tokens(code)).collect();
    // メソッドの名前 → 引数の型に書いた名前
    let mut methods: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    // 受け口を作る関数・マクロの名前 → 数えるか
    let mut functions: BTreeMap<&str, bool> = BTreeMap::new();
    let mut macros: BTreeMap<&str, bool> = BTreeMap::new();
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
                        && let Some(kind) = kind_of_body(&tokens[start..end])
                    {
                        functions.insert(name, kind);
                    }
                }
                ["macro_rules", "!", name, "{", ..] => {
                    if let Some(kind) = kind_of_body(&tokens[at + 3..closing(tokens, at + 3)]) {
                        macros.insert(name, kind);
                    }
                }
                _ => {}
            }
        }
    }
    let mut kinds = ListenerKinds::default();
    for tokens in &files {
        for (at, &token) in tokens.iter().enumerate() {
            if let Some(counts) = counts_uses(token)
                && tokens.get(at + 1) == Some(&"(")
            {
                let (open, close) = (at + 1, closing(tokens, at + 1));
                kinds.add(parameter_types(tokens, open, close), counts);
                // 渡したメソッド `Self::open_find`（呼ばずに渡したもの）
                let passed: Vec<&str> = (open + 1..close)
                    .filter(|&inner| {
                        tokens[inner - 1] == "::" && tokens.get(inner + 1) != Some(&"(")
                    })
                    .filter_map(|inner| methods.get(tokens[inner]))
                    .flatten()
                    .copied()
                    .collect();
                kinds.add(passed, counts);
            } else if let Some(&counts) = functions.get(token)
                && tokens.get(at + 1..at + 3) == Some(&["::", "<"][..])
                && let Some(&name) = tokens.get(at + 3)
            {
                // 受け口を作る関数の型引数 `on::<OpenSort>`
                kinds.add([name], counts);
            } else if let Some(&counts) = macros.get(token)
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
                kinds.add(names, counts);
            }
        }
    }
    (kinds.counting, kinds.uncounted)
}

/// 受け口を数える形と数えない形に分ける: `on_command` の引数の型・渡したメソッド・数える形の関数とマクロは数える、
/// `on_action` `capture_action` のものは数えない
#[test]
fn listeners_are_split_into_counting_and_uncounted() {
    let code = code_only(
        "fn on<A: Action>(element: Div) -> Div { element.on_command(|_: &A, _| {}) }\n\
         fn plain<A: Action>(element: Div) -> Div { element.on_action(|_: &A, _| {}) }\n\
         macro_rules! each { ($root:expr, [$($a:ident),*]) => { $root$(.on_command(|_: &$a| {}))* }; }\n\
         impl View { fn open_find(&mut self, _: &OpenFind, window: &mut Window) {} }\n\
         fn render(root: Div) -> Div {\n\
             root.on_command(cx.listener(|this, _: &actions::Save, _, _| {}))\n\
                 .on_command(cx.listener(Self::open_find))\n\
                 .on_action(cx.listener(|_, action: &crate::actions::OpenRecent, _, _| {}))\n\
                 .capture_action(cx.listener(|_, _: &Undo, _, _| {}));\n\
             let root = on::<OpenSort>(root);\n\
             let root = plain::<SortAToZ>(root);\n\
             each!(root, [Quit, CloseTab]);\n\
             cx.on_action(|_: &Quit, cx| cx.quit());\n\
             dispatch(Box::new(Sent));\n\
         }\n",
    );
    let (counting, uncounted) = listeners_by_kind(&[code]);
    for name in ["Save", "OpenFind", "OpenSort", "Quit", "CloseTab"] {
        assert!(counting.contains(name), "{name}: {counting:?}");
    }
    for name in ["OpenRecent", "Undo", "SortAToZ", "Quit"] {
        assert!(uncounted.contains(name), "{name}: {uncounted:?}");
    }
    for name in ["Save", "OpenFind", "OpenSort", "CloseTab", "Sent", "Window"] {
        assert!(!uncounted.contains(name), "{name}: {uncounted:?}");
    }
    for name in ["OpenRecent", "Undo", "SortAToZ", "Sent", "Window"] {
        assert!(!counting.contains(name), "{name}: {counting:?}");
    }
}

/// 受け口として数える書き方と、数えない書き方（送る・型で見分ける・`match` の枝）
#[test]
fn listeners_are_read_from_parameters_helpers_and_macros() {
    let code = code_only(
        "fn on<A: Action>(element: Div) -> Div { element.on_action(|_: &A, _| {}) }\n\
         fn not_a_listener<T: Clone>(value: T) -> T { value }\n\
         macro_rules! each { ($root:expr, [$($a:ident),*]) => { $root$(.on_action(|_: &$a| {}))* }; }\n\
         fn render(root: Div) -> Div {\n\
             root.on_action(|this, _: &actions::Save, _, _| {})\n\
                 .on_action(|_, action: &crate::actions::OpenRecent, _, _| {});\n\
             let root = on::<OpenSort>(root);\n\
             each!(root, [Quit, CloseTab]);\n\
             not_a_listener::<Copied>(x);\n\
             menu.downcast_ref::<Chosen>();\n\
             dispatch(Box::new(Sent));\n\
             match op { TableOp::Matched => 1 };\n\
             // fn on_comment(_: &Commented) {}\n\
             let text = \"_: &Quoted\";\n\
         }\n",
    );
    let names = listened(&[code]);
    for name in ["Save", "OpenRecent", "OpenSort", "Quit", "CloseTab"] {
        assert!(names.contains(name), "{name}: {names:?}");
    }
    for name in ["Copied", "Chosen", "Sent", "Matched", "Commented", "Quoted"] {
        assert!(!names.contains(name), "{name}: {names:?}");
    }
}
