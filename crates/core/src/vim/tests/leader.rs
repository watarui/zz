//! `<Leader>`: 前置きのキーのあとの 1 文字でアプリのコマンドを呼ぶ（zz だけの決めごと。Neovim の既定には
//! `<Leader>` の割り当てがないので、Neovim とは比べない）。
//!
//! `marked` の `|` はカーソル。

use super::Harness;
use crate::command::CommandId;
use crate::text::TextSource as _;
use crate::vim::keymap::{Leader, LeaderCommand, VimKey};
use crate::vim::{LEADER_GUIDE_DELAY, ModeKind, Place, Settings, VimEffect, Waiting};

fn leader(key: char) -> Leader {
    Leader {
        key: Some(VimKey::Char(key)),
        commands: vec![
            LeaderCommand {
                key: 'f',
                command: CommandId::GoToFile,
                label: "Go to File",
            },
            LeaderCommand {
                key: 'p',
                command: CommandId::ToggleSearchEverywhere,
                label: "Search everywhere",
            },
        ],
    }
}

fn harness(marked: &str, key: char) -> Harness {
    Harness::with_settings(
        marked,
        Settings {
            leader: leader(key),
            ..Settings::default()
        },
    )
}

/// アプリに何も頼んでいない
const NOTHING: [CommandId; 0] = [];

/// アプリに頼んだコマンド
fn ran(vim: &Harness) -> Vec<CommandId> {
    vim.others
        .iter()
        .filter_map(|effect| match effect {
            VimEffect::RunApp(id) => Some(*id),
            _ => None,
        })
        .collect()
}

/// `<Leader>` のあとのキーでアプリのコマンドを呼ぶ。カーソルは動かず、打ちかけは残らない
#[test]
fn leader_runs_the_app_command() {
    let mut vim = harness("a|bc", ' ');
    vim.keys(" f");
    assert_eq!(ran(&vim), [CommandId::GoToFile]);
    assert_eq!(vim.marked(), "a|bc");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.vim.waiting(), None);
}

/// `<Leader>` だけを打つと、次のキーを待つ（Space は右へ動かない）。打ちかけは `<Leader>` と見せる
#[test]
fn leader_waits_for_the_next_key() {
    let mut vim = harness("a|bc", ' ');
    vim.keys(" ");
    assert_eq!(vim.marked(), "a|bc");
    assert_eq!(vim.vim.waiting(), Some(Waiting::Leader(Place::Normal)));
    assert_eq!(vim.vim.pending_keys(), "<Leader>");
    let hints = vim.vim.key_guide(vim.text()).unwrap();
    let listed: Vec<_> = hints
        .entries
        .iter()
        .map(|hint| (hint.keys.as_ref(), hint.description))
        .collect();
    assert_eq!(
        listed,
        [("f", "Go to File"), ("p", "Search everywhere")],
        "割り当ての順に並べる"
    );
    assert_eq!(Waiting::Leader(Place::Normal).delay(), LEADER_GUIDE_DELAY);
}

/// 割り当てのないキーは、打ちかけごと捨てる（`x` で消さない）。Ctrl 付きのキーも呼ばない
#[test]
fn unbound_keys_after_the_leader_do_nothing() {
    let mut vim = harness("a|bc", ' ');
    vim.keys(" x");
    assert_eq!(vim.marked(), "a|bc");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(ran(&vim), NOTHING);

    let mut vim = harness("a|bc", ' ');
    vim.keys(" <Esc>f");
    assert_eq!(ran(&vim), NOTHING, "Esc でやめる");

    let mut vim = harness("a|bc\nd", ' ');
    vim.keys(" <C-e>f");
    assert!(
        ran(&vim).is_empty(),
        "Ctrl 付きのキーのあとは前置きが残らない"
    );
}

/// Visual でも呼べて、Visual のまま（選んだ所を使うコマンドもある）
#[test]
fn leader_keeps_visual_mode() {
    let mut vim = harness("a|bc", ' ');
    vim.keys("vl p");
    assert_eq!(ran(&vim), [CommandId::ToggleSearchEverywhere]);
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selected_text(), "bc");

    let mut vim = harness("a|bc", ' ');
    vim.keys("v ");
    assert_eq!(vim.vim.waiting(), Some(Waiting::Leader(Place::Visual)));
}

/// オペレータのあとと、ほかの前置きのあとは、割り当ての表のまま（`d<Space>` は右の 1 文字を消す。
/// `]<Space>` は下に空の行を足す）
#[test]
fn the_table_still_applies_after_operators_and_other_prefixes() {
    let mut vim = harness("a|bc", ' ');
    vim.keys("d ");
    assert_eq!(vim.marked(), "a|c");
    assert_eq!(ran(&vim), NOTHING);

    let mut vim = harness("a|bc", ' ');
    vim.keys("] ");
    assert_eq!(vim.text().whole(), "abc\n");
    assert_eq!(ran(&vim), NOTHING);
}

/// `<Leader>` の前の回数は使わない（1 回だけ呼び、打ちかけに残さない）
#[test]
fn count_before_the_leader_is_dropped() {
    let mut vim = harness("a|bc", ' ');
    vim.keys("3 ");
    assert_eq!(vim.vim.pending_keys(), "3<Leader>");
    vim.keys("f");
    assert_eq!(ran(&vim), [CommandId::GoToFile]);
    assert_eq!(vim.vim.pending_keys(), "");
    vim.keys("x");
    assert_eq!(vim.marked(), "a|c", "次の x は 1 文字だけ消す");
}

/// `<Leader>` を別のキーにすると、そのキーの元の意味より先に `<Leader>` になり、Space は右へ動く
#[test]
fn leader_can_be_another_key() {
    let mut vim = harness("|abc", ',');
    vim.keys(",f");
    assert_eq!(ran(&vim), [CommandId::GoToFile]);
    vim.keys(" ");
    assert_eq!(vim.marked(), "a|bc");
}

/// 使わない設定（既定の [`Settings`]）では、Space は右へ動く
#[test]
fn without_a_leader_space_moves_right() {
    let mut vim = Harness::new("|abc");
    vim.keys(" f");
    assert_eq!(vim.marked(), "a|bc");
    assert_eq!(ran(&vim), NOTHING);
    assert_eq!(vim.vim.waiting(), None, "f の次の文字を待っているだけ");
}
