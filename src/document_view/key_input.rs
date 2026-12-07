//! GPUI のキーを zz-core のキー（[`KeyInput`]）に直す。
//!
//! テキストの Vim と表は、ここで直したものを受け取る。それぞれが使わないキーは、渡す側が除く
//! （Vim は `vim_input` の `vim_key`、表は `table/input.rs` の `table_key`）。

use gpui_kit::Keystroke;
use zz_core::key::{Key, KeyInput, Millis, Modifier};

/// GPUI のキーを zz-core のキーに直す。直さないキー（Alt 付き・ファンクションキー・アプリのショートカットに
/// 割り当てたキー）は `None`。
///
/// 修飾キーは 1 つだけ付ける（Cmd・Ctrl・Shift の順）。Shift は文字でないキーにだけ付け、文字のキーは
/// Shift を反映した文字にする。
pub(super) fn key_input(keystroke: &Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.alt || modifiers.function {
        return None;
    }
    let key = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        // Ctrl-Tab / Ctrl-Shift-Tab はタブの切り替えに割り当てている
        "tab" if modifiers.control => return None,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        // Shift-Delete はカットに割り当てている
        "delete" if modifiers.shift => return None,
        "delete" => Key::Delete,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "f2" => Key::F2,
        // Ctrl-6 は Ctrl-^（Vim と同じ。US 配列の Ctrl-Shift-6 と、JIS 配列の ^ のキーも）
        "6" | "^" if modifiers.control && !modifiers.platform => Key::Char('^'),
        // Vim にも表にも Ctrl-Shift-文字のキーはない。Linux ではアプリのショートカット（Ctrl-Shift-P のパレット・
        // Ctrl-Shift-F の絞り込みなど）なので、Shift を落として Ctrl-文字として取らない（Cmd も押していれば
        // Cmd のキーとして直す）
        _ if modifiers.control && modifiers.shift && !modifiers.platform => return None,
        key => {
            // Ctrl・Cmd 付きは修飾なしの文字（Ctrl-r なら r）、それ以外は Shift を反映した文字
            let text = if modifiers.control || modifiers.platform {
                key
            } else {
                keystroke.key_char.as_deref()?
            };
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Key::Char(ch),
                _ => return None,
            }
        }
    };
    let modifier = if modifiers.platform {
        Modifier::Platform
    } else if modifiers.control {
        Modifier::Control
    } else if modifiers.shift && !matches!(key, Key::Char(_)) {
        Modifier::Shift
    } else {
        Modifier::None
    };
    Some(KeyInput { key, modifier, at })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0)).map(|input| (input.key, input.modifier))
    }

    /// 修飾キーは 1 つだけ。Cmd が付いていれば Cmd（Shift と Ctrl は落とす）
    #[test]
    fn platform_wins_over_other_modifiers() {
        assert_eq!(input("cmd-c"), Some((Key::Char('c'), Modifier::Platform)));
        assert_eq!(
            input("cmd-shift-z"),
            Some((Key::Char('z'), Modifier::Platform))
        );
        assert_eq!(
            input("cmd-ctrl-shift-x"),
            Some((Key::Char('x'), Modifier::Platform))
        );
        assert_eq!(input("cmd-left"), Some((Key::Left, Modifier::Platform)));
        assert_eq!(
            input("ctrl-shift-left"),
            Some((Key::Left, Modifier::Control))
        );
    }

    /// Shift は文字でないキーにだけ付く
    #[test]
    fn shift_is_kept_only_on_non_character_keys() {
        assert_eq!(input("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::Shift)));
        assert_eq!(input("shift-home"), Some((Key::Home, Modifier::Shift)));
        let mut shift_x = Keystroke::parse("shift-x").unwrap();
        shift_x.key_char = Some("X".to_string());
        let typed = key_input(&shift_x, Millis(0)).map(|input| (input.key, input.modifier));
        assert_eq!(typed, Some((Key::Char('X'), Modifier::None)));
    }

    /// Ctrl-6 は Ctrl-^（Shift を押していても、^ のキーでも）。Cmd-6 はタブを選ぶショートカットのまま
    #[test]
    fn ctrl_6_is_ctrl_caret() {
        let caret = Some((Key::Char('^'), Modifier::Control));
        assert_eq!(input("ctrl-6"), caret);
        assert_eq!(input("ctrl-shift-6"), caret);
        assert_eq!(input("ctrl-^"), caret);
        assert_eq!(input("cmd-6"), Some((Key::Char('6'), Modifier::Platform)));
    }

    /// 表のためのキー（Delete・Home・End・PageUp・PageDown・F2）もそのまま直す（Vim に渡すかは `vim_key` が決める）
    #[test]
    fn keys_used_only_by_the_table_are_kept() {
        assert_eq!(input("delete"), Some((Key::Delete, Modifier::None)));
        assert_eq!(input("end"), Some((Key::End, Modifier::None)));
        assert_eq!(input("pageup"), Some((Key::PageUp, Modifier::None)));
        assert_eq!(
            input("ctrl-pagedown"),
            Some((Key::PageDown, Modifier::Control))
        );
        assert_eq!(input("f2"), Some((Key::F2, Modifier::None)));
        assert_eq!(input("f5"), None);
    }

    /// アプリのショートカットに割り当てたキーは直さない
    #[test]
    fn keys_bound_to_app_shortcuts_are_not_converted() {
        assert_eq!(input("ctrl-tab"), None);
        assert_eq!(input("ctrl-shift-tab"), None);
        assert_eq!(input("shift-delete"), None);
        assert_eq!(input("ctrl-shift-p"), None);
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("alt-x"), None);
    }
}
