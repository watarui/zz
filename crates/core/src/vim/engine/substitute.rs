//! 置換（`:s` と、直前の置換を繰り返す `:&` `:&&`）

use std::ops::Range;

use crate::pattern::{EmptyMatches, Pattern, Replacement};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::ex::{Occurrences, Substitute, expand_previous_replacement, replacement_from_vim};
use crate::vim::state::{Mode, VimSearchReading};

use super::Step;
use super::search::built_vim_query;

/// 1 行を置換した結果と、置き換えた数（置き換えなければ `None`）
fn substitute_line(
    query: &Pattern,
    content: &str,
    replacement: &Replacement,
    occurrences: Occurrences,
) -> Option<(String, usize)> {
    match occurrences {
        Occurrences::All => {
            let result = query.replace_all(content, replacement, EmptyMatches::LikeVim);
            (result.count > 0).then_some((result.text, result.count))
        }
        Occurrences::First => query
            .regex()
            .and_then(|regex| regex.find(content))
            .and_then(|found| query.replace_at(content, found.range(), replacement))
            .map(|replaced| (replaced.text, 1)),
    }
}

/// 前と後の両方にある所で違う（どちらも、もう片方の頭になっていない）
fn differ_inside(before: &str, after: &str) -> bool {
    before.bytes().zip(after.bytes()).any(|(a, b)| a != b)
}

/// 範囲の行を置換した結果。置き換えるのは、置き換えた最初の行から最後の行まで
#[derive(Debug)]
struct Substituted {
    /// テキストの置き換える範囲（最初に置き換えた行の頭から、最後に置き換えた行の終わりまで。改行は含めない）
    range: Range<usize>,
    /// 範囲に入れる文字列（間の置き換えなかった行は、そのまま）
    text: String,
    /// 最初に置き換えた行と、その変える前の中身（`U`）
    first: (usize, String),
    /// 最後に置き換えた行
    last: usize,
    /// 置き換えで増えた改行（`\r`）の数
    added: usize,
    /// 置き換えた数
    substitutions: usize,
    /// 置き換えた行の数
    changed_lines: usize,
    /// 範囲の終わりの行まで置き換える（[`substitute_lines`]）
    to_range_end: bool,
}

/// `lines` の各行を置換する。どの行も置き換えなければ `None`。
///
/// 範囲の行の全部でなく、置き換えた最初の行から最後の行までを置き換える（読む行は 1 回だけ写し、置き換えなかった
/// 行は写さない。間の行は、そのまま写す）。元に戻す履歴のパッチ（[`crate::text::history::TextPatch::replacing`]）は
/// 前と後の同じ頭の行と同じ末尾を削るので、範囲の全部を置き換えたときと同じになる。ただし最初に置き換えた行の前と後の
/// 片方がもう片方の頭なら（`:s/$/x/`）、同じ頭が次の行まで続くことがあり、削る所が変わるので、範囲の終わりの行まで
/// 置き換える
fn substitute_lines<T: TextSource + ?Sized>(
    source: &T,
    lines: Range<usize>,
    query: &Pattern,
    replacement: &Replacement,
    occurrences: Occurrences,
) -> Option<Substituted> {
    let mut found: Option<Substituted> = None;
    for_each_line(source, lines.clone(), |line, start, content| {
        let Some((result, count)) = substitute_line(query, content, replacement, occurrences)
        else {
            return;
        };
        let end = start + content.len();
        let added = result.matches('\n').count();
        if let Some(found) = &mut found {
            // 間の置き換えなかった行（前に置き換えた行の終わりの改行から、この行の頭まで）
            found.text.push_str(&source.slice(found.range.end..start));
            found.text.push_str(&result);
            found.range.end = end;
            found.last = line;
            found.added += added;
            found.substitutions += count;
            found.changed_lines += 1;
        } else {
            let to_range_end = !differ_inside(content, &result);
            found = Some(Substituted {
                range: start..end,
                text: result,
                first: (line, content.to_string()),
                last: line,
                added,
                substitutions: count,
                changed_lines: 1,
                to_range_end,
            });
        }
    });
    let mut found = found?;
    if found.to_range_end {
        let last = lines.end - 1;
        let end = source.line_start(last) + source.line(last).len();
        found.text.push_str(&source.slice(found.range.end..end));
        found.range.end = end;
    }
    Some(found)
}

/// 一度にまとめて写す行の数。テストでは小さくして、まとまりの境目を通す
#[cfg(not(test))]
const LINES_AT_ONCE: usize = 4096;
#[cfg(test)]
const LINES_AT_ONCE: usize = 3;

/// 範囲の行を前から順に、行の番号と頭のオフセットと中身（`\n` を含まない）で `visit` に渡す。
///
/// 1 行ずつ行を探すと（Rope では行ごとに木をたどる）、行の多いテキストの `:%s` で、それがいちばん重い。このため
/// `LINES_AT_ONCE` 行ずつまとめて写し、改行で切る
fn for_each_line<T: TextSource + ?Sized>(
    source: &T,
    lines: Range<usize>,
    mut visit: impl FnMut(usize, usize, &str),
) {
    let mut first = lines.start;
    while first < lines.end {
        let end = first.saturating_add(LINES_AT_ONCE).min(lines.end);
        let last = end - 1;
        let start = source.line_start(first);
        let block = source.slice(start..source.line_start(last) + source.line(last).len());
        let mut offset = start;
        for (line, content) in (first..end).zip(block.split('\n')) {
            visit(line, offset, content);
            offset += content.len() + 1;
        }
        first = end;
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `:s`。最後に置き換えた行の先頭（空白以外）にカーソルを置き、2 か所以上なら数を知らせる。置き換えたら飛ぶ
    /// 移動として、始める前の位置を `''` とジャンプリストに覚える（Neovim と同じ。`:&` `&` `g&` も）。
    /// 置換文字列の `~` は前の置換文字列に広げ、広げたものを次の前の置換文字列として覚える。覚え直すのは
    /// パターンが正しいときだけで、一致しなくても覚え直す（Neovim と同じ）
    pub(super) fn substitute(&mut self, command: &Substitute, reading: VimSearchReading) {
        let from = self.ex_cursor();
        let options = self.vim.memory.case;
        // `:g` は一致した行ごとに `:s` を動かすので、同じパターンなら組み立て直さない
        let built = &mut self.vim.memory.built_pattern;
        let Ok(query) = built_vim_query(built, &command.pattern, reading, command.case, options)
        else {
            self.notify(Notice::InvalidPattern(command.pattern.clone()));
            return;
        };
        let source = expand_previous_replacement(
            &command.replacement,
            &self.vim.memory.previous_replacement,
        );
        let replacement = replacement_from_vim(&source);
        self.vim.memory.previous_replacement = source;
        let Some(Substituted {
            range,
            text,
            first: (first_line, original),
            last,
            added,
            substitutions,
            changed_lines,
            ..
        }) = substitute_lines(
            self.view.text,
            command.lines.clone(),
            query,
            &replacement,
            command.occurrences,
        )
        else {
            self.notify(Notice::PatternNotFound(command.pattern.clone()));
            return;
        };
        self.vim.mode = Mode::Normal;
        self.remove_cursor_moves();
        // Neovim は最初に置き換える行だけを、変える前に覚える（覚えるときのカーソルは行頭）
        self.save_line_as(first_line, original, 0);
        let since = self.out.len();
        // 元に戻す段が覚えるカーソルは、最初に置き換えた行の行頭（Neovim と同じ）
        self.change_from(range.start);
        // カーソルは最後に置き換えた行。置き換えで増えた改行の分だけ下へずれる
        self.replace_and_move(range, text, |after| after.first_non_blank(last + added));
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
        self.substitute(&command, VimSearchReading::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::{CaseSensitivity, PatternKind};
    use crate::text::StringText;
    use crate::text::history::{SavedLines, TextPatch};
    use proptest::prelude::*;

    /// 範囲の行の全部を置き換える形（狭める前）の、置き換える範囲と入れる文字列
    fn whole_range(
        text: &StringText,
        lines: Range<usize>,
        query: &Pattern,
        replacement: &Replacement,
        occurrences: Occurrences,
    ) -> (Range<usize>, String) {
        let replaced: Vec<String> = lines
            .clone()
            .map(|line| {
                let content = text.line(line);
                substitute_line(query, &content, replacement, occurrences)
                    .map_or_else(|| content.into_owned(), |(result, _)| result)
            })
            .collect();
        let last = lines.end - 1;
        let range = text.line_start(lines.start)..text.line_start(last) + text.line(last).len();
        (range, replaced.join("\n"))
    }

    fn applied(text: &str, range: Range<usize>, new: &str) -> String {
        format!("{}{new}{}", &text[..range.start], &text[range.end..])
    }

    #[test]
    fn replaces_only_from_the_first_to_the_last_changed_line() {
        let text = StringText::new("b\na\nb\nab\nb\na\n".to_string());
        let query = Pattern::new("a", PatternKind::Regex, CaseSensitivity::Sensitive).unwrap();
        let found = substitute_lines(
            &text,
            0..5,
            &query,
            &replacement_from_vim("x"),
            Occurrences::All,
        )
        .unwrap();
        assert_eq!((found.range, found.text.as_str()), (2..8, "x\nb\nxb"));
        assert_eq!(found.first, (1, "a".to_string()));
        assert_eq!((found.last, found.substitutions), (3, 2));
    }

    /// 最初に置き換えた行の前が後の頭（行末に足した）なら、範囲の終わりの行まで置き換える
    #[test]
    fn appending_to_the_first_line_replaces_up_to_the_range_end() {
        let text = StringText::new("abc\nyz\nq".to_string());
        let query = Pattern::new("c$", PatternKind::Regex, CaseSensitivity::Sensitive).unwrap();
        let found = substitute_lines(
            &text,
            0..2,
            &query,
            &replacement_from_vim("c\\ry"),
            Occurrences::All,
        )
        .unwrap();
        assert_eq!((found.range, found.text.as_str()), (0..6, "abc\ny\nyz"));
    }

    proptest! {
        /// 置き換えた最初の行から最後の行までの置き換えは、範囲の行の全部の置き換えと、当てた結果も、元に戻す履歴の
        /// パッチも同じ
        #[test]
        fn narrowed_replace_gives_the_same_text_and_patch(
            lines in prop::collection::vec("[ab \t]{0,4}", 1..8),
            newline_at_end: bool,
            first in 0usize..8,
            count in 1usize..8,
            pattern in prop::sample::select(vec![
                "a", "b", "$", "^", "a*", "^\\s*", "b$", "ab", " ", "\\s", "^a", "a\\|b$",
            ]),
            replacement in prop::sample::select(vec![
                "", "a", "b", "&&", "\\r", "a\\rb", "x", " ", "\t", "&\\r", "\\r&",
            ]),
            all: bool,
        ) {
            let mut content = lines.join("\n");
            if newline_at_end {
                content.push('\n');
            }
            let text = StringText::new(content.clone());
            let first = first.min(text.line_count() - 1);
            let lines = first..(first + count).min(text.line_count());
            let query = Pattern::new(pattern, PatternKind::Regex, CaseSensitivity::Sensitive).unwrap();
            let replacement = replacement_from_vim(replacement);
            let occurrences = if all { Occurrences::All } else { Occurrences::First };
            let found = substitute_lines(&text, lines.clone(), &query, &replacement, occurrences);
            let (whole, new) = whole_range(&text, lines, &query, &replacement, occurrences);
            let Some(found) = found else {
                prop_assert_eq!(&new, &content[whole]);
                return Ok(());
            };
            prop_assert_eq!(
                applied(&content, found.range.clone(), &found.text),
                applied(&content, whole.clone(), &new)
            );
            prop_assert_eq!(
                TextPatch::replacing(&text, found.range, &found.text, SavedLines::Changed),
                TextPatch::replacing(&text, whole, &new, SavedLines::Changed)
            );
        }
    }

    /// `:g` で一致した行ごとの `:s` は、パターンを組み立て直さない（`:g` のパターンと `:s` のパターンで 2 回。
    /// `:s` のパターンが空なら `:g` のものを使い回して 1 回）
    #[test]
    fn global_substitute_builds_each_pattern_once() {
        use crate::vim::harness::Harness;
        for (command, builds) in [("g/fox/s/quick/slow/", 2), ("g/quick/s//slow/", 1)] {
            let text = "the quick fox\n".repeat(50);
            let mut harness = Harness::new(&format!("|{text}"));
            harness.keys(":");
            harness.command_line(command);
            assert_eq!(harness.marked().matches("slow").count(), 50, "{command}");
            assert_eq!(harness.vim.memory.built_pattern.builds, builds, "{command}");
        }
    }

    proptest! {
        /// 使い回したパターンで置換・検索した結果は、毎回組み立てた結果と同じ（ignorecase・smartcase を変えても、
        /// `I` `i` で大文字小文字の扱いを決めても）
        #[test]
        fn reusing_built_patterns_gives_what_building_every_time_gives(
            commands in prop::collection::vec(
                prop::sample::select(vec![
                    ":s/a/x/", ":s/A/y/", ":s/a/z/I", ":s/a/w/i", ":%s/a/q/g", ":%s/b/B/g",
                    ":s//v/", ":&&", ":g/a/s/b/c/", ":g/B/s//d/", ":set ic", ":set noic",
                    ":set scs", ":set noscs", ":2", ":$", "/a", "/A", "n", "N",
                ]),
                1..12,
            ),
        ) {
            use crate::vim::harness::Harness;
            use crate::vim::state::BuiltPattern;
            let text = "aAbB\nAbab\nbaBA\nab\n";
            let mut reused = Harness::new(&format!("|{text}"));
            let mut fresh = Harness::new(&format!("|{text}"));
            for command in commands {
                fresh.vim.memory.built_pattern = BuiltPattern::default();
                for harness in [&mut reused, &mut fresh] {
                    harness.keys(command);
                    harness.keys("<CR>");
                }
                prop_assert_eq!(reused.marked(), fresh.marked(), "{}", command);
                prop_assert_eq!(&reused.messages, &fresh.messages, "{}", command);
            }
        }
    }

    /// `f` を `times` 回ずつ 5 組動かし、いちばん速かった組の 1 回の時間（ほかの仕事で遅れた組を除く）
    fn per_call(times: u32, mut f: impl FnMut()) -> std::time::Duration {
        (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                for _ in 0..times {
                    f();
                }
                start.elapsed() / times
            })
            .min()
            .unwrap_or_default()
    }

    /// `:s` 1 回の重さを段ごとに分ける。release で流す:
    /// `cargo test --release -p zz-core substitute_cost_by_stage -- --ignored --nocapture`
    #[test]
    #[ignore = "計測"]
    fn substitute_cost_by_stage() {
        use crate::vim::ex::{ExCommand, Lines};
        use crate::vim::harness::Harness;
        use crate::vim::input::Event;
        use crate::vim::state::CaseOptions;
        const TIMES: u32 = 2_000;
        let report = |name: &str, time: std::time::Duration| eprintln!("{name:<44} {time:>10.2?}");
        // 当たり続けるよう、2 つのコマンドを交互に打つ（quick と slow はどちらも小文字なので、既定では大文字小文字を
        // 区別しない）。同じパターンなら `:g` の中と同じく使い回せる。交互のパターンは毎回組み立てる
        let mut harness = Harness::new("|the quick brown fox\nthe end\n");
        for (name, commands) in [
            (":s（同じパターン・区別しない）", ["s/quick/quick/"; 2]),
            (":s（同じパターン・I で区別する）", ["s/quick/quick/I"; 2]),
            (
                ":s（交互のパターン・区別しない）",
                ["s/quick/slow/", "s/slow/quick/"],
            ),
            (":> と :<（比べる）", [">", "<"]),
        ] {
            let mut turn = 0;
            report(
                name,
                per_call(TIMES, || {
                    turn ^= 1;
                    harness.keys(":");
                    harness.handle(Event::CommandLineSubmitted(commands[turn].into()));
                }),
            );
        }
        let lines = Lines {
            current: 0,
            last: 1,
            marks: Vec::new(),
        };
        report(
            "Ex の行の解釈（ExCommand::parse）",
            per_call(TIMES, || {
                std::hint::black_box(ExCommand::parse("s/quick/slow/", &lines).ok());
            }),
        );
        let options = CaseOptions::default();
        report(
            "大文字小文字の判定（sensitivity）",
            per_call(TIMES, || {
                std::hint::black_box(options.sensitivity(std::hint::black_box("quick")));
            }),
        );
        for (name, case) in [
            (
                "パターンの組み立て（区別しない）",
                CaseSensitivity::Insensitive,
            ),
            ("パターンの組み立て（区別する）", CaseSensitivity::Sensitive),
        ] {
            report(
                name,
                per_call(TIMES, || {
                    std::hint::black_box(Pattern::new("quick", PatternKind::Regex, case).ok());
                }),
            );
        }
        for source in ["quick", "(?i)quick"] {
            report(
                &format!("regex::Regex::new({source:?})"),
                per_call(TIMES, || {
                    std::hint::black_box(regex::Regex::new(source).ok());
                }),
            );
        }
        let text = StringText::new("the quick brown fox\nthe end\n".to_string());
        let query =
            Pattern::new("quick", PatternKind::Regex, CaseSensitivity::Insensitive).unwrap();
        let replacement = replacement_from_vim("slow");
        report(
            "一致の探しと置き換えの組み立て（substitute_lines）",
            per_call(TIMES, || {
                std::hint::black_box(substitute_lines(
                    &text,
                    0..1,
                    &query,
                    &replacement,
                    Occurrences::First,
                ));
            }),
        );
        report(
            "パッチ（TextPatch::replacing）",
            per_call(TIMES, || {
                std::hint::black_box(TextPatch::replacing(
                    &text,
                    0..19,
                    "the slow brown fox",
                    SavedLines::Changed,
                ))
                .ok();
            }),
        );
    }
}
