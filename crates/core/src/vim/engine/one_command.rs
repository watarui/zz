//! Insert モードの `Ctrl-O`: Normal モードのコマンドを 1 つ打ち、打ち終えたら Insert モードへ戻る（Neovim と同じ）
//!
//! `Ctrl-O` は Esc と同じく入力を終える（`.` とマクロに残し、何も打っていない自動の字下げを消し、矩形の挿入を
//! ほかの行にも入れる）。回数付きの入力の残りは足さない。カーソルは行末にいたときだけ 1 文字左へ。
//! コマンドを打ち終えたら（入力途中のキーがなく Normal モードにいる）、そこから Insert モードへ戻る。Visual モードと
//! コマンドラインの間は待つ（`Ctrl-O vjd` `Ctrl-O :s/a/b/`）。コマンドが自分で Insert・置換モードに入ったら
//! （`o` `cw` `R` など）、そのまま戻らない。
//!
//! 戻る位置は Neovim に合わせる（Neovim は戻るまでの間、行末の後ろにもカーソルを置ける）:
//! - 行末で `Ctrl-O` を押して（そのあと `0` `^` で動いていなければ）同じ番号の行の最後の文字の上にいるか、
//!   上下に動くときの列がカーソルより右
//!   （`$` `g$` のあと・短い行へ `j`）で最後の文字の上にいるなら、行末へ
//! - 消して（`x` `dw` `D` `vld` …）行末に残ったら、行末へ。`~` で行の最後の文字を変えたときも
//! - `dd` `<<` `Vd` などで列を保って移り、行末より右なら行末へ（`Landing::Kept`）。`J` で空白だけの行を
//!   つないだら、つないだ所（行末）へ
//! - Visual モードの選択が行末から始まっていて（`vk` で短い行へ）、コマンドのあとそこにいたら、行末へ
//! - `p` `P` で 1 行の文字列を貼ったら、貼った文字列の後ろへ
//!
//! `.` には、戻ってから打ち始めた入力を `i` として残す（何も打たずに抜けたら、コマンドか前の入力のまま）。
//! マクロには `Ctrl-O` をキーとして残し、再生でも同じく戻る。

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::TextSource;
use crate::vim::effect::VimEffect;
use crate::vim::input::Event;
use crate::vim::keymap::Lead;
use crate::vim::state::{
    ChangeRecording, Continuation, Insert, Mode, OneCommand, Pending, Visual, VisualKind,
};
use crate::vim::text::{DisplayColumn, VimText};
use crate::vim::undo_groups::StepCut;

use super::Step;
use super::insert::untouched_indent;
use super::repeat::{Replay, cursor_after, replacements};

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Insert モードの `Ctrl-O`: 入力を終えて Normal モードへ。コマンドを 1 つ打ち終えたら戻る
    /// （[`Self::finish_one_command`]）
    pub(super) fn insert_one_command(&mut self, input: KeyInput) {
        let Mode::Insert(insert) = &self.vim.mode else {
            return;
        };
        let cursor = self.view.selection.start;
        let line = self.text.line(cursor);
        let end_of_line = cursor == self.text.line_range(line).end;
        let indent = untouched_indent(&self.text, &insert.on_leave, cursor, cursor);
        let column = self.text.display_column(cursor, self.tab_width());
        // 自動の字下げは行頭から行末まで（消したら、カーソルは行頭）
        let cursor = match indent {
            Some(indent) => {
                let start = indent.start;
                self.replace(indent, "");
                start
            }
            None => cursor,
        };
        self.remember_insert(cursor);
        self.record_macro_insert_then(cursor, input);
        self.record_inserted_text(cursor);
        let leave_at = self.replicate_block_insert(cursor);
        self.vim.mode = Mode::Normal;
        let target = match leave_at {
            Some(at) => at,
            None if end_of_line => self.text.cursor_leaving_insert(cursor),
            None => cursor,
        };
        self.move_cursor(target);
        // 上下に動くときの列は、入力していた列（行末なら、左へ動く前の列。Neovim の `curswant`）
        self.vim.memory.desired_column = end_of_line.then_some(DisplayColumn::At(column));
        self.vim.one_command = Some(OneCommand {
            end_of_line: end_of_line.then_some(line),
        });
    }

    /// Insert モードのキーの前の、脱出シーケンス（`jk`）の 1 文字目を打った直後か（[`Self::start_typing`] に渡す）
    pub(super) fn escape_pending(&self) -> bool {
        matches!(&self.vim.mode, Mode::Insert(insert) if insert.pending_escape.is_some())
    }

    /// Insert モードのキーを処理したあと: 文字・Enter・Tab を打ったなら、`.` とマクロに残す入力の始まりがまだ
    /// なければ（`Ctrl-O` から戻ったばかり）、そこにする。脱出シーケンスの 1 文字目は、続けて抜けたら消えるので
    /// まだ数えない（次のキーで抜けなかったら、その文字から）。`pending` はキーの前に 1 文字目を打っていたか
    pub(super) fn start_typing(&mut self, key: Key, control: bool, pending: bool) {
        let typing = !control && matches!(key, Key::Char(_) | Key::Enter | Key::Tab);
        let Mode::Insert(insert) = &self.vim.mode else {
            return;
        };
        if !typing
            || matches!((key, insert.pending_escape), (Key::Char(ch), Some((first, _))) if ch == first)
        {
            return;
        }
        let cursor = self.view.selection.start;
        let start = if pending {
            self.text.previous(cursor)
        } else {
            cursor
        };
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start.get_or_insert(start);
        }
        if self.vim.macro_depth == 0
            && let Some(recording) = &mut self.vim.memory.macro_recording
        {
            recording.insert_start.get_or_insert(start);
        }
    }

    /// `Ctrl-O` のあとのイベントを処理し終えた: コマンドを打ち終えたなら Insert モードへ戻る。
    /// `visual` `pending` はイベントの前の Visual モードの選択と入力途中のキー
    pub(super) fn finish_one_command(
        &mut self,
        event: Event<'_>,
        visual: Option<Visual>,
        pending: Pending,
    ) {
        let Some(one) = self.vim.one_command else {
            return;
        };
        let done = match (&self.vim.mode, event) {
            // Vim を入れ直した・コマンドが自分で Insert・置換モードに入った（`o` `cw` `R`）: 戻らない
            (_, Event::Activated) | (Mode::Insert(_) | Mode::Replace(_), _) => {
                self.vim.one_command = None;
                return;
            }
            (
                Mode::Normal,
                Event::Key(_) | Event::CommandLineSubmitted(_) | Event::CommandLineCancelled,
            ) => self.vim.pending.is_idle(),
            // Visual モード・コマンドラインの間と、マウスで選んだときは待つ
            _ => false,
        };
        if !done {
            return;
        }
        self.vim.one_command = None;
        // `:normal` のキーは Shell が Normal モードの Vim に送るので、戻らない
        if self
            .out
            .iter()
            .any(|effect| matches!(effect, VimEffect::RunNormal { .. }))
        {
            return;
        }
        // 貼るキー（`p` `P` `gp` `gP`）か。オペレータのあとの `ip` `ap` と、`rp` `fp` の `p` は貼るキーでない
        let put_key = match event {
            Event::Key(input) if pending.operator.is_none() => matches!(
                pending.continuation,
                None | Some(Continuation::Lead(Lead::G))
            )
            .then_some(input),
            _ => None,
        };
        let target = self.insert_position(one, put_key, visual, pending);
        self.vim.mode = Mode::Insert(Insert::default());
        self.vim.step_cut = Some(StepCut::After);
        self.vim.memory.desired_column = None;
        // `U` で戻す行は、Insert モードに入ったときと同じく、次にテキストを変えるときに覚える（Neovim の
        // `ins_need_undo`）
        self.save_line_on_next_change();
        // 打ち始めた所から `.` に残す（[`Self::start_typing`]。マクロも同じ）
        self.vim.memory.recording = Some(ChangeRecording {
            keys: vec![KeyInput::plain(Key::Char('i'), Millis(0))],
            ..ChangeRecording::default()
        });
        if let Some(target) = target {
            self.move_cursor(target);
        }
    }

    /// 戻る Insert モードのカーソル（モジュールの説明の決まり）。コマンドのあとのカーソルをエディタや Shell が
    /// 決める（元に戻す・タブを移るなど）なら `None`（動かさない）。`key` はコマンドを打ち終えたキー（オペレータの
    /// あとと、文字を待っていたあとなら `None`）
    fn insert_position(
        &self,
        one: OneCommand,
        key: Option<KeyInput>,
        visual: Option<Visual>,
        pending: Pending,
    ) -> Option<usize> {
        let known = self.out.iter().all(|effect| {
            matches!(
                effect,
                VimEffect::MoveCursor(_)
                    | VimEffect::Select(_)
                    | VimEffect::Replace { .. }
                    | VimEffect::CursorBeforeChange(_)
                    | VimEffect::DropRedo
                    | VimEffect::Notify(_)
                    | VimEffect::CopyToClipboard { .. }
                    | VimEffect::ScrollLines(_)
                    | VimEffect::ScrollCursorTo(_)
                    | VimEffect::SetOption(..)
                    | VimEffect::SetTabWidth(_)
                    | VimEffect::OpenCommandLine(_)
            )
        });
        if !known {
            return None;
        }
        // 置き換えが 1 つまでなら、テキストを写さずに、置き換えたあとのテキストを読む
        let cursor = cursor_after(&self.out, self.view.selection.start);
        let target = match replacements(&self.out).as_slice() {
            [] => self.place_after(&self.text, cursor, one, key, visual, pending),
            [(range, text)] => {
                let patched = self.text.patched(range.clone(), text);
                self.place_after(&VimText::new(&patched), cursor, one, key, visual, pending)
            }
            _ => {
                let mut replay = Replay::new(self);
                replay.apply(&self.out);
                let (text, cursor) = replay.text_and_cursor();
                self.place_after(&text, cursor, one, key, visual, pending)
            }
        };
        Some(target)
    }

    /// [`Self::insert_position`] の続き: コマンドの依頼を当てたあとのテキスト `text` とカーソル `cursor` で決める
    fn place_after<S: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, S>,
        cursor: usize,
        one: OneCommand,
        key: Option<KeyInput>,
        visual: Option<Visual>,
        pending: Pending,
    ) -> usize {
        let edits = replacements(&self.out);
        let typed = |ch: char| {
            key.is_some_and(|input| input.key == Key::Char(ch) && input.modifier == Modifier::None)
        };
        // 空でない行の行末で、Normal モードならカーソルがその前の文字に寄る所
        let left_at_end = |end: usize| {
            end <= text.len() && {
                let line = text.line_range(text.line(end));
                end == line.end && !line.is_empty() && cursor == text.clamp_normal(end)
            }
        };
        // 行単位の Visual の選択を貼って置き換えた（`Vp` `Vgp`）なら、Neovim は行を消してから貼るので、`p` `P` は
        // Vim が置いた所（貼った行の頭）、`gp` `gP` も次の行の頭。ただしテキストの行をすべて選んだなら、空になった
        // バッファに文字単位で貼るので、`gp` `gP` は貼ったものの後ろ（置き換えた終わりの改行は、選択の終わりの改行を
        // 残したもの）
        let linewise_visual = visual.is_some_and(|visual| visual.kind == VisualKind::Line);
        let put_after = pending.continuation == Some(Continuation::Lead(Lead::G));
        let last_put = edits.last().and_then(|(range, put)| {
            if !linewise_visual {
                return Some((range.start, *put));
            }
            if !put_after || *range != (0..self.text.len()) {
                return None;
            }
            match put.strip_suffix('\n') {
                Some(line) if self.text.raw_ends_with_newline() => Some((range.start, line)),
                _ => Some((range.start, *put)),
            }
        });
        let mut target = cursor;
        if (typed('p') || typed('P'))
            && let Some((start, put)) = last_put
            && !put.is_empty()
            && !put.contains('\n')
        {
            target = start + put.len();
        } else if let [(range, replaced)] = edits.as_slice() {
            let deleted = self.text.substring(range.clone());
            let end = if replaced.is_empty() && !deleted.is_empty() && !deleted.starts_with('\n') {
                Some(range.start)
            } else if typed('~') {
                Some(range.start + replaced.len())
            } else {
                None
            };
            if let Some(end) = end
                && left_at_end(end)
            {
                target = end;
            }
        }
        // 文字単位・矩形の Visual モードの選択が行末から始まっていた（行単位の選択は行ごとなので、始まりの列は見ない）
        if let Some(start) = visual.map(Visual::lower)
            && !linewise_visual
            && left_at_end(start)
        {
            target = start;
        }
        let line = text.line(target);
        let range = text.line_range(line);
        let on_last = target < range.end && target == text.last_char_start(line);
        // `g$` は Neovim では段の最後の列へ動き、戻るまでの間は行末の後ろにも行ける
        let screen_row_end = pending.continuation == Some(Continuation::Lead(Lead::G))
            && key.is_some_and(|input| input.key == Key::Char('$'));
        let right_of = match self.vim.memory.desired_column {
            _ if screen_row_end => true,
            Some(DisplayColumn::End) => true,
            Some(DisplayColumn::At(column)) => {
                column > text.display_column(target, self.tab_width())
            }
            None => false,
        };
        if on_last && (one.end_of_line == Some(line) || right_of) {
            target = range.end;
        }
        target
    }
}
