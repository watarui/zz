//! テキストが変わったあと、覚えていた行（見出しの行）がどの行になったかを決める。
//!
//! 行は番号で覚えているので、それより上で行を足す・消すと、同じ番号が別の行を指す。編集の中身は見ずに、
//! 変わる前と後のテキストだけで決める。元に戻す・やり直すでも、同じ決め方で行が戻る。

use super::Sheet;

/// 変わる前の `row` 行目が、変わったあとの何行目か。
///
/// - その行までが変わっていなければ（変わったのはそれより下）、同じ番号
/// - その行から後ろがそのまま残っていれば（変わったのはそれより上）、その行の今の番号
/// - どちらでもなければ（その行が変わった・消えた・表にその行がない）、同じ番号
///
/// 同じ並びの行が繰り返していて、上で変わったとも下で変わったとも読めるときは、下で変わったことにする
#[must_use]
pub fn followed_row(old: &Sheet, old_text: &str, new: &Sheet, new_text: &str, row: usize) -> usize {
    let Some(start) = old.row_start(row).filter(|_| row < old.row_count()) else {
        return row;
    };
    let next = row
        .checked_add(1)
        .and_then(|next| old.row_start(next))
        .unwrap_or(old_text.len());
    let (Some(through), Some(rest)) = (old_text.get(..next), old_text.get(start..)) else {
        return row;
    };
    if new_text.starts_with(through) || !new_text.ends_with(rest) {
        return row;
    }
    // 残った所が行の先頭から始まるときだけ（行の途中につながったのなら、同じ行ではない）
    let offset = new_text.len() - rest.len();
    let moved = new.locate(offset).row;
    if moved < new.row_count() && new.row_start(moved) == Some(offset) {
        moved
    } else {
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Delimiter;
    use proptest::prelude::*;

    fn followed(old: &str, new: &str, row: usize) -> usize {
        let parse = |text| Sheet::parse(text, Delimiter::Comma);
        followed_row(&parse(old), old, &parse(new), new, row)
    }

    #[test]
    fn follows_rows_inserted_and_deleted_above() {
        let old = "t,1\nname,n\nb,2\n";
        assert_eq!(followed(old, ",\nt,1\nname,n\nb,2\n", 1), 2);
        assert_eq!(followed(old, "x,y\nz,w\nt,1\nname,n\nb,2\n", 1), 3);
        assert_eq!(followed(old, "name,n\nb,2\n", 1), 0);
        // 上の行のセルを書き換えただけなら同じ番号
        assert_eq!(followed(old, "title,1\nname,n\nb,2\n", 1), 1);
        // 上の行にセルの中の改行が入っても、表の行で数える
        assert_eq!(followed(old, "\"t\nu\",1\nname,n\nb,2\n", 1), 1);
        // 最後の改行がないテキストでも
        assert_eq!(followed("t\nname", "name", 1), 0);
        assert_eq!(followed("name", "t\nname", 0), 1);
    }

    #[test]
    fn stays_when_the_change_is_at_or_below_the_row() {
        let old = "t,1\nname,n\nb,2\n";
        assert_eq!(followed(old, old, 1), 1);
        assert_eq!(followed(old, "t,1\nname,n\n,\nb,2\n", 1), 1);
        assert_eq!(followed(old, "t,1\nname,n\n", 1), 1);
        // その行のセルを書き換えた・その行を消した
        assert_eq!(followed(old, "t,1\nheading,n\nb,2\n", 1), 1);
        assert_eq!(followed(old, "t,1\nb,2\n", 1), 1);
        // 列を足した（どの行も変わる）
        assert_eq!(followed(old, "t,,1\nname,,n\nb,,2\n", 1), 1);
        // 表にない行は、そのまま
        assert_eq!(followed(old, "b,2\n", 5), 5);
        assert_eq!(followed("", "a\n", 0), 0);
    }

    /// 同じ行が続いていても、上の行を消したら付いていく。下に同じ並びを足しても動かない
    #[test]
    fn repeated_rows_do_not_confuse_the_row() {
        assert_eq!(followed("h\nh\nb\n", "h\nb\n", 1), 0);
        assert_eq!(followed("a\na\nb\n", "a\na\nb\na\nb\n", 1), 1);
    }

    /// 残った所が行の途中につながったときは、付いていかない
    #[test]
    fn does_not_follow_into_the_middle_of_a_row() {
        assert_eq!(followed("t\nname", "xname", 1), 1);
        assert_eq!(followed("t\nname\n", "\"t\nname\n", 1), 1);
    }

    fn table() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec("[ab,]{0,3}", 1..6)
    }

    fn joined(rows: &[String]) -> String {
        rows.iter().flat_map(|row| [row.as_str(), "\n"]).collect()
    }

    proptest! {
        /// 上に行を足すと、覚えた行は同じ中身の行を指す。元に戻す（逆向き = 上の行を消す）と元の番号に戻る
        #[test]
        fn the_followed_row_keeps_its_content(
            rows in table(),
            added in prop::collection::vec("[cd][cd,]{0,2}", 1..3),
            row in 0usize..6,
            at in 0usize..6,
        ) {
            let row = row.min(rows.len() - 1);
            let at = at.min(row);
            let mut longer = rows.clone();
            longer.splice(at..at, added.iter().cloned());
            let (old, new) = (joined(&rows), joined(&longer));
            let moved = followed(&old, &new, row);
            // 足した行は、元の表にない文字を含むので、取り違えない
            prop_assert_eq!(moved, row + added.len());
            prop_assert_eq!(longer.get(moved), rows.get(row));
            prop_assert_eq!(followed(&new, &old, moved), row);
        }

        /// 覚えた行より下だけが変わっても、番号は変わらない
        #[test]
        fn changes_below_keep_the_row(
            rows in table(),
            below in prop::collection::vec("[cd][cd,]{0,2}", 0..3),
            row in 0usize..6,
        ) {
            let row = row.min(rows.len() - 1);
            let mut changed: Vec<String> = rows.iter().take(row + 1).cloned().collect();
            changed.extend(below);
            prop_assert_eq!(followed(&joined(&rows), &joined(&changed), row), row);
        }
    }
}
