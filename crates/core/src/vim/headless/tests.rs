//! 画面のないエディタの口: 当てなかった依頼の返し方・押したキーをだれが受けたか・折り返し

use proptest::prelude::*;

use super::{GraphemeWrap, HeadlessEditor, Taken};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::StringText;
use crate::vim::harness::FixedWidth;
use crate::vim::{CommandLineKind, ModeKind, Notice, Overwrite, ScreenRows, Settings, VimEffect};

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
    assert_eq!(press(&mut insert, Key::Delete).taken, Taken::Nobody);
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
