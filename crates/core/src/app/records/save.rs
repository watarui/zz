//! 保存の前の確かめ: 固定長のレコードの形に合わないまま書こうとしていないか（[`save_concerns`]）。
//!
//! 合わない所があっても、勝手に直さず止めもしない。何がどれだけ合わないかを値で返し、尋ねるかどうか・どう尋ねるか
//! は Shell が決める（尋ねるダイアログ・`!` で押し切る・`:wa` は飛ばす）。読み取り専用・ほかで書き換えられた、の
//! 確かめ（[`SaveVerdict`](crate::app::document::SaveVerdict)）とは別の型にする（あちらは本文を読まずに答え、
//! こちらは本文を全部読む）。

use super::{LengthCheck, check, check_with};
use crate::encoding::{CodeWidths, LineEnding, TextEncoding};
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
/// 読まない。保存のたびに呼ぶので、画面のスレッドで呼ぶと、大きな本文ではその分だけ保存が遅れる。
///
/// ファイルの符号の表は使わない（標準の書き方で数える。表で数えるには [`save_concerns_with`]）
#[must_use]
pub fn save_concerns(
    layout: &RecordLayout,
    text: &impl TextSource,
    encoding: TextEncoding,
    line_ending: Option<LineEnding>,
) -> Option<SaveConcerns> {
    concerns_of(check(layout, text), layout, encoding, line_ending)
}

/// 保存の前に気になる所（[`save_concerns`] と同じ）。ファイルの符号の表 `codes` にある字は、そのファイルの符号で
/// 書けるので、「書けない字のある行」に数えない（外字・補助漢字のある行は、長さが合っていれば尋ねない）
#[must_use]
pub fn save_concerns_with(
    layout: &RecordLayout,
    text: &impl TextSource,
    encoding: TextEncoding,
    line_ending: Option<LineEnding>,
    codes: &CodeWidths,
) -> Option<SaveConcerns> {
    concerns_of(
        check_with(layout, text, codes),
        layout,
        encoding,
        line_ending,
    )
}

/// 確かめた行と、文書の文字コード・改行を、気になる所にまとめる（どれもなければ `None`）
fn concerns_of(
    lines: LengthCheck,
    layout: &RecordLayout,
    encoding: TextEncoding,
    line_ending: Option<LineEnding>,
) -> Option<SaveConcerns> {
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
    use crate::encoding::{decode_as, encode_char};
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

    /// 定義のとおりの文字コード・改行で、ファイルの符号の表 `codes` を通した `text` の気になる所
    fn concerns_with(text: &str, codes: &CodeWidths) -> Option<SaveConcerns> {
        save_concerns_with(
            &layout_of(DEFINITION),
            &StringText::new(text),
            TextEncoding::ShiftJis,
            Some(LineEnding::Crlf),
            codes,
        )
    }

    /// 作り話の外字（`F040` = U+E000）のある 6 バイトの行と、そのファイルの符号の表
    fn with_user_defined_char() -> (String, CodeWidths) {
        let mut body = vec![b'0', b'1', 0xF0, 0x40];
        body.extend_from_slice(
            encode_char('見', TextEncoding::ShiftJis)
                .unwrap()
                .as_bytes(),
        );
        let file = decode_as(&body[..], TextEncoding::ShiftJis).unwrap();
        let codes = file.original_bytes.as_ref().unwrap().code_widths();
        (file.text.as_str().to_string(), codes)
    }

    /// 外字のある行は、ファイルの符号の表があれば桁が数えられる（読んだときの符号で書ける）ので、保存のときに
    /// 尋ねない。表がなければ、今までどおり「書けない字のある行」として尋ねる
    #[test]
    fn nothing_to_ask_about_lines_with_characters_in_the_file_codes() {
        let (line, codes) = with_user_defined_char();
        let text = format!("{line}\n01見本\n");
        let asked = concerns(&text).unwrap();
        assert_eq!(asked.lines().unencodable, 1, "表がなければ尋ねる");
        assert_eq!(asked.first_line(), Some(1));
        assert_eq!(concerns_with(&text, &codes), None, "表があれば尋ねない");
        // 表にある字でも、長さの違う行は尋ねる（桁が数えられるから分かる）
        let short = concerns_with(&format!("{line}\n01\u{E000}\n"), &codes).unwrap();
        assert_eq!(
            (short.lines().wrong_length, short.lines().unencodable),
            (1, 0)
        );
        assert_eq!(short.first_line(), Some(2));
        // 表にない字は、今までどおり「書けない字」
        let outside = concerns_with("01😀\n", &codes).unwrap();
        assert_eq!(outside.lines().unencodable, 1);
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
