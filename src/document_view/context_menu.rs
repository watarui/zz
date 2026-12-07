//! 本文の右クリックメニュー（項目の並べ方の部品は `menu_parts`）。
//!
//! 項目の名前と置くまとまりはコマンドの表（[`crate::registry`]）に書き、ここではまとまりの順と区切りだけを決める。

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Window};

use super::menu_parts::{Entry, native, sections};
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
mod tests {
    use super::*;
    use crate::document_view::menu_parts::tests::shown_actions;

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
