//! AI に頼むバー（エディタの上に出す）。
//!
//! 状態は `zz-core` の状態機械（`zz_core::app::ai::AiBar`）。[`AiBar`] がそれと入力欄・差分ビューア・
//! 動かしている外部コマンドをまとめて持つ。指示の入力欄・ボタンからの入力を [`AiEvent`] にして渡し、
//! 返った依頼（[`AiCommand`]）のうちバーの中で済むものは [`AiBar::handle`] が当て、エディタや知らせに
//! 触れるものは [`AiEffect`] として [`DocumentView`] に返す。外部コマンドは [`crate::ai_process`] で動かし、
//! 動かしている処理（`Task`）を捨てると止まる。
//!
//! - Enter で頼む（Shift+Enter で改行）。書き換えの結果を見ているときは Cmd-Enter（Linux は Ctrl-Enter）で適用
//! - 書き換えは差分ビューアで見せる。質問の答えはそのまま見せる
//! - Escape で閉じる（待っていれば取り消す）

use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement, StatefulInteractiveElement as _, Styled, Subscription, Task,
    Window, div, px,
};
use zz_core::app::ai::{AiBar as Machine, AiCommand, AiEvent, AiNotice, Stage, Ticket};
use zz_core::app::diff::Side;
use zz_core::app::document::Verdict;
use zz_core::config::AiConfig;
use zz_core::transform::{Edit, SelectionAfter};
use zz_core::vim::Event;

use super::chat::AiChat;
use super::editor::TextChange;
use super::{DocumentView, Label};
use crate::diff_rows::DiffRows;
use crate::host::{AiJob, Host};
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

/// AI のバーが [`DocumentView`] に頼むこと（effects as data）。
///
/// バーの中で済むこと（入力欄のフォーカス・外部コマンドの実行と取り消し・差分ビューア）は
/// [`AiBar::handle`] が済ませ、エディタ・フォーカスの置き場所・知らせに触れることだけを返す
pub(super) enum AiEffect {
    /// フォーカスをエディタ側へ戻す
    FocusEditor,
    /// 書き換えをテキストに当てる
    Apply(Edit),
    Notify(AiNotice),
}

/// AI に頼むもの: 選んだ所を書き換えるバーと、テキストを会話として送るチャット。
/// どちらも同じ設定（`config.ai`）と同じ外部コマンドを使う
pub(super) struct Ai {
    pub(super) bar: AiBar,
    pub(super) chat: AiChat,
}

/// AI に頼むバー: 状態機械・指示の入力欄・差分ビューア・動かしている外部コマンド
pub(super) struct AiBar {
    machine: Machine,
    input: Entity<TextareaState>,
    /// 書き換えの結果を見せる差分ビューア（見ているときだけ）
    review: Option<Entity<DiffRows>>,
    /// 動かしている AI のコマンド（捨てると止まる）
    running: Option<Task<()>>,
}

impl AiBar {
    /// 指示の入力欄を作る（Enter で頼み、書き換えを見ているときは Cmd-Enter で適用する）
    pub(super) fn new(window: &mut Window, cx: &mut Context<DocumentView>) -> (Self, Subscription) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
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
                    if *secondary && this.ai.bar.is_reviewing() {
                        this.apply_ai(window, cx);
                    } else {
                        this.submit_ai(window, cx);
                    }
                }
                _ => {}
            },
        );
        let bar = Self {
            machine: Machine::new(),
            input,
            review: None,
            running: None,
        };
        bar.label_inputs(t, window, cx);
        (bar, subscription)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(super) fn label_inputs(&self, label: Label, window: &mut Window, cx: &mut App) {
        let placeholder =
            zz_core::text!("Instruction for AI (Enter to run, Shift+Enter for a new line)");
        self.input.update(cx, |input, cx| {
            input.set_placeholder(label(placeholder), window, cx);
        });
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(super) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        vec![self.input.read(cx).presentation().placeholder().clone()]
    }

    /// 状態機械の今の段階（テストで確かめる）
    #[cfg(test)]
    pub(super) fn stage(&self) -> &zz_core::app::ai::Stage {
        self.machine.stage()
    }

    fn is_reviewing(&self) -> bool {
        matches!(self.machine.stage(), Stage::Reviewing { .. })
    }

    /// 起きたことを状態機械に渡す。バーの中で済む依頼は当て、[`DocumentView`] に頼むことを返す
    pub(super) fn handle(
        &mut self,
        event: AiEvent<'_>,
        config: &AiConfig,
        host: &dyn Host,
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) -> Vec<AiEffect> {
        let mut effects = Vec::new();
        for command in self.machine.handle(event) {
            match command {
                AiCommand::FocusInstruction => {
                    self.input.update(cx, |input, cx| input.focus(window, cx));
                }
                AiCommand::Run { prompt, ticket } => {
                    let command = config.command.as_str().to_string();
                    let job = host.run_ai(AiJob::Prompt { command, prompt });
                    self.run(ticket, job, window, cx);
                }
                AiCommand::RunWithFile {
                    prompt,
                    file_name,
                    contents,
                    ticket,
                } => {
                    let command = config.file_command.as_str().to_string();
                    let job = host.run_ai(AiJob::WithFile {
                        command,
                        prompt,
                        file_name,
                        contents,
                    });
                    self.run(ticket, job, window, cx);
                }
                AiCommand::Cancel => self.running = None,
                AiCommand::FocusEditor => effects.push(AiEffect::FocusEditor),
                AiCommand::Apply(edit) => effects.push(AiEffect::Apply(edit)),
                AiCommand::Notify(notice) => effects.push(AiEffect::Notify(notice)),
                AiCommand::Beep => {}
            }
        }
        self.sync_review(cx);
        effects
    }

    /// 外部コマンドを裏で動かし、終わったら結果を状態機械に渡す（前に動かしていたものは捨てて止める）
    fn run(
        &mut self,
        ticket: Ticket,
        job: impl Future<Output = Result<String, String>> + 'static,
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) {
        self.running = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let output = result.as_deref().map_err(String::as_str);
            let _ = this.update_in(cx, |this, window, cx| {
                this.ai.bar.running = None;
                this.send_ai(AiEvent::Finished { ticket, output }, window, cx);
            });
        }));
    }

    /// 書き換えの結果を見ているときだけ、差分ビューアを持つ
    fn sync_review(&mut self, cx: &mut Context<DocumentView>) {
        match self.machine.stage() {
            Stage::Reviewing {
                target,
                replacement,
            } => {
                if self.review.is_none() {
                    let old = Side {
                        title: t("Current").to_string(),
                        text: Arc::from(target.original()),
                    };
                    let new = Side {
                        title: "AI".to_string(),
                        text: Arc::from(replacement.as_str()),
                    };
                    self.review = Some(cx.new(|cx| DiffRows::new(old, new, cx)));
                }
            }
            _ => self.review = None,
        }
    }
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
    /// AI のバーに起きたことを渡し、返った依頼（エディタ・フォーカス・知らせ）を当てる
    pub(super) fn send_ai(
        &mut self,
        event: AiEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = self.host.clone();
        for effect in self
            .ai
            .bar
            .handle(event, &self.config.ai, host.as_ref(), window, cx)
        {
            match effect {
                AiEffect::FocusEditor => self.sync_focus(window, cx),
                AiEffect::Apply(edit) => self.apply_ai_edit(&edit, window, cx),
                AiEffect::Notify(notice) => self.notify(&notice),
            }
        }
        cx.notify();
    }

    /// AI の書き換えをテキストに当て、カーソルを置き直す
    fn apply_ai_edit(&mut self, edit: &Edit, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if let Some(replacement) = edit.merged(&text) {
            let change = TextChange::Replace {
                range: replacement.range,
                text: &replacement.text,
            };
            if self.change_text(change, window, cx) == Verdict::Block {
                return;
            }
        }
        if let SelectionAfter::Cursor(offset) = edit.selection {
            self.select(offset..offset, cx);
        }
        if self.vim.mode().types_text() {
            self.expect_current_selection(cx);
        } else {
            self.send(Event::Activated, window, cx);
        }
    }

    fn submit_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = (self.text(cx), self.state.read(cx).selected_range());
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
        // 止めるなら、AI の状態機械に当てたことを知らせない（バーを閉じずに書き換えを残す）
        if self.admit_edit(cx) == Verdict::Block {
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
}

/// 描き方
impl AiBar {
    /// 開いていれば AI のバー
    pub(super) fn render(&self, cx: &mut Context<DocumentView>) -> Option<AnyElement> {
        if self.machine.stage() == &Stage::Hidden {
            return None;
        }
        let running = matches!(self.machine.stage(), Stage::Running { .. });
        let input = self.input.clone();
        let muted = cx.theme().muted_foreground;
        let input_row = h_flex()
            .gap_2()
            .items_start()
            .child(ai_mark(muted))
            .child(div().flex_1().child(Textarea::new(&self.input).small()))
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
                    .on_click(move |_, _, cx| {
                        let text = input.read(cx).value().to_string();
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }),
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
        let detail = self.render_detail(cx).map(|(content, trailing)| {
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
                .on_action(cx.listener(DocumentView::hide_ai))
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
    fn render_detail(
        &self,
        cx: &mut Context<DocumentView>,
    ) -> Option<(AnyElement, Option<AnyElement>)> {
        let content = self.render_content(cx)?;
        let trailing = match self.machine.stage() {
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

    fn render_content(&self, cx: &mut Context<DocumentView>) -> Option<AnyElement> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        match self.machine.stage() {
            Stage::Hidden | Stage::Editing => None,
            Stage::Running { .. } => Some(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("Asking AI…"))
                    .into_any_element(),
            ),
            Stage::Reviewing { .. } => {
                let review = self.review.clone()?;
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
