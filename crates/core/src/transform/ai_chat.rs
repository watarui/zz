//! AI とのチャット: タブのテキストの全体を会話として渡す指示文と、返事を末尾に足す文字列。
//!
//! チャットはふつうのテキスト（Markdown）で、会話の状態を別に持たない。送るたびにテキストの全体を渡すので、
//! 過去の発言を書き直して送り直せる。どれも純粋関数。プロセスを動かすのは画面側（Imperative Shell）の仕事。
//!
//! 見出し（`## You` / `## AI`）は読む人と AI のための目印で、厳密な構造ではない。発言や返事の中に同じ行が
//! 出てきても区別しない（エスケープもしない）。AI には全体をそのまま渡し、どう読むかは任せる。

use crate::text::TextSource;

/// 利用者の発言の見出し（返事のあとに、次の入力用として足す）
pub const USER_HEADING: &str = "## You";

/// AI の発言の見出し（返事の前に足す）
pub const AI_HEADING: &str = "## AI";

/// 新しいチャットのタブの中身（利用者の発言の見出しと、書き始める行）
#[must_use]
pub fn new_chat() -> String {
    format!("{USER_HEADING}\n\n")
}

/// `offset` が、利用者が次の発言を書き始める行か: テキストが利用者の見出しと空行で終わるときの末尾
/// （[`new_chat`] と、返事を足したあとの形）。改行で終わるテキストの後ろの空の行だが、チャットではここが書く所
#[must_use]
pub fn is_next_turn_start<T: TextSource + ?Sized>(text: &T, offset: usize) -> bool {
    let Some(heading) = text.line_count().checked_sub(3) else {
        return false;
    };
    offset == text.len()
        && text.line(heading) == USER_HEADING
        && text.line(heading + 1).is_empty()
        && text.line(heading + 2).is_empty()
}

/// 利用者の発言がまだない会話か: 空白でない最後の行が利用者の見出し（[`new_chat`] と、返事を足したあとの形）。
/// 送っても答えるものがない
#[must_use]
pub fn awaits_the_next_turn(text: &str) -> bool {
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| line.trim_end() == USER_HEADING)
}

/// 標準入力に渡す文章: 短い前置きと、会話の全体
#[must_use]
pub(crate) fn prompt(conversation: &str) -> String {
    [
        "あなたはテキストエディタに組み込まれたアシスタントです。<conversation> は、ユーザーがエディタで書いているあなたとの会話の記録（Markdown）です。",
        &format!(
            "「{USER_HEADING}」の見出しの下がユーザーの発言、「{AI_HEADING}」の見出しの下があなたのこれまでの返事です。見出しがなければ、全体をユーザーの発言として読んでください。"
        ),
        "最後のユーザーの発言に答えてください。返事の本文だけを Markdown で出力し、見出し（「## AI」など）や前置きは付けないでください。言語はユーザーの発言に合わせてください。",
        "",
        "<conversation>",
        conversation,
        "</conversation>",
    ]
    .join("\n")
}

/// 返事を足すために、`text` の末尾に書き足す文字列。返事が空なら `None`。
///
/// 足すのは「空行・AI の見出し・返事・空行・利用者の見出し・書き始める行」。`text` は変えない
/// （足したあとのテキストは、必ず `text` で始まる）ので、待っている間に利用者が編集していても壊さない
#[must_use]
pub(crate) fn reply_suffix(text: &str, output: &str) -> Option<String> {
    let reply = reply_body(output);
    if reply.is_empty() {
        return None;
    }
    // 見出しの前を空行にする（もう空行で終わっていれば足さない。空のテキストなら先頭から書く）
    let gap = if text.is_empty() || text.ends_with("\n\n") {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    Some(format!(
        "{gap}{AI_HEADING}\n\n{reply}\n\n{USER_HEADING}\n\n"
    ))
}

/// 返事の本文（前後の空行を除く。頼んでいないのに AI の見出しから始めていたら、それも除く）。
/// 行の中の字下げは残す（字下げのコードブロックから始まる返事を壊さない）
fn reply_body(output: &str) -> &str {
    let reply = trim_blank_lines(output);
    match reply.trim_start().strip_prefix(AI_HEADING) {
        Some(rest) if rest.is_empty() || rest.starts_with('\n') => trim_blank_lines(rest),
        _ => reply,
    }
}

/// 前後の空行（空白だけの行）を除く。最初の行の字下げは残し、最後の行の後ろの空白は除く
fn trim_blank_lines(text: &str) -> &str {
    let text = text.trim_end();
    // 最初の空白でない字のある行の頭から
    let blank = text.len() - text.trim_start().len();
    let start = text
        .get(..blank)
        .and_then(|leading| leading.rfind('\n'))
        .map_or(0, |newline| newline + 1);
    text.get(start..).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Buffer;
    use proptest::prelude::*;

    #[test]
    fn prompt_wraps_the_whole_conversation() {
        let prompt = prompt("## You\n\nhello\n");
        assert!(prompt.contains("<conversation>\n## You\n\nhello\n\n</conversation>"));
        assert!(prompt.contains("最後のユーザーの発言に答えてください"));
    }

    #[test]
    fn reply_is_appended_under_a_heading_followed_by_the_next_turn() {
        assert_eq!(
            reply_suffix("## You\n\nhello\n", "hi!\n").as_deref(),
            Some("\n## AI\n\nhi!\n\n## You\n\n")
        );
    }

    #[test]
    fn gap_before_the_heading_is_one_blank_line() {
        let suffix = |text| reply_suffix(text, "r").unwrap_or_default();
        assert!(suffix("").starts_with("## AI"));
        assert!(suffix("q").starts_with("\n\n## AI"));
        assert!(suffix("q\n").starts_with("\n## AI"));
        assert!(suffix("q\n\n").starts_with("## AI"));
        assert!(suffix("q\n\n\n").starts_with("## AI"));
    }

    #[test]
    fn empty_reply_is_not_appended() {
        assert_eq!(reply_suffix("q\n", ""), None);
        assert_eq!(reply_suffix("q\n", " \n\n"), None);
        assert_eq!(reply_suffix("q\n", "## AI\n\n"), None);
    }

    #[test]
    fn heading_written_by_the_ai_is_dropped() {
        assert_eq!(reply_body("## AI\n\nhi\n"), "hi");
        assert_eq!(reply_body("## AI"), "");
        // 見出しに似ているだけの本文は残す
        assert_eq!(reply_body("## AI tools\n\nhi"), "## AI tools\n\nhi");
    }

    /// 落とすのは前後の空行だけ。1 行目の字下げ（字下げのコードブロックなど）は残す
    #[test]
    fn indentation_of_the_first_line_is_kept() {
        assert_eq!(
            reply_body("\n  \n    code\n    more\n\n"),
            "    code\n    more"
        );
        assert_eq!(reply_body("    code"), "    code");
        assert_eq!(reply_body("## AI\n\n    code\n"), "    code");
        assert_eq!(
            reply_suffix("q\n", "    code\n").as_deref(),
            Some("\n## AI\n\n    code\n\n## You\n\n")
        );
    }

    #[test]
    fn new_chat_starts_with_the_user_heading() {
        assert_eq!(new_chat(), "## You\n\n");
    }

    /// 次の発言を書き始める行は、利用者の見出しと空行のあとの末尾だけ
    #[test]
    fn the_next_turn_starts_after_the_user_heading_and_a_blank_line() {
        let chat = new_chat();
        assert!(is_next_turn_start(&Buffer::new(chat.as_str()), chat.len()));
        for (text, offset, expected) in [
            ("q\n\n## AI\n\nr\n\n## You\n\n", 21, true),
            // 末尾でない（見出しの下の空行・見出しの行）
            ("## You\n\n", 7, false),
            ("## You\n\n", 0, false),
            // 空行がない・空行が多い・見出しが行の頭にない・ほかの見出し
            ("## You\n", 7, false),
            ("## You\n\n\n", 9, false),
            ("q ## You\n\n", 10, false),
            ("## AI\n\n", 7, false),
            // ふつうのテキスト
            ("a\nb\n", 4, false),
            ("", 0, false),
        ] {
            assert_eq!(
                is_next_turn_start(&Buffer::new(text), offset),
                expected,
                "{text:?} {offset}"
            );
        }
    }

    /// 利用者の発言がまだないのは、空白でない最後の行が利用者の見出しのときだけ
    #[test]
    fn the_next_turn_is_awaited_only_under_a_last_user_heading() {
        for (text, expected) in [
            ("## You\n\n", true),
            ("q\n\n## AI\n\nr\n\n## You\n\n", true),
            ("q\n\n## AI\n\nr\n\n## You \n \n\n", true),
            ("## You\n\nq", false),
            ("q\n\n## AI\n\nr\n\n", false),
            // 行の頭にない見出しは見出しでない
            ("q ## You\n", false),
            ("", false),
        ] {
            assert_eq!(awaits_the_next_turn(text), expected, "{text:?}");
        }
    }

    proptest! {
        /// 返事を足したあとのテキストは、足す前のテキストで始まり、次の入力の行で終わる。
        /// 返事の本文はそのまま入り、見出しの前は空行になる
        #[test]
        fn appending_a_reply_keeps_the_text_as_a_prefix(
            text in "[a-zあ#\n ]{0,40}",
            output in "[a-zあ#\n ]{0,40}",
        ) {
            let Some(suffix) = reply_suffix(&text, &output) else {
                prop_assert!(reply_body(&output).is_empty());
                return Ok(());
            };
            let after = format!("{text}{suffix}");
            prop_assert!(after.starts_with(&text));
            prop_assert!(after.ends_with("\n\n## You\n\n"));
            prop_assert!(is_next_turn_start(&Buffer::new(after.as_str()), after.len()));
            let heading = format!("## AI\n\n{}\n\n## You\n\n", reply_body(&output));
            prop_assert!(after.ends_with(&heading));
            let before_heading = &after[..after.len() - heading.len()];
            prop_assert!(before_heading.is_empty() || before_heading.ends_with("\n\n"));
        }
    }
}
