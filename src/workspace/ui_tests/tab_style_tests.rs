//! タブバーのスタイル（選んでいないタブの名前をどこまで出すか。設定の `window.tab_style`・パレットでの切り替え）。
//!
//! 描いた文字そのものは画面を出さないテストでは読めないので、タブに出す名前（描くときに使うのと同じ計算）と、
//! 描いたタブの幅で確かめる。名前の切り詰め方そのものは Core のテストにある。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, TabStyle};

use super::{
    act, file, input, last_notice, open, open_with, press, reload_settings, render, session,
    untitled, with_vim,
};
use crate::actions::{
    CompareWithSaved, CycleTabStyle, SelectTab1, SelectTab2, ToggleCommandPalette,
};
use crate::host::memory::MemoryHost;
use crate::session::Session;
use crate::workspace::Workspace;

const LONG: &str = "very-long-file-name.rs";
const WIDE: &str = "日本語の長いファイル名.txt";

/// 長い名前のファイル 2 つと短い名前のファイル 1 つ（`selected` を選んでいる）
fn long_names(selected: u128) -> (Arc<MemoryHost>, Session) {
    let host = MemoryHost::default()
        .with_file("/work/very-long-file-name.rs", "")
        .with_file("/work/日本語の長いファイル名.txt", "")
        .with_file("/work/a.md", "");
    let tabs = vec![
        file(1, "/work/very-long-file-name.rs"),
        file(2, "/work/日本語の長いファイル名.txt"),
        file(3, "/work/a.md"),
    ];
    (Arc::new(host), session(tabs, selected))
}

fn with_style(style: TabStyle) -> AppConfig {
    let mut config = AppConfig::default();
    config.window.tab_style = style;
    config
}

/// タブバーに出ている名前の並び
fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, Workspace::tab_labels)
}

/// 描いたタブの幅（並びの `index` 番目）
fn tab_width(cx: &mut VisualTestContext, index: usize) -> Pixels {
    render(cx);
    cx.update(|window, _| window.within("tab-strip").find(index).bounds().size.width)
}

#[gpui_kit::test]
fn full_shows_every_name_as_it_is(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(labels(&workspace, cx), [LONG, WIDE, "a.md"]);
}

#[gpui_kit::test]
fn flexible_shortens_the_tabs_that_are_not_selected(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_style(TabStyle::Flexible));
    assert_eq!(
        labels(&workspace, cx),
        ["very-lon…name.rs", "日本語の…名.txt", "a.md"]
    );
}

#[gpui_kit::test]
fn minimal_shortens_them_further(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_style(TabStyle::Minimal));
    assert_eq!(labels(&workspace, cx), ["very….rs", "日….txt", "a.md"]);
}

/// 選んでいるタブは、どのスタイルでも名前を上限の幅（40 桁）まで出す（選び直せば、出す名前も入れ替わる）
#[gpui_kit::test]
fn the_selected_tab_always_shows_its_whole_name(cx: &mut TestAppContext) {
    let (host, session) = long_names(1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_style(TabStyle::Minimal));
    assert_eq!(labels(&workspace, cx), [LONG, "日….txt", "a.md"]);
    act(cx, SelectTab2);
    assert_eq!(labels(&workspace, cx), ["very….rs", WIDE, "a.md"]);
    act(cx, SelectTab1);
    assert_eq!(labels(&workspace, cx), [LONG, "日….txt", "a.md"]);
}

/// 描いたタブも、短くした名前の分だけ狭くなる（選んでいるタブと短い名前のタブは変わらない）
#[gpui_kit::test]
fn the_drawn_tabs_get_narrower_with_the_style(cx: &mut TestAppContext) {
    let (host, session) = long_names(2);
    let (_workspace, cx) = open(cx, &host, Some(session));
    let full = [tab_width(cx, 0), tab_width(cx, 1), tab_width(cx, 2)];
    act(cx, CycleTabStyle);
    let flexible = [tab_width(cx, 0), tab_width(cx, 1), tab_width(cx, 2)];
    act(cx, CycleTabStyle);
    let minimal = [tab_width(cx, 0), tab_width(cx, 1), tab_width(cx, 2)];
    assert!(flexible[0] < full[0], "{flexible:?} {full:?}");
    assert!(minimal[0] < flexible[0], "{minimal:?} {flexible:?}");
    assert_eq!([flexible[1], minimal[1]], [full[1], full[1]]);
    assert_eq!([flexible[2], minimal[2]], [full[2], full[2]]);
}

/// 無題のタブの名前（先頭の行）も短くする。ファイル名と違って末尾を切る（文の中の `.` を拡張子として残さない）
#[gpui_kit::test]
fn untitled_tab_names_are_cut_at_the_end(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let tabs = vec![
        untitled(1, "a memo about the tab bar v1.2.md\nmore"),
        untitled(2, ""),
    ];
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(tabs, 2)),
        with_style(TabStyle::Flexible),
    );
    assert_eq!(labels(&workspace, cx)[0], "a memo about th…");
}

/// 長い先頭の行は、タブバーが幅で末尾を 1 度だけ切る（40 文字に切ってからもう 1 度真ん中を切らない）。
/// 画面を作ったタブ（2）も、まだ作っていないタブ（1）も同じ
#[gpui_kit::test]
fn a_long_untitled_line_is_cut_once_at_the_end(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    // 30 文字で 60 桁の行と、50 文字で 50 桁の行
    let wide = "あ".repeat(30);
    let narrow = "a".repeat(50);
    let tabs = vec![untitled(1, &wide), untitled(2, &wide), untitled(3, &narrow)];
    let (workspace, cx) = open(cx, &host, Some(session(tabs, 2)));
    let cut_wide = format!("{}…", "あ".repeat(19));
    let cut_narrow = format!("{}…", "a".repeat(39));
    assert_eq!(
        labels(&workspace, cx),
        [cut_wide.clone(), cut_wide, cut_narrow]
    );
}

/// 差分のタブの名前は、左右を別々に短くし、間の `↔` は残す
#[gpui_kit::test]
fn diff_tab_names_keep_the_arrow_between_both_sides(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/work/very-long-file-name.rs", "a\n"));
    let tabs = vec![file(1, "/work/very-long-file-name.rs")];
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(tabs, 1)),
        with_style(TabStyle::Flexible),
    );
    input(cx, "x");
    act(cx, CompareWithSaved);
    act(cx, SelectTab1);
    assert_eq!(labels(&workspace, cx)[1], "ver…ed) ↔ ve….rs");
    act(cx, CycleTabStyle);
    assert_eq!(labels(&workspace, cx)[1], "v…) ↔ v…");
    // 選べば上限の幅（40 桁）まで出す。全部（55 桁）は収まらないので、左右をそれぞれ切る。
    // 保存されているほうは名前だけを切り、拡張子と ` (saved)` を残す
    act(cx, SelectTab2);
    assert_eq!(
        labels(&workspace, cx)[1],
        "very-…me.rs (saved) ↔ very-long…-name.rs"
    );
}

/// パレットの項目で full → flexible → minimal → full と回り、今のスタイルを知らせる
#[gpui_kit::test]
fn the_palette_entry_cycles_through_the_styles(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    let (workspace, cx) = open(cx, &host, Some(session));
    let cycle = |cx: &mut VisualTestContext| {
        act(cx, ToggleCommandPalette);
        input(cx, "tab bar: cycle style");
        press(cx, "enter");
    };
    cycle(cx);
    assert_eq!(labels(&workspace, cx)[0], "very-lon…name.rs");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tab bar style: flexible")
    );
    cycle(cx);
    assert_eq!(labels(&workspace, cx)[0], "very….rs");
    cycle(cx);
    assert_eq!(labels(&workspace, cx)[0], LONG);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tab bar style: full")
    );
    // 設定ファイルにも状態ファイルにも書かない
    assert_eq!(host.state_write_count(), 0);
}

/// Vim の `:tabstyle` は、引数なしならパレットと同じく次へ回し、名前を書けばそのスタイルにする
#[gpui_kit::test]
fn colon_tabstyle_cycles_or_chooses_a_style(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    let ex = |cx: &mut VisualTestContext, command: &str| {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
    };
    ex(cx, "tabstyle");
    assert_eq!(labels(&workspace, cx)[0], "very-lon…name.rs");
    ex(cx, "tabstyle minimal");
    assert_eq!(labels(&workspace, cx)[0], "very….rs");
    ex(cx, "tabstyle full");
    assert_eq!(labels(&workspace, cx)[0], LONG);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tab bar style: full")
    );
    // 知らない名前は読めない Ex コマンドと同じ（スタイルは変えない）
    ex(cx, "tabstyle wide");
    assert_eq!(labels(&workspace, cx)[0], LONG);
    assert_eq!(host.state_write_count(), 0);
}

/// スタイルを変えたことは `debug` の行に、新しいスタイルと何で変えたか（コマンド・設定）を書く。
/// 設定のスタイルが変わっても、今出ているスタイルと同じなら書かない
#[gpui_kit::test]
fn a_style_change_is_logged_with_what_changed_it(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    host.write_config("");
    let (_workspace, cx) = open(cx, &host, Some(session));
    let lines = crate::test_support::capture_log(|| {
        act(cx, CycleTabStyle);
        host.write_config("[window]\ntab_style = \"minimal\"\n");
        reload_settings(cx);
        act(cx, CycleTabStyle);
        host.write_config("[window]\ntab_style = \"full\"\n");
        reload_settings(cx);
    });
    let texts: Vec<(log::Level, &str)> = lines
        .iter()
        .filter(|line| line.text.starts_with("tabs.style_changed"))
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            (
                log::Level::Debug,
                "tabs.style_changed style=flexible by=command"
            ),
            (
                log::Level::Debug,
                "tabs.style_changed style=minimal by=config"
            ),
            (
                log::Level::Debug,
                "tabs.style_changed style=full by=command"
            ),
        ]
    );
}

/// 設定ファイルの値を変えると、読み直しで変わる
#[gpui_kit::test]
fn reloading_the_settings_changes_the_style(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    host.write_config("");
    let (workspace, cx) = open(cx, &host, Some(session));
    host.write_config("[window]\ntab_style = \"minimal\"\n");
    reload_settings(cx);
    assert_eq!(labels(&workspace, cx)[0], "very….rs");
    host.write_config("[window]\ntab_style = \"flexible\"\n");
    reload_settings(cx);
    assert_eq!(labels(&workspace, cx)[0], "very-lon…name.rs");
    // 項目を消せば既定（full）に戻る
    host.write_config("");
    reload_settings(cx);
    assert_eq!(labels(&workspace, cx)[0], LONG);
}

/// パレットで切り替えたスタイルは、設定のほかの項目を変えて読み直しても残る（Vim の ON / OFF の切り替えと同じ）
#[gpui_kit::test]
fn a_style_chosen_at_runtime_stays_after_the_settings_are_reloaded(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    host.write_config("");
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CycleTabStyle);
    host.write_config("[editor]\n");
    reload_settings(cx);
    assert_eq!(labels(&workspace, cx)[0], "very-lon…name.rs");
    // 切り替えは、今出ているスタイルの次へ進む
    act(cx, CycleTabStyle);
    assert_eq!(labels(&workspace, cx)[0], "very….rs");
}

/// 設定ファイルのスタイルを書き換えたら、パレットで切り替えていても設定に従う
#[gpui_kit::test]
fn a_style_written_to_the_settings_wins_over_the_one_chosen_at_runtime(cx: &mut TestAppContext) {
    let (host, session) = long_names(3);
    host.write_config("");
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CycleTabStyle);
    assert_eq!(labels(&workspace, cx)[0], "very-lon…name.rs");
    host.write_config("[window]\ntab_style = \"minimal\"\n");
    reload_settings(cx);
    assert_eq!(labels(&workspace, cx)[0], "very….rs");
    // そのあとの切り替えは、設定の値の次へ進む
    act(cx, CycleTabStyle);
    assert_eq!(labels(&workspace, cx)[0], LONG);
}

// ---- 同じ名前のタブの見分け ----

/// 名前に添える親フォルダの並び
fn parents(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    workspace.read_with(cx, Workspace::tab_parents)
}

/// 同じ名前のファイル 2 つ・ほかのファイル・無題のタブ（`selected` を選んでいる）
fn same_names(selected: u128) -> (Arc<MemoryHost>, Session) {
    let host = MemoryHost::default()
        .with_file("/w/src/a/mod.rs", "")
        .with_file("/w/src/b/mod.rs", "")
        .with_file("/w/src/lib.rs", "");
    let tabs = vec![
        file(1, "/w/src/a/mod.rs"),
        file(2, "/w/src/b/mod.rs"),
        file(3, "/w/src/lib.rs"),
        untitled(4, "mod.rs"),
    ];
    (Arc::new(host), session(tabs, selected))
}

/// 同じファイル名のタブには、違いが分かる親フォルダを添える。名前が 1 つだけのタブと無題のタブには添えない
#[gpui_kit::test]
fn tabs_of_the_same_file_name_show_their_parent_folders(cx: &mut TestAppContext) {
    let (host, session) = same_names(3);
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(
        labels(&workspace, cx),
        ["mod.rs", "mod.rs", "lib.rs", "mod.rs"]
    );
    let a = Some("a".to_string());
    let b = Some("b".to_string());
    assert_eq!(parents(&workspace, cx), [a, b, None, None]);
    // 添えた分だけタブが広い（同じ名前の無題のタブより）
    assert!(tab_width(cx, 0) > tab_width(cx, 3));
    // 片方を閉じたら、残ったほうには添えない
    act(cx, SelectTab2);
    act(cx, crate::actions::CloseTab);
    assert_eq!(parents(&workspace, cx), [None, None, None]);
    assert_eq!(tab_width(cx, 0), tab_width(cx, 2));
}

/// 切り詰めるのは名前だけ。添えた親フォルダはスタイルの幅に数えず、そのまま出す
#[gpui_kit::test]
fn the_parent_folder_stays_when_the_name_is_shortened(cx: &mut TestAppContext) {
    let host = MemoryHost::default()
        .with_file("/w/first/very-long-file-name.rs", "")
        .with_file("/w/second/very-long-file-name.rs", "")
        .with_file("/w/a.md", "");
    let tabs = vec![
        file(1, "/w/first/very-long-file-name.rs"),
        file(2, "/w/second/very-long-file-name.rs"),
        file(3, "/w/a.md"),
    ];
    let (workspace, cx) = open_with(
        cx,
        &Arc::new(host),
        Some(session(tabs, 3)),
        with_style(TabStyle::Minimal),
    );
    assert_eq!(labels(&workspace, cx), ["very….rs", "very….rs", "a.md"]);
    let first = Some("first".to_string());
    let second = Some("second".to_string());
    assert_eq!(parents(&workspace, cx), [first, second, None]);
}
