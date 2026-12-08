//! 場面のキー（Linux のキーで書いてある）を、macOS の zz に渡す形にする。
//!
//! 場面は Linux の割り当て（アプリのショートカットは Ctrl）で書いてある。macOS ではアプリのショートカットは Cmd なので、
//! 打鍵ごとに次の順で渡す（[`super::Player::press`]）:
//!
//! 1. そのまま渡す。Vim の横取り（`Ctrl-O` など、Vim のキーはどちらの OS でも Ctrl）や、両方の OS で同じキーの
//!    割り当てが受ければそれで終わり
//! 2. どこも受けなかったら、同じコマンドの macOS のキー（[`KeyTranslation`]）に直して渡す。Linux でも Vim が受けない
//!    キーはアプリのショートカットに回るので、同じ順になる
//!
//! 1 で macOS だけの割り当て（入力欄の Emacs 風の `Ctrl-A` = 行の頭へ、など）が受けてしまうと、Linux と違うことが
//! 起きる。それを避けるため、そうした割り当ては先に外しておく（[`remove_macos_only_ctrl_keys`]）。

use std::collections::BTreeMap;

use gpui_kit::{App, KeyBinding, Keystroke, OperatingSystem};
use zz_scene::keys::KeyPress;

use crate::registry::KeyNotation;

/// 上流（入力欄）の、macOS でだけ割り当てている Ctrl のキー（キーとアクションの名前）。Linux では割り当てがないので、
/// 場面の Ctrl のキーがこれに取られないよう外す（[`remove_macos_only_ctrl_keys`]）
const UPSTREAM_MACOS_ONLY_CTRL_KEYS: &[(&str, &str)] = &[
    ("ctrl-a", "input::MoveHome"),
    ("ctrl-e", "input::MoveEnd"),
    ("ctrl-shift-a", "input::SelectToStartOfLine"),
    ("ctrl-shift-e", "input::SelectToEndOfLine"),
    ("ctrl-backspace", "input::Backspace"),
];

/// 上流（入力欄）の割り当てで、Linux と macOS のキーが違うもの（Linux のキー・macOS のキー）。
/// zz のコマンドの表に同じ Linux のキーがあれば、そちらを使う
const UPSTREAM_INPUT_KEYS: &[(&str, &str)] = &[
    ("ctrl-a", "cmd-a"),
    ("ctrl-c", "cmd-c"),
    ("ctrl-x", "cmd-x"),
    ("ctrl-v", "cmd-v"),
    ("ctrl-z", "cmd-z"),
    ("ctrl-y", "cmd-shift-z"),
    ("ctrl-enter", "cmd-enter"),
];

/// 場面のキーを GPUI の打鍵にする
pub(super) fn keystroke(press: &KeyPress) -> Keystroke {
    Keystroke {
        modifiers: super::modifiers(&press.modifiers),
        key: press.key.clone(),
        key_char: press.key_char.clone(),
    }
}

/// macOS でだけ割り当てている Ctrl のキー（上流の [`UPSTREAM_MACOS_ONLY_CTRL_KEYS`] と、zz のコマンドの表の
/// macOS だけのキー。入力欄の Emacs 風のキーなど）の割り当てを外す。キーとアクションの組で外すので、同じキーを両方の
/// OS で割り当てたもの（一覧の `Ctrl-N` など）は残る。キーをすべて割り当てたあとに呼ぶ
pub(super) fn remove_macos_only_ctrl_keys(cx: &mut App) {
    let zz_keys = crate::registry::commands().into_iter().flat_map(|command| {
        let action = command.action.name();
        command
            .keys
            .iter()
            .filter_map(move |key| match key.keys {
                KeyNotation::MacOs(source) => Some((source, action)),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    let removed: Vec<(Keystroke, &str)> = UPSTREAM_MACOS_ONLY_CTRL_KEYS
        .iter()
        .copied()
        .chain(zz_keys)
        .filter_map(|(source, action)| {
            let keystroke = Keystroke::parse_with_os(source, OperatingSystem::Mac).ok()?;
            (keystroke.modifiers.control && !keystroke.modifiers.platform)
                .then_some((keystroke, action))
        })
        .collect();
    let kept: Vec<KeyBinding> = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|binding| {
            !removed.iter().any(|(keystroke, action)| {
                binding.action().name() == *action
                    && matches!(binding.keystrokes(), [only]
                        if only.modifiers() == &keystroke.modifiers && only.key() == keystroke.key)
            })
        })
        .cloned()
        .collect();
    log::debug!(
        "scene player: removed {} macOS-only Ctrl key bindings",
        cx.key_bindings().borrow().bindings().len() - kept.len()
    );
    cx.clear_key_bindings();
    cx.bind_keys(kept);
}

/// Linux のキー（Ctrl 付き）から、同じコマンドの macOS のキーを引く表
pub(super) struct KeyTranslation(BTreeMap<String, Keystroke>);

impl KeyTranslation {
    /// zz のコマンドの表（両方の OS の既定のキー）と、上流の入力欄の割り当てから作る
    pub(super) fn new() -> Self {
        let mut table = BTreeMap::new();
        let commands = crate::shortcuts::app_command_keys(&BTreeMap::new());
        let pairs = commands
            .iter()
            .flat_map(|command| &command.keys)
            .filter_map(|key| {
                let macos = key.macos.last()?;
                Some(
                    key.linux
                        .iter()
                        .map(move |linux| (linux.as_str(), macos.as_str())),
                )
            })
            .flatten()
            .chain(UPSTREAM_INPUT_KEYS.iter().copied());
        for (linux, macos) in pairs {
            let (Ok(linux), Ok(macos)) = (
                Keystroke::parse_with_os(linux, OperatingSystem::Linux),
                Keystroke::parse_with_os(macos, OperatingSystem::Mac),
            ) else {
                continue;
            };
            // Ctrl を使わないキー（Super は macOS の Cmd と同じ修飾キー）は、直さなくても同じ
            if !linux.modifiers.control || linux.modifiers.platform {
                continue;
            }
            // 先に表にあるもの（zz のコマンドの表の前の行）を使う
            table.entry(name(&linux)).or_insert(macos);
        }
        Self(table)
    }

    /// `keystroke`（Linux のキー）を macOS で打つキー。直すものがなければ `None`
    pub(super) fn macos_key(&self, keystroke: &Keystroke) -> Option<Keystroke> {
        self.0.get(&name(keystroke)).cloned()
    }
}

/// 表を引く名前（修飾キーとキーだけ。打たれる文字は見ない）
fn name(keystroke: &Keystroke) -> String {
    keystroke.unparse(OperatingSystem::Linux)
}
