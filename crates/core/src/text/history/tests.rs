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
        let cursor = CursorBefore::at(&StringText::new(self.text.as_str()), range.start);
        let patch = self.patch(range, new);
        self.history.record(patch, cursor);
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
        self.history.record_edit(patches, CursorBefore::default());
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
        self.history.record_edit(patches, CursorBefore::default());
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
    assert_eq!(t.history.undo_steps(), 0);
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

/// 何も変えない変更（[`EditHistory::drop_redo`]）は、段を作らずにやり直せる段を捨て、版も変えない。打鍵の
/// つながりも切る
#[test]
fn a_change_that_changes_nothing_drops_the_steps_to_redo() {
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.replace(2..2, "\n");
    assert!(t.undo());
    let (revision, bytes) = (t.history.revision(), t.history.bytes());
    t.history.drop_redo();
    assert!(!t.history.can_redo());
    assert!(!t.redo());
    assert_eq!(t.history.revision(), revision);
    assert!(t.history.bytes() < bytes, "捨てた段の大きさは数えない");
    assert_eq!(t.undo_steps(), [""]);
    // 打っている途中でも、そのあとの打鍵は前の打鍵につなげない
    let mut t = Typist::new("");
    t.type_at(0, "ab");
    t.history.drop_redo();
    t.type_at(2, "c");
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
    assert_eq!(t.history.undo_steps(), 0);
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

/// 元に戻す・やり直すの変更の始まり（Vim を使わないときにカーソルを置く所）は、何かを変えるパッチの頭のうち、
/// いちばん前。前と後で頭の文字が同じでも飛ばさない（`cat` を `cow` にしたのを戻すと `c` の所）
#[test]
fn change_start_is_the_head_of_the_patch() {
    let mut t = Typist::new("cat cat cat\n");
    t.replace(8..11, "cow");
    let replay = t.history.clone().undo().unwrap();
    assert_eq!(replay.change_start(), Some(8));
    t.undo();
    let replay = t.history.clone().redo().unwrap();
    assert_eq!(replay.change_start(), Some(8));

    let mut t = Typist::new("abc\n");
    t.history.begin_group();
    t.replace(1..3, "bX");
    t.replace(0..0, "");
    t.replace(3..3, "!");
    t.history.end_group();
    let replay = t.history.clone().undo().unwrap();
    assert_eq!(replay.change_start(), Some(1));
}

/// 頼んだ置き換えのパッチ: 同じ頭の行と、行頭からなら同じ字下げを削る。行の途中の同じ文字は削らない。同じ末尾は削る
#[test]
fn a_requested_replacement_keeps_its_head_inside_the_line() {
    let replacing = |text: &str, range: Range<usize>, new: &str| {
        let patch =
            TextPatch::replacing(&StringText::new(text), range, new, SavedLines::Changed).unwrap();
        (
            patch.offset(),
            patch.old_text().to_string(),
            patch.new_text().to_string(),
        )
    };
    let patch = |offset: usize, old: &str, new: &str| (offset, old.to_string(), new.to_string());
    // 頭の `c` は同じでも残す
    assert_eq!(
        replacing("cat cat cat\n", 8..11, "cow"),
        patch(8, "cat", "cow")
    );
    // 同じ文字が続いても、頼んだ所から（`aab` の頭の `a` を消した）
    assert_eq!(replacing("aab\n", 0..1, ""), patch(0, "a", ""));
    // 同じ末尾は削る
    assert_eq!(replacing("abc def\n", 4..7, "dEf"), patch(4, "de", "dE"));
    // `:s` のように行の全部を置き換えても、変わった最初の行から
    assert_eq!(
        replacing("b b\nb a\nc a\n", 0..11, "b b\nb xy\nc xy"),
        patch(4, "b a\nc a", "b xy\nc xy")
    );
    // 行頭からなら、残した字下げの後から（`cc` `>>`）。行の途中の空白は削らない
    assert_eq!(replacing("abc\n  def\n", 4..9, "  "), patch(6, "def", ""));
    assert_eq!(
        replacing("abc\n  def\n", 4..9, "      def"),
        patch(6, "", "    ")
    );
    assert_eq!(replacing("x  a\n", 1..4, "  b"), patch(1, "  a", "  b"));
    // 文字の途中では切らない（「あ」と「い」は頭の 2 バイトが、「é」と「ũ」は最後のバイトが同じ）
    assert_eq!(replacing("xあy\n", 1..4, "い"), patch(1, "あ", "い"));
    assert_eq!(replacing("xé\n", 1..3, "ũ"), patch(1, "é", "ũ"));
    // 何も変えない置き換えは、何も変えないパッチ
    assert!(
        TextPatch::replacing(&StringText::new("abc\n"), 1..2, "b", SavedLines::Changed)
            .unwrap()
            .is_noop()
    );
}

/// 本当に変わる所は、頭と末尾の同じ所を文字の境目で削ったもの。何も変えないなら `None`
#[test]
fn the_changed_part_drops_the_same_head_and_tail() {
    let changed = |offset: usize, old: &str, new: &str| {
        let patch = TextPatch {
            offset,
            old: old.to_string(),
            new: new.to_string(),
            saved: SavedLines::Range,
        };
        patch
            .changed()
            .map(|(range, text)| (range, text.to_string()))
    };
    assert_eq!(changed(4, "cat", "cow"), Some((5..7, "ow".to_string())));
    assert_eq!(changed(0, "abc", "abXc"), Some((2..2, "X".to_string())));
    assert_eq!(changed(0, "aXa", "aa"), Some((1..2, String::new())));
    assert_eq!(changed(1, "あé", "い©"), Some((1..6, "い©".to_string())));
    assert_eq!(changed(3, "same", "same"), None);
    assert_eq!(changed(3, "", ""), None);
}

/// 頼んだ置き換えのパッチを、範囲の全部を写してから削って作る（前の作り方。塊ずつ比べる今の作り方と比べる）
fn replacing_by_copying(
    text: &StringText,
    range: Range<usize>,
    new: &str,
) -> Result<TextPatch, PatchError> {
    let start = range.start;
    let whole = TextPatch::new(text, range, new)?;
    let (old, new) = (whole.old.as_str(), whole.new.as_str());
    let mut common = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(common) {
        common -= 1;
    }
    let mut head = old[..common].rfind('\n').map_or(0, |newline| newline + 1);
    if head > 0 || text.line_start(text.line_of(start)) == start {
        head += old[head..common]
            .bytes()
            .take_while(|&byte| byte == b' ' || byte == b'\t')
            .count();
    }
    let room = old.len().min(new.len()) - head;
    let mut tail = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - tail) {
        tail -= 1;
    }
    Ok(TextPatch {
        offset: start + head,
        old: old[head..old.len() - tail].to_string(),
        new: new[head..new.len() - tail].to_string(),
        saved: SavedLines::Changed,
    })
}

/// 塊をいくつもまたぐテキストと、その中の範囲と、範囲の中の 1 か所を変えた置き換え（頭と末尾の同じ所が長い）
fn long_replacement() -> impl Strategy<Value = (String, Range<usize>, String)> {
    (
        "[ab \t\nあé😀]{1,5}",
        0usize..1_500,
        any::<(prop::sample::Index, prop::sample::Index)>(),
        any::<(prop::sample::Index, prop::sample::Index)>(),
        "[ab \t\nいé©]{0,3}",
    )
        .prop_map(|(unit, count, (a, b), (c, d), inserted)| {
            let text = unit.repeat(count);
            let pick = |text: &str, a: prop::sample::Index, b: prop::sample::Index| {
                let boundaries: Vec<usize> = (0..=text.len())
                    .filter(|&at| text.is_char_boundary(at))
                    .collect();
                let (a, b) = (
                    boundaries[a.index(boundaries.len())],
                    boundaries[b.index(boundaries.len())],
                );
                a.min(b)..a.max(b)
            };
            let range = pick(&text, a, b);
            let old = &text[range.clone()];
            let inner = pick(old, c, d);
            let new = format!("{}{inserted}{}", &old[..inner.start], &old[inner.end..]);
            (text, range, new)
        })
}

proptest! {
    /// 範囲を塊ずつ比べて作ったパッチは、範囲の全部を写してから削ったものと同じ
    #[test]
    fn replacing_compares_in_blocks_like_copying_the_whole_range(
        (text, range, new) in long_replacement(),
    ) {
        let text = StringText::new(text);
        let patch = TextPatch::replacing(&text, range.clone(), &new, SavedLines::Changed);
        prop_assert_eq!(patch, replacing_by_copying(&text, range, &new));
    }

    /// 本当に変わる所だけを当てても、パッチを当てたのと同じテキストになる。変わる所はパッチの範囲の中で、
    /// それ以上縮まない（置き換える前と後の、最初の文字どうし・最後の文字どうしが違う。片方が空なら挿入か削除）
    #[test]
    fn applying_only_the_changed_part_gives_the_same_text(
        (text, range, new) in long_replacement(),
        saved in prop_oneof![Just(SavedLines::Changed), Just(SavedLines::Range)],
    ) {
        let patch = TextPatch::replacing(&StringText::new(text.as_str()), range, &new, saved).unwrap();
        let mut expected = text.clone();
        patch.apply(&mut expected).unwrap();
        let mut applied = text.clone();
        match patch.changed() {
            None => prop_assert!(patch.is_noop()),
            Some((range, replacement)) => {
                let whole = patch.old_range();
                prop_assert!(whole.start <= range.start && range.end <= whole.end);
                let removed = &text[range.clone()];
                prop_assert!(
                    removed.is_empty()
                        || replacement.is_empty()
                        || (removed.chars().next() != replacement.chars().next()
                            && removed.chars().last() != replacement.chars().last())
                );
                applied.replace_range(range, replacement);
            }
        }
        prop_assert!(applied == expected, "当てたテキストが違う");
    }
}

// MARK: 元に戻した・やり直したあとのカーソル

/// `text` の (行, 列)
fn offset_of(text: &str, (line, column): (usize, usize)) -> usize {
    let buffer = StringText::new(text);
    buffer.line_start(line) + column
}

/// 元に戻す（やり直す）段を、`cursor`（元に戻す前のカーソル）から当てて、テキストとカーソルを置く所を返す
/// （終わりの空の行は行に数えない）
fn rewind(t: &mut Typist, undo: bool, cursor: usize) -> CursorAfter {
    rewind_counting(t, undo, cursor, EmptyLastLine::Uncounted)
}

/// [`rewind`] と同じ。終わりの空の行を行に数えるかは `empty_last_line`
fn rewind_counting(
    t: &mut Typist,
    undo: bool,
    cursor: usize,
    empty_last_line: EmptyLastLine,
) -> CursorAfter {
    let replay = if undo {
        t.history.undo()
    } else {
        t.history.redo()
    }
    .unwrap();
    let (text, landing) = replay
        .applied(&StringText::new(t.text.as_str()), cursor, empty_last_line)
        .unwrap();
    t.text = text.into_string();
    landing
}

/// 1 段の全部のパッチを、写しに順に当てる（1 つのパッチの範囲は、前のパッチを当てたあとのテキストで数える）。
/// 元のテキストは変えない
#[test]
fn applied_puts_every_patch_on_a_copy_in_order() {
    let mut t = Typist::new("abc\ndef\n");
    t.history.begin_group();
    t.replace(4..5, "D");
    t.replace(0..1, "XY");
    t.history.end_group();
    assert_eq!(t.text, "XYbc\nDef\n");
    let replay = t.history.undo().unwrap();
    let before = StringText::new(t.text.as_str());
    let (after, landing) = replay
        .applied(&before, 0, EmptyLastLine::Uncounted)
        .unwrap();
    assert_eq!(after.as_str(), "abc\ndef\n");
    assert_eq!(after.line_count(), 3, "行頭の位置も当てたあとのもの");
    assert_eq!(landing, CursorAfter::At(4));
    assert_eq!(before.as_str(), "XYbc\nDef\n");
}

/// 途中のパッチが当てられなければ、そのわけを返す。前のパッチを当てた写しは返さず、元のテキストも変わらない
#[test]
fn applied_returns_the_error_of_a_patch_that_does_not_fit() {
    let mut t = Typist::new("abc\ndef\n");
    t.history.begin_group();
    t.replace(4..5, "D");
    t.replace(0..1, "XY");
    t.history.end_group();
    let replay = t.history.undo().unwrap();
    // 1 つ目に当てるパッチ（`XY` を `a` に）は当たるが、2 つ目（`D` を `d` に）の所が違う
    let differs = StringText::new("XYbc\nZef\n");
    assert_eq!(
        replay.applied(&differs, 0, EmptyLastLine::Uncounted),
        Err(PatchError::Mismatch)
    );
    assert_eq!(differs.as_str(), "XYbc\nZef\n");
    let short = StringText::new("XY");
    assert_eq!(
        replay.applied(&short, 0, EmptyLastLine::Uncounted),
        Err(PatchError::OutOfRange)
    );
}

/// 1 段の編集（当てる順の置き換え。範囲はそのときのテキストで）を、`from`（変える前のカーソル）から記録し、
/// `undone`（元に戻す前のカーソル）から元に戻して、すぐやり直す。元に戻したあととやり直したあとの置く所を
/// (行, 列) か行で返す
fn undo_and_redo(
    text: &str,
    from: (usize, usize),
    edits: &[(Range<usize>, &str)],
    undone: (usize, usize),
) -> (Landed, Landed) {
    let mut t = Typist::new(text);
    t.history.begin_group();
    let mut cursor = CursorBefore::at(&StringText::new(text), offset_of(text, from));
    for (range, new) in edits {
        let patch = t.patch(range.clone(), new);
        t.history.record(patch, cursor);
        // 段の 2 つ目からのカーソルは捨てる
        cursor = CursorBefore::default();
    }
    t.history.end_group();
    let at = offset_of(&t.text, undone);
    let after_undo = rewind(&mut t, true, at);
    let undo = Landed::of(&t.text, after_undo);
    let at = match after_undo {
        CursorAfter::At(at) | CursorAfter::Unmoved(at) => at,
        CursorAfter::OnLine(line) => StringText::new(t.text.as_str()).line_start(line),
    };
    let after_redo = rewind(&mut t, false, at);
    (undo, Landed::of(&t.text, after_redo))
}

/// 置く所を (行, 列) で
#[derive(Debug, PartialEq, Eq)]
enum Landed {
    At(usize, usize),
    OnLine(usize),
    Unmoved(usize, usize),
}

impl Landed {
    fn of(text: &str, after: CursorAfter) -> Self {
        let buffer = StringText::new(text);
        let place = |at: usize| {
            let line = buffer.line_of(at);
            (line, at - buffer.line_start(line))
        };
        match after {
            CursorAfter::At(at) => {
                let (line, column) = place(at);
                Self::At(line, column)
            }
            CursorAfter::OnLine(line) => Self::OnLine(line),
            CursorAfter::Unmoved(at) => {
                let (line, column) = place(at);
                Self::Unmoved(line, column)
            }
        }
    }
}

const TEXT: &str = "foo bar\n    qux 12 quux\nbaz\nend line\nlast\n";

/// 変えた行の上にカーソルがあれば、元に戻しても、やり直しても変える前のカーソル（`dd` のやり直しも行頭ではない）
#[test]
fn rewinding_lands_on_the_cursor_before_the_change() {
    // `dd`（1,8）
    let line = 8..24;
    assert_eq!(
        undo_and_redo(TEXT, (1, 8), &[(line, "")], (1, 0)),
        (Landed::At(1, 8), Landed::At(1, 3))
    );
    // 行末の `x`（1,14）: やり直したあとは短くなった行の長さまで（Normal モードの丸めは Vim）
    assert_eq!(
        undo_and_redo(TEXT, (1, 14), &[(22..23, "")], (1, 13)),
        (Landed::At(1, 14), Landed::At(1, 14))
    );
    // `yyp`（1,8）: 貼った行の 1 つ上も「中」
    assert_eq!(
        undo_and_redo(TEXT, (1, 8), &[(24..24, "    qux 12 quux\n")], (2, 4)),
        (Landed::At(1, 8), Landed::At(1, 8))
    );
    // `Oabc<Esc>`（1,8）: 行を足してから打った。やり直すと 1,8 を新しい行 `    abc` の長さまでに
    assert_eq!(
        undo_and_redo(TEXT, (1, 8), &[(8..8, "    \n"), (12..12, "abc")], (1, 6)),
        (Landed::At(1, 8), Landed::At(1, 7))
    );
}

/// 元に戻すと、変えた行から外れていても変える前のカーソル（Neovim 0.13）。やり直すと、変えた行から外れていれば、
/// 変わった最初の行の保ちたい列。行を丸めて変える前のカーソルの行でなくなっても同じ
#[test]
fn redoing_away_from_the_cursor_lands_on_the_first_changed_line() {
    // `3dd`（1,8。残り 1 行）: やり直すと 1 行目は残らない
    let text = "foo bar\n    qux 12 quux\nbaz\nend line\n";
    assert_eq!(
        undo_and_redo(text, (1, 8), &[(8..text.len(), "")], (0, 0)),
        (Landed::At(1, 8), Landed::OnLine(0))
    );
    // `gqip`（2,5。4 行が 1 行に）: やり直すと外れる
    let text = "aaa bbb\nccc ddd\neee fff\nggg hhh\n\nz\n";
    assert_eq!(
        undo_and_redo(text, (2, 5), &[(7..31, " ccc ddd eee fff ggg hhh")], (0, 0)),
        (Landed::At(2, 5), Landed::OnLine(0))
    );
    // `:2t3`（0,3）: 元に戻すと、足した行から離れた変える前のカーソルへ
    assert_eq!(
        undo_and_redo(TEXT, (0, 3), &[(28..28, "    qux 12 quux\n")], (3, 4)),
        (Landed::At(0, 3), Landed::OnLine(3))
    );
    // `:3d`（0,3）: 行を消しただけのかたまりは、最後のかたまりで何も決めていないときだけ、その行
    assert_eq!(
        undo_and_redo(TEXT, (0, 3), &[(24..28, "")], (2, 0)),
        (Landed::At(0, 3), Landed::OnLine(2))
    );
}

/// 終わりの改行を足しただけの段（保存で足した改行）は、終わりの空の行を行に数えないなら行を変えていないので、戻しても
/// やり直してもカーソルを動かさない（変える前のカーソルの行にいなくても）。数えるなら（Vim の編集で足した行）、最後の
/// 行を足したものとして、元に戻すと変える前のカーソルへ（Neovim は `ab` `cd` `ef` の 3 行目の `Go<Esc>ggu` で、`o` を
/// 打つ前の 3 行目へ）
#[test]
fn a_step_that_only_adds_the_final_newline_leaves_the_cursor() {
    let text = "ab\ncd\nef";
    let record = |from| {
        let mut t = Typist::new(text);
        let from = CursorBefore::at(&StringText::new(text), offset_of(text, from));
        let patch = t.patch(8..8, "\n");
        t.history.record(patch, from);
        t.history.seal();
        t
    };
    for (line, column) in [(0, 1), (1, 1), (2, 0)] {
        let mut t = record((2, 1));
        let at = offset_of(&t.text, (line, column));
        let after = rewind(&mut t, true, at);
        assert_eq!(t.text, text);
        assert_eq!(Landed::of(&t.text, after), Landed::Unmoved(line, column));
        let at = offset_of(&t.text, (line, column));
        let after = rewind(&mut t, false, at);
        assert_eq!(Landed::of(&t.text, after), Landed::Unmoved(line, column));
    }
    let mut t = record((2, 1));
    let at = offset_of(&t.text, (0, 1));
    let after = rewind_counting(&mut t, true, at, EmptyLastLine::Counted);
    assert_eq!(Landed::of(&t.text, after), Landed::At(2, 1));
    // 行を足したものは、数えなくても行を変えている（`ab` `cd` `ef` と終わりの改行の 1 行目から `Go<Esc>ggu`）
    let text = "ab\ncd\nef\n";
    let mut t = Typist::new(text);
    let from = CursorBefore::at(&StringText::new(text), offset_of(text, (2, 1)));
    let patch = t.patch(8..8, "\n");
    t.history.record(patch, from);
    t.history.seal();
    let at = offset_of(&t.text, (0, 1));
    let after = rewind(&mut t, true, at);
    assert_eq!(Landed::of(&t.text, after), Landed::At(2, 1));
}

/// 当てる順に見て、変える前のカーソルを決めたら、それより下のかたまりは見ない（`x k x` のマクロを戻すと最初の `x` の所）
#[test]
fn rewinding_stops_looking_below_the_decided_line() {
    assert_eq!(
        undo_and_redo(TEXT, (2, 0), &[(24..25, ""), (8..9, "")], (1, 0)),
        (Landed::At(2, 0), Landed::At(2, 0))
    );
}

/// 段のカーソルは、段を始めた編集のもの（つないだ打鍵・区切りの中の 2 つ目からは捨てる）
#[test]
fn a_step_keeps_the_cursor_of_its_first_edit() {
    let mut t = Typist::new("abc\ndef\n");
    t.type_at(5, "xy");
    assert_eq!(
        t.history.clone().undo().unwrap().cursor(),
        CursorBefore::at(&StringText::new("abc\ndef\n"), 5)
    );
    t.history.begin_group();
    t.replace(0..1, "");
    t.replace(3..4, "");
    t.history.end_group();
    assert_eq!(t.history.clone().undo().unwrap().cursor().line(), 0);
}

/// 区切りに預けた変える前のカーソルは、区切りの段がまだ始まっていなければ、次に始める段が覚える（段を切っても残る）。
/// 段を始めたあとに預けたもの・区切りの外で預けたものは使わない
#[test]
fn a_cursor_set_before_the_step_starts_is_kept_by_the_step() {
    let text = "abc\ndef\n";
    let at = |offset| CursorBefore::at(&StringText::new(text), offset);
    let mut t = Typist::new(text);
    t.history.set_cursor_before(at(1));
    t.history.begin_group();
    t.history.set_cursor_before(at(6));
    t.history.cut();
    t.replace(0..1, "");
    t.history.set_cursor_before(at(2));
    t.history.cut();
    t.replace(4..5, "");
    t.history.end_group();
    // 2 つ目の段は、その編集の前のカーソル（1 つ目の編集のあとのテキストの 4）
    let second = CursorBefore::at(&StringText::new("bc\ndef\n"), 4);
    assert_eq!(t.history.clone().undo().unwrap().cursor(), second);
    t.history.undo().unwrap().apply(&mut t.text).unwrap();
    assert_eq!(t.history.undo().unwrap().cursor(), at(6));
}

/// 行のかたまりを、行を全部読んで比べる素朴な作り
fn naive_changed_lines(text: &str, range: Range<usize>, new: &str) -> (usize, usize) {
    let buffer = StringText::new(text);
    let first = buffer.line_of(range.start);
    let start = buffer.line_start(first);
    let last = buffer.line_of(range.end);
    let end = buffer.line_start(last) + buffer.line(last).len();
    let before: Vec<&str> = text[start..end].split('\n').collect();
    let replaced = format!(
        "{}{new}{}",
        &text[start..range.start],
        &text[range.end..end]
    );
    let after: Vec<&str> = replaced.split('\n').collect();
    let shared = before.len().min(after.len());
    let lead = (0..shared)
        .take_while(|&index| before[index] == after[index])
        .count();
    let trail = (0..shared - lead)
        .take_while(|&back| before[before.len() - 1 - back] == after[after.len() - 1 - back])
        .count();
    (first + lead, after.len() - lead - trail)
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

    /// 行のかたまりは、行の頭と残りを読まずに求めても、行を全部読んで比べたものと同じ
    #[test]
    fn changed_lines_match_comparing_whole_lines(
        text in "[ab\nあ]{0,12}",
        start in 0usize..20,
        end in 0usize..20,
        new in "[ab\nあ]{0,6}",
    ) {
        let (start, end) = (start.min(text.len()), end.min(text.len()));
        prop_assume!(start <= end && text.is_char_boundary(start) && text.is_char_boundary(end));
        let buffer = StringText::new(text.as_str());
        let patch = TextPatch::new(&buffer, start..end, new.as_str()).unwrap();
        prop_assert_eq!(
            changed_lines(&patch, &buffer),
            naive_changed_lines(&text, start..end, &new)
        );
    }

    /// 頼んだ置き換えのパッチは、当てると頼んだとおりに置き換えたテキストになり、頼んだ範囲の中にあり、文字を割らない
    #[test]
    fn a_requested_replacement_gives_the_requested_text(
        text in "[ab \t\nあé]{0,10}",
        start in 0usize..20,
        end in 0usize..20,
        new in "[ab \t\nあũ]{0,6}",
    ) {
        let (start, end) = (start.min(text.len()), end.min(text.len()));
        prop_assume!(start <= end && text.is_char_boundary(start) && text.is_char_boundary(end));
        let patch = TextPatch::replacing(&StringText::new(text.as_str()), start..end, &new, SavedLines::Changed)
            .unwrap();
        prop_assert!(start <= patch.old_range().start && patch.old_range().end <= end);
        prop_assert!(text.is_char_boundary(patch.old_range().start));
        prop_assert!(text.is_char_boundary(patch.old_range().end));
        let mut applied = text.clone();
        patch.apply(&mut applied).unwrap();
        let mut expected = text.clone();
        expected.replace_range(start..end, &new);
        prop_assert_eq!(applied, expected);
    }
}

/// 段 1 つの、前と後のテキストと選択の一覧
type StepEnds = ((String, Selections), (String, Selections));

proptest! {
    /// Rope の上の編集を、前後の選択の一覧と一緒に記録すると、元に戻すとテキストと段の前の一覧が、やり直すと
    /// テキストと段の後の一覧が戻る（明示の区切りで、いくつかの編集が 1 段になっても）
    #[test]
    fn undo_and_redo_restore_the_text_and_the_selections_on_a_rope(
        text in "[ab\nあ]{0,12}",
        edits in prop::collection::vec(
            (
                0usize..20,
                0usize..20,
                "[xい\n]{0,2}",
                any::<bool>(),
                prop::collection::vec((0usize..20, 0usize..20), 1..4),
            ),
            1..12,
        ),
    ) {
        use crate::text::{RopeText, Selection, Selections};
        let mut rope = RopeText::new(&text);
        let mut history = EditHistory::new();
        let mut selections = Selections::cursor(0);
        let mut steps: Vec<StepEnds> = Vec::new();
        let mut step_open = false;
        history.begin_group();
        for (a, b, new, starts_step, chosen) in edits {
            if starts_step && step_open {
                history.end_group();
                history.begin_group();
                step_open = false;
            }
            let start = floor_char_boundary(&rope, a.min(b));
            let end = floor_char_boundary(&rope, a.max(b));
            if rope.slice(start..end) == new {
                continue;
            }
            let before = selections.clone();
            let patch = TextPatch::new(&rope, start..end, new.as_str()).unwrap();
            let cursor = CursorBefore::at(&rope, before.primary().start());
            if !step_open {
                steps.push(((rope.whole().into_owned(), before.clone()), (String::new(), before.clone())));
                step_open = true;
            }
            rope.replace(start..end, &new);
            let chosen = chosen.into_iter().map(|(anchor, head)| Selection::new(anchor, head)).collect();
            selections = Selections::new(chosen, 0).unwrap().clamped(&rope);
            history.record_selected(vec![patch], cursor, &before, &selections);
            if let Some(step) = steps.last_mut() {
                step.1 = (rope.whole().into_owned(), selections.clone());
            }
        }
        history.end_group();
        prop_assert_eq!(history.undo_steps(), steps.len());
        for ((text, selections), _) in steps.iter().rev() {
            let replay = history.undo().unwrap();
            let (after, _) = replay.applied(&rope, 0, EmptyLastLine::Uncounted).unwrap();
            rope = after;
            prop_assert_eq!(&rope.whole(), text);
            prop_assert_eq!(replay.selections(), Some(selections));
        }
        for (_, (text, selections)) in &steps {
            let replay = history.redo().unwrap();
            let (after, _) = replay.applied(&rope, 0, EmptyLastLine::Uncounted).unwrap();
            rope = after;
            prop_assert_eq!(&rope.whole(), text);
            prop_assert_eq!(replay.selections(), Some(selections));
        }
    }
}

/// 選択の一覧を記録しなかった段（Shell と Vim の再生の写しが記録する段）は、選択の一覧を返さない
#[test]
fn a_step_recorded_without_selections_returns_none() {
    let mut t = Typist::new("abc");
    t.replace(0..1, "x");
    let replay = t.history.undo().unwrap();
    assert_eq!(replay.selections(), None);
}
