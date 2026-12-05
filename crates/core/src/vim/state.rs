//! Vim の状態
//!
//! 20 個近いフィールドを `Option` と `bool` で並べず、
//! - モードとモードごとの状態（Visual の両端、Insert の `jk` 待ち、コマンドラインの起点）を [`Mode`] の 1 つの enum に、
//! - 入力途中のキー（回数・オペレータ・`g` などの前置き）を [`Pending`] に、
//! - モードをまたいで覚えておくもの（レジスタ・直前の検索や変更）を [`Memory`] に
//!
//! 分け、ありえない組み合わせ（Visual でないのに両端がある、など）を作れないようにした。

use std::fmt;

use crate::config::{ClipboardSync, EscapeSequence, TabWidth};
use crate::search::Direction;

use super::command::Prompt;
use super::input::{KeyInput, Millis};
use super::text::{Column, DisplayColumn};

/// Vim の設定（設定ファイルとエディタの設定から作る）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Insert から Normal へ抜ける 2 文字（`jk` など）。空なら使わない
    pub escape_sequences: Vec<EscapeSequence>,
    /// 2 文字目を待つ時間（ミリ秒）
    pub escape_timeout_ms: u64,
    /// `>>` `<<` でずらす幅と `:retab` のタブの幅（`editor.tab_width`。`:set ts` で変わる）
    pub shift_width: TabWidth,
    /// レジスタと OS のクリップボードのつなぎ方
    pub clipboard: ClipboardSync,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            escape_sequences: vec![EscapeSequence::new('j', 'k'), EscapeSequence::new('k', 'j')],
            escape_timeout_ms: 200,
            shift_width: TabWidth::DEFAULT,
            clipboard: ClipboardSync::Always,
        }
    }
}

/// ステータスバーに出すモード
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeKind {
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
    Command,
}

impl ModeKind {
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Visual => "VISUAL",
            Self::VisualLine => "VISUAL LINE",
            Self::VisualBlock => "VISUAL BLOCK",
            Self::Command => "COMMAND",
        }
    }

    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Visual | Self::VisualLine | Self::VisualBlock)
    }
}

impl fmt::Display for ModeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// Visual モードの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisualKind {
    /// `v`
    Char,
    /// `V`
    Line,
    /// `Ctrl-v`
    Block,
}

/// Visual モードの選択。`anchor` は起点、`head` はカーソル側の端（どちらも文字の先頭）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Visual {
    pub kind: VisualKind,
    pub anchor: usize,
    pub head: usize,
}

impl Visual {
    pub fn lower(self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn upper(self) -> usize {
        self.anchor.max(self.head)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert(Insert),
    Visual(Visual),
    CommandLine(CommandLine),
}

impl Mode {
    pub fn kind(&self) -> ModeKind {
        match self {
            Self::Normal => ModeKind::Normal,
            Self::Insert(_) => ModeKind::Insert,
            Self::Visual(visual) => match visual.kind {
                VisualKind::Char => ModeKind::Visual,
                VisualKind::Line => ModeKind::VisualLine,
                VisualKind::Block => ModeKind::VisualBlock,
            },
            Self::CommandLine(_) => ModeKind::Command,
        }
    }

    pub fn visual(&self) -> Option<Visual> {
        match self {
            Self::Visual(visual) => Some(*visual),
            _ => None,
        }
    }
}

/// Insert モードの状態
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Insert {
    /// 脱出シーケンス（`jk`）の 1 文字目を入力した直後なら、その文字と時刻
    pub pending_escape: Option<(char, Millis)>,
    /// 抜けるときの後始末
    pub on_leave: OnLeave,
    /// 回数付きで入ったなら、抜けるときに入力した文字列を足す回数と場所
    pub repeat: Option<InsertRepeat>,
}

/// 回数付きの入力（`3ix<Esc>` `80i-<Esc>` `3ox<Esc>`）。抜けるときに、入力した文字列を残りの回数だけ足す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertRepeat {
    /// 入力を始めた位置
    pub start: usize,
    /// 足す回数（回数より 1 少ない）
    pub times: usize,
    pub place: RepeatPlace,
}

/// 回数付きの入力を足す場所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatPlace {
    /// 入力の後ろに続けて（`i` `a` `I` `A`）
    Inline,
    /// 下に同じ字下げの行を開いて 1 回ずつ（`o` `O`。何も打っていなければ空行）
    NewLines,
}

impl Insert {
    /// 文字を打った・カーソルを動かした。自動で入れた字下げは、もう消さない
    pub fn typed(&mut self) {
        if self.on_leave == OnLeave::StripAutoIndent {
            self.on_leave = OnLeave::Nothing;
        }
    }
}

/// Insert モードを抜けるときの後始末。どれか 1 つなので enum にする
/// （矩形の挿入は字下げを入れず、字下げを入れて始めた入力は矩形の挿入でない）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum OnLeave {
    #[default]
    Nothing,
    /// 字下げを自動で入れてから（`o` `O` `cc` `S`、Insert モードの Enter）、まだ何も打っていない。
    /// このまま抜けたら、その行の空白を消す（Vim の 'autoindent' と同じ。空の行に空白を残さない）
    StripAutoIndent,
    /// 矩形選択の `I` `A` `c` で入った。抜けるときに、入力した文字列をほかの行にも入れる
    ReplicateBlock(BlockInsert),
}

/// 矩形選択からの挿入
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockInsert {
    /// 最初の行で入力を始めた位置
    pub start: usize,
    /// 抜けたあとのカーソルの位置。`I` `A` は矩形の左上へ戻る（Vim と同じ）。`c` は `None`（打った文字の上）
    pub leave_at: Option<usize>,
    /// 入力を複製する行（最初の行は含まない。両端を含む）
    pub first_line: usize,
    pub last_line: usize,
    pub column: Column,
    /// 列に届かない短い行の扱い
    pub short_lines: ShortLines,
}

/// 矩形の列に届かない短い行の扱い
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortLines {
    /// 飛ばす（`I` `c`）
    Skip,
    /// 空白で埋める（`A`）
    Pad,
}

/// コマンドライン（`/` `?` `:`）を開いている間の状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    pub prompt: Prompt,
    pub text: String,
    /// 開く前のカーソル位置（取り消したときに戻す・インクリメンタル検索の起点）
    pub origin: usize,
    /// Visual モードから開いたなら、その選択（閉じたら戻る）
    pub visual: Option<Visual>,
    /// オペレータのあとの `/` `?` なら、そのオペレータ。確定したら見つけた所までに当てる（`d/foo`）
    pub operator: Option<Operator>,
}

/// オペレータ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    Delete,
    Yank,
    Change,
    /// `>`
    Indent,
    /// `<`
    Outdent,
    /// `gu`
    Lowercase,
    /// `gU`
    Uppercase,
    /// `g~`
    ToggleCase,
}

impl Operator {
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
        }
    }

    pub const fn from_key(ch: char) -> Option<Self> {
        match ch {
            'd' => Some(Self::Delete),
            'y' => Some(Self::Yank),
            'c' => Some(Self::Change),
            '>' => Some(Self::Indent),
            '<' => Some(Self::Outdent),
            _ => None,
        }
    }

    /// `g` のあとのキー（`gu` `gU` `g~`）
    pub const fn from_g_key(ch: char) -> Option<Self> {
        match ch {
            'u' => Some(Self::Lowercase),
            'U' => Some(Self::Uppercase),
            '~' => Some(Self::ToggleCase),
            _ => None,
        }
    }

    /// 大文字・小文字を変えるなら、そのキー（`guu` の 2 つ目の `u` など）
    pub const fn case_key(self) -> Option<char> {
        match self {
            Self::Lowercase => Some('u'),
            Self::Uppercase => Some('U'),
            Self::ToggleCase => Some('~'),
            _ => None,
        }
    }

    pub fn convert_case(self, text: &str) -> String {
        match self {
            Self::Lowercase => text.to_lowercase(),
            Self::Uppercase => text.to_uppercase(),
            _ => toggle_case(text),
        }
    }
}

/// 大文字と小文字を入れ替える
pub fn toggle_case(text: &str) -> String {
    text.chars()
        .flat_map(|ch| -> Box<dyn Iterator<Item = char>> {
            if ch.is_uppercase() {
                Box::new(ch.to_lowercase())
            } else {
                Box::new(ch.to_uppercase())
            }
        })
        .collect()
}

/// テキストオブジェクトの `i`（内側）と `a`（周りも含む）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Inner,
    Around,
}

/// 次の 1 文字を待つコマンド（`r` `f` `F` `t` `T`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CharCommand {
    Replace,
    Find(Find),
    /// `m`
    SetMark,
    /// `'`（`Line`）と `` ` ``（`Exact`）
    JumpMark(MarkJump),
    /// `q`（マクロの記録を始める）
    Record,
    /// `@`（マクロを再生する）
    Play,
}

/// 印へどう移るか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkJump {
    /// `'a`: その行の最初の空白でない文字
    Line,
    /// `` `a ``: 付けた位置そのもの
    Exact,
}

/// `m` で付けた位置。行と、行頭からのバイト数で持つ（編集で行がずれても追いかけない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub line: usize,
    pub column: usize,
}

/// 検索で大文字小文字をどう扱うか（Vim の `ignorecase` と `smartcase`。既定は両方 ON）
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

/// `f` `F` `t` `T` の向きと止まる位置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Find {
    pub direction: Direction,
    pub stop: FindStop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FindStop {
    /// `f` `F`: 文字の上
    On,
    /// `t` `T`: 文字の手前
    Before,
}

impl Find {
    pub const fn key(self) -> char {
        match (self.direction, self.stop) {
            (Direction::Forward, FindStop::On) => 'f',
            (Direction::Backward, FindStop::On) => 'F',
            (Direction::Forward, FindStop::Before) => 't',
            (Direction::Backward, FindStop::Before) => 'T',
        }
    }

    pub const fn from_key(ch: char) -> Option<Self> {
        let (direction, stop) = match ch {
            'f' => (Direction::Forward, FindStop::On),
            'F' => (Direction::Backward, FindStop::On),
            't' => (Direction::Forward, FindStop::Before),
            'T' => (Direction::Backward, FindStop::Before),
            _ => return None,
        };
        Some(Self { direction, stop })
    }

    pub const fn reversed(self) -> Self {
        Self {
            direction: match self.direction {
                Direction::Forward => Direction::Backward,
                Direction::Backward => Direction::Forward,
            },
            stop: self.stop,
        }
    }
}

/// 回数・オペレータのあとで、次のキーの意味を変える前置き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prefix {
    /// `g`
    G,
    /// `Z`（`ZZ` `ZQ`）
    Z,
    /// オペレータや Visual モードのあとの `i` / `a`
    TextObject(Scope),
    /// `r` `f` などのあとで、次の 1 文字を待つ
    Char(CharCommand),
    /// `]`（次へ）`[`（前へ）のあとで、次のキーを待つ（`]c` `[c`）
    Bracket(Direction),
}

/// 入力途中のキー（`2d3` `dg` `di` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pending {
    pub count: Option<usize>,
    /// オペレータと、その前に入力した回数
    pub operator: Option<(Operator, Option<usize>)>,
    pub prefix: Option<Prefix>,
}

impl Pending {
    pub fn is_idle(&self) -> bool {
        *self == Self::default()
    }

    /// ステータスバーに出す入力途中のキー（例: `2d`）
    pub fn describe(&self) -> String {
        let mut result = String::new();
        if let Some((operator, count)) = self.operator {
            result.extend(count.map(|count| count.to_string()));
            result.push_str(operator.key());
        }
        result.extend(self.count.map(|count| count.to_string()));
        match self.prefix {
            Some(Prefix::G) => result.push('g'),
            Some(Prefix::Z) => result.push('Z'),
            Some(Prefix::TextObject(Scope::Inner)) => result.push('i'),
            Some(Prefix::TextObject(Scope::Around)) => result.push('a'),
            Some(Prefix::Char(CharCommand::Replace)) => result.push('r'),
            Some(Prefix::Char(CharCommand::Find(find))) => result.push(find.key()),
            Some(Prefix::Char(CharCommand::SetMark)) => result.push('m'),
            Some(Prefix::Char(CharCommand::JumpMark(MarkJump::Line))) => result.push('\''),
            Some(Prefix::Char(CharCommand::JumpMark(MarkJump::Exact))) => result.push('`'),
            Some(Prefix::Char(CharCommand::Record)) => result.push('q'),
            Some(Prefix::Char(CharCommand::Play)) => result.push('@'),
            Some(Prefix::Bracket(Direction::Forward)) => result.push(']'),
            Some(Prefix::Bracket(Direction::Backward)) => result.push('['),
            None => {}
        }
        result
    }
}

/// ヤンク・削除したテキストの形
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegisterKind {
    Charwise,
    /// 行単位（末尾に改行を含む）
    Linewise,
    /// 矩形（行ごとの文字列を改行でつないで持つ）
    Blockwise,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub kind: RegisterKind,
}

/// `.` で繰り返す直前の変更。Normal モードで押したキーと、続けて Insert モードで入力した文字列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub keys: Vec<KeyInput>,
    pub inserted: Option<String>,
}

/// 記録中の変更
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recording {
    pub keys: Vec<KeyInput>,
    /// Insert モードに入った位置
    pub insert_start: Option<usize>,
    /// ヤンク以外のオペレータを当てた。テキストが変わらなくても直前の変更になる
    /// （字下げのない行の `<<` のあとの `.` は `<<`。Vim と同じ）
    pub operated: bool,
}

/// マクロ（`q` で記録し、`@` で再生する）の 1 歩。
///
/// Insert モードで打った文字はエディタが入れて Vim には届かないので、キーではなく、抜けるときに
/// 入力した文字列として残す（`.` と同じ）。コマンドラインも、打った文字ではなく確定した文字列で残す
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroStep {
    /// Normal / Visual モードのキー（Insert モードを抜ける Esc も）
    Key(KeyInput),
    /// Insert モードで入力した文字列
    Typed(String),
    /// コマンドライン（`:` `/` `?`）で確定した文字列
    Submitted(String),
    /// コマンドラインを閉じた
    Cancelled,
}

/// 記録中のマクロ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroRecording {
    /// 記録先のレジスタ（`a`〜`z`）
    pub register: char,
    pub steps: Vec<MacroStep>,
    /// 記録中に Insert モードに入った位置（抜けるときに入力した文字列を読む）
    pub insert_start: Option<usize>,
}

/// 直前の検索
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastSearch {
    pub pattern: String,
    pub direction: Direction,
    pub smart_case: SmartCase,
}

/// smartcase（パターンに大文字があれば大文字小文字を区別する）を使うか。`*` `#` と、そのあとの `n` は
/// 使わない（カーソルの単語の大文字は、打って選んだものではないため。Vim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartCase {
    Applies,
    Ignored,
}

/// モードをまたいで覚えておくもの
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Memory {
    pub register: Option<Register>,
    /// 最後に知っている OS のクリップボードの中身（自分で書いたもの・Shell が知らせたもの）。
    /// これと違う中身を知らされたら、ほかでコピーされたとみなしてレジスタに入れる
    pub clipboard: Option<String>,
    /// `;` `,` で繰り返す `f` `t` と文字
    pub last_find: Option<(Find, char)>,
    pub last_change: Option<Change>,
    pub last_search: Option<LastSearch>,
    /// 直前の Visual モードの選択（`gv` と `:'<,'>` で使う）
    pub last_visual: Option<Visual>,
    /// `j` `k` `G` などで保ちたい列（見た目の列。Neovim の `curswant`）
    pub desired_column: Option<DisplayColumn>,
    pub recording: Option<Recording>,
    /// `m` で付けた印（`a`〜`z`）
    pub marks: std::collections::BTreeMap<char, Mark>,
    /// `:&` で繰り返す直前の置換
    pub last_substitute: Option<super::ex::Substitute>,
    pub case: CaseOptions,
    /// 記録中のマクロ（`qa` 〜 `q`）
    pub macro_recording: Option<MacroRecording>,
    /// 記録したマクロ（レジスタの名前 `a`〜`z` ごと）
    pub macros: std::collections::BTreeMap<char, Vec<MacroStep>>,
    /// 最後に再生したマクロ（`@@`。`:` なら直前の Ex コマンド）
    pub last_macro: Option<char>,
    /// 直前に確定した Ex コマンド（`@:` で繰り返す）
    pub last_ex: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const OPERATORS: [Operator; 8] = [
        Operator::Delete,
        Operator::Yank,
        Operator::Change,
        Operator::Indent,
        Operator::Outdent,
        Operator::Lowercase,
        Operator::Uppercase,
        Operator::ToggleCase,
    ];

    /// オペレータのキーを読み直すと、元のオペレータに戻る（`g` で始まるものは `g` のあとのキーで）
    #[test]
    fn operator_keys_round_trip() {
        for operator in OPERATORS {
            let key = operator.key();
            let parsed = match key.strip_prefix('g') {
                Some(rest) => rest.chars().next().and_then(Operator::from_g_key),
                None => key.chars().next().and_then(Operator::from_key),
            };
            assert_eq!(parsed, Some(operator), "{key}");
            // 大文字・小文字を変えるものだけ、`guu` の 2 つ目のキーを持つ
            assert_eq!(operator.case_key().is_some(), key.starts_with('g'), "{key}");
        }
    }

    #[test]
    fn find_keys_round_trip_and_reverse() {
        for key in ['f', 'F', 't', 'T'] {
            let find = Find::from_key(key).unwrap();
            assert_eq!(find.key(), key);
            assert_eq!(find.reversed().reversed(), find);
            assert_ne!(find.reversed().key(), key);
            assert_eq!(find.reversed().stop, find.stop);
        }
        assert_eq!(Find::from_key('x'), None);
    }

    #[test]
    fn mode_names_are_distinct_and_visual_modes_are_marked() {
        let modes = [
            ModeKind::Normal,
            ModeKind::Insert,
            ModeKind::Visual,
            ModeKind::VisualLine,
            ModeKind::VisualBlock,
            ModeKind::Command,
        ];
        let mut names: Vec<String> = modes.iter().map(ToString::to_string).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), modes.len());
        let visual: Vec<_> = modes.into_iter().filter(|mode| mode.is_visual()).collect();
        assert_eq!(
            visual,
            [
                ModeKind::Visual,
                ModeKind::VisualLine,
                ModeKind::VisualBlock
            ]
        );
    }

    #[test]
    fn case_conversion_follows_the_operator() {
        assert_eq!(Operator::Lowercase.convert_case("AbC"), "abc");
        assert_eq!(Operator::Uppercase.convert_case("AbC"), "ABC");
        assert_eq!(Operator::ToggleCase.convert_case("AbC"), "aBc");
        // 1 文字が 2 文字になる大文字もある
        assert_eq!(toggle_case("ß"), "SS");
    }

    proptest! {
        /// ASCII なら、大文字小文字の入れ替えを 2 回すると元に戻る
        #[test]
        fn toggle_case_twice_is_identity_for_ascii(text in "[a-zA-Z0-9 _.-]{0,30}") {
            prop_assert_eq!(toggle_case(&toggle_case(&text)), text);
        }
    }
}
