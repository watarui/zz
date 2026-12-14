//! そのほかのコマンド

use super::Harness;
use crate::config::TabWidth;
use crate::key::{Key, Modifier};
use crate::text::TextSource as _;
use crate::vim::state::{Register, RegisterKind};
use crate::vim::{ModeKind, Settings, VimEffect};

/// カーソルのある行（1 始まり）
fn line(vim: &Harness) -> usize {
    vim.text().whole()[..vim.selection().start]
        .matches('\n')
        .count()
        + 1
}

fn register(vim: &Harness) -> Option<&Register> {
    vim.vim.memory.registers.unnamed.as_ref()
}

#[test]
fn s_and_upper_s() {
    let mut vim = Harness::new("a|bcd");
    vim.keys("sX<Esc>");
    assert_eq!(vim.text().whole(), "aXcd");
    let mut vim2 = Harness::new("a|bcd");
    vim2.keys("2sX<Esc>");
    assert_eq!(vim2.text().whole(), "aXd");
    assert_eq!(register(&vim2).map(|r| r.text.as_str()), Some("bc"));
    let mut vim3 = Harness::new("  fo|o\nbar");
    vim3.keys("SX<Esc>");
    assert_eq!(vim3.text().whole(), "  X\nbar", "インデントは残す");
}

#[test]
fn r_replaces() {
    let mut vim = Harness::new("a|bcd");
    vim.keys("rX");
    assert_eq!(vim.marked(), "a|Xcd");
    assert_eq!(vim.mode(), ModeKind::Normal);
    vim.keys("3rY");
    assert_eq!(vim.marked(), "aYY|Y");
    vim.keys("5rZ");
    assert_eq!(vim.text().whole(), "aYYY", "行末を越えるなら何もしない");
    let mut vim2 = Harness::new("ab| cd");
    vim2.keys("r<CR>");
    assert_eq!(vim2.marked(), "ab\n|cd");
    let mut vim3 = Harness::new("a|bc");
    vim3.keys("r<Esc>x");
    assert_eq!(vim3.text().whole(), "ac", "Esc で取り消す");
}

#[test]
fn f_t_motions_and_semicolon() {
    let mut vim = Harness::new("|a,b,c,d");
    vim.keys("f,");
    assert_eq!(vim.marked(), "a|,b,c,d");
    vim.keys(";");
    assert_eq!(vim.marked(), "a,b|,c,d");
    vim.keys(",");
    assert_eq!(vim.marked(), "a|,b,c,d");
    vim.keys("F,");
    assert_eq!(vim.marked(), "a|,b,c,d", "見つからなければ動かない");
    vim.keys("2f,");
    assert_eq!(vim.marked(), "a,b,c|,d");

    let mut vim2 = Harness::new("|a,b,c");
    vim2.keys("t,");
    assert_eq!(vim2.marked(), "|a,b,c", "すぐ隣なら動かない");
    vim2.keys(";");
    assert_eq!(vim2.marked(), "a,|b,c", "; では隣を飛ばして次へ");
    vim2.keys("$T,");
    assert_eq!(vim2.marked(), "a,b,|c");
}

#[test]
fn operator_with_f_and_t() {
    let mut vim = Harness::new("|foo(bar, baz)");
    vim.keys("dt(");
    assert_eq!(vim.text().whole(), "(bar, baz)");
    let mut vim2 = Harness::new("|foo(bar, baz)");
    vim2.keys("df(");
    assert_eq!(vim2.text().whole(), "bar, baz)");
    let mut vim3 = Harness::new("foo(bar, baz|)");
    vim3.keys("dF,");
    assert_eq!(vim3.text().whole(), "foo(bar)");
    let mut vim4 = Harness::new("|key: value");
    vim4.keys("ct:name<Esc>");
    assert_eq!(vim4.text().whole(), "name: value");
    let mut vim5 = Harness::new("|a b c");
    vim5.keys("vf c");
    assert_eq!(vim5.text().whole(), "b c");
    assert_eq!(vim5.mode(), ModeKind::Insert);
}

#[test]
fn turning_vim_on_returns_to_normal_mode_on_a_character() {
    let mut vim = Harness::insert("ab|\ncd");
    vim.handle(crate::vim::Event::Activated);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "a|b\ncd", "行末の改行の上には置かない");
    let mut vim = Harness::new("|abc");
    vim.keys("2");
    vim.handle(crate::vim::Event::Activated);
    vim.keys("x");
    assert_eq!(vim.text().whole(), "bc", "入力途中のキーは捨てる");
}

#[test]
fn tilde() {
    let mut vim = Harness::new("|abC d");
    vim.keys("~");
    assert_eq!(vim.marked(), "A|bC d");
    vim.keys("3~");
    assert_eq!(vim.marked(), "ABc |d");
    let mut vim1 = Harness::new("a|b\ncd");
    vim1.keys("5~");
    assert_eq!(vim1.marked(), "a|B\ncd", "行末で止まり、次の行には及ばない");
    let mut vim2 = Harness::new("foo |Bar baz");
    vim2.keys("viwU");
    assert_eq!(vim2.text().whole(), "foo BAR baz");
    vim2.keys("viwu");
    assert_eq!(vim2.text().whole(), "foo bar baz");
    vim2.keys("v$~");
    assert_eq!(vim2.text().whole(), "foo BAR BAZ");
}

#[test]
fn upper_j_joins_lines() {
    let mut vim = Harness::new("a|b\n    cd\nef");
    vim.keys("J");
    assert_eq!(vim.marked(), "ab| cd\nef");
    vim.keys("J");
    assert_eq!(vim.text().whole(), "ab cd ef");
    let mut vim2 = Harness::new("|a\nb\nc\nd");
    vim2.keys("3J");
    assert_eq!(vim2.text().whole(), "a b c\nd");
    let mut vim3 = Harness::new("|f(\n)\n\nx");
    vim3.keys("J");
    assert_eq!(
        vim3.text().whole(),
        "f()\n\nx",
        "閉じ括弧の前には空白を入れない"
    );
    vim3.keys("J");
    assert_eq!(vim3.text().whole(), "f()\nx", "空行は空白なしでつなぐ");
    let mut vim4 = Harness::new("|a\nb\nc");
    vim4.keys("VjJ");
    assert_eq!(vim4.text().whole(), "a b\nc");
    let mut vim5 = Harness::new("|only");
    vim5.keys("J");
    assert_eq!(vim5.text().whole(), "only");
}

#[test]
fn percent_jumps_to_matching_bracket() {
    let mut vim = Harness::new("|if (a[1] == b) {");
    vim.keys("%");
    assert_eq!(vim.marked(), "if (a[1] == b|) {", "行内で最初の括弧から");
    vim.keys("%");
    assert_eq!(vim.marked(), "if |(a[1] == b) {");
    let mut vim2 = Harness::new("x = |{\n  y\n}");
    vim2.keys("d%");
    assert_eq!(vim2.text().whole(), "x = ");
    let mut vim3 = Harness::new("|abc");
    vim3.keys("%");
    assert_eq!(vim3.marked(), "|abc");
}

/// `%` は入れ子の括弧を数えて対応する括弧へ（どの種類の括弧でも、どちら向きでも）
#[test]
fn percent_counts_nested_brackets() {
    let mut vim = Harness::new("|f(a[b{c}d]e)");
    vim.keys("%");
    assert_eq!(vim.marked(), "f(a[b{c}d]e|)");
    vim.keys("%");
    assert_eq!(vim.marked(), "f|(a[b{c}d]e)");
    let mut vim = Harness::new("f(a[b{c}d|]e)");
    vim.keys("%");
    assert_eq!(vim.marked(), "f(a|[b{c}d]e)");
    let mut vim = Harness::new("{a{b}|}");
    vim.keys("%");
    assert_eq!(vim.marked(), "|{a{b}}");
    let mut vim = Harness::new("|[[a]]");
    vim.keys("%");
    assert_eq!(vim.marked(), "[[a]|]");
}

/// `ip` は段落の行（前後の空行は残す）、`ap` は後ろの空行も含める。どちらも行単位
#[test]
fn paragraph_objects_take_whole_lines() {
    let mut vim = Harness::new("a\n\nb|1\nb2\n\nc");
    vim.keys("dip");
    assert_eq!(vim.marked(), "a\n\n|\nc");
    let mut vim = Harness::new("a\n\nb|1\nb2\n\nc");
    vim.keys("dap");
    assert_eq!(vim.marked(), "a\n\n|c");
    let mut vim = Harness::new("a\n\nb|1\nb2\n\nc");
    vim.keys("yip");
    assert_eq!(
        vim.vim.memory.registers.unnamed,
        Some(Register {
            text: "b1\nb2\n".to_string(),
            kind: RegisterKind::Linewise,
        })
    );
    assert_eq!(vim.marked(), "a\n\n|b1\nb2\n\nc", "段落の最初の行へ");
}

/// 最後の段落で後ろに空行がなければ、`ap` は前の空行を含める
#[test]
fn around_the_last_paragraph_takes_the_blank_lines_before_it() {
    let mut vim = Harness::new("a\n\nb|1\nb2");
    vim.keys("dap");
    assert_eq!(vim.marked(), "|a");
}

/// 空行の上の `ip` は空行のかたまり、`ap` はそれと後ろの段落。後ろに段落がなければ何もしない
#[test]
fn paragraph_objects_on_blank_lines() {
    let mut vim = Harness::new("a\n|\n  \nb\nc\n\nd");
    vim.keys("dip");
    assert_eq!(vim.marked(), "a\n|b\nc\n\nd", "空白だけの行も空行");
    let mut vim = Harness::new("a\n|\n\nb\nc\n\nd");
    vim.keys("dap");
    assert_eq!(vim.marked(), "a\n|\nd");
    let mut vim = Harness::new("a\n|\n");
    vim.keys("dap");
    assert_eq!(vim.text().whole(), "a\n\n");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// Visual モードの `ip` は段落の行を行単位で選ぶ。`cip` は行単位の変更（最初の行の字下げを残す）
#[test]
fn paragraph_objects_in_visual_mode_and_change() {
    let mut vim = Harness::new("a\n\nb|1\nb2\n\nc");
    vim.keys("vip");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    assert_eq!(vim.selected_text(), "b1\nb2\n");
    let mut vim = Harness::new("  b|1\n  b2\n\nc");
    vim.keys("cipx<Esc>");
    assert_eq!(vim.text().whole(), "  x\n\nc");
}

/// オペレータのあとの `il` は行の前後の空白（空白とタブ）を除いた中身を文字単位で、`al` はテキストの全部の行を
/// 行単位で。回数は使わない。`yal` はカーソルを動かさない。空の行・空白だけの行の `il` は何もしない
/// （期待値は Neovim 0.13 で確かめた）
#[test]
fn line_objects_after_an_operator() {
    let lines = "x\n\t ab|c d \t\ny";
    for (before, keys, after) in [
        (lines, "dil", "x\n\t | \t\ny"),
        (lines, "cilZ<Esc>", "x\n\t |Z \t\ny"),
        (lines, "yil", "x\n\t |abc d \t\ny"),
        (lines, "$yilP", "x\n\t abc |dabc d \t\ny"),
        (lines, "d2il", "x\n\t | \t\ny"),
        (lines, "2dil", "x\n\t | \t\ny"),
        (lines, "dvil", "x\n\t |d \t\ny"),
        (lines, "dVil", "x\n|y"),
        (lines, "d<C-v>il", "x\n\t | \t\ny"),
        (lines, "gUil", "x\n\t |ABC D \t\ny"),
        ("x\n  ab|c d \t\ny", ">il", "x\n    |  abc d \t\ny"),
        (lines, "dilj.", "x\n\t  \t\n|"),
        (lines, "$yilj", "x\n\t abc d \t\n|y"),
        (lines, "dal", "|"),
        (lines, "d2al", "|"),
        (lines, "yal", lines),
        (lines, "$yalj", "x\n\t abc d \t\n|y"),
        (lines, "yalP", "x\n|x\n\t abc d \t\ny\n\t abc d \t\ny"),
        (lines, "gUal", "|X\n\t ABC D \t\nY"),
        (lines, "calZ<Esc>", "|Z"),
        ("x\n  ab|c d \t\ny", ">al", "    |x\n      abc d \t\n    y"),
        (lines, "dval", "|y"),
        ("x\n |\t\ny", "dil", "x\n |\t\ny"),
        ("x\n |\t\ny", "cilZ<Esc>", "x\n |\t\ny"),
        ("x\n|\ny", "dil", "x\n|\ny"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys:?} on {before:?}");
    }
}

/// Visual の `il` はカーソルの行の中身を文字単位で選び直し（矩形・行単位の選択も、何行かにわたる選択も）、`al` は
/// テキストの全部の行を行単位で選ぶ。空の行・空白だけの行の `il` は選択を変えない（期待値は Neovim 0.13 で確かめた）
#[test]
fn line_objects_in_visual_mode() {
    let lines = "x\n\t ab|c d \t\ny";
    for (before, keys, after) in [
        (lines, "vil<Esc>", "x\n\t abc |d \t\ny"),
        (lines, "vilo<Esc>", "x\n\t |abc d \t\ny"),
        (lines, "vild", "x\n\t | \t\ny"),
        (lines, "Vild", "x\n\t | \t\ny"),
        (lines, "<C-v>ild", "x\n\t | \t\ny"),
        (lines, "vjild", "x\n\t abc d \t\n|"),
        (lines, "v2ilil<Esc>", "x\n\t abc |d \t\ny"),
        (lines, "val<Esc>", "x\n\t abc d \t\n|y"),
        (lines, "valo<Esc>", "|x\n\t abc d \t\ny"),
        (lines, "vald", "|"),
        (lines, "<C-v>ald", "|"),
        (lines, "valy", "|x\n\t abc d \t\ny"),
        ("x\n |\t\ny", "vild", "x\n| \ny"),
        ("x\n|\ny", "vil<Esc>", "x\n|\ny"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
    for (keys, mode) in [
        ("Vil", ModeKind::Visual),
        ("<C-v>il", ModeKind::Visual),
        ("val", ModeKind::VisualLine),
        ("<C-v>al", ModeKind::VisualLine),
    ] {
        let mut vim = Harness::new(lines);
        vim.keys(keys);
        assert_eq!(vim.mode(), mode, "{keys:?}");
    }
}

#[test]
fn paragraph_motion() {
    let mut vim = Harness::new("|a\nb\n\nc\nd\n\ne");
    vim.keys("}");
    assert_eq!(vim.marked(), "a\nb\n|\nc\nd\n\ne");
    vim.keys("}");
    assert_eq!(vim.marked(), "a\nb\n\nc\nd\n|\ne");
    vim.keys("}");
    assert_eq!(vim.marked(), "a\nb\n\nc\nd\n\n|e");
    vim.keys("{");
    assert_eq!(vim.marked(), "a\nb\n\nc\nd\n|\ne");
    vim.keys("2{");
    assert_eq!(vim.marked(), "|a\nb\n\nc\nd\n\ne");
    vim.keys("d}");
    assert_eq!(vim.text().whole(), "\nc\nd\n\ne");
}

#[test]
fn indent_lines() {
    let mut vim = Harness::new("|a\n  b\n\nc");
    vim.keys(">>");
    assert_eq!(vim.text().whole(), "    a\n  b\n\nc");
    assert_eq!(
        vim.marked(),
        "|    a\n  b\n\nc",
        "列を保つ（Neovim の既定 `nostartofline`）"
    );
    vim.keys("3>>");
    assert_eq!(
        vim.text().whole(),
        "        a\n      b\n\nc",
        "空行には足さない"
    );
    vim.keys("j<<");
    assert_eq!(vim.text().whole(), "        a\n  b\n\nc");
    vim.keys("<<<<");
    assert_eq!(
        vim.text().whole(),
        "        a\nb\n\nc",
        "それ以上は消さない"
    );
    let mut vim2 = Harness::new("|a\nb\nc");
    vim2.keys(">j");
    assert_eq!(vim2.text().whole(), "    a\n    b\nc");
    let mut vim3 = Harness::new("|a\nb\nc");
    vim3.keys("Vj>");
    assert_eq!(vim3.text().whole(), "    a\n    b\nc");
    assert_eq!(vim3.mode(), ModeKind::Normal);
    let mut vim4 = Harness::new("\t|a");
    vim4.keys(">>");
    assert_eq!(vim4.text().whole(), "\t\ta", "タブで字下げした行はタブ");
    let mut vim5 = Harness::with_settings(
        "|a",
        Settings {
            shift_width: TabWidth::new(2).unwrap(),
            ..Settings::default()
        },
    );
    vim5.keys(">>");
    assert_eq!(vim5.text().whole(), "  a");
}

#[test]
fn paste_in_visual() {
    let mut vim = Harness::new("|foo bar");
    vim.keys("yiwwviwp");
    assert_eq!(vim.text().whole(), "foo foo");
    assert_eq!(
        register(&vim),
        Some(&Register {
            text: "bar".to_string(),
            kind: RegisterKind::Charwise,
        }),
        "消した文字列がレジスタに入る"
    );
    let mut vim2 = Harness::new("|one\ntwo\nthree");
    vim2.keys("yyjVp");
    assert_eq!(vim2.text().whole(), "one\none\nthree");
    let mut vim3 = Harness::new("|one\ntwo");
    vim3.keys("yyjVp");
    assert_eq!(
        vim3.text().whole(),
        "one\none",
        "最終行でも改行を増やさない"
    );
    let mut vim4 = Harness::new("|one\nab");
    vim4.keys("yyjlvp");
    assert_eq!(vim4.text().whole(), "one\na\none\n");
}

/// `P` は文字単位のレジスタをカーソルの前に貼る。カーソルは貼った最後の文字へ
#[test]
fn capital_p_puts_characters_before_the_cursor() {
    let mut vim = Harness::new("a|bc");
    vim.keys("yllP");
    assert_eq!(vim.marked(), "ab|bc");
}

/// 1 行の文字列を選択に貼ると、カーソルは貼った最後の文字へ
#[test]
fn paste_characters_over_a_selection_moves_to_the_last_pasted_character() {
    let mut vim = Harness::new("|abc def ghi");
    vim.keys("yiwwviwp");
    assert_eq!(vim.marked(), "abc ab|c ghi");
}

/// 行単位のレジスタを文字の選択に貼ると、行を分けて間に入れる。カーソルは貼った行の先頭（空白以外）へ
#[test]
fn paste_lines_over_characters_splits_the_line() {
    let mut vim = Harness::new("|  line\nab cd");
    vim.keys("yyjwvp");
    assert_eq!(vim.marked(), "  line\nab \n  |line\nd");
}

/// Visual モードの `P` は、レジスタを変えない（同じものを続けて別の所に貼れる）
#[test]
fn paste_in_visual_with_capital_p_keeps_the_register() {
    let mut vim = Harness::new("|foo bar baz");
    vim.keys("yiwwviwPwviwP");
    assert_eq!(vim.text().whole(), "foo foo foo");
    assert_eq!(register(&vim).map(|r| r.text.as_str()), Some("foo"));
}

/// 行を選んで文字単位のレジスタを貼ると、カーソルは貼った行の先頭（空白以外）へ（行単位で貼ったときと同じ）
#[test]
fn paste_characters_over_lines_moves_to_the_line_start() {
    let mut vim = Harness::new("|ab cd\nxy");
    vim.keys("y$jVp");
    assert_eq!(vim.marked(), "ab cd\n|ab cd");
}

/// 複数行の文字列を貼ると、カーソルは貼った先頭の文字へ（1 行なら最後の文字へ）
#[test]
fn paste_multiline_characters_moves_to_the_first_pasted_character() {
    let mut vim = Harness::new("|a\nb\ncd");
    vim.keys("vjyGp");
    assert_eq!(vim.marked(), "a\nb\nc|a\nbd");
    let mut vim = Harness::new("|a\nb\nxy z");
    vim.keys("vjyGwviwp");
    assert_eq!(vim.marked(), "a\nb\nxy |a\nb");
}

#[test]
fn dot_repeats() {
    let mut vim = Harness::new("|a b c d");
    vim.keys("x.");
    assert_eq!(vim.text().whole(), "b c d");
    let mut vim2 = Harness::new("|foo bar baz");
    vim2.keys("cwxx<Esc>w.");
    assert_eq!(vim2.text().whole(), "xx xx baz");
    let mut vim3 = Harness::new("|a\nb\nc");
    vim3.keys("ddj.");
    assert_eq!(vim3.text().whole(), "b");
    let mut vim4 = Harness::new("|x");
    vim4.keys("A;<Esc>j.");
    assert_eq!(vim4.text().whole(), "x;;");
    let mut vim5 = Harness::new("|a\nb");
    vim5.keys("o- <Esc>.");
    assert_eq!(vim5.text().whole(), "a\n- \n- \nb");
    let mut vim6 = Harness::new("|a,b,c");
    vim6.keys("dt,l.");
    assert_eq!(vim6.text().whole(), ",,c");
    let mut vim7 = Harness::new("|ab");
    vim7.keys(">>.");
    assert_eq!(vim7.text().whole(), "        ab");
}

#[test]
fn dot_repeats_insert_exited_with_jk() {
    let mut vim = Harness::new("|a\nb");
    vim.keys("ix<Esc>");
    vim.keys_with_interval("jI-", 10);
    vim.keys_with_interval("jk", 10);
    assert_eq!(vim.text().whole(), "xa\n-b");
    vim.keys("k.");
    assert_eq!(vim.text().whole(), "-xa\n-b");
}

#[test]
fn dot_ignores_motions_and_yanks() {
    let mut vim = Harness::new("|a b c");
    vim.keys("xwyw.");
    assert_eq!(vim.text().whole(), "  c", "yw ではなく x を繰り返す");
}

#[test]
fn page_motion() {
    let text = (1..=100)
        .map(|i| format!("line{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut vim = Harness::new(&format!("|{text}"));
    vim.viewport.page_lines = 20;
    vim.press((Key::Char('d'), Modifier::Control), 10);
    assert_eq!(line(&vim), 11);
    assert!(vim.others.contains(&VimEffect::ScrollLines(10)));
    vim.press((Key::Char('f'), Modifier::Control), 10);
    assert_eq!(line(&vim), 29);
    vim.press((Key::Char('u'), Modifier::Control), 10);
    assert_eq!(line(&vim), 19);
    vim.press((Key::Char('b'), Modifier::Control), 10);
    vim.press((Key::Char('b'), Modifier::Control), 10);
    assert_eq!(line(&vim), 1);
}

/// `PageDown` / `PageUp`（修飾キーなし）は、どのモードでも `Ctrl-F` / `Ctrl-B` と同じ（Vim の入口で読み替える）。
/// 状態（`.` とマクロの記録も）・エディタへの依頼・受け取ったかどうかが、`Ctrl-F` / `Ctrl-B` を打ったときと同じ
#[test]
fn page_keys_are_read_as_ctrl_f_and_ctrl_b() {
    let text = (1..=100)
        .map(|i| format!("line{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let start = format!("|{text}");
    let (mut paged, mut ctrl) = (Harness::new(&start), Harness::new(&start));
    paged.viewport.page_lines = 20;
    ctrl.viewport.page_lines = 20;
    let page = |paged: &mut Harness, ctrl: &mut Harness, key: Key| {
        let ch = if key == Key::PageDown { 'f' } else { 'b' };
        paged.press((key, Modifier::None), 10);
        ctrl.press((Key::Char(ch), Modifier::Control), 10);
        assert_eq!(paged.vim, ctrl.vim, "{key:?}");
        assert_eq!(paged.marked(), ctrl.marked(), "{key:?}");
        assert_eq!(paged.others, ctrl.others, "{key:?}");
        assert_eq!(paged.last_handled, ctrl.last_handled, "{key:?}");
    };
    let keys = |paged: &mut Harness, ctrl: &mut Harness, keys: &str| {
        paged.keys(keys);
        ctrl.keys(keys);
    };
    page(&mut paged, &mut ctrl, Key::PageDown);
    assert_eq!(line(&paged), 19);
    // 回数・マクロ・Visual・オペレータのあと
    keys(&mut paged, &mut ctrl, "2");
    page(&mut paged, &mut ctrl, Key::PageUp);
    keys(&mut paged, &mut ctrl, "qa");
    page(&mut paged, &mut ctrl, Key::PageDown);
    keys(&mut paged, &mut ctrl, "qv");
    page(&mut paged, &mut ctrl, Key::PageDown);
    keys(&mut paged, &mut ctrl, "<Esc>d");
    page(&mut paged, &mut ctrl, Key::PageUp);
    keys(&mut paged, &mut ctrl, "@a");
    page(&mut paged, &mut ctrl, Key::PageDown);
    assert!(paged.last_handled);
    // Insert と置換のモードでは受け取らない（エディタに任せる）
    keys(&mut paged, &mut ctrl, "i");
    page(&mut paged, &mut ctrl, Key::PageDown);
    assert!(!paged.last_handled);
    keys(&mut paged, &mut ctrl, "<Esc>R");
    page(&mut paged, &mut ctrl, Key::PageUp);
    assert!(!paged.last_handled);
}
