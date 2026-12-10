//! 固定長のレコードの言語のタブ: 項目の色を、エディタコンポーネントのハイライトの差し込み口につなぐ。
//!
//! 項目の分け方と色の種類は `zz-core`（`syntax::record_fields`）、色を背景に塗ることと色の決め方は
//! `crate::highlight` のテストで確かめている。ここでは画面とのつなぎ込み（差し込む・色を付けないタブでは外す・
//! 配色が変わったら差し込み直す・括弧を補わない）を確かめる。言語の一覧（プロセスで 1 つ）は替えず、作り話の定義から
//! 作った言語を、そのタブにだけ渡す。

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;
use zz_core::config::{AppConfig, Appearance};
use zz_core::syntax::record_fields::FieldTint;
use zz_core::syntax::{Language, LanguageDefinition, Languages};

use super::super::DocumentView;
use super::{open, text};
use crate::highlight::FieldTints;
use crate::test_support::keys;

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
    let mut languages = Languages::builtin();
    languages.add(LanguageDefinition::parse(DEFINITION).unwrap());
    languages.by_name("Sample Records").unwrap()
}

/// プレーンテキストで開いたタブを、作り話のレコードの言語にする
fn open_records(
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
