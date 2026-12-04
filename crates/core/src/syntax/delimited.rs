//! CSV / TSV を列ごとに色分けするためのトークナイザ（RFC 4180 準拠）。
//!
//! - ダブルクォートで囲まれたセルの中の区切り文字・改行は同じセルとして扱う。
//! - クォート内の `""` はエスケープされた `"` として扱う。
//! - クォートはセルの先頭にあるときだけ特別な意味を持つ（途中の `"` は普通の文字）。
//! - 区切り文字そのものには色を付けない。空のセルはトークンを出さない。

use std::ops::Range;

pub const COMMA: u8 = b',';
pub const TAB: u8 = b'\t';

/// 1 つのセル。`range` は UTF-8 のバイトオフセット、`column` は 0 始まりの列番号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub range: Range<usize>,
    pub column: usize,
}

/// テキスト全体をセルに分ける。`delimiter` は ASCII の 1 文字（`,` か `\t`）。
///
/// 区切り・クォート・改行はどれも ASCII なので、バイト単位で見ても
/// UTF-8 の文字の途中で切ることはない。
#[must_use]
pub fn tokenize(text: &str, delimiter: u8) -> Vec<Cell> {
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

/// `cells`（[`tokenize`] の結果）のうち、`range` と重なるものを返す。
#[must_use]
pub fn overlapping<'a>(cells: &'a [Cell], range: &Range<usize>) -> &'a [Cell] {
    let first = cells.partition_point(|cell| cell.range.end <= range.start);
    let last = first + cells[first..].partition_point(|cell| cell.range.start < range.end);
    &cells[first..last]
}

#[cfg(test)]
mod tests {
    use super::*;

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
        use super::super::*;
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

    #[test]
    fn cells_overlapping_range() {
        let text = "aa,bb\ncc,dd";
        let all = tokenize(text, COMMA);
        let pick = |range: Range<usize>| -> Vec<&str> {
            overlapping(&all, &range)
                .iter()
                .map(|cell| &text[cell.range.clone()])
                .collect()
        };
        assert_eq!(pick(0..text.len()), ["aa", "bb", "cc", "dd"]);
        assert_eq!(pick(1..4), ["aa", "bb"]);
        // 区切りや改行だけの範囲は、どのセルとも重ならない
        assert_eq!(pick(2..3), [] as [&str; 0]);
        assert_eq!(pick(5..6), [] as [&str; 0]);
        assert_eq!(pick(6..7), ["cc"]);
        assert_eq!(pick(100..200), [] as [&str; 0]);
    }
}
