//! Vim のキーの横取り。
//!
//! エディタコンポーネントより先にキーを受け取り（`intercept_keystrokes`）、[`KeyInput`] に直して Vim の状態機械に渡す
//! （渡したあと、返った依頼を当てるのは `vim_commands`）。
//! キーをどこへ回すか（[`route`]）と、GPUI のキーの読み替え（[`key_input`]）は GPUI の画面に触らない関数にして、
//! テストで確かめる。

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::{Context, Focusable as _, Keystroke, KeystrokeEvent, Window};
use zz_core::key::{Key, KeyInput, Millis, Modifier};
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;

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
        // Shift-Tab（字下げを戻す）と Ctrl-Tab（タブの切り替え）はエディタとアプリに任せる
        "tab" if !modifiers.modified() => Key::Tab,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        // Vim に Ctrl-Shift-文字のコマンドはない。Linux ではアプリのショートカット（Ctrl-Shift-P のパレット・
        // Ctrl-Shift-S の名前を付けて保存など）なので、Shift を落として Ctrl-文字として取らない
        _ if modifier == Modifier::Control && modifiers.shift => return None,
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
/// - Vim OFF（`vim` が `None`）: 普通のエディタとして、Esc で選択を外すだけ（エディタコンポーネントは Esc で何もしない）
/// - Vim ON: Insert・置換モード以外ではエディタにフォーカスがなく、エディタコンポーネントのショートカットが効かないので、
///   元に戻す / やり直すだけエディタコンポーネントに送る。ほかは Vim のキーに直せるものを Vim に渡す
fn route(
    keystroke: &Keystroke,
    vim: Option<ModeKind>,
    has_selection: bool,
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
        let handled = match route(&event.keystroke, vim, has_selection, self.now()) {
            KeyRoute::Pass => false,
            KeyRoute::Deselect => {
                self.select(cursor..cursor, cx);
                true
            }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0)).map(|input| (input.key, input.modifier))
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

    /// Tab は Vim に渡す（Insert モードの `smarttab`）。Shift-Tab と Ctrl-Tab は渡さない
    #[test]
    fn only_a_plain_tab_goes_to_vim() {
        assert_eq!(input("tab"), Some((Key::Tab, Modifier::None)));
        assert_eq!(input("shift-tab"), None);
        assert_eq!(input("ctrl-tab"), None);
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
        route(&keystroke, vim, has_selection, Millis(0))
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
