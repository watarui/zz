//! Vim が返した依頼のうち、Core の画面のないエディタが当てなかったもの（テキストに関わらないもの）を実行する。
//!
//! `:r`・外部コマンドは [`super::ex`]。`:set` は付帯情報に渡す（[`super::TextTab::send_document`]）。`:norm` のキーは、
//! Core の画面のないエディタが押す。

use gpui_kit::{ClipboardItem, Context, Window};
use zz_core::app::document::{AfterSave, CloseCheck, DocumentEvent};
use zz_core::app::status_notice::Severity;
use zz_core::layout::scroll::Placement;
use zz_core::message;
use zz_core::vim::{ScreenPosition, VimEffect, VimOption};

use super::{ClipboardState, TextTab, TextTabEvent};
use crate::preview_pane::PreviewCloser;
use crate::text_pane::TextPane;

impl TextTab {
    /// キーを渡したあと: 変わったテキストと選択を本文の画面に渡し、スクロールの依頼がなければカーソルが見えるように
    /// スクロールしてもらい、残りの依頼を実行する
    pub(super) fn after_press(
        &mut self,
        requests: Vec<VimEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_changes(cx);
        if !requests.iter().any(VimEffect::scrolls_view) {
            self.pane.update(cx, TextPane::reveal_cursor);
        }
        self.run_requests(requests, window, cx);
    }

    /// 変わったテキストと選択を本文の画面に渡す（テキストが変わったら、セッションに残し直してもらう）
    pub(super) fn show_changes(&mut self, cx: &mut Context<Self>) {
        if self.show_text(cx) {
            cx.emit(TextTabEvent::PersistRequested);
        }
        self.show_selections(cx);
    }

    /// Core が当てなかった依頼を実行し、預かった保存を書き、IME の候補の窓の位置を尋ね直してもらう
    pub(super) fn run_requests(
        &mut self,
        requests: Vec<VimEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut requests = requests.into_iter().peekable();
        while let Some(effect) = requests.next() {
            // `:wq` は `Write` と `Close` の組: 書けてから閉じる
            if let VimEffect::Write(overwrite) = effect
                && requests.next_if_eq(&VimEffect::Close).is_some()
            {
                self.save_then(AfterSave::Close, overwrite, window, cx);
                continue;
            }
            self.run(effect, window, cx);
        }
        // 変換の途中に預かった保存は、変換が終わったら書く
        self.run_queued_save(window, cx);
        // IME の候補の窓の位置を、次に描いたあとで尋ね直してもらう
        window.invalidate_character_coordinates();
        cx.notify();
    }

    /// 依頼を 1 つ実行する（依頼を足したら、ここで分けるまでコンパイルが通らないよう、すべての依頼を並べる）
    fn run(&mut self, effect: VimEffect, window: &mut Window, cx: &mut Context<Self>) {
        match effect {
            VimEffect::Notify(notice) => {
                let severity = Severity::of_error(notice.is_error());
                self.set_notice(notice.to_string(), severity);
            }
            // 差分の一覧なら、写さない行を除いて写す
            VimEffect::CopyToClipboard { text, from } => {
                let text = self.yanked_text(text.into_inner(), &from);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.clipboard = ClipboardState::Unread;
            }
            VimEffect::Close => cx.emit(TextTabEvent::CloseRequested),
            VimEffect::Discard => cx.emit(TextTabEvent::DiscardRequested),
            // `:x` `ZZ`: 閉じても失うものがなければ書かずに閉じ、あれば書けてから閉じる
            VimEffect::Exit(overwrite) => match self.close_check() {
                CloseCheck::Close => self.close_unless_gone(window, cx),
                CloseCheck::Confirm(_) | CloseCheck::AfterWriting(_) => {
                    self.save_then(AfterSave::Close, overwrite, window, cx);
                }
            },
            VimEffect::Tabs(request) => cx.emit(TextTabEvent::Tabs(request)),
            VimEffect::ScrollLines(lines) => {
                self.pane.update(cx, |pane, cx| pane.scroll_rows(lines, cx));
            }
            VimEffect::ScrollCursorTo(position) => {
                let placement = match position {
                    ScreenPosition::Top => Placement::Top,
                    ScreenPosition::Center => Placement::Center,
                    ScreenPosition::Bottom => Placement::Bottom,
                };
                self.pane
                    .update(cx, |pane, cx| pane.place_cursor_line(placement, cx));
            }
            VimEffect::RunApp(command) => Self::dispatch_command(command, window, cx),
            VimEffect::Write(overwrite) => self.save_then(AfterSave::Stay, overwrite, window, cx),
            VimEffect::WriteCopy { name, overwrite } => {
                self.write_copy_named(&name, overwrite, window, cx);
            }
            VimEffect::SaveAs { name, overwrite } => {
                self.save_as_name(&name, overwrite, window, cx);
            }
            VimEffect::Revert => self.revert(window, cx),
            VimEffect::InsertLines {
                source,
                at,
                newline_before,
            } => self.insert_lines(source, at, newline_before, window, cx),
            VimEffect::RunExternal(command) => self.run_external(command, window, cx),
            VimEffect::FilterThroughExternal { range, command } => {
                self.filter_lines(range, command, window, cx);
            }
            // `:set preview` は Markdown でなければ知らせるだけ
            VimEffect::SetOption(VimOption::Preview, toggle) => {
                self.set_preview(toggle, PreviewCloser::Toggle, window, cx);
            }
            // `:set`・`:set ts`: 付帯情報に渡し、見せ方・表・色付けと Vim の設定（`:set ts` の幅は `>>` と Insert
            // モードの Tab の幅にもなる）を合わせ直す
            VimEffect::SetOption(option, toggle) => {
                self.send_document(DocumentEvent::SetOption(option, toggle), window, cx);
            }
            VimEffect::SetTabWidth(width) => {
                self.send_document(DocumentEvent::SetTabWidth(width), window, cx);
            }
            // `:` はパレット、`/` `?` は検索バーで打つ（`:norm` のキーで開いたものは、Core の画面のないエディタが
            // 見せずに取りやめる）
            VimEffect::OpenCommandLine(kind) => self.open_command_line(kind, window, cx),
            // テキスト・選択・元に戻すの依頼と `:norm` は、Core の画面のないエディタが当てて、ここへは来ない
            VimEffect::RunNormal { .. }
            | VimEffect::MoveCursor(_)
            | VimEffect::Select(_)
            | VimEffect::SelectBlock(_)
            | VimEffect::Replace { .. }
            | VimEffect::EraseTypedEscape
            | VimEffect::BreakLine { .. }
            | VimEffect::InsertTab { .. }
            | VimEffect::IndentBackspace { .. }
            | VimEffect::CursorBeforeChange(_)
            | VimEffect::Undo
            | VimEffect::Redo
            | VimEffect::DropRedo => {}
        }
    }

    /// アプリのコマンドを呼ぶ（Vim と表の `<Leader>` のあとのキー）
    pub(super) fn dispatch_command(
        command: zz_core::command::CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::registry::action(command) {
            Some(action) => window.dispatch_action(action, cx),
            None => log::error!("vim.command_without_action command={}", command.as_str()),
        }
    }

    /// アプリのコマンド `command` は、まだこの画面では使えないと知らせる
    pub fn tell_unavailable(&mut self, command: &str, cx: &mut Context<Self>) {
        self.unavailable(command);
        cx.notify();
    }

    /// まだこの画面では使えないと知らせる（`command` は Vim のコマンドの書き方か、アプリのコマンドの名前）
    pub(super) fn unavailable(&mut self, command: &str) {
        let text = message!("Not available in this view yet: {}", command).to_string();
        self.set_notice(text, Severity::Error);
    }
}
