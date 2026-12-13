//! コメントの付け外し（`gc{motion}` `gcc`、Visual の `gc`、オペレータのあとの `gc`）。Neovim の
//! `runtime/lua/vim/_comment.lua` と同じ動き（`'commentstring'` は、言語の行のコメントの記号 `m` から `m %s` とする）:
//!
//! - 範囲の空白だけでない行がすべてコメント（空白のあとに `m`）なら外す。`m ` を先に、なければ `m` を外し、残りが
//!   空白だけなら前の字下げも消す（残りの空白は残す）
//! - そうでなければ付ける。空白だけでない行のいちばん短い字下げ（タブも空白もそのままの文字列）の後ろに `m ` を
//!   入れ、空白だけの行は `字下げ m` にする。空白だけの行しかなければ何も変えない
//! - カーソルは範囲の始まり（オペレータの始まり）の行と列。変えたあとの行で文字の途中なら文字の頭へ
//! - 当てる行は、Neovim の `'[` `']` の行（排他的なモーションの終わりは 1 文字戻す）。`'[` が `']` より後ろなら
//!   何もしない（行頭での `gc0`、字下げの中から前の行の頭へ戻る `gcB`）
//! - オペレータのあとの `gc`（`dgc` `gcgc`）は、カーソルの行を含むコメントの行のかたまりを行単位で選ぶ。カーソルの
//!   行がコメントでなければ、カーソルの位置の空の範囲に当てる（`dgc` は何も消さず、`cgc` はそこから入力する）
//!
//! 行のコメントの記号のない言語（Markdown・HTML・CSS・JSON・プレーンテキスト…）では知らせて何もしない
//! （Neovim は囲むコメント `<!-- %s -->` も扱う。zz は行のコメントだけ）

use unicode_segmentation::UnicodeSegmentation;

use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::effect::{Notice, VimEffect};
use crate::vim::state::{Mode, Operator, Visual, VisualKind};

use super::Step;
use super::format::FormatCursor;
use super::motion::MotionKind;

/// Lua の `%s`（空白・タブ・改行・垂直タブ・改ページ・復帰）。どれも 1 バイト
const fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

/// 行頭の空白
fn indent_of(line: &str) -> &str {
    let rest = line.trim_start_matches(is_space);
    line.get(..line.len() - rest.len()).unwrap_or_default()
}

fn is_blank(line: &str) -> bool {
    line.chars().all(is_space)
}

/// コメントの行か（空白のあとに記号 `mark`。Neovim の `make_comment_check`）
pub(super) fn is_comment(line: &str, mark: &str) -> bool {
    line.trim_start_matches(is_space).starts_with(mark)
}

/// `lines` のコメントを付け外しした行（モジュールの説明。Neovim の `toggle_lines`）
pub(super) fn toggle(lines: &[String], mark: &str) -> Vec<String> {
    // 空白だけでない行のいちばん短い字下げ（同じ長さなら先の行のもの）と、それらがすべてコメントか
    let mut indent: Option<&str> = None;
    let mut commented = true;
    for line in lines.iter().filter(|line| !is_blank(line)) {
        let own = indent_of(line);
        if indent.is_none_or(|shortest| own.len() < shortest.len()) {
            indent = Some(own);
        }
        commented &= is_comment(line, mark);
    }
    if commented {
        return lines.iter().map(|line| uncomment(line, mark)).collect();
    }
    let indent = indent.unwrap_or_default();
    lines
        .iter()
        .map(|line| {
            if is_blank(line) {
                format!("{indent}{mark}")
            } else {
                // どの行も、字下げの長さ（バイト数）までは空白
                let rest = line.get(indent.len()..).unwrap_or(line);
                format!("{indent}{mark} {rest}")
            }
        })
        .collect()
}

/// コメントを外した行（Neovim の `make_uncomment_function`）。コメントでなければそのまま
fn uncomment(line: &str, mark: &str) -> String {
    let indent = indent_of(line);
    let rest = line.get(indent.len()..).unwrap_or(line);
    let spaced = format!("{mark} ");
    let Some(body) = rest
        .strip_prefix(spaced.as_str())
        .or_else(|| rest.strip_prefix(mark))
    else {
        return line.to_string();
    };
    if is_blank(body) {
        body.to_string()
    } else {
        format!("{indent}{body}")
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `gc{motion}`: `lower`〜`upper` の範囲の行（Neovim の `'[` `']` の行。モジュールの説明）のコメントを付け外し
    /// する。`lines` は始まりの行と終わりの行、`end_adjusted` は排他的なモーションの終わりを前の行へ縮めたか
    /// （Neovim の `end_adjusted`。終わりの行は縮めたあと）、`visual` は Visual モードの選択に当てるか
    pub(super) fn comment_range(
        &mut self,
        (lower, upper): (usize, usize),
        kind: MotionKind,
        (first_line, mut last_line): (usize, usize),
        end_adjusted: bool,
        visual: bool,
    ) {
        // 空の排他的な範囲（行頭での `gc0`）は何もしない。ただしテキストの先頭では 1 行目に当てる（Neovim の
        // `'[` `']` は、排他的な範囲の終わりを 1 文字戻せないときだけ空にならない）
        if kind == MotionKind::Exclusive && lower == upper && lower > 0 {
            return;
        }
        if end_adjusted {
            let line_start = self.text.line_range(last_line).start;
            match kind {
                // 字下げの中から始まり、前の行へ縮めて行単位になった範囲の `']` は、縮めた行の行頭のまま。
                // 始まりと同じ行で、始まりが行頭でなければ `'[` が後ろなので何もしない（`gcB`。カーソルは
                // 範囲の始まりへ。Neovim はオペレータを当てる前に動かす）
                MotionKind::Linewise if last_line == first_line && lower > line_start => {
                    self.move_cursor(lower);
                    return;
                }
                // 縮めた行が空なら、`']` はそこから 1 文字戻って前の行に入る（`gc2w` で空の行を越えた）
                MotionKind::Exclusive if upper == line_start => last_line -= 1,
                _ => {}
            }
        }
        self.save_line_for_operator(Operator::Comment, kind, (lower, upper), last_line, visual);
        // 範囲の始まりは Normal モードで置ける位置（`k` `gg` で短い行へ移ったら、行末でなく最後の文字。
        // Neovim の `'[`）
        let start = self.text.clamp_normal(lower);
        self.toggle_comments(first_line, last_line, start);
    }

    /// `first`〜`last` 行のコメントを付け外しして、カーソルを `start`（範囲の始まり）の行と列へ置く
    /// （モジュールの説明）。行のコメントの記号のない言語では知らせて何もしない
    pub(super) fn toggle_comments(&mut self, first: usize, last: usize, start: usize) {
        self.vim.mode = Mode::Normal;
        let Some(mark) = self.vim.settings.line_comment.clone() else {
            self.notify(Notice::NoLineComment);
            return;
        };
        let lines: Vec<String> = (first..=last)
            .map(|line| self.text.line_text(line))
            .collect();
        let toggled = toggle(&lines, &mark).join("\n");
        let range = self.text.line_range(first).start..self.text.line_range(last).end;
        // Visual モードで短い行へ `k` で上がった動く側の端なら、`start` は改行の位置（Neovim の Visual のカーソルは
        // 行末の後ろに乗り、付け外ししたあともその列に置く）
        let line = self.text.line(start);
        let column = start - self.text.line_range(line).start;
        self.replace_changed_and_move(range, toggled, SavedLines::Changed, |after| {
            let content = after.line_text(line);
            let head = content
                .grapheme_indices(true)
                .map(|(at, _)| at)
                .take_while(|&at| at <= column)
                .last()
                .unwrap_or_default();
            after.clamp_normal(after.line_range(line).start + head)
        });
    }

    /// Visual の `gc`: 選んだ行のコメントを付け外しする（矩形でも行に当てる）。カーソルは選択の始まり（行単位なら
    /// 起点の行の行頭とカーソルの前の方、矩形なら左上の角。Neovim の `g@`）。上へ選んで、動く側の端が短い行の
    /// 改行の位置にあれば、付け外ししたあとの行のその列（Neovim と同じ）
    pub(super) fn comment_selection(&mut self, visual: Visual) {
        self.clear_pending();
        self.vim.memory.desired_column = None;
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.operated = true;
        }
        let start = match visual.kind {
            VisualKind::Block => self
                .block_ranges(visual)
                .first()
                .map_or(visual.lower(), |range| range.start),
            VisualKind::Char | VisualKind::Line => self.visual_start(visual),
        };
        self.save_line_for_visual(visual);
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        self.toggle_comments(first, last, start);
    }

    /// オペレータのあとの `Ctrl-V` で矩形にした `gc{motion}`（`gc Ctrl-V j`）: 動く前と動いた先を角にした矩形の
    /// どの行にも当てる（1 行の中の 1 文字だけの矩形でも）
    pub(super) fn comment_block(&mut self, from: usize, to: usize, kind: MotionKind) {
        let (to, _) = self.forced(to, kind, VisualKind::Char);
        let visual = Visual {
            kind: VisualKind::Block,
            anchor: from,
            head: to,
        };
        self.comment_selection(visual);
    }

    /// オペレータのあとの `gc`: カーソルの行を含むコメントの行のかたまりを行単位で選んで、オペレータを当てる
    /// （`G` で行を移るのと同じく、選択の両端は保っていた列）。カーソルの行がコメントでなければ、カーソルの位置の
    /// 空の範囲に当てる（モジュールの説明。Neovim の `textobject`。`{from}GV{to}G` を打つ）。回数は使わない
    pub(super) fn comment_object(&mut self, operator: Operator) {
        self.vim.pending.count = None;
        let Some(mark) = self.vim.settings.line_comment.clone() else {
            self.clear_pending();
            self.notify(Notice::NoLineComment);
            return;
        };
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let comment = |line: usize| is_comment(&self.text.line_text(line), &mark);
        if !comment(line) {
            self.apply_operator(operator, cursor, cursor, MotionKind::Exclusive, false);
            return;
        }
        let mut first = line;
        while first > 0 && comment(first - 1) {
            first -= 1;
        }
        let mut last = line;
        while last < self.text.last_line() && comment(last + 1) {
            last += 1;
        }
        let column = self.kept_column(cursor);
        let tab_width = self.tab_width();
        let anchor = self.text.display_offset(first, column, tab_width);
        let head = self.text.display_offset(last, column, tab_width);
        self.vim.memory.desired_column = Some(column);
        self.clear_pending();
        // `gw` はオペレータを打った所へカーソルを戻す（Neovim の `cursor_start`。Visual の `gw` の動く側の端ではない）
        if operator == Operator::FormatKeepCursor {
            self.force = None;
            self.vim.memory.desired_column = None;
            if let Some(recording) = &mut self.vim.memory.recording {
                recording.operated = true;
            }
            if first == last {
                self.save_line_at(cursor);
            }
            self.format_lines(first, last, FormatCursor::Keep(cursor));
            return;
        }
        // オペレータのあとの `Ctrl-V` なら、両端を角にした矩形（`v` `V` は行単位のまま。Neovim と同じ）
        let kind = if self.force.take() == Some(VisualKind::Block) {
            VisualKind::Block
        } else {
            VisualKind::Line
        };
        let visual = Visual { kind, anchor, head };
        self.vim.mode = Mode::Visual(visual);
        // 元に戻す段が覚えるカーソルも、Visual モードで選んで当てたときと同じ（行単位なら最初の行の行頭）
        let from = self.visual_change_from(visual);
        self.apply_visual_operator(operator);
        if !self
            .out
            .iter()
            .any(|effect| matches!(effect, VimEffect::CursorBeforeChange(_)))
        {
            self.change_from_before_edits(from);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn toggled(lines: &[&str], mark: &str) -> Vec<String> {
        let lines: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
        toggle(&lines, mark)
    }

    /// 期待値は Neovim 0.13.0（`commentstring=//\ %s` などの `gc`）で確かめた
    #[test]
    fn toggles_like_neovim() {
        let cases: &[(&[&str], &str, &[&str])] = &[
            (
                &["  abc d", "    ef", "", "  gh"],
                "//",
                &["  // abc d", "  //   ef", "  //", "  // gh"],
            ),
            (&["  // abc d", "  // ef"], "//", &["  abc d", "  ef"]),
            (&["  //abc d", "  // ef"], "//", &["  abc d", "  ef"]),
            (&["  // abc d", "  ef"], "//", &["  // // abc d", "  // ef"]),
            (&["//", "ab"], "//", &["// //", "// ab"]),
            (&["// "], "//", &[""]),
            (&["\tabc", "    de"], "//", &["\t// abc", "\t//    de"]),
            (&["    abc", "\tde"], "//", &["\t//    abc", "\t// de"]),
            (&["abc", "   ", "de"], "//", &["// abc", "//", "// de"]),
            (&["//   "], "//", &["  "]),
            (&["  //   "], "//", &["  "]),
            (&["//abc//"], "//", &["abc//"]),
            (&["#abc", "#de"], "#", &["abc", "de"]),
            (&["--abc", "-- de"], "--", &["abc", "de"]),
            (&["abc"], "--", &["-- abc"]),
            (&["  ", ""], "//", &["  ", ""]),
        ];
        for &(lines, mark, expected) in cases {
            assert_eq!(toggled(lines, mark), expected, "{lines:?} {mark}");
        }
    }

    proptest! {
        /// 付けてから外すと元に戻る（空白だけの行は空になることがあるので除く。外したあとの行頭に記号がない
        /// 行だけ。字下げは空白だけ: いちばん短い字下げの文字列をどの行にも写すので、同じ長さのタブと空白は
        /// 区別しなくなる。Neovim と同じ）
        #[test]
        fn commenting_then_uncommenting_gives_the_lines_back(
            lines in prop::collection::vec(" {0,3}[a-z/ ]{1,6}", 1..5),
        ) {
            prop_assume!(lines.iter().all(|line| !is_blank(line) && !is_comment(line, "//")));
            let commented = toggle(&lines, "//");
            prop_assert!(commented.iter().all(|line| is_comment(line, "//")));
            prop_assert_eq!(toggle(&commented, "//"), lines);
        }
    }
}
