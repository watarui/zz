//! 置換文字列。次の規則で読む。
//!
//! - `$` のあとの数字はキャプチャグループの参照（`$0` は一致した全体）。
//!   読む桁数は、グループの数を 10 進で書いたときの桁数まで（グループが 9 個以下なら 1 桁だけ。
//!   `$12` は「`$1` と `2`」）。ないグループや一致しなかったグループは空文字列になる。
//! - `$` のあとが数字でなければ、`$` はそのまま。
//! - `\` は次の 1 文字をそのまま出す（`\$` → `$`、`\\` → `\`、`\1` → `1`）。末尾の `\` は消える。
//! - `&` に特別な意味はない。
//!
//! `regex` crate の `Captures::expand`（`$name` `${1}` を受け付け、`\` で逃がさない）とは規則が違うので使わない。
//!
//! Vim の `:s` の置換文字列（`\1` `&` `\u` `\U` …）は、Vim の側が読んで [`Replacement::from_pieces`] で組み立てる。
//! 大文字・小文字の指定（[`CaseChange`]）はその形でしか作れず、上の書き方からは作られない（検索バーの置換は変わらない）。

use regex::Captures;
use unicode_segmentation::UnicodeSegmentation;

/// 読み取り済みの置換文字列。
///
/// Parse, Don't Validate: 置換のたびに文字列を読み直さず、[`super::SearchQuery::replacement`] で
/// 一度だけ「文字列」と「グループの参照」の並びに読む。どんな文字列も読めるので、作るのは total function。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pieces: Vec<ReplacementPiece>,
}

/// 置換文字列の部品
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplacementPiece {
    /// そのまま入れる文字列
    Text(String),
    /// キャプチャグループ（0 は一致した全体）。ないグループや一致しなかったグループは空文字列
    Group(usize),
    /// ここから後ろに入れる文字の大文字・小文字を変える
    Case(CaseChange),
}

/// 置換で入れる文字の大文字・小文字を変える指定（Vim の `:s` の置換文字列の `\u` `\l` `\U` `\L` `\e` `\E`）。
///
/// 1 文字だけの指定（`\u` `\l`）は、ずっと続く指定（`\U` `\L`）より先に効く（`\L\u` と `\u\L` はどちらも
/// 「最初の 1 文字を大文字、残りを小文字」。Neovim と同じ）。指定は文字列とグループの区切りをまたいで続き、
/// 空のグループでは消えない（次に入る文字に効く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseChange {
    /// `\u`: 次の 1 文字を大文字に
    UpperNext,
    /// `\l`: 次の 1 文字を小文字に
    LowerNext,
    /// `\U`: 終わりの指定までの文字を大文字に
    Upper,
    /// `\L`: 終わりの指定までの文字を小文字に
    Lower,
    /// `\e` `\E`: ここまでの指定（1 文字だけの指定も）を終える
    End,
}

impl Replacement {
    /// 文字どおりに入れる置換文字列
    pub(super) fn literal(text: &str) -> Self {
        Self {
            pieces: vec![ReplacementPiece::Text(text.to_string())],
        }
    }

    /// 部品を並べて作る（Vim の `:s` の置換文字列。読み方は Vim の側にある）
    #[must_use]
    pub fn from_pieces(pieces: Vec<ReplacementPiece>) -> Self {
        Self { pieces }
    }

    /// テンプレートとして読む。`group_count` は `$0` を除くキャプチャグループの数。
    pub(super) fn template(template: &str, group_count: usize) -> Self {
        let max_digits = digit_count(group_count);
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut chars = template.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => text.extend(chars.next()),
                '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                    let mut group = 0usize;
                    for _ in 0..max_digits {
                        let Some(digit) = chars.next_if(char::is_ascii_digit) else {
                            break;
                        };
                        group = group * 10 + (digit as usize - '0' as usize);
                    }
                    if !text.is_empty() {
                        pieces.push(ReplacementPiece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(ReplacementPiece::Group(group));
                }
                _ => text.push(ch),
            }
        }
        if !text.is_empty() {
            pieces.push(ReplacementPiece::Text(text));
        }
        Self { pieces }
    }

    /// 一致した箇所に入れる文字列
    pub(super) fn expand(&self, captures: &Captures<'_>) -> String {
        let mut expanded = String::new();
        let mut casing = Casing::default();
        for piece in &self.pieces {
            match piece {
                ReplacementPiece::Text(text) => casing.push(&mut expanded, text),
                ReplacementPiece::Group(group) => casing.push(
                    &mut expanded,
                    captures.get(*group).map_or("", |found| found.as_str()),
                ),
                ReplacementPiece::Case(change) => casing.change(*change),
            }
        }
        expanded
    }
}

/// 大文字か小文字か
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Case {
    Upper,
    Lower,
}

impl Case {
    fn apply(self, ch: char) -> char {
        match self {
            Self::Upper => upper(ch),
            Self::Lower => lower(ch),
        }
    }
}

/// いま効いている大文字・小文字の指定（[`CaseChange`]）。置換 1 回ごとに作り直す
#[derive(Debug, Default)]
struct Casing {
    /// 次の 1 文字だけ（`\u` `\l`）
    next: Option<Case>,
    /// 終わりの指定まで（`\U` `\L`）
    rest: Option<Case>,
}

impl Casing {
    fn change(&mut self, change: CaseChange) {
        match change {
            CaseChange::UpperNext => self.next = Some(Case::Upper),
            CaseChange::LowerNext => self.next = Some(Case::Lower),
            CaseChange::Upper => self.rest = Some(Case::Upper),
            CaseChange::Lower => self.rest = Some(Case::Lower),
            CaseChange::End => *self = Self::default(),
        }
    }

    /// `text` を指定どおりに変えて `out` に足す。書記素の最初の文字だけを変え、後ろの結合文字はそのまま
    /// （Neovim と同じ。結合文字は 1 文字だけの指定も使わない）
    fn push(&mut self, out: &mut String, text: &str) {
        if self.next.is_none() && self.rest.is_none() {
            out.push_str(text);
            return;
        }
        for grapheme in text.graphemes(true) {
            let mut chars = grapheme.chars();
            if let Some(first) = chars.next() {
                out.push(
                    self.next
                        .take()
                        .or(self.rest)
                        .map_or(first, |case| case.apply(first)),
                );
            }
            out.extend(chars);
        }
    }
}

/// 1 文字の大文字（Neovim と同じく、Unicode の 1 文字どうしの対応。`ß` は `ẞ`）。
///
/// Rust の `char::to_uppercase` は 2 文字以上になる対応（`ß` → `SS`）も返すので、そのときは Neovim と同じ
/// 1 文字を表で補い、なければ変えない（`ŉ` `ﬀ`）。Vim の大文字・小文字のオペレータ（`gU` `~` など）も
/// この表を使う（`:s` の `\U` と同じ結果にするため）
pub(crate) fn upper(ch: char) -> char {
    match ch {
        'ß' => 'ẞ',
        // ギリシャ文字の下書きのイオタ付き（`ᾀ` → `ᾈ`、`ᾳ` → `ᾼ`）
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
            shifted(ch, 8)
        }
        'ᾳ' | 'ῃ' | 'ῳ' => shifted(ch, 9),
        _ => single(ch.to_uppercase()).unwrap_or(ch),
    }
}

/// 1 文字の小文字（[`upper`] と同じく 1 文字どうし。`İ` は `i`）
pub(crate) fn lower(ch: char) -> char {
    match ch {
        'İ' => 'i',
        _ => single(ch.to_lowercase()).unwrap_or(ch),
    }
}

fn shifted(ch: char, by: u32) -> char {
    char::from_u32(u32::from(ch) + by).unwrap_or(ch)
}

/// ちょうど 1 文字なら、その文字
fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

/// 10 進の桁数（0 は 1 桁）
fn digit_count(value: usize) -> usize {
    std::iter::successors(Some(value), |rest| (*rest >= 10).then_some(rest / 10)).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use regex::Regex;

    fn expanded(pattern: &str, text: &str, template: &str) -> String {
        let regex = Regex::new(pattern).unwrap();
        let captures = regex.captures(text).unwrap();
        Replacement::template(template, regex.captures_len() - 1).expand(&captures)
    }

    #[test]
    fn group_references() {
        assert_eq!(
            expanded(r"(\w+)@(\w+)", "a@b", "$2 at $1 ($0)"),
            "b at a (a@b)"
        );
    }

    #[test]
    fn backslash_escapes_next_char() {
        assert_eq!(expanded("(a)", "a", r"\$1 \\ \1 &"), r"$1 \ 1 &");
        assert_eq!(expanded("(a)", "a", "x\\"), "x");
    }

    #[test]
    fn dollar_without_digits_is_literal() {
        assert_eq!(expanded("a", "a", "$ $x ${0}"), "$ $x ${0}");
    }

    #[test]
    fn reads_digits_up_to_group_count_width() {
        // グループが 1 個なら `$12` は `$1` と `2`
        assert_eq!(expanded("(a)", "a", "$12"), "a2");
        // グループが 12 個なら 2 桁まで読む
        let pattern = "(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)(l)";
        assert_eq!(expanded(pattern, "abcdefghijkl", "$12$1"), "la");
        assert_eq!(expanded(pattern, "abcdefghijkl", "$123"), "l3");
    }

    #[test]
    fn missing_or_unmatched_group_is_empty() {
        assert_eq!(expanded("(a)", "a", "[$5]"), "[]");
        assert_eq!(expanded("(a)|(b)", "a", "[$2]"), "[]");
    }

    #[test]
    fn digit_count_of_numbers() {
        assert_eq!(digit_count(0), 1);
        assert_eq!(digit_count(9), 1);
        assert_eq!(digit_count(10), 2);
        assert_eq!(digit_count(123), 3);
    }

    /// 大文字・小文字の対応は Neovim と同じ 1 文字どうし。Rust の対応が 2 文字以上になる文字は、
    /// Neovim の値を表で補う（ほかの文字は Neovim 0.12 の `toupper()` `tolower()` とすべて同じことを確かめた）
    #[test]
    fn case_mapping_matches_neovim_where_rust_gives_several_characters() {
        assert_eq!(upper('ß'), 'ẞ');
        assert_eq!(upper('ᾀ'), 'ᾈ');
        assert_eq!(upper('ᾗ'), 'ᾟ');
        assert_eq!(upper('ᾧ'), 'ᾯ');
        assert_eq!(upper('ᾳ'), 'ᾼ');
        assert_eq!(upper('ῃ'), 'ῌ');
        assert_eq!(upper('ῳ'), 'ῼ');
        assert_eq!(lower('İ'), 'i');
        // Neovim でも変わらない
        assert_eq!(upper('ŉ'), 'ŉ');
        assert_eq!(upper('ﬀ'), 'ﬀ');
        assert_eq!(upper('ᾈ'), 'ᾈ');
        // ふつうの文字
        assert_eq!(upper('a'), 'A');
        assert_eq!(upper('ǅ'), 'Ǆ');
        assert_eq!(lower('ǅ'), 'ǆ');
        assert_eq!(lower('Σ'), 'σ');
        assert_eq!(upper('ｆ'), 'Ｆ');
        assert_eq!(upper('あ'), 'あ');
    }

    #[test]
    fn case_changes_apply_to_the_first_character_of_each_grapheme() {
        let regex = Regex::new("x").unwrap();
        let captures = regex.captures("x").unwrap();
        let expand = |pieces| Replacement::from_pieces(pieces).expand(&captures);
        // 結合文字は 1 文字だけの指定を使わない
        assert_eq!(
            expand(vec![
                ReplacementPiece::Case(CaseChange::UpperNext),
                ReplacementPiece::Text("e\u{301}e".to_string()),
            ]),
            "E\u{301}e"
        );
        assert_eq!(
            expand(vec![
                ReplacementPiece::Case(CaseChange::Upper),
                ReplacementPiece::Group(0),
                ReplacementPiece::Text("e\u{301}".to_string()),
                ReplacementPiece::Case(CaseChange::End),
                ReplacementPiece::Text("e".to_string()),
            ]),
            "XE\u{301}e"
        );
    }

    fn case_change() -> impl Strategy<Value = CaseChange> {
        prop_oneof![
            Just(CaseChange::UpperNext),
            Just(CaseChange::LowerNext),
            Just(CaseChange::Upper),
            Just(CaseChange::Lower),
            Just(CaseChange::End),
        ]
    }

    fn piece() -> impl Strategy<Value = ReplacementPiece> {
        prop_oneof![
            "[a-zA-Zßİǆǅᾳ0-9 -]{0,4}".prop_map(ReplacementPiece::Text),
            (0usize..3).prop_map(ReplacementPiece::Group),
            case_change().prop_map(ReplacementPiece::Case),
        ]
    }

    proptest! {
        /// 大文字・小文字の指定は文字を 1 つずつ同じ文字の大文字か小文字に置き換えるだけで、文字を足したり
        /// 消したりしない（指定を外した結果と、文字の数も、小文字にしたものも同じ）
        #[test]
        fn case_changes_only_replace_characters_one_by_one(
            pieces in proptest::collection::vec(piece(), 0..8),
            text in "[abǅ]{0,4}",
        ) {
            let regex = Regex::new("(b)(ǅ*)").unwrap();
            let Some(captures) = regex.captures(&text) else {
                return Ok(());
            };
            let plain: Vec<ReplacementPiece> = pieces
                .iter()
                .filter(|piece| !matches!(piece, ReplacementPiece::Case(_)))
                .cloned()
                .collect();
            let with = Replacement::from_pieces(pieces).expand(&captures);
            let plain = Replacement::from_pieces(plain).expand(&captures);
            prop_assert_eq!(with.chars().count(), plain.chars().count());
            let lowered = |text: &str| text.chars().map(lower).collect::<String>();
            prop_assert_eq!(lowered(&with), lowered(&plain));
        }

        /// `\` と `$` を含まない置換文字列は、そのまま入る
        #[test]
        fn replacement_without_symbols_is_literal(text in "[^\\\\$]{0,20}", groups in 0usize..20) {
            prop_assert_eq!(
                Replacement::template(&text, groups),
                if text.is_empty() {
                    Replacement { pieces: Vec::new() }
                } else {
                    Replacement::literal(&text)
                }
            );
        }
    }
}
