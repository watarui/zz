//! キーの語彙: 押されたキー・修飾キー・割り当ての表で引く文字のキー・時刻・受け取ったかどうか・回数の上限。
//!
//! テキストの Vim（[`crate::vim`]）と表（[`crate::app::table`]）は、同じ型でキーを受け取る。
//! Shell は GPUI のキーをここの型に 1 か所で直してから、それぞれが使わないキーを除いて渡す。

/// 回数（`3j` の 3 など）の上限（`99999` まで）
pub const MAX_COUNT: usize = 99_999;

/// 押されたキー
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// 文字のキー（Shift を反映済み。`G` など）
    Char(char),
    Escape,
    Enter,
    Backspace,
    Tab,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F2,
}

/// 修飾キー。重なっていたら Platform・Control・Shift の順に 1 つだけを付ける
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Modifier {
    #[default]
    None,
    /// 文字のキーの Shift は [`Key::Char`] に反映済みなので、文字でないキー（矢印・Tab など）にだけ付ける
    Shift,
    /// Ctrl（`Ctrl-r` なら [`Key::Char`] は `'r'`）
    Control,
    /// アプリのショートカットの修飾キー（macOS の Cmd）。Vim も表も受け取らず、エディタやアプリに任せる
    Platform,
}

/// 文字のキー 1 つ（修飾なしか Ctrl 付き）。Vim のキーの割り当ての表（[`crate::vim::keymap`]）で引くキー
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chord {
    Char(char),
    /// Ctrl と文字（`Ctrl-r` なら `'r'`）
    Control(char),
}

impl Chord {
    /// キーガイドに出すキーの書き方。印字できる ASCII の文字だけ（Ctrl 付きとほかの文字は `None`）。空白は `Space`
    #[must_use]
    pub fn label(self) -> Option<&'static str> {
        const PRINTABLE: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";
        match self {
            Self::Char(' ') => Some("Space"),
            Self::Char(ch) => {
                let at = PRINTABLE.find(ch)?;
                PRINTABLE.get(at..at + ch.len_utf8())
            }
            Self::Control(_) => None,
        }
    }
}

/// 単調に増える時刻（ミリ秒）。`jk` で抜けるときの待ち時間に使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Millis(pub u64);

/// キー入力 1 回
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInput {
    pub key: Key,
    pub modifier: Modifier,
    pub at: Millis,
}

impl KeyInput {
    /// 修飾なしのキー
    #[must_use]
    pub const fn plain(key: Key, at: Millis) -> Self {
        Self {
            key,
            modifier: Modifier::None,
            at,
        }
    }
}

/// 状態機械（Vim・表）が起きたことを受け取った結果。`C` はその状態機械の依頼の型
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaction<C> {
    /// 受け取った。依頼を順に当てる（空のこともある）
    Handled(Vec<C>),
    /// 受け取らない。キーをそのまま渡す（エディタや入力欄への文字入力・アプリのショートカット）
    PassThrough,
}

impl<C> Reaction<C> {
    /// 依頼の並び（[`Reaction::PassThrough`] なら空）
    #[must_use]
    pub fn commands(&self) -> &[C] {
        match self {
            Self::Handled(commands) => commands,
            Self::PassThrough => &[],
        }
    }
}
