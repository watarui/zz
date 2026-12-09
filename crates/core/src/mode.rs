//! ステータスバーに出すモード（[`ModeKind`]）。
//!
//! Vim（`vim`）と表表示（`app::table`）が今のモードとして返し、モードの色（`config::mode_colors`）と
//! Shell（カーソルの形・フォーカスの置き場所）が読む。設定（`config`）が Vim を知らずにモードごとの色を
//! 持てるよう、定義は Vim より下の層に置く。外からは Vim のモードとして `vim::ModeKind` の名前で使う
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

    /// 今の行に印（行の背景と行番号の色）を付けるか。Visual の 3 つのモードでは付けない。
    ///
    /// エディタコンポーネントは選択の終わりの行を今の行として塗る。Visual の選択の終わりはカーソルの行とは
    /// 限らない（行単位の選択の終わりは次の行の頭、上へ伸ばした選択の終わりは起点の側）ので、塗るとカーソルと
    /// 違う行に印が付く。選択の色で範囲は見えているので、Visual の間は印を出さない
    #[must_use]
    pub const fn marks_current_line(self) -> bool {
        !self.is_visual()
    }
}

impl fmt::Display for ModeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 今の行の印を出さないのは Visual の 3 つのモードだけ
    #[test]
    fn only_visual_modes_leave_the_current_line_unmarked() {
        let modes = [
            ModeKind::Normal,
            ModeKind::Insert,
            ModeKind::Visual,
            ModeKind::VisualLine,
            ModeKind::VisualBlock,
            ModeKind::CommandLine,
            ModeKind::Replace,
        ];
        let unmarked: Vec<ModeKind> = modes
            .into_iter()
            .filter(|mode| !mode.marks_current_line())
            .collect();
        assert_eq!(
            unmarked,
            [
                ModeKind::Visual,
                ModeKind::VisualLine,
                ModeKind::VisualBlock
            ]
        );
    }
}
