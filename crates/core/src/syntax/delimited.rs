//! CSV / TSV を列ごとに色分けするための列分け（RFC 4180 準拠）。
//!
//! - ダブルクォートで囲まれたセルの中の区切り文字・改行は同じセルとして扱う。
//! - クォート内の `""` はエスケープされた `"` として扱う。
//! - クォートはセルの先頭にあるときだけ特別な意味を持つ（途中の `"` は普通の文字）。
//! - 区切り文字そのものには色を付けない。空のセルは色を付けない。
//!
//! 色分けは 1 行ずつ（[`Delimited`]。[`LineScanner`]）。行をまたぐのは「クォートの中の改行」だけなので、
//! 行頭の状態（[`RecordState`]）は「新しい行の始まり」か「何列目のクォートの中の続きか」で足りる。
//! 見えている行だけ・編集した行から後ろだけを読めばよく、テキスト全体を読み直さない。
//!
//! 区切り・クォート・改行はどれも ASCII なので、バイト単位で見ても UTF-8 の文字の途中で切ることはない。

use super::lines::{LineScanner, Scanned};
use crate::sheet::Delimiter;

const QUOTE: u8 = b'"';

/// CSV / TSV を 1 行ずつ列に分ける。色の種類は列の番号（0 始まり）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delimited {
    delimiter: u8,
}

impl Delimited {
    #[must_use]
    pub const fn new(delimiter: Delimiter) -> Self {
        Self {
            delimiter: delimiter.byte(),
        }
    }
}

/// 行頭の状態
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RecordState {
    /// 新しい行（レコード）の始まり
    #[default]
    Start,
    /// 前の行から、`column` 列目のクォートの中が続いている
    Quoted { column: usize },
}

impl LineScanner for Delimited {
    type State = RecordState;
    type ColorTag = usize;

    fn scan(&self, line: &str, state: RecordState) -> Scanned<usize, RecordState> {
        let bytes = line.as_bytes();
        let mut marks = Vec::new();
        let (mut column, mut in_quotes) = match state {
            RecordState::Start => (0, false),
            RecordState::Quoted { column } => (column, true),
        };
        let mut cell_start = 0;
        let mut emit = |start: usize, end: usize, column: usize| {
            if start < end {
                marks.push((start..end, column));
            }
        };
        let mut offset = 0;
        while offset < bytes.len() {
            let byte = bytes[offset];
            if in_quotes {
                if byte == QUOTE {
                    if bytes.get(offset + 1) == Some(&QUOTE) {
                        // `""` はエスケープ。2 文字目を読み飛ばす
                        offset += 1;
                    } else {
                        in_quotes = false;
                    }
                }
            } else if byte == QUOTE && offset == cell_start {
                in_quotes = true;
            } else if byte == self.delimiter {
                emit(cell_start, offset, column);
                column += 1;
                cell_start = offset + 1;
            }
            offset += 1;
        }
        emit(cell_start, bytes.len(), column);
        let next = if in_quotes {
            RecordState::Quoted { column }
        } else {
            RecordState::Start
        };
        Scanned { marks, next }
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::*;
    use crate::syntax::lines::{LineStates, runs};
    use crate::text::StringText;

    const COMMA: u8 = b',';
    const TAB: u8 = b'\t';

    /// 1 つのセル。`range` は UTF-8 のバイトオフセット、`column` は 0 始まりの列番号。
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Cell {
        range: Range<usize>,
        column: usize,
    }

    /// テキスト全体を一度にセルに分ける（正解の基準。1 行ずつの [`Delimited`] と比べる）。
    /// `delimiter` は ASCII の 1 文字（`,` か `\t`）。
    ///
    /// 区切り・クォート・改行はどれも ASCII なので、バイト単位で見ても
    /// UTF-8 の文字の途中で切ることはない。
    fn tokenize(text: &str, delimiter: u8) -> Vec<Cell> {
        const QUOTE: u8 = b'"';
        const NEWLINE: u8 = b'\n';

        let bytes = text.as_bytes();
        let mut cells = Vec::new();
        let mut cell_start = 0;
        let mut column = 0;
        let mut in_quotes = false;
        let mut offset = 0;

        let mut emit = |start: usize, end: usize, column: usize| {
            if start < end {
                cells.push(Cell {
                    range: start..end,
                    column,
                });
            }
        };

        while offset < bytes.len() {
            let byte = bytes[offset];
            if in_quotes {
                if byte == QUOTE {
                    if bytes.get(offset + 1) == Some(&QUOTE) {
                        // `""` はエスケープ。2 文字目を読み飛ばす。
                        offset += 1;
                    } else {
                        in_quotes = false;
                    }
                }
            } else if byte == QUOTE && offset == cell_start {
                in_quotes = true;
            } else if byte == delimiter {
                emit(cell_start, offset, column);
                column += 1;
                cell_start = offset + 1;
            } else if byte == NEWLINE {
                emit(cell_start, offset, column);
                column = 0;
                cell_start = offset + 1;
            }
            offset += 1;
        }
        emit(cell_start, bytes.len(), column);
        cells
    }

    /// セルを (セルの文字列, 列番号) にして比べやすくする。
    fn cells(text: &str, delimiter: u8) -> Vec<(&str, usize)> {
        tokenize(text, delimiter)
            .into_iter()
            .map(|cell| (&text[cell.range], cell.column))
            .collect()
    }

    #[test]
    fn simple_csv() {
        assert_eq!(
            cells("a,b,c\nd,e,f", COMMA),
            [("a", 0), ("b", 1), ("c", 2), ("d", 0), ("e", 1), ("f", 2)]
        );
    }

    #[test]
    fn empty_cells_produce_no_tokens() {
        assert_eq!(cells(",b,,d\n", COMMA), [("b", 1), ("d", 3)]);
        assert_eq!(tokenize("", COMMA), []);
    }

    #[test]
    fn comma_inside_quotes() {
        assert_eq!(cells("\"a,b\",c", COMMA), [("\"a,b\"", 0), ("c", 1)]);
    }

    #[test]
    fn escaped_quotes() {
        assert_eq!(
            cells("\"say \"\"hi\"\", ok\",x", COMMA),
            [("\"say \"\"hi\"\", ok\"", 0), ("x", 1)]
        );
        // クォート内が `""` だけのセル
        assert_eq!(cells("\"\"\"\",x", COMMA), [("\"\"\"\"", 0), ("x", 1)]);
    }

    #[test]
    fn newline_inside_cell_stays_in_column() {
        assert_eq!(
            cells("a,\"line1\nline2\",c\nd", COMMA),
            [("a", 0), ("\"line1\nline2\"", 1), ("c", 2), ("d", 0)]
        );
    }

    #[test]
    fn unclosed_quote_extends_cell_to_end() {
        assert_eq!(
            cells("a,\"open\nb,c", COMMA),
            [("a", 0), ("\"open\nb,c", 1)]
        );
    }

    #[test]
    fn quote_mid_cell_is_plain_char() {
        assert_eq!(
            cells("ab\"c,d\ne", COMMA),
            [("ab\"c", 0), ("d", 1), ("e", 0)]
        );
    }

    #[test]
    fn tsv() {
        assert_eq!(
            cells("a\tb,c\t\"x\ty\"\nd", TAB),
            [("a", 0), ("b,c", 1), ("\"x\ty\"", 2), ("d", 0)]
        );
    }

    #[test]
    fn byte_ranges_with_emoji() {
        assert_eq!(
            tokenize("😀,あ", COMMA),
            [
                Cell {
                    range: 0..4,
                    column: 0
                },
                Cell {
                    range: 5..8,
                    column: 1
                },
            ]
        );
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            /// セルは昇順で重ならず、空でなく、範囲が文字境界にある
            #[test]
            fn cells_are_sorted_disjoint_on_char_boundaries(text in "[a,\t\"\nあ😀]*", tab: bool) {
                let delimiter = if tab { TAB } else { COMMA };
                let cells = tokenize(&text, delimiter);
                for cell in &cells {
                    prop_assert!(cell.range.start < cell.range.end);
                    prop_assert!(text.is_char_boundary(cell.range.start));
                    prop_assert!(text.is_char_boundary(cell.range.end));
                }
                for pair in cells.windows(2) {
                    prop_assert!(pair[0].range.end <= pair[1].range.start);
                }
            }

            /// クォートのないテキストでは、セルの中に区切り文字も改行も入らない
            #[test]
            fn unquoted_cells_contain_no_delimiters(text in "[a,\nあ]*") {
                for cell in tokenize(&text, COMMA) {
                    prop_assert!(!text[cell.range].contains([',', '\n']));
                }
            }
        }
    }

    /// 1 行ずつ分けた列の番号（改行以外の各バイトの列。色のない所は `None`）
    fn columns_by_line(text: &str, delimiter: Delimiter) -> Vec<Option<usize>> {
        let scanner = Delimited::new(delimiter);
        let mut columns = vec![None; text.len()];
        let all = runs(
            &scanner,
            &mut LineStates::new(),
            &StringText::new(text),
            &(0..text.len()),
        );
        for (range, column) in all {
            for at in range {
                columns[at] = column;
            }
        }
        columns
    }

    /// 全体を一度に分けた列の番号（改行以外の各バイト）
    fn columns_at_once(text: &str, delimiter: u8) -> Vec<Option<usize>> {
        let mut columns = vec![None; text.len()];
        for cell in tokenize(text, delimiter) {
            for at in cell.range {
                columns[at] = Some(cell.column);
            }
        }
        // 1 行ずつでは改行に色を付けない（クォートの中の改行も）。比べるときは改行を除く
        for (at, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                columns[at] = None;
            }
        }
        columns
    }

    #[test]
    fn line_by_line_continues_quoted_cells_across_lines() {
        let scanner = Delimited::new(Delimiter::Comma);
        let first = scanner.scan("a,\"line1", RecordState::Start);
        assert_eq!(first.marks, [(0..1, 0), (2..8, 1)]);
        assert_eq!(first.next, RecordState::Quoted { column: 1 });
        let second = scanner.scan("line2\",c", first.next);
        assert_eq!(second.marks, [(0..6, 1), (7..8, 2)]);
        assert_eq!(second.next, RecordState::Start);
    }

    proptest::proptest! {
        /// 1 行ずつ分けても、全体を一度に分けたときと、改行以外のどの文字にも同じ列の番号が付く
        #[test]
        fn line_by_line_matches_whole_text(text in "[a,\t\"\nあ😀]*", tab: bool) {
            let (delimiter, byte) = if tab { (Delimiter::Tab, TAB) } else { (Delimiter::Comma, COMMA) };
            proptest::prop_assert_eq!(columns_by_line(&text, delimiter), columns_at_once(&text, byte));
        }
    }

    /// 1 行ずつ読む側も、空のセルには色の範囲を作らない（空の範囲を返さない）
    #[test]
    fn the_line_scanner_marks_nothing_for_empty_cells() {
        let scanner = Delimited::new(Delimiter::Comma);
        let marks = scanner.scan(",b,,d,", RecordState::Start).marks;
        assert_eq!(marks, [(1..2, 1), (4..5, 3)]);
        assert_eq!(scanner.scan("", RecordState::Start).marks, []);
    }
}
