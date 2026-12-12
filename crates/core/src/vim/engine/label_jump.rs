//! ラベルジャンプ（`gs`）の途中のキー: 文字を足す・Backspace・Enter・Esc・ラベルで跳ぶ
//!
//! 跳ぶ途中もモードは Normal / Visual のままで、`Vim` の欄（[`LabelJump`]）だけが途中を覚える。キーはキーの入口
//! （[`Step::key`]）で、表を引く前にここへ回す（`.` も `g` も、打った文字として受ける）。候補とラベルを決めるのは
//! [`crate::vim::label_jump`]。
//!
//! - 文字（ASCII の英数・記号と空白。`foo b` も探せる）: 今の 1 文字のラベルなら、その候補の頭へ跳ぶ。2 文字のラベルの頭
//!   なら、その頭の候補だけを残して 2 文字目を見せる（ほかの候補はラベルも一致の色も消す）。どちらでもなければ打った並びに
//!   足し、候補とラベルを決め直す。足すと候補がなくなる文字は受け取らず、見つからないと知らせる（打った並びは変えず、
//!   跳ぶ途中のまま。続けて打った文字がふつうのコマンドとして走らない）
//! - 2 文字のラベルの頭を打ったあとの文字: 2 文字目なら、その候補の頭へ跳ぶ。2 文字目でなければ、ラベルでも続きでもない字と
//!   同じく受け取らず、見つからないと知らせる（打った並び・頭はそのまま。頭は続く文字でないので、打った並びに頭と
//!   その字を足した所はない）
//! - Backspace: 1 文字消して、前の候補とラベルに戻す（2 文字のラベルの頭を打っていれば、頭を消して全部の候補に戻す。何も
//!   打っていなければやめる）。Enter: 見せている候補のうち、カーソルにいちばん近いものへ跳ぶ（なければ何もしない）
//! - Esc（`Ctrl-[` `Ctrl-C`）と、ほかのキー（矢印・Tab・Vim の Ctrl のキー・ASCII でない文字）: やめる。カーソルも
//!   選択も元のまま
//! - アプリのショートカット（Cmd・Vim が使わない Ctrl のキー）と表のためのキー（Delete など）: 受け取らず、途中のまま
//! - 跳ぶ途中に入ったあとで見えている所が変わった（ホイール・ウインドウの大きさ・折り返し）: 次のキーでやめて知らせる
//!   （キーは効かない）。新しく見えた所にはラベルがなく、ラベルの字が見えていない候補へ跳ぶのを防ぐ
//!
//! 跳んだら、跳ぶ前の位置をジャンプリストと `''` に覚える（`/` で跳ぶのと同じ。同じ行の中でも）。`.` には残さない
//! （テキストを変えない）。マクロには打ったキーをそのまま記録する（再生では、そのときの画面とカーソルでラベルが決まる）

use crate::key::{Key, KeyInput, Modifier};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::keymap;
use crate::vim::label_jump::{self, JumpTarget, Label};
use crate::vim::state::{LabelJump, ReplayStep};

use super::Step;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `gs`: 跳ぶ途中に入る（打ちかけのキーは、このあと表のコマンドの片付けで捨てる。回数も捨てる）。
    /// 画面の見えている所が分からなければ（描く前・画面のないテスト）、知らせて何もしない（マクロの再生中は失敗にする）。
    /// Insert モードの `Ctrl-O` のあとでは何もしない（跳ぶ途中のまま Insert モードへ戻ってしまう）
    pub(super) fn start_label_jump(&mut self) {
        if self.vim.one_command.is_some() {
            return;
        }
        let Some(seen) = self.view.viewport.visible_text.clone() else {
            self.notify(Notice::ScreenNotDrawn);
            // マクロの再生中は失敗にして、再生を止める（続く文字がふつうのキーとして走らないように）
            if self.vim.macro_depth > 0 {
                self.vim.failed = true;
            }
            return;
        };
        self.vim.label_jump = Some(LabelJump::new(seen));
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
        if self.view.viewport.visible_text.as_ref() != Some(&jump.seen) {
            self.vim.label_jump = None;
            self.notify(Notice::ViewMoved);
            return true;
        }
        match input.key {
            Key::Backspace if plain => {
                let mut jump = jump;
                self.vim.label_jump = jump.pop().then_some(jump);
            }
            Key::Enter if plain => {
                let cursor = self.cursor();
                let shown = jump.shown();
                if let Some(target) = label_jump::nearest(self.view.text, &shown, cursor) {
                    self.jump_to(target.range.start);
                }
            }
            Key::Char(ch) if plain && (ch.is_ascii_graphic() || ch == ' ') => {
                let shown = jump.shown();
                if let Some(target) = shown
                    .iter()
                    .find(|target| target.label == Some(Label::One(ch)))
                {
                    self.jump_to(target.range.start);
                } else if let Some(head) = jump.head() {
                    self.notify(Notice::PatternNotFound(
                        format!("{}{head}{ch}", jump.typed).into(),
                    ));
                } else if shown
                    .iter()
                    .any(|target| matches!(target.label, Some(Label::Two(first, _)) if first == ch))
                {
                    let mut jump = jump;
                    jump.choose_head(ch);
                    self.vim.label_jump = Some(jump);
                } else {
                    let typed = format!("{}{ch}", jump.typed);
                    let targets = self.find_targets(&jump, &typed);
                    if targets.is_empty() {
                        self.notify(Notice::PatternNotFound(typed.into()));
                    } else {
                        let mut jump = jump;
                        jump.push(ch, targets);
                        self.vim.label_jump = Some(jump);
                    }
                }
            }
            // Esc・`Ctrl-[`・`Ctrl-C` と、ほかのキー
            _ => self.vim.label_jump = None,
        }
        true
    }

    /// 打った並び `typed` の候補とラベル（跳ぶ途中に入ったときに見えていた所から探す。今の候補のラベルはそのまま）
    fn find_targets(&self, jump: &LabelJump, typed: &str) -> Vec<JumpTarget> {
        let case = self.vim.memory.case.sensitivity(typed);
        label_jump::targets(
            self.view.text,
            &jump.seen,
            typed,
            case,
            self.cursor(),
            jump.targets(),
        )
    }

    /// 候補の頭 `target` へ跳んで、跳ぶ途中を終える。Visual モードなら選択の動く側の端を動かす。跳ぶ前の位置を
    /// ジャンプリストと `''` に覚える。文字の境界に直して跳ぶ（テキストが変わればやめるので、ふだんは境界のまま）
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
