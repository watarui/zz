//! Vim のコマンド: キーを読み終えた形（[`Command`]）。
//!
//! キーを読む関数（[`super::parse::parse`]）が作り、コマンドを当てる関数が当てる。テキストを見ずに決まるデータ
//! だけを持つ。回数は [`Command`] だけが持ち、モーションなどの中には持たない（`.` に回数を付けたときに
//! 入れ替えられるように）。

use std::num::NonZeroU32;

use crate::command::CommandId;
use crate::pattern::Direction;

/// 打ち終えたコマンド
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    /// 回数。打たなければ `None`（`G` は最終行、`3G` は 3 行目のように、打ったかどうかで意味が変わるものがある）
    pub count: Option<Count>,
    /// `"a` などで選んだレジスタ
    pub register: Option<RegisterName>,
    pub kind: CommandKind,
}

/// 回数（1〜99999）。オペレータ・レジスタの名前の前とあとに打った回数は掛ける（`2d3w` は 6、`2"a3yy` も 6）。
/// 上限で頭打ちにする
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Count(NonZeroU32);

/// 回数の上限（[`crate::key::MAX_COUNT`] と同じ）
const COUNT_LIMIT: u32 = 99_999;

impl Count {
    pub const ONE: Self = Self(NonZeroU32::MIN);
    pub const MAX: Self = match NonZeroU32::new(COUNT_LIMIT) {
        Some(limit) => Self(limit),
        None => Self::ONE,
    };

    /// 回数（0 なら `None`。上限で頭打ち）
    #[must_use]
    pub fn new(value: usize) -> Option<Self> {
        let value = u32::try_from(value).map_or(COUNT_LIMIT, |value| value.min(COUNT_LIMIT));
        NonZeroU32::new(value).map(Self)
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0.get() as usize
    }

    /// 打っている回数の後ろに数字を 1 つ足す（上限で頭打ち）。`0` だけの回数はない（`0` は行頭へのモーション）
    #[must_use]
    pub fn pushed(count: Option<Self>, digit: u32) -> Option<Self> {
        let value = count
            .map_or(0, |count| count.0.get())
            .saturating_mul(10)
            .saturating_add(digit)
            .min(COUNT_LIMIT);
        NonZeroU32::new(value).map(Self)
    }

    /// 2 つの回数を掛ける（打たなかった方は 1。どちらも打たなければ `None`）
    #[must_use]
    pub fn times(first: Option<Self>, second: Option<Self>) -> Option<Self> {
        match (first, second) {
            (None, count) | (count, None) => count,
            (Some(first), Some(second)) => {
                let value = first.0.saturating_mul(second.0);
                Some(Self(value.min(Self::MAX.0)))
            }
        }
    }
}

/// コマンドの種類。名前は「何をするか」で付け、キーの文字は持たない（割り当て直しても意味が変わらないように）。
/// Normal と Visual の両方で効くものは、当てるときにモードを見る
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    /// カーソルを動かす。Visual では選択の動く側の端を動かす
    Move(Motion),
    /// オペレータを範囲に当てる（`dw` `ci(` `yy` `x` `D`、Visual の `d`）
    Operate(Operation),
    /// Visual でテキストオブジェクトを選ぶ（`viw`）
    SelectObject(TextObject),
    /// 貼る（`p` `P` `gp` `gP`。Visual では選択に貼る）
    Put(Put),
    /// カーソルの文字を置き換える（`r`。Visual では選んだ文字の全部）。Enter は改行
    ReplaceChar(char),
    /// カーソルの文字の大文字・小文字を入れ替えて進む（Normal の `~`）
    ToggleCaseChar,
    /// 行をつなぐ（`J` `gJ`。Visual では選んだ行）
    Join(Joining),
    /// 数を足す・引く（`Ctrl-A` `Ctrl-X`。Visual の `g Ctrl-A` `g Ctrl-X` は行ごとに増やす）
    Increment(Increment),
    /// 直前の置換をこの行に繰り返す（`&`）
    RepeatSubstitute,
    /// カーソルの行の下（Forward）/ 上に、回数分の空の行を足す（`]<Space>` `[<Space>`）
    BlankLines(Direction),
    /// 入力に入る（`i` `a` `I` `A` `gI` `gi`）
    Insert(InsertAt),
    /// 矩形の左端の前 / 右端の後ろから、選んだ行のすべてに入力する（矩形の Visual の `I` `A`）
    BlockInsert(BlockEdge),
    /// 下（Forward）/ 上に行を開いて入力に入る（`o` `O`）
    OpenLine(Direction),
    /// 置換モードに入る（`R`）
    ReplaceMode,
    /// Visual に入る（`v` `V` `Ctrl-V`）。Visual では種類を変え、同じ種類なら抜ける
    Visual(VisualKind),
    /// 直前の選択を選び直す（`gv`）
    Reselect,
    /// 選択の端を入れ替える（Visual の `o` `O`）
    SwapEnds(SwapEnds),
    /// 直前の検索の一致を選ぶ（`gn` `gN`）
    SelectMatch(Direction),
    /// 選んだ文字列を探す（Visual の `*` `#`）
    SearchSelection(Direction),
    /// コマンドラインを開く（`/` `?` `:`）。オペレータのあとの `/` `?` は、確定したら見つけた所までに当てる
    CommandLine(CommandLineKind, Option<PendingOperator>),
    /// 直前の変更を繰り返す（`.`）
    Repeat,
    /// 元に戻す（`u`）
    Undo,
    /// やり直す（`Ctrl-R`）
    Redo,
    /// マクロの記録を始める（`q` と、記録先のレジスタ `a`〜`z`。大文字は後ろに足す）
    Record(RegisterName),
    /// マクロの記録を止める（記録中の `q`）
    StopRecording,
    /// マクロを再生する（`@`）
    Play(Replay),
    /// 印を付ける（`m`）
    SetMark(MarkName),
    /// ジャンプリストを回数分たどる（`Ctrl-O` は古い位置へ戻る Backward、`Ctrl-I` は新しい位置へ進む Forward）
    Jump(Direction),
    /// 表示をスクロールする
    Scroll(Scroll),
    /// 検索の強調を消す（`Ctrl-L`）
    NoHighlight,
    /// タブを選ぶ（`gt` `gT` `]b` `[b` `]B` `[B` `Ctrl-^`）
    Tab(TabMove),
    /// 保存していない変更があれば書いて、閉じる（`ZZ`）
    SaveAndClose,
    /// 書かずに閉じる（`ZQ`）
    CloseWithoutSaving,
    /// カーソルの文字の番号をステータスバーに出す（`ga`）
    CharacterCode,
    /// カーソルの文字の UTF-8 のバイトをステータスバーに出す（`g8`）
    CharacterBytes,
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとの 1 文字）
    App(CommandId),
}

/// オペレータを範囲に当てること
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operation {
    pub operator: Operator,
    pub target: Target,
    /// オペレータのあとの `v` `V` `Ctrl-V` で決めた範囲の形（`dvj`。Neovim の `motion_force`）
    pub forced: Option<VisualKind>,
}

/// 待っているオペレータ（`d` を打ったあと）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingOperator {
    pub operator: Operator,
    /// オペレータのあとの `v` `V` `Ctrl-V` で決めた範囲の形
    pub forced: Option<VisualKind>,
}

/// オペレータを当てる範囲
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// モーションで動く範囲（`dw`）
    Motion(Motion),
    /// テキストオブジェクト（`diw` `ca"`）
    Object(TextObject),
    /// 同じオペレータを重ねた形（`dd` `yy` `>>` `gUU` `gcc`）: カーソルの行から回数分の行
    Lines,
    /// カーソルの行を含む、続いたコメントの行（オペレータのあとの `gc`。`dgc` `gcgc`）
    Comments,
    /// 直前の検索の一致（`dgn`）
    Match(Direction),
    /// Visual の選択（Visual の `d` `x` `c` `s`）
    Selection,
    /// Visual で選んだ行の全体。矩形のときの範囲は [`BlockReach`]（Visual の `X` `D` `Y` `C` `S` `R`）
    SelectedLines(BlockReach),
}

/// 矩形の Visual で、大文字の `X` `D` `Y` `C` `S` `R` が当てる範囲（文字・行の Visual では、どれも行全体）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockReach {
    /// 矩形のまま（`X` `Y`）
    AsIs,
    /// 矩形の左端から行末まで（`D` `C`）
    ToLineEnd,
    /// 行全体（`S` `R`）
    WholeLines,
}

/// オペレータ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    Delete,
    Yank,
    Change,
    Indent,
    Outdent,
    Lowercase,
    Uppercase,
    ToggleCase,
    /// 英字を 13 文字ずらす（`g?`）
    Rot13,
    /// 行コメントを付け外す（`gc`）
    Comment,
}

impl Operator {
    /// 打ちかけのキーとして見せる書き方（既定の割り当てのキー）
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Delete => "d",
            Self::Yank => "y",
            Self::Change => "c",
            Self::Indent => ">",
            Self::Outdent => "<",
            Self::Lowercase => "gu",
            Self::Uppercase => "gU",
            Self::ToggleCase => "g~",
            Self::Rot13 => "g?",
            Self::Comment => "gc",
        }
    }

    /// 同じオペレータを重ねた形の 2 つ目のキー（`dd` の `d`、`guu` の `u`、`gcc` の `c`）。オペレータを待つ
    /// ときに、表を引く前に見る（`gugu` のように前置きごと重ねる形は、表の行で読む）
    #[must_use]
    pub const fn line_key(self) -> char {
        match self {
            Self::Delete => 'd',
            Self::Yank => 'y',
            Self::Change | Self::Comment => 'c',
            Self::Indent => '>',
            Self::Outdent => '<',
            Self::Lowercase => 'u',
            Self::Uppercase => 'U',
            Self::ToggleCase => '~',
            Self::Rot13 => '?',
        }
    }
}

/// Visual の種類（オペレータのあとの `v` `V` `Ctrl-V` で決める範囲の形にも使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisualKind {
    Char,
    Line,
    Block,
}

/// モーション
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// `gj` `gk`: 折り返した段（画面の見た目の行）で上下に動く
    ScreenRow(Direction),
    /// `w` `W`
    WordForward(WordKind),
    /// `b` `B`
    WordBackward(WordKind),
    /// `e` `E`
    WordEnd(WordKind),
    /// `ge` `gE`
    WordEndBackward(WordKind),
    /// `0`
    LineStart,
    /// `^`
    FirstNonBlank,
    /// `$`
    LineEnd,
    /// `gg`（回数があればその行）
    FirstLine,
    /// `G`（回数があればその行）
    LastLine,
    /// `f` `F` `t` `T` と、そのあとの 1 文字
    FindChar {
        find: CharFind,
        target: char,
    },
    /// 直前の `f` `F` `t` `T` を繰り返す（`;`。逆向きは `,`）
    RepeatFind(Way),
    /// `H` `M` `L`（回数があれば上・下から何行目か）
    ScreenLine(ScreenLine),
    /// `%`（回数があれば、テキストの何割の行か）
    MatchingBracket,
    /// `}` `{`
    Paragraph(Direction),
    /// `+` と Enter（下）、`-`（上）: 回数分の行の最初の空白でない文字
    LineFirstNonBlank(Direction),
    /// `_`: 回数 - 1 行下の最初の空白でない文字（`d_` は `dd`）
    CurrentLineFirstNonBlank,
    /// `g_`: 回数 - 1 行下の最後の空白でない文字
    LastNonBlank,
    /// `|`: 今の行の回数文字目
    Column,
    /// `'a`（`Line`）と `` `a ``（`Exact`）
    Mark {
        name: MarkName,
        jump: MarkJump,
    },
    /// `]c` `[c`: 回数分先 / 前の変更の始まり
    DiffChange(Direction),
    /// `g0`: カーソルのある段の頭
    ScreenRowStart,
    /// `g^`: カーソルのある段の最初の空白でない文字
    ScreenRowFirstNonBlank,
    /// `g$`: カーソルのある段の最後の文字
    ScreenRowEnd,
    /// `gM`: 行の見た目の幅の真ん中（回数があれば、その割合の列）
    LineMiddle,
    /// `[(` `[{`（Backward）`])` `]}`（Forward）: 回数分外側の、閉じていない括弧
    Unclosed {
        pair: Pair,
        direction: Direction,
    },
    /// 直前の検索を繰り返す（`n`。逆向きは `N`）
    SearchAgain(Way),
    /// カーソルの単語を探す（`*` `#` `g*` `g#`）
    SearchWord {
        direction: Direction,
        word: WordMatch,
    },
}

/// 単語の区切り方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordKind {
    /// 英数字と記号を別の単語にする（`w`）
    Word,
    /// 空白だけで区切る（`W`。Vim の WORD）
    BigWord,
}

/// 直前と同じ向きか、逆向きか（`;` と `,`、`n` と `N`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Way {
    Same,
    Reversed,
}

/// カーソルの単語の探し方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordMatch {
    /// 単語として（`*` `#`）
    Whole,
    /// 長い単語の一部も（`g*` `g#`）
    Part,
}

/// 画面に見えている行のどこへ行くか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenLine {
    /// `H`
    Top,
    /// `M`
    Middle,
    /// `L`
    Bottom,
}

/// `f` `F` `t` `T` の向きと止まる位置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CharFind {
    pub direction: Direction,
    pub stop: CharFindStop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CharFindStop {
    /// `f` `F`: 文字の上
    On,
    /// `t` `T`: 文字の手前
    Before,
}

/// 印へどう移るか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkJump {
    /// `'a`: その行の最初の空白でない文字
    Line,
    /// `` `a ``: 付けた位置そのもの
    Exact,
}

/// 印の名前
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkName {
    /// `a`〜`z`
    Letter(char),
    /// `'` と `` ` ``: 最後に飛ぶ前の位置
    Context,
    /// `<`（Start）と `>`（End）: 直前の選択の始まりと終わり。飛ぶだけで、付けられない
    LastSelection(SelectionEnd),
    /// `^`: 最後に打つモードを抜けた所（`gi` で入る所）。飛ぶだけで、付けられない
    LastInsert,
}

impl MarkName {
    /// 印の名前の文字を読む（Vim にもない名前は `None`）
    #[must_use]
    pub const fn parse(ch: char) -> Option<Self> {
        Some(match ch {
            'a'..='z' => Self::Letter(ch),
            '\'' | '`' => Self::Context,
            '<' => Self::LastSelection(SelectionEnd::Start),
            '>' => Self::LastSelection(SelectionEnd::End),
            '^' => Self::LastInsert,
            _ => return None,
        })
    }
}

/// 選択の始まりか終わりか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectionEnd {
    Start,
    End,
}

/// テキストオブジェクト
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextObject {
    pub kind: ObjectKind,
    pub scope: Scope,
}

/// テキストオブジェクトの中身
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Word(WordKind),
    Bracket(Pair),
    Quote(Quote),
    Paragraph,
    /// XML・HTML のタグ
    Tag,
    /// 行（`il` は両端の空白を除き、`al` は行の全体）
    Line,
}

impl ObjectKind {
    /// 選ぶ前の位置を `''` とジャンプリストに覚えるか（括弧・タグ。Neovim の `current_block` `current_tagblock`）
    #[must_use]
    pub const fn is_jump(self) -> bool {
        matches!(self, Self::Bracket(_) | Self::Tag)
    }
}

/// テキストオブジェクトの `i`（内側）と `a`（周りも含む）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Inner,
    Around,
}

/// 括弧の組
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pair {
    /// `(` `)`
    Paren,
    /// `[` `]`
    Square,
    /// `{` `}`
    Brace,
    /// `<` `>`
    Angle,
}

impl Pair {
    /// 開き括弧と閉じ括弧
    #[must_use]
    pub const fn chars(self) -> (char, char) {
        match self {
            Self::Paren => ('(', ')'),
            Self::Square => ('[', ']'),
            Self::Brace => ('{', '}'),
            Self::Angle => ('<', '>'),
        }
    }
}

/// 引用符
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Quote {
    /// `"`
    Double,
    /// `'`
    Single,
    /// `` ` ``
    Back,
}

impl Quote {
    /// 引用符の文字
    #[must_use]
    pub const fn char(self) -> char {
        match self {
            Self::Double => '"',
            Self::Single => '\'',
            Self::Back => '`',
        }
    }
}

/// 貼り方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Put {
    pub side: PutSide,
    pub cursor: PutCursor,
}

/// 貼る側（`p` は後ろ、`P` は前）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PutSide {
    After,
    Before,
}

/// 貼ったあとのカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PutCursor {
    /// 貼ったものの上（`p` `P`）
    OnText,
    /// 貼ったものの後ろ（`gp` `gP`）
    PastText,
}

/// 行のつなぎ方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Joining {
    /// 空白 1 つでつなぐ（`J`）
    Spaced,
    /// そのままつなぐ（`gJ`）
    Raw,
}

/// 数の足し方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Increment {
    pub sign: Sign,
    pub sequence: Sequence,
}

/// 数を足すか引くか（`Ctrl-A` `Ctrl-X`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sign {
    Add,
    Subtract,
}

/// 選んだ行ごとに足す数
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sequence {
    /// どの行も同じ数（`Ctrl-A`）
    Same,
    /// 行ごとに増やす（Visual の `g Ctrl-A`。連番を作る）
    Growing,
}

/// 入力をどこから始めるか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InsertAt {
    /// `i`
    Cursor,
    /// `a`
    After,
    /// `I`（字下げのあと）
    FirstNonBlank,
    /// `A`
    LineEnd,
    /// `gI`（行頭。字下げの前）
    LineStart,
    /// `gi`（最後に入力を終えた所）
    LastInsert,
}

/// 矩形の左端か右端か（矩形の Visual の `I` `A`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockEdge {
    Left,
    Right,
}

/// 選択の端の入れ替え方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwapEnds {
    /// 反対の端へ（`o`。文字・行の Visual の `O` も）
    Opposite,
    /// 同じ行のまま、左右の端を入れ替える（矩形の Visual の `O`）
    SameLine,
}

/// コマンドラインの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandLineKind {
    /// `/`
    SearchForward,
    /// `?`
    SearchBackward,
    /// `:`
    Ex,
}

impl CommandLineKind {
    /// 打った文字列の前に出す記号
    #[must_use]
    pub const fn symbol(self) -> char {
        match self {
            Self::SearchForward => '/',
            Self::SearchBackward => '?',
            Self::Ex => ':',
        }
    }
}

/// 再生するマクロ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Replay {
    /// `@a`〜`@z`
    Macro(char),
    /// `@@`: 最後に再生したマクロ
    Last,
    /// `@:`: 最後に確定した Ex コマンド
    Ex,
}

impl Replay {
    /// `@` のあとの文字を読む（再生できない名前は `None`）
    #[must_use]
    pub const fn parse(ch: char) -> Option<Self> {
        Some(match ch {
            'a'..='z' => Self::Macro(ch),
            '@' => Self::Last,
            ':' => Self::Ex,
            _ => return None,
        })
    }
}

/// 表示のスクロールの仕方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scroll {
    /// `Ctrl-D` `Ctrl-U`（半画面）と `Ctrl-F` `Ctrl-B`（1 画面）
    Page {
        size: PageSize,
        direction: Direction,
    },
    /// 表示を回数分の行だけスクロールする（`Ctrl-E` `Ctrl-Y`）
    Lines(Direction),
    /// カーソルの行を画面の上・真ん中・下へ（`zt` `zz` `zb`。回数があれば、その行へ動いてから）
    CursorTo(ScreenPosition),
}

/// 1 回にスクロールする量
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageSize {
    Half,
    Full,
}

/// カーソルの行を置く所
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenPosition {
    Top,
    Center,
    Bottom,
}

/// タブの選び方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabMove {
    /// 隣のタブ（`gt` `gT`）。`{N}gt` は N 番目のタブ、`{N}gT` は N 個前のタブ
    Neighbor(Direction),
    /// 回数分だけ隣へ。端では反対の端へ回る（`]b` `[b`）
    Cycle(Direction),
    /// 最後（Forward）/ 最初のタブ。回数があれば、その番号のタブ（`]B` `[B`）
    End(Direction),
    /// 前に選んでいたタブ。回数があれば、その番号のタブ（`Ctrl-^`）
    Alternate,
}

/// レジスタの名前（`"` のあとの 1 文字）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegisterName {
    /// `""`（名前のないレジスタ）
    Unnamed,
    /// `"a`〜`"z`
    Named(char),
    /// `"A`〜`"Z`: 小文字のレジスタの後ろに足す（読むときは小文字と同じ）。中身は小文字
    Append(char),
    /// `"0`: 最後に名前を付けずにヤンクしたもの
    Yanked,
    /// `"1`〜`"9`（中身は `'1'`〜`'9'`）: 消したもの（`"1` が新しい）
    Numbered(char),
    /// `"-`: 名前を付けずに 1 行の中から消したもの
    SmallDelete,
    /// `"_`: 何も覚えない
    BlackHole,
    /// `"+` `"*`: OS のクリップボード（zz は 1 つだけなので `*` も同じ）
    Clipboard,
    /// 読むだけのレジスタ（中身は名前の文字）: `".` `":` `"/` `"%`
    ReadOnly(char),
    /// Vim にはあるが zz が持たないレジスタ（`"#` `"=`）。使うと E354 を知らせる
    Unsupported(char),
}

impl RegisterName {
    /// レジスタの名前の文字を読む（Vim にもない名前は `None`）
    #[must_use]
    pub const fn parse(ch: char) -> Option<Self> {
        Some(match ch {
            '"' => Self::Unnamed,
            'a'..='z' => Self::Named(ch),
            'A'..='Z' => Self::Append(ch.to_ascii_lowercase()),
            '0' => Self::Yanked,
            '1'..='9' => Self::Numbered(ch),
            '-' => Self::SmallDelete,
            '_' => Self::BlackHole,
            '+' | '*' => Self::Clipboard,
            '.' | ':' | '/' | '%' => Self::ReadOnly(ch),
            '#' | '=' => Self::Unsupported(ch),
            _ => return None,
        })
    }

    /// 打つキー（[`Self::parse`] で同じ名前に戻る。`"*` は `"+`）
    #[must_use]
    pub const fn key(self) -> char {
        match self {
            Self::Unnamed => '"',
            Self::Named(letter) => letter,
            Self::Append(letter) => letter.to_ascii_uppercase(),
            Self::Yanked => '0',
            Self::Numbered(digit) => digit,
            Self::SmallDelete => '-',
            Self::BlackHole => '_',
            Self::Clipboard => '+',
            Self::ReadOnly(key) | Self::Unsupported(key) => key,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::MAX_COUNT;

    #[test]
    fn the_count_limit_is_the_one_keys_use() {
        assert_eq!(Count::MAX.get(), MAX_COUNT);
    }

    #[test]
    fn digits_push_onto_the_count_and_stop_at_the_limit() {
        let twelve = Count::pushed(Count::pushed(None, 1), 2);
        assert_eq!(twelve.map(Count::get), Some(12));
        let mut count = None;
        for _ in 0..12 {
            count = Count::pushed(count, 9);
        }
        assert_eq!(count, Some(Count::MAX));
        assert_eq!(Count::pushed(None, 0), None);
    }

    #[test]
    fn counts_multiply_and_stop_at_the_limit() {
        let two = Count::new(2);
        let three = Count::new(3);
        assert_eq!(Count::times(two, three).map(Count::get), Some(6));
        assert_eq!(Count::times(None, three), three);
        assert_eq!(Count::times(two, None), two);
        assert_eq!(Count::times(None, None), None);
        assert_eq!(
            Count::times(Some(Count::MAX), Some(Count::MAX)),
            Some(Count::MAX)
        );
    }

    #[test]
    fn register_names_read_back_from_their_keys() {
        for name in (' '..='~').filter_map(RegisterName::parse) {
            assert_eq!(RegisterName::parse(name.key()), Some(name));
        }
    }
}
