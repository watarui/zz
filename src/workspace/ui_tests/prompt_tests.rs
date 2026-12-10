//! ウインドウ（タブの並び）の上に出す確かめの問い（zz のコンポーネントの窓）。問いの間は、後ろの本文（Vim）・タブ・パレット・
//! Shift 2 回にキーもクリックも届かず、答えたら本文にフォーカスが戻ることを確かめる。本物のアプリと同じく上流の
//! `Root` で包んだウインドウでも、Tab・Shift-Tab と取り消しのキーが窓に届くことを確かめる（`Root` の割り当ては、
//! 包まないウインドウでは効かないので、包まないテストだけではすり抜ける）。
//!
//! このファイルのテストだけが窓を入れる（ほかのテストは、テストの土台の答え方 `simulate_prompt_answer` で答える）。
//! 窓そのもののキーの表・クリック・重なりは `prompt::tests` にある。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    Entity, KeyBinding, Modifiers, TestAppContext, VisualTestContext, test::TestWindowExt as _,
};
use zz_core::app::tabs::TabId;
use zz_core::prompt::{Choices, Role};
use zz_core::vim::ModeKind;

use super::sensitive_tests::{choose, sample_secret};
use super::{
    act, input, open_path, open_with, open_wrapped, palette_open, press, tab_ids, untitled,
    with_vim, without_vim,
};
use crate::actions::{CloseTab, NewTab, ToggleCommandPalette};
use crate::document_view::DocumentView;
use crate::host::memory::MemoryHost;
use crate::session::Session;
use crate::test_support::{click, keys, primary, render};
use crate::workspace::Workspace;

/// 窓を入れて、Vim を ON にし、空の無題のタブ（1）と中身が `memo` の無題のタブ（2。選んでいる）で始める
fn open_prompting(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![untitled(1, ""), untitled(2, "memo")],
        selected: Some(TabId::new(2)),
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    (workspace, cx)
}

/// 選んでいる文書のタブ
fn document(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<DocumentView> {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .selected_document()
            .cloned()
            .expect("a document tab")
    })
}

/// 本文のテキスト・カーソル・Vim のモード
fn body(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, usize, ModeKind) {
    view.read_with(cx, |view, cx| {
        (
            view.text(cx).to_string(),
            view.editor().read(cx).cursor(),
            view.vim_mode(),
        )
    })
}

fn prompt_shown(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.has_active_prompt())
}

/// 保存していないタブを閉じようとして、問いを出す
fn ask_to_close(cx: &mut VisualTestContext) {
    act(cx, CloseTab);
    render(cx);
    assert!(prompt_shown(cx), "閉じる前に尋ねる");
}

/// 取り消せばタブは残り、隣へ移って Enter なら閉じる（キーは本物と同じ道で、窓に届く）
#[gpui_kit::test]
fn the_close_prompt_is_answered_with_keys(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    ask_to_close(cx);
    press(cx, "escape");
    assert!(!prompt_shown(cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    ask_to_close(cx);
    press(cx, "h");
    press(cx, "enter");
    assert!(!prompt_shown(cx));
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// 問いの間の Vim のキー・アプリのショートカットは、後ろの本文とタブに届かない。答えたら、本文にフォーカスが
/// 戻り、Vim のキーが効く
#[gpui_kit::test]
fn keys_do_not_reach_the_body_behind_a_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    let view = document(&workspace, cx);
    let before = body(&view, cx);
    assert_eq!(before.2, ModeKind::Normal);
    ask_to_close(cx);
    keys(cx, "ddx:ia");
    press(cx, &primary("w"));
    press(cx, "ctrl-w");
    press(cx, &primary("t"));
    assert_eq!(body(&view, cx), before);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert!(prompt_shown(cx), "表にないキーでは答えない");
    press(cx, "escape");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    // フォーカスは本文に戻っている
    keys(cx, "x");
    assert_eq!(body(&view, cx).0, "emo");
}

/// 利用者が文脈なしで割り当てたキー（ここでは `n` に新しいタブ）も、問いの間は窓のキー（`n` は取り消し）
#[gpui_kit::test]
fn a_key_bound_without_context_still_goes_to_the_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    cx.update(|_, cx| cx.bind_keys([KeyBinding::new("n", NewTab, None)]));
    ask_to_close(cx);
    press(cx, "n");
    assert!(!prompt_shown(cx), "n は取り消し");
    assert_eq!(tab_ids(&workspace, cx), [1, 2], "新しいタブは開かない");
}

/// 問いの間のクリックは、後ろのタブバーに届かない（新しいタブのボタンを押しても開かない）
#[gpui_kit::test]
fn clicks_do_not_reach_the_tab_bar_behind_a_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    // 問いの前は、押せば開く
    click(cx, "new-tab");
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    keys(cx, "itext");
    press(cx, "escape");
    ask_to_close(cx);
    let at = cx.update(|window, _| window.find("new-tab").bounds().center());
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    assert!(prompt_shown(cx));
}

/// 問いの間の Shift 2 回では、すべてを検索を開かない
#[gpui_kit::test]
fn double_shift_does_not_open_search_behind_a_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    ask_to_close(cx);
    for _ in 0..2 {
        cx.simulate_modifiers_change(Modifiers::shift());
        cx.simulate_modifiers_change(Modifiers::none());
    }
    cx.run_until_parked();
    assert!(!palette_open(&workspace, cx));
    assert!(prompt_shown(cx));
}

/// パレットの上に出た問いの Escape は問いのもの（パレットは閉じない）。答えたあとの Escape でパレットを閉じる
#[gpui_kit::test]
fn escape_answers_a_prompt_over_the_palette(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    act(cx, ToggleCommandPalette);
    assert!(palette_open(&workspace, cx));
    cx.update(|window, cx| {
        let choices = zz_core::prompt::Choices::lose_or_cancel("Close");
        let answer = crate::prompt::ask("Close?", None, &choices, window, cx);
        cx.spawn(async move |_| answer.await).detach();
    });
    render(cx);
    assert!(prompt_shown(cx));
    press(cx, "escape");
    assert!(!prompt_shown(cx));
    assert!(
        palette_open(&workspace, cx),
        "問いの Escape でパレットは閉じない"
    );
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
}

/// 問いが出ている間の終了は、Workspace を通らずにアプリ全体の受け口に来る（問いの窓は別の根）。そこでも、失うものが
/// あれば終えない（重ねて問いは出さず、出ている問いはそのまま）。答えて問いが消えたあとの終了は、ふつうに尋ねる
#[gpui_kit::test]
fn quitting_while_a_prompt_is_shown_does_not_lose_unsaved_sensitive_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/data.txt", "one\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    input(cx, "y");
    ask_to_close(cx);
    assert!(
        !cx.cx.update(Workspace::may_quit),
        "an unsaved sensitive tab is lost on quitting"
    );
    render(cx);
    assert!(prompt_shown(cx), "the prompt that was shown stays");
    assert_eq!(cx.windows().len(), 1);
    press(cx, "escape");
    assert!(!prompt_shown(cx));
    assert!(!cx.cx.update(Workspace::may_quit));
    render(cx);
    assert!(prompt_shown(cx), "now it asks about quitting");
    assert_eq!(cx.windows().len(), 1);
}

/// 本物のアプリと同じく `Root` で包み、窓を入れたウインドウ。空の無題のタブ（1）と中身が `memo` の無題のタブ
/// （2。選んでいる）で始める
fn open_prompting_in_root(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![untitled(1, ""), untitled(2, "memo")],
        selected: Some(TabId::new(2)),
    };
    let (workspace, cx) = open_wrapped(
        cx,
        &host,
        Some(session),
        with_vim(),
        gpui_kit::base::Root::new,
    );
    cx.update(|_, cx| crate::prompt::install(cx));
    (workspace, cx)
}

/// 「閉じる・キャンセル」の問いを直に出し、答えを入れ物に受ける
fn ask_directly(cx: &mut VisualTestContext) -> Rc<RefCell<Option<Role>>> {
    let answer = Rc::new(RefCell::new(None));
    let filled = answer.clone();
    cx.update(|window, cx| {
        let choices = Choices::lose_or_cancel("Close");
        let asked = crate::prompt::ask("Close?", None, &choices, window, cx);
        cx.spawn(async move |_| *filled.borrow_mut() = Some(asked.await))
            .detach();
    });
    render(cx);
    assert!(prompt_shown(cx));
    answer
}

/// `Root` で包んだウインドウでも、Tab・Shift-Tab で問いのボタンのフォーカスが移る。`Root` は Tab・Shift-Tab を、
/// 自分の文脈でフォーカスを送る Action に割り当てていて、問いの道にもその文脈と受け口が入る（窓が先に受ける）
#[gpui_kit::test]
fn tab_moves_the_focus_between_the_buttons_in_a_root_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting_in_root(cx);
    for keys in [&["tab"][..], &["shift-tab"], &["tab", "tab", "tab"], &["h"]] {
        let answer = ask_directly(cx);
        for key in keys {
            press(cx, key);
        }
        assert!(prompt_shown(cx), "{keys:?}");
        press(cx, "enter");
        assert_eq!(*answer.borrow(), Some(Role::Lose), "{keys:?}");
    }
    // 閉じる問いでも同じ（Tab で閉じるのボタンへ移って Enter）
    ask_to_close(cx);
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// `Root` で包んだウインドウでも、取り消しのキーは取り消しで答える（Linux の Ctrl-c は `Root` の写すの割り当てに
/// 当たるが、選んだ字がなければ窓へ来る）
#[gpui_kit::test]
fn cancel_keys_answer_cancel_in_a_root_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting_in_root(cx);
    for key in ["escape", "ctrl-[", "ctrl-c", "ctrl-g", "n", "enter"] {
        let answer = ask_directly(cx);
        press(cx, key);
        assert_eq!(*answer.borrow(), Some(Role::Cancel), "{key}");
    }
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
}
