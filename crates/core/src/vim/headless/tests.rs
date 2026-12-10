//! 画面のないエディタの口: 当てなかった依頼の返し方・押したキーをだれが受けたか・折り返し

use proptest::prelude::*;

use super::{GraphemeWrap, HeadlessEditor, Taken};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::StringText;
use crate::text::history::SavedLines;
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
