//! Vim
//!
//! sans-IO の状態機械。[`Vim::handle`] に起きたこと（[`Event`]）とエディタの今の様子（[`View`]）を渡すと、
//! 状態を進めて、エディタに頼むこと（[`VimEffect`]）を返す。IO はしない。時刻もキー入力に付けて渡すので、
//! `jk` の待ち時間も含めて決定的にテストできる。
//!
//! テキストは [`TextSource`] 越しに読む。オフセットは UTF-8 のバイトオフセット。
//! 日本語入力の変換中（marked text がある間）は、呼び出し側がキーを Vim に渡さないこと。

mod comments;
mod effect;
mod engine;
mod ex;
pub mod ex_catalog;
mod format;
mod guide;
mod headless;
mod highlight;
mod input;
mod jumplist;
pub mod keymap;
pub(crate) mod label_jump;
pub mod ledger;
mod number;
mod placed_cursors;
mod state;
mod text;
mod undo_groups;
mod usage;

#[cfg(any(test, feature = "test-support"))]
pub mod harness;
#[cfg(test)]
mod tests;

/// 今のモード（[`Vim::mode`]）。定義は設定（`config`）からも使えるよう Vim より下の層にあり、
/// 外からは Vim のモードとしてこの名前で使う
pub use crate::mode::ModeKind;
pub use effect::{
    CommandLineKind, InsertSource, NormalLines, Notice, Overwrite, Reaction, ScreenPosition,
    TabRequest, Toggle, VimEffect, VimOption,
};
pub(crate) use guide::overview;
pub use guide::{
    CONTENT_ROWS, GuideContent, GuideEntry, GuideSection, KEY_GUIDE_DELAY, KeyGuide,
    LEADER_GUIDE_DELAY, PREVIEW_WIDTH, Waiting,
};
pub use headless::{GraphemeWrap, Handled, HeadlessEditor, Pressed, Taken};
pub use highlight::SearchHighlight;
pub use input::{Event, SelectionHead, View, Viewport, VisibleLines};
pub use input::{ScreenRow, ScreenRows, Wrap};
pub use jumplist::KeptJumps;
pub use keymap::Place;
pub use label_jump::{JumpTarget, Label};
pub use placed_cursors::{CursorsEvent, PlacedBy, PlacedCursors, Refusal};
pub use state::Settings;
pub use text::{grapheme_width, normal_mode_paste};
pub use undo_groups::{StepCut, UndoGroups};
pub use usage::{UsePlace, VimUse};

/// Ex コマンドの読み取り（`:` のパレットのテストが、選んだ行で渡すものと打ったものを読んだ結果で比べる）
#[cfg(test)]
pub(crate) use ex::{ExCommand, Lines};

use std::ops::Range;

use crate::key::{Key, KeyInput, Modifier, VimKey};
use crate::pattern::Direction;
use crate::text::TextSource;
use state::{
    CommandLineEdit, Highlight, LabelJump, Memory, Mode, OneCommand, Pending, SmartCase,
    TrailingLine, UndoOrigin,
};

/// `offset` のある行の最初の空白でない文字（空白だけの行なら最後の文字。`^` と同じ）。改行で終わるテキストの
/// 後ろの空の行なら、その 1 つ上の行で（Vim はそこを行として数えない）。
///
/// 検索バーですべて置換したあと、Neovim の `:%s` と同じ所（最後に置き換えた所の行のここ）にカーソルを置くのに使う
#[must_use]
pub fn first_non_blank_at<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    let text = text::VimText::new(text);
    text.first_non_blank(text.line(text.off_trailing_line(offset)))
}

/// Insert モードを抜けたときのカーソルの位置: `offset` の 1 文字左（行頭ならそのまま。Vim と同じ）。
/// Shell が [`VimEffect::EraseTypedEscape`] を当てたあと、消したあとのカーソルから求める
#[must_use]
pub fn cursor_leaving_insert<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    text::VimText::new(text).cursor_leaving_insert(offset)
}

/// Normal モードでカーソルを置ける位置に丸めた `offset`（改行の上には置かない: 行末なら行の最後の文字の頭へ。
/// 空の行はそのまま）。[`Event::SelectionChanged`] を受けた Vim が丸めるのと同じ所。
///
/// Shell が自分で置いたカーソルを Vim に知らせずに残すとき（検索バーで最後の一致を置き換えた。知らせると
/// フォーカスを置き直す）に、知らせたときと同じ所へ直すのに使う
#[must_use]
pub fn clamp_normal<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    text::VimText::new(text).clamp_normal(offset)
}

/// `]c` `[c` の行き先の行（0 始まり）。`changes` は変更の始まりの行（昇順）、`line` は今の行。
///
/// 回数分たどり、途中で尽きたらそこで止まる。1 つも動けなければ `None`（Neovim の差分モードと同じ。
/// 変更の中にいるときの `[c` は、その変更の始まりへ）
#[must_use]
pub fn change_line(
    changes: &[usize],
    line: usize,
    direction: Direction,
    count: usize,
) -> Option<usize> {
    let mut at = line;
    for _ in 0..count {
        let next = match direction {
            Direction::Forward => changes.get(changes.partition_point(|&start| start <= at)),
            Direction::Backward => changes[..changes.partition_point(|&start| start < at)].last(),
        };
        match next {
            Some(&next) => at = next,
            None => break,
        }
    }
    (at != line).then_some(at)
}

/// Vim の状態機械
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vim {
    settings: Settings,
    mode: Mode,
    pending: Pending,
    memory: Memory,
    /// 直前の [`Vim::handle`] でキーが失敗した（モーションが動けない・エラーを知らせた）。マクロの再生を止めるのに使う
    failed: bool,
    /// 直前の [`Vim::handle`] で決めた、打つモードの元に戻す段を切る所（[`Vim::step_cut`]）
    step_cut: Option<StepCut>,
    /// 直前の [`Vim::handle`] で走った、割り当ての表の行か Ex コマンドの一覧の行（[`Vim::used`]）
    used: Option<VimUse>,
    /// 再生中のマクロの深さ（0 なら再生していない）
    macro_depth: usize,
    /// Shell の `:norm` が押しているキーの入れ子の深さ（0 なら押していない。[`Vim::normal_keys_started`]）
    pressing_normal: usize,
    /// 打ったキーでなく、Neovim が打ち直すキー（`.` と、回数付きの置換モードの打ち直し）を処理している。
    /// 打ち直すキーは、Neovim の既定のキーの割り当て（`<C-W>` を `<C-G>u<C-W>` にするなど）を通らない
    retyping: bool,
    /// Insert モードの `Ctrl-O` のあと、Normal モードのコマンドを 1 つ待っているなら `Some`
    one_command: Option<OneCommand>,
    /// 改行で終わるテキストの後ろの空の行（終わりの空の行）を、行として覚えているか。キーなどを受けるたびに見る
    /// カーソル（Visual モードなら動く側の端、Insert モードで Vim の外で動いたなら動く前の位置も）が 1 度でも
    /// 乗ったら覚え、テキストが改行で終わらなくなったら忘れる（[`text::VimText::at_cursor`]）。改行で終わらなかった
    /// テキストが Vim の編集で改行で終わったときも覚える（[`TrailingLine::Edited`]）。ファイルを読み直したときも
    /// 忘れる（[`Vim::text_reloaded`]）
    trailing_line: TrailingLine,
    /// ラベルジャンプ（`gs`）の途中なら `Some`（Normal / Visual モードのときだけ。打ちかけのキーは空のまま）
    label_jump: Option<LabelJump>,
    /// Vim の外で、改行で終わるテキストの最後の改行まで選んだ（すべてを選択・終わりまでのドラッグ）Visual モードの間は
    /// `true`。選択はエディタの描く終わりの空の行まで届いているので、選択がまだ最後の改行まで届いていれば、当てる `d`
    /// などは最後の改行まで消す（`visual_operand`）。終わりの空の行は行として覚えない（`G` `j` `Go` は変えない）。
    /// Visual モードを抜けたら `false`（抜ける前の選択と一緒に覚え、`gv` で選び直したら戻す）
    selected_through_final_newline: bool,
    /// 元に戻した・やり直したカーソルを、変わった行に置くときの列（元に戻すキーを打ったときの保ちたい列。
    /// [`Vim::prepare_rewind`]・[`Vim::cursor_after_rewind`]）。回数分を戻す間は同じ列（Neovim と同じ）
    rewind_column: text::DisplayColumn,
    /// 回数付きの元に戻す・やり直す（`2u`）で、このあとエディタが 1 段戻したカーソルを置いて知らせるたびに、その所を
    /// 次の段の飛ぶ前の位置として覚える残りの数（Neovim は段ごとに戻す前のカーソルで `setpcmark` する）。ほかの
    /// 知らせやキーを受けたら 0
    rewind_jumps: usize,
    /// 直前の [`Vim::handle`] で、置いたカーソルに起きたこと（[`Vim::cursors_event`]）
    cursors_event: Option<CursorsEvent>,
    /// 直前の [`Vim::handle`] を始めたときの置いたカーソル（[`Vim::placed_cursors_before_key`]）
    placed_before_key: PlacedCursors,
    /// 打ち始めのカーソル（[`UndoOrigin`]）。そのコマンドの最初の編集の前に、エディタへ伝えたら捨てる
    /// （[`VimEffect::CursorBeforeChange`]）
    undo_origin: Option<UndoOrigin>,
}

impl Default for Vim {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl Vim {
    /// Normal モードで始める
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            mode: Mode::Normal,
            pending: Pending::default(),
            memory: Memory::default(),
            failed: false,
            step_cut: None,
            used: None,
            macro_depth: 0,
            pressing_normal: 0,
            retyping: false,
            one_command: None,
            trailing_line: TrailingLine::Forgotten,
            label_jump: None,
            selected_through_final_newline: false,
            rewind_column: text::DisplayColumn::At(0),
            rewind_jumps: 0,
            cursors_event: None,
            placed_before_key: PlacedCursors::default(),
            undo_origin: None,
        }
    }

    /// 元に戻した・やり直したあとにカーソルを置く所（エディタが履歴のパッチを当てたあとのテキスト `text` の
    /// オフセット）。変える前のカーソルならその所、変わった行ならその行の、元に戻すキーを打ったときの保ちたい列
    /// （Neovim の既定の `nostartofline`。Normal モードで置ける位置に丸める）。行を変えていなければ元に戻す前のカーソル
    /// のまま。
    ///
    /// エディタ（Shell・Harness・再生の写し）は、ここへ置いたあと [`Event::SelectionChanged`] を渡す（Normal モードの
    /// 位置に直す）
    #[must_use]
    pub fn cursor_after_rewind<T: TextSource + ?Sized>(
        &self,
        text: &T,
        after: crate::text::history::CursorAfter,
    ) -> usize {
        match after {
            crate::text::history::CursorAfter::At(at)
            | crate::text::history::CursorAfter::Unmoved(at) => at,
            // 打つモード（エディタが Vim のキーを通さずに戻した Cmd-Z）なら、保ちたい列が行末より右なら行末に置く
            // （Normal モードなら最後の文字の上。Neovim の `Ctrl-O u` も、戻った Insert モードでは行末の後ろへ）
            crate::text::history::CursorAfter::OnLine(line) => {
                let text = text::VimText::new(text);
                let width = self.settings.shift_width;
                let at = text.display_offset(line, self.rewind_column, width);
                if self.mode().types_text() {
                    at
                } else {
                    text.clamp_normal(at)
                }
            }
        }
    }

    /// 元に戻した・やり直したカーソルを決めるときに、終わりの空の行を行に数えるか（行として覚えているか。
    /// [`crate::text::history::Replay::cursor_tracker`] に渡す）
    #[must_use]
    pub fn empty_last_line(&self) -> crate::text::history::EmptyLastLine {
        if self.remembers_trailing_line() {
            crate::text::history::EmptyLastLine::Counted
        } else {
            crate::text::history::EmptyLastLine::Uncounted
        }
    }

    /// 元に戻す・やり直す前に呼ぶ（`u` `Ctrl-R` `:u` `:red` と、エディタが Vim のキーを通さずに戻すメニュー・Cmd-Z）:
    /// 変わった行に置くときの列を、今のカーソル `cursor`（`text` の中）の保ちたい列にする。置いたあとの保ちたい列は、
    /// 置いた所から決め直す（Neovim と同じ）
    pub fn prepare_rewind<T: TextSource + ?Sized>(&mut self, text: &T, cursor: usize) {
        let width = self.settings.shift_width;
        self.rewind_column = self.memory.desired_column.take().unwrap_or_else(|| {
            text::DisplayColumn::At(text::VimText::new(text).cursor_display_column(cursor, width))
        });
    }

    /// 設定を変える（設定ファイルを読み直したときなど）。跳ぶ途中にラベルジャンプを設定で切った（表に跳ぶキーが
    /// ない）なら、跳ぶ途中もやめる（表を見るのは跳ぶ途中のときだけ。ふだんは文書の知らせのたびに呼ばれる）
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
        if self.label_jump.is_some() && self.label_jump_keys().is_none() {
            self.stop_label_jump();
        }
    }

    /// ファイルを読み直した（開き直した）: 終わりの空の行を行として覚えていたら忘れる（ファイルから開いただけの
    /// テキストと同じく、最後の改行は最後の行の終わりの印）。ラベルジャンプの途中ならやめる（候補が古いテキストの所になる）
    pub fn text_reloaded(&mut self) {
        self.trailing_line = TrailingLine::Forgotten;
        self.stop_label_jump();
        // 置いたカーソルと前の組も消す（読み直した中身では、置いた所が同じ字を指すとは限らない）
        self.memory.placed = PlacedCursors::default();
        self.memory.last_placed = None;
        self.memory.cascade_origin = None;
    }

    /// 読み込み中のタブ（仮の画面）に、読んだ中身を入れた（`text` は入れたあとのテキスト、`cursor` は入れたあとの
    /// カーソル）。画面を作り直さないので、モード・打ちかけのキー・開いているコマンドライン・レジスタ・マクロ・検索の語・
    /// 直前の変更（`.`）はそのまま続く。
    ///
    /// - 読み直したとき（[`Self::text_reloaded`]）と同じく、終わりの空の行の覚え・ラベルジャンプの途中・置いたカーソルを
    ///   捨てる
    /// - 開いているコマンドラインの起点（取り消したときに戻す所・インクリメンタル検索の起点）と、Visual モードの選択
    ///   （コマンドラインが覚えている Visual も）を、入れたあとのカーソルに置き直す。打ち始めのカーソルも置き直す
    /// - 空の中身で覚えた場所（マーク・飛ぶ前の位置・最後に Insert モードを抜けた位置・直前の Visual の選択・ジャンプの
    ///   一覧・`U` で戻す行・保ちたい列）を捨てる。どれも空の中身の先頭を指していて、読んだ中身の場所ではない
    ///
    /// 置き直す所は、Normal モードでカーソルを置ける位置に丸めた `cursor`（終わりの空の行なら最後の行の頭）。返すのは、
    /// エディタに置いてほしいカーソルか選択（Visual モードと、Visual から開いたコマンドラインなら選択）。Shell は、
    /// [`Event::SelectionChanged`] を渡す代わりにこれを当てる（渡すと、打ちかけのキーを捨て、空の選択を見て Visual
    /// モードを抜ける）
    pub fn text_populated<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        cursor: usize,
    ) -> Vec<VimEffect> {
        self.text_reloaded();
        let vim_text = text::VimText::new(text);
        let at = vim_text.clamp_normal(vim_text.off_trailing_line(cursor));
        let memory = &mut self.memory;
        memory.marks.clear();
        memory.previous_context = None;
        memory.last_visual = None;
        memory.jumps = jumplist::JumpList::default();
        memory.line_undo.saved = None;
        memory.desired_column = None;
        if let Some(origin) = &mut self.undo_origin {
            origin.at = at;
        }
        let collapsed = |visual: &mut state::Visual| {
            visual.anchor = at;
            visual.head = at;
            *visual
        };
        let visual = match &mut self.mode {
            Mode::Visual(visual) => Some(collapsed(visual)),
            Mode::CommandLine(line) => {
                line.origin = at;
                line.visual.as_mut().map(collapsed)
            }
            Mode::Normal => None,
            // 読み込み中は打つモードに入らない（入るのを止めている）。入っていたら、そのままの所に置く
            Mode::Insert(_) | Mode::Replace(_) => return vec![VimEffect::MoveCursor(cursor)],
        };
        let Some(visual) = visual else {
            return vec![VimEffect::MoveCursor(at)];
        };
        let char_at = at..vim_text.next(at).min(vim_text.len());
        let effect = match visual.kind {
            state::VisualKind::Char => VimEffect::Select(char_at),
            state::VisualKind::Line => {
                VimEffect::Select(vim_text.line_range_with_newline(vim_text.line(at)))
            }
            // 矩形は行の中の文字だけを選ぶ（空の行なら選ぶ文字がなく、カーソルの所だけ）
            state::VisualKind::Block => {
                let in_line = char_at.end.min(vim_text.line_range(vim_text.line(at)).end);
                let block = at..in_line.max(at);
                VimEffect::SelectBlock(vec![block])
            }
        };
        vec![effect]
    }

    /// 保存で、空にしてから入れ直したテキストの末尾に改行を足した（[`crate::app::document::Document::adds_final_newline`]）:
    /// 終わりの空の行を行として覚えていたら忘れる（足した改行が、その行の終わりの印になる）
    pub fn final_newline_added(&mut self) {
        self.trailing_line = TrailingLine::Forgotten;
    }

    /// ラベルジャンプの途中ならやめる（候補とラベルを捨てる。カーソルも選択もそのまま）。Shell が、選択の動かない
    /// テキストの変更（候補が古い所を指す）と、タブがフォーカスを失ったときに呼ぶ
    pub fn stop_label_jump(&mut self) {
        self.label_jump = None;
    }

    /// Vim の外で Visual モードを捨てる（カーソルは動かさない。Vim のキーで抜けるのは `escape_visual`）。
    /// Visual モード（文字・行・矩形）なら Normal モードに戻す。Insert モードの `Ctrl-O` から入った Visual モードなら、
    /// キーで抜けたときと同じく Insert モードへ戻る（Neovim も、`Ctrl-O v` の Visual モードを抜ければ Insert モード）。
    /// エディタへの依頼は出さない。
    ///
    /// Shell が自分で選択を置いて、Visual モードの選択を捨てるときに呼ぶ（検索バーが一致を選んだとき）。
    /// マウスのクリックなど Vim の外で選択が空になったとき（[`Event::SelectionChanged`]）も、Vim がここを通る。
    /// カーソルは動かさない（Normal モードのカーソルは、次に渡すエディタの選択の頭）。打ちかけのキーは捨てる。
    /// `gv` と `'<` `'>` のために、抜ける前の選択を覚える（キーで抜けたときと同じ。Neovim はどう抜けても覚える）
    pub fn drop_visual<T: TextSource + ?Sized>(&mut self, text: &T) {
        let Some(last) = self.visual_to_remember(&text::VimText::new(text)) else {
            return;
        };
        self.memory.last_visual = Some(last);
        self.mode = Mode::Normal;
        self.memory.desired_column = None;
        self.pending = Pending::default();
        self.label_jump = None;
        if self.one_command.is_some() {
            self.resume_insert();
        }
    }

    /// ほかのタブへ移ったので、Visual モードを抜ける（[`Self::drop_visual`]）。Visual の `gt` と同じく、上下に動く
    /// ときの列は保つ（`vj$` で移り、戻って `j` を打つと行末へ。Neovim と同じ）
    pub fn drop_visual_for_tab<T: TextSource + ?Sized>(&mut self, text: &T) {
        let column = self.memory.desired_column;
        let visual = self.mode.visual().is_some();
        self.drop_visual(text);
        if visual && self.mode == Mode::Normal {
            self.memory.desired_column = column;
        }
    }

    /// Insert モードの `Ctrl-O` のコマンドを終えて、Insert モードへ戻る（カーソルは動かさない）。`.` には、戻ってから
    /// 打ち始めた入力を `i` として残す（`engine/one_command.rs` の `start_typing`。マクロも同じ）。`U` で戻す行は、
    /// Insert モードに入ったときと同じく、次にテキストを変えるときに覚える（Neovim の `ins_need_undo`）
    fn resume_insert(&mut self) {
        self.one_command = None;
        self.mode = Mode::Insert(state::Insert::default());
        self.memory.desired_column = None;
        let line_undo = &mut self.memory.line_undo;
        line_undo.on_next_change = true;
        line_undo.before_escape = None;
        self.memory.recording = Some(state::ChangeRecording {
            keys: vec![crate::key::KeyInput::plain(
                crate::key::Key::Char('i'),
                crate::key::Millis(0),
            )],
            resumed: true,
            ..state::ChangeRecording::default()
        });
    }

    /// Visual モードを抜けるとき（`gv` で選び直すとき）に覚えるもの: 今の選択の両端の行と列と、そのとき保っていた列。
    /// Visual モードでなければ `None`
    fn visual_to_remember<T: TextSource + ?Sized>(
        &self,
        text: &text::VimText<'_, T>,
    ) -> Option<state::LastVisual> {
        let mark = |offset: usize| {
            let line = text.line(offset);
            state::Mark {
                line,
                column: offset - text.line_range(line).start,
            }
        };
        self.mode.visual().map(|selection| state::LastVisual {
            kind: selection.kind,
            anchor: mark(selection.anchor),
            head: mark(selection.head),
            column: self.memory.desired_column,
            through_final_newline: self.selected_through_final_newline,
        })
    }

    /// 終わりの空の行を行として覚えているか（カーソルが乗った・Vim の編集で足した）。テキストが改行で終わるかは
    /// 見ない（使う所で [`text::VimText::at_cursor`] が見る）
    fn remembers_trailing_line(&self) -> bool {
        self.trailing_line != TrailingLine::Forgotten
    }

    /// Vim の外（マウスなど）でカーソルが動いた先が、改行で終わるテキストの後ろの空の行（エディタコンポーネントは
    /// 行として描く）で、Vim がその行を行として覚えていなければ（ファイルから開いただけのテキストなど。`j` `G` も
    /// 行かない）、`k` と同じく最後の行の行頭。ほかはそのまま。
    ///
    /// Shell は、利用者がマウスなどでそこへ動かしたら（Insert モードを除く）、置き直してから Vim に知らせる。
    /// 入れてしまうと、カーソルが乗ったので Vim がその行を覚え、開いた直後と `j` `G` の動きが変わる。
    /// Shell が自分で置いたもの（チャットの書き始め・差分の印の行など）は置き直さない
    #[must_use]
    pub fn off_trailing_line<T: TextSource + ?Sized>(&self, text: &T, offset: usize) -> usize {
        if self.remembers_trailing_line() {
            offset
        } else {
            text::VimText::new(text).off_trailing_line(offset)
        }
    }

    #[must_use]
    pub fn mode(&self) -> ModeKind {
        self.mode.kind()
    }

    /// 直前の [`Vim::handle`] で、打つモードの元に戻す段を切るなら、その所: 打った `Ctrl-W` `Ctrl-U` の前と、Insert
    /// モードの `Ctrl-O` のコマンドを打ち終えて戻ったあと（コマンドが自分で Insert モードに入った `o` `cw` は含まない）。
    /// エディタは [`UndoGroups::before_effects`] と [`UndoGroups::after_effects`] に渡す（Neovim と同じ段になる）
    #[must_use]
    pub fn step_cut(&self) -> Option<StepCut> {
        self.step_cut
    }

    /// 直前の [`Vim::handle`] でキーが失敗したか（モーションが動けない・戻す段がない・エラーを知らせた）。
    /// `:norm` のキーを押す Shell が、その行の残りのキーをやめるのに使う（Neovim と同じ）
    #[must_use]
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// 直前の [`Vim::handle`] で走った、キーの割り当ての表の行か Ex コマンドの一覧の行（なければ `None`。
    /// 1 回の `handle` で高々 1 つ）。Shell は `handle` のたびに読んで数える。
    ///
    /// キーは、表を引いて行を実行したとき（オペレータを重ねた `guu` の 2 つ目の `u` は、そのオペレータの行を
    /// オペレータのあとの場所で）。Ex コマンドは、確定した文字列を読めたとき。再生の中（`.`・マクロ・`:g` の中・
    /// 回数付きの打ち直し）で走ったものは入らない（`@a` の `@` や `:g` そのものは入る）。表の外のキーと
    /// `<Leader>` も入らない（[`VimUse`] のモジュールの説明）
    #[must_use]
    pub fn used(&self) -> Option<VimUse> {
        self.used
    }

    /// 置いたカーソル（バイトオフセットの昇順・重複なし。主のカーソルと同じ所のものも含む）。Shell が描く
    #[must_use]
    pub fn placed_cursors(&self) -> &[usize] {
        self.memory.placed.as_slice()
    }

    /// 直前のキー（[`Vim::handle`]）を始めたときの置いたカーソル。エディタは、キーの依頼を当てる前に、元に戻す段の
    /// 変える前の組として預ける（[`crate::text::history::EditHistory::set_placed_before`]。cascade で変わる前の組）
    #[must_use]
    pub fn placed_cursors_before_key(&self) -> &[usize] {
        self.placed_before_key.as_slice()
    }

    /// 元に戻した・やり直したあと、置いたカーソルを段が覚えていた組にする
    /// （[`crate::text::history::Replay::restored_placed`]。Neovim は、消した所にあった置いたカーソルも元の字の上へ
    /// 戻す）。エディタは、パッチを当てて置いたカーソルを追従させたあとに呼ぶ
    pub fn restore_placed_cursors(&mut self, positions: &[usize]) {
        if let Ok(placed) = PlacedCursors::new(positions.iter().copied()) {
            self.memory.placed = placed;
        }
    }

    /// 置いたカーソルか前の組（`gQ` で戻すもの）を持っていて、Vim の外の編集を知らせてほしいか
    /// （[`Vim::text_edited`]）。持っていない間は知らせなくてよい
    #[must_use]
    pub fn follows_edits(&self) -> bool {
        !self.memory.placed.is_empty() || self.memory.last_placed.is_some()
    }

    /// Vim の外の編集の知らせ: テキストの `replaced` にあった `old` を `new` に置き換えた（打鍵・日本語入力の確定・
    /// 貼り付け・元に戻す・やり直す・エディタに任せた Enter や Tab など）。置いたカーソルと前の組を、前後の同じ所を
    /// 除いた変わった所（`placed_cursors::narrowed`）に追従させる。
    ///
    /// Vim が頼んだ置き換え（[`VimEffect::Replace`]）は Vim が自分で数えるので、知らせない（2 度ずらす）。
    /// Insert モードで打った文字列は、ちょうどその位置の置いたカーソルの字の前に入る（`Follow::Push`）
    pub fn text_edited(&mut self, replaced: &Range<usize>, old: &str, new: &str) {
        let (span, inserted) = placed_cursors::narrowed(replaced, old, new);
        let follow = if matches!(self.mode, Mode::Insert(_)) {
            Follow::Push
        } else {
            Follow::Shift
        };
        self.shift_cursors(&span, inserted, follow);
    }

    /// 置いたカーソル・前の組・変更を始めたときの主のカーソルを、編集に追従させる
    fn shift_cursors(&mut self, replaced: &Range<usize>, inserted: usize, follow: Follow) {
        let memory = &mut self.memory;
        match follow {
            Follow::Shift => memory.placed.shift(replaced, inserted),
            Follow::Push => memory
                .placed
                .push(replaced, inserted, memory.cascade_origin),
        }
        if let Some(last) = &mut memory.last_placed {
            last.shift(replaced, inserted);
        }
        if let Some(origin) = &mut memory.cascade_origin {
            *origin = placed_cursors::shifted(*origin, replaced, inserted);
        }
    }

    /// Vim が頼んだ置き換え（主のカーソルの変更）に、置いたカーソルを追従させる。ちょうどその位置に入った文字列は、
    /// 置いたカーソルの字の前に入る（[`Follow::Push`]。`O` で開いた行の上の行頭のカーソルは、元の行と一緒に下がる）
    fn follow_requested_edit(&mut self, replaced: &Range<usize>, inserted: usize) {
        self.shift_cursors(replaced, inserted, Follow::Push);
    }

    /// 置いたカーソルを消す（Vim の外で複数の選択を作った: 「次の同じ語を選ぶ」。2 つの仕組みを同時に持たない）。
    /// `main` は主のカーソル（`gQ` で、消した組と一緒に戻す）
    pub fn clear_placed_cursors(&mut self, main: usize) {
        if self.memory.placed.is_empty() {
            return;
        }
        let cursors = std::mem::take(&mut self.memory.placed);
        self.memory.last_placed = Some(placed_cursors::LastPlaced { cursors, main });
    }

    /// 直前の [`Vim::handle`] で、置いたカーソルに起きたこと（Shell がログに書く）
    #[must_use]
    pub fn cursors_event(&self) -> Option<CursorsEvent> {
        self.cursors_event
    }

    /// 打ったキーでなく、再生するキーを処理しているか（`.`・マクロ・`:g` の中・回数付きの打ち直し）
    fn replaying(&self) -> bool {
        self.macro_depth > 0 || self.retyping
    }

    /// Shell の `:norm` がキーを押し始めた（押し終えたら [`Event::NormalKeysFinished`]。マクロの中の `:norm` で
    /// 入れ子になる）。押している間のキーは、記録中のマクロに入れない（Neovim と同じ。記録に残るのは、打った
    /// `:norm …` の確定だけ）。`:norm` の中の `q` で記録を始める・止めるのは、打ったときと同じ
    pub fn normal_keys_started(&mut self) {
        self.pressing_normal += 1;
    }

    /// Shell の `:norm` がキーを押し終えた（[`Event::NormalKeysFinished`]）
    fn normal_keys_finished(&mut self) {
        self.pressing_normal = self.pressing_normal.saturating_sub(1);
    }

    /// Shell の `:norm` がキーを押している間か（[`Vim::normal_keys_started`]）
    #[must_use]
    pub fn pressing_normal(&self) -> bool {
        self.pressing_normal > 0
    }

    /// Shell の `:norm` が押している深さ（入れ子の数。押していなければ 0）
    pub(crate) fn normal_depth(&self) -> usize {
        self.pressing_normal
    }

    /// 今の飛ぶ前の位置（印 `''` とジャンプリスト）を取っておく（[`Vim::restore_jumps`] で戻す）。
    /// Shell が `:norm` で各行の行頭へキー（`{行}G0`）で動くのを、飛ぶ移動として覚えないのに使う（Neovim は `:norm` の
    /// 行へカーソルを置くだけ）。`:g` から押したキーの間に取っておくものは、頼み（[`VimEffect::RunNormal`]）に付ける
    #[must_use]
    pub fn kept_jumps(&self) -> KeptJumps {
        KeptJumps {
            context: self.memory.marks.get(&'\'').copied(),
            previous_context: self.memory.previous_context,
            jumps: self.memory.jumps.clone(),
        }
    }

    /// [`Vim::kept_jumps`] で取っておいた飛ぶ前の位置に戻す
    pub fn restore_jumps(&mut self, kept: KeptJumps) {
        match kept.context {
            Some(context) => self.memory.marks.insert('\'', context),
            None => self.memory.marks.remove(&'\''),
        };
        self.memory.previous_context = kept.previous_context;
        self.memory.jumps = kept.jumps;
    }

    /// `c)` `cas` などで Insert モードに入って、まだ決めていない `''` を、今のカーソル（`cursor`）で決める: カーソルが
    /// `''` と同じなら 1 つ前の `''` に戻す（Neovim は Insert モードを抜けたときに `checkpcmark` する）。
    ///
    /// ふだんは Insert モードを抜けたあとの最初のキーで決める。Shell の `:norm` は、各行のキーを押し終えたら
    /// （次の行の行頭へキーで動く前に）呼ぶ。動くキーの間は飛ぶ前の位置を取っておいて戻す（[`Vim::kept_jumps`]）ので、
    /// そこで決めると決めたことまで戻り、次の行のカーソルで決め直してしまう
    pub fn settle_jump<T: TextSource + ?Sized>(&mut self, text: &T, cursor: usize) {
        let Some(previous) = self.memory.previous_context.take() else {
            return;
        };
        if self.memory.marks.get(&'\'') == Some(&jumplist::place_of(text, cursor)) {
            self.memory.marks.insert('\'', previous);
        }
    }

    /// 1 つのコマンド（Neovim の `normal_cmd`）を打ち終えたところか: Normal / Visual モードで、前置きや `f` `m` `i`
    /// などのあとの文字を待っておらず、回数を打ちかけていない。オペレータやレジスタの名前だけを打ったところ（`d` `"a`）も、
    /// Neovim では 1 つのコマンドを終えている（そこで `checkpcmark` する）。
    ///
    /// Shell の `:g/pattern/norm` が、最初のコマンドのあとで `''` を決めるのに使う（[`KeptJumps::settle`]）
    #[must_use]
    pub fn ended_command(&self) -> bool {
        matches!(self.mode, Mode::Normal | Mode::Visual(_))
            && self.one_command.is_none()
            && self.pending.continuation.is_none()
            && self.pending.count.is_none()
            && self.label_jump.is_none()
    }

    /// Visual モードのカーソル（選択の動く側の端の文字）。Visual モードでなければ `None`。
    ///
    /// エディタの選択の端（`cursor`）は文字の後ろや次の行の頭にあるので、画面はこの位置にカーソルを描く
    #[must_use]
    pub fn visual_head(&self) -> Option<usize> {
        self.mode.visual().map(|visual| visual.head)
    }

    /// 今の行に印（行の背景と行番号の色）を付けるか。Visual の選択が画面に残っている間
    /// （Visual モードと、Visual から開いたコマンドライン）は付けない。
    ///
    /// エディタコンポーネントは選択の終わりの行を今の行として塗る。Visual の選択の終わりはカーソルの行とは
    /// 限らない（行単位の選択の終わりは次の行の頭、上へ伸ばした選択の終わりは起点の側）ので、塗るとカーソルと
    /// 違う行に印が付く。選択の色で範囲は見えているので、選択が見えている間は印を出さない
    #[must_use]
    pub fn marks_current_line(&self) -> bool {
        !self.mode.shows_visual_selection()
    }

    /// 記録中のマクロのレジスタ（`qa` のあとなら `a`）。ステータスバーに出す
    #[must_use]
    pub fn recording_macro(&self) -> Option<char> {
        self.memory
            .macro_recording
            .as_ref()
            .map(|recording| recording.register)
    }

    /// ステータスバーに出す入力途中のキー（例: `2d`）。Insert モードの `Ctrl-O` のあとは、頭に `(insert)`
    /// （コマンドを打ち終えたら Insert モードへ戻る。Vim の `-- (insert) --`）。ラベルジャンプの途中は、跳ぶキーと
    /// そのあとに打った文字（`gsab`）
    #[must_use]
    pub fn pending_keys(&self) -> String {
        let keys = match &self.label_jump {
            Some(jump) => format!(
                "{}{}{}",
                self.label_jump_keys().unwrap_or_default(),
                jump.typed,
                jump.head().map_or_else(String::new, String::from)
            ),
            None => self.pending.keys_typed(),
        };
        match self.one_command {
            Some(_) => format!("(insert) {keys}").trim_end().to_string(),
            None => keys,
        }
    }

    /// 次に `input` を受けると、Normal モードで前置きなしに（回数は付けてよい）打ったジャンプリストをたどるキー
    /// （`Ctrl-O` `Ctrl-I`）になるなら、その向き（Shell が、たどれたかを Vim に渡したあとでログに書く）
    #[must_use]
    pub fn jump_key(&self, input: KeyInput) -> Option<Direction> {
        let (Key::Char(ch), Modifier::Control) = (input.key, input.modifier) else {
            return None;
        };
        if self.mode() != ModeKind::Normal
            || !self.pending_keys().chars().all(|ch| ch.is_ascii_digit())
        {
            return None;
        }
        // キーの表は、設定から作った表（Vim が読むのと同じ。`vim.label_jump` を切ったときは `gs` の行がない）
        let bound = keymap::lookup(
            self.settings.bindings,
            None,
            VimKey::Control(ch),
            Place::Normal,
        );
        match bound {
            Some(keymap::Bound::Command(keymap::KeyCommand::Jump(direction))) => Some(direction),
            _ => None,
        }
    }

    /// ラベルジャンプ（`gs`）の今の候補と、あと打つラベル（オフセットの順）。跳ぶ途中でないか、
    /// まだ何も打っていなければ空。2 文字のラベルの頭を打ったら、その頭の候補だけで、ラベルは 2 文字目。
    /// 画面は、一致を塗り、ラベルを一致のすぐ後ろの文字（2 文字のラベルなら 2 文字）の上に重ねて描く
    #[must_use]
    pub fn label_jump_targets(&self) -> Vec<JumpTarget> {
        self.label_jump
            .as_ref()
            .map_or_else(Vec::new, LabelJump::shown)
    }

    /// 次の入力で、見えている文字（[`Viewport::visible_text`]）を読むかもしれないか: 跳ぶ途中か、キーを打ちかけて
    /// いる（跳ぶキー `gs` は `g` のあとに打つので、打ちかけがなければ跳び始めない）。Shell は、見えている文字を
    /// 段ごとに位置を当てて求めるので、要るときだけ求める
    #[must_use]
    pub fn needs_visible_text(&self) -> bool {
        self.label_jump.is_some() || !self.pending.is_idle()
    }

    /// ラベルジャンプのキーの書き方（表の行から。`gs`）。表に跳ぶキーがなければ `None`（設定で切った）
    fn label_jump_keys(&self) -> Option<String> {
        self.settings
            .bindings
            .iter()
            .find(|binding| binding.bound == keymap::Bound::Command(keymap::KeyCommand::LabelJump))
            .map(|binding| keymap::key_name(binding.lead, binding.chord))
    }

    /// 開いているコマンドラインの種類と入力中の文字列
    #[must_use]
    pub fn command_line(&self) -> Option<(CommandLineKind, &str)> {
        match &self.mode {
            Mode::CommandLine(line) => Some((line.prompt, &line.text)),
            _ => None,
        }
    }

    /// 強調表示する検索（Vim の 'hlsearch'）。なければ `None`。
    ///
    /// 検索のコマンドライン（`/` `?`）を打ち始めたら、入力中のパターン（空なら何も出さない）で、飛ぶ先の一致を
    /// 濃くする。それ以外は直前の検索のパターンで、カーソルのある一致を濃くする（[`SearchHighlight::marks`]）。
    /// `:nohlsearch` で消してから探し直していなければ `None`
    #[must_use]
    pub fn search_highlight(&self) -> Option<SearchHighlight> {
        if let Mode::CommandLine(line) = &self.mode
            && line.prompt != CommandLineKind::Ex
            && let CommandLineEdit::Started { target } = &line.typing
        {
            let case = self.memory.case.applying(SmartCase::Applies);
            let current = highlight::Current::Target(target.clone());
            return SearchHighlight::new(&line.text, case.sensitivity(&line.text), current);
        }
        let search = self.memory.last_search.as_ref()?;
        if search.highlight == Highlight::Hidden {
            return None;
        }
        let case = self.memory.case.applying(search.smart_case);
        let current = highlight::Current::AtCursor;
        SearchHighlight::new(&search.pattern, case.sensitivity(&search.pattern), current)
    }

    /// 起きたことを受け取って状態を進め、エディタへの依頼を返す
    pub fn handle<T: TextSource + ?Sized>(
        &mut self,
        event: Event<'_>,
        view: &View<'_, T>,
    ) -> Reaction {
        self.placed_before_key.clone_from(&self.memory.placed);
        engine::handle(self, event, view)
    }
}

/// 編集への置いたカーソルの追従のしかた
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follow {
    /// ちょうどその位置に入った文字列の前に残る（[`placed_cursors::shifted`]。元に戻す・貼り付けなど）
    Shift,
    /// ちょうどその位置に入った文字列の後ろへずれる（[`placed_cursors::pushed`]。主のカーソルの変更と、Insert モードで
    /// 打った文字列。変更を始めたときに主のカーソルの所にあったカーソルは、主のカーソルと一緒に動くので前に残る）
    Push,
}
