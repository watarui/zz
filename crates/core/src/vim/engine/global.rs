//! `:g/pattern/コマンド`（`d` のほか）。`:g/x/d` だけは行をまとめて消す（`lines.rs`）
//!
//! Vim と同じく、先に一致した行に印を付け、印の残っている行ごとに、カーソルをその行の頭に置いてコマンドを動かす。
//! コマンドが行を足したり消したりしても、印の付いた行を見失わないよう、写したテキストで行にタグを付けて追う
//! （[`Replay::track_lines`]）。`norm` は Shell がエディタでキーを押すので、一致した行をまとめて渡す。

use std::ops::Range;

use crate::key::{Key, KeyInput, Millis};
use crate::text::TextSource;
use crate::vim::effect::{NormalLines, Notice, VimEffect};
use crate::vim::ex::{GlobalCommand, Matching};
use crate::vim::input::Event;
use crate::vim::state::Mode;

use super::Step;
use super::repeat::Replay;
use super::search::built_vim_query;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `:g/pattern/コマンド` `:v/pattern/コマンド`（空のパターンは直前の検索のパターン）
    pub(super) fn global(
        &mut self,
        lines: Range<usize>,
        pattern: &str,
        matching: Matching,
        command: GlobalCommand,
    ) {
        let Some((pattern, smart_case)) = self.ex_pattern(pattern) else {
            return;
        };
        let pattern = pattern.as_str();
        // 中の `:s` が同じパターン（`:g/pat/s//x/`）なら、ここで組み立てたものを使い回す
        let options = self.case_options(smart_case);
        let built = &mut self.vim.memory.built_pattern;
        let Ok(query) = built_vim_query(built, pattern, None, options) else {
            self.notify(Notice::InvalidPattern(pattern.into()));
            return;
        };
        let marked: Vec<usize> = lines
            .filter(|&line| {
                let found = query
                    .regex()
                    .is_some_and(|regex| regex.is_match(&self.text.line_text(line)));
                found == (matching == Matching::Matching)
            })
            .collect();
        if marked.is_empty() {
            self.notify(Notice::PatternNotFound(pattern.into()));
            return;
        }
        self.vim.mode = Mode::Normal;
        // 始める前の位置を、飛ぶ前の位置として 1 度だけ覚える。中のコマンドは覚えない（Neovim の `global_exe`）
        let from = self.ex_cursor();
        match command {
            GlobalCommand::Normal(keys) => {
                let global_jumps = self.remember_global_jump(from);
                self.out.push(VimEffect::RunNormal {
                    lines: NormalLines::Starts(marked),
                    keys,
                    global_jumps: Some(global_jumps),
                });
            }
            GlobalCommand::Ex(command) => {
                let kept = self.vim.kept_jumps();
                let since = self.out.len();
                self.global_ex(&marked, &command);
                self.vim.restore_jumps(kept);
                self.settle_jumps(&[from], since);
            }
        }
    }

    /// 印を付けた行ごとに Ex コマンドを動かす。行ごとの知らせ（置換の数など）は出さない。
    ///
    /// 中のコマンドがエラーを知らせたら、その行で止めて、そのエラーだけを知らせる（Neovim の `global_busy`。
    /// カーソルは止めた行の頭）。`:s` の見つからない（E486）は、`:g` の中ではエラーにしない（Neovim の `do_sub`）
    fn global_ex(&mut self, marked: &[usize], command: &str) {
        let last_ex = self.vim.memory.last_ex.clone();
        // 当て直すキーは、記録中のマクロや `.` に入れない（再生中と同じ扱い）
        self.vim.macro_depth += 1;
        let mut replay = Replay::new(self);
        let mut out = Vec::new();
        let mut stopped_by = None;
        // タグは始めたときの行番号。印の行を前から順に尋ねる
        replay.track_lines();
        for &tag in marked {
            let Some(line) = replay.line_of_tag(tag) else {
                continue;
            };
            out.push(replay.move_to_line(line));
            let colon = KeyInput::plain(Key::Char(':'), Millis(0));
            let mut effects = replay.run(self.vim, Event::Key(colon));
            effects.extend(replay.run(self.vim, Event::CommandLineSubmitted(command.into())));
            stopped_by = effects.iter().find_map(|effect| match effect {
                VimEffect::Notify(notice)
                    if notice.is_error() && !matches!(notice, Notice::PatternNotFound(_)) =>
                {
                    Some(notice.clone())
                }
                _ => None,
            });
            out.extend(effects.into_iter().filter(|effect| {
                !matches!(effect, VimEffect::OpenCommandLine(_) | VimEffect::Notify(_))
            }));
            // エラーで止めたときと、元に戻すを当てられなかったときは、次の行へ進まない（後者は、違うテキストの
            // 上で続きを当てないため）
            if stopped_by.is_some() || replay.diverged() {
                break;
            }
        }
        self.vim.macro_depth -= 1;
        self.out.extend(replay.coalesce(out, false));
        self.vim.memory.last_ex = last_ex;
        self.vim.memory.recording = None;
        self.vim.failed = false;
        if let Some(notice) = stopped_by {
            self.notify(notice);
        }
    }
}
