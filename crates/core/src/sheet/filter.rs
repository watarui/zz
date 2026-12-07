//! 表の絞り込み（条件に合う行だけを見せる）。
//!
//! 条件は 1 行の文字列で書く（Parse, Don't Validate: 入力欄の文字列を [`Filter`] に直してから使う）。
//! どんな文字列も条件として読める（total function）ので、打っている途中でもエラーにならない
//! （正規表現が正しくないときだけ、その語はどの行にも合わず、[`Filter::error`] で知らせる）。
//!
//! ```text
//! tokyo           どこかの列に tokyo を含む
//! C:tokyo         C 列（3 列目）に tokyo を含む
//! City:tokyo      見出しが City の列に tokyo を含む
//! City=Tokyo      値が Tokyo に等しい（!= は等しくない）
//! Value>=100      数として比べる（> >= < <=）
//! -draft          draft を含まない（- は列を指定した条件にも付けられる）
//! "new york"      空白を含む語はクォートで囲む（列名も: "Unit price">100）
//! /^h\d+$/        正規表現（/ で囲む。中には空白も書ける。City:/^to/ のように列も指せる）
//! a b OR c        a と b の両方を含む行か、c を含む行（OR は | とも書ける）
//! ```
//!
//! 語を空白で並べると、すべてに合う行だけになる（AND）。`OR` は AND より弱く結び付く（`a b OR c` は
//! `(a b) OR c`）。大文字と小文字は区別しない。列は見出しの名前か、表の上に出す列の名前（`A` `B` … `AA`。
//! [`super::a1`]）で指す。両方に当たるなら見出しの名前を先に見る。どの列にも当たらなければ、語そのものを探す
//! （`12:30` や `1+1=2` のような値をそのまま探せるように）。

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;

use regex::{Regex, RegexBuilder};

use super::a1::{column_label, parse_column_label};
use super::{CellPos, Sheet, measure};
use crate::i18n::Message;

/// 正規表現の大きさの上限（打ち間違いで重い正規表現を作らないように）
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// 解析済みの絞り込みの条件。`OR` で分けた組のどれかに合えば、その行を見せる。
/// 語が 1 つもなければ、すべての行に合う
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// 組ごとの語（組の中は AND）。空の組は持たない
    groups: Vec<Vec<Term>>,
}

/// 条件の誤り
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterError {
    /// 正しくない正規表現（`/` の中身）
    InvalidRegex(String),
}

impl FilterError {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::InvalidRegex(pattern) => {
                crate::message!("Invalid regular expression: /{}/", pattern)
            }
        }
    }
}

/// 英語の文
impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// 条件の語 1 つ
#[derive(Debug, Clone)]
struct Term {
    negated: bool,
    /// 語そのもの。列を指していない・指した列がないときに探す
    literal: FilterPattern,
    /// `列 演算子 値` の形に読めるとき
    scoped: Option<Scoped>,
}

#[derive(Debug, Clone)]
struct Scoped {
    /// 見出しの名前か列の名前（小文字。前後の空白は除く）
    column: String,
    operator: Operator,
    operand: FilterPattern,
    /// 比べる値が数として読めるなら、その数
    number: Option<f64>,
}

/// 探すもの
#[derive(Debug, Clone)]
enum FilterPattern {
    /// 文字列（小文字にしてある）
    Text(String),
    /// 正規表現（大文字と小文字は区別しない）
    Regex(Regex),
    /// 正しくない正規表現。どの値にも合わない
    Invalid(String),
}

impl FilterPattern {
    /// 語の生の文字列から作る。`regex` は `/` で囲んだ正規表現として書かれていたときの中身
    fn new(raw: &str, regex: Option<&str>) -> Self {
        match regex {
            Some(body) => RegexBuilder::new(body)
                .case_insensitive(true)
                .size_limit(REGEX_SIZE_LIMIT)
                .build()
                .map_or_else(|_| Self::Invalid(body.to_string()), Self::Regex),
            None => Self::Text(lowercase(raw).into_owned()),
        }
    }

    /// 値の中にあるか
    fn found_in(&self, value: &str) -> bool {
        match self {
            Self::Text(needle) => contains_ignore_case(value, needle),
            Self::Regex(regex) => regex.is_match(value),
            Self::Invalid(_) => false,
        }
    }

    fn error(&self) -> Option<FilterError> {
        match self {
            Self::Invalid(pattern) => Some(FilterError::InvalidRegex(pattern.clone())),
            Self::Text(_) | Self::Regex(_) => None,
        }
    }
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

/// `OR` を表す語か（大文字の `OR` か `|`。小文字の or は語として探す）
fn is_or(word: &str) -> bool {
    word == "OR" || word == "|"
}

impl Filter {
    /// 入力欄の文字列を条件に直す
    #[must_use]
    pub fn parse(query: &str) -> Self {
        let mut groups = Vec::new();
        let mut group = Vec::new();
        let mut rest = query.trim_start();
        while !rest.is_empty() {
            let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            if is_or(rest.get(..word_end).unwrap_or_default()) {
                groups.push(std::mem::take(&mut group));
                rest = rest.get(word_end..).unwrap_or_default().trim_start();
                continue;
            }
            let (term, tail) = Term::parse(rest);
            group.extend(term);
            rest = tail.trim_start();
        }
        groups.push(group);
        groups.retain(|group| !group.is_empty());
        Self { groups }
    }

    /// 条件がない（すべての行を見せる）
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// 条件の誤り（正しくない正規表現）。いちばん初めのものだけ
    #[must_use]
    pub fn error(&self) -> Option<FilterError> {
        self.groups.iter().flatten().find_map(|term| {
            term.literal.error().or_else(|| {
                term.scoped
                    .as_ref()
                    .and_then(|scoped| scoped.operand.error())
            })
        })
    }

    /// 条件に合う行（昇順）。`header` は見出しの行で、列の名前はそこから読む。見出しの行そのものは調べない
    #[must_use]
    pub fn rows(&self, sheet: &Sheet, text: &str, header: Option<usize>) -> Vec<usize> {
        let groups: Vec<Vec<Test<'_>>> = self
            .groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|term| term.bind(sheet, text, header))
                    .collect()
            })
            .collect();
        (0..sheet.row_count())
            .filter(|&row| Some(row) != header)
            .filter(|&row| {
                groups.is_empty()
                    || groups
                        .iter()
                        .any(|tests| tests.iter().all(|test| test.matches(sheet, text, row)))
            })
            .collect()
    }

    /// 「セル `cell` の値に等しい」という条件の文字列（セルの値から絞り込むとき）。`header` は見出しの行。
    ///
    /// 列は列の名前（`B`）で書く。ただ、列は見出しの名前を先に見て決めるので、ほかの列の見出しの名前が `B` だと、
    /// 列の名前ではその列を指してしまう。作った条件を読み直して同じ列に戻らなければ、見出しの名前で書く。
    /// どちらでもその列を指せなければ `None`（並べ替えの [`super::sort_query::query_for`] と同じ確かめ方）
    #[must_use]
    pub fn query_for(
        sheet: &Sheet,
        text: &str,
        header: Option<usize>,
        cell: CellPos,
    ) -> Option<String> {
        let condition = condition(&sheet.value(text, cell));
        let name = header.and_then(|row| {
            let name = sheet.value(text, CellPos::new(row, cell.column));
            column_word(name.trim())
        });
        [Some(column_label(cell.column)), name]
            .into_iter()
            .flatten()
            .map(|column| format!("{column}{condition}"))
            .find(|query| Self::parse(query).only_column(sheet, text, header) == Some(cell.column))
    }

    /// 否定でない語が 1 つだけで、列を指していれば、その列（作った条件を読み直して確かめるため）
    fn only_column(&self, sheet: &Sheet, text: &str, header: Option<usize>) -> Option<usize> {
        let [group] = self.groups.as_slice() else {
            return None;
        };
        let [term] = group.as_slice() else {
            return None;
        };
        if term.negated {
            return None;
        }
        resolve(&term.scoped.as_ref()?.column, sheet, text, header)
    }
}

/// 見出しの名前を、条件の列の語として書く。英字・数字・`_` だけならそのまま、ほかの文字（空白・演算子・`-` など）が
/// あればクォートで囲む。空の名前と、クォートか改行を含む名前（入力欄は 1 行）は書けない
fn column_word(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['"', '\n', '\r']) {
        return None;
    }
    let plain = name.chars().all(|ch| ch.is_alphanumeric() || ch == '_');
    Some(if plain {
        name.to_string()
    } else {
        format!("\"{name}\"")
    })
}

/// 値に等しいことを表す、条件の列より後ろの部分（`="Tokyo"`）。クォートや改行は条件に書けないので、そのときは
/// 書けるところまでを「含む」で探す（`:"a"`）
fn condition(value: &str) -> String {
    let line = value.lines().next().unwrap_or_default();
    if line.len() == value.len() && !value.contains('"') {
        format!("=\"{value}\"")
    } else {
        let head = line.split('"').next().unwrap_or_default();
        format!(":\"{head}\"")
    }
}

/// 語を読みながら、正規表現として書かれた部分を覚えておく
#[derive(Default)]
struct Scan {
    /// 語の生の文字列（クォートは外す。大文字と小文字はそのまま）
    raw: String,
    /// 演算子の位置（`raw` の中の、演算子の前と後ろ）
    split: Option<(usize, usize, Operator)>,
    /// `/` で囲んだ正規表現の、`raw` の中の範囲（両端の `/` を含む）
    regex: Option<(usize, usize)>,
}

impl Scan {
    /// 今の部分（演算子の後ろか、語の初め）が、まだ 1 文字もないか
    fn at_segment_start(&self) -> bool {
        let start = self.split.map_or(0, |(_, after, _)| after);
        self.raw.len() == start
    }

    /// `from` から終わりまでが、`/` で囲んだ正規表現だけなら、その中身
    fn regex_body(&self, from: usize) -> Option<&str> {
        let (start, end) = self.regex?;
        (start == from && end == self.raw.len() && end >= start + 2)
            .then(|| self.raw.get(start + 1..end - 1))
            .flatten()
    }
}

impl Term {
    /// `rest`（空白で始まらない）の先頭の語を読む。語と、残りを返す
    fn parse(rest: &str) -> (Option<Self>, &str) {
        let (negated, body) = match rest.strip_prefix('-') {
            Some(body) if body.starts_with(|ch: char| !ch.is_whitespace()) => (true, body),
            _ => (false, rest),
        };
        let mut scan = Scan::default();
        let mut in_quotes = false;
        let mut end = body.len();
        let mut chars = body.char_indices();
        while let Some((at, ch)) = chars.next() {
            // `/` で囲んだ正規表現は、空白やクォートも含めてそのまま読む（`\/` は `/` の文字）
            if !in_quotes && ch == '/' && scan.at_segment_start() {
                let start = scan.raw.len();
                scan.raw.push('/');
                let mut closed = false;
                while let Some((_, ch)) = chars.next() {
                    scan.raw.push(ch);
                    match ch {
                        '\\' => scan.raw.extend(chars.next().map(|(_, ch)| ch)),
                        '/' => {
                            closed = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if closed {
                    scan.regex = Some((start, scan.raw.len()));
                }
                continue;
            }
            if ch == '"' {
                in_quotes = !in_quotes;
                continue;
            }
            if !in_quotes && ch.is_whitespace() {
                end = at;
                break;
            }
            let operator = (!in_quotes && scan.split.is_none() && !scan.raw.is_empty())
                .then(|| Operator::leading(body.get(at..).unwrap_or_default()))
                .flatten();
            let Some((operator, len)) = operator else {
                scan.raw.push(ch);
                continue;
            };
            let symbol = body.get(at..at + len).unwrap_or_default();
            let before = scan.raw.len();
            scan.raw.push_str(symbol);
            scan.split = Some((before, scan.raw.len(), operator));
            // 演算子は ASCII なので、2 文字なら 1 文字だけ読み飛ばす
            if len > 1 {
                chars.next();
            }
        }
        let tail = body.get(end..).unwrap_or_default();
        if scan.raw.is_empty() {
            return (None, tail);
        }
        let scoped = scan.split.and_then(|(before, after, operator)| {
            let column = scan.raw.get(..before)?.trim();
            let operand = scan.raw.get(after..)?;
            (!column.is_empty()).then(|| Scoped {
                column: lowercase(column).into_owned(),
                operator,
                operand: FilterPattern::new(operand, scan.regex_body(after)),
                number: measure::number(operand),
            })
        });
        let term = Self {
            negated,
            literal: FilterPattern::new(&scan.raw, scan.regex_body(0)),
            scoped,
        };
        (Some(term), tail)
    }

    /// 見出しの名前・列の名前を、この表の列に当てる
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

/// 見出しの名前か列の名前（`a` `ab`。どちらも小文字にしたもの）から、列の位置（0 始まり）を決める。
/// 見出しの名前を先に見る。並べ替えの書き方（[`super::sort_query`]）も同じ決め方をする
pub(super) fn resolve(
    column: &str,
    sheet: &Sheet,
    text: &str,
    header: Option<usize>,
) -> Option<usize> {
    let named = header.and_then(|row| {
        (0..sheet.row_cell_count(row)).find(|&index| {
            let name = sheet.value(text, CellPos::new(row, index));
            lowercase(name.trim()) == column
        })
    });
    named.or_else(|| parse_column_label(column).filter(|&index| index < sheet.column_count()))
}

/// 表の列に当てた条件の語
struct Test<'a> {
    negated: bool,
    literal: &'a FilterPattern,
    scoped: Option<(usize, &'a Scoped)>,
}

impl Test<'_> {
    fn matches(&self, sheet: &Sheet, text: &str, row: usize) -> bool {
        let matched = match self.scoped {
            Some((column, scoped)) => scoped.accepts(&sheet.value(text, CellPos::new(row, column))),
            None => (0..sheet.row_cell_count(row)).any(|column| {
                self.literal
                    .found_in(&sheet.value(text, CellPos::new(row, column)))
            }),
        };
        matched != self.negated
    }
}

impl Scoped {
    fn accepts(&self, value: &str) -> bool {
        // 正規表現は「合うか」だけを見る（`:` と `=` は合う、`!=` は合わない。大小は比べない）
        if let FilterPattern::Regex(_) | FilterPattern::Invalid(_) = self.operand {
            return match self.operator {
                Operator::Contains | Operator::Equal => self.operand.found_in(value),
                Operator::NotEqual => !self.operand.found_in(value),
                _ => false,
            };
        }
        let ordering = || self.compare(value);
        match self.operator {
            Operator::Contains => self.operand.found_in(value),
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
        let FilterPattern::Text(operand) = &self.operand else {
            return None;
        };
        match (self.number, measure::number(value)) {
            (Some(operand), Some(number)) => Some(number.total_cmp(&operand)),
            (Some(_), None) => None,
            (None, _) => Some(lowercase(value).as_ref().cmp(operand.as_str())),
        }
    }
}

/// 小文字にする（結果は `str::to_lowercase` と同じ。変わる字がなければ写さない）。条件の語・見出し・セルの値を
/// どれもこれで小文字にして比べる。並べ替えの書き方（[`super::sort_query`]）も、列の語をこれで小文字にする。
///
/// 「大文字があるか」では決めない（タイトルケースの `ǅ` は大文字ではないが、小文字にすると `ǆ` に変わる）
pub(super) fn lowercase(value: &str) -> Cow<'_, str> {
    if value.chars().any(|ch| !ch.to_lowercase().eq([ch])) {
        Cow::Owned(value.to_lowercase())
    } else {
        Cow::Borrowed(value)
    }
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
    fn empty_query_matches_all_rows() {
        assert!(Filter::parse("").is_empty());
        assert!(Filter::parse("   ").is_empty());
        assert!(Filter::parse("\"\"").is_empty());
        assert_eq!(rows(""), [1, 2, 3, 4]);
    }

    #[test]
    fn matches_rows_containing_term_in_any_column() {
        assert_eq!(rows("tokyo"), [1, 4], "大文字と小文字は区別しない");
        assert_eq!(rows("APPLE"), [3]);
        assert_eq!(rows("0"), [1, 2, 3, 4]);
        assert_eq!(rows("none"), Vec::<usize>::new());
    }

    #[test]
    fn skips_header_row() {
        assert_eq!(rows("city"), Vec::<usize>::new());
    }

    #[test]
    fn multiple_terms_match_all() {
        assert_eq!(rows("tokyo capital"), [1]);
        assert_eq!(rows("tokyo -capital"), [4]);
        assert_eq!(rows("-tokyo"), [2, 3]);
    }

    #[test]
    fn quoted_term_may_contain_spaces() {
        assert_eq!(rows("\"new york\""), [3]);
        assert_eq!(rows("new york"), [3]);
        assert_eq!(rows("\"york new\""), Vec::<usize>::new());
        // 閉じていなければ、末尾までが 1 つの語
        assert_eq!(rows("\"big, app"), [3]);
    }

    #[test]
    fn refers_to_column_by_name_or_letter() {
        assert_eq!(rows("city:tokyo"), [1, 4]);
        assert_eq!(rows("A:tokyo"), [1, 4]);
        assert_eq!(
            rows("a:tokyo"),
            [1, 4],
            "列の名前も大文字と小文字は区別しない"
        );
        assert_eq!(rows("C:tokyo"), Vec::<usize>::new());
        assert_eq!(rows("\"unit price\":8"), [2]);
        assert_eq!(rows("-city:tokyo"), [2, 3]);
        // 番号では指さない（表に出していない）。語そのものを探す
        assert_eq!(rows("1:tokyo"), Vec::<usize>::new());
    }

    /// 見出しの名前が列の名前と同じ形なら、見出しの名前を先に見る
    #[test]
    fn header_names_come_before_column_letters() {
        const TEXT: &str = "B,A\n1,2\n3,4\n";
        assert_eq!(rows_in(TEXT, "a=2"), [1], "見出しが A の列（B 列）");
        assert_eq!(rows_in(TEXT, "b=3"), [2], "見出しが B の列（A 列）");
    }

    /// 条件に合う行（`text` の 0 行目が見出し）
    fn rows_in(text: &str, query: &str) -> Vec<usize> {
        let sheet = Sheet::parse(text, Delimiter::Comma);
        Filter::parse(query).rows(&sheet, text, Some(0))
    }

    /// 大文字でも小文字でもない字（タイトルケースの `ǅ`）も、語と見出し・値を同じ小文字にして比べる
    #[test]
    fn titlecase_letters_fold_the_same_way_in_query_and_cells() {
        const TEXT: &str = "ǅem,n\nǅa,1\nb,2\n";
        // 見出しを名前で指す（書いたとおり・小文字・大文字）
        assert_eq!(rows_in(TEXT, "ǅem:b"), [2]);
        assert_eq!(rows_in(TEXT, "ǆem:b"), [2]);
        assert_eq!(rows_in(TEXT, "ǄEM:b"), [2]);
        // 値を探す・比べる
        assert_eq!(rows_in(TEXT, "ǅa"), [1]);
        assert_eq!(rows_in(TEXT, "ǆA"), [1]);
        assert_eq!(rows_in(TEXT, "A=ǅa"), [1]);
        assert_eq!(rows_in(TEXT, "a=Ǆa"), [1]);
    }

    #[test]
    fn lowercase_agrees_with_to_lowercase() {
        for value in ["", "abc", "Abc", "ǅ", "ǆ", "Ǆ", "ΑΣ", "あA", "ß", "İ"] {
            assert_eq!(lowercase(value), value.to_lowercase(), "{value:?}");
        }
        assert!(matches!(lowercase("abc あ ǆ"), Cow::Borrowed(_)));
    }

    #[test]
    fn equality_comparison() {
        assert_eq!(rows("city=tokyo"), [1]);
        assert_eq!(rows("city!=tokyo"), [2, 3, 4]);
        assert_eq!(rows("city=\"new york\""), [3]);
        // 数は数として比べる
        assert_eq!(rows("B=120.0"), [1]);
        // 空の値
        assert_eq!(rows("note="), [2]);
        assert_eq!(rows("note!="), [1, 3, 4]);
    }

    #[test]
    fn compares_numerically() {
        assert_eq!(rows("B>100"), [1, 3]);
        assert_eq!(rows("B>=120"), [1, 3]);
        assert_eq!(rows("B<120"), [2]);
        assert_eq!(rows("B<=120"), [1, 2]);
        assert_eq!(rows("\"unit price\">100"), [1, 3]);
        // 数でない値（abc）は、数との大小の条件に合わない
        assert_eq!(rows("B<1000"), [1, 2, 3]);
        // 比べる値が数でなければ、文字列として比べる
        assert_eq!(rows("city<p"), [2, 3]);
    }

    #[test]
    fn unknown_column_searches_literal_term() {
        assert_eq!(rows("12:30"), [4]);
        assert_eq!(rows("nocolumn:tokyo"), Vec::<usize>::new());
        assert_eq!(rows(":30"), [4]);
        assert_eq!(rows("99:x"), Vec::<usize>::new());
        assert_eq!(rows("1+1=2"), Vec::<usize>::new());
        assert_eq!(rows("ZZ:x"), Vec::<usize>::new(), "表の外の列の名前");
        // `-` だけは語
        assert_eq!(rows("-"), Vec::<usize>::new());
    }

    #[test]
    fn without_header_refers_by_letter_only() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let filter = Filter::parse("A:tokyo");
        assert_eq!(filter.rows(&sheet, TEXT, None), [1, 4]);
        let filter = Filter::parse("city:tokyo");
        assert_eq!(filter.rows(&sheet, TEXT, None), Vec::<usize>::new());
    }

    #[test]
    fn searches_japanese_text() {
        let text = "名前,住所\n山田,東京都\n佐藤,大阪府\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let rows = |query: &str| Filter::parse(query).rows(&sheet, text, Some(0));
        assert_eq!(rows("東京"), [1]);
        assert_eq!(rows("住所:大阪"), [2]);
        assert_eq!(rows("名前=山田"), [1]);
    }

    #[test]
    fn or_matches_either() {
        assert_eq!(rows("osaka OR kyoto"), [2]);
        assert_eq!(rows("osaka OR apple"), [2, 3]);
        assert_eq!(rows("osaka | apple"), [2, 3]);
        // AND の方が強く結び付く
        assert_eq!(rows("tokyo capital OR osaka"), [1, 2]);
        assert_eq!(rows("city=tokyo OR B>200"), [1, 3]);
        // 小文字の or は語として探す
        assert_eq!(rows("or"), [3]);
        // 端の OR は無視する
        assert_eq!(rows("OR osaka OR"), [2]);
        assert!(Filter::parse("OR |").is_empty());
    }

    #[test]
    fn slashes_make_regex() {
        assert_eq!(rows("/^tok/"), [1, 4]);
        assert_eq!(rows("/^\\d{3}$/"), [1, 3]);
        assert_eq!(rows("city:/y$/"), [4]);
        assert_eq!(rows("city:/a$/"), [2]);
        assert_eq!(rows("city:/^tokyo$/"), [1]);
        assert_eq!(rows("-city:/^tokyo/"), [2, 3]);
        assert_eq!(rows("city!=/^t/"), [2, 3]);
        // 中に空白やクォートも書ける
        assert_eq!(rows("/new york/"), [3]);
        assert_eq!(rows("/tokyo bay|osaka/"), [2, 4]);
        // \/ は / の文字
        assert_eq!(rows("/\\//"), Vec::<usize>::new());
        // 正規表現の中の : や = は、列の指定にしない
        assert_eq!(rows("/12:3/"), [4]);
        // クォートで囲めば、/ はただの文字
        assert_eq!(rows("\"/x/\""), Vec::<usize>::new());
        // 閉じていなければ、ただの文字
        assert_eq!(rows("/tok"), Vec::<usize>::new());
    }

    #[test]
    fn invalid_regex_matches_nothing_and_reports_error() {
        let filter = Filter::parse("tokyo /(/");
        assert_eq!(
            filter.error(),
            Some(FilterError::InvalidRegex("(".to_string()))
        );
        assert_eq!(rows("/(/"), Vec::<usize>::new());
        assert_eq!(rows("/(/ OR osaka"), [2]);
        assert_eq!(Filter::parse("/a/").error(), None);
        assert_eq!(
            FilterError::InvalidRegex("(".to_string()).to_string(),
            "Invalid regular expression: /(/"
        );
    }

    /// セル（`row` 行・`column` 列）の値から作った条件（`text` の 0 行目が見出し）
    fn cell_query(text: &str, row: usize, column: usize) -> Option<String> {
        let sheet = Sheet::parse(text, Delimiter::Comma);
        Filter::query_for(&sheet, text, Some(0), CellPos::new(row, column))
    }

    #[test]
    fn builds_query_from_cell_value() {
        let query = |row: usize, column: usize| cell_query(TEXT, row, column).expect("書ける");
        assert_eq!(query(1, 0), "A=\"Tokyo\"");
        assert_eq!(rows(&query(1, 0)), [1]);
        assert_eq!(rows(&query(3, 0)), [3], "New York");
        assert_eq!(rows(&query(3, 2)), [3], "big, apple");
        assert_eq!(rows(&query(2, 2)), [2], "空の値");
        // クォートや改行を含む値は、書けるところまでを「含む」で探す
        let odd = "k,v\nx,\"a\"\"b\"\ny,\"l1\nl2\"\n";
        assert_eq!(cell_query(odd, 1, 1).as_deref(), Some("B:\"a\""));
        assert_eq!(cell_query(odd, 2, 1).as_deref(), Some("B:\"l1\""));
        // 見出しの行がなければ、列の名前で
        let wide = (0..28)
            .map(|column| column.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let sheet = Sheet::parse(&wide, Delimiter::Comma);
        assert_eq!(
            Filter::query_for(&sheet, &wide, None, CellPos::new(0, 27)).as_deref(),
            Some("AB=\"27\"")
        );
    }

    /// 見出しに列の名前と同じ名前の列がほかにあると、列の名前ではその列を指してしまう（見出しの名前を先に見る）。
    /// 作った条件を読み直して同じ列に戻らなければ、見出しの名前で書く
    #[test]
    fn query_from_a_cell_refers_to_its_column_even_if_a_header_is_a_letter() {
        let city = "City,A\nTokyo,x\nOsaka,y\n";
        assert_eq!(cell_query(city, 1, 0).as_deref(), Some("City=\"Tokyo\""));
        assert_eq!(rows_in(city, "City=\"Tokyo\""), [1]);
        // 見出しが A の列（B 列）は、列の名前のまま
        assert_eq!(cell_query(city, 2, 1).as_deref(), Some("B=\"y\""));
        // 見出しの名前に英字・数字・`_` のほかがあれば、クォートで囲む
        assert_eq!(
            cell_query("Unit price,A\n1,2\n", 1, 0).as_deref(),
            Some("\"Unit price\"=\"1\"")
        );
        // 見出しの名前が列の名前と入れ替わっていても、それぞれの列を指す
        let swapped = "B,A\n1,2\n";
        assert_eq!(cell_query(swapped, 1, 0).as_deref(), Some("B=\"1\""));
        assert_eq!(cell_query(swapped, 1, 1).as_deref(), Some("A=\"2\""));
        // 見出しの名前でもその列を指せない（空・クォートを含む・同じ名前の列が前にある）なら、作らない
        assert_eq!(cell_query(",A\n1,2\n", 1, 0), None);
        assert_eq!(cell_query("\"x\"\"y\",A\n1,2\n", 1, 0), None);
        assert_eq!(cell_query("C,X,X\n1,2,3\n", 1, 2), None);
    }

    proptest! {
        #[test]
        fn any_string_parses_as_query(query in "\\PC{0,40}", text in "[a-c,\"\n]{0,40}") {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let rows = Filter::parse(&query).rows(&sheet, &text, Some(0));
            prop_assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
            prop_assert!(rows.iter().all(|&row| row != 0 && row < sheet.row_count()));
        }

        #[test]
        fn lowercase_is_to_lowercase(value in "\\PC{0,20}") {
            prop_assert_eq!(lowercase(&value), value.to_lowercase());
        }

        /// セルから作った条件は、そのセルの列を指す: 見出しを見ずに列の名前で同じ条件を書いたのと同じ行に合う。
        /// 見出しの行がなければ、いつも書ける
        #[test]
        fn query_for_a_cell_refers_to_its_column(
            cells in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec![
                        "", "a", "A", "b", "B", "c", "C", "x", "1", "01", "a b", "-x", "x:y", "q\"q", "l1\nl2",
                    ]),
                    1..5,
                ),
                1..5,
            ),
            header in prop::option::of(0usize..2),
            row in 0usize..5,
            column in 0usize..4,
        ) {
            let text: String = cells
                .iter()
                .map(|cells| {
                    let cells: Vec<_> = cells
                        .iter()
                        .map(|value| super::super::quote(value, Delimiter::Comma))
                        .collect();
                    cells.join(",") + "\n"
                })
                .collect();
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            prop_assume!(sheet.row_count() > 0 && sheet.column_count() > 0);
            let (row, column) = (row % sheet.row_count(), column % sheet.column_count());
            let cell = CellPos::new(row, column);
            let query = Filter::query_for(&sheet, &text, header, cell);
            prop_assert!(header.is_some() || query.is_some(), "見出しがなければ列の名前で書ける");
            if let Some(query) = query {
                prop_assert!(!query.contains(['\n', '\r']), "入力欄は 1 行: {:?}", query);
                let by_letter =
                    format!("{}{}", column_label(column), condition(&sheet.value(&text, cell)));
                let expected: Vec<usize> = Filter::parse(&by_letter)
                    .rows(&sheet, &text, None)
                    .into_iter()
                    .filter(|&other| Some(other) != header)
                    .collect();
                prop_assert_eq!(
                    Filter::parse(&query).rows(&sheet, &text, header),
                    expected,
                    "{:?}",
                    query
                );
            }
        }

        #[test]
        fn negation_gives_remaining_rows(word in "[a-c]{1,2}", text in "[a-c,\n]{0,40}") {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let matched = Filter::parse(&word).rows(&sheet, &text, None);
            let rest = Filter::parse(&format!("-{word}")).rows(&sheet, &text, None);
            let mut all: Vec<usize> = matched.iter().chain(&rest).copied().collect();
            all.sort_unstable();
            prop_assert_eq!(all, (0..sheet.row_count()).collect::<Vec<_>>());
        }
    }

    /// スラッシュ・イコールを値に含む表（条件の読み方の境目を確かめる）
    const PATHS: &str = "Path,Note\n\
        a/b x c/,one\n\
        ab,two\n\
        k=v,three\n";

    fn path_rows(query: &str) -> Vec<usize> {
        let sheet = Sheet::parse(PATHS, Delimiter::Comma);
        Filter::parse(query).rows(&sheet, PATHS, Some(0))
    }

    /// `/` で始まるのは語（か演算子の後ろ）の頭のときだけ。語の途中の `/` はふつうの文字なので、空白で語が切れる
    #[test]
    fn slash_inside_a_word_does_not_start_a_regex() {
        assert_eq!(path_rows("a/b c/"), [1]);
        assert_eq!(path_rows("a/b"), [1]);
    }

    /// 閉じた `/…/` のあとに文字が続く語は、正規表現ではなくその文字列を含むかで見る
    #[test]
    fn text_after_a_closed_regex_makes_it_plain() {
        assert_eq!(path_rows("/ab/"), [2]);
        assert_eq!(path_rows("/ab/x"), Vec::<usize>::new());
    }

    /// 正規表現の中の `\/` は `/` の文字で、正規表現を閉じない
    #[test]
    fn escaped_slash_stays_inside_the_regex() {
        assert_eq!(path_rows("/a\\/b/"), [1]);
    }

    /// 演算子になるのは、クォートの外で、列の名前のあとの最初のものだけ（2 つ目からは値の一部）
    #[test]
    fn only_the_first_unquoted_operator_after_a_name_splits() {
        assert_eq!(path_rows("\"k=v\""), [3]);
        assert_eq!(path_rows("path=k=v"), [3]);
        assert_eq!(path_rows("path=\"k=v\""), [3]);
    }

    /// 表にない列の名前は、どの行にも合わない（最後の列の次の列も）
    #[test]
    fn column_letter_past_the_last_column_matches_nothing() {
        assert_eq!(rows("C=\"\""), [2]);
        assert_eq!(rows("D=\"\""), Vec::<usize>::new());
    }
}
