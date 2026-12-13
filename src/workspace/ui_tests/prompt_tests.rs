//! ウインドウ（タブの並び）の上に出す確かめの問い（zz のコンポーネントの窓）。問いの間は、後ろの本文（Vim）・タブ・パレット・
//! Shift 2 回にキーもクリックも届かず、答えたら本文にフォーカスが戻ることを確かめる。本物のアプリと同じく上流の
//! `Root` で包んだウインドウでも、Tab・Shift-Tab と取り消しのキーが窓に届くことを確かめる（`Root` の割り当ては、
//! 包まないウインドウでは効かないので、包まないテストだけではすり抜ける）。ポップアップのメニューで選んだ直後の問いと、
//! メニューが開いたままの問いでも、キーが窓に届くことを確かめる（問いのキーの道は、メニューが開いていると
//! メニューの下になる）。
//!
//! このファイルのテストだけが窓を入れる（ほかのテストは、テストの土台の答え方 `simulate_prompt_answer` で答える）。
//! 窓そのもののキーの表・クリック・重なりは `prompt::tests` にある。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    Entity, KeyBinding, Modifiers, ScrollDelta, TestAppContext, VisualTestContext,
    test::TestWindowExt as _,
};
use zz_core::app::tabs::TabId;
use zz_core::encoding::TextEncoding;
use zz_core::prompt::{Choices, Role};
use zz_core::vim::ModeKind;

use super::sensitive_tests::{choose, sample_secret};
use super::{
    act, input, open_path, open_with, open_wrapped, palette_open, press, tab_ids, untitled,
    with_vim, without_vim,
};
use crate::actions::{CloseTab, NewTab, OpenFind, ToggleCommandPalette};
use crate::document_view::DocumentView;
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::test_support::{click, keys, primary, render};
use crate::workspace::Workspace;

/// 窓を入れて、Vim を ON にし、空の無題のタブ（1）と中身が `memo` の無題のタブ（2。選んでいる）で始める
fn open_prompting(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![untitled(1, ""), untitled(2, "memo")],
        selected: Some(TabId::new(2)),
        save_temporaries: Vec::new(),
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

/// 窓を入れて、中身が `first` の無題のタブ（1）と `memo` の無題のタブ（2。選んでいる）で始め、2 を閉じる問いを
/// 出す。外界には、とても長い行のある `/w/huge.txt` を置く
fn ask_to_close_with_a_huge_file<'a>(
    cx: &'a mut TestAppContext,
    first: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let huge = format!("{}\n", "x".repeat(zz_core::layout::HUGE_LINE_BYTES + 10));
    let host = Arc::new(MemoryHost::default().with_file("/w/huge.txt", &huge));
    let session = Session {
        tabs: vec![untitled(1, first), untitled(2, "memo")],
        selected: Some(TabId::new(2)),
        save_temporaries: Vec::new(),
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    ask_to_close(cx);
    (workspace, cx)
}

/// 閉じる問いを出している間に、とても長い行のあるファイルを開こうとしたら（端末の `zz` など）、開く前の問いは
/// 閉じる問いに答えたあとで出す（先の問いの間は出せないので、待たせる。取り消しとして黙って開かないのではない）
#[gpui_kit::test]
fn a_huge_line_file_opened_during_a_prompt_is_asked_about_afterwards(cx: &mut TestAppContext) {
    let (workspace, cx) = ask_to_close_with_a_huge_file(cx, "");
    open_path(&workspace, cx, "/w/huge.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    // 閉じる問いを取り消すと、開く前の問いが出る
    press(cx, "escape");
    render(cx);
    assert!(prompt_shown(cx), "開く前に尋ねる");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    // 開くを選べば開く（フォーカスは取り消しにあるので、隣へ移る）
    press(cx, "h");
    press(cx, "enter");
    assert!(!prompt_shown(cx));
    // 読み終えるまで出した読み込み中のタブ（3）は、尋ねる前に閉じた
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
}

/// 閉じる問いでタブを閉じたあとに出た、開く前の問いを取り消すと、フォーカスは残ったタブの本文にある（閉じた
/// タブに戻らない）
#[gpui_kit::test]
fn keys_reach_the_remaining_tab_after_both_prompts(cx: &mut TestAppContext) {
    let (workspace, cx) = ask_to_close_with_a_huge_file(cx, "one");
    open_path(&workspace, cx, "/w/huge.txt");
    // 閉じる
    press(cx, "h");
    press(cx, "enter");
    render(cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(prompt_shown(cx), "開く前に尋ねる");
    press(cx, "escape");
    render(cx);
    assert!(!prompt_shown(cx));
    assert_eq!(tab_ids(&workspace, cx), [1]);
    keys(cx, "x");
    let view = document(&workspace, cx);
    assert_eq!(body(&view, cx).0, "ne");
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

/// 問いを出した直後（描き直す前）の 1 打鍵も、後ろの本文（Vim）に届かない。窓はキーを、作られたときから横取りする
#[gpui_kit::test]
fn the_first_key_right_after_the_prompt_does_not_reach_the_body(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting(cx);
    let view = document(&workspace, cx);
    let before = body(&view, cx);
    act(cx, CloseTab);
    assert!(prompt_shown(cx), "閉じる前に尋ねる");
    dispatch_now(cx, "x");
    cx.run_until_parked();
    assert_eq!(body(&view, cx), before, "x は本文の字を消さない");
    assert!(prompt_shown(cx), "x では答えない");
    dispatch_now(cx, "n");
    cx.run_until_parked();
    assert!(!prompt_shown(cx), "n は取り消し");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(body(&view, cx), before);
}

/// 問いの間のホイールは、後ろの本文に届かない（本文はスクロールしない）
#[gpui_kit::test]
fn the_wheel_does_not_scroll_the_body_behind_a_prompt(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let long = "line\n".repeat(200);
    let session = Session {
        tabs: vec![untitled(1, ""), untitled(2, &long)],
        selected: Some(TabId::new(2)),
        save_temporaries: Vec::new(),
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    let view = document(&workspace, cx);
    let scroll = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| -> f64 {
        view.read_with(cx, |view, cx| view.editor().read(cx).scroll_y_f64())
    };
    let wheel = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.scroll(
                "input-state",
                ScrollDelta::Lines(gpui_kit::point(0., -20.)),
                cx,
            );
        });
        render(cx);
    };
    // 問いの前は、ホイールで本文が動く
    wheel(cx);
    let scrolled = scroll(&view, cx);
    assert!(scrolled < 0., "問いの前はスクロールする: {scrolled}");
    ask_to_close(cx);
    wheel(cx);
    assert!(
        (scroll(&view, cx) - scrolled).abs() < f64::EPSILON,
        "問いの間はスクロールしない"
    );
    press(cx, "escape");
    assert!(!prompt_shown(cx));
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

/// 問いが出ている間の終了（メニューバーの「終了」。キーの `Cmd-Q` は窓が受ける）は、Workspace を通らずにアプリ全体の
/// 受け口に来る（問いの窓は別の根）。そこでも、失うものが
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

/// 問いが出ている間に終了しようとしても、出ている問い（閉じる問い）はそのまま残り、答えるとその問いの答えになる
/// （終了の問いに置き換わらない。置き換わると、先の閉じる問いは答えなしに取り消しになり、`y` で終了してしまう）
#[gpui_kit::test]
fn quitting_while_a_prompt_is_shown_keeps_the_prompt_that_was_shown(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/data.txt", "one\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    input(cx, "y");
    let tabs = tab_ids(&workspace, cx);
    ask_to_close(cx);
    assert!(!cx.cx.update(Workspace::may_quit));
    render(cx);
    assert!(prompt_shown(cx));
    // 出ている問いは閉じる問い: `y` で、選んでいる機微なタブだけを閉じる（終了しない）
    press(cx, "y");
    assert!(!prompt_shown(cx));
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(tab_ids(&workspace, cx), tabs[..tabs.len() - 1]);
    // 失うものがなくなったので、終了は尋ねない
    assert!(cx.cx.update(Workspace::may_quit));
}

/// 本物のアプリと同じく `Root` で包み、窓を入れたウインドウ。空の無題のタブ（1）と中身が `memo` の無題のタブ
/// （2。選んでいる）で始める
fn open_prompting_in_root(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![untitled(1, ""), untitled(2, "memo")],
        selected: Some(TabId::new(2)),
        save_temporaries: Vec::new(),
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
/// 自分の文脈でフォーカスを送る Action に割り当てていて、問いの道にもその文脈と受け口が入る（窓はキーを、割り当てを
/// 見る前に横取りする）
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

/// `Root` で包んだウインドウでも、取り消しのキーは取り消しで答える（Linux の Ctrl-c も、`Root` の写すの割り当てより
/// 先に窓が受ける）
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

/// `Root` で包み、窓を入れたウインドウで、ファイル（`abc`）を開いて `x` で保存していない変更を作る
fn open_edited_file_in_root(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (workspace, cx) = open_wrapped(cx, &host, None, with_vim(), gpui_kit::base::Root::new);
    cx.update(|_, cx| crate::prompt::install(cx));
    open_path(&workspace, cx, "/w/a.txt");
    keys(cx, "x");
    (workspace, cx)
}

/// ステータスバーの文字コードのメニューを開き、`Shift_JIS` で開き直す項目を押す（見出し・保存する文字コード・区切り・
/// 見出しのあと）。押したあとは、押した直後の 1 回の描き直しだけで、タスクも描き直しも進めない
fn choose_reopen_with_shift_jis(cx: &mut VisualTestContext) {
    let item = TextEncoding::ALL.len()
        + 3
        + TextEncoding::ALL
            .iter()
            .position(|encoding| *encoding == TextEncoding::ShiftJis)
            .expect("Shift_JIS is in the menu");
    cx.update(|window, cx| window.click("encoding", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(item, cx));
}

/// 選んでいるタブの本文と、保存していない変更があるか（開き直すと、ファイルの中身で変更なしになる）
fn text_and_unsaved(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, bool) {
    let view = document(workspace, cx);
    view.read_with(cx, |view, cx| {
        (view.text(cx).to_string(), view.has_unsaved_changes())
    })
}

/// キーを 1 つ、描き直しを挟まずに送る（GPUI は、描き直しが要るときだけ、キーを配る前に描く）
fn dispatch_now(cx: &mut VisualTestContext, key: &str) {
    cx.update(|window, cx| {
        let keystroke = gpui_kit::Keystroke::parse_with_os(key, cx.platform_info().os)
            .map_err(|error| error.to_string())
            .expect("a valid keystroke");
        window.dispatch_keystroke(keystroke, cx);
    });
}

/// ポップアップのメニューで選んだ直後に出た問い（ステータスバーの文字コードのメニューの「Reopen with …」）も、
/// キーは問いに届く。問いのキーの道は、問いを出した直後の描き直しから `Root` の下で、メニューや本文の文脈は入らない
#[gpui_kit::test]
fn a_prompt_right_after_a_popup_menu_takes_the_keys(cx: &mut TestAppContext) {
    // Escape は問いを取り消し、開き直さない
    let (workspace, cx) = open_edited_file_in_root(cx);
    let tabs = tab_ids(&workspace, cx);
    choose_reopen_with_shift_jis(cx);
    assert!(prompt_shown(cx), "開き直す前に尋ねる");
    // 押した直後の描き直しで、メニューはもう描かれていない（メニューは項目を押した処理の中で閉じ、問いもその中で
    // 出る）。だから問いの道は Root の下だけで、メニューの文脈も本文の文脈も入らない
    let menu = cx.update(|window, _| window.try_find("popup-menu").is_some());
    assert!(!menu, "押した直後の描き直しで、メニューは消えている");
    let stack = cx.update(|window, _| format!("{:?}", window.context_stack()));
    assert_eq!(
        stack, "[Root]",
        "問いを出した直後の描き直しで、問いの道は Root の下"
    );
    dispatch_now(cx, "escape");
    cx.run_until_parked();
    assert!(!prompt_shown(cx));
    assert_eq!(
        text_and_unsaved(&workspace, cx),
        ("bc\n".to_string(), true),
        "開き直さない"
    );

    // Cmd-W（Linux は Ctrl-W）は後ろのタブに届かず、問いも答えない
    choose_reopen_with_shift_jis(cx);
    assert!(prompt_shown(cx));
    dispatch_now(cx, &primary("w"));
    cx.run_until_parked();
    assert!(prompt_shown(cx), "表にないキーでは答えない");
    assert_eq!(tab_ids(&workspace, cx), tabs, "タブは閉じない");
    press(cx, "escape");
    assert!(!prompt_shown(cx));

    // Tab で輪が Reopen に移り、Enter で開き直す
    choose_reopen_with_shift_jis(cx);
    assert!(prompt_shown(cx));
    dispatch_now(cx, "tab");
    cx.run_until_parked();
    assert!(prompt_shown(cx));
    press(cx, "enter");
    assert!(!prompt_shown(cx));
    assert_eq!(
        text_and_unsaved(&workspace, cx),
        ("abc\n".to_string(), false),
        "開き直した"
    );
}

/// ステータスバーのメニューが開いている
fn menu_shown(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find("popup-menu").is_some())
}

/// メニューを開いたまま `Cmd-W`（Linux は `Ctrl-W`）を押すと、メニューが開いたまま閉じる問いが出る。そのとき問いの
/// キーの道はメニューの下（GPUI は問いを、最後に描いた浮く要素の親の下に置く）で、道にはメニューの文脈と、
/// 後ろのウインドウの受け口が入る。それでもキーは全部問いに届き、後ろにもメニューにも届かない
#[gpui_kit::test]
fn keys_go_to_a_prompt_shown_while_a_popup_menu_is_open(cx: &mut TestAppContext) {
    let (workspace, cx) = open_edited_file_in_root(cx);
    let tabs = tab_ids(&workspace, cx);
    cx.update(|window, cx| window.click("encoding", cx));
    cx.run_until_parked();
    dispatch_now(cx, &primary("w"));
    cx.run_until_parked();
    assert!(prompt_shown(cx), "閉じる前に尋ねる");
    assert!(menu_shown(cx), "メニューは開いたまま");
    let stack = cx.update(|window, _| format!("{:?}", window.context_stack()));
    assert_eq!(stack, "[Root, Popover]", "問いの道はメニューの下");

    // 文脈なしの割り当て（新しいタブ）は、後ろのウインドウに届かない
    dispatch_now(cx, &primary("t"));
    cx.run_until_parked();
    assert!(prompt_shown(cx), "表にないキーでは答えない");
    assert_eq!(tab_ids(&workspace, cx), tabs, "タブは増えない");

    // Escape はメニューでなく問いを取り消す。答えると、フォーカスはメニューに戻る
    dispatch_now(cx, "escape");
    cx.run_until_parked();
    assert!(!prompt_shown(cx), "問いを取り消す");
    assert!(menu_shown(cx), "メニューは残る");
    assert_eq!(tab_ids(&workspace, cx), tabs);
    press(cx, "escape");
    assert!(!menu_shown(cx), "2 つ目の Escape でメニューを閉じる");

    // Enter・Space も問いに届く（メニューの文脈の割り当ては当たらない）。Tab で輪を「閉じる」に移して答える
    cx.update(|window, cx| window.click("encoding", cx));
    cx.run_until_parked();
    dispatch_now(cx, &primary("w"));
    cx.run_until_parked();
    assert!(prompt_shown(cx));
    dispatch_now(cx, "tab");
    dispatch_now(cx, "space");
    cx.run_until_parked();
    assert!(!prompt_shown(cx), "Space で答える");
    assert_eq!(
        tab_ids(&workspace, cx).len(),
        tabs.len() - 1,
        "失う側で閉じた"
    );
}

/// 答えたすぐあと（描き直す前）のキーは、もう問いのものでなく、ふつうに届く
#[gpui_kit::test]
fn keys_right_after_answering_reach_the_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open_prompting_in_root(cx);
    let tabs = tab_ids(&workspace, cx);
    let answer = ask_directly(cx);
    dispatch_now(cx, "escape");
    dispatch_now(cx, &primary("t"));
    cx.run_until_parked();
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
    assert_eq!(
        tab_ids(&workspace, cx).len(),
        tabs.len() + 1,
        "新しいタブを開く"
    );
}

/// 遅いファイルととても長い行のファイルを一緒に開き、長い行のファイルを尋ねている間に遅いファイルを読み終えて
/// 画面を作り直しても、問いを取り消したあとのキーは遅いファイルのタブに届く（問いの前のフォーカスは、もうない
/// 読み込み中の画面にある）
#[gpui_kit::test]
fn keys_reach_a_file_read_while_asking_about_another(cx: &mut TestAppContext) {
    let huge = format!("{}\n", "x".repeat(zz_core::layout::HUGE_LINE_BYTES + 10));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/slow.txt", "slow\n")
            .with_file("/w/huge.txt", &huge),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    host.hold_lane("/w/slow.txt");
    host.hold_lane("/w/huge.txt");
    open_path(&workspace, cx, "/w/slow.txt");
    open_path(&workspace, cx, "/w/huge.txt");
    // 長い行のファイルから先に読み終える
    host.release_lane("/w/huge.txt");
    cx.run_until_parked();
    render(cx);
    assert!(prompt_shown(cx), "開く前に尋ねる");
    host.release_lane("/w/slow.txt");
    cx.run_until_parked();
    render(cx);
    press(cx, "escape");
    render(cx);
    assert!(!prompt_shown(cx));
    keys(cx, "x");
    let view = document(&workspace, cx);
    assert_eq!(body(&view, cx).0, "low\n");
}

/// 読み込み中のタブ（`/w/a.txt`。中身は `one alpha`）で `prepare` をし、問いを直に出している間に読み終えて、問いを
/// 取り消す。読み終えても、タブの画面は読み込み中に出した画面のまま（作り直さない）
fn read_while_asking(
    cx: &mut TestAppContext,
    prepare: impl FnOnce(&mut VisualTestContext),
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one alpha\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    let loading = document(&workspace, cx);
    prepare(cx);
    let answer = ask_directly(cx);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    render(cx);
    assert!(prompt_shown(cx), "読み終えても尋ねたまま");
    let view = document(&workspace, cx);
    assert_eq!(view.entity_id(), loading.entity_id(), "画面を作り直さない");
    assert_eq!(body(&view, cx).0, "one alpha\n");
    press(cx, "escape");
    render(cx);
    assert!(!prompt_shown(cx));
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
    (view, cx)
}

/// 問いを出している間に読み終えても、答えたあとは、検索欄にフォーカスがあれば検索欄に打てる
#[gpui_kit::test]
fn keys_reach_the_find_field_after_a_prompt_answered_while_reading(cx: &mut TestAppContext) {
    let (view, cx) = read_while_asking(cx, |cx| {
        act(cx, OpenFind);
        keys(cx, "al");
    });
    keys(cx, "pha");
    let fields = cx.update(|window, cx| view.read(cx).find_fields(window, cx));
    assert_eq!(
        fields,
        (Some("pattern"), "alpha".to_string(), String::new())
    );
    assert_eq!(body(&view, cx).0, "one alpha\n");
}

/// 問いを出している間に読み終えても、答えたあとは、本文にフォーカスがあれば本文に打てる
#[gpui_kit::test]
fn keys_reach_the_body_after_a_prompt_answered_while_reading(cx: &mut TestAppContext) {
    let (view, cx) = read_while_asking(cx, |_| {});
    keys(cx, "x");
    assert_eq!(body(&view, cx).0, "ne alpha\n");
}

/// 作り話の固定長のレコードの定義（幅 6）。言語の一覧には入れず、開いたタブにだけ渡す
const RECORDS: &str = "name = \"Sample Records\"\nextensions = [\"smp\"]\n\n[records]\nwidth = 6\n\
                       encoding = \"UTF-8\"\n\n[[records.kind]]\nname = \"Detail\"\n\
                       when = [{ at = 1, len = 2, is = [\"02\"] }]\n\
                       fields = [{ name = \"Kind\", at = 1, len = 2 }]\n";

/// 窓を入れて、固定長のレコードのファイル `/w/a.smp`（どの行も 6 桁）を開き、2 行目を 1 桁短くする
fn open_unmatched_records(
    cx: &mut TestAppContext,
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    use zz_core::app::document::DocumentEvent;
    use zz_core::syntax::{LanguageDefinition, Languages};

    let mut languages = Languages::builtin();
    languages.add(LanguageDefinition::parse(RECORDS).unwrap());
    let language = languages.by_name("Sample Records").unwrap();
    let host = Arc::new(MemoryHost::default().with_file("/w/a.smp", "02AB12\n02CD34\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    cx.update(|_, cx| crate::prompt::install(cx));
    open_path(&workspace, cx, "/w/a.smp");
    let view = document(&workspace, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, "jx");
    assert_eq!(body(&view, cx).0, "02AB12\n2CD34\n");
    (view, cx)
}

/// `:` のパレットから `command` を実行して固定長のレコードの形の問いを出し、Escape で取り消したあとは、本文に
/// フォーカスが戻り、Vim のキーが効く（パレットの入力欄は閉じてもうないので、問いはその前に本文へフォーカスを移して
/// から出す）
fn keys_reach_the_body_after_cancelling_the_records_prompt(cx: &mut TestAppContext, command: &str) {
    let (view, cx) = open_unmatched_records(cx);
    keys(cx, &format!(":{command}<enter>"));
    render(cx);
    assert!(prompt_shown(cx), "形に合わないまま書く前に尋ねる");
    press(cx, "escape");
    render(cx);
    assert!(!prompt_shown(cx));
    keys(cx, "x");
    assert_eq!(body(&view, cx).0, "02AB12\nCD34\n");
}

/// 固定長のレコードの形の問いを出す `:` のコマンドごとに、取り消したあとに本文へキーが届くことを確かめる
macro_rules! records_prompt_entries {
    ($($name:ident: $command:literal;)*) => {$(
        #[gpui_kit::test]
        fn $name(cx: &mut TestAppContext) {
            keys_reach_the_body_after_cancelling_the_records_prompt(cx, $command);
        }
    )*};
}

records_prompt_entries! {
    keys_reach_the_body_after_cancelling_the_records_prompt_of_write: "w";
    keys_reach_the_body_after_cancelling_the_records_prompt_of_write_quit: "wq";
    keys_reach_the_body_after_cancelling_the_records_prompt_of_exit: "x";
    keys_reach_the_body_after_cancelling_the_records_prompt_of_save_as: "sav /w/b.smp";
}

/// `:w` の固定長のレコードの形の問いで「保存する」を選んで書いたあとも、本文にキーが届く
#[gpui_kit::test]
fn keys_reach_the_body_after_saving_from_the_records_prompt(cx: &mut TestAppContext) {
    let (view, cx) = open_unmatched_records(cx);
    keys(cx, ":w<enter>");
    render(cx);
    assert!(prompt_shown(cx), "形に合わないまま書く前に尋ねる");
    // フォーカスは取り消しにあるので、隣の「保存する」へ移って Enter
    press(cx, "h");
    press(cx, "enter");
    render(cx);
    assert!(!prompt_shown(cx));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, "x");
    assert_eq!(body(&view, cx).0, "02AB12\nCD34\n");
}
