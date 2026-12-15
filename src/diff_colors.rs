//! 差分の一覧の色: 行の背景（足した行・消した行・印の行）と、変わった文字の塗り。文書の画面と本文の画面が共に使う。
//!
//! 色はテーマの成功・危険・薄い文字の色に濃さを掛けて作る（描くたびにテーマから読む）。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};
use zz_core::layout::row_labels::{FillKind, RowBackground};

/// 行の背景の濃さ（足した行・消した行）
const ROW_OPACITY: f32 = 0.18;

/// 印の行（変わっていない行を省いた印・最後の改行がない印・空き行）の背景の濃さ
const MARKER_OPACITY: f32 = 0.12;

/// 変わった文字の塗りの濃さ
const FILL_OPACITY: f32 = 0.4;

/// 差分の一覧の色
#[derive(Debug, Clone, Copy)]
pub(crate) struct DiffColors {
    added: Hsla,
    removed: Hsla,
    marker: Hsla,
}

impl DiffColors {
    /// 今のテーマの色
    pub(crate) fn current(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            added: theme.success,
            removed: theme.danger,
            marker: theme.muted_foreground,
        }
    }

    /// 行の背景の色（塗らないなら `None`）
    pub(crate) fn row(self, background: RowBackground) -> Option<Hsla> {
        match background {
            RowBackground::Plain => None,
            RowBackground::Added => Some(self.added.opacity(ROW_OPACITY)),
            RowBackground::Removed => Some(self.removed.opacity(ROW_OPACITY)),
            RowBackground::Marker | RowBackground::Filler => {
                Some(self.marker.opacity(MARKER_OPACITY))
            }
        }
    }

    /// 変わった文字の塗りの色
    pub(crate) fn fill(self, kind: FillKind) -> Hsla {
        match kind {
            FillKind::Added => self.added.opacity(FILL_OPACITY),
            FillKind::Removed => self.removed.opacity(FILL_OPACITY),
        }
    }
}
