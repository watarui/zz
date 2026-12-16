//! 画面の様子: 見えている行と、長い行の折り返しの段。Shell の本文の画面が作り、Vim が読む（`H` `M` `L`・
//! `Ctrl-D`・`gj` `gk`）

use std::ops::RangeInclusive;

use super::cache::LayoutCache;
use super::soft_wrap::ScreenRow;

/// 画面に見えている範囲
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewport {
    /// 見えている行と、行ごとの段の数。Vim の `H` `M` `L` で使う。分からなければ `None`
    pub visible_lines: Option<VisibleLines>,
    /// 1 画面の行数（`Ctrl-D` `Ctrl-F` で使う）
    pub page_lines: usize,
    /// エディタがカーソルの上下に残す行数（Vim の 'scrolloff'）。`Ctrl-E` `Ctrl-Y` `H` `M` `L` でカーソルを
    /// これより端へ置かない（置くとエディタが見える所へスクロールし直す）
    pub scroll_margin: usize,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            visible_lines: None,
            page_lines: 30,
            scroll_margin: 0,
        }
    }
}

/// 見えている行と、行ごとに画面に全部見えている段（折り返したあとの画面の行）の数（[`Viewport::visible_lines`]）。
///
/// エディタはカーソルの上下の余白を段で数えるので、`H` `M` `L` も段で数える（行で数えると、折り返した長い行が
/// 見えているとき、エディタが余白を空けるためにスクロールし直す）。段のある行だけを持つ（畳んで隠れた行は持たない
/// ので、持つ数は見えている段の数までで、畳んだ行の数によらない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleLines {
    /// 段のある行と、その行の全部見えている段の数（上から順に。行は増えていく。空にしない。段の数は 1 以上）
    shown: Vec<(usize, usize)>,
    /// 一番上の行の頭（1 段目）が、上の端より上に隠れているか（折り返した長い行の途中から見えている）
    head_hidden: bool,
}

impl VisibleLines {
    /// 全部見えている段ごとの行（上から順に）から作る（`head_hidden` は一番上の行の頭が隠れているか）。
    /// 前の段より上の行を指す段は、前の段の行に数える。段がなければ `None`
    #[must_use]
    pub fn from_rows(lines: impl IntoIterator<Item = usize>, head_hidden: bool) -> Option<Self> {
        let mut shown: Vec<(usize, usize)> = Vec::new();
        for line in lines {
            match shown.last_mut() {
                Some((last, rows)) if line <= *last => *rows += 1,
                _ => shown.push((line, 1)),
            }
        }
        (!shown.is_empty()).then_some(Self { shown, head_hidden })
    }

    /// どの行も 1 段で、一番上の行の頭が見えている `lines`（逆さなら頭の 1 行）
    #[cfg(test)]
    pub(crate) fn uniform(lines: RangeInclusive<usize>) -> Self {
        let first = *lines.start();
        let last = (*lines.end()).max(first);
        Self {
            shown: (first..=last).map(|line| (line, 1)).collect(),
            head_hidden: false,
        }
    }

    /// 見えている行（両端を含む。間に畳んで隠れた行があることもある）
    #[must_use]
    pub fn lines(&self) -> RangeInclusive<usize> {
        let first = self.shown.first().map_or(0, |&(line, _)| line);
        let last = self.shown.last().map_or(first, |&(line, _)| line);
        first..=last
    }

    /// 段のある行と、その行の全部見えている段の数（上から順に）
    #[must_use]
    pub fn shown(&self) -> &[(usize, usize)] {
        &self.shown
    }

    /// 一番上の行の頭が、上の端より上に隠れているか
    #[must_use]
    pub fn head_hidden(&self) -> bool {
        self.head_hidden
    }

    /// 行 `line` を、見えている行の上下に `margin` 段を残す内側へ寄せる（Vim の `H` `M` `L` の行き先。Neovim の
    /// 'scrolloff' の `cursor_correct`）。余白は、エディタと同じく段（折り返したあとの画面の行）で数える。
    /// 見えている一番上がテキストの頭（1 行目の頭）なら上には残さず、最後の行（`last_line`）が見えていれば下には
    /// 残さない。頭が上の端より上に隠れた一番上の行は、上の余白に数えるだけで、行き先にしない。畳んで隠れた行（段の
    /// ない行）も行き先にせず、その上の段のある行（畳んだ所の頭の行）へ寄せる。
    ///
    /// 行の切れ目で上下に余白を残せる行があれば、その内側へ（Neovim と同じ行）。見えている段が足りなければ、下と上から
    /// 1 行ずつ交互に削って残った所へ寄せる（Neovim と同じ順）。ただし、折り返した長い行が余白にかかって行の切れ目では
    /// 残せないときは、頭の段の上下に余白が残る行へ寄せる（エディタはカーソルの段から余白を数えるので、行の終わりが
    /// 下の余白にかかってもスクロールしない）
    #[must_use]
    pub fn keep_margin(&self, line: usize, last_line: usize, margin: usize) -> usize {
        let shown = self.shown();
        let lines = self.lines();
        let (first, last) = (*lines.start(), *lines.end());
        let rows = |at: usize| shown.get(at).map_or(0, |&(_, rows)| rows);
        // 行き先にできる行（テキストの中にあり、頭が見えている）の番号の範囲（`shown` の何番目か）
        let in_text = shown
            .iter()
            .take_while(|&&(shown_line, _)| shown_line <= last_line)
            .count();
        let low_end = usize::from(self.head_hidden);
        if in_text <= low_end {
            // テキストの後ろだけか、頭の隠れた行だけが見えている
            return shown
                .first()
                .map_or(last_line, |&(shown_line, _)| shown_line.min(last_line));
        }
        let high_end = in_text - 1;
        let above_wanted = if first == 0 && !self.head_hidden {
            0
        } else {
            margin
        };
        let below_wanted = if last >= last_line { 0 } else { margin };
        let (mut low, mut high) = (low_end, high_end);
        // 頭の隠れた一番上の行の段は上の余白に、テキストの後ろの段は下の余白に数える
        let mut above = if self.head_hidden { rows(0) } else { 0 };
        let mut below: usize = (in_text..shown.len()).map(rows).sum();
        while (above < above_wanted || below < below_wanted) && low < high {
            if below < below_wanted && (below <= above || above >= above_wanted) {
                below += rows(high);
                high -= 1;
            } else {
                above += rows(low);
                low += 1;
            }
        }
        // `low`〜`high` 番目の行のうち、行き先に近い行（行き先が畳んで隠れた行なら、その上の段のある行）
        let nearest = |low: usize, high: usize| {
            let at = (low..=high)
                .rev()
                .find(|&at| {
                    shown
                        .get(at)
                        .is_some_and(|&(shown_line, _)| shown_line <= line)
                })
                .unwrap_or(low);
            shown.get(at).map_or(line, |&(shown_line, _)| shown_line)
        };
        if above >= above_wanted && below >= below_wanted {
            return nearest(low, high);
        }
        // 頭の段（見えている段の一番上から数える）の上下に余白が残る行
        let total: usize = shown.iter().map(|&(_, rows)| rows).sum();
        if above_wanted + below_wanted < total {
            let room = above_wanted..=total - 1 - below_wanted;
            let mut head = 0;
            let mut fitting = None::<(usize, usize)>;
            for at in 0..=high_end {
                if at >= low_end && room.contains(&head) {
                    fitting = Some(fitting.map_or((at, at), |(top, _)| (top, at)));
                }
                head += rows(at);
            }
            if let Some((top, bottom)) = fitting {
                return nearest(top, bottom);
            }
        }
        nearest(low, high)
    }
}

/// 行がどの段に折り返されているかを答える（`gj` `gk` が使う）。
///
/// 段はフォントの幅で決まるので、Vim は作れない。表示の計算のキャッシュ（[`LayoutCache`]）が測った行から答える
/// （Shell の本文の画面は、その写しの [`WrappedRows`] を渡す）。trait にしたのは、`gj` が回数分の行だけを、
/// そのとき尋ねるため（全部の行の段を前もって作らない）
pub trait ScreenRows {
    /// `line` 行目（中身は `text`。改行を含まない）の段を、1 段目から順に返す。`text` がその行の今の中身と違う
    /// （`.` やマクロの再生の途中で変えた行）など、分からなければ `None`（折り返していない 1 段の行として扱う）
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>>;
}

/// 表示の計算のキャッシュが、測った行の画面の行を段として答える。測っていない行と、長さが測った行と違う行
/// （`.` やマクロの再生の途中で変えた行）は分からない（`None`）。キャッシュはテキストを持たないので、長さが同じで
/// 中身だけが違う行は見分けない
impl ScreenRows for LayoutCache {
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let layout = self.line(line)?;
        (layout.len() == text.len()).then(|| layout.rows().to_vec())
    }
}

/// 表示の計算のキャッシュが測った行のうち、折り返した行（段が 2 つ以上）の段の写し。画面のないエディタに持たせる
/// （キャッシュは本文の画面が持つので、借りずに写す）。1 段の行は写さない: 答えないとき（`None`）も 1 段の行として
/// 扱うので同じ。答え方は [`LayoutCache`] と同じ（長さが写したときと違う行は分からない）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrappedRows {
    /// 行ごとの、写したときの行の長さ（バイト）と段
    lines: std::collections::BTreeMap<usize, (usize, Vec<ScreenRow>)>,
}

impl WrappedRows {
    /// `cache` が測った行のうち、折り返した行の段を写す
    #[must_use]
    pub fn of(cache: &LayoutCache) -> Self {
        let lines = cache
            .lines()
            .filter(|(_, layout)| layout.rows().len() > 1)
            .map(|(line, layout)| (line, (layout.len(), layout.rows().to_vec())))
            .collect();
        Self { lines }
    }
}

impl ScreenRows for WrappedRows {
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let (len, rows) = self.lines.get(&line)?;
        (*len == text.len()).then(|| rows.clone())
    }
}

/// 長い行を折り返して見せているか
#[derive(Clone, Copy)]
pub enum Wrap<'a> {
    /// 折り返さない（`nowrap`）。`gj` `gk` は `j` `k` と同じ
    Off,
    /// 折り返す。`gj` `gk` は段で動き、段の区切りは渡したものが答える
    On(&'a dyn ScreenRows),
}

impl std::fmt::Debug for Wrap<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("Off"),
            Self::On(_) => f.write_str("On"),
        }
    }
}

#[cfg(test)]
mod tests;
