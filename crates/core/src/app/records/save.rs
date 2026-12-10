//! 保存の前の確かめ: 固定長のレコードの形に合わないまま書こうとしていないか（[`save_concerns`]）。
//!
//! 合わない所があっても、勝手に直さず止めもしない。何がどれだけ合わないかを値で返し、尋ねるかどうか・どう尋ねるか
//! は Shell が決める（尋ねるダイアログ・`!` で押し切る・`:wa` は飛ばす）。読み取り専用・ほかで書き換えられた、の
//! 確かめ（[`SaveVerdict`](crate::app::document::SaveVerdict)）とは別の型にする（あちらは本文を読まずに答え、
//! こちらは本文を全部読む）。

use super::{LengthCheck, check};
use crate::encoding::{LineEnding, TextEncoding};
use crate::records::RecordLayout;
use crate::text::TextSource;

/// 保存の前に気になる所（[`save_concerns`] だけが作る。気になる所が 1 つもなければ作らない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveConcerns {
    lines: LengthCheck,
    expected_encoding: Option<TextEncoding>,
    expected_line_ending: Option<LineEnding>,
}

impl SaveConcerns {
    /// 長さの違う行・その文字コードで書けない字のある行（数と、続いた行をまとめた範囲）。どちらもなければ
    /// [`LengthCheck::problems`] が 0
    #[must_use]
    pub const fn lines(&self) -> &LengthCheck {
        &self.lines
    }

    /// 定義の文字コード（文書の文字コードと違うときだけ）
    #[must_use]
    pub const fn expected_encoding(&self) -> Option<TextEncoding> {
        self.expected_encoding
    }

    /// 定義の改行（文書の改行がそれにそろっていないときだけ。混在も、そろっていない）
    #[must_use]
    pub const fn expected_line_ending(&self) -> Option<LineEnding> {
        self.expected_line_ending
    }

    /// 最初の合わない行（1 から数える）。長さの違う行と書けない字のある行を合わせた最初の行で、どちらもなければ
    /// `None`
    #[must_use]
    pub fn first_line(&self) -> Option<usize> {
        self.lines.marks.first().map(|lines| lines.start + 1)
    }
}

/// 保存の前に気になる所: 長さが `width` と違う行・その文字コードで書けない字のある行（[`check`]）、文書の文字コード
/// `encoding` が定義の `encoding` と違う、文書の改行 `line_ending`（そろっていればその改行、混在なら `None`）が定義の
/// `line_ending` にそろっていない。どれもなければ `None`。
///
/// 定義に `encoding`・`line_ending` を書いていなければ、それは見ない（文字で数えて文字コードを書いていない定義は、
/// 書けない字の行もない）。`UTF-8` と `UTF-8 (BOM)` は違う文字コードとして比べる。最後の改行のあとの空の行は
/// レコードに数えない（保存で終わりの改行を足しても、行は増えない）。
///
/// 読む量: レコードの行を、頭から 1 行ずつ全部読み、字ごとに定義の文字コードで符号化して長さを測る（[`check`] と
/// 同じ。時間は本文の長さに比例する。全文の写しは作らないが、行は 1 行ずつ写すことがある）。合わない行は、いったん
/// 1 行に 1 つずつ集めてから数えるので、合わない行が多いほど一時に使う量も増える。返すのは数と、続いた行をまとめた
/// 範囲（[`MAX_LENGTH_MARKS`](super::MAX_LENGTH_MARKS) 個まで）だけ。文字コードと改行は比べるだけで、本文を
/// 読まない。保存のたびに呼ぶので、画面のスレッドで呼ぶと、大きな本文ではその分だけ保存が遅れる
#[must_use]
pub fn save_concerns(
    layout: &RecordLayout,
    text: &impl TextSource,
    encoding: TextEncoding,
    line_ending: Option<LineEnding>,
) -> Option<SaveConcerns> {
    let lines = check(layout, text);
    let expected_encoding = layout.encoding().filter(|&expected| expected != encoding);
    let expected_line_ending = layout
        .line_ending()
        .filter(|&expected| line_ending != Some(expected));
    let concerns = SaveConcerns {
        lines,
        expected_encoding,
        expected_line_ending,
    };
    let any = concerns.lines.problems() > 0
        || concerns.expected_encoding.is_some()
        || concerns.expected_line_ending.is_some();
    any.then_some(concerns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::LanguageDefinition;
    use crate::text::StringText;

    /// 作り話のレイアウト: 幅は 6 で、桁は Shift_JIS のバイトで数え、改行は CRLF を期待する
    const DEFINITION: &str = r#"
name = "Sample Records"
[records]
width = 6
encoding = "Shift_JIS"
line_ending = "CRLF"
"#;

    fn layout_of(definition: &str) -> RecordLayout {
        LanguageDefinition::parse(definition)
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }

    /// 定義のとおりの文字コード・改行で、`text` の気になる所
    fn concerns(text: &str) -> Option<SaveConcerns> {
        save_concerns(
            &layout_of(DEFINITION),
            &StringText::new(text),
            TextEncoding::ShiftJis,
            Some(LineEnding::Crlf),
        )
    }

    #[test]
    fn nothing_to_ask_when_everything_matches() {
        assert_eq!(concerns("01見本\n02ｱｲｳｴ\n"), None);
        assert_eq!(concerns("01見本"), None, "改行で終わらない最後の行");
        assert_eq!(concerns(""), None);
    }

    #[test]
    fn lines_of_the_wrong_length_or_with_unencodable_chars() {
        let found = concerns("01見本\nshort\n\n01😀\n01見本\n").unwrap();
        assert_eq!(found.lines().wrong_length, 2, "短い行と、途中の空の行");
        assert_eq!(found.lines().unencodable, 1);
        assert_eq!(found.lines().marks, vec![1..4]);
        assert_eq!(found.first_line(), Some(2));
        assert_eq!(
            (found.expected_encoding(), found.expected_line_ending()),
            (None, None)
        );
        // 最初の行は、2 つを合わせた最初
        assert_eq!(
            concerns("01見本\n01€a\n01\n").unwrap().first_line(),
            Some(2)
        );
        assert_eq!(concerns("toolong\n").unwrap().first_line(), Some(1));
    }

    /// 文字コードと改行は、定義に書いたものと比べる。`UTF-8` と `UTF-8 (BOM)` は違う。混在は、そろっていない
    #[test]
    fn the_encoding_and_line_endings_are_compared_with_the_layout() {
        let layout = layout_of(DEFINITION);
        let text = StringText::new("01見本\n");
        let found =
            save_concerns(&layout, &text, TextEncoding::Utf8, Some(LineEnding::Lf)).unwrap();
        assert_eq!(found.lines().problems(), 0);
        assert_eq!(found.first_line(), None);
        assert_eq!(found.expected_encoding(), Some(TextEncoding::ShiftJis));
        assert_eq!(found.expected_line_ending(), Some(LineEnding::Crlf));
        let mixed = save_concerns(&layout, &text, TextEncoding::ShiftJis, None).unwrap();
        assert_eq!(
            (mixed.expected_encoding(), mixed.expected_line_ending()),
            (None, Some(LineEnding::Crlf))
        );
        let utf8 = layout_of(&DEFINITION.replace("Shift_JIS", "UTF-8"));
        let bom =
            save_concerns(&utf8, &text, TextEncoding::Utf8Bom, Some(LineEnding::Crlf)).unwrap();
        assert_eq!(bom.expected_encoding(), Some(TextEncoding::Utf8));
        assert_eq!(
            save_concerns(
                &utf8,
                &StringText::new("012見\n"),
                TextEncoding::Utf8,
                Some(LineEnding::Crlf)
            ),
            None
        );
    }

    /// 定義に書いていないものは見ない
    #[test]
    fn what_the_layout_does_not_say_is_not_checked() {
        let chars = layout_of("name = \"Chars\"\n[records]\nwidth = 4\nunit = \"char\"\n");
        let text = StringText::new("01見€\n");
        for (encoding, line_ending) in [
            (TextEncoding::Utf8, Some(LineEnding::Lf)),
            (TextEncoding::EucJp, None),
        ] {
            assert_eq!(save_concerns(&chars, &text, encoding, line_ending), None);
        }
        let found =
            save_concerns(&chars, &StringText::new("01見\n"), TextEncoding::Utf8, None).unwrap();
        assert_eq!(found.lines().wrong_length, 1);
        assert_eq!(
            (found.expected_encoding(), found.expected_line_ending()),
            (None, None)
        );
    }
}
