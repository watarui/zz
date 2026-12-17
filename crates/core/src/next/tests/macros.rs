//! マクロ（`q` で記録し、`@` で流す）

use crate::next::harness::Harness;

cases! {
    a_macro_replays_its_keys: "|a\nb\n", "qaAx<Esc>jq@a" => "ax\nb|x\n";
    a_macro_with_a_count: "|a\nb\nc\nd\n", "qaI-<Esc>jq3@a" => "-a\n-b\n-c\n|-d\n";
    at_at_replays_the_last_macro: "|a\nb\nc\n", "qaAx<Esc>jq@a@@" => "ax\nbx\nc|x\n";
    a_capital_name_appends_to_the_macro: "|a b c d\n", "qadwqqAxq@a" => "| d\n";
    a_failing_motion_stops_the_macro: "|a b\nc\n", "qafbx0q@a" => "|a \nc\n";
    a_macro_changes_the_last_change: "|a b c d\n", "qadwxq@a." => "|d\n";
    a_macro_keeps_its_arrows: "|ab\ncd\n", "qaix<Left>y<Esc>jq@a" => "yxab\n|yxcd\n";
    undo_after_a_macro: "|a b c d\n", "qadwdwq@au" => "|c d\n";
    a_macro_can_call_a_macro: "|a b c d e\n", "qbdwqqa@bxq@a" => "| e\n";
    visual_line_at_runs_on_every_line: "|a\nb\nc\n", "qaA!<Esc>qjVj@a" => "a!\nb!\nc|!\n";
    visual_line_at_goes_on_after_a_failing_line: "|ab\nb\nab\n", "qqfax<Esc>qjVj@q" => "b\nb\n|ab\n";
    recording_stops_on_q: "|abc\n", "qaxqx" => "|c\n";
    a_macro_records_the_keys_of_ctrl_r: "|ab cd\n", "yiwqaA <C-r>\"<Esc>q0dw@a" => "cd ab ab| \n";
    an_empty_macro_does_nothing: "|ab\n", "qaq@ax" => "|b\n";
    a_yank_into_a_read_only_register_stops_the_macro: "|ab\ncd\nef\n", "qq\".Yjq@q" => "ab\n|cd\nef\n";
    w_on_the_empty_last_line_stops_the_macro: "ab\n|\n", "qqwix<Esc>qu@q" => "ab\n|\n";
    a_counted_e_that_reaches_the_end_stops_the_macro:
        "|ab cd\nz y\n", "qq3Eix<Esc>qj0@q" => "ab cd\nxz |y\n";
    a_counted_w_that_reaches_the_empty_last_line_stops_the_macro:
        "|a b c d\nz y\n\n", "qq3Wix<Esc>qj0@q" => "a b c xd\nz y\n|\n";
}

// 実装のレビューで見つけたもの（Neovim で確かめた）

cases! {
    ctrl_o_at_runs_the_macro_before_typing_again: "|ab\n", "qaxquix<C-o>@a<Esc>" => "|xb\n";
    ctrl_o_at_types_after_the_macro: "|a b c d e\n", "qaxxquuiy<C-o>@az<Esc>" => "y|zb c d e\n";
    visual_line_at_leaves_a_macro_that_ends_after_ctrl_o: "|ab\ncd\nef\n", "qaA<C-o>q<Esc>Vjj@a" => "ab\ncd\ne|f\n";
    visual_line_at_goes_on_after_a_macro_failing_inside_a_macro:
        "|ab\naxb\naxb\n", "qbfxxqu0qa@bqggVjj@a" => "ab\nab\na|b\n";
}

/// マクロはレジスタとは別にためる（`"ap` はマクロを貼らず、`"ayy` はマクロを書き換えない）
#[test]
fn macros_are_kept_apart_from_registers() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("qaxq");
    assert_eq!(vim.register('a').as_deref(), None);
    vim.keys("\"ayy@a");
    assert_eq!(vim.marked(), "|\n");
}

/// 記録している間の打ちかけのキーも、記録に入る（`q` で止めたときの打ちかけは入らない）
#[test]
fn recording_keeps_the_typed_keys() {
    let mut vim = Harness::new("|a b c\n");
    vim.keys("qad");
    vim.keys("wq");
    vim.keys("@a");
    assert_eq!(vim.marked(), "|c\n");
}

/// 自分を呼ぶマクロは、動きが失敗したところで止まる
#[test]
fn a_macro_calling_itself_stops_when_a_motion_fails() {
    let mut vim = Harness::new("|axbxcx\n");
    vim.keys("qbfxr-@bq");
    vim.keys("0@b");
    assert_eq!(vim.marked(), "a-b-c|-\n");
}

/// 失敗しない自分を呼ぶマクロは、流すキーの数の上限で止まる
#[test]
fn a_macro_that_never_fails_stops_at_the_limit() {
    let mut vim = Harness::new("a|b\n");
    vim.keys("qb0@bq");
    vim.keys("$@b");
    assert_eq!(vim.marked(), "|ab\n");
    vim.keys("x");
    assert_eq!(vim.marked(), "|b\n");
}

/// 流しているキーの間でも、Normal のカーソルは行の中に置き直す（Esc でテキストの終わりの空の行から出る）
#[test]
fn a_macro_settles_the_cursor_between_keys() {
    let mut vim = Harness::new("\n|x");
    vim.keys("qas<Esc>s<CR>x<Esc>q");
    assert_eq!(vim.marked(), "\n|x\n");
    vim.keys("uu");
    assert_eq!(vim.marked(), "\n|x");
    vim.keys("@a");
    assert_eq!(vim.marked(), "\n|x\n");
}

/// マクロの中の `Ctrl-O` は、コマンドを 1 つ終えたら、次のキーの前に打つモードに入り直す
#[test]
fn a_macro_rejoins_typing_after_ctrl_o() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("qaAx<C-o>0y<Esc>q");
    assert_eq!(vim.marked(), "|yabx\n");
    vim.keys("@a");
    assert_eq!(vim.marked(), "|yyabxx\n");
}
