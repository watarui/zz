//! Vim のコマンドライン（`:` `/` `?`）を、入力欄で打つ: `:` はウインドウが出す `:` のパレット、`/` `?` は本文の上の
//! 検索バー。どちらも入力欄なので、日本語も打てる。
//!
//! Vim が `:` を開いたら（`Effect::OpenCommandLine`）、ウインドウにパレットを出してもらう
//! （[`TextTabEvent::ExPalette`]）。パレットで決めたら、決めた順序（最近実行した Ex コマンドに足す・表のコマンド
//! `:B11`・Vim に確定する）を [`crate::ex_palette::submit`] に任せ、取り消したら Vim の
//! コマンドラインを閉じる。パレットを出す所のない差分の一覧では、打った文字は Core の画面のないエディタが持ち
//! （キーは本文の画面が受ける）、ステータスバーに出す。
//!
//! Vim が `/` `?` を開いたら、検索バーを、検索欄で Vim の検索を打つ形で開く（`FindEvent::ShowForVimSearch`）。
//! バーは打った文字列を数えて塗り、Vim に渡してもらう（`VimSearchStep`）: 打つたびに Vim が開いた所から探して
//! 一致へ動き、Enter で Vim が確定して（オペレータのあとなら当てて）バーを閉じる。Esc で閉じたら、Vim は開く前の
//! 所へ戻り、スクロール位置も開く前に戻す。打っている途中に、次へのボタン・置換・ほかの入口（Cmd-F など）でバーを
//! 使ったら、同じく Vim の検索を取り消して、ふつうの検索バーとして続ける（打った文字は検索欄に残る）。
//! パターンは、バーが数えて塗るのと同じ読み方で読んでもらう: 開いたときは
//! Vim の読み方（正規表現で、大文字小文字は Vim の ignorecase と smartcase）で、打っている間にボタンを押したら、
//! その切り替え（バーが `VimSearchStep` に添えて渡す）。

use gpui_kit::{Context, Window};
use zz_core::app::find::{FindEvent, VimSearchStep};
use zz_core::next::command::CommandLineKind;
use zz_core::next::state::Vim;
use zz_core::pattern::Direction;

use super::{TextTab, TextTabEvent};
use crate::ex_palette::ExPaletteOwner;
use crate::table_pane::TableOwner as _;

impl TextTab {
    /// Vim がコマンドラインを開いた: `:` ならパレットを出してもらい、`/` `?` なら検索バーを開く
    pub(super) fn open_command_line(
        &mut self,
        kind: CommandLineKind,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let direction = match kind {
            CommandLineKind::Ex => {
                cx.emit(TextTabEvent::ExPalette(text.to_string()));
                return;
            }
            CommandLineKind::SearchForward => Direction::Forward,
            CommandLineKind::SearchBackward => Direction::Backward,
        };
        self.search_scroll = Some(self.pane.read(cx).scroll_position());
        let case = self.editor.vim().map_or_default(Vim::case_options);
        self.send_find(FindEvent::ShowForVimSearch { direction, case }, window, cx);
    }

    /// Vim がコマンドラインを閉じた。検索バー・パレットで決めた・取り消したときは、そちらが先に閉じている。Vim の外の
    /// 操作（元に戻すなど）で閉じたときは、`/` `?` を打っていた検索バーもここで閉じる（スクロール位置は戻さない）
    pub(super) fn command_line_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.types_vim_search() {
            self.search_scroll = None;
            self.send_find(FindEvent::Hide, window, cx);
        }
    }

    /// 検索バーで打つ Vim の `/` `?` を、Core のコマンドラインに渡す（[`crate::find_bar::FindBarOwner::vim_search`]）。
    /// パターンは、バーが添えた読み方で読んでもらう
    pub(super) fn vim_search_step(
        &mut self,
        step: VimSearchStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare(cx);
        match step {
            // 開いた所から探し直して一致へ動く（見えるようにスクロールする）
            VimSearchStep::Typed { text, reading } => {
                self.editor.read_typed_searches(reading);
                let requests = self.editor.change_command_line(text.as_str());
                self.after_press(requests, window, cx);
            }
            // キーで打った Enter と同じく、OS のクリップボードを先に読んでから確定させる
            VimSearchStep::Submitted { text, reading } => {
                self.search_scroll = None;
                self.notices.clear();
                self.read_clipboard(cx);
                self.sync_change_starts(cx);
                self.editor.read_typed_searches(reading);
                let pressed = self.editor.submit_command_line(text.as_str());
                self.finish(pressed, window, cx);
            }
            // 開く前の所へ戻り、スクロール位置も戻す
            VimSearchStep::Cancelled => {
                let requests = self.editor.cancel_command_line();
                self.after_press(requests, window, cx);
                if let Some(scroll) = self.search_scroll.take() {
                    self.pane
                        .update(cx, |pane, cx| pane.restore_scroll(scroll, cx));
                }
            }
        }
    }

    /// 本文の画面で打っているコマンドライン（キーを Core が受け、ステータスバーに出す）の種類と、打ってある文字列。
    /// パレット・検索バーで打っている間と、コマンドラインのモードでないときは `None`
    pub(super) fn command_line_on_body(&self) -> Option<(CommandLineKind, &str)> {
        let (kind, typed) = self.editor.command_line()?;
        let on_body = match kind {
            // パレットを出す所のない差分の一覧だけ
            CommandLineKind::Ex => self.is_diff_listing(),
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward => {
                !self.find.types_vim_search()
            }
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
        self.notices.clear();
        self.read_clipboard(cx);
        self.prepare(cx);
        // `]c` `[c` の行き先（`:norm ]c`）
        self.sync_change_starts(cx);
        let pressed = self.editor.submit_command_line(text);
        self.finish(pressed, window, cx);
    }
}
