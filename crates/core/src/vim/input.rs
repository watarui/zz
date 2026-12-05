//! Vim に渡す入力（キー・イベント・画面の情報）

use std::ops::{Range, RangeInclusive};

/// 押されたキー
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// 文字のキー（Shift を反映済み。`G` など）
    Char(char),
    Escape,
    Enter,
    Backspace,
    /// Insert モードでは `smarttab`（次の字下げの幅の倍数の列まで空白を入れる）。ほかのモードでは何もしない
    Tab,
    Left,
    Right,
    Up,
    Down,
}

/// 修飾キー。Vim が見るのは Control だけで、Cmd（Linux では keyd で変換した Ctrl 系）が付いたキーは
/// アプリのショートカットとしてエディタに任せる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Modifier {
    #[default]
    None,
    /// Ctrl（`Ctrl-r` なら [`Key::Char`] は `'r'`）
    Control,
    /// アプリのショートカットの修飾キー（macOS の Cmd）
    Platform,
    /// Shift と矢印キー（範囲を選ぶ）。文字のキーの Shift は [`Key::Char`] に反映済みなので使わない
    Shift,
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

    /// Ctrl 付きの文字
    #[must_use]
    pub const fn control(ch: char, at: Millis) -> Self {
        Self {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at,
        }
    }
}

/// Vim に起きたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    Key(KeyInput),
    /// コマンドラインの文字が変わった（`/` `?` ならインクリメンタル検索する）
    CommandLineChanged(&'a str),
    /// コマンドラインで Enter を押した
    CommandLineSubmitted(&'a str),
    /// コマンドラインを Esc で閉じた
    CommandLineCancelled,
    /// Vim を ON にした・ファイルを開いた。Normal モードにしてカーソルを置ける位置に直す
    Activated,
    /// マウスなどで、Vim の外から選択範囲が変わった
    SelectionChanged,
    /// OS のクリップボードの今の中身（ウインドウに戻ったとき・エディタでコピーしたときに Shell が読む）
    ClipboardRead(&'a str),
}

/// 画面に見えている範囲
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewport {
    /// 見えている行（0 始まり、両端を含む）。`H` `M` `L` で使う。分からなければ `None`
    pub visible_lines: Option<RangeInclusive<usize>>,
    /// 1 画面の行数（`Ctrl-d` `Ctrl-f` で使う）
    pub page_lines: usize,
    /// エディタがカーソルの上下に残す行数（Vim の 'scrolloff'）。`Ctrl-E` `Ctrl-Y` でカーソルをこれより端へ置かない
    /// （置くとエディタが見える所へスクロールし直す）
    pub scroll_margin: usize,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            visible_lines: None,
            page_lines: 30,
            scroll_margin: 0,
        }
    }
}

/// Vim が読むエディタの今の様子
#[derive(Debug, Clone)]
pub struct View<'a, T: ?Sized> {
    pub text: &'a T,
    /// エディタの選択範囲（Normal・Insert モードでは空でカーソルの位置）
    pub selection: Range<usize>,
    pub viewport: Viewport,
    /// 変更の始まりの行（0 始まり、昇順）。`]c` `[c` で飛ぶ先。差分の一覧だけが渡す（ふつうの文書は空）
    pub changes: &'a [usize],
}

impl<'a, T: ?Sized> View<'a, T> {
    /// カーソルの位置だけ（画面の情報は既定値）
    #[must_use]
    pub fn new(text: &'a T, cursor: usize) -> Self {
        Self {
            text,
            selection: cursor..cursor,
            viewport: Viewport::default(),
            changes: &[],
        }
    }
}
