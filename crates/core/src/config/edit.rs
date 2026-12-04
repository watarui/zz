//! 設定ファイルの 1 つのキーだけを書き換える（テーマの選択などを画面から保存するため）。
//!
//! 利用者が書いたコメント・並び・ほかの値を残したいので、TOML を読み直して書き出すのではなく、行を置き換える。
//! 値は TOML の文字列として書く。

use std::fmt::Write as _;

/// `[section]` の `key` を `value`（TOML の文字列）にしたテキストを返す。
///
/// - 節の中にキーがあれば、その行の値だけを置き換える（行末のコメントは残す）
/// - 節はあるがキーがなければ、節の見出しの次の行に足す
/// - 節がなければ、末尾に節ごと足す
#[must_use]
pub fn set_string(text: &str, section: &str, key: &str, value: &str) -> String {
    let quoted = quote(value);
    let lines: Vec<&str> = text.split('\n').collect();
    let header = lines
        .iter()
        .position(|line| section_name(line).is_some_and(|name| name == section));
    let Some(header) = header else {
        let mut out = text.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&["[", section, "]\n", key, " = ", &quoted, "\n"].concat());
        return out;
    };
    let end = lines[header + 1..]
        .iter()
        .position(|line| section_name(line).is_some())
        .map_or(lines.len(), |offset| header + 1 + offset);
    let mut out: Vec<String> = lines.iter().map(ToString::to_string).collect();
    match (header + 1..end).find(|&row| key_of(lines[row]) == Some(key)) {
        Some(row) => out[row] = replace_value(lines[row], &quoted),
        None => out.insert(header + 1, format!("{key} = {quoted}")),
    }
    out.join("\n")
}

/// `[name]` の行なら名前
fn section_name(line: &str) -> Option<&str> {
    let line = line.trim();
    let inner = line.strip_prefix('[')?.split(']').next()?;
    (!line.starts_with("[[")).then(|| inner.trim())
}

/// `key = ...` の行ならキー（コメントの行は対象にしない）
fn key_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if line.starts_with('#') {
        return None;
    }
    let (key, _) = line.split_once('=')?;
    Some(key.trim())
}

/// 値を置き換え、行頭の空白と行末のコメントは残す
fn replace_value(line: &str, quoted: &str) -> String {
    let Some((key, rest)) = line.split_once('=') else {
        return line.to_string();
    };
    let comment = comment_start(rest).map(|start| {
        // コメントは、値の長さが変わってもなるべく同じ桁に置く（`= ` の空白 1 つと値のあと）
        let gap = start.saturating_sub(1 + quoted.len()).max(1);
        format!("{}{}", " ".repeat(gap), &rest[start..])
    });
    format!("{}= {quoted}{}", key, comment.unwrap_or_default())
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

    #[test]
    fn replaces_only_key_value_in_section_keeping_comments() {
        let text = "[theme]\nappearance = \"system\"\npreset = \"One\"                   # テーマ\n\n[editor]\npreset = \"x\"\n";
        assert_eq!(
            set_string(text, "theme", "preset", "Ayu Mirage"),
            "[theme]\nappearance = \"system\"\npreset = \"Ayu Mirage\"            # テーマ\n\n[editor]\npreset = \"x\"\n"
        );
    }

    /// 節の最後の行のキーも、次の節の手前までのものとして見つける
    #[test]
    fn finds_the_key_on_the_last_line_of_a_section() {
        let text = "[z]\n[theme]\npreset = \"One\"\n[editor]\n";
        assert_eq!(
            set_string(text, "theme", "preset", "x"),
            "[z]\n[theme]\npreset = \"x\"\n[editor]\n"
        );
    }

    /// 文字列の中の `\"` のあとの `#` はコメントでない
    #[test]
    fn escaped_quote_does_not_end_the_string() {
        let text = "[theme]\npreset = \"a\\\"#b\" # note\n";
        assert_eq!(
            set_string(text, "theme", "preset", "x"),
            // コメントの列はそろえたまま
            "[theme]\npreset = \"x\"     # note\n"
        );
    }

    /// `\\`（逃がした `\`）のあとの `"` は文字列を閉じる
    #[test]
    fn escaped_backslash_then_quote_ends_the_string() {
        let text = "[theme]\npreset = \"a\\\\\" # note\n";
        assert_eq!(
            set_string(text, "theme", "preset", "x"),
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
            set_string(text, "theme", "preset", "Ayu Dark"),
            "[theme]\npreset = \"Ayu Dark\"\n# preset = \"One\"\n"
        );
    }

    #[test]
    fn appends_section_at_end_when_missing() {
        assert_eq!(
            set_string("[editor]\nfont_size = 14.0", "theme", "preset", "One Light"),
            "[editor]\nfont_size = 14.0\n\n[theme]\npreset = \"One Light\"\n"
        );
        assert_eq!(
            set_string("", "theme", "preset", "One Light"),
            "[theme]\npreset = \"One Light\"\n"
        );
    }

    #[test]
    fn hash_inside_string_is_not_comment() {
        let text = "[theme]\npreset = \"a#b\" # c\n";
        assert_eq!(
            set_string(text, "theme", "preset", "d"),
            "[theme]\npreset = \"d\"   # c\n"
        );
    }

    proptest! {
        /// 書き換えたテキストを読むと、そのキーが指定した値になっている
        #[test]
        fn edited_value_can_be_parsed(value in "[ -~あ-ん]{0,20}", existing in prop::bool::ANY) {
            let text = if existing {
                "[window]\ncommand_bar = false\n\n[theme]\npreset = \"One\"  # c\n"
            } else {
                "[window]\ncommand_bar = false\n"
            };
            let edited = set_string(text, "theme", "preset", &value);
            let table: toml::Table = edited.parse().map_err(|e| TestCaseError::fail(format!("{e}")))?;
            let preset = table.get("theme").and_then(|t| t.get("preset")).and_then(|v| v.as_str());
            prop_assert_eq!(preset, Some(value.as_str()));
            let command_bar = table.get("window").and_then(|t| t.get("command_bar")).and_then(toml::Value::as_bool);
            prop_assert_eq!(command_bar, Some(false));
        }
    }
}
