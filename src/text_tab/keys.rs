//! キー: タブの画面と同じく、ほかのどこよりも先にキーを受け取り（`intercept_keystrokes`）、`key_route` の振り分け
//! （利用者が割り当てたキー・元に戻す / やり直す・Vim）に従って、Vim のキーを Core の `HeadlessEditor::press` に渡す。
//! 受けなかったキーは、アプリのショートカットに任せる。表・プレビューを出している間は、先にそちらへ回す
//! （Vim のコマンドラインを打っている間を除く）。

use gpui_kit::{App, Context, Keystroke, KeystrokeEvent, Window};
use zz_core::config::KeyStyle;
use zz_core::key::{KeyInput, Modifier};
use zz_core::text::Selections;
use zz_core::vim::{Event, ModeKind};

use super::{ClipboardState, MessageLine, TextTab};
use crate::key_route::{
    HistoryKeys, KeyRoute, UserKeys, alias_of, app_binds, key_input, route, types_text,
    vim_takes_alias,
};

impl TextTab {
    /// ほかのどこよりも先にキーを受け取る（受けたキーは、ほかへ伝えない）
    pub(super) fn intercept_keys(cx: &mut Context<Self>) -> gpui_kit::Subscription {
        let weak = cx.entity().downgrade();
        cx.intercept_keystrokes(move |event, window, cx| {
            let Some(this) = weak.upgrade() else { return };
            if this.update(cx, |this, cx| this.handle_key(event, window, cx)) {
                cx.stop_propagation();
            }
        })
    }

    /// キーを処理する。処理した（アプリに渡さない）なら true
    fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 日本語の変換中は、キーを IME に任せる
        if !self.on_body(window, cx) || self.editor.composition().is_some() {
            return false;
        }
        // 利用者が割り当てたキーは、Vim（プレビューと表を含む）より先にアプリが受ける
        if cx
            .try_global::<UserKeys>()
            .is_some_and(|keys| keys.takes(&event.keystroke, &window.context_stack()))
        {
            return false;
        }
        // 表のキー（Vim のコマンドラインを打っている間は、Core に渡す）。表が受けなかったキーは、アプリと入力欄に任せる
        if self.shows_table() && self.editor.vim().command_line().is_none() {
            return self.table_key(event, window, cx);
        }
        // プレビューのキー（Vim のコマンドラインを打っている間は、Core に渡す）
        if self.shows_preview() && self.editor.vim().command_line().is_none() {
            return self.preview_key(event, window, cx);
        }
        log::trace!(
            "input.key keystroke={} view=text_tab",
            crate::logger::value(format_args!("{:?}", event.keystroke))
        );
        let vim = match self.config.keymap {
            KeyStyle::Vim => Some(self.editor.mode()),
            KeyStyle::Plain => None,
        };
        let history = HistoryKeys::with_shortcuts(&self.config.keys.shortcuts);
        let has_selection = !self.editor.selection().is_empty();
        let to = route(
            &event.keystroke,
            vim,
            has_selection,
            self.clock.now(),
            &history,
        );
        let to = give_way_to_app(&event.keystroke, to, vim, window, cx);
        // 文字を打てるモード（Vim を切っているときも）で打った文字は、IME の受け口が確定した文字として受ける
        // （[`super::ime`]）
        let typed = types_text(&event.keystroke);
        if matches!(to, KeyRoute::Vim(_) | KeyRoute::Pass) && self.takes_text_input() && typed {
            return false;
        }
        match to {
            KeyRoute::Pass => match vim {
                // Vim を切っていれば、修飾キーなし・Shift だけのキーをエディタの打鍵として渡す（ほかはアプリの
                // ショートカット）
                None => key_input(&event.keystroke, self.clock.now())
                    .filter(|input| matches!(input.modifier, Modifier::None | Modifier::Shift))
                    .is_some_and(|input| self.press(input, window, cx)),
                Some(_) => false,
            },
            // Vim を切っているときの Esc: 選択を外し、カーソルを選択の動く側の端に置く
            KeyRoute::Deselect => {
                let head = self.editor.buffer().selections().primary().head();
                self.select(&Selections::cursor(head), window, cx);
                true
            }
            KeyRoute::Undo => self.rewind(true, window, cx),
            KeyRoute::Redo => self.rewind(false, window, cx),
            // Vim を切っているときの Enter・Tab（リストの項目の続きは、まだこの画面にないので、ただのキーとして渡す）
            KeyRoute::Vim(input) | KeyRoute::List(input) => self.press(input, window, cx),
        }
    }

    /// 元に戻す・やり直す（ショートカットとアプリのコマンド。`undo` が false ならやり直す）: どのモードでも、Vim の
    /// キーを通さずに Core の履歴で当てる。だれかが受けたら true
    pub(super) fn rewind(
        &mut self,
        undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.message = MessageLine::Empty;
        self.prepare(cx);
        let pressed = if undo {
            self.editor.undo_outside_vim()
        } else {
            self.editor.redo_outside_vim()
        };
        self.finish(pressed, window, cx)
    }

    /// Core にキーを渡し、返った依頼を実行する。表を出している間にコマンドラインを決めるキーなら、先に表に読ませる
    /// （[`Self::submit_in_table`]）。だれかが受けたら true
    pub(super) fn press(
        &mut self,
        input: KeyInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(taken) = self.submit_in_table(input, window, cx) {
            return taken;
        }
        self.press_editor(input, window, cx)
    }

    /// Core にキーを渡し、返った依頼を実行する（表に読ませない）。だれかが受けたら true
    pub(super) fn press_editor(
        &mut self,
        input: KeyInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.message = MessageLine::Empty;
        self.read_clipboard(cx);
        self.prepare(cx);
        // `]c` `[c` の行き先（変更箇所の印の始まり）
        self.sync_change_starts(cx);
        let pressed = self.editor.press(input);
        self.finish(pressed, window, cx)
    }

    /// このタブで写したあと・選んだあとに読んでいない OS のクリップボードを読み、Vim のレジスタに渡す
    /// （`p` が、ほかでコピーしたものを貼るように）
    fn read_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.clipboard == ClipboardState::Read {
            return;
        }
        self.clipboard = ClipboardState::Read;
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let handled = self
            .editor
            .handle(Event::ClipboardRead(text.as_str().into()));
        // クリップボードを読んでもテキストは変わらず、返る依頼もない
        drop(handled);
    }
}

/// ほかのキーの別名の Ctrl と文字は、今の文脈に割り当てがあれば、Vim に渡さずアプリに任せる（タブの画面と同じ）
fn give_way_to_app(
    keystroke: &Keystroke,
    to: KeyRoute,
    vim: Option<ModeKind>,
    window: &Window,
    cx: &App,
) -> KeyRoute {
    let typing = vim.is_some_and(ModeKind::types_text);
    let alias = match to {
        KeyRoute::Vim(input) => alias_of(input, typing),
        _ => None,
    };
    let binds = alias.is_some_and(|alias| app_binds(keystroke, alias, window, cx));
    if vim_takes_alias(alias, binds) {
        to
    } else {
        KeyRoute::Pass
    }
}
