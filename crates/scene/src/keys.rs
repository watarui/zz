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
//! 再生器は [`SceneKey::press`] で GPUI のキーの形にして、zz のプロセスの中で渡す。逆向き（GPUI のキーの形 →
//! 書き方）は [`notation`]（入力の記録が、打ったキーを場面に書くときに使う）。

/// 修飾キー（押す順に並べる）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Modifier {
    Control,
    Shift,
    Alt,
    Super,
}

/// 押すキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// 文字のキー（US 配列で打てる ASCII の文字）
    Char(char),
    /// 名前のあるキー（GPUI のキーの名前。`enter`・`pageup` など）
    Named(&'static str),
    /// 修飾キーだけを押して離す
    Modifier(Modifier),
}

/// 1 打鍵（修飾キーを押したまま、キーを 1 つ押して離す）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneKey {
    /// 押したままにする修飾キー（[`Modifier`] の順。重なりなし）
    pub modifiers: Vec<Modifier>,
    /// 押すキー
    pub key: Key,
}

impl SceneKey {
    fn plain(key: Key) -> Self {
        Self {
            modifiers: Vec::new(),
            key,
        }
    }
}

/// 名前のあるキー（場面に書く小文字の名前と、GPUI のキーの名前）
const NAMED: &[(&str, &str)] = &[
    ("space", "space"),
    ("cr", "enter"),
    ("enter", "enter"),
    ("return", "enter"),
    ("esc", "escape"),
    ("escape", "escape"),
    ("tab", "tab"),
    ("bs", "backspace"),
    ("backspace", "backspace"),
    ("del", "delete"),
    ("delete", "delete"),
    ("up", "up"),
    ("down", "down"),
    ("left", "left"),
    ("right", "right"),
    ("home", "home"),
    ("end", "end"),
    ("pageup", "pageup"),
    ("pagedown", "pagedown"),
    ("insert", "insert"),
    ("f1", "f1"),
    ("f2", "f2"),
    ("f3", "f3"),
    ("f4", "f4"),
    ("f5", "f5"),
    ("f6", "f6"),
    ("f7", "f7"),
    ("f8", "f8"),
    ("f9", "f9"),
    ("f10", "f10"),
    ("f11", "f11"),
    ("f12", "f12"),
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
pub fn parse(source: &str) -> Result<Vec<SceneKey>, String> {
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
            strokes.push(SceneKey::plain(plain_char(c)?));
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(strokes)
}

/// `<…>` の外の 1 文字
fn plain_char(c: char) -> Result<Key, String> {
    match c {
        '\n' => Ok(Key::Named("enter")),
        '\t' => Ok(Key::Named("tab")),
        ' ' => Ok(Key::Named("space")),
        c if c.is_ascii_graphic() => Ok(Key::Char(c)),
        c => Err(format!(
            "cannot type {c:?}: only ASCII characters on a US keyboard can be sent"
        )),
    }
}

/// `<…>` の中
fn bracketed(inside: &str) -> Result<SceneKey, String> {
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
    Ok(SceneKey { modifiers, key })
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
    if let Some((_, gpui_name)) = NAMED.iter().find(|(known, _)| *known == lower) {
        return Ok(Key::Named(gpui_name));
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

impl SceneKey {
    /// US 配列のキーボードで打ったときの形にする（`<` は Shift と `,`、`G` は Shift と `g`）
    #[must_use]
    pub fn press(&self) -> Press {
        let (key, needs_shift, typed) = match self.key {
            Key::Modifier(modifier) => return Press::ModifierTap(modifier),
            Key::Named(name) => (name.to_string(), false, None),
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

/// 名前のあるキー（GPUI のキーの名前）を書くときの名前（[`NAMED`] の書き方のうち、読みやすいもの）
const NAMED_NOTATION: &[(&str, &str)] = &[
    ("space", "Space"),
    ("enter", "CR"),
    ("escape", "Esc"),
    ("tab", "Tab"),
    ("backspace", "BS"),
    ("delete", "Del"),
    ("up", "Up"),
    ("down", "Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "PageUp"),
    ("pagedown", "PageDown"),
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

/// 打鍵（GPUI のキーの形）を、場面の `keys = "…"` の書き方にする（[`parse`] と [`SceneKey::press`] の逆向き）。
///
/// 書けるのは、書き方を読んで GPUI の形にしたときに同じ打鍵になるものだけ（US 配列の ASCII の文字・名前のあるキー・
/// 修飾キーの組・修飾キーだけの 1 打鍵）。書けないもの（ASCII でない文字・F13 以上・知らないキー・修飾キーと
/// 打たれる文字の組が US 配列で打った形と違うもの）は `None`。書いた文字列は、続けて並べても 1 打鍵ずつ読める
/// （`<` そのものは `<lt>` と書く）。
///
/// 文字を打った打鍵（修飾キーが Shift だけかないもの）は、打たれる文字で書く（Shift と `g` は `G`）。
/// ほかの修飾キーの付く打鍵は、修飾キーと Shift なしの文字で書く（Ctrl と Shift と `p` は `<C-S-p>`）
#[must_use]
pub fn notation(press: &Press) -> Option<String> {
    let written = match press {
        Press::ModifierTap(modifier) => format!("<{}>", tap_name(*modifier)),
        Press::Key(key) => key_notation(key)?,
    };
    // 読み直して同じ打鍵になるものだけを返す（違う打鍵として黙って書かない）
    match parse(&written).ok()?.as_slice() {
        [stroke] if stroke.press() == *press => Some(written),
        _ => None,
    }
}

/// キーを 1 つ押す打鍵の書き方の候補（読み直して確かめるのは [`notation`]）
fn key_notation(press: &KeyPress) -> Option<String> {
    let mut chars = press.key.chars();
    let name = match (chars.next(), chars.next()) {
        (Some(base), None) if base.is_ascii_graphic() => {
            let shortcut = press
                .modifiers
                .iter()
                .any(|modifier| *modifier != Modifier::Shift);
            if !shortcut {
                // 文字を打った: 打たれる文字で書く
                let typed = us_char(base, press.modifiers.contains(&Modifier::Shift));
                return Some(if typed == '<' {
                    "<lt>".to_string()
                } else {
                    typed.to_string()
                });
            }
            base.to_string()
        }
        _ => NAMED_NOTATION
            .iter()
            .find(|(gpui_name, _)| *gpui_name == press.key)
            .map(|(_, name)| (*name).to_string())?,
    };
    let mut written = String::from("<");
    for modifier in &press.modifiers {
        written.push(modifier_letter(*modifier));
        written.push('-');
    }
    written.push_str(&name);
    written.push('>');
    Some(written)
}

/// `<C-…>` の前置きの文字
fn modifier_letter(modifier: Modifier) -> char {
    match modifier {
        Modifier::Control => 'C',
        Modifier::Shift => 'S',
        Modifier::Alt => 'A',
        Modifier::Super => 'D',
    }
}

/// 修飾キーだけを押す打鍵の名前（`<Shift>`）
fn tap_name(modifier: Modifier) -> &'static str {
    match modifier {
        Modifier::Control => "Ctrl",
        Modifier::Shift => "Shift",
        Modifier::Alt => "Alt",
        Modifier::Super => "Super",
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

#[cfg(test)]
mod tests {
    use super::*;

    fn press(source: &str) -> Vec<Press> {
        parse(source).unwrap().iter().map(SceneKey::press).collect()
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

    fn with(modifiers: &[Modifier], key: Key) -> SceneKey {
        SceneKey {
            modifiers: modifiers.to_vec(),
            key,
        }
    }

    #[test]
    fn plain_characters_are_typed_one_by_one() {
        assert_eq!(
            parse("Gg?").unwrap(),
            [
                SceneKey::plain(Key::Char('G')),
                SceneKey::plain(Key::Char('g')),
                SceneKey::plain(Key::Char('?'))
            ]
        );
        assert_eq!(parse(" ").unwrap(), [SceneKey::plain(Key::Named("space"))]);
        assert_eq!(parse("").unwrap(), []);
    }

    #[test]
    fn names_in_brackets_ignore_case() {
        assert_eq!(
            parse("<Space>?").unwrap(),
            [
                SceneKey::plain(Key::Named("space")),
                SceneKey::plain(Key::Char('?'))
            ]
        );
        for enter in ["<CR>", "<cr>", "<Enter>", "<RETURN>"] {
            assert_eq!(
                parse(enter).unwrap(),
                [SceneKey::plain(Key::Named("enter"))]
            );
        }
        assert_eq!(
            parse("<Esc>").unwrap(),
            [SceneKey::plain(Key::Named("escape"))]
        );
        assert_eq!(
            parse("<PageDown>").unwrap(),
            [SceneKey::plain(Key::Named("pagedown"))]
        );
        assert_eq!(
            parse("<F12>").unwrap(),
            [SceneKey::plain(Key::Named("f12"))]
        );
        assert_eq!(parse("<lt>").unwrap(), [SceneKey::plain(Key::Char('<'))]);
    }

    #[test]
    fn modifiers_stack_in_a_fixed_order() {
        assert_eq!(
            parse("<C-Enter>").unwrap(),
            [with(&[Modifier::Control], Key::Named("enter"))]
        );
        assert_eq!(
            parse("<S-C-p>").unwrap(),
            [with(&[Modifier::Control, Modifier::Shift], Key::Char('p'))]
        );
        assert_eq!(
            parse("<S-Tab>").unwrap(),
            [with(&[Modifier::Shift], Key::Named("tab"))]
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
                SceneKey::plain(Key::Modifier(Modifier::Shift)),
                SceneKey::plain(Key::Modifier(Modifier::Shift))
            ]
        );
        assert_eq!(
            parse("<Ctrl>").unwrap(),
            [SceneKey::plain(Key::Modifier(Modifier::Control))]
        );
        assert!(parse("<C-Shift>").is_err());
    }

    /// 書ける打鍵の全部の書き方: ふつうの文字（空白も）・修飾キーの組（15 通り）と文字・名前のあるキー
    /// （修飾キーなしも）・修飾キーだけの 1 打鍵。`<C->>` は書けない（`<C-S-.>` と同じ打鍵）
    fn every_notation() -> Vec<String> {
        let mut sources: Vec<String> = (' '..='~')
            .map(|c| {
                if c == '<' {
                    "<lt>".to_string()
                } else {
                    c.to_string()
                }
            })
            .collect();
        for mask in 1..16_u8 {
            let prefix: String = ["C-", "S-", "A-", "D-"]
                .iter()
                .enumerate()
                .filter(|(bit, _)| mask & (1 << bit) != 0)
                .map(|(_, letter)| *letter)
                .collect();
            sources.extend(
                (' '..='~')
                    .filter(|c| *c != '>')
                    .map(|c| format!("<{prefix}{c}>")),
            );
            sources.extend(NAMED.iter().map(|(name, _)| format!("<{prefix}{name}>")));
        }
        sources.extend(NAMED.iter().map(|(name, _)| format!("<{name}>")));
        sources.extend(MODIFIER_TAPS.iter().map(|(name, _)| format!("<{name}>")));
        sources
    }

    /// 書ける打鍵の全部で、書き方を読み直すと元の打鍵に戻る
    #[test]
    fn every_written_press_has_a_notation_that_reads_back() {
        let mut presses = Vec::new();
        for source in every_notation() {
            // 読めないときの文には、書き方が入る
            let strokes = parse(&source).unwrap();
            assert_eq!(strokes.len(), 1, "{source:?} is not one stroke");
            let press = strokes[0].press();
            let written = notation(&press);
            assert!(written.is_some(), "{source:?} ({press:?}) has no notation");
            let written = written.unwrap();
            let read_back: Vec<Press> = parse(&written)
                .unwrap()
                .iter()
                .map(SceneKey::press)
                .collect();
            assert_eq!(read_back, vec![press.clone()], "{source:?} -> {written:?}");
            if !presses.contains(&press) {
                presses.push(press);
            }
        }
        // 同じ打鍵の書き方が重なる（`<S-a>` と `A`、`<C-R>` と `<C-r>`）ので、打鍵の数は書き方より少ない。
        // US 配列の文字のキー 47 個 × 修飾キーの組 16 通り（文字を打つ Shift だけかなしの 2 通りも含む）・
        // 名前のあるキー 27 個 × 16 通り・修飾キーだけ 4 つ
        assert_eq!(presses.len(), 47 * 16 + 27 * 16 + 4);
    }

    #[test]
    fn notations_read_like_scenes() {
        let written = |source: &str| {
            let press = parse(source).unwrap()[0].press();
            notation(&press).unwrap()
        };
        // 文字を打つものは打たれる文字で
        assert_eq!(written("<S-g>"), "G");
        assert_eq!(written("<S-/>"), "?");
        assert_eq!(written("<lt>"), "<lt>");
        assert_eq!(written("<S-,>"), "<lt>");
        assert_eq!(written(" "), "<Space>");
        assert_eq!(written("\n"), "<CR>");
        // ショートカットは修飾キーと Shift なしの文字で（Ctrl と英字は小文字）
        assert_eq!(written("<C-R>"), "<C-r>");
        assert_eq!(written("<C-S-p>"), "<C-S-p>");
        assert_eq!(written("<A-G>"), "<S-A-g>");
        assert_eq!(written("<C-!>"), "<C-S-1>");
        assert_eq!(written("<C-->"), "<C-->");
        assert_eq!(written("<D-s>"), "<D-s>");
        assert_eq!(written("<S-Tab>"), "<S-Tab>");
        assert_eq!(written("<enter>"), "<CR>");
        assert_eq!(written("<Shift>"), "<Shift>");
        assert_eq!(written("<control>"), "<Ctrl>");
        // 続けて並べても 1 打鍵ずつ読める
        let presses = press("a<lt>b<C-r> <Esc>");
        let joined: String = presses
            .iter()
            .map(|press| notation(press).unwrap())
            .collect();
        assert_eq!(joined, "a<lt>b<C-r><Space><Esc>");
        assert_eq!(press(&joined), presses);
    }

    /// 書けない打鍵は `None`（違う打鍵として書かない）
    #[test]
    fn presses_that_scenes_cannot_send_have_no_notation() {
        let none = |modifiers: &[Modifier], key_name: &str, key_char: Option<&str>| {
            notation(&key(modifiers, key_name, key_char))
        };
        // ASCII でない文字・F13 以上・知らないキー・空のキー
        assert_eq!(none(&[], "あ", Some("あ")), None);
        assert_eq!(none(&[], "ä", Some("ä")), None);
        assert_eq!(none(&[], "f13", None), None);
        assert_eq!(none(&[Modifier::Control], "f24", None), None);
        assert_eq!(none(&[], "volumeup", None), None);
        assert_eq!(none(&[], "", None), None);
        // 打たれる文字が US 配列で打った形と違う（JIS 配列の `@` など）・文字がない・ショートカットに文字がある
        assert_eq!(none(&[], "[", Some("@")), None);
        assert_eq!(none(&[], "a", None), None);
        assert_eq!(none(&[Modifier::Control], "a", Some("a")), None);
        // 英字の大文字のキー（US 配列では Shift と小文字のキー）・修飾キーの並びが決まった順でない
        assert_eq!(none(&[Modifier::Shift], "A", Some("A")), None);
        assert_eq!(none(&[Modifier::Shift, Modifier::Control], "p", None), None);
        assert_eq!(
            none(&[Modifier::Control, Modifier::Control], "p", None),
            None
        );
        // GPUI が打鍵を渡すときに足す文字（空白・タブ・改行）つきの形は、場面の再生器が入れる形と違う
        assert_eq!(none(&[], "space", Some(" ")), None);
        assert_eq!(none(&[], "enter", Some("\n")), None);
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
