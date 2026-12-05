use super::*;

fn side(title: &str, text: &str) -> Side {
    Side {
        title: title.to_string(),
        text: Arc::from(text),
    }
}

/// 計算し終えた差分
fn diff(old: &str, new: &str) -> Diff {
    let (mut diff, job) = Diff::new(side("前", old), side("後", new));
    assert!(diff.finish(job.run(None)));
    diff
}

/// 頼んだ計算をすぐに済ませる
fn finish(diff: &mut Diff, job: Job) {
    assert!(diff.finish(job.run(None)));
}

/// もう過ぎた上限の時刻（すぐに打ち切る）
fn past() -> Instant {
    let now = Instant::now();
    now.checked_sub(Duration::from_secs(1)).unwrap_or(now)
}

fn unified(diff: &Diff) -> Option<Listing> {
    match diff.listings(Language::En)? {
        Listings::Unified(listing) => Some(listing),
        Listings::Split { .. } => None,
    }
}

fn split(diff: &Diff) -> Option<(Listing, Listing)> {
    match diff.listings(Language::En)? {
        Listings::Split { left, right } => Some((left, right)),
        Listings::Unified(_) => None,
    }
}

#[test]
fn starts_unified_with_changes_only() {
    let diff = diff("a\nb\n", "a\nc\n");
    assert_eq!(diff.layout(), Layout::Unified);
    assert_eq!(diff.scope(), Scope::Changes);
    assert_eq!(diff.status(), Status::Ready(Precision::Exact));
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

/// 作った直後は計算中で、行も一覧もない。結果を受け取ると出る
#[test]
fn computing_until_the_job_is_finished() {
    let (mut diff, job) = Diff::new(side("前", "a\n"), side("後", "b\n"));
    assert_eq!(diff.status(), Status::Computing);
    assert!(diff.lines().is_empty());
    assert_eq!(diff.listings(Language::En), None);
    assert_eq!(diff.counts(), Counts::default());
    assert!(!diff.is_identical());
    assert_eq!(diff.title(), "前 ↔ 後");
    // 計算中に並べ方を変えたら、結果をその並べ方で受け取る
    diff.toggle_layout();
    assert!(matches!(diff.lines(), Lines::Split(rows) if rows.is_empty()));
    finish(&mut diff, job);
    assert_eq!(diff.status(), Status::Ready(Precision::Exact));
    assert_eq!(diff.layout(), Layout::Split);
    assert_eq!(diff.lines().len(), 1);
    assert!(split(&diff).is_some());
}

/// 切り替えたあとに、その前に頼んだ計算の結果が届いても受け取らない（新しい結果だけ当てる）
#[test]
fn results_of_jobs_asked_before_a_switch_are_dropped() {
    let (mut diff, first) = Diff::new(side("前", "a\n"), side("後", "a\nb\n"));
    let second = diff.reverse();
    assert!(
        !diff.finish(first.clone().run(None)),
        "向きを逆にする前の結果"
    );
    assert_eq!(diff.status(), Status::Computing);
    let third = diff.toggle_scope();
    assert!(!diff.finish(second.run(None)), "範囲を変える前の結果");
    assert!(diff.finish(third.clone().run(None)));
    assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
    // 受け取ったあとに同じ世代の結果が届いても、当て直すだけ（中身は同じ）
    assert!(diff.finish(third.run(None)));
    assert!(!diff.finish(first.run(None)));
    assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
}

/// 上限の時刻を過ぎた計算は粗いと知らせる
#[test]
fn a_job_past_its_deadline_is_marked_coarse() {
    let (mut diff, job) = Diff::new(side("前", "a\nb\nc\n"), side("後", "a\nc\nd\n"));
    assert!(diff.finish(job.run(Some(past()))));
    assert_eq!(diff.status(), Status::Ready(Precision::Coarse));
    // 変わった所（b c → c d）をまとめて置き換える
    assert_eq!(
        unified(&diff).map(|listing| listing.text().to_string()),
        Some("a\nb\nc\nc\nd".to_string())
    );
}

#[test]
fn toggling_layout_keeps_counts() {
    let mut diff = diff("a\nb\n", "a\nc\nd\n");
    let counts = diff.counts();
    diff.toggle_layout();
    assert_eq!(diff.layout(), Layout::Split);
    assert!(matches!(diff.lines(), Lines::Split(_)));
    assert_eq!(diff.counts(), counts);
    assert_eq!(&*diff.old().text, "a\nb\n");
    diff.toggle_layout();
    assert_eq!(diff.layout(), Layout::Unified);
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
    assert_eq!(diff.scope(), Scope::All);
    assert_eq!(diff.status(), Status::Computing);
    finish(&mut diff, job);
    assert_eq!(skipped(&diff), 0);
    // 20 行のうち 1 行が変わった: 19 行 + 削除 1 + 追加 1
    assert_eq!(diff.lines().len(), 21);
}

#[test]
fn reverse_swaps_old_and_new_but_keeps_title_order() {
    let mut diff = diff("a\n", "a\nb\n");
    assert_eq!(diff.direction(), Direction::LeftToRight);
    assert_eq!((diff.counts().added, diff.counts().removed), (1, 0));
    let job = diff.reverse();
    finish(&mut diff, job);
    assert_eq!(diff.direction(), Direction::RightToLeft);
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
    assert_eq!(diff.direction(), Direction::LeftToRight);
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
    assert_eq!(
        listing.lines()[1].highlights.as_slice().first(),
        Some(&(3..4))
    );
    assert_eq!(
        listing.lines()[2].highlights.as_slice().first(),
        Some(&(6..7))
    );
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
            (LineKind::NoNewline(Version::New), None, None),
        ]
    );
    diff.toggle_layout();
    let (left, right) = split(&diff).unwrap();
    assert_eq!(left.text(), "a\nb\n");
    assert_eq!(right.text(), "a\nb\nNo newline at the end");
    assert_eq!(left.lines()[2].kind, LineKind::Filler);
    assert_eq!(right.lines()[2].kind, LineKind::NoNewline(Version::New));
    // 日本語でも出す
    let japanese = match diff.listings(Language::Ja) {
        Some(Listings::Split { right, .. }) => right.text().to_string(),
        _ => String::new(),
    };
    assert_eq!(japanese, "a\nb\n最後に改行がありません");
    // 向きを逆にすると改行のない側は変更前になる（名前の並びはそのままなので、印は右に残る）
    let job = diff.reverse();
    finish(&mut diff, job);
    let (left, right) = split(&diff).unwrap();
    assert_eq!(left.lines()[2].kind, LineKind::Filler);
    assert_eq!(right.lines()[2].kind, LineKind::NoNewline(Version::Old));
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
    /// 一覧のテキストの行と行ごとの情報は 1 対 1 で、変わった文字の範囲はその行の中の文字の境界にある（粗い差分でも）
    #[test]
    fn listing_lines_match_line_info(
        old in "[abあ\n]{0,12}",
        new in "[abあ\n]{0,12}",
        split: bool,
        all: bool,
        coarse: bool,
    ) {
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        if split { diff.toggle_layout(); }
        let job = if all { diff.toggle_scope() } else { job };
        proptest::prop_assert!(diff.finish(job.run(coarse.then(past))));
        let listings = match diff.listings(Language::En) {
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
                for range in &info.highlights {
                    proptest::prop_assert!(start <= range.start && range.end <= start + text.len());
                    proptest::prop_assert!(listing.text().is_char_boundary(range.start));
                    proptest::prop_assert!(listing.text().is_char_boundary(range.end));
                }
                start += text.len() + 1;
            }
        }
    }
}

/// 最初からその向き・並べ方・範囲で作って計算した差分
fn built(old: &str, new: &str, direction: Direction, layout: Layout, scope: Scope) -> Diff {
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
    #[test]
    fn toggled_layout_matches_building_from_scratch(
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
        let (first, second) = if reversed { (&new, &old) } else { (&old, &new) };
        let scope = if all { Scope::All } else { Scope::Changes };
        let fresh = built(first, second, toggled.direction(), toggled.layout(), scope);
        proptest::prop_assert_eq!(toggled.lines(), fresh.lines());
        proptest::prop_assert_eq!(toggled.counts(), fresh.counts());
        proptest::prop_assert_eq!(toggled.is_identical(), fresh.is_identical());
        proptest::prop_assert_eq!(toggled.listings(Language::En), fresh.listings(Language::En));
    }
}

proptest::proptest! {
    /// 範囲を「すべての行」に切り替えた行は、最初から全行で比べた行と同じ。変更箇所だけに戻すと、最初の行に戻る
    /// （計算中に切り替えても。改行で終わらないテキスト・同じテキスト・粗い差分でも）
    #[test]
    fn toggled_scope_matches_diffing_all_lines(
        old in "[ab\n]{0,24}",
        new in "[ab\n]{0,24}",
        before_finishing: bool,
        coarse: bool,
    ) {
        use crate::transform::line_diff::{DEFAULT_CONTEXT, side_by_side};
        let deadline = coarse.then(past);
        let (mut diff, job) = Diff::new(side("前", &old), side("後", &new));
        diff.toggle_layout();
        if !before_finishing {
            proptest::prop_assert!(diff.finish(job.run(deadline)));
        }
        let job = diff.toggle_scope();
        proptest::prop_assert_eq!(diff.status(), Status::Computing);
        proptest::prop_assert!(diff.finish(job.run(deadline)));
        let all = side_by_side(&old, &new, usize::MAX, deadline);
        proptest::prop_assert_eq!(diff.lines(), Lines::Split(&all.rows));
        proptest::prop_assert_eq!(diff.status(), Status::Ready(all.precision));
        proptest::prop_assert_eq!(diff.counts(), line_diff::counts(&all.rows));
        proptest::prop_assert_eq!(diff.is_identical(), old == new);

        let job = diff.toggle_scope();
        proptest::prop_assert!(diff.finish(job.run(deadline)));
        let changes = side_by_side(&old, &new, DEFAULT_CONTEXT, deadline);
        proptest::prop_assert_eq!(diff.lines(), Lines::Split(&changes.rows));
        proptest::prop_assert_eq!(diff.counts(), line_diff::counts(&changes.rows));
    }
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
