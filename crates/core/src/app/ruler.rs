//! ルーラー（スクロールバーの溝）に描くマークの位置と、押した所の判定（純粋関数。状態機械は置かない）。
//!
//! 溝に描くのは 2 種類だけ: 変更箇所のマーク（足した・変えた・消した。溝の左の 3 分の 1）と、検索バーの一致
//! （真ん中の 3 分の 1）。右の 3 分の 1 は空ける。種類ごとにレーンを分けるので、種類の間の優先順は要らない。
//! 出すか出さないかは、変更箇所のマークの状態機械と検索バーの状態機械がもう決めているので、ここでは決めない。
//!
//! 写し方は、エディタコンポーネントの overview ruler と同じにする（見た目を変えずに、押す動きだけを足すため）:
//! - 表示上の行 `r` の高さは `溝の上端 + 溝の高さ × clamp((上の余白 + 行の高さ × r) ÷ 中身の高さ, 0, 1)`
//! - [`MIN_MARK_HEIGHT`] より低いマークは、真ん中を保って伸ばし、溝の中に収める
//! - レーンごとに始まりの行の順に並べ、すぐ前のマークと同じ種類で、その下端から [`MERGE_GAP`] 以内に始まるマークは、
//!   1 つのマークにまとめる
//! - 同じレーンの中では、並べた順に描く（あとの行から始まるマークが、前のマークの上に重なる）
//!
//! 長さは GPUI の型でなく数（f64。論理ピクセル）で受け取る。表示上の行への変換（折り返し・折りたたみ）と、描くこと・
//! 押したのを受けることは Shell が持つ。

use std::ops::Range;

/// マークの最低の高さ。これより低いマークは、真ん中を保って伸ばす
pub const MIN_MARK_HEIGHT: f64 = 6.0;

/// すぐ前のマークの下端からこれ以内に始まる、同じ種類のマークは、1 つにまとめる
pub const MERGE_GAP: f64 = 1.0;

/// つまみの最短の長さ（エディタコンポーネントの既定と同じ）。Shell がスクロールバーに渡し、[`thumb_span`] も使う
pub const THUMB_MIN_LENGTH: f64 = 48.0;

/// つまみの端の空き（エディタコンポーネントの既定と同じ）。Shell がスクロールバーに渡し、[`thumb_span`] も使う
pub const THUMB_INSET: f64 = 4.0;

/// [`press`] で、つまみの範囲を上下に広げる幅。計算がスクロールバーと数 px ずれても、つまみの端を押したときは
/// つまみのドラッグに倒れるようにする
pub const THUMB_SLACK: f64 = 4.0;

/// マークの種類。描く場所（レーン）と色の役は、種類から決まる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RulerKind {
    /// 足した行（変更箇所のマーク。左の 3 分の 1）
    Added,
    /// 変えた行（変更箇所のマーク。左の 3 分の 1）
    Modified,
    /// 消した所（変更箇所のマーク。左の 3 分の 1）
    Removed,
    /// 検索バーの一致（真ん中の 3 分の 1）
    Match,
}

impl RulerKind {
    const fn lane(self) -> Lane {
        match self {
            Self::Added | Self::Modified | Self::Removed => Lane::Change,
            Self::Match => Lane::Match,
        }
    }
}

/// 溝の中の縦の列。並びは描く順（左から）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lane {
    /// 左の 3 分の 1（変更箇所のマーク）
    Change,
    /// 真ん中の 3 分の 1（検索バーの一致）
    Match,
}

impl Lane {
    /// 溝の左から数えて、何番目の 3 分の 1 か
    const fn third(self) -> f64 {
        match self {
            Self::Change => 0.0,
            Self::Match => 1.0,
        }
    }
}

/// マークの元: 変更箇所のまとまり 1 つか、検索バーの一致 1 つ。
///
/// 種類と行き先の番号の組み合わせは、どれも意味がある（番号の読み方は種類で決まる）ので、欄は公開する
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulerEntry {
    pub kind: RulerKind,
    /// 表示上の行（折り返しと折りたたみを含めた行。0 から）の範囲。空の範囲は、その行の上の境目（消した所など）
    pub rows: Range<usize>,
    /// 押したときの行き先の番号。変更箇所なら移る先の行（0 から。`]c` と同じ規則の始まりの行）、一致なら検索バーが
    /// 数えた一致の番号（0 から）
    pub goal: usize,
}

impl RulerEntry {
    /// 押したときの行き先
    #[must_use]
    pub const fn target(&self) -> RulerTarget {
        match self.kind {
            RulerKind::Added | RulerKind::Modified | RulerKind::Removed => {
                RulerTarget::Change { row: self.goal }
            }
            RulerKind::Match => RulerTarget::Match { index: self.goal },
        }
    }
}

/// マークを押したときの行き先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerTarget {
    /// 変更箇所のマーク: その行（0 から）へカーソルを移す（パレットの Next Change と同じ移し方）
    Change { row: usize },
    /// 検索バーの一致のマーク: 検索バーが数えた、その番号（0 から）の一致を選ぶ
    Match { index: usize },
}

/// 溝の場所と、行を高さに写すための長さ（論理ピクセル。座標はウインドウの座標）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RulerGeometry {
    /// 溝の左端
    pub left: f64,
    /// 溝の上端
    pub top: f64,
    /// 溝の幅
    pub width: f64,
    /// 溝の高さ（エディタの枠の高さ）
    pub height: f64,
    /// 本文の上の余白
    pub padding_top: f64,
    /// 1 行の高さ
    pub line_height: f64,
    /// 中身の高さ（上下の余白を含む。スクロールバーのつまみと同じ物差し）
    pub content_height: f64,
}

impl RulerGeometry {
    /// マークを描けるか（どの長さも数で、中身の高さが正）
    fn is_usable(&self) -> bool {
        [
            self.left,
            self.top,
            self.width,
            self.height,
            self.padding_top,
            self.line_height,
            self.content_height,
        ]
        .iter()
        .all(|length| length.is_finite())
            && self.content_height > 0.0
    }

    /// 表示上の行 `row` の上の境目の高さ（溝の中に収める）
    fn row_y(&self, row: usize) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "表示上の行の数は 2^52 より十分小さい"
        )]
        let row = row as f64;
        let ratio =
            ((self.padding_top + self.line_height * row) / self.content_height).clamp(0.0, 1.0);
        self.top + self.height * ratio
    }

    /// 溝の中の高さ `y` を、表示上の行（小数を含む）に戻す（行を高さに写す式の逆。溝の外の高さもそのまま戻す）。
    /// Shell は、まとめたマークの元の中から押した高さに近いものを選ぶとき（[`nearest`]）にも使う
    #[must_use]
    pub fn row_at(&self, y: f64) -> f64 {
        ((y - self.top) / self.height * self.content_height - self.padding_top) / self.line_height
    }

    /// 溝の左から 3 分の 1 の幅
    fn third(&self) -> f64 {
        self.width / 3.0
    }
}

/// 描くマーク 1 つ（まとめたあと）。[`layout`] が並べた順に描く
#[derive(Debug, Clone, PartialEq)]
pub struct RulerMark {
    pub kind: RulerKind,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub bottom: f64,
    /// 中に入っているマークの元（[`layout`] に渡した並びの番号。始まりの行の順）
    pub entries: Vec<usize>,
}

impl RulerMark {
    fn covers(&self, y: f64) -> bool {
        self.top <= y && y < self.bottom
    }
}

/// マークの元を、描くマークの並びにする。
///
/// マークの元は、どんな順で渡してもよい（レーンの順に、レーンの中は始まりの行の順に並べ替える。始まりの行が同じなら
/// 渡した順）。並べた順に、すぐ前のマークと同じ種類で、その下端から [`MERGE_GAP`] 以内に始まるものを 1 つにまとめる。
/// 返す並びが描く順で、あとのマークが前のマークの上に重なる。中身の高さが正でない（または長さが数でない）ときは、
/// 何も描かない
#[must_use]
pub fn layout(entries: &[RulerEntry], geometry: &RulerGeometry) -> Vec<RulerMark> {
    if !geometry.is_usable() {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by_key(|&index| (entries[index].kind.lane(), entries[index].rows.start));
    let third = geometry.third();
    let mut marks: Vec<RulerMark> = Vec::new();
    for index in order {
        let entry = &entries[index];
        let (top, bottom) = span(entry, geometry);
        match marks.last_mut() {
            Some(last) if last.kind == entry.kind && top <= last.bottom + MERGE_GAP => {
                last.bottom = last.bottom.max(bottom);
                last.entries.push(index);
            }
            _ => marks.push(RulerMark {
                kind: entry.kind,
                left: geometry.left + third * entry.kind.lane().third(),
                top,
                width: third,
                bottom,
                entries: vec![index],
            }),
        }
    }
    marks
}

/// マークの元 1 つを描く上端と下端（まとめる前）。低ければ真ん中を保って伸ばし、溝の中に収める
fn span(entry: &RulerEntry, geometry: &RulerGeometry) -> (f64, f64) {
    let start = geometry.row_y(entry.rows.start);
    let end = geometry.row_y(entry.rows.end.max(entry.rows.start));
    let height = (end - start).max(MIN_MARK_HEIGHT);
    let lowest = (geometry.top + geometry.height - height).max(geometry.top);
    let top = (start + (end - start - height) / 2.0)
        .min(lowest)
        .max(geometry.top);
    (top, top + height)
}

/// 溝の `(x, y)` を押したときの行き先。上流のスクロールバーへ通すなら `None`。
///
/// - 溝の外、つまみの上（`thumb` を上下に [`THUMB_SLACK`] ずつ広げた範囲）、マークのない所は `None`
/// - 押した高さを覆うマークは、レーンごとに、いちばん上に描かれたもの（[`layout`] の並びのあとのほう）を当たりとする
/// - 2 つのレーンの両方に当たりがあれば、押した横の位置で選ぶ（溝の左の 3 分の 1 なら変更箇所、ほかは一致）。片方だけなら、
///   横の位置によらずそれを選ぶ（1 つのレーンは幅が約 5 px しかないため）
/// - 当たったマークの中のマークの元のうち、押した高さの行にいちばん近いもの（範囲の中なら差は 0。差が同じなら前の行）
///
/// `marks` は、同じ `entries` と `geometry` から [`layout`] で作ったもの
#[must_use]
pub fn press(
    marks: &[RulerMark],
    entries: &[RulerEntry],
    geometry: &RulerGeometry,
    x: f64,
    y: f64,
    thumb: Option<Range<f64>>,
) -> Option<RulerTarget> {
    let inside = geometry.left <= x
        && x < geometry.left + geometry.width
        && geometry.top <= y
        && y < geometry.top + geometry.height;
    if !inside {
        return None;
    }
    if thumb.is_some_and(|thumb| thumb.start - THUMB_SLACK <= y && y < thumb.end + THUMB_SLACK) {
        return None;
    }
    let topmost = |lane: Lane| {
        marks
            .iter()
            .rev()
            .find(|mark| mark.kind.lane() == lane && mark.covers(y))
    };
    let hit = match (topmost(Lane::Change), topmost(Lane::Match)) {
        (Some(change), Some(found)) => {
            if x < geometry.left + geometry.third() {
                change
            } else {
                found
            }
        }
        (Some(mark), None) | (None, Some(mark)) => mark,
        (None, None) => return None,
    };
    let row = geometry.row_at(y);
    hit.entries
        .iter()
        .filter_map(|&index| entries.get(index))
        .min_by(|a, b| {
            distance(a, row)
                .total_cmp(&distance(b, row))
                .then(a.rows.start.cmp(&b.rows.start))
        })
        .map(RulerEntry::target)
}

/// 表示上の行 `row`（小数を含む）と、マークの元の行の範囲との差（範囲の中なら 0。空の範囲は境目の行との差）
fn distance(entry: &RulerEntry, row: f64) -> f64 {
    row_distance(&entry.rows, row)
}

/// 表示上の行 `row`（小数を含む）と、行の範囲 `rows` との差（範囲の中なら 0。空の範囲は境目の行との差）
fn row_distance(rows: &Range<usize>, row: f64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "表示上の行の数は 2^52 より十分小さい"
    )]
    let (start, end) = (rows.start as f64, rows.end.max(rows.start) as f64);
    if row < start {
        start - row
    } else if row > end {
        row - end
    } else {
        0.0
    }
}

/// まとめたマーク（`groups`。バイトの範囲。昇順で重ならない）ごとに、中に入る元（`items`。昇順で重ならない
/// バイトの範囲）の番号の範囲。中に入るのは、頭がマークの範囲の中にある元。
///
/// 検索バーの一致は、近いものをまとめた範囲をマークの元にする（2 万個の一致を 1 つずつ表示上の行に直さないため）。
/// まとめたマークを押したら、その中の一致から [`nearest`] で選ぶ
#[must_use]
pub fn members(groups: &[Range<usize>], items: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut first = 0;
    groups
        .iter()
        .map(|group| {
            first += items[first..].partition_point(|item| item.start < group.start);
            let end = first + items[first..].partition_point(|item| item.start < group.end);
            let members = first..end;
            first = end;
            members
        })
        .collect()
}

/// 番号が `candidates` の元のうち、表示上の行 `row`（小数を含む。[`RulerGeometry::row_at`]）にいちばん近いもの
/// （範囲の中なら差は 0。差が同じなら前のもの。`candidates` が空なら `None`）。
///
/// `rows_of` は番号の元の表示上の行の範囲で、番号の順に始まりも終わりも減らない（昇順で重ならない一致）。行に直すのが
/// 重いので、二分探索で呼ぶ回数を `candidates` の数の対数に抑える
pub fn nearest(
    candidates: Range<usize>,
    row: f64,
    mut rows_of: impl FnMut(usize) -> Range<usize>,
) -> Option<usize> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "表示上の行の数は 2^52 より十分小さい"
    )]
    let end_of = |rows: &Range<usize>| rows.end.max(rows.start) as f64;
    // 終わりが `row` に届く最初の元。これより前の元は、終わりが `row` より上で、すぐ前の元がいちばん近い
    let reaching = first_where(candidates.clone(), |index| end_of(&rows_of(index)) >= row);
    let before = (reaching > candidates.start).then(|| {
        // すぐ前の元と同じ行で終わる元のうち、いちばん前のもの
        let end = end_of(&rows_of(reaching - 1));
        first_where(candidates.start..reaching, |index| {
            end_of(&rows_of(index)) >= end
        })
    });
    let after = (reaching < candidates.end).then_some(reaching);
    match (before, after) {
        (Some(before), Some(after)) => {
            let (near, far) = (
                row_distance(&rows_of(before), row),
                row_distance(&rows_of(after), row),
            );
            Some(if near <= far { before } else { after })
        }
        (Some(only), None) | (None, Some(only)) => Some(only),
        (None, None) => None,
    }
}

/// `range` の中で `holds` が成り立つ最初の番号（なければ `range.end`）。`holds` は、成り立ったらそのあとも成り立つ
fn first_where(range: Range<usize>, mut holds: impl FnMut(usize) -> bool) -> usize {
    let (mut low, mut high) = (range.start, range.end);
    while low < high {
        let middle = low + (high - low) / 2;
        if holds(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// つまみの範囲（上端..下端。ウインドウの座標）。中身が溝に収まる（スクロールバーがつまみを描かない）ときは `None`。
///
/// 計算はエディタコンポーネントのスクロールバーと同じ: つまみの長さは「溝の高さ × 溝の高さ ÷ 中身の高さ」を
/// [`THUMB_MIN_LENGTH`] 以上・溝の高さ以下にしたもの。その両端から [`THUMB_INSET`]（長さの半分まで）を除く。
/// `scroll_y` はスクロールの位置（0 以下。下へスクロールするほど小さい）
#[must_use]
pub fn thumb_span(geometry: &RulerGeometry, scroll_y: f64) -> Option<Range<f64>> {
    let track = geometry.height;
    let content = geometry.content_height;
    if !geometry.is_usable() || !scroll_y.is_finite() || content <= track {
        return None;
    }
    let logical = (track / content * track).max(THUMB_MIN_LENGTH).min(track);
    let inset = THUMB_INSET.min(logical / 2.0).max(0.0);
    let travel = track - logical;
    let scrolled = (-scroll_y / (content - track)).clamp(0.0, 1.0);
    let start = geometry.top + inset + scrolled * travel;
    Some(start..start + logical - inset * 2.0)
}

#[cfg(test)]
mod tests;
