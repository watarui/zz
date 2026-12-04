//! Vim がエディタに頼むこと（effects as data）

use std::fmt;
use std::ops::Range;

/// エディタへの依頼。並んだ順に当てる。
///
/// [`Command::Replace`] の範囲は、それより前の依頼を当てた後のテキストでの位置。
/// 置き換えたあとのカーソルは置き換えた文字列の後ろに置く（続く [`Command::MoveCursor`] で動かすことが多い）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    MoveCursor(usize),
    Select(Range<usize>),
    /// 行ごとの範囲を選ぶ（矩形選択）。先頭が上の行。空にはしない
    SelectBlock(Vec<Range<usize>>),
    Replace {
        range: Range<usize>,
        text: String,
    },
    Undo,
    Redo,
    /// `/` `?` `:` のコマンドラインを開く
    OpenCommandLine(Prompt),
    /// ステータスバーに一時的に出す知らせ
    Notify(Notice),
    /// `:w`
    Write,
    /// `:q`
    Close,
    /// `:ls` `:bn` `:e ファイル` など、タブの並びへの頼み（Shell がタブの並びに渡す）
    Tabs(TabRequest),
    /// 表示を行単位でスクロールする（正なら下へ）
    ScrollLines(isize),
    /// `:set`
    SetOption(VimOption, Toggle),
}

/// タブ（Vim のバッファ）を扱う Ex コマンドの頼み
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabRequest {
    /// `:ls` `:buffers` `:files`（タブの一覧から選ぶ）
    List,
    /// `:bn` `:tabn`
    Next,
    /// `:bp` `:bN` `:tabp`
    Previous,
    /// `:b 3` `:tabn 3`（1 始まりの何番目のタブ）
    Go(usize),
    /// `:enew` `:tabnew`（新しい空のタブ）
    New,
    /// `:e ファイル` `:tabe ファイル`（開いていればそのタブ、なければ新しいタブで開く）
    Edit(String),
}

/// コマンドラインの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prompt {
    /// `/`
    SearchForward,
    /// `?`
    SearchBackward,
    /// `:`
    Ex,
}

impl Prompt {
    #[must_use]
    pub const fn symbol(self) -> char {
        match self {
            Self::SearchForward => '/',
            Self::SearchBackward => '?',
            Self::Ex => ':',
        }
    }

    pub(super) const fn from_key(ch: char) -> Option<Self> {
        match ch {
            '/' => Some(Self::SearchForward),
            '?' => Some(Self::SearchBackward),
            ':' => Some(Self::Ex),
            _ => None,
        }
    }
}

/// `:set` で切り替えられる表示の設定
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VimOption {
    /// `wrap`
    Wrap,
    /// `number`
    LineNumbers,
    /// `list`
    Invisibles,
    /// `table`（Vim にはない。CSV / TSV を表で見せる）
    Table,
}

/// 設定をどうするか（`:set wrap` / `:set nowrap` / `:set wrap!`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Toggle {
    On,
    Off,
    Flip,
}

/// ステータスバーに出す知らせ。文面は [`fmt::Display`]（Vim と同じ文面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// E35
    NoPreviousPattern,
    /// E348
    NoStringUnderCursor,
    /// E486
    PatternNotFound(String),
    /// E383
    InvalidPattern(String),
    /// E492
    NotAnEditorCommand(String),
    LinesYanked(usize),
    FewerLines(usize),
    Substitutions {
        count: usize,
        lines: usize,
    },
}

impl Notice {
    /// エラーか（色を変えて出す）
    #[must_use]
    pub const fn is_error(&self) -> bool {
        !matches!(
            self,
            Self::LinesYanked(_) | Self::FewerLines(_) | Self::Substitutions { .. }
        )
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPreviousPattern => f.write_str("E35: No previous regular expression"),
            Self::NoStringUnderCursor => f.write_str("E348: No string under cursor"),
            Self::PatternNotFound(pattern) => write!(f, "E486: Pattern not found: {pattern}"),
            Self::InvalidPattern(pattern) => write!(f, "E383: Invalid search string: {pattern}"),
            Self::NotAnEditorCommand(input) => write!(f, "E492: Not an editor command: {input}"),
            Self::LinesYanked(count) => write!(f, "{count} lines yanked"),
            Self::FewerLines(count) => write!(f, "{count} fewer lines"),
            Self::Substitutions { count, lines } => {
                write!(f, "{count} substitutions on {lines} lines")
            }
        }
    }
}

/// [`super::Vim::handle`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaction {
    /// Vim が受け取った。依頼を順に当てる（空のこともある）
    Handled(Vec<Command>),
    /// Vim は受け取らない。キーをそのままエディタに渡す（Insert モードの文字入力など）
    PassThrough,
}

impl Reaction {
    /// 依頼の並び（[`Reaction::PassThrough`] なら空）
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        match self {
            Self::Handled(commands) => commands,
            Self::PassThrough => &[],
        }
    }
}
