//! 表表示の並べ替えバー（複数の列で、1 回で並べ替える）。
//!
//! 入力欄に鍵を大事な順に書く（`Age -Date Name:az`。書き方は `zz_core::sheet::sort_query`）。打っている間は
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
use zz_core::app::table::TableEvent;
use zz_core::sheet::edit::SortKey;
use zz_core::sheet::sort_query::{Resolved, SortQuery};

use super::input::Ui;
use super::{Outcome, TableData, TablePane, TablePaneEffect};
use crate::actions::SORT_CONTEXT;
use crate::document_view::Translate;
use crate::i18n::t;

/// 並べ替えの入力欄と、その中身を読んだもの
pub(super) struct SortBar {
    input: Entity<InputState>,
    /// 入力欄の文字列を解析したもの（表の列には、使うたびに当てる。見出しの名前が変わっても古くならない）
    parsed: SortQuery,
    /// 入力欄を出しているか
    open: bool,
}

impl SortBar {
    /// 入力欄を作る（中身が変わったら見出しの印を直し、Enter で並べ替える）
    pub(super) fn new(window: &mut Window, cx: &mut Context<TablePane>) -> (Self, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let changed =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.report_ui(Ui::SortChanged, window, cx),
                    InputEvent::PressEnter { .. } => this.report_ui(Ui::SortEntered, window, cx),
                    _ => {}
                },
            );
        let bar = Self {
            input,
            parsed: SortQuery::default(),
            open: false,
        };
        bar.label_inputs(t, window, cx);
        (bar, changed)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(super) fn label_inputs(&self, label: Translate, window: &mut Window, cx: &mut App) {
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
    fn resolved(&self, data: &TableData, header_row: Option<usize>) -> Resolved {
        self.parsed.resolve(&data.sheet, &data.text, header_row)
    }

    /// 見出しに印を出す鍵（大事な順）。バーを閉じていれば出さない
    pub(super) fn marked(&self, data: &TableData, header_row: Option<usize>) -> Vec<SortKey> {
        if self.open {
            self.resolved(data, header_row).keys().to_vec()
        } else {
            Vec::new()
        }
    }

    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// 入力欄がフォーカスを持って変換中か
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        let input = self.input.read(cx);
        input.is_composing() && input.focus_handle(cx).is_focused(window)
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

impl TablePane {
    /// 並べ替えの入力欄を空で開いて（案内の書き方の例が見える）、フォーカスを置く。もう開いていれば、打ちかけの
    /// 中身はそのままにしてフォーカスを置くだけ（絞り込みバーと同じ）。
    /// 読み取り専用のタブでは開かない（並べ替えはテキストを変えるため）
    pub(super) fn open_sort(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        if self.access == Access::ReadOnly {
            return Outcome::from(TablePaneEffect::EditBlocked);
        }
        if self.sort.open {
            self.sort
                .input
                .update(cx, |input, cx| input.focus(window, cx));
            return Outcome::default();
        }
        self.sort.open = true;
        self.sort.parsed = SortQuery::default();
        // 前に開いたときの打ちかけ（閉じても入力欄に残っている）は消す
        self.sort.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        // 見出しの印を描き直す（空なので出ない）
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
    pub(super) fn close_sort(&mut self, cx: &mut App) -> Outcome {
        self.sort.open = false;
        self.sync_view(cx);
        Outcome::from(TablePaneEffect::Refocus)
    }

    /// 入力欄で Enter: すべての鍵で 1 回で並べ替えて、閉じる。読めない語があれば当てず、開いたままにする
    /// （誤りはバーに出ている）。鍵が 1 つもなければ、何も変えずに閉じる
    pub(super) fn sort_entered(&mut self, window: &mut Window, cx: &mut App) -> Outcome {
        let resolved = self.resolved_sort();
        if resolved.error().is_some() {
            return Outcome::default();
        }
        let keys = resolved.ready();
        let mut outcome = self.close_sort(cx);
        if let Some(keys) = keys {
            outcome.extend(self.handled(TableEvent::SortByKeys(&keys), window, cx));
        }
        outcome
    }

    /// 入力欄の中身を表の列に当てたもの
    pub(super) fn resolved_sort(&self) -> Resolved {
        self.sort.resolved(&self.data, self.header_row())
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
