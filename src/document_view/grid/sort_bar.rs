//! 表表示の並べ替えバー（複数の列で、1 回で並べ替える）。
//!
//! 入力欄に鍵を大事な順に書く（`Age -Date Name:az`。書き方は `zz_core::sheet::sort`）。打っている間は
//! テキストを変えず、読めた鍵の順番と向きを見出しに出す（`①↑` `②↓`）。Enter でテキストを 1 回で並べ替えて
//! 閉じ、Esc で何も変えずに閉じる。読めない語があればバーに出し、Enter でも当てない。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement, Styled, Subscription, Window, div,
};
use zz_core::app::document::Access;
use zz_core::app::grid::Event as GridEvent;
use zz_core::sheet::edit::ColumnSort;
use zz_core::sheet::sort::{Resolved, SortQuery, query_for};

use super::input::Ui;
use super::{Effect, GridData, GridPane, Outcome};
use crate::document_view::{DocumentView, Label};
use crate::i18n::t;

/// 並べ替えの入力欄のキーの文脈（`Escape` で何も変えずに閉じる）
pub const SORT_CONTEXT: &str = "CsvSort";

/// 並べ替えの入力欄と、その中身を読んだもの
pub(super) struct SortBar {
    input: Entity<InputState>,
    /// 入力欄の文字列を解析したもの（表の列には、使うたびに当てる。見出しの名前が変わっても古くならない）
    parsed: SortQuery,
    /// 入力欄を出しているか
    open: bool,
    /// 前に並べ替えた書き方（表表示の間だけ覚える。次に開いたときに入れておく）
    last: Option<String>,
}

impl SortBar {
    /// 入力欄を作る（中身が変わったら見出しの印を直し、Enter で並べ替える）
    pub(super) fn new(window: &mut Window, cx: &mut Context<DocumentView>) -> (Self, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let changed =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.table_ui(Ui::SortChanged, window, cx),
                    InputEvent::PressEnter { .. } => this.table_ui(Ui::SortEntered, window, cx),
                    _ => {}
                },
            );
        let bar = Self {
            input,
            parsed: SortQuery::default(),
            open: false,
            last: None,
        };
        bar.label_inputs(t, window, cx);
        (bar, changed)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(super) fn label_inputs(&self, label: Label, window: &mut Window, cx: &mut App) {
        let placeholder = zz_core::text!("Sort (e.g. Age  -Date  Name:az  3:num)");
        self.input.update(cx, |input, cx| {
            input.set_placeholder(label(placeholder), window, cx);
        });
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(super) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        vec![self.input.read(cx).presentation().placeholder().clone()]
    }

    /// 入力欄の中身を表の列に当てたもの
    fn resolved(&self, data: &GridData, pinned: Option<usize>) -> Resolved {
        self.parsed.resolve(&data.sheet, &data.text, pinned)
    }

    /// 見出しに印を出す鍵（大事な順）。バーを閉じていれば出さない
    pub(super) fn marked(&self, data: &GridData, pinned: Option<usize>) -> Vec<ColumnSort> {
        if self.open {
            self.resolved(data, pinned).keys().to_vec()
        } else {
            Vec::new()
        }
    }

    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    #[cfg(test)]
    pub(super) fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    #[cfg(test)]
    pub(super) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }
}

impl GridPane {
    /// 並べ替えの入力欄を開いて、フォーカスを置く。前に並べ替えた書き方があればそれ、なければカーソルのある列を
    /// 入れておく。もう開いていれば、打ちかけの中身はそのままにしてフォーカスを置くだけ（絞り込みバーと同じ）。
    /// 読み取り専用のタブでは開かない（並べ替えはテキストを変えるため）
    pub(super) fn show_sort(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        if self.access == Access::ReadOnly {
            return Outcome::from(Effect::EditBlocked);
        }
        if self.sort.open {
            self.sort
                .input
                .update(cx, |input, cx| input.focus(window, cx));
            return Outcome::default();
        }
        let query = self.sort.last.clone().unwrap_or_else(|| {
            let column = self.grid.cursor().column;
            query_for(&self.data.sheet, &self.data.text, self.pinned(), column)
        });
        self.sort.open = true;
        self.sort.parsed = SortQuery::parse(&query);
        // カーソルは末尾に置く（入れておいた鍵に、続けて次の鍵を打てるように）
        self.sort.input.update(cx, |input, cx| {
            input.set_value(query, window, cx);
            input.focus(window, cx);
        });
        // 見出しに印が出るので、描くための写しを入れ直す
        self.sync_view(cx);
        Outcome::default()
    }

    /// 入力欄の中身が変わった: 読み直して、見出しの印を直す（テキストは変えない）
    pub(super) fn sort_changed(&mut self, cx: &mut App) -> Outcome {
        self.sort.parsed = SortQuery::parse(&self.sort.input.read(cx).value());
        self.sync_view(cx);
        Outcome::default()
    }

    /// 何も変えずに入力欄を閉じて、表に戻る（見出しの印も消す）
    pub(super) fn hide_sort(&mut self, cx: &mut App) -> Outcome {
        self.sort.open = false;
        self.sync_view(cx);
        Outcome::from(Effect::Refocus)
    }

    /// 入力欄で Enter: すべての鍵で 1 回で並べ替えて、閉じる。読めない語があれば当てず、開いたままにする
    /// （誤りはバーに出ている）。鍵が 1 つもなければ、何も変えずに閉じる
    pub(super) fn sort_entered(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        let resolved = self.resolved_sort();
        if resolved.error().is_some() {
            return Outcome::default();
        }
        let keys = resolved.ready();
        let mut outcome = self.hide_sort(cx);
        if let Some(keys) = keys {
            outcome.extend(self.handled(GridEvent::SortBy(&keys), window, cx));
        }
        outcome
    }

    /// 入力欄の中身を表の列に当てたもの
    pub(super) fn resolved_sort(&self) -> Resolved {
        self.sort.resolved(&self.data, self.pinned())
    }

    /// 並べ替えが当たった: 入力欄の書き方を覚える（次に開いたときに入れておく）。Enter のときではなく
    /// ここで覚えるので、読み取り専用などで止められた書き方は残らない
    pub(super) fn remember_sort(&mut self, cx: &App) {
        self.sort.last = Some(self.sort.input.read(cx).value().to_string());
    }

    /// 並べ替えの入力欄（開いているときに、表の上に出す）。`on_close` は閉じるボタン
    pub(super) fn sort_bar(
        &self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Option<AnyElement> {
        let bar = &self.sort;
        if !bar.open {
            return None;
        }
        let theme = cx.theme();
        // 読めない語は、どれが読めないかを出す
        let error = self
            .resolved_sort()
            .error()
            .map(|error| crate::i18n::render(&error.message()));
        Some(
            h_flex()
                .key_context(SORT_CONTEXT)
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
                        .suffix(div().text_xs().text_color(theme.danger).children(error)),
                )
                .child(
                    Button::new("sort-hide")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .tooltip(t("Close"))
                        .on_click(on_close),
                )
                .into_any_element(),
        )
    }
}
