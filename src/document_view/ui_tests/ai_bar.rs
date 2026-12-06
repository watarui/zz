//! AI のバー: 指示を頼む・書き換えを確認してから当てる・答えを見る・閉じて止める。
//!
//! コマンドは記憶だけの外界が受け、結果はテストが渡す。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{ask_ai, colored, open_in, text};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, primary};

/// AI のバーの今の段階
fn ai_stage(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> zz_core::app::ai::Stage {
    view.read_with(cx, |view, _| view.ai.bar.stage().clone())
}

/// 書き換えの返事は確認に出し、Cmd-Enter（Linux は Ctrl-Enter）で当てる
#[gpui_kit::test]
fn ai_rewrite_is_reviewed_then_applied(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\nb,2\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "uppercase");
    let commands = host.commands();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(commands[0].starts_with("claude -p"), "{commands:?}");
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(
        prompt.contains("uppercase") && prompt.contains("a,1"),
        "{prompt}"
    );
    assert!(matches!(ai_stage(&view, cx), Stage::Running { .. }));
    assert!(host.finish_command(0, Ok("<edit>\nA,1\nB,2\n</edit>".to_string())));
    cx.run_until_parked();
    assert!(matches!(ai_stage(&view, cx), Stage::Reviewing { .. }));
    // 当てるまではテキストは変わらない
    assert_eq!(text(&view, cx), "a,1\nb,2\n");
    cx.update(|window, cx| window.press(&primary("enter"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "A,1\nB,2\n");
}

/// 質問の答えはバーに出し、テキストは変えない
#[gpui_kit::test]
fn ai_answer_does_not_change_the_text(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\nb,2\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "how many rows?");
    assert!(host.finish_command(0, Ok("<answer>\n2 rows\n</answer>".to_string())));
    cx.run_until_parked();
    assert!(matches!(ai_stage(&view, cx), Stage::Answered(answer) if answer.contains("2 rows")));
    assert_eq!(text(&view, cx), "a,1\nb,2\n");
}

/// 待っている間にバーを閉じると取り消す（コマンドは止まり、あとから結果が来ても当たらない）
#[gpui_kit::test]
fn hiding_the_ai_bar_cancels_the_running_command(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "uppercase");
    act(cx, super::super::HideAi);
    assert_eq!(ai_stage(&view, cx), Stage::Hidden);
    assert!(!host.finish_command(0, Ok("<edit>\nA,1\n</edit>".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,1\n");
}
