//! Vim のコマンドライン: `:` はウインドウが出す `:` のパレットで打つ（候補と最近実行した Ex コマンドの一覧）。
//!
//! パレットそのもの（打った文字で絞る・選んだ行で返す）は `palette_view` と Core の `app/ex_palette.rs` のテストが、
//! 確定したコマンドの動きは Core のテストが確かめる。ここでは、テキストのタブがパレットを出してもらい、決めた・
//! 取り消したことを Vim に渡すつなぎを確かめる。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::layout::scroll::SoftWrap;
use zz_core::vim::ModeKind;

use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::super::{TextTab, TextTabEvent};
use super::{open_read_only, untitled_session};
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::test_support::{input, keys, press};
use crate::workspace::Workspace;

/// 中身 `text` の無題のタブ 1 つをテキストのタブで開く
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (workspace, tab, cx)
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| tab.read(cx).text())
}

fn mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    cx.update(|_, cx| tab.read(cx).mode())
}

/// 開いている `:` のパレットの入力欄の文字（開いていなければ `None`）
fn ex_palette(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| workspace.read(cx).ex_palette_query(cx))
}

fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| workspace.read(cx).palette_is_open())
}

fn soft_wrap(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> SoftWrap {
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        super::super::pane_options(&tab.document, &tab.config).soft_wrap
    })
}

/// テキストのタブが `:` のパレットを頼んだときの、Vim が入れた最初の文字（頼んだ順）
fn palette_requests(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Rc<RefCell<Vec<String>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(tab, move |_, event: &TextTabEvent, _| {
            if let TextTabEvent::ExPalette(text) = event {
                seen.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    asked
}

// ---- 開く・閉じる ----

/// `:` でパレットを開き、Esc で閉じると Vim のコマンドラインも閉じる（Normal モードに戻り、`x` で 1 文字消える）
#[gpui_kit::test]
fn colon_opens_the_palette_and_escape_also_closes_the_command_line(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "abc");
    keys(cx, ":");
    assert_eq!(ex_palette(&workspace, cx).as_deref(), Some(""));
    assert_eq!(mode(&tab, cx), ModeKind::CommandLine);
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "bc", "{}", summary(&tab, cx));
}

/// パレットで打っている文字は、ステータスバーには出さない（パレットの入力欄に見えている）
#[gpui_kit::test]
fn what_is_typed_in_the_palette_is_not_shown_in_the_status_bar(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc");
    keys(cx, ":se");
    let status = tab.read_with(cx, |tab, cx| tab.status_line(cx).0);
    assert_eq!(status, "");
}

/// `:` のパレットを開いたままタブを移っても、`:` を押したタブの Vim はコマンドラインに残らない
#[gpui_kit::test]
fn switching_tabs_from_the_palette_leaves_the_command_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let tab = |id: u128, text: &str| SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        ..untitled_session(text).tabs.remove(0)
    };
    let session = Session {
        tabs: vec![tab(1, "abc"), tab(2, "")],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let first = selected_tab(&workspace, cx);
    keys(cx, ":");
    assert!(ex_palette(&workspace, cx).is_some());
    press(cx, "ctrl-tab");
    assert!(!palette_open(&workspace, cx));
    press(cx, "ctrl-shift-tab");
    assert_eq!(mode(&first, cx), ModeKind::Normal);
    keys(cx, "x");
    assert_eq!(text(&first, cx), "bc", "{}", summary(&first, cx));
}

// ---- 決める ----

/// 打った Ex コマンドを Enter で決めると、Vim が実行し、パレットを閉じて Normal モードに戻る
#[gpui_kit::test]
fn a_command_typed_in_the_palette_runs(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "a\nb\nc");
    keys(cx, ":2d<enter>");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(text(&tab, cx), "a\nc", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// 一覧の行と同じ名前の `:set` を打って Enter を押すと、打ったとおりに切り替わる（一覧の先頭の `:set wrap` を走らせ
/// たりしない）
#[gpui_kit::test]
fn the_set_command_runs_as_typed(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "abc");
    assert_eq!(soft_wrap(&tab, cx), SoftWrap::On);
    keys(cx, ":set nowrap<enter>");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(soft_wrap(&tab, cx), SoftWrap::Off);
    for command in ["set syntax", "set nosyntax", "set list", "set number"] {
        keys(cx, ":");
        input(cx, command);
        press(cx, "enter");
        assert_eq!(soft_wrap(&tab, cx), SoftWrap::Off, "{command}");
    }
    keys(cx, ":set wrap<enter>");
    assert_eq!(soft_wrap(&tab, cx), SoftWrap::On);
}

/// 一覧のふつうのコマンドを選ぶと実行し、Vim はコマンドラインを抜ける
#[gpui_kit::test]
fn an_ordinary_command_from_the_palette_runs_and_leaves_the_command_line(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "abc");
    keys(cx, ":");
    input(cx, "toggle soft wrap");
    // 先頭の行は打ったものを Vim のコマンドとして実行する行なので、次の行のふつうのコマンドを選ぶ
    press(cx, "down");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(soft_wrap(&tab, cx), SoftWrap::Off);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "bc");
}

/// 読み取り専用のタブで、編集するコマンドを決めると、止めて知らせ、パレットを閉じて Normal モードに戻る（`:` で
/// またパレットが開く）
#[gpui_kit::test]
fn an_editing_command_in_a_read_only_tab_is_refused_and_leaves_the_command_line(
    cx: &mut TestAppContext,
) {
    let (tab, cx) = open_read_only(cx, "abc");
    keys(cx, ":s/a/z/<enter>");
    assert_eq!(text(&tab, cx), "abc");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(
        cx.update(|_, cx| tab.read(cx).message()).as_deref(),
        Some("Cannot edit: the tab is read-only")
    );
    let asked = palette_requests(&tab, cx);
    keys(cx, ":");
    assert_eq!(*asked.borrow(), [""]);
}

/// `:` のパレットで決めた Ex コマンドは、タブの並びへの頼み（`:enew`）も Vim に渡す
#[gpui_kit::test]
fn the_palette_hands_tab_commands_to_vim(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "abc");
    keys(cx, ":enew<enter>");
    assert!(!palette_open(&workspace, cx));
    let selected = selected_tab(&workspace, cx);
    assert_ne!(selected, tab);
    assert_eq!(text(&selected, cx), "");
}

// ---- 最近実行した Ex コマンド・`@:` ----

/// パレットの頭に、最近実行した Ex コマンドを新しい順に並べる。何も打たずに Enter でいちばん新しいものを、下へ 1 つ
/// 動いてから Enter でその前のものを、もう 1 度実行する
#[gpui_kit::test]
fn the_palette_lists_recent_commands_first(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc");
    keys(cx, ":s/a/x/<enter>:s/b/y/<enter>");
    assert_eq!(text(&tab, cx), "xyc");
    let recent: Vec<String> = cx.update(|_, cx| {
        crate::recent_ex_commands::current(cx)
            .iter()
            .map(|text| text.as_str().to_string())
            .collect()
    });
    assert_eq!(recent, ["s/b/y/", "s/a/x/"]);
    keys(cx, "uu");
    keys(cx, ":<enter>");
    assert_eq!(text(&tab, cx), "ayc");
    keys(cx, ":");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(text(&tab, cx), "xyc");
}

/// パレットで決めた Ex コマンドは、`@:` でもう 1 度実行できる
#[gpui_kit::test]
fn at_colon_repeats_the_command_from_the_palette(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "a\na\n");
    keys(cx, ":s/a/b/<enter>j@:");
    assert_eq!(text(&tab, cx), "b\nb\n", "{}", summary(&tab, cx));
}

/// Visual モードから開いたパレットは、入力欄に `'<,'>` を入れて開く。範囲が入っていても一覧の行は出て、選んだ行
/// （`:sort`）は範囲を残して選んだ行に当たる。打った文字は `'<,'>` の付いたまま、最近実行した Ex コマンドに並ぶ
#[gpui_kit::test]
fn the_palette_from_visual_mode_starts_with_the_selection_range(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "c\nb\na\nz");
    keys(cx, "Vjj:");
    assert_eq!(ex_palette(&workspace, cx).as_deref(), Some("'<,'>"));
    // 先頭は打ったものをそのまま実行する行、2 行目が一覧の `:sort`
    input(cx, "sor");
    press(cx, "down");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(text(&tab, cx), "a\nb\nc\nz");
    let recent: Vec<String> = cx.update(|_, cx| {
        crate::recent_ex_commands::current(cx)
            .iter()
            .map(|text| text.as_str().to_string())
            .collect()
    });
    assert_eq!(recent, ["'<,'>sort"]);
}

// ---- 回数・`:norm` ----

/// 回数を付けた `:` は、パレットの入力欄に範囲を入れて開く（`3:` は `.,.+2`、`1:` は `.`）。行の数を越える範囲を
/// 決めたら、範囲が正しくないと知らせる。範囲に続けて打ったものは、その範囲に当たる
#[gpui_kit::test]
fn a_counted_colon_opens_the_palette_with_its_range(cx: &mut TestAppContext) {
    const TEXT: &str = "abc\ndef\nghi\njkl\nmno\n";
    let (workspace, tab, cx) = open(cx, TEXT);
    keys(cx, "3:");
    assert_eq!(ex_palette(&workspace, cx).as_deref(), Some(".,.+2"));
    keys(cx, "<esc>1:");
    assert_eq!(ex_palette(&workspace, cx).as_deref(), Some("."));
    keys(cx, "<esc>:");
    assert_eq!(ex_palette(&workspace, cx).as_deref(), Some(""));
    keys(cx, "<esc>9:d<enter>");
    assert_eq!(text(&tab, cx), TEXT);
    let message = cx
        .update(|_, cx| tab.read(cx).message())
        .unwrap_or_default();
    assert!(message.contains("Invalid range"), "{message}");
    keys(cx, "2:");
    input(cx, "norm x");
    press(cx, "enter");
    assert_eq!(text(&tab, cx), "bc\nef\nghi\njkl\nmno\n");
}

/// `:norm` のキーの中で開くコマンドラインはパレットに頼まない（頼むのは、打った `:` の分だけ）。打ち終えたら
/// Normal モードに戻っていて、続けて打つキーは Vim に届く
#[gpui_kit::test]
fn norm_does_not_ask_for_the_palette_for_a_command_line_in_its_keys(cx: &mut TestAppContext) {
    const TEXT: &str = "x a\nb a\nc b\n";
    let (workspace, tab, cx) = open(cx, TEXT);
    let asked = palette_requests(&tab, cx);
    for (typed, command) in ["%norm :s/a/x/", "1,2norm /b", "g/b/norm ?b"]
        .into_iter()
        .enumerate()
    {
        keys(cx, ":");
        input(cx, command);
        press(cx, "enter");
        let shown = summary(&tab, cx);
        assert_eq!(asked.borrow().len(), typed + 1, "{command}\n{shown}");
        assert_eq!(text(&tab, cx), TEXT, "{command}\n{shown}");
        assert_eq!(mode(&tab, cx), ModeKind::Normal, "{command}\n{shown}");
        assert!(!palette_open(&workspace, cx), "{command}");
    }
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "x a\nb a\n b\n");
}

/// パレットで決めた Ex コマンドは、記録しているマクロに入る。再生するとパレットを開かずに実行し、終えたら
/// Normal モードに戻っている
#[gpui_kit::test]
fn a_macro_with_a_command_line_replays_without_opening_the_palette(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = open(cx, "a,b\nc,d\ne,f\n");
    keys(cx, "qa:s/,/;/<enter>jq");
    let asked = palette_requests(&tab, cx);
    keys(cx, "@a@@");
    let shown = summary(&tab, cx);
    assert_eq!(text(&tab, cx), "a;b\nc;d\ne;f\n", "{shown}");
    assert!(asked.borrow().is_empty(), "{shown}");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{shown}");
}
