//! 読み取り専用のタブでは、テキストを変えるどの入口からもテキストが変わらない（入口を並べた表のテスト）。
//!
//! 入口ごとに同じ操作を 2 回する。編集できるタブでは変わること（操作そのものが効いていて、確かめる意味が
//! あること）と、読み取り専用にしたタブでは変わらず、止めたことを知らせることを確かめる。
//! 待っている間に読み取り専用にした外部コマンドの結果も、当てずに止める。

use std::sync::Arc;

use gpui_kit::base::input::{Cut, Paste, Undo};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ClipboardItem, Keystroke, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::app::document::DocumentEvent;
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use crate::actions::{
    CompactJson, DeleteRows, FormatJson, InsertRowBelow, OpenSort, RevertChange, ToggleReadOnly,
};
use crate::host::memory::MemoryHost;
use crate::test_support::{
    act, click, clipboard_key, input, keys, press, primary, set_clipboard, summary,
};

use super::super::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use super::field_edit::on_sample_field;
use super::{message, mode, open, open_in, plain_table, table, text, without_vim};

/// 止めたときの知らせ
const BLOCKED: &str = "Cannot edit: the tab is read-only";

/// 入口 1 つ分
struct Entry {
    /// 落ちたときに出す名前
    name: &'static str,
    /// 開くファイルの名前（`.csv` なら表で開く設定と合わせる）と中身
    file: &'static str,
    text: &'static str,
    configure: fn(&mut AppConfig),
    /// 読み取り専用にする前にすること（元に戻す編集をしておく・外部コマンドを頼んでおく）
    before: fn(&MemoryHost, &mut VisualTestContext),
    /// 読み取り専用にしたあとですること
    after: fn(&MemoryHost, &mut VisualTestContext),
    /// 止めたことを知らせるか（日本語入力で確定した文字は、エディタコンポーネントが黙って捨てるので知らせない）
    notifies: bool,
}

fn nothing(_: &MemoryHost, _: &mut VisualTestContext) {}

fn with_vim(_: &mut AppConfig) {}

/// 置換で検索バーを開いて検索語と置換文字列を打ち、`button` を押す
fn replace_with_bar(cx: &mut VisualTestContext, button: &'static str) {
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
    click(cx, button);
}

/// 0 番目の外部コマンドを `output` で終わらせる。読み取り専用で動かさなかったなら何もしない
fn finish_first(host: &MemoryHost, cx: &mut VisualTestContext, output: &str) {
    let _ = host.finish_command(0, Ok(output.to_string()));
    cx.run_until_parked();
}

/// 入口の一覧
const ENTRIES: &[Entry] = &[
    // Vim（Normal モードのキー・Ex コマンド・Insert モード・元に戻す）
    Entry {
        name: "vim x",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, "x"),
        notifies: true,
    },
    Entry {
        name: "vim yyp",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, "yyp"),
        notifies: true,
    },
    Entry {
        name: "vim insert",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        // 読み取り専用なら `i` で Insert モードに入らないので、`x` も Normal モードの `x` になって止まる
        after: |_, cx| keys(cx, "ix"),
        notifies: true,
    },
    Entry {
        name: "vim typing after entering insert mode",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "i"),
        after: |_, cx| keys(cx, "xyz"),
        notifies: true,
    },
    Entry {
        name: "vim u",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| keys(cx, "u"),
        notifies: true,
    },
    Entry {
        name: "vim :s",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, ":s/cat/dog/g<enter>"),
        notifies: true,
    },
    Entry {
        name: "vim :norm",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, ":%norm Ax<enter>"),
        notifies: true,
    },
    // 主のカーソルの変更を、置いたカーソルのそれぞれでも繰り返す
    Entry {
        name: "vim placed cursors",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "Qw"),
        after: |_, cx| keys(cx, "x"),
        notifies: true,
    },
    // 検索バーの置換
    Entry {
        name: "find bar replace",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| replace_with_bar(cx, "replace"),
        notifies: true,
    },
    Entry {
        name: "find bar replace all",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| replace_with_bar(cx, "replace-all"),
        notifies: true,
    },
    // 表（CSV / TSV の表表示）: キー・メニュー・貼り付け・元に戻す
    Entry {
        name: "table x",
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| keys(cx, "x"),
        notifies: true,
    },
    Entry {
        name: "table cell editor",
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| keys(cx, "ixyz<enter>"),
        notifies: true,
    },
    Entry {
        name: "table insert row from the menu",
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| act(cx, InsertRowBelow),
        notifies: true,
    },
    Entry {
        name: "table delete rows from the menu",
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: plain_table,
        before: nothing,
        after: |_, cx| act(cx, DeleteRows),
        notifies: true,
    },
    Entry {
        name: "table paste",
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| act(cx, Paste),
        notifies: true,
    },
    Entry {
        name: "table u",
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| keys(cx, "u"),
        notifies: true,
    },
    // 並べ替えバーを開いて鍵を入れたあとで読み取り専用にして、Enter で並べ替える
    // （読み取り専用のタブではバーそのものを開けない。それは `table_sort_bar` で確かめる）
    Entry {
        name: "table sort bar",
        file: "a.csv",
        text: "n\nb\na\n",
        configure: table,
        before: |_, cx| {
            act(cx, OpenSort);
            keys(cx, "A");
        },
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    },
    // `:r` と `:{範囲}!`（外部コマンドを動かす前に止める）
    Entry {
        name: ":r file",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, ":r other.txt<enter>"),
        notifies: true,
    },
    Entry {
        name: ":r !command",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |host, cx| {
            keys(cx, ":r !date<enter>");
            finish_first(host, cx, "today\n");
        },
        notifies: true,
    },
    Entry {
        name: ":{range}!command",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |host, cx| {
            keys(cx, ":%!tr a-z A-Z<enter>");
            finish_first(host, cx, "CAT CAT\n");
        },
        notifies: true,
    },
    // 外部コマンドを待っている間に読み取り専用にした: 結果を当てない
    Entry {
        name: ":r !command finishing after the tab became read-only",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, ":r !date<enter>"),
        after: |host, cx| finish_first(host, cx, "today\n"),
        notifies: true,
    },
    Entry {
        name: ":{range}!command finishing after the tab became read-only",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, ":%!tr a-z A-Z<enter>"),
        after: |host, cx| finish_first(host, cx, "CAT CAT\n"),
        notifies: true,
    },
    // 貼り付け・切り取り・元に戻す（メニューとショートカット）
    Entry {
        name: "paste from the menu",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| act(cx, Paste),
        notifies: true,
    },
    Entry {
        name: "cut from the menu",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "vl"),
        after: |_, cx| act(cx, Cut),
        notifies: true,
    },
    Entry {
        name: "undo shortcut in normal mode",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| press(cx, &primary("z")),
        notifies: true,
    },
    Entry {
        name: "undo from the menu",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| act(cx, Undo),
        notifies: true,
    },
    Entry {
        name: "paste shortcut without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| press(cx, &clipboard_key("v")),
        notifies: true,
    },
    Entry {
        name: "paste from the menu without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| act(cx, Paste),
        notifies: true,
    },
    Entry {
        name: "cut shortcut without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<s-right>"),
        after: |_, cx| press(cx, &clipboard_key("x")),
        notifies: true,
    },
    Entry {
        name: "undo shortcut without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| press(cx, &primary("z")),
        notifies: true,
    },
    Entry {
        name: "typing without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "xyz"),
        notifies: true,
    },
    Entry {
        name: "enter without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    },
    Entry {
        name: "tab without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<tab>"),
        notifies: true,
    },
    Entry {
        name: "backspace without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<right>"),
        after: |_, cx| keys(cx, "<bs>"),
        notifies: true,
    },
    Entry {
        name: "delete without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<del>"),
        notifies: true,
    },
    // Markdown のリストの項目を続ける・字下げを変える（Vim の Insert モードと、Vim を使わないとき）
    Entry {
        name: "markdown list enter in insert mode",
        file: "a.md",
        text: "- cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "A"),
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    },
    Entry {
        name: "markdown list tab in insert mode",
        file: "a.md",
        text: "- cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "A"),
        after: |_, cx| keys(cx, "<tab>"),
        notifies: true,
    },
    Entry {
        name: "markdown list enter without vim",
        file: "a.md",
        text: "- cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<end>"),
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    },
    Entry {
        name: "markdown list shift-tab without vim",
        file: "a.md",
        text: "    - cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<s-tab>"),
        notifies: true,
    },
    // JSON の整形・詰め（パレットのコマンド）
    Entry {
        name: "format json",
        file: "a.json",
        text: "[1,2]\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| act(cx, FormatJson),
        notifies: true,
    },
    Entry {
        name: "compact json without vim",
        file: "a.json",
        text: "[\n  1,\n  2\n]\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| act(cx, CompactJson),
        notifies: true,
    },
    // 変更箇所の印の変更を戻す（パレットのコマンド。保存済みと比べた印を計算し終えてから）
    Entry {
        name: "revert this change",
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| {
            keys(cx, "x");
            cx.executor().advance_clock(COMPUTE_DELAY);
            cx.run_until_parked();
        },
        after: |_, cx| act(cx, RevertChange),
        notifies: true,
    },
    // 固定長のレコードの項目の入力欄（`<Leader>e` で開いて打ち、Enter で確定する）。読み取り専用なら開かずに
    // 知らせ、打った `5<enter>` は Vim のキーになって知らせを消すので、終わりにもう一度開こうとする
    Entry {
        name: "record field input",
        file: "a.txt",
        text: "02AA 0012abc\n02BB 0034def\n",
        configure: with_vim,
        before: |_, cx| on_sample_field(cx),
        after: |_, cx| keys(cx, "<space>e5<enter><space>e"),
        notifies: true,
    },
    Entry {
        name: "committed ime text without vim",
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| input(cx, "ねこ"),
        // 日本語入力で確定した文字はキーとして届かず、エディタコンポーネントに直に渡って黙って捨てられる
        notifies: false,
    },
];

/// 読み取り専用にするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Editable,
    ReadOnly,
}

/// 入口 1 つを動かした結果
struct Outcome {
    /// 読み取り専用にする直前のテキスト
    before: String,
    /// 操作のあとのテキスト
    after: String,
    /// 操作のあとのステータスバーの知らせ（文と、エラーの色か）
    message: (String, bool),
    /// 落ちたときに出す、操作のあとの状態の要約
    summary: String,
}

/// 入口 1 つを、新しく開いたタブで動かす
fn run(cx: &mut TestAppContext, entry: &Entry, access: Access) -> Outcome {
    let path = format!("/w/{}", entry.file);
    let host = Arc::new(
        MemoryHost::default()
            .with_file(&path, entry.text)
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (view, cx) = open_in(cx, &host, &path, entry.configure);
    (entry.before)(&host, cx);
    let before = text(&view, cx);
    if access == Access::ReadOnly {
        act(cx, ToggleReadOnly);
    }
    (entry.after)(&host, cx);
    Outcome {
        before,
        after: text(&view, cx),
        message: message(&view, cx),
        summary: summary(&view, cx),
    }
}

#[gpui_kit::test]
fn no_entry_changes_the_text_of_a_read_only_tab(cx: &mut TestAppContext) {
    for entry in ENTRIES {
        let editable = run(cx, entry, Access::Editable);
        assert_ne!(
            editable.before, editable.after,
            "{}: 編集できるタブでは変わる（変わらなければ、この入口を確かめられていない）\n{}",
            entry.name, editable.summary
        );
        let read_only = run(cx, entry, Access::ReadOnly);
        assert_eq!(
            read_only.before, read_only.after,
            "{}: 読み取り専用のタブでは変わらない\n{}",
            entry.name, read_only.summary
        );
        if entry.notifies {
            assert_eq!(
                read_only.message,
                (BLOCKED.to_string(), true),
                "{}: 止めたことを知らせる\n{}",
                entry.name,
                read_only.summary
            );
        }
    }
}

/// 読み取り専用を解いてから次に描くまでの間に `u` を打っても、元に戻す。
///
/// エディタコンポーネントは最後に描いたときに読み取り専用なら元に戻すを受けない。それでも `u` が届くのは
/// 描き直したあと: GPUI はキーを配る前に、描き直しの要るウインドウを描く（読み取り専用を解くと描き直しが要る）
#[gpui_kit::test]
fn undo_key_right_after_leaving_read_only_undoes(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "cat cat\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", with_vim);
    keys(cx, "x");
    // 読み取り専用にして描く
    act(cx, ToggleReadOnly);
    // 読み取り専用を解き、描かないうちに `u` を送る。テスト用の環境は 1 回の更新ごとに描き直すので、
    // 1 回の更新の中で両方をする（`act` と `keys` は、それぞれのあとに描く）
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        });
        window.dispatch_keystroke(Keystroke::parse("u").expect("a key"), cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "cat cat\n", "{}", summary(&view, cx));
}

/// 読み取り専用を解いてから次に描くまでの間にメニューの元に戻すが届いても、落ちずにすぐ元に戻る。
///
/// メニューのアクションはキーと違い、描き直さずに配られる。元に戻すはこのタブの画面が先に受けて
/// zz の履歴で戻すので、エディタコンポーネントがまだ読み取り専用で描かれていても関わらない
#[gpui_kit::test]
fn menu_undo_right_after_leaving_read_only_undoes_at_once(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "cat cat\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", with_vim);
    keys(cx, "x");
    act(cx, ToggleReadOnly);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        });
        window.dispatch_action(Box::new(Undo), cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "cat cat\n", "{}", summary(&view, cx));
    act(cx, Undo);
    assert_eq!(text(&view, cx), "cat cat\n", "戻すものはもうない");
}

// MARK: 入口ごとの個別のテスト

/// Vim を使わないとき、読み取り専用なら打った文字も貼り付けも入らない
#[gpui_kit::test]
fn read_only_blocks_typing_and_pasting_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |config| {
        config.keymap = zz_core::config::KeyStyle::Plain;
    });
    act(cx, crate::actions::ToggleReadOnly);
    keys(cx, "xyz<enter><bs>");
    assert_eq!(text(&view, cx), "abc\n");
    cx.write_to_clipboard(ClipboardItem::new_string("P".to_string()));
    cx.update(|window, cx| window.press(&clipboard_key("v"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\n");
    // 戻すと打てる
    act(cx, crate::actions::ToggleReadOnly);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "xabc\n");
}

/// Insert モードのまま読み取り専用にしても、打った文字は入らない
#[gpui_kit::test]
fn read_only_blocks_typing_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "i");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    act(cx, crate::actions::ToggleReadOnly);
    keys(cx, "xyz");
    assert_eq!(text(&view, cx), "abc\n");
}

/// 読み取り専用なら、`:r` と `:{範囲}!` もテキストを変えない（知らせて止める。外部コマンドも動かさない）
#[gpui_kit::test]
fn read_only_blocks_ex_commands_that_edit(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "b\na\n")
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    keys(cx, ":r other.txt<enter>");
    assert_eq!(text(&view, cx), "b\na\n");
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    // 止めたら、コマンドラインは閉じて Normal モードに戻る
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, ":%!sort<enter>");
    keys(cx, ":r !date<enter>");
    assert_eq!(
        host.commands(),
        Vec::<String>::new(),
        "外部コマンドを動かさない"
    );
    assert_eq!(text(&view, cx), "b\na\n");
    // `:!`（出力を知らせるだけ）は動かす
    keys(cx, ":!date<enter>");
    assert_eq!(host.commands(), ["date"]);
}

/// 読み取り専用で `:normal` の編集を止めたら、その行の残りのキーは打たない（`A` を止めたあとの `ye` で、
/// レジスタと OS のクリップボードを書き換えない）
#[gpui_kit::test]
fn read_only_stops_the_rest_of_a_normal_command(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    act(cx, ToggleReadOnly);
    set_clipboard(cx, "keep");
    keys(cx, ":norm Ayes<enter>");
    assert_eq!(text(&view, cx), "abc def\n");
    assert_eq!(crate::test_support::clipboard(cx).as_deref(), Some("keep"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 読み取り専用でも、Vim を通さない Shell の置き換え（開き直し）は通す
#[gpui_kit::test]
fn read_only_still_lets_the_file_be_reloaded(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |config| {
        config.keymap = zz_core::config::KeyStyle::Plain;
    });
    keys(cx, "x");
    act(cx, crate::actions::ToggleReadOnly);
    cx.update(|window, cx| view.update(cx, |view, cx| view.revert(window, cx)));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\n");
}
