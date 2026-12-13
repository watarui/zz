//! 案内バー: 本文の下・ステータスバーの上の 1 行（高さ 24 px）に、カーソルの所が何であるかを文字で出す。
//!
//! ファイルの形式によらない 1 つの部品。出す種類（[`GuideKind`]）と中身（[`Guide`]）は Core（`app::guide`）が決め、
//! ここは種類を決め直し、索引を裏で作り、中身を今の言語の文にして 1 か所で描く。
//!
//! - 固定長のレコード: カーソルの行 1 行から、描くたびに求める（文は [`ReadoutText`]）。項目の入力欄を開いている間は、
//!   入れ物の中身を入力欄にする（入れ物の名前・高さ・地の色は同じなので、本文の高さが動かない）
//! - CSV / TSV: 表表示と同じ索引（`Sheet`）を、JSON: 値の範囲の表（`JsonOutline`）を、置いたときはすぐ、打ったときは
//!   打ち終えて [`INDEX_DELAY`] 待ってから裏で作る。作り直している間は、最後に出した案内をそのまま出す（打つたびに
//!   案内が消えて点滅しないように）。新しく始めるときは前の仕事を捨てるので、古い索引は届かない。JSON は本文が
//!   [`LARGE_TEXT_BYTES`] を超えたら作らず、薄い色の文を出す
//! - JSON Lines: カーソルの行 1 行から、描くたびに求める
//!
//! 出す種類は描くたびに決め直す（言語・本文の種類・設定のどれが変わっても、描き直しでここを通る）。対象のタブでは、
//! 中身が空でも場所を取る（カーソルを動かしても本文の高さが変わらない）。
//!
//! 列の名前・キー・値は本文の文字なので、ログには書かない（種類と数だけ）。

use std::time::{Duration, Instant};

use gpui_kit::base::input::{EditorState, RopeExt as _};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Task, TestSupportExt as _, div, px,
};
use zz_core::app::document::{Document, LARGE_TEXT_BYTES};
use zz_core::app::guide::{
    Guide, GuideBodyKind, GuideKind, INDEX_DELAY, JsonGuide, TOO_LARGE, TableGuide, json_guide,
    json_line_guide, table_guide,
};
use zz_core::app::records::{FieldMasking, readout_with};
use zz_core::config::WindowConfig;
use zz_core::json_outline::{JsonOutline, JsonStep};
use zz_core::layout::LONG_LINE_BYTES;
use zz_core::records::RecordLayout;
use zz_core::sheet::a1::column_label;
use zz_core::sheet::{Delimiter, Sheet};
use zz_core::text::TextSource as _;

use super::records::{MASKING_OFF_ID, ReadoutText};
use super::{Body, DocumentView};
use crate::rope_text::RopeText;

/// 案内バー（テストと場面が探す名前）
pub(super) const GUIDE_BAR_ID: &str = "guide-bar";
/// 案内バーの左（カーソルの所が何か）
pub(super) const GUIDE_LEFT_ID: &str = "guide-left";
/// 案内バーの右（位置の補足）
pub(super) const GUIDE_RIGHT_ID: &str = "guide-right";

/// 案内バーの高さ
const HEIGHT: f32 = 24.;

/// JSON の経路の段の間に置く記号
const STEP_SEPARATOR: &str = " › ";

/// 案内バーの状態
pub(super) struct GuideBarView {
    /// エディタコンポーネント（テキストとカーソルの行を読む）
    editor: Entity<EditorState>,
    placed: Placed,
    /// 最後に描いたときのカーソルと文（描いているカーソルを渡されたか・伏せた値が出ていないかを、テストで見る）
    #[cfg(test)]
    drawn: Option<(usize, GuideText)>,
}

/// 出している種類
enum Placed {
    /// 出さない
    Off,
    /// 固定長のレコード（描くたびにカーソルの行から求める）
    Records,
    /// JSON Lines（描くたびにカーソルの行から求める）
    JsonLines,
    /// 全文から索引を作る種類（CSV / TSV と JSON。最後の案内を持って大きいので箱に入れる）
    Indexed(Box<Indexed>),
}

/// 全文から作る索引と、作り直している間に出す案内
struct Indexed {
    source: Source,
    /// 今のテキストから作った索引（打ってから作り終えるまでは `None`）
    index: Option<Index>,
    /// 待ってから作る裏の仕事（捨てると止まる）
    building: Option<Task<()>>,
    /// 最後に描いた中身（索引が `None` の間に出す。最初の索引ができるまでは `None` で、左右とも空）
    last: Option<Guide>,
}

/// 何から索引を作るか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Table(Delimiter),
    Json,
}

impl Source {
    /// ログに書く種類の名前
    const fn name(self) -> &'static str {
        match self {
            Self::Table(_) => "table",
            Self::Json => "json",
        }
    }
}

/// 作り終えた索引
enum Index {
    /// CSV / TSV の索引と、作ったときのテキスト（見出しのセルの値を読む）
    Table { sheet: Sheet, text: String },
    /// JSON の値の範囲の表
    Json(JsonOutline),
    /// JSON の本文が大きいので作らなかった
    TooLarge,
}

/// 案内バーの文と色
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GuideText {
    pub(super) left: String,
    pub(super) right: String,
    pub(super) left_tone: Tone,
    /// 右を注意の色にするか
    pub(super) right_warns: bool,
}

/// 左の文の色
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tone {
    /// ふつう（バーの文の色）
    #[default]
    Plain,
    /// 注意の色
    Warning,
    /// 薄い色（大きい JSON で経路を出さないとき）
    Faint,
}

impl GuideBarView {
    pub(super) const fn new(editor: Entity<EditorState>) -> Self {
        Self {
            editor,
            placed: Placed::Off,
            #[cfg(test)]
            drawn: None,
        }
    }

    /// 出す種類を決め直す（描くたびに呼ぶ。前と同じなら何もしない）。CSV / TSV と JSON は、待たずに索引を作る
    pub(super) fn place(
        &mut self,
        document: &Document,
        body: &Body,
        window: WindowConfig,
        cx: &mut Context<DocumentView>,
    ) {
        let extension = document
            .path()
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str());
        let kind = GuideKind::of(document.language(), extension, body_kind(body), window);
        if kind == self.kind() {
            return;
        }
        self.placed = match kind {
            None => Placed::Off,
            Some(GuideKind::Records) => Placed::Records,
            Some(GuideKind::JsonLines) => Placed::JsonLines,
            Some(GuideKind::Table(delimiter)) => {
                Placed::Indexed(Box::new(Indexed::new(Source::Table(delimiter))))
            }
            Some(GuideKind::Json) => Placed::Indexed(Box::new(Indexed::new(Source::Json))),
        };
        log::debug!("guide.placed kind={}", kind_name(kind));
        self.build_after(Duration::ZERO, cx);
    }

    /// 今出している種類
    fn kind(&self) -> Option<GuideKind> {
        match &self.placed {
            Placed::Off => None,
            Placed::Records => Some(GuideKind::Records),
            Placed::JsonLines => Some(GuideKind::JsonLines),
            Placed::Indexed(indexed) => Some(match indexed.source {
                Source::Table(delimiter) => GuideKind::Table(delimiter),
                Source::Json => GuideKind::Json,
            }),
        }
    }

    /// テキストが変わった: 索引を捨て、打ち終えて [`INDEX_DELAY`] 待ってから作り直す（前の仕事は捨てる）。その間は
    /// 最後に出した案内のまま
    pub(super) fn text_changed(&mut self, cx: &mut Context<DocumentView>) {
        if let Placed::Indexed(indexed) = &mut self.placed {
            indexed.index = None;
            self.build_after(INDEX_DELAY, cx);
        }
    }

    /// `wait` だけ待ってから、待ち終えたときのテキスト（Rope。裏で文字列にする）から索引を裏で作る（前の仕事は
    /// 捨てる。索引を作る種類でなければ何もしない）
    fn build_after(&mut self, wait: Duration, cx: &mut Context<DocumentView>) {
        let Placed::Indexed(indexed) = &mut self.placed else {
            return;
        };
        let source = indexed.source;
        indexed.building = Some(cx.spawn(async move |view, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(rope) =
                view.update(cx, |this, cx| this.guide_bar.editor.read(cx).text().clone())
            else {
                return;
            };
            let bytes = rope.len();
            if source == Source::Json && bytes > LARGE_TEXT_BYTES {
                log::debug!("guide.too_large bytes={bytes}");
                let _ = view.update(cx, |this, cx| this.guide_bar.indexed(Index::TooLarge, cx));
                return;
            }
            let (index, elapsed) = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("guide.index");
                    let started = Instant::now();
                    let text = rope.to_string();
                    let index = match source {
                        Source::Table(delimiter) => Index::Table {
                            sheet: Sheet::parse(&text, delimiter),
                            text,
                        },
                        Source::Json => Index::Json(JsonOutline::scan(&text)),
                    };
                    (index, started.elapsed())
                })
                .await;
            log::debug!(
                "guide.indexed kind={} bytes={bytes} ms={}",
                source.name(),
                elapsed.as_millis()
            );
            let _ = view.update(cx, |this, cx| this.guide_bar.indexed(index, cx));
        }));
    }

    /// 索引を作り終えた（この間にテキストが変わっていれば、この仕事は捨てられていて、ここへは来ない）
    fn indexed(&mut self, index: Index, cx: &mut Context<DocumentView>) {
        if let Placed::Indexed(indexed) = &mut self.placed {
            indexed.index = Some(index);
            cx.notify();
        }
    }

    /// 固定長のレコードの、`cursor` の項目の案内（固定長の種類を出していなければ `None`）
    pub(super) fn readout(
        &self,
        document: &Document,
        cursor: usize,
        cx: &App,
    ) -> Option<zz_core::app::records::RecordReadout> {
        let Placed::Records = self.placed else {
            return None;
        };
        let layout = document.language().records()?;
        Some(readout_with(
            layout,
            &RopeText(self.editor.read(cx).text()),
            cursor,
            document.field_masking(),
            &document.code_widths(),
        ))
    }

    /// `cursor`（描いているカーソル）の中身と、その文。`None` は空（左右とも空で、場所は取る）
    fn guide(&mut self, document: &Document, cursor: usize, cx: &App) -> Option<Guide> {
        match self.placed {
            Placed::Off => return None,
            Placed::Records => return self.readout(document, cursor, cx).map(Guide::Records),
            Placed::JsonLines => return Some(Guide::Json(self.json_line(cursor, cx))),
            Placed::Indexed(_) => {}
        }
        let Placed::Indexed(indexed) = &mut self.placed else {
            return None;
        };
        let Some(index) = &indexed.index else {
            return indexed.last.clone();
        };
        let guide = match index {
            Index::Table { sheet, text } => {
                table_guide(sheet, text, cursor, document.header_row()).map(Guide::Table)
            }
            Index::Json(outline) => Some(Guide::Json(json_guide(outline, cursor))),
            Index::TooLarge => Some(Guide::TooLarge),
        };
        indexed.last.clone_from(&guide);
        guide
    }

    /// JSON Lines の、カーソルの行の経路（行が長すぎれば、中身を取り出さずに空）
    fn json_line(&self, cursor: usize, cx: &App) -> JsonGuide {
        let text = self.editor.read(cx).text();
        let cursor = cursor.min(text.len());
        let row = RopeText(text).line_of(cursor);
        let start = text.line_start_offset(row);
        let end = text.line_end_offset(row);
        if end - start > LONG_LINE_BYTES {
            return JsonGuide::default();
        }
        json_line_guide(&text.slice(start..end).to_string(), cursor - start)
    }

    /// 案内バー（出さない種類なら `None`）。`cursor` は描いているカーソル。`editing` は項目の入力欄を開いている間の
    /// 中身（入れ物の中身をこれにする）
    pub(super) fn render(
        &mut self,
        document: &Document,
        cursor: usize,
        editing: Option<AnyElement>,
        cx: &App,
    ) -> Option<AnyElement> {
        if let Placed::Off = self.placed {
            return None;
        }
        let unmasked = matches!(self.placed, Placed::Records)
            && shows_masked_fields(document.language().records(), document.field_masking());
        let theme = cx.theme();
        let masking_off = || {
            div()
                .id(MASKING_OFF_ID)
                .flex_none()
                .text_color(theme.warning)
                .child(crate::i18n::t("Masked fields shown"))
                .test_support()
        };
        let bar = h_flex()
            .id(GUIDE_BAR_ID)
            .h(px(HEIGHT))
            .flex_none()
            .px_3()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .text_color(theme.muted_foreground);
        if let Some(editing) = editing {
            let bar = bar
                .child(editing)
                .when(unmasked, |this| this.child(masking_off()))
                .test_support();
            return Some(bar.into_any_element());
        }
        let shown = self
            .guide(document, cursor, cx)
            .map_or_else(GuideText::default, |guide| {
                GuideText::of(&guide, crate::i18n::language())
            });
        let left_color = match shown.left_tone {
            Tone::Plain => theme.muted_foreground,
            Tone::Warning => theme.warning,
            Tone::Faint => faint(theme.muted_foreground),
        };
        let right_color = if shown.right_warns {
            theme.warning
        } else {
            theme.muted_foreground
        };
        // 幅が足りなければ、左を折り返さずに切り詰める（右は縮めない）
        let bar = bar
            .justify_between()
            .child(
                div()
                    .id(GUIDE_LEFT_ID)
                    .min_w_0()
                    .truncate()
                    .text_color(left_color)
                    .child(shown.left.clone())
                    .test_support(),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_4()
                    .when(unmasked, |this| this.child(masking_off()))
                    .child(
                        div()
                            .id(GUIDE_RIGHT_ID)
                            .text_color(right_color)
                            .child(shown.right.clone())
                            .test_support(),
                    ),
            )
            .test_support();
        #[cfg(test)]
        {
            self.drawn = Some((cursor, shown));
        }
        Some(bar.into_any_element())
    }

    /// 最後に描いたときのカーソルと文（テストで確かめる）
    #[cfg(test)]
    pub(super) const fn drawn(&self) -> Option<&(usize, GuideText)> {
        self.drawn.as_ref()
    }

    /// 索引を作り終えているか（テストで確かめる。索引を作る種類でなければ `false`）
    #[cfg(test)]
    pub(super) fn is_indexed(&self) -> bool {
        matches!(&self.placed, Placed::Indexed(indexed) if indexed.index.is_some())
    }
}

impl Indexed {
    const fn new(source: Source) -> Self {
        Self {
            source,
            index: None,
            building: None,
            last: None,
        }
    }
}

/// 本文の種類を、案内バーから見て分けたもの
const fn body_kind(body: &Body) -> GuideBodyKind {
    match body {
        Body::Text => GuideBodyKind::Text,
        Body::DiffListing(_) => GuideBodyKind::DiffListing,
        Body::Table { .. } => GuideBodyKind::Table,
        Body::Preview(_) => GuideBodyKind::Preview,
    }
}

/// ログに書く種類の名前
const fn kind_name(kind: Option<GuideKind>) -> &'static str {
    match kind {
        None => "none",
        Some(GuideKind::Records) => "records",
        Some(GuideKind::Table(_)) => "table",
        Some(GuideKind::Json) => "json",
        Some(GuideKind::JsonLines) => "json_lines",
    }
}

/// 伏せる項目のある定義で、見せているか（バーの右に印を出す）
fn shows_masked_fields(layout: Option<&RecordLayout>, masking: FieldMasking) -> bool {
    masking == FieldMasking::Unmasked && layout.is_some_and(RecordLayout::has_masked_field)
}

/// 薄い色（バーの文の色を、地に寄せる）
fn faint(color: Hsla) -> Hsla {
    color.opacity(0.6)
}

impl GuideText {
    /// 中身を `language` の文にする
    pub(super) fn of(guide: &Guide, language: zz_core::i18n::UiLanguage) -> Self {
        match guide {
            Guide::Records(readout) => {
                let text = ReadoutText::of(readout, language);
                Self {
                    left: text.left,
                    right: text.right,
                    left_tone: if text.left_warns {
                        Tone::Warning
                    } else {
                        Tone::Plain
                    },
                    right_warns: text.right_warns,
                }
            }
            Guide::Table(table) => table_text(table, language),
            Guide::Json(json) => Self {
                left: json_path(json),
                ..Self::default()
            },
            Guide::TooLarge => Self {
                left: zz_core::i18n::Message::new(TOO_LARGE).render(language),
                left_tone: Tone::Faint,
                ..Self::default()
            },
        }
    }
}

/// CSV / TSV の文: 左に「列の名前 · 列の英字」（名前がなければ英字だけ）、右に「列の番号 / この行のセルの数」。見出しの
/// 行とセルの数が違えば、右を注意の色にする
fn table_text(table: &TableGuide, language: zz_core::i18n::UiLanguage) -> GuideText {
    let letter = column_label(table.column);
    let left = match table.name() {
        Some(name) => zz_core::message!("{} · {}", name, letter).render(language),
        None => letter,
    };
    GuideText {
        left,
        right: format!("{} / {}", table.column + 1, table.cells),
        left_tone: Tone::Plain,
        right_warns: table.cell_count_differs(),
    }
}

/// JSON の経路の文（`servers › 0 › name`。頭で省いた段があれば、頭を `…` にする）
fn json_path(json: &JsonGuide) -> String {
    let steps = json.steps.iter().map(|step| match step {
        JsonStep::Key(key) => key.clone(),
        JsonStep::Index(index) => index.to_string(),
    });
    let steps: Vec<String> = if json.skipped > 0 {
        std::iter::once("…".to_string()).chain(steps).collect()
    } else {
        steps.collect()
    };
    steps.join(STEP_SEPARATOR)
}

#[cfg(test)]
mod tests {
    use zz_core::app::guide::TableGuideHeader;
    use zz_core::i18n::UiLanguage;

    use super::*;

    fn table(column: usize, cells: usize, header: TableGuideHeader) -> Guide {
        Guide::Table(TableGuide {
            column,
            cells,
            header,
        })
    }

    /// 見出しのある CSV は、左に列の名前と英字、右に列の番号とこの行のセルの数を出す
    #[test]
    fn a_table_shows_the_column_name_and_letter() {
        let guide = table(
            2,
            8,
            TableGuideHeader::Present {
                name: Some("amount".to_string()),
                cells: 8,
            },
        );
        let en = GuideText::of(&guide, UiLanguage::En);
        assert_eq!(
            (en.left.as_str(), en.right.as_str(), en.right_warns),
            ("amount · C", "3 / 8", false)
        );
        assert_eq!(GuideText::of(&guide, UiLanguage::Ja).left, "amount・C");
    }

    /// 見出しなしのタブ・空の見出しのセルは英字だけ。見出しの行とセルの数が違えば、右を注意の色にする
    #[test]
    fn a_table_without_a_name_shows_only_the_letter() {
        let absent = GuideText::of(&table(0, 3, TableGuideHeader::Absent), UiLanguage::En);
        assert_eq!((absent.left.as_str(), absent.right_warns), ("A", false));
        let differs = GuideText::of(
            &table(
                27,
                30,
                TableGuideHeader::Present {
                    name: None,
                    cells: 29,
                },
            ),
            UiLanguage::En,
        );
        assert_eq!(
            (
                differs.left.as_str(),
                differs.right.as_str(),
                differs.right_warns
            ),
            ("AB", "28 / 30", true)
        );
    }

    /// JSON は、キーと配列の番号を `›` でつなぐ。頭で省いた段があれば、頭を `…` にする。右はなし
    #[test]
    fn json_joins_the_steps() {
        let steps = vec![
            JsonStep::Key("servers".to_string()),
            JsonStep::Index(0),
            JsonStep::Key("name".to_string()),
        ];
        let full = GuideText::of(
            &Guide::Json(JsonGuide {
                steps: steps.clone(),
                skipped: 0,
            }),
            UiLanguage::En,
        );
        assert_eq!(
            (full.left.as_str(), full.right.as_str()),
            ("servers › 0 › name", "")
        );
        let cut = GuideText::of(
            &Guide::Json(JsonGuide { steps, skipped: 2 }),
            UiLanguage::En,
        );
        assert_eq!(cut.left, "… › servers › 0 › name");
        assert_eq!(
            GuideText::of(&Guide::Json(JsonGuide::default()), UiLanguage::En),
            GuideText::default()
        );
    }

    /// 大きい JSON は、経路の代わりに薄い色の文を出す
    #[test]
    fn a_large_json_shows_a_faint_note() {
        let en = GuideText::of(&Guide::TooLarge, UiLanguage::En);
        assert_eq!(
            (en.left.as_str(), en.left_tone),
            ("Path not shown for a text over 1 MiB", Tone::Faint)
        );
        assert_eq!(
            GuideText::of(&Guide::TooLarge, UiLanguage::Ja).left,
            "1 MiB を超えるテキストでは経路を出しません"
        );
    }
}
