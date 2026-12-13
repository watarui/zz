//! JSON を前から 1 度だけ走査して作る、値の範囲の表（純粋関数）。
//!
//! 案内バーが、カーソルの所のキーと配列の番号の経路を出すために使う（[`crate::app::guide`]）。表は値ごとに「範囲・親・
//! キーか番号」を前から順に持つ。カーソルのオフセットで二分探索し、親をたどって経路を作る（[`JsonOutline::path_at`]）。
//!
//! 読み方:
//! - コメント（`//` `/* */`）と、最後の要素のあとのカンマは読み飛ばす（JSONC）
//! - JSON5 の、引用符のないキーと単引用符の文字列も読む。数や `true` などの値は、区切りまでの文字をまとめて 1 つの
//!   値にする（中身は確かめない）
//! - 1 つのテキストに根の値がいくつも並んでいてもよい。経路は、それぞれの根から数える
//! - 壊れた JSON（思わない字・閉じていない文字列・合わない括弧）でも止めない。壊れた所で読むのをやめ、それより前に
//!   始まった値だけを持つ。閉じていない値は、壊れた所（テキストの終わりで閉じていなければ終わり）で閉じる
//! - 入れ子は再帰でなく、自前の積み上げで追う（深い入れ子でもスタックを使い切らない）
//!
//! オブジェクトのメンバーの値の範囲は、キーの頭から始める。カーソルがキーの上と、キーと値の間にあるときも、そのキーまでを
//! 経路にするため。範囲は終わりを含まない（カーソルの下の文字が値の中にあるか）。
//!
//! キーは本文の文字なので、`JsonOutline` の `Debug` は値の数だけを出す。

use std::ops::{ControlFlow, Range};

/// 経路の 1 段
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonStep {
    /// オブジェクトのキー（エスケープを解き、制御文字は空白にしたもの）
    Key(String),
    /// 配列の番号（0 から）
    Index(usize),
}

/// 値の範囲の表（[`JsonOutline::scan`] が作る）
#[derive(Clone, Default, PartialEq, Eq)]
pub struct JsonOutline {
    /// 範囲の頭の順（前から順に走査して足すので、親は子より前にある）
    values: Vec<Value>,
}

/// キーを出さない（本文の文字なので）
impl std::fmt::Debug for JsonOutline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JsonOutline({} values)", self.values.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Value {
    range: Range<usize>,
    place: Place,
}

/// 値の置き場所
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// 根の値
    Root,
    /// オブジェクトのメンバーか、配列の要素
    Child { parent: usize, step: JsonStep },
}

impl JsonOutline {
    /// テキスト全体を走査して表を作る（total function。壊れた JSON でも、壊れた所より前の値の表を返す）
    #[must_use]
    pub fn scan(text: &str) -> Self {
        Scanner {
            text,
            at: 0,
            values: Vec::new(),
            open: Vec::new(),
        }
        .run()
    }

    /// `offset`（UTF-8 のバイトオフセット）の文字を含む、いちばん内側の値までの経路（根から順）。
    ///
    /// 根の値の外・根の値そのものの上（根のオブジェクトの括弧の上など）・壊れた所より後ろでは空
    #[must_use]
    pub fn path_at(&self, offset: usize) -> Vec<JsonStep> {
        // 前に始まった値のうち最後のものから親をたどり、`offset` を含むいちばん内側の値を探す
        let mut at = self
            .values
            .partition_point(|value| value.range.start <= offset)
            .checked_sub(1);
        while let Some(index) = at {
            let value = &self.values[index];
            if value.range.contains(&offset) {
                break;
            }
            at = value.parent();
        }
        let mut steps = Vec::new();
        while let Some(Value {
            place: Place::Child { parent, step },
            ..
        }) = at.and_then(|index| self.values.get(index))
        {
            steps.push(step.clone());
            at = Some(*parent);
        }
        steps.reverse();
        steps
    }
}

impl Value {
    fn parent(&self) -> Option<usize> {
        match self.place {
            Place::Root => None,
            Place::Child { parent, .. } => Some(parent),
        }
    }
}

/// 字句
enum Token {
    Open(Bracket),
    Close(Bracket),
    Colon,
    Comma,
    /// 引用符で囲んだ文字列（引用符を含む範囲）
    Quoted(Range<usize>),
    /// 引用符のない字の並び（数・`true`・JSON5 のキーなど）
    Bare(Range<usize>),
    /// 閉じていない文字列（行の終わりかテキストの終わりまでに閉じない）
    Unclosed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bracket {
    /// `{` `}`
    Curly,
    /// `[` `]`
    Square,
}

/// 開いている値（オブジェクトか配列）と、次に来てよいもの
enum Frame {
    Object {
        value: usize,
        expect: ObjectExpect,
    },
    Array {
        value: usize,
        count: usize,
        expect: ArrayExpect,
    },
}

enum ObjectExpect {
    /// キーか `}`（開いた直後と、カンマのあと。最後のカンマを許す）
    Key,
    /// キーのあとの `:`
    Colon(Member),
    /// `:` のあとの値
    Value(Member),
    /// 値のあとのカンマか `}`
    Comma,
}

/// 読んだキー（値の範囲はキーの頭から始める）
struct Member {
    start: usize,
    key: String,
}

#[derive(Clone, Copy)]
enum ArrayExpect {
    /// 値か `]`（開いた直後と、カンマのあと。最後のカンマを許す）
    Value,
    /// 値のあとのカンマか `]`
    Comma,
}

struct Scanner<'a> {
    text: &'a str,
    /// 次に読むバイト（いつも文字の境目）
    at: usize,
    values: Vec<Value>,
    open: Vec<Frame>,
}

impl Scanner<'_> {
    fn run(mut self) -> JsonOutline {
        let end = loop {
            self.skip_trivia();
            let start = self.at;
            let Some(token) = self.token() else {
                break self.text.len();
            };
            if self.take(start, token).is_break() {
                break start;
            }
        };
        for frame in self.open.drain(..) {
            let value = match frame {
                Frame::Object { value, .. } | Frame::Array { value, .. } => value,
            };
            self.values[value].range.end = end;
        }
        JsonOutline {
            values: self.values,
        }
    }

    /// `start` から始まる字句を受ける。壊れていたら `Break`（開いている値は、呼んだ側が `start` で閉じる）
    fn take(&mut self, start: usize, token: Token) -> ControlFlow<()> {
        let Some(frame) = self.open.pop() else {
            return self.begin(start, Place::Root, &token);
        };
        match frame {
            Frame::Array {
                value,
                count,
                expect,
            } => match (expect, token) {
                (_, Token::Close(Bracket::Square)) => self.close(value),
                (ArrayExpect::Comma, Token::Comma) => {
                    self.open.push(Frame::Array {
                        value,
                        count,
                        expect: ArrayExpect::Value,
                    });
                    ControlFlow::Continue(())
                }
                (ArrayExpect::Value, token) => {
                    self.open.push(Frame::Array {
                        value,
                        count: count + 1,
                        expect: ArrayExpect::Comma,
                    });
                    let place = Place::Child {
                        parent: value,
                        step: JsonStep::Index(count),
                    };
                    self.begin(start, place, &token)
                }
                (ArrayExpect::Comma, _) => self.broken(value, start),
            },
            Frame::Object { value, expect } => match (expect, token) {
                (ObjectExpect::Key | ObjectExpect::Comma, Token::Close(Bracket::Curly)) => {
                    self.close(value)
                }
                (ObjectExpect::Key, Token::Quoted(range)) => {
                    let key = unquote(self.text.get(range).unwrap_or_default());
                    self.expect_in_object(value, ObjectExpect::Colon(Member { start, key }))
                }
                (ObjectExpect::Key, Token::Bare(range)) => {
                    let key = self.text.get(range).unwrap_or_default().to_string();
                    self.expect_in_object(value, ObjectExpect::Colon(Member { start, key }))
                }
                (ObjectExpect::Colon(member), Token::Colon) => {
                    self.expect_in_object(value, ObjectExpect::Value(member))
                }
                (ObjectExpect::Value(member), token) => {
                    self.open.push(Frame::Object {
                        value,
                        expect: ObjectExpect::Comma,
                    });
                    let place = Place::Child {
                        parent: value,
                        step: JsonStep::Key(member.key),
                    };
                    self.begin(member.start, place, &token)
                }
                (ObjectExpect::Comma, Token::Comma) => {
                    self.expect_in_object(value, ObjectExpect::Key)
                }
                (_, _) => self.broken(value, start),
            },
        }
    }

    /// 値を 1 つ始める（`start` は範囲の頭。メンバーならキーの頭）。値の頭になれない字句なら `Break`
    fn begin(&mut self, start: usize, place: Place, token: &Token) -> ControlFlow<()> {
        let value = self.values.len();
        match token {
            Token::Open(bracket) => {
                // 終わりは閉じたときに決める
                self.values.push(Value {
                    range: start..start,
                    place,
                });
                self.open.push(match bracket {
                    Bracket::Curly => Frame::Object {
                        value,
                        expect: ObjectExpect::Key,
                    },
                    Bracket::Square => Frame::Array {
                        value,
                        count: 0,
                        expect: ArrayExpect::Value,
                    },
                });
                ControlFlow::Continue(())
            }
            Token::Quoted(_) | Token::Bare(_) => {
                self.values.push(Value {
                    range: start..self.at,
                    place,
                });
                ControlFlow::Continue(())
            }
            Token::Close(_) | Token::Colon | Token::Comma | Token::Unclosed => {
                ControlFlow::Break(())
            }
        }
    }

    fn expect_in_object(&mut self, value: usize, expect: ObjectExpect) -> ControlFlow<()> {
        self.open.push(Frame::Object { value, expect });
        ControlFlow::Continue(())
    }

    /// 開いている値を、今読んだ閉じ括弧のあとで閉じる
    fn close(&mut self, value: usize) -> ControlFlow<()> {
        self.values[value].range.end = self.at;
        ControlFlow::Continue(())
    }

    /// 開いている値を、壊れた所 `start` で閉じて、読むのをやめる
    fn broken(&mut self, value: usize, start: usize) -> ControlFlow<()> {
        self.values[value].range.end = start;
        ControlFlow::Break(())
    }

    /// 空白とコメントを読み飛ばす
    fn skip_trivia(&mut self) {
        loop {
            let rest = self.rest();
            if rest.starts_with("//") {
                self.at += rest.find('\n').unwrap_or(rest.len());
            } else if let Some(body) = rest.strip_prefix("/*") {
                // 閉じていなければ終わりまで
                self.at += body.find("*/").map_or(rest.len(), |end| end + 4);
            } else if let Some(space) = rest.chars().next().filter(|&ch| is_space(ch)) {
                self.at += space.len_utf8();
            } else {
                break;
            }
        }
    }

    fn rest(&self) -> &str {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// 次の字句（テキストの終わりなら `None`）
    fn token(&mut self) -> Option<Token> {
        let start = self.at;
        let first = self.rest().chars().next()?;
        self.at += first.len_utf8();
        Some(match first {
            '{' => Token::Open(Bracket::Curly),
            '}' => Token::Close(Bracket::Curly),
            '[' => Token::Open(Bracket::Square),
            ']' => Token::Close(Bracket::Square),
            ':' => Token::Colon,
            ',' => Token::Comma,
            '"' | '\'' => self.quoted(start, first),
            _ => {
                self.bare();
                Token::Bare(start..self.at)
            }
        })
    }

    /// 引用符 `quote` の文字列の続きを読む。`\` の次の 1 字は閉じる引用符にしない（JSON5 の行の続きの `\` と改行も）。
    /// 行の終わりかテキストの終わりまでに閉じなければ [`Token::Unclosed`]
    fn quoted(&mut self, start: usize, quote: char) -> Token {
        let mut chars = self.rest().char_indices();
        while let Some((offset, ch)) = chars.next() {
            if ch == '\\' {
                chars.next();
            } else if ch == quote {
                self.at += offset + ch.len_utf8();
                return Token::Quoted(start..self.at);
            } else if ch == '\n' {
                return Token::Unclosed;
            }
        }
        Token::Unclosed
    }

    /// 引用符のない字の並びの続きを読む（空白・区切りの記号・引用符・コメントの頭の手前まで）
    fn bare(&mut self) {
        loop {
            let rest = self.rest();
            let Some(ch) = rest.chars().next() else {
                break;
            };
            let ends = is_space(ch)
                || matches!(ch, '{' | '}' | '[' | ']' | ':' | ',' | '"' | '\'')
                || rest.starts_with("//")
                || rest.starts_with("/*");
            if ends {
                break;
            }
            self.at += ch.len_utf8();
        }
    }
}

/// JSON5 の空白（Unicode の空白と、BOM）
fn is_space(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

/// 引用符で囲んだ文字列（引用符を含む）の中身。エスケープを解き、制御文字は空白にする（経路は 1 行で出すため）。
/// 知らないエスケープは、`\` を外した字にする（JSON5 と同じ）
fn unquote(raw: &str) -> String {
    let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or_default();
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            text.push(ch);
            continue;
        }
        match chars.next() {
            // JSON5 の行の続き
            Some('\n') | None => {}
            Some('u') => {
                let decoded = escaped_unicode(&mut chars);
                text.push(decoded.unwrap_or('u'));
            }
            Some('x') => {
                let decoded = hex(&mut chars, 2).and_then(char::from_u32);
                text.push(decoded.unwrap_or('x'));
            }
            Some('n' | 'r' | 't' | 'b' | 'f' | 'v' | '0') => text.push(' '),
            Some(other) => text.push(other),
        }
    }
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// `\u` のあとの 4 桁（と、サロゲートの組なら続く `\uXXXX`）の字。4 桁の 16 進数でなければ `None`（何も読まない）。
/// 組にならないサロゲートは U+FFFD
fn escaped_unicode(chars: &mut std::str::Chars<'_>) -> Option<char> {
    let code = hex(chars, 4)?;
    if !(0xD800..0xDC00).contains(&code) {
        return Some(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    let mut ahead = chars.clone();
    let low = (ahead.next() == Some('\\') && ahead.next() == Some('u'))
        .then(|| hex(&mut ahead, 4))
        .flatten()
        .filter(|low| (0xDC00..0xE000).contains(low));
    let Some(low) = low else {
        return Some(char::REPLACEMENT_CHARACTER);
    };
    *chars = ahead;
    char::from_u32(0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00))
}

/// 続く `digits` 字の 16 進数。足りなければ `None`（何も読まない）
fn hex(chars: &mut std::str::Chars<'_>, digits: usize) -> Option<u32> {
    let text = chars.as_str();
    let head = text.get(..digits)?;
    if !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let code = u32::from_str_radix(head, 16).ok()?;
    *chars = text.get(digits..).unwrap_or_default().chars();
    Some(code)
}

#[cfg(test)]
mod tests;
