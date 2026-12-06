//! キーの割り当て: コマンドの表（[`crate::registry`]）の既定のキーを、GPUI に渡す割り当てにする。
//!
//! 表のキーは OS に依らない書き方（[`Keys`]）なので、ここでその OS のキーにして（[`keystrokes`]）、
//! GPUI の `KeyBinding` にする（[`key_bindings`]）。
//!
//! 割り当てる順は、表の行の順・行の中で書いた順・キーごとに文脈の順。GPUI は同じキーならあとに割り当てたものを
//! 優先し、パレットのキーの欄にもあとのものを出す。macOS のメニューバーは逆に、アクションの割り当てのうち
//! 文脈なしの先のものを項目の横に出す。どちらも順に意味がある（できあがる割り当ては `listing_tests` が固定する）。
//!
//! Vim のキーは Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）。
//! 表に書くのは、Vim を使っていてもいなくても効くアプリのショートカット。

use std::rc::Rc;

use gpui_kit::{App, KeyBinding, KeyBindingContextPredicate};

use crate::registry::{self, Command, Keys};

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
        for binding in &command.keys {
            for &context in binding.contexts {
                let predicate = match context.map(KeyBindingContextPredicate::parse).transpose() {
                    Ok(predicate) => predicate.map(Rc::new),
                    Err(error) => {
                        problems.push(format!("{}: context {context:?}: {error}", command.id));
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
                            problems.push(format!("{}: {keystroke:?}: {error}", command.id));
                        }
                    }
                }
            }
        }
    }
    (bindings, problems)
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
mod listing_tests;

#[cfg(test)]
mod tests {
    use gpui_kit::{Action, TestAppContext};

    use super::*;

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

    /// macOS のメニューバーの項目の横に出るキー。gpui の macOS のメニューと同じく、アクションの割り当てを
    /// 割り当てた順に見て、文脈なしか、gpui が見る既定の文脈（`Workspace` `Pane` `Editor`）で効く最初のもの
    /// （gpui-component が先に割り当てるコピーなどは `Input` `Root` の文脈なので、この表の順で決まる）
    fn macos_menu_key(bindings: &[KeyBinding], action: &dyn Action) -> Option<String> {
        use gpui_kit::{KeyContext, OperatingSystem};
        let mut context = KeyContext::new_with_defaults(OperatingSystem::Mac);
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
            .map(|binding| {
                let keys: Vec<String> = binding
                    .keystrokes()
                    .iter()
                    .map(|keystroke| keystroke.unparse(OperatingSystem::Mac))
                    .collect();
                keys.join(" ")
            })
    }

    /// 編集メニューのコピー・カット・貼り付けの横には、Linux 向けの Ctrl-Insert などではなく Cmd-C / X / V を出す
    #[gpui_kit::test]
    fn macos_edit_menu_shows_cmd_keys_for_the_clipboard(cx: &mut TestAppContext) {
        use gpui_kit::base::input::{Copy, Cut, Paste};
        cx.update(|cx| {
            let (bindings, _) = key_bindings(&registry::commands(), Os::MacOs, cx);
            let shown = |action: &dyn Action| macos_menu_key(&bindings, action);
            assert_eq!(shown(&Copy).as_deref(), Some("cmd-c"));
            assert_eq!(shown(&Cut).as_deref(), Some("cmd-x"));
            assert_eq!(shown(&Paste).as_deref(), Some("cmd-v"));
        });
    }

    /// 閉じたタブを開き直すキーは、macOS では Cmd-Shift-T、Linux では Ctrl-Shift-T（Super でも受ける）
    #[gpui_kit::test]
    fn reopen_closed_tab_is_primary_shift_t_on_both_oses(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let keys = |os: Os| -> Vec<String> {
                let written_for = match os {
                    Os::MacOs => gpui_kit::OperatingSystem::Mac,
                    Os::Linux => gpui_kit::OperatingSystem::Linux,
                };
                let (bindings, _) = key_bindings(&registry::commands(), os, cx);
                bindings
                    .iter()
                    .filter(|binding| {
                        binding
                            .action()
                            .partial_eq(&crate::actions::ReopenClosedTab)
                    })
                    .flat_map(KeyBinding::keystrokes)
                    .map(|keystroke| keystroke.unparse(written_for))
                    .collect()
            };
            assert_eq!(keys(Os::MacOs), ["cmd-shift-t"]);
            assert_eq!(keys(Os::Linux), ["super-shift-t", "ctrl-shift-t"]);
        });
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
}
