//! キーの割り当て: どのキーで何をするかを、1 つの表（[`Binding`] の並び。既定は [`VIM`]）で持つ。
//!
//! 表にするのは「キー → 割り当て先」だけで、Vim の文法（回数 → オペレータ → モーション）はエンジンのコードに残す。
//! 回数・レジスタの名前・`f` `r` `m` のあとの 1 文字・テキストオブジェクトの中身・矩形の Visual だけのキー・`.` は表に
//! 載せない（キーではなく引数か、文法そのもののため）。
//!
//! 行は「前置き（[`Lead`]）・キー（[`Chord`]）・効く場所（[`Places`]）・割り当て先（[`Bound`]）・案内の説明」の 5 つ。
//! 同じ前置きとキーでも、場所が違えば別の行にできる（Normal の `i` は入力、Visual・オペレータのあとの `i` は
//! テキストオブジェクト）。引くのは前から線形に（行は 100 ほどで、キー 1 回に 1〜2 回しか引かない）。

use crate::search::Direction;

use super::state::{Mode, Pending};

pub use super::state::{CharCommand, Find, FindStop, MarkJump, Operator, Scope};

/// キーの割り当ての 1 行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// 前に打ってあるキー（`g` `Z` `z` `]` `[`）。`None` は最初のキー
    pub lead: Option<Lead>,
    pub chord: Chord,
    /// この行が効く場所
    pub places: Places,
    pub bound: Bound,
    /// 案内に出す説明（英語。`crate::text!`）。`None` は「受け付けるが案内には出さない」
    pub hint: Option<&'static str>,
}

impl Binding {
    /// 前置き `lead` のあとのキーにする
    #[must_use]
    pub const fn after(self, lead: Lead) -> Self {
        Self {
            lead: Some(lead),
            ..self
        }
    }

    /// 案内に出す説明を付ける
    #[must_use]
    pub const fn hint(self, text: &'static str) -> Self {
        Self {
            hint: Some(text),
            ..self
        }
    }
}

/// 文字のキーの行（前置きなし・説明なし）
#[must_use]
pub const fn key(ch: char, places: Places, bound: Bound) -> Binding {
    Binding {
        lead: None,
        chord: Chord::Char(ch),
        places,
        bound,
        hint: None,
    }
}

/// 表で引くキー。矢印・Backspace・Enter は、引く前に `h` `l` `k` `j` `+` に読み替える（エンジンの入口）ので、
/// 文字だけで足りる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chord {
    Char(char),
    /// Ctrl と文字（`Ctrl-r` なら `'r'`）
    Control(char),
}

/// 次のキーの意味を変える前置き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lead {
    /// `g`
    G,
    /// `Z`（`ZZ` `ZQ`）
    Z,
    /// `z`（`zt` `zz` `zb`）
    Scroll,
    /// `]`（Forward）`[`（Backward）
    Bracket(Direction),
}

/// キーを打つ場所（受け付けるキーが違う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Normal,
    Visual,
    /// オペレータのあと（`d` を打ったあとなど）。モーションとテキストオブジェクトを受け付ける
    AfterOperator(Operator),
}

/// 行が効く場所の集まり（[`Place`] の 3 つの組み合わせ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Places(u8);

impl Places {
    pub const NORMAL: Self = Self(1);
    pub const VISUAL: Self = Self(2);
    /// オペレータのあと（`d` を打ったあとなど）
    pub const OPERATOR: Self = Self(4);
    pub const ALL: Self = Self(7);
    /// Normal と Visual（オペレータのあとでは効かない）
    pub const NO_OPERATOR: Self = Self(3);
    /// Normal とオペレータのあと（Visual では効かない）
    pub const NOT_VISUAL: Self = Self(5);
    /// Visual とオペレータのあと（Normal では効かない）
    pub const NOT_NORMAL: Self = Self(6);

    #[must_use]
    pub const fn contains(self, place: Place) -> bool {
        let bit = match place {
            Place::Normal => Self::NORMAL.0,
            Place::Visual => Self::VISUAL.0,
            Place::AfterOperator(_) => Self::OPERATOR.0,
        };
        self.0 & bit != 0
    }

    /// 2 つの集まりに共通の場所があるか
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

/// キーの割り当て先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// モーション。回数を中に持つもの（`G` `gg` `%` `H` `L`）は回数のない形で書き、エンジンが引いたあとで埋める
    Motion(Motion),
    Operator(Operator),
    /// 続きのキーを待つ（`g` `Z` `z` `]` `[`）
    Lead(Lead),
    /// 次の 1 文字を待つ（`r` `f` `F` `t` `T` `m` `'` `` ` `` `@` `"`）
    Char(CharCommand),
    /// オペレータのあと・Visual の `i` `a`
    TextObject(Scope),
}

/// モーション
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// `gj` `gk`: 折り返した段（画面の見た目の行）で上下に動く。折り返さないなら、エンジンが表を引いたあとで
    /// [`Self::Up`] [`Self::Down`] にする（Neovim の `nowrap` と同じ）
    ScreenRow(Direction),
    /// `w` `W`
    WordForward {
        big: bool,
    },
    /// `b` `B`
    WordBackward {
        big: bool,
    },
    /// `e` `E`
    WordEnd {
        big: bool,
    },
    /// `ge` `gE`
    WordEndBackward {
        big: bool,
    },
    LineStart,
    FirstNonBlank,
    LineEnd,
    /// `gg`（行番号なしなら先頭行）
    FirstLine(Option<usize>),
    /// `G`（行番号なしなら最終行）
    LastLine(Option<usize>),
    /// `f` `F` `t` `T`。`repeated` は `;` `,` による繰り返し
    FindChar {
        find: Find,
        target: char,
        repeated: bool,
    },
    /// `H` `M` `L`
    Screen(ScreenLine),
    /// `%`
    MatchingBracket,
    /// `{count}%`（ファイルの何割の行か。1〜100）
    Percent(usize),
    /// `}` `{`
    Paragraph(Direction),
    /// `)` `(`
    Sentence(Direction),
    /// `+` `Enter`（下）と `-`（上）: 回数分の行の最初の空白でない文字
    LineFirstNonBlank(Direction),
    /// `_`: 回数 - 1 行下の最初の空白でない文字（`d_` は `dd`）
    CurrentLineFirstNonBlank,
    /// `g_`: 回数 - 1 行下の最後の空白でない文字
    LastNonBlank,
    /// `{count}|`: 今の行の `count` 文字目
    Column,
    /// `'a`（`Line`）と `` `a ``（`Exact`）
    Mark {
        name: char,
        jump: MarkJump,
    },
    /// `]c` `[c`: 回数分先 / 前の変更の始まりの行の先頭（Neovim の差分モードと同じ）
    Change(Direction),
}

/// 画面に見えている行のどこへ行くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenLine {
    /// `H`（上から何行目か。1 始まり）
    Top(usize),
    /// `M`
    Middle,
    /// `L`（下から何行目か。1 始まり）
    Bottom(usize),
}

const ALL: Places = Places::ALL;

const fn motion(ch: char, motion: Motion) -> Binding {
    key(ch, ALL, Bound::Motion(motion))
}

/// Vim の割り当て（Neovim の既定に合わせたもの）
pub const VIM: &[Binding] = &[
    // モーション
    motion('h', Motion::Left),
    motion('l', Motion::Right),
    motion(' ', Motion::Right),
    motion('k', Motion::Up),
    motion('j', Motion::Down),
    motion('w', Motion::WordForward { big: false }),
    motion('W', Motion::WordForward { big: true }),
    motion('b', Motion::WordBackward { big: false }),
    motion('B', Motion::WordBackward { big: true }),
    motion('e', Motion::WordEnd { big: false }),
    motion('E', Motion::WordEnd { big: true }),
    motion('0', Motion::LineStart),
    motion('^', Motion::FirstNonBlank),
    motion('$', Motion::LineEnd),
    motion('G', Motion::LastLine(None)),
    motion('%', Motion::MatchingBracket),
    motion('H', Motion::Screen(ScreenLine::Top(1))),
    motion('M', Motion::Screen(ScreenLine::Middle)),
    motion('L', Motion::Screen(ScreenLine::Bottom(1))),
    motion('}', Motion::Paragraph(Direction::Forward)),
    motion('{', Motion::Paragraph(Direction::Backward)),
    motion(')', Motion::Sentence(Direction::Forward)),
    motion('(', Motion::Sentence(Direction::Backward)),
    motion('+', Motion::LineFirstNonBlank(Direction::Forward)),
    motion('-', Motion::LineFirstNonBlank(Direction::Backward)),
    motion('_', Motion::CurrentLineFirstNonBlank),
    motion('|', Motion::Column),
    // `g` のあと
    motion('g', Motion::FirstLine(None))
        .after(Lead::G)
        .hint(crate::text!("Go to the first line")),
    motion('e', Motion::WordEndBackward { big: false })
        .after(Lead::G)
        .hint(crate::text!("Back to the end of the previous word")),
    motion('E', Motion::WordEndBackward { big: true })
        .after(Lead::G)
        .hint(crate::text!("Back to the end of the previous WORD")),
    motion('_', Motion::LastNonBlank)
        .after(Lead::G)
        .hint(crate::text!("Last non-blank character of the line")),
    motion('j', Motion::ScreenRow(Direction::Forward))
        .after(Lead::G)
        .hint(crate::text!("Down one display row")),
    motion('k', Motion::ScreenRow(Direction::Backward))
        .after(Lead::G)
        .hint(crate::text!("Up one display row")),
    // `]` `[` のあと
    motion('c', Motion::Change(Direction::Forward))
        .after(Lead::Bracket(Direction::Forward))
        .hint(crate::text!("Next change")),
    motion('c', Motion::Change(Direction::Backward))
        .after(Lead::Bracket(Direction::Backward))
        .hint(crate::text!("Previous change")),
];

/// 表を引く: 前置き・キー・場所が合う最初の行の割り当て先
#[must_use]
pub fn lookup(
    bindings: &[Binding],
    lead: Option<Lead>,
    chord: Chord,
    place: Place,
) -> Option<Bound> {
    bindings
        .iter()
        .find(|binding| {
            binding.lead == lead && binding.chord == chord && binding.places.contains(place)
        })
        .map(|binding| binding.bound)
}

/// 今キーを打つ場所。Insert・置換・コマンドラインでは表を引かないので `None`
pub(super) fn place(mode: &Mode, pending: &Pending) -> Option<Place> {
    let operator = pending.operator.map(|(operator, _)| operator);
    match (mode, operator) {
        (Mode::Normal | Mode::Visual(_), Some(operator)) => Some(Place::AfterOperator(operator)),
        (Mode::Normal, None) => Some(Place::Normal),
        (Mode::Visual(_), None) => Some(Place::Visual),
        (Mode::Insert(_) | Mode::Replace(_) | Mode::CommandLine(_), _) => None,
    }
}
