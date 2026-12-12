//! 表の絞り込み（条件に合う行だけを見せる）。
//!
//! 条件は 1 行の文字列で書く（Parse, Don't Validate: 入力欄の文字列を [`Filter`] に直してから使う）。
//! どんな文字列も条件として読める（total function）ので、打っている途中でもエラーにならない
//! （正規表現が正しくないとき・正規表現を大小で比べたとき（`B>/x/`）・表にない列を指したときだけ、その語はどの行にも合わず、
//! [`Filter::error`] で知らせる）。
//!
//! ```text
//! tokyo           どこかの列に tokyo を含む（大文字と小文字は区別しない）
//! B:tokyo         B 列に tokyo を含む
//! B=Tokyo         B 列の値が Tokyo に等しい（!= は等しくない）
//! C>=100          C 列を数として比べる（> >= < <=。比べる値が数でなければ文字列として）
//! AA<5            27 列目（Z の次は AA）
//! -draft          draft を含まない
//! -B:draft        B 列に draft を含まない（- は列を指した条件にも付けられる）
//! "new york"      空白を含む語はクォートで囲む（B:"new york" も同じ）
//! "B:tokyo"       クォートで囲むと、列を指さずに語そのものを探す
//! /^h\d+$/        正規表現（/ で囲む。B:/^to/ のように列も指せる。演算子は : = != だけ）
//! a b OR c        a と b の両方を含む行か、c を含む行（OR は | とも書ける）
//! ```
//!
//! 列を指すのは、大文字の英字のすぐ後ろに `:` `=` `!=` `>` `>=` `<` `<=` が続くときだけ。それ以外は書いたとおりの語を探す。
//!
//! 語を空白で並べると、すべてに合う行だけになる（AND）。`OR` は AND より弱く結び付く（`a b OR c` は
//! `(a b) OR c`）。列は表の上に出す英字（`A` `B` … `AA`。[`super::a1`]）だけで指し、見出しの名前では指さない。
//! 英字は語の頭（`-` の後ろも含む）に書く。小文字・数字の混じった語・全角の英字・クォートの中は列を指さない
//! （`b:x` `B2=1` `"B":x` は、どれも語そのものを探す）。表にない列を指した語は、語として探し直さず、どの行にも
//! 合わない（語そのものを探すなら、クォートで囲む: `"X=1"`）。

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
    /// 表にない列（書いた英字）
    UnknownColumn(String),
    /// 正規表現を大小で比べた語（書いた語。`B>/x/`）。正規表現は「合うか」しか見られない
    ComparedRegex(String),
}

impl FilterError {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::InvalidRegex(pattern) => {
                crate::message!("Invalid regular expression: /{}/", pattern)
            }
            Self::UnknownColumn(column) => crate::message!("No such column: {}", column),
            Self::ComparedRegex(term) => crate::message!(
                "A regular expression cannot be compared with < or >: {}",
                term
            ),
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
    target: Target,
}

/// 語が見るところ
#[derive(Debug, Clone)]
enum Target {
    /// どこかの列に、語そのものを含む
    Anywhere(FilterPattern),
    /// 列を指した条件（`列 演算子 値`）
    Column(Scoped),
    /// 書けない条件（正規表現を大小で比べる `B>/x/`）。どの行にも合わない（否定していても）
    Malformed(FilterError),
}

#[derive(Debug, Clone)]
struct Scoped {
    /// 列の英字（`B` `AA`。大文字だけ）。表にあるかは、表に当てるときに見る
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
    /// 正しくない正規表現。どの値にも合わず、この語は否定していても（`!=` でも）どの行にも合わない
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

    /// 確かめ済みの被演算子。正しくない正規表現は `None`（その語は表に当てると [`Bound::Never`] になる）
    fn operand(&self) -> Option<Operand<'_>> {
        match self {
            Self::Text(needle) => Some(Operand::Text(needle)),
            Self::Regex(regex) => Some(Operand::Regex(regex)),
            Self::Invalid(_) => None,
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

    /// 大小を比べる演算子か（`>` `>=` `<` `<=`）
    fn orders(self) -> bool {
        matches!(
            self,
            Self::Less | Self::LessOrEqual | Self::Greater | Self::GreaterOrEqual
        )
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

    /// 条件を表 `sheet` に当てたときの誤り（正しくない正規表現・表にない列）。いちばん初めのものだけ。
    /// 表にない列は表の幅で決まるので、表を受ける
    #[must_use]
    pub fn error(&self, sheet: &Sheet) -> Option<FilterError> {
        self.groups
            .iter()
            .flatten()
            .find_map(|term| term.error(sheet))
    }

    /// 条件に合う行（昇順）。見出しの行もほかの行と同じく調べる（列の名前として読むことはない）
    #[must_use]
    pub fn rows(&self, sheet: &Sheet, text: &str) -> Vec<usize> {
        let groups: Vec<Vec<Test<'_>>> = self
            .groups
            .iter()
            .map(|group| group.iter().map(|term| term.bind(sheet)).collect())
            .collect();
        (0..sheet.row_count())
            .filter(|&row| {
                groups.is_empty()
                    || groups
                        .iter()
                        .any(|tests| tests.iter().all(|test| test.matches(sheet, text, row)))
            })
            .collect()
    }

    /// 「セル `cell` の値に等しい」という条件の文字列（セルの値から絞り込むとき）。列はいつも英字で書く（`B="Tokyo"`）
    #[must_use]
    pub fn query_for(sheet: &Sheet, text: &str, cell: CellPos) -> String {
        let condition = condition(&sheet.value(text, cell));
        format!("{}{condition}", column_label(cell.column))
    }
}

/// 値に等しいことを表す、条件の列より後ろの部分（`="Tokyo"`）。クォートや改行はクォートの中に書けないので、
/// そのときは値の全体に合う正規表現にする（`=/^a"b$/`。改行は `\n`、`/` は `\/` と書く）
fn condition(value: &str) -> String {
    if !value.contains(['"', '\n', '\r']) {
        return format!("=\"{value}\"");
    }
    let body = regex::escape(value)
        .replace('/', "\\/")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("=/^{body}$/")
}

/// 語を読みながら、正規表現として書かれた部分を覚えておく
#[derive(Default)]
struct Scan {
    /// 語の生の文字列（クォートは外す。大文字と小文字はそのまま）
    raw: String,
    /// 列の英字のすぐ後ろの演算子の位置（`raw` の中の、演算子の前と後ろ）。列を指さない語では `None`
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
        // ここまでが、クォートのない大文字の英字だけか（演算子が続けば、列を指す）
        let mut letters = true;
        let mut end = body.len();
        let mut chars = body.char_indices();
        while let Some((at, ch)) = chars.next() {
            // `/` で囲んだ正規表現は、空白やクォートも含めてそのまま読む（`\/` は `/` の文字）
            if !in_quotes && ch == '/' && scan.at_segment_start() {
                letters = false;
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
                letters = false;
                continue;
            }
            if !in_quotes && ch.is_whitespace() {
                end = at;
                break;
            }
            let operator = (letters && scan.split.is_none() && !scan.raw.is_empty())
                .then(|| Operator::leading(body.get(at..).unwrap_or_default()))
                .flatten();
            let Some((operator, len)) = operator else {
                letters &= ch.is_ascii_uppercase();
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
        let column = scan.split.and_then(|(before, after, operator)| {
            let operand = scan.raw.get(after..)?;
            let regex = scan.regex_body(after);
            if regex.is_some() && operator.orders() {
                return Some(Target::Malformed(FilterError::ComparedRegex(
                    scan.raw.clone(),
                )));
            }
            Some(Target::Column(Scoped {
                column: scan.raw.get(..before)?.to_string(),
                operator,
                operand: FilterPattern::new(operand, regex),
                number: measure::number(operand),
            }))
        });
        let target = column
            .unwrap_or_else(|| Target::Anywhere(FilterPattern::new(&scan.raw, scan.regex_body(0))));
        (Some(Self { negated, target }), tail)
    }

    /// 列の英字を、この表の列に当てる
    fn bind(&self, sheet: &Sheet) -> Test<'_> {
        let target = match &self.target {
            Target::Malformed(_) => Bound::Never,
            Target::Anywhere(pattern) => pattern.operand().map_or(Bound::Never, Bound::Anywhere),
            Target::Column(scoped) => {
                match (resolve(&scoped.column, sheet), scoped.operand.operand()) {
                    (Some(column), Some(operand)) => Bound::Column(
                        column,
                        ColumnTest {
                            operator: scoped.operator,
                            operand,
                            number: scoped.number,
                        },
                    ),
                    _ => Bound::Never,
                }
            }
        };
        Test {
            negated: self.negated,
            target,
        }
    }

    /// 表 `sheet` に当てたときの誤り（指した列がないか、正規表現が正しくない）
    fn error(&self, sheet: &Sheet) -> Option<FilterError> {
        match &self.target {
            Target::Anywhere(pattern) => pattern.error(),
            Target::Column(scoped) => match resolve(&scoped.column, sheet) {
                Some(_) => scoped.operand.error(),
                None => Some(FilterError::UnknownColumn(scoped.column.clone())),
            },
            Target::Malformed(error) => Some(error.clone()),
        }
    }
}

/// 列の英字（大文字だけ。`B` `AA`）から、表 `sheet` の列の位置（0 始まり）を決める。小文字の混じった語・
/// 英字でない字のある語・表の幅を超える列は `None`。並べ替えの書き方（[`super::sort_query`]）も同じ決め方をする
pub(super) fn resolve(column: &str, sheet: &Sheet) -> Option<usize> {
    if !column.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    parse_column_label(column).filter(|&index| index < sheet.column_count())
}

/// 表の列に当てた条件の語
struct Test<'a> {
    negated: bool,
    target: Bound<'a>,
}

/// 表の列に当てた、語が見るところ
enum Bound<'a> {
    Anywhere(Operand<'a>),
    Column(usize, ColumnTest<'a>),
    /// 表にない列か、正しくない正規表現か、書けない条件（[`Filter::error`] で知らせる語）。否定していても、どの行にも合わない
    Never,
}

/// 確かめ済みの被演算子。正しくない正規表現（[`FilterPattern::Invalid`]）は、この型では表せない。
/// 表せると、`!=` の条件がすべての行に合ってしまうため
#[derive(Clone, Copy)]
enum Operand<'a> {
    /// 文字列（小文字にしてある）
    Text(&'a str),
    /// 正規表現（大文字と小文字は区別しない）
    Regex(&'a Regex),
}

impl Operand<'_> {
    /// 値の中にあるか
    fn found_in(self, value: &str) -> bool {
        match self {
            Self::Text(needle) => contains_ignore_case(value, needle),
            Self::Regex(regex) => regex.is_match(value),
        }
    }
}

/// 表の列に当てた、列を指した条件（`列 演算子 値`）
struct ColumnTest<'a> {
    operator: Operator,
    operand: Operand<'a>,
    /// 比べる値が数として読めるなら、その数
    number: Option<f64>,
}

impl Test<'_> {
    fn matches(&self, sheet: &Sheet, text: &str, row: usize) -> bool {
        let matched = match &self.target {
            Bound::Anywhere(operand) => (0..sheet.row_cell_count(row))
                .any(|column| operand.found_in(&sheet.value(text, CellPos::new(row, column)))),
            Bound::Column(column, scoped) => {
                scoped.accepts(&sheet.value(text, CellPos::new(row, *column)))
            }
            Bound::Never => return false,
        };
        matched != self.negated
    }
}

impl ColumnTest<'_> {
    fn accepts(&self, value: &str) -> bool {
        // 正規表現は「合うか」だけを見る（`:` と `=` は合う、`!=` は合わない）。大小の比べは読むときに
        // `Target::Malformed` にしてあるので、ここには来ない
        if let Operand::Regex(regex) = self.operand {
            return match self.operator {
                Operator::Contains | Operator::Equal => regex.is_match(value),
                Operator::NotEqual => !regex.is_match(value),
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
        let Operand::Text(operand) = self.operand else {
            return None;
        };
        match (self.number, measure::number(value)) {
            (Some(operand), Some(number)) => Some(number.total_cmp(&operand)),
            (Some(_), None) => None,
            (None, _) => Some(lowercase(value).as_ref().cmp(operand)),
        }
    }
}

/// 小文字にする（結果は `str::to_lowercase` と同じ。変わる字がなければ写さない）。条件の語とセルの値を、
/// どちらもこれで小文字にして比べる。
///
/// 「大文字があるか」では決めない（タイトルケースの `ǅ` は大文字ではないが、小文字にすると `ǆ` に変わる）
fn lowercase(value: &str) -> Cow<'_, str> {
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

    /// 条件に合う本文の行（0 行目の見出しは、合っても除いて返す。見出しの行も調べることは
    /// `checks_header_row` が見る）
    fn rows(query: &str) -> Vec<usize> {
        rows_in(TEXT, query)
    }

    /// 条件に合う本文の行（`text` の 0 行目の見出しは、合っても除いて返す）
    fn rows_in(text: &str, query: &str) -> Vec<usize> {
        let sheet = Sheet::parse(text, Delimiter::Comma);
        body_rows(&Filter::parse(query), &sheet, text)
    }

    /// 条件に合う本文の行（0 行目の見出しは、合っても除く。語の読み方を見るテストで、見出しの値に左右されないため）
    fn body_rows(filter: &Filter, sheet: &Sheet, text: &str) -> Vec<usize> {
        let mut rows = filter.rows(sheet, text);
        rows.retain(|&row| row != 0);
        rows
    }

    /// 条件を [`TEXT`] に当てたときの誤り
    fn error(query: &str) -> Option<FilterError> {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        Filter::parse(query).error(&sheet)
    }

    fn unknown(column: &str) -> FilterError {
        FilterError::UnknownColumn(column.to_string())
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

    /// 見出しの行も、ほかの行と同じく調べる
    #[test]
    fn checks_header_row() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let rows = |query: &str| Filter::parse(query).rows(&sheet, TEXT);
        assert_eq!(rows("city"), [0]);
        assert_eq!(rows("tokyo"), [1, 4]);
        assert_eq!(rows("-tokyo"), [0, 2, 3]);
    }

    /// 見出しのない表で 0 行目を見出しの行にしていても、1 件目のデータが漏れない
    #[test]
    fn first_data_row_in_the_header_row_is_matched() {
        let text = "tokyo,1\nosaka,2\ntokyo,3\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        assert_eq!(Filter::parse("tokyo").rows(&sheet, text), [0, 2]);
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

    /// 列は大文字の英字で指す。見出しの名前・小文字の英字・番号では指さず、語そのものを探す
    #[test]
    fn refers_to_column_by_letter() {
        assert_eq!(rows("A:tokyo"), [1, 4]);
        assert_eq!(rows("C:tokyo"), Vec::<usize>::new());
        assert_eq!(rows("-A:tokyo"), [2, 3]);
        // どれも語そのもの（`city:tokyo` などを含む値はない）
        assert_eq!(rows("City:tokyo"), Vec::<usize>::new());
        assert_eq!(rows("city:tokyo"), Vec::<usize>::new());
        assert_eq!(rows("a:tokyo"), Vec::<usize>::new());
        assert_eq!(rows("\"unit price\">100"), Vec::<usize>::new());
        assert_eq!(rows("1:tokyo"), Vec::<usize>::new());
        assert_eq!(error("City:tokyo"), None, "語として探すので誤りではない");
        // 見出しの名前が英字の形でも、英字は表の上の段の列を指す
        assert_eq!(rows_in("B,A\n1,2\n3,4\n", "A=1"), [1]);
        assert_eq!(rows_in("B,A\n1,2\n3,4\n", "B=4"), [2]);
    }

    /// 10 列（A〜J）の表で、見出しの行は `City,Price,…`
    const TEN: &str = "City,Price,Note,D,E,F,G,H,I,J\n\
        Tokyo,tokyo,,,,,,,,\n\
        Osaka,,city:tokyo,,,,,,,\n\
        Kyoto,x,b:tokyo x=1,,,,,,,\n\
        Nara,12:30,b2=1,,,,,,,\n\
        Kobe,1,b:x Ｂ:x,,,,,,,\n";

    /// 語の読み方の例: 列を指すのは、語の頭が大文字の英字だけで、すぐ後ろに演算子が続くときだけ。
    /// 表にない列は知らせて、その語はどの行にも合わない
    #[test]
    fn reads_words_as_in_the_examples() {
        let sheet = Sheet::parse(TEN, Delimiter::Comma);
        assert_eq!(sheet.column_count(), 10);
        let read = |query: &str| {
            let filter = Filter::parse(query);
            (body_rows(&filter, &sheet, TEN), filter.error(&sheet))
        };
        let cases: [(&str, &[usize], Option<FilterError>); 17] = [
            // B 列に tokyo を含む
            ("B:tokyo", &[1], None),
            // 語 `b:tokyo` を探す
            ("b:tokyo", &[3], None),
            // 語 `city:tokyo` を探す
            ("City:tokyo", &[2], None),
            // 列 CITY は表にない
            ("CITY:tokyo", &[], Some(unknown("CITY"))),
            ("X=1", &[], Some(unknown("X"))),
            // 語 `x=1` を探す（小文字・クォートの中）
            ("x=1", &[3], None),
            ("\"X=1\"", &[3], None),
            // 頭が数字・英字の後ろが演算子でない・全角の英字・列の所にクォート
            ("12:30", &[4], None),
            ("B2=1", &[4], None),
            ("Ｂ:x", &[5], None),
            ("\"B\":x", &[5], None),
            // B 列が何でもよい・B 列が空
            ("B:", &[1, 2, 3, 4, 5], None),
            ("B=", &[2], None),
            // 演算子がないので語（`b` を含まない行）
            ("-B", &[1, 2], None),
            ("Osaka OR Nara", &[2, 4], None),
            // 列 OR（408 列目）は表にない
            ("OR:x", &[], Some(unknown("OR"))),
            // 右の組は表にない列。左の組に合う行は出す
            ("B:x OR Z=1", &[3], Some(unknown("Z"))),
        ];
        for (query, expected_rows, expected_error) in cases {
            assert_eq!(
                read(query),
                (expected_rows.to_vec(), expected_error),
                "{query:?}"
            );
        }
    }

    /// 大文字でも小文字でもない字（タイトルケースの `ǅ`）も、語と値を同じ小文字にして比べる
    #[test]
    fn titlecase_letters_fold_the_same_way_in_query_and_cells() {
        const TEXT: &str = "ǅem,n\nǅa,1\nb,2\n";
        assert_eq!(rows_in(TEXT, "ǅa"), [1]);
        assert_eq!(rows_in(TEXT, "ǆA"), [1]);
        assert_eq!(rows_in(TEXT, "A=ǅa"), [1]);
        assert_eq!(rows_in(TEXT, "A=Ǆa"), [1]);
        // 見出しの名前では指さない（語 `ǆem:b` を探す）
        assert_eq!(rows_in(TEXT, "ǅem:b"), Vec::<usize>::new());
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
        assert_eq!(rows("A=tokyo"), [1]);
        assert_eq!(rows("A!=tokyo"), [2, 3, 4]);
        assert_eq!(rows("A=\"new york\""), [3]);
        // 数は数として比べる
        assert_eq!(rows("B=120.0"), [1]);
        // 空の値
        assert_eq!(rows("C="), [2]);
        assert_eq!(rows("C!="), [1, 3, 4]);
    }

    #[test]
    fn compares_numerically() {
        assert_eq!(rows("B>100"), [1, 3]);
        assert_eq!(rows("B>=120"), [1, 3]);
        assert_eq!(rows("B<120"), [2]);
        assert_eq!(rows("B<=120"), [1, 2]);
        // 数でない値（abc）は、数との大小の条件に合わない
        assert_eq!(rows("B<1000"), [1, 2, 3]);
        // 比べる値が数でなければ、文字列として比べる
        assert_eq!(rows("A<p"), [2, 3]);
    }

    /// 列を指さない語は、書いたとおりの語を探す（誤りにはしない）
    #[test]
    fn other_words_search_the_literal_term() {
        for query in ["12:30", ":30", "nocolumn:tokyo", "99:x", "1+1=2", "-"] {
            assert_eq!(error(query), None, "{query:?}");
        }
        assert_eq!(rows("12:30"), [4]);
        assert_eq!(rows("nocolumn:tokyo"), Vec::<usize>::new());
        assert_eq!(rows(":30"), [4]);
        assert_eq!(rows("99:x"), Vec::<usize>::new());
        assert_eq!(rows("1+1=2"), Vec::<usize>::new());
        // `-` だけは語
        assert_eq!(rows("-"), Vec::<usize>::new());
    }

    /// 表にない列を指した語は、知らせて、どの行にも合わない（語として探し直さない。否定していても）
    #[test]
    fn unknown_column_is_reported_and_matches_nothing() {
        assert_eq!(rows("ZZ:x"), Vec::<usize>::new());
        assert_eq!(error("ZZ:x"), Some(unknown("ZZ")));
        assert_eq!(rows("-ZZ:x"), Vec::<usize>::new(), "否定しても合わない");
        assert_eq!(error("-D=1"), Some(unknown("D")), "最後の列の次の列");
        // 大きすぎて数にできない英字も、表にない列
        let far = "Z".repeat(30);
        assert_eq!(error(&format!("{far}=1")), Some(unknown(&far)));
        // 誤りは、いちばん初めのものだけ
        assert_eq!(error("D:/(/"), Some(unknown("D")));
        assert_eq!(
            error("A:x /(/ D:x"),
            Some(FilterError::InvalidRegex("(".to_string()))
        );
        // 表にない列の組があっても、ほかの組に合う行は出す
        assert_eq!(rows("ZZ:x OR osaka"), [2]);
        assert_eq!(
            FilterError::UnknownColumn("X".to_string()).to_string(),
            "No such column: X"
        );
    }

    /// 見出しの行は、ほかの行と同じく値として調べるだけ（列の名前として読むことはない）
    #[test]
    fn header_row_is_checked_as_values() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let rows = |query: &str| Filter::parse(query).rows(&sheet, TEXT);
        assert_eq!(rows("A:tokyo"), [1, 4]);
        assert_eq!(rows("A:city"), [0]);
        assert_eq!(rows("B:city"), Vec::<usize>::new());
        assert_eq!(rows("city:tokyo"), Vec::<usize>::new());
    }

    #[test]
    fn searches_japanese_text() {
        let text = "名前,住所\n山田,東京都\n佐藤,大阪府\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let rows = |query: &str| body_rows(&Filter::parse(query), &sheet, text);
        assert_eq!(rows("東京"), [1]);
        assert_eq!(rows("B:大阪"), [2]);
        assert_eq!(rows("A=山田"), [1]);
        // 見出しの名前では指さない（語 `住所:大阪` を探す）
        assert_eq!(rows("住所:大阪"), Vec::<usize>::new());
    }

    #[test]
    fn or_matches_either() {
        assert_eq!(rows("osaka OR kyoto"), [2]);
        assert_eq!(rows("osaka OR apple"), [2, 3]);
        assert_eq!(rows("osaka | apple"), [2, 3]);
        // AND の方が強く結び付く
        assert_eq!(rows("tokyo capital OR osaka"), [1, 2]);
        assert_eq!(rows("A=tokyo OR B>200"), [1, 3]);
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
        assert_eq!(rows("A:/y$/"), [4]);
        assert_eq!(rows("A:/a$/"), [2]);
        assert_eq!(rows("A:/^tokyo$/"), [1]);
        assert_eq!(rows("-A:/^tokyo/"), [2, 3]);
        assert_eq!(rows("A!=/^t/"), [2, 3]);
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
        assert_eq!(
            error("tokyo /(/"),
            Some(FilterError::InvalidRegex("(".to_string()))
        );
        assert_eq!(rows("/(/"), Vec::<usize>::new());
        assert_eq!(rows("/(/ OR osaka"), [2]);
        // 否定しても（`!=` でも）合わない。表にない列と同じく、知らせが出ているのに行が出ることはない
        assert_eq!(rows("-/(/"), Vec::<usize>::new());
        assert_eq!(rows("-B:/(/"), Vec::<usize>::new());
        assert_eq!(rows("B!=/(/"), Vec::<usize>::new());
        assert_eq!(rows("-/(/ OR osaka"), [2]);
        assert_eq!(error("/a/"), None);
        assert_eq!(
            FilterError::InvalidRegex("(".to_string()).to_string(),
            "Invalid regular expression: /(/"
        );
    }

    /// 正規表現は大小で比べられない（`B>/x/`）。黙って 0 行（否定なら全部の行）にせず、誤りとして知らせ、
    /// 否定していてもどの行にも合わない（正しくない正規表現・表にない列と同じ）
    #[test]
    fn comparing_with_a_regex_reports_error_and_matches_nothing() {
        for query in ["A>/t/", "A>=/t/", "A</t/", "A<=/t/"] {
            assert_eq!(
                error(query),
                Some(FilterError::ComparedRegex(query.to_string())),
                "{query}"
            );
            assert_eq!(rows(query), Vec::<usize>::new(), "{query}");
            assert_eq!(rows(&format!("-{query}")), Vec::<usize>::new(), "-{query}");
        }
        // 知らせには書いた語（否定の - は外す）を出す。ほかの語に合う行は残る
        assert_eq!(
            error("tokyo -B>/1/"),
            Some(FilterError::ComparedRegex("B>/1/".to_string()))
        );
        assert_eq!(rows("A>/t/ OR osaka"), [2]);
        // : = != は今までどおり
        assert_eq!(error("A:/t/ A=/t/ A!=/t/"), None);
        // クォートで囲んだ / は正規表現でないので、文字列として比べる
        assert_eq!(error("A>\"/t/\""), None);
        assert_eq!(
            FilterError::ComparedRegex("B>/x/".to_string()).to_string(),
            "A regular expression cannot be compared with < or >: B>/x/"
        );
    }

    /// セル（`row` 行・`column` 列）の値から作った条件
    fn cell_query(text: &str, row: usize, column: usize) -> String {
        let sheet = Sheet::parse(text, Delimiter::Comma);
        Filter::query_for(&sheet, text, CellPos::new(row, column))
    }

    #[test]
    fn builds_query_from_cell_value() {
        let query = |row: usize, column: usize| cell_query(TEXT, row, column);
        assert_eq!(query(1, 0), "A=\"Tokyo\"");
        assert_eq!(rows(&query(1, 0)), [1]);
        assert_eq!(rows(&query(3, 0)), [3], "New York");
        assert_eq!(rows(&query(3, 2)), [3], "big, apple");
        assert_eq!(rows(&query(2, 2)), [2], "空の値");
        // クォートや改行を含む値は、正規表現でその値だけに合わせる
        let odd = "k,v\nx,\"a\"\"b\"\ny,\"l1\nl2\"\nz,a\n";
        assert_eq!(cell_query(odd, 1, 1), "B=/^a\"b$/");
        assert_eq!(rows_in(odd, &cell_query(odd, 1, 1)), [1]);
        assert_eq!(cell_query(odd, 2, 1), "B=/^l1\\nl2$/");
        assert_eq!(rows_in(odd, &cell_query(odd, 2, 1)), [2]);
        // Z より右の列も英字で
        let wide = (0..28)
            .map(|column| column.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(cell_query(&wide, 0, 27), "AB=\"27\"");
    }

    /// クォートで始まる値・クォートだけの値・`/` や正規表現の記号を含む値も、その値の行だけに合う（全行に合う
    /// `B:""` にならない）
    #[test]
    fn query_from_a_cell_starting_with_a_quote_matches_only_that_value() {
        let text = csv(&[
            vec!["k", "v"],
            vec!["x", "\"quoted\" text"],
            vec!["y", "plain"],
            vec!["z", "\""],
            vec!["w", "a/b.(c)*"],
            vec!["v", "a/bx(c)"],
        ]);
        for row in 1..=4 {
            let query = cell_query(&text, row, 1);
            assert_eq!(rows_in(&text, &query), [row], "{query:?}");
        }
    }

    /// 幅の広い表（27 列）: `Z` の次の `AA` が 27 列目に当たり、その次の `AB` は表にない列
    #[test]
    fn two_letter_columns_reach_the_edge_of_a_wide_table() {
        let row = |first: &str| {
            std::iter::once(first.to_string())
                .chain((1..27).map(|column| column.to_string()))
                .collect::<Vec<_>>()
                .join(",")
        };
        let text = [row("h"), row("x"), row("y")].join("\n") + "\n";
        let rows = |query: &str| {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let filter = Filter::parse(query);
            (body_rows(&filter, &sheet, &text), filter.error(&sheet))
        };
        assert_eq!(rows("AA=26"), (vec![1, 2], None));
        assert_eq!(rows("Z=25"), (vec![1, 2], None));
        assert_eq!(rows("A=y"), (vec![2], None));
        assert_eq!(
            rows("AB=1"),
            (
                Vec::new(),
                Some(FilterError::UnknownColumn("AB".to_string()))
            )
        );
    }

    /// 見出しの名前が英字の形（`A`）でも、セルから作る条件はそのセルの列の英字で書き、その列を指す
    #[test]
    fn query_from_a_cell_uses_the_letter_even_if_a_header_is_a_letter() {
        let city = "City,A\nTokyo,x\nOsaka,y\n";
        assert_eq!(cell_query(city, 1, 0), "A=\"Tokyo\"");
        assert_eq!(rows_in(city, "A=\"Tokyo\""), [1]);
        assert_eq!(cell_query(city, 2, 1), "B=\"y\"");
        assert_eq!(rows_in(city, "B=\"y\""), [2]);
    }

    /// 値を並べて CSV にする（要ればクォートで囲む）
    fn csv(rows: &[Vec<&str>]) -> String {
        rows.iter()
            .map(|cells| {
                let cells: Vec<_> = cells
                    .iter()
                    .map(|value| super::super::quote(value, Delimiter::Comma))
                    .collect();
                cells.join(",") + "\n"
            })
            .collect()
    }

    /// 語が、頭（`-` の後ろも含む）の大文字の英字と、そのすぐ後ろの演算子で始まるか（列を指す形か）
    fn starts_with_a_column_letter(word: &str) -> bool {
        let body = word.strip_prefix('-').unwrap_or(word);
        let letters = body.len()
            - body
                .trim_start_matches(|ch: char| ch.is_ascii_uppercase())
                .len();
        letters > 0 && Operator::leading(&body[letters..]).is_some()
    }

    proptest! {
        #[test]
        fn any_string_parses_as_query(query in "\\PC{0,40}", text in "[a-c,\"\n]{0,40}") {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let filter = Filter::parse(&query);
            let rows = filter.rows(&sheet, &text);
            let _ = filter.error(&sheet);
            prop_assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
            prop_assert!(rows.iter().all(|&row| row < sheet.row_count()));
        }

        #[test]
        fn lowercase_is_to_lowercase(value in "\\PC{0,20}") {
            prop_assert_eq!(lowercase(&value), value.to_lowercase());
        }

        /// セルから作った条件は 1 行で、そのセルの列を英字で指し、表に当てても誤りがなく、
        /// そのセルの行に合う（見出しの行のセルでも）
        #[test]
        fn query_for_a_cell_refers_to_its_column(
            cells in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec![
                        "", "a", "A", "b", "B", "c", "C", "x", "1", "01", "a b", "-x", "x:y", "q\"q", "\"q", "\"", "a/(b", "l1\nl2",
                    ]),
                    1..5,
                ),
                1..5,
            ),
            row in 0usize..5,
            column in 0usize..4,
        ) {
            let text = csv(&cells);
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            prop_assume!(sheet.row_count() > 0 && sheet.column_count() > 0);
            let (row, column) = (row % sheet.row_count(), column % sheet.column_count());
            let query = Filter::query_for(&sheet, &text, CellPos::new(row, column));
            prop_assert!(!query.contains(['\n', '\r']), "入力欄は 1 行: {:?}", query);
            let condition = query.strip_prefix(column_label(column).as_str()).unwrap_or_default();
            prop_assert!(condition.starts_with(['=', ':']), "{:?}", query);
            let filter = Filter::parse(&query);
            prop_assert_eq!(filter.error(&sheet), None);
            let matched = filter.rows(&sheet, &text);
            prop_assert!(matched.contains(&row), "{:?}", query);
        }

        /// 大文字の英字 + 演算子で始まらない語は、表の見出し（名前も、列の数も）を変えても、合う本文の行が変わらない
        #[test]
        fn words_not_starting_with_a_column_letter_ignore_the_header(
            words in prop::collection::vec("-?\"?[abxAB1]{0,3}\"?([:=<>]|!=|>=)?\"?[abx1]{0,2}\"?", 1..4),
            names in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec!["", "a", "A", "b", "B", "x", "ab", "1", "a b"]),
                    1..6,
                ),
                2,
            ),
            body in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec!["", "a", "b", "x", "1", "a:x", "b=1", "ab:1", "A", "B:x", "x\"x"]),
                    1..4,
                ),
                0..5,
            ),
        ) {
            prop_assume!(!words.iter().any(|word| starts_with_a_column_letter(word)));
            let query = words.join(" ");
            let filter = Filter::parse(&query);
            let read = |names: &Vec<&str>| {
                let mut table = vec![names.clone()];
                table.extend(body.iter().cloned());
                let text = csv(&table);
                let sheet = Sheet::parse(&text, Delimiter::Comma);
                (body_rows(&filter, &sheet, &text), filter.error(&sheet))
            };
            prop_assert_eq!(read(&names[0]), read(&names[1]), "{:?}", query);
        }

        /// `"…"` で囲んだ語は列を指さない（列の所だけを囲んでも。`"B":x`）: どこかの列に、クォートを外した語を
        /// 含む行に合う（大文字と小文字は区別しない）
        #[test]
        fn quoted_word_never_refers_to_a_column(
            quoted in "[A-Cab1 :=<>!/|-]{1,6}",
            after in "(([:=<>]|!=|>=)[A-Ca-c1]{0,2})?",
            cells in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec!["", "a", "A", "b", "x", "B:x", "b:x", "A=1", "a=1", "/a/", "c a", "1|"]),
                    1..4,
                ),
                0..5,
            ),
        ) {
            let text = csv(&cells);
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let filter = Filter::parse(&format!("\"{quoted}\"{after}"));
            let needle = format!("{quoted}{after}").to_lowercase();
            let expected: Vec<usize> = (0..sheet.row_count())
                .filter(|&row| {
                    (0..sheet.row_cell_count(row)).any(|column| {
                        sheet.value(&text, CellPos::new(row, column)).to_lowercase().contains(&needle)
                    })
                })
                .collect();
            prop_assert_eq!(filter.rows(&sheet, &text), expected);
            prop_assert_eq!(filter.error(&sheet), None);
        }

        #[test]
        fn negation_gives_remaining_rows(word in "[a-c]{1,2}", text in "[a-c,\n]{0,40}") {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let matched = Filter::parse(&word).rows(&sheet, &text);
            let rest = Filter::parse(&format!("-{word}")).rows(&sheet, &text);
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
        body_rows(&Filter::parse(query), &sheet, PATHS)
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

    /// 演算子になるのは、クォートの外で、列の英字のすぐ後ろの最初のものだけ（2 つ目からは値の一部）。
    /// 列を指さない語の中の演算子は、ただの文字
    #[test]
    fn only_the_first_unquoted_operator_after_a_letter_splits() {
        assert_eq!(path_rows("\"k=v\""), [3]);
        assert_eq!(path_rows("A=k=v"), [3]);
        assert_eq!(path_rows("A=\"k=v\""), [3]);
        assert_eq!(path_rows("k=v"), [3]);
        assert_eq!(path_rows("path=k=v"), Vec::<usize>::new());
    }

    /// 表にない列の英字は、どの行にも合わない（最後の列の次の列も）
    #[test]
    fn column_letter_past_the_last_column_matches_nothing() {
        assert_eq!(rows("C=\"\""), [2]);
        assert_eq!(rows("D=\"\""), Vec::<usize>::new());
        assert_eq!(error("D=\"\""), Some(unknown("D")));
    }
}
