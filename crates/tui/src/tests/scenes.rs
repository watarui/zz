//! 場面: 開く・打つ・保存する・終わる・貼る・大きさを変える

use proptest::prelude::*;

use super::Stage;
use crate::host::MemoryHost;

/// 幅 `columns` のステータスバー（左と右の間を空白で埋める。右の空白は落とす）
fn bar(left: &str, right: &str, columns: usize) -> String {
    let gap = columns - left.chars().count() - right.chars().count();
    format!("{left}{}{right}", " ".repeat(gap))
}

/// 開くと本文とステータスバーが出て、`:q` で終わる。打っている間のコマンドラインはステータスバーの段に出て、
/// カーソルは打った文字の後ろ
#[test]
fn opening_shows_the_text_and_q_quits() {
    let mut stage = Stage::open("a.txt", "one\ntwo\n", 20, 5);
    assert_eq!(
        stage.screen(),
        ["one", "two", "", "~", "NORMAL  a.txt    1:1"]
    );
    assert_eq!(stage.cursor(), Some((0, 0)));
    stage.keys(":q");
    assert_eq!(stage.screen()[4], ":q");
    assert_eq!(stage.cursor(), Some((2, 4)));
    stage.keys("<CR>");
    assert!(stage.quit());
}

/// 打つと本文・モード・位置・変更ありの印が変わり、カーソルは打つ所。Esc で Normal に戻ると、カーソルは
/// 最後の字の上
#[test]
fn typing_changes_the_text_and_the_status_bar() {
    let mut stage = Stage::open("a.txt", "one\n", 30, 4);
    stage.keys("Ahi");
    assert_eq!(
        stage.screen(),
        ["onehi", "", "~", &bar("INSERT  a.txt [+]", "1:6", 30)]
    );
    assert_eq!(stage.cursor(), Some((5, 0)));
    stage.keys("<Esc>");
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt [+]", "1:5", 30));
    assert_eq!(stage.cursor(), Some((4, 0)));
    // 打ちかけのキーも出す
    stage.keys("d");
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt [+]  d", "1:5", 30));
}

/// `:w` でファイルに書き、変更ありの印が消えて知らせが出る。書いたあとも続けて編集できる
#[test]
fn w_writes_the_file() {
    let mut stage = Stage::open("a.txt", "one\ntwo\n", 40, 4);
    stage.keys("ihello <Esc>:w<CR>");
    assert_eq!(stage.file(), Some(&b"hello one\ntwo\n"[..]));
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  a.txt  Saved a.txt", "1:6", 40)
    );
    // 右の位置が入らなければ落とす
    stage.resize(30, 4);
    assert_eq!(stage.screen()[3], "NORMAL  a.txt  Saved a.txt");
    assert!(!stage.quit());
    stage.keys("jx:w<CR>");
    assert_eq!(stage.file(), Some(&b"hello one\ntw\n"[..]));
}

/// 保存の知らせはファイルの名前だけ（フォルダは出さない）。ステータスバーに入りきらなければ、右を切って最後の
/// 列に `…`。幅の広い字が最後の列にかかれば、その字ごと落とす
#[test]
fn the_saved_notice_shows_the_name_and_a_long_bar_is_cut_off() {
    let mut stage = Stage::open("notes/a.txt", "one\n", 40, 4);
    stage.keys("x:w<CR>");
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  a.txt  Saved a.txt", "1:1", 40)
    );
    stage.resize(20, 4);
    assert_eq!(stage.screen()[3], "NORMAL  a.txt  Save…");
    // 名前と同じ幅なら切らない
    stage.resize(26, 4);
    assert_eq!(stage.screen()[3], "NORMAL  a.txt  Saved a.txt");

    let mut stage = Stage::open("notes/日記.txt", "one\n", 40, 4);
    stage.keys("x:w<CR>");
    assert_eq!(
        stage.screen()[3],
        "NORMAL  日記.txt  Saved 日記.txt     1:1"
    );
    stage.resize(26, 4);
    assert_eq!(stage.screen()[3], "NORMAL  日記.txt  Saved  …");
    stage.resize(1, 4);
    assert_eq!(stage.screen()[3], "…");
}

/// 保存したあとに元に戻すと変更ありになり、やり直して保存した中身に戻ると印が消える
#[test]
fn undoing_back_to_the_saved_text_clears_the_mark() {
    let mut stage = Stage::open("a.txt", "one\n", 30, 4);
    stage.keys("x:w<CR>u");
    assert_eq!(stage.screen()[..2], ["one", ""]);
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt [+]", "1:1", 30));
    stage.keys("<C-r>");
    assert_eq!(stage.screen()[..2], ["ne", ""]);
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt", "1:1", 30));
}

/// 改行コード（CR LF）と文字コード（BOM つきの UTF-8）は、読んだときのまま書く
#[test]
fn writing_keeps_line_endings_and_the_encoding() {
    let mut stage = Stage::open("a.txt", "\u{feff}one\r\ntwo\r\n", 30, 4);
    assert_eq!(stage.screen()[0], "one");
    stage.keys("x:w<CR>");
    assert_eq!(stage.file(), Some("\u{feff}ne\r\ntwo\r\n".as_bytes()));
}

/// 改行で終わっていたテキストを空にして打ち直したら、書くときに改行を戻し、本文にも足す（Neovim と同じ）。
/// 足した改行も保存した版に入る（変更ありにならない）
#[test]
fn the_final_newline_comes_back_after_emptying_the_text() {
    let mut stage = Stage::open("a.txt", "one\n", 30, 4);
    stage.keys("ggdGix<Esc>:w<CR>");
    assert_eq!(stage.file(), Some(&b"x\n"[..]));
    assert_eq!(stage.screen()[..2], ["x", ""]);
    assert!(!stage.screen()[3].contains("[+]"));
    // 足した改行も元に戻せる（保存の前の打鍵とは別の段）
    stage.keys("u");
    assert_eq!(stage.screen()[..2], ["x", "~"]);
}

/// 保存していない変更があるときの `:q` は尋ねる: `y` 以外はやめて（キーは捨てる）、`y` で捨てて終わる
#[test]
fn quitting_with_unsaved_changes_asks_first() {
    let mut stage = Stage::open("a.txt", "one\n", 40, 4);
    stage.keys("x:q<CR>");
    assert!(!stage.quit());
    assert_eq!(stage.screen()[3], "Discard unsaved changes? (y/n)");
    assert_eq!(stage.cursor(), Some((30, 3)));
    stage.keys("n");
    assert!(!stage.quit());
    assert_eq!(stage.screen()[..2], ["ne", ""]);
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt [+]", "1:1", 40));
    stage.keys(":q<CR>y");
    assert!(stage.quit());
    assert_eq!(stage.file(), Some(&b"one\n"[..]));
}

/// `:q!` `ZQ` `:qa!` は、保存していない変更を捨てて、尋ねずに終わる（ファイルは変えない）
#[test]
fn quitting_with_a_bang_discards_without_asking() {
    for keys in ["x:q!<CR>", "xZQ", "x:qa!<CR>"] {
        let mut stage = Stage::open("a.txt", "one\n", 40, 4);
        stage.keys(keys);
        assert!(stage.quit(), "{keys}");
        assert_eq!(stage.file(), Some(&b"one\n"[..]), "{keys}");
    }
}

/// `:wq` `ZZ` は書いてから終わる。変更がなければ `:q` はすぐ終わる
#[test]
fn wq_and_zz_write_then_quit() {
    for keys in ["x:wq<CR>", "xZZ", "x:x<CR>"] {
        let mut stage = Stage::open("a.txt", "one\n", 30, 4);
        stage.keys(keys);
        assert!(stage.quit(), "{keys}");
        assert_eq!(stage.file(), Some(&b"ne\n"[..]), "{keys}");
    }
    let mut stage = Stage::open("a.txt", "one\n", 30, 4);
    stage.keys(":q<CR>");
    assert!(stage.quit());
}

/// 書けなければ知らせて終わらない（中身を失わない）
#[test]
fn a_failed_write_does_not_quit() {
    let mut stage = Stage::open("a.txt", "one\n", 60, 4);
    stage.host_mut().refuse_writes("a.txt");
    stage.keys("x:wq<CR>");
    assert!(!stage.quit());
    assert_eq!(
        stage.screen()[3],
        bar(
            "NORMAL  a.txt [+]  Cannot save: permission denied",
            "1:1",
            60
        )
    );
    assert_eq!(stage.file(), Some(&b"one\n"[..]));
}

/// 書き込みが途中で失敗して変わったファイルは自分の書きかけなので、空きができたあとの `:w` を、ほかで書き換え
/// られたとして止めない（そのあとほかのプログラムが書き換えていれば止める）。新しいファイルでも同じ
#[test]
fn a_write_after_a_failed_one_is_not_taken_for_other_changes() {
    let mut stage = Stage::open("a.txt", "one\n", 120, 4);
    stage.host_mut().fail_writes_midway("a.txt");
    stage.keys("x:w<CR>");
    assert_eq!(stage.file(), Some(&b""[..]));
    stage.host_mut().allow_writes("a.txt");
    stage.keys(":w<CR>");
    assert_eq!(stage.file(), Some(&b"ne\n"[..]));
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  a.txt  Saved a.txt", "1:1", 120)
    );

    stage.host_mut().fail_writes_midway("a.txt");
    stage.keys("x:w<CR>");
    stage.host_mut().allow_writes("a.txt");
    stage
        .host_mut()
        .put(std::path::Path::new("a.txt"), b"other\n".to_vec());
    stage.keys(":w<CR>");
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    assert!(
        stage.screen()[3].contains("changed elsewhere"),
        "{:?}",
        stage.screen()[3]
    );

    let mut stage = Stage::open_in(MemoryHost::default(), "new.txt", 120, 4);
    stage.host_mut().fail_writes_midway("new.txt");
    stage.keys("ihi<Esc>:w<CR>");
    assert_eq!(stage.file(), Some(&b""[..]));
    stage.host_mut().allow_writes("new.txt");
    stage.keys(":w<CR>");
    assert_eq!(stage.file(), Some(&b"hi"[..]));
}

/// 書き込みが途中で失敗しても（ディスクがいっぱい）、本文は残り、別の名前（`:sav`。相対パスは開いているファイルの
/// フォルダから）に書いて逃がせる。書けたら、その名前のファイルを編集する（GUI と同じ）
#[test]
fn a_failed_write_can_be_saved_under_another_name() {
    let mut stage = Stage::open("dir/a.txt", "one\n", 60, 4);
    stage.host_mut().fail_writes_midway("dir/a.txt");
    stage.keys("x:w<CR>");
    assert_eq!(stage.file(), Some(&b""[..]));
    assert_eq!(
        stage.screen()[3],
        bar(
            "NORMAL  a.txt [+]  Cannot save: no storage space",
            "1:1",
            60
        )
    );
    stage.keys(":sav b.txt<CR>");
    assert_eq!(stage.file_at("dir/b.txt"), Some(&b"ne\n"[..]));
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  b.txt  Saved b.txt", "1:1", 60)
    );
    // 以後の `:w` は新しい名前に書く
    stage.keys("x:w<CR>");
    assert_eq!(stage.file_at("dir/b.txt"), Some(&b"e\n"[..]));
    assert_eq!(stage.file(), Some(&b""[..]));
    // `~/` はホームフォルダから
    stage.keys(":sav ~/c.txt<CR>");
    assert_eq!(stage.file_at("/someone/c.txt"), Some(&b"e\n"[..]));
    // シグナルで終わるとき、捨てたと伝えるのは今の名前
    assert_eq!(stage.unsaved_file(), None);
    stage.keys("x");
    assert_eq!(
        stage.unsaved_file(),
        Some(std::path::Path::new("/someone/c.txt"))
    );
}

/// 今のファイルと同じ名前の `:sav` は、`!` なしでも書く（`:w` と同じ。Neovim・GUI と同じ）
#[test]
fn saving_as_the_own_name_writes_without_a_bang() {
    let mut stage = Stage::open("a.txt", "one\n", 40, 4);
    stage.keys("x:sav a.txt<CR>");
    assert_eq!(stage.file(), Some(&b"ne\n"[..]));
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  a.txt  Saved a.txt", "1:1", 40)
    );
}

/// 今のファイルと同じ名前の `:sav` は `:w` と同じ段取り: 開いたあとにほかで書き換えられたファイルにも、新しい
/// ファイルとして開いた名前にほかでできたファイルにも、`!` なしでは書かずに知らせる。`:sav!` で書く
#[test]
fn saving_as_the_own_name_checks_the_disk_like_write() {
    let mut stage = Stage::open("a.txt", "one\n", 120, 4);
    stage.keys("x");
    stage
        .host_mut()
        .put(std::path::Path::new("a.txt"), b"other\n".to_vec());
    stage.keys(":sav a.txt<CR>");
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    assert!(
        stage.screen()[3].contains("changed elsewhere"),
        "{:?}",
        stage.screen()[3]
    );
    stage.keys(":sav! a.txt<CR>");
    assert_eq!(stage.file(), Some(&b"ne\n"[..]));

    let mut stage = Stage::open_in(MemoryHost::default(), "new.txt", 120, 4);
    stage.keys("ihi<Esc>");
    stage
        .host_mut()
        .put(std::path::Path::new("new.txt"), b"other\n".to_vec());
    stage.keys(":sav new.txt<CR>");
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    assert!(
        stage.screen()[3].contains("changed elsewhere"),
        "{:?}",
        stage.screen()[3]
    );
    stage.keys(":sav! new.txt<CR>");
    assert_eq!(stage.file(), Some(&b"hi"[..]));
}

/// 読んだファイルがほかで消えていたら、変更のない `ZZ` `:x` はファイルを作り直さずに終わり、終わったあとに
/// 知らせる（Neovim の E211 と同じ考え）。新しいファイルとして開いて書いていない名前は、消えたとしない
#[test]
fn exit_on_a_file_deleted_elsewhere_quits_without_creating_it() {
    for keys in ["ZZ", ":x<CR>"] {
        let mut stage = Stage::open("a.txt", "one\n", 70, 4);
        stage.host_mut().remove("a.txt");
        stage.keys(keys);
        assert!(stage.quit(), "{keys}");
        assert_eq!(stage.file(), None, "{keys}: 作り直さない");
        assert_eq!(
            stage.farewell(),
            Some("Closed without writing: the file was deleted elsewhere"),
            "{keys}"
        );
    }
    let mut stage = Stage::open("a.txt", "one\n", 70, 4);
    stage.keys("ZZ");
    assert!(stage.quit());
    assert_eq!(stage.farewell(), None);
    let mut stage = Stage::open_in(MemoryHost::default(), "new.txt", 70, 4);
    stage.keys("ZZ");
    assert!(stage.quit());
    assert_eq!(stage.farewell(), None);
}

/// `:w!` でも書けないファイルも、別の名前に書いて逃がせる。もうある名前には `!` なしで書かない（Neovim と同じ E13）
#[test]
fn an_unwritable_file_can_be_saved_under_another_name() {
    let host = MemoryHost::default()
        .with_file("a.txt", "one\n")
        .with_file("b.txt", "old\n");
    let mut stage = Stage::open_in(host, "a.txt", 70, 4);
    stage.host_mut().refuse_writes("a.txt");
    stage.keys("x:w<CR>:w!<CR>");
    assert_eq!(
        stage.screen()[3],
        bar(
            "NORMAL  a.txt [+]  Cannot save: permission denied",
            "1:1",
            70
        )
    );
    // `:w 名前` は Core が読まない（GUI と同じ。Neovim は開いているファイルを替えずに書く）
    stage.keys(":w c.txt<CR>");
    assert_eq!(stage.file_at("c.txt"), None);
    assert_eq!(
        stage.screen()[3],
        bar(
            "NORMAL  a.txt [+]  E492: Not an editor command: w c.txt",
            "1:1",
            70
        )
    );
    stage.keys(":sav b.txt<CR>");
    assert_eq!(stage.file_at("b.txt"), Some(&b"old\n"[..]));
    assert_eq!(
        stage.screen()[3],
        bar(
            "NORMAL  a.txt [+]  E13: File exists (add ! to override)",
            "1:1",
            70
        )
    );
    stage.keys(":sav! b.txt<CR>");
    assert_eq!(stage.file_at("b.txt"), Some(&b"ne\n"[..]));
    assert_eq!(stage.file(), Some(&b"one\n"[..]));
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  b.txt  Saved b.txt", "1:1", 70)
    );
}

/// 開いたあとにほかで書き換えられたファイルには書かずに止め、`:w!` で押し切る
#[test]
fn a_file_changed_elsewhere_is_written_only_with_a_bang() {
    let mut stage = Stage::open("a.txt", "one\n", 120, 4);
    stage
        .host_mut()
        .put(std::path::Path::new("a.txt"), b"other\n".to_vec());
    stage.keys("x:w<CR>");
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    assert!(
        stage.screen()[3].contains("changed elsewhere"),
        "{:?}",
        stage.screen()[3]
    );
    stage.keys(":w!<CR>");
    assert_eq!(stage.file(), Some(&b"ne\n"[..]));
}

/// ない名前は空の新しいファイルとして開き（知らせる）、`:w` で作る
#[test]
fn a_missing_file_is_created_by_writing() {
    let mut stage = Stage::open_in(MemoryHost::default(), "new.txt", 30, 4);
    assert_eq!(
        stage.screen(),
        ["", "~", "~", "NORMAL  new.txt  New file  1:1"]
    );
    assert_eq!(stage.file(), None);
    stage.keys("ihi<Esc>:w<CR>");
    assert_eq!(stage.file(), Some(&b"hi"[..]));
}

/// ふつうのファイルでないもの（FIFO・デバイス・フォルダ）は開かずに断る（FIFO は読むと止まり、`/dev/zero` は
/// 読み終わらない）。本物の外界でも、端末に入る前に断る
#[test]
fn things_that_are_not_regular_files_are_not_opened() {
    let mut host = MemoryHost::default();
    host.put_special("fifo");
    let opened = crate::shell::Shell::open(host, std::path::Path::new("fifo"), 30, 4);
    assert_eq!(
        opened.err().map(|error| error.to_string()),
        Some("Not a regular file".to_owned())
    );
    let opened = crate::shell::Shell::open(
        crate::host::OsHost,
        std::path::Path::new("/dev/zero"),
        30,
        4,
    );
    assert_eq!(
        opened.err().map(|error| error.to_string()),
        Some("Not a regular file".to_owned())
    );
}

/// 新しいファイルとして開いた名前に、ほかでファイルができていたら、ほかで書き換えられたのと同じく `!` なしでは
/// 上書きしない（`:wq` も終わらない）。`:w!` で書いたあとは、自分の書き込みと比べる
#[test]
fn a_file_created_elsewhere_under_the_new_name_is_not_overwritten() {
    let mut stage = Stage::open_in(MemoryHost::default(), "new.txt", 120, 4);
    stage.keys("ihi<Esc>");
    stage
        .host_mut()
        .put(std::path::Path::new("new.txt"), b"other\n".to_vec());
    stage.keys(":w<CR>");
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    assert!(
        stage.screen()[3].contains("changed elsewhere"),
        "{:?}",
        stage.screen()[3]
    );
    stage.keys(":wq<CR>");
    assert!(!stage.quit());
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    stage.keys(":w!<CR>");
    assert_eq!(stage.file(), Some(&b"hi"[..]));
    stage.keys("x:w<CR>");
    assert_eq!(stage.file(), Some(&b"h"[..]));
}

/// 開くとき、印を取ってから読むまでの間にファイルができても、そのあとのほかの書き換えを見落とさない
#[test]
fn a_file_that_appears_while_opening_is_still_watched() {
    let host = MemoryHost::default().with_file("a.txt", "one\n");
    host.hide_stamps(1);
    let mut stage = Stage::open_in(host, "a.txt", 120, 4);
    stage
        .host_mut()
        .put(std::path::Path::new("a.txt"), b"other\n".to_vec());
    stage.keys("x:w<CR>");
    assert_eq!(stage.file(), Some(&b"other\n"[..]));
    stage.keys(":w!<CR>");
    assert_eq!(stage.file(), Some(&b"ne\n"[..]));
}

/// できない依頼は、黙って別のことをせず「まだ使えません」と知らせる
#[test]
fn requests_the_terminal_version_cannot_do_yet_are_refused() {
    for keys in [":e b.txt<CR>", ":set nowrap<CR>", ":!ls<CR>", "<F1>"] {
        let mut stage = Stage::open("a.txt", "one\n", 70, 4);
        stage.keys(keys);
        assert_eq!(
            stage.screen()[3],
            bar(
                "NORMAL  a.txt  Not available in the terminal version yet",
                "1:1",
                70
            ),
            "{keys}"
        );
    }
}

/// Vim の知らせ（検索で見つからない・`:pwd` のフォルダ）はステータスバーに出る
#[test]
fn vim_notices_show_in_the_status_bar() {
    let mut stage = Stage::open("dir/a.txt", "one\n", 60, 4);
    stage.keys("/zz<CR>");
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  a.txt  E486: Pattern not found: zz", "1:1", 60)
    );
    stage.keys(":pwd<CR>");
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt  dir", "1:1", 60));
}

/// Normal の `Ctrl-J` `Ctrl-N` は `j`、`Ctrl-P` は `k`（回数とオペレータのあとでも）
#[test]
fn ctrl_j_n_p_move_like_j_and_k() {
    let mut stage = Stage::open("a.txt", "one\ntwo\nthree\nfour\n", 30, 6);
    stage.keys("l<C-j>");
    assert_eq!(stage.cursor(), Some((1, 1)));
    assert_eq!(stage.screen()[5], bar("NORMAL  a.txt", "2:2", 30));
    stage.keys("2<C-n>");
    assert_eq!(stage.screen()[5], bar("NORMAL  a.txt", "4:2", 30));
    stage.keys("<C-p>");
    assert_eq!(stage.screen()[5], bar("NORMAL  a.txt", "3:2", 30));
    stage.keys("d<C-p>");
    assert_eq!(
        stage.screen(),
        [
            "one",
            "four",
            "",
            "~",
            "~",
            &bar("NORMAL  a.txt [+]", "2:2", 30)
        ]
    );
    stage.keys("v<C-p>d");
    assert_eq!(stage.screen()[0], "our");
}

/// Insert の `Ctrl-J` は改行（字下げを引き継ぐ）、`Ctrl-H` は前の 1 字を消す
#[test]
fn ctrl_j_breaks_the_line_and_ctrl_h_erases_in_insert_mode() {
    let mut stage = Stage::open("a.txt", "  one\n", 30, 5);
    stage.keys("Aab<C-h><C-j>c");
    assert_eq!(
        stage.screen(),
        [
            "  onea",
            "  c",
            "",
            "~",
            &bar("INSERT  a.txt [+]", "2:4", 30)
        ]
    );
    assert_eq!(stage.cursor(), Some((3, 1)));
    // `.` は、Enter と Backspace を打ったときと同じに繰り返す
    stage.keys("<Esc>gg.");
    assert_eq!(stage.screen()[..3], ["  oneaa", "  c", "  c"]);
}

/// 知らせは時間で消える（誤りは長め）。次のキーでも消える
#[test]
fn notices_go_away_in_time() {
    let mut stage = Stage::open("a.txt", "one\n", 40, 4);
    stage.keys(":w<CR>");
    assert!(stage.screen()[3].contains("Saved"));
    stage.advance(3_999);
    assert!(stage.screen()[3].contains("Saved"));
    stage.advance(1);
    assert_eq!(stage.screen()[3], bar("NORMAL  a.txt", "1:1", 40));
    // 誤りは 8 秒
    stage.keys("<F1>");
    stage.advance(7_999);
    assert!(stage.screen()[3].contains("Not available"));
    stage.advance(1);
    assert!(!stage.screen()[3].contains("Not available"));
    // 前の知らせの時刻で、あとの知らせを消さない
    stage.keys("<F1>");
    stage.advance(5_000);
    stage.keys(":w<CR>");
    stage.advance(3_000);
    assert!(stage.screen()[3].contains("Saved"));
    stage.keys("l");
    assert!(!stage.screen()[3].contains("Saved"));
}

/// 貼り付けは 1 つの編集で入る（改行は LF にそろえる）。Visual モードでは貼らない
#[test]
fn pasting_inserts_the_text_at_once() {
    let mut stage = Stage::open("a.txt", "  one\n", 30, 5);
    stage.keys("A").paste("x\r\ny\rz");
    assert_eq!(stage.screen()[..4], ["  onex", "y", "z", ""]);
    stage.keys("<Esc>u");
    assert_eq!(stage.screen()[..2], ["  one", ""]);
    stage.keys("v").paste("q");
    assert_eq!(stage.screen()[..2], ["  one", ""]);
}

/// ファイルの名前と知らせの中の制御文字（ESC・BEL・改行・C1）は端末に流さず、絵の字（`␛` `␇`）か置き換えの字
/// （`�`）で描く。文字コードで表せない字（C1 の制御文字）の知らせも同じ
#[test]
fn control_characters_in_names_and_notices_do_not_reach_the_terminal() {
    let mut stage = Stage::open("a\u{1b}[2J\u{7}\nb.txt", "one\n", 70, 4);
    assert_eq!(stage.screen()[3], bar("NORMAL  a␛[2J␇�b.txt", "1:1", 70));
    stage.keys("x:w<CR>");
    assert_eq!(
        stage.screen()[3],
        bar("NORMAL  a␛[2J␇�b.txt  Saved a␛[2J␇�b.txt", "1:1", 70)
    );

    // Shift_JIS の「日本語のテキストです。」
    let sjis = b"\x93\xfa\x96\x7b\x8c\xea\x82\xcc\x83\x65\x83\x4c\x83\x58\x83\x67\x82\xc5\x82\xb7\x81\x42\x0a";
    let host = MemoryHost::default().with_file("sjis.txt", &sjis[..]);
    let mut stage = Stage::open_in(host, "sjis.txt", 70, 4);
    stage.keys("i").paste("\u{85}\u{1b}");
    stage.keys("<Esc>:w<CR>");
    assert_eq!(stage.file(), Some(&sjis[..]));
    let screen = stage.screen();
    assert!(
        screen[3].starts_with("NORMAL  sjis.txt [+]  \"�\" cannot be represented in "),
        "{:?}",
        screen[3]
    );
    assert_eq!(screen[0], "�␛日本語のテキストです。");
    for line in &screen {
        assert!(!line.contains(char::is_control), "{line:?}");
    }
}

/// 幅を変えると折り返しが追い、カーソルは見える所に残る
#[test]
fn resizing_rewraps_the_text_and_keeps_the_cursor_shown() {
    let mut stage = Stage::open("a.txt", "abcdefgh\n1\n2\n3\n4\n5\n", 10, 4);
    stage.keys("G");
    assert_eq!(stage.screen()[..3], ["4", "5", ""]);
    assert_eq!(stage.cursor(), Some((0, 1)));
    stage.resize(4, 4);
    assert_eq!(stage.screen()[3], "NOR…");
    assert_eq!(stage.cursor(), Some((0, 1)));
    stage.keys("gg");
    assert_eq!(stage.screen()[..3], ["abcd", "efgh", "1"]);
    assert_eq!(stage.cursor(), Some((0, 0)));
    // 狭めて上の行の段が増え、カーソルの行が下へ押し出されたら、見える所までスクロールする
    let mut stage = Stage::open("a.txt", &format!("a\n{}\ncc\n", "b".repeat(16)), 10, 4);
    stage.keys("G");
    assert_eq!(stage.screen()[..3], ["bbbbbb", "cc", ""]);
    stage.resize(4, 4);
    assert_eq!(stage.screen()[..3], ["bbbb", "cc", ""]);
    assert_eq!(stage.cursor(), Some((0, 1)));
}

/// 大きさが変わった知らせが届く前に端末が小さくなっていても、落ちずに入る所だけ描き、カーソルを端末の外に
/// 置かない
#[test]
fn a_terminal_that_shrank_before_the_notice_is_drawn_safely() {
    let mut stage = Stage::open("a.txt", "abcdefgh\n", 20, 4);
    stage.keys("$");
    assert_eq!(stage.cursor(), Some((7, 0)));
    stage.shrink_unnoticed(5, 2);
    assert_eq!(stage.screen(), ["abcde", ""]);
    assert_eq!(stage.cursor(), None);
}

/// 一番下の段をちょうど埋めた行の終わりにカーソルが来たら、1 段スクロールして次の段の頭に置く（Neovim と同じ）。
/// 本文が 1 段の画面ではスクロールせず、段の最後の列に置く
#[test]
fn the_cursor_after_a_full_bottom_row_scrolls_one_row() {
    let mut stage = Stage::open("a.txt", "ab\n", 4, 3);
    stage.keys("Acd");
    assert_eq!(stage.screen()[..2], ["abcd", ""]);
    assert_eq!(stage.cursor(), Some((0, 1)));
    // 本文 2 段の一番下
    let mut stage = Stage::open("a.txt", "x\nab\n", 4, 3);
    stage.keys("jAcd");
    assert_eq!(stage.screen()[..2], ["abcd", ""]);
    assert_eq!(stage.cursor(), Some((0, 1)));
    // 本文 1 段
    let mut stage = Stage::open("a.txt", "ab\n", 4, 2);
    stage.keys("Acd");
    assert_eq!(stage.screen()[0], "abcd");
    assert_eq!(stage.cursor(), Some((3, 0)));
}

/// 小さすぎる端末でも落ちず、描ける分だけ描く（幅か高さが 0 なら何も描かない）
#[test]
fn tiny_terminals_do_not_break() {
    for (columns, rows) in [(0, 0), (0, 3), (3, 0), (1, 1), (1, 2), (2, 1)] {
        let mut stage = Stage::open("a.txt", "あいう\tx\n", columns, rows);
        stage.keys("Ai<Esc>:w<CR>");
        let screen = stage.screen();
        assert_eq!(screen.len(), usize::from(rows), "{columns}x{rows}");
        if let Some((x, y)) = stage.cursor() {
            assert!(x < columns && y < rows, "{columns}x{rows}");
        }
    }
    let mut stage = Stage::open("a.txt", "one\n", 1, 1);
    assert_eq!(stage.screen(), ["o"]);
    let mut stage = Stage::open("a.txt", "one\n", 3, 2);
    assert_eq!(stage.screen(), ["one", "NO…"]);
}

/// 打つキー（Vim の書き方）を選ぶ
fn any_keys() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec![
            "i", "a", "o", "x", "d", "w", "j", "k", "l", "h", "u", "v", "V", "G", "g", "$", "p",
            "y", ":", "/", "q", "Z", "<Esc>", "<CR>", "<BS>", "<Tab>", "<C-r>", "<C-v>", "<C-e>",
            "<C-d>", "<C-h>", "<C-j>", "<C-n>", "<C-p>", "<F1>", "あ", "\t", " ", "e\u{301}",
        ]),
        0..30,
    )
    .prop_map(|keys| keys.concat())
}

fn any_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec![
            "a", "b", " ", "あ", "\t", "\n", "e\u{301}", "\u{1b}", "\u{9b}", "\u{7f}", "\r", "👍🏽",
        ]),
        0..40,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    /// どのテキスト・キー・大きさでも: 落ちない、画面に制御文字を流さない、カーソルは画面の中
    #[test]
    fn any_keys_on_any_terminal_keep_the_screen_sane(
        text in any_text(),
        keys in any_keys(),
        paste in any_text(),
        columns in 0_u16..12,
        rows in 0_u16..6,
        resized in (0_u16..12, 0_u16..6),
    ) {
        let mut stage = Stage::open("a.txt", &text, columns, rows);
        stage.keys(&keys).paste(&paste);
        stage.resize(resized.0, resized.1);
        let screen = stage.screen();
        prop_assert_eq!(screen.len(), usize::from(resized.1));
        for line in &screen {
            prop_assert!(!line.contains(char::is_control), "{:?}", line);
        }
        if let Some((x, y)) = stage.cursor() {
            prop_assert!(x < resized.0 && y < resized.1);
        }
    }
}
