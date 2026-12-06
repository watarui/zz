//! できあがる割り当ての一覧を、OS ごとに期待値で固定する。
//!
//! GPUI に渡す割り当ては順に意味がある（同じキーで文脈の深さが同じなら、あとのものが効く。パレットと
//! macOS のメニューバーに出すキーも、Action の割り当ての順で決まる）。動きを決めるのは次の 2 つなので、
//! この 2 つを読める行にして比べる。どちらも変わらなければ、表の書き方や並べ方を変えても動きは同じ。
//! - Action ごとの、割り当てた順のキーと文脈（[`by_action`]）
//! - 同じキーを、文脈が重なりうる別々の Action に割り当てたものの順（[`shared_keys`]）
//!
//! キーを変えたら、ここの期待値も直す（失敗したときの差分が、変えたことの一覧になる）。

use std::collections::BTreeMap;

use gpui_kit::{App, KeyBinding, OperatingSystem, TestAppContext};

use super::*;

/// 表から作る、その OS の割り当て（割り当てる順）
fn bindings(os: Os, cx: &App) -> Vec<KeyBinding> {
    let (bindings, problems) = key_bindings(&registry::commands(), os, cx);
    assert_eq!(problems, Vec::<String>::new(), "{os:?}");
    bindings
}

fn written_for(os: Os) -> OperatingSystem {
    match os {
        Os::MacOs => OperatingSystem::Mac,
        Os::Linux => OperatingSystem::Linux,
    }
}

/// 割り当て 1 つのキー（その OS の書き方）
fn keys_of(binding: &KeyBinding, os: Os) -> String {
    let keys: Vec<String> = binding
        .keystrokes()
        .iter()
        .map(|keystroke| keystroke.unparse(written_for(os)))
        .collect();
    keys.join(" ")
}

/// 割り当て 1 つの文脈（文脈なしは `None`）
fn context_of(binding: &KeyBinding) -> Option<String> {
    binding.predicate().map(|predicate| predicate.to_string())
}

/// `キー` か `キー (文脈)`
fn key_in_context(binding: &KeyBinding, os: Os) -> String {
    let keys = keys_of(binding, os);
    match context_of(binding) {
        Some(context) => format!("{keys} ({context})"),
        None => keys,
    }
}

/// `Action (文脈)`
fn action_in_context(binding: &KeyBinding) -> String {
    let action = binding.action().name();
    match context_of(binding) {
        Some(context) => format!("{action} ({context})"),
        None => action.to_string(),
    }
}

/// Action ごとの、割り当てた順のキーと文脈（Action の名前の順）
fn by_action(bindings: &[KeyBinding], os: Os) -> Vec<String> {
    let mut actions: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for binding in bindings {
        actions
            .entry(binding.action().name())
            .or_default()
            .push(key_in_context(binding, os));
    }
    actions
        .into_iter()
        .map(|(action, keys)| format!("{action}: {}", keys.join(", ")))
        .collect()
}

/// 2 つの文脈が、同じところで効きうるか。文脈なしはどこでも効く。`A > Input` は `Input` の中で効く
fn overlaps(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, _) | (_, None) => true,
        (Some(a), Some(b)) => {
            a == b || a.ends_with(&format!(" > {b}")) || b.ends_with(&format!(" > {a}"))
        }
    }
}

/// 同じキーを、文脈が重なりうる別々の Action に割り当てたもの（キーの順。キーごとに割り当てた順）
fn shared_keys(bindings: &[KeyBinding], os: Os) -> Vec<String> {
    let mut keys: BTreeMap<String, Vec<&KeyBinding>> = BTreeMap::new();
    for binding in bindings {
        keys.entry(keys_of(binding, os)).or_default().push(binding);
    }
    keys.into_iter()
        .filter(|(_, bound)| {
            bound.iter().enumerate().any(|(index, a)| {
                bound[index + 1..].iter().any(|b| {
                    a.action().name() != b.action().name()
                        && overlaps(context_of(a).as_deref(), context_of(b).as_deref())
                })
            })
        })
        .map(|(key, bound)| {
            let actions: Vec<String> = bound.iter().map(|b| action_in_context(b)).collect();
            format!("{key}: {}", actions.join(", "))
        })
        .collect()
}

#[gpui_kit::test]
fn bindings_by_action_on_macos(cx: &mut TestAppContext) {
    let shown = cx.update(|cx| by_action(&bindings(Os::MacOs, cx), Os::MacOs));
    assert_eq!(
        shown,
        [
            "input::Backspace: ctrl-h (Input)",
            "input::Copy: cmd-c, ctrl-insert, ctrl-insert (Input), cmd-c (CsvTable)",
            "input::Cut: cmd-x, shift-delete, shift-delete (Input), cmd-x (CsvTable)",
            "input::Delete: ctrl-d (Input)",
            "input::DeleteToEndOfLine: ctrl-k (Input)",
            "input::MoveDown: ctrl-n (Input)",
            "input::MoveLeft: ctrl-b (Input)",
            "input::MoveRight: ctrl-f (Input)",
            "input::MoveUp: ctrl-p (Input)",
            "input::Paste: cmd-v, shift-insert, shift-insert (Input), cmd-v (CsvTable)",
            "input::Redo: cmd-shift-z (CsvTable)",
            "input::SelectAll: cmd-a (CsvTable)",
            "input::Undo: cmd-z (CsvTable)",
            "ui::SelectDown: ctrl-n (Command), ctrl-n (Command > Input), ctrl-n (List), ctrl-n (List > Input), ctrl-n (PopupMenu)",
            "ui::SelectUp: ctrl-p (Command), ctrl-p (Command > Input), ctrl-p (List), ctrl-p (List > Input), ctrl-p (PopupMenu)",
            "zz::CancelCommandLine: escape (VimCommandLine), ctrl-[ (VimCommandLine)",
            "zz::CloseTab: cmd-w",
            "zz::FindNext: cmd-g, cmd-g (Input)",
            "zz::FindPrevious: cmd-shift-g, cmd-shift-g (Input)",
            "zz::FocusNextFindField: tab (FindBar > Input)",
            "zz::FocusPreviousFindField: shift-tab (FindBar > Input)",
            "zz::HideAi: escape (AiBar)",
            "zz::HideFilter: escape (CsvFilter)",
            "zz::HideFind: escape (FindBar)",
            "zz::HideSort: escape (CsvSort)",
            "zz::NewTab: cmd-t",
            "zz::NextTab: cmd-shift-], ctrl-tab",
            "zz::OpenFile: cmd-o",
            "zz::OpenSettings: cmd-,",
            "zz::PreviousTab: cmd-shift-[, ctrl-shift-tab",
            "zz::Quit: cmd-q",
            "zz::ReopenClosedTab: cmd-shift-t",
            "zz::RevealInFileManager: alt-cmd-r",
            "zz::Save: cmd-s",
            "zz::SaveAs: cmd-shift-s",
            "zz::SelectLastTab: cmd-9",
            "zz::SelectNextOccurrence: cmd-d, cmd-d (Input)",
            "zz::SelectTab1: cmd-1",
            "zz::SelectTab2: cmd-2",
            "zz::SelectTab3: cmd-3",
            "zz::SelectTab4: cmd-4",
            "zz::SelectTab5: cmd-5",
            "zz::SelectTab6: cmd-6",
            "zz::SelectTab7: cmd-7",
            "zz::SelectTab8: cmd-8",
            "zz::ShowAi: cmd-k, cmd-k (Input)",
            "zz::ShowFilter: cmd-shift-f, cmd-shift-f (Input)",
            "zz::ShowFind: cmd-f, cmd-f (Input)",
            "zz::ShowReplace: alt-cmd-f, alt-cmd-f (Input)",
            "zz::ToggleFileFinder: cmd-p",
            "zz::ToggleInvisibles: ctrl-cmd-i",
            "zz::ToggleLineNumbers: ctrl-cmd-l",
            "zz::TogglePalette: cmd-shift-p",
            "zz::TogglePin: alt-cmd-p",
            "zz::ToggleTable: ctrl-cmd-t",
            "zz::ToggleVim: ctrl-cmd-v",
            "zz::ToggleWrap: ctrl-cmd-w",
            "zz::UseSelectionForFind: cmd-e, cmd-e (Input)",
        ]
    );
}

#[gpui_kit::test]
fn bindings_by_action_on_linux(cx: &mut TestAppContext) {
    let shown = cx.update(|cx| by_action(&bindings(Os::Linux, cx), Os::Linux));
    assert_eq!(
        shown,
        [
            "input::Copy: ctrl-insert, ctrl-insert (Input), ctrl-c (CsvTable)",
            "input::Cut: shift-delete, shift-delete (Input), ctrl-x (CsvTable)",
            "input::Paste: shift-insert, shift-insert (Input), ctrl-v (CsvTable)",
            "input::Redo: ctrl-shift-z (CsvTable)",
            "input::SelectAll: ctrl-a (CsvTable)",
            "input::Undo: ctrl-z (CsvTable)",
            "ui::SelectDown: ctrl-n (Command), ctrl-n (Command > Input), ctrl-n (List), ctrl-n (List > Input), ctrl-n (PopupMenu)",
            "ui::SelectUp: ctrl-p (Command), ctrl-p (Command > Input), ctrl-p (List), ctrl-p (List > Input), ctrl-p (PopupMenu)",
            "zz::CancelCommandLine: escape (VimCommandLine), ctrl-[ (VimCommandLine)",
            "zz::CloseTab: super-w, ctrl-w",
            "zz::FindNext: super-g, ctrl-g, super-g (Input), ctrl-g (Input)",
            "zz::FindPrevious: super-shift-g, ctrl-shift-g, super-shift-g (Input), ctrl-shift-g (Input)",
            "zz::FocusNextFindField: tab (FindBar > Input)",
            "zz::FocusPreviousFindField: shift-tab (FindBar > Input)",
            "zz::HideAi: escape (AiBar)",
            "zz::HideFilter: escape (CsvFilter)",
            "zz::HideFind: escape (FindBar)",
            "zz::HideSort: escape (CsvSort)",
            "zz::NewTab: super-t, ctrl-t",
            "zz::NextTab: super-shift-], ctrl-shift-], ctrl-tab",
            "zz::OpenFile: super-o, ctrl-o",
            "zz::OpenSettings: super-,, ctrl-,",
            "zz::PreviousTab: super-shift-[, ctrl-shift-[, ctrl-shift-tab",
            "zz::Quit: super-q, ctrl-q",
            "zz::ReopenClosedTab: super-shift-t, ctrl-shift-t",
            "zz::RevealInFileManager: alt-super-r, ctrl-alt-r",
            "zz::Save: super-s, ctrl-s",
            "zz::SaveAs: super-shift-s, ctrl-shift-s",
            "zz::SelectLastTab: super-9, ctrl-9",
            "zz::SelectNextOccurrence: super-d, ctrl-d, super-d (Input), ctrl-d (Input)",
            "zz::SelectTab1: super-1, ctrl-1",
            "zz::SelectTab2: super-2, ctrl-2",
            "zz::SelectTab3: super-3, ctrl-3",
            "zz::SelectTab4: super-4, ctrl-4",
            "zz::SelectTab5: super-5, ctrl-5",
            "zz::SelectTab6: super-6, ctrl-6",
            "zz::SelectTab7: super-7, ctrl-7",
            "zz::SelectTab8: super-8, ctrl-8",
            "zz::ShowAi: super-k, ctrl-k, super-k (Input), ctrl-k (Input)",
            "zz::ShowFilter: super-shift-f, ctrl-shift-f, super-shift-f (Input), ctrl-shift-f (Input)",
            "zz::ShowFind: super-f, ctrl-f, super-f (Input), ctrl-f (Input)",
            "zz::ShowReplace: ctrl-h, ctrl-h (Input)",
            "zz::ToggleFileFinder: super-p, ctrl-p",
            "zz::ToggleInvisibles: ctrl-alt-i",
            "zz::ToggleLineNumbers: ctrl-alt-l",
            "zz::TogglePalette: super-shift-p, ctrl-shift-p",
            "zz::TogglePin: alt-super-p, ctrl-alt-p",
            "zz::ToggleTable: ctrl-alt-t",
            "zz::ToggleVim: ctrl-alt-v",
            "zz::ToggleWrap: ctrl-alt-w",
            "zz::UseSelectionForFind: super-e, ctrl-e, super-e (Input), ctrl-e (Input)",
        ]
    );
}

/// macOS で文脈の重なる同じキーは、一覧の上下（一覧の中の入力欄）と Emacs 風のキー（入力欄）だけ。
/// 一覧の中の入力欄では深さが同じなので、あとに割り当てた入力欄のほうが効く
#[gpui_kit::test]
fn keys_shared_by_overlapping_contexts_on_macos(cx: &mut TestAppContext) {
    let shown = cx.update(|cx| shared_keys(&bindings(Os::MacOs, cx), Os::MacOs));
    assert_eq!(
        shown,
        [
            "ctrl-n: ui::SelectDown (Command), ui::SelectDown (Command > Input), ui::SelectDown (List), ui::SelectDown (List > Input), ui::SelectDown (PopupMenu), input::MoveDown (Input)",
            "ctrl-p: ui::SelectUp (Command), ui::SelectUp (Command > Input), ui::SelectUp (List), ui::SelectUp (List > Input), ui::SelectUp (PopupMenu), input::MoveUp (Input)",
        ]
    );
}

/// Linux の Ctrl-P はファイルの検索（文脈なし）と一覧の上（一覧の中）。文脈なしは一番深い文脈と同じ深さに
/// 数えるので、一覧の中ではあとに割り当てた一覧の上のほうが効く
#[gpui_kit::test]
fn keys_shared_by_overlapping_contexts_on_linux(cx: &mut TestAppContext) {
    let shown = cx.update(|cx| shared_keys(&bindings(Os::Linux, cx), Os::Linux));
    assert_eq!(
        shown,
        [
            "ctrl-p: zz::ToggleFileFinder, ui::SelectUp (Command), ui::SelectUp (Command > Input), ui::SelectUp (List), ui::SelectUp (List > Input), ui::SelectUp (PopupMenu)",
        ]
    );
}

/// 同じ文脈の同じキーに、別々の Action を割り当てない（あとのものだけが効き、先のものは死ぬ）
#[gpui_kit::test]
fn no_key_is_bound_to_two_actions_in_the_same_context(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for os in [Os::MacOs, Os::Linux] {
            let mut seen: BTreeMap<(String, Option<String>), &str> = BTreeMap::new();
            let mut conflicts = Vec::new();
            let bindings = bindings(os, cx);
            for binding in &bindings {
                let action = binding.action().name();
                let slot = (keys_of(binding, os), context_of(binding));
                if let Some(previous) = seen.insert(slot.clone(), action)
                    && previous != action
                {
                    conflicts.push(format!("{slot:?}: {previous} / {action}"));
                }
            }
            assert_eq!(conflicts, Vec::<String>::new(), "{os:?}");
        }
    });
}

#[test]
fn contexts_overlap_when_one_is_global_or_nested_in_the_other() {
    assert!(overlaps(None, Some("Input")));
    assert!(overlaps(Some("Input"), Some("Input")));
    assert!(overlaps(Some("Command > Input"), Some("Input")));
    assert!(overlaps(Some("Input"), Some("FindBar > Input")));
    assert!(!overlaps(Some("FindBar"), Some("AiBar")));
    assert!(!overlaps(Some("Command"), Some("Input")));
}
