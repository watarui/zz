//! Vim のキーの横取り。
//!
//! エディタコンポーネントより先にキーを受け取り（`intercept_keystrokes`）、[`KeyInput`] に直して Vim の状態機械に渡す
//! （渡したあと、返った依頼を当てるのは `vim_effects`）。表表示のときは表に回す（`table_key`）。
//! 利用者が設定で割り当てたキー（[`UserKeys`]）は、その前に横取りをやめてアプリに任せる。
//! キーをどこへ回すか（[`route`]）と、Vim に渡すキーの選り分けは、GPUI の画面に触らない関数にして `key_route` に置く。

use gpui_kit::base::input::{Backspace, Enter, IndentInline};
use gpui_kit::{App, Context, Focusable as _, KeystrokeEvent, Window};
use zz_core::app::document::Verdict;
use zz_core::key::{Key, KeyInput};
use zz_core::pattern::Direction;
use zz_core::text::{RopeText, TextSource as _};
use zz_core::transform::lists::{Around, Lists};
use zz_core::vim::{Event, ModeKind};

use super::edit_history::UndoDirection;
use super::editor::TextChange;
use super::{Body, DocumentView};
use crate::key_route::{
    HistoryKeys, KeyRoute, UserKeys, alias_of, app_binds, key_input, route, types_text,
    vim_takes_alias,
};
use crate::table_pane;

impl DocumentView {
    /// キーを処理する。処理した（エディタコンポーネントに渡さない）なら true。
    pub(super) fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 基本のキーの一覧を出している間は、閉じるキーかを先に見る（ほかのキーは閉じてから、このあとでいつもどおり効く）。
        // `<Leader>` のキーで閉じたかは、処理し終えてから見る
        let overview = self.overview_shown();
        let handled =
            self.overview_key(&event.keystroke, window, cx) || self.route_key(event, window, cx);
        self.note_overview_leader(overview, &event.keystroke, cx);
        handled
    }

    /// キーを Vim（表表示では表）・アプリ・エディタコンポーネントのどれかに回す。処理したなら true
    fn route_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 利用者が割り当てたキーは、Vim（表を含む）より先にアプリが受ける
        if cx
            .try_global::<UserKeys>()
            .is_some_and(|keys| keys.takes(&event.keystroke, &window.context_stack()))
        {
            return false;
        }
        match self.body {
            Body::Table(_) => {
                let Some(input) = key_input(&event.keystroke, self.vim.now()) else {
                    return false;
                };
                return table_pane::table_key(self, input, window, cx);
            }
            Body::Preview(_) => return self.preview_key(event, window, cx),
            Body::Text | Body::DiffListing(_) => {}
        }
        let state = self.editor.read(cx);
        let on_editor = state.focus_handle(cx).is_focused(window);
        let on_holder = self.focus.holder.is_focused(window);
        log::trace!(
            "input.key keystroke={} editor={on_editor} view={on_holder} composing={} keymap={:?}",
            crate::logger::value(format_args!("{:?}", event.keystroke)),
            state.is_composing(),
            self.config.keymap
        );
        // エディタもフォーカスの置き場所もフォーカスがない（ほかのタブや入力欄にある）とき、
        // 日本語の変換中は横取りしない
        if !(on_editor || on_holder) || state.is_composing() {
            return false;
        }
        let vim = self.active_vim_mode();
        let has_selection = !state.selected_range().is_empty();
        let cursor = state.cursor();
        let history = HistoryKeys::with_shortcuts(&self.config.keys.shortcuts);
        let to = route(
            &event.keystroke,
            vim,
            has_selection,
            self.vim.now(),
            &history,
        );
        // ほかのキーの別名の Ctrl と文字は、今の文脈に割り当てがあれば、Vim に渡さずそちらに任せる
        let typing = vim.is_some_and(ModeKind::types_text);
        let alias = match to {
            KeyRoute::Vim(input) => alias_of(input, typing),
            _ => None,
        };
        let to = if vim_takes_alias(
            alias,
            alias.is_some_and(|alias| app_binds(&event.keystroke, alias, window, cx)),
        ) {
            to
        } else {
            KeyRoute::Pass
        };
        let handled = match to {
            KeyRoute::Pass => false,
            KeyRoute::Deselect => {
                self.select(cursor..cursor, cx);
                true
            }
            KeyRoute::List(input) => self.list_key(input, window, cx),
            KeyRoute::Undo => {
                self.undo_or_redo_outside_vim(UndoDirection::Undo, window, cx);
                true
            }
            KeyRoute::Redo => {
                self.undo_or_redo_outside_vim(UndoDirection::Redo, window, cx);
                true
            }
            KeyRoute::Vim(input) => {
                self.clear_notice();
                // ジャンプリストのキーかは、ログに書くためだけに見る（前置きの文字列を作り、キーの表を引くので、
                // debug のログが切れていれば見ない）
                let jump = if log::log_enabled!(log::Level::Debug) {
                    self.vim.machine.jump_key(input)
                } else {
                    None
                };
                let handled = self.send_to_vim(Event::Key(input), window, cx);
                if let Some(direction) = jump {
                    self.log_jump(direction, cx);
                }
                handled || self.type_alias(alias, typing, window, cx)
            }
        };
        if handled {
            return true;
        }
        // 残りはエディタコンポーネントに届く。読み取り専用なら打った文字は黙って捨てられるので、止めて知らせる
        // （Backspace・改行などのアクションは `with_ignored_edit_notice`、貼り付けなどは `with_edit_actions` が知らせる）
        if types_text(&event.keystroke) && self.refuses_direct_edits(window, cx) {
            self.show_edit_blocked();
            cx.notify();
            return true;
        }
        false
    }

    /// Vim が受け取らなかった別名のキー（打つモードの `Ctrl-H` `Ctrl-J` `Ctrl-M` `Ctrl-I`）を、読み替えた先の
    /// キー（Backspace・Enter・Tab）のアクションとしてエディタコンポーネントに送る（そのキーを打ったときに
    /// エディタコンポーネントがするのと同じ。読み取り専用で受けなければ、エディタの側が知らせる）。送ったら true
    fn type_alias(
        &self,
        alias: Option<Key>,
        typing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !typing {
            return false;
        }
        let handle = self.editor.read(cx).focus_handle(cx);
        match alias {
            Some(Key::Backspace) => handle.dispatch_action(&Backspace, window, cx),
            Some(Key::Enter) => handle.dispatch_action(
                &Enter {
                    secondary: false,
                    shift: false,
                },
                window,
                cx,
            ),
            Some(Key::Tab) => handle.dispatch_action(&IndentInline, window, cx),
            _ => return false,
        }
        true
    }

    /// ジャンプリストをたどるキーで動いたか、たどれなかったかと、そのあとのカーソル（`行:列`）を debug のログに書く。
    /// Vim の状態機械はログを書かないので、Vim の結果を受け取ったここで書く
    fn log_jump(&self, direction: Direction, cx: &App) {
        let key = match direction {
            Direction::Backward => "Ctrl-O",
            Direction::Forward => "Ctrl-I",
        };
        let at = self.position(cx);
        if self.vim.machine.failed() {
            log::debug!("jump_list.stayed key={key} cursor={at}");
        } else {
            log::debug!("jump_list.moved key={key} cursor={at}");
        }
    }

    /// Vim を使わないときの Enter・Tab・Shift-Tab（[`KeyRoute::List`]）: リストの項目の行なら、Insert モードの Vim と
    /// 同じ置き換え（[`Lists::key_edit`]。言語が Markdown のときだけ）を 1 つの編集として当てる（元に戻す 1 回で戻る）。
    /// 当てたら（読み取り専用で止めたときも）true。リストの項目でない・選択があるなら、エディタに任せて false。
    ///
    /// 当てるのは主のカーソルの行だけ（エディタコンポーネントから複数のカーソルは読めない。ほかのカーソルは消える。
    /// Insert モードの Vim の置き換えと同じ）
    fn list_key(&mut self, input: KeyInput, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let lists = self.document.language().lists();
        if matches!(lists, Lists::Off) {
            return false;
        }
        let width = self.document.tab_width(&self.config);
        let (line_start, edit) = {
            let state = self.editor.read(cx);
            let selection = state.selected_range();
            if !selection.is_empty() {
                return false;
            }
            let text = RopeText(state.text());
            let line = text.line_of(selection.start);
            let start = text.line_start(line);
            let at = selection.start - start;
            // 柵で囲んだコードブロックの中なら、項目に見える行でもふつうのキー
            let lists = lists.at(
                &text.line(line),
                (0..line).rev().map(|above| text.line(above)),
            );
            // 上と下の行（近い順）は、字下げの行き先と続ける番号を決める項目を探すのに使う
            let around = Around {
                above: (0..line).rev().map(|above| text.line(above)),
                below: (line + 1..text.line_count()).map(|below| text.line(below)),
            };
            let edit = lists.key_edit(
                input.key,
                input.modifier,
                &text.line(line),
                at,
                around,
                width,
            );
            (start, edit)
        };
        let Some(edit) = edit else {
            return false;
        };
        let range = line_start + edit.range.start..line_start + edit.range.end;
        let change = TextChange::Replace {
            range,
            text: &edit.text,
        };
        if self.change_text(change, window, cx) == Verdict::Allow {
            let cursor = line_start + edit.cursor;
            self.select(cursor..cursor, cx);
        }
        cx.notify();
        true
    }
}
