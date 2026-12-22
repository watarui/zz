//! キーの振り分け: GPUI のキーを zz-core のキー（[`KeyInput`]）に直し、本文のキーを Vim・アプリ・エディタの
//! どこへ回すかを決める。
//!
//! テキストのタブ（本文の Vim・表・プレビュー）が、ここで直したものを受け取る。それぞれが使わないキーは、
//! 渡す側が除く（Vim は [`for_vim`]、表は `table_pane/input.rs` の `table_key`）。
//! 利用者が設定で割り当てたキー（[`UserKeys`]）は、Vim より先にアプリに任せる。
//! キーをどこへ回すか（[`route`]）と、Vim に渡すキーの選り分け（[`for_vim`]）は GPUI の画面に触らない関数にして、
//! テストで確かめる。元に戻す・やり直すとして横取りするキー（[`HistoryKeys`]）は、コマンドの表から引いて渡す。

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use gpui_kit::{App, Global, KeyBinding, KeyContext, Keymap, Keystroke, OperatingSystem, Window};
use zz_core::command::CommandId;
use zz_core::config::ShortcutKey;
use zz_core::key::{Key, KeyInput, Millis, Modifier};
use zz_core::next::ModeKind;
use zz_core::next::editor::{EditingKey, Held, Os};
use zz_core::next::parse;

use crate::registry::{self, CommandRow, KeyNotation};

/// GPUI のキーを zz-core のキーに直す。直さないキー（Alt 付き・ファンクションキー・アプリのショートカットに
/// 割り当てたキー）は `None`。
///
/// 修飾キーは 1 つだけ付ける（Cmd・Ctrl・Shift の順）。Shift は文字でないキーにだけ付け、文字のキーは
/// Shift を反映した文字にする。
pub(crate) fn key_input(keystroke: &Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.alt || modifiers.function {
        return None;
    }
    let key = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        // Ctrl-Tab / Ctrl-Shift-Tab はタブの切り替えに割り当てている
        "tab" if modifiers.control => return None,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        // Shift-Delete はカットに割り当てている
        "delete" if modifiers.shift => return None,
        "delete" => Key::Delete,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "f2" => Key::F2,
        // Ctrl-6 は Ctrl-^（Vim と同じ。US 配列の Ctrl-Shift-6 と、JIS 配列の ^ のキーも）
        "6" | "^" if modifiers.control && !modifiers.platform => Key::Char('^'),
        // Vim にも表にも Ctrl-Shift-文字のキーはない。Linux ではアプリのショートカット（Ctrl-Shift-P のパレット・
        // Ctrl-Shift-F の絞り込みなど）なので、Shift を落として Ctrl-文字として取らない（Cmd も押していれば
        // Cmd のキーとして直す）
        _ if modifiers.control && modifiers.shift && !modifiers.platform => return None,
        key => {
            // Ctrl・Cmd 付きは修飾なしの文字（Ctrl-R なら r）、それ以外は Shift を反映した文字
            let text = if modifiers.control || modifiers.platform {
                key
            } else {
                keystroke.key_char.as_deref()?
            };
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Key::Char(ch),
                _ => return None,
            }
        }
    };
    let modifier = if modifiers.platform {
        Modifier::Primary
    } else if modifiers.control {
        Modifier::Control
    } else if modifiers.shift && !matches!(key, Key::Char(_)) {
        Modifier::Shift
    } else {
        Modifier::None
    };
    Some(KeyInput { key, modifier, at })
}

/// GPUI のキーを、Core の編集のキーの表（[`EditingKey::of`]）で、動いている OS の操作に直す（テキストのタブが、Vim が
/// 受けなかったキーと Vim に渡らないキーに使う）。表にないキーと、表が使わない修飾キーの組（Fn・3 つ以上の組など）は
/// `None`
pub(crate) fn editing_key(keystroke: &Keystroke) -> Option<EditingKey> {
    let modifiers = keystroke.modifiers;
    if modifiers.function {
        return None;
    }
    let held = match (
        modifiers.control,
        modifiers.alt,
        modifiers.platform,
        modifiers.shift,
    ) {
        (false, false, false, false) => Held::Nothing,
        (false, false, false, true) => Held::Shift,
        (true, false, false, false) => Held::Control,
        (true, false, false, true) => Held::ControlShift,
        (false, true, false, false) => Held::Alt,
        (false, true, false, true) => Held::AltShift,
        (false, false, true, false) => Held::Command,
        (false, false, true, true) => Held::CommandShift,
        _ => return None,
    };
    let key = match keystroke.key.as_str() {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        name => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Key::Char(ch),
                _ => return None,
            }
        }
    };
    let os = if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Linux
    };
    EditingKey::of(os, key, held)
}

/// 利用者が設定の `[keys.shortcuts]` で割り当てたキー（`shortcuts` が割り当てるときに置く）。
/// 今の文脈で効くものは、Vim のモードの中でも Vim より先にアプリが受ける
pub(crate) struct UserKeys(Keymap);

impl Global for UserKeys {}

impl UserKeys {
    #[must_use]
    pub(crate) fn new(bindings: Vec<KeyBinding>) -> Self {
        Self(Keymap::new(bindings))
    }

    /// `keystroke` が、`contexts`（外からフォーカスのある所までの文脈）で効く利用者のキーか
    /// （GPUI がキーから割り当てを引くのと同じ決め方）
    pub(crate) fn takes(&self, keystroke: &Keystroke, contexts: &[KeyContext]) -> bool {
        !self
            .0
            .bindings_for_input(std::slice::from_ref(keystroke), contexts)
            .0
            .is_empty()
    }
}

/// 共通のキー（[`key_input`]）のうち、Vim に渡すもの。渡さないキーは `None`（エディタやアプリに任せる）。
///
/// - `PageDown` / `PageUp` は修飾キーなしだけ渡す（Vim の入口が Ctrl-F / Ctrl-B として読む）
/// - Delete は Insert モードで修飾キーなしだけ渡す（Vim が消して、`.` で繰り返せるよう覚える）。ほかのモードでは
///   Home・End・F2（表のためのキー）と同じく渡さない
/// - Tab は修飾キーなしと Shift だけ渡す（Shift-Tab は Insert モードのリストの項目の行だけ Vim が受け、ほかは
///   受け取らずにエディタの字下げを戻すのに任せる）
/// - Shift は矢印と Tab にだけ残す（範囲を選ぶ・字下げを戻す）。Shift-Enter などは Shift を落とす
pub(crate) fn for_vim(input: KeyInput, mode: ModeKind) -> Option<KeyInput> {
    match (input.key, input.modifier) {
        (Key::PageDown | Key::PageUp, Modifier::None) => Some(input),
        (Key::Delete, Modifier::None) if mode == ModeKind::Insert => Some(input),
        (Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::F2, _)
        | (Key::Tab, Modifier::Control | Modifier::Primary) => None,
        (Key::Escape | Key::Enter | Key::Backspace, Modifier::Shift) => Some(KeyInput {
            modifier: Modifier::None,
            ..input
        }),
        _ => Some(input),
    }
}

/// ほかのキーの別名の Ctrl と文字（Core の [`parse::alias`]。`Ctrl-H` は Backspace、Normal・Visual の
/// `Ctrl-N` は下の矢印など）なら、読み替えた先のキー。`typing` は、文字を打つモード（Insert・置換）か
pub(crate) fn alias_of(input: KeyInput, typing: bool) -> Option<Key> {
    match (input.key, input.modifier) {
        (Key::Char(ch), Modifier::Control) if typing => parse::typing_alias(ch),
        (Key::Char(ch), Modifier::Control) => parse::alias(ch, None),
        _ => None,
    }
}

/// 別名のキーを Vim に渡すか。今の文脈で割り当て（アプリのコマンドなど）があるキー（`app_binds`）は
/// 渡さず、今までどおりそちらに任せる（Linux の Ctrl-H の置換（どのモードでも）・Ctrl-P のファイルの検索）。
/// 別名でないキーは、割り当てがあっても Vim が先（[`route`]）
pub(crate) fn vim_takes_alias(alias: Option<Key>, app_binds: bool) -> bool {
    alias.is_none() || !app_binds
}

/// 今の文脈（外からフォーカスのある所まで）で、`keystroke` に割り当て（アプリのコマンドなど）があるか
/// （GPUI がキーから割り当てを引くのと同じ決め方）。読み替えた先のキー（`alias`）と同じ Action の割り当ては
/// 数えない: macOS の入力欄の Emacs 風の Ctrl-H は Backspace キーと同じ Action なので、Vim の Backspace に回す
/// （置換モードで元の字に戻る・字下げの中で Backspace キーと同じに消す）
pub(crate) fn app_binds(keystroke: &Keystroke, alias: Key, window: &Window, cx: &App) -> bool {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let stack = window.context_stack();
    let (bindings, _) = keymap.bindings_for_input(std::slice::from_ref(keystroke), &stack);
    let same = alias_keystroke(alias).map_or_default(|target| {
        keymap
            .bindings_for_input(std::slice::from_ref(&target), &stack)
            .0
    });
    bindings.iter().any(|binding| {
        !same
            .iter()
            .any(|target| target.action().partial_eq(binding.action()))
    })
}

/// 読み替えた先のキーを、修飾なしで打ったときのキー
fn alias_keystroke(alias: Key) -> Option<Keystroke> {
    let name = match alias {
        Key::Backspace => "backspace",
        Key::Enter => "enter",
        Key::Tab => "tab",
        Key::Up => "up",
        Key::Down => "down",
        _ => return None,
    };
    Keystroke::parse(name).ok()
}

/// 本文にフォーカスがあるときのキーの回し先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyRoute {
    /// 横取りしない（受け取った側が、編集のキーや打った文字として当てるか、アプリのショートカットに任せる）
    Pass,
    /// 選択を外す
    Deselect,
    /// Vim を使わないときの Enter・Tab・Shift-Tab。リストの項目の行なら続ける・字下げを変え、でなければエディタに任せる
    List(KeyInput),
    /// Core の履歴で元に戻す / やり直す
    Undo,
    Redo,
    /// Vim に渡す
    Vim(KeyInput),
}

/// アプリのショートカットの修飾キーか（macOS は Cmd、Linux は Ctrl）。表のキーの書き方の `Primary` も、本文の
/// 横取りではこれで読む（[`HistoryKey::Primary`]）
fn is_primary(modifiers: gpui_kit::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

/// 本文で、元に戻す・やり直すとして横取りするキー（[`route`] が見る。Vim のどのモードでも、Vim を使わないときも
/// Core の履歴で当てるため）。
///
/// コマンドの表（[`registry`]）の「元に戻す」「やり直す」の行の既定のキーから作る（キーを書いてあるのは表だけ）。
/// 行のキーを割り当てる文脈（表表示・入力欄）は見ない: 本文はどちらの文脈でもないが、ここで横取りする。
/// 設定の `[keys.shortcuts]` で割り当て直したコマンドは、既定のキーの代わりに利用者のキーを横取りする
/// （空の並びなら横取りしない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoryKeys {
    undo: Vec<HistoryKey>,
    redo: Vec<HistoryKey>,
}

/// 横取りするキー 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
enum HistoryKey {
    /// 表の既定のキー（書き方 `Primary`）: アプリのショートカットの修飾キー（[`is_primary`]）があり、Shift・Alt と
    /// キーの名前が書いたとおり
    Primary(Keystroke),
    /// 設定で割り当て直したキー: 修飾キーもキーの名前も書いたとおり
    Exact(Keystroke),
}

impl HistoryKey {
    /// 表の既定のキー。読めるのはアプリのショートカットの修飾キーの書き方だけ（ほかの書き方をその OS のキーに
    /// するのは上の層の `shortcuts` で、ここからは使えない。元に戻す・やり直すの行がほかの書き方になれば、
    /// テストの `every_key_of_the_undo_and_redo_rows_is_intercepted` が落ちる）
    fn of_default(keys: KeyNotation) -> Option<Self> {
        match keys {
            KeyNotation::Primary(keys) => Keystroke::parse(keys).ok().map(Self::Primary),
            KeyNotation::Exact(_)
            | KeyNotation::ViewToggle(_)
            | KeyNotation::PerOs { .. }
            | KeyNotation::MacOs(_)
            | KeyNotation::Linux(_) => None,
        }
    }

    /// 設定で割り当て直したキー（GPUI の読めないキーは `None`。割り当てるときに `shortcuts` がログに書く）
    fn of_shortcut(key: &ShortcutKey) -> Option<Self> {
        let os = if cfg!(target_os = "macos") {
            OperatingSystem::Mac
        } else {
            OperatingSystem::Linux
        };
        Keystroke::parse_with_os(key.as_str(), os)
            .ok()
            .map(Self::Exact)
    }

    fn takes(&self, keystroke: &Keystroke) -> bool {
        let modifiers = keystroke.modifiers;
        match self {
            Self::Primary(written) => {
                is_primary(modifiers)
                    && modifiers.shift == written.modifiers.shift
                    && modifiers.alt == written.modifiers.alt
                    && keystroke.key == written.key
            }
            Self::Exact(written) => modifiers == written.modifiers && keystroke.key == written.key,
        }
    }
}

impl HistoryKeys {
    /// 表 `commands` の「元に戻す」「やり直す」の行の既定のキー（同じキーは 1 つにまとめる）
    fn of_table(commands: &[CommandRow]) -> Self {
        let keys = |id: CommandId| {
            let mut keys: Vec<HistoryKey> = Vec::new();
            let written = commands
                .iter()
                .filter(|command| command.id == id)
                .flat_map(|command| &command.keys)
                .filter_map(|key| HistoryKey::of_default(key.keys));
            for key in written {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            keys
        };
        Self {
            undo: keys(CommandId::Undo),
            redo: keys(CommandId::Redo),
        }
    }

    /// コマンドの表の既定のキー（表を引くのは初めの 1 回だけ。キーを打つたびには組み立てない）
    fn defaults() -> &'static Self {
        static DEFAULTS: OnceLock<HistoryKeys> = OnceLock::new();
        DEFAULTS.get_or_init(|| Self::of_table(&registry::commands()))
    }

    /// 既定のキーに、設定の `[keys.shortcuts]` で割り当て直したものを重ねる（元に戻す・やり直すを割り当て直して
    /// いなければ、既定のキーを借りる）
    pub(crate) fn with_shortcuts(
        shortcuts: &BTreeMap<CommandId, Vec<ShortcutKey>>,
    ) -> Cow<'static, Self> {
        let defaults = Self::defaults();
        let given = |id| {
            shortcuts.get(&id).map(|keys| {
                keys.iter()
                    .filter_map(HistoryKey::of_shortcut)
                    .collect::<Vec<_>>()
            })
        };
        match (given(CommandId::Undo), given(CommandId::Redo)) {
            (None, None) => Cow::Borrowed(defaults),
            (undo, redo) => Cow::Owned(Self {
                undo: undo.unwrap_or_else(|| defaults.undo.clone()),
                redo: redo.unwrap_or_else(|| defaults.redo.clone()),
            }),
        }
    }

    /// 元に戻す・やり直すのキーなら、その回し先
    fn route(&self, keystroke: &Keystroke) -> Option<KeyRoute> {
        let takes = |keys: &[HistoryKey]| keys.iter().any(|key| key.takes(keystroke));
        if takes(&self.undo) {
            Some(KeyRoute::Undo)
        } else if takes(&self.redo) {
            Some(KeyRoute::Redo)
        } else {
            None
        }
    }
}

/// 文字として入るキーか（修飾キーなし、または Shift だけで印字できる文字を打つ）。文字を打てるモードでは、テキストの
/// タブはこのキーを IME の受け口に任せ、確定した文字として受ける。改行・タブなどの制御文字は文字として入れず、
/// 修飾キーとの組み合わせはショートカットに任せる（macOS の Option との組み合わせで打つ記号も、ショートカットの
/// ことがあるので含めない）
pub(crate) fn types_text(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    let shortcut = modifiers.control || modifiers.alt || modifiers.platform || modifiers.function;
    !shortcut
        && keystroke
            .key_char
            .as_deref()
            .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

/// キーをどこへ回すかを決める。
///
/// - 元に戻す / やり直す（`history` のキー。既定はアプリのショートカットの修飾キーと Z・Shift-Z）: Vim を使うときも
///   使わないときも、どのモードでも Core の履歴で当てる（Linux の Ctrl-Shift-Z もやり直す）
/// - Vim OFF（`vim` が `None`）: 普通のエディタとして、Esc で選択を外すだけ。Enter・Tab・Shift-Tab は、先にリストの
///   項目かを見る
/// - Vim ON: Vim のキーに直せるものを Vim に渡す
pub(crate) fn route(
    keystroke: &Keystroke,
    vim: Option<ModeKind>,
    has_selection: bool,
    at: Millis,
    history: &HistoryKeys,
) -> KeyRoute {
    let modifiers = keystroke.modifiers;
    // 読み取り専用なら、元に戻す / やり直すは `undo_or_redo` が止める
    if let Some(route) = history.route(keystroke) {
        return route;
    }
    let Some(mode) = vim else {
        let deselects = keystroke.key == "escape" && !modifiers.modified() && has_selection;
        if deselects {
            return KeyRoute::Deselect;
        }
        return key_input(keystroke, at)
            .filter(|input| {
                matches!(
                    (input.key, input.modifier),
                    (Key::Enter | Key::Tab, Modifier::None) | (Key::Tab, Modifier::Shift)
                )
            })
            .map_or(KeyRoute::Pass, KeyRoute::List);
    };
    key_input(keystroke, at)
        .and_then(|input| for_vim(input, mode))
        .map_or(KeyRoute::Pass, KeyRoute::Vim)
}

/// Enter の別名の Ctrl と文字か。Vim のコマンドライン（パレットの `:`・検索バーで打つ `/` `?` も）は、打つモードと
/// 同じく読み替える（Core の [`parse::typing_alias`]。`Ctrl-J` `Ctrl-M`）
pub(crate) fn is_enter_alias(keystroke: &Keystroke) -> bool {
    matches!(
        key_input(keystroke, Millis(0)),
        Some(KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            ..
        }) if parse::typing_alias(ch) == Some(Key::Enter)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{Basis, DefaultKey};
    use crate::test_support::primary;

    /// Vim に渡るキー
    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0))
            .and_then(|input| for_vim(input, ModeKind::Normal))
            .map(|input| (input.key, input.modifier))
    }

    /// Ctrl-Shift-文字はアプリのショートカット（Linux の Ctrl-Shift-P のパレットなど）。Ctrl-文字は Vim に渡す
    #[test]
    fn ctrl_shift_letters_are_left_to_app_shortcuts() {
        assert_eq!(input("ctrl-shift-p"), None);
        assert_eq!(input("ctrl-shift-s"), None);
        assert_eq!(input("ctrl-r"), Some((Key::Char('r'), Modifier::Control)));
    }

    /// ほかのキーの別名の Ctrl と文字は、今の文脈に割り当てがあればアプリに任せ、なければ Vim に渡す。別名でない
    /// キー（`Ctrl-F` など）は、割り当てがあっても Vim が先
    #[test]
    fn alias_keys_give_way_to_bound_shortcuts() {
        let alias = |keys: &'static str, typing| {
            let keystroke = Keystroke::parse(keys).unwrap();
            let input = key_input(&keystroke, Millis(0))
                .and_then(|input| for_vim(input, ModeKind::Normal))
                .unwrap();
            alias_of(input, typing)
        };
        assert_eq!(alias("ctrl-h", false), Some(Key::Backspace));
        assert_eq!(alias("ctrl-p", false), Some(Key::Up));
        assert_eq!(alias("ctrl-n", true), None);
        assert_eq!(alias("ctrl-i", true), Some(Key::Tab));
        assert_eq!(alias("ctrl-f", false), None);
        assert_eq!(alias("ctrl-v", true), None);
        assert_eq!(alias("backspace", true), None);
        for (keys, app_binds, to_vim) in [
            ("ctrl-h", true, false),
            ("ctrl-h", false, true),
            ("ctrl-f", true, true),
            ("ctrl-f", false, true),
        ] {
            assert_eq!(
                vim_takes_alias(alias(keys, false), app_binds),
                to_vim,
                "{keys} {app_binds}"
            );
        }
    }

    #[test]
    fn arrows_pass_shift() {
        assert_eq!(input("left"), Some((Key::Left, Modifier::None)));
        assert_eq!(input("shift-left"), Some((Key::Left, Modifier::Shift)));
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::None)));
    }

    /// Tab は Vim に渡す（Insert モードの `smarttab`）。Shift-Tab も渡す（Vim はリストの項目の行だけ受け取る）。
    /// Ctrl-Tab は渡さない
    #[test]
    fn plain_and_shift_tab_go_to_vim() {
        assert_eq!(input("tab"), Some((Key::Tab, Modifier::None)));
        assert_eq!(input("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(input("ctrl-tab"), None);
    }

    /// `PageDown` / `PageUp` はそのまま渡す（`Ctrl-F` / `Ctrl-B` に読み替えるのは Vim の入口）。修飾キーが付いていれば渡さない
    #[test]
    fn page_keys_go_to_vim_without_modifiers() {
        assert_eq!(input("pagedown"), Some((Key::PageDown, Modifier::None)));
        assert_eq!(input("pageup"), Some((Key::PageUp, Modifier::None)));
        assert_eq!(input("shift-pagedown"), None);
        assert_eq!(input("ctrl-pageup"), None);
    }

    /// 表のためのキーは Vim に渡さない（エディタに任せる）
    #[test]
    fn keys_used_only_by_the_table_are_not_passed() {
        for keys in ["delete", "home", "end", "f2", "shift-home", "ctrl-delete"] {
            assert_eq!(input(keys), None, "{keys}");
        }
    }

    /// Insert モードの修飾キーなしの Delete だけは Vim に渡す（Vim が消して、`.` で繰り返せるよう覚える）
    #[test]
    fn delete_is_passed_only_in_insert_mode() {
        let delete = |keys: &'static str, mode| {
            let keystroke = Keystroke::parse(keys).unwrap();
            key_input(&keystroke, Millis(0))
                .and_then(|input| for_vim(input, mode))
                .map(|input| (input.key, input.modifier))
        };
        assert_eq!(
            delete("delete", ModeKind::Insert),
            Some((Key::Delete, Modifier::None))
        );
        assert_eq!(delete("ctrl-delete", ModeKind::Insert), None);
        assert_eq!(delete("delete", ModeKind::Replace), None);
        assert_eq!(delete("delete", ModeKind::Visual), None);
    }

    #[test]
    fn keys_bound_to_copy_paste_are_not_passed() {
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
        assert_eq!(input("alt-x"), None);
    }

    /// 本物のキーと同じく、打つ文字（`key_char`）を付けたキー
    fn typed(keys: &'static str) -> Keystroke {
        Keystroke::parse(keys).unwrap().with_simulated_ime()
    }

    #[test]
    fn only_printable_characters_count_as_typing() {
        for keys in ["x", "shift-x", "space", "1", "shift-/"] {
            assert!(types_text(&typed(keys)), "{keys}");
        }
        for keys in [
            "enter",
            "tab",
            "backspace",
            "escape",
            "left",
            "ctrl-x",
            "cmd-v",
            "f5",
        ] {
            assert!(!types_text(&typed(keys)), "{keys}");
        }
        // macOS の Option との組み合わせ（記号が付いても、ショートカットに任せる）
        let mut option = typed("alt-x");
        option.key_char = Some("≈".to_string());
        assert!(!types_text(&option));
    }

    fn routed(keys: &'static str, vim: Option<ModeKind>, has_selection: bool) -> KeyRoute {
        let keystroke = Keystroke::parse(keys).unwrap();
        route(
            &keystroke,
            vim,
            has_selection,
            Millis(0),
            HistoryKeys::defaults(),
        )
    }

    /// 元に戻す・やり直すのキーを `history` にしたときの回し先（選択なし）
    fn routed_with(history: &HistoryKeys, keys: &str, vim: Option<ModeKind>) -> KeyRoute {
        let os = if cfg!(target_os = "macos") {
            OperatingSystem::Mac
        } else {
            OperatingSystem::Linux
        };
        let keystroke = Keystroke::parse_with_os(keys, os).unwrap();
        route(&keystroke, vim, false, Millis(0), history)
    }

    #[test]
    fn without_vim_only_escape_with_selection_is_taken() {
        assert_eq!(routed("escape", None, true), KeyRoute::Deselect);
        assert_eq!(routed("escape", None, false), KeyRoute::Pass);
        assert_eq!(routed("shift-escape", None, true), KeyRoute::Pass);
        assert_eq!(routed("j", None, true), KeyRoute::Pass);
    }

    /// Vim を使わないとき、Enter・Tab・Shift-Tab は先にリストの項目かを見る（ほかの修飾キーとの組み合わせは見ない）
    #[test]
    fn without_vim_enter_and_tabs_are_offered_to_lists() {
        let list = |key, modifier| {
            KeyRoute::List(KeyInput {
                key,
                modifier,
                at: Millis(0),
            })
        };
        assert_eq!(
            routed("enter", None, false),
            list(Key::Enter, Modifier::None)
        );
        assert_eq!(routed("tab", None, true), list(Key::Tab, Modifier::None));
        assert_eq!(
            routed("shift-tab", None, false),
            list(Key::Tab, Modifier::Shift)
        );
        for keys in [
            "shift-enter",
            "ctrl-enter",
            "cmd-enter",
            "ctrl-tab",
            "alt-tab",
        ] {
            assert_eq!(routed(keys, None, false), KeyRoute::Pass, "{keys}");
        }
    }

    #[test]
    fn with_vim_keys_go_to_vim() {
        let normal = Some(ModeKind::Normal);
        let key = KeyInput {
            key: Key::Char('r'),
            modifier: Modifier::Control,
            at: Millis(0),
        };
        assert_eq!(routed("ctrl-r", normal, false), KeyRoute::Vim(key));
        let escape = KeyInput::plain(Key::Escape, Millis(0));
        assert_eq!(routed("escape", normal, true), KeyRoute::Vim(escape));
        // Vim のキーに直せないものは横取りしない
        assert_eq!(routed("alt-x", normal, false), KeyRoute::Pass);
        assert_eq!(routed("f5", normal, false), KeyRoute::Pass);
    }

    /// 元に戻す / やり直すのショートカットは、どのモードでも（Vim を使わないときも）Core の履歴で当てる
    /// （Linux の Ctrl-Shift-Z も、Insert モードや Vim なしでやり直す）
    #[test]
    fn undo_and_redo_shortcuts_go_to_the_history_in_every_mode() {
        // アプリのショートカットの修飾キー（Linux は Ctrl）
        let undo = if cfg!(target_os = "macos") {
            "cmd-z"
        } else {
            "ctrl-z"
        };
        let redo = if cfg!(target_os = "macos") {
            "cmd-shift-z"
        } else {
            "ctrl-shift-z"
        };
        let modes = [
            Some(ModeKind::Normal),
            Some(ModeKind::Visual),
            Some(ModeKind::Insert),
            Some(ModeKind::Replace),
            None,
        ];
        for mode in modes {
            assert_eq!(routed(undo, mode, false), KeyRoute::Undo, "{mode:?}");
            assert_eq!(routed(redo, mode, true), KeyRoute::Redo, "{mode:?}");
        }
    }

    /// 横取りするキーは表の行から引く: 「元に戻す」「やり直す」の行のキーを変えると、横取りするキーも変わる
    /// （Z を直に書いた横取りに戻すと落ちる）
    #[test]
    fn the_intercepted_keys_follow_the_undo_and_redo_rows() {
        let mut commands = registry::commands();
        for command in &mut commands {
            let keys = match command.id {
                CommandId::Undo => KeyNotation::Primary("y"),
                CommandId::Redo => KeyNotation::Primary("alt-y"),
                _ => continue,
            };
            command.keys = vec![DefaultKey {
                contexts: &[Some("Table")],
                keys,
                basis: Basis::Common,
            }];
        }
        let history = HistoryKeys::of_table(&commands);
        for mode in [Some(ModeKind::Normal), Some(ModeKind::Insert), None] {
            assert_eq!(
                routed_with(&history, &primary("y"), mode),
                KeyRoute::Undo,
                "{mode:?}"
            );
            assert_eq!(
                routed_with(&history, &primary("alt-y"), mode),
                KeyRoute::Redo,
                "{mode:?}"
            );
            for keys in [primary("z"), primary("shift-z")] {
                let to = routed_with(&history, &keys, mode);
                assert!(
                    !matches!(to, KeyRoute::Undo | KeyRoute::Redo),
                    "{keys} {mode:?}"
                );
            }
        }
    }

    /// 表の「元に戻す」「やり直す」の行のキーは、どれも横取りが読める書き方（アプリのショートカットの修飾キー）。
    /// Vim を切っているテキストのタブの本文の文脈のキー（Linux の Ctrl-Y）は除く: Vim を使うときは Vim のキーなので
    /// 横取りせず、Vim を切っているときはアプリのショートカットとして届く
    #[test]
    fn every_key_of_the_undo_and_redo_rows_is_intercepted() {
        let mut rows = 0;
        for command in registry::commands() {
            if !matches!(command.id, CommandId::Undo | CommandId::Redo) {
                continue;
            }
            rows += 1;
            let text_without_vim: &[Option<&str>] =
                &[Some(crate::actions::TEXT_WITHOUT_VIM_CONTEXT)];
            for key in command
                .keys
                .iter()
                .filter(|key| key.contexts != text_without_vim)
            {
                assert!(
                    HistoryKey::of_default(key.keys).is_some(),
                    "{:?} {:?}",
                    command.id,
                    key.keys
                );
            }
        }
        assert_eq!(rows, 2);
        // やり直すの行は同じキーを表表示と入力欄に割り当てるので、横取りするキーは 1 つにまとまる
        let defaults = HistoryKeys::defaults();
        assert_eq!((defaults.undo.len(), defaults.redo.len()), (1, 1));
    }

    /// 設定の `[keys.shortcuts]` で割り当て直すと、既定のキーの代わりに、書いたとおりのキーを横取りする
    /// （割り当て直していないほうは既定のまま。空の並びなら横取りしない）
    #[test]
    fn keys_given_in_settings_replace_the_intercepted_keys() {
        let stroke = |key| ShortcutKey::parse(key).unwrap();
        let undo_on_f5 = BTreeMap::from([(CommandId::Undo, vec![stroke("f5")])]);
        let history = HistoryKeys::with_shortcuts(&undo_on_f5);
        for mode in [Some(ModeKind::Normal), Some(ModeKind::Insert), None] {
            assert_eq!(
                routed_with(&history, "f5", mode),
                KeyRoute::Undo,
                "{mode:?}"
            );
            assert_ne!(
                routed_with(&history, &primary("z"), mode),
                KeyRoute::Undo,
                "{mode:?}"
            );
            assert_eq!(
                routed_with(&history, &primary("shift-z"), mode),
                KeyRoute::Redo,
                "{mode:?}"
            );
        }
        // 修飾キーも書いたとおりに比べる
        assert_ne!(routed_with(&history, "shift-f5", None), KeyRoute::Undo);
        let no_redo = BTreeMap::from([(CommandId::Redo, Vec::new())]);
        let history = HistoryKeys::with_shortcuts(&no_redo);
        assert_ne!(
            routed_with(&history, &primary("shift-z"), None),
            KeyRoute::Redo
        );
        assert_eq!(routed_with(&history, &primary("z"), None), KeyRoute::Undo);
        // ほかのコマンドだけを割り当て直したなら、既定のキーを借りる
        let others = BTreeMap::from([(CommandId::Save, vec![stroke("f2")])]);
        assert!(matches!(
            HistoryKeys::with_shortcuts(&others),
            Cow::Borrowed(_)
        ));
    }

    /// Ctrl-A は、どの OS でも Vim に渡す（Normal・Visual で数を足す。Linux の全選択は右クリックのメニューから）。
    /// Vim を使わないときはエディタやアプリに任せる
    #[test]
    fn control_a_goes_to_vim_on_every_os() {
        let control_a = KeyRoute::Vim(KeyInput {
            key: Key::Char('a'),
            modifier: Modifier::Control,
            at: Millis(0),
        });
        for mode in [ModeKind::Normal, ModeKind::Visual] {
            assert_eq!(routed("ctrl-a", Some(mode), false), control_a, "{mode:?}");
        }
        assert_eq!(routed("ctrl-a", None, false), KeyRoute::Pass);
    }
    fn converted(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0)).map(|input| (input.key, input.modifier))
    }

    /// 修飾キーは 1 つだけ。Cmd が付いていれば Cmd（Shift と Ctrl は落とす）
    #[test]
    fn platform_wins_over_other_modifiers() {
        assert_eq!(
            converted("cmd-c"),
            Some((Key::Char('c'), Modifier::Primary))
        );
        assert_eq!(
            converted("cmd-shift-z"),
            Some((Key::Char('z'), Modifier::Primary))
        );
        assert_eq!(
            converted("cmd-ctrl-shift-x"),
            Some((Key::Char('x'), Modifier::Primary))
        );
        assert_eq!(converted("cmd-left"), Some((Key::Left, Modifier::Primary)));
        assert_eq!(
            converted("ctrl-shift-left"),
            Some((Key::Left, Modifier::Control))
        );
    }

    /// Shift は文字でないキーにだけ付く
    #[test]
    fn shift_is_kept_only_on_non_character_keys() {
        assert_eq!(converted("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(
            converted("shift-enter"),
            Some((Key::Enter, Modifier::Shift))
        );
        assert_eq!(converted("shift-home"), Some((Key::Home, Modifier::Shift)));
        let mut shift_x = Keystroke::parse("shift-x").unwrap();
        shift_x.key_char = Some("X".to_string());
        let typed = key_input(&shift_x, Millis(0)).map(|input| (input.key, input.modifier));
        assert_eq!(typed, Some((Key::Char('X'), Modifier::None)));
    }

    /// 編集のキーは、押していた修飾キーの組で Core の表を引く（Fn と、表が使わない組は引かない）
    #[test]
    fn editing_keys_are_looked_up_with_the_held_modifiers() {
        use zz_core::next::editor::EditingMotion;
        let of = |keys: &'static str| editing_key(&Keystroke::parse(keys).unwrap());
        assert_eq!(
            of("shift-left"),
            Some(EditingKey::Select(EditingMotion::Left))
        );
        assert_eq!(of("home"), Some(EditingKey::Move(EditingMotion::LineStart)));
        assert_eq!(of("shift-tab"), Some(EditingKey::Outdent));
        assert_eq!(of("ctrl-alt-shift-left"), None);
        assert_eq!(of("x"), None);
        let mut function_left = Keystroke::parse("left").unwrap();
        function_left.modifiers.function = true;
        assert_eq!(editing_key(&function_left), None);
    }

    /// macOS では macOS の表（Option で語ごと、Cmd で行の端）を引く
    #[cfg(target_os = "macos")]
    #[test]
    fn editing_keys_come_from_the_mac_os_table() {
        use zz_core::next::editor::{EditingMotion, Erasure};
        let of = |keys: &'static str| editing_key(&Keystroke::parse(keys).unwrap());
        assert_eq!(
            of("alt-left"),
            Some(EditingKey::Move(EditingMotion::WordStart))
        );
        assert_eq!(
            of("cmd-backspace"),
            Some(EditingKey::Erase(Erasure::LineStart))
        );
        assert_eq!(
            of("ctrl-shift-e"),
            Some(EditingKey::Select(EditingMotion::LineEnd))
        );
        assert_eq!(of("ctrl-left"), None);
    }

    /// Linux では Linux の表（Ctrl で語ごととテキストの端）を引く
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn editing_keys_come_from_the_linux_table() {
        use zz_core::next::editor::{EditingMotion, Erasure};
        let of = |keys: &'static str| editing_key(&Keystroke::parse(keys).unwrap());
        assert_eq!(
            of("ctrl-left"),
            Some(EditingKey::Move(EditingMotion::WordStart))
        );
        assert_eq!(
            of("ctrl-backspace"),
            Some(EditingKey::Erase(Erasure::PreviousWord))
        );
        assert_eq!(
            of("ctrl-shift-end"),
            Some(EditingKey::Select(EditingMotion::TextEnd))
        );
        assert_eq!(of("alt-left"), None);
    }

    /// Ctrl-6 は Ctrl-^（Shift を押していても、^ のキーでも）。Cmd-6 はタブを選ぶショートカットのまま
    #[test]
    fn ctrl_6_is_ctrl_caret() {
        let caret = Some((Key::Char('^'), Modifier::Control));
        assert_eq!(converted("ctrl-6"), caret);
        assert_eq!(converted("ctrl-shift-6"), caret);
        assert_eq!(converted("ctrl-^"), caret);
        assert_eq!(
            converted("cmd-6"),
            Some((Key::Char('6'), Modifier::Primary))
        );
    }

    /// 表のためのキー（Delete・Home・End・PageUp・PageDown・F2）もそのまま直す（Vim に渡すかは `for_vim` が決める）
    #[test]
    fn keys_used_only_by_the_table_are_kept() {
        assert_eq!(converted("delete"), Some((Key::Delete, Modifier::None)));
        assert_eq!(converted("end"), Some((Key::End, Modifier::None)));
        assert_eq!(converted("pageup"), Some((Key::PageUp, Modifier::None)));
        assert_eq!(
            converted("ctrl-pagedown"),
            Some((Key::PageDown, Modifier::Control))
        );
        assert_eq!(converted("f2"), Some((Key::F2, Modifier::None)));
        assert_eq!(converted("f5"), None);
    }

    /// アプリのショートカットに割り当てたキーは直さない
    #[test]
    fn keys_bound_to_app_shortcuts_are_not_converted() {
        assert_eq!(converted("ctrl-tab"), None);
        assert_eq!(converted("ctrl-shift-tab"), None);
        assert_eq!(converted("shift-delete"), None);
        assert_eq!(converted("ctrl-shift-p"), None);
        assert_eq!(converted("ctrl-insert"), None);
        assert_eq!(converted("alt-x"), None);
    }
}
