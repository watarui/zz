//! 端末のキー（crossterm の [`KeyEvent`]）を、ターミナル版が受けるキー（[`Typed`]）に写す。
//!
//! 写すのはここ 1 か所で、表は [`typed`] とその下の `match` 1 つ。エディタに渡すキーは Core の語彙
//! （[`KeyInput`]）にし、アプリのキー（[`AppKey`]）はエディタに渡す前に見る。総関数: どのイベントでも落ちない。
//!
//! 端末から届く形は 2 通りある（どちらの端末かは [`Keyboard`] で受け取る）:
//!
//! - 拡張のない端末: Ctrl と文字は、小文字の文字に Control が付いて届く。`Ctrl-I` は Tab、`Ctrl-M` は Enter、
//!   `Ctrl-[` は Esc として届き、区別できない。`Ctrl-H` は Ctrl と `h`、`Ctrl-^` `Ctrl-\` `Ctrl-]` `Ctrl-_` は
//!   Ctrl と `6` `4` `5` `7` として届く。Shift と文字は、Shift を反映した文字（大文字なら Shift の印も付く）。
//!   Esc のすぐあとに続けて届いたキーは、Alt の付いたキー 1 つになる（Alt を押したのか区別できない）。
//! - Kitty の拡張（キーを区別する段）を積んだ端末: Ctrl と文字は、その文字に Control が付いて届く（`Ctrl-I` と
//!   Tab も区別できる）。Shift も押していれば Shift の印も付く。Shift + Tab は `BackTab` に Shift の印。Shift + Enter
//!   なども印つきで届く。テンキーの字は、ふつうの字に `state` の印が付いて届く。Esc は単独で届くので、Alt の印は
//!   本物の Alt。押しっぱなし・離したことは、積む段では届かない（届いても、押しっぱなしは押したのと同じ、
//!   離したのは受けない）。

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use zz_core::key::{Key, KeyInput, Millis, Modifier};

/// 端末のキーを写したもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// アプリのキー（エディタに渡す前に見る）
    App(AppKey),
    /// エディタに渡すキー（Core の語彙）
    Editor(KeyInput),
}

/// アプリのキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKey {
    /// キーガイドの一覧を開く・閉じる（F1）
    KeyGuide,
}

/// 端末がキーをどう届けるか（Alt の付いたキーの読み方が変わる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyboard {
    /// 拡張のない端末。Alt の付いたキーは「Esc、続けてそのキー」と読む（端末の Vim と同じ）
    Legacy,
    /// Kitty の拡張を積んだ端末。Alt の付いたキーは受けない（Core に Alt はない）
    Enhanced,
}

/// 受けない修飾キー。アプリのショートカットの修飾キー（[`Modifier::Primary`]）は端末では作らない
const UNUSED_MODIFIERS: KeyModifiers = KeyModifiers::SUPER
    .union(KeyModifiers::HYPER)
    .union(KeyModifiers::META);

/// 端末のキーを写す。`at` は押した時刻（`jk` の待ちに使う）。
///
/// 受けないキー（離した・知らないキー・Super などの付いたキー）なら空。拡張のない端末の Alt の付いたキーは、
/// Esc とそのキーの 2 つ（そのキーを受けなければ Esc だけ）。ほかは 1 つ
pub fn typed(event: KeyEvent, at: Millis, keyboard: Keyboard) -> Vec<Typed> {
    let KeyEvent {
        modifiers, kind, ..
    } = event;
    if kind == KeyEventKind::Release || modifiers.intersects(UNUSED_MODIFIERS) {
        return Vec::new();
    }
    if !modifiers.contains(KeyModifiers::ALT) {
        return one(event, at).into_iter().collect();
    }
    match keyboard {
        Keyboard::Enhanced => Vec::new(),
        Keyboard::Legacy => {
            let escape = Typed::Editor(KeyInput {
                key: Key::Escape,
                modifier: Modifier::None,
                at,
            });
            let rest = KeyEvent {
                modifiers: modifiers.difference(KeyModifiers::ALT),
                ..event
            };
            std::iter::once(escape).chain(one(rest, at)).collect()
        }
    }
}

/// Alt・Super などの付いていない、押したキー 1 つを写す（受けないキーなら `None`）
fn one(event: KeyEvent, at: Millis) -> Option<Typed> {
    let KeyEvent {
        code, modifiers, ..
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
    let editor = |key, modifier| Some(Typed::Editor(KeyInput { key, modifier, at }));
    match code {
        // Shift は文字に反映済み。全角の字もそのまま 1 字（Normal モードでも半角に読み替えない）
        KeyCode::Char(ch) if !control => editor(Key::Char(ch), Modifier::None),
        // Vim は `Ctrl-H` を Backspace と同じに扱う（Normal・Insert・コマンドラインのどれでも）
        KeyCode::Char('h' | 'H') => editor(Key::Backspace, Modifier::None),
        // 拡張のない端末は `Ctrl-^` `Ctrl-\` `Ctrl-]` `Ctrl-_` を Ctrl と `6` `4` `5` `7` として届ける
        // （GUI と同じく、どちらも記号の方。Kitty の拡張で数字を押したときも同じ）
        KeyCode::Char('6') => editor(Key::Char('^'), Modifier::Control),
        KeyCode::Char('4') => editor(Key::Char('\\'), Modifier::Control),
        KeyCode::Char('5') => editor(Key::Char(']'), Modifier::Control),
        KeyCode::Char('7') => editor(Key::Char('_'), Modifier::Control),
        // Ctrl と文字は小文字（`Ctrl-R` なら `r`）。Kitty の拡張では Shift も押すと大文字で届くことがある。
        // `Ctrl-J` は写さない（そのまま Ctrl と `j`）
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
        KeyCode::F(1) if modifiers.is_empty() => Some(Typed::App(AppKey::KeyGuide)),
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
        | KeyCode::Modifier(_) => None,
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
    const ALT: KeyModifiers = KeyModifiers::ALT;
    const CONTROL_SHIFT: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::SHIFT);
    const KEYBOARDS: [Keyboard; 2] = [Keyboard::Legacy, Keyboard::Enhanced];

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

    /// 表の行を、どちらの端末でも確かめる（Alt の付かないキーは、端末によらず同じに写す）
    fn check(rows: &[(KeyEvent, Typed)]) {
        for keyboard in KEYBOARDS {
            for &(event, expected) in rows {
                assert_eq!(
                    typed(event, Millis(7), keyboard),
                    [expected],
                    "{event:?} {keyboard:?}"
                );
            }
        }
    }

    /// どちらの端末でも受けない
    fn check_ignored(events: &[KeyEvent]) {
        for keyboard in KEYBOARDS {
            for &event in events {
                assert_eq!(
                    typed(event, Millis(7), keyboard),
                    [],
                    "{event:?} {keyboard:?}"
                );
            }
        }
    }

    /// 文字: Shift は反映済み・Ctrl と文字は小文字・`Ctrl-6` は `Ctrl-^`（拡張のない端末の形と Kitty の拡張の形）
    #[test]
    fn characters_follow_the_table() {
        use KeyCode as C;
        let rows = [
            // 全角の英数も読み替えない
            (C::Char('a'), NONE, Key::Char('a'), Modifier::None),
            (C::Char('A'), SHIFT, Key::Char('A'), Modifier::None),
            (C::Char('あ'), NONE, Key::Char('あ'), Modifier::None),
            (C::Char('ｊ'), NONE, Key::Char('ｊ'), Modifier::None),
            (C::Char(' '), SHIFT, Key::Char(' '), Modifier::None),
            (C::Char('6'), NONE, Key::Char('6'), Modifier::None),
            (C::Char('r'), CONTROL, Key::Char('r'), Modifier::Control),
            // 拡張のない端末の NUL は Ctrl-Space
            (C::Char(' '), CONTROL, Key::Char(' '), Modifier::Control),
            // Kitty の拡張: Ctrl-Shift と文字、Ctrl-I・Ctrl-[ は区別して届く
            (
                C::Char('R'),
                CONTROL_SHIFT,
                Key::Char('r'),
                Modifier::Control,
            ),
            (
                C::Char('a'),
                CONTROL_SHIFT,
                Key::Char('a'),
                Modifier::Control,
            ),
            (C::Char('i'), CONTROL, Key::Char('i'), Modifier::Control),
            (C::Char('['), CONTROL, Key::Char('['), Modifier::Control),
            // `Ctrl-J` は写さない
            (C::Char('j'), CONTROL, Key::Char('j'), Modifier::Control),
            // 拡張のない端末が数字で届ける Ctrl の記号（0x1C〜0x1F）と、Kitty の拡張の記号そのもの
            (C::Char('6'), CONTROL, Key::Char('^'), Modifier::Control),
            (
                C::Char('6'),
                CONTROL_SHIFT,
                Key::Char('^'),
                Modifier::Control,
            ),
            (C::Char('^'), CONTROL, Key::Char('^'), Modifier::Control),
            (C::Char('4'), CONTROL, Key::Char('\\'), Modifier::Control),
            (C::Char('\\'), CONTROL, Key::Char('\\'), Modifier::Control),
            (C::Char('5'), CONTROL, Key::Char(']'), Modifier::Control),
            (C::Char(']'), CONTROL, Key::Char(']'), Modifier::Control),
            (C::Char('7'), CONTROL, Key::Char('_'), Modifier::Control),
            (C::Char('_'), CONTROL, Key::Char('_'), Modifier::Control),
            // `Ctrl-H` は Backspace（拡張のない端末の 0x08 も、Kitty の拡張の `Ctrl-H` も）
            (C::Char('h'), CONTROL, Key::Backspace, Modifier::None),
            (C::Char('H'), CONTROL_SHIFT, Key::Backspace, Modifier::None),
            (C::Char('h'), NONE, Key::Char('h'), Modifier::None),
        ];
        let rows: Vec<(KeyEvent, Typed)> = rows
            .into_iter()
            .map(|(code, modifiers, key, modifier)| {
                (press(code, modifiers), to_editor(key, modifier))
            })
            .collect();
        check(&rows);
        // テンキー（Kitty の拡張）は、ふつうのキーと同じ
        check(&[(
            KeyEvent::new_with_kind_and_state(
                C::Char('1'),
                NONE,
                KeyEventKind::Press,
                KeyEventState::KEYPAD,
            ),
            to_editor(Key::Char('1'), Modifier::None),
        )]);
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

    /// 受けないもの: 離したキー・Super などの付いたキー・修飾つきの F1・Core にないキー。押しっぱなしは押したのと同じ
    #[test]
    fn releases_unused_modifiers_and_unknown_keys_are_ignored() {
        use KeyCode as C;
        check(&[(
            KeyEvent::new_with_kind(C::Char('j'), NONE, KeyEventKind::Repeat),
            to_editor(Key::Char('j'), Modifier::None),
        )]);
        check_ignored(&[
            KeyEvent::new_with_kind(C::Char('a'), NONE, KeyEventKind::Release),
            KeyEvent::new_with_kind(C::Esc, NONE, KeyEventKind::Release),
            KeyEvent::new_with_kind(C::Char('a'), ALT, KeyEventKind::Release),
            press(C::Char('x'), KeyModifiers::SUPER),
            press(C::Char('x'), KeyModifiers::HYPER),
            press(C::Char('x'), KeyModifiers::META),
            press(C::Char('x'), ALT | KeyModifiers::SUPER),
            press(C::F(1), SHIFT),
            press(C::F(1), CONTROL),
            press(C::F(3), NONE),
            press(C::F(12), NONE),
            press(C::F(13), NONE),
            press(C::Insert, NONE),
            press(C::Null, NONE),
            press(C::CapsLock, NONE),
            press(C::ScrollLock, NONE),
            press(C::NumLock, NONE),
            press(C::PrintScreen, NONE),
            press(C::Pause, NONE),
            press(C::Menu, NONE),
            press(C::KeypadBegin, NONE),
            press(C::Media(MediaKeyCode::Play), NONE),
            press(C::Modifier(ModifierKeyCode::LeftShift), SHIFT),
        ]);
    }

    /// Alt の付いたキー: 拡張のない端末では「Esc、続けてそのキー」（続くキーを受けなければ Esc だけ）、
    /// Kitty の拡張の端末では受けない
    #[test]
    fn alt_is_an_escape_before_the_key_only_on_legacy_terminals() {
        use KeyCode as C;
        let escape = to_editor(Key::Escape, Modifier::None);
        let rows = [
            (
                press(C::Char('x'), ALT),
                vec![escape, to_editor(Key::Char('x'), Modifier::None)],
            ),
            (
                press(C::Char('J'), ALT | SHIFT),
                vec![escape, to_editor(Key::Char('J'), Modifier::None)],
            ),
            (
                press(C::Char('x'), CONTROL | ALT),
                vec![escape, to_editor(Key::Char('x'), Modifier::Control)],
            ),
            (
                press(C::Char('h'), CONTROL | ALT),
                vec![escape, to_editor(Key::Backspace, Modifier::None)],
            ),
            (
                press(C::Left, ALT),
                vec![escape, to_editor(Key::Left, Modifier::None)],
            ),
            (press(C::Esc, ALT), vec![escape, escape]),
            (
                press(C::F(1), ALT),
                vec![escape, Typed::App(AppKey::KeyGuide)],
            ),
            (press(C::Insert, ALT), vec![escape]),
        ];
        for (event, legacy) in rows {
            assert_eq!(
                typed(event, Millis(7), Keyboard::Legacy),
                legacy,
                "{event:?}"
            );
            assert_eq!(typed(event, Millis(7), Keyboard::Enhanced), [], "{event:?}");
        }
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
            "[a-zA-Z0-9^\\[\\\\\\]_ ]".prop_map(|text| C::Char(text.chars().next().unwrap_or('a'))),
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

    fn any_keyboard() -> impl Strategy<Value = Keyboard> {
        prop::sample::select(KEYBOARDS.to_vec())
    }

    proptest! {
        /// どのイベントでも落ちず、写したキーは Core の決まりに合う: 多くて 2 つで、2 つなら 1 つ目は Esc・
        /// 時刻はそのまま・Primary は作らない・文字に Shift は付けない・Ctrl と文字は ASCII の大文字にしない・
        /// Esc / Enter / Backspace に Shift は付けない
        #[test]
        fn every_event_maps_to_well_formed_keys(
            event in any_event(),
            at in any::<u64>(),
            keyboard in any_keyboard(),
        ) {
            let keys = typed(event, Millis(at), keyboard);
            prop_assert!(keys.len() <= 2, "{:?} → {:?}", event, keys);
            if keys.len() == 2 {
                let escape = KeyInput { key: Key::Escape, modifier: Modifier::None, at: Millis(at) };
                prop_assert_eq!(keys[0], Typed::Editor(escape));
            }
            for typed in keys {
                let Typed::Editor(input) = typed else {
                    continue;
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
        }

        /// 離したキーと、Super・Hyper・Meta の付いたキーは受けない。押しっぱなしは押したのと同じ。
        /// 状態の印（テンキー・Caps Lock・Num Lock）は写し方を変えない
        #[test]
        fn kinds_and_states_follow_the_rules(event in any_event(), keyboard in any_keyboard()) {
            let at = Millis(3);
            let with = |kind, state| {
                typed(
                    KeyEvent::new_with_kind_and_state(event.code, event.modifiers, kind, state),
                    at,
                    keyboard,
                )
            };
            let pressed = with(KeyEventKind::Press, KeyEventState::empty());
            prop_assert_eq!(with(KeyEventKind::Release, event.state), []);
            prop_assert_eq!(with(KeyEventKind::Repeat, event.state), pressed.clone());
            prop_assert_eq!(with(KeyEventKind::Press, event.state), pressed.clone());
            if event.modifiers.intersects(UNUSED_MODIFIERS) {
                prop_assert_eq!(pressed, []);
            }
        }

        /// 端末で読み方が違うのは Alt の付いたキーだけ: 拡張のない端末では Esc とそのキー（Alt を除いて写したもの）、
        /// Kitty の拡張の端末では受けない。Alt の付かないキーは、どちらの端末でも同じ
        #[test]
        fn only_alt_depends_on_the_keyboard(event in any_event()) {
            let at = Millis(5);
            let legacy = typed(event, at, Keyboard::Legacy);
            let enhanced = typed(event, at, Keyboard::Enhanced);
            let plain = KeyEvent { modifiers: event.modifiers.difference(ALT), ..event };
            if !event.modifiers.contains(ALT) {
                prop_assert_eq!(legacy, enhanced);
            } else if legacy.is_empty() {
                // 離したキー・Super などの付いたキー
                prop_assert_eq!(typed(plain, at, Keyboard::Legacy), []);
                prop_assert_eq!(enhanced, []);
            } else {
                let escape = KeyInput { key: Key::Escape, modifier: Modifier::None, at };
                let mut expected = vec![Typed::Editor(escape)];
                expected.extend(typed(plain, at, Keyboard::Legacy));
                prop_assert_eq!(legacy, expected);
                prop_assert_eq!(enhanced, []);
            }
        }
    }
}
