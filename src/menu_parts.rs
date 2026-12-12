//! 右クリックメニュー（本文・表のセル・変更箇所のマーク・タブ）の項目の並べ方（タブの画面とウインドウが共に使う）。

use gpui_kit::Action;
use gpui_kit::component::native_menu::NativeMenu;

/// 右クリックメニューの項目。メニュー（`NativeMenu`）は中を読めないので、並びをデータにしてテストで確かめる
pub(crate) enum Entry {
    Item {
        label: &'static str,
        action: Box<dyn Action>,
        look: Look,
    },
    /// 入れ子のメニュー
    Submenu {
        label: &'static str,
        entries: Vec<Entry>,
    },
    Separator,
}

/// 項目の見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    Plain,
    /// チェックマークを付ける
    Checked,
    /// 選べない
    Disabled,
}

impl Look {
    /// `disabled` なら選べない、でなければふつうの項目
    pub(crate) const fn disabled_if(disabled: bool) -> Self {
        if disabled {
            Self::Disabled
        } else {
            Self::Plain
        }
    }
}

/// 項目を `menu` に並べる
pub(crate) fn native(menu: NativeMenu, entries: Vec<Entry>) -> NativeMenu {
    entries.into_iter().fold(menu, |menu, entry| match entry {
        Entry::Item {
            label,
            action,
            look,
        } => match look {
            Look::Plain => menu.menu(label, action),
            Look::Checked => menu.menu_with_check(label, true, action),
            Look::Disabled => menu.menu_with_disabled(label, true, action),
        },
        Entry::Submenu { label, entries } => {
            menu.submenu(label, native(NativeMenu::new(), entries))
        }
        Entry::Separator => menu.separator(),
    })
}

/// まとまりを、間に区切りを入れて並べる（空のまとまりは区切りごと除く）
pub(crate) fn sections<const N: usize>(sections: [Vec<Entry>; N]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for section in sections.into_iter().filter(|section| !section.is_empty()) {
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend(section);
    }
    entries
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// 並びの項目の Action の名前（名前の順。入れ子のメニューの中は見ない）。区切りが項目の間だけ（先頭・末尾に
    /// 出ず、続けて出ない。空のまとまりは区切りごと除く）で、同じ名前の項目が 2 つないことも確かめる
    pub(crate) fn shown_actions(entries: &[Entry]) -> Vec<&'static str> {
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
}
