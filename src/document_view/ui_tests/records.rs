//! 固定長のレコードの言語のタブ: 項目の色を、エディタコンポーネントのハイライトの差し込み口につなぐ。本文の下に
//! 案内バー（カーソルの項目の案内）を、ステータスバーにレコードの長さの項目（裏で確かめた、形の合わない行の
//! 数）を、行番号の左の帯に長さの違う行の印を出す。
//!
//! 項目の分け方と色の種類は `zz-core`（`syntax::record_fields`）、色を背景に塗ることと色の決め方は
//! `crate::highlight` のテストで確かめている。案内の中身は `zz-core`（`app::records`）、案内の文は
//! `document_view::records` のテストで確かめている。ここでは画面とのつなぎ込み（差し込む・色を付けないタブでは外す・
//! 配色が変わったら差し込み直す・括弧を補わない・バーを出す所と、描いているカーソルを読むこと・打ち終えてから
//! 確かめること・長さの印の帯と、変更箇所の印との重なり）を確かめる。言語の
//! 一覧（プロセスで 1 つ）は替えず、作り話の定義から作った言語を、そのタブにだけ渡す。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの期待値をそのまま書く"
)]

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::HighlightStyleResolver;
use gpui_kit::component::input::EditorState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Bounds, Entity, HighlightStyle, Hsla, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, VisualTestContext, px, size,
};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::app::document::DocumentEvent;
use zz_core::app::records::{CHECK_DELAY, LineReadout, ReadoutPlace, ReadoutValue, RecordReadout};
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, Appearance};
use zz_core::encoding::TextEncoding;
use zz_core::layout::invisibles::Blank;
use zz_core::records::ColumnSpan;
use zz_core::syntax::record_fields::{FieldTint, MASKABLE_LINE_BYTES};
use zz_core::syntax::{Language, LanguageDefinition, Languages};
use zz_core::text::TextSource as _;
use zz_core::vim::{KEY_GUIDE_DELAY, LEADER_GUIDE_DELAY, Toggle, VimOption};

use super::super::cursor::shape;
use super::super::guide_bar::{GUIDE_BAR_ID, GUIDE_LEFT_ID, GUIDE_RIGHT_ID};
use super::super::layout_memo::text_left;
use super::super::records::{
    BandLine, MASKING_OFF_ID, MaskCell, MaskLayer, MaskedText, STATUS_ID, mask_layer,
    masking_layout,
};
use super::super::status_bar::MODE_BADGE_ID;
use super::super::{Body, DocumentView, DocumentViewEvent};
use super::find_bar::fields;
use super::{open, text, text_cursor, without_vim};
use crate::actions::{OpenFind, UseSelectionForFind};
use crate::highlight::{FieldTints, misfit_color};
use crate::registry::Compare;
use crate::rope_text::RopeText;
use crate::test_support::{act, capture_log, keys};

/// 作り話の固定長のレコードの定義（幅 12。種類は 1 つ）
const DEFINITION: &str = r#"
name = "Sample Records"
extensions = ["smp"]

[records]
width = 12
encoding = "Shift_JIS"

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 2, values = { "AA" = "First", "BB" = "Second" } },
  { name = "Amount", at = 6, len = 4, align = "right", pad = "0" },
  { name = "Name", at = 10, len = 3 },
]
"#;

/// 作り話の 3 行（2 行目の `ZZ` は `values` にない値）
const TEXT: &str = "02AA 0012abc\n02ZZ 0034def\n02BB 0056ghi\n";

/// 作り話の定義の言語（言語の一覧には入れない）
fn records() -> Language {
    language_of(DEFINITION)
}

/// 定義から作った言語（言語の一覧には入れない。呼ぶたびに別の定義になる。名前はどれも `Sample Records`）
fn language_of(definition: &str) -> Language {
    let mut languages = Languages::builtin();
    languages.add(LanguageDefinition::parse(definition).unwrap());
    languages.by_name("Sample Records").unwrap()
}

/// プレーンテキストで開いたタブを、作り話のレコードの言語にする
pub(super) fn open_records(
    cx: &mut TestAppContext,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, configure);
    set_language(&view, records(), cx);
    (view, cx)
}

fn set_language(view: &Entity<DocumentView>, language: Language, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
}

/// エディタコンポーネントに渡した言語の名前（覚えている名前と同じであることも確かめる）
fn editor_language(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        let name = view.editor.read(cx).language_name().to_string();
        assert_eq!(view.applied.highlighter(), name, "渡した名前を覚えている");
        name
    })
}

/// 項目の色のハイライトが、描くときに色を聞かれた回数（ほかのテストと同じ数を数えるので、増えたかだけを見る）
fn records_painted() -> u64 {
    crate::instrument::report_json()["spans"]["highlight.records"]["count"]
        .as_u64()
        .unwrap_or(0)
}

/// 描き直す
fn render(cx: &mut VisualTestContext) {
    cx.update(TestWindowExt::render_frame);
}

// MARK: 項目の伏せ字

/// 偽の秘密の字（伏せる項目の値に入れる）
const CANARY: &str = "ZZMASKED7";

/// 作り話の、伏せる項目のある定義（幅 16。5–13 桁目が伏せる項目で、`format` があるので見せれば値を出す）
const MASKED_DEFINITION: &str = r#"
name = "Sample Records"
sensitive = true

[records]
width = 16
encoding = "Shift_JIS"

[[records.kind]]
name = "Member"
when = [{ at = 1, len = 2, is = ["05"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 2, values = { "AB" = "Plain" } },
  { name = "Secret", at = 5, len = 9, format = "decimal2", sensitive = true },
  { name = "Note", at = 14, len = 3 },
]
"#;

/// 描いてから、案内バーの左の文を読む
fn drawn_left(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    render(cx);
    view.read_with(cx, |view, _| {
        view.guide_bar
            .drawn()
            .map_or_else(String::new, |(_, text)| text.left.clone())
    })
}

/// 描いてから、バーの右に見せている間の印があるかを読む
fn shows_unmasked_mark(cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|window, _| window.try_find(MASKING_OFF_ID).is_some())
}

/// 伏せる項目にカーソルを置くと、バーは値の代わりに `●●●●` を出す。`:set nomask`・コマンドで見せると値が出て、
/// バーの右に見せている間の印が出る。もう一度で伏せに戻る。伏せない項目の値は、伏せていても出す
#[gpui_kit::test]
fn the_records_bar_hides_a_masked_value(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &format!("05AB{CANARY}xyz\n"), |_| {});
    set_language(&view, language_of(MASKED_DEFINITION), cx);
    keys(cx, "4l");
    let masked = drawn_left(&view, cx);
    assert!(masked.ends_with("●●●●"), "{masked}");
    assert!(!masked.contains(CANARY), "{masked}");
    assert!(!shows_unmasked_mark(cx));
    keys(cx, ":set nomask<enter>");
    assert!(drawn_left(&view, cx).contains(CANARY));
    assert!(shows_unmasked_mark(cx));
    keys(cx, ":set mask<enter>");
    assert!(!drawn_left(&view, cx).contains(CANARY));
    assert!(!shows_unmasked_mark(cx));
    // コマンド（パレット・メニュー・`<Leader>` の 1 字と同じ）で入れ替える
    cx.dispatch_action(crate::actions::ToggleFieldMasking);
    assert!(drawn_left(&view, cx).contains(CANARY));
    cx.dispatch_action(crate::actions::ToggleFieldMasking);
    assert!(!drawn_left(&view, cx).contains(CANARY));
    // 伏せない項目
    keys(cx, "2h");
    assert!(drawn_left(&view, cx).ends_with("AB = Plain"));
}

/// 見せたまま、伏せる項目のある別の定義の言語へ替えると、伏せに戻す（バーは値を出さず、見せている間の印も消える）
#[gpui_kit::test]
fn switching_to_another_masked_layout_masks_again(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &format!("05AB{CANARY}xyz\n"), |_| {});
    set_language(&view, language_of(MASKED_DEFINITION), cx);
    keys(cx, "4l:set nomask<enter>");
    assert!(drawn_left(&view, cx).contains(CANARY));
    let other = MASKED_DEFINITION.replace("Sample Records", "Other Sample Records");
    let mut languages = Languages::builtin();
    languages.add(LanguageDefinition::parse(&other).unwrap());
    set_language(
        &view,
        languages.by_name("Other Sample Records").unwrap(),
        cx,
    );
    let drawn = drawn_left(&view, cx);
    assert!(drawn.ends_with("●●●●"), "{drawn}");
    assert!(!drawn.contains(CANARY), "{drawn}");
    assert!(!shows_unmasked_mark(cx));
}

/// 伏せる項目のない定義のタブでは、見せている間の印を出さない（見せたまま、定義を読み直して伏せる項目が
/// なくなっても）
#[gpui_kit::test]
fn a_layout_without_masked_fields_shows_no_unmasked_mark(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &format!("05AB{CANARY}xyz\n"), |_| {});
    set_language(&view, language_of(MASKED_DEFINITION), cx);
    keys(cx, ":set nomask<enter>");
    assert!(shows_unmasked_mark(cx));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::DefinitionReloaded(records()), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!shows_unmasked_mark(cx));
}

/// 伏せる項目のある定義の言語にしたタブを開いて描く
fn open_masked<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, "a.txt", text, |_| {});
    set_language(&view, language_of(MASKED_DEFINITION), cx);
    render(cx);
    (view, cx)
}

/// 作り話の 16 バイトの行（伏せる項目は行の 4..13）
fn member() -> String {
    format!("05AB{CANARY}xyz")
}

/// 覆う場所（描くときは本文の場所いっぱいで、エディタコンポーネントの枠より広い。ここでは枠を四方に広げたもので
/// 代える）
fn area(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    view.read_with(cx, |view, cx| {
        view.editor.read(cx).input_bounds().dilate(px(8.))
    })
}

/// 描いてから、今の配置での重ね描きを求める
fn layer(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    fade_is_plugged: bool,
) -> MaskLayer {
    render(cx);
    let area = area(view, cx);
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let layout = view.document.language().records().unwrap();
        mask_layer(state, layout, fade_is_plugged, area)
    })
}

/// 重ね描きの帯の場所
fn band_bounds(layer: &MaskLayer) -> Vec<Bounds<Pixels>> {
    layer.bands.iter().map(|band| band.bounds).collect()
}

/// タブが今頼んでいる差し込みのままの重ね描き
fn drawn_layer(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> MaskLayer {
    let plugged = view.read_with(cx, |view, _| view.applied.fade_is_plugged());
    layer(view, cx, plugged)
}

/// 覆う場所のうち、行番号の欄より右
fn body(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let area = area(view, cx);
    let left = view.read_with(cx, |view, cx| text_left(view.editor.read(cx)).unwrap());
    Bounds::from_corners(Point::new(left, area.top()), area.bottom_right())
}

/// 行 `row` の段の全部を、本文の場所の幅いっぱいにした帯（本文の場所の中だけ）
fn row_band(view: &Entity<DocumentView>, cx: &mut VisualTestContext, row: usize) -> Bounds<Pixels> {
    let body = body(view, cx);
    let row = view.read_with(cx, |view, cx| view.editor.read(cx).row_bounds(row).unwrap());
    Bounds::from_corners(
        Point::new(body.left(), row.top()),
        Point::new(body.right(), row.bottom()),
    )
    .intersect(&body)
}

/// 見えている行の番号
fn visible_rows(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Range<usize> {
    view.read_with(cx, |view, cx| {
        view.editor.read(cx).visible_row_range().unwrap()
    })
}

/// エディタコンポーネントが、行 `row` の頭から `range` の所を置いた場所
fn placed(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    row: usize,
    range: Range<usize>,
) -> Bounds<Pixels> {
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let start = RopeText(state.text()).line_start(row);
        state
            .range_to_bounds(&(start + range.start..start + range.end))
            .unwrap()
    })
}

/// 伏せている重ね描きを描くか
fn draws_masks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let view = view.read(cx);
        let masking = super::super::records::masking_layout(&view.document)
            .cloned()
            .map(Rc::new);
        let ground = view.corner_ground(cx);
        view.records
            .render_masks(masking, view.applied.fade_is_plugged(), ground, window, cx)
            .is_some()
    })
}

/// 色を付けない解き手（項目の塗りは色の名前を引かない）
struct NoStyles;

impl HighlightStyleResolver for NoStyles {
    fn style(&self, _: &str) -> Option<HighlightStyle> {
        None
    }
}

/// タブが差し込んだハイライト（差し込んだときの値で作り直したもの）が、本文に返すスタイル（何もしない所は除く）
fn plugged_styles(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Vec<(Range<usize>, HighlightStyle)> {
    cx.update(|window, cx| {
        let (factory, name, editor) = {
            let view = view.read(cx);
            let applied = &view.applied;
            let factory = crate::highlight::factory(
                applied.column_colors(),
                applied.field_tints(),
                applied.field_masking(),
                applied.tinted(),
                view.document.language(),
            );
            (
                factory,
                applied.highlighter().to_string(),
                view.editor.clone(),
            )
        };
        let mut highlighter = factory(&name).unwrap();
        editor.update(cx, |state, cx| {
            let text = state.text().clone();
            highlighter.update(None, &text, false, window, cx);
            highlighter
                .styles(&(0..text.len()), &NoStyles)
                .into_iter()
                .filter(|(_, style)| *style != HighlightStyle::default())
                .collect()
        })
    })
}

/// 色付けを切っても、伏せているタブはハイライトを差したまま（エディタの言語は `zz-records`）で、伏せる項目の字を
/// 消す（項目の背景は塗らない）。見せると、色付けを切ったタブと同じくプレーンテキストの名前に戻り、伏せ直すと差す
#[gpui_kit::test]
fn masking_survives_turning_highlighting_off(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n", member()));
    let plugged =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.applied.fade_is_plugged());
    keys(cx, ":set nosyntax<enter>");
    cx.run_until_parked();
    assert_eq!(editor_language(&view, cx), "zz-records");
    assert!(plugged(cx));
    let faded = HighlightStyle {
        fade_out: Some(1.0),
        ..HighlightStyle::default()
    };
    assert_eq!(plugged_styles(&view, cx), [(4..13, faded)]);
    keys(cx, ":set nomask<enter>");
    cx.run_until_parked();
    assert_eq!(editor_language(&view, cx), "text");
    assert!(!plugged(cx));
    keys(cx, ":set mask<enter>");
    cx.run_until_parked();
    assert_eq!(editor_language(&view, cx), "zz-records");
    assert!(plugged(cx));
}

/// 色を付けているタブで見せると、字を消さないハイライトに差し替え（項目の背景は塗ったまま）、伏せ直すと戻す
#[gpui_kit::test]
fn unmasking_replugs_the_highlighter(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n", member()));
    let faded = |cx: &mut VisualTestContext| {
        plugged_styles(&view, cx)
            .into_iter()
            .filter(|(_, style)| style.fade_out.is_some())
            .map(|(range, _)| range)
            .collect::<Vec<_>>()
    };
    assert_eq!(faded(cx), [4..13]);
    keys(cx, ":set nomask<enter>");
    assert_eq!(faded(cx), [0usize..0; 0]);
    assert!(!plugged_styles(&view, cx).is_empty(), "背景は塗ったまま");
    keys(cx, ":set mask<enter>");
    assert_eq!(faded(cx), [4..13]);
}

/// 伏せ字の切り替えはテキストを変えない: 前後で、テキスト・カーソル・選択が同じで、`u` は切り替えの前の編集を
/// 戻す（切り替えは元に戻す履歴に入らない）
#[gpui_kit::test]
fn toggling_masking_keeps_the_text(cx: &mut TestAppContext) {
    let text = format!("{m}\n{m}\n", m = member());
    let (view, cx) = open_masked(cx, &text);
    keys(cx, "x");
    let edited = format!("5AB{CANARY}xyz\n{}\n", member());
    let state = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let editor = view.editor.read(cx);
            (editor.text().to_string(), editor.selected_range())
        })
    };
    let before = state(cx);
    assert_eq!(before.0, edited);
    keys(cx, ":set nomask<enter>");
    keys(cx, ":set mask!<enter>");
    keys(cx, ":set mask!<enter>");
    assert_eq!(state(cx), before);
    // Visual の選択も、コマンドで切り替えても保つ
    keys(cx, "jvll");
    let selected = state(cx);
    cx.dispatch_action(crate::actions::ToggleFieldMasking);
    cx.dispatch_action(crate::actions::ToggleFieldMasking);
    assert_eq!(state(cx), selected);
    keys(cx, "<esc>u");
    assert_eq!(state(cx).0, text);
    keys(cx, "u");
    assert_eq!(state(cx).0, text);
}

/// 見えている行の伏せる項目ごとに、その字の場所の [`MaskCell`] が 1 つ（ASCII の 9 字は 9 桁の幅。全角の字も、
/// エディタコンポーネントが置いた幅のまま）。帯はない。スクロールすると見えている行に付いてきて、見せると重ね描きを
/// やめる
#[gpui_kit::test]
fn mask_layer_covers_masked_fields(cx: &mut TestAppContext) {
    // 1 行目の伏せる項目は全角 2 字と 5 字（Shift_JIS で 9 桁。UTF-8 で 4..15）
    let full_width = "05ABＺＺ12345xyz";
    let text = std::iter::once(full_width.to_string())
        .chain((1..80).map(|_| member()))
        .map(|line| line + "\n")
        .collect::<String>();
    let (view, cx) = open_masked(cx, &text);
    let masked = |row: usize| if row == 0 { 4..15 } else { 4..13 };
    let expected = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        visible_rows(view, cx)
            .map(|row| placed(view, cx, row, masked(row)))
            .collect::<Vec<_>>()
    };
    let cells = |layer: &MaskLayer| {
        layer
            .cells
            .iter()
            .map(|cell: &MaskCell| cell.cell)
            .collect::<Vec<_>>()
    };
    let top = drawn_layer(&view, cx);
    assert_eq!(band_bounds(&top), Vec::new());
    assert_eq!(visible_rows(&view, cx).start, 0);
    assert_eq!(cells(&top), expected(&view, cx));
    let space = cx.update(|window, cx| shape(window, " ", Hsla::default(), cx).width);
    let columns = top.cells[1].cell.size.width / space;
    assert!((columns - 9.).abs() < 0.01, "{columns}");
    let body = body(&view, cx);
    for cell in &top.cells {
        assert_eq!(cell.shown, cell.cell.intersect(&body));
    }
    // スクロールしても、見えている行に付いてくる
    keys(cx, "60G");
    let scrolled = drawn_layer(&view, cx);
    assert!(visible_rows(&view, cx).start > 0);
    assert_eq!(band_bounds(&scrolled), Vec::new());
    assert_eq!(cells(&scrolled), expected(&view, cx));
    assert!(draws_masks(&view, cx));
    keys(cx, ":set nomask<enter>");
    assert!(!draws_masks(&view, cx));
}

/// 伏せる項目のある定義では、[`MASKABLE_LINE_BYTES`] を超える行（上流がハイライトに尋ねない 1 万バイトを超える行も）
/// は、その行の高さ・本文の幅の帯 1 つになる。ちょうどの行は、ふつうの行と同じくセル。横にスクロールしても帯のまま
#[gpui_kit::test]
fn a_long_line_is_banded(cx: &mut TestAppContext) {
    let long = |bytes: usize| format!("05AB{CANARY}{}", "x".repeat(bytes - 13));
    let lines = [
        member(),
        long(MASKABLE_LINE_BYTES + 1),
        member(),
        long(MASKABLE_LINE_BYTES),
        long(10_001),
    ];
    let (view, cx) = open_masked(cx, &(lines.join("\n") + "\n"));
    keys(cx, ":set nowrap<enter>");
    let layer = drawn_layer(&view, cx);
    assert_eq!(
        band_bounds(&layer),
        [row_band(&view, cx, 1), row_band(&view, cx, 4)]
    );
    let line_height = view.read_with(cx, |view, cx| view.editor.read(cx).line_height().unwrap());
    assert_eq!(layer.bands[0].bounds.size.height, line_height);
    let cells: Vec<_> = layer.cells.iter().map(|cell| cell.cell).collect();
    let mut fields: Vec<_> = [0, 2, 3]
        .into_iter()
        .map(|row| placed(&view, cx, row, 4..13))
        .collect();
    // ちょうどの行の、定義の幅（16）より先
    fields.push(placed(&view, cx, 3, 16..MASKABLE_LINE_BYTES));
    assert_eq!(cells, fields);
    // 長い行の終わりまで横にスクロールしても、帯は本文の幅いっぱい
    keys(cx, "2G$");
    let scrolled = drawn_layer(&view, cx);
    let body = body(&view, cx);
    assert_eq!(
        band_bounds(&scrolled),
        [row_band(&view, cx, 1), row_band(&view, cx, 4)]
    );
    for band in band_bounds(&scrolled) {
        assert_eq!((band.left(), band.right()), (body.left(), body.right()));
    }
}

/// カーソルの行の帯は、エディタコンポーネントが今の行に塗る背景と同じ地の色で塗る（ほかの行の帯は本文の背景の色）。
/// 本文の全部を覆う帯は、本文の背景の色
#[gpui_kit::test]
fn a_band_on_the_cursor_line_takes_the_current_line_ground(cx: &mut TestAppContext) {
    let long = format!("05AB{CANARY}{}", "x".repeat(MASKABLE_LINE_BYTES));
    let (view, cx) = open_masked(cx, &format!("{long}\n{long}\n"));
    keys(cx, ":set nowrap<enter>2G");
    let layer = drawn_layer(&view, cx);
    let lines: Vec<_> = layer.bands.iter().map(|band| band.line).collect();
    assert_eq!(lines, [BandLine::Other, BandLine::Current]);
    let ground = view.read_with(cx, DocumentView::corner_ground);
    assert_ne!(ground.current, ground.plain, "今の行に背景を塗るテーマ");
    assert_eq!(layer.bands[0].color(&ground), ground.plain);
    assert_eq!(layer.bands[1].color(&ground), ground.current);
    keys(cx, "gg");
    let lines: Vec<_> = drawn_layer(&view, cx)
        .bands
        .iter()
        .map(|band| band.line)
        .collect();
    assert_eq!(lines, [BandLine::Current, BandLine::Other]);
    let unplugged = layer_lines(&view, cx);
    assert_eq!(unplugged, [BandLine::Other]);
}

/// 字を消すハイライタがないときの帯の、地の種類
fn layer_lines(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<BandLine> {
    layer(view, cx, false)
        .bands
        .iter()
        .map(|band| band.line)
        .collect()
}

/// 折り返した長い行は、見えている段の全部が 1 つの帯に入る。行の頭が画面より上にあるときは、帯は本文の上端から
#[gpui_kit::test]
fn a_wrapped_long_line_is_banded_over_all_its_rows(cx: &mut TestAppContext) {
    // 画面に収まらない長さ（折り返すと画面の下まで続く）
    let long = format!(
        "05AB{CANARY}{}",
        " ZZMASKED7".repeat(MASKABLE_LINE_BYTES / 2)
    );
    let (view, cx) = open_masked(cx, &format!("{}\n{long}\n{}\n", member(), member()));
    keys(cx, ":set wrap<enter>");
    let layer = drawn_layer(&view, cx);
    let line_height = view.read_with(cx, |view, cx| view.editor.read(cx).line_height().unwrap());
    let band = row_band(&view, cx, 1);
    assert_eq!(band_bounds(&layer), [band]);
    assert!(band.size.height > line_height * 2., "{band:?}");
    assert_eq!(band.bottom(), body(&view, cx).bottom(), "画面の下まで続く");
    // 行の頭を画面の上へ出す
    keys(cx, "2Gzt<c-e><c-e><c-e>");
    let scrolled = drawn_layer(&view, cx);
    assert_eq!(visible_rows(&view, cx).start, 1);
    let body = body(&view, cx);
    assert_eq!(scrolled.bands.len(), 1);
    assert_eq!(scrolled.bands[0].bounds.top(), body.top());
    assert_eq!(scrolled.bands[0].bounds.left(), body.left());
}

/// 折り返しで伏せる項目が 2 段にまたがる行は、その行の全部の段を帯にする（字ごとに位置を尋ねない）
#[gpui_kit::test]
fn a_masked_field_split_by_wrapping_bands_its_line(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{m}\n{m}\n", m = member()));
    keys(cx, ":set wrap<enter>");
    // 1 段に 8 字ほど（伏せる項目の途中で折り返す幅）
    let left = view.read_with(cx, |view, cx| text_left(view.editor.read(cx)).unwrap());
    let space = cx.update(|window, cx| shape(window, " ", Hsla::default(), cx).width);
    cx.simulate_resize(size(left + space * 8. + px(24.), px(400.)));
    render(cx);
    let line_height = view.read_with(cx, |view, cx| view.editor.read(cx).line_height().unwrap());
    let field = placed(&view, cx, 0, 4..13);
    assert!(field.size.height > line_height * 1.5, "{field:?}");
    let layer = drawn_layer(&view, cx);
    assert_eq!(layer.cells, Vec::new());
    assert_eq!(
        band_bounds(&layer),
        [row_band(&view, cx, 0), row_band(&view, cx, 1)]
    );
}

/// 字を消すハイライトを差し込むよう頼んでいなければ、本文の全部を 1 つの帯にする。配置の前（エディタコンポーネント
/// を作っただけで、見えている行が分からない）も同じ
#[gpui_kit::test]
fn the_whole_body_is_banded_until_the_fade_is_plugged(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n", member()));
    let unplugged = layer(&view, cx, false);
    assert_eq!(band_bounds(&unplugged), [body(&view, cx)]);
    assert_eq!(unplugged.cells, Vec::new());
    let area = Bounds::new(Point::new(px(0.), px(0.)), size(px(400.), px(300.)));
    let before = cx.update(|window, cx| {
        let state = cx.new(|cx| EditorState::new(window, cx).default_value(member()));
        let layout = language_of(MASKED_DEFINITION);
        mask_layer(state.read(cx), layout.records().unwrap(), true, area)
    });
    assert_eq!(band_bounds(&before), [area]);
    assert_eq!(before.cells, Vec::new());
}

/// 不可視文字の枠を付け直すのを待つ
fn wait_for_frames(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

/// 不可視文字を出しているとき、伏せている所（伏せる項目・読めない行）のスペースの記号と全角スペースの枠は描かない。
/// 伏せない項目の中は今のまま。見せると全部出て、伏せ直すと、枠は調べ直しを待たずに消える
#[gpui_kit::test]
fn invisible_marks_skip_masked_fields(cx: &mut TestAppContext) {
    // 1 行目: 伏せる項目に半角と全角の空白、伏せない項目（Note）に半角の空白。2 行目: 伏せない項目に全角の空白。
    // 3 行目: 種類の分からない行（丸ごと伏せる）
    let first = "05ABZ Z\u{3000}MASKx z";
    let second = format!("05AB{CANARY}\u{3000}z");
    let third = "99 a\u{3000}b";
    let text = format!("{first}\n{second}\n{third}\n");
    let second_start = first.len() + 1;
    let third_start = second_start + second.len() + 1;
    let (view, cx) = open_masked(cx, &text);
    let frames =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.invisibles.framed(cx));
    // 描いたスペースの記号の場所
    let spaces = |cx: &mut VisualTestContext| {
        render(cx);
        view.read_with(cx, |view, _| {
            view.invisibles
                .drawn_blanks()
                .iter()
                .filter(|cell| cell.blank == Blank::Space)
                .map(|cell| cell.cell.origin)
                .collect::<Vec<_>>()
        })
    };
    let space_at = |cx: &mut VisualTestContext, offset: usize| {
        view.read_with(cx, |view, cx| {
            view.editor
                .read(cx)
                .range_to_bounds(&(offset..offset + 1))
                .unwrap()
                .origin
        })
    };
    let full_width = |start: usize, line: &str| {
        let at = start + line.find('\u{3000}').unwrap();
        at..at + 3
    };
    wait_for_frames(cx);
    assert_eq!(frames(cx), [full_width(second_start, &second)]);
    let open_space = first.rfind(' ').unwrap();
    let open_cell = space_at(cx, open_space);
    assert_eq!(spaces(cx), [open_cell]);
    // 見せると全部
    keys(cx, ":set nomask<enter>");
    wait_for_frames(cx);
    assert_eq!(
        frames(cx),
        [
            full_width(0, first),
            full_width(second_start, &second),
            full_width(third_start, third)
        ]
    );
    let all = [
        space_at(cx, first.find(' ').unwrap()),
        open_cell,
        space_at(cx, third_start + third.find(' ').unwrap()),
    ];
    assert_eq!(spaces(cx), all);
    // 伏せ直すと、枠は待たずに消え、調べ直すと伏せない所だけに戻る
    keys(cx, ":set mask<enter>");
    assert_eq!(frames(cx), [0usize..0; 0]);
    wait_for_frames(cx);
    assert_eq!(frames(cx), [full_width(second_start, &second)]);
}

/// ブロックのカーソルが伏せている所（伏せる項目・読めない行）にあると、中の字を描かない（ブロックだけ）。伏せない
/// 項目と、見せている間は描く
#[gpui_kit::test]
fn the_block_cursor_draws_no_glyph_on_a_masked_field(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n99{CANARY}\n", member()));
    let glyph = |cx: &mut VisualTestContext| {
        render(cx);
        view.read_with(cx, |view, _| view.cursor.glyph().map(str::to_string))
    };
    keys(cx, "2l");
    assert_eq!(glyph(cx).as_deref(), Some("A"));
    keys(cx, "2l");
    assert_eq!(glyph(cx), None);
    keys(cx, "j0");
    assert_eq!(glyph(cx), None);
    keys(cx, ":set nomask<enter>");
    assert_eq!(glyph(cx).as_deref(), Some("9"));
    keys(cx, "k5|");
    assert_eq!(glyph(cx).as_deref(), Some("Z"));
}

/// 描いてから、出ている知らせの文を読む
fn notice(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    render(cx);
    view.read_with(cx, |view, _| view.notice_text().map(str::to_string))
}

/// `ga`・`g8` は、伏せている項目と読めない行の上では、文字と符号の代わりに伏せていることだけを出す。伏せない項目と、
/// 見せている間は、そのまま出す
#[gpui_kit::test]
fn ga_and_g8_do_not_show_a_masked_character(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n99{CANARY}\n", member()));
    let masked = Some("Masked field: character not shown".to_string());
    keys(cx, "3|ga");
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("<A>  65,  Hex 41,  Octal 101")
    );
    keys(cx, "5|ga");
    assert_eq!(notice(&view, cx), masked);
    keys(cx, "g8");
    assert_eq!(notice(&view, cx), masked);
    keys(cx, "j0ga");
    assert_eq!(notice(&view, cx), masked);
    keys(cx, ":set nomask<enter>k5|ga");
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("<Z>  90,  Hex 5a,  Octal 132")
    );
    keys(cx, "g8");
    assert_eq!(notice(&view, cx).as_deref(), Some("5a"));
}

/// 描いてから、OS のアクセシビリティの API へ最後に渡した木（上流のデバッグ用の JSON）を読む
fn accessibility_tree(cx: &mut VisualTestContext) -> String {
    render(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .expect("スクリーンリーダーがつながっていれば木を作る")
}

/// 伏せている間は、本文の入力欄の値（スクリーンリーダーなどへ渡す本文）に、伏せる項目の字を出さない。
/// 見せている間は、画面と同じく出す
#[gpui_kit::test]
fn the_accessibility_tree_does_not_carry_a_masked_value(cx: &mut TestAppContext) {
    let (_view, cx) = open_masked(cx, &format!("{}\n", member()));
    cx.simulate_accessibility_activation();
    assert!(!accessibility_tree(cx).contains(CANARY));
    keys(cx, ":set nomask<enter>");
    assert!(accessibility_tree(cx).contains(CANARY));
    keys(cx, ":set mask<enter>");
    assert!(!accessibility_tree(cx).contains(CANARY));
    // 伏せる項目を直す入力欄（伏せ字の入力欄。上流が値を出さない）
    keys(cx, "5|<space>e");
    let tree = accessibility_tree(cx);
    assert!(tree.contains("PasswordInput"), "{tree}");
    assert!(!tree.contains(CANARY));
}

/// 伏せている項目に（一部でも）重なる選択で検索バーを開いても、「選択を検索語に」でも、値を検索欄に入れない。
/// 伏せていない所の選択は、今までどおり入れる
#[gpui_kit::test]
fn the_find_bar_does_not_take_a_masked_selection(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n", member()));
    let pattern = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| fields(view, cx).1;
    // 伏せる項目は行の 4..13（5〜13 桁）
    keys(cx, "5|vll");
    act(cx, OpenFind);
    assert_eq!(pattern(&view, cx), "", "選択が伏せる項目の中");
    keys(cx, "<esc>3|vll");
    act(cx, UseSelectionForFind);
    assert_eq!(pattern(&view, cx), "", "選択の一部が伏せる項目");
    act(cx, OpenFind);
    assert_eq!(pattern(&view, cx), "");
    keys(cx, "<esc>2|vl");
    act(cx, OpenFind);
    assert_eq!(pattern(&view, cx), "5A", "伏せていない所");
    // 検索バーを閉じても Visual モードのまま。もう一度の Esc で抜けてから `:` を開く（Visual モードから開くと
    // `'<,'>` が入り、範囲を受けない `:set` は断られる）
    keys(cx, "<esc><esc>:set nomask<enter>5|vll");
    act(cx, OpenFind);
    assert_eq!(pattern(&view, cx), &CANARY[..3], "見せている間は入れる");
}

/// 定義の幅より長い行（レコードが改行なしでつながった行）は、幅から先を全部伏せる（2 件目の伏せる項目の値も）。
/// カーソルの字・`ga` も同じ範囲を見る
#[gpui_kit::test]
fn the_part_past_the_width_is_masked(cx: &mut TestAppContext) {
    let line = format!("{}{}", member(), member());
    let (view, cx) = open_masked(cx, &format!("{line}\n"));
    let masked: Vec<bool> = view.read_with(cx, |view, cx| {
        (0..line.len())
            .map(|offset| view.records.is_masked_at(offset, &view.document, cx))
            .collect()
    });
    let expected: Vec<bool> = (0..line.len())
        .map(|offset| (4..13).contains(&offset) || offset >= 16)
        .collect();
    assert_eq!(masked, expected);
    keys(cx, "17|ga");
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("Masked field: character not shown")
    );
}

/// 伏せる手当ては、バーと長さの印の見張りによらない（見張りを止めても、伏せる所はカーソルの字・`ga` で伏せたまま）。
/// 見張りは本文がテキストの間だけで、伏せるかは文書（伏せ字の切り替えと言語の定義）だけで決まる
#[gpui_kit::test]
fn masking_does_not_depend_on_the_records_watch(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n", member()));
    let masked = cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.records
                .place(&Language::default(), &Body::Text, false, cx);
            view.records.is_masked_at(5, &view.document, cx)
        })
    });
    assert!(masked);
}

/// 伏せているタブでは、見つからなかった知らせに検索語を出さない（`*` で作った検索語は、打っていない伏せる値を
/// 含む）。見せている間は出す
#[gpui_kit::test]
fn pattern_not_found_hides_the_pattern_while_masked(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\nplain\n", member()));
    keys(cx, "*ddn");
    let shown = notice(&view, cx).unwrap();
    assert!(shown.starts_with("E486: Pattern not found"), "{shown}");
    assert!(!shown.contains(CANARY), "{shown}");
    keys(cx, ":set nomask<enter>n");
    let shown = notice(&view, cx).unwrap();
    assert!(shown.contains(CANARY), "{shown}");
}

/// `:marks` は、印の行の文字のうち伏せる範囲を `●` にする（読めない行は全部）。見せている間は、そのまま出す
#[gpui_kit::test]
fn marks_hide_masked_fields(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n99{CANARY}\n", member()));
    keys(cx, "majmb:marks<enter>");
    let listed = notice(&view, cx).unwrap();
    assert!(!listed.contains(CANARY), "{listed}");
    let hidden = "●".repeat(CANARY.len());
    assert!(
        listed.contains(&format!("a 1:0 05AB{hidden}xyz")),
        "{listed}"
    );
    assert!(listed.contains(&format!("b 2:0 ●●{hidden}")), "{listed}");
    keys(cx, ":set nomask<enter>:marks<enter>");
    let listed = notice(&view, cx).unwrap();
    assert!(listed.contains(&format!("a 1:0 {}", member())), "{listed}");
    assert!(listed.contains(&format!("b 2:0 99{CANARY}")), "{listed}");
}

/// 出しているキーガイドの中身つきの行（`キー 中身`）
fn guide_contents(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        view.shown_key_guide(cx).map_or_else(Vec::new, |guide| {
            guide
                .contents
                .iter()
                .map(|content| format!("{} {}", content.key, content.text))
                .collect()
        })
    })
}

/// 印へ跳ぶ待ち（`'`）のキーガイドは、印の行の頭のうち伏せる範囲を `●` にする（読めない行は全部）。`m` で置いた
/// 印も、跳ぶときに Vim が置く `'` の印も。見せている間は、そのまま出す
#[gpui_kit::test]
fn the_mark_hints_hide_masked_fields(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n99{CANARY}\n", member()));
    let hinted = |cx: &mut VisualTestContext| {
        keys(cx, "'");
        cx.executor().advance_clock(KEY_GUIDE_DELAY * 2);
        cx.run_until_parked();
        let contents = guide_contents(&view, cx);
        keys(cx, "<esc>");
        contents
    };
    // 1 行目に a、2 行目から gg で跳んで、2 行目に '
    keys(cx, "majgg");
    let hidden = "●".repeat(CANARY.len());
    assert_eq!(
        hinted(cx),
        [format!("' 2: ●●{hidden}"), format!("a 1: 05AB{hidden}xyz")]
    );
    // 中身を返すもう 1 つの口（行の全部）も伏せる
    let line = view.read_with(cx, |view, cx| {
        let layout = masking_layout(&view.document).unwrap();
        MaskedText::new(view.editor.read(cx).text(), layout)
            .line(0)
            .into_owned()
    });
    assert_eq!(line, format!("05AB{hidden}xyz"));
    keys(cx, ":set nomask<enter>");
    assert_eq!(
        hinted(cx),
        [format!("' 2: 99{CANARY}"), format!("a 1: {}", member())]
    );
}

/// 出しているキーガイドの行の説明（待ちの行と、一覧の段の行）
fn guide_descriptions(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Vec<&'static str> {
    view.read_with(cx, |view, cx| {
        view.shown_key_guide(cx).map_or_else(Vec::new, |guide| {
            guide
                .entries
                .iter()
                .chain(
                    guide
                        .sections
                        .iter()
                        .flat_map(|section| section.entries.iter()),
                )
                .map(|entry| entry.description)
                .collect()
        })
    })
}

/// `<Leader>` のキーガイドと F1 の一覧の `<Leader>` の段は、項目の入力欄（`e`）を固定長のレコードの定義のタブでだけ、
/// 伏せ字の切り替え（`h`）を伏せる項目のある定義のタブでだけ出す。ふつうのタブでも、キーは効いて知らせを出す
#[gpui_kit::test]
fn record_leader_hints_show_only_where_they_work(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &format!("{}\n", member()), |_| {});
    let edit = crate::registry::name_of(CommandId::EditRecordField);
    let mask = crate::registry::name_of(CommandId::ToggleFieldMasking);
    let shown = |cx: &mut VisualTestContext| {
        keys(cx, "<space>");
        cx.executor().advance_clock(LEADER_GUIDE_DELAY * 2);
        cx.run_until_parked();
        let hints = guide_descriptions(&view, cx);
        keys(cx, "<esc><f1>");
        let overview = guide_descriptions(&view, cx);
        keys(cx, "<esc>");
        assert!(!hints.is_empty() && !overview.is_empty());
        [edit, mask].map(|name| (hints.contains(&name), overview.contains(&name)))
    };
    assert_eq!(shown(cx), [(false, false), (false, false)]);
    keys(cx, "<space>h");
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("No masked fields in this file")
    );
    set_language(&view, records(), cx);
    assert_eq!(shown(cx), [(true, true), (false, false)]);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let masked = DocumentEvent::DefinitionReloaded(language_of(MASKED_DEFINITION));
            view.send_document(masked, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(shown(cx), [(true, true), (true, true)]);
}

/// 項目の入力欄で開いた入力欄が伏せ字か
fn input_masked(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    render(cx);
    view.read_with(cx, |view, cx| view.field_edit.is_masked(cx))
}

/// 伏せる項目を `<Leader>e` で開くと、入力欄は伏せ字になる（値は本当の値。伏せたまま打って確定でき、閉じれば
/// 伏せ字を解く）。伏せない項目と、見せている間は伏せ字にしない。開いたまま伏せ字を切り替えると、入力欄も合わせ、
/// 見せている間は入力欄のバーにも印を出す
#[gpui_kit::test]
fn a_masked_field_opens_a_masked_input(cx: &mut TestAppContext) {
    let (view, cx) = open_masked(cx, &format!("{}\n", member()));
    let value =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.field_edit.value(cx));
    keys(cx, "5|<space>e");
    assert!(view.read_with(cx, |view, _| view.field_edit.is_open()));
    assert!(input_masked(&view, cx));
    assert_eq!(value(cx), CANARY);
    assert!(!shows_unmasked_mark(cx));
    keys(cx, "<backspace>8<enter>");
    assert_eq!(text(&view, cx), "05ABZZMASKED8xyz\n");
    assert!(!input_masked(&view, cx));
    keys(cx, "3|<space>e");
    assert!(!input_masked(&view, cx));
    keys(cx, "<esc>:set nomask<enter>5|<space>e");
    assert!(!input_masked(&view, cx));
    assert!(shows_unmasked_mark(cx));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mask = DocumentEvent::SetOption(VimOption::Mask, Toggle::On);
            view.send_document(mask, window, cx);
        });
    });
    assert!(view.read_with(cx, |view, _| view.field_edit.is_open()));
    assert!(input_masked(&view, cx));
    assert!(!shows_unmasked_mark(cx));
}

/// レコードの言語にすると、エディタコンポーネントに `zz-records` の名前で項目の色のハイライトを差し込み、描くときに
/// 色を聞かれる。`:set nosyntax` でプレーンテキストの名前にし、`:set syntax` で戻す
#[gpui_kit::test]
fn record_fields_are_plugged_in_and_painted(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    assert_eq!(editor_language(&view, cx), "zz-records");
    let before = records_painted();
    render(cx);
    assert!(records_painted() > before, "描くときに項目の色を聞かれる");
    keys(cx, ":set nosyntax<enter>");
    cx.run_until_parked();
    assert_eq!(editor_language(&view, cx), "text");
    keys(cx, ":set syntax<enter>");
    cx.run_until_parked();
    assert_eq!(editor_language(&view, cx), "zz-records");
    // プレーンテキストに戻すと、差し込みをやめる
    set_language(&view, Languages::builtin().plain(), cx);
    assert_eq!(editor_language(&view, cx), "text");
}

/// 項目の色は配色に付いてくる: 明るい配色と暗い配色を行き来すると、今の配色の色で差し込み直す。列の色は設定で
/// 決めておき（配色で変わらない）、項目の色だけが変わったときにも差し込み直すことを見る
#[gpui_kit::test]
fn field_tints_follow_the_appearance(cx: &mut TestAppContext) {
    use zz_core::config::{Color, Palette};
    let palette = Palette::new(vec![Color::parse("#112233").unwrap()]).unwrap();
    let (view, cx) = open_records(cx, |config| config.theme.csv_palette = Some(palette));
    let tints = |cx: &mut VisualTestContext| {
        let applied = view.read_with(cx, |view, _| view.applied.field_tints());
        let current = cx.update(|_, cx| FieldTints::current(cx));
        assert_eq!(applied, current, "今の配色の色を差し込んでいる");
        applied
    };
    let apply = |appearance, cx: &mut VisualTestContext| {
        let mut config = AppConfig::default();
        config.theme.appearance = appearance;
        cx.update(|window, cx| crate::theme::apply(&config, window, cx));
        cx.run_until_parked();
    };
    apply(Appearance::Light, cx);
    let light = tints(cx);
    apply(Appearance::Dark, cx);
    let dark = tints(cx);
    assert_ne!(light, dark);
    // 暗い地の上では、項目の色を濃くする（明るい配色と同じ濃さだと切れ目が見えない）
    for tint in [FieldTint::Even, FieldTint::Odd] {
        assert!(dark.of(tint).a > light.of(tint).a, "{tint:?}");
    }
    apply(Appearance::Light, cx);
    assert_eq!(tints(cx), light);
    // 差し込み直しても、編集はそのままできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), &TEXT[1..]);
}

/// `values` にない値の色は、明るい配色でも暗い配色でも、検索の一致（今いる一致も）の色と見分けられる（隣に一致が
/// あっても 1 つの塊に見えない）。どちらも背景に塗る色
#[gpui_kit::test]
fn unknown_values_are_not_painted_like_search_matches(cx: &mut TestAppContext) {
    use super::super::match_marks::{CURRENT_FOUND_ALPHA, FOUND_ALPHA};
    use gpui_kit::component::ActiveTheme as _;

    let (_view, cx) = open_records(cx, |_| {});
    for appearance in [Appearance::Light, Appearance::Dark] {
        let mut config = AppConfig::default();
        config.theme.appearance = appearance;
        cx.update(|window, cx| crate::theme::apply(&config, window, cx));
        cx.run_until_parked();
        let (unknown, warning) = cx.update(|_, cx| {
            let unknown = FieldTints::current(cx).of(FieldTint::UnknownValue);
            (unknown, cx.theme().warning)
        });
        for alpha in [FOUND_ALPHA, CURRENT_FOUND_ALPHA] {
            assert_ne!(unknown, warning.opacity(alpha), "{appearance:?}");
        }
        // 濃さだけ違う同じ色相では、隣り合うと見分けられない。色相の差（1 周を 1 として）を 60° 以上にする
        let apart = (unknown.h - warning.h).abs();
        assert!(
            apart.min(1.0 - apart) >= 1.0 / 6.0,
            "{appearance:?}: {unknown:?} {warning:?}"
        );
    }
}

/// レコードの言語では、括弧も引用符も補わない（補うと 2 字入って、行の長さが変わる）。エディタコンポーネントは、
/// 次の字が空白か行末のときだけ補うので、新しい行で打つ
#[gpui_kit::test]
fn brackets_and_quotes_are_not_closed(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, "Go([{\"'<esc>");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), format!("{TEXT}([{{\"'\n"));
}

// MARK: 案内バーの固定長の種類

/// 描いてから、描いているカーソルの位置の案内（案内バーの固定長の種類を出していなければ `None`）
fn readout(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<RecordReadout> {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.guide_bar
            .readout(&view.document, view.shown_cursor(cx), cx)
    })
}

/// 描いているカーソルの位置の、レコードの行の上の案内
fn line_readout(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> LineReadout {
    match readout(view, cx) {
        Some(RecordReadout::Line(line)) => Some(line),
        _ => None,
    }
    .unwrap()
}

/// 作り話の定義の `Detail` の項目
fn detail(name: &str, at: usize, len: usize, value: ReadoutValue) -> ReadoutPlace {
    ReadoutPlace::Field {
        kind: "Detail".to_string(),
        name: name.to_string(),
        columns: ColumnSpan::new(at, len).unwrap(),
        value,
    }
}

/// 描いてから、バーの場所を読む（出していなければ `None`）
fn bar(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    render(cx);
    cx.update(|window, _| window.try_find(GUIDE_BAR_ID).map(|bar| bar.bounds()))
}

/// ログのうち、`event`（`records.watching` など）の行
fn records_log(event: &str, run: impl FnOnce()) -> Vec<(log::Level, String)> {
    capture_log(run)
        .into_iter()
        .filter(|line| line.text.starts_with(&format!("{event} ")))
        .map(|line| (line.level, line.text))
        .collect()
}

/// カーソルを動かすと、案内がカーソルの項目になる（種類・名前・桁・値と、カーソルの桁・行の長さ）
#[gpui_kit::test]
fn the_bar_reads_the_field_under_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    assert_eq!(
        line_readout(&view, cx),
        LineReadout {
            column: 1,
            length: 12,
            width: 12,
            place: detail("Kind", 1, 2, ReadoutValue::None),
        }
    );
    keys(cx, "3l");
    let known = line_readout(&view, cx);
    assert_eq!(known.column, 4);
    assert_eq!(
        known.place,
        detail(
            "Code",
            3,
            2,
            ReadoutValue::Known {
                text: "AA".to_string(),
                meaning: "First".to_string(),
            }
        )
    );
    // 次の行の同じ桁は、`values` にない値
    keys(cx, "j");
    assert_eq!(
        line_readout(&view, cx).place,
        detail(
            "Code",
            3,
            2,
            ReadoutValue::Unknown {
                text: "ZZ".to_string(),
            }
        )
    );
    keys(cx, "l");
    assert_eq!(
        line_readout(&view, cx).place,
        ReadoutPlace::Unnamed {
            kind: "Detail".to_string(),
            columns: ColumnSpan::new(5, 1).unwrap(),
        }
    );
    // Visual モードでは、動かしている端（描いているカーソル）の項目。バーもその位置で描く（エディタコンポーネントの
    // カーソルは選択の後ろ）
    keys(cx, "v7l");
    let end = line_readout(&view, cx);
    assert_eq!(
        (end.column, end.place),
        (12, detail("Name", 10, 3, ReadoutValue::None))
    );
    render(cx);
    let second_line = TEXT.find('\n').unwrap() + 1;
    assert_eq!(
        view.read_with(cx, |view, _| view
            .guide_bar
            .drawn()
            .map(|(cursor, _)| *cursor)),
        Some(second_line + 11)
    );
}

/// レコードでない所（最後の改行のあとの空の行）では案内がないが、本文の高さが動かないよう、バーは出したまま。
/// バーは本文の下、ステータスバーの上
#[gpui_kit::test]
fn the_bar_stays_between_the_body_and_the_status_bar(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, without_vim);
    assert!(matches!(readout(&view, cx), Some(RecordReadout::Line(_))));
    let shown = bar(cx).unwrap();
    assert_eq!(shown.size.height, px(24.));
    let (body, badge) = cx.update(|window, cx| {
        (
            view.read(cx).editor.read(cx).input_bounds(),
            window.find(MODE_BADGE_ID).bounds(),
        )
    });
    assert!(body.bottom() <= shown.top(), "{body:?} {shown:?}");
    assert!(shown.bottom() <= badge.top(), "{shown:?} {badge:?}");
    cx.update(|_, cx| view.update(cx, |view, cx| view.restore_cursor(TEXT.len(), cx)));
    assert_eq!(readout(&view, cx), Some(RecordReadout::Outside));
    assert_eq!(bar(cx), Some(shown));
}

/// バーを出すのはレコードの言語のタブだけ。見張り始め・やめたときだけログに書き（名前は書かない）、定義を読み直した
/// ときは新しい定義で読む
#[gpui_kit::test]
fn the_bar_follows_the_language(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    assert_eq!(readout(&view, cx), None);
    assert_eq!(bar(cx), None);
    let logged = records_log("records.watching", || set_language(&view, records(), cx));
    assert_eq!(
        logged,
        [(log::Level::Debug, "records.watching on=true".to_string())]
    );
    assert!(bar(cx).is_some());
    keys(cx, "3l");
    // 定義を読み直して名前が替わると、見張ったまま新しい定義で読む
    let renamed = language_of(&DEFINITION.replace("\"Code\"", "\"Item\""));
    let logged = records_log("records.watching", || {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.send_document(DocumentEvent::DefinitionReloaded(renamed), window, cx);
            });
        });
        cx.run_until_parked();
    });
    assert_eq!(logged, []);
    assert!(matches!(
        line_readout(&view, cx).place,
        ReadoutPlace::Field { name, .. } if name == "Item"
    ));
    let logged = records_log("records.watching", || {
        set_language(&view, Languages::builtin().plain(), cx);
    });
    assert_eq!(
        logged,
        [(log::Level::Debug, "records.watching on=false".to_string())]
    );
    assert_eq!(readout(&view, cx), None);
    assert_eq!(bar(cx), None);
}

/// 差分の一覧は、レコードの言語にしてもバーを出さない（本文がテキストでない）
#[gpui_kit::test]
fn a_diff_listing_has_no_bar(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use gpui_kit::AppContext as _;
    use zz_core::app::diff::DiffInput;

    use crate::diff_view::DiffView;
    use crate::host::memory::MemoryHost;

    let side = |title: &str| DiffInput {
        title: title.into(),
        text: TEXT.into(),
    };
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    let diff = cx.update(|window, cx| {
        let config = AppConfig::default();
        let view =
            cx.new(|cx| DiffView::new(side("old.txt"), side("new.txt"), config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    let listings = diff.read_with(cx, |diff, _| diff.listing_views());
    assert_ne!(listings.len(), 0);
    for listing in &listings {
        assert!(listing.read_with(cx, |listing, _| listing.is_diff_listing()));
        set_language(listing, records(), cx);
        assert_eq!(readout(listing, cx), None);
    }
}

/// 案内が収まらないほどウインドウを狭くしても、縮むのは左（案内）だけ。左は折り返さずに切り詰め、右（桁と長さ）は
/// 同じ大きさのままウインドウの中に収まる
#[gpui_kit::test]
fn a_narrow_window_truncates_only_the_readout(cx: &mut TestAppContext) {
    let (_view, cx) = open_records(cx, |_| {});
    keys(cx, "3l");
    let placed = |cx: &mut VisualTestContext| {
        render(cx);
        cx.update(|window, _| {
            (
                window.viewport_size().width,
                window.find(GUIDE_LEFT_ID).bounds(),
                window.find(GUIDE_RIGHT_ID).bounds(),
            )
        })
    };
    let (_, wide_readout, wide_length) = placed(cx);
    assert!(wide_readout.right() <= wide_length.left());
    // 左の半分ほどしか入らない幅（左右の余白と間は 12 + 16 + 12 px）
    let narrow = wide_readout.size.width / 2. + wide_length.size.width + px(40.);
    cx.simulate_resize(size(narrow, px(400.)));
    let (window, readout, length) = placed(cx);
    assert_eq!(length.size, wide_length.size, "{length:?}");
    assert!(length.right() <= window, "{length:?} {window:?}");
    assert_eq!(readout.size.height, wide_readout.size.height, "{readout:?}");
    assert!(readout.size.width < wide_readout.size.width, "{readout:?}");
    assert!(readout.size.width > px(0.), "{readout:?}");
    assert!(readout.right() <= length.left(), "{readout:?} {length:?}");
}

// MARK: 裏の確かめとステータスバー

/// 形の合わない行の数（見張っていない・まだ確かめていなければ `None`）
fn problems(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, |view, _| view.records.problems())
}

/// ステータスバーの項目の文と、注意の色か（出していなければ `None`）。描いたかも確かめる
fn status(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<(String, bool)> {
    let status = view.read_with(cx, |view, _| view.records.status(&view.document));
    render(cx);
    let drawn = cx.update(|window, _| window.try_find(STATUS_ID).is_some());
    assert_eq!(drawn, status.is_some(), "{status:?}");
    status
}

/// 打ち終えてから確かめるまでの間、時計を進める
fn wait_for_check(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(CHECK_DELAY);
    cx.run_until_parked();
}

/// 見張り始めたらすぐ確かめる。打ったら、打ち終えて待ってから確かめ直す（待つ前は前の数のまま）。直せば 0 に戻る
#[gpui_kit::test]
fn lines_that_do_not_fit_are_counted_after_typing(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    assert_eq!(problems(&view, cx), Some(0));
    keys(cx, "x");
    assert_eq!(problems(&view, cx), Some(0), "待つ前は前の数");
    wait_for_check(cx);
    assert_eq!(problems(&view, cx), Some(1));
    keys(cx, "jx");
    wait_for_check(cx);
    assert_eq!(problems(&view, cx), Some(2));
    keys(cx, "uu");
    wait_for_check(cx);
    assert_eq!(problems(&view, cx), Some(0));
}

/// 続けて打てば、確かめるのは打ち終えたあとの 1 回だけ（打つたびに全体を確かめない）。ログは数だけ
#[gpui_kit::test]
fn typing_in_a_row_checks_once(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    let logged = records_log("records.checked", || {
        for _ in 0..3 {
            keys(cx, "x");
            cx.executor().advance_clock(CHECK_DELAY / 2);
            cx.run_until_parked();
        }
        wait_for_check(cx);
    });
    assert_eq!(logged.len(), 1, "{logged:?}");
    let (level, line) = &logged[0];
    assert_eq!(*level, log::Level::Debug);
    assert!(
        line.starts_with("records.checked problems=1 wrong_length=1 unencodable=0 ms="),
        "{line}"
    );
    assert_eq!(problems(&view, cx), Some(1));
}

/// 定義を読み直したら、待たずに新しい定義で確かめ直す
#[gpui_kit::test]
fn a_reloaded_definition_is_checked_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    assert_eq!(problems(&view, cx), Some(0));
    let wider = language_of(&DEFINITION.replace("width = 12", "width = 13"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::DefinitionReloaded(wider), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(problems(&view, cx), Some(3));
}

/// ステータスバーの項目は、レコードの長さと形の合わない行の数、定義と違う文字コード。プレーンテキストに替えると消える
#[gpui_kit::test]
fn the_status_bar_shows_the_record_length_and_problems(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    let set_encoding = |encoding, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.send_document(DocumentEvent::SetEncoding(encoding), window, cx);
            });
        });
        cx.run_until_parked();
    };
    set_encoding(TextEncoding::ShiftJis, cx);
    assert_eq!(status(&view, cx), Some(("12".to_string(), false)));
    keys(cx, "x");
    wait_for_check(cx);
    assert_eq!(
        status(&view, cx),
        Some(("12 · lines off: 1".to_string(), true))
    );
    set_encoding(TextEncoding::Utf8, cx);
    assert_eq!(
        status(&view, cx),
        Some(("12 · lines off: 1 · expects Shift_JIS".to_string(), true))
    );
    set_language(&view, Languages::builtin().plain(), cx);
    assert_eq!(problems(&view, cx), None);
    assert_eq!(status(&view, cx), None);
}

// MARK: 長さの印

/// 印がない
const NO_MARKS: [Range<usize>; 0] = [];

/// 長さの印の範囲（エディタコンポーネントが編集に追従させた今の範囲）
fn length_marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    view.read_with(cx, |view, cx| view.records.ranges(cx))
}

/// 長さの印を上に出し直した回数
fn raised(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, _| view.records.raised())
}

/// 変更箇所の印を切る設定
fn change_marks_off(config: &mut AppConfig) {
    config.editor.change_marks = false;
}

/// 変更箇所の印の設定を替える
fn set_change_marks(view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext) {
    let mut config = view.read_with(cx, |view, _| view.config.clone());
    config.editor.change_marks = on;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    cx.run_until_parked();
}

/// 配色を明るい・暗いにする
fn apply_appearance(appearance: Appearance, cx: &mut VisualTestContext) {
    let mut config = AppConfig::default();
    config.theme.appearance = appearance;
    cx.update(|window, cx| crate::theme::apply(&config, window, cx));
    cx.run_until_parked();
}

/// 描き直したあとの、本文の左端からテキストの左端までの幅（行番号の欄と帯を含む）
fn text_origin(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Pixels {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.editor.read(cx).text_origin_offset().unwrap()
    })
}

/// 長さの違う行に印を出す。続いた行は 1 つの印で、行の頭から次の行の頭まで。打ったら打ち終えて待ってから出し直し、
/// 直せば消える
#[gpui_kit::test]
fn length_marks_show_the_lines_that_do_not_fit(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    assert_eq!(length_marks(&view, cx), NO_MARKS);
    keys(cx, "x");
    wait_for_check(cx);
    assert_eq!(problems(&view, cx), Some(1));
    assert_eq!(length_marks(&view, cx), [0..12]);
    keys(cx, "jx");
    wait_for_check(cx);
    assert_eq!(length_marks(&view, cx), [0..24]);
    keys(cx, "uu");
    wait_for_check(cx);
    assert_eq!(problems(&view, cx), Some(0));
    assert_eq!(length_marks(&view, cx), NO_MARKS);
}

/// 変更箇所の印を切っていても、レコードの言語のタブは帯の場所（幅 3 px と、行番号との間の 4 px）を取る。
/// プレーンテキストに替えると放して戻る
#[gpui_kit::test]
fn a_records_tab_takes_the_strip_without_change_marks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, change_marks_off);
    let plain = text_origin(&view, cx);
    set_language(&view, records(), cx);
    assert_eq!(text_origin(&view, cx), plain + px(7.));
    set_language(&view, Languages::builtin().plain(), cx);
    assert_eq!(text_origin(&view, cx), plain);
    assert_eq!(length_marks(&view, cx), NO_MARKS);
}

/// 変更箇所の印を切って入れると、その帯が長さの印より後にできて上に描かれるので、長さの印を今の範囲のまま作り直して
/// 上に出す。入れたまま・定義を読み直したときは出し直さない。開いたタブをレコードの言語にしたときは、長さの印が
/// 後にできるので出し直さない
#[gpui_kit::test]
fn turning_change_marks_on_raises_the_length_marks(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, "x");
    wait_for_check(cx);
    assert_eq!(raised(&view, cx), 0);
    set_change_marks(&view, false, cx);
    assert_eq!(raised(&view, cx), 0);
    set_change_marks(&view, true, cx);
    assert_eq!(raised(&view, cx), 1);
    assert_eq!(length_marks(&view, cx), [0..12], "範囲はそのまま");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::DefinitionReloaded(records()), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(raised(&view, cx), 1);
    set_change_marks(&view, false, cx);
    set_change_marks(&view, true, cx);
    assert_eq!(raised(&view, cx), 2);
}

/// 長さのマークは赤紫で、配色の明るい・暗いに付いてくる（範囲はそのまま）。色が変わったときだけマークを出し直し、
/// 同じ外観を当て直しても出し直さない
#[gpui_kit::test]
fn length_marks_follow_the_appearance(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, "x");
    wait_for_check(cx);
    let color = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.records.color());
    let recolored =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.records.recolored());
    apply_appearance(Appearance::Light, cx);
    assert_eq!(color(cx), misfit_color(false));
    let before = recolored(cx);
    apply_appearance(Appearance::Dark, cx);
    assert_eq!(color(cx), misfit_color(true));
    assert_eq!(recolored(cx), before + 1);
    apply_appearance(Appearance::Dark, cx);
    assert_eq!(recolored(cx), before + 1);
    assert_eq!(length_marks(&view, cx), [0..12]);
}

/// 保存したときから 2 行目が短い（長さの印だけ）見本
const SHORT_SECOND: &str = "02AA 0012abc\n02ZZ 0034de\n02BB 0056ghi\n";

/// [`SHORT_SECOND`] の 1 行目の頭の字を消し（変更箇所の印と長さの印が重なる）、3 行目の頭の字を書き換えた
/// （変更箇所の印だけ）画面。どちらの印も出し終えて、カーソルは 3 行目
fn overlapping_marks(cx: &mut TestAppContext) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let (view, cx) = open(cx, "a.txt", SHORT_SECOND, |_| {});
    set_language(&view, records(), cx);
    keys(cx, "x2jrX");
    cx.executor().advance_clock(COMPUTE_DELAY.max(CHECK_DELAY));
    cx.run_until_parked();
    assert_eq!(length_marks(&view, cx), [0..24]);
    let changed = view.read_with(cx, |view, cx| view.change_marks.ranges(cx));
    assert_eq!(changed, [0..12, 24..37]);
    (view, cx)
}

/// 帯の `row` 行目（0 始まり）の上半分の点
fn strip_point(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    row: usize,
) -> Point<Pixels> {
    render(cx);
    view.read_with(cx, |view, cx| view.change_mark_point(row, cx))
        .unwrap()
}

/// このタブが頼んだ「差分のタブを開く」（比べる相手と行）を貯める
fn record_compare_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<(Compare, usize)>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, event: &DocumentViewEvent, _| {
            if let DocumentViewEvent::CompareAt { with, line } = event {
                sink.borrow_mut().push((*with, *line));
            }
        })
        .detach();
    });
    asked
}

/// 長さの印は押しても何もしない。長さの印の下に隠れた変更箇所の印は、隠れていない印と同じく、押すと差分のタブを
/// 開くよう頼む（カーソルは動かない）。長さの印だけの行を押すのは、帯の印のない行を押したのと同じ（エディタ
/// コンポーネントがその行にカーソルを置く）
#[gpui_kit::test]
fn clicking_a_length_mark_reaches_only_the_change_mark_below(cx: &mut TestAppContext) {
    let (view, cx) = overlapping_marks(cx);
    let asked = record_compare_at(&view, cx);
    let before = text_cursor(&view, cx);
    let on_both = strip_point(&view, cx, 0);
    cx.simulate_click(on_both, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*asked.borrow(), [(Compare::Saved, 1)]);
    assert_eq!(text_cursor(&view, cx), before);
    let length_only = strip_point(&view, cx, 1);
    cx.simulate_click(length_only, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 1);
    assert_eq!(text_cursor(&view, cx), 12, "2 行目の頭");
}

/// `at` を右クリックして、変更箇所の印のメニューを出したと書いたログの行
fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>) -> Vec<String> {
    capture_log(|| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
    })
    .into_iter()
    .filter(|line| line.text.starts_with("change_marks.menu "))
    .map(|line| line.text)
    .collect()
}

/// 右クリックも同じ: 長さの印の下に隠れた変更箇所の印では、変更箇所の印のメニュー（差分を開く・戻す）を出し、
/// カーソルは動かない。長さの印だけの行では、帯の印のない行と同じくエディタコンポーネントが受ける（その行に
/// カーソルを置いて本文のメニュー）
#[gpui_kit::test]
fn right_clicking_a_length_mark_reaches_only_the_change_mark_below(cx: &mut TestAppContext) {
    let (view, cx) = overlapping_marks(cx);
    let before = text_cursor(&view, cx);
    let on_both = strip_point(&view, cx, 0);
    assert_eq!(right_click(cx, on_both), ["change_marks.menu line=1"]);
    assert_eq!(text_cursor(&view, cx), before);
    let length_only = strip_point(&view, cx, 1);
    assert_eq!(right_click(cx, length_only), Vec::<String>::new());
    assert_eq!(text_cursor(&view, cx), 12, "2 行目の頭");
}
