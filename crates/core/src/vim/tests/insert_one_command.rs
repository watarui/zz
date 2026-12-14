//! Insert モードの `Ctrl-O`（Normal モードのコマンドを 1 つ打ち、Insert モードへ戻る）。
//! 期待値は Neovim 0.13（`nvim --clean`。`autoindent` `shiftwidth=4` `expandtab`）で打って確かめた。
//! 戻った所がわかるよう、戻ってから `y` を打って Esc で抜ける

use super::Harness;
use crate::vim::{Event, ModeKind};

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`。どれも Normal モードで終わる
const CASES: &[(&str, &str, &str)] = &[
    // 動くだけのコマンド: 動いた先から入力する。行末で押したら、行末に戻る
    ("ab|cd\nef gh", "ix<C-o>0y<Esc>", "|yabxcd\nef gh"),
    ("ab|cd\nef gh", "A<C-o>0y<Esc>", "|yabcd\nef gh"),
    // 1 文字の行の行末で押して、その文字の上から戻る: 行末へ。`0` `^` で動いたら行末で押したことを忘れる
    ("x|1", "OZ<C-o>hy<Esc>", "Z|y\nx1"),
    ("x|1", "OZ<C-o>g0y<Esc>", "Z|y\nx1"),
    ("x|1", "OZ<C-o>0y<Esc>", "|yZ\nx1"),
    ("x|1", "OZ<C-o>^y<Esc>", "|yZ\nx1"),
    ("x|1", "OZ<C-o>d0y<Esc>", "|yZ\nx1"),
    ("x|1", "OZ<C-o>v0<Esc>y<Esc>", "|yZ\nx1"),
    ("x|1", "OZ<C-o><C-v>0(g<C-a>Z<Esc>", "|ZZ\nx1"),
    ("ab|cd\nef gh", "ix<C-o>hy<Esc>", "ab|yxcd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>wy<Esc>", "abxcd\n|yef gh"),
    ("ab|cd\nef gh", "ix<C-o>ey<Esc>", "abxc|yd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>$y<Esc>", "abxcd|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>jy<Esc>", "abxcd\nef |ygh"),
    ("ab|cd\nef gh", "ix<C-o>Gy<Esc>", "abxcd\nef |ygh"),
    ("ab|cd\nef gh", "A<C-o>ggy<Esc>", "abcd|y\nef gh"),
    // 行末で押して下の行へ: 列は行末のまま（下の行の最後の文字の前）。動けなければ行末へ戻る
    ("ab|cd\nef gh", "A<C-o>jy<Esc>", "abcd\nef g|yh"),
    ("ab|cd\nef gh", "A<C-o>ky<Esc>", "abcd|y\nef gh"),
    ("ab\nc|d\nef\n\ngh", "A<C-o>ky<Esc>", "ab|y\ncd\nef\n\ngh"),
    ("ab|cd\nef gh", "ix<C-o>fey<Esc>", "abx|ycd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>/e<CR>y<Esc>", "abxcd\n|yef gh"),
    // 何もしないで戻る（Esc・コマンドラインを閉じる・打ちかけのキーを捨てる）
    ("ab|cd\nef gh", "ix<C-o><Esc>y<Esc>", "abx|ycd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>:<Esc>y<Esc>", "abx|ycd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>2<Esc>y<Esc>", "abx|ycd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>d<Esc>y<Esc>", "abx|ycd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>dy<Esc>", "ab|xcd\nef gh"),
    // 変えるコマンド。消して行末に残ったら、行末から
    ("ab|cd\nef gh", "ix<C-o>2xy<Esc>", "abx|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>Dy<Esc>", "abx|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>dwy<Esc>", "abx|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>Xy<Esc>", "ab|ycd\nef gh"),
    // カーソルより前を消すコマンド（`X` `db` `dF` `da"`）も、行末で押して最後の文字の上に残ったら・消して行末に
    // 残ったら、行末から
    ("ab|c", "A<C-o>Xy<Esc>", "ac|y"),
    ("abc d|ef", "A<C-o>dby<Esc>", "abc f|y"),
    ("abc d|ef", "A<C-o>dFcy<Esc>", "abf|y"),
    ("a|bc def", "i<C-o>Xy<Esc>", "|ybc def"),
    (" | ", "OZ<C-o>Xy<Esc>", " Z|y\n  "),
    ("|b7 009 \"q r\"", "IZ<C-o>da\"y<Esc>", "Zb7 009|y"),
    ("ab\nc|d\nef\n\ngh", "i<C-o>2Dy<Esc>", "ab\nc|y\n\ngh"),
    ("ab\nc|d\nef\n\ngh", "i<C-o>d}y<Esc>", "ab\nc|y\n\ngh"),
    ("ab|cd\nef gh", "ix<C-o>ddy<Esc>", "ef |ygh"),
    ("ab|cd\nef gh", "A<C-o>ddy<Esc>", "ef gh|y"),
    ("ab\nc|d\nef\n\ngh", "A<C-o>ddy<Esc>", "ab\nef|y\n\ngh"),
    ("abc\nd|e", "A<C-o>ddy<Esc>", "ab|yc"),
    ("ab|cd\nef gh", "i<C-o>~y<Esc>", "abC|yd\nef gh"),
    // `~` で行の最後の文字を変えたら行末から。Visual モードの `~` `g~` はカーソルを選択の始まりに置くだけなので、
    // 選択の始まりから
    ("b|ar", "a<C-o>~x<Esc>", "baR|x"),
    ("b|ar", "a<C-o>v~x<Esc>", "ba|xR"),
    ("b|ar", "a<C-o>vg~x<Esc>", "ba|xR"),
    ("b|arz", "a<C-o>v~x<Esc>", "ba|xRz"),
    ("ab\nc|d\nef\n\ngh", "i<C-o>3~y<Esc>", "ab\ncD|y\nef\n\ngh"),
    ("ab|cd\nef gh", "ix<C-o>rZy<Esc>", "abx|yZd\nef gh"),
    ("ab|cd\nef gh", "A<C-o>rZy<Esc>", "abcZ|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>Jy<Esc>", "abxcd|y ef gh"),
    ("ab|c\n\nd", "i<C-o>3Jy<Esc>", "abc|y d"),
    ("ab|c\n\nd", "i<C-o>gJy<Esc>", "abc|y\nd"),
    ("ab|c\n \nd", "i<C-o>vjJy<Esc>", "abc|y\nd"),
    ("    x1 \"q| r\"\n ", "I<C-o>Jy<Esc>", "    x1 \"q r\"|y"),
    (
        "    x1 \"q| r\"\n ",
        "I<C-o>:j<CR>y<Esc>",
        "    |yx1 \"q r\"",
    ),
    ("ab|cd\nef gh", "ix<C-o>>>y<Esc>", "   |y abxcd\nef gh"),
    ("ab|cd\nef gh", "A<C-o>>>y<Esc>", "    |yabcd\nef gh"),
    // `g$` は行の最後の段なら行末の後ろの列を覚え、`>` `<` のあとその列へ（Neovim の `coladvance`）
    ("a|bc", "iZ<C-o>>g$Z<Esc>", "    |ZaZbc"),
    ("  a|bc\nde", "iZ<C-o>>g$Z<Esc>", "      |ZaZbc\nde"),
    ("a|bc", "A<C-o>>g$Z<Esc>", "   |Z abc"),
    ("a|bc", "OZ<C-o>\"_>g$Z<Esc>", " |Z   Z\nabc"),
    ("a|bc", "iZ<C-o><g$Z<Esc>", "aZbc|Z"),
    // 列を保って移り、行末より右なら行末へ
    ("ab|cd\nef", "i<C-o>ddy<Esc>", "ef|y"),
    ("  fo|o", "i<C-o><<y<Esc>", "foo|y"),
    ("abcd|e\nfg", "i<C-o>Gy<Esc>", "abcde\nfg|y"),
    ("ab|cd\nef gh", "ix<C-o>:s/a/A/<CR>y<Esc>", "|yAbxcd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>] y<Esc>", "abx|ycd\n\nef gh"),
    // 貼り付け: 1 行の文字列なら貼った後ろから
    ("ab|cd\nef gh", "ylix<C-o>py<Esc>", "abxcc|yd\nef gh"),
    ("ab|cd\nef gh", "ylix<C-o>Py<Esc>", "abxc|ycd\nef gh"),
    ("ab|cd\nef gh", "ylA<C-o>Py<Esc>", "abccd|y\nef gh"),
    ("ab|cd\nef gh", "yyix<C-o>py<Esc>", "abxcd\n|yabcd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>\"ayyy<Esc>", "abx|ycd\nef gh"),
    // Visual モードの間は待ち、抜けたら戻る
    ("ab|cd\nef gh", "ix<C-o>vldy<Esc>", "abx|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>vl<Esc>y<Esc>", "abxc|yd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>v<Esc>y<Esc>", "abx|ycd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>Vdy<Esc>", "ef |ygh"),
    ("ab|cd\nef gh", "ix<C-o>vjdy<Esc>", "abx|yh"),
    ("ab|cd\nef gh", "A<C-o>vhdy<Esc>", "ab|y\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>vlly<Esc>", "ab|xcd\nef gh"),
    ("ab|cd\nef", "i<C-o>Vdy<Esc>", "ef|y"),
    // 選択が行末から始まっていたら（短い行へ `k`）、行末へ
    ("ab\nde|f", "A<C-o>vky<Esc>", "a|b\ndef"),
    ("ab\nde|f", "A<C-o>vkdy<Esc>", "ab|y"),
    ("ab\nde|f", "A<C-o>vk~y<Esc>", "ab|y\nDEF"),
    ("0x|1f\n ", "jIZ Z<C-o>vggUy<Esc>", "0x1f|y\n Z Z"),
    // 行単位の選択を文字単位のレジスタで置き換えたら、`p` は貼った行の頭、`gp` は次の行の頭。行をすべて選んだなら
    // `gp` は貼ったものの後ろ（改行で終わるテキストでも）
    ("ab|c", "yli<C-o>VpZ<Esc>", "|Zc"),
    ("ab|c\n", "yli<C-o>VpZ<Esc>", "|Zc\n"),
    ("a|b\ncd\nef\n", "yli<C-o>VjpZ<Esc>", "|Zb\nef\n"),
    ("a|b\ncd", "yli<C-o>VjpZ<Esc>", "|Zb"),
    ("ab\nc|d\n", "yli<C-o>VpZ<Esc>", "ab\n|Zd\n"),
    ("ab|c\nxy\n", "yli<C-o>VgpZ<Esc>", "c\n|Zxy\n"),
    ("ab\nc|d\n", "yli<C-o>VgpZ<Esc>", "ab\n|Zd\n"),
    ("ab|c\n", "yli<C-o>VgpZ<Esc>", "c|Z\n"),
    ("|abc\n", "ly$i<C-o>VgpZ<Esc>", "bc|Z\n"),
    ("|abc", "ly$i<C-o>VgpZ<Esc>", "bc|Z"),
    // 行末から（`A`）なら、貼った行の最後の文字に戻ったときだけ行末へ（Neovim の `ins_at_eol`）
    ("ab|c\nxy", "ylA<C-o>VpZ<Esc>", "c|Z\nxy"),
    ("|abc\nxy", "yyA<C-o>VpZ<Esc>", "|Zabc\nxy"),
    ("|abc\nxy", "ylA<C-o>VgpZ<Esc>", "a\n|Zxy"),
    // 何も打っていない自動の字下げは消す（列は字下げの後ろのまま）
    ("    a|b\ncd", "o<C-o>:<Esc>y<Esc>", "    ab\n|y\ncd"),
    ("    a|b\ncd", "o<C-o>ky<Esc>", "    |yab\n\ncd"),
    // 矩形の挿入はほかの行にも入れ、`I` `A` なら矩形の左上から
    (
        "a|bc\ndef\nghi",
        "<C-v>jIx<C-o>:<Esc>y<Esc>",
        "a|yxbc\ndxef\nghi",
    ),
    (
        "a|bc\ndef\nghi",
        "<C-v>jcx<C-o>:<Esc>y<Esc>",
        "ax|yc\ndxf\nghi",
    ),
    // 回数付きの入力の残りは足さない
    ("ab|cd\nef gh", "3ix<C-o>0y<Esc>", "|yabxcd\nef gh"),
    // `.` は、戻ってから打った入力を `i` で（何も打たなければ、コマンドか前の入力）
    ("ab|cd\nef gh", "ix<C-o>0y<Esc>.", "|yyabxcd\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>0y<Esc>j.", "yabxcd\n|yef gh"),
    ("ab|cd\nef gh", "3ix<C-o>0y<Esc>j.", "yabxcd\n|yef gh"),
    ("ab|cd\nef gh", "ix<C-o>0<Esc>j.", "abxcd\n|xef gh"),
    ("ab|cd\nef gh", "ix<C-o>x<Esc>.", "ab|d\nef gh"),
    ("ab|cd\nef gh", "ix<C-o>xy<Esc>.", "abx|yyd\nef gh"),
    // マクロも `Ctrl-O` ごと再生する
    ("ab|cd\nef gh", "qaix<C-o>0y<Esc>qj@a", "yabxcd\n|yxef gh"),
    ("ab|cd\nef gh", "qaA!<C-o>0-<Esc>jq@a", "-abcd!\n|-ef gh!"),
];

#[test]
fn ctrl_o_runs_one_normal_command_and_comes_back() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys:?} on {before:?}");
    }
}

/// 戻ってまだ何も打たないうちに `Ctrl-R` で貼った（打たずに貼る）ものは、`".` に残さない。何も打たずに抜けたら
/// `".` は `Ctrl-O` の前の入力のまま、続けて打ったら打ち始めた所から（Neovim 0.13 と同じ）
const PUT_AFTER_COMING_BACK: &[(&str, &str, &str)] = &[
    ("a|b\ncd", "yjiX<C-o>0<C-r>0<Esc>G\".p", "ab\ncd\naXb\nc|Xd"),
    (
        "a|b\ncd",
        "yjiX<C-o>0<C-r>0Y<Esc>G\".p",
        "ab\ncd\nYaXb\nc|Yd",
    ),
    (
        "a|b\ncd",
        "yjiX<C-o>0<C-r>0<C-r>0Y<Esc>G\".p",
        "ab\ncd\nab\ncd\nYaXb\nc|Yd",
    ),
    ("a|b\ncd", "yiwiX<C-o>0<C-r><C-o>0<Esc>G\".p", "abXab\ncd|X"),
    (
        "a|b\ncd",
        "yiwiX<C-o>0<C-r><C-o>0Y<Esc>G\".p",
        "abYXab\ncd|Y",
    ),
    // 打ってから貼ったものは残す
    (
        "a|b\ncd",
        "yiwiX<C-o>0Y<C-r><C-o>0<Esc>G\".p",
        "YabXab\ncdYa|b",
    ),
];

#[test]
fn a_put_right_after_coming_back_is_not_the_last_insert() {
    for (before, keys, after) in PUT_AFTER_COMING_BACK {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys:?} on {before:?}");
    }
}

/// コマンドを待つ間は Normal モードで、ステータスバーに `(insert)` を出す。打ち終えたら Insert モード
#[test]
fn the_status_shows_insert_until_the_command_is_done() {
    let mut vim = Harness::new("ab|cd");
    vim.keys("i<C-o>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.vim.pending_keys(), "(insert)");
    vim.keys("2d");
    assert_eq!(vim.vim.pending_keys(), "(insert) 2d");
    vim.keys("l");
    assert_eq!(vim.mode(), ModeKind::Insert);
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.marked(), "ab|");
}

/// `Ctrl-O` から入った Visual モードを Vim の外で抜けても（検索バーが一致を選んだ・マウスで押した）、キーで抜けた
/// ときと同じく Insert モードへ戻り、`(insert)` を残さない（Neovim も、`Ctrl-O v` の Visual モードを抜ければ
/// Insert モード）。押した所が行末なら、行末から打つ（Normal モードの位置に丸めない）
#[test]
fn leaving_visual_entered_with_ctrl_o_from_outside_comes_back_to_insert() {
    // 検索バー: Shell が Visual モードを抜けさせ、一致を選ぶ（ここではカーソルを置く）
    let mut vim = Harness::new("ab|cd ef");
    vim.keys("i<C-o>vl");
    vim.drop_visual();
    vim.set_selection(5..5);
    assert_eq!(vim.mode(), ModeKind::Insert);
    assert_eq!(vim.vim.pending_keys(), "");
    vim.keys("y<Esc>");
    assert_eq!(vim.marked(), "abcd |yef");
    // `.` は戻ってから打った入力を `i` で（キーで戻ったときと同じ）
    vim.keys(".");
    assert_eq!(vim.marked(), "abcd |yyef");
    // マウスで押した（選択が空になった）
    for (clicked, after) in [(6, "abcd e|yf"), (7, "abcd ef|y")] {
        let mut vim = Harness::new("ab|cd ef");
        vim.keys("i<C-o>vl");
        vim.set_selection(clicked..clicked);
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Insert, "{clicked}");
        assert_eq!(vim.vim.pending_keys(), "", "{clicked}");
        vim.keys("y<Esc>");
        assert_eq!(vim.marked(), after, "{clicked}");
    }
    // キーで抜けるもの（Esc・`v`・Visual の `gt`）は、今までどおり戻る
    for keys in ["i<C-o>vl<Esc>", "i<C-o>vlv", "i<C-o>vlgt"] {
        let mut vim = Harness::new("ab|cd ef");
        vim.keys(keys);
        assert_eq!(vim.mode(), ModeKind::Insert, "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
    }
    // Visual モードでない `Ctrl-O` の待ちは、マウスで押しても待ったまま（コマンドを打っていない）
    let mut vim = Harness::new("ab|cd ef");
    vim.keys("i<C-o>");
    vim.set_selection(6..6);
    vim.handle(Event::SelectionChanged);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.vim.pending_keys(), "(insert)");
}

/// コマンドが自分で Insert モードに入ったら、そのまま（抜けたら Normal モード）
#[test]
fn a_command_that_starts_insert_mode_just_continues() {
    let mut vim = Harness::new("ab|cd\nef");
    vim.keys("ix<C-o>oy<Esc>");
    assert_eq!(vim.marked(), "abxcd\n|y\nef");
    assert_eq!(vim.mode(), ModeKind::Normal);
    vim.keys("j.");
    assert_eq!(vim.marked(), "abxcd\ny\nef\n|y");
}

/// 元に戻すとき、カーソルはエディタが置く（戻した所から入力する）
#[test]
fn undo_comes_back_where_the_editor_puts_the_cursor() {
    let mut vim = Harness::new("ab|cd");
    vim.keys("ix<C-o>uy<Esc>");
    assert_eq!(vim.marked(), "ab|ycd");
}

/// 戻ってすぐ `jk` で抜けたら、何も打っていない（`.` はコマンドのまま。zz の設定の `jk` を Neovim の
/// `inoremap jk <Esc>` と同じに）。`j` で始めて抜けなければ、`j` から `.` に残す
#[test]
fn leaving_with_jk_right_after_coming_back_types_nothing() {
    let mut vim = Harness::new("ab|cd\nef");
    vim.keys("i<C-o>xjk.");
    assert_eq!(vim.marked(), "a|d\nef");
    let mut vim = Harness::new("ab|cd\nef");
    vim.keys("i<C-o>0jx<Esc>j.");
    assert_eq!(vim.marked(), "jxabcd\nej|xf");
}

/// `Ctrl-O` で打った `:norm` は、Shell がキーを押し終えてから（[`Event::NormalKeysFinished`]）Insert モードへ戻る。
/// 戻る所は、ほかのコマンドと同じ決まり（行末で押して最後の文字の上なら行末、`$` のあとは行末）。
/// 期待値は Neovim 0.13 で確かめた（`feedkeys(…, "tx")`）
#[test]
fn normal_typed_after_ctrl_o_comes_back_to_insert_mode() {
    // （前のテキスト, `:norm` までのキー, `:norm` のキー, あとのテキスト）
    let cases: &[(&str, &str, &str, &str)] = &[
        ("a|bc", "i", "x", "a|yc"),
        ("a|bcd", "i", "2x", "a|yd"),
        ("a|bc", "A", "x", "ab|y"),
        ("a|bc", "A", "h", "a|ybc"),
        ("a|bc", "i", "$", "abc|y"),
        ("a|bc\ndef", "i", "j", "abc\nd|yef"),
        ("a|bc", "i", "ix", "a|yxbc"),
    ];
    for (before, start, keys, after) in cases {
        let mut vim = Harness::new(before);
        vim.keys(&format!("{start}<C-o>:norm {keys}<CR>"));
        // Shell の `:norm` の代わりに、キーを押して Esc で終え、押し終えたことを知らせる
        vim.vim.normal_keys_started();
        vim.keys(&format!("{keys}<Esc>"));
        vim.handle(Event::NormalKeysFinished);
        assert_eq!(
            vim.mode(),
            ModeKind::Insert,
            "{start} {keys:?} on {before:?}"
        );
        vim.keys("y<Esc>");
        assert_eq!(vim.marked(), *after, "{start} {keys:?} on {before:?}");
    }
}

/// `:norm` が押したキーの中の `Ctrl-O`（`:norm @q` の q に入っている `i<C-o>dw`）は、`:norm` を押し終えるのを待たず、
/// コマンドを打ち終えたら Insert モードへ戻る。`:norm` の最後の Esc で Normal モードに戻って終わる（Neovim と同じ）
#[test]
fn ctrl_o_pressed_by_normal_does_not_wait_for_it_to_finish() {
    let mut vim = Harness::new("|ab cd");
    vim.keys("qqi<C-o>dw<Esc>q");
    vim.keys(":norm @q<CR>");
    vim.vim.normal_keys_started();
    vim.keys("@q<Esc>");
    vim.handle(Event::NormalKeysFinished);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.vim.one_command, None);
}

/// Insert モードの `Ctrl-O` のあとの `q` で記録を止めたマクロには、その `Ctrl-O` を入れない。再生すると Insert モードで
/// 終わり、そのあと打った文字はそのまま入る。抜けたあとの `.` は、マクロの中で始めた入力から繰り返す（Neovim と同じ）
#[test]
fn a_macro_stopped_after_ctrl_o_leaves_the_ctrl_o_out() {
    let mut vim = Harness::new("|a\nb1\nc");
    vim.keys("qqAx<C-o>qy<Esc>");
    assert_eq!(vim.marked(), "ax|y\nb1\nc");
    vim.keys("j@q0Z<Esc>");
    assert_eq!(vim.marked(), "axy\nb1x0|Z\nc");
    vim.keys("j.");
    assert_eq!(vim.marked(), "axy\nb1x0Z\ncx0|Z");
}
