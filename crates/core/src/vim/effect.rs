//! Vim がエディタに頼むこと（effects as data）

use std::fmt;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::jumplist::KeptJumps;
use crate::command::CommandId;
use crate::config::{TabStyle, TabWidth};
use crate::text::history::SavedLines;
#[cfg(doc)]
use crate::text::history::{EditHistory, TextPatch};
use crate::user_text::UserText;

/// エディタへの依頼。並んだ順に当てる。
///
/// [`VimEffect::Replace`] の範囲は、それより前の依頼を当てた後のテキストでの位置。
/// 置き換えたあとのカーソルは置き換えた文字列の後ろに置く（続く [`VimEffect::MoveCursor`] で動かすことが多い）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimEffect {
    MoveCursor(usize),
    Select(Range<usize>),
    /// 行ごとの範囲を選ぶ（矩形選択）。先頭が上の行。空にはしない
    SelectBlock(Vec<Range<usize>>),
    /// `range` を `text` に置き換える。`saved` は、元に戻す段がこの置き換えで保存する行（Neovim の `u_save` の範囲。
    /// 元に戻したカーソルを決める。履歴はそれに合わせて記録する: [`TextPatch::replacing`]）
    Replace {
        range: Range<usize>,
        text: UserText,
        saved: SavedLines,
    },
    /// `jk` などで Insert モードを抜けた: 打った 1 文字目を、どのカーソルの前からも 1 文字消す（エディタの
    /// Backspace と同じ）。そのあと主のカーソルを [`cursor_leaving_insert`](crate::vim::cursor_leaving_insert)
    /// の位置へ動かし、カーソルを 1 つにする。
    ///
    /// 範囲で頼まない（[`VimEffect::Replace`] にしない）のは、複数のカーソル（エディタコンポーネントの複数の選択）で
    /// 打っていると、どのカーソルの前にも 1 文字目が入っていて、その位置は Shell しか知らないため
    EraseTypedEscape,
    /// Insert モードの Enter: 改行と次の行の字下げはエディタに任せ（エディタの Enter と同じ）、そのあと改行した行の
    /// `strip`（自動で入れたまま何も打たなかった字下げ）を消す。カーソルは新しい行に残す（Vim の 'autoindent' と同じ）。
    ///
    /// 改行を [`VimEffect::Replace`] で頼まないのは、次の行の字下げの決め方（次の行が深ければそれに合わせる など）と、
    /// 複数のカーソルへの改行がエディタにあるため。複数のカーソルで打っているときは、Shell がカーソルごとに改行した行を
    /// 見て、同じく字下げだけの行の字下げを消す（[`crate::transform::typing::after_line_break_at_cursors`]）
    BreakLine {
        strip: Range<usize>,
    },
    /// Insert モードの Tab（Neovim の既定の `smarttab`）: エディタの Tab（字下げの幅だけ空白を入れる）を当て、
    /// カーソルが 1 つなら、入れた空白を `spaces` 個（次の字下げの幅の倍数の列まで）にする。
    /// 複数のカーソルで打っているときはエディタの Tab のまま（カーソルの数はエディタしか知らない）
    InsertTab {
        spaces: usize,
    },
    /// 字下げの中の Backspace（`smarttab`）: エディタの Backspace（1 文字消す）を当て、カーソルが 1 つなら、
    /// `start` からカーソルまでも消して空白を `fill` 個入れる（1 つ前の字下げの幅の倍数の列まで消す）。
    /// 複数のカーソルで打っているときはエディタの Backspace のまま
    IndentBackspace {
        start: usize,
        fill: usize,
    },
    Undo,
    Redo,
    /// 何も変えない変更をした: やり直せる段を捨てる（[`EditHistory::drop_redo`]。Neovim は変える前に段を始めるので、
    /// 何も変えなくても段を作り、やり直せる段を捨てる: 字下げのない行の `<`、同じ文字への `r`、数のない行の
    /// `Ctrl-A`、空の範囲の `d` など）。テキストもカーソルも変えない
    DropRedo,
    /// これから始める元に戻す段が覚える、変える前のカーソル。カーソルは動かさない。
    ///
    /// コマンドを打ち始めたときのカーソル（Neovim の `uh_cursor`。Visual モード・Insert モード・`:`・`.`・マクロも、
    /// それを始めたキーの前）が使えれば、そこ: キーの依頼のうち最初にテキストを変えるものの前と、Insert・置換モードに
    /// 入ったキーの終わりに出す。使えなければ（打ち始めてから、もうテキストを変えた: Insert モードで打ったあとの
    /// `Ctrl-O` のコマンドなど）、エディタのカーソルと違うときだけ、Neovim が変える前にカーソルを動かす所
    /// （オペレータは範囲の頭・`:d` は範囲の最初の行・`:s` は最初に置き換えた行の行頭など）。エディタは、開いた
    /// 区切りでまだ何も変えていなければ、その段に預ける（[`EditHistory::set_cursor_before`]）
    CursorBeforeChange(usize),
    /// `/` `?` `:` のコマンドラインを開く
    OpenCommandLine(CommandLineKind),
    /// ステータスバーに一時的に出す知らせ
    Notify(Notice),
    /// OS のクリップボードに書く（ヤンク・削除したとき）。`from` は写したテキストの範囲（矩形なら行ごと、行単位なら
    /// 最後の行の改行まで）。`text` はその文字列を改行でつなぎ、行単位なら末尾を改行にそろえたもの
    CopyToClipboard {
        text: UserText,
        from: Vec<Range<usize>>,
    },
    /// `:w` `:w!`
    Write(Overwrite),
    /// `:q`
    Close,
    /// `:q!` `ZQ`: 保存していない変更を捨てて、尋ねずに閉じる
    Discard,
    /// `:x` `ZZ`: 保存していない変更があれば書いてから閉じ、なければ書かずに閉じる（`:wq` は `Write` と `Close`）
    Exit(Overwrite),
    /// `:ls` `:bn` `:e ファイル` など、タブの並びへの頼み（Shell がタブの並びに渡す）
    Tabs(TabRequest),
    /// 表示を行単位でスクロールする（正なら下へ）
    ScrollLines(isize),
    /// `zt` `zz` `zb`: カーソルの行が画面の上・真ん中・下に来るようにスクロールする（エディタがカーソルの上下に
    /// 残す行（[`super::Viewport::scroll_margin`]）の分は空ける。Vim の 'scrolloff' と同じ）
    ScrollCursorTo(ScreenPosition),
    /// `:set`
    SetOption(VimOption, Toggle),
    /// `:set tabstop=4` `:retab 4`（このタブのエディタのタブの幅）
    SetTabWidth(TabWidth),
    /// `:w ファイル`（このタブの名前・保存した版は変えずに、テキストをそのファイルに書く。今のファイルと同じ名前なら
    /// `:w` と同じ。無題のタブなら `:sav` と同じ）
    WriteCopy {
        name: UserText,
        overwrite: Overwrite,
    },
    /// `:sav ファイル`（名前を付けて保存し、このタブをそのファイルにする）
    SaveAs {
        name: UserText,
        overwrite: Overwrite,
    },
    /// `:e!`（保存していない変更を捨てて、ファイルを読み直す）
    Revert,
    /// `:pwd`（今のファイルのフォルダを知らせる）
    ShowDirectory,
    /// `:r ファイル` `:r !コマンド`。読んだもの・出力を `at`（行頭のオフセット）に行として差し込む。
    /// `newline_before` なら、最後の行に改行がないので前に改行を足す
    InsertLines {
        source: InsertSource,
        at: usize,
        newline_before: bool,
    },
    /// `:!コマンド`（出力をステータスバーに出す）
    RunExternal(UserText),
    /// `:{範囲}!コマンド`（範囲の行を標準入力に渡し、出力で置き換える）
    FilterThroughExternal {
        range: Range<usize>,
        command: UserText,
    },
    /// `:norm キー` `:g/x/norm キー`。各行で行頭からキーを押す（[`NormalLines`]。押すたびに行数が変わるので、
    /// Shell が増減した行数をあとの行にずらしながら順に当てる）。行頭へ動くのは飛ぶ移動として覚えない
    /// （[`crate::vim::Vim::kept_jumps`]）
    RunNormal {
        lines: NormalLines,
        keys: UserText,
        /// `:g` から: 押したキーの飛ぶ移動も覚えないので、押し終えたらこれ（`:g` が始める前の位置を覚えたあとの `''` と
        /// ジャンプリスト）に戻す（Neovim は `:g` の中では `''` もジャンプリストも変えない）。`''` は、最初の行の最初の
        /// コマンドを打ち終えたときのカーソルで決める（[`KeptJumps::settle`]。Neovim の `checkpcmark`）
        global_jumps: Option<KeptJumps>,
    },
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー。コマンドの表の Action を送る）
    RunApp(CommandId),
}

impl VimEffect {
    /// テキストを変える依頼か（読み取り専用のタブで止めるもの）。
    ///
    /// `matches!` で拾わず、すべての依頼を並べる（依頼を足したら、ここで分けるまでコンパイルが通らない）。
    /// 外部コマンドの結果で変える `:r !` `:{範囲}!` も、コマンドを動かす前に止める
    #[must_use]
    pub const fn edits_text(&self) -> bool {
        match self {
            Self::Replace { .. }
            | Self::EraseTypedEscape
            | Self::BreakLine { .. }
            | Self::InsertTab { .. }
            | Self::IndentBackspace { .. }
            | Self::Undo
            | Self::Redo
            | Self::DropRedo
            | Self::InsertLines { .. }
            | Self::FilterThroughExternal { .. } => true,
            // `:norm` はキーを 1 つずつ Vim に渡し直すので、編集はそこで止まる
            Self::RunNormal { .. }
            | Self::CursorBeforeChange(_)
            | Self::MoveCursor(_)
            | Self::Select(_)
            | Self::SelectBlock(_)
            | Self::OpenCommandLine(_)
            | Self::Notify(_)
            | Self::CopyToClipboard { .. }
            | Self::Write(_)
            | Self::Close
            | Self::Discard
            | Self::Exit(_)
            | Self::Tabs(_)
            | Self::ScrollLines(_)
            | Self::ScrollCursorTo(_)
            | Self::SetOption(..)
            | Self::SetTabWidth(_)
            | Self::WriteCopy { .. }
            | Self::SaveAs { .. }
            | Self::Revert
            | Self::ShowDirectory
            | Self::RunExternal(_)
            // テキストを変えるコマンドなら、Action を受けた側が止める
            | Self::RunApp(_) => false,
        }
    }

    /// 表示をスクロールする依頼か（`Ctrl-E` `Ctrl-Y` `Ctrl-D` `Ctrl-F` `zt` `zz` `zb` など。Shell は、これがあれば
    /// カーソルを見せるためのスクロールをしない）。
    ///
    /// [`Self::edits_text`] と同じく、すべての依頼を並べる
    #[must_use]
    pub const fn scrolls_view(&self) -> bool {
        match self {
            Self::ScrollLines(_) | Self::ScrollCursorTo(_) => true,
            Self::Replace { .. }
            | Self::EraseTypedEscape
            | Self::BreakLine { .. }
            | Self::InsertTab { .. }
            | Self::IndentBackspace { .. }
            | Self::Undo
            | Self::Redo
            | Self::DropRedo
            | Self::InsertLines { .. }
            | Self::FilterThroughExternal { .. }
            | Self::RunNormal { .. }
            | Self::CursorBeforeChange(_)
            | Self::MoveCursor(_)
            | Self::Select(_)
            | Self::SelectBlock(_)
            | Self::OpenCommandLine(_)
            | Self::Notify(_)
            | Self::CopyToClipboard { .. }
            | Self::Write(_)
            | Self::Close
            | Self::Discard
            | Self::Exit(_)
            | Self::Tabs(_)
            | Self::SetOption(..)
            | Self::SetTabWidth(_)
            | Self::WriteCopy { .. }
            | Self::SaveAs { .. }
            | Self::Revert
            | Self::ShowDirectory
            | Self::RunExternal(_)
            | Self::RunApp(_) => false,
        }
    }
}

/// 読み取り専用のタブのファイルにも書くか（Vim の `:w!` `:wq!` `:wa!` `:sav!` の `!`）。
/// `!` は、読んだあとにほかで書き換えられたファイルへの上書きも通す（付帯情報の `SaveForce`。Vim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overwrite {
    /// 読み取り専用のタブのファイルには書かない
    Unforced,
    /// `!` を付けた: 読み取り専用のタブのファイルにも書く
    Forced,
}

/// カーソルの行を画面のどこに置くか（`zt` `zz` `zb`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenPosition {
    Top,
    Center,
    Bottom,
}

/// `:r` で差し込むもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertSource {
    File(UserText),
    /// コマンドの標準出力
    External(UserText),
}

/// `:norm` がキーを押す所（[`VimEffect::RunNormal`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NormalLines {
    /// 範囲のない `:norm`: 今のカーソルのまま 1 度押す（行頭へ動かない。Neovim と同じ）
    Cursor,
    /// 範囲のある `:norm`（Visual モードから開いたものも）と `:g/x/norm`: 各行で行頭から押す（行は 0 始まりの昇順）
    Starts(Vec<usize>),
}

impl From<Option<Range<usize>>> for NormalLines {
    /// `:norm` の範囲（Visual モードから開いたなら選んだ行）から。なければ今のカーソル
    fn from(lines: Option<Range<usize>>) -> Self {
        lines.map_or(Self::Cursor, |lines| Self::Starts(lines.collect()))
    }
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
    /// `:b 3` `:tabn 3`。タブの位置（0 始まり。`:b 3` なら 2）
    Go(usize),
    /// 最後のタブ（`]B`）
    Last,
    /// 前に選んでいたタブ（`Ctrl-^` `:b#` `:e#`。Vim の alternate file）
    Alternate,
    /// `:enew` `:tabnew`（新しい空のタブ）
    New,
    /// `:e ファイル` `:tabe ファイル`（開いていればそのタブ、なければ新しいタブで開く）
    Edit(UserText),
    /// `:wa` `:wa!`（変更のあるタブをすべて保存）
    WriteAll(Overwrite),
    /// `:qa`（すべてのタブを閉じる）
    CloseAll,
    /// `:qa!`（すべてのタブを、保存していない変更を捨てて、尋ねずに閉じる）
    DiscardAll,
    /// `:tabstyle`（タブバーのスタイル。`None` なら次のスタイルへ回す。`:tabstyle minimal` なら指定）
    Style(Option<TabStyle>),
    /// `:help` `:h`（キーの台帳のタブを開く。Vim のヘルプの代わり）
    Keys,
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
    #[must_use]
    pub const fn symbol(self) -> char {
        match self {
            Self::SearchForward => '/',
            Self::SearchBackward => '?',
            Self::Ex => ':',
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
    /// `preview`（Vim にはない。Markdown をプレビューで見せる）
    Preview,
    /// `syntax`（このタブの色付けを入り切りする。Neovim の `syntax` は色付けの名前を持つ文字列の設定で、別のもの）
    Highlight,
    /// `mask`（Vim にはない。固定長のレコードの伏せる項目を、このタブで伏せるか）
    Mask,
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
    /// E29（`".` に入力したものがまだない）
    NoInsertedText,
    /// E30（`":` に Ex コマンドがまだない）
    NoPreviousCommandLine,
    /// E32（`"%` のファイルの名前がない）
    NoFileName,
    /// `gc` で、今の言語に行のコメントの記号がない（Vim にはない知らせなので、訳して出す。[`Notice::message`]）
    NoLineComment,
    /// `gs`（ラベルジャンプ）で、画面の見えている行がまだ分からない（描く前。Vim にはない知らせなので、訳して出す）
    ScreenNotDrawn,
    /// `gs`（ラベルジャンプ）の途中で、見えている所が変わったのでやめた（ラベルは前に見えていた所に配ったもの。
    /// Vim にはない知らせなので、訳して出す）
    ViewMoved,
    /// 置いたカーソル: マクロの記録中・再生中・`:normal` の中では、置かない・戻さない（Neovim と同じく断る。Vim には
    /// ない知らせなので、訳して出す）
    CursorsInMacro,
    /// 置くと上限（[`crate::vim::PlacedCursors::MAX`]）を超えるので、1 つも置かなかった（訳して出す）
    TooManyCursors,
    /// 置いたカーソルがある間の `gQ`（何もしない。Neovim と同じ。訳して出す）
    CursorsAlreadyPlaced,
    /// `zq` のあとに、一致に置く検索のキー（`n` `N` `*` `#` `gn`）でないキーを打った（何もしない。訳して出す）
    NotASearchAfterZq,
    /// E348
    NoStringUnderCursor,
    /// E486
    PatternNotFound(UserText),
    /// E383
    InvalidPattern(UserText),
    /// E492
    NotAnEditorCommand(UserText),
    /// E16（行範囲が最後の行を越える）
    InvalidRange,
    LinesYanked(usize),
    FewerLines(usize),
    Substitutions {
        count: usize,
        lines: usize,
    },
    /// E20
    MarkNotSet,
    /// E481（範囲を受けない Ex コマンドに範囲を付けた）
    NoRangeAllowed,
    /// E140（名前のない `:w` `:wq` `:x` に、テキストの一部の行の範囲を付けた）
    PartialWrite,
    /// E35 と同じく、`:&` で繰り返す置換がない
    NoPreviousSubstitute,
    /// E353（貼るレジスタが空。レジスタの名前）
    NothingInRegister(char),
    /// E354（zz が持たないレジスタ。`"#` `"=`）
    InvalidRegister(char),
    /// `:reg`（レジスタの名前と中身。空のレジスタは並べない）
    Registers(Vec<(char, UserText)>),
    /// `:marks`（印・行（1 始まり）・列（0 始まり）・その行の文字）
    Marks(Vec<(char, usize, usize, UserText)>),
    /// `ga`（カーソルの文字。合成する文字も含めた見た目の 1 文字。空の行なら空）
    CharacterCode(UserText),
    /// `g8`（[`Notice::CharacterCode`] と同じ文字の UTF-8 のバイト）
    CharacterBytes(UserText),
}

/// [`Notice::CursorsInMacro`] の文（英語。対訳表のキー）
const CURSORS_IN_MACRO: &str =
    crate::text!("Cursors are not placed while a macro is recorded or played");
/// [`Notice::TooManyCursors`] の文（英語。対訳表のキー）
const TOO_MANY_CURSORS: &str =
    crate::text!("That would be more than 10000 cursors, so none were placed");
/// [`Notice::CursorsAlreadyPlaced`] の文（英語。対訳表のキー）
const CURSORS_ALREADY_PLACED: &str =
    crate::text!("Cursors are placed, so gQ does nothing (Ctrl-L removes them)");
/// [`Notice::NotASearchAfterZq`] の文（英語。対訳表のキー）
const NOT_A_SEARCH_AFTER_ZQ: &str =
    crate::text!("zq places cursors at search matches: type n, N, gn, * or # after it");

impl Notice {
    /// エラーか（色を変えて出す）
    #[must_use]
    pub const fn is_error(&self) -> bool {
        !matches!(
            self,
            Self::LinesYanked(_)
                | Self::FewerLines(_)
                | Self::Substitutions { .. }
                | Self::Registers(_)
                | Self::Marks(_)
                | Self::NoLineComment
                | Self::ScreenNotDrawn
                | Self::ViewMoved
                | Self::CursorsAlreadyPlaced
                | Self::CharacterCode(_)
                | Self::CharacterBytes(_)
        )
    }

    /// Vim にはない知らせの文（訳して出す）。Vim の知らせは `None` で、[`fmt::Display`] の文面のまま出す
    #[must_use]
    pub fn message(&self) -> Option<crate::i18n::Message> {
        match self {
            Self::NoLineComment => Some(crate::i18n::Message::new(crate::text!(
                "This language has no line comment, so gc does nothing"
            ))),
            Self::ScreenNotDrawn => Some(crate::i18n::Message::new(crate::text!(
                "The screen is not drawn yet, so gs does nothing"
            ))),
            Self::ViewMoved => Some(crate::i18n::Message::new(crate::text!(
                "The view moved, so gs stopped (type gs again)"
            ))),
            Self::CursorsInMacro => Some(crate::i18n::Message::new(CURSORS_IN_MACRO)),
            Self::TooManyCursors => Some(crate::i18n::Message::new(TOO_MANY_CURSORS)),
            Self::CursorsAlreadyPlaced => Some(crate::i18n::Message::new(CURSORS_ALREADY_PLACED)),
            Self::NotASearchAfterZq => Some(crate::i18n::Message::new(NOT_A_SEARCH_AFTER_ZQ)),
            _ => None,
        }
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPreviousPattern => f.write_str("E35: No previous regular expression"),
            Self::NoInsertedText => f.write_str("E29: No inserted text yet"),
            Self::NoPreviousCommandLine => f.write_str("E30: No previous command line"),
            Self::NoFileName => f.write_str("E32: No file name"),
            Self::NoLineComment => {
                f.write_str("This language has no line comment, so gc does nothing")
            }
            Self::ScreenNotDrawn => f.write_str("The screen is not drawn yet, so gs does nothing"),
            Self::ViewMoved => f.write_str("The view moved, so gs stopped (type gs again)"),
            Self::CursorsInMacro => f.write_str(CURSORS_IN_MACRO),
            Self::TooManyCursors => f.write_str(TOO_MANY_CURSORS),
            Self::CursorsAlreadyPlaced => f.write_str(CURSORS_ALREADY_PLACED),
            Self::NotASearchAfterZq => f.write_str(NOT_A_SEARCH_AFTER_ZQ),
            Self::NoStringUnderCursor => f.write_str("E348: No string under cursor"),
            Self::PatternNotFound(pattern) => {
                write!(f, "E486: Pattern not found: {}", pattern.as_str())
            }
            Self::InvalidPattern(pattern) => {
                write!(f, "E383: Invalid search string: {}", pattern.as_str())
            }
            Self::NotAnEditorCommand(input) => {
                write!(f, "E492: Not an editor command: {}", input.as_str())
            }
            Self::InvalidRange => f.write_str("E16: Invalid range"),
            // 1 のときは単数形（Vim と同じ文面）
            Self::LinesYanked(1) => f.write_str("1 line yanked"),
            Self::LinesYanked(count) => write!(f, "{count} lines yanked"),
            Self::FewerLines(1) => f.write_str("1 line less"),
            Self::FewerLines(count) => write!(f, "{count} fewer lines"),
            Self::Substitutions { count, lines } => {
                let substitutions = if *count == 1 {
                    "substitution"
                } else {
                    "substitutions"
                };
                let line_word = if *lines == 1 { "line" } else { "lines" };
                write!(f, "{count} {substitutions} on {lines} {line_word}")
            }
            Self::MarkNotSet => f.write_str("E20: Mark not set"),
            Self::NoRangeAllowed => f.write_str("E481: No range allowed"),
            Self::PartialWrite => f.write_str("E140: Use ! to write partial buffer"),
            Self::NoPreviousSubstitute => f.write_str("E35: No previous substitute"),
            Self::NothingInRegister(name) => write!(f, "E353: Nothing in register {name}"),
            Self::InvalidRegister(name) => write!(f, "E354: Invalid register name: '{name}'"),
            Self::Registers(registers) if registers.is_empty() => f.write_str("Registers: (empty)"),
            Self::Registers(registers) => {
                let shown: Vec<String> = registers
                    .iter()
                    .map(|(name, text)| format!("\"{name}  {}", preview(text)))
                    .collect();
                f.write_str(&shown.join("   "))
            }
            Self::Marks(marks) if marks.is_empty() => f.write_str("E283: No marks set"),
            Self::Marks(marks) => {
                let shown: Vec<String> = marks
                    .iter()
                    .map(|(mark, line, column, text)| {
                        format!("{mark} {line}:{column} {}", preview(text))
                    })
                    .collect();
                f.write_str(&shown.join("   "))
            }
            Self::CharacterCode(character) | Self::CharacterBytes(character)
                if character.is_empty() =>
            {
                f.write_str("NUL")
            }
            Self::CharacterCode(character) => character_code(f, character),
            Self::CharacterBytes(character) => {
                let chars: Vec<String> = character
                    .chars()
                    .map(|ch| {
                        let mut bytes = [0; 4];
                        let hex: Vec<String> = ch
                            .encode_utf8(&mut bytes)
                            .bytes()
                            .map(|byte| format!("{byte:02x}"))
                            .collect();
                        hex.join(" ")
                    })
                    .collect();
                f.write_str(&chars.join(" + "))
            }
        }
    }
}

/// `ga` の文面（Neovim と同じ）。ASCII の文字は `<a>  97,  Hex 61,  Octal 141`、ほかは
/// `<€> 8364, Hex 20ac, Octal 20254`。続く文字は空白で区切って並べ、合成する文字は `< ́>` のように空白に重ねる。
/// zz はダイグラフを持たないので、Neovim がダイグラフのある文字で出す `Oct … Digr …` は出さない
fn character_code(f: &mut fmt::Formatter<'_>, character: &str) -> fmt::Result {
    for (index, ch) in character.chars().enumerate() {
        let code = u32::from(ch);
        if index == 0 && ch.is_ascii() {
            let shown = match ch {
                '\u{7f}' => "^?".to_string(),
                ch if ch.is_ascii_control() => {
                    format!("^{}", char::from_u32(code + 0x40).unwrap_or('?'))
                }
                ch => ch.to_string(),
            };
            write!(f, "<{shown}>  {code},  Hex {code:02x},  Octal {code:03o}")?;
            continue;
        }
        if index > 0 {
            f.write_str(" ")?;
        }
        // 前の文字に付くもの（結合文字・ZWJ・肌の色など）は、Neovim と同じく空白に重ねて見せる
        let composing = index > 0 && format!("a{ch}").graphemes(true).count() == 1;
        let space = if composing { " " } else { "" };
        if ch.is_control() {
            write!(f, "<{space}<{code:02x}>>")?;
        } else {
            write!(f, "<{space}{ch}>")?;
        }
        if code < 0x10000 {
            write!(f, " {code}, Hex {code:04x}, Octal {code:o}")?;
        } else {
            write!(f, " {code}, Hex {code:08x}, Octal {code:o}")?;
        }
    }
    Ok(())
}

/// ステータスバーの 1 行に収まるよう、改行を `^J` にして縮める
fn preview(text: &str) -> String {
    const LIMIT: usize = 60;
    let flat = text.replace('\n', "^J").replace('\t', "^I");
    if flat.chars().count() > LIMIT {
        let mut short: String = flat.chars().take(LIMIT).collect();
        short.push('…');
        short
    } else {
        flat
    }
}

/// [`super::Vim::handle`] の結果。受け取らなかったキー（Insert モードの文字入力など）はそのままエディタに渡す
pub type Reaction = crate::key::Reaction<VimEffect>;

#[cfg(test)]
mod tests {
    use super::*;

    /// 表示をスクロールする依頼は、行を送るもの（`Ctrl-E` など）とカーソルの行を置くもの（`zt` など）だけ
    #[test]
    fn only_scroll_requests_scroll_the_view() {
        assert!(VimEffect::ScrollLines(-3).scrolls_view());
        assert!(VimEffect::ScrollCursorTo(ScreenPosition::Top).scrolls_view());
        assert!(!VimEffect::MoveCursor(0).scrolls_view());
        assert!(!VimEffect::Undo.scrolls_view());
    }

    /// 結果を知らせるもの（何行ヤンクした・置換した・レジスタと印の一覧）はエラーの色にしない
    #[test]
    fn only_failures_are_errors() {
        let errors = [
            Notice::NoPreviousPattern,
            Notice::NoInsertedText,
            Notice::NoPreviousCommandLine,
            Notice::NoFileName,
            Notice::NoStringUnderCursor,
            Notice::PatternNotFound("x".into()),
            Notice::InvalidPattern("(".into()),
            Notice::NotAnEditorCommand("zz".into()),
            Notice::InvalidRange,
            Notice::MarkNotSet,
            Notice::NoRangeAllowed,
            Notice::PartialWrite,
            Notice::NoPreviousSubstitute,
            Notice::NothingInRegister('a'),
            Notice::InvalidRegister('1'),
        ];
        let results = [
            Notice::LinesYanked(2),
            Notice::FewerLines(3),
            Notice::Substitutions { count: 1, lines: 1 },
            Notice::Registers(Vec::new()),
            Notice::Marks(Vec::new()),
        ];
        for notice in errors {
            assert!(notice.is_error(), "{notice}");
        }
        for notice in results {
            assert!(!notice.is_error(), "{notice}");
        }
    }

    /// `ga` `g8` の文面は Neovim 0.13 と同じ（`execute('normal! ga')` で確かめた）。Neovim はダイグラフのある文字
    /// （Tab・記号・`€` など）では `Octal` を `Oct` と書いて `, Digr HT` などを足すが、zz はダイグラフを持たない
    #[test]
    fn character_code_and_bytes_read_as_in_neovim() {
        let code = |character: &str| Notice::CharacterCode(character.into()).to_string();
        let bytes = |character: &str| Notice::CharacterBytes(character.into()).to_string();
        assert_eq!(code("a"), "<a>  97,  Hex 61,  Octal 141");
        assert_eq!(code(""), "NUL");
        assert_eq!(code("\t"), "<^I>  9,  Hex 09,  Octal 011");
        assert_eq!(code("\u{7f}"), "<^?>  127,  Hex 7f,  Octal 177");
        assert_eq!(code("€"), "<€> 8364, Hex 20ac, Octal 20254");
        assert_eq!(code("😀"), "<😀> 128512, Hex 0001f600, Octal 373000");
        assert_eq!(code("\u{85}"), "<<85>> 133, Hex 0085, Octal 205");
        assert_eq!(
            code("e\u{301}"),
            "<e>  101,  Hex 65,  Octal 145 < \u{301}> 769, Hex 0301, Octal 1401"
        );
        assert_eq!(
            code("👍🏽"),
            "<👍> 128077, Hex 0001f44d, Octal 372115 < 🏽> 127997, Hex 0001f3fd, Octal 371775"
        );
        assert_eq!(
            code("👨\u{200d}👩"),
            "<👨> 128104, Hex 0001f468, Octal 372150 < \u{200d}> 8205, Hex 200d, Octal 20015 <👩> 128105, Hex 0001f469, Octal 372151"
        );
        assert_eq!(
            code("❤\u{fe0f}"),
            "<❤> 10084, Hex 2764, Octal 23544 < \u{fe0f}> 65039, Hex fe0f, Octal 177017"
        );
        // Neovim は最後に空白を 1 つ付ける（見えないので付けない）
        assert_eq!(bytes("a"), "61");
        assert_eq!(bytes(""), "NUL");
        assert_eq!(bytes("€"), "e2 82 ac");
        assert_eq!(bytes("e\u{301}"), "65 + cc 81");
        assert_eq!(
            bytes("👨\u{200d}👩"),
            "f0 9f 91 a8 + e2 80 8d + f0 9f 91 a9"
        );
        assert!(!Notice::CharacterCode("a".into()).is_error());
    }

    /// レジスタと印の中身は、改行やタブを記号にして 1 行に収め、長ければ縮める
    #[test]
    fn register_and_marks_are_shown_on_one_line() {
        let one = |text: &str| Notice::Registers(vec![('"', text.into())]).to_string();
        assert_eq!(one("a\tb\nc"), "\"\"  a^Ib^Jc");
        let long = "x".repeat(61);
        assert_eq!(one(&long), format!("\"\"  {}…", "x".repeat(60)));
        let exactly = "y".repeat(60);
        assert_eq!(one(&exactly), format!("\"\"  {exactly}"));
        assert_eq!(
            Notice::Registers(vec![
                ('"', "a".into()),
                ('0', "b".into()),
                ('a', "c\n".into())
            ])
            .to_string(),
            "\"\"  a   \"0  b   \"a  c^J"
        );
        assert_eq!(
            Notice::Registers(Vec::new()).to_string(),
            "Registers: (empty)"
        );
        assert_eq!(
            Notice::NothingInRegister('a').to_string(),
            "E353: Nothing in register a"
        );
        assert_eq!(
            Notice::Marks(vec![
                ('a', 3, 0, "line\n".into()),
                ('b', 1, 2, "top".into())
            ])
            .to_string(),
            "a 3:0 line^J   b 1:2 top"
        );
        assert_eq!(Notice::Marks(Vec::new()).to_string(), "E283: No marks set");
    }
}
