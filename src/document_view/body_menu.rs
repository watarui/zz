//! 本文の右クリックメニュー（項目の並べ方は、表のセル・タブと共に `menu_parts` を使う）。
//!
//! 項目の名前と置くまとまりはコマンドの表（[`crate::registry`]）に書き、ここではまとまりの順と区切りだけを決める。

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Window};

use crate::i18n::t;
use crate::menu_parts::{Entry, Look, native, sections};
use crate::registry::{self, BodyMenuGroup, BodyMenuState};

/// 本文を右クリックしたときのメニュー。項目は Action で、フォーカスのあるエディタに届く
/// （ノーマルモードでも、キーを押したときと同じく [`DocumentView`](super::DocumentView) が受けてエディタコンポーネントへ渡す）。
/// 読み取り専用のタブでは、テキストを変える項目を選べなくする
pub(super) fn body_menu(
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
                    .body_menu
                    .as_ref()
                    .filter(|place| place.group == group)?;
                Some(Entry::Item {
                    label: t(place.label),
                    action: command.action.boxed_clone(),
                    look: Look::disabled_if(
                        read_only && place.state == BodyMenuState::DisabledWhenReadOnly,
                    ),
                })
            })
            .collect()
    };
    sections([
        group(BodyMenuGroup::Undo),
        group(BodyMenuGroup::Clipboard),
        group(BodyMenuGroup::Find),
        group(BodyMenuGroup::Palette),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_parts::tests::shown_actions;

    /// コマンドの表で本文のメニューに置くとしたものは、どのタブでもちょうど 1 回出る（まとまりを足したのに
    /// [`entries`] に並べ忘れる・2 回並べると見つかる）
    #[test]
    fn every_command_for_the_body_menu_is_placed_once_between_separators() {
        let mut placed: Vec<&str> = registry::commands()
            .iter()
            .filter(|command| command.body_menu.is_some())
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
                    .body_menu
                    .as_ref()
                    .is_some_and(|place| place.state == BodyMenuState::DisabledWhenReadOnly)
            })
            .map(|command| command.action.name())
            .collect();
        let disabled = |read_only| -> Vec<&'static str> {
            let mut disabled: Vec<&str> = entries(read_only)
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Item {
                        action,
                        look: Look::Disabled,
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
