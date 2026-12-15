//! Vim のコマンドライン（`:`）を、ウインドウが出す `:` のパレットで打つ。
//!
//! Vim が `:` を開いたら（`VimEffect::OpenCommandLine`）、ウインドウにパレットを出してもらう
//! （[`TextTabEvent::ExPalette`]）。パレットで決めたら、決めた順序（最近実行した Ex コマンドに足す・表のコマンド
//! `:B11`・Vim に確定する）を文書の画面と共に使う [`crate::ex_palette::submit`] に任せ、取り消したら Vim の
//! コマンドラインを閉じる。打っている文字はパレットの入力欄が持つので、日本語も打てる。
//!
//! パレットを出す所のない差分の一覧では、打った文字は Core の画面のないエディタが持ち（キーは本文の画面が受ける）、
//! ステータスバーに出す。

use gpui_kit::{Context, Window};
use zz_core::vim::CommandLineKind;

use super::{MessageLine, TextTab, TextTabEvent};
use crate::ex_palette::ExPaletteOwner;
use crate::table_pane::TableOwner as _;

impl TextTab {
    /// Vim がコマンドラインを開いた: `:` ならパレットを出してもらう
    pub(super) fn open_command_line(&mut self, kind: CommandLineKind, cx: &mut Context<Self>) {
        match kind {
            CommandLineKind::Ex => {
                let text = self
                    .editor
                    .command_line()
                    .map_or_else(String::new, |(_, text)| text.to_string());
                cx.emit(TextTabEvent::ExPalette(text));
            }
            // 打った文字は Core が持ち、ステータスバーに出す
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward => {}
        }
    }

    /// 本文の画面で打っているコマンドライン（キーを Core が受け、ステータスバーに出す）の種類と、打ってある文字列。
    /// `:` をパレットで打っている間と、コマンドラインのモードでないときは `None`
    pub(super) fn command_line_on_body(&self) -> Option<(CommandLineKind, &str)> {
        let (kind, typed) = self.editor.command_line()?;
        let on_body = match kind {
            // パレットを出す所のない差分の一覧だけ
            CommandLineKind::Ex => self.is_diff_listing(),
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward => true,
        };
        on_body.then_some((kind, typed))
    }

    /// `:` のパレットで決めた（ウインドウが、パレットを閉じてフォーカスをこのタブに戻してから呼ぶ）
    pub fn submit_ex_palette(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.command_line().is_some() {
            crate::ex_palette::submit(self, text, window, cx);
        }
        cx.notify();
    }

    /// `:` のパレットを、決めずに閉じた（Esc・パレットの外を押した・タブを移った）: Vim のコマンドラインも閉じる
    pub fn cancel_ex_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_command_line(window, cx);
        cx.notify();
    }
}

impl ExPaletteOwner for TextTab {
    /// キーで打った Enter と同じく、OS のクリップボードを先に読んでから Core に確定させる
    fn submit_to_vim(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.message = MessageLine::Empty;
        self.read_clipboard(cx);
        self.prepare(cx);
        // `]c` `[c` の行き先（`:norm ]c`）
        self.sync_change_starts(cx);
        let pressed = self.editor.submit_command_line(text);
        self.finish(pressed, window, cx);
    }
}
