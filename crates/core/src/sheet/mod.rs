//! CSV / TSV を表（行と列）として読むための索引と、セルの値の読み書き。
//!
//! テキストが正で、表はそこから作る索引にすぎない。[`Sheet`] はセルをテキストのバイト範囲で持ち、
//! 値の写しは作らない（セルは行の中で区切り 1 文字をはさんで並ぶので、終わりの位置だけを覚える）。
//! 編集は [`edit`] がテキストの置き換えとして返し、当てたあとのテキストから索引を作り直す。
//!
//! 行と列の決まり（RFC 4180 に沿う。[`crate::syntax::delimited`] の色分けと同じ読み方）:
//! - ダブルクォートで始まるセルは、閉じるクォートまでが 1 つのセル（中の区切り文字・改行もセルの中身）。
//!   中の `""` は `"` 1 文字。閉じていなければ末尾までが 1 つのセル。
//! - 行は改行（`\n`。テキストは LF に正規化して持つ）で区切る。末尾の改行の後ろは行にしない。
//!   空のテキストは、空のセル 1 つの行が 1 行。
//! - 行ごとにセルの数が違ってもよい。列の数は、いちばん長い行に合わせる。

pub mod a1;
pub mod dimensions;
pub mod edit;
pub mod filter;
pub mod follow;
pub mod found;
pub mod line_endings;
pub mod markdown;
pub mod measure;
pub mod resume;
pub mod shown;
pub mod sort_query;
pub mod summary;

use std::borrow::Cow;
use std::ops::Range;

use crate::encoding::BreakKind;

const QUOTE: u8 = b'"';
const NEWLINE: u8 = b'\n';

/// 区切り文字。CSV か TSV かの 2 つだけなので enum にした（任意の 1 バイトは受け取らない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Delimiter {
    Comma,
    Tab,
}

impl Delimiter {
    pub const ALL: [Self; 2] = [Self::Comma, Self::Tab];

    #[must_use]
    pub const fn byte(self) -> u8 {
        match self {
            Self::Comma => b',',
            Self::Tab => b'\t',
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Comma => ",",
            Self::Tab => "\t",
        }
    }
}

/// セルの位置（どちらも 0 始まり）。表計算ソフトと同じ名前（`B11`）との読み書きは [`a1`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellPos {
    pub row: usize,
    pub column: usize,
}

impl CellPos {
    #[must_use]
    pub const fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

/// セルの矩形（両端を含む）。[`Rect::new`] で左上と右下をそろえるので、`top <= bottom`・`left <= right`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

impl Rect {
    /// 2 つの角から作る（どちらが左上でもよい）
    #[must_use]
    pub fn new(a: CellPos, b: CellPos) -> Self {
        Self {
            top: a.row.min(b.row),
            left: a.column.min(b.column),
            bottom: a.row.max(b.row),
            right: a.column.max(b.column),
        }
    }

    #[must_use]
    pub const fn cell(pos: CellPos) -> Self {
        Self {
            top: pos.row,
            left: pos.column,
            bottom: pos.row,
            right: pos.column,
        }
    }

    #[must_use]
    pub const fn top(self) -> usize {
        self.top
    }

    #[must_use]
    pub const fn left(self) -> usize {
        self.left
    }

    #[must_use]
    pub const fn bottom(self) -> usize {
        self.bottom
    }

    #[must_use]
    pub const fn right(self) -> usize {
        self.right
    }

    #[must_use]
    pub const fn top_left(self) -> CellPos {
        CellPos::new(self.top, self.left)
    }

    /// 行の範囲（終わりを含まない）
    #[must_use]
    pub const fn rows(self) -> Range<usize> {
        self.top..self.bottom + 1
    }

    /// 列の範囲（終わりを含まない）
    #[must_use]
    pub const fn columns(self) -> Range<usize> {
        self.left..self.right + 1
    }

    #[must_use]
    pub const fn contains(self, pos: CellPos) -> bool {
        self.top <= pos.row
            && pos.row <= self.bottom
            && self.left <= pos.column
            && pos.column <= self.right
    }

    /// セルの数
    #[must_use]
    pub const fn area(self) -> usize {
        (self.bottom - self.top + 1) * (self.right - self.left + 1)
    }
}

/// テキストを行と列に分けた索引。
///
/// 不変条件（[`Sheet::parse`] からしか作れないので常に成り立つ）:
/// - 行は 1 行以上、どの行もセルは 1 つ以上。
/// - 行の中のセルは区切り 1 バイトをはさんで並び、行は改行 1 バイトをはさんで並ぶ
///   （セルの範囲を区切りと改行でつなぐと、元のテキストに戻る）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    delimiter: Delimiter,
    /// セルの終わりのオフセット（行の順、行の中では列の順）
    ends: Vec<usize>,
    /// 行の最初のセルが `ends` の何番目か。末尾に番兵（`ends.len()`）を置く
    firsts: Vec<usize>,
    /// 行の先頭のオフセット
    starts: Vec<usize>,
    columns: usize,
    /// テキストのバイト数
    len: usize,
    quotes: Quotes,
}

/// クォートがすべて閉じているか。
///
/// 閉じていないと、最後のセルがテキストの末尾までを飲み込む。その後ろに行やセルを足しても同じセルの
/// 中身になってしまうので、表としての編集はできない（テキストとして直してもらう）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Quotes {
    Closed,
    Unclosed,
}

impl Sheet {
    /// テキスト全体を読んで索引を作る
    #[must_use]
    pub fn parse(text: &str, delimiter: Delimiter) -> Self {
        let bytes = text.as_bytes();
        let separator = delimiter.byte();
        let mut ends = Vec::new();
        let mut firsts = vec![0];
        let mut starts = vec![0];
        let mut cell_start = 0;
        let mut in_quotes = false;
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
            } else if byte == separator {
                ends.push(offset);
                cell_start = offset + 1;
            } else if byte == NEWLINE {
                ends.push(offset);
                firsts.push(ends.len());
                starts.push(offset + 1);
                cell_start = offset + 1;
            }
            offset += 1;
        }
        if starts.len() > 1 && starts.last() == Some(&bytes.len()) {
            // 末尾の改行の後ろは行にしない
            firsts.pop();
            starts.pop();
        } else {
            ends.push(bytes.len());
        }
        firsts.push(ends.len());
        let columns = firsts
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .max()
            .unwrap_or(1);
        Self {
            delimiter,
            ends,
            firsts,
            starts,
            columns,
            len: bytes.len(),
            quotes: if in_quotes {
                Quotes::Unclosed
            } else {
                Quotes::Closed
            },
        }
    }

    /// クォートがすべて閉じているか（閉じていなければ、表としては編集しない）
    #[must_use]
    pub fn quotes(&self) -> Quotes {
        self.quotes
    }

    #[must_use]
    pub fn delimiter(&self) -> Delimiter {
        self.delimiter
    }

    /// 行の数（1 以上）
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.starts.len()
    }

    /// 列の数（いちばん長い行のセルの数。1 以上）
    #[must_use]
    pub fn column_count(&self) -> usize {
        self.columns
    }

    /// テキストのバイト数
    #[must_use]
    pub fn text_len(&self) -> usize {
        self.len
    }

    /// テキストが改行で終わっているか（行を足すときに、同じ終わり方を保つ）
    #[must_use]
    pub fn ends_with_newline(&self) -> bool {
        self.ends.last().is_some_and(|&end| end < self.len)
    }

    /// その行のセルの数（行がなければ 0）
    #[must_use]
    pub fn row_cell_count(&self, row: usize) -> usize {
        let next = row.checked_add(1).and_then(|next| self.firsts.get(next));
        match (self.firsts.get(row), next) {
            (Some(first), Some(next)) => next - first,
            _ => 0,
        }
    }

    /// 行の先頭のオフセット（行がなければ `None`）
    #[must_use]
    pub fn row_start(&self, row: usize) -> Option<usize> {
        self.starts.get(row).copied()
    }

    /// 行の範囲（末尾の改行は含まない）
    #[must_use]
    pub fn row_range(&self, row: usize) -> Option<Range<usize>> {
        let start = self.row_start(row)?;
        let last = self.firsts.get(row + 1)?.checked_sub(1)?;
        Some(start..*self.ends.get(last)?)
    }

    /// セルの範囲（クォートも含む、テキストにあるそのまま）。行にその列がなければ `None`
    #[must_use]
    pub fn cell_range(&self, pos: CellPos) -> Option<Range<usize>> {
        if pos.column >= self.row_cell_count(pos.row) {
            return None;
        }
        let index = self.firsts.get(pos.row)? + pos.column;
        let end = *self.ends.get(index)?;
        let start = if pos.column == 0 {
            self.row_start(pos.row)?
        } else {
            self.ends.get(index - 1)? + 1
        };
        Some(start..end)
    }

    /// セルの値（クォートを外したもの）。行にその列がなければ空
    #[must_use]
    pub fn value<'a>(&self, text: &'a str, pos: CellPos) -> Cow<'a, str> {
        self.cell_range(pos)
            .and_then(|range| text.get(range))
            .map_or(Cow::Borrowed(""), unquote)
    }

    /// カーソルを置く位置: セルの先頭。行にその列がなければ行の末尾、行がなければテキストの末尾
    #[must_use]
    pub fn offset_of(&self, pos: CellPos) -> usize {
        self.cell_range(pos).map_or_else(
            || self.row_range(pos.row).map_or(self.len, |range| range.end),
            |range| range.start,
        )
    }

    /// オフセットを含むセル。区切りはその前のセル、改行はその行の最後のセルに含める（total function）
    #[must_use]
    pub fn locate(&self, offset: usize) -> CellPos {
        let row = self
            .starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let first = self.firsts.get(row).copied().unwrap_or(0);
        let next = self.firsts.get(row + 1).copied().unwrap_or(first + 1);
        let cells = self.ends.get(first..next).unwrap_or_default();
        let column = cells
            .partition_point(|&end| end < offset)
            .min(cells.len().saturating_sub(1));
        CellPos::new(row, column)
    }

    /// 表の中に収めた位置
    #[must_use]
    pub fn clamp(&self, pos: CellPos) -> CellPos {
        CellPos::new(
            pos.row.min(self.row_count() - 1),
            pos.column.min(self.column_count() - 1),
        )
    }

    /// 右下の角
    #[must_use]
    pub fn last(&self) -> CellPos {
        CellPos::new(self.row_count() - 1, self.column_count() - 1)
    }
}

/// 1 行（改行を含まないテキスト）をセルの範囲（行の先頭からのバイトオフセット。クォートも含む）に分ける。
/// 読み方は [`Sheet::parse`] と同じ。クォートが行の中で閉じていなければ（セルの中の改行で、次の行へ続く）`None`。
/// 改行を含むテキストも `None`
#[must_use]
pub fn line_cells(line: &str, delimiter: Delimiter) -> Option<Vec<Range<usize>>> {
    let sheet = Sheet::parse(line, delimiter);
    if sheet.quotes() == Quotes::Unclosed || line.contains('\n') {
        return None;
    }
    Some(
        (0..sheet.row_cell_count(0))
            .filter_map(|column| sheet.cell_range(CellPos::new(0, column)))
            .collect(),
    )
}

/// セルの生の文字列（テキストにあるそのまま）から値を取り出す。
///
/// クォートで始まっていれば外し、中の `""` を `"` にする。閉じるクォートの後ろに文字が続いていたら、
/// そのまま値につなげる（壊れた入力でも何かを返す total function）。
#[must_use]
pub(crate) fn unquote(raw: &str) -> Cow<'_, str> {
    let Some(inner) = raw.strip_prefix('"') else {
        return Cow::Borrowed(raw);
    };
    let mut value = String::with_capacity(inner.len());
    let mut rest = inner;
    while let Some(at) = rest.find('"') {
        value.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(escaped) = after.strip_prefix('"') {
            value.push('"');
            rest = escaped;
        } else {
            // 閉じるクォート。後ろに続く文字はそのまま
            value.push_str(after);
            return Cow::Owned(value);
        }
    }
    // 閉じていない
    value.push_str(rest);
    Cow::Owned(value)
}

/// 値をセルに書ける形にする。区切り文字・クォート・改行を含むときだけクォートで囲む
#[must_use]
pub(crate) fn quote(value: &str, delimiter: Delimiter) -> Cow<'_, str> {
    let needs_quotes = value
        .bytes()
        .any(|byte| byte == delimiter.byte() || byte == QUOTE || byte == NEWLINE || byte == b'\r');
    if !needs_quotes {
        return Cow::Borrowed(value);
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for ch in value.chars() {
        if ch == '"' {
            quoted.push('"');
        }
        quoted.push(ch);
    }
    quoted.push('"');
    Cow::Owned(quoted)
}

/// 改行ごとの種類（行の区切りかセルの中か）を、出てきた順に。読み方は [`Sheet::parse`] と同じ
/// （クォートはセルの先頭でだけ開き、`""` はエスケープ）。区切り文字がなければ、すべて行の区切り
#[must_use]
pub(crate) fn line_breaks(text: &str, delimiter: Option<Delimiter>) -> Vec<BreakKind> {
    let Some(delimiter) = delimiter else {
        return vec![BreakKind::Line; crate::encoding::line_ending::break_count(text)];
    };
    let bytes = text.as_bytes();
    let separator = delimiter.byte();
    let mut kinds = Vec::new();
    let mut cell_start = 0;
    let mut in_quotes = false;
    let mut offset = 0;
    while offset < bytes.len() {
        let byte = bytes[offset];
        if in_quotes {
            if byte == QUOTE {
                if bytes.get(offset + 1) == Some(&QUOTE) {
                    offset += 1;
                } else {
                    in_quotes = false;
                }
            } else if byte == NEWLINE {
                kinds.push(BreakKind::InCell);
            }
        } else if byte == QUOTE && offset == cell_start {
            in_quotes = true;
        } else if byte == separator {
            cell_start = offset + 1;
        } else if byte == NEWLINE {
            kinds.push(BreakKind::Line);
            cell_start = offset + 1;
        }
        offset += 1;
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// 行ごとのセルの値
    pub(super) fn values(text: &str, delimiter: Delimiter) -> Vec<Vec<String>> {
        let sheet = Sheet::parse(text, delimiter);
        (0..sheet.row_count())
            .map(|row| {
                (0..sheet.row_cell_count(row))
                    .map(|column| sheet.value(text, CellPos::new(row, column)).into_owned())
                    .collect()
            })
            .collect()
    }

    fn csv(text: &str) -> Vec<Vec<String>> {
        values(text, Delimiter::Comma)
    }

    #[test]
    fn splits_into_rows_and_columns() {
        assert_eq!(csv("a,b\nc,d"), [["a", "b"], ["c", "d"]]);
        let sheet = Sheet::parse("a,b\nc,d", Delimiter::Comma);
        assert_eq!((sheet.row_count(), sheet.column_count()), (2, 2));
        assert_eq!(sheet.cell_range(CellPos::new(1, 1)), Some(6..7));
        assert_eq!(sheet.row_range(0), Some(0..3));
        assert_eq!(sheet.cell_range(CellPos::new(0, 2)), None);
        assert_eq!(sheet.cell_range(CellPos::new(2, 0)), None);
    }

    #[test]
    fn counts_empty_cells() {
        assert_eq!(csv(",b,,"), [["", "b", "", ""]]);
        assert_eq!(csv("a,\n,b"), [["a", ""], ["", "b"]]);
    }

    #[test]
    fn no_row_after_trailing_newline() {
        assert_eq!(csv("a\n"), [["a"]]);
        assert_eq!(csv("a\n\n"), [vec!["a"], vec![""]]);
        assert_eq!(csv("\n"), [[""]]);
        assert!(Sheet::parse("a\n", Delimiter::Comma).ends_with_newline());
        assert!(!Sheet::parse("a", Delimiter::Comma).ends_with_newline());
    }

    #[test]
    fn empty_text_is_one_empty_cell() {
        let sheet = Sheet::parse("", Delimiter::Comma);
        assert_eq!((sheet.row_count(), sheet.column_count()), (1, 1));
        assert_eq!(sheet.cell_range(CellPos::default()), Some(0..0));
        assert!(!sheet.ends_with_newline());
    }

    #[test]
    fn column_count_matches_longest_row() {
        let sheet = Sheet::parse("a\nb,c,d\ne,f", Delimiter::Comma);
        assert_eq!(sheet.column_count(), 3);
        assert_eq!(
            [
                sheet.row_cell_count(0),
                sheet.row_cell_count(1),
                sheet.row_cell_count(2)
            ],
            [1, 3, 2]
        );
        assert_eq!(sheet.row_cell_count(3), 0);
        assert_eq!(sheet.value("a\nb,c,d\ne,f", CellPos::new(0, 2)), "");
    }

    #[test]
    fn quoted_delimiters_and_newlines_stay_in_cell() {
        assert_eq!(csv("\"a,b\",c"), [["a,b", "c"]]);
        assert_eq!(
            csv("a,\"l1\nl2\",c\nd"),
            [vec!["a", "l1\nl2", "c"], vec!["d"]]
        );
        assert_eq!(
            csv("\"say \"\"hi\"\"\",x"),
            [["say \"hi\"", "x"]],
            "クォートの中の \"\" は \" 1 文字"
        );
    }

    #[test]
    fn unclosed_quote_extends_cell_to_end() {
        assert_eq!(csv("a,\"open\nb,c"), [["a", "open\nb,c"]]);
        let quotes = |text| Sheet::parse(text, Delimiter::Comma).quotes();
        assert_eq!(quotes("a,\"open\nb,c"), Quotes::Unclosed);
        assert_eq!(quotes("a,\"closed\"\nb,c"), Quotes::Closed);
        assert_eq!(quotes("a,\"say \"\"hi\"\"\""), Quotes::Closed);
    }

    #[test]
    fn quote_mid_cell_is_literal() {
        assert_eq!(csv("ab\"c,d"), [["ab\"c", "d"]]);
    }

    #[test]
    fn tsv_splits_on_tabs() {
        assert_eq!(
            values("a\tb,c\t\"x\ty\"", Delimiter::Tab),
            [["a", "b,c", "x\ty"]]
        );
    }

    #[test]
    fn locates_cell_from_offset() {
        let sheet = Sheet::parse("ab,c\nd,,e\n", Delimiter::Comma);
        let at = |offset| {
            let pos = sheet.locate(offset);
            (pos.row, pos.column)
        };
        assert_eq!(at(0), (0, 0));
        assert_eq!(at(2), (0, 0), "区切りは前のセル");
        assert_eq!(at(3), (0, 1));
        assert_eq!(at(4), (0, 1), "改行はその行の最後のセル");
        assert_eq!(at(5), (1, 0));
        assert_eq!(at(7), (1, 1), "空のセル");
        assert_eq!(at(8), (1, 2));
        assert_eq!(at(100), (1, 2), "末尾より後ろは最後のセル");
    }

    #[test]
    fn cursor_offset_for_cell() {
        let sheet = Sheet::parse("ab,c\nd", Delimiter::Comma);
        assert_eq!(sheet.offset_of(CellPos::new(0, 1)), 3);
        assert_eq!(
            sheet.offset_of(CellPos::new(1, 1)),
            6,
            "列がなければ行の末尾"
        );
        assert_eq!(
            sheet.offset_of(CellPos::new(9, 0)),
            6,
            "行がなければテキストの末尾"
        );
    }

    #[test]
    fn extracts_values() {
        assert_eq!(unquote("abc"), "abc");
        assert_eq!(unquote("\"a,b\""), "a,b");
        assert_eq!(unquote("\"a\"\"b\""), "a\"b");
        assert_eq!(unquote("\"abc\"def"), "abcdef", "閉じた後ろはそのまま");
        assert_eq!(unquote("\"open"), "open");
        assert_eq!(unquote("\"\""), "");
    }

    #[test]
    fn quotes_value_for_cell() {
        assert_eq!(quote("abc", Delimiter::Comma), "abc");
        assert_eq!(quote("a,b", Delimiter::Comma), "\"a,b\"");
        assert_eq!(quote("a,b", Delimiter::Tab), "a,b");
        assert_eq!(quote("a\tb", Delimiter::Tab), "\"a\tb\"");
        assert_eq!(quote("a\"b", Delimiter::Comma), "\"a\"\"b\"");
        assert_eq!(quote("a\nb", Delimiter::Comma), "\"a\nb\"");
        assert_eq!(quote("", Delimiter::Comma), "");
    }

    #[test]
    fn rect_normalizes_corners() {
        let rect = Rect::new(CellPos::new(3, 1), CellPos::new(1, 4));
        assert_eq!(
            (rect.top(), rect.left(), rect.bottom(), rect.right()),
            (1, 1, 3, 4)
        );
        assert_eq!(rect.area(), 12);
        assert!(rect.contains(CellPos::new(2, 4)));
        assert!(!rect.contains(CellPos::new(2, 5)));
    }

    fn delimiter() -> impl Strategy<Value = Delimiter> {
        prop_oneof![Just(Delimiter::Comma), Just(Delimiter::Tab)]
    }

    proptest! {
        /// セルの範囲を区切りと改行でつなぐと、元のテキストに戻る（末尾の改行はあれば足す）
        #[test]
        fn joining_restores_original_text(text in "[a,\t\"\nあ😀]{0,24}", delimiter in delimiter()) {
            let sheet = Sheet::parse(&text, delimiter);
            let mut rebuilt = String::new();
            for row in 0..sheet.row_count() {
                if row > 0 {
                    rebuilt.push('\n');
                }
                prop_assert!(sheet.row_cell_count(row) >= 1);
                for column in 0..sheet.row_cell_count(row) {
                    if column > 0 {
                        rebuilt.push_str(delimiter.as_str());
                    }
                    let range = sheet.cell_range(CellPos::new(row, column)).unwrap();
                    prop_assert!(text.is_char_boundary(range.start));
                    prop_assert!(text.is_char_boundary(range.end));
                    rebuilt.push_str(&text[range]);
                }
            }
            if sheet.ends_with_newline() {
                rebuilt.push('\n');
            }
            prop_assert_eq!(rebuilt, text);
        }

        /// 書いた値は、読むと同じ値に戻る。書いたものは 1 つのセルになる
        #[test]
        fn write_then_read_round_trips(value in "[a,\t\"\n\rあ ]{0,12}", delimiter in delimiter()) {
            let quoted = quote(&value, delimiter);
            let read = unquote(&quoted);
            prop_assert_eq!(read.as_ref(), value.as_str());
            let sheet = Sheet::parse(&quoted, delimiter);
            prop_assert_eq!((sheet.row_count(), sheet.column_count()), (1, 1));
        }

        /// どのオフセットも、そのオフセットを含む（か、すぐ前で終わる）セルに引ける
        #[test]
        fn located_cell_contains_offset(text in "[a,\"\nあ]{0,24}", offset in 0usize..40) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let offset = offset.min(text.len());
            let pos = sheet.locate(offset);
            let range = sheet.cell_range(pos).unwrap();
            // セルの中か、セルのすぐ後ろの区切り・改行
            prop_assert!(range.start <= offset && offset <= range.end + 1, "{pos:?} {range:?} {offset}");
        }
    }
}
