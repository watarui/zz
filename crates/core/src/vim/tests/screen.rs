//! タブの移動（`gt` `gT` `{N}gt`）・検索バー（`g/`）・画面のスクロール（`zt` `zz` `zb` `Ctrl-E` `Ctrl-Y`）。
//! カーソルの行は Neovim（`nvim --clean --headless`。画面は 22 行、'scrolloff' は 0）で確かめた。

use super::Harness;
use crate::vim::ModeKind;
use crate::vim::effect::{ScreenPosition, TabRequest, VimEffect};
use crate::vim::input::{Viewport, VisibleLines};

/// `l1`〜`l100` の 100 行。カーソルは `line` 行目（0 始まり）の先頭、見えているのは `top` 行目からの 22 行
fn hundred_lines(line: usize, top: usize, margin: usize) -> Harness {
    let lines: Vec<String> = (1..=100).map(|number| format!("l{number}")).collect();
    let mut text = lines.join("\n");
    let at = lines[..line]
        .iter()
        .map(|line| line.len() + 1)
        .sum::<usize>();
    text.insert(at, '|');
    let mut vim = Harness::new(&text);
    vim.viewport = Viewport {
        visible_lines: Some(VisibleLines::uniform(top..=top + 21)),
        page_lines: 22,
        scroll_margin: margin,
        visible_text: None,
    };
    vim
}

/// カーソルの行（0 始まり）
fn cursor_line(vim: &Harness) -> usize {
    vim.text.as_str()[..vim.selection.start]
        .matches('\n')
        .count()
}

#[test]
fn gt_and_capital_gt_switch_tabs() {
    let cases: &[(&str, &[TabRequest])] = &[
        ("gt", &[TabRequest::Next]),
        ("gT", &[TabRequest::Previous]),
        ("3gt", &[TabRequest::Go(2)]),
        ("1gt", &[TabRequest::Go(0)]),
        // `{N}gT` は N 個前へ（端では反対へ回るのはタブの並びが決める）
        (
            "3gT",
            &[
                TabRequest::Previous,
                TabRequest::Previous,
                TabRequest::Previous,
            ],
        ),
    ];
    for (keys, requests) in cases {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        let expected: Vec<VimEffect> = requests.iter().cloned().map(VimEffect::Tabs).collect();
        assert_eq!(vim.others, expected, "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
    }
    // オペレータのあとでは何もしない（打ちかけのキーごと捨てる）
    let mut vim = Harness::new("|abc");
    vim.keys("dgt");
    assert_eq!(vim.others, Vec::new());
    assert_eq!(vim.marked(), "|abc");
}

/// Visual の `gt` `gT` は、Normal モードに戻ってからタブを移る。カーソルは動かす側の端で、`'<` `'>` と `gv` は
/// 抜ける前の選択。Neovim（`nvim --clean --headless`。タブページを 4 つ作り、1 つ目の 2 行 2 列目から選んで、
/// 移ったタブ・モード・戻ったときのカーソル・`'<` `'>`・`gv` の範囲を見た）と同じ
#[test]
fn visual_gt_and_capital_gt_end_visual_and_switch_tabs() {
    const TEXT: &str = "aaaa\nb|bbb\ncccc\ndddd";
    let cases: &[(&str, &[TabRequest], &str)] = &[
        ("vjlgt", &[TabRequest::Next], "aaaa\nbbbb\ncc|cc\ndddd"),
        ("vjl2gt", &[TabRequest::Go(1)], "aaaa\nbbbb\ncc|cc\ndddd"),
        ("vjlgT", &[TabRequest::Previous], "aaaa\nbbbb\ncc|cc\ndddd"),
        (
            "vjl2gT",
            &[TabRequest::Previous, TabRequest::Previous],
            "aaaa\nbbbb\ncc|cc\ndddd",
        ),
        // 起点の側へ動かしたら、カーソルは起点の側
        ("vjlogt", &[TabRequest::Next], "aaaa\nb|bbb\ncccc\ndddd"),
        ("Vjlgt", &[TabRequest::Next], "aaaa\nbbbb\ncc|cc\ndddd"),
        ("<C-v>jlgt", &[TabRequest::Next], "aaaa\nbbbb\ncc|cc\ndddd"),
        // 行末の後ろ（`$`）まで選んでいたら、カーソルは最後の文字
        ("vj$gt", &[TabRequest::Next], "aaaa\nbbbb\nccc|c\ndddd"),
    ];
    for &(keys, requests, after) in cases {
        let mut vim = Harness::new(TEXT);
        vim.keys(keys);
        let expected: Vec<VimEffect> = requests.iter().cloned().map(VimEffect::Tabs).collect();
        assert_eq!(vim.others, expected, "{keys}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
        assert_eq!(vim.marked(), after, "{keys}");
    }
    // `'<` `'>` は抜ける前の選択の両端（Neovim: `'<` は 2 行 2 列、`'>` は 3 行 3 列）
    let mut vim = Harness::new(TEXT);
    vim.keys("vjlgt`<");
    assert_eq!(vim.marked(), "aaaa\nb|bbb\ncccc\ndddd");
    vim.keys("`>");
    assert_eq!(vim.marked(), "aaaa\nbbbb\ncc|cc\ndddd");
    // `gv` は同じ範囲・同じ種類を選び直す
    let reselected = [
        ("vjlgtgv", ModeKind::Visual, "bbb\nccc"),
        ("Vjlgtgv", ModeKind::VisualLine, "bbbb\ncccc\n"),
    ];
    for (keys, mode, selected) in reselected {
        let mut vim = Harness::new(TEXT);
        vim.keys(keys);
        assert_eq!(vim.mode(), mode, "{keys}");
        assert_eq!(vim.selected_text(), selected, "{keys}");
    }
    let mut vim = Harness::new(TEXT);
    vim.keys("<C-v>jlgtgv");
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    assert_eq!(vim.block_selections, [6..8, 11..13]);
    // Esc と違い、上下に動くときの列は保つ（Neovim: `vj$gt` で移って戻り、`j` を打つと行末へ。`vj$<Esc>j` は
    // 2 列目へ）
    let mut vim = Harness::new("a|aaa\nbb\ncccccccc\ndddddddddd");
    vim.keys("vj$gtj");
    assert_eq!(vim.marked(), "aaaa\nbb\nccccccc|c\ndddddddddd");
    let mut vim = Harness::new("a|aaa\nbb\ncccccccc\ndddddddddd");
    vim.keys("vj$<Esc>j");
    assert_eq!(vim.marked(), "aaaa\nbb\nc|ccccccc\ndddddddddd");
}

/// `]b` `[b` は回数分だけ次 / 前のタブ（Neovim の `:bnext` `:bprevious`。zz のバッファはタブ）、`]B` `[B` は
/// 最後 / 最初のタブ（回数があればその番号のタブ。Neovim の `:blast` `:brewind` `:buffer N`）
#[test]
fn brackets_b_and_capital_b_switch_tabs() {
    let cases: &[(&str, &[TabRequest])] = &[
        ("]b", &[TabRequest::Next]),
        ("[b", &[TabRequest::Previous]),
        ("2]b", &[TabRequest::Next, TabRequest::Next]),
        ("2[b", &[TabRequest::Previous, TabRequest::Previous]),
        ("]B", &[TabRequest::Last]),
        ("[B", &[TabRequest::Go(0)]),
        ("3]B", &[TabRequest::Go(2)]),
        ("3[B", &[TabRequest::Go(2)]),
    ];
    for (keys, requests) in cases {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        let expected: Vec<VimEffect> = requests.iter().cloned().map(VimEffect::Tabs).collect();
        assert_eq!(vim.others, expected, "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
    }
    // Neovim と同じく Normal だけ。オペレータのあと・Visual では、打ちかけのキーごと捨てる
    for keys in ["d]b", "v]b", "v[B"] {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        assert_eq!(vim.others, Vec::new(), "{keys}");
        assert_eq!(vim.marked(), "|abc", "{keys}");
    }
}

/// `Ctrl-^` は前に選んでいたタブ（Neovim の alternate file）、回数があればその番号のタブ（`:buffer N`）。
/// Neovim と同じく Normal だけ。オペレータのあとは打ちかけのキーごと捨て、Visual では何もしない
#[test]
fn ctrl_caret_goes_back_to_the_tab_you_came_from() {
    let cases: &[(&str, &[TabRequest])] = &[
        ("<C-^>", &[TabRequest::Alternate]),
        ("3<C-^>", &[TabRequest::Go(2)]),
    ];
    for (keys, requests) in cases {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        let expected: Vec<VimEffect> = requests.iter().cloned().map(VimEffect::Tabs).collect();
        assert_eq!(vim.others, expected, "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
    }
    // 確かめた Neovim の結果: `d<C-^>x` は `x` だけ効き、`vl<C-^>d` は選んだまま `d` が効く
    for (keys, after) in [("d<C-^>x", "a|cd"), ("vl<C-^>d", "a|d")] {
        let mut vim = Harness::new("a|bcd");
        vim.keys(keys);
        let tabs = vim
            .others
            .iter()
            .any(|effect| matches!(effect, VimEffect::Tabs(_)));
        assert!(!tabs, "{keys}");
        assert_eq!(vim.marked(), after, "{keys}");
    }
}

/// `ga` `g8` はカーソルの文字（合成する文字ごと）を調べてステータスバーに出す。空の行は `NUL`。Visual では
/// カーソルの側の文字を調べ、選んだまま。`.` には残さない（どれも Neovim で確かめた）
#[test]
fn ga_and_g8_show_the_character_under_the_cursor() {
    let cases = [
        ("a|bc", "ga", "<b>  98,  Hex 62,  Octal 142"),
        (
            "a|e\u{301}b",
            "ga",
            "<e>  101,  Hex 65,  Octal 145 < \u{301}> 769, Hex 0301, Octal 1401",
        ),
        ("a|e\u{301}b", "g8", "65 + cc 81"),
        ("ab\n|\ncd", "ga", "NUL"),
        ("ab\n|\ncd", "g8", "NUL"),
        ("|abc", "vlga", "<b>  98,  Hex 62,  Octal 142"),
    ];
    for (before, keys, message) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.messages, [message], "{keys:?} on {before:?}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys:?} on {before:?}");
    }
    let mut vim = Harness::new("|abc");
    vim.keys("vlga");
    assert_eq!(vim.mode(), crate::vim::ModeKind::Visual);
    let mut vim = Harness::new("|abcd");
    vim.keys("xga.");
    assert_eq!(vim.marked(), "|cd");
}

#[test]
fn z_keys_scroll_the_cursor_line_to_the_top_middle_and_bottom() {
    for (keys, position) in [
        ("zt", ScreenPosition::Top),
        ("zz", ScreenPosition::Center),
        ("zb", ScreenPosition::Bottom),
    ] {
        let mut vim = hundred_lines(49, 30, 0);
        vim.keys(keys);
        assert_eq!(vim.others, [VimEffect::ScrollCursorTo(position)], "{keys}");
        assert_eq!(cursor_line(&vim), 49, "{keys}");
    }
    // 回数があれば、その行へ動いてから（`10zt` は 10 行目を一番上に）
    let mut vim = hundred_lines(49, 30, 0);
    vim.keys("10zt");
    assert_eq!(cursor_line(&vim), 9);
    assert_eq!(vim.others, [VimEffect::ScrollCursorTo(ScreenPosition::Top)]);
    // `z` のあとのほかのキーは `z` ごと捨てる（`zx` で文字を消さない）
    let mut vim = Harness::new("|abc");
    vim.keys("zx");
    assert_eq!(vim.marked(), "|abc");
    assert_eq!(vim.others, Vec::new());
    // Visual でも使える
    let mut vim = Harness::new("|abc");
    vim.keys("vzz");
    assert_eq!(
        vim.others,
        [VimEffect::ScrollCursorTo(ScreenPosition::Center)]
    );
}

#[test]
fn ctrl_e_and_ctrl_y_scroll_and_keep_the_cursor_on_the_screen() {
    // （カーソルの行, 見えている一番上の行, キー, スクロールした行数, そのあとのカーソルの行）
    let cases = [
        (0, 0, "<C-e>", 1, 1),
        (0, 0, "3<C-e>", 3, 3),
        (4, 0, "3<C-e>", 3, 4),
        (29, 8, "<C-y>", -1, 28),
        (49, 49, "<C-y>", -1, 49),
        (49, 28, "<C-e>", 1, 49),
    ];
    for (line, top, keys, scrolled, after) in cases {
        let mut vim = hundred_lines(line, top, 0);
        vim.keys(keys);
        assert_eq!(
            vim.others,
            [VimEffect::ScrollLines(scrolled)],
            "{keys} at {line}"
        );
        assert_eq!(cursor_line(&vim), after, "{keys} at {line}");
    }
    // エディタがカーソルの上下に残す行の分だけ、内側へ動かす
    let mut vim = hundred_lines(0, 0, 3);
    vim.keys("<C-e>");
    assert_eq!(cursor_line(&vim), 4);
    let mut vim = hundred_lines(29, 8, 3);
    vim.keys("<C-y>");
    assert_eq!(cursor_line(&vim), 25);
    // 最後の行が見えていれば、下には残さない
    let mut vim = hundred_lines(99, 80, 3);
    vim.keys("<C-y>");
    assert_eq!(cursor_line(&vim), 99);
    // 先頭より上・最後の行より下へはスクロールしない
    let mut vim = hundred_lines(0, 0, 0);
    vim.keys("<C-y>");
    assert_eq!(vim.others, Vec::new());
    let mut vim = hundred_lines(99, 99, 0);
    vim.keys("<C-e>");
    assert_eq!(vim.others, Vec::new());
}

/// `H` `M` `L` は、エディタがカーソルの上下に残す行（3 行）の内側へ寄せる。行き先は Neovim
/// （`nvim --clean --headless`、画面は 22 行）で 'scrolloff' を 3 にして確かめた（既定の 0 なら `H` は見えている
/// 一番上の行）。見えている一番上がテキストの頭なら上には、最後の行が見えていれば下には残さない。オペレータの
/// あと（`dH`）は寄せない
#[test]
fn h_m_and_l_keep_the_scroll_margin() {
    // （カーソルの行, 見えている一番上の行, キー, そのあとのカーソルの行）
    let cases = [
        (19, 10, "H", 13),
        (19, 10, "2H", 13),
        (19, 10, "5H", 14),
        (19, 10, "L", 28),
        (19, 10, "2L", 28),
        (19, 10, "M", 20),
        (19, 10, "VH", 13),
        (9, 0, "H", 0),
        (89, 79, "L", 99),
        (89, 78, "L", 99),
    ];
    for (line, top, keys, after) in cases {
        let mut vim = hundred_lines(line, top, 3);
        vim.keys(keys);
        assert_eq!(cursor_line(&vim), after, "{keys} from {top}");
        assert_eq!(vim.others, Vec::new(), "{keys} from {top}");
    }
    // `dH` は見えている一番上の行から消す（11〜20 行目の 10 行）
    let mut vim = hundred_lines(19, 10, 3);
    vim.keys("dH");
    assert_eq!(vim.text.as_str().lines().count(), 90);
    assert_eq!(cursor_line(&vim), 10);
}

/// 動かしたカーソルは列を保つ（短い行を通っても戻る）
#[test]
fn ctrl_e_keeps_the_column() {
    let mut vim = Harness::new("abc|def\nx\nabcdef\nabcdef");
    vim.viewport = Viewport {
        visible_lines: Some(VisibleLines::uniform(0..=1)),
        page_lines: 2,
        scroll_margin: 0,
        visible_text: None,
    };
    vim.keys("<C-e>");
    assert_eq!(vim.marked(), "abcdef\n|x\nabcdef\nabcdef");
    vim.keys("j");
    assert_eq!(vim.marked(), "abcdef\nx\nabc|def\nabcdef");
}
