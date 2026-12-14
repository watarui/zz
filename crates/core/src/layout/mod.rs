//! 表示のための計算

pub mod cells;
pub mod cursor;
pub mod invisibles;
pub mod status_column;

/// 長い行の上限（改行を除いたバイト数）。これより長い行のあるテキストは、折り返さずに開く（テキストの重さ。
/// [`crate::app::document::LineLength`]）。JSON Lines の案内も、これより長い行では求めない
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
