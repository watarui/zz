//! Ex コマンド（`:`）の実行
//!
//! 文字列の解析は [`crate::vim::ex`] がして、ここは解析済みの [`ExCommand`] を実行する。
//! 行をまとめて書き換えるもの（`:m` `:sort` など）は `lines.rs`、置換は `substitute.rs`。

use std::ops::Range;

use crate::config::TabWidth;
use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::effect::{InsertSource, Notice, TabRequest, Toggle, VimEffect};
use crate::vim::ex::Joining;
use crate::vim::ex::{CaseOption, ExCommand, Lines, ParseError, ShiftDirection, Substitute};
use crate::vim::state::{Highlight, LastSearch, Mode, Operator, SearchSource, SmartCase};
use crate::vim::text::{Column, VimText};
use crate::vim::{VimUse, ex_catalog};

use super::Step;
use super::operator::{Landing, shift_line};
use super::repeat::{Replay, replacements};
use crate::vim::state::Taken;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    #[expect(
        clippy::too_many_lines,
        reason = "Ex コマンドごとの分岐を 1 つの match に並べる"
    )]
    pub(super) fn execute_ex(&mut self, input: &str) {
        let lines = self.ex_lines();
        let command = match ExCommand::parse(input, &lines) {
            Ok(command) => command,
            Err(ParseError::Unknown) => {
                let input = input.trim_matches([' ', '\t']).to_string();
                self.notify(Notice::NotAnEditorCommand(input.into()));
                return;
            }
            Err(ParseError::InvalidRange) => {
                self.notify(Notice::InvalidRange);
                return;
            }
            Err(ParseError::MarkNotSet) => {
                self.notify(Notice::MarkNotSet);
                return;
            }
            Err(ParseError::NoRangeAllowed) => {
                self.notify(Notice::NoRangeAllowed);
                return;
            }
            Err(ParseError::PartialWrite) => {
                self.notify(Notice::PartialWrite);
                return;
            }
        };
        self.note_ex(input, &command);
        match command {
            ExCommand::Nothing => {}
            ExCommand::NoHighlight => self.hide_search_highlight(),
            ExCommand::Write(overwrite) => self.out.push(VimEffect::Write(overwrite)),
            ExCommand::Quit => self.out.push(VimEffect::Close),
            ExCommand::Discard => self.out.push(VimEffect::Discard),
            ExCommand::Exit(overwrite) => self.out.push(VimEffect::Exit(overwrite)),
            ExCommand::Tabs(request) => self.out.push(VimEffect::Tabs(request)),
            ExCommand::WriteQuit(overwrite) => {
                self.out
                    .extend([VimEffect::Write(overwrite), VimEffect::Close]);
            }
            ExCommand::WriteQuitAll(overwrite) => self.out.extend([
                VimEffect::Tabs(TabRequest::WriteAll(overwrite)),
                VimEffect::Tabs(TabRequest::CloseAll),
            ]),
            ExCommand::WriteCopy { name, overwrite } => {
                self.out.push(VimEffect::WriteCopy { name, overwrite });
            }
            ExCommand::SaveAs { name, overwrite } => {
                self.out.push(VimEffect::SaveAs { name, overwrite });
            }
            ExCommand::Revert => {
                self.vim.mode = Mode::Normal;
                self.out.push(VimEffect::Revert);
            }
            ExCommand::Undo => self.rewind_history(VimEffect::Undo, 1),
            ExCommand::Redo => self.rewind_history(VimEffect::Redo, 1),
            ExCommand::Goto(line) => self.goto_line(line),
            ExCommand::Delete(lines) => self.delete_lines(lines),
            ExCommand::Yank(lines) => self.yank_lines(lines),
            ExCommand::Sort(lines, options) => self.sort_lines(lines, options),
            ExCommand::DeleteMatching {
                lines,
                pattern,
                delete,
            } => self.delete_matching_lines(lines, &pattern, delete),
            ExCommand::Global {
                lines,
                pattern,
                matching,
                command,
            } => self.global(lines, &pattern, matching, command),
            ExCommand::Shift {
                lines,
                direction,
                times,
            } => self.shift_ex(lines, direction, times),
            ExCommand::Join { lines, joining } => self.join_ex(lines, joining),
            ExCommand::Move { lines, to } => self.move_lines(lines, to),
            ExCommand::Copy { lines, to } => self.copy_lines(lines, to),
            ExCommand::Retab { lines, width } => self.retab(lines, width),
            ExCommand::Substitute(substitute) => self.substitute_with_last_pattern(substitute),
            ExCommand::RepeatSubstitute { lines, keep_flags } => {
                self.repeat_substitute(lines, keep_flags);
            }
            ExCommand::Normal { lines, keys } => {
                self.vim.mode = Mode::Normal;
                self.out.push(VimEffect::RunNormal {
                    lines: lines.into(),
                    keys,
                    global_jumps: None,
                });
            }
            ExCommand::Set(option, toggle) => self.out.push(VimEffect::SetOption(option, toggle)),
            ExCommand::SetCase(option, toggle) => self.set_case(option, toggle),
            ExCommand::SetTabStop(width) => self.set_tab_width(width),
            ExCommand::SetTextWidth(width) => self.vim.memory.text_width = width,
            ExCommand::Registers(names) => {
                let mut listing = self.vim.memory.registers.listing(&names);
                listing.extend(self.read_only_listing(&names));
                self.notify(Notice::Registers(listing));
            }
            ExCommand::Marks => self.list_marks(),
            ExCommand::WorkingDirectory => self.out.push(VimEffect::ShowDirectory),
            ExCommand::Read { to, source } => self.read_into(to, source),
            ExCommand::External(command) => self.out.push(VimEffect::RunExternal(command)),
            ExCommand::Filter { lines, command } => {
                self.vim.mode = Mode::Normal;
                let start = self.text.line_range_with_newline(lines.start).start;
                let end = self.text.line_range_with_newline(lines.end - 1).end;
                self.out.push(VimEffect::FilterThroughExternal {
                    range: start..end,
                    command,
                });
            }
        }
    }

    /// `:nohlsearch`: 検索の強調表示を消す（次に探すまで）
    pub(super) fn hide_search_highlight(&mut self) {
        if let Some(search) = &mut self.vim.memory.last_search {
            search.highlight = Highlight::Hidden;
        }
    }

    /// 読めた Ex コマンドを、一覧の行の名前で使った（[`crate::vim::Vim::used`]）。再生の中（`:g` の中のコマンド・
    /// `@:`）なら名前も引かない
    fn note_ex(&mut self, input: &str, command: &ExCommand) {
        if self.vim.replaying() {
            return;
        }
        if let Some(name) = ex_catalog::usage_name(input, command) {
            self.note_use(VimUse::Ex(name));
        }
    }

    /// `:j` `:j!`
    fn join_ex(&mut self, lines: Range<usize>, joining: Joining) {
        if !self.join_lines(lines.len(), Some(lines.start), joining) {
            // つなぐ行がなくても、その行の同じ列へ動く（Vim と同じ）
            let column = Column::At(self.text.column(self.cursor()));
            let target = self
                .text
                .clamp_normal(self.text.offset(lines.start, column));
            self.move_cursor(target);
            return;
        }
        // `J` と違い、カーソルはつないだ行の最初の空白でない文字（Vim と同じ）。つなぐのは行末より後ろ
        // だけなので、字下げの終わりの位置は変わらない（空白だけの行なら、そこへつないだ文字が来る。空の行だけを
        // つないで空白だけの行のままなら、最後の文字）。置き換えはつないだ行の 1 つなので、テキストを写さずに
        // 置き換えたあとのテキストを読む
        let indent_end = self.text.indent_end(lines.start);
        let target = if let [(range, text)] = replacements(&self.out).as_slice() {
            VimText::new(&self.text.patched(range.clone(), text)).clamp_normal(indent_end)
        } else {
            let mut replay = Replay::new(self);
            replay.apply(&self.out);
            replay.text_and_cursor().0.clamp_normal(indent_end)
        };
        self.remove_cursor_moves();
        self.move_cursor(target);
    }

    /// `:s`。空のパターンは直前の検索のパターン
    fn substitute_with_last_pattern(&mut self, mut substitute: Substitute) {
        let Some((pattern, smart_case)) = self.ex_pattern(&substitute.pattern) else {
            return;
        };
        substitute.pattern = pattern.into();
        self.substitute(&substitute, smart_case);
        // `:&` で繰り返すのは、パターンを書いた置換（`:&` 自身はフラグを書き換えない）
        self.vim.memory.last_substitute = Some(substitute);
    }

    /// `:s` `:g` のパターン。空なら直前の検索のパターン（なければ E35）。使ったパターンを直前の検索にする
    /// （そのあとの `n` で探せる。向きは変えない。Vim と同じ）。直前の検索を使うなら、smartcase の扱いも引き継ぐ
    pub(super) fn ex_pattern(&mut self, pattern: &str) -> Option<(String, SmartCase)> {
        let last = self.vim.memory.last_search.as_ref();
        let (pattern, smart_case, source) = if pattern.is_empty() {
            let Some(search) = last else {
                self.notify(Notice::NoPreviousPattern);
                return None;
            };
            (search.pattern.clone(), search.smart_case, search.source)
        } else {
            (pattern.to_string(), SmartCase::Applies, SearchSource::Typed)
        };
        let direction = last.map_or(Direction::Forward, |search| search.direction);
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
            smart_case,
            highlight: Highlight::Shown,
            source,
        });
        Some((pattern, smart_case))
    }

    /// 行番号を解析するための文脈（今の行・最終行・マーク）。マークには、直前の Visual モードの選択の始まりと終わり
    /// （`'<` `'>`）も入れる（Visual モードから開いた `:` に入れる `'<,'>` も、Normal モードで打った `:'<,'>` も、
    /// Neovim と同じく直前の選択の行にする）
    fn ex_lines(&self) -> Lines {
        let last = self.text.last_line();
        let visual_marks = ['<', '>']
            .into_iter()
            .filter_map(|name| Some((name, self.visual_mark(name == '<')?.line)));
        Lines {
            current: self.text.line(self.view.selection.start).min(last),
            last,
            marks: self
                .vim
                .memory
                .marks
                .iter()
                .map(|(name, mark)| (*name, mark.line))
                .chain(visual_marks)
                .collect(),
        }
    }

    /// `:d`。カーソルは最初の空白でない文字へ（Normal の `dd` と違い、列を保たない。Neovim と同じ）
    fn delete_lines(&mut self, lines: Range<usize>) {
        self.vim.mode = Mode::Normal;
        self.forget_line_undo();
        let from = self.ex_cursor();
        let since = self.out.len();
        let cursor = self.text.line_range(lines.start).start;
        let last = lines.end - 1;
        // 元に戻す段が覚えるカーソルは、範囲の最初の行の保ちたい列（Neovim は先にそこへ動く）
        let kept = self.kept_landing(self.cursor()).on(&self.text, lines.start);
        self.change_from(kept);
        self.apply_linewise(
            Operator::Delete,
            lines.start,
            last,
            cursor,
            Landing::FirstNonBlank,
        );
        self.remember_ex_jump(from, since, &lines);
    }

    /// `:>` `:<`。カーソルは範囲の最後の行の最初の空白でない文字（`>>` と違う。Neovim と同じ）
    fn shift_ex(&mut self, lines: Range<usize>, direction: ShiftDirection, times: usize) {
        let from = self.ex_cursor();
        self.remove_cursor_moves();
        let last = lines.end - 1;
        // 字下げが変わった行があれば最初の空白でない文字へ。どの行も変わらなければ（字下げのない行の `:<`）列を保つ
        // （Neovim と同じ。空の行があれば行頭）
        let width = self.vim.settings.shift_width;
        let unchanged = (lines.start..=last).all(|line| {
            let content = self.text.line_text(line);
            !content.is_empty() && shift_line(&content, direction, width) == content
        });
        let kept = self.kept_landing(self.cursor());
        // 元に戻す段が覚えるカーソルは、範囲の最初の行の保ちたい列（Neovim は先にそこへ動く）
        self.change_from(kept.on(&self.text, lines.start));
        // 1 行なら変える前に覚える。`U` のあとのカーソルは、その行の保っていた列（Neovim は先にそこへ動く）
        if lines.len() == 1 {
            let at = kept.on(&self.text, lines.start);
            self.save_line_at(at);
        }
        let landing = if unchanged {
            kept
        } else {
            Landing::FirstNonBlank
        };
        let since = self.out.len();
        self.shift_lines(lines.start, last, direction, times, last, landing);
        self.settle_jumps(&[from], since);
    }

    /// `:{行番号}`。列を保つ（Neovim の既定 `nostartofline`）。飛ぶ移動ではない（`''` もジャンプリストも変えない。
    /// Neovim と同じ）
    fn goto_line(&mut self, line: usize) {
        self.vim.mode = Mode::Normal;
        self.remove_cursor_moves();
        let cursor = self.cursor();
        let column = self.kept_column(cursor);
        self.vim.memory.desired_column = Some(column);
        let line = line.min(self.text.last_line());
        let target =
            self.text
                .clamp_normal(self.text.display_offset(line, column, self.tab_width()));
        self.move_cursor(target);
    }

    /// `:y`
    fn yank_lines(&mut self, lines: Range<usize>) {
        let register = self.linewise_register(lines.start, lines.end - 1);
        let from = self.lines_span(lines.start, lines.end - 1);
        self.store_register(register, Taken::Yank, vec![from]);
        self.notify(Notice::LinesYanked(lines.len()));
    }

    /// `:set ignorecase` `:set smartcase` など
    fn set_case(&mut self, option: CaseOption, toggle: Toggle) {
        let case = &mut self.vim.memory.case;
        let flag = match option {
            CaseOption::IgnoreCase => &mut case.ignore_case,
            CaseOption::SmartCase => &mut case.smart_case,
        };
        *flag = match toggle {
            Toggle::On => true,
            Toggle::Off => false,
            Toggle::Flip => !*flag,
        };
    }

    /// `:set tabstop` と `:retab {幅}`: 字下げの幅を変え、エディタのタブの幅も変えてもらう
    pub(super) fn set_tab_width(&mut self, width: TabWidth) {
        self.vim.settings.shift_width = width;
        self.out.push(VimEffect::SetTabWidth(width));
    }

    /// `:r`。`to` 行目の後ろ（行頭）に差し込むよう頼む
    fn read_into(&mut self, to: usize, source: InsertSource) {
        self.vim.mode = Mode::Normal;
        let (at, newline_before) = if to == 0 {
            (0, false)
        } else {
            let line = (to - 1).min(self.text.last_line());
            let with_newline = self.text.line_range_with_newline(line);
            let has_newline = with_newline.end > self.text.line_range(line).end;
            (with_newline.end, !has_newline)
        };
        self.out.push(VimEffect::InsertLines {
            source,
            at,
            newline_before,
        });
    }
}
