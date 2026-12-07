//! 表の並べ替えバーの書き方（複数の列で 1 回で並べ替える）。
//!
//! 鍵を、大事な順に空白で区切って 1 行に書く（Parse, Don't Validate: 入力欄の文字列を [`SortQuery`] に直し、
//! 表の列に当てて [`Resolved`] にしてから使う）。どんな文字列も読める（total function）。読めない語は
//! 黙って捨てず、[`Resolved::error`] で知らせ、並べ替えに使う鍵（[`Resolved::ready`]）を作らない。
//!
//! ```text
//! Age             見出しが Age の列で（数は数として、ほかは文字列として。昇順）
//! C               C 列（3 列目）で
//! -Date           逆順（降順）
//! Name:az         文字列として（:num 数、:date 日付、:len 文字数）
//! "Unit price"    空白や : を含む列名はクォートで囲む（-"Unit price":num）
//! Age -Date Name:az   Age が同じ行は Date の逆順で、それも同じ行は Name で
//! ```
//!
//! 列は見出しの名前か、表の上に出す列の名前（`A` `B` … `AA`。[`super::a1`]）で指す。決め方は絞り込み
//! （[`super::filter`]）と同じで、見出しの名前を先に見て、大文字と小文字は区別しない。

use super::a1::column_label;
use super::edit::{Order, Sort, SortBy, SortKey, SortKeys};
use super::filter::{lowercase, resolve};
use super::{CellPos, Sheet};
use crate::i18n::Message;

/// 解析済みの並べ替えの書き方（鍵の語の並び。表の列にはまだ当てていない）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SortQuery {
    words: Vec<Word>,
}

/// 鍵の語 1 つ（`[-]列[:比べ方]`）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    /// 見出しの名前か列の名前（書かれたまま。クォートは外し、前後の空白は除く）
    column: String,
    order: Order,
    by: Comparison,
}

/// `:` の後ろに書いた比べ方
#[derive(Debug, Clone, PartialEq, Eq)]
enum Comparison {
    Known(SortBy),
    /// 知らない比べ方（書かれたまま）
    Unknown(String),
}

impl Comparison {
    /// `:` の後ろの語から。`None` は `:` を書いていない（自動）
    fn new(name: Option<&str>) -> Self {
        let Some(name) = name else {
            return Self::Known(SortBy::Auto);
        };
        match name.to_lowercase().as_str() {
            "az" => Self::Known(SortBy::Text),
            "num" => Self::Known(SortBy::Number),
            "date" => Self::Known(SortBy::Date),
            "len" => Self::Known(SortBy::Length),
            _ => Self::Unknown(name.to_string()),
        }
    }
}

/// 読めない語
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SortError {
    /// その名前の列がない
    UnknownColumn(String),
    /// 知らない比べ方（`az` `num` `date` `len` のどれでもない）
    UnknownComparison(String),
    /// 同じ列を 2 度書いた（2 度目は効かないので、書き間違いとして知らせる）
    DuplicateColumn(String),
}

impl SortError {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::UnknownColumn(column) => crate::message!("No such column: {}", column),
            Self::UnknownComparison(name) => {
                crate::message!("Unknown comparison: {} (use az, num, date or len)", name)
            }
            Self::DuplicateColumn(column) => crate::message!("Column given twice: {}", column),
        }
    }
}

impl SortQuery {
    /// 入力欄の文字列を、鍵の語の並びに直す
    #[must_use]
    pub fn parse(query: &str) -> Self {
        let mut words = Vec::new();
        let mut rest = query.trim_start();
        while !rest.is_empty() {
            let (word, tail) = Word::parse(rest);
            words.extend(word);
            rest = tail.trim_start();
        }
        Self { words }
    }

    /// 鍵の語が 1 つもない
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// 語を表の列に当てる。`header` は見出しの行で、列の名前はそこから読む
    #[must_use]
    pub fn resolve(&self, sheet: &Sheet, text: &str, header: Option<usize>) -> Resolved {
        let mut resolved = Resolved::default();
        for word in &self.words {
            match word.resolve(sheet, text, header, &resolved.keys) {
                Ok(key) => resolved.keys.push(key),
                Err(error) => {
                    resolved.error.get_or_insert(error);
                }
            }
        }
        resolved
    }
}

impl Word {
    /// `rest`（空白で始まらない）の先頭の語を読む。語（中身がなければ `None`）と、残りを返す
    fn parse(rest: &str) -> (Option<Self>, &str) {
        let (order, body) = match rest.strip_prefix('-') {
            Some(body) if body.starts_with(|ch: char| !ch.is_whitespace()) => {
                (Order::Descending, body)
            }
            _ => (Order::Ascending, rest),
        };
        let mut column = String::new();
        // クォートの外の、初めの `:` の後ろ
        let mut comparison: Option<String> = None;
        let mut in_quotes = false;
        let mut end = body.len();
        for (at, ch) in body.char_indices() {
            if ch == '"' {
                in_quotes = !in_quotes;
                continue;
            }
            if !in_quotes && ch.is_whitespace() {
                end = at;
                break;
            }
            match &mut comparison {
                Some(name) => name.push(ch),
                None if ch == ':' && !in_quotes => comparison = Some(String::new()),
                None => column.push(ch),
            }
        }
        let tail = body.get(end..).unwrap_or_default();
        let column = column.trim().to_string();
        // `""` のように中身のない語は、書いていないのと同じ
        if column.is_empty() && comparison.is_none() {
            return (None, tail);
        }
        let word = Self {
            column,
            order,
            by: Comparison::new(comparison.as_deref()),
        };
        (Some(word), tail)
    }

    /// 表の列に当てる。`taken` は、前の語が使った鍵
    fn resolve(
        &self,
        sheet: &Sheet,
        text: &str,
        header: Option<usize>,
        taken: &[SortKey],
    ) -> Result<SortKey, SortError> {
        let unknown = || SortError::UnknownColumn(self.column.clone());
        // 列の語が空（`:num`）なら、表を見ない（見出しが空のセルの列に、名前で当てない）
        if self.column.is_empty() {
            return Err(unknown());
        }
        // 小文字にする関数は、見出しの名前の側（`resolve` の中）と同じものを使う
        let column = resolve(&lowercase(&self.column), sheet, text, header).ok_or_else(unknown)?;
        let by = match &self.by {
            Comparison::Known(by) => *by,
            Comparison::Unknown(name) => return Err(SortError::UnknownComparison(name.clone())),
        };
        if taken.iter().any(|key| key.column == column) {
            return Err(SortError::DuplicateColumn(self.column.clone()));
        }
        Ok(SortKey {
            column,
            sort: Sort::new(by, self.order),
        })
    }
}

/// 表の列に当てた並べ替えの書き方: 読めた鍵（大事な順）と、読めない語があればその誤り
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resolved {
    keys: Vec<SortKey>,
    /// 読めない語の誤り。いちばん初めのものだけ
    error: Option<SortError>,
}

impl Resolved {
    /// 読めた鍵（大事な順。列は重ならず、どれも表の中）。打っている間に、見出しへ順番と向きを出す
    #[must_use]
    pub fn keys(&self) -> &[SortKey] {
        &self.keys
    }

    /// 読めない語の誤り
    #[must_use]
    pub fn error(&self) -> Option<&SortError> {
        self.error.as_ref()
    }

    /// 並べ替えに使う鍵。読めない語が 1 つでもあるか、鍵が 1 つもなければ `None`（当てない）
    #[must_use]
    pub fn ready(&self) -> Option<SortKeys> {
        match self.error {
            Some(_) => None,
            None => SortKeys::new(self.keys.clone()),
        }
    }
}

/// `column` 列目（0 始まり）だけで並べる書き方。
/// 見出しの名前で書けなければ列の名前（`B`）で、どちらでもその列を指せなければ空
#[must_use]
pub fn query_for(sheet: &Sheet, text: &str, header: Option<usize>, column: usize) -> String {
    let name = header.and_then(|row| {
        let name = sheet.value(text, CellPos::new(row, column));
        quoted(name.trim())
    });
    let wanted = [SortKey {
        column,
        sort: Order::Ascending.into(),
    }];
    [name, Some(column_label(column))]
        .into_iter()
        .flatten()
        .find(|query| {
            let resolved = SortQuery::parse(query).resolve(sheet, text, header);
            resolved.error().is_none() && resolved.keys() == wanted
        })
        .unwrap_or_default()
}

/// 列の名前を、鍵の語として書く（要ればクォートで囲む）。クォートを含む名前・空の名前と、
/// 改行を含む名前（入力欄は 1 行）は書けない
fn quoted(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['"', '\n', '\r']) {
        return None;
    }
    let plain =
        !name.starts_with('-') && !name.contains(|ch: char| ch == ':' || ch.is_whitespace());
    Some(if plain {
        name.to_string()
    } else {
        format!("\"{name}\"")
    })
}

/// 見出しに出す印: 鍵の順番（`rank` は 0 始まり）と向き。`①↑` `②↓`（21 番目からは `(21)↑`）
#[must_use]
pub fn mark(rank: usize, order: Order) -> String {
    /// 丸付きの数字（1〜20）の先頭 `①`
    const CIRCLED_ONE: u32 = 0x2460;
    let arrow = match order {
        Order::Ascending => '↑',
        Order::Descending => '↓',
    };
    let circled = u32::try_from(rank)
        .ok()
        .filter(|&rank| rank < 20)
        .and_then(|rank| char::from_u32(CIRCLED_ONE + rank));
    match circled {
        Some(number) => format!("{number}{arrow}"),
        None => format!("({}){arrow}", rank.saturating_add(1)),
    }
}

/// 並べ替えたあとに知らせる、鍵の並び（列の名前と並べ方。大事な順）。
/// 文にするのは Shell（鍵の数だけ言葉をつなぐので、ひな形 1 つの `Message` にはできない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sorted(Vec<(String, Sort)>);

impl Sorted {
    /// 鍵ごとの、列の名前と並べ方（大事な順）
    #[must_use]
    pub fn keys(&self) -> &[(String, Sort)] {
        &self.0
    }
}

/// 並べ替えた鍵の並びを、知らせるための形にする。列は見出しの名前で（なければ列の名前 `B` で）呼ぶ
#[must_use]
pub fn describe(sheet: &Sheet, text: &str, header: Option<usize>, keys: &SortKeys) -> Sorted {
    let name = |column: usize| {
        header
            .map(|row| sheet.value(text, CellPos::new(row, column)))
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| column_label(column))
    };
    Sorted(
        keys.as_slice()
            .iter()
            .map(|key| (name(key.column), key.sort))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::Delimiter;
    use super::*;
    use proptest::prelude::*;

    const TEXT: &str = "Name,Age,Unit price,Date\n\
        b,30,1,2026-01-02\n\
        a,30,2,2025-12-31\n\
        c,4,3,2026-01-01\n";

    fn resolved(query: &str) -> Resolved {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        SortQuery::parse(query).resolve(&sheet, TEXT, Some(0))
    }

    /// 読めた鍵（列・比べ方・向き）
    fn keys(query: &str) -> Vec<(usize, SortBy, Order)> {
        resolved(query)
            .keys()
            .iter()
            .map(|key| (key.column, key.sort.by, key.sort.order))
            .collect()
    }

    fn error(query: &str) -> Option<SortError> {
        resolved(query).error().cloned()
    }

    const UP: Order = Order::Ascending;
    const DOWN: Order = Order::Descending;

    #[test]
    fn empty_query_has_no_keys_and_no_error() {
        for query in ["", "   ", "\"\"", "-\"\""] {
            assert!(SortQuery::parse(query).is_empty(), "{query:?}");
            assert_eq!(resolved(query), Resolved::default(), "{query:?}");
            assert_eq!(resolved(query).ready(), None, "{query:?}");
        }
    }

    #[test]
    fn reads_keys_in_order_of_importance() {
        assert_eq!(
            keys("Age -Date Name:az"),
            [
                (1, SortBy::Auto, UP),
                (3, SortBy::Auto, DOWN),
                (0, SortBy::Text, UP)
            ]
        );
        assert_eq!(error("Age -Date Name:az"), None);
        let ready = resolved("Age -Date").ready().expect("keys");
        assert_eq!(ready.as_slice().len(), 2);
    }

    #[test]
    fn refers_to_column_by_name_or_letter() {
        assert_eq!(
            keys("age"),
            [(1, SortBy::Auto, UP)],
            "大文字と小文字は区別しない"
        );
        assert_eq!(keys("B"), [(1, SortBy::Auto, UP)]);
        assert_eq!(
            keys("b"),
            [(1, SortBy::Auto, UP)],
            "列の名前も大文字と小文字は区別しない"
        );
        assert_eq!(keys("-D:date"), [(3, SortBy::Date, DOWN)]);
        assert_eq!(keys("\"Unit price\""), [(2, SortBy::Auto, UP)]);
        assert_eq!(keys("-\"unit price\":num"), [(2, SortBy::Number, DOWN)]);
        assert_eq!(keys("\"Unit price\":NUM"), [(2, SortBy::Number, UP)]);
    }

    #[test]
    fn every_menu_sort_can_be_written() {
        let all = [
            ("Age", SortBy::Auto, UP),
            ("-Age", SortBy::Auto, DOWN),
            ("Age:az", SortBy::Text, UP),
            ("-Age:az", SortBy::Text, DOWN),
            ("Age:num", SortBy::Number, UP),
            ("-Age:num", SortBy::Number, DOWN),
            ("Age:date", SortBy::Date, UP),
            ("-Age:date", SortBy::Date, DOWN),
            ("Age:len", SortBy::Length, UP),
            ("-Age:len", SortBy::Length, DOWN),
        ];
        for (query, by, order) in all {
            assert_eq!(keys(query), [(1, by, order)], "{query}");
        }
    }

    #[test]
    fn unknown_column_is_an_error_and_is_not_applied() {
        assert_eq!(
            error("Age Nope"),
            Some(SortError::UnknownColumn("Nope".to_string()))
        );
        assert_eq!(
            keys("Age Nope"),
            [(1, SortBy::Auto, UP)],
            "読めた鍵は見出しに出す"
        );
        assert_eq!(resolved("Age Nope").ready(), None, "当てない");
        assert_eq!(
            error("E"),
            Some(SortError::UnknownColumn("E".to_string())),
            "表の外の列"
        );
        assert_eq!(
            error("2"),
            Some(SortError::UnknownColumn("2".to_string())),
            "番号では指さない（表に出していない）"
        );
        assert_eq!(error(":num"), Some(SortError::UnknownColumn(String::new())));
        assert_eq!(error("-"), Some(SortError::UnknownColumn("-".to_string())));
        // クォートの外の空白で語が切れる
        assert_eq!(
            error("Unit price"),
            Some(SortError::UnknownColumn("Unit".to_string()))
        );
    }

    #[test]
    fn unknown_comparison_is_an_error() {
        assert_eq!(
            error("Age:number"),
            Some(SortError::UnknownComparison("number".to_string()))
        );
        assert_eq!(
            error("Age:"),
            Some(SortError::UnknownComparison(String::new()))
        );
        assert_eq!(resolved("Age:number Name").ready(), None);
        assert_eq!(keys("Age:number Name"), [(0, SortBy::Auto, UP)]);
    }

    #[test]
    fn same_column_twice_is_an_error() {
        assert_eq!(
            error("Age Name -age"),
            Some(SortError::DuplicateColumn("age".to_string()))
        );
        // 見出しの名前と列の名前で同じ列を指しても 2 度目
        assert_eq!(
            error("Age B:num"),
            Some(SortError::DuplicateColumn("B".to_string()))
        );
        assert_eq!(keys("Age B:num"), [(1, SortBy::Auto, UP)]);
    }

    #[test]
    fn reports_only_the_first_error() {
        assert_eq!(
            error("Nope Age:xx Age"),
            Some(SortError::UnknownColumn("Nope".to_string()))
        );
    }

    #[test]
    fn without_header_refers_by_letter_only() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let resolve = |query: &str| SortQuery::parse(query).resolve(&sheet, TEXT, None);
        assert_eq!(resolve("B").keys().len(), 1);
        assert_eq!(
            resolve("Age").error(),
            Some(&SortError::UnknownColumn("Age".to_string()))
        );
    }

    #[test]
    fn error_messages_name_the_word() {
        assert_eq!(
            SortError::UnknownColumn("Nope".to_string())
                .message()
                .to_string(),
            "No such column: Nope"
        );
        assert_eq!(
            SortError::UnknownComparison("xx".to_string())
                .message()
                .to_string(),
            "Unknown comparison: xx (use az, num, date or len)"
        );
        assert_eq!(
            SortError::DuplicateColumn("Age".to_string())
                .message()
                .to_string(),
            "Column given twice: Age"
        );
    }

    #[test]
    fn builds_query_for_a_column() {
        let text = "Name,Unit price,a:b,-x,\"say \"\"hi\"\"\",,Name,B\n1,2,3,4,5,6,7,8\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let query = |column: usize| query_for(&sheet, text, Some(0), column);
        assert_eq!(query(0), "Name");
        assert_eq!(query(1), "\"Unit price\"");
        assert_eq!(query(2), "\"a:b\"");
        assert_eq!(query(3), "\"-x\"");
        assert_eq!(query(4), "E", "クォートを含む名前は列の名前で");
        assert_eq!(query(5), "F", "名前のない列は列の名前で");
        assert_eq!(query(6), "G", "同じ名前の 2 つ目の列は列の名前で");
        assert_eq!(
            query(7),
            "B",
            "名前が列の名前に読める列は名前で（名前を先に見る）"
        );
        assert_eq!(query_for(&sheet, text, None, 0), "A");
        assert_eq!(query_for(&sheet, text, None, 99), "", "表にない列");
        // 列の名前がほかの列の見出しの名前になっていて、どちらでも指せない列
        let text = "x\"y\tA\n";
        let sheet = Sheet::parse(text, Delimiter::Tab);
        assert_eq!(query_for(&sheet, text, Some(0), 0), "");
    }

    #[test]
    fn marks_show_rank_and_direction() {
        assert_eq!(mark(0, UP), "①↑");
        assert_eq!(mark(1, DOWN), "②↓");
        assert_eq!(mark(19, UP), "⑳↑");
        assert_eq!(mark(20, DOWN), "(21)↓");
        assert_eq!(mark(usize::MAX, UP), format!("({})↑", usize::MAX));
    }

    #[test]
    fn describes_sorted_keys_by_header_name() {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        let describe = |query: &str, header: Option<usize>| {
            let keys = SortQuery::parse(query)
                .resolve(&sheet, TEXT, header)
                .ready()
                .expect("keys");
            super::describe(&sheet, TEXT, header, &keys)
        };
        let name = |name: &str| name.to_string();
        assert_eq!(
            describe("Age -Date:date Name:az", Some(0)).keys(),
            [
                (name("Age"), Sort::new(SortBy::Auto, UP)),
                (name("Date"), Sort::new(SortBy::Date, DOWN)),
                (name("Name"), Sort::new(SortBy::Text, UP)),
            ]
        );
        // 見出しがなければ列の名前で呼ぶ
        assert_eq!(
            describe("-B a:len", None).keys(),
            [
                (name("B"), Sort::new(SortBy::Auto, DOWN)),
                (name("A"), Sort::new(SortBy::Length, UP)),
            ]
        );
    }

    /// 列の語が空（`:num` `:`）なら、見出しが空のセルの列があっても「ない列」
    #[test]
    fn empty_column_word_never_matches_a_column_with_an_empty_header() {
        let text = "Name,,Age\nb,x,2\na,y,1\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        for query in [":num", ":", "-:az", "\"\":num"] {
            let resolved = SortQuery::parse(query).resolve(&sheet, text, Some(0));
            assert_eq!(
                resolved.error(),
                Some(&SortError::UnknownColumn(String::new())),
                "{query:?}"
            );
            assert_eq!(resolved.keys(), [], "{query:?}");
        }
        // 名前のない列は列の名前で指す
        let resolved = SortQuery::parse("B").resolve(&sheet, text, Some(0));
        assert_eq!(resolved.keys().len(), 1);
    }

    /// 入力の語と見出しの名前を、同じ関数で小文字にして比べる（大文字でも小文字でもない文字で食い違わない）
    #[test]
    fn column_name_is_compared_with_the_same_lowercasing_as_the_header() {
        // `ǅ`（U+01C5）は大文字ではないが、小文字にすると `ǆ` に変わる
        let text = "\u{1c5}x,b\n1,2\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let resolved = SortQuery::parse("\u{1c5}x").resolve(&sheet, text, Some(0));
        assert_eq!(resolved.error(), None);
        assert_eq!(resolved.keys().len(), 1);
        assert_eq!(query_for(&sheet, text, Some(0), 0), "\u{1c5}x");
    }

    /// 見出しのセルに改行があれば、1 行の入力欄には列の名前で入れる
    #[test]
    fn column_name_with_a_line_break_is_referred_to_by_letter() {
        let text = "\"first\nname\",\"a\rb\",city\nx,y,z\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        assert_eq!(query_for(&sheet, text, Some(0), 0), "A");
        assert_eq!(query_for(&sheet, text, Some(0), 1), "B");
        assert_eq!(query_for(&sheet, text, Some(0), 2), "city");
    }

    proptest! {
        /// どんな文字列も読めて（落ちない）、読めた鍵は表の中の重ならない列。
        /// 並べ替えに使う鍵ができるのは、誤りがなく鍵があるときだけ
        #[test]
        fn any_query_is_read_without_panicking(
            query in "[-a-c1-4 :\"azNUMnumdatelen\u{3000}あ]{0,24}",
            text in "[a-c1-3,\"\n ]{0,24}",
            header in prop::option::of(0usize..3),
        ) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let parsed = SortQuery::parse(&query);
            let resolved = parsed.resolve(&sheet, &text, header);
            let columns: Vec<usize> = resolved.keys().iter().map(|key| key.column).collect();
            for (index, column) in columns.iter().enumerate() {
                prop_assert!(*column < sheet.column_count());
                prop_assert!(!columns[..index].contains(column));
            }
            let ready = resolved.ready();
            prop_assert_eq!(
                ready.is_some(),
                resolved.error().is_none() && !resolved.keys().is_empty()
            );
            if let Some(ready) = ready {
                prop_assert_eq!(ready.as_slice(), resolved.keys());
            }
            if parsed.is_empty() {
                prop_assert_eq!(resolved, Resolved::default());
            }
        }

        /// 完全に任意の文字列でも落ちない
        #[test]
        fn parsing_is_total(query in any::<String>(), text in any::<String>()) {
            let sheet = Sheet::parse(&text, Delimiter::Tab);
            let _ = SortQuery::parse(&query).resolve(&sheet, &text, Some(0));
        }

        /// 列から作った書き方は、その列だけを昇順の自動で指す（書けないときは空）
        #[test]
        fn query_for_a_column_refers_to_that_column(
            text in "[a-c1-3,\"\n\r :-]{0,24}",
            header in prop::option::of(0usize..2),
            column in 0usize..5,
        ) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let query = query_for(&sheet, &text, header, column);
            prop_assert!(!query.contains(['\n', '\r']), "入力欄は 1 行");
            if !query.is_empty() {
                let resolved = SortQuery::parse(&query).resolve(&sheet, &text, header);
                prop_assert_eq!(resolved.error(), None);
                prop_assert_eq!(
                    resolved.keys(),
                    [SortKey { column, sort: Order::Ascending.into() }]
                );
            }
        }

        /// セルに `\r` がある表（CRLF のまま読んだ表・セルの中の CR）でも、鍵の並びで並べた結果は、
        /// 最後の鍵から順に 1 つずつ安定に並べた結果と同じ。行の集まりは変わらず、範囲の外の行は動かない
        #[test]
        fn sorting_by_keys_with_carriage_returns_equals_stable_sorts_from_the_last_key(
            rows in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec!["", "1", "2", "10", "a", "B", "b", "a\rb", "\r", "1\r", "x\r\ny"]),
                    1..4,
                ),
                1..8,
            ),
            crlf in any::<bool>(),
            keys in prop::collection::vec((0usize..4, 0usize..5, any::<bool>()), 1..4),
            start in 0usize..3,
        ) {
            use super::super::edit::sort_rows;
            use super::super::quote;

            let delimiter = Delimiter::Comma;
            // 行の区切りが CRLF のままのテキストでは、行の最後のセルの値が `\r` で終わる
            let end = if crlf { "\r\n" } else { "\n" };
            let text: String = rows
                .iter()
                .map(|row| {
                    let cells: Vec<_> = row.iter().map(|value| quote(value, delimiter)).collect();
                    cells.join(",") + end
                })
                .collect();
            let read = |text: &str| -> Vec<Vec<String>> {
                let sheet = Sheet::parse(text, delimiter);
                (0..sheet.row_count())
                    .map(|row| {
                        (0..sheet.row_cell_count(row))
                            .map(|column| sheet.value(text, CellPos::new(row, column)).into_owned())
                            .collect()
                    })
                    .collect()
            };
            let apply = |text: &str, keys: &SortKeys| -> String {
                let sheet = Sheet::parse(text, delimiter);
                let mut text = text.to_string();
                if let Some(replacement) = sort_rows(&sheet, &text, start..sheet.row_count(), keys) {
                    text.replace_range(replacement.range, &replacement.text);
                }
                text
            };
            let keys: Vec<SortKey> = keys
                .into_iter()
                .map(|(column, by, descending)| {
                    let by = [SortBy::Auto, SortBy::Text, SortBy::Number, SortBy::Date, SortBy::Length][by];
                    let order = if descending { DOWN } else { UP };
                    SortKey { column, sort: Sort::new(by, order) }
                })
                .collect();
            let all = SortKeys::new(keys.clone()).expect("keys");
            let before = read(&text);
            let at_once = apply(&text, &all);
            let mut one_by_one = text.clone();
            for key in keys.iter().rev() {
                one_by_one = apply(&one_by_one, &SortKeys::one(key.column, key.sort));
            }
            let after = read(&at_once);
            prop_assert_eq!(&after, &read(&one_by_one));
            let kept = start.min(before.len());
            prop_assert_eq!(&after[..kept], &before[..kept], "範囲の外の行は動かない");
            let (mut sorted, mut expected) = (after, before);
            sorted.sort();
            expected.sort();
            prop_assert_eq!(sorted, expected, "行の集まりは変わらない");
            prop_assert_eq!(apply(&at_once, &all), at_once.clone(), "もう一度並べても変わらない");
            prop_assert_eq!(at_once.matches('\r').count(), text.matches('\r').count(), "CR は増えも減りもしない");
        }

        /// 語の順を入れ替えなければ、空白の数を変えても読んだ結果は同じ
        #[test]
        fn extra_spaces_between_words_do_not_matter(
            words in prop::collection::vec("-?[a-c1-4]{1,2}(:(az|num|xx))?", 0..5),
        ) {
            prop_assert_eq!(
                SortQuery::parse(&words.join(" ")),
                SortQuery::parse(&format!("  {}  ", words.join(" \t ")))
            );
        }
    }
}
