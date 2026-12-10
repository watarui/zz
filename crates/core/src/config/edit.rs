//! 設定ファイルの 1 つのキーだけを書き換える（テーマの選択・初期設定を画面から保存するため）。
//!
//! 利用者が書いたコメント・並び・ほかの値を残したいので、TOML を読み直して書き出すのではなく、行を置き換える。
//! 値は TOML の文字列として書く。
//!
//! 行を置き換えるので、どの行が何なのかを TOML として読み分ける（[`roles`]。何行にもわたる値の続きの行は
//! キーの行ではない。引用符つきのキー・ドット付きのキーも、同じキーとして見る）。それでも行の置き換えでは
//! 書けない書き方（いちばん上に `ui = { … }` と表を直に書いてある、など）があるので、書き換えたテキストを
//! 読み直して確かめ（[`verified`]）、狙ったとおりになっていなければ [`Edited::Unwritable`] を返す
//! （書くと読めなくなる設定ファイルを作らない）。

use std::fmt::Write as _;

/// 設定ファイルの 1 つのキーを書き換えた結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edited {
    /// 書き換えたテキスト（読み直すと、そのキーが指定した値になっている）
    Text(String),
    /// この書き方の設定ファイルは、行の置き換えでは書けない（書くと読めなくなるので、何も変えない）
    Unwritable,
}

impl Edited {
    /// 書き換えたテキスト（書けなければ `None`）
    #[must_use]
    pub fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            Self::Unwritable => None,
        }
    }
}

/// `[section]` の `key` を `value`（TOML の文字列）にしたテキストを返す。
///
/// - 節の中にキーがあれば、その行の値だけを置き換える（行末のコメントは残す）
/// - 節はあるがキーがなければ、節の見出しの次の行に足す
/// - 節の見出しがなく、いちばん上にドット付きのキー（`section.key = …`）があれば、その行の値を置き換える。
///   同じ節のほかのドット付きのキーがあれば、その並びに `section.key = …` を足す（節の見出しを足すと、同じ表を
///   2 度書くことになって読めなくなる）
/// - どれでもなければ、末尾に節ごと足す
#[must_use]
pub fn set_string(text: &str, section: &str, key: &str, value: &str) -> Edited {
    let lines: Vec<&str> = text.split('\n').collect();
    let roles = roles(&lines);
    let quoted = quote(value);
    let edited = match header_of(&roles, section) {
        Some(header) => written_in_section(&lines, &roles, header, key, &quoted),
        None => written_as_dotted(&lines, &roles, section, key, &quoted),
    };
    verified(text, edited, &[section, key], value)
}

/// いちばん上（どの節よりも前）の `key` を `value`（TOML の文字列）にしたテキストを返す。
///
/// - いちばん上にキーがあれば、その行の値だけを置き換える（行末のコメントは残す）。節の中の同じ名前のキーは変えない
/// - なければ、いちばん上の最後の行の次（ほかのキーがなければ、頭のコメントのあと）に 1 行足す。最初の節の見出しと、
///   そのすぐ上に付いたコメントよりは前。節が 1 つもなければ末尾に足す
/// - コメントにした行（`# key = …`）がいちばん上にあれば、そのすぐ上に足す（[`set_string`] と同じ並びになる）
///
/// 行末が CRLF のファイルでは、足す行も CRLF にする
#[must_use]
pub fn set_root_string(text: &str, key: &str, value: &str) -> Edited {
    let lines: Vec<&str> = text.split('\n').collect();
    let roles = roles(&lines);
    let quoted = quote(value);
    let edited = written_at_root(&lines, &roles, key, &quoted);
    verified(text, edited, &[key], value)
}

/// 節の中のキーを置き換える（キーがなければ、見出しの次の行に足す）
fn written_in_section(
    lines: &[&str],
    roles: &[Role],
    header: usize,
    key: &str,
    quoted: &str,
) -> String {
    let end = next_header(roles, header + 1);
    let mut out = owned(lines);
    match (header + 1..end).find(|&row| is_key(&roles[row], &[key])) {
        Some(row) => out[row] = replace_value(lines[row], quoted),
        None => out.insert(header + 1, format!("{key} = {quoted}{}", ending(lines))),
    }
    out.join("\n")
}

/// 節の見出しがないとき: いちばん上のドット付きのキーを置き換える・その並びに足す・末尾に節ごと足す
fn written_as_dotted(
    lines: &[&str],
    roles: &[Role],
    section: &str,
    key: &str,
    quoted: &str,
) -> String {
    let end = next_header(roles, 0);
    if let Some(row) = (0..end).find(|&row| is_key(&roles[row], &[section, key])) {
        let mut out = owned(lines);
        out[row] = replace_value(lines[row], quoted);
        return out.join("\n");
    }
    // 同じ節のほかのドット付きのキー（`ui.theme` など）があれば、その並びに続ける
    let sibling = (0..end).rev().find(|&row| match &roles[row] {
        Role::Key(path) => path.len() > 1 && path[0] == section,
        _ => false,
    });
    let ending = ending(lines);
    if let Some(row) = sibling {
        let mut out = owned(lines);
        out.insert(
            value_end(roles, row),
            format!("{section}.{key} = {quoted}{ending}"),
        );
        return out.join("\n");
    }
    let mut out = lines.join("\n");
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(ending);
        out.push('\n');
    }
    if !out.is_empty() {
        out.push_str(ending);
        out.push('\n');
    }
    let _ = write!(out, "[{section}]{ending}\n{key} = {quoted}{ending}\n");
    out
}

/// いちばん上のキーを置き換える（キーがなければ、いちばん上の最後の行の次に足す）
fn written_at_root(lines: &[&str], roles: &[Role], key: &str, quoted: &str) -> String {
    let end = next_header(roles, 0);
    let mut out = owned(lines);
    if let Some(row) = (0..end).find(|&row| is_key(&roles[row], &[key])) {
        out[row] = replace_value(lines[row], quoted);
        return out.join("\n");
    }
    let ending = ending(lines);
    let added = format!("{key} = {quoted}{ending}");
    let commented = (0..end).find(|&row| {
        matches!(roles[row], Role::Other) && commented_key_of(lines[row]) == Some(key)
    });
    if let Some(row) = commented {
        out.insert(row, added);
        return out.join("\n");
    }
    // 見出しのすぐ上に付いたコメントは、その節のものとして残す
    let mut at = end;
    while at > 0
        && at < lines.len()
        && matches!(roles[at - 1], Role::Other)
        && is_comment(lines[at - 1])
    {
        at -= 1;
    }
    while at > 0 && matches!(roles[at - 1], Role::Other) && lines[at - 1].trim().is_empty() {
        at -= 1;
    }
    let has_keys = roles[..at].iter().any(|role| matches!(role, Role::Key(_)));
    let mut rows = Vec::new();
    // 頭のコメントとは 1 行空ける（ほかのキーがあれば、その並びに続ける）
    if at > 0 && !has_keys {
        rows.push(ending.to_string());
    }
    rows.push(added);
    match lines.get(at) {
        // 続く見出し・コメントとは 1 行空ける
        Some(next) if !next.trim().is_empty() => rows.push(ending.to_string()),
        Some(_) => {}
        // 改行で終わっていないテキストの末尾に足すときは、前の行を閉じ、足した行も改行で終える
        None => {
            if let Some(last) = out.last_mut().filter(|last| !last.ends_with('\r')) {
                last.push_str(ending);
            }
            rows.push(String::new());
        }
    }
    out.splice(at..at, rows);
    out.join("\n")
}

/// 行が TOML で何を表しているか
#[derive(Debug, PartialEq, Eq)]
enum Role {
    /// 節の見出し（`[name]`。`[[name]]` は `array` が true）。`path` は引用符を外した名前の並び
    Header { path: Vec<String>, array: bool },
    /// `key = …` の行（`path` は引用符を外したキーの並び。読めなければ空）
    Key(Vec<String>),
    /// 何行にもわたる値（配列・何行にもわたる文字列）の続きの行
    Continuation,
    /// コメント・空行・読めない行
    Other,
}

/// 行ごとの役目。何行にもわたる値の中かどうかを数えながら見るので、配列の中の `[1, 2],` の行を節の見出しと
/// 取り違えない
fn roles(lines: &[&str]) -> Vec<Role> {
    let mut depth = Depth::default();
    lines
        .iter()
        .map(|line| {
            let role = if depth.inside() {
                Role::Continuation
            } else {
                role_of(line)
            };
            depth.advance(line);
            role
        })
        .collect()
}

/// 何行にもわたる値の続きでない行の役目
fn role_of(line: &str) -> Role {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Role::Other;
    }
    for (open, close, array) in [("[[", "]]", true), ("[", "]", false)] {
        if let Some(rest) = line.strip_prefix(open) {
            return match rest.split_once(close) {
                Some((name, _)) => Role::Header {
                    path: key_path(name),
                    array,
                },
                None => Role::Other,
            };
        }
    }
    match line.split_once('=') {
        Some((key, _)) => Role::Key(key_path(key)),
        None => Role::Other,
    }
}

/// 節 `section` の見出しの行（なければ `None`）
fn header_of(roles: &[Role], section: &str) -> Option<usize> {
    roles.iter().position(|role| match role {
        Role::Header { path, array } => !array && path.len() == 1 && path[0] == section,
        _ => false,
    })
}

/// `from` 行目から先の、最初の節の見出しの行（なければ行の数）
fn next_header(roles: &[Role], from: usize) -> usize {
    roles[from..]
        .iter()
        .position(|role| matches!(role, Role::Header { .. }))
        .map_or(roles.len(), |offset| from + offset)
}

/// その行が、この並びのキーの行か
fn is_key(role: &Role, path: &[&str]) -> bool {
    match role {
        Role::Key(found) => found.iter().map(String::as_str).eq(path.iter().copied()),
        _ => false,
    }
}

/// `row` 行目のキーの値が終わる行の次（何行にもわたる値なら、その続きの行の次）
fn value_end(roles: &[Role], row: usize) -> usize {
    row + 1
        + roles[row + 1..]
            .iter()
            .take_while(|role| matches!(role, Role::Continuation))
            .count()
}

/// 行を書き換えられるように持つ
fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

/// 足す行の行末（CRLF のファイルなら `\r`）
fn ending(lines: &[&str]) -> &'static str {
    if lines.iter().any(|line| line.ends_with('\r')) {
        "\r"
    } else {
        ""
    }
}

/// 何行にもわたる値の中かどうか（行をまたぐので、行を見るたびに進める）
#[derive(Default)]
struct Depth {
    /// 閉じていない `[`・`{` の数
    brackets: usize,
    /// 何行にもわたる文字列を開いた引用符（`"""` か `'''`）
    quotes: Option<u8>,
}

impl Depth {
    /// 何行にもわたる値の中か
    const fn inside(&self) -> bool {
        self.brackets > 0 || self.quotes.is_some()
    }

    /// 1 行を TOML として舐めて進める（コメントと文字列の中の括弧は数えない）
    fn advance(&mut self, line: &str) {
        let bytes = line.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if let Some(quote) = self.quotes {
                if bytes[at..].starts_with(&[quote; 3]) {
                    self.quotes = None;
                    at += 3;
                } else {
                    // 基本文字列（`"`）は `\` で次の 1 文字を逃がす
                    at += 1 + usize::from(quote == b'"' && bytes[at] == b'\\');
                }
                continue;
            }
            match bytes[at] {
                // ここから行末までコメント
                b'#' => return,
                quote @ (b'"' | b'\'') => {
                    if bytes[at..].starts_with(&[quote; 3]) {
                        self.quotes = Some(quote);
                        at += 3;
                    } else {
                        at = string_end(bytes, at, quote).unwrap_or(bytes.len());
                    }
                }
                b'[' | b'{' => {
                    self.brackets += 1;
                    at += 1;
                }
                b']' | b'}' => {
                    self.brackets = self.brackets.saturating_sub(1);
                    at += 1;
                }
                _ => at += 1,
            }
        }
    }
}

/// `at` の引用符で始まる文字列の、閉じる引用符の次の位置（その行で閉じていなければ `None`）
fn string_end(bytes: &[u8], at: usize, quote: u8) -> Option<usize> {
    let mut at = at + 1;
    while at < bytes.len() {
        match bytes[at] {
            // 基本文字列（`"`）は `\` で次の 1 文字を逃がす
            b'\\' if quote == b'"' => at += 2,
            byte if byte == quote => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// `a.b`・`"a b"`・`ui."language"` のようなキーを、引用符を外した名前の並びにする（読めなければ空）
fn key_path(key: &str) -> Vec<String> {
    let mut path = Vec::new();
    let mut rest = key.trim();
    loop {
        let (name, tail) = match rest.as_bytes().first().copied() {
            // 引用符つきの名前は、中身をそのまま名前にする（空白も名前の一部）
            Some(quote @ (b'"' | b'\'')) => {
                let Some(end) = string_end(rest.as_bytes(), 0, quote) else {
                    return Vec::new();
                };
                let name = &rest[1..end - 1];
                // 逃がした文字（`\n` など）のあるキーは、別のキーと取り違えないように読まない
                if name.contains('\\') {
                    return Vec::new();
                }
                (name.to_string(), &rest[end..])
            }
            Some(_) => {
                let (name, tail) = match rest.find('.') {
                    Some(dot) => (&rest[..dot], &rest[dot..]),
                    None => (rest, ""),
                };
                let name = name.trim_end();
                if name.is_empty() || !name.chars().all(bare_key_char) {
                    return Vec::new();
                }
                (name.to_string(), tail)
            }
            None => return Vec::new(),
        };
        path.push(name);
        let tail = tail.trim_start();
        let Some(next) = tail.strip_prefix('.') else {
            return if tail.is_empty() { path } else { Vec::new() };
        };
        rest = next.trim_start();
    }
}

/// 引用符で囲まない名前に使える字（TOML の bare key）
fn bare_key_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

/// 書き換えたテキストを読み直して確かめる。
///
/// 狙ったキーが指定した値になり、ほかの値が 1 つも変わっていなければ、そのテキスト。そうでなければ
/// [`Edited::Unwritable`]（行の置き換えでは書けない書き方だった）。元のテキストが TOML として読めないときは、
/// 確かめようがないので、書き換えたものをそのまま返す
fn verified(original: &str, edited: String, path: &[&str], value: &str) -> Edited {
    let Ok(before) = original.parse::<toml::Table>() else {
        return Edited::Text(edited);
    };
    let Ok(after) = edited.parse::<toml::Table>() else {
        return Edited::Unwritable;
    };
    if read_string(&after, path) != Some(value) {
        return Edited::Unwritable;
    }
    if without(before, path) != without(after, path) {
        return Edited::Unwritable;
    }
    Edited::Text(edited)
}

/// `path` のキーの文字列（表でない・文字列でないときは `None`）
fn read_string<'a>(table: &'a toml::Table, path: &[&str]) -> Option<&'a str> {
    let (last, parents) = path.split_last()?;
    let mut table = table;
    for name in parents {
        table = table.get(*name)?.as_table()?;
    }
    table.get(*last)?.as_str()
}

/// `path` のキーを抜いた中身（空になった親の表も抜く。節を足したことが、ほかの値の違いに見えないように）
fn without(mut table: toml::Table, path: &[&str]) -> toml::Table {
    let Some((name, rest)) = path.split_first() else {
        return table;
    };
    let Some(value) = table.remove(*name) else {
        return table;
    };
    if rest.is_empty() {
        return table;
    }
    // 表でない値（`ui = 1` など）からは、狙ったキーを抜けないので、そのまま残す
    let toml::Value::Table(inner) = value else {
        table.insert((*name).to_string(), value);
        return table;
    };
    let inner = without(inner, rest);
    if !inner.is_empty() {
        table.insert((*name).to_string(), toml::Value::Table(inner));
    }
    table
}

/// コメントだけの行か
fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// コメントにした `# key = ...` の行ならキー
fn commented_key_of(line: &str) -> Option<&str> {
    let line = line.trim_start().strip_prefix('#')?;
    let line = line.trim_start_matches('#').trim_start();
    if line.starts_with('#') {
        return None;
    }
    let (key, _) = line.split_once('=')?;
    Some(key.trim())
}

/// 値を置き換え、行頭の空白と行末のコメントは残す
fn replace_value(line: &str, quoted: &str) -> String {
    // CRLF の行末は、値のあとにコメントがなくても残す
    let (line, ending) = line
        .strip_suffix('\r')
        .map_or((line, ""), |line| (line, "\r"));
    let Some((key, rest)) = line.split_once('=') else {
        return format!("{line}{ending}");
    };
    let comment = comment_start(rest).map(|start| {
        // コメントは、値の長さが変わってもなるべく同じ桁に置く（`= ` の空白 1 つと値のあと）
        let gap = start.saturating_sub(1 + quoted.len()).max(1);
        format!("{}{}", " ".repeat(gap), &rest[start..])
    });
    format!("{}= {quoted}{}{ending}", key, comment.unwrap_or_default())
}

/// 値のあとのコメント（`#`）の位置。文字列の中の `#` は数えない
fn comment_start(rest: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in rest.char_indices() {
        match (quote, ch) {
            (Some('"'), '\\') if !escaped => {
                escaped = true;
                continue;
            }
            (Some(open), ch) if ch == open && !escaped => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, '#') => return Some(index),
            _ => {}
        }
        escaped = false;
    }
    None
}

/// TOML の基本文字列にする
fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// 書き換えたテキスト（この書き方では書けない、となったら落ちる）
    fn at_root(text: &str, key: &str, value: &str) -> String {
        match set_root_string(text, key, value) {
            Edited::Text(text) => text,
            Edited::Unwritable => panic!("いちばん上のキーを書けなかった: {text:?}"),
        }
    }

    /// 節の中のキーを書き換えたテキスト（この書き方では書けない、となったら落ちる）
    fn in_section(text: &str, section: &str, key: &str, value: &str) -> String {
        match set_string(text, section, key, value) {
            Edited::Text(text) => text,
            Edited::Unwritable => panic!("節のキーを書けなかった: {text:?}"),
        }
    }

    #[test]
    fn replaces_only_key_value_in_section_keeping_comments() {
        let text = "[theme]\nappearance = \"system\"\npreset = \"One\"                   # テーマ\n\n[editor]\npreset = \"x\"\n";
        assert_eq!(
            in_section(text, "theme", "preset", "Ayu Mirage"),
            "[theme]\nappearance = \"system\"\npreset = \"Ayu Mirage\"            # テーマ\n\n[editor]\npreset = \"x\"\n"
        );
    }

    /// 節の最後の行のキーも、次の節の手前までのものとして見つける
    #[test]
    fn finds_the_key_on_the_last_line_of_a_section() {
        let text = "[z]\n[theme]\npreset = \"One\"\n[editor]\n";
        assert_eq!(
            in_section(text, "theme", "preset", "x"),
            "[z]\n[theme]\npreset = \"x\"\n[editor]\n"
        );
    }

    /// 文字列の中の `\"` のあとの `#` はコメントでない
    #[test]
    fn escaped_quote_does_not_end_the_string() {
        let text = "[theme]\npreset = \"a\\\"#b\" # note\n";
        assert_eq!(
            in_section(text, "theme", "preset", "x"),
            // コメントの列はそろえたまま
            "[theme]\npreset = \"x\"     # note\n"
        );
    }

    /// `\\`（逃がした `\`）のあとの `"` は文字列を閉じる
    #[test]
    fn escaped_backslash_then_quote_ends_the_string() {
        let text = "[theme]\npreset = \"a\\\\\" # note\n";
        assert_eq!(
            in_section(text, "theme", "preset", "x"),
            "[theme]\npreset = \"x\"   # note\n"
        );
    }

    /// 制御文字は `\uXXXX` で書く
    #[test]
    fn control_characters_are_escaped() {
        assert_eq!(quote("a\u{1}"), "\"a\\u0001\"");
    }

    #[test]
    fn commented_out_key_is_added_not_replaced() {
        let text = "[theme]\n# preset = \"One\"\n";
        assert_eq!(
            in_section(text, "theme", "preset", "Ayu Dark"),
            "[theme]\npreset = \"Ayu Dark\"\n# preset = \"One\"\n"
        );
    }

    #[test]
    fn appends_section_at_end_when_missing() {
        assert_eq!(
            in_section("[editor]\nfont_size = 14.0", "theme", "preset", "One Light"),
            "[editor]\nfont_size = 14.0\n\n[theme]\npreset = \"One Light\"\n"
        );
        assert_eq!(
            in_section("", "theme", "preset", "One Light"),
            "[theme]\npreset = \"One Light\"\n"
        );
    }

    #[test]
    fn hash_inside_string_is_not_comment() {
        let text = "[theme]\npreset = \"a#b\" # c\n";
        assert_eq!(
            in_section(text, "theme", "preset", "d"),
            "[theme]\npreset = \"d\"   # c\n"
        );
    }

    /// CRLF のファイルでも、行末を保って値だけを置き換える
    #[test]
    fn keeps_crlf_when_replacing_in_a_section() {
        let text = "[theme]\r\npreset = \"One\"\r\nappearance = \"dark\" # c\r\n";
        assert_eq!(
            in_section(text, "theme", "preset", "x"),
            "[theme]\r\npreset = \"x\"\r\nappearance = \"dark\" # c\r\n"
        );
        assert_eq!(
            in_section(text, "theme", "appearance", "light"),
            "[theme]\r\npreset = \"One\"\r\nappearance = \"light\" # c\r\n"
        );
    }

    #[test]
    fn root_replaces_the_value_keeping_comments_and_other_lines() {
        let text = "# head\n\nkeymap = \"vim\"                   # Keys\nother = 1\n\n[ui]\nlanguage = \"en\"\n";
        assert_eq!(
            at_root(text, "keymap", "plain"),
            "# head\n\nkeymap = \"plain\"                 # Keys\nother = 1\n\n[ui]\nlanguage = \"en\"\n"
        );
    }

    /// 節の中の同じ名前のキーは変えず、いちばん上に足す
    #[test]
    fn root_does_not_touch_the_same_key_in_a_section() {
        let text = "[ui]\nkeymap = \"vim\"\n";
        assert_eq!(
            at_root(text, "keymap", "plain"),
            "keymap = \"plain\"\n\n[ui]\nkeymap = \"vim\"\n"
        );
        let text = "keymap = \"vim\"\n[ui]\nkeymap = \"vim\"\n[[rows]]\nkeymap = \"vim\"\n";
        assert_eq!(
            at_root(text, "keymap", "plain"),
            "keymap = \"plain\"\n[ui]\nkeymap = \"vim\"\n[[rows]]\nkeymap = \"vim\"\n"
        );
    }

    /// 行がなければ、頭のコメントのあと・最初の節の前に、空行で分けて足す
    #[test]
    fn root_adds_the_key_after_the_head_comments() {
        assert_eq!(
            at_root(
                "# head\n# more\n\n[ui]\nlanguage = \"en\"\n",
                "keymap",
                "plain"
            ),
            "# head\n# more\n\nkeymap = \"plain\"\n\n[ui]\nlanguage = \"en\"\n"
        );
        // 見出しのすぐ上に付いたコメントは、節と一緒に残す
        assert_eq!(
            at_root("# head\n\n# about ui\n[ui]\n", "keymap", "plain"),
            "# head\n\nkeymap = \"plain\"\n\n# about ui\n[ui]\n"
        );
        assert_eq!(
            at_root("# about ui\n[ui]\n", "keymap", "plain"),
            "keymap = \"plain\"\n\n# about ui\n[ui]\n"
        );
        // 表の並びの見出しも節として扱う
        assert_eq!(
            at_root("[[rows]]\na = 1\n", "keymap", "plain"),
            "keymap = \"plain\"\n\n[[rows]]\na = 1\n"
        );
    }

    /// ほかのキーがあれば、その並びの最後に続ける（何行にもわたる値を割らない）
    #[test]
    fn root_adds_the_key_after_the_other_root_keys() {
        assert_eq!(
            at_root("a = 1\nlist = [\n  1,\n]\n\n[ui]\n", "keymap", "plain"),
            "a = 1\nlist = [\n  1,\n]\nkeymap = \"plain\"\n\n[ui]\n"
        );
        assert_eq!(
            at_root("a = 1\n[ui]\n", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n\n[ui]\n"
        );
    }

    /// 節が 1 つもなければ末尾に足す
    #[test]
    fn root_appends_at_the_end_without_sections() {
        assert_eq!(at_root("", "keymap", "plain"), "keymap = \"plain\"\n");
        assert_eq!(
            at_root("a = 1\n", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n"
        );
        assert_eq!(
            at_root("a = 1", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n"
        );
        assert_eq!(
            at_root("# head\n", "keymap", "plain"),
            "# head\n\nkeymap = \"plain\"\n"
        );
        assert_eq!(
            at_root("a = 1\n\n\n", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n\n\n"
        );
    }

    /// コメントにした行は置き換えず、そのすぐ上に足す（節の中のコメントは見ない）
    #[test]
    fn root_adds_the_key_above_a_commented_out_line() {
        assert_eq!(
            at_root(
                "# head\n\n# keymap = \"vim\"   # Keys\n\n[ui]\n",
                "keymap",
                "plain"
            ),
            "# head\n\nkeymap = \"plain\"\n# keymap = \"vim\"   # Keys\n\n[ui]\n"
        );
        assert_eq!(
            at_root("#keymap=\"vim\"\n", "keymap", "plain"),
            "keymap = \"plain\"\n#keymap=\"vim\"\n"
        );
        assert_eq!(
            at_root("[ui]\n# keymap = \"vim\"\n", "keymap", "plain"),
            "keymap = \"plain\"\n\n[ui]\n# keymap = \"vim\"\n"
        );
        // 名前が途中まで同じだけのコメントは、別のキー
        assert_eq!(
            at_root("# keymap_extra = 1\n", "keymap", "plain"),
            "# keymap_extra = 1\n\nkeymap = \"plain\"\n"
        );
    }

    /// CRLF のファイルでは、置き換えた行も足した行も CRLF のまま
    #[test]
    fn root_keeps_crlf() {
        assert_eq!(
            at_root("keymap = \"vim\"\r\n\r\n[ui]\r\n", "keymap", "plain"),
            "keymap = \"plain\"\r\n\r\n[ui]\r\n"
        );
        assert_eq!(
            at_root("keymap = \"vim\" # Keys\r\n[ui]\r\n", "keymap", "plain"),
            "keymap = \"plain\" # Keys\r\n[ui]\r\n"
        );
        assert_eq!(
            at_root(
                "# head\r\n\r\n[ui]\r\nlanguage = \"en\"\r\n",
                "keymap",
                "plain"
            ),
            "# head\r\n\r\nkeymap = \"plain\"\r\n\r\n[ui]\r\nlanguage = \"en\"\r\n"
        );
        assert_eq!(
            at_root("[ui]\r\n", "keymap", "plain"),
            "keymap = \"plain\"\r\n\r\n[ui]\r\n"
        );
        assert_eq!(
            at_root("a = 1\r\nb = 2", "keymap", "plain"),
            "a = 1\r\nb = 2\r\nkeymap = \"plain\"\r\n"
        );
    }

    /// いちばん上のキーを読む（なければ `None`）
    fn root_str<'a>(table: &'a toml::Table, key: &str) -> Option<&'a str> {
        table.get(key).and_then(toml::Value::as_str)
    }

    /// 節の中のキーを読む（なければ `None`）
    fn section_str<'a>(table: &'a toml::Table, section: &str, key: &str) -> Option<&'a str> {
        table.get(section)?.get(key)?.as_str()
    }

    /// 節の見出しがなく、ドット付きのキー（`ui.language = "en"`）で書いてあれば、その行の値を置き換える
    /// （節の見出しを足すと、同じ表を 2 度書くことになって読めなくなる）
    #[test]
    fn writes_into_a_dotted_root_key() {
        let edited = in_section("ui.language = \"en\"\n", "ui", "language", "ja");
        assert_eq!(edited, "ui.language = \"ja\"\n");
        let table: toml::Table = edited.parse().expect(&edited);
        assert_eq!(section_str(&table, "ui", "language"), Some("ja"));
    }

    /// 同じ節のほかのドット付きのキーがあれば、その並びに足す（ここでも節の見出しは足せない）
    #[test]
    fn adds_a_dotted_key_next_to_its_siblings() {
        let edited = in_section(
            "# head\nui.theme = \"dark\"\n\n[editor]\nfont_size = 14.0\n",
            "ui",
            "language",
            "ja",
        );
        assert_eq!(
            edited,
            "# head\nui.theme = \"dark\"\nui.language = \"ja\"\n\n[editor]\nfont_size = 14.0\n"
        );
        let table: toml::Table = edited.parse().expect(&edited);
        assert_eq!(section_str(&table, "ui", "language"), Some("ja"));
        assert_eq!(section_str(&table, "ui", "theme"), Some("dark"));
    }

    /// 引用符つきのキー（`"keymap" = "vim"`）も同じキーとして見て、その行の値を置き換える
    /// （足すと、同じキーを 2 つ書いて読めなくなる）
    #[test]
    fn replaces_a_quoted_root_key() {
        let edited = at_root("\"keymap\" = \"vim\"\n", "keymap", "plain");
        assert_eq!(edited, "\"keymap\" = \"plain\"\n");
        let table: toml::Table = edited.parse().expect(&edited);
        assert_eq!(root_str(&table, "keymap"), Some("plain"));
        // 節の見出しと、節の中のキーの引用符も外して見る
        let edited = in_section("[\"theme\"]\n'preset' = \"zz\"\n", "theme", "preset", "One");
        assert_eq!(edited, "[\"theme\"]\n'preset' = \"One\"\n");
    }

    /// いちばん上の何行にもわたる配列の中の `[` で始まる行は、節の見出しではない（その中に足さない）
    #[test]
    fn adds_the_key_after_a_multiline_root_array() {
        let edited = at_root("rows = [\n  [1, 2],\n]\n[ui]\n", "keymap", "plain");
        assert_eq!(
            edited,
            "rows = [\n  [1, 2],\n]\nkeymap = \"plain\"\n\n[ui]\n"
        );
        let table: toml::Table = edited.parse().expect(&edited);
        assert_eq!(root_str(&table, "keymap"), Some("plain"));
    }

    /// 節の中の何行にもわたる配列の中の `[` で始まる行も、節の見出しではない（節の終わりと見ると、同じキーを
    /// 2 つ書いて読めなくなる）
    #[test]
    fn replaces_a_key_after_a_multiline_array_in_a_section() {
        let text = "[theme]\nrows = [\n  [1, 2],\n]\npreset = \"zz\"\n";
        let edited = in_section(text, "theme", "preset", "Ayu Dark");
        assert_eq!(
            edited,
            "[theme]\nrows = [\n  [1, 2],\n]\npreset = \"Ayu Dark\"\n"
        );
        let table: toml::Table = edited.parse().expect(&edited);
        assert_eq!(section_str(&table, "theme", "preset"), Some("Ayu Dark"));
    }

    /// 何行にもわたる文字列の中の行も、節の見出し・キーの行と取り違えない
    #[test]
    fn looks_past_a_multiline_string() {
        let text = "note = \"\"\"\n[ui]\nkeymap = \"inner\"\n\"\"\"\n\n[editor]\n";
        let edited = at_root(text, "keymap", "plain");
        assert_eq!(
            edited,
            "note = \"\"\"\n[ui]\nkeymap = \"inner\"\n\"\"\"\nkeymap = \"plain\"\n\n[editor]\n"
        );
        let table: toml::Table = edited.parse().expect(&edited);
        assert_eq!(root_str(&table, "keymap"), Some("plain"));
    }

    /// 行の置き換えでは書けない書き方（表を `{ … }` で直に書いてある）では、何も変えずに知らせる
    #[test]
    fn refuses_to_write_where_lines_cannot_be_replaced() {
        for text in [
            "ui = { language = \"en\" }\n",
            "ui = 1\n",
            "[[ui]]\nlanguage = 1\n",
        ] {
            assert_eq!(
                set_string(text, "ui", "language", "ja"),
                Edited::Unwritable,
                "{text:?}"
            );
        }
        for text in ["keymap.a = 1\n", "[[keymap]]\na = 1\n", "[keymap]\na = 1\n"] {
            assert_eq!(
                set_root_string(text, "keymap", "plain"),
                Edited::Unwritable,
                "{text:?}"
            );
        }
    }

    /// 元のテキストが TOML として読めないときは、確かめようがないので、行を置き換えたものをそのまま返す
    #[test]
    fn edits_an_unreadable_settings_file_without_checking() {
        assert_eq!(
            at_root("keymap = \"vim\"\nbroken = =\n", "keymap", "plain"),
            "keymap = \"plain\"\nbroken = =\n"
        );
    }

    proptest! {
        /// いちばん上のキーを書き換えたテキストを読むと、そのキーが指定した値になり、ほかの値（節の中の同じ名前の
        /// キーも）は変わらない。もう 1 度当てても変わらない。コメントの行は 1 つも減らない
        #[test]
        fn root_edit_can_be_parsed_and_touches_nothing_else(
            value in "[ -~あ-ん]{0,20}",
            head in prop::sample::select(vec!["", "# head\n", "# head\n\n", "\n"]),
            root in prop::sample::select(vec![
                "",
                "keymap = \"vim\"  # Keys\n",
                "other = 1\nkeymap = 'vim'\n",
                "other = 1\n",
                "# keymap = \"vim\"\n",
                "other = [\n  1,\n]\n",
                // 引用符つきのキー・ドット付きのキー・何行にもわたる値（`[` で始まる行を含む）
                "\"keymap\" = \"vim\"\n",
                "'keymap' = \"vim\"  # Keys\n",
                "ui.language = \"en\"\n",
                "rows = [\n  [1, 2],\n]\n",
                "note = \"\"\"\n[ui]\nkeymap = \"inner\"\n\"\"\"\n",
            ]),
            sections in prop::sample::select(vec![
                "",
                "[ui]\nkeymap = \"inner\"\n",
                "\n# about ui\n[ui]\nkeymap = \"inner\" # c\n\n[theme]\npreset = \"zz\"\n",
                "[[rows]]\nkeymap = \"inner\"\n",
                "[theme]\nrows = [\n  [1, 2],\n]\nkeymap = \"inner\"\n",
            ]),
            crlf in prop::bool::ANY,
        ) {
            let text = [head, root, sections].concat();
            let text = if crlf { text.replace('\n', "\r\n") } else { text };
            let crlf = text.contains('\r');
            // もとから読めない組み合わせ（同じキーを 2 度書いたものなど）は、ここでは見ない
            let Ok(before) = text.parse::<toml::Table>() else {
                return Ok(());
            };
            let edited = at_root(&text, "keymap", &value);
            let mut after: toml::Table = edited.parse().map_err(|e| TestCaseError::fail(format!("{e}: {edited:?}")))?;
            prop_assert_eq!(root_str(&after, "keymap"), Some(value.as_str()));
            // そのキーのほかは、読んだ結果が元と同じ
            let mut before = before;
            before.remove("keymap");
            after.remove("keymap");
            prop_assert_eq!(&after, &before);
            prop_assert_eq!(at_root(&edited, "keymap", &value), edited.clone());
            let comments = |text: &str| text.lines().filter(|line| line.trim_start().starts_with('#')).count();
            prop_assert_eq!(comments(&edited), comments(&text));
            // 行末は混ざらない
            if crlf {
                prop_assert!(!edited.replace("\r\n", "").contains('\n'), "{:?}", edited);
            } else {
                prop_assert!(!edited.contains('\r'));
            }
        }

        /// 節のキーを書き換えたテキストを読むと、そのキーが指定した値になり、ほかの値は変わらない
        /// （節の見出しがなく、ドット付きのキーで書いてあるときも）
        #[test]
        fn edited_value_can_be_parsed(value in "[ -~あ-ん]{0,20}", text in prop::sample::select(vec![
            "[window]\ncommand_bar = false\n",
            "[window]\ncommand_bar = false\n\n[theme]\npreset = \"One\"  # c\n",
            "theme.preset = \"One\"\n\n[window]\ncommand_bar = false\n",
            "theme.appearance = \"dark\"\n\n[window]\ncommand_bar = false\n",
            "[theme]\nrows = [\n  [1, 2],\n]\npreset = \"One\"\n\n[window]\ncommand_bar = false\n",
        ])) {
            let edited = in_section(text, "theme", "preset", &value);
            let table: toml::Table = edited.parse().map_err(|e| TestCaseError::fail(format!("{e}")))?;
            let preset = table.get("theme").and_then(|t| t.get("preset")).and_then(|v| v.as_str());
            prop_assert_eq!(preset, Some(value.as_str()));
            let command_bar = table.get("window").and_then(|t| t.get("command_bar")).and_then(toml::Value::as_bool);
            prop_assert_eq!(command_bar, Some(false));
        }
    }
}
