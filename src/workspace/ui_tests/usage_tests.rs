//! 使用回数の表のタブ（パレットの `zz: show usage`）。
//!
//! 表の中身（章・並び・行）は Core の `app::usage` のテストに、貯める所（`crate::usage`）と書き戻し
//! （`crate::usage_store`）はそれぞれのモジュールのテストにある。ここでは、数える口で貯めたものが、表を開くときに
//! 外界（`MemoryHost`）の累計へ書き戻され、読むだけの Markdown のタブに出ることを確かめる（実機の数える所は、
//! まだつないでいないので、数える口を直に呼ぶ）。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Access, Override};
use zz_core::app::usage::{UsageSection, UsageTotals};
use zz_core::command::CommandId;
use zz_core::vim::keymap::VimKey;
use zz_core::vim::{UsePlace, VimUse};

use super::{
    act, input, last_notice, open_with, press, selected, selected_document_text, tab_ids,
    without_vim,
};
use crate::actions::{SelectTab1, ToggleCommandPalette};
use crate::host::memory::{MemoryHost, USAGE_TODAY};
use crate::workspace::Workspace;

/// 表の見出し（テストは英語で動く）
const HEADING: &str = "# Usage\n";

/// Normal の `d`
const NORMAL_D: VimUse = VimUse::Key {
    lead: None,
    chord: VimKey::Char('d'),
    place: UsePlace::Normal,
};

/// パレットで `zz: show usage` を走らせる
fn show_usage(cx: &mut VisualTestContext) {
    act(cx, ToggleCommandPalette);
    input(cx, "zz: show usage");
    press(cx, "enter");
}

/// 数える口で数える（実機では、受け口・Vim・表表示が呼ぶ）
fn count(cx: &mut VisualTestContext, commands: &[CommandId], vim: &[VimUse]) {
    cx.update(|_, cx| {
        let tally = crate::usage::tally(cx);
        for &id in commands {
            tally.count_command(id);
        }
        for &used in vim {
            tally.count_vim(used);
        }
    });
}

/// 選んでいるタブの中身（使用回数の表）。読むだけの Markdown をプレビューで見せていて、知らせは出ていないこと
fn usage_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let text = selected_document_text(workspace, cx).unwrap_or_default();
    assert!(text.starts_with(HEADING), "{}", &text[..text.len().min(80)]);
    let (language, access, preview, message) = workspace.read_with(cx, |workspace, cx| {
        let view = workspace
            .selected_document()
            .expect("a document tab")
            .read(cx);
        let (snapshot, ..) = view.session_parts(cx);
        (
            snapshot.language.name().to_string(),
            snapshot.access,
            snapshot.options.preview,
            view.shown_message(),
        )
    });
    assert_eq!(language, "Markdown");
    assert_eq!(access, Access::ReadOnly);
    assert_eq!(preview, Override::On, "表はプレビューで開く");
    assert_eq!(message, None, "開いただけで知らせない");
    text
}

/// `## {title}` の章の、見出しのあとから次の章の前まで
fn chapter<'a>(text: &'a str, title: &str) -> &'a str {
    let part = text
        .split(&format!("\n## {title}\n\n"))
        .nth(1)
        .expect("the chapter is in the table");
    part.split("\n## ").next().unwrap_or_default()
}

/// 章の最初の表の行のセル（見出しと区切りの 2 行を除く）
fn rows(part: &str) -> Vec<Vec<String>> {
    part.lines()
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'))
        .skip(2)
        .map(|line| {
            line.trim_matches('|')
                .split(" | ")
                .map(|cell| cell.trim().to_string())
                .collect()
        })
        .collect()
}

/// 数えたものは、表を開くときに書き戻され（外界の累計に入り、貯める所は空になる）、読むだけの Markdown の
/// 新しいタブの表に出る。どの一覧も 0 回の行が先で、数えた行は後ろに回る
#[gpui_kit::test]
fn show_usage_writes_back_the_counts_and_opens_the_table(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    count(
        cx,
        &[CommandId::Save, CommandId::Save, CommandId::Save],
        &[NORMAL_D, NORMAL_D, VimUse::Ex("w")],
    );
    cx.update(|_, cx| crate::usage::tally(cx).count_sheet_ex("B11"));
    show_usage(cx);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    let text = usage_tab(&workspace, cx);

    let app = rows(chapter(&text, "App commands"));
    assert_eq!(app[0][2], "0", "0 回が先: {:?}", app[0]);
    assert_eq!(
        app.last().map(Vec::as_slice),
        Some(
            &[
                "`file.save`".to_string(),
                "Save".to_string(),
                "3".to_string()
            ][..]
        )
    );
    let ex = rows(chapter(&text, "Ex commands"));
    assert_eq!(ex[0][2], "0");
    assert_eq!(
        ex.last().map(|row| (row[0].as_str(), row[2].as_str())),
        Some(("`:w`", "1"))
    );
    let vim = rows(chapter(&text, "Vim keys"));
    assert_eq!(vim[0][3], "0");
    let d = vim.last().expect("the rows of the Vim keys");
    // キー・場所・すること・回数・N・V・O
    assert_eq!(
        (d[0].as_str(), d[3].as_str(), d[4].as_str()),
        ("`d`", "2", "2")
    );
    assert!(text.contains("| `:B11` | — | 1 |"), "表表示の Ex");

    let totals = host.usage();
    assert_eq!(totals.since(), Some(USAGE_TODAY));
    for (section, name, count) in [
        (UsageSection::App, "file.save", 3),
        (UsageSection::Vim, "N d", 2),
        (UsageSection::Ex, "w", 1),
        (UsageSection::SheetEx, "B11", 1),
    ] {
        assert_eq!(totals.count(section, name), count, "{section:?} {name}");
    }
    let rest = cx.update(|_, cx| crate::usage::tally(cx).take());
    assert_eq!(
        rest.map(|rest| rest.delta().is_empty()),
        Some(true),
        "書き戻したら空"
    );
}

/// 続けて開いても、中身が同じならそのタブへ移る（新しく開かない）。書き戻すものがなくても数え始めた日は入る
#[gpui_kit::test]
fn showing_the_same_usage_again_goes_to_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    show_usage(cx);
    usage_tab(&workspace, cx);
    let usage = selected(&workspace, cx);
    assert_eq!(host.usage().since(), Some(USAGE_TODAY));
    act(cx, SelectTab1);
    assert_ne!(selected(&workspace, cx), usage);
    show_usage(cx);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(selected(&workspace, cx), usage);
    // 数が変われば中身も変わるので、新しいタブで開く
    count(cx, &[CommandId::NewTab], &[]);
    show_usage(cx);
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    assert_ne!(selected(&workspace, cx), usage);
}

/// 受け口が上流のコンポーネントにあるコマンド（コピー・元に戻す・入力欄のキーなど）は、アプリのコマンドの表に
/// 0 回として出さず、「数えていないもの」に並べる
#[gpui_kit::test]
fn commands_handled_upstream_are_listed_as_not_counted(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    show_usage(cx);
    let text = usage_tab(&workspace, cx);
    let app = chapter(&text, "App commands");
    let not_counted = chapter(&text, "Not counted");
    for id in ["edit.copy", "edit.undo", "input.move_up"] {
        assert!(!app.contains(&format!("`{id}`")), "{id}");
        assert!(not_counted.contains(&format!("`{id}`")), "{id}");
    }
    assert!(not_counted.contains("`edit.copy` (Copy)"));
    assert!(app.contains("| `zz.show_usage` | Usage |"));
}

/// 書き戻せなければ、表を開かずに知らせ、数えたものは貯める所に戻す（次に書き戻すときに入る）
#[gpui_kit::test]
fn counts_that_cannot_be_written_back_are_kept_for_next_time(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    host.set_usage_writable(false);
    count(cx, &[CommandId::Save], &[NORMAL_D]);
    show_usage(cx);
    assert_eq!(tab_ids(&workspace, cx).len(), 1, "開かない");
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        notice.starts_with("Cannot save the usage counts: "),
        "{notice}"
    );
    assert_eq!(host.usage(), UsageTotals::default());
    host.set_usage_writable(true);
    count(cx, &[CommandId::Save], &[]);
    show_usage(cx);
    usage_tab(&workspace, cx);
    assert_eq!(host.usage().count(UsageSection::App, "file.save"), 2);
    assert_eq!(host.usage().count(UsageSection::Vim, "N d"), 1);
}

/// 数えないことにしていれば、表は今の累計を読んで開くだけで、何も書き戻さない（数え始めた日も入れない）
#[gpui_kit::test]
fn when_not_counting_nothing_is_written(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    count(cx, &[CommandId::Save], &[]);
    cx.update(|_, cx| crate::usage::tally(cx).set_enabled(false));
    count(cx, &[CommandId::Save], &[]);
    show_usage(cx);
    let text = usage_tab(&workspace, cx);
    assert_eq!(host.usage(), UsageTotals::default());
    assert!(text.contains("| `file.save` | Save | 0 |"));
}
