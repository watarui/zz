//! 読むだけのレジスタ（`".` `":` `"/` `"%`）: 中身を読む・`".p` で入力し直す・書こうとしたら断る
//!
//! - `".`: 最後に入力したもの（[`crate::vim::state::Inserted`]）。Normal モードの `".p` `".P` `".gp` `".gP` は
//!   貼らずに、`a` / `i` で入って同じものを回数の分だけ入力し直して抜ける（`gp` `gP` はそのあと `l`）。`.` はその
//!   入力（`a…<Esc>`）を繰り返し、`".` もその入力（回数の分も）になる。Insert モードの `Ctrl-R .` も入力し直す
//!   （`Ctrl-R Ctrl-O .` `Ctrl-R Ctrl-P .` は `i` も打ってから入力し直し、Insert モードを抜ける）。どれも Neovim の
//!   `do_put` の `'.'`（`stuff_inserted`）と同じ。Visual モードの `".p` も入力し直す（文字単位・矩形は `c` で、
//!   行単位は行を消して置いた空の行に。[`Step::put_last_inserted_over`]）。`r{char}` の 1 文字も入力したものに
//!   なる。まだ何も入力していなければ E29 で入力し直さないが、`gp` `gP` のあとの `l`（行単位の選択なら `j0`）は
//!   打つ（Neovim はキーを捨てたあとで `l` を積む）。`.` はその `".p` を繰り返す（打ち直すキーがないので、
//!   Neovim でも `".p` が直前の変更に残る）
//! - `":`: 最後に確定した Ex コマンド（`:` だけの Enter と、閉じたコマンドラインでは変わらない）
//! - `"/`: 最後の検索のパターン。`*` `#` で探したものは Vim の書き方（`\<word\>`）で返す
//! - `"%`: ファイルの名前（[`crate::vim::Settings::file_name`]）
//!
//! 空なら E29・E30・E35・E32 を知らせる。書こうとしたら（`".dd` `"/yiw`）鳴らして何もせず（カーソルは範囲の
//! 始まりへ。行単位の削除は保っていた列）、変更（`".cw`）は消さずに範囲の始まりから入力を始める（矩形なら各行に
//! 入れる）。Neovim の `op_delete` `op_yank` が、書けるレジスタかを消す前に見て断るのと同じ。`.` で繰り返した
//! `".cw` は、入力を始めたところで止まる（Neovim は鳴らすときに残りのキーを捨てる）

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::TextSource;
use crate::user_text::UserText;
use crate::vim::Vim;
use crate::vim::effect::{Notice, VimEffect};
use crate::vim::input::Event;
use crate::vim::state::{
    LastChange, Mode, OnLeave, Operator, READ_ONLY_REGISTERS, Register, RegisterInsert,
    RegisterKind, RegisterName, ReplayStep, Visual, VisualKind,
};

use super::Step;
use super::motion::MotionKind;
use super::operator::Landing;
use super::register::{PutCursor, PutOver};
use super::repeat::Replay;

/// 入力し直すときに打つキー
fn key(ch: char) -> Event<'static> {
    Event::Key(KeyInput::plain(Key::Char(ch), Millis::default()))
}

/// 入力し直すときに打つ Ctrl 付きのキー
fn control(ch: char) -> Event<'static> {
    Event::Key(KeyInput {
        key: Key::Char(ch),
        modifier: Modifier::Control,
        at: Millis::default(),
    })
}

/// 入力し直して抜ける Esc
fn escape() -> Event<'static> {
    Event::Key(KeyInput::plain(Key::Escape, Millis::default()))
}

/// `.` で繰り返す変更のキーが、読むだけのレジスタを選んでいるか（`".cw`）
pub(super) fn names_read_only(keys: &[KeyInput]) -> bool {
    keys.windows(2).any(|pair| {
        pair[0].key == Key::Char('"')
            && pair[0].modifier == Modifier::None
            && pair[1].modifier == Modifier::None
            && matches!(pair[1].key, Key::Char(key) if matches!(RegisterName::parse(key), Some(RegisterName::ReadOnly(_))))
    })
}

/// 入力したもの（`pieces` のあとに `text`）を、Insert モードの `replay` に入力し直す（`.` の入力の部分と同じ）
pub(super) fn type_inserted(
    vim: &mut Vim,
    replay: &mut Replay<'_>,
    pieces: &[ReplayStep],
    text: &str,
) -> Vec<VimEffect> {
    let mut out = Vec::new();
    for piece in pieces {
        let effects = match piece {
            ReplayStep::Typed(typed) => replay.type_text(vim, typed),
            ReplayStep::Key(key) => replay.run(vim, Event::Key(*key)),
            ReplayStep::Submitted(_) | ReplayStep::Cancelled => Vec::new(),
        };
        out.extend(effects);
    }
    out.extend(replay.type_text(vim, text));
    out
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 読むだけのレジスタ `key` の中身を文字単位のレジスタとして返す（[`crate::vim::state::Memory::read_only_register`]）。
    /// なければ知らせて（E29・E30・E35・E32）`None`
    pub(super) fn read_only_register(&mut self, key: char) -> Option<Register> {
        let file_name = self.vim.settings.file_name.as_deref();
        let Some(text) = self.vim.memory.read_only_register(key, file_name) else {
            self.notify(match key {
                '.' => Notice::NoInsertedText,
                ':' => Notice::NoPreviousCommandLine,
                '/' => Notice::NoPreviousPattern,
                _ => Notice::NoFileName,
            });
            return None;
        };
        Some(Register {
            text,
            kind: RegisterKind::Charwise,
        })
    }

    /// `:reg` に並べる読むだけのレジスタ（[`READ_ONLY_REGISTERS`] の順。ないものは出さない）。
    /// `names` が空でなければ、そこに書いた名前だけ
    pub(super) fn read_only_listing(&self, names: &str) -> Vec<(char, UserText)> {
        let file_name = self.vim.settings.file_name.as_deref();
        READ_ONLY_REGISTERS
            .into_iter()
            .filter(|key| names.is_empty() || names.contains(*key))
            .filter_map(|key| {
                let text = self.vim.memory.read_only_register(key, file_name)?;
                Some((key, text.into()))
            })
            .collect()
    }

    /// ここまでの依頼を当てたテキストで `play` がキーを打ち、出た依頼を 1 つの編集にまとめる。中で打つキーは
    /// マクロに残さない（マクロには `".p` が残る）
    fn replay(&mut self, play: impl FnOnce(&mut Vim, &mut Replay<'_>) -> Vec<VimEffect>) {
        let earlier = std::mem::take(&mut self.out);
        self.vim.macro_depth += 1;
        let mut replay = Replay::new(self);
        // Neovim は入力し直す前に、元に戻す段を今のカーソルで始める（`do_put` の `u_save`）
        replay.change_from_start();
        replay.apply(&earlier);
        let mut out = earlier;
        out.extend(play(self.vim, &mut replay));
        self.vim.macro_depth -= 1;
        self.out = replay.coalesce(out, false);
    }

    /// 入力し直す前に、打ちかけと記録中の変更を捨てる（中で打つ `a` `i` `c` から `.` の記録が始まる）
    fn start_retyping(&mut self) {
        self.clear_pending();
        self.vim.memory.recording = None;
    }

    /// 最後に入力したものがない `".p` などを断る（E29）。Neovim は打ち直すキーを捨てるが、そのあとにカーソルを
    /// 動かすキー `moves`（`".gp` の `l` `j0`）は打つ（どれかが失敗したら、残りは捨てる）。`.` はこの `".p` を
    /// 繰り返す（モジュールの説明）
    fn refuse_retyping(&mut self, moves: &[char]) {
        self.notify(Notice::NoInsertedText);
        if let Some(recording) = &self.vim.memory.recording {
            self.vim.memory.last_change = Some(LastChange {
                keys: recording.keys.clone(),
                pieces: Vec::new(),
                inserted: None,
            });
        }
        if moves.is_empty() {
            return;
        }
        self.start_retyping();
        self.replay(|vim, replay| {
            let mut out = Vec::new();
            for &ch in moves {
                out.extend(replay.run(vim, key(ch)));
                if vim.failed {
                    break;
                }
            }
            out
        });
        self.vim.failed = true;
    }

    /// `".gp` `".gP` が入力し直したあとに `l` を打つか: カーソルが行の最後の文字と、最後の行の行末にないとき
    /// （Neovim の `do_put` と同じく、入力し直す前のカーソルで決める）
    fn moves_past_retyped(&self) -> bool {
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let end = self.text.line_range(line).end;
        let past_line = cursor >= end;
        let last_character = !past_line && self.text.next(cursor) >= end;
        let end_of_text = past_line && line == self.text.last_line();
        !(last_character || end_of_text)
    }

    /// Normal モードの `".p` `".P` `".gp` `".gP`（`after` は `p` `gp`）: 最後に入力したものを、`a` / `i` で入って
    /// `count` 回入力し直す（モジュールの説明）。`.` はこの `".p` ではなく、中の入力を繰り返す
    pub(super) fn put_last_inserted(&mut self, after: bool, count: usize, put_cursor: PutCursor) {
        let past = put_cursor == PutCursor::Past && self.moves_past_retyped();
        let Some(inserted) = self.vim.memory.last_inserted.clone() else {
            self.refuse_retyping(if past { &['l'] } else { &[] });
            return;
        };
        self.start_retyping();
        self.replay(|vim, replay| {
            let mut out = replay.run(vim, key(if after { 'a' } else { 'i' }));
            for _ in 0..count {
                out.extend(type_inserted(vim, replay, &inserted.pieces, &inserted.text));
            }
            out.extend(replay.run(vim, escape()));
            if past {
                out.extend(replay.run(vim, key('l')));
            }
            out
        });
    }

    /// Visual モードの `".p` `".P` `".gp` `".gP`: 文字単位・矩形の選択は `c` で変えて、最後に入力したものを `count`
    /// 回入力し直す（`.` はその `c`）。行単位の選択は行を消して空の行を置き（`".P` は消したものをレジスタに入れない）、
    /// そこで `i` から入力し直して（2 回目からは改行で区切る）、その行の空白以外の頭へ戻る（`".gp` は次の行の頭へ）。
    /// どれも Neovim の `nv_put_opt` と `do_put` の `'.'` と同じ
    pub(super) fn put_last_inserted_over(
        &mut self,
        visual: Visual,
        put: PutOver,
        count: usize,
        put_cursor: PutCursor,
    ) {
        let inserted = self.vim.memory.last_inserted.clone();
        if visual.kind != VisualKind::Line {
            let past = put_cursor == PutCursor::Past && self.moves_past_retyped();
            // 入力したものがなければ、Visual モードのまま（`".gp` の `l` は選択を広げる。Neovim と同じ）
            let Some(inserted) = inserted else {
                self.refuse_retyping(if past { &['l'] } else { &[] });
                return;
            };
            self.start_retyping();
            self.replay(|vim, replay| {
                let mut out = replay.run(vim, key('c'));
                for _ in 0..count {
                    out.extend(type_inserted(vim, replay, &inserted.pieces, &inserted.text));
                }
                out.extend(replay.run(vim, escape()));
                if past {
                    out.extend(replay.run(vim, key('l')));
                }
                out
            });
            return;
        }
        let empty_line = Register {
            text: "\n".to_string(),
            kind: RegisterKind::Linewise,
        };
        self.put_register_over_visual(empty_line, visual, put, PutCursor::On);
        // 入力したものがなければ、空の行を置いたまま（`".gp` は `j0` で次の行の頭へ。Neovim と同じ）
        let Some(inserted) = inserted else {
            self.refuse_retyping(if put_cursor == PutCursor::Past {
                &['j', '0']
            } else {
                &[]
            });
            return;
        };
        self.start_retyping();
        self.replay(|vim, replay| {
            let line = replay.cursor_line();
            let mut out = replay.run(vim, key('i'));
            for n in 0..count {
                if n > 0 {
                    // 自動の字下げを残さないよう、空白を 1 つ打って Ctrl-U で消す（Neovim と同じ）
                    out.extend(replay.type_text(vim, "\n "));
                    out.extend(replay.run(vim, control('u')));
                }
                out.extend(type_inserted(vim, replay, &inserted.pieces, &inserted.text));
            }
            out.extend(replay.run(vim, escape()));
            if put_cursor == PutCursor::Past {
                // `j0`（下に行がなければ `j` で止まる）
                out.extend(replay.run(vim, key('j')));
                if !vim.failed {
                    out.extend(replay.run(vim, key('0')));
                }
            } else {
                // `g'[`（入力を始めた行の空白以外の頭）
                for _ in line..replay.cursor_line() {
                    out.extend(replay.run(vim, key('k')));
                }
                out.extend(replay.run(vim, key('^')));
            }
            out
        });
    }

    /// Insert モードの `Ctrl-R .`（`how` は入れ方）: 最後に入力したものを `cursor` から入力し直し（打ったものとして
    /// `.` に残る）、入れたあとのカーソルを返す。`Ctrl-R Ctrl-O .` `Ctrl-R Ctrl-P .` は `i` も打ってから入力し直し、
    /// Insert モードを抜ける（Neovim と同じ）
    pub(super) fn retype_inserted(&mut self, how: RegisterInsert, cursor: usize) -> usize {
        let Some(inserted) = self.vim.memory.last_inserted.clone() else {
            self.notify(Notice::NoInsertedText);
            return cursor;
        };
        let leaves = matches!(how, RegisterInsert::NoIndent | RegisterInsert::FixIndent);
        let mut end = cursor;
        self.replay(|vim, replay| {
            let mut out = Vec::new();
            if leaves {
                out.extend(replay.type_text(vim, "i"));
            }
            out.extend(type_inserted(vim, replay, &inserted.pieces, &inserted.text));
            if leaves {
                out.extend(replay.run(vim, escape()));
            }
            end = replay.cursor();
            out
        });
        end
    }

    /// 読むだけのレジスタに書くオペレータ（`".d` `"/y` `".c`）なら true
    pub(super) fn writes_read_only(&self, operator: Operator) -> bool {
        matches!(self.register, Some(RegisterName::ReadOnly(_)))
            && matches!(
                operator,
                Operator::Yank | Operator::Delete | Operator::Change
            )
    }

    /// 読むだけのレジスタに書くオペレータ（範囲 `lower..upper`、形 `kind`）を断る（[`Self::refuse_read_only`]）。
    /// カーソルは範囲の始まり（Visual の行単位の変更は行頭、行単位の削除は保っていた列 `landing`。排他的な
    /// モーションの終わりを縮めて行単位にした削除は `None` で、範囲の始まり）。消すものがない範囲の削除は鳴らさない
    pub(super) fn refuse_read_only_range(
        &mut self,
        operator: Operator,
        kind: MotionKind,
        visual: bool,
        (lower, upper): (usize, usize),
        landing: Option<Landing>,
    ) {
        let first_line = self.text.line(lower);
        let at = match (operator, kind, landing) {
            (Operator::Change, MotionKind::Linewise, _) if visual => {
                self.text.line_range(first_line).start
            }
            (Operator::Delete, MotionKind::Linewise, Some(landing)) => {
                landing.on(&self.text, first_line)
            }
            _ => lower,
        };
        let nothing = operator == Operator::Delete
            && kind != MotionKind::Linewise
            && ((kind == MotionKind::Exclusive && lower == upper)
                || self.text.line_range(first_line).is_empty());
        self.refuse_read_only(operator, at, !nothing);
    }

    /// 読むだけのレジスタに書くオペレータを断る（モジュールの説明）: 変更なら `at` から入力を始め、ほかは
    /// Normal モードで `at` へ動く。`beep` なら鳴らす（消すものがない範囲の削除は鳴らさない。Neovim と同じ）
    pub(super) fn refuse_read_only(&mut self, operator: Operator, at: usize, beep: bool) {
        if beep {
            self.vim.failed = true;
        }
        if operator == Operator::Change {
            self.enter_insert(at, OnLeave::Nothing);
            return;
        }
        self.vim.mode = Mode::Normal;
        let target = self.text.clamp_normal(at);
        self.move_cursor(target);
    }
}
