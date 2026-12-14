//! ステータスバーに出すもの（入力途中のキー）と、今の行の印を出すか、設定の読み直し

use super::Harness;
use crate::config::EscapeSequence;
use crate::text::TextSource as _;
use crate::vim::{ModeKind, Settings};

/// 打ったところまでのキーが、ステータスバーにそのまま出る（打ち終えたら消える）
#[test]
fn pending_keys_show_what_has_been_typed_so_far() {
    let cases = [
        ("2", "2"),
        ("2d", "2d"),
        ("2d3", "2d3"),
        ("d", "d"),
        ("di", "di"),
        ("ya", "ya"),
        ("g", "g"),
        ("gu", "gu"),
        ("gU", "gU"),
        ("g~", "g~"),
        ("f", "f"),
        ("F", "F"),
        ("t", "t"),
        ("T", "T"),
        ("r", "r"),
        ("m", "m"),
        ("'", "'"),
        ("`", "`"),
        ("d2f", "d2f"),
    ];
    for (keys, expected) in cases {
        let mut vim = Harness::new("|one two three\nfour\n");
        vim.keys(keys);
        assert_eq!(vim.vim.pending_keys(), expected, "{keys}");
    }
}

#[test]
fn pending_keys_clear_when_the_command_completes_or_is_cancelled() {
    for keys in ["dw", "2dd", "fo", "rx", "ma", "gUw", "2d<Esc>", "di<Esc>"] {
        let mut vim = Harness::new("|one two three\nfour\n");
        vim.keys(keys);
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys}");
    }
}

/// 設定を読み直すと、次のキーから新しい設定で動く
#[test]
fn new_settings_take_effect_on_the_next_key() {
    let mut vim = Harness::insert("|");
    vim.vim.set_settings(Settings {
        escape_sequences: Vec::new(),
        ..Settings::default()
    });
    vim.keys("jk");
    assert_eq!(vim.mode(), ModeKind::Insert);
    assert_eq!(vim.marked(), "jk|");
    vim.vim.set_settings(Settings {
        escape_sequences: vec![EscapeSequence::new('q', 'q')],
        ..Settings::default()
    });
    vim.keys("qq");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.text().whole(), "jk");
}

/// Vim が使わない Ctrl のキー（Ctrl-S など）は受け取らず、アプリのショートカットに任せる。
/// Linux ではアプリのショートカットの修飾キーも Ctrl なので、受け取ると保存などが効かなくなる
/// （Ctrl-A は Vim が数を足すのに使う。Linux の全選択より先に、どの OS でも Vim が受ける）
#[test]
fn unused_control_keys_are_left_to_app_shortcuts() {
    for ch in ['s', 'w', 't', 'k', 'q', 'z', 'g', '1'] {
        let mut vim = Harness::new("|one two\n");
        vim.keys("2d");
        vim.control(ch);
        assert!(!vim.last_handled, "Ctrl-{ch}");
        // 打ちかけのキーはそのまま残る
        assert_eq!(vim.vim.pending_keys(), "2d", "Ctrl-{ch}");
    }
    // Vim が使う Ctrl のキーは受け取る
    for ch in [
        'r', 'v', 'd', 'u', 'f', 'b', 'e', 'y', 'a', 'x', '[', 'o', 'i',
    ] {
        let mut vim = Harness::new("|one two\n");
        vim.control(ch);
        assert!(vim.last_handled, "Ctrl-{ch}");
    }
}

/// 今の行の印は、Visual の選択が画面に残っている間は出さない: Visual の 3 つのモード（キーを待っている途中も）と、
/// Visual から開いたコマンドライン。Normal・Insert・Normal から開いたコマンドラインでは出す（Visual から開いた `:` を
/// 閉じると Normal、`/` `?` を閉じると Visual に戻る）
#[test]
fn the_current_line_is_unmarked_while_the_visual_selection_shows() {
    let marks = |keys: &str| {
        let mut vim = Harness::new("|ab\ncd\nef\n");
        vim.keys(keys);
        (vim.mode(), vim.vim.marks_current_line())
    };
    for keys in ["v", "Vj", "<C-v>j", "vi", "v\"", "vjr"] {
        assert!(!marks(keys).1, "{keys}");
    }
    for keys in ["Vj:", "vj/", "<C-v>j?", "Vj:s", "vj/<Esc>"] {
        assert!(!marks(keys).1, "{keys}");
    }
    assert_eq!(marks("Vj:<Esc>"), (ModeKind::Normal, true));
    assert_eq!(marks("vj/<Esc><Esc>"), (ModeKind::Normal, true));
    assert_eq!(marks("Vj:<CR>"), (ModeKind::Normal, true));
    assert_eq!(marks(":"), (ModeKind::CommandLine, true));
    assert_eq!(marks("/"), (ModeKind::CommandLine, true));
    assert_eq!(marks("i"), (ModeKind::Insert, true));
    assert_eq!(marks("vjc"), (ModeKind::Insert, true));
}
