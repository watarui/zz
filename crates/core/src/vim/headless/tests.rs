//! 画面のないエディタの口: 当てなかった依頼の返し方・押したキーをだれが受けたか・折り返し

use proptest::prelude::*;

use super::{GraphemeWrap, HeadlessEditor, Screen, Taken};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::history::{Revision, SavedLines};
use crate::text::{StringText, TextSource as _};
use crate::vim::harness::FixedWidth;
use crate::vim::{
    CommandLineKind, Event, ModeKind, Notice, Overwrite, ScreenRows, Settings, VimEffect,
};

fn editor(text: &str) -> HeadlessEditor<StringText> {
    HeadlessEditor::new(StringText::new(text), 0, Settings::default())
}

fn press(editor: &mut HeadlessEditor<StringText>, key: Key) -> super::Pressed {
    editor.press(KeyInput::plain(key, Millis(0)))
}

/// 文字を 1 つずつ押し（`\r` は Enter）、当てなかった依頼をつなげて返す
fn requests_of(editor: &mut HeadlessEditor<StringText>, keys: &str) -> Vec<VimEffect> {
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
fn keys(editor: &mut HeadlessEditor<StringText>, keys: &str) -> Vec<Taken> {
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
        [ex.clone(), VimEffect::Write(Overwrite::Guarded)]
    );
    let mut quit = editor("abc\n");
    assert_eq!(
        requests_of(&mut quit, ":wq\r"),
        [ex, VimEffect::Write(Overwrite::Guarded), VimEffect::Close]
    );
    let mut search = editor("abc\n");
    assert_eq!(
        requests_of(&mut search, "/x\r"),
        [
            VimEffect::OpenCommandLine(CommandLineKind::SearchForward),
            VimEffect::Notify(Notice::PatternNotFound("x".into())),
        ]
    );
    assert_eq!(search.text.as_str(), "abc\n");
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
    assert_eq!(deleted.uses.len(), 1, "x の割り当て");
    assert_eq!(editor.text.as_str(), "bc\n");
    let undone = press(&mut editor, Key::Char('u'));
    assert_eq!(undone.taken, Taken::Vim);
    assert_eq!(undone.requests, []);
    assert_eq!(undone.uses.len(), 1, "u の割り当てだけ");
    assert_eq!(editor.text.as_str(), "abc\n");
    assert_eq!((editor.undo_steps(), editor.redo_steps()), (0, 1));
    assert_eq!(editor.selection, 0..0);
}

/// 押したキーをだれが受けたか
#[test]
fn taken_says_who_took_the_key() {
    let mut normal = editor("abc\n");
    assert_eq!(press(&mut normal, Key::Char('x')).taken, Taken::Vim);
    assert_eq!(normal.text.as_str(), "bc\n");

    let mut insert = editor("abc\n");
    press(&mut insert, Key::Char('i'));
    assert_eq!(insert.mode(), ModeKind::Insert);
    assert_eq!(press(&mut insert, Key::Char('a')).taken, Taken::Editor);
    assert_eq!(insert.text.as_str(), "aabc\n");
    // エディタの打鍵に当てないキーは、だれも受けず何も変えない
    let before = (insert.text.clone(), insert.selection.clone());
    assert_eq!(press(&mut insert, Key::F2).taken, Taken::Nobody);
    assert_eq!((insert.text.clone(), insert.selection.clone()), before);

    let mut command_line = editor("abc\n");
    press(&mut command_line, Key::Char(':'));
    assert_eq!(command_line.mode(), ModeKind::CommandLine);
    let typed = command_line.press(KeyInput {
        key: Key::Char('a'),
        modifier: Modifier::None,
        at: Millis(0),
    });
    assert_eq!(typed.taken, Taken::CommandLine);
    assert_eq!(command_line.text.as_str(), "abc\n");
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
        editor.apply(&[replace], &mut Vec::new(), &mut Vec::new());
        assert_eq!(editor.text.as_str(), "abあ\n", "{range:?}");
    }
    assert_eq!((editor.undo_steps(), editor.revision()), (0, before));
}

/// 改行のあとに消す字下げの範囲が、カーソルより長くテキストの外でも落ちない（消せない分は消さない）
#[test]
fn breaking_a_line_with_a_strip_out_of_the_text_does_not_panic() {
    let mut editor = editor("ab");
    editor.selection = 1..1;
    let effect = VimEffect::BreakLine { strip: 0..100 };
    editor.apply(&[effect], &mut Vec::new(), &mut Vec::new());
    assert_eq!(editor.text.as_str(), "a\nb");
    assert!(editor.selection.end <= editor.text.as_str().len());
}

/// 描くカーソルは、Visual モードなら選択の動く側の端の文字、ほかは選択の頭
#[test]
fn shown_cursor_is_the_moving_end_in_visual_mode() {
    let mut editor = editor("abc\n");
    requests_of(&mut editor, "l");
    assert_eq!(editor.shown_cursor(), 1);
    requests_of(&mut editor, "vl");
    assert_eq!(editor.selection, 1..3);
    assert_eq!(editor.shown_cursor(), 2);
    let mut wide = self::editor("あいう\n");
    requests_of(&mut wide, "vl");
    assert_eq!((wide.selection.clone(), wide.shown_cursor()), (0..6, 3));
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
    assert_eq!(editor.text.as_str(), "  a");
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
        assert_eq!(editor.text.as_str(), expected, "{text:?} {typed}");
        assert_eq!(editor.selection, cursor..cursor, "{text:?} {typed}");
    }
}

/// Insert モードの上下の矢印で動いたら、元に戻す段も `.` で繰り返す入力も、動く前と後で分かれる（Neovim と同じ）。
/// 動けなかったら分けない
#[test]
fn insert_up_and_down_cut_the_undo_step_and_the_repeat() {
    let mut undo = editor("abc\nxyz");
    keys(&mut undo, "lia<Down>b<Esc>u");
    assert_eq!(undo.text.as_str(), "aabc\nxyz");
    assert_eq!(undo.selection, 7..7);
    let mut repeat = editor("abc\nxyz");
    keys(&mut repeat, "lia<Down>b<Esc>j0.");
    assert_eq!(repeat.text.as_str(), "aabc\nbxybz");
    assert_eq!(repeat.selection, 5..5);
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
    assert_eq!(stayed.text.as_str(), "abc\nxyz");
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
        assert_eq!(editor.text.as_str(), expected, "{text:?} {typed}");
        assert_eq!(editor.selection, cursor..cursor, "{text:?} {typed}");
    }
    let mut normal = editor("abc");
    assert_eq!(keys(&mut normal, "<Del><Home><End>"), [Taken::Nobody; 3]);
    assert_eq!(
        (normal.text.as_str(), normal.selection.clone()),
        ("abc", 0..0)
    );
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

// MARK: 画面つきの口

/// 100 行（`0` から `99`）のテキストと、10 段・20 列の画面（余白は 3 段）
fn hundred_lines() -> (HeadlessEditor<StringText>, Screen) {
    let lines: Vec<String> = (0..100).map(|line| line.to_string()).collect();
    let wrap = GraphemeWrap {
        columns: 20,
        tab_width: 4,
    };
    (editor(&lines.join("\n")), Screen::new(10, wrap))
}

/// 画面つきでキーを順に押し、当てなかった依頼をつなげて返す
fn keys_on(
    editor: &mut HeadlessEditor<StringText>,
    screen: &mut Screen,
    keys: &str,
) -> Vec<VimEffect> {
    inputs(keys)
        .into_iter()
        .flat_map(|input| editor.press_on(screen, input).requests)
        .collect()
}

/// 画面の一番上の行
fn top_line(editor: &HeadlessEditor<StringText>, screen: &Screen) -> usize {
    screen
        .shown_rows(editor.text())
        .first()
        .map_or(0, |row| row.line)
}

/// 描くカーソルの行
fn cursor_line(editor: &HeadlessEditor<StringText>) -> usize {
    editor.text().line_of(editor.shown_cursor())
}

/// 描くカーソルが画面に見えているか
fn cursor_shown(editor: &HeadlessEditor<StringText>, screen: &Screen) -> bool {
    screen
        .cell_of(editor.text(), editor.shown_cursor())
        .is_some()
}

/// 画面つきで押すと、スクロールの依頼は画面に当てて返さない（`Ctrl-E` で一番上が 1 行下がる。`zt` はカーソルの
/// 行を、上に余白の 3 段を空けた所へ）
#[test]
fn pressing_on_a_screen_applies_the_scroll_requests() {
    let (mut editor, mut screen) = hundred_lines();
    assert_eq!(keys_on(&mut editor, &mut screen, "<C-e>"), []);
    assert_eq!(top_line(&editor, &screen), 1);
    assert!(cursor_shown(&editor, &screen));
    assert_eq!(keys_on(&mut editor, &mut screen, "50Gzt"), []);
    assert_eq!((cursor_line(&editor), top_line(&editor, &screen)), (49, 46));
}

/// 画面つきで押してカーソルが動いたら、上下に余白を空けて見せる（`G` で最後の行、`Ctrl-D` のあとも画面の中）。
/// Vim には画面の見えている範囲を渡す（`L` は、見えている最後の行から余白の 3 行だけ上）
#[test]
fn pressing_on_a_screen_reveals_the_cursor_and_passes_the_viewport() {
    let (mut editor, mut screen) = hundred_lines();
    keys_on(&mut editor, &mut screen, "L");
    assert_eq!(cursor_line(&editor), 6);
    keys_on(&mut editor, &mut screen, "G");
    assert_eq!(cursor_line(&editor), 99);
    assert!(cursor_shown(&editor, &screen));
    keys_on(&mut editor, &mut screen, "gg<C-d><C-d><C-d>");
    assert!(cursor_shown(&editor, &screen));
    assert_eq!(top_line(&editor, &screen), 15);
}

/// キーでない知らせ（Vim の外で選択が変わった）では、カーソルが動いても画面を動かさない。キーから起きた
/// コマンドラインの入力（インクリメンタルサーチ）では見せる
#[test]
fn handling_on_a_screen_reveals_only_after_keys() {
    let (mut editor, mut screen) = hundred_lines();
    let far = editor.text().line_start(50);
    editor.selection = far..far;
    let handled = editor.handle_on(&mut screen, Event::SelectionChanged);
    assert_eq!(handled.requests, []);
    assert_eq!((cursor_line(&editor), top_line(&editor, &screen)), (50, 0));
    keys_on(&mut editor, &mut screen, "gg/70");
    assert_eq!(cursor_line(&editor), 70);
    assert!(cursor_shown(&editor, &screen));
}

// MARK: 貼り付け

/// キーを押し、`<P>` の所で `pasted` を貼る。貼ったときにだれが受けたかを返す
fn keys_pasting(editor: &mut HeadlessEditor<StringText>, typed: &str, pasted: &str) -> Vec<Taken> {
    let mut parts = typed.split("<P>");
    keys(editor, parts.next().unwrap_or_default());
    parts
        .map(|part| {
            let taken = editor.paste(pasted).taken;
            keys(editor, part);
            taken
        })
        .collect()
}

/// Normal・Insert モードの貼り付けは、テキストとカーソルを Neovim の貼り付け（`nvim_paste`）と同じにする。
/// Normal モードはカーソルの字の後ろに入れて最後の字へ、元に戻す 1 段（戻すと貼る前のカーソルへ）で、`.` は同じものを
/// 後ろに入れる（回数も効く）。無名レジスタは変えない。Insert モードは打っている入力に入る（元に戻す段も `.` も
/// 分けない）。改行の CR LF・CR は LF にする（端末から貼るときの Neovim と同じ）
#[test]
fn paste_matches_neovim() {
    for (text, typed, pasted, expected, cursor) in [
        ("abc", "l<P>", "XY", "abXYc", 3),
        ("abc", "l<P>u", "XY", "abc", 1),
        ("abc", "l<P>u<C-r>", "XY", "abXYc", 1),
        ("abc", "l<P>l.", "XY", "abXYcXY", 6),
        ("abc", "l<P>03.", "XY", "aXYXYXYbXYc", 6),
        ("abc", "xl<P>.", "XY", "bcXYXY", 5),
        ("abc", "yll<P>p", "XY", "abXYac", 4),
        ("abc", "ix<Esc>l<P>u", "XY", "xabc", 1),
        ("abc", "l<P>", "X\nY", "abX\nYc", 4),
        ("abc\ndef", "l<P>", "X\nY\n", "abX\nY\nc\ndef", 6),
        ("abc\ndef", "l<P>j.", "X\nY", "abX\nYc\ndX\nYef", 10),
        ("abc", "$<P>", "XY", "abcXY", 4),
        ("", "<P>", "XY", "XY", 1),
        ("abc", "li<P>r<Esc>", "XY", "aXYrbc", 3),
        ("abc", "li<P>r<Esc>u", "XY", "abc", 1),
        ("abc", "liq<P>r<Esc>u", "XY", "abc", 1),
        ("abc", "liq<P>r<Esc>u<C-r>", "XY", "aqXYrbc", 1),
        ("abc", "liq<P>r<Esc>0.", "XY", "qXYraqXYrbc", 3),
        ("abc", "li<P><Esc>0.", "X\nY", "aX\nX\nYYbc", 5),
        ("abc", "li<P><Esc>", "X\r\nY\rZ", "aX\nY\nZbc", 5),
    ] {
        let mut editor = editor(text);
        let taken = keys_pasting(&mut editor, typed, pasted);
        assert_eq!(taken, [Taken::Editor], "{text:?} {typed}");
        assert_eq!(editor.text.as_str(), expected, "{text:?} {typed}");
        assert_eq!(editor.selection, cursor..cursor, "{text:?} {typed}");
    }
}

/// Replace モードは、カーソルから貼る字の数だけ行の中を置き換え、カーソルは貼ったものの後ろ（打って置き換えたのと
/// 同じ）。コマンドラインには最初の行だけを足す。Visual モードと、打ちかけのキーがあるときは貼らない。貼り付けは
/// キーの割り当てを使ったことにしない
#[test]
fn paste_in_the_other_modes() {
    for (text, typed, pasted, expected, cursor) in [
        ("abcd", "R<P><Esc>", "XY", "XYcd", 1),
        ("abcd", "lR<P>z<Esc>", "XY", "aXYz", 3),
        ("ab\ncd", "R<P><Esc>", "WXYZ", "WXYZ\ncd", 3),
        ("あいう", "R<P><Esc>", "XY", "XYう", 1),
    ] {
        let mut editor = editor(text);
        assert_eq!(keys_pasting(&mut editor, typed, pasted), [Taken::Editor]);
        assert_eq!(editor.text.as_str(), expected, "{text:?} {typed}");
        assert_eq!(editor.selection, cursor..cursor, "{text:?} {typed}");
    }
    let mut command_line = editor("abc");
    let taken = keys_pasting(&mut command_line, ":<P>", "s/b/\nx");
    assert_eq!(taken, [Taken::CommandLine]);
    assert_eq!(
        command_line.vim.command_line().map(|(_, typed)| typed),
        Some("s/b/")
    );
    for typed in ["lvl<P>", "d<P>", "2<P>"] {
        let mut editor = editor("abc");
        assert_eq!(
            keys_pasting(&mut editor, typed, "XY"),
            [Taken::Nobody],
            "{typed}"
        );
        assert_eq!(editor.text.as_str(), "abc", "{typed}");
    }
    let mut normal = editor("abc");
    assert_eq!(normal.paste("XY").uses, []);
}

/// 画面つきで貼ると、カーソルを見せる（画面の下まで貼ったら、最後に貼った行が見える）
#[test]
fn pasting_on_a_screen_reveals_the_cursor() {
    let (mut editor, mut screen) = hundred_lines();
    let pasted = editor.paste_on(&mut screen, &"x\n".repeat(30));
    assert_eq!(pasted.taken, Taken::Editor);
    assert_eq!(cursor_line(&editor), 30);
    assert!(cursor_shown(&editor, &screen));
}

// MARK: 保存の前後

/// GUI の保存と同じ順で、終わりに改行を足して保存したことにする（段を切る → 書く → 足す → 段を切る）。保存した版を返す
fn save_adding_final_newline(editor: &mut HeadlessEditor<StringText>) -> Revision {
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
    let state = |editor: &HeadlessEditor<StringText>| {
        (editor.text.as_str().to_owned(), editor.selection.clone())
    };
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
    assert_eq!(editor.text.as_str(), "ab");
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
        (editor.text.as_str(), editor.selection.clone()),
        ("xab\n", 3..3)
    );
    keys(&mut editor, "c<Esc>");
    assert_eq!(editor.text.as_str(), "xabcabcabc\n");
    keys(&mut editor, ".");
    assert_eq!(editor.text.as_str(), "xabcabcabcabcabcabc\n");
    keys(&mut editor, "uu");
    assert_eq!(editor.text.as_str(), "x");
}

/// 空にしてから入れ直したテキストに足した改行は、最後の行の終わりの印になる（`G` は足した改行の前の行へ。
/// Vim が行として数えていた終わりの空の行に付けたなら、その行へ）
#[test]
fn the_added_final_newline_ends_the_last_line() {
    for (typed, expected, last) in [("ggdGix<Esc>", "x\n", 0), ("ggdGix<CR><Esc>", "x\n\n", 2)] {
        let mut editor = editor("ab\n");
        keys(&mut editor, typed);
        save_adding_final_newline(&mut editor);
        assert_eq!(editor.text.as_str(), expected, "{typed}");
        keys(&mut editor, "G");
        assert_eq!(editor.selection, last..last, "{typed}");
    }
}

/// タブの幅を `tab_width` で数える（幅 8 なら、行頭のタブのあと 3 文字目で段が切れる）
#[test]
fn grapheme_wrap_counts_tabs_with_its_width() {
    let rows = |tab_width| {
        GraphemeWrap {
            columns: 10,
            tab_width,
        }
        .rows(0, "\tabc")
        .unwrap_or_default()
        .iter()
        .map(|row| row.start)
        .collect::<Vec<_>>()
    };
    assert_eq!(rows(4), [0]);
    assert_eq!(rows(8), [0, 3]);
    // 幅 0 は 1 として数える（落ちない）
    assert_eq!(rows(0), [0]);
}

proptest! {
    /// タブの幅を 4 にした折り返しは、テストの道具の `FixedWidth` と同じ段を返す
    #[test]
    fn grapheme_wrap_with_tab_width_four_matches_fixed_width(
        line in "[ab\tあ😀]{0,24}",
        columns in 1usize..12,
    ) {
        let wrap = GraphemeWrap { columns, tab_width: 4 };
        prop_assert_eq!(wrap.rows(0, &line), FixedWidth(columns).rows(0, &line));
    }
}
