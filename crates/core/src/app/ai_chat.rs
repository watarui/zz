//! AI とのチャットの状態機械（sans-IO）。
//!
//! チャットはふつうのテキストのタブで、送るたびにテキストの全体を会話として AI に渡し、返事を末尾に書き足す。
//! 会話の状態はテキストだけ（過去の発言を書き直して送り直せる）。ここが持つのは「返事を待っているか」だけ。
//!
//! [`ChatEvent::Send`] → [`ChatCommand::Run`] で Shell に外部コマンドの実行を頼む → 結果を
//! [`ChatEvent::Finished`] で受け取り、[`ChatCommand::Append`] で末尾に足す文字列を返す。
//! 結果には頼んだときの番号（[`ChatTicket`]）を付け、止めたあとに古い結果が届いても使わない。

use crate::i18n::Message;
use crate::transform::ai_chat;

/// 頼んだ回の番号
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatTicket(u64);

/// 会話として渡すテキストの上限（バイト）。モデルが一度に読める量に収まる目安（AI に頼むバーと同じ）
pub(crate) const MAX_CHAT_BYTES: usize = super::ai::MAX_INPUT_BYTES;

/// 外から起きたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatEvent<'a> {
    /// 今のテキストの全体を会話として送る
    Send { text: &'a str },
    /// 外部コマンドが終わった。失敗なら利用者に見せる文。`text` は今のテキスト
    Finished {
        ticket: ChatTicket,
        output: Result<&'a str, &'a str>,
        text: &'a str,
    },
    /// 待つのをやめる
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
    /// 末尾（次の発言を書く行）へ。送ってからテキストが変わっていないとき
    End,
    /// 動かさない。待っている間に利用者が編集していたとき（打っている所を動かさない）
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

/// 返事を待っている回
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    ticket: ChatTicket,
    /// 送ったときのテキスト（返事が届いたときに、変わっていないかを見る）
    sent: String,
}

#[derive(Debug, Clone, Default)]
pub struct Chat {
    waiting: Option<Waiting>,
    last_ticket: u64,
}

impl Chat {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返事を待っているか
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn handle(&mut self, event: ChatEvent<'_>) -> Vec<ChatCommand> {
        match event {
            ChatEvent::Send { text } => self.send(text),
            ChatEvent::Finished {
                ticket,
                output,
                text,
            } => self.finish(ticket, output, text),
            ChatEvent::Stop => match self.waiting.take() {
                Some(_) => vec![
                    ChatCommand::Cancel,
                    ChatCommand::Notify(ChatNotice::Stopped),
                ],
                None => Vec::new(),
            },
        }
    }

    fn send(&mut self, text: &str) -> Vec<ChatCommand> {
        let refusal = if self.is_waiting() {
            Some(ChatNotice::StillWaiting)
        } else if text.trim().is_empty() {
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
        self.waiting = Some(Waiting {
            ticket,
            sent: text.to_string(),
        });
        vec![ChatCommand::Run {
            prompt: ai_chat::prompt(text),
            ticket,
        }]
    }

    fn finish(
        &mut self,
        ticket: ChatTicket,
        output: Result<&str, &str>,
        text: &str,
    ) -> Vec<ChatCommand> {
        let Some(waiting) = self.waiting.take_if(|waiting| waiting.ticket == ticket) else {
            return Vec::new();
        };
        let command = match output {
            Err(message) => ChatCommand::Notify(ChatNotice::Failed(message.to_string())),
            Ok(output) => match ai_chat::reply_suffix(text, output) {
                None => ChatCommand::Notify(ChatNotice::EmptyReply),
                Some(suffix) => ChatCommand::Append {
                    text: suffix,
                    cursor: if waiting.sent == text {
                        CursorAfter::End
                    } else {
                        CursorAfter::Keep
                    },
                },
            },
        };
        vec![command]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 送るところまで。返った番号と指示文
    fn send(chat: &mut Chat, text: &str) -> (ChatTicket, String) {
        let commands = chat.handle(ChatEvent::Send { text });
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
            text,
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
        assert_eq!(
            chat.handle(ChatEvent::Send { text: "q" }),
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
        assert_eq!(
            chat.handle(ChatEvent::Send { text: " \n" }),
            [ChatCommand::Notify(ChatNotice::NothingToSend)]
        );
        let huge = "a".repeat(MAX_CHAT_BYTES + 1);
        assert_eq!(
            chat.handle(ChatEvent::Send { text: &huge }),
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
            text: "q",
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
