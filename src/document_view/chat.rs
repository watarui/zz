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
//! - 返事を足すときは、利用者がしていることを邪魔しない: フォーカス・Vim のモードと打ちかけのキー・選択は
//!   そのまま。カーソルを末尾へ移すのは、送ってから何もしていないときだけ（[`DocumentView::chat_editing`]）
//! - 日本語入力の変換中に届いた返事は、変換が終わってから足す（[`DocumentView::resume_chat`]）
//! - 次の発言を書き始める行（見出しの下の、改行で終わるテキストの後ろの空の行）は、離れても押して戻れる
//!   （[`DocumentView::is_place_to_write`]）

use std::sync::Arc;

use gpui_kit::{App, Context, Focusable as _, Task, Window};
use zz_core::app::ai_chat::{
    Chat, ChatCommand, ChatEvent, ChatNotice, ChatTicket, CursorAfter, Editing, Screen,
};
use zz_core::app::document::{DocumentEvent, Verdict};
use zz_core::config::AppConfig;
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;
use super::editor::TextChange;
use super::messages::{Notice, Severity};
use crate::actions::{SendChat, StopChat};
use crate::host::{AiJob, Host};
use crate::i18n::t;
use crate::rope_text::RopeText;

/// AI とのチャット: 状態機械と、動かしている外部コマンド
#[derive(Default)]
pub(super) struct AiChat {
    machine: Chat,
    /// 動かしている AI のコマンド（捨てると止まる）
    running: Option<Task<()>>,
    /// チャットを始めたタブ（[`DocumentView::chat`]）か。本文の Enter で送り、Shift-Enter で改行する
    /// （キーの文脈 [`crate::actions::CHAT_CONTEXT`]）。セッションには残さない
    started_here: bool,
}

impl AiChat {
    /// 本文の Enter で送るか（チャットを始めたタブ）
    pub(super) fn sends_on_enter(&self) -> bool {
        self.started_here
    }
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
    /// 中身はふつうのテキストで、チャットという種類は持たない（[`SendChat`] はどのテキストのタブでも送れる）。
    /// このタブでだけ、本文の Enter で送る（Vim なら Insert モードの Enter。Shift-Enter が改行）
    pub fn chat(
        config: AppConfig,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = zz_core::transform::ai_chat::new_chat();
        let end = text.len();
        let mut this = Self::scratch(config, host, text, window, cx);
        this.chat.started_here = true;
        if let Some(markdown) = crate::languages::current().by_name("Markdown") {
            this.send_document(DocumentEvent::SetLanguage(markdown), window, cx);
        }
        // 見出しの下の行から書き始める
        this.restore_cursor(end, cx);
        this.send(Event::SelectionChanged, window, cx);
        this
    }

    /// `offset` が、このテキストで利用者が書く所として置く行か（今はチャットの次の発言を書き始める行だけ）。
    /// 改行で終わるテキストの後ろの空の行でも、ここなら押して入れる（[`Self::check_selection`] は置き直さない）
    pub(super) fn is_place_to_write(&self, offset: usize, cx: &App) -> bool {
        let text = RopeText(self.state.read(cx).text());
        zz_core::transform::ai_chat::is_next_turn_start(&text, offset)
    }

    /// 返事を待っている間、ステータスバーに出す文
    pub(super) fn chat_status(&self) -> Option<&'static str> {
        self.chat.machine.is_waiting().then(|| t("Asking AI…"))
    }

    pub(super) fn send_chat(&mut self, _: &SendChat, window: &mut Window, cx: &mut Context<Self>) {
        // 日本語入力の変換中の Enter は確定のためのもの（ふつうは入力メソッドが受け取り、ここまで届かない）。
        // 送らず、改行もしない
        if self.state.read(cx).is_composing() {
            return;
        }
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
        let selection = self.state.read(cx).selected_range();
        let send = ChatEvent::Send {
            text: &text,
            selection,
        };
        self.handle_chat(send, window, cx);
    }

    /// 利用者が今していること（返事を足すときに、邪魔をしないために見る）。
    ///
    /// 打ちかけのものがないのは、このタブの入力欄（検索・AI・コマンドライン）にフォーカスがなく、表表示でなく、
    /// エディタに直接打つ（Vim OFF か Insert モード）か、Normal モードでキーの途中でないとき。
    /// このタブを選んでいない（フォーカスがほかのタブやパレットにある）ときも、本文で何かの途中でなければ含める
    fn chat_editing(&self, window: &Window, cx: &App) -> Editing {
        let state = self.state.read(cx);
        if state.is_composing() {
            return Editing::Composing;
        }
        let on_text =
            self.focus.holder.is_focused(window) || state.focus_handle(cx).is_focused(window);
        let in_a_field = self.is_active(window, cx) && !on_text;
        let settled = self.typing_directly()
            || (self.vim.mode() == ModeKind::Normal && self.vim.machine.pending_keys().is_empty());
        if in_a_field || self.shows_table() || !settled {
            Editing::Busy
        } else {
            Editing::Idle
        }
    }

    /// 変換中に届いた返事を持っていて、変換が終わっていたら足す（エディタコンポーネントの状態が変わるたびに呼ぶ）
    pub(super) fn resume_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chat.machine.holds_reply() || self.state.read(cx).is_composing() {
            return;
        }
        // 版はテキストの変化の知らせが届いてから上がるので、版ごとの写し（`Self::text`）は古いかもしれない。
        // 変換のあとに 1 回だけのことなので、エディタコンポーネントから写す
        let text = self.state.read(cx).text().to_string();
        let screen = Screen {
            text: &text,
            selection: self.state.read(cx).selected_range(),
            editing: self.chat_editing(window, cx),
        };
        self.handle_chat(ChatEvent::Resumed { screen }, window, cx);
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
                let screen = Screen {
                    text: &text,
                    selection: this.state.read(cx).selected_range(),
                    editing: this.chat_editing(window, cx),
                };
                let finished = ChatEvent::Finished {
                    ticket,
                    output,
                    screen,
                };
                this.handle_chat(finished, window, cx);
            });
        }));
    }

    /// 返事をテキストの末尾に足す（1 回の置き換え）。カーソルは、末尾へ移すか、今の所に置き直す。
    ///
    /// フォーカスと Vim のモード・打ちかけのキーには触れない（Vim には、末尾へ移したときに選択が変わったと
    /// 知らせるだけ。Normal モードで置ける位置に直してもらう）
    fn append_reply(
        &mut self,
        reply: &str,
        cursor: CursorAfter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (end, selection, reversed, scroll) = {
            let state = self.state.read(cx);
            let reversed = state.is_selection_reversed();
            let scroll = state.scroll_offset();
            (state.text().len(), state.selected_range(), reversed, scroll)
        };
        let change = TextChange::Replace {
            range: end..end,
            text: reply,
        };
        if self.change_text(change, window, cx) == Verdict::Block {
            return;
        }
        match cursor {
            CursorAfter::End => {
                self.place_cursor(end + reply.len(), cx);
                if !self.typing_directly() {
                    self.send(Event::SelectionChanged, window, cx);
                }
            }
            // 足すために末尾へ動かした選択を、向きも含めて置き直す。「次の同じ語を選ぶ」で足していた選択も
            // 選び直す（エディタコンポーネントには、選択を動かさずに範囲を置き換える口がない）。画面は、
            // 末尾へ行って戻るとカーソルの見える所へ動いてしまうので、足す前のスクロールに戻す
            CursorAfter::Keep => {
                let added = self.occurrences.len() > 1 && self.occurrences.contains(&selection);
                if added {
                    self.select_block(self.occurrences.clone(), cx);
                } else {
                    self.state.update(cx, |state, cx| {
                        state.set_selected_range_with_direction(selection, reversed, cx);
                    });
                }
                self.state
                    .update(cx, |state, cx| state.set_scroll_offset(scroll, cx));
                self.expect_current_selection(cx);
            }
        }
    }
}
