//! 見た目: 最後の改行の後ろの空の行・不可視文字・現在行・字下げの線・検索の一致

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Background, Entity, Hsla, TestAppContext, VisualTestContext};
use zz_core::config::KeyStyle;
use zz_core::layout::invisibles::Invisible;
use zz_core::layout::view::{GuideRole, MatchKind};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, open_text};
use crate::actions::ToggleInvisibles;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, render};

/// 最後に描いた画面の行の行番号（折り返した続きの画面の行は `None`）
fn numbers(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Option<usize>> {
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .shown_rows()
            .into_iter()
            .map(|row| row.number)
            .collect()
    })
}

/// 改行で終わるテキストの後ろの空の行は、描かない（行番号も出さない）
#[gpui_kit::test]
fn the_empty_line_after_the_final_newline_is_not_drawn(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\n");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2)]);
}

/// Vim の編集で最後に空の行を足したら、その行は描く
#[gpui_kit::test]
fn an_empty_line_added_at_the_end_is_drawn(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\n");
    keys(cx, "Go");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2), Some(3)]);
    keys(cx, "<esc>");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2), Some(3)]);
}

fn invisibles(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Invisible> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_invisibles())
}

/// 最後に描いたフレームの、`color` の枠の数（枠は辺ごとの四角に分けて描かれるので、場所の違うものを数える）
fn frames_of(color: Hsla, cx: &mut VisualTestContext) -> usize {
    cx.update(|window, _| {
        let color = Background::from(color);
        let mut places: Vec<_> = window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background == color)
            .map(|quad| (quad.bounds.origin.x.0, quad.bounds.origin.y.0))
            .collect();
        places.dedup();
        places.len()
    })
}

/// 開いたタブは、スペース・タブ・改行を記号で描く（大きいテキストでなければ）。改行で終わる最後の行の後ろの空の行
/// には、改行の記号を描かない
#[gpui_kit::test]
fn blanks_and_newlines_are_drawn_as_marks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a b\tc\n");
    assert_eq!(
        invisibles(&tab, cx),
        [Invisible::Newline, Invisible::Space, Invisible::Tab]
    );
}

/// 不可視文字を隠すと、記号も枠もその場で描かなくなる。見せ直すと、また描く
#[gpui_kit::test]
fn hiding_invisibles_stops_drawing_their_marks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a b\u{3000}c\n");
    assert_ne!(invisibles(&tab, cx), []);
    act(cx, ToggleInvisibles);
    render(cx);
    assert_eq!(invisibles(&tab, cx), []);
    act(cx, ToggleInvisibles);
    render(cx);
    assert_eq!(
        invisibles(&tab, cx),
        [
            Invisible::Newline,
            Invisible::Space,
            Invisible::FullWidthSpace
        ]
    );
}

/// 全角スペースと制御文字は、枠で囲む
#[gpui_kit::test]
fn full_width_spaces_and_controls_are_framed(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\u{3000}b\u{7}c");
    assert_eq!(
        invisibles(&tab, cx),
        [Invisible::FullWidthSpace, Invisible::Control('\u{7}')]
    );
    render(cx);
    let muted = cx.update(|_, cx| cx.theme().muted_foreground);
    assert_eq!(frames_of(muted, cx), 2);
}

/// 現在行の背景の上端と、主のカーソルの上端（本文の左上から）
fn current_line_and_cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (f32, f32) {
    cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        let line = pane.current_line().expect("the current line is drawn");
        let cursor = pane.cursor().1.expect("the cursor is drawn");
        (line.y, cursor.y)
    })
}

/// カーソルの行に、現在行の背景を塗る
#[gpui_kit::test]
fn the_cursor_line_is_marked(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree\n");
    keys(cx, "j");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!(line > 0.0);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
}

/// 行単位の Visual の間も、カーソルの行に現在行の背景を塗る（選択の終わりの行ではない）
#[gpui_kit::test]
fn the_cursor_line_stays_marked_in_visual_line_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree\n");
    keys(cx, "Vj");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
}

/// 上へ伸ばした Visual の間も、カーソルの行に現在行の背景を塗る（起点の行ではない）
#[gpui_kit::test]
fn the_cursor_line_stays_marked_in_visual_mode_going_up(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree\n");
    keys(cx, "jjvk");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
    keys(cx, "<esc>Vk");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
}

fn guides(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<(f32, f32, GuideRole)> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_guides())
}

/// 字下げで構造を表す言語のファイルは、字下げの線を引く。カーソルの行が始める塊の線は、カーソルのある塊の線
#[gpui_kit::test]
fn indent_guides_are_drawn_for_code(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.rs", "fn f() {\n    x\n}\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.rs");
    let tab = selected_tab(&workspace, cx);
    render(cx);
    let found = guides(&tab, cx);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].2, GuideRole::Active);
}

/// プレーンテキストには、字下げの線を引かない
#[gpui_kit::test]
fn plain_text_has_no_indent_guides(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\n    b\n");
    assert_eq!(guides(&tab, cx), []);
}

fn matches(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<MatchKind> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_matches())
}

/// Vim で探したら、見えている一致を塗り、カーソルのある一致を濃くする。`:nohlsearch` で消える
#[gpui_kit::test]
fn vim_search_matches_are_painted(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a b a\nb a\n");
    keys(cx, "/a<enter>");
    assert_eq!(
        matches(&tab, cx),
        [MatchKind::Other, MatchKind::Current, MatchKind::Other]
    );
    keys(cx, ":nohlsearch<enter>");
    assert_eq!(matches(&tab, cx), []);
}

/// 探すパターンを打っている間も、飛ぶ先の一致を濃くして塗る
#[gpui_kit::test]
fn matches_are_painted_while_typing_the_pattern(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a b a\nb a\n");
    keys(cx, "/b");
    assert_eq!(matches(&tab, cx), [MatchKind::Current, MatchKind::Other]);
}

/// Vim を切ったら、前に探した一致を塗らない
#[gpui_kit::test]
fn turning_vim_off_stops_painting_matches(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a b a\n");
    keys(cx, "/a<enter>");
    assert_eq!(matches(&tab, cx).len(), 2);
    let mut config = text_pane_config();
    config.keymap = KeyStyle::Plain;
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    render(cx);
    assert_eq!(matches(&tab, cx), []);
}

/// Enter・`n` のあとはカーソルのある一致（途中でもよい）を濃くし、離れたらどれも同じ色。Visual モードでは、
/// 選択の動く側の端のある一致を濃くする
#[gpui_kit::test]
fn the_match_under_the_cursor_is_darker(cx: &mut TestAppContext) {
    use MatchKind::{Current, Other};
    let (_, tab, cx) = open_text(cx, "foo bar foo\nbaz foo\n");
    let steps: [(&str, &[MatchKind]); 7] = [
        ("/foo<enter>", &[Other, Current, Other]),
        ("n", &[Other, Other, Current]),
        ("ll", &[Other, Other, Current]),
        ("0", &[Other, Other, Other]),
        ("vw", &[Other, Other, Current]),
        ("ll", &[Other, Other, Current]),
        ("<esc>:noh<enter>", &[]),
    ];
    for (typed, painted) in steps {
        keys(cx, typed);
        render(cx);
        assert_eq!(matches(&tab, cx), painted, "{typed}: {}", summary(&tab, cx));
    }
}

/// テキストを変えたら、塗る一致も変わる（元に戻せば戻る）
#[gpui_kit::test]
fn painted_matches_follow_text_changes(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "foo foo\n");
    keys(cx, "/foo<enter>");
    assert_eq!(matches(&tab, cx).len(), 2);
    keys(cx, "x");
    render(cx);
    assert_eq!(matches(&tab, cx).len(), 1);
    keys(cx, "u");
    render(cx);
    assert_eq!(matches(&tab, cx).len(), 2);
}

/// 一致がとても多い大きなファイルでも、塗るのは見えている行の一致だけ。スクロールするとついていく
#[gpui_kit::test]
fn only_matches_on_the_screen_are_painted(cx: &mut TestAppContext) {
    let line = "a".repeat(40);
    let (_, tab, cx) = open_text(cx, &format!("{line}\n").repeat(5_000));
    keys(cx, "/a<enter>");
    for typed in ["", "G"] {
        keys(cx, typed);
        render(cx);
        let rows = cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_rows());
        let painted = matches(&tab, cx).len();
        assert!(
            (rows.len() - 1) * line.len() <= painted && painted <= (rows.len() + 1) * line.len(),
            "{typed}: 行 {} 個に {painted} 個",
            rows.len()
        );
        if typed == "G" {
            assert_eq!(rows.last().and_then(|row| row.number), Some(5_000));
        }
    }
}

/// 3 行にまたがる一致も塗る（カーソルは 1 行目の行末で、一致の中なので濃い）
#[gpui_kit::test]
fn a_match_across_three_lines_is_painted(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "fox bar \nx\nfox\n");
    keys(cx, "/bar \\nx\\nfox<enter>gg$");
    render(cx);
    assert_eq!(
        matches(&tab, cx),
        [MatchKind::Current],
        "{}",
        summary(&tab, cx)
    );
}

// MARK: CSV の列の色

/// 列の色を 2 色だけ書いた、暗い配色のテーマ
const COLUMNS_THEME: &str = r##"{
  "name": "Columns",
  "themes": [{
    "name": "Columns Dark",
    "mode": "dark",
    "highlight": {
      "editor.background": "#101010",
      "csv.columns": ["#112233", "#445566"],
      "syntax": {},
    },
  }],
}"##;

/// CSV をテキストで見せる設定に、テーマ `preset` を当てる（開いているタブは、配色が変わった知らせで色を付け直す）
fn apply_theme(preset: &str, cx: &mut VisualTestContext) {
    let mut config = text_pane_config();
    config.csv.table = false;
    config.theme.preset = zz_core::config::NonBlank::parse(preset).expect("a theme name");
    cx.update(|window, cx| crate::theme::apply(&config, window, cx));
    cx.run_until_parked();
}

/// 1 行目の列ごとの色（区切りの `,` を除く）
fn column_colors(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Hsla> {
    cx.run_until_parked();
    cx.update(|_, cx| tab.read(cx).pane().read(cx).line_colors(0, cx))
        .into_iter()
        .map(|(_, color)| color)
        .collect()
}

/// テキストで見せている CSV の列の色は、テーマを替えると、そのテーマの列の色（なければ組み込みの色）に付け直す。
/// 配色の明るい / 暗いを替えても付け直す
#[gpui_kit::test]
fn csv_column_colors_follow_the_theme(cx: &mut TestAppContext) {
    const PATH: &str = "/w/a.csv";
    let host = Arc::new(MemoryHost::default().with_file(PATH, "a,b,c\n"));
    let mut config = text_pane_config();
    config.csv.table = false;
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    cx.update(|_, cx| crate::theme::register(COLUMNS_THEME, cx).expect("the theme is read"));
    apply_theme("One Dark", cx);
    let built_in = column_colors(&tab, cx);
    assert!(!built_in.is_empty(), "{}", summary(&tab, cx));
    apply_theme("Columns Dark", cx);
    let themed = column_colors(&tab, cx);
    assert_ne!(themed, built_in, "{}", summary(&tab, cx));
    apply_theme("One Dark", cx);
    assert_eq!(column_colors(&tab, cx), built_in);
    // 配色の明るい / 暗いの切り替えにも付いてくる
    let mut config = text_pane_config();
    config.csv.table = false;
    config.theme.appearance = zz_core::config::Appearance::Light;
    cx.update(|window, cx| crate::theme::apply(&config, window, cx));
    cx.run_until_parked();
    assert_ne!(column_colors(&tab, cx), built_in, "{}", summary(&tab, cx));
    // 色を付け直しても、編集はそのままできる
    keys(cx, "x");
    assert_eq!(tab.read_with(cx, |tab, _| tab.text()), ",b,c\n");
}
