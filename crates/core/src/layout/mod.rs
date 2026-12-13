//! 表示のための計算

pub mod cursor;
pub mod invisibles;
pub mod selection;
pub mod status_column;
pub mod status_fit;

use std::ops::Range;

use crate::text::{TextSource, line_end};

/// 長い行の上限（改行を除いたバイト数）。
///
/// エディタコンポーネントに位置を尋ねる手間は、行頭からの長さに比例する。見えている行にこれより長い行があると、
/// 画面は毎フレームの手間を減らすため、描くものを減らす（選択と一致の角を丸めない・その行の空白と行末の印を
/// 描かない・カーソルを点滅させない。検索の一致は見えている所の近くだけ塗る）。整形して行が短くなれば元に戻る。
/// 値は仮のもので、1 行の長さを変えて描く重さを測ってから決める
pub const LONG_LINE_BYTES: usize = 64 * 1024;

/// 開く前に尋ねる行の長さ（改行を除いたバイト数）。これ以上長い行のあるファイルは、開くだけで秒の単位で止まり、
/// 開いたあとも 1 字ごとに秒に近い時間がかかる（4M 字の 1 行で開くのに 1.3 秒・1 字の入力 0.9 秒。10 MB の 1 行は
/// メモリーも 2〜3 GB 使う）
pub const HUGE_LINE_BYTES: usize = 4 * 1024 * 1024;

/// `text` のいちばん長い行が [`HUGE_LINE_BYTES`] 以上なら、その長さ（バイト。改行は数えない）。
/// 全体がそれより短ければ、なめずに `None`（開くたびに呼ぶので、ふつうのファイルでは手間をかけない）
#[must_use]
pub fn huge_line(text: &str) -> Option<usize> {
    if text.len() < HUGE_LINE_BYTES {
        return None;
    }
    let longest = text.split('\n').map(str::len).max().unwrap_or(0);
    (longest >= HUGE_LINE_BYTES).then_some(longest)
}

/// `lines`（0 始まりの行の番号。テキストの外は除く）に、[`LONG_LINE_BYTES`] より長い行があるか。
/// 行を写さずに、行頭の位置だけで決める
#[must_use]
pub fn has_long_line<T: TextSource + ?Sized>(text: &T, lines: Range<usize>) -> bool {
    let end = lines.end.min(text.line_count());
    (lines.start..end).any(|line| line_end(text, line) - text.line_start(line) > LONG_LINE_BYTES)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::text::StringText;

    /// 開く前に尋ねるのは、いちばん長い行が上限ちょうど以上のとき。長さは改行を数えない、いちばん長い行のもの
    #[test]
    fn a_huge_line_is_at_least_the_limit() {
        let below = "a".repeat(HUGE_LINE_BYTES - 1);
        assert_eq!(huge_line(&format!("{below}\n{below}\n")), None);
        assert_eq!(huge_line(""), None);
        let at = "a".repeat(HUGE_LINE_BYTES);
        assert_eq!(huge_line(&format!("b\n{at}\nc")), Some(HUGE_LINE_BYTES));
        assert_eq!(
            huge_line(&format!("{at}b\n{at}")),
            Some(HUGE_LINE_BYTES + 1)
        );
    }

    /// ちょうど上限の長さの行は長くない。1 バイトでも超えれば長い（改行は数えない）
    #[test]
    fn a_line_is_long_only_past_the_limit() {
        let limit = "a".repeat(LONG_LINE_BYTES);
        let text = StringText::new(format!("{limit}\nb\n{limit}a"));
        assert!(!has_long_line(&text, 0..2));
        assert!(has_long_line(&text, 0..3));
        assert!(has_long_line(&text, 2..3));
        assert!(!has_long_line(&text, 1..2));
        // テキストの外と、空の範囲
        assert!(has_long_line(&text, 2..100));
        assert!(!has_long_line(&text, 3..100));
        assert!(!has_long_line(&text, 2..2));
    }

    proptest! {
        /// 行の中身を写して長さを比べたものと同じ
        #[test]
        fn matches_the_lengths_of_the_lines(
            lengths in proptest::collection::vec(prop_oneof![0usize..10, LONG_LINE_BYTES - 2..LONG_LINE_BYTES + 3], 1..6),
            start in 0usize..8,
            len in 0usize..8,
        ) {
            let text = StringText::new(
                lengths.iter().map(|&length| "x".repeat(length)).collect::<Vec<_>>().join("\n"),
            );
            let lines = start..start + len;
            let copied = lines
                .clone()
                .filter(|&line| line < text.line_count())
                .any(|line| text.line(line).len() > LONG_LINE_BYTES);
            prop_assert_eq!(has_long_line(&text, lines), copied);
        }
    }
}
