//! パレットの「シェルコマンドを入れる」（`zz: install shell command`）。
//!
//! リンクの置き方（macOS の `/usr/local/bin/zz`・管理者の権限・Linux は何もしない）は `crate::zz_command` のテストが
//! 一時フォルダで確かめる。ここでは、パレットか Action でコマンドを送ると外界（`MemoryHost`）に 1 回だけ頼み、
//! 返った結果ごとの知らせ（入れた・もう入っている・パッケージが入れている・入れられない）が今の知らせの口から出ること
//! （管理者のパスワードのダイアログを取り消したら何も出ないこと）
//! （ログはひな形だけで、パスは `trace` の行にだけ出る）と、パレットに項目があり、キーもメニューもないこと、使用回数に
//! 1 回入ることを確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::usage::{UsageSection, UsageTotals};
use zz_core::command::CommandId;
use zz_core::message;

use super::{act, input, last_notice, open_with, press, session, untitled, with_vim};
use crate::actions::{InstallShellCommand, ToggleCommandPalette};
use crate::host::memory::{MemoryHost, USAGE_TODAY};
use crate::palette_entries::{PaletteGroupScope, entries};
use crate::test_support::{LogLine, capture_log};
use crate::workspace::Workspace;
use crate::zz_command::{Installed, NotInstalled};

/// 置く所（テストでは本物には置かない。`MemoryHost` が返すだけ）
const LINK: &str = "/usr/local/bin/zz";

/// `result` を返す外界で、無題のタブ 1 つのウインドウを出す
fn open_returning(
    cx: &mut TestAppContext,
    result: Result<Installed, NotInstalled>,
) -> (Arc<MemoryHost>, Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    host.set_zz_command(result);
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    (host, workspace, cx)
}

/// パレットで `zz: install shell command` を走らせる
fn install_from_palette(cx: &mut VisualTestContext) {
    act(cx, ToggleCommandPalette);
    input(cx, "zz: install shell command");
    press(cx, "enter");
}

/// 知らせの行（`notice.` で始まる行。細かさと本文）
fn notice_lines(lines: &[LogLine]) -> Vec<(log::Level, &str)> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("notice."))
        .map(|line| (line.level, line.text.as_str()))
        .collect()
}

/// 貯めた使用回数のうち、このコマンドの分
fn counted(cx: &mut VisualTestContext) -> u64 {
    cx.update(|_, cx| {
        let tally = crate::usage::tally(cx);
        let mut totals = UsageTotals::default();
        if let Some(taken) = tally.take() {
            totals.merge(&taken.delta(), USAGE_TODAY);
            tally.put_back(taken);
        }
        totals.count(UsageSection::App, CommandId::InstallShellCommand.as_str())
    })
}

/// パレットに `zz: install shell command`（名前は「シェルコマンドを入れる」でも探せる）があり、文書のタブでも
/// 差分のタブでも並ぶ。キー・メニュー・右クリックメニューはない
#[test]
fn the_palette_lists_the_command_without_keys_or_menus() {
    for scope in [
        PaletteGroupScope::Document { others: &[] },
        PaletteGroupScope::Diff,
    ] {
        let listed: Vec<_> = entries(scope)
            .into_iter()
            .filter(|entry| entry.id == Some(CommandId::InstallShellCommand))
            .collect();
        assert_eq!(listed.len(), 1, "{scope:?}");
        let entry = &listed[0];
        assert_eq!(entry.name, "zz: install shell command");
        assert_eq!(entry.label, "Install Shell Command");
        assert!(entry.keywords.contains(&"シェルコマンドを入れる"));
        assert!(entry.keywords.contains(&"cli path terminal"));
    }
    let commands = crate::registry::commands();
    let row = commands
        .iter()
        .find(|command| command.id == CommandId::InstallShellCommand)
        .expect("the command is in the table");
    assert!(row.keys.is_empty());
    assert!(row.menu.is_none() && row.tab_menu.is_none());
    assert!(row.body_menu.is_none() && row.table_menu.is_none());
}

/// 入れたら、置いた所を知らせる（ログはひな形だけで、パスは `trace` の行に）。外界には 1 回だけ頼み、使用回数に
/// 1 回入る
#[gpui_kit::test]
fn installing_tells_where_the_link_is(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_returning(cx, Ok(Installed::Linked(PathBuf::from(LINK))));
    let lines = capture_log(|| install_from_palette(cx));
    assert_eq!(host.zz_command_installs(), 1);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Installed the zz command: /usr/local/bin/zz")
    );
    assert_eq!(
        notice_lines(&lines),
        [
            (
                log::Level::Debug,
                r#"notice.shown kind=info template="Installed the zz command: {}""#
            ),
            (
                log::Level::Trace,
                r#"notice.shown kind=info text="Installed the zz command: /usr/local/bin/zz""#
            ),
        ]
    );
    assert_eq!(counted(cx), 1);
}

/// 同じ先へのリンクがもうあれば、入っていると知らせる（Action で送っても同じ受け口）
#[gpui_kit::test]
fn an_existing_link_is_told_as_already_installed(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_returning(cx, Ok(Installed::Already(PathBuf::from(LINK))));
    act(cx, InstallShellCommand);
    assert_eq!(host.zz_command_installs(), 1);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The zz command is already installed: /usr/local/bin/zz")
    );
    act(cx, InstallShellCommand);
    assert_eq!(host.zz_command_installs(), 2);
}

/// Linux では何も入れず、パッケージが入れていると知らせる
#[gpui_kit::test]
fn the_package_installs_it_on_linux(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_returning(cx, Ok(Installed::ByPackage));
    install_from_palette(cx);
    assert_eq!(host.zz_command_installs(), 1);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The zz command is installed by the package")
    );
}

/// 入れられなければ、外界が返した文をエラーとして知らせる（`warn` の行はひな形だけ）
#[gpui_kit::test]
fn a_failure_is_told_as_an_error(cx: &mut TestAppContext) {
    let refused = message!("Cannot install the zz command: {}", LINK);
    let (host, workspace, cx) = open_returning(cx, Err(NotInstalled::Failed(refused)));
    let lines = capture_log(|| install_from_palette(cx));
    assert_eq!(host.zz_command_installs(), 1);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot install the zz command: /usr/local/bin/zz")
    );
    let shown: Vec<_> = notice_lines(&lines)
        .into_iter()
        .filter(|(level, _)| *level != log::Level::Trace)
        .collect();
    assert_eq!(
        shown,
        [(
            log::Level::Warn,
            r#"notice.shown kind=error template="Cannot install the zz command: {}""#
        )]
    );
}

/// 管理者のパスワードのダイアログを取り消したら、何も知らせない（知らせの行も出ない）
#[gpui_kit::test]
fn canceling_the_administrator_dialog_tells_nothing(cx: &mut TestAppContext) {
    let (host, workspace, cx) = open_returning(cx, Err(NotInstalled::Canceled));
    let lines = capture_log(|| install_from_palette(cx));
    assert_eq!(host.zz_command_installs(), 1);
    assert_eq!(last_notice(&workspace, cx), None);
    assert_eq!(notice_lines(&lines), []);
}
