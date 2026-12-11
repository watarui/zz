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
//! 行のバイト列に重ねて、**ファイルごとの符号の表**（`CodeTable`）を持つ。「この字は、このファイルではこの符号」の
//! 表で、1 つの符号でしか出ていない字だけを入れる。表で書き直すと元どおりになる行は、バイト列を持たなくてよくなる
//! （NEC 選定の符号でそろったファイルなら、持つ行は 0 になる）。表にある字は、書き換えた行でも新しく打った字でも
//! その符号で書く（「ファイルの流儀に合わせる」）。2 つ以上の符号で出ていた字だけは、書き換えた行では標準の符号で
//! 書き、その数を数える（[`SaveBytes::standardized`]）。
//!
//! 保存のときは、今の行の字の並びが持っている行と同じなら、そのバイト列をそのまま書く（[`for_save`] が作る計画
//! [`SaveBytes`] を [`encode_with`](super::codec::encode_with) に渡す）。行を動かす・写す・並べ替える・元に戻す、の
//! どれでも同じ答えになり、行の差分も時計も要らない（保存の結果は入力だけで決まる）。持っていたバイト列は、使う前に
//! 必ず読み直して今の行と同じ字になるかを確かめるので、書いたものを読むと、いつも今のテキストになる。保存したら、
//! 書いたものが次の「もと」になる（[`after_save`]。書いたバイト列を呼び手から受け取るので、符号化は保存 1 回につき
//! 1 度きり）。
//!
//! 行は改行（LF・CRLF・CR）で区切った中身で、LF にそろえたテキストを `\n` で区切ったものと 1 対 1（末尾の改行の
//! 後ろの空の行も 1 つと数える）。Shift_JIS・EUC-JP では `0A`・`0D` が符号の 2 バイト目以降に来ないので、
//! バイト列のまま区切れる。改行そのものは [`SaveLineEndings`](super::SaveLineEndings) が決める。

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::num::{NonZeroU8, NonZeroUsize};

use encoding_rs::Encoding;

use super::TextEncoding;
use super::codec::legacy_codec;
use super::line_ending::line_hash;

/// 読んだときの符号の記録。標準の書き方では元どおりにならない行か、標準と違う符号の字のあるファイルにだけある。
///
/// 持つのは、符号の表で書き直しても元どおりにならない行のバイト列と、その行と同じ字の並びの行が、出てきた順に
/// どう書かれていたか（同じ字の並びでバイト列の違う行があっても、何も変えなければ同じファイルに戻すため）と、
/// ファイルごとの符号の表。
///
/// 中身は箱に入れる: 記録はめったになく、[`DecodedFile`](super::DecodedFile) と、それを運ぶ Event の大きさを
/// ふつうのファイルで増やさないため（`Option<OriginalBytes>` はポインタ 1 つ分）。
///
/// `Debug` は手書き: バイト列も字も利用者の文字なので、行の数・バイトの数・表の字の数だけを出す
/// （`OriginalBytes { encoding: ShiftJis, lines: <12 lines, 1200 bytes>, codes: <3>, .. }`）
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
    /// このファイルの符号の表
    codes: CodeTable,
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
        let KeptCounts {
            lines,
            bytes,
            codes,
        } = self.counts();
        f.debug_struct("OriginalBytes")
            .field("encoding", &self.0.encoding)
            .field("lines", &format_args!("<{lines} lines, {bytes} bytes>"))
            .field("codes", &format_args!("<{codes}>"))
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
    /// 符号の表にある字の数（読んだときの符号で書く字）
    pub codes: usize,
}

/// 書き直すと変わる行（符号の表で書き直しても元どおりにならなければ、バイト列を持つ）
struct Changed<'a> {
    /// 行の番号（0 から）
    index: usize,
    /// 読んだときのバイト列（改行は含めない）
    bytes: &'a [u8],
    /// その行の字の並び
    line: &'a str,
}

impl OriginalBytes {
    /// 読んだバイト列（BOM を除いた本体）と、それを読んで LF にそろえたテキストから作る。書き直すと変わる行も、
    /// 標準と違う符号の字もなければ `None`（Shift_JIS・EUC-JP でなければ、いつも `None`。UTF-8・UTF-16 は、
    /// 読めたものは書いても変わらない）
    #[must_use]
    pub fn judge(body: &[u8], text: &str, encoding: TextEncoding) -> Option<Self> {
        let scan = Scan::of(encoding)?;
        // ふつうのファイルは、ここで終わる
        if !scan.finds(body) {
            return None;
        }
        let codec = legacy_codec(encoding);
        let changed: Vec<Changed<'_>> = ByteLines::new(body)
            .zip(text.split('\n'))
            .enumerate()
            .filter(|(_, (bytes, line))| scan.finds(bytes) && !writes_back(codec, line, bytes))
            .map(|(index, (bytes, line))| Changed { index, bytes, line })
            .collect();
        if changed.is_empty() {
            return None;
        }
        // 符号の表を作り、表で書き直すと元どおりになる行は持たない（記録が小さくなる）
        let table = CodeTable::of(scan, encoding, body, &changed);
        let mut written = Vec::new();
        let kept: Vec<(usize, &[u8])> = changed
            .iter()
            .filter(|changed| {
                table.is_empty() || !table.writes_back(encoding, changed, &mut written)
            })
            .map(|changed| (changed.index, changed.bytes))
            .collect();
        Self::build(text, encoding, kept, table)
    }

    /// 持つ行（行の番号の昇順と、そのバイト列）・符号の表と、そのときのテキスト（LF）から作る。どちらもなければ `None`
    fn build<'a>(
        text: &str,
        encoding: TextEncoding,
        kept: impl IntoIterator<Item = (usize, &'a [u8])>,
        codes: CodeTable,
    ) -> Option<Self> {
        let mut bytes = Vec::new();
        let mut ends = Vec::new();
        let mut at = Vec::new();
        for (index, line) in kept {
            bytes.extend_from_slice(line);
            ends.push(bytes.len());
            at.push(index);
        }
        if ends.is_empty() && codes.is_empty() {
            return None;
        }
        // 持つ行がなければ、字の並びの表も要らない（表だけで元どおりに書ける）
        let lines = if ends.is_empty() {
            Vec::new()
        } else {
            written_in_order(text, &at)
        };
        Some(Self(Box::new(Record {
            encoding,
            bytes,
            ends,
            lines,
            codes,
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
            codes: self.0.codes.len(),
        }
    }

    /// このファイルの符号の表を、「この字は書けるか・何バイトか」だけを答える形で写す（[`CodeWidths`]）。
    ///
    /// 写すのは表にある字の数だけなので、保存のたび・確かめのたびに作ってよい
    #[must_use]
    pub fn code_widths(&self) -> CodeWidths {
        CodeWidths {
            encoding: (!self.0.codes.is_empty()).then_some(self.0.encoding),
            widths: self.0.codes.widths(),
        }
    }
}

/// 「この字は、このファイルで読んだときの符号で書けるか・何バイトか」だけを答える表
/// （[`OriginalBytes::code_widths`] が作る）。
///
/// 固定長のレコードの桁を数える側（[`RecordLayout`](crate::records::RecordLayout)）のための口。符号そのもの
/// （バイト列）は渡さない: 外に出すと、記録を通さずに保存のバイト列を組み立てられてしまい、「持っていたバイト列は、
/// 使う前に必ず読み直して今の行と同じ字になるかを確かめる」という約束が崩れる。
///
/// 記録のないふつうのファイルは空の表（[`CodeWidths::default`]。どの字も `None`）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeWidths {
    /// 表を作ったときの文字コード（空の表なら `None`）
    encoding: Option<TextEncoding>,
    /// 表にある字と、その符号のバイト数（字の昇順）
    widths: Vec<(char, NonZeroU8)>,
}

impl CodeWidths {
    /// `encoding` で書くとき、この字をこのファイルの符号で書けるなら、その符号のバイト数（外字なら 2 バイト、
    /// 補助漢字なら 3 バイト）。
    ///
    /// 表になければ・表を作ったときと違う文字コードで書くなら `None`（そのときは標準の書き方で数える。違う文字コードで
    /// 書くときは、保存も記録を使わない）
    #[must_use]
    pub fn width_of(&self, character: char, encoding: TextEncoding) -> Option<NonZeroUsize> {
        if self.encoding != Some(encoding) {
            return None;
        }
        let at = self
            .widths
            .binary_search_by_key(&character, |(character, _)| *character)
            .ok()?;
        self.widths.get(at).map(|(_, len)| NonZeroUsize::from(*len))
    }
}

/// 持つ行と同じ字の並びの行を、標準の書き方の行も入れて、出てきた順に並べる（`at` は持つ行の番号の昇順）
fn written_in_order(text: &str, at: &[usize]) -> Vec<(u64, Vec<Written>)> {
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
    lines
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

    /// 読んだときに、この字の並びの行をどう書いていたか（同じ字の並びの行は、出てきた順に当てる。読んだときより
    /// 多ければ最後のもの）。
    ///
    /// `seen` は字の並びごとに、ここまでに出てきた数（[`Record::lines`] と同じ並び）
    fn writing(&self, line: &str, seen: &mut [usize]) -> Writing<'_> {
        let Ok(position) = self
            .lines
            .binary_search_by_key(&line_hash(line), |(hash, _)| *hash)
        else {
            return Writing::Fresh;
        };
        let (Some((_, all)), Some(count)) = (self.lines.get(position), seen.get_mut(position))
        else {
            return Writing::Fresh;
        };
        let written = all.get(*count).or_else(|| all.last());
        *count += 1;
        match written {
            Some(Written::Standard) => Writing::Standard,
            Some(Written::Kept(kept)) => match self.kept(*kept) {
                Some(bytes) => Writing::AsRead(*kept, bytes),
                None => Writing::Fresh,
            },
            None => Writing::Fresh,
        }
    }

    /// 標準の符号に書き換えた字の数。
    ///
    /// 使わなかった持つ行（書き換えた・消した行）にあった「混ざった字」のうち、書き直す行にも出てくる分を数える
    /// （行ごと消したのなら、どこにも書かれないので数えない）。`used` は持つ行を使ったか、`fresh` は書き直す行での
    /// 字ごとの数
    fn standardized(&self, encoding: TextEncoding, used: &[bool], fresh: &[usize]) -> usize {
        let mut lost = vec![0_usize; self.codes.mixed.len()];
        for kept in (0..self.ends.len()).filter(|kept| used.get(*kept) != Some(&true)) {
            if let Some(bytes) = self.kept(kept) {
                self.codes.count_mixed(encoding, bytes, &mut lost);
            }
        }
        lost.iter()
            .zip(fresh)
            .map(|(lost, fresh)| *lost.min(fresh))
            .sum()
    }
}

/// 保存のときに、その行をどう書くか
enum Writing<'a> {
    /// 読んだときのバイト列で書く（持つ行の番号と、そのバイト列）
    AsRead(usize, &'a [u8]),
    /// 読んだときも標準の書き方だった（標準の書き方で書けば、読んだときのまま）
    Standard,
    /// 記録にない字の並び（書き換えた行・新しく打った行）。符号の表で書く
    Fresh,
}

/// 1 つの字の符号（Shift_JIS・EUC-JP の符号の単位。補助漢字の 3 バイトまで）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Code {
    bytes: [u8; 3],
    len: u8,
}

impl Code {
    /// 符号の単位から（3 バイトを超えれば `None`）
    fn of(unit: &[u8]) -> Option<Self> {
        let mut bytes = [0; 3];
        bytes.get_mut(..unit.len())?.copy_from_slice(unit);
        Some(Self {
            bytes,
            len: u8::try_from(unit.len()).ok()?,
        })
    }

    fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or_default()
    }
}

/// その字が、このファイルでどの符号で出ていたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// 1 つの符号でしか出ていない（表に入れる）
    One(Code),
    /// 2 つ以上の符号で出ている（表に入れない。書き換えた行では標準の符号で書く）
    Many,
}

/// ファイルごとの符号の表: 「この字は、このファイルではこの符号」。
///
/// 標準と違う符号で書かれた字のうち、**1 つの符号でしか出ていない字**だけを入れる（2 つ以上の符号で出ていた字は、
/// どちらで書くべきか決められないので、書き換えた行では標準の符号で書く）。
///
/// 表にある字は、書き換えた行でも新しく打った字でも、その符号で書く（「ファイルの流儀に合わせる」）。読めるのに
/// 標準の書き方では書けない字（外字・補助漢字の多く）も、表にあれば書ける
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct CodeTable {
    /// 1 つの符号でしか出ていない字と、その符号（字の昇順）
    codes: Vec<(char, Code)>,
    /// 2 つ以上の符号で出ていた字（字の昇順）
    mixed: Vec<char>,
    /// `codes` のいちばん小さい字（表にない字を速く外すため。表が空なら `None`）
    lowest: Option<char>,
}

impl CodeTable {
    /// 書き直すと変わる行から、標準と違う符号で書かれた字を集め、**本文の全部を 1 度見て**、ほかの符号でも
    /// 出ている字を外す（1 つの符号でしか出ていない字だけが表に入る）
    fn of(scan: Scan, encoding: TextEncoding, body: &[u8], changed: &[Changed<'_>]) -> Self {
        let codec = legacy_codec(encoding);
        // 変わる行に出てきた、標準と違う符号（同じ符号は 1 度しか読まない）
        let mut found: HashMap<Code, Option<char>> = HashMap::new();
        for changed in changed {
            for (unit, suspicious) in Units::new(scan, changed.bytes) {
                let Some(code) = suspicious.then(|| Code::of(unit)).flatten() else {
                    continue;
                };
                if let Entry::Vacant(slot) = found.entry(code) {
                    let character = one_char(codec, unit)
                        .filter(|character| standard_code(*character, encoding) != Some(code));
                    slot.insert(character);
                }
            }
        }
        let mut seen: HashMap<char, Seen> = HashMap::new();
        for (code, character) in found
            .iter()
            .filter_map(|(code, character)| Some((*code, (*character)?)))
        {
            seen.entry(character)
                .and_modify(|seen| {
                    if *seen != Seen::One(code) {
                        *seen = Seen::Many;
                    }
                })
                .or_insert(Seen::One(code));
        }
        mark_mixed(scan, encoding, body, &mut seen);
        let mut single: Vec<(char, Code)> = seen
            .iter()
            .filter_map(|(character, seen)| match seen {
                Seen::One(code) => Some((*character, *code)),
                Seen::Many => None,
            })
            .collect();
        single.sort_unstable_by_key(|(character, _)| *character);
        let mut mixed: Vec<char> = seen
            .iter()
            .filter(|(_, seen)| **seen == Seen::Many)
            .map(|(character, _)| *character)
            .collect();
        mixed.sort_unstable();
        Self {
            lowest: single.first().map(|(character, _)| *character),
            codes: single,
            mixed,
        }
    }

    /// 表にある字の数
    fn len(&self) -> usize {
        self.codes.len()
    }

    /// 表にある字と、その符号のバイト数（字の昇順。[`CodeWidths`] を作る）
    fn widths(&self) -> Vec<(char, NonZeroU8)> {
        self.codes
            .iter()
            .filter_map(|(character, code)| Some((*character, NonZeroU8::new(code.len)?)))
            .collect()
    }

    /// 表が空か（空なら、書き直す行は今までどおり標準の書き方で書く）
    pub(super) fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// その字を書く符号（表になければ `None` = 標準の符号で書く）
    pub(super) fn code_of(&self, character: char) -> Option<&[u8]> {
        if character < self.lowest? {
            return None;
        }
        let position = self
            .codes
            .binary_search_by_key(&character, |(character, _)| *character)
            .ok()?;
        self.codes.get(position).map(|(_, code)| code.as_bytes())
    }

    /// 2 つ以上の符号で出ていた字なら、[`CodeTable::mixed`] の中の番号（数を数えるときの並び。書き換えた行では
    /// 標準の符号で書き、その数を数える）
    fn mixed_at(&self, character: char) -> Option<usize> {
        self.mixed.binary_search(&character).ok()
    }

    /// `bytes`（読んだときの 1 行）の中で、標準と違う符号で書かれていた「混ざった字」を、字ごとに数える
    /// （`counts` は [`CodeTable::mixed`] と同じ並び）
    fn count_mixed(&self, encoding: TextEncoding, bytes: &[u8], counts: &mut [usize]) {
        let Some(scan) = Scan::of(encoding) else {
            return;
        };
        let codec = legacy_codec(encoding);
        for (unit, suspicious) in Units::new(scan, bytes) {
            let Some(code) = suspicious.then(|| Code::of(unit)).flatten() else {
                continue;
            };
            if let Some(character) = one_char(codec, unit)
                && standard_code(character, encoding) != Some(code)
                && let Some(count) = self.mixed_at(character).and_then(|at| counts.get_mut(at))
            {
                *count += 1;
            }
        }
    }

    /// 表で書き直すと、読んだときのバイト列に戻るか（`written` は使い回す置き場）
    fn writes_back(
        &self,
        encoding: TextEncoding,
        changed: &Changed<'_>,
        written: &mut Vec<u8>,
    ) -> bool {
        written.clear();
        let codec = legacy_codec(encoding);
        super::codec::encode_line_with(codec, changed.line, Some(self), written).is_ok()
            && *written == *changed.bytes
    }
}

/// 本文の全部を 1 度見て、標準の符号でも出ている字を [`Seen::Many`] にする
fn mark_mixed(scan: Scan, encoding: TextEncoding, body: &[u8], seen: &mut HashMap<char, Seen>) {
    let codec = legacy_codec(encoding);
    // 探すのは、表に入る字の標準の符号（読み直して同じ字になるものだけ。同じバイト列をほかの字が使うこともある）
    let mut wanted: HashMap<Code, char> = seen
        .iter()
        .filter(|(_, seen)| matches!(seen, Seen::One(_)))
        .filter_map(|(character, _)| {
            let code = standard_code(*character, encoding)?;
            (one_char(codec, code.as_bytes()) == Some(*character)).then_some((code, *character))
        })
        .collect();
    if wanted.is_empty() {
        return;
    }
    // 先頭のバイトで外せば、ほとんどの単位は表を引かずに済む
    let mut leads = [false; 256];
    for code in wanted.keys() {
        if let Some(&lead) = code.as_bytes().first()
            && let Some(wanted) = leads.get_mut(usize::from(lead))
        {
            *wanted = true;
        }
    }
    for (unit, _) in Units::new(scan, body) {
        let Some(&lead) = unit.first() else {
            continue;
        };
        if leads.get(usize::from(lead)) != Some(&true) {
            continue;
        }
        let Some(character) = Code::of(unit).and_then(|code| wanted.remove(&code)) else {
            continue;
        };
        seen.insert(character, Seen::Many);
        if wanted.is_empty() {
            return;
        }
    }
}

/// 符号の単位が表す字（1 字でなければ `None`）
fn one_char(codec: &'static Encoding, unit: &[u8]) -> Option<char> {
    let read = codec.decode_without_bom_handling_and_without_replacement(unit)?;
    let mut characters = read.chars();
    let character = characters.next()?;
    characters.next().is_none().then_some(character)
}

/// その字を標準の書き方で書いた符号（書けなければ `None`）
fn standard_code(character: char, encoding: TextEncoding) -> Option<Code> {
    Code::of(super::encode_char(character, encoding)?.as_bytes())
}

/// 保存の計画: 読んだときのバイト列のまま書く行（行の番号の昇順）とそのバイト列、ファイルごとの符号の表、
/// 標準の符号に書き換えた字の数。空なら標準の書き方で書く（[`encode`](super::encode) と同じ）。
///
/// `Debug` は手書き: バイト列も字も利用者の文字なので、数だけを出す
/// （`SaveBytes { lines: <3 lines, 300 bytes>, codes: <2>, standardized: 1, .. }`。
/// 空なら `SaveBytes { lines: <none> }`）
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
    /// ファイルごとの符号の表（上の行に入らなかった行で使う）
    codes: CodeTable,
    /// 標準の符号に書き換えた字の数（読んだときは 2 つ以上の符号で出ていた字）
    standardized: usize,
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
                .field("codes", &format_args!("<{}>", plan.codes.len()))
                .field("standardized", &plan.standardized)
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
        let plan = self.plan_for(encoding)?;
        let starts = std::iter::once(0).chain(plan.lines.iter().map(|&(_, end)| end));
        Some(
            plan.lines.iter().zip(starts).map(|(&(index, end), start)| {
                (index, plan.bytes.get(start..end).unwrap_or_default())
            }),
        )
    }

    /// `encoding` で書くときの、ファイルごとの符号の表（上の行に入らなかった行で使う）
    pub(super) fn codes_for(&self, encoding: TextEncoding) -> Option<&CodeTable> {
        Some(&self.plan_for(encoding)?.codes)
    }

    /// 標準の符号に書き換えた字の数（読んだときは 2 つ以上の符号で出ていた字を、書き換えた行で標準の符号で
    /// 書いた数。保存の知らせが使う）。何も書き換えていなければ 0
    #[must_use]
    pub fn standardized(&self) -> usize {
        self.0.as_ref().map_or(0, |plan| plan.standardized)
    }

    /// 読んだときのバイト列のまま書く行の数（ログ）
    #[must_use]
    pub fn kept_lines(&self) -> usize {
        self.0.as_ref().map_or(0, |plan| plan.lines.len())
    }

    /// `encoding` で書くときに使う計画（空か、違う文字コードの計画なら `None`）
    fn plan_for(&self, encoding: TextEncoding) -> Option<&Plan> {
        self.0.as_ref().filter(|plan| plan.encoding == encoding)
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
/// 計画に入れる（ハッシュがぶつかっても、違う字は書かない。確かめられなければ標準の書き方）。
///
/// 当たらなかった行は、符号の表で書く（表にない字は標準の符号）。2 つ以上の符号で出ていた字は表にないので、
/// 標準の符号に書き換えた数を数える（[`SaveBytes::standardized`]）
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
    // 持つ行を使ったか（使わなかった行の、標準と違う符号の字は、標準の符号で書かれる）
    let mut used = vec![false; record.ends.len()];
    // 「混ざった字」ごとに、書き直す行での数（[`CodeTable::mixed`] と同じ並び）
    let mut fresh = vec![0_usize; record.codes.mixed.len()];
    let mut plan = Plan {
        encoding,
        bytes: Vec::new(),
        lines: Vec::new(),
        codes: record.codes.clone(),
        standardized: 0,
    };
    for (index, line) in text.split('\n').enumerate() {
        match record.writing(line, &mut seen) {
            Writing::AsRead(kept, bytes) if reads_as(codec, bytes, line) => {
                if let Some(used) = used.get_mut(kept) {
                    *used = true;
                }
                plan.bytes.extend_from_slice(bytes);
                plan.lines.push((index, plan.bytes.len()));
            }
            // 読んだときも標準の書き方なら、書き換わる字はない
            Writing::Standard => {}
            // 書き換えた行・新しく打った行: 符号の混ざった字は、標準の符号で書かれる
            Writing::AsRead(..) | Writing::Fresh => {
                for character in line.chars() {
                    if let Some(count) = record
                        .codes
                        .mixed_at(character)
                        .and_then(|at| fresh.get_mut(at))
                    {
                        *count += 1;
                    }
                }
            }
        }
    }
    plan.standardized = record.standardized(encoding, &used, &fresh);
    SaveBytes((!plan.lines.is_empty() || !plan.codes.is_empty()).then_some(plan))
}

/// 保存したあとの記録（書いたものが次の「もと」になる）。`written` はいまファイルに書いたバイト列そのまま、
/// `text` は書いたテキスト（LF）、`encoding` は書いた文字コード、`plan` は書くときに渡した計画。標準の書き方だけで
/// 書いたなら（計画が空か、違う文字コードで書いたなら）`None`。
///
/// 書いたバイト列を、読んだときとまったく同じに判じる（符号の表で書いた行は、もう書き直しても変わらないので持つ行から
/// 外れ、符号の表も書いたものに合わせて作り直される）。**呼び手が書いたバイト列を渡す**ので、ここで符号化し直さない
/// （記録のあるファイルの保存で本文を 2 度符号化しない。記録は「ディスクにあるものそのまま」になる）
#[must_use]
pub fn after_save(
    written: &[u8],
    text: &str,
    encoding: TextEncoding,
    plan: &SaveBytes,
) -> Option<OriginalBytes> {
    plan.plan_for(encoding)?;
    OriginalBytes::judge(written, text, encoding)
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

    /// 符号の単位のバイトの数と、書き直すと変わるかもしれない符号か（先頭のバイトで見分ける）
    fn unit(self, lead: u8) -> (usize, bool) {
        match self {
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
        }
    }

    /// 書き直すと変わるかもしれない符号があるか。`bytes` は符号の単位の頭から始まる（ファイルの頭か、行の頭）
    fn finds(self, bytes: &[u8]) -> bool {
        let mut index = 0;
        while let Some(&lead) = bytes.get(index) {
            let (len, suspicious) = self.unit(lead);
            if suspicious {
                return true;
            }
            index += len;
        }
        false
    }
}

/// 符号の単位ごとに歩く（単位と、書き直すと変わるかもしれない符号か）。`bytes` は符号の単位の頭から始まる
struct Units<'a> {
    scan: Scan,
    bytes: &'a [u8],
    index: usize,
}

impl<'a> Units<'a> {
    fn new(scan: Scan, bytes: &'a [u8]) -> Self {
        Self {
            scan,
            bytes,
            index: 0,
        }
    }
}

impl<'a> Iterator for Units<'a> {
    type Item = (&'a [u8], bool);

    fn next(&mut self) -> Option<Self::Item> {
        let &lead = self.bytes.get(self.index)?;
        let (len, suspicious) = self.scan.unit(lead);
        let start = self.index;
        self.index += len;
        // 終わりで単位が切れていれば、残りだけ（読めたバイト列なら起きない）
        let unit = self
            .bytes
            .get(start..self.index)
            .or_else(|| self.bytes.get(start..))
            .unwrap_or_default();
        Some((unit, suspicious))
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

    /// 2 つの符号で出ている字は表に入らないので、変わる行をバイト列で持つ。同じ字の並びの行は、標準の書き方の
    /// ものも出てきた順に並べる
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
        assert_eq!(
            original.counts(),
            KeptCounts {
                lines: 2,
                bytes: 4,
                codes: 0
            }
        );
        assert_eq!(original.0.codes.code_of('≒'), None);
        assert!(original.0.codes.mixed_at('≒').is_some());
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

    /// `Debug` は数だけ（バイト列も、表の字も、行のハッシュも出さない）
    #[test]
    fn debug_shows_only_counts() {
        // 「≒」は 2 つの符号（8790・81E0）で出るので表に入らず、1 行目をバイト列で持つ。
        // 「髙」（EEE0）は 1 つの符号だけなので表に入る
        let body = [
            &[0x87, 0x90][..],
            b"\n",
            &[0x81, 0xE0],
            b"\n",
            &[0xEE, 0xE0],
            b"\n",
        ]
        .concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.unwrap();
        let shown = format!("{original:?}");
        assert_eq!(
            shown,
            "OriginalBytes { encoding: ShiftJis, lines: <1 lines, 2 bytes>, codes: <1>, .. }"
        );
        for (hash, _) in &original.0.lines {
            assert!(!shown.contains(&hash.to_string()), "{shown}");
        }
        let plan = for_save(&file.text, TextEncoding::ShiftJis, Some(&original));
        assert_eq!(
            format!("{plan:?}"),
            "SaveBytes { lines: <1 lines, 2 bytes>, codes: <1>, standardized: 0, .. }"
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

    /// 外字（F040 から）のある Shift_JIS のファイルは、記録がなければ保存できない（標準の書き方では書けない）。
    /// 外字は符号の表に入るので、持つ行はなくなり、**外字の行を書き換えても**その符号で書ける。ファイルにない
    /// 外字は表にないので、今までどおり書けない（9 章）
    #[test]
    fn lines_with_user_defined_characters_can_be_saved_even_when_edited() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        let body = [&b"name "[..], &[0xF0, 0x40], b"\nmemo\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(file.text, "name \u{E000}\nmemo\n");
        // 表で書き直せば元どおりなので、バイト列で持つ行はない
        assert_eq!(
            original.map(OriginalBytes::counts),
            Some(KeptCounts {
                lines: 0,
                bytes: 0,
                codes: 1
            })
        );
        assert!(matches!(
            save(&file.text, TextEncoding::ShiftJis, None, &lf),
            Err(EncodeError::Unrepresentable {
                character: '\u{E000}',
                offset: 5,
                ..
            })
        ));
        for (edited, written) in [
            (
                "name \u{E000}\nmemo 2\n",
                [&b"name "[..], &[0xF0, 0x40], b"\nmemo 2\n"].concat(),
            ),
            (
                "memo\nnames \u{E000}\n",
                [&b"memo\nnames "[..], &[0xF0, 0x40], b"\n"].concat(),
            ),
        ] {
            assert_eq!(
                save(edited, TextEncoding::ShiftJis, original, &lf),
                Ok(written),
                "{edited}"
            );
        }
        assert!(matches!(
            save("name \u{E001}\n", TextEncoding::ShiftJis, original, &lf),
            Err(EncodeError::Unrepresentable {
                character: '\u{E001}',
                offset: 5,
                ..
            })
        ));
    }

    /// 符号の表で書き直せる行は、バイト列で持たない（記録が小さくなる = この段の値打ち）。2 つの符号で出ている字の
    /// ある行は、表で書けないので持つ
    #[test]
    fn the_code_table_takes_over_the_lines_it_can_write_back() {
        // 「髙」（EEE0）・「﨑」（ED95）が、どの行でも 1 つの符号でしか出ていないファイル
        let one_code = [
            &b"01"[..],
            &[0xEE, 0xE0],
            b"\n02",
            &[0xED, 0x95],
            b"\n03",
            &[0xEE, 0xE0],
            b"\n",
        ]
        .concat();
        let file = decode_as(one_code.as_slice(), TextEncoding::ShiftJis).unwrap();
        assert_eq!(file.text, "01髙\n02﨑\n03髙\n");
        assert_eq!(
            file.original_bytes.as_ref().map(OriginalBytes::counts),
            Some(KeptCounts {
                lines: 0,
                bytes: 0,
                codes: 2
            })
        );
        // 「髙」を標準の符号（FBFC）でも書いた行を足すと、「髙」は表に入らず、その 2 行をバイト列で持つ
        let two_codes = [one_code.as_slice(), b"04", &[0xFB, 0xFC], b"\n"].concat();
        let file = decode_as(two_codes.as_slice(), TextEncoding::ShiftJis).unwrap();
        assert_eq!(
            file.original_bytes.as_ref().map(OriginalBytes::counts),
            Some(KeptCounts {
                lines: 2,
                bytes: 8,
                codes: 1
            })
        );
        // どちらのファイルも、何も変えずに保存すると読んだときのバイト列
        for body in [one_code, two_codes] {
            let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
            let written = save(
                &file.text,
                TextEncoding::ShiftJis,
                file.original_bytes.as_ref(),
                &SaveLineEndings::Uniform(LineEnding::Lf),
            );
            assert_eq!(written, Ok(body));
        }
    }

    /// 表にある字は、**書き換えた行でも新しく打った字でも**その符号で書く（「ファイルの流儀に合わせる」）。
    /// 2 つの符号で出ていた字だけは、書き換えた行で標準の符号に書き換え、その数を数える（保存の知らせが使う）
    #[test]
    fn the_code_table_writes_its_codes_in_edited_lines_too() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        // 「髙」は EEE0 だけ（表に入る）。「≒」は 8790 と標準の 81E0 の両方（表に入らない）
        let body = [
            &[0xEE, 0xE0][..],
            b"\n",
            &[0x87, 0x90],
            b"\n",
            &[0x81, 0xE0],
            b"\n",
        ]
        .concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(file.text, "髙\n≒\n≒\n");
        // 髙の行を書き換え、新しく髙を打った行も足した → どちらも EEE0。書き換えた字はない
        let edited = "髙 2\n≒\n≒\n髙\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        assert_eq!(plan.standardized(), 0);
        assert_eq!(
            encode_with(edited, TextEncoding::ShiftJis, &lf, &plan)
                .map(std::borrow::Cow::into_owned),
            Ok([
                &[0xEE, 0xE0][..],
                b" 2\n",
                &[0x87, 0x90],
                b"\n",
                &[0x81, 0xE0],
                b"\n",
                &[0xEE, 0xE0],
                b"\n"
            ]
            .concat())
        );
        // 8790 で書かれていた ≒ の行を書き換えると、その行は標準の符号（81E0）になり、1 字を数える
        let edited = "髙\n≒ 3\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        assert_eq!(plan.standardized(), 1);
        assert_eq!(
            encode_with(edited, TextEncoding::ShiftJis, &lf, &plan)
                .map(std::borrow::Cow::into_owned),
            Ok([&[0xEE, 0xE0][..], b"\n", &[0x81, 0xE0], b" 3\n"].concat())
        );
        // 同じ字の並びの行が残っていれば、8790 はその行に移るだけ（符号の数は変わらないので数えない。8 章）
        let edited = "髙\n≒ 3\n≒\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        assert_eq!(plan.standardized(), 0);
        assert_eq!(
            encode_with(edited, TextEncoding::ShiftJis, &lf, &plan)
                .map(std::borrow::Cow::into_owned),
            Ok([
                &[0xEE, 0xE0][..],
                b"\n",
                &[0x81, 0xE0],
                b" 3\n",
                &[0x87, 0x90],
                b"\n"
            ]
            .concat())
        );
    }

    /// 何も変えずに保存したら、標準の符号に書き換えた字は 0（バイト列が 1 バイトも変わらないのに知らせては
    /// いけない）。読んだときから標準の符号だった字は、持つ行の表になくても数えない
    #[test]
    fn saving_without_changes_standardizes_nothing() {
        // 1 行目は「≒髙」（8790・EEE0）、2 行目は標準の符号の「≒」（81E0）。「≒」は 2 つの符号で出ている
        let body = [
            &[0x87, 0x90][..],
            &[0xEE, 0xE0],
            b"\n",
            &[0x81, 0xE0],
            b"\n",
        ]
        .concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(file.text, "≒髙\n≒\n");
        let plan = for_save(&file.text, TextEncoding::ShiftJis, original);
        assert_eq!(plan.standardized(), 0);
        assert_eq!(plan.kept_lines(), 1);
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        assert_eq!(
            save(&file.text, TextEncoding::ShiftJis, original, &lf),
            Ok(body)
        );
        // 「≒髙」の行を書き換えると、その行の「≒」は標準の符号（81E0）になり、1 字を数える
        let edited = "≒髙 2\n≒\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        assert_eq!(plan.standardized(), 1);
        assert_eq!(plan.kept_lines(), 0);
        assert_eq!(
            save(edited, TextEncoding::ShiftJis, original, &lf),
            Ok([
                &[0x81, 0xE0][..],
                &[0xEE, 0xE0],
                b" 2\n",
                &[0x81, 0xE0],
                b"\n"
            ]
            .concat())
        );
    }

    /// EUC-JP の補助漢字（3 バイト）も表に入るので、その行を書き換えても 3 バイトのまま書ける
    /// （標準の書き方では、書けないか 2 バイトに縮む）
    #[test]
    fn supplementary_kanji_keep_their_three_bytes_in_edited_lines() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        // 8FB0A9 は標準の書き方では F9AD（2 バイト）に縮む字、8FB0A1 は標準の書き方では書けない字
        let body = [&[0x8F, 0xB0, 0xA9][..], &[0x8F, 0xB0, 0xA1], b"\n"].concat();
        let file = decode_as(body.as_slice(), TextEncoding::EucJp).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(
            original.map(OriginalBytes::counts),
            Some(KeptCounts {
                lines: 0,
                bytes: 0,
                codes: 2
            })
        );
        let edited = format!("a{}", file.text.as_str());
        assert_eq!(
            save(&edited, TextEncoding::EucJp, original, &lf),
            Ok([
                b"a".as_slice(),
                &[0x8F, 0xB0, 0xA9],
                &[0x8F, 0xB0, 0xA1],
                b"\n"
            ]
            .concat())
        );
        // 記録がなければ、書けない字で止まる
        assert!(save(&edited, TextEncoding::EucJp, None, &lf).is_err());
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
        // 計画は Shift_JIS のもの。ほかの文字コードで書いたなら、書いたバイト列を見る前に「記録なし」と分かる
        assert_eq!(
            after_save(&[], &file.text, TextEncoding::EucJp, &plan),
            None
        );
        let written = encode_with(&file.text, TextEncoding::ShiftJis, &lf, &plan).unwrap();
        assert_eq!(
            after_save(&written, &file.text, TextEncoding::ShiftJis, &plan).as_ref(),
            original
        );
    }

    /// 保存したあとの記録は、**書いたものを読み直して作った記録**と同じ: 符号の表で書けるようになった行は持たず、
    /// 1 つの符号だけになった字は表に入る。標準の書き方だけで書いたなら記録はない
    #[test]
    fn the_record_after_saving_is_the_record_of_the_written_bytes() {
        let lf = SaveLineEndings::Uniform(LineEnding::Lf);
        // 「≒」は 2 つの符号（8790・81E0）、「髙」は 1 つの符号（EEE0）
        let body = [
            &[0x87, 0x90][..],
            b"\n",
            &[0x81, 0xE0],
            b"\n",
            &[0xEE, 0xE0],
            b"\n",
        ]
        .concat();
        let file = decode_as(body.as_slice(), TextEncoding::ShiftJis).unwrap();
        let original = file.original_bytes.as_ref();
        assert_eq!(file.text, "≒\n≒\n髙\n");
        assert_eq!(
            original.map(OriginalBytes::counts),
            Some(KeptCounts {
                lines: 1,
                bytes: 2,
                codes: 1
            })
        );
        // 標準の符号で書かれていた 2 行目を消した: 「≒」は 8790 だけになるので表に入り、持つ行はなくなる
        let edited = "≒\n髙\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        let written = encode_with(edited, TextEncoding::ShiftJis, &lf, &plan)
            .map(std::borrow::Cow::into_owned);
        assert_eq!(
            written,
            Ok([&[0x87, 0x90][..], b"\n", &[0xEE, 0xE0], b"\n"].concat())
        );
        let written = written.unwrap();
        let after = after_save(&written, edited, TextEncoding::ShiftJis, &plan);
        assert_eq!(
            after.as_ref().map(OriginalBytes::counts),
            Some(KeptCounts {
                lines: 0,
                bytes: 0,
                codes: 2
            })
        );
        let read = decode_as(written.as_slice(), TextEncoding::ShiftJis).unwrap();
        assert_eq!(after, read.original_bytes);
        // 変わる符号の字を全部書き換えた: 計画は符号の表だけになり、書いたものに記録はない
        let edited = "= \nabc\n";
        let plan = for_save(edited, TextEncoding::ShiftJis, original);
        let written = encode_with(edited, TextEncoding::ShiftJis, &lf, &plan)
            .map(std::borrow::Cow::into_owned);
        assert_eq!(written, Ok(b"= \nabc\n".to_vec()));
        assert_eq!(
            after_save(&written.unwrap(), edited, TextEncoding::ShiftJis, &plan),
            None
        );
    }

    /// 作り話のファイルをバイト列から作って確かめる性質（今ある往復のテストはテキストから作るので、標準でない符号を
    /// 通らない）
    mod properties {
        use std::collections::{BTreeMap, BTreeSet};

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
                let written = written.into_owned();
                let read = decode_as(written.as_slice(), encoding).unwrap();
                prop_assert_eq!(after_save(&written, &text, encoding, &plan), read.original_bytes);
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

            /// 符号の表に入るのは、本文で **1 つの符号でしか出ていない字**だけ（本文の単位を字ごとに数え直して
            /// 確かめる）。2 つ以上の符号で出ていた字は表になく、「混ざった字」になる
            #[test]
            fn the_table_holds_only_the_characters_written_in_a_single_code(
                (encoding, bytes) in any_file(),
            ) {
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let Some(original) = file.original_bytes else {
                    return Ok(());
                };
                // 本文に出てきた符号を、字ごとに数え直す
                let codec = legacy_codec(encoding);
                let scan = Scan::of(encoding).unwrap();
                let mut all: BTreeMap<char, BTreeSet<Vec<u8>>> = BTreeMap::new();
                // この `Units` は符号の単位ごとに歩くもの（テストの材料の `Units` と名前が同じ）
                for (unit, _) in super::super::Units::new(scan, &bytes) {
                    if let Some(character) = one_char(codec, unit) {
                        all.entry(character).or_default().insert(unit.to_vec());
                    }
                }
                let codes = &original.0.codes;
                for (character, code) in &codes.codes {
                    let found = all.get(character).map(BTreeSet::len);
                    prop_assert_eq!(found, Some(1), "{:?} の符号が 1 つだけでない", character);
                    prop_assert_eq!(
                        all.get(character).and_then(BTreeSet::first).map(Vec::as_slice),
                        Some(code.as_bytes())
                    );
                    prop_assert_ne!(standard_code(*character, encoding), Some(*code));
                }
                for character in &codes.mixed {
                    let found = all.get(character).map_or(0, BTreeSet::len);
                    prop_assert!(found > 1, "{character:?} の符号が 2 つ以上でない");
                }
                // 標準と違う符号で出た字は、どれも表か「混ざった字」のどちらかにいる
                for (character, units) in &all {
                    let standard = standard_code(*character, encoding);
                    if units.iter().all(|unit| Code::of(unit) == standard) {
                        continue;
                    }
                    prop_assert!(
                        codes.code_of(*character).is_some()
                            || codes.mixed_at(*character).is_some(),
                        "{character:?} が表にも混ざった字にもない"
                    );
                }
            }

            /// 持つ行は、符号の表で書き直しても元どおりにならない行だけ（表で書ける行は持たない）。表だけの記録なら
            /// 「混ざった字」はなく、何も変えずに保存すれば、標準の符号に書き換えた字は 0
            #[test]
            fn the_record_keeps_only_the_lines_the_table_cannot_write_back(
                (encoding, bytes) in any_file(),
            ) {
                let file = decode_as(bytes.as_slice(), encoding).unwrap();
                let text = file.text.as_str();
                let plan = for_save(text, encoding, file.original_bytes.as_ref());
                prop_assert_eq!(plan.standardized(), 0);
                let Some(original) = &file.original_bytes else {
                    return Ok(());
                };
                let codes = &original.0.codes;
                if original.counts().lines == 0 {
                    prop_assert!(codes.mixed.is_empty());
                }
                let mut written = Vec::new();
                for (index, kept) in plan.lines_for(encoding).into_iter().flatten() {
                    let line = text.split('\n').nth(index).unwrap();
                    let changed = Changed { index, bytes: kept, line };
                    prop_assert!(
                        !codes.writes_back(encoding, &changed, &mut written),
                        "line {} は表で書ける",
                        index
                    );
                }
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
