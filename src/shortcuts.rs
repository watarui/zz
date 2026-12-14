//! キーの割り当て: コマンドの表（[`crate::registry`]）の既定のキーを、GPUI に渡す割り当てにする。
//!
//! 表のキーは OS に依らない書き方（[`KeyNotation`]）なので、ここでその OS のキーにして（[`os_keys`]）、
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
//!
//! 設定の `[keys.shortcuts]` で利用者が割り当て直したコマンドは、表の既定のキーを割り当てず、利用者のキーを
//! 既定のキーと同じ文脈（[`CommandRow::contexts`]）に、表のすべてのキーのあとに割り当てる（いちばん強い）。
//! 利用者のキーは Vim より先にアプリが受ける（[`UserKeys`] に置き、タブの画面が見る）。
//! 割り当て直すときは、GPUI の割り当てをすべて外して、上流のクレートが先に割り当てたもの（[`bind`] のときに
//! 覚えておく）から割り当て直す（GPUI は割り当てを 1 つずつ外せない）。

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::{App, Global, KeyBinding, KeyBindingContextPredicate};
use zz_core::app::key_list::{AppCommandKeys, ListedKey};
use zz_core::command::CommandId;
use zz_core::config::ShortcutKey;

use crate::document_view::UserKeys;
use crate::registry::{self, Basis, CommandRow, KeyNotation};

/// 利用者の割り当て（設定の `[keys.shortcuts]`）
type Shortcuts = BTreeMap<CommandId, Vec<ShortcutKey>>;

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
fn os_keys(keys: KeyNotation, os: Os) -> Vec<String> {
    let primary = |key: &str| match os {
        Os::MacOs => format!("cmd-{key}"),
        Os::Linux => format!("ctrl-{key}"),
    };
    match (keys, os) {
        (KeyNotation::Exact(key), _)
        | (KeyNotation::MacOs(key), Os::MacOs)
        | (KeyNotation::Linux(key), Os::Linux) => vec![key.to_string()],
        (KeyNotation::Primary(key), _) => vec![primary(key)],
        (KeyNotation::ViewToggle(key), Os::MacOs) => vec![format!("ctrl-cmd-{key}")],
        (KeyNotation::ViewToggle(key), Os::Linux) => vec![format!("ctrl-alt-{key}")],
        (KeyNotation::PerOs { macos, .. }, Os::MacOs) => vec![macos.to_string()],
        (KeyNotation::PerOs { linux, .. }, Os::Linux) => vec![linux.to_string()],
        (KeyNotation::MacOs(_), Os::Linux) | (KeyNotation::Linux(_), Os::MacOs) => Vec::new(),
    }
}

/// 割り当てを読んで積む。読めなかったもの（キーや文脈の書き間違い）は割り当てずに、理由を積む
struct Loader<'a> {
    cx: &'a App,
    bindings: Vec<KeyBinding>,
    problems: Vec<BindProblem>,
}

/// 割り当てられなかったもの（[`Loader`]）
#[derive(Debug, PartialEq, Eq)]
struct BindProblem {
    /// コマンドの ID（表の名前）
    command: &'static str,
    /// 読めなかった所: `context`（文脈の書き方）か `keystroke`（キーの書き方）
    part: &'static str,
    /// 理由の文（書いた文脈・キーを引く）
    text: String,
}

impl<'a> Loader<'a> {
    fn new(cx: &'a App) -> Self {
        Self {
            cx,
            bindings: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// `command` の Action を、`context`（`None` は文脈なし）で受ける `keys` に割り当てる
    fn load<'k>(
        &mut self,
        command: &CommandRow,
        context: Option<&str>,
        keys: impl IntoIterator<Item = &'k str>,
    ) {
        let id = command.id.as_str();
        let predicate = match context.map(KeyBindingContextPredicate::parse).transpose() {
            Ok(predicate) => predicate.map(Rc::new),
            Err(error) => {
                self.problems.push(BindProblem {
                    command: id,
                    part: "context",
                    text: format!("{id}: context {context:?}: {error}"),
                });
                return;
            }
        };
        for keystroke in keys {
            match KeyBinding::load(
                keystroke,
                command.action.boxed_clone(),
                predicate.clone(),
                false,
                None,
                self.cx,
            ) {
                Ok(binding) => self.bindings.push(binding),
                Err(error) => self.problems.push(BindProblem {
                    command: id,
                    part: "keystroke",
                    text: format!("{id}: {keystroke:?}: {error}"),
                }),
            }
        }
    }

    fn finish(self) -> (Vec<KeyBinding>, Vec<BindProblem>) {
        (self.bindings, self.problems)
    }
}

/// 表の既定のキーを、その OS で GPUI に渡す割り当て（表の順）にする。利用者が割り当て直したコマンド
/// （`replaced`）のキーは割り当てない。読めなかったものは割り当てずに、理由を返す
fn key_bindings(
    commands: &[CommandRow],
    replaced: &Shortcuts,
    os: Os,
    cx: &App,
) -> (Vec<KeyBinding>, Vec<BindProblem>) {
    let mut loader = Loader::new(cx);
    for command in commands {
        if replaced.contains_key(&command.id) {
            continue;
        }
        for binding in &command.keys {
            let keys = os_keys(binding.keys, os);
            for &context in binding.contexts {
                loader.load(command, context, keys.iter().map(String::as_str));
            }
        }
    }
    loader.finish()
}

/// 利用者のキー（設定の `[keys.shortcuts]`）を、そのコマンドの既定のキーと同じ文脈で GPUI に渡す割り当てにする
/// （表の行の順、行の中では書いた順）。読めなかったもの（GPUI にないキーの名前）は割り当てずに、理由を返す
fn user_bindings(
    commands: &[CommandRow],
    shortcuts: &Shortcuts,
    cx: &App,
) -> (Vec<KeyBinding>, Vec<BindProblem>) {
    let mut loader = Loader::new(cx);
    for command in commands {
        let Some(strokes) = shortcuts.get(&command.id) else {
            continue;
        };
        for context in command.contexts() {
            loader.load(command, context, strokes.iter().map(ShortcutKey::as_str));
        }
    }
    loader.finish()
}

/// キーの一覧に出す、アプリのショートカットの一覧（表の行の順。キーのないコマンドも）。どの OS で動かしても、
/// macOS と Linux の両方のキーを出す。利用者が割り当て直したコマンド（`user`。設定の `[keys.shortcuts]`）は、
/// 利用者のキー（どちらの OS でも同じ）を既定のキーの文脈の組ごとに出し、変えた印を付ける
pub fn app_command_keys(user: &Shortcuts) -> Vec<AppCommandKeys> {
    registry::commands()
        .iter()
        .map(|command| match user.get(&command.id) {
            Some(strokes) => user_shortcut(command, strokes),
            None => AppCommandKeys {
                id: command.id,
                label: command.name(),
                keys: command
                    .keys
                    .iter()
                    .map(|binding| ListedKey {
                        macos: os_keys(binding.keys, Os::MacOs),
                        linux: os_keys(binding.keys, Os::Linux),
                        scope: registry::scope_name(binding.contexts),
                        reason: match binding.basis {
                            Basis::Common => None,
                            Basis::Chosen(reason) => Some(reason),
                        },
                    })
                    .collect(),
                changed: false,
            },
        })
        .collect()
}

/// 利用者が割り当て直したコマンドの、キーの一覧の行。キーは既定のキーの文脈の組（重ねずに出てきた順。キーのない
/// コマンドは「どこでも」）ごとに 1 行（[`user_bindings`] が割り当てる所と同じ）。空の並びならキーなし
fn user_shortcut(command: &CommandRow, strokes: &[ShortcutKey]) -> AppCommandKeys {
    let mut scopes: Vec<&[Option<&str>]> = Vec::new();
    for binding in &command.keys {
        if !scopes.contains(&binding.contexts) {
            scopes.push(binding.contexts);
        }
    }
    if scopes.is_empty() {
        scopes.push(&[None]);
    }
    let keys: Vec<String> = strokes
        .iter()
        .map(|stroke| stroke.as_str().to_string())
        .collect();
    AppCommandKeys {
        id: command.id,
        label: command.name(),
        keys: if keys.is_empty() {
            Vec::new()
        } else {
            scopes
                .into_iter()
                .map(|contexts| ListedKey {
                    macos: keys.clone(),
                    linux: keys.clone(),
                    scope: registry::scope_name(contexts),
                    reason: None,
                })
                .collect()
        },
        changed: true,
    }
}

/// 割り当て直すために覚えておくもの（アプリに 1 つ）
struct Bound {
    /// 上流のクレートが先に割り当てたもの（[`bind`] の前に割り当ててあったもの）
    upstream: Vec<KeyBinding>,
    /// 今当てている利用者の割り当て
    shortcuts: Shortcuts,
}

impl Global for Bound {}

/// アプリのショートカットを表の既定のキーで割り当てる（起動のはじめに 1 度。画面を出さないテストでも呼ぶ）。
/// 利用者の割り当ては、設定を読んでから [`apply_shortcuts`] で当てる
pub fn bind(cx: &mut App) {
    let upstream: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Bound {
        upstream,
        shortcuts: Shortcuts::new(),
    });
    bind_all(&Shortcuts::new(), cx);
}

/// 設定の `[keys.shortcuts]` を当てる（今当てているものと同じなら何もしない）。GPUI の割り当てをすべて外し、
/// 上流のクレートの割り当て・表の既定のキー（割り当て直したコマンドのものを除く）・利用者のキーの順に割り当て直す。
/// [`bind`] のあとに呼ぶ
pub fn apply_shortcuts(shortcuts: &Shortcuts, cx: &mut App) {
    let Some(bound) = cx.try_global::<Bound>() else {
        log::error!("keys.applied_before_defaults");
        return;
    };
    if bound.shortcuts == *shortcuts {
        return;
    }
    let upstream = bound.upstream.clone();
    cx.clear_key_bindings();
    cx.bind_keys(upstream);
    bind_all(shortcuts, cx);
    cx.global_mut::<Bound>().shortcuts = shortcuts.clone();
}

/// 表の既定のキー（`shortcuts` で割り当て直したコマンドのものを除く）と、利用者のキーを割り当てる
fn bind_all(shortcuts: &Shortcuts, cx: &mut App) {
    let commands = registry::commands();
    let (defaults, problems) = key_bindings(&commands, shortcuts, Os::CURRENT, cx);
    let (user, user_problems) = user_bindings(&commands, shortcuts, cx);
    // 表の既定のキーを割り当てられないのは不具合。利用者の書いたキーを読めないのは設定の誤り（外の事情）
    for problem in &problems {
        log::error!(
            "keys.bind_failed source=default command={} part={} problem={}",
            problem.command,
            problem.part,
            crate::logger::value(&problem.text)
        );
    }
    log_user_problems(&user_problems);
    cx.bind_keys(defaults);
    cx.bind_keys(user.iter().cloned());
    cx.set_global(UserKeys::new(user));
}

/// 利用者の書いたキーを割り当てられなかったことを書く: `warn` の行にはコマンドの ID と読めなかった所だけ。
/// 理由の文は書いたキーを引くので、同じ名前の `trace` の行にだけ書く
fn log_user_problems(problems: &[BindProblem]) {
    for problem in problems {
        log::warn!(
            "keys.bind_failed source=user command={} part={}",
            problem.command,
            problem.part
        );
        log::trace!(
            "keys.bind_failed source=user command={} problem={}",
            problem.command,
            crate::logger::value(&problem.text)
        );
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Action, OperatingSystem, TestAppContext};

    use super::*;

    // MARK: 書き方をその OS のキーにする（表の中身ではなく、作り方）

    #[test]
    fn primary_is_cmd_on_macos_and_ctrl_on_linux() {
        assert_eq!(os_keys(KeyNotation::Primary("c"), Os::MacOs), ["cmd-c"]);
        assert_eq!(os_keys(KeyNotation::Primary("c"), Os::Linux), ["ctrl-c"]);
    }

    #[test]
    fn toggles_use_ctrl_cmd_on_macos_and_ctrl_alt_on_linux() {
        assert_eq!(
            os_keys(KeyNotation::ViewToggle("v"), Os::MacOs),
            ["ctrl-cmd-v"]
        );
        assert_eq!(
            os_keys(KeyNotation::ViewToggle("v"), Os::Linux),
            ["ctrl-alt-v"]
        );
    }

    #[test]
    fn per_os_and_macos_only_keys() {
        let replace = KeyNotation::PerOs {
            macos: "cmd-alt-f",
            linux: "ctrl-h",
        };
        assert_eq!(os_keys(replace, Os::MacOs), ["cmd-alt-f"]);
        assert_eq!(os_keys(replace, Os::Linux), ["ctrl-h"]);
        assert_eq!(os_keys(KeyNotation::MacOs("ctrl-k"), Os::MacOs), ["ctrl-k"]);
        assert_eq!(
            os_keys(KeyNotation::MacOs("ctrl-k"), Os::Linux),
            Vec::<String>::new()
        );
        assert_eq!(os_keys(KeyNotation::Exact("escape"), Os::Linux), ["escape"]);
    }

    // MARK: キーの一覧に出すもの

    /// キーの一覧に出すものは表の全部の行を持ち、どの行のキーも両方の OS で出す（動いている OS に依らない）
    #[test]
    fn app_command_keys_list_every_command_with_keys_for_both_oses() {
        let shortcuts = app_command_keys(&Shortcuts::new());
        assert!(shortcuts.iter().all(|shortcut| !shortcut.changed));
        assert_eq!(shortcuts.len(), registry::commands().len());
        let find = |id: CommandId| shortcuts.iter().find(|shortcut| shortcut.id == id);
        let save = find(CommandId::Save).expect("保存の行");
        assert_eq!(save.label, Some("Save"));
        assert_eq!(save.keys[0].macos, ["cmd-s"]);
        assert_eq!(save.keys[0].linux, ["ctrl-s"]);
        assert_eq!(save.keys[0].scope, None);
        assert_eq!(save.keys[0].reason, None);
        // 理由と文脈の呼び名。macOS だけのキーは Linux では空。パレットにもメニューにもないコマンドはキーの一覧での名前
        let up = find(CommandId::InputMoveUp).expect("入力欄の上の行");
        assert_eq!(up.label, Some("Move Up"));
        assert_eq!(up.keys[0].linux, Vec::<String>::new());
        assert_eq!(up.keys[0].scope, Some("Text fields"));
        assert!(up.keys[0].reason.is_some());
        // Linux だけのキーは macOS では空
        let menu = find(CommandId::OpenAppMenu).expect("メニューを開く行");
        assert_eq!(menu.keys[0].linux, ["f10"]);
        assert_eq!(menu.keys[0].macos, Vec::<String>::new());
        // キーのないコマンドも並べる
        let show = find(CommandId::ShowKeys).expect("キーの一覧を開く行");
        assert_eq!(show.keys.len(), 0);
    }

    /// 元に戻す・やり直すの行は、表表示のキーの理由の欄で、文書の中でも効くことを書く（文書の中では zz がキーを
    /// 横取りするので、効く所の欄には出ない）
    #[test]
    fn the_undo_and_redo_rows_say_they_work_in_the_text_too() {
        let shortcuts = app_command_keys(&Shortcuts::new());
        for id in [CommandId::Undo, CommandId::Redo] {
            let row = shortcuts
                .iter()
                .find(|shortcut| shortcut.id == id)
                .expect("元に戻す・やり直すの行");
            let table = row
                .keys
                .iter()
                .find(|key| key.scope == Some("Table view"))
                .expect("表表示のキー");
            assert!(
                table
                    .reason
                    .is_some_and(|reason| reason.starts_with("Works in the text too")),
                "{id:?}: {:?}",
                table.reason
            );
        }
    }

    /// キーの一覧でどのコマンドにも名前が出る（ID だけの行を作らない。パレット・メニューにないなら `about` を付ける）
    #[test]
    fn every_command_has_a_name_in_the_key_list() {
        let unnamed: Vec<CommandId> = app_command_keys(&Shortcuts::new())
            .iter()
            .filter(|shortcut| shortcut.label.is_none())
            .map(|shortcut| shortcut.id)
            .collect();
        assert_eq!(unnamed, Vec::<CommandId>::new());
    }

    /// 割り当て直したコマンドは、利用者のキーを両方の OS で、既定のキーと同じ所（文脈の呼び名）に出し、変えた印を
    /// 付ける（理由は出さない）。空の並びはキーなし。既定のキーのないコマンドは「どこでも」
    #[test]
    fn shortcuts_show_the_keys_given_in_settings() {
        let stroke = |key: &str| ShortcutKey::parse(key).unwrap();
        let mut user = Shortcuts::new();
        user.insert(CommandId::Save, vec![stroke("f2")]);
        user.insert(
            CommandId::InputMoveUp,
            vec![stroke("ctrl-k"), stroke("alt-up")],
        );
        user.insert(CommandId::NewTab, Vec::new());
        user.insert(CommandId::ShowKeys, vec![stroke("f1")]);
        let defaults = app_command_keys(&Shortcuts::new());
        let shortcuts = app_command_keys(&user);
        let find = |list: &[AppCommandKeys], id: CommandId| {
            list.iter()
                .find(|shortcut| shortcut.id == id)
                .cloned()
                .unwrap()
        };
        let scopes = |shortcut: &AppCommandKeys| -> Vec<Option<&str>> {
            let mut scopes = Vec::new();
            for key in &shortcut.keys {
                if !scopes.contains(&key.scope) {
                    scopes.push(key.scope);
                }
            }
            scopes
        };
        for (id, keys) in [
            (CommandId::Save, vec!["f2"]),
            (CommandId::InputMoveUp, vec!["ctrl-k", "alt-up"]),
        ] {
            let changed = find(&shortcuts, id);
            assert!(changed.changed, "{id:?}");
            assert_eq!(scopes(&changed), scopes(&find(&defaults, id)), "{id:?}");
            for key in &changed.keys {
                assert_eq!(key.macos, keys, "{id:?}");
                assert_eq!(key.linux, keys, "{id:?}");
                assert_eq!(key.reason, None, "{id:?}");
            }
        }
        let new_tab = find(&shortcuts, CommandId::NewTab);
        assert!(new_tab.changed);
        assert!(new_tab.keys.is_empty(), "空の並びはキーなし");
        let show = find(&shortcuts, CommandId::ShowKeys);
        assert_eq!(show.keys.len(), 1);
        assert_eq!(show.keys[0].scope, None);
        assert_eq!(show.keys[0].macos, ["f1"]);
        assert!(!find(&shortcuts, CommandId::Quit).changed, "変えていない行");
    }

    /// キーのないコマンドはパレットにある（キーの一覧のショートカットの章の前書きのとおり）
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
        let (bindings, problems) = key_bindings(&registry::commands(), &Shortcuts::new(), os, cx);
        assert_eq!(problems, Vec::<BindProblem>::new(), "{os:?}");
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

    /// 割り当てられなかった利用者のキーは、`warn` の行にコマンドの ID と読めなかった所だけを書き、書いたキーは
    /// `trace` の行にだけ出る
    #[gpui_kit::test]
    fn a_user_key_that_cannot_be_bound_is_logged_without_the_key(cx: &mut TestAppContext) {
        let problems = cx.update(|cx| {
            let commands = registry::commands();
            let mut loader = Loader::new(cx);
            loader.load(&commands[0], None, ["secret-x"]);
            loader.finish().1
        });
        let command = registry::commands()[0].id.as_str();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].part, "keystroke");
        let lines = crate::test_support::capture_log(|| log_user_problems(&problems));
        let texts: Vec<_> = lines
            .iter()
            .map(|line| (line.level, line.text.as_str()))
            .collect();
        assert_eq!(
            texts[0],
            (
                log::Level::Warn,
                format!("keys.bind_failed source=user command={command} part=keystroke").as_str()
            )
        );
        assert_eq!(texts[1].0, log::Level::Trace);
        assert!(texts[1].1.contains("secret-x"), "{texts:?}");
        assert_eq!(texts.len(), 2);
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
                    .map(|binding| binding.contexts.len() * os_keys(binding.keys, os).len())
                    .sum();
                let (bindings, problems) = key_bindings(&commands, &Shortcuts::new(), os, cx);
                assert_eq!(problems, Vec::<BindProblem>::new(), "{os:?}");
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
        assert!(!overlaps(Some("FindBar"), Some("Table")));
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
                "ctrl-p: zz::GoToFile, ui::SelectUp (Command), ui::SelectUp (Command > Input), ui::SelectUp (List), ui::SelectUp (List > Input), ui::SelectUp (PopupMenu)",
            ]
        );
    }

    /// 指が覚えている少数のキーの抜き取り（どれも文脈なしで受ける）。表のほかの行のキーは期待値で持たず、
    /// 上の不変条件だけで見張る
    #[gpui_kit::test]
    fn familiar_keys_on_both_oses(cx: &mut TestAppContext) {
        use crate::actions::{
            CloseTab, GoToFile, NewTab, OpenFile, OpenFind, Quit, ReopenClosedTab, Save,
            ToggleCommandPalette,
        };
        use gpui_kit::base::input::{Copy, Cut, Paste};
        // Action・macOS・Linux
        let familiar: [(&dyn Action, &str, &str); 12] = [
            (&Save, "cmd-s", "ctrl-s"),
            (&OpenFile, "cmd-o", "ctrl-o"),
            (&NewTab, "cmd-t", "ctrl-t"),
            (&CloseTab, "cmd-w", "ctrl-w"),
            (&ReopenClosedTab, "cmd-shift-t", "ctrl-shift-t"),
            (&OpenFind, "cmd-f", "ctrl-f"),
            (&ToggleCommandPalette, "cmd-shift-p", "ctrl-shift-p"),
            (&GoToFile, "cmd-p", "ctrl-p"),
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

    // MARK: 設定で割り当て直したキー（`[keys.shortcuts]`）

    /// 今の割り当てのうち `action` のもの（キーと文脈。割り当てた順）
    fn bound_to(action: &dyn Action, cx: &App) -> Vec<(String, Option<String>)> {
        cx.key_bindings()
            .borrow()
            .bindings()
            .filter(|binding| binding.action().partial_eq(action))
            .map(|binding| (keys_of(binding, Os::CURRENT), context_of(binding)))
            .collect()
    }

    /// 今の割り当てすべて（`キー (文脈) Action`。割り当てた順）
    fn all_bindings(cx: &App) -> Vec<String> {
        cx.key_bindings()
            .borrow()
            .bindings()
            .map(|binding| {
                format!(
                    "{} {}",
                    keys_of(binding, Os::CURRENT),
                    action_in_context(binding)
                )
            })
            .collect()
    }

    fn stroke(text: &str) -> ShortcutKey {
        ShortcutKey::parse(text).unwrap()
    }

    fn pair(key: &str, context: Option<&str>) -> (String, Option<String>) {
        (key.to_string(), context.map(str::to_string))
    }

    /// 割り当て直したコマンドは既定のキーを外し、利用者のキーを既定のキーと同じ文脈に割り当てる（キーのない
    /// コマンドは文脈なし。空の並びは外すだけ）。上流のクレートの割り当ては前に残り、設定から消せば既定に戻る
    #[gpui_kit::test]
    fn shortcuts_replace_the_default_keys_in_the_same_contexts(cx: &mut TestAppContext) {
        use crate::actions::{OpenFind, Save, ShowKeys};
        cx.update(|cx| {
            gpui_kit::init(cx);
            let upstream = all_bindings(cx);
            bind(cx);
            let defaults = all_bindings(cx);
            apply_shortcuts(
                &Shortcuts::from([
                    (CommandId::OpenFind, vec![stroke("alt-f"), stroke("f5")]),
                    (CommandId::Save, Vec::new()),
                    (CommandId::ShowKeys, vec![stroke("f1")]),
                ]),
                cx,
            );
            assert_eq!(
                bound_to(&OpenFind, cx),
                [
                    pair("alt-f", None),
                    pair("f5", None),
                    pair("alt-f", Some("Input")),
                    pair("f5", Some("Input")),
                ]
            );
            assert_eq!(bound_to(&Save, cx), []);
            assert_eq!(bound_to(&ShowKeys, cx), [pair("f1", None)]);
            assert_eq!(all_bindings(cx)[..upstream.len()], upstream[..]);
            // 利用者のキーは最後（いちばん強い）。表の行の順
            let all = all_bindings(cx);
            assert_eq!(
                all[all.len() - 5..],
                [
                    "f1 zz::ShowKeys",
                    "alt-f zz::OpenFind",
                    "f5 zz::OpenFind",
                    "alt-f zz::OpenFind (Input)",
                    "f5 zz::OpenFind (Input)",
                ]
            );
            apply_shortcuts(&Shortcuts::new(), cx);
            assert_eq!(all_bindings(cx), defaults);
        });
    }
}
