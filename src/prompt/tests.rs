//! 確かめの問いのテスト: 上流に渡すボタンの役割（言語によらない）と、問いの窓（キー・クリック・フォーカス・重なり）。
//!
//! 窓のテストは、このファイルの中だけで窓を入れる（テストの共通の支度では入れない。ほかのテストは、テストの
//! 土台の答え方 `simulate_prompt_answer` で答える）。ウインドウには、フォーカスを持つだけの空の画面を出す
//! （上流の `Root` で包まないので、`Root` の割り当ては効かない）。タブの並びのウインドウの上に出す問い（後ろの本文・
//! タブへ抜けないこと）と、本物と同じく `Root` で包んだウインドウでのキー（Tab・Shift-Tab など）は
//! `workspace::ui_tests::prompt_tests` にある。

use std::cell::RefCell;
use std::future::Future;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::{
    App, Context, FocusHandle, InteractiveElement as _, IntoElement, Keystroke, Modifiers,
    MouseButton, PromptButton, PromptLevel, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
use zz_core::i18n::UiLanguage;
use zz_core::prompt::{Choices, PromptKey, Role};

use super::view::prompt_key;
use super::{ask, buttons, role_of};
use crate::test_support::{click, keys, press, render};

/// 日本語でも、取り消しのボタンは上流の取り消しのボタンになる（macOS の Escape が効く）。肯定のボタンは、
/// ふつうなら `Ok`、失う側なら `Other`
#[test]
fn buttons_keep_their_roles_in_japanese() {
    assert_eq!(
        buttons(&Choices::lose_or_cancel("Close"), UiLanguage::Ja),
        [
            PromptButton::new("閉じる"),
            PromptButton::cancel("キャンセル")
        ]
    );
    assert_eq!(
        buttons(&Choices::affirm_or_cancel("Open"), UiLanguage::Ja),
        [PromptButton::ok("開く"), PromptButton::cancel("キャンセル")]
    );
    let japanese = buttons(&Choices::lose_or_cancel("Close"), UiLanguage::Ja);
    assert!(japanese[1].is_cancel(), "{japanese:?}");
}

/// 英語のラベルは訳さずに渡す（画面を出さないテストは、ボタンを英語のラベルで押す）
#[test]
fn buttons_keep_english_labels_in_english() {
    let english = buttons(&Choices::affirm_or_cancel("Save Anyway"), UiLanguage::En);
    let labels: Vec<&str> = english
        .iter()
        .map(|button| button.label().as_ref())
        .collect();
    assert_eq!(labels, ["Save Anyway", "Cancel"]);
}

/// 窓は、上流に渡したボタンから同じ役割を読み戻す（どの言語でも）
#[test]
fn the_window_reads_back_the_roles_it_was_given() {
    for language in [UiLanguage::En, UiLanguage::Ja] {
        for choices in [
            Choices::affirm_or_cancel("Open"),
            Choices::lose_or_cancel("Close"),
        ] {
            let read: Vec<Role> = buttons(&choices, language).iter().map(role_of).collect();
            let given: Vec<Role> = choices
                .as_slice()
                .iter()
                .map(|choice| choice.role)
                .collect();
            assert_eq!(read, given, "{language:?}");
        }
    }
}

/// 打鍵を窓のキーに分ける。`Shift` は `Shift-Tab` だけ、`Ctrl` は 1 字だけを見る
#[test]
fn keystrokes_become_prompt_keys() {
    let table = [
        ("enter", PromptKey::Enter),
        ("space", PromptKey::Space),
        ("escape", PromptKey::Escape),
        ("tab", PromptKey::Tab),
        ("shift-tab", PromptKey::BackTab),
        ("left", PromptKey::Left),
        ("right", PromptKey::Right),
        ("y", PromptKey::Char('y')),
        ("n", PromptKey::Char('n')),
        ("h", PromptKey::Char('h')),
        ("ctrl-[", PromptKey::CtrlChar('[')),
        ("ctrl-c", PromptKey::CtrlChar('c')),
        ("ctrl-g", PromptKey::CtrlChar('g')),
        // 大文字・ほかの修飾キーつき・ほかの名前のキーは見ない
        ("shift-y", PromptKey::Other),
        ("shift-enter", PromptKey::Other),
        ("cmd-w", PromptKey::Other),
        ("alt-n", PromptKey::Other),
        ("ctrl-shift-c", PromptKey::Other),
        ("ctrl-tab", PromptKey::Other),
        ("up", PromptKey::Other),
        ("backspace", PromptKey::Other),
    ];
    for (text, key) in table {
        let keystroke = Keystroke::parse(text).expect("a valid keystroke");
        assert_eq!(prompt_key(&keystroke), key, "{text}");
    }
}

/// 窓を入れるファイルは、アプリ（`main.rs`）・場面の再生器（`scene_player.rs`）と、窓のテストだけ。
/// ほかのテストの支度で入れると、そのテストの問いがテストの土台を通らなくなり、答えられずに落ちる
#[test]
fn only_the_app_the_scene_player_and_the_prompt_tests_install_the_window() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    crate::retired_names_tests::rust_files(&src, &mut files);
    let installing: Vec<String> = files
        .iter()
        .filter(|file| {
            std::fs::read_to_string(file)
                .unwrap()
                .contains(concat!("prompt::install", "(cx)"))
        })
        .map(|file| {
            file.strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        installing,
        [
            "main.rs",
            "prompt/tests.rs",
            "scene_player.rs",
            "workspace/ui_tests/prompt_tests.rs",
        ]
    );
}

// ---- 窓 ----

/// 「閉じる・キャンセル」の問いの題
const TITLE: &str = "Close \"memo\"?";

/// フォーカスを持つだけの空の画面（問いの後ろ）
struct Blank {
    focus: FocusHandle,
}

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().track_focus(&self.focus)
    }
}

/// 窓を入れて、空の画面のウインドウを出し、その画面にフォーカスを置く
fn open(cx: &mut TestAppContext) -> (FocusHandle, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::load(cx);
        crate::prompt::install(cx);
    });
    let (blank, cx) = cx.add_window_view(|_, cx| Blank {
        focus: cx.focus_handle(),
    });
    let focus = blank.read_with(cx, |blank, _| blank.focus.clone());
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&focus, cx);
    });
    cx.run_until_parked();
    (focus, cx)
}

/// 答えの入れ物（答えるまで `None`）
type Slot<T> = Rc<RefCell<Option<T>>>;

/// `ask` で問いを出し、答えを入れ物に受ける
fn wait_for<T: 'static, F: Future<Output = T> + 'static>(
    cx: &mut VisualTestContext,
    ask: impl FnOnce(&mut Window, &mut App) -> F,
) -> Slot<T> {
    let slot = Rc::new(RefCell::new(None));
    let filled = slot.clone();
    cx.update(|window, cx| {
        let answer = ask(window, cx);
        cx.spawn(async move |_| {
            *filled.borrow_mut() = Some(answer.await);
        })
        .detach();
    });
    cx.run_until_parked();
    render(cx);
    slot
}

/// 「閉じる・キャンセル」の問いを出す
fn ask_close(cx: &mut VisualTestContext) -> Slot<Role> {
    wait_for(cx, |window, cx| {
        ask(
            TITLE,
            Some("Unsaved changes will be lost."),
            &Choices::lose_or_cancel("Close"),
            window,
            cx,
        )
    })
}

fn prompt_shown(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.has_active_prompt())
}

/// 取り消しのキー（`Escape`・`Ctrl-[`・`Ctrl-c`・`Ctrl-g`・`n`）は、取り消しで答えて窓を閉じる
#[gpui_kit::test]
fn cancel_keys_answer_cancel(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for key in ["escape", "ctrl-[", "ctrl-c", "ctrl-g", "n"] {
        let answer = ask_close(cx);
        assert!(prompt_shown(cx), "{key}");
        press(cx, key);
        assert_eq!(*answer.borrow(), Some(Role::Cancel), "{key}");
        assert!(!prompt_shown(cx), "{key}");
    }
}

/// 最初のフォーカスは取り消しのボタンなので、Enter・Space だけなら取り消し
#[gpui_kit::test]
fn enter_alone_answers_cancel(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for key in ["enter", "space"] {
        let answer = ask_close(cx);
        press(cx, key);
        assert_eq!(*answer.borrow(), Some(Role::Cancel), "{key}");
    }
}

/// 隣へ移ってから Enter で、閉じるのボタン（失う側の肯定）で答える。`y` はすぐに肯定で答える
#[gpui_kit::test]
fn moving_then_enter_answers_with_the_affirming_button(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for key in ["h", "left", "shift-tab", "tab", "right", "l"] {
        let answer = ask_close(cx);
        press(cx, key);
        assert_eq!(*answer.borrow(), None, "{key}");
        press(cx, "enter");
        assert_eq!(*answer.borrow(), Some(Role::Lose), "{key}");
    }
    let answer = ask_close(cx);
    press(cx, "y");
    assert_eq!(*answer.borrow(), Some(Role::Lose));
}

/// フォーカスは端で回る（2 つなら、2 回で元のボタン）
#[gpui_kit::test]
fn tab_wraps_around(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let answer = ask_close(cx);
    press(cx, "tab");
    press(cx, "tab");
    press(cx, "space");
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
}

/// 表にないキー（Vim のキー・大文字・アプリのショートカット）では答えず、窓も閉じない
#[gpui_kit::test]
fn other_keys_leave_the_prompt_open(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let answer = ask_close(cx);
    keys(cx, "ddx:");
    for key in ["shift-y", "shift-n", "cmd-w", "ctrl-w", "up", "backspace"] {
        press(cx, key);
    }
    assert_eq!(*answer.borrow(), None);
    assert!(prompt_shown(cx));
    press(cx, "escape");
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
}

/// ボタンを押して答える。外（覆い）を押しても閉じない
#[gpui_kit::test]
fn clicking_a_button_answers_and_clicking_outside_does_not(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let answer = ask_close(cx);
    let corner = point(px(4.), px(4.));
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*answer.borrow(), None);
    assert!(prompt_shown(cx));
    click(cx, "button-0");
    assert_eq!(*answer.borrow(), Some(Role::Lose));
    let answer = ask_close(cx);
    click(cx, "button-1");
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
}

/// 日本語のボタン（訳したラベル）でも、最初のフォーカスは取り消しのボタンで、Escape は取り消し
#[gpui_kit::test]
fn japanese_buttons_answer_the_same_way(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let japanese = buttons(&Choices::lose_or_cancel("Close"), UiLanguage::Ja);
    for (key, index) in [("escape", 1), ("enter", 1), ("y", 0), ("n", 1)] {
        let answer = wait_for(cx, |window, cx| {
            window.prompt(
                PromptLevel::Warning,
                "「メモ」を閉じますか？",
                None,
                &japanese,
                cx,
            )
        });
        press(cx, key);
        assert_eq!(*answer.borrow(), Some(Ok(index)), "{key}");
    }
}

/// 問いの間に頼まれた次の問いは出さずに取り消しと答え、先の問いは残る
#[gpui_kit::test]
fn a_second_prompt_is_cancelled_and_the_first_stays(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let first = ask_close(cx);
    let second = ask_close(cx);
    assert_eq!(*second.borrow(), Some(Role::Cancel));
    assert_eq!(*first.borrow(), None);
    assert!(prompt_shown(cx));
    press(cx, "h");
    press(cx, "enter");
    assert_eq!(*first.borrow(), Some(Role::Lose));
}

/// 問いの間にほかの所がフォーカスを取っても、窓が取り返す。答えたら、問いの前のフォーカスに戻る
#[gpui_kit::test]
fn the_prompt_keeps_the_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (behind, cx) = open(cx);
    let answer = ask_close(cx);
    assert!(!cx.update(|window, _| behind.is_focused(window)));
    // 裏の仕事の終わりなどで、後ろの画面がフォーカスを取った
    cx.update(|window, cx| window.focus(&behind, cx));
    render(cx);
    assert!(!cx.update(|window, _| behind.is_focused(window)));
    press(cx, "escape");
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
    assert!(cx.update(|window, _| behind.is_focused(window)));
}

/// 覆いの上の端（タイトルバーの所）を押して動かすと、ウインドウを動かす（覆いがタイトルバーを覆っていても、問いの
/// 間にウインドウを動かせる）。テストの土台の `start_window_move` は `unimplemented!()` なので、動かそうとしたことが
/// この panic で分かる
#[gpui_kit::test]
#[should_panic(expected = "not implemented")]
fn dragging_the_top_of_the_overlay_moves_the_window(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let _answer = ask_close(cx);
    let at = point(px(200.), px(10.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(px(201.), px(10.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
}

/// 覆いの上の端を押して離すだけなら、ウインドウを動かさず、問いにも答えない
#[gpui_kit::test]
fn clicking_the_top_of_the_overlay_neither_moves_the_window_nor_answers(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let answer = ask_close(cx);
    let at = point(px(200.), px(10.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*answer.borrow(), None);
    assert!(prompt_shown(cx));
    press(cx, "escape");
    assert_eq!(*answer.borrow(), Some(Role::Cancel));
}
