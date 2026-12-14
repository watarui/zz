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

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, px,
    size,
};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::app::document::DocumentEvent;
use zz_core::app::records::{CHECK_DELAY, LineReadout, ReadoutPlace, ReadoutValue, RecordReadout};
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, Appearance};
use zz_core::encoding::TextEncoding;
use zz_core::records::ColumnSpan;
use zz_core::syntax::record_fields::FieldTint;
use zz_core::syntax::{Language, LanguageDefinition, Languages};
use zz_core::vim::LEADER_GUIDE_DELAY;

use super::super::guide_bar::{GUIDE_BAR_ID, GUIDE_LEFT_ID, GUIDE_RIGHT_ID};
use super::super::records::STATUS_ID;
use super::super::status_bar::MODE_BADGE_ID;
use super::super::{DocumentView, DocumentViewEvent};
use super::{open, text, text_cursor, without_vim};
use crate::highlight::{FieldTints, misfit_color};
use crate::registry::Compare;
use crate::test_support::{capture_log, keys};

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

/// `<Leader>` のキーガイドと F1 の一覧の `<Leader>` の段は、項目の入力欄（`e`）を固定長のレコードの定義のタブでだけ
/// 出す
#[gpui_kit::test]
fn record_leader_hints_show_only_where_they_work(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let edit = crate::registry::name_of(CommandId::EditRecordField);
    let shown = |cx: &mut VisualTestContext| {
        keys(cx, "<space>");
        cx.executor().advance_clock(LEADER_GUIDE_DELAY * 2);
        cx.run_until_parked();
        let hints = guide_descriptions(&view, cx);
        keys(cx, "<esc><f1>");
        let overview = guide_descriptions(&view, cx);
        keys(cx, "<esc>");
        assert!(!hints.is_empty() && !overview.is_empty());
        (hints.contains(&edit), overview.contains(&edit))
    };
    assert_eq!(shown(cx), (false, false));
    set_language(&view, records(), cx);
    assert_eq!(shown(cx), (true, true));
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
