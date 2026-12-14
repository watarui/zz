//! 案内バー: 本文の下・ステータスバーの上の 1 行（高さ 24 px）に、カーソルの所が何であるかを文字で出す。
//!
//! ファイルの形式によらない 1 つの部品。出す種類（[`GuideKind`]）と中身（[`Guide`]）は Core（`app::guide`）が決め、
//! ここは種類を決め直し、索引を裏で作り、中身を文にして 1 か所で描く。
//!
//! - CSV / TSV: 表表示と同じ索引（`Sheet`）を、置いたときはすぐ、打ったときは打ち終えて [`INDEX_DELAY`] 待ってから
//!   裏で作る。作り直している間は、最後に出した案内をそのまま出す（打つたびに案内が消えて点滅しないように）。
//!   新しく始めるときは前の仕事を捨てるので、古い索引は届かない
//!
//! 出す種類は描くたびに決め直す（言語・本文の種類・設定のどれが変わっても、描き直しでここを通る）。対象のタブでは、
//! 中身が空でも場所を取る（カーソルを動かしても本文の高さが変わらない）。
//!
//! 列の名前は本文の文字なので、ログには書かない（種類と数だけ）。

use std::time::{Duration, Instant};

use gpui_kit::base::input::EditorState;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Task, TestSupportExt as _, div, px,
};
use zz_core::app::document::Document;
use zz_core::app::guide::{Guide, GuideBodyKind, GuideKind, INDEX_DELAY, TableGuide, table_guide};
use zz_core::config::WindowConfig;
use zz_core::sheet::a1::column_label;
use zz_core::sheet::{Delimiter, Sheet};

use super::{Body, DocumentView};

/// 案内バー（テストと場面が探す名前）
pub(super) const GUIDE_BAR_ID: &str = "guide-bar";
/// 案内バーの左（カーソルの所が何か）
pub(super) const GUIDE_LEFT_ID: &str = "guide-left";
/// 案内バーの右（位置の補足）
pub(super) const GUIDE_RIGHT_ID: &str = "guide-right";

/// 案内バーの高さ
const HEIGHT: f32 = 24.;

/// 案内バーの状態
pub(super) struct GuideBarView {
    /// エディタコンポーネント（テキストとカーソルの行を読む）
    editor: Entity<EditorState>,
    placed: Placed,
    /// 最後に描いたときのカーソルと文（描いているカーソルを渡されたかを、テストで見る）
    #[cfg(test)]
    drawn: Option<(usize, GuideText)>,
}

/// 出している種類
enum Placed {
    /// 出さない
    Off,
    /// 全文から索引を作る種類（CSV / TSV。最後の案内を持って大きいので箱に入れる）
    Indexed(Box<Indexed>),
}

/// 全文から作る索引と、作り直している間に出す案内
struct Indexed {
    /// 索引を作るときの区切り文字
    delimiter: Delimiter,
    /// 今のテキストから作った索引（打ってから作り終えるまでは `None`）
    index: Option<Index>,
    /// 待ってから作る裏の仕事（捨てると止まる）
    building: Option<Task<()>>,
    /// 最後に描いた中身（索引が `None` の間に出す。最初の索引ができるまでは `None` で、左右とも空）
    last: Option<Guide>,
}

/// 作り終えた索引: CSV / TSV の索引と、作ったときのテキスト（見出しのセルの値を読む）
struct Index {
    sheet: Sheet,
    text: String,
}

/// 案内バーの文と色
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GuideText {
    pub(super) left: String,
    pub(super) right: String,
    /// 右を注意の色にするか
    pub(super) right_warns: bool,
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

    /// 出す種類を決め直す（描くたびに呼ぶ。前と同じなら何もしない）。待たずに索引を作る
    pub(super) fn place(
        &mut self,
        document: &Document,
        body: &Body,
        window: WindowConfig,
        cx: &mut Context<DocumentView>,
    ) {
        let kind = GuideKind::of(document.language(), body_kind(body), window);
        if kind == self.kind() {
            return;
        }
        self.placed = match kind {
            None => Placed::Off,
            Some(GuideKind::Table(delimiter)) => Placed::Indexed(Box::new(Indexed::new(delimiter))),
        };
        log::debug!("guide.placed kind={}", kind_name(kind));
        self.build_after(Duration::ZERO, cx);
    }

    /// 今出している種類
    fn kind(&self) -> Option<GuideKind> {
        match &self.placed {
            Placed::Off => None,
            Placed::Indexed(indexed) => Some(GuideKind::Table(indexed.delimiter)),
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
        let delimiter = indexed.delimiter;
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
            let (index, elapsed) = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("guide.index");
                    let started = Instant::now();
                    let text = rope.to_string();
                    let index = Index {
                        sheet: Sheet::parse(&text, delimiter),
                        text,
                    };
                    (index, started.elapsed())
                })
                .await;
            log::debug!(
                "guide.indexed kind=table bytes={bytes} ms={}",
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

    /// `cursor`（描いているカーソル）の中身と、その文。`None` は空（左右とも空で、場所は取る）
    fn guide(&mut self, document: &Document, cursor: usize) -> Option<Guide> {
        let Placed::Indexed(indexed) = &mut self.placed else {
            return None;
        };
        let Some(Index { sheet, text }) = &indexed.index else {
            return indexed.last.clone();
        };
        let guide = table_guide(sheet, text, cursor, document.header_row()).map(Guide::Table);
        indexed.last.clone_from(&guide);
        guide
    }

    /// 案内バー（出さない種類なら `None`）。`cursor` は描いているカーソル
    pub(super) fn render(
        &mut self,
        document: &Document,
        cursor: usize,
        cx: &App,
    ) -> Option<AnyElement> {
        if let Placed::Off = self.placed {
            return None;
        }
        let theme = cx.theme();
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
        let shown = self
            .guide(document, cursor)
            .map_or_else(GuideText::default, |guide| GuideText::of(&guide));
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
                    .text_color(theme.muted_foreground)
                    .child(shown.left.clone())
                    .test_support(),
            )
            .child(
                div()
                    .id(GUIDE_RIGHT_ID)
                    .flex_none()
                    .text_color(right_color)
                    .child(shown.right.clone())
                    .test_support(),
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
    const fn new(delimiter: Delimiter) -> Self {
        Self {
            delimiter,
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
        Some(GuideKind::Table(_)) => "table",
    }
}

impl GuideText {
    /// 中身を文にする
    pub(super) fn of(guide: &Guide) -> Self {
        match guide {
            Guide::Table(table) => table_text(table),
        }
    }
}

/// CSV / TSV の文: 左に「列の名前 · 列の英字」（名前がなければ英字だけ）、右に「列の番号 / この行のセルの数」。見出しの
/// 行とセルの数が違えば、右を注意の色にする
fn table_text(table: &TableGuide) -> GuideText {
    let letter = column_label(table.column);
    let left = match table.name() {
        Some(name) => format!("{name} · {letter}"),
        None => letter,
    };
    GuideText {
        left,
        right: format!("{} / {}", table.column + 1, table.cells),
        right_warns: table.cell_count_differs(),
    }
}

#[cfg(test)]
mod tests {
    use zz_core::app::guide::TableGuideHeader;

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
        let en = GuideText::of(&guide);
        assert_eq!(
            (en.left.as_str(), en.right.as_str(), en.right_warns),
            ("amount · C", "3 / 8", false)
        );
    }

    /// 見出しなしのタブ・空の見出しのセルは英字だけ。見出しの行とセルの数が違えば、右を注意の色にする
    #[test]
    fn a_table_without_a_name_shows_only_the_letter() {
        let absent = GuideText::of(&table(0, 3, TableGuideHeader::Absent));
        assert_eq!((absent.left.as_str(), absent.right_warns), ("A", false));
        let differs = GuideText::of(&table(
            27,
            30,
            TableGuideHeader::Present {
                name: None,
                cells: 29,
            },
        ));
        assert_eq!(
            (
                differs.left.as_str(),
                differs.right.as_str(),
                differs.right_warns
            ),
            ("AB", "28 / 30", true)
        );
    }
}
