//! AI に頼むバー（エディタの上に出す）。
//!
//! 状態は `zz-core` の状態機械（[`AiBar`]）。ここは指示の入力欄・ボタンからの入力を [`AiEvent`] にして渡し、
//! 返った依頼（[`AiCommand`]）を解釈する。外部コマンドは [`crate::ai_process`] で動かし、
//! 動かしている処理（`Task`）を捨てると止まる。
//!
//! - Enter で頼む（Shift+Enter で改行）。書き換えの結果を見ているときは Cmd-Enter（Linux は Ctrl-Enter）で適用
//! - 書き換えは差分ビューアで見せる。質問の答えはそのまま見せる
//! - Escape で閉じる（待っていれば取り消す）

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement, StatefulInteractiveElement as _, Styled, Subscription, Window,
    div, px,
};
use zz_core::app::ai::{AiCommand, AiEvent, Stage};
use zz_core::app::diff::{Diff, Side};
use zz_core::app::document::{DocumentNotice, Verdict};
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;
use crate::diff_rows::DiffRows;
use crate::i18n::t;

gpui_kit::actions!(
    zz,
    [
        /// AI に頼むバーを開く
        ShowAi,
        /// AI に頼むバーを閉じる（待っていれば取り消す）
        HideAi,
    ]
);

/// AI のバーのキーの文脈（`Escape` で閉じる）
pub const CONTEXT: &str = "AiBar";

/// 書き換えの差分を見せる高さ
const REVIEW_HEIGHT: f32 = 320.;

/// 答えを見せる高さの上限
const ANSWER_HEIGHT: f32 = 240.;

pub fn create(
    window: &mut Window,
    cx: &mut Context<DocumentView>,
) -> (Entity<TextareaState>, Subscription) {
    let input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(1, 6)
            .submit_on_enter(true)
            .placeholder(t(
                "Instruction for AI (Enter to run, Shift+Enter for a new line)",
            ))
    });
    let subscription = cx.subscribe_in(
        &input,
        window,
        |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value();
                this.send_ai(AiEvent::InstructionChanged(&text), window, cx);
            }
            // Shift+Enter は改行（エディタコンポーネントが入れる）。そのときも PressEnter は届くので、実行しない
            InputEvent::PressEnter { shift: true, .. } => {}
            InputEvent::PressEnter { secondary, .. } => {
                let reviewing = matches!(this.ai.stage(), Stage::Reviewing { .. });
                if *secondary && reviewing {
                    this.apply_ai(window, cx);
                } else {
                    this.submit_ai(window, cx);
                }
            }
            _ => {}
        },
    );
    (input, subscription)
}

/// バーの左端の印（光る杖のアイコン）。入力欄の 1 行目の高さに合わせる
fn ai_mark(color: gpui_kit::Hsla) -> gpui_kit::Div {
    div().pt(px(5.)).child(
        Icon::new(gpui_kit::assets::IconName::WandSparkles)
            .small()
            .text_color(color),
    )
}

/// アイコンのボタン 1 つ分の、見えない場所取り（上の行のボタンと列をそろえる）
fn icon_space(id: &'static str, icon: gpui_kit::assets::IconName) -> AnyElement {
    div()
        .invisible()
        .child(Button::new(id).ghost().xsmall().icon(icon))
        .into_any_element()
}

impl DocumentView {
    /// AI のバーに起きたことを渡し、返った依頼を当てる
    pub(super) fn send_ai(
        &mut self,
        event: AiEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for command in self.ai.handle(event) {
            match command {
                AiCommand::FocusInstruction => {
                    self.ai_input
                        .update(cx, |input, cx| input.focus(window, cx));
                }
                AiCommand::FocusEditor => self.sync_focus(window, cx),
                AiCommand::Run { prompt, ticket } => {
                    let command = self.config.ai.command.as_str().to_string();
                    self.ai_running = Some(cx.spawn_in(window, async move |this, cx| {
                        let result = crate::ai_process::run(command, prompt).await;
                        let output = match &result {
                            Ok(output) => Ok(output.as_str()),
                            Err(message) => Err(message.as_str()),
                        };
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.ai_running = None;
                            this.send_ai(AiEvent::Finished { ticket, output }, window, cx);
                        });
                    }));
                }
                AiCommand::RunWithFile {
                    prompt,
                    file_name,
                    contents,
                    ticket,
                } => {
                    let command = self.config.ai.file_command.as_str().to_string();
                    self.ai_running = Some(cx.spawn_in(window, async move |this, cx| {
                        let result =
                            crate::ai_process::run_with_file(command, prompt, file_name, contents)
                                .await;
                        let output = match &result {
                            Ok(output) => Ok(output.as_str()),
                            Err(message) => Err(message.as_str()),
                        };
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.ai_running = None;
                            this.send_ai(AiEvent::Finished { ticket, output }, window, cx);
                        });
                    }));
                }
                AiCommand::Cancel => self.ai_running = None,
                AiCommand::Apply(edit) => {
                    let text = self.text(cx);
                    if let Some(replacement) = edit.merged(&text) {
                        self.replace(replacement.range, &replacement.text, window, cx);
                    }
                    if let zz_core::transform::edit::SelectionAfter::Cursor(offset) = edit.selection
                    {
                        self.select(offset..offset, cx);
                    }
                    if self.vim.mode() == ModeKind::Insert {
                        self.expected_selection = self.state.read(cx).selected_range();
                    } else {
                        self.send(Event::Activated, window, cx);
                    }
                }
                AiCommand::Notify(notice) => {
                    self.notify_message(crate::i18n::render(&notice.message()), notice.is_error());
                }
                AiCommand::Beep => {}
            }
        }
        self.sync_ai_review(cx);
        cx.notify();
    }

    /// 書き換えの結果を見ているときだけ、差分ビューアを持つ
    fn sync_ai_review(&mut self, cx: &mut Context<Self>) {
        match self.ai.stage() {
            Stage::Reviewing {
                target,
                replacement,
            } => {
                if self.ai_review.is_none() {
                    let diff = Diff::new(
                        Side {
                            title: t("Current").to_string(),
                            text: target.original().to_string(),
                        },
                        Side {
                            title: "AI".to_string(),
                            text: replacement.clone(),
                        },
                    );
                    self.ai_review = Some(cx.new(|cx| DiffRows::new(diff, cx)));
                }
            }
            _ => self.ai_review = None,
        }
    }

    fn submit_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = {
            let state = self.state.read(cx);
            (state.text().to_string(), state.selected_range())
        };
        let file_name = self
            .document
            .path()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let language = self.document.language().clone();
        let format = (!language.is_plain()).then(|| language.name());
        self.send_ai(
            AiEvent::Submit {
                text: &text,
                selection,
                file_name: file_name.as_deref(),
                format,
            },
            window,
            cx,
        );
    }

    fn apply_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.judge_edit() == Verdict::Block {
            self.notify_message(
                crate::i18n::render(&DocumentNotice::EditBlocked.message()),
                true,
            );
            cx.notify();
            return;
        }
        let text = self.text(cx);
        self.send_ai(AiEvent::Apply { text: &text }, window, cx);
    }

    pub(super) fn show_ai(&mut self, _: &ShowAi, window: &mut Window, cx: &mut Context<Self>) {
        self.send_ai(AiEvent::Show, window, cx);
    }

    pub(super) fn hide_ai(&mut self, _: &HideAi, window: &mut Window, cx: &mut Context<Self>) {
        self.send_ai(AiEvent::Hide, window, cx);
    }

    /// 開いていれば AI のバー
    pub(super) fn render_ai_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.ai.stage() == &Stage::Hidden {
            return None;
        }
        let running = matches!(self.ai.stage(), Stage::Running { .. });
        let muted = cx.theme().muted_foreground;
        let input_row = h_flex()
            .gap_2()
            .items_start()
            .child(ai_mark(muted))
            .child(div().flex_1().child(Textarea::new(&self.ai_input).small()))
            .child(
                Button::new("ai-run")
                    .ghost()
                    .xsmall()
                    .label(if running { t("Stop") } else { t("Run") })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if running {
                            this.send_ai(AiEvent::Hide, window, cx);
                        } else {
                            this.submit_ai(window, cx);
                        }
                    })),
            )
            // 指示をコピー（答えのコピーと同じ列に置く）
            .child(
                Button::new("ai-copy-instruction")
                    .ghost()
                    .xsmall()
                    .icon(gpui_kit::assets::IconName::Copy)
                    .tooltip(t("Copy instruction"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let text = this.ai_input.read(cx).value().to_string();
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    })),
            )
            .child(
                Button::new("ai-hide")
                    .ghost()
                    .xsmall()
                    .icon(gpui_kit::assets::IconName::X)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_ai(AiEvent::Hide, window, cx);
                    })),
            );
        // 待っている・差分・答えは、入力欄と左右の端をそろえて下に並べる
        let detail = self.render_ai_detail(cx).map(|(content, trailing)| {
            let run_label = if running { t("Stop") } else { t("Run") };
            h_flex()
                .gap_2()
                .items_start()
                // 入力欄の行と同じ幅の見えない要素を両側に置いて、端をそろえる
                .child(div().invisible().child(ai_mark(muted)))
                .child(div().flex_1().min_w_0().child(content))
                .child(
                    div().invisible().child(
                        Button::new("ai-run-space")
                            .ghost()
                            .xsmall()
                            .label(run_label),
                    ),
                )
                // コピーのアイコンは、答えの 1 行目の高さ（枠の内側の余白の分だけ下）に置く
                .child(div().pt(px(5.)).child(trailing.unwrap_or_else(|| {
                    icon_space("ai-copy-space", gpui_kit::assets::IconName::Copy)
                })))
                .child(icon_space("ai-hide-space", gpui_kit::assets::IconName::X))
        });
        let theme = cx.theme();
        Some(
            v_flex()
                .key_context(CONTEXT)
                .on_action(cx.listener(Self::hide_ai))
                .gap_1()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .child(input_row)
                .children(detail)
                .into_any_element(),
        )
    }

    /// 段階ごとの中身（待っている・差分・答え）と、右端（閉じるボタンの下）に置くボタン
    fn render_ai_detail(&self, cx: &mut Context<Self>) -> Option<(AnyElement, Option<AnyElement>)> {
        let content = self.render_ai_content(cx)?;
        let trailing = match self.ai.stage() {
            Stage::Answered(answer) => {
                let copied = answer.clone();
                Some(
                    Button::new("ai-copy")
                        .ghost()
                        .xsmall()
                        .icon(gpui_kit::assets::IconName::Copy)
                        .tooltip(t("Copy answer"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                        })
                        .into_any_element(),
                )
            }
            _ => None,
        };
        Some((content, trailing))
    }

    fn render_ai_content(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        match self.ai.stage() {
            Stage::Hidden | Stage::Editing => None,
            Stage::Running { .. } => Some(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("Asking AI…"))
                    .into_any_element(),
            ),
            Stage::Reviewing { .. } => {
                let review = self.ai_review.clone()?;
                let apply_key = if cfg!(target_os = "macos") {
                    t("Apply (⌘↩)")
                } else {
                    t("Apply (Ctrl+Enter)")
                };
                Some(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .h(px(REVIEW_HEIGHT))
                                .border_1()
                                .border_color(border)
                                .child(review),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new("ai-apply")
                                        .primary()
                                        .xsmall()
                                        .label(apply_key)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_ai(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("ai-discard")
                                        .ghost()
                                        .xsmall()
                                        .label(t("Discard"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.send_ai(AiEvent::Discard, window, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
            // 答えは入力欄と同じ枠の形にして、その下に並べる
            Stage::Answered(answer) => Some(
                div()
                    .id("ai-answer")
                    .max_h(px(ANSWER_HEIGHT))
                    .overflow_y_scroll()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(theme.background)
                    .text_sm()
                    .child(answer.clone())
                    .into_any_element(),
            ),
        }
    }
}
