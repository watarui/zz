//! キーの割り当て。
//!
//! 「表（データ）」と「GPUI に渡す解釈」に分ける。
//! - 表（[`table`]）: どのキーで・どの Action を・どの文脈で受けるか。キーは OS に依らない書き方（[`Keys`]）で書く
//! - 解釈（[`keystrokes`] と [`key_bindings`]）: 書き方をその OS のキーにして、GPUI の `KeyBinding` にする
//!
//! 表は割り当てる順に並べる。GPUI は同じキーならあとに割り当てたものを優先し、パレットのキーの欄にも
//! あとのものを出す。macOS のメニューバーは逆に、アクションの割り当てのうち文脈なしの先のものを項目の横に出す。
//! どちらも順に意味がある。
//!
//! ショートカットは macOS では Cmd、Linux では Ctrl を基本にする（[`Keys::Primary`]）。Linux で Cmd キーを
//! Ctrl 系に割り当て直して使う環境のため、Super でも受け（[`Keys::PrimaryOrSuper`]）、コピー / ペースト / カットは
//! `Ctrl-Insert` / `Shift-Insert` / `Shift-Delete` でも受ける。
//!
//! Vim のキーは Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）。
//! ここに書くのは、Vim を使っていてもいなくても効くアプリのショートカット。

use std::rc::Rc;

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate};

use crate::actions::{
    CloseTab, NewTab, NextTab, OpenFile, OpenSettings, PreviousTab, Quit, ReopenClosedTab,
    RevealInFileManager, Save, SaveAs, SelectLastTab, SelectTab1, SelectTab2, SelectTab3,
    SelectTab4, SelectTab5, SelectTab6, SelectTab7, SelectTab8, ToggleFileFinder, TogglePalette,
    TogglePin, ToggleVim,
};
use crate::document_view::{
    AI_BAR_CONTEXT, COMMAND_LINE_CONTEXT, CancelCommandLine, FILTER_CONTEXT, FIND_BAR_CONTEXT,
    FindNext, FindPrevious, FocusNextFindField, FocusPreviousFindField, HideAi, HideFilter,
    HideFind, HideSort, SORT_CONTEXT, SelectNextOccurrence, ShowAi, ShowFilter, ShowFind,
    ShowReplace, TABLE_CONTEXT, ToggleInvisibles, ToggleLineNumbers, ToggleTable, ToggleWrap,
    UseSelectionForFind,
};

// 表を短く書くため、書き方の名前をそのまま使う
use Keys::{Exact, MacOs, PerOs, Primary, PrimaryOrSuper, Toggle};

/// キーの書き方（OS に依らない）。その OS のキーにするのは [`keystrokes`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keys {
    /// どの OS でもこのキー
    Exact(&'static str),
    /// macOS では Cmd、Linux では Ctrl を付ける
    Primary(&'static str),
    /// [`Keys::Primary`] に加えて、Linux では Super（Cmd キー）でも受ける
    /// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）
    PrimaryOrSuper(&'static str),
    /// 表示の切り替えに使う修飾キー（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）を付ける
    Toggle(&'static str),
    /// macOS と Linux で違うキー
    PerOs {
        macos: &'static str,
        linux: &'static str,
    },
    /// macOS だけで受けるキー
    MacOs(&'static str),
}

/// キーの割り当てを決める OS
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Os {
    MacOs,
    Linux,
}

impl Os {
    /// 動いている OS（Windows は対象外なので、macOS でなければ Linux として割り当てる）
    const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::MacOs
    } else {
        Self::Linux
    };
}

/// 同じ文脈に割り当てる組
struct Group {
    /// 割り当てる文脈（`None` は文脈なし）。文脈ごとに、組の割り当てを上から順に足す
    contexts: &'static [Option<&'static str>],
    bindings: Vec<(Keys, Box<dyn Action>)>,
}

/// 割り当て 1 つ
fn on(keys: Keys, action: impl Action) -> (Keys, Box<dyn Action>) {
    (keys, Box::new(action))
}

/// エディタコンポーネントの文字入力の文脈
const INPUT: Option<&str> = Some("Input");

/// キーの割り当ての表（割り当てる順）
fn table() -> Vec<Group> {
    let mut table = vec![
        app_keys(),
        bar_keys(),
        find_field_keys(),
        list_keys(),
        // macOS のメニューバーは、文脈なしの割り当てのうち先のものを項目の横に出すので、Cmd-C などを先にする
        macos_clipboard_keys(),
        clipboard_keys(),
        sheet_keys(),
        macos_emacs_keys(),
    ];
    table.extend(closing_keys());
    table
}

/// アプリのショートカット
fn app_keys() -> Group {
    Group {
        contexts: &[None],
        bindings: vec![
            on(PrimaryOrSuper("q"), Quit),
            on(PrimaryOrSuper(","), OpenSettings),
            on(PrimaryOrSuper("t"), NewTab),
            on(PrimaryOrSuper("shift-t"), ReopenClosedTab),
            on(PrimaryOrSuper("w"), CloseTab),
            on(PrimaryOrSuper("s"), Save),
            on(PrimaryOrSuper("shift-s"), SaveAs),
            on(PrimaryOrSuper("o"), OpenFile),
            on(PrimaryOrSuper("shift-p"), TogglePalette),
            on(PrimaryOrSuper("p"), ToggleFileFinder),
            on(PrimaryOrSuper("shift-]"), NextTab),
            on(PrimaryOrSuper("shift-["), PreviousTab),
            on(Exact("ctrl-tab"), NextTab),
            on(Exact("ctrl-shift-tab"), PreviousTab),
            // Cmd-K（Linux は Ctrl-K）は AI に使うので、ピン留めは同じ前置きの 2 打鍵にしない
            // （前置きが重なると、Cmd-K だけのときに次のキーを待って遅れる）
            on(PrimaryOrSuper("alt-p"), TogglePin),
            on(PrimaryOrSuper("alt-r"), RevealInFileManager),
            on(Toggle("v"), ToggleVim),
            on(Toggle("w"), ToggleWrap),
            on(Toggle("l"), ToggleLineNumbers),
            on(Toggle("i"), ToggleInvisibles),
            on(Toggle("t"), ToggleTable),
            on(PrimaryOrSuper("1"), SelectTab1),
            on(PrimaryOrSuper("2"), SelectTab2),
            on(PrimaryOrSuper("3"), SelectTab3),
            on(PrimaryOrSuper("4"), SelectTab4),
            on(PrimaryOrSuper("5"), SelectTab5),
            on(PrimaryOrSuper("6"), SelectTab6),
            on(PrimaryOrSuper("7"), SelectTab7),
            on(PrimaryOrSuper("8"), SelectTab8),
            on(PrimaryOrSuper("9"), SelectLastTab),
        ],
    }
}

/// 検索バー・AI バーなど。エディタコンポーネントにも検索（文脈 `Input`）があるので、
/// 同じ文脈にも割り当てて、こちらを優先させる
fn bar_keys() -> Group {
    Group {
        contexts: &[None, INPUT],
        bindings: vec![
            on(PrimaryOrSuper("f"), ShowFind),
            // 置換バー（macOS は Cmd-Option-F、Linux は Ctrl-H）
            on(
                PerOs {
                    macos: "cmd-alt-f",
                    linux: "ctrl-h",
                },
                ShowReplace,
            ),
            on(PrimaryOrSuper("g"), FindNext),
            on(PrimaryOrSuper("shift-g"), FindPrevious),
            on(PrimaryOrSuper("e"), UseSelectionForFind),
            on(PrimaryOrSuper("k"), ShowAi),
            on(PrimaryOrSuper("d"), SelectNextOccurrence),
            // 表表示の絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
            on(PrimaryOrSuper("shift-f"), ShowFilter),
        ],
    }
}

/// 検索・置換バーの入力欄で Tab / Shift-Tab: 検索の欄と置換の欄の間をめぐる（置換の欄がなければ何もしない）。
/// エディタコンポーネントが入力欄（文脈 `Input`）に割り当てる Tab（字下げ）と、ウインドウの Tab（フォーカスを
/// 次へ）より先に受ける
fn find_field_keys() -> Group {
    Group {
        contexts: &[Some("FindBar > Input")],
        bindings: vec![
            on(Exact("tab"), FocusNextFindField),
            on(Exact("shift-tab"), FocusPreviousFindField),
        ],
    }
}

/// 一覧（コマンドパレット・ファイルの検索・テーマ・メニュー）で Ctrl-N / Ctrl-P で上下に選ぶ。
/// 入力欄（文脈 `Input`）にフォーカスがあっても届くよう、その中の文脈にも割り当てる
fn list_keys() -> Group {
    use gpui_kit::base::actions::{SelectDown, SelectUp};
    Group {
        contexts: &[
            Some("Command"),
            Some("Command > Input"),
            Some("List"),
            Some("List > Input"),
            Some("PopupMenu"),
        ],
        bindings: vec![
            on(Exact("ctrl-n"), SelectDown),
            on(Exact("ctrl-p"), SelectUp),
        ],
    }
}

/// コピー・貼り付け・カット。エディタにフォーカスがないとき（Vim の Normal・Visual など）にも届くよう、
/// 文脈なしにも割り当てる。Cmd-C / V / X を Ctrl-Insert / Shift-Insert / Shift-Delete に
/// 割り当て直して使う環境向け
fn clipboard_keys() -> Group {
    use gpui_kit::base::input::{Copy, Cut, Paste};
    Group {
        contexts: &[None, INPUT],
        bindings: vec![
            on(Exact("ctrl-insert"), Copy),
            on(Exact("shift-insert"), Paste),
            on(Exact("shift-delete"), Cut),
        ],
    }
}

/// macOS の Cmd-C / X / V も、エディタコンポーネントは自分の文脈（`Input`）にしか割り当てないので、
/// 文脈なしにも割り当てる（Vim は Cmd 付きのキーを取らない。Linux の Ctrl-C などは Vim のキーなので割り当てない）
fn macos_clipboard_keys() -> Group {
    use gpui_kit::base::input::{Copy, Cut, Paste};
    Group {
        contexts: &[None],
        bindings: vec![
            on(MacOs("cmd-c"), Copy),
            on(MacOs("cmd-v"), Paste),
            on(MacOs("cmd-x"), Cut),
        ],
    }
}

/// 表表示（CSV / TSV）では、セルを書いているとき以外はエディタコンポーネントにフォーカスがないので、
/// エディタコンポーネントのショートカットが効かない。メニューバーのない環境でも使えるよう、ここで割り当てる
fn sheet_keys() -> Group {
    use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    Group {
        contexts: &[Some(TABLE_CONTEXT)],
        bindings: vec![
            on(Primary("c"), Copy),
            on(Primary("x"), Cut),
            on(Primary("v"), Paste),
            on(Primary("a"), SelectAll),
            on(Primary("z"), Undo),
            on(Primary("shift-z"), Redo),
        ],
    }
}

/// macOS の文字入力で使える Emacs 風のキー（エディタコンポーネントが持つ Ctrl-A / Ctrl-E のほか）。
/// Linux の Ctrl は Cmd の代わりのショートカットに使うので割り当てない
fn macos_emacs_keys() -> Group {
    use gpui_kit::base::input::{
        Backspace, Delete, DeleteToEndOfLine, MoveDown, MoveLeft, MoveRight, MoveUp,
    };
    Group {
        contexts: &[INPUT],
        bindings: vec![
            on(MacOs("ctrl-k"), DeleteToEndOfLine),
            on(MacOs("ctrl-d"), Delete),
            on(MacOs("ctrl-h"), Backspace),
            on(MacOs("ctrl-f"), MoveRight),
            on(MacOs("ctrl-b"), MoveLeft),
            on(MacOs("ctrl-n"), MoveDown),
            on(MacOs("ctrl-p"), MoveUp),
        ],
    }
}

/// バーとコマンドラインを閉じる
fn closing_keys() -> [Group; 5] {
    [
        Group {
            contexts: &[Some(FIND_BAR_CONTEXT)],
            bindings: vec![on(Exact("escape"), HideFind)],
        },
        Group {
            contexts: &[Some(FILTER_CONTEXT)],
            bindings: vec![on(Exact("escape"), HideFilter)],
        },
        Group {
            contexts: &[Some(SORT_CONTEXT)],
            bindings: vec![on(Exact("escape"), HideSort)],
        },
        Group {
            contexts: &[Some(AI_BAR_CONTEXT)],
            bindings: vec![on(Exact("escape"), HideAi)],
        },
        Group {
            contexts: &[Some(COMMAND_LINE_CONTEXT)],
            bindings: vec![
                on(Exact("escape"), CancelCommandLine),
                on(Exact("ctrl-["), CancelCommandLine),
            ],
        },
    ]
}

/// 書き方を、その OS で受けるキーの並びにする（空ならその OS では割り当てない）。
/// 並びの後ろのものほど優先され、パレットのキーの欄にも出る
fn keystrokes(keys: Keys, os: Os) -> Vec<String> {
    let primary = |key: &str| match os {
        Os::MacOs => format!("cmd-{key}"),
        Os::Linux => format!("ctrl-{key}"),
    };
    match (keys, os) {
        (Keys::Exact(key), _) | (Keys::MacOs(key), Os::MacOs) => vec![key.to_string()],
        (Keys::Primary(key), _) | (Keys::PrimaryOrSuper(key), Os::MacOs) => vec![primary(key)],
        // Super を先にする（あとのものが表示に使われるので、パレットには Ctrl を出す）
        (Keys::PrimaryOrSuper(key), Os::Linux) => vec![format!("super-{key}"), primary(key)],
        (Keys::Toggle(key), Os::MacOs) => vec![format!("ctrl-cmd-{key}")],
        (Keys::Toggle(key), Os::Linux) => vec![format!("ctrl-alt-{key}")],
        (Keys::PerOs { macos, .. }, Os::MacOs) => vec![macos.to_string()],
        (Keys::PerOs { linux, .. }, Os::Linux) => vec![linux.to_string()],
        (Keys::MacOs(_), Os::Linux) => Vec::new(),
    }
}

/// 表を、その OS で GPUI に渡す割り当て（表の順）にする。読めなかったもの（キーや文脈の書き間違い）は
/// 割り当てずに、理由を返す
fn key_bindings(table: &[Group], os: Os, cx: &App) -> (Vec<KeyBinding>, Vec<String>) {
    let mut bindings = Vec::new();
    let mut problems = Vec::new();
    for group in table {
        for &context in group.contexts {
            let predicate = match context.map(KeyBindingContextPredicate::parse).transpose() {
                Ok(predicate) => predicate.map(Rc::new),
                Err(error) => {
                    problems.push(format!("context {context:?}: {error}"));
                    continue;
                }
            };
            for (keys, action) in &group.bindings {
                for keystroke in keystrokes(*keys, os) {
                    match KeyBinding::load(
                        &keystroke,
                        action.boxed_clone(),
                        predicate.clone(),
                        false,
                        None,
                        cx,
                    ) {
                        Ok(binding) => bindings.push(binding),
                        Err(error) => problems.push(format!("{keystroke:?}: {error}")),
                    }
                }
            }
        }
    }
    (bindings, problems)
}

/// アプリのショートカットをすべて割り当てる（起動のはじめに 1 度。画面を出さないテストでも呼ぶ）
pub fn bind(cx: &mut App) {
    let (bindings, problems) = key_bindings(&table(), Os::CURRENT, cx);
    for problem in problems {
        log::error!("cannot bind a key: {problem}");
    }
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod listing_tests;

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[test]
    fn primary_is_cmd_on_macos_and_ctrl_on_linux() {
        assert_eq!(keystrokes(Keys::Primary("c"), Os::MacOs), ["cmd-c"]);
        assert_eq!(keystrokes(Keys::Primary("c"), Os::Linux), ["ctrl-c"]);
    }

    #[test]
    fn linux_also_takes_super_and_shows_ctrl() {
        assert_eq!(keystrokes(Keys::PrimaryOrSuper("s"), Os::MacOs), ["cmd-s"]);
        assert_eq!(
            keystrokes(Keys::PrimaryOrSuper("shift-s"), Os::Linux),
            ["super-shift-s", "ctrl-shift-s"],
            "あとのもの（Ctrl）がパレットに出る"
        );
    }

    #[test]
    fn toggles_use_ctrl_cmd_on_macos_and_ctrl_alt_on_linux() {
        assert_eq!(keystrokes(Keys::Toggle("v"), Os::MacOs), ["ctrl-cmd-v"]);
        assert_eq!(keystrokes(Keys::Toggle("v"), Os::Linux), ["ctrl-alt-v"]);
    }

    #[test]
    fn per_os_and_macos_only_keys() {
        let replace = Keys::PerOs {
            macos: "cmd-alt-f",
            linux: "ctrl-h",
        };
        assert_eq!(keystrokes(replace, Os::MacOs), ["cmd-alt-f"]);
        assert_eq!(keystrokes(replace, Os::Linux), ["ctrl-h"]);
        assert_eq!(keystrokes(Keys::MacOs("ctrl-k"), Os::MacOs), ["ctrl-k"]);
        assert_eq!(
            keystrokes(Keys::MacOs("ctrl-k"), Os::Linux),
            Vec::<String>::new()
        );
        assert_eq!(keystrokes(Keys::Exact("escape"), Os::Linux), ["escape"]);
    }

    /// macOS のメニューバーの項目の横に出るキー。gpui の macOS のメニューと同じく、アクションの割り当てを
    /// 割り当てた順に見て、文脈なしか、gpui が見る既定の文脈（`Workspace` `Pane` `Editor`）で効く最初のもの
    /// （gpui-component が先に割り当てるコピーなどは `Input` `Root` の文脈なので、この表の順で決まる）
    fn macos_menu_key(bindings: &[KeyBinding], action: &dyn Action) -> Option<String> {
        use gpui_kit::{KeyContext, OperatingSystem};
        let mut context = KeyContext::new_with_defaults(OperatingSystem::Mac);
        for name in ["Workspace", "Pane", "Editor"] {
            context.add(name);
        }
        let contexts = [context];
        bindings
            .iter()
            .filter(|binding| binding.action().partial_eq(action))
            .find(|binding| {
                binding
                    .predicate()
                    .is_none_or(|predicate| predicate.eval(&contexts))
            })
            .map(|binding| {
                let keys: Vec<String> = binding
                    .keystrokes()
                    .iter()
                    .map(|keystroke| keystroke.unparse(OperatingSystem::Mac))
                    .collect();
                keys.join(" ")
            })
    }

    /// 編集メニューのコピー・カット・貼り付けの横には、Linux 向けの Ctrl-Insert などではなく Cmd-C / X / V を出す
    #[gpui_kit::test]
    fn macos_edit_menu_shows_cmd_keys_for_the_clipboard(cx: &mut TestAppContext) {
        use gpui_kit::base::input::{Copy, Cut, Paste};
        cx.update(|cx| {
            let (bindings, _) = key_bindings(&table(), Os::MacOs, cx);
            let shown = |action: &dyn Action| macos_menu_key(&bindings, action);
            assert_eq!(shown(&Copy).as_deref(), Some("cmd-c"));
            assert_eq!(shown(&Cut).as_deref(), Some("cmd-x"));
            assert_eq!(shown(&Paste).as_deref(), Some("cmd-v"));
        });
    }

    /// 閉じたタブを開き直すキーは、macOS では Cmd-Shift-T、Linux では Ctrl-Shift-T（Super でも受ける）
    #[gpui_kit::test]
    fn reopen_closed_tab_is_primary_shift_t_on_both_oses(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let keys = |os: Os| -> Vec<String> {
                let written_for = match os {
                    Os::MacOs => gpui_kit::OperatingSystem::Mac,
                    Os::Linux => gpui_kit::OperatingSystem::Linux,
                };
                let (bindings, _) = key_bindings(&table(), os, cx);
                bindings
                    .iter()
                    .filter(|binding| binding.action().partial_eq(&ReopenClosedTab))
                    .flat_map(KeyBinding::keystrokes)
                    .map(|keystroke| keystroke.unparse(written_for))
                    .collect()
            };
            assert_eq!(keys(Os::MacOs), ["cmd-shift-t"]);
            assert_eq!(keys(Os::Linux), ["super-shift-t", "ctrl-shift-t"]);
        });
    }

    /// 表のキーと文脈に書き間違いがない（どちらの OS でも、すべて GPUI の割り当てになる）
    #[gpui_kit::test]
    fn every_entry_of_the_table_loads_on_both_oses(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for os in [Os::MacOs, Os::Linux] {
                let table = table();
                let expected: usize = table
                    .iter()
                    .map(|group| {
                        group.contexts.len()
                            * group
                                .bindings
                                .iter()
                                .map(|(keys, _)| keystrokes(*keys, os).len())
                                .sum::<usize>()
                    })
                    .sum();
                let (bindings, problems) = key_bindings(&table, os, cx);
                assert_eq!(problems, Vec::<String>::new(), "{os:?}");
                assert_eq!(bindings.len(), expected, "{os:?}");
            }
        });
    }
}
