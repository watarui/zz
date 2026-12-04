//! `.env`（環境変数の定義）のハイライト。
//!
//! - `# …` はコメント。引用符のない値では、空白のあとの `#` 以降もコメント
//! - `export KEY=value` の `export` はキーワード、`KEY` はプロパティ、`=` は演算子
//! - 値は文字列。引用符のない値は行末まで（末尾の空白は除く）。`"…"` と `'…'` は複数行にまたがってよい
//! - `'…'` 以外の値の中の `${VAR}` `$VAR` は変数として別の色にする（文字列のトークンより後に置いて上書きする）
//!
//! 記号はどれも ASCII なので、バイト単位で見ても UTF-8 の文字の途中で切ることはない。

use std::ops::Range;

use super::token::{HighlightToken, TokenKind};

const NEWLINE: u8 = b'\n';
const CARRIAGE_RETURN: u8 = b'\r';
const HASH: u8 = b'#';
const EQUAL: u8 = b'=';
const DOLLAR: u8 = b'$';
const BACKSLASH: u8 = b'\\';
const DOUBLE_QUOTE: u8 = b'"';
const SINGLE_QUOTE: u8 = b'\'';
const EXPORT: &[u8] = b"export";

/// テキスト全体をトークンに分ける。範囲は UTF-8 のバイトオフセット。
#[must_use]
pub fn tokenize(text: &str) -> Vec<HighlightToken> {
    let mut scanner = Scanner {
        bytes: text.as_bytes(),
        position: 0,
        tokens: Vec::new(),
    };
    scanner.run();
    scanner.tokens
}

struct Scanner<'a> {
    bytes: &'a [u8],
    position: usize,
    tokens: Vec<HighlightToken>,
}

impl Scanner<'_> {
    fn at_line_end(&self) -> bool {
        self.bytes
            .get(self.position)
            .is_none_or(|&byte| byte == NEWLINE || byte == CARRIAGE_RETURN)
    }

    fn is_space(&self, index: usize) -> bool {
        matches!(self.bytes.get(index), Some(b' ' | b'\t'))
    }

    fn add(&mut self, range: Range<usize>, kind: TokenKind) {
        if !range.is_empty() {
            self.tokens.push(HighlightToken::new(range, kind));
        }
    }

    fn skip_spaces(&mut self) {
        while self.is_space(self.position) {
            self.position += 1;
        }
    }

    fn skip_to_next_line(&mut self) {
        while self.position < self.bytes.len() && self.bytes[self.position] != NEWLINE {
            self.position += 1;
        }
        if self.position < self.bytes.len() {
            self.position += 1;
        }
    }

    fn line_end(&self, start: usize) -> usize {
        let mut index = start;
        while index < self.bytes.len()
            && self.bytes[index] != NEWLINE
            && self.bytes[index] != CARRIAGE_RETURN
        {
            index += 1;
        }
        index
    }

    fn run(&mut self) {
        while self.position < self.bytes.len() {
            self.line();
            self.skip_to_next_line();
        }
    }

    fn line(&mut self) {
        self.skip_spaces();
        if self.at_line_end() {
            return;
        }
        if self.bytes[self.position] == HASH {
            let end = self.line_end(self.position);
            self.add(self.position..end, TokenKind::Comment);
            self.position = end;
            return;
        }
        // `export ` で始まるなら、その後ろがキー
        if self.bytes[self.position..].starts_with(EXPORT)
            && self.is_space(self.position + EXPORT.len())
        {
            self.add(
                self.position..self.position + EXPORT.len(),
                TokenKind::Keyword,
            );
            self.position += EXPORT.len();
            self.skip_spaces();
        }
        let key_start = self.position;
        while !self.at_line_end()
            && self.bytes[self.position] != EQUAL
            && !self.is_space(self.position)
        {
            self.position += 1;
        }
        self.add(key_start..self.position, TokenKind::Property);
        self.skip_spaces();
        if self.at_line_end() || self.bytes[self.position] != EQUAL {
            return;
        }
        self.add(self.position..self.position + 1, TokenKind::Operator);
        self.position += 1;
        self.skip_spaces();
        if self.at_line_end() {
            return;
        }
        self.value();
    }

    fn value(&mut self) {
        let start = self.position;
        let quote = self.bytes[self.position];
        if quote != DOUBLE_QUOTE && quote != SINGLE_QUOTE {
            self.unquoted_value();
            return;
        }
        self.position += 1;
        while self.position < self.bytes.len() && self.bytes[self.position] != quote {
            if quote == DOUBLE_QUOTE && self.bytes[self.position] == BACKSLASH {
                self.position += 1;
            }
            self.position += 1;
        }
        self.position = (self.position + 1).min(self.bytes.len());
        self.add(start..self.position, TokenKind::String);
        if quote == DOUBLE_QUOTE {
            self.variables(start..self.position);
        }
        // 閉じ引用符のあとのコメント
        let end = self.line_end(self.position);
        if let Some(hash) = (self.position..end).find(|&index| self.bytes[index] == HASH) {
            self.add(hash..end, TokenKind::Comment);
        }
        self.position = end;
    }

    fn unquoted_value(&mut self) {
        let start = self.position;
        let end = self.line_end(start);
        let mut value_end = end;
        let mut comment = None;
        if let Some(hash) = (start..end).find(|&index| {
            self.bytes[index] == HASH
                && index
                    .checked_sub(1)
                    .is_some_and(|before| self.is_space(before))
        }) {
            comment = Some(hash..end);
            value_end = hash;
        }
        while value_end > start && self.is_space(value_end - 1) {
            value_end -= 1;
        }
        self.add(start..value_end, TokenKind::String);
        self.variables(start..value_end);
        if let Some(comment) = comment {
            self.add(comment, TokenKind::Comment);
        }
        self.position = end;
    }

    /// `${VAR}` と `$VAR`（`\$` は除く）
    fn variables(&mut self, range: Range<usize>) {
        let mut index = range.start;
        while index < range.end {
            let current = index;
            index += 1;
            if self.bytes[current] == BACKSLASH {
                // 次の 1 バイトを読み飛ばす
                index += 1;
                continue;
            }
            if self.bytes[current] != DOLLAR || current + 1 >= range.end {
                continue;
            }
            if self.bytes[current + 1] == b'{' {
                let mut close = current + 2;
                while close < range.end && self.bytes[close] != b'}' {
                    close += 1;
                }
                if close < range.end {
                    self.add(current..close + 1, TokenKind::Type);
                    index = close + 1;
                }
            } else {
                let mut name_end = current + 1;
                while name_end < range.end
                    && is_name_byte(self.bytes[name_end], name_end == current + 1)
                {
                    name_end += 1;
                }
                if name_end > current + 1 {
                    self.add(current..name_end, TokenKind::Type);
                    index = name_end;
                }
            }
        }
    }
}

/// 変数名に使える文字（`A-Z` `a-z` `_`、2 文字目からは `0-9` も）
fn is_name_byte(byte: u8, first: bool) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || (!first && byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<(&str, TokenKind)> {
        tokenize(text)
            .into_iter()
            .map(|token| (&text[token.range], token.kind))
            .collect()
    }

    fn words(text: &str) -> Vec<&str> {
        tokens(text).into_iter().map(|(word, _)| word).collect()
    }

    #[test]
    fn empty() {
        assert_eq!(tokenize(""), []);
        assert_eq!(tokenize("\n\n"), []);
    }

    #[test]
    fn keys_values_and_comments() {
        use TokenKind::{Comment, Keyword, Operator, Property, String};
        let result = tokens(
            "# DB
DB_HOST=localhost
export PORT = 5432  # 本番は別
URL=https://x.example/?a=b&c=d#top",
        );
        assert_eq!(
            result.iter().map(|(word, _)| *word).collect::<Vec<_>>(),
            [
                "# DB",
                "DB_HOST",
                "=",
                "localhost",
                "export",
                "PORT",
                "=",
                "5432",
                "# 本番は別",
                "URL",
                "=",
                "https://x.example/?a=b&c=d#top",
            ]
        );
        assert_eq!(
            result.iter().map(|(_, kind)| *kind).collect::<Vec<_>>(),
            [
                Comment, Property, Operator, String, Keyword, Property, Operator, String, Comment,
                Property, Operator, String,
            ]
        );
    }

    #[test]
    fn quotes_and_variables() {
        let result = tokens(
            "A=\"hello ${USER} \\$HOME\" # c
B='no $EXPAND'
C=$HOME/bin:${PATH}",
        );
        assert_eq!(
            result.iter().map(|(word, _)| *word).collect::<Vec<_>>(),
            [
                "A",
                "=",
                "\"hello ${USER} \\$HOME\"",
                "${USER}",
                "# c",
                "B",
                "=",
                "'no $EXPAND'",
                "C",
                "=",
                "$HOME/bin:${PATH}",
                "$HOME",
                "${PATH}",
            ]
        );
        let kind_of = |word: &str| {
            result
                .iter()
                .find(|(token, _)| *token == word)
                .map(|(_, kind)| *kind)
        };
        assert_eq!(kind_of("${USER}"), Some(TokenKind::Type));
        assert_eq!(kind_of("$HOME"), Some(TokenKind::Type));
    }

    #[test]
    fn multiline_values() {
        let text = "KEY=\"line1\n# not comment\nline3\"\nNEXT=1\n";
        assert_eq!(
            words(text),
            [
                "KEY",
                "=",
                "\"line1\n# not comment\nline3\"",
                "NEXT",
                "=",
                "1"
            ]
        );
    }

    #[test]
    fn keys_without_values() {
        assert_eq!(words("EMPTY=\nFLAG\n"), ["EMPTY", "=", "FLAG"]);
    }

    // ここから下は zz で足したテスト

    #[test]
    fn ranges_are_byte_offsets() {
        // 「名前」は 6 バイト
        assert_eq!(
            tokenize("K=名前$X"),
            [
                HighlightToken::new(0..1, TokenKind::Property),
                HighlightToken::new(1..2, TokenKind::Operator),
                HighlightToken::new(2..10, TokenKind::String),
                HighlightToken::new(8..10, TokenKind::Type),
            ]
        );
    }

    #[test]
    fn escape_before_multibyte_char() {
        // `\` のあとの 1 バイトを読み飛ばしても、UTF-8 の続きのバイトは記号と一致しない
        assert_eq!(
            words("A=\"\\あ${B}\"\nC=1"),
            ["A", "=", "\"\\あ${B}\"", "${B}", "C", "=", "1"]
        );
    }

    proptest::proptest! {
        /// 変数（`Type`）以外のトークンは空でなく、文字境界にあり、重ならず昇順に並ぶ。
        /// 変数のトークンは、どれかの文字列のトークンの中にある（上書きして色を変えるため）。
        #[test]
        fn token_order_and_variable_positions(text in "[a-zA-Z_0-9あ😀 \t\r\n#=$\\\\\"'{}]{0,60}") {
            let tokens = tokenize(&text);
            for token in &tokens {
                proptest::prop_assert!(!token.range.is_empty());
                proptest::prop_assert!(text.get(token.range.clone()).is_some());
            }
            let (variables, others): (Vec<_>, Vec<_>) =
                tokens.iter().partition(|token| token.kind == TokenKind::Type);
            for pair in others.windows(2) {
                proptest::prop_assert!(pair[0].range.end <= pair[1].range.start, "{pair:?}");
            }
            for variable in variables {
                proptest::prop_assert!(others.iter().any(|token| token.kind == TokenKind::String
                    && token.range.start <= variable.range.start
                    && variable.range.end <= token.range.end));
            }
        }
    }
}
