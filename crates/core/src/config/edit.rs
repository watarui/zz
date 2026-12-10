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

/// いちばん上（どの節よりも前）の `key` を `value`（TOML の文字列）にしたテキストを返す。
///
/// - いちばん上にキーがあれば、その行の値だけを置き換える（行末のコメントは残す）。節の中の同じ名前のキーは変えない
/// - なければ、いちばん上の最後の行の次（ほかのキーがなければ、頭のコメントのあと）に 1 行足す。最初の節の見出しと、
///   そのすぐ上に付いたコメントよりは前。節が 1 つもなければ末尾に足す
/// - コメントにした行（`# key = …`）がいちばん上にあれば、そのすぐ上に足す（[`set_string`] と同じ並びになる）
///
/// 行末が CRLF のファイルでは、足す行も CRLF にする
#[must_use]
pub fn set_root_string(text: &str, key: &str, value: &str) -> String {
    let quoted = quote(value);
    let lines: Vec<&str> = text.split('\n').collect();
    let end = lines
        .iter()
        .position(|line| is_header(line))
        .unwrap_or(lines.len());
    let mut out: Vec<String> = lines.iter().map(ToString::to_string).collect();
    if let Some(row) = (0..end).find(|&row| key_of(lines[row]) == Some(key)) {
        out[row] = replace_value(lines[row], &quoted);
        return out.join("\n");
    }
    let ending = if lines.iter().any(|line| line.ends_with('\r')) {
        "\r"
    } else {
        ""
    };
    let added = format!("{key} = {quoted}{ending}");
    if let Some(row) = (0..end).find(|&row| commented_key_of(lines[row]) == Some(key)) {
        out.insert(row, added);
        return out.join("\n");
    }
    // 見出しのすぐ上に付いたコメントは、その節のものとして残す
    let mut at = end;
    while at > 0 && at < lines.len() && is_comment(lines[at - 1]) {
        at -= 1;
    }
    while at > 0 && lines[at - 1].trim().is_empty() {
        at -= 1;
    }
    let has_keys = lines[..at].iter().any(|line| key_of(line).is_some());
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

/// 節の見出し（`[name]`）か、表の並びの見出し（`[[name]]`）の行か
fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// コメントだけの行か
fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// コメントにした `# key = ...` の行ならキー
fn commented_key_of(line: &str) -> Option<&str> {
    let line = line.trim_start().strip_prefix('#')?;
    key_of(line.trim_start_matches('#'))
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

    /// CRLF のファイルでも、行末を保って値だけを置き換える
    #[test]
    fn keeps_crlf_when_replacing_in_a_section() {
        let text = "[theme]\r\npreset = \"One\"\r\nappearance = \"dark\" # c\r\n";
        assert_eq!(
            set_string(text, "theme", "preset", "x"),
            "[theme]\r\npreset = \"x\"\r\nappearance = \"dark\" # c\r\n"
        );
        assert_eq!(
            set_string(text, "theme", "appearance", "light"),
            "[theme]\r\npreset = \"One\"\r\nappearance = \"light\" # c\r\n"
        );
    }

    #[test]
    fn root_replaces_the_value_keeping_comments_and_other_lines() {
        let text = "# head\n\nkeymap = \"vim\"                   # Keys\nother = 1\n\n[ui]\nlanguage = \"en\"\n";
        assert_eq!(
            set_root_string(text, "keymap", "plain"),
            "# head\n\nkeymap = \"plain\"                 # Keys\nother = 1\n\n[ui]\nlanguage = \"en\"\n"
        );
    }

    /// 節の中の同じ名前のキーは変えず、いちばん上に足す
    #[test]
    fn root_does_not_touch_the_same_key_in_a_section() {
        let text = "[ui]\nkeymap = \"vim\"\n";
        assert_eq!(
            set_root_string(text, "keymap", "plain"),
            "keymap = \"plain\"\n\n[ui]\nkeymap = \"vim\"\n"
        );
        let text = "keymap = \"vim\"\n[ui]\nkeymap = \"vim\"\n[[rows]]\nkeymap = \"vim\"\n";
        assert_eq!(
            set_root_string(text, "keymap", "plain"),
            "keymap = \"plain\"\n[ui]\nkeymap = \"vim\"\n[[rows]]\nkeymap = \"vim\"\n"
        );
    }

    /// 行がなければ、頭のコメントのあと・最初の節の前に、空行で分けて足す
    #[test]
    fn root_adds_the_key_after_the_head_comments() {
        assert_eq!(
            set_root_string(
                "# head\n# more\n\n[ui]\nlanguage = \"en\"\n",
                "keymap",
                "plain"
            ),
            "# head\n# more\n\nkeymap = \"plain\"\n\n[ui]\nlanguage = \"en\"\n"
        );
        // 見出しのすぐ上に付いたコメントは、節と一緒に残す
        assert_eq!(
            set_root_string("# head\n\n# about ui\n[ui]\n", "keymap", "plain"),
            "# head\n\nkeymap = \"plain\"\n\n# about ui\n[ui]\n"
        );
        assert_eq!(
            set_root_string("# about ui\n[ui]\n", "keymap", "plain"),
            "keymap = \"plain\"\n\n# about ui\n[ui]\n"
        );
        // 表の並びの見出しも節として扱う
        assert_eq!(
            set_root_string("[[rows]]\na = 1\n", "keymap", "plain"),
            "keymap = \"plain\"\n\n[[rows]]\na = 1\n"
        );
    }

    /// ほかのキーがあれば、その並びの最後に続ける（何行にもわたる値を割らない）
    #[test]
    fn root_adds_the_key_after_the_other_root_keys() {
        assert_eq!(
            set_root_string("a = 1\nlist = [\n  1,\n]\n\n[ui]\n", "keymap", "plain"),
            "a = 1\nlist = [\n  1,\n]\nkeymap = \"plain\"\n\n[ui]\n"
        );
        assert_eq!(
            set_root_string("a = 1\n[ui]\n", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n\n[ui]\n"
        );
    }

    /// 節が 1 つもなければ末尾に足す
    #[test]
    fn root_appends_at_the_end_without_sections() {
        assert_eq!(
            set_root_string("", "keymap", "plain"),
            "keymap = \"plain\"\n"
        );
        assert_eq!(
            set_root_string("a = 1\n", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n"
        );
        assert_eq!(
            set_root_string("a = 1", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n"
        );
        assert_eq!(
            set_root_string("# head\n", "keymap", "plain"),
            "# head\n\nkeymap = \"plain\"\n"
        );
        assert_eq!(
            set_root_string("a = 1\n\n\n", "keymap", "plain"),
            "a = 1\nkeymap = \"plain\"\n\n\n"
        );
    }

    /// コメントにした行は置き換えず、そのすぐ上に足す（節の中のコメントは見ない）
    #[test]
    fn root_adds_the_key_above_a_commented_out_line() {
        assert_eq!(
            set_root_string(
                "# head\n\n# keymap = \"vim\"   # Keys\n\n[ui]\n",
                "keymap",
                "plain"
            ),
            "# head\n\nkeymap = \"plain\"\n# keymap = \"vim\"   # Keys\n\n[ui]\n"
        );
        assert_eq!(
            set_root_string("#keymap=\"vim\"\n", "keymap", "plain"),
            "keymap = \"plain\"\n#keymap=\"vim\"\n"
        );
        assert_eq!(
            set_root_string("[ui]\n# keymap = \"vim\"\n", "keymap", "plain"),
            "keymap = \"plain\"\n\n[ui]\n# keymap = \"vim\"\n"
        );
        // 名前が途中まで同じだけのコメントは、別のキー
        assert_eq!(
            set_root_string("# keymap_extra = 1\n", "keymap", "plain"),
            "# keymap_extra = 1\n\nkeymap = \"plain\"\n"
        );
    }

    /// CRLF のファイルでは、置き換えた行も足した行も CRLF のまま
    #[test]
    fn root_keeps_crlf() {
        assert_eq!(
            set_root_string("keymap = \"vim\"\r\n\r\n[ui]\r\n", "keymap", "plain"),
            "keymap = \"plain\"\r\n\r\n[ui]\r\n"
        );
        assert_eq!(
            set_root_string("keymap = \"vim\" # Keys\r\n[ui]\r\n", "keymap", "plain"),
            "keymap = \"plain\" # Keys\r\n[ui]\r\n"
        );
        assert_eq!(
            set_root_string(
                "# head\r\n\r\n[ui]\r\nlanguage = \"en\"\r\n",
                "keymap",
                "plain"
            ),
            "# head\r\n\r\nkeymap = \"plain\"\r\n\r\n[ui]\r\nlanguage = \"en\"\r\n"
        );
        assert_eq!(
            set_root_string("[ui]\r\n", "keymap", "plain"),
            "keymap = \"plain\"\r\n\r\n[ui]\r\n"
        );
        assert_eq!(
            set_root_string("a = 1\r\nb = 2", "keymap", "plain"),
            "a = 1\r\nb = 2\r\nkeymap = \"plain\"\r\n"
        );
    }

    /// いちばん上のキーを読む（なければ `None`）
    fn root_str<'a>(table: &'a toml::Table, key: &str) -> Option<&'a str> {
        table.get(key).and_then(toml::Value::as_str)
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
            ]),
            sections in prop::sample::select(vec![
                "",
                "[ui]\nkeymap = \"inner\"\n",
                "\n# about ui\n[ui]\nkeymap = \"inner\" # c\n\n[theme]\npreset = \"zz\"\n",
                "[[rows]]\nkeymap = \"inner\"\n",
            ]),
            crlf in prop::bool::ANY,
        ) {
            let text = [head, root, sections].concat();
            let text = if crlf { text.replace('\n', "\r\n") } else { text };
            let crlf = text.contains('\r');
            let before: toml::Table = text.parse().map_err(|e| TestCaseError::fail(format!("{e}")))?;
            let edited = set_root_string(&text, "keymap", &value);
            let mut after: toml::Table = edited.parse().map_err(|e| TestCaseError::fail(format!("{e}: {edited:?}")))?;
            prop_assert_eq!(root_str(&after, "keymap"), Some(value.as_str()));
            // そのキーのほかは、読んだ結果が元と同じ
            let mut before = before;
            before.remove("keymap");
            after.remove("keymap");
            prop_assert_eq!(&after, &before);
            prop_assert_eq!(set_root_string(&edited, "keymap", &value), edited.clone());
            let comments = |text: &str| text.lines().filter(|line| line.trim_start().starts_with('#')).count();
            prop_assert_eq!(comments(&edited), comments(&text));
            // 行末は混ざらない
            if crlf {
                prop_assert!(!edited.replace("\r\n", "").contains('\n'), "{:?}", edited);
            } else {
                prop_assert!(!edited.contains('\r'));
            }
        }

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
