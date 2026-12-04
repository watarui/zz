//! 外部コマンドの出力や読んだファイルを、テキストに行として当てる計算（`:r` と `:{範囲}!`）。
//!
//! 外部コマンドを動かす・ファイルを読むのは Shell。ここは受け取った文字列を、行の形を崩さずに
//! 差し込む・置き換えるための文字列に直す total function だけを置く。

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
    use proptest::prelude::*;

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
