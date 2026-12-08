//! キーの書き方（場面の `keys = "…"`）を読む（純粋関数）。
//!
//! Vim の `<…>` の書き方に寄せる。
//!
//! - ふつうの文字はそのまま打つ（US 配列。大文字や `?` は Shift を押して打つ。実際のキーボードと同じ）
//! - `<Space>` `<CR>`（`<Enter>`）`<Esc>` `<Tab>` `<BS>` `<Del>` `<Up>` `<Down>` `<Left>` `<Right>`
//!   `<Home>` `<End>` `<PageUp>` `<PageDown>` `<Insert>` `<F1>`〜`<F12>`、`<lt>`（`<` そのもの）
//! - 修飾キー: `<C-…>` Ctrl、`<S-…>` Shift、`<A-…>`（`<M-…>`）Alt、`<D-…>` Super（macOS の Cmd に当たる）。
//!   重ねられる（`<C-S-p>`）。Ctrl と英字は Vim と同じく大文字・小文字を区別しない（Shift も要るなら `<C-S-…>`）
//! - 修飾キーだけを 1 回押して離す: `<Shift>` `<Ctrl>` `<Alt>` `<Super>`（Shift 2 回は `<Shift><Shift>`）
//! - 名前は大文字・小文字を区別しない。閉じていない `<` は書き間違いとして失敗にする（`<` は `<lt>`）
//! - 日本語などの US 配列で打てない文字は送れない（変換が要るため）
//! - アプリのショートカットのように OS で違うキーは、手順に `keys.linux = "<C-h>"` と
//!   `keys.mac = "<D-A-f>"` を書き分ける（[`crate::scene::Keys`]）。読み替えはしない
//!
//! 送り方は 2 つ: Linux は xkb の keysym（[`Key::Named`] の名前）で仮想のキーボードから送り、macOS は
//! [`Stroke::press`] で GPUI のキーの形にして zz のプロセスの中で渡す。

/// 修飾キー（押す順に並べる）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Modifier {
    Control,
    Shift,
    Alt,
    Super,
}

impl Modifier {
    /// 左側のキーの keysym の名前（xkb）
    #[must_use]
    pub fn keysym_name(self) -> &'static str {
        match self {
            Self::Control => "Control_L",
            Self::Shift => "Shift_L",
            Self::Alt => "Alt_L",
            Self::Super => "Super_L",
        }
    }
}

/// 押すキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// 文字のキー（US 配列で打てる ASCII の文字）
    Char(char),
    /// 名前のあるキー（xkb の keysym の名前）
    Named(&'static str),
    /// 修飾キーだけを押して離す
    Modifier(Modifier),
}

/// 1 打鍵（修飾キーを押したまま、キーを 1 つ押して離す）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stroke {
    /// 押したままにする修飾キー（[`Modifier`] の順。重なりなし）
    pub modifiers: Vec<Modifier>,
    /// 押すキー
    pub key: Key,
}

impl Stroke {
    fn plain(key: Key) -> Self {
        Self {
            modifiers: Vec::new(),
            key,
        }
    }
}

/// 名前のあるキー（小文字の名前と、xkb の keysym の名前）
const NAMED: &[(&str, &str)] = &[
    ("space", "space"),
    ("cr", "Return"),
    ("enter", "Return"),
    ("return", "Return"),
    ("esc", "Escape"),
    ("escape", "Escape"),
    ("tab", "Tab"),
    ("bs", "BackSpace"),
    ("backspace", "BackSpace"),
    ("del", "Delete"),
    ("delete", "Delete"),
    ("up", "Up"),
    ("down", "Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "Prior"),
    ("pagedown", "Next"),
    ("insert", "Insert"),
    ("f1", "F1"),
    ("f2", "F2"),
    ("f3", "F3"),
    ("f4", "F4"),
    ("f5", "F5"),
    ("f6", "F6"),
    ("f7", "F7"),
    ("f8", "F8"),
    ("f9", "F9"),
    ("f10", "F10"),
    ("f11", "F11"),
    ("f12", "F12"),
];

/// 修飾キーだけを押すときの名前
const MODIFIER_TAPS: &[(&str, Modifier)] = &[
    ("shift", Modifier::Shift),
    ("ctrl", Modifier::Control),
    ("control", Modifier::Control),
    ("alt", Modifier::Alt),
    ("super", Modifier::Super),
];

/// キーの書き方を打鍵の並びにする
///
/// # Errors
///
/// 閉じていない `<`・知らない名前・US 配列で打てない文字があれば、どこがおかしいかを書いた文
pub fn parse(source: &str) -> Result<Vec<Stroke>, String> {
    let mut strokes = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let Some(end) = rest.find('>') else {
                return Err(format!("unclosed `<` in {source:?} (write `<lt>` for `<`)"));
            };
            // `<>` の中が空でない限り、最初の `>` までを 1 つの名前とする（`<C->>` は書けない。`<C-S-.>` などで）
            strokes
                .push(bracketed(&rest[1..end]).map_err(|error| format!("{error} in {source:?}"))?);
            rest = &rest[end + 1..];
        } else {
            strokes.push(Stroke::plain(plain_char(c)?));
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(strokes)
}

/// `<…>` の外の 1 文字
fn plain_char(c: char) -> Result<Key, String> {
    match c {
        '\n' => Ok(Key::Named("Return")),
        '\t' => Ok(Key::Named("Tab")),
        ' ' => Ok(Key::Named("space")),
        c if c.is_ascii_graphic() => Ok(Key::Char(c)),
        c => Err(format!(
            "cannot type {c:?}: only ASCII characters on a US keyboard can be sent"
        )),
    }
}

/// `<…>` の中
fn bracketed(inside: &str) -> Result<Stroke, String> {
    let mut modifiers = Vec::new();
    let mut name = inside;
    // `X-` の形の前置きを修飾キーとして読む（残りが空になる `-` は、キーの名前として残す）
    while let [prefix, b'-', _, ..] = name.as_bytes() {
        let modifier = match prefix.to_ascii_uppercase() {
            b'C' => Modifier::Control,
            b'S' => Modifier::Shift,
            b'A' | b'M' => Modifier::Alt,
            b'D' => Modifier::Super,
            _ => break,
        };
        if !modifiers.contains(&modifier) {
            modifiers.push(modifier);
        }
        name = &name[2..];
    }
    let key = key_name(name, &modifiers)?;
    if matches!(key, Key::Modifier(_)) && !modifiers.is_empty() {
        return Err(format!("<{inside}>: a modifier tap cannot take modifiers"));
    }
    modifiers.sort_unstable();
    Ok(Stroke { modifiers, key })
}

/// `<…>` の中の、前置きを除いた名前
fn key_name(name: &str, modifiers: &[Modifier]) -> Result<Key, String> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // Ctrl と英字は大文字・小文字を区別しない（Vim の `<C-R>` は `<C-r>`）
        let c = if modifiers.contains(&Modifier::Control) {
            c.to_ascii_lowercase()
        } else {
            c
        };
        return plain_char(c);
    }
    let lower = name.to_ascii_lowercase();
    if lower == "lt" {
        return Ok(Key::Char('<'));
    }
    if let Some((_, keysym)) = NAMED.iter().find(|(known, _)| *known == lower) {
        return Ok(Key::Named(keysym));
    }
    if let Some((_, modifier)) = MODIFIER_TAPS.iter().find(|(known, _)| *known == lower) {
        return Ok(Key::Modifier(*modifier));
    }
    Err(format!("unknown key <{name}>"))
}

/// US 配列で Shift を押して打つ記号と、そのキーの Shift なしの文字
const US_SHIFTED: &[(char, char)] = &[
    ('~', '`'),
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
];

/// 打鍵を、GPUI のキーの形（US 配列の物理のキー）にしたもの。zz のプロセスの中でキーを渡すときに使う
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    /// キーを 1 つ押して離す
    Key(KeyPress),
    /// 修飾キーだけを押して離す（GPUI では修飾キーの変化の知らせ 2 つ）
    ModifierTap(Modifier),
}

/// GPUI の `Keystroke` に当たる形（GPUI の名前で書く）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    /// 押したままにする修飾キー（[`Modifier`] の順。US 配列で Shift が要る文字なら Shift を含む）
    pub modifiers: Vec<Modifier>,
    /// 物理のキーの名前（GPUI の書き方。`a`・`/`・`enter`・`pageup` など。英字は小文字）
    pub key: String,
    /// 打たれる文字（修飾キーが Shift だけか、ないときの文字のキー。ほかは `None`）
    pub key_char: Option<String>,
}

impl Stroke {
    /// US 配列のキーボードで打ったときの形にする（`<` は Shift と `,`、`G` は Shift と `g`）
    #[must_use]
    pub fn press(&self) -> Press {
        let (key, needs_shift, typed) = match self.key {
            Key::Modifier(modifier) => return Press::ModifierTap(modifier),
            Key::Named(keysym) => (gpui_key_name(keysym), false, None),
            Key::Char(c) => {
                let (base, needs_shift) = us_key(c);
                (base.to_string(), needs_shift, Some(base))
            }
        };
        let mut modifiers = self.modifiers.clone();
        if needs_shift && !modifiers.contains(&Modifier::Shift) {
            modifiers.push(Modifier::Shift);
            modifiers.sort_unstable();
        }
        let shift = modifiers.contains(&Modifier::Shift);
        let shortcut = modifiers
            .iter()
            .any(|modifier| *modifier != Modifier::Shift);
        let key_char = typed
            .filter(|_| !shortcut)
            .map(|base| us_char(base, shift).to_string());
        Press::Key(KeyPress {
            modifiers,
            key,
            key_char,
        })
    }
}

/// 文字を打つ US 配列のキー（Shift なしの文字）と、Shift が要るか
fn us_key(c: char) -> (char, bool) {
    if c.is_ascii_uppercase() {
        return (c.to_ascii_lowercase(), true);
    }
    US_SHIFTED
        .iter()
        .find(|(shifted, _)| *shifted == c)
        .map_or((c, false), |(_, base)| (*base, true))
}

/// US 配列のキー（Shift なしの文字）を、Shift を押して（押さずに）打ったときの文字
fn us_char(base: char, shift: bool) -> char {
    if !shift {
        return base;
    }
    if base.is_ascii_lowercase() {
        return base.to_ascii_uppercase();
    }
    US_SHIFTED
        .iter()
        .find(|(_, unshifted)| *unshifted == base)
        .map_or(base, |(shifted, _)| *shifted)
}

/// xkb の keysym の名前を、GPUI のキーの名前にする
fn gpui_key_name(keysym: &str) -> String {
    match keysym {
        "Return" => "enter".to_string(),
        "Prior" => "pageup".to_string(),
        "Next" => "pagedown".to_string(),
        // Escape・Tab・BackSpace・Delete・矢印・Home・End・Insert・space・F1〜F12 は小文字にした名前
        other => other.to_ascii_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(source: &str) -> Vec<Press> {
        parse(source).unwrap().iter().map(Stroke::press).collect()
    }

    fn key(modifiers: &[Modifier], key: &str, key_char: Option<&str>) -> Press {
        Press::Key(KeyPress {
            modifiers: modifiers.to_vec(),
            key: key.to_string(),
            key_char: key_char.map(str::to_string),
        })
    }

    #[test]
    fn characters_are_typed_on_a_us_keyboard() {
        assert_eq!(
            press("gG?<lt>1!"),
            [
                key(&[], "g", Some("g")),
                key(&[Modifier::Shift], "g", Some("G")),
                key(&[Modifier::Shift], "/", Some("?")),
                key(&[Modifier::Shift], ",", Some("<")),
                key(&[], "1", Some("1")),
                key(&[Modifier::Shift], "1", Some("!")),
            ]
        );
        // Shift を書いても、文字は Shift で打ったもの
        assert_eq!(press("<S-a>"), [key(&[Modifier::Shift], "a", Some("A"))]);
    }

    #[test]
    fn shortcuts_have_no_typed_character() {
        assert_eq!(press("<C-r>"), [key(&[Modifier::Control], "r", None)]);
        assert_eq!(
            press("<C-S-p>"),
            [key(&[Modifier::Control, Modifier::Shift], "p", None)]
        );
        assert_eq!(press("<C-,>"), [key(&[Modifier::Control], ",", None)]);
        assert_eq!(
            press("<C-A-v>"),
            [key(&[Modifier::Control, Modifier::Alt], "v", None)]
        );
        assert_eq!(press("<D-s>"), [key(&[Modifier::Super], "s", None)]);
    }

    #[test]
    fn named_keys_use_gpui_names() {
        assert_eq!(
            press("<CR><Esc><BS><PageUp><PageDown><F1> <Up>"),
            [
                key(&[], "enter", None),
                key(&[], "escape", None),
                key(&[], "backspace", None),
                key(&[], "pageup", None),
                key(&[], "pagedown", None),
                key(&[], "f1", None),
                key(&[], "space", None),
                key(&[], "up", None),
            ]
        );
        assert_eq!(press("<S-Tab>"), [key(&[Modifier::Shift], "tab", None)]);
        assert_eq!(
            press("<C-Enter>"),
            [key(&[Modifier::Control], "enter", None)]
        );
    }

    #[test]
    fn modifier_taps_stay_taps() {
        assert_eq!(press("<Shift>"), [Press::ModifierTap(Modifier::Shift)]);
    }

    fn with(modifiers: &[Modifier], key: Key) -> Stroke {
        Stroke {
            modifiers: modifiers.to_vec(),
            key,
        }
    }

    #[test]
    fn plain_characters_are_typed_one_by_one() {
        assert_eq!(
            parse("Gg?").unwrap(),
            [
                Stroke::plain(Key::Char('G')),
                Stroke::plain(Key::Char('g')),
                Stroke::plain(Key::Char('?'))
            ]
        );
        assert_eq!(parse(" ").unwrap(), [Stroke::plain(Key::Named("space"))]);
        assert_eq!(parse("").unwrap(), []);
    }

    #[test]
    fn names_in_brackets_ignore_case() {
        assert_eq!(
            parse("<Space>?").unwrap(),
            [
                Stroke::plain(Key::Named("space")),
                Stroke::plain(Key::Char('?'))
            ]
        );
        for enter in ["<CR>", "<cr>", "<Enter>", "<RETURN>"] {
            assert_eq!(parse(enter).unwrap(), [Stroke::plain(Key::Named("Return"))]);
        }
        assert_eq!(
            parse("<Esc>").unwrap(),
            [Stroke::plain(Key::Named("Escape"))]
        );
        assert_eq!(
            parse("<PageDown>").unwrap(),
            [Stroke::plain(Key::Named("Next"))]
        );
        assert_eq!(parse("<F12>").unwrap(), [Stroke::plain(Key::Named("F12"))]);
        assert_eq!(parse("<lt>").unwrap(), [Stroke::plain(Key::Char('<'))]);
    }

    #[test]
    fn modifiers_stack_in_a_fixed_order() {
        assert_eq!(
            parse("<C-Enter>").unwrap(),
            [with(&[Modifier::Control], Key::Named("Return"))]
        );
        assert_eq!(
            parse("<S-C-p>").unwrap(),
            [with(&[Modifier::Control, Modifier::Shift], Key::Char('p'))]
        );
        assert_eq!(
            parse("<S-Tab>").unwrap(),
            [with(&[Modifier::Shift], Key::Named("Tab"))]
        );
        assert_eq!(
            parse("<M-x><A-x><D-s>").unwrap(),
            [
                with(&[Modifier::Alt], Key::Char('x')),
                with(&[Modifier::Alt], Key::Char('x')),
                with(&[Modifier::Super], Key::Char('s'))
            ]
        );
        // Ctrl と英字は Vim と同じく大文字・小文字を区別しない
        assert_eq!(
            parse("<C-R>").unwrap(),
            [with(&[Modifier::Control], Key::Char('r'))]
        );
        // `-` そのもの
        assert_eq!(
            parse("<C-->").unwrap(),
            [with(&[Modifier::Control], Key::Char('-'))]
        );
    }

    #[test]
    fn modifier_taps() {
        assert_eq!(
            parse("<Shift><shift>").unwrap(),
            [
                Stroke::plain(Key::Modifier(Modifier::Shift)),
                Stroke::plain(Key::Modifier(Modifier::Shift))
            ]
        );
        assert_eq!(
            parse("<Ctrl>").unwrap(),
            [Stroke::plain(Key::Modifier(Modifier::Control))]
        );
        assert!(parse("<C-Shift>").is_err());
    }

    #[test]
    fn mistakes_are_errors() {
        assert!(parse("<Space").unwrap_err().contains("unclosed"));
        assert!(parse("<Spcae>").unwrap_err().contains("unknown key"));
        assert!(parse("<>").is_err());
        assert!(parse("あ").unwrap_err().contains("ASCII"));
        assert!(parse("<C-あ>").is_err());
    }
}
