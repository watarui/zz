//! 一覧の行をたどる: 変更の始まり（`]c` `[c` の行き先）、並べ方・範囲を切り替えても同じ行に戻るための場所、
//! コピーから印の行（省略の行・空き行・最後の改行がない印）を除く。
//!
//! 行の情報は、一覧の画面ごとの [`LineInfo`] の並びで受け取る（上下なら 1 つ、左右なら左と右の 2 つ）。
//! 左右の一覧は行がそろっている（同じ行数で、同じ行が同じ変更・省略を表す）。

use std::ops::Range;

use super::{LineInfo, LineKind};
use crate::text::TextSource;
use crate::transform::line_diff::DiffSide;

/// 比べたテキストの中の行（1 始まり）。一覧を作り直しても（並べ方・範囲を切り替えても）同じ行を指す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// 変更前の行
    Old(usize),
    /// 変更後の行
    New(usize),
    /// 最後の改行がない印（どちらの側の印か。一覧に 1 つしかない）
    NoNewline(DiffSide),
}

impl Anchor {
    /// 比べる向きを逆にしたあと（変更前と変更後が入れ替わる）の同じ行
    #[must_use]
    pub fn reversed(self) -> Self {
        match self {
            Self::Old(line) => Self::New(line),
            Self::New(line) => Self::Old(line),
            Self::NoNewline(version) => Self::NoNewline(version.other()),
        }
    }
}

/// `row` 行目の変更前・変更後の行番号（左右なら両側を合わせる）
fn numbers(sides: &[&[LineInfo]], row: usize) -> (Option<usize>, Option<usize>) {
    let old = sides.iter().find_map(|side| side.get(row)?.old);
    let new = sides.iter().find_map(|side| side.get(row)?.new);
    (old, new)
}

fn is_skipped(sides: &[&[LineInfo]], row: usize) -> bool {
    sides.iter().any(|side| {
        side.get(row)
            .is_some_and(|line| line.kind == LineKind::Skipped)
    })
}

/// `row` 行目が最後の改行がない印なら、どちらの側の印か（左右なら、どちらかの一覧にある）
fn no_newline(sides: &[&[LineInfo]], row: usize) -> Option<DiffSide> {
    sides.iter().find_map(|side| match side.get(row)?.kind {
        LineKind::NoNewline(version) => Some(version),
        _ => None,
    })
}

/// 一覧の `row` 行目が指す行。省略の行なら、省いた最初の行。最後の改行がない印なら、その印。
/// `row` が一覧の外なら `None`
#[must_use]
pub fn anchor_at(sides: &[&[LineInfo]], row: usize) -> Option<Anchor> {
    if row >= sides.first()?.len() {
        return None;
    }
    if let Some(version) = no_newline(sides, row) {
        return Some(Anchor::NoNewline(version));
    }
    Some(match numbers(sides, row) {
        (Some(old), _) => Anchor::Old(old),
        (None, Some(new)) => Anchor::New(new),
        // 省略の行: 省くのは変わっていない行なので、前にある変更前の行番号の次
        (None, None) => {
            let before = (0..row).rev().find_map(|row| numbers(sides, row).0);
            Anchor::Old(before.unwrap_or(0) + 1)
        }
    })
}

/// `anchor` の行が一覧の何行目か。省いた行なら、その省略の行。一覧にない行なら次の行（なければ最後の行）
#[must_use]
pub fn row_of(sides: &[&[LineInfo]], anchor: Anchor) -> usize {
    let len = sides.first().map_or(0, |side| side.len());
    let (version, target) = match anchor {
        Anchor::Old(line) => (DiffSide::Old, line),
        Anchor::New(line) => (DiffSide::New, line),
        // 印は、最後の行のすぐ後ろにある（同じ 2 つのテキストの一覧なら、どの並べ方・範囲でもある）
        Anchor::NoNewline(version) => {
            return (0..len)
                .find(|&row| no_newline(sides, row) == Some(version))
                .unwrap_or(len.saturating_sub(1));
        }
    };
    let number = |row: usize| {
        let (old, new) = numbers(sides, row);
        match version {
            DiffSide::Old => old,
            DiffSide::New => new,
        }
    };
    let Some(row) = (0..len).find(|&row| number(row).is_some_and(|line| line >= target)) else {
        // 番号の付いた最後の行より後ろ（末尾の省略の中など）
        return len.saturating_sub(1);
    };
    if number(row) == Some(target) {
        return row;
    }
    // 前にある省略の行に入っている（間にある相手側だけの行は飛ばす）
    (0..row)
        .rev()
        .find(|&row| is_skipped(sides, row) || number(row).is_some())
        .filter(|&row| is_skipped(sides, row))
        .unwrap_or(row)
}

/// `anchor` の行を含む変更（か、その行のすぐ上で終わる変更）の、最初の行。変更に触れていなければ [`row_of`] と同じ。
///
/// 帯の印を押して開いた差分のタブで、カーソルを置く行。上下の一覧では変更の消した行が足した行の上に並ぶので、
/// 足した・変えた行の番号からでも、消した行の頭まで戻る。消した所（境目のすぐ下の変わっていない行）からは、
/// すぐ上の消した行の頭まで戻る
#[must_use]
pub fn change_row(sides: &[&[LineInfo]], anchor: Anchor) -> usize {
    let mut row = row_of(sides, anchor);
    while row > 0
        && sides
            .iter()
            .any(|side| side.get(row - 1).is_some_and(is_changed))
    {
        row -= 1;
    }
    row
}

/// 変わった行（削除・追加・左右の空き行・最後の改行がない印。印は変わった行のすぐ後ろにあり、同じ変更に入る）
fn is_changed(line: &LineInfo) -> bool {
    matches!(
        line.kind,
        LineKind::Added | LineKind::Removed | LineKind::Filler | LineKind::NoNewline(_)
    )
}

/// 変更の始まりの行（0 始まり、昇順）。続けて変わった行のまとまりごとに、その先頭
#[must_use]
pub fn change_starts(lines: &[LineInfo]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut previous = false;
    for (row, line) in lines.iter().enumerate() {
        let changed = is_changed(line);
        if changed && !previous {
            starts.push(row);
        }
        previous = changed;
    }
    starts
}

/// 省略の行・空き行・最後の改行がない印（写さない行）
fn is_marker(line: &LineInfo) -> bool {
    matches!(
        line.kind,
        LineKind::Skipped | LineKind::Filler | LineKind::NoNewline(_)
    )
}

/// 一覧から写す文字列。省略の行・空き行・最後の改行がない印を除く。
///
/// `pieces` は一覧のテキスト（`text`）の範囲。1 つなら、その範囲の行のうち写さない行を除いて改行でつなぎ直す
/// （範囲の終わりが省略の行の頭なら、その手前の改行は残す）。2 つ以上なら矩形の選択の行ごとの範囲で、
/// 写さない行のものを除いて改行でつなぐ。
///
/// 読むのは範囲にかかる行だけ（一覧は全行で数十 MB になるので、写すたびに全体を読まない）
#[must_use]
pub fn copy_text(text: &impl TextSource, lines: &[LineInfo], pieces: &[Range<usize>]) -> String {
    let marker = |line: usize| lines.get(line).is_some_and(is_marker);
    let [range] = pieces else {
        return pieces
            .iter()
            .filter(|piece| !marker(text.line_of(piece.start)))
            .map(|piece| text.slice(piece.clone()))
            .collect::<Vec<_>>()
            .join("\n");
    };
    let end = range.end.min(text.len());
    let mut copied = String::new();
    let mut first = true;
    for line in text.line_of(range.start.min(end))..=text.line_of(end) {
        let start = text.line_start(line);
        let content = text.line(line);
        let content_end = start + content.len();
        let segment = content
            .get(range.start.saturating_sub(start)..content_end.min(end).saturating_sub(start))
            .unwrap_or_default();
        // 写さない行でも、範囲が行の頭（または行末）にかかるだけなら、行の区切りとして残す
        let touches_only = segment.is_empty() && content_end > start;
        if !marker(line) || touches_only {
            if !first {
                copied.push('\n');
            }
            copied.push_str(segment);
            first = false;
        }
    }
    copied
}

/// Vim でヤンクした文字列（`text` は一覧のテキスト、`from` はヤンクした範囲）から、写さない行（[`copy_text`]）を除く。
/// 行単位のヤンク（範囲の文字列の末尾に改行を足したもの）なら、除いたあとも末尾を改行にそろえる
#[must_use]
pub fn copy_yanked(
    text: &impl TextSource,
    lines: &[LineInfo],
    yanked: &str,
    from: &[Range<usize>],
) -> String {
    let mut copied = copy_text(text, lines, from);
    let linewise = matches!(from, [range] if yanked.len() > range.len());
    if linewise && !copied.is_empty() && !copied.ends_with('\n') {
        copied.push('\n');
    }
    copied
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::app::diff::{Diff, DiffInput, DiffLayout, DiffScope, Listing, Listings};
    use crate::app::tab_title::SideTitle;
    use crate::i18n::UiLanguage;
    use crate::text::StringText;

    fn side(text: &str) -> DiffInput {
        DiffInput {
            title: SideTitle::default(),
            text: Arc::from(text),
        }
    }

    /// 一覧のテキストを、写すときに読むテキスト（エディタコンポーネントの Rope の代わり）にする
    fn source(text: &str) -> StringText {
        StringText::new(text)
    }

    /// その並べ方・範囲・向きの一覧（上下なら 1 つ、左右なら左と右）
    fn listings(
        old: &str,
        new: &str,
        layout: DiffLayout,
        scope: DiffScope,
        reversed: bool,
    ) -> Vec<Listing> {
        let (mut diff, job) = Diff::new(side(old), side(new));
        assert!(diff.finish(job.run()));
        if reversed {
            let job = diff.reverse();
            assert!(diff.finish(job.run()));
        }
        if scope == DiffScope::All {
            let job = diff.toggle_scope();
            assert!(diff.finish(job.run()));
        }
        if layout == DiffLayout::Split {
            diff.toggle_layout();
        }
        match diff.listings(UiLanguage::En) {
            Some(Listings::Unified(listing)) => vec![listing],
            Some(Listings::Split { left, right }) => vec![left, right],
            None => Vec::new(),
        }
    }

    /// 1 つの範囲（矩形でない選択）
    fn piece(range: Range<usize>) -> Vec<Range<usize>> {
        vec![range]
    }

    fn sides(listings: &[Listing]) -> Vec<&[LineInfo]> {
        listings.iter().map(Listing::lines).collect()
    }

    /// 1〜30 行目の、2・3 行目を変え、15 行目を消し、25 行目の後ろに 1 行足したもの
    fn texts() -> (String, String) {
        let old: String = (1..=30).map(|n| n.to_string() + "\n").collect();
        let new: String = (1..=30)
            .filter(|&n| n != 15)
            .flat_map(|n| match n {
                2 | 3 => vec![format!("{n}x\n")],
                25 => vec![format!("{n}\n"), "new\n".to_string()],
                _ => vec![format!("{n}\n")],
            })
            .collect();
        (old, new)
    }

    #[test]
    fn change_starts_are_the_first_rows_of_each_change() {
        let (old, new) = texts();
        let unified = listings(&old, &new, DiffLayout::Unified, DiffScope::All, false);
        // 2・3 行目の削除と追加、15 行目の削除、25 行目の後ろの追加
        assert_eq!(change_starts(unified[0].lines()), [1, 16, 27]);
        // 左右では、左の空き行も変わった行
        let split = listings(&old, &new, DiffLayout::Split, DiffScope::All, false);
        assert_eq!(change_starts(split[0].lines()), [1, 14, 25]);
        assert_eq!(change_starts(split[1].lines()), [1, 14, 25]);
    }

    #[test]
    fn anchors_survive_switching_the_layout_and_the_scope() {
        let (old, new) = texts();
        let changes = listings(&old, &new, DiffLayout::Unified, DiffScope::Changes, false);
        let all = listings(&old, &new, DiffLayout::Split, DiffScope::All, false);
        let lines = sides(&changes);
        let text = |row: usize| changes[0].text().lines().nth(row).map(str::to_string);
        // 変更箇所だけの上下: 最初の省略は `⋯ 5 lines`（変更の前後の 3 行を残して、7〜11 行目を省く）
        let skipped = (0..lines[0].len())
            .find(|&row| lines[0][row].kind == LineKind::Skipped)
            .and_then(|row| Some((row, text(row)?)));
        let (row, label) = skipped.expect("省略の行がある");
        assert_eq!(label, "⋯ 5 lines");
        // 省いた最初の行（変更前の 7 行目）を指し、全行の左右ではその行へ
        assert_eq!(anchor_at(&lines, row), Some(Anchor::Old(7)));
        let all_lines = sides(&all);
        let back = row_of(&all_lines, Anchor::Old(7));
        assert_eq!(all[0].text().lines().nth(back), Some("7"));
        // 全行から変更箇所だけへ戻ると、省いた行は省略の行へ
        assert_eq!(row_of(&lines, Anchor::Old(8)), row);
        // 追加した行は変更後の行番号で
        let added = row_of(&all_lines, Anchor::New(25));
        assert_eq!(all[1].text().lines().nth(added), Some("new"));
        assert_eq!(anchor_at(&all_lines, added), Some(Anchor::New(25)));
        // 一覧の外
        assert_eq!(anchor_at(&lines, lines[0].len()), None);
    }

    #[test]
    fn a_reversed_anchor_points_to_the_same_line_after_reversing() {
        let (old, new) = texts();
        let before = listings(&old, &new, DiffLayout::Unified, DiffScope::All, false);
        let after = listings(&old, &new, DiffLayout::Unified, DiffScope::All, true);
        let row = row_of(&sides(&before), Anchor::New(25));
        let anchor = anchor_at(&sides(&before), row).map(Anchor::reversed);
        assert_eq!(anchor, Some(Anchor::Old(25)));
        let reversed = row_of(&sides(&after), Anchor::Old(25));
        assert_eq!(after[0].text().lines().nth(reversed), Some("new"));
    }

    /// 帯の印から開いた一覧で、カーソルを置く行（上下と左右）
    fn change_rows(old: &str, new: &str, line: usize) -> (usize, usize) {
        let row = |layout| {
            let listings = listings(old, new, layout, DiffScope::All, false);
            change_row(&sides(&listings), Anchor::New(line))
        };
        (row(DiffLayout::Unified), row(DiffLayout::Split))
    }

    #[test]
    fn change_row_is_the_first_row_of_the_change_the_anchor_touches() {
        // 変えた（上下は `a` `−b` `+X` `c`。足した行から、消した行の頭へ戻る。左右は `b` と `X` が同じ行）
        assert_eq!(change_rows("a\nb\nc\n", "a\nX\nc\n", 2), (1, 1));
        // 2 行を 1 行に変えた（`a` `−b` `−c` `+X` `d`）
        assert_eq!(change_rows("a\nb\nc\nd\n", "a\nX\nd\n", 2), (1, 1));
        // 足した（`a` `+b` `c`。左右の左は空き行）
        assert_eq!(change_rows("a\nc\n", "a\nb\nc\n", 2), (1, 1));
        // 途中で消した: 境目のすぐ下の `c` から、上の消した行の頭へ（`a` `−b` `c`）
        assert_eq!(change_rows("a\nb\nc\n", "a\nc\n", 2), (1, 1));
        // 終わりで消した: 最後の行の次の番号は一覧の最後の行に着き、消した行の頭へ（`a` `−b` `−c`）
        assert_eq!(change_rows("a\nb\nc\n", "a\n", 2), (1, 1));
        // 頭で消した（`−a` `b`）
        assert_eq!(change_rows("a\nb\n", "b\n", 1), (0, 0));
        // 最後の改行だけを変えた（`x` `−b` `+b` `印`）
        assert_eq!(change_rows("x\nb\n", "x\nb", 2), (1, 1));
        // 変更に触れない行は、その行（上下は `−a` `+X` `b` `c` `d`）
        assert_eq!(change_rows("a\nb\nc\nd\n", "X\nb\nc\nd\n", 4), (4, 3));
    }

    #[test]
    fn change_row_reaches_the_head_of_a_change_in_a_listing_of_changes() {
        let (old, new) = texts();
        for layout in [DiffLayout::Unified, DiffLayout::Split] {
            let listings = listings(&old, &new, layout, DiffScope::Changes, false);
            let sides = sides(&listings);
            let left = listings[0].lines();
            // 2・3 行目を変えた印（変更後の 2 行目）は、消した `2` の行へ
            let row = change_row(&sides, Anchor::New(2));
            assert_eq!(
                (left[row].kind, left[row].old),
                (LineKind::Removed, Some(2))
            );
            // 15 行目を消した印（境目のすぐ下の、変更後の 15 行目 = 変更前の 16 行目）は、消した `15` の行へ
            let row = change_row(&sides, Anchor::New(15));
            assert_eq!(
                (left[row].kind, left[row].old),
                (LineKind::Removed, Some(15))
            );
            // 足した `new`（変更後の 25 行目）は、その行
            assert_eq!(
                change_row(&sides, Anchor::New(25)),
                row_of(&sides, Anchor::New(25))
            );
            // 省いた行は、省略の行のまま
            let skipped = row_of(&sides, Anchor::Old(8));
            assert_eq!(left[skipped].kind, LineKind::Skipped);
            assert_eq!(change_row(&sides, Anchor::Old(8)), skipped);
        }
    }

    #[test]
    fn copying_leaves_out_skipped_lines_and_fillers() {
        let (old, new) = texts();
        let unified = listings(&old, &new, DiffLayout::Unified, DiffScope::Changes, false);
        let listing = &unified[0];
        let all = 0..listing.text().len();
        let copied = copy_text(&source(listing.text()), listing.lines(), &[all]);
        assert!(!copied.contains('⋯'), "{copied}");
        assert_eq!(copied.lines().count(), listing.lines().len() - 3);
        // 左右の左（変更前）を全部写すと、変更前のテキストそのもの
        let split = listings(&old, &new, DiffLayout::Split, DiffScope::All, false);
        let left = &split[0];
        let copied = copy_text(
            &source(left.text()),
            left.lines(),
            &piece(0..left.text().len()),
        );
        assert_eq!(format!("{copied}\n"), old);
    }

    #[test]
    fn copying_up_to_the_head_of_a_skipped_line_keeps_the_newline() {
        let listing = listings(
            "a\nb\nc\nd\ne\nf\n",
            "x\nb\nc\nd\ne\nf\n",
            DiffLayout::Unified,
            DiffScope::Changes,
            false,
        );
        let listing = &listing[0];
        // `−a` `+x` `b` `c` `d` `⋯ 2 lines`
        let text = listing.text();
        let end = text.find('⋯').expect("省略の行がある");
        assert_eq!(
            copy_text(&source(text), listing.lines(), &piece(0..end)),
            "a\nx\nb\nc\nd\n"
        );
        // 行単位のヤンクは末尾を改行にそろえる
        assert_eq!(
            copy_yanked(
                &source(text),
                listing.lines(),
                "a\nx\nb\nc\nd\n⋯ 2 lines\n",
                &piece(0..text.len())
            ),
            "a\nx\nb\nc\nd\n"
        );
        assert_eq!(
            copy_yanked(&source(text), listing.lines(), "a\n", &piece(0..2)),
            "a\n"
        );
    }

    #[test]
    fn copying_a_block_leaves_out_rows_of_fillers() {
        let split = listings(
            "a\nb\n",
            "a\nx\ny\n",
            DiffLayout::Split,
            DiffScope::All,
            false,
        );
        let left = &split[0];
        // 左: `a` `b` `(空き)`
        assert_eq!(left.text(), "a\nb\n");
        let pieces = [0..1, 2..3, 4..4];
        assert_eq!(
            copy_text(&source(left.text()), left.lines(), &pieces),
            "a\nb"
        );
    }

    /// 最後の改行の有無だけが違っても、全行の左右の片側を写すと、比べたテキストそのもの
    /// （改行で終わるテキストは、最後の改行を除いたもの）
    #[test]
    fn copying_a_side_that_differs_only_in_the_final_newline() {
        for (old, new) in [("a\n", "a"), ("\nb\n", "\nb"), ("a", "a\n")] {
            let split = listings(old, new, DiffLayout::Split, DiffScope::All, false);
            assert_eq!(split.len(), 2, "{old:?} {new:?}");
            for (listing, compared) in split.iter().zip([old, new]) {
                let copied = copy_text(
                    &source(listing.text()),
                    listing.lines(),
                    &piece(0..listing.text().len()),
                );
                let expected = compared.strip_suffix('\n').unwrap_or(compared);
                assert_eq!(copied, expected, "{old:?} {new:?} {:?}", listing.text());
            }
        }
    }

    /// 最後の改行がない印は写さず（ヤンクも）、変更の中に入り、切り替えても印の行に戻る
    #[test]
    fn the_no_newline_marker_is_part_of_the_change_but_not_copied() {
        let (old, new) = ("x\na\nb\n", "x\na\nb");
        let unified = listings(old, new, DiffLayout::Unified, DiffScope::All, false);
        let listing = &unified[0];
        // `x` `a` `−b` `+b` `印`
        assert_eq!(listing.text(), "x\na\nb\nb\nNo newline at the end");
        assert_eq!(listing.lines()[4].kind, LineKind::NoNewline(DiffSide::New));
        assert_eq!(change_starts(listing.lines()), [2]);
        let all = piece(0..listing.text().len());
        assert_eq!(
            copy_text(&source(listing.text()), listing.lines(), &all),
            "x\na\nb\nb"
        );
        let yanked = format!("{}\n", listing.text());
        assert_eq!(
            copy_yanked(&source(listing.text()), listing.lines(), &yanked, &all),
            "x\na\nb\nb\n"
        );
        // 印だけを写しても空
        let marker = listing
            .text()
            .find("No newline")
            .map_or(0..0, |at| at..listing.text().len());
        assert!(!marker.is_empty());
        assert_eq!(
            copy_text(&source(listing.text()), listing.lines(), &[marker]),
            ""
        );

        // 印の行の場所は、並べ方・範囲を切り替えても、向きを逆にしても印の行
        let anchor = anchor_at(&sides(&unified), 4);
        assert_eq!(anchor, Some(Anchor::NoNewline(DiffSide::New)));
        let split = listings(old, new, DiffLayout::Split, DiffScope::Changes, false);
        let row = row_of(&sides(&split), Anchor::NoNewline(DiffSide::New));
        assert_eq!(
            split[1].text().lines().nth(row),
            Some("No newline at the end")
        );
        assert_eq!(split[0].lines()[row].kind, LineKind::Filler);
        assert_eq!(
            change_starts(split[0].lines()),
            change_starts(split[1].lines())
        );
        let reversed = listings(old, new, DiffLayout::Unified, DiffScope::All, true);
        let row = row_of(
            &sides(&reversed),
            Anchor::NoNewline(DiffSide::New).reversed(),
        );
        // 逆にすると改行のない側は変更前になり、印は削除した行の後ろ（`x` `a` `−b` `印` `+b`）
        assert_eq!(row, 3);
        assert_eq!(
            reversed[0].lines()[row].kind,
            LineKind::NoNewline(DiffSide::Old)
        );
    }

    proptest::proptest! {
        /// どの並べ方・範囲でも、一覧の行から場所を取って同じ一覧で探すと、その行に戻る
        #[test]
        fn an_anchor_leads_back_to_its_row(
            old in "[ab\n]{0,24}",
            new in "[ab\n]{0,24}",
            split: bool,
            all: bool,
            reversed: bool,
        ) {
            let layout = if split { DiffLayout::Split } else { DiffLayout::Unified };
            let scope = if all { DiffScope::All } else { DiffScope::Changes };
            let listings = listings(&old, &new, layout, scope, reversed);
            let sides = sides(&listings);
            for row in 0..sides.first().map_or(0, |side| side.len()) {
                let anchor = anchor_at(&sides, row);
                proptest::prop_assert!(anchor.is_some());
                if let Some(anchor) = anchor {
                    proptest::prop_assert_eq!(row_of(&sides, anchor), row, "{:?}", anchor);
                }
            }
        }

        /// 全行の一覧では、どの行の場所も、その行番号を持つ行に着く
        #[test]
        fn every_anchor_is_found_in_the_full_listing(
            old in "[ab\n]{0,24}",
            new in "[ab\n]{0,24}",
            split: bool,
        ) {
            let layout = if split { DiffLayout::Split } else { DiffLayout::Unified };
            let changes = listings(&old, &new, layout, DiffScope::Changes, false);
            let full = listings(&old, &new, DiffLayout::Unified, DiffScope::All, false);
            let full_sides = sides(&full);
            let changes_sides = sides(&changes);
            for row in 0..changes_sides.first().map_or(0, |side| side.len()) {
                let Some(anchor) = anchor_at(&changes_sides, row) else { continue };
                let found = row_of(&full_sides, anchor);
                let (old_number, new_number) = numbers(&full_sides, found);
                match anchor {
                    Anchor::Old(line) => proptest::prop_assert_eq!(old_number, Some(line)),
                    Anchor::New(line) => proptest::prop_assert_eq!(new_number, Some(line)),
                    Anchor::NoNewline(version) => {
                        proptest::prop_assert_eq!(no_newline(&full_sides, found), Some(version));
                    }
                }
            }
        }

        /// 全行の左右の一覧を写すと、空き行が抜けて、比べたテキストそのものになる
        #[test]
        fn copying_a_full_side_gives_its_text(
            old in "[ab\n]{0,24}",
            new in "[ab\n]{0,24}",
        ) {
            // 変更がなければ一覧は空
            proptest::prop_assume!(old != new);
            let split = listings(&old, &new, DiffLayout::Split, DiffScope::All, false);
            for (listing, compared) in split.iter().zip([&old, &new]) {
                let copied = copy_text(&source(listing.text()), listing.lines(), &piece(0..listing.text().len()));
                let expected = compared.strip_suffix('\n').unwrap_or(compared);
                proptest::prop_assert_eq!(copied.as_str(), expected);
            }
        }

        /// 範囲にかかる行だけを読んで写しても、一覧の全体の行頭を数えてから写したときと同じ
        /// （1 つの範囲でも、矩形の選択の行ごとの範囲でも。どの並べ方・範囲・向きでも）
        #[test]
        fn copying_reads_only_the_lines_of_the_range(
            old in "[ab\n]{0,24}",
            new in "[ab\n]{0,24}",
            split: bool,
            all: bool,
            reversed: bool,
            ends in proptest::collection::vec(proptest::num::usize::ANY, 2..6),
        ) {
            let layout = if split { DiffLayout::Split } else { DiffLayout::Unified };
            let scope = if all { DiffScope::All } else { DiffScope::Changes };
            for listing in listings(&old, &new, layout, scope, reversed) {
                let text = listing.text();
                let pieces = pieces_in(text, &ends);
                for pieces in [&pieces[..1], &pieces[..]] {
                    proptest::prop_assert_eq!(
                        copy_text(&source(text), listing.lines(), pieces),
                        copy_text_counting_all(text, listing.lines(), pieces)
                    );
                }
            }
        }
    }

    /// 一覧の全体の行頭を数えてから写す（範囲にかかる行だけを読む前の作り。答え合わせ用）
    fn copy_text_counting_all(text: &str, lines: &[LineInfo], pieces: &[Range<usize>]) -> String {
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let line_of = |offset: usize| {
            starts
                .partition_point(|&start| start <= offset)
                .saturating_sub(1)
        };
        let marker = |line: usize| lines.get(line).is_some_and(is_marker);
        let [range] = pieces else {
            return pieces
                .iter()
                .filter(|piece| !marker(line_of(piece.start)))
                .map(|piece| text.get(piece.clone()).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n");
        };
        let mut kept = Vec::new();
        for (line, &start) in starts.iter().enumerate().skip(line_of(range.start)) {
            if start > range.end {
                break;
            }
            let content_end = starts.get(line + 1).map_or(text.len(), |next| next - 1);
            let segment = text
                .get(start.max(range.start)..content_end.min(range.end))
                .unwrap_or_default();
            let touches_only = segment.is_empty() && content_end > start;
            if !marker(line) || touches_only {
                kept.push(segment);
            }
        }
        kept.join("\n")
    }

    /// 一覧の中の範囲（選択と同じく、端は文字の境界）。`ends` を一覧の長さで割った余りを文字の境界に寄せて並べ、
    /// 始まりと終わりの組にする。省略の行の印 `⋯` は 3 バイトなので、寄せないと文字の途中を指す
    fn pieces_in(text: &str, ends: &[usize]) -> Vec<Range<usize>> {
        let mut ends: Vec<usize> = ends
            .iter()
            .map(|end| crate::text::floor_char_boundary(&source(text), end % (text.len() + 1)))
            .collect();
        ends.sort_unstable();
        ends.as_chunks::<2>()
            .0
            .iter()
            .map(|&[start, end]| start..end)
            .collect()
    }

    /// 範囲の端が省略の行の印 `⋯`（3 バイト）の前後にあっても、範囲にかかる行だけを読んで写したものは、全体を数えて
    /// 写したものと同じ（`copying_reads_only_the_lines_of_the_range` で見つかった入力。左右の左の一覧は
    /// `a`、空の行 4 つ、`a`、空の行、`⋯ 1 lines` で、範囲は `⋯` の手前で終わる）
    #[test]
    fn copying_ranges_around_the_skipped_marker() {
        let (old, new) = ("a\n\n\n\n\na\n\n\n", "aaaa\n\na\n\n\n");
        let ends = [
            15_960_654_930_975_254_725,
            9_064_085_280_150_944_544,
            460_173_966_957_716_437,
            9_491_441_668_119_123_562,
        ];
        let split = listings(old, new, DiffLayout::Split, DiffScope::Changes, false);
        assert_eq!(split[0].text(), "a\n\n\n\n\na\n\n⋯ 1 lines");
        assert_eq!(pieces_in(split[0].text(), &ends), [1..9, 13..18]);
        for listing in &split {
            let pieces = pieces_in(listing.text(), &ends);
            for pieces in [&pieces[..1], &pieces[..]] {
                assert_eq!(
                    copy_text(&source(listing.text()), listing.lines(), pieces),
                    copy_text_counting_all(listing.text(), listing.lines(), pieces),
                    "{pieces:?}"
                );
            }
        }
    }

    /// 文字単位のヤンクは写した文字列のまま、行単位のヤンク（末尾に改行を足したもの）は末尾を改行にそろえる
    #[test]
    fn copy_yanked_ends_with_a_newline_only_for_a_linewise_yank() {
        let text = "ab\ncd";
        assert_eq!(copy_yanked(&source(text), &[], "ab", &piece(0..2)), "ab");
        assert_eq!(
            copy_yanked(&source(text), &[], "b\nc", &piece(1..4)),
            "b\nc"
        );
        assert_eq!(
            copy_yanked(&source(text), &[], "ab\n", &piece(0..2)),
            "ab\n"
        );
    }

    /// 一覧にない行（省略の中でもない）は、次の行。前に省略の行があっても、間に番号の付いた行があればそこへは戻らない
    #[test]
    fn a_line_missing_from_the_listing_goes_to_the_next_row() {
        let line = |kind: LineKind, old: Option<usize>| LineInfo {
            kind,
            old,
            new: None,
            changed: Vec::new(),
        };
        let listing = [
            line(LineKind::Skipped, None),
            line(LineKind::Same, Some(5)),
            line(LineKind::Same, Some(7)),
        ];
        let sides: [&[LineInfo]; 1] = [&listing];
        assert_eq!(row_of(&sides, Anchor::Old(6)), 2);
        // 省略のすぐ後ろの行より前なら、省略の行
        assert_eq!(row_of(&sides, Anchor::Old(3)), 0);
        assert_eq!(row_of(&sides, Anchor::Old(7)), 2);
    }
}
