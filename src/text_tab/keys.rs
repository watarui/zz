//! キー: タブの画面と同じく、ほかのどこよりも先にキーを受け取り（`intercept_keystrokes`）、`key_route` の振り分け
//! （利用者が割り当てたキー・元に戻す / やり直す・Vim）に従って、Vim のキーを Core の `HeadlessEditor::press` に渡す。
//! 受けなかったキーは、アプリのショートカットに任せる。表・プレビューを出している間は、先にそちらへ回す
//! （Vim のコマンドラインを打っている間を除く）。
//!
//! OS の編集のキー（語ごとの移動・行頭まで消すなど。Core の表 `EditingKey::of`）は、Vim に渡るキーなら Vim が
//! 受けなかったときに、Vim に渡らないキー（Option・Alt の組・Home・End など）ならそのまま、Core が当てる。当てるのは
//! 文字を打てるモードと Vim を切っているときだけ（文書の画面のエディタコンポーネントが受けていたときと同じ）。

use gpui_kit::{App, Context, Keystroke, KeystrokeEvent, Window};
use zz_core::app::find::FindEvent;
use zz_core::config::KeyStyle;
use zz_core::encoding::LineEnding;
use zz_core::key::{KeyInput, Modifier};
use zz_core::pattern::Direction;
use zz_core::text::Selections;
use zz_core::vim::{EditingKey, Event, ModeKind, Taken};

use super::{ClipboardState, TextTab};
use crate::key_route::{
    HistoryKeys, KeyRoute, UserKeys, alias_of, app_binds, editing_key, is_enter_alias, key_input,
    route, types_text, vim_takes_alias,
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
        // 検索バーで打つ Vim の `/` `?` は、Enter の別名の Ctrl と文字（`Ctrl-J` `Ctrl-M`）でも確定する（キーで打つ
        // コマンドラインと同じ。変換中は IME に任せる）
        if self.find.types_vim_search()
            && self.find.has_focus(window, cx)
            && !self.find.is_composing(window, cx)
            && is_enter_alias(&event.keystroke)
        {
            self.send_find(FindEvent::Enter(Direction::Forward), window, cx);
            return true;
        }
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
        // OS の編集のキー（語ごとの移動・行頭まで消すなど。文書の画面ではエディタコンポーネントが受けていた）
        let editing = editing_key(&event.keystroke);
        match to {
            KeyRoute::Pass => match (editing, vim) {
                // Vim に渡らない編集のキーは、文字を打てるモードと Vim を切っているときだけ Core が当てる（ほかの
                // モードでは、アプリのショートカットに任せる）
                (Some(editing), _) => self.type_editing_key(editing, window, cx),
                // Vim を切っていれば、修飾キーなし・Shift だけのキーをエディタの打鍵として渡す（ほかはアプリの
                // ショートカット）
                (None, None) => key_input(&event.keystroke, self.clock.now())
                    .filter(|input| matches!(input.modifier, Modifier::None | Modifier::Shift))
                    .is_some_and(|input| self.press(input, window, cx)),
                (None, Some(_)) => false,
            },
            // Vim を切っているときの Esc: 選択を外し、カーソルを選択の動く側の端に置く
            KeyRoute::Deselect => {
                let head = self.editor.buffer().selections().primary().head();
                self.select(&Selections::cursor(head), window, cx);
                true
            }
            KeyRoute::Undo => self.rewind(true, window, cx),
            KeyRoute::Redo => self.rewind(false, window, cx),
            // Vim のキーと、Vim を切っているときの Enter・Tab・Shift-Tab（リストの項目の続きと、Vim が受けなかった
            // 編集のキーは、Core が当てる）
            KeyRoute::Vim(input) | KeyRoute::List(input) => {
                self.press_with(input, editing, window, cx)
            }
        }
    }

    /// Vim に渡らない編集のキーを Core に渡し、返った依頼を実行する。だれかが受けたら true（受けなければ、
    /// ステータスバーの知らせも消さない）
    fn type_editing_key(
        &mut self,
        key: EditingKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.prepare(cx);
        let pressed = self.editor.type_editing_key(key);
        if pressed.taken != Taken::Nobody {
            self.notices.clear();
        }
        self.finish(pressed, window, cx)
    }

    /// 元に戻す・やり直す（ショートカットとアプリのコマンド。`undo` が false ならやり直す）: どのモードでも、Vim の
    /// キーを通さずに Core の履歴で当てる。だれかが受けたら true
    pub(super) fn rewind(
        &mut self,
        undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.notices.clear();
        self.prepare(cx);
        let pressed = if undo {
            self.editor.undo_outside_vim()
        } else {
            self.editor.redo_outside_vim()
        };
        self.finish(pressed, window, cx)
    }

    /// Core にキーを渡し、返った依頼を実行する。だれかが受けたら true
    pub(super) fn press(
        &mut self,
        input: KeyInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.press_with(input, None, window, cx)
    }

    /// [`Self::press`] と同じ。`editing` は、押したキーの編集のキーの操作（Vim が受けなかったら Core が当てる）
    fn press_with(
        &mut self,
        input: KeyInput,
        editing: Option<EditingKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.notices.clear();
        self.read_clipboard(cx);
        self.prepare(cx);
        // `]c` `[c` の行き先（変更箇所の印の始まり）
        self.sync_change_starts(cx);
        // ジャンプリストをたどるキーかは、ログに書くためだけに見る（キーの表を引くので、debug のログが切れていれば
        // 見ない）
        let jump = if log::log_enabled!(log::Level::Debug) {
            self.editor.vim().jump_key(input)
        } else {
            None
        };
        let pressed = self.editor.press_with(input, editing);
        let taken = self.finish(pressed, window, cx);
        if let Some(direction) = jump {
            self.log_jump(direction, cx);
        }
        taken
    }

    /// ジャンプリストをたどるキーで動いたか、たどれなかったかと、そのあとのカーソル（`行:列`）を debug のログに書く
    /// （文書の画面と同じ行）。Vim の状態機械はログを書かないので、Vim の結果を受け取ったここで書く
    fn log_jump(&self, direction: Direction, cx: &App) {
        let key = match direction {
            Direction::Backward => "Ctrl-O",
            Direction::Forward => "Ctrl-I",
        };
        let at = self.position(cx);
        if self.editor.vim().failed() {
            log::debug!("jump_list.stayed key={key} cursor={at}");
        } else {
            log::debug!("jump_list.moved key={key} cursor={at}");
        }
    }

    /// このタブで写したあと・選んだあとに読んでいない OS のクリップボードを外界から読み、改行を LF にそろえて Vim の
    /// レジスタに渡す（`p` が、ほかでコピーしたものを貼るように）
    pub(super) fn read_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.clipboard == ClipboardState::Read {
            return;
        }
        self.clipboard = ClipboardState::Read;
        let Some(text) = self.host.read_clipboard(cx) else {
            return;
        };
        let text = LineEnding::normalize(&text);
        let handled = self
            .editor
            .handle(Event::ClipboardRead(text.as_ref().into()));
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
