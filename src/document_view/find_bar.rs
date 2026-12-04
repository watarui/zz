//! 検索・置換バー（エディタの上に出す）。
//!
//! 状態は `zz-core` の状態機械（[`FindBar`]）。ここは入力欄・ボタンからの入力を [`FindEvent`] にして渡し、
//! 返った依頼（[`FindCommand`]）をエディタに当てる。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement, Styled, Subscription, Window, div, px,
};
use zz_core::app::document::{DocumentNotice, Verdict};
use zz_core::app::find::{FindCommand, FindEvent, FindNotice, Panel};
use zz_core::search::{CaseSensitivity, Direction, PatternSyntax};

use super::DocumentView;
use crate::i18n::{t, tf};
use crate::rope_text::RopeText;

gpui_kit::actions!(
    zz,
    [
        /// 検索バーを開く
        ShowFind,
        /// 検索・置換バーを開く
        ShowReplace,
        HideFind,
        FindNext,
        FindPrevious,
        /// 選択中の文字列を検索語にする
        UseSelectionForFind,
    ]
);

/// 検索バーのキーの文脈（`Escape` で閉じる）
pub const CONTEXT: &str = "FindBar";

/// 検索語と置換文字列の入力欄
pub struct FindInputs {
    pattern: Entity<InputState>,
    replacement: Entity<InputState>,
}

impl FindInputs {
    pub fn new(window: &mut Window, cx: &mut Context<DocumentView>) -> (Self, [Subscription; 2]) {
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder(t("Find")));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder(t("Replace")));
        let subscriptions = [
            cx.subscribe_in(
                &pattern,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let pattern = input.read(cx).value();
                        this.send_find(FindEvent::PatternChanged(&pattern), window, cx);
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        let direction = if *shift {
                            Direction::Backward
                        } else {
                            Direction::Forward
                        };
                        this.send_find(FindEvent::Next(direction), window, cx);
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &replacement,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let replacement = input.read(cx).value();
                        this.send_find(FindEvent::ReplacementChanged(&replacement), window, cx);
                    }
                    InputEvent::PressEnter { .. } => {
                        this.send_find(FindEvent::ReplaceCurrent, window, cx);
                    }
                    _ => {}
                },
            ),
        ];
        (
            Self {
                pattern,
                replacement,
            },
            subscriptions,
        )
    }
}

impl DocumentView {
    /// 検索バーに起きたことを渡し、返った依頼を当てる
    pub(super) fn send_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let commands = {
            let state = self.state.read(cx);
            self.find
                .handle(event, &RopeText(state.text()), state.selected_range())
        };
        for command in commands {
            match command {
                FindCommand::Select(range) => {
                    self.select(range, cx);
                    // 検索が選んだ範囲を、マウスでの選択と取り違えて Vim に渡さない
                    // （渡すと Vim がフォーカスをエディタ側へ戻し、入力欄から外れる）
                    self.expected_selection = self.state.read(cx).selected_range();
                    // 表表示なら、見つかった場所のセルへ動く
                    self.grid_follow_editor(window, cx);
                }
                FindCommand::Replace { range, text } => {
                    if self.document.judge_edit() == Verdict::Block {
                        self.notify_message(
                            crate::i18n::render(&DocumentNotice::EditBlocked.message()),
                            true,
                        );
                    } else {
                        self.replace(range, &text, window, cx);
                    }
                }
                FindCommand::FocusField => {
                    let pattern = self.find.pattern().to_string();
                    self.find_inputs.pattern.update(cx, |input, cx| {
                        if input.value() != pattern {
                            input.set_value(pattern, window, cx);
                        }
                        input.focus(window, cx);
                        input.select_all(window, cx);
                    });
                }
                FindCommand::FocusEditor => self.sync_focus(window, cx),
                FindCommand::Notify(notice) => {
                    self.notify_message(
                        crate::i18n::render(&notice.message()),
                        notice == FindNotice::NotFound,
                    );
                }
                FindCommand::Beep => {}
            }
        }
        cx.notify();
    }

    pub(super) fn show_find(&mut self, _: &ShowFind, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Show(Panel::Find), window, cx);
    }

    pub(super) fn show_replace(
        &mut self,
        _: &ShowReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Show(Panel::FindAndReplace), window, cx);
    }

    pub(super) fn hide_find(&mut self, _: &HideFind, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Hide, window, cx);
    }

    pub(super) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Next(Direction::Forward), window, cx);
    }

    pub(super) fn find_previous(
        &mut self,
        _: &FindPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Next(Direction::Backward), window, cx);
    }

    pub(super) fn use_selection_for_find(
        &mut self,
        _: &UseSelectionForFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::UseSelection, window, cx);
        let pattern = self.find.pattern().to_string();
        self.find_inputs
            .pattern
            .update(cx, |input, cx| input.set_value(pattern, window, cx));
    }

    /// 開いていれば検索バー
    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.find.panel()?;
        let theme = cx.theme();
        let bar = &self.find;
        let count = match (bar.error(), bar.current()) {
            (Some(_), _) => t("Invalid regular expression").to_string(),
            (None, Some(current)) => format!("{}/{}", current + 1, bar.matches().len()),
            (None, None) => tf!("{} matches", bar.matches().len()),
        };
        let count_color = if bar.error().is_some() {
            theme.danger
        } else {
            theme.muted_foreground
        };
        let no_matches = bar.matches().is_empty();
        let toggle = |id: &'static str, label: &'static str, tooltip: &'static str, on: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .tooltip(tooltip)
                .selected(on)
        };
        let find_row = h_flex()
            .gap_1()
            .child(
                Input::new(&self.find_inputs.pattern)
                    .small()
                    .w(px(320.))
                    .suffix(div().text_xs().text_color(count_color).child(count)),
            )
            .child(
                toggle(
                    "case",
                    "Aa",
                    t("Match case"),
                    bar.case_sensitivity() == CaseSensitivity::Sensitive,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.send_find(FindEvent::ToggleCaseSensitivity, window, cx);
                })),
            )
            .child(
                toggle(
                    "regex",
                    ".*",
                    t("Regular expression"),
                    bar.syntax() == PatternSyntax::Regex,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.send_find(FindEvent::ToggleRegex, window, cx);
                })),
            )
            .child(
                Button::new("previous")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronUp)
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_find(FindEvent::Next(Direction::Backward), window, cx);
                    })),
            )
            .child(
                Button::new("next")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronDown)
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_find(FindEvent::Next(Direction::Forward), window, cx);
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("hide")
                    .ghost()
                    .xsmall()
                    .icon(IconName::X)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_find(FindEvent::Hide, window, cx);
                    })),
            );
        let replace_row =
            (panel == Panel::FindAndReplace).then(|| self.render_replace_row(no_matches, cx));
        let theme = cx.theme();
        Some(
            v_flex()
                .key_context(CONTEXT)
                .gap_1()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .child(find_row)
                .children(replace_row)
                .into_any_element(),
        )
    }

    fn render_replace_row(&self, no_matches: bool, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_1()
            .child(
                Input::new(&self.find_inputs.replacement)
                    .small()
                    .w(px(320.)),
            )
            .child(
                Button::new("replace")
                    .ghost()
                    .xsmall()
                    .label(t("Replace"))
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_find(FindEvent::ReplaceCurrent, window, cx);
                    })),
            )
            .child(
                Button::new("replace-all")
                    .ghost()
                    .xsmall()
                    .label(t("Replace All"))
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_find(FindEvent::ReplaceAll, window, cx);
                    })),
            )
            .into_any_element()
    }
}
