use std::path::PathBuf;

use proptest::prelude::*;

use super::MAX_MARKED_BYTES as L;
use super::*;
use crate::git::FileStatus;
use crate::text::StringText;

fn exact(old: &str, new: &str) -> Vec<ChangeMark> {
    exact_hunks(old, new)
        .into_iter()
        .map(|hunk| hunk.mark)
        .collect()
}

fn exact_hunks(old: &str, new: &str) -> Vec<ChangeHunk> {
    marks(old, new).hunks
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

/// 行の数が多くても最後まで比べる（まとめて 1 つの大きな「変えた」にしない）。印の位置は新しい側の行の中にある
#[test]
fn a_long_text_is_compared_to_the_end() {
    let line = |n: usize| format!("line {n}\n");
    let old: String = (0..200).map(line).collect();
    // 4 行ごとに 1 行を変える（どの行も中身が違うので、まとまりの分かれ方は 1 通り）
    let new: String = (0..200)
        .map(|n| {
            if n % 4 == 1 {
                format!("changed {n}\n")
            } else {
                line(n)
            }
        })
        .collect();
    let marks = exact(&old, &new);
    let expected: Vec<ChangeMark> = (0..50)
        .map(|k| ChangeMark::Modified(4 * k + 1..4 * k + 2))
        .collect();
    assert_eq!(marks, expected);
    check_layout(&marks, &new).unwrap();
}

// 相手の行

fn based(old: &str, new: &str) -> Vec<(ChangeMark, Range<usize>)> {
    exact_hunks(old, new)
        .into_iter()
        .map(|hunk| (hunk.mark, hunk.base))
        .collect()
}

/// まとまりごとの相手の行: 消した・変えたまとまりは消した行、足しただけなら入る所（空）。前のまとまりで行の数が
/// 違っても、相手の側の行で数える
#[test]
fn each_hunk_knows_the_lines_of_the_base() {
    assert_eq!(
        based("a\nb\nc\n", "a\nX\nc\n"),
        [(ChangeMark::Modified(1..2), 1..2)]
    );
    assert_eq!(
        based("a\nb\nc\n", "a\nb\nN\nc\n"),
        [(ChangeMark::Added(2..3), 2..2)]
    );
    assert_eq!(
        based("a\nb\nc\n", "N\na\nb\nc\n"),
        [(ChangeMark::Added(0..1), 0..0)]
    );
    assert_eq!(
        based("a\nb\nc\n", "a\nc\n"),
        [(ChangeMark::Removed { before: 1 }, 1..2)]
    );
    assert_eq!(
        based("a\nb\nc\n", "a\nb\n"),
        [(ChangeMark::Removed { before: 2 }, 2..3)]
    );
    assert_eq!(
        based("a\nb\nc\n", ""),
        [(ChangeMark::Removed { before: 0 }, 0..3)]
    );
    assert_eq!(based("", "a\nb\n"), [(ChangeMark::Added(0..2), 0..0)]);
    assert_eq!(
        based("a\nb\n", "a\nb"),
        [(ChangeMark::Modified(1..2), 1..2)]
    );
    assert_eq!(based("a\nb", "a\nb\nc"), [(ChangeMark::Added(2..3), 2..2)]);
    assert_eq!(
        based("a\nX\nY\nZ\nc\nd\ne\n", "a\nb\nc\ne\nf\n"),
        [
            (ChangeMark::Modified(1..2), 1..4),
            (ChangeMark::Removed { before: 3 }, 5..6),
            (ChangeMark::Added(4..5), 7..7),
        ]
    );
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
    for change in line_diff::lines(old, new).changes {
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
    let added = line_diff::lines(old, new)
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
    check_bases(old, new)
}

/// 相手の行は相手の中・昇順・まとまりの間に変わっていない行が 1 行以上ある。足しただけなら空、ほかは空でない。
/// 長さの和は差分の消した行の数
fn check_bases(old: &str, new: &str) -> Result<(), TestCaseError> {
    let hunks = exact_hunks(old, new);
    for hunk in &hunks {
        prop_assert!(hunk.base.end <= line_count(old), "{hunk:?}");
        prop_assert_eq!(
            hunk.base.is_empty(),
            matches!(hunk.mark, ChangeMark::Added(_)),
            "{:?}",
            hunk
        );
    }
    for pair in hunks.windows(2) {
        prop_assert!(
            pair[0].base.end < pair[1].base.start,
            "{:?} と {:?} の相手の行の間に変わっていない行がない",
            pair[0],
            pair[1]
        );
    }
    let removed = line_diff::lines(old, new)
        .changes
        .iter()
        .filter(|change| matches!(change, LineChange::Removed { .. }))
        .count();
    prop_assert_eq!(
        hunks.iter().map(|hunk| hunk.base.len()).sum::<usize>(),
        removed
    );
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

// 帯の印から `]c` `[c` の行き先へ

fn starts(text: &str, ranges: &[Range<usize>]) -> Vec<usize> {
    change_starts(&StringText::new(text), ranges)
}

#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの帯の範囲をそのまま書く"
)]
fn change_starts_are_the_first_lines_of_the_marks() {
    // 変えた 1 行
    assert_eq!(starts("a\nX\nc\n", &[2..4]), [1]);
    // 途中で消した（`c` の行の上の境目）は、境目のすぐ下の行
    assert_eq!(starts("a\nc\n", &[2..2]), [1]);
    // 終わりで消した（改行で終わる）は、最後の行へ丸める（後ろの空の行は Vim の行でない）
    assert_eq!(starts("a\nb\n", &[4..4]), [1]);
    // 終わりで消した（改行で終わらない。最後の行の下の境目）
    assert_eq!(starts("a\nb", &[3..3]), [1]);
    // 全部消した
    assert_eq!(starts("", &[0..0]), [0]);
    // 編集に追従して隣り合った印（行の印と、そのすぐ下の境目）
    assert_eq!(starts("a\nb\nc\n", &[0..2, 2..2]), [0, 1]);
}

#[test]
fn change_starts_are_sorted_without_duplicates_or_ranges_past_the_end() {
    // 帯の並びが位置の順でなくても、同じ行が 2 つあっても
    assert_eq!(starts("a\nb\nc\nd\n", &[6..8, 0..2, 2..2, 2..4]), [0, 1, 3]);
    // テキストの外にかかる範囲は捨てる
    assert_eq!(starts("a\nb\nc\n", &[0..2, 7..7, 5..9]), [0]);
    assert_eq!(starts("a\n", &[]), Vec::<usize>::new());
}

/// マーク 1 つの行き先は、ガターにそのマークだけがあるときの `]c` の行き先と同じ
#[test]
fn a_change_start_is_the_start_of_that_mark_alone() {
    let text = StringText::new("a\nb\nc\n");
    assert_eq!(change_start(&text, &(2..4)), Some(1));
    assert_eq!(change_start(&text, &(4..4)), Some(2));
    assert_eq!(change_start(&text, &(6..6)), Some(2));
    assert_eq!(change_start(&text, &(5..9)), None);
}

proptest! {
    /// 印のバイトの範囲を、帯がどんな順で返しても（同じ範囲が重なっても、テキストの外の範囲が混ざっても）、行き先は
    /// 昇順・重複なしで、どれも Vim が数える最後の行まで。足した・変えた印は最初の行、消した所の印は境目の行
    /// （終わりの境目は最後の行）
    #[test]
    fn change_starts_are_sorted_lines_of_the_marks(
        old in "[ab\n]{0,12}",
        new in "[ab\n]{0,12}",
        rotate in 0usize..8,
        twice in proptest::bool::ANY,
        outside in proptest::bool::ANY,
    ) {
        let text = StringText::new(new.as_str());
        let marks = exact(&old, &new);
        let mut ranges: Vec<Range<usize>> = marks.iter().map(|mark| mark.bytes(&text)).collect();
        if !ranges.is_empty() {
            let by = rotate % ranges.len();
            ranges.rotate_left(by);
        }
        if twice && let Some(first) = ranges.first().cloned() {
            ranges.push(first);
        }
        if outside {
            ranges.push(new.len() + 1..new.len() + 1);
        }
        let last = line_count(&new).saturating_sub(1);
        let expected: std::collections::BTreeSet<usize> = marks
            .iter()
            .map(|mark| match mark {
                ChangeMark::Added(lines) | ChangeMark::Modified(lines) => lines.start,
                ChangeMark::Removed { before } => (*before).min(last),
            })
            .collect();
        let found = change_starts(&text, &ranges);
        prop_assert!(found.iter().all(|&line| line <= last), "{found:?} は {last} 行目より後ろ");
        prop_assert_eq!(found, expected.into_iter().collect::<Vec<_>>());
    }
}

/// どんなマークでもよい（古いマークはテキストの外を指すことがあるので、行の番号はテキストの行の数を超えてよい。行の
/// マークの範囲が空や逆さでもよい）
fn any_mark() -> impl Strategy<Value = ChangeMark> {
    prop_oneof![
        (0usize..12, 0usize..12).prop_map(|(start, end)| ChangeMark::Added(start..end)),
        (0usize..12, 0usize..12).prop_map(|(start, end)| ChangeMark::Modified(start..end)),
        (0usize..12).prop_map(|before| ChangeMark::Removed { before }),
    ]
}

/// マークの始まりの行を、マークを今のバイトの範囲にしてから求めたもの（`mark_starts` が速く求めるものの定義）
fn starts_through_bytes(text: &impl TextSource, marks: &[ChangeMark]) -> Vec<usize> {
    let ranges: Vec<Range<usize>> = marks.iter().map(|mark| mark.bytes(text)).collect();
    change_starts(text, &ranges)
}

#[test]
fn mark_starts_skip_the_bytes_only_where_the_range_cannot_be_empty() {
    let text = StringText::new("a\nb\nc\n");
    // 最後の行より前から始まる行のマークは、最初の行
    assert_eq!(ChangeMark::Modified(1..2).start_line(&text), Some(1));
    assert_eq!(ChangeMark::Added(2..9).start_line(&text), Some(2));
    // 最後の行（改行の後ろの空の行）から始まるマークは空の範囲になり、Vim が数える最後の行へ丸める
    assert_eq!(ChangeMark::Added(3..4).start_line(&text), Some(2));
    // 古いマークがテキストの外を指していても、テキストの終わりの境目
    assert_eq!(ChangeMark::Modified(7..8).start_line(&text), Some(2));
    assert_eq!(ChangeMark::Removed { before: 1 }.start_line(&text), Some(1));
    let marks = [
        ChangeMark::Modified(2..3),
        ChangeMark::Removed { before: 0 },
        ChangeMark::Added(0..1),
    ];
    assert_eq!(mark_starts(&text, &marks), [0, 2]);
}

proptest! {
    /// マーク 1 つの始まりの行は、マークを今のバイトの範囲にしてから求めたものと同じ（CRLF・全角の文字・空の行・改行で
    /// 終わらないテキストでも。Shell が渡す Rope でも）
    #[test]
    fn a_mark_start_line_is_the_change_start_of_its_bytes(
        text in "[a\nあ\r]{0,16}",
        mark in any_mark(),
    ) {
        let string = StringText::new(text.as_str());
        prop_assert_eq!(
            mark.start_line(&string),
            change_start(&string, &mark.bytes(&string)),
            "{:?}",
            mark
        );
        let rope = crate::text::RopeText::new(&text);
        prop_assert_eq!(
            mark.start_line(&rope),
            change_start(&rope, &mark.bytes(&rope)),
            "{:?}",
            mark
        );
    }

    /// マークの始まりの行の並びは、マークを今のバイトの範囲にしてから `change_starts` で求めたものと同じ（並びの順・
    /// 重なり・テキストの外を指す古いマークがあっても）
    #[test]
    fn mark_starts_are_the_change_starts_of_the_bytes(
        text in "[a\nあ\r]{0,16}",
        marks in proptest::collection::vec(any_mark(), 0..8),
    ) {
        let rope = crate::text::RopeText::new(&text);
        prop_assert_eq!(mark_starts(&rope, &marks), starts_through_bytes(&rope, &marks));
        let string = StringText::new(text.as_str());
        prop_assert_eq!(mark_starts(&string, &marks), starts_through_bytes(&string, &marks));
    }

    /// 計算したマーク（今のテキストと同じ行）でも同じ
    #[test]
    fn mark_starts_of_computed_marks_are_the_change_starts_of_their_bytes(
        old in "[ab\n]{0,12}",
        new in "[ab\n]{0,12}",
    ) {
        let text = StringText::new(new.as_str());
        let marks = exact(&old, &new);
        prop_assert_eq!(mark_starts(&text, &marks), starts_through_bytes(&text, &marks));
    }
}

// カーソルの行から、戻す印へ

fn on_line(text: &str, ranges: &[Range<usize>], line: usize) -> Option<usize> {
    mark_on_line(&StringText::new(text), ranges, line)
}

/// カーソルの行に当たる印: 行の印はその行のどれでも。消した所の印は `]c` の行き先の行（境目のすぐ下の行。終わりの
/// 境目は最後の行）
#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの帯の範囲をそのまま書く"
)]
fn the_cursor_line_finds_the_mark_on_it() {
    // 変えた 2 行
    for (line, found) in [(0, None), (1, Some(0)), (2, Some(0)), (3, None)] {
        assert_eq!(on_line("a\nX\nY\nd\n", &[2..6], line), found, "{line}");
    }
    // 途中で消した（`c` の行の上の境目）
    assert_eq!(on_line("a\nc\n", &[2..2], 0), None);
    assert_eq!(on_line("a\nc\n", &[2..2], 1), Some(0));
    // 終わりで消した（改行で終わる・終わらない）は、最後の行
    assert_eq!(on_line("a\nb\n", &[4..4], 0), None);
    assert_eq!(on_line("a\nb\n", &[4..4], 1), Some(0));
    assert_eq!(on_line("a\nb", &[3..3], 1), Some(0));
    // 全部消した
    assert_eq!(on_line("", &[0..0], 0), Some(0));
    // 編集に追従して隣り合った印（行の印と、そのすぐ下の境目）
    assert_eq!(on_line("a\nb\nc\n", &[0..2, 2..2], 0), Some(0));
    assert_eq!(on_line("a\nb\nc\n", &[0..2, 2..2], 1), Some(1));
    // 同じ行に行の印と境目があれば、行の印
    assert_eq!(on_line("a\nb\nc\n", &[2..2, 2..4], 1), Some(1));
    // テキストの外にかかる範囲は当たらない
    assert_eq!(on_line("a\n", &[4..4], 0), None);
}

proptest! {
    /// `]c` の行き先のどの行でも、その行を行き先にする印に当たる（終わりの境目が最後の行へ丸められて、その上の
    /// 境目と同じ行になるときは、どちらか）
    #[test]
    fn every_line_bracket_c_reaches_is_on_a_mark(old in "[ab\n]{0,12}", new in "[ab\n]{0,12}") {
        let text = StringText::new(new.as_str());
        let ranges: Vec<Range<usize>> = exact(&old, &new).iter().map(|mark| mark.bytes(&text)).collect();
        for line in change_starts(&text, &ranges) {
            let found = mark_on_line(&text, &ranges, line);
            prop_assert!(found.is_some(), "{} 行目", line);
            let start = found.map(|i| change_starts(&text, &ranges[i..=i]));
            prop_assert_eq!(start, Some(vec![line]), "{} 行目", line);
        }
    }
}

// 帯の印を押した所から、当たる印と差分のタブの行へ

fn hit(text: &str, ranges: &[Range<usize>], line: usize, half: RowHalf) -> Option<usize> {
    mark_at_row(&StringText::new(text), ranges, line, half)
}

/// 上半分でも下半分でも同じ印に当たる
fn hit_either(text: &str, ranges: &[Range<usize>], line: usize) -> Option<usize> {
    let upper = hit(text, ranges, line, RowHalf::Upper);
    assert_eq!(
        upper,
        hit(text, ranges, line, RowHalf::Lower),
        "{line} 行目"
    );
    upper
}

#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの帯の範囲をそのまま書く"
)]
fn a_line_mark_is_hit_on_any_of_its_lines() {
    // `a` `X` `Y` `d` の 2・3 行目（1..3）を変えた
    let text = "a\nX\nY\nd\n";
    let ranges = [2..6];
    assert_eq!(hit_either(text, &ranges, 0), None);
    assert_eq!(hit_either(text, &ranges, 1), Some(0));
    assert_eq!(hit_either(text, &ranges, 2), Some(0));
    // 終わりが行の頭なら、その行には描かない
    assert_eq!(hit_either(text, &ranges, 3), None);
    // 改行で終わらない最後の行の印は、その行に
    assert_eq!(hit_either("a\nb", &[2..3], 1), Some(0));
    // テキストの外にかかる範囲は当たらない
    assert_eq!(hit_either("a\n", &[0..9], 0), None);
}

#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの帯の範囲をそのまま書く"
)]
fn a_boundary_mark_is_hit_on_the_half_beside_it() {
    // 途中で消した（`c` の行の上の境目）: `c` の上半分と、`a` の下半分
    let (text, ranges) = ("a\nc\n", [2..2]);
    assert_eq!(hit(text, &ranges, 1, RowHalf::Upper), Some(0));
    assert_eq!(hit(text, &ranges, 1, RowHalf::Lower), None);
    assert_eq!(hit(text, &ranges, 0, RowHalf::Lower), Some(0));
    assert_eq!(hit(text, &ranges, 0, RowHalf::Upper), None);
    // 終わりで消した（改行で終わる）: 最後の行の下半分と、後ろの空の行の上半分
    let (text, ranges) = ("a\nb\n", [4..4]);
    assert_eq!(hit(text, &ranges, 1, RowHalf::Lower), Some(0));
    assert_eq!(hit(text, &ranges, 2, RowHalf::Upper), Some(0));
    assert_eq!(hit(text, &ranges, 1, RowHalf::Upper), None);
    // 終わりで消した（改行で終わらない。最後の行の下の境目）
    assert_eq!(hit("a\nb", &[3..3], 1, RowHalf::Lower), Some(0));
    assert_eq!(hit("a\nb", &[3..3], 1, RowHalf::Upper), None);
    // 頭で消した: 最初の行の上半分
    assert_eq!(hit("b\n", &[0..0], 0, RowHalf::Upper), Some(0));
}

#[test]
fn two_boundaries_around_a_line_are_told_apart_by_the_half() {
    // `a` `b` `c` `d` `e` の `d` の上と下で消した（`Removed{3}` と `Removed{4}`。間の行は `d`）
    let text = "a\nb\nc\nd\ne\n";
    let ranges = [
        ChangeMark::Removed { before: 3 },
        ChangeMark::Removed { before: 4 },
    ]
    .map(|mark| mark.bytes(&StringText::new(text)));
    assert_eq!(hit(text, &ranges, 3, RowHalf::Upper), Some(0));
    assert_eq!(hit(text, &ranges, 3, RowHalf::Lower), Some(1));
    assert_eq!(hit(text, &ranges, 2, RowHalf::Lower), Some(0));
    assert_eq!(hit(text, &ranges, 4, RowHalf::Upper), Some(1));
}

#[test]
fn a_line_mark_wins_over_a_boundary_on_the_same_line() {
    // 編集に追従して隣り合った印（`a` の行の印と、そのすぐ下の境目）
    let text = "a\nb\nc\n";
    let ranges = [2..2, 0..2];
    assert_eq!(hit(text, &ranges, 0, RowHalf::Lower), Some(1));
    assert_eq!(hit(text, &ranges, 1, RowHalf::Upper), Some(0));
}

#[test]
fn the_anchor_line_is_the_first_line_or_the_line_below_the_boundary() {
    let anchor = |text: &str, range: Range<usize>| anchor_line(&StringText::new(text), &range);
    // 変えた 2 行目
    assert_eq!(anchor("a\nX\nc\n", 2..4), 2);
    // 途中で消した: 境目のすぐ下の `c`（2 行目）
    assert_eq!(anchor("a\nc\n", 2..2), 2);
    // 終わりで消した: 最後の行の次（改行で終わっても、終わらなくても）
    assert_eq!(anchor("a\nb\n", 4..4), 3);
    assert_eq!(anchor("a\nb", 3..3), 3);
    // 頭で消した
    assert_eq!(anchor("b\n", 0..0), 1);
}

#[test]
fn a_press_on_a_mark_carries_the_base_and_the_anchor_line() {
    // `X` の行を変えた・`c` の行の上で消した
    let text = StringText::new("a\nX\nc\n");
    let ranges = [2..4, 4..4];
    let press = |row, half| MarkPress::on_row(&text, &ranges, row, half, BaseSource::Head);
    assert_eq!(
        press(1, RowHalf::Upper),
        Some(MarkPress {
            row: 1,
            half: RowHalf::Upper,
            source: BaseSource::Head,
            line: 2,
        })
    );
    assert_eq!(press(2, RowHalf::Upper).map(|press| press.line), Some(3));
    assert_eq!(press(0, RowHalf::Upper), None);
}

#[test]
fn a_target_finds_the_mark_on_the_cursor_line_or_where_it_was_pressed() {
    // `X` の行を変えた・終わりで消した
    let text = StringText::new("a\nX\nc\n");
    let ranges = [2..4, 6..6];
    assert_eq!(MarkTarget::CursorLine(1).find(&text, &ranges), Some(0));
    assert_eq!(MarkTarget::CursorLine(0).find(&text, &ranges), None);
    // 終わりで消した所は、カーソルなら最後の行、押すなら最後の行の下半分
    assert_eq!(MarkTarget::CursorLine(2).find(&text, &ranges), Some(1));
    let pressed = |row, half| MarkTarget::Pressed { row, half }.find(&text, &ranges);
    assert_eq!(pressed(2, RowHalf::Lower), Some(1));
    assert_eq!(pressed(2, RowHalf::Upper), None);
}

/// 行 `line` の画面の行（上端 `y`）
fn drawn_row(line: usize, y: f32) -> RowDraw {
    RowDraw {
        line,
        bytes: 0..0,
        y,
        left: 0.0,
        right: 0.0,
        number: None,
        pieces: Vec::new(),
        label: None,
    }
}

#[test]
fn a_press_on_the_strip_finds_the_line_and_its_half() {
    // 行の高さ 10。1 行目は 2 つの画面の行に折り返している
    let rows = [
        drawn_row(0, 0.0),
        drawn_row(1, 10.0),
        drawn_row(1, 20.0),
        drawn_row(2, 30.0),
    ];
    assert_eq!(pressed_row(&rows, 10.0, 2.0), Some((0, RowHalf::Upper)));
    assert_eq!(pressed_row(&rows, 10.0, 8.0), Some((0, RowHalf::Lower)));
    // 折り返した行は、2 つの画面の行をまとめた高さの半分で分ける
    assert_eq!(pressed_row(&rows, 10.0, 18.0), Some((1, RowHalf::Upper)));
    assert_eq!(pressed_row(&rows, 10.0, 21.0), Some((1, RowHalf::Lower)));
    assert_eq!(pressed_row(&rows, 10.0, 39.0), Some((2, RowHalf::Lower)));
    // 描いた画面の行の外
    assert_eq!(pressed_row(&rows, 10.0, 40.0), None);
    assert_eq!(pressed_row(&rows, 10.0, -1.0), None);
}

#[test]
fn bases_are_named_for_the_log() {
    assert_eq!(BaseSource::Head.name(), "head");
    assert_eq!(BaseSource::Saved.name(), "saved");
}

proptest! {
    /// 計算した印の範囲のどれも、その印の行き先の行で押すと（消した所は境目のすぐ下の行の上半分）、その印に当たる。
    /// 差分のタブの行は、行き先の行の次の番号（1 始まり）
    #[test]
    fn every_mark_is_hit_at_its_start(old in "[ab\n]{0,12}", new in "[ab\n]{0,12}") {
        let text = StringText::new(new.as_str());
        let marks = exact(&old, &new);
        let ranges: Vec<Range<usize>> = marks.iter().map(|mark| mark.bytes(&text)).collect();
        for (i, mark) in marks.iter().enumerate() {
            let (line, half) = match mark {
                ChangeMark::Added(lines) | ChangeMark::Modified(lines) => (lines.start, RowHalf::Lower),
                ChangeMark::Removed { before } => (*before, RowHalf::Upper),
            };
            prop_assert_eq!(mark_at_row(&text, &ranges, line, half), Some(i), "{:?}", mark);
            prop_assert_eq!(anchor_line(&text, &ranges[i]), line + 1, "{:?}", mark);
        }
    }
}

// 変更を戻す

/// `now` の `region` を `base` の `lines` に戻す置き換え（範囲・入れる文字列）と、当てたあとのテキスト
fn restore(
    base: &str,
    lines: Range<usize>,
    now: &str,
    region: Range<usize>,
) -> (Range<usize>, String, String) {
    let Restoration { range, text } = restoration(base, &lines, &StringText::new(now), &region);
    let mut restored = now.to_string();
    restored.replace_range(range.clone(), &text);
    (range, text, restored)
}

/// 計算したばかりの印を戻すと、相手と同じになる（改行で終わらないテキストの終わり・頭で消した所も）。表の印と
/// 相手の行は、`marks` が返すものと同じ
#[test]
fn a_fresh_mark_is_restored_to_the_lines_of_the_base() {
    for (base, lines, now, region, range, text) in [
        ("a\nb\nc\n", 1..2, "a\nX\nc\n", 2..4, 2..4, "b\n"),
        ("a\nb\nc\n", 2..2, "a\nb\nN\nc\n", 4..6, 4..6, ""),
        ("a\nb\nc\n", 1..2, "a\nc\n", 2..2, 2..2, "b\n"),
        ("a\nb\nc\n", 2..3, "a\nb\n", 4..4, 4..4, "c\n"),
        // 最後の改行だけ消した・足した
        ("a\nb\n", 1..2, "a\nb", 2..3, 2..3, "b\n"),
        ("a\nb", 1..2, "a\nb\n", 2..4, 2..4, "b"),
        // 改行で終わらないテキストの終わりで消した: 前の行に改行を足して戻す
        ("a\nb\nc", 2..3, "a\nb", 3..3, 3..3, "\nc"),
        // 改行で終わらないテキストの終わりに足した: 前の行の改行ごと消す
        ("a\nb", 2..2, "a\nb\nc", 4..5, 3..5, ""),
        // 全部消した
        ("a\n", 0..1, "", 0..0, 0..0, "a\n"),
        // 頭で消した
        ("a\nb\nc\n", 0..1, "b\nc\n", 0..0, 0..0, "a\n"),
        ("a\nb", 0..1, "b", 0..0, 0..0, "a\n"),
    ] {
        let hunks = exact_hunks(base, now);
        assert_eq!(hunks.len(), 1, "{now:?}");
        assert_eq!(hunks[0].base, lines, "{now:?}");
        assert_eq!(
            hunks[0].mark.bytes(&StringText::new(now)),
            region,
            "{now:?}"
        );
        let (found, inserted, restored) = restore(base, lines, now, region);
        assert_eq!((found, inserted.as_str()), (range, text), "{now:?}");
        assert_eq!(restored, base, "{now:?}");
    }
}

/// 印が古い間（計算のあとに打った）: 行の途中へずれた範囲は行に広げる。相手の最後の行（改行なし）を後ろに行の
/// ある所へ戻しても、行をつながない。テキストの外にかかる範囲は終わりまでに縮める
#[test]
fn a_stale_region_is_restored_as_whole_lines() {
    let owned = |(range, text, restored): (Range<usize>, &str, &str)| {
        (range, text.to_string(), restored.to_string())
    };
    // 印の頭に打った字（範囲は後ろへずれる）も、行ごと相手の行に戻る
    assert_eq!(
        restore("a\nb\nc\n", 1..2, "a\nxyX\nc\n", 4..6),
        owned((2..6, "b\n", "a\nb\nc\n"))
    );
    // 消した所の印が行の途中にある
    assert_eq!(
        restore("a\nb\nc\n", 1..2, "a\nxc\n", 3..3),
        owned((2..2, "b\n", "a\nb\nxc\n"))
    );
    // 変えた印の終わりが行の途中にある
    assert_eq!(
        restore("a\nb\nc\n", 1..2, "a\nXY\nc\n", 2..3),
        owned((2..5, "b\n", "a\nb\nc\n"))
    );
    // 相手の最後の行（改行なし）を、後ろに行がある所へ戻す
    assert_eq!(
        restore("a\nb", 1..2, "a\nX\nc\n", 2..4),
        owned((2..4, "b\n", "a\nb\nc\n"))
    );
    // テキストの外にかかる
    assert_eq!(
        restore("a\nb\n", 1..2, "a\nX", 2..9),
        owned((2..3, "b\n", "a\nb\n"))
    );
}

/// 計算した印のまとまりを、後ろから順に戻したテキスト（後ろを当てても、前のまとまりの範囲は動かない）
fn restore_all(old: &str, new: &str, hunks: &[ChangeHunk]) -> String {
    let regions: Vec<Range<usize>> = {
        let text = StringText::new(new);
        hunks.iter().map(|hunk| hunk.mark.bytes(&text)).collect()
    };
    let mut restored = new.to_string();
    for (hunk, region) in hunks.iter().zip(&regions).rev() {
        let Restoration { range, text } =
            restoration(old, &hunk.base, &StringText::new(restored.as_str()), region);
        restored.replace_range(range, &text);
    }
    restored
}

/// `line_diff` と同じ数え方の行の並びをつなぐ（`end` なら最後の行のあとに改行）
fn joined(lines: &[String], end: bool) -> String {
    let mut text = lines.join("\n");
    if end && !lines.is_empty() {
        text.push('\n');
    }
    text
}

/// 行の頭か（テキストの頭も）
fn is_line_start(text: &str, at: usize) -> bool {
    at == 0 || text.as_bytes().get(at - 1) == Some(&b'\n')
}

/// 印の範囲を行の途中へずらしたもの（頭を +1、終わりを −1。行の頭やテキストの終わりに着くなら、ずらさない）
fn shifted_inside(text: &str, region: &Range<usize>) -> Range<usize> {
    let start = region.start + 1;
    if region.is_empty() {
        return if start < text.len() && !is_line_start(text, start) {
            start..start
        } else {
            region.clone()
        };
    }
    let start = if start < region.end && !is_line_start(text, start) {
        start
    } else {
        region.start
    };
    let end = region.end - 1;
    let end = if end > start && !is_line_start(text, end) {
        end
    } else {
        region.end
    };
    start..end
}

proptest! {
    /// 法則: 計算した印のまとまりを後ろから順に戻すと、ちょうど比べる相手になる（改行で終わらない・CR を含む・
    /// 複数バイトの文字を含むテキストも）
    #[test]
    fn restoring_every_hunk_gives_the_base(old in "[aあ\r\n]{0,12}", new in "[aあ\r\n]{0,12}") {
        let hunks = marks(&old, &new).hunks;
        prop_assert_eq!(restore_all(&old, &new, &hunks), old);
    }

    /// 少しだけ編集した 2 つのテキスト（最後の改行の有無も変える）でも、法則が成り立つ
    #[test]
    fn restoring_every_hunk_of_a_few_edits_gives_the_base(
        lines in proptest::collection::vec("[abc]{0,2}", 0..12),
        edits in proptest::collection::vec((0usize..16, 0u8..3, "[abcx]{0,2}"), 0..4),
        old_end in proptest::bool::ANY,
        new_end in proptest::bool::ANY,
    ) {
        let old = joined(&lines, old_end);
        let new = joined(&edited(&lines, &edits), new_end);
        let hunks = marks(&old, &new).hunks;
        prop_assert_eq!(restore_all(&old, &new, &hunks), old);
    }

    /// 行も編集も多い（まとまりの数も増える）2 つのテキストでも、法則が成り立つ
    #[test]
    fn restoring_every_hunk_of_many_edits_gives_the_base(
        lines in proptest::collection::vec("[abc]{0,2}", 0..24),
        edits in proptest::collection::vec((0usize..32, 0u8..3, "[abcx]{0,2}"), 0..8),
        old_end in proptest::bool::ANY,
        new_end in proptest::bool::ANY,
    ) {
        let old = joined(&lines, old_end);
        let new = joined(&edited(&lines, &edits), new_end);
        let hunks = marks(&old, &new).hunks;
        prop_assert_eq!(restore_all(&old, &new, &hunks), old);
    }

    /// 行の途中へずらした範囲（頭を +1、終わりを −1）で戻しても、ずらす前と同じ置き換えになり、戻したあとの行の数は
    /// 「範囲の前の行 + 相手の行 + 範囲の後ろの行」（行がつながらない）
    #[test]
    fn a_region_shifted_inside_its_lines_restores_whole_lines(
        lines in proptest::collection::vec("[ab]{1,2}", 0..10),
        edits in proptest::collection::vec((0usize..16, 0u8..3, "[abx]{1,2}"), 0..4),
        old_end in proptest::bool::ANY,
        new_end in proptest::bool::ANY,
    ) {
        let old = joined(&lines, old_end);
        let new = joined(&edited(&lines, &edits), new_end);
        let text = StringText::new(new.as_str());
        for hunk in marks(&old, &new).hunks {
            let region = hunk.mark.bytes(&text);
            let shifted = shifted_inside(&new, &region);
            let exact = restoration(&old, &hunk.base, &text, &region);
            prop_assert_eq!(restoration(&old, &hunk.base, &text, &shifted), exact.clone(), "{:?}", shifted);
            let mut restored = new.clone();
            restored.replace_range(exact.range, &exact.text);
            prop_assert_eq!(
                line_count(&restored),
                line_count(&new[..region.start]) + hunk.base.len() + line_count(&new[region.end..]),
                "{:?} を戻した {:?}",
                hunk,
                restored
            );
        }
    }
}

// 状態機械

const ON_TEXT: ChangeMarksEvent = ChangeMarksEvent::Placed {
    setting: Setting::On,
    body: ChangeMarksBodyKind::Text,
};

fn placed(setting: Setting, body: ChangeMarksBodyKind) -> ChangeMarksEvent {
    ChangeMarksEvent::Placed { setting, body }
}

fn head(n: u64) -> Tracking {
    Tracking::InHead(HeadStamp(n))
}

/// 読みを頼んだ番号（頼んでいなければ落ちる）
fn ticket_in(effects: &[ChangeMarksEffect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            ChangeMarksEffect::ReadBase { ticket, .. } => Some(*ticket),
            _ => None,
        })
        .unwrap()
}

/// 計算を頼んだ世代（頼んでいなければ落ちる）
fn generation_in(effects: &[ChangeMarksEffect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            ChangeMarksEffect::Compute { generation, .. } => Some(*generation),
            _ => None,
        })
        .unwrap()
}

fn read(ticket: u64, len: usize) -> ChangeMarksEvent {
    ChangeMarksEvent::BaseRead {
        ticket,
        outcome: BaseOutcome::Read { len },
    }
}

fn computed(generation: u64, hunks: Vec<ChangeHunk>) -> ChangeMarksEvent {
    ChangeMarksEvent::Computed {
        generation,
        marked: Marked { hunks },
    }
}

/// 開いたファイル（`len` バイト）で帯を取り、git の情報が届いて、読みを頼んだところ
fn reading(tracking: Tracking, len: usize) -> (ChangeMarks, u64) {
    let mut machine = ChangeMarks::new(FileKind::File, len);
    assert_eq!(machine.handle(ON_TEXT), [ChangeMarksEffect::ReserveStrip]);
    let effects = machine.handle(ChangeMarksEvent::GitRead(tracking));
    let ticket = ticket_in(&effects);
    (machine, ticket)
}

/// 比べる相手を読めて、計算を頼んだところ（頼んだ世代）
fn computing(tracking: Tracking) -> (ChangeMarks, u64) {
    let (mut machine, ticket) = reading(tracking, 10);
    let effects = machine.handle(read(ticket, 10));
    let generation = generation_in(&effects);
    (machine, generation)
}

/// 印を出したところ
fn marked(tracking: Tracking) -> ChangeMarks {
    let (mut machine, generation) = computing(tracking);
    let hunks = vec![ChangeHunk {
        mark: ChangeMark::Added(0..1),
        base: 0..0,
    }];
    assert_eq!(
        machine.handle(computed(generation, hunks.clone())),
        [ChangeMarksEffect::Show(hunks)]
    );
    assert_eq!(machine.display(), ChangeMarksDisplay::Marked);
    machine
}

/// 開いて帯を取り、git の情報で相手を決め、読めたら計算し、済んだら出す
#[test]
fn opening_a_file_reads_the_base_and_shows_the_marks() {
    let mut machine = ChangeMarks::new(FileKind::File, 10);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Disabled)
    );
    // git の情報が届くまでは読まない
    assert_eq!(machine.handle(ON_TEXT), [ChangeMarksEffect::ReserveStrip]);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::NotYet)
    );
    let effects = machine.handle(ChangeMarksEvent::GitRead(Tracking::NotInHead));
    assert_eq!(
        effects,
        [ChangeMarksEffect::ReadBase {
            source: BaseSource::Saved,
            ticket: ticket_in(&effects)
        }]
    );
    let effects = machine.handle(read(ticket_in(&effects), 10));
    assert_eq!(
        effects,
        [ChangeMarksEffect::Compute {
            generation: generation_in(&effects),
            wait: Duration::ZERO
        }]
    );
    assert!(machine.holds_base());
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::NotYet)
    );
    assert_eq!(
        machine.handle(computed(generation_in(&effects), Vec::new())),
        [ChangeMarksEffect::Show(Vec::new())]
    );
    assert_eq!(machine.display(), ChangeMarksDisplay::Marked);
}

/// HEAD にあるファイルは HEAD と比べる
#[test]
fn a_file_in_head_reads_head() {
    let mut machine = ChangeMarks::new(FileKind::File, 10);
    machine.handle(ON_TEXT);
    let effects = machine.handle(ChangeMarksEvent::GitRead(head(1)));
    assert!(matches!(
        effects[..],
        [ChangeMarksEffect::ReadBase {
            source: BaseSource::Head,
            ..
        }]
    ));
}

/// 比べる相手は git の情報が届いてから決まり、新しい場所では git の情報を待ち直す。無題のタブにはない
#[test]
fn the_base_source_is_known_once_git_is_read() {
    let mut machine = ChangeMarks::new(FileKind::File, 10);
    machine.handle(ON_TEXT);
    assert_eq!(machine.base_source(), None);
    machine.handle(ChangeMarksEvent::GitRead(Tracking::NotInHead));
    assert_eq!(machine.base_source(), Some(BaseSource::Saved));
    machine.handle(ChangeMarksEvent::GitRead(head(1)));
    assert_eq!(machine.base_source(), Some(BaseSource::Head));
    machine.handle(ChangeMarksEvent::Located(FileKind::File));
    assert_eq!(machine.base_source(), None);
    assert_eq!(ChangeMarks::new(FileKind::Untitled, 0).base_source(), None);
}

/// 無題のタブは帯の場所だけを取り、読まない
#[test]
fn an_untitled_tab_reserves_the_strip_and_never_reads() {
    let mut machine = ChangeMarks::new(FileKind::Untitled, 10);
    assert_eq!(machine.handle(ON_TEXT), [ChangeMarksEffect::ReserveStrip]);
    assert_eq!(
        machine.handle(ChangeMarksEvent::GitRead(Tracking::NotInHead)),
        []
    );
    assert_eq!(machine.handle(ChangeMarksEvent::SavedChanged), []);
    assert_eq!(machine.handle(ChangeMarksEvent::TextChanged { len: 3 }), []);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Untitled)
    );
}

/// 同じ設定と本文の種類は何度来ても何もしない（カーソルが動くたびに来る）
#[test]
fn placing_the_same_values_does_nothing() {
    let mut machine = marked(Tracking::NotInHead);
    assert_eq!(machine.handle(ON_TEXT), []);
    assert_eq!(
        machine.placement(),
        (Setting::On, ChangeMarksBodyKind::Text)
    );
}

/// 設定を切ると帯をなくし、読んだものを忘れる。入れ直すと読み直す。切る前の読み・計算の結果は捨てる
#[test]
fn turning_off_releases_the_strip_and_turning_on_reads_again() {
    let (mut machine, ticket) = reading(Tracking::NotInHead, 10);
    assert_eq!(
        machine.handle(placed(Setting::Off, ChangeMarksBodyKind::Text)),
        [ChangeMarksEffect::ReleaseStrip]
    );
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Disabled)
    );
    assert_eq!(machine.handle(read(ticket, 10)), []);
    let effects = machine.handle(ON_TEXT);
    assert_eq!(effects[0], ChangeMarksEffect::ReserveStrip);
    let again = ticket_in(&effects);
    assert_ne!(again, ticket);

    let (mut machine, generation) = computing(Tracking::NotInHead);
    machine.handle(placed(Setting::Off, ChangeMarksBodyKind::Text));
    assert!(!machine.holds_base());
    machine.handle(ON_TEXT);
    assert_eq!(machine.handle(computed(generation, Vec::new())), []);
}

/// 表・プレビューの間は計算しない（印は残す）。テキストに戻ると計算し直す
#[test]
fn covered_text_keeps_its_marks_and_recomputes_on_return() {
    let (mut machine, generation) = computing(Tracking::NotInHead);
    assert_eq!(
        machine.handle(placed(Setting::On, ChangeMarksBodyKind::Covered)),
        []
    );
    // 隠す前に頼んだ計算は捨てる
    assert_eq!(machine.handle(computed(generation, Vec::new())), []);
    assert_eq!(
        machine.handle(ChangeMarksEvent::TextChanged { len: 11 }),
        []
    );
    let effects = machine.handle(ON_TEXT);
    assert_eq!(
        effects,
        [ChangeMarksEffect::Compute {
            generation: generation_in(&effects),
            wait: Duration::ZERO
        }]
    );

    let mut machine = marked(Tracking::NotInHead);
    machine.handle(placed(Setting::On, ChangeMarksBodyKind::Covered));
    assert_eq!(machine.display(), ChangeMarksDisplay::Marked);
}

/// 差分の一覧には帯がない
#[test]
fn the_diff_listing_has_no_strip() {
    let mut machine = ChangeMarks::new(FileKind::Untitled, 10);
    machine.handle(ON_TEXT);
    assert_eq!(
        machine.handle(placed(Setting::On, ChangeMarksBodyKind::Listing)),
        [ChangeMarksEffect::ReleaseStrip]
    );
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Listing)
    );
}

/// 名前を付けて保存したら、印と写しを捨てて git の情報を待ち直す
#[test]
fn a_new_location_waits_for_git_again() {
    let mut machine = marked(head(1));
    assert_eq!(
        machine.handle(ChangeMarksEvent::Located(FileKind::File)),
        [ChangeMarksEffect::Clear]
    );
    assert!(!machine.holds_base());
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::NotYet)
    );
    // 待っていた間は何も出していないので、消さずに読む
    assert!(matches!(
        machine.handle(ChangeMarksEvent::GitRead(head(1)))[..],
        [ChangeMarksEffect::ReadBase { .. }]
    ));
}

/// 同じ git の情報は読み直さない（タブに戻るたびに届く）
#[test]
fn the_same_git_information_is_not_read_again() {
    let (mut machine, _) = reading(head(1), 10);
    assert_eq!(machine.handle(ChangeMarksEvent::GitRead(head(1))), []);
    let mut machine = marked(Tracking::NotInHead);
    assert_eq!(
        machine.handle(ChangeMarksEvent::GitRead(Tracking::NotInHead)),
        []
    );
}

/// git の情報が変わったら（コミットした・ブランチを替えた・HEAD に入った）、捨てて読み直す。前の読みは捨てる
#[test]
fn changed_git_information_reads_the_new_base() {
    let (mut machine, old) = reading(Tracking::NotInHead, 10);
    let effects = machine.handle(ChangeMarksEvent::GitRead(head(1)));
    let new = ticket_in(&effects);
    assert_eq!(
        effects,
        [
            ChangeMarksEffect::Clear,
            ChangeMarksEffect::ReadBase {
                source: BaseSource::Head,
                ticket: new
            }
        ]
    );
    assert_eq!(machine.handle(read(old, 10)), []);
    assert!(matches!(
        machine.handle(read(new, 10))[..],
        [ChangeMarksEffect::Compute { .. }]
    ));
    let effects = machine.handle(ChangeMarksEvent::GitRead(head(2)));
    assert_eq!(effects[0], ChangeMarksEffect::Clear);
    assert!(!machine.holds_base());
}

/// 保存済みと比べているなら、保存・読み直しで読み直す。HEAD と比べているなら何もしない
#[test]
fn saving_reads_the_saved_base_again_but_not_head() {
    let mut machine = marked(Tracking::NotInHead);
    let effects = machine.handle(ChangeMarksEvent::SavedChanged);
    assert_eq!(
        effects,
        [
            ChangeMarksEffect::Clear,
            ChangeMarksEffect::ReadBase {
                source: BaseSource::Saved,
                ticket: ticket_in(&effects)
            }
        ]
    );
    let mut machine = marked(head(1));
    assert_eq!(machine.handle(ChangeMarksEvent::SavedChanged), []);
    assert_eq!(machine.display(), ChangeMarksDisplay::Marked);
    // git の情報を待っている間も何もしない
    let mut machine = ChangeMarks::new(FileKind::File, 10);
    machine.handle(ON_TEXT);
    assert_eq!(machine.handle(ChangeMarksEvent::SavedChanged), []);
}

/// 大きい相手（上限を 1 バイト超える）は出さない。上限ちょうどは計算する
#[test]
fn a_base_over_the_limit_is_withheld() {
    let (mut machine, ticket) = reading(Tracking::NotInHead, 10);
    assert_eq!(
        machine.handle(read(ticket, L + 1)),
        [ChangeMarksEffect::Clear]
    );
    assert!(!machine.holds_base());
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
    let (mut machine, ticket) = reading(Tracking::NotInHead, 10);
    assert!(matches!(
        machine.handle(read(ticket, L))[..],
        [ChangeMarksEffect::Compute { .. }]
    ));
}

/// 読めなかった相手は出さない（知らせも出さない）
#[test]
fn an_unreadable_base_is_withheld() {
    let (mut machine, ticket) = reading(head(1), 10);
    let failed = ChangeMarksEvent::BaseRead {
        ticket,
        outcome: BaseOutcome::Failed,
    };
    assert_eq!(machine.handle(failed), [ChangeMarksEffect::Clear]);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Unreadable)
    );
}

/// 打ったら待ってから計算し直す。打つ前に頼んだ計算の結果は捨てる
#[test]
fn typing_recomputes_after_the_delay_and_drops_older_results() {
    let (mut machine, before) = computing(Tracking::NotInHead);
    let effects = machine.handle(ChangeMarksEvent::TextChanged { len: 12 });
    let after = generation_in(&effects);
    assert_eq!(
        effects,
        [ChangeMarksEffect::Compute {
            generation: after,
            wait: COMPUTE_DELAY
        }]
    );
    assert_eq!(machine.handle(computed(before, Vec::new())), []);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::NotYet)
    );
    let hunks = vec![ChangeHunk {
        mark: ChangeMark::Modified(0..1),
        base: 0..1,
    }];
    assert_eq!(
        machine.handle(computed(after, hunks.clone())),
        [ChangeMarksEffect::Show(hunks)]
    );
}

/// 本文が上限を超えたら印と写しを捨て、上限に戻ったら読み直す（大きさは今の長さで見る）
#[test]
fn a_text_over_the_limit_clears_until_it_shrinks() {
    let mut machine = marked(Tracking::NotInHead);
    assert_eq!(
        machine.handle(ChangeMarksEvent::TextChanged { len: L + 1 }),
        [ChangeMarksEffect::Clear]
    );
    assert!(!machine.holds_base());
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
    assert_eq!(
        machine.handle(ChangeMarksEvent::TextChanged { len: L + 2 }),
        []
    );
    let effects = machine.handle(ChangeMarksEvent::TextChanged { len: L });
    assert!(matches!(
        effects[..],
        [ChangeMarksEffect::ReadBase {
            source: BaseSource::Saved,
            ..
        }]
    ));
    // 読んでいる途中に超えたら、その読みも捨てる
    let (mut machine, ticket) = reading(Tracking::NotInHead, 10);
    assert_eq!(
        machine.handle(ChangeMarksEvent::TextChanged { len: L + 1 }),
        [ChangeMarksEffect::Clear]
    );
    assert_eq!(machine.handle(read(ticket, 10)), []);
}

/// 印を出す上限は、大きいテキストの上限（色付けを切る大きさ）より大きい。大きいテキストでも、上限の内なら相手を読んで
/// 計算する
#[test]
fn a_large_text_within_the_limit_is_marked() {
    use crate::app::document::LARGE_TEXT_BYTES;

    let (mut machine, ticket) = reading(Tracking::NotInHead, LARGE_TEXT_BYTES + 1);
    assert!(matches!(
        machine.handle(read(ticket, LARGE_TEXT_BYTES + 1))[..],
        [ChangeMarksEffect::Compute { .. }]
    ));
    assert!(machine.holds_base());
}

/// 開いたときに上限を超えていれば読まない。上限の内に戻ってから読む
#[test]
fn a_text_over_the_limit_at_opening_is_not_read() {
    let mut machine = ChangeMarks::new(FileKind::File, L + 1);
    machine.handle(ON_TEXT);
    assert_eq!(
        machine.handle(ChangeMarksEvent::GitRead(Tracking::NotInHead)),
        []
    );
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
    assert!(matches!(
        machine.handle(ChangeMarksEvent::TextChanged { len: 5 })[..],
        [ChangeMarksEffect::ReadBase { .. }]
    ));
}

/// 配色が変わったら、出している印だけを計算し直す
#[test]
fn restyling_recomputes_only_shown_marks() {
    let (mut machine, _) = computing(Tracking::NotInHead);
    assert_eq!(machine.handle(ChangeMarksEvent::Restyled), []);
    let mut machine = marked(Tracking::NotInHead);
    assert!(matches!(
        machine.handle(ChangeMarksEvent::Restyled)[..],
        [ChangeMarksEffect::Compute {
            wait: Duration::ZERO,
            ..
        }]
    ));
}

/// 出していないわけは、設定 → 差分の一覧 → 無題 → 大きさ → 読めない の順に見る
#[test]
fn withheld_reasons_have_an_order() {
    let mut machine = ChangeMarks::new(FileKind::Untitled, L + 1);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Disabled)
    );
    machine.handle(placed(Setting::On, ChangeMarksBodyKind::Listing));
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Listing)
    );
    machine.handle(ON_TEXT);
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::Untitled)
    );
    let (mut machine, ticket) = reading(Tracking::NotInHead, 10);
    machine.handle(ChangeMarksEvent::BaseRead {
        ticket,
        outcome: BaseOutcome::Failed,
    });
    machine.handle(ChangeMarksEvent::TextChanged { len: L + 1 });
    assert_eq!(
        machine.display(),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
}

// git の情報から決める比べる相手

fn info(file: FileStatus, commit: Option<&str>) -> GitInfo {
    GitInfo {
        root: PathBuf::from("/r"),
        head: Head::Branch("main".to_string()),
        file,
        last_commit: commit.map(|hash| Commit {
            hash: hash.to_string(),
            author: "A".to_string(),
            when: "now".to_string(),
            subject: "s".to_string(),
        }),
    }
}

#[test]
fn only_committed_tracked_files_are_in_head() {
    assert_eq!(Tracking::of(None), Tracking::NotInHead);
    for file in [FileStatus::Untracked, FileStatus::Ignored] {
        assert_eq!(
            Tracking::of(Some(&info(file, Some("abc")))),
            Tracking::NotInHead
        );
    }
    // 追加しただけ・名前を変えてステージしただけ（このファイルを変えたコミットがない）
    for file in [FileStatus::Added, FileStatus::Staged] {
        assert_eq!(Tracking::of(Some(&info(file, None))), Tracking::NotInHead);
    }
    for file in [
        FileStatus::Unmodified,
        FileStatus::Modified,
        FileStatus::Staged,
        FileStatus::Conflicted,
    ] {
        assert!(matches!(
            Tracking::of(Some(&info(file, Some("abc")))),
            Tracking::InHead(_)
        ));
    }
}

/// 印はリポジトリ・ブランチ・最後のコミットで変わり、ファイルの状態では変わらない（保存して変わっただけでは読み直さない）
#[test]
fn the_head_stamp_follows_the_commit_not_the_file_status() {
    let of = |info: &GitInfo| Tracking::of(Some(info));
    let base = info(FileStatus::Unmodified, Some("abc"));
    assert_eq!(of(&base), of(&info(FileStatus::Modified, Some("abc"))));
    assert_ne!(of(&base), of(&info(FileStatus::Unmodified, Some("abd"))));
    let other_branch = GitInfo {
        head: Head::Branch("topic".to_string()),
        ..base.clone()
    };
    assert_ne!(of(&base), of(&other_branch));
    // ブランチの名前とコミットの短いハッシュが同じ文字列でも、別の場所
    let detached = GitInfo {
        head: Head::Detached("main".to_string()),
        ..base.clone()
    };
    assert_ne!(of(&base), of(&detached));
    let other_root = GitInfo {
        root: PathBuf::from("/s"),
        ..base.clone()
    };
    assert_ne!(of(&base), of(&other_root));
}

// 状態機械の性質

/// 状態機械への入力（番号と世代は、最後に頼まれたものか古いものかで選ぶ）
#[derive(Debug, Clone)]
enum Step {
    Placed(Setting, ChangeMarksBodyKind),
    Located(FileKind),
    GitRead(Tracking),
    SavedChanged,
    /// 最後に頼まれた読みが済んだ（`true`）か、古い番号の読みが届いた
    BaseRead(bool, BaseOutcome),
    TextChanged(usize),
    /// 最後に頼まれた計算が済んだ（`true`）か、古い世代の計算が届いた
    Computed(bool),
    Restyled,
}

fn step() -> impl Strategy<Value = Step> {
    let setting = prop_oneof![Just(Setting::On), Just(Setting::Off)];
    let body = prop_oneof![
        Just(ChangeMarksBodyKind::Text),
        Just(ChangeMarksBodyKind::Covered),
        Just(ChangeMarksBodyKind::Listing)
    ];
    let tracking = prop_oneof![Just(Tracking::NotInHead), Just(head(1)), Just(head(2))];
    let outcome = prop_oneof![
        Just(BaseOutcome::Read { len: 10 }),
        Just(BaseOutcome::Read { len: L + 1 }),
        Just(BaseOutcome::Failed)
    ];
    let len = prop_oneof![Just(0), Just(10), Just(L), Just(L + 1)];
    prop_oneof![
        (setting, body).prop_map(|(setting, body)| Step::Placed(setting, body)),
        prop_oneof![Just(FileKind::Untitled), Just(FileKind::File)].prop_map(Step::Located),
        tracking.prop_map(Step::GitRead),
        Just(Step::SavedChanged),
        (proptest::bool::weighted(0.8), outcome)
            .prop_map(|(latest, outcome)| Step::BaseRead(latest, outcome)),
        len.prop_map(Step::TextChanged),
        proptest::bool::weighted(0.8).prop_map(Step::Computed),
        Just(Step::Restyled),
    ]
}

proptest! {
    /// どう入力しても: 帯は取る・放すが交互（取ったまま取らない）・印を出すのは帯があるときだけ・
    /// 読みの番号と計算の世代は上がるだけ・写しを持つのは読めた間だけ（消す・放す依頼のあとは持たない）・
    /// 出した直後の表示は「出している」
    #[test]
    fn the_machine_keeps_its_promises(
        file in prop_oneof![Just(FileKind::Untitled), Just(FileKind::File)],
        steps in proptest::collection::vec(step(), 0..40),
    ) {
        let mut machine = ChangeMarks::new(file, 10);
        let (mut strip, mut last_ticket, mut last_generation) = (false, 0, 0);
        for step in steps {
            let event = match step {
                Step::Placed(setting, body) => placed(setting, body),
                Step::Located(kind) => ChangeMarksEvent::Located(kind),
                Step::GitRead(tracking) => ChangeMarksEvent::GitRead(tracking),
                Step::SavedChanged => ChangeMarksEvent::SavedChanged,
                Step::BaseRead(latest, outcome) => ChangeMarksEvent::BaseRead {
                    ticket: if latest { last_ticket } else { last_ticket.saturating_sub(1) },
                    outcome,
                },
                Step::TextChanged(len) => ChangeMarksEvent::TextChanged { len },
                Step::Computed(latest) => computed(
                    if latest { last_generation } else { last_generation.saturating_sub(1) },
                    Vec::new(),
                ),
                Step::Restyled => ChangeMarksEvent::Restyled,
            };
            for effect in machine.handle(event) {
                match effect {
                    ChangeMarksEffect::ReserveStrip => {
                        prop_assert!(!strip, "帯を 2 度取った");
                        strip = true;
                    }
                    ChangeMarksEffect::ReleaseStrip => {
                        prop_assert!(strip, "取っていない帯を放した");
                        strip = false;
                        prop_assert!(!machine.holds_base());
                    }
                    ChangeMarksEffect::Clear => prop_assert!(!machine.holds_base()),
                    ChangeMarksEffect::ReadBase { ticket, .. } => {
                        prop_assert!(strip && ticket > last_ticket);
                        last_ticket = ticket;
                    }
                    ChangeMarksEffect::Compute { generation, .. } => {
                        prop_assert!(strip && machine.holds_base() && generation > last_generation);
                        last_generation = generation;
                    }
                    ChangeMarksEffect::Show(_) => {
                        prop_assert!(strip);
                        prop_assert_eq!(machine.display(), ChangeMarksDisplay::Marked);
                    }
                }
            }
            let (setting, body) = machine.placement();
            prop_assert_eq!(strip, setting == Setting::On && body != ChangeMarksBodyKind::Listing);
        }
    }
}
