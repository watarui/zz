//! 画面のないエディタの口: 当てなかった依頼の返し方・押したキーをだれが受けたか・折り返し

use super::{Editing, GraphemeWrap, HeadlessEditor, Taken};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::history::{Revision, SavedLines};
use crate::text::{RopeText, TextSource as _};
use crate::vim::{CommandLineKind, ModeKind, Notice, Overwrite, ScreenRows, Settings, VimEffect};

fn editor(text: &str) -> HeadlessEditor {
    HeadlessEditor::new(RopeText::new(text), 0, Settings::default())
}

fn press(editor: &mut HeadlessEditor, key: Key) -> super::Pressed {
    editor.press(KeyInput::plain(key, Millis(0)))
}

/// 文字を 1 つずつ押し（`\r` は Enter）、当てなかった依頼をつなげて返す
fn requests_of(editor: &mut HeadlessEditor, keys: &str) -> Vec<VimEffect> {
    let mut requests = Vec::new();
    for ch in keys.chars() {
        let key = if ch == '\r' {
            Key::Enter
        } else {
            Key::Char(ch)
        };
        requests.extend(press(editor, key).requests);
    }
    requests
}

/// キーを順に押し、押すたびにだれが受けたかを返す（キーの書き方は [`inputs`]）
fn keys(editor: &mut HeadlessEditor, keys: &str) -> Vec<Taken> {
    inputs(keys)
        .into_iter()
        .map(|input| editor.press(input).taken)
        .collect()
}

/// 書いたキーの並び。`<Esc>` `<CR>` `<BS>` `<Del>` `<Home>` `<End>` `<Up>` `<Down>` `<Left>` `<Right>` `<F2>` と、
/// Ctrl の付いた文字（`<C-w>`）は 1 つのキー
fn inputs(keys: &str) -> Vec<KeyInput> {
    let mut inputs = Vec::new();
    let mut rest = keys;
    while let Some(first) = rest.chars().next() {
        let special = rest
            .strip_prefix('<')
            .and_then(|after| after.split_once('>'))
            .and_then(|(name, after)| Some((special_key(name)?, after)));
        let ((key, modifier), after) = special.unwrap_or((
            (Key::Char(first), Modifier::None),
            &rest[first.len_utf8()..],
        ));
        inputs.push(KeyInput {
            key,
            modifier,
            at: Millis(0),
        });
        rest = after;
    }
    inputs
}

fn special_key(name: &str) -> Option<(Key, Modifier)> {
    if let Some(ch) = name.strip_prefix("C-") {
        let mut chars = ch.chars();
        return match (chars.next(), chars.next()) {
            (Some(ch), None) => Some((Key::Char(ch), Modifier::Control)),
            _ => None,
        };
    }
    let key = match name {
        "Esc" => Key::Escape,
        "CR" => Key::Enter,
        "BS" => Key::Backspace,
        "Del" => Key::Delete,
        "Home" => Key::Home,
        "End" => Key::End,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "F2" => Key::F2,
        _ => return None,
    };
    Some((key, Modifier::None))
}

/// 当てなかった依頼は、並んだ順にそのまま返す（知らせも文面にせず `Notify` のまま）
#[test]
fn requests_not_applied_come_back_in_order() {
    let ex = VimEffect::OpenCommandLine(CommandLineKind::Ex);
    let mut write = editor("abc\n");
    assert_eq!(
        requests_of(&mut write, ":w\r"),
        [ex.clone(), VimEffect::Write(Overwrite::Unforced)]
    );
    let mut quit = editor("abc\n");
    assert_eq!(
        requests_of(&mut quit, ":wq\r"),
        [ex, VimEffect::Write(Overwrite::Unforced), VimEffect::Close]
    );
    let mut search = editor("abc\n");
    assert_eq!(
        requests_of(&mut search, "/x\r"),
        [
            VimEffect::OpenCommandLine(CommandLineKind::SearchForward),
            VimEffect::Notify(Notice::PatternNotFound("x".into())),
        ]
    );
    assert_eq!(search.text().whole(), "abc\n");
}

/// 当てた依頼（置き換え・カーソル・元に戻す）は返さず、当てなかったもの（クリップボード）だけを返す。元に戻したあと
/// Vim に渡す知らせ（選択が変わった）も当て、その分の依頼と割り当ても同じ先に入る（今の Vim は、その知らせで
/// 当てない依頼も割り当ても返さないので、`u` の分は割り当て 1 つだけ）
#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "コピーした範囲が 1 つだけの期待値を書く"
)]
fn only_requests_not_applied_come_back_even_after_undo() {
    let mut editor = editor("abc\n");
    let deleted = press(&mut editor, Key::Char('x'));
    assert_eq!(deleted.taken, Taken::Vim);
    assert_eq!(
        deleted.requests,
        [VimEffect::CopyToClipboard {
            text: "a".into(),
            from: vec![0..1],
        }]
    );
    assert_eq!(editor.text().whole(), "bc\n");
    let undone = press(&mut editor, Key::Char('u'));
    assert_eq!(undone.taken, Taken::Vim);
    assert_eq!(undone.requests, []);
    assert_eq!(editor.text().whole(), "abc\n");
    assert_eq!((editor.undo_steps(), editor.redo_steps()), (0, 1));
    assert_eq!(editor.selection(), 0..0);
}

/// 押したキーをだれが受けたか
#[test]
fn taken_says_who_took_the_key() {
    let mut normal = editor("abc\n");
    assert_eq!(press(&mut normal, Key::Char('x')).taken, Taken::Vim);
    assert_eq!(normal.text().whole(), "bc\n");

    let mut insert = editor("abc\n");
    press(&mut insert, Key::Char('i'));
    assert_eq!(insert.mode(), ModeKind::Insert);
    assert_eq!(press(&mut insert, Key::Char('a')).taken, Taken::Editor);
    assert_eq!(insert.text().whole(), "aabc\n");
    // エディタの打鍵に当てないキーは、だれも受けず何も変えない
    let before = (insert.text().whole().into_owned(), insert.selection());
    assert_eq!(press(&mut insert, Key::F2).taken, Taken::Nobody);
    assert_eq!(
        (insert.text().whole().into_owned(), insert.selection()),
        before
    );

    let mut command_line = editor("abc\n");
    press(&mut command_line, Key::Char(':'));
    assert_eq!(command_line.mode(), ModeKind::CommandLine);
    let typed = command_line.press(KeyInput {
        key: Key::Char('a'),
        modifier: Modifier::None,
        at: Millis(0),
    });
    assert_eq!(typed.taken, Taken::CommandLine);
    assert_eq!(command_line.text().whole(), "abc\n");
}

/// 範囲がテキストの外・文字の途中の置き換えは当てない（テキストも元に戻す履歴も版も変わらない）
#[test]
fn a_replacement_that_cannot_be_recorded_is_not_applied() {
    let mut editor = editor("abあ\n");
    let before = editor.revision();
    for range in [2..10, 10..12, 3..4] {
        let replace = VimEffect::Replace {
            range: range.clone(),
            text: "x".into(),
            saved: SavedLines::Changed,
        };
        editor.apply(&[replace], None, Millis(0), &mut Vec::new());
        assert_eq!(editor.text().whole(), "abあ\n", "{range:?}");
    }
    assert_eq!((editor.undo_steps(), editor.revision()), (0, before));
}

/// 改行のあとに消す字下げの範囲が、カーソルより長くテキストの外でも落ちない（消せない分は消さない）
#[test]
fn breaking_a_line_with_a_strip_out_of_the_text_does_not_panic() {
    let mut editor = editor("ab");
    editor.set_selection(1..1);
    let effect = VimEffect::BreakLine { strip: 0..100 };
    editor.apply(&[effect], None, Millis(0), &mut Vec::new());
    assert_eq!(editor.text().whole(), "a\nb");
    assert!(editor.selection().end <= editor.text().whole().len());
}

/// 描くカーソルは、Visual モードなら選択の動く側の端の文字、ほかは選択の頭
/// 渡した変更の始まりの行へ `]c` `[c` で動く（渡さなければ動かない）
#[test]
fn bracket_c_moves_to_the_change_starts_given() {
    let mut editor = editor("a\nb\nc\nd\ne\n");
    keys(&mut editor, "]c");
    assert_eq!(editor.shown_cursor(), 0);
    editor.set_change_starts(vec![1, 3]);
    assert_eq!(editor.change_starts(), [1, 3]);
    keys(&mut editor, "]c");
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 1);
    keys(&mut editor, "]c");
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 3);
    keys(&mut editor, "[c");
    assert_eq!(editor.text().line_of(editor.shown_cursor()), 1);
}

#[test]
fn shown_cursor_is_the_moving_end_in_visual_mode() {
    let mut editor = editor("abc\n");
    requests_of(&mut editor, "l");
    assert_eq!(editor.shown_cursor(), 1);
    requests_of(&mut editor, "vl");
    assert_eq!(editor.selection(), 1..3);
    assert_eq!(editor.shown_cursor(), 2);
    let mut wide = self::editor("あいう\n");
    requests_of(&mut wide, "vl");
    assert_eq!((wide.selection(), wide.shown_cursor()), (0..6, 3));
}

/// テキストの版は、編集で変わり、元に戻すと前の版に戻る（保存したときの版と比べて変更ありを決められる）
#[test]
fn revision_follows_edits_and_undo() {
    let mut editor = editor("abc\n");
    let saved = editor.revision();
    requests_of(&mut editor, "x");
    assert_ne!(editor.revision(), saved);
    requests_of(&mut editor, "u");
    assert_eq!(editor.revision(), saved);
}

/// 替えた設定は次のキーから効く（字下げの幅）
#[test]
fn changed_settings_take_effect_from_the_next_key() {
    let mut editor = editor("a");
    editor.set_settings(Settings {
        shift_width: TabWidth::new(2).unwrap(),
        ..Settings::default()
    });
    requests_of(&mut editor, ">>");
    assert_eq!(editor.text().whole(), "  a");
}

/// Insert モードの上下の矢印は、1 行上・下の同じ見た目の列にかかる字の前へ動く（全角は 2 列、タブは字下げの幅の
/// 倍数の列まで。行が短ければ行末）。最初の行の上・最後の行の下へは動かない。テキストと抜けたあとのカーソルは
/// Neovim（`shiftwidth=4 tabstop=4`）で打ったものと同じ
#[test]
fn insert_up_and_down_keep_the_display_column() {
    for (text, typed, expected, cursor) in [
        ("abc\nxyz", "lia<Down>b<Esc>", "aabc\nxybz", 7),
        ("abc\nxyz", "jlia<Up>b<Esc>", "abbc\nxayz", 2),
        ("abc\nxyz", "ia<Up>b<Esc>", "ababc\nxyz", 1),
        ("abc\nxyz", "jia<Down>b<Esc>", "abc\nabxyz", 5),
        ("a\tb\n0123456789", "A<Down>X<Esc>", "a\tb\n01234X56789", 9),
        ("あいう\nabcdef", "lla<Down>X<Esc>", "あいう\nabcdefX", 16),
        ("abcdef\nあいう", "lla<Down>X<Esc>", "abcdef\nあXいう", 10),
        ("abcdef\n\tx", "lla<Down>X<Esc>", "abcdef\nX\tx", 7),
        ("abcdef\n\tx", "llla<Down>X<Esc>", "abcdef\n\tXx", 8),
        ("x\ty\n0123456789", "la<Down>X<Esc>", "x\ty\n0123X456789", 8),
        ("ab\n\nxy", "a<Down>X<Esc>", "ab\nX\nxy", 3),
    ] {
        let mut editor = editor(text);
        keys(&mut editor, typed);
        assert_eq!(editor.text().whole(), expected, "{text:?} {typed}");
        assert_eq!(editor.selection(), cursor..cursor, "{text:?} {typed}");
    }
}

/// Insert モードの上下の矢印で動いたら、元に戻す段も `.` で繰り返す入力も、動く前と後で分かれる（Neovim と同じ）。
/// 動けなかったら分けない
#[test]
fn insert_up_and_down_cut_the_undo_step_and_the_repeat() {
    let mut undo = editor("abc\nxyz");
    keys(&mut undo, "lia<Down>b<Esc>u");
    assert_eq!(undo.text().whole(), "aabc\nxyz");
    assert_eq!(undo.selection(), 7..7);
    let mut repeat = editor("abc\nxyz");
    keys(&mut repeat, "lia<Down>b<Esc>j0.");
    assert_eq!(repeat.text().whole(), "aabc\nbxybz");
    assert_eq!(repeat.selection(), 5..5);
    let mut stayed = editor("abc\nxyz");
    assert_eq!(
        keys(&mut stayed, "ia<Up>b<Esc>u"),
        [
            Taken::Vim,
            Taken::Editor,
            Taken::Editor,
            Taken::Editor,
            Taken::Vim,
            Taken::Vim
        ]
    );
    assert_eq!(stayed.text().whole(), "abc\nxyz");
}

/// 打つモードの Delete・Home・End はエディタの打鍵: Delete はカーソルの後ろの 1 文字を消し（行末なら行をつなぐ）、
/// 元に戻す段を切らない。Home・End は行頭（字下げの前）・行末へ動き、矢印と同じく段と `.` で繰り返す入力を切る。
/// テキストと抜けたあとのカーソルは、Neovim で同じキーを打ったものと同じ。Normal モードではだれも受けない
#[test]
fn delete_home_and_end_while_typing() {
    for (text, typed, expected, cursor) in [
        ("abc", "ix<Del>y<Esc>", "xybc", 1),
        ("abc", "ix<Del>y<Esc>u", "abc", 0),
        ("abc", "i<Del><Del><Esc>u", "abc", 0),
        ("ab\ncd", "A<Del><Esc>", "abcd", 1),
        ("ab\ncd", "A<Del>x<Esc>u", "ab\ncd", 0),
        ("abc", "iab<End>c<Esc>", "ababcc", 5),
        ("abc", "iab<End>c<Esc>u", "ababc", 4),
        ("abc\nxyz", "iab<End>c<Esc>j0.", "ababcc\ncxyz", 7),
        ("abc", "Ax<Home>y<Esc>", "yabcx", 0),
        ("abc", "Ax<Home>y<Esc>u", "abcx", 0),
        ("  abc", "A<Home>y<Esc>", "y  abc", 0),
        // Replace モードも同じ
        ("abcd", "Rx<Del>y<Esc>", "xyd", 1),
        ("abcd", "Rx<Del>y<Esc>u", "abcd", 0),
        ("abcd", "lRx<End>y<Esc>", "axcdy", 4),
        ("abcd", "Rx<Home>y<Esc>u", "xbcd", 0),
    ] {
        let mut editor = editor(text);
        keys(&mut editor, typed);
        assert_eq!(editor.text().whole(), expected, "{text:?} {typed}");
        assert_eq!(editor.selection(), cursor..cursor, "{text:?} {typed}");
    }
    let mut normal = editor("abc");
    assert_eq!(keys(&mut normal, "<Del><Home><End>"), [Taken::Nobody; 3]);
    assert_eq!((&*normal.text().whole(), normal.selection()), ("abc", 0..0));
}

/// コマンドラインでは、Ctrl の付いた文字を文字として入れない。`Ctrl-C` `Ctrl-[` は閉じ、`Ctrl-H` は 1 文字
/// （空なら閉じる）、`Ctrl-U` は全部、`Ctrl-W` は語を消す。残る入力と閉じたかは、Neovim の `:` の行で同じキーを
/// 打ったものと同じ（`None` は閉じた）。Vim にも消したあとの入力を知らせる
#[test]
fn control_keys_on_the_command_line_edit_it_like_neovim() {
    for (typed, left) in [
        ("abc def<C-w>", Some("abc ")),
        ("abc def  <C-w>", Some("abc ")),
        ("abc.def<C-w>", Some("abc.")),
        ("abc..<C-w>", Some("abc")),
        ("x.<C-w>", Some("x")),
        ("a_b<C-w>", Some("")),
        ("abcあいう<C-w>", Some("abc")),
        ("あいう漢字<C-w>", Some("あいう")),
        ("abc\u{3000}def<C-w>", Some("abc\u{3000}")),
        ("abc \u{3000}<C-w>", Some("abc")),
        ("abc\u{3000} <C-w>", Some("abc")),
        ("a b<C-w><C-w>", Some("")),
        ("<C-w>", Some("")),
        ("abc<C-u>", Some("")),
        ("ab  <C-u>", Some("")),
        ("<C-u>", Some("")),
        ("abc<C-h>", Some("ab")),
        ("<C-h>", None),
        ("a<C-h><C-h>", None),
        ("ab<C-w><C-h>", None),
        ("ab<C-u><BS>", None),
        ("abc<C-c>", None),
        ("abc<C-[>", None),
        ("abc<C-x>", Some("abc")),
    ] {
        let mut editor = editor("abc\n");
        keys(&mut editor, ":");
        keys(&mut editor, typed);
        let open = editor.mode() == ModeKind::CommandLine;
        assert_eq!(
            open.then_some(editor.typed_command.as_str()),
            left,
            "{typed}"
        );
        let told = editor.vim.command_line().map(|(_, text)| text);
        assert_eq!(told, left, "{typed}");
    }
    // 受けない Ctrl の文字は、だれも受けない
    let mut editor = editor("abc\n");
    assert_eq!(
        keys(&mut editor, ":a<C-x><C-w>"),
        [
            Taken::Vim,
            Taken::CommandLine,
            Taken::Nobody,
            Taken::CommandLine
        ]
    );
}

// MARK: 保存の前後

/// GUI の保存と同じ順で、終わりに改行を足して保存したことにする（段を切る → 書く → 足す → 段を切る）。保存した版を返す
fn save_adding_final_newline(editor: &mut HeadlessEditor) -> Revision {
    editor.seal();
    editor.append_final_newline();
    editor.seal()
}

/// 保存で足した終わりの改行は、前の編集と別の 1 段。足しても、元に戻しても、やり直しても、カーソルは動かない。
/// 保存した版は足した改行まで入れた版で、戻すと保存していない変更になる
#[test]
fn the_added_final_newline_is_one_step_that_keeps_the_cursor() {
    let mut editor = editor("ab\ncd");
    keys(&mut editor, "jxggl");
    let saved = save_adding_final_newline(&mut editor);
    let state = |editor: &HeadlessEditor| (editor.text().whole().into_owned(), editor.selection());
    assert_eq!(state(&editor), ("ab\nd\n".into(), 1..1));
    assert_eq!(editor.revision(), saved);
    keys(&mut editor, "u");
    assert_eq!(state(&editor), ("ab\nd".into(), 1..1));
    assert_ne!(editor.revision(), saved);
    keys(&mut editor, "<C-r>");
    assert_eq!(state(&editor), ("ab\nd\n".into(), 1..1));
    assert_eq!(editor.revision(), saved);
    keys(&mut editor, "uu");
    assert_eq!(state(&editor), ("ab\ncd".into(), 3..3));
}

/// 足しても、選択の一覧はそのまま残る（主の選択・ほかの選択と、それぞれの向き。Vim を使わないときの Shift+矢印や、
/// 次の同じ語を選んで足した選択）
#[test]
fn the_added_final_newline_keeps_every_selection_and_its_direction() {
    use crate::config::KeyStyle;
    use crate::text::{Selection, Selections};

    let mut editor = editor("aa bb cc dd");
    editor.set_key_style(KeyStyle::Plain);
    let list = vec![
        Selection::new(0, 2),
        Selection::new(5, 3),
        Selection::new(9, 11),
    ];
    let selections = Selections::new(list, 1).expect("not empty");
    let _ = editor.select(&selections);
    save_adding_final_newline(&mut editor);
    assert_eq!(editor.text().whole(), "aa bb cc dd\n");
    assert_eq!(editor.buffer().selections(), &selections);
}

/// 段を切ると、Vim の段のまとまりの外で続けて打った字（いまの打鍵にはない。Vim でないキーの割り当てを足したときの
/// 分）も、切る前と後で別の段になる。返す版は今の版
#[test]
fn sealing_cuts_the_step_of_typing_outside_vim() {
    let mut editor = editor("a");
    editor.replace(1..1, "b");
    let sealed = editor.seal();
    assert_eq!(sealed, editor.revision());
    editor.replace(2..2, "c");
    keys(&mut editor, "u");
    assert_eq!(editor.text().whole(), "ab");
    assert_eq!(editor.revision(), sealed);
}

/// Insert モードの途中で保存して足しても、打っている段と `.` で繰り返す入力は切らない（回数つきの `A` の回数も
/// 保存の前後をつないだもの。足した改行は打っている段に入り、抜けてから `u` 1 回で入力ごと戻る）。行末で打って
/// いたら、カーソルは足した改行の前に残る
#[test]
fn saving_while_typing_keeps_the_step_and_the_repeat() {
    let mut editor = editor("x");
    keys(&mut editor, "3Aab");
    save_adding_final_newline(&mut editor);
    assert_eq!(
        (&*editor.text().whole(), editor.selection()),
        ("xab\n", 3..3)
    );
    keys(&mut editor, "c<Esc>");
    assert_eq!(editor.text().whole(), "xabcabcabc\n");
    keys(&mut editor, ".");
    assert_eq!(editor.text().whole(), "xabcabcabcabcabcabc\n");
    keys(&mut editor, "uu");
    assert_eq!(editor.text().whole(), "x");
}

/// 空にしてから入れ直したテキストに足した改行は、最後の行の終わりの印になる（`G` は足した改行の前の行へ。
/// Vim が行として数えていた終わりの空の行に付けたなら、その行へ）
#[test]
fn the_added_final_newline_ends_the_last_line() {
    for (typed, expected, last) in [("ggdGix<Esc>", "x\n", 0), ("ggdGix<CR><Esc>", "x\n\n", 2)] {
        let mut editor = editor("ab\n");
        keys(&mut editor, typed);
        save_adding_final_newline(&mut editor);
        assert_eq!(editor.text().whole(), expected, "{typed}");
        keys(&mut editor, "G");
        assert_eq!(editor.selection(), last..last, "{typed}");
    }
}

/// タブの幅を `tab_width` で数える（幅 8 なら、行頭のタブのあと 3 文字目で段が切れる）
#[test]
fn grapheme_wrap_counts_tabs_with_its_width() {
    let rows = |tab_width| {
        GraphemeWrap {
            columns: 10,
            tab_width: TabWidth::new(tab_width).expect("the width is in range"),
        }
        .rows(0, "\tabc")
        .unwrap_or_default()
        .iter()
        .map(|row| row.start)
        .collect::<Vec<_>>()
    };
    assert_eq!(rows(4), [0]);
    assert_eq!(rows(8), [0, 3]);
}

/// 元に戻すパッチのどれかがテキストと合わなければ、1 つも当てずにテキストを変えない（Shell の
/// `EditRecorder::step` と同じく、写しの上で全部を確かめてから当てる。合わなかった履歴は Shell と同じく消す）
#[test]
fn an_undo_with_a_patch_that_does_not_match_leaves_the_text() {
    // 矩形の挿入は、1 行目に打った分とほかの行に入れた分の 2 つのパッチで 1 段になる
    for tampered in ["Yab\nZcd\n", "Zab\nYcd\n"] {
        let mut editor = editor("ab\ncd\n");
        keys(&mut editor, "<C-v>jIZ<Esc>");
        assert_eq!(editor.text().whole(), "Zab\nZcd\n");
        editor.set_text(tampered);
        keys(&mut editor, "u");
        assert_eq!(editor.text().whole(), tampered);
        assert_eq!(editor.undo_steps(), 0, "{tampered:?}");
    }
}

/// 100 MB のテキストで、開く（Rope を作る）・1 文字打つ・`:%s`・元に戻す・やり直すと、本文の型に行ごとの編集
/// （約 200 万）を 1 回で当てて元に戻す時間を測る。release で流す:
/// `cargo test --release -p zz-core measure_a_giant_text -- --ignored --nocapture`
#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_a_giant_text() {
    use std::fmt::Write as _;
    use std::time::Instant;

    use crate::text::history::EmptyLastLine;
    use crate::text::{Edit, Selections, TextBuffer};
    use crate::vim::Event;

    const SIZE: usize = 100 * 1024 * 1024;
    let mut text = String::with_capacity(SIZE + 64);
    let mut rows = 0;
    while text.len() < SIZE {
        let _ = writeln!(text, "line {rows:07}: the quick brown fox jumps over a dog");
        rows += 1;
    }
    let report = |name: &str, started: Instant| {
        eprintln!("{name:<36} {:>10.2?}", started.elapsed());
    };
    eprintln!("{} バイト・{rows} 行", text.len());
    let started = Instant::now();
    let rope = RopeText::new(&text);
    report("開く（Rope を作る）", started);
    let started = Instant::now();
    let mut editor = HeadlessEditor::new(rope, 0, Settings::default());
    report("画面のないエディタを作る", started);
    drop(text);
    keys(&mut editor, &format!("{}Gi", rows / 2));
    let started = Instant::now();
    assert_eq!(keys(&mut editor, "x"), [Taken::Editor]);
    report("1 文字打つ（真ん中の行）", started);
    let started = Instant::now();
    keys(&mut editor, "<Esc>");
    report("打つモードを抜ける", started);
    keys(&mut editor, ":");
    let started = Instant::now();
    let handled = editor.handle(Event::CommandLineSubmitted("%s/fox/cat/g".into()));
    report(":%s/fox/cat/g", started);
    assert!(editor.text().line(0).contains("cat"));
    let replaces = handled
        .reaction
        .effects()
        .iter()
        .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
        .count();
    let patches = editor
        .buffer
        .history()
        .clone()
        .undo()
        .map_or(0, |replay| replay.patches().len());
    eprintln!("  置き換えの依頼 {replaces} 個・元に戻す段のパッチ {patches} 個");
    let started = Instant::now();
    keys(&mut editor, "u");
    report("元に戻す（:%s）", started);
    assert!(editor.text().line(0).contains("fox"));
    let started = Instant::now();
    keys(&mut editor, "<C-r>");
    report("やり直す（:%s）", started);
    assert!(editor.text().line(0).contains("cat"));
    // 本文の型に、行ごとの 1 つずつの編集を 1 回で当てる（後ろの行から並べるので、どの範囲も当てる前の位置のまま）
    let edits: Vec<Edit> = (0..editor.text().line_count())
        .rev()
        .filter_map(|line| {
            let at = editor.text().line(line).find("cat")?;
            let start = editor.text().line_start(line) + at;
            Some(Edit::new(start..start + 3, "dog"))
        })
        .collect();
    let count = edits.len();
    let mut buffer = TextBuffer::new(editor.text().clone(), &Selections::cursor(0));
    drop(editor);
    let started = Instant::now();
    assert!(buffer.edit(edits, &Selections::cursor(0)).is_ok());
    report(&format!("{count} 個の編集を 1 回で当てる"), started);
    assert!(buffer.text().line(0).contains("dog"));
    let started = Instant::now();
    assert!(buffer.undo(EmptyLastLine::Uncounted).is_some());
    report("元に戻す（その編集）", started);
    assert!(buffer.text().line(0).contains("cat"));
}

/// 打っている途中の読み直しは、打った分とも、そのあとで打つ分とも別の段で、入力もそこで区切る（`Ctrl-U` は
/// 読み直したあとに打った分だけを消す）
#[test]
fn reloading_while_typing_is_a_step_of_its_own() {
    use crate::text::Selections;

    // 読み直したあと、呼ぶ側が行と列を保ったカーソルを置き直す（GUI と同じ）
    let reloaded = || {
        let mut editor = editor("one\n");
        keys(&mut editor, "iabc");
        let _ = editor.reload("two\n");
        let _ = editor.select(&Selections::cursor(3));
        editor
    };
    let mut editor = reloaded();
    keys(&mut editor, "x<Esc>");
    assert_eq!(editor.text().whole(), "twox\n");
    keys(&mut editor, "u");
    assert_eq!(editor.text().whole(), "two\n");
    keys(&mut editor, "u");
    assert_eq!(editor.text().whole(), "abcone\n");

    let mut editor = reloaded();
    keys(&mut editor, "x<C-u>");
    assert_eq!(editor.text().whole(), "two\n");
}

/// 読み直しは、読み取り専用でも全体を置き換える 1 段。元に戻すと前のテキストに戻る
#[test]
fn reloading_replaces_the_whole_text_in_one_step() {
    let mut editor = editor("ab\ncd");
    keys(&mut editor, "x");
    editor.set_editing(Editing::Blocked);
    editor.reload("new\n");
    assert_eq!(editor.text().whole(), "new\n");
    editor.set_editing(Editing::Allowed);
    keys(&mut editor, "u");
    assert_eq!(editor.text().whole(), "b\ncd");
}
