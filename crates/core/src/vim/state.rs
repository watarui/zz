//! Vim の状態（[`Vim`]）と、状態を読むだけの関数。
//!
//! 状態を書き換えるのは `machine` だけ（コマンドを当てた値を当てる所）。ここの関数は、どれも `&self` で読む。

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use super::command::{
    Command, CommandKind, CommandLineKind, Count, InsertAt, RegisterName, VisualKind,
};
use super::insert::display_width;
use super::keymap::{Bound, Keymap, Place};
use super::mark::{JumpList, Mark, Marks};
use super::motion::Mover;
use super::parse::{CommandMode, Context, Pending, Recording};
use super::register::{Register, Registers};
use super::renumber::{OnRemoved, Renumbering};
use super::search::Pattern;
use super::step::Queued;
use super::text::block::Block;
use super::text::{CursorEnd, DisplayColumn, VimText};
use crate::config::{ClipboardSync, EscapeSequence, TabWidth};
use crate::key::{Key, KeyInput, Millis, Modifier, VimKey};
use crate::mode::ModeKind;
use crate::pattern::{CaseSensitivity, Direction, PatternKind};
use crate::text::{RopeText, Selection, Selections};
use crate::transform::lists::Lists;
use crate::user_text::UserText;

/// Vim の設定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// 割り当ての表と `<Leader>`
    pub keymap: Keymap,
    /// `>` `<` でずらす幅
    pub shift_width: TabWidth,
    /// タブの見た目の幅（`j` `k` で保つ列・矩形の列を数える）
    pub tab_width: TabWidth,
    /// 名前のないレジスタと OS のクリップボードのつなぎ方
    pub clipboard: ClipboardSync,
    /// `gc` の印（`//` など）。言語が決まっていなければ `None`
    pub line_comment: Option<String>,
    /// `"%` で貼るファイルの名前
    pub file_name: Option<String>,
    /// 打つモードの Tab で入れるもの
    pub tab_input: TabInput,
    /// 打つモードの Enter・Tab・Shift-Tab と `o` `O` で、Markdown のリストの項目を続けるか（言語で決まる）
    pub lists: Lists,
    /// 打つモードから抜ける 2 文字（`jk`）。空なら使わない（Neovim と同じ）
    pub escape_sequences: Vec<EscapeSequence>,
}

/// 打つモードの Tab で入れるもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabInput {
    /// 次の字下げの幅の倍数の列まで空白（Neovim の 'expandtab' 'smarttab'）
    Spaces,
    /// タブの文字
    Tab,
}

impl Settings {
    /// `ch` が、打つモードから抜ける 2 文字（`jk`）の 1 文字目か
    pub(super) fn starts_escape(&self, ch: char) -> bool {
        self.escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch)
    }

    /// `first` `second` が、打つモードから抜ける 2 文字か
    pub(super) fn escapes(&self, first: char, second: char) -> bool {
        self.escape_sequences
            .iter()
            .any(|sequence| sequence.first() == first && sequence.second() == second)
    }

    /// 見た目の列 `column` で打った Tab で入れるもの（次の字下げの幅の倍数の列まで空白か、タブの文字）
    pub(super) fn tab_text(&self, column: usize) -> String {
        match self.tab_input {
            TabInput::Spaces => {
                let width = self.shift_width.get();
                " ".repeat(width - column % width)
            }
            TabInput::Tab => "\t".to_string(),
        }
    }

    /// 上の行の字下げ `indent` から、改行した新しい行に入れる字下げ。Tab で空白を入れるなら、同じ幅の空白にする
    /// （Neovim の 'expandtab' と同じ）
    pub(super) fn auto_indent(&self, indent: String) -> String {
        match self.tab_input {
            TabInput::Spaces if indent.contains('\t') => {
                " ".repeat(display_width(&indent, self.tab_width))
            }
            TabInput::Spaces | TabInput::Tab => indent,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keymap: Keymap::default(),
            shift_width: TabWidth::DEFAULT,
            tab_width: TabWidth::DEFAULT,
            clipboard: ClipboardSync::Never,
            line_comment: None,
            file_name: None,
            tab_input: TabInput::Spaces,
            lists: Lists::Off,
            escape_sequences: Vec::new(),
        }
    }
}

/// Visual モードの、動かない側の端と種類（動く側の端は [`Vim::cursor`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Visual {
    pub kind: VisualKind,
    pub anchor: usize,
}

/// モード
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Mode {
    Normal,
    Visual(Visual),
    /// Insert と Replace
    Typing(Typing),
    /// `/` `?` `:` を打っている。カーソルは開いたときのまま（Visual から開いたなら動く側の端）
    CommandLine(CommandLine),
}

/// 開いているコマンドライン
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CommandLine {
    /// `/` `?`
    Search {
        /// 開いたコマンド（向き・回数・待っているオペレータも込み）。確定で読み、`.` のために覚える
        opened: Command,
        text: String,
        /// パターンの読み方（検索バーのボタンで変わる）
        reading: SearchReading,
        /// Visual から開いたなら、その選択（閉じたら戻る）
        visual: Option<Visual>,
        /// 打っている途中の検索で見つけた範囲（選択として見せる）
        found: Option<Range<usize>>,
    },
    /// `:`
    Ex {
        text: String,
        /// 開いたときの回数（`3:` は `.,.+2` を入れて開いた）
        count: Option<Count>,
        /// Visual から開いたなら、その選択（確定でも取り消しでも Normal に戻り、選択の始まりに置く）
        visual: Option<Visual>,
    },
}

impl CommandLine {
    /// コマンドラインの種類
    pub(super) const fn kind(&self) -> CommandLineKind {
        match self {
            Self::Search { opened, .. } => match opened.kind {
                CommandKind::CommandLine(CommandLineKind::SearchBackward, _) => {
                    CommandLineKind::SearchBackward
                }
                _ => CommandLineKind::SearchForward,
            },
            Self::Ex { .. } => CommandLineKind::Ex,
        }
    }

    /// 打った文字列
    pub(super) fn text(&self) -> &str {
        match self {
            Self::Search { text, .. } | Self::Ex { text, .. } => text,
        }
    }
}

/// 検索のパターンの読み方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchReading {
    pub syntax: Syntax,
    pub case: CaseRule,
}

impl SearchReading {
    /// Vim の読み方: 正規表現として読み、大文字小文字は `ignorecase` と `smartcase` で決める
    pub const VIM: Self = Self {
        syntax: Syntax::Regex,
        case: CaseRule::Options,
    };

    /// 決めた読み方（検索バーのボタン）
    #[must_use]
    pub const fn fixed(kind: PatternKind, case: CaseSensitivity) -> Self {
        Self {
            syntax: match kind {
                PatternKind::Regex => Syntax::Regex,
                PatternKind::Literal => Syntax::Literal,
            },
            case: CaseRule::Fixed(case),
        }
    }

    /// `pattern` を探すときの、パターンの種類と大文字小文字の区別。`options` は `ignorecase` と `smartcase`
    #[must_use]
    pub fn resolve(self, pattern: &str, options: CaseOptions) -> (PatternKind, CaseSensitivity) {
        let kind = match self.syntax {
            Syntax::Regex => PatternKind::Regex,
            Syntax::Literal => PatternKind::Literal,
        };
        (kind, options.sensitivity(self.case, pattern))
    }
}

impl Default for SearchReading {
    fn default() -> Self {
        Self::VIM
    }
}

/// パターンの書き方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// 正規表現（`regex` crate の書き方）
    Regex,
    /// 文字どおり
    Literal,
}

/// 大文字小文字を区別するかの決め方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseRule {
    /// `ignorecase` と `smartcase` で決める（`/` `?`）
    Options,
    /// `ignorecase` だけで決める（`*` `#`。Vim と同じく `smartcase` を使わない）
    IgnoreCase,
    /// 決めた区別（検索バーのボタン）
    Fixed(CaseSensitivity),
}

/// 検索の大文字小文字の設定（`:set ic` `:set scs`。既定はどちらも入）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseOptions {
    pub ignore_case: bool,
    pub smart_case: bool,
}

impl Default for CaseOptions {
    fn default() -> Self {
        Self {
            ignore_case: true,
            smart_case: true,
        }
    }
}

impl CaseOptions {
    /// `pattern` を `rule` で読むときの大文字小文字の区別。`smartcase` は、パターンに大文字があれば区別する
    pub(super) fn sensitivity(self, rule: CaseRule, pattern: &str) -> CaseSensitivity {
        let smart = match rule {
            CaseRule::Fixed(case) => return case,
            CaseRule::Options => self.smart_case,
            CaseRule::IgnoreCase => false,
        };
        if self.ignore_case && !(smart && pattern.chars().any(char::is_uppercase)) {
            CaseSensitivity::Insensitive
        } else {
            CaseSensitivity::Sensitive
        }
    }
}

/// 直前の検索（`n` `N` `gn` と強調が読む）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LastSearch {
    pub pattern: Pattern,
    pub direction: Direction,
    pub offset: SearchOffset,
    pub highlight: Highlight,
}

/// 直前の置換（`&` `:&` `:&&` で繰り返す。行の範囲は持たない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Substitution {
    /// 置換フラグの `i` `I` も込みで読んだパターン（`:&` は、フラグを引き継がずに読み直す）
    pub pattern: Pattern,
    /// 置換文字列（Vim の書き方のまま。`&` `\1` `\u` `\r` などは当てるときに読む。`~` はただの文字）
    pub replacement: UserText,
    pub occurrences: Occurrences,
}

/// 1 行の中で置き換える数
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occurrences {
    First,
    /// `g`
    All,
}

/// 検索のオフセット（`/foo/e+1`。Vim の `:help search-offset`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct SearchOffset {
    pub from: OffsetFrom,
    /// 文字数（`from` が `Line` なら行数）。負なら前へ
    pub amount: isize,
}

/// オフセットを数え始める所
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum OffsetFrom {
    /// 一致の頭（`s` `b` と、オフセットなし）
    #[default]
    Start,
    /// 一致の最後の文字（`e`）
    End,
    /// 一致の行（`+1` `-2`。行単位）
    Line,
}

/// 検索の強調を出すか（`:noh` と `Ctrl-L` で消し、次の検索で出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Highlight {
    Shown,
    Hidden,
}

/// 打つモードの様子。主のカーソルは [`Vim::cursor`]。組み立てるのは `Step::typing` だけ
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Typing {
    pub kind: TypingKind,
    /// 入ったコマンド（`3i` `cw` `o`。回数もここ）。抜けるときに直前の変更として覚える。入力を区切ったあと（矢印・
    /// 外の変更・`Ctrl-O`）は `None` で、そのあと打ったものを `i`（か `R`）として覚え、何も打たずに抜けたら直前の
    /// 変更を書き換えない（`ix<C-o>l<Esc>` の `.` は `ix` を繰り返す。Neovim と同じ）
    pub command: Option<Command>,
    /// 主のカーソルの入力の始まり。`".` と、`Ctrl-W` `Ctrl-U` が 1 度止まる所
    pub start: usize,
    /// 主のカーソルの前の、まだ何も打っていない空白（自動の字下げと、矩形の `A` で埋めた空白）の頭
    pub blank: Option<usize>,
    /// ほかのカーソル（矩形の `I` `A` `c` と、外から足されたカーソル）
    pub others: Vec<Caret>,
    /// 次のキーの読み方
    pub awaiting: Awaiting,
}

/// 打つモードのカーソル 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Caret {
    pub at: usize,
    /// 入力の始まり
    pub start: usize,
    /// まだ何も打っていない空白の頭（[`Typing::blank`]）
    pub blank: Option<usize>,
}

/// 打つモードの種類
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TypingKind {
    Insert,
    /// 上書きした元の文字（BS で戻す。古いものから）。Replace は主のカーソルだけ
    Replace(Vec<Replaced>),
}

impl TypingKind {
    /// 入力を区切ったあとで、入り直したことにするコマンド（`i` か `R`）
    pub(super) const fn restart(&self) -> Command {
        Command {
            count: None,
            register: None,
            kind: match self {
                Self::Insert => CommandKind::Insert(InsertAt::Cursor),
                Self::Replace(_) => CommandKind::ReplaceMode,
            },
        }
    }

    /// 入力を区切ったあと・入り直したときの種類（Replace は、上書きした元の文字を忘れる）
    pub(super) const fn fresh(&self) -> Self {
        match self {
            Self::Insert => Self::Insert,
            Self::Replace(_) => Self::Replace(Vec::new()),
        }
    }
}

/// Replace で打った 1 つ分
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Replaced {
    /// この文字を上書きした
    Over(String),
    /// 行末と改行で、このバイト数を足した
    Added(usize),
}

/// 打つモードで、次のキーをどう読むか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Awaiting {
    Nothing,
    /// 抜ける 2 文字（`jk`）の 1 文字目を打った（文字と時刻）
    Escape(char, Millis),
    /// `Ctrl-R` のあとのキー（レジスタの名前か、`Ctrl-R` `Ctrl-O` `Ctrl-P`）
    Register,
    /// `Ctrl-R Ctrl-R`（`Ctrl-O` `Ctrl-P` も）のあとのレジスタの名前
    RegisterName,
}

/// `Ctrl-O` のコマンドを終えたら、打つモードに入り直すか
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Resume {
    No,
    /// `Ctrl-O` で抜けた（打つモードの間に外で選択を作ったときも）
    After {
        /// 入り直す種類（Replace は、上書きした元の文字を忘れて入り直す）
        kind: TypingKind,
        at: Rejoin,
    },
}

/// 入り直す所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rejoin {
    /// カーソルの所
    Cursor,
    /// この行の行末で `Ctrl-O` を打った（コマンドのあとも同じ行の最後の文字の上なら、行末に入り直す）
    LineEnd(usize),
}

/// 直前の変更（`.` で繰り返すもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LastChange {
    /// 回数とレジスタも込み。`.` は parse を通さずにこれを当てる
    pub command: Command,
    /// Visual で当てたコマンドなら、選択を作り直すもの（[`Memory::reselect`]）
    pub visual: Option<Arc<[Queued]>>,
    /// 打つモードに入るコマンドなら、打つモードで打ったキー（Esc は入れない）
    pub keys: Vec<KeyInput>,
}

/// 最後に抜けた Visual の選択（`gv` と `'<` `'>`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LastVisual {
    pub kind: VisualKind,
    pub anchor: Mark,
    pub head: Mark,
    /// 抜けたときの保ちたい列（矩形を `$` で行末まで選んでいたら行末）
    pub column: Option<DisplayColumn>,
}

/// 選択の大きさ（回数付きの `v` `V` `Ctrl-V` が、これに回数を掛けて選ぶ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SelectionSize {
    pub kind: VisualKind,
    /// 行の数
    pub lines: usize,
    pub right: SizeRight,
}

/// [`SelectionSize`] の右の端（見た目の列で数える）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SizeRight {
    /// 始まりからの幅（1 行の文字単位の選択と矩形）
    Width(usize),
    /// 最後の行のこの列まで（何行かの文字単位の選択）
    Column(usize),
    /// 行末まで（`$` で選んだ）
    LineEnd,
}

/// コマンドをまたいで覚えること
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Memory {
    pub registers: Registers,
    pub marks: Marks,
    pub jumps: JumpList,
    /// `;` `,` で繰り返す、最後の `f` `F` `t` `T` と文字
    pub last_find: Option<(super::command::CharFind, char)>,
    pub last_visual: Option<LastVisual>,
    /// 最後にオペレータを当てた選択の大きさ
    pub last_size: Option<SelectionSize>,
    pub last_change: Option<LastChange>,
    /// マクロ（レジスタとは別に持つ）
    pub macros: BTreeMap<char, Vec<KeyInput>>,
    /// `@@` で流す、最後に流したマクロ
    pub last_macro: Option<char>,
    /// 記録しているマクロの名前と、ここまでのキー
    pub recording: Option<(char, Vec<KeyInput>)>,
    /// 今の打つモードで打ったキー（入るときと、入力を区切ったときに空にする）
    pub typing_keys: Vec<KeyInput>,
    /// `".`: 最後に入れた文字列
    pub last_inserted: String,
    /// `gi` で入る所（最後に打つモードを抜けた所）
    pub last_insert: Option<Mark>,
    /// 今の Visual の選択を作り直すもの（Visual に入ってから当てたコマンドと、確定した `/` `?` で打ったキー。Vim の
    /// 外で作った選択と `gv` で戻した選択は、大きさで作り直すコマンド）。Visual で当てたコマンドの `.` が、これで
    /// 選び直す
    pub reselect: Vec<Queued>,
    pub last_search: Option<LastSearch>,
    pub last_substitution: Option<Substitution>,
    /// `":` と `@:`: 最後に確定した Ex コマンド
    pub last_ex: Option<UserText>,
    /// `ignorecase` と `smartcase`
    pub case: CaseOptions,
}

impl Memory {
    /// 編集に合わせて印を動かす（`'a`〜`'z`・`''`・ジャンプリスト・`'<` `'>`・`gi` の位置）
    pub(super) fn renumber(&mut self, renumbering: &Renumbering) {
        self.marks.renumber(renumbering);
        self.jumps.renumber(renumbering);
        if let Some(last) = &mut self.last_visual {
            for mark in [&mut last.anchor, &mut last.head] {
                if let Some(moved) = renumbering.mark(*mark, OnRemoved::Kept) {
                    *mark = moved;
                }
            }
        }
        self.last_insert = self
            .last_insert
            .and_then(|mark| renumbering.mark(mark, OnRemoved::Dropped));
    }
}

/// Vim の状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vim {
    pub(super) settings: Settings,
    pub(super) mode: Mode,
    /// 打ちかけのキー（コマンドを打ち終えるまで）
    pub(super) pending: Pending,
    /// Normal のカーソル。Visual なら動く側の端
    pub(super) cursor: usize,
    /// 上下に動くときに保つ列（Neovim の `curswant`）。`None` ならカーソルの列
    pub(super) column: Option<DisplayColumn>,
    pub(super) memory: Memory,
    /// `Ctrl-O` のコマンドを終えたら、打つモードに入り直すか
    pub(super) resume: Resume,
}

impl Vim {
    /// Normal モードで、テキストの頭にカーソルを置いて始める
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            mode: Mode::Normal,
            pending: Pending::default(),
            cursor: 0,
            column: None,
            memory: Memory::default(),
            resume: Resume::No,
        }
    }

    /// 外から見たモード
    #[must_use]
    pub const fn mode(&self) -> ModeKind {
        match &self.mode {
            Mode::Normal => ModeKind::Normal,
            Mode::Visual(visual) => match visual.kind {
                VisualKind::Char => ModeKind::Visual,
                VisualKind::Line => ModeKind::VisualLine,
                VisualKind::Block => ModeKind::VisualBlock,
            },
            Mode::Typing(Typing {
                kind: TypingKind::Insert,
                ..
            }) => ModeKind::Insert,
            Mode::Typing(Typing {
                kind: TypingKind::Replace(_),
                ..
            }) => ModeKind::Replace,
            Mode::CommandLine(_) => ModeKind::CommandLine,
        }
    }

    /// 開いているコマンドラインの種類と、打った文字列（開いていなければ `None`）
    #[must_use]
    pub fn command_line_text(&self) -> Option<(CommandLineKind, &str)> {
        match &self.mode {
            Mode::CommandLine(line) => Some((line.kind(), line.text())),
            _ => None,
        }
    }

    /// 打ちかけのキー
    #[must_use]
    pub const fn pending(&self) -> Pending {
        self.pending
    }

    /// 今の設定
    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    /// 検索の大文字小文字の設定（`:set ic` `:set scs` で変わる）
    #[must_use]
    pub const fn case_options(&self) -> CaseOptions {
        self.memory.case
    }

    /// 記録しているマクロの名前（記録していなければ `None`）
    #[must_use]
    pub fn recording_macro(&self) -> Option<char> {
        self.memory.recording.as_ref().map(|(name, _)| *name)
    }

    /// ステータスバーに出す打ちかけのキー。打つモードの `Ctrl-O` のあとなら、頭に `(insert)` を付ける
    #[must_use]
    pub fn pending_keys(&self) -> String {
        let keys = self.pending.typed();
        if self.paused() {
            format!("(insert) {keys}").trim_end().to_string()
        } else {
            keys
        }
    }

    /// 次に `input` を受けると、Normal モードで前置きなしに（回数は付けてよい）打ったジャンプリストをたどるキー
    /// （`Ctrl-O` `Ctrl-I`）になるなら、その向き（呼ぶ側が、動いたかをログに書く）
    #[must_use]
    pub fn jump_key(&self, input: KeyInput) -> Option<Direction> {
        let (Key::Char(ch), Modifier::Control) = (input.key, input.modifier) else {
            return None;
        };
        let plain = self.pending.typed().chars().all(|ch| ch.is_ascii_digit());
        if self.mode() != ModeKind::Normal || !plain {
            return None;
        }
        let keymap = &self.settings.keymap;
        match keymap.lookup(None, VimKey::Control(ch), Place::Normal) {
            Some(Bound::Command(CommandKind::Jump(direction))) => Some(direction),
            _ => None,
        }
    }

    /// キーを読む関数とキーガイドに渡す、今の様子
    pub(super) const fn context(&self) -> Context<'_> {
        Context {
            keymap: &self.settings.keymap,
            mode: self.command_mode(),
            recording: if self.memory.recording.is_some() {
                Recording::Running
            } else {
                Recording::Stopped
            },
        }
    }

    /// `Ctrl-O` のあとで、コマンドを終えたら打つモードに入り直すか
    pub(super) const fn paused(&self) -> bool {
        !matches!(self.resume, Resume::No)
    }

    /// レジスタの中身（`name` は `"` のあとの 1 文字）
    #[must_use]
    pub fn register(&self, name: char) -> Option<&Register> {
        self.memory.registers.get(Some(RegisterName::parse(name)?))
    }

    /// 並べて見せるレジスタの名前と中身（`:reg` の順。読むだけのレジスタ `.` `:` `%` `/` は、空なら除いて最後に）
    pub(super) fn listed_registers(&self) -> impl Iterator<Item = (char, &str)> {
        let stored = ['"', '0']
            .into_iter()
            .chain('1'..='9')
            .chain('a'..='z')
            .chain(['-', '+'])
            .filter_map(|key| Some((key, self.register(key)?.text.as_str())));
        let memory = &self.memory;
        let last_search = memory.last_search.as_ref();
        let read_only = [
            ('.', Some(memory.last_inserted.as_str())),
            (':', memory.last_ex.as_ref().map(UserText::as_str)),
            ('%', self.settings.file_name.as_deref()),
            ('/', last_search.map(|last| last.pattern.source())),
        ]
        .into_iter()
        .filter_map(|(key, text)| Some((key, text?)))
        .filter(|(_, text)| !text.is_empty());
        stored.chain(read_only)
    }

    /// 並べて見せる印（`:marks` の順。`'` と `a`〜`z`）
    pub(super) fn listed_marks(&self) -> impl Iterator<Item = (char, Mark)> {
        let marks = &self.memory.marks;
        let letters = ('a'..='z').filter_map(|letter| Some((letter, marks.letter(letter)?)));
        marks
            .context()
            .map(|mark| ('\'', mark))
            .into_iter()
            .chain(letters)
    }

    /// コマンドを打つモード（打つモードのキーは parse を通らないので、Normal と同じ）
    pub(super) const fn command_mode(&self) -> CommandMode {
        match &self.mode {
            Mode::Normal | Mode::Typing(_) | Mode::CommandLine(_) => CommandMode::Normal,
            Mode::Visual(visual) => CommandMode::Visual(visual.kind),
        }
    }

    /// Visual モードなら、その両端の片方と種類
    pub(super) const fn visual(&self) -> Option<Visual> {
        match &self.mode {
            Mode::Visual(visual) => Some(*visual),
            Mode::Normal | Mode::Typing(_) | Mode::CommandLine(_) => None,
        }
    }

    /// モーションで動かすカーソル（Normal のカーソルか Visual の動く側の端）
    pub(super) const fn mover(&self) -> Mover {
        match &self.mode {
            Mode::Normal | Mode::Typing(_) | Mode::CommandLine(_) => Mover::Normal,
            Mode::Visual(_) => Mover::Visual,
        }
    }

    /// 行末でカーソルをどこまで置けるか
    pub(super) const fn cursor_end(&self) -> CursorEnd {
        self.mover().end()
    }

    /// 上下に動くときに保つ列（覚えていなければカーソルの列。タブの上なら、Normal ではタブの最後の列、Visual の
    /// 選択の頭ではタブの最初の列。Neovim と同じ）
    pub(super) fn kept_column(&self, text: &VimText<'_, RopeText>) -> DisplayColumn {
        let tab_width = self.settings.tab_width;
        self.column.unwrap_or_else(|| {
            DisplayColumn::At(match self.visual() {
                Some(visual) if self.cursor < visual.anchor => {
                    text.display_column(self.cursor, tab_width)
                }
                _ => text.cursor_display_column(self.cursor, tab_width),
            })
        })
    }

    /// Visual モードを抜けるときに覚える選択（Visual でなければ `None`）
    pub(super) fn left_visual(&self, text: &VimText<'_, RopeText>) -> Option<LastVisual> {
        let Mode::Visual(visual) = &self.mode else {
            return None;
        };
        Some(LastVisual {
            kind: visual.kind,
            anchor: Mark::at(text, visual.anchor),
            head: Mark::at(text, self.cursor),
            column: self.column,
        })
    }

    /// Vim の位置から作った選択: Normal はカーソル、文字の Visual は両端の文字を含む範囲、行の Visual は両端の
    /// 行の全部（最後の行の改行まで）、矩形は行ごとの範囲（主の選択は動く側の端の行）。コマンドラインは、打って
    /// いる途中の検索で見つけた範囲（なければカーソル）
    pub(super) fn selections(&self, text: &RopeText) -> Selections {
        let text = VimText::new(text);
        let visual = match &self.mode {
            Mode::CommandLine(CommandLine::Search {
                found: Some(found), ..
            }) => return Selections::single(Selection::new(found.start, found.end)),
            Mode::Normal | Mode::CommandLine(_) => return Selections::cursor(self.cursor),
            Mode::Typing(typing) => {
                let carets = typing.carets(self.cursor);
                let cursors = carets.iter().map(|caret| Selection::cursor(caret.at));
                return Selections::new(cursors.collect(), 0)
                    .unwrap_or_else(|| Selections::cursor(self.cursor));
            }
            Mode::Visual(visual) => *visual,
        };
        let (anchor, head) = (visual.anchor, self.cursor);
        match visual.kind {
            VisualKind::Char => {
                let selection = if head >= anchor {
                    Selection::new(anchor, text.next(head))
                } else {
                    Selection::new(text.next(anchor), head)
                };
                Selections::single(selection)
            }
            VisualKind::Line => {
                let (first, last) = (text.line(anchor), text.line(head));
                let selection = if last >= first {
                    Selection::new(
                        text.line_range(first).start,
                        text.line_range_with_newline(last).end,
                    )
                } else {
                    Selection::new(
                        text.line_range_with_newline(first).end,
                        text.line_range(last).start,
                    )
                };
                Selections::single(selection)
            }
            VisualKind::Block => {
                let block = self.block(&text, anchor, head);
                let primary = text.line(head).saturating_sub(block.first());
                let selections = block
                    .ranges(&text, self.settings.tab_width)
                    .into_iter()
                    .map(|range| Selection::new(range.start, range.end))
                    .collect();
                Selections::new(selections, primary)
                    .unwrap_or_else(|| Selections::cursor(self.cursor))
            }
        }
    }

    /// 矩形の Visual の形（両端の行と見た目の列。`$` で選んだら行末まで）
    pub(super) fn block(&self, text: &VimText<'_, RopeText>, anchor: usize, head: usize) -> Block {
        let block = Block::of(text, anchor, head, self.settings.tab_width);
        if self.column == Some(DisplayColumn::End) {
            block.to_line_end()
        } else {
            block
        }
    }
}

impl Typing {
    /// 全部のカーソル（主のカーソル `cursor` が先）
    pub(super) fn carets(&self, cursor: usize) -> Vec<Caret> {
        let primary = Caret {
            at: cursor,
            start: self.start,
            blank: self.blank,
        };
        std::iter::once(primary)
            .chain(self.others.iter().copied())
            .collect()
    }
}

impl Default for Vim {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}
