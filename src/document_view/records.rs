//! 固定長のレコードの言語のタブで出すもの: 本文の下（ステータスバーの上）のレコードのバー（カーソルの位置の項目の
//! 案内と、カーソルの桁と行の長さ）と、ステータスバーのレコードの長さの項目（形の合わない行の数と、定義と違う
//! 文字コード・改行コード）。
//!
//! 案内を作るのは Core（[`zz_core::app::records::readout`]）で、ここは今の言語の文にして描くだけ。読むのは描くたびに
//! カーソルの行 1 行だけ（その行の桁の対応表を作る。覚えない）で、テキスト全体は読まない。
//!
//! 形の合わない行は、テキスト全体を裏で確かめて数える（[`zz_core::app::records::check`]）。見張り始めたとき・定義が
//! 替わったときはすぐ、打ったときは打ち終えて [`CHECK_DELAY`] 待ってから。待つ間に打てば前の確かめを捨てて待ち直す
//! ので、裏で確かめている間にテキストが変わっても、古い結果は届かない。全文の写しは作らない（Rope を裏へ渡す）。
//!
//! 確かめた結果は、長さの違う行の印にもする。行番号の左の帯（エディタコンポーネントの印の帯）に、赤紫
//! （[`readable_misfit_color`]）で出す。変更箇所の印と同じ帯の 2 層目で、同じ行に重なったら長さの印を上に出す（その行の
//! 変更箇所の印は隠れ、長さを直すとまた見える）。帯はあとに作った collection が上に描かれるので、変更箇所の印が
//! 帯を取り直したら（設定を切って入れた）、長さの印を作り直して上に出し直す（[`RecordsView::place`]）。長さの印には
//! 押す受け口がない: 押した行に変更箇所の印があれば、長さの印に隠れていても変更箇所の印として受け（差分を開く・
//! 印のメニュー）、なければ帯の印のない行と同じく、エディタコンポーネントが受ける（その行にカーソルを置く）。
//!
//! 出すのは、言語にレコードの形（`records()`）があり、本文がテキストのタブだけ（[`RecordsView::place`]）。
//! レコードでない行（最後の改行のあとの空の行）でも、本文の高さが動かないよう、バーは出したまま左右を空にする。
//!
//! 項目の名前・値・意味は定義ファイルの中身か本文なので、ログには出さない（見張っているかと、数だけを書く）。

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{GutterDecoration, GutterDecorationCollection, Rope, RopeExt as _};
use gpui_kit::component::{ActiveTheme as _, h_flex, input::EditorState, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement, Pixels, StatefulInteractiveElement as _, Styled, Task,
    TestSupportExt as _, TextAlign, Window, canvas, div, fill, point, px,
};
use zz_core::app::document::{Document, LineEndingStatus};
use zz_core::app::records::{
    CHECK_DELAY, FieldMasking, LengthCheck, ReadoutPlace, ReadoutValue, RecordReadout, check_with,
    line_bytes, readout_with,
};
use zz_core::encoding::{CodeWidths, TextEncoding};
use zz_core::i18n::{Message, UiLanguage};
use zz_core::layout::status_fit::TextFit;
use zz_core::records::{ColumnSpan, ColumnUnit, FieldReading, RecordLayout};
use zz_core::syntax::Language;
use zz_core::syntax::lines::LineScanner as _;
use zz_core::syntax::record_fields::{Cover, FieldPaint, MASKABLE_LINE_BYTES};
use zz_core::text::{TextSource, floor_char_boundary};

use super::cursor::shape;
use super::layout_memo::text_left;
use super::selection_corners::Ground;
use super::{Body, DocumentView};
use crate::highlight::readable_misfit_color;
use crate::rope_text::RopeText;

/// 伏せている所に並べる字
pub(super) const MASK_GLYPH: &str = "●";

/// 伏せている所に重ねて描くもの（見えている行の分）
#[derive(Debug, Default, PartialEq)]
pub(super) struct MaskLayer {
    /// 伏せる項目・読めない行の場所（字はハイライタが消している。`●` を並べるだけ）
    pub(super) cells: Vec<MaskCell>,
    /// 地の色で覆ってから `●` を並べる帯（長い行・位置が読めない行・字を消すハイライタがないとき）
    pub(super) bands: Vec<MaskBand>,
    /// 1 行の高さ（帯に `●` を並べる間隔）
    pub(super) line_height: Pixels,
}

/// 地の色で覆ってから `●` を並べる帯 1 つ
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MaskBand {
    pub(super) bounds: Bounds<Pixels>,
    /// どの行の上か（塗る地の色を決める）
    pub(super) line: BandLine,
}

/// 帯がどの行の上にあるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BandLine {
    /// カーソルの行（エディタコンポーネントが今の行に背景を塗っていれば、その色にそろえる）
    Current,
    /// ほかの行と、本文の全部を覆う帯（本文の背景の色）
    Other,
}

impl MaskBand {
    /// 帯を塗る地の色（選択の角を削る色と同じ: [`DocumentView::corner_ground`]）
    pub(super) const fn color(&self, ground: &Ground) -> Hsla {
        match self.line {
            BandLine::Current => ground.current,
            BandLine::Other => ground.plain,
        }
    }
}

/// 伏せる範囲 1 つの場所
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MaskCell {
    /// 範囲の字が占める場所
    pub(super) cell: Bounds<Pixels>,
    /// そのうち見えている所（本文の枠の中）
    pub(super) shown: Bounds<Pixels>,
}

/// 走査の印が、伏せる所か（伏せる項目と、読めない行）
const fn hides(paint: FieldPaint) -> bool {
    matches!(
        paint,
        FieldPaint::Unreadable
            | FieldPaint::Field {
                cover: Cover::Masked,
                ..
            }
    )
}

/// 行（テキストの `start` から始まる、改行を含まない `line`）の、伏せる範囲（テキストのオフセット。昇順で重ならない）。
/// [`MASKABLE_LINE_BYTES`] を超える行は、行の全部（走査がそう答える）
pub(super) fn masked_ranges(layout: &RecordLayout, line: &str, start: usize) -> Vec<Range<usize>> {
    layout
        .scan(line, ())
        .marks
        .into_iter()
        .filter(|(_, paint)| hides(*paint))
        .map(|(range, _)| start + range.start..start + range.end)
        .collect()
}

/// `offset` が、昇順で重ならない範囲 `ranges` のどれかに入るか
pub(super) fn covers(ranges: &[Range<usize>], offset: usize) -> bool {
    let at = ranges.partition_point(|range| range.end <= offset);
    ranges.get(at).is_some_and(|range| range.start <= offset)
}

/// 行 `rows`（折り返す前の行の番号）の、伏せる範囲（テキストのオフセット。昇順）。[`MASKABLE_LINE_BYTES`] を超える
/// 行は、中身を取り出さずに行の全部にする
pub(super) fn masked_rows(
    layout: &RecordLayout,
    text: &Rope,
    rows: Range<usize>,
) -> Vec<Range<usize>> {
    rows.flat_map(|row| {
        let start = text.line_start_offset(row);
        let end = text.line_end_offset(row);
        if end - start > MASKABLE_LINE_BYTES {
            std::iter::once(start..end).collect()
        } else {
            masked_ranges(layout, &text.slice(start..end).to_string(), start)
        }
    })
    .collect()
}

/// 伏せているタブで、本文の字を Core に読ませるときのテキスト（キーガイドの印の行の頭）。中身を返す
/// [`TextSource::slice`]・[`TextSource::line`] だけ、伏せる範囲の字を `●` にする（返す文字列の長さは元と違う
/// ことがある）。行の位置と長さは元のテキストのまま
pub(super) struct MaskedText<'a> {
    text: RopeText<'a>,
    layout: &'a RecordLayout,
}

impl<'a> MaskedText<'a> {
    pub(super) const fn new(text: &'a Rope, layout: &'a RecordLayout) -> Self {
        Self {
            text: RopeText(text),
            layout,
        }
    }

    /// `range` の字（文字の途中の端は手前の境界に寄せる）の、伏せる範囲を `●` にしたもの
    fn masked(&self, range: Range<usize>) -> String {
        let end = floor_char_boundary(&self.text, range.end.min(self.text.len()));
        let start = floor_char_boundary(&self.text, range.start.min(end));
        let rows = self.text.line_of(start)..self.text.line_of(end) + 1;
        let ranges = masked_rows(self.layout, self.text.0, rows);
        let mut masked = String::with_capacity(end - start);
        for (at, character) in self.text.slice(start..end).char_indices() {
            if covers(&ranges, start + at) {
                masked.push_str(MASK_GLYPH);
            } else {
                masked.push(character);
            }
        }
        masked
    }
}

impl TextSource for MaskedText<'_> {
    fn len(&self) -> usize {
        self.text.len()
    }

    fn line_count(&self) -> usize {
        self.text.line_count()
    }

    fn line_start(&self, line: usize) -> usize {
        self.text.line_start(line)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.text.line_of(offset)
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        let start = self.text.line_start(line);
        Cow::Owned(self.masked(start..start + self.text.line(line).len()))
    }

    fn slice(&self, range: Range<usize>) -> String {
        self.masked(range)
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.text.is_char_boundary(offset)
    }
}

/// 伏せているタブの、伏せる項目のあるレコードの形（伏せていなければ `None`）。バーと長さの印の見張りとは別に、
/// 文書（伏せ字の切り替えと言語の定義）から直に求める（見張りの状態で、伏せる手当てが黙って外れないよう）
pub(super) fn masking_layout(document: &Document) -> Option<&RecordLayout> {
    document
        .masks_fields()
        .then(|| document.language().records())
        .flatten()
}

/// 見えている所の重ね描き（エディタコンポーネントが最後に配置したもの）。**分からなければ覆う**: 字を消す
/// ハイライタを頼んでいない・配置の前・見えている行が読めないときは、本文の全部を 1 つの帯にする。
/// [`MASKABLE_LINE_BYTES`] を超える行と、伏せる範囲の位置が読めない・2 段にまたがる行は、その行の全部の段を帯にする。
/// `area` は覆ってよい場所（本文の場所の全部。帯はこの幅いっぱいに広げ、この中に収める）
pub(super) fn mask_layer(
    state: &EditorState,
    layout: &RecordLayout,
    fade_is_plugged: bool,
    area: Bounds<Pixels>,
) -> MaskLayer {
    let _span = crate::instrument::span("records.mask_layer");
    // 覆うのは本文の場所の、行番号の欄より右の全部（エディタコンポーネントの枠の余白にも、行の欠けた所が描かれる）
    let left = text_left(state).unwrap_or(area.left()).max(area.left());
    let body = Bounds::from_corners(point(left, area.top()), area.bottom_right());
    let line_height = state.line_height().unwrap_or(px(16.));
    let whole = MaskLayer {
        cells: Vec::new(),
        bands: vec![MaskBand {
            bounds: body,
            line: BandLine::Other,
        }],
        line_height,
    };
    let (true, Some(rows), Some(line_height)) = (
        fade_is_plugged,
        state.visible_row_range(),
        state.line_height(),
    ) else {
        return whole;
    };
    let text = state.text();
    // エディタコンポーネントが今の行の背景を塗る行（選択の角と同じく、カーソルのある行の段の全部）
    let current_row = text.offset_to_point(state.cursor()).row;
    let mut layer = MaskLayer {
        line_height,
        ..MaskLayer::default()
    };
    for row in rows {
        // 行の段の上下だけを読み、左右は本文の場所の幅いっぱい（エディタコンポーネントの枠の右の余白にも字が出る）
        let band = || {
            state.row_bounds(row).map(|bounds| MaskBand {
                bounds: Bounds::from_corners(
                    point(body.left(), bounds.top()),
                    point(body.right(), bounds.bottom()),
                )
                .intersect(&body),
                line: if row == current_row {
                    BandLine::Current
                } else {
                    BandLine::Other
                },
            })
        };
        let start = text.line_start_offset(row);
        let end = text.line_end_offset(row);
        if end - start > MASKABLE_LINE_BYTES {
            match band() {
                Some(band) => layer.bands.push(band),
                None => return whole,
            }
            continue;
        }
        let line = text.slice(start..end).to_string();
        let mut cells = Vec::new();
        let mut banded = false;
        for range in masked_ranges(layout, &line, start) {
            match state.range_to_bounds(&range) {
                Some(cell) if cell.size.height < line_height * 1.5 => cells.push(MaskCell {
                    cell,
                    shown: cell.intersect(&body),
                }),
                _ => {
                    banded = true;
                    break;
                }
            }
        }
        if banded {
            match band() {
                Some(band) => layer.bands.push(band),
                None => return whole,
            }
        } else {
            layer.cells.extend(cells);
        }
    }
    layer
}

/// レコードのバー（テストと場面が探す名前）
pub(super) const BAR_ID: &str = "records-bar";
/// バーの左（項目の案内）
pub(super) const READOUT_ID: &str = "field-readout";
/// バーの右（桁と行の長さ）
pub(super) const LENGTH_ID: &str = "line-length";
/// ステータスバーのレコードの長さの項目
pub(super) const STATUS_ID: &str = "records";
/// バーの右の、伏せる項目を見せている間の印
pub(super) const MASKING_OFF_ID: &str = "masking-off";

/// レコードのバーとステータスバーの項目の状態
pub(super) struct RecordsView {
    /// エディタコンポーネント（テキストを読み、長さの印の帯を置く）
    editor: Entity<EditorState>,
    state: Watching,
    /// 変更箇所の印が帯を取っていたか（偽 → 真になったら、長さの印を作り直して上に出す）
    change_strip: bool,
    /// 最後に見た長さの印の色
    mark_color: Hsla,
    /// 長さの印を上に出し直した回数（テストで見る）
    #[cfg(test)]
    raised: usize,
    /// 長さのマークを新しい色で出し直した回数（テストで見る。上流のマークの collection からは色を読めないため）
    #[cfg(test)]
    recolored: usize,
    /// 最後にバーを描いたときのカーソル（描いているカーソルを渡されたかを、テストで見る）
    #[cfg(test)]
    drawn_cursor: std::cell::Cell<Option<usize>>,
    /// 最後に描いたバーの左の文（伏せた値が出ていないかを、テストで見る）
    #[cfg(test)]
    drawn_left: std::cell::RefCell<String>,
}

/// レコードの形のある言語を見ているか
enum Watching {
    /// レコードの言語でない・本文がテキストでない
    Off,
    On {
        /// `records()` が `Some` の言語
        language: Language,
        /// 長さの印の collection（見張る間は、印がなくても帯の場所を取る）
        strip: GutterDecorationCollection,
        /// 待ってから確かめる途中（捨てると止まる）
        checking: Option<Task<()>>,
        /// 最後の確かめ（まだなら `None`）
        check: Option<LengthCheck>,
    },
}

impl RecordsView {
    pub(super) fn new(editor: Entity<EditorState>, cx: &App) -> Self {
        Self {
            editor,
            state: Watching::Off,
            change_strip: false,
            mark_color: mark_color(cx),
            #[cfg(test)]
            raised: 0,
            #[cfg(test)]
            recolored: 0,
            #[cfg(test)]
            drawn_cursor: std::cell::Cell::new(None),
            #[cfg(test)]
            drawn_left: std::cell::RefCell::default(),
        }
    }

    /// 言語と本文の種類に合わせて、見張るかを決める（付帯情報に起きたことのたびに呼ばれる。前と同じなら何もしない）。
    /// 見張り始めたとき・定義が替わったときは、待たずに確かめる。
    ///
    /// `change_strip` は、変更箇所の印が今、帯を取っているか（変更箇所の印の `place` のあとで呼ぶ）。見張っている間に
    /// 偽から真に変わったら、変更箇所の印の collection が長さの印より後にできて上に描かれるので、長さの印を作り直して
    /// 上に出す。帯を取る・放すのは変更箇所の印の `place` の中だけなので、変わり目はここで見える
    pub(super) fn place(
        &mut self,
        language: &Language,
        body: &Body,
        change_strip: bool,
        cx: &mut Context<DocumentView>,
    ) {
        let records = language.records().is_some() && matches!(body, Body::Text);
        let raise = !self.change_strip && change_strip;
        self.change_strip = change_strip;
        match (&mut self.state, records) {
            (Watching::Off, false) => {}
            (Watching::Off, true) => {
                // 作ったばかりの collection は一番上に描かれるので、出し直さない
                let strip = self.editor.update(cx, |state, cx| {
                    state.create_gutter_decorations_collection(Vec::new(), cx)
                });
                self.state = Watching::On {
                    language: language.clone(),
                    strip,
                    checking: None,
                    check: None,
                };
                log::debug!("records.watching on=true");
                self.check_after(Duration::ZERO, cx);
                cx.notify();
            }
            (Watching::On { strip, .. }, false) => {
                // 放さないと、collection を捨てても帯と印が残る（確かめの途中なら捨てる）
                strip.dispose(cx);
                self.state = Watching::Off;
                log::debug!("records.watching on=false");
                cx.notify();
            }
            (
                Watching::On {
                    language: watched, ..
                },
                true,
            ) => {
                // 定義を読み直した・別のレコードの言語にした（前の確かめは、新しい結果が届くまで出しておく）
                if !language.same_definition(watched) {
                    *watched = language.clone();
                    self.check_after(Duration::ZERO, cx);
                    cx.notify();
                }
                if raise {
                    self.raise(cx);
                }
            }
        }
    }

    /// 長さの印を、今の範囲（エディタコンポーネントが編集に追従させたもの）のまま作り直して、帯の一番上に出す。
    /// 同じ更新の中で変更箇所の印の collection がもうあるので、帯の場所は動かない
    fn raise(&mut self, cx: &mut Context<DocumentView>) {
        let color = mark_color(cx);
        self.mark_color = color;
        let Watching::On { strip, .. } = &mut self.state else {
            return;
        };
        let marks = length_marks(strip.get_ranges(cx), color);
        log::debug!("records.raised marks={}", marks.len());
        strip.dispose(cx);
        *strip = self.editor.update(cx, |state, cx| {
            state.create_gutter_decorations_collection(marks, cx)
        });
        #[cfg(test)]
        {
            self.raised += 1;
        }
    }

    /// 配色のグローバルが触られた。長さの印の色が前に見たものと変わったときだけ、出している印を今の範囲のまま
    /// 新しい色で出し直す（確かめ直さない）
    pub(super) fn sync_colors(&mut self, cx: &mut Context<DocumentView>) {
        let color = mark_color(cx);
        if color == std::mem::replace(&mut self.mark_color, color) {
            return;
        }
        if let Watching::On { strip, .. } = &self.state {
            strip.set(length_marks(strip.get_ranges(cx), color), cx);
            #[cfg(test)]
            {
                self.recolored += 1;
            }
        }
    }

    /// テキストが変わった: 打ち終えて [`CHECK_DELAY`] 待ってから確かめ直す（前の確かめは捨てる）
    pub(super) fn text_changed(&mut self, cx: &mut Context<DocumentView>) {
        self.check_after(CHECK_DELAY, cx);
    }

    /// `wait` だけ待ってから、テキスト全体を裏で確かめる（前の確かめは捨てる。見張っていなければ何もしない）。
    /// 待ち終えたときのテキスト（Rope。写さない）と言語で確かめる
    fn check_after(&mut self, wait: Duration, cx: &mut Context<DocumentView>) {
        let Watching::On { checking, .. } = &mut self.state else {
            return;
        };
        *checking = Some(cx.spawn(async move |view, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(Some((rope, language, codes))) = view.update(cx, |this, cx| {
                let records = &this.records;
                let Watching::On { language, .. } = &records.state else {
                    return None;
                };
                // ファイルの符号の表も渡す（表にある外字・補助漢字の行に「書けない字」の印を付けない。
                // 表は字の数だけの小さな値で `Send` なので、裏の仕事へ持ち込める）
                Some((
                    records.editor.read(cx).text().clone(),
                    language.clone(),
                    this.document.code_widths(),
                ))
            }) else {
                return;
            };
            let (checked, elapsed) = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("records.check");
                    let started = Instant::now();
                    let checked = language
                        .records()
                        .map(|layout| check_with(layout, &RopeText(&rope), &codes));
                    (checked, started.elapsed())
                })
                .await;
            let Some(checked) = checked else {
                return;
            };
            let _ = view.update(cx, |this, cx| this.records.checked(checked, elapsed, cx));
        }));
    }

    /// 確かめ終えた（この間にテキストが変わっていれば、この仕事は捨てられていて、ここへは来ない）。長さの違う行を
    /// 今のテキストのバイトの範囲にして、長さの印にする
    fn checked(&mut self, result: LengthCheck, elapsed: Duration, cx: &mut Context<DocumentView>) {
        // 何も出していない間に配色が変わっていても、今の配色で出す
        let color = mark_color(cx);
        self.mark_color = color;
        let Watching::On { strip, check, .. } = &mut self.state else {
            return;
        };
        let ranges = {
            let text = RopeText(self.editor.read(cx).text());
            result
                .marks
                .iter()
                .map(|lines| line_bytes(lines, &text))
                .collect()
        };
        strip.set(length_marks(ranges, color), cx);
        // 数だけ（どの行か・行の中身は書かない）
        log::debug!(
            "records.checked problems={} wrong_length={} unencodable={} ms={}",
            result.problems(),
            result.wrong_length,
            result.unencodable,
            elapsed.as_millis()
        );
        *check = Some(result);
        // ステータスバーを描き直す
        cx.notify();
    }

    /// 形の合わない行の数（見張っていない・まだ確かめていなければ `None`）
    #[cfg(test)]
    pub(super) fn problems(&self) -> Option<usize> {
        match &self.state {
            Watching::On {
                check: Some(check), ..
            } => Some(check.problems()),
            _ => None,
        }
    }

    /// 長さの印の範囲（エディタコンポーネントが編集に追従させた今の範囲。見張っていなければ空。テストで確かめる）
    #[cfg(test)]
    pub(super) fn ranges(&self, cx: &App) -> Vec<Range<usize>> {
        match &self.state {
            Watching::On { strip, .. } => strip.get_ranges(cx),
            Watching::Off => Vec::new(),
        }
    }

    /// 長さの印を上に出し直した回数（テストで確かめる）
    #[cfg(test)]
    pub(super) const fn raised(&self) -> usize {
        self.raised
    }

    /// 最後に見た長さの印の色（テストで確かめる）
    #[cfg(test)]
    pub(super) const fn color(&self) -> Hsla {
        self.mark_color
    }

    /// 長さのマークを新しい色で出し直した回数（テストで確かめる）
    #[cfg(test)]
    pub(super) const fn recolored(&self) -> usize {
        self.recolored
    }

    /// `cursor` の項目の案内（見張っていなければ `None`）。読むのはカーソルの行だけ。`masking` はタブの項目の伏せ字
    /// （伏せていれば、伏せる項目の値を出さない）。`codes` はファイルの符号の表（表にある外字・補助漢字は、
    /// そのファイルの符号のバイト数で数えるので、桁が数えられる）
    pub(super) fn readout(
        &self,
        cursor: usize,
        masking: FieldMasking,
        codes: &CodeWidths,
        cx: &App,
    ) -> Option<RecordReadout> {
        let Watching::On { language, .. } = &self.state else {
            return None;
        };
        let layout = language.records()?;
        Some(readout_with(
            layout,
            &RopeText(self.editor.read(cx).text()),
            cursor,
            masking,
            codes,
        ))
    }

    /// レコードのバー（見張っていなければ `None`）。`cursor` は描いているカーソル、`masking` はタブの項目の伏せ字
    pub(super) fn render_bar(
        &self,
        cursor: usize,
        masking: FieldMasking,
        codes: &CodeWidths,
        cx: &App,
    ) -> Option<AnyElement> {
        let readout = self.readout(cursor, masking, codes, cx)?;
        let unmasked = self.shows_masked_fields(masking);
        #[cfg(test)]
        self.drawn_cursor.set(Some(cursor));
        let text = BarText::of(&readout, crate::i18n::language());
        #[cfg(test)]
        self.drawn_left.replace(text.left.clone());
        let theme = cx.theme();
        let color = |warns: bool| -> Hsla {
            if warns {
                theme.warning
            } else {
                theme.muted_foreground
            }
        };
        // 幅が足りなければ、左を折り返さずに切り詰める（右は縮めない）
        let bar = h_flex()
            .id(BAR_ID)
            .h(px(24.))
            .flex_none()
            .px_3()
            .gap_4()
            .justify_between()
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .id(READOUT_ID)
                    .min_w_0()
                    .truncate()
                    .text_color(color(text.left_warns))
                    .child(text.left)
                    .test_support(),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_4()
                    .when(unmasked, |this| {
                        this.child(
                            div()
                                .id(MASKING_OFF_ID)
                                .text_color(theme.warning)
                                .child(crate::i18n::t("Masked fields shown"))
                                .test_support(),
                        )
                    })
                    .child(
                        div()
                            .id(LENGTH_ID)
                            .text_color(color(text.right_warns))
                            .child(text.right)
                            .test_support(),
                    ),
            )
            .test_support();
        Some(bar.into_any_element())
    }

    /// `offset` が伏せている所か（カーソルの字を描くかを決める）。読むのは `offset` の 1 行だけ（長い行は中身を
    /// 読まずに伏せる）
    pub(super) fn is_masked_at(&self, offset: usize, document: &Document, cx: &App) -> bool {
        let Some(layout) = masking_layout(document) else {
            return false;
        };
        let text = self.editor.read(cx).text();
        let row = RopeText(text).line_of(offset.min(text.len()));
        covers(&masked_rows(layout, text, row..row + 1), offset)
    }

    /// 1 行の中の範囲 `range` が、伏せている所に重なるか（検索欄に選択を入れるかを決める）。読むのは `range` の
    /// 1 行だけ。空の範囲・行をまたぐ範囲は `false`（どちらも検索欄に入らない）
    pub(super) fn masks_part_of(
        &self,
        range: &Range<usize>,
        document: &Document,
        cx: &App,
    ) -> bool {
        let Some(layout) = masking_layout(document) else {
            return false;
        };
        let text = self.editor.read(cx).text();
        let lines = RopeText(text);
        let row = lines.line_of(range.start.min(text.len()));
        if range.is_empty() || lines.line_of(range.end.min(text.len())) != row {
            return false;
        }
        masked_rows(layout, text, row..row + 1)
            .iter()
            .any(|masked| masked.start < range.end && range.start < masked.end)
    }

    /// 伏せているタブで、伏せている所に重ねて描くもの（伏せていなければ `None`）。セルには `●` を並べ（字は
    /// ハイライタが消している）、帯は地の色（`ground`。カーソルの行ではエディタコンポーネントが塗る今の行の背景に
    /// そろえる）で塗ってから `●` を並べる。`masking` は伏せているレコードの形（[`masking_layout`]）、
    /// `fade_is_plugged` は、字を消すハイライタを差し込むよう頼んであるか（偽なら本文の全部を帯にする）
    pub(super) fn render_masks(
        &self,
        masking: Option<Rc<RecordLayout>>,
        fade_is_plugged: bool,
        ground: Ground,
        window: &mut Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let layout = masking?;
        let color = cx.theme().muted_foreground;
        let bullet = shape(window, MASK_GLYPH, color, cx);
        let state = self.editor.clone();
        Some(
            canvas(
                move |area, _, cx| mask_layer(state.read(cx), &layout, fade_is_plugged, area),
                move |_, layer, window, cx| {
                    let advance = bullet.width.max(px(1.));
                    let widest = layer
                        .cells
                        .iter()
                        .map(|cell| cell.cell.size.width)
                        .chain(layer.bands.iter().map(|band| band.bounds.size.width))
                        .fold(px(0.), Pixels::max);
                    // 本文の幅に入る `●` の数（小さい正の数）
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "本文の幅を 1 桁の幅で割った小さい正の数"
                    )]
                    let count = (widest / advance).ceil() as usize + 1;
                    let row = shape(window, &MASK_GLYPH.repeat(count), color, cx);
                    let line_height = layer.line_height;
                    for band in &layer.bands {
                        let background = band.color(&ground);
                        let band = band.bounds;
                        window.paint_quad(fill(band, background));
                        window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
                            let mut y = band.top();
                            while y < band.bottom() {
                                let _ = row.paint(
                                    point(band.left(), y),
                                    line_height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                                y += line_height;
                            }
                        });
                    }
                    for cell in &layer.cells {
                        let shown = ContentMask { bounds: cell.shown };
                        window.with_content_mask(Some(shown), |window| {
                            let _ = row.paint(
                                cell.cell.origin,
                                cell.cell.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    }
                },
            )
            // 本文の場所いっぱい（上の余白・エディタコンポーネントの余白にも、字は描かれる）
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// 最後にバーを描いたときのカーソル
    #[cfg(test)]
    pub(super) fn drawn_cursor(&self) -> Option<usize> {
        self.drawn_cursor.get()
    }

    /// 最後に描いたバーの左の文
    #[cfg(test)]
    pub(super) fn drawn_left(&self) -> String {
        self.drawn_left.borrow().clone()
    }

    /// ステータスバーの項目の文と、注意の色にするか（見張っていなければ `None`）
    pub(super) fn status(&self, document: &Document) -> Option<(String, bool)> {
        let Watching::On {
            language, check, ..
        } = &self.state
        else {
            return None;
        };
        Some(status_text(
            language.records()?,
            check.as_ref(),
            document.encoding(),
            document.line_ending_status(),
            crate::i18n::language(),
        ))
    }

    /// ステータスバーのレコードの長さの項目（見張っていなければ `None`）。押しても何も起きない（ボタンにしない）。
    /// `fit` が切り詰めると決めたら、その幅に切り詰めて終わりを `…` にする
    pub(super) fn render_status(
        &self,
        (text, warns): (String, bool),
        fit: TextFit,
        cx: &App,
    ) -> Option<AnyElement> {
        let Watching::On { language, .. } = &self.state else {
            return None;
        };
        let tooltip = length_tooltip(language.records()?.unit(), crate::i18n::language());
        let warning = cx.theme().warning;
        let item = div()
            .id(STATUS_ID)
            .flex_none()
            .when(warns, |this| this.text_color(warning))
            .when_some(fit.limit(), |this, width| this.max_w(px(width)).truncate())
            .child(text)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .test_support();
        Some(item.into_any_element())
    }

    /// レコードのバーの中身を `content` に差し替えて描く（項目の入力欄を開いている間。見張っていなければ `None`）。
    /// 入れ物（名前・高さ・縁・地の色）は [`Self::render_bar`] と同じにする（差し替えても本文の高さが動かない）
    pub(super) fn render_bar_with(
        &self,
        content: impl IntoElement,
        masking: FieldMasking,
        cx: &App,
    ) -> Option<AnyElement> {
        let Watching::On { .. } = &self.state else {
            return None;
        };
        let unmasked = self.shows_masked_fields(masking);
        let theme = cx.theme();
        let bar = h_flex()
            .id(BAR_ID)
            .h(px(24.))
            .flex_none()
            .px_3()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .text_color(theme.muted_foreground)
            .child(content)
            .when(unmasked, |this| {
                this.child(
                    div()
                        .id(MASKING_OFF_ID)
                        .flex_none()
                        .text_color(theme.warning)
                        .child(crate::i18n::t("Masked fields shown"))
                        .test_support(),
                )
            })
            .test_support();
        Some(bar.into_any_element())
    }

    /// 伏せる項目のある定義で、見せているか（バーの右に印を出す）
    fn shows_masked_fields(&self, masking: FieldMasking) -> bool {
        masking == FieldMasking::Unmasked
            && matches!(&self.state, Watching::On { language, .. }
                if language.records().is_some_and(RecordLayout::has_masked_field))
    }
}

/// 今の配色の長さの印の色（赤紫。配色の明るい / 暗いで選び、本文の地から離す）
fn mark_color(cx: &App) -> Hsla {
    readable_misfit_color(cx)
}

/// 行のバイトの範囲を、`color` の長さの印にする
fn length_marks(ranges: Vec<Range<usize>>, color: Hsla) -> Vec<GutterDecoration> {
    ranges
        .into_iter()
        .map(|range| GutterDecoration::new(range).with_color(color))
        .collect()
}

/// ステータスバーの項目の文と、注意の色にするか。いつもレコードの長さ（`width`）を出し、形の合わない行があれば
/// その数を、定義の文字コード・改行コードと文書のものが違えば、定義のほうを添える（どれかを添えたら注意の色）。
/// `UTF-8` と `UTF-8 (BOM)` は違う文字コードとして比べる（受け取る側は BOM で失敗しうる）
fn status_text(
    layout: &RecordLayout,
    check: Option<&LengthCheck>,
    encoding: TextEncoding,
    line_ending: LineEndingStatus,
    language: UiLanguage,
) -> (String, bool) {
    let render = |message: Message| message.render(language);
    let mut notes = Vec::new();
    if let Some(check) = check.filter(|check| check.problems() > 0) {
        notes.push(render(zz_core::message!("lines off: {}", check.problems())));
    }
    if let Some(expected) = layout.encoding().filter(|expected| *expected != encoding) {
        notes.push(render(zz_core::message!(
            "expects {}",
            expected.display_name()
        )));
    }
    if let Some(expected) = layout
        .line_ending()
        .filter(|expected| line_ending != LineEndingStatus::Uniform(*expected))
    {
        notes.push(render(zz_core::message!(
            "expects {}",
            expected.display_name()
        )));
    }
    let warns = !notes.is_empty();
    let text = notes
        .into_iter()
        .fold(layout.width().to_string(), |text, note| {
            render(zz_core::message!("{} · {}", text, note))
        });
    (text, warns)
}

/// ステータスバーの項目のツールチップ（`width` を何で数えるか）
fn length_tooltip(unit: ColumnUnit, language: UiLanguage) -> String {
    match unit {
        ColumnUnit::Byte(encoding) => {
            zz_core::message!("Record length in bytes ({})", encoding.display_name())
                .render(language)
        }
        ColumnUnit::Char(_) => Message::new("Record length in characters").render(language),
    }
}

/// バーに出す文（左: 項目の案内、右: 桁と行の長さ）と、どちらを注意の色にするか
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct BarText {
    left: String,
    right: String,
    left_warns: bool,
    right_warns: bool,
}

impl BarText {
    /// 案内を `language` の文にする。右は桁を数えられた行だけに出し（種類の分からない行にも出す）、行の長さが
    /// `width` と違えば注意の色にする。左は、知らない値・`format` に合わない値・種類の分からない行・桁を数えられない
    /// 行・長すぎる行を注意の色にする
    fn of(readout: &RecordReadout, language: UiLanguage) -> Self {
        let render = |message: Message| message.render(language);
        match readout {
            RecordReadout::Outside => Self::default(),
            RecordReadout::TooLong => Self {
                left: render(Message::new("Line too long to read as a record")),
                left_warns: true,
                ..Self::default()
            },
            RecordReadout::Unencodable {
                character,
                encoding,
            } => Self {
                left: render(match character {
                    Some(character) => zz_core::message!(
                        "Cannot count columns: {} is not in {}",
                        character,
                        encoding.display_name()
                    ),
                    // 伏せている行の字は出さない
                    None => zz_core::message!(
                        "Cannot count columns: a character is not in {}",
                        encoding.display_name()
                    ),
                }),
                left_warns: true,
                ..Self::default()
            },
            RecordReadout::Line(line) => {
                let (left, left_warns) = place_text(&line.place, language);
                Self {
                    left,
                    right: render(zz_core::message!(
                        "col {} · length {} / {}",
                        line.column,
                        line.length,
                        line.width
                    )),
                    left_warns,
                    right_warns: line.length != line.width,
                }
            }
        }
    }
}

/// 行の上のどこにいるかの文と、注意の色にするか
fn place_text(place: &ReadoutPlace, language: UiLanguage) -> (String, bool) {
    let render = |message: Message| message.render(language);
    match place {
        ReadoutPlace::UnknownKind => (render(Message::new("Unknown record kind")), true),
        ReadoutPlace::PastEnd { kind } => {
            (render(zz_core::message!("{} › End of record", kind)), false)
        }
        ReadoutPlace::Unnamed { kind, columns } => (render(unnamed_message(kind, *columns)), false),
        ReadoutPlace::Field {
            kind,
            name,
            columns,
            value,
        } => {
            let (value, warns) = value_text(value, language);
            (render(field_message(kind, name, *columns)) + &value, warns)
        }
    }
}

/// 項目の種類・名前・桁（1 桁の項目は桁を 1 つだけ）
pub(super) fn field_message(kind: &str, name: &str, columns: ColumnSpan) -> Message {
    if columns.len() == 1 {
        zz_core::message!("{} › {} · col {} (1)", kind, name, columns.at())
    } else {
        zz_core::message!(
            "{} › {} · cols {}–{} ({})",
            kind,
            name,
            columns.at(),
            columns.last(),
            columns.len()
        )
    }
}

/// 名前のない所の種類と桁
fn unnamed_message(kind: &str, columns: ColumnSpan) -> Message {
    if columns.len() == 1 {
        zz_core::message!("{} › (unnamed) · col {} (1)", kind, columns.at())
    } else {
        zz_core::message!(
            "{} › (unnamed) · cols {}–{} ({})",
            kind,
            columns.at(),
            columns.last(),
            columns.len()
        )
    }
}

/// 項目の値の文（項目の案内のあとに続ける。出さないなら空）と、注意の色にするか
fn value_text(value: &ReadoutValue, language: UiLanguage) -> (String, bool) {
    let render = |message: Message| message.render(language);
    match value {
        ReadoutValue::None => (String::new(), false),
        ReadoutValue::Known { text, meaning } => (
            render(zz_core::message!(" · {} = {}", text, meaning)),
            false,
        ),
        ReadoutValue::Unknown { text } => (
            render(zz_core::message!(" · {} = unknown value", text)),
            true,
        ),
        ReadoutValue::Read { text, reading } => (
            render(zz_core::message!(
                " · {} = {}",
                text,
                reading_text(reading, language)
            )),
            false,
        ),
        ReadoutValue::Invalid { text, format } => (
            render(zz_core::message!(" · {} is not {}", text, format.name())),
            true,
        ),
        // 値の長さも出さない（いつも同じ数の `●`）
        ReadoutValue::Masked => (render(zz_core::message!(" · {}", MASKED_VALUE)), false),
    }
}

/// 伏せている項目の値の代わりに出す字（訳さない）
const MASKED_VALUE: &str = "●●●●";

/// 読める形の文。`YDDD` は年が決まらないので、うるう年で月日が変わる日（60 日目から）は両方を出し、うるう年にしか
/// ない 366 日目はそう添える
fn reading_text(reading: &FieldReading, language: UiLanguage) -> String {
    let month_day = |(month, day): (u8, u8)| FieldReading::MonthDay { month, day }.to_string();
    match reading {
        FieldReading::YearDay {
            common: Some(common),
            leap,
            ..
        } if common != leap => zz_core::message!(
            "{} ({} in a leap year)",
            month_day(*common),
            month_day(*leap)
        )
        .render(language),
        FieldReading::YearDay {
            common: None, leap, ..
        } => zz_core::message!("{} (leap years only)", month_day(*leap)).render(language),
        reading => reading.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use zz_core::app::records::LineReadout;
    use zz_core::encoding::{DefaultLineEndings, LineEnding};
    use zz_core::records::FieldFormat;
    use zz_core::syntax::LanguageDefinition;

    use super::*;

    fn span(at: usize, len: usize) -> ColumnSpan {
        ColumnSpan::new(at, len).unwrap()
    }

    /// 長さ `length`・幅 40 の行の `column` 桁目の案内
    fn line(column: usize, length: usize, place: ReadoutPlace) -> RecordReadout {
        RecordReadout::Line(LineReadout {
            column,
            length,
            width: 40,
            place,
        })
    }

    fn field(name: &str, columns: ColumnSpan, value: ReadoutValue) -> ReadoutPlace {
        ReadoutPlace::Field {
            kind: "Detail".to_string(),
            name: name.to_string(),
            columns,
            value,
        }
    }

    /// 英語と日本語のバーの文
    fn shown(readout: &RecordReadout) -> [BarText; 2] {
        [
            BarText::of(readout, UiLanguage::En),
            BarText::of(readout, UiLanguage::Ja),
        ]
    }

    /// 英語と日本語の左の文と、左が注意の色か（言語で変わらないことも確かめる）
    fn left(readout: &RecordReadout) -> (String, String, bool) {
        let [en, ja] = shown(readout);
        assert_eq!(en.left_warns, ja.left_warns);
        (en.left, ja.left, en.left_warns)
    }

    fn texts(en: &str, ja: &str, warns: bool) -> (String, String, bool) {
        (en.to_string(), ja.to_string(), warns)
    }

    /// 項目の値の文（英語・日本語・注意の色か）
    fn value(value: ReadoutValue) -> (String, String, bool) {
        left(&line(19, 40, field("Amount", span(19, 12), value)))
    }

    #[test]
    fn fields_show_kind_name_and_columns() {
        assert_eq!(
            left(&line(
                20,
                40,
                field("Amount", span(19, 12), ReadoutValue::None)
            )),
            texts(
                "Detail › Amount · cols 19–30 (12)",
                "Detail › Amount・19–30 桁（12）",
                false
            )
        );
        // 1 桁の項目は、桁を 1 つだけ
        assert_eq!(
            left(&line(3, 40, field("Type", span(3, 1), ReadoutValue::None))),
            texts(
                "Detail › Type · col 3 (1)",
                "Detail › Type・3 桁（1）",
                false
            )
        );
        let unnamed = |columns| ReadoutPlace::Unnamed {
            kind: "Detail".to_string(),
            columns,
        };
        assert_eq!(
            left(&line(13, 40, unnamed(span(12, 7)))),
            texts(
                "Detail › (unnamed) · cols 12–18 (7)",
                "Detail › （名前のない所）・12–18 桁（7）",
                false
            )
        );
        assert_eq!(
            left(&line(4, 40, unnamed(span(4, 1)))),
            texts(
                "Detail › (unnamed) · col 4 (1)",
                "Detail › （名前のない所）・4 桁（1）",
                false
            )
        );
        let past_end = ReadoutPlace::PastEnd {
            kind: "Detail".to_string(),
        };
        assert_eq!(
            left(&line(41, 40, past_end)),
            texts("Detail › End of record", "Detail › 行の終わり", false)
        );
    }

    #[test]
    fn values_follow_the_field() {
        assert_eq!(
            value(ReadoutValue::Known {
                text: "A".to_string(),
                meaning: "Add".to_string(),
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · A = Add",
                "Detail › Amount・19–30 桁（12）・A = Add",
                false
            )
        );
        assert_eq!(
            value(ReadoutValue::Unknown {
                text: "X".to_string(),
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · X = unknown value",
                "Detail › Amount・19–30 桁（12）・X = 知らない値",
                true
            )
        );
        assert_eq!(
            value(ReadoutValue::Read {
                text: "000000012345".to_string(),
                reading: FieldReading::Decimal("123.45".to_string()),
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · 000000012345 = 123.45",
                "Detail › Amount・19–30 桁（12）・000000012345 = 123.45",
                false
            )
        );
        assert_eq!(
            value(ReadoutValue::Invalid {
                text: "1307".to_string(),
                format: FieldFormat::Mmdd,
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · 1307 is not MMDD",
                "Detail › Amount・19–30 桁（12）・1307 は MMDD でない",
                true
            )
        );
        // 伏せている値は、決まった 4 つの `●`（長さを出さない。訳さない）
        assert_eq!(
            value(ReadoutValue::Masked),
            texts(
                "Detail › Amount · cols 19–30 (12) · ●●●●",
                "Detail › Amount・19–30 桁（12）・●●●●",
                false
            )
        );
    }

    /// `YDDD` は、うるう年で月日が変わる日だけ両方を出し、366 日目はうるう年にしかないと添える
    #[test]
    fn year_days_show_the_leap_year_only_when_it_differs() {
        let year_day = |common, leap| {
            let (en, ja, _) = value(ReadoutValue::Read {
                text: "6341".to_string(),
                reading: FieldReading::YearDay {
                    year_digit: 6,
                    common,
                    leap,
                },
            });
            let tail = |text: String| text.split(" = ").nth(1).unwrap_or_default().to_string();
            (tail(en), tail(ja))
        };
        assert_eq!(
            year_day(Some((12, 7)), (12, 6)),
            (
                "12/07 (12/06 in a leap year)".to_string(),
                "12/07（うるう年は 12/06）".to_string()
            )
        );
        assert_eq!(
            year_day(Some((2, 28)), (2, 28)),
            ("02/28".to_string(), "02/28".to_string())
        );
        assert_eq!(
            year_day(None, (12, 31)),
            (
                "12/31 (leap years only)".to_string(),
                "12/31（うるう年だけ）".to_string()
            )
        );
    }

    #[test]
    fn the_right_side_shows_the_column_and_length() {
        let [en, ja] = shown(&line(19, 40, ReadoutPlace::UnknownKind));
        assert_eq!(
            (en.right.as_str(), ja.right.as_str()),
            ("col 19 · length 40 / 40", "19 桁目・長さ 40 / 40")
        );
        assert!(!en.right_warns);
        // 長さが width と違えば注意の色
        for length in [39, 41] {
            let [en, ja] = shown(&line(19, length, ReadoutPlace::UnknownKind));
            assert!(en.right_warns && ja.right_warns, "{length}");
        }
    }

    /// 種類の分からない行も、右（桁と長さ）は出す。桁を数えられない行・長すぎる行・レコードでない行は、右を出さない
    #[test]
    fn lines_without_fields() {
        let unknown = line(5, 40, ReadoutPlace::UnknownKind);
        assert_eq!(
            left(&unknown),
            texts("Unknown record kind", "知らない種類の行", true)
        );
        assert_eq!(shown(&unknown)[0].right, "col 5 · length 40 / 40");
        let unencodable = RecordReadout::Unencodable {
            character: Some('é'),
            encoding: TextEncoding::ShiftJis,
        };
        assert_eq!(
            left(&unencodable),
            texts(
                "Cannot count columns: é is not in Shift_JIS",
                "桁を数えられない: é は Shift_JIS にない",
                true
            )
        );
        // 伏せている行の書けない字は出さない
        let hidden = RecordReadout::Unencodable {
            character: None,
            encoding: TextEncoding::ShiftJis,
        };
        assert_eq!(
            left(&hidden),
            texts(
                "Cannot count columns: a character is not in Shift_JIS",
                "桁を数えられない: Shift_JIS にない字がある",
                true
            )
        );
        assert_eq!(
            left(&RecordReadout::TooLong),
            texts(
                "Line too long to read as a record",
                "行が長すぎて、レコードとして読めない",
                true
            )
        );
        for readout in [unencodable, hidden, RecordReadout::TooLong] {
            assert!(shown(&readout).iter().all(|text| text.right.is_empty()));
        }
        assert_eq!(
            shown(&RecordReadout::Outside),
            [BarText::default(), BarText::default()]
        );
    }

    /// 作り話の定義（幅 40。`rest` に文字コード・改行コード・数え方を書く）のレイアウト
    fn layout(rest: &str) -> RecordLayout {
        let definition = format!("name = \"Sample\"\n[records]\nwidth = 40\n{rest}");
        LanguageDefinition::parse(&definition)
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }

    /// 文字コードが `Shift_JIS` で、改行コードが CRLF の定義
    fn shift_jis_crlf() -> RecordLayout {
        layout("encoding = \"Shift_JIS\"\nline_ending = \"CRLF\"\n")
    }

    fn problems(wrong_length: usize, unencodable: usize) -> LengthCheck {
        LengthCheck {
            marks: Vec::new(),
            wrong_length,
            unencodable,
        }
    }

    /// 英語と日本語のステータスバーの文と、注意の色か（言語で変わらないことも確かめる）
    fn status(
        layout: &RecordLayout,
        check: Option<&LengthCheck>,
        encoding: TextEncoding,
        line_ending: LineEndingStatus,
    ) -> (String, String, bool) {
        let (en, warns) = status_text(layout, check, encoding, line_ending, UiLanguage::En);
        let (ja, ja_warns) = status_text(layout, check, encoding, line_ending, UiLanguage::Ja);
        assert_eq!(warns, ja_warns);
        (en, ja, warns)
    }

    const CRLF: LineEndingStatus = LineEndingStatus::Uniform(LineEnding::Crlf);

    /// そろっていれば長さだけ。まだ確かめていなくても長さは出す
    #[test]
    fn the_status_shows_the_record_length() {
        let layout = shift_jis_crlf();
        let fits = problems(0, 0);
        for check in [Some(&fits), None] {
            assert_eq!(
                status(&layout, check, TextEncoding::ShiftJis, CRLF),
                texts("40", "40", false)
            );
        }
    }

    #[test]
    fn the_status_counts_lines_that_do_not_fit() {
        assert_eq!(
            status(
                &shift_jis_crlf(),
                Some(&problems(2, 1)),
                TextEncoding::ShiftJis,
                CRLF
            ),
            texts("40 · lines off: 3", "40・合わない行: 3", true)
        );
    }

    /// 定義と違う文字コード・改行コードは、定義のほうを添える。混在と、CSV のようにセルの中だけ違うのも、そろって
    /// いないとみなす
    #[test]
    fn the_status_names_what_the_definition_expects() {
        let layout = shift_jis_crlf();
        assert_eq!(
            status(&layout, None, TextEncoding::Utf8, CRLF),
            texts("40 · expects Shift_JIS", "40・Shift_JIS のはず", true)
        );
        let crlf = |line| DefaultLineEndings {
            line,
            in_cell: LineEnding::Crlf,
        };
        for line_ending in [
            LineEndingStatus::Uniform(LineEnding::Lf),
            LineEndingStatus::Mixed(LineEnding::Crlf),
            LineEndingStatus::Split(crlf(LineEnding::Lf)),
        ] {
            assert_eq!(
                status(&layout, None, TextEncoding::ShiftJis, line_ending),
                texts("40 · expects CRLF", "40・CRLF のはず", true),
                "{line_ending:?}"
            );
        }
        assert_eq!(
            status(
                &layout,
                Some(&problems(1, 0)),
                TextEncoding::EucJp,
                LineEndingStatus::Uniform(LineEnding::Lf)
            ),
            texts(
                "40 · lines off: 1 · expects Shift_JIS · expects CRLF",
                "40・合わない行: 1・Shift_JIS のはず・CRLF のはず",
                true
            )
        );
    }

    /// UTF-8 と UTF-8 (BOM) は違う文字コード。定義に書いていなければ比べない
    #[test]
    fn the_status_tells_the_byte_order_mark_apart() {
        let utf8 = layout("encoding = \"UTF-8\"\n");
        let lf = LineEndingStatus::Uniform(LineEnding::Lf);
        assert_eq!(
            status(&utf8, None, TextEncoding::Utf8Bom, lf),
            texts("40 · expects UTF-8", "40・UTF-8 のはず", true)
        );
        let chars = layout("unit = \"char\"\n");
        assert_eq!(
            status(&chars, None, TextEncoding::Utf16Le, CRLF),
            texts("40", "40", false)
        );
    }

    #[test]
    fn the_tooltip_says_what_the_length_counts() {
        let tooltip = |unit| {
            (
                length_tooltip(unit, UiLanguage::En),
                length_tooltip(unit, UiLanguage::Ja),
            )
        };
        assert_eq!(
            tooltip(ColumnUnit::Byte(TextEncoding::ShiftJis)),
            (
                "Record length in bytes (Shift_JIS)".to_string(),
                "レコードの長さ（Shift_JIS でのバイト数）".to_string()
            )
        );
        assert_eq!(
            tooltip(ColumnUnit::Char(None)),
            (
                "Record length in characters".to_string(),
                "レコードの長さ（文字数）".to_string()
            )
        );
    }
}
