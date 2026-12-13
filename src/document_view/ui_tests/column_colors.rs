//! CSV / TSV の列の色: 当てたテーマファイルの `csv.columns` で色を付け、設定の `theme.csv_palette` が上書きし、
//! どちらもなければ組み込みの色。テーマや設定が変わったら、色分けを差し込み直す。
//!
//! 色の読み方と決め方は `crate::theme` と `crate::highlight` のテストで確かめている。ここでは画面とのつなぎ込み
//! （テーマを当てた知らせ・設定の読み直しで、開いているタブの色が替わること）を確かめる。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, Color, NonBlank, Palette};

use super::super::DocumentView;
use super::{TABLE, keys, open, text, text_view};
use crate::highlight::ColumnColors;

/// 列の色を 2 色だけ書いた、暗い配色のテーマ
const THEME: &str = r##"{
  "name": "Columns",
  "themes": [{
    "name": "Columns Dark",
    "mode": "dark",
    // gpui-component が読む本文の色と並べて書ける（gpui-component は知らないキーを読み捨てる。
    // `syntax` はないと読めない）
    "highlight": {
      "editor.background": "#101010",
      "csv.columns": ["#112233", "#445566"],
      "syntax": {},
    },
  }],
}"##;

/// 色分けで開いたタブが、今差し込んでいる列の色
fn column_colors(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ColumnColors {
    view.read_with(cx, |view, _| view.applied.column_colors().clone())
}

/// 色分けで開く設定に、`preset` のテーマと `palette` の色
fn config_with(preset: &str, palette: Option<&Palette>) -> AppConfig {
    let mut config = AppConfig::default();
    text_view(&mut config);
    config.theme.preset = NonBlank::parse(preset).unwrap();
    config.theme.csv_palette = palette.cloned();
    config
}

/// 配色を当てる（開いているタブは、配色が変わった知らせで色を付け直す）
fn apply_theme(preset: &str, cx: &mut VisualTestContext) {
    let config = config_with(preset, None);
    cx.update(|window, cx| crate::theme::apply(&config, window, cx));
    cx.run_until_parked();
}

/// 設定を読み直したときと同じに、タブに設定を渡す
fn set_config(
    view: &Entity<DocumentView>,
    preset: &str,
    palette: Option<&Palette>,
    cx: &mut VisualTestContext,
) {
    let config = config_with(preset, palette);
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    cx.run_until_parked();
}

fn palette(colors: &[&str]) -> Palette {
    Palette::new(
        colors
            .iter()
            .map(|text| Color::parse(text).unwrap())
            .collect(),
    )
    .unwrap()
}

#[gpui_kit::test]
fn column_colors_come_from_the_theme_and_the_config_overrides_them(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    cx.update(|_, cx| crate::theme::register(THEME, cx).unwrap());
    // どの出どころの色も、本文の地の上で読める濃さに直してから使う
    let body =
        |cx: &mut VisualTestContext| cx.update(|_, cx| crate::highlight::editor_background(cx));
    // テーマファイルの列の色（同じ #rrggbb を設定に書いたときと同じ色になる）
    apply_theme("Columns Dark", cx);
    let themed = ColumnColors::from(&palette(&["#112233", "#445566"])).readable_on(body(cx));
    assert_eq!(column_colors(&view, cx), themed);

    // 設定の `csv_palette` がテーマの色より優先し、消せばテーマの色に戻る
    let configured = palette(&["#778899"]);
    set_config(&view, "Columns Dark", Some(&configured), cx);
    assert_eq!(
        column_colors(&view, cx),
        ColumnColors::from(&configured).readable_on(body(cx))
    );
    set_config(&view, "Columns Dark", None, cx);
    assert_eq!(column_colors(&view, cx), themed);

    // 列の色を書いていないテーマ（同じ暗い配色）に替えると、組み込みの暗い配色の色に差し込み直す
    apply_theme("One Dark", cx);
    assert_eq!(
        column_colors(&view, cx),
        ColumnColors::built_in(true).readable_on(body(cx))
    );
    apply_theme("Columns Dark", cx);
    assert_eq!(column_colors(&view, cx), themed);

    // 色を差し込み直しても、編集はそのままできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// CSV の列の色は、配色（明るい / 暗い）の切り替えと設定の `theme.csv_palette` に付いてくる
#[gpui_kit::test]
fn column_colors_follow_the_appearance_and_the_palette(cx: &mut TestAppContext) {
    use crate::highlight::ColumnColors;
    use zz_core::config::{Appearance, Color, Palette};
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    let colors = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.applied.column_colors().clone())
    };
    let apply = |appearance, cx: &mut VisualTestContext| {
        let mut config = AppConfig::default();
        text_view(&mut config);
        config.theme.appearance = appearance;
        cx.update(|window, cx| crate::theme::apply(&config, window, cx));
        cx.run_until_parked();
    };
    let body =
        |cx: &mut VisualTestContext| cx.update(|_, cx| crate::highlight::editor_background(cx));
    apply(Appearance::Light, cx);
    assert_eq!(
        colors(cx),
        ColumnColors::built_in(false).readable_on(body(cx))
    );
    apply(Appearance::Dark, cx);
    assert_eq!(
        colors(cx),
        ColumnColors::built_in(true).readable_on(body(cx))
    );
    // 設定の色
    let palette = Palette::new(vec![Color::parse("#112233").unwrap()]).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            text_view(&mut config);
            config.theme.csv_palette = Some(palette.clone());
            view.set_config(config, window, cx);
        });
    });
    assert_eq!(
        colors(cx),
        ColumnColors::from(&palette).readable_on(body(cx))
    );
    // 編集もできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 差し込んだハイライトは、テキストを変えても、同じ設定を読み直しても作り直さない（作り直すと、行ごとの状態を
/// 忘れて、見えている行まで先頭の行から読み直す）。列の色が変わったら作り直す
#[gpui_kit::test]
fn the_plugged_highlighter_is_kept_across_edits_and_the_same_config(cx: &mut TestAppContext) {
    use super::super::sync::highlighter_rebuilds;
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    let config = view.read_with(cx, |view, _| view.config.clone());
    let reload = |config: AppConfig, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
        cx.run_until_parked();
    };
    let before = highlighter_rebuilds();
    keys(cx, "x");
    keys(cx, "ia<esc>");
    reload(config.clone(), cx);
    assert_eq!(highlighter_rebuilds(), before);
    assert_eq!(text(&view, cx), TABLE);

    let mut colored = config;
    colored.theme.csv_palette = Some(palette(&["#778899"]));
    reload(colored, cx);
    assert_eq!(highlighter_rebuilds(), before + 1);
}
