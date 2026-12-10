//! ログの行の名前の見張り: `src/` の `log::error!` 〜 `log::trace!` の最初の文字列（書式）が、どれも「機能の表
//! （[`FEATURES`]）にある機能」`.`「`snake_case` の出来事」で始まり、そのあと（書式の 1 行目）が ` key=value` の並びで
//! あることを、ソースを読んで確かめる（層のテスト・やめた名前のテストと同じ作り。決まりは [`crate::logger`]）。
//!
//! - Event → Effect の行（`<機能>.handled …`）は、名前のあとが決まった形でなくてよい（型の Debug の形）
//! - 書式の 2 行目からあと（`perf.report` の表）は見ない
//! - 拾えない書き方は、それだけで落とす: 最初の引数が文字列でない（`target:`・変数・`format!` の結果を `{}` で
//!   書くのは、文字列だが頭が名前でないので落ちる）、生の文字列（`r"…"`）、`log::log!`、`log::` を付けずに呼んだ
//!   マクロ（`use log::debug;` のあとの `debug!`）
//! - 表の名前は、どれもどこかの行で使われていること（使わなくなった名前を残さない）
//!
//! 場面（`scenes/*.toml`）の `log`・`wait_log`・`no_log` の頭の語が、ここで確かめた出来事の名前とそのまま一致する
//! ことは、`xtask` のテスト（`log_text`）が確かめる。

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use zz_core::layering::code_only;

use crate::logger::FEATURES;
use crate::retired_names_tests::rust_files;

/// ログを書くマクロ（`log::` のあとの名前）
const LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// 名前のあとを決まった形にしなくてよい出来事（Event → Effect の行）
const HANDLED: &str = "handled";

/// 生のパス（利用者のフォルダの名前を含む）を書いてよいログの行: (`src/` からのファイル, 出来事の名前)。
/// **`log::trace!` だけ**に許す（`debug` 以上の行は [`crate::logger::file_value`] でファイル名だけにする）。
/// 使われなくなった行が残っていれば落ちる（残り物を作らない）
const FULL_PATH_LINES: &[(&str, &str)] = &[
    // セッションを読み直せなかったとき。すぐ上の `warn` の行はファイル名だけ
    ("workspace/persist.rs", "session.line_endings_reread_failed"),
];

/// パスをそのまま文字にする書き方（ログの行に入れると、利用者のフォルダの名前が残る）
const PATH_TO_TEXT: [&str; 2] = ["display()", "to_string_lossy()"];

/// ソースの中の、ログを書くマクロの呼び出し（コメントと文字列の中は見ない）: 行（1 から）と、最初の文字列（書式。
/// エスケープを解き、行末の `\` は次の行の頭の空白ごと飛ばす）。拾えない書き方は `Err`（理由）
fn log_calls(source: &str) -> Vec<(usize, Result<String, String>)> {
    let code: Vec<char> = code_only(source).chars().collect();
    let chars: Vec<char> = source.chars().collect();
    let line_of = |index: usize| chars[..index].iter().filter(|&&c| c == '\n').count() + 1;
    let mut calls = Vec::new();
    let mut index = 0;
    while index < code.len() {
        let starts_word = is_identifier(code[index])
            && !code[index].is_ascii_digit()
            && index
                .checked_sub(1)
                .is_none_or(|before| !is_identifier(code[before]));
        if !starts_word {
            index += 1;
            continue;
        }
        let end = (index..code.len())
            .find(|&at| !is_identifier(code[at]))
            .unwrap_or(code.len());
        let name: String = code[index..end].iter().collect();
        let is_macro = code.get(end) == Some(&'!');
        let after_log = index >= 5 && code[index - 5..index].iter().collect::<String>() == "log::";
        let after_path = index >= 2 && code[index - 2..index] == [':', ':'];
        if is_macro && LEVELS.contains(&name.as_str()) {
            let call = if after_log {
                first_literal(&code, &chars, end + 1)
            } else if after_path {
                Err(format!("`{name}!` は `log::{name}!` で呼ぶ"))
            } else {
                Err(format!(
                    "`{name}!` は `log::{name}!` で呼ぶ（`log::` がないと、テストがログの行と見分けられない）"
                ))
            };
            calls.push((line_of(index), call));
        } else if is_macro && name == "log" && after_log {
            calls.push((
                line_of(index),
                Err(
                    "`log::log!` は使わない（細かさごとのマクロ `log::debug!` などにする）"
                        .to_string(),
                ),
            ));
        }
        index = end;
    }
    calls
}

/// `(` のあとの最初の引数の文字列（`at` は `!` の次）。文字列でなければ `Err`
fn first_literal(code: &[char], chars: &[char], at: usize) -> Result<String, String> {
    let skip_spaces = |mut at: usize| {
        while chars.get(at).is_some_and(|c| c.is_whitespace()) {
            at += 1;
        }
        at
    };
    let open = skip_spaces(at);
    if code.get(open) != Some(&'(') {
        return Err("マクロのあとが `(` でない".to_string());
    }
    let start = skip_spaces(open + 1);
    match chars.get(start) {
        Some('"') => string_literal(&chars[start + 1..])
            .ok_or_else(|| "文字列が閉じていない".to_string()),
        Some('r') => Err("生の文字列（`r\"…\"`）は読まない。ふつうの文字列にする".to_string()),
        _ => Err(
            "最初の引数が文字列でない（`target:`・変数・`format!` の結果は読めない。書式の文字列から書く）"
                .to_string(),
        ),
    }
}

/// 開きの `"` のあとから、閉じの `"` までの文字列（エスケープを解く。行末の `\` は次の行の頭の空白ごと飛ばす）
fn string_literal(chars: &[char]) -> Option<String> {
    let mut chars = chars.iter().copied().peekable();
    let mut value = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                other => value.push(other),
            },
            c => value.push(c),
        }
    }
    None
}

fn is_identifier(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `snake_case` の語か（英小文字で始まり、英小文字・数字・`_`。`_` は続けず、終わりにも置かない）
fn is_snake_case(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !word.contains("__")
        && !word.ends_with('_')
}

/// 書式が決まりに合うか。合えば機能の名前を返す
fn check_format(format: &str) -> Result<&'static str, String> {
    let first_line = format.split('\n').next().unwrap_or_default();
    let (name, rest) = match first_line.split_once(' ') {
        Some((name, rest)) => (name, Some(rest)),
        None => (first_line, None),
    };
    let Some((feature, event)) = name.split_once('.') else {
        return Err(format!("頭の語 {name:?} が `<機能>.<出来事>` の形でない"));
    };
    let Some(&feature) = FEATURES.iter().find(|known| **known == feature) else {
        return Err(format!("機能 {feature:?} が表（logger::FEATURES）にない"));
    };
    if !is_snake_case(event) {
        return Err(format!("出来事 {event:?} が snake_case の語でない"));
    }
    if event == HANDLED {
        return Ok(feature);
    }
    for value in rest.map(|rest| rest.split(' ')).into_iter().flatten() {
        let well_formed = value
            .split_once('=')
            .is_some_and(|(key, value)| is_snake_case(key) && !value.is_empty());
        if !well_formed {
            return Err(format!(
                "名前のあとの {value:?} が `key=value` の形でない（空白 1 つで区切り、`=` の前後に空白を入れない）"
            ));
        }
    }
    Ok(feature)
}

#[test]
fn every_log_line_starts_with_a_feature_and_an_event() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    let mut problems = Vec::new();
    let mut used = BTreeSet::new();
    let mut checked = 0;
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        for (line, call) in log_calls(&source) {
            checked += 1;
            let shown = file.strip_prefix(root).unwrap_or(file).display();
            match call.and_then(|format| {
                check_format(&format)
                    .map(|feature| used.insert(feature))
                    .map_err(|problem| format!("{problem}: {format:?}"))
            }) {
                Ok(_) => {}
                Err(problem) => problems.push(format!("{shown}:{line}: {problem}")),
            }
        }
    }
    assert!(checked > 100, "ログの行を拾えていない（{checked} 行）");
    assert!(
        problems.is_empty(),
        "ログの行の名前が決まり（`<機能>.<出来事> key=value …`）に合わない（{} 行）:\n{}",
        problems.len(),
        problems.join("\n")
    );
    let unused: Vec<&str> = FEATURES
        .iter()
        .copied()
        .filter(|feature| !used.contains(feature))
        .collect();
    assert!(
        unused.is_empty(),
        "どの行も使っていない機能の名前が表にある（表から消す）: {unused:?}"
    );
}

/// ログを書くマクロの呼び出し: 行（1 から）・細かさ・書式の頭の語・引数の中身（`(` から釣り合う `)` までの中。
/// コメントと文字列は空白になっているので、中の `(` `)` は数えない）
fn log_call_bodies(source: &str) -> Vec<(usize, String, String, String)> {
    let code: Vec<char> = code_only(source).chars().collect();
    let chars: Vec<char> = source.chars().collect();
    let line_of = |index: usize| chars[..index].iter().filter(|&&c| c == '\n').count() + 1;
    let mut calls = Vec::new();
    let mut index = 0;
    while index + 5 < code.len() {
        if code[index..index + 5].iter().collect::<String>() != "log::" {
            index += 1;
            continue;
        }
        let after = index + 5;
        let end = (after..code.len())
            .find(|&at| !is_identifier(code[at]))
            .unwrap_or(code.len());
        let level: String = code[after..end].iter().collect();
        if !LEVELS.contains(&level.as_str()) || code.get(end) != Some(&'!') {
            index = end.max(index + 1);
            continue;
        }
        let Some(open) = (end + 1..code.len()).find(|&at| !code[at].is_whitespace()) else {
            break;
        };
        if code[open] != '(' {
            index = end + 1;
            continue;
        }
        let mut depth = 0_usize;
        let mut close = code.len();
        for (at, c) in code.iter().enumerate().skip(open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = at;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body: String = code[open + 1..close.min(code.len())].iter().collect();
        let name = first_literal(&code, &chars, end + 1).map_or_else(
            |_| String::new(),
            |format| {
                format
                    .split('\n')
                    .next()
                    .unwrap_or_default()
                    .split(' ')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            },
        );
        calls.push((line_of(index), level, name, body));
        index = close.max(index + 1);
    }
    calls
}

/// 生のパスがログに入るのは、表（[`FULL_PATH_LINES`]）に並べた `log::trace!` の行だけ。
/// `paths_in_the_log_keep_only_the_file_name`（[`crate::logger`]）は道具を見るだけで、呼ぶ側を見ないので、
/// こちらで呼ぶ側を見張る
#[test]
fn full_paths_in_the_log_are_only_in_trace_lines_on_the_list() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut problems = Vec::new();
    let mut used = BTreeSet::new();
    let mut checked = 0;
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let shown = file
            .strip_prefix(&src)
            .unwrap_or(file)
            .display()
            .to_string();
        for (line, level, name, body) in log_call_bodies(&source) {
            checked += 1;
            let Some(way) = PATH_TO_TEXT.iter().find(|way| body.contains(**way)) else {
                continue;
            };
            let listed = FULL_PATH_LINES
                .iter()
                .find(|(at, event)| *at == shown && *event == name);
            match listed {
                Some(entry) if level == "trace" => {
                    used.insert(*entry);
                }
                Some(_) => problems.push(format!(
                    "{shown}:{line}: 表にある行だが `log::{level}!` で書いている（生のパスは trace だけ）"
                )),
                None => problems.push(format!(
                    "{shown}:{line}: `{name}` が `{way}` で生のパスを書いている。\
                     ファイル名だけにする（`logger::file_value`）か、`log::trace!` にして表に並べる"
                )),
            }
        }
    }
    assert!(checked > 100, "ログの行を拾えていない（{checked} 行）");
    assert!(
        problems.is_empty(),
        "ログの行に利用者のフォルダの名前が残る（{} 行）:\n{}",
        problems.len(),
        problems.join("\n")
    );
    let unused: Vec<&(&str, &str)> = FULL_PATH_LINES
        .iter()
        .filter(|entry| !used.contains(entry))
        .collect();
    assert!(
        unused.is_empty(),
        "もう生のパスを書いていない行が表にある（表から消す）: {unused:?}"
    );
}

#[test]
fn reads_calls_over_lines_and_refuses_forms_it_cannot_read() {
    let source = r#"
        // log::debug!("comment is not read");
        log::debug!("find_bar.opened focus=search");
        log::info!(
            "file.saved name={} \
             bytes={}",
            name, bytes
        );
        log::warn!("{}", describe(finding));
        log::warn!(target: "x", "app.started");
        log::trace!(r"vim.handled {event:?}");
        log::log!(log::Level::Info, "app.started");
        debug!("app.started");
        let text = "log::error!(\"in a string\")";
        if log::log_enabled!(log::Level::Debug) {}
        log::debug!("notice.shown text=\"a b\"");
    "#;
    let calls = log_calls(source);
    let lines: Vec<usize> = calls.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [3, 4, 9, 10, 11, 12, 13, 16]);
    assert_eq!(calls[0].1, Ok("find_bar.opened focus=search".to_string()));
    assert_eq!(calls[1].1, Ok("file.saved name={} bytes={}".to_string()));
    // 読めるが、頭が名前でないので check_format が落とす
    assert_eq!(calls[2].1, Ok("{}".to_string()));
    for (_, call) in &calls[3..7] {
        assert!(call.is_err(), "{call:?}");
    }
    assert_eq!(calls[7].1, Ok("notice.shown text=\"a b\"".to_string()));
}

#[test]
fn a_format_starts_with_a_feature_and_an_event_then_key_values() {
    for good in [
        "app.started",
        "find_bar.opened focus=search",
        "file.saved name={} bytes={}",
        "perf.stall state={} ms={}{}",
        // 名前のあとが型の Debug の形でよいのは Event → Effect の行だけ
        "vim.handled {event:?} {mode:?} -> {:?}",
        // 2 行目からあとは見ない
        "perf.report\n{} {}",
    ] {
        assert!(check_format(good).is_ok(), "{good}");
    }
    assert_eq!(check_format("find_bar.closed"), Ok("find_bar"));
    for bad in [
        "{}",
        "find bar: opened",
        "findbar.opened",
        "find_bar.Opened",
        "find_bar.opened_",
        "find_bar.",
        "find_bar.opened  focus=search",
        "find_bar.opened focus = search",
        "find_bar.opened focus=search ",
        "find_bar.opened {count} replaced",
        "find_bar.opened Focus=search",
        "find_bar.opened focus=",
    ] {
        assert!(check_format(bad).is_err(), "{bad}");
    }
}
