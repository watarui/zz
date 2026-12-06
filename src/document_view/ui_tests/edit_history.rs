//! 影の履歴（`edit_history`）を、上流（エディタコンポーネント）の履歴と突き合わせる: テキストを変える道のどれからも、
//! 編集を記録し損ねないか。
//!
//! 道ごとに編集してから、(1) 知らせの範囲が写しと合わずに記録し直したことがない (2) 影の履歴を 1 段ずつ戻した
//! テキストが、上流の Undo を 1 回ずつ走らせたテキストと同じ (3) 全部戻すと最初のテキスト、を確かめる
//! （[`matches_upstream`]）。影の履歴は元に戻すのに使っていないので、写しを戻して比べる。上流の Undo で起きた変更も
//! 影の履歴に新しい段として入るので、上流の Undo のあとにも、全部戻すと最初のテキストになることを確かめる。
//!
//! 段の区切りが上流と違う道（`:norm` を 1 段にする・空白のあとで打鍵を区切る など）は、違いをテストに書く。

use gpui_kit::base::input::{Cut, Paste, Undo};
use gpui_kit::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use zz_core::text::history::EditHistory;

use super::super::DocumentView;
use super::super::find_bar::REPLACEMENT_ID;
use super::{TABLE, open, table, text, without_vim};
use crate::test_support::{act, click, clipboard_key, keys, press, primary, set_clipboard};

/// 影の履歴の写し
fn shadow(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> EditHistory {
    view.read_with(cx, |view, _| view.history.history().clone())
}

/// 知らせの範囲が写しと合わず、差分で記録し直した回数（記録し損ねた編集があれば 1 以上）
fn resynced(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, _| view.history.resynced())
}

/// 今のテキストから、影の履歴を `steps` 段戻したテキスト（戻せる段がなくなったらそこまで）
fn undone(view: &Entity<DocumentView>, cx: &mut VisualTestContext, steps: usize) -> String {
    let mut history = shadow(view, cx);
    let mut text = text(view, cx);
    for _ in 0..steps {
        let Some(replay) = history.undo() else { break };
        replay
            .apply(&mut text)
            .expect("影の履歴がテキストと合っている");
    }
    text
}

/// 影の履歴を全部戻したテキスト
fn undone_all(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    undone(view, cx, usize::MAX)
}

/// 影の履歴の段の数
fn steps(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    let mut history = shadow(view, cx);
    std::iter::from_fn(|| history.undo()).count()
}

/// 影の履歴を 1 段ずつ戻したテキストが、上流の Undo（`undo`）を 1 回ずつ走らせたテキストと同じで、全部戻すと
/// `initial` になる。上流の Undo のあとも記録し損ねがなく、影の履歴を全部戻すと `initial` になる
fn matches_upstream(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    initial: &str,
    undo: impl Fn(&mut VisualTestContext),
) {
    assert_eq!(resynced(view, cx), 0, "記録し損ねた編集がある");
    let mut history = shadow(view, cx);
    let mut expected = text(view, cx);
    let mut step = 0;
    while let Some(replay) = history.undo() {
        step += 1;
        replay
            .apply(&mut expected)
            .expect("影の履歴がテキストと合っている");
        undo(cx);
        assert_eq!(text(view, cx), expected, "{step} 段目");
    }
    assert!(step > 0, "何も記録していない");
    assert_eq!(expected, initial, "影の履歴を全部戻すと最初のテキスト");
    undo(cx);
    assert_eq!(
        text(view, cx),
        initial,
        "上流の履歴にもそれより前の段がない"
    );
    assert_eq!(resynced(view, cx), 0, "上流の Undo の変更を記録し損ねた");
    assert_eq!(
        undone_all(view, cx),
        initial,
        "上流の Undo のあとも全部戻せる"
    );
}

/// Vim の `u`（Insert モードなら抜けてから）
fn vim_undo(cx: &mut VisualTestContext) {
    keys(cx, "<esc>u");
}

/// アプリのショートカットの元に戻す（Vim を使わないとき、エディタコンポーネントに直に届く）
fn shortcut_undo(cx: &mut VisualTestContext) {
    press(cx, &primary("z"));
}

/// 日本語入力で `marked` を変換中にしてから、`committed` に確定する
fn compose(view: &Entity<DocumentView>, cx: &mut VisualTestContext, marked: &str, committed: &str) {
    let state = view.read_with(cx, |view, _| view.state.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, marked, None, window, cx);
        });
    });
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, committed, window, cx);
        });
    });
    cx.run_until_parked();
}

// MARK: Vim の操作

#[gpui_kit::test]
fn vim_delete_word(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar baz\n", |_| {});
    keys(cx, "dwwdw");
    assert_eq!(text(&view, cx), "bar \n");
    matches_upstream(&view, cx, "foo bar baz\n", vim_undo);
}

#[gpui_kit::test]
fn vim_put(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo\nbar\n", |_| {});
    keys(cx, "yyjpP");
    assert_eq!(text(&view, cx), "foo\nbar\nfoo\nfoo\n");
    matches_upstream(&view, cx, "foo\nbar\n", vim_undo);
}

#[gpui_kit::test]
fn vim_substitute(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a a\nb a\n", |_| {});
    keys(cx, ":%s/a/xy/g<enter>");
    assert_eq!(text(&view, cx), "xy xy\nb xy\n");
    matches_upstream(&view, cx, "a a\nb a\n", vim_undo);
}

/// 日本語と絵文字のテキストで、文字の途中で切らない
#[gpui_kit::test]
fn vim_edits_on_multibyte_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "日本語😀 テキスト\n絵文字\n", |_| {});
    keys(cx, "xlrあdwjx");
    assert_eq!(text(&view, cx), "本😀 テキスト\n絵字\n");
    matches_upstream(&view, cx, "日本語😀 テキスト\n絵文字\n", vim_undo);
}

// MARK: Insert モード

/// Insert モードで打った文字は、エディタコンポーネントが直に入れる（上流は続けて打った文字を 1 段にまとめる）
#[gpui_kit::test]
fn insert_mode_typing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ixyz<esc>Ade<esc>");
    assert_eq!(text(&view, cx), "xyzabcde\n");
    matches_upstream(&view, cx, "abc\n", vim_undo);
}

/// 上流との違い: 影の履歴は空白のあとで打鍵を区切る（上流は続けて打った間は 1 段）
#[gpui_kit::test]
fn insert_mode_typing_is_cut_after_a_space(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ifoo bar<esc>");
    assert_eq!(text(&view, cx), "foo barabc\n");
    assert_eq!(resynced(&view, cx), 0);
    assert_eq!(undone(&view, cx, 1), "foo abc\n");
    assert_eq!(undone_all(&view, cx), "abc\n");
    vim_undo(cx);
    assert_eq!(text(&view, cx), "abc\n", "上流は 1 段");
}

/// 上流との違い: 影の履歴はカーソルが動いたことを知らないので、離れてから戻って続きを打つと、前の打鍵とまとめる
/// （上流はカーソルが動いたら区切る）。Insert モードを抜けて `a` で入り直したときも同じ
#[gpui_kit::test]
fn typing_after_leaving_and_coming_back_joins(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "ixy<esc>az<esc>");
    assert_eq!(text(&view, cx), "xyzabc\n");
    assert_eq!(resynced(&view, cx), 0);
    assert_eq!(undo_trail(&view, cx, None), ["xyzabc\n", "abc\n"]);
    assert_eq!(
        undo_trail(&view, cx, Some(&vim_undo)),
        ["xyzabc\n", "xyabc\n", "abc\n"]
    );
}

/// Enter で入る改行と字下げ（Vim が頼む改行）と、その後に打った文字
#[gpui_kit::test]
fn enter_with_auto_indent(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "A<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n");
    matches_upstream(&view, cx, "    abc\n", vim_undo);
}

#[gpui_kit::test]
fn insert_mode_backspace(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\n    ef\n", |_| {});
    keys(cx, "A<bs><bs><esc>jI<bs><esc>");
    assert_eq!(text(&view, cx), "ab\nef\n");
    matches_upstream(&view, cx, "abcd\n    ef\n", vim_undo);
}

/// `jk` で抜けると、打った `j` を消す（Vim が頼む編集）
#[gpui_kit::test]
fn leaving_insert_mode_with_jk(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\nd\n", |_| {});
    keys(cx, "Ixyjkojk");
    assert_eq!(text(&view, cx), "    xyabc\n\nd\n");
    matches_upstream(&view, cx, "    abc\nd\n", vim_undo);
}

/// Markdown の箇条書きの Enter（次の項目の印を Vim が頼んで入れる）
#[gpui_kit::test]
fn markdown_list_continuation(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "- cat\n", |_| {});
    keys(cx, "A<enter>dog<enter><enter>end<esc>");
    assert_eq!(text(&view, cx), "- cat\n- dog\nend\n");
    matches_upstream(&view, cx, "- cat\n", vim_undo);
}

// MARK: Vim を使わないとき

#[gpui_kit::test]
fn plain_typing_and_erasing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", without_vim);
    keys(cx, "xyz<bs><bs><right><del><enter>q");
    assert_eq!(text(&view, cx), "xa\nqc\n");
    matches_upstream(&view, cx, "abc\n", shortcut_undo);
}

/// 段の列（今のテキストから、1 段ずつ戻したテキスト）。`undo` を渡せば上流の Undo を走らせて、渡さなければ影の履歴で
fn undo_trail(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    undo: Option<&dyn Fn(&mut VisualTestContext)>,
) -> Vec<String> {
    let mut trail = vec![text(view, cx)];
    loop {
        let next = match undo {
            Some(undo) => {
                undo(cx);
                text(view, cx)
            }
            None => undone(view, cx, trail.len()),
        };
        if trail.last() == Some(&next) {
            return trail;
        }
        trail.push(next);
    }
}

/// コードのファイルで打つ（括弧と引用符はエディタコンポーネントが閉じる）。
///
/// 上流との違い: 影の履歴は空白のあとで区切り、エディタコンポーネントが閉じた括弧（2 文字の挿入）を前後の打鍵と
/// まとめない。上流は続けて打った間を 1 段にし、閉じた括弧の中へカーソルが戻る所・閉じ括弧を打って越える所で区切る
#[gpui_kit::test]
fn plain_typing_in_code(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.rs", "\n", without_vim);
    keys(cx, "fn f(x: &str) {<enter>\"a\"");
    assert_eq!(text(&view, cx), "fn f(x: &str) {\n    \"a\"\n}\n");
    assert_eq!(resynced(&view, cx), 0);
    let typed = [
        "fn f(x: &str) {\n    \"a\"\n}\n",
        "fn f(x: &str) {\n    \"\"\n}\n",
        "fn f(x: &str) {\n    \n}\n",
        "fn f(x: &str) {}\n",
    ];
    let shadow = [
        "fn f(x: &str) \n",
        "fn f(x: &str)\n",
        "fn f(x: )\n",
        "fn f()\n",
        "fn f\n",
        "fn \n",
        "\n",
    ];
    let upstream = ["fn f(x: &str)\n", "fn f()\n", "\n"];
    assert_eq!(undo_trail(&view, cx, None), [&typed[..], &shadow].concat());
    assert_eq!(
        undo_trail(&view, cx, Some(&shortcut_undo)),
        [&typed[..], &upstream].concat()
    );
    assert_eq!(resynced(&view, cx), 0);
    assert_eq!(undone_all(&view, cx), "\n");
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
    assert_eq!(text(&view, cx), "a貼る\n");
    matches_upstream(&view, cx, "abc\n", shortcut_undo);
}

#[gpui_kit::test]
fn paste_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    set_clipboard(cx, "XY\nZ");
    keys(cx, "a");
    press(cx, &clipboard_key("v"));
    keys(cx, "<esc>");
    assert_eq!(text(&view, cx), "aXY\nZbc\n");
    matches_upstream(&view, cx, "abc\n", vim_undo);
}

/// メニューの貼り付け・カット・元に戻す（Normal モードでは、エディタコンポーネントに後回しで回す）
#[gpui_kit::test]
fn menu_paste_and_cut_in_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    set_clipboard(cx, "xy");
    keys(cx, "l");
    act(cx, Paste);
    keys(cx, "0vl");
    act(cx, Cut);
    assert_eq!(text(&view, cx), "ybc\n");
    matches_upstream(&view, cx, "abc\n", |cx| act(cx, Undo));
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
    assert_eq!(text(&view, cx), "a亜x猫bc\n");
    matches_upstream(&view, cx, "abc\n", vim_undo);
}

/// 全文の範囲で来る確定の知らせを縮めるので、大きなファイルで 1 文字確定しても、記録するのはその文字だけ
#[gpui_kit::test]
fn ime_commit_in_a_large_text_records_only_the_change(cx: &mut TestAppContext) {
    let line = "line of text あいう\n";
    let initial = line.repeat(10 * 1024 * 1024 / line.len());
    let (view, cx) = open(cx, "a.txt", &initial, |_| {});
    keys(cx, "5000Gi");
    compose(&view, cx, "ね", "猫");
    let history = shadow(&view, cx);
    assert_eq!(history.bytes(), "猫".len());
    assert_eq!(resynced(&view, cx), 0);
    assert_eq!(undone_all(&view, cx), initial);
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
    press(cx, replace);
    keys(cx, "cat");
    click(cx, REPLACEMENT_ID);
    keys(cx, "dog");
    click(cx, "replace-all");
    assert_eq!(text(&view, cx), "dog x dog x dog\n");
    matches_upstream(&view, cx, "cat x cat x cat\n", vim_undo);
}

// MARK: 表

#[gpui_kit::test]
fn table_cell_edit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jlsxyz<esc>jdd");
    assert_eq!(text(&view, cx), "a,b,c\nd,xyz,f\nj,k,l\n");
    matches_upstream(&view, cx, TABLE, |cx| keys(cx, "u"));
}

// MARK: `:norm`

/// 上流との違い: 影の履歴は `:norm` の全部の行を 1 段にする（上流は行ごとに打った文字が別の段）
#[gpui_kit::test]
fn norm_is_one_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", |_| {});
    keys(cx, ":%norm Ax<enter>");
    assert_eq!(text(&view, cx), "ax\nbx\ncx\n");
    assert_eq!(resynced(&view, cx), 0);
    assert_eq!(steps(&view, cx), 1);
    assert_eq!(undone(&view, cx, 1), "a\nb\nc\n");
    vim_undo(cx);
    assert_ne!(text(&view, cx), "a\nb\nc\n", "上流は 1 回では戻りきらない");
    assert_eq!(resynced(&view, cx), 0);
    assert_eq!(undone_all(&view, cx), "a\nb\nc\n");
}

// MARK: 複数のカーソル

#[gpui_kit::test]
fn typing_at_many_cursors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", without_vim);
    press(cx, &primary("d"));
    press(cx, &primary("d"));
    keys(cx, "xy<bs>z");
    assert_eq!(text(&view, cx), "xz bar xz\n");
    matches_upstream(&view, cx, "foo bar foo\n", shortcut_undo);
}

#[gpui_kit::test]
fn typing_at_many_cursors_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |_| {});
    keys(cx, "i");
    // Linux の Insert モードの Ctrl-D は Vim の字下げを戻すキーなので、Super-D で選ぶ（`multi_cursor.rs` と同じ）
    let select_next = if cfg!(target_os = "macos") {
        primary("d")
    } else {
        "super-d".to_string()
    };
    press(cx, &select_next);
    press(cx, &select_next);
    keys(cx, "x<tab><bs><esc>");
    assert_eq!(text(&view, cx), "x    bar x   \n");
    matches_upstream(&view, cx, "foo bar foo\n", vim_undo);
}

// MARK: 読み直し

/// `:e!` の読み直しも、上流の履歴に 1 段として残る（読み直す前に戻せる）。影の履歴も同じ
#[gpui_kit::test]
fn reload_is_one_step(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(
        crate::host::memory::MemoryHost::default().with_file("/w/a.txt", "abc\n"),
    );
    let (view, cx) = super::open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "xx");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "abc\n");
    matches_upstream(&view, cx, "abc\n", vim_undo);
}

// MARK: 速さ

/// 10 MB ほどのテキストで、影の履歴に記録する時間（`history.record`）を測る（落とさない。数を出すだけ）。
/// 速さを見るので release で、1 つだけ動かす:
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
        let report = crate::telemetry::report_json();
        let span = &report["spans"]["history.record"];
        let bytes = shadow(&view, cx).bytes();
        eprintln!(
            "{label:<24} count {:>5}  mean {:>6} us  p95 {:>6} us  max {:>6} us  history {bytes:>9} bytes",
            span["count"], span["mean_us"], span["p95_us"], span["max_us"]
        );
    };
    keys(cx, "100000Gi");
    for _ in 0..100 {
        keys(cx, "x");
    }
    keys(cx, "<esc>");
    row(cx, "typing 100 characters");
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
