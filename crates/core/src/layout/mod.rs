//! 表示のための計算

pub mod cursor;
pub mod invisibles;
pub mod selection;

use std::ops::Range;

use crate::text::{TextSource, line_end};

/// 長い行の上限（改行を除いたバイト数）。
///
/// エディタコンポーネントに位置を尋ねる手間は、行頭からの長さに比例する。見えている行にこれより長い行があると、
/// 画面は毎フレームの手間を減らすため、描くものを減らす（選択と一致の角を丸めない・その行の空白と行末の印を
/// 描かない・カーソルを点滅させない。検索の一致は見えている所の近くだけ塗る）。整形して行が短くなれば元に戻る。
/// 値は仮のもので、1 行の長さを変えて描く重さを測ってから決める
pub const LONG_LINE_BYTES: usize = 64 * 1024;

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
