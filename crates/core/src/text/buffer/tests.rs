//! 本文の型のテスト: 法則（元に戻す・やり直すでテキストと選択が戻る・選択の一覧の決まり・複数の選択への編集・
//! 変更の列）と、複数の選択で打つ・消す・貼る、IME の変換中の文字

use proptest::prelude::*;

use super::*;
use crate::text::{StringText, next_char, previous_char};

/// カーソルを `cursors` に置いた本文（主の選択は最初のカーソル）
fn buffer(text: &str, cursors: &[usize]) -> TextBuffer {
    let cursors = cursors.iter().map(|&at| Selection::cursor(at)).collect();
    TextBuffer::new(RopeText::new(text), &Selections::new(cursors, 0).unwrap())
}

fn whole(buffer: &TextBuffer) -> String {
    buffer.text().whole().into_owned()
}

fn heads(buffer: &TextBuffer) -> Vec<usize> {
    buffer
        .selections()
        .as_slice()
        .iter()
        .map(|selection| selection.head())
        .collect()
}

/// 選択ごとに打つ（貼る）: 選択を `text` に置き換える
fn type_text(buffer: &mut TextBuffer, text: &str) {
    buffer
        .edit_each(|_, selection| Edit::new(selection.range(), text))
        .unwrap();
}

/// 選択ごとの Backspace: 選択があれば消し、なければカーソルの前の 1 文字を消す
fn backspace(buffer: &mut TextBuffer) {
    buffer
        .edit_each(|text, selection| {
            let range = if selection.is_empty() {
                previous_char(text, selection.head())..selection.head()
            } else {
                selection.range()
            };
            Edit::new(range, "")
        })
        .unwrap();
}

/// 選択ごとの Delete: 選択があれば消し、なければカーソルの後ろの 1 文字を消す
fn delete_forward(buffer: &mut TextBuffer) {
    buffer
        .edit_each(|text, selection| {
            let range = if selection.is_empty() {
                selection.head()..next_char(text, selection.head())
            } else {
                selection.range()
            };
            Edit::new(range, "")
        })
        .unwrap();
}

#[test]
fn typing_at_each_cursor_moves_each_cursor_past_its_text() {
    let mut b = buffer("ab\ncd\n", &[0, 3]);
    type_text(&mut b, "X");
    assert_eq!(whole(&b), "Xab\nXcd\n");
    assert_eq!(heads(&b), [1, 5]);
    type_text(&mut b, "YZ");
    assert_eq!(whole(&b), "XYZab\nXYZcd\n");
    assert_eq!(heads(&b), [3, 9]);
}

#[test]
fn typing_multibyte_at_each_cursor_shifts_later_cursors() {
    let mut b = buffer("あ\nい\n", &[0, 4]);
    type_text(&mut b, "う");
    assert_eq!(whole(&b), "うあ\nうい\n");
    assert_eq!(heads(&b), [3, 10]);
}

/// 範囲のある選択は、打った文字に置き換わる（向きによらない）
#[test]
fn typing_replaces_each_selection() {
    let selections = Selections::new(vec![Selection::new(0, 2), Selection::new(5, 3)], 1).unwrap();
    let mut b = TextBuffer::new(RopeText::new("abcdef"), &selections);
    type_text(&mut b, "X");
    assert_eq!(whole(&b), "XcXf");
    assert_eq!(heads(&b), [1, 3]);
    assert_eq!(b.selections().primary(), Selection::cursor(3));
}

#[test]
fn backspace_at_each_cursor_erases_the_character_before_it() {
    let mut b = buffer("ab\ncd\n", &[1, 4]);
    backspace(&mut b);
    assert_eq!(whole(&b), "b\nd\n");
    assert_eq!(heads(&b), [0, 2]);
    // 行頭のカーソルは、前の行の改行を消して行をつなぐ
    backspace(&mut b);
    assert_eq!(whole(&b), "bd\n");
    assert_eq!(heads(&b), [0, 1]);
}

#[test]
fn deleting_forward_at_each_cursor_erases_the_character_after_it() {
    let mut b = buffer("abc\ndef", &[0, 4]);
    delete_forward(&mut b);
    assert_eq!(whole(&b), "bc\nef");
    assert_eq!(heads(&b), [0, 3]);
}

/// 消す範囲が重なったら、前の選択の分だけを消す。重なった選択は、消したあとの所へ動いて 1 つにまとまる
#[test]
fn erasures_that_overlap_keep_only_the_first() {
    let selections = Selections::new(vec![Selection::new(0, 2), Selection::cursor(2)], 1).unwrap();
    let mut b = TextBuffer::new(RopeText::new("abcd"), &selections);
    assert_eq!(b.selections().as_slice().len(), 2, "端が触れているだけ");
    backspace(&mut b);
    assert_eq!(whole(&b), "cd");
    assert_eq!(heads(&b), [0]);
}

#[test]
fn pasting_lines_at_each_cursor() {
    let mut b = buffer("a\nb\n", &[1, 3]);
    type_text(&mut b, "X\nY");
    assert_eq!(whole(&b), "aX\nY\nbX\nY\n");
    assert_eq!(heads(&b), [4, 9]);
}

/// 複数のカーソルで続けて打った文字は 1 段にまとまり、元に戻すとテキストと前のカーソルに、やり直すと後のカーソルに戻る
#[test]
fn undo_after_typing_at_each_cursor_restores_the_text_and_the_cursors() {
    let mut b = buffer("ab\ncd\n", &[0, 3]);
    type_text(&mut b, "X");
    type_text(&mut b, "Y");
    assert_eq!(b.history().undo_steps(), 1);
    assert!(b.undo(EmptyLastLine::Uncounted).is_some());
    assert_eq!(whole(&b), "ab\ncd\n");
    assert_eq!(heads(&b), [0, 3]);
    assert!(b.redo(EmptyLastLine::Uncounted).is_some());
    assert_eq!(whole(&b), "XYab\nXYcd\n");
    assert_eq!(heads(&b), [2, 7]);
    assert!(b.redo(EmptyLastLine::Uncounted).is_none());
}

/// 範囲がテキストの外・文字の途中の編集は、1 つもあてない
#[test]
fn an_edit_out_of_the_text_changes_nothing() {
    let mut b = buffer("aあ", &[0]);
    let edits = vec![Edit::new(0..1, "x"), Edit::new(2..3, "y")];
    assert_eq!(
        b.edit(edits, &Selections::cursor(0)),
        Err(PatchError::NotCharBoundary)
    );
    assert_eq!(
        b.edit(vec![Edit::new(3..9, "")], &Selections::cursor(0)),
        Err(PatchError::OutOfRange)
    );
    assert_eq!(whole(&b), "aあ");
    assert_eq!(b.history().undo_steps(), 0);
    assert!(matches!(b.take_changes(), TextChanges::Each(changes) if changes.is_empty()));
}

/// 選択は、テキストの中の文字の境界に丸めて置く
#[test]
fn selecting_clamps_into_the_text() {
    let mut b = buffer("aあ", &[0]);
    b.select(&Selections::single(Selection::new(2, 10)));
    assert_eq!(b.selections().primary(), Selection::new(1, 4));
    assert_eq!(whole(&b), "aあ");
}

/// 写しは、そのあとの編集で変わらない
#[test]
fn a_snapshot_keeps_the_text_of_its_time() {
    let mut b = buffer("abc", &[3]);
    let snapshot = b.snapshot();
    type_text(&mut b, "d");
    assert_eq!(snapshot.whole(), "abc");
    assert_eq!(whole(&b), "abcd");
}

/// 変更の一覧は、多すぎたら「全部変わった」になり、取り出すと空に戻る
#[test]
fn too_many_changes_become_all() {
    let mut b = buffer("", &[0]);
    for _ in 0..=MAX_LISTED_CHANGES {
        type_text(&mut b, "x");
    }
    assert!(matches!(b.take_changes(), TextChanges::All));
    assert!(matches!(b.take_changes(), TextChanges::Each(changes) if changes.is_empty()));
    type_text(&mut b, "y");
    assert!(matches!(b.take_changes(), TextChanges::Each(changes) if changes.len() == 1));
}

/// 1 文字ずつ、後ろから `count` 個の置き換え（`0..count` の文字を `to` に）
fn each_char_to(count: usize, to: &str) -> Vec<Edit> {
    (0..count)
        .rev()
        .map(|at| Edit::new(at..at + 1, to))
        .collect()
}

/// 1 回の編集の変更は、上限ちょうどまで並べ、その次の変更で「全部変わった」になる
#[test]
fn one_edit_lists_changes_up_to_the_limit() {
    let mut b = buffer(&"x".repeat(MAX_LISTED_CHANGES), &[0]);
    b.edit(
        each_char_to(MAX_LISTED_CHANGES, "y"),
        &Selections::cursor(0),
    )
    .unwrap();
    assert!(
        matches!(b.take_changes(), TextChanges::Each(changes) if changes.len() == MAX_LISTED_CHANGES)
    );
    b.edit(
        each_char_to(MAX_LISTED_CHANGES, "z"),
        &Selections::cursor(0),
    )
    .unwrap();
    type_text(&mut b, "w");
    assert!(matches!(b.take_changes(), TextChanges::All));
}

/// 1 回の編集で上限を超えたら「全部変わった」になり、取り出すまで続く。元に戻す 1 段でも同じ
#[test]
fn one_edit_beyond_the_limit_becomes_all() {
    let mut b = buffer(&"x".repeat(MAX_LISTED_CHANGES + 1), &[0]);
    b.edit(
        each_char_to(MAX_LISTED_CHANGES + 1, "y"),
        &Selections::cursor(0),
    )
    .unwrap();
    type_text(&mut b, "w");
    assert!(matches!(b.take_changes(), TextChanges::All));
    assert!(matches!(b.take_changes(), TextChanges::Each(changes) if changes.is_empty()));
    b.undo(EmptyLastLine::Uncounted);
    b.undo(EmptyLastLine::Uncounted);
    assert_eq!(whole(&b), "x".repeat(MAX_LISTED_CHANGES + 1));
    assert!(matches!(b.take_changes(), TextChanges::All));
}

/// 変換中の文字を入れ替えて確定した結果は、確定した文字列を 1 回で入れた結果と同じ。履歴は 1 回分だけ増える
#[test]
fn composing_then_committing_equals_committing_at_once() {
    for cursors in [&[1][..], &[1, 4]] {
        let mut composed = buffer("ab\ncd", cursors);
        composed.compose("k");
        composed.compose("か");
        assert_eq!(composed.history().undo_steps(), 0, "変換中は履歴に入れない");
        composed.commit("可");
        let mut committed = buffer("ab\ncd", cursors);
        committed.commit("可");
        assert_eq!(whole(&composed), whole(&committed));
        assert_eq!(composed.selections(), committed.selections());
        assert_eq!(composed.history().undo_steps(), 1);
        assert_eq!(committed.history().undo_steps(), 1);
        assert!(composed.composition().is_none());
        // 元に戻すと、変換を始める前に戻る
        composed.undo(EmptyLastLine::Uncounted);
        assert_eq!(whole(&composed), "ab\ncd");
        assert_eq!(
            composed.selections(),
            buffer("ab\ncd", cursors).selections()
        );
    }
}

/// 変換中の文字は、どの選択の所にも入れる。IME に見せるのは主の選択の範囲
#[test]
fn composing_puts_the_text_at_every_selection() {
    let mut b = buffer("ab\ncd", &[4, 1]);
    b.compose("xy");
    assert_eq!(whole(&b), "axyb\ncxyd");
    let composition = b.composition().unwrap();
    assert_eq!(composition.ranges(), [1..3, 6..8]);
    assert_eq!(composition.primary_range(), 6..8, "主の選択は 4 のカーソル");
    assert_eq!(composition.text(), "xy");
    assert_eq!(heads(&b), [3, 8]);
}

/// 変換を取り消すと、テキスト・選択・履歴が、変換の前と同じ（範囲のある選択の中身も戻る）
#[test]
fn cancelling_a_composition_restores_everything() {
    let selections = Selections::new(vec![Selection::new(0, 2), Selection::cursor(4)], 0).unwrap();
    let mut b = TextBuffer::new(RopeText::new("ab\ncd"), &selections);
    type_text(&mut b, "Z");
    b.select(&selections);
    let (text, revision, steps) = (whole(&b), b.revision(), b.history().undo_steps());
    let before = b.selections().clone();
    b.compose("か");
    b.compose("かn");
    b.cancel_composition();
    assert_eq!(whole(&b), text);
    assert_eq!(b.selections(), &before);
    assert_eq!(b.revision(), revision);
    assert_eq!(b.history().undo_steps(), steps);
    assert!(b.composition().is_none());
}

/// 変換中にほかの編集が来たら、今の変換中の文字で先に確定する
#[test]
fn an_edit_during_a_composition_commits_it_first() {
    let mut b = buffer("", &[0]);
    b.compose("か");
    type_text(&mut b, "x");
    assert_eq!(whole(&b), "かx");
    assert!(b.composition().is_none());
}

/// 1 つの選択の一覧の決まり: 空でなく、範囲の始まりの順に並び、重ならず、どの端もテキストの中の文字の境界にある
fn well_formed(buffer: &TextBuffer) -> Result<(), TestCaseError> {
    let text = buffer.text();
    let all = buffer.selections().as_slice();
    prop_assert!(!all.is_empty());
    prop_assert!(buffer.selections().primary_index() < all.len());
    for pair in all.windows(2) {
        prop_assert!(
            pair[0].start() < pair[1].start() && pair[0].end() <= pair[1].start(),
            "{:?}",
            all
        );
    }
    for selection in all {
        prop_assert!(
            text.is_char_boundary(selection.anchor()) && text.is_char_boundary(selection.head())
        );
    }
    if let Some(composition) = buffer.composition() {
        for range in composition.ranges() {
            prop_assert!(range.end <= text.len());
        }
    }
    Ok(())
}

/// 本文に入れる操作
#[derive(Debug, Clone)]
enum Op {
    Type(String),
    Backspace,
    DeleteForward,
    /// 当てる時点のテキストの、2 つの位置の間を置き換える
    Replace(usize, usize, String),
    Select(Vec<(usize, usize)>, usize),
    Undo,
    Redo,
    Seal,
    Compose(String),
    Commit(String),
    Cancel,
}

fn some_text() -> impl Strategy<Value = String> {
    "[ab\nあ😀]{0,3}"
}

fn editing_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        some_text().prop_map(Op::Type),
        Just(Op::Backspace),
        Just(Op::DeleteForward),
        (0usize..30, 0usize..30, some_text()).prop_map(|(a, b, text)| Op::Replace(a, b, text)),
        (
            prop::collection::vec((0usize..30, 0usize..30), 1..4),
            0usize..4
        )
            .prop_map(|(ends, primary)| Op::Select(ends, primary)),
    ]
}

fn any_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => editing_op(),
        1 => Just(Op::Undo),
        1 => Just(Op::Redo),
        1 => Just(Op::Seal),
        1 => some_text().prop_map(Op::Compose),
        1 => some_text().prop_map(Op::Commit),
        1 => Just(Op::Cancel),
    ]
}

/// `op` を当てる
fn run(buffer: &mut TextBuffer, op: &Op) {
    match op {
        Op::Type(text) => type_text(buffer, text),
        Op::Backspace => backspace(buffer),
        Op::DeleteForward => delete_forward(buffer),
        Op::Replace(a, b, text) => {
            let start = crate::text::floor_char_boundary(buffer.text(), *a.min(b));
            let end = crate::text::floor_char_boundary(buffer.text(), *a.max(b));
            let selections = Selections::cursor(start + text.len());
            buffer
                .edit(vec![Edit::new(start..end, text.as_str())], &selections)
                .unwrap();
        }
        Op::Select(ends, primary) => {
            let all = ends
                .iter()
                .map(|&(anchor, head)| Selection::new(anchor, head))
                .collect();
            buffer.select(&Selections::new(all, *primary).unwrap());
        }
        Op::Undo => {
            buffer.undo(EmptyLastLine::Uncounted);
        }
        Op::Redo => {
            buffer.redo(EmptyLastLine::Uncounted);
        }
        Op::Seal => buffer.seal(),
        Op::Compose(text) => buffer.compose(text),
        Op::Commit(text) => buffer.commit(text),
        Op::Cancel => buffer.cancel_composition(),
    }
}

/// テキストと選択の一覧
type State = (String, Selections);

fn state(buffer: &TextBuffer) -> State {
    (whole(buffer), buffer.selections().clone())
}

/// (行, 行の中の位置)
fn line_column(text: &str, at: usize) -> LineColumn {
    let line_start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    LineColumn {
        line: text[..at].matches('\n').count(),
        column: at - line_start,
    }
}

proptest! {
    /// 編集を当てて元に戻すと、テキストと選択が編集の前と同じになり、やり直すと編集の後と同じになる（どの編集も
    /// 1 段にするため、編集の前に区切る。編集の間に選択を置き直しても、元に戻すと編集の前の選択に戻る）
    #[test]
    fn undo_and_redo_restore_the_text_and_the_selections(
        text in "[ab\nあ]{0,10}",
        ops in prop::collection::vec(prop_oneof![4 => editing_op(), 1 => Just(Op::Undo), 1 => Just(Op::Redo)], 1..24),
    ) {
        let mut b = buffer(&text, &[0]);
        // 元に戻せる段と、やり直せる段の、前と後
        let mut done: Vec<(State, State)> = Vec::new();
        let mut undone: Vec<(State, State)> = Vec::new();
        for op in &ops {
            match op {
                Op::Undo => {
                    let landed = b.undo(EmptyLastLine::Uncounted);
                    prop_assert_eq!(landed.is_some(), !done.is_empty());
                    if let Some(step) = done.pop() {
                        prop_assert_eq!(&state(&b), &step.0);
                        undone.push(step);
                    }
                }
                Op::Redo => {
                    let landed = b.redo(EmptyLastLine::Uncounted);
                    prop_assert_eq!(landed.is_some(), !undone.is_empty());
                    if let Some(step) = undone.pop() {
                        prop_assert_eq!(&state(&b), &step.1);
                        done.push(step);
                    }
                }
                _ => {
                    b.seal();
                    let (before, revision) = (state(&b), b.revision());
                    run(&mut b, op);
                    if b.revision() != revision {
                        done.push((before, state(&b)));
                        undone.clear();
                    }
                }
            }
            well_formed(&b)?;
        }
        prop_assert_eq!(b.history().undo_steps(), done.len());
        prop_assert_eq!(b.history().redo_steps(), undone.len());
    }

    /// どんな操作のあとも、選択の一覧は空でなく、並んでいて、重ならず、テキストの中の文字の境界にある
    #[test]
    fn selections_stay_well_formed_after_any_operation(
        text in "[ab\nあ]{0,10}",
        ops in prop::collection::vec(any_op(), 1..24),
    ) {
        let mut b = buffer(&text, &[0]);
        for op in &ops {
            run(&mut b, op);
            well_formed(&b)?;
        }
    }

    /// どの操作でも、テキストが変わったら世代が増える。変換中でなければ、選択を置き直す・区切るだけでは増えない
    /// （変換中なら先に確定するので、テキストが変わる）。世代が変わらなければ、テキストも変わっていない
    #[test]
    fn the_generation_grows_whenever_the_text_changes(
        text in "[ab\nあ]{0,10}",
        ops in prop::collection::vec(any_op(), 1..24),
    ) {
        let mut b = buffer(&text, &[0]);
        for op in &ops {
            let (before, generation) = (whole(&b), b.generation());
            let composing = b.composition().is_some();
            run(&mut b, op);
            if whole(&b) != before {
                prop_assert!(b.generation() > generation, "{:?}", op);
            }
            if matches!(op, Op::Select(..) | Op::Seal) && !composing {
                prop_assert_eq!(b.generation(), generation, "{:?}", op);
            }
            if b.generation() == generation {
                prop_assert_eq!(&whole(&b), &before);
            }
        }
    }

    /// 複数の選択に同じ編集を当てた結果は、後ろの選択から 1 つずつ当てた結果と同じ。カーソルは、どれも入れた文字列の後ろ
    #[test]
    fn editing_each_selection_equals_editing_from_the_back_one_by_one(
        text in "[ab\nあ]{0,12}",
        ends in prop::collection::vec((0usize..20, 0usize..20), 1..5),
        typed in some_text(),
    ) {
        let all = ends.iter().map(|&(anchor, head)| Selection::new(anchor, head)).collect();
        let selections = Selections::new(all, 0).unwrap();
        let mut together = TextBuffer::new(RopeText::new(&text), &selections);
        let selections = together.selections().clone();
        type_text(&mut together, &typed);
        let mut one_by_one = TextBuffer::new(RopeText::new(&text), &selections);
        for selection in selections.as_slice().iter().rev() {
            one_by_one
                .edit(vec![Edit::new(selection.range(), typed.as_str())], &Selections::cursor(0))
                .unwrap();
        }
        prop_assert_eq!(whole(&together), whole(&one_by_one));
        let mut shift = 0isize;
        let mut expected = Vec::new();
        for selection in selections.as_slice() {
            let start = selection.start().saturating_add_signed(shift);
            expected.push(start + typed.len());
            shift += signed(typed.len()) - signed(selection.range().len());
        }
        expected.dedup();
        prop_assert_eq!(heads(&together), expected);
    }

    /// 変更の列を、別のテキスト（始めのテキストの写し）に順に当てると、同じテキストになる。変更の行と行の中の位置は、
    /// 当てる前と後のテキストのもの
    #[test]
    fn replaying_the_changes_on_another_text_gives_the_same_text(
        text in "[ab\nあ]{0,10}",
        ops in prop::collection::vec(any_op(), 1..24),
    ) {
        let mut b = buffer(&text, &[0]);
        let mut copy = text.clone();
        for op in &ops {
            run(&mut b, op);
            let TextChanges::Each(changes) = b.take_changes() else {
                return Err(TestCaseError::fail("数が少ないので並べる"));
            };
            for change in changes {
                prop_assert_eq!(change.start_position(), line_column(&copy, change.start()));
                prop_assert_eq!(change.old_end_position(), line_column(&copy, change.old_end()));
                let inserted = change.text().slice(change.start()..change.new_end());
                copy.replace_range(change.start()..change.old_end(), &inserted);
                prop_assert_eq!(change.new_end_position(), line_column(&copy, change.new_end()));
                prop_assert!(change.text().whole() == copy.as_str());
            }
            prop_assert_eq!(&copy, &whole(&b));
        }
    }
}

/// 変換中の文字を入れ替えると、版は変わらず、世代は増える。取り消してテキストが変換の前に戻っても、世代は戻らない
/// （その間に計算した結果は、変換中のテキストのもの）
#[test]
fn composing_changes_the_generation_but_not_the_revision() {
    let mut b = buffer("ab", &[1]);
    let (revision, generation) = (b.revision(), b.generation());
    b.compose("あ");
    assert_eq!(b.revision(), revision);
    assert!(b.generation() > generation);
    let composing = b.generation();
    b.compose("亜");
    assert!(b.generation() > composing);
    let replaced = b.generation();
    b.cancel_composition();
    assert_eq!(whole(&b), "ab");
    assert_eq!(b.revision(), revision);
    assert!(b.generation() > replaced);
}

/// 選択を置き直す・区切るだけでは、世代は変わらない
#[test]
fn selecting_keeps_the_generation() {
    let mut b = buffer("abc", &[0]);
    let generation = b.generation();
    b.select(&Selections::cursor(2));
    b.seal();
    assert_eq!(b.generation(), generation);
}

/// 確定・元に戻す・やり直すは、どれも世代を進める
#[test]
fn committing_undoing_and_redoing_advance_the_generation() {
    let mut b = buffer("ab", &[1]);
    b.compose("あ");
    let composing = b.generation();
    b.commit("亜");
    assert_eq!(whole(&b), "a亜b");
    let committed = b.generation();
    assert!(committed > composing);
    b.undo(EmptyLastLine::Uncounted);
    assert_eq!(whole(&b), "ab");
    let undone = b.generation();
    assert!(undone > committed);
    b.redo(EmptyLastLine::Uncounted);
    assert!(b.generation() > undone);
}

/// 同じ編集を、Rope の本文と `StringText` に当てると同じテキストになる（Rope に当てる編集の確かめ）
#[test]
fn edits_on_the_rope_match_a_string() {
    let mut b = buffer("one\ntwo\nthree", &[0]);
    let mut expected = StringText::new("one\ntwo\nthree");
    for (range, text) in [(4..7, "2\n2"), (0..0, "zero\n"), (9..12, ""), (2..9, "あ")] {
        b.edit(vec![Edit::new(range.clone(), text)], &Selections::cursor(0))
            .unwrap();
        crate::text::EditableText::replace(&mut expected, range, text);
        assert_eq!(whole(&b), expected.as_str());
    }
}
