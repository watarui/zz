//! 表の絞り込み（条件に合う行だけを見せる）。
//!
//! 条件は 1 行の文字列で書く（Parse, Don't Validate: 入力欄の文字列を [`Filter`] に直してから使う）。
//! どんな文字列も条件として読める（total function）ので、打っている途中でもエラーにならない。
//!
//! ```text
//! tokyo           どこかの列に tokyo を含む
//! 3:tokyo         3 列目に tokyo を含む
//! City:tokyo      見出しが City の列に tokyo を含む
//! City=Tokyo      値が Tokyo に等しい（!= は等しくない）
//! Value>=100      数として比べる（> >= < <=）
//! -draft          draft を含まない（- は列を指定した条件にも付けられる）
//! "new york"      空白を含む語はクォートで囲む（列名も: "Unit price">100）
//! ```
//!
//! 語を空白で並べると、すべてに合う行だけになる（AND）。大文字と小文字は区別しない。
//! 列は見出しの名前か番号（1 始まり）で指す。どの列にも当たらなければ、語そのものを探す
//! （`12:30` や `a=b` のような値をそのまま探せるように）。

use std::borrow::Cow;
use std::cmp::Ordering;

use super::{CellPos, Sheet, measure};

/// 解析済みの絞り込みの条件。語が 1 つもなければ、すべての行に合う
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    terms: Vec<Term>,
}

/// 条件の語 1 つ
#[derive(Debug, Clone, PartialEq)]
struct Term {
    negated: bool,
    /// 語そのもの（小文字。クォートは外してある）。列を指していない・指した列がないときに探す
    literal: String,
    /// `列 演算子 値` の形に読めるとき
    scoped: Option<Scoped>,
}

#[derive(Debug, Clone, PartialEq)]
struct Scoped {
    /// 列の名前か番号（小文字。前後の空白は除く）
    column: String,
    operator: Operator,
    /// 比べる値（小文字）
    operand: String,
    /// 比べる値が数として読めるなら、その数
    number: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Contains,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Operator {
    /// `rest` の先頭にある演算子と、その長さ。長いもの（`>=` など）を先に見る
    fn leading(rest: &str) -> Option<(Self, usize)> {
        const TABLE: [(&str, Operator); 7] = [
            ("!=", Operator::NotEqual),
            (">=", Operator::GreaterOrEqual),
            ("<=", Operator::LessOrEqual),
            (":", Operator::Contains),
            ("=", Operator::Equal),
            (">", Operator::Greater),
            ("<", Operator::Less),
        ];
        TABLE
            .into_iter()
            .find(|(symbol, _)| rest.starts_with(symbol))
            .map(|(symbol, operator)| (operator, symbol.len()))
    }
}

impl Filter {
    /// 入力欄の文字列を条件に直す
    #[must_use]
    pub fn parse(query: &str) -> Self {
        let mut terms = Vec::new();
        let mut rest = query.trim_start();
        while !rest.is_empty() {
            let (term, tail) = Term::parse(rest);
            terms.extend(term);
            rest = tail.trim_start();
        }
        Self { terms }
    }

    /// 条件がない（すべての行を見せる）
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// 条件に合う行（昇順）。`header` は見出しの行で、列の名前はそこから読む。見出しの行そのものは調べない
    #[must_use]
    pub fn rows(&self, sheet: &Sheet, text: &str, header: Option<usize>) -> Vec<usize> {
        let tests: Vec<Test<'_>> = self
            .terms
            .iter()
            .map(|term| term.bind(sheet, text, header))
            .collect();
        (0..sheet.row_count())
            .filter(|&row| Some(row) != header)
            .filter(|&row| tests.iter().all(|test| test.matches(sheet, text, row)))
            .collect()
    }

    /// 「`column` 列目（0 始まり）の値が `value` に等しい」という条件の文字列（セルの値から絞り込むとき）
    #[must_use]
    pub fn query_for(column: usize, value: &str) -> String {
        let number = column + 1;
        let line = value.lines().next().unwrap_or_default();
        if line.len() == value.len() && !value.contains('"') {
            format!("{number}=\"{value}\"")
        } else {
            // クォートや改行は条件に書けないので、書けるところまでを「含む」で探す
            let head = line.split('"').next().unwrap_or_default();
            format!("{number}:\"{head}\"")
        }
    }
}

impl Term {
    /// `rest`（空白で始まらない）の先頭の語を読む。語と、残りを返す
    fn parse(rest: &str) -> (Option<Self>, &str) {
        let (negated, body) = match rest.strip_prefix('-') {
            Some(body) if body.starts_with(|ch: char| !ch.is_whitespace()) => (true, body),
            _ => (false, rest),
        };
        let mut literal = String::new();
        // 演算子の位置（`literal` の中の、演算子の前と後ろ）
        let mut split: Option<(usize, usize, Operator)> = None;
        let mut in_quotes = false;
        let mut end = body.len();
        let mut chars = body.char_indices();
        while let Some((at, ch)) = chars.next() {
            if ch == '"' {
                in_quotes = !in_quotes;
                continue;
            }
            if !in_quotes && ch.is_whitespace() {
                end = at;
                break;
            }
            let operator = (!in_quotes && split.is_none() && !literal.is_empty())
                .then(|| Operator::leading(body.get(at..).unwrap_or_default()))
                .flatten();
            let Some((operator, len)) = operator else {
                literal.extend(ch.to_lowercase());
                continue;
            };
            let symbol = body.get(at..at + len).unwrap_or_default();
            let before = literal.len();
            literal.push_str(symbol);
            split = Some((before, literal.len(), operator));
            // 演算子は ASCII なので、2 文字なら 1 文字だけ読み飛ばす
            if len > 1 {
                chars.next();
            }
        }
        let tail = body.get(end..).unwrap_or_default();
        let scoped = split.and_then(|(before, after, operator)| {
            let column = literal.get(..before)?.trim();
            let operand = literal.get(after..)?;
            (!column.is_empty()).then(|| Scoped {
                column: column.to_string(),
                operator,
                operand: operand.to_string(),
                number: measure::number(operand),
            })
        });
        let term = (!literal.is_empty()).then_some(Self {
            negated,
            literal,
            scoped,
        });
        (term, tail)
    }

    /// 列の名前・番号を、この表の列に当てる
    fn bind(&self, sheet: &Sheet, text: &str, header: Option<usize>) -> Test<'_> {
        let scoped = self.scoped.as_ref().and_then(|scoped| {
            let column = resolve(&scoped.column, sheet, text, header)?;
            Some((column, scoped))
        });
        Test {
            negated: self.negated,
            literal: &self.literal,
            scoped,
        }
    }
}

/// 列の名前か番号から、列の位置（0 始まり）を決める。見出しの名前を先に見る
fn resolve(column: &str, sheet: &Sheet, text: &str, header: Option<usize>) -> Option<usize> {
    let named = header.and_then(|row| {
        (0..sheet.row_len(row)).find(|&index| {
            let name = sheet.value(text, CellPos::new(row, index));
            equals_ignore_case(name.trim(), column)
        })
    });
    named.or_else(|| {
        let number: usize = column.parse().ok()?;
        number
            .checked_sub(1)
            .filter(|&index| index < sheet.column_count())
    })
}

/// 表の列に当てた条件の語
struct Test<'a> {
    negated: bool,
    literal: &'a str,
    scoped: Option<(usize, &'a Scoped)>,
}

impl Test<'_> {
    fn matches(&self, sheet: &Sheet, text: &str, row: usize) -> bool {
        let matched = match self.scoped {
            Some((column, scoped)) => scoped.accepts(&sheet.value(text, CellPos::new(row, column))),
            None => (0..sheet.row_len(row)).any(|column| {
                contains_ignore_case(&sheet.value(text, CellPos::new(row, column)), self.literal)
            }),
        };
        matched != self.negated
    }
}

impl Scoped {
    fn accepts(&self, value: &str) -> bool {
        let ordering = || self.compare(value);
        match self.operator {
            Operator::Contains => contains_ignore_case(value, &self.operand),
            Operator::Equal => ordering() == Some(Ordering::Equal),
            Operator::NotEqual => ordering() != Some(Ordering::Equal),
            Operator::Less => ordering() == Some(Ordering::Less),
            Operator::LessOrEqual => {
                matches!(ordering(), Some(Ordering::Less | Ordering::Equal))
            }
            Operator::Greater => ordering() == Some(Ordering::Greater),
            Operator::GreaterOrEqual => {
                matches!(ordering(), Some(Ordering::Greater | Ordering::Equal))
            }
        }
    }

    /// セルの値を、比べる値と比べる。どちらも数なら数として、比べる値が数でなければ文字列として。
    /// 数と比べるのに値が数でなければ、比べられない（`None`。大小の条件には合わない）
    fn compare(&self, value: &str) -> Option<Ordering> {
        match (self.number, measure::number(value)) {
            (Some(operand), Some(number)) => Some(number.total_cmp(&operand)),
            (Some(_), None) => None,
            (None, _) => Some(lowercase(value).as_ref().cmp(self.operand.as_str())),
        }
    }
}

fn lowercase(value: &str) -> Cow<'_, str> {
    if value.chars().any(char::is_uppercase) {
        Cow::Owned(value.to_lowercase())
    } else {
        Cow::Borrowed(value)
    }
}

/// 大文字と小文字を区別せずに等しいか（`lower` は小文字にしてある）
fn equals_ignore_case(value: &str, lower: &str) -> bool {
    lowercase(value) == lower
}

/// 大文字と小文字を区別せずに含むか（`needle` は小文字にしてある）。
/// ASCII だけの語なら、値の写しを作らずに探す（行の数 × 列の数だけ呼ばれるため）
fn contains_ignore_case(value: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.is_ascii() {
        return value
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()));
    }
    lowercase(value).contains(needle)
}

#[cfg(test)]
mod tests {
    use super::super::Delimiter;
    use super::*;
    use proptest::prelude::*;

    const TEXT: &str = "City,Unit price,Note\n\
        Tokyo,120,capital\n\
        Osaka,80,\n\
        New York,300,\"big, apple\"\n\
        tokyo bay,abc,12:30\n";

    /// 条件に合う行（見出しは 0 行目）
    fn rows(query: &str) -> Vec<usize> {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        Filter::parse(query).rows(&sheet, TEXT, Some(0))
    }

    #[test]
    fn 条件がなければすべての行() {
        assert!(Filter::parse("").is_empty());
        assert!(Filter::parse("   ").is_empty());
        assert!(Filter::parse("\"\"").is_empty());
        assert_eq!(rows(""), [1, 2, 3, 4]);
    }

    #[test]
    fn どこかの列に含む行() {
        assert_eq!(rows("tokyo"), [1, 4], "大文字と小文字は区別しない");
        assert_eq!(rows("APPLE"), [3]);
        assert_eq!(rows("0"), [1, 2, 3, 4]);
        assert_eq!(rows("none"), Vec::<usize>::new());
    }

    #[test]
    fn 見出しの行は調べない() {
        assert_eq!(rows("city"), Vec::<usize>::new());
    }

    #[test]
    fn 語を並べるとすべてに合う行() {
        assert_eq!(rows("tokyo capital"), [1]);
        assert_eq!(rows("tokyo -capital"), [4]);
        assert_eq!(rows("-tokyo"), [2, 3]);
    }

    #[test]
    fn 空白を含む語はクォートで囲む() {
        assert_eq!(rows("\"new york\""), [3]);
        assert_eq!(rows("new york"), [3]);
        assert_eq!(rows("\"york new\""), Vec::<usize>::new());
        // 閉じていなければ、末尾までが 1 つの語
        assert_eq!(rows("\"big, app"), [3]);
    }

    #[test]
    fn 列を名前か番号で指す() {
        assert_eq!(rows("city:tokyo"), [1, 4]);
        assert_eq!(rows("1:tokyo"), [1, 4]);
        assert_eq!(rows("3:tokyo"), Vec::<usize>::new());
        assert_eq!(rows("\"unit price\":8"), [2]);
        assert_eq!(rows("-city:tokyo"), [2, 3]);
    }

    #[test]
    fn 等しいかどうか() {
        assert_eq!(rows("city=tokyo"), [1]);
        assert_eq!(rows("city!=tokyo"), [2, 3, 4]);
        assert_eq!(rows("city=\"new york\""), [3]);
        // 数は数として比べる
        assert_eq!(rows("2=120.0"), [1]);
        // 空の値
        assert_eq!(rows("note="), [2]);
        assert_eq!(rows("note!="), [1, 3, 4]);
    }

    #[test]
    fn 数の大小で比べる() {
        assert_eq!(rows("2>100"), [1, 3]);
        assert_eq!(rows("2>=120"), [1, 3]);
        assert_eq!(rows("2<120"), [2]);
        assert_eq!(rows("2<=120"), [1, 2]);
        assert_eq!(rows("\"unit price\">100"), [1, 3]);
        // 数でない値（abc）は、数との大小の条件に合わない
        assert_eq!(rows("2<1000"), [1, 2, 3]);
        // 比べる値が数でなければ、文字列として比べる
        assert_eq!(rows("city<p"), [2, 3]);
    }

    #[test]
    fn 列に当たらなければ語そのものを探す() {
        assert_eq!(rows("12:30"), [4]);
        assert_eq!(rows("nocolumn:tokyo"), Vec::<usize>::new());
        assert_eq!(rows(":30"), [4]);
        assert_eq!(rows("99:x"), Vec::<usize>::new());
        // `-` だけは語
        assert_eq!(rows("-"), Vec::<usize>::new());
    }

    #[test]
    fn 見出しがなければ番号だけで指す() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let filter = Filter::parse("1:tokyo");
        assert_eq!(filter.rows(&sheet, TEXT, None), [1, 4]);
        let filter = Filter::parse("city:tokyo");
        assert_eq!(filter.rows(&sheet, TEXT, None), Vec::<usize>::new());
    }

    #[test]
    fn 日本語も探せる() {
        let text = "名前,住所\n山田,東京都\n佐藤,大阪府\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let rows = |query: &str| Filter::parse(query).rows(&sheet, text, Some(0));
        assert_eq!(rows("東京"), [1]);
        assert_eq!(rows("住所:大阪"), [2]);
        assert_eq!(rows("名前=山田"), [1]);
    }

    #[test]
    fn セルの値から条件を作る() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let rows = |column: usize, value: &str| {
            Filter::parse(&Filter::query_for(column, value)).rows(&sheet, TEXT, Some(0))
        };
        assert_eq!(Filter::query_for(0, "Tokyo"), "1=\"Tokyo\"");
        assert_eq!(rows(0, "Tokyo"), [1]);
        assert_eq!(rows(0, "New York"), [3]);
        assert_eq!(rows(2, "big, apple"), [3]);
        assert_eq!(rows(2, ""), [2]);
        // クォートや改行を含む値は、書けるところまでを「含む」で探す
        assert_eq!(Filter::query_for(1, "a\"b"), "2:\"a\"");
        assert_eq!(Filter::query_for(1, "l1\nl2"), "2:\"l1\"");
    }

    proptest! {
        #[test]
        fn どんな文字列も条件として読める(query in "\\PC{0,40}", text in "[a-c,\"\n]{0,40}") {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let rows = Filter::parse(&query).rows(&sheet, &text, Some(0));
            prop_assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
            prop_assert!(rows.iter().all(|&row| row != 0 && row < sheet.row_count()));
        }

        #[test]
        fn 打ち消すと残りの行になる(word in "[a-c]{1,2}", text in "[a-c,\n]{0,40}") {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let matched = Filter::parse(&word).rows(&sheet, &text, None);
            let rest = Filter::parse(&format!("-{word}")).rows(&sheet, &text, None);
            let mut all: Vec<usize> = matched.iter().chain(&rest).copied().collect();
            all.sort_unstable();
            prop_assert_eq!(all, (0..sheet.row_count()).collect::<Vec<_>>());
        }
    }
}
