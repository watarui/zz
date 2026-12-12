//! バイト列と [`DecodedFile`] を相互に変換する

use std::borrow::Cow;

use encoding_rs::{EUC_JP, EncoderResult, Encoding, SHIFT_JIS};

use crate::user_text::UserText;

use super::original_bytes::CodeTable;
use super::{
    DetectedLineEndings, LineEnding, OriginalBytes, SaveBytes, SaveLineEndings, TextEncoding,
};

/// 読み込んだファイルの中身。`text` は LF に正規化済み。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFile {
    pub text: UserText,
    pub encoding: TextEncoding,
    /// 読んだままのテキストにあった改行コード（`text` の `\n` と出てきた順に 1 対 1）
    pub line_endings: DetectedLineEndings,
    /// 読んだときの符号の記録（Shift_JIS・EUC-JP で、書き直すと変わる行があるときだけ。ふつうのファイルは `None`）
    pub original_bytes: Option<OriginalBytes>,
}

impl DecodedFile {
    /// 空のファイルを読んだ結果（UTF-8・改行なし）。新しいファイルとして開くタブの中身
    #[must_use]
    pub fn empty() -> Self {
        Self {
            text: UserText::from(String::new()),
            encoding: TextEncoding::Utf8,
            line_endings: DetectedLineEndings::None,
            original_bytes: None,
        }
    }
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
/// 読んだバイト列をそのまま渡せば（`Vec<u8>`）、UTF-8 はその場で文字列にする（大きいファイルでも全文を写さない）。
/// 借りたバイト列（`&[u8]`）なら写す。
///
/// # Errors
///
/// どの文字コードとしても読めなければ [`DecodeError::UnknownEncoding`]。
/// BOM があるのに中身がその文字コードとして読めなければ [`DecodeError::Invalid`]。
pub fn decode<'a>(bytes: impl Into<Cow<'a, [u8]>>) -> Result<DecodedFile, DecodeError> {
    let bytes = bytes.into();
    for encoding in [
        TextEncoding::Utf8Bom,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
    ] {
        if bytes.starts_with(encoding.byte_order_mark()) {
            return decode_with(bytes, encoding);
        }
    }
    let bytes = match utf8(bytes) {
        Ok(text) => return Ok(make_document(text, TextEncoding::Utf8)),
        Err(bytes) => bytes,
    };

    let mut best: Option<(TextEncoding, String, usize)> = None;
    for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
        if !japanese::is_valid(&bytes, encoding) {
            continue;
        }
        let Some(text) = decode_legacy(&bytes, encoding) else {
            continue;
        };
        let score = japanese::score(&text);
        // 同点なら先に並んでいる Shift_JIS を選ぶ。
        if best.as_ref().is_none_or(|(_, _, best)| score > *best) {
            best = Some((encoding, text, score));
        }
    }
    let (encoding, text, _) = best.ok_or(DecodeError::UnknownEncoding)?;
    Ok(legacy_document(text, encoding, &bytes))
}

/// 文字コードを指定して読み込む（「指定の文字コードで開き直す」・ほかで書き換えられたファイルの読み直し用）。
/// BOM があれば取り除く。UTF-8 の BOM のあり・なしは、指定より読んだバイト列に従う（BOM のあるファイルを UTF-8 で
/// 開き直しても BOM を落とさず、ほかで BOM を消したファイルを読み直しても、次の保存で BOM を書き戻さない）。
/// バイト列の持ち方は [`decode`] と同じ（`Vec<u8>` を渡せば UTF-8 は写さない）。
///
/// # Errors
///
/// その文字コードとして読めなければ [`DecodeError::Invalid`]。
pub fn decode_as<'a>(
    bytes: impl Into<Cow<'a, [u8]>>,
    encoding: TextEncoding,
) -> Result<DecodedFile, DecodeError> {
    decode_with(bytes.into(), encoding)
}

/// 同じファイルの別の版（保存されているもの・最後のコミットのもの）を、タブの文字コード `encoding` で読む。その
/// 文字コードとして読めなければ、判別して読む（[`decode`]）。比べる相手を判別し直すと、文字コードを指定して開き
/// 直したタブで別の文字コードに読み違え、変えていない行まで違って見えるため。
///
/// # Errors
///
/// `encoding` として読めず、判別しても読めなければ [`decode`] と同じ
pub fn decode_like(bytes: &[u8], encoding: TextEncoding) -> Result<DecodedFile, DecodeError> {
    decode_as(bytes, encoding).or_else(|_| decode(bytes))
}

/// [`decode_as`] の本体（[`decode`] が BOM で文字コードを決めたときにも使う）
fn decode_with(bytes: Cow<'_, [u8]>, encoding: TextEncoding) -> Result<DecodedFile, DecodeError> {
    let utf8_bom = bytes.starts_with(TextEncoding::Utf8Bom.byte_order_mark());
    let encoding = match encoding {
        TextEncoding::Utf8 if utf8_bom => TextEncoding::Utf8Bom,
        TextEncoding::Utf8Bom if !utf8_bom => TextEncoding::Utf8,
        _ => encoding,
    };
    let body = without_bom(bytes, encoding.byte_order_mark());
    let text = match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => utf8(body).ok(),
        TextEncoding::Utf16Le => decode_utf16(&body, u16::from_le_bytes),
        TextEncoding::Utf16Be => decode_utf16(&body, u16::from_be_bytes),
        TextEncoding::ShiftJis | TextEncoding::EucJp => {
            let text = decode_legacy(&body, encoding).ok_or(DecodeError::Invalid(encoding))?;
            return Ok(legacy_document(text, encoding, &body));
        }
    };
    let text = text.ok_or(DecodeError::Invalid(encoding))?;
    Ok(make_document(text, encoding))
}

/// LF 正規化済みのテキストを、指定の改行コード（改行ごとにも指定できる）・文字コードのバイト列にする。
///
/// UTF-8（BOM なし）で改行を LF のまま書くなら、`text` を写さずに貸す（大きいファイルの保存で全文を写さない）。
///
/// # Errors
///
/// その文字コードで表せない文字があれば、最初のものを [`EncodeError::Unrepresentable`] で返す。
pub fn encode<'a>(
    text: &'a str,
    encoding: TextEncoding,
    line_endings: &SaveLineEndings,
) -> Result<Cow<'a, [u8]>, EncodeError> {
    let converted = line_endings.apply(text);
    let bom = encoding.byte_order_mark();
    let body = match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => match converted {
            Cow::Borrowed(converted) => Cow::Borrowed(converted.as_bytes()),
            Cow::Owned(converted) => Cow::Owned(converted.into_bytes()),
        },
        TextEncoding::Utf16Le => {
            let mut bytes = bom.to_vec();
            bytes.extend(converted.encode_utf16().flat_map(u16::to_le_bytes));
            return Ok(Cow::Owned(bytes));
        }
        TextEncoding::Utf16Be => {
            let mut bytes = bom.to_vec();
            bytes.extend(converted.encode_utf16().flat_map(u16::to_be_bytes));
            return Ok(Cow::Owned(bytes));
        }
        TextEncoding::ShiftJis | TextEncoding::EucJp => {
            let codec = legacy_codec(encoding);
            let (body, _, had_errors) = codec.encode(&converted);
            if had_errors {
                return Err(first_unrepresentable(text, encoding, codec));
            }
            Cow::Owned(body.into_owned())
        }
    };
    if bom.is_empty() {
        return Ok(body);
    }
    let mut bytes = Vec::with_capacity(bom.len() + body.len());
    bytes.extend_from_slice(bom);
    bytes.extend_from_slice(&body);
    Ok(Cow::Owned(bytes))
}

/// [`encode`] に、保存の計画（[`SaveBytes`]。変えていない行は読んだときのバイト列のまま書く）を足したもの。
/// 計画にある行はそのバイト列、ほかの行は符号の表（表にない字は標準の書き方）、改行は `line_endings` で、順につなぐ。
///
/// 計画が空なら（計画を作ったときと違う文字コードで書くときも）[`encode`] と同じ道を通る（写さない早い道も同じ）。
///
/// # Errors
///
/// 計画にない行に、その文字コードで表せず符号の表にもない文字があれば、最初のものを
/// [`EncodeError::Unrepresentable`] で返す（`offset` は [`encode`] と同じく、LF にそろえたテキストの上の位置）。
pub fn encode_with<'a>(
    text: &'a str,
    encoding: TextEncoding,
    line_endings: &SaveLineEndings,
    bytes: &SaveBytes,
) -> Result<Cow<'a, [u8]>, EncodeError> {
    let Some(kept) = bytes.lines_for(encoding) else {
        return encode(text, encoding, line_endings);
    };
    // 計画は読んだときの符号の記録から作るので、Shift_JIS・EUC-JP のときしかない（BOM もない）
    let codec = legacy_codec(encoding);
    let table = bytes.codes_for(encoding);
    let mut kept = kept.peekable();
    let mut written = Vec::with_capacity(text.len());
    let mut offset = 0;
    for (index, line) in text.split('\n').enumerate() {
        if let Some(previous) = index.checked_sub(1) {
            let ending = match line_endings {
                SaveLineEndings::Uniform(ending) => *ending,
                // 足りなければ LF（[`SaveLineEndings::apply`] と同じ）
                SaveLineEndings::PerLine(endings) => {
                    endings.get(previous).copied().unwrap_or(LineEnding::Lf)
                }
            };
            written.extend_from_slice(ending.as_str().as_bytes());
        }
        match kept.next_if(|&(at, _)| at == index) {
            Some((_, bytes)) => written.extend_from_slice(bytes),
            None => {
                encode_line_with(codec, line, table, &mut written).map_err(|(character, at)| {
                    EncodeError::Unrepresentable {
                        character,
                        offset: offset + at,
                        encoding,
                    }
                })?;
            }
        }
        offset += line.len() + 1;
    }
    Ok(Cow::Owned(written))
}

/// 1 行を、符号の表にある字はその符号で、ほかの字は標準の書き方で書いて、`written` に足す（表がなければ
/// [`encode_line`] と同じ）。表せない文字があれば、その文字と、行の中の位置（UTF-8 のバイト）
pub(super) fn encode_line_with(
    codec: &'static Encoding,
    line: &str,
    table: Option<&CodeTable>,
    written: &mut Vec<u8>,
) -> Result<(), (char, usize)> {
    let Some(table) = table.filter(|table| !table.is_empty()) else {
        return encode_line(codec, line, written);
    };
    // 表にある字で区切り、間は標準の書き方でまとめて書く（表にある字はめったにない）
    let mut start = 0;
    for (at, character) in line.char_indices() {
        let Some(code) = table.code_of(character) else {
            continue;
        };
        let before = line.get(start..at).unwrap_or_default();
        encode_line(codec, before, written).map_err(|(character, at)| (character, start + at))?;
        written.extend_from_slice(code);
        start = at + character.len_utf8();
    }
    let rest = line.get(start..).unwrap_or_default();
    encode_line(codec, rest, written).map_err(|(character, at)| (character, start + at))
}

/// 1 行を Shift_JIS・EUC-JP の標準の書き方で書いて、`written` に足す。表せない文字があれば、その文字と、行の中の
/// 位置（UTF-8 のバイト）
fn encode_line(
    codec: &'static Encoding,
    line: &str,
    written: &mut Vec<u8>,
) -> Result<(), (char, usize)> {
    let mut encoder = codec.new_encoder();
    // 1 回に書く置き場。足りなければ書けた分を足して続ける（行の長さだけ置き場を取らない）
    let mut buffer = [0_u8; 1024];
    let mut read = 0;
    loop {
        let rest = line.get(read..).unwrap_or_default();
        let (result, consumed, filled) =
            encoder.encode_from_utf8_without_replacement(rest, &mut buffer, true);
        written.extend_from_slice(buffer.get(..filled).unwrap_or_default());
        read += consumed;
        match result {
            EncoderResult::InputEmpty => return Ok(()),
            EncoderResult::OutputFull => {}
            // 読んだ数には、表せない文字も入っている
            EncoderResult::Unmappable(character) => {
                return Err((character, read.saturating_sub(character.len_utf8())));
            }
        }
    }
}

/// 1 文字を符号化したバイト列（BOM は付けない）。どの文字コードでも 4 バイトまで
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodedChar {
    bytes: [u8; 4],
    len: usize,
}

impl EncodedChar {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }
}

/// 1 文字を、その文字コードのバイト列にする（BOM は付けない）。表せなければ `None`。
///
/// [`encode`] と同じ変換を、文字ごとに写さずにする（固定長のレコードの桁をバイトで数えるとき、文字ごとの幅を
/// 「全角は 2」のような決まりでなく、実際に符号化して求める）
#[must_use]
pub fn encode_char(character: char, encoding: TextEncoding) -> Option<EncodedChar> {
    let mut bytes = [0; 4];
    let len = match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => character.encode_utf8(&mut bytes).len(),
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let mut units = [0; 2];
            let mut len = 0;
            for unit in character.encode_utf16(&mut units).iter() {
                let pair = if encoding == TextEncoding::Utf16Le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                bytes.get_mut(len..len + 2)?.copy_from_slice(&pair);
                len += 2;
            }
            len
        }
        TextEncoding::ShiftJis | TextEncoding::EucJp => {
            let mut text = [0; 4];
            let text = character.encode_utf8(&mut text);
            // encoding_rs が 1 回に要る置き場は、入力の UTF-8 のバイト数 + 1 まで
            // （`max_buffer_length_from_utf8_without_replacement`）なので、8 バイトで足りる。
            // Shift_JIS・EUC-JP の 1 文字は 2 バイトまでなので、4 バイトを超えることもない
            let mut written = [0; 8];
            let (result, _, len) = legacy_codec(encoding)
                .new_encoder()
                .encode_from_utf8_without_replacement(text, &mut written, true);
            if result != EncoderResult::InputEmpty {
                return None;
            }
            bytes.get_mut(..len)?.copy_from_slice(written.get(..len)?);
            len
        }
    };
    Some(EncodedChar { bytes, len })
}

/// 頭の `bom` を除く（なければそのまま）。持っているバイト列は、その場で詰める（写さない）
fn without_bom<'a>(bytes: Cow<'a, [u8]>, bom: &[u8]) -> Cow<'a, [u8]> {
    match bytes {
        Cow::Borrowed(bytes) => Cow::Borrowed(bytes.strip_prefix(bom).unwrap_or(bytes)),
        Cow::Owned(mut bytes) => {
            if bytes.starts_with(bom) {
                bytes.drain(..bom.len());
            }
            Cow::Owned(bytes)
        }
    }
}

/// BOM を除いた本文を Shift_JIS・EUC-JP として読む（バイト列は借りたまま。読んだときの符号の記録を作るのに、
/// あとでもう 1 度使う）。読めなければ `None`
fn decode_legacy(body: &[u8], encoding: TextEncoding) -> Option<String> {
    legacy_codec(encoding)
        .decode_without_bom_handling_and_without_replacement(body)
        .map(Cow::into_owned)
}

/// UTF-8 として読む。持っているバイト列はそのまま文字列にし（写さない）、借りたバイト列は写す。
/// 読めなければ、受け取ったバイト列を返す（ほかの文字コードで読み直す）
fn utf8(bytes: Cow<'_, [u8]>) -> Result<String, Cow<'_, [u8]>> {
    match bytes {
        Cow::Owned(bytes) => {
            String::from_utf8(bytes).map_err(|error| Cow::Owned(error.into_bytes()))
        }
        Cow::Borrowed(bytes) => std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| Cow::Borrowed(bytes)),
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

/// Shift_JIS・EUC-JP の読み書きに使う `encoding_rs` の表（ほかの文字コードには使わない）
pub(super) fn legacy_codec(encoding: TextEncoding) -> &'static Encoding {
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
        Cow::Owned(normalized) => Some(normalized),
        Cow::Borrowed(_) => None,
    };
    DecodedFile {
        text: normalized.unwrap_or(raw).into(),
        encoding,
        line_endings,
        original_bytes: None,
    }
}

/// Shift_JIS・EUC-JP で読んだテキストを LF にそろえ、読んだときの符号の記録を付ける（`body` は読んだバイト列）
fn legacy_document(raw: String, encoding: TextEncoding, body: &[u8]) -> DecodedFile {
    let mut file = make_document(raw, encoding);
    file.original_bytes = OriginalBytes::judge(body, &file.text, encoding);
    file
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

    /// 新しいファイルの中身は、空のファイルを読んだものと同じ
    #[test]
    fn an_empty_file_is_what_reading_no_bytes_gives() {
        assert_eq!(decode(&b""[..]), Ok(DecodedFile::empty()));
    }

    /// 読んだ結果。改行がなければ改行コードは `None`、あれば `line_ending` の 1 種類
    fn doc(text: &str, encoding: TextEncoding, line_ending: LineEnding) -> DecodedFile {
        DecodedFile {
            text: text.into(),
            encoding,
            line_endings: if text.contains('\n') {
                DetectedLineEndings::Uniform(line_ending)
            } else {
                DetectedLineEndings::None
            },
            original_bytes: None,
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
            )
            .map(Cow::into_owned),
            Ok(vec![0xEF, 0xBB, 0xBF, 0x61, 0x0D, 0x0A, 0x62])
        );
    }

    /// UTF-8（BOM なし）・LF で書くなら、テキストを写さずに貸す（`normalizing_text_without_cr_does_not_copy`
    /// と同じく、大きいファイルの保存で全文を写さないため）。改行を変える・BOM を付ける・ほかの文字コードは写す
    #[test]
    fn encoding_utf8_with_lf_does_not_copy() {
        let text = "a,b\nc,d\n";
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        let encoded = encode(text, TextEncoding::Utf8, &lf).unwrap();
        assert!(matches!(encoded, Cow::Borrowed(bytes) if std::ptr::eq(bytes, text.as_bytes())));
        // 改行のないテキストは、どの改行コードで書いても同じなので写さない
        let crlf = SaveLineEndings::Uniform(LineEnding::Crlf);
        assert!(matches!(
            encode("a,b", TextEncoding::Utf8, &crlf),
            Ok(Cow::Borrowed(b"a,b"))
        ));
        assert!(matches!(
            encode(text, TextEncoding::Utf8, &crlf),
            Ok(Cow::Owned(_))
        ));
        assert!(matches!(
            encode(text, TextEncoding::Utf8Bom, &lf),
            Ok(Cow::Owned(_))
        ));
        assert!(matches!(
            encode(text, TextEncoding::ShiftJis, &lf),
            Ok(Cow::Owned(_))
        ));
    }

    /// 保存の計画が空なら、`encode_with` も `encode` と同じ道を通り、写さずに貸す
    #[test]
    fn encoding_with_an_empty_plan_does_not_copy() {
        let text = "a,b\nc,d\n";
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        let encoded = encode_with(text, TextEncoding::Utf8, &lf, &SaveBytes::default()).unwrap();
        assert!(matches!(encoded, Cow::Borrowed(bytes) if std::ptr::eq(bytes, text.as_bytes())));
    }

    /// 読んだバイト列を渡せば、UTF-8 はその場で文字列にする（写さない。BOM はその場で詰める）
    #[test]
    fn decoding_owned_utf8_does_not_copy() {
        let bytes = b"a,b\nc,d\n".to_vec();
        let address = bytes.as_ptr();
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.text.as_ptr(), address);
        let bytes = [&[0xEF, 0xBB, 0xBF][..], b"a,b\n"].concat();
        let address = bytes.as_ptr();
        let decoded = decode_as(bytes, TextEncoding::Utf8).unwrap();
        assert_eq!(
            (
                decoded.text.as_str(),
                decoded.encoding,
                decoded.text.as_ptr()
            ),
            ("a,b\n", TextEncoding::Utf8Bom, address)
        );
    }

    #[test]
    fn utf16_round_trip() {
        for encoding in [TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
            let text = "絵文字😀\nline2";
            let bytes =
                encode(text, encoding, &SaveLineEndings::Uniform(LineEnding::Crlf)).unwrap();
            assert_eq!(&bytes[..2], encoding.byte_order_mark());
            assert_eq!(decode(bytes), Ok(doc(text, encoding, LineEnding::Crlf)));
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
            decode(bytes),
            Ok(doc(text, TextEncoding::ShiftJis, LineEnding::Crlf))
        );
    }

    /// 1 文字のバイト数は文字コードで違う: 半角カナは Shift_JIS で 1、EUC-JP で 2、UTF-8 で 3 バイト。
    /// BOM は数えない
    #[test]
    fn one_char_takes_as_many_bytes_as_its_encoding_writes() {
        let len = |character: char, encoding| {
            encode_char(character, encoding).map(|one| one.as_bytes().len())
        };
        assert_eq!(len('ｱ', TextEncoding::ShiftJis), Some(1));
        assert_eq!(len('ｱ', TextEncoding::EucJp), Some(2));
        assert_eq!(len('ｱ', TextEncoding::Utf8), Some(3));
        assert_eq!(len('漢', TextEncoding::ShiftJis), Some(2));
        assert_eq!(len('a', TextEncoding::Utf8Bom), Some(1));
        assert_eq!(len('a', TextEncoding::Utf16Le), Some(2));
        assert_eq!(len('😀', TextEncoding::Utf16Be), Some(4));
        assert_eq!(len('😀', TextEncoding::ShiftJis), None);
        assert_eq!(
            encode_char('漢', TextEncoding::ShiftJis).map(|one| one.as_bytes().to_vec()),
            Some(vec![0x8A, 0xBF])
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
            decode(bytes),
            Ok(doc(text, TextEncoding::EucJp, LineEnding::Lf))
        );
    }

    #[test]
    fn short_shift_jis_and_euc_jp_are_not_confused() {
        for text in ["あ", "テスト", "漢字", "ひらがなカタカナ"] {
            for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
                let bytes =
                    encode(text, encoding, &SaveLineEndings::Uniform(LineEnding::Lf)).unwrap();
                assert_eq!(decode(bytes).unwrap().encoding, encoding, "{text}");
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
            decode_as(&bytes[..], TextEncoding::Utf8),
            Err(DecodeError::Invalid(TextEncoding::Utf8))
        );
        assert_eq!(
            decode_as(&bytes[..], TextEncoding::ShiftJis).unwrap().text,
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

    /// 同じファイルの別の版は、タブの文字コードで読めればそれで読み、読めなければ判別する
    #[test]
    fn another_version_is_read_like_the_tab() {
        // EUC-JP の「あい」と判別されるが、Shift_JIS の半角カナ「､｢､､」でもある
        let bytes = [0xA4, 0xA2, 0xA4, 0xA4];
        assert_eq!(decode(&bytes[..]).unwrap().encoding, TextEncoding::EucJp);
        let read = decode_like(&bytes, TextEncoding::ShiftJis).unwrap();
        assert_eq!(
            (read.text.as_str(), read.encoding),
            ("､｢､､", TextEncoding::ShiftJis)
        );
        // UTF-8 としては読めないので判別する
        let read = decode_like(&bytes, TextEncoding::Utf8).unwrap();
        assert_eq!(
            (read.text.as_str(), read.encoding),
            ("あい", TextEncoding::EucJp)
        );
        assert_eq!(
            decode_like(&[0x41, 0xFF, 0xFF, 0x41], TextEncoding::Utf8),
            Err(DecodeError::UnknownEncoding)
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

    /// 読み書きの手本。いまの読み書きが、同じ中身・同じバイト列になるかを比べる。
    ///
    /// 文字コードの見分け方・BOM の扱い・本文の読み方・文字コードへの直し方（`decode`・`decode_as`・`body`・
    /// `encode` の後半）は、前の実装（読んだバイト列を写して文字列にし、書くときは BOM のあとに写す）の写し。
    /// 改行の調べ方（`line_endings`）と書くときの改行ごとの当て方（`encode` の前半）は、前の実装の写しではなく、
    /// 別の書き方で書き直したもの（同じ書き方の見落としを写さないため）
    mod before {
        use super::super::*;

        pub(super) fn decode(bytes: &[u8]) -> Result<DecodedFile, DecodeError> {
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
                return Ok(document(text, TextEncoding::Utf8));
            }
            let mut best: Option<(TextEncoding, String, usize)> = None;
            for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
                if !japanese::is_valid(bytes, encoding) {
                    continue;
                }
                let Some(text) = body(bytes, encoding) else {
                    continue;
                };
                let score = japanese::score(&text);
                if best.as_ref().is_none_or(|(_, _, best)| score > *best) {
                    best = Some((encoding, text, score));
                }
            }
            let (encoding, text, _) = best.ok_or(DecodeError::UnknownEncoding)?;
            Ok(document(&text, encoding))
        }

        pub(super) fn decode_as(
            bytes: &[u8],
            encoding: TextEncoding,
        ) -> Result<DecodedFile, DecodeError> {
            let utf8_bom = bytes.starts_with(TextEncoding::Utf8Bom.byte_order_mark());
            match encoding {
                TextEncoding::Utf8 if utf8_bom => return decode_as(bytes, TextEncoding::Utf8Bom),
                TextEncoding::Utf8Bom if !utf8_bom => return decode_as(bytes, TextEncoding::Utf8),
                _ => {}
            }
            let bom = encoding.byte_order_mark();
            let text = body(bytes.strip_prefix(bom).unwrap_or(bytes), encoding)
                .ok_or(DecodeError::Invalid(encoding))?;
            Ok(document(&text, encoding))
        }

        fn body(body: &[u8], encoding: TextEncoding) -> Option<String> {
            match encoding {
                TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
                    std::str::from_utf8(body).ok().map(str::to_string)
                }
                TextEncoding::Utf16Le => decode_utf16(body, u16::from_le_bytes),
                TextEncoding::Utf16Be => decode_utf16(body, u16::from_be_bytes),
                TextEncoding::ShiftJis | TextEncoding::EucJp => legacy_codec(encoding)
                    .decode_without_bom_handling_and_without_replacement(body)
                    .map(Cow::into_owned),
            }
        }

        fn document(raw: &str, encoding: TextEncoding) -> DecodedFile {
            DecodedFile {
                text: LineEnding::normalize(raw).into_owned().into(),
                encoding,
                line_endings: line_endings(raw),
                // 前の読み方は記録を作らない（比べるときは、今の読み方の記録を除く）
                original_bytes: None,
            }
        }

        /// 改行を頭から 1 つずつ拾い、拾い終えてから 1 種類か混在かを決める（前の実装の写しではない）
        fn line_endings(raw: &str) -> DetectedLineEndings {
            let mut all = Vec::new();
            let mut rest = raw;
            while let Some(index) = rest.find(['\r', '\n']) {
                let (ending, len) = if rest[index..].starts_with("\r\n") {
                    (LineEnding::Crlf, 2)
                } else if rest[index..].starts_with('\r') {
                    (LineEnding::Cr, 1)
                } else {
                    (LineEnding::Lf, 1)
                };
                all.push(ending);
                rest = &rest[index + len..];
            }
            match all.first() {
                None => DetectedLineEndings::None,
                Some(first) if all.iter().all(|ending| ending == first) => {
                    DetectedLineEndings::Uniform(*first)
                }
                Some(_) => DetectedLineEndings::Mixed(all),
            }
        }

        pub(super) fn encode(
            text: &str,
            encoding: TextEncoding,
            line_endings: &SaveLineEndings,
        ) -> Result<Vec<u8>, EncodeError> {
            // 改行の当て方: 1 種類のときは前と同じく置き換えるだけ。改行ごとのときは前の実装の写しではなく、`\n` で
            // 切った 2 つめから、それぞれの前に改行を置く書き方にした
            let converted = match line_endings {
                SaveLineEndings::Uniform(ending) => text.replace('\n', ending.as_str()),
                SaveLineEndings::PerLine(endings) => {
                    let mut endings = endings.iter().copied();
                    let mut out = String::new();
                    for (index, piece) in text.split('\n').enumerate() {
                        if index > 0 {
                            out.push_str(endings.next().unwrap_or(LineEnding::Lf).as_str());
                        }
                        out.push_str(piece);
                    }
                    out
                }
            };
            let mut bytes = encoding.byte_order_mark().to_vec();
            match encoding {
                TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
                    bytes.extend_from_slice(converted.as_bytes());
                }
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
    }

    mod properties {
        use super::super::*;
        use super::before;
        use proptest::prelude::*;

        /// 読んだファイルを、読んだときの改行コードのまま書く
        fn as_read(detected: &DetectedLineEndings) -> SaveLineEndings {
            match detected {
                DetectedLineEndings::None => SaveLineEndings::Uniform(LineEnding::Lf),
                DetectedLineEndings::Uniform(ending) => SaveLineEndings::Uniform(*ending),
                DetectedLineEndings::Mixed(all) => SaveLineEndings::PerLine(all.clone()),
            }
        }

        /// 読むバイト列: BOM（なし・UTF-8・UTF-16 LE / BE）のあとに、改行（LF・CRLF・CR）・ASCII・日本語の UTF-8・
        /// でたらめなバイトを並べたもの
        fn file_bytes() -> impl Strategy<Value = Vec<u8>> {
            let bom = prop_oneof![
                Just(Vec::new()),
                Just(vec![0xEF, 0xBB, 0xBF]),
                Just(vec![0xFF, 0xFE]),
                Just(vec![0xFE, 0xFF]),
            ];
            let piece = prop_oneof![
                4 => prop_oneof![Just("\n"), Just("\r\n"), Just("\r")].prop_map(|ending| ending.as_bytes().to_vec()),
                4 => "[a-z,]{1,4}".prop_map(String::into_bytes),
                4 => "[あ-ん漢😀]{1,2}".prop_map(String::into_bytes),
                1 => proptest::collection::vec(any::<u8>(), 1..3),
            ];
            (bom, proptest::collection::vec(piece, 0..24))
                .prop_map(|(bom, pieces)| [bom, pieces.concat()].concat())
        }

        /// 読んだときの符号の記録を除いたもの（前の読み方は記録を作らない。記録は `original_bytes` のテストが見る）
        fn without_record(
            file: &Result<DecodedFile, DecodeError>,
        ) -> Result<DecodedFile, DecodeError> {
            file.clone().map(|file| DecodedFile {
                original_bytes: None,
                ..file
            })
        }

        /// 読んで書くと、前の読み書き（[`before`]）と同じ中身・1 バイトも違わないバイト列になる。持っている
        /// バイト列を渡しても、借りたバイト列を渡しても同じに読む
        fn same_as_before(bytes: &[u8]) -> Result<(), TestCaseError> {
            let decoded = decode(bytes.to_vec());
            prop_assert_eq!(&decoded, &decode(bytes));
            prop_assert_eq!(&without_record(&decoded), &before::decode(bytes));
            for encoding in TextEncoding::ALL {
                let reopened = decode_as(bytes.to_vec(), encoding);
                prop_assert_eq!(&reopened, &decode_as(bytes, encoding));
                prop_assert_eq!(
                    &without_record(&reopened),
                    &before::decode_as(bytes, encoding)
                );
            }
            if let Ok(file) = decoded {
                let line_endings = as_read(&file.line_endings);
                for encoding in TextEncoding::ALL {
                    prop_assert_eq!(
                        encode(&file.text, encoding, &line_endings).map(Cow::into_owned),
                        before::encode(&file.text, encoding, &line_endings)
                    );
                }
            }
            Ok(())
        }

        /// 短いファイルの総当たり: BOM（なし・UTF-8・UTF-16 LE / BE）のあとに、BOM のバイト・改行・NUL・
        /// 正しくない UTF-8 の頭、それに Shift_JIS / EUC-JP の頭などを 0〜3 バイト並べたもの（約 1 万 7 千通り）。
        /// 乱数では毎回踏むとは限らない「BOM だけ」「BOM のあとに 1〜2 バイト」「UTF-16 の奇数バイト」
        /// 「BOM の途中まで」を、毎回すべて比べる
        #[test]
        fn short_files_give_the_same_bytes_as_before() {
            const BYTES: [u8; 16] = [
                0xEF, 0xBB, 0xBF, 0xFF, 0xFE, b'\r', b'\n', 0x00, b'a', 0x80, 0xC3, 0xE3, 0xF0,
                0x81, 0xA4, 0x82,
            ];
            let boms: [&[u8]; 4] = [&[], &[0xEF, 0xBB, 0xBF], &[0xFF, 0xFE], &[0xFE, 0xFF]];
            // 長さ 0 から 3 まで。1 つ長いものは、いちばん長いものの後ろに 1 バイト足して作る
            let mut bodies = vec![Vec::new()];
            let mut longest: Vec<Vec<u8>> = vec![Vec::new()];
            for _ in 0..3 {
                longest = longest
                    .iter()
                    .flat_map(|body| BYTES.map(|byte| [body.as_slice(), &[byte]].concat()))
                    .collect();
                bodies.extend_from_slice(&longest);
            }
            assert_eq!(bodies.len(), 1 + 16 + 16 * 16 + 16 * 16 * 16);
            for bom in boms {
                for body in &bodies {
                    let bytes = [bom, body.as_slice()].concat();
                    let result = same_as_before(&bytes);
                    assert!(result.is_ok(), "{bytes:02X?}: {result:?}");
                }
            }
        }

        proptest! {
            #[test]
            fn reading_and_writing_give_the_same_bytes_as_before(bytes in file_bytes()) {
                same_as_before(&bytes)?;
            }

            /// 書くとき、改行コード（1 種類・改行ごと）と文字コードのどの組でも、前の書き方と 1 バイトも違わない
            /// （表せない文字の誤りも同じ）
            #[test]
            fn writing_gives_the_same_bytes_as_before(
                text in "[a,あ漢😀\n]*",
                ending in 0usize..3,
                per_line in proptest::collection::vec(0usize..3, 0..6),
            ) {
                let per_line = per_line.into_iter().map(|index| LineEnding::ALL[index]).collect();
                for line_endings in [
                    SaveLineEndings::Uniform(LineEnding::ALL[ending]),
                    SaveLineEndings::PerLine(per_line),
                ] {
                    for encoding in TextEncoding::ALL {
                        prop_assert_eq!(
                            encode(&text, encoding, &line_endings).map(Cow::into_owned),
                            before::encode(&text, encoding, &line_endings)
                        );
                    }
                }
            }

            /// Unicode のファイルは、読んで、読んだときの文字コード・BOM・改行コードのまま書くと、1 バイトも
            /// 違わずに戻る
            #[test]
            fn unicode_files_are_written_back_byte_for_byte(text in "[a,あ😀\r\n]*", encoding in 0usize..4) {
                let encoding = [
                    TextEncoding::Utf8,
                    TextEncoding::Utf8Bom,
                    TextEncoding::Utf16Le,
                    TextEncoding::Utf16Be,
                ][encoding];
                // 改行を LF にそろえずに書いたファイル
                let mut bytes = encoding.byte_order_mark().to_vec();
                match encoding {
                    TextEncoding::Utf16Le => bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes)),
                    TextEncoding::Utf16Be => bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes)),
                    _ => bytes.extend_from_slice(text.as_bytes()),
                }
                let file = decode(bytes.clone()).unwrap();
                prop_assert_eq!(file.encoding, encoding);
                let written = encode(&file.text, file.encoding, &as_read(&file.line_endings)).unwrap();
                prop_assert_eq!(&*written, bytes.as_slice());
            }
            /// Unicode で表せるテキストは、UTF-8 / UTF-16 のどれで保存しても読み戻すと同じになる
            #[test]
            fn unicode_encodings_round_trip(text in "\\PC*", ending_index in 0usize..3) {
                let text = LineEnding::normalize(&text).into_owned();
                let ending = LineEnding::ALL[ending_index];
                for encoding in [TextEncoding::Utf8Bom, TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
                    let bytes = encode(&text, encoding, &SaveLineEndings::Uniform(ending)).unwrap();
                    prop_assert_eq!(&decode_as(bytes, encoding).unwrap().text, &text);
                }
            }

            /// Shift_JIS / EUC-JP で保存できたテキストは、読み戻すと同じになる
            #[test]
            fn encodable_japanese_round_trips(text in "[ぁ-んァ-ヶ一-龠a-z0-9、。\n]*") {
                for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
                    if let Ok(bytes) = encode(&text, encoding, &SaveLineEndings::Uniform(LineEnding::Lf)) {
                        prop_assert_eq!(decode_as(bytes, encoding).unwrap().text, text.clone());
                    }
                }
            }

            /// 1 文字ずつの符号化は、その 1 文字だけのテキストを書いたもの（BOM を除く）と 1 バイトも違わない。
            /// 表せない文字も同じ
            #[test]
            fn encoding_one_char_gives_the_same_bytes_as_encoding_it_as_text(
                character in prop_oneof![
                    any::<char>(),
                    proptest::char::range('\u{3000}', '\u{9FFF}'),
                    proptest::char::range('\u{FF01}', '\u{FFEF}'),
                    proptest::sample::select(vec!['\\', '~', '¥', '‾', '−', '①', '髙', '😀']),
                ],
            ) {
                let text = character.to_string();
                for encoding in TextEncoding::ALL {
                    let whole = encode(&text, encoding, &SaveLineEndings::Uniform(LineEnding::Lf))
                        .ok()
                        .map(|bytes| bytes[encoding.byte_order_mark().len()..].to_vec());
                    let one = encode_char(character, encoding).map(|one| one.as_bytes().to_vec());
                    prop_assert_eq!(one, whole, "{:?}", encoding);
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
