//! コメント付きの JSON（JSONC）を、ふつうの JSON として読める形に直す。
//!
//! テーマファイルは人が書き換えるものなので、`//`・`/* */` のコメントと、最後の要素のあとのカンマを許す。
//! 解析器は持たず、JSON の解析器に渡す前の下ごしらえだけをする: コメントと余分なカンマを**同じ長さの空白**に
//! 置き換えるので、行と桁はずれない（解析器のエラーの位置が、元のファイルの位置のまま読める）。

/// 読んでいる場所の種類
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// 文字列でもコメントでもない
    Code,
    /// `"…"` の中
    String,
    /// `"…"` の中の `\` の直後
    Escape,
    /// `// …` の中（行末まで）
    LineComment,
    /// `/* … */` の中
    BlockComment,
}

/// コメントと、`}` `]` の直前のカンマを空白に置き換える。
///
/// total function: どんな文字列にも結果を返す（閉じていないコメントは最後まで空白になり、
/// JSON として正しいかどうかは、このあとの解析器が決める）。長さ（バイト数）と改行の位置は変わらない。
#[must_use]
pub fn to_json(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    blank_comments(&mut bytes);
    blank_trailing_commas(&mut bytes);
    // 置き換えるのはコメント（区切りは ASCII）の中身とカンマだけなので、UTF-8 のまま。
    // 万一崩れていたら元の文字列を返す（解析器が元のままの誤りを報告する）
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

fn blank_comments(bytes: &mut [u8]) {
    let mut state = State::Code;
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        let next = bytes.get(at + 1).copied();
        match state {
            State::Code => match (byte, next) {
                (b'"', _) => state = State::String,
                (b'/', Some(b'/')) => {
                    state = State::LineComment;
                    bytes[at] = b' ';
                }
                (b'/', Some(b'*')) => {
                    state = State::BlockComment;
                    bytes[at] = b' ';
                    bytes[at + 1] = b' ';
                    at += 1;
                }
                _ => {}
            },
            State::String => match byte {
                b'\\' => state = State::Escape,
                // JSON の文字列は改行をまたがない。閉じ忘れが後ろのコメントを飲み込まないよう、行末で打ち切る
                b'"' | b'\n' => state = State::Code,
                _ => {}
            },
            State::Escape => state = State::String,
            State::LineComment => {
                if byte == b'\n' {
                    state = State::Code;
                } else {
                    bytes[at] = b' ';
                }
            }
            State::BlockComment => {
                if byte == b'*' && next == Some(b'/') {
                    state = State::Code;
                    bytes[at] = b' ';
                    bytes[at + 1] = b' ';
                    at += 1;
                } else if byte != b'\n' {
                    bytes[at] = b' ';
                }
            }
        }
        at += 1;
    }
}

/// コメントを消したあとの JSON で、`}` `]` の直前（空白をはさんでもよい）のカンマを空白にする
fn blank_trailing_commas(bytes: &mut [u8]) {
    let mut state = State::Code;
    // まだ次の値が来ていないカンマの位置（続けて書かれたものはまとめて消す。何度直しても同じ結果になるように）
    let mut pending: Vec<usize> = Vec::new();
    for at in 0..bytes.len() {
        let byte = bytes[at];
        match state {
            State::String => match byte {
                b'\\' => state = State::Escape,
                b'"' | b'\n' => state = State::Code,
                _ => {}
            },
            State::Escape => state = State::String,
            _ => match byte {
                b',' => pending.push(at),
                b'}' | b']' => {
                    for comma in pending.drain(..) {
                        bytes[comma] = b' ';
                    }
                }
                b' ' | b'\t' | b'\n' | b'\r' => {}
                b'"' => {
                    pending.clear();
                    state = State::String;
                }
                _ => pending.clear(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn blanks_line_and_block_comments() {
        assert_eq!(to_json("{ // c\n\"a\": 1 }"), "{     \n\"a\": 1 }");
        assert_eq!(to_json("{ /* c */ \"a\": 1 }"), "{         \"a\": 1 }");
        assert_eq!(to_json("[1, /* a\nb */ 2]"), "[1,     \n     2]");
    }

    #[test]
    fn keeps_comment_markers_inside_strings() {
        let text = r#"{"url": "https://example.com/*x*/", "q": "a\"//b"}"#;
        assert_eq!(to_json(text), text);
    }

    #[test]
    fn blanks_trailing_commas_only() {
        assert_eq!(to_json("[1, 2,]"), "[1, 2 ]");
        assert_eq!(to_json("{\"a\": 1,\n}"), "{\"a\": 1 \n}");
        assert_eq!(to_json("{\"a\": [1,], // c\n}"), "{\"a\": [1 ]      \n}");
        // 文字列の中のカンマや、次の値があるカンマはそのまま
        assert_eq!(to_json(r#"[",]", 1]"#), r#"[",]", 1]"#);
    }

    #[test]
    fn unterminated_comment_is_blanked_to_the_end() {
        assert_eq!(to_json("1 /* あ"), format!("1 {}", " ".repeat(6)));
    }

    #[test]
    fn multibyte_text_outside_comments_is_kept() {
        assert_eq!(
            to_json("\"日本語\" // 説明"),
            format!("\"日本語\" {}", " ".repeat(9))
        );
    }

    #[test]
    fn comment_opener_is_not_its_own_closer() {
        // `/*/` はコメントを閉じない（`/*` の `*` を `*/` の頭として読まない）
        assert_eq!(to_json("/*/ 1 */2"), format!("{}2", " ".repeat(8)));
    }

    #[test]
    fn escaped_quote_does_not_end_a_string_before_a_trailing_comma() {
        assert_eq!(to_json(r#"["a\"",]"#), r#"["a\"" ]"#);
        assert_eq!(to_json(r#"["a\",]"]"#), r#"["a\",]"]"#);
        // `\\` は 1 文字で、その次の `"` で文字列が終わる
        assert_eq!(to_json(r#"["a\\",]"#), r#"["a\\" ]"#);
    }

    proptest! {
        /// 長さと改行の位置が変わらない（解析器のエラーの位置が元のファイルのまま読める）
        #[test]
        fn keeps_length_and_newlines(text in "[\\[\\]{}\",:/*\\\\ \na1あ]{0,60}") {
            let json = to_json(&text);
            prop_assert_eq!(json.len(), text.len());
            let newlines = |s: &str| s.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(at, _)| at).collect::<Vec<_>>();
            prop_assert_eq!(newlines(&json), newlines(&text));
        }

        /// 冪等: 直したものをもう一度直しても変わらない
        #[test]
        fn is_idempotent(text in "[\\[\\]{}\",:/*\\\\ \na1]{0,60}") {
            let once = to_json(&text);
            prop_assert_eq!(to_json(&once), once);
        }

        /// コメントも余分なカンマもなければ、何も変えない
        #[test]
        fn leaves_plain_json_alone(text in "[\\[\\]{}\":a1 \n]{0,60}") {
            prop_assert_eq!(to_json(&text), text);
        }
    }
}
