//! テキストのタブが持つエディタ: 本文の型（[`TextBuffer`]）と、キーの流儀ごとの状態（[`Keys`]）。
//!
//! 持つのは入口だけ。Vim のキーとコマンドラインは [`Vim`] に渡し、Vim が本文の型に直接当てる。ここで当てるのは、Vim を
//! 切っているときの打鍵（`plain`）・OS の編集のキー（`editing_keys`）・IME の変換・Vim の外の操作（マウスの選択・
//! 貼り付け・一致の置き換え・元に戻すなど）・外から届く行（`incoming`）。Vim を使っているときに外で変えたテキストと
//! 選択は、`machine` の入口（`Vim::edit_outside` と [`Vim::follow`]）を通して Vim に合わせてもらう。
//!
//! 保存・閉じる・スクロール・知らせなど、テキストに当てられないものは、入口の結果（[`Effect`]）として返し、呼ぶ側
//! （Shell）が実行する。

use std::ops::Range;

use super::command::CommandLineKind;
use super::command_line::reading_of;
use super::ex::{Scene, listed_name};
use super::guide::{KeyGuide, overview};
use super::machine::{self, CommandLineInput, Outcome};
use super::motion::Screen;
use super::state::{Mode, SearchReading, Settings, Vim};
use super::step::Effect;
use super::text::VimText;
use crate::config::KeyStyle;
use crate::encoding::LineEnding;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::layout::screen::{ScreenRows, Viewport, Wrap};
use crate::mode::ModeKind;
use crate::text::history::{EmptyLastLine, Revision};
use crate::text::{
    Composition, Edit, RopeText, Selection, Selections, TextBuffer, TextChanges, TextSource as _,
};
use crate::transform::command_output::moved_through;
use crate::user_text::UserText;

mod editing_keys;
mod incoming;
mod plain;
mod shown;

pub use super::machine::Editing;
pub use editing_keys::{EditingKey, EditingMotion, Erasure, Held, Os};
pub use incoming::{IncomingLines, Received};
pub use plain::Plain;

#[cfg(test)]
mod command_line_tests;
#[cfg(test)]
mod editing_keys_tests;
#[cfg(test)]
mod incoming_tests;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod plain_tests;
#[cfg(test)]
mod tests;

/// テキストのタブが持つエディタ
pub struct Editor {
    /// テキスト・選択の一覧・元に戻す履歴
    buffer: TextBuffer,
    keys: Keys,
    /// テキストを変える操作を通すか（読み取り専用のテキストでは止める）
    editing: Editing,
    /// 最後に描いた画面（`H` `L` `Ctrl-F` `gj` `]c` が読む）
    screen: LastScreen,
    /// Vim に渡すたびに呼ぶ口（[`Self::on_vim_handled`]）
    on_vim: fn(&VimHandled<'_>),
}

/// キーの流儀（設定の `keymap`）と、その流儀の状態
#[expect(
    clippy::large_enum_variant,
    reason = "Editor に 1 つだけ持つので、大きさの差は効かない"
)]
pub enum Keys {
    Vim(Vim),
    /// Vim を切っている: 打った文字がそのまま入る、ふつうのエディタ
    Plain(Plain),
}

impl Keys {
    const fn settings(&self) -> &Settings {
        match self {
            Self::Vim(vim) => vim.settings(),
            Self::Plain(plain) => &plain.settings,
        }
    }
}

/// 最後に描いた画面と、変更の始まりの行
#[derive(Default)]
struct LastScreen {
    viewport: Viewport,
    /// 長い行の段（`None` なら折り返さない）
    rows: Option<Box<dyn ScreenRows>>,
    /// `]c` `[c` の行き先（0 始まり、昇順）
    changes: Vec<usize>,
}

impl LastScreen {
    fn get(&self) -> Screen<'_> {
        Screen {
            viewport: &self.viewport,
            wrap: self.rows.as_deref().map_or(Wrap::Off, Wrap::On),
            changes: &self.changes,
        }
    }
}

/// Vim に渡したもの（[`VimHandled`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VimInput<'a> {
    Key(KeyInput),
    CommandLineChanged(UserText<&'a str>),
    CommandLineSubmitted(UserText<&'a str>),
    CommandLineCancelled,
}

/// Vim に渡したもの 1 つと、その結果（[`Editor::on_vim_handled`] の口に渡す）
pub struct VimHandled<'a> {
    pub input: VimInput<'a>,
    /// 渡す前のモード
    pub before: ModeKind,
    /// 渡したあとのモード
    pub after: ModeKind,
    /// 渡す前に開いていたコマンドラインの種類（`:` の確定と `/` `?` の確定を分ける）
    pub command_line: Option<CommandLineKind>,
    pub outcome: &'a Outcome,
    /// 確定して当たった Ex コマンドの、一覧の行の名前（決まった名前なので、ログに書ける）
    pub ran_ex: Option<&'static str>,
}

/// 入口の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pressed {
    pub taken: Taken,
    /// 呼ぶ側に頼むもの（並んだ順）
    pub requests: Vec<Effect>,
}

/// 押したキー・頼んだ操作をだれが受けたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// Vim が受けた（受け付けずに捨てたキーも）
    Vim,
    /// エディタが当てた（Vim を切っているときの打鍵・OS の編集のキー・Vim の外の操作）
    Editor,
    /// コマンドラインが受けた
    CommandLine,
    /// だれも受けなかった（何も変えていない）
    Nobody,
    /// テキストを変える操作なので止めた（[`Editing::Blocked`]。呼ぶ側は止めたことを知らせる）
    Blocked,
}

impl Taken {
    fn alone(self) -> Pressed {
        Pressed {
            taken: self,
            requests: Vec::new(),
        }
    }
}

/// 変更箇所の印の変更を戻したあとのカーソル（[`Editor::restore`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoredCursor {
    /// 戻した行の頭（パレットの「この変更を戻す」。カーソルの行の印を戻す）
    LineStart,
    /// 今の文字の上に残す。置き換えた所の中にあれば、戻した行の頭（印の右クリックのメニュー。押した印を戻す）
    Kept,
}

/// どの選択にも `f` で作った編集を当て（[`TextBuffer::edit_each`]）、当てた編集を後ろから並べて返す
fn edit_each(
    buffer: &mut TextBuffer,
    mut f: impl FnMut(&RopeText, Selection) -> Edit,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    // 選択はどれもテキストの中の文字の境界にあるので、外れることはない（外れたら何も変えない）
    let _ = buffer.edit_each(|text, selection| {
        let edit = f(text, selection);
        edits.push(edit.clone());
        edit
    });
    edits.reverse();
    edits
}

/// 編集を 1 つ当て、選択を `after` にして、当てた編集を返す（範囲がテキストに合わなければ何も変えず、空を返す）
fn edit_one(buffer: &mut TextBuffer, edit: Edit, after: &Selections) -> Vec<Edit> {
    match buffer.edit(vec![edit.clone()], after) {
        Ok(()) => vec![edit],
        Err(_) => Vec::new(),
    }
}

/// Normal モードで `pasted` を貼る位置と、貼ったあとのカーソル（Neovim の `nvim_paste`）。カーソルの文字の後ろに
/// 入れ（空の行なら行頭に）、貼った最後の文字の上に置く。改行で終わるなら次の行の頭に置く
fn normal_mode_paste(text: &RopeText, cursor: usize, pasted: &str) -> (usize, usize) {
    let text = VimText::new(text);
    let at = if cursor < text.line_range(text.line(cursor)).end {
        text.next(cursor)
    } else {
        cursor
    };
    let end = at + pasted.len();
    let pasted = RopeText::new(pasted);
    let last = VimText::new(&pasted).previous(pasted.len());
    let after = if pasted.slice(last..pasted.len()) == "\n" {
        end
    } else {
        at + last
    };
    (at, after)
}

impl Editor {
    /// Vim の Normal モードで、カーソルを `cursor` に置いて始める
    #[must_use]
    pub fn new(text: RopeText, cursor: usize, settings: Settings) -> Self {
        let mut vim = Vim::new(settings);
        let mut buffer = TextBuffer::new(text, &Selections::cursor(cursor));
        vim.follow(&mut buffer);
        Self {
            buffer,
            keys: Keys::Vim(vim),
            editing: Editing::Allowed,
            screen: LastScreen::default(),
            on_vim: |_| {},
        }
    }

    /// Vim にキーかコマンドラインの入力を渡すたびに `on_vim` を呼ぶ（呼ぶ側がログに書く。Core はログを書かない）
    pub fn on_vim_handled(&mut self, on_vim: fn(&VimHandled<'_>)) {
        self.on_vim = on_vim;
    }

    // MARK: 読む口（選択とカーソルの見せ方は `shown`）

    #[must_use]
    pub fn text(&self) -> &RopeText {
        self.buffer.text()
    }

    /// 本文の型（テキスト・選択の一覧・元に戻す履歴。読むだけ）
    #[must_use]
    pub const fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// Vim（切っていれば `None`）。打ちかけのキー・記録中のマクロ・検索の強調などを、Vim の口で読む
    #[must_use]
    pub const fn vim(&self) -> Option<&Vim> {
        match &self.keys {
            Keys::Vim(vim) => Some(vim),
            Keys::Plain(_) => None,
        }
    }

    /// モード（Vim を切っていれば Normal）
    #[must_use]
    pub const fn mode(&self) -> ModeKind {
        match &self.keys {
            Keys::Vim(vim) => vim.mode(),
            Keys::Plain(_) => ModeKind::Normal,
        }
    }

    /// 開いているコマンドライン（`:` `/` `?`）の種類と、打ってある文字列
    #[must_use]
    pub fn command_line(&self) -> Option<(CommandLineKind, &str)> {
        self.vim()?.command_line_text()
    }

    /// 打ちかけのキーのあとに打てるキー（待っていなければ `None`）
    #[must_use]
    pub fn key_guide(&self) -> Option<KeyGuide> {
        self.vim()?.key_guide(self.text())
    }

    /// 基本のキーの一覧（今の割り当ての表から作る）
    #[must_use]
    pub fn key_overview(&self) -> KeyGuide {
        overview(&self.keys.settings().keymap)
    }

    /// やり直せる段の数
    #[must_use]
    pub fn redo_steps(&self) -> usize {
        self.buffer.history().redo_steps()
    }

    /// テキストの版（保存したときの版と比べて、保存していない変更があるかを決める）
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.buffer.revision()
    }

    /// 変更の始まりの行（[`Self::set_change_starts`] で渡したもの）
    #[must_use]
    pub fn change_starts(&self) -> &[usize] {
        &self.screen.changes
    }

    #[must_use]
    pub const fn key_style(&self) -> KeyStyle {
        match &self.keys {
            Keys::Vim(_) => KeyStyle::Vim,
            Keys::Plain(_) => KeyStyle::Plain,
        }
    }

    /// 文字をそのまま打てるか: Vim を切っているか、打つモード（Insert・Replace）。複数の選択を足すコマンドは、この間
    /// だけ使える（Vim の Normal・Visual モードは選択を 1 つとして扱う）
    #[must_use]
    pub const fn typing_directly(&self) -> bool {
        matches!(self.keys, Keys::Plain(_)) || self.mode().types_text()
    }

    // MARK: 設定と画面

    /// 設定を替える（次のキーから効く）
    pub fn set_settings(&mut self, settings: Settings) {
        match &mut self.keys {
            Keys::Vim(vim) => vim.set_settings(settings),
            Keys::Plain(plain) => plain.settings = settings,
        }
    }

    /// キーの流儀を替える。今と同じなら何もしない。替えると、前の流儀の状態（モード・レジスタ・印など）は捨て、
    /// カーソルは主の選択の所に残す
    pub fn set_key_style(&mut self, style: KeyStyle) {
        if style == self.key_style() {
            return;
        }
        let cursor = Selections::cursor(self.shown_cursor());
        self.buffer.select(&cursor);
        self.buffer.history_mut().end_group();
        let settings = self.keys.settings().clone();
        self.keys = match style {
            KeyStyle::Plain => Keys::Plain(Plain::new(settings)),
            KeyStyle::Vim => {
                let mut vim = Vim::new(settings);
                vim.follow(&mut self.buffer);
                Keys::Vim(vim)
            }
        };
    }

    /// テキストを変える操作を通すかを替える（読み取り専用のテキストなら [`Editing::Blocked`]）。止めるときは、IME の
    /// 変換を取り消す（変換中の文字を受けなくなる）
    pub fn set_editing(&mut self, editing: Editing) {
        self.editing = editing;
        if editing == Editing::Blocked {
            self.buffer.cancel_composition();
        }
    }

    /// 変更の始まりの行（0 始まり、昇順）を替える。`]c` `[c` の行き先（差分の一覧なら、一覧の変更の始まり）
    pub fn set_change_starts(&mut self, starts: Vec<usize>) {
        self.screen.changes = starts;
    }

    /// 画面に見えている範囲と、折り返した行の段を替える（呼ぶ側が、キーを渡す前に、最後に描いた画面から作って渡す）。
    /// `rows` が `None` なら折り返さない
    pub fn set_screen(&mut self, viewport: Viewport, rows: Option<Box<dyn ScreenRows>>) {
        self.screen.viewport = viewport;
        self.screen.rows = rows;
    }

    /// 前に取り出してからのテキストの変更の一覧（[`TextBuffer::take_changes`]。呼ぶ側は描く前に取り出し、表示の
    /// キャッシュと色分けに渡す）
    pub fn take_changes(&mut self) -> TextChanges {
        self.buffer.take_changes()
    }

    // MARK: 保存と読み直し

    /// 次の編集を元に戻す新しい段にして（保存の前と後の打鍵を 1 段にまとめない）、今の版を返す。保存するときに、書く
    /// 前と、終わりの改行を足したあとに呼び、返った版を保存した版として覚える。打つモードの途中なら、段はつないだまま
    pub fn seal(&mut self) -> Revision {
        self.buffer.seal();
        self.buffer.revision()
    }

    /// 保存で書いたテキストにそろえて、終わりに改行を足す（足すかは呼ぶ側が決める）。選択もモードも変えず、打っている
    /// 途中なら打っている段に入れる。変換の途中なら何もしない（足すと、変換中の文字を確定してしまう）
    pub fn append_final_newline(&mut self) {
        if self.buffer.composition().is_some() {
            return;
        }
        match &self.keys {
            Keys::Vim(vim) => vim.append_newline(&mut self.buffer),
            Keys::Plain(_) => {
                let (end, selections) = (self.text().len(), self.buffer.selections().clone());
                edit_one(&mut self.buffer, Edit::new(end..end, "\n"), &selections);
            }
        }
    }

    /// ファイルを読み直した中身 `text` で全体を置き換える（利用者の編集ではないので、止めていても通す）。元に戻す 1 段
    /// にし、打っている途中なら入力を区切る。IME の変換は取り消し、Vim の印は同じ行と列に残す。カーソルは呼ぶ側が
    /// 置き直す（[`Self::place_cursor`]）
    pub fn reload(&mut self, text: &str) {
        self.buffer.cancel_composition();
        let whole = Edit::new(0..self.text().len(), text);
        let selections = Selections::cursor(self.shown_cursor());
        self.edit_alone(|buffer| {
            // 全体を置き換えるので、当たらないことはない（当たらなければ何も変えない）。全部の行が変わった編集としては
            // 渡さない（渡すと、Vim の印がどれも消える）
            let _ = buffer.edit(vec![whole], &selections);
            Vec::new()
        });
    }

    /// カーソルを `at` に置く。[`Self::select`] と違い、コマンドラインを打っている途中なら開いたままにする（読み直した
    /// あとに、呼ぶ側が行と列を保って置き直す）
    pub fn place_cursor(&mut self, at: usize) {
        let cursor = Selections::cursor(at).clamped(self.text());
        match &mut self.keys {
            Keys::Vim(vim) => vim.place_cursor(&mut self.buffer, cursor.primary().head()),
            Keys::Plain(plain) => {
                plain.column = None;
                self.buffer.select(&cursor);
            }
        }
    }

    // MARK: IME の変換

    /// IME の変換中の文字を受けるか（文字をそのまま打てて、止めていない）。呼ぶ側は、受けるときだけ IME の受け口を
    /// 登録する
    #[must_use]
    pub fn accepts_composition(&self) -> bool {
        self.editing == Editing::Allowed && self.typing_directly()
    }

    /// IME の変換中の文字（変換していなければ `None`）
    #[must_use]
    pub fn composition(&self) -> Option<&Composition> {
        self.buffer.composition()
    }

    /// IME の変換中の文字を `text` に入れ替える（変換していなければ、選択ごとに始める）。テキストには入れるが、Vim にも
    /// 履歴にも伝えない。置換モードでも挿入として見せ、確定したときに上書きする。受けないモードでは何もしない
    pub fn compose(&mut self, text: &str) {
        if !self.accepts_composition() {
            return;
        }
        self.buffer.compose(text);
    }

    /// IME の変換を `text` で確定する: 変換の前に戻してから、`text` の文字を時刻 `at` に 1 つずつ打ったことにする。
    /// 打つ途中で打つモードを抜けたら（`jk` などの、抜ける 2 文字の 2 文字目）、残りは打たない。受けないモードでは何もしない
    pub fn commit(&mut self, text: &str, at: Millis) -> Vec<Effect> {
        let mut requests = Vec::new();
        if !self.accepts_composition() {
            return requests;
        }
        self.buffer.cancel_composition();
        for ch in text.chars() {
            if !self.accepts_composition() {
                break;
            }
            requests.extend(self.press(KeyInput::plain(Key::Char(ch), at)).requests);
        }
        requests
    }

    /// IME の変換を取り消す（変換の前のテキストと選択に戻す）
    pub fn cancel_composition(&mut self) {
        self.buffer.cancel_composition();
    }

    /// 変換中なら、今の変換中の文字で確定する
    fn finish_composition(&mut self, at: Millis) -> Vec<Effect> {
        match self.buffer.composition() {
            Some(composition) => {
                let text = composition.text().to_string();
                self.commit(&text, at)
            }
            None => Vec::new(),
        }
    }

    // MARK: Vim の外の選択

    /// Vim の外（マウス・次の同じ語を選ぶ）で選択の一覧を置く。今と同じ選択なら何もしない。Vim なら [`Vim::follow`] で
    /// 合わせる（開いていたコマンドラインは閉じる）
    pub fn select(&mut self, selections: &Selections) -> Vec<Effect> {
        let mut requests = self.finish_composition(Millis::default());
        let selections = selections.clamped(self.text());
        if *self.buffer.selections() != selections {
            requests.extend(self.place(&selections));
        }
        requests
    }

    /// 選択を置き、Vim に合わせてもらう。コマンドラインが閉じたら、その頼みを返す
    fn place(&mut self, selections: &Selections) -> Vec<Effect> {
        self.buffer.select(selections);
        match &mut self.keys {
            Keys::Vim(vim) => {
                let open = vim.mode() == ModeKind::CommandLine;
                vim.follow(&mut self.buffer);
                if open {
                    vec![Effect::CloseCommandLine]
                } else {
                    Vec::new()
                }
            }
            Keys::Plain(plain) => {
                plain.column = None;
                Vec::new()
            }
        }
    }

    /// 検索バーが一致 `range` を選んだ。Vim の Normal・Visual モードなら、Visual にせず、Normal のカーソルを一致の頭に
    /// 置いて、一致を選択として見せる（次のキーはカーソルに効く）。打つモードなら、カーソルを一致の後ろに置き、
    /// 次のキーまで一致を選択として見せる（次に打つ文字・貼り付け・Backspace は一致を置き換え、ほかのキーは選択を
    /// なくす）。Vim を切っていれば、一致を選ぶ
    pub fn select_match(&mut self, range: Range<usize>) -> Vec<Effect> {
        let mut requests = self.finish_composition(Millis::default());
        let vim = matches!(self.keys, Keys::Vim(_));
        if vim {
            // Visual を抜けてから決める（打つモードの `Ctrl-O` から入った Visual なら、打つモードに戻る）
            requests.extend(self.place(&Selections::cursor(range.start).clamped(self.text())));
        }
        let shown = if vim && !self.typing_directly() {
            Selection::new(range.end, range.start)
        } else {
            if vim {
                requests.extend(self.place(&Selections::cursor(range.end).clamped(self.text())));
            }
            Selection::new(range.start, range.end)
        };
        let shown = Selections::single(shown).clamped(self.text());
        self.buffer.select(&shown);
        requests
    }

    /// OS の編集のキーと、次の同じ語を選ぶ操作を受けるか: 文字をそのまま打てる間と、打つモードの間に作った選択
    /// （Visual を抜けたら打つモードに戻る）がある間
    #[must_use]
    pub fn selects_directly(&self) -> bool {
        self.typing_directly() || (self.mode().is_visual() && self.vim().is_some_and(Vim::paused))
    }

    /// 次の同じ語を選んだ `selections`（どれも空でない）。Vim なら、Visual にせず打つモードのまま、それぞれの後ろに
    /// カーソルを置き、次のキーまで選択として見せる（次に打つ文字などの受け方は [`Self::select_match`] と同じ）。Vim を
    /// 切っていれば、そのまま選ぶ
    pub fn select_occurrences(&mut self, selections: &Selections) -> Vec<Effect> {
        let mut requests = self.finish_composition(Millis::default());
        let shown = selections.clamped(self.text());
        requests.extend(self.place(&shown.map(|one| Selection::cursor(one.end()))));
        self.buffer.select(&shown);
        requests
    }

    /// 全部を選ぶ。Vim なら、全部の行の行単位の Visual（`ggVG` と同じ。もう同じ範囲を選んでいても、行単位にする）
    pub fn select_all(&mut self) -> Vec<Effect> {
        let mut requests = self.finish_composition(Millis::default());
        let all = Selection::new(0, self.text().len());
        requests.extend(self.place(&Selections::single(all)));
        if let Keys::Vim(vim) = &mut self.keys {
            vim.select_all_lines(&mut self.buffer);
        }
        requests
    }

    /// ほかのタブへ移ったので、Visual モードを抜ける（Visual の `gt` と同じ）。打つモードの `Ctrl-O` から入った Visual
    /// なら、打つモードへ戻る。Visual でなければ何もしない
    pub fn leave_visual_for_tab(&mut self) {
        if let Keys::Vim(vim) = &mut self.keys {
            vim.leave_visual_for_tab(&mut self.buffer);
        }
    }

    // MARK: Vim の外の編集

    /// 編集を当てる。Vim なら [`Vim::edit_outside`] で当てる（いつも別の段）。Vim を切っていれば、当てるだけ（続けて
    /// 打った分は、履歴が 1 段につなぐ）
    fn edit(&mut self, edit: impl FnOnce(&mut TextBuffer) -> Vec<Edit>) {
        match &mut self.keys {
            Keys::Vim(vim) => vim.edit_outside(&mut self.buffer, edit),
            Keys::Plain(plain) => {
                plain.column = None;
                edit(&mut self.buffer);
            }
        }
    }

    /// 編集を、前後の打鍵と別の、元に戻す 1 段として当てる
    fn edit_alone(&mut self, edit: impl FnOnce(&mut TextBuffer) -> Vec<Edit>) {
        self.buffer.seal();
        self.edit(edit);
        self.buffer.seal();
    }

    /// 検索バーが一致 `range` を `text` に置き換える（1 つ置換・すべて置換）: 元に戻す 1 段で、カーソルは置き換えた文字の
    /// 後ろ（Normal モードなら、行末では行の最後の文字）
    pub fn replace_match(&mut self, range: Range<usize>, text: &str) -> Pressed {
        if self.editing == Editing::Blocked {
            return Taken::Blocked.alone();
        }
        let requests = self.finish_composition(Millis::default());
        let after = Selections::cursor(range.start + text.len());
        self.edit_alone(|buffer| edit_one(buffer, Edit::new(range, text), &after));
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// 変更箇所の印の変更を戻す: `range` を `text`（`app::change_marks::restoration` が作る置き換え）にする。元に戻す
    /// 1 段。カーソルは `cursor` のとおり（戻した行の頭は、改行で終わらないテキストの終わりへ戻して頭に改行を足したなら、
    /// その改行の後ろ）
    pub fn restore(&mut self, range: Range<usize>, text: &str, cursor: RestoredCursor) -> Pressed {
        if self.editing == Editing::Blocked {
            return Taken::Blocked.alone();
        }
        let requests = self.finish_composition(Millis::default());
        let kept = self.shown_cursor();
        let now = self.text();
        let at_line_start = now.line_start(now.line_of(range.start)) == range.start;
        let lead = usize::from(!at_line_start && text.starts_with('\n'));
        let inside = kept >= range.start && kept < range.end;
        let at = match cursor {
            RestoredCursor::Kept if !inside => moved_through(kept, &range, text.len()),
            RestoredCursor::Kept | RestoredCursor::LineStart => range.start + lead,
        };
        self.edit_alone(|buffer| edit_one(buffer, Edit::new(range, text), &Selections::cursor(at)));
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// アプリのコピー・切り取りで写す文字列: 空でない選択の中身を、テキストの順に改行でつないだもの。どれも空なら `None`
    #[must_use]
    pub fn copied_text(&self) -> Option<String> {
        let texts: Vec<String> = self
            .block_selections()
            .into_iter()
            .filter(|range| !range.is_empty())
            .map(|range| self.text().slice(range))
            .collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    /// アプリのコピー・切り取りで写す直前に呼ぶ: Vim の Visual モードなら、Vim のキーで写したときの種類（文字・行・
    /// 矩形）をレジスタに覚える
    pub fn selection_copied(&mut self) {
        if let Keys::Vim(vim) = &mut self.keys {
            vim.selection_copied(self.buffer.text());
        }
    }

    /// 呼ぶ側が読んだ OS のクリップボードの中身を、Vim のレジスタに入れる（キーを渡す前に読む）
    pub fn clipboard_read(&mut self, text: &str) {
        if let Keys::Vim(vim) = &mut self.keys {
            vim.clipboard_read(text);
        }
    }

    /// 全部の選択を `text` に入れ替える（アプリの切り取りは空の文字列で、貼り付けは [`Self::paste`] から）。元に戻す 1 段。
    /// 選択が 2 つ以上で、`text` の行の数が選択の数と同じなら、選択ごとに 1 行ずつ入れる。どの選択も空で `text` も空なら
    /// 何もしない
    pub fn replace_selections(&mut self, text: &str) -> Pressed {
        if self.editing == Editing::Blocked {
            return Taken::Blocked.alone();
        }
        let requests = self.finish_composition(Millis::default());
        let ranges = self.block_selections();
        if text.is_empty() && ranges.iter().all(Range::is_empty) {
            return Pressed {
                taken: Taken::Nobody,
                requests,
            };
        }
        let text = LineEnding::normalize(text);
        let lines: Vec<&str> = text.split_terminator('\n').collect();
        let one_each = ranges.len() > 1 && lines.len() == ranges.len();
        // 矩形なら、矩形に届かない行には入れない
        let selections = ranges
            .iter()
            .map(|range| Selection::new(range.start, range.end));
        let selections = Selections::new(selections.collect(), 0);
        self.edit_alone(|buffer| {
            if let Some(selections) = selections.filter(|_| ranges.len() > 1) {
                buffer.select(&selections);
            }
            let mut lines = lines.into_iter();
            edit_each(buffer, |_, selection| {
                let inserted = if one_each {
                    lines.next().unwrap_or_default()
                } else {
                    text.as_ref()
                };
                Edit::new(selection.range(), inserted)
            })
        });
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// アプリの貼り付け: Vim の Normal モードなら、カーソルの文字の後ろに入れ、貼った最後の文字の上に置く
    /// （`normal_mode_paste`）。ほかは、全部の選択を入れ替える（[`Self::replace_selections`]）
    pub fn paste(&mut self, text: &str) -> Pressed {
        let normal = match &self.keys {
            Keys::Vim(vim) if vim.mode() == ModeKind::Normal => Some(vim.cursor),
            Keys::Vim(_) | Keys::Plain(_) => None,
        };
        match normal {
            _ if self.editing == Editing::Blocked => Taken::Blocked.alone(),
            _ if text.is_empty() => Taken::Nobody.alone(),
            None => self.replace_selections(text),
            Some(cursor) => {
                let text = LineEnding::normalize(text);
                let (at, after) = normal_mode_paste(self.text(), cursor, &text);
                let edit = Edit::new(at..at, text);
                self.edit_alone(|buffer| edit_one(buffer, edit, &Selections::cursor(after)));
                Taken::Editor.alone()
            }
        }
    }

    /// アプリのコマンドの元に戻す（どのモードでも）。Vim なら、`u` と同じく、戻した変更の頭にカーソルを置く（打つモード
    /// なら、そこで打ち続ける）。Vim を切っていれば、戻した段の前の選択の一覧に戻す。戻す段がなければ [`Taken::Nobody`]
    pub fn undo_outside_vim(&mut self) -> Pressed {
        self.rewind(TextBuffer::undo_to_change, |buffer| {
            buffer.undo(EmptyLastLine::Uncounted).is_some()
        })
    }

    /// アプリのコマンドのやり直す（[`Self::undo_outside_vim`] と同じ決まり。Vim を切っていれば、その段の後の選択の一覧）
    pub fn redo_outside_vim(&mut self) -> Pressed {
        self.rewind(TextBuffer::redo_to_change, |buffer| {
            buffer.redo(EmptyLastLine::Uncounted).is_some()
        })
    }

    fn rewind(
        &mut self,
        vim_rewind: fn(&mut TextBuffer) -> Option<usize>,
        plain_rewind: fn(&mut TextBuffer) -> bool,
    ) -> Pressed {
        if self.editing == Editing::Blocked {
            return Taken::Blocked.alone();
        }
        let mut requests = self.finish_composition(Millis::default());
        let rewound = match &mut self.keys {
            Keys::Vim(vim) => {
                let open = vim.mode() == ModeKind::CommandLine;
                let rewound = vim.rewind_outside(&mut self.buffer, vim_rewind);
                if open && rewound {
                    requests.push(Effect::CloseCommandLine);
                }
                rewound
            }
            Keys::Plain(plain) => {
                plain.column = None;
                plain_rewind(&mut self.buffer)
            }
        };
        let taken = if rewound {
            Taken::Editor
        } else {
            Taken::Nobody
        };
        Pressed { taken, requests }
    }

    // MARK: キー

    /// キーを押す。IME の変換中なら、今の変換中の文字で先に確定する
    pub fn press(&mut self, input: KeyInput) -> Pressed {
        self.press_with(input, None)
    }

    /// キーを押す。`editing` は、押したキーが OS の編集のキーの表（[`EditingKey::of`]）にあれば、その操作。Vim が受け
    /// なければ（Vim を切っていればいつも）、文字をそのまま打てる間だけ、その操作を当てる
    pub fn press_with(&mut self, input: KeyInput, editing: Option<EditingKey>) -> Pressed {
        let mut requests = self.finish_composition(input.at);
        let editing = editing.or_else(|| EditingKey::without_os(input));
        let taken = match &self.keys {
            Keys::Vim(_) => self.press_vim(input, editing, &mut requests),
            Keys::Plain(_) => self.press_plain(input, editing),
        };
        Pressed { taken, requests }
    }

    /// Vim に渡さない OS の編集のキー（Option・Alt の組など）を押す: 文字をそのまま打てる間だけ当てる
    pub fn type_editing_key(&mut self, key: EditingKey) -> Pressed {
        let mut requests = self.finish_composition(Millis::default());
        let taken = self.apply_editing_key(key, Millis::default(), &mut requests);
        Pressed { taken, requests }
    }

    /// Vim にキーを渡す。Vim のキーでなければ、Shift と矢印の選択か、OS の編集のキーとして当てる
    fn press_vim(
        &mut self,
        input: KeyInput,
        editing: Option<EditingKey>,
        requests: &mut Vec<Effect>,
    ) -> Taken {
        if self.erase_selected_match(input) {
            return Taken::Editor;
        }
        let command_line = self.mode() == ModeKind::CommandLine;
        let handled = self.hand(VimInput::Key(input), |vim, buffer, screen, editing| {
            vim.press(buffer, screen, input, editing)
        });
        let Some(outcome) = handled else {
            return Taken::Nobody;
        };
        requests.extend(outcome.effects);
        match outcome.taken {
            machine::Taken::Blocked => Taken::Blocked,
            machine::Taken::Done | machine::Taken::Failed if command_line => Taken::CommandLine,
            machine::Taken::Done | machine::Taken::Failed => Taken::Vim,
            // 修飾キーのないキー（矢印など）は、使わなくてもアプリに渡さない
            machine::Taken::Passed if command_line => match input.modifier {
                Modifier::None | Modifier::Shift => Taken::CommandLine,
                Modifier::Control | Modifier::Primary => Taken::Nobody,
            },
            machine::Taken::Passed if self.selects_with_arrow(input) => {
                self.select_with_arrow(input, requests)
            }
            machine::Taken::Passed => editing.map_or(Taken::Nobody, |editing| {
                self.apply_editing_key(editing, input.at, requests)
            }),
        }
    }

    /// 打つモードで検索バーの一致か次の同じ語を選択として見せているとき（打つモードの間に空でない選択があるのは、この
    /// ときだけ）に、
    /// 文字を打つキーか Backspace・Delete を押したら、一致を消す。それでキーの役目が済んだ（Backspace・Delete）なら true
    fn erase_selected_match(&mut self, input: KeyInput) -> bool {
        let types = match (input.key, input.modifier) {
            (Key::Char(_) | Key::Enter | Key::Tab, Modifier::None) => true,
            (Key::Backspace | Key::Delete, Modifier::None) => false,
            _ => return false,
        };
        let matched = self.buffer.selections().clone();
        match &mut self.keys {
            Keys::Vim(vim)
                if self.editing == Editing::Allowed
                    && vim.mode().types_text()
                    && !matched.primary().is_empty() =>
            {
                vim.erase_while_typing(&mut self.buffer, &matched);
                !types
            }
            Keys::Vim(_) | Keys::Plain(_) => false,
        }
    }

    /// Normal（打ちかけがないとき）・Visual モードの Shift と矢印か: ほかのアプリと同じく、選択を始めて広げる（Neovim は
    /// 単語・画面ごとに動く）
    fn selects_with_arrow(&self, input: KeyInput) -> bool {
        let arrow = matches!(input.key, Key::Left | Key::Right | Key::Up | Key::Down);
        let Keys::Vim(vim) = &self.keys else {
            return false;
        };
        arrow
            && input.modifier == Modifier::Shift
            && match vim.mode() {
                ModeKind::Normal => vim.pending().is_idle(),
                mode => mode.is_visual(),
            }
    }

    /// Shift と矢印を、`v`（Normal なら）と矢印として Vim に渡す
    fn select_with_arrow(&mut self, input: KeyInput, requests: &mut Vec<Effect>) -> Taken {
        let arrow = KeyInput::plain(input.key, input.at);
        let start =
            (self.mode() == ModeKind::Normal).then_some(KeyInput::plain(Key::Char('v'), input.at));
        let mut taken = Taken::Vim;
        for key in start.into_iter().chain([arrow]) {
            taken = self.press_vim(key, None, requests);
        }
        taken
    }

    /// Vim に `run` で `input` を渡し、結果を [`Self::on_vim_handled`] の口に知らせる。Vim を切っていれば `None`
    fn hand(
        &mut self,
        input: VimInput<'_>,
        run: impl FnOnce(&mut Vim, &mut TextBuffer, Screen<'_>, Editing) -> Outcome,
    ) -> Option<Outcome> {
        let Keys::Vim(vim) = &mut self.keys else {
            return None;
        };
        let before = vim.mode();
        let command_line = vim.command_line_text().map(|(kind, _)| kind);
        let ex = submitted_ex(vim, input, self.buffer.text());
        let outcome = run(vim, &mut self.buffer, self.screen.get(), self.editing);
        (self.on_vim)(&VimHandled {
            input,
            before,
            after: vim.mode(),
            command_line,
            outcome: &outcome,
            ran_ex: ex.filter(|_| outcome.taken == machine::Taken::Done),
        });
        Some(outcome)
    }

    /// 打ちかけ・打つモード・Visual・コマンドラインを抜けて、Normal モードに戻す（プレビューや表に替えるとき）
    pub fn return_to_normal(&mut self) -> Vec<Effect> {
        let mut requests = self.finish_composition(Millis::default());
        if let Keys::Vim(vim) = &mut self.keys {
            if vim.mode() == ModeKind::CommandLine {
                requests.push(Effect::CloseCommandLine);
            }
            vim.return_to_normal(&mut self.buffer, self.screen.get());
        }
        requests
    }

    // MARK: 呼ぶ側の入力欄で打つコマンドライン

    /// 入力欄（`:` のパレット・検索バーで打つ `/` `?`）の文字列が `text` に変わった。コマンドラインを開いていなければ何も
    /// しない
    pub fn change_command_line(&mut self, text: &str) -> Vec<Effect> {
        self.change_command_line_read(text, self.search_reading())
    }

    /// 開いている `/` `?` のパターンを `reading` で読む（検索バーのボタンで決めた読み方）。開いていなければ何もしない
    /// （`/` `?` は、いつも Vim の読み方で始まる）
    pub fn read_typed_searches(&mut self, reading: SearchReading) -> Vec<Effect> {
        match self.command_line() {
            Some((kind, text)) if kind != CommandLineKind::Ex => {
                let text = text.to_string();
                self.change_command_line_read(&text, reading)
            }
            _ => Vec::new(),
        }
    }

    fn change_command_line_read(&mut self, text: &str, reading: SearchReading) -> Vec<Effect> {
        let input = VimInput::CommandLineChanged(UserText::new(text));
        self.hand_command_line(input, |text| CommandLineInput::Changed { text, reading })
            .requests
    }

    /// 入力欄の `text` で確定する（Enter と同じ）。コマンドラインを開いていなければ [`Taken::Nobody`]
    pub fn submit_command_line(&mut self, text: &str) -> Pressed {
        let reading = self.search_reading();
        let input = VimInput::CommandLineSubmitted(UserText::new(text));
        self.hand_command_line(input, |text| CommandLineInput::Submitted { text, reading })
    }

    /// コマンドラインを、打ったものを実行せずに閉じる（Esc と同じ）。開いていなければ何もしない
    pub fn cancel_command_line(&mut self) -> Vec<Effect> {
        self.hand_command_line(VimInput::CommandLineCancelled, |_| {
            CommandLineInput::Cancelled
        })
        .requests
    }

    /// 開いている `/` `?` の読み方（ほかは Vim の読み方）
    const fn search_reading(&self) -> SearchReading {
        match &self.keys {
            Keys::Vim(Vim {
                mode: Mode::CommandLine(line),
                ..
            }) => reading_of(line),
            Keys::Vim(_) | Keys::Plain(_) => SearchReading::VIM,
        }
    }

    /// 入力欄の `input` を、`to_vim` で Vim の形にして渡す。コマンドラインを開いていなければ渡さない
    fn hand_command_line(
        &mut self,
        input: VimInput<'_>,
        to_vim: impl FnOnce(String) -> CommandLineInput,
    ) -> Pressed {
        if self.command_line().is_none() {
            return Taken::Nobody.alone();
        }
        let text = match input {
            VimInput::CommandLineChanged(text) | VimInput::CommandLineSubmitted(text) => {
                text.as_str().to_string()
            }
            VimInput::Key(_) | VimInput::CommandLineCancelled => String::new(),
        };
        let handed = self.hand(input, |vim, buffer, screen, editing| {
            // 入力欄からは押した時刻が分からない（続けて打つキーと、抜ける 2 文字にならない）
            vim.command_line(buffer, screen, to_vim(text), Millis::default(), editing)
        });
        handed.map_or_else(
            || Taken::Nobody.alone(),
            |Outcome { taken, effects }| Pressed {
                taken: match taken {
                    machine::Taken::Done | machine::Taken::Failed => Taken::CommandLine,
                    machine::Taken::Passed => Taken::Nobody,
                    machine::Taken::Blocked => Taken::Blocked,
                },
                requests: effects,
            },
        )
    }
}

/// `input` で確定する Ex コマンドの、一覧の行の名前（`:` を確定しないなら `None`）
fn submitted_ex(vim: &Vim, input: VimInput<'_>, text: &RopeText) -> Option<&'static str> {
    let (CommandLineKind::Ex, typed) = vim.command_line_text()? else {
        return None;
    };
    let typed = match &input {
        VimInput::Key(KeyInput {
            key: Key::Enter,
            modifier: Modifier::None,
            ..
        }) => typed,
        VimInput::CommandLineSubmitted(text) => text.as_str(),
        _ => return None,
    };
    listed_name(typed, &Scene::of(vim, &VimText::new(text)))
}
