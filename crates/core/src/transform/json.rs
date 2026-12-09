//! JSON の整形（Format JSON）と詰め（Compact JSON）。
//!
//! 1 行がとても長い JSON は、画面が見えている行を丸ごと組版するので重い。行の多い形に整形すれば、ふつうの
//! テキストと同じ速さで扱える。
//!
//! 解析器は持たない。[`crate::jsonc`] と同じバイトの状態機械（文字列・`\` の直後・行コメント・ブロックコメント）で
//! 字句に分け、**文字列とコメントの外の空白だけ**を置き直す。字句には触らないので、壊れた JSON（閉じない括弧・
//! 抜けたカンマ・閉じない文字列やコメント）でも値は壊れない。どんな文字列にも結果を返す total function。
//!
//! 字句の間に置くもの:
//!
//! | 場所 | 整形（[`JsonLayout::Pretty`]） | 詰める（[`JsonLayout::Compact`]） |
//! | --- | --- | --- |
//! | `{` `[` `,` のあと | 改行と字下げ | なし |
//! | `}` `]` の前 | 改行と 1 段浅い字下げ（中身のない `{}` `[]` は詰める） | なし |
//! | `:` のあと | 空白 1 つ | なし |
//! | `,` なしで続く値の間 | 最上位なら改行（JSON Lines は 1 行に 1 つの値）、入れ子の中なら空白 1 つ（`1 2` を `12` にしない） | 同じ |
//! | 前の字句と同じ行にあったコメントの前 | 空白 1 つ | 同じ |
//! | 自分の行にあったコメントの前と後 | 改行 | 同じ（字下げはしない） |
//! | 行コメントのあと | 改行 | 同じ |
//!
//! JSON にはコメントがないが、設定ファイルなどでは書かれる。コメントが自分の行にあったか（前の字句と同じ行に
//! あったか）は、どちらの形でも保つ。テキストの頭の空白は消し、終わりの空白は、改行があれば改行 1 つにし、
//! なければ消す（ファイルの末尾の改行を勝手に足し引きしない）。字下げは [`MAX_INDENT_COLUMNS`] 桁で止める。
//!
//! どちらの形も「字句の並び・コメントが自分の行にあったか・終わりに改行があったか」だけで決まり、どちらもこの 3 つを
//! 保つ。だから冪等で、整形したものを詰めても、詰めたものを整形しても、元から直接そうしたものと同じになる。

use crate::config::TabWidth;

/// 整形の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonLayout {
    /// 改行して、入れ子の深さごとにタブの幅のスペースで字下げする（Format JSON）
    Pretty(TabWidth),
    /// 空白を除いて詰める（Compact JSON）
    Compact,
}

/// 字下げの上限（桁）。
///
/// 字下げが深さに比例して伸び続けると、閉じない `[` が続く壊れた入力で、出力が入力の長さの 2 乗の大きさになる
/// （1 MB で TB）。ここで止めれば、出力は入力の長さに比例する。これより深い字下げは画面の幅を超えて読めないので、
/// 正しい JSON でも止めて困らない
pub const MAX_INDENT_COLUMNS: usize = 128;

/// `text` の文字列とコメントの外の空白を、`layout` の形に置き直す
#[must_use]
pub fn reformat(text: &str, layout: JsonLayout) -> String {
    let mut tokens = Tokens::new(text.as_bytes());
    let mut writer = Writer::new(layout, text.len());
    for token in tokens.by_ref() {
        writer.write(&token);
    }
    let out = writer.finish(tokens.newline_at_end);
    // 字句の切れ目はいつも ASCII の字の前後で、足すのも ASCII の空白と改行だけなので、UTF-8 のまま。
    // 万一崩れていたら元のまま返す（値を壊さない）
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// 置き直す前の `before` の `offset` にあった字が、置き直したあと（[`reformat`] の結果）の `after` のどこにあるか
/// （置き直したあとにカーソルを同じ字に置くため）。
///
/// 置き直しは字句の間の空白だけを足し引きし、字句（文字列・コメントを含む）には触らない。だから空白を除いた
/// バイトの並びは前後で同じになる。`offset` より前にある空白でないバイトを数え、`after` で同じ数だけ数えた
/// 次の空白でないバイトの所を返す（同じ字の頭なので、文字の境界）。`offset` が空白の上なら、その後ろの最初の
/// 字へ寄る（文字列の中の空白も数えないので、そこにあったカーソルも後ろの字へ寄る）。後ろに字がなければ
/// `after` の終わり。`offset` がテキストの外なら、終わりとして扱う
#[must_use]
pub fn same_char(before: &str, offset: usize, after: &str) -> usize {
    let head = before.as_bytes().get(..offset).unwrap_or(before.as_bytes());
    let preceding = head.iter().filter(|&&byte| !is_blank(byte)).count();
    after
        .bytes()
        .enumerate()
        .filter(|&(_, byte)| !is_blank(byte))
        .nth(preceding)
        .map_or(after.len(), |(at, _)| at)
}

/// 字句の間の空白（置き直しが足し引きするのはこれだけ）
const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// 字句の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `{` `[`
    Open,
    /// `}` `]`
    Close,
    /// `,`
    Comma,
    /// `:`
    Colon,
    /// 文字列（`"…"`）か、空白と記号で切れる裸の並び（数・`true`・`null`・壊れた字）
    Value,
    /// `// …`（終わりの改行は含まない）
    LineComment,
    /// `/* … */`
    BlockComment,
}

/// 字句: 種類と、元のテキストの中の字
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Token<'a> {
    kind: Kind,
    text: &'a [u8],
    /// 前の字句との間の空白に改行があった（コメントが自分の行にあったかを見る）
    newline_before: bool,
}

/// テキストを字句に分ける。空白は字句にせず、改行があったかだけを覚える
struct Tokens<'a> {
    bytes: &'a [u8],
    at: usize,
    /// 最後の字句のあとの空白に改行があった（読み終えたときに決まる）
    newline_at_end: bool,
}

impl<'a> Tokens<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            at: 0,
            newline_at_end: false,
        }
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let bytes = self.bytes;
        let mut newline_before = false;
        while let Some(&byte) = bytes.get(self.at) {
            match byte {
                b'\n' => newline_before = true,
                byte if is_blank(byte) => {}
                _ => break,
            }
            self.at += 1;
        }
        let start = self.at;
        let Some(&first) = bytes.get(start) else {
            self.newline_at_end = newline_before;
            return None;
        };
        let (kind, end) = match (first, bytes.get(start + 1)) {
            (b'{' | b'[', _) => (Kind::Open, start + 1),
            (b'}' | b']', _) => (Kind::Close, start + 1),
            (b',', _) => (Kind::Comma, start + 1),
            (b':', _) => (Kind::Colon, start + 1),
            (b'"', _) => (Kind::Value, string_end(bytes, start + 1)),
            (b'/', Some(b'/')) => (Kind::LineComment, line_comment_end(bytes, start + 2)),
            (b'/', Some(b'*')) => (Kind::BlockComment, block_comment_end(bytes, start + 2)),
            _ => (Kind::Value, bare_end(bytes, start + 1)),
        };
        self.at = end;
        Some(Token {
            kind,
            text: &bytes[start..end],
            newline_before,
        })
    }
}

/// 文字列の終わり（閉じる `"` の後ろ）。
///
/// JSON の文字列は改行をまたがないので、閉じ忘れは行末の改行で終える（[`crate::jsonc`] と同じ）。その改行は
/// 文字列に含めて残す。空白として詰めると、閉じない文字列が次の行の字を飲み込んでしまう
fn string_end(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' | b'\n' => return at + 1,
            // `\` の次の字は、`"` でも改行でも文字列の中
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// 行コメントの終わり（改行の前。改行は空白として扱い、置き直す）
fn line_comment_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(bytes.len(), |offset| from + offset)
}

/// ブロックコメントの終わり（`*/` の後ろ。閉じなければテキストの終わり）。`from` は `/*` の後ろなので、
/// `/*/` は閉じない
fn block_comment_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .windows(2)
        .position(|pair| pair == b"*/")
        .map_or(bytes.len(), |offset| from + offset + 2)
}

/// 裸の値（数・`true`・壊れた字）の終わり: 空白・記号・`"`・コメントの始まりの前
fn bare_end(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' | b'{' | b'}' | b'[' | b']' | b',' | b':' | b'"' => break,
            b'/' if matches!(bytes.get(at + 1), Some(b'/' | b'*')) => break,
            _ => at += 1,
        }
    }
    at
}

/// 字句の間に置くもの（並びは弱い順。2 つの求めが重なれば強いほう）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    /// 何も置かない
    Join,
    /// 空白 1 つ
    Space,
    /// 改行（整形なら字下げも）
    Newline,
}

/// 字句を並べて書く
struct Writer {
    out: Vec<u8>,
    layout: JsonLayout,
    /// 開いている `{` `[` の数（閉じすぎは 0 で止める）
    depth: usize,
    /// 前の字句が、次の字句の前に求める間
    pending: Gap,
    /// コメントを除いて、前の字句が値の終わり（値・`}` `]`）。`,` なしで値が続くかを見る
    after_value: bool,
    /// 前の字句が `{` `[`（`{}` `[]` を詰めたままにする）
    after_open: bool,
}

impl Writer {
    fn new(layout: JsonLayout, capacity: usize) -> Self {
        Self {
            out: Vec::with_capacity(capacity),
            layout,
            depth: 0,
            pending: Gap::Join,
            after_value: false,
            after_open: false,
        }
    }

    fn write(&mut self, token: &Token<'_>) {
        let (breaks, after_colon) = match self.layout {
            JsonLayout::Pretty(_) => (Gap::Newline, Gap::Space),
            JsonLayout::Compact => (Gap::Join, Gap::Join),
        };
        // 値が `,` なしで続くとき: 最上位なら別の値（JSON Lines）なので改行、入れ子の中なら字句がくっつかないよう空白
        let between_values = match (self.after_value, self.depth) {
            (false, _) => Gap::Join,
            (true, 0) => Gap::Newline,
            (true, _) => Gap::Space,
        };
        // コメントは、元で自分の行にあったか（テキストの頭も自分の行）を保つ
        let own_line = token.newline_before || self.out.is_empty();
        // 前に置く間・字下げの深さ・このあとに求める間
        let (gap, depth, pending) = match token.kind {
            Kind::Open => (self.pending.max(between_values), self.depth, breaks),
            Kind::Value => (self.pending.max(between_values), self.depth, Gap::Join),
            Kind::Close if self.after_open => (Gap::Join, self.depth.saturating_sub(1), Gap::Join),
            Kind::Close => (
                self.pending.max(breaks),
                self.depth.saturating_sub(1),
                Gap::Join,
            ),
            Kind::Comma => (self.pending, self.depth, breaks),
            Kind::Colon => (self.pending, self.depth, after_colon),
            Kind::LineComment | Kind::BlockComment if own_line => {
                (Gap::Newline, self.depth, Gap::Newline)
            }
            Kind::LineComment => (Gap::Space, self.depth, Gap::Newline),
            // 行末のブロックコメントは前の字句の後ろに挟むだけ。前の字句が求めた間はコメントのあとに置く
            Kind::BlockComment => (Gap::Space, self.depth, self.pending),
        };
        self.put(gap, depth, token.text);
        self.pending = pending;
        self.depth = match token.kind {
            Kind::Open => depth.saturating_add(1),
            _ => depth,
        };
        match token.kind {
            Kind::LineComment | Kind::BlockComment => {}
            kind => self.after_value = matches!(kind, Kind::Value | Kind::Close),
        }
        self.after_open = token.kind == Kind::Open;
    }

    /// `gap` を置いてから `text` を書く。テキストの頭には何も置かない（頭の空白は消す）
    fn put(&mut self, gap: Gap, depth: usize, text: &[u8]) {
        if !self.out.is_empty() {
            match gap {
                Gap::Join => {}
                Gap::Space => self.out.push(b' '),
                Gap::Newline => {
                    self.out.push(b'\n');
                    let columns = self.indent_columns(depth);
                    self.out.extend(std::iter::repeat_n(b' ', columns));
                }
            }
        }
        self.out.extend_from_slice(text);
    }

    /// 深さ `depth` の行の字下げの桁数（[`MAX_INDENT_COLUMNS`] で止める）
    fn indent_columns(&self, depth: usize) -> usize {
        match self.layout {
            JsonLayout::Pretty(width) => {
                let width = width.get();
                depth.min(MAX_INDENT_COLUMNS / width) * width
            }
            JsonLayout::Compact => 0,
        }
    }

    /// 書き終える。元の終わりの空白に改行があれば、改行 1 つで終える
    fn finish(mut self, newline_at_end: bool) -> Vec<u8> {
        if newline_at_end {
            self.out.push(b'\n');
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::time::Instant;

    fn pretty(text: &str, width: usize) -> String {
        reformat(text, JsonLayout::Pretty(TabWidth::new(width).unwrap()))
    }

    fn compact(text: &str) -> String {
        reformat(text, JsonLayout::Compact)
    }

    #[test]
    fn pretty_breaks_objects_and_arrays_into_lines() {
        let text = r#"{"a":1,"b":[true,null,"x"],"c":{"d":-0.5e+10}}"#;
        let expected = r#"{
  "a": 1,
  "b": [
    true,
    null,
    "x"
  ],
  "c": {
    "d": -0.5e+10
  }
}"#;
        assert_eq!(pretty(text, 2), expected);
    }

    #[test]
    fn compact_removes_whitespace_outside_strings() {
        let text = "{\n  \"a\" : 1 ,\r\n\t\"b\": [ true , null ]\n}";
        assert_eq!(compact(text), r#"{"a":1,"b":[true,null]}"#);
    }

    #[test]
    fn indent_follows_the_tab_width() {
        assert_eq!(pretty("[1]", 4), "[\n    1\n]");
        assert_eq!(pretty("[1]", 1), "[\n 1\n]");
        assert_eq!(pretty("[[1]]", 3), "[\n   [\n      1\n   ]\n]");
    }

    #[test]
    fn empty_containers_stay_on_one_line() {
        assert_eq!(pretty("{ }", 2), "{}");
        assert_eq!(pretty("[\n\n]", 2), "[]");
        assert_eq!(
            pretty(r#"{"a": [ ], "b": { }}"#, 2),
            "{\n  \"a\": [],\n  \"b\": {}\n}"
        );
        assert_eq!(compact("[ { } , [ ] ]"), "[{},[]]");
    }

    #[test]
    fn brackets_and_spaces_inside_strings_are_kept() {
        let text = r#"{"k {": "[1, 2]: x , y", "q": "a // b /* c */"}"#;
        assert_eq!(
            compact(text),
            r#"{"k {":"[1, 2]: x , y","q":"a // b /* c */"}"#
        );
        assert_eq!(
            pretty(text, 2),
            "{\n  \"k {\": \"[1, 2]: x , y\",\n  \"q\": \"a // b /* c */\"\n}"
        );
    }

    #[test]
    fn escaped_quotes_and_backslashes_do_not_end_strings_early() {
        let text = r#"[ "a\\" , "b\"]" , "\\\"" , "A" ]"#;
        assert_eq!(compact(text), r#"["a\\","b\"]","\\\"","A"]"#);
    }

    #[test]
    fn multibyte_text_is_kept() {
        let text = "{ \"名前\" : \"値 と 空白\" , \"数\" : １２ }";
        assert_eq!(compact(text), "{\"名前\":\"値 と 空白\",\"数\":１２}");
    }

    #[test]
    fn line_comments_keep_their_newline_even_when_compact() {
        let text = "{\n  \"a\": 1, // one\n  \"b\": 2\n}";
        assert_eq!(compact(text), "{\"a\":1, // one\n\"b\":2}");
        assert_eq!(pretty(text, 2), text);
        // テキストの終わりの行コメントのあとには、元に改行がなければ足さない
        assert_eq!(compact("[1] // end"), "[1] // end");
    }

    #[test]
    fn comments_stay_on_their_own_line_or_after_the_token() {
        let text = "// settings\n{\n\"a\":1, // one\n   /* two */\n\"b\": [ /* none */ ],\n\"c\": /* inline */ 3}\n";
        let expected = "// settings
{
  \"a\": 1, // one
  /* two */
  \"b\": [ /* none */
  ],
  \"c\": /* inline */ 3
}
";
        assert_eq!(pretty(text, 2), expected);
        assert_eq!(
            compact(text),
            "// settings\n{\"a\":1, // one\n/* two */\n\"b\":[ /* none */],\"c\": /* inline */3}\n"
        );
        assert_eq!(pretty(&compact(text), 2), expected);
    }

    #[test]
    fn a_comment_at_the_head_is_on_its_own_line() {
        assert_eq!(
            pretty("/* header */ {\"a\": 1}", 2),
            "/* header */\n{\n  \"a\": 1\n}"
        );
        assert_eq!(
            compact("/* header */ {\"a\": 1}"),
            "/* header */\n{\"a\":1}"
        );
    }

    #[test]
    fn a_line_comment_after_a_colon_moves_the_value_to_the_next_line() {
        assert_eq!(pretty("{\"a\": // c\n1}", 2), "{\n  \"a\": // c\n  1\n}");
    }

    #[test]
    fn a_comment_inside_brackets_keeps_them_open() {
        assert_eq!(pretty("[\n// none\n]", 2), "[\n  // none\n]");
        assert_eq!(compact("[\n// none\n]"), "[\n// none\n]");
    }

    #[test]
    fn json_lines_stay_one_value_per_line_when_compact() {
        let text = "{\"a\": 1}\n{\"b\": [1, 2]}\n";
        assert_eq!(compact(text), "{\"a\":1}\n{\"b\":[1,2]}\n");
        assert_eq!(
            pretty(text, 2),
            "{\n  \"a\": 1\n}\n{\n  \"b\": [\n    1,\n    2\n  ]\n}\n"
        );
        assert_eq!(compact(&pretty(text, 2)), compact(text));
    }

    #[test]
    fn values_without_a_comma_stay_apart() {
        // 最上位は別の値として改行、入れ子の中は空白（`1 2` を `12` にしない）
        assert_eq!(compact("1 2 \"x\" true"), "1\n2\n\"x\"\ntrue");
        assert_eq!(compact("[1 2 \"x\"]"), "[1 2 \"x\"]");
        assert_eq!(pretty("[1 2]", 2), "[\n  1 2\n]");
        // 最上位のカンマのあとは、ふつうのカンマと同じ
        assert_eq!(compact("1, 2"), "1,2");
        assert_eq!(pretty("1, 2", 2), "1,\n2");
    }

    #[test]
    fn slashes_next_to_comments_do_not_join_into_a_comment() {
        // `a/` のあとの空白を詰めると `a///c`（コメントの始まり）や `a//b` になるので、空白を残す
        assert_eq!(compact("[a/ /b, c/ // d\n]"), "[a/ /b,c/ // d\n]");
        assert_eq!(compact("[1/2]"), "[1/2]");
    }

    #[test]
    fn broken_json_keeps_every_value() {
        // 閉じない括弧
        assert_eq!(pretty(r#"{"a": [1, 2"#, 2), "{\n  \"a\": [\n    1,\n    2");
        assert_eq!(compact(r#"{"a": [1, 2"#), r#"{"a":[1,2"#);
        // 閉じすぎ
        assert_eq!(pretty("] } ]", 2), "]\n}\n]");
        assert_eq!(compact("] } ]"), "]}]");
        // 閉じない文字列は行末の改行で終わり、改行は文字列に残る（次の行を飲み込まない）
        assert_eq!(
            pretty("{\"a\": \"abc\n, \"b\": 1}", 2),
            "{\n  \"a\": \"abc\n,\n  \"b\": 1\n}"
        );
        // 閉じないブロックコメントは終わりまで
        assert_eq!(compact("[1, /* open ]"), "[1, /* open ]");
        // 文字列の終わりの `\`
        assert_eq!(compact("[\"a\\"), "[\"a\\");
    }

    #[test]
    fn the_final_newline_is_kept_only_when_there_was_one() {
        assert_eq!(compact("  {\"a\": 1}  "), "{\"a\":1}");
        assert_eq!(compact("{\"a\": 1}\n\n"), "{\"a\":1}\n");
        assert_eq!(compact("{\"a\": 1}\n  "), "{\"a\":1}\n");
        assert_eq!(pretty("[]\n", 2), "[]\n");
        assert_eq!(compact(""), "");
        assert_eq!(compact("  \t"), "");
        assert_eq!(compact(" \n "), "\n");
    }

    /// 行ごとの字下げの桁数
    fn indents(text: &str) -> Vec<usize> {
        text.lines()
            .map(|line| line.len() - line.trim_start().len())
            .collect()
    }

    #[test]
    fn deep_nesting_stops_indenting_at_the_cap() {
        let text = "[".repeat(50);
        let four = indents(&pretty(&text, 4));
        assert_eq!(four.len(), 50);
        assert_eq!(four[1], 4);
        assert_eq!(four[31], 124);
        assert_eq!(four[32], MAX_INDENT_COLUMNS);
        assert_eq!(four[49], MAX_INDENT_COLUMNS);
        // 幅が上限を割り切らなくても、1 段の幅の整数倍で止める
        assert_eq!(
            indents(&pretty(&text, 3)).into_iter().max(),
            Some(MAX_INDENT_COLUMNS / 3 * 3)
        );
    }

    #[test]
    fn unclosed_brackets_grow_the_output_only_in_proportion() {
        // 上限がなければ 2 乗（2000 個で 32 MB）になって落ちる。大きくしすぎると、上限が外れたときにテストが
        // 落ちる前にメモリを使い切るので、この大きさにとどめる
        let text = "[".repeat(2_000);
        let formatted = pretty(&text, 16);
        assert!(formatted.len() <= text.len() * (MAX_INDENT_COLUMNS + 2));
    }

    // 法則（ランダムな入力で）

    /// 文字列とコメントの外の空白を除いた字。[`crate::jsonc`] と同じ状態機械を、確かめる側でもう 1 度書いたもの
    /// （行コメントを終える改行はコメントの状態で読むので残る）
    fn strip(text: &str) -> Vec<u8> {
        enum State {
            Code,
            String,
            Escape,
            LineComment,
            BlockComment,
        }
        let bytes = text.as_bytes();
        let mut kept = Vec::new();
        let mut state = State::Code;
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            let next = bytes.get(at + 1).copied();
            match state {
                State::Code => match (byte, next) {
                    (b' ' | b'\t' | b'\n' | b'\r', _) => {}
                    (b'"', _) => {
                        state = State::String;
                        kept.push(byte);
                    }
                    (b'/', Some(b'/')) => {
                        state = State::LineComment;
                        kept.push(byte);
                    }
                    (b'/', Some(b'*')) => {
                        state = State::BlockComment;
                        kept.extend_from_slice(b"/*");
                        at += 1;
                    }
                    _ => kept.push(byte),
                },
                State::String => {
                    kept.push(byte);
                    match byte {
                        b'\\' => state = State::Escape,
                        b'"' | b'\n' => state = State::Code,
                        _ => {}
                    }
                }
                State::Escape => {
                    kept.push(byte);
                    state = State::String;
                }
                State::LineComment => {
                    kept.push(byte);
                    if byte == b'\n' {
                        state = State::Code;
                    }
                }
                State::BlockComment => {
                    kept.push(byte);
                    if byte == b'*' && next == Some(b'/') {
                        kept.push(b'/');
                        state = State::Code;
                        at += 1;
                    }
                }
            }
            at += 1;
        }
        kept
    }

    /// 字句の並び（種類と字）
    fn tokens(text: &str) -> Vec<(Kind, &[u8])> {
        Tokens::new(text.as_bytes())
            .map(|token| (token.kind, token.text))
            .collect()
    }

    /// JSON に効く字を多く含む字の並び
    const PIECES: &[&str] = &[
        "{", "}", "[", "]", ",", ":", "\"a\"", "\"b c\"", "\"x\\\"", "1", "true", "-2.5", "// c",
        "/* d */", "/*", "*/", "/", "*", "\"", "\\", " ", "\n", "\n  ", "\t", "\r\n", "あ",
    ];

    fn noisy() -> impl Strategy<Value = String> {
        prop_oneof![
            "[\\[\\]{}\",:/*\\\\ \t\r\na1あ]{0,80}",
            prop::collection::vec(prop::sample::select(PIECES), 0..40)
                .prop_map(|pieces| pieces.concat()),
        ]
    }

    fn widths() -> impl Strategy<Value = TabWidth> {
        (1usize..=16).prop_map(|width| TabWidth::new(width).unwrap())
    }

    fn layouts() -> impl Strategy<Value = JsonLayout> {
        prop_oneof![
            Just(JsonLayout::Compact),
            widths().prop_map(JsonLayout::Pretty)
        ]
    }

    proptest! {
        /// 文字列とコメントの外の空白を除けば前後で同じ。字句の並びも同じ（値がくっついたり、コメントに飲まれたりしない）
        #[test]
        fn changes_only_whitespace_outside_strings_and_comments(text in noisy(), layout in layouts()) {
            let out = reformat(&text, layout);
            prop_assert_eq!(strip(&out), strip(&text));
            prop_assert_eq!(tokens(&out), tokens(&text));
        }

        /// 冪等: 整形したものを整形しても、詰めたものを詰めても変わらない
        #[test]
        fn is_idempotent(text in noisy(), layout in layouts()) {
            let once = reformat(&text, layout);
            prop_assert_eq!(reformat(&once, layout), once);
        }

        /// 整形してから詰めても、詰めてから整形しても、元から直接したものと同じ（整形 → 詰める → 整形で戻る）
        #[test]
        fn either_layout_from_the_other_is_the_same(text in noisy(), width in widths()) {
            let pretty = JsonLayout::Pretty(width);
            let formatted = reformat(&text, pretty);
            let compacted = reformat(&text, JsonLayout::Compact);
            prop_assert_eq!(reformat(&formatted, JsonLayout::Compact), compacted.clone());
            prop_assert_eq!(reformat(&compacted, pretty), formatted);
        }

        /// どんな文字列でも止まらず、文字列とコメントを変えない
        #[test]
        fn any_text_keeps_its_strings_and_comments(text in any::<String>(), layout in layouts()) {
            let out = reformat(&text, layout);
            prop_assert_eq!(strip(&out), strip(&text));
            prop_assert_eq!(reformat(&out, layout), out);
        }
    }

    // 正しい JSON は、値の木から書いた見本と同じ形になる

    /// 確かめる側で作る JSON の値。文字列とキーは `"` で囲んでエスケープしたもの
    #[derive(Debug, Clone)]
    enum Json {
        Literal(String),
        Array(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    fn quoted() -> impl Strategy<Value = String> {
        "[a-z {}\\[\\],:/*\"\\\\あ\n]{0,6}".prop_map(|raw| {
            let mut quoted = String::from("\"");
            for character in raw.chars() {
                match character {
                    '"' => quoted.push_str("\\\""),
                    '\\' => quoted.push_str("\\\\"),
                    '\n' => quoted.push_str("\\n"),
                    other => quoted.push(other),
                }
            }
            quoted.push('"');
            quoted
        })
    }

    fn json() -> impl Strategy<Value = Json> {
        let leaf = prop_oneof![
            prop::sample::select(vec!["null", "true", "false", "-0.5e+10"])
                .prop_map(|bare| Json::Literal(bare.to_owned())),
            any::<i64>().prop_map(|number| Json::Literal(number.to_string())),
            quoted().prop_map(Json::Literal),
        ];
        leaf.prop_recursive(4, 40, 5, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..5).prop_map(Json::Array),
                prop::collection::vec((quoted(), inner), 0..5).prop_map(Json::Object),
            ]
        })
    }

    /// 値の字句（空白なし）
    fn json_tokens(value: &Json, out: &mut Vec<String>) {
        match value {
            Json::Literal(text) => out.push(text.clone()),
            Json::Array(items) => {
                out.push("[".into());
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(",".into());
                    }
                    json_tokens(item, out);
                }
                out.push("]".into());
            }
            Json::Object(members) => {
                out.push("{".into());
                for (index, (key, item)) in members.iter().enumerate() {
                    if index > 0 {
                        out.push(",".into());
                    }
                    out.push(key.clone());
                    out.push(":".into());
                    json_tokens(item, out);
                }
                out.push("}".into());
            }
        }
    }

    /// 字句の間に `gaps` の空白を順に挟んで書く（人が書いたばらばらの空白の代わり）
    fn loose(value: &Json, gaps: &[String]) -> String {
        let mut pieces = Vec::new();
        json_tokens(value, &mut pieces);
        let mut text = String::new();
        for (index, piece) in pieces.iter().enumerate() {
            if index > 0 && !gaps.is_empty() {
                text.push_str(&gaps[index % gaps.len()]);
            }
            text.push_str(piece);
        }
        text
    }

    /// 見本の整形（`JSON.stringify(value, null, width)` と同じ形）
    fn printed(value: &Json, width: usize, depth: usize, out: &mut String) {
        let indent = |depth: usize| " ".repeat(width * depth);
        match value {
            Json::Literal(text) => out.push_str(text),
            Json::Array(items) if items.is_empty() => out.push_str("[]"),
            Json::Object(members) if members.is_empty() => out.push_str("{}"),
            Json::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&indent(depth + 1));
                    printed(item, width, depth + 1, out);
                }
                out.push('\n');
                out.push_str(&indent(depth));
                out.push(']');
            }
            Json::Object(members) => {
                out.push('{');
                for (index, (key, item)) in members.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.push_str(&indent(depth + 1));
                    out.push_str(key);
                    out.push_str(": ");
                    printed(item, width, depth + 1, out);
                }
                out.push('\n');
                out.push_str(&indent(depth));
                out.push('}');
            }
        }
    }

    fn gaps() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec("[ \t\r\n]{0,3}", 0..8)
    }

    proptest! {
        /// 正しい JSON の整形は、値の木から書いた見本と同じ（空白がどうであっても）
        #[test]
        fn pretty_json_matches_the_printed_value(value in json(), gaps in gaps(), width in 1usize..=16) {
            let mut expected = String::new();
            printed(&value, width, 0, &mut expected);
            prop_assert_eq!(pretty(&loose(&value, &gaps), width), expected);
        }

        /// 正しい JSON を詰めると、字句をそのまま並べたもの（1 行）になる
        #[test]
        fn compact_json_is_its_tokens_on_one_line(value in json(), gaps in gaps()) {
            prop_assert_eq!(compact(&loose(&value, &gaps)), loose(&value, &[]));
        }

        /// JSON Lines は、詰めると 1 行に 1 つの値に戻る
        #[test]
        fn json_lines_compact_to_one_value_per_line(values in prop::collection::vec(json(), 1..5), width in 1usize..=16) {
            let lines: Vec<String> = values.iter().map(|value| loose(value, &[])).collect();
            let text = lines.join("\n") + "\n";
            prop_assert_eq!(compact(&text), text.clone());
            prop_assert_eq!(compact(&pretty(&text, width)), text);
        }
    }

    // 置き直したあとのカーソル（`same_char`）

    fn blank_char(ch: char) -> bool {
        matches!(ch, ' ' | '\t' | '\n' | '\r')
    }

    /// 字の上のカーソルは、整形したあとも同じ字の上
    #[test]
    fn cursor_on_a_character_stays_on_it() {
        let before = r#"{"a":[1,2],"b":"x"}"#;
        let after = pretty(before, 2);
        assert_eq!(
            after,
            "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": \"x\"\n}"
        );
        for (offset, ch) in before.char_indices() {
            let moved = same_char(before, offset, &after);
            assert_eq!(after[moved..].chars().next(), Some(ch), "{offset}");
        }
    }

    /// 空白の上のカーソルは、その後ろの最初の字へ。後ろに字がなければ終わりへ
    #[test]
    fn cursor_on_blanks_moves_to_the_next_character() {
        let before = "[1,   2]\n\n";
        let after = compact(before);
        assert_eq!(after, "[1,2]\n");
        assert_eq!(same_char(before, 4, &after), 3);
        assert_eq!(same_char(before, 9, &after), after.len());
        assert_eq!(same_char(before, before.len(), &after), after.len());
        // テキストの外は終わりへ
        assert_eq!(same_char(before, before.len() + 5, &after), after.len());
    }

    /// 文字列とコメントの中の字も、同じ字の上（中の空白は数えない）
    #[test]
    fn cursor_inside_strings_and_comments_stays_on_the_same_character() {
        let before = "{\"k\" : \"a b\", // c d\n \"z\":[ ]}";
        let after = pretty(before, 2);
        for (offset, ch) in before.char_indices().filter(|&(_, ch)| !blank_char(ch)) {
            let moved = same_char(before, offset, &after);
            assert_eq!(after[moved..].chars().next(), Some(ch), "{offset}");
        }
    }

    proptest! {
        /// どの文字の境界のカーソルも、置き直したあとの文字の境界へ移り、そこにある字は、前のカーソルから後ろの
        /// 最初の空白でない字（なければ終わり）
        #[test]
        fn cursor_lands_on_the_first_character_at_or_after_it(
            before in noisy(),
            at in any::<prop::sample::Index>(),
            layout in layouts(),
        ) {
            let boundaries: Vec<usize> = before
                .char_indices()
                .map(|(offset, _)| offset)
                .chain([before.len()])
                .collect();
            let offset = boundaries[at.index(boundaries.len())];
            let after = reformat(&before, layout);
            let moved = same_char(&before, offset, &after);
            prop_assert!(after.is_char_boundary(moved));
            let expected = before[offset..].chars().find(|&ch| !blank_char(ch));
            prop_assert_eq!(after[moved..].chars().next(), expected);
        }
    }

    // 計測

    /// 行に改行のない、`bytes` ほどの大きさの JSON（レコードの配列）
    fn one_line_json(bytes: usize) -> String {
        use std::fmt::Write as _;
        let mut text = String::with_capacity(bytes + 256);
        text.push('[');
        let mut id = 0;
        while text.len() < bytes {
            if id > 0 {
                text.push(',');
            }
            let _ = write!(
                text,
                r#"{{"id":{id},"name":"user {id}","active":{},"score":{}.5,"tags":["a","b \"c\""],"address":{{"city":"東京","zip":null}},"note":"{}"}}"#,
                id % 2 == 0,
                id % 1000,
                "x".repeat(id % 50),
            );
            id += 1;
        }
        text.push(']');
        text
    }

    /// 1 行の JSON（10 MB・100 MB）の整形と、整形したものを詰め直す時間を測る（落とさない。時間を並べるだけ）。
    ///
    /// ```sh
    /// cargo test --release -p zz-core -- --ignored --nocapture --exact \
    ///     transform::json::tests::measure_reformat
    /// ```
    #[test]
    #[ignore = "測るだけ（手で動かす。release で）"]
    fn measure_reformat() {
        const MIB: usize = 1024 * 1024;
        let layout = JsonLayout::Pretty(TabWidth::DEFAULT);
        for mebibytes in [10, 100] {
            let text = one_line_json(mebibytes * MIB);
            let timed = |label: &str, started: Instant, output: &str| {
                eprintln!(
                    "{label:<32} {:>8.1} ms  (out {:>4} MiB, {} lines)",
                    started.elapsed().as_secs_f64() * 1000.,
                    output.len() / MIB,
                    output.lines().count(),
                );
            };
            eprintln!("one line, {} MiB", text.len() / MIB);
            let started = Instant::now();
            let formatted = reformat(&text, layout);
            timed("pretty (one line -> lines)", started, &formatted);
            let started = Instant::now();
            let compacted = reformat(&formatted, JsonLayout::Compact);
            timed("compact (lines -> one line)", started, &compacted);
            let started = Instant::now();
            let again = reformat(&formatted, layout);
            timed("pretty (already pretty)", started, &again);
            assert_eq!(compacted, text);
            assert_eq!(again, formatted);
        }
    }
}
