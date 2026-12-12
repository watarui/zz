//! 表を Markdown の表（GFM の書き方）の文字列にする（「Markdown の表としてコピー」）。
//!
//! ```text
//! | name | price |
//! | ---- | ----: |
//! | ann  |   120 |
//! | bob  |    80 |
//! ```
//!
//! - セルの中の `|` は `\|`、改行は `<br>` にする。ほかはそのまま（`\` も足さず、前後の空白も削らない）。
//! - 本文の空でないセルがすべて数として読める列は、右に寄せる（`---:`）。数の読み方は表の右寄せと同じ
//!   （[`number`]）。空でないセルが 1 つもない列は寄せない。
//! - 列の幅を見た目の幅（全角は 2。書記素クラスタごとに数える [`display_width`]）でそろえて空白で埋める
//!   （プレーンテキストに貼っても読めるように）。結合文字やつながった絵文字を含むセルでも桁がそろう。
//! - 行の長さが足りない行は空のセルで埋める。最後は改行で終わる。
//!
//! どんな値でも表を返す（total function）。見出しも本文も空なら、空の見出し 1 列の表にする。
//!
//! # 制限
//!
//! - セルの中のタブ文字はそのまま出す（幅は 1 と数える）。プレーンテキストとして見ると、タブを含むセルの
//!   ある行は列がずれうる。
//! - セルの中の文字どおりの `<br>` や HTML のタグはエスケープしない（Markdown を描く側では、改行やタグとして
//!   働く）。`|` と改行のほかに、Markdown として意味を持つ字（`*` `_` `` ` `` など）も足さない。
//! - 幅は Unicode の幅の表で決める。フォントや端末がその表と違う幅で描く字（一部の記号や新しい絵文字）
//!   では、空白の数が見た目と合わないことがある（表としての意味は変わらない）。

use std::iter;

use super::measure::number;
use crate::text::shorten::display_width;

/// 区切りの行の `-` の、いちばん短い長さ
const MIN_WIDTH: usize = 3;

/// 列の寄せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Right,
}

/// 見出しの行と本文の行（セルの値）から、Markdown の表を作る
#[must_use]
pub fn to_markdown(header: &[String], rows: &[Vec<String>]) -> String {
    let columns = rows
        .iter()
        .map(Vec::len)
        .chain([header.len(), 1])
        .max()
        .unwrap_or(1);
    // 足りないセルは空で埋める
    let cells = |row: &[String]| -> Vec<String> {
        (0..columns)
            .map(|column| {
                row.get(column)
                    .map_or_else(String::new, |cell| escape(cell))
            })
            .collect()
    };
    let head = cells(header);
    let body: Vec<Vec<String>> = rows.iter().map(|row| cells(row)).collect();
    let layout: Vec<(usize, Align)> = (0..columns)
        .map(|column| {
            let width = iter::once(&head)
                .chain(&body)
                .filter_map(|row| row.get(column))
                .map(|cell| display_width(cell))
                .max()
                .unwrap_or(0);
            (width.max(MIN_WIDTH), align(rows, column))
        })
        .collect();

    let mut table = String::new();
    push_row(&mut table, &head, &layout);
    for &(width, align) in &layout {
        table.push_str("| ");
        match align {
            Align::Left => table.push_str(&"-".repeat(width)),
            Align::Right => {
                table.push_str(&"-".repeat(width.saturating_sub(1)));
                table.push(':');
            }
        }
        table.push(' ');
    }
    table.push_str("|\n");
    for row in &body {
        push_row(&mut table, row, &layout);
    }
    table
}

/// 1 行を足す（セルは幅に合わせて空白で埋める。右に寄せる列は左を埋める）
fn push_row(table: &mut String, cells: &[String], layout: &[(usize, Align)]) {
    for (cell, &(width, align)) in cells.iter().zip(layout) {
        let padding = " ".repeat(width.saturating_sub(display_width(cell)));
        table.push_str("| ");
        match align {
            Align::Left => {
                table.push_str(cell);
                table.push_str(&padding);
            }
            Align::Right => {
                table.push_str(&padding);
                table.push_str(cell);
            }
        }
        table.push(' ');
    }
    table.push_str("|\n");
}

/// 本文の `column` 列目の寄せ方: 空でないセルがあり、そのすべてが数として読めるなら右
fn align(rows: &[Vec<String>], column: usize) -> Align {
    let mut filled = rows
        .iter()
        .filter_map(|row| row.get(column))
        .filter(|cell| !cell.trim().is_empty())
        .peekable();
    if filled.peek().is_some() && filled.all(|cell| number(cell).is_some()) {
        Align::Right
    } else {
        Align::Left
    }
}

/// セルの値を、表の 1 行に書ける形にする（`|` は `\|`、改行は `<br>`）。
///
/// `|` のすぐ前に並ぶ `\` は 2 倍にする。そのまま `\|` を足すと `\\|` になり、`\\` が 1 つの `\` と読まれて
/// 次の `|` が列の区切りになる。`|` の前でない `\` はそのまま（パスなどを書き換えない）
fn escape(cell: &str) -> String {
    let mut escaped = String::with_capacity(cell.len());
    let mut backslashes = 0;
    let mut chars = cell.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '|' => {
                escaped.extend(std::iter::repeat_n('\\', backslashes));
                escaped.push_str("\\|");
            }
            '\r' => {
                chars.next_if_eq(&'\n');
                escaped.push_str("<br>");
            }
            '\n' => escaped.push_str("<br>"),
            _ => escaped.push(ch),
        }
        backslashes = if ch == '\\' { backslashes + 1 } else { 0 };
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn row(cells: &[&str]) -> Vec<String> {
        cells.iter().map(ToString::to_string).collect()
    }

    fn markdown(header: &[&str], rows: &[&[&str]]) -> String {
        let rows: Vec<Vec<String>> = rows.iter().map(|cells| row(cells)).collect();
        to_markdown(&row(header), &rows)
    }

    #[test]
    fn pads_columns_and_right_aligns_numbers() {
        assert_eq!(
            markdown(
                &["name", "price", "note"],
                &[
                    &["ann", "120", "x"],
                    &["bob", "80", ""],
                    &["cid", "-1.5", "long note"]
                ]
            ),
            "| name | price | note      |\n\
             | ---- | ----: | --------- |\n\
             | ann  |   120 | x         |\n\
             | bob  |    80 |           |\n\
             | cid  |  -1.5 | long note |\n"
        );
    }

    #[test]
    fn right_aligns_only_columns_whose_filled_body_cells_are_all_numbers() {
        let table = markdown(
            &["1", "b", "c", "d"],
            &[
                &["x", "1", "", " 2 "],
                &["y", "", "", "3"],
                &["z", "n/a", "", ""],
            ],
        );
        assert_eq!(
            table.lines().nth(1),
            Some("| --- | --- | --- | --: |"),
            "見出しが数でも見ない・数でないセルが 1 つでもあれば寄せない・空だけの列は寄せない・\
             空のセルは数えない"
        );
        // 前後の空白はそのまま
        assert_eq!(table.lines().nth(2), Some("| x   | 1   |     |  2  |"));
    }

    #[test]
    fn escapes_pipes_and_line_breaks_only() {
        assert_eq!(
            markdown(
                &["a|b", "c"],
                &[&["x\ny", "\\ *_` <b>"], &["p\r\nq\rr", " |"]]
            ),
            "| a\\|b        | c         |\n\
             | ----------- | --------- |\n\
             | x<br>y      | \\ *_` <b> |\n\
             | p<br>q<br>r |  \\|       |\n"
        );
    }

    /// セルの中のタブ文字は空白に広げずにそのまま出し、幅は 1 と数える（制限: プレーンテキストでは列がずれうる）
    #[test]
    fn tabs_in_cells_are_kept_and_count_as_one_column() {
        assert_eq!(
            markdown(&["k", "v"], &[&["a\tb", "x"], &["abcd", "\t"]]),
            "| k    | v   |\n\
             | ---- | --- |\n\
             | a\tb  | x   |\n\
             | abcd | \t   |\n"
        );
    }

    /// セルの中の文字どおりの `<br>` と HTML のタグは、エスケープせずにそのまま出す（貼った先の Markdown では、
    /// 改行やタグとして働く。セルの中の改行を書いた `<br>` と見分けられない）
    #[test]
    fn literal_br_and_html_tags_are_not_escaped() {
        assert_eq!(
            markdown(
                &["<b>h</b>"],
                &[&["a<br>b"], &["<span class=\"x\">&amp;</span>"], &["x\ny"]]
            ),
            "| <b>h</b>                     |\n\
             | ---------------------------- |\n\
             | a<br>b                       |\n\
             | <span class=\"x\">&amp;</span> |\n\
             | x<br>y                       |\n"
        );
    }

    /// `|` のすぐ前の `\` は 2 倍にする（そのまま `\|` を足すと `\\|` になり、`\\` が 1 つの `\` と読まれて
    /// 次の `|` が列の区切りになる）。`|` の前でない `\` はそのまま
    #[test]
    fn doubles_backslashes_right_before_a_pipe() {
        assert_eq!(escape("a\\|b"), "a\\\\\\|b");
        assert_eq!(escape("\\\\|"), "\\\\\\\\\\|");
        assert_eq!(escape("c:\\dir\\"), "c:\\dir\\");
        assert_eq!(
            split("| a\\\\\\|b | c |"),
            ["a\\\\\\|b", "c"].map(|cell| format!(" {cell} "))
        );
    }

    #[test]
    fn counts_fullwidth_characters_as_two_columns() {
        assert_eq!(
            markdown(&["名前", "n"], &[&["山田太郎", "1"], &["a", "20"]]),
            "| 名前     |   n |\n\
             | -------- | --: |\n\
             | 山田太郎 |   1 |\n\
             | a        |  20 |\n"
        );
    }

    /// 結合文字・つながった絵文字・全角を含むセルでも、列の `|` の桁がそろう（書記素クラスタごとに数える）
    #[test]
    fn aligns_columns_with_combining_marks_and_emoji() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let table = markdown(
            &["name", "mark"],
            &[
                &["cafe\u{301}", "👍🏽"],
                &["全角の名前", family],
                &["plain", "x"],
            ],
        );
        assert_eq!(
            table,
            format!(
                "| name       | mark |\n\
                 | ---------- | ---- |\n\
                 | cafe\u{301}       | 👍🏽   |\n\
                 | 全角の名前 | {family}   |\n\
                 | plain      | x    |\n"
            )
        );
        // どの行も、`|` が同じ桁にある
        let bars = |line: &str| -> Vec<usize> {
            line.match_indices('|')
                .map(|(at, _)| display_width(&line[..at]))
                .collect()
        };
        let lines: Vec<&str> = table.lines().collect();
        for line in &lines {
            assert_eq!(bars(line), bars(lines[0]), "{line:?}");
        }
        assert_eq!(bars(lines[0]), [0, 13, 20]);
    }

    #[test]
    fn fills_short_rows_with_empty_cells() {
        assert_eq!(
            markdown(&["a"], &[&["1", "2", "3"], &[], &["4"]]),
            "|   a |     |     |\n\
             | --: | --: | --: |\n\
             |   1 |   2 |   3 |\n\
             |     |     |     |\n\
             |   4 |     |     |\n"
        );
    }

    #[test]
    fn header_alone_makes_a_table_of_two_lines() {
        assert_eq!(
            markdown(&["name", "n"], &[]),
            "| name | n   |\n| ---- | --- |\n"
        );
    }

    #[test]
    fn empty_table_still_has_one_column() {
        assert_eq!(markdown(&[], &[]), "|     |\n| --- |\n");
        assert_eq!(markdown(&[], &[&[]]), "|     |\n| --- |\n|     |\n");
    }

    /// エスケープしていない `|` で 1 行を分ける（先頭の `|` の前と、最後の `|` の後ろは含めない）
    fn split(line: &str) -> Vec<String> {
        let mut pieces = vec![String::new()];
        let mut escaped = false;
        for ch in line.chars() {
            if ch == '|' && !escaped {
                pieces.push(String::new());
            } else if let Some(piece) = pieces.last_mut() {
                piece.push(ch);
            }
            // 並んだ `\` は 2 つで 1 つの `\` になるので、奇数個のあとだけがエスケープ
            escaped = ch == '\\' && !escaped;
        }
        pieces.remove(0);
        pieces.pop();
        pieces
    }

    fn cell() -> impl Strategy<Value = String> {
        prop_oneof![
            "[ab|\\\\\n\r 1.あ😀-]{0,5}",
            prop::sample::select(vec!["", "1", "-2.5", "10", " 3", "abc", "全角"])
                .prop_map(str::to_string),
        ]
    }

    fn cells() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(cell(), 0..5)
    }

    proptest! {
        /// どんな値でも落ちず、行の数は本文の行 + 2、どの行もエスケープしていない `|` の数が同じ
        /// （列の数 + 1）で、改行で終わる。行の見た目の幅もそろう
        #[test]
        fn every_line_has_the_same_number_of_columns(
            header in cells(),
            rows in prop::collection::vec(cells(), 0..5),
        ) {
            let table = to_markdown(&header, &rows);
            prop_assert!(table.ends_with('\n'));
            let lines: Vec<&str> = table.lines().collect();
            prop_assert_eq!(lines.len(), rows.len() + 2);
            let columns = rows.iter().map(Vec::len).chain([header.len(), 1]).max().unwrap_or(1);
            for line in &lines {
                prop_assert!(line.starts_with("| ") && line.ends_with(" |"), "{line:?}");
                prop_assert_eq!(split(line).len(), columns, "{:?}", line);
                prop_assert_eq!(display_width(line), display_width(lines[0]), "{:?}", line);
            }
            for piece in split(lines[1]) {
                let dashes = piece.trim_matches(' ').trim_end_matches(':');
                prop_assert!(dashes.len() >= MIN_WIDTH - 1 && dashes.chars().all(|ch| ch == '-'));
            }
        }

        /// `|` と改行を含まないセルは、行から切り出すと元の値に戻る（埋めた空白を除いて）
        #[test]
        fn cells_without_pipes_or_line_breaks_read_back(
            header in cells(),
            rows in prop::collection::vec(cells(), 0..5),
        ) {
            let table = to_markdown(&header, &rows);
            let lines: Vec<&str> = table.lines().collect();
            let right: Vec<bool> = split(lines[1]).iter().map(|piece| piece.ends_with(": ")).collect();
            let written = iter::once(&header).chain(&rows);
            for (cells, line) in written.zip(lines.iter().take(1).chain(lines.iter().skip(2))) {
                let pieces = split(line);
                for (column, piece) in pieces.iter().enumerate() {
                    let cell = cells.get(column).map_or("", String::as_str);
                    if cell.contains(['|', '\n', '\r']) {
                        continue;
                    }
                    // セルの両側に空白が 1 つずつあり、残りは寄せる側と逆に埋めた空白
                    let inner = piece.strip_prefix(' ').and_then(|piece| piece.strip_suffix(' '));
                    let padding = inner.and_then(|inner| {
                        if right[column] { inner.strip_suffix(cell) } else { inner.strip_prefix(cell) }
                    });
                    prop_assert!(
                        padding.is_some_and(|padding| padding.chars().all(|ch| ch == ' ')),
                        "{cell:?} in {piece:?}"
                    );
                }
            }
        }

        /// 完全に任意の文字列でも落ちない
        #[test]
        fn any_values_make_a_table(
            header in prop::collection::vec(any::<String>(), 0..4),
            rows in prop::collection::vec(prop::collection::vec(any::<String>(), 0..4), 0..4),
        ) {
            let table = to_markdown(&header, &rows);
            prop_assert!(table.ends_with("|\n"));
        }
    }
}
