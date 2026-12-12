use super::*;
use crate::app::document::LARGE_TEXT_BYTES;

/// 描く行。並べ方ごとに行の形が違う。左右なら持っている [`Row`] をそのまま、上下なら組み直した行。
/// 製品のコードは [`Diff::listings`] で行を受け取るので、テストだけが使う
#[derive(Debug, Clone, PartialEq, Eq)]
enum Lines<'a> {
    Unified(Vec<UnifiedLine>),
    Split(&'a [Row]),
}

impl Lines<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Unified(lines) => lines.len(),
            Self::Split(rows) => rows.len(),
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Diff {
    /// 今の並べ方の行（計算中なら空）。上下なら、呼ぶたびに持っている行から組み直す
    fn lines(&self) -> Lines<'_> {
        match (&self.state, self.layout) {
            (State::Ready(ready), DiffLayout::Unified) => {
                Lines::Unified(line_diff::unified(ready.rows()))
            }
            (State::Ready(ready), DiffLayout::Split) => Lines::Split(ready.rows()),
            (State::Computing(_), DiffLayout::Unified) => Lines::Unified(Vec::new()),
            (State::Computing(_), DiffLayout::Split) => Lines::Split(&[]),
        }
    }
}

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.to_string(),
        text: Arc::from(text),
    }
}

/// 計算し終えた差分
fn diff(old: &str, new: &str) -> Diff {
    let (mut diff, job) = Diff::new(side("前", old), side("後", new));
    assert!(diff.finish(job.run()));
    diff
}

/// 頼んだ計算をすぐに済ませる
fn finish(diff: &mut Diff, job: Job) {
    assert!(diff.finish(job.run()));
}

fn unified(diff: &Diff) -> Option<Listing> {
    match diff.listings(UiLanguage::En)? {
        Listings::Unified(listing) => Some(listing),
        Listings::Split { .. } => None,
    }
}

fn split(diff: &Diff) -> Option<(Listing, Listing)> {
    match diff.listings(UiLanguage::En)? {
        Listings::Split { left, right } => Some((left, right)),
        Listings::Unified(_) => None,
    }
}

#[test]
fn starts_unified_with_changes_only() {
    let diff = diff("a\nb\n", "a\nc\n");
    assert_eq!(diff.layout(), DiffLayout::Unified);
    assert_eq!(diff.scope(), DiffScope::Changes);
    assert_eq!(diff.status(), DiffProgress::Ready(Precision::Exact));
    assert_eq!(
        diff.counts(),
        Counts {
            added: 1,
            removed: 1
        }
    );
    assert_eq!(diff.title(), "前 ↔ 後");
    assert!(matches!(diff.lines(), Lines::Unified(_)));
}

/// 変更のまとまりの数は、比べたときに数え、範囲（全行）と向きを切り替えても変わらない
#[test]
fn hunks_are_counted_once_and_kept_across_scope_and_direction() {
    let old: String = (1..=20).map(|n| n.to_string() + "\n").collect();
    // 2 と 3 の行（続けて変わった行で 1 つ）・10 の行・消した 18 の行の 3 つ
    let new: String = (1..=20)
        .map(|n| match n {
            2 => "two\n".to_string(),
            3 => "three\n".to_string(),
            10 => "ten\n".to_string(),
            18 => String::new(),
            _ => n.to_string() + "\n",
        })
        .collect();
    let mut diff = diff(&old, &new);
    assert_eq!(diff.hunks(), 3);
    let job = diff.toggle_scope();
    finish(&mut diff, job);
    assert_eq!(diff.scope(), DiffScope::All);
    assert_eq!(diff.hunks(), 3);
    let job = diff.reverse();
    finish(&mut diff, job);
    assert_eq!(diff.hunks(), 3);
    // 最後の改行がない印では切れない。同じ中身ならない
    assert_eq!(self::diff("a\nb\n", "a\nc").hunks(), 1);
    assert_eq!(self::diff("a\nb", "a\nc\nd\n").hunks(), 1);
    assert_eq!(self::diff("a\n", "a\n").hunks(), 0);
}

/// 作った直後は計算中で、行も一覧もない。結果を受け取ると出る
#[test]
fn computing_until_the_job_is_finished() {
    let (mut diff, job) = Diff::new(side("前", "a\n"), side("後", "b\n"));
    assert_eq!(diff.status(), DiffProgress::Computing);
    assert!(diff.lines().is_empty());
    assert_eq!(diff.listings(UiLanguage::En), None);
    assert_eq!(diff.counts(), Counts::default());
    assert_eq!(diff.hunks(), 0);
    assert!(!diff.is_identical());
    assert_eq!(diff.title(), "前 ↔ 後");
    // 計算中に並べ方を変えたら、結果をその並べ方で受け取る
    diff.toggle_layout();
    assert!(matches!(diff.lines(), Lines::Split(rows) if rows.is_empty()));
    finish(&mut diff, job);
    assert_eq!(diff.status(), DiffProgress::Ready(Precision::Exact));
    assert_eq!(diff.layout(), DiffLayout::Split);
    assert_eq!(diff.lines().len(), 1);
    assert!(split(&diff).is_some());
}

/// 切り替えたあとに、その前に頼んだ計算の結果が届いても受け取らない（新しい結果だけ当てる）
#[test]
fn results_of_jobs_asked_before_a_switch_are_dropped() {
    let (mut diff, first) = Diff::new(side("前", "a\n"), side("後", "a\nb\n"));
    let second = diff.reverse();
    assert!(!diff.finish(first.clone().run()), "向きを逆にする前の結果");
    assert_eq!(diff.status(), DiffProgress::Computing);
    let third = diff.toggle_scope();
    assert!(!diff.finish(second.run()), "範囲を変える前の結果");
    assert!(diff.finish(third.clone().run()));
    assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
    // 受け取ったあとに同じ世代の結果が届いても、当て直すだけ（中身は同じ）
    assert!(diff.finish(third.run()));
    assert!(!diff.finish(first.run()));
    assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
}

#[test]
fn toggling_layout_keeps_counts() {
    let mut diff = diff("a\nb\n", "a\nc\nd\n");
    let counts = diff.counts();
    diff.toggle_layout();
    assert_eq!(diff.layout(), DiffLayout::Split);
    assert!(matches!(diff.lines(), Lines::Split(_)));
    assert_eq!(diff.counts(), counts);
    assert_eq!(&*diff.old().text, "a\nb\n");
    diff.toggle_layout();
    assert_eq!(diff.layout(), DiffLayout::Unified);
}

#[test]
fn all_scope_has_no_skipped_lines() {
    let old = (1..=20).fold(String::new(), |mut text, n| {
        text.push_str(&n.to_string());
        text.push('\n');
        text
    });
    let new = old.replace("10\n", "ten\n");
    let mut diff = diff(&old, &new);
    let skipped = |diff: &Diff| match diff.lines() {
        Lines::Unified(lines) => lines
            .iter()
            .filter(|line| matches!(line, UnifiedLine::Skipped(_)))
            .count(),
        Lines::Split(_) => 0,
    };
    assert_eq!(skipped(&diff), 2);
    let job = diff.toggle_scope();
    assert_eq!(diff.scope(), DiffScope::All);
    assert_eq!(diff.status(), DiffProgress::Computing);
    finish(&mut diff, job);
    assert_eq!(skipped(&diff), 0);
    // 20 行のうち 1 行が変わった: 19 行 + 削除 1 + 追加 1
    assert_eq!(diff.lines().len(), 21);
}

/// 行が広すぎて文字の印を付けきれなかったら、`Ready` にそのことを載せる（ツールバーの帯になる）
#[test]
fn a_diff_with_wide_lines_is_ready_with_partial_marks() {
    let wide = diff(
        &format!("1\n{}\n3\n", "a".repeat(2100)),
        &format!("1\n{}\n3\n", "b".repeat(2100)),
    );
    assert_eq!(wide.status(), DiffProgress::Ready(Precision::Coarse));
    let narrow = diff("1\na\n3\n", "1\nb\n3\n");
    assert_eq!(narrow.status(), DiffProgress::Ready(Precision::Exact));
}

/// 向きを逆にしても比べ直さない（比べた行の左右を入れ替える）。行の中の印を付けきれたかも、比べたときのまま
#[test]
fn reversing_does_not_compare_again() {
    let mut diff = diff("a\nb\nc\nd\n", "a\nc\nb\nd\n");
    let kinds = |diff: &Diff| -> Vec<(LineKind, String)> {
        let listing = unified(diff).unwrap_or_default();
        listing
            .lines()
            .iter()
            .zip(listing.text().split('\n'))
            .map(|(line, text)| (line.kind, text.to_string()))
            .collect()
    };
    let same = |text: &str| (LineKind::Same, text.to_string());
    let removed = |text: &str| (LineKind::Removed, text.to_string());
    let added = |text: &str| (LineKind::Added, text.to_string());
    assert_eq!(
        kinds(&diff),
        [same("a"), added("c"), same("b"), removed("c"), same("d")]
    );
    let job = diff.reverse();
    assert!(diff.finish(job.run()));
    assert_eq!(diff.status(), DiffProgress::Ready(Precision::Exact));
    assert_eq!(
        kinds(&diff),
        [same("a"), removed("c"), same("b"), added("c"), same("d")]
    );
}

#[test]
fn reverse_swaps_old_and_new_but_keeps_title_order() {
    let mut diff = diff("a\n", "a\nb\n");
    assert_eq!(diff.direction(), CompareDirection::LeftToRight);
    assert_eq!((diff.counts().added, diff.counts().removed), (1, 0));
    let job = diff.reverse();
    finish(&mut diff, job);
    assert_eq!(diff.direction(), CompareDirection::RightToLeft);
    assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
    assert_eq!(diff.old().title, "後");
    assert_eq!(
        (diff.left().title.as_str(), diff.right().title.as_str()),
        ("前", "後")
    );
    assert_eq!(diff.title(), "前 ↔ 後");
    // もう一度逆にすると元に戻る
    let job = diff.reverse();
    finish(&mut diff, job);
    assert_eq!(diff.direction(), CompareDirection::LeftToRight);
    assert_eq!((diff.counts().added, diff.counts().removed), (1, 0));
}

#[test]
fn unified_listing_has_kind_and_line_numbers() {
    let diff = diff("a\nbx\n", "a\nby\nc\n");
    let listing = unified(&diff).unwrap();
    assert_eq!(listing.text(), "a\nbx\nby\nc");
    let summary: Vec<_> = listing
        .lines()
        .iter()
        .map(|line| (line.kind, line.old, line.new))
        .collect();
    assert_eq!(
        summary,
        [
            (LineKind::Same, Some(1), Some(1)),
            (LineKind::Removed, Some(2), None),
            (LineKind::Added, None, Some(2)),
            (LineKind::Added, None, Some(3)),
        ]
    );
    // 変わった文字（x と y）の範囲は、テキスト全体のオフセット
    assert_eq!(listing.lines()[1].changed.as_slice().first(), Some(&(3..4)));
    assert_eq!(listing.lines()[2].changed.as_slice().first(), Some(&(6..7)));
}

/// 最後の改行の有無だけが違えば、最後の行を削除と追加にし、改行のない側に印の行を出す。
/// 増減は印を数えない。左右では印の相手側を空き行にする
#[test]
fn a_missing_final_newline_is_listed_with_a_marker() {
    let mut diff = diff("a\nb\n", "a\nb");
    assert!(!diff.is_identical());
    assert_eq!(
        diff.counts(),
        Counts {
            added: 1,
            removed: 1
        }
    );
    let listing = unified(&diff).unwrap();
    assert_eq!(listing.text(), "a\nb\nb\nNo newline at the end");
    let kinds: Vec<_> = listing
        .lines()
        .iter()
        .map(|line| (line.kind, line.old, line.new))
        .collect();
    assert_eq!(
        kinds,
        [
            (LineKind::Same, Some(1), Some(1)),
            (LineKind::Removed, Some(2), None),
            (LineKind::Added, None, Some(2)),
            (LineKind::NoNewline(DiffSide::New), None, None),
        ]
    );
    diff.toggle_layout();
    let (left, right) = split(&diff).unwrap();
    assert_eq!(left.text(), "a\nb\n");
    assert_eq!(right.text(), "a\nb\nNo newline at the end");
    assert_eq!(left.lines()[2].kind, LineKind::Filler);
    assert_eq!(right.lines()[2].kind, LineKind::NoNewline(DiffSide::New));
    // 日本語でも出す
    let japanese = match diff.listings(UiLanguage::Ja) {
        Some(Listings::Split { right, .. }) => right.text().to_string(),
        _ => String::new(),
    };
    assert_eq!(japanese, "a\nb\n最後に改行がありません");
    // 向きを逆にすると改行のない側は変更前になる（名前の並びはそのままなので、印は右に残る）
    let job = diff.reverse();
    finish(&mut diff, job);
    let (left, right) = split(&diff).unwrap();
    assert_eq!(left.lines()[2].kind, LineKind::Filler);
    assert_eq!(right.lines()[2].kind, LineKind::NoNewline(DiffSide::Old));
    assert_eq!(
        diff.counts(),
        Counts {
            added: 1,
            removed: 1
        }
    );
}

/// 変更箇所だけでも、印は最後の変更のまとまりに入る（省かない）
#[test]
fn the_marker_is_kept_when_showing_changes_only() {
    let old = (1..=20)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let new = old.clone();
    let old = old + "\n";
    let diff = diff(&old, &new);
    let listing = unified(&diff).unwrap();
    assert_eq!(
        listing.text(),
        "⋯ 16 lines\n17\n18\n19\n20\n20\nNo newline at the end"
    );
}

/// ステータスバーに出すファイルの行: 上下の変わらない行は変更後の行、片側にしかない行はその側の行（一覧の段ではない）。
/// 省いた印・空き行・最後の改行がない印は、ファイルの行でない
#[test]
fn the_file_line_is_the_line_in_the_file_of_the_row() {
    let file_lines = |listing: &Listing| -> Vec<Option<usize>> {
        listing.lines().iter().map(LineInfo::file_line).collect()
    };
    let mut diff = diff("x\na\nb\nc\n", "a\nB\nc\n");
    let listing = unified(&diff).unwrap();
    assert_eq!(listing.text(), "x\na\nb\nB\nc");
    assert_eq!(
        file_lines(&listing),
        [Some(1), Some(1), Some(3), Some(2), Some(3)]
    );
    diff.toggle_layout();
    let (left, right) = split(&diff).unwrap();
    assert_eq!(file_lines(&left), [Some(1), Some(2), Some(3), Some(4)]);
    assert_eq!(file_lines(&right), [None, Some(1), Some(2), Some(3)]);
    let no_newline = unified(&self::diff("a\nb\n", "a\nb")).unwrap();
    assert_eq!(file_lines(&no_newline), [Some(1), Some(2), Some(2), None]);
    let old = (1..=20).fold(String::new(), |mut text, n| {
        text.push_str(&n.to_string());
        text.push('\n');
        text
    });
    let skipped = unified(&self::diff(&old, &old.replace("20\n", "twenty\n"))).unwrap();
    assert_eq!(skipped.lines()[0].kind, LineKind::Skipped);
    assert_eq!(skipped.lines()[0].file_line(), None);
}

#[test]
fn split_listings_match_length_and_keep_sides_on_reverse() {
    let mut diff = diff("a\nb\n", "a\nb\nc\n");
    diff.toggle_layout();
    let (left, right) = split(&diff).unwrap();
    assert_eq!(left.lines().len(), right.lines().len());
    assert_eq!(left.text(), "a\nb\n");
    assert_eq!(right.text(), "a\nb\nc");
    assert_eq!(left.lines()[2].kind, LineKind::Filler);
    assert_eq!(right.lines()[2].kind, LineKind::Added);
    // 向きを逆にしても、左は「前」のテキスト（今度は c が削除として右に出る）
    let job = diff.reverse();
    finish(&mut diff, job);
    let (left, right) = split(&diff).unwrap();
    assert_eq!(left.text(), "a\nb\n");
    assert_eq!(right.lines()[2].kind, LineKind::Removed);
}

proptest::proptest! {
    /// 一覧のテキストの行と行ごとの情報は 1 対 1 で、変わった文字の範囲はその行の中の文字の境界にある
    #[test]
    fn listing_lines_match_line_info(
        old in "[abあ\n]{0,12}",
        new in "[abあ\n]{0,12}",
        split: bool,
        all: bool,
    ) {
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        if split { diff.toggle_layout(); }
        let job = if all { diff.toggle_scope() } else { job };
        proptest::prop_assert!(diff.finish(job.run()));
        let listings = match diff.listings(UiLanguage::En) {
            Some(Listings::Unified(listing)) => vec![listing],
            Some(Listings::Split { left, right }) => {
                proptest::prop_assert_eq!(left.lines().len(), right.lines().len());
                vec![left, right]
            }
            None => vec![],
        };
        proptest::prop_assert!(!listings.is_empty());
        for listing in listings {
            let lines: Vec<&str> = if listing.lines().is_empty() {
                Vec::new()
            } else {
                listing.text().split('\n').collect()
            };
            proptest::prop_assert_eq!(lines.len(), listing.lines().len());
            let mut start = 0;
            for (text, info) in lines.iter().zip(listing.lines()) {
                for range in &info.changed {
                    proptest::prop_assert!(start <= range.start && range.end <= start + text.len());
                    proptest::prop_assert!(listing.text().is_char_boundary(range.start));
                    proptest::prop_assert!(listing.text().is_char_boundary(range.end));
                }
                start += text.len() + 1;
            }
        }
    }

    /// ステータスバーに出すファイルの行（[`LineInfo::file_line`]）は、その段の側のファイルで、同じ中身の行を指す
    /// （上下・左右、変更箇所だけ・全行、逆向きでも）
    #[test]
    fn a_file_line_points_at_the_same_text_in_its_file(
        old in "[abあ\n]{0,12}",
        new in "[abあ\n]{0,12}",
        split: bool,
        all: bool,
        reversed: bool,
    ) {
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        if split { diff.toggle_layout(); }
        let job = if reversed { diff.reverse() } else { job };
        let job = if all { diff.toggle_scope() } else { job };
        proptest::prop_assert!(diff.finish(job.run()));
        let listings = match diff.listings(UiLanguage::En) {
            Some(Listings::Unified(listing)) => vec![listing],
            Some(Listings::Split { left, right }) => vec![left, right],
            None => vec![],
        };
        for listing in listings {
            for (text, info) in listing.text().split('\n').zip(listing.lines()) {
                let Some(line) = info.file_line() else {
                    continue;
                };
                let file = match info.new {
                    Some(_) => &diff.new_side().text,
                    None => &diff.old().text,
                };
                proptest::prop_assert_eq!(file.lines().nth(line - 1), Some(text));
            }
        }
    }

    /// 比べたあとに向きを逆にした差分（比べ直さない）: 増減は入れ替わり、同じ中身か・行の中の印を付けきれたかは
    /// 変わらない。一覧の行は、その段の側のファイルで同じ中身の行を指す。もう一度逆にすると元の一覧に戻る
    /// （計算を待つ間に範囲を行き来しても。上下・左右、変更箇所だけ・全行でも）
    #[test]
    fn reversing_a_compared_diff_twice_gives_it_back(
        old in "[abあ\n]{0,12}",
        new in "[abあ\n]{0,12}",
        split: bool,
        all: bool,
        scope_while_computing: bool,
    ) {
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        if split { diff.toggle_layout(); }
        proptest::prop_assert!(diff.finish(job.run()));
        if all {
            let job = diff.toggle_scope();
            proptest::prop_assert!(diff.finish(job.run()));
        }
        let before = diff.listings(UiLanguage::En);
        let counts = diff.counts();
        let (identical, status) = (diff.is_identical(), diff.status());
        let reverse = |diff: &mut Diff| {
            let mut job = diff.reverse();
            if scope_while_computing {
                let _ = diff.toggle_scope();
                job = diff.toggle_scope();
            }
            diff.finish(job.run())
        };
        proptest::prop_assert!(reverse(&mut diff));
        proptest::prop_assert_eq!(diff.counts(), Counts { added: counts.removed, removed: counts.added });
        proptest::prop_assert_eq!(diff.is_identical(), identical);
        proptest::prop_assert_eq!(diff.status(), status);
        let listings = match diff.listings(UiLanguage::En) {
            Some(Listings::Unified(listing)) => vec![listing],
            Some(Listings::Split { left, right }) => vec![left, right],
            None => vec![],
        };
        for listing in listings {
            for (text, info) in listing.text().split('\n').zip(listing.lines()) {
                let Some(line) = info.file_line() else {
                    continue;
                };
                let file = match info.new {
                    Some(_) => &diff.new_side().text,
                    None => &diff.old().text,
                };
                proptest::prop_assert_eq!(file.lines().nth(line - 1), Some(text));
            }
        }
        proptest::prop_assert!(reverse(&mut diff));
        proptest::prop_assert_eq!(diff.listings(UiLanguage::En), before);
    }
}

/// 最初からその向き・並べ方・範囲で作って計算した差分
fn built(
    old: &str,
    new: &str,
    direction: CompareDirection,
    layout: DiffLayout,
    scope: DiffScope,
) -> Diff {
    let (mut diff, _) = Diff::new(side("", old), side("", new));
    diff.direction = direction;
    diff.layout = layout;
    diff.scope = scope;
    let job = diff.recompute(None);
    finish(&mut diff, job);
    diff
}

proptest::proptest! {
    /// 並べ方を切り替えて持っている行から組み直したものは、最初からその並べ方で作ったものと同じ
    /// （逆にしたなら、最初からその並べ方で作ってから逆にしたものと同じ）
    #[test]
    fn toggled_layout_matches_building_in_that_layout(
        old in "[ab\n]{0,16}",
        new in "[ab\n]{0,16}",
        toggles in 1usize..4,
        all: bool,
        reversed: bool,
    ) {
        let mut toggled = diff(&old, &new);
        if all {
            let job = toggled.toggle_scope();
            finish(&mut toggled, job);
        }
        if reversed {
            let job = toggled.reverse();
            finish(&mut toggled, job);
        }
        for _ in 0..toggles { toggled.toggle_layout(); }
        let scope = if all { DiffScope::All } else { DiffScope::Changes };
        // 逆の向きで比べ直すと、同じ長さの並べ方の選び方が違いうるので、逆にするのは作ってから
        let mut fresh = built(&old, &new, CompareDirection::LeftToRight, toggled.layout(), scope);
        if reversed {
            let job = fresh.reverse();
            finish(&mut fresh, job);
        }
        proptest::prop_assert_eq!(toggled.lines(), fresh.lines());
        proptest::prop_assert_eq!(toggled.counts(), fresh.counts());
        proptest::prop_assert_eq!(toggled.is_identical(), fresh.is_identical());
        proptest::prop_assert_eq!(toggled.listings(UiLanguage::En), fresh.listings(UiLanguage::En));
    }
}

proptest::proptest! {
    /// 範囲を「すべての行」に切り替えた行は、最初から全行で比べた行と同じ。変更箇所だけに戻すと、最初の行に戻る
    /// （計算中に切り替えても。改行で終わらないテキスト・同じテキストでも）
    #[test]
    fn toggled_scope_matches_diffing_all_lines(
        old in "[ab\n]{0,24}",
        new in "[ab\n]{0,24}",
        before_finishing: bool,
    ) {
        use crate::transform::line_diff::{DEFAULT_CONTEXT, Unit, side_by_side};
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        diff.toggle_layout();
        if !before_finishing {
            proptest::prop_assert!(diff.finish(job.run()));
        }
        let job = diff.toggle_scope();
        proptest::prop_assert_eq!(diff.status(), DiffProgress::Computing);
        proptest::prop_assert!(diff.finish(job.run()));
        let all = side_by_side(&old, &new, usize::MAX, Unit::Grapheme);
        proptest::prop_assert_eq!(diff.lines(), Lines::Split(&all.rows));
        proptest::prop_assert_eq!(diff.status(), DiffProgress::Ready(all.precision));
        proptest::prop_assert_eq!(diff.counts(), line_diff::counts(&all.rows));
        proptest::prop_assert_eq!(diff.is_identical(), old == new);

        let job = diff.toggle_scope();
        proptest::prop_assert!(diff.finish(job.run()));
        let changes = side_by_side(&old, &new, DEFAULT_CONTEXT, Unit::Grapheme);
        proptest::prop_assert_eq!(diff.lines(), Lines::Split(&changes.rows));
        proptest::prop_assert_eq!(diff.counts(), line_diff::counts(&changes.rows));
    }
}

/// 切り替えの 1 つ（[`a_listing_made_with_the_job_is_the_same_as_one_made_on_demand`]）
#[derive(Debug, Clone, Copy)]
enum Switch {
    Layout,
    Scope,
    Reverse,
}

fn switches() -> impl proptest::strategy::Strategy<Value = Vec<(Switch, bool)>> {
    use proptest::prelude::*;
    let switch = prop_oneof![
        Just(Switch::Layout),
        Just(Switch::Scope),
        Just(Switch::Reverse)
    ];
    proptest::collection::vec((switch, any::<bool>()), 0..6)
}

proptest::proptest! {
    /// 計算と一緒に作った一覧も、並べ方を切り替えて裏で作り直した一覧も、その場で作った一覧（[`Diff::listings`]）と同じ。
    /// 作っている間に切り替えたら、作った一覧は受け取らない（どの切り替えを、計算を待つ間にしても済んだあとにしても）
    #[test]
    fn a_listing_made_with_the_job_is_the_same_as_one_made_on_demand(
        old in "[abあ\n]{0,12}",
        new in "[abあ\n]{0,12}",
        switches in switches(),
        japanese: bool,
    ) {
        let language = if japanese { UiLanguage::Ja } else { UiLanguage::En };
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        let mut pending = Some(job);
        let mut reshaping = None;
        for (switch, wait) in switches {
            // 前の切り替えのあとの計算・一覧づくりを済ませてから切り替えるか、待たずに切り替えるか
            if wait {
                if let Some(job) = pending.take() {
                    proptest::prop_assert!(diff.finish(job.listed_in(language).run()));
                }
                if let Some(job) = reshaping.take() {
                    proptest::prop_assert!(diff.accept_listings(ListingJob::run(job)));
                }
            }
            match switch {
                Switch::Layout => {
                    diff.toggle_layout();
                    // 作りかけの一覧は、並べ方が違うので受け取らない
                    if let Some(job) = reshaping.take() {
                        proptest::prop_assert!(!diff.accept_listings(ListingJob::run(job)));
                    }
                    reshaping = diff.listing_job(language);
                }
                Switch::Scope | Switch::Reverse => {
                    let job = match switch {
                        Switch::Scope => diff.toggle_scope(),
                        _ => diff.reverse(),
                    };
                    // 前に頼んだ計算と一覧づくりの結果は受け取らない
                    if let Some(stale) = pending.replace(job) {
                        proptest::prop_assert!(!diff.finish(stale.listed_in(language).run()));
                    }
                    if let Some(stale) = reshaping.take() {
                        proptest::prop_assert!(!diff.accept_listings(ListingJob::run(stale)));
                    }
                }
            }
        }
        if let Some(job) = pending.take() {
            proptest::prop_assert!(diff.finish(job.listed_in(language).run()));
        }
        if let Some(job) = reshaping.take() {
            proptest::prop_assert!(diff.accept_listings(ListingJob::run(job)));
        }
        let on_demand = diff.listings(language);
        proptest::prop_assert!(on_demand.is_some());
        proptest::prop_assert_eq!(diff.take_listings(language), on_demand.clone());
        // 取っておいた一覧を渡すのは 1 回だけ。そのあとはその場で作る
        proptest::prop_assert_eq!(diff.take_listings(language), on_demand);
    }
}

/// 裏で作った一覧は、作ったときの言語でなければ渡さず、その場で作り直す
#[test]
fn a_listing_in_another_language_is_made_again() {
    let old = (1..=20).fold(String::new(), |mut text, n| {
        text.push_str(&n.to_string());
        text.push('\n');
        text
    });
    let new = old.replace("10\n", "ten\n");
    let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
    assert!(diff.finish(job.listed_in(UiLanguage::Ja).run()));
    let text = |listings: Option<Listings>| match listings {
        Some(Listings::Unified(listing)) => listing.text().to_string(),
        _ => String::new(),
    };
    assert!(text(diff.take_listings(UiLanguage::En)).starts_with("⋯ 6 lines\n"));
    let _ = diff.toggle_scope();
    let job = diff.toggle_scope().listed_in(UiLanguage::Ja);
    assert!(diff.finish(job.run()));
    assert!(text(diff.take_listings(UiLanguage::Ja)).starts_with("⋯ 6 行\n"));
}

#[test]
fn identical_has_no_lines() {
    let diff = diff("a\n", "a\n");
    assert!(diff.is_identical());
    assert!(diff.lines().is_empty());
    let changed = super::tests::diff("a\n", "b\n");
    assert!(!changed.is_identical());
    assert!(!changed.lines().is_empty());
}

/// 変わっていない行をまとめた所は、まとめた行数を 1 行で見せる
#[test]
fn skipped_lines_are_shown_as_a_count() {
    let old = (1..=20)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let new = old.replacen("10\n", "x\n", 1);
    let diff = diff(&old, &new);
    let listing = unified(&diff).unwrap();
    let skipped: Vec<&str> = listing
        .text()
        .split('\n')
        .zip(listing.lines())
        .filter(|(_, line)| line.kind == LineKind::Skipped)
        .map(|(text, _)| text)
        .collect();
    assert_eq!(skipped, ["⋯ 6 lines", "⋯ 7 lines"]);
}

// セルごとに比べる（CSV / TSV どうし）

/// 1 行ずつのテキストを比べて、変更前の行・変更後の行の変わった所（行の中の文字列）を返す
fn changed_parts(old: &str, new: &str, granularity: Granularity) -> (Vec<String>, Vec<String>) {
    let (mut diff, job) = Diff::with_granularity(side("前", old), side("後", new), granularity);
    finish(&mut diff, job);
    let listing = unified(&diff).unwrap();
    let parts = |kind: LineKind| -> Vec<String> {
        listing
            .lines()
            .iter()
            .filter(|line| line.kind == kind)
            .flat_map(|line| &line.changed)
            .map(|range| listing.text()[range.clone()].to_string())
            .collect()
    };
    (parts(LineKind::Removed), parts(LineKind::Added))
}

fn parts(old: &[&str], new: &[&str]) -> (Vec<String>, Vec<String>) {
    let owned = |parts: &[&str]| parts.iter().map(ToString::to_string).collect();
    (owned(old), owned(new))
}

const CSV: Granularity = Granularity::Cells(Delimiter::Comma);
const TSV: Granularity = Granularity::Cells(Delimiter::Tab);

/// セルごとに比べるのは、比べる 2 つがどちらも同じ区切り文字の文書のときだけ
#[test]
fn cells_are_compared_only_between_documents_with_the_same_delimiter() {
    let (comma, tab) = (Some(Delimiter::Comma), Some(Delimiter::Tab));
    assert_eq!(Granularity::between(comma, comma), CSV);
    assert_eq!(Granularity::between(tab, tab), TSV);
    for (old, new) in [
        (comma, tab),
        (tab, comma),
        (comma, None),
        (None, tab),
        (None, None),
    ] {
        assert_eq!(Granularity::between(old, new), Granularity::Characters);
    }
}

/// CSV / TSV どうしの差分は、表のタブと同じく `csv.soft_wrap` で折り返す（既定は折り返さない）。
/// ほかは `editor.soft_wrap`（既定は折り返す）。利用者が選んだものは、どちらでも設定より優先する
#[test]
fn csv_and_tsv_diffs_wrap_by_the_csv_setting() {
    let mut config = AppConfig::default();
    let text = Diff::new(side("前", "a\n"), side("後", "b\n")).0;
    let tables = [CSV, TSV].map(|granularity| {
        Diff::with_granularity(side("前", "a\n"), side("後", "b\n"), granularity).0
    });
    let follow = Override::FollowConfig;
    let small = TextSize::Ordinary;
    assert!(text.soft_wraps(follow, &config, small));
    for table in &tables {
        assert!(
            !table.soft_wraps(follow, &config, small),
            "表は既定で折り返さない"
        );
        assert!(
            table.soft_wraps(Override::On, &config, small),
            "ボタンで折り返せる"
        );
    }
    config.csv.soft_wrap = true;
    config.editor.soft_wrap = false;
    assert!(!text.soft_wraps(follow, &config, small));
    assert!(text.soft_wraps(Override::On, &config, small));
    for table in &tables {
        assert!(table.soft_wraps(follow, &config, small));
        assert!(!table.soft_wraps(Override::Off, &config, small));
    }
}

/// 大きい一覧（[`LARGE_TEXT_BYTES`] を超える）は、設定が折り返すでも、ボタンで折り返しを選んでいても、作るときは
/// 折り返さない（切り替えるたびに作り直すので）。普通の大きさの一覧には、選んだものが当たる
#[test]
fn a_large_listing_is_built_without_wrapping() {
    let mut config = AppConfig::default();
    config.csv.soft_wrap = true;
    let text = Diff::new(side("前", "a\n"), side("後", "b\n")).0;
    let table = Diff::with_granularity(side("前", "a\n"), side("後", "b\n"), CSV).0;
    let at_the_limit = "a".repeat(LARGE_TEXT_BYTES);
    let over_the_limit = format!("{at_the_limit}a");
    let follow = Override::FollowConfig;
    for diff in [&text, &table] {
        assert!(diff.soft_wraps(follow, &config, TextSize::of(&at_the_limit)));
        assert!(!diff.soft_wrap_off_for_size(follow, &config, TextSize::of(&at_the_limit)));
        assert!(!diff.soft_wraps(follow, &config, TextSize::of(&over_the_limit)));
        assert!(diff.soft_wrap_off_for_size(follow, &config, TextSize::of(&over_the_limit)));
        assert!(!diff.soft_wraps(Override::On, &config, TextSize::Large));
        assert!(diff.soft_wrap_off_for_size(Override::On, &config, TextSize::Large));
        assert!(diff.soft_wraps(Override::On, &config, TextSize::Ordinary));
        assert!(!diff.soft_wrap_off_for_size(Override::Off, &config, TextSize::Large));
        assert!(!diff.soft_wraps(Override::Off, &config, TextSize::Ordinary));
    }
    // 設定がもともと折り返さないなら、大きさのせいで折り返さないのではない（表は csv.soft_wrap）。
    // 選んでいれば、大きさのせいで折り返さない
    config.editor.soft_wrap = false;
    assert!(!text.soft_wrap_off_for_size(follow, &config, TextSize::Large));
    assert!(text.soft_wrap_off_for_size(Override::On, &config, TextSize::Large));
    assert!(table.soft_wrap_off_for_size(follow, &config, TextSize::Large));
    config.csv.soft_wrap = false;
    assert!(!table.soft_wrap_off_for_size(follow, &config, TextSize::Large));
}

/// CSV どうしでは、変わったセルを丸ごと、足したセルを区切り文字ごと。ふつうの比べ方（文字ごと）は今までどおり
#[test]
fn csv_lines_are_compared_by_cells() {
    let (old, new) = (
        "id,name,city\n1,alice,tokyo\n",
        "id,name,city\n1,alike,tokyo\n",
    );
    assert_eq!(changed_parts(old, new, CSV), parts(&["alice"], &["alike"]));
    assert_eq!(
        changed_parts(old, new, Granularity::Characters),
        parts(&["c"], &["k"])
    );
    // 列を途中に足した行: 足したセルと区切り文字だけ（後ろのセルは変わっていない）
    assert_eq!(
        changed_parts("1,alice,tokyo\n", "1,alice,30,tokyo\n", CSV),
        parts(&[], &["30,"])
    );
    // 列を消した行
    assert_eq!(
        changed_parts("1,alice,30,tokyo\n", "1,alice,tokyo\n", CSV),
        parts(&["30,"], &[])
    );
    // 全角・行末の空のセル（続けて変わったセルは、あいだの区切り文字ごと）
    assert_eq!(
        changed_parts("1,東京,\n", "1,大阪,済\n", CSV),
        parts(&["東京,"], &["大阪,済"])
    );
}

/// `Diff::new` は文字ごとに比べる
#[test]
fn a_plain_diff_compares_by_characters() {
    let (old, new) = ("1,alice,tokyo\n", "1,alike,tokyo\n");
    let (mut plain, job) = Diff::new(side("前", old), side("後", new));
    finish(&mut plain, job);
    let (mut characters, job) =
        Diff::with_granularity(side("前", old), side("後", new), Granularity::Characters);
    finish(&mut characters, job);
    assert_eq!(plain.lines(), characters.lines());
    let listing = unified(&plain).unwrap();
    let marked: Vec<&str> = listing.lines()[0]
        .changed
        .iter()
        .map(|range| &listing.text()[range.clone()])
        .collect();
    assert_eq!(marked, ["c"]);
}

/// クォートの中の区切り文字と `""` は、セルの中身（表の読み方と同じ）
#[test]
fn quoted_delimiters_and_escaped_quotes_stay_inside_a_cell() {
    assert_eq!(
        changed_parts("1,\"a,b\",x\n", "1,\"a,c\",x\n", CSV),
        parts(&["\"a,b\""], &["\"a,c\""])
    );
    assert_eq!(
        changed_parts(
            "1,\"say \"\"hi\"\", ok\",x\n",
            "1,\"say \"\"yo\"\", ok\",x\n",
            CSV
        ),
        parts(&["\"say \"\"hi\"\", ok\""], &["\"say \"\"yo\"\", ok\""])
    );
    // クォートの中の区切り文字は、足した列にならない
    assert_eq!(
        changed_parts("\"a,b\",x\n", "\"a,b\",y,x\n", CSV),
        parts(&[], &["y,"])
    );
}

/// TSV はタブで分ける（`,` はセルの中身）
#[test]
fn tsv_lines_are_compared_by_tab_separated_cells() {
    assert_eq!(
        changed_parts("1\ta,b\ttokyo\n", "1\ta,c\tosaka\tx\n", TSV),
        parts(&["a,b\ttokyo"], &["a,c\tosaka\tx"])
    );
    assert_eq!(
        changed_parts("1\ta,b\ttokyo\n", "1\ta,b\t30\ttokyo\n", TSV),
        parts(&[], &["30\t"])
    );
}

/// クォートが行の中で閉じない行（セルの中の改行）のある対は、その対だけ文字ごとに比べる
#[test]
fn a_pair_with_an_unclosed_quote_falls_back_to_characters() {
    let (old, new) = ("1,\"abc\n2,xyz,p\n", "1,\"abd\n2,xyw,p\n");
    assert_eq!(
        changed_parts(old, new, CSV),
        parts(&["c", "xyz"], &["d", "xyw"])
    );
    // 片方だけ閉じていなくても
    assert_eq!(
        changed_parts("1,\"abc\"\n", "1,\"abd\n", CSV),
        parts(&["c\""], &["d"])
    );
}

/// セルの中の改行の続きの行（クォートを閉じる行）は、前の行を見ずにその 1 行だけでセルに分ける。1 行だけで読んで
/// クォートが開いたままにならなければ、セルの中身の続きもセルに分けて比べる（`b,x",d` を `b` `x"` `d` に分けて、
/// `x"` だけを変わった所にする。表としては `"a↵b,x"` が 1 つのセル）。変わった所は、変わったセルの中に収まる
#[test]
fn a_continuation_line_is_split_into_cells_by_itself() {
    assert_eq!(
        changed_parts("1,\"a\nb,c\",d\n", "1,\"a\nb,x\",d\n", CSV),
        parts(&["c\""], &["x\""])
    );
    // 続きの行のあとのセルが変われば、そのセルだけ
    assert_eq!(
        changed_parts("1,\"a\nb\",c,d\n", "1,\"a\nb\",c,e\n", CSV),
        parts(&["d"], &["e"])
    );
}

/// 範囲・並べ方・向きを切り替えても、セルごとのまま
#[test]
fn toggling_keeps_comparing_by_cells() {
    let (old, new) = ("1,alice,tokyo\n", "1,alike,osaka\n");
    let (mut diff, job) = Diff::with_granularity(side("前", old), side("後", new), CSV);
    finish(&mut diff, job);
    let pairs = |side: &SplitHalf| -> Vec<(usize, usize)> {
        side.changed
            .iter()
            .map(|range| (range.start, range.end))
            .collect()
    };
    // 変わった所（始まりと終わり）を、行ごとに
    let highlights = |diff: &Diff| -> Vec<Vec<(usize, usize)>> {
        match diff.lines() {
            Lines::Unified(lines) => lines
                .iter()
                .filter_map(|line| match line {
                    UnifiedLine::Removed(side) | UnifiedLine::Added(side) => Some(pairs(side)),
                    _ => None,
                })
                .collect(),
            Lines::Split(rows) => rows
                .iter()
                .filter_map(|row| match row {
                    Row::Changed(pair) => pair.left().map(pairs),
                    _ => None,
                })
                .collect(),
        }
    };
    assert_eq!(highlights(&diff), [[(2, 13)], [(2, 13)]]);
    let job = diff.toggle_scope();
    finish(&mut diff, job);
    assert_eq!(highlights(&diff), [[(2, 13)], [(2, 13)]]);
    diff.toggle_layout();
    assert_eq!(highlights(&diff), [[(2, 13)]]);
    let job = diff.reverse();
    finish(&mut diff, job);
    assert_eq!(highlights(&diff), [[(2, 13)]]);
}

proptest::proptest! {
    /// 1 行をセルに分けた結果は、表の索引（テキスト全体を読んだもの）のその行のセルと同じ。
    /// セルの中に改行のないテキストで確かめる（クォートがすべて閉じていて、表の行とテキストの行が合う）
    #[test]
    fn splitting_a_line_agrees_with_the_sheet(text in "[ab\",\t\n]{0,24}", tab: bool) {
        use crate::sheet::{CellPos, Quotes, Sheet};
        let delimiter = if tab { Delimiter::Tab } else { Delimiter::Comma };
        let sheet = Sheet::parse(&text, delimiter);
        let lines: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
        if sheet.quotes() == Quotes::Closed && sheet.row_count() == lines.len() {
            for (row, line) in lines.iter().enumerate() {
                let start = sheet.row_start(row).unwrap();
                let expected: Vec<Range<usize>> = (0..sheet.row_cell_count(row))
                    .map(|column| {
                        let cell = sheet.cell_range(CellPos::new(row, column)).unwrap();
                        cell.start - start..cell.end - start
                    })
                    .collect();
                proptest::prop_assert_eq!(sheet::line_cells(line, delimiter), Some(expected));
            }
        }
    }

    /// セルに分けた範囲は、区切り文字 1 つをはさんで行を覆う。クォートが閉じない行は分けない
    #[test]
    fn cells_of_a_line_cover_it_with_single_delimiters(line in "[ab\"あ,\t]{0,16}", tab: bool) {
        let delimiter = if tab { Delimiter::Tab } else { Delimiter::Comma };
        if let Some(cells) = sheet::line_cells(&line, delimiter) {
            let joined: Vec<&str> = cells.iter().map(|cell| &line[cell.clone()]).collect();
            proptest::prop_assert_eq!(joined.join(delimiter.as_str()), line.clone());
            proptest::prop_assert_eq!(cells.first().map(|cell| cell.start), Some(0));
            for pair in cells.windows(2) {
                proptest::prop_assert_eq!(pair[0].end + 1, pair[1].start);
            }
        } else {
            proptest::prop_assert_eq!(
                crate::sheet::Sheet::parse(&line, delimiter).quotes(),
                crate::sheet::Quotes::Unclosed
            );
        }
    }

    /// CSV どうしの差分でも、変わった所の範囲は一覧の行の中に収まり、昇順で重ならず、文字の境目にある
    /// （クォートが閉じない行で文字ごとに戻る対も含む）
    #[test]
    fn cell_highlights_stay_inside_their_lines(
        old in "[ab\"あ,\n]{0,24}",
        new in "[ab\"あ,\n]{0,24}",
        split: bool,
    ) {
        let (mut diff, job) = Diff::with_granularity(side("前", &old), side("後", &new), CSV);
        finish(&mut diff, job);
        if split {
            diff.toggle_layout();
        }
        let listings = match diff.listings(UiLanguage::En).unwrap() {
            Listings::Unified(listing) => vec![listing],
            Listings::Split { left, right } => vec![left, right],
        };
        for listing in listings {
            let text = listing.text();
            let mut start = 0;
            for (line, info) in text.split('\n').zip(listing.lines()) {
                let end = start + line.len();
                let mut from = start;
                for range in &info.changed {
                    proptest::prop_assert!(from <= range.start && range.start < range.end && range.end <= end);
                    proptest::prop_assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
                    from = range.end;
                }
                start = end + 1;
            }
        }
    }
}
