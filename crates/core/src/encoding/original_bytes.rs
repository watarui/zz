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
//! 保存のときは、今の行の字の並びが持っている行と同じなら、そのバイト列をそのまま書く（[`for_save`] が作る計画
//! [`SaveBytes`] を [`encode_with`](super::codec::encode_with) に渡す）。行を動かす・写す・並べ替える・元に戻す、の
//! どれでも同じ答えになり、行の差分も時計も要らない（保存の結果は入力だけで決まる）。持っていたバイト列は、使う前に
//! 必ず読み直して今の行と同じ字になるかを確かめるので、書いたものを読むと、いつも今のテキストになる。保存したら、
//! 書いたものが次の「もと」になる（[`after_save`]）。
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

impl Record {
    /// 持っている行（[`Written::Kept`] の番号）のバイト列
    fn kept(&self, kept: usize) -> Option<&[u8]> {
        let start = match kept.checked_sub(1) {
            None => 0,
            Some(previous) => *self.ends.get(previous)?,
        };
        self.bytes.get(start..*self.ends.get(kept)?)
    }
}

/// 保存の計画: 読んだときのバイト列のまま書く行（行の番号の昇順）と、そのバイト列。空なら標準の書き方で書く
/// （[`encode`](super::encode) と同じ）。
///
/// `Debug` は手書き: バイト列は利用者の文字なので、行の数とバイトの数だけを出す
/// （`SaveBytes { lines: <3 lines, 300 bytes>, .. }`。空なら `SaveBytes { lines: <none> }`）
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SaveBytes(Option<Plan>);

#[derive(Clone, PartialEq, Eq)]
struct Plan {
    /// 計画を作ったときの文字コード（ほかの文字コードで書くときは使わない）
    encoding: TextEncoding,
    /// 書く行のバイト列をつないだもの
    bytes: Vec<u8>,
    /// 書く行の番号（昇順）と、`bytes` の中の終わり（始まりは 1 つ前の終わり）
    lines: Vec<(usize, usize)>,
}

impl std::fmt::Debug for SaveBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("SaveBytes");
        match &self.0 {
            None => shown.field("lines", &format_args!("<none>")).finish(),
            Some(plan) => shown
                .field(
                    "lines",
                    &format_args!("<{} lines, {} bytes>", plan.lines.len(), plan.bytes.len()),
                )
                .finish_non_exhaustive(),
        }
    }
}

impl SaveBytes {
    /// `encoding` で書くときの、読んだときのバイト列のまま書く行（行の番号の昇順と、そのバイト列）。計画が空か、
    /// 計画を作ったときと違う文字コードで書くなら `None`
    pub(super) fn lines_for(
        &self,
        encoding: TextEncoding,
    ) -> Option<impl Iterator<Item = (usize, &[u8])>> {
        let plan = self.0.as_ref().filter(|plan| plan.encoding == encoding)?;
        let starts = std::iter::once(0).chain(plan.lines.iter().map(|&(_, end)| end));
        Some(
            plan.lines.iter().zip(starts).map(|(&(index, end), start)| {
                (index, plan.bytes.get(start..end).unwrap_or_default())
            }),
        )
    }
}

/// 読んだときの符号の記録を持ちうる文字コードか（同じ字を 2 通り以上のバイト列で書ける Shift_JIS・EUC-JP だけ。
/// UTF-8・UTF-16 は、読めたものは書いても変わらないので記録を持たない）。
///
/// セッションから戻すとき、控えの本文には記録が入っていないので、**読み直す値打ちがあるか**を決めるのに使う
#[must_use]
pub fn may_keep(encoding: TextEncoding) -> bool {
    Scan::of(encoding).is_some()
}

/// 保存の計画を作る。`text` は今のテキスト（LF）、`encoding` は書く文字コード。記録がない・記録の文字コードが
/// `encoding` と違うなら空の計画（標準の書き方）。
///
/// 今の行ごとに字の並びで記録を引き、同じ字の並びの行が出てきた順に、読んだときの書き方を当てる（読んだときより
/// 多ければ最後のもの）。読んだときのバイト列で書く行は、そのバイト列を読み直して今の行と同じ字になると確かめてから
/// 計画に入れる（ハッシュがぶつかっても、違う字は書かない。確かめられなければ標準の書き方）
#[must_use]
pub fn for_save(text: &str, encoding: TextEncoding, original: Option<&OriginalBytes>) -> SaveBytes {
    let Some(record) = original
        .map(|original| &*original.0)
        .filter(|record| record.encoding == encoding)
    else {
        return SaveBytes::default();
    };
    let codec = legacy_codec(encoding);
    // 字の並びごとに、ここまでに出てきた数
    let mut seen = vec![0_usize; record.lines.len()];
    let mut plan = Plan {
        encoding,
        bytes: Vec::new(),
        lines: Vec::new(),
    };
    for (index, line) in text.split('\n').enumerate() {
        let Ok(position) = record
            .lines
            .binary_search_by_key(&line_hash(line), |(hash, _)| *hash)
        else {
            continue;
        };
        let (Some((_, all)), Some(count)) = (record.lines.get(position), seen.get_mut(position))
        else {
            continue;
        };
        let written = all.get(*count).or_else(|| all.last());
        *count += 1;
        if let Some(Written::Kept(kept)) = written
            && let Some(bytes) = record.kept(*kept)
            && reads_as(codec, bytes, line)
        {
            plan.bytes.extend_from_slice(bytes);
            plan.lines.push((index, plan.bytes.len()));
        }
    }
    SaveBytes((!plan.lines.is_empty()).then_some(plan))
}

/// 保存したあとの記録（書いたものが次の「もと」になる）。`text` は書いたテキスト（LF）、`encoding` は書いた文字コード、
/// `plan` は書くときに渡した計画。読んだときのバイト列のまま書いた行がなければ（標準の書き方だけで書いたなら）`None`
#[must_use]
pub fn after_save(text: &str, encoding: TextEncoding, plan: &SaveBytes) -> Option<OriginalBytes> {
    OriginalBytes::build(text, encoding, plan.lines_for(encoding)?)
}

/// 持っていたバイト列を読むと、ちょうど `line` になるか
fn reads_as(codec: &'static Encoding, bytes: &[u8], line: &str) -> bool {
    codec
        .decode_without_bom_handling_and_without_replacement(bytes)
        .is_some_and(|read| read == line)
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
    use crate::encoding::{EncodeError, LineEnding, SaveLineEndings, decode_as, encode_with};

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
        let plan = for_save(&file.text, TextEncoding::ShiftJis, Some(&original));
        assert_eq!(
            format!("{plan:?}"),
            "SaveBytes { lines: <2 lines, 4 bytes>, .. }"
        );
        assert_eq!(
            format!("{:?}", SaveBytes::default()),
            "SaveBytes { lines: <none> }"
        );
    }

    /// 読んだときの改行のまま書く（改行の記録は持たないので、読んだ改行を改行ごとに並べる）
    fn as_read(detected: &crate::encoding::DetectedLineEndings) -> SaveLineEndings {
        use crate::encoding::DetectedLineEndings;
        match detected {
            DetectedLineEndings::None => SaveLineEndings::Uniform(LineEnding::Lf),
            DetectedLineEndings::Uniform(ending) => SaveLineEndings::Uniform(*ending),
            DetectedLineEndings::Mixed(all) => SaveLineEndings::PerLine(all.clone()),
        }
    }

    /// 記録に従って保存の計画を作り、書いたバイト列
    fn save(
        text: &str,
        encoding: TextEncoding,
        original: Option<&OriginalBytes>,
        line_endings: &SaveLineEndings,
    ) -> Result<Vec<u8>, EncodeError> {
        let plan = for_save(text, encoding, original);
        encode_with(text, encoding, line_endings, &plan).map(std::borrow::Cow::into_owned)
    }

    /// 人名の漢字: 氏名に NEC 選定 IBM 拡張の `髙`（EEE0）・`﨑`（ED95）がある固定長のファイルで、別の行の金額を
    /// 直して保存しても、触っていない行の氏名は読んだときのバイト列のまま（標準の書き方なら FBFC・FAB1 になる）
    #[test]
    fn untouched_names_keep_their_codes_when_another_line_is_edited() {
        let crlf = SaveLineEndings::Uniform(LineEnding::Crlf);
        let file_with = |amount: &[u8]| {
            [
                &b"01"[..],
                &[0xEE, 0xE0],
                b"0001000\r\n01",
                &[0xED, 0x95],
                b"0001000\r\n02    ",
                amount,
                b"\r\n",
            ]
            .concat()
        };
        let body = file_with(b"0002000");
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        assert_eq!(file.text, "01髙0001000\n01﨑0001000\n02    0002000\n");
        let edited = file.text.as_str().replace("0002000", "0003000");
        let written = save(
            &edited,
            TextEncoding::ShiftJis,
            file.original_bytes.as_ref(),
            &crlf,
        );
        assert_eq!(written, Ok(file_with(b"0003000")));
        // 記録がなければ（今までの書き方なら）、氏名のバイト列が変わる
        let standard = save(&edited, TextEncoding::ShiftJis, None, &crlf).unwrap();
        assert_eq!(standard.get(2..4), Some(&[0xFB, 0xFC][..]));
    }

    /// 記号: 摘要に `≒`・`∵` を 13 区の符号（8790・879A）で、`∵` を IBM 拡張の符号（FA5B）でも書いたファイルは、
    /// 何も変えずに保存し直すと同じバイト列（標準の書き方なら 81E0・81E6 になる）。EUC-JP の 13 区（ADF0）・
    /// `FCFB`・補助漢字（3 バイト。標準の書き方なら 2 バイトに縮む）も同じ
    #[test]
    fn symbols_written_in_other_codes_are_saved_as_they_were_read() {
        for (encoding, body) in [
            (
                TextEncoding::ShiftJis,
                [
                    &[0x87, 0x90][..],
                    b"\n",
                    &[0x87, 0x9A],
                    b"\n",
                    &[0xFA, 0x5B],
                    b"\n",
                    &[0x81, 0xE6],
                    b"\n",
                ]
                .concat(),
            ),
            (
                TextEncoding::EucJp,
                [
                    &[0xAD, 0xF0][..],
                    b"\r\n",
                    &[0xFC, 0xFB],
                    b"\r\n",
                    &[0x8F, 0xB0, 0xA9],
                    b"\r\n",
                ]
                .concat(),
            ),
        ] {
            let file = decode_as(body.as_slice(), encoding).unwrap();
            let written = save(
                &file.text,
                encoding,
                file.original_bytes.as_ref(),
                &as_read(&file.line_endings),
            );
            assert_eq!(written, Ok(body.clone()), "{encoding:?}");
            let standard = save(&file.text, encoding, None, &as_read(&file.line_endings));
            assert_ne!(standard, Ok(body), "{encoding:?}");
        }
    }

    /// 外字（F040 から）のある Shift_JIS のファイルは、外字の行を変えなければ保存できる（標準の書き方では書けない）。
    /// 外字の行を書き換えると、その行は標準の書き方になるので、書けずに外字の位置を返す
    #[test]
    fn lines_with_user_defined_characters_can_be_saved_unless_edited() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        let body = [&b"name "[..], &[0xF0, 0x40], b"\nmemo\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(file.text, "name \u{E000}\nmemo\n");
        assert!(matches!(
            save(&file.text, TextEncoding::ShiftJis, None, &lf),
            Err(EncodeError::Unrepresentable {
                character: '\u{E000}',
                offset: 5,
                ..
            })
        ));
        let edited = "name \u{E000}\nmemo 2\n";
        assert_eq!(
            save(edited, TextEncoding::ShiftJis, original, &lf),
            Ok([&b"name "[..], &[0xF0, 0x40], b"\nmemo 2\n"].concat())
        );
        let edited = "memo\nnames \u{E000}\n";
        assert_eq!(
            save(edited, TextEncoding::ShiftJis, original, &lf),
            Err(EncodeError::Unrepresentable {
                character: '\u{E000}',
                offset: 11,
                encoding: TextEncoding::ShiftJis,
            })
        );
    }

    /// 同じ字の並びでバイト列の違う行は、出てきた順に当てる（読んだときより多ければ最後のもの）
    #[test]
    fn lines_with_the_same_text_get_the_codes_in_the_order_they_appeared() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        let body = [&[0x87, 0x90][..], b"\n", &[0x81, 0xE0], b"\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(
            save("≒\n≒\n≒\n", TextEncoding::ShiftJis, original, &lf),
            Ok([
                &[0x87, 0x90][..],
                b"\n",
                &[0x81, 0xE0],
                b"\n",
                &[0x81, 0xE0],
                b"\n"
            ]
            .concat())
        );
        let body = [&[0x81, 0xE0][..], b"\n", &[0x87, 0x90], b"\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        assert_eq!(
            save(
                "≒\n≒\n≒\n",
                TextEncoding::ShiftJis,
                file.original_bytes.as_ref(),
                &lf
            ),
            Ok([
                &[0x81, 0xE0][..],
                b"\n",
                &[0x87, 0x90],
                b"\n",
                &[0x87, 0x90],
                b"\n"
            ]
            .concat())
        );
    }

    /// 記録の文字コードと違う文字コードで書くときは、記録を使わない（計画は空。違う計画を渡しても使わない）。
    /// 文字コードを戻せば、また使う
    #[test]
    fn the_record_is_used_only_with_its_own_encoding() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        let body = [&[0x87, 0x90][..], b"\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        for encoding in TextEncoding::ALL {
            let plan = for_save(&file.text, encoding, original);
            assert_eq!(
                plan == SaveBytes::default(),
                encoding != TextEncoding::ShiftJis,
                "{encoding:?}"
            );
        }
        let plan = for_save(&file.text, TextEncoding::ShiftJis, original);
        for encoding in TextEncoding::ALL {
            let with =
                encode_with(&file.text, encoding, &lf, &plan).map(std::borrow::Cow::into_owned);
            let standard = crate::encoding::encode(&file.text, encoding, &lf)
                .map(std::borrow::Cow::into_owned);
            assert_eq!(
                with == standard,
                encoding != TextEncoding::ShiftJis,
                "{encoding:?}"
            );
        }
        assert_eq!(after_save(&file.text, TextEncoding::EucJp, &plan), None);
        assert_eq!(
            after_save(&file.text, TextEncoding::ShiftJis, &plan).as_ref(),
            original
        );
    }

    /// 保存したあとの記録は、書いた行のうち読んだときのバイト列のまま書いた行だけを持つ。標準の書き方だけで書いたなら
    /// 記録はない
    #[test]
    fn the_record_after_saving_keeps_only_the_lines_written_as_read() {
        let body = [&[0x87, 0x90][..], b"\nabc\n", &[0xEE, 0xE0], b"\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(
            original.map(OriginalBytes::counts),
            Some(KeptCounts { lines: 2, bytes: 4 })
        );
        // 髙の行を書き換えた
        let edited = "≒\nabc\n髙 2\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        let after = after_save(edited, TextEncoding::ShiftJis, &plan);
        assert_eq!(
            after.as_ref().map(OriginalBytes::counts),
            Some(KeptCounts { lines: 1, bytes: 2 })
        );
        // 次の保存も同じバイト列
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        assert_eq!(
            save(edited, TextEncoding::ShiftJis, after.as_ref(), &lf),
            save(edited, TextEncoding::ShiftJis, original, &lf)
        );
        // 変わる行を全部書き換えた
        let plan = for_save("= \nabc\n", TextEncoding::ShiftJis, original);
        assert_eq!(plan, SaveBytes::default());
        assert_eq!(after_save("= \nabc\n", TextEncoding::ShiftJis, &plan), None);
    }

    /// 作り話のファイルをバイト列から作って確かめる性質（今ある往復のテストはテキストから作るので、標準でない符号を
    /// 通らない）
    mod properties {
        use super::*;
        use crate::encoding::{encode, encode_char};
        use proptest::prelude::*;
        use proptest::sample::select;

        /// 作り話のファイルの材料（改行を含まない符号の単位）
        struct Units {
            /// 書き直すと変わる単位の全部
            changed: Vec<Vec<u8>>,
            /// 読めるが書けない単位の全部
            unwritable: Vec<Vec<u8>>,
            /// 書き直すと変わる単位のいくつかと、その字の標準の符号（同じ字の並びでバイト列の違う行ができやすいように）
            pairs: Vec<Vec<u8>>,
            /// 書き直しても変わらない単位のうち、走査が疑わない単位の全部（改行を除く）
            plain: Vec<Vec<u8>>,
        }

        fn units(encoding: TextEncoding) -> Units {
            let codec = legacy_codec(encoding);
            let scan = Scan::of(encoding);
            let classified: Vec<(Vec<u8>, RoundTrip)> = all_units(encoding)
                .into_iter()
                .filter(|unit| unit != b"\n" && unit != b"\r")
                .map(|unit| {
                    let round_trip = round_trip(&unit, encoding);
                    (unit, round_trip)
                })
                .collect();
            let of = |wanted: RoundTrip| -> Vec<Vec<u8>> {
                classified
                    .iter()
                    .filter(|(_, round_trip)| *round_trip == wanted)
                    .map(|(unit, _)| unit.clone())
                    .collect()
            };
            let changed = of(RoundTrip::Changed);
            // 散らばった数個と、符号が 3 つある `∵`（879A・FA5B・81E6）・`￢`・`FCFB` など
            let named: &[&[u8]] = match encoding {
                TextEncoding::ShiftJis => &[
                    &[0x87, 0x9A],
                    &[0xFA, 0x5B],
                    &[0xEE, 0xE0],
                    &[0xEE, 0xF9],
                    &[0xFA, 0x54],
                ],
                _ => &[&[0xFC, 0xFB], &[0xAD, 0xF0]],
            };
            let pairs = changed
                .iter()
                .step_by(changed.len() / 4 + 1)
                .map(Vec::as_slice)
                .chain(named.iter().copied())
                .flat_map(|unit| {
                    let text = codec
                        .decode_without_bom_handling_and_without_replacement(unit)
                        .unwrap_or_default();
                    [unit.to_vec(), codec.encode(&text).0.into_owned()]
                })
                .collect();
            let plain = of(RoundTrip::Same)
                .into_iter()
                .filter(|unit| scan.is_some_and(|scan| !scan.finds(unit)))
                .collect();
            Units {
                changed,
                unwritable: of(RoundTrip::Unwritable),
                pairs,
                plain,
            }
        }

        /// 行の中身の材料: 変わる単位・書けない単位を厚めに、変わらない単位を混ぜる
        fn piece(encoding: TextEncoding) -> impl Strategy<Value = Vec<u8>> {
            let Units {
                changed,
                unwritable,
                pairs,
                plain,
            } = units(encoding);
            let few_plain = vec![b"a".to_vec(), b" ".to_vec()];
            prop_oneof![
                4 => select(pairs),
                1 => select(changed),
                1 => select(unwritable),
                2 => select(plain),
                2 => select(few_plain),
            ]
        }

        fn line_break() -> impl Strategy<Value = Vec<u8>> {
            select(vec![b"\n".to_vec(), b"\r\n".to_vec(), b"\r".to_vec()])
        }

        /// 作り話のファイル: 行の中身の材料と改行（LF・CRLF・CR）を並べたもの。どの並びも読める
        fn file(encoding: TextEncoding) -> impl Strategy<Value = Vec<u8>> {
            proptest::collection::vec(prop_oneof![3 => piece(encoding), 1 => line_break()], 0..40)
                .prop_map(|pieces| pieces.concat())
        }

        /// Shift_JIS か EUC-JP の、作り話のファイル
        fn any_file() -> impl Strategy<Value = (TextEncoding, Vec<u8>)> {
            prop_oneof![
                file(TextEncoding::ShiftJis).prop_map(|bytes| (TextEncoding::ShiftJis, bytes)),
                file(TextEncoding::EucJp).prop_map(|bytes| (TextEncoding::EucJp, bytes)),
            ]
        }

        /// 同じ字の並びの行が、どれも同じバイト列のファイルの行（改行を含まない）
        fn consistent_lines(encoding: TextEncoding) -> impl Strategy<Value = Vec<Vec<u8>>> {
            let line =
                proptest::collection::vec(piece(encoding), 0..4).prop_map(|pieces| pieces.concat());
            proptest::collection::vec(line, 1..12).prop_map(move |lines| {
                let codec = legacy_codec(encoding);
                let mut first: Vec<(String, Vec<u8>)> = Vec::new();
                lines
                    .into_iter()
                    .map(|line| {
                        let text = codec
                            .decode_without_bom_handling_and_without_replacement(&line)
                            .unwrap_or_default()
                            .into_owned();
                        if let Some((_, bytes)) = first.iter().find(|(seen, _)| *seen == text) {
                            return bytes.clone();
                        }
                        first.push((text, line.clone()));
                        line
                    })
                    .collect()
            })
        }

        fn any_consistent_lines() -> impl Strategy<Value = (TextEncoding, Vec<Vec<u8>>)> {
            prop_oneof![
                consistent_lines(TextEncoding::ShiftJis)
                    .prop_map(|lines| (TextEncoding::ShiftJis, lines)),
                consistent_lines(TextEncoding::EucJp)
                    .prop_map(|lines| (TextEncoding::EucJp, lines)),
            ]
        }

        /// 行への編集
        #[derive(Debug, Clone)]
        enum Edit {
            Remove(usize),
            Swap(usize, usize),
            /// 1 つ目の行を写して、2 つ目の位置に入れる
            Copy(usize, usize),
            /// 行の、何文字目かの前に字を打つ
            Type(usize, usize, char),
        }

        fn edit() -> impl Strategy<Value = Edit> {
            // 符号が 2 つある字・どちらでも書けない字（私用領域の外字・絵文字）も打つ
            let typed = select(vec!['a', 'あ', '≒', '髙', '∵', '￢', 'Ⅰ', '\u{E000}', '😀']);
            prop_oneof![
                any::<usize>().prop_map(Edit::Remove),
                (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Edit::Swap(a, b)),
                (any::<usize>(), any::<usize>()).prop_map(|(from, to)| Edit::Copy(from, to)),
                (any::<usize>(), any::<usize>(), typed)
                    .prop_map(|(line, at, character)| Edit::Type(line, at, character)),
            ]
        }

        fn edited(text: &str, edits: &[Edit]) -> String {
            let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
            for edit in edits {
                let len = lines.len();
                match *edit {
                    Edit::Remove(at) => {
                        if len > 1 {
                            lines.remove(at % len);
                        }
                    }
                    Edit::Swap(a, b) => lines.swap(a % len, b % len),
                    Edit::Copy(from, to) => {
                        let line = lines[from % len].clone();
                        lines.insert(to % (len + 1), line);
                    }
                    Edit::Type(line, at, character) => {
                        let line = &mut lines[line % len];
                        let at = line
                            .char_indices()
                            .map(|(index, _)| index)
                            .chain([line.len()])
                            .nth(at % (line.chars().count() + 1))
                            .unwrap_or(line.len());
                        line.insert(at, character);
                    }
                }
            }
            lines.join("\n")
        }

        proptest! {
            /// 誤りなく読めたどんなバイト列も、何も変えずに（読んだときの改行で）保存すると、同じバイト列
            #[test]
            fn saving_without_changes_gives_the_same_bytes((encoding, bytes) in any_file()) {
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let written = save(&file.text, encoding, file.original_bytes.as_ref(), &as_read(&file.line_endings));
                prop_assert_eq!(written, Ok(bytes));
            }

            /// どんな編集のあとでも、書けたものを読み直すと今のテキスト。書けないのは、計画にない行に、その文字コードで
            /// 表せない字があるときだけ
            #[test]
            fn what_is_written_reads_back_as_the_text(
                (encoding, bytes) in any_file(),
                edits in proptest::collection::vec(edit(), 0..6),
                ending in 0..3_usize,
            ) {
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let text = edited(&file.text, &edits);
                let line_endings = SaveLineEndings::Uniform(LineEnding::ALL[ending]);
                match save(&text, encoding, file.original_bytes.as_ref(), &line_endings) {
                    Ok(written) => {
                        let read = decode_as(written, encoding).unwrap();
                        prop_assert_eq!(read.text.as_str(), text.as_str());
                    }
                    Err(EncodeError::Unrepresentable { character, offset, .. }) => {
                        prop_assert_eq!(encode_char(character, encoding), None);
                        prop_assert_eq!(text.get(offset..).and_then(|rest| rest.chars().next()), Some(character));
                    }
                }
            }

            /// 保存したあとの記録は、書いたものを読み直して作った記録と同じ（次の保存は、書いたものを「もと」にする）
            #[test]
            fn the_record_after_saving_is_the_record_of_what_was_written(
                (encoding, bytes) in any_file(),
                edits in proptest::collection::vec(edit(), 0..6),
            ) {
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let text = edited(&file.text, &edits);
                let plan = for_save(&text, encoding, file.original_bytes.as_ref());
                let crlf = SaveLineEndings::Uniform(LineEnding::Crlf);
                let Ok(written) = encode_with(&text, encoding, &crlf, &plan) else {
                    return Ok(());
                };
                let read = decode_as(written.into_owned(), encoding).unwrap();
                prop_assert_eq!(after_save(&text, encoding, &plan), read.original_bytes);
            }

            /// 同じ字の並びの行がどれも同じバイト列のファイルで、1 行だけ書き換えたら、ほかの行のバイト列は同じ
            #[test]
            fn changing_one_line_keeps_the_bytes_of_the_others(
                (encoding, lines) in any_consistent_lines(),
                at in any::<usize>(),
                replacement in "[a≒髙∵あ]{0,3}",
            ) {
                let bytes = lines.join(&b"\r\n"[..]);
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let at = at % lines.len();
                let mut texts: Vec<&str> = file.text.as_str().split('\n').collect();
                texts[at] = &replacement;
                let text = texts.join("\n");
                let crlf = SaveLineEndings::Uniform(LineEnding::Crlf);
                let written = save(&text, encoding, file.original_bytes.as_ref(), &crlf).unwrap();
                let written: Vec<&[u8]> = ByteLines::new(&written).collect();
                prop_assert_eq!(written.len(), lines.len());
                for (index, (written, line)) in written.iter().zip(&lines).enumerate() {
                    if index != at {
                        prop_assert_eq!(*written, line.as_slice(), "line {}", index);
                    }
                }
            }

            /// 同じ字の並びの行がどれも同じバイト列のファイルで、行を並べ替えても・写しても、どの行も読んだときの
            /// バイト列
            #[test]
            fn moved_and_copied_lines_keep_their_bytes(
                (encoding, lines) in any_consistent_lines(),
                order in proptest::collection::vec(any::<usize>(), 1..16),
            ) {
                let bytes = lines.join(&b"\n"[..]);
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let texts: Vec<&str> = file.text.as_str().split('\n').collect();
                let picked: Vec<usize> = order.iter().map(|pick| pick % lines.len()).collect();
                let text = picked.iter().map(|&index| texts[index]).collect::<Vec<_>>().join("\n");
                let lf = SaveLineEndings::Uniform(LineEnding::Lf);
                let written = save(&text, encoding, file.original_bytes.as_ref(), &lf).unwrap();
                let written: Vec<&[u8]> = ByteLines::new(&written).collect();
                let expected: Vec<&[u8]> = picked.iter().map(|&index| lines[index].as_slice()).collect();
                prop_assert_eq!(written, expected);
            }

            /// 走査が疑う符号のないバイト列には記録がなく、どの文字コードで書いても計画は空で、`encode_with` は
            /// `encode` と同じバイト列（表せない字の誤りも同じ）
            #[test]
            fn plain_files_have_no_record_and_are_written_as_before(
                (encoding, pieces) in prop_oneof![
                    proptest::collection::vec(prop_oneof![3 => select(units(TextEncoding::ShiftJis).plain), 1 => line_break()], 0..40)
                        .prop_map(|pieces| (TextEncoding::ShiftJis, pieces)),
                    proptest::collection::vec(prop_oneof![3 => select(units(TextEncoding::EucJp).plain), 1 => line_break()], 0..40)
                        .prop_map(|pieces| (TextEncoding::EucJp, pieces)),
                ],
                ending in 0..3_usize,
            ) {
                let bytes = pieces.concat();
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                prop_assert_eq!(&file.original_bytes, &None);
                let line_endings = SaveLineEndings::Uniform(LineEnding::ALL[ending]);
                for encoding in TextEncoding::ALL {
                    let plan = for_save(&file.text, encoding, None);
                    prop_assert_eq!(&plan, &SaveBytes::default());
                    prop_assert_eq!(
                        encode_with(&file.text, encoding, &line_endings, &plan),
                        encode(&file.text, encoding, &line_endings)
                    );
                }
            }
        }
    }
}
