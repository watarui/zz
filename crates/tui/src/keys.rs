//! 端末のキー（crossterm の [`KeyEvent`]）を、ターミナル版が受けるキー（[`Typed`]）に写す。
//!
//! 写すのはここ 1 か所で、表は [`typed`] の `match` 1 つ。エディタに渡すキーは Core の語彙（[`KeyInput`]）にし、
//! アプリのキー（[`AppKey`]）はエディタに渡す前に見る。総関数: どのイベントでも落ちない。
//!
//! 端末から届く形は 2 通りある:
//!
//! - 拡張のない端末: Ctrl と文字は、小文字の文字に Control が付いて届く。`Ctrl-I` は Tab、`Ctrl-M` は Enter、
//!   `Ctrl-[` は Esc として届き、区別できない。`Ctrl-^` は `Ctrl-6` として届く。Shift と文字は、Shift を
//!   反映した文字（大文字なら Shift の印も付く）。
//! - Kitty の拡張（キーを区別する段）を積んだ端末: Ctrl と文字は、その文字に Control が付いて届く（`Ctrl-I` と
//!   Tab も区別できる）。Shift も押していれば Shift の印も付く。Shift + Tab は `BackTab` に Shift の印。Shift + Enter
//!   なども印つきで届く。テンキーの字は、ふつうの字に `state` の印が付いて届く。押しっぱなし・離したことは、
//!   積む段では届かない（届いても、押しっぱなしは押したのと同じ、離したのは受けない）。

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use zz_core::key::{Key, KeyInput, Millis, Modifier};

/// 端末のキーを写したもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// アプリのキー（エディタに渡す前に見る）
    App(AppKey),
    /// エディタに渡すキー（Core の語彙）
    Editor(KeyInput),
    /// 受けない（離した・知らないキー・Alt などの付いたキー）
    Ignored,
}

/// アプリのキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKey {
    /// キーガイドの一覧を開く・閉じる（F1）
    KeyGuide,
}

/// 受けない修飾キー。Core に Alt はなく、アプリのショートカットの修飾キー（[`Modifier::Primary`]）は端末では作らない
const UNUSED_MODIFIERS: KeyModifiers = KeyModifiers::ALT
    .union(KeyModifiers::SUPER)
    .union(KeyModifiers::HYPER)
    .union(KeyModifiers::META);

/// 端末のキーを写す。`at` は押した時刻（`jk` の待ちに使う）
pub fn typed(event: KeyEvent, at: Millis) -> Typed {
    let KeyEvent {
        code,
        modifiers,
        kind,
        ..
    } = event;
    let control = modifiers.contains(KeyModifiers::CONTROL);
    // 文字でないキーの修飾は 1 つだけ。重なれば Control（Core の決め）
    let held = if control {
        Modifier::Control
    } else if modifiers.contains(KeyModifiers::SHIFT) {
        Modifier::Shift
    } else {
        Modifier::None
    };
    // Esc・Enter・Backspace の Shift は落とす（GUI と同じ。Vim は Shift の付いたこの 3 つを受けないので、落とさないと
    // Kitty の拡張の端末で Shift + Esc が Insert モードを抜けない）
    let unshifted = if control {
        Modifier::Control
    } else {
        Modifier::None
    };
    let editor = |key, modifier| Typed::Editor(KeyInput { key, modifier, at });
    match code {
        _ if kind == KeyEventKind::Release => Typed::Ignored,
        _ if modifiers.intersects(UNUSED_MODIFIERS) => Typed::Ignored,
        // Shift は文字に反映済み。全角の字もそのまま 1 字（Normal モードでも半角に読み替えない）
        KeyCode::Char(ch) if !control => editor(Key::Char(ch), Modifier::None),
        // 拡張のない端末は `Ctrl-^` を `Ctrl-6` として届ける（GUI と同じく、どちらも `Ctrl-^`）
        KeyCode::Char('6' | '^') => editor(Key::Char('^'), Modifier::Control),
        // Ctrl と文字は小文字（`Ctrl-R` なら `r`）。Kitty の拡張では Shift も押すと大文字で届くことがある
        KeyCode::Char(ch) => editor(Key::Char(ch.to_ascii_lowercase()), Modifier::Control),
        KeyCode::Esc => editor(Key::Escape, unshifted),
        KeyCode::Enter => editor(Key::Enter, unshifted),
        KeyCode::Backspace => editor(Key::Backspace, unshifted),
        KeyCode::Tab => editor(Key::Tab, held),
        // Shift + Tab（Kitty の拡張では Shift の印も付く）
        KeyCode::BackTab => editor(
            Key::Tab,
            if control {
                Modifier::Control
            } else {
                Modifier::Shift
            },
        ),
        KeyCode::Delete => editor(Key::Delete, held),
        KeyCode::Left => editor(Key::Left, held),
        KeyCode::Right => editor(Key::Right, held),
        KeyCode::Up => editor(Key::Up, held),
        KeyCode::Down => editor(Key::Down, held),
        KeyCode::Home => editor(Key::Home, held),
        KeyCode::End => editor(Key::End, held),
        KeyCode::PageUp => editor(Key::PageUp, held),
        KeyCode::PageDown => editor(Key::PageDown, held),
        KeyCode::F(2) => editor(Key::F2, held),
        // F1 は修飾なしだけ（GUI と同じ）
        KeyCode::F(1) if modifiers.is_empty() => Typed::App(AppKey::KeyGuide),
        KeyCode::F(_)
        | KeyCode::Insert
        | KeyCode::Null
        | KeyCode::CapsLock
        | KeyCode::ScrollLock
        | KeyCode::NumLock
        | KeyCode::PrintScreen
        | KeyCode::Pause
        | KeyCode::Menu
        | KeyCode::KeypadBegin
        | KeyCode::Media(_)
        | KeyCode::Modifier(_) => Typed::Ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventState, MediaKeyCode, ModifierKeyCode};
    use proptest::prelude::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;
    const CONTROL: KeyModifiers = KeyModifiers::CONTROL;
    const CONTROL_SHIFT: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::SHIFT);

    fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn to_editor(key: Key, modifier: Modifier) -> Typed {
        Typed::Editor(KeyInput {
            key,
            modifier,
            at: Millis(7),
        })
    }

    /// 表の行を全部確かめる
    fn check(rows: &[(KeyEvent, Typed)]) {
        for &(event, expected) in rows {
            assert_eq!(typed(event, Millis(7)), expected, "{event:?}");
        }
    }

    /// 文字: Shift は反映済み・Ctrl と文字は小文字・`Ctrl-6` は `Ctrl-^`（拡張のない端末の形と Kitty の拡張の形）
    #[test]
    fn characters_follow_the_table() {
        use KeyCode as C;
        check(&[
            // 全角の英数も読み替えない
            (
                press(C::Char('a'), NONE),
                to_editor(Key::Char('a'), Modifier::None),
            ),
            (
                press(C::Char('A'), SHIFT),
                to_editor(Key::Char('A'), Modifier::None),
            ),
            (
                press(C::Char('あ'), NONE),
                to_editor(Key::Char('あ'), Modifier::None),
            ),
            (
                press(C::Char('ｊ'), NONE),
                to_editor(Key::Char('ｊ'), Modifier::None),
            ),
            (
                press(C::Char(' '), SHIFT),
                to_editor(Key::Char(' '), Modifier::None),
            ),
            // 拡張のない端末の NUL は Ctrl-Space
            (
                press(C::Char('r'), CONTROL),
                to_editor(Key::Char('r'), Modifier::Control),
            ),
            (
                press(C::Char(' '), CONTROL),
                to_editor(Key::Char(' '), Modifier::Control),
            ),
            // Kitty の拡張: Ctrl-Shift と文字、Ctrl-I・Ctrl-[ は区別して届く
            (
                press(C::Char('R'), CONTROL_SHIFT),
                to_editor(Key::Char('r'), Modifier::Control),
            ),
            (
                press(C::Char('a'), CONTROL_SHIFT),
                to_editor(Key::Char('a'), Modifier::Control),
            ),
            (
                press(C::Char('i'), CONTROL),
                to_editor(Key::Char('i'), Modifier::Control),
            ),
            (
                press(C::Char('['), CONTROL),
                to_editor(Key::Char('['), Modifier::Control),
            ),
            (
                press(C::Char('6'), CONTROL),
                to_editor(Key::Char('^'), Modifier::Control),
            ),
            (
                press(C::Char('6'), CONTROL_SHIFT),
                to_editor(Key::Char('^'), Modifier::Control),
            ),
            (
                press(C::Char('^'), CONTROL),
                to_editor(Key::Char('^'), Modifier::Control),
            ),
            (
                press(C::Char('6'), NONE),
                to_editor(Key::Char('6'), Modifier::None),
            ),
            // テンキー（Kitty の拡張）は、ふつうのキーと同じ
            (
                KeyEvent::new_with_kind_and_state(
                    C::Char('1'),
                    NONE,
                    KeyEventKind::Press,
                    KeyEventState::KEYPAD,
                ),
                to_editor(Key::Char('1'), Modifier::None),
            ),
        ]);
    }

    /// 文字でないキー: 同じ名前の Core のキー。Shift は Shift、Control は Control、重なれば Control。
    /// Esc・Enter・Backspace の Shift は落とす。Shift + Tab は Tab に Shift。F1 はアプリのキー（修飾なしだけ）
    #[test]
    fn keys_without_characters_follow_the_table() {
        use KeyCode as C;
        let special = [
            (C::Delete, Key::Delete),
            (C::Left, Key::Left),
            (C::Right, Key::Right),
            (C::Up, Key::Up),
            (C::Down, Key::Down),
            (C::Home, Key::Home),
            (C::End, Key::End),
            (C::PageUp, Key::PageUp),
            (C::PageDown, Key::PageDown),
            (C::Tab, Key::Tab),
            (C::F(2), Key::F2),
        ];
        for (code, key) in special {
            check(&[
                (press(code, NONE), to_editor(key, Modifier::None)),
                (press(code, SHIFT), to_editor(key, Modifier::Shift)),
                (press(code, CONTROL), to_editor(key, Modifier::Control)),
                (
                    press(code, CONTROL_SHIFT),
                    to_editor(key, Modifier::Control),
                ),
            ]);
        }
        for (code, key) in [
            (C::Esc, Key::Escape),
            (C::Enter, Key::Enter),
            (C::Backspace, Key::Backspace),
        ] {
            check(&[
                (press(code, NONE), to_editor(key, Modifier::None)),
                (press(code, SHIFT), to_editor(key, Modifier::None)),
                (press(code, CONTROL), to_editor(key, Modifier::Control)),
                (
                    press(code, CONTROL_SHIFT),
                    to_editor(key, Modifier::Control),
                ),
            ]);
        }
        check(&[
            // 拡張のない端末は BackTab だけ、Kitty の拡張は BackTab に Shift の印
            (
                press(C::BackTab, NONE),
                to_editor(Key::Tab, Modifier::Shift),
            ),
            (
                press(C::BackTab, SHIFT),
                to_editor(Key::Tab, Modifier::Shift),
            ),
            (
                press(C::BackTab, CONTROL_SHIFT),
                to_editor(Key::Tab, Modifier::Control),
            ),
            (press(C::F(1), NONE), Typed::App(AppKey::KeyGuide)),
            (
                KeyEvent::new_with_kind_and_state(
                    C::Enter,
                    NONE,
                    KeyEventKind::Press,
                    KeyEventState::KEYPAD | KeyEventState::NUM_LOCK,
                ),
                to_editor(Key::Enter, Modifier::None),
            ),
        ]);
    }

    /// 受けないもの: 離したキー・Alt などの付いたキー・修飾つきの F1・Core にないキー。押しっぱなしは押したのと同じ
    #[test]
    fn releases_unused_modifiers_and_unknown_keys_are_ignored() {
        use KeyCode as C;
        let ignored = Typed::Ignored;
        check(&[
            (
                KeyEvent::new_with_kind(C::Char('a'), NONE, KeyEventKind::Release),
                ignored,
            ),
            (
                KeyEvent::new_with_kind(C::Esc, NONE, KeyEventKind::Release),
                ignored,
            ),
            (
                KeyEvent::new_with_kind(C::Char('j'), NONE, KeyEventKind::Repeat),
                to_editor(Key::Char('j'), Modifier::None),
            ),
            // 拡張のない端末の「Esc と文字」も Alt で届く
            (press(C::Char('x'), KeyModifiers::ALT), ignored),
            (press(C::Char('x'), KeyModifiers::SUPER), ignored),
            (press(C::Char('x'), KeyModifiers::HYPER), ignored),
            (press(C::Char('x'), KeyModifiers::META), ignored),
            (press(C::Char('x'), CONTROL | KeyModifiers::ALT), ignored),
            (press(C::Left, KeyModifiers::ALT), ignored),
            (press(C::Esc, KeyModifiers::ALT), ignored),
            (press(C::F(1), SHIFT), ignored),
            (press(C::F(1), CONTROL), ignored),
            (press(C::F(3), NONE), ignored),
            (press(C::F(12), NONE), ignored),
            (press(C::F(13), NONE), ignored),
            (press(C::Insert, NONE), ignored),
            (press(C::Null, NONE), ignored),
            (press(C::CapsLock, NONE), ignored),
            (press(C::ScrollLock, NONE), ignored),
            (press(C::NumLock, NONE), ignored),
            (press(C::PrintScreen, NONE), ignored),
            (press(C::Pause, NONE), ignored),
            (press(C::Menu, NONE), ignored),
            (press(C::KeypadBegin, NONE), ignored),
            (press(C::Media(MediaKeyCode::Play), NONE), ignored),
            (
                press(C::Modifier(ModifierKeyCode::LeftShift), SHIFT),
                ignored,
            ),
        ]);
    }

    /// どのキーの形か（crossterm の全部の種類。文字と F キーは何でも）
    fn any_code() -> impl Strategy<Value = KeyCode> {
        use KeyCode as C;
        let media = [
            MediaKeyCode::Play,
            MediaKeyCode::Pause,
            MediaKeyCode::PlayPause,
            MediaKeyCode::Reverse,
            MediaKeyCode::Stop,
            MediaKeyCode::FastForward,
            MediaKeyCode::Rewind,
            MediaKeyCode::TrackNext,
            MediaKeyCode::TrackPrevious,
            MediaKeyCode::Record,
            MediaKeyCode::LowerVolume,
            MediaKeyCode::RaiseVolume,
            MediaKeyCode::MuteVolume,
        ];
        let modifier = [
            ModifierKeyCode::LeftShift,
            ModifierKeyCode::LeftControl,
            ModifierKeyCode::LeftAlt,
            ModifierKeyCode::LeftSuper,
            ModifierKeyCode::LeftHyper,
            ModifierKeyCode::LeftMeta,
            ModifierKeyCode::RightShift,
            ModifierKeyCode::RightControl,
            ModifierKeyCode::RightAlt,
            ModifierKeyCode::RightSuper,
            ModifierKeyCode::RightHyper,
            ModifierKeyCode::RightMeta,
            ModifierKeyCode::IsoLevel3Shift,
            ModifierKeyCode::IsoLevel5Shift,
        ];
        prop_oneof![
            any::<char>().prop_map(C::Char),
            "[a-zA-Z0-9^\\[ ]".prop_map(|text| C::Char(text.chars().next().unwrap_or('a'))),
            any::<u8>().prop_map(C::F),
            prop::sample::select(vec![
                C::Backspace,
                C::Enter,
                C::Left,
                C::Right,
                C::Up,
                C::Down,
                C::Home,
                C::End,
                C::PageUp,
                C::PageDown,
                C::Tab,
                C::BackTab,
                C::Delete,
                C::Insert,
                C::Null,
                C::Esc,
                C::CapsLock,
                C::ScrollLock,
                C::NumLock,
                C::PrintScreen,
                C::Pause,
                C::Menu,
                C::KeypadBegin,
            ]),
            prop::sample::select(media.to_vec()).prop_map(C::Media),
            prop::sample::select(modifier.to_vec()).prop_map(C::Modifier),
        ]
    }

    /// どのキーのイベントか（修飾・状態の印は知らないビットも含めて何でも）
    fn any_event() -> impl Strategy<Value = KeyEvent> {
        (
            any_code(),
            any::<u8>(),
            prop::sample::select(vec![
                KeyEventKind::Press,
                KeyEventKind::Repeat,
                KeyEventKind::Release,
            ]),
            any::<u8>(),
        )
            .prop_map(|(code, modifiers, kind, state)| {
                KeyEvent::new_with_kind_and_state(
                    code,
                    KeyModifiers::from_bits_retain(modifiers),
                    kind,
                    KeyEventState::from_bits_retain(state),
                )
            })
    }

    proptest! {
        /// どのイベントでも落ちず、写したキーは Core の決まりに合う: 時刻はそのまま・Primary は作らない・文字に
        /// Shift は付けない・Ctrl と文字は ASCII の大文字にしない・Esc / Enter / Backspace に Shift は付けない
        #[test]
        fn every_event_maps_to_a_well_formed_key(event in any_event(), at in any::<u64>()) {
            let Typed::Editor(input) = typed(event, Millis(at)) else {
                return Ok(());
            };
            prop_assert_eq!(input.at, Millis(at));
            prop_assert_ne!(input.modifier, Modifier::Primary);
            let shifted = matches!(
                (input.key, input.modifier),
                (Key::Char(_) | Key::Escape | Key::Enter | Key::Backspace, Modifier::Shift)
            );
            prop_assert!(!shifted, "{:?} → {:?}", event, input);
            if let (Key::Char(ch), Modifier::Control) = (input.key, input.modifier) {
                prop_assert!(!ch.is_ascii_uppercase(), "{:?} → {:?}", event, input);
            }
        }

        /// 離したキーと、Alt・Super・Hyper・Meta の付いたキーは受けない。押しっぱなしは押したのと同じ。
        /// 状態の印（テンキー・Caps Lock・Num Lock）は写し方を変えない
        #[test]
        fn kinds_and_states_follow_the_rules(event in any_event()) {
            let at = Millis(3);
            let with = |kind, state| {
                typed(KeyEvent::new_with_kind_and_state(event.code, event.modifiers, kind, state), at)
            };
            let pressed = with(KeyEventKind::Press, KeyEventState::empty());
            prop_assert_eq!(with(KeyEventKind::Release, event.state), Typed::Ignored);
            prop_assert_eq!(with(KeyEventKind::Repeat, event.state), pressed);
            prop_assert_eq!(with(KeyEventKind::Press, event.state), pressed);
            if event.modifiers.intersects(UNUSED_MODIFIERS) {
                prop_assert_eq!(pressed, Typed::Ignored);
            }
        }
    }
}
