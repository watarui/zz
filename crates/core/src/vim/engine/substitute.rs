//! 置換（`:s` と、直前の置換を繰り返す `:&` `:&&`）

use std::ops::Range;

use crate::pattern::{Pattern, Replacement};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::ex::{Occurrences, Substitute, expand_previous_replacement, replacement_from_vim};
use crate::vim::state::{Mode, SmartCase};

use super::Step;
use super::search::vim_query;

/// 1 行を置換した結果と、置き換えた数
fn substitute_line(
    query: &Pattern,
    content: String,
    replacement: &Replacement,
    occurrences: Occurrences,
) -> (String, usize) {
    match occurrences {
        Occurrences::All => {
            let result = query.replace_all(&content, replacement);
            (result.text, result.count)
        }
        Occurrences::First => query
            .regex()
            .and_then(|regex| regex.find(&content))
            .and_then(|found| query.replace_at(&content, found.range(), replacement))
            .map_or((content, 0), |replaced| (replaced.text, 1)),
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `:s`。最後に置き換えた行の先頭（空白以外）にカーソルを置き、2 か所以上なら数を知らせる。置き換えたら飛ぶ
    /// 移動として、始める前の位置を `''` とジャンプリストに覚える（Neovim と同じ。`:&` `&` `g&` も）。
    /// 置換文字列の `~` は前の置換文字列に広げ、広げたものを次の前の置換文字列として覚える。覚え直すのは
    /// パターンが正しいときだけで、一致しなくても覚え直す（Neovim と同じ）
    pub(super) fn substitute(&mut self, command: &Substitute, smart_case: SmartCase) {
        let from = self.ex_cursor();
        let options = self.case_options(smart_case);
        let Ok(query) = vim_query(&command.pattern, command.case, options) else {
            self.notify(Notice::InvalidPattern(command.pattern.clone()));
            return;
        };
        let source = expand_previous_replacement(
            &command.replacement,
            &self.vim.memory.previous_replacement,
        );
        let replacement = replacement_from_vim(&source);
        self.vim.memory.previous_replacement = source;
        let mut replaced_lines = Vec::new();
        let mut substitutions = 0;
        let mut changed_lines = 0;
        let mut last_changed = None;
        // 最初に置き換えた行の、変える前の中身（`U`）
        let mut first_original = None;
        for line in command.lines.clone() {
            let content = self.text.line_text(line);
            let original = content.clone();
            let (result, count) =
                substitute_line(&query, content, &replacement, command.occurrences);
            if count > 0 {
                substitutions += count;
                changed_lines += 1;
                last_changed = Some(line);
                first_original.get_or_insert((line, original));
            }
            replaced_lines.push(result);
        }
        let Some(last_changed) = last_changed else {
            self.notify(Notice::PatternNotFound(command.pattern.clone()));
            return;
        };
        let start = self.text.line_range(command.lines.start).start;
        let end = self.text.line_range(command.lines.end - 1).end;
        self.vim.mode = Mode::Normal;
        self.remove_cursor_moves();
        // Neovim は最初に置き換える行だけを、変える前に覚える（覚えるときのカーソルは行頭）
        let first_line = first_original.as_ref().map(|(line, _)| *line);
        if let Some((line, original)) = first_original {
            self.save_line_as(line, original, 0);
        }
        // カーソルは最後に置き換えた行。置き換えで増えた改行（`\r`）の分だけ下へずれる
        let added: usize = replaced_lines[..=last_changed - command.lines.start]
            .iter()
            .map(|line| line.matches('\n').count())
            .sum();
        let since = self.out.len();
        // 元に戻す段が覚えるカーソルは、最初に置き換えた行の行頭（Neovim と同じ）
        let first_changed = first_line.unwrap_or(command.lines.start);
        self.change_from(self.text.line_range(first_changed).start);
        self.replace_and_move(start..end, replaced_lines.join("\n"), |after| {
            after.first_non_blank(last_changed + added)
        });
        // 1 つでも置き換えたら、始める前の位置を飛ぶ前の位置として覚える（Neovim の `do_sub`）
        self.settle_jumps(&[from], since);
        // 2 行以上に当たったなら 2 か所以上なので、数だけで決まる
        if substitutions > 1 {
            self.notify(Notice::Substitutions {
                count: substitutions,
                lines: changed_lines,
            });
        }
    }

    /// `:&`（`keep_flags` なら `:&&`）: 直前の置換を `lines` に繰り返す。`:&` はフラグを引き継がない
    pub(super) fn repeat_substitute(&mut self, lines: Range<usize>, keep_flags: bool) {
        let Some(previous) = self.vim.memory.last_substitute.clone() else {
            self.notify(Notice::NoPreviousSubstitute);
            return;
        };
        let mut command = Substitute { lines, ..previous };
        if !keep_flags {
            command.occurrences = Occurrences::First;
            command.case = None;
        }
        self.substitute(&command, SmartCase::Applies);
    }
}
