//! 検索・置換バー（エディタの上に出す）。
//!
//! 状態は `zz-core` の状態機械（`zz_core::app::find::FindBar`）。[`FindBarView`] がそれと入力欄をまとめて持つ。
//! 入力欄・ボタンからの入力を [`FindEvent`] にして渡し、返った依頼（[`FindEffect`]）のうちバーの中で
//! 済むものは [`FindBarView::handle`] が当て、エディタや知らせに触れるものは [`FindBarEffect`] として
//! [`DocumentView`] に返す。
//!
//! バーは 1 本で、開いていればいつも 2 行（1 行目が検索欄、2 行目が置換欄）。検索で開くか置換で開くかは、
//! どちらの欄にフォーカスするかだけが違う（表表示の `/` も同じバー）。ウインドウが狭いときは入力欄が縮む
//! （ボタンは縮めない）。
//!
//! 一括置換のプレビュー: 置換欄の Cmd-Enter（Linux は Ctrl-Enter）か `Preview` のボタンで、すべて置換した結果との
//! 差分（[`DiffPreview`]）をバーのすぐ下に出す。プレビューの間は、置換欄の Enter か `Apply` のボタンですべて置換し
//! （読み取り専用なら断って、プレビューは出したまま）、Esc でプレビューだけを閉じる（もう 1 回でバーを閉じる）。
//! 打つ途中で一致がなくなっても閉じず、0 件のプレビューにする。比べる元は、今の版の全文の写し（[`TextCopy`]）を
//! そのまま使う（写し直さない）。プレビューはフォーカスを取らないので、押しても置換欄の Enter が効く。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{EditorState, Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement, Pixels, Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use zz_core::app::document::Verdict;
use zz_core::app::find::{BarState, Field, FindBar, FindEffect, FindEvent, FindNotice};
use zz_core::pattern::match_marks::MatchMark;
use zz_core::pattern::{CaseSensitivity, Direction, PatternKind};
use zz_core::text::TextSource;

use super::editor::TextChange;
use super::shared_text::{SharedSource, TextCopy};
use super::{DocumentView, Translate};
use crate::actions::{
    CloseFind, FIND_BAR_CONTEXT, FindNext, FindPrevious, FocusNextFindField,
    FocusPreviousFindField, OpenFind, OpenReplace, UseSelectionForFind,
};
use crate::diff_preview::DiffPreview;
use crate::i18n::{t, tf};

/// 検索語・置換文字列の入力欄を包む要素の ID（押してフォーカスを移すテストに使う）
pub(super) const PATTERN_ID: &str = "find-pattern";
pub(super) const REPLACEMENT_ID: &str = "find-replacement";

/// 入力欄の幅（ウインドウが狭いときは、これより縮む）
const FIELD_WIDTH: Pixels = px(320.);

/// 検索バーが [`DocumentView`] に頼むこと（effects as data）。
///
/// バーの中で済むこと（入力欄に検索語を入れてフォーカスを置く）は [`FindBarView::handle`] が済ませ、
/// エディタ・フォーカスの置き場所・知らせに触れることだけを返す
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FindBarEffect {
    /// 範囲を選んで、見える位置までスクロールする
    Select(Range<usize>),
    /// テキストを置き換える（読み取り専用なら止める）
    Replace {
        range: Range<usize>,
        text: String,
    },
    /// フォーカスをエディタ側へ戻す
    FocusEditor,
    Notify(FindNotice),
}

/// 検索・置換バー: 状態機械と、検索語・置換文字列の入力欄と、一括置換のプレビュー
pub(super) struct FindBarView {
    machine: FindBar,
    pattern: Entity<InputState>,
    replacement: Entity<InputState>,
    /// 一括置換のプレビュー（状態機械がプレビュー中のときだけある。閉じると捨て、裏の計算も捨てる）
    preview: Option<Entity<DiffPreview>>,
}

impl FindBarView {
    /// 入力欄を作る（中身が変わったら状態機械に渡し、Enter で次を探す・置き換える）
    pub(super) fn new(
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) -> (Self, [Subscription; 2]) {
        let pattern = cx.new(|cx| InputState::new(window, cx));
        let replacement = cx.new(|cx| InputState::new(window, cx));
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
                    // Enter・Shift-Enter: プレビュー中ならすべて置換して当てる。そうでなければ 1 つ置換
                    InputEvent::PressEnter {
                        secondary: false, ..
                    } => match this.find.state() {
                        BarState::Previewing => this.apply_preview(window, cx),
                        BarState::Hidden | BarState::Open => {
                            this.send_find(FindEvent::ReplaceCurrent, window, cx);
                        }
                    },
                    // Cmd-Enter（Linux は Ctrl-Enter。入力欄が `secondary` で知らせる）: すべて置換した結果を
                    // 当てる前に見せる
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => {
                        this.send_find(FindEvent::Preview, window, cx);
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            ),
        ];
        let bar = Self {
            machine: FindBar::new(),
            pattern,
            replacement,
            preview: None,
        };
        bar.label_inputs(t, window, cx);
        (bar, subscriptions)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(super) fn label_inputs(&self, label: Translate, window: &mut Window, cx: &mut App) {
        self.pattern.update(cx, |input, cx| {
            input.set_placeholder(label(zz_core::text!("Find")), window, cx);
        });
        self.replacement.update(cx, |input, cx| {
            input.set_placeholder(label(zz_core::text!("Replace")), window, cx);
        });
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(super) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        [&self.pattern, &self.replacement]
            .into_iter()
            .map(|input| input.read(cx).presentation().placeholder().clone())
            .collect()
    }

    /// 開いているか・プレビュー中か
    pub(super) fn state(&self) -> BarState {
        self.machine.state()
    }

    /// 開いているか（プレビュー中も開いている）
    pub(super) fn is_open(&self) -> bool {
        self.state() != BarState::Hidden
    }

    /// 開いていれば、見えている行（`lines`）の一致のうち `bytes` にかかるもの。選んでいる一致を今いる一致にする
    /// （検索の一致の塗りが読む）
    pub(super) fn marks<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        bytes: &Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        self.machine.marks_within(text, lines, bytes, limit)
    }

    /// 検索語・置換文字列の入力欄のどちらかが、フォーカスを持って変換中か（日本語入力などで確定前の文字がある）
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        [&self.pattern, &self.replacement].into_iter().any(|input| {
            let input = input.read(cx);
            input.is_composing() && gpui_kit::Focusable::focus_handle(input, cx).is_focused(window)
        })
    }

    /// フォーカスのある入力欄
    fn focused_field(&self, window: &Window, cx: &App) -> Option<Field> {
        let focused = |input: &Entity<InputState>| {
            gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(window)
        };
        if focused(&self.pattern) {
            Some(Field::Pattern)
        } else if focused(&self.replacement) {
            Some(Field::Replacement)
        } else {
            None
        }
    }

    /// Tab・Shift-Tab: 検索の欄と置換の欄の間をめぐる（欄は 2 つなので、どちらのキーでももう一方の欄へ）
    fn move_field(&self, window: &mut Window, cx: &mut App) {
        let next = self
            .focused_field(window, cx)
            .and_then(|from| self.machine.next_field(from));
        let input = match next {
            Some(Field::Pattern) => &self.pattern,
            Some(Field::Replacement) => &self.replacement,
            None => return,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 開いていれば、今のテキストでの一致（昇順）と選んでいる一致の番号（表の検索の色付けが読む）
    pub(super) fn open_matches(&self) -> Option<(&[Range<usize>], Option<usize>)> {
        self.is_open()
            .then(|| (self.machine.matches(), self.machine.current()))
    }

    /// 状態機械（テストで確かめる）
    #[cfg(test)]
    pub(super) fn machine(&self) -> &FindBar {
        &self.machine
    }

    /// フォーカスのある欄（`"pattern"` か `"replacement"`）と、検索語・置換文字列の入力欄の中身（テストで確かめる）
    #[cfg(test)]
    pub(super) fn fields(
        &self,
        window: &Window,
        cx: &App,
    ) -> (Option<&'static str>, String, String) {
        let focused = self.focused_field(window, cx).map(|field| match field {
            Field::Pattern => "pattern",
            Field::Replacement => "replacement",
        });
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        (focused, value(&self.pattern), value(&self.replacement))
    }

    /// 置換文字列の入力欄（入力欄が知らせることを、テストで聞く）
    #[cfg(test)]
    pub(super) fn replacement_input(&self) -> &Entity<InputState> {
        &self.replacement
    }

    /// 一括置換のプレビュー（出していなければ `None`。テストで中身を読む）
    #[cfg(test)]
    pub(super) fn preview(&self) -> Option<&Entity<DiffPreview>> {
        self.preview.as_ref()
    }

    /// 検索語の入力欄の中身と、そこにフォーカスがあるか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn pattern_field(&self, window: &Window, cx: &App) -> (String, bool) {
        let input = self.pattern.read(cx);
        (
            input.value().to_string(),
            gpui_kit::Focusable::focus_handle(input, cx).is_focused(window),
        )
    }

    /// 起きたことを状態機械に渡す（テキストと選択はエディタコンポーネントから読む。全体を 1 つの文字列で探すときは、
    /// `text`（タブの写しと今の版）から版の写しを借りる）。
    /// バーの中で済む依頼は当て、[`DocumentView`] に頼むことを返す
    pub(super) fn handle(
        &mut self,
        event: FindEvent<'_>,
        editor: &Entity<EditorState>,
        text: (&TextCopy, u64),
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) -> Vec<FindBarEffect> {
        let (copy, generation) = text;
        let effects = {
            let state = editor.read(cx);
            let source = SharedSource::new(state.text(), copy, generation);
            self.machine.handle(event, &source, state.selected_range())
        };
        let mut bar_effects = Vec::new();
        for effect in effects {
            match effect {
                FindEffect::FocusField(field) => self.focus_field(field, window, cx),
                FindEffect::ShowPreview { text, count } => {
                    // 比べる元は、状態機械が置き換えに使った今の版の写し（同じ版なら写し直さず同じものを借りる）
                    let before = copy.get(generation, editor.read(cx).text());
                    self.show_preview(before, text.into(), count, window, cx);
                }
                FindEffect::ShowEmptyPreview => self.show_empty_preview(cx),
                FindEffect::HidePreview => self.preview = None,
                FindEffect::Beep => {}
                FindEffect::Select(range) => bar_effects.push(FindBarEffect::Select(range)),
                FindEffect::Replace { range, text } => {
                    bar_effects.push(FindBarEffect::Replace { range, text });
                }
                FindEffect::FocusEditor => bar_effects.push(FindBarEffect::FocusEditor),
                FindEffect::Notify(notice) => bar_effects.push(FindBarEffect::Notify(notice)),
            }
        }
        bar_effects
    }

    /// 検索語の入力欄に今の検索語を入れ（開くときに選択から検索語を決めたことがある）、`field` の欄に
    /// フォーカスを置いて全体を選ぶ
    fn focus_field(&self, field: Field, window: &mut Window, cx: &mut App) {
        let pattern = self.machine.pattern().to_string();
        self.pattern.update(cx, |input, cx| {
            if input.value() != pattern {
                input.set_value(pattern, window, cx);
            }
        });
        let input = match field {
            Field::Pattern => &self.pattern,
            Field::Replacement => &self.replacement,
        };
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// すべて置換した結果との差分を見せる（出していれば作り直す。前の差分は、作り直した差分ができるまで見せておく）
    fn show_preview(
        &mut self,
        before: Arc<str>,
        after: Arc<str>,
        count: usize,
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) {
        self.preview_view(cx).update(cx, |preview, cx| {
            preview.compare(before, after, count, window, cx);
        });
    }

    /// 置き換えるものがない（0 件の）プレビューにする（上の行だけで、差分の行は出さない）
    fn show_empty_preview(&mut self, cx: &mut Context<DocumentView>) {
        self.preview_view(cx).update(cx, DiffPreview::show_empty);
    }

    /// プレビューの画面（なければ作る）
    fn preview_view(&mut self, cx: &mut Context<DocumentView>) -> Entity<DiffPreview> {
        self.preview
            .get_or_insert_with(|| cx.new(|_| DiffPreview::default()))
            .clone()
    }

    /// 検索語の入力欄を、状態機械の検索語にそろえる（選択から検索語を決めたとき）
    fn fill_pattern(&self, window: &mut Window, cx: &mut App) {
        let pattern = self.machine.pattern().to_string();
        self.pattern
            .update(cx, |input, cx| input.set_value(pattern, window, cx));
    }
}

impl DocumentView {
    /// 検索バーに起きたことを渡し、返った依頼（選択・置き換え・フォーカス・知らせ）を当てる。
    ///
    /// 一致へ動いた・置き換えた（1 つ置換なら次の一致へ、なければ置き換えた文字の後ろへ。すべて置換なら最後に
    /// 置き換えた所の行へ）なら、Vim のキーで動かしたときと同じく、カーソルの上下に余白を空けて見せる
    /// （キーでもボタンでも。[`DocumentView::reveal_later`]）。バーかプレビューを閉じて本文が高くなったら、動いて
    /// いなくても、最後の行より下の余分な空きを詰める（[`DocumentView::fit_after_next_layout`]）
    pub(super) fn send_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = (&self.text_copy, self.document.generation());
        let state_before = self.find.state();
        let mut moved = false;
        for effect in self.find.handle(event, &self.editor, text, window, cx) {
            match effect {
                FindBarEffect::Select(range) => {
                    // Vim の Visual モードから使ったなら、Visual モードの選択は捨てて Normal モードへ（一致を選ぶ。
                    // 残すと、見えていない Visual モードの選択にキーが効く）
                    if self.active_vim().is_some() {
                        self.vim.machine.leave_visual();
                    }
                    self.select(range, cx);
                    // 検索が選んだ範囲を、マウスでの選択と取り違えて Vim に渡さない
                    // （渡すと Vim がフォーカスをエディタ側へ戻し、入力欄から外れる）
                    self.expect_current_selection(cx);
                    // 表表示なら、見つかった場所のセルへ動く
                    self.table_follow_editor(window, cx);
                    moved = true;
                }
                FindBarEffect::Replace { range, text } => {
                    // 読み取り専用なら置き換えない。置き換えのあとに続く依頼（置き換えたあとのテキストで探した
                    // 次の一致を選ぶ・置き換えた数を知らせる）は、置き換えなかったテキストには合わないので当てない
                    let change = TextChange::Replace { range, text: &text };
                    if self.change_text(change, window, cx) == Verdict::Block {
                        break;
                    }
                    moved = true;
                }
                FindBarEffect::FocusEditor => self.sync_focus(window, cx),
                FindBarEffect::Notify(notice) => self.show_notice(&notice),
            }
        }
        // バーかプレビューを開いた・閉じた（プレビューを当てると閉じる）なら、本文の高さが変わってから見せる。
        // 本文が高くなったら、最後の行より下の余分な空きも詰める（動かずに閉じただけでも）
        let resized = self.find.state() != state_before;
        if moved {
            Self::reveal_later(resized, window, cx);
        } else if resized {
            self.fit_after_next_layout(cx);
        }
        cx.notify();
    }

    /// バーを開いて、検索欄にフォーカスする
    pub(super) fn open_find(&mut self, _: &OpenFind, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Show(Field::Pattern), window, cx);
    }

    /// 同じバーを開いて、置換欄にフォーカスする
    pub(super) fn open_replace(
        &mut self,
        _: &OpenReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Show(Field::Replacement), window, cx);
    }

    /// プレビューを当てる（プレビュー中の Enter・`Apply`・すべて置換のボタン）。読み取り専用なら、状態機械に渡す前に
    /// 断って、プレビューは出したまま（渡すと、状態機械は置き換えを頼む前にプレビューを閉じる）
    fn apply_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.admit_edit(cx) == Verdict::Block {
            return;
        }
        self.send_find(FindEvent::Apply, window, cx);
    }

    /// Esc: プレビュー中ならプレビューだけを閉じる（もう 1 回でバーを閉じる）
    pub(super) fn close_find(
        &mut self,
        _: &CloseFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = match self.find.state() {
            BarState::Previewing => FindEvent::HidePreview,
            BarState::Hidden | BarState::Open => FindEvent::Hide,
        };
        self.send_find(event, window, cx);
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
        self.find.fill_pattern(window, cx);
    }
}

/// 描き方
impl FindBarView {
    /// 開いていれば検索バー（2 行）と、そのすぐ下に一括置換のプレビュー（出していれば）
    pub(super) fn render(&self, cx: &mut Context<DocumentView>) -> Option<AnyElement> {
        if !self.is_open() {
            return None;
        }
        let bar = &self.machine;
        let no_matches = bar.matches().is_empty();
        let toggle = |id: &'static str, label: &'static str, tooltip: &'static str, on: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .tooltip(tooltip)
                .selected(on)
        };
        // 閉じるボタンを右端に置き、残りの幅を検索欄とボタンで分ける（検索欄だけが縮む）
        let find_controls = h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(self.render_pattern(cx))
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
                    bar.pattern_kind() == PatternKind::Regex,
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
            );
        let find_row = h_flex().gap_1().child(find_controls).child(
            Button::new("hide")
                .ghost()
                .xsmall()
                .icon(IconName::X)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.send_find(FindEvent::Hide, window, cx);
                })),
        );
        let replace_row = self.render_replace_row(no_matches, cx);
        let theme = cx.theme();
        let bar = v_flex()
            .key_context(FIND_BAR_CONTEXT)
            .on_action(cx.listener(|this, _: &FocusNextFindField, window, cx| {
                this.find.move_field(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousFindField, window, cx| {
                this.find.move_field(window, cx);
            }))
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.tab_bar)
            .child(find_row)
            .child(replace_row);
        Some(
            v_flex()
                .flex_none()
                .child(bar)
                .children(self.preview.clone())
                .into_any_element(),
        )
    }

    /// 検索語の入力欄。右端に一致の数（正規表現が正しくなければ、そのことを赤で）を出す
    fn render_pattern(&self, cx: &App) -> impl gpui_kit::IntoElement {
        let bar = &self.machine;
        let theme = cx.theme();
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
        field_slot(
            PATTERN_ID,
            Input::new(&self.pattern)
                .small()
                .suffix(div().text_xs().text_color(count_color).child(count)),
        )
    }

    /// 2 行目: 置換文字列の入力欄と、置換・すべて置換・プレビュー・適用のボタン（適用はプレビュー中だけ押せる。
    /// 読み取り専用でも押せて、置換と同じく断られる。プレビューは出したまま）
    fn render_replace_row(&self, no_matches: bool, cx: &mut Context<DocumentView>) -> AnyElement {
        h_flex()
            .gap_1()
            .child(field_slot(
                REPLACEMENT_ID,
                Input::new(&self.replacement).small(),
            ))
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
                    // プレビュー中は当てるのと同じ（読み取り専用なら断って、プレビューは出したまま）
                    .on_click(cx.listener(|this, _, window, cx| match this.find.state() {
                        BarState::Previewing => this.apply_preview(window, cx),
                        BarState::Hidden | BarState::Open => {
                            this.send_find(FindEvent::ReplaceAll, window, cx);
                        }
                    })),
            )
            .child(
                Button::new("preview")
                    .ghost()
                    .xsmall()
                    .label(t("Preview"))
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_find(FindEvent::Preview, window, cx);
                    })),
            )
            .child(
                Button::new("apply")
                    .ghost()
                    .xsmall()
                    .label(t("Apply"))
                    .disabled(self.state() != BarState::Previewing)
                    .on_click(cx.listener(|this, _, window, cx| this.apply_preview(window, cx))),
            )
            .into_any_element()
    }
}

/// 入力欄を包む要素（押してフォーカスを移すテストが `id` で探す）。幅は [`FIELD_WIDTH`] まで広がり、
/// ウインドウが狭いときは縮む（並ぶボタンは縮まないので、ボタンが右端で切れない）
fn field_slot(id: &'static str, input: Input) -> impl gpui_kit::IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .max_w(FIELD_WIDTH)
        .child(input)
        .test_support()
}
