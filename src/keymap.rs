//! キーの割り当て。
//!
//! ショートカットは macOS では Cmd、Linux では Ctrl を基本にする（`primary!`）。Linux で Cmd キーを
//! Ctrl 系に割り当て直して使う環境のため、Super でも受け、コピー / ペースト / カットは
//! `Ctrl-Insert` / `Shift-Insert` / `Shift-Delete` でも受ける。
//!
//! Vim のキーは Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）。
//! ここに書くのは、Vim を使っていてもいなくても効くアプリのショートカット。

use gpui_kit::{App, KeyBinding};

use crate::document_view::{
    AI_BAR_CONTEXT, COMMAND_LINE_CONTEXT, CancelCommandLine, FILTER_CONTEXT, FIND_BAR_CONTEXT,
    FindNext, FindPrevious, HideAi, HideFilter, HideFind, SelectNextOccurrence, ShowAi, ShowFilter,
    ShowFind, ShowReplace, TABLE_CONTEXT, ToggleInvisibles, ToggleLineNumbers, ToggleTable,
    ToggleWrap, UseSelectionForFind,
};

use crate::workspace::{
    CloseTab, NewTab, NextTab, OpenFile, OpenSettings, PreviousTab, Quit, RevealInFileManager,
    Save, SaveAs, SelectLastTab, SelectTab1, SelectTab2, SelectTab3, SelectTab4, SelectTab5,
    SelectTab6, SelectTab7, SelectTab8, ToggleFileFinder, TogglePalette, TogglePin, ToggleVim,
};

/// macOS では Cmd、Linux では Ctrl を付けたキー
macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// 主な修飾キーを付けた割り当て。Linux では Ctrl に加えて Super（Cmd キー）でも受ける
/// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）
macro_rules! primary_bindings {
    ($key:literal, $action:expr, $context:expr) => {{
        // あとに足したほうが表示（パレットのキーの欄）に使われるので、Super を先に足す
        let mut bindings = Vec::new();
        if cfg!(target_os = "linux") {
            bindings.push(KeyBinding::new(concat!("super-", $key), $action, $context));
        }
        bindings.push(KeyBinding::new(primary!($key), $action, $context));
        bindings
    }};
}

/// 表示の切り替えに使う修飾キーを付けたキー（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）
macro_rules! toggle {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("ctrl-cmd-", $key)
        } else {
            concat!("ctrl-alt-", $key)
        }
    };
}

/// 置換バーを開くキー（macOS は Cmd-Option-F、Linux は Ctrl-H）
const REPLACE: &str = if cfg!(target_os = "macos") {
    "cmd-alt-f"
} else {
    "ctrl-h"
};

/// コピー・貼り付け・カットのキー。エディタにフォーカスがないとき（Vim の Normal・Visual など）にも届くよう、
/// 文脈なしにも割り当てる
fn bind_clipboard_keys(cx: &mut App) {
    use gpui_kit::base::input::{Copy, Cut, Paste};
    // Cmd-C / V / X を Ctrl-Insert / Shift-Insert / Shift-Delete に割り当て直して使う環境向け
    for context in [None, Some("Input")] {
        cx.bind_keys([
            KeyBinding::new("ctrl-insert", Copy, context),
            KeyBinding::new("shift-insert", Paste, context),
            KeyBinding::new("shift-delete", Cut, context),
        ]);
    }
    // macOS の Cmd-C / X / V も、エディタコンポーネントは自分の文脈（`Input`）にしか割り当てないので、
    // 文脈なしにも割り当てる（Vim は Cmd 付きのキーを取らない。Linux の Ctrl-C などは Vim のキーなので割り当てない）
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("cmd-v", Paste, None),
            KeyBinding::new("cmd-x", Cut, None),
        ]);
    }
}

/// 一覧（コマンドパレット・ファイルの検索・テーマ・メニュー）で Ctrl-N / Ctrl-P で上下に選ぶ。
/// 入力欄（文脈 `Input`）にフォーカスがあっても届くよう、その中の文脈にも割り当てる
fn bind_list_keys(cx: &mut App) {
    use gpui_kit::base::actions::{SelectDown, SelectUp};
    for context in [
        "Command",
        "Command > Input",
        "List",
        "List > Input",
        "PopupMenu",
    ] {
        cx.bind_keys([
            KeyBinding::new("ctrl-n", SelectDown, Some(context)),
            KeyBinding::new("ctrl-p", SelectUp, Some(context)),
        ]);
    }
}

/// アプリのショートカットをすべて割り当てる（起動のはじめに 1 度。画面を出さないテストでも呼ぶ）
pub fn bind(cx: &mut App) {
    cx.bind_keys(
        [
            primary_bindings!("q", Quit, None),
            primary_bindings!(",", OpenSettings, None),
            primary_bindings!("t", NewTab, None),
            primary_bindings!("w", CloseTab, None),
            primary_bindings!("s", Save, None),
            primary_bindings!("shift-s", SaveAs, None),
            primary_bindings!("o", OpenFile, None),
            primary_bindings!("shift-p", TogglePalette, None),
            primary_bindings!("p", ToggleFileFinder, None),
            primary_bindings!("shift-]", NextTab, None),
            primary_bindings!("shift-[", PreviousTab, None),
            vec![KeyBinding::new("ctrl-tab", NextTab, None)],
            vec![KeyBinding::new("ctrl-shift-tab", PreviousTab, None)],
            // Cmd-K（Linux は Ctrl-K）は AI に使うので、ピン留めは同じ前置きの 2 打鍵にしない
            // （前置きが重なると、Cmd-K だけのときに次のキーを待って遅れる）
            primary_bindings!("alt-p", TogglePin, None),
            primary_bindings!("alt-r", RevealInFileManager, None),
            vec![KeyBinding::new(toggle!("v"), ToggleVim, None)],
            vec![KeyBinding::new(toggle!("w"), ToggleWrap, None)],
            vec![KeyBinding::new(toggle!("l"), ToggleLineNumbers, None)],
            vec![KeyBinding::new(toggle!("i"), ToggleInvisibles, None)],
            vec![KeyBinding::new(toggle!("t"), ToggleTable, None)],
            primary_bindings!("1", SelectTab1, None),
            primary_bindings!("2", SelectTab2, None),
            primary_bindings!("3", SelectTab3, None),
            primary_bindings!("4", SelectTab4, None),
            primary_bindings!("5", SelectTab5, None),
            primary_bindings!("6", SelectTab6, None),
            primary_bindings!("7", SelectTab7, None),
            primary_bindings!("8", SelectTab8, None),
            primary_bindings!("9", SelectLastTab, None),
        ]
        .into_iter()
        .flatten(),
    );
    // エディタコンポーネントにも検索（文脈 `Input`）があるので、同じ文脈にも割り当てて、こちらを優先させる
    for context in [None, Some("Input")] {
        cx.bind_keys(
            [
                primary_bindings!("f", ShowFind, context),
                vec![KeyBinding::new(REPLACE, ShowReplace, context)],
                primary_bindings!("g", FindNext, context),
                primary_bindings!("shift-g", FindPrevious, context),
                primary_bindings!("e", UseSelectionForFind, context),
                primary_bindings!("k", ShowAi, context),
                primary_bindings!("d", SelectNextOccurrence, context),
                // 表表示の絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
                primary_bindings!("shift-f", ShowFilter, context),
            ]
            .into_iter()
            .flatten(),
        );
    }
    bind_list_keys(cx);
    bind_clipboard_keys(cx);
    // 表表示（CSV / TSV）では、セルを書いているとき以外はエディタコンポーネントにフォーカスがないので、
    // エディタコンポーネントのショートカットが効かない。メニューバーのない環境でも使えるよう、ここで割り当てる
    {
        use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
        let table = Some(TABLE_CONTEXT);
        cx.bind_keys([
            KeyBinding::new(primary!("c"), Copy, table),
            KeyBinding::new(primary!("x"), Cut, table),
            KeyBinding::new(primary!("v"), Paste, table),
            KeyBinding::new(primary!("a"), SelectAll, table),
            KeyBinding::new(primary!("z"), Undo, table),
            KeyBinding::new(primary!("shift-z"), Redo, table),
        ]);
    }
    // macOS の文字入力で使える Emacs 風のキー（エディタコンポーネントが持つ Ctrl-A / Ctrl-E のほか）。
    // Linux の Ctrl は Cmd の代わりのショートカットに使うので割り当てない
    if cfg!(target_os = "macos") {
        use gpui_kit::base::input::{
            Backspace, Delete, DeleteToEndOfLine, MoveDown, MoveLeft, MoveRight, MoveUp,
        };
        let input = Some("Input");
        cx.bind_keys([
            KeyBinding::new("ctrl-k", DeleteToEndOfLine, input),
            KeyBinding::new("ctrl-d", Delete, input),
            KeyBinding::new("ctrl-h", Backspace, input),
            KeyBinding::new("ctrl-f", MoveRight, input),
            KeyBinding::new("ctrl-b", MoveLeft, input),
            KeyBinding::new("ctrl-n", MoveDown, input),
            KeyBinding::new("ctrl-p", MoveUp, input),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("escape", HideFind, Some(FIND_BAR_CONTEXT)),
        KeyBinding::new("escape", HideFilter, Some(FILTER_CONTEXT)),
        KeyBinding::new("escape", HideAi, Some(AI_BAR_CONTEXT)),
    ]);
    cx.bind_keys([
        KeyBinding::new("escape", CancelCommandLine, Some(COMMAND_LINE_CONTEXT)),
        KeyBinding::new("ctrl-[", CancelCommandLine, Some(COMMAND_LINE_CONTEXT)),
    ]);
}
