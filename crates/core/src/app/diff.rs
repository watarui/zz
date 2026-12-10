//! 差分ビューアの状態（比べる 2 つのテキスト・並べ方・どこまで出すか・計算の進み）。
//!
//! 計算は [`crate::transform::line_diff`]。大きなテキストでは時間がかかるので、計算は [`Job`] に切り出し、
//! 呼ぶ側が好きな所（裏のスレッドなど）で [`Job::run`] して、結果（[`Computed`]）を [`Diff::finish`] で受け取る。
//! 向きや範囲を切り替えると新しい [`Job`] を返し、それより前に頼んだ計算の結果は受け取らない（世代で見分ける）。
//! 対になった 2 行の中の変わった所は、ふつうは文字ごとに、CSV / TSV どうしならセルごとに比べる（[`Granularity`]）。
//! 並べ方（上下 / 左右）の切り替えは、持っている左右の行（[`Row`]）から組み直す（差分は取り直さない）。
//! 範囲（変更箇所だけ / 全行）の切り替えも差分は取り直さない: 比べた結果はいつも変更箇所だけの行で持ち、
//! 全行は、省いた所を変更前のテキストから戻して作る（行の数だけかかるので、これも [`Job`] の中でする）。
//! 向きの切り替えも差分は取り直さない: 比べた行の左右を入れ替える（`line_diff::reversed`。これも [`Job`] の中でする）。
//! 画面に渡す一覧（[`Listings`]）も、全行なら比べたテキストと同じくらいの長さになるので、計算と一緒に [`Job`] の中で作れる
//! （[`Job::listed_in`]）。並べ方を切り替えたら、一覧だけを [`ListingJob`] で作り直す。
//!
//! 行はテキストへの範囲で持つ（行を写さない）。一覧（[`Listing`]）を作るときに、持っているテキストから引く。

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::document::{Override, TextSize};
use crate::config::{AppConfig, TabTitle};
use crate::i18n::UiLanguage;
use crate::sheet::{self, Delimiter};
use crate::transform::line_diff::{
    self, Counts, DiffSide, Precision, Row, SideBySide, SplitHalf, UnifiedLine,
};

mod rows;

pub use rows::{Anchor, anchor_at, change_row, change_starts, copy_text, copy_yanked, row_of};

/// 行の差分にかける時間の上限。過ぎたら粗い差分にする（[`Precision::Coarse`]）
pub const TIME_LIMIT: Duration = Duration::from_secs(5);

/// 並べ方（GitHub と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLayout {
    /// 上下に（削除した行の下に追加した行）
    Unified,
    /// 左右に（左が変更前、右が変更後）
    Split,
}

/// どこまで出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffScope {
    /// 変更の前後の数行だけ（それ以外はまとめて省く）
    Changes,
    /// 全行
    All,
}

/// 比べる向き。画面では名前の並び（左・右）は変えず、矢印の向きで示す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareDirection {
    /// 左が変更前、右が変更後（`左 → 右`）
    LeftToRight,
    /// 右が変更前、左が変更後（`左 ← 右`）
    RightToLeft,
}

/// 対になった 2 行（変更前の行と変更後の行）の中で、変わった所を比べる細かさ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    /// 文字（書記素）ごと
    Characters,
    /// セルごと（CSV / TSV どうし）。変わったセルを丸ごと、足した・消したセルを区切り文字ごと、変わった所にする。
    /// クォートが行の中で閉じない行（セルの中の改行）のある対は、文字ごとに比べる
    Cells(Delimiter),
}

impl Granularity {
    /// 比べる 2 つの文書の区切り文字（CSV / TSV でなければ `None`）から決める。
    /// セルごとに比べるのは、両方が同じ区切り文字のときだけ
    #[must_use]
    pub fn between(old: Option<Delimiter>, new: Option<Delimiter>) -> Self {
        match (old, new) {
            (Some(old), Some(new)) if old == new => Self::Cells(old),
            _ => Self::Characters,
        }
    }
}

/// 比べるテキストの片方
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffInput {
    /// タブなどに出す名前
    pub title: String,
    /// 全文（タブの版ごとの写しをそのまま共有する。写さない）
    pub text: Arc<str>,
}

/// 計算の進み
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffProgress {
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
    scope: DiffScope,
    granularity: Granularity,
    /// もう比べてあれば、その結果（範囲か向きを切り替えただけなら、差分は取り直さない）
    prior: Option<Prior>,
    /// 頼んだときの並べ方と向き（一覧も作るなら、この並べ方で作る）
    layout: DiffLayout,
    direction: CompareDirection,
    /// 一覧も作るなら、その文の言語（[`Job::listed_in`]）
    language: Option<UiLanguage>,
}

impl Job {
    /// 比べたあと、頼んだときの並べ方の一覧も作る（飛ばした行の数などの文は `language` で書く）。
    /// 計算と同じスレッドで作るので、画面のスレッドで全行を写さずに済む（受け取るのは [`Diff::take_listings`]）
    pub fn listed_in(self, language: UiLanguage) -> Self {
        Self {
            language: Some(language),
            ..self
        }
    }

    /// 計算する（`deadline` を過ぎたら粗い差分にする。`None` なら最後まで比べる）。
    /// 範囲か向きを切り替えただけなら比べ直さないので、粗いかどうかは前に比べたときのまま
    #[must_use]
    pub fn run(self, deadline: Option<Instant>) -> Computed {
        let compared = self.prior.map_or_else(
            || {
                let cells;
                let unit = match self.granularity {
                    Granularity::Characters => line_diff::Unit::Grapheme,
                    Granularity::Cells(delimiter) => {
                        cells = move |line: &str| sheet::line_cells(line, delimiter);
                        line_diff::Unit::Cell(&cells)
                    }
                };
                let SideBySide { rows, precision } = line_diff::side_by_side(
                    &self.old,
                    &self.new,
                    line_diff::DEFAULT_CONTEXT,
                    deadline,
                    unit,
                );
                Compared {
                    counts: line_diff::counts(&rows),
                    hunks: line_diff::hunks(&rows),
                    identical: self.old == self.new,
                    rows: rows.into(),
                    precision,
                }
            },
            Prior::into_compared,
        );
        let all: Option<Arc<[Row]>> = match self.scope {
            DiffScope::Changes => None,
            DiffScope::All => Some(line_diff::expand(&compared.rows, &self.old).into()),
        };
        let listed = self.language.map(|language| {
            let rows = all.as_deref().unwrap_or(&compared.rows);
            let sources = Sources {
                old: &self.old,
                new: &self.new,
            };
            Listed::new(
                self.generation,
                rows,
                sources,
                (self.layout, self.direction),
                language,
            )
        });
        Computed {
            generation: self.generation,
            compared,
            all,
            listed,
        }
    }
}

/// 並べ方を切り替えたあとの一覧を作る仕事（比べた行とテキストは共有するだけ。差分は取り直さない）。
/// どのスレッドで動かしてもよい。作った一覧は [`Diff::accept_listings`] に渡す
#[derive(Debug, Clone)]
#[must_use = "作って Diff::accept_listings に渡さないと、一覧はできない"]
pub struct ListingJob {
    generation: u64,
    /// 今の範囲の、左右に並べた行
    rows: Arc<[Row]>,
    old: Arc<str>,
    new: Arc<str>,
    layout: DiffLayout,
    direction: CompareDirection,
    language: UiLanguage,
}

impl ListingJob {
    /// 一覧を作る（上下なら行を組み直してから。行の数と一覧の長さに比例する）
    #[must_use]
    pub fn run(self) -> Listed {
        let sources = Sources {
            old: &self.old,
            new: &self.new,
        };
        Listed::new(
            self.generation,
            &self.rows,
            sources,
            (self.layout, self.direction),
            self.language,
        )
    }
}

/// 裏で作った一覧と、作ったときの世代・並べ方・言語（違えば受け取らない）
#[derive(Debug, Clone)]
pub struct Listed {
    generation: u64,
    layout: DiffLayout,
    language: UiLanguage,
    listings: Listings,
}

impl Listed {
    fn new(
        generation: u64,
        rows: &[Row],
        sources: Sources,
        (layout, direction): (DiffLayout, CompareDirection),
        language: UiLanguage,
    ) -> Self {
        Self {
            generation,
            layout,
            language,
            listings: arrange(rows, sources, (layout, direction), language),
        }
    }
}

/// 左右に並べた行（今の範囲）を、その並べ方の一覧にする。左右に並べるときは、名前の並び（[`Diff::left`] が左）に合わせる
fn arrange(
    rows: &[Row],
    sources: Sources,
    (layout, direction): (DiffLayout, CompareDirection),
    language: UiLanguage,
) -> Listings {
    match layout {
        DiffLayout::Unified => Listings::Unified(Listing::unified(
            &line_diff::unified(rows),
            sources,
            language,
        )),
        DiffLayout::Split => {
            let (old, new) = Listing::split(rows, sources, language);
            match direction {
                CompareDirection::LeftToRight => Listings::Split {
                    left: old,
                    right: new,
                },
                CompareDirection::RightToLeft => Listings::Split {
                    left: new,
                    right: old,
                },
            }
        }
    }
}

/// 2 つのテキストを比べた結果（範囲や向きの切り替えで [`Job`] に渡すので、行は共有する）
#[derive(Debug, Clone)]
struct Compared {
    /// 左右に並べた、変更箇所だけの行
    rows: Arc<[Row]>,
    counts: Counts,
    /// 変更のまとまりの数（比べたときに 1 回だけ数える）
    hunks: usize,
    /// 同じ中身か（比べたときに 1 回だけ見る。ツールバーを描くたびに全文を比べない）
    identical: bool,
    precision: Precision,
}

impl Compared {
    /// 向きを逆にした結果（比べ直さない。粗いかどうかもそのまま）
    fn reversed(&self) -> Self {
        Self {
            rows: line_diff::reversed(&self.rows).into(),
            counts: Counts {
                added: self.counts.removed,
                removed: self.counts.added,
            },
            hunks: self.hunks,
            identical: self.identical,
            precision: self.precision,
        }
    }
}

/// 前に比べた結果と、それを今の向きでどう使うか
#[derive(Debug, Clone)]
enum Prior {
    /// そのまま使う（範囲を切り替えただけ）
    Same(Compared),
    /// 変更前と変更後を入れ替えて使う（向きを逆にした）
    Reversed(Compared),
}

impl Prior {
    /// 向きをもう一度逆にする
    fn reversed(self) -> Self {
        match self {
            Self::Same(compared) => Self::Reversed(compared),
            Self::Reversed(compared) => Self::Same(compared),
        }
    }

    /// 今の向きの結果（逆にするなら、行の数に比例する時間がかかる）
    fn into_compared(self) -> Compared {
        match self {
            Self::Same(compared) => compared,
            Self::Reversed(compared) => compared.reversed(),
        }
    }
}

/// [`Job::run`] の結果
#[derive(Debug, Clone)]
pub struct Computed {
    generation: u64,
    compared: Compared,
    /// 全行を出すなら、省いた所を戻した行（並べ方を切り替えて一覧を作り直すときに共有する）
    all: Option<Arc<[Row]>>,
    /// 一覧も作ったなら、その一覧（[`Job::listed_in`]）
    listed: Option<Listed>,
}

/// 描く行。並べ方ごとに行の形が違うので sum type にした。左右なら持っている [`Row`] をそのまま、上下なら組み直した行
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lines<'a> {
    Unified(Vec<UnifiedLine>),
    Split(&'a [Row]),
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
    NoNewline(DiffSide),
}

/// [`Listing`] の 1 行の情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineInfo {
    pub kind: LineKind,
    /// 変更前の行番号（1 始まり）
    pub old: Option<usize>,
    /// 変更後の行番号（1 始まり）
    pub new: Option<usize>,
    /// 変わった文字（セルごとに比べたなら、セル）の範囲（[`Listing::text`] のバイトオフセット）
    pub changed: Vec<Range<usize>>,
}

impl LineInfo {
    /// ステータスバーに出す、この段のファイルの行番号（1 始まり）。両方の側にある行（上下に並べた変わらない行）は
    /// 変更後の行、片側にしかない行（削除・追加・左右に並べた行）はその側の行。ファイルの行でない段（省いた印・
    /// 空き行・最後の改行がない印）は `None`
    #[must_use]
    pub fn file_line(&self) -> Option<usize> {
        self.new.or(self.old)
    }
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

    /// テキストと行ごとの情報に分ける（画面に渡すときに写さない。行の数は全行で 100 万を超える）
    #[must_use]
    pub fn into_parts(self) -> (String, Vec<LineInfo>) {
        (self.text, self.lines)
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
            changed: highlights
                .iter()
                .map(|range| start + range.start..start + range.end)
                .collect(),
        });
    }

    fn push_same(&mut self, old: Option<usize>, new: Option<usize>, text: &str) {
        self.push(LineKind::Same, old, new, text);
    }

    fn push_removed(&mut self, side: &SplitHalf, sources: Sources) {
        self.push_with(
            LineKind::Removed,
            Some(side.number),
            None,
            side.text(sources.old),
            &side.changed,
        );
    }

    fn push_added(&mut self, side: &SplitHalf, sources: Sources) {
        self.push_with(
            LineKind::Added,
            None,
            Some(side.number),
            side.text(sources.new),
            &side.changed,
        );
    }

    fn push_skipped(&mut self, count: usize, language: UiLanguage) {
        let text = crate::message!("⋯ {} lines", count).render(language);
        self.push(LineKind::Skipped, None, None, &text);
    }

    fn push_no_newline(&mut self, version: DiffSide, language: UiLanguage) {
        let text = crate::message!("No newline at the end").render(language);
        self.push(LineKind::NoNewline(version), None, None, &text);
    }

    /// 上下に並べる: 削除した行の下に追加した行
    fn unified(lines: &[UnifiedLine], sources: Sources, language: UiLanguage) -> Self {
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
    fn split(rows: &[Row], sources: Sources, language: UiLanguage) -> (Self, Self) {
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
                        DiffSide::Old => (&mut old_side, &mut new_side),
                        DiffSide::New => (&mut new_side, &mut old_side),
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
    compared: Compared,
    /// 全行を出しているなら、省いた所を戻した行
    all: Option<Arc<[Row]>>,
    /// 裏で作って、まだ画面に渡していない一覧（[`Diff::take_listings`]）
    listed: Option<Listed>,
}

impl Ready {
    /// 左右に並べた行（今の範囲）。並べ方を切り替えても取り直さない
    fn rows(&self) -> &[Row] {
        self.all.as_deref().unwrap_or(&self.compared.rows)
    }

    /// [`Self::rows`] を、裏の仕事に渡せるように共有する
    fn shared_rows(&self) -> Arc<[Row]> {
        self.all
            .clone()
            .unwrap_or_else(|| self.compared.rows.clone())
    }
}

#[derive(Debug, Clone)]
enum State {
    /// 計算を待っている。範囲か向きを切り替えただけなら、比べた結果は持ったまま
    Computing(Option<Prior>),
    Ready(Ready),
}

#[derive(Debug, Clone)]
pub struct Diff {
    old: DiffInput,
    new: DiffInput,
    direction: CompareDirection,
    layout: DiffLayout,
    scope: DiffScope,
    granularity: Granularity,
    /// 最後に頼んだ計算の世代（これと違う結果は古いので受け取らない）
    generation: u64,
    state: State,
}

impl Diff {
    /// `old`（変更前）と `new`（変更後）を比べる。最初は上下に、変更箇所だけを出す。
    /// 計算中の状態で作り、計算する [`Job`] を返す。行の中の変わった所は、文字ごとに比べる
    pub fn new(old: DiffInput, new: DiffInput) -> (Self, Job) {
        Self::with_granularity(old, new, Granularity::Characters)
    }

    /// [`Diff::new`] と同じ。行の中の変わった所を比べる細かさを決めて作る
    pub fn with_granularity(
        old: DiffInput,
        new: DiffInput,
        granularity: Granularity,
    ) -> (Self, Job) {
        let mut diff = Self {
            old,
            new,
            direction: CompareDirection::LeftToRight,
            layout: DiffLayout::Unified,
            scope: DiffScope::Changes,
            granularity,
            generation: 0,
            state: State::Computing(None),
        };
        let job = diff.recompute(None);
        (diff, job)
    }

    /// 計算をし直す（前に頼んだ計算の結果は受け取らない）。`prior` があれば比べ直さず、今の向きと範囲の行だけ作る
    fn recompute(&mut self, prior: Option<Prior>) -> Job {
        self.generation = self.generation.wrapping_add(1);
        self.state = State::Computing(prior.clone());
        Job {
            generation: self.generation,
            old: self.old.text.clone(),
            new: self.new.text.clone(),
            scope: self.scope,
            granularity: self.granularity,
            prior,
            layout: self.layout,
            direction: self.direction,
            language: None,
        }
    }

    /// 計算の結果を受け取る。最後に頼んだ計算の結果なら当てて `true`、古ければ捨てて `false`。
    /// 一覧も作ってあれば、今の並べ方のものなら取っておく（計算中に並べ方を切り替えたなら捨てる）
    pub fn finish(&mut self, computed: Computed) -> bool {
        if computed.generation != self.generation {
            return false;
        }
        self.state = State::Ready(Ready {
            compared: computed.compared,
            all: computed.all,
            listed: computed
                .listed
                .filter(|listed| listed.layout == self.layout),
        });
        true
    }

    /// 並べ方を切り替える（差分は取り直さない。計算中なら結果をその並べ方で受け取る）。
    /// 持っている行から一覧を作り直すのは、[`Self::listing_job`] か [`Self::take_listings`]
    pub fn toggle_layout(&mut self) {
        self.layout = match self.layout {
            DiffLayout::Unified => DiffLayout::Split,
            DiffLayout::Split => DiffLayout::Unified,
        };
    }

    /// 今の並べ方の一覧を裏で作る仕事（計算中なら `None`。計算が済めば、その結果と一緒に作る）
    #[must_use]
    pub fn listing_job(&self, language: UiLanguage) -> Option<ListingJob> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        Some(ListingJob {
            generation: self.generation,
            rows: ready.shared_rows(),
            old: self.old.text.clone(),
            new: self.new.text.clone(),
            layout: self.layout,
            direction: self.direction,
            language,
        })
    }

    /// 裏で作った一覧を受け取る。今の結果の、今の並べ方のものなら取っておいて `true`（画面に渡すのは
    /// [`Self::take_listings`]）。作っている間に切り替えたなら捨てて `false`
    pub fn accept_listings(&mut self, listed: Listed) -> bool {
        match &mut self.state {
            State::Ready(ready)
                if listed.generation == self.generation && listed.layout == self.layout =>
            {
                ready.listed = Some(listed);
                true
            }
            _ => false,
        }
    }

    /// 画面に渡す一覧（計算中なら `None`）。裏で作って取っておいた今の並べ方・言語の一覧があればそれを渡し（渡すのは
    /// 1 回だけ）、なければここで作る（[`Self::listings`]）
    pub fn take_listings(&mut self, language: UiLanguage) -> Option<Listings> {
        if let State::Ready(ready) = &mut self.state
            && let Some(listed) = ready.listed.take()
            && listed.layout == self.layout
            && listed.language == language
        {
            return Some(listed.listings);
        }
        self.listings(language)
    }

    /// 変更箇所だけ / 全行を切り替える（比べてあれば差分は取り直さない。返る [`Job`] は行を作り直すだけ）
    pub fn toggle_scope(&mut self) -> Job {
        self.scope = match self.scope {
            DiffScope::Changes => DiffScope::All,
            DiffScope::All => DiffScope::Changes,
        };
        let prior = match &self.state {
            State::Computing(prior) => prior.clone(),
            State::Ready(ready) => Some(Prior::Same(ready.compared.clone())),
        };
        self.recompute(prior)
    }

    /// 比べる向きを逆にする（変更前と変更後を入れ替える）。比べてあれば差分は取り直さず、返る [`Job`] は比べた行の
    /// 左右を入れ替える（粗い差分は粗いまま）。最初の計算を待っているなら、逆の向きで比べる
    pub fn reverse(&mut self) -> Job {
        std::mem::swap(&mut self.old, &mut self.new);
        self.direction = match self.direction {
            CompareDirection::LeftToRight => CompareDirection::RightToLeft,
            CompareDirection::RightToLeft => CompareDirection::LeftToRight,
        };
        let prior = match &self.state {
            State::Computing(prior) => prior.clone().map(Prior::reversed),
            State::Ready(ready) => Some(Prior::Reversed(ready.compared.clone())),
        };
        self.recompute(prior)
    }

    #[must_use]
    pub fn status(&self) -> DiffProgress {
        match &self.state {
            State::Computing(_) => DiffProgress::Computing,
            State::Ready(ready) => DiffProgress::Ready(ready.compared.precision),
        }
    }

    #[must_use]
    pub fn direction(&self) -> CompareDirection {
        self.direction
    }

    /// 画面の左（上）に名前を出す側。向きを逆にしても変わらない
    #[must_use]
    pub fn left(&self) -> &DiffInput {
        match self.direction {
            CompareDirection::LeftToRight => &self.old,
            CompareDirection::RightToLeft => &self.new,
        }
    }

    /// 画面の右（下）に名前を出す側
    #[must_use]
    pub fn right(&self) -> &DiffInput {
        match self.direction {
            CompareDirection::LeftToRight => &self.new,
            CompareDirection::RightToLeft => &self.old,
        }
    }

    /// 変更前（行の範囲のうち、変わっていない行と削除した行はこのテキストを指す）
    #[must_use]
    pub fn old(&self) -> &DiffInput {
        &self.old
    }

    /// 変更後（行の範囲のうち、追加した行はこのテキストを指す）
    #[must_use]
    pub fn new_side(&self) -> &DiffInput {
        &self.new
    }

    #[must_use]
    pub fn layout(&self) -> DiffLayout {
        self.layout
    }

    #[must_use]
    pub fn scope(&self) -> DiffScope {
        self.scope
    }

    /// 今の並べ方の行（計算中なら空）。上下なら、呼ぶたびに持っている行から組み直す（行の数に比例する）
    #[must_use]
    pub fn lines(&self) -> Lines<'_> {
        match (&self.state, self.layout) {
            (State::Ready(ready), DiffLayout::Unified) => {
                Lines::Unified(line_diff::unified(ready.rows()))
            }
            (State::Ready(ready), DiffLayout::Split) => Lines::Split(ready.rows()),
            (State::Computing(_), DiffLayout::Unified) => Lines::Unified(Vec::new()),
            (State::Computing(_), DiffLayout::Split) => Lines::Split(&[]),
        }
    }

    /// エディタに入れる形にした差分（計算中なら `None`）。左右に並べるときは、名前の並び（[`Diff::left`] が左）に合わせる。
    /// 呼ぶたびに作る（全行なら、比べたテキストと同じくらいの長さを写す）。
    ///
    /// 飛ばした行の数（`⋯ 12 lines`）は本文に入れる文なので、見せる言語を引数で受け取る
    #[must_use]
    pub fn listings(&self, language: UiLanguage) -> Option<Listings> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        let sources = Sources {
            old: &self.old.text,
            new: &self.new.text,
        };
        Some(arrange(
            ready.rows(),
            sources,
            (self.layout, self.direction),
            language,
        ))
    }

    /// 追加・削除した行数（計算中なら 0）
    #[must_use]
    pub fn counts(&self) -> Counts {
        match &self.state {
            State::Ready(ready) => ready.compared.counts,
            State::Computing(_) => Counts::default(),
        }
    }

    /// 上下に並べた一覧を作るときに折り返すか。`choice` は利用者が上のバーのボタンで選んだもの（選んでいなければ
    /// 設定に従う）、`listing` は一覧のテキストの大きさ。
    ///
    /// CSV / TSV どうしの差分（セルごとに比べる）は、表のタブと同じく `csv.soft_wrap`（既定は折り返さない。
    /// 行が長く数も多いので、全行を幅で測ると画面が止まる）、ほかは `editor.soft_wrap`。
    ///
    /// 大きい一覧（[`TextSize`]）は、選んでいても設定でも、作るときは折り返さない。一覧は範囲・並べ方・向きを
    /// 切り替えるたびに作り直すので、そのたびに全行を幅で測ると、知らせも出ないまま画面が止まる。大きい一覧を
    /// 折り返すのは、見せている一覧でボタンを押したときだけ（知らせを出してから入れる）。選んだものは覚えておき、
    /// 普通の大きさの一覧を作るときに当てる
    #[must_use]
    pub fn soft_wraps(&self, choice: Override, config: &AppConfig, listing: TextSize) -> bool {
        listing.soft_wrap(choice.resolve(self.configured_soft_wrap(config)))
    }

    /// 一覧が大きいので折り返さずに作るか（選んだもの・設定では折り返す。[`Self::soft_wraps`]）。Shell がログに書く
    #[must_use]
    pub fn soft_wrap_off_for_size(
        &self,
        choice: Override,
        config: &AppConfig,
        listing: TextSize,
    ) -> bool {
        listing == TextSize::Large && choice.resolve(self.configured_soft_wrap(config))
    }

    /// 設定の折り返し: CSV / TSV どうしは `csv.soft_wrap`、ほかは `editor.soft_wrap`
    fn configured_soft_wrap(&self, config: &AppConfig) -> bool {
        match self.granularity {
            Granularity::Cells(_) => config.csv.soft_wrap,
            Granularity::Characters => config.editor.soft_wrap,
        }
    }

    /// 変更のまとまり（続けて変わった行の集まり）の数（計算中なら 0。比べたときに数えたもの）
    #[must_use]
    pub fn hunks(&self) -> usize {
        match &self.state {
            State::Ready(ready) => ready.compared.hunks,
            State::Computing(_) => 0,
        }
    }

    /// 同じ中身か（計算中なら `false`）
    #[must_use]
    pub fn is_identical(&self) -> bool {
        matches!(&self.state, State::Ready(ready) if ready.compared.identical)
    }

    /// タブの名前（`左 ↔ 右`。向きを逆にしても変わらない）
    #[must_use]
    pub fn title(&self) -> String {
        self.tab_title().to_string()
    }

    /// タブの名前を、左右に分けたまま（タブバーで切り詰めるときは左右を別々に切る）
    #[must_use]
    pub fn tab_title(&self) -> TabTitle<'_> {
        TabTitle::Pair {
            left: &self.left().title,
            right: &self.right().title,
        }
    }
}

#[cfg(test)]
mod tests;
