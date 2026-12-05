//! AI に頼むバーの状態機械（sans-IO）。
//!
//! 指示を書いて Enter → 選択範囲（なければファイル全体）と指示から指示文を作り、
//! [`AiCommand::Run`] で Shell に外部コマンドの実行を頼む → 結果を [`AiEvent::Finished`] で受け取る。
//! 書き換えなら差分を見せてから「適用」、質問なら答えを見せる。
//!
//! 段階ごとに持つもの（頼んだ範囲・元の文字列・書き換えた結果・答え）が違うので、
//! 段階を sum type（[`Stage`]）にして、ありえない組み合わせ（答えと書き換えの両方がある など）を作れないようにした。
//! 結果には頼んだときの番号（[`Ticket`]）を付け、取り消した後に古い結果が届いても使わない。

use std::ops::Range;

use crate::i18n::Message;

use crate::transform::ai_prompt::{self, Request, Response, Scope};
use crate::transform::edit::{Edit, ai_result_edit};

/// 頼んだ回の番号
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);

/// AI に渡した範囲と、そのときの中身（適用する前に変わっていないかを確かめる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    range: Range<usize>,
    original: String,
}

impl Target {
    #[must_use]
    pub fn original(&self) -> &str {
        &self.original
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// バーを出していない
    Hidden,
    /// 指示を書いている
    Editing,
    /// AI の返事を待っている
    Running { target: Target, ticket: Ticket },
    /// 書き換えの結果を見せて、適用するかを待っている
    Reviewing { target: Target, replacement: String },
    /// 質問の答えを見せている
    Answered(String),
}

/// 外から起きたこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiEvent<'a> {
    Show,
    /// Escape など。待っていれば取り消す
    Hide,
    InstructionChanged(&'a str),
    /// 指示を確定した
    Submit {
        /// 今のテキスト全体
        text: &'a str,
        selection: Range<usize>,
        file_name: Option<&'a str>,
        /// 形式の表示名（プレーンテキストなら `None`）
        format: Option<&'a str>,
    },
    /// 外部コマンドが終わった。失敗なら利用者に見せる文
    Finished {
        ticket: Ticket,
        output: Result<&'a str, &'a str>,
    },
    /// 書き換えを適用する
    Apply {
        text: &'a str,
    },
    /// 書き換えを捨てて、指示を書き直す
    Discard,
}

/// Shell にしてほしいこと（effects as data）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiCommand {
    FocusInstruction,
    FocusEditor,
    /// 外部コマンドに `prompt` を標準入力で渡して実行する
    Run {
        prompt: String,
        ticket: Ticket,
    },
    /// 大きなテキスト: 空のフォルダに `contents` を `file_name` として置き、そこで大きなテキスト向けのコマンドを
    /// 実行する（`prompt` は標準入力に渡す）。ほかのファイルが見えないよう、フォルダは毎回新しく作る
    RunWithFile {
        prompt: String,
        file_name: String,
        contents: String,
        ticket: Ticket,
    },
    /// 実行中のものを止める
    Cancel,
    /// テキストを書き換える
    Apply(Edit),
    Notify(AiNotice),
    Beep,
}

/// 利用者に知らせること
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiNotice {
    Failed(String),
    /// 大きなテキスト（ファイルとして渡したもの）は書き換えられない
    CannotEditLarge,
    /// 書き換えた結果が元と同じだった
    NoChange,
    TextChanged,
}

impl AiNotice {
    #[must_use]
    pub fn is_error(&self) -> bool {
        !matches!(self, Self::NoChange)
    }
}

impl AiNotice {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::Failed(message) => crate::message!("AI: {}", message),
            Self::CannotEditLarge => crate::message!(
                "AI: Cannot rewrite text over {} KB (questions still work). Select a range first",
                MAX_INPUT_BYTES / 1024
            ),
            Self::NoChange => Message::new("AI: No changes"),
            Self::TextChanged => {
                Message::new("AI: The text has changed, so the result was not applied")
            }
        }
    }
}

/// 英語の文
impl std::fmt::Display for AiNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// 指示文に入れて渡すテキストの上限（バイト）。モデルが一度に読める量（約 20 万トークン）に収まる目安。
/// 超えたら、テキストをファイルとして置いて AI に読んで調べてもらう（[`AiCommand::RunWithFile`]）
pub(crate) const MAX_INPUT_BYTES: usize = 500 * 1024;

#[derive(Debug, Clone)]
pub struct AiBar {
    stage: Stage,
    instruction: String,
    last_ticket: u64,
}

impl Default for AiBar {
    fn default() -> Self {
        Self::new()
    }
}

impl AiBar {
    #[must_use]
    pub fn new() -> Self {
        Self {
            stage: Stage::Hidden,
            instruction: String::new(),
            last_ticket: 0,
        }
    }

    #[must_use]
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    #[must_use]
    pub fn instruction(&self) -> &str {
        &self.instruction
    }

    pub fn handle(&mut self, event: AiEvent<'_>) -> Vec<AiCommand> {
        match event {
            AiEvent::Show => {
                if self.stage == Stage::Hidden {
                    self.stage = Stage::Editing;
                }
                vec![AiCommand::FocusInstruction]
            }
            AiEvent::Hide => self.hide(),
            AiEvent::InstructionChanged(text) => {
                text.clone_into(&mut self.instruction);
                Vec::new()
            }
            AiEvent::Submit {
                text,
                selection,
                file_name,
                format,
            } => self.submit(text, selection, file_name, format),
            AiEvent::Finished { ticket, output } => self.finish(ticket, output),
            AiEvent::Apply { text } => self.apply(text),
            AiEvent::Discard => {
                if matches!(self.stage, Stage::Reviewing { .. }) {
                    self.stage = Stage::Editing;
                }
                vec![AiCommand::FocusInstruction]
            }
        }
    }

    fn hide(&mut self) -> Vec<AiCommand> {
        let running = matches!(self.stage, Stage::Running { .. });
        self.stage = Stage::Hidden;
        let cancel = running.then_some(AiCommand::Cancel);
        cancel.into_iter().chain([AiCommand::FocusEditor]).collect()
    }

    fn submit(
        &mut self,
        text: &str,
        selection: Range<usize>,
        file_name: Option<&str>,
        format: Option<&str>,
    ) -> Vec<AiCommand> {
        let ready = matches!(
            self.stage,
            Stage::Editing | Stage::Answered(_) | Stage::Reviewing { .. }
        );
        if !ready || self.instruction.trim().is_empty() {
            return vec![AiCommand::Beep];
        }
        let (range, scope) = match text.get(selection.clone()) {
            Some(selected) if !selected.is_empty() => (selection, Scope::Selection),
            _ => (0..text.len(), Scope::WholeDocument),
        };
        let original = text.get(range.clone()).unwrap_or_default().to_string();
        self.last_ticket += 1;
        let ticket = Ticket(self.last_ticket);
        let command = if original.len() > MAX_INPUT_BYTES {
            AiCommand::RunWithFile {
                prompt: ai_prompt::build_for_file(
                    &self.instruction,
                    &ai_prompt::work_file_name(file_name),
                    format,
                ),
                file_name: ai_prompt::work_file_name(file_name),
                contents: original.clone(),
                ticket,
            }
        } else {
            AiCommand::Run {
                prompt: ai_prompt::build(&Request {
                    instruction: &self.instruction,
                    input: &original,
                    file_name,
                    format,
                    scope,
                }),
                ticket,
            }
        };
        self.stage = Stage::Running {
            target: Target { range, original },
            ticket,
        };
        vec![command]
    }

    fn finish(&mut self, ticket: Ticket, output: Result<&str, &str>) -> Vec<AiCommand> {
        let Stage::Running {
            target,
            ticket: expected,
        } = &self.stage
        else {
            return Vec::new();
        };
        if ticket != *expected {
            return Vec::new();
        }
        let target = target.clone();
        let output = match output {
            Ok(output) => output,
            Err(message) => {
                self.stage = Stage::Editing;
                return vec![
                    AiCommand::Notify(AiNotice::Failed(message.to_string())),
                    AiCommand::FocusInstruction,
                ];
            }
        };
        match ai_prompt::parse(output, &target.original) {
            Response::Answer(answer) => {
                self.stage = Stage::Answered(answer);
                vec![AiCommand::FocusInstruction]
            }
            // ファイルとして渡した大きなテキストは、全文を返してもらえないので書き換えない
            Response::Edit(_) if target.original.len() > MAX_INPUT_BYTES => {
                self.stage = Stage::Editing;
                vec![
                    AiCommand::Notify(AiNotice::CannotEditLarge),
                    AiCommand::FocusInstruction,
                ]
            }
            Response::Edit(replacement) if replacement == target.original => {
                self.stage = Stage::Editing;
                vec![
                    AiCommand::Notify(AiNotice::NoChange),
                    AiCommand::FocusInstruction,
                ]
            }
            Response::Edit(replacement) => {
                self.stage = Stage::Reviewing {
                    target,
                    replacement,
                };
                vec![AiCommand::FocusInstruction]
            }
        }
    }

    fn apply(&mut self, text: &str) -> Vec<AiCommand> {
        let Stage::Reviewing {
            target,
            replacement,
        } = &self.stage
        else {
            return vec![AiCommand::Beep];
        };
        let edit = ai_result_edit(
            text,
            target.range.clone(),
            &target.original,
            replacement.clone(),
        );
        if let Ok(edit) = edit {
            self.stage = Stage::Hidden;
            vec![AiCommand::Apply(edit), AiCommand::FocusEditor]
        } else {
            self.stage = Stage::Editing;
            vec![AiCommand::Notify(AiNotice::TextChanged)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::edit::{Replacement, SelectionAfter};

    fn submit(text: &str, selection: Range<usize>) -> AiEvent<'_> {
        AiEvent::Submit {
            text,
            selection,
            file_name: Some("a.txt"),
            format: None,
        }
    }

    /// 指示を書いて確定するところまで。返った Ticket と指示文
    fn run(bar: &mut AiBar, text: &str, selection: Range<usize>) -> (Ticket, String) {
        bar.handle(AiEvent::Show);
        bar.handle(AiEvent::InstructionChanged("大文字にして"));
        let commands = bar.handle(submit(text, selection));
        assert_eq!(commands.len(), 1);
        commands
            .into_iter()
            .find_map(|command| match command {
                AiCommand::Run { prompt, ticket } => Some((ticket, prompt)),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn sends_selection_and_applies_edit() {
        let mut bar = AiBar::new();
        let text = "abc def\n";
        let (ticket, prompt) = run(&mut bar, text, 4..7);
        assert!(prompt.contains("（選択範囲）"));
        assert!(prompt.contains("<input>\ndef\n</input>"));
        bar.handle(AiEvent::Finished {
            ticket,
            output: Ok("<edit>\nDEF\n</edit>"),
        });
        assert!(
            matches!(bar.stage(), Stage::Reviewing { replacement, .. } if replacement == "DEF")
        );
        let commands = bar.handle(AiEvent::Apply { text });
        assert_eq!(
            commands,
            [
                AiCommand::Apply(Edit {
                    replacements: vec![Replacement {
                        range: 4..7,
                        text: "DEF".to_string()
                    }],
                    selection: SelectionAfter::Cursor(4),
                }),
                AiCommand::FocusEditor,
            ]
        );
        assert_eq!(bar.stage(), &Stage::Hidden);
    }

    #[test]
    fn no_selection_uses_whole_file() {
        let mut bar = AiBar::new();
        let (_, prompt) = run(&mut bar, "x\n", 1..1);
        assert!(prompt.contains("（ファイル全体）"));
    }

    #[test]
    fn empty_instruction_is_not_submitted() {
        let mut bar = AiBar::new();
        bar.handle(AiEvent::Show);
        bar.handle(AiEvent::InstructionChanged("  "));
        assert_eq!(bar.handle(submit("x", 0..0)), [AiCommand::Beep]);
        assert_eq!(bar.stage(), &Stage::Editing);
    }

    #[test]
    fn question_shows_answer() {
        let mut bar = AiBar::new();
        let (ticket, _) = run(&mut bar, "x", 0..0);
        bar.handle(AiEvent::Finished {
            ticket,
            output: Ok("<answer>1 行です</answer>"),
        });
        assert_eq!(bar.stage(), &Stage::Answered("1 行です".to_string()));
    }

    #[test]
    fn hiding_while_waiting_cancels_and_ignores_stale_result() {
        let mut bar = AiBar::new();
        let (ticket, _) = run(&mut bar, "x", 0..0);
        assert_eq!(
            bar.handle(AiEvent::Hide),
            [AiCommand::Cancel, AiCommand::FocusEditor]
        );
        let stale = |bar: &mut AiBar| {
            bar.handle(AiEvent::Finished {
                ticket,
                output: Ok("<edit>y</edit>"),
            })
        };
        assert_eq!(stale(&mut bar), []);
        assert_eq!(bar.stage(), &Stage::Hidden);

        // 頼み直した後に、前の回の結果が届いても使わない
        let (second, _) = run(&mut bar, "x", 0..0);
        assert_ne!(ticket, second);
        assert_eq!(stale(&mut bar), []);
        assert!(matches!(bar.stage(), Stage::Running { .. }));
    }

    #[test]
    fn failure_notifies_and_allows_retry() {
        let mut bar = AiBar::new();
        let (ticket, _) = run(&mut bar, "x", 0..0);
        let commands = bar.handle(AiEvent::Finished {
            ticket,
            output: Err("command not found"),
        });
        assert_eq!(
            commands[0],
            AiCommand::Notify(AiNotice::Failed("command not found".to_string()))
        );
        assert_eq!(bar.stage(), &Stage::Editing);
        assert_eq!(bar.instruction(), "大文字にして");
    }

    #[test]
    fn identical_result_means_no_change() {
        let mut bar = AiBar::new();
        let (ticket, _) = run(&mut bar, "x", 0..0);
        let commands = bar.handle(AiEvent::Finished {
            ticket,
            output: Ok("<edit>x</edit>"),
        });
        assert_eq!(commands[0], AiCommand::Notify(AiNotice::NoChange));
        assert_eq!(bar.stage(), &Stage::Editing);
    }

    #[test]
    fn not_applied_if_text_changed_after_request() {
        let mut bar = AiBar::new();
        let (ticket, _) = run(&mut bar, "abc", 0..3);
        bar.handle(AiEvent::Finished {
            ticket,
            output: Ok("<edit>ABC</edit>"),
        });
        assert_eq!(
            bar.handle(AiEvent::Apply { text: "abd" }),
            [AiCommand::Notify(AiNotice::TextChanged)]
        );
        assert_eq!(bar.stage(), &Stage::Editing);
    }

    #[test]
    fn discard_edit_and_rewrite_instruction() {
        let mut bar = AiBar::new();
        let (ticket, _) = run(&mut bar, "abc", 0..3);
        bar.handle(AiEvent::Finished {
            ticket,
            output: Ok("<edit>ABC</edit>"),
        });
        bar.handle(AiEvent::Discard);
        assert_eq!(bar.stage(), &Stage::Editing);
    }

    #[test]
    #[expect(
        clippy::panic,
        reason = "依頼の形が違えば、その中身を見せてテストを止める"
    )]
    fn large_text_is_passed_as_file() {
        let mut bar = AiBar::new();
        bar.handle(AiEvent::Show);
        bar.handle(AiEvent::InstructionChanged("何行？"));
        let text = "a,b\n".repeat(MAX_INPUT_BYTES / 4 + 1);
        let commands = bar.handle(AiEvent::Submit {
            text: &text,
            selection: 0..0,
            file_name: Some("data.csv"),
            format: Some("CSV"),
        });
        let [
            AiCommand::RunWithFile {
                prompt,
                file_name,
                contents,
                ticket,
            },
        ] = commands.as_slice()
        else {
            panic!("{commands:?}");
        };
        assert_eq!(file_name, "data.csv");
        assert_eq!(contents, &text);
        assert!(prompt.contains("./data.csv"));
        assert!(!prompt.contains("a,b\na,b"), "テキストは指示文に入れない");
        // 答えは受け取る
        let ticket = *ticket;
        bar.handle(AiEvent::Finished {
            ticket,
            output: Ok("<answer>131073 行です</answer>"),
        });
        assert_eq!(bar.stage(), &Stage::Answered("131073 行です".into()));
        // 書き換えは受け取らない
        let commands = bar.handle(AiEvent::Submit {
            text: &text,
            selection: 0..0,
            file_name: None,
            format: None,
        });
        let [AiCommand::RunWithFile { ticket, .. }] = commands.as_slice() else {
            panic!("{commands:?}");
        };
        let commands = bar.handle(AiEvent::Finished {
            ticket: *ticket,
            output: Ok("<edit>x</edit>"),
        });
        assert_eq!(
            commands,
            [
                AiCommand::Notify(AiNotice::CannotEditLarge),
                AiCommand::FocusInstruction
            ]
        );
        // 選択した範囲が小さければ、これまでどおり指示文に入れる
        let commands = bar.handle(AiEvent::Submit {
            text: &text,
            selection: 0..8,
            file_name: None,
            format: None,
        });
        assert!(matches!(commands.as_slice(), [AiCommand::Run { .. }]));
    }

    #[test]
    fn work_file_name_in_work_dir() {
        use crate::transform::ai_prompt::work_file_name;
        assert_eq!(work_file_name(Some("a.csv")), "a.csv");
        assert_eq!(work_file_name(Some("../x/b.tsv")), "b.tsv");
        assert_eq!(work_file_name(Some(".env")), "env");
        assert_eq!(work_file_name(None), "input.txt");
    }

    /// 上限ちょうどの大きさなら、まだ指示文に入れて書き換えも受け取る
    #[test]
    fn text_of_exactly_the_limit_is_still_inlined() {
        let mut bar = AiBar::new();
        let text = "a".repeat(MAX_INPUT_BYTES);
        let (ticket, _) = run(&mut bar, &text, 0..0);
        assert!(matches!(bar.stage(), Stage::Running { target, .. } if target.original() == text));
        let edited = format!("<edit>{}</edit>", "b".repeat(MAX_INPUT_BYTES));
        bar.handle(AiEvent::Finished {
            ticket,
            output: Ok(&edited),
        });
        assert!(matches!(bar.stage(), Stage::Reviewing { .. }));
    }

    #[test]
    fn notices_say_what_happened() {
        assert!(!AiNotice::NoChange.is_error());
        assert!(AiNotice::Failed("x".into()).is_error());
        assert!(AiNotice::CannotEditLarge.is_error());
        assert!(AiNotice::TextChanged.is_error());
        assert_eq!(AiNotice::NoChange.to_string(), "AI: No changes");
        assert_eq!(
            AiNotice::CannotEditLarge.to_string(),
            "AI: Cannot rewrite text over 500 KB (questions still work). Select a range first"
        );
    }
}
