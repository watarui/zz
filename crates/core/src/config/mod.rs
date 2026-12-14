//! 設定（`config.toml`）
//!
//! TOML を [`parse`] で一度だけ解析し、検証済みの型（[`Color`]・
//! [`EscapeSequence`]・[`NonBlank`] など）でできた [`AppConfig`] にする（Parse, Don't Validate）。
//! 以降のコードは「色の文字列が壊れていたら」といった防御を持たない。
//!
//! 欠けたキーはデフォルトで補い、不正な値はデフォルトのまま警告にする。
//!
//! 決まりごと:
//! - `window.tabbing`（macOS のウインドウのタブ化）はない。zz は自前のタブバーを使う。
//! - `editor.font_family` の既定は「指定なし」（OS が等幅に選ぶフォント。Linux は fontconfig の `monospace`、
//!   macOS は SF Mono。使えなければエディタコンポーネントの既定のフォント）。OS ごとに入っているフォントが違うため。
//!   VS Code と同じくカンマで区切って候補を並べられ、入っている最初のものを使う（[`FontFamilies`]）。
//!   選んだフォントにない字は、そのあとに書いた入っているフォントから書いた順に借り、Linux ではさらに OS が
//!   言語ごとに等幅に選ぶフォントから借りる（[`fallback_fonts`]）。
//! - 色は文字列ではなく [`Color`] で持つ。

mod font;
mod keys;
pub mod mode_colors;
mod parser;
mod template;
mod types;

pub use font::{
    ChosenFonts, FALLBACK_LANGS, FallbackFont, FallbackSource, FontChoice, FontFamilies,
    FontFamily, fallback_fonts, preferred_mono_font, system_font,
};
pub use keys::{KeysConfig, ShortcutKey};
pub use template::TEMPLATE;

pub use parser::{ConfigError, ConfigWarning, ParseOutcome, parse};
pub use types::{Color, EscapeSequence, FontWeight, NonBlank, TabWidth};

use crate::key::VimKey;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppConfig {
    /// キーの流儀（設定ファイルの一番上の `keymap`）
    pub keymap: KeyStyle,
    pub window: WindowConfig,
    pub editor: EditorConfig,
    pub theme: ThemeConfig,
    pub vim: VimConfig,
    pub cursor: CursorConfig,
    pub invisibles: InvisiblesConfig,
    pub csv: CsvConfig,
    pub files: FilesConfig,
    pub log: LogConfig,
    /// キーの割り当て（`[keys]`）
    pub keys: KeysConfig,
}

/// キーの流儀（`keymap`）。本文と表（CSV / TSV）の両方に効く。
///
/// ON / OFF の `bool` ではなく enum にするのは、流儀を足したときに、分けている所をコンパイラが
/// すべて教えてくれるようにするため（使う側は `==` で比べず `match` で分ける）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KeyStyle {
    /// Vim のキー
    #[default]
    Vim,
    /// Vim を使わない（本文はそのまま打ち、表は表計算ソフトと同じく矢印で動いて打った文字で書き始める）
    Plain,
}

impl ConfigEnum for KeyStyle {
    const CHOICES: &[(&str, Self)] = &[("vim", Self::Vim), ("plain", Self::Plain)];
}

/// ログファイルに書く細かさ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LogConfig {
    pub level: LogLevel,
}

/// ログの細かさ（`log.level`）。下のものほど細かく、上のものをすべて含む
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum LogLevel {
    /// 書かない
    Off,
    Error,
    Warn,
    /// 起動・ファイルの開閉・遅かった処理など（打った文字やファイルの中身は書かない）
    #[default]
    Info,
    /// 状態の変化（フォーカス・選択・タブ）
    Debug,
    /// キーごとの記録。**打った文字が残る**ので、不具合を調べるときだけ使う
    Trace,
}

impl ConfigEnum for LogLevel {
    const CHOICES: &[(&str, Self)] = &[
        ("off", Self::Off),
        ("error", Self::Error),
        ("warn", Self::Warn),
        ("info", Self::Info),
        ("debug", Self::Debug),
        ("trace", Self::Trace),
    ];
}

impl LogLevel {
    /// 設定ファイルや環境変数に書く名前から読む
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::CHOICES
            .iter()
            .find(|(choice, _)| choice.eq_ignore_ascii_case(name))
            .map(|(_, level)| *level)
    }
}

/// CSV / TSV の見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvConfig {
    /// 表（行と列のマス目）で開く（`false` なら、列ごとに色を分けたテキストで開く）
    pub table: bool,
    /// CSV / TSV の行を折り返す（ほかのファイルは `editor.soft_wrap`）。既定は折り返さない（行が長く数も多いので、
    /// 折り返しの計算で開くのが遅くなる。タブごとに `:set wrap` や折り返しのボタンで切り替えられる）
    pub soft_wrap: bool,
}

impl Default for CsvConfig {
    fn default() -> Self {
        Self {
            table: true,
            soft_wrap: false,
        }
    }
}

/// ファイルの記録と開き方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilesConfig {
    /// 最近使ったファイルを覚えておく数（1〜1000）
    pub recent_limit: u32,
    /// git で管理されているファイルを、読み取り専用で開く（解くのは読み取り専用の切り替え）
    pub read_only_tracked: bool,
    /// 保存のとき、末尾に改行がなければ足すか
    pub final_newline: FinalNewline,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            recent_limit: 100,
            read_only_tracked: false,
            final_newline: FinalNewline::Keep,
        }
    }
}

/// 保存のとき、ファイルの末尾に改行がなければ足すか（editorconfig の `insert_final_newline`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FinalNewline {
    /// 足さない（テキストのまま書く）
    #[default]
    Keep,
    /// 足す（書く前に本文にも足す。ふつうの編集なので、元に戻せる）
    Add,
}

impl ConfigEnum for FinalNewline {
    const CHOICES: &[(&str, Self)] = &[("keep", Self::Keep), ("add", Self::Add)];
}

/// ウインドウの枠まわり
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowConfig {
    /// 文字の描き方（字の縁をぼかす方法）
    pub text_rendering: TextRendering,
    /// エラーの知らせを OS の通知にも出す（既定は出さない。ステータスバーにはいつも出す。[`crate::app::os_notice`]）
    pub os_notifications: bool,
    /// CSV / TSV と JSON のテキストのタブに、案内バー（カーソルの所が何かを出す 1 行）を出す（既定は出す。
    /// [`crate::app::guide`]）
    pub guide_bar: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            text_rendering: TextRendering::default(),
            os_notifications: false,
            guide_bar: true,
        }
    }
}

/// 文字の描き方（`window.text_rendering`）。字の縁を灰色の濃淡でぼかすか、画素の赤・緑・青を別々に使って
/// ぼかすか。どちらがきれいに見えるかは画面の解像度と好みによるので、選べるようにする
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextRendering {
    /// OS ごとの既定（GPUI が決める）
    #[default]
    Auto,
    /// 灰色の濃淡（グレースケール）
    Grayscale,
    /// 画素の赤・緑・青を別々に使う（サブピクセル）。画面が対応していなければ灰色の濃淡になる
    Subpixel,
}

impl ConfigEnum for TextRendering {
    const CHOICES: &[(&str, Self)] = &[
        ("auto", Self::Auto),
        ("grayscale", Self::Grayscale),
        ("subpixel", Self::Subpixel),
    ];
}

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct EditorConfig {
    /// `None` なら OS が等幅に選ぶフォント（[`system_font`]。使えなければエディタコンポーネントの既定のフォント）
    pub font_family: Option<FontFamilies>,
    /// 0 より大きく 200 以下
    pub font_size: f64,
    /// 本文の文字の太さ（本文と差分の一覧）
    pub font_weight: FontWeight,
    /// 0.5 以上 5 以下
    pub line_height: f64,
    pub tab_width: TabWidth,
    pub soft_wrap: bool,
    /// 行番号を表示するか
    pub line_numbers: bool,
    /// 行番号の左に変更箇所の印（足した・変えた・消した行）を出すか
    pub change_marks: bool,
    /// カーソルのある行の背景に色を付けるか
    pub highlight_current_line: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: 14.0,
            font_weight: FontWeight::NORMAL,
            line_height: 1.6,
            tab_width: TabWidth::DEFAULT,
            soft_wrap: true,
            line_numbers: true,
            change_marks: true,
            highlight_current_line: true,
        }
    }
}

/// 設定ファイルで文字列として書く列挙型
pub trait ConfigEnum: Sized + Copy + 'static {
    /// 設定ファイルに書く名前と値の組
    const CHOICES: &[(&str, Self)];
}

/// Vim のレジスタと OS のクリップボードのつなぎ方（`vim.clipboard`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipboardSync {
    /// ヤンクも削除もクリップボードに書き、ほかでコピーしたものを `p` で貼る（Vim の `clipboard=unnamedplus`）
    #[default]
    Always,
    /// ヤンクだけクリップボードに書く。削除した文字列は zz の中だけで覚える
    Yank,
    /// クリップボードとやり取りしない（Vim の既定）
    Never,
}

impl ConfigEnum for ClipboardSync {
    const CHOICES: &[(&str, Self)] = &[
        ("always", Self::Always),
        ("yank", Self::Yank),
        ("never", Self::Never),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl ConfigEnum for Appearance {
    const CHOICES: &[(&str, Self)] = &[
        ("system", Self::System),
        ("light", Self::Light),
        ("dark", Self::Dark),
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeConfig {
    pub appearance: Appearance,
    pub preset: NonBlank,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            preset: NonBlank::from_static("zz"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VimConfig {
    /// Insert から Normal へ抜ける 2 文字のシーケンス。空なら無効
    pub escape_sequences: Vec<EscapeSequence>,
    /// 1 以上 5000 以下
    pub escape_timeout_ms: u32,
    pub clipboard: ClipboardSync,
    /// 続きのキーを待ったまま間が空いたら、次に打てるキーをキーガイドに出す
    pub key_guide: bool,
    /// Markdown のリストの項目の行で、`o` `O` が開く行に項目の印を入れる（切ると Neovim と同じく字下げだけ。
    /// Insert モードの Enter はいつも続ける）
    pub open_list_items: bool,
    /// `<Leader>` にするキー（既定は Space。`None` なら使わない）。そのあとのキーは [`KeysConfig::leader`]
    pub leader: Option<VimKey>,
}

impl Default for VimConfig {
    fn default() -> Self {
        Self {
            escape_sequences: vec![EscapeSequence::new('j', 'k'), EscapeSequence::new('k', 'j')],
            escape_timeout_ms: 200,
            clipboard: ClipboardSync::Always,
            key_guide: true,
            open_list_items: true,
            leader: Some(VimKey::Char(' ')),
        }
    }
}

/// カーソルの点滅のしかた（`cursor.blinking`。VS Code の `editor.cursorBlinking` と同じ名前）。
/// 動きそのもの（経過時間ごとの見え方）は [`crate::layout::cursor`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorBlinking {
    /// 見える・消えるを切り替える
    #[default]
    Blink,
    /// 点滅しない
    Solid,
}

impl ConfigEnum for CursorBlinking {
    const CHOICES: &[(&str, Self)] = &[("blink", Self::Blink), ("solid", Self::Solid)];
}

/// カーソルの点滅のしかた（色はテーマの色）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CursorConfig {
    pub blinking: CursorBlinking,
}

/// 不可視文字の表示: 種類ごとの ON / OFF と色。見せるかどうかの設定はなく、開いたタブではいつも見せる
/// （[`Self::SHOWN`]。開いたときのテキストが 1 MiB を超えるタブは見せない。タブごとに `:set list` / `nolist`・
/// メニューで切り替える）
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct InvisiblesConfig {
    /// 改行
    pub newline: bool,
    pub tab: bool,
    /// 半角スペース
    pub space: bool,
    /// 全角スペース
    pub full_width_space: bool,
    /// 制御文字（タブ・改行以外の C0 制御文字と DEL）
    pub control: bool,
    /// `None` なら文字色を薄くした色
    pub color: Option<Color>,
}

impl InvisiblesConfig {
    /// 開いたタブで不可視文字を見せるか（タブごとに切り替えるまで。大きいテキストは別:
    /// [`crate::app::document::TextSize::shows_invisibles`]）
    pub const SHOWN: bool = true;
}

impl Default for InvisiblesConfig {
    fn default() -> Self {
        Self {
            newline: true,
            tab: true,
            space: true,
            full_width_space: true,
            control: true,
            color: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 環境変数の `ZZ_LOG` に書く名前（大文字・小文字は問わない）
    #[test]
    fn log_level_names() {
        assert_eq!(LogLevel::parse("trace"), Some(LogLevel::Trace));
        assert_eq!(LogLevel::parse("DEBUG"), Some(LogLevel::Debug));
        assert_eq!(LogLevel::parse("loud"), None);
    }
}
