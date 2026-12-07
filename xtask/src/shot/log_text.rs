//! 場面の `log`・`wait_log` で探す文字列と、zz の `src/` が書くログの書式を突き合わせる（テストだけが使う）。
//!
//! 場面は zz のログの文言に頼るので、`src/` で文言を変えて場面を直し忘れると、手元で流したときに初めて分かる
//! （流すには GPU が要り、CI では流さない）。CI で分かるよう、`src/` の `log::trace!` 〜 `log::error!` の最初の
//! 文字列（書式）を読み、場面の文字列がどれかの書式から出る行の一部になりうるかを調べる。`{…}` は何にでも合うと
//! みなすが、書式の文字に 1 つも合わない（`{…}` だけに合う）ものは、出うるとはみなさない。
//!
//! 見るのは書式のメッセージだけ。ログの行の頭（時刻・細かさ・モジュールの名前）や、上流の crate が書く行で待つ
//! 場面は、ここでは落ちる（そういう場面を足すなら、ここを広げる）

use std::fs;
use std::path::Path;

/// 書式の 1 文字か、`{…}`（何にでも合う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    Char(char),
    Any,
}

/// ログを書くマクロ（この直後の最初の文字列を書式として読む）
const MACROS: [&str; 5] = [
    "log::trace!(",
    "log::debug!(",
    "log::info!(",
    "log::warn!(",
    "log::error!(",
];

/// `dir` の下の `.rs` を全部読み、ログの書式を集める
pub fn log_formats(dir: &Path) -> Vec<Vec<Piece>> {
    let mut formats = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).unwrap();
                formats.extend(formats_in(&source).iter().map(|format| pieces(format)));
            }
        }
    }
    formats
}

/// ソースの中の、ログのマクロのあとの最初の文字列（書式）。`target:` などで始まるものは読まない
fn formats_in(source: &str) -> Vec<String> {
    let mut formats = Vec::new();
    for name in MACROS {
        let mut rest = source;
        while let Some(at) = rest.find(name) {
            rest = &rest[at + name.len()..];
            if let Some(format) = string_literal(rest.trim_start()) {
                formats.push(format);
            }
        }
    }
    formats
}

/// `text` の頭の文字列リテラル（`"…"`。エスケープを解く。行末の `\` は、次の行の頭の空白ごと飛ばす）。
/// 頭が `"` でなければ `None`
fn string_literal(text: &str) -> Option<String> {
    let mut chars = text.strip_prefix('"')?.chars().peekable();
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                '\n' => while chars.next_if(|ch| ch.is_whitespace()).is_some() {},
                other => value.push(other),
            },
            ch => value.push(ch),
        }
    }
    None
}

/// 書式を、文字と `{…}` の並びにする（`{{` `}}` は文字の `{` `}`）
pub fn pieces(format: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.next_if_eq(&'{').is_some() => pieces.push(Piece::Char('{')),
            '}' if chars.next_if_eq(&'}').is_some() => pieces.push(Piece::Char('}')),
            '{' => {
                while chars.next().is_some_and(|ch| ch != '}') {}
                pieces.push(Piece::Any);
            }
            ch => pieces.push(Piece::Char(ch)),
        }
    }
    pieces
}

/// `text` が、書式 `format` から出るどれかの行の一部（続いた部分）になりうるか。書式の文字に 1 つも合わない
/// （`{…}` だけに合う）なら、なりうるとはみなさない
pub fn can_contain(format: &[Piece], text: &str) -> bool {
    // 状態: 書式の何文字目まで合わせたか × 書式の文字に合ったことがあるか（`index * 2 + 合った`）
    let states = format.len() + 1;
    let mut active = vec![false; states * 2];
    // 行のどこからでも始められる
    for at in 0..states {
        active[at * 2] = true;
    }
    close(format, &mut active);
    for ch in text.chars() {
        let mut next = vec![false; states * 2];
        for at in 0..format.len() {
            for literal in [false, true] {
                if !active[at * 2 + usize::from(literal)] {
                    continue;
                }
                match format[at] {
                    Piece::Char(expected) if expected == ch => next[(at + 1) * 2 + 1] = true,
                    Piece::Char(_) => {}
                    Piece::Any => next[at * 2 + usize::from(literal)] = true,
                }
            }
        }
        close(format, &mut next);
        if !next.contains(&true) {
            return false;
        }
        active = next;
    }
    // 行のどこで終わってもよい。書式の文字に合ったことがあること
    (0..states).any(|at| active[at * 2 + 1])
}

/// `{…}` は空にも合うので、その先の状態にも進める
fn close(format: &[Piece], active: &mut [bool]) {
    for at in 0..format.len() {
        if format[at] == Piece::Any {
            for literal in [0, 1] {
                if active[at * 2 + literal] {
                    active[(at + 1) * 2 + literal] = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_format_after_the_log_macros() {
        let source = r#"
            log::debug!("find bar: match {} of {} selected at {}", a, b, c);
            log::info!(
                "not saved: {} was \"changed\" \
                 elsewhere",
                path
            );
            log::warn!(target: "x", "skipped");
            log::error!("{{literal}} {value:?}");
        "#;
        let mut formats = formats_in(source);
        formats.sort();
        assert_eq!(
            formats,
            [
                "find bar: match {} of {} selected at {}",
                "not saved: {} was \"changed\" elsewhere",
                "{{literal}} {value:?}",
            ]
        );
        assert_eq!(
            pieces("{{a}} {b:?}c"),
            [
                Piece::Char('{'),
                Piece::Char('a'),
                Piece::Char('}'),
                Piece::Char(' '),
                Piece::Any,
                Piece::Char('c'),
            ]
        );
    }

    #[test]
    fn matches_a_part_of_a_line_the_format_can_write() {
        let format = pieces("find bar: match {} of {} selected at {}");
        assert!(can_contain(
            &format,
            "find bar: match 2 of 3 selected at 20:9"
        ));
        assert!(can_contain(&format, "match 2 of 3"));
        assert!(can_contain(&format, "2 of 3 sel"));
        assert!(can_contain(&format, "of 3"));
        assert!(!can_contain(&format, "find bar: Match"));
        assert!(!can_contain(&format, "selected on"));
        // `{…}` は何にでも合う（`2 to 3` も 1 つの値になりうる。`find bar: 2` や `3 chosen` が 1 つの値ということもある）
        assert!(can_contain(&format, "find bar: match 2 to 3 of 4"));
        assert!(can_contain(&format, "find bar: 2 of 3 selected"));
        assert!(can_contain(&format, "find bar: match 2 of 3 chosen"));
        assert!(!can_contain(&format, "find bar: matched"));
        // 書式の文字に合わない（`{…}` だけに合う）ものは、出うるとはみなさない
        assert!(!can_contain(&pieces("{message}"), "anything"));
        assert!(!can_contain(&format, "20:9"));
        let saved = pieces("not saved: {} was changed elsewhere since it was read (read {:?})");
        assert!(can_contain(&saved, "sample.txt was changed elsewhere"));
    }
}
