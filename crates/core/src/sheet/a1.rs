//! 表計算ソフトと同じセルの呼び名（A1 の書き方）。
//!
//! 列は A, B, C … Z, AA, AB … ZZ, AAA …（26 文字の、0 を持たない 26 進。左から 0 始まりの列の番号と 1 対 1）、
//! 行は 1 始まりの数で、`B11` は 11 行目の 2 列目（[`CellPos`] では行 10・列 1）。行の数は、表の左に出す
//! 行番号と同じ（見出しの行も数える。見出しの行が 1 行目なら、その下の行が 2 行目）。
//!
//! 読むときは大文字と小文字を区別しない（`b11` も `B11`）。書くときは大文字。`$B$11` のような書き方・範囲
//! （`A1:B2`）・前後の空白は読まない。

use super::CellPos;

/// 列の名前に使う文字
const ALPHABET: &[u8; 26] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// 列の名前の文字の数（A〜Z）
const LETTERS: usize = ALPHABET.len();

/// 列の名前（0 → `A`、25 → `Z`、26 → `AA`、701 → `ZZ`、702 → `AAA`）
#[must_use]
pub fn column_label(column: usize) -> String {
    let mut letters = Vec::new();
    let mut rest = column;
    loop {
        letters.push(ALPHABET[rest % LETTERS]);
        if rest < LETTERS {
            break;
        }
        rest = rest / LETTERS - 1;
    }
    letters
        .iter()
        .rev()
        .map(|&letter| char::from(letter))
        .collect()
}

/// 列の名前を、0 始まりの列の番号にする（大文字と小文字は区別しない）。英字（ASCII）だけでできていない・空・
/// 大きすぎて数にできないときは `None`
#[must_use]
pub fn parse_column_label(label: &str) -> Option<usize> {
    let mut number: usize = 0;
    for byte in label.bytes() {
        if !byte.is_ascii_alphabetic() {
            return None;
        }
        let value = usize::from(byte.to_ascii_uppercase() - b'A') + 1;
        number = number.checked_mul(LETTERS)?.checked_add(value)?;
    }
    // 1 文字以上あれば 1 以上（空なら 0 のままで、読めない）
    number.checked_sub(1)
}

impl CellPos {
    /// `B11` のようなセルの名前を読む（大文字と小文字は区別しない）。列の英字のあとに 1 以上の行の数字が
    /// 続く形だけを読み、ほかの形（空白・`$`・`+`・行の 0・数にできないほど大きい番号）は `None`。
    /// 表の大きさは見ない（表の外のセルも読む）
    #[must_use]
    pub fn parse_a1(name: &str) -> Option<Self> {
        let digits = name.find(|ch: char| ch.is_ascii_digit())?;
        let (letters, row) = name.split_at(digits);
        let column = parse_column_label(letters)?;
        if !row.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let row = row.parse::<usize>().ok()?.checked_sub(1)?;
        Some(Self::new(row, column))
    }

    /// セルの名前（`B11`。列は大文字）
    #[must_use]
    pub fn to_a1(self) -> String {
        let mut name = column_label(self.column);
        name.push_str(&self.row.saturating_add(1).to_string());
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn labels_columns_like_a_spreadsheet() {
        let labels: Vec<String> = [0, 1, 25, 26, 27, 51, 52, 701, 702, 18_277, 18_278]
            .into_iter()
            .map(column_label)
            .collect();
        assert_eq!(
            labels,
            [
                "A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA", "ZZZ", "AAAA"
            ]
        );
        assert!(
            !column_label(usize::MAX).is_empty(),
            "どんな番号にも名前がある"
        );
    }

    #[test]
    fn reads_column_labels_in_either_case() {
        assert_eq!(parse_column_label("A"), Some(0));
        assert_eq!(parse_column_label("z"), Some(25));
        assert_eq!(parse_column_label("aA"), Some(26));
        assert_eq!(parse_column_label("AB"), Some(27));
        assert_eq!(parse_column_label("ZZ"), Some(701));
        for wrong in ["", "1", "A1", " A", "A ", "Å", "Ａ", "-", "$A"] {
            assert_eq!(parse_column_label(wrong), None, "{wrong:?}");
        }
        assert_eq!(
            parse_column_label(&"Z".repeat(40)),
            None,
            "数にできないほど大きい"
        );
    }

    #[test]
    fn reads_cell_names() {
        assert_eq!(CellPos::parse_a1("B11"), Some(CellPos::new(10, 1)));
        assert_eq!(CellPos::parse_a1("b11"), Some(CellPos::new(10, 1)));
        assert_eq!(CellPos::parse_a1("A1"), Some(CellPos::new(0, 0)));
        assert_eq!(CellPos::parse_a1("AB5"), Some(CellPos::new(4, 27)));
        assert_eq!(CellPos::parse_a1("aa100"), Some(CellPos::new(99, 26)));
        assert_eq!(
            CellPos::parse_a1("A01"),
            Some(CellPos::new(0, 0)),
            "行の頭の 0 は数の書き方として読む"
        );
        for wrong in [
            "",
            "B",
            "11",
            "1B",
            "B0",
            "B00",
            "B-1",
            "B+1",
            "B 11",
            " B11",
            "B11 ",
            "$B$11",
            "B1C",
            "B1.5",
            "A1:B2",
            "Ｂ11",
            "B１",
            "B99999999999999999999999",
        ] {
            assert_eq!(CellPos::parse_a1(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn writes_cell_names() {
        assert_eq!(CellPos::new(10, 1).to_a1(), "B11");
        assert_eq!(CellPos::new(0, 0).to_a1(), "A1");
        assert_eq!(CellPos::new(4, 27).to_a1(), "AB5");
    }

    /// 往復で元に戻る列の番号の上限（これより大きい番号は、名前の値が `usize` に収まらないことがある）
    const LARGEST: usize = usize::MAX / LETTERS;

    proptest! {
        #[test]
        fn column_label_round_trips(column in 0..=LARGEST) {
            let label = column_label(column);
            prop_assert!(label.bytes().all(|byte| byte.is_ascii_uppercase()), "{}", label);
            prop_assert_eq!(parse_column_label(&label), Some(column));
            prop_assert_eq!(parse_column_label(&label.to_ascii_lowercase()), Some(column));
        }

        #[test]
        fn parsed_label_is_written_back_in_uppercase(label in "[A-Za-z]{1,8}") {
            let column = parse_column_label(&label).expect("英字だけなら読める");
            prop_assert_eq!(column_label(column), label.to_ascii_uppercase());
        }

        /// 名前は、短いものほど・同じ長さなら辞書の順で前のものほど、左の列
        #[test]
        fn labels_keep_the_order_of_columns(a in 0usize..1_000_000, b in 0usize..1_000_000) {
            let (left, right) = (column_label(a), column_label(b));
            prop_assert_eq!((left.len(), &left).cmp(&(right.len(), &right)), a.cmp(&b));
        }

        #[test]
        fn cell_name_round_trips(row in 0..usize::MAX - 1, column in 0..=LARGEST) {
            let pos = CellPos::new(row, column);
            prop_assert_eq!(CellPos::parse_a1(&pos.to_a1()), Some(pos));
            prop_assert_eq!(CellPos::parse_a1(&pos.to_a1().to_ascii_lowercase()), Some(pos));
        }

        /// どんな文字列でも落ちない。読めたなら、書き直すと大文字にした同じ名前（行の頭の 0 は除く）
        #[test]
        fn parsing_any_text_is_total(name in "[A-Za-z0-9 $+-]{0,12}") {
            if let Some(pos) = CellPos::parse_a1(&name) {
                let without_zeros = {
                    let digits = name.find(|ch: char| ch.is_ascii_digit()).unwrap();
                    let (letters, row) = name.split_at(digits);
                    format!("{letters}{}", row.trim_start_matches('0'))
                };
                prop_assert_eq!(pos.to_a1(), without_zeros.to_ascii_uppercase());
            }
        }
    }
}
