//! Core の画面のないエディタの入口が返した依頼（知らせ・保存・閉じる・スクロールなど）を実行する。テキストと選択は、
//! Core が当て終えている。
//!
//! `:r`・外部コマンドは [`super::ex`]。`:set` は付帯情報に渡す（[`super::TextTab::send_document`]）。

use gpui_kit::{ClipboardItem, Context, Window};
use zz_core::app::document::{AfterSave, CloseCheck, DocumentEvent};
use zz_core::layout::scroll::Placement;
use zz_core::next::command::ScreenPosition;
use zz_core::next::step::Effect;
use zz_core::next::{AppRequest, VimOption};

use super::{ClipboardState, TextTab, TextTabEvent};
use crate::notices::Shown;
use crate::preview_pane::PreviewCloser;
use crate::text_pane::TextPane;

impl TextTab {
    /// キーを渡したあと: 変わったテキストと選択を本文の画面に渡し、スクロールの依頼がなければカーソルが見えるように
    /// スクロールしてもらい、残りの依頼を実行する
    pub(super) fn after_press(
        &mut self,
        requests: Vec<Effect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_changes(cx);
        if !requests.iter().any(scrolls_view) {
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

    /// Core が当てなかった依頼を実行し、変換の途中に預かった外の変更の結果と保存を片付け、IME の候補の窓の位置を
    /// 尋ね直してもらう
    pub(super) fn run_requests(
        &mut self,
        requests: Vec<Effect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for effect in requests {
            self.run(effect, window, cx);
        }
        // 変換の途中に預かった外の変更の結果は、変換が終わったら当てるか捨てる。預かった保存より先にする（書き始めると、
        // 預かった結果は古くなって捨てる）
        self.settle_external_change(window, cx);
        // 変換の途中に預かった保存は、変換が終わったら書く
        self.run_queued_save(window, cx);
        // IME の候補の窓の位置を、次に描いたあとで尋ね直してもらう
        window.invalidate_character_coordinates();
        cx.notify();
    }

    /// 依頼を 1 つ実行する（依頼を足したら、ここで分けるまでコンパイルが通らないよう、すべての依頼を並べる）
    fn run(&mut self, effect: Effect, window: &mut Window, cx: &mut Context<Self>) {
        match effect {
            // ログには Vim の知らせの形かひな形を書く
            Effect::Notify(notice) => self.set_notice(Shown::of(&notice)),
            // 差分の一覧なら、写さない行を除いて写す
            Effect::CopyToClipboard { text, from } => {
                let text = self.yanked_text(text.into_inner(), &from);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.clipboard = ClipboardState::Unread;
            }
            Effect::ScrollLines(lines) => {
                self.pane.update(cx, |pane, cx| pane.scroll_rows(lines, cx));
            }
            Effect::ScrollCursorTo(position) => {
                let placement = match position {
                    ScreenPosition::Top => Placement::Top,
                    ScreenPosition::Center => Placement::Center,
                    ScreenPosition::Bottom => Placement::Bottom,
                };
                self.pane
                    .update(cx, |pane, cx| pane.place_cursor_line(placement, cx));
            }
            Effect::RunApp(command) => self.dispatch_command(command, window, cx),
            // `:` はパレット、`/` `?` は検索バーで打つ
            Effect::OpenCommandLine { kind, text } => {
                self.open_command_line(kind, text.as_str(), window, cx);
            }
            Effect::CloseCommandLine => self.command_line_closed(window, cx),
            Effect::App(request) => self.run_app_request(request, window, cx),
        }
    }

    /// Ex コマンドと、同じことをするキー（`ZZ` `gt` など）が頼む、アプリの操作を実行する
    fn run_app_request(
        &mut self,
        request: AppRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            AppRequest::Write(overwrite) => self.save_then(AfterSave::Stay, overwrite, window, cx),
            AppRequest::WriteAndClose(overwrite) => {
                self.save_then(AfterSave::Close, overwrite, window, cx);
            }
            AppRequest::WriteCopy { name, overwrite } => {
                self.write_copy_named(&name, overwrite, window, cx);
            }
            AppRequest::SaveAs { name, overwrite } => {
                self.save_as_name(&name, overwrite, window, cx);
            }
            AppRequest::Close => cx.emit(TextTabEvent::CloseRequested),
            AppRequest::Discard => cx.emit(TextTabEvent::DiscardRequested),
            // `:x` `ZZ`: 閉じても失うものがなければ書かずに閉じ、あれば書けてから閉じる
            AppRequest::Exit(overwrite) => match self.close_check() {
                CloseCheck::Close => self.close_unless_gone(window, cx),
                CloseCheck::Confirm(_) | CloseCheck::AfterWriting(_) => {
                    self.save_then(AfterSave::Close, overwrite, window, cx);
                }
            },
            AppRequest::Revert => self.revert(window, cx),
            AppRequest::Tabs(request) => cx.emit(TextTabEvent::Tabs(request)),
            // `:set preview` は Markdown でなければ知らせるだけ
            AppRequest::SetOption(VimOption::Preview, toggle) => {
                self.set_preview(toggle, PreviewCloser::Toggle, window, cx);
            }
            // `:set`・`:set ts`: 付帯情報に渡し、見せ方・表・色付けと Vim の設定（`:set ts` の幅は `>>` と Insert
            // モードの Tab の幅にもなる）を合わせ直す
            AppRequest::SetOption(option, toggle) => {
                self.send_document(DocumentEvent::SetOption(option, toggle), window, cx);
            }
            AppRequest::SetTabWidth(width) => {
                self.send_document(DocumentEvent::SetTabWidth(width), window, cx);
            }
            AppRequest::InsertLines { source, incoming } => {
                self.insert_lines(source, incoming, window, cx);
            }
            AppRequest::RunExternal(command) => self.run_external(command, window, cx),
            AppRequest::Filter { command, incoming } => {
                self.filter_lines(command, incoming, window, cx);
            }
        }
    }

    /// アプリのコマンドを呼ぶ（Vim・表・プレビューの `<Leader>` のあとのキー）
    pub(super) fn dispatch_command(
        &self,
        command: zz_core::command::CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.keeps_overview_closed(command) {
            return;
        }
        match crate::registry::action(command) {
            Some(action) => window.dispatch_action(action, cx),
            None => log::error!("vim.command_without_action command={}", command.as_str()),
        }
    }
}

/// 画面をスクロールする依頼か
const fn scrolls_view(effect: &Effect) -> bool {
    matches!(effect, Effect::ScrollLines(_) | Effect::ScrollCursorTo(_))
}
