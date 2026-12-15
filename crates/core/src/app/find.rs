//! 検索・置換バー（Vim を使わないときの検索）の状態機械。
//!
//! 設計:
//! - sans-IO: [`FindBar::handle`] はテキストを [`TextSource`] で読み、選択や置換を [`FindEffect`] で返す。
//! - 入力中のパターンは不正なこともあるので、文字列はそのまま持ち、組み立てた結果を `Compiled` にまとめる。
//! - バーは 1 本で、開いていれば検索欄と置換欄の 2 つをいつも出す。置換は検索の別名で、どちらで開いても
//!   検索欄にフォーカスする。
//! - 開いているかは `bool` でなく [`BarState`]。
//! - 検索欄のパターンの読み方（正規表現か・大文字小文字を区別するか）は、バーの切り替え（ボタン）で決める。ただし
//!   本文の `/` `?` で開いたら、閉じるまで Vim の読み方で始まり（[`FindEvent::ShowForVimSearch`]）、打っている間に
//!   押したボタンはその読み方だけを変える。バーの切り替えは変えない。
//!
//! 大きいテキストでも打つたびに止まらないよう、その場でやるのは「次の一致 1 つ」だけにする:
//! - 打つ・切り替える・Enter は、選択の位置から次の一致を 1 つ探して選ぶ（[`Pattern::find_next`]。全体を集めない）。
//! - 一致の数（「2/5」）は Shell に裏で数えてもらう。数え直しが要るたび（打つ・切り替える・開く・テキストが変わる）に
//!   世代を 1 つ上げて [`FindEffect::Count`] を返し、Shell が [`count`] を裏で呼んで [`FindEvent::Counted`] で返す。
//!   世代が今と違う結果は捨てる（Core は時計も IO も持たないまま、古い数えを当てない）。数えるのは
//!   [`COUNT_LIMIT`] 個までで、それより多ければ「もっとある」（[`FindBar::more`]）。届くまでは前の一覧のまま。
//! - 一致の塗りは一覧を使わず、見えている行を直に探す（[`FindBar::marks`]。数え終わりを待たず、上限でも切れない）。
//! - 1 つ置換は、選んでいる一致に入れる文字列だけを返し（[`FindEffect::Replace`]）、Shell が当てたあとに
//!   [`FindEvent::Replaced`] で知らせてもらってから、新しいテキストで次の一致を選ぶ（テキスト全体を作り直さない）。
//! - すべて置換は 1 回の編集のまま、最初の一致の頭から最後の一致の終わりまでを置き換える。

use std::ops::Range;

use crate::i18n::Message;

use crate::pattern::match_marks::{self, MatchMark};
use crate::pattern::{
    CaseSensitivity, Direction, EmptyMatches, Pattern, PatternError, PatternKind,
};
use crate::text::{Patched, TextSource};
use crate::user_text::UserText;
use crate::vim::{CaseOptions, VimSearchReading};

/// 一致を数える上限（これより多ければ「20000+」と見せる）
pub const COUNT_LIMIT: usize = 20_000;

/// バーを開いているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarState {
    /// 閉じている
    Hidden,
    /// 検索欄と置換欄を出している
    Open,
}

/// 検索欄の Enter で一致へ移ったあと、バーをどうするか（開いた入口で決まる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterEnter {
    /// 開いたままにする（検索バーの流儀。Enter を続けて押せば一致を送れる）
    Stay,
    /// 閉じて、フォーカスを本文に戻す（Vim の `/` の流儀。あとは `n` `N` で一致を送る）
    Close,
    /// Vim の `/` `?`（向き）を打つ欄にする（本文の `/` `?` で開いた）。打った文字列は Vim のコマンドラインに渡し
    /// （[`FindEffect::VimSearch`]）、一致へ動くのも、Enter で探して確定するのも Vim がする。Enter で閉じ、Esc で
    /// 閉じたら Vim の検索を取り消す。検索欄の区切りの後ろ（`foo/e` の `e`）は Vim のオフセットで、バーはその前を
    /// 数えて塗る。パターンは Vim の読み方で読み始める（[`FindEvent::ShowForVimSearch`]）
    Vim(Direction),
}

/// 検索バーで打つ Vim の `/` `?` を、Vim のコマンドラインに渡すこと（[`AfterEnter::Vim`]）。パターンは、バーが
/// 数えて塗るのと同じ読み方（`reading`）で読んでもらう
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimSearchStep {
    /// 打った文字列か読み方が変わった（大文字小文字・正規表現のボタンを押したときも。Vim は開いた所から探し直して
    /// 一致へ動く）
    Typed {
        text: UserText,
        reading: VimSearchReading,
    },
    /// 確定した（Vim が探して一致へ動く。オペレータのあとなら、一致までに当てる）
    Submitted {
        text: UserText,
        reading: VimSearchReading,
    },
    /// 取り消した（Vim は開く前の所へ戻る）
    Cancelled,
}

/// バーの入力欄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// 検索語
    Pattern,
    /// 置換文字列
    Replacement,
}

/// バーへの入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEvent<'a> {
    /// バーを開いて、検索欄にフォーカスする。1 行の選択があれば、それを検索語にする。検索欄の Enter のあとも
    /// 開いたまま（[`AfterEnter::Stay`]）。Vim の `/` `?` を打つ欄（[`AfterEnter::Vim`]）で開いていたら、Vim の検索を
    /// 取り消して、ふつうの検索バーとして開き直す（検索語は打った文字のまま）
    Show,
    /// [`FindEvent::Show`] と同じく開くが、検索欄の Enter で一致へ移ったら閉じる（[`AfterEnter::Close`]。Vim の
    /// `/` のように開く。プレビューの `/`）。Vim の `/` `?` を打つ欄で開いていたら、[`FindEvent::Show`] と同じく
    /// 取り消す
    ShowAsVimSearch,
    /// [`FindEvent::Show`] と同じく開き、検索欄を Vim の `/` `?`（`direction`）を打つ欄にする（[`AfterEnter::Vim`]。
    /// 本文の `/` `?`）。パターンは、閉じるまで Vim の読み方で読む: 正規表現で、大文字小文字は `case`（Vim の
    /// ignorecase と smartcase）で決める。打っている間にボタンを押したら、その切り替えに従う。バーの切り替えは変えず、
    /// 次に検索バーとして開いたら、前からの切り替えで読む
    ShowForVimSearch {
        direction: Direction,
        case: CaseOptions,
    },
    /// 閉じる。[`AfterEnter::Vim`] で開いていたら、Vim の検索を取り消す
    Hide,
    PatternChanged(UserText<&'a str>),
    ReplacementChanged(UserText<&'a str>),
    /// 大文字小文字を区別するかを切り替える（本文の `/` `?` で開いている間は、その読み方だけを切り替える）
    ToggleCaseSensitivity,
    /// 正規表現として読むかを切り替える（同上）
    ToggleRegex,
    /// 次（前）の一致を選ぶ
    Next(Direction),
    /// 検索欄の Enter（`Forward`）・Shift-Enter（`Backward`）: 次（前）の一致を選び、開いた入口が
    /// [`AfterEnter::Close`] なら閉じる（見つからなくても閉じる）。[`AfterEnter::Vim`] なら、打った文字列を Vim の
    /// 検索として確定して閉じる（向きは開いた `/` `?` のまま）
    Enter(Direction),
    /// 選んでいる一致を置き換える（Shell が当てたら [`FindEvent::Replaced`] が続き、次の一致を選ぶ）
    ReplaceCurrent,
    /// 1 つ置換（[`FindEvent::ReplaceCurrent`]）の [`FindEffect::Replace`] を当てた。`end` は入れた文字の後ろ。
    /// 新しいテキストで、そこから次の一致を選ぶ
    Replaced {
        end: usize,
    },
    /// すべて置換し、最後に置き換えた所の行へカーソルを置く（置き換えるものがなければ知らせるだけ）
    ReplaceAll,
    /// 選択中の文字列を検索語にする
    UseSelection,
    /// テキストが変わった（一致を数え直す）
    TextChanged,
    /// 読み込み中のタブ（仮の画面）に、読んだ中身を入れた（読み込み中は空の中身を探していた）。開いていれば、語を
    /// 打ったときと同じく、選択の位置（入れたあとのカーソル）から後ろの最初の一致（なければ先頭の一致）を選び、
    /// 数え直す。語が空か、正規表現を組み立てられなければ、選ばずに数え直すだけ。閉じていれば何もしない
    TextPopulated,
    /// 選択が変わった（何番目の一致かを合わせる）
    SelectionChanged,
    /// 頼んだ数え（[`FindEffect::Count`]）が済んだ。世代が今のものでなければ捨てる
    Counted {
        generation: u64,
        matches: Counted,
    },
}

/// バーが Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEffect {
    /// 範囲を選んで、見える位置までスクロールする
    Select(Range<usize>),
    /// テキストを置き換える（元に戻す履歴に積む）。1 つ置換（[`FindEvent::ReplaceCurrent`]）のときは、当てたあとに
    /// [`FindEvent::Replaced`] を渡す
    Replace {
        range: Range<usize>,
        text: UserText,
    },
    /// 入力欄にフォーカスを置いて、中身を全部選ぶ（検索欄の中身は今の検索語にそろえる）
    FocusField(Field),
    FocusEditor,
    Notify(FindNotice),
    /// できない操作だったことを知らせる
    Beep,
    /// 今のテキストで `query` の一致を数えてほしい（テキスト全体をなめるので、画面のスレッドの外で）。
    /// 済んだら [`count`] の結果を、`generation` を添えて [`FindEvent::Counted`] で返す（前の頼みは捨ててよい）
    Count {
        generation: u64,
        query: Pattern,
    },
    /// Vim の `/` `?` を打つ欄（[`AfterEnter::Vim`]）で起きたことを、Vim のコマンドラインに渡す。パターンは、渡す
    /// 読み方（[`VimSearchStep`] の `reading`）で読んでもらう
    VimSearch(VimSearchStep),
}

/// ステータスバーに出す知らせ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindNotice {
    NotFound,
    Replaced(usize),
}

impl FindNotice {
    /// エラーか（色を変えて出す）
    #[must_use]
    pub const fn is_error(self) -> bool {
        match self {
            Self::NotFound => true,
            Self::Replaced(_) => false,
        }
    }

    /// 利用者に見せる文
    #[must_use]
    pub fn message(self) -> Message {
        match self {
            Self::NotFound => Message::new("Not found"),
            Self::Replaced(count) => crate::message!("{} replaced", count),
        }
    }
}

/// 英語の文
impl std::fmt::Display for FindNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// 数えた一致: 前から上限までの一致（昇順で重ならず、空でない）と、上限より後ろにもまだあるか。ルーラー
/// （スクロールバーの溝）に出すマーク（近い一致をまとめたもの。[`RULER_RESOLUTION`]）も持つ
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counted {
    ranges: Vec<Range<usize>>,
    more: bool,
    ruler: Vec<Range<usize>>,
}

impl Counted {
    /// 数えた一致
    #[must_use]
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    /// 上限で数えるのをやめたか（後ろにもまだ一致がある）
    #[must_use]
    pub fn more(&self) -> bool {
        self.more
    }

    /// ルーラーに出すマーク（数えた一致のうち近いものを 1 つにまとめた範囲。昇順で重ならない）
    #[must_use]
    pub fn ruler(&self) -> &[Range<usize>] {
        &self.ruler
    }
}

/// `text` で `query` に一致する範囲を、前から `limit` 個まで数え、ルーラーに出すマークにまとめる（純粋。テキスト
/// 全体を走査するので、Shell は画面のスレッドの外で呼ぶ）。範囲は [`Pattern::matches`] の前から `limit` 個。
/// `line_count` は `text` の行の数（マークをまとめる目安。Shell は Rope から数えずに読む）
#[must_use]
pub fn count(query: &Pattern, text: &str, line_count: usize, limit: usize) -> Counted {
    let mut matches = query.matches(text);
    let ranges: Vec<_> = matches.by_ref().take(limit).collect();
    let more = ranges.len() == limit && matches.next().is_some();
    let ruler = ruler_marks(text, line_count, &ranges);
    Counted {
        ranges,
        more,
        ruler,
    }
}

/// ルーラーのマークをまとめる細かさ。一致と前の一致の間が、バイト数でテキストのこの分の 1 以下で、かつ改行の数で
/// 行の数のこの分の 1 以下なら、2 つを 1 つのマークにまとめる。
///
/// 値は、ルーラーの溝の高さ（論理ピクセル）より十分に大きくする。そうすると、まとめた一致の間はルーラーの上で
/// 1 ピクセルに満たず、まとめないときと見た目が変わらない（ルーラーを描く gpui-kit も、1 ピクセルの内に続くマークを
/// 1 つに描く）。まとめるのは、マークの数に比例して gpui-kit が位置を求め直す時間がかかるため（上限の 2 万個の一致を
/// そのまま渡すと、大きいテキストでは数え終わるたびに描くのが目に見えて遅れる）
pub const RULER_RESOLUTION: usize = 4096;

/// 数えた一致（昇順で重ならない）を、ルーラーに出すマークにまとめる（[`RULER_RESOLUTION`]）。まとめたマークは、
/// 最初の一致の頭から最後の一致の終わりまで。同じ行の一致でも、間が遠ければまとめない
fn ruler_marks(text: &str, line_count: usize, matches: &[Range<usize>]) -> Vec<Range<usize>> {
    let byte_gap = text.len() / RULER_RESOLUTION;
    let line_gap = line_count / RULER_RESOLUTION;
    let mut marks: Vec<Range<usize>> = Vec::new();
    for range in matches {
        let close = marks.last().is_some_and(|last| {
            range.start.saturating_sub(last.end) <= byte_gap
                && text
                    .get(last.end..range.start)
                    .unwrap_or_default()
                    .matches('\n')
                    .count()
                    <= line_gap
        });
        match marks.last_mut() {
            Some(last) if close => last.end = range.end,
            _ => marks.push(range.clone()),
        }
    }
    marks
}

/// 組み立てたクエリ（読めないパターンなら、そのエラー）
#[derive(Debug, Clone)]
enum Compiled {
    Ready(Pattern),
    Invalid(PatternError),
}

/// 一致の一覧が、今の検索語とテキストで数えたものか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freshness {
    /// 数え直しを頼んで、まだ届いていない（一覧は前の検索語・テキストのもの）
    Waiting,
    /// 今の検索語とテキストで数えた
    Fresh,
}

/// 検索欄のパターンの読み方（正規表現か・大文字小文字を区別するか）を、何で決めるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PatternReading {
    /// バーの切り替え（Cmd-F などで開いたバー）
    Toggles,
    /// 本文の `/` `?` で開いたときの読み方（閉じるまで。次へのボタンなどでふつうの検索バーにしても続く）。開いたときは
    /// Vim の読み方（正規表現で、大文字小文字は `case` の ignorecase と smartcase）で、打っている間にボタンを押したら、
    /// そのとき見せていた読み方を切り替えたもの（[`VimSearchReading::Fixed`]）
    Vim {
        case: CaseOptions,
        reading: VimSearchReading,
    },
}

#[derive(Debug, Clone)]
pub struct FindBar {
    state: BarState,
    pattern: String,
    replacement: String,
    /// バーの切り替え（正規表現か・大文字小文字を区別するか）。本文の `/` `?` で開いても変えない
    pattern_kind: PatternKind,
    case: CaseSensitivity,
    /// 検索欄のパターンを、バーの切り替えで読むか、`/` `?` で開いたときの読み方で読むか
    reading: PatternReading,
    query: Compiled,
    /// 数え直しの世代（頼むたびに 1 つ上げる。違う世代の結果は捨てる）
    generation: u64,
    /// 最後に受け取った数え（数え直しが届くまでは前のもの）
    counted: Counted,
    freshness: Freshness,
    /// 選択: 最後に受け取ったもの。バーが一致を選んだら、その一致（今いる一致は、これと同じ一致）
    selection: Range<usize>,
    /// 検索欄の Enter のあと、バーをどうするか（最後に開いた入口のもの）
    after_enter: AfterEnter,
}

impl Default for FindBar {
    fn default() -> Self {
        Self::new()
    }
}

impl FindBar {
    #[must_use]
    pub fn new() -> Self {
        let kind = PatternKind::default();
        let case = CaseSensitivity::default();
        Self {
            state: BarState::Hidden,
            pattern: String::new(),
            replacement: String::new(),
            pattern_kind: kind,
            case,
            reading: PatternReading::Toggles,
            query: build("", kind, case),
            generation: 0,
            counted: Counted::default(),
            freshness: Freshness::Fresh,
            selection: 0..0,
            after_enter: AfterEnter::Stay,
        }
    }

    /// 開いているか
    #[must_use]
    pub fn state(&self) -> BarState {
        self.state
    }

    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    #[must_use]
    pub fn replacement(&self) -> &str {
        &self.replacement
    }

    /// 検索欄のパターンを正規表現として読むか（正規表現のボタンが見せる）。本文の `/` `?` で開いている間は、その
    /// 読み方のもの
    #[must_use]
    pub fn pattern_kind(&self) -> PatternKind {
        self.reading_now().0
    }

    /// 大文字小文字を区別するか（大文字小文字のボタンが見せる）。本文の `/` `?` で開いて Vim の読み方で読んでいる
    /// 間は、打ったパターンを ignorecase と smartcase で読んだもの（smartcase なら、大文字を打つと区別する）
    #[must_use]
    pub fn case_sensitivity(&self) -> CaseSensitivity {
        self.reading_now().1
    }

    /// 今、検索欄のパターンをどう読むか（正規表現か・大文字小文字を区別するか）
    fn reading_now(&self) -> (PatternKind, CaseSensitivity) {
        match self.reading {
            PatternReading::Toggles => (self.pattern_kind, self.case),
            PatternReading::Vim { case, reading } => reading.resolve(self.searched(), case, None),
        }
    }

    /// Vim に渡す読み方: `/` `?` で開いたときの読み方。バーの切り替えで読んでいるなら、その切り替え
    fn vim_reading(&self) -> VimSearchReading {
        match self.reading {
            PatternReading::Vim { reading, .. } => reading,
            PatternReading::Toggles => VimSearchReading::Fixed {
                kind: self.pattern_kind,
                case: self.case,
            },
        }
    }

    /// 大文字小文字のボタンを押した: 今の読み方の、大文字小文字を区別するかだけを切り替える
    fn toggle_case(&mut self) {
        let (kind, case) = self.reading_now();
        let case = match case {
            CaseSensitivity::Insensitive => CaseSensitivity::Sensitive,
            CaseSensitivity::Sensitive => CaseSensitivity::Insensitive,
        };
        self.switch_reading(kind, case);
    }

    /// 正規表現のボタンを押した: 今の読み方の、正規表現として読むかだけを切り替える
    fn toggle_regex(&mut self) {
        let (kind, case) = self.reading_now();
        let kind = match kind {
            PatternKind::Literal => PatternKind::Regex,
            PatternKind::Regex => PatternKind::Literal,
        };
        self.switch_reading(kind, case);
    }

    /// 読み方を `kind` と `case` にする。`/` `?` で開いたときの読み方で読んでいるなら、その読み方だけを変え、バーの
    /// 切り替えは変えない
    fn switch_reading(&mut self, kind: PatternKind, case: CaseSensitivity) {
        match &mut self.reading {
            PatternReading::Toggles => {
                self.pattern_kind = kind;
                self.case = case;
            }
            PatternReading::Vim { reading, .. } => {
                *reading = VimSearchReading::Fixed { kind, case };
            }
        }
    }

    /// 探すパターン: Vim の `/` `?` を打つ欄なら区切りの後ろ（Vim のオフセット）を除いた所、ほかは検索欄の全体
    fn searched(&self) -> &str {
        match self.after_enter {
            AfterEnter::Vim(direction) => {
                crate::vim::typed_search_pattern(&self.pattern, direction)
            }
            AfterEnter::Stay | AfterEnter::Close => &self.pattern,
        }
    }

    /// 数えた一致（前から多くても [`COUNT_LIMIT`] 個。数え直しが届くまでは前の検索語・テキストのもの）
    #[must_use]
    pub fn matches(&self) -> &[Range<usize>] {
        self.counted.ranges()
    }

    /// 数えた一致より後ろにも、まだ一致があるか（上限で数えるのをやめた）
    #[must_use]
    pub fn more(&self) -> bool {
        self.counted.more()
    }

    /// ルーラーに出すマーク（[`Self::matches`] の近い一致をまとめたもの。[`RULER_RESOLUTION`]）
    #[must_use]
    pub fn ruler_marks(&self) -> &[Range<usize>] {
        self.counted.ruler()
    }

    /// 一致がないと分かっているか（読めない正規表現・空の検索語・数え終えて 0 件）。数え直しを待っている間は
    /// 分からないので false
    #[must_use]
    pub fn has_no_matches(&self) -> bool {
        self.freshness == Freshness::Fresh && self.counted.ranges.is_empty()
    }

    /// 数えた一覧（[`Self::matches`]・[`Self::current`]）が、今の検索語とテキストのものか。開いていて、数え直しを
    /// 待っていないときだけ（閉じている間はテキストが変わっても数え直さないので、一覧は古いかもしれない）
    #[must_use]
    pub fn is_counted(&self) -> bool {
        self.state == BarState::Open && self.freshness == Freshness::Fresh
    }

    /// 選んでいる一致の番号（0 始まり）。選択が数えた一致のどれかと同じときだけ（数えた一覧を二分探索する）
    #[must_use]
    pub fn current(&self) -> Option<usize> {
        let ranges = self.matches();
        let index = ranges.partition_point(|range| range.start < self.selection.start);
        ranges
            .get(index)
            .filter(|range| **range == self.selection)
            .map(|_| index)
    }

    /// Tab・Shift-Tab で `from` の欄から移る先。開いていれば、いつももう一方の欄（欄は 2 つなので、どちらのキーでも
    /// 2 つの欄の間をめぐる）。閉じていれば移らない（`None`）
    #[must_use]
    pub fn next_field(&self, from: Field) -> Option<Field> {
        match self.state {
            BarState::Hidden => None,
            BarState::Open => Some(match from {
                Field::Pattern => Field::Replacement,
                Field::Replacement => Field::Pattern,
            }),
        }
    }

    /// 開いていれば、見えている行（`lines`。0 始まりで終わりを含まない）にかかる一致を前から多くても `limit` 個、
    /// 選んでいる一致を今いる一致にして返す（画面が塗る。閉じていれば空）。
    ///
    /// 一致は数えた一覧を使わず、見えている行を直に探す（数え終わりを待たず、上限より後ろでも塗る）ので、手間は
    /// 見えている行の長さで決まる。範囲は重ならず昇順
    #[must_use]
    pub fn marks<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        match self.painted_query() {
            Some(query) => marks_of(query, &self.selection, text, lines, limit),
            None => Vec::new(),
        }
    }

    /// 開いていて、読める空でない検索語なら、一致の塗りを求める値（今の検索語と選んでいる所。[`Self::marks`] と
    /// 同じ塗りを求める）。描くたびにバーを渡さない画面（本文の画面）が持つ
    #[must_use]
    pub fn highlight(&self) -> Option<FindBarHighlight> {
        self.painted_query().map(|query| FindBarHighlight {
            query: query.clone(),
            selection: self.selection.clone(),
        })
    }

    /// 塗る検索語: 開いていて、読める空でない語のときだけ
    fn painted_query(&self) -> Option<&Pattern> {
        if self.state == BarState::Hidden {
            return None;
        }
        match &self.query {
            Compiled::Ready(query) if query.regex().is_some() => Some(query),
            Compiled::Ready(_) | Compiled::Invalid(_) => None,
        }
    }

    /// パターンが正規表現として読めないときのエラー
    #[must_use]
    pub fn error(&self) -> Option<&PatternError> {
        match &self.query {
            Compiled::Ready(_) => None,
            Compiled::Invalid(error) => Some(error),
        }
    }

    /// Vim の `/` `?` を打つ欄として開いているか（[`AfterEnter::Vim`]）
    #[must_use]
    pub fn types_vim_search(&self) -> bool {
        self.state == BarState::Open && matches!(self.after_enter, AfterEnter::Vim(_))
    }

    pub fn handle<T: TextSource + ?Sized>(
        &mut self,
        event: FindEvent<'_>,
        text: &T,
        selection: Range<usize>,
    ) -> Vec<FindEffect> {
        self.selection = selection.clone();
        let mut effects = self.leave_vim_search(&event);
        effects.extend(match event {
            FindEvent::Show => self.show_as_the_bar(text, &selection, AfterEnter::Stay),
            FindEvent::ShowAsVimSearch => self.show_as_the_bar(text, &selection, AfterEnter::Close),
            FindEvent::ShowForVimSearch { direction, case } => {
                let reading = PatternReading::Vim {
                    case,
                    reading: VimSearchReading::default(),
                };
                let seed = single_line(text, &selection);
                self.show(seed, AfterEnter::Vim(direction), reading)
            }
            FindEvent::Hide => {
                let cancelled = self
                    .types_vim_search()
                    .then_some(FindEffect::VimSearch(VimSearchStep::Cancelled));
                cancelled.into_iter().chain(self.hide()).collect()
            }
            FindEvent::PatternChanged(pattern) => {
                pattern.as_str().clone_into(&mut self.pattern);
                self.typed(text, &selection)
            }
            FindEvent::ReplacementChanged(replacement) => {
                replacement.as_str().clone_into(&mut self.replacement);
                Vec::new()
            }
            FindEvent::ToggleCaseSensitivity => {
                self.toggle_case();
                self.typed(text, &selection)
            }
            FindEvent::ToggleRegex => {
                self.toggle_regex();
                self.typed(text, &selection)
            }
            FindEvent::Next(direction) => self.next(text, &selection, direction),
            FindEvent::Enter(direction) => match self.after_enter {
                AfterEnter::Vim(_) => {
                    let submitted = VimSearchStep::Submitted {
                        text: UserText::from(self.pattern.clone()),
                        reading: self.vim_reading(),
                    };
                    std::iter::once(FindEffect::VimSearch(submitted))
                        .chain(self.hide())
                        .collect()
                }
                AfterEnter::Close => {
                    let mut effects = self.next(text, &selection, direction);
                    effects.extend(self.hide());
                    effects
                }
                AfterEnter::Stay => self.next(text, &selection, direction),
            },
            FindEvent::ReplaceCurrent => self.replace_current(text, selection),
            FindEvent::Replaced { end } => self.select_after_replacing(text, end),
            FindEvent::ReplaceAll => self.replace_all(text),
            FindEvent::UseSelection => match single_line(text, &selection) {
                Some(selected) => {
                    self.pattern = self.escape(&selected);
                    self.rebuild();
                    self.recount().into_iter().collect()
                }
                None => vec![FindEffect::Beep],
            },
            FindEvent::TextChanged => match self.state {
                BarState::Hidden => Vec::new(),
                BarState::Open => self.recount().into_iter().collect(),
            },
            FindEvent::TextPopulated => match (self.state, self.after_enter) {
                (BarState::Hidden, _) => Vec::new(),
                // 一致へ動くのは Vim なので、数え直すだけ
                (BarState::Open, AfterEnter::Vim(_)) => {
                    self.rebuild();
                    self.recount().into_iter().collect()
                }
                (BarState::Open, AfterEnter::Stay | AfterEnter::Close) => {
                    self.incremental(text, &selection)
                }
            },
            FindEvent::SelectionChanged => Vec::new(),
            FindEvent::Counted {
                generation,
                matches,
            } => {
                if generation == self.generation {
                    self.counted = matches;
                    self.freshness = Freshness::Fresh;
                }
                Vec::new()
            }
        });
        effects
    }

    /// Vim の `/` `?` を打つ欄で、バーの機能（次・前の一致へ・置換・選択を検索語にする）を使ったら、ふつうの検索バー
    /// （[`AfterEnter::Stay`]）にする: Vim の検索を取り消し（Vim は開く前の所へ戻る）、検索欄の全体を検索語として
    /// 読み直す。読み方は、閉じるまで `/` `?` で開いたときのまま。バーは開いたまま、続けて Enter で一致を送れる。
    /// ほかのときは何もしない
    fn leave_vim_search(&mut self, event: &FindEvent<'_>) -> Vec<FindEffect> {
        let uses_the_bar = matches!(
            event,
            FindEvent::Next(_)
                | FindEvent::ReplaceCurrent
                | FindEvent::ReplaceAll
                | FindEvent::UseSelection
        );
        if !uses_the_bar || !self.types_vim_search() {
            return Vec::new();
        }
        self.after_enter = AfterEnter::Stay;
        self.rebuild();
        std::iter::once(FindEffect::VimSearch(VimSearchStep::Cancelled))
            .chain(self.recount())
            .collect()
    }

    /// 検索語か切り替えが変わった: Vim の `/` `?` を打つ欄なら、数え直して、打った文字列と読み方を Vim に渡す
    /// （一致へ動くのは Vim）。ほかは、選択の位置から後ろの最初の一致を選んで数え直す
    fn typed<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: &Range<usize>,
    ) -> Vec<FindEffect> {
        match self.after_enter {
            AfterEnter::Vim(_) => {
                self.rebuild();
                let typed = VimSearchStep::Typed {
                    text: UserText::from(self.pattern.clone()),
                    reading: self.vim_reading(),
                };
                std::iter::once(FindEffect::VimSearch(typed))
                    .chain(self.recount())
                    .collect()
            }
            AfterEnter::Stay | AfterEnter::Close => self.incremental(text, selection),
        }
    }

    /// 検索バーの入口（Cmd-F・置換・メニュー・パレット・プレビューの `/`）でバーを開く。パターンはバーの切り替えで
    /// 読む。Vim の `/` `?` を打つ欄だったら、Vim の検索を取り消して（Vim は開く前の所とモードへ戻る）、ふつうの
    /// 検索バーとして開き直す。そのとき検索語は打った文字のまま（Vim が一致まで広げた選択を、検索語にしない）
    fn show_as_the_bar<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: &Range<usize>,
        after_enter: AfterEnter,
    ) -> Vec<FindEffect> {
        if !self.types_vim_search() {
            let seed = single_line(text, selection);
            return self.show(seed, after_enter, PatternReading::Toggles);
        }
        std::iter::once(FindEffect::VimSearch(VimSearchStep::Cancelled))
            .chain(self.show(None, after_enter, PatternReading::Toggles))
            .collect()
    }

    /// バーを開いて、検索欄にフォーカスする（`seed` があれば、それを検索語にする。選択の 1 行）。検索欄の Enter の
    /// あとどうするかと、パターンを何で読むか（`reading`。開いた入口で決まる）を覚える
    fn show(
        &mut self,
        seed: Option<String>,
        after_enter: AfterEnter,
        reading: PatternReading,
    ) -> Vec<FindEffect> {
        self.state = BarState::Open;
        self.after_enter = after_enter;
        self.reading = reading;
        if let Some(selected) = seed {
            self.pattern = self.escape(&selected);
        }
        self.rebuild();
        std::iter::once(FindEffect::FocusField(Field::Pattern))
            .chain(self.recount())
            .collect()
    }

    /// バーを閉じて、フォーカスを本文に戻す。Vim の `/` `?` を打つ欄だったら、ふつうの検索バーに戻す（閉じたあとの
    /// 「次の一致」や選択を検索語にするのは、検索バーの決まりで動く。検索語は Vim に渡したパターンの所のまま）。
    /// `/` `?` で開いたときの読み方は捨て、次に読み直すときはバーの切り替えで読む（探すクエリは、読み直すまで閉じる
    /// 前のまま）
    fn hide(&mut self) -> Vec<FindEffect> {
        self.state = BarState::Hidden;
        if let AfterEnter::Vim(_) = self.after_enter {
            self.after_enter = AfterEnter::Stay;
        }
        self.reading = PatternReading::Toggles;
        // 数えている途中のものは捨てる（一覧は残す。開き直したら数え直す）
        self.generation += 1;
        vec![FindEffect::FocusEditor]
    }

    /// 正規表現として読むときは、選択した文字列を文字どおりに探せるように逃がす
    fn escape(&self, selected: &str) -> String {
        match self.pattern_kind() {
            PatternKind::Literal => selected.to_string(),
            PatternKind::Regex => regex::escape(selected),
        }
    }

    /// パターンと読み方からクエリを組み立て直す（一致の一覧は数え直しが届くまで前のまま）。Vim の `/` `?` を打つ欄
    /// なら、区切りの後ろ（Vim のオフセット）を除いた所を探す
    fn rebuild(&mut self) {
        let (kind, case) = self.reading_now();
        self.query = build(self.searched(), kind, case);
    }

    /// 一致を数え直す: 世代を上げ、開いていて探すものがあれば裏で数えるよう頼む。読めない正規表現・空の検索語なら、
    /// 一致はないとその場で決める
    fn recount(&mut self) -> Option<FindEffect> {
        self.generation += 1;
        match &self.query {
            Compiled::Ready(query) if query.regex().is_some() => {
                self.freshness = Freshness::Waiting;
                (self.state == BarState::Open).then(|| FindEffect::Count {
                    generation: self.generation,
                    query: query.clone(),
                })
            }
            Compiled::Ready(_) | Compiled::Invalid(_) => {
                self.counted = Counted::default();
                self.freshness = Freshness::Fresh;
                None
            }
        }
    }

    /// 入力に合わせて、選択の位置から後ろの最初の一致を選び（なければ先頭の一致）、一致を数え直す
    fn incremental<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: &Range<usize>,
    ) -> Vec<FindEffect> {
        self.rebuild();
        let selected = self.select_from(text, selection.start);
        selected.into_iter().chain(self.recount()).collect()
    }

    /// `from` から後ろの最初の一致（なければ先頭の一致）を選ぶ（一致がなければ `None`）
    fn select_from<T: TextSource + ?Sized>(&mut self, text: &T, from: usize) -> Option<FindEffect> {
        let query = self.searchable()?;
        let found = query.find_next(&text.whole(), from, Direction::Forward)?;
        Some(self.select(found))
    }

    /// 探せるクエリ（組み立てられて、空でない）
    fn searchable(&self) -> Option<&Pattern> {
        match &self.query {
            Compiled::Ready(query) => query.regex().map(|_| query),
            Compiled::Invalid(_) => None,
        }
    }

    /// 一致を選ぶ（今いる一致にする）
    fn select(&mut self, found: Range<usize>) -> FindEffect {
        self.selection = found.clone();
        FindEffect::Select(found)
    }

    fn next<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: &Range<usize>,
        direction: Direction,
    ) -> Vec<FindEffect> {
        if let Compiled::Invalid(_) = self.query {
            return vec![FindEffect::Beep];
        }
        let origin = match direction {
            Direction::Forward => selection.start + selection.len().max(1),
            Direction::Backward => selection.start,
        };
        let found = self.searchable().and_then(|query| {
            let all = text.whole();
            query.find_next(&all, origin.min(all.len()), direction)
        });
        match found {
            Some(found) => vec![self.select(found)],
            None => vec![FindEffect::Notify(FindNotice::NotFound)],
        }
    }

    /// 選んでいる一致に入れる文字列で置き換えるよう頼む（テキスト全体は作らない。次の一致は、当てたあとの
    /// [`FindEvent::Replaced`] で選ぶ）。一致を選んでいなければ、まず次の一致を選ぶ
    fn replace_current<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: Range<usize>,
    ) -> Vec<FindEffect> {
        let inserted = self.searchable().and_then(|query| {
            let replacement = query.replacement(&self.replacement);
            query.expand_at(&text.whole(), selection.clone(), &replacement)
        });
        match inserted {
            Some(inserted) => vec![FindEffect::Replace {
                range: selection,
                text: inserted.into(),
            }],
            None => self.next(text, &selection, Direction::Forward),
        }
    }

    /// 1 つ置換を当てたあとのテキストで、入れた文字の後ろ（`end`）から次の一致を選ぶ（なければ選ばない）
    fn select_after_replacing<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        end: usize,
    ) -> Vec<FindEffect> {
        self.selection = end..end;
        let found = self.searchable().and_then(|query| {
            let all = text.whole();
            query.find_next(&all, end.min(all.len()), Direction::Forward)
        });
        found.map(|found| self.select(found)).into_iter().collect()
    }

    /// すべて置換する（1 回の編集なので、元に戻すのも 1 回）。置き換えるのは数えた一致（空でない一致。
    /// [`EmptyMatches::Skipped`]）だけで、最初の一致の頭から最後の一致の終わりまでを 1 回で置き換える
    /// （[`Pattern::replace_span`]）。
    /// カーソルは、最後に置き換えた所の行の最初の空白でない文字へ（Neovim の `:%s` と同じ。置換文字列に改行が
    /// あれば、その後ろの行。[`crate::vim::first_non_blank_at`]。置き換えたあとのテキストは写さずに [`Patched`] で読む）。
    /// 置き換えるものがなければ知らせるだけ（読めない正規表現なら [`FindEffect::Beep`]、一致がなければ
    /// 「見つからない」）
    fn replace_all<T: TextSource + ?Sized>(&mut self, text: &T) -> Vec<FindEffect> {
        if let Compiled::Invalid(_) = self.query {
            return vec![FindEffect::Beep];
        }
        let span = self.searchable().and_then(|query| {
            query.replace_span(
                &text.whole(),
                &query.replacement(&self.replacement),
                EmptyMatches::Skipped,
            )
        });
        let Some(span) = span else {
            return vec![FindEffect::Notify(FindNotice::NotFound)];
        };
        let cursor = {
            let replaced = Patched::new(text, span.range.clone(), &span.text);
            crate::vim::first_non_blank_at(&replaced, span.last_replaced.end)
        };
        self.selection = cursor..cursor;
        vec![
            FindEffect::Replace {
                range: span.range,
                text: span.text.into(),
            },
            FindEffect::Select(cursor..cursor),
            FindEffect::Notify(FindNotice::Replaced(span.count)),
        ]
    }
}

/// 検索バーの一致の塗りを求める値（[`FindBar::highlight`]）: 組み立てた検索語と、選んでいる所（同じ一致を今いる
/// 一致として濃くする）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindBarHighlight {
    query: Pattern,
    selection: Range<usize>,
}

impl FindBarHighlight {
    /// 見えている行（`lines`）にかかる一致を前から多くても `limit` 個、選んでいる一致を今いる一致にして返す
    /// （[`FindBar::marks`] と同じ）
    #[must_use]
    pub fn marks<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        marks_of(&self.query, &self.selection, text, lines, limit)
    }
}

/// `query` の、見えている行（`lines`）にかかる一致を前から多くても `limit` 個、`selection` と同じ一致を今いる一致に
/// して返す（見えている行を直に探す）
fn marks_of<T: TextSource + ?Sized>(
    query: &Pattern,
    selection: &Range<usize>,
    text: &T,
    lines: Range<usize>,
    limit: usize,
) -> Vec<MatchMark> {
    let Some(span) = match_marks::line_span(text, lines) else {
        return Vec::new();
    };
    let start = span.start;
    let window = text.slice(span);
    let ranges: Vec<Range<usize>> = query
        .matches(&window)
        .map(|range| range.start + start..range.end + start)
        .take(limit)
        .collect();
    let current = ranges.contains(selection).then(|| selection.clone());
    match_marks::marks(&ranges, current)
}

fn build(pattern: &str, kind: PatternKind, case: CaseSensitivity) -> Compiled {
    match Pattern::new(pattern, kind, case) {
        Ok(query) => Compiled::Ready(query),
        Err(error) => Compiled::Invalid(error),
    }
}

/// 選択が空でなく 1 行に収まっていれば、その文字列
fn single_line<T: TextSource + ?Sized>(text: &T, selection: &Range<usize>) -> Option<String> {
    if selection.is_empty() {
        return None;
    }
    let selected = text.slice(selection.clone());
    (!selected.is_empty() && !selected.contains('\n')).then_some(selected)
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "一致する範囲が 1 つだけの期待値を書く"
)]
mod tests {
    use super::*;
    use crate::pattern::match_marks::MatchMarkKind;
    use crate::text::{EditableText as _, StringText};

    /// テキストと選択を持ち、バーの `FindEffect` を当てていく。数え直しの頼み（`Count`）は、Shell が裏でするのと
    /// 同じく数えて、その場で `Counted` を返す（[`Harness::send`]）。選ぶ依頼は選択に当てる
    struct Harness {
        bar: FindBar,
        text: StringText,
        selection: Range<usize>,
    }

    impl Harness {
        fn new(text: &str) -> Self {
            Self {
                bar: FindBar::new(),
                text: StringText::new(text),
                selection: 0..0,
            }
        }

        /// 起きたことを渡す。数え直しの頼みはその場で数えて返し（返す依頼からは除く）、選ぶ依頼は選択に当てる
        fn send(&mut self, event: FindEvent<'_>) -> Vec<FindEffect> {
            let effects = self.send_raw(event);
            let mut rest = Vec::new();
            for effect in effects {
                match effect {
                    FindEffect::Count { generation, query } => {
                        let matches = count(
                            &query,
                            self.text.as_str(),
                            self.text.line_count(),
                            COUNT_LIMIT,
                        );
                        self.send_raw(FindEvent::Counted {
                            generation,
                            matches,
                        });
                    }
                    other => rest.push(other),
                }
            }
            rest
        }

        /// 起きたことを渡し、返った依頼をそのまま返す（数えない。選ぶ依頼は選択に当てる）
        fn send_raw(&mut self, event: FindEvent<'_>) -> Vec<FindEffect> {
            let effects = self.bar.handle(event, &self.text, self.selection.clone());
            for effect in &effects {
                if let FindEffect::Select(range) = effect {
                    self.selection = range.clone();
                }
            }
            effects
        }

        /// 選択を変えて、バーに知らせる
        fn select(&mut self, range: Range<usize>) {
            self.selection = range;
            self.send(FindEvent::SelectionChanged);
        }

        /// テキストを置き換えて（Shell がエディタに当てるのと同じ）、選択を入れた文字の後ろにする
        fn apply(&mut self, range: Range<usize>, text: &str) {
            self.text.replace(range.clone(), text);
            let end = range.start + text.len();
            self.selection = end..end;
        }

        /// 1 つ置換: 頼まれた置き換えを当ててから、当てたことを知らせ（Shell と同じ道）、テキストが変わったことも
        /// 知らせる。返った依頼を順に並べて返す
        fn replace_current(&mut self) -> Vec<FindEffect> {
            let mut effects = self.send(FindEvent::ReplaceCurrent);
            let replaced = effects.iter().find_map(|effect| match effect {
                FindEffect::Replace { range, text } => Some((range.clone(), text.clone())),
                _ => None,
            });
            if let Some((range, text)) = replaced {
                self.apply(range.clone(), &text);
                effects.extend(self.send(FindEvent::Replaced {
                    end: range.start + text.len(),
                }));
                effects.extend(self.send(FindEvent::TextChanged));
            }
            effects
        }
    }

    #[test]
    fn selects_first_match_while_typing() {
        let mut h = Harness::new("a1 a2 a3");
        assert_eq!(
            h.send(FindEvent::Show),
            [FindEffect::FocusField(Field::Pattern)]
        );
        assert_eq!(
            h.send(FindEvent::PatternChanged("a".into())),
            [FindEffect::Select(0..1)]
        );
        assert_eq!(h.bar.matches().len(), 3);
        assert_eq!(h.bar.current(), Some(0));
    }

    /// 打っても、その場では一致を集めない: 選ぶのは次の一致 1 つで、数えるのは頼むだけ。一覧は、数えた結果が
    /// 届くまで前のまま（届いたら入れ替わる）
    #[test]
    fn typing_selects_one_match_and_asks_to_count_the_rest() {
        let mut h = Harness::new("a1 a2 a3 a2");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(h.bar.matches(), [0..1, 3..4, 6..7, 9..10]);
        let effects = h.send_raw(FindEvent::PatternChanged("a2".into()));
        let (generation, query) = count_request(&effects);
        assert_eq!(
            effects,
            [
                FindEffect::Select(3..5),
                FindEffect::Count {
                    generation,
                    query: query.clone()
                }
            ]
        );
        assert_eq!(query.text(), "a2");
        assert_eq!(h.bar.matches(), [0..1, 3..4, 6..7, 9..10], "前の一覧のまま");
        assert!(!h.bar.has_no_matches());
        let matches = count(&query, h.text.as_str(), h.text.line_count(), COUNT_LIMIT);
        h.send_raw(FindEvent::Counted {
            generation,
            matches,
        });
        assert_eq!(h.bar.matches(), [3..5, 9..11]);
        assert_eq!(h.bar.current(), Some(0));
    }

    /// 返った依頼のうち、数え直しの頼みの世代とクエリ
    fn count_request(effects: &[FindEffect]) -> (u64, Pattern) {
        effects
            .iter()
            .find_map(|effect| match effect {
                FindEffect::Count { generation, query } => Some((*generation, query.clone())),
                _ => None,
            })
            .expect("数えるよう頼んでいない")
    }

    /// 何を読んだかを数える `TextSource`（テキスト全体を写したかを確かめる）
    struct Recording {
        text: StringText,
        whole: std::cell::Cell<usize>,
    }

    impl TextSource for Recording {
        fn len(&self) -> usize {
            self.text.len()
        }

        fn line_count(&self) -> usize {
            self.text.line_count()
        }

        fn line_start(&self, line: usize) -> usize {
            self.text.line_start(line)
        }

        fn line_of(&self, offset: usize) -> usize {
            self.text.line_of(offset)
        }

        fn line(&self, line: usize) -> std::borrow::Cow<'_, str> {
            self.text.line(line)
        }

        fn whole(&self) -> std::borrow::Cow<'_, str> {
            self.whole.set(self.whole.get() + 1);
            self.text.whole()
        }
    }

    /// バーを開いたまま本文が変わっても、その場ではテキスト全体を読まない（数えるのを頼むだけ）。選択が変わった
    /// ときも読まない
    #[test]
    fn text_changes_while_open_only_ask_to_count() {
        let mut bar = FindBar::new();
        let text = Recording {
            text: StringText::new("ab ab"),
            whole: std::cell::Cell::new(0),
        };
        bar.handle(FindEvent::Show, &text, 0..0);
        bar.handle(FindEvent::PatternChanged("ab".into()), &text, 0..0);
        let read = text.whole.get();
        let effects = bar.handle(FindEvent::TextChanged, &text, 0..0);
        assert!(
            matches!(effects.as_slice(), [FindEffect::Count { .. }]),
            "{effects:?}"
        );
        assert_eq!(bar.handle(FindEvent::SelectionChanged, &text, 3..5), []);
        assert_eq!(text.whole.get(), read, "テキスト全体を読んだ");
    }

    /// 空の検索語・読めない正規表現なら、数えるまでもなく一致はない（頼まない）
    #[test]
    fn nothing_to_count_for_an_empty_or_invalid_pattern() {
        let mut h = Harness::new("a(");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(h.send_raw(FindEvent::PatternChanged("".into())), []);
        assert!(h.bar.has_no_matches());
        assert_eq!(h.bar.matches(), [] as [Range<usize>; 0]);
        h.send(FindEvent::ToggleRegex);
        assert_eq!(h.send_raw(FindEvent::PatternChanged("(".into())), []);
        assert!(h.bar.has_no_matches());
    }

    /// 上限まで数えたら、それより後ろにもあることを覚える
    #[test]
    fn counting_stops_at_the_limit() {
        let query = Pattern::new("a", PatternKind::Literal, CaseSensitivity::Sensitive).unwrap();
        let at_limit = count(&query, "aaa", 1, 3);
        assert_eq!(
            (at_limit.ranges(), at_limit.more()),
            (&[0..1, 1..2, 2..3][..], false)
        );
        let over = count(&query, "aaaa", 1, 3);
        assert_eq!(
            (over.ranges(), over.more()),
            (&[0..1, 1..2, 2..3][..], true)
        );
        let mut h = Harness::new(&"a".repeat(COUNT_LIMIT + 1));
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!((h.bar.matches().len(), h.bar.more()), (COUNT_LIMIT, true));
    }

    /// ルーラーのマーク: 検索語 `ab` で `text`（行の数は `line_count`）を数えたもの
    fn ruler_of(text: &str, line_count: usize) -> Vec<Range<usize>> {
        let query = Pattern::new("ab", PatternKind::Literal, CaseSensitivity::Sensitive).unwrap();
        count(&query, text, line_count, COUNT_LIMIT)
            .ruler()
            .to_vec()
    }

    /// 小さいテキストでは、間のない一致だけを 1 つのマークにまとめる（まとめる目安が 0 バイト・0 行）
    #[test]
    fn small_texts_merge_only_touching_matches_on_the_ruler() {
        assert_eq!(ruler_of("abab ab\nab", 2), [0..4, 5..7, 8..10]);
    }

    /// 間がテキストの `1/RULER_RESOLUTION` のバイト数以下の一致は、1 つのマークにまとめる
    #[test]
    fn close_matches_share_one_ruler_mark() {
        // 1 行で 40,960 バイトなので、目安は 10 バイト
        let mut text = format!("ab{}ab{}ab", ".".repeat(10), ".".repeat(11));
        text.push_str(&".".repeat(RULER_RESOLUTION * 10 - text.len()));
        assert_eq!(ruler_of(&text, 1), [0..14, 25..27]);
    }

    /// バイト数で近くても、間の改行が行の数の `1/RULER_RESOLUTION` より多ければまとめない
    #[test]
    fn matches_with_many_lines_between_get_their_own_ruler_marks() {
        // 8,192 行なので、目安は 2 行
        let mut text = String::from("ab\n\nab\n\n\nab");
        let line_count = RULER_RESOLUTION * 2;
        text.push_str(&"\n".repeat(line_count - 1 - text.matches('\n').count()));
        text.push_str(&".".repeat(RULER_RESOLUTION * 10));
        assert_eq!(ruler_of(&text, line_count), [0..6, 9..11]);
    }

    #[test]
    fn typing_selects_match_after_cursor() {
        let mut h = Harness::new("ab ab ab");
        h.select(4..4);
        assert_eq!(
            h.send(FindEvent::PatternChanged("ab".into())),
            [FindEffect::Select(6..8)]
        );
        h.select(7..7);
        // 後ろになければ先頭に戻る
        assert_eq!(
            h.send(FindEvent::PatternChanged("ab".into())),
            [FindEffect::Select(0..2)]
        );
    }

    #[test]
    fn next_and_previous() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        h.select(0..1);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(3..4)]
        );
        h.select(3..4);
        assert_eq!(h.bar.current(), Some(1));
        assert_eq!(
            h.send(FindEvent::Next(Direction::Backward)),
            [FindEffect::Select(0..1)]
        );
    }

    /// 検索バーとして開いたら、検索欄の Enter・Shift-Enter は次・前の一致を選ぶだけで、バーは開いたまま
    #[test]
    fn enter_keeps_the_bar_open_when_shown_as_the_bar() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        h.select(0..1);
        assert_eq!(
            h.send(FindEvent::Enter(Direction::Forward)),
            [FindEffect::Select(3..4)]
        );
        assert_eq!(h.bar.state(), BarState::Open);
        h.select(3..4);
        assert_eq!(
            h.send(FindEvent::Enter(Direction::Backward)),
            [FindEffect::Select(0..1)]
        );
        assert_eq!(h.bar.state(), BarState::Open);
    }

    /// Vim の `/` のように開いたら、検索欄の Enter で一致を選んでから閉じ、本文に戻る。閉じたあとも、次へ・前へは
    /// 同じ検索語で一致を送る（`n` `N`）
    #[test]
    fn enter_closes_the_bar_when_shown_as_a_vim_search() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::ShowAsVimSearch);
        h.send(FindEvent::PatternChanged("a".into()));
        h.select(0..1);
        assert_eq!(
            h.send(FindEvent::Enter(Direction::Forward)),
            [FindEffect::Select(3..4), FindEffect::FocusEditor]
        );
        assert_eq!(h.bar.state(), BarState::Hidden);
        h.select(3..4);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(6..7)]
        );
    }

    /// Vim の `/` のように開いたら、見つからなくても Enter で閉じる（Neovim の `/` も、見つからなければ知らせて
    /// コマンドラインを閉じる）
    #[test]
    fn enter_closes_a_vim_search_even_when_nothing_is_found() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::ShowAsVimSearch);
        h.send(FindEvent::PatternChanged("z".into()));
        assert_eq!(
            h.send(FindEvent::Enter(Direction::Forward)),
            [
                FindEffect::Notify(FindNotice::NotFound),
                FindEffect::FocusEditor
            ]
        );
        assert_eq!(h.bar.state(), BarState::Hidden);
    }

    /// Enter のあとどうするかは、最後に開いた入口で決まる（Vim の `/` のように開いたあと、検索バーとして開き直せば
    /// 開いたまま）
    #[test]
    fn showing_again_as_the_bar_keeps_it_open_after_enter() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::ShowAsVimSearch);
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        h.select(0..1);
        h.send(FindEvent::Enter(Direction::Forward));
        assert_eq!(h.bar.state(), BarState::Open);
    }

    /// 本文の `/` `?`（向き `direction`）で、Vim の既定の大文字小文字の設定（ignorecase と smartcase）で開く
    fn vim_search(direction: Direction) -> FindEvent<'static> {
        FindEvent::ShowForVimSearch {
            direction,
            case: CaseOptions::default(),
        }
    }

    /// 打った文字列 `text` を、Vim の読み方で読んでもらう
    fn typed(text: &str) -> FindEffect {
        typed_as(text, VimSearchReading::default())
    }

    /// 打った文字列 `text` を、`reading` で読んでもらう
    fn typed_as(text: &str, reading: VimSearchReading) -> FindEffect {
        FindEffect::VimSearch(VimSearchStep::Typed {
            text: text.into(),
            reading,
        })
    }

    /// Vim の `/` `?` を打つ欄では、打つたびに一致を選ばず（動くのは Vim）、打った文字列を Vim の読み方で読むよう
    /// Vim に渡す。数えて塗るのはバーのまま
    #[test]
    fn a_vim_search_hands_what_is_typed_to_vim_and_selects_nothing() {
        let mut h = Harness::new("a1 a2 a3");
        assert_eq!(
            h.send(vim_search(Direction::Forward)),
            [FindEffect::FocusField(Field::Pattern)]
        );
        assert!(h.bar.types_vim_search());
        assert_eq!(h.send(FindEvent::PatternChanged("a".into())), [typed("a")]);
        assert_eq!(h.selection, 0..0);
        assert_eq!(h.bar.matches(), [0..1, 3..4, 6..7]);
        assert!(h.bar.highlight().is_some());
    }

    /// 大文字小文字・正規表現のボタンを押したら、見せていた読み方からそのボタンだけを切り替えた読み方に決め、選ばずに
    /// Vim に渡し直す（Vim はその読み方で読み直す）。決めたあとは、大文字を打っても smartcase で変わらない
    #[test]
    fn toggling_in_a_vim_search_fixes_the_reading_and_hands_it_to_vim() {
        let mut h = Harness::new("A.1 a.2 a2");
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("a.".into()));
        assert_eq!(h.bar.matches(), [0..2, 4..6, 8..10]);
        let literal = VimSearchReading::Fixed {
            kind: PatternKind::Literal,
            case: CaseSensitivity::Insensitive,
        };
        assert_eq!(h.send(FindEvent::ToggleRegex), [typed_as("a.", literal)]);
        assert_eq!(h.bar.matches(), [0..2, 4..6]);
        // 決めたあとは smartcase を使わない（大文字を打っても区別しない）
        assert_eq!(
            h.send(FindEvent::PatternChanged("A.".into())),
            [typed_as("A.", literal)]
        );
        assert_eq!(h.bar.matches(), [0..2, 4..6]);
        assert_eq!(h.bar.case_sensitivity(), CaseSensitivity::Insensitive);
        let sensitive_literal = VimSearchReading::Fixed {
            kind: PatternKind::Literal,
            case: CaseSensitivity::Sensitive,
        };
        assert_eq!(
            h.send(FindEvent::ToggleCaseSensitivity),
            [typed_as("A.", sensitive_literal)]
        );
        assert_eq!(h.bar.matches(), [0..2]);
        assert_eq!(h.selection, 0..0);
    }

    /// ignorecase を切っていれば（`:set noic`）、小文字だけのパターンも大文字小文字を区別する（ボタンも入っている）
    #[test]
    fn a_vim_search_matches_case_without_ignorecase() {
        let mut h = Harness::new("A a");
        h.send(FindEvent::ShowForVimSearch {
            direction: Direction::Forward,
            case: CaseOptions {
                ignore_case: false,
                smart_case: true,
            },
        });
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(h.bar.matches(), [2..3]);
        assert_eq!(h.bar.case_sensitivity(), CaseSensitivity::Sensitive);
    }

    /// Vim の `/` `?` を打つ欄は、Vim の読み方で始まる: 正規表現で、大文字小文字は ignorecase と smartcase（既定は
    /// どちらも入っている。小文字だけなら区別せず、大文字を含めば区別する）。ボタンも、その読み方を見せる
    #[test]
    fn a_vim_search_starts_as_a_regular_expression_with_smartcase() {
        let mut h = Harness::new("abc A.C Abc");
        h.send(vim_search(Direction::Forward));
        assert_eq!(
            (h.bar.pattern_kind(), h.bar.case_sensitivity()),
            (PatternKind::Regex, CaseSensitivity::Insensitive)
        );
        h.send(FindEvent::PatternChanged("a.c".into()));
        assert_eq!(h.bar.matches(), [0..3, 4..7, 8..11]);
        h.send(FindEvent::PatternChanged("A.c".into()));
        assert_eq!(h.bar.matches(), [8..11]);
        assert_eq!(
            (h.bar.pattern_kind(), h.bar.case_sensitivity()),
            (PatternKind::Regex, CaseSensitivity::Sensitive)
        );
    }

    /// `/` `?` を打つ欄で切り替えても、バー自身の切り替えは変えない（次に検索バーとして開いたら、前の切り替えのまま）。
    /// 検索バーとして入れた切り替えも、`/` `?` に持ち越さない
    #[test]
    fn a_vim_search_leaves_the_toggles_of_the_bar_alone() {
        let mut h = Harness::new("a A");
        h.send(FindEvent::Show);
        h.send(FindEvent::ToggleCaseSensitivity);
        h.send(FindEvent::Hide);
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(h.bar.matches(), [0..1, 2..3]);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::Hide);
        h.send(FindEvent::Show);
        assert_eq!(
            (h.bar.pattern_kind(), h.bar.case_sensitivity()),
            (PatternKind::Literal, CaseSensitivity::Sensitive)
        );
        assert_eq!(h.bar.matches(), [0..1]);
    }

    /// 次へなどでふつうの検索バーにしても、閉じるまでは `/` `?` で開いたときの読み方のまま。閉じて検索バーとして
    /// 開き直したら、バーの切り替えに戻る
    #[test]
    fn the_bar_made_from_a_vim_search_keeps_its_reading_until_closed() {
        let mut h = Harness::new("abc a.c");
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("a.c".into()));
        h.send(FindEvent::Next(Direction::Forward));
        assert!(!h.bar.types_vim_search());
        assert_eq!(h.bar.matches(), [0..3, 4..7]);
        h.send(FindEvent::Hide);
        h.send(FindEvent::Show);
        assert_eq!(h.bar.matches(), [4..7]);
    }

    /// 区切りの後ろ（`/foo/e` の `e`）は Vim のオフセットなので、バーはその前を数えて塗る。`?` の区切りは `?`
    #[test]
    fn a_vim_search_counts_only_the_pattern_before_the_offset() {
        let mut h = Harness::new("ab/e ab?e");
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("ab/e".into()));
        assert_eq!(h.bar.matches(), [0..2, 5..7]);
        assert_eq!(h.bar.pattern(), "ab/e");
        h.send(FindEvent::Hide);
        h.send(vim_search(Direction::Backward));
        h.send(FindEvent::PatternChanged("ab/e".into()));
        assert_eq!(h.bar.matches(), [0..4]);
        h.send(FindEvent::PatternChanged("ab?e".into()));
        assert_eq!(h.bar.matches(), [0..2, 5..7]);
    }

    /// Vim の `/` `?` を打つ欄の Enter は、打った文字列（オフセットも）を Vim の検索として、そのときの読み方で確定して
    /// 閉じ、本文に戻る。Shift-Enter も同じ（向きは開いた `/` `?` のまま）
    #[test]
    fn enter_in_a_vim_search_submits_it_to_vim_and_closes() {
        for direction in [Direction::Forward, Direction::Backward] {
            let mut h = Harness::new("a1 a2 a3");
            h.send(vim_search(Direction::Forward));
            h.send(FindEvent::PatternChanged("a/e".into()));
            let submitted = VimSearchStep::Submitted {
                text: "a/e".into(),
                reading: VimSearchReading::default(),
            };
            assert_eq!(
                h.send(FindEvent::Enter(direction)),
                [FindEffect::VimSearch(submitted), FindEffect::FocusEditor]
            );
            assert_eq!(h.bar.state(), BarState::Hidden);
            assert!(!h.bar.types_vim_search());
        }
    }

    /// Vim の `/` `?` を打つ欄を閉じたら（Esc・閉じるボタン）、Vim の検索を取り消す。閉じている間に閉じても、取り消さない
    #[test]
    fn hiding_a_vim_search_cancels_it_in_vim() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(
            h.send(FindEvent::Hide),
            [
                FindEffect::VimSearch(VimSearchStep::Cancelled),
                FindEffect::FocusEditor
            ]
        );
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
    }

    /// 検索バーとして開いたバー（Cmd-F）を閉じても、Vim には何も渡さない
    #[test]
    fn hiding_the_bar_opened_as_the_bar_tells_vim_nothing() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::Show);
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
    }

    /// Vim の `/` `?` を打つ欄で次へ・置換を使ったら、Vim の検索を取り消して、ふつうの検索バーとして続ける（開いたまま。
    /// 次の Enter は次の一致を選ぶ）
    #[test]
    fn using_the_bar_in_a_vim_search_turns_it_into_the_bar() {
        let mut h = Harness::new("a1 a2 a3 a4");
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("a".into()));
        // Vim が打つたびに動いた所（開いた所の後ろの一致）
        h.select(3..4);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [
                FindEffect::VimSearch(VimSearchStep::Cancelled),
                FindEffect::Select(6..7)
            ]
        );
        assert!(!h.bar.types_vim_search());
        assert_eq!(h.bar.state(), BarState::Open);
        assert_eq!(
            h.send(FindEvent::Enter(Direction::Forward)),
            [FindEffect::Select(9..10)]
        );
        assert_eq!(h.bar.state(), BarState::Open);
    }

    /// Vim の `/` `?` を打つ欄で `a.c` を打ち、Vim が一致まで選択を広げた（Visual モードから打った）所で `show` を渡す。
    /// 返った依頼を返す
    fn show_while_typing_a_vim_search(h: &mut Harness, show: FindEvent<'_>) -> Vec<FindEffect> {
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("a.c".into()));
        h.selection = 0..3;
        h.send(show)
    }

    /// Vim の `/` `?` を打っている途中に、ほかの入口（Cmd-F・置換・メニュー・パレット）でバーを開いたら、Vim の
    /// 検索を取り消して、ふつうの検索バーとして開き直す。打った文字は検索欄に残し（選択を検索語にしない）、バーの
    /// 切り替えで読む。閉じても、Vim にはもう何も渡さない
    #[test]
    fn showing_the_bar_while_typing_a_vim_search_cancels_it_in_vim() {
        let mut h = Harness::new("abc a.c");
        assert_eq!(
            show_while_typing_a_vim_search(&mut h, FindEvent::Show),
            [
                FindEffect::VimSearch(VimSearchStep::Cancelled),
                FindEffect::FocusField(Field::Pattern)
            ]
        );
        assert!(!h.bar.types_vim_search());
        assert_eq!(h.bar.state(), BarState::Open);
        assert_eq!(h.bar.pattern(), "a.c");
        assert_eq!(h.bar.pattern_kind(), PatternKind::Literal);
        assert_eq!(h.bar.matches(), [4..7]);
        h.select(4..7);
        assert_eq!(
            h.send(FindEvent::Enter(Direction::Forward)),
            [FindEffect::Select(4..7)]
        );
        assert_eq!(h.bar.state(), BarState::Open);
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
    }

    /// プレビューの `/`（Vim の `/` のように開く入口）でも、打っている Vim の検索を取り消す
    #[test]
    fn showing_as_a_vim_search_while_typing_a_vim_search_cancels_it_in_vim() {
        let mut h = Harness::new("abc a.c");
        assert_eq!(
            show_while_typing_a_vim_search(&mut h, FindEvent::ShowAsVimSearch),
            [
                FindEffect::VimSearch(VimSearchStep::Cancelled),
                FindEffect::FocusField(Field::Pattern)
            ]
        );
        assert!(!h.bar.types_vim_search());
        assert_eq!(h.bar.pattern(), "a.c");
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
    }

    /// Vim の `/` `?` を打つ欄のあとで検索バーとして開き直したら、検索欄の全体（区切りも）を検索語にする
    #[test]
    fn showing_as_the_bar_after_a_vim_search_reads_the_whole_field() {
        let mut h = Harness::new("ab/e ab");
        h.send(vim_search(Direction::Forward));
        h.send(FindEvent::PatternChanged("ab/e".into()));
        h.send(FindEvent::Enter(Direction::Forward));
        h.send(FindEvent::Show);
        assert_eq!(h.bar.matches(), [0..4]);
    }

    /// 次へ・前へは数え直さない（テキストも検索語も変わらない）。今いる一致の番号は、数えた一覧から決める
    #[test]
    fn next_does_not_recount() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(
            h.send_raw(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(3..4)]
        );
        assert_eq!(h.bar.current(), Some(1));
    }

    /// 選択が貪欲な一致の途中にあっても、一致のしっぽは選ばない: 打つ・次へは、集めた一致のうち選択の位置から後ろで
    /// 始まる最初のもの（なければ先頭へ回る）。だから何番目かが分かり、1 つ置換も一致の全体を置き換える
    #[test]
    fn the_tail_of_a_match_is_never_selected() {
        let mut h = Harness::new("id 12345 x");
        h.send(FindEvent::Show);
        h.send(FindEvent::ToggleRegex);
        h.select(5..5);
        assert_eq!(
            h.send(FindEvent::PatternChanged(r"\d+".into())),
            [FindEffect::Select(3..8)]
        );
        assert_eq!(h.bar.current(), Some(0));
        h.send(FindEvent::ReplacementChanged("N".into()));
        h.replace_current();
        assert_eq!(h.text.as_str(), "id N x");
        // 単語の途中から次へ: 今の単語の残りでなく、次の単語
        let mut h = Harness::new("abcd ef");
        h.send(FindEvent::Show);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged(r"\w+".into()));
        h.select(1..1);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(5..7)]
        );
        assert_eq!(h.bar.current(), Some(1));
    }

    /// 数えた一覧が今のものか: 開いていて、数え直しを待っていないときだけ
    #[test]
    fn the_count_is_current_only_while_open_and_not_waiting() {
        let mut h = Harness::new("ab ab");
        assert!(!h.bar.is_counted(), "閉じている");
        h.send(FindEvent::Show);
        h.send_raw(FindEvent::PatternChanged("ab".into()));
        assert!(!h.bar.is_counted(), "数え直しを待っている");
        h.send(FindEvent::TextChanged);
        assert!(h.bar.is_counted());
        h.send(FindEvent::Hide);
        assert!(
            !h.bar.is_counted(),
            "閉じたら、テキストが変わっても数え直さない"
        );
    }

    #[test]
    fn notifies_when_not_found() {
        let mut h = Harness::new("abc");
        h.send(FindEvent::PatternChanged("x".into()));
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Notify(FindNotice::NotFound)]
        );
    }

    /// 開くと 1 行の選択を検索語にする。フォーカスは検索欄に頼む
    #[test]
    fn opens_with_selected_text() {
        let mut h = Harness::new("x.y x.y");
        h.selection = 0..3;
        h.send(FindEvent::ToggleRegex);
        assert_eq!(
            h.send(FindEvent::Show),
            [FindEffect::FocusField(Field::Pattern)]
        );
        // 正規表現なら記号を逃がす
        assert_eq!(h.bar.pattern(), r"x\.y");
        assert_eq!(h.bar.matches(), [0..3, 4..7]);
        assert_eq!(h.bar.current(), Some(0));
        assert_eq!(h.bar.state(), BarState::Open);
    }

    #[test]
    fn multiline_selection_is_not_used_as_pattern() {
        let mut h = Harness::new("ab\ncd");
        h.selection = 1..4;
        h.send(FindEvent::Show);
        assert_eq!(h.bar.pattern(), "");
        assert_eq!(h.send(FindEvent::UseSelection), [FindEffect::Beep]);
        h.selection = 3..5;
        assert_eq!(h.send(FindEvent::UseSelection), []);
        assert_eq!(h.bar.pattern(), "cd");
    }

    /// 1 つ置換は、選んでいる一致に入れる文字列だけを頼み、当てたと知らされてから、新しいテキストで次の一致を選ぶ
    #[test]
    fn replace_then_select_next() {
        let mut h = Harness::new("cat cat");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("cat".into()));
        h.send(FindEvent::ReplacementChanged("dog".into()));
        h.select(0..3);
        assert_eq!(
            h.send(FindEvent::ReplaceCurrent),
            [FindEffect::Replace {
                range: 0..3,
                text: "dog".into()
            }]
        );
        h.apply(0..3, "dog");
        assert_eq!(
            h.send(FindEvent::Replaced { end: 3 }),
            [FindEffect::Select(4..7)]
        );
        h.send(FindEvent::TextChanged);
        assert_eq!((h.bar.matches(), h.bar.current()), (&[4..7][..], Some(0)));
    }

    /// 置き換えたあとのテキストで次を探す（長さが変わった分ずれた所）。次がなければ選ばない
    #[test]
    fn the_next_match_is_found_in_the_replaced_text() {
        let mut h = Harness::new("ab ab");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("ab".into()));
        h.send(FindEvent::ReplacementChanged("xyz".into()));
        assert_eq!(
            h.replace_current(),
            [
                FindEffect::Replace {
                    range: 0..2,
                    text: "xyz".into()
                },
                FindEffect::Select(4..6)
            ]
        );
        assert_eq!(h.text.as_str(), "xyz ab");
        h.send(FindEvent::ReplacementChanged("c".into()));
        assert_eq!(
            h.replace_current(),
            [FindEffect::Replace {
                range: 4..6,
                text: "c".into()
            }]
        );
        assert_eq!(h.text.as_str(), "xyz c");
        assert_eq!(h.selection, 5..5, "次の一致がなければ、入れた文字の後ろ");
    }

    #[test]
    fn selects_next_without_replacing_if_no_match_selected() {
        let mut h = Harness::new("cat cat");
        h.send(FindEvent::PatternChanged("cat".into()));
        h.select(1..1);
        assert_eq!(
            h.send(FindEvent::ReplaceCurrent),
            [FindEffect::Select(4..7)]
        );
    }

    #[test]
    fn replace_with_regex_references() {
        let mut h = Harness::new("a@b");
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged(r"(\w)@(\w)".into()));
        h.send(FindEvent::ReplacementChanged("$2 at $1".into()));
        h.select(0..3);
        assert_eq!(
            h.send(FindEvent::ReplaceCurrent),
            [FindEffect::Replace {
                range: 0..3,
                text: "b at a".into()
            }]
        );
    }

    #[test]
    fn replace_all_matches() {
        let mut h = Harness::new("a-a-a");
        h.send(FindEvent::PatternChanged("a".into()));
        h.send(FindEvent::ReplacementChanged("b".into()));
        let effects = h.send(FindEvent::ReplaceAll);
        assert_eq!(
            effects,
            [
                FindEffect::Replace {
                    range: 0..5,
                    text: "b-b-b".into()
                },
                FindEffect::Select(0..0),
                FindEffect::Notify(FindNotice::Replaced(3)),
            ]
        );
        assert_eq!(FindNotice::Replaced(3).to_string(), "3 replaced");
        assert!(!FindNotice::Replaced(3).is_error());
        h.send(FindEvent::PatternChanged("z".into()));
        assert_eq!(
            h.send(FindEvent::ReplaceAll),
            [FindEffect::Notify(FindNotice::NotFound)]
        );
        assert!(FindNotice::NotFound.is_error());
    }

    /// すべて置換は、数えた一致（空でない一致）だけを置き換える。一致の数と置き換えた数がそろう
    #[test]
    fn replace_all_replaces_only_the_counted_matches() {
        let mut h = Harness::new("baaac");
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged("a*".into()));
        h.send(FindEvent::ReplacementChanged("X".into()));
        assert_eq!(
            h.send(FindEvent::ReplaceAll),
            [
                FindEffect::Replace {
                    range: 1..4,
                    text: "X".into()
                },
                FindEffect::Select(0..0),
                FindEffect::Notify(FindNotice::Replaced(1)),
            ]
        );
        // 空にだけ一致するパターンは、置き換えるものがない
        h.send(FindEvent::PatternChanged("^".into()));
        assert_eq!(
            h.send(FindEvent::ReplaceAll),
            [FindEffect::Notify(FindNotice::NotFound)]
        );
    }

    /// すべて置換は、最初の一致の頭から最後の一致の終わりまでを 1 回で置き換える（前後の文字は置き換えない）
    #[test]
    fn replace_all_replaces_from_the_first_to_the_last_match() {
        let mut h = Harness::new("x cat y cat z\nend\n");
        h.send(FindEvent::PatternChanged("cat".into()));
        h.send(FindEvent::ReplacementChanged("dog".into()));
        assert_eq!(
            h.send(FindEvent::ReplaceAll)[0],
            FindEffect::Replace {
                range: 2..11,
                text: "dog y dog".into()
            }
        );
    }

    /// すべて置換したあとのカーソルは、最後に置き換えた所の行の最初の空白でない文字（Neovim の `:%s` と同じ。
    /// 期待値は `nvim --clean --headless` で確かめた）: 空白だけの行なら最後の空白、置換文字列や一致に改行があれば
    /// 置き換えた所の終わりの行、改行で終わるテキストの後ろの空の行になるなら 1 つ上の行
    #[test]
    fn replace_all_puts_the_cursor_on_the_first_non_blank_of_the_last_replaced_line() {
        let cursor = |text: &str, pattern: &str, replacement: &str| {
            let mut h = Harness::new(text);
            h.send(FindEvent::ToggleRegex);
            h.send(FindEvent::PatternChanged(pattern.into()));
            h.send(FindEvent::ReplacementChanged(replacement.into()));
            let effects = h.send(FindEvent::ReplaceAll);
            let replaced = effects.iter().find_map(|effect| match effect {
                FindEffect::Replace { range, text } => Some((range.clone(), text.clone())),
                _ => None,
            });
            let selected = effects.iter().find_map(|effect| match effect {
                FindEffect::Select(range) => Some(range.clone()),
                _ => None,
            });
            let mut after = StringText::new(text);
            if let Some((range, text)) = replaced {
                after.replace(range, &text);
            }
            (after.into_string(), selected)
        };
        // 最後に置き換えた行の字下げの後ろ（前の行・カーソルの前後によらない）
        assert_eq!(
            cursor("xx mark\nl2\n   mark here\nl4\n", "mark", "done"),
            ("xx done\nl2\n   done here\nl4\n".into(), Some(14..14))
        );
        assert_eq!(
            cursor("mark\nl2\n\tmark\n", "mark", "done"),
            ("done\nl2\n\tdone\n".into(), Some(9..9))
        );
        // 空白だけの行になったら最後の空白
        assert_eq!(
            cursor("a\n  mark\n", "mark", ""),
            ("a\n  \n".into(), Some(3..3))
        );
        // 置換文字列の改行の後ろの行
        assert_eq!(
            cursor("a mark\nb\n", "mark", "x\n  y"),
            ("a x\n  y\nb\n".into(), Some(6..6))
        );
        // 行をまたぐ一致は、置き換えた所の終わりの行（つないだ行）
        assert_eq!(
            cursor("a mark\nl2\n   b mark\nl4\n", "mark\nl", "Z"),
            ("a Z2\n   b Z4\n".into(), Some(8..8))
        );
        // 改行で終わるテキストの後ろの空の行になるなら、1 つ上の行
        assert_eq!(
            cursor("  a\nmark\n", "mark\n", ""),
            ("  a\n".into(), Some(2..2))
        );
        // 前の置き換えで、最後に置き換えた行の字下げが変わる
        assert_eq!(cursor("x y x\n", "x", " "), ("  y  \n".into(), Some(2..2)));
    }

    #[test]
    fn invalid_regex_holds_error() {
        let mut h = Harness::new("a(");
        h.send(FindEvent::ToggleRegex);
        assert_eq!(h.send(FindEvent::PatternChanged("(".into())), []);
        assert!(matches!(
            h.bar.error(),
            Some(PatternError::InvalidPattern { pattern, .. }) if pattern == "("
        ));
        assert_eq!(h.bar.matches(), [] as [Range<usize>; 0]);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Beep]
        );
        // 文字どおりに戻せば探せる
        assert_eq!(h.send(FindEvent::ToggleRegex), [FindEffect::Select(1..2)]);
        assert!(h.bar.error().is_none());
    }

    #[test]
    fn toggle_case_sensitivity() {
        let mut h = Harness::new("A a");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(h.bar.matches().len(), 2);
        h.send(FindEvent::ToggleCaseSensitivity);
        assert_eq!(h.bar.matches(), [2..3]);
    }

    /// バーの切り替えと入力は、画面に出すために読み出せる
    #[test]
    fn bar_state_can_be_read_back() {
        let mut h = Harness::new("a");
        assert_eq!(h.bar.case_sensitivity(), CaseSensitivity::Insensitive);
        assert_eq!(h.bar.pattern_kind(), PatternKind::Literal);
        h.send(FindEvent::ToggleCaseSensitivity);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::ReplacementChanged("b".into()));
        assert_eq!(h.bar.case_sensitivity(), CaseSensitivity::Sensitive);
        assert_eq!(h.bar.pattern_kind(), PatternKind::Regex);
        assert_eq!(h.bar.replacement(), "b");
    }

    /// 開いている間はテキストが変われば数え直す。閉じている間は数えず（頼まない）、閉じる前に頼んだ数えが
    /// 届いても捨てる。開き直せば数え直す
    #[test]
    fn recounts_on_text_change_while_open() {
        let mut h = Harness::new("a");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        h.text = StringText::new("aaa");
        h.send(FindEvent::TextChanged);
        assert_eq!(h.bar.matches().len(), 3);
        h.text = StringText::new("aa");
        let asked = h.send_raw(FindEvent::TextChanged);
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
        assert_eq!(h.bar.state(), BarState::Hidden);
        let (generation, query) = count_request(&asked);
        let matches = count(&query, h.text.as_str(), h.text.line_count(), COUNT_LIMIT);
        h.send_raw(FindEvent::Counted {
            generation,
            matches,
        });
        assert_eq!(h.bar.matches().len(), 3, "閉じる前の頼みの結果は捨てる");
        h.text = StringText::new("aaaa");
        assert_eq!(
            h.send_raw(FindEvent::TextChanged),
            [],
            "閉じている間は数えない"
        );
        assert_eq!(h.bar.pattern(), "a");
        h.send(FindEvent::Show);
        assert_eq!(h.bar.matches().len(), 4);
    }

    /// 開いていれば（検索で開いても置換で開いても）、Tab・Shift-Tab でいつも 2 つの欄の間をめぐる
    /// （もう一方の欄へ移る）。閉じていれば移らない
    #[test]
    fn tab_cycles_through_the_two_fields_whenever_open() {
        let mut h = Harness::new("a");
        let moves =
            |bar: &FindBar| [Field::Pattern, Field::Replacement].map(|from| bar.next_field(from));
        let cycle = [Some(Field::Replacement), Some(Field::Pattern)];
        assert_eq!(moves(&h.bar), [None; 2], "閉じている");
        h.send(FindEvent::Show);
        assert_eq!(moves(&h.bar), cycle, "開いた");
        h.send(FindEvent::Hide);
        assert_eq!(moves(&h.bar), [None; 2], "閉じた");
        h.send(FindEvent::Show);
        assert_eq!(moves(&h.bar), cycle, "開き直した");
    }

    /// 塗る一致を（範囲, 種類）で
    fn marked(h: &Harness, lines: Range<usize>) -> Vec<(Range<usize>, MatchMarkKind)> {
        h.bar
            .marks(&h.text, lines, 100)
            .into_iter()
            .map(|mark| (mark.range, mark.kind))
            .collect()
    }

    /// 開いて語があれば、見えている行の一致を塗り、選んでいる一致を濃くする。選択が一致から離れたら、どれも同じ色。
    /// 閉じたら塗らない
    #[test]
    fn marks_the_visible_matches_and_the_selected_one() {
        use MatchMarkKind::{Current, Match};
        let mut h = Harness::new("a1 a2\na3\na4\n");
        assert_eq!(marked(&h, 0..9), [], "開いていない");
        h.send(FindEvent::Show);
        assert_eq!(marked(&h, 0..9), [], "語がない");
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(
            marked(&h, 0..9),
            [
                (0..1, Current),
                (3..4, Match),
                (6..7, Match),
                (9..10, Match)
            ]
        );
        assert_eq!(marked(&h, 1..2), [(6..7, Match)], "見えている行だけ");
        assert_eq!(marked(&h, 4..9), [], "テキストの外");
        h.select(6..7);
        assert_eq!(
            marked(&h, 1..3),
            [(6..7, Current), (9..10, Match)],
            "選んだ一致"
        );
        h.select(7..7);
        assert_eq!(marked(&h, 1..2), [(6..7, Match)], "選択が一致から離れた");
        assert_eq!(h.bar.marks(&h.text, 0..9, 2).len(), 2, "多くても limit 個");
        h.send(FindEvent::Hide);
        assert_eq!(marked(&h, 0..9), [], "閉じた");
    }

    /// 塗りは数え終わりを待たない（数えた一覧ではなく、見えている所を直に探す）。上限より後ろの一致も塗る
    #[test]
    fn marks_do_not_wait_for_the_count() {
        use MatchMarkKind::{Current, Match};
        let mut h = Harness::new("ab ab\nab\n");
        h.send(FindEvent::Show);
        h.send_raw(FindEvent::PatternChanged("ab".into()));
        assert_eq!(h.bar.matches(), [] as [Range<usize>; 0], "まだ数えていない");
        assert_eq!(
            marked(&h, 0..2),
            [(0..2, Current), (3..5, Match), (6..8, Match)]
        );
        let mut many = Harness::new(&format!("{}\nab\n", "a".repeat(COUNT_LIMIT + 10)));
        many.send(FindEvent::Show);
        many.send(FindEvent::PatternChanged("a".into()));
        assert!(many.bar.more());
        let last = COUNT_LIMIT + 11;
        assert_eq!(
            many.bar
                .marks(&many.text, 1..2, 100)
                .into_iter()
                .map(|mark| mark.range)
                .collect::<Vec<_>>(),
            [last..last + 1]
        );
    }

    /// 一致の塗りを求める値（[`FindBar::highlight`]）は、開いていて読める空でない語のときだけあり、バーと同じ塗りを
    /// 求める（選んでいる一致を濃く）。閉じたらない
    #[test]
    fn the_highlight_paints_what_the_bar_paints() {
        let mut h = Harness::new("a1 a2\na3\n");
        assert_eq!(h.bar.highlight(), None, "開いていない");
        h.send(FindEvent::Show);
        assert_eq!(h.bar.highlight(), None, "語がない");
        h.send(FindEvent::PatternChanged("a".into()));
        h.select(3..4);
        let highlight = h.bar.highlight().expect("open with a pattern");
        assert_eq!(
            highlight.marks(&h.text, 0..2, 100),
            h.bar.marks(&h.text, 0..2, 100)
        );
        assert_eq!(
            highlight
                .marks(&h.text, 0..1, 100)
                .into_iter()
                .map(|mark| (mark.range, mark.kind))
                .collect::<Vec<_>>(),
            [(0..1, MatchMarkKind::Match), (3..4, MatchMarkKind::Current)]
        );
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged("a(".into()));
        assert_eq!(h.bar.highlight(), None, "読めない正規表現");
        h.send(FindEvent::PatternChanged("a".into()));
        h.send(FindEvent::Hide);
        assert_eq!(h.bar.highlight(), None, "閉じた");
    }

    /// 今いる一致は、塗る一致のうち選択と同じもの（自分に重なる一致 `aaa` の `1..3` を選んでも、塗る一致（`0..2`）
    /// ではないので今いる一致にしない）
    #[test]
    fn the_current_mark_is_the_selected_one_of_the_painted_matches() {
        use MatchMarkKind::{Current, Match};
        let mut h = Harness::new("aaa");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("aa".into()));
        assert_eq!(marked(&h, 0..1), [(0..2, Current)]);
        h.select(1..3);
        assert_eq!(marked(&h, 0..1), [(0..2, Match)]);
    }

    /// 大文字小文字と正規表現の切り替えに従う。読めない正規表現なら塗らない
    #[test]
    fn marks_follow_the_case_and_regex_toggles() {
        use MatchMarkKind::{Current, Match};
        let mut h = Harness::new("A a.b ab");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("a".into()));
        assert_eq!(
            marked(&h, 0..1),
            [(0..1, Current), (2..3, Match), (6..7, Match)]
        );
        h.send(FindEvent::ToggleCaseSensitivity);
        assert_eq!(marked(&h, 0..1), [(2..3, Current), (6..7, Match)]);
        h.send(FindEvent::PatternChanged("a.".into()));
        assert_eq!(marked(&h, 0..1), [(2..4, Current)]);
        h.send(FindEvent::ToggleRegex);
        assert_eq!(marked(&h, 0..1), [(2..4, Current), (6..8, Match)]);
        h.send(FindEvent::PatternChanged("a(".into()));
        assert_eq!(marked(&h, 0..1), []);
    }

    proptest::proptest! {
        /// 塗るのは、見えている行にかかる一致（テキスト全体の一致のうち）そのままで、今いる一致は、選択が見えている
        /// 一致のどれかと同じときだけ、その一致 1 つ
        #[test]
        fn marks_are_the_visible_matches_with_the_selected_one_current(
            text in "[ab\\n]{0,30}",
            pattern in "[ab]{1,2}",
            first in 0usize..6,
            len in 0usize..6,
            pick in 0usize..10,
        ) {
            let mut h = Harness::new(&text);
            h.send(FindEvent::Show);
            h.send(FindEvent::PatternChanged(UserText::new(&pattern)));
            let all = h.bar.matches().to_vec();
            if let Some(chosen) = all.get(pick) {
                h.select(chosen.clone());
            } else {
                h.select(pick..pick);
            }
            let lines = first..first + len;
            let marked = h.bar.marks(&h.text, lines.clone(), 100);
            let expected: Vec<Range<usize>> = match_marks::line_span(&h.text, lines)
                .map_or_else(Vec::new, |span| {
                    all.iter()
                        .filter(|range| range.end > span.start && range.start < span.end)
                        .cloned()
                        .collect()
                });
            let painted: Vec<Range<usize>> = marked.iter().map(|mark| mark.range.clone()).collect();
            proptest::prop_assert_eq!(&painted, &expected);
            let current: Vec<Range<usize>> = marked
                .iter()
                .filter(|mark| mark.kind == MatchMarkKind::Current)
                .map(|mark| mark.range.clone())
                .collect();
            let selected: Vec<Range<usize>> =
                expected.iter().filter(|range| **range == h.selection).cloned().collect();
            proptest::prop_assert_eq!(current, selected);
        }

        /// 数えた結果を当てたあとの一覧は、テキスト全体の一致を前から上限まで集めたものと同じで、上限より後ろにも
        /// あるときだけ「もっとある」
        #[test]
        fn counted_matches_are_all_matches_up_to_the_limit(
            text in "[abAB\\n あ]{0,40}",
            pattern in "[abAB.*あ]{1,3}",
            regex in proptest::bool::ANY,
            limit in 0usize..12,
        ) {
            let kind = if regex { PatternKind::Regex } else { PatternKind::Literal };
            let Ok(query) = Pattern::new(&pattern, kind, CaseSensitivity::Insensitive) else {
                return Ok(());
            };
            let all = query.find_all(&text);
            let counted = count(&query, &text, StringText::new(&text).line_count(), limit);
            proptest::prop_assert_eq!(counted.ranges(), &all[..all.len().min(limit)]);
            proptest::prop_assert_eq!(counted.more(), all.len() > limit);
            let mut h = Harness::new(&text);
            if regex {
                h.send(FindEvent::ToggleRegex);
            }
            h.send(FindEvent::Show);
            h.send(FindEvent::PatternChanged(UserText::new(&pattern)));
            proptest::prop_assert_eq!(h.bar.matches(), &all[..]);
        }

        /// ルーラーのマークは昇順で重ならず、どれも一致の頭で始まり一致の終わりで終わり、どの一致もどれか 1 つの
        /// マークに入る
        #[test]
        fn ruler_marks_cover_every_match(
            text in "[ab\n.]{0,80}",
            pattern in "[ab]{1,2}",
            line_count in 0usize..20_000,
        ) {
            let query = Pattern::new(&pattern, PatternKind::Literal, CaseSensitivity::Sensitive).unwrap();
            let counted = count(&query, &text, line_count, COUNT_LIMIT);
            let (matches, marks) = (counted.ranges(), counted.ruler());
            proptest::prop_assert!(marks.len() <= matches.len());
            proptest::prop_assert!(marks.windows(2).all(|pair| pair[0].end <= pair[1].start));
            for mark in marks {
                proptest::prop_assert!(matches.iter().any(|range| range.start == mark.start));
                proptest::prop_assert!(matches.iter().any(|range| range.end == mark.end));
            }
            for range in matches {
                let holders = marks
                    .iter()
                    .filter(|mark| mark.start <= range.start && range.end <= mark.end)
                    .count();
                proptest::prop_assert_eq!(holders, 1);
            }
        }

        /// 今の世代でない数えの結果は、状態を変えない（一覧・もっとあるか・今いる一致・一致がないと分かっているか）
        #[test]
        fn stale_counts_change_nothing(
            text in "[ab\\n]{0,30}",
            pattern in "[ab]{1,2}",
            later in "[ab]{1,2}",
            stale in proptest::collection::vec((0usize..30, 1usize..3), 0..5),
            more in proptest::bool::ANY,
        ) {
            let mut h = Harness::new(&text);
            h.send(FindEvent::Show);
            let (generation, _) = count_request(&h.send_raw(FindEvent::PatternChanged(UserText::new(&pattern))));
            // 次に打ったので、前の頼みは古い
            h.send(FindEvent::PatternChanged(UserText::new(&later)));
            let before = (
                h.bar.matches().to_vec(),
                h.bar.more(),
                h.bar.current(),
                h.bar.has_no_matches(),
            );
            let ranges = stale.iter().map(|&(start, len)| start..start + len).collect();
            h.send_raw(FindEvent::Counted {
                generation,
                matches: Counted { ranges, more, ..Counted::default() },
            });
            let after = (
                h.bar.matches().to_vec(),
                h.bar.more(),
                h.bar.current(),
                h.bar.has_no_matches(),
            );
            proptest::prop_assert_eq!(after, before);
        }
    }

    #[test]
    fn ranges_are_byte_offsets() {
        let mut h = Harness::new("あい😀い");
        assert_eq!(
            h.send(FindEvent::PatternChanged("い".into())),
            [FindEffect::Select(3..6)]
        );
        h.select(3..6);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(10..13)]
        );
    }

    /// 一致がない
    const NO_MATCHES: &[Range<usize>] = &[];

    /// 読み込み中のタブ（空の中身）で開いて語を打っていたら、読んだ中身を入れたときに、入れたあとのカーソルから後ろの
    /// 最初の一致を選んで数え直す（なければ先頭の一致）
    #[test]
    fn populating_selects_the_first_match_after_the_cursor_and_counts_again() {
        let mut h = Harness::new("");
        h.send(FindEvent::Show);
        assert_eq!(h.send(FindEvent::PatternChanged("ab".into())), Vec::new());
        assert_eq!(h.bar.matches(), NO_MATCHES);
        h.text = StringText::new("ab x ab y ab");
        h.selection = 4..4;
        let effects = h.send_raw(FindEvent::TextPopulated);
        let (generation, query) = count_request(&effects);
        assert_eq!(
            effects,
            [
                FindEffect::Select(5..7),
                FindEffect::Count { generation, query }
            ]
        );
        h.send(FindEvent::TextChanged);
        assert_eq!(h.bar.matches(), [0..2, 5..7, 10..12]);
        assert_eq!(h.bar.current(), Some(1));

        let mut h = Harness::new("");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("ab".into()));
        h.text = StringText::new("ab x");
        h.selection = 3..3;
        assert_eq!(h.send(FindEvent::TextPopulated), [FindEffect::Select(0..2)]);
    }

    /// 語が空か、正規表現を組み立てられなければ、選ばずに数え直すだけ（一致はない）
    #[test]
    fn populating_without_a_searchable_pattern_selects_nothing() {
        let mut h = Harness::new("");
        h.send(FindEvent::Show);
        h.text = StringText::new("ab ab");
        assert_eq!(h.send_raw(FindEvent::TextPopulated), Vec::new());
        assert!(h.bar.is_counted());
        assert_eq!(h.bar.matches(), NO_MATCHES);

        let mut h = Harness::new("");
        h.send(FindEvent::Show);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged("(".into()));
        h.text = StringText::new("( (");
        assert_eq!(h.send_raw(FindEvent::TextPopulated), Vec::new());
        assert_eq!(h.bar.matches(), NO_MATCHES);
    }

    /// 閉じていれば、読んだ中身を入れても何もしない（数え直しも頼まない）
    #[test]
    fn populating_a_hidden_bar_does_nothing() {
        let mut h = Harness::new("");
        h.send(FindEvent::Show);
        h.send(FindEvent::PatternChanged("ab".into()));
        h.send(FindEvent::Hide);
        h.text = StringText::new("ab ab");
        assert_eq!(h.send_raw(FindEvent::TextPopulated), Vec::new());
        assert_eq!(h.bar.state(), BarState::Hidden);
    }
}
