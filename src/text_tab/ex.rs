//! Vim の Ex コマンドのうち、タブの見せ方・ファイル・外部コマンドに触れる依頼を実行する（`:set` `:r` `:!`
//! `:{範囲}!`）。
//!
//! テキストを変えるのは Core の画面のないエディタで、ここは付帯情報に渡す・ファイルを I/O ワーカーで読む・外部
//! コマンドを今のファイルのフォルダで裏で動かす（待っている間も打てる）だけ。届いた中身を当てるか（待っている間に
//! テキストが変わっていないか）は、依頼を受けたときに作った頼み（[`IncomingLines`]）で Core が決める。

use std::ops::Range;

use gpui_kit::{Context, Window};
use zz_core::app::document::DocumentEvent;
use zz_core::app::status_notice::Severity;
use zz_core::message;
use zz_core::transform::command_output::{TEXT_CHANGED_WHILE_WAITING, output_notice};
use zz_core::user_text::UserText;
use zz_core::vim::{IncomingLines, InsertSource, Received};

use super::TextTab;
use crate::external_command::External;
use crate::host::ReadAs;

impl TextTab {
    /// `:set`（`:set preview` を除く）と `:set ts`: 付帯情報に渡し（見せ方・表・色付けを合わせ直す）、Vim の設定を
    /// 当て直す（`:set ts` の幅は、`>>` と Insert モードの Tab の幅にもなる）
    pub(super) fn set_option(
        &mut self,
        event: DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(event, window, cx);
        let settings = self
            .document
            .vim_settings(&self.config, crate::registry::leader(&self.config));
        self.editor.set_settings(settings);
    }

    /// `:r ファイル` `:r !コマンド`: ファイルは I/O ワーカーで読み、外部コマンドは裏で動かす。届いたら、`at`（カーソルの
    /// 行の下）に行として差し込む
    pub(super) fn insert_lines(
        &mut self,
        source: InsertSource,
        at: usize,
        newline_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let incoming = self.editor.incoming_insertion(at, newline_before);
        match source {
            InsertSource::File(name) => {
                let resolving =
                    crate::host::resolve_name(self.host.as_ref(), self.document.path(), &name);
                let host = self.host.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let path = resolving.await;
                    let read = host.read_file(&path, ReadAs::Detect).await;
                    let _ = this.update_in(cx, |this, window, cx| match read.file {
                        Ok(document) => this.receive_lines(incoming, &document.text, window, cx),
                        Err(error) => {
                            let notice = message!("Cannot read {}: {}", name, error);
                            this.set_notice(notice.to_string(), Severity::Error);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            InsertSource::External(command) => {
                self.spawn_external(
                    External::Read,
                    command,
                    String::new(),
                    move |this, output, window, cx| {
                        this.receive_lines(incoming, &output, window, cx);
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// `:!コマンド`: 動かして、出力をステータスバーに 1 行で出す
    pub(super) fn run_external(
        &mut self,
        command: UserText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_external(
            External::Run,
            command,
            String::new(),
            |this, output, _, cx| {
                this.set_notice(output_notice(&output).to_string(), Severity::Info);
                cx.notify();
            },
            window,
            cx,
        );
    }

    /// `:{範囲}!コマンド`: 範囲の行をコマンドの標準入力に渡し、届いた出力で置き換える
    pub(super) fn filter_lines(
        &mut self,
        range: Range<usize>,
        command: UserText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let incoming = self.editor.incoming_filter(range);
        let input = incoming.input().to_string();
        self.spawn_external(
            External::Filter,
            command,
            input,
            move |this, output, window, cx| this.receive_lines(incoming, &output, window, cx),
            window,
            cx,
        );
    }

    /// 外部コマンドを裏で動かし（[`crate::host::run_external`]）、成功したら `done` を呼ぶ。失敗したらステータスバーに
    /// 出す
    fn spawn_external(
        &mut self,
        external: External,
        command: UserText,
        input: String,
        done: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_notice(message!("Running: {}", command).to_string(), Severity::Info);
        let running =
            crate::host::run_external(&self.host, self.document.path(), external, command, input);
        cx.notify();
        // 持っておく（`detach` しない）。タブを閉じる・次のコマンドを動かすと捨てられ、プロセスも止まる。前のコマンドの
        // 結果が、あとから当たることもない
        self.running_command = Some(cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // 終わった。このあとに `.await` はないので、ここで自分を捨てても取り消しにはならない
                this.running_command = None;
                match result {
                    Ok(output) => done(this, output, window, cx),
                    Err(error) => {
                        this.set_notice(error.to_string(), Severity::Error);
                        cx.notify();
                    }
                }
            });
        }));
    }

    /// 届いた行を Core に当ててもらい、変わったテキストと選択を本文の画面に渡す。当てなかったら知らせる
    fn receive_lines(
        &mut self,
        incoming: IncomingLines,
        content: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare(cx);
        match self.editor.receive_lines(incoming, content) {
            Received::Applied(requests) => self.after_press(requests, window, cx),
            Received::Stale => {
                self.set_notice(TEXT_CHANGED_WHILE_WAITING.to_string(), Severity::Error);
                cx.notify();
            }
            Received::Blocked => {
                self.notice_edit_blocked();
                cx.notify();
            }
        }
    }
}
