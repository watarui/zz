//! 2 文字で跳ぶ（`gs`）の途中のキー: 文字を足す・Backspace・Enter・Esc・札で跳ぶ
//!
//! 跳ぶ途中もモードは Normal / Visual のままで、`Vim` の欄（[`LabelJump`]）だけが途中を覚える。キーはキーの入口
//! （[`Step::key`]）で、表を引く前にここへ回す（`.` も `g` も、打った文字として受ける）。候補と札を決めるのは
//! [`crate::vim::label_jump`]。
//!
//! - 文字（ASCII の英数・記号）: 今の札なら、その候補の頭へ跳ぶ。札でなければ打った並びに足し、候補と札を決め直す。
//!   足すと候補がなくなる文字は受け取らず、見つからないと知らせる（打った並びは変えない）
//! - Backspace: 1 文字消す（何も打っていなければやめる）。Enter: カーソルにいちばん近い候補へ跳ぶ（なければ何もしない）
//! - Esc（`Ctrl-[` `Ctrl-C`）と、ほかのキー（空白・矢印・Tab・Vim の Ctrl のキー）: やめる。カーソルも選択も元のまま
//! - アプリのショートカット（Cmd・Vim が使わない Ctrl のキー）と表のためのキー（Delete など）: 受け取らず、途中のまま
//!
//! 跳んだら、跳ぶ前の位置をジャンプリストと `''` に覚える（`/` で跳ぶのと同じ。同じ行の中でも）。`.` には残さない
//! （テキストを変えない）。マクロには打ったキーをそのまま記録する（再生では、そのときの画面とカーソルで札が決まる）

use crate::key::{Key, KeyInput, Modifier};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::keymap;
use crate::vim::label_jump::{self, JumpTarget};
use crate::vim::state::{LabelJump, ReplayStep};

use super::Step;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `gs`: 跳ぶ途中に入る（打ちかけのキーは、このあと表のコマンドの片付けで捨てる。回数も捨てる）。
    /// 画面の見えている行が分からなければ（描く前・画面のないテスト）、知らせて何もしない（マクロの再生中は失敗にする）。
    /// Insert モードの `Ctrl-O` のあとでは何もしない（跳ぶ途中のまま Insert モードへ戻ってしまう）
    pub(super) fn start_label_jump(&mut self) {
        if self.vim.one_command.is_some() {
            return;
        }
        if self.view.viewport.visible_lines.is_none() {
            self.notify(Notice::ScreenNotDrawn);
            // マクロの再生中は失敗にして、再生を止める（続く文字がふつうのキーとして走らないように）
            if self.vim.macro_depth > 0 {
                self.vim.failed = true;
            }
            return;
        }
        self.vim.label_jump = Some(LabelJump::default());
    }

    /// 跳ぶ途中のキー（`PageDown` / `PageUp` は入口で `Ctrl-F` / `Ctrl-B` に読み替えたもの）。受け取ったら true
    /// （アプリに任せるキーは false）
    pub(super) fn label_jump_key(&mut self, input: KeyInput) -> bool {
        let Some(jump) = self.vim.label_jump.clone() else {
            return false;
        };
        let plain = input.modifier == Modifier::None;
        match (input.key, input.modifier) {
            (_, Modifier::Primary)
            | (Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::F2, _) => {
                return false;
            }
            (Key::Char(ch), Modifier::Control)
                if !matches!(ch, '[' | 'c')
                    && !keymap::binds_ctrl(self.vim.settings.bindings, ch) =>
            {
                return false;
            }
            _ => {}
        }
        self.record_macro_step(ReplayStep::Key(input));
        match input.key {
            Key::Backspace if plain => {
                let mut typed = jump.typed;
                typed.pop();
                if typed.is_empty() {
                    self.vim.label_jump = None;
                } else {
                    let targets = self.jump_targets(&typed, &jump.targets);
                    self.vim.label_jump = Some(LabelJump { typed, targets });
                }
            }
            Key::Enter if plain => {
                let cursor = self.cursor();
                if let Some(target) = label_jump::nearest(self.view.text, &jump.targets, cursor) {
                    self.jump_to(target.range.start);
                }
            }
            Key::Char(ch) if plain && ch.is_ascii_graphic() => {
                if let Some(target) = jump.targets.iter().find(|target| target.label == Some(ch)) {
                    self.jump_to(target.range.start);
                } else {
                    let typed = format!("{}{ch}", jump.typed);
                    let targets = self.jump_targets(&typed, &jump.targets);
                    if targets.is_empty() {
                        self.notify(Notice::PatternNotFound(typed));
                    } else {
                        self.vim.label_jump = Some(LabelJump { typed, targets });
                    }
                }
            }
            // Esc・`Ctrl-[`・`Ctrl-C` と、ほかのキー
            _ => self.vim.label_jump = None,
        }
        true
    }

    /// 打った並び `typed` の候補と札（見えている行が分からなければ空）
    fn jump_targets(&self, typed: &str, previous: &[JumpTarget]) -> Vec<JumpTarget> {
        let Some(lines) = &self.view.viewport.visible_lines else {
            return Vec::new();
        };
        let case = self.vim.memory.case.sensitivity(typed);
        label_jump::targets(self.view.text, lines, typed, case, self.cursor(), previous)
    }

    /// 候補の頭 `target` へ跳んで、跳ぶ途中を終える。Visual モードなら選択の動く側の端を動かす。跳ぶ前の位置を
    /// ジャンプリストと `''` に覚える。候補を決めたあとにテキストが変わっていても、文字の境界に直して跳ぶ
    fn jump_to(&mut self, target: usize) {
        self.vim.label_jump = None;
        let target = crate::text::floor_char_boundary(self.view.text, target);
        let from = self.cursor();
        let since = self.out.len();
        self.vim.memory.desired_column = None;
        self.move_cursor_or_head(target);
        self.settle_jumps(&[from], since);
    }
}
