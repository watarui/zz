//! 変更箇所の印: 行番号の左の帯に出す、足した・変えた・消した行の印。
//!
//! 今のテキストを、比べる相手（HEAD にあれば HEAD の中身、なければ保存済みのファイル）と行で比べ、変更のまとまり
//! 1 つに印を 1 つ付ける（[`marks`]）。足した行と消した行が同じ所にあれば、新しい側の行を全部「変えた」にする
//! （行ごとの対は作らない）。本文も比べる相手も、改行を LF にそろえた UTF-8 で比べるので、改行コードだけ・文字コード
//! だけの変更は印にならない。最後の改行の有無だけが違うときは、最後の行が「変えた」になる（差分のタブと同じ見え方）。
//! まとまりは比べる相手の側の行も持ち（[`ChangeHunk`]）、その変更を相手の中身に戻す置き換えを作れる（[`restoration`]）。
//!
//! 計算は大きさに比例するので、Shell が裏で呼ぶ（行の差分はどんな大きさでも最後まで比べる。打ち切らない）。
//! 頼むのは状態機械（[`ChangeMarks`]。sans-IO）で、打つたびに世代を上げて [`COMPUTE_DELAY`] 待ってから計算するよう
//! 頼み、世代の違う結果は捨てる（[`crate::app::find`] の数えと同じ形）。比べる相手を読む頼みには番号（ticket）を
//! 付け、古い番号の読みは捨てる。
//!
//! - 状態機械は本文も比べる相手も持たない。Event に載るのは長さと種類だけ（本文を読むのは [`marks`] だけで、
//!   Shell が裏で呼ぶ）。比べる相手の写しは Shell が持ち、持つのは状態が「読めた」の間だけ
//! - マークの一覧も持たない。出したマークは Shell の本文の画面が持ち、計算し直すまで、計算したときの行のまま描く
//!   （編集に追従させない）
//! - 今の本文か比べる相手が [`MAX_MARKED_BYTES`] を超えたら出さない（大きさは開いたときでなく、今の長さで見る）
//! - git の情報は Event に入れない（パスと文字列を持つ）。HEAD の中身が変わったかだけを、ハッシュ（[`HeadStamp`]）で見る

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::time::Duration;

use crate::git::{Commit, GitInfo, Head};
use crate::layout::view::RowDraw;
use crate::text::TextSource;
use crate::transform::line_diff::{self, LineChange};

/// 打ってから計算を始めるまで待つ時間（打ち続けている間は計算しない）
pub const COMPUTE_DELAY: Duration = Duration::from_millis(300);

/// 印を出す本文と比べる相手の大きさの上限（バイト。改行を LF にそろえた UTF-8 で数える）。どちらかが超えたら出さない。
///
/// 計算は裏のスレッドで行い、時間は大きさにほぼ比例する。比べる相手の写しは、Shell が印を出している間持ち続けるので、
/// 上限を上げるとタブごとのメモリーが増える
pub const MAX_MARKED_BYTES: usize = 16 * 1024 * 1024;

/// 変更のまとまり 1 つの印。行は今のテキストの行（0 始まり。最後の改行の後ろは行にしない: `line_diff` と同じ数え方）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeMark {
    /// 足した行（空でない）
    Added(Range<usize>),
    /// 変えた行（空でない）。消した行と足した行が同じ所にあるまとまりの、新しい側の行の全部
    Modified(Range<usize>),
    /// 消した所。`before` の行の上の境目（`0..=行数`。行数ならファイルの終わり）
    Removed { before: usize },
}

impl ChangeMark {
    /// 今のテキスト（`text`）の中のバイトの範囲。Shell は、押した所やカーソルの行のマークを探す関数
    /// （[`MarkPress::on_row`]・[`MarkTarget::find`]）と、変更を戻す置き換え（[`restoration`]）に、これを渡す。
    ///
    /// 足した・変えた行は、最初の行の頭から、続く行の頭まで（最後の行なら終わりまで。改行で終わらない最後の行も
    /// 空にならない）。消した所は空の範囲で、`before` の行の頭（ファイルの終わりなら終わり）。行の頭の空の範囲は
    /// その行の上の境目、ほかの空の範囲（改行で終わらないテキストの終わり）は最後の行の下の境目を指す
    #[must_use]
    pub fn bytes(&self, text: &impl TextSource) -> Range<usize> {
        // `TextSource` の行は最後の改行の後ろの空の行も数える（行数は 1 以上）。それより後ろはテキストの終わり
        let at = |line: usize| {
            if line < text.line_count() {
                text.line_start(line)
            } else {
                text.len()
            }
        };
        match self {
            Self::Added(lines) | Self::Modified(lines) => at(lines.start)..at(lines.end),
            Self::Removed { before } => {
                let at = at(*before);
                at..at
            }
        }
    }

    /// 今のテキスト `text` での、このマークの始まりの行（`change_start(text, &self.bytes(text))` と同じ）。
    ///
    /// 足した・変えた行のマークで、最初の行がテキストの最後の行より前なら（ほとんどのマーク）、範囲は空でないので、
    /// 始まりの行は最初の行そのもの。行の頭を求めずに、行の数だけで決める。そのほか（消した所・最初の行がテキストの
    /// 最後の行かその後ろ）は、バイトの範囲にして決める
    #[must_use]
    pub fn start_line(&self, text: &impl TextSource) -> Option<usize> {
        if let Self::Added(lines) | Self::Modified(lines) = self
            && lines.start < lines.end
            && lines.start + 1 < text.line_count()
        {
            // 行の頭は行ごとに増えるので、範囲の頭（最初の行の頭）は終わり（次の行の頭かテキストの終わり）より前
            return Some(lines.start);
        }
        change_start(text, &self.bytes(text))
    }
}

/// 変更のまとまり 1 つ: 帯の印と、比べる相手の側の行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeHunk {
    pub mark: ChangeMark,
    /// 比べる相手の行（0 始まり。足しただけなら空で、入る所）。行の数え方は [`ChangeMark`] と同じ
    pub base: Range<usize>,
}

/// [`marks`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marked {
    /// 位置の昇順。変更のまとまり 1 つに 1 つで、まとまりどうしの間には変わっていない行が 1 行以上ある。
    /// 比べる相手の行も昇順で重ならない。足しただけのまとまりは相手の行が空で、消した・変えたまとまりは空でない
    pub hunks: Vec<ChangeHunk>,
}

/// 比べる相手 `old` から今のテキスト `new` への変更箇所の印（と、それぞれの相手の行）。
/// 行の差分はどんな大きさでも最後まで比べるので、打ち切らない（行の中の印は使わない）。同じテキストなら印はない
#[must_use]
pub fn marks(old: &str, new: &str) -> Marked {
    if old == new {
        return Marked { hunks: Vec::new() };
    }
    let diff = line_diff::lines(old, new);
    let mut folding = Folding::default();
    for change in &diff.changes {
        match change {
            LineChange::Same { old, new, .. } => {
                folding.close();
                folding.next = *new;
                folding.base_next = *old;
            }
            LineChange::Removed { old, .. } => {
                folding.open().removed += 1;
                folding.base_next = *old;
            }
            LineChange::Added { new, .. } => {
                folding.open().added += 1;
                folding.next = *new;
            }
        }
    }
    folding.close();
    Marked {
        hunks: folding.hunks,
    }
}

/// 1 か所の置き換え: 今のテキストのバイトの範囲 `range` を `text` にする
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restoration {
    pub range: Range<usize>,
    pub text: String,
}

/// 今のテキスト `text` の `region`（帯の印の今の範囲）を、比べる相手 `base` の行 `lines`（[`ChangeHunk::base`]）に
/// 戻す置き換え。
///
/// - 範囲は行に広げる（印が古い間に、行の途中へずれた範囲のため）: 空でなければ、頭をその行の頭へ、終わりが行の頭でも
///   テキストの終わりでもなければ次の行の頭（なければ終わり）へ。空なら、行の頭でもテキストの終わりでもなければ、
///   その行の頭へ
/// - 入れるのは相手の行を、行の終わりの改行ごと（相手が改行で終わらなければ、最後の行は改行なし）
/// - 端を直す（行がつながったり、改行が余ったりしないように）: 入れるものがあって、範囲の前が改行で終わらなければ、
///   頭に改行を足す（改行で終わらないテキストの終わりへ、消した行を戻す）。入れるものが改行で終わらず、範囲の後ろが
///   あれば、尻に改行を足す（印が古いときの守り）。入れるものがなく、範囲の後ろがなく、範囲の前が改行で終わり、相手が
///   改行で終わらなければ、範囲の頭を 1 バイト前へ（どちらも改行で終わらないテキストの終わりに足した行を、前の行の
///   改行ごと消す）
///
/// 計算したばかりの印（[`marks`] の [`ChangeMark::bytes`]）なら、まとまりを後ろから順に当てると `base` になる
#[must_use]
pub fn restoration(
    base: &str,
    lines: &Range<usize>,
    text: &impl TextSource,
    region: &Range<usize>,
) -> Restoration {
    let mut range = whole_lines(text, region);
    let start = base_line_start(base, lines.start);
    let end = base_line_start(base, lines.end).max(start);
    let mut restored = base.get(start..end).unwrap_or_default().to_string();
    let at_line_start = |at: usize| text.line_start(text.line_of(at)) == at;
    let after_newline = range.start > 0 && at_line_start(range.start);
    let has_tail = range.end < text.len();
    if !restored.is_empty() {
        if range.start > 0 && !after_newline {
            restored.insert(0, '\n');
        }
        if has_tail && !restored.ends_with('\n') {
            restored.push('\n');
        }
    } else if !has_tail && after_newline && !base.ends_with('\n') {
        range.start -= 1;
    }
    Restoration {
        range,
        text: restored,
    }
}

/// `region` を行に広げる（[`restoration`] のきまり。テキストの外は終わりまでに縮める）
fn whole_lines(text: &impl TextSource, region: &Range<usize>) -> Range<usize> {
    let len = text.len();
    let start = region.start.min(len);
    let end = region.end.clamp(start, len);
    let line_head = |at: usize| text.line_start(text.line_of(at));
    if start == end {
        let at = if start == len {
            start
        } else {
            line_head(start)
        };
        return at..at;
    }
    let end = if end == len || line_head(end) == end {
        end
    } else {
        let next = text.line_of(end) + 1;
        if next < text.line_count() {
            text.line_start(next)
        } else {
            len
        }
    };
    line_head(start)..end
}

/// `base` の `line` 行目（0 始まり）の頭のバイト。行がなければ終わり（[`ChangeMark::bytes`] と同じきまり）
fn base_line_start(base: &str, line: usize) -> usize {
    match line.checked_sub(1) {
        None => 0,
        Some(before) => base
            .match_indices('\n')
            .nth(before)
            .map_or(base.len(), |(at, _)| at + 1),
    }
}

/// 帯の印（今のテキストでのバイトの範囲。空の範囲は消した所の境目）の、始まりの行（0 始まり・昇順・重複なし）。
/// `]c` `[c` とパレットの「次の変更」「前の変更」の行き先。
///
/// 範囲は、出しているマークの行を今のテキストに当てたもの（[`ChangeMark::bytes`]。計算し直す前の、古いマークも
/// 含む）。足した・変えた印は最初の行、消した所の印は境目のすぐ下の行（ファイルの終わりの境目は、Vim が数える
/// 最後の行）で、差分モードの Neovim の行き先と同じ。テキストの外にかかる範囲は捨てる
#[must_use]
pub fn change_starts(text: &impl TextSource, ranges: &[Range<usize>]) -> Vec<usize> {
    let mut starts: Vec<usize> = ranges
        .iter()
        .filter_map(|range| change_start(text, range))
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// マーク（計算したときの行のまま。今のテキスト `text` に当てる）の始まりの行（0 始まり・昇順・重複なし）。
/// マークを [`ChangeMark::bytes`] で今のバイトの範囲にしてから [`change_starts`] に渡したものと同じ。
///
/// マークが多くても軽くするため、行の頭を求めずに決まるマーク（[`ChangeMark::start_line`]）は、行の番号だけで
/// 決める（テキストが変わるたびに、キーを渡す前に呼ぶ）
#[must_use]
pub fn mark_starts<'a>(
    text: &impl TextSource,
    marks: impl IntoIterator<Item = &'a ChangeMark>,
) -> Vec<usize> {
    let mut starts: Vec<usize> = marks
        .into_iter()
        .filter_map(|mark| mark.start_line(text))
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// ガターの変更箇所のマーク 1 つ（[`change_starts`] と同じ範囲）の始まりの行（0 始まり）。テキストの外にかかる範囲は `None`
#[must_use]
pub fn change_start(text: &impl TextSource, range: &Range<usize>) -> Option<usize> {
    if range.start.max(range.end) > text.len() {
        return None;
    }
    Some(if range.is_empty() {
        boundary(text, range.start).min(last_line(text))
    } else {
        text.line_of(range.start)
    })
}

/// 帯の印を押した所が、行の上半分か下半分か（行の印には関わらない。境目の印は、行の上と下のどちらの境目かで決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHalf {
    Upper,
    Lower,
}

/// `line` の行（0 始まり）の帯を押したときに当たる印（`ranges` の番号）。`ranges` は [`change_starts`] と同じ帯の印。
///
/// 行の印（足した・変えた）でその行を含むものが先。なければ、押した半分の側の境目にある消した所の印（上半分なら
/// その行の上の境目、下半分ならその行の下の境目）。テキストの外にかかる範囲は当たらない
#[must_use]
pub fn mark_at_row(
    text: &impl TextSource,
    ranges: &[Range<usize>],
    line: usize,
    half: RowHalf,
) -> Option<usize> {
    let inside = |range: &Range<usize>| range.start.max(range.end) <= text.len();
    let lines = ranges.iter().position(|range| {
        inside(range) && !range.is_empty() && marked_lines(text, range).contains(&line)
    });
    lines.or_else(|| {
        let edge = match half {
            RowHalf::Upper => line,
            RowHalf::Lower => line + 1,
        };
        ranges.iter().position(|range| {
            inside(range) && range.is_empty() && boundary(text, range.start) == edge
        })
    })
}

/// カーソルが `line` の行（0 始まり）にあるときの印（`ranges` の番号）。`ranges` は [`change_starts`] と同じ帯の印。
///
/// 行の印（足した・変えた）でその行を含むものが先。なければ、消した所の印で、行き先の行（[`change_starts`] と同じ。
/// 境目のすぐ下の行、ファイルの終わりの境目は Vim が数える最後の行）がその行のもの。`]c` で着いた行では当たる。
/// テキストの外にかかる範囲は当たらない
#[must_use]
pub fn mark_on_line(text: &impl TextSource, ranges: &[Range<usize>], line: usize) -> Option<usize> {
    let inside = |range: &Range<usize>| range.start.max(range.end) <= text.len();
    let lines = ranges.iter().position(|range| {
        inside(range) && !range.is_empty() && marked_lines(text, range).contains(&line)
    });
    lines.or_else(|| {
        let last = last_line(text);
        ranges.iter().position(|range| {
            inside(range) && range.is_empty() && boundary(text, range.start).min(last) == line
        })
    })
}

/// 帯の印（今のテキストでの範囲）を押したときに、差分のタブで置く今のテキストの行（1 始まり。差分の一覧の
/// [`crate::app::diff::Anchor::New`] の番号）。足した・変えた印は最初の行、消した所の印は境目のすぐ下の行（ファイルの
/// 終わりの境目は最後の行の次の番号で、一覧は最後の行に置く）
#[must_use]
pub fn anchor_line(text: &impl TextSource, range: &Range<usize>) -> usize {
    let line = if range.is_empty() {
        boundary(text, range.start)
    } else {
        text.line_of(range.start)
    };
    line + 1
}

/// 帯の印を押した所: 押した行（0 始まり）と半分、比べる相手、差分のタブでカーソルを置く行（今のテキストの行。
/// 1 始まり。[`anchor_line`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkPress {
    pub row: usize,
    pub half: RowHalf,
    pub source: BaseSource,
    pub line: usize,
}

impl MarkPress {
    /// 帯の `row` 行目（0 始まり）の `half` を押したときに当たる印（[`mark_at_row`]。当たらなければ `None`）。
    /// `ranges` は帯の印、`source` は印の比べる相手
    #[must_use]
    pub fn on_row(
        text: &impl TextSource,
        ranges: &[Range<usize>],
        row: usize,
        half: RowHalf,
        source: BaseSource,
    ) -> Option<Self> {
        let range = ranges.get(mark_at_row(text, ranges, row, half)?)?;
        Some(Self {
            row,
            half,
            source,
            line: anchor_line(text, range),
        })
    }
}

/// 戻す印の選び方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkTarget {
    /// カーソルのある行（0 始まり）の印（パレットから。[`mark_on_line`]）
    CursorLine(usize),
    /// 帯の印を押した行（0 始まり）と半分（印の右クリックのメニューから。[`mark_at_row`]）
    Pressed { row: usize, half: RowHalf },
}

impl MarkTarget {
    /// 帯の印 `ranges` のうち、この選び方で当たる印の番号（当たらなければ `None`）
    #[must_use]
    pub fn find(self, text: &impl TextSource, ranges: &[Range<usize>]) -> Option<usize> {
        match self {
            Self::CursorLine(line) => mark_on_line(text, ranges, line),
            Self::Pressed { row, half } => mark_at_row(text, ranges, row, half),
        }
    }
}

/// 本文の画面（`TextPane`）の帯を押した高さ `y`（本文の上端からの px）の、行（0 始まり）と、その行の上半分か下半分か。
/// `rows` は描いた画面の行（上から）、`line_height` は画面の行の高さ。折り返した行は、描いた画面の行をまとめた高さを
/// 半分に分ける（押した所はテキストの行で決める）。描いた画面の行の外なら `None`
#[must_use]
pub fn pressed_row(rows: &[RowDraw], line_height: f32, y: f32) -> Option<(usize, RowHalf)> {
    let line = rows
        .iter()
        .find(|row| row.y <= y && y < row.y + line_height)?
        .line;
    let mut same = rows.iter().filter(|row| row.line == line);
    let first = same.next()?;
    let last = same.next_back().unwrap_or(first);
    let middle = (first.y + last.y + line_height) / 2.0;
    let half = if y < middle {
        RowHalf::Upper
    } else {
        RowHalf::Lower
    };
    Some((line, half))
}

/// 行の印（空でない範囲）が描かれる行（0 始まり）。最後は終わりの行で、終わりが行の頭なら 1 つ前（終わりの改行の
/// 後ろの行には描かない）
fn marked_lines(text: &impl TextSource, range: &Range<usize>) -> std::ops::RangeInclusive<usize> {
    let first = text.line_of(range.start);
    let end = text.line_of(range.end);
    let last = if end > first && text.line_start(end) == range.end {
        end - 1
    } else {
        end
    };
    first..=last
}

/// 空の範囲（位置 `at`）の印が描かれる境目の番号: 行の頭ならその行の上（= その行の番号）、ほか（改行で終わらない
/// テキストの終わり）はその行の下（= 次の行の番号）。[`ChangeMark::bytes`] の空の範囲と同じ決まり
fn boundary(text: &impl TextSource, at: usize) -> usize {
    let line = text.line_of(at);
    if text.line_start(line) == at {
        line
    } else {
        line + 1
    }
}

/// Vim が数える最後の行（0 始まり）。`TextSource` は改行で終わるテキストの後ろの空の行も数えるが、Vim は数えない
fn last_line(text: &impl TextSource) -> usize {
    let last = text.line_count().saturating_sub(1);
    if last > 0 && text.line_start(last) == text.len() {
        last - 1
    } else {
        last
    }
}

/// 変更のまとまり（変わっていない行で切れる、続けて変わった行）を数えている途中
#[derive(Default)]
struct Folding {
    hunks: Vec<ChangeHunk>,
    /// 新しい側の次の行（0 始まり。`line_diff` の行番号は 1 始まりなので、読んだ行の番号がそのまま次の行になる）
    next: usize,
    /// 比べる相手の側の次の行（同じく、読んだ行の番号がそのまま次の行になる）
    base_next: usize,
    /// 数えているまとまり
    hunk: Option<Hunk>,
}

/// 変更のまとまり 1 つ
struct Hunk {
    /// まとまりの頭の、新しい側の行
    start: usize,
    /// まとまりの頭の、比べる相手の側の行
    base_start: usize,
    removed: usize,
    added: usize,
}

impl Folding {
    /// 数えているまとまり（なければ、どちらの側も次の行から始める）
    fn open(&mut self) -> &mut Hunk {
        let (start, base_start) = (self.next, self.base_next);
        self.hunk.get_or_insert(Hunk {
            start,
            base_start,
            removed: 0,
            added: 0,
        })
    }

    /// まとまりを閉じて印にする: 消しただけなら境目、足しただけなら足した行、両方なら新しい側の行を全部「変えた」。
    /// 相手の側は消した行
    fn close(&mut self) {
        let Some(Hunk {
            start,
            base_start,
            removed,
            added,
        }) = self.hunk.take()
        else {
            return;
        };
        let lines = start..start + added;
        let mark = match (removed, added) {
            (_, 0) => ChangeMark::Removed { before: start },
            (0, _) => ChangeMark::Added(lines),
            _ => ChangeMark::Modified(lines),
        };
        self.hunks.push(ChangeHunk {
            mark,
            base: base_start..base_start + removed,
        });
    }
}

/// 帯の設定（`[editor] change_marks`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    On,
    Off,
}

impl From<bool> for Setting {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// 本文の種類を、帯から見て分けたもの（帯の場所を空けるか、印を計算するか。表とプレビューは同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeMarksBodyKind {
    /// テキスト。帯の場所を空け、印を計算する
    Text,
    /// テキストを下に隠して描く表・プレビュー。帯の場所は空けたまま、計算はしない（出したマークは消さずに残す。
    /// テキストに戻ったら計算し直す）
    Covered,
    /// 差分の一覧。帯の場所を空けない（一覧は自分で印を描く）
    Listing,
}

/// タブがファイルに結び付いているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// 無題のタブ（比べる相手がないので、印は出さない）
    Untitled,
    File,
}

/// HEAD のこのファイルの中身を見分ける印: リポジトリ・今いる場所（ブランチかコミット）・このファイルを最後に変えた
/// コミットのハッシュ。同じなら HEAD の中身も同じとみなし、読み直さない（別のファイルだけを変えたコミットでは同じ、
/// `git commit --amend` やブランチの切り替えでは変わる）。Event に文字列を入れないため、ハッシュにして持つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadStamp(u64);

impl HeadStamp {
    fn of(info: &GitInfo, commit: &Commit) -> Self {
        let mut hasher = DefaultHasher::new();
        info.root.hash(&mut hasher);
        match &info.head {
            Head::Branch(name) => (0_u8, name).hash(&mut hasher),
            Head::Detached(hash) => (1_u8, hash).hash(&mut hasher),
        }
        commit.hash.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// このファイルが HEAD にあるか（比べる相手を決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tracking {
    /// HEAD にない（git の外・`git add` しただけ・無視されている・名前を変えてステージしただけ）。保存済みのファイルと比べる
    NotInHead,
    /// HEAD にある。HEAD の中身と比べる
    InHead(HeadStamp),
}

impl Tracking {
    /// git の情報から決める（`None` = リポジトリの外か、git がない）。管理されていて、このファイルを変えたコミットが
    /// あれば HEAD にある（差分のタブの「HEAD と比べる」と同じ線引き）
    #[must_use]
    pub fn of(info: Option<&GitInfo>) -> Self {
        match info {
            Some(info) if info.file.is_tracked() => {
                info.last_commit.as_ref().map_or(Self::NotInHead, |commit| {
                    Self::InHead(HeadStamp::of(info, commit))
                })
            }
            _ => Self::NotInHead,
        }
    }

    /// 比べる相手
    fn source(self) -> BaseSource {
        match self {
            Self::NotInHead => BaseSource::Saved,
            Self::InHead(_) => BaseSource::Head,
        }
    }
}

/// 比べる相手をどこから読むか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseSource {
    /// HEAD のこのファイル
    Head,
    /// 保存済みのファイル（保存していない変更がなければ、今のテキストがそのまま保存済みの中身）
    Saved,
}

impl BaseSource {
    /// ログに書く名前（`source=`・`with=` の値）
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Saved => "saved",
        }
    }
}

/// 比べる相手を読んだ結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseOutcome {
    /// 読めた（LF にそろえた UTF-8 のバイト数）
    Read { len: usize },
    /// 読めなかった（git が失敗した・ファイルがない・文字コードを解けない）
    Failed,
}

/// 印を出していないわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Withheld {
    /// 設定で切ってある
    Disabled,
    /// 差分の一覧（帯がない）
    Listing,
    /// 無題のタブ（比べる相手がない）
    Untitled,
    /// git の情報・比べる相手・計算を待っている
    NotYet,
    /// 比べる相手を読めなかった
    Unreadable,
    /// 今の本文か比べる相手が大きすぎる（[`MAX_MARKED_BYTES`] を超える）
    TooLarge,
}

/// 帯に印を出しているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeMarksDisplay {
    Withheld(Withheld),
    /// 計算した印を出している（変更がなければ空）
    Marked,
}

/// 状態機械への入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeMarksEvent {
    /// 設定と本文の種類を合わせた（同じ値でも来る。カーソルが動くたびに来る）
    Placed {
        setting: Setting,
        body: ChangeMarksBodyKind,
    },
    /// タブの場所が変わった（名前を付けて保存・無題のタブを保存）。git の情報を待ち直す
    Located(FileKind),
    /// git の情報を読んだ（開いた・保存した・タブに戻った。同じ値でも来る）
    GitRead(Tracking),
    /// 保存済みの中身が変わったかもしれない（保存した・読み直した）
    SavedChanged,
    /// 頼んだ読み（[`ChangeMarksEffect::ReadBase`]）が済んだ。番号が今のものでなければ捨てる
    BaseRead { ticket: u64, outcome: BaseOutcome },
    /// テキストが変わった（今のバイト数）
    TextChanged { len: usize },
    /// 頼んだ計算（[`ChangeMarksEffect::Compute`]）が済んだ。世代が今のものでなければ捨てる
    Computed { generation: u64, marked: Marked },
    /// 印の色が変わった（出している印を新しい色で出し直す）
    Restyled,
}

/// 状態機械が Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeMarksEffect {
    /// 行番号の左に帯の場所を空ける（印はまだない）
    ReserveStrip,
    /// 帯をなくす（印も、比べる相手の写しも、途中の読み・計算も捨てる）
    ReleaseStrip,
    /// 比べる相手を読む（前の読みは捨てる）。済んだら、読めた中身を持ってから [`ChangeMarksEvent::BaseRead`] を返す
    ReadBase { source: BaseSource, ticket: u64 },
    /// `wait` だけ待ってから、比べる相手と今のテキストで [`marks`] を裏で計算する（前の計算は捨てる）。
    /// 済んだら [`ChangeMarksEvent::Computed`] で返す
    Compute { generation: u64, wait: Duration },
    /// 帯の印をこれにする（今のテキストの行。それぞれの相手の行も持つ）
    Show(Vec<ChangeHunk>),
    /// 印を消し、比べる相手の写しと途中の読み・計算を捨てる（帯の場所は残す）
    Clear,
}

/// 比べる相手が決まっているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    /// 無題のタブ（相手がない）
    Untitled,
    /// git の情報を待っている（届いて初めて相手を決める）
    AwaitingGit,
    /// 相手が決まった
    Known { tracking: Tracking, read: Read },
}

impl Base {
    fn located(file: FileKind) -> Self {
        match file {
            FileKind::Untitled => Self::Untitled,
            FileKind::File => Self::AwaitingGit,
        }
    }
}

/// 比べる相手を読んだか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    /// まだ読んでいない（帯がない・本文が上限を超えるときもここで待つ）
    Unread,
    /// 番号 `ticket` の読みを待っている
    Reading { ticket: u64 },
    /// 読めた（Shell が写しを持つ）
    Ready,
    /// 相手が上限（[`MAX_MARKED_BYTES`]）を超える
    TooLarge,
    /// 読めなかった
    Unreadable,
}

/// 帯に計算した印を出したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Painted {
    /// 何も出していない
    Blank,
    /// 計算した印を出した（変更がなければ空の印）
    Marks,
}

/// 変更箇所の印の状態機械（タブ 1 つに 1 つ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeMarks {
    setting: Setting,
    body: ChangeMarksBodyKind,
    /// 今の本文のバイト数
    text_len: usize,
    base: Base,
    /// 計算の世代（頼むたび・テキストが変わるたびに上げ、違う世代の結果は捨てる）
    generation: u64,
    /// 読みの番号（頼むたびに上げ、違う番号の読みは捨てる）
    tickets: u64,
    painted: Painted,
}

impl ChangeMarks {
    /// 作ったときは設定を切った・テキストを出した形から始める（すぐに [`ChangeMarksEvent::Placed`] で合わせる）
    #[must_use]
    pub fn new(file: FileKind, text_len: usize) -> Self {
        Self {
            setting: Setting::Off,
            body: ChangeMarksBodyKind::Text,
            text_len,
            base: Base::located(file),
            generation: 0,
            tickets: 0,
            painted: Painted::Blank,
        }
    }

    pub fn handle(&mut self, event: ChangeMarksEvent) -> Vec<ChangeMarksEffect> {
        match event {
            ChangeMarksEvent::Placed { setting, body } => self.placed(setting, body),
            ChangeMarksEvent::Located(file) => {
                self.base = Base::located(file);
                self.forget();
                vec![ChangeMarksEffect::Clear]
            }
            ChangeMarksEvent::GitRead(tracking) => self.git_read(tracking),
            ChangeMarksEvent::SavedChanged => self.saved_changed(),
            ChangeMarksEvent::BaseRead { ticket, outcome } => self.base_read(ticket, outcome),
            ChangeMarksEvent::TextChanged { len } => self.text_changed(len),
            // 今の世代の計算は、相手を読めていてテキストを出している間にしか頼まない（世代が同じでも、頼んで
            // いない世代の結果は捨てる。作ったばかりの世代 0 など）
            ChangeMarksEvent::Computed { generation, marked } => {
                if generation != self.generation || !self.computes() || !self.holds_base() {
                    return Vec::new();
                }
                self.painted = Painted::Marks;
                vec![ChangeMarksEffect::Show(marked.hunks)]
            }
            ChangeMarksEvent::Restyled => match self.painted {
                Painted::Marks => self.compute(Duration::ZERO).into_iter().collect(),
                Painted::Blank => Vec::new(),
            },
        }
    }

    /// 印を出しているか、出していないわけ
    #[must_use]
    pub fn display(&self) -> ChangeMarksDisplay {
        let withheld = match (self.setting, self.body, self.base) {
            (Setting::Off, _, _) => Withheld::Disabled,
            (_, ChangeMarksBodyKind::Listing, _) => Withheld::Listing,
            (_, _, Base::Untitled) => Withheld::Untitled,
            (
                _,
                _,
                Base::Known {
                    read: Read::TooLarge,
                    ..
                },
            ) => Withheld::TooLarge,
            _ if self.text_len > MAX_MARKED_BYTES => Withheld::TooLarge,
            (
                _,
                _,
                Base::Known {
                    read: Read::Unreadable,
                    ..
                },
            ) => Withheld::Unreadable,
            _ => match self.painted {
                Painted::Marks => return ChangeMarksDisplay::Marked,
                Painted::Blank => Withheld::NotYet,
            },
        };
        ChangeMarksDisplay::Withheld(withheld)
    }

    /// 最後に合わせた設定と本文の種類（同じなら送らなくてよい）
    #[must_use]
    pub fn placement(&self) -> (Setting, ChangeMarksBodyKind) {
        (self.setting, self.body)
    }

    /// 比べる相手を読めた状態か（Shell が写しを持つのは、この間だけ）
    #[must_use]
    pub fn holds_base(&self) -> bool {
        matches!(
            self.base,
            Base::Known {
                read: Read::Ready,
                ..
            }
        )
    }

    /// 比べる相手（相手が決まる前・無題のタブは `None`）。帯の印を押して開く差分のタブは、この相手と比べる
    #[must_use]
    pub fn base_source(&self) -> Option<BaseSource> {
        match self.base {
            Base::Known { tracking, .. } => Some(tracking.source()),
            Base::Untitled | Base::AwaitingGit => None,
        }
    }

    /// 帯の場所を空けるか: 設定が ON で、差分の一覧でない
    fn has_strip(&self) -> bool {
        self.setting == Setting::On && self.body != ChangeMarksBodyKind::Listing
    }

    /// 印を計算するか: 帯があって、テキストを出している
    fn computes(&self) -> bool {
        self.has_strip() && self.body == ChangeMarksBodyKind::Text
    }

    /// 途中の読みと計算を捨て、出した印を忘れる（Shell は [`ChangeMarksEffect::Clear`] か
    /// [`ChangeMarksEffect::ReleaseStrip`] で同じものを捨てる）
    fn forget(&mut self) {
        self.generation += 1;
        self.tickets += 1;
        self.painted = Painted::Blank;
    }

    /// 帯があり、相手が決まってまだ読んでいなくて、本文が上限を超えていなければ、相手を読むよう頼む
    fn read(&mut self) -> Option<ChangeMarksEffect> {
        if !self.has_strip() || self.text_len > MAX_MARKED_BYTES {
            return None;
        }
        let Base::Known {
            tracking,
            read: read @ Read::Unread,
        } = &mut self.base
        else {
            return None;
        };
        self.tickets += 1;
        *read = Read::Reading {
            ticket: self.tickets,
        };
        Some(ChangeMarksEffect::ReadBase {
            source: tracking.source(),
            ticket: self.tickets,
        })
    }

    /// テキストを出していて、相手を読めていて、本文が上限を超えていなければ、世代を上げて計算を頼む
    fn compute(&mut self, wait: Duration) -> Option<ChangeMarksEffect> {
        if !self.computes() || !self.holds_base() || self.text_len > MAX_MARKED_BYTES {
            return None;
        }
        self.generation += 1;
        Some(ChangeMarksEffect::Compute {
            generation: self.generation,
            wait,
        })
    }

    /// 帯ができたら相手を読む。帯がなくなったら全部捨てる。テキストに戻ったら計算し直し、隠したら途中の計算を捨てる
    /// （出したマークは消さずに残す）
    fn placed(&mut self, setting: Setting, body: ChangeMarksBodyKind) -> Vec<ChangeMarksEffect> {
        if (setting, body) == self.placement() {
            return Vec::new();
        }
        let (had_strip, computed) = (self.has_strip(), self.computes());
        self.setting = setting;
        self.body = body;
        match (had_strip, self.has_strip()) {
            (false, true) => std::iter::once(ChangeMarksEffect::ReserveStrip)
                .chain(self.read())
                .collect(),
            (true, false) => {
                if let Base::Known { read, .. } = &mut self.base {
                    *read = Read::Unread;
                }
                self.forget();
                vec![ChangeMarksEffect::ReleaseStrip]
            }
            (true, true) => match (computed, self.computes()) {
                (false, true) => self.compute(Duration::ZERO).into_iter().collect(),
                (true, false) => {
                    self.generation += 1;
                    Vec::new()
                }
                _ => Vec::new(),
            },
            (false, false) => Vec::new(),
        }
    }

    /// git の情報が届いた。無題のタブ・同じ相手なら何もしない（タブに戻るたびに読み直さない）。相手が決まった・
    /// 変わったら、前の印と写しを捨てて読み直す
    fn git_read(&mut self, tracking: Tracking) -> Vec<ChangeMarksEffect> {
        let known = match self.base {
            Base::Untitled => return Vec::new(),
            Base::Known { tracking: now, .. } if now == tracking => return Vec::new(),
            Base::Known { .. } => true,
            Base::AwaitingGit => false,
        };
        self.base = Base::Known {
            tracking,
            read: Read::Unread,
        };
        self.forget();
        // git の情報を待っていた間は、出した印も写しもない
        known
            .then_some(ChangeMarksEffect::Clear)
            .into_iter()
            .chain(self.read())
            .collect()
    }

    /// 保存済みの中身が変わったかもしれない。相手が保存済みで、読み始めていたら読み直す（HEAD と比べているなら
    /// 何もしない。保存しても HEAD の中身は変わらない）
    fn saved_changed(&mut self) -> Vec<ChangeMarksEffect> {
        let Base::Known {
            tracking: Tracking::NotInHead,
            read,
        } = &mut self.base
        else {
            return Vec::new();
        };
        if *read == Read::Unread {
            return Vec::new();
        }
        *read = Read::Unread;
        self.forget();
        std::iter::once(ChangeMarksEffect::Clear)
            .chain(self.read())
            .collect()
    }

    /// 頼んだ読みが済んだ。今の番号の読みでなければ捨てる
    fn base_read(&mut self, ticket: u64, outcome: BaseOutcome) -> Vec<ChangeMarksEffect> {
        let Base::Known { read, .. } = &mut self.base else {
            return Vec::new();
        };
        if *read != (Read::Reading { ticket }) {
            return Vec::new();
        }
        match outcome {
            BaseOutcome::Read { len } if len <= MAX_MARKED_BYTES => {
                *read = Read::Ready;
                self.compute(Duration::ZERO).into_iter().collect()
            }
            BaseOutcome::Read { .. } => {
                *read = Read::TooLarge;
                vec![ChangeMarksEffect::Clear]
            }
            BaseOutcome::Failed => {
                *read = Read::Unreadable;
                vec![ChangeMarksEffect::Clear]
            }
        }
    }

    /// テキストが変わった: 途中の計算を捨てる。上限を超えたら印と写しを捨て、上限の内に戻ったら読み直し、
    /// 読めていれば待ってから計算し直す
    fn text_changed(&mut self, len: usize) -> Vec<ChangeMarksEffect> {
        self.text_len = len;
        self.generation += 1;
        if len > MAX_MARKED_BYTES {
            let Base::Known {
                read: read @ (Read::Reading { .. } | Read::Ready),
                ..
            } = &mut self.base
            else {
                return Vec::new();
            };
            *read = Read::Unread;
            self.tickets += 1;
            self.painted = Painted::Blank;
            return vec![ChangeMarksEffect::Clear];
        }
        self.read()
            .into_iter()
            .chain(self.compute(COMPUTE_DELAY))
            .collect()
    }
}

#[cfg(test)]
mod tests;
