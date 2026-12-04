//! Vim のキーの横取りと、Vim の依頼（[`Command`]）の解釈。
//!
//! エディタコンポーネントより先にキーを受け取り（`intercept_keystrokes`）、[`KeyInput`] に直して Vim の状態機械に渡す。
//! 返った依頼は、エディタコンポーネントやほかの機能に当てる（effects as data の解釈器）。
//! キーをどこへ回すか（[`route`]）と、GPUI のキーの読み替え（[`key_input`]）は GPUI の画面に触らない関数にして、
//! テストで確かめる。

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::component::input::EditorState;
use gpui_kit::{Context, Focusable as _, Keystroke, KeystrokeEvent, Window};
use zz_core::app::document::{Access, DocumentEvent, Verdict};
use zz_core::config::{AppConfig, ClipboardSync};
use zz_core::vim::{
    Command, Event, Key, KeyInput, Millis, ModeKind, Modifier, Reaction, Settings, View, Viewport,
};

use super::command_line::ExUi;
use super::editor::tab_width;
use super::{DocumentView, ViewEvent};
use crate::rope_text::RopeText;

/// 設定から Vim の設定を作る
pub(super) fn vim_settings(config: &AppConfig) -> Settings {
    Settings {
        escape_sequences: config.vim.escape_sequences.clone(),
        escape_timeout_ms: u64::from(config.vim.escape_timeout_ms),
        shift_width: tab_width(config),
        clipboard: config.vim.clipboard,
    }
}

/// エディタコンポーネントに見えている行を Vim に渡す形にする（まだ描いていなければ既定の値）
fn viewport(state: &EditorState) -> Viewport {
    match state.visible_row_range() {
        Some(rows) if !rows.is_empty() => Viewport {
            page_lines: rows.len(),
            visible_lines: Some(rows.start..=rows.end - 1),
        },
        _ => Viewport::default(),
    }
}

/// GPUI のキーを Vim のキーに直す。Vim に渡さないキー（Alt 付き・ファンクションキーなど）は `None`。
fn key_input(keystroke: &Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.alt || modifiers.function {
        return None;
    }
    let arrow = matches!(keystroke.key.as_str(), "left" | "right" | "up" | "down");
    let modifier = if modifiers.platform {
        Modifier::Platform
    } else if modifiers.control {
        Modifier::Control
    } else if modifiers.shift && arrow {
        Modifier::Shift
    } else {
        Modifier::None
    };
    // PageDown / PageUp は Vim の Ctrl-f / Ctrl-b（1 画面）として扱う。
    // Ctrl の一部を別のキーに割り当て直している環境では、Ctrl-f / Ctrl-b が届かないため
    let page = match keystroke.key.as_str() {
        "pagedown" => Some('f'),
        "pageup" => Some('b'),
        _ => None,
    };
    if let (Some(ch), false) = (page, modifiers.modified()) {
        return Some(KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at,
        });
    }
    let key = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        key => {
            // Ctrl 付きは修飾なしの文字（Ctrl-r なら r）、それ以外は Shift を反映した文字
            let text = if modifier == Modifier::None {
                keystroke.key_char.as_deref()?
            } else {
                key
            };
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Key::Char(ch),
                _ => return None,
            }
        }
    };
    Some(KeyInput { key, modifier, at })
}

/// 本文にフォーカスがあるときのキーの回し先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyRoute {
    /// 横取りしない（エディタコンポーネントやアプリのショートカットに任せる）
    Pass,
    /// 選択を外す
    Deselect,
    /// 元に戻す / やり直すをエディタコンポーネントに送る
    Undo,
    Redo,
    /// 読み取り専用なので止めて、知らせる
    EditBlocked,
    /// Vim に渡す
    Vim(KeyInput),
}

/// キーをどこへ回すかを決める。
///
/// - Vim OFF（`vim` が `None`）: 普通のエディタとして、Esc で選択を外すだけ（エディタコンポーネントは Esc で何もしない）
/// - Vim ON: Insert モード以外ではエディタにフォーカスがなく、エディタコンポーネントのショートカットが効かないので、
///   元に戻す / やり直すだけエディタコンポーネントに送る。ほかは Vim のキーに直せるものを Vim に渡す
fn route(
    keystroke: &Keystroke,
    vim: Option<ModeKind>,
    has_selection: bool,
    access: Access,
    at: Millis,
) -> KeyRoute {
    let modifiers = keystroke.modifiers;
    let Some(mode) = vim else {
        let deselects = keystroke.key == "escape" && !modifiers.modified() && has_selection;
        return if deselects {
            KeyRoute::Deselect
        } else {
            KeyRoute::Pass
        };
    };
    if modifiers.platform && mode != ModeKind::Insert && keystroke.key == "z" {
        return match access {
            Access::ReadOnly => KeyRoute::EditBlocked,
            Access::Editable if modifiers.shift => KeyRoute::Redo,
            Access::Editable => KeyRoute::Undo,
        };
    }
    key_input(keystroke, at).map_or(KeyRoute::Pass, KeyRoute::Vim)
}

impl DocumentView {
    /// キーの時刻（画面を作ってからのミリ秒。`jk` の待ち時間に使う）
    pub(super) fn now(&self) -> Millis {
        Millis(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    /// キーを処理する。処理した（エディタコンポーネントに渡さない）なら true。
    pub(super) fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shows_table() {
            return self.grid_key(event, window, cx);
        }
        let state = self.state.read(cx);
        let on_editor = state.focus_handle(cx).is_focused(window);
        let on_holder = self.focus.holder.is_focused(window);
        log::trace!(
            "key {:?} editor={on_editor} view={on_holder} composing={} vim={}",
            event.keystroke,
            state.is_composing(),
            self.vim_enabled()
        );
        // エディタもフォーカスの置き場所もフォーカスがない（ほかのタブや入力欄にある）とき、
        // 日本語の変換中は横取りしない
        if !(on_editor || on_holder) || state.is_composing() {
            return false;
        }
        let vim = self.vim_enabled().then(|| self.vim.mode());
        let has_selection = !state.selected_range().is_empty();
        let cursor = state.cursor();
        let access = self.document.access();
        match route(&event.keystroke, vim, has_selection, access, self.now()) {
            KeyRoute::Pass => false,
            KeyRoute::Deselect => {
                self.select(cursor..cursor, cx);
                true
            }
            KeyRoute::EditBlocked => {
                self.notify_edit_blocked();
                true
            }
            KeyRoute::Undo => {
                self.dispatch_to_editor(&Undo, window, cx);
                true
            }
            KeyRoute::Redo => {
                self.dispatch_to_editor(&Redo, window, cx);
                true
            }
            KeyRoute::Vim(input) => {
                self.clear_message();
                self.send(Event::Key(input), window, cx)
            }
        }
    }

    /// Vim に起きたことを渡し、返った依頼を当てる。Vim が受け取らなかったら false。
    pub(super) fn send(
        &mut self,
        event: Event<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 読み取り専用なら、止めたときに戻せるように操作の前の Vim を取っておく
        let before = (self.document.access() == Access::ReadOnly).then(|| self.vim.clone());
        let reaction = {
            let state = self.state.read(cx);
            let view = View {
                text: &RopeText(state.text()),
                selection: state.selected_range(),
                viewport: viewport(state),
            };
            let mode = self.vim.mode();
            let _span = crate::telemetry::span("vim.key");
            let reaction = self.vim.handle(event, &view);
            log::trace!(
                "vim {event:?} {mode:?} -> {:?} {reaction:?}",
                self.vim.mode()
            );
            reaction
        };
        let Reaction::Handled(commands) = reaction else {
            return false;
        };
        if let Some(before) = before {
            let verdict = self
                .document
                .judge_vim(&commands, before.mode(), self.vim.mode());
            if verdict == Verdict::Block {
                self.vim = before;
                self.notify_edit_blocked();
                cx.notify();
                return true;
            }
        }
        for command in commands {
            self.apply(command, window, cx);
        }
        self.expect_current_selection(cx);
        self.sync_focus(window, cx);
        self.sync_cursor(cx);
        cx.notify();
        true
    }

    /// Vim の依頼を 1 つ当てる（effects as data の解釈器）
    fn apply(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::MoveCursor(offset) => self.select(offset..offset, cx),
            Command::Select(range) => self.select(range, cx),
            // エディタコンポーネントから複数の選択は読み出せないので、生成・変換のために覚えておく
            Command::SelectBlock(ranges) => {
                self.block.clone_from(&ranges);
                self.select_block(ranges, cx);
            }
            Command::Replace { range, text } => self.replace(range, &text, window, cx),
            Command::Undo => self.dispatch_to_editor(&Undo, window, cx),
            Command::Redo => self.dispatch_to_editor(&Redo, window, cx),
            Command::OpenCommandLine(prompt) => {
                self.fill_command_line(window, cx);
                if prompt == zz_core::vim::Prompt::Ex && self.ex_ui != ExUi::Bar {
                    self.ex_ui = ExUi::Palette { open: true };
                    let text = self
                        .vim
                        .command_line()
                        .map_or_else(String::new, |(_, text)| text.to_string());
                    cx.emit(ViewEvent::ExPalette(text));
                }
            }
            Command::Notify(notice) => self.notify_message(notice.to_string(), notice.is_error()),
            Command::CopyToClipboard(text) => {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
            }
            Command::Write => self.save(window, cx),
            Command::Close => cx.emit(ViewEvent::CloseRequested),
            Command::Tabs(request) => cx.emit(ViewEvent::Tabs(request)),
            // 表示のスクロールは、エディタコンポーネントがカーソルを見える位置に保つのに任せる
            Command::ScrollLines(lines) => self.scroll_lines(lines, cx),
            Command::SetOption(option, toggle) => {
                self.send_document(DocumentEvent::SetOption(option, toggle), window, cx);
            }
            Command::SetTabWidth(width) => self.set_tab_width(width, cx),
            Command::SaveAs(name) => self.save_as_name(&name, window, cx),
            Command::Revert => self.revert(window, cx),
            Command::ShowDirectory => self.show_directory(),
            Command::Insert {
                source,
                at,
                newline_before,
            } => self.insert_from(source, at, newline_before, window, cx),
            Command::RunShell(command) => self.run_shell(command, window, cx),
            Command::Filter { range, command } => self.filter(range, command, window, cx),
            Command::Normal { lines, keys } => self.run_normal(lines, &keys, window, cx),
        }
    }

    /// 今の処理（コピーなど）が終わってからクリップボードを読む
    pub(super) fn read_clipboard_later(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.read_clipboard(window, cx));
        });
    }

    /// OS のクリップボードを読んで Vim に知らせる（ほかでコピーしたものを `p` で貼れるように）。
    /// キーのたびには読まない（Linux ではほかのアプリとのやり取りになる）。ウインドウやタブに戻ったとき・
    /// このタブでコピーしたとき・マウスでボタンを押したあとに読む
    pub(super) fn read_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.vim_enabled() || self.config.vim.clipboard == ClipboardSync::Never {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = text.replace("\r\n", "\n");
        self.send(Event::ClipboardRead(&text), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0)).map(|input| (input.key, input.modifier))
    }

    #[test]
    fn arrows_pass_shift() {
        assert_eq!(input("left"), Some((Key::Left, Modifier::None)));
        assert_eq!(input("shift-left"), Some((Key::Left, Modifier::Shift)));
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::None)));
    }

    #[test]
    fn page_keys_scroll_one_screen() {
        assert_eq!(input("pagedown"), Some((Key::Char('f'), Modifier::Control)));
        assert_eq!(input("pageup"), Some((Key::Char('b'), Modifier::Control)));
    }

    #[test]
    fn keys_bound_to_copy_paste_are_not_passed() {
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
        assert_eq!(input("alt-x"), None);
    }

    fn routed(keys: &'static str, vim: Option<ModeKind>, has_selection: bool) -> KeyRoute {
        let keystroke = Keystroke::parse(keys).unwrap();
        route(&keystroke, vim, has_selection, Access::Editable, Millis(0))
    }

    #[test]
    fn without_vim_only_escape_with_selection_is_taken() {
        assert_eq!(routed("escape", None, true), KeyRoute::Deselect);
        assert_eq!(routed("escape", None, false), KeyRoute::Pass);
        assert_eq!(routed("shift-escape", None, true), KeyRoute::Pass);
        assert_eq!(routed("j", None, true), KeyRoute::Pass);
        assert_eq!(routed("cmd-z", None, false), KeyRoute::Pass);
    }

    #[test]
    fn with_vim_keys_go_to_vim() {
        let normal = Some(ModeKind::Normal);
        let key = KeyInput {
            key: Key::Char('r'),
            modifier: Modifier::Control,
            at: Millis(0),
        };
        assert_eq!(routed("ctrl-r", normal, false), KeyRoute::Vim(key));
        let escape = KeyInput::plain(Key::Escape, Millis(0));
        assert_eq!(routed("escape", normal, true), KeyRoute::Vim(escape));
        // Vim のキーに直せないものは横取りしない
        assert_eq!(routed("alt-x", normal, false), KeyRoute::Pass);
        assert_eq!(routed("f5", normal, false), KeyRoute::Pass);
    }

    #[test]
    fn undo_and_redo_are_sent_to_editor_outside_insert_mode() {
        let normal = Some(ModeKind::Normal);
        assert_eq!(routed("cmd-z", normal, false), KeyRoute::Undo);
        assert_eq!(routed("cmd-shift-z", normal, false), KeyRoute::Redo);
        assert_eq!(
            routed("cmd-z", Some(ModeKind::Visual), true),
            KeyRoute::Undo
        );
        // Insert モードではエディタにフォーカスがあるので、エディタコンポーネントのショートカットに任せる
        // （Vim には Cmd 付きのキーとして渡り、Vim が受け取らなければエディタコンポーネントに届く）
        let insert = routed("cmd-z", Some(ModeKind::Insert), false);
        assert!(matches!(insert, KeyRoute::Vim(_)));
    }

    #[test]
    fn undo_is_blocked_when_read_only() {
        let keystroke = Keystroke::parse("cmd-z").unwrap();
        let normal = Some(ModeKind::Normal);
        let blocked = route(&keystroke, normal, false, Access::ReadOnly, Millis(0));
        assert_eq!(blocked, KeyRoute::EditBlocked);
    }
}
