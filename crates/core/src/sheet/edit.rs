//! 表の編集を、テキストの置き換え 1 つに直す（effects as data）。
//!
//! どの編集も「行のいくつかを、新しい行に入れ替える」に帰着させる（`splice`）。行の区切りと末尾の
//! 改行の決まり（末尾の改行の後ろは行にしない・空の行で終わるなら改行で閉じる）を 1 か所で守るため。
//! 入れ替えは、変わらない前後を削っていちばん小さい範囲にする（元に戻したときに、カーソルが変えた
//! セルに来るように）。触らないセルは、クォートの付け方も含めて元のまま残す。
//!
//! クォートが閉じていないテキスト（[`super::Quotes::Unclosed`]）では、足した行やセルが最後のセルに
//! 飲み込まれる。呼ぶ側が先に確かめて、編集を止めること。

use std::borrow::Cow;
use std::ops::Range;

use super::{CellPos, Delimiter, Sheet, measure, quote, unquote};
use crate::transform::edit::TextEdit;

/// セルに値を書く。行にない列なら、間を空のセルで埋める。値が同じなら `None`
#[must_use]
pub(crate) fn set_cell(sheet: &Sheet, text: &str, pos: CellPos, value: &str) -> Option<TextEdit> {
    write(sheet, text, pos, &[vec![value.to_string()]])
}

/// `at` を左上にして、値を行と列に並べて書く（貼り付け）。表からはみ出す分は、行と列を足す。
///
/// 今ある行では、足した列の末尾の空のセルは作らない（空を書いても行は伸びない）。
/// 新しく足す行は、貼った形のまま（左は空のセルで埋める）。
#[must_use]
pub(crate) fn write(
    sheet: &Sheet,
    text: &str,
    at: CellPos,
    values: &[Vec<String>],
) -> Option<TextEdit> {
    let count = sheet.row_count();
    let rows: Vec<usize> = (at.row.min(count)..count).take(values.len()).collect();
    write_rows(sheet, text, &rows, at.column, values)
}

/// 行 `rows`（昇順）に、`column` 列目から値を並べて書く。`rows` は続いていなくてよい（絞り込んで
/// いるときは、見えている行にだけ書く）。値の行が `rows` より多ければ、残りは表の末尾に行を足して書く
#[must_use]
pub(crate) fn write_rows(
    sheet: &Sheet,
    text: &str,
    rows: &[usize],
    column: usize,
    values: &[Vec<String>],
) -> Option<TextEdit> {
    let delimiter = sheet.delimiter();
    let count = sheet.row_count();
    let line = |row: usize, row_values: &[String]| {
        let mut cells = raw_cells(sheet, text, row);
        let existing = cells.len();
        for (offset, value) in row_values.iter().enumerate() {
            let column = column + offset;
            if column >= cells.len() {
                cells.resize(column + 1, Cow::Borrowed(""));
            }
            if let Some(cell) = cells.get_mut(column)
                && unquote(cell) != value.as_str()
            {
                *cell = Cow::Owned(quote(value, delimiter).into_owned());
            }
        }
        if row < count {
            while cells.len() > existing && cells.last().is_some_and(|cell| cell.is_empty()) {
                cells.pop();
            }
        }
        join(&cells, delimiter)
    };
    let rows: Vec<usize> = existing_rows(sheet, rows).take(values.len()).collect();
    let (written, added) = values.split_at(rows.len());
    // 表にない行（`count` 行目）として作ると、貼った形のままの新しい行になる
    let tail = added.iter().map(|values| line(count, values)).collect();
    let rewritten = |index: usize, row: usize| written.get(index).map(|values| line(row, values));
    rewrite(sheet, text, &rows, rewritten, tail)
}

/// 行 `rows` の `columns` 列のすべてのセルに同じ値を書く（1 つのセルを、選んだ範囲に貼るとき）
#[must_use]
pub(crate) fn fill(
    sheet: &Sheet,
    text: &str,
    rows: &[usize],
    columns: &Range<usize>,
    value: &str,
) -> Option<TextEdit> {
    let rows: Vec<usize> = existing_rows(sheet, rows).collect();
    let values = vec![vec![value.to_string(); columns.len()]; rows.len()];
    write_rows(sheet, text, &rows, columns.start, &values)
}

/// 行 `rows` の `columns` 列のセルを空にする（行や列は消さない）
#[must_use]
pub(crate) fn clear(
    sheet: &Sheet,
    text: &str,
    rows: &[usize],
    columns: &Range<usize>,
) -> Option<TextEdit> {
    let delimiter = sheet.delimiter();
    let cleared = |_, row: usize| {
        let mut cells = raw_cells(sheet, text, row);
        let columns = columns.start.min(cells.len())..columns.end.min(cells.len());
        for cell in cells.get_mut(columns).into_iter().flatten() {
            if !unquote(cell).is_empty() {
                *cell = Cow::Borrowed("");
            }
        }
        Some(join(&cells, delimiter))
    };
    rewrite(sheet, text, rows, cleared, Vec::new())
}

/// 行 `rows` を消す。すべて消すと、空のテキスト（空のセル 1 つの行）になる
#[must_use]
pub(crate) fn delete_rows(sheet: &Sheet, text: &str, rows: &[usize]) -> Option<TextEdit> {
    rewrite(sheet, text, rows, |_, _| None, Vec::new())
}

/// `at` 行目の前に行を入れる。`lines` は行ごとの生の文字列（[`raw_rows`] や [`blank_row`] で作る）。
/// `at` が行の数以上なら末尾に足す
#[must_use]
pub(crate) fn insert_rows(
    sheet: &Sheet,
    text: &str,
    at: usize,
    lines: &[String],
) -> Option<TextEdit> {
    let at = at.min(sheet.row_count());
    splice(sheet, text, at..at, lines)
}

/// 空の行（列の数だけ空のセルが並ぶ）
#[must_use]
pub(crate) fn blank_row(sheet: &Sheet) -> String {
    sheet
        .delimiter()
        .as_str()
        .repeat(sheet.column_count().saturating_sub(1))
}

/// 行の生の文字列（ヤンクして、あとで [`insert_rows`] で入れ直す。クォートの付け方もそのまま運ぶ）
#[must_use]
pub(crate) fn raw_rows(sheet: &Sheet, text: &str, rows: &[usize]) -> Vec<String> {
    existing_rows(sheet, rows)
        .map(|row| raw_row(sheet, text, row).to_string())
        .collect()
}

/// 並べ替えの向き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Order {
    Ascending,
    Descending,
}

/// 何として比べるか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortBy {
    /// 数は数として、ほかは文字列として（数が先）
    Auto,
    /// 文字列として（大文字と小文字は区別しない。A から Z）
    Text,
    /// 数として（数として読めない値は、空の値の前に置く）
    Number,
    /// 日付・日時として（`measure::date` で読めない値は、空の値の前に置く）
    Date,
    /// 文字数で
    Length,
}

/// 並べ替えの仕方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sort {
    pub by: SortBy,
    pub order: Order,
}

impl Sort {
    #[must_use]
    pub const fn new(by: SortBy, order: Order) -> Self {
        Self { by, order }
    }

    /// 並べ方の名前（英語。Shell が今の言語に訳す）。メニュー・コマンドパレット・並べ替えたあとの知らせが、
    /// この言葉を使う
    #[must_use]
    pub const fn label(self) -> &'static str {
        use {Order::Ascending as Up, Order::Descending as Down};
        match (self.by, self.order) {
            (SortBy::Auto, Up) => crate::text!("Ascending"),
            (SortBy::Auto, Down) => crate::text!("Descending"),
            (SortBy::Text, Up) => crate::text!("A to Z"),
            (SortBy::Text, Down) => crate::text!("Z to A"),
            (SortBy::Number, Up) => crate::text!("Smallest First"),
            (SortBy::Number, Down) => crate::text!("Largest First"),
            (SortBy::Date, Up) => crate::text!("Oldest First"),
            (SortBy::Date, Down) => crate::text!("Newest First"),
            (SortBy::Length, Up) => crate::text!("Shortest First"),
            (SortBy::Length, Down) => crate::text!("Longest First"),
        }
    }
}

impl From<Order> for Sort {
    fn from(order: Order) -> Self {
        Self::new(SortBy::Auto, order)
    }
}

/// 並べ替えの鍵 1 つ: どの列（0 始まり）を、どう並べるか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SortKey {
    pub column: usize,
    pub sort: Sort,
}

/// 並べ替えの鍵の並び（大事な順）。空にはならない（smart constructor。鍵のない並べ替えを型で作れなくする）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SortKeys(Vec<SortKey>);

impl SortKeys {
    /// 鍵が 1 つもなければ `None`
    #[must_use]
    pub fn new(keys: Vec<SortKey>) -> Option<Self> {
        (!keys.is_empty()).then_some(Self(keys))
    }

    /// 1 つの列で並べる
    #[must_use]
    pub fn one(column: usize, sort: Sort) -> Self {
        Self(vec![SortKey { column, sort }])
    }

    /// 鍵（大事な順）
    #[must_use]
    pub fn as_slice(&self) -> &[SortKey] {
        &self.0
    }
}

/// 行 `rows` を、鍵の並び `keys` で並べ替える。
///
/// - 1 つ目の鍵が同じ行は 2 つ目の鍵で、…と比べる。どの鍵でも同じ行は元の順のまま（安定な並べ替え）。
///   なので、鍵を後ろから 1 つずつ使って並べ替えを重ねた結果と同じになる。
/// - 比べ方は [`SortBy`]。比べられない値（数として並べるときの文字列など）と空の値は、
///   どちらの向きでもこの順で最後に置く。
#[must_use]
pub(crate) fn sort_rows(
    sheet: &Sheet,
    text: &str,
    rows: Range<usize>,
    keys: &SortKeys,
) -> Option<TextEdit> {
    let rows = clamp(sheet, rows);
    let keys = keys.as_slice();
    let mut keyed: Vec<(Vec<CompareValue<'_>>, &str)> = rows
        .clone()
        .map(|row| {
            let values = keys
                .iter()
                .map(|key| {
                    CompareValue::new(
                        sheet.value(text, CellPos::new(row, key.column)),
                        key.sort.by,
                    )
                })
                .collect();
            (values, raw_row(sheet, text, row))
        })
        .collect();
    keyed.sort_by(|(a, _), (b, _)| {
        a.iter()
            .zip(b)
            .zip(keys)
            .map(|((a, b), key)| a.compare(b, key.sort.order))
            .find(|ordering| ordering.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // 行は元のテキストから借りたまま並べ、入れ替える文字列 1 つにだけ書く（行ごとに写さない）
    let lines: Vec<&str> = keyed.into_iter().map(|(_, line)| line).collect();
    splice(sheet, text, rows, &lines)
}

/// 並べ替えで比べる値
#[derive(Debug, Clone, PartialEq)]
enum CompareValue<'a> {
    Number(f64),
    Text(Cow<'a, str>),
    /// 大文字と小文字を区別しない文字列（小文字にしたものと、同じなら元の文字列で比べる）
    Folded(String, Cow<'a, str>),
    Date(measure::DateKey),
    Length(usize),
    /// 比べられない値（数として並べるときの文字列など）
    Other,
    Empty,
}

impl<'a> CompareValue<'a> {
    fn new(value: Cow<'a, str>, by: SortBy) -> Self {
        if value.is_empty() {
            return Self::Empty;
        }
        match by {
            SortBy::Auto => measure::number(&value).map_or(Self::Text(value), Self::Number),
            SortBy::Text => Self::Folded(value.to_lowercase(), value),
            SortBy::Number => measure::number(&value).map_or(Self::Other, Self::Number),
            SortBy::Date => measure::date(&value).map_or(Self::Other, Self::Date),
            SortBy::Length => Self::Length(value.chars().count()),
        }
    }

    /// 比べる組: 比べられる値・比べられない値・空の値の順
    const fn rank(&self) -> u8 {
        match self {
            Self::Other => 1,
            Self::Empty => 2,
            _ => 0,
        }
    }

    fn compare(&self, other: &Self, order: Order) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        // 比べられない値と空の値は、向きにかかわらず最後（その中では元の順）
        if self.rank() != 0 || other.rank() != 0 {
            return self.rank().cmp(&other.rank());
        }
        let ascending = match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Number(_), _) => Ordering::Less,
            (_, Self::Number(_)) => Ordering::Greater,
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Folded(a, raw_a), Self::Folded(b, raw_b)) => {
                a.cmp(b).then_with(|| raw_a.cmp(raw_b))
            }
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Length(a), Self::Length(b)) => a.cmp(b),
            // 1 回の並べ替えでは、どれか 1 つの種類しか作らない
            _ => Ordering::Equal,
        };
        match order {
            Order::Ascending => ascending,
            Order::Descending => ascending.reverse(),
        }
    }
}

/// 行の生の文字列を、セルの値に分ける（ヤンクした行を、セルの上に重ねて貼るとき）
#[must_use]
pub(crate) fn row_values(lines: &[String], delimiter: Delimiter) -> Vec<Vec<String>> {
    lines
        .iter()
        .map(|line| cell_values(&Sheet::parse(line, delimiter), line, 0))
        .collect()
}

/// `row` 行目のセルの値
fn cell_values(sheet: &Sheet, text: &str, row: usize) -> Vec<String> {
    (0..sheet.row_cell_count(row))
        .map(|column| sheet.value(text, CellPos::new(row, column)).into_owned())
        .collect()
}

/// `at` 列目の前に空の列を入れる（`at` が列の数なら右端に足す）。その列に届かない短い行はそのまま
#[must_use]
pub(crate) fn insert_column(sheet: &Sheet, text: &str, at: usize) -> Option<TextEdit> {
    let delimiter = sheet.delimiter();
    let rows = 0..sheet.row_count();
    let lines: Vec<String> = rows
        .clone()
        .map(|row| {
            let mut cells = raw_cells(sheet, text, row);
            if at <= cells.len() {
                cells.insert(at, Cow::Borrowed(""));
            }
            join(&cells, delimiter)
        })
        .collect();
    splice(sheet, text, rows, &lines)
}

/// 列を消す
#[must_use]
pub(crate) fn delete_columns(
    sheet: &Sheet,
    text: &str,
    columns: &Range<usize>,
) -> Option<TextEdit> {
    let delimiter = sheet.delimiter();
    let rows = 0..sheet.row_count();
    let lines: Vec<String> = rows
        .clone()
        .map(|row| {
            let kept: Vec<_> = raw_cells(sheet, text, row)
                .into_iter()
                .enumerate()
                .filter(|(column, _)| !columns.contains(column))
                .map(|(_, cell)| cell)
                .collect();
            join(&kept, delimiter)
        })
        .collect();
    splice(sheet, text, rows, &lines)
}

/// 行 `rows` の `columns` 列のセルの値（行ごと）。行にない列は空。表の外の行は含めない
#[must_use]
pub(crate) fn values(
    sheet: &Sheet,
    text: &str,
    rows: &[usize],
    columns: &Range<usize>,
) -> Vec<Vec<String>> {
    existing_rows(sheet, rows)
        .map(|row| {
            columns
                .clone()
                .map(|column| sheet.value(text, CellPos::new(row, column)).into_owned())
                .collect()
        })
        .collect()
}

/// クリップボードに置く文字列。表計算ソフトと同じ、タブ区切り（タブ・改行・クォートを含む値はクォートする）
#[must_use]
pub(crate) fn to_clipboard(values: &[Vec<String>]) -> String {
    let lines: Vec<String> = values
        .iter()
        .map(|row| {
            let cells: Vec<_> = row
                .iter()
                .map(|value| quote(value, Delimiter::Tab))
                .collect();
            join(&cells, Delimiter::Tab)
        })
        .collect();
    let mut text = lines.join("\n");
    // 空の行で終わるなら、改行で閉じないと行にならない
    if lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        text.push('\n');
    }
    text
}

/// クリップボードの文字列をセルの値に分ける（タブと改行で分ける。カンマでは分けない）
#[must_use]
pub(crate) fn from_clipboard(text: &str) -> Vec<Vec<String>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let sheet = Sheet::parse(&text, Delimiter::Tab);
    (0..sheet.row_count())
        .map(|row| cell_values(&sheet, &text, row))
        .collect()
}

/// 表にある行に収める
fn clamp(sheet: &Sheet, rows: Range<usize>) -> Range<usize> {
    let count = sheet.row_count();
    let start = rows.start.min(count);
    start..rows.end.clamp(start, count)
}

/// 表にある行だけ
fn existing_rows<'a>(
    sheet: &Sheet,
    rows: &'a [usize],
) -> impl DoubleEndedIterator<Item = usize> + use<'a> {
    let count = sheet.row_count();
    rows.iter().copied().filter(move |&row| row < count)
}

/// 行の生の文字列（末尾の改行は含まない。表にない行なら空）
fn raw_row<'a>(sheet: &Sheet, text: &'a str, row: usize) -> &'a str {
    sheet
        .row_range(row)
        .and_then(|range| text.get(range))
        .unwrap_or_default()
}

/// 行 `rows`（昇順）を、`line` の返す行に入れ替える（`None` を返した行は消す）。`line` には、`rows` の
/// 何番目かと行を渡す。`rows` は続いていなくてよく、間にある行はそのまま残す。`tail` は表の末尾に足す行。
///
/// 置き換えは 1 つにまとめる（最初の行から最後の行まで。間の行は同じ文字列で置き換わるが、
/// [`minimal`] が変わらない前後を削る）。
fn rewrite(
    sheet: &Sheet,
    text: &str,
    rows: &[usize],
    mut line: impl FnMut(usize, usize) -> Option<String>,
    tail: Vec<String>,
) -> Option<TextEdit> {
    let count = sheet.row_count();
    let mut targets = existing_rows(sheet, rows).enumerate().peekable();
    let Some(&(_, first)) = targets.peek() else {
        return splice(sheet, text, count..count, &tail);
    };
    let last = existing_rows(sheet, rows).next_back().unwrap_or(first);
    let end = if tail.is_empty() { last + 1 } else { count };
    let mut lines = Vec::new();
    for row in first..end {
        // 昇順でない・重複した行は読み飛ばす
        while targets.next_if(|&(_, target)| target < row).is_some() {}
        match targets.next_if(|&(_, target)| target == row) {
            Some((index, _)) => lines.extend(line(index, row)),
            None => lines.push(raw_row(sheet, text, row).to_string()),
        }
    }
    lines.extend(tail);
    splice(sheet, text, first..end, &lines)
}

/// 行のセル（生の文字列。表にない行なら空）
fn raw_cells<'a>(sheet: &Sheet, text: &'a str, row: usize) -> Vec<Cow<'a, str>> {
    (0..sheet.row_cell_count(row))
        .map(|column| {
            let raw = sheet
                .cell_range(CellPos::new(row, column))
                .and_then(|range| text.get(range))
                .unwrap_or_default();
            Cow::Borrowed(raw)
        })
        .collect()
}

fn join(cells: &[Cow<'_, str>], delimiter: Delimiter) -> String {
    let mut line = String::with_capacity(cells.iter().map(|cell| cell.len() + 1).sum());
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            line.push_str(delimiter.as_str());
        }
        line.push_str(cell);
    }
    line
}

/// 行 `rows` を `lines`（行ごとの生の文字列）に入れ替える。何も変わらなければ `None`。
///
/// 入れ替えたあとの行は「`rows` より前の行・`lines`・`rows` より後ろの行」。テキストが改行で終わるか
/// どうかは保つ。ただし、空の行で終わるようになるときは改行で閉じる（閉じないと行にならないため）。
fn splice(
    sheet: &Sheet,
    text: &str,
    rows: Range<usize>,
    lines: &[impl AsRef<str>],
) -> Option<TextEdit> {
    let rows = clamp(sheet, rows);
    // 入れる行と、それぞれの改行（と、空の行を閉じる改行）の分
    let capacity = lines
        .iter()
        .map(|line| line.as_ref().len() + 1)
        .sum::<usize>()
        + 1;
    let (range, replacement) = if rows.end < sheet.row_count() {
        // 後ろに行が残る: 入れる行をそれぞれ改行で閉じる
        let range = sheet.row_start(rows.start)?..sheet.row_start(rows.end)?;
        let mut replacement = String::with_capacity(capacity);
        for line in lines {
            replacement.push_str(line.as_ref());
            replacement.push('\n');
        }
        // 空のテキスト（空の行 1 つ）の前に入れるときは、残る空の行を閉じる
        if sheet.text_len() == 0 && !lines.is_empty() {
            replacement.push('\n');
        }
        (range, replacement)
    } else {
        // 最後の行まで入れ替える（末尾に足すときも）
        let kept = rows.start;
        let total = kept + lines.len();
        let previous = kept.checked_sub(1).and_then(|row| sheet.row_range(row));
        let ends_blank = match lines.last() {
            Some(line) => line.as_ref().is_empty(),
            None => previous.as_ref().is_some_and(Range::is_empty),
        };
        let closed = total > 0 && (sheet.ends_with_newline() || (ends_blank && total > 1));
        let mut replacement = String::with_capacity(capacity);
        for (index, line) in lines.iter().enumerate() {
            if kept > 0 || index > 0 {
                replacement.push('\n');
            }
            replacement.push_str(line.as_ref());
        }
        if closed {
            replacement.push('\n');
        }
        let start = previous.map_or(0, |range| range.end);
        (start..sheet.text_len(), replacement)
    };
    minimal(text, range, &replacement)
}

/// 変わらない前後を削って、いちばん小さい置き換えにする。何も変わらなければ `None`
fn minimal(text: &str, range: Range<usize>, replacement: &str) -> Option<TextEdit> {
    let old = text.get(range.clone())?;
    if old == replacement {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(replacement.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    // 文字の途中まで同じ（先頭のバイトだけ同じ別の文字）なら、文字の境目まで戻す
    while !old.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let limit = old.len().min(replacement.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(replacement.bytes().rev())
        .take(limit)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) {
        suffix -= 1;
    }
    Some(TextEdit {
        range: range.start + prefix..range.end - suffix,
        text: replacement
            .get(prefix..replacement.len() - suffix)?
            .to_string(),
    })
}

// ファイルの末尾に置く（対訳表のテストは、`mod tests` より後ろを読まない）
#[cfg(test)]
mod tests;
