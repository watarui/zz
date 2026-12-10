//! 読んだときの符号の記録（変えていない行は、読んだときのバイト列のまま書くため）。
//!
//! Shift_JIS・EUC-JP には、同じ字に符号が 2 つある字（NEC の 13 区と JIS X 0208、NEC 選定 IBM 拡張と IBM 拡張など）と、
//! 読めるのに書けない符号（外字と、補助漢字の多く）がある。読んで書き直すと、そうした字のバイト列が変わる（書けない字が
//! あれば保存できない）。
//!
//! 読むときにバイト列を 1 度なめて、書き直すと変わるかもしれない符号を探す（`Scan`）。なければ記録を作らない
//! （ふつうのファイルには何も足さない）。あれば、書き直すと変わる行だけを、読んだときのバイト列で持つ
//! （[`OriginalBytes`]）。行は中身（字の並び）で引くので、位置は覚えない。
//!
//! 行は改行（LF・CRLF・CR）で区切った中身で、LF にそろえたテキストを `\n` で区切ったものと 1 対 1（末尾の改行の
//! 後ろの空の行も 1 つと数える）。Shift_JIS・EUC-JP では `0A`・`0D` が符号の 2 バイト目以降に来ないので、
//! バイト列のまま区切れる。改行そのものは [`SaveLineEndings`](super::SaveLineEndings) が決める。

use encoding_rs::Encoding;

use super::TextEncoding;
use super::codec::legacy_codec;
use super::line_ending::line_hash;

/// 読んだときの符号の記録。標準の書き方では元どおりにならない行のあるファイルにだけある。
///
/// 持つのは、書き直すと変わる行のバイト列と、その行と同じ字の並びの行が、出てきた順にどう書かれていたか
/// （同じ字の並びでバイト列の違う行があっても、何も変えなければ同じファイルに戻すため）。
///
/// 中身は箱に入れる: 記録はめったになく、[`DecodedFile`](super::DecodedFile) と、それを運ぶ Event の大きさを
/// ふつうのファイルで増やさないため（`Option<OriginalBytes>` はポインタ 1 つ分）。
///
/// `Debug` は手書き: バイト列は利用者の文字なので、行の数とバイトの数だけを出す
/// （`OriginalBytes { encoding: ShiftJis, lines: <12 lines, 1200 bytes>, .. }`）
#[derive(Clone, PartialEq, Eq)]
pub struct OriginalBytes(Box<Record>);

#[derive(Clone, PartialEq, Eq)]
struct Record {
    encoding: TextEncoding,
    /// 持つ行のバイト列をつないだもの
    bytes: Vec<u8>,
    /// 持つ行ごとの、`bytes` の中の終わり（始まりは 1 つ前の終わり）
    ends: Vec<usize>,
    /// 持つ行の字の並びのハッシュ（昇順）と、その字の並びの行が出てきた順の書き方
    lines: Vec<(u64, Vec<Written>)>,
}

/// 同じ字の並びの行を、読んだときにどう書いていたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    /// 標準の書き方で元どおりになる
    Standard,
    /// 持っている行（[`Record::ends`] の番号）
    Kept(usize),
}

impl std::fmt::Debug for OriginalBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let KeptCounts { lines, bytes } = self.counts();
        f.debug_struct("OriginalBytes")
            .field("encoding", &self.0.encoding)
            .field("lines", &format_args!("<{lines} lines, {bytes} bytes>"))
            .finish_non_exhaustive()
    }
}

/// 記録の大きさ（ログと、文字コードの項目のツールチップ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptCounts {
    /// 読んだときのバイト列で持つ行の数
    pub lines: usize,
    /// その行のバイトの数（改行は数えない）
    pub bytes: usize,
}

impl OriginalBytes {
    /// 読んだバイト列（BOM を除いた本体）と、それを読んで LF にそろえたテキストから作る。書き直すと変わる行が
    /// なければ `None`（Shift_JIS・EUC-JP でなければ、いつも `None`。UTF-8・UTF-16 は、読めたものは書いても変わらない）
    #[must_use]
    pub fn judge(body: &[u8], text: &str, encoding: TextEncoding) -> Option<Self> {
        let scan = Scan::of(encoding)?;
        // ふつうのファイルは、ここで終わる
        if !scan.finds(body) {
            return None;
        }
        let codec = legacy_codec(encoding);
        let kept = ByteLines::new(body)
            .zip(text.split('\n'))
            .enumerate()
            .filter(|(_, (bytes, line))| scan.finds(bytes) && !writes_back(codec, line, bytes))
            .map(|(index, (bytes, _))| (index, bytes));
        Self::build(text, encoding, kept)
    }

    /// 持つ行（行の番号の昇順と、そのバイト列）と、そのときのテキスト（LF）から作る。持つ行がなければ `None`
    fn build<'a>(
        text: &str,
        encoding: TextEncoding,
        kept: impl IntoIterator<Item = (usize, &'a [u8])>,
    ) -> Option<Self> {
        let mut bytes = Vec::new();
        let mut ends = Vec::new();
        let mut at = Vec::new();
        for (index, line) in kept {
            bytes.extend_from_slice(line);
            ends.push(bytes.len());
            at.push(index);
        }
        if ends.is_empty() {
            return None;
        }
        // 持つ行と同じ字の並びの行を、標準の書き方の行も入れて、出てきた順に並べる
        let hashes: Vec<u64> = text.split('\n').map(line_hash).collect();
        let mut lines: Vec<(u64, Vec<Written>)> = at
            .iter()
            .filter_map(|index| hashes.get(*index))
            .map(|hash| (*hash, Vec::new()))
            .collect();
        lines.sort_unstable_by_key(|(hash, _)| *hash);
        lines.dedup_by_key(|(hash, _)| *hash);
        let mut next = at.iter().copied().enumerate().peekable();
        for (index, hash) in hashes.iter().enumerate() {
            let kept = next.next_if(|&(_, at)| at == index).map(|(kept, _)| kept);
            if let Ok(position) = lines.binary_search_by_key(hash, |(hash, _)| *hash)
                && let Some((_, all)) = lines.get_mut(position)
            {
                all.push(kept.map_or(Written::Standard, Written::Kept));
            }
        }
        Some(Self(Box::new(Record {
            encoding,
            bytes,
            ends,
            lines,
        })))
    }

    /// 記録を作ったときの文字コード
    #[must_use]
    pub fn encoding(&self) -> TextEncoding {
        self.0.encoding
    }

    /// 記録の大きさ
    #[must_use]
    pub fn counts(&self) -> KeptCounts {
        KeptCounts {
            lines: self.0.ends.len(),
            bytes: self.0.bytes.len(),
        }
    }
}

/// 行の字の並びを標準の書き方で書くと、読んだときのバイト列に戻るか（書けない字があれば戻らない）
fn writes_back(codec: &'static Encoding, line: &str, bytes: &[u8]) -> bool {
    let (written, _, unwritable) = codec.encode(line);
    !unwritable && *written == *bytes
}

/// 書き直すと変わるかもしれない符号の探し方（符号の単位ごとに歩き、先頭のバイトで見分ける）。
///
/// どの符号が変わるかは、符号の単位の全部を読んで書いて確かめた（テストの `every_unit_that_changes_is_found`）。
///
/// - Shift_JIS: NEC 特殊文字（`87`）・NEC 選定 IBM 拡張（`ED`・`EE`）・IBM 拡張（`FA`）・外字（`F0`〜`F9`）
/// - EUC-JP: NEC 特殊文字（`AD`）・`FCFB`（`FC`）・補助漢字（`8F` で始まる 3 バイト）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    ShiftJis,
    EucJp,
}

impl Scan {
    fn of(encoding: TextEncoding) -> Option<Self> {
        match encoding {
            TextEncoding::ShiftJis => Some(Self::ShiftJis),
            TextEncoding::EucJp => Some(Self::EucJp),
            TextEncoding::Utf8
            | TextEncoding::Utf8Bom
            | TextEncoding::Utf16Le
            | TextEncoding::Utf16Be => None,
        }
    }

    /// 書き直すと変わるかもしれない符号があるか。`bytes` は符号の単位の頭から始まる（ファイルの頭か、行の頭）
    fn finds(self, bytes: &[u8]) -> bool {
        let mut index = 0;
        while let Some(&lead) = bytes.get(index) {
            let (len, suspicious) = match self {
                Self::ShiftJis => match lead {
                    0x81..=0x9F | 0xE0..=0xFC => {
                        (2, matches!(lead, 0x87 | 0xED | 0xEE | 0xFA | 0xF0..=0xF9))
                    }
                    _ => (1, false),
                },
                Self::EucJp => match lead {
                    0x8E | 0xA1..=0xFE => (2, matches!(lead, 0xAD | 0xFC)),
                    0x8F => (3, true),
                    _ => (1, false),
                },
            };
            if suspicious {
                return true;
            }
            index += len;
        }
        false
    }
}

/// バイト列を改行（LF・CRLF・CR）で区切った行（改行は含めない）。改行が n 個なら n + 1 行
struct ByteLines<'a> {
    rest: Option<&'a [u8]>,
}

impl<'a> ByteLines<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: Some(bytes) }
    }
}

impl<'a> Iterator for ByteLines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let rest = self.rest?;
        let Some(at) = rest.iter().position(|&byte| byte == b'\n' || byte == b'\r') else {
            self.rest = None;
            return Some(rest);
        };
        let (line, after) = rest.split_at(at);
        let ending = if after.starts_with(b"\r\n") { 2 } else { 1 };
        self.rest = Some(after.get(ending..).unwrap_or_default());
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::decode_as;

    /// 読んで書くと、どうなるか
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum RoundTrip {
        /// 読めて、書くと同じバイト列
        Same,
        /// 読めて、書くと別のバイト列
        Changed,
        /// 読めるが、書けない
        Unwritable,
        /// 読めない（その文字コードのファイルとして開けない）
        Unreadable,
    }

    fn round_trip(unit: &[u8], encoding: TextEncoding) -> RoundTrip {
        let codec = legacy_codec(encoding);
        let Some(text) = codec.decode_without_bom_handling_and_without_replacement(unit) else {
            return RoundTrip::Unreadable;
        };
        let (written, _, unwritable) = codec.encode(&text);
        if unwritable {
            RoundTrip::Unwritable
        } else if *written == *unit {
            RoundTrip::Same
        } else {
            RoundTrip::Changed
        }
    }

    /// 符号の単位の全部: 1 バイトの全部と、2 バイトの全部（文字コードが Shift_JIS なら、先頭 `81-9F`・`E0-FC` ×
    /// 後ろ `40-7E`・`80-FC`。EUC-JP なら `A1-FE` × `A1-FE` と半角カナ `8E` + `A1-DF`）と、EUC-JP の補助漢字の全部
    /// （`8F` + `A1-FE` × `A1-FE`）
    fn all_units(encoding: TextEncoding) -> Vec<Vec<u8>> {
        let mut units: Vec<Vec<u8>> = (0..=u8::MAX).map(|byte| vec![byte]).collect();
        if encoding == TextEncoding::ShiftJis {
            for lead in (0x81..=0x9F).chain(0xE0..=0xFC) {
                for trail in (0x40..=0x7E).chain(0x80..=0xFC) {
                    units.push(vec![lead, trail]);
                }
            }
        } else {
            units.extend((0xA1..=0xDF).map(|trail| vec![0x8E, trail]));
            for lead in 0xA1..=0xFE {
                units.extend((0xA1..=0xFE).map(|trail| vec![lead, trail]));
            }
            for first in 0xA1..=0xFE {
                units.extend((0xA1..=0xFE).map(|second| vec![0x8F, first, second]));
            }
        }
        units
    }

    /// 単位の数え方: 説明・その単位を数えるか・数
    type Row = (&'static str, fn(&[u8], RoundTrip) -> bool, usize);

    fn count_units(encoding: TextEncoding, rows: &[Row]) {
        let units: Vec<(Vec<u8>, RoundTrip)> = all_units(encoding)
            .into_iter()
            .map(|unit| {
                let round_trip = round_trip(&unit, encoding);
                (unit, round_trip)
            })
            .collect();
        for (about, counts, expected) in rows {
            let count = units
                .iter()
                .filter(|(unit, round_trip)| counts(unit, *round_trip))
                .count();
            assert_eq!(count, *expected, "{encoding:?}: {about}");
        }
    }

    /// Shift_JIS の符号の単位の全部を読んで書いたときの数（`encoding_rs` の表が変わったら、ここで気づく）。
    /// 変わる符号は、どれも 2 バイトのまま（桁は変わらない）
    #[test]
    fn shift_jis_units_are_counted_by_how_they_round_trip() {
        use RoundTrip::{Changed, Same, Unreadable, Unwritable};
        count_units(
            TextEncoding::ShiftJis,
            &[
                ("1 バイトで、同じ", |u, r| u.len() == 1 && r == Same, 192),
                (
                    "1 バイトで、読めない",
                    |u, r| u.len() == 1 && r == Unreadable,
                    64,
                ),
                (
                    "NEC 特殊文字で、変わる",
                    |u, r| u[0] == 0x87 && r == Changed,
                    9,
                ),
                (
                    "NEC 選定 IBM 拡張で、変わる",
                    |u, r| matches!(u[0], 0xED | 0xEE) && r == Changed,
                    374,
                ),
                (
                    "IBM 拡張で、変わる",
                    |u, r| u[0] == 0xFA && r == Changed,
                    15,
                ),
                ("変わる（全部）", |_, r| r == Changed, 398),
                (
                    "変わって、長さも変わる",
                    |u, r| r == Changed && encode_len(u, TextEncoding::ShiftJis) != u.len(),
                    0,
                ),
                (
                    "外字で、書けない",
                    |u, r| matches!(u[0], 0xF0..=0xF9) && r == Unwritable,
                    1_880,
                ),
                ("書けない（全部）", |_, r| r == Unwritable, 1_880),
                (
                    "2 バイトで、読めない",
                    |u, r| u.len() == 2 && r == Unreadable,
                    1_676,
                ),
                ("2 バイトで、同じ", |u, r| u.len() == 2 && r == Same, 7_326),
            ],
        );
    }

    /// EUC-JP の符号の単位の全部を読んで書いたときの数。補助漢字で変わるものは、3 バイトが 2 バイトに縮む
    #[test]
    fn euc_jp_units_are_counted_by_how_they_round_trip() {
        use RoundTrip::{Changed, Same, Unreadable, Unwritable};
        count_units(
            TextEncoding::EucJp,
            &[
                ("1 バイトで、同じ", |u, r| u.len() == 1 && r == Same, 128),
                (
                    "1 バイトで、読めない",
                    |u, r| u.len() == 1 && r == Unreadable,
                    128,
                ),
                ("半角カナで、同じ", |u, r| u[0] == 0x8E && r == Same, 63),
                (
                    "NEC 特殊文字で、変わる",
                    |u, r| u[0] == 0xAD && r == Changed,
                    9,
                ),
                (
                    "￢（FCFB）で、変わる",
                    |u, r| u == [0xFC, 0xFB] && r == Changed,
                    1,
                ),
                (
                    "2 バイトで、変わる（全部）",
                    |u, r| u.len() == 2 && r == Changed,
                    10,
                ),
                (
                    "2 バイトで、変わって、長さも変わる",
                    |u, r| u.len() == 2 && r == Changed && encode_len(u, TextEncoding::EucJp) != 2,
                    0,
                ),
                (
                    "2 バイト（半角カナを除く）で、同じ",
                    |u, r| u.len() == 2 && u[0] != 0x8E && r == Same,
                    7_326,
                ),
                (
                    "2 バイトで、読めない",
                    |u, r| u.len() == 2 && r == Unreadable,
                    1_500,
                ),
                (
                    "補助漢字で、変わる",
                    |u, r| u.len() == 3 && r == Changed,
                    281,
                ),
                (
                    "補助漢字で、変わって 2 バイトに縮む",
                    |u, r| u.len() == 3 && r == Changed && encode_len(u, TextEncoding::EucJp) == 2,
                    281,
                ),
                (
                    "補助漢字で、書けない",
                    |u, r| u.len() == 3 && r == Unwritable,
                    5_786,
                ),
                ("書けない（全部）", |_, r| r == Unwritable, 5_786),
                (
                    "補助漢字で、読めない",
                    |u, r| u.len() == 3 && r == Unreadable,
                    2_769,
                ),
            ],
        );
    }

    /// 読んで書いたときのバイトの数
    fn encode_len(unit: &[u8], encoding: TextEncoding) -> usize {
        let codec = legacy_codec(encoding);
        codec
            .decode_without_bom_handling_and_without_replacement(unit)
            .map_or(0, |text| codec.encode(&text).0.len())
    }

    /// 符号の単位を 1 つだけ持つファイルを読むと、書き直すと変わる（書けない）単位なら記録があり、同じに書ける
    /// 単位なら記録がない。読めない単位のファイルは開けない。走査は変わる単位を 1 つも逃さず、変わらない単位で
    /// 記録を作らない
    #[test]
    fn every_unit_that_changes_is_found() {
        for encoding in [TextEncoding::ShiftJis, TextEncoding::EucJp] {
            for unit in all_units(encoding) {
                let read = decode_as(unit.as_slice(), encoding);
                match round_trip(&unit, encoding) {
                    RoundTrip::Unreadable => assert!(read.is_err(), "{encoding:?} {unit:02X?}"),
                    round_trip => {
                        let kept = read.ok().and_then(|file| file.original_bytes);
                        assert_eq!(
                            kept.is_some(),
                            round_trip != RoundTrip::Same,
                            "{encoding:?} {unit:02X?} {round_trip:?}"
                        );
                    }
                }
            }
        }
    }

    /// 変わる行だけを持ち、同じ字の並びの行は、標準の書き方のものも出てきた順に並べる
    #[test]
    fn keeps_only_the_lines_that_change() {
        // 「≒」を 13 区の符号（8790）で書いた行、標準の符号（81E0）で書いた行、ほかの行
        let body = [
            &[0x87, 0x90][..],
            b"\r\n",
            &[0x81, 0xE0],
            b"\r\nabc\r\n",
            &[0x87, 0x90],
            b"\n",
        ]
        .concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        assert_eq!(file.text, "≒\n≒\nabc\n≒\n");
        let original = file.original_bytes.unwrap();
        assert_eq!(original.encoding(), TextEncoding::ShiftJis);
        assert_eq!(original.counts(), KeptCounts { lines: 2, bytes: 4 });
        assert_eq!(
            original.0.lines,
            [(
                line_hash("≒"),
                vec![Written::Kept(0), Written::Standard, Written::Kept(1)]
            )]
        );
    }

    /// 記録ができるのは Shift_JIS・EUC-JP で、書き直すと変わる行があるときだけ
    #[test]
    fn only_files_with_lines_that_change_have_a_record() {
        // テキストは Shift_JIS で読んだもの（ほかの文字コードでも、同じテキストとバイト列を渡す）
        let judge = |body: &[u8], encoding| {
            let text = legacy_codec(TextEncoding::ShiftJis)
                .decode_without_bom_handling_and_without_replacement(body)
                .unwrap_or_default();
            OriginalBytes::judge(body, &text, encoding)
        };
        // NEC 特殊文字でも、標準の符号と同じもの（①）は変わらない
        assert_eq!(judge(&[0x87, 0x40], TextEncoding::ShiftJis), None);
        assert!(judge(&[0x87, 0x90], TextEncoding::ShiftJis).is_some());
        // 後ろのバイトの 87 は見ない（ぇ = 82 87）
        assert_eq!(judge(&[0x82, 0x87], TextEncoding::ShiftJis), None);
        for encoding in [
            TextEncoding::Utf8,
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16Le,
            TextEncoding::Utf16Be,
        ] {
            assert_eq!(judge(&[0x87, 0x90], encoding), None, "{encoding:?}");
        }
    }

    /// 改行（LF・CRLF・CR）で区切る。改行が n 個なら n + 1 行で、LF にそろえたテキストの行と 1 対 1
    #[test]
    fn byte_lines_split_at_every_line_ending() {
        let lines: Vec<&[u8]> = ByteLines::new(b"a\r\nb\rc\n\r\n").collect();
        assert_eq!(lines, [&b"a"[..], b"b", b"c", b"", b""]);
        assert_eq!(ByteLines::new(b"").collect::<Vec<_>>(), [&b""[..]]);
        assert_eq!(ByteLines::new(b"\r\r").count(), 3);
    }

    /// `Debug` は数だけ（バイト列も、行のハッシュも出さない）
    #[test]
    fn debug_shows_only_counts() {
        let body = [&[0x87, 0x90][..], b"\n", &[0xEE, 0xE0]].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.unwrap();
        let shown = format!("{original:?}");
        assert_eq!(
            shown,
            "OriginalBytes { encoding: ShiftJis, lines: <2 lines, 4 bytes>, .. }"
        );
        for (hash, _) in &original.0.lines {
            assert!(!shown.contains(&hash.to_string()), "{shown}");
        }
    }
}
