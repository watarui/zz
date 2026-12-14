//! 矩形選択

use proptest::prelude::*;

use super::Harness;
use crate::text::TextSource;
use crate::vim::state::{Register, RegisterKind};
use crate::vim::{Event, ModeKind};

/// `Ctrl-V` で矩形選択にしてからキーを送る
fn block(marked: &str, keys: &str) -> Harness {
    let mut vim = Harness::new(marked);
    vim.control('v');
    vim.keys(keys);
    vim
}

/// 矩形選択で選んだ行ごとの文字列
fn selected_texts(vim: &Harness) -> Vec<String> {
    vim.block_selections()
        .iter()
        .map(|range| vim.text().slice(range.clone()))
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
    assert_eq!(reaction.effects(), []);
    vim.set_selection(2..2);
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
    assert_eq!(vim.text().whole(), "ad\neh\ni");
    assert_eq!(vim.marked(), "a|d\neh\ni");
    assert_eq!(
        vim.vim.memory.registers.unnamed,
        Some(Register {
            text: "bc\nfg\nj".to_string(),
            kind: RegisterKind::Blockwise,
        })
    );
    vim = block("|a,b\nc,d", "jx");
    assert_eq!(vim.text().whole(), ",b\n,d");
}

#[test]
fn yank_and_paste_block() {
    let mut vim = block("|ab\ncd\nef", "jy");
    assert_eq!(vim.text().whole(), "ab\ncd\nef");
    assert_eq!(
        vim.vim
            .memory
            .registers
            .unnamed
            .as_ref()
            .map(|r| r.text.as_str()),
        Some("a\nc")
    );
    vim.keys("$p");
    assert_eq!(vim.text().whole(), "aba\ncdc\nef");
    let mut vim2 = block("|xy\nzw", "jly");
    vim2.keys("jP");
    assert_eq!(vim2.text().whole(), "xy\nxyzw\nzw", "足りない行は増やす");
    let mut vim3 = block("|ab\ncd", "jy");
    vim3.keys("Gdd");
    vim3.keys("ggA   <Esc>");
    assert_eq!(vim3.text().whole(), "ab   ");
}

/// 長さのそろわない矩形（短い行・`$`）を貼ると、後ろに文字のある行は右を空白で埋めて、後ろの列をそろえる
#[test]
fn put_block_pads_short_pieces_to_keep_the_columns() {
    let mut vim = block("|ab\nc\nXY\nXY", "j$y");
    vim.keys("jjP");
    assert_eq!(vim.text().whole(), "ab\nc\nabXY\nc XY");
    // 後ろに文字がなければ、空白を足さない
    let mut vim = block("|ab\nc\nXY\nXY", "j$y");
    vim.keys("jj$p");
    assert_eq!(vim.text().whole(), "ab\nc\nXYab\nXYc");
    // 幅は書記素クラスタで数える
    let mut vim = block("|日本\n語\nXY\nXY", "j$y");
    vim.keys("jjP");
    assert_eq!(vim.text().whole(), "日本\n語\n日本XY\n語 XY");
}

fn blockwise(text: &str) -> Register {
    Register {
        text: text.to_string(),
        kind: RegisterKind::Blockwise,
    }
}

/// 矩形選択の `p`: 1 行の文字列なら、各行の矩形を同じ文字列で置き換える。消した矩形はレジスタへ。カーソルは
/// 最初の行の貼った最後の文字へ（Neovim と同じ）
#[test]
fn put_characters_over_a_block_replaces_each_line() {
    let mut vim = Harness::new("|TEXT\naaavvaaa\nbbbvvbbb\ncccvvccc");
    vim.keys("yiwj3l");
    vim.control('v');
    vim.keys("ljjp");
    assert_eq!(vim.marked(), "TEXT\naaaTEX|Taaa\nbbbTEXTbbb\ncccTEXTccc");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(
        vim.vim.memory.registers.unnamed,
        Some(blockwise("vv\nvv\nvv"))
    );
    // 矩形に届かない短い行には貼らない（Vim と同じ）
    let mut vim = Harness::new("|X\nabcd\na\nabcd");
    vim.keys("ylj2l");
    vim.control('v');
    vim.keys("jjp");
    assert_eq!(vim.marked(), "X\nab|Xd\na\nabXd");
}

/// 矩形選択の `p`: 長い行から短い行へ上がった矩形は、短い行の行末（改行の位置）から始まる。カーソルは貼った左上へ
#[test]
fn put_over_a_block_moved_up_to_a_short_line_starts_at_its_end() {
    let mut vim = Harness::new("|X\na\nabc");
    vim.keys("ylGll");
    vim.control('v');
    vim.keys("kp");
    assert_eq!(vim.marked(), "X\na|X\naX");
}

/// 矩形選択の `p`: 矩形のレジスタなら矩形ごと入れ替える。高さが違えば、足りない行は下へ入れ、余った行は消すだけ
#[test]
fn put_a_block_over_a_block_swaps_them() {
    let mut vim = block("|ab12\ncd34", "jly");
    vim.keys("2l");
    vim.control('v');
    vim.keys("jlp");
    assert_eq!(vim.marked(), "ab|ab\ncdcd");
    assert_eq!(vim.vim.memory.registers.unnamed, Some(blockwise("12\n34")));
    // レジスタのほうが高い
    let mut vim = block("|a1\nb2\nc3", "jjy");
    vim.keys("l");
    vim.control('v');
    vim.keys("p");
    assert_eq!(vim.marked(), "a|a\nbb2\ncc3");
    // 選択のほうが高い
    let mut vim = block("|x\nab\ncd\nef", "y");
    vim.keys("j");
    vim.control('v');
    vim.keys("jjp");
    assert_eq!(vim.marked(), "x\n|xb\nd\nf");
}

/// 矩形選択の `P` は、レジスタを変えない（同じものを続けて貼れる）
#[test]
fn put_over_a_block_with_capital_p_keeps_the_register() {
    let mut vim = Harness::new("|X\nab\ncd");
    vim.keys("ylj");
    vim.control('v');
    vim.keys("jP");
    assert_eq!(vim.marked(), "X\n|Xb\nXd");
    vim.keys("l");
    vim.control('v');
    vim.keys("jP");
    assert_eq!(vim.marked(), "X\nX|X\nXX");
}

/// 矩形選択の `p` `P` に行単位のレジスタ: 矩形を消し、`p` なら矩形の下、`P` なら上に行として貼る
#[test]
fn put_lines_over_a_block_puts_them_below_or_above() {
    let mut vim = Harness::new("|  line\nab\ncd");
    vim.keys("yyj");
    vim.control('v');
    vim.keys("jp");
    assert_eq!(vim.marked(), "  line\nb\nd\n  |line");
    assert_eq!(vim.vim.memory.registers.unnamed, Some(blockwise("a\nc")));
    let mut vim = Harness::new("|  line\nab\ncd\n");
    vim.keys("yyj");
    vim.control('v');
    vim.keys("jP");
    assert_eq!(vim.marked(), "  line\n  |line\nb\nd\n");
}

/// 矩形選択の `p` に複数行の文字列: 矩形を消し、矩形の左上から貼る。カーソルは貼った先頭の文字へ
#[test]
fn put_multiline_characters_over_a_block_puts_them_at_the_corner() {
    let mut vim = Harness::new("|a\nb\nxy\nzw");
    vim.keys("vjyjj");
    vim.control('v');
    vim.keys("jp");
    assert_eq!(vim.marked(), "a\nb\n|a\nby\nw");
}

#[test]
fn insert_at_block_start() {
    let mut vim = block("|abc\ndef\nghi", "jjI// ");
    vim.keys("<Esc>");
    assert_eq!(vim.text().whole(), "// abc\n// def\n// ghi");
    assert_eq!(vim.mode(), ModeKind::Normal);
    let mut vim2 = block("a|bc\n\nxyz", "jjI-");
    vim2.keys("<Esc>");
    assert_eq!(vim2.text().whole(), "a-bc\n\nx-yz", "短い行は飛ばす");
}

/// `I` は、矩形の左端までちょうど届く行には入れる（左端に届かない短い行だけ飛ばす。Vim と同じ）
#[test]
fn insert_reaches_lines_that_end_at_the_block() {
    let mut vim = block("a|b\nx\nab", "jjI-");
    vim.keys("<Esc>");
    assert_eq!(vim.text().whole(), "a-b\nx-\na-b");
}

/// 矩形の `I` の中で `Ctrl-T` `Ctrl-D` で行をずらしたら、抜けたときは、字下げの伸び縮みの分ずらした入力の始まりへ
/// 戻る（全角の文字の途中を指さない。Neovim は `Ctrl-T` のあと行頭から同じバイト数の所へ戻るが、矩形の中の
/// `Ctrl-T` `Ctrl-D` は差分テストで比べない）
#[test]
fn shifting_the_line_in_a_block_insert_leaves_where_typing_started() {
    for (before, keys, after) in [
        ("日本語 x1| -", "<C-v>I<C-t>Z<Esc>", "    日本語 x1|Z -"),
        (
            "        日本語 x|1 -",
            "<C-v>I<C-d>Z<Esc>",
            "    日本語 x|Z1 -",
        ),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}

#[test]
fn append_at_block_end() {
    let mut vim = block("|ab\nc\nde", "jjlA;");
    vim.keys("<Esc>");
    assert_eq!(vim.text().whole(), "ab;\nc ;\nde;", "短い行は空白で埋める");
    let mut vim2 = block("|ab\nc\ndef", "jj$A;");
    vim2.keys("<Esc>");
    assert_eq!(vim2.text().whole(), "ab;\nc;\ndef;", "$ なら各行の末尾");
}

/// `A` で、矩形に届かない最初の行は、打つ前に空白で埋める
#[test]
fn append_pads_a_short_first_line_before_typing() {
    let mut vim = Harness::new("x\nab|c");
    vim.control('v');
    vim.keys("kA-<Esc>");
    assert_eq!(vim.text().whole(), "x  -\nabc-");
}

/// `A` で何も打たずに抜けたら、ほかの行は変えない（短い行も空白で埋めない）
#[test]
fn append_nothing_leaves_the_other_lines_alone() {
    let vim = block("|ab\nc\nde", "jjlA<Esc>");
    assert_eq!(vim.text().whole(), "ab\nc\nde");
}

#[test]
fn exiting_with_jk_still_replicates() {
    let mut vim = block("|a\nb", "jI#");
    vim.keys("jk");
    assert_eq!(vim.text().whole(), "#a\n#b");
    // ほかの行に入れたあと、カーソルを打った `j` の後ろに戻してから消してもらう
    assert_eq!(vim.marked(), "|#a\n#b");
}

#[test]
fn change_block() {
    let mut vim = block("|foo = 1\nbar = 2", "jllcxyz");
    vim.keys("<Esc>");
    assert_eq!(vim.text().whole(), "xyz = 1\nxyz = 2");
}

/// 矩形の `r`: 短い行へ上がった矩形は、その行の行末から。短い行には置き換える文字がなく、カーソルはその行の最後の文字へ
#[test]
fn replace_block_moved_up_to_a_short_line_starts_at_its_end() {
    let mut vim = Harness::new("a\nab|c");
    vim.control('v');
    vim.keys("krX");
    assert_eq!(vim.marked(), "|a\naXX");
}

#[test]
fn replace_and_uppercase_block() {
    let vim = block("|abc\ndef", "jlrX");
    assert_eq!(vim.text().whole(), "XXc\nXXf");
    let mut vim2 = block("|abc\ndef", "jlU");
    assert_eq!(vim2.text().whole(), "ABc\nDEf");
    vim2.control('v');
    vim2.keys("j$~");
    assert_eq!(vim2.text().whole(), "abC\ndeF");
}

#[test]
fn indent_block() {
    let vim = block("|a\nb\nc", "j>");
    assert_eq!(vim.text().whole(), "    a\n    b\nc");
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

proptest! {
    /// 矩形選択の `p` `P` で矩形が行末を越えても（`$`・短い行・全角・タブ）、落ちず、カーソルは文字の頭にある。
    /// 貼ったあとの中身は Neovim と違ってよいと決めた（差分テストでも比べない）
    #[test]
    fn block_put_beyond_line_ends_keeps_the_text_whole(
        content in "[ab日\t \n]{1,24}",
        start in any::<prop::sample::Index>(),
        moves in prop::collection::vec(
            prop::sample::select(vec!["j", "k", "l", "h", "$", "w", "e", "G", "gg", "0"]),
            0..6,
        ),
        register in "[xあ\t\n]{0,6}",
        kind in prop::sample::select(vec![
            RegisterKind::Charwise,
            RegisterKind::Linewise,
            RegisterKind::Blockwise,
        ]),
        put in prop::sample::select(vec!["p", "P", "2p", "\"_p"]),
    ) {
        // Normal で置ける所（改行の上は空の行だけ）
        let starts: Vec<usize> = content
            .char_indices()
            .filter(|&(at, ch)| ch != '\n' || at == 0 || content[..at].ends_with('\n'))
            .map(|(at, _)| at)
            .collect();
        prop_assume!(!starts.is_empty());
        let at = starts[start.index(starts.len())];
        let mut vim = Harness::new(&format!("{}|{}", &content[..at], &content[at..]));
        let text = if kind == RegisterKind::Linewise && !register.ends_with('\n') {
            format!("{register}\n")
        } else {
            register
        };
        vim.vim.memory.registers.unnamed = Some(Register { text, kind });
        vim.control('v');
        vim.keys(&moves.concat());
        vim.keys(put);
        let cursor = vim.selection().start;
        prop_assert!(cursor <= vim.text().whole().len());
        prop_assert!(vim.text().whole().is_char_boundary(cursor));
    }
}

/// 行末を越える矩形に全角を貼っても、全角を割らない
#[test]
fn block_put_with_wide_characters_past_short_lines() {
    for keys in ["jj$p", "jjp", "jjlP", "j$jp"] {
        let mut vim = Harness::new("日本|語\nx\n日本語です");
        vim.vim.memory.registers.unnamed = Some(blockwise("あい\nう"));
        vim.control('v');
        vim.keys(keys);
        let text = vim.text().whole();
        assert!(
            text.is_char_boundary(vim.selection().start),
            "{keys:?}: {text:?}"
        );
        assert!(text.contains('あ'), "{keys:?}: {text:?}");
    }
}

/// タブ文字のある行へ広げた矩形も、列を文字の数で数える（タブ文字は 1 列。Neovim と違えている。Neovim は
/// 見た目の列で数え、1 行目の b と 2 行目の u だけを消す）
#[test]
fn block_counts_a_tab_as_one_column() {
    let mut vim = Harness::new("\tab\nxyzwv|u");
    vim.keys("<C-v>kd");
    assert_eq!(vim.marked(), "\t|a\nxy");
}
