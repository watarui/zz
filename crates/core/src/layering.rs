//! モジュールの層（依存の向き）のテストが使う、Rust のソースの小さな読み方。
//!
//! Core（`layering_tests`）と Shell（`src/layering_tests.rs`）の両方の層のテストが使う。ファイルは読まない
//! （読むのはテストの側。ここは受け取った文字列を調べる純粋関数だけ）。製品には入れない（`test-support`）。
//!
//! 見るのはコードだけ。コメント（doc コメントのリンクを含む）と文字列は、上の層の名前が出てきても
//! コードの依存にはならないので除く（[`code_only`]）。依存を増やさないよう、構文の解析は自前の小さなものにした。

fn is_identifier(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// コメントと文字列・文字のリテラルを空白にしたもの（改行は残すので、行番号は元のまま）
#[must_use]
pub fn code_only(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let at = |index: usize| chars.get(index).copied();
    let mut code = String::with_capacity(source.len());
    let blank = |code: &mut String, from: usize, to: usize| {
        for &c in chars.get(from..to.min(chars.len())).unwrap_or_default() {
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
            && let Some(hashes) = raw_string_hashes(&chars, index + 1)
        {
            // r"…" r#"…"#（b のあとも）。r#type のような識別子は `"` が続かないので当たらない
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

/// `#[cfg(test)]` を付けた項目（テストのモジュールの宣言と中身・テスト用の関数や `impl`・フィールド・文）を
/// 空白にしたもの。[`code_only`] を通したコードに使う（改行は残すので、行番号は元のまま）。
///
/// 項目の終わりは、属性のあとで括弧の外に出てくる最初の `;` か `,`（宣言・フィールド・文）、または最初の
/// `{` に対応する `}`（モジュール・関数・`impl`）。囲んでいる `}` に先に出会えば、その手前まで
/// （最後のフィールドなど）。型引数の `<…>` の中の `,` は項目の終わりにしない
#[must_use]
pub fn without_test_items(code: &str) -> String {
    const MARK: &str = "#[cfg(test)]";
    let mut kept = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(at) = rest.find(MARK) {
        kept.push_str(&rest[..at]);
        let item = &rest[at..];
        let end = MARK.len() + item_end(&item[MARK.len()..]);
        kept.extend(
            item[..end]
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' }),
        );
        rest = &item[end..];
    }
    kept.push_str(rest);
    kept
}

/// 属性のあとの項目が終わる位置（バイト）。[`without_test_items`] の決め方
fn item_end(item: &str) -> usize {
    // 丸・角・波の括弧の深さと、括弧の外の型引数（`<…>`）の深さ
    let mut depth = 0usize;
    let mut angles = 0usize;
    let mut previous = ' ';
    for (at, c) in item.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            '{' => {
                if depth == 0 && angles == 0 {
                    return at + matching_brace(&item[at..]);
                }
                depth += 1;
            }
            ')' | ']' | '}' if depth == 0 => return at,
            ')' | ']' | '}' => depth -= 1,
            '<' if depth == 0 => angles += 1,
            // `->` `=>` は型引数を閉じない
            '>' if depth == 0 && previous != '-' && previous != '=' => {
                angles = angles.saturating_sub(1);
            }
            ';' | ',' if depth == 0 && angles == 0 => return at + 1,
            _ => {}
        }
        previous = c;
    }
    item.len()
}

/// `{` から始まる `text` で、対応する `}` の次の位置（閉じていなければ末尾）
fn matching_brace(text: &str) -> usize {
    let mut depth = 0usize;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// `crate::` のあとの最初の名前（使っている crate の根のモジュール）と、その行番号。
/// `crate::{a::X, b}` はまとめて書いた名前をすべて。`crate::message!` のようなマクロは除く
/// （crate の根に出したマクロは、どの crate でも土台のモジュールのもの）
#[must_use]
pub fn crate_references(code: &str) -> Vec<(usize, String)> {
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

/// ソースで宣言した子のモジュール（`mod name;`）の名前。中身を書いたモジュール（`mod name { … }`）は除く
#[must_use]
pub fn declared_modules(source: &str) -> Vec<String> {
    code_only(source)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().skip_while(|&word| word != "mod");
            words.next()?;
            Some(words.next()?.strip_suffix(';')?.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// テストの項目は、モジュールの宣言・中身・関数・フィールド・文のどれでも消え、ほかは残る
    #[test]
    fn drops_items_marked_as_tests() {
        let code = "\
use crate::kept;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod tests { use crate::a; fn f() { crate::b(); } }
struct S {
    #[cfg(test)]
    told: Cell<Vec<(u8, crate::c::X)>>,
    kept: crate::k::Y,
    #[cfg(test)]
    last: crate::d::Z
}
impl S {
    #[cfg(test)]
    #[expect(clippy::x, reason = \"r\")]
    pub fn helper(&self) -> Vec<crate::e::W> { crate::f() }
    fn real(&self) { #[cfg(test)] crate::g(); crate::h(); }
}
";
        let kept = without_test_items(code);
        let names: Vec<String> = crate_references(&kept)
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        assert_eq!(names, ["kept", "k", "h"]);
        assert_eq!(
            kept.lines().count(),
            code.lines().count(),
            "行番号は元のまま"
        );
        assert!(!kept.contains("ui_tests"));
    }
}
