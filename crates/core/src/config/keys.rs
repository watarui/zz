//! キーの割り当ての設定（`[keys]`）: アプリのショートカットの上書き（`[keys.shortcuts]`）と、
//! `<Leader>` のあとの 1 文字で呼ぶコマンド（`[keys.leader]`）。
//!
//! キーは GPUI のキーの文字列（`ctrl-s`・`cmd-shift-p`）をそのまま書く。設定ファイルは OS ごとに 1 つなので、
//! OS に依らない書き方（macOS では Cmd、Linux では Ctrl）は持たない。ここでは「修飾キーの並び＋キーの名前」の
//! 形だけを見る（キーの名前が GPUI にあるかは、割り当てる Shell が確かめる）。

use std::collections::BTreeMap;

use crate::command::CommandId;

/// キー 1 つ（`ctrl-s`）。修飾キー（`ctrl` `alt` `shift` `fn` `cmd` `super` `win`。大文字・小文字は問わない）を
/// `-` でつないだあとにキーの名前を 1 つ書く。`ctrl--` のように末尾の `-` はキーの名前。
/// 続けて打つキー（`ctrl-k ctrl-s`）は書けない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutKey(String);

/// 修飾キーの名前（GPUI の書き方。`secondary` は OS に依る書き方なので入れない）
const MODIFIERS: &[&str] = &["ctrl", "alt", "shift", "fn", "cmd", "super", "win"];

fn is_modifier(name: &str) -> bool {
    MODIFIERS
        .iter()
        .any(|modifier| modifier.eq_ignore_ascii_case(name))
}

impl ShortcutKey {
    /// 読めなければ `None`（空・空白を含む・修飾キーでないものが前にある・キーの名前がない・修飾キーだけ）
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || text.chars().any(char::is_whitespace) {
            return None;
        }
        // 末尾の `-` は、それだけか、区切りの `-` のあとならキーの名前（`-`・`ctrl--`）
        let (modifiers, key) = match text.strip_suffix('-') {
            Some(rest) if rest.is_empty() || rest.ends_with('-') => {
                (rest.strip_suffix('-').unwrap_or(rest), "-")
            }
            _ => text.rsplit_once('-').unwrap_or(("", text)),
        };
        let modifiers_ok = modifiers.is_empty() || modifiers.split('-').all(is_modifier);
        (modifiers_ok && !key.is_empty() && !is_modifier(key)).then(|| Self(text.to_string()))
    }

    /// 書いたままの文字列（GPUI に渡し、キーの台帳に出す）
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// キーの割り当ての設定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysConfig {
    /// 利用者が割り当て直したコマンドと、そのキー（書いたコマンドだけ。そのコマンドの既定のキーはすべて外し、
    /// 代わりにこのキーを既定のキーと同じ文脈で割り当てる。空の並びなら外すだけ）
    pub shortcuts: BTreeMap<CommandId, Vec<ShortcutKey>>,
    /// `<Leader>` のあとの 1 文字と、呼ぶコマンド（既定に利用者の書いたものを重ねる。`None` は外したもの）
    pub leader: BTreeMap<char, Option<CommandId>>,
}

/// `<Leader>` のあとの 1 文字の既定の割り当て
const DEFAULT_LEADER: &[(char, CommandId)] = &[
    ('f', CommandId::GoToFile),
    ('p', CommandId::ToggleCommandPalette),
    (' ', CommandId::ToggleSearchEverywhere),
    ('/', CommandId::OpenFind),
    ('d', CommandId::CompareWithHead),
    ('k', CommandId::ShowKeys),
    ('m', CommandId::TogglePreview),
    ('?', CommandId::ToggleKeyGuide),
    ('e', CommandId::EditRecordField),
    ('h', CommandId::ToggleFieldMasking),
];

impl Default for KeysConfig {
    fn default() -> Self {
        Self {
            shortcuts: BTreeMap::new(),
            leader: DEFAULT_LEADER
                .iter()
                .map(|&(key, command)| (key, Some(command)))
                .collect(),
        }
    }
}

impl KeysConfig {
    /// `<Leader>` のあとに打つと効く文字とコマンド（文字の順。外したものは入れない）
    pub fn leader_commands(&self) -> impl Iterator<Item = (char, CommandId)> + '_ {
        self.leader
            .iter()
            .filter_map(|(&key, command)| command.map(|command| (key, command)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(text: &str) -> bool {
        ShortcutKey::parse(text).is_some()
    }

    #[test]
    fn strokes_are_modifiers_and_a_key_name() {
        for text in [
            "ctrl-s",
            "cmd-shift-p",
            "alt-enter",
            "f1",
            "a",
            "S",
            "Ctrl-S",
            "super-f",
            "fn-left",
            "win-x",
            "-",
            "ctrl--",
            "ctrl-shift--",
        ] {
            assert!(reads(text), "{text}");
        }
        assert_eq!(ShortcutKey::parse("ctrl-s").unwrap().as_str(), "ctrl-s");
    }

    #[test]
    fn unreadable_strokes() {
        for text in [
            "",
            "ctrl-",
            "ctrl",
            "shift-ctrl",
            "control-s",
            "primary-s",
            "secondary-s",
            "ctrl-k ctrl-s",
            " ctrl-s",
            "a->b",
            "ctrl-shift-",
        ] {
            assert!(!reads(text), "{text}");
        }
    }

    #[test]
    fn leader_defaults_and_removed_keys() {
        let mut keys = KeysConfig::default();
        assert_eq!(
            keys.leader_commands().collect::<Vec<_>>(),
            [
                (' ', CommandId::ToggleSearchEverywhere),
                ('/', CommandId::OpenFind),
                ('?', CommandId::ToggleKeyGuide),
                ('d', CommandId::CompareWithHead),
                ('e', CommandId::EditRecordField),
                ('f', CommandId::GoToFile),
                ('h', CommandId::ToggleFieldMasking),
                ('k', CommandId::ShowKeys),
                ('m', CommandId::TogglePreview),
                ('p', CommandId::ToggleCommandPalette),
            ]
        );
        keys.leader.insert('d', None);
        assert!(keys.leader_commands().all(|(key, _)| key != 'd'));
    }
}
