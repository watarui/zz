//! `:!コマンド`（出力をステータスバーに出す）と `:{範囲}!コマンド`（範囲の行をコマンドに通し、出力で置き換える）。
//! 外部コマンドを動かし始めた・終わったことのログの行も確かめる

use gpui_kit::{EntityInputHandler as _, TestAppContext};
use zz_core::vim::ModeKind;

use super::super::super::testing::summary;
use super::super::{ime, mode, text};
use super::{
    BLOCKED, ReadOnlyEntry, TEXT_CHANGED, check_read_only, composing, cursor, error, finish_first,
    info, notice, open,
};
use crate::actions::ToggleReadOnly;
use crate::external_command::CommandFailure;
use crate::test_support::{LogLine, act, capture_log, keys};

// MARK: `:!`

#[gpui_kit::test]
fn bang_runs_the_command_and_shows_its_output_on_one_line(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "abc\n");
    keys(cx, ":!ls<enter>");
    assert_eq!(host.commands(), ["ls"]);
    assert_eq!(notice(&tab, cx), Some(info("Running: ls")));
    assert!(host.finish_command(0, Ok("a.txt\nb.txt\n".to_string())));
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), Some(info("a.txt ⏎ b.txt")));
    assert_eq!(text(&tab, cx), "abc\n");
}

#[gpui_kit::test]
fn bang_with_no_output_says_so(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "abc\n");
    keys(cx, ":!true<enter>");
    assert!(host.finish_command(0, Ok(String::new())));
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), Some(info("(no output)")));
}

#[gpui_kit::test]
fn bang_reports_a_failed_command_as_an_error(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "abc\n");
    keys(cx, ":!false<enter>");
    assert!(host.finish_command(0, Err(CommandFailure::new("exit status: 1", Some(1)))));
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), Some(error("false: exit status: 1")));
}

// MARK: `:{範囲}!`

#[gpui_kit::test]
fn filter_replaces_the_lines_with_the_command_output(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "b\na\nc\n");
    keys(cx, "G:%!sort<enter>");
    assert_eq!(host.commands(), ["sort"]);
    assert_eq!(host.command_input(0).as_deref(), Some("b\na\nc\n"));
    assert!(host.finish_command(0, Ok("a\nb\nc\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "a\nb\nc\n");
    assert_eq!(cursor(&tab, cx), 0, "置き換えた範囲の先頭へ");
}

#[gpui_kit::test]
fn filter_on_some_lines_leaves_the_other_lines(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "z\nb\na\nc\n");
    keys(cx, ":2,3!sort<enter>");
    assert_eq!(host.command_input(0).as_deref(), Some("b\na\n"));
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "z\na\nb\nc\n");
    assert_eq!(cursor(&tab, cx), 2);
}

/// Visual モードから開いた `:` は入力欄に `'<,'>` を入れて開くので、続けて打った `!sort -r` は選んだ行だけを
/// コマンドに通して置き換える（`:'<,'>!sort -r`。カーソルは置き換えた範囲の先頭。Neovim 0.13 と同じ）
#[gpui_kit::test]
fn filter_from_visual_mode_replaces_the_selected_lines(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "a\nb\nc\n");
    keys(cx, "jVj:");
    assert_eq!(notice(&tab, cx), Some(info(":'<,'>")));
    keys(cx, "!sort -r<enter>");
    assert_eq!(host.commands(), ["sort -r"]);
    assert_eq!(host.command_input(0).as_deref(), Some("b\nc\n"));
    assert!(host.finish_command(0, Ok("c\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "a\nc\nb\n");
    assert_eq!(cursor(&tab, cx), 2, "置き換えた範囲の先頭へ");
}

/// 入力と同じ中身を返したフィルタも、やり直せる段を捨てる（Neovim は何も変えなくても段を作り、やり直せる段を
/// 捨てる。zz は段を作らない）
#[gpui_kit::test]
fn filter_that_changes_nothing_drops_the_steps_to_redo(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "ba\nc\n");
    keys(cx, "xu:%!cat<enter>");
    assert!(host.finish_command(0, Ok("ba\nc\n".to_string())));
    cx.run_until_parked();
    keys(cx, "<c-r>");
    assert_eq!(text(&tab, cx), "ba\nc\n");
}

/// 待っている間に読み取り専用にしたら、入力と同じ中身を返したフィルタも、ほかの出力のときと同じく止めたと知らせ、
/// やり直せる段を捨てず、カーソルも動かさない
#[gpui_kit::test]
fn filter_that_changes_nothing_after_turning_read_only_while_waiting_keeps_the_steps_to_redo(
    cx: &mut TestAppContext,
) {
    let (host, tab, cx) = open(cx, "c\nba\n");
    keys(cx, "jxu:1!cat<enter>");
    act(cx, ToggleReadOnly);
    assert!(host.finish_command(0, Ok("c\n".to_string())));
    cx.run_until_parked();
    assert_eq!(
        notice(&tab, cx),
        Some(error("Cannot edit: the tab is read-only")),
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
    act(cx, ToggleReadOnly);
    keys(cx, "<c-r>");
    assert_eq!(text(&tab, cx), "c\na\n");
}

/// 出力の末尾に改行がなくても、次の行とつながらない
#[gpui_kit::test]
fn filter_output_without_a_final_newline_keeps_the_next_line_apart(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "b\na\nc\n");
    keys(cx, ":1,2!head -1<enter>");
    assert!(host.finish_command(0, Ok("b".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "b\nc\n");
}

/// 待っている間にその行を書き換えたら、出力は当てない（書いたものを消さない）
#[gpui_kit::test]
fn filter_is_not_applied_when_the_lines_changed_while_waiting(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "b\na\n");
    keys(cx, ":%!sort<enter>");
    keys(cx, "x");
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "\na\n");
    assert_eq!(notice(&tab, cx), Some(error(TEXT_CHANGED)));
}

/// Insert モードで打っている途中に出力が届いても、出力は打った分とも、そのあとで打つ分とも別の段。カーソルは
/// 打っている所のまま（出力の頭へ動かさない）
#[gpui_kit::test]
fn filter_output_arriving_while_typing_is_an_undo_step_of_its_own(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "b\nz\n");
    keys(cx, ":1!sort<enter>jAabc");
    assert!(host.finish_command(0, Ok("a\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "a\nzabc\n");
    keys(cx, "x<esc>");
    assert_eq!(text(&tab, cx), "a\nzabcx\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "a\nzabc\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "b\nzabc\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "b\nz\n");
}

// MARK: 日本語入力で変換している途中

/// `:{範囲}!` の出力も、変換している途中に届いたら当てない
#[gpui_kit::test]
fn filter_output_is_not_applied_while_composing(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "b\na\nc\n");
    keys(cx, ":1,2!sort<enter>");
    keys(cx, "GA");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "ね", None, window, cx);
    });
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "b\na\ncね\n");
    assert!(composing(&tab, cx));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "猫", window, cx);
    });
    keys(cx, "<esc>");
    assert_eq!(text(&tab, cx), "b\na\nc猫\n");
}

// MARK: ログの行

/// 外部コマンドの行のうち、`ex.external_` で始まる行（かかった時間は毎回違うので `ms=_` にそろえる）
fn external_lines(lines: &[LogLine]) -> Vec<(log::Level, String)> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("ex.external_"))
        .map(|line| {
            let text = line
                .text
                .split(' ')
                .map(|pair| {
                    if pair.starts_with("ms=") {
                        "ms=_"
                    } else {
                        pair
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            (line.level, text)
        })
        .collect()
}

/// 外部コマンドを動かし始めた（使い方と入力の大きさ）・終わった（成否・終了コード・かかった時間・出力の大きさ）を
/// 書く。成功は debug、失敗は warn。コマンドの文・入力・出力・失敗の文は書かない
#[gpui_kit::test]
fn external_commands_are_logged_without_their_text(cx: &mut TestAppContext) {
    use log::Level::{Debug, Warn};

    let (host, _tab, cx) = open(cx, "b\na\nc\n");
    let run = capture_log(|| {
        keys(cx, ":!echo ZZSECRET<enter>");
        assert!(host.finish_command(0, Ok("ZZSECRET\n".to_string())));
        cx.run_until_parked();
    });
    assert_eq!(
        external_lines(&run),
        [
            (
                Debug,
                "ex.external_started kind=run input_bytes=0".to_string()
            ),
            (
                Debug,
                "ex.external_finished ok=true code=0 ms=_ output_bytes=9".to_string()
            ),
        ]
    );
    let filter = capture_log(|| {
        keys(cx, ":%!sort -ZZSECRET<enter>");
        assert!(host.finish_command(
            1,
            Err(CommandFailure::new(
                "sort: invalid option ZZSECRET",
                Some(2)
            ))
        ));
        cx.run_until_parked();
    });
    assert_eq!(
        external_lines(&filter),
        [
            (
                Debug,
                "ex.external_started kind=filter input_bytes=6".to_string()
            ),
            (
                Warn,
                "ex.external_finished ok=false code=2 ms=_".to_string()
            ),
        ]
    );
    // 動かせなかった・シグナルで止まったなど、終了コードがない失敗は `code=none`
    let read = capture_log(|| {
        keys(cx, ":r !ZZSECRET<enter>");
        assert!(host.finish_command(2, Err(CommandFailure::new("Cannot start ZZSECRET", None))));
        cx.run_until_parked();
    });
    assert_eq!(
        external_lines(&read),
        [
            (
                Debug,
                "ex.external_started kind=read input_bytes=0".to_string()
            ),
            (
                Warn,
                "ex.external_finished ok=false code=none ms=_".to_string()
            ),
        ]
    );
    for line in run.iter().chain(&filter).chain(&read) {
        if line.text.starts_with("ex.external_") {
            assert!(!line.text.contains("ZZSECRET"), "{line:?}");
        }
    }
}

// MARK: 読み取り専用

#[gpui_kit::test]
fn read_only_blocks_filtering_a_range_through_a_command(cx: &mut TestAppContext) {
    check_read_only(
        cx,
        &ReadOnlyEntry {
            before: |_, _| {},
            after: |host, cx| {
                keys(cx, ":%!tr a-z A-Z<enter>");
                finish_first(host, cx, "CAT CAT\n");
            },
        },
    );
}

/// 外部コマンドを待っている間に読み取り専用にした: 結果を当てない
#[gpui_kit::test]
fn read_only_blocks_a_filtered_range_that_arrives_later(cx: &mut TestAppContext) {
    check_read_only(
        cx,
        &ReadOnlyEntry {
            before: |_, cx| keys(cx, ":%!tr a-z A-Z<enter>"),
            after: |host, cx| finish_first(host, cx, "CAT CAT\n"),
        },
    );
}

/// 読み取り専用なら、`:r !` と `:{範囲}!` は外部コマンドを動かさない（止めて知らせ、コマンドラインは閉じて Normal
/// モードに戻る）。`:!`（出力を知らせるだけ）は動かす
#[gpui_kit::test]
fn read_only_runs_only_the_commands_that_do_not_edit(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "b\na\n");
    act(cx, ToggleReadOnly);
    keys(cx, ":%!sort<enter>");
    assert_eq!(notice(&tab, cx), Some(error(BLOCKED)));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, ":r !date<enter>");
    assert_eq!(
        host.commands(),
        Vec::<String>::new(),
        "外部コマンドを動かさない"
    );
    assert_eq!(text(&tab, cx), "b\na\n");
    keys(cx, ":!date<enter>");
    assert_eq!(host.commands(), ["date"]);
}
