//! Vim の `/` `?` は、検索バーで打つ: 開く（2 行のバーの検索欄にフォーカス）・打つたびに Vim が一致へ動き、バーが
//! 数えて塗る・Enter で一致へ動いて閉じる・Esc でカーソルとスクロールを戻す・オペレータのあとの検索・`n` `N`・
//! 日本語・Enter の別名の Ctrl のキー。検索バーの入口（Cmd-F など）から開いたバーの Enter は、今までどおり開いたまま。
//! 打っている途中に次へのボタン・ほかの入口でバーを使ったら、Vim の検索を取り消して、ふつうの検索バーとして続ける。
//! パターンの読み方は、Vim の読み方（正規表現・ignorecase と smartcase）で始まり、打っている間に押したボタンに従う。
//! バーの切り替えとは互いに持ち越さない。
//!
//! 一致へ動く決まり・オフセット・オペレータの範囲・最後の検索として覚えることは、Core のテスト
//! （`vim/headless/outside_command_line_tests.rs`・`app/find.rs`）が確かめる。ここでは、テキストのタブのつなぎを
//! 確かめる。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::layout::view::MatchKind;
use zz_core::pattern::{CaseSensitivity, PatternKind};
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::untitled_session;
use crate::actions::OpenFind;
use crate::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, click, input, keys, press, render};

/// 中身 `text` の無題のタブをテキストのタブで開く（Vim のキー）
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    tab.read_with(cx, |tab, _| tab.mode())
}

/// 描くカーソルの位置
fn cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, |tab, _| tab.text_cursor())
}

fn state(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> BarState {
    tab.read_with(cx, |tab, _| tab.find().machine().state())
}

/// 検索欄の中身と、そこにフォーカスがあるか
fn pattern_field(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (String, bool) {
    cx.update(|window, cx| tab.read(cx).find().pattern_field(window, cx))
}

/// 本文の画面にフォーカスがあるか
fn on_text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| tab.read(cx).has_focus(window, cx))
}

/// 本文の画面が最後に塗った一致の種類（見えている行の分）
fn painted(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<MatchKind> {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_matches())
}

/// いちばん上に見えている行
fn top_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).top_line(cx))
}

/// バーの一致の数（数え終えたもの）
fn counted(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, |tab, _| tab.find().machine().matches().len())
}

// ---- 開く ----

/// `/` で、ほかの入口と同じ 2 行の検索バーを開き、検索欄にフォーカスを置く。Vim はコマンドラインのモード
#[gpui_kit::test]
fn slash_opens_the_two_row_find_bar_with_the_focus_in_the_search_field(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n");
    keys(cx, "/");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
    assert_eq!(mode(&tab, cx), ModeKind::CommandLine);
    render(cx);
    let two_rows = cx.update(|window, _| {
        let pattern = window.find(PATTERN_ID).bounds();
        window
            .try_find(REPLACEMENT_ID)
            .is_some_and(|replacement| replacement.bounds().top() >= pattern.bottom())
    });
    assert!(two_rows);
    // 打っている文字は検索欄に見えているので、ステータスバーには出さない
    let status = tab.read_with(cx, |tab, cx| tab.status_line(cx).0);
    assert_eq!(status, "");
}

/// `*` `#` `n` `N` は Vim が受け、バーは開かない
#[gpui_kit::test]
fn star_and_n_do_not_open_the_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab x ab x ab\n");
    keys(cx, "*");
    assert_eq!(cursor(&tab, cx), 5);
    keys(cx, "n#N");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

// ---- 打つ ----

/// 打つたびに、開いた所の後ろの一致へカーソルが動き、バーが一致を数えて塗る（動いた先の一致は濃い）
#[gpui_kit::test]
fn typing_moves_to_the_match_and_the_bar_paints_the_matches(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab cd ab cd\n");
    keys(cx, "/cd");
    assert_eq!(cursor(&tab, cx), 3, "{}", summary(&tab, cx));
    assert_eq!(counted(&tab, cx), 2);
    assert_eq!(painted(&tab, cx), [MatchKind::Current, MatchKind::Other]);
}

/// 検索欄では日本語を打てる（IME の受け口は検索欄にあり、本文の画面は受け口を登録しない）
#[gpui_kit::test]
fn japanese_can_be_typed_in_the_search_field(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc 日本語 def\n");
    keys(cx, "/");
    assert!(!tab.read_with(cx, |tab, _| tab.takes_text_input()));
    input(cx, "日本");
    assert_eq!(pattern_field(&tab, cx), ("日本".to_string(), true));
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 4);
    assert_eq!(text(&tab, cx), "abc 日本語 def\n");
}

// ---- 読み方 ----

/// `/` で開いたバーは、Vim の検索と同じく正規表現で読む。バーが数えて塗る一致と、Enter・`n` で動く先がそろう
#[gpui_kit::test]
fn slash_reads_the_pattern_as_a_regular_expression(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x abc a.c\n");
    keys(cx, "/a.c");
    assert_eq!(counted(&tab, cx), 2);
    assert_eq!(painted(&tab, cx), [MatchKind::Current, MatchKind::Other]);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
    keys(cx, "n");
    assert_eq!(cursor(&tab, cx), 6);
}

/// 大文字小文字は Vim の設定（既定は ignorecase と smartcase）で読む: 小文字だけのパターンは区別せず、大文字を
/// 含むパターンは区別する
#[gpui_kit::test]
fn slash_ignores_case_unless_the_pattern_has_a_capital(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x foo Foo\n");
    keys(cx, "/foo");
    assert_eq!(counted(&tab, cx), 2);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
    keys(cx, "0/Foo");
    assert_eq!(counted(&tab, cx), 1);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
}

/// `:set noic` のあとは、小文字だけのパターンも大文字小文字を区別する
#[gpui_kit::test]
fn slash_matches_case_after_set_noic(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x Foo foo\n");
    keys(cx, ":set noic<enter>");
    keys(cx, "/foo");
    assert_eq!(counted(&tab, cx), 1);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
}

/// バーのボタン（正規表現か・大文字小文字を区別するか）
fn toggles(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (PatternKind, CaseSensitivity) {
    tab.read_with(cx, |tab, _| {
        let bar = tab.find().machine();
        (bar.pattern_kind(), bar.case_sensitivity())
    })
}

/// `/` で開いたバーのボタンは、今の読み方を見せる: 正規表現のボタンは入っている。大文字小文字のボタンは、打った
/// パターンを Vim の設定で読むと区別するときに入る（小文字だけなら切れていて、大文字を打てば入る）
#[gpui_kit::test]
fn the_buttons_show_how_slash_reads_the_pattern(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x foo Foo\n");
    keys(cx, "/");
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Regex, CaseSensitivity::Insensitive)
    );
    keys(cx, "fo");
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Regex, CaseSensitivity::Insensitive)
    );
    keys(cx, "<bs><bs>F");
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Regex, CaseSensitivity::Sensitive)
    );
}

/// 打っている間にボタンを切り替えたら、その切り替えに従う（正規表現を切れば文字どおりに読む）。`n` と検索の強調も、
/// 探したときの読み方で読む
#[gpui_kit::test]
fn toggling_while_typing_follows_the_toggle(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x abc a.c\n");
    keys(cx, "/a.c");
    click(cx, "regex");
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Literal, CaseSensitivity::Insensitive)
    );
    assert_eq!(counted(&tab, cx), 1);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
    keys(cx, "0n");
    assert_eq!(cursor(&tab, cx), 6);
    assert_eq!(painted(&tab, cx), [MatchKind::Current]);
}

/// `/` で開いたときの読み方（打っている間に切り替えたものも）は、次にほかの入口（Cmd-F）で開いたバーに持ち越さない
/// （バーの既定のまま、文字どおりで、大文字小文字を区別しない）
#[gpui_kit::test]
fn find_after_slash_keeps_the_toggles_of_the_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x abc a.c\n");
    keys(cx, "/a.c<enter>");
    act(cx, OpenFind);
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Literal, CaseSensitivity::Insensitive)
    );
    assert_eq!(counted(&tab, cx), 1);
    keys(cx, "<esc>/a.c");
    click(cx, "case");
    keys(cx, "<esc>");
    act(cx, OpenFind);
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Literal, CaseSensitivity::Insensitive)
    );
}

/// ほかの入口（Cmd-F）で入れた切り替えは、`/` に持ち越さない（`/` はいつも Vim の読み方で始まる）。バーの切り替えは、
/// 次にほかの入口で開いたときに戻る
#[gpui_kit::test]
fn slash_after_find_starts_with_the_vim_reading(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x foo Foo\n");
    act(cx, OpenFind);
    click(cx, "case");
    keys(cx, "<esc>/foo");
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Regex, CaseSensitivity::Insensitive)
    );
    assert_eq!(counted(&tab, cx), 2);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
    act(cx, OpenFind);
    assert_eq!(
        toggles(&tab, cx),
        (PatternKind::Literal, CaseSensitivity::Sensitive)
    );
}

// ---- Enter ----

/// `/` から開いたバーの Enter は、一致へカーソルを動かし、バーを閉じて本文に戻る。そのあとの `n` `N` は、同じ
/// パターンで続きを探す
#[gpui_kit::test]
fn enter_moves_to_the_match_and_n_continues(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a2 a3 a4\n");
    keys(cx, "/a<enter>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert!(on_text(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), 3);
    keys(cx, "n");
    assert_eq!(cursor(&tab, cx), 6);
    keys(cx, "N");
    assert_eq!(cursor(&tab, cx), 3);
    // 閉じたあとは、Vim で探した一致を塗る（カーソルの一致が濃い）
    assert_eq!(
        painted(&tab, cx),
        [
            MatchKind::Other,
            MatchKind::Current,
            MatchKind::Other,
            MatchKind::Other
        ]
    );
}

/// `?` は後ろ向きに探し、`n` も後ろ向きに続ける
#[gpui_kit::test]
fn question_mark_searches_backward(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a2 a3 a4\n");
    keys(cx, "$?a");
    assert_eq!(cursor(&tab, cx), 9, "{}", summary(&tab, cx));
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 9);
    keys(cx, "n");
    assert_eq!(cursor(&tab, cx), 6);
}

/// Enter の別名の Ctrl と文字（`Ctrl-M` `Ctrl-J`）も、Enter と同じく確定する
#[gpui_kit::test]
fn ctrl_m_and_ctrl_j_submit_the_search(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a2 a3\n");
    keys(cx, "/a<c-m>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(cursor(&tab, cx), 3);
    keys(cx, "/a<c-j>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(cursor(&tab, cx), 6);
}

/// 区切りの後ろのオフセット（`/foo/e`）は、Vim と同じく読む（バーは区切りの前を数える）
#[gpui_kit::test]
fn an_offset_after_the_pattern_is_read_like_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x foo foo\n");
    keys(cx, "/foo/e");
    assert_eq!(counted(&tab, cx), 2);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), 4);
}

/// オペレータのあとの検索（`d/foo` + Enter）は、一致までを範囲にしてオペレータを当てる。`.` も同じ検索で繰り返す
#[gpui_kit::test]
fn an_operator_before_the_search_applies_up_to_the_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\nx y two\n");
    keys(cx, "d/two<enter>");
    assert_eq!(text(&tab, cx), "two\nx y two\n", "{}", summary(&tab, cx));
    assert_eq!(state(&tab, cx), BarState::Hidden);
    keys(cx, "j0.");
    assert_eq!(text(&tab, cx), "two\ntwo\n", "{}", summary(&tab, cx));
}

/// `/` で探したパターンは、`"/` レジスタと、空のパターンの `:s` が使う（`:s` も、探したときと同じく正規表現で読む）
#[gpui_kit::test]
fn the_pattern_is_the_last_search_for_the_register_and_substitute(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc a.c\n\n");
    keys(cx, "/a.c<enter>j\"/p");
    assert_eq!(text(&tab, cx), "abc a.c\na.c\n", "{}", summary(&tab, cx));
    keys(cx, "gg:s//x/<enter>");
    assert_eq!(text(&tab, cx), "x a.c\na.c\n", "{}", summary(&tab, cx));
}

/// 検索バーの入口（Cmd-F・`<Leader>/`）から開いたバーの Enter は、今までどおり次の一致を選び、開いたまま
#[gpui_kit::test]
fn the_bar_opened_by_its_own_entry_stays_open_after_enter(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a2 a3\n");
    act(cx, OpenFind);
    keys(cx, "a<enter>");
    assert_eq!(state(&tab, cx), BarState::Open);
    keys(cx, "<esc> /a<enter>");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

// ---- Esc ----

/// Esc でバーを閉じると、カーソルとスクロール位置を、`/` を打つ前に戻す。Vim は Normal モード
#[gpui_kit::test]
fn escape_puts_the_cursor_and_the_scroll_back(cx: &mut TestAppContext) {
    let lines: Vec<String> = (1..=200).map(|line| format!("line {line}")).collect();
    let (tab, cx) = open(cx, &(lines.join("\n") + "\nneedle\n"));
    keys(cx, "5G");
    let (before, top) = (cursor(&tab, cx), top_line(&tab, cx));
    keys(cx, "/needle");
    assert!(top_line(&tab, cx) > 100, "{}", summary(&tab, cx));
    keys(cx, "<esc>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), before);
    assert_eq!(top_line(&tab, cx), top);
    assert!(on_text(&tab, cx));
}

/// 検索バーで打っている間にタブを離れたら、`/` を取り消す（戻ってきて打つキーは、本文の Vim に届く）
#[gpui_kit::test]
fn leaving_the_tab_cancels_the_search(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc abc\n");
    keys(cx, "/bc");
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.on_left(window, cx)));
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), 0);
}

/// 検索バーで `/` を打っている間に次へのボタンを押したら、ふつうの検索バーとして続ける（Vim の検索は取り消す。
/// 次の Enter も次の一致を選び、バーは開いたまま）
#[gpui_kit::test]
fn the_next_button_turns_the_search_into_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a2 a3 a4\n");
    keys(cx, "/a");
    assert_eq!(cursor(&tab, cx), 3);
    render(cx);
    click(cx, "next");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    let selected = tab.read_with(cx, |tab, _| tab.selected());
    assert_eq!(selected, 6..7, "{}", summary(&tab, cx));
    press(cx, "enter");
    assert_eq!(state(&tab, cx), BarState::Open);
}

/// 検索バーで `/` を打っている途中に、ほかの入口（Cmd-F）でバーを開いたら、Vim の検索を取り消して、ふつうの
/// 検索バーとして続ける: 打った文字は検索欄に残り、Vim は `/` を打つ前の所の Normal モードに戻る。Enter は次の一致を
/// 選んでバーは開いたまま。Esc で閉じたら、ステータスバーにコマンドラインは出ず、本文のキーは Vim に届く
#[gpui_kit::test]
fn opening_the_find_bar_while_typing_a_search_cancels_the_search(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a2 a3\n");
    keys(cx, "/a");
    assert_eq!(cursor(&tab, cx), 3);
    act(cx, OpenFind);
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), ("a".to_string(), true));
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), 0);
    keys(cx, "<enter>");
    assert_eq!(state(&tab, cx), BarState::Open);
    let selected = tab.read_with(cx, |tab, _| tab.selected());
    assert_eq!(selected, 3..4, "{}", summary(&tab, cx));
    keys(cx, "<esc>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    let status = tab.read_with(cx, |tab, cx| tab.status_line(cx).0);
    assert_eq!(status, "");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a1 2 a3\n", "{}", summary(&tab, cx));
}

/// 次へのボタンでふつうの検索バーにしても、閉じるまでは `/` で開いたときの読み方のまま（数えた一致と、次へで選ぶ
/// 一致が変わらない）
#[gpui_kit::test]
fn the_next_button_keeps_reading_the_pattern_as_slash_did(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x abc abc a.c\n");
    keys(cx, "/a.c");
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
    click(cx, "next");
    assert_eq!(counted(&tab, cx), 3);
    let selected = tab.read_with(cx, |tab, _| tab.selected());
    assert_eq!(selected, 6..9, "{}", summary(&tab, cx));
}
