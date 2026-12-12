use super::*;
use proptest::prelude::*;
use std::time::Instant;

/// 差分を、種類の印（`=` `-` `+`）と行の中身の並びにする（範囲を指す側のテキストから引く）
fn described<'a>(changes: &[LineChange], old: &'a str, new: &'a str) -> Vec<(char, &'a str)> {
    changes
        .iter()
        .map(|change| match change {
            LineChange::Same { line, .. } => ('=', line_text(old, line)),
            LineChange::Removed { line, .. } => ('-', line_text(old, line)),
            LineChange::Added { line, .. } => ('+', line_text(new, line)),
        })
        .collect()
}

/// 左右の並びを、左の中身・右の中身の並びにする（省いた所は `⋯`、最後の改行がない印は `∅`）
fn described_rows<'a>(rows: &[Row], old: &'a str, new: &'a str) -> Vec<(&'a str, &'a str)> {
    rows.iter()
        .map(|row| match row {
            Row::Same { line, .. } => (line_text(old, line), line_text(old, line)),
            Row::Changed(pair) => (
                pair.left().map_or("", |side| side.text(old)),
                pair.right().map_or("", |side| side.text(new)),
            ),
            Row::Skipped(_) => ("⋯", "⋯"),
            Row::NoNewline(DiffSide::Old) => ("∅", ""),
            Row::NoNewline(DiffSide::New) => ("", "∅"),
        })
        .collect()
}

/// 上下の並びを、種類の印（`=` `-` `+` `⋯`、最後の改行がない印は `∅`）と行の中身の並びにする
fn described_unified<'a>(rows: &[Row], old: &'a str, new: &'a str) -> Vec<(char, &'a str)> {
    unified(rows)
        .iter()
        .map(|line| match line {
            UnifiedLine::Same { line, .. } => ('=', line_text(old, line)),
            UnifiedLine::Removed(side) => ('-', side.text(old)),
            UnifiedLine::Added(side) => ('+', side.text(new)),
            UnifiedLine::Skipped(_) => ('⋯', ""),
            UnifiedLine::NoNewline(DiffSide::Old) => ('∅', "old"),
            UnifiedLine::NoNewline(DiffSide::New) => ('∅', "new"),
        })
        .collect()
}

#[test]
fn line_diff() {
    let (old, new) = ("a\nb\nc\n", "a\nB\nc\nd\n");
    let diff = lines(old, new);
    assert_eq!(
        diff.changes,
        [
            LineChange::Same {
                old: 1,
                new: 1,
                line: 0..1
            },
            LineChange::Removed { old: 2, line: 2..3 },
            LineChange::Added { new: 2, line: 2..3 },
            LineChange::Same {
                old: 3,
                new: 3,
                line: 4..5
            },
            LineChange::Added { new: 4, line: 6..7 },
        ]
    );
    assert_eq!(
        described(&diff.changes, old, new),
        [('=', "a"), ('-', "b"), ('+', "B"), ('=', "c"), ('+', "d")]
    );
    assert_eq!(condense(lines("x\n", "x\n").changes, DEFAULT_CONTEXT), []);
}

/// 最後の改行の有無だけが違えば、最後の行を変更として出す（削除と追加の組にする）。
/// 改行のない側の行のすぐ後ろに印を置く（左右なら相手側は空欄、上下ならその行の後ろ）
#[test]
fn a_missing_final_newline_changes_the_last_line() {
    let (old, new) = ("a\n", "a");
    let diff = lines(old, new);
    assert_eq!(described(&diff.changes, old, new), [('-', "a"), ('+', "a")]);
    assert_eq!(diff.missing_newline, Some(DiffSide::New));
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows;
    assert_eq!(described_rows(&rows, old, new), [("a", "a"), ("", "∅")]);
    assert_eq!(
        described_unified(&rows, old, new),
        [('-', "a"), ('+', "a"), ('∅', "new")]
    );
    assert_eq!(
        counts(&rows),
        Counts {
            added: 1,
            removed: 1
        }
    );
    // 中身が同じ行の対なので、変わった文字はない
    assert!(rows.iter().all(|row| match row {
        Row::Changed(Pair::Both { left, right }) =>
            left.changed.is_empty() && right.changed.is_empty(),
        _ => true,
    }));

    let (old, new) = ("\nb\n", "\nb");
    let diff = lines(old, new);
    assert_eq!(
        described(&diff.changes, old, new),
        [('=', ""), ('-', "b"), ('+', "b")]
    );
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows;
    assert_eq!(
        described_rows(&rows, old, new),
        [("", ""), ("b", "b"), ("", "∅")]
    );
}

/// 変更前に改行がなければ、印は削除した最後の行の後ろ（上下では追加した行より前）。
/// 最後の行の中身も違えば、ふつうの変更に印が付くだけ
#[test]
fn the_marker_follows_the_last_line_of_its_side() {
    let (old, new) = ("x\na", "y\na\nz\n");
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows;
    assert_eq!(
        described_rows(&rows, old, new),
        [("x", "y"), ("a", "a"), ("∅", ""), ("", "z")]
    );
    assert_eq!(
        described_unified(&rows, old, new),
        [
            ('-', "x"),
            ('-', "a"),
            ('∅', "old"),
            ('+', "y"),
            ('+', "a"),
            ('+', "z")
        ]
    );
    let (old, new) = ("a\nb\n", "a\nc");
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows;
    assert_eq!(
        described_rows(&rows, old, new),
        [("a", "a"), ("b", "c"), ("", "∅")]
    );
}

/// 両方とも改行で終わる・両方とも改行で終わらないときは、印を出さず、最後の行も中身で比べる
#[test]
fn the_same_final_newline_on_both_sides_is_not_a_change() {
    for (old, new) in [("a\nb\n", "a\nb\nc\n"), ("a\nb", "a\nb\nc")] {
        let diff = lines(old, new);
        assert_eq!(diff.missing_newline, None);
        assert_eq!(
            described(&diff.changes, old, new),
            [('=', "a"), ('=', "b"), ('+', "c")]
        );
    }
    let (old, new) = ("a", "b");
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows;
    assert_eq!(described_rows(&rows, old, new), [("a", "b")]);
    assert_eq!(condense(lines("a", "a").changes, DEFAULT_CONTEXT), []);
}

/// 片方が空なら、もう片方が改行で終わらないときだけ印を出す（空のテキストには行がない）
#[test]
fn an_empty_side_has_no_final_newline_to_miss() {
    let rows = |old: &str, new: &str| {
        described_rows(
            &side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows,
            old,
            new,
        )
        .into_iter()
        .map(|(left, right)| format!("{left}|{right}"))
        .collect::<Vec<_>>()
    };
    assert_eq!(rows("", "a"), ["|a", "|∅"]);
    assert_eq!(rows("", "a\n"), ["|a"]);
    assert_eq!(rows("a", ""), ["a|", "∅|"]);
    assert_eq!(rows("a\n", ""), ["a|"]);
    assert_eq!(rows("", ""), Vec::<String>::new());
}

/// 改行で終わらない最後の行は、中身が同じでも共通の末尾にならない（削除と追加になり、印が付く）
#[test]
fn a_missing_final_newline_is_marked() {
    let (old, new) = ("a\nb\nc\n", "a\nb\nc");
    let side_by_side = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme);
    assert_eq!(side_by_side.precision, Precision::Exact);
    assert_eq!(
        described_rows(&side_by_side.rows, old, new),
        [("a", "a"), ("b", "b"), ("c", "c"), ("", "∅")]
    );
    assert_eq!(
        described(&lines(old, new).changes, old, new),
        [('=', "a"), ('=', "b"), ('-', "c"), ('+', "c")]
    );
}

/// 行の範囲は改行を含まない。末尾の改行の後ろは行にしない
#[test]
fn splits_lines_into_ranges_without_newlines() {
    assert_eq!(split(""), Vec::<Range<usize>>::new());
    assert_eq!(split("\n"), [0..0]);
    assert_eq!(split("a\n\nbc"), [0..1, 2..2, 3..5]);
    assert_eq!(split("a\n\n"), [0..1, 2..2]);
}

/// 入れ替えた 2 行（どちらも相手側にある行）は、1 行が変わらない行になる（最後まで比べるので）。
/// 同じ長さの並べ方がいくつもあるときに、どれを選ぶかは区切りの大きさで変わりうるが、変わった行の数は変わらない
#[test]
fn swapped_lines_keep_one_of_them_unchanged() {
    let (old, new) = ("a\nb\nc\nd\ne\n", "a\nc\nb\nd\ne\n");
    let exact = lines(old, new);
    assert_eq!(
        described(&exact.changes, old, new),
        [
            ('=', "a"),
            ('+', "c"),
            ('=', "b"),
            ('-', "c"),
            ('=', "d"),
            ('=', "e")
        ]
    );
    // 区切りを 2 行にしても（アンカーで区切る道を通っても）、変わった行は 1 行ずつのまま
    let chunked = lines_up_to(old, new, 2);
    let changed = |diff: &LineDiff| -> (usize, usize) {
        let count = |pick: fn(&LineChange) -> bool| diff.changes.iter().filter(|c| pick(c)).count();
        (
            count(|change| matches!(change, LineChange::Removed { .. })),
            count(|change| matches!(change, LineChange::Added { .. })),
        )
    };
    assert_eq!(changed(&chunked), changed(&exact));
    assert_eq!(changed(&exact), (1, 1));
}

/// ほとんどの行が違う 2 つ（別のファイルどうし）でも、10 万行を最後まで比べる。
/// 変わった行の数に比例して時間のかかる比べ方（Myers）に、相手にない行を渡さないので、
/// Myers に渡るのは共通の 200 行だけ（区切りの上限に届かない）
#[test]
fn texts_with_few_lines_in_common_are_compared_exactly() {
    let text = |side: &str| -> String {
        (0..100_000)
            .map(|n| {
                if n % 1000 == 0 {
                    format!("same {n}\n")
                } else {
                    format!("{side} {n}\n")
                }
            })
            .collect()
    };
    let (old, new) = (text("old"), text("new"));
    let diff = lines(&old, &new);
    let same = diff
        .changes
        .iter()
        .filter(|change| matches!(change, LineChange::Same { .. }))
        .count();
    assert_eq!(same, 100);
}

/// 区切りより大きい所は、両側に 1 回だけ出る行（アンカー）で区切る。アンカーがあれば、
/// 区切りをいくら小さくしても、変わらない行は全部見つかる
#[test]
fn large_texts_are_split_at_anchors() {
    let numbered: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
    let old = format!("{}\n", numbered.join("\n"));
    let new = old.replace("line 20\n", "changed\n");
    let kinds = |chunk: usize| -> (usize, usize, usize) {
        let changes = lines_up_to(&old, &new, chunk).changes;
        let count = |pick: fn(&LineChange) -> bool| changes.iter().filter(|c| pick(c)).count();
        (
            count(|change| matches!(change, LineChange::Same { .. })),
            count(|change| matches!(change, LineChange::Removed { .. })),
            count(|change| matches!(change, LineChange::Added { .. })),
        )
    };
    assert_eq!(kinds(LINE_CHUNK), (39, 1, 1));
    assert_eq!(kinds(2), (39, 1, 1));
}

/// アンカーのない所（どの行も、どちらかの側で 2 回以上出る）も、真ん中で割って最後まで比べる。
/// 区切りをまたいで動いた行は「削除 + 追加」に見えるが、差分は正しいまま
#[test]
fn texts_without_anchors_are_split_in_the_middle() {
    let old: String = "a\nb\n".repeat(500);
    let new = format!("{}a\nc\n", "a\nb\n".repeat(499));
    let diff = lines_up_to(&old, &new, 2);
    let same = diff
        .changes
        .iter()
        .filter(|change| matches!(change, LineChange::Same { .. }))
        .count();
    // 真ん中で割っても、両側の並びはほとんど同じ所で揃う
    assert!(same >= 900, "変わらない行が {same} 行しかない");
    // 当てると変更後になる（追加した行と変わらない行を並べると、変更後のテキストに戻る）
    let applied: Vec<&str> = diff
        .changes
        .iter()
        .filter_map(|change| match change {
            LineChange::Same { line, .. } => Some(line_text(&old, line)),
            LineChange::Added { line, .. } => Some(line_text(&new, line)),
            LineChange::Removed { .. } => None,
        })
        .collect();
    assert_eq!(format!("{}\n", applied.join("\n")), new);
}

/// 両側で順番が入れ替わっている対は、いちばん長く順番の保てる組だけを残す
#[test]
fn the_longest_increasing_run_of_anchors_is_kept() {
    // 変更後の位置が 0・2・1・3 の 4 対。2 と 1 は、どちらか 1 つしか残らない
    assert_eq!(
        longest_increasing(&[(0, 0), (1, 2), (2, 1), (3, 3)]),
        [(0, 0), (2, 1), (3, 3)]
    );
    assert_eq!(longest_increasing(&[]), Vec::<(usize, usize)>::new());
    // 逆順に並んでいれば、残るのは 1 対だけ
    assert_eq!(longest_increasing(&[(0, 2), (1, 1), (2, 0)]).len(), 1);
}

/// 広すぎる対（比べる単位の合計が `CHARACTER_DIFF_LIMIT` を超える）には文字の印を付けず、粗いと知らせる。
/// 行の差分そのものは最後まで比べるので、どの行が変わったかは分かる
#[test]
fn a_wide_pair_is_reported_as_partial() {
    let (old, new) = (
        format!("1\n{}\n3\n", "a".repeat(2100)),
        format!("1\n{}\n3\n", "b".repeat(2100)),
    );
    let wide = side_by_side(&old, &new, DEFAULT_CONTEXT, Unit::Grapheme);
    assert_eq!(wide.precision, Precision::Coarse);
    assert!(wide.rows.iter().all(|row| match row {
        Row::Changed(Pair::Both { left, right }) =>
            left.changed.is_empty() && right.changed.is_empty(),
        _ => true,
    }));
    // 狭い対なら、同じ形の差分に印が付く（行の並びは広さで変わらない）
    let narrow = side_by_side("1\na\n3\n", "1\nb\n3\n", DEFAULT_CONTEXT, Unit::Grapheme);
    assert_eq!(narrow.precision, Precision::Exact);
    let shape = |rows: &[Row]| -> Vec<&'static str> {
        rows.iter()
            .map(|row| match row {
                Row::Same { .. } => "same",
                Row::Changed(Pair::Both { .. }) => "changed",
                _ => "other",
            })
            .collect()
    };
    assert_eq!(shape(&wide.rows), shape(&narrow.rows));
    assert_eq!(shape(&wide.rows), ["same", "changed", "same"]);
    assert_eq!(pair_highlights(&narrow.rows), [(vec![0..1], vec![0..1])]);
}

/// 行の中を比べる仕事を使い切ると、そこから先の対には文字の印を付けず、粗いと知らせる。
/// 行の差分そのものは変わらない（印だけが付かない）
#[test]
fn marks_stop_when_the_work_runs_out() {
    let (old, new) = ("a1\nb1\n", "a2\nb2\n");
    let marked = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme);
    assert_eq!(marked.precision, Precision::Exact);
    let unmarked = side_by_side_up_to(
        old,
        new,
        DEFAULT_CONTEXT,
        Unit::Grapheme,
        LINE_CHUNK,
        Work::exhausted(),
    );
    assert_eq!(unmarked.precision, Precision::Coarse);
    assert_eq!(
        described_rows(&unmarked.rows, old, new),
        described_rows(&marked.rows, old, new)
    );
    let changed_marks = |rows: &[Row]| -> usize {
        rows.iter()
            .filter(|row| match row {
                Row::Changed(Pair::Both { left, right }) => {
                    !left.changed.is_empty() || !right.changed.is_empty()
                }
                _ => false,
            })
            .count()
    };
    assert_eq!(changed_marks(&marked.rows), 2);
    assert_eq!(changed_marks(&unmarked.rows), 0);
}

#[test]
fn side_by_side_rows() {
    let (old, new) = ("a\n2日(月),出勤\n3日(火)\nz\n", "a\n2日(日),出勤\nz\nadd\n");
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme);
    assert_eq!(rows.precision, Precision::Exact);
    // バイトオフセットなので「月」「日」は 5..8
    assert_eq!(
        rows.rows,
        [
            Row::Same {
                old: 1,
                new: 1,
                line: 0..1
            },
            Row::Changed(Pair::Both {
                left: SplitHalf {
                    number: 2,
                    line: 2..18,
                    changed: vec![5..8]
                },
                right: SplitHalf {
                    number: 2,
                    line: 2..18,
                    changed: vec![5..8]
                },
            }),
            Row::Changed(Pair::Removed(SplitHalf {
                number: 3,
                line: 19..28,
                changed: vec![]
            })),
            Row::Same {
                old: 4,
                new: 3,
                line: 29..30
            },
            Row::Changed(Pair::Added(SplitHalf {
                number: 4,
                line: 21..24,
                changed: vec![]
            })),
        ]
    );
    assert_eq!(
        described_rows(&rows.rows, old, new),
        [
            ("a", "a"),
            ("2日(月),出勤", "2日(日),出勤"),
            ("3日(火)", ""),
            ("z", "z"),
            ("", "add")
        ]
    );
}

/// 向きを逆にすると、比べ直さずに左右（削除と追加・変わった字）を入れ替え、変わらない行の範囲は変更後のテキストに引き直す。
/// 省いた行の分も、変更前と変更後で同じバイト数だけ進める
#[test]
fn reversing_swaps_sides_and_moves_unchanged_lines_into_the_other_text() {
    let (old, new) = ("1\n2\n3\n4\nlong line\nx\n", "1\n2\n3\n4\nl\nx\nadd\n");
    let rows = side_by_side(old, new, 1, Unit::Grapheme).rows;
    let flipped = reversed(&rows);
    assert_eq!(
        flipped,
        [
            Row::Skipped(3),
            Row::Same {
                old: 4,
                new: 4,
                line: 6..7
            },
            Row::Changed(Pair::Both {
                left: SplitHalf {
                    number: 5,
                    line: 8..9,
                    changed: vec![]
                },
                right: SplitHalf {
                    number: 5,
                    line: 8..17,
                    changed: vec![1..9]
                },
            }),
            Row::Same {
                old: 6,
                new: 6,
                line: 10..11
            },
            Row::Changed(Pair::Removed(SplitHalf {
                number: 7,
                line: 12..15,
                changed: vec![]
            })),
        ]
    );
    assert_eq!(
        described_rows(&flipped, new, old),
        [
            ("⋯", "⋯"),
            ("4", "4"),
            ("l", "long line"),
            ("x", "x"),
            ("add", "")
        ]
    );
}

#[test]
fn rearrange_as_unified() {
    let (old, new) = ("a\nb\nc\n", "a\nB\nC\nd\n");
    let rows = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme).rows;
    let lines = unified(&rows);
    let described: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| match line {
            UnifiedLine::Same { line, .. } => ("same", line_text(old, line)),
            UnifiedLine::Removed(side) => ("removed", side.text(old)),
            UnifiedLine::Added(side) => ("added", side.text(new)),
            UnifiedLine::Skipped(_) => ("skipped", ""),
            UnifiedLine::NoNewline(_) => ("no newline", ""),
        })
        .collect();
    assert_eq!(
        described,
        [
            ("same", "a"),
            ("removed", "b"),
            ("removed", "c"),
            ("added", "B"),
            ("added", "C"),
            ("added", "d")
        ]
    );
    assert_eq!(
        counts(&rows),
        Counts {
            added: 3,
            removed: 2
        }
    );
    let all = side_by_side(
        "1\n2\n3\n4\n5\n6\n7\n8\n9\n",
        "1\n2\n3\n4\n5\n6\n7\n8\nX\n",
        usize::MAX,
        Unit::Grapheme,
    );
    assert_eq!(all.rows.len(), 9, "context が大きくても全行を出す");
}

#[test]
fn groups_changed_characters() {
    let changes = character_changes("abcdef", "abXYef", &mut Work::unlimited());
    assert_eq!(changes.old, [2..4]);
    assert_eq!(changes.new, [2..4]);
    // 行の中を比べる仕事を使い切っていたら比べない
    assert_eq!(
        character_changes("abcdef", "abXYef", &mut Work::exhausted()),
        CharacterChanges::default()
    );
}

#[test]
fn changed_chars_are_byte_ranges_per_grapheme() {
    // 「👍🏽」は 2 つのコードポイントで 1 つの書記素（8 バイト）。肌の色だけ変えても 1 文字ごと変わったことにする
    let changes = character_changes("a👍🏽b", "a👍🏿b", &mut Work::unlimited());
    assert_eq!(changes.old, [1..9]);
    assert_eq!(changes.new, [1..9]);
    let changes = character_changes("あいう", "あう", &mut Work::unlimited());
    assert_eq!(changes.old, [3..6]);
    assert_eq!(changes.new, Vec::<std::ops::Range<usize>>::new());
}

#[test]
fn skips_char_diff_for_long_lines() {
    let old = "a".repeat(2000);
    let new = "b".repeat(2001);
    assert_eq!(
        character_changes(&old, &new, &mut Work::unlimited()),
        CharacterChanges::default()
    );
    // 上限ちょうどなら比べる
    let new = "b".repeat(2000);
    let changes = character_changes(&old, &new, &mut Work::unlimited());
    assert_eq!(changes.old, [0..2000]);
    assert_eq!(changes.new, [0..2000]);
}

/// 続いて変わった所（置き換えのすぐあとの削除など）は 1 つの範囲にまとめる
#[test]
fn merges_adjacent_changes() {
    let changes = character_changes("abcd", "x", &mut Work::unlimited());
    assert_eq!(changes.old, [0..4]);
    assert_eq!(changes.new, [0..1]);
}

#[test]
fn omits_unchanged_lines() {
    let old = (1..=20)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let new = old.replace("\n10\n", "\nten\n");
    let condensed = condense(lines(&old, &new).changes, 2);
    assert_eq!(condensed.first(), Some(&CondensedLine::Skipped(7)));
    let texts: Vec<&str> = condensed[1..7]
        .iter()
        .map(|entry| match entry {
            CondensedLine::Line(
                LineChange::Same { line, .. } | LineChange::Removed { line, .. },
            ) => line_text(&old, line),
            CondensedLine::Line(LineChange::Added { line, .. }) => line_text(&new, line),
            CondensedLine::Skipped(_) => "",
        })
        .collect();
    assert_eq!(texts, ["8", "9", "10", "ten", "11", "12"]);
    assert_eq!(condensed.last(), Some(&CondensedLine::Skipped(8)));
}

/// 片側を組み立て直す（改行で終わるテキストだけを使う）
fn join(lines: &[&str]) -> String {
    lines.iter().fold(String::new(), |mut text, line| {
        text.push_str(line);
        text.push('\n');
        text
    })
}

/// 最長共通部分列の長さ（表を埋めて数える。小さい入力の答え合わせ用）
fn longest_common_subsequence<T: PartialEq>(old: &[T], new: &[T]) -> usize {
    let mut previous = vec![0; new.len() + 1];
    for item in old {
        let mut row = vec![0; new.len() + 1];
        for (j, other) in new.iter().enumerate() {
            row[j + 1] = if item == other {
                previous[j] + 1
            } else {
                row[j].max(previous[j + 1])
            };
        }
        previous = row;
    }
    previous[new.len()]
}

fn text() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec("[abあ😀]{0,3}", 0..12)
}

/// 区切りの大きさ（小さくすると、アンカーで区切る道と真ん中で割る道を通る）
fn chunk() -> impl Strategy<Value = usize> {
    1usize..=6
}

/// 先頭と末尾に足す、両側で同じ行（多くは真ん中に出ない中身。ときどき真ん中と同じ中身）
fn common_line() -> impl Strategy<Value = String> {
    prop_oneof![6 => "[cd]", 1 => "[ab]{0,1}"]
}

proptest! {
    /// 先頭と末尾の同じ行を除いて番号を振っても、全部の行に番号を振ったときと同じ印になる（同じ中身の行が
    /// 何度も出るように、使う行を少なくする）
    #[test]
    fn trimming_before_numbering_keeps_the_changes(
        old in prop::collection::vec("[ab]{0,1}", 0..8),
        new in prop::collection::vec("[ab]{0,1}", 0..8),
        common_head in prop::collection::vec(common_line(), 0..16),
        common_tail in prop::collection::vec(common_line(), 0..16),
        chunk in chunk(),
    ) {
        let surround = |middle: &[String]| -> Vec<String> {
            common_head.iter().chain(middle).chain(&common_tail).cloned().collect()
        };
        let (old, new) = (surround(&old), surround(&new));
        let old_keys: Vec<Key<'_>> = old.iter().map(|line| Key::Line(line)).collect();
        let new_keys: Vec<Key<'_>> = new.iter().map(|line| Key::Line(line)).collect();
        let (old_ids, new_ids) = number(&old_keys, &new_keys);
        prop_assert_eq!(
            changed_keys(&old_keys, &new_keys, chunk),
            changed_lines(&old_ids, &new_ids, chunk)
        );
    }
}

proptest! {
    /// どの差分（区切って比べたものを含む）も、変更前に当てると変更後になる。変更前の側を読むと変更前に戻る
    #[test]
    fn applying_the_diff_to_old_gives_new(old in text(), new in text(), chunk in chunk()) {
        let old_text = join(&old.iter().map(String::as_str).collect::<Vec<_>>());
        let new_text = join(&new.iter().map(String::as_str).collect::<Vec<_>>());
        let diff = lines_up_to(&old_text, &new_text, chunk);
        let (mut rebuilt_old, mut rebuilt_new) = (Vec::new(), Vec::new());
        for change in &diff.changes {
            match change {
                LineChange::Same { old, new, line } => {
                    rebuilt_old.push((*old, line_text(&old_text, line)));
                    rebuilt_new.push((*new, line_text(&old_text, line)));
                }
                LineChange::Removed { old, line } => rebuilt_old.push((*old, line_text(&old_text, line))),
                LineChange::Added { new, line } => rebuilt_new.push((*new, line_text(&new_text, line))),
            }
        }
        // 行番号は 1 から順に並ぶ
        prop_assert!(rebuilt_old.iter().enumerate().all(|(i, (n, _))| *n == i + 1));
        prop_assert!(rebuilt_new.iter().enumerate().all(|(i, (n, _))| *n == i + 1));
        prop_assert_eq!(join(&rebuilt_old.iter().map(|(_, t)| *t).collect::<Vec<_>>()), old_text.clone());
        prop_assert_eq!(join(&rebuilt_new.iter().map(|(_, t)| *t).collect::<Vec<_>>()), new_text.clone());

        // 左右の並びでも、context を十分に取れば同じく当てられる
        let side_by_side = side_by_side_up_to(&old_text, &new_text, usize::MAX, Unit::Grapheme, chunk, Work::unlimited());
        let rows = &side_by_side.rows;
        let applied: Vec<&str> = rows.iter().filter_map(|row| match row {
            Row::Same { line, .. } => Some(line_text(&old_text, line)),
            Row::Changed(pair) => pair.right().map(|side| side.text(&new_text)),
            Row::Skipped(_) | Row::NoNewline(_) => None,
        }).collect();
        // 変更がなければ何も出さない
        let expected = if old_text == new_text { String::new() } else { new_text.clone() };
        prop_assert_eq!(join(&applied), expected);
        let counts = counts(rows);
        prop_assert_eq!(counts.removed, diff.changes.iter().filter(|l| matches!(l, LineChange::Removed { .. })).count());
        prop_assert_eq!(counts.added, diff.changes.iter().filter(|l| matches!(l, LineChange::Added { .. })).count());
        // 上下に並べ直しても同じ
        let applied: Vec<&str> = unified(rows).iter().filter_map(|line| match line {
            UnifiedLine::Same { line, .. } => Some(line_text(&old_text, line)),
            UnifiedLine::Added(side) => Some(side.text(&new_text)),
            UnifiedLine::Removed(_) | UnifiedLine::Skipped(_) | UnifiedLine::NoNewline(_) => None,
        }).collect();
        let expected = if old_text == new_text { String::new() } else { new_text.clone() };
        prop_assert_eq!(join(&applied), expected);
    }

    /// 改行で終わらないテキストでも（粗い差分を含めて）、差分を変更前に当てると、最後の改行まで変更後になる。
    /// 最後の改行がない印は、改行の有無が違うときだけ、改行で終わらない側の最後の行のすぐ後ろに 1 つ出る
    #[test]
    fn applying_the_diff_gives_new_up_to_the_final_newline(
        old in "[ab\n]{0,12}",
        new in "[ab\n]{0,12}",
        chunk in chunk(),
    ) {
        let diff = lines_up_to(&old, &new, chunk);
        // 変更後が改行で終わらないか: 印があればその側で決まり、なければ変更前と同じ
        let open = |text: &str| !text.is_empty() && !text.ends_with('\n');
        let new_open = match diff.missing_newline {
            Some(DiffSide::New) => true,
            Some(DiffSide::Old) => false,
            None => open(&old),
        };
        let new_lines: Vec<&str> = diff.changes.iter().filter_map(|change| match change {
            LineChange::Same { line, .. } => Some(line_text(&old, line)),
            LineChange::Added { line, .. } => Some(line_text(&new, line)),
            LineChange::Removed { .. } => None,
        }).collect();
        let mut applied = new_lines.join("\n");
        if !new_lines.is_empty() && !new_open {
            applied.push('\n');
        }
        prop_assert_eq!(&applied, &new);

        let source = |version: DiffSide| match version {
            DiffSide::Old => old.as_str(),
            DiffSide::New => new.as_str(),
        };
        // 左右: 印のすぐ前の行に、その側の最後の行（テキストの終わりで終わる行）がある
        let rows = side_by_side_up_to(&old, &new, usize::MAX, Unit::Grapheme, chunk, Work::unlimited()).rows;
        let markers: Vec<(usize, DiffSide)> = rows.iter().enumerate().filter_map(|(index, row)| match row {
            Row::NoNewline(version) => Some((index, *version)),
            _ => None,
        }).collect();
        prop_assert_eq!(markers.iter().map(|(_, version)| *version).collect::<Vec<_>>(), diff.missing_newline.into_iter().collect::<Vec<_>>());
        for &(index, version) in &markers {
            let before = index.checked_sub(1).and_then(|index| rows.get(index));
            let side = match (before, version) {
                (Some(Row::Changed(pair)), DiffSide::Old) => pair.left(),
                (Some(Row::Changed(pair)), DiffSide::New) => pair.right(),
                _ => None,
            };
            prop_assert_eq!(side.map(|side| side.line.end), Some(source(version).len()));
        }
        // 上下: 印のすぐ前の行は、その側の最後の行（変更前なら削除、変更後なら追加）
        let lines = unified(&rows);
        for (index, line) in lines.iter().enumerate() {
            let UnifiedLine::NoNewline(version) = line else { continue };
            let before = index.checked_sub(1).and_then(|index| lines.get(index));
            let side = match (before, version) {
                (Some(UnifiedLine::Removed(side)), DiffSide::Old)
                | (Some(UnifiedLine::Added(side)), DiffSide::New) => Some(side),
                _ => None,
            };
            prop_assert_eq!(side.map(|side| side.line.end), Some(source(*version).len()));
        }
        prop_assert_eq!(
            lines.iter().filter(|line| matches!(line, UnifiedLine::NoNewline(_))).count(),
            markers.len()
        );
    }

    /// 行に番号を振ってから比べても、行をそのまま比べたときと同じ差分になる
    #[test]
    fn numbering_lines_keeps_the_diff(old in "[ab\n]{0,16}", new in "[ab\n]{0,16}") {
        let missing = missing_newline(&old, &new);
        let old_texts = keys(&old, &split(&old), missing == Some(DiffSide::Old));
        let new_texts = keys(&new, &split(&new), missing == Some(DiffSide::New));
        let (old_ids, new_ids) = number(&old_texts, &new_texts);
        let by_text = capture_diff_slices(Algorithm::Myers, &old_texts, &new_texts);
        let by_ids = capture_diff_slices(Algorithm::Myers, &old_ids, &new_ids);
        prop_assert_eq!(by_ids, by_text);
    }

    /// 相手にない行を除いてから比べても、変わらない行の数は最長共通部分列の長さで、除かずに比べたときと同じ。
    /// 変わった行と変わらない行の印を元の位置に戻すので、差分を当てると変更後になる（`applying_the_diff_to_old_gives_new`）
    #[test]
    fn unchanged_lines_are_a_longest_common_subsequence(
        old in "[abc\n]{0,24}",
        new in "[abcd\n]{0,24}",
    ) {
        let diff = lines(&old, &new);
        let same = diff.changes.iter().filter(|change| matches!(change, LineChange::Same { .. })).count();
        let missing = missing_newline(&old, &new);
        let old_keys = keys(&old, &split(&old), missing == Some(DiffSide::Old));
        let new_keys = keys(&new, &split(&new), missing == Some(DiffSide::New));
        prop_assert_eq!(same, longest_common_subsequence(&old_keys, &new_keys));
        let undiscarded: usize = capture_diff_slices(Algorithm::Myers, &old_keys, &new_keys)
            .iter()
            .map(|op| match op.as_tag_tuple() {
                (DiffTag::Equal, range, _) => range.len(),
                _ => 0,
            })
            .sum();
        prop_assert_eq!(same, undiscarded);
    }

    /// 行に振る番号は、同じ中身なら同じ・違う中身なら違う。変更前の先頭から順に、初めて出た中身に 0 から振る
    #[test]
    fn numbers_are_shared_exactly_by_equal_lines(old in "[ab\n]{0,16}", new in "[ab\n]{0,16}") {
        let missing = missing_newline(&old, &new);
        let old_keys = keys(&old, &split(&old), missing == Some(DiffSide::Old));
        let new_keys = keys(&new, &split(&new), missing == Some(DiffSide::New));
        let (old_ids, new_ids) = number(&old_keys, &new_keys);
        let all_keys: Vec<Key> = old_keys.iter().chain(&new_keys).copied().collect();
        let all_ids: Vec<usize> = old_ids.iter().chain(&new_ids).copied().collect();
        prop_assert_eq!(all_keys.len(), all_ids.len());
        let mut next = 0;
        for (index, (key, id)) in all_keys.iter().zip(&all_ids).enumerate() {
            if let Some(earlier) = all_keys[..index].iter().position(|earlier| earlier == key) {
                prop_assert_eq!(*id, all_ids[earlier]);
            } else {
                prop_assert_eq!(*id, next);
                next += 1;
            }
        }
    }

    /// 改行で終わらないテキストでも、行の範囲から両側を組み立て直せる
    #[test]
    fn line_ranges_cover_texts_without_a_final_newline(old in "[ab\n]{0,12}", new in "[ab\n]{0,12}", chunk in chunk()) {
        let diff = lines_up_to(&old, &new, chunk);
        let new_lines: Vec<&str> = diff.changes.iter().filter_map(|change| match change {
            LineChange::Same { line, .. } => Some(line_text(&old, line)),
            LineChange::Added { line, .. } => Some(line_text(&new, line)),
            LineChange::Removed { .. } => None,
        }).collect();
        let expected: Vec<&str> = new.lines().collect();
        prop_assert_eq!(new_lines, expected);
    }

    /// 省いた行数と残した行数を足すと全行
    #[test]
    fn skipped_plus_kept_lines_cover_all(old in text(), new in text(), context in 0usize..4) {
        let old_text = join(&old.iter().map(String::as_str).collect::<Vec<_>>());
        let new_text = join(&new.iter().map(String::as_str).collect::<Vec<_>>());
        let all = lines(&old_text, &new_text).changes;
        let has_change = all.iter().any(|line| !matches!(line, LineChange::Same { .. }));
        let total_lines = all.len();
        let condensed = condense(all, context);
        let total: usize = condensed.iter().map(|entry| match entry {
            CondensedLine::Line(_) => 1,
            CondensedLine::Skipped(count) => *count,
        }).sum();
        prop_assert_eq!(total, if has_change { total_lines } else { 0 });
    }

    /// 省いた所を戻した行は、最初から全行で並べた行と同じ（改行で終わらないテキスト・同じテキスト・粗い差分でも）
    #[test]
    fn expanding_skipped_rows_matches_diffing_all_lines(
        old in "[ab\n]{0,24}",
        new in "[ab\n]{0,24}",
        context in 0usize..4,
        chunk in chunk(),
    ) {
        let some = side_by_side_up_to(&old, &new, context, Unit::Grapheme, chunk, Work::unlimited());
        let all = side_by_side_up_to(&old, &new, usize::MAX, Unit::Grapheme, chunk, Work::unlimited());
        prop_assert_eq!(expand(&some.rows, &old), all.rows.clone());
        prop_assert_eq!(expand(&all.rows, &old), all.rows);
    }

    /// 向きを逆にした行（[`reversed`]）は、変更後から変更前への差分として正しい: 全行の両側を番号の順に組み立て直すと
    /// 変更後と変更前に戻り、変わらない行の数は逆の向きで比べ直したときと同じ。最後の改行がない印の側も、比べ直したときと
    /// 同じ。省いた所を戻すのは、逆にする前でも後でもよい。もう一度逆にすると元の行に戻る（粗い差分でも）
    #[test]
    fn reversed_rows_are_a_diff_from_new_to_old(
        old in "[ab\n]{0,24}",
        new in "[ab\n]{0,24}",
        context in 0usize..4,
        chunk in chunk(),
    ) {
        let rows = side_by_side_up_to(&old, &new, context, Unit::Grapheme, chunk, Work::unlimited()).rows;
        let flipped = reversed(&rows);
        prop_assert_eq!(&reversed(&flipped), &rows);
        let all = reversed(&expand(&rows, &old));
        prop_assert_eq!(&expand(&flipped, &new), &all);
        // 変更がなければ行もない
        prop_assume!(old != new);
        // 逆にした行の変更前は今の変更後、変更後は今の変更前
        let (mut first, mut second) = (Vec::new(), Vec::new());
        for row in &all {
            match row {
                Row::Same { old: number, new: other, line } => {
                    first.push((*number, line_text(&new, line)));
                    second.push((*other, line_text(&new, line)));
                }
                Row::Changed(pair) => {
                    first.extend(pair.left().map(|side| (side.number, side.text(&new))));
                    second.extend(pair.right().map(|side| (side.number, side.text(&old))));
                }
                Row::Skipped(_) | Row::NoNewline(_) => {}
            }
        }
        for (lines, text) in [(&first, &new), (&second, &old)] {
            prop_assert!(lines.iter().enumerate().all(|(index, (number, _))| *number == index + 1));
            let joined = lines.iter().map(|(_, line)| *line).collect::<Vec<_>>().join("\n");
            prop_assert_eq!(joined.as_str(), text.strip_suffix('\n').unwrap_or(text));
        }
        let markers = |rows: &[Row]| -> Vec<DiffSide> {
            rows.iter().filter_map(|row| match row {
                Row::NoNewline(version) => Some(*version),
                _ => None,
            }).collect()
        };
        let compared_again = side_by_side_up_to(&new, &old, usize::MAX, Unit::Grapheme, chunk, Work::unlimited()).rows;
        prop_assert_eq!(markers(&all), markers(&compared_again));
        // 向きを入れ替えても、変わらない行の数は同じ（区切らずに比べたときだけ。小さく区切ると、
        // 同じ長さの並べ方のうちどれを選ぶかが向きで変わりうる）
        let same = |rows: &[Row]| rows.iter().filter(|row| matches!(row, Row::Same { .. })).count();
        let whole = side_by_side(&old, &new, usize::MAX, Unit::Grapheme).rows;
        let whole_again = side_by_side(&new, &old, usize::MAX, Unit::Grapheme).rows;
        prop_assert_eq!(same(&whole), same(&whole_again));
    }

    /// 変わった文字を除くと、左右で同じ文字列（共通部分）が残る
    #[test]
    fn removing_changed_chars_makes_sides_equal(old in "[abあ😀\u{301}]{0,12}", new in "[abあ😀\u{301}]{0,12}") {
        let changes = character_changes(&old, &new, &mut Work::unlimited());
        let without = |text: &str, ranges: &[Range<usize>]| -> String {
            let mut rest = String::new();
            let mut from = 0;
            for range in ranges {
                rest.push_str(&text[from..range.start]);
                from = range.end;
            }
            rest.push_str(&text[from..]);
            rest
        };
        prop_assert_eq!(without(&old, &changes.old), without(&new, &changes.new));
    }
}

/// 書記素を両方の行とも全部集めてから、数の合計を上限と比べる（集めながら上限を見る前の作り。答え合わせ用）
fn character_changes_counting_all(old: &str, new: &str, limit: usize) -> CharacterChanges {
    let count = |line: &str| line.grapheme_indices(true).count();
    if count(old) + count(new) > limit {
        CharacterChanges::default()
    } else {
        character_changes_up_to(old, new, &mut Work::unlimited(), usize::MAX)
    }
}

proptest! {
    /// 書記素を集めながら上限を見ても、全部集めてから上限を見たときと同じ（上限のちょうど前後も）
    #[test]
    fn checking_the_limit_while_collecting_graphemes_keeps_the_changes(
        old in "[abあ😀\u{301}]{0,8}",
        new in "[abあ😀\u{301}]{0,8}",
        limit in 0usize..18,
    ) {
        prop_assert_eq!(
            character_changes_up_to(&old, &new, &mut Work::unlimited(), limit),
            character_changes_counting_all(&old, &new, limit)
        );
    }

    /// 変わった文字の範囲は昇順で、続いているものは 1 つにまとまっている（隣り合う範囲を残さない）
    #[test]
    fn changed_character_ranges_never_touch(old in "[ab]{0,8}", new in "[ab]{0,8}") {
        let changes = character_changes(&old, &new, &mut Work::unlimited());
        for ranges in [&changes.old, &changes.new] {
            for pair in ranges.windows(2) {
                prop_assert!(pair[0].end < pair[1].start, "{ranges:?}");
            }
        }
    }
}

/// 行の多い CSV（100 万行・50 MB ほど）の差分で、どの段にどれだけかかるかを測る（落とさない。時間を並べるだけ）。
///
/// ```sh
/// cargo test --release -p zz-core -- --ignored --nocapture --exact \
///     transform::line_diff::tests::measure_line_diff_stages
/// ```
#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_line_diff_stages() {
    use std::fmt::Write as _;
    let mut old = String::from("id,name,city,a,b,c,d,e,f,g\n");
    let mut row = 0;
    while old.len() < 50 * 1024 * 1024 {
        let _ = writeln!(
            old,
            "{row},name {},city {},{},{},{},{},{},{},fox {}",
            row % 97,
            row % 13,
            row * 7 % 1000,
            row * 11 % 1000,
            row * 13 % 1000,
            row * 17 % 1000,
            row * 19 % 1000,
            row * 23 % 1000,
            row % 5,
        );
        row += 1;
    }
    // 1000 行ごとに 1 行を変え、5000 行ごとに 1 行を足した版
    let mut new = String::with_capacity(old.len() + 4096);
    for (index, line) in old.lines().enumerate() {
        if index % 1000 == 500 {
            new.push_str(&line.replace("name", "NAME"));
        } else {
            new.push_str(line);
        }
        new.push('\n');
        if index % 5000 == 2500 {
            new.push_str("added,row,0,\"\"\n");
        }
    }
    eprintln!("{} bytes, {} lines", old.len(), old.lines().count());
    let timed = |label: &str, started: Instant| {
        eprintln!(
            "{label:<44} {:>9.2} ms",
            started.elapsed().as_secs_f64() * 1000.
        );
    };

    let started = Instant::now();
    let (old_lines, new_lines) = (split(&old), split(&new));
    timed("split into lines (both sides)", started);
    let started = Instant::now();
    let old_keys = keys(&old, &old_lines, false);
    let new_keys = keys(&new, &new_lines, false);
    timed("keys (both sides)", started);
    let started = Instant::now();
    let (old_ids, new_ids) = number(&old_keys, &new_keys);
    timed("number the lines", started);
    let started = Instant::now();
    let ops = capture_diff_slices(Algorithm::Myers, &old_ids, &new_ids);
    timed("Myers on all the numbers (without discarding)", started);
    eprintln!("{} ops", ops.len());
    let started = Instant::now();
    let _ = changed_lines(&old_ids, &new_ids, LINE_CHUNK);
    timed("discard lines on one side, then Myers", started);

    let started = Instant::now();
    let diff = lines(&old, &new);
    timed("lines() as a whole", started);
    let started = Instant::now();
    let kept = condense(diff.changes, DEFAULT_CONTEXT);
    timed("condense (changes only)", started);
    eprintln!("{} condensed lines", kept.len());
    let started = Instant::now();
    let some = side_by_side(&old, &new, DEFAULT_CONTEXT, Unit::Grapheme);
    timed("side_by_side (changes only) as a whole", started);
    let started = Instant::now();
    let all = side_by_side(&old, &new, usize::MAX, Unit::Grapheme);
    timed("side_by_side (all lines) as a whole", started);
    let started = Instant::now();
    let expanded = expand(&some.rows, &old);
    timed("expand (changes only -> all lines)", started);
    assert_eq!(expanded.len(), all.rows.len());
    // 向きを逆にする（比べ直す代わりに、行の左右を入れ替える）
    let started = Instant::now();
    let flipped = reversed(&some.rows);
    timed("reversed (changes only)", started);
    let started = Instant::now();
    let _ = reversed(&all.rows);
    timed("reversed (all lines)", started);
    let started = Instant::now();
    let _ = side_by_side(&new, &old, DEFAULT_CONTEXT, Unit::Grapheme);
    timed("side_by_side (changes only) the other way", started);
    assert_eq!(flipped.len(), some.rows.len());
}

// セルごとに比べる

/// `,` で分けるだけの分け方（クォートは見ない。表の読み方での確かめは、差分ビューアの状態のテストでする）
fn comma_cells(line: &str) -> Vec<Range<usize>> {
    let mut cells = Vec::new();
    let mut start = 0;
    for (at, _) in line.match_indices(',') {
        cells.push(start..at);
        start = at + 1;
    }
    cells.push(start..line.len());
    cells
}

/// 2 行を `,` のセルごとに比べた、変わった範囲
fn comma_cell_changes(old: &str, new: &str) -> CharacterChanges {
    cell_changes(
        old,
        new,
        &comma_cells(old),
        &comma_cells(new),
        &mut Work::unlimited(),
    )
}

/// 範囲の指す文字列
fn marked<'a>(line: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
    ranges.iter().map(|range| line_text(line, range)).collect()
}

/// 範囲を除いた残り
fn unmarked(line: &str, ranges: &[Range<usize>]) -> String {
    let mut rest = String::new();
    let mut from = 0;
    for range in ranges {
        rest.push_str(&line[from..range.start]);
        from = range.end;
    }
    rest.push_str(&line[from..]);
    rest
}

/// 変更前・変更後で変わった所の文字列
fn marked_cells<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let changes = comma_cell_changes(old, new);
    (marked(old, &changes.old), marked(new, &changes.new))
}

/// 値を変えたセルは、そのセルだけを丸ごと（文字ごとに比べると 違う 1 文字だけになる）
#[test]
fn a_changed_cell_is_marked_whole() {
    let (old, new) = ("1,alice,tokyo", "1,alike,tokyo");
    let changes = comma_cell_changes(old, new);
    assert_eq!(changes.old, [2..7]);
    assert_eq!(changes.new, [2..7]);
    assert_eq!(
        character_changes(old, new, &mut Work::unlimited()).old,
        [5..6]
    );
    // 全角のセル（バイトオフセットなので 3 バイトずつ）
    let (old, new) = ("1,東京,x", "1,大阪府,x");
    let changes = comma_cell_changes(old, new);
    assert_eq!((changes.old, changes.new), (vec![2..8], vec![2..11]));
}

/// 列を途中に足した行は、足したセルと区切り文字だけ。後ろのセルは変わっていない
#[test]
fn an_added_cell_is_marked_with_its_separator() {
    assert_eq!(
        marked_cells("1,alice,tokyo", "1,alice,30,tokyo"),
        (vec![], vec!["30,"])
    );
    assert_eq!(marked_cells("b,c", "a,b,c"), (vec![], vec!["a,"]));
    // 行の最後に足したセルは、前の区切り文字から
    assert_eq!(marked_cells("a,b", "a,b,c"), (vec![], vec![",c"]));
    assert_eq!(marked_cells("a,b", "a,b,c,d"), (vec![], vec![",c,d"]));
}

/// 列を消した行は、消したセルと区切り文字だけ
#[test]
fn a_removed_cell_is_marked_with_its_separator() {
    assert_eq!(
        marked_cells("1,alice,30,tokyo", "1,alice,tokyo"),
        (vec!["30,"], vec![])
    );
    assert_eq!(marked_cells("a,b,c", "a,b"), (vec![",c"], vec![]));
    assert_eq!(marked_cells("a,b,c", "b,c"), (vec!["a,"], vec![]));
}

/// 続けて変わったセルは、あいだの区切り文字ごと 1 つの範囲にする。数が違ってもよい
#[test]
fn neighboring_changed_cells_are_marked_together() {
    assert_eq!(
        marked_cells("a,b,c,d", "a,X,Y,d"),
        (vec!["b,c"], vec!["X,Y"])
    );
    assert_eq!(marked_cells("a,b,c,d", "a,X,d"), (vec!["b,c"], vec!["X"]));
    assert_eq!(marked_cells("a,b", "c"), (vec!["a,b"], vec!["c"]));
    // 離れたセルは別々に
    assert_eq!(
        marked_cells("a,b,c,d,e", "a,X,c,Y,e"),
        (vec!["b", "d"], vec!["X", "Y"])
    );
}

/// 空のセルは塗る所がないので範囲にしない（相手のセルだけ）。足した・消した空のセルは区切り文字だけ
#[test]
fn empty_cells_have_nothing_to_mark() {
    assert_eq!(marked_cells("a,,c", "a,b,c"), (vec![], vec!["b"]));
    assert_eq!(marked_cells("a,b,", "a,b,c"), (vec![], vec!["c"]));
    assert_eq!(marked_cells("a,b", "a,b,"), (vec![], vec![","]));
    assert_eq!(marked_cells("a,,b", "a,b"), (vec![","], vec![]));
    assert_eq!(marked_cells("", "a"), (vec![], vec!["a"]));
    assert_eq!(marked_cells("a,b", "a,b"), (vec![], vec![]));
}

/// 行の中を比べる仕事を使い切ってからは、セルも比べない
#[test]
fn cells_are_not_compared_without_work() {
    let (old, new) = ("a,b", "a,c");
    assert_eq!(
        cell_changes(
            old,
            new,
            &comma_cells(old),
            &comma_cells(new),
            &mut Work::exhausted()
        ),
        CharacterChanges::default()
    );
}

/// セルの数の合計が上限を超える対は比べない（ほとんどのセルが変わった広い行 1 対で、上限の時刻を使い切らないように）。
/// 上限ちょうどまでは比べる
#[test]
fn pairs_with_too_many_cells_are_not_compared() {
    let row = |cells: usize, last: &str| format!("{}{last}", "a,".repeat(cells - 1));
    let half = CHARACTER_DIFF_LIMIT / 2;
    let (old, new) = (row(half, "x"), row(half, "y"));
    assert_eq!(marked_cells(&old, &new), (vec!["x"], vec!["y"]));
    let (old, new) = (row(half + 1, "x"), row(half, "y"));
    assert_eq!(comma_cell_changes(&old, &new), CharacterChanges::default());
}

/// 上限を超える対が強調なしになっても、その後ろの対はセルごとに強調される。
/// 強調を落としたことは「印は途中まで」（[`Precision::Coarse`]）で知らせる
#[test]
fn a_pair_with_too_many_cells_does_not_stop_the_pairs_after_it() {
    let wide = |cell: &str| format!("{cell},").repeat(CHARACTER_DIFF_LIMIT);
    let old = format!("{}\nsame\n1,alice\n", wide("a"));
    let new = format!("{}\nsame\n1,alike\n", wide("b"));
    let split = |line: &str| Some(comma_cells(line));
    let diff = side_by_side(&old, &new, DEFAULT_CONTEXT, Unit::Cell(&split));
    assert_eq!(
        pair_highlights(&diff.rows),
        [(vec![], vec![]), (vec![2..7], vec![2..7])]
    );
    assert_eq!(diff.precision, Precision::Coarse);
}

/// 対になった 1 行の変わった所（変更前・変更後）
type PairHighlights = (Vec<Range<usize>>, Vec<Range<usize>>);

/// 対になった行の変わった所を、行の順に
fn pair_highlights(rows: &[Row]) -> Vec<PairHighlights> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Changed(Pair::Both { left, right }) => {
                Some((left.changed.clone(), right.changed.clone()))
            }
            _ => None,
        })
        .collect()
}

/// 左右に並べるとき、対になった行をセルごとに比べる。分けられない行のある対だけは、文字ごとに比べる
#[test]
fn side_by_side_compares_pairs_by_cells() {
    let (old, new) = (
        "id,name\n1,alice\n!x,alice\n",
        "id,name\n1,alike\n!x,alike\n",
    );
    // `!` で始まる行は分けられないことにする
    let split = |line: &str| (!line.starts_with('!')).then(|| comma_cells(line));
    let by_cells = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Cell(&split));
    assert_eq!(
        pair_highlights(&by_cells.rows),
        [(vec![2..7], vec![2..7]), (vec![6..7], vec![6..7])]
    );
    let by_graphemes = side_by_side(old, new, DEFAULT_CONTEXT, Unit::Grapheme);
    assert_eq!(
        pair_highlights(&by_graphemes.rows),
        [(vec![5..6], vec![5..6]), (vec![6..7], vec![6..7])]
    );
    // 変わった所のほかは、比べる単位によらない
    let without_highlights = |rows: &[Row]| -> Vec<Row> {
        rows.iter()
            .map(|row| match row {
                Row::Changed(Pair::Both { left, right }) => Row::Changed(Pair::Both {
                    left: SplitHalf {
                        changed: Vec::new(),
                        ..left.clone()
                    },
                    right: SplitHalf {
                        changed: Vec::new(),
                        ..right.clone()
                    },
                }),
                row => row.clone(),
            })
            .collect()
    };
    assert_eq!(
        without_highlights(&by_cells.rows),
        without_highlights(&by_graphemes.rows)
    );
}

proptest! {
    /// 変わったセルの範囲は昇順で、続かず（まとめてある）、空でなく、行の中に収まり、文字の境目にある
    #[test]
    fn changed_cell_ranges_are_ordered_and_on_character_boundaries(
        old in "[abあ,]{0,12}",
        new in "[abあ,]{0,12}",
    ) {
        let changes = comma_cell_changes(&old, &new);
        for (line, ranges) in [(&old, &changes.old), (&new, &changes.new)] {
            for range in ranges {
                prop_assert!(range.start < range.end && range.end <= line.len(), "{ranges:?}");
                prop_assert!(line.is_char_boundary(range.start) && line.is_char_boundary(range.end));
            }
            for pair in ranges.windows(2) {
                prop_assert!(pair[0].end < pair[1].start, "{ranges:?}");
            }
        }
    }

    /// 変わったセルの範囲を除いた残りは、変更前と変更後で同じ（変わっていないセルと、その区切り文字が残る）。
    /// 同じ行なら、範囲はない
    #[test]
    fn what_is_left_without_changed_cells_is_the_same_on_both_sides(
        old in "[abあ,]{0,12}",
        new in "[abあ,]{0,12}",
    ) {
        let changes = comma_cell_changes(&old, &new);
        prop_assert_eq!(unmarked(&old, &changes.old), unmarked(&new, &changes.new));
        prop_assert_eq!(comma_cell_changes(&old, &old), CharacterChanges::default());
    }

    /// 範囲の端は、セルの端か、区切り文字の後ろ（セルを途中で切らない）
    #[test]
    fn changed_cell_ranges_never_cut_a_cell(old in "[ab,]{0,12}", new in "[ab,]{0,12}") {
        let changes = comma_cell_changes(&old, &new);
        for (line, ranges) in [(&old, &changes.old), (&new, &changes.new)] {
            let cells = comma_cells(line);
            let on_edge = |offset: usize| {
                cells.iter().any(|cell| cell.start == offset || cell.end == offset)
            };
            for range in ranges {
                prop_assert!(on_edge(range.start) && on_edge(range.end), "{line:?} {ranges:?}");
            }
        }
    }
}
