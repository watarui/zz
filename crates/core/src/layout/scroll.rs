//! スクロール: 画面の大きさ（[`Screen`]）と、スクロール位置（[`Scroll`]）と、カーソルを見せる動かし方（[`follow`]）と、
//! 画面の大きさが変わったときの動かし方（[`resized`]）。
//!
//! スクロール位置は、px でなく行で持つ（いちばん上に見えている行と、その行の中の画面の行）。折り返しているとき、
//! 測っていない行の高さは分からないので、px で持つと、行を測るたびに画面が動いてしまう。測っていない行は、
//! 画面の行 1 つと数える。
//!
//! 行を数えるのは、画面の行の数まで。テキストの大きさに比例しない。
//!
//! 行が増えたり減ったりしたら、スクロール位置の行の番号も、キャッシュと同じ行の変わり方でずらす（[`Scroll::edited`]）。

use super::as_f64;
use super::cache::{LayoutCache, LineChange};
use super::chunks::CHUNK_BYTES;
use crate::config::TabWidth;
use crate::text::TextSource;

/// 折り返すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoftWrap {
    /// 画面の幅で折り返す
    On,
    /// 折り返さない（横にスクロールする）
    Off,
}

/// 画面の大きさと、フォントで決まる値
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// 本文の範囲の幅（px。行番号の列を除く）
    pub width: f32,
    /// 本文の範囲の高さ（px）
    pub height: f32,
    /// 行の高さ（px）
    pub line_height: f32,
    /// 空白 1 つの幅（px）
    pub space_width: f32,
    pub soft_wrap: SoftWrap,
    pub tab_width: TabWidth,
    /// カーソルの上下に空ける画面の行の数（Vim の 'scrolloff'）。画面が低ければ [`Self::margin`] で抑える
    pub scroll_margin: usize,
}

/// 画面の行の端数を、欠けていないとみなす幅（px の割り算は f32 を通るので、ぴったりにならない）
const ROW_SLACK: f32 = 1e-3;

impl Screen {
    /// タブの間隔（px）: タブの幅 × 空白の幅
    #[must_use]
    pub fn tab_stop(&self) -> f32 {
        super::as_f32(as_f64(self.tab_width.get())) * self.space_width
    }

    /// 全部見えている画面の行の数（下の端で欠けた画面の行は数えない。少なくとも 1）
    #[must_use]
    pub fn rows(&self) -> usize {
        self.count_rows(f32::floor).max(1)
    }

    /// 一部でも見えている画面の行の数（少なくとも 1）
    #[must_use]
    pub fn visible_rows(&self) -> usize {
        self.count_rows(|rows| (rows - 2.0 * ROW_SLACK).ceil())
            .max(1)
    }

    fn count_rows(&self, round: impl Fn(f32) -> f32) -> usize {
        let rows = round(self.height / self.line_height + ROW_SLACK);
        if !rows.is_finite() || rows < 1.0 {
            return 0;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "画面の高さを行の高さで割った数は、小さい正の数"
        )]
        let rows = rows as usize;
        rows
    }

    /// カーソルの上下に空ける画面の行の数。カーソルの画面の行と上下の余白が画面に収まるよう、
    /// `(rows - 1) / 2` までに抑える（低い画面ではカーソルが真ん中に来る）
    #[must_use]
    pub fn margin(&self) -> usize {
        self.scroll_margin.min((self.rows() - 1) / 2)
    }
}

/// 行と、その行の中の何番目の画面の行か
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineRow {
    pub line: usize,
    pub row: usize,
}

/// 横に送った量: 画面の左端が、行 `line` のかたまり `chunk` の頭から `x` px の所。
///
/// ふつうの行（かたまりに分けない行）では `chunk` は 0 で、`x` が行の頭からの px。長い行の中では、まだ測って
/// いないかたまりの幅が見積もりなので、行の頭からの px で持つと、測るたびに位置がずれる。そのため、かたまりから数える
/// （`x` は負にもなる。左端がそのかたまりより前にあるとき）。ほかの行は、この行のかたまりの頭の見積もりから
/// 求めた px（[`Self::edge`]）だけ横に送る
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Left {
    pub line: usize,
    pub chunk: usize,
    pub x: f64,
}

impl Left {
    /// 画面の左端の、行の頭からの px（長い行のかたまりの頭は見積もり）
    #[must_use]
    pub fn edge(&self, cache: &LayoutCache, screen: &Screen) -> f64 {
        let start = match cache.line(self.line) {
            Some(layout) => layout.chunk_x(self.chunk),
            None => as_f64(self.chunk * CHUNK_BYTES) * f64::from(screen.space_width),
        };
        start + self.x
    }
}

/// スクロール位置
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Scroll {
    /// いちばん上に見えている画面の行
    pub top: LineRow,
    /// 横に送った量（折り返すときは使わない）
    pub left: Left,
}

impl Scroll {
    /// 行が変わったあとのスクロール位置。[`LayoutCache::edited`] と同じ行の変わり方を、同じ順に渡す。
    ///
    /// いちばん上の行と、横に送った量の基準の行を、[`LineChange::moved`] でずらす。中身が変わった行は、変わった
    /// 所の中の同じ番号の行に残す（画面の行もそのまま。測り直して減ったら、使うときに最後の画面の行に抑える）。
    /// 変わった所が短くなってその番号の行がなくなったら、変わった所の最後の行（変わった所の行が全部消えたなら、
    /// その次の行）の頭にする
    #[must_use]
    pub fn edited(self, change: LineChange) -> Self {
        let top = match kept_line(change, self.top.line) {
            Some(line) => LineRow {
                line,
                row: self.top.row,
            },
            None => LineRow {
                line: nearest_line(change),
                row: 0,
            },
        };
        let left = Left {
            line: kept_line(change, self.left.line).unwrap_or_else(|| nearest_line(change)),
            ..self.left
        };
        Self { top, left }
    }
}

impl Scroll {
    /// 画面の行 `rows` だけ下へ（負なら上へ）送る。いちばん上は、テキストの頭から描く最後の行の最後の画面の行まで
    /// （スクロールバーの溝の長さと同じ範囲）。`lines` は描く行の数（[`super::view::drawn_lines`]。1 以上）。
    /// 測っていない行は、画面の行 1 つと数える
    #[must_use]
    pub fn down(self, rows: isize, lines: usize, cache: &LayoutCache) -> Self {
        let last_line = lines.max(1) - 1;
        let last = LineRow {
            line: last_line,
            row: cache.row_count(last_line) - 1,
        };
        let top = LineRow {
            line: self.top.line.min(last_line),
            row: self
                .top
                .row
                .min(cache.row_count(self.top.line.min(last_line)) - 1),
        };
        let count = rows.unsigned_abs();
        let top = if rows < 0 {
            up(top, count, cache)
        } else {
            down(top, count, last, cache)
        };
        Self { top, ..self }
    }

    /// 横に `dx` px 右へ（負なら左へ）送る（折り返すときは送らない）。左端は行の頭より左へ行かず、右は覚えている
    /// 行のいちばん右の端（行の終わりの空白 1 つまで）が画面の右端に来る所まで
    #[must_use]
    pub fn right(self, dx: f64, screen: &Screen, cache: &LayoutCache) -> Self {
        if screen.soft_wrap == SoftWrap::On {
            return self;
        }
        let widest = cache
            .lines()
            .map(|(_, layout)| layout.x_of(layout.len()))
            .fold(0.0, f64::max);
        let limit = (widest + f64::from(screen.space_width) - f64::from(screen.width)).max(0.0);
        let edge = (self.left.edge(cache, screen) + dx).clamp(0.0, limit);
        let line = self.left.line;
        let chunk = cache.line(line).map_or(0, |layout| layout.chunk_at_x(edge));
        let start = cache.line(line).map_or(0.0, |layout| layout.chunk_x(chunk));
        Self {
            left: Left {
                line,
                chunk,
                x: edge - start,
            },
            ..self
        }
    }
}

/// ホイールで送った量のうち、まだ画面の行に満たない端数（px）
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Wheel {
    rest: f32,
}

impl Wheel {
    /// 下へ `dy` px（負なら上へ）回した分を、行の高さ `line_height` の画面の行の数にする。満たない分は次に回す
    pub fn rows(&mut self, dy: f32, line_height: f32) -> isize {
        if !(dy.is_finite() && line_height.is_finite() && line_height > 0.0) {
            return 0;
        }
        let total = self.rest + dy / line_height;
        let rows = total.trunc();
        self.rest = total - rows;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "1 回に回す量は、画面の行の数として小さい"
        )]
        let rows = rows as isize;
        rows
    }
}

/// 行が変わったあとも残る、元の行 `line` の番号: ずれた行（[`LineChange::moved`]）か、中身が変わった所の中で
/// 同じ番号の行。変わった所が短くなって、その番号の行がなくなったら `None`
fn kept_line(change: LineChange, line: usize) -> Option<usize> {
    change
        .moved(line)
        .or_else(|| (line < change.new_end).then_some(line))
}

/// 変わった所でなくなった行の代わり: 変わった所の最後の行（変わった所の行が全部消えたなら、その次の行）
fn nearest_line(change: LineChange) -> usize {
    change.new_end.saturating_sub(1).max(change.start)
}

/// カーソル（テキストの頭からのバイトの位置 `cursor`）が見えるように、スクロール位置を動かす。
///
/// - 上下: カーソルの画面の行の上下に [`Screen::margin`] の画面の行が見えるようにする。もう見えていれば動かさない。
///   動かすときは、足りない側の余白がちょうどになる所まで。テキストの終わりでも、最後の行の下の空きを使って余白を空ける
/// - 左右（折り返さないとき）: カーソルの書記素（行の終わりなら空白 1 つ）が見えるようにする。もう見えていれば動かさない。
///   カーソルの行を測っていなければ、左右は動かさない
///
/// 測っていない行は、画面の行 1 つと数える
#[must_use]
pub fn follow<T: TextSource + ?Sized>(
    scroll: Scroll,
    cursor: usize,
    text: &T,
    screen: &Screen,
    cache: &LayoutCache,
) -> Scroll {
    let line = text.line_of(cursor);
    let offset = cursor.saturating_sub(text.line_start(line));
    let top = follow_top(scroll.top, cursor_row(cursor, text, cache), screen, cache);
    let left = match screen.soft_wrap {
        SoftWrap::On => Left::default(),
        SoftWrap::Off => follow_left(scroll.left, line, offset, screen, cache),
    };
    Scroll { top, left }
}

/// カーソル（テキストの頭からのバイトの位置 `cursor`）の行と、その行の中の画面の行（測っていない行は 0）
fn cursor_row<T: TextSource + ?Sized>(cursor: usize, text: &T, cache: &LayoutCache) -> LineRow {
    let line = text.line_of(cursor);
    let offset = cursor.saturating_sub(text.line_start(line));
    let row = cache.line(line).map_or(0, |layout| layout.row_of(offset));
    LineRow { line, row }
}

/// いちばん上の画面の行を、その行の画面の行の数の内に抑えたもの（折り返しが減ったあと）
fn clamped(top: LineRow, cache: &LayoutCache) -> LineRow {
    LineRow {
        row: top.row.min(cache.row_count(top.line) - 1),
        ..top
    }
}

/// カーソルの画面の行が、画面にどう見えているか（[`sight`]。本文の画面が描くたびに覚えて、大きさが変わったら
/// [`resized`] に渡す）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sight {
    /// 見えていない（画面の外か、下の端で欠けている）か、まだ描いていない
    #[default]
    Hidden,
    /// 全部見えている。その上と下に全部見えている画面の行の数（下は、最後の行より下の空きも数える）
    Shown { above: usize, below: usize },
}

/// スクロール位置 `scroll` の画面 `screen` で、カーソル（テキストの頭からのバイトの位置 `cursor`）の画面の行がどう
/// 見えているか。測っていない行は、画面の行 1 つと数える
#[must_use]
pub fn sight<T: TextSource + ?Sized>(
    scroll: Scroll,
    cursor: usize,
    text: &T,
    screen: &Screen,
    cache: &LayoutCache,
) -> Sight {
    let cursor = cursor_row(cursor, text, cache);
    let top = clamped(scroll.top, cache);
    if cursor < top {
        return Sight::Hidden;
    }
    let rows = screen.rows();
    let above = rows_between(top, cursor, rows, cache);
    if above < rows {
        Sight::Shown {
            above,
            below: rows - 1 - above,
        }
    } else {
        Sight::Hidden
    }
}

/// 画面が高くなったときに、最後の行より下の余分な空きを詰めるか（[`resized`]）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fit {
    /// 詰めない（ウインドウの大きさを変えた）
    #[default]
    Skip,
    /// 詰める（検索バーを開いた・閉じた）
    Requested,
}

/// 大きさが変わる前に描いたときのもの（[`resized`]）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resize {
    /// 前に描いたときの画面
    pub before: Screen,
    /// 前に描いたときの、カーソルの画面の行の見え方
    pub seen: Sight,
    /// 画面が高くなったら、最後の行より下の余分な空きを詰めるか
    pub fit: Fit,
}

/// 画面の大きさ（幅か高さ）が `resize.before` から `screen` に変わったあとのスクロール位置。変わっていなければ
/// 動かさない。Vim は画面の大きさが変わってもカーソル（テキストの頭からのバイトの位置 `cursor`）を見せたままにする。
///
/// - 詰める（[`Fit::Requested`]）ときに画面が高くなったら、最後の行（描く `lines` 行の最後の行）より下の空きの
///   うち、カーソルの画面の行の下の [`Screen::margin`] を除いた余分な空きを、上へ戻して詰める。戻すのは、高くなった
///   画面の行の数までと、テキストの頭まで（それより前からあった空きは、利用者がホイールで自分で空けたものなので残す）
/// - ほかは、前に見えていたカーソル（`resize.seen`）が外れたか、上か下の余白が前より狭まって [`Screen::margin`] に
///   足りなくなったら、[`follow`] で縦にだけ見せ直す（横には動かさない）。低くすると下の端が隠れ、幅を変えると
///   折り返しでカーソルの画面の行が動く。前から足りなかった余白（ホイールでカーソルを端に置いた）は、さらに
///   狭まらなければ、そのためには動かさない。前から見えていなかった（ホイールで外へ出していた）なら動かさない
///
/// 測っていない行は、画面の行 1 つと数える
#[must_use]
pub fn resized<T: TextSource + ?Sized>(
    scroll: Scroll,
    resize: &Resize,
    cursor: usize,
    lines: usize,
    text: &T,
    screen: &Screen,
    cache: &LayoutCache,
) -> Scroll {
    let before = &resize.before;
    #[expect(
        clippy::float_cmp,
        reason = "同じ求め方の値どうしで、変わったかだけを見る"
    )]
    let same = before.width == screen.width && before.height == screen.height;
    if same {
        return scroll;
    }
    let grown = screen.rows().saturating_sub(before.rows());
    if resize.fit == Fit::Requested && grown > 0 {
        return fitted(scroll, cursor, lines, grown, text, screen, cache);
    }
    let Sight::Shown {
        above: was_above,
        below: was_below,
    } = resize.seen
    else {
        return scroll;
    };
    let margin = screen.margin();
    match sight(scroll, cursor, text, screen, cache) {
        Sight::Shown { above, below }
            if above >= margin.min(was_above) && below >= margin.min(was_below) =>
        {
            scroll
        }
        Sight::Shown { .. } | Sight::Hidden => Scroll {
            top: follow(scroll, cursor, text, screen, cache).top,
            ..scroll
        },
    }
}

/// 最後の行（描く `lines` 行の最後の行）より下の余分な空きを、上へ `grown` 画面の行まで戻して詰めたスクロール位置
/// （[`resized`]）。カーソルの画面の行の下の [`Screen::margin`] は残す
fn fitted<T: TextSource + ?Sized>(
    scroll: Scroll,
    cursor: usize,
    lines: usize,
    grown: usize,
    text: &T,
    screen: &Screen,
    cache: &LayoutCache,
) -> Scroll {
    let rows = screen.rows();
    let top = clamped(scroll.top, cache);
    let last_line = lines.max(1) - 1;
    let last = LineRow {
        line: last_line,
        row: cache.row_count(last_line) - 1,
    };
    // いちばん上から、最後の行の最後の画面の行までと、カーソルの画面の行の下の余白まで
    let text_rows = if top <= last {
        rows_between(top, last, rows, cache) + 1
    } else {
        0
    };
    let cursor = cursor_row(cursor, text, cache);
    let cursor_rows = if top <= cursor {
        rows_between(top, cursor, rows, cache) + screen.margin() + 1
    } else {
        0
    };
    let spare = rows.saturating_sub(text_rows.max(cursor_rows)).min(grown);
    if spare == 0 {
        return scroll;
    }
    Scroll {
        top: up(top, spare, cache),
        ..scroll
    }
}

/// カーソルの行を置く所（Vim の `zt` `zz` `zb`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Top,
    Center,
    Bottom,
}

/// カーソル（テキストの頭からのバイトの位置 `cursor`）の行を、画面の上・真ん中・下に置くスクロール位置。上下に
/// [`Screen::margin`] の画面の行を空ける。折り返した行は、行の全部の画面の行を 1 つとして置く。真ん中は、割り
/// 切れなければ下側を 1 つ多く残す（10 の画面の行に 1 行なら、上に 4、下に 5。Neovim と同じ）。横に送った量は
/// 変えない。測っていない行は、画面の行 1 つと数える
#[must_use]
pub fn place<T: TextSource + ?Sized>(
    scroll: Scroll,
    cursor: usize,
    placement: Placement,
    text: &T,
    screen: &Screen,
    cache: &LayoutCache,
) -> Scroll {
    let line = text.line_of(cursor);
    let rows = screen.rows();
    let line_rows = cache.row_count(line);
    let above = match placement {
        Placement::Top => screen.margin(),
        Placement::Center => rows.saturating_sub(line_rows + 1) / 2,
        Placement::Bottom => rows.saturating_sub(screen.margin() + line_rows),
    };
    Scroll {
        top: up(LineRow { line, row: 0 }, above, cache),
        ..scroll
    }
}

fn follow_top(top: LineRow, cursor: LineRow, screen: &Screen, cache: &LayoutCache) -> LineRow {
    let rows = screen.rows();
    let margin = screen.margin();
    let top = clamped(top, cache);
    if cursor < top {
        return up(cursor, margin, cache);
    }
    let below_top = rows_between(top, cursor, rows, cache);
    if below_top < margin {
        up(cursor, margin, cache)
    } else if below_top + margin >= rows {
        up(cursor, rows - 1 - margin, cache)
    } else {
        top
    }
}

/// `from` から `to`（`from` 以後）までの画面の行の数。`limit` を超えたら数えるのをやめる（`limit` より大きい数を返す）
pub(crate) fn rows_between(from: LineRow, to: LineRow, limit: usize, cache: &LayoutCache) -> usize {
    let mut count = 0;
    let mut at = from;
    while at.line < to.line {
        count += cache.row_count(at.line).saturating_sub(at.row);
        if count > limit {
            return count;
        }
        at = LineRow {
            line: at.line + 1,
            row: 0,
        };
    }
    count + to.row.saturating_sub(at.row)
}

/// `at` から `count` 画面の行だけ上（テキストの頭より上へは行かない）
pub(crate) fn up(at: LineRow, count: usize, cache: &LayoutCache) -> LineRow {
    let LineRow { mut line, mut row } = at;
    let mut count = count;
    while count > row {
        if line == 0 {
            return LineRow::default();
        }
        count -= row + 1;
        line -= 1;
        row = cache.row_count(line) - 1;
    }
    LineRow {
        line,
        row: row - count,
    }
}

/// `at` から `count` 画面の行だけ下（`last` より下へは行かない）
fn down(at: LineRow, count: usize, last: LineRow, cache: &LayoutCache) -> LineRow {
    let LineRow { mut line, mut row } = at;
    let mut count = count;
    loop {
        let rest = cache.row_count(line) - 1 - row;
        if count <= rest {
            return LineRow {
                line,
                row: row + count,
            }
            .min(last);
        }
        count -= rest + 1;
        line += 1;
        row = 0;
        if line > last.line {
            return last;
        }
    }
}

fn follow_left(
    left: Left,
    line: usize,
    offset: usize,
    screen: &Screen,
    cache: &LayoutCache,
) -> Left {
    let Some(layout) = cache.line(line) else {
        return left;
    };
    let x = layout.x_of(offset);
    let right = if offset >= layout.len() {
        x + f64::from(screen.space_width)
    } else {
        layout.right_of(offset)
    };
    let edge = left.edge(cache, screen);
    let width = f64::from(screen.width);
    // 見えている（画面より広い書記素は、左端が画面の左端にあれば見えているとみなす）
    let visible = x >= edge && (right <= edge + width || (right - x > width && x <= edge));
    if visible {
        return left;
    }
    let edge = if x < edge || right - x > width {
        x
    } else {
        right - width
    };
    // カーソルのあるかたまりから数える
    let chunk = layout.chunk_at_x(x);
    Left {
        line,
        chunk,
        x: edge - layout.chunk_x(chunk),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! テストで使う画面

    use super::*;
    use crate::layout::positions::measured::CELL;

    /// 幅 20 マス・高さ `rows` 行の画面（1 マス 10 px、行の高さ 20 px、余白 3）
    pub(crate) fn screen(rows: u16, soft_wrap: SoftWrap) -> Screen {
        Screen {
            width: 20.0 * CELL,
            height: f32::from(rows) * 20.0,
            line_height: 20.0,
            space_width: CELL,
            soft_wrap,
            tab_width: TabWidth::DEFAULT,
            scroll_margin: 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::testing::screen;
    use super::*;
    use crate::layout::cache::testing::measure;
    use crate::text::{Edit, RopeText, Selections, StringText, TextBuffer, TextChanges};

    fn lines(count: usize) -> StringText {
        StringText::new("x\n".repeat(count))
    }

    /// 下へ送ると、いちばん上が画面の行の数だけ下がる。テキストの頭より上と、最後の行より下へは行かない
    #[test]
    fn scrolling_down_stops_at_the_last_line() {
        let text = lines(10);
        let cache = LayoutCache::default();
        assert_eq!(
            top(0).down(3, text.line_count(), &cache).top,
            LineRow { line: 3, row: 0 }
        );
        assert_eq!(
            top(3).down(-2, text.line_count(), &cache).top,
            LineRow { line: 1, row: 0 }
        );
        assert_eq!(
            top(1).down(-5, text.line_count(), &cache).top,
            LineRow::default()
        );
        // 10 行と、最後の改行のあとの空の行
        assert_eq!(
            top(8).down(100, text.line_count(), &cache).top,
            LineRow { line: 10, row: 0 }
        );
    }

    /// 折り返した行の中の画面の行も 1 つずつ数える
    #[test]
    fn scrolling_down_counts_wrapped_rows() {
        let text = StringText::new(format!("{}\nb\nc", "a".repeat(45)));
        let screen = screen(5, SoftWrap::On);
        let mut cache = LayoutCache::default();
        measure(&mut cache, 0, &"a".repeat(45), &screen);
        assert_eq!(
            top(0).down(2, text.line_count(), &cache).top,
            LineRow { line: 0, row: 2 }
        );
        assert_eq!(
            top(0).down(4, text.line_count(), &cache).top,
            LineRow { line: 2, row: 0 }
        );
        assert_eq!(
            top(2).down(-2, text.line_count(), &cache).top,
            LineRow { line: 0, row: 2 }
        );
    }

    /// 横に送るのは、行の頭から、覚えている行のいちばん右の端が画面の右端に来る所まで
    #[test]
    fn scrolling_right_stays_within_the_widest_line() {
        let screen = screen(5, SoftWrap::Off);
        let mut cache = LayoutCache::default();
        measure(&mut cache, 0, &"a".repeat(30), &screen);
        let edge = |scroll: Scroll| scroll.left.edge(&cache, &screen);
        assert_eq!(edge(top(0).right(50.0, &screen, &cache)), 50.0);
        // 30 マスと空白 1 つ分が 20 マスの画面に収まる所
        assert_eq!(edge(top(0).right(500.0, &screen, &cache)), 110.0);
        assert_eq!(edge(top(0).right(-5.0, &screen, &cache)), 0.0);
        // 折り返すときは送らない
        let wrapped = Screen {
            soft_wrap: SoftWrap::On,
            ..screen
        };
        assert_eq!(top(0).right(50.0, &wrapped, &cache), top(0));
    }

    /// ホイールの端数は、画面の行に満ちるまでためる
    #[test]
    fn the_wheel_keeps_the_rest_of_a_row() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.rows(15.0, 20.0), 0);
        assert_eq!(wheel.rows(15.0, 20.0), 1);
        assert_eq!(wheel.rows(-50.0, 20.0), -2);
        assert_eq!(wheel.rows(f32::NAN, 20.0), 0);
    }

    fn top(line: usize) -> Scroll {
        Scroll {
            top: LineRow { line, row: 0 },
            ..Scroll::default()
        }
    }

    /// `zt` `zz` `zb`: カーソルの行を、余白（3）を空けて上・真ん中・下に置く。頭より上へは行かない
    #[test]
    fn placing_the_cursor_line_leaves_the_margin() {
        let text = lines(100);
        let screen = screen(10, SoftWrap::On);
        let cache = LayoutCache::default();
        let cursor = text.line_start(50);
        let at =
            |placement| place(Scroll::default(), cursor, placement, &text, &screen, &cache).top;
        assert_eq!(at(Placement::Top), LineRow { line: 47, row: 0 });
        assert_eq!(at(Placement::Center), LineRow { line: 46, row: 0 });
        assert_eq!(at(Placement::Bottom), LineRow { line: 44, row: 0 });
        let near_top = text.line_start(1);
        let top = place(
            Scroll::default(),
            near_top,
            Placement::Bottom,
            &text,
            &screen,
            &cache,
        );
        assert_eq!(top.top, LineRow::default());
    }

    /// 折り返した行は、行の全部の画面の行を 1 つとして下に置く
    #[test]
    fn placing_a_wrapped_line_at_the_bottom_shows_all_its_rows() {
        let text = StringText::new(format!("{}{}\nb", "x\n".repeat(20), "a".repeat(45)));
        let screen = screen(10, SoftWrap::On);
        let mut cache = LayoutCache::default();
        measure(&mut cache, 20, &"a".repeat(45), &screen);
        let cursor = text.line_start(20);
        let scroll = place(
            Scroll::default(),
            cursor,
            Placement::Bottom,
            &text,
            &screen,
            &cache,
        );
        // 3 つの画面の行と、下の余白 3 で、上に 4
        assert_eq!(scroll.top, LineRow { line: 16, row: 0 });
    }

    /// 行 `line` の頭にカーソルを置いて動かした、いちばん上の行（どの行も画面の行 1 つ）
    fn followed_line(scroll_top: usize, rows: u16, line: usize) -> usize {
        let text = lines(400);
        let cursor = text.line_start(line);
        let scroll = follow(
            top(scroll_top),
            cursor,
            &text,
            &screen(rows, SoftWrap::On),
            &LayoutCache::default(),
        );
        assert_eq!(scroll.top.row, 0);
        scroll.top.line
    }

    #[test]
    fn the_margin_is_three_rows_unless_the_screen_is_low() {
        let margin = |rows| screen(rows, SoftWrap::On).margin();
        assert_eq!(margin(46), 3);
        assert_eq!(margin(7), 3);
        assert_eq!(margin(6), 2);
        assert_eq!(margin(2), 0);
        assert_eq!(margin(0), 0);
    }

    /// 下の端で欠けた画面の行は、全部見えている数に入れない
    #[test]
    fn rows_cut_at_the_bottom_are_not_counted() {
        let screen = Screen {
            height: 46.8 * 20.0,
            ..screen(1, SoftWrap::On)
        };
        assert_eq!((screen.rows(), screen.visible_rows()), (46, 47));
        let exact = Screen {
            height: 46.0 * 20.0,
            ..screen
        };
        assert_eq!((exact.rows(), exact.visible_rows()), (46, 46));
    }

    #[test]
    fn following_moves_only_as_far_as_the_margin_needs() {
        // 上下に 3 行空いていれば動かさない
        assert_eq!(followed_line(10, 46, 13), 10);
        assert_eq!(followed_line(10, 46, 52), 10);
        // 下の余白がちょうど 3 行になる所まで
        assert_eq!(followed_line(10, 46, 53), 11);
        // 上の余白がちょうど 3 行になる所まで。テキストの頭の近くでは頭まで
        assert_eq!(followed_line(10, 46, 12), 9);
        assert_eq!(followed_line(10, 46, 1), 0);
        // 低い画面では余白を抑えて、カーソルを真ん中に
        assert_eq!(followed_line(0, 5, 10), 8);
    }

    /// テキストの終わりでも、最後の行の下の空きを使って余白を空ける
    #[test]
    fn the_margin_below_the_last_line_uses_the_space_after_it() {
        let text = lines(20);
        let scroll = follow(
            top(0),
            text.len(),
            &text,
            &screen(10, SoftWrap::On),
            &LayoutCache::default(),
        );
        assert_eq!(scroll.top.line, 14);
    }

    /// 折り返した行は、測った画面の行の数で数える。いちばん上は行の途中の画面の行にもなる
    #[test]
    fn wrapped_lines_count_their_screen_rows() {
        let text = StringText::new(format!("{}\n{}\nend", "a".repeat(100), "b".repeat(30)));
        let screen = screen(4, SoftWrap::On);
        let mut cache = LayoutCache::default();
        // 1 行目は 20 マスずつ 5 つの画面の行、2 行目は 2 つ
        measure(&mut cache, 0, &"a".repeat(100), &screen);
        measure(&mut cache, 1, &"b".repeat(30), &screen);
        // 3 行目の頭: 下に 1 行の余白（4 行の画面）。上に 2 画面の行
        let scroll = follow(top(0), text.line_start(2), &text, &screen, &cache);
        assert_eq!(scroll.top, LineRow { line: 1, row: 0 });
        // 1 行目の 4 つ目の画面の行（80 バイト目）へ戻る
        let scroll = follow(scroll, 80, &text, &screen, &cache);
        assert_eq!(scroll.top, LineRow { line: 0, row: 3 });
    }

    /// 折り返さないとき、カーソルが左右の外にあれば、見える所まで横に送る
    #[test]
    fn following_scrolls_sideways_without_wrapping() {
        let long = "a".repeat(100);
        let text = StringText::new(&long);
        let screen = screen(4, SoftWrap::Off);
        let mut cache = LayoutCache::default();
        measure(&mut cache, 0, &long, &screen);
        let scroll = follow(Scroll::default(), 50, &text, &screen, &cache);
        // 50 バイト目の右端（510 px）が、幅 200 px の右端に来る
        assert_eq!(scroll.left.x, 310.0);
        // 見えていれば動かさない
        assert_eq!(follow(scroll, 40, &text, &screen, &cache), scroll);
        // 左の外なら、左端に来る
        assert_eq!(follow(scroll, 10, &text, &screen, &cache).left.x, 100.0);
        // 行の終わりは空白 1 つの幅
        assert_eq!(follow(scroll, 100, &text, &screen, &cache).left.x, 810.0);
    }

    /// 長い行の中では、横に送った量を、カーソルのあるかたまりから数える
    #[test]
    fn following_inside_a_long_line_counts_from_the_cursor_chunk() {
        use crate::layout::cache::Piece;
        use crate::layout::cache::testing::measure_piece;
        let long = "a".repeat(5000);
        let text = StringText::new(long.clone());
        let screen = Screen {
            space_width: 5.0,
            ..screen(4, SoftWrap::Off)
        };
        let mut cache = LayoutCache::default();
        let chunk = Piece::chunk(0, 3, 3072, 5000, long[3072..4096].to_string());
        measure_piece(&mut cache, &chunk, &screen);
        let scroll = follow(Scroll::default(), 3100, &text, &screen, &cache);
        // かたまり 3 の頭は 3 × 1,024 × 5 px と見積もる。29 バイト目の右端（290 px）が画面の右端（200 px）
        assert_eq!(
            scroll.left,
            Left {
                line: 0,
                chunk: 3,
                x: 90.0
            }
        );
        assert_eq!(scroll.left.edge(&cache, &screen), 15360.0 + 90.0);
        // 前のかたまりを測って見積もりが変わっても、かたまりの中の位置は変わらない
        let before = Piece::chunk(0, 2, 2048, 5000, long[2048..3072].to_string());
        measure_piece(&mut cache, &before, &screen);
        assert_eq!(follow(scroll, 3100, &text, &screen, &cache), scroll);
        assert_eq!(scroll.left.edge(&cache, &screen), 20480.0 + 90.0);
    }

    /// いちばん上が行 `line` の画面の行 `row`、横に送った量の基準が行 `left` のスクロール位置
    fn scrolled(line: usize, row: usize, left: usize) -> Scroll {
        Scroll {
            top: LineRow { line, row },
            left: Left {
                line: left,
                chunk: 2,
                x: 5.0,
            },
        }
    }

    fn change(start: usize, old_end: usize, new_end: usize) -> LineChange {
        LineChange {
            start,
            old_end,
            new_end,
        }
    }

    /// 上で行が増えたり減ったりしたら、同じ行を指したままずれる。下で変わっても動かない
    #[test]
    fn lines_added_or_removed_above_move_the_scroll() {
        assert_eq!(scrolled(5, 1, 6).edited(change(2, 3, 5)), scrolled(7, 1, 8));
        assert_eq!(scrolled(5, 1, 6).edited(change(0, 3, 1)), scrolled(3, 1, 4));
        assert_eq!(scrolled(5, 1, 6).edited(change(7, 8, 9)), scrolled(5, 1, 6));
    }

    /// いちばん上の行の中身が変わったら、同じ番号の行に残る（画面の行もそのまま）
    #[test]
    fn an_edited_top_line_stays_where_it_is() {
        assert_eq!(scrolled(5, 2, 5).edited(change(5, 6, 6)), scrolled(5, 2, 5));
        assert_eq!(scrolled(5, 2, 5).edited(change(4, 6, 7)), scrolled(5, 2, 5));
    }

    /// いちばん上の行が消えたら、変わった所の最後の行の頭。変わった所の行が全部消えたなら、その次の行の頭
    #[test]
    fn a_removed_top_line_falls_back_to_the_nearest_line() {
        assert_eq!(scrolled(7, 2, 7).edited(change(5, 8, 6)), scrolled(5, 0, 5));
        assert_eq!(scrolled(7, 2, 7).edited(change(5, 8, 5)), scrolled(5, 0, 5));
    }

    /// 本文の型の変更から: いちばん上より前の行を割ったら、1 行下へずれる
    #[test]
    fn a_text_change_above_moves_the_scroll_down() {
        let mut buffer = TextBuffer::new(RopeText::new(&"a\n".repeat(10)), &Selections::cursor(0));
        buffer
            .edit(vec![Edit::new(4..4, "\n")], &Selections::cursor(0))
            .unwrap();
        let changes = match buffer.take_changes() {
            TextChanges::Each(changes) => changes,
            TextChanges::All => Vec::new(),
        };
        assert_eq!(changes.len(), 1);
        let scroll = changes.iter().fold(scrolled(5, 1, 5), |scroll, change| {
            scroll.edited(LineChange::of(change))
        });
        assert_eq!(scroll, scrolled(6, 1, 6));
        assert_eq!(buffer.text().line(6), "a");
    }

    /// カーソルの画面の行の上と下に、全部見えている画面の行を数える。画面の外と、下の端で欠けた画面の行は見えていない
    #[test]
    fn the_sight_counts_the_rows_around_the_cursor() {
        let text = lines(100);
        let screen = screen(10, SoftWrap::On);
        let cache = LayoutCache::default();
        let at = |line| sight(top(10), text.line_start(line), &text, &screen, &cache);
        assert_eq!(at(12), Sight::Shown { above: 2, below: 7 });
        assert_eq!(at(19), Sight::Shown { above: 9, below: 0 });
        assert_eq!(at(9), Sight::Hidden);
        assert_eq!(at(20), Sight::Hidden);
        let cut = Screen {
            height: 9.5 * 20.0,
            ..screen
        };
        assert_eq!(
            sight(top(10), text.line_start(19), &text, &cut, &cache),
            Sight::Hidden
        );
    }

    /// 前に描いたときの画面 `before` と、そのときのカーソルの見え方 `seen` から、画面 `screen` に変わったあとの
    /// いちばん上（`lines` 行を描く）
    fn resized_top(
        scroll: Scroll,
        (before, seen, fit): (Screen, Sight, Fit),
        cursor: usize,
        text: &StringText,
        screen: &Screen,
        cache: &LayoutCache,
    ) -> LineRow {
        let resize = Resize { before, seen, fit };
        let lines = text.line_count() - 1;
        resized(scroll, &resize, cursor, lines, text, screen, cache).top
    }

    /// 低くして、見えていたカーソルが下の端の外へ出たら、下に余白を空けて見せ直す
    #[test]
    fn lowering_the_screen_shows_a_cursor_that_was_in_view_again() {
        let text = lines(100);
        let cache = LayoutCache::default();
        let cursor = text.line_start(26);
        let seen = Sight::Shown {
            above: 16,
            below: 3,
        };
        let now = screen(10, SoftWrap::On);
        let moved = resized_top(
            top(10),
            (screen(20, SoftWrap::On), seen, Fit::Skip),
            cursor,
            &text,
            &now,
            &cache,
        );
        assert_eq!(moved, LineRow { line: 20, row: 0 });
    }

    /// 前に見えていなかったカーソル（ホイールで外へ出した）は、低くしても見せ直さない。大きさが変わっていなければ、
    /// カーソルが外れていても動かさない
    #[test]
    fn resizing_leaves_a_cursor_that_was_out_of_view() {
        let text = lines(100);
        let cache = LayoutCache::default();
        let cursor = text.line_start(26);
        let now = screen(10, SoftWrap::On);
        let hidden = (screen(20, SoftWrap::On), Sight::Hidden, Fit::Skip);
        assert_eq!(
            resized_top(top(0), hidden, cursor, &text, &now, &cache),
            LineRow::default()
        );
        let seen = Sight::Shown { above: 6, below: 3 };
        let same = (now, seen, Fit::Requested);
        assert_eq!(
            resized_top(top(0), same, cursor, &text, &now, &cache),
            LineRow::default()
        );
    }

    /// 前から足りなかった余白（ホイールでカーソルをいちばん上に置いた）は、狭まらなければ、そのためには動かさない
    #[test]
    fn resizing_keeps_a_margin_that_was_already_short() {
        let text = lines(100);
        let cache = LayoutCache::default();
        let cursor = text.line_start(10);
        let seen = Sight::Shown {
            above: 0,
            below: 19,
        };
        let now = screen(18, SoftWrap::On);
        let moved = resized_top(
            top(10),
            (screen(20, SoftWrap::On), seen, Fit::Skip),
            cursor,
            &text,
            &now,
            &cache,
        );
        assert_eq!(moved, LineRow { line: 10, row: 0 });
    }

    /// 狭めて折り返しが増え、カーソルが下の端の外へ押し出されたら、画面の行で数えて下に余白を空けて見せ直す
    #[test]
    fn narrowing_the_screen_shows_a_cursor_pushed_down_by_wrapping() {
        let text = StringText::new(format!("{}\n", "a".repeat(30)).repeat(30));
        let now = screen(10, SoftWrap::On);
        let mut cache = LayoutCache::default();
        // 幅 20 マスの画面では、どの行も 2 つの画面の行
        for line in 0..=6 {
            measure(&mut cache, line, &"a".repeat(30), &now);
        }
        let before = Screen {
            width: now.width * 2.0,
            ..now
        };
        let seen = Sight::Shown { above: 6, below: 3 };
        let cursor = text.line_start(6);
        let moved = resized_top(
            top(0),
            (before, seen, Fit::Skip),
            cursor,
            &text,
            &now,
            &cache,
        );
        assert_eq!(moved, LineRow { line: 3, row: 0 });
    }

    /// 折り返さないときに低くして見せ直しても、横には動かさない
    #[test]
    fn showing_the_cursor_again_after_resizing_does_not_scroll_sideways() {
        let long = "a".repeat(100);
        let text = StringText::new(format!("{long}\n").repeat(30));
        let now = screen(10, SoftWrap::Off);
        let mut cache = LayoutCache::default();
        measure(&mut cache, 26, &long, &now);
        let seen = Sight::Shown {
            above: 16,
            below: 3,
        };
        let resize = Resize {
            before: screen(20, SoftWrap::Off),
            seen,
            fit: Fit::Skip,
        };
        // カーソルは 26 行目の 50 バイト目（左右の外）
        let cursor = text.line_start(26) + 50;
        let lines = text.line_count() - 1;
        let moved = resized(top(10), &resize, cursor, lines, &text, &now, &cache);
        assert_eq!(moved.top, LineRow { line: 20, row: 0 });
        assert_eq!(moved.left, Left::default());
    }

    /// 詰めるよう頼まれて（検索バーを閉じた）高くなったら、最後の行より下の空きのうち、カーソルの下の余白より余分な
    /// 所を、高くなった画面の行の数まで上へ戻して詰める。テキストの頭より上へは行かない。頼まれていなければ詰めない
    #[test]
    fn a_taller_screen_fits_the_space_below_the_last_line() {
        let text = lines(20);
        let cache = LayoutCache::default();
        let cursor = text.line_start(19);
        let now = screen(10, SoftWrap::On);
        let seen = Sight::Shown { above: 3, below: 3 };
        let fit = |rows, fit| {
            resized_top(
                top(16),
                (screen(rows, SoftWrap::On), seen, fit),
                cursor,
                &text,
                &now,
                &cache,
            )
            .line
        };
        assert_eq!(fit(7, Fit::Requested), 13);
        assert_eq!(fit(9, Fit::Requested), 15);
        assert_eq!(fit(7, Fit::Skip), 16);
        let short = lines(8);
        let at_head = resized_top(
            top(3),
            (screen(8, SoftWrap::On), seen, Fit::Requested),
            short.line_start(7),
            &short,
            &screen(20, SoftWrap::On),
            &cache,
        );
        assert_eq!(at_head, LineRow::default());
    }

    /// 本文の途中では、最後の行より下に空きがないので詰めない
    #[test]
    fn a_taller_screen_in_the_middle_of_the_text_does_not_move() {
        let text = lines(100);
        let cache = LayoutCache::default();
        let seen = Sight::Shown { above: 6, below: 3 };
        let moved = resized_top(
            top(44),
            (screen(10, SoftWrap::On), seen, Fit::Requested),
            text.line_start(50),
            &text,
            &screen(13, SoftWrap::On),
            &cache,
        );
        assert_eq!(moved, LineRow { line: 44, row: 0 });
    }

    fn wrapped_text() -> impl Strategy<Value = Vec<usize>> {
        proptest::collection::vec(0usize..70, 1..40)
    }

    fn measured(widths: &[usize], screen: &Screen) -> (StringText, LayoutCache) {
        let lines: Vec<String> = widths.iter().map(|&width| "a".repeat(width)).collect();
        let mut cache = LayoutCache::default();
        for (line, text) in lines.iter().enumerate() {
            if line % 3 != 1 {
                measure(&mut cache, line, text, screen);
            }
        }
        (StringText::new(lines.join("\n")), cache)
    }

    proptest! {
        /// 動かしたあと、カーソルの画面の行は見えていて、上下に余白がある（上はテキストの頭まで）
        #[test]
        fn the_cursor_is_visible_after_following(
            widths in wrapped_text(),
            rows in 1u16..12,
            top_line in 0usize..40,
            top_row in 0usize..4,
            cursor in 0usize..3000,
        ) {
            let screen = screen(rows, SoftWrap::On);
            let (text, cache) = measured(&widths, &screen);
            let cursor = cursor % (text.len() + 1);
            let start = Scroll { top: LineRow { line: top_line % widths.len(), row: top_row }, ..Scroll::default() };
            let scroll = follow(start, cursor, &text, &screen, &cache);
            let line = text.line_of(cursor);
            let row = cache.line(line).map_or(0, |layout| layout.row_of(cursor - text.line_start(line)));
            let at = LineRow { line, row };
            prop_assert!(scroll.top <= at, "{scroll:?} {at:?}");
            let above = rows_between(scroll.top, at, screen.rows(), &cache);
            let margin = screen.margin();
            prop_assert!(above + margin < screen.rows(), "{scroll:?} {at:?} {above}");
            prop_assert!(above >= margin || scroll.top == LineRow::default(), "{scroll:?} {at:?}");
        }

        /// もう余白をとって見えているなら、動かさない
        #[test]
        fn a_visible_cursor_does_not_move_the_screen(
            widths in wrapped_text(),
            rows in 1u16..12,
            cursor in 0usize..3000,
        ) {
            let screen = screen(rows, SoftWrap::On);
            let (text, cache) = measured(&widths, &screen);
            let cursor = cursor % (text.len() + 1);
            let once = follow(Scroll::default(), cursor, &text, &screen, &cache);
            prop_assert_eq!(follow(once, cursor, &text, &screen, &cache), once);
        }

        /// 折り返さないとき、動かしたあとカーソルの書記素は左右に見えている。もう見えていれば動かさない
        #[test]
        fn the_cursor_is_visible_sideways_after_following(
            width in 0usize..300,
            cursor in 0usize..300,
            left in 0.0f64..3000.0,
        ) {
            let line = "a".repeat(width);
            let text = StringText::new(&line);
            let screen = screen(3, SoftWrap::Off);
            let mut cache = LayoutCache::default();
            measure(&mut cache, 0, &line, &screen);
            let cursor = cursor.min(width);
            let start = Scroll { left: Left { x: left, ..Left::default() }, ..Scroll::default() };
            let scroll = follow(start, cursor, &text, &screen, &cache);
            let x = 10.0 * as_f64(cursor);
            prop_assert!(scroll.left.x <= x && x + 10.0 <= scroll.left.x + 200.0, "{scroll:?}");
            prop_assert_eq!(follow(scroll, cursor, &text, &screen, &cache), scroll);
        }
    }
}
