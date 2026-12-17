//! 行を追う: 編集の前の行が、編集のあとにどの行になるか（[`shifted`]）。`:g` や範囲付きの `:norm` が、まだ当てて
//! いない行の番号を、編集を当てるたびに直すのに使う

use crate::text::{Edit, RopeText, TextSource};

/// 編集の前のテキスト `before` の行 `line` が、編集 `edits` を当てたあとにどの行になるか（その行が消えたら
/// `None`）。`edits` は重ならず、どれも当てる前の座標で数える（[`super::super::step::Edits`] と同じ。並びは問わない）。
///
/// 編集 1 つについて、頭の行を s、終わりの行を e、足す文字列の改行の数を n として、行 X を次のように扱い、全部の
/// 編集のずれを足し合わせる。行数が変わらない編集（n = e − s）は飛ばす。
///
/// | 編集 | 行 X の扱い |
/// | --- | --- |
/// | X < s | そのまま |
/// | X > e | n −（e − s）だけずらす |
/// | s < X < e | 消える |
/// | s = e で、範囲が空・行頭にある・足す文字列が改行で終わる（`O` `P`） | X = s は n だけ下へ |
/// | s = e のほか（行の中の編集） | X = s はそのまま |
/// | s < e で、範囲が行頭から行頭まで（`dd`） | s は消え、e は s + n へ |
/// | s < e で、範囲が行頭からテキストの終わりまで（改行で終わらない最後の行まで消す） | s も e も消える |
/// | s < e のほか（`J`。行末の改行を消す） | s は残り、e は消える |
pub(in crate::next) fn shifted(line: usize, edits: &[Edit], before: &RopeText) -> Option<usize> {
    let mut lines = isize::try_from(line).ok()?;
    for edit in edits {
        let (start, end) = (edit.range.start, edit.range.end);
        let (s, e) = (before.line_of(start), before.line_of(end));
        let n = edit.text.matches('\n').count();
        if n == e - s {
            continue;
        }
        let moved = isize::try_from(n).ok()? - isize::try_from(e - s).ok()?;
        let at_line_start = |offset: usize| before.line_start(before.line_of(offset)) == offset;
        let delta = if line < s {
            0
        } else if line > e {
            moved
        } else if s == e {
            let opens_above = start == end && at_line_start(start) && edit.text.ends_with('\n');
            if opens_above {
                isize::try_from(n).ok()?
            } else {
                0
            }
        } else if line > s && line < e {
            return None;
        } else if at_line_start(start) && at_line_start(end) {
            // 行頭から行頭まで（`dd`）: s は消え、e の行は s + n へ
            if line == s {
                return None;
            }
            moved
        } else if at_line_start(start) && end == before.len() {
            // 改行で終わらない最後の行まで、行ごと消した
            return None;
        } else if line == s {
            // 行の途中から（`J`）: s は残り、e は消える
            0
        } else {
            return None;
        };
        lines = lines.checked_add(delta)?;
    }
    usize::try_from(lines).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// 行 `line` を、`text` に `edits` を当てたあとで追った行
    fn follow(text: &str, edits: &[Edit], line: usize) -> Option<usize> {
        shifted(line, edits, &RopeText::new(text))
    }

    #[test]
    fn deleting_a_line_removes_it_and_pulls_the_lines_below_up() {
        // `dd` の 2 行目（"b\n"）
        let edits = [Edit::new(2..4, "")];
        assert_eq!(follow("a\nb\nc\n", &edits, 0), Some(0));
        assert_eq!(follow("a\nb\nc\n", &edits, 1), None);
        assert_eq!(follow("a\nb\nc\n", &edits, 2), Some(1));
    }

    #[test]
    fn opening_a_line_above_pushes_that_line_down() {
        // `O` の 2 行目（行頭に "new\n"）
        let edits = [Edit::new(2..2, "new\n")];
        assert_eq!(follow("a\nb\nc", &edits, 0), Some(0));
        assert_eq!(follow("a\nb\nc", &edits, 1), Some(2));
        assert_eq!(follow("a\nb\nc", &edits, 2), Some(3));
    }

    #[test]
    fn a_newline_typed_inside_a_line_keeps_that_line() {
        // 2 行目の "bc" の間で改行
        let edits = [Edit::new(3..3, "\n")];
        assert_eq!(follow("a\nbc\nd", &edits, 1), Some(1));
        assert_eq!(follow("a\nbc\nd", &edits, 2), Some(3));
    }

    #[test]
    fn joining_keeps_the_first_line_and_removes_the_joined_one() {
        // `J` の 1 行目（"a\n  b" の改行と字下げを空白に）
        let edits = [Edit::new(1..4, " ")];
        assert_eq!(follow("a\n  b\nc", &edits, 0), Some(0));
        assert_eq!(follow("a\n  b\nc", &edits, 1), None);
        assert_eq!(follow("a\n  b\nc", &edits, 2), Some(1));
    }

    #[test]
    fn deleting_the_last_line_without_a_newline_keeps_the_line_above() {
        // 改行で終わらない最後の行を消す（前の行の改行ごと）
        let edits = [Edit::new(3..5, "")];
        assert_eq!(follow("a\nb\nc", &edits, 1), Some(1));
        assert_eq!(follow("a\nb\nc", &edits, 2), None);
    }

    #[test]
    fn deleting_every_line_without_a_newline_removes_the_first_line_too() {
        let edits = [Edit::new(0..3, "")];
        assert_eq!(follow("a\nb", &edits, 0), None);
        assert_eq!(follow("a\nb", &edits, 1), None);
    }

    #[test]
    fn clearing_the_only_line_keeps_it_as_an_empty_line() {
        // 行の中を消す編集（`S`）と同じ形なので、行は残る
        let edits = [Edit::new(0..1, "")];
        assert_eq!(follow("a", &edits, 0), Some(0));
    }

    #[test]
    fn edits_that_keep_the_line_count_change_no_line() {
        // 2〜3 行目の字下げ（行の数は変わらない）
        let edits = [Edit::new(2..5, "    b\n    c")];
        assert_eq!(follow("a\nb\nc\nd", &edits, 2), Some(2));
        assert_eq!(follow("a\nb\nc\nd", &edits, 3), Some(3));
    }

    #[test]
    fn moving_a_line_to_the_top_drops_it_and_shifts_the_lines_in_between() {
        // `:3m0`: 先頭に "c\n" を足し、元の 3 行目を消す
        let edits = [Edit::new(0..0, "c\n"), Edit::new(4..6, "")];
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 0), Some(1));
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 1), Some(2));
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 2), None);
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 3), Some(3));
    }

    /// 中身がどれも違う行のテキストと、行を消す・新しい行を足すだけの編集（重ならない。どの組み合わせも当てる
    /// 前の座標で数える）。行ごとに消すか、行の前（と最後の行の後ろ）ごとに足す行の数を決める
    #[derive(Debug, Clone)]
    struct Case {
        count: usize,
        newline_at_end: bool,
        deleted: Vec<bool>,
        added: Vec<usize>,
    }

    fn case() -> impl Strategy<Value = Case> {
        (1usize..8, any::<bool>()).prop_flat_map(|(count, newline_at_end)| {
            (
                proptest::collection::vec(proptest::bool::weighted(0.3), count),
                proptest::collection::vec(
                    prop_oneof![3 => Just(0usize), 1 => 1usize..3],
                    count + 1,
                ),
            )
                .prop_map(move |(deleted, added)| Case {
                    count,
                    newline_at_end,
                    deleted,
                    added,
                })
        })
    }

    impl Case {
        fn lines(&self) -> Vec<String> {
            (0..self.count).map(|line| format!("line{line}")).collect()
        }

        fn text(&self) -> String {
            let mut text = self.lines().join("\n");
            if self.newline_at_end {
                text.push('\n');
            }
            text
        }

        /// 足す行と消す行の編集。消す行の前には足さない（同じ所から始まる 2 つの編集にしない）
        fn edits(&self) -> Vec<Edit> {
            let text = RopeText::new(&self.text());
            let start = |line: usize| text.line_start(line);
            let mut edits = Vec::new();
            let mut line = 0;
            while line < self.count {
                if !self.deleted[line] {
                    line += 1;
                    continue;
                }
                let first = line;
                while line < self.count && self.deleted[line] {
                    line += 1;
                }
                let range = if line < self.count || self.newline_at_end {
                    start(first)..start(line)
                } else if first > 0 {
                    // 改行で終わらない最後の行まで消すなら、前の行の改行ごと
                    start(first) - 1..text.len()
                } else {
                    0..text.len()
                };
                edits.push(Edit::new(range, ""));
            }
            for (gap, &count) in self.added.iter().enumerate() {
                if count == 0 || self.deleted.get(gap) == Some(&true) {
                    continue;
                }
                let added: Vec<String> = (0..count)
                    .map(|index| format!("new{gap}.{index}"))
                    .collect();
                let edit = if gap < self.count {
                    Edit::new(start(gap)..start(gap), format!("{}\n", added.join("\n")))
                } else if self.newline_at_end {
                    Edit::new(text.len()..text.len(), format!("{}\n", added.join("\n")))
                } else {
                    Edit::new(text.len()..text.len(), format!("\n{}", added.join("\n")))
                };
                edits.push(edit);
            }
            edits
        }
    }

    /// 重ならない編集を、後ろから当てる
    fn applied(text: &str, edits: &[Edit]) -> String {
        let mut sorted: Vec<&Edit> = edits.iter().collect();
        sorted.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
        let mut text = text.to_string();
        for edit in sorted {
            text.replace_range(edit.range.clone(), &edit.text);
        }
        text
    }

    proptest! {
        /// 追った行には、その行の中身がある。消した行だけが `None`
        #[test]
        fn a_followed_line_holds_the_same_content(case in case()) {
            let before = case.text();
            let edits = case.edits();
            let after = applied(&before, &edits);
            let after_lines: Vec<&str> = after.split('\n').collect();
            for (line, content) in case.lines().iter().enumerate() {
                match follow(&before, &edits, line) {
                    // 改行で終わらない 1 行だけのテキストを全部消すと、行の中を消したのと見分けられないので、行は
                    // 空の行として残る
                    Some(followed) if case.deleted[line] => prop_assert!(
                        case.count == 1
                            && !case.newline_at_end
                            && after_lines.get(followed) == Some(&""),
                        "{:?} の {} 行目 → {:?}", before, line, after
                    ),
                    Some(followed) => prop_assert_eq!(
                        after_lines.get(followed).copied(),
                        Some(content.as_str()),
                        "{:?} の {} 行目 → {:?}", before, line, after
                    ),
                    None => prop_assert!(case.deleted[line], "{:?} の {} 行目", before, line),
                }
            }
        }
    }
}
