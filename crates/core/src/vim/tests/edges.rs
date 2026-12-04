//! 境目での振る舞い（空の行・最後の段落・回数付きの `t`・オペレータの重ね打ち・空の範囲など）。
//! ミューテーションテストで、テストのなかった分岐から見つけたもの

use super::Harness;
use crate::vim::Command;

/// 空の行で `dw` を打つと、その行の改行を消す（次の行の頭まで）
#[test]
fn dw_on_an_empty_line_removes_the_line_break() {
    let mut vim = Harness::new("|\nabc");
    vim.keys("dw");
    assert_eq!(vim.marked(), "|abc");
}

/// `2tx` は、2 つ目の `x` の手前で止まる（1 つ目の手前で止まり続けない）
#[test]
fn counted_till_skips_to_the_later_target() {
    let mut vim = Harness::new("|abxcdxe");
    vim.keys("2tx");
    assert_eq!(vim.marked(), "abxc|dxe");
    let mut vim = Harness::new("abxcdx|e");
    vim.keys("2Tx");
    assert_eq!(vim.marked(), "abx|cdxe");
}

/// 回数付きの `t` は、並んだ目当ての文字も 1 つずつ数える。隣を飛ばすのは回数なしの `;` `,` だけ（Vim と同じ）
#[test]
fn counted_till_counts_adjacent_targets() {
    let mut vim = Harness::new("|axxb");
    vim.keys("2tx");
    assert_eq!(vim.marked(), "a|xxb");
    let mut vim = Harness::new("|abxcxd");
    vim.keys("tx");
    assert_eq!(vim.marked(), "a|bxcxd");
    vim.keys("2;");
    assert_eq!(vim.marked(), "abx|cxd");
}

/// `}` は最後の段落なら末尾の文字まで、`d}` は末尾まで消す
#[test]
fn paragraph_forward_in_the_last_paragraph_goes_to_the_end() {
    let mut vim = Harness::new("|one\ntwo");
    vim.keys("}");
    assert_eq!(vim.marked(), "one\ntw|o");
    let mut vim = Harness::new("|one\ntwo");
    vim.keys("d}");
    assert_eq!(vim.marked(), "|");
}

/// `{` は最初の段落なら先頭の行の頭へ（`}` と違い、行の末尾へは行かない）
#[test]
fn paragraph_backward_in_the_first_paragraph_goes_to_the_start() {
    let mut vim = Harness::new("one\nt|wo");
    vim.keys("{");
    assert_eq!(vim.marked(), "|one\ntwo");
}

/// `}` は次の空の行の頭で止まる（最後の段落でなければ）
#[test]
fn paragraph_forward_stops_at_the_next_blank_line() {
    let mut vim = Harness::new("|one\n\ntwo");
    vim.keys("}");
    assert_eq!(vim.marked(), "one\n|\ntwo");
}

/// テキストが改行で終わる（最後の行が空）なら、`}` はその空の行の頭へ
#[test]
fn paragraph_forward_to_a_trailing_empty_line() {
    let mut vim = Harness::new("|one\ntwo\n");
    vim.keys("d}");
    assert_eq!(vim.text.as_str(), "");
}

/// `Ctrl-U` は上へ、`Ctrl-D` は下へ、半画面ぶん表示を動かすよう頼む
#[test]
fn half_page_scrolls_in_the_direction_of_the_key() {
    let text = "line\n".repeat(40);
    let mut vim = Harness::new(&format!("{}|{}", "line\n".repeat(20), &text[100..]));
    vim.viewport.page_lines = 10;
    vim.control('u');
    vim.control('d');
    let scrolls: Vec<isize> = vim
        .others
        .iter()
        .filter_map(|command| match command {
            Command::ScrollLines(lines) => Some(*lines),
            _ => None,
        })
        .collect();
    assert_eq!(scrolls, [-5, 5]);
}

/// 違うオペレータを続けて打つ（`yd` `dy`）と、打ちかけを取り消す（あとのオペレータを行に当てない）
#[test]
fn different_operators_in_a_row_cancel_the_pending_one() {
    for keys in ["yd", "dy"] {
        let mut vim = Harness::new("|abc\ndef");
        vim.keys(keys);
        assert_eq!(vim.marked(), "|abc\ndef", "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
        // 取り消したあとは、ふつうにキーが効く
        vim.keys("j");
        assert_eq!(vim.marked(), "abc\n|def", "{keys}");
    }
}

/// 何も消さないオペレータ（行頭での `d0`）は、レジスタを上書きしない
#[test]
fn deleting_nothing_keeps_the_register() {
    let mut vim = Harness::new("|abc def");
    vim.keys("yiw");
    vim.keys("0d0");
    vim.keys("$p");
    assert_eq!(vim.text.as_str(), "abc defabc");
}

/// `yk` は上の行から 2 行をヤンクし、カーソルを上の行の同じ列へ動かす
#[test]
fn yank_upward_moves_the_cursor_to_the_first_line() {
    let mut vim = Harness::new("abc\nd|ef");
    vim.keys("yk");
    assert_eq!(vim.marked(), "a|bc\ndef");
}

/// `di<` は山かっこの中を消す
#[test]
fn angle_bracket_text_object() {
    let mut vim = Harness::new("x <a|bc> y");
    vim.keys("di<");
    assert_eq!(vim.marked(), "x <|> y");
    let mut vim = Harness::new("x <a|bc> y");
    vim.keys("da>");
    assert_eq!(vim.marked(), "x | y");
}
