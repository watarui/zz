//! Vim の状態
//!
//! 20 個近いフィールドを `Option` と `bool` で並べず、
//! - モードとモードごとの状態（Visual の両端、Insert の `jk` 待ち、コマンドラインの起点）を [`Mode`] の 1 つの enum に、
//! - 入力途中のキー（回数・オペレータ・`g` などの前置き）を [`Pending`] に、
//! - モードをまたいで覚えておくもの（レジスタ・直前の検索や変更）を [`Memory`] に
//!
//! 分け、ありえない組み合わせ（Visual でないのに両端がある、など）を作れないようにした。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::config::{ClipboardSync, EscapeSequence, TabWidth};
use crate::key::{KeyInput, Millis};
use crate::mode::ModeKind;
use crate::pattern::{
    CaseSensitivity, Direction, Pattern, PatternError, PatternKind, lower, upper,
};
use crate::text::history::Revision;
use crate::transform::lists::Lists;
use crate::user_text::UserText;

use super::effect::CommandLineKind;
use super::keymap::{self, Binding, Lead, Leader};
use super::label_jump::{JumpTarget, Label};
use super::placed_cursors::{LastPlaced, PlacedCursors};
use super::text::{CharClass, Column, DisplayColumn};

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
    /// キーの割り当て（Normal・Visual・オペレータのあとで、どのキーが何か。既定は [`keymap::VIM`]）
    pub bindings: &'static [Binding],
    /// `<Leader>` とそのあとのキー（設定から作る。既定は使わない。Neovim と比べるテストもこのまま流す）
    pub leader: Leader,
    /// Insert モードの Enter・Tab・Shift-Tab でリストの項目を続ける・字下げを変えるか（言語で決まる。既定は続けない）。
    /// zz が言語で Vim の動きを変えるのはここと `open_lists` `line_comment` だけ
    pub lists: Lists,
    /// Normal の `o` `O` で開く行に、リストの項目の印を入れるか（言語と設定 `vim.open_list_items` で決まる。既定は
    /// 入れない。Neovim と同じ）
    pub open_lists: Lists,
    /// `gc` で付け外しする行のコメントの記号（`//` `#` `--`。言語で決まる）。ない言語では `gc` は知らせて何もしない
    pub line_comment: Option<String>,
    /// `"%` で読むファイルの名前（絶対パス）。保存していなければ `None`
    pub file_name: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            escape_sequences: vec![EscapeSequence::new('j', 'k'), EscapeSequence::new('k', 'j')],
            escape_timeout_ms: 200,
            shift_width: TabWidth::DEFAULT,
            clipboard: ClipboardSync::Always,
            bindings: keymap::VIM,
            leader: Leader::default(),
            lists: Lists::Off,
            open_lists: Lists::Off,
            line_comment: None,
            file_name: None,
        }
    }
}

/// Visual モードの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisualKind {
    /// `v`
    Char,
    /// `V`
    Line,
    /// `Ctrl-V`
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

/// 抜ける直前の Visual モードの選択と、そのとき保っていた列（`gv` はどちらも戻す。`v$` のあとなら行末）。
///
/// 選択の両端は、[`Mark`] と同じく行と行頭からのバイト数で持つ（Neovim の `'<` `'>` と同じ。ほかの行や選んだ行の
/// 中で文字を足し消ししても、同じ行と列を選び直す。編集で行がずれても追いかけない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastVisual {
    pub kind: VisualKind,
    pub anchor: Mark,
    pub head: Mark,
    pub column: Option<DisplayColumn>,
    /// Vim の外で最後の改行まで選んだ（すべてを選択）選択だったか（[`super::Vim`] の
    /// `selected_through_final_newline`）。`gv` で選び直したら、`d` はまた最後の改行まで消す
    pub through_final_newline: bool,
}

/// 回数付きの `v` `V` `Ctrl-V` が選び直す大きさ（Neovim の `Visual.resel`。`:help visual-repeat`）。Visual モードの
/// オペレータ（ヤンク・選択に貼る `p` も）のたびに、当てた選択から覚える。回数付きの `.` も、頭の回数を入れ替えた
/// `3v…` を打ち直して使う
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reselect {
    pub kind: VisualKind,
    /// 選んだ行の数（1 から）
    pub lines: usize,
    /// 列。1 行の文字単位と矩形は幅（矩形は文字で数える）、複数行の文字単位と行単位は、選択の終わりの文字の最後の
    /// 見た目の列。行末まで選んだ（`$`）なら [`DisplayColumn::End`]
    pub column: DisplayColumn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert(Insert),
    Replace(Replace),
    Visual(Visual),
    CommandLine(CommandLine),
}

impl Mode {
    pub fn kind(&self) -> ModeKind {
        match self {
            Self::Normal => ModeKind::Normal,
            Self::Insert(_) => ModeKind::Insert,
            Self::Replace(_) => ModeKind::Replace,
            Self::Visual(visual) => match visual.kind {
                VisualKind::Char => ModeKind::Visual,
                VisualKind::Line => ModeKind::VisualLine,
                VisualKind::Block => ModeKind::VisualBlock,
            },
            Self::CommandLine(_) => ModeKind::CommandLine,
        }
    }

    pub fn visual(&self) -> Option<Visual> {
        match self {
            Self::Visual(visual) => Some(*visual),
            _ => None,
        }
    }

    /// Visual の選択が画面に残っているか: Visual モード（キーを待っている途中も）と、Visual モードから開いた
    /// コマンドライン（`Vjj:` で範囲を打つ間・`v/` で探す間。閉じると Visual に戻るか、`:` を確定して Normal へ）
    pub fn shows_visual_selection(&self) -> bool {
        matches!(
            self,
            Self::Visual(_)
                | Self::CommandLine(CommandLine {
                    visual: Some(_),
                    ..
                })
        )
    }
}

/// 改行で終わるテキストの後ろの空の行（終わりの空の行）を、行として覚えているか。キーなどを受けるたびに、その
/// ときのテキストとカーソルで決め直す（[`crate::vim::text::VimText::at_cursor`]。テキストが改行で終わらなければ
/// 覚えていない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrailingLine {
    /// 覚えていない。最後の改行は最後の行の終わりの印（Neovim がファイルを読んだときと同じ）
    #[default]
    Forgotten,
    /// 覚えている。見るカーソル（Visual モードなら動く側の端、Insert モードで Vim の外で動いたなら動く前の位置も）
    /// が 1 度でも乗った・Vim の編集で足した
    Remembered,
    /// 直前の [`crate::vim::Vim::handle`] で、改行で終わらないテキストを編集した（元に戻す・やり直すを除く）。次に
    /// 受けたときにテキストが改行で終わっていれば、後ろの空の行はその編集で足した行なので覚える（Neovim のバッファ
    /// でも行が増えている）。Vim の外の編集（Insert モードでエディタが打った文字など）ではこうならない
    Edited,
}

/// 打ち始めのカーソル: Normal モードで打ちかけのないときに、コマンドの最初のキーを受けた所（Neovim 0.13 で元に戻す
/// 段が覚えるカーソル。Visual モード・Insert モード・コマンドライン・マクロ・`.` の間も、始めたコマンドのもの）。
/// そのあとテキストが変わった（`revision` が変わった）なら使わない（Neovim も、段の最初の変更のときのカーソルにする）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UndoOrigin {
    pub at: usize,
    /// 受けたときの元に戻す履歴の版（エディタが履歴を渡さなければ `None`）
    pub revision: Option<Revision>,
}

/// Insert モードの状態
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Insert {
    /// 脱出シーケンス（`jk`）の 1 文字目を入力した直後なら、その文字と時刻
    pub pending_escape: Option<(char, Millis)>,
    /// 入力を始めた位置（Insert の `Ctrl-W` `Ctrl-U` が 1 度止まる所。Vim の `Insstart`）。矢印で動いたら、
    /// 次に文字を打った位置に置き直す（それまでは `None`）
    pub start: Option<usize>,
    /// 抜けるときの後始末
    pub on_leave: OnLeave,
    /// 回数付きで入ったなら、抜けるときに入力した文字列を足す回数と場所
    pub repeat: Option<InsertRepeat>,
    /// `Ctrl-R` を打って、レジスタの名前を待っているなら、その入れ方
    pub register: Option<RegisterInsert>,
    /// 直前のキーが（Ctrl の付かない）文字なら、その文字（`0 Ctrl-D` で使う。Neovim の `lastc`）
    pub last_char: Option<char>,
}

/// Insert モードの `Ctrl-R` でレジスタを入れる入れ方（Neovim の `ins_reg`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterInsert {
    /// `Ctrl-R`: 打ったように入れる（改行で字下げし、Tab は空白にする）。ただし名前付き・`"0`・`"+` で何行かに
    /// わたるものは、`Ctrl-R Ctrl-O` と同じく貼る
    Typed,
    /// `Ctrl-R Ctrl-R`: 制御文字も文字のまま入れる（zz は `Ctrl-R` でも制御文字を打たないので同じ）
    Literally,
    /// `Ctrl-R Ctrl-O`: 字下げせずに貼る（行単位なら上の行に。`gP` と同じ）
    NoIndent,
    /// `Ctrl-R Ctrl-P`: 貼って、貼った行の字下げを今の行に合わせる
    FixIndent,
}

impl RegisterInsert {
    /// この入れ方で、レジスタ `name` の中身 `register` を打たずに貼るか。Neovim 0.13 は英数字・`*` `+` の
    /// レジスタを「文字のまま入れる」ものとし、何行かあれば貼る。文字単位の `"-` はいつも貼る
    /// （[`Self::times`]）
    #[must_use]
    pub fn puts(self, name: RegisterName, register: &Register) -> bool {
        let literal = matches!(
            name,
            RegisterName::Named(_)
                | RegisterName::Append(_)
                | RegisterName::Yanked
                | RegisterName::Numbered(_)
                | RegisterName::Clipboard
        );
        let lines = match register.kind {
            RegisterKind::Linewise => register.text.matches('\n').count(),
            RegisterKind::Charwise | RegisterKind::Blockwise => register.text.split('\n').count(),
        };
        matches!(self, Self::NoIndent | Self::FixIndent)
            || (literal && lines > 1)
            || small_delete_put(name, register)
    }

    /// 貼るなら、続けて貼る回数。`Ctrl-R` `Ctrl-R Ctrl-R` で文字単位の `"-` を貼るときは、行の数だけ全体を
    /// 貼る（Neovim の `insert_reg` は行ごとに全体を貼る）。ほかは 1 回
    #[must_use]
    pub fn times(self, name: RegisterName, register: &Register) -> usize {
        if matches!(self, Self::Typed | Self::Literally) && small_delete_put(name, register) {
            register.text.split('\n').count()
        } else {
            1
        }
    }
}

/// 文字単位の `"-`（Insert モードの `Ctrl-R` で、打たずに貼る）
fn small_delete_put(name: RegisterName, register: &Register) -> bool {
    name == RegisterName::SmallDelete && register.kind == RegisterKind::Charwise
}

/// 置換モード（`R`）の状態。打った文字はエディタに任せず、Vim がカーソルの文字を上書きする
/// （行末では足す。改行は上書きしない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replace {
    /// Backspace で戻すもの（Vim の replace stack）。打った 1 文字ごとに、上書きした元の文字か、足したか
    pub stack: Vec<Replaced>,
    /// 入力を始めた位置（Vim の `Insstart`）。この行の行頭の Backspace は前の行とつながず、字下げの中の
    /// Backspace はこの行のこれより左を戻さない
    pub start: ReplaceStart,
    /// `Ctrl-W` `Ctrl-U` が 1 度止まる所（Vim の `Insstart_orig`）。`None` なら `start` と同じ。Neovim は
    /// `Ctrl-W` `Ctrl-U` を既定で `<C-G>u<C-W>` `<C-G>u<C-U>` に割り当てていて、打つと `Ctrl-G u` で入力を
    /// 区切る。最初に打ったときの `start` で止め、そのあとはこの行でより左へ戻ったときだけ動く
    pub stop: Option<ReplaceStart>,
    /// Vim が最後に置いたカーソル。エディタのカーソルが違えば（矢印・マウス・日本語入力の確定・元に戻す）、
    /// 外で動いた: 戻すものを捨て、そこから入力を始め直す
    pub cursor: usize,
    /// 脱出シーケンス（`jk`）の 1 文字目を打った直後なら、その文字と時刻
    pub pending_escape: Option<(char, Millis)>,
    /// 回数（`3R`）。抜けるときに、打ったキーを残りの回数だけ打ち直す
    pub count: usize,
    /// 打ったキー（回数の分だけ打ち直す）
    pub keys: Vec<KeyInput>,
    /// Enter で入れた字下げのあとに何も打っていないか
    pub indent: AutoIndent,
}

/// 置換モードで入力を始めた位置（Vim の `Insstart`）。行と、行頭からのバイト数で持つ。入力の始まりより前へ
/// 戻って改行を入れても、行は変えない（Vim と同じ）。`Ctrl-W` `Ctrl-U` を打ったとき（打つ前のカーソルへ。
/// Neovim の既定の割り当ての `Ctrl-G u`）と、始めた行の行頭から前の行へ移ったとき（前の行の行末へ）だけ動く。
/// Backspace で前へ戻っても、打ち直す `Ctrl-W` `Ctrl-U` でも動かない（Neovim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReplaceStart {
    pub line: usize,
    pub column: usize,
}

/// 置換モードで打った 1 文字が何を変えたか
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replaced {
    /// 行末に足した文字（字下げと Tab の 2 つ目からの空白も）。Backspace で消す
    Added,
    /// 上書きした元の文字。Backspace で戻す
    Char(String),
    /// Enter で入れた改行。改行の後ろから消した空白（Backspace で行をつないだら戻す）
    LineBreak { removed: String },
}

/// 自動で入れた字下げに何か打ったか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoIndent {
    /// 入れていないか、もう何か打った
    Kept,
    /// 入れてから何も打っていない。このまま抜けるか改行したら、その行の空白を消す（Vim の 'autoindent'）
    Untouched,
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
    /// 下にリストの項目を開いて 1 回ずつ（Markdown のリストの項目の行の `o` `O`。印は前の項目から続ける）
    NewItems,
}

/// Insert モードの `Ctrl-O` のあと、Normal モードのコマンドを 1 つ待っている（打ち終えたら Insert モードへ戻る）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OneCommand {
    /// 行末で `Ctrl-O` を押したなら、その行の番号。戻るとき、この番号の行の最後の文字の上にいたら行末へ
    /// （Neovim の `ins_at_eol` と `o_lnum`。`0` `^` で動いたら忘れる）
    pub end_of_line: Option<usize>,
    /// `Ctrl-O` を押したときの、Shell の `:norm` が押している深さ（[`super::Vim::normal_depth`]）。それより深い
    /// `:norm`（`Ctrl-O` で打った `:norm`）を押し終えるまで、Insert モードへ戻るのを待つ。`:norm` が押した
    /// `Ctrl-O`（`:norm @q` の q の中）は、その `:norm` を待たない
    pub normal_depth: usize,
}

/// ラベルジャンプ（`gs`）の途中（候補とラベルの決め方は [`super::label_jump`]）。モードは Normal / Visual のまま
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelJump {
    /// `gs` のあとに打った文字の並び
    pub typed: String,
    /// 打った長さごとの候補とラベル（オフセットの順）。`steps[i]` は `typed` の頭の `i + 1` 文字のもの。Backspace では
    /// 1 つ前に戻す（前に見せたラベルのまま）
    steps: Vec<Vec<JumpTarget>>,
    /// 跳ぶ途中に入ったときに見えていた文字（[`super::Viewport::visible_text`]）。ここから候補を探し、見えている所が
    /// 変わったら（ホイール・ウインドウの大きさ・折り返し）やめる
    pub seen: Vec<Range<usize>>,
    /// 打った 2 文字のラベルの頭（[`Label::Two`] の頭）。打ったら、その頭の候補だけを残して 2 文字目を待つ
    head: Option<char>,
}

impl LabelJump {
    /// 何も打っていない跳ぶ途中（見えている文字 `seen` から探す）
    #[must_use]
    pub const fn new(seen: Vec<Range<usize>>) -> Self {
        Self {
            typed: String::new(),
            steps: Vec::new(),
            seen,
            head: None,
        }
    }

    /// 打った並びの候補とラベル（オフセットの順。2 文字のラベルの頭を打っていても全部）。何も打っていなければ空
    #[must_use]
    pub fn targets(&self) -> &[JumpTarget] {
        self.steps.last().map_or(&[], Vec::as_slice)
    }

    /// 打った 2 文字のラベルの頭（打っていなければ `None`）
    #[must_use]
    pub const fn head(&self) -> Option<char> {
        self.head
    }

    /// 見せる候補と、あと打つラベル（オフセットの順）。2 文字のラベルの頭を打っていれば、その頭の候補だけで、ラベルは
    /// 2 文字目（[`Label::One`]）。打っていなければ [`Self::targets`] のまま
    #[must_use]
    pub fn shown(&self) -> Vec<JumpTarget> {
        let Some(head) = self.head else {
            return self.targets().to_vec();
        };
        self.targets()
            .iter()
            .filter_map(|target| match target.label {
                Some(Label::Two(first, second)) if first == head => Some(JumpTarget {
                    range: target.range.clone(),
                    label: Some(Label::One(second)),
                }),
                _ => None,
            })
            .collect()
    }

    /// 1 文字 `ch` を足して、その候補とラベルが `targets` になった
    pub fn push(&mut self, ch: char, targets: Vec<JumpTarget>) {
        self.typed.push(ch);
        self.steps.push(targets);
    }

    /// 2 文字のラベルの頭 `head` を打った
    pub const fn choose_head(&mut self, head: char) {
        self.head = Some(head);
    }

    /// 最後の 1 文字を消し、前の候補とラベルに戻す（2 文字のラベルの頭を打っていれば、頭だけを消して全部の候補に戻す）。
    /// 何も残らなければ false（跳ぶのをやめる）
    pub fn pop(&mut self) -> bool {
        if self.head.take().is_some() {
            return true;
        }
        self.typed.pop();
        self.steps.pop();
        !self.typed.is_empty()
    }
}

impl Insert {
    /// 文字を打った・カーソルを動かした。自動で入れた字下げは、もう消さない
    pub fn typed(&mut self) {
        match &mut self.on_leave {
            OnLeave::StripAutoIndent => self.on_leave = OnLeave::Nothing,
            OnLeave::ReplicateBlock(block) => block.indent = AutoIndent::Kept,
            OnLeave::Nothing => {}
        }
    }

    /// 改行して、エディタが次の行に字下げを入れた。何も打たずに抜けるか改行したら、その字下げを消す
    pub fn broke_line(&mut self) {
        match &mut self.on_leave {
            OnLeave::ReplicateBlock(block) => block.indent = AutoIndent::Untouched,
            OnLeave::Nothing | OnLeave::StripAutoIndent => {
                self.on_leave = OnLeave::StripAutoIndent;
            }
        }
    }
}

/// Insert モードを抜けるときの後始末。どれか 1 つなので enum にする
/// （字下げを入れて始めた入力は矩形の挿入でない。矩形の挿入の途中で改行して入った字下げは、
/// [`BlockInsert::indent`] が覚える）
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
    /// 入力の途中の Enter で入った字下げに、まだ何も打っていないか（[`OnLeave::StripAutoIndent`] と同じ。
    /// 矩形の `$A` で改行して何も打たずに抜けたら、その行の空白を消す。Neovim と同じ）
    pub indent: AutoIndent,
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
    pub prompt: CommandLineKind,
    /// 入力中の文字列。開いたときは、Visual モードから開いた `:` なら `'<,'>`、回数を付けた `:` なら範囲（`3:` は
    /// `.,.+2`）、ほかは空
    pub text: String,
    /// 開く前のカーソル位置（取り消したときに戻す・インクリメンタル検索の起点）
    pub origin: usize,
    /// Visual モードから開いたなら、その選択（閉じたら戻る）
    pub visual: Option<Visual>,
    /// オペレータのあとの `/` `?` なら、そのオペレータ。確定したら見つけた所までに当てる（`d/foo`）
    pub operator: Option<Operator>,
    /// オペレータのあとの `v` `V` `Ctrl-V` で決めた範囲の形（[`Pending::force`]。`dv/foo`）
    pub force: Option<VisualKind>,
    /// `/` `?` の前に打った回数（`3/foo` は 3 つ目の一致へ。オペレータの前の回数も掛ける）。ほかは 1
    pub count: usize,
    /// 開いてから入力を変えたか（検索の強調表示を、直前の検索から入力中のパターンに切り替える）
    pub typing: CommandLineEdit,
}

/// コマンドラインを開いてから入力を変えたか。開いた直前は直前の検索を強調表示したままにし、
/// 打ち始めたら入力中のパターンを強調表示する（空にしたら何も強調表示しない。Neovim の 'incsearch' と同じ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandLineEdit {
    NotYet,
    /// 打ち始めた。検索（`/` `?`）なら、入力中のパターンで飛ぶ先（見つからなければ `None`。強調表示で濃くする）
    Started {
        target: Option<Range<usize>>,
    },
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
    /// `g?`: 英字を 13 文字ずらす（rot13）
    Rot13,
    /// `gq`: 行を整形する（カーソルは整形した最後の行へ）
    Format,
    /// `gw`: 行を整形する（カーソルは動かさない）
    FormatKeepCursor,
    /// `gc`: 行のコメントを付け外しする（`engine/comment.rs`）
    Comment,
}

impl Operator {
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
            Self::Format => "gq",
            Self::FormatKeepCursor => "gw",
            Self::Comment => "gc",
        }
    }

    /// 文字ごとに変える（大文字・小文字・rot13）なら、そのキー（`guu` の 2 つ目の `u` など）
    #[must_use]
    pub const fn case_key(self) -> Option<char> {
        match self {
            Self::Lowercase => Some('u'),
            Self::Uppercase => Some('U'),
            Self::ToggleCase => Some('~'),
            Self::Rot13 => Some('?'),
            _ => None,
        }
    }

    /// `g` で始まるオペレータを行に当てる 2 つ目のキー（`guu` の `u`、`gqq` の `q`、`gcc` の `c`）。`gw` にはない
    /// （`gww` は `gw` と `w` で、次の語までに当てる。ふつうは今の行になる。Neovim と同じ）
    #[must_use]
    pub const fn line_key(self) -> Option<char> {
        match self {
            Self::Format => Some('q'),
            Self::Comment => Some('c'),
            _ => self.case_key(),
        }
    }

    /// 大文字・小文字を変える（`gu` `gU` `g~`、Visual の `u` `U` `~`、Normal の `~`）。Neovim の `swapchar` と同じく、
    /// 書記素ごとに最初の文字だけを、`:s` の `\U` `\L` と同じ 1 文字どうしの対応（`crate::pattern` の
    /// `upper` `lower`）で変える（`ß` は `ẞ`。結合文字はそのまま）。
    ///
    /// 大文字にできる文字は小文字として扱う: `g~` は大文字にし、`gu` は変えない（大文字にも小文字にもなる
    /// titlecase の `ǅ` は、`gu` で `ǅ` のまま、`g~` で `Ǆ`）。`g?` は ASCII の英字だけを 13 文字ずらす（Neovim と同じ）
    #[must_use]
    pub fn convert_case(self, text: &str) -> String {
        let convert: fn(char) -> char = match self {
            Self::Uppercase => upper,
            Self::Lowercase => |ch| if upper(ch) == ch { lower(ch) } else { ch },
            Self::Rot13 => rot13,
            _ => |ch| match upper(ch) {
                unchanged if unchanged == ch => lower(ch),
                changed => changed,
            },
        };
        let mut converted = String::with_capacity(text.len());
        for grapheme in text.graphemes(true) {
            let mut chars = grapheme.chars();
            converted.extend(chars.next().map(convert));
            converted.extend(chars);
        }
        converted
    }
}

/// ASCII の英字を 13 文字ずらす（ほかの文字は変えない。2 回で元に戻る）
const fn rot13(ch: char) -> char {
    let base = match ch {
        'a'..='z' => b'a',
        'A'..='Z' => b'A',
        _ => return ch,
    };
    // 英字なので 1 バイト
    let byte = ch as u8;
    ((byte - base + 13) % 26 + base) as char
}

/// テキストオブジェクトの `i`（内側）と `a`（周りも含む）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Inner,
    Around,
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
    /// `q`（マクロの記録を始める）
    Record,
    /// `@`（マクロを再生する）
    Play,
    /// `"`（次のコマンドのレジスタを選ぶ）
    Register,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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

impl CaseOptions {
    /// smartcase を使わない検索（`*` から）なら、smartcase を外す
    #[must_use]
    pub const fn applying(self, smart_case: SmartCase) -> Self {
        match smart_case {
            SmartCase::Applies => self,
            SmartCase::Ignored => Self {
                smart_case: false,
                ..self
            },
        }
    }

    /// `pattern` を探すときの大文字小文字の区別。ignorecase なら区別しない。ただし smartcase なら、
    /// パターンに大文字があるときだけ区別する
    #[must_use]
    pub fn sensitivity(self, pattern: &str) -> CaseSensitivity {
        let insensitive =
            self.ignore_case && !(self.smart_case && pattern.chars().any(char::is_uppercase));
        if insensitive {
            CaseSensitivity::Insensitive
        } else {
            CaseSensitivity::Sensitive
        }
    }
}

/// 最後に組み立てたパターン。パターンの文字列・種類・大文字小文字の扱いが前と同じなら、組み立て直さずに使い回す
/// （`:g/pat/s/a/b/` は一致した行ごとに `:s` を動かす。大文字小文字を区別しない正規表現は組み立てに数十 µs
/// かかるので、毎回組み立てると、一致した行の数だけ掛かる）。
///
/// 組み立てたものはこの 3 つだけで決まるので、使い回しても結果は同じ。ignorecase・smartcase は大文字小文字の
/// 扱いを決めてから引くので、設定が変わって扱いが変われば、引き当たらずに組み立て直す。
///
/// 使い回すための控えで、Vim の振る舞いを変えないので、覚えているもの（[`Memory`]）を比べるときは比べない
/// （いつも等しい）
#[derive(Debug, Clone, Default)]
pub struct BuiltPattern {
    last: Option<Pattern>,
    /// 組み立てた回数（使い回したかをテストで確かめる）
    #[cfg(test)]
    pub(crate) builds: usize,
}

impl PartialEq for BuiltPattern {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for BuiltPattern {}

impl BuiltPattern {
    /// `pattern` を `kind` と `case` で組み立てたもの（[`Pattern::new`] と同じ）。前に組み立てたものと同じなら、
    /// それを返す
    ///
    /// # Errors
    ///
    /// [`Pattern::new`] と同じ（正しくないパターンは控えず、前に組み立てたものも捨てる）
    pub fn build(
        &mut self,
        pattern: &str,
        kind: PatternKind,
        case: CaseSensitivity,
    ) -> Result<&Pattern, PatternError> {
        let built = match self.last.take() {
            Some(last)
                if last.text() == pattern
                    && last.kind() == kind
                    && last.case_sensitivity() == case =>
            {
                last
            }
            _ => {
                #[cfg(test)]
                {
                    self.builds += 1;
                }
                Pattern::new(pattern, kind, case)?
            }
        };
        Ok(self.last.insert(built))
    }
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

impl CharFind {
    #[must_use]
    pub const fn key(self) -> char {
        match (self.direction, self.stop) {
            (Direction::Forward, CharFindStop::On) => 'f',
            (Direction::Backward, CharFindStop::On) => 'F',
            (Direction::Forward, CharFindStop::Before) => 't',
            (Direction::Backward, CharFindStop::Before) => 'T',
        }
    }

    #[must_use]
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
pub enum Continuation {
    /// `g` `Z` `z` `]` `[` のあとで、続きのキーを待つ（続きのキーはキーの割り当ての表で引く）
    Lead(Lead),
    /// オペレータや Visual モードのあとの `i` / `a`
    TextObject(Scope),
    /// `r` `f` などのあとで、次の 1 文字を待つ
    Char(CharCommand),
    /// `zq` のあとで、どの一致にカーソルを置くかの検索のキー（`n` `N` `*` `#` `gn`）を待つ
    PlaceAtMatches(MatchesKeyWait),
}

/// `zq` のあとの待ち（[`Continuation::PlaceAtMatches`]）が、どこまで打ったか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatchesKeyWait {
    /// `zq` だけ
    First,
    /// `zqg`（`gn` の `n` を待つ）
    AfterG,
}

/// 入力途中のキー（`2d3` `dg` `di` `"a2` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pending {
    /// `"a` などで選んだレジスタ（オペレータ・`p` `P` が使う）
    pub register: Option<RegisterName>,
    pub count: Option<usize>,
    /// オペレータと、その前に入力した回数
    pub operator: Option<(Operator, Option<usize>)>,
    /// オペレータのあとの `v` `V` `Ctrl-V` で決めた範囲の形（次のモーション・テキストオブジェクトの範囲を
    /// 文字・行・矩形にする。Neovim の `motion_force`）
    pub force: Option<VisualKind>,
    pub continuation: Option<Continuation>,
}

impl Pending {
    pub fn is_idle(&self) -> bool {
        *self == Self::default()
    }

    /// ステータスバーに出す入力途中のキー（例: `2d`）
    pub fn keys_typed(&self) -> String {
        let mut result = String::new();
        if let Some(register) = self.register {
            result.push('"');
            result.push(register.key());
        }
        if let Some((operator, count)) = self.operator {
            result.extend(count.map(|count| count.to_string()));
            result.push_str(operator.key());
        }
        match self.force {
            Some(VisualKind::Char) => result.push('v'),
            Some(VisualKind::Line) => result.push('V'),
            Some(VisualKind::Block) => result.push_str("^V"),
            None => {}
        }
        result.extend(self.count.map(|count| count.to_string()));
        match self.continuation {
            Some(Continuation::Lead(lead)) => result.push_str(lead.key()),
            Some(Continuation::TextObject(Scope::Inner)) => result.push('i'),
            Some(Continuation::TextObject(Scope::Around)) => result.push('a'),
            Some(Continuation::Char(CharCommand::Replace)) => result.push('r'),
            Some(Continuation::Char(CharCommand::Find(find))) => result.push(find.key()),
            Some(Continuation::Char(CharCommand::SetMark)) => result.push('m'),
            Some(Continuation::Char(CharCommand::JumpMark(MarkJump::Line))) => result.push('\''),
            Some(Continuation::Char(CharCommand::JumpMark(MarkJump::Exact))) => result.push('`'),
            Some(Continuation::Char(CharCommand::Record)) => result.push('q'),
            Some(Continuation::Char(CharCommand::Play)) => result.push('@'),
            Some(Continuation::Char(CharCommand::Register)) => result.push('"'),
            Some(Continuation::PlaceAtMatches(MatchesKeyWait::First)) => result.push_str("zq"),
            Some(Continuation::PlaceAtMatches(MatchesKeyWait::AfterG)) => result.push_str("zqg"),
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

impl Register {
    /// ほかのアプリでコピーされた文字列をレジスタにするときの形（末尾が改行なら行単位）
    #[must_use]
    pub fn from_clipboard(text: &str) -> Self {
        let kind = if text.ends_with('\n') {
            RegisterKind::Linewise
        } else {
            RegisterKind::Charwise
        };
        Self {
            text: text.to_string(),
            kind,
        }
    }

    /// `"A` などで後ろに足す（Vim と同じ）。どちらかが行単位なら、行単位にして行の区切りをそろえる
    /// （文字単位の `foo` に行単位の `bar` を足すと `foo\nbar\n`）。矩形なら行として並べる
    #[must_use]
    pub fn appended(self, more: Self) -> Self {
        let lines = |mut text: String| {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text
        };
        match (self.kind, more.kind) {
            (RegisterKind::Linewise, _) | (_, RegisterKind::Linewise) => Self {
                text: lines(self.text) + &lines(more.text),
                kind: RegisterKind::Linewise,
            },
            (RegisterKind::Blockwise, _) | (_, RegisterKind::Blockwise) => Self {
                text: format!("{}\n{}", self.text, more.text),
                kind: RegisterKind::Blockwise,
            },
            (RegisterKind::Charwise, RegisterKind::Charwise) => Self {
                text: self.text + &more.text,
                kind: RegisterKind::Charwise,
            },
        }
    }
}

/// レジスタの名前（`"` のあとの 1 文字）。
///
/// 読むだけのレジスタのうち `"#` `"=` は持たない（[`RegisterName::Unsupported`]。貼らずに E354 を知らせる。
/// 別のものを貼らない）。Vim にもない名前は [`RegisterName::parse`] が `None` を返し、Vim と同じく `"` ごと捨てる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegisterName {
    /// `""`（名前のないレジスタ。読むときは前置きなしと同じ。書くときは `"0` にも書き、`"-` には書かない。
    /// Neovim と同じ）
    Unnamed,
    /// `"a`〜`"z`
    Named(char),
    /// `"A`〜`"Z`: 小文字のレジスタの後ろに足す（読むときは小文字と同じ）。中身は小文字
    Append(char),
    /// `"0`: 最後に名前を付けずにヤンクしたもの
    Yanked,
    /// `"1`〜`"9`（中身は `'1'`〜`'9'`）: 消したもの（`"1` が新しい。[`Removal`]）
    Numbered(char),
    /// `"-`: 名前を付けずに 1 行の中から消したもの（[`Removal`]）
    SmallDelete,
    /// `"_`: 何も覚えない（名前のないレジスタも変えない）
    BlackHole,
    /// `"+` `"*`: OS のクリップボード（zz は 1 つだけなので `*` も同じ）
    Clipboard,
    /// 読むだけのレジスタ（中身は名前の文字）: `".` 最後に入力したもの、`":` 最後に確定した Ex コマンド、
    /// `"/` 最後の検索のパターン、`"%` ファイルの名前。書けない（ヤンク・削除は鳴らして何もせず、変更は
    /// 消さずに入力を始める。Neovim と同じ）
    ReadOnly(char),
    /// Vim にはあるが zz が持たないレジスタ（`"#` `"=`）。貼るときは E354 を知らせて何もしない。
    /// 書くときは E354 を知らせて、名前を付けなかったときと同じに書く（消したものを失わない）
    Unsupported(char),
}

impl RegisterName {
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

/// レジスタの中身。
///
/// 名前のないレジスタ（`""`）は、Vim と同じく最後に書いたレジスタの中身（`"ayy` のあとの `p` は `a` を貼る）。
/// `"_` 以外のどの名前に書いても、名前のないレジスタも同じ中身になる
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Registers {
    pub unnamed: Option<Register>,
    /// `"0`
    pub yanked: Option<Register>,
    /// `"1`〜`"9`（`"1` が先頭）
    pub numbered: [Option<Register>; 9],
    /// `"-`
    pub small_delete: Option<Register>,
    /// `"a`〜`"z`
    pub named: std::collections::BTreeMap<char, Register>,
    /// `"+`: OS のクリップボードの、最後に知っている中身（自分で書いたもの・Shell が知らせたもの）。
    /// これと違う中身を知らされたら、ほかでコピーされたとみなして名前のないレジスタにも入れる
    pub clipboard: Option<Register>,
    /// Vim の外（アプリのコピー・カットのキーとメニュー）で写した Visual モードの選択を、Vim のキーで写したときの
    /// 形（文字列と種類）にしたもの（[`Self::selection_copied`]）。次に知らされたクリップボードの中身が同じ文字列なら、
    /// この種類で入れる（矩形を矩形で貼る）。違えば捨てる
    pub copied_selection: Option<Register>,
}

/// レジスタに入れた文字列の出どころ（`"0` に入るのはヤンクだけ。`vim.clipboard = "yank"` ではヤンクだけ
/// クリップボードに書く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Yank,
    /// 削除・変更・Visual モードの貼り付けで置き換えた文字列
    Delete(Removal),
}

/// 消した文字列を、番号のレジスタと `"-` のどちらに入れるか（Neovim の `op_delete`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removal {
    /// 行単位か、行をまたいで消した（`"-` には入れない）
    pub lines: bool,
    /// `"1` に入れ、番号のレジスタを 1 つずつずらす（`"9` は消える）。行単位・行をまたいで消したものと、
    /// `%` `(` `)` `{` `}` `` ` `` `/` `?` `n` `N` `*` `#` で消したもの（Vi と同じ）
    pub numbered: bool,
}

impl Removal {
    /// 行単位か行をまたいで消した
    pub const LINES: Self = Self {
        lines: true,
        numbered: true,
    };

    /// 1 行の中から消した。`numbered` は `"1` にも入れる（`%` などで消した）か
    #[must_use]
    pub const fn in_line(numbered: bool) -> Self {
        Self {
            lines: false,
            numbered,
        }
    }

    /// 行単位か、消した文字列 `text` が行をまたぐなら [`Self::LINES`]、でなければ [`Self::in_line`]
    #[must_use]
    pub fn of(linewise: bool, text: &str, numbered: bool) -> Self {
        if linewise || text.contains('\n') {
            Self::LINES
        } else {
            Self::in_line(numbered)
        }
    }
}

/// 番号のレジスタ（`'1'`〜`'9'`）の、[`Registers::numbered`] での位置
fn slot(digit: char) -> Option<usize> {
    let number = usize::try_from(digit.to_digit(10)?).ok()?;
    number.checked_sub(1)
}

impl Registers {
    /// `name`（`None` は前置きなし）のレジスタの中身。`"_` は何も持たない
    #[must_use]
    pub fn get(&self, name: Option<RegisterName>) -> Option<&Register> {
        match name {
            None | Some(RegisterName::Unnamed) => self.unnamed.as_ref(),
            Some(RegisterName::Named(letter) | RegisterName::Append(letter)) => {
                self.named.get(&letter)
            }
            Some(RegisterName::Yanked) => self.yanked.as_ref(),
            Some(RegisterName::Numbered(digit)) => self.numbered.get(slot(digit)?)?.as_ref(),
            Some(RegisterName::SmallDelete) => self.small_delete.as_ref(),
            Some(
                RegisterName::BlackHole | RegisterName::ReadOnly(_) | RegisterName::Unsupported(_),
            ) => None,
            Some(RegisterName::Clipboard) => self.clipboard.as_ref(),
        }
    }

    /// ヤンク・削除（`taken`）した `register` を `name` に書く（Neovim と同じ）:
    /// - 前置きなし: ヤンクなら `"0` に。設定（`sync`）がつなぐと決めていれば OS のクリップボードにも
    ///   （[`ClipboardSync::Yank`] はヤンクだけ）
    /// - `""`: `"0` に（消したものも）。クリップボードは前置きなしと同じ
    /// - `"a`: `a` に（`"0` とクリップボードは変えない）。`"A` は `a` の後ろに足す
    /// - `"0` `"1`〜`"9` `"-`: そのレジスタに
    /// - `"+`: クリップボードに（`sync` に関わらず）
    /// - `"_` と読むだけのレジスタ（`".` など。オペレータは書く前に断る）: どこにも書かない（番号のレジスタも
    ///   ずらさない）
    /// - zz が持たない名前（`"#` など）: 前置きなしと同じ
    ///
    /// 消したものは、名前に関わらず（`"_` を除く）、[`Removal::numbered`] なら番号のレジスタをずらして `"1` に入れ、
    /// 前置きなしで 1 行の中から消したなら `"-` にも入れる。名前のないレジスタは最後に書いたものと同じ中身
    /// （`"A` で足したなら足したあとの `a`）。OS のクリップボードに書くなら、その中身を返す
    pub fn write(
        &mut self,
        name: Option<RegisterName>,
        register: Register,
        taken: Taken,
        sync: ClipboardSync,
    ) -> Option<Register> {
        let mut copied = None;
        let mut stored = match name {
            Some(RegisterName::BlackHole | RegisterName::ReadOnly(_)) => return None,
            None | Some(RegisterName::Unnamed | RegisterName::Unsupported(_)) => {
                if taken == Taken::Yank || name == Some(RegisterName::Unnamed) {
                    self.yanked = Some(register.clone());
                }
                let sync = match sync {
                    ClipboardSync::Always => true,
                    ClipboardSync::Yank => taken == Taken::Yank,
                    ClipboardSync::Never => false,
                };
                if sync {
                    copied = Some(register.clone());
                }
                register.clone()
            }
            Some(RegisterName::Named(letter)) => {
                self.named.insert(letter, register.clone());
                register.clone()
            }
            Some(RegisterName::Append(letter)) => {
                let joined = match self.named.remove(&letter) {
                    Some(old) => old.appended(register.clone()),
                    None => register.clone(),
                };
                self.named.insert(letter, joined.clone());
                joined
            }
            Some(RegisterName::Yanked) => {
                self.yanked = Some(register.clone());
                register.clone()
            }
            Some(RegisterName::Numbered(digit)) => {
                if let Some(slot) = slot(digit).and_then(|slot| self.numbered.get_mut(slot)) {
                    *slot = Some(register.clone());
                }
                register.clone()
            }
            Some(RegisterName::SmallDelete) => {
                self.small_delete = Some(register.clone());
                register.clone()
            }
            Some(RegisterName::Clipboard) => {
                copied = Some(register.clone());
                register.clone()
            }
        };
        if let Taken::Delete(removal) = taken {
            if removal.numbered {
                self.numbered.rotate_right(1);
                self.numbered[0] = Some(register.clone());
                // `"A` で足したなら、名前のないレジスタは足したあとの `a` のまま
                if !matches!(name, Some(RegisterName::Append(_))) {
                    stored = register.clone();
                }
            }
            if !removal.lines && matches!(name, None | Some(RegisterName::Unsupported(_))) {
                self.small_delete = Some(register.clone());
                stored = register;
            }
        }
        if let Some(copied) = &copied {
            self.clipboard = Some(copied.clone());
        }
        self.unnamed = Some(stored);
        copied
    }

    /// Shell が読んだ OS のクリップボードの中身。最後に知っている中身と違えば `"+` に入れ、
    /// クリップボードとつなぐ設定（`sync` が [`ClipboardSync::Never`] 以外）なら、`p` で貼れるよう
    /// 名前のないレジスタにも入れる
    pub fn clipboard_read(&mut self, text: &str, sync: ClipboardSync) {
        let copied = self.copied_selection.take();
        if self
            .clipboard
            .as_ref()
            .is_some_and(|known| known.text == text)
        {
            return;
        }
        if text.is_empty() {
            self.clipboard = None;
            return;
        }
        let register = copied
            .filter(|copied| copied.text == text)
            .unwrap_or_else(|| Register::from_clipboard(text));
        if sync != ClipboardSync::Never {
            self.unnamed = Some(register.clone());
        }
        self.clipboard = Some(register);
    }

    /// Vim の外（アプリのコピー・カット）で Visual モードの選択を写す: `register` は、その選択を Vim のキーで写した
    /// ときの文字列と種類。エディタコンポーネントが書いたクリップボードを次に読んだとき（[`Self::clipboard_read`]）に
    /// 使う（書いた直後には読まないので、ここでは覚えるだけ）
    pub fn selection_copied(&mut self, register: Register) {
        self.copied_selection = Some(register);
    }

    /// `:reg` に並べる中身（`""` `"0` `"1`〜`"9` `"a`〜`"z` `"-` `"+` の順。Neovim と同じ。空のものは出さない）。
    /// `names` が空でなければ、そこに書いた名前だけ（`:reg a0`）
    #[must_use]
    pub fn listing(&self, names: &str) -> Vec<(char, UserText)> {
        let wanted = |key: char| names.is_empty() || names.contains(key);
        let mut shown = Vec::new();
        let mut add = |key: char, register: Option<&Register>| {
            if let Some(register) = register
                && wanted(key)
            {
                shown.push((key, register.text.as_str().into()));
            }
        };
        add('"', self.unnamed.as_ref());
        add('0', self.yanked.as_ref());
        for (digit, register) in ('1'..='9').zip(&self.numbered) {
            add(digit, register.as_ref());
        }
        for (letter, register) in &self.named {
            add(*letter, Some(register));
        }
        add('-', self.small_delete.as_ref());
        add('+', self.clipboard.as_ref());
        shown
    }
}

/// `.` で繰り返す直前の変更。Normal モードで押したキーと、続けて Insert モードで入力した文字列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastChange {
    pub keys: Vec<KeyInput>,
    /// Insert モードで、`Ctrl-R` で貼るまでに打った文字列（[`ReplayStep::Typed`]）と、貼ったキー
    /// （[`ReplayStep::Key`]。`.` で打ち直し、レジスタを読み直す。Neovim と同じ）。`inserted` はそのあとに打った文字列
    pub pieces: Vec<ReplayStep>,
    pub inserted: Option<String>,
}

/// 最後に入力したもの（`".`。Neovim の `get_last_insert`）。Insert モードを抜けるときに、`.` で繰り返す入力と
/// 同じ形で覚える（[`LastChange::pieces`] と [`LastChange::inserted`]。置換モード（`R`）は上書きした文字列、`r{char}` は
/// その 1 文字）。回数の分は含めない（`3ixy<Esc>` は `xy`）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inserted {
    pub pieces: Vec<ReplayStep>,
    pub text: String,
}

impl Inserted {
    /// 入力した文字列（`Ctrl-R Ctrl-O` などのキーは除く。`:reg` とキーガイドで見せる）
    #[must_use]
    pub fn flat(&self) -> String {
        let mut text = String::new();
        for piece in &self.pieces {
            if let ReplayStep::Typed(typed) = piece {
                text.push_str(typed);
            }
        }
        text.push_str(&self.text);
        text
    }
}

/// 読むだけのレジスタ（[`RegisterName::ReadOnly`]）を並べる順（`:reg` とキーガイド。Neovim と同じ）
pub const READ_ONLY_REGISTERS: [char; 4] = ['.', ':', '%', '/'];

impl Memory {
    /// 読むだけのレジスタ `key` の中身: `".` は入力した文字列、`":` は Ex コマンド、`"/` は Vim の書き方の
    /// パターン（[`LastSearch::vim_pattern`]）、`"%` は `file_name`。まだなければ `None`
    #[must_use]
    pub fn read_only_register(&self, key: char, file_name: Option<&str>) -> Option<String> {
        match key {
            '.' => self.last_inserted.as_ref().map(Inserted::flat),
            ':' => self.last_ex.clone(),
            '/' => self.last_search.as_ref().map(LastSearch::vim_pattern),
            '%' => file_name.map(str::to_string),
            _ => None,
        }
    }
}

/// 記録中の変更
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeRecording {
    pub keys: Vec<KeyInput>,
    /// Insert モードに入った位置（`Ctrl-R` で貼ったら、貼ったものの後ろ）
    pub insert_start: Option<usize>,
    /// Insert モードで、`Ctrl-R` で貼るまでに打った文字列と、貼ったキー（[`LastChange::pieces`]）
    pub pieces: Vec<ReplayStep>,
    /// ヤンク以外のオペレータを当てたか、Normal モードで貼った（`p` `P` `gp` `gP`）。テキストが変わらなくても
    /// 直前の変更になる（字下げのない行の `<<` のあとの `.` は `<<`、空のレジスタの `"bp` のあとの `.` は `"bp`。
    /// Vim と同じ）
    pub operated: bool,
    /// Insert・置換モードの途中で、Vim の外でカーソルが動いた・`Ctrl-O` のコマンドから戻ったあとに始め直した記録。
    /// 確定しても、置いたカーソルでは繰り返さない（記録は動いたあとの分だけで、置いたカーソルに半端に入る）
    pub resumed: bool,
    /// Visual モードで打ったキーを記録に残すか（[`VisualKeys`]）
    pub visual_keys: VisualKeys,
}

/// Visual モードの選択に当てた変更を `.` で繰り返すとき、選択をどう作り直すか（Neovim 0.13 の `visual-repeat`）。
///
/// Neovim 0.13 の `.` は、選択を作ったキーとオペレータを今のカーソルで打ち直す（`viwd` の `.` は、長さによらず
/// カーソルの下の語を消す）。打ち直せないもので選択を作った・変えたときだけ、`1v` と同じく同じ大きさを選び直す
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VisualKeys {
    /// Visual モードのキーを残さない: Visual モードではキーごとに記録を始め直し、オペレータを当てたら、同じ大きさを
    /// 選び直すキーを頭に足す。打ち直せないもの（`gv`・画面送り・マウス・ラベルジャンプ・マクロ）で選択を作った・
    /// 変えたとき、Vim の外で Visual モードに入ったときと、Visual モードの外で始めた変更
    #[default]
    SameSize,
    /// Visual モードに入ったキー（前に打った回数も）から記録を続けている。`command` は、今のコマンドのキーが記録の
    /// どこから始まるか（鳴らして何も動かさなかったコマンドと、マクロの記録の `q` などは、そこから後ろを捨てる）
    Typed { command: usize },
}

/// マクロ（`q` で記録し、`@` で再生する）の 1 歩。
///
/// Insert モードで打った文字はエディタが入れて Vim には届かないので、キーではなく、抜けるときに
/// 入力した文字列として残す（`.` と同じ）。コマンドラインも、打った文字ではなく確定した文字列で残す
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayStep {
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
    pub steps: Vec<ReplayStep>,
    /// 記録中に Insert モードに入った位置（抜けるときに入力した文字列を読む）
    pub insert_start: Option<usize>,
}

/// 直前の検索
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastSearch {
    pub pattern: String,
    pub direction: Direction,
    pub smart_case: SmartCase,
    /// 一致する所を強調表示するか（Vim の 'hlsearch'。`:noh` で消え、次に探すとまた出る）
    pub highlight: Highlight,
    /// パターンをどう作ったか（`"/` を Vim の書き方で返すため）
    pub source: SearchSource,
}

/// 検索のパターンをどう作ったか（[`LastSearch::vim_pattern`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchSource {
    /// `/` `?` `:s` `:g` で打った
    #[default]
    Typed,
    /// `*` `#`（単語全体）
    Word,
    /// `g*` `g#`（単語の一部も）
    WordPart,
    /// Visual モードの `*` `#`（選んだ文字列）
    Selection,
}

/// `*` `#` のパターン（`(?-u:\b)word(?-u:\b)`。[`SmartCase::Ignored`]）の境目の書き方
const WORD_BOUNDARY: &str = r"(?-u:\b)";

impl LastSearch {
    /// `"/` の中身: パターン。`*` `#` `g*` `g#` と Visual モードの `*` `#` で探したものは、zz の正規表現から
    /// Neovim が作るパターンに戻す: `*` `#` `g*` `g#` は探す文字列の `/ . * ~ [ ^ $ \` の前に `\` を付け、
    /// `*` `#` は語の文字（記号でも空白でもない文字。漢字なども）で始まれば `\<`、終われば `\>` で囲む
    /// （記号の並びは囲まない）。Visual モードの `*` `#` は `\V` のあとに選んだ文字列（`\` は `\\`、改行は `\n`。
    /// 区切りの `/` `?` はそのまま。Neovim の既定の割り当て）。そのあとの `/` Enter で探し直したものも同じ
    #[must_use]
    pub fn vim_pattern(&self) -> String {
        let escaped = match self.source {
            SearchSource::Typed => return self.pattern.clone(),
            SearchSource::Word => self
                .pattern
                .strip_prefix(WORD_BOUNDARY)
                .and_then(|rest| rest.strip_suffix(WORD_BOUNDARY))
                .unwrap_or(&self.pattern),
            SearchSource::WordPart | SearchSource::Selection => &self.pattern,
        };
        // `regex::escape` で付けた `\` を外す
        let mut plain = String::new();
        let mut chars = escaped.chars();
        while let Some(ch) = chars.next() {
            plain.push(if ch == '\\' {
                chars.next().unwrap_or(ch)
            } else {
                ch
            });
        }
        match self.source {
            SearchSource::Word | SearchSource::WordPart => {
                let mut pattern = String::new();
                for ch in plain.chars() {
                    if r"/.*~[^$\".contains(ch) {
                        pattern.push('\\');
                    }
                    pattern.push(ch);
                }
                if self.source == SearchSource::Word {
                    if plain.chars().next().is_some_and(CharClass::is_keyword) {
                        pattern.insert_str(0, r"\<");
                    }
                    if plain.chars().next_back().is_some_and(CharClass::is_keyword) {
                        pattern.push_str(r"\>");
                    }
                }
                pattern
            }
            SearchSource::Selection => {
                let mut pattern = String::from(r"\V");
                for ch in plain.chars() {
                    match ch {
                        '\n' => pattern.push_str(r"\n"),
                        '\\' => pattern.push_str(r"\\"),
                        _ => pattern.push(ch),
                    }
                }
                pattern
            }
            SearchSource::Typed => plain,
        }
    }
}

/// 検索のパターンの後ろに付けたオフセット（`/foo/e+1` の `e+1`。Vim の `:help search-offset`）。
/// 既定（どれもなし）は一致の始まり
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SearchOffset {
    /// 行のオフセット（`/foo/+1` `/foo/-`）: 一致の行から [`Self::amount`] 行の行頭へ。行単位のモーションになる
    pub line: bool,
    /// 一致の終わり（最後の文字）から数える（`e`）。包含的なモーションになる
    pub end: bool,
    /// 一致から動く文字数（行のオフセットなら行数）。負なら前へ。行末の改行は数えない
    pub amount: isize,
}

/// 直前の検索の一致を強調表示するか。検索（`/` `?` `n` `N` `*` `#`、`:s` `:g` `:v`）で出し、
/// `:nohlsearch` で消す。消したあとも、次に探すまでは消したまま（Neovim の `v:hlsearch` と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Highlight {
    Shown,
    Hidden,
}

/// smartcase（パターンに大文字があれば大文字小文字を区別する）を使うか。`*` `#` と、そのあとの `n` は
/// 使わない（カーソルの単語の大文字は、打って選んだものではないため。Vim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartCase {
    Applies,
    Ignored,
}

/// `U` で戻す行（Neovim の `b_u_line_ptr` `b_u_line_lnum` `b_u_line_colnr`）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineUndo {
    pub saved: Option<SavedLine>,
    /// Insert / 置換モードで、次にテキストを変えるときに行を覚えるか（入ったときと、矢印で動いたあと。Neovim の
    /// `ins_need_undo` と `arrow_used`）
    pub on_next_change: bool,
    /// 脱出シーケンス（`jk`）の 1 文字目を打つ前に行を覚えたなら、その前の覚え。続けて抜けたら、打たなかった
    /// ことになるので戻す
    pub before_escape: Option<Remembered>,
}

/// 覚えていた行（なければ `None`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered(pub Option<SavedLine>);

/// 1 行だけを変えたときに覚えた、変える前の行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedLine {
    /// 行番号。あとで上に行を足したり消したりしても動かさない（Neovim と同じく、`U` はその番号の行を戻す）
    pub line: usize,
    pub text: String,
    /// `U` のあとのカーソルの列（行頭からのバイト数）。覚えたときのカーソルの列
    pub column: usize,
}

/// モードをまたいで覚えておくもの
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Memory {
    pub registers: Registers,
    /// `;` `,` で繰り返す `f` `t` と文字
    pub last_find: Option<(CharFind, char)>,
    pub last_change: Option<LastChange>,
    pub last_search: Option<LastSearch>,
    /// `/` `?` で付けたオフセット（`n` `N` も使う）。パターンを打ち直すと付け直し（なければ外す）、`*` `#` でも外す。
    /// `:s` などで変えたパターンにも使う（Vim と同じ）
    pub search_offset: SearchOffset,
    /// 直前の Visual モードの選択（`gv` と `:'<,'>` で使う）
    pub last_visual: Option<LastVisual>,
    /// 回数付きの `v` `V` `Ctrl-V` が選び直す大きさ（[`Reselect`]）
    pub reselect: Option<Reselect>,
    /// `j` `k` `G` などで保ちたい列（見た目の列。Neovim の `curswant`）
    pub desired_column: Option<DisplayColumn>,
    pub recording: Option<ChangeRecording>,
    /// `m` で付けた印（`a`〜`z`）と、飛ぶ前の位置の印 `'`（`''`）・最後に Insert モードを抜けた位置の印 `^`
    pub marks: std::collections::BTreeMap<char, Mark>,
    /// 飛ぶ前の位置を覚えた順に並べたもの（`Ctrl-O` `Ctrl-I` でたどる）。`''` を覚える所で一緒に覚える
    pub jumps: super::jumplist::JumpList,
    /// `c` に文のモーション・テキストオブジェクト（`c)` `cas`）を当てて Insert モードに入ったときの、1 つ前の
    /// `''`。Insert モードを抜けたあとのカーソルが `''` と同じなら、`''` をこれに戻す（Neovim の `w_prev_pcmark`。
    /// Neovim は `c` の Insert モードを済ませてから `checkpcmark` する）。元に戻す・やり直すも、戻したあとのカーソルを
    /// エディタが置くので、置いたと知らせを受けてから同じように決める
    pub previous_context: Option<Mark>,
    /// `:&` で繰り返す直前の置換
    pub last_substitute: Option<super::ex::Substitute>,
    /// 前の置換文字列（`:s` の置換文字列の `~`）。`~` を広げたあとの、Vim の書き方のままの文字列。
    /// まだなければ空（`~` は何も入れない。Neovim と同じ）
    pub previous_replacement: String,
    pub case: CaseOptions,
    /// 記録中のマクロ（`qa` 〜 `q`）
    pub macro_recording: Option<MacroRecording>,
    /// 記録したマクロ（レジスタの名前 `a`〜`z` ごと）
    pub macros: std::collections::BTreeMap<char, Vec<ReplayStep>>,
    /// 最後に再生したマクロ（`@@`。`:` なら直前の Ex コマンド）
    pub last_macro: Option<char>,
    /// 直前に確定した Ex コマンド（`@:` で繰り返す。`":` で読む）
    pub last_ex: Option<String>,
    /// 最後に入力したもの（`".` で読む。[`Inserted`]）
    pub last_inserted: Option<Inserted>,
    /// `gq` `gw` で整形する幅（Vim の 'textwidth'。`:set tw`。0 なら [`crate::vim::format::DEFAULT_TEXT_WIDTH`]）
    pub text_width: usize,
    /// `U` で戻す行
    pub line_undo: LineUndo,
    /// 最後に組み立てたパターン（`:s` `:g` と検索で使い回す）
    pub built_pattern: BuiltPattern,
    /// 置いたカーソル（`Q`・Visual の `Q`）。テキストの編集に追従する
    pub placed: PlacedCursors,
    /// 前の組（`Ctrl-L` で消した置いたカーソルと主のカーソル。`gQ` で戻す）
    pub last_placed: Option<LastPlaced>,
    /// 今の変更を始めたときの主のカーソル（Normal モードで打ちかけのないキーを受けた所。編集に追従する）。そこに
    /// 置いたカーソルがあったときだけ覚える。そのカーソルは主のカーソルと一緒に動いたものとし、変更を繰り返さずに、
    /// 変更のあとの主のカーソルの所へ移す
    pub cascade_origin: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// 使い回したパターンは、毎回組み立てたものと同じ（同じパターン・種類・大文字小文字の扱いで、同じ所に
        /// 一致する。正しくないパターンは同じ誤り）
        #[test]
        fn built_pattern_gives_what_building_every_time_gives(
            requests in prop::collection::vec(
                (
                    prop::sample::select(vec!["a", "A", "a.", "(", "", "^b", "ß", "K"]),
                    prop::bool::ANY,
                    prop::bool::ANY,
                ),
                1..20,
            ),
        ) {
            let mut built = BuiltPattern::default();
            let sample = "a A a. ab ß SS ss K \u{212A} k\nb B";
            for (pattern, regex, sensitive) in requests {
                let kind = if regex { PatternKind::Regex } else { PatternKind::Literal };
                let case = if sensitive {
                    CaseSensitivity::Sensitive
                } else {
                    CaseSensitivity::Insensitive
                };
                let fresh = Pattern::new(pattern, kind, case);
                match (built.build(pattern, kind, case), fresh) {
                    (Ok(reused), Ok(fresh)) => {
                        prop_assert_eq!(reused, &fresh);
                        prop_assert_eq!(reused.find_all(sample), fresh.find_all(sample));
                    }
                    (Err(reused), Err(fresh)) => prop_assert_eq!(reused, fresh),
                    (reused, fresh) => prop_assert!(false, "{reused:?} と {fresh:?}"),
                }
            }
        }
    }

    /// 同じパターン・種類・大文字小文字の扱いなら組み立て直さない。どれか 1 つでも違えば組み立て直す
    #[test]
    fn built_pattern_builds_again_only_when_something_differs() {
        let mut built = BuiltPattern::default();
        let requests = [
            ("a", PatternKind::Regex, CaseSensitivity::Insensitive),
            ("a", PatternKind::Regex, CaseSensitivity::Insensitive),
            ("a", PatternKind::Regex, CaseSensitivity::Sensitive),
            ("a", PatternKind::Literal, CaseSensitivity::Sensitive),
            ("b", PatternKind::Literal, CaseSensitivity::Sensitive),
            ("b", PatternKind::Literal, CaseSensitivity::Sensitive),
        ];
        let builds: Vec<usize> = requests
            .iter()
            .map(|&(pattern, kind, case)| {
                built.build(pattern, kind, case).unwrap();
                built.builds
            })
            .collect();
        assert_eq!(builds, [1, 1, 2, 3, 4, 4]);
        // 正しくないパターンは控えない（前に組み立てたものも捨てる）
        assert!(
            built
                .build("(", PatternKind::Regex, CaseSensitivity::Sensitive)
                .is_err()
        );
        built
            .build("b", PatternKind::Literal, CaseSensitivity::Sensitive)
            .unwrap();
        assert_eq!(built.builds, 6);
    }

    /// 覚えているものを比べるときは、控えたパターンを比べない
    #[test]
    fn memories_are_equal_whatever_pattern_was_built() {
        let mut memory = Memory::default();
        memory
            .built_pattern
            .build("a", PatternKind::Regex, CaseSensitivity::Sensitive)
            .unwrap();
        assert_eq!(memory, Memory::default());
    }

    #[test]
    fn mode_names_are_distinct_and_visual_modes_are_marked() {
        let modes = [
            ModeKind::Normal,
            ModeKind::Insert,
            ModeKind::Visual,
            ModeKind::VisualLine,
            ModeKind::VisualBlock,
            ModeKind::CommandLine,
            ModeKind::Replace,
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
        let typing: Vec<_> = modes.into_iter().filter(|mode| mode.types_text()).collect();
        assert_eq!(typing, [ModeKind::Insert, ModeKind::Replace]);
    }

    #[test]
    fn case_conversion_follows_the_operator() {
        assert_eq!(Operator::Lowercase.convert_case("AbC"), "abc");
        assert_eq!(Operator::Uppercase.convert_case("AbC"), "ABC");
        assert_eq!(Operator::ToggleCase.convert_case("AbC"), "aBc");
        // 1 文字どうし（`:s` の `\U` と同じ。`ß` は `SS` ではなく `ẞ`）
        assert_eq!(Operator::ToggleCase.convert_case("ß"), "ẞ");
        // rot13 は ASCII の英字だけ
        assert_eq!(
            Operator::Rot13.convert_case("Hello, Zz! éß 語"),
            "Uryyb, Mm! éß 語"
        );
    }

    proptest! {
        /// ASCII なら、大文字小文字の入れ替えを 2 回すると元に戻る
        #[test]
        fn toggle_case_twice_is_identity_for_ascii(text in "[a-zA-Z0-9 _.-]{0,30}") {
            let toggle = |text: &str| Operator::ToggleCase.convert_case(text);
            prop_assert_eq!(toggle(&toggle(&text)), text);
        }

        /// rot13 を 2 回すると元に戻る
        #[test]
        fn rot13_twice_is_identity(text in "\\PC{0,30}") {
            let rot13 = |text: &str| Operator::Rot13.convert_case(text);
            prop_assert_eq!(rot13(&rot13(&text)), text);
        }
    }
}
