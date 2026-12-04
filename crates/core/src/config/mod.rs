//! 設定（`config.toml`）
//!
//! TOML を [`parse`] で一度だけ解析し、検証済みの型（[`Color`]・[`Palette`]・
//! [`EscapeSequence`]・[`NonBlank`] など）でできた [`AppConfig`] にする（Parse, Don't Validate）。
//! 以降のコードは「色の文字列が壊れていたら」といった防御を持たない。
//!
//! 欠けたキーはデフォルトで補い、不正な値はデフォルトのまま警告にする。
//!
//! 決まりごと:
//! - `window.tabbing`（macOS のウインドウのタブ化）はない。zz は自前のタブバーを使う。
//! - `editor.font_family` の既定は「指定なし」（エディタ部品の既定のフォント）。
//!   OS ごとに入っているフォントが違うため。
//! - 色は文字列ではなく [`Color`]、CSV の色は空にできない [`Palette`] で持つ。

pub mod edit;
mod parser;
mod template;
mod types;

pub use template::TEMPLATE;

pub use parser::{ConfigError, ConfigWarning, ParseOutcome, parse};
pub use types::{Color, EscapeSequence, NonBlank, Palette};

use crate::vim::ModeKind;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppConfig {
    pub window: WindowConfig,
    pub editor: EditorConfig,
    pub theme: ThemeConfig,
    pub vim: VimConfig,
    pub cursor: CursorConfig,
    pub invisibles: InvisiblesConfig,
    pub csv: CsvConfig,
    pub files: FilesConfig,
    pub ai: AiConfig,
    /// 利用者が書いたコマンド（`[[commands]]`。書いた順）
    pub commands: Vec<UserCommand>,
}

/// 利用者が書いたコマンド（`[[commands]]` の 1 つ）。
///
/// UUID の生成や Base64 などの変換は組み込まず、シェルのコマンドで書いてもらう
/// （入れたい道具は人ごとに違い、シェルにはすでに揃っているため）。
/// コマンドパレットに並び、キーも割り当てられる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCommand {
    /// パレットに出す名前
    pub name: NonBlank,
    /// ログインシェルで実行するコマンド
    pub run: NonBlank,
    pub input: CommandInput,
    pub output: CommandOutput,
    /// 割り当てるキー（`secondary-shift-u` など。`secondary` は macOS で Cmd、Linux で Ctrl）。
    /// 書き方が正しいかは、キーを割り当てる画面の側で確かめる
    pub key: Option<NonBlank>,
}

/// コマンドに標準入力で渡すもの
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandInput {
    /// 選択範囲。何も選んでいなければファイル全体
    #[default]
    Selection,
    /// 何も渡さない（生成するコマンド向け）。結果は選択範囲かカーソルの位置に入れる
    None,
}

impl ConfigEnum for CommandInput {
    const CHOICES: &[(&str, Self)] = &[("selection", Self::Selection), ("none", Self::None)];
}

/// コマンドの標準出力の使い道
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandOutput {
    /// 渡した範囲（`input = "none"` なら選択範囲かカーソルの位置）を置き換える
    #[default]
    Replace,
    /// 選択範囲の後ろ（選んでいなければカーソルの位置）に入れる
    Insert,
    /// クリップボードにコピーする
    Clipboard,
    /// ステータスバーに出す
    Show,
}

impl ConfigEnum for CommandOutput {
    const CHOICES: &[(&str, Self)] = &[
        ("replace", Self::Replace),
        ("insert", Self::Insert),
        ("clipboard", Self::Clipboard),
        ("show", Self::Show),
    ];
}

/// CSV / TSV の見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvConfig {
    /// 表（行と列のマス目）で開く（`false` なら、列ごとに色を分けたテキストで開く）
    pub table: bool,
}

impl Default for CsvConfig {
    fn default() -> Self {
        Self { table: true }
    }
}

/// ファイルの記録
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilesConfig {
    /// 最近使ったファイルを覚えておく数（1〜1000）
    pub recent: u32,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self { recent: 100 }
    }
}

/// ウインドウの枠まわり
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowConfig {
    /// タイトルバーにコマンドパレットの入力欄を常に出す（`false` なら小さなアイコンだけ）
    pub command_bar: bool,
}

/// AI に頼むときに呼ぶコマンド
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConfig {
    /// ログインシェルで実行する。指示と対象のテキストを標準入力に渡し、標準出力を結果として使う
    pub command: NonBlank,
    /// 大きなテキスト（[`crate::app::ai::MAX_INPUT_BYTES`] を超えるもの）に使うコマンド。
    /// テキストの写しだけを置いた空のフォルダで実行し、AI にそのファイルを読んで調べてもらう
    pub file_command: NonBlank,
}

impl AiConfig {
    /// 既定の `claude -p` は、渡したテキストだけを見るようにする:
    /// ツール（ファイルの読み書き・コマンド実行）と MCP サーバーを使わせず、やり取りを `~/.claude` に残さない
    pub const DEFAULT_COMMAND: &str =
        "claude -p --tools '' --strict-mcp-config --no-session-persistence";

    /// 既定の大きなテキスト向けのコマンド: 読むツール（Read・Grep）だけを使わせ、
    /// `--restricted` でファイルのツールを作業フォルダ（写しだけを置いた空のフォルダ）に閉じ込める
    pub const DEFAULT_FILE_COMMAND: &str = "claude -p --restricted --tools Read,Grep --allowedTools Read,Grep --strict-mcp-config --no-session-persistence";
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            command: NonBlank::from_static(Self::DEFAULT_COMMAND),
            file_command: NonBlank::from_static(Self::DEFAULT_FILE_COMMAND),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorConfig {
    /// `None` ならエディタ部品の既定のフォント
    pub font_family: Option<NonBlank>,
    /// 0 より大きく 200 以下
    pub font_size: f64,
    /// 0.5 以上 5 以下
    pub line_height: f64,
    /// 1 以上 16 以下
    pub tab_width: u32,
    pub soft_wrap: bool,
    /// 行番号を表示するか
    pub line_numbers: bool,
    /// 折り返す位置
    pub wrap_at: WrapPosition,
    /// カーソルのある行の背景に色を付けるか
    pub highlight_current_line: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: 14.0,
            line_height: 1.6,
            tab_width: 4,
            soft_wrap: true,
            line_numbers: true,
            wrap_at: WrapPosition::Character,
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

/// 折り返す位置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrapPosition {
    /// 幅に達した文字で折り返す（CSV のようにスペースのないデータ向け）
    #[default]
    Character,
    /// 単語の切れ目で折り返す
    Word,
}

impl ConfigEnum for WrapPosition {
    const CHOICES: &[(&str, Self)] = &[("character", Self::Character), ("word", Self::Word)];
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
    /// `None` ならプリセットの色を使う
    pub background: Option<Color>,
    pub foreground: Option<Color>,
    /// CSV / TSV の列ごとの色。`None` ならプリセットのパレットを使う
    pub csv_palette: Option<Palette>,
    /// カーソルのある行の背景色。`None` なら文字色をごく薄くした色
    pub current_line: Option<Color>,
    /// 選択範囲の色（半透明で文字の下に重ねる）。`None` なら青
    pub selection: Option<Color>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            preset: NonBlank::from_static("One"),
            background: None,
            foreground: None,
            csv_palette: None,
            current_line: None,
            selection: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VimConfig {
    pub enabled: bool,
    /// Insert から Normal へ抜ける 2 文字のシーケンス。空なら無効
    pub escape_sequences: Vec<EscapeSequence>,
    /// 1 以上 5000 以下
    pub escape_timeout_ms: u32,
    pub clipboard: ClipboardSync,
    /// ステータスバーのモード表示をモードごとの色にする
    pub mode_colors: bool,
    pub normal_color: Color,
    pub insert_color: Color,
    pub visual_color: Color,
    pub command_color: Color,
}

impl VimConfig {
    /// ステータスバーのモード表示の色。`mode_colors` が OFF なら `None`（色を付けない）
    #[must_use]
    pub fn mode_color(&self, mode: ModeKind) -> Option<Color> {
        self.mode_colors.then_some(match mode {
            ModeKind::Normal => self.normal_color,
            ModeKind::Insert => self.insert_color,
            ModeKind::Visual | ModeKind::VisualLine | ModeKind::VisualBlock => self.visual_color,
            ModeKind::Command => self.command_color,
        })
    }
}

impl Default for VimConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            escape_sequences: vec![EscapeSequence::new('j', 'k'), EscapeSequence::new('k', 'j')],
            escape_timeout_ms: 200,
            clipboard: ClipboardSync::Always,
            mode_colors: true,
            normal_color: Color::rgb(0x45, 0x85, 0xF5),
            insert_color: Color::rgb(0x33, 0xA8, 0x5C),
            visual_color: Color::rgb(0xED, 0x85, 0x21),
            command_color: Color::rgb(0x9E, 0x61, 0xE6),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    /// 文字を覆う四角
    Block,
    /// 縦線
    Bar,
    /// 下線
    Underline,
}

impl ConfigEnum for CursorShape {
    const CHOICES: &[(&str, Self)] = &[
        ("block", Self::Block),
        ("bar", Self::Bar),
        ("underline", Self::Underline),
    ];
}

/// カーソルの色と形。形は Vim のモードごとに決める（Vim OFF のときは `insert` を使う）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorConfig {
    /// `None` なら文字色
    pub color: Option<Color>,
    pub normal: CursorShape,
    pub insert: CursorShape,
    pub visual: CursorShape,
    pub blink: bool,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            color: None,
            normal: CursorShape::Block,
            insert: CursorShape::Bar,
            visual: CursorShape::Block,
            blink: true,
        }
    }
}

/// 不可視文字の表示。`show` が全体の ON / OFF で、残りは種類ごとの ON / OFF。
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct InvisiblesConfig {
    pub show: bool,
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

impl Default for InvisiblesConfig {
    fn default() -> Self {
        Self {
            show: false,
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

    #[test]
    fn モードの色は設定の色でオフなら付けない() {
        let config = VimConfig::default();
        assert_eq!(
            config.mode_color(ModeKind::VisualLine),
            Some(config.visual_color)
        );
        assert_eq!(
            config.mode_color(ModeKind::Command),
            Some(config.command_color)
        );
        let plain = VimConfig {
            mode_colors: false,
            ..VimConfig::default()
        };
        assert_eq!(plain.mode_color(ModeKind::Normal), None);
    }
}
