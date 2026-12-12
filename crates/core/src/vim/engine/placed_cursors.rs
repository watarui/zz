//! 置いたカーソル（[`crate::vim::placed_cursors`]）のキーと、主のカーソルの変更をそれぞれで繰り返す cascade。
//!
//! - **キー**: `Q`（置く・外す。`1Q` `2Q`）・Visual の `Q`（選んだ各行に）・`zq` と検索のキー（一致すべてに）・
//!   `Ctrl-L`（消して前の組に）・`gQ`（前の組を戻す）・`]C` `[C`（主のカーソルを移す）と、Normal モードの
//!   Alt-クリック（押した所に置く・外す）。置く・戻すは、マクロの記録中・再生中・`:normal` の中では断る（Neovim と同じ）
//! - **追従**: 打ったキーの依頼のうち、Vim が頼んだ置き換え（[`VimEffect::Replace`]）の分は、キーを処理し終えたときに
//!   ここで追う（[`Step::follow_requested_edits`]）。ほかの編集はエディタが知らせる（[`crate::vim::Vim::text_edited`]）
//! - **cascade**: 主のカーソルで `.` で繰り返せる変更を終えたら（Normal の変更・Insert や置換モードを抜けた・Visual の
//!   変更・`.`）、同じキーの依頼の中で、置いたカーソルごとに `.` と同じく変更を打ち直す（[`Step::cascade`]）。
//!   元に戻すのは 1 回。マクロの再生・`:s` `:g`・`:normal`・元に戻す・やり直す・Insert の `Ctrl-O` のコマンドは
//!   繰り返さない（主のカーソルだけ。置いたカーソルは追従するだけ）

use crate::key::Millis;
use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::Vim;
use crate::vim::effect::{Notice, VimEffect};
use crate::vim::input::Event;
use crate::vim::placed_cursors::{
    CursorsEvent, Force, LastPlaced, PlacedBy, PlacedCursors, Refusal, Toggled, narrowed, pushed,
    shifted,
};
use crate::vim::state::{Continuation, Highlight, MatchesKeyWait, Mode, Pending, SmartCase};

use super::Step;
use super::repeat::{Replay, cursor_after, replacements, retype};

/// `zq` で置く一致のパターンの出どころ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MatchesOf {
    /// 直前の検索（`zqn` `zqN` `zqgn`）
    LastSearch,
    /// カーソルの語（`zq*` `zq#`。`*` `#` と同じく、直前の検索にする）
    Word(Direction),
}

/// 外側の入口（打ったキーなど。中の再生でない）で受ける前: 前の出来事を消し、打ちかけのない Normal モードで受けた
/// キーなら、次の変更を始めるときの主のカーソルとして覚える（そこに置いたカーソルは、主のカーソルと一緒に動いた
/// ものとする。[`Step::cascade`]）
pub(super) fn begin_key(vim: &mut Vim, event: &Event<'_>, cursor: usize) {
    vim.cursors_event = None;
    if matches!(event, Event::Key(_))
        && matches!(vim.mode, Mode::Normal)
        && vim.pending.is_idle()
        && vim.one_command.is_none()
    {
        vim.memory.change_origin = Some(cursor);
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 外側の入口で受けたものを処理し終えたとき（`handled` は Vim が受けたか、`one_command` は Insert モードの
    /// `Ctrl-O` のコマンドか）: Vim が頼んだ置き換えに置いたカーソルを追従させ（中の再生の依頼は、外の依頼に
    /// まとまってから追う）、`.` で繰り返せる変更を終えたなら、置いたカーソルのそれぞれでも繰り返す
    pub(super) fn finish_key_at_cursors(&mut self, handled: bool, one_command: bool) {
        if !handled || self.vim.replaying() {
            return;
        }
        self.follow_requested_edits();
        if self.finished_change && !one_command && !self.vim.pressing_normal() {
            self.cascade();
        }
    }

    /// マクロの記録中・再生中・`:normal` の中なら、知らせて断る（true）
    fn refuses_cursors(&mut self) -> bool {
        let refuses = self.vim.memory.macro_recording.is_some()
            || self.vim.macro_depth > 0
            || self.vim.pressing_normal > 0;
        if refuses {
            self.notify(Notice::CursorsInMacro);
            self.vim.cursors_event = Some(CursorsEvent::Refused(Refusal::Macro));
        }
        refuses
    }

    /// `at`（文字の途中・テキストの外なら、手前の文字の境界）の、Normal モードで置ける位置
    fn normal_position(&self, at: usize) -> usize {
        self.text
            .clamp_normal(crate::text::floor_char_boundary(self.view.text, at))
    }

    /// `Q`: 主のカーソルの所に置く。もう置いてあれば外す（`1Q` は置くだけ、`2Q` は外すだけ）
    pub(super) fn toggle_cursor(&mut self) {
        let force = match self.vim.pending.count {
            Some(1) => Some(Force::Place),
            Some(2) => Some(Force::Remove),
            _ => None,
        };
        let at = self.cursor();
        self.toggle_cursor_at(at, force, PlacedBy::Key);
    }

    /// `zq`: どの一致に置くかの検索のキー（`n` `N` `*` `#` `gn`）を待つ（打ちかけを残す）
    pub(super) fn wait_for_matches_key(&mut self) {
        self.vim.pending.continuation = Some(Continuation::PlaceAtMatches(MatchesKeyWait::First));
    }

    /// Normal モードの Alt-クリック: 押した所（Normal モードで置ける位置に丸める）に置く。もう置いてあれば外す。
    /// 主のカーソルは動かさず、打ちかけのキーと 2 文字で跳ぶ途中はやめる。Normal モードでない（Insert モードの
    /// `Ctrl-O` のコマンドの途中も）なら受けない（false）
    pub(super) fn toggle_cursor_by_click(&mut self, at: usize) -> bool {
        if !matches!(self.vim.mode, Mode::Normal) || self.vim.one_command.is_some() {
            return false;
        }
        self.clear_pending();
        self.vim.label_jump = None;
        let at = self.normal_position(at);
        self.toggle_cursor_at(at, None, PlacedBy::Click);
        true
    }

    /// `at` に置く。もう置いてあれば外す（`force` があれば、置くだけ・外すだけ）。マクロの記録中・再生中・
    /// `:normal` の中なら断る
    fn toggle_cursor_at(&mut self, at: usize, force: Option<Force>, by: PlacedBy) {
        if self.refuses_cursors() {
            return;
        }
        let placed = &mut self.vim.memory.placed;
        let event = match placed.toggle(at, force) {
            Toggled::Placed => CursorsEvent::Placed {
                count: placed.len(),
                by,
            },
            Toggled::Removed => CursorsEvent::Removed {
                count: placed.len(),
            },
            Toggled::Full => {
                self.notify(Notice::TooManyCursors);
                CursorsEvent::Refused(Refusal::Limit)
            }
        };
        self.vim.cursors_event = Some(event);
    }

    /// Visual の `Q`: 選択のかかる各行（主のカーソルの行も）に、主のカーソルの見た目の列で置いて（短い行では行の
    /// 最後の文字。`$` のあとは各行の最後の文字）、Normal モードへ。Neovim 0.13 と同じく、矩形でも主のカーソルの列
    pub(super) fn place_cursors_on_lines(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if self.refuses_cursors() {
            return;
        }
        let column = self.kept_column(visual.head);
        let width = self.tab_width();
        let lines = self.text.line(visual.lower())..=self.text.line(visual.upper());
        let positions: Vec<usize> = lines
            .map(|line| {
                self.text
                    .clamp_normal(self.text.display_offset(line, column, width))
            })
            .collect();
        let placed = &mut self.vim.memory.placed;
        let event = if placed.place_all(positions).is_ok() {
            CursorsEvent::Placed {
                count: placed.len(),
                by: PlacedBy::Lines,
            }
        } else {
            self.notify(Notice::TooManyCursors);
            CursorsEvent::Refused(Refusal::Limit)
        };
        self.vim.cursors_event = Some(event);
        self.exit_visual();
    }

    /// `zq` のあとの検索のキー: その一致すべての頭にカーソルを置く（もう置いてある所はそのまま。主のカーソルの所の
    /// 一致にも）。主のカーソルは動かさない。`*` `#` は `*` と同じく、カーソルの語を直前の検索にする（強調も出す）。
    /// `n` `N` `gn` は直前の検索のパターンで、`:noh` で消した強調もまた出す（`n` と同じ）。マクロの記録中・再生中・
    /// `:normal` の中なら断る。検索がない・一致がない・上限を超えるなら、知らせて置かない
    pub(super) fn place_cursors_at_matches(&mut self, source: MatchesOf) {
        if self.refuses_cursors() {
            return;
        }
        let (pattern, smart_case) = match source {
            MatchesOf::LastSearch => {
                let Some(search) = self.vim.memory.last_search.as_mut() else {
                    self.notify(Notice::NoPreviousPattern);
                    self.vim.failed = true;
                    return;
                };
                search.highlight = Highlight::Shown;
                (search.pattern.clone(), search.smart_case)
            }
            MatchesOf::Word(direction) => {
                let Some((pattern, _)) = self.search_for_word(direction, true) else {
                    self.vim.failed = true;
                    return;
                };
                (pattern, SmartCase::Ignored)
            }
        };
        // 正しくないパターンは、探す用意で知らせた
        let Some(positions) = self.match_positions(&pattern, smart_case, PlacedCursors::MAX) else {
            self.vim.failed = true;
            return;
        };
        if positions.is_empty() {
            self.notify(Notice::PatternNotFound(pattern.as_str().into()));
            self.vim.failed = true;
            return;
        }
        let placed = &mut self.vim.memory.placed;
        let event = if placed.place_all(positions).is_ok() {
            CursorsEvent::Placed {
                count: placed.len(),
                by: PlacedBy::Matches,
            }
        } else {
            self.notify(Notice::TooManyCursors);
            CursorsEvent::Refused(Refusal::Limit)
        };
        self.vim.cursors_event = Some(event);
    }

    /// `Ctrl-L`: 置いたカーソルを消し、消した組と主のカーソルの位置を前の組として覚える（`gQ` で戻す）。検索の強調も
    /// 消す（`:nohlsearch` と同じ。Neovim の既定の `Ctrl-L`）。置いていなければ、前の組はそのまま
    pub(super) fn clear_cursors(&mut self) {
        self.hide_search_highlight();
        let main = self.cursor();
        let memory = &mut self.vim.memory;
        if memory.placed.is_empty() {
            return;
        }
        let cursors = std::mem::take(&mut memory.placed);
        let count = cursors.len();
        memory.last_placed = Some(LastPlaced { cursors, main });
        self.vim.cursors_event = Some(CursorsEvent::Cleared { count });
    }

    /// `gQ`: 前の組と、消したときの主のカーソルの位置を戻す。置いてある間は何もしない（Neovim と同じ）
    pub(super) fn restore_cursors(&mut self) {
        if self.refuses_cursors() {
            return;
        }
        if !self.vim.memory.placed.is_empty() {
            self.notify(Notice::CursorsAlreadyPlaced);
            self.vim.cursors_event = Some(CursorsEvent::Refused(Refusal::Active));
            return;
        }
        let Some(last) = self.vim.memory.last_placed.clone() else {
            self.vim.failed = true;
            return;
        };
        // 消したあとの編集にも追従しているが、Normal モードで置ける所に丸める（寄ったものは 1 つに）
        let positions: Vec<usize> = last
            .cursors
            .as_slice()
            .iter()
            .map(|&at| self.normal_position(at))
            .collect();
        let placed = PlacedCursors::new(positions).unwrap_or_default();
        let count = placed.len();
        self.vim.memory.placed = placed;
        self.vim.cursors_event = Some(CursorsEvent::Restored { count });
        let main = self.normal_position(last.main);
        self.vim.memory.desired_column = None;
        self.move_cursor(main);
    }

    /// `]C` `[C`: 主のカーソルを、`direction` の向きに回数分先の置いたカーソルへ移す（端では反対の端へ回る）。
    /// 置いていなければ失敗する
    pub(super) fn step_cursor(&mut self, direction: Direction) {
        let count = self.take_count();
        let Some(at) = self.vim.memory.placed.step(self.cursor(), direction, count) else {
            self.vim.failed = true;
            return;
        };
        let target = self.normal_position(at);
        self.vim.memory.desired_column = None;
        self.move_cursor(target);
    }

    /// 打ったキーの依頼のうち、Vim が頼んだ置き換えの分だけ、置いたカーソル・前の組・変更を始めたときの主のカーソルを
    /// 追従させる（エディタは依頼を並んだ順に当てる）。置き換えは前後の同じ所を除いた所に狭める（[`narrowed`]。
    /// 2 つ以上なら、写しに当てながら狭める）
    fn follow_requested_edits(&mut self) {
        if !self.vim.follows_edits() {
            return;
        }
        let edits = match replacements(&self.out).as_slice() {
            [] => return,
            [(range, text)] => vec![narrowed(range, &self.view.text.slice(range.clone()), text)],
            _ => {
                let mut replay = Replay::new(self);
                replay.log_edits();
                replay.apply(&self.out);
                replay.take_edits()
            }
        };
        for (range, inserted) in edits {
            self.vim.shift_cursors(&range, inserted);
        }
    }

    /// cascade: 主のカーソルで終えた変更（直前の変更）を、置いたカーソルのそれぞれで打ち直し、その編集を依頼に足す。
    ///
    /// - 変更を始めたときの主のカーソルの所に置いたカーソルは、主のカーソルと一緒に動いたものとし（2 度当てない）、
    ///   変更のあとの主のカーソルの所へ移す
    /// - 置いたカーソルを前から順に、写し（[`Replay`]）で `.` と同じく打ち直す（`.` の回数・番号のレジスタは
    ///   進めない）。どれかのキーが失敗したら、そのカーソルは外す（`ct;` で `;` がない行。Neovim と同じ）
    /// - 打ち直した編集は、まとめずに 1 つずつ依頼にする（まとめた広い置き換えを元に戻すと、中の置いたカーソルが
    ///   1 か所に寄る）。どれもこのキーの依頼なので、元に戻すのは 1 回
    /// - 終えたら、Vim の状態（レジスタ・直前の変更・ジャンプ・保ちたい列・知らせ）は主のカーソルの変更を終えた
    ///   ときのものに戻し、主のカーソルを戻す
    ///
    /// 写しで当てられない編集（エディタに任せた Enter・Tab・`jk` の消す字・元に戻す）が依頼にあれば、繰り返さない
    fn cascade(&mut self) {
        let memory = &self.vim.memory;
        if memory.placed.is_empty() {
            return;
        }
        let Some(change) = memory.last_change.clone() else {
            return;
        };
        let replayable = self.out.iter().all(|effect| {
            !effect.edits_text()
                || matches!(effect, VimEffect::Replace { .. } | VimEffect::DropRedo)
        });
        if !replayable {
            return;
        }
        let mut targets = memory.placed.as_slice().to_vec();
        let moved_with_main = memory
            .change_origin
            .and_then(|origin| targets.binary_search(&origin).ok())
            .map(|index| targets.remove(index))
            .is_some();
        let mut main = cursor_after(&self.out, self.view.selection.start);
        let mut last_placed = memory.last_placed.clone();
        let total = targets.len();
        let mut done = Vec::with_capacity(total);
        let mut edits = Vec::new();
        if total > 0 {
            let main_vim = self.vim.clone();
            let mut replay = Replay::new(self);
            replay.apply(&self.out);
            replay.log_edits();
            self.vim.retyping = true;
            let at = Millis(0);
            for next in 0..total {
                self.vim.mode = Mode::Normal;
                self.vim.pending = Pending::default();
                self.vim.one_command = None;
                self.vim.label_jump = None;
                replay.place_cursor(targets[next]);
                let (effects, failed) = retype(self.vim, &mut replay, change.clone(), at);
                for (range, inserted) in replay.take_edits() {
                    for position in targets[next + 1..].iter_mut().chain(done.iter_mut()) {
                        *position = pushed(*position, &range, inserted);
                    }
                    main = shifted(main, &range, inserted);
                    if let Some(last) = &mut last_placed {
                        last.shift(&range, inserted);
                    }
                }
                edits.extend(
                    effects
                        .into_iter()
                        .filter(|effect| matches!(effect, VimEffect::Replace { .. })),
                );
                if !failed {
                    done.push(replay.cursor());
                }
            }
            *self.vim = main_vim;
        }
        let dropped = total - done.len();
        let placed = done.into_iter().chain(moved_with_main.then_some(main));
        self.vim.memory.placed = PlacedCursors::new(placed).unwrap_or_default();
        self.vim.memory.last_placed = last_placed;
        self.vim.memory.change_origin = None;
        self.vim.cursors_event = Some(CursorsEvent::Cascaded {
            count: total,
            dropped,
        });
        if !edits.is_empty() {
            self.out.extend(edits);
            self.out.push(VimEffect::MoveCursor(main));
        }
    }
}
