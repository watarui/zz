//! 変更箇所の印: 行番号の左の帯に出す、足した・変えた・消した行の印。
//!
//! 今のテキストを、比べる相手（HEAD にあれば HEAD の中身、なければ保存済みのファイル）と行で比べ、変更のまとまり
//! 1 つに印を 1 つ付ける（[`marks`]）。足した行と消した行が同じ所にあれば、新しい側の行を全部「変えた」にする
//! （行ごとの対は作らない）。本文も比べる相手も、改行を LF にそろえた UTF-8 で比べるので、改行コードだけ・文字コード
//! だけの変更は印にならない。最後の改行の有無だけが違うときは、最後の行が「変えた」になる（差分のタブと同じ見え方）。
//!
//! 計算は大きさに比例するので、Shell が裏で呼ぶ（上限の時刻を過ぎたら粗い差分で切り上げる。[`COMPUTE_BUDGET`]）。

use std::ops::Range;
use std::time::{Duration, Instant};

use crate::text::TextSource;
use crate::transform::line_diff::{self, LineChange, Precision};

/// 1 回の計算の上限の時間。過ぎたら、比べきれなかった所をまとめて「変えた」にする（Shell が上限の時刻を作る）
pub const COMPUTE_BUDGET: Duration = Duration::from_secs(1);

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
    /// 今のテキスト（`text`）の中のバイトの範囲（帯の装飾に渡す）。
    ///
    /// 足した・変えた行は、最初の行の頭から、続く行の頭まで（最後の行なら終わりまで。改行で終わらない最後の行も
    /// 空にならない）。消した所は空の範囲で、`before` の行の頭（ファイルの終わりなら終わり）。エディタコンポーネントは、
    /// 行の頭の空の範囲をその行の上の境目に、ほかの空の範囲（改行で終わらないテキストの終わり）を最後の行の下の境目に描く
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
}

/// [`marks`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marked {
    /// 位置の昇順。変更のまとまり 1 つに印 1 つで、印どうしの間には変わっていない行が 1 行以上ある
    pub marks: Vec<ChangeMark>,
    /// 粗い差分（上限の時刻を過ぎた）なら、比べきれなかった所は大きな「変えた」になる
    pub precision: Precision,
}

/// 比べる相手 `old` から今のテキスト `new` への変更箇所の印。`deadline` を過ぎたら粗い差分で切り上げる
/// （`None` なら最後まで比べる）。同じテキストなら印はない
#[must_use]
pub fn marks(old: &str, new: &str, deadline: Option<Instant>) -> Marked {
    if old == new {
        return Marked {
            marks: Vec::new(),
            precision: Precision::Exact,
        };
    }
    let diff = line_diff::lines(old, new, deadline);
    let mut folding = Folding::default();
    for change in &diff.changes {
        match change {
            LineChange::Same { new, .. } => {
                folding.close();
                folding.next = *new;
            }
            LineChange::Removed { .. } => folding.open().removed += 1,
            LineChange::Added { new, .. } => {
                folding.open().added += 1;
                folding.next = *new;
            }
        }
    }
    folding.close();
    Marked {
        marks: folding.marks,
        precision: diff.precision,
    }
}

/// 変更のまとまり（変わっていない行で切れる、続けて変わった行）を数えている途中
#[derive(Default)]
struct Folding {
    marks: Vec<ChangeMark>,
    /// 新しい側の次の行（0 始まり。`line_diff` の行番号は 1 始まりなので、読んだ行の番号がそのまま次の行になる）
    next: usize,
    /// 数えているまとまり
    hunk: Option<Hunk>,
}

/// 変更のまとまり 1 つ
struct Hunk {
    /// まとまりの頭の、新しい側の行
    start: usize,
    removed: usize,
    added: usize,
}

impl Folding {
    /// 数えているまとまり（なければ、新しい側の次の行から始める）
    fn open(&mut self) -> &mut Hunk {
        let start = self.next;
        self.hunk.get_or_insert(Hunk {
            start,
            removed: 0,
            added: 0,
        })
    }

    /// まとまりを閉じて印にする: 消しただけなら境目、足しただけなら足した行、両方なら新しい側の行を全部「変えた」
    fn close(&mut self) {
        let Some(Hunk {
            start,
            removed,
            added,
        }) = self.hunk.take()
        else {
            return;
        };
        let lines = start..start + added;
        self.marks.push(match (removed, added) {
            (_, 0) => ChangeMark::Removed { before: start },
            (0, _) => ChangeMark::Added(lines),
            _ => ChangeMark::Modified(lines),
        });
    }
}

#[cfg(test)]
mod tests;
