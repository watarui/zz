//! 読む関数（[`parse`]）が受ける名前と、`:` の候補の一覧（[`EX_COMMANDS`]）を突き合わせる。
//!
//! - 読む関数が受ける名前は、どれも一覧に載っている（見せる名前・同じコマンドのほかの名前・近いコマンドのどれか。
//!   どれもパレットで探せて、キーの一覧に出る）。読む関数の名前は `ex.rs` のソースを読んで集める。
//!   読む関数が名前を一覧で探す作りにしないのは、同じ名前でも引数で別のコマンドになり（`:e` と `:e!`、
//!   `:tabn` と `:tabn 3`）、一覧の行と読む関数の分かれ方が 1 対 1 にならないため
//! - 逆に、一覧に載っている名前は、どれも読む関数が受ける。引数を続けない行は `catalog.rs` の
//!   `every_name_without_an_argument_runs`、引数を続ける行はここで確かめる
//!
//! パターンを使うコマンド（[`uses_pattern`]）は、まだ読まないので飛ばす

use std::collections::BTreeSet;
use std::path::Path;

use regex::Regex;

use super::super::mark::Marks;
use super::super::notice::Notice;
use super::catalog::{EX_COMMANDS, Ranged, typed_range};
use super::{ExCommand, Scene, parse, uses_pattern};

/// 読む関数は受けるが、一覧に載せないコマンドの名前と、そのわけ
const UNLISTED: &[(&str, &str)] = &[(
    "se",
    "`set` を縮めた名前（Neovim と同じ）。一覧は `set` をオプションごとの行（`set wrap` など）で並べ、\
     `set` だけの行はない（`:set` だけでは読めない）。`se` と打てば `set` の行に頭が一致して候補に出る",
)];

/// 読む関数（`ex.rs`）が受ける名前
#[derive(Default)]
struct Accepted {
    /// コマンドの名前（`parse_body` と `parse_tabs`）
    commands: BTreeSet<String>,
    /// `:set` のオプションの名前（`parse_set`。`no` `inv` `!` を付けない形で、`=` は除く）
    options: BTreeSet<String>,
}

/// `ex.rs` のソースから、読む関数が受ける名前を集める。整形した（rustfmt の）形を前提に、行ごとに読む:
/// - `match name {` の腕（`match` の行より字下げが 1 つ深い行）の文字列。`if` のガードより前だけ
/// - `abbreviates(name, "noh", "nohlsearch")` の 2 つ（間の長さの `nohl` などは、一覧の `nohlsearch` に頭が一致する）
/// - `body.strip_prefix('!')` のような、名前の代わりの記号
/// - `parse_set` の `for prefix in [...]`（`ts=` など。`=` を除く）
///
/// `match name {` の腕の `""` は、名前のない `:>` `:<`（一覧の `>` `<`）なので集めない
fn accepted() -> Accepted {
    let source =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/next/ex.rs"))
            .unwrap();
    let function = Regex::new(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?fn (\w+)").unwrap();
    let literal = Regex::new(r#""([^"]*)""#).unwrap();
    let abbreviation = Regex::new(r#"abbreviates\(name, "([^"]+)", "([^"]+)"\)"#).unwrap();
    let symbol = Regex::new(r"body\.strip_prefix\('(.)'\)").unwrap();
    let prefixes = Regex::new(r"for prefix in \[([^\]]*)\]").unwrap();

    let mut accepted = Accepted::default();
    let mut within = "";
    // 読んでいる `match name {` の行の字下げ
    let mut arms_of: Option<usize> = None;
    let mut blocks = 0;
    for line in source.lines() {
        let code = line.trim_start();
        if code.starts_with("//") {
            continue;
        }
        if let Some(found) = function.captures(line) {
            within = found.get(1).map_or("", |name| name.as_str());
        }
        let names = match within {
            "parse_body" | "parse_tabs" => &mut accepted.commands,
            "parse_set" => &mut accepted.options,
            _ => continue,
        };
        let indent = line.len() - code.len();
        match arms_of {
            None if code.ends_with("match name {") => {
                arms_of = Some(indent);
                blocks += 1;
            }
            Some(at) if indent == at && code.starts_with('}') => arms_of = None,
            Some(at) if indent == at + 4 && (code.starts_with('"') || code.starts_with("| \"")) => {
                let pattern = code.split("=>").next().unwrap_or(code);
                let pattern = pattern.split(" if ").next().unwrap_or(pattern);
                names.extend(
                    literal
                        .captures_iter(pattern)
                        .map(|found| found[1].to_string())
                        .filter(|name| !name.is_empty()),
                );
            }
            _ => {}
        }
        for found in abbreviation.captures_iter(code) {
            names.extend([found[1].to_string(), found[2].to_string()]);
        }
        for found in symbol.captures_iter(code) {
            names.insert(found[1].to_string());
        }
        for found in prefixes.captures_iter(code) {
            names.extend(
                literal
                    .captures_iter(&found[1])
                    .map(|name| name[1].trim_end_matches('=').to_string()),
            );
        }
    }
    // 作りが変わって拾えなくなったら、ここで気づく（名前で分ける関数を足したら、上の `within` にも足す）
    assert_eq!(
        blocks, 3,
        "`match name {{` を 3 つ（parse_body・parse_tabs・parse_set）読む"
    );
    assert_eq!(
        source.matches("match name {").count(),
        blocks,
        "読む関数の外に `match name {{` がある"
    );
    assert!(
        accepted.commands.len() > 50,
        "コマンドの名前を拾えていない: {:?}",
        accepted.commands
    );
    assert!(
        accepted.options.len() > 10,
        "オプションの名前を拾えていない: {:?}",
        accepted.options
    );
    accepted
}

/// 一覧に載っている名前（見せる名前・同じコマンドのほかの名前・近いコマンド）
fn listed() -> impl Iterator<Item = &'static str> {
    EX_COMMANDS.iter().flat_map(|entry| {
        std::iter::once(entry.name)
            .chain(entry.aliases.iter().copied())
            .chain(entry.related.iter().copied())
    })
}

/// 一覧の名前のうちコマンドの名前: 範囲（`%` `10`）を除いた英字の並び（`e!` は `e`、`set wrap` は `set`）。
/// 英字で始まらなければ頭の記号（`!` `&` `>`）。範囲だけ（`10`）なら `None`
fn command_of(name: &str) -> Option<String> {
    let rest = name.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '%');
    let letters: String = rest.chars().take_while(|ch| ch.is_alphabetic()).collect();
    if letters.is_empty() {
        rest.chars().next().map(String::from)
    } else {
        Some(letters)
    }
}

/// 一覧の名前のうち `:set` のオプションの名前（`set nowrap` は `wrap`、`set ts=4` は `ts`）
fn option_of(name: &str) -> Option<&str> {
    let option = name.strip_prefix("set ")?;
    Some(match option.split_once('=') {
        Some((option, _)) => option,
        None => option.strip_prefix("no").unwrap_or(option),
    })
}

/// 読む関数が受けるコマンドの名前は、どれも一覧に載っている（載せないものは、わけを [`UNLISTED`] に書く）
#[test]
fn every_command_name_parse_accepts_is_listed() {
    let listed: BTreeSet<String> = listed().filter_map(command_of).collect();
    let missing: Vec<String> = accepted()
        .commands
        .into_iter()
        .filter(|name| !listed.contains(name) && !UNLISTED.iter().any(|(known, _)| known == name))
        .collect();
    assert!(
        missing.is_empty(),
        "読む関数は受けるが、一覧（catalog.rs）にない名前: {missing:?}"
    );
}

/// [`UNLISTED`] の名前は、読む関数が受け、一覧には載っていない（一覧に載せた・読まなくなったら表から消す）
#[test]
fn unlisted_names_are_accepted_but_not_listed() {
    let listed: BTreeSet<String> = listed().filter_map(command_of).collect();
    let accepted = accepted().commands;
    for (name, reason) in UNLISTED {
        assert!(!reason.trim().is_empty(), "{name}");
        assert!(accepted.contains(*name), "読む関数が受けない: {name}");
        assert!(!listed.contains(*name), "一覧に載っている: {name}");
    }
}

/// `:set` のオプションも同じ: 読む関数が受ける名前は、どれも一覧の `set …` の行（近いコマンドも）にある
#[test]
fn every_set_option_parse_accepts_is_listed() {
    let listed: BTreeSet<&str> = listed().filter_map(option_of).collect();
    let missing: Vec<String> = accepted()
        .options
        .into_iter()
        .filter(|option| !listed.contains(option.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "読む関数は受けるが、一覧（catalog.rs）にない :set のオプション: {missing:?}"
    );
}

/// 引数を続ける一覧の行の見せる名前と、そのあとに続ける引数の例
const ARGUMENTS: &[(&str, &str)] = &[
    ("b", " 2"),
    ("e", " memo.txt"),
    ("s", "/a/b/"),
    ("%s", "/a/b/"),
    ("g", "/a/d"),
    ("v", "/a/d"),
    ("sav", " memo.txt"),
    ("m", "0"),
    ("t", "0"),
    ("norm", " x"),
    ("r", " memo.txt"),
    ("!", "date"),
];

/// パターンを使うコマンドで、まだ読まないもの（[`uses_pattern`]）。範囲を前に付けた名前（`%s`）も
fn reads_later(typed: &str) -> bool {
    let body = typed.trim_start_matches(|ch: char| ch.is_ascii_digit() || matches!(ch, '%' | ','));
    let name_len = body
        .find(|ch: char| !ch.is_alphabetic())
        .unwrap_or(body.len());
    uses_pattern(body, &body[..name_len])
}

/// カーソルが 1 行目、最後の行が 21 行目の様子（印はない）で読む
fn parsed(input: &str) -> Result<ExCommand, Notice> {
    let marks = Marks::default();
    let scene = Scene {
        current: 0,
        last: 20,
        marks: &marks,
        selected: None,
    };
    parse(input, &scene)
}

/// 引数を続ける行（`:b 3` `:e ファイル` など）も、見せる名前・ほかの名前・近いコマンドのどれに引数を続けても、
/// 読む関数が受ける。引数の例は行ごとに書く（引数を続ける行を一覧に足したら、[`ARGUMENTS`] にも足す）
#[test]
fn every_listed_name_with_an_argument_parses() {
    let mut without_example = Vec::new();
    for entry in EX_COMMANDS.iter().filter(|entry| entry.argument.is_some()) {
        let Some((_, argument)) = ARGUMENTS.iter().find(|(name, _)| *name == entry.name) else {
            without_example.push(entry.name);
            continue;
        };
        let names = std::iter::once(&entry.name)
            .chain(entry.aliases)
            .chain(entry.related);
        for name in names {
            let typed = format!("{name}{argument}");
            if reads_later(&typed) {
                continue;
            }
            assert!(parsed(&typed).is_ok(), ":{typed}（:{} の行）", entry.name);
        }
    }
    assert!(
        without_example.is_empty(),
        "ARGUMENTS に引数の例がない行: {without_example:?}"
    );
}

/// 一覧の行の、範囲を受け付けるか（[`Ranged`]）は、読む関数と合っている: 範囲（`2,3`）を付けて読むと、受け付ける
/// 行は付けないときと違うコマンド（範囲の行に当てるもの）になり、受け付けない行は E481 で断る（名前のない `:w`
/// `:wq` `:x` は E140）。見せる名前に範囲を含む行（`%s` `10`）は除く。引数を続ける行は [`ARGUMENTS`] の例を続けて読む
#[test]
fn the_range_mark_of_every_row_agrees_with_parse() {
    for entry in EX_COMMANDS {
        if !typed_range(entry.name).is_empty() || reads_later(entry.name) {
            continue;
        }
        let argument = ARGUMENTS
            .iter()
            .find(|(name, _)| *name == entry.name)
            .map_or("", |(_, argument)| argument);
        let plain = parsed(&format!("{}{argument}", entry.name));
        let ranged = parsed(&format!("2,3{}{argument}", entry.name));
        let refused = if matches!(entry.name, "w" | "wq" | "x") {
            Notice::PartialWrite
        } else {
            Notice::NoRangeAllowed
        };
        let agrees = match entry.ranged {
            Ranged::Takes => ranged.is_ok() && ranged != plain,
            Ranged::Without => plain.is_ok() && ranged == Err(refused),
        };
        assert!(
            agrees,
            ":{}（{:?}。範囲なし {plain:?}、範囲つき {ranged:?}）",
            entry.name, entry.ranged
        );
    }
}
