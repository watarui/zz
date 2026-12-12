//! Normal / Visual モードのキーの振り分け
//!
//! 回数・前置きのあとのキー・`r` `f` `m` などのあとの 1 文字をここで受け、ほかのキーはキーの割り当ての表
//! （[`crate::vim::keymap`]）を引いて、割り当て先（モーション・オペレータ・次のキーを待つ・コマンド）で振り分ける。
//! 動きそのものは機能ごとのファイル（モーション・オペレータ・Visual など。コマンドは `key_command.rs`）に渡す。

use crate::key::{Key, MAX_COUNT};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::effect::VimEffect;
use crate::vim::keymap::{self, Bound, KeyCommand, Lead, Motion, Place, VimKey};
use crate::vim::state::{
    CharCommand, Continuation, MatchesKeyWait, Operator, RegisterName, VisualKind,
};
use crate::vim::{UsePlace, VimUse};

use super::Step;
use super::placed_cursors::MatchesOf;

/// 表（と `<Leader>`）を引いて当たったもの: 割り当て先と、引いた前置き・キー・場所（使った行を覚えるのに使う）
#[derive(Debug, Clone, Copy)]
struct Hit {
    bound: Bound,
    lead: Option<Lead>,
    chord: VimKey,
    place: Place,
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 今の場所でキーの割り当ての表と `<Leader>` を引く（Insert などでは `None`）
    fn lookup(&self, lead: Option<Lead>, chord: VimKey) -> Option<Hit> {
        let place = keymap::place(&self.vim.mode, &self.vim.pending)?;
        let settings = &self.vim.settings;
        let bound = keymap::lookup_with(settings.bindings, &settings.leader, lead, chord, place)?;
        Some(Hit {
            bound,
            lead,
            chord,
            place,
        })
    }

    /// 表で引いた行を使った（[`crate::vim::Vim::used`]）。`<Leader>` とそのあとのキーは表の行でないので数えない。
    /// 打ったキーが表の外のキー（矢印など。引く前に読み替えた）でも数えない
    fn note_hit(&mut self, hit: Hit) {
        let leader = matches!(hit.bound, Bound::App(_) | Bound::Lead(Lead::Leader));
        if !leader && self.pressed == Some(hit.chord) {
            self.note_use(VimUse::Key {
                lead: hit.lead,
                chord: hit.chord,
                place: UsePlace::of(hit.place),
            });
        }
    }

    /// 同じオペレータを重ねた（`guu` の 2 つ目の `u`。`ch` は打ったキー）: そのオペレータの行を、オペレータのあとの
    /// 場所で使った（`dd` の 2 つ目の `d` は、表を引いて `d` の行で受けるので、ここを通らない）
    fn note_doubled(&mut self, operator: Operator, ch: char) {
        if self.vim.replaying() || self.pressed != Some(VimKey::Char(ch)) {
            return;
        }
        let place = Place::AfterOperator(operator);
        let row = self.vim.settings.bindings.iter().find(|binding| {
            binding.bound == Bound::Operator(operator) && binding.places.contains(place)
        });
        if let Some(row) = row.copied() {
            self.note_use(VimUse::Key {
                lead: row.lead,
                chord: row.chord,
                place: UsePlace::of(place),
            });
        }
    }

    pub(super) fn normal_key(&mut self, key: Key, control: bool) {
        if control {
            if !self.control_key(key) {
                self.clear_pending();
            }
            return;
        }
        let visual = self.vim.mode.visual();
        if key == Key::Escape {
            let waiting_char = matches!(
                self.vim.pending.continuation,
                Some(Continuation::Char(_) | Continuation::TextObject(_))
            );
            if visual.is_some() && !waiting_char {
                self.escape_visual();
            }
            self.clear_pending();
            return;
        }
        if let Some(Continuation::Char(command)) = self.vim.pending.continuation {
            self.vim.pending.continuation = None;
            self.char_command(command, key);
            return;
        }
        let ch = match key {
            Key::Left | Key::Backspace => 'h',
            Key::Right => 'l',
            Key::Up => 'k',
            Key::Down => 'j',
            // Enter は `+`（次の行の最初の空白でない文字。Vim と同じ）
            Key::Enter => '+',
            Key::Char(ch) => ch,
            // Esc は上で済ませた。表のためのキー（Delete など）は入口（`Step::key`）で受け取らないので来ない
            Key::Escape
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::F2 => return,
            // Tab は `Ctrl-I`（ジャンプリストを新しい位置へ進む）と別のキーで、何もしない（打ちかけのコマンドはやめる。
            // Neovim は 2 つを同じキーとして扱う。台帳の Neovim との違い）
            Key::Tab => return self.clear_pending(),
        };
        if self.prefixed_key(ch) {
            return;
        }
        if let Some(digit) = ch.to_digit(10)
            && (digit > 0 || self.vim.pending.count.is_some())
        {
            let count = self.vim.pending.count.unwrap_or(0) * 10 + digit as usize;
            self.vim.pending.count = Some(count.min(MAX_COUNT));
            return;
        }
        // `guu` `gUU` `g~~` `gqq` `gcc`（`gugu` などは `g` の処理で受ける。`gww` は `gw` と `w`。`gcgc` は
        // 行ではなくコメントの行のかたまり）。`gcc` は Neovim では `gc` と別の割り当てなので、間に `v` `V` `Ctrl-V`
        // をはさむと（`gcVc`）`c` は別のオペレータになって打ちかけをやめる
        if let Some((operator, _)) = self.vim.pending.operator
            && operator.line_key() == Some(ch)
            && !(operator == Operator::Comment && self.force.is_some())
        {
            self.note_doubled(operator, ch);
            self.apply_to_lines(operator);
            return;
        }
        let hit = self.lookup(None, VimKey::Char(ch));
        // 矩形の Visual だけの意味（`I` `A` と、表の行より先に見る `O` `p` `P`）は、表のコマンドより先に見る
        // （表の行は実行しないので、使った行にも数えない）
        if matches!(hit.map(|hit| hit.bound), Some(Bound::Command(_)) | None)
            && let Some(visual) = visual
            && visual.kind == VisualKind::Block
            && self.block_command(ch, visual)
        {
            self.clear_pending();
            return;
        }
        self.run_bound(hit);
    }

    /// 前置き（`g` `Z` `z` `]` `[` `i` `a`）のあとのキー。前置きがなければ何もせず false
    fn prefixed_key(&mut self, ch: char) -> bool {
        match self.vim.pending.continuation {
            Some(Continuation::Lead(lead)) => self.lead_key(lead, ch),
            Some(Continuation::TextObject(scope)) => self.text_object(scope, ch),
            Some(Continuation::PlaceAtMatches(wait)) => self.place_at_matches_key(wait, ch),
            Some(Continuation::Char(_)) | None => return false,
        }
        true
    }

    /// `zq` のあとのキー: 表で引いて、検索のキー（`n` `N` の直前の検索・`*` `#` のカーソルの語・`g` のあとの
    /// `gn` `gN`）なら、その一致すべてにカーソルを置く。`g` なら続きを待つ。ほかのキーは知らせて何もしない（失敗）
    fn place_at_matches_key(&mut self, wait: MatchesKeyWait, ch: char) {
        self.vim.pending.continuation = None;
        let lead = match wait {
            MatchesKeyWait::First => None,
            MatchesKeyWait::AfterG => Some(Lead::G),
        };
        let bound = keymap::lookup(
            self.vim.settings.bindings,
            lead,
            VimKey::Char(ch),
            Place::Normal,
        );
        let source = match (wait, bound) {
            (MatchesKeyWait::First, Some(Bound::Lead(Lead::G))) => {
                self.vim.pending.continuation =
                    Some(Continuation::PlaceAtMatches(MatchesKeyWait::AfterG));
                return;
            }
            (MatchesKeyWait::First, Some(Bound::Command(KeyCommand::SearchAgain { .. })))
            | (MatchesKeyWait::AfterG, Some(Bound::Command(KeyCommand::SelectMatch(_)))) => {
                MatchesOf::LastSearch
            }
            (MatchesKeyWait::First, Some(Bound::Command(KeyCommand::SearchWord(direction)))) => {
                MatchesOf::Word(direction)
            }
            _ => {
                self.notify(Notice::NotASearchAfterZq);
                self.vim.failed = true;
                self.clear_pending();
                return;
            }
        };
        self.place_cursors_at_matches(source);
        self.clear_pending();
    }

    /// `g` `Z` `z` `]` `[` `<Leader>` のあとのキー: 表で引いて実行する。表にないキーは前置きごと捨てる。
    /// `Z` `z` `<Leader>` のあとは、何を打っても打ちかけごと終える（Vim と同じく、次のキーは別のコマンドにならない。
    /// オペレータのあとの `dzt` も捨てる。`<Leader>` の前の回数とレジスタは使わない）
    fn lead_key(&mut self, lead: Lead, ch: char) {
        self.vim.pending.continuation = None;
        let hit = self.lookup(Some(lead), VimKey::Char(ch));
        self.run_bound(hit);
        match lead {
            // `zq` は次のキー（どの一致に置くか）を待つ
            Lead::Scroll if self.vim.pending.continuation.is_some() => {}
            Lead::Z | Lead::Scroll | Lead::Leader => self.clear_pending(),
            Lead::G | Lead::Bracket(_) => {}
        }
    }

    /// 表で引いた割り当て先を実行する（使った行として覚える）。表になければ打ちかけを捨てる
    fn run_bound(&mut self, hit: Option<Hit>) {
        if let Some(hit) = hit {
            self.note_hit(hit);
        }
        match hit.map(|hit| hit.bound) {
            Some(Bound::Motion(motion)) => {
                let motion = self.placed(motion);
                self.apply_motion(motion, None);
            }
            // Visual なら選択に当てる（`operator_key` が振り分ける）
            Some(Bound::Operator(operator)) => self.operator_key(operator),
            Some(Bound::Lead(lead)) => {
                self.vim.pending.continuation = Some(Continuation::Lead(lead));
            }
            Some(Bound::Char(command)) => {
                self.vim.pending.continuation = Some(Continuation::Char(command));
            }
            Some(Bound::TextObject(scope)) => {
                self.vim.pending.continuation = Some(Continuation::TextObject(scope));
            }
            Some(Bound::Command(command)) => self.run_command(command),
            // Visual はそのまま（選んだ所を使うコマンドもある）
            Some(Bound::App(command)) => {
                self.out.push(VimEffect::RunApp(command));
                self.clear_pending();
            }
            None => self.clear_pending(),
        }
    }

    /// Ctrl を押したキー: 前置きのあとの行（`g Ctrl-A`）があればそれを、なければ前置きなしの行を引く。
    /// 前置きのあとの Ctrl のキーは、前置きを見ずに効く（`g Ctrl-D` はスクロールする。Neovim は何もしないが、
    /// 追わないと決めた違い。台帳の `vim::ledger::NOTES`）。
    ///
    /// 打ちかけのキーを残すなら true（オペレータのあとの `Ctrl-V`。範囲を矩形にして、オペレータを待ったまま）
    fn control_key(&mut self, key: Key) -> bool {
        let Key::Char(ch) = key else {
            return false;
        };
        let chord = VimKey::Control(ch);
        let after_lead = match self.vim.pending.continuation {
            Some(Continuation::Lead(lead)) => self.lookup(Some(lead), chord),
            Some(
                Continuation::TextObject(_)
                | Continuation::Char(_)
                | Continuation::PlaceAtMatches(_),
            )
            | None => None,
        };
        let hit = after_lead.or_else(|| self.lookup(None, chord));
        // ジャンプリストをたどるキーは Normal モードだけのもの。Visual モードとオペレータのあとでは何もせずに失敗する
        // （Neovim の `nv_pcmark` の `checkclearopq`。マクロはそこで止まる）
        if hit.is_none() && self.goes_through_jumps_in_normal(chord) {
            self.vim.failed = true;
        }
        let keeps = matches!(
            hit.map(|hit| hit.bound),
            Some(Bound::Command(KeyCommand::ForceMotion(_)))
        );
        self.run_bound(hit);
        keeps
    }

    /// Normal モードでジャンプリストをたどるキー（`Ctrl-O` `Ctrl-I`）か
    fn goes_through_jumps_in_normal(&self, chord: VimKey) -> bool {
        matches!(
            keymap::lookup(self.vim.settings.bindings, None, chord, Place::Normal),
            Some(Bound::Command(KeyCommand::Jump(_)))
        )
    }

    /// `r` `f` `F` `t` `T` `m` `'` `` ` `` `q` `@` `"` のあとの 1 文字
    fn char_command(&mut self, command: CharCommand, key: Key) {
        let ch = match (key, command) {
            (Key::Char(ch), _) => ch,
            (Key::Enter, CharCommand::Replace) => '\n',
            _ => {
                self.clear_pending();
                return;
            }
        };
        match command {
            CharCommand::Replace => {
                if self.vim.mode.visual().is_some() {
                    self.replace_visual(ch);
                } else {
                    self.replace_chars(ch);
                }
                self.clear_pending();
            }
            CharCommand::SetMark => {
                self.set_mark(ch);
                self.clear_pending();
            }
            CharCommand::JumpMark(jump) => {
                self.jump_to_mark(ch, jump);
                self.clear_pending();
            }
            CharCommand::Record => {
                self.start_macro(ch);
                self.clear_pending();
            }
            CharCommand::Play => self.play_macro(ch),
            // Vim にもない名前なら、Vim と同じく打ちかけのコマンドごと捨てる
            CharCommand::Register => match RegisterName::parse(ch) {
                Some(name) => self.vim.pending.register = Some(name),
                None => self.clear_pending(),
            },
            CharCommand::Find(find) => {
                self.vim.memory.last_find = Some((find, ch));
                self.apply_motion(
                    Motion::FindChar {
                        find,
                        target: ch,
                        repeated: false,
                    },
                    None,
                );
            }
        }
    }
}
