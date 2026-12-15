//! 元に戻す・やり直す（`edit_history`）: テキストを変える道のどれから編集しても、zz の履歴で 1 段ずつ戻り、やり直せる。
//!
//! 道ごとに編集してから、元に戻すを 1 回ずつ走らせたテキストの列が期待どおりで、戻すものがなくなったら変わらず、
//! やり直すで逆の順にたどれることを確かめる（[`undoes_in_steps`]）。あわせて、知らせの範囲が写しと合わずに記録し直した
//! ことがない（記録し損ねた編集がない）ことも見る。
//!
//! 段の区切りは Neovim に合わせる（Vim のキーで動かすときの期待値は `nvim --clean --headless` で確かめたもの）。
//! Vim を使わないときは、Core の打鍵の自動結合の規則で区切る。後半は、元に戻す・やり直すの入口（キー・メニュー・
//! ほかの入力欄）と、同じ更新の中の編集と元に戻す（`:norm`・マクロの中の `u`）。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::input::{Cut, Paste, Redo, Undo};
use gpui_kit::component::input::InputEditsEvent;
use gpui_kit::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use zz_core::app::document::Verdict;
use zz_core::text::RopeText;

use super::super::DocumentView;
use super::super::editor::TextChange;
use super::{TABLE, message, open, selected, table, text, text_cursor, without_vim};
use crate::actions::SelectNextOccurrence;
use crate::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use crate::table_pane::TablePane;
use crate::test_support::{act, click, clipboard_key, keys, press, primary, set_clipboard};

/// 履歴がテキストと合わず、捨てたときの知らせ
const HISTORY_CLEARED: &str =
    "The undo history did not match the text, so it was cleared (nothing was undone)";

/// 知らせの範囲が写しと合わず、差分で記録し直した回数（記録し損ねた編集があれば 1 以上）
fn resynced(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, _| view.history.resynced())
}

/// 今のテキストが `trail[0]` で、`undo` を 1 回ずつ走らせると `trail` の順にたどり、戻すものがなくなったら変わらない。
/// そこから `redo` を 1 回ずつ走らせると逆の順にたどり、やり直すものがなくなったら変わらない。
/// 編集と、元に戻す・やり直すで、記録し損ねた編集がない
fn undoes_in_steps(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    trail: &[&str],
    undo: impl Fn(&mut VisualTestContext),
    redo: impl Fn(&mut VisualTestContext),
) {
    assert_eq!(resynced(view, cx), 0, "記録し損ねた編集がある");
    assert_eq!(text(view, cx), trail[0], "編集したテキスト");
    for (step, expected) in trail.iter().enumerate().skip(1) {
        undo(cx);
        assert_eq!(text(view, cx), *expected, "{step} 回目の元に戻す");
    }
    undo(cx);
    assert_eq!(text(view, cx), trail[trail.len() - 1], "戻すものはもうない");
    for (step, expected) in trail.iter().rev().enumerate().skip(1) {
        redo(cx);
        assert_eq!(text(view, cx), *expected, "{step} 回目のやり直し");
    }
    redo(cx);
    assert_eq!(text(view, cx), trail[0], "やり直すものはもうない");
    assert_eq!(resynced(view, cx), 0, "元に戻す・やり直すで記録し損ねた");
}

/// Vim の `u`
fn vim_undo(cx: &mut VisualTestContext) {
    keys(cx, "u");
}

/// Vim の `Ctrl-R`
fn vim_redo(cx: &mut VisualTestContext) {
    keys(cx, "<c-r>");
}

/// アプリのショートカットの元に戻す（macOS は Cmd-Z、Linux は Ctrl-Z）
fn shortcut_undo(cx: &mut VisualTestContext) {
    press(cx, &primary("z"));
}

/// アプリのショートカットのやり直す（macOS は Cmd-Shift-Z、Linux は Ctrl-Shift-Z）
fn shortcut_redo(cx: &mut VisualTestContext) {
    press(cx, &primary("shift-z"));
}

/// 日本語入力で `marked` を変換中にする
pub(super) fn mark(view: &Entity<DocumentView>, cx: &mut VisualTestContext, marked: &str) {
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, marked, None, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 変換中の文字を `committed` に確定する
pub(super) fn commit(view: &Entity<DocumentView>, cx: &mut VisualTestContext, committed: &str) {
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, committed, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 日本語入力で `marked` を変換中にしてから、`committed` に確定する
fn compose(view: &Entity<DocumentView>, cx: &mut VisualTestContext, marked: &str, committed: &str) {
    mark(view, cx, marked);
    commit(view, cx, committed);
}

// MARK: Vim の操作

#[gpui_kit::test]
fn vim_delete_word(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar baz\n", |_| {});
    keys(cx, "dwwdw");
    let trail = ["bar \n", "bar baz\n", "foo bar baz\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

#[gpui_kit::test]
fn vim_put(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo\nbar\n", |_| {});
    keys(cx, "yyjpP");
    let trail = ["foo\nbar\nfoo\nfoo\n", "foo\nbar\nfoo\n", "foo\nbar\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

#[gpui_kit::test]
fn vim_substitute(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a a\nb a\n", |_| {});
    keys(cx, ":%s/a/xy/g<enter>");
    let trail = ["xy xy\nb xy\n", "a a\nb a\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// 日本語と絵文字のテキストで、文字の途中で切らない
#[gpui_kit::test]
fn vim_edits_on_multibyte_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "日本語😀 テキスト\n絵文字\n", |_| {});
    keys(cx, "xlrあdwjx");
    let trail = [
        "本😀 テキスト\n絵字\n",
        "本😀 テキスト\n絵文字\n",
        "本あ😀 テキスト\n絵文字\n",
        "本語😀 テキスト\n絵文字\n",
        "日本語😀 テキスト\n絵文字\n",
    ];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// `U` は 1 段の変更で、`u` で `U` の前に戻る（Neovim と同じ）
#[gpui_kit::test]
fn undo_line_is_a_change_of_its_own(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "xxU");
    let trail = ["abc\n", "c\n", "bc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

// MARK: Insert モード

/// Insert モードに入ってから抜けるまでが 1 段（打った文字はエディタコンポーネントが直に入れる）
#[gpui_kit::test]
fn insert_mode_typing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ixyz<esc>Ade<esc>");
    let trail = ["xyzabcde\n", "xyzabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// 空白を挟んで打っても、入ってから抜けるまでは 1 段（Neovim と同じ）
#[gpui_kit::test]
fn insert_session_is_one_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ifoo bar<esc>");
    undoes_in_steps(&view, cx, &["foo barabc\n", "abc\n"], vim_undo, vim_redo);
}

/// 抜けてから入り直して打った文字は、別の段
#[gpui_kit::test]
fn typing_after_leaving_and_coming_back_is_another_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ixy<esc>az<esc>");
    let trail = ["xyzabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// Insert モードの中で矢印キーでカーソルを動かしたら、動く前と後に打った文字は別の段（Neovim と同じ）。
/// `.` は動いたあとに打った文字だけを `i` で繰り返す
#[gpui_kit::test]
fn moving_in_insert_mode_starts_a_new_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ixy<left>z<esc>");
    let trail = ["xzyabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
    keys(cx, "$.");
    assert_eq!(text(&view, cx), "xzyabzc\n");
    // 置換モードも段を切る（Neovim と同じ）
    let (view, cx) = open(cx, "a.txt", "abcdef\n", |_| {});
    keys(cx, "Rxy<left>z<esc>");
    undoes_in_steps(
        &view,
        cx,
        &["xzcdef\n", "xycdef\n", "abcdef\n"],
        vim_undo,
        vim_redo,
    );
}

/// Insert モードの中でマウスでカーソルを動かしても、矢印と同じく段と `.` の記録を切る
#[gpui_kit::test]
fn clicking_in_insert_mode_starts_a_new_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "Axy");
    let bounds = view.read_with(cx, |view, cx| view.editor.read(cx).input_bounds());
    let start = gpui_kit::point(
        bounds.left() + gpui_kit::px(1.),
        bounds.top() + gpui_kit::px(4.),
    );
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(start, gpui_kit::MouseButton::Left, none);
    cx.simulate_mouse_up(start, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    keys(cx, "z<esc>");
    let trail = ["zabcxy\n", "abcxy\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
    keys(cx, "$.");
    assert_eq!(text(&view, cx), "zabcxzy\n");
}

/// Vim が動かしたカーソル（`A` で行末へ）は、動いたことにしない（`.` は `A` から繰り返す）
#[gpui_kit::test]
fn a_cursor_placed_by_vim_does_not_cut_the_repeat(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\nd\n", |_| {});
    keys(cx, "Axy<esc>j.");
    assert_eq!(text(&view, cx), "abcxy\ndxy\n");
    undoes_in_steps(
        &view,
        cx,
        &["abcxy\ndxy\n", "abcxy\nd\n", "abc\nd\n"],
        vim_undo,
        vim_redo,
    );
}

/// `cw` の消す編集と、そのあと打った文字は 1 段
#[gpui_kit::test]
fn change_word_is_one_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "cwxy<esc>");
    undoes_in_steps(&view, cx, &["xy def\n", "abc def\n"], vim_undo, vim_redo);
}

/// Insert モードの `Ctrl-O u` は、それまでに打った文字を戻し（カーソルは `A` を打つ前の所へ）、そのあと打った
/// 文字は新しい段（Neovim と同じ）
#[gpui_kit::test]
fn undo_with_ctrl_o_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "Ax<c-o>u");
    assert_eq!(text(&view, cx), "abc\n");
    keys(cx, "y<esc>");
    undoes_in_steps(&view, cx, &["yabc\n", "abc\n"], vim_undo, vim_redo);
}

/// Insert・置換モードで打った `Ctrl-W` `Ctrl-U` は、消す分から新しい段（Neovim の既定の割り当ての `<C-G>u<C-W>`）。
/// Insert モードの `Ctrl-O` のコマンドの編集は、前に打った文字とも後に打った文字とも別の段（Neovim と同じ）
#[gpui_kit::test]
fn erasing_words_and_ctrl_o_commands_cut_the_typing_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "Axy<c-w>z<esc>");
    let trail = ["abc defz\n", "abc defxy\n", "abc def\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
    let (view, cx) = open(cx, "a.txt", "abcdef\n", |_| {});
    keys(cx, "Rxy<c-w>z<esc>");
    let trail = ["zbcdef\n", "xycdef\n", "abcdef\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ix<c-o>xy<esc>");
    let trail = ["xybc\n", "xbc\n", "xabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// Enter で入る改行と字下げ（Vim が頼む改行）と、その後に打った文字
#[gpui_kit::test]
fn enter_with_auto_indent(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "A<enter>x<esc>");
    undoes_in_steps(
        &view,
        cx,
        &["    abc\n    x\n", "    abc\n"],
        vim_undo,
        vim_redo,
    );
}

#[gpui_kit::test]
fn insert_mode_backspace(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\n    ef\n", |_| {});
    keys(cx, "A<bs><bs><esc>jI<bs><esc>");
    let trail = ["ab\nef\n", "ab\n    ef\n", "abcd\n    ef\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// `jk` で抜けると、打った `j` を消す（Vim が頼む編集）。消す編集も同じ段
#[gpui_kit::test]
fn leaving_insert_mode_with_jk(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\nd\n", |_| {});
    keys(cx, "Ixyjkojk");
    let trail = ["    xyabc\n\nd\n", "    xyabc\nd\n", "    abc\nd\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// Markdown の箇条書きの Enter（次の項目の印を Vim が頼んで入れ、空の項目で Enter すると印を消す）
#[gpui_kit::test]
fn markdown_list_continuation(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "- cat\n", |_| {});
    keys(cx, "A<enter>dog<enter><enter>end<esc>");
    undoes_in_steps(
        &view,
        cx,
        &["- cat\n- dog\nend\n", "- cat\n"],
        vim_undo,
        vim_redo,
    );
}

// MARK: Vim を使わないとき

#[gpui_kit::test]
fn plain_typing_and_erasing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", without_vim);
    keys(cx, "xyz<bs><bs><right><del><enter>q");
    let trail = [
        "xa\nqc\n", "xa\nc\n", "xac\n", "xabc\n", "xyzabc\n", "abc\n",
    ];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

/// コードのファイルで打つ（括弧と引用符はエディタコンポーネントが閉じる）。
///
/// 続けて打った文字は空白のあとで区切る。エディタコンポーネントが閉じた括弧（2 文字の挿入）は 1 段で、前後の打鍵と
/// まとめない（1 回戻すと開き括弧と閉じ括弧が一緒に消える）
#[gpui_kit::test]
fn plain_typing_in_code(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.rs", "\n", without_vim);
    keys(cx, "fn f(x: &str) {<enter>\"a\"");
    let trail = [
        "fn f(x: &str) {\n    \"a\"\n}\n",
        "fn f(x: &str) {\n    \"\"\n}\n",
        "fn f(x: &str) {\n    \n}\n",
        "fn f(x: &str) {}\n",
        "fn f(x: &str) \n",
        "fn f(x: &str)\n",
        "fn f(x: )\n",
        "fn f()\n",
        "fn f\n",
        "fn \n",
        "\n",
    ];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

/// テキストを変えずにカーソルを動かしたら、続けて打った文字を前の打鍵とまとめない
#[gpui_kit::test]
fn moving_the_cursor_cuts_plain_typing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", without_vim);
    keys(cx, "xy<left><right>z");
    let trail = ["xyzabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

/// 保存したら、続けて打った文字を前の打鍵とまとめない
#[gpui_kit::test]
fn saving_cuts_plain_typing(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(
        crate::host::memory::MemoryHost::default().with_file("/w/a.txt", "abc\n"),
    );
    let (view, cx) = super::open_in(cx, &host, "/w/a.txt", without_vim);
    keys(cx, "xy");
    super::save(&view, cx);
    keys(cx, "z");
    let trail = ["xyzabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

// MARK: 貼り付け・カット

#[gpui_kit::test]
fn paste_and_cut_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", without_vim);
    set_clipboard(cx, "貼る");
    keys(cx, "<right>");
    press(cx, &clipboard_key("v"));
    keys(cx, "<s-right><s-right>");
    press(cx, &clipboard_key("x"));
    let trail = ["a貼る\n", "a貼るbc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

/// Insert モードで貼り付けた文字も、入ってから抜けるまでの段に入る
#[gpui_kit::test]
fn paste_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    set_clipboard(cx, "XY\nZ");
    keys(cx, "a");
    press(cx, &clipboard_key("v"));
    keys(cx, "<esc>");
    undoes_in_steps(&view, cx, &["aXY\nZbc\n", "abc\n"], vim_undo, vim_redo);
}

/// メニューの貼り付け・カット・元に戻す・やり直す（Normal モードの貼り付けは Vim の外の書き換え、カットはエディタ
/// コンポーネントが当てる）
#[gpui_kit::test]
fn menu_paste_and_cut_in_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    set_clipboard(cx, "xy");
    keys(cx, "l");
    act(cx, Paste);
    keys(cx, "0vl");
    act(cx, Cut);
    undoes_in_steps(
        &view,
        cx,
        &["xyc\n", "abxyc\n", "abc\n"],
        |cx| act(cx, Undo),
        |cx| act(cx, Redo),
    );
}

// MARK: 日本語入力

#[gpui_kit::test]
fn ime_commit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "a");
    compose(&view, cx, "あ", "亜");
    keys(cx, "x");
    compose(&view, cx, "ねこ", "猫");
    keys(cx, "<esc>");
    undoes_in_steps(&view, cx, &["a亜x猫bc\n", "abc\n"], vim_undo, vim_redo);
}

/// 全文の範囲で来る確定の知らせを縮めるので、大きなファイルで 1 文字確定しても、記録するのはその文字だけ
#[gpui_kit::test]
fn ime_commit_in_a_large_text_records_only_the_change(cx: &mut TestAppContext) {
    let line = "line of text あいう\n";
    let initial = line.repeat(10 * 1024 * 1024 / line.len());
    let (view, cx) = open(cx, "a.txt", &initial, |_| {});
    keys(cx, "5000Gi");
    compose(&view, cx, "ね", "猫");
    let bytes = view.read_with(cx, |view, _| view.history.history().bytes());
    assert_eq!(bytes, "猫".len());
    assert_eq!(resynced(&view, cx), 0);
    keys(cx, "<esc>u");
    assert_eq!(text(&view, cx), initial, "元に戻すと最初のテキスト");
}

/// 変換中は元に戻さない（変換中の文字はテキストに入っているが、確定するまで知らせが出ない。戻すと変換が壊れる）。
/// エディタコンポーネントの履歴でも戻さない
#[gpui_kit::test]
fn undo_while_composing_does_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "xi");
    mark(&view, cx, "ね");
    assert_eq!(text(&view, cx), "ねbc\n");
    shortcut_undo(cx);
    act(cx, Undo);
    assert_eq!(text(&view, cx), "ねbc\n");
    commit(&view, cx, "猫");
    keys(cx, "<esc>");
    undoes_in_steps(&view, cx, &["猫bc\n", "bc\n", "abc\n"], vim_undo, vim_redo);
}

// MARK: 履歴とテキストが食い違ったとき

/// 履歴にだけ、今のテキストの `range` を `new` にした編集を記録する（テキストは変えない）
fn record_phantom(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    range: std::ops::Range<usize>,
    new: &str,
) {
    view.update(cx, |view, cx| {
        let text = view.editor.read(cx).text().clone();
        let patch = zz_core::text::history::TextPatch::new(&RopeText(&text), range, new)
            .expect("テキストの中の範囲");
        view.history.record_phantom(patch);
    });
}

/// 元に戻すパッチが今のテキストと合わなければ、当てずに履歴を捨てて知らせる（黙って違うテキストにしない）
#[gpui_kit::test]
fn an_undo_that_does_not_match_the_text_clears_the_history(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "x");
    record_phantom(&view, cx, 0..1, "Z");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bc\n", "戻さない");
    assert_eq!(message(&view, cx), (HISTORY_CLEARED.to_string(), true));
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bc\n", "履歴は空");
}

/// マクロの中の `u` も同じく戻さず、続きのキーも当てない（Vim は履歴の写しで戻せずに再生をやめ、画面も
/// 戻せなければ続きの依頼を当てない）
#[gpui_kit::test]
fn a_macro_stops_at_an_undo_that_does_not_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "wxqauxq");
    assert_eq!(text(&view, cx), "abc ef\n");
    record_phantom(&view, cx, 4..5, "Z");
    keys(cx, "0@a");
    assert_eq!(text(&view, cx), "abc ef\n", "`u` も `x` も当てない");
    assert_eq!(message(&view, cx), (HISTORY_CLEARED.to_string(), true));
}

// MARK: 検索・置換バー

#[gpui_kit::test]
fn replace_all_in_the_find_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat x cat x cat\n", |_| {});
    let replace = if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    };
    // 欄を押してから打つ（どちらの欄にフォーカスがあるかに頼らない）
    press(cx, replace);
    click(cx, PATTERN_ID);
    keys(cx, "cat");
    click(cx, REPLACEMENT_ID);
    keys(cx, "dog");
    click(cx, "replace-all");
    // 本文に戻ってから元に戻す
    keys(cx, "<esc>");
    undoes_in_steps(
        &view,
        cx,
        &["dog x dog x dog\n", "cat x cat x cat\n"],
        vim_undo,
        vim_redo,
    );
}

// MARK: 表

#[gpui_kit::test]
fn table_cell_edit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jlsxyz<esc>jdd");
    let trail = [
        "a,b,c\nd,xyz,f\nj,k,l\n",
        "a,b,c\nd,xyz,f\ng,h,i\nj,k,l\n",
        TABLE,
    ];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

/// Vim を使わない表でも、アプリのショートカットで戻る
#[gpui_kit::test]
fn table_edit_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, super::plain_table);
    keys(cx, "<down>xy<enter><del>");
    let trail = [
        "a,b,c\nxy,e,f\n,h,i\nj,k,l\n",
        "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n",
        TABLE,
    ];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

// MARK: `:norm`

/// `:norm` の全部の行で 1 段（Neovim と同じ）
#[gpui_kit::test]
fn norm_is_one_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", |_| {});
    keys(cx, ":%norm Ax<enter>");
    undoes_in_steps(
        &view,
        cx,
        &["ax\nbx\ncx\n", "a\nb\nc\n"],
        vim_undo,
        vim_redo,
    );
}

// MARK: 複数のカーソル

#[gpui_kit::test]
fn typing_at_many_cursors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", without_vim);
    press(cx, &primary("d"));
    press(cx, &primary("d"));
    keys(cx, "xy<bs>z");
    let trail = [
        "xz bar xz\n",
        "x bar x\n",
        "xy bar xy\n",
        "x bar x\n",
        "foo bar foo\n",
    ];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

/// 複数のカーソルで打っても、Insert モードに入ってから抜けるまでで 1 段
#[gpui_kit::test]
fn typing_at_many_cursors_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |_| {});
    keys(cx, "i");
    // Linux の Insert モードの Ctrl-D は Vim の字下げを戻すキーなので、コマンドを直接送る（`multi_cursor.rs` と同じ）
    for _ in 0..2 {
        if cfg!(target_os = "macos") {
            press(cx, &primary("d"));
        } else {
            act(cx, SelectNextOccurrence);
        }
    }
    keys(cx, "x<tab><bs><esc>");
    undoes_in_steps(
        &view,
        cx,
        &["x    bar x   \n", "foo bar foo\n"],
        vim_undo,
        vim_redo,
    );
}

// MARK: 読み直し

/// `:e!` の読み直しも 1 段（読み直す前に戻せる。Neovim の `undoreload` と同じ）
#[gpui_kit::test]
fn reload_is_one_step(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(
        crate::host::memory::MemoryHost::default().with_file("/w/a.txt", "abc\n"),
    );
    let (view, cx) = super::open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "xx");
    keys(cx, ":e!<enter>");
    let trail = ["abc\n", "c\n", "bc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, vim_undo, vim_redo);
}

// MARK: 大きな置き換え

/// エディタコンポーネントが知らせた編集の大きさ（知らせごとの、置き換える前と後のバイト数の和）を、これから集める
pub(super) fn watch_edits(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<usize>>> {
    let sizes = Rc::new(RefCell::new(Vec::new()));
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        let sizes = sizes.clone();
        cx.subscribe(&editor, move |_, event: &InputEditsEvent, _| {
            let size = event
                .edits()
                .iter()
                .map(|(edit, _)| {
                    (edit.old_end_byte - edit.start_byte) + (edit.new_end_byte - edit.start_byte)
                })
                .sum();
            sizes.borrow_mut().push(size);
        })
        .detach();
    });
    sizes
}

/// zz がテキストを変える（Vim・検索バー・表が頼む置き換えと同じ入口）
fn change(view: &Entity<DocumentView>, cx: &mut VisualTestContext, change: TextChange<'_>) {
    let verdict =
        cx.update(|window, cx| view.update(cx, |view, cx| view.change_text(change, window, cx)));
    assert_eq!(verdict, Verdict::Allow);
    cx.run_until_parked();
}

/// zz が `range` を `text` に置き換える
pub(super) fn replace(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    range: std::ops::Range<usize>,
    text: &str,
) {
    change(view, cx, TextChange::Replace { range, text });
}

/// 全体を置き換える頼みで 1 文字しか変わらないなら、エディタコンポーネントに当てるのはその文字だけ（全文を
/// 入れ直させない）。カーソルは頼んだ置き換えの終わりに置き（変わった所の後ろではなく）、元に戻すと前のテキスト
#[gpui_kit::test]
fn a_whole_text_replacement_applies_only_the_change(cx: &mut TestAppContext) {
    let initial = "line of text\n".repeat(1_000);
    let (view, cx) = open(cx, "a.txt", &initial, without_vim);
    let edits = watch_edits(&view, cx);
    let mut replaced = initial.clone();
    let at = initial.len() / 2;
    replaced.replace_range(at..=at, "X");
    // テキストの終わりの手前までを置き換える頼み
    let end = initial.len() - 100;
    replace(&view, cx, 0..end, &replaced[..end]);
    assert_eq!(text(&view, cx), replaced);
    assert_eq!(selected(&view, cx), end..end);
    assert_eq!(*edits.borrow(), [2]);
    // 頼んだ置き換えの途中から終わりまで
    replace(&view, cx, at - 5..initial.len(), &replaced[at - 5..]);
    assert_eq!(selected(&view, cx), replaced.len()..replaced.len());
    assert_eq!(*edits.borrow(), [2], "何も変えない置き換えは当てない");
    undoes_in_steps(
        &view,
        cx,
        &[&replaced, &initial],
        shortcut_undo,
        shortcut_redo,
    );
}

/// 置き換える範囲の端が `\r` と `\n` の間でも、頼んだとおりに置き換わる（エディタコンポーネントは `\r\n` の間の
/// 位置を手前へ寄せる）。小さい置き換えも、大きい置き換えの変わった所だけを当てるときも、カーソルは頼んだ終わり。
/// 開いたファイルの `\r\n` は `\n` になるので、`\r` は編集で入れる
#[gpui_kit::test]
fn a_replacement_ending_inside_a_crlf_is_applied(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", without_vim);
    replace(&view, cx, 3..3, "\r");
    assert_eq!(text(&view, cx), "abc\r\ndef\n");
    replace(&view, cx, 3..4, "");
    assert_eq!(text(&view, cx), "abc\ndef\n");
    assert_eq!(selected(&view, cx), 3..3);
    replace(&view, cx, 4..4, "x\r");
    assert_eq!(text(&view, cx), "abc\nx\rdef\n");
    replace(&view, cx, 6..6, "\n");
    assert_eq!(text(&view, cx), "abc\nx\r\ndef\n");
    assert_eq!(selected(&view, cx), 7..7);
    // `\r` と `\n` の間に入れる
    replace(&view, cx, 6..6, "y");
    assert_eq!(text(&view, cx), "abc\nx\ry\ndef\n");
    assert_eq!(selected(&view, cx), 7..7);

    let (lf, crlf) = ("line\n".repeat(1_000), "line\r\n".repeat(1_000));
    let (view, cx) = open(cx, "b.txt", &lf, without_vim);
    replace(&view, cx, 0..lf.len(), &crlf);
    assert_eq!(text(&view, cx), crlf);
    // 真ん中の行の `\r` を消す
    let at = crlf.len() / 2 + 4;
    let mut replaced = crlf.clone();
    replaced.replace_range(at..=at, "");
    replace(&view, cx, 0..crlf.len(), &replaced);
    assert_eq!(text(&view, cx), replaced);
    assert_eq!(selected(&view, cx), replaced.len()..replaced.len());
    undoes_in_steps(
        &view,
        cx,
        &[&replaced, &crlf, &lf],
        shortcut_undo,
        shortcut_redo,
    );
}

/// 範囲の全部を元に戻す段に保存する大きな置き換えで、変わった所の端が `\r` と `\n` の間でも、元に戻す・やり直すは
/// 履歴のとおりになる
#[gpui_kit::test]
fn undoing_a_large_replacement_inside_a_crlf_follows_the_history(cx: &mut TestAppContext) {
    let (lf, crlf) = ("line\n".repeat(1_000), "line\r\n".repeat(1_000));
    let (view, cx) = open(cx, "a.txt", &lf, without_vim);
    replace(&view, cx, 0..lf.len(), &crlf);
    let at = crlf.len() / 2 + 4;
    let mut replaced = crlf.clone();
    replaced.replace_range(at..=at, "");
    let whole = TextChange::ReplaceSaving {
        range: 0..crlf.len(),
        text: &replaced,
        saved: zz_core::text::history::SavedLines::Range,
    };
    change(&view, cx, whole);
    undoes_in_steps(
        &view,
        cx,
        &[&replaced, &crlf, &lf],
        shortcut_undo,
        shortcut_redo,
    );
}

/// 何も変えない置き換えは、小さくてもエディタコンポーネントに当てない（変化の知らせも元に戻す段もできない）。
/// カーソルは頼んだ置き換えの終わり
#[gpui_kit::test]
fn a_replacement_that_changes_nothing_is_not_applied(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", without_vim);
    let edits = watch_edits(&view, cx);
    replace(&view, cx, 4..7, "def");
    assert_eq!(selected(&view, cx), 7..7);
    assert!(edits.borrow().is_empty());
    assert_eq!(
        view.read_with(cx, |view, _| view.history.history().undo_steps()),
        0
    );
}

/// 範囲の全部を元に戻す段に保存する大きな置き換え（全体の `gu`）で 1 文字しか変わらないなら、当てるのも、それを
/// 元に戻す・やり直すときに当てるのもその文字だけ。元に戻す段は前と同じ（カーソルも同じ所に戻る）
#[gpui_kit::test]
fn undoing_a_large_replacement_applies_only_the_change(cx: &mut TestAppContext) {
    let line = "line of text\n";
    let initial = format!("{}Line of text\n{}", line.repeat(500), line.repeat(500));
    let lowered = initial.to_lowercase();
    let (view, cx) = open(cx, "a.txt", &initial, |_| {});
    let edits = watch_edits(&view, cx);
    keys(cx, "ggguG");
    assert_eq!(text(&view, cx), lowered);
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "u");
    assert_eq!(text(&view, cx), initial);
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), lowered);
    assert_eq!(*edits.borrow(), [2, 2, 2]);
    assert_eq!(resynced(&view, cx), 0);
}

/// `:norm` は行ごとに変化の知らせが来るが、付帯情報などに配るのは全部の行を当てたあとの 1 回
#[gpui_kit::test]
fn norm_tells_the_text_change_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", |_| {});
    let generation =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.document.generation());
    let before = generation(cx);
    keys(cx, ":%norm Ax<enter>");
    assert_eq!(text(&view, cx), "ax\nbx\ncx\n");
    assert_eq!(generation(cx), before + 1);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "a\nb\nc\n");
    assert_eq!(generation(cx), before + 2);
}

/// テキストの変化の知らせを受けて履歴を追いつかせる（今のテキストと履歴の写しを比べる。10 MB で約 1 万の塊）
/// のは、前に配った版のままで配るのを省くときだけ。版が上がった変化（Vim の編集・元に戻す）と、同期で追いついた
/// あとの古い知らせ（`:norm` と `:g` は行ごとに知らせが来る）では追いつかせない
#[gpui_kit::test]
fn vim_edits_do_not_catch_up_the_history_before_distributing(cx: &mut TestAppContext) {
    use super::super::catch_ups_before_distributing;
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", |_| {});
    let before = catch_ups_before_distributing();
    keys(cx, "xihello<esc>u");
    assert_eq!(text(&view, cx), "\nb\nc\n");
    keys(cx, ":%norm Ax<enter>");
    assert_eq!(text(&view, cx), "x\nbx\ncx\n");
    keys(cx, ":g/x/s/$/y/<enter>");
    assert_eq!(text(&view, cx), "xy\nbxy\ncxy\n");
    assert_eq!(catch_ups_before_distributing() - before, 0);
}

/// Vim を使わずに打った字（エディタコンポーネントが自分で書いた変化）でも、配るときは履歴を追いつかせない
#[gpui_kit::test]
fn typing_without_vim_does_not_catch_up_the_history(cx: &mut TestAppContext) {
    use super::super::catch_ups_before_distributing;
    let (view, cx) = open(cx, "a.txt", "abc\n", without_vim);
    let before = catch_ups_before_distributing();
    keys(cx, "xy<bs>z");
    assert_eq!(text(&view, cx), "xzabc\n");
    assert_eq!(catch_ups_before_distributing() - before, 0);
}

// MARK: 保存していない変更

/// 元に戻して、保存したときのテキスト（の版）に戻れば、保存していない変更はない
#[gpui_kit::test]
fn undoing_back_to_the_saved_text_has_no_changes(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(
        crate::host::memory::MemoryHost::default().with_file("/w/a.txt", "abc\n"),
    );
    let (view, cx) = super::open_in(cx, &host, "/w/a.txt", |_| {});
    let unsaved =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.has_unsaved_changes());
    keys(cx, "x");
    assert!(unsaved(cx));
    keys(cx, "u");
    assert!(!unsaved(cx), "読み込んだときのテキストに戻った");
    keys(cx, "<c-r>");
    assert!(unsaved(cx));
    super::save(&view, cx);
    assert!(!unsaved(cx));
    keys(cx, "u");
    assert!(unsaved(cx), "保存したテキストから離れた");
    keys(cx, "<c-r>");
    assert!(!unsaved(cx), "保存したテキストに戻った");
}

// MARK: 入口

/// アプリのショートカットの元に戻す・やり直すは、Vim のどのモードでも zz の履歴で戻す。Insert モードの中で戻しても
/// 入ってから抜けるまでの区切りは閉じず、そのあと打った文字は新しい段。やり直すとカーソルは打ち始めた所
/// （Neovim の `Ctrl-O u`・`Ctrl-O Ctrl-R` と同じ）
#[gpui_kit::test]
fn shortcuts_undo_and_redo_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ixy");
    shortcut_undo(cx);
    assert_eq!(text(&view, cx), "abc\n");
    shortcut_redo(cx);
    assert_eq!(text(&view, cx), "xyabc\n");
    keys(cx, "z<esc>");
    let trail = ["zxyabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&view, cx, &trail, shortcut_undo, shortcut_redo);
}

/// Normal モードでも、メニューのアクションでも
#[gpui_kit::test]
fn shortcuts_and_menu_in_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "xx");
    undoes_in_steps(
        &view,
        cx,
        &["c\n", "bc\n", "abc\n"],
        shortcut_undo,
        shortcut_redo,
    );
    undoes_in_steps(
        &view,
        cx,
        &["c\n", "bc\n", "abc\n"],
        |cx| act(cx, Undo),
        |cx| act(cx, Redo),
    );
}

/// Insert モードの `Ctrl-Y` は、どの OS でも Vim の意味（上の行の同じ列の文字を写す）。Linux でもエディタコンポーネントの
/// 割り当て（やり直す）には渡らない。写した文字も、入ってから抜けるまでの段に入る
#[gpui_kit::test]
fn ctrl_y_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nx\n", |_| {});
    keys(cx, "jxuA<c-y><c-y>z<esc>");
    assert_eq!(text(&view, cx), "abcd\nxbcz\n");
    undoes_in_steps(
        &view,
        cx,
        &["abcd\nxbcz\n", "abcd\nx\n"],
        vim_undo,
        vim_redo,
    );
}

/// ほかの入力欄（検索・コマンドライン・セル・絞り込み・並べ替え）に打っている間の元に戻すは、その入力欄のもの。
/// 本文は変えない。アプリのショートカットのやり直す（macOS は Cmd-Shift-Z、Linux は Ctrl-Shift-Z）も入力欄で効く
#[gpui_kit::test]
fn other_inputs_keep_their_own_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "x");
    act(cx, crate::actions::OpenFind);
    keys(cx, "zz");
    let pattern = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).find.pattern_field(window, cx).0)
    };
    assert_eq!(pattern(cx), "zz");
    shortcut_undo(cx);
    assert_ne!(pattern(cx), "zz", "検索の入力欄が戻る");
    shortcut_redo(cx);
    assert_eq!(pattern(cx), "zz", "検索の入力欄でやり直す");
    shortcut_undo(cx);
    act(cx, Redo);
    assert_eq!(pattern(cx), "zz");
    act(cx, Undo);
    assert_ne!(pattern(cx), "zz");
    assert_eq!(text(&view, cx), "bc\n", "本文は変えない");
    keys(cx, "<esc>:zz");
    let command = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.vim.command_line.read(cx).value().to_string()
        })
    };
    assert_eq!(command(cx), "zz");
    shortcut_undo(cx);
    assert_ne!(command(cx), "zz", "コマンドラインが戻る");
    shortcut_redo(cx);
    assert_eq!(command(cx), "zz", "コマンドラインでやり直す");
    assert_eq!(text(&view, cx), "bc\n", "本文は変えない");
}

/// 表のセル・絞り込みバー・並べ替えバーに打っている間の元に戻すも、その入力欄のもの
#[gpui_kit::test]
fn table_inputs_keep_their_own_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "x");
    let edited = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n".replacen('a', "", 1);
    assert_eq!(text(&view, cx), edited);
    keys(cx, "jszz");
    assert_eq!(super::draft(&view, cx).as_deref(), Some("zz"));
    shortcut_undo(cx);
    assert_ne!(
        super::draft(&view, cx).as_deref(),
        Some("zz"),
        "セルの入力欄が戻る"
    );
    shortcut_redo(cx);
    assert_eq!(
        super::draft(&view, cx).as_deref(),
        Some("zz"),
        "セルでやり直す"
    );
    shortcut_undo(cx);
    assert_eq!(text(&view, cx), edited, "本文は変えない");
    keys(cx, "<esc>u");
    assert_eq!(text(&view, cx), edited, "セルを書いた分だけ戻る");
    act(cx, crate::actions::OpenFilter);
    keys(cx, "zz");
    let filter =
        |cx: &mut VisualTestContext| super::read_table(&view, cx, |pane, _| pane.filter_query());
    assert_eq!(filter(cx).as_deref(), Some("zz"));
    shortcut_undo(cx);
    assert_ne!(filter(cx).as_deref(), Some("zz"), "絞り込みの入力欄が戻る");
    shortcut_redo(cx);
    assert_eq!(
        filter(cx).as_deref(),
        Some("zz"),
        "絞り込みの入力欄でやり直す"
    );
    keys(cx, "<esc>");
    act(cx, crate::actions::OpenSort);
    keys(cx, "name");
    let sort = |cx: &mut VisualTestContext| super::read_table(&view, cx, TablePane::sort_query);
    assert_eq!(sort(cx).as_deref(), Some("name"));
    shortcut_undo(cx);
    assert_ne!(sort(cx).as_deref(), Some("name"), "並べ替えの入力欄が戻る");
    shortcut_redo(cx);
    assert_eq!(
        sort(cx).as_deref(),
        Some("name"),
        "並べ替えの入力欄でやり直す"
    );
    assert_eq!(text(&view, cx), edited, "本文は変えない");
}

// MARK: 速さ

/// 10 MB ほどのテキストで、履歴に記録する時間（`history.record`・`history.catch_up`）を測る（落とさない。数を出す
/// だけ）。速さを見るので release で、1 つだけ動かす:
///
/// ```sh
/// cargo test --release -p zz -- --ignored --nocapture --exact \
///     document_view::ui_tests::edit_history::measure_recording_in_a_large_text
/// ```
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_recording_in_a_large_text(cx: &mut TestAppContext) {
    let line = "line of text: the quick brown fox あいう\n";
    let initial = line.repeat(10 * 1024 * 1024 / line.len());
    let host = std::sync::Arc::new(
        crate::host::memory::MemoryHost::default().with_file("/w/large.txt", &initial),
    );
    let (view, cx) = super::open_in(cx, &host, "/w/large.txt", |_| {});
    let row = |cx: &mut VisualTestContext, label: &str| {
        let report = crate::instrument::report_json();
        let bytes = view.read_with(cx, |view, _| view.history.history().bytes());
        for name in ["history.record", "history.catch_up"] {
            let span = &report["spans"][name];
            eprintln!(
                "{label:<24} {name:<17} count {:>5}  mean {:>6} us  p95 {:>6} us  max {:>6} us  history {bytes:>9} bytes",
                span["count"], span["mean_us"], span["p95_us"], span["max_us"]
            );
        }
    };
    keys(cx, "100000Gi");
    for _ in 0..100 {
        keys(cx, "x");
    }
    keys(cx, "<esc>");
    row(cx, "typing 100 characters");
    for _ in 0..100 {
        keys(cx, "x");
    }
    row(cx, "+ 100 x in Normal");
    keys(cx, "i");
    for _ in 0..20 {
        compose(&view, cx, "ね", "猫");
    }
    keys(cx, "<esc>");
    row(cx, "+ 20 IME commits");
    for _ in 0..20 {
        keys(cx, "dw");
    }
    keys(cx, "yy");
    for _ in 0..20 {
        keys(cx, "p");
    }
    row(cx, "+ 20 dw, 20 p");
    for _ in 0..20 {
        keys(cx, "u");
    }
    row(cx, "+ 20 u");
    keys(cx, ":%s/brown/red/g<enter>");
    row(cx, "+ :%s on every line");
    keys(cx, ":e!<enter>");
    row(cx, "+ :e!");
    assert_eq!(text(&view, cx), initial);
    assert_eq!(resynced(&view, cx), 0);
}

// MARK: 同じ更新の中の編集と元に戻す（`:norm`・マクロの中の `u`）。期待値は Neovim

/// `abc` で `x` のあと `:norm xu` は、`:norm` の中の `x` だけを戻す（前の `x` は戻さない）。続けて `u` で前の `x` を戻す
#[gpui_kit::test]
fn norm_x_u_undoes_only_its_own_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "x:norm xu<enter>");
    assert_eq!(text(&view, cx), "bc\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\n");
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "bc\n");
    keys(cx, "<c-r>");
    assert_eq!(
        text(&view, cx),
        "c\n",
        "`:norm` の中で戻した `x` もやり直せる"
    );
}

/// Vim の何も変えない変更（同じ文字への `r`、行頭の `d0`。`.` で繰り返しても）のあとは、やり直せない（Neovim は
/// 何も変えなくても段を作り、やり直せる段を捨てる）。何も打たない入力のあとは、やり直せる
#[gpui_kit::test]
fn vim_change_that_changes_nothing_drops_the_steps_to_redo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n", |_| {});
    for typed in ["xura<c-r>", "xud0<c-r>", ":s/b/x/<enter>u.<c-r>"] {
        keys(cx, typed);
        assert_eq!(text(&view, cx), "ab\n", "{typed}");
    }
    keys(cx, "xui<esc><c-r>");
    assert_eq!(text(&view, cx), "b\n");
}

/// 別の行の `:2norm xu` も、その行の `x` だけを戻す（前の行の `x` の位置に文字を入れない）
#[gpui_kit::test]
fn norm_x_u_on_another_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |_| {});
    keys(cx, "x:2norm xu<enter>");
    assert_eq!(text(&view, cx), "b\ncd\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "ab\ncd\n");
}

/// `:norm xux` は `x` 1 回分が残り、`u` 1 回で戻る（`u` のあとの変更は新しい段）
#[gpui_kit::test]
fn norm_x_u_x_leaves_one_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "x:norm xux<enter>");
    assert_eq!(text(&view, cx), "c\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bc\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\n");
}

/// `:%norm xu` と `:norm ddu` は何も変えない
#[gpui_kit::test]
fn norm_with_undo_on_every_line_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, ":%norm xu<enter>");
    assert_eq!(text(&view, cx), "abc\ndef\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\ndef\n");
    keys(cx, ":norm ddu<enter>");
    assert_eq!(text(&view, cx), "abc\ndef\n");
}

/// 戻す段のない `u`・やり直す段のない `Ctrl-R` で、マクロも `:norm` もその行の残りのキーをやめる（Neovim と同じ）。
/// `:norm` は次の行へは進む。`2u` で 1 段しかなければ、戻せるだけ戻してやめる。失敗したモーションでも同じ
#[gpui_kit::test]
fn nothing_to_undo_stops_a_macro_and_the_keys_of_norm(cx: &mut TestAppContext) {
    let cases = [
        ("abc\n", "qauxqu@a", "abc\n"),
        ("abc\n", "qa<c-r>xq@a", "bc\n"),
        ("abc\n", "xqa<c-r>xq@a", "c\n"),
        ("abc\n", "qa:u<enter>xqu@a", "abc\n"),
        ("abc\n", "x:norm uux<enter>", "abc\n"),
        ("abc\n", "x:norm 2u<enter>", "abc\n"),
        ("abc\n", "x2u", "abc\n"),
        ("abc\n", "x:norm 2ux<enter>", "abc\n"),
        ("abc\nabc\n", ":%norm ux<enter>", "abc\nabc\n"),
        ("abc\nabc\n", ":g/a/norm ux<enter>", "abc\nabc\n"),
        (
            "abc\nabc\n",
            ":%norm fzx<enter>:%norm $x<enter>",
            "ab\nab\n",
        ),
    ];
    for (before, typed, after) in cases {
        let (view, cx) = open(cx, "a.txt", before, |_| {});
        keys(cx, typed);
        assert_eq!(text(&view, cx), after, "{typed:?}");
        assert_eq!(resynced(&view, cx), 0, "{typed:?}");
    }
}

/// `u` を含むマクロ（`xux`）: マクロ全体で `x` 1 回分。`u` で戻る
#[gpui_kit::test]
fn macro_with_undo_inside(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\n", |_| {});
    keys(cx, "qaxuxq");
    assert_eq!(text(&view, cx), "bcd\n");
    keys(cx, "@a");
    assert_eq!(text(&view, cx), "cd\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bcd\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abcd\n");
}

/// `u` のあとで編集するマクロ（`ux`）: 戻したテキストと、戻した所に置いたカーソルの上で続きを当てる（Neovim と同じ。
/// 再生の前のカーソルの位置で当てない）
#[gpui_kit::test]
fn macro_edits_after_undo_where_the_undo_left_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "wxqauxq");
    assert_eq!(text(&view, cx), "abc ef\n");
    keys(cx, "0@a");
    undoes_in_steps(&view, cx, &["abc ef\n", "abc def\n"], vim_undo, vim_redo);
}

/// マクロの中の `u` も、記録するときに打った `u` と同じ所にカーソルを置き、続きのキーはそこから（マクロの最初の
/// 変更なら `@` を打つ前のカーソル。頭の文字が同じ置き換えでも、同じ文字を飛ばさない。期待値は Neovim）
#[gpui_kit::test]
fn macro_edits_after_undo_where_the_change_starts(cx: &mut TestAppContext) {
    let cases = [
        (
            "cat cat cat\ncat cat cat\n",
            "wlqaciwcow<esc>uxqj0wl@a",
            "cat ct cat\ncat ct cat\n",
            "2:6",
        ),
        (
            "cat cat cat\ncat cat cat\n",
            "qacwcow<esc>uxqj0w@a",
            "at cat cat\ncat at cat\n",
            "2:5",
        ),
        (
            "b b\nb a\nc a\nd\n",
            "qa:s/b/xy/g<enter>uxqj@a",
            " b\n a\nc a\nd\n",
            "2:1",
        ),
    ];
    for (before, typed, after, position) in cases {
        let (view, cx) = open(cx, "a.txt", before, |_| {});
        keys(cx, typed);
        assert_eq!(text(&view, cx), after, "{typed}");
        assert_eq!(
            view.read_with(cx, DocumentView::position),
            position,
            "{typed}"
        );
        assert_eq!(resynced(&view, cx), 0, "{typed}");
    }
}

/// 別の行の変更を戻してから編集するマクロも、戻した行で続きを当てる
#[gpui_kit::test]
fn macro_edits_after_undo_on_another_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jxqauxqgg@a");
    undoes_in_steps(&view, cx, &["abc\nef\n", "abc\ndef\n"], vim_undo, vim_redo);
}

/// 字下げだけの行の `S` は、テキストを変えなくても、押した所から元に戻す段を始める: 打ったものを戻すと `S` を押した
/// 所に戻る（Neovim と同じ。打ち始めた行末には置かない）
#[gpui_kit::test]
fn changing_a_line_of_only_indent_undoes_to_where_it_started(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n    \ncd\n", |_| {});
    keys(cx, "jllSZ<esc>u");
    assert_eq!(text(&view, cx), "ab\n    \ncd\n");
    assert_eq!(view.read_with(cx, DocumentView::position), "2:3");
    assert_eq!(resynced(&view, cx), 0);
}

/// Neovim との違い: 元に戻すマクロを中で再生するマクロ（`b` が `u`、`a` が `@bx`）は、中の `u` で戻したところで
/// やめる（続きの `x` を当てない。Neovim は `abc ef` まで進む）。違う所を変えることはない
#[gpui_kit::test]
fn a_macro_inside_a_macro_stops_after_its_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "wxqbuqxqa@bxq");
    assert_eq!(text(&view, cx), "abc ef\n");
    keys(cx, "0@a");
    assert_eq!(text(&view, cx), "abc def\n");
    assert_eq!(resynced(&view, cx), 0);
}

/// `u` で長さの変わったテキストの上でも、続きの動きと編集がずれない（`u$x`: 戻した行の末尾を消す）
#[gpui_kit::test]
fn macro_moves_and_edits_after_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    keys(cx, "wxqau$xq0@a");
    undoes_in_steps(&view, cx, &["one tw\n", "one two\n"], vim_undo, vim_redo);
}
