//! キーの割り当て: コマンドの表（[`crate::registry`]）の既定のキーを、GPUI に渡す割り当てにする。
//!
//! 表のキーは OS に依らない書き方（[`Keys`]）なので、ここでその OS のキーにして（[`keystrokes`]）、
//! GPUI の `KeyBinding` にする（[`key_bindings`]）。
//!
//! 割り当てる順は、表の行の順・行の中で書いた順・キーごとに文脈の順。GPUI は同じキーならあとに割り当てたものを
//! 優先し、パレットのキーの欄にもあとのものを出す。macOS のメニューバーは逆に、アクションの割り当てのうち
//! 文脈なしの先のものを項目の横に出す。どちらも順に意味がある。
//!
//! テストは、できあがる割り当ての全部の一覧を持たない。見張るのは、表の不変条件（書き間違いがない・同じ文脈の
//! 同じキーを 2 つの Action に割り当てない・文脈の重なる同じキーは決めたものだけ）と、OS ごとのキーの作り方と、
//! 指が覚えている少数のキー。表に行を足すだけなら、テストを直さなくてよい。
//!
//! Vim のキーは Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）。
//! 表に書くのは、Vim を使っていてもいなくても効くアプリのショートカット。

use std::rc::Rc;

use gpui_kit::{App, KeyBinding, KeyBindingContextPredicate};
use zz_core::app::key_ledger::{Shortcut, ShortcutKey};

use crate::registry::{self, Basis, Command, Keys};

/// キーの割り当てを決める OS
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Os {
    MacOs,
    Linux,
}

impl Os {
    /// 動いている OS（Windows は対象外なので、macOS でなければ Linux として割り当てる）
    const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::MacOs
    } else {
        Self::Linux
    };
}

/// 書き方を、その OS で受けるキーの並びにする（空ならその OS では割り当てない）。
/// 並びの後ろのものほど優先され、パレットのキーの欄にも出る
fn keystrokes(keys: Keys, os: Os) -> Vec<String> {
    let primary = |key: &str| match os {
        Os::MacOs => format!("cmd-{key}"),
        Os::Linux => format!("ctrl-{key}"),
    };
    match (keys, os) {
        (Keys::Exact(key), _) | (Keys::MacOs(key), Os::MacOs) => vec![key.to_string()],
        (Keys::Primary(key), _) | (Keys::PrimaryOrSuper(key), Os::MacOs) => vec![primary(key)],
        // Super を先にする（あとのものが表示に使われるので、パレットには Ctrl を出す）
        (Keys::PrimaryOrSuper(key), Os::Linux) => vec![format!("super-{key}"), primary(key)],
        (Keys::Toggle(key), Os::MacOs) => vec![format!("ctrl-cmd-{key}")],
        (Keys::Toggle(key), Os::Linux) => vec![format!("ctrl-alt-{key}")],
        (Keys::PerOs { macos, .. }, Os::MacOs) => vec![macos.to_string()],
        (Keys::PerOs { linux, .. }, Os::Linux) => vec![linux.to_string()],
        (Keys::MacOs(_), Os::Linux) => Vec::new(),
    }
}

/// 表の既定のキーを、その OS で GPUI に渡す割り当て（表の順）にする。読めなかったもの（キーや文脈の書き間違い）は
/// 割り当てずに、理由を返す
fn key_bindings(commands: &[Command], os: Os, cx: &App) -> (Vec<KeyBinding>, Vec<String>) {
    let mut bindings = Vec::new();
    let mut problems = Vec::new();
    for command in commands {
        let id = command.id.as_str();
        for binding in &command.keys {
            for &context in binding.contexts {
                let predicate = match context.map(KeyBindingContextPredicate::parse).transpose() {
                    Ok(predicate) => predicate.map(Rc::new),
                    Err(error) => {
                        problems.push(format!("{id}: context {context:?}: {error}"));
                        continue;
                    }
                };
                for keystroke in keystrokes(binding.keys, os) {
                    match KeyBinding::load(
                        &keystroke,
                        command.action.boxed_clone(),
                        predicate.clone(),
                        false,
                        None,
                        cx,
                    ) {
                        Ok(binding) => bindings.push(binding),
                        Err(error) => {
                            problems.push(format!("{id}: {keystroke:?}: {error}"));
                        }
                    }
                }
            }
        }
    }
    (bindings, problems)
}

/// キーの台帳に出す、アプリのショートカットの一覧（表の行の順。キーのないコマンドも）。どの OS で動かしても、
/// macOS と Linux の両方のキーを出す
pub fn shortcuts() -> Vec<Shortcut> {
    registry::commands()
        .iter()
        .map(|command| Shortcut {
            id: command.id,
            label: command
                .palette
                .as_ref()
                .map(|item| item.label)
                .or_else(|| command.menu.as_ref().map(|place| place.label))
                .or_else(|| command.tab_menu.as_ref().map(|place| place.label))
                .or(command.about),
            keys: command
                .keys
                .iter()
                .map(|binding| ShortcutKey {
                    macos: keystrokes(binding.keys, Os::MacOs),
                    linux: keystrokes(binding.keys, Os::Linux),
                    scope: registry::scope_name(binding.contexts),
                    reason: match binding.basis {
                        Basis::Common => None,
                        Basis::Chosen(reason) => Some(reason),
                    },
                })
                .collect(),
        })
        .collect()
}

/// アプリのショートカットをすべて割り当てる（起動のはじめに 1 度。画面を出さないテストでも呼ぶ）
pub fn bind(cx: &mut App) {
    let (bindings, problems) = key_bindings(&registry::commands(), Os::CURRENT, cx);
    for problem in problems {
        log::error!("cannot bind a key: {problem}");
    }
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use gpui_kit::{Action, OperatingSystem, TestAppContext};
    use zz_core::command::CommandId;

    use super::*;

    // MARK: 書き方をその OS のキーにする（表の中身ではなく、作り方）

    #[test]
    fn primary_is_cmd_on_macos_and_ctrl_on_linux() {
        assert_eq!(keystrokes(Keys::Primary("c"), Os::MacOs), ["cmd-c"]);
        assert_eq!(keystrokes(Keys::Primary("c"), Os::Linux), ["ctrl-c"]);
    }

    #[test]
    fn linux_also_takes_super_and_shows_ctrl() {
        assert_eq!(keystrokes(Keys::PrimaryOrSuper("s"), Os::MacOs), ["cmd-s"]);
        assert_eq!(
            keystrokes(Keys::PrimaryOrSuper("shift-s"), Os::Linux),
            ["super-shift-s", "ctrl-shift-s"],
            "あとのもの（Ctrl）がパレットに出る"
        );
    }

    #[test]
    fn toggles_use_ctrl_cmd_on_macos_and_ctrl_alt_on_linux() {
        assert_eq!(keystrokes(Keys::Toggle("v"), Os::MacOs), ["ctrl-cmd-v"]);
        assert_eq!(keystrokes(Keys::Toggle("v"), Os::Linux), ["ctrl-alt-v"]);
    }

    #[test]
    fn per_os_and_macos_only_keys() {
        let replace = Keys::PerOs {
            macos: "cmd-alt-f",
            linux: "ctrl-h",
        };
        assert_eq!(keystrokes(replace, Os::MacOs), ["cmd-alt-f"]);
        assert_eq!(keystrokes(replace, Os::Linux), ["ctrl-h"]);
        assert_eq!(keystrokes(Keys::MacOs("ctrl-k"), Os::MacOs), ["ctrl-k"]);
        assert_eq!(
            keystrokes(Keys::MacOs("ctrl-k"), Os::Linux),
            Vec::<String>::new()
        );
        assert_eq!(keystrokes(Keys::Exact("escape"), Os::Linux), ["escape"]);
    }

    // MARK: キーの台帳に出す一覧

    /// 台帳の一覧は表の全部の行を持ち、どの行のキーも両方の OS で出す（動いている OS に依らない）
    #[test]
    fn shortcuts_list_every_command_with_keys_for_both_oses() {
        let shortcuts = shortcuts();
        assert_eq!(shortcuts.len(), registry::commands().len());
        let find = |id: CommandId| shortcuts.iter().find(|shortcut| shortcut.id == id);
        let save = find(CommandId::Save).expect("保存の行");
        assert_eq!(save.label, Some("Save"));
        assert_eq!(save.keys[0].macos, ["cmd-s"]);
        assert_eq!(save.keys[0].linux, ["super-s", "ctrl-s"]);
        assert_eq!(save.keys[0].scope, None);
        assert_eq!(save.keys[0].reason, None);
        // 理由と文脈の呼び名。macOS だけのキーは Linux では空。パレットにもメニューにもないコマンドは台帳での名前
        let up = find(CommandId::InputMoveUp).expect("入力欄の上の行");
        assert_eq!(up.label, Some("Move Up"));
        assert_eq!(up.keys[0].linux, Vec::<String>::new());
        assert_eq!(up.keys[0].scope, Some("Text fields"));
        assert!(up.keys[0].reason.is_some());
        // キーのないコマンドも並べる
        let show = find(CommandId::ShowKeys).expect("台帳を開く行");
        assert_eq!(show.keys.len(), 0);
    }

    /// 台帳でどのコマンドにも名前が出る（ID だけの行を作らない。パレット・メニューにないなら `about` を付ける）
    #[test]
    fn every_command_has_a_name_in_the_key_list() {
        let unnamed: Vec<CommandId> = shortcuts()
            .iter()
            .filter(|shortcut| shortcut.label.is_none())
            .map(|shortcut| shortcut.id)
            .collect();
        assert_eq!(unnamed, Vec::<CommandId>::new());
    }

    /// キーのないコマンドはパレットにある（台帳の 5 章の前書きのとおり）
    #[test]
    fn commands_without_keys_are_in_the_palette() {
        let missing: Vec<CommandId> = registry::commands()
            .iter()
            .filter(|command| command.keys.is_empty() && command.palette.is_none())
            .map(|command| command.id)
            .collect();
        assert_eq!(missing, Vec::<CommandId>::new());
    }

    // MARK: できあがる割り当て（表の不変条件と、少数の抜き取り。全部の一覧は持たない）

    /// 表から作る、その OS の割り当て（割り当てる順）
    fn bindings(os: Os, cx: &App) -> Vec<KeyBinding> {
        let (bindings, problems) = key_bindings(&registry::commands(), os, cx);
        assert_eq!(problems, Vec::<String>::new(), "{os:?}");
        bindings
    }

    /// 割り当て 1 つのキー（その OS の書き方）
    fn keys_of(binding: &KeyBinding, os: Os) -> String {
        let written_for = match os {
            Os::MacOs => OperatingSystem::Mac,
            Os::Linux => OperatingSystem::Linux,
        };
        let keys: Vec<String> = binding
            .keystrokes()
            .iter()
            .map(|keystroke| keystroke.unparse(written_for))
            .collect();
        keys.join(" ")
    }

    /// 割り当て 1 つの文脈（文脈なしは `None`）
    fn context_of(binding: &KeyBinding) -> Option<String> {
        binding.predicate().map(|predicate| predicate.to_string())
    }

    /// 表のキーと文脈に書き間違いがない（どちらの OS でも、すべて GPUI の割り当てになる）
    #[gpui_kit::test]
    fn every_key_of_the_table_loads_on_both_oses(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for os in [Os::MacOs, Os::Linux] {
                let commands = registry::commands();
                let expected: usize = commands
                    .iter()
                    .flat_map(|command| &command.keys)
                    .map(|binding| binding.contexts.len() * keystrokes(binding.keys, os).len())
                    .sum();
                let (bindings, problems) = key_bindings(&commands, os, cx);
                assert_eq!(problems, Vec::<String>::new(), "{os:?}");
                assert_eq!(bindings.len(), expected, "{os:?}");
            }
        });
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

    /// 2 つの文脈が、同じところで効きうるか。文脈なしはどこでも効く。`A > Input` は `Input` の中で効く
    fn overlaps(a: Option<&str>, b: Option<&str>) -> bool {
        match (a, b) {
            (None, _) | (_, None) => true,
            (Some(a), Some(b)) => {
                a == b || a.ends_with(&format!(" > {b}")) || b.ends_with(&format!(" > {a}"))
            }
        }
    }

    #[test]
    fn contexts_overlap_when_one_is_global_or_nested_in_the_other() {
        assert!(overlaps(None, Some("Input")));
        assert!(overlaps(Some("Input"), Some("Input")));
        assert!(overlaps(Some("Command > Input"), Some("Input")));
        assert!(overlaps(Some("Input"), Some("FindBar > Input")));
        assert!(!overlaps(Some("FindBar"), Some("CsvTable")));
        assert!(!overlaps(Some("Command"), Some("Input")));
    }

    /// `Action (文脈)`
    fn action_in_context(binding: &KeyBinding) -> String {
        let action = binding.action().name();
        match context_of(binding) {
            Some(context) => format!("{action} ({context})"),
            None => action.to_string(),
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

    /// 文脈の重なる同じキーを別々の Action に割り当てるのは、決めたものだけ（重なる所ではあとのものが効き、
    /// 先のものは隠れるので、割り当てた順まで見る）。macOS は一覧の上下（一覧の中の入力欄）と Emacs 風のキー
    /// （入力欄）。一覧の中の入力欄では深さが同じなので、あとに割り当てた入力欄のほうが効く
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

    /// Linux で文脈の重なる同じキーは Ctrl-P だけ: ファイルの検索（文脈なし）と一覧の上（一覧の中）。文脈なしは
    /// 一番深い文脈と同じ深さに数えるので、一覧の中ではあとに割り当てた一覧の上のほうが効く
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

    /// 指が覚えている少数のキーの抜き取り（どれも文脈なしで受ける）。表のほかの行のキーは期待値で持たず、
    /// 上の不変条件だけで見張る
    #[gpui_kit::test]
    fn familiar_keys_on_both_oses(cx: &mut TestAppContext) {
        use crate::actions::{
            CloseTab, NewTab, OpenFile, Quit, ReopenClosedTab, Save, ShowFind, ToggleFileFinder,
            TogglePalette,
        };
        use gpui_kit::base::input::{Copy, Cut, Paste};
        // Action・macOS・Linux
        let familiar: [(&dyn Action, &str, &str); 12] = [
            (&Save, "cmd-s", "ctrl-s"),
            (&OpenFile, "cmd-o", "ctrl-o"),
            (&NewTab, "cmd-t", "ctrl-t"),
            (&CloseTab, "cmd-w", "ctrl-w"),
            (&ReopenClosedTab, "cmd-shift-t", "ctrl-shift-t"),
            (&ShowFind, "cmd-f", "ctrl-f"),
            (&TogglePalette, "cmd-shift-p", "ctrl-shift-p"),
            (&ToggleFileFinder, "cmd-p", "ctrl-p"),
            (&Copy, "cmd-c", "ctrl-insert"),
            (&Cut, "cmd-x", "shift-delete"),
            (&Paste, "cmd-v", "shift-insert"),
            (&Quit, "cmd-q", "ctrl-q"),
        ];
        cx.update(|cx| {
            for os in [Os::MacOs, Os::Linux] {
                let bindings = bindings(os, cx);
                let missing: Vec<String> = familiar
                    .iter()
                    .filter_map(|&(action, macos, linux)| {
                        let key = match os {
                            Os::MacOs => macos,
                            Os::Linux => linux,
                        };
                        let bound = bindings.iter().any(|binding| {
                            binding.predicate().is_none()
                                && keys_of(binding, os) == key
                                && binding.action().partial_eq(action)
                        });
                        (!bound).then(|| format!("{key}: {}", action.name()))
                    })
                    .collect();
                assert_eq!(missing, Vec::<String>::new(), "{os:?}");
            }
        });
    }

    /// macOS のメニューバーの項目の横に出るキー。gpui の macOS のメニューと同じく、アクションの割り当てを
    /// 割り当てた順に見て、文脈なしか、gpui が見る既定の文脈（`Workspace` `Pane` `Editor`）で効く最初のもの
    /// （gpui-component が先に割り当てるコピーなどは `Input` `Root` の文脈なので、この表の順で決まる）
    fn macos_menu_key(bindings: &[KeyBinding], action: &dyn Action) -> Option<String> {
        let mut context = gpui_kit::KeyContext::new_with_defaults(OperatingSystem::Mac);
        for name in ["Workspace", "Pane", "Editor"] {
            context.add(name);
        }
        let contexts = [context];
        bindings
            .iter()
            .filter(|binding| binding.action().partial_eq(action))
            .find(|binding| {
                binding
                    .predicate()
                    .is_none_or(|predicate| predicate.eval(&contexts))
            })
            .map(|binding| keys_of(binding, Os::MacOs))
    }

    /// 編集メニューのコピー・カット・貼り付けの横には、Linux 向けの Ctrl-Insert などではなく Cmd-C / X / V を出す
    #[gpui_kit::test]
    fn macos_edit_menu_shows_cmd_keys_for_the_clipboard(cx: &mut TestAppContext) {
        use gpui_kit::base::input::{Copy, Cut, Paste};
        cx.update(|cx| {
            let bindings = bindings(Os::MacOs, cx);
            let shown = |action: &dyn Action| macos_menu_key(&bindings, action);
            assert_eq!(shown(&Copy).as_deref(), Some("cmd-c"));
            assert_eq!(shown(&Cut).as_deref(), Some("cmd-x"));
            assert_eq!(shown(&Paste).as_deref(), Some("cmd-v"));
        });
    }
}
