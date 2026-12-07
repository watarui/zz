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

#[cfg(test)]
mod tests {
    use super::*;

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
