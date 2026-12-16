//! キーの割り当て: どのキーで何をするかを、1 つの表（[`Binding`] の並び。既定は [`VIM`]）で持つ。
//!
//! 表にするのは「キー → 割り当て先」だけで、Vim の文法（回数・レジスタ・同じオペレータを重ねる形・Esc）は
//! キーを読む関数（[`super::parse::parse`]）に置く。1 文字待ちのあとの文字（レジスタ・印・マクロの名前）は、
//! 名前の型の `parse` が読む。テキストオブジェクトの中身のキーは [`OBJECTS`] に置き、キーを読む関数と
//! キーガイドの両方が読む。
//!
//! 行は「前置き（[`Lead`]）・キー（[`VimKey`]）・効く場所（[`Places`]）・割り当て先（[`Bound`]）・キーガイドに
//! 出すか（[`GuideListing`]）」の 5 つ。同じ前置きとキーでも、場所が違えば別の行にできる（Normal の `x` は
//! 1 文字消し、Visual の `x` は選択を消す）。引くのは前から線形に（行は 150 ほどで、キー 1 回に 1 回しか引かない）。
//!
//! 「何をするキーか」の説明は行に書かず、割り当て先から引く（[`describe()`]）。
//!
//! `<Leader>`（[`Leader`]）は設定から作るので表に入れず、[`Keymap`] の `leader` で渡す。

use crate::command::CommandId;
use crate::key::VimKey;
use crate::pattern::Direction::{self, Backward, Forward};

use super::command::{
    BlockEdge, BlockReach, CharFind, CharFindStop, CommandKind, CommandLineKind, Increment,
    InsertAt, Joining, MarkJump, Motion, ObjectKind, Operation, Operator, PageSize, Pair, Put,
    PutCursor, PutSide, Quote, Scope, ScreenLine, ScreenPosition, Scroll, Sequence, Sign, SwapEnds,
    TabMove, Target, VisualKind, Way, WordKind, WordMatch,
};

mod describe;

pub use describe::describe;

/// キーを読む関数が読む割り当て: 表と `<Leader>`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    pub bindings: &'static [Binding],
    pub leader: Leader,
}

impl Default for Keymap {
    /// 既定の表（[`VIM`]）で、`<Leader>` を使わない
    fn default() -> Self {
        Self {
            bindings: VIM,
            leader: Leader::default(),
        }
    }
}

impl Keymap {
    /// 前置き・キー・場所が合う最初の行の割り当て先
    #[must_use]
    pub fn lookup(&self, lead: Option<Lead>, key: VimKey, place: Place) -> Option<Bound> {
        self.bindings
            .iter()
            .find(|binding| {
                binding.lead == lead && binding.key == key && binding.places.contains(place)
            })
            .map(|binding| binding.bound)
    }

    /// Ctrl と `ch` を Vim が取るか（表に Ctrl の行があるか。場所と前置きは見ない）。取らないキーは
    /// アプリのショートカットに任せる
    #[must_use]
    pub fn binds_ctrl(&self, ch: char) -> bool {
        self.bindings
            .iter()
            .any(|binding| binding.key == VimKey::Control(ch))
    }

    /// キーガイドに出す行: 前置き `lead` のあとで、`place` で効く行（表の順）
    pub fn listed(&self, lead: Lead, place: Place) -> impl Iterator<Item = &Binding> {
        self.bindings.iter().filter(move |binding| {
            binding.listing == GuideListing::Listed
                && binding.lead == Some(lead)
                && binding.places.contains(place)
        })
    }
}

/// キーの割り当ての 1 行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// 前に打ってあるキー（`g` `Z` `z` `]` `[`）。`None` は最初のキー
    pub lead: Option<Lead>,
    pub key: VimKey,
    /// この行が効く場所
    pub places: Places,
    pub bound: Bound,
    /// 前置きのあとのキーガイドに出すか
    pub listing: GuideListing,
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

    /// 受け付けるが、前置きのあとのキーガイドには出さない
    #[must_use]
    pub const fn unlisted(self) -> Self {
        Self {
            listing: GuideListing::Unlisted,
            ..self
        }
    }
}

/// 文字のキーの行（前置きなし・キーガイドに出す）
#[must_use]
pub const fn key(ch: char, places: Places, bound: Bound) -> Binding {
    Binding {
        lead: None,
        key: VimKey::Char(ch),
        places,
        bound,
        listing: GuideListing::Listed,
    }
}

/// Ctrl と文字のキーの行（前置きなし・キーガイドに出す）
#[must_use]
pub const fn ctrl(ch: char, places: Places, bound: Bound) -> Binding {
    Binding {
        key: VimKey::Control(ch),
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
    /// `z`（`zt` `zz` `zb`）
    Scroll,
    /// `]`（Forward）`[`（Backward）
    Bracket(Direction),
    /// `<Leader>`（次の 1 文字でアプリのコマンドを呼ぶ。キーは設定で決まる）
    Leader,
}

impl Lead {
    /// 打ちかけのキーとして見せる書き方（`<Leader>` はキーによらず `<Leader>`）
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

/// 割り当ての表のキーの書き方（キーの一覧とキーガイドが出す）: 前置きとキーを続ける（`gg` `ZZ`）。
/// Ctrl は `Ctrl-R`、前置きのあとは `g Ctrl-A`、空白は `Space`（前置きのあとは `] Space`）
#[must_use]
pub fn key_name(lead: Option<Lead>, key: VimKey) -> String {
    let name = match key {
        VimKey::Char(' ') => "Space".to_string(),
        VimKey::Char(ch) => ch.to_string(),
        VimKey::Control(ch) => format!("Ctrl-{}", ch.to_ascii_uppercase()),
    };
    match (lead, key) {
        (None, _) => name,
        (Some(lead), VimKey::Control(_) | VimKey::Char(' ')) => format!("{} {name}", lead.key()),
        (Some(lead), VimKey::Char(_)) => format!("{}{name}", lead.key()),
    }
}

/// キーを打つ場所（受け付けるキーが違う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Normal,
    Visual(VisualKind),
    /// オペレータのあと（`d` を打ったあとなど）
    AfterOperator(Operator),
}

/// 行が効く場所の集まり
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Places(u8);

impl Places {
    pub const NORMAL: Self = Self(1);
    pub const VISUAL_CHAR: Self = Self(2);
    pub const VISUAL_LINE: Self = Self(4);
    pub const VISUAL_BLOCK: Self = Self(8);
    /// Visual の 3 つ
    pub const VISUAL: Self = Self(14);
    /// オペレータのあと
    pub const OPERATOR: Self = Self(16);
    pub const ALL: Self = Self(31);
    /// Normal と Visual（オペレータのあとでは効かない）
    pub const NO_OPERATOR: Self = Self(15);
    /// Visual とオペレータのあと（Normal では効かない）
    pub const NOT_NORMAL: Self = Self(30);
    /// Normal とオペレータのあと（Visual では効かない）
    pub const NOT_VISUAL: Self = Self(17);

    #[must_use]
    pub const fn contains(self, place: Place) -> bool {
        let bit = match place {
            Place::Normal => Self::NORMAL.0,
            Place::Visual(VisualKind::Char) => Self::VISUAL_CHAR.0,
            Place::Visual(VisualKind::Line) => Self::VISUAL_LINE.0,
            Place::Visual(VisualKind::Block) => Self::VISUAL_BLOCK.0,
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
    /// モーション。単独なら動き、オペレータのあとなら範囲になる
    Motion(Motion),
    /// オペレータを待つ。Visual なら選択に当てる
    Operator(Operator),
    /// 続きのキーを待つ（`g` `Z` `z` `]` `[`）
    Lead(Lead),
    /// 次の 1 文字を待つ
    Wait(CharCommand),
    /// テキストオブジェクトの中身を待つ（オペレータのあと・Visual の `i` `a`）
    Object(Scope),
    /// オペレータのあとの `v` `V` `Ctrl-V`: 次のモーション・テキストオブジェクトの範囲を文字・行・矩形にする
    Force(VisualKind),
    /// そのまま打ち終える
    Command(CommandKind),
}

/// 次の 1 文字を待つコマンド（`r` `f` `F` `t` `T` `m` `'` `` ` `` `q` `@` `"`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CharCommand {
    Replace,
    Find(CharFind),
    /// `m`
    SetMark,
    /// `'`（`Line`）と `` ` ``（`Exact`）
    JumpMark(MarkJump),
    /// `q`（マクロの記録を始める。記録中なら、待たずに記録を止める）
    Record,
    /// `@`
    Play,
    /// `"`（次のコマンドのレジスタを選ぶ）
    Register,
}

impl CharCommand {
    /// 打ちかけのキーとして見せる書き方
    #[must_use]
    pub const fn key(self) -> char {
        match self {
            Self::Replace => 'r',
            Self::Find(find) => match (find.direction, find.stop) {
                (Forward, CharFindStop::On) => 'f',
                (Backward, CharFindStop::On) => 'F',
                (Forward, CharFindStop::Before) => 't',
                (Backward, CharFindStop::Before) => 'T',
            },
            Self::SetMark => 'm',
            Self::JumpMark(MarkJump::Line) => '\'',
            Self::JumpMark(MarkJump::Exact) => '`',
            Self::Record => 'q',
            Self::Play => '@',
            Self::Register => '"',
        }
    }
}

/// `<Leader>`: 前置きにするキーと、そのあとの 1 文字で呼ぶアプリのコマンド。設定から作る。
///
/// 前置きにするキーは、Normal・Visual で前置きなしに打ったときだけ、表より先に `<Leader>` になる（Space なら
/// 表の「右へ」は Normal・Visual で効かなくなる）。オペレータのあと（`d<Space>`）と、ほかの前置きのあと
/// （`]<Space>`）は表のまま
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
    /// キーガイドに出す名前（英語）
    pub label: &'static str,
}

impl Leader {
    /// `<Leader>` のあとの `ch` で呼ぶコマンド
    #[must_use]
    pub fn command(&self, ch: char) -> Option<CommandId> {
        self.commands
            .iter()
            .find(|command| command.key == ch)
            .map(|command| command.command)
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
}

/// テキストオブジェクトの中身のキー（`i` `a` のあとの 1 文字）。キーを読む関数とキーガイドの両方が読む。
/// キーガイドは、続いた同じ説明の行を 1 行にまとめる（`( ) b`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectKey {
    pub key: char,
    pub kind: ObjectKind,
    /// キーガイドに出す説明（英語）
    pub description: &'static str,
}

const fn object(key: char, kind: ObjectKind, description: &'static str) -> ObjectKey {
    ObjectKey {
        key,
        kind,
        description,
    }
}

const QUOTED: &str = "Quoted string";
const PARENTHESES: &str = "Parentheses";
const SQUARE_BRACKETS: &str = "Square brackets";
const CURLY_BRACES: &str = "Curly braces";
const ANGLE_BRACKETS: &str = "Angle brackets";

/// テキストオブジェクトの中身のキー
pub const OBJECTS: &[ObjectKey] = &[
    object('w', ObjectKind::Word(WordKind::Word), "Word"),
    object(
        'W',
        ObjectKind::Word(WordKind::BigWord),
        "WORD (up to whitespace)",
    ),
    object('p', ObjectKind::Paragraph, "Paragraph"),
    object(
        'l',
        ObjectKind::Line,
        "Line (il: without the blanks at the ends, al: all lines)",
    ),
    object('"', ObjectKind::Quote(Quote::Double), QUOTED),
    object('\'', ObjectKind::Quote(Quote::Single), QUOTED),
    object('`', ObjectKind::Quote(Quote::Back), QUOTED),
    object('(', ObjectKind::Bracket(Pair::Paren), PARENTHESES),
    object(')', ObjectKind::Bracket(Pair::Paren), PARENTHESES),
    object('b', ObjectKind::Bracket(Pair::Paren), PARENTHESES),
    object('[', ObjectKind::Bracket(Pair::Square), SQUARE_BRACKETS),
    object(']', ObjectKind::Bracket(Pair::Square), SQUARE_BRACKETS),
    object('{', ObjectKind::Bracket(Pair::Brace), CURLY_BRACES),
    object('}', ObjectKind::Bracket(Pair::Brace), CURLY_BRACES),
    object('B', ObjectKind::Bracket(Pair::Brace), CURLY_BRACES),
    object('<', ObjectKind::Bracket(Pair::Angle), ANGLE_BRACKETS),
    object('>', ObjectKind::Bracket(Pair::Angle), ANGLE_BRACKETS),
    object('t', ObjectKind::Tag, "Tag"),
];

/// `i` `a` のあとの `ch` のテキストオブジェクトの中身
#[must_use]
pub fn object_kind(ch: char) -> Option<ObjectKind> {
    OBJECTS
        .iter()
        .find(|object| object.key == ch)
        .map(|object| object.kind)
}

const ALL: Places = Places::ALL;
const NORMAL: Places = Places::NORMAL;
const VISUAL: Places = Places::VISUAL;
const OPERATOR: Places = Places::OPERATOR;
const NO_OPERATOR: Places = Places::NO_OPERATOR;
const NOT_NORMAL: Places = Places::NOT_NORMAL;
const NOT_VISUAL: Places = Places::NOT_VISUAL;
/// 文字・行の Visual（矩形では効かない）
const NOT_BLOCK: Places = Places(Places::VISUAL_CHAR.0 | Places::VISUAL_LINE.0);
/// 矩形の Visual だけ
const BLOCK: Places = Places::VISUAL_BLOCK;

const fn motion(ch: char, motion: Motion) -> Binding {
    key(ch, ALL, Bound::Motion(motion))
}

const fn command(ch: char, places: Places, command: CommandKind) -> Binding {
    key(ch, places, Bound::Command(command))
}

const fn operator(ch: char, operator: Operator) -> Binding {
    key(ch, ALL, Bound::Operator(operator))
}

/// 次の 1 文字を待つキー
const fn waits(ch: char, places: Places, command: CharCommand) -> Binding {
    key(ch, places, Bound::Wait(command))
}

/// `f` `F` `t` `T`
const fn find(ch: char, direction: Direction, stop: CharFindStop) -> Binding {
    waits(ch, ALL, CharCommand::Find(CharFind { direction, stop }))
}

/// オペレータを決まった範囲に当てるキー（`x` `D`、Visual の `x`）
const fn operate(ch: char, places: Places, operator: Operator, target: Target) -> Binding {
    let operation = Operation {
        operator,
        target,
        forced: None,
    };
    command(ch, places, CommandKind::Operate(operation))
}

/// Normal で、カーソルから行末までにオペレータを当てるキー（`Y` `D` `C`）
const fn to_line_end(ch: char, operator: Operator) -> Binding {
    operate(ch, NORMAL, operator, Target::Motion(Motion::LineEnd))
}

/// Visual で、選んだ行の全体にオペレータを当てるキー（`X` `D` `Y` `C` `S` `R`）
const fn selected_lines(ch: char, operator: Operator, reach: BlockReach) -> Binding {
    operate(ch, VISUAL, operator, Target::SelectedLines(reach))
}

const fn command_line(ch: char, places: Places, kind: CommandLineKind) -> Binding {
    command(ch, places, CommandKind::CommandLine(kind, None))
}

const fn tab(ch: char, places: Places, tab: TabMove) -> Binding {
    command(ch, places, CommandKind::Tab(tab))
}

/// Normal・Visual の Ctrl のキー（オペレータのあとでは受け付けない）
const fn control(ch: char, command: CommandKind) -> Binding {
    ctrl(ch, NO_OPERATOR, Bound::Command(command))
}

/// Normal だけの Ctrl のキー
const fn normal_control(ch: char, command: CommandKind) -> Binding {
    ctrl(ch, NORMAL, Bound::Command(command))
}

const fn put(side: PutSide, cursor: PutCursor) -> CommandKind {
    CommandKind::Put(Put { side, cursor })
}

const fn increment(sign: Sign, sequence: Sequence) -> CommandKind {
    CommandKind::Increment(Increment { sign, sequence })
}

/// Visual の `g Ctrl-A` `g Ctrl-X`: 選んだ行ごとに増やしながら足す・引く（連番を作る）
const fn growing(ch: char, sign: Sign) -> Binding {
    ctrl(
        ch,
        VISUAL,
        Bound::Command(increment(sign, Sequence::Growing)),
    )
    .after(Lead::G)
}

const fn page(size: PageSize, direction: Direction) -> CommandKind {
    CommandKind::Scroll(Scroll::Page { size, direction })
}

const fn unclosed(pair: Pair, direction: Direction) -> Motion {
    Motion::Unclosed { pair, direction }
}

/// カーソルの単語を探すキー（`*` `#` `g*` `g#`）
const fn search_word(ch: char, places: Places, direction: Direction, word: WordMatch) -> Binding {
    key(
        ch,
        places,
        Bound::Motion(Motion::SearchWord { direction, word }),
    )
}

/// `z` のあとの `t` `z` `b`
const fn scroll_to(ch: char, position: ScreenPosition) -> Binding {
    let scroll = CommandKind::Scroll(Scroll::CursorTo(position));
    command(ch, NO_OPERATOR, scroll).after(Lead::Scroll)
}

const FORWARD: Lead = Lead::Bracket(Forward);
const BACKWARD: Lead = Lead::Bracket(Backward);

/// Vim の割り当て（Neovim の既定に合わせたもの）
pub const VIM: &[Binding] = &[
    // モーション
    motion('h', Motion::Left),
    motion('l', Motion::Right),
    // 行末で次の行へ移らない（`l` と同じ。Neovim は 'whichwrap' の既定で移る）
    motion(' ', Motion::Right),
    motion('k', Motion::Up),
    motion('j', Motion::Down),
    motion('w', Motion::WordForward(WordKind::Word)),
    motion('W', Motion::WordForward(WordKind::BigWord)),
    motion('b', Motion::WordBackward(WordKind::Word)),
    motion('B', Motion::WordBackward(WordKind::BigWord)),
    motion('e', Motion::WordEnd(WordKind::Word)),
    motion('E', Motion::WordEnd(WordKind::BigWord)),
    motion('0', Motion::LineStart),
    motion('^', Motion::FirstNonBlank),
    motion('$', Motion::LineEnd),
    motion('G', Motion::LastLine),
    motion('%', Motion::MatchingBracket),
    motion('H', Motion::ScreenLine(ScreenLine::Top)),
    motion('M', Motion::ScreenLine(ScreenLine::Middle)),
    motion('L', Motion::ScreenLine(ScreenLine::Bottom)),
    motion('}', Motion::Paragraph(Forward)),
    motion('{', Motion::Paragraph(Backward)),
    motion('+', Motion::LineFirstNonBlank(Forward)),
    motion('-', Motion::LineFirstNonBlank(Backward)),
    motion('_', Motion::CurrentLineFirstNonBlank),
    motion('|', Motion::Column),
    motion(';', Motion::RepeatFind(Way::Same)),
    motion(',', Motion::RepeatFind(Way::Reversed)),
    motion('n', Motion::SearchAgain(Way::Same)),
    motion('N', Motion::SearchAgain(Way::Reversed)),
    search_word('*', NOT_VISUAL, Forward, WordMatch::Whole),
    search_word('#', NOT_VISUAL, Backward, WordMatch::Whole),
    // 前置き（次のキーで意味が決まる）。オペレータのあとの `z`（`dzt`）も次のキーまで読み、打ちかけごと捨てる
    key('g', ALL, Bound::Lead(Lead::G)),
    key('z', ALL, Bound::Lead(Lead::Scroll)),
    key('Z', NORMAL, Bound::Lead(Lead::Z)),
    key(']', ALL, Bound::Lead(FORWARD)),
    key('[', ALL, Bound::Lead(BACKWARD)),
    // 次の 1 文字を待つ
    find('f', Forward, CharFindStop::On),
    find('F', Backward, CharFindStop::On),
    find('t', Forward, CharFindStop::Before),
    find('T', Backward, CharFindStop::Before),
    waits('\'', ALL, CharCommand::JumpMark(MarkJump::Line)),
    waits('`', ALL, CharCommand::JumpMark(MarkJump::Exact)),
    waits('r', NO_OPERATOR, CharCommand::Replace),
    waits('m', NO_OPERATOR, CharCommand::SetMark),
    waits('"', NO_OPERATOR, CharCommand::Register),
    waits('q', NO_OPERATOR, CharCommand::Record),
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
    key('i', NOT_NORMAL, Bound::Object(Scope::Inner)),
    key('a', NOT_NORMAL, Bound::Object(Scope::Around)),
    // オペレータのあとで範囲の形を決める（`dvj`）
    key('v', OPERATOR, Bound::Force(VisualKind::Char)),
    key('V', OPERATOR, Bound::Force(VisualKind::Line)),
    ctrl('v', OPERATOR, Bound::Force(VisualKind::Block)),
    // 入力に入る
    command('i', NORMAL, CommandKind::Insert(InsertAt::Cursor)),
    command('a', NORMAL, CommandKind::Insert(InsertAt::After)),
    command('I', NORMAL, CommandKind::Insert(InsertAt::FirstNonBlank)),
    command('A', NORMAL, CommandKind::Insert(InsertAt::LineEnd)),
    command('R', NORMAL, CommandKind::ReplaceMode),
    command('o', NORMAL, CommandKind::OpenLine(Forward)),
    command('O', NORMAL, CommandKind::OpenLine(Backward)),
    // Visual
    command('v', NO_OPERATOR, CommandKind::Visual(VisualKind::Char)),
    command('V', NO_OPERATOR, CommandKind::Visual(VisualKind::Line)),
    control('v', CommandKind::Visual(VisualKind::Block)),
    command('o', VISUAL, CommandKind::SwapEnds(SwapEnds::Opposite)),
    command('O', NOT_BLOCK, CommandKind::SwapEnds(SwapEnds::Opposite)),
    command('O', BLOCK, CommandKind::SwapEnds(SwapEnds::SameLine)),
    command('I', BLOCK, CommandKind::BlockInsert(BlockEdge::Left)),
    command('A', BLOCK, CommandKind::BlockInsert(BlockEdge::Right)),
    operate('x', VISUAL, Operator::Delete, Target::Selection),
    operate('s', VISUAL, Operator::Change, Target::Selection),
    selected_lines('X', Operator::Delete, BlockReach::AsIs),
    selected_lines('D', Operator::Delete, BlockReach::ToLineEnd),
    selected_lines('Y', Operator::Yank, BlockReach::AsIs),
    selected_lines('C', Operator::Change, BlockReach::ToLineEnd),
    selected_lines('S', Operator::Change, BlockReach::WholeLines),
    selected_lines('R', Operator::Change, BlockReach::WholeLines),
    command('*', VISUAL, CommandKind::SearchSelection(Forward)),
    command('#', VISUAL, CommandKind::SearchSelection(Backward)),
    // 編集
    operate('x', NORMAL, Operator::Delete, Target::Motion(Motion::Right)),
    operate('X', NORMAL, Operator::Delete, Target::Motion(Motion::Left)),
    operate('s', NORMAL, Operator::Change, Target::Motion(Motion::Right)),
    operate('S', NORMAL, Operator::Change, Target::Lines),
    // Neovim と同じく `y$`（Vim の `yy` ではない）
    to_line_end('Y', Operator::Yank),
    to_line_end('D', Operator::Delete),
    to_line_end('C', Operator::Change),
    command('~', NORMAL, CommandKind::ToggleCaseChar),
    command('J', NO_OPERATOR, CommandKind::Join(Joining::Spaced)),
    command('&', NORMAL, CommandKind::RepeatSubstitute),
    command('p', NO_OPERATOR, put(PutSide::After, PutCursor::OnText)),
    command('P', NO_OPERATOR, put(PutSide::Before, PutCursor::OnText)),
    command('.', NORMAL, CommandKind::Repeat),
    command('u', NORMAL, CommandKind::Undo),
    // コマンドライン（オペレータのあとの `/` `?` は、確定したら見つけた所までに当てる）
    command_line('/', ALL, CommandLineKind::SearchForward),
    command_line('?', ALL, CommandLineKind::SearchBackward),
    command_line(':', NO_OPERATOR, CommandLineKind::Ex),
    // Ctrl。`d` のあとの `Ctrl-R` もやり直す（Neovim はオペレータごと捨てる）
    ctrl('r', NOT_VISUAL, Bound::Command(CommandKind::Redo)),
    control('a', increment(Sign::Add, Sequence::Same)),
    control('x', increment(Sign::Subtract, Sequence::Same)),
    control('d', page(PageSize::Half, Forward)),
    control('u', page(PageSize::Half, Backward)),
    control('f', page(PageSize::Full, Forward)),
    control('b', page(PageSize::Full, Backward)),
    control('e', CommandKind::Scroll(Scroll::Lines(Forward))),
    control('y', CommandKind::Scroll(Scroll::Lines(Backward))),
    normal_control('^', CommandKind::Tab(TabMove::Alternate)),
    // ジャンプリスト（Visual とオペレータのあとでは、Neovim と同じく受け付けない）
    normal_control('o', CommandKind::Jump(Backward)),
    normal_control('i', CommandKind::Jump(Forward)),
    normal_control('l', CommandKind::NoHighlight),
    // `g` のあと。キーガイドは帯に収まる数（20）までなので、ほかのキーから思いつくものと、めったに使わない
    // ものは出さない
    motion('g', Motion::FirstLine).after(Lead::G),
    motion('e', Motion::WordEndBackward(WordKind::Word)).after(Lead::G),
    motion('E', Motion::WordEndBackward(WordKind::BigWord))
        .after(Lead::G)
        .unlisted(),
    motion('_', Motion::LastNonBlank).after(Lead::G).unlisted(),
    motion('j', Motion::ScreenRow(Forward)).after(Lead::G),
    motion('k', Motion::ScreenRow(Backward)).after(Lead::G),
    motion('0', Motion::ScreenRowStart).after(Lead::G),
    motion('$', Motion::ScreenRowEnd).after(Lead::G),
    motion('^', Motion::ScreenRowFirstNonBlank)
        .after(Lead::G)
        .unlisted(),
    motion('M', Motion::LineMiddle).after(Lead::G).unlisted(),
    search_word('*', ALL, Forward, WordMatch::Part).after(Lead::G),
    search_word('#', ALL, Backward, WordMatch::Part)
        .after(Lead::G)
        .unlisted(),
    command('J', NO_OPERATOR, CommandKind::Join(Joining::Raw)).after(Lead::G),
    command('v', NO_OPERATOR, CommandKind::Reselect).after(Lead::G),
    command('i', NORMAL, CommandKind::Insert(InsertAt::LastInsert)).after(Lead::G),
    command('I', NORMAL, CommandKind::Insert(InsertAt::LineStart))
        .after(Lead::G)
        .unlisted(),
    command('p', NO_OPERATOR, put(PutSide::After, PutCursor::PastText)).after(Lead::G),
    command('P', NO_OPERATOR, put(PutSide::Before, PutCursor::PastText))
        .after(Lead::G)
        .unlisted(),
    // Visual では選択をやめてからタブを移る
    tab('t', NO_OPERATOR, TabMove::Neighbor(Forward)).after(Lead::G),
    tab('T', NO_OPERATOR, TabMove::Neighbor(Backward)).after(Lead::G),
    // オペレータのあとは、その一致に当てる（`dgn`）
    command('n', ALL, CommandKind::SelectMatch(Forward)).after(Lead::G),
    command('N', ALL, CommandKind::SelectMatch(Backward))
        .after(Lead::G)
        .unlisted(),
    // カーソルの文字を調べる（Visual では選んだまま）
    command('a', NO_OPERATOR, CommandKind::CharacterCode)
        .after(Lead::G)
        .unlisted(),
    command('8', NO_OPERATOR, CommandKind::CharacterBytes)
        .after(Lead::G)
        .unlisted(),
    // Visual なら選択に当て、オペレータのあとで同じものなら行に当てる（`gugu`）
    operator('u', Operator::Lowercase).after(Lead::G),
    operator('U', Operator::Uppercase).after(Lead::G),
    operator('~', Operator::ToggleCase).after(Lead::G),
    operator('?', Operator::Rot13).after(Lead::G).unlisted(),
    // オペレータのあと（`dgc` `gcgc`）は、カーソルの行を含むコメントの行
    operator('c', Operator::Comment).after(Lead::G),
    growing('a', Sign::Add),
    growing('x', Sign::Subtract),
    // `Z` のあと
    command('Z', NORMAL, CommandKind::SaveAndClose).after(Lead::Z),
    command('Q', NORMAL, CommandKind::CloseWithoutSaving).after(Lead::Z),
    // `z` のあと
    scroll_to('t', ScreenPosition::Top),
    scroll_to('z', ScreenPosition::Center),
    scroll_to('b', ScreenPosition::Bottom),
    // `]` `[` のあと
    motion('c', Motion::DiffChange(Forward)).after(FORWARD),
    motion('c', Motion::DiffChange(Backward)).after(BACKWARD),
    motion(')', unclosed(Pair::Paren, Forward)).after(FORWARD),
    motion('}', unclosed(Pair::Brace, Forward)).after(FORWARD),
    motion('(', unclosed(Pair::Paren, Backward)).after(BACKWARD),
    motion('{', unclosed(Pair::Brace, Backward)).after(BACKWARD),
    tab('b', NORMAL, TabMove::Cycle(Forward)).after(FORWARD),
    tab('b', NORMAL, TabMove::Cycle(Backward)).after(BACKWARD),
    tab('B', NORMAL, TabMove::End(Forward)).after(FORWARD),
    tab('B', NORMAL, TabMove::End(Backward)).after(BACKWARD),
    command(' ', NORMAL, CommandKind::BlankLines(Forward)).after(FORWARD),
    command(' ', NORMAL, CommandKind::BlankLines(Backward)).after(BACKWARD),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 同じ前置きとキーで、効く場所が重なる 2 行がない（重なると、後ろの行はどこでも引かれない）
    #[test]
    fn rows_do_not_overlap() {
        for (index, first) in VIM.iter().enumerate() {
            for second in &VIM[index + 1..] {
                let same_key = first.lead == second.lead && first.key == second.key;
                assert!(
                    !(same_key && first.places.overlaps(second.places)),
                    "{first:?} と {second:?}"
                );
            }
        }
    }

    /// テキストオブジェクトの中身のキーは重ならない
    #[test]
    fn object_keys_do_not_overlap() {
        for (index, first) in OBJECTS.iter().enumerate() {
            assert!(
                OBJECTS[index + 1..]
                    .iter()
                    .all(|second| second.key != first.key),
                "{first:?}"
            );
        }
    }

    #[test]
    fn key_names_join_the_lead_and_the_key() {
        assert_eq!(key_name(Some(Lead::G), VimKey::Char('g')), "gg");
        assert_eq!(key_name(None, VimKey::Control('r')), "Ctrl-R");
        assert_eq!(key_name(Some(Lead::G), VimKey::Control('a')), "g Ctrl-A");
        assert_eq!(key_name(Some(FORWARD), VimKey::Char(' ')), "] Space");
    }
}
