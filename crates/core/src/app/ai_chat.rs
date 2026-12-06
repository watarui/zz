//! AI とのチャットの状態機械（sans-IO）。
//!
//! チャットはふつうのテキストのタブで、送るたびにテキストの全体を会話として AI に渡し、返事を末尾に書き足す。
//! 会話の状態はテキストだけ（過去の発言を書き直して送り直せる）。ここが持つのは「返事を待っているか」だけ。
//!
//! [`ChatEvent::Send`] → [`ChatCommand::Run`] で Shell に外部コマンドの実行を頼む → 結果を
//! [`ChatEvent::Finished`] で受け取り、[`ChatCommand::Append`] で末尾に足す文字列を返す。
//! 結果には頼んだときの番号（[`ChatTicket`]）を付け、止めたあとに古い結果が届いても使わない。
//!
//! 返事は、利用者がしていることを邪魔しないように足す。カーソルを末尾（次の発言を書く行）へ移すのは、
//! 送ってから何もしていないとき（[`Editing::Idle`] で、テキストも選択も送ったときのまま）だけ。
//! 日本語入力の変換中（[`Editing::Composing`]）に届いた返事は持っておき、変換が終わったと Shell が知らせたとき
//! （[`ChatEvent::Resumed`]）に足す（変換中にテキストを変えると、未確定の文字が壊れる）。

use std::ops::Range;

use crate::i18n::Message;
use crate::transform::ai_chat;

/// 頼んだ回の番号
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatTicket(u64);

/// 会話として渡すテキストの上限（バイト）。モデルが一度に読める量に収まる目安（AI に頼むバーと同じ）
pub(crate) const MAX_CHAT_BYTES: usize = super::ai::MAX_INPUT_BYTES;

/// 利用者が今していること（返事を足すときに、邪魔をしないために見る）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editing {
    /// 打ちかけのものがない（ほかの入力欄で打っていない。Vim なら Normal モードでキーの途中でないか、
    /// 文字を直接打つ Insert モード）
    Idle,
    /// 何かの途中（検索バーなどの入力欄・Vim のコマンドライン・キーの途中・Visual モードなど）
    Busy,
    /// 日本語入力の変換中（未確定の文字がある）
    Composing,
}

/// 今の画面: テキストの全体・選択・利用者がしていること
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen<'a> {
    pub text: &'a str,
    pub selection: Range<usize>,
    pub editing: Editing,
}

/// 外から起きたこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatEvent<'a> {
    /// 今のテキストの全体を会話として送る（`selection` は、返事が届くまでに動いたかを見るために覚える）
    Send {
        text: &'a str,
        selection: Range<usize>,
    },
    /// 外部コマンドが終わった。失敗なら利用者に見せる文
    Finished {
        ticket: ChatTicket,
        output: Result<&'a str, &'a str>,
        screen: Screen<'a>,
    },
    /// 画面が変わった（変換が終わったかもしれない）。持っている返事があれば足す
    Resumed { screen: Screen<'a> },
    /// 待つのをやめる（持っている返事も捨てる）
    Stop,
}

/// Shell にしてほしいこと（effects as data）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatCommand {
    /// 外部コマンドに `prompt` を標準入力で渡して実行する
    Run {
        prompt: String,
        ticket: ChatTicket,
    },
    /// 実行中のものを止める
    Cancel,
    /// テキストの末尾に `text` を書き足す（1 回の置き換え。「元に戻す」1 回で消える）
    Append {
        text: String,
        cursor: CursorAfter,
    },
    Notify(ChatNotice),
}

/// 返事を足したあとのカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorAfter {
    /// 末尾（次の発言を書く行）へ。送ってから利用者が何もしていないとき
    End,
    /// 動かさない。待っている間に利用者が編集・移動していたときや、何かの途中のとき
    /// （打っている所・選択・モードを動かさない）
    Keep,
}

/// 利用者に知らせること
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatNotice {
    /// 送るものがない（テキストが空白だけ）
    NothingToSend,
    /// 会話が大きすぎる
    TooLarge,
    /// 前の返事をまだ待っている
    StillWaiting,
    /// 表表示では送れない（Shell が、送る前に確かめて出す）
    TableView,
    Failed(String),
    EmptyReply,
    Stopped,
}

impl ChatNotice {
    #[must_use]
    pub fn is_error(&self) -> bool {
        !matches!(self, Self::Stopped)
    }

    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::NothingToSend => Message::new("AI: Nothing to send"),
            Self::TooLarge => {
                crate::message!("AI: Cannot send a chat over {} KB", MAX_CHAT_BYTES / 1024)
            }
            Self::StillWaiting => Message::new("AI: Still waiting for the reply"),
            Self::TableView => Message::new("AI: Cannot send a chat from the table view"),
            Self::Failed(message) => crate::message!("AI: {}", message),
            Self::EmptyReply => Message::new("AI: The reply was empty"),
            Self::Stopped => Message::new("AI: Stopped waiting for the reply"),
        }
    }
}

/// 送ったときの画面（返事を足すときに、変わっていないかを見る）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    text: String,
    selection: Range<usize>,
}

impl Sent {
    /// 返事を足したあとのカーソル: 送ってから何もしていなければ末尾へ
    fn cursor_after(&self, screen: &Screen<'_>) -> CursorAfter {
        let untouched = screen.editing == Editing::Idle
            && self.text == screen.text
            && self.selection == screen.selection;
        if untouched {
            CursorAfter::End
        } else {
            CursorAfter::Keep
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    /// 返事を待っている
    Waiting { ticket: ChatTicket, sent: Sent },
    /// 変換中に届いた返事（AI のコマンドの出力）を持っている
    Holding { sent: Sent, output: String },
}

#[derive(Debug, Clone, Default)]
pub struct Chat {
    state: State,
    last_ticket: u64,
}

impl Chat {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返事を待っているか（届いた返事を、足さずに持っている間も含む）
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.state != State::Idle
    }

    /// 変換中に届いた返事を持っているか（Shell は、持っている間だけ [`ChatEvent::Resumed`] を送ればよい）
    #[must_use]
    pub fn holds_reply(&self) -> bool {
        matches!(self.state, State::Holding { .. })
    }

    pub fn handle(&mut self, event: ChatEvent<'_>) -> Vec<ChatCommand> {
        match event {
            ChatEvent::Send { text, selection } => self.send(text, selection),
            ChatEvent::Finished {
                ticket,
                output,
                screen,
            } => self.finish(ticket, output, &screen),
            ChatEvent::Resumed { screen } => self.resume(&screen),
            ChatEvent::Stop => match std::mem::take(&mut self.state) {
                State::Idle => Vec::new(),
                State::Waiting { .. } | State::Holding { .. } => vec![
                    ChatCommand::Cancel,
                    ChatCommand::Notify(ChatNotice::Stopped),
                ],
            },
        }
    }

    fn send(&mut self, text: &str, selection: Range<usize>) -> Vec<ChatCommand> {
        let refusal = if self.is_waiting() {
            Some(ChatNotice::StillWaiting)
        } else if text.trim().is_empty() || ai_chat::awaits_the_next_turn(text) {
            Some(ChatNotice::NothingToSend)
        } else if text.len() > MAX_CHAT_BYTES {
            Some(ChatNotice::TooLarge)
        } else {
            None
        };
        if let Some(notice) = refusal {
            return vec![ChatCommand::Notify(notice)];
        }
        self.last_ticket += 1;
        let ticket = ChatTicket(self.last_ticket);
        self.state = State::Waiting {
            ticket,
            sent: Sent {
                text: text.to_string(),
                selection,
            },
        };
        vec![ChatCommand::Run {
            prompt: ai_chat::prompt(text),
            ticket,
        }]
    }

    fn finish(
        &mut self,
        ticket: ChatTicket,
        output: Result<&str, &str>,
        screen: &Screen<'_>,
    ) -> Vec<ChatCommand> {
        let sent = match std::mem::take(&mut self.state) {
            State::Waiting {
                ticket: waited,
                sent,
            } if waited == ticket => sent,
            // 止めたあと・送り直したあとに届いた古い結果は使わない
            other => {
                self.state = other;
                return Vec::new();
            }
        };
        match output {
            Err(message) => vec![ChatCommand::Notify(ChatNotice::Failed(message.to_string()))],
            Ok(output) => self.append(sent, output.to_string(), screen),
        }
    }

    fn resume(&mut self, screen: &Screen<'_>) -> Vec<ChatCommand> {
        match std::mem::take(&mut self.state) {
            State::Holding { sent, output } => self.append(sent, output, screen),
            other => {
                self.state = other;
                Vec::new()
            }
        }
    }

    /// 届いた返事を足す。変換中なら、足さずに持っておく（空の返事は持たずに、すぐ知らせる）
    fn append(&mut self, sent: Sent, output: String, screen: &Screen<'_>) -> Vec<ChatCommand> {
        let Some(suffix) = ai_chat::reply_suffix(screen.text, &output) else {
            return vec![ChatCommand::Notify(ChatNotice::EmptyReply)];
        };
        if screen.editing == Editing::Composing {
            self.state = State::Holding { sent, output };
            return Vec::new();
        }
        vec![ChatCommand::Append {
            text: suffix,
            cursor: sent.cursor_after(screen),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 何もしていない画面（カーソルは先頭）
    fn idle(text: &str) -> Screen<'_> {
        Screen {
            text,
            selection: 0..0,
            editing: Editing::Idle,
        }
    }

    /// 送るところまで（カーソルは先頭）。返った番号と指示文
    fn send(chat: &mut Chat, text: &str) -> (ChatTicket, String) {
        let commands = chat.handle(ChatEvent::Send {
            text,
            selection: 0..0,
        });
        assert_eq!(commands.len(), 1, "{commands:?}");
        commands
            .into_iter()
            .find_map(|command| match command {
                ChatCommand::Run { prompt, ticket } => Some((ticket, prompt)),
                _ => None,
            })
            .unwrap()
    }

    fn reply<'a>(ticket: ChatTicket, output: &'a str, text: &'a str) -> ChatEvent<'a> {
        ChatEvent::Finished {
            ticket,
            output: Ok(output),
            screen: idle(text),
        }
    }

    /// 返事を足す依頼のカーソル（足さなかったら `None`）
    fn cursor_of(commands: &[ChatCommand]) -> Option<CursorAfter> {
        match commands {
            [ChatCommand::Append { cursor, .. }] => Some(*cursor),
            _ => None,
        }
    }

    #[test]
    fn sends_whole_text_and_appends_the_reply() {
        let mut chat = Chat::new();
        let text = "## You\n\nhello\n";
        let (ticket, prompt) = send(&mut chat, text);
        assert!(prompt.contains(text));
        assert!(chat.is_waiting());
        assert_eq!(
            chat.handle(reply(ticket, "hi!", text)),
            [ChatCommand::Append {
                text: "\n## AI\n\nhi!\n\n## You\n\n".to_string(),
                cursor: CursorAfter::End,
            }]
        );
        assert!(!chat.is_waiting());
    }

    #[test]
    fn reply_goes_to_the_end_of_the_edited_text_without_moving_the_cursor() {
        let mut chat = Chat::new();
        let (ticket, _) = send(&mut chat, "q\n");
        assert_eq!(
            chat.handle(reply(ticket, "a", "q\n\nmore")),
            [ChatCommand::Append {
                text: "\n\n## AI\n\na\n\n## You\n\n".to_string(),
                cursor: CursorAfter::Keep,
            }]
        );
    }

    #[test]
    fn second_send_while_waiting_is_refused() {
        let mut chat = Chat::new();
        let (ticket, _) = send(&mut chat, "q");
        let again = ChatEvent::Send {
            text: "q",
            selection: 0..0,
        };
        assert_eq!(
            chat.handle(again),
            [ChatCommand::Notify(ChatNotice::StillWaiting)]
        );
        // 待っている回はそのまま
        assert!(matches!(
            chat.handle(reply(ticket, "a", "q")).as_slice(),
            [ChatCommand::Append { .. }]
        ));
    }

    #[test]
    fn blank_or_huge_text_is_not_sent() {
        let mut chat = Chat::new();
        let blank = ChatEvent::Send {
            text: " \n",
            selection: 0..0,
        };
        assert_eq!(
            chat.handle(blank),
            [ChatCommand::Notify(ChatNotice::NothingToSend)]
        );
        // 利用者の見出しの下がまだ空（新しいチャット・返事のあと）
        for text in [
            "## You\n\n",
            "## You\n\nhello\n\n## AI\n\nhi!\n\n## You\n\n  \n",
        ] {
            let empty_turn = ChatEvent::Send {
                text,
                selection: 0..0,
            };
            assert_eq!(
                chat.handle(empty_turn),
                [ChatCommand::Notify(ChatNotice::NothingToSend)],
                "{text:?}"
            );
        }
        let huge = "a".repeat(MAX_CHAT_BYTES + 1);
        let too_large = ChatEvent::Send {
            text: &huge,
            selection: 0..0,
        };
        assert_eq!(
            chat.handle(too_large),
            [ChatCommand::Notify(ChatNotice::TooLarge)]
        );
        assert!(!chat.is_waiting());
        // 上限ちょうどは送る
        send(&mut chat, &huge[1..]);
    }

    #[test]
    fn stopping_cancels_and_ignores_the_stale_reply() {
        let mut chat = Chat::new();
        assert_eq!(chat.handle(ChatEvent::Stop), []);
        let (ticket, _) = send(&mut chat, "q");
        assert_eq!(
            chat.handle(ChatEvent::Stop),
            [
                ChatCommand::Cancel,
                ChatCommand::Notify(ChatNotice::Stopped)
            ]
        );
        assert_eq!(chat.handle(reply(ticket, "a", "q")), []);
        // 送り直したあとに、前の回の返事が届いても使わない
        let (second, _) = send(&mut chat, "q");
        assert_ne!(ticket, second);
        assert_eq!(chat.handle(reply(ticket, "a", "q")), []);
        assert!(chat.is_waiting());
    }

    #[test]
    fn failure_and_empty_reply_notify_and_allow_retry() {
        let mut chat = Chat::new();
        let (ticket, _) = send(&mut chat, "q");
        let failed = chat.handle(ChatEvent::Finished {
            ticket,
            output: Err("command not found"),
            screen: idle("q"),
        });
        assert_eq!(
            failed,
            [ChatCommand::Notify(ChatNotice::Failed(
                "command not found".to_string()
            ))]
        );
        let (ticket, _) = send(&mut chat, "q");
        assert_eq!(
            chat.handle(reply(ticket, " \n", "q")),
            [ChatCommand::Notify(ChatNotice::EmptyReply)]
        );
        assert!(!chat.is_waiting());
    }

    /// カーソルを末尾へ移すのは、送ってから何もしていないときだけ: テキストも選択も同じで、何の途中でもない
    #[test]
    fn cursor_moves_to_the_end_only_when_nothing_was_touched() {
        let after = |screen: Screen<'_>| {
            let mut chat = Chat::new();
            let (ticket, _) = send(&mut chat, "q");
            cursor_of(&chat.handle(ChatEvent::Finished {
                ticket,
                output: Ok("a"),
                screen,
            }))
        };
        assert_eq!(after(idle("q")), Some(CursorAfter::End));
        assert_eq!(after(idle("q!")), Some(CursorAfter::Keep));
        let moved = Screen {
            selection: 1..1,
            ..idle("q")
        };
        assert_eq!(after(moved), Some(CursorAfter::Keep));
        let busy = Screen {
            editing: Editing::Busy,
            ..idle("q")
        };
        assert_eq!(after(busy), Some(CursorAfter::Keep));
    }

    /// 変換中に届いた返事は持っておき、変換が終わってから、そのときのテキストの末尾に足す。
    /// 持っている間は待っている扱い（もう一度は送れない）
    #[test]
    fn reply_arriving_during_a_composition_is_held_until_it_ends() {
        let composing = |text| Screen {
            editing: Editing::Composing,
            ..idle(text)
        };
        let mut chat = Chat::new();
        let (ticket, _) = send(&mut chat, "q\n");
        let finished = ChatEvent::Finished {
            ticket,
            output: Ok("a"),
            screen: composing("あq\n"),
        };
        assert_eq!(chat.handle(finished), []);
        assert!(chat.is_waiting() && chat.holds_reply());
        let again = ChatEvent::Send {
            text: "q",
            selection: 0..0,
        };
        assert_eq!(
            chat.handle(again),
            [ChatCommand::Notify(ChatNotice::StillWaiting)]
        );
        // まだ変換中なら、持ったまま
        let still = ChatEvent::Resumed {
            screen: composing("あいq\n"),
        };
        assert_eq!(chat.handle(still), []);
        assert!(chat.holds_reply());
        let ended = ChatEvent::Resumed {
            screen: idle("亜q\n"),
        };
        assert_eq!(
            chat.handle(ended),
            [ChatCommand::Append {
                text: "\n## AI\n\na\n\n## You\n\n".to_string(),
                cursor: CursorAfter::Keep,
            }]
        );
        assert!(!chat.is_waiting() && !chat.holds_reply());
        // 足したあとの知らせでは、もう何もしない
        let later = ChatEvent::Resumed { screen: idle("x") };
        assert_eq!(chat.handle(later), []);
    }

    /// 持っている返事は、止めると捨てる。空の返事と失敗は、変換中でも持たずにすぐ知らせる
    #[test]
    fn held_reply_is_dropped_by_stop_and_nothing_empty_is_held() {
        let composing = Screen {
            editing: Editing::Composing,
            ..idle("あq")
        };
        let mut chat = Chat::new();
        let (ticket, _) = send(&mut chat, "q");
        let finished = ChatEvent::Finished {
            ticket,
            output: Ok("a"),
            screen: composing.clone(),
        };
        assert_eq!(chat.handle(finished), []);
        assert_eq!(
            chat.handle(ChatEvent::Stop),
            [
                ChatCommand::Cancel,
                ChatCommand::Notify(ChatNotice::Stopped)
            ]
        );
        assert_eq!(chat.handle(ChatEvent::Resumed { screen: idle("q") }), []);
        assert!(!chat.is_waiting());

        let (ticket, _) = send(&mut chat, "q");
        let empty = ChatEvent::Finished {
            ticket,
            output: Ok(" \n"),
            screen: composing.clone(),
        };
        assert_eq!(
            chat.handle(empty),
            [ChatCommand::Notify(ChatNotice::EmptyReply)]
        );
        let (ticket, _) = send(&mut chat, "q");
        let failed = ChatEvent::Finished {
            ticket,
            output: Err("x"),
            screen: composing,
        };
        assert_eq!(
            chat.handle(failed),
            [ChatCommand::Notify(ChatNotice::Failed("x".to_string()))]
        );
        assert!(!chat.is_waiting());
    }

    #[test]
    fn notices_say_what_happened() {
        assert!(!ChatNotice::Stopped.is_error());
        assert!(ChatNotice::StillWaiting.is_error());
        assert_eq!(
            ChatNotice::TooLarge.message().to_string(),
            "AI: Cannot send a chat over 500 KB"
        );
        assert_eq!(
            ChatNotice::Failed("x".into()).message().to_string(),
            "AI: x"
        );
    }
}
