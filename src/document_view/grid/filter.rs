//! 表表示の絞り込みバー（条件に合う行だけを並べる。テキストは変えない）。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Styled, Subscription, Window, div,
};
use zz_core::app::grid::Event as GridEvent;
use zz_core::sheet::filter::Filter;
use zz_core::sheet::shown::Shown;

use super::{DocumentView, FilterByCell, GridData, GridPane, HideFilter, ShowFilter};
use crate::document_view::Label;
use crate::i18n::{t, tf};

/// 絞り込みの入力欄のキーの文脈（`Escape` で絞り込みをやめる）
pub const FILTER_CONTEXT: &str = "CsvFilter";

/// 絞り込みの条件と入力欄
pub(super) struct FilterBar {
    /// 入力欄の文字列と、それを解析したもの
    query: String,
    parsed: Filter,
    input: Entity<InputState>,
    /// 入力欄を出しているか（条件があれば、閉じていても出す）
    open: bool,
}

impl FilterBar {
    /// 入力欄を作る（中身が変わったら絞り込み、Enter で表に戻る）
    pub(super) fn new(window: &mut Window, cx: &mut Context<DocumentView>) -> (Self, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let changed = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value();
                    this.set_grid_filter(&query, window, cx);
                }
                // 条件を決めて、表に戻る
                InputEvent::PressEnter { .. } => this.leave_filter_input(window, cx),
                _ => {}
            },
        );
        let bar = Self {
            query: String::new(),
            parsed: Filter::default(),
            input,
            open: false,
        };
        bar.label_inputs(t, window, cx);
        (bar, changed)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(in crate::document_view) fn label_inputs(
        &self,
        label: Label,
        window: &mut Window,
        cx: &mut App,
    ) {
        let placeholder = zz_core::text!(
            "Filter (e.g. tokyo  City:osaka  3=abc  Value>=100  -draft  /^h\\d/  a OR b)"
        );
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

    /// 見せる行: 条件に合う行と、固定した見出しの行（絞り込んでいなければすべて）
    pub(super) fn shown(&self, data: &GridData, pinned: Option<usize>) -> Shown {
        let GridData { text, sheet } = data;
        let count = sheet.row_count();
        if self.parsed.is_empty() {
            Shown::all(count)
        } else {
            let matched = self.parsed.rows(sheet, text, pinned);
            Shown::only(matched.into_iter().chain(pinned), count)
        }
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

impl GridPane {
    /// 絞り込みの条件を変えて、見せる行を決め直す。変わったら true（呼んだ側が `GridEvent::Filtered` を送る）
    fn set_filter(&mut self, query: &str) -> bool {
        if self.filter.query == query {
            return false;
        }
        self.filter.query = query.to_string();
        self.filter.parsed = Filter::parse(query);
        self.refresh_shown();
        true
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
    fn show_filter(&mut self, window: &mut Window, cx: &mut App) {
        self.filter.open = true;
        self.filter.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// カーソルのセルと同じ値の行だけにする条件
    fn cell_filter_query(&self) -> String {
        let cursor = self.grid.cursor();
        let value = self.data.sheet.value(&self.data.text, cursor);
        Filter::query_for(cursor.column, &value)
    }
}

impl DocumentView {
    /// 絞り込みの条件を変える（入力欄・メニューから）
    fn set_grid_filter(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.body.table_mut() else {
            return;
        };
        if !pane.set_filter(query) {
            return;
        }
        self.table_event(GridEvent::Filtered, window, cx);
        // 並ぶ行が変わったので、カーソルが動いていなくても見える位置へ
        if let Some(pane) = self.body.table() {
            pane.reveal_cursor(true, false, cx);
        }
    }

    /// 絞り込みの入力欄の中身を入れ替えて、その条件で絞り込む
    fn replace_grid_filter(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.body.table() else {
            return;
        };
        pane.fill_filter_input(query, window, cx);
        self.set_grid_filter(query, window, cx);
    }

    /// 絞り込みの入力欄を開いて、フォーカスを置く
    pub(super) fn show_filter(
        &mut self,
        _: &ShowFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table_mut() else {
            self.notify_table_only(cx);
            return;
        };
        pane.show_filter(window, cx);
        cx.notify();
    }

    /// 絞り込みをやめて、入力欄を閉じる
    pub(super) fn hide_filter(
        &mut self,
        _: &HideFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table_mut() else {
            return;
        };
        pane.filter.open = false;
        self.replace_grid_filter("", window, cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// 絞り込みの入力欄で Enter: 条件はそのままにして、表に戻る
    fn leave_filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.body.table_mut() {
            pane.filter.open = false;
        }
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// カーソルのセルと同じ値の行だけにする
    pub(super) fn filter_by_cell(
        &mut self,
        _: &FilterByCell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table() else {
            self.notify_table_only(cx);
            return;
        };
        let query = pane.cell_filter_query();
        self.replace_grid_filter(&query, window, cx);
        cx.notify();
    }

    /// 絞り込みの入力欄（開いているか、条件があるときに、表の上に出す）
    pub(in crate::document_view) fn render_filter_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pane = self.body.table()?;
        let bar = &pane.filter;
        if !bar.open && !bar.is_filtering() {
            return None;
        }
        let theme = cx.theme();
        let (matched, total) = pane.counts();
        let error = bar.parsed.error();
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
                        .tooltip(t("Clear filter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.hide_filter(&HideFilter, window, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}
