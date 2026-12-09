//! 使用回数: 数える所と、表のタブ（パレットの `zz: show usage`）。
//!
//! 表の中身（章・並び・行）は Core の `app::usage` のテストに、貯める所（`crate::usage`）と書き戻し
//! （`crate::usage_store`）はそれぞれのモジュールのテストにある。どのキーがどの鍵になるかは Core の Vim と表表示の
//! テストにある。ここでは、ウインドウで打ったキー・確定した Ex コマンド・パレットで選んだものが貯める所に 1 回ずつ
//! 入ること（再生の中と `:norm` が打つキーは入らない）と、貯めたものが表を開くときに外界（`MemoryHost`）の累計へ
//! 書き戻され、読むだけの Markdown のタブに出ることを確かめる。ほかに書き戻す時（一定の間隔ごと・ウインドウを
//! 閉じた時・終了する時）も確かめる（間隔は時計を進めて待たない）。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::input::Copy;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
use zz_core::app::document::{Access, Override};
use zz_core::app::usage::{UsageSection, UsageTotals};
use zz_core::command::CommandId;
use zz_core::vim::keymap::VimKey;
use zz_core::vim::{UsePlace, VimUse};

use super::{
    PaletteScope, act, file, input, last_notice, open_path, open_with, palette_open, press,
    reload_settings, selected, selected_document_text, session, shown, tab_ids, with_vim,
    without_vim,
};
use crate::actions::{Save, SelectTab1, ToggleCommandPalette};
use crate::host::memory::{MemoryHost, USAGE_TODAY};
use crate::test_support::{keys, primary};
use crate::workspace::Workspace;
use crate::workspace::usage_write::USAGE_WRITE_INTERVAL;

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

/// 貯める所の今の回数（取り出して、そのまま戻す）を、節と名前で引ける累計の形にする
fn tallied(cx: &mut VisualTestContext) -> UsageTotals {
    cx.update(|_, cx| {
        let tally = crate::usage::tally(cx);
        let mut totals = UsageTotals::default();
        if let Some(taken) = tally.take() {
            totals.merge(&taken.delta(), USAGE_TODAY);
            tally.put_back(taken);
        }
        totals
    })
}

/// 貯める所を空にする（下ごしらえで数えたものを捨てる）
fn forget(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        crate::usage::tally(cx).take();
    });
}

/// 累計の節 `section` の行（`"N d" = 1` の形。名前の順）
fn section(totals: &UsageTotals, section: UsageSection) -> Vec<String> {
    let text = totals.to_toml();
    let head = format!("\n[{}]\n", section.key());
    let part = text.split(&head).nth(1).unwrap_or_default();
    part.lines()
        .take_while(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Vim を使い、`text` を中身にした保存済みのファイル `path` のタブ 1 つで始める
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (workspace, cx) = open_with(cx, &host, Some(session(vec![file(1, path)], 1)), with_vim());
    (host, workspace, cx)
}

/// 選んでいるタブの中身（使用回数の表）。読むだけの Markdown をプレビューで見せていて、知らせは出ていないこと
fn usage_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let text = selected_document_text(workspace, cx).unwrap_or_default();
    assert!(text.starts_with(HEADING), "{}", &text[..text.len().min(80)]);
    let (language, access, preview, notice) = workspace.read_with(cx, |workspace, cx| {
        let view = workspace
            .selected_document()
            .expect("a document tab")
            .read(cx);
        let (snapshot, ..) = view.session_parts(cx);
        (
            snapshot.language.name().to_string(),
            snapshot.access,
            snapshot.options.preview,
            view.notice_text().map(str::to_string),
        )
    });
    assert_eq!(language, "Markdown");
    assert_eq!(access, Access::ReadOnly);
    assert_eq!(preview, Override::On, "表はプレビューで開く");
    assert_eq!(notice, None, "開いただけで知らせない");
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
    cx.update(|_, cx| crate::usage::tally(cx).count_table_ex("B11"));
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
        (UsageSection::TableEx, "B11", 1),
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

/// 続けて開いても、中身が同じならそのタブへ移る（新しく開かない）。書き戻すものがなくても数え始めた日は入る。
/// パレットから開くとパレットと表のコマンドが数えられて中身が変わるので、2 回目は数えずに直に開く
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
    forget(cx);
    let open_usage = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.update_in(cx, Workspace::open_usage);
        cx.run_until_parked();
    };
    open_usage(&workspace, cx);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(selected(&workspace, cx), usage);
    // 数が変われば中身も変わるので、新しいタブで開く
    count(cx, &[CommandId::NewTab], &[]);
    open_usage(&workspace, cx);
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

// ---- 数える所 ----

/// Vim のキーは打った場所ごとの鍵（`dw` は Normal の `d` とオペレータのあとの `w`）で、確定した Ex コマンドは一覧の
/// 行の名前で、それぞれ 1 回ずつ数える（`:` を打ったのも Vim のキー）
#[gpui_kit::test]
fn vim_keys_and_ex_commands_are_counted(cx: &mut TestAppContext) {
    let (host, _, cx) = open_file(cx, "/w/a.txt", "abc def\nghi\n");
    keys(cx, "dw");
    assert_eq!(
        section(&tallied(cx), UsageSection::Vim),
        ["\"N d\" = 1", "\"O w\" = 1"]
    );
    keys(cx, ":w<enter>");
    let totals = tallied(cx);
    assert_eq!(section(&totals, UsageSection::Ex), ["\"w\" = 1"]);
    assert_eq!(
        section(&totals, UsageSection::Vim),
        ["\"N :\" = 1", "\"N d\" = 1", "\"O w\" = 1"]
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"def\nghi\n"[..]));
}

/// `:norm` が打つキーは数えない（行の数だけ増えない）。数えるのは `:norm` そのものと、それを打った `:` だけ
#[gpui_kit::test]
fn keys_typed_by_norm_are_not_counted(cx: &mut TestAppContext) {
    let (_, workspace, cx) = open_file(cx, "/w/a.txt", "a1\nb2\nc3\nd4\n");
    keys(cx, ":%norm x<enter>");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("1\n2\n3\n4\n")
    );
    let totals = tallied(cx);
    assert_eq!(section(&totals, UsageSection::Ex), ["\"norm\" = 1"]);
    assert_eq!(section(&totals, UsageSection::Vim), ["\"N :\" = 1"]);
}

/// `.` とマクロが打ち直すキーは数えない（`.` は割り当ての表の外のキーで、`@a` は `@` だけ）
#[gpui_kit::test]
fn repeats_and_macros_count_only_the_key_that_started_them(cx: &mut TestAppContext) {
    let (_, workspace, cx) = open_file(cx, "/w/a.txt", "abcdef\n");
    keys(cx, "x");
    forget(cx);
    keys(cx, "3.");
    assert_eq!(
        section(&tallied(cx), UsageSection::Vim),
        Vec::<String>::new()
    );
    keys(cx, "qaxq");
    forget(cx);
    keys(cx, "@a");
    assert_eq!(section(&tallied(cx), UsageSection::Vim), ["\"N @\" = 1"]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("\n"),
        "キーは効いた"
    );
}

/// 表表示で打った Vim のキーは、テキストの Vim と同じ鍵で数える。表の Ex は一覧の行の名前で数え、表が開いた
/// コマンドラインの `:` は 1 回だけ（表が数え、テキストの Vim は数えない）
#[gpui_kit::test]
fn table_keys_and_table_ex_commands_are_counted(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_file(cx, "/w/a.txt", "abc\n");
    host.write_file("/w/t.csv", "a,b,c\nd,e,f\ng,h,i\n");
    open_path(&workspace, cx, "/w/t.csv");
    let summary = workspace.read_with(cx, |workspace, cx| {
        let view = workspace.selected_document().expect("a document tab");
        view.read(cx).summary(cx)
    });
    assert!(summary.contains("table=0:0"), "表で開く: {summary}");
    forget(cx);
    keys(cx, "jl");
    keys(cx, ":C3<enter>");
    keys(cx, "dd");
    let totals = tallied(cx);
    assert_eq!(
        section(&totals, UsageSection::Vim),
        [
            "\"N :\" = 1",
            "\"N d\" = 1",
            "\"N j\" = 1",
            "\"N l\" = 1",
            "\"O d\" = 1"
        ]
    );
    assert_eq!(section(&totals, UsageSection::TableEx), ["\"B11\" = 1"]);
    assert_eq!(section(&totals, UsageSection::Ex), Vec::<String>::new());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("a,b,c\nd,e,f\n"),
        "表のキーは効いた"
    );
}

/// パレットで選んだ、Action を送らずに走るコマンド（表示の切り替え）も 1 回数える
#[gpui_kit::test]
fn palette_items_that_run_without_an_action_are_counted(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    act(cx, ToggleCommandPalette);
    input(cx, "edit: toggle soft wrap");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        tallied(cx).count(UsageSection::App, "edit.toggle_soft_wrap"),
        1
    );
}

/// Shift 2 回は、すべてを検索のコマンドとして 1 回数える（Action を送らずに開く）
#[gpui_kit::test]
fn double_shift_counts_as_search_everywhere(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    for _ in 0..2 {
        cx.simulate_modifiers_change(Modifiers::shift());
        cx.simulate_modifiers_change(Modifiers::none());
    }
    cx.run_until_parked();
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Everywhere
    )));
    assert_eq!(
        tallied(cx).count(UsageSection::App, "palette.search_everywhere"),
        1
    );
}

/// アプリのコマンドは受け口で数える: キー・メニュー（メニューは Action を送るだけなので、ここでは直に送る）・
/// パレット・`<Leader>` のどれから走らせても、1 回の操作で 1 回（パレットで選んだものも 2 回にならない）。
/// `<Leader>` とそのあとのキーは Vim のキーとして数えない
#[gpui_kit::test]
fn app_commands_are_counted_once_from_every_entrance(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_file(cx, "/w/a.txt", "abc\n");
    keys(cx, "x");
    forget(cx);
    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(
        section(&tallied(cx), UsageSection::App),
        ["\"file.save\" = 1"]
    );
    act(cx, Save);
    assert_eq!(
        section(&tallied(cx), UsageSection::App),
        ["\"file.save\" = 2"]
    );
    act(cx, ToggleCommandPalette);
    input(cx, "file: save");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        section(&tallied(cx), UsageSection::App),
        ["\"file.save\" = 3", "\"palette.commands\" = 1"]
    );
    forget(cx);
    keys(cx, "<space><space>");
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Everywhere
    )));
    let totals = tallied(cx);
    assert_eq!(
        section(&totals, UsageSection::App),
        ["\"palette.search_everywhere\" = 1"]
    );
    assert_eq!(section(&totals, UsageSection::Vim), Vec::<String>::new());
}

/// 受け口が上流のコンポーネントにあるコマンド（すべて選択・コピー）は数えない
#[gpui_kit::test]
fn commands_handled_upstream_are_not_counted(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![file(1, "/w/a.txt")], 1)),
        without_vim(),
    );
    forget(cx);
    press(cx, &primary("a"));
    press(cx, &primary("c"));
    act(cx, Copy);
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("abc\n"), "コピーは効いた");
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    let totals = tallied(cx);
    for part in [
        UsageSection::App,
        UsageSection::Ex,
        UsageSection::TableEx,
        UsageSection::Vim,
    ] {
        assert_eq!(section(&totals, part), Vec::<String>::new(), "{part:?}");
    }
}

// ---- 書き戻す時 ----

/// 時間を `by` だけ進める（書き戻しの間隔が来れば、裏の書き戻しまで済ませる）
fn advance(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

/// 貯めたものは一定の間隔ごとに外界の累計へ書き戻す（間隔が来るまでは書かない）。書いたら貯める所は空になり、
/// 次の間隔では、そのあとに数えたものを足す
#[gpui_kit::test]
fn counts_are_written_back_at_intervals(cx: &mut TestAppContext) {
    let (host, _, cx) = open_file(cx, "/w/a.txt", "abc\n");
    keys(cx, "x");
    advance(
        cx,
        USAGE_WRITE_INTERVAL.saturating_sub(Duration::from_secs(1)),
    );
    assert_eq!(host.usage(), UsageTotals::default(), "まだ書かない");
    advance(cx, Duration::from_secs(1));
    assert_eq!(host.usage().since(), Some(USAGE_TODAY));
    assert_eq!(host.usage().count(UsageSection::Vim, "N x"), 1);
    assert_eq!(
        section(&tallied(cx), UsageSection::Vim),
        Vec::<String>::new(),
        "書いたら空"
    );
    keys(cx, "x");
    advance(cx, USAGE_WRITE_INTERVAL);
    assert_eq!(host.usage().count(UsageSection::Vim, "N x"), 2);
}

/// 間隔が来ても、何も数えていなければ書かない（累計のファイルを作らない）
#[gpui_kit::test]
fn nothing_is_written_at_intervals_when_nothing_was_counted(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_, cx) = open_with(cx, &host, None, without_vim());
    advance(cx, USAGE_WRITE_INTERVAL + Duration::from_secs(1));
    assert_eq!(host.usage(), UsageTotals::default());
}

/// 間隔ごとの書き戻しに失敗したら、貯める所へ戻し（知らせない）、次の間隔で、そのあとに数えたものと合わせて書く
#[gpui_kit::test]
fn a_failed_write_at_an_interval_is_written_next_time(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_file(cx, "/w/a.txt", "abcd\n");
    host.set_usage_writable(false);
    keys(cx, "x");
    advance(cx, USAGE_WRITE_INTERVAL);
    assert_eq!(host.usage(), UsageTotals::default());
    assert_eq!(section(&tallied(cx), UsageSection::Vim), ["\"N x\" = 1"]);
    assert_eq!(last_notice(&workspace, cx), None, "知らせない");
    host.set_usage_writable(true);
    keys(cx, "x");
    advance(cx, USAGE_WRITE_INTERVAL);
    assert_eq!(host.usage().count(UsageSection::Vim, "N x"), 2);
}

/// 終了する時に、貯めたものをその場で書き戻す（`Workspace` を持ったままにして、消える時の書き戻しと分ける）。
///
/// macOS では流さない: テストの途中で `TestAppContext::quit` を呼ぶと、macOS ではテストの実行ファイルが
/// SIGSEGV で落ちる（原因はまだ分かっていない。Linux では通る）。終了する時の処理そのものは、どのテストの
/// 後始末でも走っている
#[gpui_kit::test]
#[cfg_attr(
    target_os = "macos",
    ignore = "テストの途中で終了を呼ぶと、macOS ではテストの実行ファイルが落ちる"
)]
fn counts_are_written_back_when_quitting(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_file(cx, "/w/a.txt", "abc\n");
    keys(cx, "x");
    cx.quit();
    assert_eq!(host.usage().count(UsageSection::Vim, "N x"), 1);
    drop(workspace);
}

/// ウインドウを閉じた時（`Workspace` が消える時）に、貯めたものをその場で書き戻す
#[gpui_kit::test]
fn counts_are_written_back_when_the_window_closes(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_file(cx, "/w/a.txt", "abc\n");
    keys(cx, "x");
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(host.usage().count(UsageSection::Vim, "N x"), 1);
}

// ---- 設定 `[usage] enabled` ----

/// 貯める所が数えていないこと（取り出せない）
fn not_counting(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| crate::usage::tally(cx).take().is_none())
}

/// 数えない設定で開いたウインドウは、キーもコマンドも数えず、間隔が来ても終了しても何も書かない
#[gpui_kit::test]
fn a_window_opened_with_usage_off_counts_and_writes_nothing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let mut config = with_vim();
    config.usage.enabled = false;
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![file(1, "/w/a.txt")], 1)),
        config,
    );
    keys(cx, "x");
    press(cx, &primary("s"));
    assert!(not_counting(cx));
    advance(cx, USAGE_WRITE_INTERVAL);
    // macOS では、テストの途中で終了を呼ぶとテストの実行ファイルが落ちるので、終了は Linux でだけ確かめる
    #[cfg(not(target_os = "macos"))]
    cx.quit();
    assert_eq!(host.usage(), UsageTotals::default());
    drop(workspace);
}

/// 設定を読み直して数えないことにすると、貯めたものを捨て（書き戻さない）、数えるのも書くのも止める。
/// 数えることに戻すと、そこから数える（止めていた間のものは入らない）
#[gpui_kit::test]
fn turning_usage_off_in_the_settings_stops_counting_and_writing(cx: &mut TestAppContext) {
    let (host, _, cx) = open_file(cx, "/w/a.txt", "abcdef\n");
    keys(cx, "x");
    host.write_config("[usage]\nenabled = false\n");
    reload_settings(cx);
    keys(cx, "x");
    assert!(not_counting(cx));
    advance(cx, USAGE_WRITE_INTERVAL);
    assert_eq!(host.usage(), UsageTotals::default());
    host.write_config("[usage]\nenabled = true\n");
    reload_settings(cx);
    keys(cx, "x");
    advance(cx, USAGE_WRITE_INTERVAL);
    assert_eq!(host.usage().count(UsageSection::Vim, "N x"), 1);
}
