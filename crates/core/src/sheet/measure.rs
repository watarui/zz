//! 列の幅の見積もり。
//!
//! 表を開いたときの列の幅を、中身から決めるために使う。文字の本当の幅はフォントで決まるので、ここでは
//! 半角を 1、全角を 2 と数えた「見た目の幅」だけを返し、画面が文字の大きさを掛ける。
//! 大きなファイルでもすぐ開けるよう、先頭の何行かだけを見る。

use super::{CellPos, Sheet};

/// 列ごとの、いちばん幅の広い値の見た目の幅。先頭から `rows` 行だけを見る
#[must_use]
pub(crate) fn display_widths(sheet: &Sheet, text: &str, rows: usize) -> Vec<usize> {
    widest(sheet, text, 0..sheet.row_count().min(rows))
}

/// 列ごとの、いちばん幅の広い値の見た目の幅。`rows` の行だけを見る（表にない行は読まない）
#[must_use]
pub(crate) fn widest(
    sheet: &Sheet,
    text: &str,
    rows: impl IntoIterator<Item = usize>,
) -> Vec<usize> {
    let mut widths = vec![0; sheet.column_count()];
    for row in rows {
        for (column, width) in widths
            .iter_mut()
            .enumerate()
            .take(sheet.row_cell_count(row))
        {
            let value = sheet.value(text, CellPos::new(row, column));
            *width = (*width).max(display_width(&value));
        }
    }
    widths
}

/// 見た目の幅（半角を 1、全角を 2 と数える）。改行は 1 行に収めて見せるので 1 文字分。
///
/// 列の幅の見積もり用に、文字（`char`）ごとにおおまかに数える。名前を切り詰めるときの
/// [`crate::text::shorten::display_width`]（書記素クラスタごと・Unicode の幅の表）とは数え方が違うので、まとめない:
/// - 結合文字・異体字セレクタ・ゼロ幅の文字も 1 文字ずつ数える（`e` + U+0301 は 2。あちらは 1）
/// - つながった絵文字は、絵文字ごとに 2（家族の絵文字は 8、肌の色つきは 4。あちらはどちらも 2）
/// - 全角とみなすのは [`is_wide`] の範囲だけ（`⌚` のような記号は 1。あちらは 2）
///
/// たくさんのセルを数えるので、軽いほうを使う（見積もりなので、利用者は列の幅をあとから変えられる）
#[must_use]
pub(crate) fn display_width(value: &str) -> usize {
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

/// 日時として比べるための値（年・月・日・時・分・秒・秒の小数部をこの順に比べる）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateKey([u32; 7]);

/// 日付・日時として読める値なら、比べるための値（並べ替えの「古い順 / 新しい順」）。
///
/// 読むのは年が先の形だけ（`2026-12-04` `2026/12/4` `2026.12.04` `2026年12月4日`。後ろに
/// ` 09:30` `T09:30:15.250` などの時刻と `Z` `+09:00` などの時差が付いてもよい。時差は見ない）。
/// `12/04/2026` のような月と日の順が国で違う形は、取り違えるので読まない
#[must_use]
pub(crate) fn date(value: &str) -> Option<DateKey> {
    let mut rest = value.trim();
    let year = digits(&mut rest, 4, 4)?;
    let japanese = rest.starts_with('年');
    let separator = rest
        .chars()
        .next()
        .filter(|ch| matches!(ch, '-' | '/' | '.' | '年'))?;
    rest = rest.get(separator.len_utf8()..)?;
    let month = digits(&mut rest, 1, 2)?;
    let second_separator = if japanese { '月' } else { separator };
    rest = rest.strip_prefix(second_separator)?;
    let day = digits(&mut rest, 1, 2)?;
    if japanese {
        rest = rest.strip_prefix('日')?;
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut key = [year, month, day, 0, 0, 0, 0];
    if let Some(time) = rest.strip_prefix([' ', 'T']) {
        rest = time.trim_start();
        let hour = digits(&mut rest, 1, 2)?;
        rest = rest.strip_prefix(':')?;
        let minute = digits(&mut rest, 2, 2)?;
        let mut second = 0;
        let mut fraction = 0;
        if let Some(tail) = rest.strip_prefix(':') {
            rest = tail;
            second = digits(&mut rest, 2, 2)?;
            if let Some(tail) = rest.strip_prefix(['.', ',']) {
                rest = tail;
                // 小数部は 9 桁（ナノ秒）にそろえて比べる
                let shown: String = rest.chars().take_while(char::is_ascii_digit).collect();
                rest = rest.get(shown.len()..)?;
                let padded = format!("{:0<9}", shown.get(..shown.len().min(9))?);
                fraction = padded.parse().ok()?;
            }
        }
        if hour > 24 || minute > 59 || second > 60 {
            return None;
        }
        key[3..].copy_from_slice(&[hour, minute, second, fraction]);
        rest = skip_offset(rest.trim_start())?;
    }
    rest.trim().is_empty().then_some(DateKey(key))
}

/// 先頭の数字（`min`〜`max` 桁）を読んで、`rest` を進める
fn digits(rest: &mut &str, min: usize, max: usize) -> Option<u32> {
    let len = rest
        .bytes()
        .take(max)
        .take_while(u8::is_ascii_digit)
        .count();
    if len < min {
        return None;
    }
    let (number, tail) = rest.split_at(len);
    *rest = tail;
    number.parse().ok()
}

/// 時差（`Z` `+09:00` `-0500` `+09`）を読み飛ばす。なければそのまま
fn skip_offset(rest: &str) -> Option<&str> {
    if let Some(tail) = rest.strip_prefix(['Z', 'z']) {
        return Some(tail);
    }
    let Some(mut tail) = rest.strip_prefix(['+', '-']) else {
        return Some(rest);
    };
    digits(&mut tail, 2, 2)?;
    let tail = tail.strip_prefix(':').unwrap_or(tail);
    let mut minutes = tail;
    Some(if digits(&mut minutes, 2, 2).is_some() {
        minutes
    } else {
        tail
    })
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
    fn wide_chars_count_as_two() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("日本語"), 6);
        assert_eq!(display_width("aあｱ"), 4, "半角カナは 1");
        assert_eq!(display_width("ＡＢ"), 4);
        assert_eq!(display_width("😀"), 2);
        assert_eq!(display_width(""), 0);
    }

    /// 名前を切り詰めるときの表示幅（書記素クラスタごと）とは数え方が違う。同じなのは、ふつうの半角と全角だけ
    #[test]
    fn counts_differently_from_the_width_for_shortening_names() {
        use crate::text::shorten::display_width as shorten_width;
        let widths = |text: &str| (display_width(text), shorten_width(text));
        for same in ["abc", "日本語", "aあｱ", "ＡＢ", "😀", "a\nb", ""] {
            let (sheet, shorten) = widths(same);
            assert_eq!(sheet, shorten, "{same:?}");
        }
        assert_eq!(widths("e\u{301}"), (2, 1), "結合文字");
        assert_eq!(widths("\u{200b}"), (1, 0), "ゼロ幅の文字");
        assert_eq!(widths("👨\u{200d}👩\u{200d}👧"), (8, 2), "つながった絵文字");
        assert_eq!(widths("👍🏽"), (4, 2), "肌の色つきの絵文字");
        assert_eq!(widths("⌚"), (1, 2), "全角で描かれる記号");
    }

    #[test]
    fn values_readable_as_numbers() {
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
    fn values_readable_as_dates() {
        let key = |values: [u32; 7]| Some(DateKey(values));
        assert_eq!(date("2026-12-04"), key([2026, 12, 4, 0, 0, 0, 0]));
        assert_eq!(date(" 2026/1/9 "), key([2026, 1, 9, 0, 0, 0, 0]));
        assert_eq!(date("2026.12.04"), key([2026, 12, 4, 0, 0, 0, 0]));
        assert_eq!(date("2026年12月4日"), key([2026, 12, 4, 0, 0, 0, 0]));
        assert_eq!(date("2026-12-04 9:05"), key([2026, 12, 4, 9, 5, 0, 0]));
        assert_eq!(
            date("2026-12-04T09:05:30.25Z"),
            key([2026, 12, 4, 9, 5, 30, 250_000_000])
        );
        assert_eq!(
            date("2026-12-04T09:05:30+09:00"),
            key([2026, 12, 4, 9, 5, 30, 0])
        );
        assert_eq!(
            date("2026-12-04 09:05 -0500"),
            key([2026, 12, 4, 9, 5, 0, 0])
        );
        assert_eq!(date("2026-13-01"), None);
        assert_eq!(date("2026-12-32"), None);
        assert_eq!(date("2026-12/04"), None, "区切りはそろえる");
        assert_eq!(
            date("12/04/2026"),
            None,
            "月と日の順が分からない形は読まない"
        );
        assert_eq!(date("2026-12-04x"), None);
        assert_eq!(date("2026-12-04 25:00"), None);
        assert_eq!(date("26-12-04"), None);
        assert_eq!(date(""), None);
        assert!(date("2026-2-1") < date("2026-10-1"));
        assert!(date("2026-10-01 08:00") < date("2026-10-01 10:00"));
    }

    #[test]
    fn returns_widest_value_width_per_column() {
        let text = "id,名前\n1,\"山田, 太郎\"\n100\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        assert_eq!(display_widths(&sheet, text, 100), [3, 10]);
        assert_eq!(
            display_widths(&sheet, text, 1),
            [2, 4],
            "見るのは先頭の行だけ"
        );
        assert_eq!(display_widths(&sheet, text, 0), [0, 0]);
    }

    /// 時刻は 24:00 まで・分は 59 まで・秒は 60（うるう秒）まで。時差のあとに文字が続けば日付ではない
    #[test]
    fn time_fields_are_range_checked_and_nothing_may_follow_the_offset() {
        assert!(date("2026-12-04 24:00").is_some());
        assert_eq!(date("2026-12-04 25:00"), None);
        assert!(date("2026-12-04 10:59").is_some());
        assert_eq!(date("2026-12-04 10:60"), None);
        assert!(date("2026-12-04 10:00:60").is_some());
        assert_eq!(date("2026-12-04 10:00:61"), None);
        assert!(date("2026-12-04T10:00:00+09:00").is_some());
        assert_eq!(date("2026-12-04T10:00:00+09:00 extra"), None);
        assert_eq!(date("2026-12-04T10:00:00Z extra"), None);
    }
}
