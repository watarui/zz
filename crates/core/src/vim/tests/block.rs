//! 矩形選択

use super::Harness;
use crate::text::TextSource;
use crate::vim::state::{Register, RegisterKind};
use crate::vim::{Event, ModeKind};

/// `Ctrl-v` で矩形選択にしてからキーを送る
fn block(marked: &str, keys: &str) -> Harness {
    let mut vim = Harness::new(marked);
    vim.control('v');
    vim.keys(keys);
    vim
}

/// 矩形選択で選んだ行ごとの文字列
fn selected_texts(vim: &Harness) -> Vec<String> {
    vim.block_selections
        .iter()
        .map(|range| vim.text.slice(range.clone()))
        .collect()
}

#[test]
fn select_block() {
    let mut vim = Harness::new("a|bcd\nefgh\nij");
    vim.control('v');
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    vim.keys("ljj");
    assert_eq!(
        selected_texts(&vim),
        ["bc", "fg", "j"],
        "短い行でも動く前の列で幅を保つ"
    );
    vim.keys("$");
    assert_eq!(selected_texts(&vim), ["bcd", "fgh", "j"], "$ なら行末まで");
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn echoed_selection_does_not_exit_block() {
    let mut vim = Harness::new("|\nab\ncd");
    vim.control('v');
    vim.keys("jjl");
    assert_eq!(selected_texts(&vim), ["ab", "cd"], "空行は選択に出さない");
    // エディタが返してきた選択範囲（矩形の先頭の範囲）のままなら解除しない
    let reaction = vim.handle(Event::SelectionChanged);
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    assert_eq!(reaction.commands(), []);
    vim.selection = 2..2;
    vim.handle(Event::SelectionChanged);
    assert_eq!(vim.mode(), ModeKind::Normal, "クリックしたら抜ける");
}

#[test]
fn switch_visual_modes() {
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("v");
    vim.control('v');
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    vim.keys("V");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    vim.control('v');
    vim.control('v');
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn delete_block() {
    let mut vim = block("a|bcd\nefgh\nij", "ljjd");
    assert_eq!(vim.text.as_str(), "ad\neh\ni");
    assert_eq!(vim.marked(), "a|d\neh\ni");
    assert_eq!(
        vim.vim.memory.register,
        Some(Register {
            text: "bc\nfg\nj".to_string(),
            kind: RegisterKind::Blockwise,
        })
    );
    vim = block("|a,b\nc,d", "jx");
    assert_eq!(vim.text.as_str(), ",b\n,d");
}

#[test]
fn yank_and_paste_block() {
    let mut vim = block("|ab\ncd\nef", "jy");
    assert_eq!(vim.text.as_str(), "ab\ncd\nef");
    assert_eq!(
        vim.vim.memory.register.as_ref().map(|r| r.text.as_str()),
        Some("a\nc")
    );
    vim.keys("$p");
    assert_eq!(vim.text.as_str(), "aba\ncdc\nef");
    let mut vim2 = block("|xy\nzw", "jly");
    vim2.keys("jP");
    assert_eq!(vim2.text.as_str(), "xy\nxyzw\nzw", "足りない行は増やす");
    let mut vim3 = block("|ab\ncd", "jy");
    vim3.keys("Gdd");
    vim3.keys("ggA   <Esc>");
    assert_eq!(vim3.text.as_str(), "ab   ");
}

#[test]
fn insert_at_block_start() {
    let mut vim = block("|abc\ndef\nghi", "jjI// ");
    vim.keys("<Esc>");
    assert_eq!(vim.text.as_str(), "// abc\n// def\n// ghi");
    assert_eq!(vim.mode(), ModeKind::Normal);
    let mut vim2 = block("a|bc\n\nxyz", "jjI-");
    vim2.keys("<Esc>");
    assert_eq!(vim2.text.as_str(), "a-bc\n\nx-yz", "短い行は飛ばす");
}

#[test]
fn append_at_block_end() {
    let mut vim = block("|ab\nc\nde", "jjlA;");
    vim.keys("<Esc>");
    assert_eq!(vim.text.as_str(), "ab;\nc ;\nde;", "短い行は空白で埋める");
    let mut vim2 = block("|ab\nc\ndef", "jj$A;");
    vim2.keys("<Esc>");
    assert_eq!(vim2.text.as_str(), "ab;\nc;\ndef;", "$ なら各行の末尾");
}

#[test]
fn exiting_with_jk_still_replicates() {
    let mut vim = block("|a\nb", "jI#");
    vim.keys("jk");
    assert_eq!(vim.text.as_str(), "#a\n#b");
}

#[test]
fn change_block() {
    let mut vim = block("|foo = 1\nbar = 2", "jllcxyz");
    vim.keys("<Esc>");
    assert_eq!(vim.text.as_str(), "xyz = 1\nxyz = 2");
}

#[test]
fn replace_and_uppercase_block() {
    let vim = block("|abc\ndef", "jlrX");
    assert_eq!(vim.text.as_str(), "XXc\nXXf");
    let mut vim2 = block("|abc\ndef", "jlU");
    assert_eq!(vim2.text.as_str(), "ABc\nDEf");
    vim2.control('v');
    vim2.keys("j$~");
    assert_eq!(vim2.text.as_str(), "abC\ndeF");
}

#[test]
fn indent_block() {
    let vim = block("|a\nb\nc", "j>");
    assert_eq!(vim.text.as_str(), "    a\n    b\nc");
}

#[test]
fn move_to_opposite_corner() {
    let mut vim = block("|abc\ndef", "jll");
    vim.keys("O");
    let visual = vim.vim.mode.visual().unwrap();
    assert_eq!(visual.anchor, 2);
    assert_eq!(visual.head, 4);
    assert_eq!(selected_texts(&vim), ["abc", "def"]);
    vim.keys("o");
    let visual = vim.vim.mode.visual().unwrap();
    assert_eq!(visual.head, 2);
}
