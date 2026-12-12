//! ジャンプリスト（Normal モードの `Ctrl-O` で古い位置へ戻り、`Ctrl-I` で新しい位置へ進む）。
//!
//! 期待値は Neovim（`nvim --clean --headless`。`jumpoptions` は既定）で確かめた。テキストとカーソルで決まるものは、
//! Neovim があれば `against_nvim::jumps_are_compared_with_neovim` でも比べる。ここでは Neovim がなくても動く
//! ものと、テキストとカーソルでは見えないもの（失敗・打ちかけ・モード・`:g` の扱い）を見る。

use super::Harness;
use crate::vim::{ModeKind, VimEffect};

const LINES: &str = "|a\nb\nc\nd\ne\nf\ng\nh";

/// `LINES` でキーを打ったあとのカーソルの行（0 始まり）
fn line_after(keys: &str) -> usize {
    let mut vim = Harness::new(LINES);
    vim.keys(keys);
    vim.text.as_str()[..vim.selection.start]
        .matches('\n')
        .count()
}

/// 戻る・進む・回数・たどれないとき。戻っている途中で飛ぶと末尾に足し、先は切らない。同じ行は 1 つにまとめる
#[test]
fn ctrl_o_and_ctrl_i_go_through_the_places_before_jumps() {
    for (keys, line) in [
        ("3G5G7G<C-o>", 4),
        ("3G5G7G<C-o><C-o>", 2),
        ("3G5G7G<C-o><C-o><C-o>", 0),
        ("3G5G7G<C-o><C-o><C-i>", 4),
        ("3G5G7G<C-o><C-o><C-i><C-i>", 6),
        ("3G5G7G2<C-o>", 2),
        ("3G5G7G3<C-o>", 0),
        // 回数分たどれなければ動かない（先端から戻るときでも）
        ("3G5G7G4<C-o>", 6),
        ("3G5G7G<C-o>9<C-i>", 4),
        ("3G5G7G<C-i>", 6),
        ("<C-o>", 0),
        ("<C-i>", 0),
        // 戻っている途中で飛ぶと末尾に足す（先を切らない。Neovim の既定の `jumpoptions`）
        ("3G5G7G<C-o><C-o>2G<C-o>", 2),
        ("3G5G7G<C-o><C-o>2G<C-o><C-o>", 6),
        ("3G5G7G<C-o><C-o>2G<C-o><C-o><C-o>", 4),
        // 同じ行の位置は後ろのものだけを残す（3 行目の 2 つは 1 つになり、1 行目・5 行目・3 行目の順）
        ("3G5G3G<C-o>", 4),
        ("3G5G3G<C-o><C-o>", 0),
        ("3G5G3G<C-o><C-o><C-o>", 0),
        // 先端にいて、最後の位置がカーソルの行なら捨てる（`Gggj` の `Ctrl-O` は最後の行へ）
        ("Gggj<C-o>", 7),
    ] {
        assert_eq!(line_after(keys), line, "{keys:?}");
    }
}

/// 覚えるのは `''` を覚える所と同じ（`m'` も）。`:6` は飛ぶ移動ではない（`''` も変えない）。`:s` は置き換えたら、
/// `:g` は 1 度だけ、`:d` `:>` も始める前の位置を覚える
#[test]
fn places_are_remembered_where_the_context_mark_is() {
    for (keys, line) in [
        // `''` で戻る前の 3 行目を覚える。先端から戻ると、1 行目は今の位置と同じ行なので 1 つになる
        ("3G''<C-o>", 2),
        ("3G''<C-o><C-o>", 2),
        ("3Gm'j5G<C-o><C-o>", 2),
        ("3G:6<CR><C-o>", 0),
        ("3G:6<CR>''", 0),
        ("3G:6<CR>:1s/a/Z/<CR><C-o>", 5),
        ("3G:6<CR>:1s/a/Z/<CR><C-o><C-o>", 5),
        ("3G:6<CR>:1s/q/Z/<CR><C-o>", 0),
        // 今の行を置き換えると、カーソルが覚えた位置のままなので `''` は前のまま（ジャンプリストでは、先端から
        // 戻るときに今の行の位置を捨てる）
        ("3G:6<CR>:s/f/Z/<CR><C-o>", 0),
        ("3G:6<CR>:s/f/Z/<CR>''", 0),
        ("3G:6<CR>:g/b/s/b/Z/<CR><C-o>", 5),
        // `:g` の中の `:s` は覚えない（覚えると 2 行目・3 行目も並ぶ）
        ("3G:6<CR>:g/[bc]/s/./Z/<CR><C-o>", 5),
        ("3G:6<CR>:g/[bc]/s/./Z/<CR><C-o><C-o>", 0),
        ("2G:4d<CR><C-o>", 1),
        ("3G:6<CR>:1><CR><C-o>", 5),
        // オペレータを付けた飛ぶ移動も、動く前の位置をジャンプリストに足す（行単位の `cG` の前の 3 行目。足さないと
        // 2 つ目の `Ctrl-O` はたどれず、`gg` の前の 2 行目のまま）
        ("3GcGx<Esc>kgg<C-o><C-o>", 2),
    ] {
        assert_eq!(line_after(keys), line, "{keys:?}");
    }
}

/// 括弧・タグのテキストオブジェクトは、選ぶ前の位置を覚える（見つからなくても）。1 文字より広い選択を広げるときは
/// 覚えない（Neovim の `current_block` `current_tagblock`）
#[test]
fn bracket_and_tag_objects_remember_the_place_before() {
    for (before, keys, after) in [
        ("a (b|c) x\nz\nq", "yi(j''", "|a (bc) x\nz\nq"),
        ("a (b|c) x\nz\nq", "vi(<Esc>j<C-o>", "a (b|c) x\nz\nq"),
        ("a (b|c) x\nz\nq", "vlli(<Esc>j<C-o>", "a (bc) x\n|z\nq"),
        ("a <x>|y</x>\nz", "yitj<C-o>", "a <x>|y</x>\nz"),
        ("a (bc)\n|z\nq", "di(k<C-o>", "a (bc)\n|z\nq"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{before:?} {keys:?}");
    }
}

/// 先端から戻ると、今の位置もジャンプリストに覚え、`''` もそこにする（`Ctrl-I` で戻ってこられる）。たどれなかったら
/// `''` は前のまま
#[test]
fn going_back_from_the_newest_place_remembers_the_cursor() {
    for (keys, line) in [
        ("3G5G<C-o>''", 4),
        ("3G5G<C-o><C-o>''", 4),
        ("3G5G<C-o>``<C-o>", 2),
        ("5G<C-o><C-i>''", 4),
        ("5G9<C-o>''", 0),
    ] {
        assert_eq!(line_after(keys), line, "{keys:?}");
    }
}

/// 行き先は覚えた列。行が短くなっていれば最後の文字（全角でも文字の頭）。上下に動くときの列は着いた所の列
#[test]
fn the_place_keeps_its_column() {
    for (before, keys, after) in [
        ("ab|cd\nx\nefgh", "G$<C-o>", "ab|cd\nx\nefgh"),
        ("abcd\nx\nef|gh", "gg$x<C-o><C-i>", "ab|c\nx\nefgh"),
        ("aあ|b\nx", "G<C-o>", "aあ|b\nx"),
        ("x\naあ|b\ny", "ggj$xk<C-o>", "x\na|あ\ny"),
        // `$` で覚えた列でなく、着いた所の列で上下に動く
        ("abcde|f\nx\nabcdefgh", "G$<C-o>jj", "abcdef\nx\nabcde|fgh"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{before:?} {keys:?}");
    }
}

/// 元に戻す・やり直すは、戻す前のカーソルを覚え、`''` もそこにする。戻したカーソルがそこと同じなら、`''` は前のものに
/// 戻す（Neovim の `setpcmark` と `checkpcmark`）。戻すものがなければ覚えない
#[test]
fn undo_and_redo_remember_the_place_before() {
    for (keys, after) in [
        ("lxjllu<C-o>", "x1y\n ab|c\nfoo"),
        ("lxjllu``", "x1y\n ab|c\nfoo"),
        ("jlxkllu``", "x1|y\n abc\nfoo"),
        // 同じ行で戻したので、覚えた位置は動いてからたどる
        ("lxuj<C-o>", "x|1y\n abc\nfoo"),
        ("lxujj<C-r>j<C-o>", "xy\n abc\nf|oo"),
        // 戻したカーソルが戻す前と同じなので、`''` は `3G` の前のまま
        ("3Gxu``", "|x1y\n abc\nfoo"),
        ("jlluk<C-o>", "x1|y\n abc\nfoo"),
    ] {
        let mut vim = Harness::new("|x1y\n abc\nfoo");
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?}");
    }
}

/// 回数付きの元に戻す・やり直すは、段ごとに戻す前のカーソルを覚える（Neovim の `setpcmark` は段ごと）。戻せる段が
/// 回数より少なければ、戻した段の分だけ。マクロの中でも同じ
#[test]
fn counted_undo_and_redo_remember_the_place_before_each_step() {
    for (keys, after) in [
        ("lxjxjl2u''", "x1y\n|abc\nfoo"),
        ("lxjxjl2u``", "x1y\na|bc\nfoo"),
        ("lxjxjl2u<C-o>", "x1y\na|bc\nfoo"),
        ("lxjxjl2u<C-o><C-o>", "x1y\nabc\nfo|o"),
        ("lxjxjl3u''", "x1y\n|abc\nfoo"),
        ("lxjxjl2uGl2<C-r>''", "|xy\nac\nfoo"),
        ("lxjxjlqq2uq''", "x1y\n|abc\nfoo"),
        ("lxjxjlqq2uqu<C-r><C-r>Gl@q``", "x1y\na|bc\nfoo"),
        ("lxjxjlqq3uqu<C-r><C-r>Gl@q``", "x1y\na|bc\nfoo"),
        ("lxjxjlqq3uqu<C-r><C-r>Gl@q<C-o><C-o>", "x1y\nabc\nfo|o"),
    ] {
        let mut vim = Harness::new("|x1y\nabc\nfoo");
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?}");
    }
}

/// マクロの中でも、戻すものがない `u` `Ctrl-R` は飛ぶ前の位置を覚えない（再生の中の Vim は段の数を知らない。
/// Neovim は `qauq` `qa<C-r>q` のあとの `Gkw@aj<C-o>` で、`G` の前の 1 行目へ）
#[test]
fn rewinding_nothing_in_a_macro_remembers_no_place() {
    for keys in ["qauqGkw@aj<C-o>", "qa<C-r>qGkw@aj<C-o>"] {
        let mut vim = Harness::new("|abc def\nxyz uvw\nfoo");
        vim.keys(keys);
        assert_eq!(vim.marked(), "|abc def\nxyz uvw\nfoo", "{keys:?}");
    }
}

/// たどれなければ失敗する（マクロはそこで止まる）
#[test]
fn going_nowhere_fails() {
    let mut vim = Harness::new(LINES);
    vim.keys("3G<C-o>");
    assert!(!vim.vim.failed());
    vim.keys("<C-o>");
    assert!(vim.vim.failed());
    // 最後の位置（3 行目）の先へは進めない
    vim.keys("<C-i>");
    assert!(!vim.vim.failed());
    vim.keys("<C-i>");
    assert!(vim.vim.failed());
    // マクロの中でたどれなければ、残りのキーを打たない（記録するときは続ける）
    assert_eq!(line_after("qq<C-o>jq@q"), 1);
}

/// Visual では何もしない（選択のまま）。オペレータのあとでは打ちかけを捨てる（Neovim と同じ）。回数は使い切る
#[test]
fn visual_mode_and_operators_do_not_go_through_jumps() {
    let mut vim = Harness::new(LINES);
    vim.keys("3G5Gv<C-o>");
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.marked(), "a\nb\nc\nd\n|e\nf\ng\nh");
    vim.keys("<Esc>d<C-o>");
    assert_eq!(vim.vim.pending_keys(), "");
    vim.keys("j");
    assert_eq!(vim.marked(), "a\nb\nc\nd\ne\n|f\ng\nh");
    vim.keys("2<C-o>");
    assert_eq!(vim.vim.pending_keys(), "");
}

/// Visual モードとオペレータのあとの `Ctrl-O` `Ctrl-I` は失敗する（Neovim の `checkclearopq`）。マクロはそこで止まり、
/// 残りのキーを打たない（記録するときは続ける）。期待値は Neovim で確かめた
#[test]
fn ctrl_o_and_ctrl_i_fail_in_visual_mode_and_after_operators() {
    for keys in ["v<C-o>", "v<C-i>", "V2<C-o>", "d<C-o>", "y<C-i>", "2d<C-o>"] {
        let mut vim = Harness::new(LINES);
        vim.keys("3G5G");
        vim.keys(keys);
        assert!(vim.vim.failed(), "{keys:?}");
    }
    for (keys, mode) in [
        ("3G5Gqqv<C-o><Esc>jq@q", ModeKind::Visual),
        ("3G5Gqqv<C-i><Esc>jq@q", ModeKind::Visual),
        ("3G5Gqqd<C-o>jq@q", ModeKind::Normal),
        ("3G5Gqqy<C-i>jq2@q", ModeKind::Normal),
    ] {
        let mut vim = Harness::new(LINES);
        vim.keys(keys);
        assert_eq!(vim.mode(), mode, "{keys:?}");
        assert_eq!(vim.marked(), "a\nb\nc\nd\ne\n|f\ng\nh", "{keys:?}");
    }
}

/// Tab は `Ctrl-I` と別のキー（Normal モードでは何もしない。台帳の Neovim との違い）
#[test]
fn tab_is_not_ctrl_i() {
    let mut vim = Harness::new(LINES);
    vim.keys("3G5G<C-o><Tab>");
    assert_eq!(vim.marked(), "a\nb\n|c\nd\ne\nf\ng\nh");
    vim.keys("<C-i>");
    assert_eq!(vim.marked(), "a\nb\nc\nd\n|e\nf\ng\nh");
}

/// 覚えるのは 100 か所まで。超えたら一番古いものを捨てる
#[test]
fn the_list_keeps_the_last_hundred_places() {
    let text: String = (0..120)
        .flat_map(|line| [line.to_string(), "\n".to_string()])
        .collect();
    let mut vim = Harness::new(&format!("|{text}"));
    for line in 1..=110 {
        vim.keys(&format!("{line}G"));
    }
    // 先端から戻ると今の位置を足すので、たどれるのは 100 か所（今の位置の 1 つ前から 99 回戻る）
    vim.keys("99<C-o>");
    assert!(!vim.vim.failed());
    let line = vim.text.as_str()[..vim.selection.start]
        .matches('\n')
        .count();
    assert_eq!(line, 10);
    vim.keys("<C-o>");
    assert!(vim.vim.failed());
}

/// `:g/pattern/norm` の中のキーは、飛ぶ移動として覚えない（Shell に頼み、押し終えたら頼みに付けた `''` とジャンプリストに
/// 戻してもらう。`:norm` だけなら覚える）。`''` は、最初の行の最初のコマンドを打ち終えたときのカーソルが始める前の位置と
/// 同じなら 1 つ前のもの（Neovim の `checkpcmark`。期待値は Neovim で確かめた）
#[test]
fn keys_from_global_normal_keep_the_jumps() {
    let global_jumps = |vim: &Harness| {
        vim.others.iter().find_map(|effect| match effect {
            VimEffect::RunNormal { global_jumps, .. } => Some(global_jumps.clone()),
            _ => None,
        })
    };
    let mut vim = Harness::new(LINES);
    vim.keys(":%norm G<CR>");
    assert_eq!(global_jumps(&vim), Some(None));
    // Shell の代わりに、3 行目から `:g/b/norm jk` を押す。`j` で始めた 3 行目へ戻るので、`''` は `3G` の前の 1 行目。
    // 最初のコマンドが `k` なら 3 行目のまま。中の `G` は覚えない
    for (first, line) in [("j", 0), ("k", 2)] {
        let mut vim = Harness::new(LINES);
        vim.keys("3G:g/b/norm jk<CR>");
        let mut kept = global_jumps(&vim).flatten().expect(":g から頼む");
        vim.keys("2G0");
        vim.keys(first);
        assert!(vim.vim.ended_command());
        let cursor = vim.selection.start;
        kept.settle(&vim.text, cursor);
        vim.keys("G");
        vim.vim.restore_jumps(kept);
        let remembered: Vec<usize> = vim
            .vim
            .memory
            .jumps
            .places()
            .iter()
            .map(|place| place.line)
            .collect();
        assert_eq!(remembered, [0, 2], "{first}: `3G` の前と `:g` の前だけ");
        vim.keys("''");
        let at = vim.text.as_str()[..vim.selection.start]
            .matches('\n')
            .count();
        assert_eq!(at, line, "{first}");
    }
}

/// 1 つのコマンドを打ち終えたところ（Neovim の `normal_cmd` の終わりで、`checkpcmark` する所）。オペレータと
/// レジスタの名前だけでも終えている。回数・前置き・あとの文字の途中、Insert モードとコマンドラインの中は終えていない
#[test]
fn a_command_ends_where_neovim_checks_the_context_mark() {
    for (keys, ended) in [
        ("", true),
        ("j", true),
        ("2", false),
        ("d", true),
        ("2d", true),
        ("d2", false),
        ("dv", true),
        ("\"a", true),
        ("g", false),
        ("f", false),
        ("di", false),
        ("v", true),
        ("vi", false),
        ("i", false),
        ("ix<Esc>", true),
        (":", false),
    ] {
        let mut vim = Harness::new(LINES);
        vim.keys(keys);
        assert_eq!(vim.vim.ended_command(), ended, "{keys:?}");
    }
}

/// Shell の `:norm` の手順: 行のキー（`c)x<Esc>`）を押し終えたら `''` を決め（[`crate::vim::Vim::settle_jump`]）、
/// 次の行へ動くキーの間は取っておいて戻す。抜けたあとのカーソルが `''` と同じなので、`''` は 1 つ前の 3 行目
/// （決めずに取っておくと、次の行へ動いたあとのカーソルで決め直して 1 行目のまま）
#[test]
fn settling_before_the_next_line_keeps_the_settled_context_mark() {
    for (settles, line) in [(true, 2), (false, 0)] {
        let mut vim = Harness::new("|a. b\nc. d\ne. f");
        vim.keys("3Gggc)x<Esc>");
        if settles {
            let cursor = vim.selection.start;
            let editor = &mut *vim;
            editor.vim.settle_jump(&editor.text, cursor);
        }
        let kept = vim.vim.kept_jumps();
        vim.keys("2G0");
        vim.vim.restore_jumps(kept);
        vim.keys("''");
        let at = vim.text.as_str()[..vim.selection.start]
            .matches('\n')
            .count();
        assert_eq!(at, line, "settles: {settles}");
    }
}

/// 取っておいた飛ぶ前の位置に戻すと、そのあとの飛ぶ移動を忘れる（Shell が `:norm` の行頭へ動くのに使う）
#[test]
fn restoring_kept_jumps_forgets_later_jumps() {
    for (keys, line) in [("<C-o>", 0), ("<C-o><C-o>", 0), ("''", 0)] {
        let mut vim = Harness::new(LINES);
        vim.keys("3G");
        let kept = vim.vim.kept_jumps();
        vim.keys("6G8G");
        vim.vim.restore_jumps(kept);
        vim.keys(keys);
        let at = vim.text.as_str()[..vim.selection.start]
            .matches('\n')
            .count();
        assert_eq!(at, line, "{keys:?}");
    }
}

/// ジャンプリストをたどるキーの向き（Shell がログに書くため）: Normal モードで前置きなしに打った `Ctrl-O` `Ctrl-I`
/// だけ。回数は付けてよい
#[test]
fn jump_key_tells_the_direction_of_ctrl_o_and_ctrl_i() {
    use crate::key::{Key, KeyInput, Millis, Modifier};
    use crate::pattern::Direction;
    let control = |ch| KeyInput {
        key: Key::Char(ch),
        modifier: Modifier::Control,
        at: Millis(0),
    };
    let mut vim = Harness::new("|abc\ndef");
    assert_eq!(vim.vim.jump_key(control('o')), Some(Direction::Backward));
    assert_eq!(vim.vim.jump_key(control('i')), Some(Direction::Forward));
    assert_eq!(vim.vim.jump_key(control('d')), None);
    assert_eq!(
        vim.vim.jump_key(KeyInput::plain(Key::Char('o'), Millis(0))),
        None
    );
    vim.keys("3");
    assert_eq!(vim.vim.jump_key(control('o')), Some(Direction::Backward));
    vim.keys("<Esc>g");
    assert_eq!(vim.vim.jump_key(control('o')), None);
    vim.keys("<Esc>i");
    assert_eq!(vim.vim.jump_key(control('o')), None);
}

/// ジャンプリストをたどるキーの向きは、設定から作ったキーの表で引く（2 文字で跳ぶを切った表でも同じ）
#[test]
fn jump_key_reads_the_configured_key_table() {
    use crate::key::{Key, KeyInput, Millis, Modifier};
    use crate::pattern::Direction;
    use crate::vim::Settings;
    let settings = Settings {
        bindings: crate::vim::keymap::without_label_jump(),
        ..Settings::default()
    };
    let vim = Harness::with_settings("|abc", settings);
    let input = KeyInput {
        key: Key::Char('o'),
        modifier: Modifier::Control,
        at: Millis(0),
    };
    assert_eq!(vim.vim.jump_key(input), Some(Direction::Backward));
}
