use proptest::prelude::*;

use super::*;
use crate::text::StringText;

fn exact(old: &str, new: &str) -> Vec<ChangeMark> {
    let marked = marks(old, new, None);
    assert_eq!(marked.precision, Precision::Exact);
    marked.marks
}

// 印をたたむ規則

#[test]
fn a_replaced_line_is_modified() {
    assert_eq!(
        exact("a\nb\nc\n", "a\nX\nc\n"),
        [ChangeMark::Modified(1..2)]
    );
}

#[test]
fn an_inserted_line_is_added() {
    assert_eq!(
        exact("a\nb\nc\n", "a\nb\nN\nc\n"),
        [ChangeMark::Added(2..3)]
    );
    // 先頭に足す
    assert_eq!(
        exact("a\nb\nc\n", "N\na\nb\nc\n"),
        [ChangeMark::Added(0..1)]
    );
}

#[test]
fn a_deleted_line_is_a_boundary_above_the_next_line() {
    assert_eq!(
        exact("a\nb\nc\n", "a\nc\n"),
        [ChangeMark::Removed { before: 1 }]
    );
    // 終わりで消したら、境目は行数（ファイルの終わり）
    assert_eq!(
        exact("a\nb\nc\n", "a\nb\n"),
        [ChangeMark::Removed { before: 2 }]
    );
    // 全部消したら、1 行目の上
    assert_eq!(exact("a\nb\nc\n", ""), [ChangeMark::Removed { before: 0 }]);
}

#[test]
fn a_new_text_is_added_and_the_same_text_has_no_marks() {
    assert_eq!(exact("", "a\nb\n"), [ChangeMark::Added(0..2)]);
    assert_eq!(exact("", ""), []);
    assert_eq!(exact("a\nb\n", "a\nb\n"), []);
}

/// 最後の改行の有無だけが違えば、最後の行を「変えた」にする（どちら向きでも）。どちらも改行で終わらなければ、
/// 最後の行は同じ行
#[test]
fn only_the_final_newline_modifies_the_last_line() {
    assert_eq!(exact("a\nb\n", "a\nb"), [ChangeMark::Modified(1..2)]);
    assert_eq!(exact("a\nb", "a\nb\n"), [ChangeMark::Modified(1..2)]);
    assert_eq!(exact("a\nb", "a\nb\nc"), [ChangeMark::Added(2..3)]);
}

/// 消した行と足した行が同じ所にあれば、新しい側の行を全部「変えた」にする（数が違っても）
#[test]
fn replacing_one_line_with_three_modifies_all_three() {
    assert_eq!(
        exact("a\nb\nc\n", "a\nX\nY\nZ\nc\n"),
        [ChangeMark::Modified(1..4)]
    );
    // 3 行を 1 行に置き換えたら、新しい側の 1 行
    assert_eq!(
        exact("a\nX\nY\nZ\nc\n", "a\nb\nc\n"),
        [ChangeMark::Modified(1..2)]
    );
}

/// まとまりごとに印 1 つ。位置は新しい側の行で数える
#[test]
fn each_hunk_has_its_own_mark() {
    assert_eq!(
        exact("a\nb\nc\nd\ne\n", "a\nB\nc\ne\nf\n"),
        [
            ChangeMark::Modified(1..2),
            ChangeMark::Removed { before: 3 },
            ChangeMark::Added(4..5),
        ]
    );
}

/// 上限の時刻を過ぎていたら粗い差分になるが、印の位置は新しい側の行の中にある
#[test]
fn a_passed_deadline_gives_coarse_marks() {
    let old = "a\nb\nc\nd\n".repeat(50);
    let new = old.replace('b', "x");
    let marked = marks(&old, &new, Some(Instant::now()));
    assert_eq!(marked.precision, Precision::Coarse);
    assert_ne!(marked.marks, Vec::<ChangeMark>::new());
    check_layout(&marked.marks, &new).unwrap();
}

// 行からバイトの範囲へ

#[test]
fn changed_lines_cover_whole_lines_with_their_newlines() {
    let text = StringText::new("a\nb\nc\n");
    assert_eq!(ChangeMark::Modified(1..2).bytes(&text), 2..4);
    assert_eq!(ChangeMark::Added(0..1).bytes(&text), 0..2);
    // 改行で終わるテキストの最後の行は、終わりまで
    assert_eq!(ChangeMark::Added(2..3).bytes(&text), 4..6);
    // 改行で終わらない最後の行も空にならない
    let open = StringText::new("a\nb");
    assert_eq!(ChangeMark::Modified(1..2).bytes(&open), 2..3);
    // 足した空の行にも改行の 1 バイトが入る
    let blank = StringText::new("a\n\n");
    assert_eq!(ChangeMark::Added(1..2).bytes(&blank), 2..3);
}

#[test]
fn removed_marks_are_empty_ranges_at_a_line_start_or_the_end() {
    assert_eq!(
        ChangeMark::Removed { before: 1 }.bytes(&StringText::new("a\nc\n")),
        2..2
    );
    // 改行で終わるテキストの終わり（終わりの空の行の頭 = 最後の行の下）
    assert_eq!(
        ChangeMark::Removed { before: 2 }.bytes(&StringText::new("a\nb\n")),
        4..4
    );
    // 改行で終わらないテキストの終わり（行の頭でないので、最後の行の下）
    assert_eq!(
        ChangeMark::Removed { before: 2 }.bytes(&StringText::new("a\nb")),
        3..3
    );
    assert_eq!(
        ChangeMark::Removed { before: 0 }.bytes(&StringText::new("")),
        0..0
    );
}

// 性質

/// `line_diff` と同じ数え方の行数（最後の改行の後ろは行にしない）
fn line_count(text: &str) -> usize {
    text.split_terminator('\n').count()
}

/// 印の最初と最後の位置（消した所は境目の行）
fn span(mark: &ChangeMark) -> (usize, usize) {
    match mark {
        ChangeMark::Added(lines) | ChangeMark::Modified(lines) => (lines.start, lines.end),
        ChangeMark::Removed { before } => (*before, *before),
    }
}

/// 範囲は空でなく新しい側の行の中・昇順・印どうしの間に変わっていない行が 1 行以上ある
fn check_layout(marks: &[ChangeMark], new: &str) -> Result<(), TestCaseError> {
    let lines = line_count(new);
    for mark in marks {
        let (start, end) = span(mark);
        prop_assert!(end <= lines, "{mark:?} は {lines} 行の外");
        if !matches!(mark, ChangeMark::Removed { .. }) {
            prop_assert!(start < end, "{mark:?} が空");
        }
    }
    for pair in marks.windows(2) {
        prop_assert!(
            span(&pair[0]).1 < span(&pair[1]).0,
            "{:?} と {:?} の間に変わっていない行がない",
            pair[0],
            pair[1]
        );
    }
    Ok(())
}

/// `k` 行目の頭のバイト（行数なら終わり）。`line_diff` の数え方の行から、`TextSource` を使わずに数える
fn line_start(text: &str, k: usize) -> usize {
    text.split_terminator('\n')
        .take(k)
        .map(|line| line.len() + 1)
        .sum::<usize>()
        .min(text.len())
}

/// 消した行と足した行のある、変更のまとまりの数（変わっていない行で切る）
fn hunks_with_removed_lines(old: &str, new: &str) -> usize {
    let mut count = 0;
    let mut counted = false;
    for change in line_diff::lines(old, new, None).changes {
        match change {
            LineChange::Same { .. } => counted = false,
            LineChange::Removed { .. } if !counted => {
                count += 1;
                counted = true;
            }
            LineChange::Removed { .. } | LineChange::Added { .. } => {}
        }
    }
    count
}

fn check_marks(old: &str, new: &str) -> Result<(), TestCaseError> {
    let marks = exact(old, new);
    check_layout(&marks, new)?;
    // 足した・変えた行の数の和は、差分の足した行の数と同じ
    let added = line_diff::lines(old, new, None)
        .changes
        .iter()
        .filter(|change| matches!(change, LineChange::Added { .. }))
        .count();
    let covered: usize = marks
        .iter()
        .map(|mark| match mark {
            ChangeMark::Added(lines) | ChangeMark::Modified(lines) => lines.len(),
            ChangeMark::Removed { .. } => 0,
        })
        .sum();
    prop_assert_eq!(covered, added);
    // 消した所と変えた所の数の和は、消した行のあるまとまりの数と同じ
    let with_removed = marks
        .iter()
        .filter(|mark| !matches!(mark, ChangeMark::Added(_)))
        .count();
    prop_assert_eq!(with_removed, hunks_with_removed_lines(old, new));
    // バイトの範囲は、その行の頭から続く行の頭まで（消した所は境目の行の頭）
    let text = StringText::new(new);
    for mark in &marks {
        let (start, end) = span(mark);
        prop_assert_eq!(
            mark.bytes(&text),
            line_start(new, start)..line_start(new, end),
            "{:?}",
            mark
        );
    }
    Ok(())
}

/// 行の並びに、行を足す・消す・置き換える編集を当てたもの（よく似た 2 つのテキスト）
fn edited(lines: &[String], edits: &[(usize, u8, String)]) -> Vec<String> {
    let mut lines = lines.to_vec();
    for (at, kind, line) in edits {
        let at = at % (lines.len() + 1);
        match kind % 3 {
            0 => lines.insert(at, line.clone()),
            1 if at < lines.len() => {
                lines.remove(at);
            }
            _ if at < lines.len() => lines[at].clone_from(line),
            _ => lines.push(line.clone()),
        }
    }
    lines
}

proptest! {
    /// 同じテキストなら印はない
    #[test]
    fn the_same_text_has_no_marks(text in "[ab\n]{0,16}") {
        prop_assert!(exact(&text, &text.clone()).is_empty());
    }

    /// 似ていない 2 つのテキストでも、印の並びと数が差分に合う
    #[test]
    fn marks_follow_the_line_diff(old in "[ab\n]{0,12}", new in "[ab\n]{0,12}") {
        check_marks(&old, &new)?;
    }

    /// 少しだけ編集した 2 つのテキスト（最後の改行の有無も変える）
    #[test]
    fn marks_of_a_few_edits_follow_the_line_diff(
        lines in proptest::collection::vec("[abc]{0,2}", 0..12),
        edits in proptest::collection::vec((0usize..16, 0u8..3, "[abcx]{0,2}"), 0..4),
        old_end in proptest::bool::ANY,
        new_end in proptest::bool::ANY,
    ) {
        let join = |lines: &[String], end: bool| {
            let mut text = lines.join("\n");
            if end && !lines.is_empty() {
                text.push('\n');
            }
            text
        };
        let old = join(&lines, old_end);
        let new = join(&edited(&lines, &edits), new_end);
        check_marks(&old, &new)?;
    }
}
