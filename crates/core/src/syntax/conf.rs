//! 「キーワード 値」形式の設定ファイル（`~/.ssh/config` `httpd.conf` `nginx.conf` `my.cnf` `*.ini` など）の
//! ハイライト。
//!
//! - `#` か `;` で始まる行はコメント。値のあとの ` #…` もコメント
//! - 見出し: `[section]`（ini）、`<VirtualHost *:80>` `</Directory>`（Apache）、`server {`（nginx）、`Host` `Match`（ssh）
//! - それ以外は行頭の語をプロパティ、値は文字列・数・定数（yes / on / true など）に色を付ける
//!
//! 記号はどれも ASCII なので、バイト単位で見ても UTF-8 の文字の途中で切ることはない。
//! 不変条件: トークンは空でなく、重ならず昇順に並ぶ（プロパティテストで確かめる）。
//!
//! - 行の区切りは `\n` `\r\n` `\r`（U+2028 などは区切りにしない）。
//! - 空のトークンを出さない。値のあとのコメントは値の範囲の末尾まで（行末の空白や `<Tag #x>` の `>` を含めない）。
//!   `<Tag #x>` でコメントと `>` のトークンが重ならないようにするため。

use super::token::{HighlightToken, TokenKind};

const SECTION_KEYWORDS: &[&str] = &["host", "match"];
const CONSTANTS: &[&str] = &[
    "yes", "no", "on", "off", "true", "false", "none", "any", "all", "ask", "auto", "always",
    "never",
];

/// テキスト全体をトークンに分ける。範囲は UTF-8 のバイトオフセット。
#[must_use]
pub fn tokenize(text: &str) -> Vec<HighlightToken> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut line_start = 0;
    while line_start < bytes.len() {
        let mut contents_end = line_start;
        while contents_end < bytes.len() && !matches!(bytes[contents_end], b'\n' | b'\r') {
            contents_end += 1;
        }
        let mut line_end = contents_end;
        if bytes.get(line_end) == Some(&b'\r') {
            line_end += 1;
        }
        if bytes.get(line_end) == Some(&b'\n') {
            line_end += 1;
        }
        Line {
            text,
            start: line_start,
            end: contents_end,
        }
        .tokenize(&mut tokens);
        line_start = line_end.max(line_start + 1);
    }
    // 行頭が `=` などで語が空のときのプロパティは出さない（空のトークンは出さない）
    tokens.retain(|token| !token.range.is_empty());
    tokens
}

struct Line<'a> {
    text: &'a str,
    /// 行の先頭
    start: usize,
    /// 改行を除いた行の末尾
    end: usize,
}

impl Line<'_> {
    fn byte(&self, position: usize) -> u8 {
        self.text.as_bytes()[position]
    }

    fn is_space(&self, position: usize) -> bool {
        matches!(self.byte(position), b' ' | b'\t')
    }

    fn string(&self, start: usize, end: usize) -> &str {
        self.text.get(start..end).unwrap_or("")
    }

    fn tokenize(&self, tokens: &mut Vec<HighlightToken>) {
        let mut position = self.start;
        while position < self.end && self.is_space(position) {
            position += 1;
        }
        if position >= self.end {
            return;
        }
        let mut last_non_space = self.end;
        while last_non_space > position && self.is_space(last_non_space - 1) {
            last_non_space -= 1;
        }
        let last = self.byte(last_non_space - 1);

        match self.byte(position) {
            b'#' | b';' => tokens.push(HighlightToken::new(position..self.end, TokenKind::Comment)),
            b'[' if last == b']' => {
                tokens.push(HighlightToken::new(
                    position..last_non_space,
                    TokenKind::Keyword,
                ));
            }
            b'<' if last == b'>' => {
                // <Tag args> </Tag>
                let mut name_end = position + 1;
                while name_end < last_non_space - 1 && !self.is_space(name_end) {
                    name_end += 1;
                }
                tokens.push(HighlightToken::new(position..name_end, TokenKind::Keyword));
                self.values(
                    name_end,
                    last_non_space - 1,
                    &|_| Some(TokenKind::Type),
                    tokens,
                );
                tokens.push(HighlightToken::new(
                    last_non_space - 1..last_non_space,
                    TokenKind::Keyword,
                ));
            }
            b'}' => tokens.push(HighlightToken::new(
                position..position + 1,
                TokenKind::Punctuation,
            )),
            _ => self.directive(position, last_non_space, tokens),
        }
    }

    /// 行頭の語と値
    fn directive(&self, start: usize, line_end: usize, tokens: &mut Vec<HighlightToken>) {
        let mut position = start;
        while position < line_end
            && !self.is_space(position)
            && !matches!(self.byte(position), b'=' | b':' | b'{' | b';')
        {
            position += 1;
        }
        let keyword = self.string(start, position).to_lowercase();
        // nginx の `server {` のように行末が `{` ならブロックの見出し
        let opens_block = self.byte(line_end - 1) == b'{';
        let is_section = SECTION_KEYWORDS.contains(&keyword.as_str()) || opens_block;
        tokens.push(HighlightToken::new(
            start..position,
            if is_section {
                TokenKind::Keyword
            } else {
                TokenKind::Property
            },
        ));
        self.values(
            position,
            line_end,
            &|value| {
                if is_section {
                    Some(TokenKind::Type)
                } else if CONSTANTS.contains(&value.to_lowercase().as_str()) {
                    Some(TokenKind::Keyword)
                } else if value.starts_with(char::is_numeric)
                    && value.chars().all(|ch| ch.is_numeric() || ch == '.')
                {
                    Some(TokenKind::Number)
                } else {
                    None
                }
            },
            tokens,
        );
    }

    /// 空白区切りの値。`"…"` `'…'` は文字列、` #…` 以降はコメント、`=` `:` `{` `}` `;` は記号
    fn values(
        &self,
        start: usize,
        end: usize,
        kind: &dyn Fn(&str) -> Option<TokenKind>,
        tokens: &mut Vec<HighlightToken>,
    ) {
        let mut position = start;
        while position < end {
            let current = self.byte(position);
            if self.is_space(position) {
                position += 1;
                continue;
            }
            if current == b'#' && position > start && self.is_space(position - 1) {
                // 空白のあとの #
                // 行末ではなく `end` まで（`<Tag #x>` の `>` と重ならないように）
                tokens.push(HighlightToken::new(position..end, TokenKind::Comment));
                return;
            }
            if matches!(current, b'=' | b':') {
                tokens.push(HighlightToken::new(
                    position..position + 1,
                    TokenKind::Operator,
                ));
                position += 1;
                continue;
            }
            if matches!(current, b'{' | b'}' | b';') {
                tokens.push(HighlightToken::new(
                    position..position + 1,
                    TokenKind::Punctuation,
                ));
                position += 1;
                continue;
            }
            let value_start = position;
            if matches!(current, b'"' | b'\'') {
                position += 1;
                while position < end && self.byte(position) != current {
                    position += 1;
                }
                position = (position + 1).min(end);
                tokens.push(HighlightToken::new(
                    value_start..position,
                    TokenKind::String,
                ));
                continue;
            }
            while position < end
                && !self.is_space(position)
                && !matches!(self.byte(position), b';' | b'{' | b'}')
            {
                position += 1;
            }
            if let Some(kind) = kind(self.string(value_start, position)) {
                tokens.push(HighlightToken::new(value_start..position, kind));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (文字列, 種類) の一覧にする
    fn tokens(text: &str) -> Vec<(&str, TokenKind)> {
        tokenize(text)
            .into_iter()
            .map(|token| (&text[token.range], token.kind))
            .collect()
    }

    fn kind_of(word: &str, text: &str) -> Option<TokenKind> {
        tokens(text)
            .into_iter()
            .find(|(token, _)| *token == word)
            .map(|(_, kind)| kind)
    }

    #[test]
    fn empty() {
        assert_eq!(tokenize(""), []);
        assert_eq!(tokenize("\n  \n"), []);
    }

    #[test]
    fn ssh_config() {
        let text = "# 会社
Host bastion *.example.com
  HostName 10.0.0.1
  Port 2222
  ForwardAgent yes
  IdentityFile \"~/.ssh/id ed25519\"  # 鍵
Match host foo";
        assert_eq!(kind_of("# 会社", text), Some(TokenKind::Comment));
        assert_eq!(kind_of("Host", text), Some(TokenKind::Keyword));
        assert_eq!(kind_of("bastion", text), Some(TokenKind::Type));
        assert_eq!(kind_of("*.example.com", text), Some(TokenKind::Type));
        assert_eq!(kind_of("HostName", text), Some(TokenKind::Property));
        assert_eq!(kind_of("10.0.0.1", text), Some(TokenKind::Number));
        assert_eq!(kind_of("2222", text), Some(TokenKind::Number));
        assert_eq!(kind_of("yes", text), Some(TokenKind::Keyword));
        assert_eq!(
            kind_of("\"~/.ssh/id ed25519\"", text),
            Some(TokenKind::String)
        );
        assert_eq!(kind_of("# 鍵", text), Some(TokenKind::Comment));
        assert_eq!(kind_of("Match", text), Some(TokenKind::Keyword));
    }

    #[test]
    fn apache_config() {
        let text = "<VirtualHost *:80>
    ServerName example.com
    Options -Indexes
</VirtualHost>";
        assert_eq!(kind_of("<VirtualHost", text), Some(TokenKind::Keyword));
        assert_eq!(kind_of("*:80", text), Some(TokenKind::Type));
        assert_eq!(kind_of(">", text), Some(TokenKind::Keyword));
        assert_eq!(kind_of("ServerName", text), Some(TokenKind::Property));
        assert_eq!(kind_of("example.com", text), None);
        assert_eq!(kind_of("</VirtualHost", text), Some(TokenKind::Keyword));
    }

    #[test]
    fn nginx_config() {
        let text = "server {
    listen 80;
    gzip on;
}";
        assert_eq!(kind_of("server", text), Some(TokenKind::Keyword));
        assert_eq!(kind_of("{", text), Some(TokenKind::Punctuation));
        assert_eq!(kind_of("listen", text), Some(TokenKind::Property));
        assert_eq!(kind_of("80", text), Some(TokenKind::Number));
        assert_eq!(kind_of("on", text), Some(TokenKind::Keyword));
        assert_eq!(
            tokens(text)
                .iter()
                .filter(|(token, _)| *token == ";")
                .count(),
            2
        );
        assert_eq!(kind_of("}", text), Some(TokenKind::Punctuation));
    }

    #[test]
    fn ini_config() {
        let text = "; コメント
[mysqld]
port = 3306
user=mysql";
        assert_eq!(kind_of("; コメント", text), Some(TokenKind::Comment));
        assert_eq!(kind_of("[mysqld]", text), Some(TokenKind::Keyword));
        assert_eq!(kind_of("port", text), Some(TokenKind::Property));
        assert_eq!(kind_of("=", text), Some(TokenKind::Operator));
        assert_eq!(kind_of("3306", text), Some(TokenKind::Number));
        assert_eq!(kind_of("user", text), Some(TokenKind::Property));
        assert_eq!(kind_of("mysql", text), None);
    }

    #[test]
    fn hash_is_comment_only_after_whitespace() {
        // 空白のあとの # はコメント
        assert_eq!(
            kind_of("#ff0000", "Color #ff0000"),
            Some(TokenKind::Comment)
        );
        assert_eq!(kind_of("a#b", "Key a#b"), None);
    }

    // ここから下は zz で足したテスト

    #[test]
    fn ranges_are_byte_offsets() {
        // 「鍵」は 3 バイト
        assert_eq!(
            tokenize("鍵 \"値\"\r\nx 1"),
            [
                HighlightToken::new(0..3, TokenKind::Property),
                HighlightToken::new(4..9, TokenKind::String),
                HighlightToken::new(11..12, TokenKind::Property),
                HighlightToken::new(13..14, TokenKind::Number),
            ]
        );
    }

    proptest::proptest! {
        /// トークンは空でなく、文字境界にあり、重ならず昇順に並ぶ
        #[test]
        fn tokens_are_disjoint_sorted_on_char_boundaries(text in "[a-zA-Z0-9あ😀 \t\r\n#;=:{}<>\\[\\]\"'.]{0,60}") {
            let tokens = tokenize(&text);
            for token in &tokens {
                proptest::prop_assert!(!token.range.is_empty());
                proptest::prop_assert!(text.get(token.range.clone()).is_some());
            }
            for pair in tokens.windows(2) {
                proptest::prop_assert!(pair[0].range.end <= pair[1].range.start, "{pair:?}");
            }
        }

        /// 行ごとに独立している: 行を足しても前の行のトークンは変わらない
        #[test]
        fn lines_are_tokenized_independently(
            first in "[a-z#;=\\[\\]<> ]{0,20}",
            second in "[a-z#;=\\[\\]<> ]{0,20}",
        ) {
            let joined = format!("{first}\n{second}");
            let prefix: Vec<_> = tokenize(&joined)
                .into_iter()
                .filter(|token| token.range.end <= first.len())
                .collect();
            proptest::prop_assert_eq!(prefix, tokenize(&first));
        }
    }
}
