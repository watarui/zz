//! 決まった行から 1 つを選ぶ一覧（初期設定の言語とキー）。
//!
//! 行は題と、そのすぐ右の薄い説明。今の値の行に印を付け、その行を選んだ状態で開く（開いてすぐ決めても、
//! 値は変わらない）。決めたら、渡された並びの何番目かを [`super::PaletteEvent::Choose`] で返す
//! （絞り込んで並びが変わっても、返すのは渡されたときの番号）。値を当てる・次を聞くのはウインドウ。
//! 打った文字での絞り込みと並べ替え・一致した文字の強調は、コマンドの一覧と同じく `zz-core` のあいまい検索。
//! 題と説明のほかに、行ごとの探す語（[`Choice::words`]。画面には出さない）にも一致する。

use gpui_kit::component::command::Command;
use gpui_kit::{AnyElement, IntoElement as _, SharedString};
use zz_core::app::fuzzy::{self, FuzzyQuery, Ranked};

use super::commands::{self, Colors, Marked};

/// 一覧の 1 行
pub struct Choice {
    /// 題（行の左）
    pub title: SharedString,
    /// 説明（題のすぐ右に、小さく薄く。なければ空）
    pub detail: SharedString,
    /// 探す語（画面には出さない。設定ファイルに書く名前など）
    pub words: Vec<SharedString>,
}

pub(super) struct Choices {
    rows: Vec<Choice>,
    /// 開いたときの値の行（[`Self::rows`] の何番目か。印を付ける）
    current: usize,
    /// 検索欄が空のときに出す薄い字
    placeholder: SharedString,
    /// 今の入力で並べた行（[`Self::rows`] の何番目か・一致した文字の位置。並べる順）
    shown: Vec<Ranked>,
}

impl Choices {
    pub(super) fn new(rows: Vec<Choice>, current: usize, placeholder: SharedString) -> Self {
        let mut choices = Self {
            rows,
            current,
            placeholder,
            shown: Vec::new(),
        };
        choices.narrow("");
        choices
    }

    /// 打った文字で絞り込み、一致の良い順に並べ直す（入力が空なら渡された順）
    pub(super) fn narrow(&mut self, query: &str) {
        let texts: Vec<Vec<&str>> = self
            .rows
            .iter()
            .map(|row| {
                [&row.title, &row.detail]
                    .into_iter()
                    .chain(&row.words)
                    .map(AsRef::as_ref)
                    .collect()
            })
            .collect();
        self.shown = fuzzy::rank(&FuzzyQuery::new(query), &texts, &[]);
    }

    /// 並べた `row` 行目が、渡された並びの何番目か
    pub(super) fn chosen(&self, row: usize) -> Option<usize> {
        self.shown.get(row).map(|ranked| ranked.index)
    }

    /// 開いたときの値の行が、今の並びの何行目か
    pub(super) fn current_row(&self) -> Option<usize> {
        self.shown
            .iter()
            .position(|ranked| ranked.index == self.current)
    }

    /// 行に出す題と説明と、それぞれの強調する文字（候補の 0 番目が題、1 番目が説明）
    fn marked(&self, ranked: &Ranked) -> Option<(Marked, Marked)> {
        let row = self.rows.get(ranked.index)?;
        Some((
            Marked::new(row.title.clone(), &ranked.positions, 0),
            Marked::new(row.detail.clone(), &ranked.positions, 1),
        ))
    }

    /// 並べている行の題と説明（強調する文字を `[…]` で囲み、今の値の行に `<current>`。並べる順）
    #[cfg(test)]
    pub(super) fn marked_rows(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|ranked| Some((self.marked(ranked)?, ranked.index == self.current)))
            .map(|((title, detail), current)| {
                Marked::bracketed_row(&title, &detail, current.then_some("current"))
            })
            .collect()
    }

    pub(super) fn list(&self, command: Command, colors: Colors) -> AnyElement {
        let items = self.shown.iter().filter_map(|ranked| {
            let (title, detail) = self.marked(ranked)?;
            // 行の中身を自分で描いても、今の値の印（右端の印）は一覧のコンポーネントが付ける
            Some(
                commands::row(title, detail, None, None, colors)
                    .checked(ranked.index == self.current),
            )
        });
        command
            .items(items)
            .filterable(false)
            .placeholder(self.placeholder.clone())
            .into_any_element()
    }
}
