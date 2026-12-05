//! 差分ビューアの状態（比べる 2 つのテキスト・並べ方・どこまで出すか・計算の進み）。
//!
//! 計算は [`crate::transform::line_diff`]。大きなテキストでは時間がかかるので、計算は [`Job`] に切り出し、
//! 呼ぶ側が好きな所（裏のスレッドなど）で [`Job::run`] して、結果（[`Computed`]）を [`Diff::finish`] で受け取る。
//! 向きや範囲を切り替えると新しい [`Job`] を返し、それより前に頼んだ計算の結果は受け取らない（世代で見分ける）。
//! 並べ方（上下 / 左右）の切り替えは、持っている左右の行（[`Row`]）から組み直す（差分は取り直さない）。
//!
//! 行はテキストへの範囲で持つ（行を写さない）。一覧（[`Listing`]）を作るときに、持っているテキストから引く。

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::i18n::Language;
use crate::transform::line_diff::{
    self, Counts, Precision, Row, Side as LineSide, SideBySide, UnifiedLine, Version,
};

mod rows;

pub use rows::{Anchor, anchor_at, change_starts, copy_text, copy_yanked, row_of};

/// 行の差分にかける時間の上限。過ぎたら粗い差分にする（[`Precision::Coarse`]）
pub const TIME_LIMIT: Duration = Duration::from_secs(5);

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

impl Scope {
    fn context(self) -> usize {
        match self {
            Self::Changes => line_diff::DEFAULT_CONTEXT,
            Self::All => usize::MAX,
        }
    }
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

/// 計算の進み
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// 頼んだ計算の結果を待っている
    Computing,
    /// 結果がある（粗い差分か）
    Ready(Precision),
}

/// 差分の計算 1 回分（全文は共有するだけなので、作るのも送るのも軽い）。どのスレッドで動かしてもよい
#[derive(Debug, Clone)]
#[must_use = "計算して Diff::finish に渡さないと、差分は計算中のまま"]
pub struct Job {
    generation: u64,
    old: Arc<str>,
    new: Arc<str>,
    scope: Scope,
}

impl Job {
    /// 計算する（`deadline` を過ぎたら粗い差分にする。`None` なら最後まで比べる）
    #[must_use]
    pub fn run(self, deadline: Option<Instant>) -> Computed {
        let SideBySide { rows, precision } =
            line_diff::side_by_side(&self.old, &self.new, self.scope.context(), deadline);
        Computed {
            generation: self.generation,
            counts: line_diff::counts(&rows),
            identical: self.old == self.new,
            rows,
            precision,
        }
    }
}

/// [`Job::run`] の結果
#[derive(Debug, Clone)]
pub struct Computed {
    generation: u64,
    rows: Vec<Row>,
    counts: Counts,
    identical: bool,
    precision: Precision,
}

/// 描く行。並べ方ごとに行の形が違うので sum type にした
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lines<'a> {
    Unified(&'a [UnifiedLine]),
    Split(&'a [Row]),
}

/// 今の並べ方の行の形。左右なら持っている [`Row`] をそのまま描くので、上下のときだけ組み直した行を持つ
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
    /// 最後の改行がない印（どちらの側の印か）。その側の最後の行のすぐ後ろに置く
    NoNewline(Version),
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

/// 一覧を作るときの、比べた 2 つのテキスト（行の範囲はここを指す）
#[derive(Clone, Copy)]
struct Sources<'a> {
    old: &'a str,
    new: &'a str,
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

    fn push_same(&mut self, old: Option<usize>, new: Option<usize>, text: &str) {
        self.push(LineKind::Same, old, new, text);
    }

    fn push_removed(&mut self, side: &LineSide, sources: Sources) {
        self.push_with(
            LineKind::Removed,
            Some(side.number),
            None,
            side.text(sources.old),
            &side.highlights,
        );
    }

    fn push_added(&mut self, side: &LineSide, sources: Sources) {
        self.push_with(
            LineKind::Added,
            None,
            Some(side.number),
            side.text(sources.new),
            &side.highlights,
        );
    }

    fn push_skipped(&mut self, count: usize, language: Language) {
        let text = crate::message!("⋯ {} lines", count).render(language);
        self.push(LineKind::Skipped, None, None, &text);
    }

    fn push_no_newline(&mut self, version: Version, language: Language) {
        let text = crate::message!("No newline at the end").render(language);
        self.push(LineKind::NoNewline(version), None, None, &text);
    }

    /// 上下に並べる: 削除した行の下に追加した行
    fn unified(lines: &[UnifiedLine], sources: Sources, language: Language) -> Self {
        let mut listing = Self::default();
        for line in lines {
            match line {
                UnifiedLine::Same { old, new, line } => {
                    listing.push_same(
                        Some(*old),
                        Some(*new),
                        line_diff::line_text(sources.old, line),
                    );
                }
                UnifiedLine::Removed(side) => listing.push_removed(side, sources),
                UnifiedLine::Added(side) => listing.push_added(side, sources),
                UnifiedLine::Skipped(count) => listing.push_skipped(*count, language),
                UnifiedLine::NoNewline(version) => listing.push_no_newline(*version, language),
            }
        }
        listing
    }

    /// 左右に並べる: 変更前と変更後を、同じ行数になるよう空の行で埋めて返す（最後の改行がない印の相手側も空の行）
    fn split(rows: &[Row], sources: Sources, language: Language) -> (Self, Self) {
        let (mut old_side, mut new_side) = (Self::default(), Self::default());
        for row in rows {
            match row {
                Row::Same { old, new, line } => {
                    let text = line_diff::line_text(sources.old, line);
                    old_side.push_same(Some(*old), None, text);
                    new_side.push_same(None, Some(*new), text);
                }
                Row::Changed(pair) => {
                    match pair.left() {
                        Some(side) => old_side.push_removed(side, sources),
                        None => old_side.push(LineKind::Filler, None, None, ""),
                    }
                    match pair.right() {
                        Some(side) => new_side.push_added(side, sources),
                        None => new_side.push(LineKind::Filler, None, None, ""),
                    }
                }
                Row::Skipped(count) => {
                    old_side.push_skipped(*count, language);
                    new_side.push_skipped(*count, language);
                }
                Row::NoNewline(version) => {
                    let (marked, other) = match version {
                        Version::Old => (&mut old_side, &mut new_side),
                        Version::New => (&mut new_side, &mut old_side),
                    };
                    marked.push_no_newline(*version, language);
                    other.push(LineKind::Filler, None, None, "");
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

/// 計算の結果から作ったもの
#[derive(Debug, Clone)]
struct Ready {
    /// 左右に並べた行（`scope` の範囲）。並べ方を切り替えても取り直さない
    rows: Vec<Row>,
    shape: Shape,
    counts: Counts,
    /// 同じ中身か（計算のときに 1 回だけ比べる。ツールバーを描くたびに全文を比べない）
    identical: bool,
    precision: Precision,
}

#[derive(Debug, Clone)]
enum State {
    Computing,
    Ready(Ready),
}

#[derive(Debug, Clone)]
pub struct Diff {
    old: Side,
    new: Side,
    direction: Direction,
    layout: Layout,
    scope: Scope,
    /// 最後に頼んだ計算の世代（これと違う結果は古いので受け取らない）
    generation: u64,
    state: State,
}

impl Diff {
    /// `old`（変更前）と `new`（変更後）を比べる。最初は上下に、変更箇所だけを出す。
    /// 計算中の状態で作り、計算する [`Job`] を返す
    pub fn new(old: Side, new: Side) -> (Self, Job) {
        let mut diff = Self {
            old,
            new,
            direction: Direction::LeftToRight,
            layout: Layout::Unified,
            scope: Scope::Changes,
            generation: 0,
            state: State::Computing,
        };
        let job = diff.recompute();
        (diff, job)
    }

    /// 計算をし直す（前に頼んだ計算の結果は受け取らない）
    fn recompute(&mut self) -> Job {
        self.generation = self.generation.wrapping_add(1);
        self.state = State::Computing;
        Job {
            generation: self.generation,
            old: self.old.text.clone(),
            new: self.new.text.clone(),
            scope: self.scope,
        }
    }

    /// 計算の結果を受け取る。最後に頼んだ計算の結果なら当てて `true`、古ければ捨てて `false`
    pub fn finish(&mut self, computed: Computed) -> bool {
        if computed.generation != self.generation {
            return false;
        }
        self.state = State::Ready(Ready {
            shape: Shape::new(&computed.rows, self.layout),
            rows: computed.rows,
            counts: computed.counts,
            identical: computed.identical,
            precision: computed.precision,
        });
        true
    }

    /// 並べ方を切り替える（持っている行から組み直す。差分は取り直さない。計算中なら結果をその並べ方で受け取る）
    pub fn toggle_layout(&mut self) {
        self.layout = match self.layout {
            Layout::Unified => Layout::Split,
            Layout::Split => Layout::Unified,
        };
        if let State::Ready(ready) = &mut self.state {
            ready.shape = Shape::new(&ready.rows, self.layout);
        }
    }

    /// 変更箇所だけ / 全行を切り替える
    pub fn toggle_scope(&mut self) -> Job {
        self.scope = match self.scope {
            Scope::Changes => Scope::All,
            Scope::All => Scope::Changes,
        };
        self.recompute()
    }

    /// 比べる向きを逆にする（変更前と変更後を入れ替える）
    pub fn reverse(&mut self) -> Job {
        std::mem::swap(&mut self.old, &mut self.new);
        self.direction = match self.direction {
            Direction::LeftToRight => Direction::RightToLeft,
            Direction::RightToLeft => Direction::LeftToRight,
        };
        self.recompute()
    }

    #[must_use]
    pub fn status(&self) -> Status {
        match &self.state {
            State::Computing => Status::Computing,
            State::Ready(ready) => Status::Ready(ready.precision),
        }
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

    /// 変更前（行の範囲のうち、変わっていない行と削除した行はこのテキストを指す）
    #[must_use]
    pub fn old(&self) -> &Side {
        &self.old
    }

    /// 変更後（行の範囲のうち、追加した行はこのテキストを指す）
    #[must_use]
    pub fn new_side(&self) -> &Side {
        &self.new
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        self.layout
    }

    #[must_use]
    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// 今の並べ方の行（計算中なら空）
    #[must_use]
    pub fn lines(&self) -> Lines<'_> {
        match (&self.state, self.layout) {
            (State::Ready(ready), _) => match &ready.shape {
                Shape::Unified(lines) => Lines::Unified(lines),
                Shape::Split => Lines::Split(&ready.rows),
            },
            (State::Computing, Layout::Unified) => Lines::Unified(&[]),
            (State::Computing, Layout::Split) => Lines::Split(&[]),
        }
    }

    /// エディタに入れる形にした差分（計算中なら `None`）。左右に並べるときは、名前の並び（[`Diff::left`] が左）に合わせる。
    ///
    /// 飛ばした行の数（`⋯ 12 lines`）は本文に入れる文なので、見せる言語を引数で受け取る
    #[must_use]
    pub fn listings(&self, language: Language) -> Option<Listings> {
        let State::Ready(_) = self.state else {
            return None;
        };
        let sources = Sources {
            old: &self.old.text,
            new: &self.new.text,
        };
        Some(match self.lines() {
            Lines::Unified(lines) => Listings::Unified(Listing::unified(lines, sources, language)),
            Lines::Split(rows) => {
                let (old, new) = Listing::split(rows, sources, language);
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
        })
    }

    /// 追加・削除した行数（計算中なら 0）
    #[must_use]
    pub fn counts(&self) -> Counts {
        match &self.state {
            State::Ready(ready) => ready.counts,
            State::Computing => Counts::default(),
        }
    }

    /// 同じ中身か（計算中なら `false`）
    #[must_use]
    pub fn is_identical(&self) -> bool {
        matches!(&self.state, State::Ready(ready) if ready.identical)
    }

    /// タブの名前（`左 ↔ 右`。向きを逆にしても変わらない）
    #[must_use]
    pub fn title(&self) -> String {
        format!("{} ↔ {}", self.left().title, self.right().title)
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
        let job = diff.recompute();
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
