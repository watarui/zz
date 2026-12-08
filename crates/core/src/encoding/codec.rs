//! バイト列と [`DecodedFile`] を相互に変換する

use encoding_rs::{EUC_JP, Encoding, SHIFT_JIS};

use super::{DetectedLineEndings, LineEnding, SaveLineEndings, TextEncoding};

/// 読み込んだファイルの中身。`text` は LF に正規化済み。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFile {
    pub text: String,
    pub encoding: TextEncoding,
    /// 読んだままのテキストにあった改行コード（`text` の `\n` と出てきた順に 1 対 1）
    pub line_endings: DetectedLineEndings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// 対応しているどの文字コードとしても読めない。
    UnknownEncoding,
    /// 指定された文字コードとしては読めない。
    Invalid(TextEncoding),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    /// その文字コードで表せない文字がある。`offset` は LF 正規化後のテキスト上の UTF-8 バイトオフセット。
    Unrepresentable {
        character: char,
        offset: usize,
        encoding: TextEncoding,
    },
}

/// 文字コードと改行コードを判別して読み込む。
///
/// 1. BOM（UTF-8 / UTF-16 LE / UTF-16 BE）
/// 2. 厳密な UTF-8
/// 3. Shift_JIS / EUC-JP（バイト列の構造と、読めた文字の日本語らしさで判定）
///
/// # Errors
///
/// どの文字コードとしても読めなければ [`DecodeError::UnknownEncoding`]。
/// BOM があるのに中身がその文字コードとして読めなければ [`DecodeError::Invalid`]。
pub fn decode(bytes: &[u8]) -> Result<DecodedFile, DecodeError> {
    for encoding in [
        TextEncoding::Utf8Bom,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
    ] {
        if bytes.starts_with(encoding.byte_order_mark()) {
            return decode_as(bytes, encoding);
        }
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(make_document(text.to_string(), TextEncoding::Utf8));
    }

    let mut best: Option<(TextEncoding, String, usize)> = None;
    for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
        if !japanese::is_valid(bytes, encoding) {
            continue;
        }
        let Some(text) = decode_body(bytes, encoding) else {
            continue;
        };
        let score = japanese::score(&text);
        // 同点なら先に並んでいる Shift_JIS を選ぶ。
        if best.as_ref().is_none_or(|(_, _, best)| score > *best) {
            best = Some((encoding, text, score));
        }
    }
    let (encoding, text, _) = best.ok_or(DecodeError::UnknownEncoding)?;
    Ok(make_document(text, encoding))
}

/// 文字コードを指定して読み込む（「指定の文字コードで開き直す」・ほかで書き換えられたファイルの読み直し用）。
/// BOM があれば取り除く。UTF-8 の BOM のあり・なしは、指定より読んだバイト列に従う（BOM のあるファイルを UTF-8 で
/// 開き直しても BOM を落とさず、ほかで BOM を消したファイルを読み直しても、次の保存で BOM を書き戻さない）。
///
/// # Errors
///
/// その文字コードとして読めなければ [`DecodeError::Invalid`]。
pub fn decode_as(bytes: &[u8], encoding: TextEncoding) -> Result<DecodedFile, DecodeError> {
    let utf8_bom = bytes.starts_with(TextEncoding::Utf8Bom.byte_order_mark());
    match encoding {
        TextEncoding::Utf8 if utf8_bom => return decode_as(bytes, TextEncoding::Utf8Bom),
        TextEncoding::Utf8Bom if !utf8_bom => return decode_as(bytes, TextEncoding::Utf8),
        _ => {}
    }
    let bom = encoding.byte_order_mark();
    let body = bytes.strip_prefix(bom).unwrap_or(bytes);
    let text = decode_body(body, encoding).ok_or(DecodeError::Invalid(encoding))?;
    Ok(make_document(text, encoding))
}

/// LF 正規化済みのテキストを、指定の改行コード（改行ごとにも指定できる）・文字コードのバイト列にする。
///
/// # Errors
///
/// その文字コードで表せない文字があれば、最初のものを [`EncodeError::Unrepresentable`] で返す。
pub fn encode(
    text: &str,
    encoding: TextEncoding,
    line_endings: &SaveLineEndings,
) -> Result<Vec<u8>, EncodeError> {
    let converted = line_endings.apply(text);
    let mut bytes = encoding.byte_order_mark().to_vec();
    match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => bytes.extend_from_slice(converted.as_bytes()),
        TextEncoding::Utf16Le => {
            bytes.extend(converted.encode_utf16().flat_map(u16::to_le_bytes));
        }
        TextEncoding::Utf16Be => {
            bytes.extend(converted.encode_utf16().flat_map(u16::to_be_bytes));
        }
        TextEncoding::ShiftJis | TextEncoding::EucJp => {
            let codec = legacy_codec(encoding);
            let (body, _, had_errors) = codec.encode(&converted);
            if had_errors {
                return Err(first_unrepresentable(text, encoding, codec));
            }
            bytes.extend_from_slice(&body);
        }
    }
    Ok(bytes)
}

/// BOM を除いた本文を読む。読めなければ `None`。
fn decode_body(body: &[u8], encoding: TextEncoding) -> Option<String> {
    match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
            std::str::from_utf8(body).ok().map(str::to_string)
        }
        TextEncoding::Utf16Le => decode_utf16(body, u16::from_le_bytes),
        TextEncoding::Utf16Be => decode_utf16(body, u16::from_be_bytes),
        TextEncoding::ShiftJis | TextEncoding::EucJp => legacy_codec(encoding)
            .decode_without_bom_handling_and_without_replacement(body)
            .map(std::borrow::Cow::into_owned),
    }
}

fn decode_utf16(body: &[u8], from_bytes: fn([u8; 2]) -> u16) -> Option<String> {
    let (units, rest) = body.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(units.iter().map(|pair| from_bytes(*pair)))
        .collect::<Result<String, _>>()
        .ok()
}

fn legacy_codec(encoding: TextEncoding) -> &'static Encoding {
    if encoding == TextEncoding::EucJp {
        EUC_JP
    } else {
        SHIFT_JIS
    }
}

/// 読んだテキストを LF にそろえる。CR がなければ、読んだ文字列をそのまま使う（写さない）
fn make_document(raw: String, encoding: TextEncoding) -> DecodedFile {
    let line_endings = DetectedLineEndings::detect(&raw);
    let normalized = match LineEnding::normalize(&raw) {
        std::borrow::Cow::Owned(normalized) => Some(normalized),
        std::borrow::Cow::Borrowed(_) => None,
    };
    DecodedFile {
        text: normalized.unwrap_or(raw),
        encoding,
        line_endings,
    }
}

fn first_unrepresentable(
    text: &str,
    encoding: TextEncoding,
    codec: &'static Encoding,
) -> EncodeError {
    let mut buffer = [0; 4];
    let (offset, character) = text
        .char_indices()
        .find(|(_, character)| codec.encode(character.encode_utf8(&mut buffer)).2)
        // 文字単位では変換できるのに全体では失敗するケースは想定しないが、念のため先頭を指す。
        .unwrap_or((0, text.chars().next().unwrap_or(' ')));
    EncodeError::Unrepresentable {
        character,
        offset,
        encoding,
    }
}

/// Shift_JIS / EUC-JP のバイト列構造の検査と、読めた文字の日本語らしさの採点。
mod japanese {
    use super::TextEncoding;

    pub(super) fn is_valid(bytes: &[u8], encoding: TextEncoding) -> bool {
        match encoding {
            TextEncoding::ShiftJis => is_valid_shift_jis(bytes),
            TextEncoding::EucJp => is_valid_euc_jp(bytes),
            _ => false,
        }
    }

    fn is_valid_shift_jis(bytes: &[u8]) -> bool {
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                0x00..=0x7F | 0xA1..=0xDF => index += 1,
                0x81..=0x9F | 0xE0..=0xFC => {
                    match bytes.get(index + 1) {
                        Some(0x40..=0x7E | 0x80..=0xFC) => {}
                        _ => return false,
                    }
                    index += 2;
                }
                _ => return false,
            }
        }
        true
    }

    fn is_valid_euc_jp(bytes: &[u8]) -> bool {
        let multibyte = |byte: Option<&u8>| matches!(byte, Some(0xA1..=0xFE));
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                0x00..=0x7F => index += 1,
                // 半角カナ
                0x8E => {
                    if !matches!(bytes.get(index + 1), Some(0xA1..=0xDF)) {
                        return false;
                    }
                    index += 2;
                }
                // JIS X 0212 補助漢字
                0x8F => {
                    if !multibyte(bytes.get(index + 1)) || !multibyte(bytes.get(index + 2)) {
                        return false;
                    }
                    index += 3;
                }
                0xA1..=0xFE => {
                    if !multibyte(bytes.get(index + 1)) {
                        return false;
                    }
                    index += 2;
                }
                _ => return false,
            }
        }
        true
    }

    /// ひらがな・カタカナ・漢字・全角記号を数える。
    /// 誤判定したときに出やすい半角カナや私用領域は数えない。
    pub(super) fn score(text: &str) -> usize {
        text.chars()
            .filter(|c| {
                matches!(u32::from(*c), 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0x3000..=0x303F | 0xFF01..=0xFF5E)
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 読んだ結果。改行がなければ改行コードは `None`、あれば `line_ending` の 1 種類
    fn doc(text: &str, encoding: TextEncoding, line_ending: LineEnding) -> DecodedFile {
        DecodedFile {
            text: text.to_string(),
            encoding,
            line_endings: if text.contains('\n') {
                DetectedLineEndings::Uniform(line_ending)
            } else {
                DetectedLineEndings::None
            },
        }
    }

    /// Shift_JIS のバイト列の形: 1 バイト（ASCII・半角カナ）と、決まった範囲の 2 バイト
    #[test]
    fn shift_jis_byte_structure() {
        let valid = |bytes: &[u8]| japanese::is_valid(bytes, TextEncoding::ShiftJis);
        assert!(valid(b"abc"));
        assert!(valid(&[0x82, 0xA0])); // あ
        assert!(valid(&[0xB1])); // 半角カナ
        assert!(valid(&[0x81, 0x40, b'a', 0xFC, 0xFC]));
        assert!(!valid(&[0x82]), "2 バイト目がない");
        assert!(!valid(&[0x82, 0x20]), "2 バイト目が範囲の外");
        assert!(!valid(&[b'a', 0x82, 0x20]));
        for lone in [0x80, 0xA0, 0xFD] {
            assert!(!valid(&[lone]), "{lone:#x}");
        }
        assert!(!japanese::is_valid(b"abc", TextEncoding::Utf8));
    }

    /// EUC-JP のバイト列の形: ASCII、2 バイト、半角カナ（0x8E）、補助漢字（0x8F の 3 バイト）
    #[test]
    fn euc_jp_byte_structure() {
        let valid = |bytes: &[u8]| japanese::is_valid(bytes, TextEncoding::EucJp);
        assert!(valid(b"abc"));
        assert!(valid(&[b'a', 0xA4, 0xA2, b'b'])); // あ
        assert!(valid(&[b'a', 0x8E, 0xB1, b'b'])); // 半角カナ
        assert!(valid(&[b'a', 0x8F, 0xA1, 0xA2, b'b'])); // 補助漢字
        for invalid in [
            &[0xA4][..],
            &[b'a', 0xA4, 0x20],
            &[0x8E],
            &[0x8E, 0xA0],
            &[0x8E, 0xB1, 0x80],
            &[0x8F, 0xA1],
            &[0x8F, 0xA1, 0x20],
            &[b'a', 0x8F, 0xA1, 0x20],
            &[0x8F, 0x20, 0xA1],
            &[0x8F, 0xA1, 0xA1, 0x80],
            &[0xA4, 0xA2, 0x80],
            &[0x80],
            &[0xFF],
        ] {
            assert!(!valid(invalid), "{invalid:x?}");
        }
    }

    #[test]
    fn empty_data_is_utf8_and_lf() {
        assert_eq!(decode(&[]), Ok(doc("", TextEncoding::Utf8, LineEnding::Lf)));
    }

    #[test]
    fn utf8() {
        assert_eq!(
            decode("a,b\nあ,い\n".as_bytes()),
            Ok(doc("a,b\nあ,い\n", TextEncoding::Utf8, LineEnding::Lf))
        );
    }

    #[test]
    fn detects_and_strips_utf8_bom() {
        let bytes = [&[0xEF, 0xBB, 0xBF], "名前,年齢\r\n".as_bytes()].concat();
        assert_eq!(
            decode(&bytes),
            Ok(doc("名前,年齢\n", TextEncoding::Utf8Bom, LineEnding::Crlf))
        );
    }

    #[test]
    fn saves_with_utf8_bom() {
        assert_eq!(
            encode(
                "a\nb",
                TextEncoding::Utf8Bom,
                &SaveLineEndings::Uniform(LineEnding::Crlf)
            ),
            Ok(vec![0xEF, 0xBB, 0xBF, 0x61, 0x0D, 0x0A, 0x62])
        );
    }

    #[test]
    fn utf16_round_trip() {
        for encoding in [TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
            let text = "絵文字😀\nline2";
            let bytes =
                encode(text, encoding, &SaveLineEndings::Uniform(LineEnding::Crlf)).unwrap();
            assert_eq!(&bytes[..2], encoding.byte_order_mark());
            assert_eq!(decode(&bytes), Ok(doc(text, encoding, LineEnding::Crlf)));
        }
    }

    #[test]
    fn shift_jis_round_trip() {
        let text = "日本語のテキスト\nｶﾀｶﾅ,①,髙\n";
        let bytes = encode(
            text,
            TextEncoding::ShiftJis,
            &SaveLineEndings::Uniform(LineEnding::Crlf),
        )
        .unwrap();
        // 「日」= 0x93FA
        assert_eq!(&bytes[..2], &[0x93, 0xFA]);
        assert_eq!(
            decode(&bytes),
            Ok(doc(text, TextEncoding::ShiftJis, LineEnding::Crlf))
        );
    }

    #[test]
    fn euc_jp_round_trip() {
        let text = "日本語のテキスト\nかな漢字\n";
        let bytes = encode(
            text,
            TextEncoding::EucJp,
            &SaveLineEndings::Uniform(LineEnding::Lf),
        )
        .unwrap();
        // 「日」= 0xC6FC
        assert_eq!(&bytes[..2], &[0xC6, 0xFC]);
        assert_eq!(
            decode(&bytes),
            Ok(doc(text, TextEncoding::EucJp, LineEnding::Lf))
        );
    }

    #[test]
    fn short_shift_jis_and_euc_jp_are_not_confused() {
        for text in ["あ", "テスト", "漢字", "ひらがなカタカナ"] {
            for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
                let bytes =
                    encode(text, encoding, &SaveLineEndings::Uniform(LineEnding::Lf)).unwrap();
                assert_eq!(decode(&bytes).unwrap().encoding, encoding, "{text}");
            }
        }
    }

    #[test]
    fn fails_when_no_encoding_can_decode() {
        // 0xFF は UTF-8 / Shift_JIS / EUC-JP のいずれでも単独では現れない。
        assert_eq!(
            decode(&[0x41, 0xFF, 0xFF, 0x41]),
            Err(DecodeError::UnknownEncoding)
        );
    }

    #[test]
    fn reopens_with_given_encoding() {
        let bytes = encode(
            "テスト",
            TextEncoding::ShiftJis,
            &SaveLineEndings::Uniform(LineEnding::Lf),
        )
        .unwrap();
        assert_eq!(
            decode_as(&bytes, TextEncoding::Utf8),
            Err(DecodeError::Invalid(TextEncoding::Utf8))
        );
        assert_eq!(
            decode_as(&bytes, TextEncoding::ShiftJis).unwrap().text,
            "テスト"
        );
        // BOM 付きを UTF-8 として開き直しても BOM は本文に混ざらない。
        assert_eq!(
            decode_as(&[0xEF, 0xBB, 0xBF, 0x41], TextEncoding::Utf8),
            Ok(doc("A", TextEncoding::Utf8Bom, LineEnding::Lf))
        );
        // BOM のないものを BOM 付きとして読んでも、BOM なし（ほかで BOM を消したファイルを読み直して、次の保存で
        // BOM を書き戻さない）
        assert_eq!(
            decode_as(b"A", TextEncoding::Utf8Bom),
            Ok(doc("A", TextEncoding::Utf8, LineEnding::Lf))
        );
    }

    #[test]
    fn unrepresentable_char_fails_with_position() {
        assert_eq!(
            encode(
                "ab\n😀",
                TextEncoding::ShiftJis,
                &SaveLineEndings::Uniform(LineEnding::Crlf)
            ),
            Err(EncodeError::Unrepresentable {
                character: '😀',
                offset: 3,
                encoding: TextEncoding::ShiftJis,
            })
        );
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        proptest! {
            /// Unicode で表せるテキストは、UTF-8 / UTF-16 のどれで保存しても読み戻すと同じになる
            #[test]
            fn unicode_encodings_round_trip(text in "\\PC*", ending_index in 0usize..3) {
                let text = LineEnding::normalize(&text).into_owned();
                let ending = LineEnding::ALL[ending_index];
                for encoding in [TextEncoding::Utf8Bom, TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
                    let bytes = encode(&text, encoding, &SaveLineEndings::Uniform(ending)).unwrap();
                    prop_assert_eq!(&decode_as(&bytes, encoding).unwrap().text, &text);
                }
            }

            /// Shift_JIS / EUC-JP で保存できたテキストは、読み戻すと同じになる
            #[test]
            fn encodable_japanese_round_trips(text in "[ぁ-んァ-ヶ一-龠a-z0-9、。\n]*") {
                for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
                    if let Ok(bytes) = encode(&text, encoding, &SaveLineEndings::Uniform(LineEnding::Lf)) {
                        prop_assert_eq!(decode_as(&bytes, encoding).unwrap().text, text.clone());
                    }
                }
            }

            /// かなと英数字だけなら、Shift_JIS / EUC-JP のどちらでも必ず保存できる
            #[test]
            fn kana_and_ascii_alphanumerics_always_encodable(text in "[ぁ-んァ-ヶa-zA-Z0-9 、。\n]*") {
                for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
                    prop_assert!(encode(&text, encoding, &SaveLineEndings::Uniform(LineEnding::Lf)).is_ok());
                }
            }
        }
    }

    #[test]
    fn odd_length_utf16_cannot_be_decoded() {
        assert_eq!(
            decode(&[0xFF, 0xFE, 0x41]),
            Err(DecodeError::Invalid(TextEncoding::Utf16Le))
        );
    }

    /// Shift_JIS としても EUC-JP としても読めて点数が同じなら、先に並んでいる Shift_JIS にする
    /// （`A1 C4` は Shift_JIS の半角カナ 2 文字、EUC-JP の `…`）
    #[test]
    fn a_tie_between_shift_jis_and_euc_jp_goes_to_shift_jis() {
        let decoded = decode(&[0xA1, 0xC4]).unwrap();
        assert_eq!(decoded.encoding, TextEncoding::ShiftJis);
        assert_eq!(decoded.text, "｡ﾄ");
    }
}
