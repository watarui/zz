//! 利用者が設定に書いたコマンド（`[[commands]]`）を動かす。
//!
//! 渡す範囲と結果の当て方は `zz-core` の [`command_jobs`] と [`command_edit`]。
//! ここはログインシェルでコマンドを動かし（矩形選択なら行ごとに、`ZZ_INDEX` に 1 からの番号を入れて）、
//! 結果をテキスト・クリップボード・ステータスバーのいずれかに渡す。

use gpui_kit::{ClipboardItem, Context, Window};
use zz_core::app::document::{DocumentNotice, Verdict};
use zz_core::config::{CommandOutput, UserCommand};
use zz_core::transform::{Job, Placement, SelectionAfter, command_edit, command_jobs};
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;
use super::ex_effects::output_preview;
use crate::shell_command;

impl DocumentView {
    /// 利用者のコマンドを動かす。矩形選択なら行ごとの範囲それぞれで動かす
    pub fn run_user_command(
        &mut self,
        command: UserCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(jobs) = self.user_command_jobs(&command, cx) else {
            return;
        };
        let directory = self.base_directory();
        self.notify_message(format!("実行中: {}", command.name), false);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut outputs = Vec::with_capacity(jobs.len());
            for job in &jobs {
                let envs = [("ZZ_INDEX", job.index.to_string())];
                let result =
                    shell_command::run_with(command.run.as_str(), &job.stdin, &directory, &envs)
                        .await;
                match result {
                    Ok(output) => outputs.push(output),
                    Err(error) => {
                        let _ = this.update(cx, |this, cx| {
                            this.notify_message(format!("{}: {error}", command.name), true);
                            cx.notify();
                        });
                        return;
                    }
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.command_finished(&command, &jobs, outputs, window, cx);
            });
        })
        .detach();
    }

    /// どの範囲に何を渡して動かすか。書き換えられないタブで、テキストを変えるコマンドなら知らせて `None`
    pub(super) fn user_command_jobs(
        &mut self,
        command: &UserCommand,
        cx: &mut Context<Self>,
    ) -> Option<Vec<Job>> {
        if Placement::of(command.output).is_some() && self.document.judge_edit() == Verdict::Block {
            self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
            cx.notify();
            return None;
        }
        let selections = if self.vim_enabled() && self.vim.mode() == ModeKind::VisualBlock {
            self.block.clone()
        } else {
            Vec::new()
        };
        let state = self.state.read(cx);
        Some(command_jobs(
            command.input,
            &state.text().to_string(),
            &selections,
            state.selected_range(),
        ))
    }

    /// 動かし終えたコマンドの結果を、設定の使い道に渡す
    pub(super) fn command_finished(
        &mut self,
        command: &UserCommand,
        jobs: &[Job],
        outputs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = command.name.as_str();
        let Some(placement) = Placement::of(command.output) else {
            // 行ごとに動かしたら、結果を 1 行ずつつなげる
            let joined = outputs
                .iter()
                .map(|output| output.strip_suffix('\n').unwrap_or(output))
                .collect::<Vec<_>>()
                .join("\n");
            if command.output == CommandOutput::Clipboard {
                cx.write_to_clipboard(ClipboardItem::new_string(joined));
                // Vim の `p` でも貼れるように、すぐに知らせる
                self.read_clipboard(window, cx);
                self.notify_message(format!("{name}: クリップボードにコピーしました"), false);
            } else {
                self.notify_message(format!("{name}: {}", output_preview(&joined)), false);
            }
            cx.notify();
            return;
        };
        let text = self.state.read(cx).text().to_string();
        let edit = match command_edit(placement, command.input, &text, jobs, outputs) {
            Ok(edit) => edit,
            Err(error) => {
                self.notify_message(format!("{name}: {error}"), true);
                cx.notify();
                return;
            }
        };
        let Some(replacement) = edit.merged(&text) else {
            return;
        };
        self.replace(replacement.range, &replacement.text, window, cx);
        match edit.selection {
            SelectionAfter::Cursor(offset) => self.select(offset..offset, cx),
            SelectionAfter::Ranges(ranges) => self.select_block(ranges, cx),
        }
        // ビジュアルモードなどは抜けて Normal に戻す（Insert モードならそのまま続けて打てる）
        if self.vim.mode() == ModeKind::Insert {
            self.expected_selection = self.state.read(cx).selected_range();
        } else {
            self.send(Event::Activated, window, cx);
        }
        self.notify_message(name.to_string(), false);
        cx.notify();
    }
}
