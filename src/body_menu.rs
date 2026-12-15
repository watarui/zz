//! 本文の右クリックメニューと、行番号の左の帯の変更箇所の印の右クリックメニュー（どちらも文書の画面とテキストの
//! タブが共に使う。項目の並べ方は、表のセル・タブと共に `menu_parts` を使う）。
//!
//! 本文のメニューの項目の名前と置くまとまりはコマンドの表（[`crate::registry`]）に書き、ここではまとまりの順と区切り
//! だけを決める。印のメニューの項目は、押した印の行を値に持つ Action なので、ここで並べる（[`change_mark_entries`]）。

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Window};
use zz_core::app::change_marks::RowHalf;

use crate::actions::{OpenDiffHere, RevertChangeHere};
use crate::menu_parts::{Entry, Look, native, sections};
use crate::registry::{self, BodyMenuGroup, BodyMenuState};

/// 本文を右クリックしたときのメニュー（文書の画面のエディタコンポーネントに付ける）。項目は Action で、フォーカスの
/// あるエディタに届く（ノーマルモードでも、キーを押したときと同じく文書の画面が受けてエディタコンポーネントへ渡す）。
/// 読み取り専用のタブでは、テキストを変える項目を選べなくする
pub(crate) fn body_menu(
    read_only: bool,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    move |menu, _, _| native(menu, entries(read_only))
}

/// 本文のメニューの並び: まとまり（取り消し・クリップボード・検索・パレット）の順に、間に区切りを入れ、
/// まとまりの中はコマンドの表の順
pub(crate) fn entries(read_only: bool) -> Vec<Entry> {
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
                    label: place.label,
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

/// 行番号の左の帯の、変更箇所の印の右クリックメニューの並び: 押した印の差分を開く・押した印の変更を戻す（読み取り
/// 専用のタブでは選べない）。どちらも押した行（0 始まり）と半分を持ち、選んだときに今の帯の印から引き直す
pub(crate) fn change_mark_entries(row: usize, half: RowHalf, read_only: bool) -> Vec<Entry> {
    vec![
        Entry::Item {
            label: "Open Diff Here",
            action: Box::new(OpenDiffHere { row, half }),
            look: Look::Plain,
        },
        Entry::Item {
            label: "Revert This Change",
            action: Box::new(RevertChangeHere { row, half }),
            look: Look::disabled_if(read_only),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_parts::tests::shown_actions;

    /// 印の右クリックのメニューは、差分を開く・戻すの 2 つで、どちらも押した行と半分を持つ。読み取り専用のタブでは
    /// 戻すだけを選べない
    #[test]
    fn the_mark_menu_carries_the_pressed_place() {
        let entries = change_mark_entries(4, RowHalf::Lower, false);
        assert_eq!(
            shown_actions(&entries),
            ["zz::OpenDiffHere", "zz::RevertChangeHere"]
        );
        let opens = |entry: &Entry| match entry {
            Entry::Item { action, .. } => action.as_any().downcast_ref::<OpenDiffHere>().cloned(),
            _ => None,
        };
        let reverts = |entry: &Entry| match entry {
            Entry::Item { action, .. } => {
                action.as_any().downcast_ref::<RevertChangeHere>().cloned()
            }
            _ => None,
        };
        assert_eq!(
            entries.iter().find_map(opens),
            Some(OpenDiffHere {
                row: 4,
                half: RowHalf::Lower
            })
        );
        assert_eq!(
            entries.iter().find_map(reverts),
            Some(RevertChangeHere {
                row: 4,
                half: RowHalf::Lower
            })
        );
        let disabled = |read_only| -> Vec<bool> {
            change_mark_entries(0, RowHalf::Upper, read_only)
                .iter()
                .map(|entry| {
                    matches!(
                        entry,
                        Entry::Item {
                            look: Look::Disabled,
                            ..
                        }
                    )
                })
                .collect()
        };
        assert_eq!(disabled(false), [false, false]);
        assert_eq!(disabled(true), [false, true]);
    }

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
