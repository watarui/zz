//! 入力の記録を始める時に写す、タブの今の状態（[`StartingTab`]）と、記録を断るわけ（[`Refusal`]）。記録して
//! いる間にマウスで押した所を、場面の押す所（本文の行と桁）に直す口（[`DocumentView::line_target`]）も置く。
//!
//! 本文は保存と同じ道（文書の文字コードと改行）でバイト列にする。記録した場面は、このバイト列をそのまま
//! 置いてから流し直す（UTF-8 でない文字コード・改行コードを保つため）。

use gpui_kit::base::input::{InputHitArea, RopeExt as _};
use gpui_kit::{App, Pixels, Point};
use zz_core::app::document::{Changes, Location, Override};
use zz_scene::scene::Target;

use super::DocumentView;

/// 写す本文の大きさの上限（バイト。UTF-8 で数える）。超えたら始めずに知らせる
pub const MAX_BODY_BYTES: usize = 100 * 1024 * 1024;

/// 無題のタブの本文を写すときのファイルの名前
const UNTITLED_NAME: &str = "untitled.txt";

/// 記録を始めた時のタブの状態
pub struct StartingTab {
    /// 本文のファイルの名前（開いているファイルの名前。無題のタブは `untitled.txt`）
    pub name: String,
    /// 本文（保存と同じ文字コード・改行のバイト列）。中身のない無題のタブは `None`
    pub bytes: Option<Vec<u8>>,
    /// カーソルの行と桁（1 から。桁は文字で数える）
    pub line: usize,
    pub column: usize,
    /// 場面の頭に書く覚え書き（文字コード・改行・言語・モードと、流し直すと違うもの）
    pub notes: Vec<String>,
}

/// 本文とファイルの名前を持つので、`Debug` は大きさだけを出す
impl std::fmt::Debug for StartingTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartingTab")
            .field("bytes", &self.bytes.as_ref().map(Vec::len))
            .field("notes", &self.notes.len())
            .finish_non_exhaustive()
    }
}

/// 記録を始められないわけ（タブの側で分かるもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// 使い捨てのタブ（キーの台帳・使用回数の表・差分の一覧）。流し直しても同じ中身で開けない
    Disposable,
    /// Markdown のプレビュー（流し直すと本文で開く）
    Preview,
    /// 手で切り替えた表表示（流し直すと設定どおりの表示で開く）
    TableByHand,
    /// 本文が大きすぎる（[`MAX_BODY_BYTES`]）
    TooLarge,
    /// 本文が文字コードで表せない（保存もできない）
    Unencodable,
}

impl Refusal {
    /// ログに書くわけ（`recording.refused reason=…`）
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Disposable => "disposable",
            Self::Preview => "preview",
            Self::TableByHand => "table_by_hand",
            Self::TooLarge => "too_large",
            Self::Unencodable => "unencodable",
        }
    }
}

impl DocumentView {
    /// 記録を始める時のタブの状態を写す（始められなければそのわけ）
    ///
    /// # Errors
    ///
    /// 使い捨てのタブ・プレビュー・手で切り替えた表表示・大きすぎる本文・文字コードで表せない本文
    pub fn starting_tab(&self, cx: &App) -> Result<StartingTab, Refusal> {
        if self.is_disposable() || self.listing_lines().is_some() {
            return Err(Refusal::Disposable);
        }
        if self.shows_preview() {
            return Err(Refusal::Preview);
        }
        let snapshot = self.document.snapshot();
        if snapshot.options.table != Override::FollowConfig {
            return Err(Refusal::TableByHand);
        }
        let editor = self.editor.read(cx);
        let rope = editor.text();
        if rope.len() > MAX_BODY_BYTES {
            return Err(Refusal::TooLarge);
        }
        let untitled = snapshot.location == Location::Untitled;
        let name = self.path().and_then(|path| path.file_name()).map_or_else(
            || UNTITLED_NAME.to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let text = self.text(cx);
        let bytes = if untitled && text.is_empty() {
            None
        } else {
            let line_endings = self.document.save_line_endings(&text, None);
            let encoded = zz_core::encoding::encode(&text, snapshot.encoding, &line_endings)
                .map_err(|_| Refusal::Unencodable)?;
            Some(encoded.into_owned())
        };
        let offset = editor.cursor();
        let point = rope.offset_to_point(offset);
        let line_text = rope.slice_line(point.row).to_string();
        let column = line_text
            .get(..point.column)
            .map_or(0, |before| before.chars().count())
            + 1;
        let mode = self.active_vim_mode().map_or_else(
            || "without Vim".to_string(),
            |mode| format!("Vim mode {mode:?}"),
        );
        let endings = snapshot.line_endings;
        let endings = if endings.is_uniform() {
            endings.line.display_name().to_string()
        } else {
            format!(
                "{} (in cells {})",
                endings.line.display_name(),
                endings.in_cell.display_name()
            )
        };
        let mut notes = vec![format!(
            "the file: {name}, {}, line endings {endings}, {}, {mode}",
            snapshot.encoding.display_name(),
            snapshot.language.name(),
        )];
        if untitled && bytes.is_some() {
            notes.push(format!(
                "an untitled tab: its text is copied as {UNTITLED_NAME}"
            ));
        }
        if snapshot.changes == Changes::Unsaved {
            notes.push(
                "unsaved changes: the scene starts from the text as it was, already saved"
                    .to_string(),
            );
        }
        Ok(StartingTab {
            name,
            bytes,
            line: point.row + 1,
            column,
            notes,
        })
    }

    /// 押した所（ウインドウの座標）を、本文の行と桁（どちらも 1 から。桁は文字で数える）にする。押すとカーソルが
    /// 来る所（上流の当たりの判定）で数える。表表示・本文の外・行番号の欄・折り返しの間なら `None`
    pub fn line_target(&self, at: Point<Pixels>, cx: &App) -> Option<Target> {
        if self.body.table().is_some() {
            return None;
        }
        let state = self.editor.read(cx);
        let hit = state.hit_test(at)?;
        let InputHitArea::Text { offset, .. } = hit.area else {
            return None;
        };
        let row = hit.row.filter(|_| !hit.spacer)?;
        let text = state.text();
        let mut bytes = text.line_start_offset(row);
        let mut column = 1;
        for ch in text.slice_line(row).chars() {
            if bytes >= offset {
                break;
            }
            bytes += ch.len_utf8();
            column += 1;
        }
        Some(Target::Line {
            line: row + 1,
            column,
        })
    }

    /// 本文の 1 行の高さ（論理ピクセル。トラックパッドのホイールを行に直す）。表表示・まだ描いていなければ `None`
    pub fn body_line_height(&self, cx: &App) -> Option<f64> {
        if self.body.table().is_some() {
            return None;
        }
        let height = self.editor.read(cx).line_height()?;
        Some(f64::from(height.as_f32()))
    }

    /// テストが押す所: 本文のバイトの位置 `offset` の文字の左半分（ウインドウの座標）。まだ描いていなければ `None`
    #[cfg(test)]
    pub fn point_at_offset(&self, offset: usize, cx: &App) -> Option<Point<Pixels>> {
        let caret = self.editor.read(cx).range_to_bounds(&(offset..offset))?;
        Some(gpui_kit::point(
            caret.left() + gpui_kit::px(2.),
            caret.center().y,
        ))
    }
}
