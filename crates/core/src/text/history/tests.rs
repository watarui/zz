//! 履歴の例のテスト（段の区切り・打鍵の自動結合・版・上限）と、性質テスト（ランダムな編集・区切り・元に戻す・
//! やり直すを繰り返しても、戻した文字列が前の文字列と同じ）。

use std::collections::HashMap;

use proptest::prelude::*;

use super::*;
use crate::text::{StringText, next_char, previous_char};

/// テキストと、それに起きた編集を記録する履歴
struct Typist {
    text: String,
    history: EditHistory,
}

impl Typist {
    fn new(text: &str) -> Self {
        Self::with_limit(text, MAX_HISTORY_BYTES)
    }

    fn with_limit(text: &str, limit: usize) -> Self {
        Self {
            text: text.to_string(),
            history: EditHistory::with_limit(limit),
        }
    }

    /// `range` を `new` に置き換えるパッチ（今のテキストに対して作り、当てる）
    fn patch(&mut self, range: Range<usize>, new: &str) -> TextPatch {
        let patch = TextPatch::new(&StringText::new(self.text.as_str()), range, new).unwrap();
        patch.apply(&mut self.text).unwrap();
        patch
    }

    /// 1 か所の編集
    fn replace(&mut self, range: Range<usize>, new: &str) {
        let patch = self.patch(range, new);
        self.history.record(patch);
    }

    /// `at` から 1 文字ずつ打つ
    fn type_at(&mut self, mut at: usize, typed: &str) {
        for ch in typed.chars() {
            self.replace(at..at, &ch.to_string());
            at += ch.len_utf8();
        }
    }

    /// `at` の前の文字を `count` 回 Backspace で消す
    fn backspace(&mut self, mut at: usize, count: usize) {
        for _ in 0..count {
            let start = previous_char(&StringText::new(self.text.as_str()), at);
            self.replace(start..at, "");
            at = start;
        }
    }

    /// `at` の後ろの文字を `count` 回 Delete で消す
    fn delete(&mut self, at: usize, count: usize) {
        for _ in 0..count {
            let end = next_char(&StringText::new(self.text.as_str()), at);
            self.replace(at..end, "");
        }
    }

    /// 1 回の編集で、どのカーソル（`sites` は後ろから）にも `typed` を入れる。打った後のカーソル（後ろから）を返す
    fn type_at_cursors(&mut self, sites: &[usize], typed: &str) -> Vec<usize> {
        let patches = sites
            .iter()
            .map(|&site| self.patch(site..site, typed))
            .collect();
        self.history.record_edit(patches);
        // 前のカーソルで入れた分だけ後ろへずれる
        let count = sites.len();
        sites
            .iter()
            .enumerate()
            .map(|(index, site)| site + typed.len() * (count - index))
            .collect()
    }

    /// 1 回の編集で、どのカーソル（`sites` は後ろから）でも前（`forward` なら後ろ）の 1 文字を消す。
    /// 消した後のカーソル（後ろから。重なったものは 1 つにする）を返す
    fn erase_at_cursors(&mut self, sites: &[usize], forward: bool) -> Vec<usize> {
        let mut patches = Vec::new();
        let mut ranges = Vec::new();
        for &site in sites {
            let buffer = StringText::new(self.text.as_str());
            let range = if forward {
                site..next_char(&buffer, site)
            } else {
                previous_char(&buffer, site)..site
            };
            ranges.push(range.clone());
            if !range.is_empty() {
                patches.push(self.patch(range, ""));
            }
        }
        self.history.record_edit(patches);
        // どのカーソルも、それより前のカーソルで消した分だけ前へずれる
        let mut moved = vec![0; ranges.len()];
        let mut removed_before = 0;
        for (index, range) in ranges.iter().enumerate().rev() {
            moved[index] = range.start - removed_before;
            removed_before += range.len();
        }
        moved.dedup();
        moved
    }

    fn undo(&mut self) -> bool {
        let Some(replay) = self.history.undo() else {
            return false;
        };
        replay.apply(&mut self.text).unwrap();
        true
    }

    fn redo(&mut self) -> bool {
        let Some(replay) = self.history.redo() else {
            return false;
        };
        replay.apply(&mut self.text).unwrap();
        true
    }

    /// 1 段ずつ戻したときのテキストの並び（今は変えない）
    fn undo_steps(&self) -> Vec<String> {
        let mut copy = Self {
            text: self.text.clone(),
            history: self.history.clone(),
        };
        let mut steps = Vec::new();
        while copy.undo() {
            steps.push(copy.text.clone());
        }
        steps
    }
}

// MARK: 打鍵の自動結合

#[test]
fn typing_one_character_at_a_time_is_one_step() {
    let mut t = Typist::new("x\n");
    t.type_at(1, "abcあ😀");
    assert_eq!(t.text, "xabcあ😀\n");
    assert_eq!(t.undo_steps(), ["x\n"]);
    // つないだ打鍵は 1 つのパッチにまとめる
    let replay = t.history.clone().undo().unwrap();
    assert_eq!(replay.patches().len(), 1);
}

/// 空白の後に空白でない文字を打ったら、語の始まりとして切る（空白は前の語に付ける）
#[test]
fn a_word_after_a_space_starts_a_new_step() {
    let mut t = Typist::new("");
    t.type_at(0, "ab  cd e");
    assert_eq!(t.undo_steps(), ["ab  cd ", "ab  ", ""]);
}

/// 改行・まとめて入った文字（貼り付け・日本語入力の確定）・離れた位置は切る
#[test]
fn newlines_pastes_and_distant_typing_start_new_steps() {
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.replace(2..2, "\n");
    t.type_at(3, "cd");
    assert_eq!(t.undo_steps(), ["ab\n", "ab", ""]);

    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.replace(2..2, "ねこ");
    t.type_at(8, "c");
    assert_eq!(t.undo_steps(), ["abねこ", "ab", ""]);

    let mut t = Typist::new("0123456789");
    t.type_at(2, "a");
    t.type_at(8, "b");
    t.type_at(3, "c");
    assert_eq!(
        t.undo_steps(),
        ["01a23456b789", "01a23456789", "0123456789"]
    );
}

/// Backspace は Backspace と、Delete は Delete とつなぐ。打鍵とは分ける。向きを変えたら切る
#[test]
fn backspace_and_delete_runs_join_but_not_with_typing_or_each_other() {
    let mut t = Typist::new("abcdef");
    t.backspace(4, 2);
    assert_eq!(t.text, "abef");
    t.delete(2, 2);
    assert_eq!(t.text, "ab");
    t.type_at(2, "x");
    assert_eq!(t.undo_steps(), ["ab", "abef", "abcdef"]);

    let mut t = Typist::new("abc");
    t.type_at(3, "de");
    t.backspace(5, 1);
    t.backspace(4, 1);
    assert_eq!(t.text, "abc");
    assert_eq!(t.undo_steps(), ["abcde", "abc"]);
}

/// 複数のカーソルで続けて打つのも、1 つのカーソルと同じくつなぐ（カーソルの数が変われば切る）
#[test]
fn typing_with_several_cursors_joins_like_one_cursor() {
    let mut t = Typist::new("a\nb\nc\n");
    t.type_at_cursors(&[5, 3, 1], "x");
    assert_eq!(t.text, "ax\nbx\ncx\n");
    t.type_at_cursors(&[8, 5, 2], "y");
    assert_eq!(t.text, "axy\nbxy\ncxy\n");
    assert_eq!(t.undo_steps(), ["a\nb\nc\n"]);
    t.type_at_cursors(&[3], "z");
    assert_eq!(t.undo_steps(), ["axy\nbxy\ncxy\n", "a\nb\nc\n"]);
}

/// 何も変えない編集は段にしないが、打鍵のつながりは切る
#[test]
fn edits_that_change_nothing_are_not_recorded_but_cut_typing() {
    let mut t = Typist::new("ab");
    t.type_at(2, "c");
    t.replace(0..1, "a");
    t.type_at(3, "d");
    assert_eq!(t.undo_steps(), ["abc", "ab"]);
}

/// 区切った所（カーソルを動かしたなど）では、隣でも切る
#[test]
fn seal_cuts_typing_even_next_to_it() {
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.history.seal();
    t.type_at(2, "cd");
    assert_eq!(t.undo_steps(), ["ab", ""]);
}

// MARK: 明示の区切り

/// Insert 1 回分（区切りの中の、改行・Backspace・離れた所を含む編集）は、1 回で戻る
#[test]
fn an_insert_session_between_begin_and_commit_is_one_undo() {
    let mut t = Typist::new("one\ntwo\n");
    t.type_at(0, "x");
    t.history.begin_group();
    t.replace(5..5, "\n");
    t.type_at(6, "abc d");
    t.backspace(11, 2);
    t.replace(0..1, "");
    t.history.end_group();
    assert_eq!(t.text, "one\n\nabctwo\n");
    assert_eq!(t.undo_steps(), ["xone\ntwo\n", "one\ntwo\n"]);
}

/// 区切りは入れ子にでき、いちばん外が閉じたところで 1 段になる
#[test]
fn nested_groups_close_at_the_outermost_commit() {
    let mut t = Typist::new("");
    t.history.begin_group();
    t.type_at(0, "a");
    t.history.begin_group();
    t.type_at(1, "b");
    t.history.end_group();
    assert!(t.history.is_open());
    t.replace(2..2, "\n");
    t.history.end_group();
    assert!(!t.history.is_open());
    t.history.end_group();
    t.type_at(3, "c");
    assert_eq!(t.undo_steps(), ["ab\n", ""]);
}

/// 区切りの段は、前後の打鍵とつながない
#[test]
fn a_group_joins_neither_the_typing_before_nor_after_it() {
    let mut t = Typist::new("");
    t.type_at(0, "a");
    t.history.begin_group();
    t.type_at(1, "b");
    t.history.end_group();
    t.type_at(2, "c");
    assert_eq!(t.undo_steps(), ["ab", "a", ""]);
}

/// 区切りの中で切ると、区切りは開いたまま、そのあとの編集が新しい段になる（Insert モードでカーソルを動かした）。
/// 何も編集していない所で切っても、空の段はできない。区切りの外では `seal` と同じ
#[test]
fn cut_starts_a_new_step_inside_an_open_group() {
    let mut t = Typist::new("");
    t.history.begin_group();
    t.type_at(0, "ab");
    t.history.cut();
    assert!(t.history.is_open());
    t.type_at(1, "c");
    t.history.cut();
    t.history.cut();
    t.type_at(3, "d");
    t.history.end_group();
    assert_eq!(t.undo_steps(), ["acb", "ab", ""]);
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.history.cut();
    t.type_at(2, "cd");
    assert_eq!(t.undo_steps(), ["ab", ""]);
}

/// 何も起きなかった区切りは、段にも版にもならない
#[test]
fn an_empty_group_makes_no_step() {
    let mut t = Typist::new("a");
    let revision = t.history.revision();
    t.history.begin_group();
    t.history.end_group();
    assert!(!t.history.can_undo());
    assert_eq!(t.history.revision(), revision);
}

/// 区切りの中で元に戻すと、区切りの中でそれまでにした変更を戻し、区切りは開いたまま。そのあとの編集は新しい 1 段
/// （Neovim の `:norm xux`: `bcd` が `cd` になり、`u` で `bcd`、もう 1 回で `abcd`）
#[test]
fn undo_in_an_open_group_keeps_it_open_and_starts_a_new_step() {
    let mut t = Typist::new("abcd");
    t.replace(0..1, "");
    t.history.begin_group();
    t.replace(0..1, "");
    assert!(t.undo());
    assert_eq!(t.text, "bcd");
    assert!(t.history.is_open());
    t.replace(0..1, "");
    t.history.end_group();
    assert!(!t.history.is_open());
    assert_eq!(t.text, "cd");
    assert_eq!(t.undo_steps(), ["bcd", "abcd"]);
}

/// 区切りの中でまだ何もしていなければ、元に戻すのは前の段（Neovim の `:norm xu` は前の `x` を戻さず、
/// 区切りの中の `x` だけを戻す。`:norm u` は前の段を戻す）。やり直すも区切りを開いたまま
#[test]
fn undo_at_the_start_of_an_open_group_undoes_the_step_before() {
    let mut t = Typist::new("abc");
    t.replace(0..1, "");
    t.history.begin_group();
    assert!(t.undo());
    assert_eq!(t.text, "abc");
    assert!(t.history.is_open());
    assert!(t.redo());
    assert_eq!(t.text, "bc");
    assert!(t.history.is_open());
    t.type_at(0, "x");
    t.history.end_group();
    assert_eq!(t.undo_steps(), ["bc", "abc"]);
}

/// 区切りの中の `u` のあとに何もしなければ、閉じても段は増えない（`:norm xu` は何も変えない）
#[test]
fn a_group_whose_change_was_undone_leaves_no_step() {
    let mut t = Typist::new("abc");
    t.replace(0..1, "");
    t.history.begin_group();
    t.replace(0..1, "");
    assert!(t.undo());
    t.history.end_group();
    assert_eq!(t.text, "bc");
    assert_eq!(t.undo_steps(), ["abc"]);
}

// MARK: やり直す・版

/// 新しい編集をしたら、やり直せる段は捨てる
#[test]
fn a_new_edit_drops_the_steps_to_redo() {
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.replace(2..2, "\n");
    assert!(t.undo());
    assert!(t.history.can_redo());
    t.replace(0..0, "c");
    assert!(!t.history.can_redo());
    assert!(!t.redo());
    assert_eq!(t.undo_steps(), ["ab", ""]);
}

/// 元に戻してやり直すと、同じテキスト・同じ版に戻る
#[test]
fn undo_then_redo_comes_back_to_the_same_text_and_revision() {
    let mut t = Typist::new("abc");
    t.replace(1..2, "XY");
    let (text, revision) = (t.text.clone(), t.history.revision());
    assert!(t.undo());
    assert_eq!(t.text, "abc");
    assert!(t.redo());
    assert_eq!(
        (t.text.as_str(), t.history.revision()),
        (text.as_str(), revision)
    );
}

/// 保存した時の版に戻れば「変更なし」と分かる。保存したあとの打鍵が同じ段につながると、その版には戻れない
#[test]
fn the_saved_revision_is_reached_again_by_undo_and_redo() {
    let mut t = Typist::new("");
    t.replace(0..0, "ab\n");
    let saved = t.history.revision();
    t.replace(3..3, "cd\n");
    assert_ne!(t.history.revision(), saved);
    t.undo();
    assert_eq!(t.history.revision(), saved);
    t.redo();
    t.undo();
    assert_eq!(t.history.revision(), saved);
    t.undo();
    assert_ne!(t.history.revision(), saved);

    let mut t = Typist::new("");
    t.type_at(0, "a");
    let saved = t.history.revision();
    t.type_at(1, "b");
    t.undo();
    assert_ne!(t.history.revision(), saved, "つないだ段の途中の版");
    t.redo();
    assert_ne!(t.history.revision(), saved);
}

/// 履歴を捨てると戻れなくなり、今のテキストに新しい版を振る
#[test]
fn clear_forgets_the_steps_and_issues_a_new_revision() {
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    let revision = t.history.revision();
    t.history.clear();
    assert!(!t.history.can_undo());
    assert_ne!(t.history.revision(), revision);
    assert_eq!(t.history.bytes(), 0);
}

// MARK: 上限

/// 上限を超えたら古い段から捨てる。捨てた段より前の版（保存した時の版）には戻れない
#[test]
fn going_over_the_limit_drops_the_oldest_steps() {
    let mut t = Typist::with_limit("", 8);
    let initial = t.history.revision();
    t.replace(0..0, "aa\n");
    t.replace(3..3, "bb\n");
    assert_eq!(t.history.bytes(), 6);
    t.replace(6..6, "cc\n");
    assert_eq!(t.history.bytes(), 6);
    assert_eq!(t.undo_steps(), ["aa\nbb\n", "aa\n"]);
    while t.undo() {}
    assert_eq!(t.text, "aa\n");
    assert_ne!(t.history.revision(), initial);
}

/// いちばん新しい段は、それだけで上限を超えても残す
#[test]
fn the_newest_step_is_kept_even_when_it_alone_is_over_the_limit() {
    let mut t = Typist::with_limit("", 4);
    t.replace(0..0, "a\n");
    t.replace(2..2, "long text\n");
    assert_eq!(t.undo_steps(), ["a\n"]);
}

// MARK: パッチ

#[test]
fn patches_check_ranges_and_character_boundaries() {
    let text = StringText::new("aあb");
    assert_eq!(
        TextPatch::new(&text, 0..9, "x"),
        Err(PatchError::OutOfRange)
    );
    let backwards = Range { start: 3, end: 1 };
    assert_eq!(
        TextPatch::new(&text, backwards, "x"),
        Err(PatchError::OutOfRange)
    );
    assert_eq!(
        TextPatch::new(&text, 2..4, "x"),
        Err(PatchError::NotCharBoundary)
    );
    let patch = TextPatch::new(&text, 1..4, "い").unwrap();
    assert_eq!(
        (patch.offset(), patch.old_text(), patch.new_text()),
        (1, "あ", "い")
    );
    assert_eq!((patch.old_range(), patch.new_range()), (1..4, 1..4));

    let mut applied = "aあb".to_string();
    patch.apply(&mut applied).unwrap();
    assert_eq!(applied, "aいb");
    // 当てる先が違えば当てない
    assert_eq!(patch.apply(&mut applied), Err(PatchError::Mismatch));
    assert_eq!(
        patch.apply(&mut "a".to_string()),
        Err(PatchError::OutOfRange)
    );
    assert_eq!(
        patch.apply(&mut "😀".to_string()),
        Err(PatchError::NotCharBoundary)
    );
    patch.inverse().apply(&mut applied).unwrap();
    assert_eq!(applied, "aあb");
}

/// 元に戻したあとで最初に変わる所（カーソルを置く所）は、パッチの先頭の同じ所を除いた位置
#[test]
fn first_change_skips_what_the_patch_keeps() {
    let mut t = Typist::new("one two\n");
    t.replace(4..7, "TWO");
    let replay = t.history.clone().undo().unwrap();
    assert_eq!(replay.first_change(), Some(4));

    let mut t = Typist::new("abc\n");
    t.history.begin_group();
    t.replace(1..3, "bX");
    t.replace(0..0, "");
    t.replace(3..3, "!");
    t.history.end_group();
    let replay = t.history.clone().undo().unwrap();
    assert_eq!(replay.first_change(), Some(2));
}

/// 当てる前の位置は、範囲より前（頭も）はそのまま、後ろ（終わりも）は伸び縮みの分だけずれ、範囲の中は頭へ寄る
#[test]
fn offsets_are_mapped_through_the_patch() {
    // `preset = "One"` の `One` を `Tokyo Night` に（8 字長くなる）
    let text = "a\npreset = \"One\"\nb\n";
    let patch = TextPatch::new(&StringText::new(text), 12..15, "Tokyo Night").unwrap();
    let mapped: Vec<usize> = [0, 12, 13, 15, 18].map(|at| patch.map_offset(at)).to_vec();
    assert_eq!(mapped, [0, 12, 12, 23, 26]);
    // 何も消さずに足すとき、足す位置はそのまま（足したものの前）
    let insert = TextPatch::new(&StringText::new(text), 2..2, "x\n").unwrap();
    assert_eq!(insert.map_offset(2), 2);
    assert_eq!(insert.map_offset(3), 5);
}

// MARK: 性質テスト

/// ランダムな操作（位置は今のテキストの文字の境界の番号。数が足りなければ巡る）
#[derive(Debug, Clone)]
enum Op {
    /// 範囲を置き換える
    Replace {
        at: usize,
        len: usize,
        text: String,
    },
    /// カーソルで 1 文字打つ
    Type(char),
    /// カーソルの前を消す
    Backspace,
    /// カーソルの後ろを消す
    Delete,
    /// 複数のカーソルを置く（打鍵のつながりを切る）
    PlaceCursors(Vec<usize>),
    /// 複数のカーソルで同じ 1 文字を打つ
    TypeAtCursors(char),
    /// 複数のカーソルで前（`true` なら後ろ）の 1 文字を消す
    EraseAtCursors(bool),
    /// カーソルを動かす（打鍵のつながりを切る）
    Move(usize),
    Begin,
    Commit,
    Undo,
    Redo,
}

fn some_char() -> impl Strategy<Value = char> {
    prop_oneof![
        Just('a'),
        Just('b'),
        Just(' '),
        Just('\n'),
        Just('あ'),
        Just('😀'),
    ]
}

fn some_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        1 => (0usize..40, 0usize..4, "[ab \nあ😀]{0,3}")
            .prop_map(|(at, len, text)| Op::Replace { at, len, text }),
        4 => some_char().prop_map(Op::Type),
        2 => Just(Op::Backspace),
        1 => Just(Op::Delete),
        1 => prop::collection::vec(0usize..40, 1..4).prop_map(Op::PlaceCursors),
        3 => some_char().prop_map(Op::TypeAtCursors),
        1 => any::<bool>().prop_map(Op::EraseAtCursors),
        1 => (0usize..40).prop_map(Op::Move),
        1 => Just(Op::Begin),
        1 => Just(Op::Commit),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

/// 文字の境界（先頭と末尾を含む）
fn boundaries(text: &str) -> Vec<usize> {
    (0..=text.len())
        .filter(|&at| text.is_char_boundary(at))
        .collect()
}

/// 性質テストの相手: テキスト・カーソル・履歴と、見た版ごとのテキスト
struct Model {
    typist: Typist,
    cursor: usize,
    /// 複数のカーソル（後ろから。ほかの操作をしたら捨てる）
    cursors: Vec<usize>,
    /// 見た版ごとのテキスト（同じ版なら同じテキストか）
    seen: HashMap<Revision, String>,
}

impl Model {
    fn boundary(&self, index: usize) -> usize {
        let boundaries = boundaries(&self.typist.text);
        boundaries[index % boundaries.len()]
    }

    fn run(&mut self, op: Op) -> Result<(), TestCaseError> {
        // 複数のカーソルは、それを使う操作の間だけ持つ（ほかの操作でテキストが変わると位置が古くなる）
        let keeps_cursors = matches!(
            op,
            Op::PlaceCursors(_) | Op::TypeAtCursors(_) | Op::EraseAtCursors(_)
        );
        if !keeps_cursors {
            self.cursors.clear();
        }
        match op {
            Op::Replace { at, len, text } => {
                let start = self.boundary(at);
                let end = self.boundary(at + len).max(start);
                self.typist.replace(start..end, &text);
                self.cursor = start + text.len();
            }
            Op::Type(ch) => {
                self.typist.type_at(self.cursor, &ch.to_string());
                self.cursor += ch.len_utf8();
            }
            Op::Backspace => {
                if self.cursor > 0 {
                    let text = StringText::new(self.typist.text.as_str());
                    let start = previous_char(&text, self.cursor);
                    self.typist.backspace(self.cursor, 1);
                    self.cursor = start;
                }
            }
            Op::Delete => {
                if self.cursor < self.typist.text.len() {
                    self.typist.delete(self.cursor, 1);
                }
            }
            Op::PlaceCursors(sites) => {
                let mut sites: Vec<usize> = sites.iter().map(|&at| self.boundary(at)).collect();
                sites.sort_unstable_by(|a, b| b.cmp(a));
                sites.dedup();
                self.cursors = sites;
                self.typist.history.seal();
            }
            Op::TypeAtCursors(ch) => {
                let sites = std::mem::take(&mut self.cursors);
                self.cursors = self.typist.type_at_cursors(&sites, &ch.to_string());
            }
            Op::EraseAtCursors(forward) => {
                let sites = std::mem::take(&mut self.cursors);
                self.cursors = self.typist.erase_at_cursors(&sites, forward);
            }
            Op::Move(at) => {
                self.cursor = self.boundary(at);
                self.typist.history.seal();
            }
            Op::Begin => self.typist.history.begin_group(),
            Op::Commit => self.typist.history.end_group(),
            Op::Undo => self.undo()?,
            Op::Redo => {
                if let Some(replay) = self.typist.history.redo() {
                    replay
                        .apply(&mut self.typist.text)
                        .map_err(|error| TestCaseError::fail(format!("redo: {error}")))?;
                }
            }
        }
        self.check()
    }

    /// 元に戻す。(b) 元に戻した直後にやり直すと、元に戻す前の文字列と版
    fn undo(&mut self) -> Result<(), TestCaseError> {
        let before = (self.typist.text.clone(), self.typist.history.revision());
        let Some(replay) = self.typist.history.undo() else {
            return Ok(());
        };
        replay
            .apply(&mut self.typist.text)
            .map_err(|error| TestCaseError::fail(format!("undo: {error}")))?;
        let mut probe = self.typist.history.clone();
        let mut again = self.typist.text.clone();
        probe.redo().unwrap().apply(&mut again).unwrap();
        prop_assert_eq!((again, probe.revision()), before);
        Ok(())
    }

    fn check(&mut self) -> Result<(), TestCaseError> {
        let t = &self.typist;
        // (c) カーソルは文字の境界に置き直す（テキストが変わって途中になったら手前へ）
        self.cursor = self.cursor.min(t.text.len());
        while !t.text.is_char_boundary(self.cursor) {
            self.cursor -= 1;
        }
        // (d) 版が同じならテキストも同じ
        let seen = self
            .seen
            .entry(t.history.revision())
            .or_insert_with(|| t.text.clone());
        prop_assert_eq!(&*seen, &t.text);
        // 数えているバイト数は、段が持つ文字列の長さの和
        let held: usize = t
            .history
            .undo
            .iter()
            .chain(&t.history.redo)
            .flat_map(|step| &step.patches)
            .map(TextPatch::bytes)
            .sum();
        prop_assert_eq!(held, t.history.bytes());
        // (e) 上限を超えるのは、段が 1 つだけのとき
        prop_assert!(t.history.bytes() <= t.history.limit || t.history.undo.len() <= 1);
        Ok(())
    }
}

proptest! {
    /// ランダムな編集・区切り・元に戻す・やり直すを繰り返しても:
    /// (a) 全部戻すと最初の文字列（上限で捨てていなければ）、(b) 元に戻した直後のやり直しで前の文字列、
    /// (c) パッチはいつも文字の境界に当たる、(d) 版が同じなら文字列も同じ、(e) 上限を超えても壊れない
    #[test]
    fn undo_and_redo_always_restore_earlier_texts(
        initial in "[ab \nあ😀]{0,8}",
        ops in prop::collection::vec(some_op(), 0..40),
        small_limit in prop::option::of(1usize..24),
    ) {
        let limit = small_limit.unwrap_or(MAX_HISTORY_BYTES);
        let mut model = Model {
            typist: Typist::with_limit(&initial, limit),
            cursor: 0,
            cursors: Vec::new(),
            seen: HashMap::new(),
        };
        model.seen.insert(model.typist.history.revision(), initial.clone());
        for op in ops {
            model.run(op)?;
        }
        // 全部戻す
        let t = &mut model.typist;
        while let Some(replay) = t.history.undo() {
            replay
                .apply(&mut t.text)
                .map_err(|error| TestCaseError::fail(format!("undo all: {error}")))?;
        }
        let revision = t.history.revision();
        prop_assert_eq!(model.seen.get(&revision), Some(&t.text));
        // (a) 上限で捨てていなければ、最初の文字列と最初の版
        if small_limit.is_none() {
            prop_assert_eq!(&t.text, &initial);
            prop_assert_eq!(revision, Revision(0));
        }
        // 全部やり直して、また全部戻しても同じ
        let bottom = t.text.clone();
        while let Some(replay) = t.history.redo() {
            replay.apply(&mut t.text).unwrap();
        }
        while let Some(replay) = t.history.undo() {
            replay.apply(&mut t.text).unwrap();
        }
        prop_assert_eq!(&t.text, &bottom);
    }

    /// パッチは、どんな範囲を渡されても止まらず、文字の境界にない範囲は作らない
    #[test]
    fn patches_never_split_a_character(
        text in "[aあ😀\n]{0,6}",
        start in 0usize..30,
        end in 0usize..30,
    ) {
        match TextPatch::new(&StringText::new(text.as_str()), start..end, "x") {
            Ok(patch) => {
                prop_assert!(text.is_char_boundary(patch.old_range().start));
                prop_assert!(text.is_char_boundary(patch.old_range().end));
                let mut applied = text.clone();
                patch.apply(&mut applied).unwrap();
                patch.inverse().apply(&mut applied).unwrap();
                prop_assert_eq!(applied, text);
            }
            Err(PatchError::OutOfRange) => prop_assert!(start > end || end > text.len()),
            Err(PatchError::NotCharBoundary) => {
                prop_assert!(!text.is_char_boundary(start) || !text.is_char_boundary(end));
            }
            Err(PatchError::Mismatch) => prop_assert!(false, "作るときには比べない"),
        }
    }
}
