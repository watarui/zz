//! キーの割り当て: どのキーで何をするかを、1 つの表（[`Binding`] の並び。既定は [`VIM`]）で持つ。
//!
//! 表にするのは「キー → 割り当て先」だけで、Vim の文法（回数 → オペレータ → モーション）はエンジンのコードに残す。
//! 回数・レジスタの名前・`f` `r` `m` のあとの 1 文字・テキストオブジェクトの中身・矩形の Visual だけのキー・`.` は表に
//! 載せない（キーではなく引数か、文法そのもののため）。
//!
//! 行は「前置き（[`Lead`]）・キー（[`VimKey`]）・効く場所（[`Places`]）・割り当て先（[`Bound`]）・Neovim との関係
//! （[`Origin`]）・キーガイドに出すか（[`GuideListing`]）」の 6 つ。同じ前置きとキーでも、場所が違えば別の行にできる（Normal の `i` は
//! 入力、Visual・オペレータのあとの `i` はテキストオブジェクト）。引くのは前から線形に（行は 100 ほどで、キー 1 回に
//! 1〜2 回しか引かない）。
//!
//! 「何をするキーか」の説明は行に書かず、割り当て先から引く（[`describe()`]。網羅の `match` なので、割り当て先を
//! 足したら説明を書かないとコンパイルが通らない）。キーガイドとキーの台帳（`app::key_ledger`）の両方がこれを出す。
//!
//! エンジンは表を [`super::Settings`] の `bindings` 越しに読む（定数を直に見ない）ので、別の表を渡せば割り当てが変わる。
//! キーガイド（[`super::Waiting::guide`]）も同じ表から作る。
//!
//! `<Leader>`（[`Leader`]）は設定（`vim.leader` と `[keys.leader]`）から作るので表に入れず、[`super::Settings`] の
//! `leader` で渡す。引くときは表より先に見る（[`lookup_with`]）。

use std::sync::LazyLock;

use crate::command::CommandId;
use crate::pattern::Direction;

use crate::key::Key;
/// 表で引くキー。矢印・Backspace・Enter は、引く前に `h` `l` `k` `j` `+` に読み替える（エンジンの入口）ので、
/// 文字だけで足りる
pub use crate::key::VimKey;

use super::effect::{CommandLineKind, ScreenPosition, TabRequest};
use super::state::{Mode, Pending};

pub use super::ex::Joining;
pub use super::state::{
    CharCommand, CharFind, CharFindStop, MarkJump, Operator, Scope, VisualKind,
};

mod describe;

pub use describe::describe;

/// キーの割り当ての 1 行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// 前に打ってあるキー（`g` `Z` `z` `]` `[`）。`None` は最初のキー
    pub lead: Option<Lead>,
    pub chord: VimKey,
    /// この行が効く場所
    pub places: Places,
    pub bound: Bound,
    /// Neovim の既定との関係（キーの台帳に出す。既定は [`Origin::Neovim`]）
    pub origin: Origin,
    /// 前置きのあとのキーガイドに出すか（既定は [`GuideListing::Listed`]）
    pub listing: GuideListing,
}

/// Neovim の既定との関係（キーの台帳に出す）。行の由来は「キー → 割り当て先」が Neovim と同じかだけを言い、
/// 細かい挙動の違いは台帳の決めごと（`vim::ledger::NOTES`）に書く。決めごとが行を指していれば（`Note::rows`）、
/// 台帳はその行に「一部違う」と出す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Neovim の既定と同じキーで、同じ意味。Neovim と比べて確かめているのは、差分テスト
    /// （`vim/tests/against_nvim.rs`）が作るキーだけ
    Neovim,
    /// Neovim にもあるキーだが、意図して違える。理由（英語。`crate::text!`）
    Differs(&'static str),
    /// Neovim の既定にない、zz のキー。理由（英語。`crate::text!`）
    Own(&'static str),
}

impl Origin {
    /// 理由（同じものにはない）
    #[must_use]
    pub const fn reason(self) -> Option<&'static str> {
        match self {
            Self::Neovim => None,
            Self::Differs(reason) | Self::Own(reason) => Some(reason),
        }
    }
}

/// 前置きのあとのキーガイド（`g` を打って待つと出る一覧）に出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideListing {
    Listed,
    /// 受け付けるが、キーガイドには出さない
    Unlisted,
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

    /// Neovim にもあるキーだが、意図して違える（理由は英語の `crate::text!`）
    #[must_use]
    pub const fn differs(self, reason: &'static str) -> Self {
        Self {
            origin: Origin::Differs(reason),
            ..self
        }
    }

    /// Neovim の既定にない、zz のキー（理由は英語の `crate::text!`）
    #[must_use]
    pub const fn own(self, reason: &'static str) -> Self {
        Self {
            origin: Origin::Own(reason),
            ..self
        }
    }

    /// 受け付けるが、前置きのあとのキーガイドには出さない
    #[must_use]
    pub const fn unlisted(self) -> Self {
        Self {
            listing: GuideListing::Unlisted,
            ..self
        }
    }
}

/// 文字のキーの行（前置きなし・Neovim と同じ・キーガイドに出す）
#[must_use]
pub const fn key(ch: char, places: Places, bound: Bound) -> Binding {
    Binding {
        lead: None,
        chord: VimKey::Char(ch),
        places,
        bound,
        origin: Origin::Neovim,
        listing: GuideListing::Listed,
    }
}

/// Ctrl と文字のキーの行（前置きなし・Neovim と同じ・キーガイドに出す）
#[must_use]
pub const fn ctrl(ch: char, places: Places, bound: Bound) -> Binding {
    Binding {
        chord: VimKey::Control(ch),
        ..key(ch, places, bound)
    }
}

/// 次のキーの意味を変える前置き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lead {
    /// `g`
    G,
    /// `Z`（`ZZ` `ZQ`）
    Z,
    /// `z`（`zt` `zz` `zb` `zq`）
    Scroll,
    /// `]`（Forward）`[`（Backward）
    Bracket(Direction),
    /// `<Leader>`（次の 1 文字でアプリのコマンドを呼ぶ。キーは設定で決まる。[`Leader`]）
    Leader,
}

impl Lead {
    /// 打ちかけのキーとして見せる書き方（`g` `Z` `z` `]` `[`。`<Leader>` はキーによらず `<Leader>`）
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::G => "g",
            Self::Z => "Z",
            Self::Scroll => "z",
            Self::Bracket(Direction::Forward) => "]",
            Self::Bracket(Direction::Backward) => "[",
            Self::Leader => "<Leader>",
        }
    }
}

/// 割り当ての表のキーの書き方（キーの台帳とキーガイドの一覧が出す）: 前置きとキーを続ける（`gg` `ZZ`）。
/// Ctrl は `Ctrl-R`、前置きのあとは `g Ctrl-A`、空白は `Space`（前置きのあとは `] Space`）
#[must_use]
pub fn key_name(lead: Option<Lead>, chord: VimKey) -> String {
    let key = match chord {
        VimKey::Char(' ') => "Space".to_string(),
        VimKey::Char(ch) => ch.to_string(),
        VimKey::Control(ch) => format!("Ctrl-{}", ch.to_ascii_uppercase()),
    };
    match (lead, chord) {
        (None, _) => key,
        (Some(lead), VimKey::Control(_) | VimKey::Char(' ')) => format!("{} {key}", lead.key()),
        (Some(lead), VimKey::Char(_)) => format!("{}{key}", lead.key()),
    }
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
    /// Visual とオペレータのあと（Normal では効かない）
    pub const NOT_NORMAL: Self = Self(6);
    /// Normal とオペレータのあと（Visual では効かない）
    pub const NOT_VISUAL: Self = Self(5);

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
    Command(KeyCommand),
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー。表には書かず、[`Leader`] から引く）
    App(CommandId),
}

/// `<Leader>`: 前置きにするキーと、そのあとの 1 文字で呼ぶアプリのコマンド。設定（`vim.leader` と
/// `[keys.leader]`）から作るので [`VIM`] の表に入れず、[`super::Settings`] の `leader` で渡す。
///
/// 前置きにするキーは、Normal・Visual で前置きなしに打ったときだけ表より先に `<Leader>` になる（Space なら
/// 表の「右へ」は Normal・Visual で効かなくなる。Neovim の割り当てと違い、待っても元のキーの意味には戻らない）。
/// オペレータのあと（`d<Space>`）と、ほかの前置きのあと（`]<Space>`）は表のまま
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Leader {
    /// 前置きにするキー（`None` なら使わない）
    pub key: Option<VimKey>,
    /// そのあとの 1 文字と呼ぶコマンド（キーガイドに出す順）
    pub commands: Vec<LeaderCommand>,
}

/// `<Leader>` のあとの 1 文字で呼ぶアプリのコマンド
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaderCommand {
    pub key: char,
    pub command: CommandId,
    /// キーガイドに出す名前（英語の `crate::text!`。Shell が今の言語に訳す）
    pub label: &'static str,
}

impl Leader {
    /// `<Leader>` のあとの `chord` で呼ぶコマンド
    #[must_use]
    pub fn command(&self, chord: VimKey) -> Option<CommandId> {
        self.commands
            .iter()
            .find(|command| VimKey::Char(command.key) == chord)
            .map(|command| command.command)
    }

    /// `chord` を `place` で前置きなしに打つと `<Leader>` になるか（Normal・Visual だけ）
    #[must_use]
    pub fn starts(&self, chord: VimKey, place: Place) -> bool {
        self.key == Some(chord) && matches!(place, Place::Normal | Place::Visual)
    }

    /// `command` を呼ぶキーの名前（`Space f`。前置きにするキーがなければ `None`）
    #[must_use]
    pub fn keys(&self, command: &LeaderCommand) -> Option<String> {
        let lead = key_name(None, self.key?);
        Some(format!(
            "{lead} {}",
            key_name(None, VimKey::Char(command.key))
        ))
    }

    /// コマンド `id` を呼ぶキーの名前（`Space ?`。どのキーにも割り当てていないか、前置きにするキーがなければ `None`）
    #[must_use]
    pub fn keys_for(&self, id: CommandId) -> Option<String> {
        let command = self.commands.iter().find(|command| command.command == id)?;
        self.keys(command)
    }
}

/// モーションでもオペレータでもないコマンド。名前は「何をするか」で付け、キーの文字は持たない
/// （割り当て直しても意味が変わらないように）。Normal と Visual の両方で効くものは、中でモードを見る
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCommand {
    /// 入力に入る（`i` `a` `I` `A` `gi` `gI`）。回数があれば、抜けるときに入力した文字列をその回数にする
    Insert(InsertAt),
    /// 置換モードに入る（`R`）
    ReplaceMode,
    /// 下（Forward）/ 上に行を開いて入力に入る（`o` `O`）
    OpenLine(Direction),
    /// Visual に入る（`v` `V` `Ctrl-V`）。Visual では種類を変え、同じ種類なら抜ける
    Visual(VisualKind),
    /// オペレータのあとの `v` `V` `Ctrl-V`: 次のモーション・テキストオブジェクトの範囲を文字・行・矩形にする
    /// （文字単位のモーションに `v` なら、包含と排他を入れ替える）
    ForceMotion(VisualKind),
    /// 選択の両端を入れ替える（Visual の `o`）
    SwapVisualEnds,
    /// 直前の選択を選び直す（`gv`）
    Reselect,
    /// 選んだ行全体にオペレータを当てる（Visual の `X` `D` `Y` `C` `S` `R`。矩形のときの範囲は `block`）
    VisualLines {
        operator: Operator,
        block: BlockReach,
    },
    /// モーションにオペレータを当てる（`x` `X` `s` `Y` `D` `C`。`x` は `dl`）。Visual では選択に当てる
    /// （Visual の `x` `s`）
    Operate(Operator, Motion),
    /// カーソルの行から回数分の行にオペレータを当てる（`S`）
    OperateLines(Operator),
    /// カーソルの文字の大文字・小文字を入れ替えて進む（Normal の `~`）
    ToggleCaseChar,
    /// 行をつなぐ（`J` は空白 1 つで、`gJ` はそのまま。Visual では選んだ行）
    Join(Joining),
    /// 直前の置換をこの行に繰り返す（`&`）
    RepeatSubstitute,
    /// 貼る（`p` `P`。Visual では選択に貼る）
    Put(PutSide),
    /// 貼って、カーソルを貼ったものの後ろへ（`gp` `gP`。Visual では選択に貼る）
    PutPast(PutSide),
    /// 数を足す・引く（`Ctrl-A` `Ctrl-X`）。`progressive` は Visual の `g Ctrl-A` `g Ctrl-X`（行ごとに増やす）
    Increment { sign: Sign, progressive: bool },
    /// 元に戻す（`u`）
    Undo,
    /// 最後に変えた 1 行を、変える前に戻す（`U`）
    UndoLine,
    /// やり直す（`Ctrl-R`）
    Redo,
    /// 直前の `f` `F` `t` `T` を繰り返す（`;`。逆向きは `,`）
    RepeatFind { reversed: bool },
    /// 直前の検索を繰り返す（`n`。逆向きは `N`）。オペレータのあとは見つけた所までに当てる
    SearchAgain { reversed: bool },
    /// カーソルの単語を探す（`*` `#`）
    SearchWord(Direction),
    /// カーソルの単語を、長い単語の一部も含めて探す（`g*` `g#`）
    SearchWordPart(Direction),
    /// 選んだ文字列を探す（Visual の `*` `#`。Neovim だけの既定の割り当て）
    SearchSelection(Direction),
    /// 直前のパターンの一致を選ぶ（`gn` `gN`）。オペレータのあとは、その一致に当てる
    SelectMatch(Direction),
    /// コマンドラインを開く（`/` `?` `:`）。オペレータのあとの `/` `?` は、確定したら見つけた所までに当てる
    CommandLine(CommandLineKind),
    /// マクロの記録を止める。記録中でなければ、記録先のレジスタを待つ（`q`）
    ToggleRecording,
    /// 次に打つ検索のキー（`n` `N` `*` `#` `gn`）の一致すべてにカーソルを置く（`zq`。主のカーソルは動かさない）
    PlaceAtMatches,
    /// 主のカーソルの所にカーソルを置く。もう置いてあれば外す（`Q`。`1Q` は置くだけ、`2Q` は外すだけ）
    ToggleCursor,
    /// 選択のかかる各行に、主のカーソルの列でカーソルを置いて Normal モードへ（Visual の `Q`）
    PlaceCursorsOnLines,
    /// 置いたカーソルを消し（前の組として覚える）、検索の強調も消す（`Ctrl-L`。`:nohlsearch` と同じ）
    ClearCursors,
    /// 前の組（消した置いたカーソル）と、消したときの主のカーソルの位置を戻す（`gQ`。置いてある間は何もしない）
    RestoreCursors,
    /// 主のカーソルを、次（Forward）・前の置いたカーソルへ回数分だけ移す。端では反対の端へ回る（`]C` `[C`）
    StepCursor(Direction),
    /// 半画面（`half`）/ 1 画面スクロールする（`Ctrl-D` `Ctrl-U` `Ctrl-F` `Ctrl-B`）
    ScrollPage { half: bool, direction: Direction },
    /// 表示を回数分の行だけスクロールする（`Ctrl-E` `Ctrl-Y`）
    ScrollView(Direction),
    /// カーソルの行を画面の上・真ん中・下へ（`zt` `zz` `zb`。回数があれば、その行へ動いてから）
    ScrollCursorTo(ScreenPosition),
    /// ジャンプリストを回数分たどる（`Ctrl-O` は古い位置へ戻る `Backward`、`Ctrl-I` は新しい位置へ進む `Forward`）。
    /// 今のタブの中だけ
    Jump(Direction),
    /// タブを選ぶ（`gt` `gT` `]b` `[b` `]B` `[B` `Ctrl-^`。回数の読み方は [`tab_requests`]）
    Tab(TabMove),
    /// 保存していない変更があれば書いて、閉じる（`ZZ`。`:x`）
    SaveAndClose,
    /// 書かずに閉じる（`ZQ`。`:q!`）
    CloseWithoutSaving,
    /// Visual・オペレータのあとの `gI`: 入力に入らず行頭へ動く（Neovim と同じ。キーガイドに出さない）
    LineStartOnly,
    /// カーソルの行の下（Forward）/ 上に、回数分の空の行を足す。カーソルは同じ文字に残る（`]<Space>` `[<Space>`）
    BlankLines(Direction),
    /// カーソルの文字の番号（10 進・16 進・8 進）をステータスバーに出す（`ga`）
    CharacterCode,
    /// カーソルの文字の UTF-8 のバイトを 16 進でステータスバーに出す（`g8`）
    CharacterBytes,
    /// ラベルジャンプ（`gs`）: 続けて打った文字の並びに合う画面の中の所にラベルを出し、ラベルを打つとそこへ跳ぶ
    /// （`engine/label_jump.rs`）。回数は捨てる。設定（`vim.label_jump`）で切ると、表からこの行を除く
    /// （[`without_label_jump`]）
    LabelJump,
}

/// タブの選び方（[`KeyCommand::Tab`]。回数の読み方は [`tab_requests`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMove {
    /// 隣のタブ（`gt` `gT`）。`{N}gt` は N 番目のタブ、`{N}gT` は N 個前のタブ
    Neighbor(Direction),
    /// 回数分だけ隣へ。端では反対の端へ回る（`]b` `[b`。Neovim の `:bnext` `:bprevious`）
    Cycle(Direction),
    /// 最後（Forward）/ 最初のタブ。回数があれば、その番号のタブ（`]B` `[B`。Neovim の `:blast` `:brewind`）
    End(Direction),
    /// 前に選んでいたタブ。回数があれば、その番号のタブ（`Ctrl-^`。Neovim の alternate file と `:buffer N`）
    Alternate,
}

/// 矩形の Visual で、大文字の `X` `D` `Y` `C` `S` `R` が当てる範囲（文字・行の Visual では、どれも行全体）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockReach {
    /// 矩形のまま（`X` `Y`。`x` `y` と同じ）
    AsIs,
    /// 矩形の左端から行末まで（`D` `C`）
    ToLineEnd,
    /// 行全体（`S` `R`。Vim と同じ）
    WholeLines,
}

/// 貼る側（`p` は後ろ、`P` は前）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutSide {
    After,
    Before,
}

/// 数を足すか引くか（`Ctrl-A` `Ctrl-X`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Add,
    Subtract,
}

/// 入力をどこから始めるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertAt {
    /// `i`
    Cursor,
    /// `a`（空の行ではカーソルの位置）
    After,
    /// `I`（字下げのあと。空白だけの行では最後の空白の後ろ）
    FirstNonBlank,
    /// `A`
    LineEnd,
    /// `gI`（行頭。字下げの前）
    LineStart,
    /// `gi`（最後に入力を終えた所）
    LastInsert,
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
        find: CharFind,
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
    DiffChange(Direction),
    /// `g0` `g^`（`first_non_blank`）: カーソルのある段（折り返した見た目の行）の頭・最初の空白でない文字
    ScreenRowStart {
        first_non_blank: bool,
    },
    /// `g$`: カーソルのある段の最後の文字（回数があれば回数 - 1 段下の段）
    ScreenRowEnd,
    /// `gM`: 行の見た目の幅の真ん中（回数（1〜100）があれば、その割合の列）
    LineMiddle(Option<usize>),
    /// `[(` `[{`（Backward）`])` `]}`（Forward）: 回数分外側の、閉じていない括弧
    Unclosed {
        open: char,
        close: char,
        direction: Direction,
    },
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
const NORMAL: Places = Places::NORMAL;
const VISUAL: Places = Places::VISUAL;
const OPERATOR: Places = Places::OPERATOR;
const NO_OPERATOR: Places = Places::NO_OPERATOR;
const NOT_NORMAL: Places = Places::NOT_NORMAL;
const NOT_VISUAL: Places = Places::NOT_VISUAL;

const fn motion(ch: char, motion: Motion) -> Binding {
    key(ch, ALL, Bound::Motion(motion))
}

const fn unclosed(open: char, close: char, direction: Direction) -> Motion {
    Motion::Unclosed {
        open,
        close,
        direction,
    }
}

const fn command(ch: char, places: Places, command: KeyCommand) -> Binding {
    key(ch, places, Bound::Command(command))
}

const fn operator(ch: char, operator: Operator) -> Binding {
    key(ch, ALL, Bound::Operator(operator))
}

/// 次の 1 文字を待つキー
const fn waits(ch: char, places: Places, command: CharCommand) -> Binding {
    key(ch, places, Bound::Char(command))
}

/// `f` `F` `t` `T`
const fn find(ch: char, direction: Direction, stop: CharFindStop) -> Binding {
    waits(ch, ALL, CharCommand::Find(CharFind { direction, stop }))
}

/// モーションにオペレータを当てるコマンド（`x` `X` `s` `Y` `D` `C`）
const fn operate(ch: char, places: Places, operator: Operator, motion: Motion) -> Binding {
    command(ch, places, KeyCommand::Operate(operator, motion))
}

/// Visual の大文字の `X` `D` `Y` `C` `S` `R`
const fn visual_lines(ch: char, operator: Operator, block: BlockReach) -> Binding {
    command(ch, VISUAL, KeyCommand::VisualLines { operator, block })
}

/// Normal・Visual の Ctrl のキー（オペレータのあとでは、打ちかけを捨てるだけ）
const fn control(ch: char, command: KeyCommand) -> Binding {
    ctrl(ch, NO_OPERATOR, Bound::Command(command))
}

const fn scroll_page(half: bool, direction: Direction) -> KeyCommand {
    KeyCommand::ScrollPage { half, direction }
}

const fn increment(sign: Sign, progressive: bool) -> KeyCommand {
    KeyCommand::Increment { sign, progressive }
}

/// `z` のあとの `t` `z` `b`（オペレータのあと `dz` は、次のキーごと捨てる）
const fn scroll_to(ch: char, position: ScreenPosition) -> Binding {
    command(ch, NO_OPERATOR, KeyCommand::ScrollCursorTo(position)).after(Lead::Scroll)
}

/// Vim の割り当て（Neovim の既定に合わせたもの）
pub const VIM: &[Binding] = &[
    // モーション
    motion('h', Motion::Left),
    motion('l', Motion::Right),
    // 行末で次の行へ移らない（`l` と同じ。Neovim は 'whichwrap' の既定で移る）
    motion(' ', Motion::Right).differs(crate::text!(
        "Stops at the end of the line (Neovim goes on to the next line). Rarely relied on"
    )),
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
    // 前置き（次のキーで意味が決まる）。オペレータのあとの `z`（`dzt`）も次のキーまで読み、打ちかけごと捨てる
    key('g', ALL, Bound::Lead(Lead::G)),
    key('z', ALL, Bound::Lead(Lead::Scroll)),
    key('Z', NORMAL, Bound::Lead(Lead::Z)),
    key(']', ALL, Bound::Lead(Lead::Bracket(Direction::Forward))),
    key('[', ALL, Bound::Lead(Lead::Bracket(Direction::Backward))),
    // 次の 1 文字を待つ。オペレータのあとの `"`（`d"a`）は、Vim と同じく打ちかけごと捨てる
    find('f', Direction::Forward, CharFindStop::On),
    find('F', Direction::Backward, CharFindStop::On),
    find('t', Direction::Forward, CharFindStop::Before),
    find('T', Direction::Backward, CharFindStop::Before),
    waits('\'', ALL, CharCommand::JumpMark(MarkJump::Line)),
    waits('`', ALL, CharCommand::JumpMark(MarkJump::Exact)),
    waits('r', NO_OPERATOR, CharCommand::Replace),
    waits('m', NO_OPERATOR, CharCommand::SetMark),
    waits('"', NO_OPERATOR, CharCommand::Register),
    waits('@', NO_OPERATOR, CharCommand::Play),
    // オペレータ（Visual なら選択に当てる。大文字・小文字の `u` `U` `~` は Visual だけ）
    operator('d', Operator::Delete),
    operator('y', Operator::Yank),
    operator('c', Operator::Change),
    operator('>', Operator::Indent),
    operator('<', Operator::Outdent),
    key('u', VISUAL, Bound::Operator(Operator::Lowercase)),
    key('U', VISUAL, Bound::Operator(Operator::Uppercase)),
    key('~', VISUAL, Bound::Operator(Operator::ToggleCase)),
    // テキストオブジェクト（`diw` `va(`）
    key('i', NOT_NORMAL, Bound::TextObject(Scope::Inner)),
    key('a', NOT_NORMAL, Bound::TextObject(Scope::Around)),
    // 入力に入る
    command('i', NORMAL, KeyCommand::Insert(InsertAt::Cursor)),
    command('a', NORMAL, KeyCommand::Insert(InsertAt::After)),
    command('I', NORMAL, KeyCommand::Insert(InsertAt::FirstNonBlank)),
    command('A', NORMAL, KeyCommand::Insert(InsertAt::LineEnd)),
    command('R', NORMAL, KeyCommand::ReplaceMode),
    command('o', NORMAL, KeyCommand::OpenLine(Direction::Forward)),
    command('O', NORMAL, KeyCommand::OpenLine(Direction::Backward)),
    // Visual
    command('v', NO_OPERATOR, KeyCommand::Visual(VisualKind::Char)),
    command('V', NO_OPERATOR, KeyCommand::Visual(VisualKind::Line)),
    command('v', OPERATOR, KeyCommand::ForceMotion(VisualKind::Char)),
    command('V', OPERATOR, KeyCommand::ForceMotion(VisualKind::Line)),
    command('o', VISUAL, KeyCommand::SwapVisualEnds),
    // 矩形では左右の角を入れ替える（矩形だけのキーとして表より先に見る。`engine/block.rs`）
    command('O', VISUAL, KeyCommand::SwapVisualEnds),
    visual_lines('X', Operator::Delete, BlockReach::AsIs),
    visual_lines('D', Operator::Delete, BlockReach::ToLineEnd),
    visual_lines('Y', Operator::Yank, BlockReach::AsIs),
    visual_lines('C', Operator::Change, BlockReach::ToLineEnd),
    visual_lines('S', Operator::Change, BlockReach::WholeLines),
    visual_lines('R', Operator::Change, BlockReach::WholeLines),
    // 編集（Visual の `x` `s` は選択に当てる）
    operate('x', NO_OPERATOR, Operator::Delete, Motion::Right),
    operate('X', NORMAL, Operator::Delete, Motion::Left),
    operate('s', NO_OPERATOR, Operator::Change, Motion::Right),
    command('S', NORMAL, KeyCommand::OperateLines(Operator::Change)),
    // Neovim と同じく `y$`（Vim の `yy` ではない）
    operate('Y', NORMAL, Operator::Yank, Motion::LineEnd),
    operate('D', NORMAL, Operator::Delete, Motion::LineEnd),
    operate('C', NORMAL, Operator::Change, Motion::LineEnd),
    command('~', NORMAL, KeyCommand::ToggleCaseChar),
    command('J', NO_OPERATOR, KeyCommand::Join(Joining::Spaced)),
    command('&', NORMAL, KeyCommand::RepeatSubstitute),
    command('p', NO_OPERATOR, KeyCommand::Put(PutSide::After)),
    command('P', NO_OPERATOR, KeyCommand::Put(PutSide::Before)),
    command('u', NORMAL, KeyCommand::Undo),
    command('U', NORMAL, KeyCommand::UndoLine),
    // 探す
    command(';', ALL, KeyCommand::RepeatFind { reversed: false }),
    command(',', ALL, KeyCommand::RepeatFind { reversed: true }),
    command('n', ALL, KeyCommand::SearchAgain { reversed: false }),
    command('N', ALL, KeyCommand::SearchAgain { reversed: true }),
    command('*', NOT_VISUAL, KeyCommand::SearchWord(Direction::Forward)),
    command('#', NOT_VISUAL, KeyCommand::SearchWord(Direction::Backward)),
    command('*', VISUAL, KeyCommand::SearchSelection(Direction::Forward)),
    command('#', VISUAL, KeyCommand::SearchSelection(Direction::Backward)),
    command('/', ALL, KeyCommand::CommandLine(CommandLineKind::SearchForward)),
    command('?', ALL, KeyCommand::CommandLine(CommandLineKind::SearchBackward)),
    command(':', NO_OPERATOR, KeyCommand::CommandLine(CommandLineKind::Ex)),
    command('q', NO_OPERATOR, KeyCommand::ToggleRecording),
    // 置いたカーソル（Neovim 0.13 から。マクロを再生する Vim の `Q` ではない）
    command('Q', NORMAL, KeyCommand::ToggleCursor),
    command('Q', VISUAL, KeyCommand::PlaceCursorsOnLines),
    // Ctrl
    ctrl('r', NORMAL, Bound::Command(KeyCommand::Redo)),
    // `d` のあとの `Ctrl-R` もやり直す（Neovim はオペレータごと捨てる。同じ行にすると台帳が「同じ」と出す）
    ctrl('r', OPERATOR, Bound::Command(KeyCommand::Redo)).differs(crate::text!(
        "Neovim cancels the operator and does nothing. Rarely typed, so zz keeps redoing as Ctrl-R alone does"
    )),
    control('v', KeyCommand::Visual(VisualKind::Block)),
    ctrl('v', OPERATOR, Bound::Command(KeyCommand::ForceMotion(VisualKind::Block))),
    control('a', increment(Sign::Add, false)),
    control('x', increment(Sign::Subtract, false)),
    control('d', scroll_page(true, Direction::Forward)),
    control('u', scroll_page(true, Direction::Backward)),
    control('f', scroll_page(false, Direction::Forward)),
    control('b', scroll_page(false, Direction::Backward)),
    control('e', KeyCommand::ScrollView(Direction::Forward)),
    control('y', KeyCommand::ScrollView(Direction::Backward)),
    ctrl('^', NORMAL, Bound::Command(KeyCommand::Tab(TabMove::Alternate))).differs(BUFFERS_ARE_TABS),
    // ジャンプリスト（Visual では Neovim と同じく何もせずに失敗する。オペレータのあとでは打ちかけを捨てて失敗する。
    // `engine/normal.rs` の `control_key`）
    ctrl('o', NORMAL, Bound::Command(KeyCommand::Jump(Direction::Backward))),
    ctrl('i', NORMAL, Bound::Command(KeyCommand::Jump(Direction::Forward))),
    ctrl('l', NORMAL, Bound::Command(KeyCommand::ClearCursors)),
    // `g` のあと
    motion('g', Motion::FirstLine(None))
        .after(Lead::G),
    motion('e', Motion::WordEndBackward { big: false })
        .after(Lead::G),
    motion('E', Motion::WordEndBackward { big: true })
        .after(Lead::G)
        .unlisted(),
    // `g` のあとのキーガイドは帯に収まる数（20）までなので、`$` とほぼ同じ `g_` は出さない
    motion('_', Motion::LastNonBlank)
        .after(Lead::G)
        .unlisted(),
    motion('j', Motion::ScreenRow(Direction::Forward))
        .after(Lead::G),
    motion('k', Motion::ScreenRow(Direction::Backward))
        .after(Lead::G),
    motion('0', Motion::ScreenRowStart { first_non_blank: false })
        .after(Lead::G),
    motion('$', Motion::ScreenRowEnd)
        .after(Lead::G),
    // 同じく、`g0` から思いつく `g^` と、めったに使わない `gM` は出さない
    motion('^', Motion::ScreenRowStart { first_non_blank: true })
        .after(Lead::G)
        .unlisted(),
    motion('M', Motion::LineMiddle(None))
        .after(Lead::G)
        .unlisted(),
    command('J', NO_OPERATOR, KeyCommand::Join(Joining::Raw))
        .after(Lead::G),
    command('v', NO_OPERATOR, KeyCommand::Reselect)
        .after(Lead::G),
    command('i', NORMAL, KeyCommand::Insert(InsertAt::LastInsert))
        .after(Lead::G),
    // 同じく、`I` から思いつく `gI`、`gp` `g*` の逆向きの `gP` `g#` は出さない（`gT` は表のキーガイドにも出るので出す）
    command('I', NORMAL, KeyCommand::Insert(InsertAt::LineStart))
        .after(Lead::G)
        .unlisted(),
    command('p', NO_OPERATOR, KeyCommand::PutPast(PutSide::After))
        .after(Lead::G),
    command('P', NO_OPERATOR, KeyCommand::PutPast(PutSide::Before))
        .after(Lead::G)
        .unlisted(),
    // Visual では選択をやめてからタブを移る（`engine/key_command.rs`）
    command('t', NO_OPERATOR, KeyCommand::Tab(TabMove::Neighbor(Direction::Forward)))
        .after(Lead::G),
    command('T', NO_OPERATOR, KeyCommand::Tab(TabMove::Neighbor(Direction::Backward)))
        .after(Lead::G),
    command('*', ALL, KeyCommand::SearchWordPart(Direction::Forward))
        .after(Lead::G),
    command('#', ALL, KeyCommand::SearchWordPart(Direction::Backward))
        .after(Lead::G)
        .unlisted(),
    command('n', ALL, KeyCommand::SelectMatch(Direction::Forward))
        .after(Lead::G),
    // `g` のあとのキーガイドは帯に収まる数（20）までなので、`gn` から思いつく `gN` と、`ge` から思いつく `gE` は出さない
    command('N', ALL, KeyCommand::SelectMatch(Direction::Backward))
        .after(Lead::G)
        .unlisted(),
    // ラベルジャンプ（Normal・Visual だけ。オペレータのあとの `dgs` は打ちかけを捨てる）
    command('s', NO_OPERATOR, KeyCommand::LabelJump)
        .after(Lead::G)
        .differs(crate::text!(
            "In Neovim it sleeps for the count in seconds, which is of no use while editing. zz uses it to jump to a place on the screen"
        )),
    // カーソルの文字を調べる（Visual では選んだまま）。`g` のあとのキーガイドは帯に収まる数（20）までなので、
    // ラベルジャンプ `gs` を出す代わりに、めったに使わない `ga` は出さない（`g8` も同じく出さない）
    command('a', NO_OPERATOR, KeyCommand::CharacterCode)
        .after(Lead::G)
        .unlisted()
        .differs(crate::text!("zz has no digraphs, so it never adds one (for a character with a digraph, Neovim writes Oct and adds Digr)")),
    command('8', NO_OPERATOR, KeyCommand::CharacterBytes)
        .after(Lead::G)
        .unlisted(),
    // 入力に入らずに行頭へ動くだけ（`0` と同じことをする癖なので、キーガイドには出さない）
    command('I', NOT_NORMAL, KeyCommand::LineStartOnly)
        .after(Lead::G)
        .unlisted(),
    // Visual なら選択に当て、オペレータのあとで同じものなら行に当てる（`gugu`）
    operator('u', Operator::Lowercase)
        .after(Lead::G),
    operator('U', Operator::Uppercase)
        .after(Lead::G),
    operator('~', Operator::ToggleCase)
        .after(Lead::G),
    // 同じく、めったに使わない rot13 は出さない
    operator('?', Operator::Rot13)
        .after(Lead::G)
        .unlisted(),
    operator('q', Operator::Format)
        .after(Lead::G),
    // 同じ理由で、`gq` とほぼ同じ `gw` も出さない
    operator('w', Operator::FormatKeepCursor)
        .after(Lead::G)
        .unlisted(),
    // オペレータのあと（`dgc` `gcgc`）は、カーソルの行を含むコメントの行（`engine/comment.rs`）
    operator('c', Operator::Comment)
        .after(Lead::G),
    // Visual で選んだ行ごとに増やしながら足す・引く（連番を作る）
    ctrl('a', VISUAL, Bound::Command(increment(Sign::Add, true))).after(Lead::G),
    ctrl('x', VISUAL, Bound::Command(increment(Sign::Subtract, true))).after(Lead::G),
    // `g` のあとのキーガイドは帯に収まる数まで。めったに打たないので出さない
    command('Q', NORMAL, KeyCommand::RestoreCursors)
        .after(Lead::G)
        .unlisted(),
    // `Z` のあと
    command('Z', NORMAL, KeyCommand::SaveAndClose)
        .after(Lead::Z),
    command('Q', NORMAL, KeyCommand::CloseWithoutSaving)
        .after(Lead::Z),
    // `z` のあと
    scroll_to('t', ScreenPosition::Top),
    scroll_to('z', ScreenPosition::Center),
    scroll_to('b', ScreenPosition::Bottom),
    // 検索の一致すべてにカーソルを置く（Normal だけ。続けて打つ検索のキーを待つ）
    command('q', NORMAL, KeyCommand::PlaceAtMatches)
        .after(Lead::Scroll)
        .differs(crate::text!(
            "Neovim takes any motion after zq (zqw places a cursor at every word) and also has Visual zq. zz takes only the searches n, N, gn, * and #, which place a cursor at every match, and the cursor stays where it is; Visual Q places one on each line"
        )),
    // `]` `[` のあと
    motion('c', Motion::DiffChange(Direction::Forward))
        .after(Lead::Bracket(Direction::Forward))
        .differs(CHANGES_IN_ANY_TAB),
    motion('c', Motion::DiffChange(Direction::Backward))
        .after(Lead::Bracket(Direction::Backward))
        .differs(CHANGES_IN_ANY_TAB),
    motion(')', unclosed('(', ')', Direction::Forward))
        .after(Lead::Bracket(Direction::Forward)),
    motion('}', unclosed('{', '}', Direction::Forward))
        .after(Lead::Bracket(Direction::Forward)),
    motion('(', unclosed('(', ')', Direction::Backward))
        .after(Lead::Bracket(Direction::Backward)),
    motion('{', unclosed('{', '}', Direction::Backward))
        .after(Lead::Bracket(Direction::Backward)),
    command('b', NORMAL, KeyCommand::Tab(TabMove::Cycle(Direction::Forward)))
        .after(Lead::Bracket(Direction::Forward))
        .differs(BUFFERS_ARE_TABS),
    command('b', NORMAL, KeyCommand::Tab(TabMove::Cycle(Direction::Backward)))
        .after(Lead::Bracket(Direction::Backward))
        .differs(BUFFERS_ARE_TABS),
    command('B', NORMAL, KeyCommand::Tab(TabMove::End(Direction::Forward)))
        .after(Lead::Bracket(Direction::Forward))
        .differs(BUFFERS_ARE_TABS),
    command('B', NORMAL, KeyCommand::Tab(TabMove::End(Direction::Backward)))
        .after(Lead::Bracket(Direction::Backward))
        .differs(BUFFERS_ARE_TABS),
    command(' ', NORMAL, KeyCommand::BlankLines(Direction::Forward))
        .after(Lead::Bracket(Direction::Forward)),
    command(' ', NORMAL, KeyCommand::BlankLines(Direction::Backward))
        .after(Lead::Bracket(Direction::Backward)),
    command('C', NORMAL, KeyCommand::StepCursor(Direction::Forward))
        .after(Lead::Bracket(Direction::Forward))
        .differs(CURSORS_ONLY),
    command('C', NORMAL, KeyCommand::StepCursor(Direction::Backward))
        .after(Lead::Bracket(Direction::Backward))
        .differs(CURSORS_ONLY),
];

/// `]C` `[C` を Neovim と違えた理由
const CURSORS_ONLY: &str = crate::text!(
    "Neovim also jumps to the cursors removed last when none are placed, and works after an operator (d]C). Rarely used, so zz only moves between the placed cursors"
);

/// `]b` `[b` `]B` `[B` を Neovim と違えた理由（Ex の `:bnext` などと同じ）
const BUFFERS_ARE_TABS: &str = crate::text!(
    "zz has a tab for each buffer, so the buffer commands and the tab commands do the same"
);

/// `]c` `[c` を Neovim と違えた理由
const CHANGES_IN_ANY_TAB: &str = crate::text!(
    "Neovim moves between changes only in diff mode. zz moves between the changes marked beside the line numbers (against the git HEAD, or the saved file when the file is not in HEAD) in any tab"
);

/// [`VIM`] からラベルジャンプの行（`gs`）を除いた表（設定 `vim.label_jump` を切ったとき。`gs` は表にないキーになり、
/// 打ちかけを捨てるだけで、キーガイドにも出ない）
#[must_use]
pub fn without_label_jump() -> &'static [Binding] {
    static TABLE: LazyLock<Vec<Binding>> = LazyLock::new(|| {
        VIM.iter()
            .filter(|binding| binding.bound != Bound::Command(KeyCommand::LabelJump))
            .copied()
            .collect()
    });
    &TABLE
}

/// 表を引く: 前置き・キー・場所が合う最初の行の割り当て先
#[must_use]
pub fn lookup(
    bindings: &[Binding],
    lead: Option<Lead>,
    chord: VimKey,
    place: Place,
) -> Option<Bound> {
    bindings
        .iter()
        .find(|binding| {
            binding.lead == lead && binding.chord == chord && binding.places.contains(place)
        })
        .map(|binding| binding.bound)
}

/// 表と `<Leader>` を引く: Normal・Visual で前置きなしに打った `<Leader>` のキーは、表より先に `<Leader>` の待ち。
/// `<Leader>` のあとのキーは、そのキーのアプリのコマンド（なければ `None`）。ほかは表を引く（[`lookup`]）
#[must_use]
pub fn lookup_with(
    bindings: &[Binding],
    leader: &Leader,
    lead: Option<Lead>,
    chord: VimKey,
    place: Place,
) -> Option<Bound> {
    match lead {
        Some(Lead::Leader) => leader.command(chord).map(Bound::App),
        None if leader.starts(chord, place) => Some(Bound::Lead(Lead::Leader)),
        _ => lookup(bindings, lead, chord, place),
    }
}

/// キーガイドに出す行: キーガイドに出す（[`GuideListing::Listed`]）行のうち、その前置き・場所のもの（表の順）
pub fn listed(
    bindings: &[Binding],
    lead: Option<Lead>,
    place: Place,
) -> impl Iterator<Item = &Binding> {
    bindings.iter().filter(move |binding| {
        binding.listing == GuideListing::Listed
            && binding.lead == lead
            && binding.places.contains(place)
    })
}

/// Ctrl と `ch` を Vim が取るか（表に Ctrl の行があるか。場所と前置きは見ない）。取らないキーは
/// アプリのショートカットに任せる
#[must_use]
pub fn binds_ctrl(bindings: &[Binding], ch: char) -> bool {
    bindings
        .iter()
        .any(|binding| binding.chord == VimKey::Control(ch))
}

/// Ctrl と `ch` が、ほかのキーの別名なら、そのキー（Neovim と同じ。表にはなく、エンジンの入口で引く前に読み替える
/// ので、回数・オペレータのあと・`.`・マクロでも、読み替えた先のキーと同じに動く）。`typing` は、文字を打つモード
/// （Insert・置換）か。
///
/// - 打つモード: `Ctrl-H` は Backspace、`Ctrl-J` `Ctrl-M` は Enter、`Ctrl-I` は Tab
/// - Normal・Visual（オペレータのあとも）: `Ctrl-H` は Backspace（`h`）、`Ctrl-J` `Ctrl-N` は下の矢印（`j`）、
///   `Ctrl-P` は上の矢印（`k`）、`Ctrl-M` は Enter（`+`）。`Ctrl-I` は別名でなく、表の行（ジャンプリスト）
///
/// Vim が受け取らなかった別名のキー（打つモードの Backspace・Enter など）は、ホストが読み替えた先のキーとして
/// エディタに当てる。アプリのショートカットと重なるキーをどちらが先に受けるかは、ホストが決める
#[must_use]
pub const fn control_alias(ch: char, typing: bool) -> Option<Key> {
    match (ch, typing) {
        ('h', _) => Some(Key::Backspace),
        ('m', _) | ('j', true) => Some(Key::Enter),
        ('i', true) => Some(Key::Tab),
        ('j' | 'n', false) => Some(Key::Down),
        ('p', false) => Some(Key::Up),
        _ => None,
    }
}

/// タブを選ぶキーの頼み: `{N}gt` `{N}]B` `{N}[B` `{N}Ctrl-^` は N 番目のタブ、回数なしの `gt` は次のタブ、
/// `{N}gT` `{N}[b` は N 個前のタブ、`{N}]b` は N 個先のタブ（端で反対へ回る）、回数なしの `]B` は最後のタブ、
/// `[B` は最初のタブ、`Ctrl-^` は前に選んでいたタブ
#[must_use]
pub fn tab_requests(tab: TabMove, count: Option<usize>) -> Vec<TabRequest> {
    let times = count.unwrap_or(1);
    match (tab, count) {
        (
            TabMove::Neighbor(Direction::Forward) | TabMove::End(_) | TabMove::Alternate,
            Some(number),
        ) => {
            vec![TabRequest::Go(number.saturating_sub(1))]
        }
        (TabMove::Alternate, None) => vec![TabRequest::Alternate],
        (TabMove::Neighbor(Direction::Forward), None) => vec![TabRequest::Next],
        (TabMove::Neighbor(Direction::Backward) | TabMove::Cycle(Direction::Backward), _) => {
            vec![TabRequest::Previous; times]
        }
        (TabMove::Cycle(Direction::Forward), _) => vec![TabRequest::Next; times],
        (TabMove::End(Direction::Forward), None) => vec![TabRequest::Last],
        (TabMove::End(Direction::Backward), None) => vec![TabRequest::Go(0)],
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::{Key, Modifier};
    use crate::vim::Settings;
    use crate::vim::guide::tests::{TEXTS, accepts};
    use crate::vim::harness::Harness;

    /// 行を試す前の下ごしらえ。覚えがないと何もしないキーが動くように、`f`（`;` `,`）・置換（`&`）・検索（`n` `N`）を
    /// 1 回ずつして元の位置（印 `z`）へ戻り、数を打ってその上にカーソルを置き（`Ctrl-A` `Ctrl-X`）、消して戻す
    /// （`u` と `Ctrl-R` の履歴）
    const SETUP: &str = "mzfx:s/e/E/<CR>/e<CR>`zi7<Esc>xu";

    fn lead_keys(lead: Option<Lead>) -> &'static str {
        match lead {
            None => "",
            Some(Lead::G) => "g",
            Some(Lead::Z) => "Z",
            Some(Lead::Scroll) => "z",
            Some(Lead::Bracket(Direction::Forward)) => "]",
            Some(Lead::Bracket(Direction::Backward)) => "[",
            Some(Lead::Leader) => unreachable!("<Leader> のあとの行は表にない"),
        }
    }

    const fn press(chord: VimKey) -> (Key, Modifier) {
        match chord {
            VimKey::Char(ch) => (Key::Char(ch), Modifier::None),
            VimKey::Control(ch) => (Key::Char(ch), Modifier::Control),
        }
    }

    fn accepted_somewhere(prefix: &str, chord: VimKey) -> bool {
        TEXTS.iter().any(|text| accepts(text, prefix, press(chord)))
    }

    /// 同じ前置きとキーで、効く場所が重なる 2 行がない（重なると、後ろの行はどこでも引かれない）
    #[test]
    fn rows_do_not_overlap() {
        for (index, first) in VIM.iter().enumerate() {
            for second in &VIM[index + 1..] {
                let same_key = first.lead == second.lead && first.chord == second.chord;
                assert!(
                    !(same_key && first.places.overlaps(second.places)),
                    "{first:?} と {second:?}"
                );
            }
        }
    }

    /// どの行も、効く場所で打てばエンジンが受け付ける。場所に入るキーは、Normal は無し、Visual は `vh`（両端を
    /// 違えて、直前の選択（右へ 1 文字）とも違える。`o` `gv` が動くように）、オペレータのあとは `d`
    /// （オペレータの行は、同じオペレータを重ねたとき（`dd` `gugu`）だけ効くので、そのオペレータ）
    #[test]
    fn every_row_works_where_it_is_placed() {
        let mut not_working = Vec::new();
        for binding in VIM {
            let operator = match binding.bound {
                Bound::Operator(operator) => operator,
                _ => Operator::Delete,
            };
            let places = [
                (Place::Normal, ""),
                (Place::Visual, "vh"),
                (Place::AfterOperator(operator), operator.key()),
            ];
            for (place, keys) in places {
                let prefix = format!("{keys}{}", lead_keys(binding.lead));
                if binding.places.contains(place)
                    && !accepted_somewhere(&format!("{SETUP}{prefix}"), binding.chord)
                {
                    not_working.push((prefix, binding.chord));
                }
            }
        }
        assert_eq!(
            not_working,
            [],
            "効かない行（場所に入るキーと、その行のキー）"
        );
    }

    /// 表にない最初のキー（ASCII の 1 文字）は、受け付けない。例外は表に載せないと決めたものだけ:
    /// 回数の数字・`.`（繰り返し）・矩形の Visual だけのキー（`I` `A`）・同じオペレータを重ねるキー（`guu`）
    #[test]
    fn keys_not_in_the_table_do_nothing() {
        let cases = [
            (Place::Normal, "", ".123456789"),
            (Place::Visual, "vh", "123456789"),
            (Place::Visual, "<C-v>h", "123456789AI"),
            (Place::AfterOperator(Operator::Delete), "d", "123456789"),
            (
                Place::AfterOperator(Operator::Lowercase),
                "gu",
                "123456789u",
            ),
        ];
        for (place, keys, outside) in cases {
            let prefix = format!("{SETUP}{keys}");
            let accepted: String = (' '..='~')
                .map(VimKey::Char)
                .filter(|&chord| lookup(VIM, None, chord, place).is_none())
                .filter(|&chord| accepted_somewhere(&prefix, chord))
                .filter_map(|chord| match chord {
                    VimKey::Char(ch) => Some(ch),
                    VimKey::Control(_) => None,
                })
                .collect();
            assert_eq!(accepted, outside, "{keys:?} のあと");
        }
    }

    /// 表は差し替えられる: `h` `l` と `j` `k` を入れ替えた表を渡すと、`h` で右へ動き、キーガイドも入れ替わる
    #[test]
    fn the_table_can_be_swapped() {
        let swap = |ch: char| match ch {
            'h' => 'l',
            'l' => 'h',
            'j' => 'k',
            'k' => 'j',
            other => other,
        };
        let swapped: Vec<Binding> = VIM
            .iter()
            .map(|binding| match binding.chord {
                VimKey::Char(ch) => Binding {
                    chord: VimKey::Char(swap(ch)),
                    ..*binding
                },
                VimKey::Control(_) => *binding,
            })
            .collect();
        let settings = Settings {
            bindings: Box::leak(swapped.into_boxed_slice()),
            ..Settings::default()
        };
        let mut harness = Harness::with_settings("a|bc\nd", settings);
        harness.keys("h");
        assert_eq!(harness.marked(), "ab|c\nd");
        let hints = harness.vim.key_guide(&harness.text);
        assert_eq!(hints, None);
        harness.keys("g");
        let entries = harness
            .vim
            .key_guide(&harness.text)
            .map_or_else(Vec::new, |hints| hints.entries);
        let keys: Vec<(&str, &str)> = entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .filter(|(_, description)| description.contains("display row"))
            .collect();
        assert_eq!(
            keys,
            [("k", "Down one display row"), ("j", "Up one display row")]
        );
    }

    /// どの行にも説明（割り当て先から引く）があり、Neovim と同じでない行には理由がある（空でない）
    #[test]
    fn every_row_has_a_description_and_rows_unlike_neovim_have_a_reason() {
        for binding in VIM {
            assert!(!describe(binding.bound).trim().is_empty(), "{binding:?}");
            let reason = binding.origin.reason();
            assert!(
                reason.is_none_or(|reason| !reason.trim().is_empty()),
                "{binding:?}"
            );
        }
    }

    /// Vim が取る Ctrl のキーは、表に Ctrl の行がある 14 文字（やり直す・矩形選択・スクロール・数を足す / 引く・
    /// 前にいたタブ・ジャンプリスト・置いたカーソルを消す）
    #[test]
    fn control_keys_taken_are_the_fourteen_vim_uses() {
        let taken: String = (' '..='~').filter(|&ch| binds_ctrl(VIM, ch)).collect();
        assert_eq!(taken, "^abdefiloruvxy");
    }

    const OPERATORS: [Operator; 12] = [
        Operator::Delete,
        Operator::Yank,
        Operator::Change,
        Operator::Indent,
        Operator::Outdent,
        Operator::Lowercase,
        Operator::Uppercase,
        Operator::ToggleCase,
        Operator::Rot13,
        Operator::Format,
        Operator::FormatKeepCursor,
        Operator::Comment,
    ];

    /// オペレータの書き方（[`Operator::key`]。打ちかけのキーの表示に使う）を表で引くと、元のオペレータに戻る
    /// （`g` で始まるものは `g` のあとのキーで）
    #[test]
    fn operator_keys_match_the_table() {
        for operator in OPERATORS {
            let key = operator.key();
            let (lead, rest) = match key.strip_prefix('g') {
                Some(rest) => (Some(Lead::G), rest),
                None => (None, key),
            };
            let ch = rest.chars().next().unwrap();
            let bound = lookup(VIM, lead, VimKey::Char(ch), Place::Normal);
            assert_eq!(bound, Some(Bound::Operator(operator)), "{key}");
            // `g` で始まるものだけ（`gw` のほか）、`guu` の 2 つ目のキーを持つ
            let doubled = key.starts_with('g') && key != "gw";
            assert_eq!(operator.line_key().is_some(), doubled, "{key}");
        }
    }

    /// `f` `F` `t` `T` の書き方（[`CharFind::key`]）を表で引くと、同じ `CharFind` に戻る。逆向きは 2 回で元に戻る
    #[test]
    fn find_keys_match_the_table_and_reverse() {
        for direction in [Direction::Forward, Direction::Backward] {
            for stop in [CharFindStop::On, CharFindStop::Before] {
                let find = CharFind { direction, stop };
                let key = find.key();
                let bound = lookup(VIM, None, VimKey::Char(key), Place::Normal);
                assert_eq!(bound, Some(Bound::Char(CharCommand::Find(find))), "{key}");
                assert_eq!(find.reversed().reversed(), find);
                assert_ne!(find.reversed().key(), key);
                assert_eq!(find.reversed().stop, find.stop);
            }
        }
    }

    /// コマンドラインの印（[`CommandLineKind::symbol`]）を表で引くと、そのコマンドラインを開く
    #[test]
    fn prompt_symbols_match_the_table() {
        for prompt in [
            CommandLineKind::SearchForward,
            CommandLineKind::SearchBackward,
            CommandLineKind::Ex,
        ] {
            let bound = lookup(VIM, None, VimKey::Char(prompt.symbol()), Place::Normal);
            assert_eq!(bound, Some(Bound::Command(KeyCommand::CommandLine(prompt))));
        }
    }

    /// `<Leader>` のあとのコマンドを呼ぶキーの名前は、前置きにするキーと 1 文字を空白で区切る。
    /// 割り当てていないコマンドと、`<Leader>` を使わない設定では `None`
    #[test]
    fn leader_keys_name_the_leader_key_and_the_next_key() {
        let leader = Leader {
            key: Some(VimKey::Char(' ')),
            commands: vec![LeaderCommand {
                key: '?',
                command: CommandId::ToggleKeyGuide,
                label: "Key Guide",
            }],
        };
        assert_eq!(
            leader.keys_for(CommandId::ToggleKeyGuide).as_deref(),
            Some("Space ?")
        );
        assert_eq!(leader.keys_for(CommandId::ShowKeys), None);
        let comma = Leader {
            key: Some(VimKey::Char(',')),
            ..leader.clone()
        };
        assert_eq!(
            comma.keys_for(CommandId::ToggleKeyGuide).as_deref(),
            Some(", ?")
        );
        let none = Leader {
            key: None,
            ..leader
        };
        assert_eq!(none.keys_for(CommandId::ToggleKeyGuide), None);
    }
}
