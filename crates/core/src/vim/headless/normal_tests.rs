//! `:norm` と `:g/…/norm`: 画面のないエディタが行ごとにキーを押す（[`super::HeadlessEditor::run_normal`]）。
//! 期待値は Neovim で確かめた（ほかに書いたものを除く）

use crate::key::{Key, KeyInput, Millis};
use crate::text::TextSource as _;
use crate::vim::harness::Harness;
use crate::vim::{CommandLineKind, Editing, HeadlessEditor, ModeKind, Taken, VimEffect};

/// カーソルの行と列（1 から。ステータスバーと同じく、列は行頭からの文字の数。ここで使うテキストにタブはない）
fn place(vim: &Harness) -> String {
    let text = vim.text().whole();
    let before = &text[..vim.shown_cursor()];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    format!("{line}:{column}")
}

/// `text` を開いて `keys` を打ったあとの、本文とカーソル（`行:列`）
fn after(text: &str, keys: &str) -> (String, String) {
    let mut vim = Harness::new(text);
    vim.keys(keys);
    (vim.text().whole().into_owned(), place(&vim))
}

/// `cases` の `(打つキー, 本文, カーソル)` をそれぞれ `text` を開いて打ち、本文とカーソルと、Normal モードに戻って
/// いることを比べる
fn assert_after_keys(text: &str, cases: &[(&str, &str, &str)]) {
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys, ..)| {
            let mut vim = Harness::new(text);
            vim.keys(keys);
            let shown = (vim.text().whole().into_owned(), place(&vim), vim.mode());
            (keys, shown)
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys, text, place)| {
            (
                keys,
                (text.to_string(), place.to_string(), ModeKind::Normal),
            )
        })
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn norm_runs_keys_on_each_line() {
    let mut vim = Harness::new("|a\nb\nc\n");
    vim.keys(":%norm A;<CR>");
    assert_eq!(vim.text().whole(), "a;\nb;\nc;\n");
    assert_eq!(vim.mode(), ModeKind::Normal);
    // 行が増えても、次はずれた先の元の行で押す
    vim.keys(":%norm yyp<CR>");
    assert_eq!(vim.text().whole(), "a;\na;\nb;\nb;\nc;\nc;\n");
    // 行が減っても同じ（元の 1〜4 行目をそれぞれ消す）
    vim.keys(":1,4norm dd<CR>");
    assert_eq!(vim.text().whole(), "c;\nc;\n");
}

/// `:g/x/norm` は一致した行ごとにキーを押す。行を足したり消したりしても、あとの行を見失わない
/// （期待値は Vim 9.1 で確かめた）
#[test]
fn global_normal_runs_keys_on_each_matching_line() {
    for (typed, expected) in [
        (":g/x/norm A;<CR>", "a\nxb;\nc\nxd;\n"),
        (":g/x/normal Iy<CR>", "a\nyxb\nc\nyxd\n"),
        (":g/x/norm dd<CR>", "a\nc\n"),
        (":g/x/norm yyp<CR>", "a\nxb\nxb\nc\nxd\nxd\n"),
        (":v/x/norm A!<CR>", "a!\nxb\nc!\nxd\n"),
    ] {
        let mut vim = Harness::new("|a\nxb\nc\nxd\n");
        vim.keys(typed);
        assert_eq!(vim.text().whole(), expected, "{typed}");
    }
}

/// 範囲のない `:norm` は、今のカーソルのままキーを押す（行頭へ動かない。`$` で決めた上下に動く列も保つ）。範囲が
/// あれば（`:.norm` `:1norm` `:%norm`、Visual モードから開いた `:norm`、`:g/…/norm`）、各行の行頭から押す。
/// `@:` で繰り返しても同じ
#[test]
fn norm_without_a_range_presses_the_keys_at_the_cursor() {
    let text = "|abc\ndefgh\nij\n";
    let cases = [
        ("$:norm x<CR>", "ab\ndefgh\nij\n", "1:2"),
        ("$:norm jx<CR>", "abc\ndefg\nij\n", "2:4"),
        ("$:norm j<CR>", "abc\ndefgh\nij\n", "2:5"),
        // Insert モードを抜けたあとの桁（行の終わりを越えた所から 1 つ戻る）
        ("$:norm ay<CR>", "abcy\ndefgh\nij\n", "1:4"),
        ("$:norm a<CR>", "abc\ndefgh\nij\n", "1:3"),
        ("$:norm A<CR>j", "abc\ndefgh\nij\n", "2:3"),
        ("l:norm a<CR>", "abc\ndefgh\nij\n", "1:2"),
        ("$:norm x<CR>j$@:", "ab\ndefg\nij\n", "2:4"),
        ("$:norm x<CR>u", "abc\ndefgh\nij\n", "1:3"),
        // `''` とジャンプリストは `G` で覚えたまま
        ("jG$:norm x<CR>''", "abc\ndefgh\ni\n", "2:1"),
        ("jG$:norm x<CR><C-o>", "abc\ndefgh\ni\n", "2:1"),
        ("$:norm x<CR><C-o>", "ab\ndefgh\nij\n", "1:2"),
        // 範囲があれば行頭から
        ("$:.norm x<CR>", "bc\ndefgh\nij\n", "1:1"),
        ("j$:1norm x<CR>", "bc\ndefgh\nij\n", "1:1"),
        ("$:3norm x<CR>", "abc\ndefgh\nj\n", "3:1"),
        ("$:%norm x<CR>", "bc\nefgh\nj\n", "3:1"),
        ("lvj:norm x<CR>", "bc\nefgh\nij\n", "2:1"),
        ("l:g/e/norm x<CR>", "abc\nefgh\nij\n", "2:1"),
        ("$:.norm x<CR>j$@:", "bc\nefgh\nij\n", "2:1"),
        ("jG$:.norm x<CR><C-o>", "abc\ndefgh\nj\n", "2:1"),
        // 元に戻すと、範囲があってもなくても `:` を打つ前のカーソル（Visual モードから開いたなら `v` の前）
        ("$:.norm x<CR>u", "abc\ndefgh\nij\n", "1:3"),
        ("$:3norm x<CR>u", "abc\ndefgh\nij\n", "1:3"),
        ("$:norm hx<CR>u", "abc\ndefgh\nij\n", "1:3"),
        ("lvj:norm x<CR>u", "abc\ndefgh\nij\n", "1:2"),
        ("l:g/e/norm x<CR>u", "abc\ndefgh\nij\n", "1:2"),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys, ..)| (keys, after(text, keys)))
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys, text, place)| (keys, (text.to_string(), place.to_string())))
        .collect();
    assert_eq!(actual, expected);
}

/// Insert モードの `Ctrl-O` で打った `:norm` は、キーを押し終えたら Insert モードへ戻る
#[test]
fn norm_typed_after_ctrl_o_comes_back_to_insert_mode() {
    let mut vim = Harness::new("|abc\n");
    vim.keys("li<C-o>:norm x<CR>");
    assert_eq!(vim.mode(), ModeKind::Insert);
    vim.keys("y<Esc>");
    assert_eq!(vim.text().whole(), "ayc\n");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// `:norm` が各行の行頭へ動くのは、飛ぶ移動として覚えない（`Ctrl-O` で戻らない）
#[test]
fn norm_keeps_its_moves_to_the_lines_out_of_the_jump_list() {
    let mut vim = Harness::new("|a\nb\nc\n");
    vim.keys(":%norm A;<CR>");
    let after = vim.shown_cursor();
    vim.keys("<C-o>");
    assert_eq!(vim.shown_cursor(), after);
}

/// `:g/pattern/norm` は始める前の位置を 1 度だけ覚え、中のキーの飛ぶ移動（`gg`）は覚えない
#[test]
fn global_norm_keeps_the_jumps_of_its_keys_out_of_the_jump_list() {
    let mut vim = Harness::new("|a\nb\nc\n");
    vim.keys(":g/c/norm gg<CR>");
    assert_eq!(vim.shown_cursor(), 0);
    vim.keys("<C-o>");
    assert_eq!(vim.shown_cursor(), 0);
    // `:norm` だけなら、中のキーの飛ぶ移動は覚える
    vim.keys(":3norm gg<CR><C-o>");
    assert_eq!(vim.shown_cursor(), "a\nb\n".len());
}

/// `text` を開いて `keys` を打ったあとの、本文とカーソルの行（0 始まり）
fn after_keys(text: &str, keys: &str) -> (String, usize) {
    let mut vim = Harness::new(text);
    vim.keys(keys);
    let after = vim.text().whole().into_owned();
    let line = after[..vim.shown_cursor()].matches('\n').count();
    (after, line)
}

/// `:g/pattern/norm` のあとの `''`: 最初の行の最初のコマンドを打ち終えたときのカーソルが始める前の位置と同じなら、
/// `''` は 1 つ前のものに戻る（Neovim の `checkpcmark`。最後のカーソルとは比べない）
#[test]
fn global_norm_settles_the_context_mark_after_its_first_command() {
    for (keys, text, line) in [
        // 始めた 3 行目で `0` を打つと同じ位置なので、`''` は `3G` の前の 1 行目
        ("3G:g/c/norm 0<CR>''", "a\nb\nc\n", 0),
        // 1 行目へ動いたので、`''` は始めた 3 行目
        ("3G:g/a/norm 0<CR>''", "a\nb\nc\n", 2),
        // 最初のコマンド `j` で始めた位置へ戻る（そのあとの `k` で離れても、比べるのは `j` のあと）
        ("3G:g/b/norm jk<CR>''", "a\nb\nc\n", 0),
        // Insert モードのコマンドは抜けてから比べる（`ix` のあとのカーソルは始めた位置）
        ("3G:g/c/norm ix<CR>''", "a\nb\nxc\n", 0),
        ("3G:g/c/norm Ax<CR>''", "a\nb\ncx\n", 2),
        // 比べるのは最初の行だけ（1 行目で同じ位置なので、`''` は `gg` の前の 3 行目）
        ("3Ggg:g/[ab]/norm 0<CR>''", "a\nb\nc\n", 2),
    ] {
        let after = after_keys("|a\nb\nc\n", keys);
        assert_eq!(after, (text.to_string(), line), "{keys}");
    }
}

/// `:g/pattern/norm` の最初のコマンドが `@q` か `.` なら、zz は再生し終えたカーソルで `''` を決める（Neovim と
/// 違えている。Neovim は再生の前のカーソルで比べるので、どちらも `''` は `G` の前の行: 1 つめは 1 行目、
/// 2 つめは 2 行目。Neovim で確かめた）。打ったキーで同じに動けば、Neovim と同じ
#[test]
fn global_norm_starting_with_a_replay_settles_the_context_mark_after_the_replay() {
    for (keys, text, line) in [
        // マクロ q は `k`。再生して 2 行目へ動いたので、`''` は始めた 3 行目
        ("jqqkq3G:g/c/norm @q<CR>''", "a\nb\nc\n", 2),
        // `.` は `ox<Esc>`。再生して足した 5 行目へ動いたので、`''` は始めた 4 行目。打ったキーなら Neovim と同じ
        ("ox<Esc>4G:g/c/norm .<CR>''", "a\nx\nb\nc\nx\n", 3),
        ("ox<Esc>4G:g/c/norm ox<CR>''", "a\nx\nb\nc\nx\n", 3),
    ] {
        let after = after_keys("|a\nb\nc\n", keys);
        assert_eq!(after, (text.to_string(), line), "{keys}");
    }
}

/// `:norm` で `c)` のあとに Insert モードを抜けた `''` は、次の行へ動く前のカーソルで決める（抜けたあとのカーソルが
/// `''` と同じなので、どの行でも 1 つ前のものに戻る）
#[test]
fn norm_settles_the_context_mark_before_moving_to_the_next_line() {
    let text = "|a. b\nc. d\ne. f\ng. h\n";
    for (keys, changed, line) in [
        ("2G4G:1,3norm c)x<CR>''", "xb\nxd\nxf\ng. h\n", 1),
        ("2G4G:%norm c)x<CR>''", "xb\nxd\nxf\nxh\n", 1),
        ("3G4G:1,2norm c)x<CR>''", "xb\nxd\ne. f\ng. h\n", 2),
    ] {
        let after = after_keys(text, keys);
        assert_eq!(after, (changed.to_string(), line), "{keys}");
    }
}

/// `:norm` の中で開くコマンドラインのテストで開く本文
const NORM_TEXT: &str = "|x a\nb a\nc b\n";

/// [`NORM_TEXT`] を開いて `keys` を打ったあとの、本文・カーソル（`行:列`）・モード・コマンドラインが開いているか
fn after_norm(keys: &str) -> (String, String, ModeKind, bool) {
    let mut vim = Harness::new(NORM_TEXT);
    vim.keys(keys);
    let open = vim.vim.command_line().is_some();
    (
        vim.text().whole().into_owned(),
        place(&vim),
        vim.mode(),
        open,
    )
}

/// `:norm` のキーの中で開いたコマンドライン（`:` `/` `?`）が行のキーの終わりまで開いていれば、取りやめる
/// （`:help :normal`。Enter で確定していないので走らせない）。そのあとの文字は本文に入れず、打ち終えたら Normal
/// モードで、コマンドラインは開いていない。開く前のキーは押し、Insert モードの中の `:` `/` `?` は文字として入る
#[test]
fn norm_cancels_a_command_line_left_open_by_its_keys() {
    let text = "x a\nb a\nc b\n";
    let cases = [
        (":%norm :s/a/x/<CR>", text, "3:1"),
        (":1,2norm /b<CR>", text, "2:1"),
        (":2,3norm ?b<CR>", text, "3:1"),
        (":g/b/norm :s/a/x/<CR>", text, "3:1"),
        (":%norm x/b<CR>", " a\n a\n b\n", "3:1"),
        // Visual モードから開いたコマンドラインも取りやめ、抜ける Esc で Normal モードへ
        (":%norm wv:s/a/x/<CR>", text, "3:3"),
        (
            ":%norm ia:b/c?d<CR>",
            "a:b/c?dx a\na:b/c?db a\na:b/c?dc b\n",
            "3:7",
        ),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys, ..)| (keys, after_norm(keys)))
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys, text, place)| {
            let after = (text.to_string(), place.to_string(), ModeKind::Normal, false);
            (keys, after)
        })
        .collect();
    assert_eq!(actual, expected);
}

/// `:norm` で取りやめたコマンドラインは、`''` も最後の検索（`n` で探すもの）も変えない（`:g` の中なら、最初の
/// コマンドを打ち終えたときに `''` を決める）。`@:` で繰り返した `:norm` の中で取りやめたあとも、続けて打つキーは
/// Vim に届く
#[test]
fn norm_cancelling_a_command_line_keeps_the_context_mark_and_the_last_search() {
    let text = "x a\nb a\nc b\n";
    let cases = [
        ("3Ggg:1,2norm /b<CR>''", text, "3:1"),
        ("3Ggg:1,2norm :s/a/x/<CR>''", text, "3:1"),
        ("2Ggg:g/x/norm :s/a/b/<CR>''", text, "2:1"),
        // 最後の検索は `c` のまま（`b` なら 3 行目の `b` へ）
        ("/c<CR>gg:1,2norm /b<CR>n", text, "3:1"),
        // 取りやめたコマンドラインに、続けて打つキーを取られない
        (":1,2norm /b<CR>gg@:x", "x a\n a\nc b\n", "2:1"),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys, ..)| {
            let (text, place, ..) = after_norm(keys);
            (keys, text, place)
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys, text, place)| (keys, text.to_string(), place.to_string()))
        .collect();
    assert_eq!(actual, expected);
}

/// `:norm` のキーで開いたコマンドラインは、呼ぶ側に開くと頼まない（頼むのは打った `:` の分だけ）
#[test]
fn norm_does_not_ask_to_open_a_command_line_for_its_keys() {
    for command in ["%norm :s/a/x/", "1,2norm /b", "g/b/norm ?b"] {
        let mut vim = Harness::new(NORM_TEXT);
        vim.keys(&format!(":{command}<CR>"));
        assert_eq!(
            vim.others,
            [VimEffect::OpenCommandLine(CommandLineKind::Ex)],
            "{command}"
        );
        assert_eq!(vim.text().whole(), "x a\nb a\nc b\n", "{command}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{command}");
    }
}

/// マクロを記録している間に走った `:norm`・`:g/…/norm` は、打った `:norm …` の確定だけを記録に残し、`:norm` が
/// 押したキーは残さない。`:norm` の中で始めた記録も、`:norm` が押したキーは残さず、そのあとに打ったキーから残す。
/// `:norm` の中の `q` で止めた記録には、打った `:norm …` の確定までが残る。`:norm` のあとの `.` は、`:norm` が
/// 押した変更を繰り返す（レジスタは、`q` が `:norm Ax^M` か `:g/b/norm Ax^M`、`w` が `@q`・`jAz^[`・空・
/// `x:norm q^M`・`x:norm jq^M`）
#[test]
fn macros_keep_the_typed_norm_but_not_the_keys_it_presses() {
    let cases = [
        ("qq:norm Ax<CR>qj@q", "ax\nbx\nc\n", "2:2"),
        ("qq:norm Ax<CR>q:2,3norm @q<CR>", "ax\nbx\ncx\n", "3:2"),
        ("qq:g/b/norm Ax<CR>qG@q", "a\nbxx\nc\n", "2:3"),
        ("qq:norm Ax<CR>qjqw@qqj@w", "ax\nbx\ncx\n", "3:2"),
        ("qq:norm Ax<CR>qj.", "ax\nbx\nc\n", "2:2"),
        ("qq:norm Ax<CR>qj@q.", "ax\nbxx\nc\n", "2:3"),
        (":norm qwAy<CR>jAz<Esc>qgg@w", "ay\nbzz\nc\n", "2:3"),
        (":norm qwxq<CR>j@w", "\nb\nc\n", "2:1"),
        ("qwx:norm q<CR>j@w", "\n\nc\n", "2:1"),
        ("qwx:norm jq<CR>j@w", "\nb\n\n", "3:1"),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys, ..)| (keys, after("|a\nb\nc\n", keys)))
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys, text, place)| (keys, (text.to_string(), place.to_string())))
        .collect();
    assert_eq!(actual, expected);
}

/// `:norm` のキーの中の `u` は、それまでのこの `:norm` の変更を戻し、カーソルを Neovim と同じ所に置く（`:2norm` の
/// 中で戻すと、`:` を打つ前のカーソル）
#[test]
fn undo_inside_norm_puts_the_cursor_like_neovim() {
    let text = "abc\ndefg\nhij\n";
    assert_after_keys(
        &format!("|{text}"),
        &[
            ("l:norm xu<CR>", text, "1:2"),
            ("l$:norm xu<CR>", text, "1:3"),
            ("ll:norm xxu<CR>", text, "1:3"),
            (":norm lxhu<CR>", text, "1:1"),
            ("lj:%norm $xu<CR>", text, "3:3"),
            ("l:2norm $xu<CR>", text, "1:2"),
            ("l:%norm xu<CR>u", text, "3:1"),
        ],
    );
}

/// `:g/pattern/norm @q` の q が Insert モードの `Ctrl-O` を含むとき。q が `Ctrl-O` のコマンドまで打ち終えるなら、
/// 打ったキーと同じ。q が `Ctrl-O` で終わる（`Ctrl-O` のあとの `q` で記録を止めた）なら、`:norm` の残りのキーは
/// Insert モードで入り、行のキーが終わったら Normal モードへ戻る
#[test]
fn global_norm_plays_a_macro_with_insert_ctrl_o_like_neovim() {
    assert_after_keys(
        "|a\nb1\nc\nb2\n",
        &[
            (
                "qqAx<C-o>0y<Esc>q:g/b/norm @q<CR>",
                "yax\nyb1x\nc\nyb2x\n",
                "4:1",
            ),
            (
                "qqAx<C-o>0y<Esc>q:g/b/norm @q<CR>u",
                "yax\nb1\nc\nb2\n",
                "1:1",
            ),
            (
                "qqAx<C-o>qy<Esc>:g/b/norm @q<CR>",
                "axy\nb1x\nc\nb2x\n",
                "4:3",
            ),
            (
                "qqAx<C-o>qy<Esc>:g/b/norm @qZ<CR>",
                "axy\nb1xZ\nc\nb2xZ\n",
                "4:4",
            ),
            (
                "qqAx<C-o>qy<Esc>:g/b/norm @q<CR>u",
                "axy\nb1\nc\nb2\n",
                "1:3",
            ),
            (
                "qqAx<C-o>qy<Esc>:%norm @qZ<CR>",
                "axyxZ\nb1xZ\ncxZ\nb2xZ\n",
                "4:4",
            ),
        ],
    );
}

/// 回数を付けた `:` で開いて打った `:norm` は、範囲の行に押す。行の数を越える範囲は当てない（E16）。Visual モード
/// からは回数を使わず選んだ行に、Esc で閉じれば回数は残らない。Insert モードの `Ctrl-O` のあとも同じ。`":` と `@:`
/// は範囲ごと、マクロは打った回数と `:` を残す（再生すると、そのときの行から数える）。`":` は `.,.+2norm x`、
/// マクロのレジスタは `3:norm x^M`
#[test]
fn a_counted_colon_runs_normal_on_the_counted_lines() {
    let counted = "|abc\ndef\nghi\njkl\nmno\n";
    let long = "|abc\ndef\nghi\njkl\nmno\npqr\nstu\nvwx\n";
    let cases = [
        (counted, "l3:norm x<CR>", "bc\nef\nhi\njkl\nmno\n", "3:1"),
        (counted, "j1:norm x<CR>", "abc\nef\nghi\njkl\nmno\n", "2:1"),
        (counted, "j4:norm x<CR>", "abc\nef\nhi\nkl\nno\n", "5:1"),
        (
            counted,
            "jl9:norm x<CR>",
            "abc\ndef\nghi\njkl\nmno\n",
            "2:2",
        ),
        (counted, "vj3:norm x<CR>", "bc\nef\nghi\njkl\nmno\n", "2:1"),
        (counted, "jl3:<Esc>x", "abc\ndf\nghi\njkl\nmno\n", "2:2"),
        (
            counted,
            "ji<C-o>3:s/^./Z/<CR>Y<Esc>",
            "abc\nZef\nZhi\nYZkl\nmno\n",
            "4:1",
        ),
        (
            counted,
            "l3:norm x<CR>G\":p",
            "bc\nef\nhi\njkl\nm.,.+2norm xno\n",
            "5:12",
        ),
        (
            long,
            "qa3:norm x<CR>qj@a",
            "bc\nef\nhi\nkl\nno\nqr\nstu\nvwx\n",
            "6:1",
        ),
        (
            long,
            "qa3:norm x<CR>q@a",
            "bc\nef\ni\nkl\nno\npqr\nstu\nvwx\n",
            "5:1",
        ),
        (
            long,
            "l3:norm x<CR>j@:",
            "bc\nef\nhi\nkl\nno\nqr\nstu\nvwx\n",
            "6:1",
        ),
        (
            long,
            "l3:norm x<CR>j.",
            "bc\nef\nhi\nkl\nmno\npqr\nstu\nvwx\n",
            "4:1",
        ),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(before, keys, ..)| (keys, after(before, keys)))
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(_, keys, text, place)| (keys, (text.to_string(), place.to_string())))
        .collect();
    assert_eq!(actual, expected);
}

// MARK: 元に戻す

/// `:norm` の全部の行で 1 段
#[test]
fn norm_is_one_step() {
    let mut vim = Harness::new("|a\nb\nc\n");
    vim.keys(":%norm Ax<CR>");
    assert_eq!(vim.text().whole(), "ax\nbx\ncx\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "a\nb\nc\n");
    vim.keys("<C-r>");
    assert_eq!(vim.text().whole(), "ax\nbx\ncx\n");
}

/// `abc` で `x` のあと `:norm xu` は、`:norm` の中の `x` だけを戻す（前の `x` は戻さない）。続けて `u` で前の `x` を戻す
#[test]
fn norm_x_u_undoes_only_its_own_change() {
    let mut vim = Harness::new("|abc\n");
    vim.keys("x:norm xu<CR>");
    assert_eq!(vim.text().whole(), "bc\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "abc\n");
    vim.keys("<C-r>");
    assert_eq!(vim.text().whole(), "bc\n");
    vim.keys("<C-r>");
    assert_eq!(
        vim.text().whole(),
        "c\n",
        "`:norm` の中で戻した `x` もやり直せる"
    );
}

/// 別の行の `:2norm xu` も、その行の `x` だけを戻す（前の行の `x` の位置に文字を入れない）
#[test]
fn norm_x_u_on_another_line() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("x:2norm xu<CR>");
    assert_eq!(vim.text().whole(), "b\ncd\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "ab\ncd\n");
}

/// `:norm xux` は `x` 1 回分が残り、`u` 1 回で戻る（`u` のあとの変更は新しい段）
#[test]
fn norm_x_u_x_leaves_one_step() {
    let mut vim = Harness::new("|abc\n");
    vim.keys("x:norm xux<CR>");
    assert_eq!(vim.text().whole(), "c\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "bc\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "abc\n");
}

/// `:%norm xu` と `:norm ddu` は何も変えない
#[test]
fn norm_with_undo_on_every_line_changes_nothing() {
    let mut vim = Harness::new("|abc\ndef\n");
    vim.keys(":%norm xu<CR>");
    assert_eq!(vim.text().whole(), "abc\ndef\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "abc\ndef\n");
    vim.keys(":norm ddu<CR>");
    assert_eq!(vim.text().whole(), "abc\ndef\n");
}

/// 戻す段のない `u`・やり直す段のない `Ctrl-R` で、`:norm` はその行の残りのキーをやめ、次の行へは進む。`2u` で 1 段
/// しかなければ、戻せるだけ戻してやめる。失敗したモーションでも同じ
#[test]
fn nothing_to_undo_stops_the_keys_of_norm() {
    let cases = [
        ("|abc\n", "x:norm uux<CR>", "abc\n"),
        ("|abc\n", "x:norm 2u<CR>", "abc\n"),
        ("|abc\n", "x:norm 2ux<CR>", "abc\n"),
        ("|abc\nabc\n", ":%norm ux<CR>", "abc\nabc\n"),
        ("|abc\nabc\n", ":g/a/norm ux<CR>", "abc\nabc\n"),
        ("|abc\nabc\n", ":%norm fzx<CR>:%norm $x<CR>", "ab\nab\n"),
    ];
    for (before, keys, after) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.text().whole(), after, "{keys:?}");
    }
}

// MARK: テキストを変える操作を止めている

/// 止めているなら、`:norm` の編集を止めて、その行の残りのキーは打たない（`A` を止めたあとの `ye` で、レジスタと
/// OS のクリップボードを書き換えない）。確定の Enter は止めたと返す（呼ぶ側が知らせる）
#[test]
fn blocked_editing_stops_the_rest_of_a_normal_command() {
    let enter = |vim: &mut Harness| {
        let input = KeyInput::plain(Key::Enter, Millis(1_000));
        HeadlessEditor::press(vim, input)
    };
    let mut vim = Harness::new("|abc def\n");
    vim.set_editing(Editing::Blocked);
    vim.keys(":norm Ayes");
    let pressed = enter(&mut vim);
    assert_eq!(pressed.taken, Taken::Blocked);
    assert_eq!(vim.text().whole(), "abc def\n");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert!(
        !pressed
            .requests
            .iter()
            .any(|effect| matches!(effect, VimEffect::CopyToClipboard { .. })),
        "{:?}",
        pressed.requests
    );
    // 止めていなければ、確定の Enter はコマンドラインが受け、打った `yes` が入る
    vim.set_editing(Editing::Allowed);
    vim.keys(":norm Ayes");
    let pressed = enter(&mut vim);
    assert_eq!(pressed.taken, Taken::CommandLine);
    assert_eq!(vim.text().whole(), "abc defyes\n");
}
