//! Vim のキーの横取り。
//!
//! エディタコンポーネントより先にキーを受け取り（`intercept_keystrokes`）、[`KeyInput`] に直して Vim の状態機械に渡す
//! （渡したあと、返った依頼を当てるのは `vim_effects`）。表表示のときは表に回す（`table_key`）。
//! 利用者が設定で割り当てたキー（[`UserKeys`]）は、その前に横取りをやめてアプリに任せる。
//! キーをどこへ回すか（[`route`]）と、Vim に渡すキーの選り分け（[`for_vim`]）は GPUI の画面に触らない関数にして、
//! テストで確かめる。

use gpui_kit::{
    App, Context, Focusable as _, Global, KeyBinding, KeyContext, Keymap, Keystroke,
    KeystrokeEvent, Window,
};
use zz_core::app::document::Verdict;
use zz_core::key::{Key, KeyInput, Millis, Modifier, VimKey};
use zz_core::pattern::Direction;
use zz_core::text::TextSource as _;
use zz_core::transform::lists::{Around, Lists};
use zz_core::vim::keymap::{self, Bound, KeyCommand};
use zz_core::vim::{Event, ModeKind, Place};

use super::DocumentView;
use super::edit_history::UndoDirection;
use super::editor::TextChange;
use super::key_input::key_input;
use crate::rope_text::RopeText;

/// 利用者が設定の `[keys.shortcuts]` で割り当てたキー（`shortcuts` が割り当てるときに置く）。
/// 今の文脈で効くものは、Vim のモードの中でも Vim より先にアプリが受ける
pub struct UserKeys(Keymap);

impl Global for UserKeys {}

impl UserKeys {
    #[must_use]
    pub fn new(bindings: Vec<KeyBinding>) -> Self {
        Self(Keymap::new(bindings))
    }

    /// `keystroke` が、`contexts`（外からフォーカスのある所までの文脈）で効く利用者のキーか
    /// （GPUI がキーから割り当てを引くのと同じ決め方）
    fn takes(&self, keystroke: &Keystroke, contexts: &[KeyContext]) -> bool {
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
/// - Delete・Home・End・F2（表のためのキー）は渡さない
/// - Tab は修飾キーなしと Shift だけ渡す（Shift-Tab は Insert モードのリストの項目の行だけ Vim が受け、ほかは
///   受け取らずにエディタの字下げを戻すのに任せる）
/// - Shift は矢印と Tab にだけ残す（範囲を選ぶ・字下げを戻す）。Shift-Enter などは Shift を落とす
fn for_vim(input: KeyInput) -> Option<KeyInput> {
    match (input.key, input.modifier) {
        (Key::PageDown | Key::PageUp, Modifier::None) => Some(input),
        (Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::F2, _)
        | (Key::Tab, Modifier::Control | Modifier::Primary) => None,
        (Key::Escape | Key::Enter | Key::Backspace, Modifier::Shift) => Some(KeyInput {
            modifier: Modifier::None,
            ..input
        }),
        _ => Some(input),
    }
}

/// 本文にフォーカスがあるときのキーの回し先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyRoute {
    /// 横取りしない（エディタコンポーネントやアプリのショートカットに任せる）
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

/// アプリのショートカットの修飾キーか（macOS は Cmd、Linux は Ctrl。Linux では Super でも受ける。`shortcuts` と同じ）
fn is_primary(modifiers: gpui_kit::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control || modifiers.platform
    }
}

/// エディタコンポーネントに文字として入るキーか（修飾キーなし、または Shift だけで印字できる文字を打つ）。
/// 改行・タブなどの制御文字はエディタコンポーネントのアクションになり、修飾キーとの組み合わせはショートカットに任せる
/// （macOS の Option との組み合わせで打つ記号も、ショートカットのことがあるので含めない）
fn types_text(keystroke: &Keystroke) -> bool {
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
/// - 元に戻す / やり直す（アプリのショートカットの修飾キーと Z・Shift-Z）: Vim を使うときも使わないときも、どのモードでも
///   Core の履歴で当てる（エディタコンポーネントの割り当てには任せない。Linux の Ctrl-Shift-Z もやり直す）
/// - Vim OFF（`vim` が `None`）: 普通のエディタとして、Esc で選択を外すだけ（エディタコンポーネントは Esc で何もしない）。
///   Enter・Tab・Shift-Tab は、先にリストの項目かを見る
/// - Vim ON: Vim のキーに直せるものを Vim に渡す
fn route(
    keystroke: &Keystroke,
    vim: Option<ModeKind>,
    has_selection: bool,
    at: Millis,
) -> KeyRoute {
    let modifiers = keystroke.modifiers;
    // 読み取り専用なら、元に戻す / やり直すは `undo_or_redo` が止める
    if is_primary(modifiers) && !modifiers.alt && keystroke.key == "z" {
        return if modifiers.shift {
            KeyRoute::Redo
        } else {
            KeyRoute::Undo
        };
    }
    let Some(_) = vim else {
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
        .and_then(for_vim)
        .map_or(KeyRoute::Pass, KeyRoute::Vim)
}

impl DocumentView {
    /// キーを処理する。処理した（エディタコンポーネントに渡さない）なら true。
    pub(super) fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 基本のキーの一覧を出している間は、閉じるキーかを先に見る（ほかのキーは閉じてから、このあとでいつもどおり効く）。
        // `<Leader>` のキーで閉じたかは、処理し終えてから見る
        let overview = self.overview_shown();
        let handled =
            self.overview_key(&event.keystroke, window, cx) || self.route_key(event, window, cx);
        self.note_overview_leader(overview, &event.keystroke, cx);
        handled
    }

    /// キーを Vim（表表示では表）・アプリ・エディタコンポーネントのどれかに回す。処理したなら true
    fn route_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 利用者が割り当てたキーは、Vim（表を含む）より先にアプリが受ける
        if cx
            .try_global::<UserKeys>()
            .is_some_and(|keys| keys.takes(&event.keystroke, &window.context_stack()))
        {
            return false;
        }
        if self.shows_table() {
            return self.table_key(event, window, cx);
        }
        if self.shows_preview() {
            return self.preview_key(event, window, cx);
        }
        let state = self.editor.read(cx);
        let on_editor = state.focus_handle(cx).is_focused(window);
        let on_holder = self.focus.holder.is_focused(window);
        log::trace!(
            "key {:?} editor={on_editor} view={on_holder} composing={} keymap={:?}",
            event.keystroke,
            state.is_composing(),
            self.config.keymap
        );
        // エディタもフォーカスの置き場所もフォーカスがない（ほかのタブや入力欄にある）とき、
        // 日本語の変換中は横取りしない
        if !(on_editor || on_holder) || state.is_composing() {
            return false;
        }
        let vim = self.active_vim_mode();
        let has_selection = !state.selected_range().is_empty();
        let cursor = state.cursor();
        let handled = match route(&event.keystroke, vim, has_selection, self.vim.now()) {
            KeyRoute::Pass => false,
            KeyRoute::Deselect => {
                self.select(cursor..cursor, cx);
                true
            }
            KeyRoute::List(input) => self.list_key(input, window, cx),
            KeyRoute::Undo => {
                self.undo_or_redo_outside_vim(UndoDirection::Undo, window, cx);
                true
            }
            KeyRoute::Redo => {
                self.undo_or_redo_outside_vim(UndoDirection::Redo, window, cx);
                true
            }
            KeyRoute::Vim(input) => {
                self.clear_notice();
                // ジャンプリストのキーかは、ログに書くためだけに見る（前置きの文字列を作り、キーの表を引くので、
                // debug のログが切れていれば見ない）
                let jump = if log::log_enabled!(log::Level::Debug) {
                    self.jump_key(input)
                } else {
                    None
                };
                let handled = self.send_to_vim(Event::Key(input), window, cx);
                if let Some(direction) = jump {
                    self.log_jump(direction, cx);
                }
                handled
            }
        };
        if handled {
            return true;
        }
        // 残りはエディタコンポーネントに届く。読み取り専用なら打った文字は黙って捨てられるので、止めて知らせる
        // （Backspace・改行などのアクションは `with_ignored_edit_notice`、貼り付けなどは `with_edit_actions` が知らせる）
        if types_text(&event.keystroke) && self.refuses_direct_edits(window, cx) {
            self.show_edit_blocked();
            cx.notify();
            return true;
        }
        false
    }

    /// Normal モードで、前置きなしに（回数は付けてよい）打ったジャンプリストをたどるキー（`Ctrl-O` `Ctrl-I`）なら、
    /// その向き（たどれたかを、Vim に渡したあとでログに書く）
    fn jump_key(&self, input: KeyInput) -> Option<Direction> {
        let (Key::Char(ch), Modifier::Control) = (input.key, input.modifier) else {
            return None;
        };
        let pending = self.vim.machine.pending_keys();
        if self.vim.mode() != ModeKind::Normal || !pending.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        match keymap::lookup(keymap::VIM, None, VimKey::Control(ch), Place::Normal) {
            Some(Bound::Command(KeyCommand::Jump(direction))) => Some(direction),
            _ => None,
        }
    }

    /// ジャンプリストをたどるキーで動いたか、たどれなかったかと、そのあとのカーソル（`行:列`）を debug のログに書く。
    /// Vim の状態機械はログを書かないので、Vim の結果を受け取ったここで書く
    fn log_jump(&self, direction: Direction, cx: &App) {
        let key = match direction {
            Direction::Backward => "Ctrl-O",
            Direction::Forward => "Ctrl-I",
        };
        let at = self.position(cx);
        if self.vim.machine.failed() {
            log::debug!("jump list: {key} could not move, cursor stays at {at}");
        } else {
            log::debug!("jump list: {key} moved the cursor to {at}");
        }
    }

    /// Vim を使わないときの Enter・Tab・Shift-Tab（[`KeyRoute::List`]）: リストの項目の行なら、Insert モードの Vim と
    /// 同じ置き換え（[`Lists::key_edit`]。言語が Markdown のときだけ）を 1 つの編集として当てる（元に戻す 1 回で戻る）。
    /// 当てたら（読み取り専用で止めたときも）true。リストの項目でない・選択があるなら、エディタに任せて false。
    ///
    /// 当てるのは主のカーソルの行だけ（エディタコンポーネントから複数のカーソルは読めない。ほかのカーソルは消える。
    /// Insert モードの Vim の置き換えと同じ）
    fn list_key(&mut self, input: KeyInput, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let lists = self.document.language().lists();
        if matches!(lists, Lists::Off) {
            return false;
        }
        let width = self.document.tab_width(&self.config);
        let (line_start, edit) = {
            let state = self.editor.read(cx);
            let selection = state.selected_range();
            if !selection.is_empty() {
                return false;
            }
            let text = RopeText(state.text());
            let line = text.line_of(selection.start);
            let start = text.line_start(line);
            let at = selection.start - start;
            // 上と下の行（近い順）は、字下げの行き先と続ける番号を決める項目を探すのに使う
            let around = Around {
                above: (0..line).rev().map(|above| text.line(above)),
                below: (line + 1..text.line_count()).map(|below| text.line(below)),
            };
            let edit = lists.key_edit(
                input.key,
                input.modifier,
                &text.line(line),
                at,
                around,
                width,
            );
            (start, edit)
        };
        let Some(edit) = edit else {
            return false;
        };
        let range = line_start + edit.range.start..line_start + edit.range.end;
        let change = TextChange::Replace {
            range,
            text: &edit.text,
        };
        if self.change_text(change, window, cx) == Verdict::Allow {
            let cursor = line_start + edit.cursor;
            self.select(cursor..cursor, cx);
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vim に渡るキー
    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0))
            .and_then(for_vim)
            .map(|input| (input.key, input.modifier))
    }

    /// Ctrl-Shift-文字はアプリのショートカット（Linux の Ctrl-Shift-P のパレットなど）。Ctrl-文字は Vim に渡す
    #[test]
    fn ctrl_shift_letters_are_left_to_app_shortcuts() {
        assert_eq!(input("ctrl-shift-p"), None);
        assert_eq!(input("ctrl-shift-s"), None);
        assert_eq!(input("ctrl-r"), Some((Key::Char('r'), Modifier::Control)));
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
        route(&keystroke, vim, has_selection, Millis(0))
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
    /// （エディタコンポーネントの割り当てに任せない。Linux の Ctrl-Shift-Z も、Insert モードや Vim なしでやり直す）
    #[test]
    fn undo_and_redo_shortcuts_go_to_the_history_in_every_mode() {
        // アプリのショートカットの修飾キー（Linux は Ctrl。Super でも受ける）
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
            assert_eq!(routed("cmd-z", mode, true), KeyRoute::Undo, "{mode:?}");
            assert_eq!(routed("cmd-shift-z", mode, false), KeyRoute::Redo);
        }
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
}
