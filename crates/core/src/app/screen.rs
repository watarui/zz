//! 本文の見えている所（[`Screen`]。段で数える）と、カーソルの上下に残す余白（[`scroll_margin`]）の計算。
//!
//! 段は、折り返したあとの画面の行。見えている所をエディタコンポーネントから読むのは Shell（`editor::screen_of`）で、
//! ここは段の数だけの算術。Vim のスクロールの余白（`Viewport::scroll_margin`）も、Shell がここの [`scroll_margin`]
//! で決めて渡す。

use std::ops::Range;

/// カーソルの上下に残す段の数（Vim の 'scrolloff'）。キーでカーソルを動かしたあと・検索バーで一致へ動いたり
/// 置き換えたりしたあと・元に戻したあと・差分の一覧で変更へ動いたあと・同じ語を選ぶ（Cmd-D）で出現を足したあと・
/// `zz file:line` で行を指して開いたあとに、zz がこの段の数を空けてスクロールする（Shell の `DocumentView::reveal`）。
/// マウス・ホイール・表表示・スクロールだけの頼みでは空けない。Vim の `zt` `Ctrl-E` なども同じ数を空ける
/// （[`crate::vim::Viewport::scroll_margin`]）。画面が低ければ [`scroll_margin`] で抑える。
///
/// ファイルの終わりでも、最後の行の下の空き（エディタコンポーネントが最後の行より下までスクロールさせる所）を
/// 使って空ける。Neovim は最後の行より下へはスクロールしないので、そこは違う（利用者が決めた）
/// （[`Screen::fitted_top`]。Shell の `LayoutWatch`）
pub const SCROLL_MARGIN: usize = 3;

/// 全部見えている段の数が `rows` の画面で、カーソルの上下に残す段の数。カーソルの段と上下の余白が画面に
/// 収まるよう、`(rows - 1) / 2` までに抑える（低い画面ではカーソルが真ん中に来る）
#[must_use]
pub fn scroll_margin(rows: usize) -> usize {
    SCROLL_MARGIN.min(rows.saturating_sub(1) / 2)
}

/// 段の端数を、欠けていないとみなす幅（エディタコンポーネントの位置は f32 を通るので、ぴったりにならない）
const ROW_SLACK: f64 = 1e-3;

/// 本文の見えている所。段（折り返したあとの画面の行）の数で数える
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// 一番上に見えている位置（文書の頭からの段の数。端数があれば、一番上の段は上の端で欠けている）
    top: f64,
    /// 見えている高さ（段の数。端数は下の端で欠けた段）
    height: f64,
}

impl Screen {
    /// 一番上に見えている位置 `top` と、見えている高さ `height`（どちらも段の数）の見えている所
    #[must_use]
    pub const fn new(top: f64, height: f64) -> Self {
        Self { top, height }
    }

    /// 一番上に見えている位置（文書の頭からの段の数）
    #[must_use]
    pub const fn top(&self) -> f64 {
        self.top
    }

    /// 見えている高さ（段の数）
    #[must_use]
    pub const fn height(&self) -> f64 {
        self.height
    }

    /// 全部見えている段の数（端で欠けた段は数えない。少なくとも 1）
    #[must_use]
    pub fn rows(&self) -> usize {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "画面の高さを行の高さで割った段の数は小さい正の数"
        )]
        let rows = (self.height + ROW_SLACK).floor().max(1.0) as usize;
        rows
    }

    /// 全部見えている段（0 始まり。上下の端で欠けた段は含まない）
    #[must_use]
    pub fn full_rows(&self) -> Range<usize> {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "段の番号は小さい正の数"
        )]
        let range = (self.top - ROW_SLACK).ceil().max(0.0) as usize
            ..(self.top + self.height + ROW_SLACK).floor().max(0.0) as usize;
        range
    }

    /// カーソルの段 `row` の上下に [`scroll_margin`] の段が全部見えるよう動かすなら、新しい一番上の段。
    /// 今の位置で空いていれば `None`（動かさない）。
    ///
    /// 動かすときは、足りない側の余白がちょうどになる所まで（下へなら一番下の余白が、上へなら一番上の余白が
    /// ちょうど）。一番上は段の頭にそろえる（`zt` `Ctrl-E` と同じく、一番上の段を欠けさせない）。
    /// 文書の頭より上・最後の行の下の空きより下へは、エディタコンポーネントが止める
    #[must_use]
    pub fn revealed_top(&self, row: usize) -> Option<usize> {
        let rows = self.rows();
        let margin = scroll_margin(rows);
        let full = self.full_rows();
        // 上: `row - margin` の段から見えている
        let highest = row.saturating_sub(margin);
        if full.start > highest {
            return Some(highest);
        }
        // 下: `row + margin` の段まで見えている
        let bottom = row + margin + 1;
        if full.end < bottom {
            return Some(bottom.saturating_sub(rows));
        }
        None
    }

    /// 最後の段（文書の `text_rows` 段の最後）より下の空きのうち、カーソルの段 `row` の下の [`scroll_margin`] の段を
    /// 除いた余分な空きを詰めるなら、新しい一番上の段。余分な空きがなければ `None`（動かさない）。
    ///
    /// 上へ戻すだけで、下へは動かさない。戻すのは、一番下に最後の段かカーソルの下の余白の終わり（遠い方）が来る所か、
    /// ファイルの頭まで。頭まで戻ったら、上には余白を空けない（[`Self::revealed_top`] と同じ。Vim の 'scrolloff' も、
    /// 見えている一番上がテキストの頭なら上には残さない）。
    ///
    /// 戻すのは、本文が高くなって増えた `grown` 段までにする（それより前からあった空きは、利用者がホイールで
    /// 自分で空けたものなので残す）。高くなった分は段の端数を含むので、近い段の頭にそろえる。どれだけでも戻して
    /// よいときは `f64::INFINITY`
    #[must_use]
    pub fn fitted_top(&self, row: usize, text_rows: usize, grown: f64) -> Option<usize> {
        let rows = self.rows();
        let bottom = text_rows.max(row + scroll_margin(rows) + 1);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "段の番号は小さい正の数（負なら 0 に、無限大は max で 0 に）"
        )]
        let lowest = (self.top - grown).round().max(0.0) as usize;
        let top = bottom.saturating_sub(rows).max(lowest);
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        let higher = (top as f64) < self.top - ROW_SLACK;
        higher.then_some(top)
    }

    /// 一番上を段 `top` の頭にそろえて、同じ高さで見る所
    #[must_use]
    pub fn scrolled_to(self, top: usize) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        let top = top as f64;
        Self { top, ..self }
    }

    /// 見せ方 `how` で、カーソルの段 `row` を見せるときの新しい一番上の段（`text_rows` は文書の段の数、`grown` は
    /// 本文が高くなって増えた段の数）。今の位置のままでよければ `None`
    #[must_use]
    pub fn settled_top(
        &self,
        row: usize,
        text_rows: usize,
        how: Reveal,
        grown: f64,
    ) -> Option<usize> {
        match how {
            Reveal::Margin => self.revealed_top(row),
            Reveal::Fit => self.fitted_top(row, text_rows, grown),
        }
    }
}

/// 位置をどう見せるか（[`Screen::settled_top`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    /// 位置の段の上下に [`scroll_margin`] の段を空ける（[`Screen::revealed_top`]）
    Margin,
    /// 最後の行より下の余分な空きを、本文が高くなった分まで詰めるだけ（位置の段の下の余白は残す。
    /// [`Screen::fitted_top`]）
    Fit,
}

/// カーソルの段がどう見えているか（Shell の `LayoutWatch` が前の描画のものを覚える）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sight {
    /// 見えていない（上下の端で欠けている・ホイールで外へ出した）か、まだ配置していない
    #[default]
    Hidden,
    /// 全部見えている。その上と下に全部見えている段の数
    Shown {
        /// カーソルの段の上に全部見えている段の数
        above: usize,
        /// カーソルの段の下に全部見えている段の数
        below: usize,
    },
}

impl Sight {
    /// 見えている所 `screen` で、カーソルの段 `row` がどう見えているか
    #[must_use]
    pub fn of(screen: &Screen, row: usize) -> Self {
        let full = screen.full_rows();
        if full.contains(&row) {
            Self::Shown {
                above: row - full.start,
                below: full.end - 1 - row,
            }
        } else {
            Self::Hidden
        }
    }
}

#[cfg(test)]
mod tests;
