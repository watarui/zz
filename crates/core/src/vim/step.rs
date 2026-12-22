//! コマンドを当てた結果の値（`Step`）: テキストの変え方・当てたあとの位置とモード・Vim が覚えること・Shell に
//! 頼むもの。
//!
//! `execute` が作り、`machine` が当てる。値で返すので、読み取り専用のタブでの断り方（編集があれば当てない）・`.`
//! （編集のあったコマンドを覚える）・マクロ（失敗で止める）を、返ってきた値を見るだけで書ける。

use std::cmp::Reverse;
use std::ops::Range;
use std::sync::Arc;

use super::command::{CharFind, Command, CommandLineKind, RegisterName, ScreenPosition};
use super::ex::{AppRequest, Within};
use super::incoming::AskedText;
use super::mark::{JumpList, Mark};
use super::notice::Notice;
use super::register::{Register, RegisterSource};
use super::renumber::MovedLines;
use super::state::Substitution;
use super::state::{
    Awaiting, Caret, CaseOptions, Highlight, LastChange, LastSearch, LastVisual, Mode, Resume,
    SelectionSize, Typing, TypingKind, Vim,
};
use super::text::{DisplayColumn, VimText};
use crate::command::CommandId;
use crate::config::TabWidth;
use crate::key::KeyInput;
use crate::text::{Edit, RopeText, TextSource};
use crate::user_text::UserText;

/// コマンドを当てられなかった（受け付けない・動けない）。わけは持たない（知らせの文面は [`Effect::Notify`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Failed;

/// 呼ぶ側（Shell）に頼むもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// 知らせ（ステータスバーに出す文面）
    Notify(Notice),
    /// OS のクリップボードに書く（行単位のレジスタは改行で終わる）。`from` は、ヤンクした範囲（矩形なら行ごと。消した
    /// ものなら空）。差分の一覧が、写さない行を除くのに使う
    CopyToClipboard {
        text: UserText,
        from: Vec<Range<usize>>,
    },
    /// 表示を行数だけスクロールする（正なら下へ）
    ScrollLines(isize),
    /// カーソルの行を画面の上・真ん中・下に置く（`zt` `zz` `zb`）
    ScrollCursorTo(ScreenPosition),
    /// アプリのコマンドを呼ぶ（キーの表に置いた、Vim の外のコマンド）
    RunApp(CommandId),
    /// コマンドラインを開いた（`text` は、開いたときに入れておく文字列。`'<,'>` など）。`machine` が、キーを
    /// 当てる前と後のモードを比べて出す（流している途中で開いて閉じたものは出さない）
    OpenCommandLine {
        kind: CommandLineKind,
        text: UserText,
    },
    /// コマンドラインを閉じた
    CloseCommandLine,
    /// 保存・閉じる・タブ・表示の設定・外部コマンドを頼む（Ex コマンドと `ZZ` `ZQ` `gt` など）
    App(AppRequest),
    /// テキストを書く頼み（[`AppRequest::writes_text`]）のうち、頼んだあとに、流した残りのキーがテキストを変えたもの。
    /// 今のテキストでなく、頼んだときのテキスト `asked` を書く
    AppAsOf {
        request: AppRequest,
        asked: AskedText,
    },
}

/// コマンドを当てた結果（値）。`execute` は Vim もテキストも書き換えず、これを返す
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Step {
    /// 当たったか（失敗しても、動けた分の位置は入る。マクロはここで止まる）
    pub result: Result<(), Failed>,
    pub change: Change,
    /// 当てたあとのカーソル（Visual なら動く側の端）
    pub place: Place,
    /// 当てたあとのモード（Visual なら動かない側の端も。位置は当てたあとのテキストのもの）
    pub mode: Mode,
    /// 上下に動くときに保つ列
    pub column: Option<DisplayColumn>,
    /// Vim が覚えること（前から順に書く）
    pub remember: Vec<Remember>,
    /// ヤンクした範囲（[`Effect::CopyToClipboard`] の `from`）
    pub yanked: Vec<Range<usize>>,
    /// Shell に頼むもの
    pub effects: Vec<Effect>,
    /// このあと続けて流すもの（`.`・`@a`・`3ix<Esc>` の残り）。前から順に流す
    pub feeds: Vec<Feed>,
    /// 打つモードの途中で、元に戻す段を切るか
    pub seam: Seam,
    /// `:s` が置き換えた（同じ文字列への置き換えも。[`GlobalRun::substituted`]）
    pub substituted: bool,
    /// `:m` で移した行（編集に合わせて印を動かすのに使う）
    pub moved: Option<MovedLines>,
}

/// 続けて流すもの（`machine` の待ち行列に枠として積む）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Feed {
    pub items: Arc<[Queued]>,
    pub rounds: Rounds,
    pub origin: Origin,
    pub on_fail: OnFail,
}

/// 中身を何回流すか
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Rounds {
    /// 回数（`3@a`。中身を回数分は写さない）
    Times(usize),
    /// 行ごとに 1 回（`:g`・範囲付きの `:norm`・行単位の Visual の `@`）。`machine` は、回の頭でその行の頭へ動く。
    /// まだ流していない行の番号は、編集を当てるたびに直す（消えた行は飛ばす）
    Lines(Vec<usize>),
    /// `:g` `:v` の、一致した行ごとに 1 回（[`Self::Lines`] と同じに流し、終わったら [`GlobalRun`] を当てる）
    Global(Vec<usize>, GlobalRun),
}

/// 流している `:g` `:v` の様子。流し終えたとき（中で失敗したときも）に `machine` が当てる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GlobalRun {
    pub inner: GlobalInner,
    /// `:g` が飛ぶ前の位置（`''`）を覚え直す前の `''`。`:g` で動かなかったか、覚え直した行が消えたら、これに戻す
    /// （Neovim の `checkpcmark`）。確かめたら `None` にする
    pub previous: Option<Mark>,
    /// 中の `:s` が置き換えた（終わりに、今の行の最初の空白でない文字へ動く。Neovim の `global_need_beginline`）
    pub substituted: bool,
}

/// `:g` `:v` の中で流すもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GlobalInner {
    Ex,
    /// `:norm` のキー。回ごとに 1 つの `:norm` なので、回の終わりに、上下に動くときに保つ列をカーソルの列で決める。
    /// `''` は、最初の Normal のコマンドのあとで確かめる（どちらも Neovim と同じ）
    Normal,
}

/// 中で失敗したらどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OnFail {
    /// 囲む [`OnFail::SkipRound`] の枠まで全部を捨てる（マクロ・`.`・`:g` の中の Ex）
    StopAll,
    /// この枠の今の回の残りを捨てて、次の回へ進む（`:norm`・行単位の Visual の `@`）。回を終えるたびに、残った
    /// 打ちかけ・打つモード・Visual を抜ける
    SkipRound,
}

/// 流すもの 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Queued {
    /// 打ったときと同じく読むキー
    Key(KeyInput),
    /// parse を通さずに当てるコマンド（`.` と、`.` で選択を作り直すコマンド）
    Command(Command),
    /// Ex コマンドの文字列（`:g` の中の Ex と `@:`）。流すときに、その時点のテキストで読んで当てる
    Ex(Arc<str>, Within),
}

/// 流すものの出どころ（打ったキーは、どれでもない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// マクロ（`@a`）。直前の変更を書き換える。流した回数を数えて、上限で止める
    Macro,
    /// `.` と回数付きの入力の残り（直前の変更と `".` を書き換えない）
    Repeat,
}

/// 打つモードの途中で、元に戻す段を切るか（打ったキーのときだけ切る）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seam {
    Joined,
    /// 編集の前で段を切る（`Ctrl-W` `Ctrl-U`。Neovim の既定の割り当てと同じ。`Ctrl-O` のあとに入り直すときも）
    Cut,
    /// 編集のあとで段を切る（矢印・`Ctrl-O`・外の変更で入力を区切ったとき。そのとき消す触っていない字下げは、前の
    /// 段に入れる。Neovim と同じ）
    CutAfter,
}

/// テキストの変え方
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    None,
    /// 1 つのコマンドの編集（元に戻す 1 段）
    Edits(Edits),
    /// 元に戻す（回数）
    Undo(usize),
    /// やり直す（回数）
    Redo(usize),
}

/// 1 つのコマンドの編集: テキストを変える編集だけを、後ろから当てる順（前の編集の位置がずれない順）に並べたもの。
/// 空にならない（何も変えなければ [`Change::None`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edits(Vec<Edit>);

/// 当てたあとのカーソルの決め方。編集のあとのテキストでしか決まらない位置をデータで持つ。行は、当てたあとの
/// テキストの最後の行までに縮める。どれも、当てたあとのテキストの文字（書記素）の頭に寄せる。Normal モードなら、
/// 当てたあとに置ける所へも寄せる（改行の上に置かない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// この位置（編集の前の方にあり、編集で動かない位置か、編集の後の位置）
    At(usize),
    /// この位置の前の文字（貼った最後の文字）
    Before(usize),
    FirstNonBlank {
        line: usize,
    },
    LineStart {
        line: usize,
    },
    /// 行の見た目の列
    Column {
        line: usize,
        column: DisplayColumn,
    },
    /// 行頭からのバイト数
    Bytes {
        line: usize,
        column: usize,
    },
    /// 戻した・やり直した変更の頭（`u` `Ctrl-R`）
    Change,
}

/// Vim が覚えること。レジスタを `Memory` の写しで返さないのは、大きなヤンクをキーのたびに写さないため
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Remember {
    Register {
        name: Option<RegisterName>,
        register: Register,
        source: RegisterSource,
    },
    /// `a`〜`z` の印
    Mark(char, Mark),
    /// `''`
    Context(Mark),
    /// ジャンプリストの末尾に足す（飛ぶ前の位置）
    Jump(Mark),
    /// たどったあとのジャンプリスト（`Ctrl-O` `Ctrl-I`。詰めたものを丸ごと）
    Jumps(JumpList),
    /// `;` `,` のための最後の `f` `t`
    Find(CharFind, char),
    /// `gv` と `'<` `'>` のための最後の選択
    Visual(LastVisual),
    /// 回数付きの `v` `V` `Ctrl-V` のための、オペレータを当てた選択の大きさ
    Size(SelectionSize),
    /// 直前の変更（`.`）
    Change(LastChange),
    /// 今の Visual の選択を作り直すもの（[`super::state::Memory::reselect`]）の後ろに足す
    Reselect(Vec<Queued>),
    /// `".`（最後に入れた文字列）
    Inserted(String),
    /// `gi` で入る所
    InsertMark(Mark),
    /// 打つモードの記録（[`super::state::Memory::typing_keys`]）に、このキーを足す
    Key(KeyInput),
    /// 打つモードの記録を空にする（入ったとき・入力を区切ったとき）
    ResetKeys,
    /// マクロの記録を始める（大文字は後ろに足す）
    Record(RegisterName),
    StopRecording,
    /// `@@` のために、流したマクロの名前を覚える
    Played(char),
    /// `Ctrl-O` のコマンドのあとに入り直すか
    Resume(Resume),
    /// 直前の検索（`n` `N` `gn` と強調が読む）
    Search(LastSearch),
    /// 検索の強調を出すか（`n` は、直前の検索を覚え直さずに出す）
    Highlight(Highlight),
    /// 直前の置換（`&` `:&` `:&&`）
    Substitution(Substitution),
    /// 直前の Ex コマンド（`":` と `@:`）
    Ex(UserText),
    /// 検索の大文字小文字の設定（直前の検索のパターンも、新しい設定で組み立て直す）
    Case(CaseOptions),
}

impl Step {
    /// 何も変えない（位置・モード・列はそのまま）
    pub(super) fn stay(vim: &Vim) -> Self {
        Self {
            result: Ok(()),
            change: Change::None,
            place: Place::At(vim.cursor),
            mode: vim.mode.clone(),
            column: vim.column,
            remember: Vec::new(),
            yanked: Vec::new(),
            effects: Vec::new(),
            feeds: Vec::new(),
            seam: Seam::Joined,
            substituted: false,
            moved: None,
        }
    }

    /// 何も変えずに失敗する
    pub(super) fn failed(vim: &Vim) -> Self {
        Self {
            result: Err(Failed),
            ..Self::stay(vim)
        }
    }

    pub(super) fn notify(&mut self, notice: Notice) {
        self.effects.push(Effect::Notify(notice));
    }

    /// レジスタに書く
    pub(super) fn store(
        &mut self,
        name: Option<RegisterName>,
        register: Register,
        source: RegisterSource,
    ) {
        self.remember.push(Remember::Register {
            name,
            register,
            source,
        });
    }

    /// テキストを `edits` で変え（テキストを変えないものは除く）、カーソルを `place` に置く
    pub(super) fn edit<T: TextSource + ?Sized>(
        &mut self,
        text: &VimText<'_, T>,
        edits: Vec<Edit>,
        place: Place,
    ) {
        self.change = Change::of(text, edits);
        self.place = place;
    }

    /// Visual モードを抜けて Normal モードにする（`gv` と `'<` `'>` のために選択を覚える）。Visual でなければ
    /// 何もしない
    pub(super) fn leave_visual(&mut self, vim: &Vim, text: &VimText<'_, RopeText>) {
        if let Some(last) = vim.left_visual(text) {
            self.remember.push(Remember::Visual(last));
            self.mode = Mode::Normal;
        }
    }

    /// 打つモードにして、主のカーソルに置く（[`Typing`] を組み立てるのはここだけ）。`carets` は主のカーソルが先で、
    /// 位置は編集を当てたあとのテキストのもの（空なら `vim` のカーソル）。保ちたい列は捨てる
    pub(super) fn typing(
        &mut self,
        vim: &Vim,
        kind: TypingKind,
        command: Option<Command>,
        carets: &[Caret],
        awaiting: Awaiting,
    ) {
        let primary = carets.first().copied().unwrap_or(Caret::at(vim.cursor));
        self.mode = Mode::Typing(Typing {
            kind,
            command,
            start: primary.start,
            blank: primary.blank,
            others: carets.iter().skip(1).copied().collect(),
            awaiting,
        });
        self.place = Place::At(primary.at);
        self.column = None;
    }
}

impl Change {
    /// `edits` のうちテキストを変えるものを、後ろから当てる順に並べた変え方。範囲の頭が同じ編集は、並べた順を
    /// 保つ。どれも変えなければ [`Self::None`]
    pub(super) fn of<T: TextSource + ?Sized>(text: &VimText<'_, T>, edits: Vec<Edit>) -> Self {
        let mut edits: Vec<Edit> = edits
            .into_iter()
            .filter(|edit| text.substring(edit.range.clone()) != edit.text)
            .collect();
        edits.sort_by_key(|edit| Reverse(edit.range.start));
        if edits.is_empty() {
            Self::None
        } else {
            Self::Edits(Edits(edits))
        }
    }

    /// 編集（編集でなければ空）
    #[cfg(test)]
    pub(super) fn edits(&self) -> &[Edit] {
        match self {
            Self::Edits(edits) => &edits.0,
            Self::None | Self::Undo(_) | Self::Redo(_) => &[],
        }
    }
}

impl Edits {
    /// 当てる順の編集
    pub(super) fn into_vec(self) -> Vec<Edit> {
        self.0
    }

    /// 当てる順の編集（当てる前のテキストの座標）
    pub(super) fn as_slice(&self) -> &[Edit] {
        &self.0
    }

    /// いちばん前の編集の頭（当てる前のテキストの位置）
    pub(super) fn front(&self) -> usize {
        self.0.last().map_or(0, |edit| edit.range.start)
    }
}

impl Place {
    /// 当てたあとのテキスト `text` での位置。`change` は戻した・やり直した変更の頭（なければ今のカーソル）
    pub(super) fn offset<T: TextSource + ?Sized>(
        self,
        text: &VimText<'_, T>,
        change: usize,
        tab_width: TabWidth,
    ) -> usize {
        let line = |line: usize| line.min(text.last_line());
        let at = match self {
            Self::At(at) => at.min(text.len()),
            Self::Before(at) => text.previous(at.min(text.len())),
            Self::FirstNonBlank { line: at } => text.first_non_blank(line(at)),
            Self::LineStart { line: at } => text.line_range(line(at)).start,
            Self::Column { line: at, column } => text.display_offset(line(at), column, tab_width),
            Self::Bytes { line: at, column } => {
                let range = text.line_range(line(at));
                (range.start + column).min(range.end)
            }
            Self::Change => change.min(text.len()),
        };
        text.char_start(at)
    }
}
