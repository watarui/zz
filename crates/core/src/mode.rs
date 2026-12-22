//! ステータスバーに出すモード（[`ModeKind`]）。
//!
//! Vim（`next`）と表表示（`app::table`）が今のモードとして返し、モードの色（`config::mode_colors`）と
//! Shell（カーソルの形・フォーカスの置き場所）が読む。設定（`config`）が Vim を知らずにモードごとの色を
//! 持てるよう、定義は Vim より下の層に置く。外からは Vim のモードとして `next::ModeKind` の名前で使う
//! （このモジュールは公開しない）。

use std::fmt;

/// ステータスバーに出すモード
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeKind {
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
    CommandLine,
    /// 置換モード（`R`）
    Replace,
}

impl ModeKind {
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Replace => "REPLACE",
            Self::Visual => "VISUAL",
            Self::VisualLine => "VISUAL LINE",
            Self::VisualBlock => "VISUAL BLOCK",
            Self::CommandLine => "COMMAND",
        }
    }

    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Visual | Self::VisualLine | Self::VisualBlock)
    }

    /// 文字を打つモード（Insert と Replace）。エディタにフォーカスを置き、日本語入力を使えるようにする
    #[must_use]
    pub const fn types_text(self) -> bool {
        matches!(self, Self::Insert | Self::Replace)
    }
}

impl fmt::Display for ModeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}
