//! 列の幅の見積もり。
//!
//! 表を開いたときの列の幅を、中身から決めるために使う。文字の本当の幅はフォントで決まるので、ここでは
//! 半角を 1、全角を 2 と数えた「見た目の幅」だけを返し、画面が文字の大きさを掛ける。
//! 大きなファイルでもすぐ開けるよう、先頭の何行かだけを見る。

use super::{CellPos, Sheet};

/// 列ごとの、いちばん幅の広い値の見た目の幅。先頭から `rows` 行だけを見る
#[must_use]
pub fn column_widths(sheet: &Sheet, text: &str, rows: usize) -> Vec<usize> {
    let mut widths = vec![0; sheet.column_count()];
    for row in 0..sheet.row_count().min(rows) {
        for (column, width) in widths.iter_mut().enumerate().take(sheet.row_len(row)) {
            let value = sheet.value(text, CellPos::new(row, column));
            *width = (*width).max(display_width(&value));
        }
    }
    widths
}

/// 見た目の幅（半角を 1、全角を 2 と数える）。改行は 1 行に収めて見せるので 1 文字分
#[must_use]
pub fn display_width(value: &str) -> usize {
    value
        .chars()
        .map(|ch| if is_wide(ch) { 2 } else { 1 })
        .sum()
}

/// 数として読める値なら、その数（表では右に寄せて描き、並べ替えでは数の大小で比べる）。
/// `nan` や `inf` のような語は数にしない
#[must_use]
pub fn number(value: &str) -> Option<f64> {
    let value = value.trim();
    value
        .starts_with(|ch: char| ch.is_ascii_digit() || matches!(ch, '-' | '+' | '.'))
        .then(|| value.parse::<f64>().ok())
        .flatten()
        .filter(|number| number.is_finite())
}

/// 全角で描かれる文字か（かな・漢字・ハングル・全角英数・絵文字）。幅の見積もり用のおおまかな判定
const fn is_wide(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

#[cfg(test)]
mod tests {
    use super::super::Delimiter;
    use super::*;

    #[test]
    fn 全角は2と数える() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("日本語"), 6);
        assert_eq!(display_width("aあｱ"), 4, "半角カナは 1");
        assert_eq!(display_width("ＡＢ"), 4);
        assert_eq!(display_width("😀"), 2);
        assert_eq!(display_width(""), 0);
    }

    #[test]
    fn 数として読める値() {
        assert_eq!(number("12"), Some(12.));
        assert_eq!(number(" -3.5 "), Some(-3.5));
        assert_eq!(number("1e3"), Some(1000.));
        assert_eq!(number(".5"), Some(0.5));
        assert_eq!(number(""), None);
        assert_eq!(number("12a"), None);
        assert_eq!(number("nan"), None);
        assert_eq!(number("inf"), None);
        assert_eq!(number("-inf"), None);
        assert_eq!(number("1e999"), None, "大きすぎて無限大になる数");
    }

    #[test]
    fn 列ごとにいちばん広い値の幅を返す() {
        let text = "id,名前\n1,\"山田, 太郎\"\n100\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        assert_eq!(column_widths(&sheet, text, 100), [3, 10]);
        assert_eq!(
            column_widths(&sheet, text, 1),
            [2, 4],
            "見るのは先頭の行だけ"
        );
        assert_eq!(column_widths(&sheet, text, 0), [0, 0]);
    }
}
