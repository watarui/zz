//! 差分ビューアの状態（比べる 2 つのテキスト・並べ方・どこまで出すか）。
//!
//! 計算は [`crate::transform::line_diff`]。ここは表示の切り替えを持ち、切り替えたら行を作り直す。
//! 行はテキストと切り替えだけで決まるので、作り直した結果を持っておく（描くたびに計算しない）。
//! 並べ方（上下 / 左右）の切り替えは、持っている左右の行（[`Row`]）から組み直す（差分は取り直さない）。
//! 入力は切り替えだけで、外にしてほしいことはないので、`Command` は返さない。

use std::ops::Range;
use std::sync::Arc;

use crate::i18n::Language;
use crate::transform::line_diff::{self, Counts, Row, Side as LineSide, UnifiedLine};

/// 並べ方（GitHub と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// 上下に（削除した行の下に追加した行）
    Unified,
    /// 左右に（左が変更前、右が変更後）
    Split,
}

/// どこまで出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// 変更の前後の数行だけ（それ以外はまとめて省く）
    Changes,
    /// 全行
    All,
}

/// 比べる向き。画面では名前の並び（左・右）は変えず、矢印の向きで示す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// 左が変更前、右が変更後（`左 → 右`）
    LeftToRight,
    /// 右が変更前、左が変更後（`左 ← 右`）
    RightToLeft,
}

/// 比べるテキストの片方
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// タブなどに出す名前
    pub title: String,
    /// 全文（タブの版ごとの写しをそのまま共有する。写さない）
    pub text: Arc<str>,
}

/// 描く行。並べ方ごとに行の形が違うので sum type にした
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lines<'a> {
    Unified(&'a [UnifiedLine]),
    Split(&'a [Row]),
}

/// 今の並べ方の行の形。左右なら [`Diff`] の持つ [`Row`] をそのまま描くので、上下のときだけ組み直した行を持つ
#[derive(Debug, Clone)]
enum Shape {
    Unified(Vec<UnifiedLine>),
    Split,
}

impl Shape {
    fn new(rows: &[Row], layout: Layout) -> Self {
        match layout {
            Layout::Unified => Self::Unified(line_diff::unified(rows)),
            Layout::Split => Self::Split,
        }
    }
}

impl Lines<'_> {
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Unified(lines) => lines.len(),
            Self::Split(rows) => rows.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 差分の 1 行の種類（色と記号を決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
    /// 変わっていない行を省いた印
    Skipped,
    /// 左右に並べたとき、相手側にしかない行の場所を空けておく行
    Filler,
}

/// [`Listing`] の 1 行の情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineInfo {
    pub kind: LineKind,
    /// 変更前の行番号（1 始まり）
    pub old: Option<usize>,
    /// 変更後の行番号（1 始まり）
    pub new: Option<usize>,
    /// 変わった文字の範囲（[`Listing::text`] のバイトオフセット）
    pub highlights: Vec<Range<usize>>,
}

/// 差分を、エディタにそのまま入れられる 1 枚のテキストと、行ごとの情報にしたもの。
///
/// テキストの行と `lines` は 1 対 1 に対応する（`lines.len()` はテキストの行数と同じ）。
/// 作る関数からしか作れないので、この対応は常に成り立つ。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    text: String,
    lines: Vec<LineInfo>,
}

impl Listing {
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn lines(&self) -> &[LineInfo] {
        &self.lines
    }

    fn push(&mut self, kind: LineKind, old: Option<usize>, new: Option<usize>, text: &str) {
        self.push_with(kind, old, new, text, &[]);
    }

    fn push_with(
        &mut self,
        kind: LineKind,
        old: Option<usize>,
        new: Option<usize>,
        text: &str,
        highlights: &[Range<usize>],
    ) {
        if !self.lines.is_empty() {
            self.text.push('\n');
        }
        let start = self.text.len();
        self.text.push_str(text);
        self.lines.push(LineInfo {
            kind,
            old,
            new,
            highlights: highlights
                .iter()
                .map(|range| start + range.start..start + range.end)
                .collect(),
        });
    }

    fn push_removed(&mut self, side: &LineSide) {
        self.push_with(
            LineKind::Removed,
            Some(side.number),
            None,
            &side.text,
            &side.highlights,
        );
    }

    fn push_added(&mut self, side: &LineSide) {
        self.push_with(
            LineKind::Added,
            None,
            Some(side.number),
            &side.text,
            &side.highlights,
        );
    }

    fn push_skipped(&mut self, count: usize, language: Language) {
        let text = crate::message!("⋯ {} lines", count).render(language);
        self.push(LineKind::Skipped, None, None, &text);
    }

    /// 上下に並べる: 削除した行の下に追加した行
    fn unified(lines: &[UnifiedLine], language: Language) -> Self {
        let mut listing = Self::default();
        for line in lines {
            match line {
                UnifiedLine::Same { old, new, text } => {
                    listing.push(LineKind::Same, Some(*old), Some(*new), text);
                }
                UnifiedLine::Removed(side) => listing.push_removed(side),
                UnifiedLine::Added(side) => listing.push_added(side),
                UnifiedLine::Skipped(count) => listing.push_skipped(*count, language),
            }
        }
        listing
    }

    /// 左右に並べる: 変更前と変更後を、同じ行数になるよう空の行で埋めて返す
    fn split(rows: &[Row], language: Language) -> (Self, Self) {
        let (mut old_side, mut new_side) = (Self::default(), Self::default());
        for row in rows {
            match row {
                Row::Same { old, new, text } => {
                    old_side.push(LineKind::Same, Some(*old), None, text);
                    new_side.push(LineKind::Same, None, Some(*new), text);
                }
                Row::Changed(pair) => {
                    match pair.left() {
                        Some(side) => old_side.push_removed(side),
                        None => old_side.push(LineKind::Filler, None, None, ""),
                    }
                    match pair.right() {
                        Some(side) => new_side.push_added(side),
                        None => new_side.push(LineKind::Filler, None, None, ""),
                    }
                }
                Row::Skipped(count) => {
                    old_side.push_skipped(*count, language);
                    new_side.push_skipped(*count, language);
                }
            }
        }
        (old_side, new_side)
    }
}

/// 画面に出す差分（並べ方ごと）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listings {
    Unified(Listing),
    /// 画面の左と右（[`Diff::left`] と [`Diff::right`] の側）
    Split {
        left: Listing,
        right: Listing,
    },
}

#[derive(Debug, Clone)]
pub struct Diff {
    old: Side,
    new: Side,
    direction: Direction,
    scope: Scope,
    /// 左右に並べた行（`scope` の範囲）。並べ方を切り替えても取り直さない
    rows: Vec<Row>,
    shape: Shape,
    counts: Counts,
    /// 同じ中身か（作るときに 1 回だけ比べる。ツールバーを描くたびに全文を比べない）
    identical: bool,
}

impl Diff {
    /// `old`（変更前）と `new`（変更後）を比べる。最初は上下に、変更箇所だけを出す
    #[must_use]
    pub fn new(old: Side, new: Side) -> Self {
        Self::build(
            old,
            new,
            Direction::LeftToRight,
            Layout::Unified,
            Scope::Changes,
        )
    }

    fn build(old: Side, new: Side, direction: Direction, layout: Layout, scope: Scope) -> Self {
        let context = match scope {
            Scope::Changes => line_diff::DEFAULT_CONTEXT,
            Scope::All => usize::MAX,
        };
        let rows = line_diff::side_by_side(&old.text, &new.text, context);
        let counts = line_diff::counts(&rows);
        let shape = Shape::new(&rows, layout);
        let identical = old.text == new.text;
        Self {
            old,
            new,
            direction,
            scope,
            rows,
            shape,
            counts,
            identical,
        }
    }

    /// 並べ方を切り替える（持っている行から組み直す。差分は取り直さない）
    pub fn toggle_layout(&mut self) {
        let layout = match self.layout() {
            Layout::Unified => Layout::Split,
            Layout::Split => Layout::Unified,
        };
        self.shape = Shape::new(&self.rows, layout);
    }

    /// 変更箇所だけ / 全行を切り替える
    pub fn toggle_scope(&mut self) {
        let scope = match self.scope {
            Scope::Changes => Scope::All,
            Scope::All => Scope::Changes,
        };
        self.rebuild(self.layout(), scope);
    }

    /// 比べる向きを逆にする（変更前と変更後を入れ替える）
    pub fn reverse(&mut self) {
        let old = std::mem::replace(&mut self.old, empty());
        let new = std::mem::replace(&mut self.new, empty());
        let direction = match self.direction {
            Direction::LeftToRight => Direction::RightToLeft,
            Direction::RightToLeft => Direction::LeftToRight,
        };
        *self = Self::build(new, old, direction, self.layout(), self.scope);
    }

    fn rebuild(&mut self, layout: Layout, scope: Scope) {
        let old = std::mem::replace(&mut self.old, empty());
        let new = std::mem::replace(&mut self.new, empty());
        *self = Self::build(old, new, self.direction, layout, scope);
    }

    #[must_use]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// 画面の左（上）に名前を出す側。向きを逆にしても変わらない
    #[must_use]
    pub fn left(&self) -> &Side {
        match self.direction {
            Direction::LeftToRight => &self.old,
            Direction::RightToLeft => &self.new,
        }
    }

    /// 画面の右（下）に名前を出す側
    #[must_use]
    pub fn right(&self) -> &Side {
        match self.direction {
            Direction::LeftToRight => &self.new,
            Direction::RightToLeft => &self.old,
        }
    }

    #[must_use]
    pub fn old(&self) -> &Side {
        &self.old
    }

    #[must_use]
    pub fn new_side(&self) -> &Side {
        &self.new
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        match self.shape {
            Shape::Unified(_) => Layout::Unified,
            Shape::Split => Layout::Split,
        }
    }

    #[must_use]
    pub fn scope(&self) -> Scope {
        self.scope
    }

    #[must_use]
    pub fn lines(&self) -> Lines<'_> {
        match &self.shape {
            Shape::Unified(lines) => Lines::Unified(lines),
            Shape::Split => Lines::Split(&self.rows),
        }
    }

    /// エディタに入れる形にした差分。左右に並べるときは、名前の並び（[`Diff::left`] が左）に合わせる。
    ///
    /// 飛ばした行の数（`⋯ 12 lines`）は本文に入れる文なので、見せる言語を引数で受け取る
    #[must_use]
    pub fn listings(&self, language: Language) -> Listings {
        match self.lines() {
            Lines::Unified(lines) => Listings::Unified(Listing::unified(lines, language)),
            Lines::Split(rows) => {
                let (old, new) = Listing::split(rows, language);
                match self.direction {
                    Direction::LeftToRight => Listings::Split {
                        left: old,
                        right: new,
                    },
                    Direction::RightToLeft => Listings::Split {
                        left: new,
                        right: old,
                    },
                }
            }
        }
    }

    /// 追加・削除した行数
    #[must_use]
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// 同じ中身か
    #[must_use]
    pub fn is_identical(&self) -> bool {
        self.identical
    }

    /// タブの名前（`左 ↔ 右`。向きを逆にしても変わらない）
    #[must_use]
    pub fn title(&self) -> String {
        format!("{} ↔ {}", self.left().title, self.right().title)
    }
}

fn empty() -> Side {
    Side {
        title: String::new(),
        text: Arc::from(""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(title: &str, text: &str) -> Side {
        Side {
            title: title.to_string(),
            text: Arc::from(text),
        }
    }

    fn diff(old: &str, new: &str) -> Diff {
        Diff::new(side("前", old), side("後", new))
    }

    fn unified(diff: &Diff) -> Option<Listing> {
        match diff.listings(Language::En) {
            Listings::Unified(listing) => Some(listing),
            Listings::Split { .. } => None,
        }
    }

    fn split(diff: &Diff) -> Option<(Listing, Listing)> {
        match diff.listings(Language::En) {
            Listings::Split { left, right } => Some((left, right)),
            Listings::Unified(_) => None,
        }
    }

    #[test]
    fn starts_unified_with_changes_only() {
        let diff = diff("a\nb\n", "a\nc\n");
        assert_eq!(diff.layout(), Layout::Unified);
        assert_eq!(diff.scope(), Scope::Changes);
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
        diff.toggle_scope();
        assert_eq!(diff.scope(), Scope::All);
        assert_eq!(skipped(&diff), 0);
        // 20 行のうち 1 行が変わった: 19 行 + 削除 1 + 追加 1
        assert_eq!(diff.lines().len(), 21);
    }

    #[test]
    fn reverse_swaps_old_and_new_but_keeps_title_order() {
        let mut diff = diff("a\n", "a\nb\n");
        assert_eq!(diff.direction(), Direction::LeftToRight);
        assert_eq!((diff.counts().added, diff.counts().removed), (1, 0));
        diff.reverse();
        assert_eq!(diff.direction(), Direction::RightToLeft);
        assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
        assert_eq!(diff.old().title, "後");
        assert_eq!(
            (diff.left().title.as_str(), diff.right().title.as_str()),
            ("前", "後")
        );
        assert_eq!(diff.title(), "前 ↔ 後");
        // もう一度逆にすると元に戻る
        diff.reverse();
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
        diff.reverse();
        let (left, right) = split(&diff).unwrap();
        assert_eq!(left.text(), "a\nb\n");
        assert_eq!(right.lines()[2].kind, LineKind::Removed);
    }

    proptest::proptest! {
        /// 一覧のテキストの行と行ごとの情報は 1 対 1 で、変わった文字の範囲はその行の中の文字の境界にある
        #[test]
        fn listing_lines_match_line_info(old in "[ab\n]{0,12}", new in "[ab\n]{0,12}", split: bool, all: bool) {
            let mut diff = diff(&old, &new);
            if split { diff.toggle_layout(); }
            if all { diff.toggle_scope(); }
            let listings = match diff.listings(Language::En) {
                Listings::Unified(listing) => vec![listing],
                Listings::Split { left, right } => {
                    proptest::prop_assert_eq!(left.lines().len(), right.lines().len());
                    vec![left, right]
                }
            };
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
            if all { toggled.toggle_scope(); }
            if reversed { toggled.reverse(); }
            for _ in 0..toggles { toggled.toggle_layout(); }
            let (first, second) = if reversed { (&new, &old) } else { (&old, &new) };
            let layout = toggled.layout();
            let scope = if all { Scope::All } else { Scope::Changes };
            let direction = toggled.direction();
            let fresh = Diff::build(side("", first), side("", second), direction, layout, scope);
            proptest::prop_assert_eq!(toggled.lines(), fresh.lines());
            proptest::prop_assert_eq!(toggled.counts(), fresh.counts());
            proptest::prop_assert_eq!(toggled.is_identical(), fresh.is_identical());
            proptest::prop_assert_eq!(
                format!("{:?}", toggled.listings(Language::En)),
                format!("{:?}", fresh.listings(Language::En))
            );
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
}
