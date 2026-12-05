//! AI とのチャット: タブのテキストの全体を会話として送り、返事を末尾に書き足す。
//!
//! チャットの画面はエディタそのもの（ふつうのテキストのタブ）で、専用のパネルは持たない。
//! 状態は `zz-core` の状態機械（`zz_core::app::ai_chat::Chat`。返事を待っているかだけ）。[`AiChat`] がそれと、
//! 動かしている外部コマンドを持つ。外部コマンドは AI に頼むバーと同じもの（設定の `[ai] command`）を
//! [`crate::host::Host::run_ai`] で動かし、動かしている処理（`Task`）を捨てると止まる（タブを閉じたときも）。
//!
//! - 送る（[`SendChat`]）: 表表示と読み取り専用のタブでは断る。待っている間は、もう一度送っても断る
//! - 待っている間はステータスバーに出す（[`DocumentView::chat_status`]）
//! - 返事は 1 回の置き換えで末尾に足す（「元に戻す」1 回で消える）

use std::sync::Arc;

use gpui_kit::{Context, Task, Window};
use zz_core::app::ai_chat::{Chat, ChatCommand, ChatEvent, ChatNotice, ChatTicket, CursorAfter};
use zz_core::app::document::{DocumentEvent, Verdict};
use zz_core::config::AppConfig;
use zz_core::vim::Event;

use super::DocumentView;
use super::editor::TextChange;
use super::messages::{Notice, Severity};
use crate::host::{AiJob, Host};
use crate::i18n::t;

gpui_kit::actions!(
    zz,
    [
        /// 今のタブのテキストの全体を会話として AI に送り、返事を末尾に書き足す
        SendChat,
        /// AI の返事を待つのをやめる
        StopChat,
    ]
);

/// AI とのチャット: 状態機械と、動かしている外部コマンド
#[derive(Default)]
pub(super) struct AiChat {
    machine: Chat,
    /// 動かしている AI のコマンド（捨てると止まる）
    running: Option<Task<()>>,
}

impl Notice for ChatNotice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }
}

impl DocumentView {
    /// AI とのチャットを始めるスクラッチパッド: Markdown で、利用者の発言の見出しから始める。
    /// 中身はふつうのテキストで、チャットという種類は持たない（[`SendChat`] はどのテキストのタブでも送れる）
    pub fn chat(
        config: AppConfig,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = zz_core::transform::ai_chat::new_chat();
        let end = text.len();
        let mut this = Self::scratch(config, host, text, window, cx);
        if let Some(markdown) = crate::languages::current().by_name("Markdown") {
            this.send_document(DocumentEvent::SetLanguage(markdown), window, cx);
        }
        // 見出しの下の行から書き始める
        this.restore_cursor(end, cx);
        this.send(Event::SelectionChanged, window, cx);
        this
    }

    /// 返事を待っている間、ステータスバーに出す文
    pub(super) fn chat_status(&self) -> Option<&'static str> {
        self.chat.machine.is_waiting().then(|| t("Asking AI…"))
    }

    pub(super) fn send_chat(&mut self, _: &SendChat, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_table() {
            self.notify(&ChatNotice::TableView);
            cx.notify();
            return;
        }
        // 読み取り専用のタブには返事を書き足せないので、送る前に止めて知らせる
        if self.admit_edit(cx) == Verdict::Block {
            return;
        }
        let text = self.text(cx);
        self.handle_chat(ChatEvent::Send { text: &text }, window, cx);
    }

    pub(super) fn stop_chat(&mut self, _: &StopChat, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_chat(ChatEvent::Stop, window, cx);
    }

    /// チャットの状態機械に起きたことを渡し、返った依頼を当てる
    fn handle_chat(&mut self, event: ChatEvent<'_>, window: &mut Window, cx: &mut Context<Self>) {
        for command in self.chat.machine.handle(event) {
            match command {
                ChatCommand::Run { prompt, ticket } => self.run_chat(prompt, ticket, window, cx),
                ChatCommand::Cancel => self.chat.running = None,
                ChatCommand::Append { text, cursor } => {
                    self.append_reply(&text, cursor, window, cx);
                }
                ChatCommand::Notify(notice) => self.notify(&notice),
            }
        }
        cx.notify();
    }

    /// 外部コマンドを裏で動かし、終わったら結果を状態機械に渡す
    fn run_chat(
        &mut self,
        prompt: String,
        ticket: ChatTicket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = self.config.ai.command.as_str().to_string();
        let job = self.host.run_ai(AiJob::Prompt { command, prompt });
        self.chat.running = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let output = result.as_deref().map_err(String::as_str);
            let _ = this.update_in(cx, |this, window, cx| {
                // 終わった。このあとに `.await` はないので、ここで自分を捨てても取り消しにはならない
                this.chat.running = None;
                let text = this.text(cx);
                let finished = ChatEvent::Finished {
                    ticket,
                    output,
                    text: &text,
                };
                this.handle_chat(finished, window, cx);
            });
        }));
    }

    /// 返事をテキストの末尾に足す（1 回の置き換え）。カーソルは、末尾へ移すか、今の所に置き直す
    fn append_reply(
        &mut self,
        reply: &str,
        cursor: CursorAfter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (end, selection) = {
            let state = self.state.read(cx);
            (state.text().len(), state.selected_range())
        };
        let change = TextChange::Replace {
            range: end..end,
            text: reply,
        };
        if self.change_text(change, window, cx) == Verdict::Block {
            return;
        }
        let after = end + reply.len();
        match cursor {
            CursorAfter::End => self.select(after..after, cx),
            CursorAfter::Keep => self.select(selection, cx),
        }
        if self.vim.mode().types_text() {
            self.expect_current_selection(cx);
        } else {
            self.send(Event::Activated, window, cx);
        }
    }
}
