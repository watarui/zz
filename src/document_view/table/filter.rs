//! 表表示の絞り込みバー（条件に合う行だけを並べる。テキストは変えない）。
//!
//! 入力欄で条件が変わるたびに、条件に合う行を裏のスレッドで調べ、済んだものから当てる（[`TablePane::filtered`]）。
//! 調べている間は、前の条件で絞った行を見せたまま。調べている間に条件・本文・見出しの行が変わったら、
//! 世代を上げて古い結果を捨てる。本文や見出しの行が変わったときは、その場で調べ直す
//! （見せる行が本文と食い違ったまま操作すると、隠れた行を消しうるため）。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement, Styled, Subscription, Task, WeakEntity, Window, div,
};
use zz_core::app::table::TableEvent;
use zz_core::sheet::filter::{Filter, FilterError};
use zz_core::sheet::shown::Shown;

use super::input::Ui;
use super::{Outcome, TableData, TablePane, TablePaneEffect};
use crate::actions::FILTER_CONTEXT;
use crate::document_view::Translate;
use crate::i18n::{t, tf};

/// 絞り込みの条件と入力欄
pub(super) struct FilterBar {
    /// 入力欄の文字列と、それを解析したもの
    query: String,
    parsed: Filter,
    input: Entity<InputState>,
    /// 入力欄を出しているか（条件があれば、閉じていても出す）
    open: bool,
    /// 結果を当てる表
    pane: WeakEntity<TablePane>,
    /// 見せる行を決めた世代。決め直すたびに上げ、裏から戻った結果の世代が今と違えば捨てる
    generation: u64,
    /// 裏で調べている仕事（落とすとやめる）
    evaluating: Option<Task<()>>,
}

/// 条件を変えたときに、見せる行がどうなったか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refiltered {
    /// 条件が前と同じ
    Unchanged,
    /// その場で決めた（条件がない）
    Now,
    /// 裏で調べている（済んだら [`TablePane::filtered`] が当てる）
    Later,
}

impl FilterBar {
    /// 入力欄を作る（中身が変わったら絞り込み、Enter で表に戻る）
    pub(super) fn new(window: &mut Window, cx: &mut Context<TablePane>) -> (Self, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let changed =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.report_ui(Ui::FilterChanged, window, cx),
                    // 条件を決めて、表に戻る
                    InputEvent::PressEnter { .. } => this.report_ui(Ui::FilterEntered, window, cx),
                    _ => {}
                },
            );
        let bar = Self {
            query: String::new(),
            parsed: Filter::default(),
            input,
            open: false,
            pane: cx.weak_entity(),
            generation: 0,
            evaluating: None,
        };
        bar.label_inputs(t, window, cx);
        (bar, changed)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(in crate::document_view) fn label_inputs(
        &self,
        label: Translate,
        window: &mut Window,
        cx: &mut App,
    ) {
        let placeholder =
            zz_core::text!("Filter (e.g. tokyo  B:osaka  C=abc  D>=100  -draft  /^h\\d/  a OR b)");
        self.input.update(cx, |input, cx| {
            input.set_placeholder(label(placeholder), window, cx);
        });
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(in crate::document_view) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        vec![self.input.read(cx).presentation().placeholder().clone()]
    }

    /// 条件で絞り込んでいるか
    pub(super) fn is_filtering(&self) -> bool {
        !self.parsed.is_empty()
    }

    /// 条件を表に当てたときの誤り（正しくない正規表現・表にない列）
    pub(super) fn error(&self, data: &TableData) -> Option<FilterError> {
        self.parsed.error(&data.sheet)
    }

    /// 見せる行（条件に合う行と、固定した見出しの行。絞り込んでいなければすべて）と、条件に合った見出しの行
    /// （絞り込んでいなければ `None`）をその場で決める。裏で調べている結果は捨てる
    pub(super) fn shown(
        &mut self,
        data: &TableData,
        header_row: Option<usize>,
    ) -> (Shown, Option<usize>) {
        self.forget_evaluation();
        let TableData { text, sheet } = data;
        if self.parsed.is_empty() {
            return (Shown::all(sheet.row_count()), None);
        }
        arrange(self.parsed.rows(sheet, text), sheet.row_count(), header_row)
    }

    /// 裏で調べている結果を捨てる（世代を上げ、仕事をやめる）
    fn forget_evaluation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.evaluating = None;
    }

    /// 裏で調べているか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn is_evaluating(&self) -> bool {
        self.evaluating.is_some()
    }

    /// 入力欄がフォーカスを持って変換中か
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        let input = self.input.read(cx);
        input.is_composing() && input.focus_handle(cx).is_focused(window)
    }

    #[cfg(test)]
    pub(super) fn query(&self) -> &str {
        &self.query
    }

    #[cfg(test)]
    pub(super) fn is_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        use gpui_kit::Focusable as _;
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }
}

/// 条件に合った行（昇順）から、見せる行（合った行と、固定した見出しの行）と、条件に合った見出しの行を決める。
/// 見出しの行もほかの行と同じく調べ、合っても合わなくても見せる
fn arrange(matched: Vec<usize>, count: usize, header_row: Option<usize>) -> (Shown, Option<usize>) {
    let matched_header = header_row.filter(|row| matched.binary_search(row).is_ok());
    let shown = Shown::only(matched.into_iter().chain(header_row), count);
    (shown, matched_header)
}

impl TablePane {
    /// 絞り込みの条件を変える。条件があれば、合う行を裏で調べる（前に頼んだものは捨てる）。
    /// 条件がなければ、その場ですべての行を見せる
    fn set_filter(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Refiltered {
        if self.filter.query == query {
            return Refiltered::Unchanged;
        }
        self.filter.query = query.to_string();
        self.filter.parsed = Filter::parse(query);
        if self.filter.parsed.is_empty() {
            self.refresh_shown();
            return Refiltered::Now;
        }
        self.filter.forget_evaluation();
        let generation = self.filter.generation;
        let filter = self.filter.parsed.clone();
        let data = self.data.clone();
        let pane = self.filter.pane.clone();
        self.filter.evaluating = Some(window.spawn(cx, async move |cx| {
            let matched = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("table.filter");
                    filter.rows(&data.sheet, &data.text)
                })
                .await;
            let _ = pane.update_in(cx, |pane, window, cx| {
                pane.filtered(generation, matched, window, cx);
            });
        }));
        Refiltered::Later
    }

    /// 裏で調べた、条件に合う行を当てる（世代が今と違えば捨てる）。状態機械に知らせ、タブの画面に頼むことを知らせる
    fn filtered(
        &mut self,
        generation: u64,
        matched: Vec<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if generation != self.filter.generation {
            return;
        }
        self.filter.evaluating = None;
        (self.shown, self.matched_header) =
            arrange(matched, self.data.sheet.row_count(), self.header_row());
        let outcome = self.after_filtering(window, cx);
        Self::report(outcome, cx);
    }

    /// 見せる行が条件で変わったあと: 状態機械に知らせ（カーソルが隠れたら近くの見える行へ）、カーソルを見える位置へ
    fn after_filtering(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        let outcome = self.handled(TableEvent::Filtered, window, cx);
        // 並ぶ行が変わったので、カーソルが動いていなくても見える位置へ
        self.reveal_cursor(true, false, cx);
        outcome
    }

    /// 絞り込みの入力欄の中身を入れ替える（条件は入れ替えない。[`Self::set_filter`]）
    fn fill_filter_input(&self, query: &str, window: &mut Window, cx: &mut App) {
        self.filter.input.update(cx, |input, cx| {
            if input.value() != query {
                input.set_value(query.to_string(), window, cx);
            }
        });
    }

    /// 絞り込みの入力欄を開いて、フォーカスを置く（中身はすべて選ぶ）
    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut App) {
        self.filter.open = true;
        self.filter.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// カーソルのセルと同じ値の行だけにする条件（[`Filter::query_for`]）
    fn cell_filter_query(&self) -> String {
        let TableData { text, sheet } = &*self.data;
        Filter::query_for(sheet, text, self.table.cursor())
    }

    /// 絞り込みの条件を変える（入力欄・メニューから）。その場で決めたら状態機械に知らせる
    /// （裏で調べるなら、済んだときに [`Self::filtered`] が知らせる）
    fn filter_by(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Outcome {
        match self.set_filter(query, window, cx) {
            Refiltered::Now => self.after_filtering(window, cx),
            Refiltered::Unchanged | Refiltered::Later => Outcome::default(),
        }
    }

    /// 絞り込みの入力欄の中身を入れ替えて、その条件で絞り込む
    fn replace_filter(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Outcome {
        self.fill_filter_input(query, window, cx);
        self.filter_by(query, window, cx)
    }

    /// 絞り込みの入力欄の中身が変わった: その条件で絞り込む
    pub(super) fn filter_changed(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        let query = self.filter.input.read(cx).value();
        self.filter_by(&query, window, cx)
    }

    /// 絞り込みをやめて、入力欄を閉じる
    pub(super) fn clear_filter(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        self.filter.open = false;
        let mut outcome = self.replace_filter("", window, cx);
        outcome.push(TablePaneEffect::Refocus);
        outcome
    }

    /// 絞り込みの入力欄で Enter: 条件はそのままにして、表に戻る
    pub(super) fn filter_entered(&mut self) -> Outcome {
        self.filter.open = false;
        Outcome::from(TablePaneEffect::Refocus)
    }

    /// カーソルのセルと同じ値の行だけにする
    pub(super) fn filter_by_cell(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        let query = self.cell_filter_query();
        self.replace_filter(&query, window, cx)
    }

    /// 絞り込みの入力欄（開いているか、条件があるときに、表の上に出す）。`on_close` は閉じるボタン
    pub(super) fn filter_bar(
        &self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Option<AnyElement> {
        let bar = &self.filter;
        if !bar.open && !bar.is_filtering() {
            return None;
        }
        let theme = cx.theme();
        let (matched, total) = self.counts();
        let error = bar.error(&self.data);
        let count_color = if error.is_some() {
            theme.danger
        } else {
            theme.muted_foreground
        };
        let count = match error {
            Some(error) => crate::i18n::render(&error.message()),
            None if bar.is_filtering() => tf!("{} / {} rows", matched, total),
            None => tf!("{} rows", total),
        };
        Some(
            h_flex()
                .key_context(FILTER_CONTEXT)
                .gap_1()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .child(
                    Input::new(&bar.input)
                        .small()
                        .flex_1()
                        .suffix(div().text_xs().text_color(count_color).child(count)),
                )
                .child(
                    Button::new("filter-hide")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .tooltip(t("Clear Filter"))
                        .on_click(on_close),
                )
                .into_any_element(),
        )
    }
}
