//! 本文の右クリックメニューと、右クリックメニュー（本文・表のセル）の項目の並べ方。
//!
//! 項目の名前と置くまとまりはコマンドの表（[`crate::registry`]）に書き、ここではまとまりの順と区切りだけを決める。

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, App, Window};

use crate::i18n::t;
use crate::registry::{self, EditorMenuGroup, EditorMenuState};

/// 本文を右クリックしたときのメニュー。項目は Action で、フォーカスのあるエディタに届く
/// （ノーマルモードでも、キーを押したときと同じく [`DocumentView`](super::DocumentView) が受けてエディタコンポーネントへ渡す）。
/// 読み取り専用のタブでは、テキストを変える項目を選べなくする
pub(super) fn context_menu(
    read_only: bool,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    move |menu, _, _| native(menu, entries(read_only))
}

/// 右クリックメニューの項目。メニュー（`NativeMenu`）は中を読めないので、並びをデータにしてテストで確かめる
pub(super) enum Entry {
    Item {
        label: &'static str,
        action: Box<dyn Action>,
        disabled: bool,
    },
    /// 入れ子のメニュー
    Submenu {
        label: &'static str,
        entries: Vec<Entry>,
    },
    Separator,
}

/// 項目を `menu` に並べる
pub(super) fn native(menu: NativeMenu, entries: Vec<Entry>) -> NativeMenu {
    entries.into_iter().fold(menu, |menu, entry| match entry {
        Entry::Item {
            label,
            action,
            disabled,
        } => menu.menu_with_disabled(label, disabled, action),
        Entry::Submenu { label, entries } => {
            menu.submenu(label, native(NativeMenu::new(), entries))
        }
        Entry::Separator => menu.separator(),
    })
}

/// まとまりを、間に区切りを入れて並べる（空のまとまりは区切りごと除く）
pub(super) fn sections<const N: usize>(sections: [Vec<Entry>; N]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for section in sections.into_iter().filter(|section| !section.is_empty()) {
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend(section);
    }
    entries
}

/// 本文のメニューの並び: まとまり（取り消し・クリップボード・検索・パレット）の順に、間に区切りを入れ、
/// まとまりの中はコマンドの表の順
pub(super) fn entries(read_only: bool) -> Vec<Entry> {
    let commands = registry::commands();
    let group = |group| -> Vec<Entry> {
        commands
            .iter()
            .filter_map(|command| {
                let place = command
                    .editor_menu
                    .as_ref()
                    .filter(|place| place.group == group)?;
                Some(Entry::Item {
                    label: t(place.label),
                    action: command.action.boxed_clone(),
                    disabled: read_only && place.state == EditorMenuState::DisabledWhenReadOnly,
                })
            })
            .collect()
    };
    sections([
        group(EditorMenuGroup::Undo),
        group(EditorMenuGroup::Clipboard),
        group(EditorMenuGroup::Find),
        group(EditorMenuGroup::Palette),
    ])
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// 並びの項目の Action の名前（名前の順。入れ子のメニューの中は見ない）。区切りが項目の間だけ（先頭・末尾に
    /// 出ず、続けて出ない。空のまとまりは区切りごと除く）で、同じ名前の項目が 2 つないことも確かめる
    pub(in crate::document_view) fn shown_actions(entries: &[Entry]) -> Vec<&'static str> {
        let separators: Vec<bool> = entries
            .iter()
            .map(|entry| matches!(entry, Entry::Separator))
            .collect();
        assert!(
            separators.first() != Some(&true)
                && separators.last() != Some(&true)
                && !separators.windows(2).any(|pair| pair[0] && pair[1]),
            "{separators:?}"
        );
        let mut labels = BTreeSet::new();
        let mut shown = Vec::new();
        for entry in entries {
            match entry {
                Entry::Item { label, action, .. } => {
                    assert!(labels.insert(*label), "{label} が 2 つある");
                    shown.push(action.name());
                }
                Entry::Submenu { label, .. } => {
                    assert!(labels.insert(*label), "{label} が 2 つある");
                }
                Entry::Separator => {}
            }
        }
        shown.sort_unstable();
        shown
    }

    /// コマンドの表で本文のメニューに置くとしたものは、どのタブでもちょうど 1 回出る（まとまりを足したのに
    /// [`entries`] に並べ忘れる・2 回並べると見つかる）
    #[test]
    fn every_command_for_the_editor_menu_is_placed_once_between_separators() {
        let mut placed: Vec<&str> = registry::commands()
            .iter()
            .filter(|command| command.editor_menu.is_some())
            .map(|command| command.action.name())
            .collect();
        placed.sort_unstable();
        for read_only in [false, true] {
            assert_eq!(shown_actions(&entries(read_only)), placed, "{read_only}");
        }
    }

    /// 読み取り専用のタブで選べないのは、表で「読み取り専用のタブでは選べない」とした項目だけ。
    /// ほかのタブではどれも選べる
    #[test]
    fn only_items_marked_in_the_table_are_disabled_in_a_read_only_tab() {
        let marked: Vec<&str> = registry::commands()
            .iter()
            .filter(|command| {
                command
                    .editor_menu
                    .as_ref()
                    .is_some_and(|place| place.state == EditorMenuState::DisabledWhenReadOnly)
            })
            .map(|command| command.action.name())
            .collect();
        let disabled = |read_only| -> Vec<&'static str> {
            let mut disabled: Vec<&str> = entries(read_only)
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Item {
                        action,
                        disabled: true,
                        ..
                    } => Some(action.name()),
                    _ => None,
                })
                .collect();
            disabled.sort_unstable();
            disabled
        };
        let mut marked = marked;
        marked.sort_unstable();
        assert_eq!(disabled(false), Vec::<&str>::new());
        assert_eq!(disabled(true), marked);
    }
}
