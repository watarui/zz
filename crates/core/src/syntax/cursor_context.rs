//! カーソル位置が「何か」を短く表す（CSV / TSV の列と見出し、JSON / YAML のパス）。ステータスバーに出す。
//!
//! 設計: 結果は文字列でなく [`CursorContext`] の enum で返し、文面は [`std::fmt::Display`] で作る。
//! JSON / YAML は tree-sitter で構文木を作って親をたどる（構文木を作るのは IO ではないので Core に置く）。

use std::fmt;

use tree_sitter::{Language, Node, Parser};

use super::SyntaxLanguage;
use super::delimited::{COMMA, TAB};

const QUOTE: u8 = b'"';
const NEWLINE: u8 = b'\n';

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CursorContext {
    /// CSV / TSV の列
    Column {
        /// 0 始まり
        index: usize,
        /// 見出しの行の同じ列。なければ（空なら）`None`
        header: Option<String>,
    },
    /// JSON / YAML のパス（`.items[3].name`）
    Path(String),
}

impl fmt::Display for CursorContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Column {
                index,
                header: Some(header),
            } => write!(f, "列 {}: {header}", index + 1),
            Self::Column {
                index,
                header: None,
            } => write!(f, "列 {}", index + 1),
            Self::Path(path) => f.write_str(path),
        }
    }
}

impl CursorContext {
    /// カーソル位置の説明を作る言語か
    #[must_use]
    pub fn supports(language: SyntaxLanguage) -> bool {
        matches!(
            language,
            SyntaxLanguage::Csv | SyntaxLanguage::Tsv | SyntaxLanguage::Json | SyntaxLanguage::Yaml
        )
    }

    /// `offset`（UTF-8 のバイトオフセット）の説明。対象外の言語や、説明できない位置なら `None`。
    /// `header_line` は CSV / TSV の見出しの行（0 始まり）
    #[must_use]
    pub fn describe(
        text: &str,
        language: SyntaxLanguage,
        offset: usize,
        header_line: usize,
    ) -> Option<Self> {
        match language {
            SyntaxLanguage::Csv => Some(column(text, COMMA, offset, header_line)),
            SyntaxLanguage::Tsv => Some(column(text, TAB, offset, header_line)),
            SyntaxLanguage::Json => path(text, &tree_sitter_json::LANGUAGE.into(), offset),
            SyntaxLanguage::Yaml => path(text, &tree_sitter_yaml::LANGUAGE.into(), offset),
            _ => None,
        }
    }
}

// --- CSV / TSV（ハイライトと同じ規則で数える） ---

fn column(text: &str, delimiter: u8, offset: usize, header_line: usize) -> CursorContext {
    let bytes = text.as_bytes();
    let index = column_at(bytes, delimiter, offset.min(bytes.len()));
    let header = line_start(bytes, header_line)
        .map(|start| fields(bytes, delimiter, start))
        .and_then(|mut headers| (index < headers.len()).then(|| headers.swap_remove(index)))
        .filter(|header| !header.is_empty());
    CursorContext::Column { index, header }
}

/// `offset` のある列。クォートの中の区切り文字・改行は数えない
fn column_at(bytes: &[u8], delimiter: u8, offset: usize) -> usize {
    let mut column = 0;
    let mut cell_start = 0;
    let mut in_quotes = false;
    let mut index = 0;
    while index < offset {
        let byte = bytes[index];
        if in_quotes {
            if byte == QUOTE {
                if bytes.get(index + 1) == Some(&QUOTE) {
                    index += 2;
                    continue;
                }
                in_quotes = false;
            }
        } else if byte == QUOTE && index == cell_start {
            in_quotes = true;
        } else if byte == delimiter {
            column += 1;
            cell_start = index + 1;
        } else if byte == NEWLINE {
            column = 0;
            cell_start = index + 1;
        }
        index += 1;
    }
    column
}

/// `line` 行目（0 始まり）の先頭。行がなければ `None`
fn line_start(bytes: &[u8], line: usize) -> Option<usize> {
    if line == 0 {
        return Some(0);
    }
    bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == NEWLINE)
        .nth(line - 1)
        .map(|(index, _)| index + 1)
}

/// `start` から始まる 1 レコードのセル（クォートを外し、改行を空白にして前後の空白を除く）
fn fields(bytes: &[u8], delimiter: u8, start: usize) -> Vec<String> {
    let finish = |current: &[u8]| {
        String::from_utf8_lossy(current)
            .replace('\n', " ")
            .trim()
            .to_string()
    };
    let mut fields = Vec::new();
    let mut current = Vec::new();
    let mut in_quotes = false;
    let mut at_cell_start = true;
    let mut index = start;
    while let Some(&byte) = bytes.get(index) {
        index += 1;
        if in_quotes {
            if byte == QUOTE {
                if bytes.get(index) == Some(&QUOTE) {
                    current.push(QUOTE);
                    index += 1;
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(byte);
            }
            continue;
        }
        if byte == QUOTE && at_cell_start {
            in_quotes = true;
            at_cell_start = false;
            continue;
        }
        at_cell_start = false;
        if byte == delimiter {
            fields.push(finish(&current));
            current.clear();
            at_cell_start = true;
        } else if byte == NEWLINE {
            break;
        } else {
            current.push(byte);
        }
    }
    fields.push(finish(&current));
    fields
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
        describe_with_header(marked, language, 0)
    }

    fn describe_with_header(
        marked: &str,
        language: SyntaxLanguage,
        header_line: usize,
    ) -> Option<String> {
        let offset = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        CursorContext::describe(&text, language, offset, header_line).map(|c| c.to_string())
    }

    #[expect(clippy::unnecessary_wraps, reason = "期待値を短く書くための補助")]
    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn csv_の列名() {
        let csv = SyntaxLanguage::Csv;
        assert_eq!(
            describe("日付,勤務 時間,備考\n1日,8:00,|在宅\n", csv),
            some("列 3: 備考")
        );
        assert_eq!(
            describe("日付,勤務 時間,備考\n1日,8:|00,在宅\n", csv),
            some("列 2: 勤務 時間")
        );
        assert_eq!(describe("|日付,時間\n", csv), some("列 1: 日付"));
        // 見出しにない列は番号だけ
        assert_eq!(describe("a,b\n1,2,|3\n", csv), some("列 3"));
    }

    #[test]
    fn csv_のクォート() {
        let csv = SyntaxLanguage::Csv;
        assert_eq!(
            describe(
                "\"名前, 姓\",\"説明\n(複数行)\",\"a \"\"b\"\"\"\nx,\"y,\nz\",|w\n",
                csv
            ),
            some("列 3: a \"b\"")
        );
        assert_eq!(
            describe("\"名前, 姓\",b\n\"x,|y\",z\n", csv),
            some("列 1: 名前, 姓")
        );
        assert_eq!(
            describe("\"説明\n(複数行)\",b\nx,|y\n", csv),
            some("列 2: b")
        );
        assert_eq!(
            describe("\"説明\n(複数行)\",b\n|x,y\n", csv),
            some("列 1: 説明 (複数行)")
        );
    }

    #[test]
    fn 見出しの行を変える() {
        let csv = "対象,2026年11月\n\n日付,勤務\n1日,|8:00\n";
        let language = SyntaxLanguage::Csv;
        assert_eq!(describe(csv, language), some("列 2: 2026年11月"));
        assert_eq!(describe_with_header(csv, language, 2), some("列 2: 勤務"));
        // 行がなければ番号だけ
        assert_eq!(describe_with_header(csv, language, 9), some("列 2"));
    }

    #[test]
    fn tsv() {
        assert_eq!(
            describe("a\tb\n1\t|2\n", SyntaxLanguage::Tsv),
            some("列 2: b")
        );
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
        assert!(CursorContext::supports(SyntaxLanguage::Yaml));
        assert_eq!(describe("a,b|", SyntaxLanguage::PlainText), None);
    }

    #[test]
    fn テキストの外の位置でも落ちない() {
        assert_eq!(
            CursorContext::describe("a,b", SyntaxLanguage::Csv, 99, 0).map(|c| c.to_string()),
            some("列 2: b")
        );
        assert_eq!(
            CursorContext::describe("[1]", SyntaxLanguage::Json, 99, 0),
            None
        );
    }
}
