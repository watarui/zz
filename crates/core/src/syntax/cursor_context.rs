//! カーソル位置が「何か」を短く表す（JSON / YAML のパス）。ステータスバーに出す。
//!
//! 設計: 結果は文字列でなく [`CursorContext`] の enum で返し、文面は [`std::fmt::Display`] で作る。
//! JSON / YAML は tree-sitter で構文木を作って親をたどる（構文木を作るのは IO ではないので Core に置く）。

use std::fmt;

use tree_sitter::{Language, Node, Parser};

use super::SyntaxLanguage;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CursorContext {
    /// JSON / YAML のパス（`.items[3].name`）
    Path(String),
}

impl fmt::Display for CursorContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => f.write_str(path),
        }
    }
}

impl CursorContext {
    /// カーソル位置の説明を作る言語か（CSV / TSV は、表の見出しや色で列が分かるので出さない）
    #[must_use]
    pub fn supports(language: SyntaxLanguage) -> bool {
        matches!(language, SyntaxLanguage::Json | SyntaxLanguage::Yaml)
    }

    /// `offset`（UTF-8 のバイトオフセット）の説明。対象外の言語や、説明できない位置なら `None`
    #[must_use]
    pub fn describe(text: &str, language: SyntaxLanguage, offset: usize) -> Option<Self> {
        match language {
            SyntaxLanguage::Json => path(text, &tree_sitter_json::LANGUAGE.into(), offset),
            SyntaxLanguage::Yaml => path(text, &tree_sitter_yaml::LANGUAGE.into(), offset),
            _ => None,
        }
    }
}

// --- JSON / YAML ---

const PAIRS: [&str; 3] = ["pair", "block_mapping_pair", "flow_pair"];
const SEQUENCES: [&str; 3] = ["array", "block_sequence", "flow_sequence"];

fn path(text: &str, language: &Language, offset: usize) -> Option<CursorContext> {
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    let tree = parser.parse(text, None)?;
    let offset = offset.min(text.len());
    let mut node = tree.root_node().descendant_for_byte_range(offset, offset)?;
    let mut segments = Vec::new();
    while let Some(parent) = node.parent() {
        if PAIRS.contains(&parent.kind()) {
            if let Some(key) = parent.child_by_field_name("key") {
                segments.push(key_segment(key.utf8_text(text.as_bytes()).ok()?));
            }
        } else if SEQUENCES.contains(&parent.kind())
            && let Some(index) = element_index(node, parent)
        {
            segments.push(format!("[{index}]"));
        }
        node = parent;
    }
    if segments.is_empty() {
        return None;
    }
    segments.reverse();
    let path = segments.concat();
    Some(CursorContext::Path(if path.starts_with('[') {
        format!(".{path}")
    } else {
        path
    }))
}

/// 配列の何番目の要素か（コメントは数えない）。要素の外（`,` の上など）なら `None`
fn element_index(node: Node<'_>, parent: Node<'_>) -> Option<usize> {
    let mut cursor = parent.walk();
    parent
        .named_children(&mut cursor)
        .filter(|child| child.kind() != "comment")
        .position(|child| child.id() == node.id())
}

/// キーの書き方: 記号や空白のないキーは `.key`、それ以外は `["key"]`
fn key_segment(raw: &str) -> String {
    let trimmed = raw.trim();
    let key = ['"', '\'']
        .iter()
        .find_map(|&quote| {
            trimmed
                .strip_prefix(quote)
                .and_then(|rest| rest.strip_suffix(quote))
        })
        .unwrap_or(trimmed);
    let plain = !key.is_empty()
        && !key
            .chars()
            .any(|c| c.is_whitespace() || ".[]\"'".contains(c));
    if plain {
        format!(".{key}")
    } else {
        format!("[\"{key}\"]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` の位置にカーソルを置いて説明を作る
    fn describe(marked: &str, language: SyntaxLanguage) -> Option<String> {
        let offset = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        CursorContext::describe(&text, language, offset).map(|c| c.to_string())
    }

    #[expect(clippy::unnecessary_wraps, reason = "期待値を短く書くための補助")]
    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn json_のパス() {
        let json = SyntaxLanguage::Json;
        assert_eq!(
            describe(
                r#"{"items": [{"id": 1}, {"name": "|zz", "tags": ["a", "b"]}], "勤務 時間": 3}"#,
                json
            ),
            some(".items[1].name")
        );
        assert_eq!(
            describe(r#"{"items": [{"id": 1}, {"tags": ["a", "|b"]}]}"#, json),
            some(".items[1].tags[1]")
        );
        assert_eq!(
            describe(r#"{"a": {"勤務 時間": |3}}"#, json),
            some(r#".a["勤務 時間"]"#)
        );
        assert_eq!(describe("[1, |2]", json), some(".[1]"));
        assert_eq!(describe(r#"|{"a": 1}"#, json), None);
    }

    #[test]
    fn yaml_のパス() {
        let yaml = SyntaxLanguage::Yaml;
        let text = "spec:\n  containers:\n    - name: web\n      image: |nginx\n    # comment\n    - name: db";
        assert_eq!(describe(text, yaml), some(".spec.containers[0].image"));
        let more = format!("{}\n      env: |x\n", text.replace('|', ""));
        assert_eq!(describe(&more, yaml), some(".spec.containers[1].env"));
        assert_eq!(describe("list: [a, |b]\n", yaml), some(".list[1]"));
        assert_eq!(
            describe("\"quoted key\": |v\n", yaml),
            some(r#".["quoted key"]"#)
        );
    }

    #[test]
    fn 対象外の言語() {
        assert!(!CursorContext::supports(SyntaxLanguage::Markdown));
        assert!(!CursorContext::supports(SyntaxLanguage::Csv));
        assert!(CursorContext::supports(SyntaxLanguage::Yaml));
        assert_eq!(describe("a,b|", SyntaxLanguage::PlainText), None);
        assert_eq!(describe("a,b|", SyntaxLanguage::Csv), None);
    }

    #[test]
    fn テキストの外の位置でも落ちない() {
        assert_eq!(
            CursorContext::describe("[1]", SyntaxLanguage::Json, 99),
            None
        );
    }
}
