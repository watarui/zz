//! ステータスバーに出す列（VS Code と同じ数え方）。
//!
//! 行頭から文字をコードポイントで 1 つずつ数え、タブ文字は次のタブの位置（タブの幅の倍数）まで進める。全角の文字も
//! 結合文字も、UTF-16 で 2 つになる文字も 1 と数える（見た目の幅では数えない）。VS Code の
//! `CursorColumns.toStatusbarColumn` と同じ数え方。

use crate::config::TabWidth;

/// 行頭からカーソルの前までの文字（`before`。塊に分かれていてよい）を数えた列（1 始まり）。`tab_width` はそのタブの
/// タブの幅
#[must_use]
pub fn status_column<'a>(before: impl IntoIterator<Item = &'a str>, tab_width: TabWidth) -> usize {
    let width = tab_width.get();
    let mut column = 0;
    for chunk in before {
        for (index, piece) in chunk.split('\t').enumerate() {
            // 塊の 2 つ目からの切れ目は、どれもタブ文字
            if index > 0 {
                column += width - column % width;
            }
            column += piece.chars().count();
        }
    }
    column + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// タブの幅 4 で、1 つの塊の `before` を数えた列
    fn column(before: &str) -> usize {
        status_column([before], TabWidth::new(4).unwrap())
    }

    #[test]
    fn the_line_start_is_column_one() {
        assert_eq!(column(""), 1);
        assert_eq!(column("abc"), 4);
    }

    /// タブ文字は、次のタブの位置まで進める（ちょうどタブの位置にいても、次の位置まで）
    #[test]
    fn a_tab_goes_to_the_next_tab_stop() {
        assert_eq!(column("\t"), 5);
        assert_eq!(column("ab\t"), 5);
        assert_eq!(column("abcd\t"), 9);
        assert_eq!(column("\t\ta"), 10);
    }

    /// タブの位置は、そのタブのタブの幅で決まる
    #[test]
    fn the_tab_stops_follow_the_tab_width() {
        assert_eq!(status_column(["ab\t"], TabWidth::new(8).unwrap()), 9);
        assert_eq!(status_column(["ab\t"], TabWidth::new(2).unwrap()), 5);
    }

    /// UTF-16 で 2 つになる文字（サロゲートペア）も 1 と数える
    #[test]
    fn a_surrogate_pair_is_one_column() {
        assert_eq!(column("😀"), 2);
        assert_eq!(column("😀\t"), 5);
    }

    /// 全角の文字も 1 と数える（見た目の幅では数えない）
    #[test]
    fn a_full_width_character_is_one_column() {
        assert_eq!(column("あい"), 3);
    }

    /// 結合文字も、コードポイントごとに 1 と数える
    #[test]
    fn a_combining_mark_is_its_own_column() {
        assert_eq!(column("e\u{301}"), 3);
    }

    /// 塊の切れ目をまたいでも、続けて数える
    #[test]
    fn chunks_count_on_from_each_other() {
        let tab_width = TabWidth::new(4).unwrap();
        assert_eq!(status_column(["ab", "\tc"], tab_width), 6);
        assert_eq!(status_column(["a\t", "", "b"], tab_width), 6);
    }
}
