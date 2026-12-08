//! 表の並べ替えバーの書き方（複数の列で 1 回で並べ替える）。
//!
//! 鍵を、大事な順に空白で区切って 1 行に書く（Parse, Don't Validate: 入力欄の文字列を [`SortQuery`] に直し、
//! 表の列に当てて [`Resolved`] にしてから使う）。どんな文字列も読める（total function）。読めない語は
//! 黙って捨てず、[`Resolved::error`] で知らせ、並べ替えに使う鍵（[`Resolved::ready`]）を作らない。
//!
//! ```text
//! B               B 列で（数は数として、ほかは文字列として。昇順）
//! -C              C 列の逆順（降順）
//! B:az            文字列として（:num 数、:date 日付、:len 文字数）
//! B -C A:az       B が同じ行は C の逆順で、それも同じ行は A で
//! ```
//!
//! 列は表の上に出す英字（`A` `B` … `AA`。[`super::a1`]）だけで指す。決め方は絞り込み（[`super::filter`]）と
//! 同じで、大文字の英字だけを列と読み、見出しの名前では指さない。並べ替えには語そのものを探す読み方がないので、
//! 小文字（`b`）・見出しの名前（`Age`）・クォートで囲んだ語（`"Unit price"`）は「その列はありません」。
//! 比べ方（`:az` `:num` `:date` `:len`）は、大文字と小文字を区別しない。

use super::Sheet;
use super::a1::column_label;
use super::edit::{Order, Sort, SortBy, SortKey, SortKeys};
use super::filter::resolve;
use crate::i18n::Message;

/// 解析済みの並べ替えの書き方（鍵の語の並び。表の列にはまだ当てていない）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SortQuery {
    words: Vec<Word>,
}

/// 鍵の語 1 つ（`[-]列[:比べ方]`）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    /// 列の語（書かれたまま。クォートも外さない）。大文字の英字だけなら列の英字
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
    /// 表にない列（書いた語。大文字の英字でない語も）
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

    /// 語を表 `sheet` の列に当てる（見るのは表の幅だけ）
    #[must_use]
    pub fn resolve(&self, sheet: &Sheet) -> Resolved {
        let mut resolved = Resolved::default();
        for word in &self.words {
            match word.resolve(sheet, &resolved.keys) {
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
        // 列の語は書かれたまま（クォートも残す。クォートで囲んだ語は列を指さない）
        let mut column = String::new();
        // クォートの外の、初めの `:` の後ろ（クォートは外す）
        let mut comparison: Option<String> = None;
        let mut in_quotes = false;
        let mut end = body.len();
        for (at, ch) in body.char_indices() {
            if ch == '"' {
                in_quotes = !in_quotes;
                if comparison.is_none() {
                    column.push(ch);
                }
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
        // `""` のように中身のない語は、書いていないのと同じ
        let blank = column.chars().all(|ch| ch == '"' || ch.is_whitespace());
        if blank && comparison.is_none() {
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
    fn resolve(&self, sheet: &Sheet, taken: &[SortKey]) -> Result<SortKey, SortError> {
        let column = resolve(&self.column, sheet)
            .ok_or_else(|| SortError::UnknownColumn(self.column.clone()))?;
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

/// `column` 列目（0 始まり）だけで並べる書き方。いつも英字（`B`）
#[must_use]
pub fn query_for(column: usize) -> String {
    column_label(column)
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

/// 並べ替えたあとに知らせる、鍵の並び（列の英字と並べ方。大事な順）。
/// 文にするのは Shell（鍵の数だけ言葉をつなぐので、ひな形 1 つの `Message` にはできない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sorted(Vec<(String, Sort)>);

impl Sorted {
    /// 鍵ごとの、列の英字と並べ方（大事な順）
    #[must_use]
    pub fn keys(&self) -> &[(String, Sort)] {
        &self.0
    }
}

/// 並べ替えた鍵の並びを、知らせるための形にする。列は英字（`B`）で呼ぶ（並べ替えバーに書くのと同じ）
#[must_use]
pub fn describe(keys: &SortKeys) -> Sorted {
    Sorted(
        keys.as_slice()
            .iter()
            .map(|key| (column_label(key.column), key.sort))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::Delimiter;
    use super::super::a1::parse_column_label;
    use super::*;
    use proptest::prelude::*;

    const TEXT: &str = "Name,Age,Unit price,Date\n\
        b,30,1,2026-01-02\n\
        a,30,2,2025-12-31\n\
        c,4,3,2026-01-01\n";

    fn resolved(query: &str) -> Resolved {
        let sheet = Sheet::parse(TEXT, Delimiter::Comma);
        SortQuery::parse(query).resolve(&sheet)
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

    fn unknown(column: &str) -> SortError {
        SortError::UnknownColumn(column.to_string())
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
            keys("B -D A:az"),
            [
                (1, SortBy::Auto, UP),
                (3, SortBy::Auto, DOWN),
                (0, SortBy::Text, UP)
            ]
        );
        assert_eq!(error("B -D A:az"), None);
        let ready = resolved("B -D").ready().expect("keys");
        assert_eq!(ready.as_slice().len(), 2);
    }

    /// 列は大文字の英字だけで指す。小文字・見出しの名前・クォートで囲んだ語・英字でない字の混じった語は、
    /// 表にない列（並べ替えには語そのものを探す読み方がない）
    #[test]
    fn refers_to_column_by_letter_only() {
        assert_eq!(keys("B"), [(1, SortBy::Auto, UP)]);
        assert_eq!(keys("-D:date"), [(3, SortBy::Date, DOWN)]);
        assert_eq!(
            keys("C:NUM"),
            [(2, SortBy::Number, UP)],
            "比べ方は大文字と小文字を区別しない"
        );
        assert_eq!(error("b"), Some(unknown("b")));
        assert_eq!(error("Age"), Some(unknown("Age")));
        assert_eq!(error("age"), Some(unknown("age")));
        assert_eq!(
            error("\"B\""),
            Some(unknown("\"B\"")),
            "書いたとおりに知らせる"
        );
        assert_eq!(
            error("-\"Unit price\":num"),
            Some(unknown("\"Unit price\""))
        );
        assert_eq!(error("B2"), Some(unknown("B2")));
        assert_eq!(error("Ｂ"), Some(unknown("Ｂ")));
    }

    #[test]
    fn every_menu_sort_can_be_written() {
        let all = [
            ("B", SortBy::Auto, UP),
            ("-B", SortBy::Auto, DOWN),
            ("B:az", SortBy::Text, UP),
            ("-B:az", SortBy::Text, DOWN),
            ("B:num", SortBy::Number, UP),
            ("-B:num", SortBy::Number, DOWN),
            ("B:date", SortBy::Date, UP),
            ("-B:date", SortBy::Date, DOWN),
            ("B:len", SortBy::Length, UP),
            ("-B:len", SortBy::Length, DOWN),
        ];
        for (query, by, order) in all {
            assert_eq!(keys(query), [(1, by, order)], "{query}");
        }
    }

    #[test]
    fn unknown_column_is_an_error_and_is_not_applied() {
        assert_eq!(error("B Nope"), Some(unknown("Nope")));
        assert_eq!(
            keys("B Nope"),
            [(1, SortBy::Auto, UP)],
            "読めた鍵は見出しに出す"
        );
        assert_eq!(resolved("B Nope").ready(), None, "当てない");
        assert_eq!(error("E"), Some(unknown("E")), "表の外の列");
        assert_eq!(
            error("2"),
            Some(unknown("2")),
            "番号では指さない（表に出していない）"
        );
        assert_eq!(error(":num"), Some(unknown("")));
        assert_eq!(error("-"), Some(unknown("-")));
        // クォートの外の空白で語が切れる
        assert_eq!(error("Unit price"), Some(unknown("Unit")));
    }

    #[test]
    fn unknown_comparison_is_an_error() {
        assert_eq!(
            error("B:number"),
            Some(SortError::UnknownComparison("number".to_string()))
        );
        assert_eq!(
            error("B:"),
            Some(SortError::UnknownComparison(String::new()))
        );
        assert_eq!(resolved("B:number A").ready(), None);
        assert_eq!(keys("B:number A"), [(0, SortBy::Auto, UP)]);
    }

    #[test]
    fn same_column_twice_is_an_error() {
        assert_eq!(
            error("B A -B"),
            Some(SortError::DuplicateColumn("B".to_string()))
        );
        assert_eq!(keys("B -B:num"), [(1, SortBy::Auto, UP)]);
    }

    #[test]
    fn reports_only_the_first_error() {
        assert_eq!(error("Nope B:xx B"), Some(unknown("Nope")));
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
            SortError::DuplicateColumn("B".to_string())
                .message()
                .to_string(),
            "Column given twice: B"
        );
    }

    #[test]
    fn builds_query_for_a_column() {
        assert_eq!(query_for(0), "A");
        assert_eq!(query_for(7), "H");
        assert_eq!(query_for(27), "AB");
    }

    #[test]
    fn marks_show_rank_and_direction() {
        assert_eq!(mark(0, UP), "①↑");
        assert_eq!(mark(1, DOWN), "②↓");
        assert_eq!(mark(19, UP), "⑳↑");
        assert_eq!(mark(20, DOWN), "(21)↓");
        assert_eq!(mark(usize::MAX, UP), format!("({})↑", usize::MAX));
    }

    /// 並べ替えたあとの知らせは、列を英字で呼ぶ（見出しの名前では呼ばない）
    #[test]
    fn describes_sorted_keys_by_letter() {
        let ready = resolved("B -D:date A:az").ready().expect("keys");
        let name = |name: &str| name.to_string();
        assert_eq!(
            describe(&ready).keys(),
            [
                (name("B"), Sort::new(SortBy::Auto, UP)),
                (name("D"), Sort::new(SortBy::Date, DOWN)),
                (name("A"), Sort::new(SortBy::Text, UP)),
            ]
        );
        let far = SortKeys::one(27, Sort::new(SortBy::Length, DOWN));
        assert_eq!(
            describe(&far).keys(),
            [(name("AB"), Sort::new(SortBy::Length, DOWN))]
        );
    }

    /// 列の語が空（`:num` `:`）なら、表にない列。見出しが空の列は、ほかの列と同じく英字で指す
    #[test]
    fn empty_column_word_is_an_unknown_column() {
        let text = "Name,,Age\nb,x,2\na,y,1\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        for query in [":num", ":", "-:az"] {
            let resolved = SortQuery::parse(query).resolve(&sheet);
            assert_eq!(
                resolved.error(),
                Some(&SortError::UnknownColumn(String::new())),
                "{query:?}"
            );
            assert_eq!(resolved.keys(), [], "{query:?}");
        }
        assert_eq!(
            SortQuery::parse("\"\":num").resolve(&sheet).error(),
            Some(&SortError::UnknownColumn("\"\"".to_string()))
        );
        assert_eq!(SortQuery::parse("B").resolve(&sheet).keys().len(), 1);
    }

    proptest! {
        /// どんな文字列も読めて（落ちない）、読めた鍵は表の中の重ならない列。
        /// 並べ替えに使う鍵ができるのは、誤りがなく鍵があるときだけ
        #[test]
        fn any_query_is_read_without_panicking(
            query in "[-a-cA-C1-4 :\"azNUMnumdatelen\u{3000}あ]{0,24}",
            text in "[a-c1-3,\"\n ]{0,24}",
        ) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let parsed = SortQuery::parse(&query);
            let resolved = parsed.resolve(&sheet);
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
            let _ = SortQuery::parse(&query).resolve(&sheet);
        }

        /// 列の語が大文字の英字だけなら、その英字の列（表になければ「その列はありません」）。
        /// 小文字・数字・全角の英字が混じるか、クォートで囲めば、いつも「その列はありません」
        #[test]
        fn only_uppercase_letters_name_a_column(
            column in "[a-cA-C1Ｂ]{1,3}",
            quoted in any::<bool>(),
            descending in any::<bool>(),
            by in prop::sample::select(vec![("", SortBy::Auto), (":num", SortBy::Number), (":AZ", SortBy::Text)]),
        ) {
            let sheet = Sheet::parse(TEXT, Delimiter::Comma);
            let written = if quoted { format!("\"{column}\"") } else { column.clone() };
            let (sign, order) = if descending { ("-", DOWN) } else { ("", UP) };
            let resolved = SortQuery::parse(&format!("{sign}{written}{}", by.0)).resolve(&sheet);
            let letters = !quoted && column.bytes().all(|byte| byte.is_ascii_uppercase());
            let index = parse_column_label(&column).filter(|&index| letters && index < sheet.column_count());
            if let Some(index) = index {
                prop_assert_eq!(resolved.error(), None);
                prop_assert_eq!(
                    resolved.keys(),
                    [SortKey { column: index, sort: Sort::new(by.1, order) }]
                );
            } else {
                prop_assert_eq!(resolved.error(), Some(&SortError::UnknownColumn(written)));
                prop_assert_eq!(resolved.keys(), []);
            }
        }

        /// 列から作った書き方は英字だけで、表の中の列ならその列だけを昇順の自動で指す（表の外なら「その列はありません」）
        #[test]
        fn query_for_a_column_refers_to_that_column(column in 0usize..1000, width in 1usize..800) {
            let text = ",".repeat(width - 1) + "\n";
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            prop_assert_eq!(sheet.column_count(), width);
            let query = query_for(column);
            prop_assert!(query.bytes().all(|byte| byte.is_ascii_uppercase()), "{:?}", query);
            let resolved = SortQuery::parse(&query).resolve(&sheet);
            if column < width {
                prop_assert_eq!(resolved.error(), None);
                prop_assert_eq!(
                    resolved.keys(),
                    [SortKey { column, sort: Order::Ascending.into() }]
                );
            } else {
                prop_assert_eq!(resolved.error(), Some(&SortError::UnknownColumn(query)));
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
            use super::super::{CellPos, quote};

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
            words in prop::collection::vec("-?[a-cA-C1-4]{1,2}(:(az|num|xx))?", 0..5),
        ) {
            prop_assert_eq!(
                SortQuery::parse(&words.join(" ")),
                SortQuery::parse(&format!("  {}  ", words.join(" \t ")))
            );
        }
    }
}
