//! 外部コマンドの出力や読んだファイルを、テキストに行として当てる計算（`:r` `:{範囲}!` `:!`）。
//!
//! 外部コマンドを動かす・ファイルを読むのは Shell。ここは受け取った文字列を、行の形を崩さずに
//! 差し込む・置き換えるための文字列に直す・待っている間に変わったテキストにまだ当てられるかを決める・
//! ステータスバーに出す 1 行にする、の total function だけを置く。

use std::ops::Range;

use crate::i18n::Message;
use crate::text::{TextSource, first_difference, line_end};

/// `:!` の出力をステータスバーに出すときの長さの上限（文字）
pub(crate) const OUTPUT_PREVIEW: usize = 200;

/// 外部コマンドの出力・読んだファイルを待っている間にテキストが変わって、当てなかったときの知らせ（英語）
pub const TEXT_CHANGED_WHILE_WAITING: &str =
    "The text changed while waiting, so the result was not applied";

/// `:r` で差し込むもの: 差し込む文字列と、差し込んだあとのカーソルの位置
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insertion {
    pub text: String,
    /// 差し込んだ最初の行の先頭（Vim と同じ）
    pub cursor: usize,
}

/// `content`（ファイルの中身・コマンドの出力）を、`at` に行として差し込む形にする。
///
/// 末尾の改行 1 つは行の区切りとみなして落とし、`newline_before` なら前に、そうでなければ後ろに改行を足す
/// （行の先頭に差し込むときは後ろ、最後の行の後ろに差し込むときは前）。
#[must_use]
pub fn inserted_lines(content: &str, at: usize, newline_before: bool) -> Insertion {
    let body = content.strip_suffix('\n').unwrap_or(content);
    if newline_before {
        Insertion {
            text: format!("\n{body}"),
            cursor: at + 1,
        }
    } else {
        Insertion {
            text: format!("{body}\n"),
            cursor: at,
        }
    }
}

/// `:r !` の出力を、待っている間に変わったテキスト（`now`）の `at` に、まだ行として差し込めるか
/// （`before` はコマンドを動かしたときのテキスト）。
///
/// 差し込む位置より前が変わっていなければ、`at` は同じ行の境目を指したまま。最後の行（改行で終わらない）の
/// 後ろに差し込むとき（`newline_before`）は、その行の後ろに文字が足されていないことも要る（行の途中に入れない）
#[must_use]
pub fn still_insertable<A, B>(before: &A, now: &B, at: usize, newline_before: bool) -> bool
where
    A: TextSource + ?Sized,
    B: TextSource + ?Sized,
{
    let unchanged_before = first_difference(before, now).is_none_or(|changed| changed >= at);
    let at_line_end = !newline_before || line_end(now, now.line_of(at)) == at;
    unchanged_before && at_line_end
}

/// 外部コマンドの出力を、ステータスバーに出す 1 行にする（改行は ⏎ にし、`OUTPUT_PREVIEW` 文字より長ければ
/// 切って … を付ける）。空白しかなければ `None`（Shell が「出力なし」と出す）
#[must_use]
pub fn output_preview(output: &str) -> Option<String> {
    let flat = output.trim_end().replace('\n', " ⏎ ");
    if flat.is_empty() {
        return None;
    }
    if flat.chars().count() > OUTPUT_PREVIEW {
        let mut short: String = flat.chars().take(OUTPUT_PREVIEW).collect();
        short.push('…');
        Some(short)
    } else {
        Some(flat)
    }
}

/// `:!` の出力をステータスバーに出す知らせ（[`output_preview`]。空白しかなければ「出力なし」）
#[must_use]
pub fn output_notice(output: &str) -> Message {
    output_preview(output).map_or_else(
        || Message::new("(no output)"),
        |preview| crate::message!("{}", preview),
    )
}

/// `range` を長さ `inserted` の文字列に置き換えたあとの、`offset` の所（範囲の後ろならずらし、範囲の中なら範囲の頭）
#[must_use]
pub fn moved_through(offset: usize, range: &Range<usize>, inserted: usize) -> usize {
    if offset >= range.end {
        offset - range.len() + inserted
    } else {
        offset.min(range.start)
    }
}

/// `:{範囲}!` の出力を、置き換える範囲の末尾に合わせる。
///
/// 範囲が改行で終わっていた（`had_newline`）なら、空でない出力の末尾に改行を補う。
/// 終わっていなかった（ファイルの最後の行で改行がない）なら、出力の末尾の改行を 1 つ落とす
#[must_use]
pub fn fit_filter_output(output: String, had_newline: bool) -> String {
    if had_newline {
        if output.is_empty() || output.ends_with('\n') {
            output
        } else {
            output + "\n"
        }
    } else {
        match output.strip_suffix('\n') {
            Some(stripped) => stripped.to_string(),
            None => output,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;
    use proptest::prelude::*;

    #[test]
    fn output_preview_puts_the_lines_on_one_line() {
        assert_eq!(
            output_preview("a.txt\nb.txt\n").as_deref(),
            Some("a.txt ⏎ b.txt")
        );
    }

    #[test]
    fn output_preview_cuts_long_output_with_an_ellipsis() {
        let preview = output_preview(&"あ".repeat(OUTPUT_PREVIEW + 1)).unwrap_or_default();
        assert_eq!(preview.chars().count(), OUTPUT_PREVIEW + 1);
        assert!(preview.ends_with('…'));
        let exact = "x".repeat(OUTPUT_PREVIEW);
        assert_eq!(output_preview(&exact), Some(exact));
    }

    /// `:!` の知らせは出力の 1 行。空白しかなければ「出力なし」
    #[test]
    fn output_notice_says_when_there_is_no_output() {
        assert_eq!(output_notice("a\nb\n").to_string(), "a ⏎ b");
        assert_eq!(output_notice(" \n").to_string(), "(no output)");
    }

    /// 置き換えた範囲の後ろの位置は長さの差だけずれ、範囲の中の位置は範囲の頭へ、前の位置は動かない
    #[test]
    fn moved_through_shifts_only_what_is_after_the_range() {
        assert_eq!(moved_through(10, &(4..6), 5), 13);
        assert_eq!(moved_through(6, &(4..6), 0), 4);
        assert_eq!(moved_through(5, &(4..6), 9), 4);
        assert_eq!(moved_through(2, &(4..6), 9), 2);
        assert_eq!(
            moved_through(4, &(4..4), 3),
            7,
            "差し込んだ所の位置は後ろへ"
        );
    }

    #[test]
    fn output_preview_of_blank_output_is_none() {
        assert_eq!(output_preview(""), None);
        assert_eq!(output_preview("\n\n"), None);
        assert_eq!(output_preview(" \n"), None);
    }

    /// `one\ntwo\n` の 2 行目の頭（4）に差し込むよう頼んだあとで変わったテキスト
    fn insertable_at_line_start(now: &str) -> bool {
        still_insertable(
            &StringText::new("one\ntwo\n"),
            &StringText::new(now),
            4,
            false,
        )
    }

    #[test]
    fn changes_after_the_insertion_point_keep_it() {
        assert!(insertable_at_line_start("one\ntwo\n"));
        assert!(insertable_at_line_start("one\nwo\n"));
        assert!(insertable_at_line_start("one\ntwo\nthree\n"));
        assert!(insertable_at_line_start("one\n"));
    }

    #[test]
    fn changes_before_the_insertion_point_lose_it() {
        assert!(!insertable_at_line_start("ne\ntwo\n"));
        assert!(!insertable_at_line_start("zero\none\ntwo\n"));
        // 行をつないだ（差し込む行の境目がなくなった）
        assert!(!insertable_at_line_start("one two\n"));
        assert!(!insertable_at_line_start(""));
    }

    #[test]
    fn inserting_after_the_last_line_needs_nothing_added_to_that_line() {
        let insertable =
            |now: &str| still_insertable(&StringText::new("one"), &StringText::new(now), 3, true);
        assert!(insertable("one"));
        // 改行と次の行を足しただけなら、その前（`one` の後ろ）に差し込める
        assert!(insertable("one\nmore"));
        assert!(!insertable("onex"));
        assert!(!insertable("on"));
    }

    #[test]
    fn lines_are_inserted_before_the_line_at_cursor() {
        let insertion = inserted_lines("a\nb\n", 4, false);
        assert_eq!(
            insertion,
            Insertion {
                text: "a\nb\n".to_string(),
                cursor: 4
            }
        );
    }

    #[test]
    fn lines_after_the_last_line_start_with_newline() {
        let insertion = inserted_lines("a\nb", 9, true);
        assert_eq!(
            insertion,
            Insertion {
                text: "\na\nb".to_string(),
                cursor: 10
            }
        );
    }

    #[test]
    fn empty_content_inserts_an_empty_line() {
        assert_eq!(inserted_lines("", 0, false).text, "\n");
        assert_eq!(inserted_lines("\n", 0, true).text, "\n");
    }

    #[test]
    fn filter_output_follows_the_range_end() {
        assert_eq!(fit_filter_output("x".to_string(), true), "x\n");
        assert_eq!(fit_filter_output("x\n".to_string(), true), "x\n");
        assert_eq!(fit_filter_output(String::new(), true), "");
        assert_eq!(fit_filter_output("x\n".to_string(), false), "x");
        assert_eq!(fit_filter_output("x".to_string(), false), "x");
        // 落とすのは 1 つだけ（空の行の出力は残す）
        assert_eq!(fit_filter_output("x\n\n".to_string(), false), "x\n");
    }

    proptest! {
        /// 末尾の改行 1 つは行の区切りなので、あってもなくても同じものを差し込む
        #[test]
        fn trailing_newline_of_content_does_not_matter(
            body in "([a-c\n]{0,11}[a-c])?",
            at in 0usize..100,
            newline_before: bool,
        ) {
            prop_assert_eq!(
                inserted_lines(&body, at, newline_before),
                inserted_lines(&format!("{body}\n"), at, newline_before)
            );
        }

        /// 差し込む文字列は、中身の行に改行を 1 つだけ足したもの
        #[test]
        fn insertion_adds_exactly_one_line_break(
            content in "[a-c\n]{0,12}",
            at in 0usize..100,
            newline_before: bool,
        ) {
            let body = content.strip_suffix('\n').unwrap_or(&content);
            let insertion = inserted_lines(&content, at, newline_before);
            prop_assert_eq!(insertion.text.len(), body.len() + 1);
            prop_assert_eq!(insertion.text.matches('\n').count(), body.matches('\n').count() + 1);
            prop_assert!(insertion.cursor == at || insertion.cursor == at + 1);
        }

        /// 改行で終わる範囲への出力は、空でなければ改行で終わり、もう一度合わせても変わらない
        #[test]
        fn output_for_range_ending_with_newline_ends_with_newline(output in "[a-c\n]{0,12}") {
            let fitted = fit_filter_output(output.clone(), true);
            prop_assert!(fitted.is_empty() || fitted.ends_with('\n'));
            prop_assert!(fitted.starts_with(&output));
            prop_assert_eq!(fit_filter_output(fitted.clone(), true), fitted);
        }

        /// 出力の 1 行は改行を含まず、長さの上限（と …）に収まる
        #[test]
        fn output_preview_is_one_short_line(output in "[a あ\n]{0,300}") {
            if let Some(preview) = output_preview(&output) {
                prop_assert!(!preview.contains('\n'));
                prop_assert!(preview.chars().count() <= OUTPUT_PREVIEW + 1);
            } else {
                prop_assert!(output.trim_end().is_empty());
            }
        }

        /// テキストが変わらなければ、どの行の境目にも差し込める
        #[test]
        fn an_unchanged_text_stays_insertable_at_every_line_boundary(text in "[a\nあ]{0,12}") {
            let buffer = StringText::new(text.as_str());
            for line in 0..buffer.line_count() {
                let start = buffer.line_start(line);
                prop_assert!(still_insertable(&buffer, &buffer, start, false));
            }
            prop_assert!(still_insertable(&buffer, &buffer, text.len(), true));
        }

        /// 改行で終わらない範囲への出力は、改行を 1 つ戻せば元の出力になる
        #[test]
        fn output_for_range_without_newline_drops_one_newline(output in "[a-c\n]{0,12}") {
            let fitted = fit_filter_output(output.clone(), false);
            if output.ends_with('\n') {
                prop_assert_eq!(format!("{fitted}\n"), output);
            } else {
                prop_assert_eq!(fitted, output);
            }
        }
    }
}
