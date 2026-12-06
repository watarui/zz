//! Vim のキーの横取り。
//!
//! エディタコンポーネントより先にキーを受け取り（`intercept_keystrokes`）、[`KeyInput`] に直して Vim の状態機械に渡す
//! （渡したあと、返った依頼を当てるのは `vim_commands`）。表表示のときは表に回す（`table_key`）。
//! キーをどこへ回すか（[`route`]）と、Vim に渡すキーの選り分け（[`vim_key`]）は GPUI の画面に触らない関数にして、
//! テストで確かめる。

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::{Context, Focusable as _, Keystroke, KeystrokeEvent, Window};
use zz_core::app::document::Verdict;
use zz_core::key::{Key, KeyInput, Millis, Modifier};
use zz_core::text::TextSource as _;
use zz_core::transform::lists::Lists;
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;
use super::editor::TextChange;
use super::key_input::key_input;
use crate::rope_text::RopeText;

/// 共通のキー（[`key_input`]）のうち、Vim に渡すもの。渡さないキーは `None`（エディタやアプリに任せる）。
///
/// - `PageDown` / `PageUp` は修飾キーなしだけ渡す（Vim の入口が Ctrl-f / Ctrl-b として読む）
/// - Delete・Home・End・F2（表のためのキー）は渡さない
/// - Tab は修飾キーなしと Shift だけ渡す（Shift-Tab は Insert モードのリストの項目の行だけ Vim が受け、ほかは
///   受け取らずにエディタの字下げを戻すのに任せる）
/// - Shift は矢印と Tab にだけ残す（範囲を選ぶ・字下げを戻す）。Shift-Enter などは Shift を落とす
fn vim_key(input: KeyInput) -> Option<KeyInput> {
    match (input.key, input.modifier) {
        (Key::PageDown | Key::PageUp, Modifier::None) => Some(input),
        (Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::F2, _)
        | (Key::Tab, Modifier::Control | Modifier::Platform) => None,
        (Key::Escape | Key::Enter | Key::Backspace, Modifier::Shift) => Some(KeyInput {
            modifier: Modifier::None,
            ..input
        }),
        _ => Some(input),
    }
}

/// 本文にフォーカスがあるときのキーの回し先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyRoute {
    /// 横取りしない（エディタコンポーネントやアプリのショートカットに任せる）
    Pass,
    /// 選択を外す
    Deselect,
    /// Vim を使わないときの Enter・Tab・Shift-Tab。リストの項目の行なら続ける・字下げを変え、でなければエディタに任せる
    List(KeyInput),
    /// 元に戻す / やり直すをエディタコンポーネントに送る
    Undo,
    Redo,
    /// Vim に渡す
    Vim(KeyInput),
}

/// アプリのショートカットの修飾キーか（macOS は Cmd、Linux は Ctrl。Linux では Super でも受ける。`keymap` と同じ）
fn is_primary(modifiers: gpui_kit::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control || modifiers.platform
    }
}

/// エディタコンポーネントに文字として入るキーか（修飾キーなし、または Shift だけで印字できる文字を打つ）。
/// 改行・タブなどの制御文字はエディタコンポーネントのアクションになり、修飾キーとの組み合わせはショートカットに任せる
/// （macOS の Option との組み合わせで打つ記号も、ショートカットのことがあるので含めない）
fn types_text(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    let shortcut = modifiers.control || modifiers.alt || modifiers.platform || modifiers.function;
    !shortcut
        && keystroke
            .key_char
            .as_deref()
            .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

/// キーをどこへ回すかを決める。
///
/// - Vim OFF（`vim` が `None`）: 普通のエディタとして、Esc で選択を外すだけ（エディタコンポーネントは Esc で何もしない）。
///   Enter・Tab・Shift-Tab は、先にリストの項目かを見る
/// - Vim ON: Insert・置換モード以外ではエディタにフォーカスがなく、エディタコンポーネントのショートカットが効かないので、
///   元に戻す / やり直すだけエディタコンポーネントに送る。ほかは Vim のキーに直せるものを Vim に渡す
/// - チャットを始めたタブ（`chat`）: 本文に打つとき（Vim OFF か Insert モード）の Enter は横取りせず、送るキーの
///   割り当て（文脈 `CHAT_CONTEXT`）に任せる。Shift-Enter が、ほかのタブの Enter（改行。リストの項目なら続ける）になる
fn route(
    keystroke: &Keystroke,
    vim: Option<ModeKind>,
    chat: bool,
    has_selection: bool,
    at: Millis,
) -> KeyRoute {
    let modifiers = keystroke.modifiers;
    // Enter か Shift-Enter（ほかの修飾キーとの組み合わせは含めない）
    let enter = keystroke.key == "enter"
        && !(modifiers.control || modifiers.alt || modifiers.platform || modifiers.function);
    if chat && enter && !modifiers.shift && matches!(vim, None | Some(ModeKind::Insert)) {
        return KeyRoute::Pass;
    }
    let Some(mode) = vim else {
        let deselects = keystroke.key == "escape" && !modifiers.modified() && has_selection;
        if deselects {
            return KeyRoute::Deselect;
        }
        if chat && enter {
            return KeyRoute::List(KeyInput::plain(Key::Enter, at));
        }
        return key_input(keystroke, at)
            .filter(|input| {
                matches!(
                    (input.key, input.modifier),
                    (Key::Enter | Key::Tab, Modifier::None) | (Key::Tab, Modifier::Shift)
                )
            })
            .map_or(KeyRoute::Pass, KeyRoute::List);
    };
    // Linux の Ctrl-A はアプリの全選択（Cmd を Ctrl 系に変える環境では Cmd-A）。Vim の数を足すキーにしない
    if cfg!(not(target_os = "macos")) && modifiers.control && keystroke.key == "a" {
        return KeyRoute::Pass;
    }
    // 読み取り専用なら、元に戻す / やり直すは `change_text` が止める
    if is_primary(modifiers) && !mode.types_text() && keystroke.key == "z" {
        return if modifiers.shift {
            KeyRoute::Redo
        } else {
            KeyRoute::Undo
        };
    }
    key_input(keystroke, at)
        .and_then(vim_key)
        .map_or(KeyRoute::Pass, KeyRoute::Vim)
}

impl DocumentView {
    /// キーを処理する。処理した（エディタコンポーネントに渡さない）なら true。
    pub(super) fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shows_table() {
            return self.table_key(event, window, cx);
        }
        let state = self.state.read(cx);
        let on_editor = state.focus_handle(cx).is_focused(window);
        let on_holder = self.focus.holder.is_focused(window);
        log::trace!(
            "key {:?} editor={on_editor} view={on_holder} composing={} keymap={:?}",
            event.keystroke,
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
        let chat = self.chat.sends_on_enter();
        let handled = match route(&event.keystroke, vim, chat, has_selection, self.vim.now()) {
            KeyRoute::Pass => false,
            KeyRoute::Deselect => {
                self.select(cursor..cursor, cx);
                true
            }
            KeyRoute::List(input) => self.list_key(input, window, cx),
            KeyRoute::Undo => {
                self.undo_or_redo(&Undo, window, cx);
                true
            }
            KeyRoute::Redo => {
                self.undo_or_redo(&Redo, window, cx);
                true
            }
            KeyRoute::Vim(input) => {
                self.clear_message();
                self.send(Event::Key(input), window, cx)
            }
        };
        if handled {
            return true;
        }
        // 残りはエディタコンポーネントに届く。読み取り専用なら打った文字は黙って捨てられるので、止めて知らせる
        // （Backspace・改行などのアクションは `with_ignored_edit_notice`、貼り付けなどは `with_edit_actions` が知らせる）
        if types_text(&event.keystroke) && self.refuses_direct_edits(window, cx) {
            self.notify_edit_blocked();
            cx.notify();
            return true;
        }
        false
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
            let state = self.state.read(cx);
            let selection = state.selected_range();
            if !selection.is_empty() {
                return false;
            }
            let text = RopeText(state.text());
            let line = text.line_of(selection.start);
            let start = text.line_start(line);
            let at = selection.start - start;
            // 上の行（近い順）は、字下げの行き先を決める上の項目を探すのに使う
            let above = (0..line).rev().map(|above| text.line(above));
            let edit = lists.key_edit(
                input.key,
                input.modifier,
                &text.line(line),
                at,
                above,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Vim に渡るキー
    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0))
            .and_then(vim_key)
            .map(|input| (input.key, input.modifier))
    }

    /// Ctrl-Shift-文字はアプリのショートカット（Linux の Ctrl-Shift-P のパレットなど）。Ctrl-文字は Vim に渡す
    #[test]
    fn ctrl_shift_letters_are_left_to_app_shortcuts() {
        assert_eq!(input("ctrl-shift-p"), None);
        assert_eq!(input("ctrl-shift-s"), None);
        assert_eq!(input("ctrl-r"), Some((Key::Char('r'), Modifier::Control)));
    }

    #[test]
    fn arrows_pass_shift() {
        assert_eq!(input("left"), Some((Key::Left, Modifier::None)));
        assert_eq!(input("shift-left"), Some((Key::Left, Modifier::Shift)));
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::None)));
    }

    /// Tab は Vim に渡す（Insert モードの `smarttab`）。Shift-Tab も渡す（Vim はリストの項目の行だけ受け取る）。
    /// Ctrl-Tab は渡さない
    #[test]
    fn plain_and_shift_tab_go_to_vim() {
        assert_eq!(input("tab"), Some((Key::Tab, Modifier::None)));
        assert_eq!(input("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(input("ctrl-tab"), None);
    }

    /// `PageDown` / `PageUp` はそのまま渡す（`Ctrl-f` / `Ctrl-b` に読み替えるのは Vim の入口）。修飾キーが付いていれば渡さない
    #[test]
    fn page_keys_go_to_vim_without_modifiers() {
        assert_eq!(input("pagedown"), Some((Key::PageDown, Modifier::None)));
        assert_eq!(input("pageup"), Some((Key::PageUp, Modifier::None)));
        assert_eq!(input("shift-pagedown"), None);
        assert_eq!(input("ctrl-pageup"), None);
    }

    /// 表のためのキーは Vim に渡さない（エディタに任せる）
    #[test]
    fn keys_used_only_by_the_table_are_not_passed() {
        for keys in ["delete", "home", "end", "f2", "shift-home", "ctrl-delete"] {
            assert_eq!(input(keys), None, "{keys}");
        }
    }

    #[test]
    fn keys_bound_to_copy_paste_are_not_passed() {
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
        assert_eq!(input("alt-x"), None);
    }

    /// 本物のキーと同じく、打つ文字（`key_char`）を付けたキー
    fn typed(keys: &'static str) -> Keystroke {
        Keystroke::parse(keys).unwrap().with_simulated_ime()
    }

    #[test]
    fn only_printable_characters_count_as_typing() {
        for keys in ["x", "shift-x", "space", "1", "shift-/"] {
            assert!(types_text(&typed(keys)), "{keys}");
        }
        for keys in [
            "enter",
            "tab",
            "backspace",
            "escape",
            "left",
            "ctrl-x",
            "cmd-v",
            "f5",
        ] {
            assert!(!types_text(&typed(keys)), "{keys}");
        }
        // macOS の Option との組み合わせ（記号が付いても、ショートカットに任せる）
        let mut option = typed("alt-x");
        option.key_char = Some("≈".to_string());
        assert!(!types_text(&option));
    }

    fn routed(keys: &'static str, vim: Option<ModeKind>, has_selection: bool) -> KeyRoute {
        let keystroke = Keystroke::parse(keys).unwrap();
        route(&keystroke, vim, false, has_selection, Millis(0))
    }

    /// チャットを始めたタブで
    fn routed_in_chat(keys: &'static str, vim: Option<ModeKind>) -> KeyRoute {
        let keystroke = Keystroke::parse(keys).unwrap();
        route(&keystroke, vim, true, false, Millis(0))
    }

    /// チャットを始めたタブ: 本文に打つとき（Vim OFF・Insert モード）の Enter は送るキーの割り当てに任せ、Shift-Enter が
    /// 改行（Vim OFF ならリストの項目かを先に見る。Vim は Shift を落とした Enter）。Normal・置換モードは変えない
    #[test]
    fn in_a_chat_enter_is_left_to_sending_and_shift_enter_breaks_the_line() {
        let enter = KeyInput::plain(Key::Enter, Millis(0));
        assert_eq!(routed_in_chat("enter", None), KeyRoute::Pass);
        assert_eq!(routed_in_chat("shift-enter", None), KeyRoute::List(enter));
        let insert = Some(ModeKind::Insert);
        assert_eq!(routed_in_chat("enter", insert), KeyRoute::Pass);
        assert_eq!(routed_in_chat("shift-enter", insert), KeyRoute::Vim(enter));
        for mode in [ModeKind::Normal, ModeKind::Replace, ModeKind::Visual] {
            assert_eq!(
                routed_in_chat("enter", Some(mode)),
                KeyRoute::Vim(enter),
                "{mode:?}"
            );
        }
        // ほかの修飾キーとの組み合わせは、ほかのタブと同じ
        assert_eq!(routed_in_chat("ctrl-enter", None), KeyRoute::Pass);
        assert!(matches!(
            routed_in_chat("ctrl-enter", insert),
            KeyRoute::Vim(_)
        ));
    }

    #[test]
    fn without_vim_only_escape_with_selection_is_taken() {
        assert_eq!(routed("escape", None, true), KeyRoute::Deselect);
        assert_eq!(routed("escape", None, false), KeyRoute::Pass);
        assert_eq!(routed("shift-escape", None, true), KeyRoute::Pass);
        assert_eq!(routed("j", None, true), KeyRoute::Pass);
        assert_eq!(routed("cmd-z", None, false), KeyRoute::Pass);
    }

    /// Vim を使わないとき、Enter・Tab・Shift-Tab は先にリストの項目かを見る（ほかの修飾キーとの組み合わせは見ない）
    #[test]
    fn without_vim_enter_and_tabs_are_offered_to_lists() {
        let list = |key, modifier| {
            KeyRoute::List(KeyInput {
                key,
                modifier,
                at: Millis(0),
            })
        };
        assert_eq!(
            routed("enter", None, false),
            list(Key::Enter, Modifier::None)
        );
        assert_eq!(routed("tab", None, true), list(Key::Tab, Modifier::None));
        assert_eq!(
            routed("shift-tab", None, false),
            list(Key::Tab, Modifier::Shift)
        );
        for keys in [
            "shift-enter",
            "ctrl-enter",
            "cmd-enter",
            "ctrl-tab",
            "alt-tab",
        ] {
            assert_eq!(routed(keys, None, false), KeyRoute::Pass, "{keys}");
        }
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
        // アプリのショートカットの修飾キー（Linux は Ctrl）でも同じ
        let undo = if cfg!(target_os = "macos") {
            "cmd-z"
        } else {
            "ctrl-z"
        };
        let redo = if cfg!(target_os = "macos") {
            "cmd-shift-z"
        } else {
            "ctrl-shift-z"
        };
        assert_eq!(routed(undo, normal, false), KeyRoute::Undo);
        assert_eq!(routed(redo, normal, false), KeyRoute::Redo);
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

    /// Ctrl-A は macOS では Vim（数を足す）、Linux ではアプリの全選択
    #[test]
    fn control_a_goes_to_vim_only_on_macos() {
        let routed = routed("ctrl-a", Some(ModeKind::Normal), false);
        if cfg!(target_os = "macos") {
            assert!(matches!(routed, KeyRoute::Vim(_)));
        } else {
            assert_eq!(routed, KeyRoute::Pass);
        }
    }
}
