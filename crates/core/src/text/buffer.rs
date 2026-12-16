//! 本文の型（[`TextBuffer`]）: タブ 1 つのテキスト・選択の一覧・元に戻す履歴・IME の変換中の範囲を持ち、編集を
//! 当てる。
//!
//! - テキストは [`RopeText`]、選択は [`Selections`]（最初から複数）、履歴は [`EditHistory`]（段の区切り方は今のまま）。
//! - 編集は、当てるたびに履歴に記録し、変更の一覧（[`TextChange`]）に足す。Shell は描く前に
//!   [`TextBuffer::take_changes`] で取り出し、色分けと表示のキャッシュに渡す。
//! - 元に戻す・やり直すは、テキストと選択の一覧の両方をその時点に戻す。
//! - テキストが変わるたびに、世代（[`TextBuffer::generation`]）が増える。版（[`TextBuffer::revision`]）は元に戻す
//!   履歴の番号で、履歴に入らない変換中の文字では変わらない。裏の仕事の結果を捨てるかは、世代で決める。
//! - IME の変換中の文字は、テキストに入れるが、履歴には入れない（[`Composition`]）。確定したら、変換を始める前の
//!   テキストから見た 1 つの編集として記録する。変換中にほかの編集・選択・元に戻すが来たら、今の変換中の文字で
//!   先に確定する。
//!
//! 欄は公開しない（テキストと履歴と選択を、別々に入れ替えられないようにする）

use std::ops::Range;

use super::history::{
    CursorAfter, CursorBefore, EditHistory, EmptyLastLine, PatchError, Replay, Revision,
    SavedLines, TextPatch,
};
use super::selection::{Selection, Selections};
use super::{EditableText as _, RopeText, TextSource as _};

#[cfg(test)]
mod tests;

/// 変更の一覧に覚えておく数の上限。超えたら「全部変わった」（[`TextChanges::All`]）にする
const MAX_LISTED_CHANGES: usize = 256;

/// 「この範囲を、この文字列に置き換える」という頼み
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// 置き換える範囲（当てる時点のテキストの位置）
    pub range: Range<usize>,
    /// 入れる文字列
    pub text: String,
    /// 元に戻す段が保存する行（Vim のきまりで、やり直したカーソルを置く所を決める。ふつうは
    /// [`SavedLines::Changed`]）
    pub saved: SavedLines,
}

impl Edit {
    /// `range` を `text` に置き換える頼み（段が保存するのは変わった行: [`SavedLines::Changed`]）
    #[must_use]
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
            saved: SavedLines::Changed,
        }
    }
}

/// 行と、行の中の位置（行頭からのバイト数）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineColumn {
    pub line: usize,
    pub column: usize,
}

impl LineColumn {
    /// `self` の所から `text` を入れたあとの、`text` の終わりの所
    fn after(self, text: &str) -> Self {
        match text.rfind('\n') {
            Some(last) => Self {
                line: self.line + text.matches('\n').count(),
                column: text.len() - last - 1,
            },
            None => Self {
                line: self.line,
                column: self.column + text.len(),
            },
        }
    }
}

/// 当てた編集 1 つの記録（[`TextChanges::Each`] に当てた順に並ぶ）。色分けと表示のキャッシュが使う。形は
/// tree-sitter の `InputEdit` と同じ（バイトの位置と、行と行の中の位置）に、当てた直後のテキストを添えたもの
/// （上流の色分けは、変更ごとにその時点のテキストを受け取る）
#[derive(Clone)]
pub struct TextChange {
    start: usize,
    old_end: usize,
    new_end: usize,
    start_position: LineColumn,
    old_end_position: LineColumn,
    new_end_position: LineColumn,
    text: RopeText,
}

impl TextChange {
    /// `patch` を当てた直後のテキスト `after` から、その変更の記録を作る（`patch` の頭より前は、当てても動かない）
    fn of(patch: &TextPatch, after: &RopeText) -> Self {
        let start = patch.offset();
        let line = after.line_of(start);
        let start_position = LineColumn {
            line,
            column: start - after.line_start(line),
        };
        Self {
            start,
            old_end: start + patch.old_text().len(),
            new_end: start + patch.new_text().len(),
            start_position,
            old_end_position: start_position.after(patch.old_text()),
            new_end_position: start_position.after(patch.new_text()),
            text: after.clone(),
        }
    }

    /// 変わった所の始まり（当てる前も後も同じ）
    #[must_use]
    pub fn start(&self) -> usize {
        self.start
    }

    /// 当てる前のテキストで、変わった所の終わり
    #[must_use]
    pub fn old_end(&self) -> usize {
        self.old_end
    }

    /// 当てた後のテキストで、変わった所の終わり
    #[must_use]
    pub fn new_end(&self) -> usize {
        self.new_end
    }

    /// 始まりの行と行の中の位置
    #[must_use]
    pub fn start_position(&self) -> LineColumn {
        self.start_position
    }

    /// 当てる前の終わりの行と行の中の位置
    #[must_use]
    pub fn old_end_position(&self) -> LineColumn {
        self.old_end_position
    }

    /// 当てた後の終わりの行と行の中の位置
    #[must_use]
    pub fn new_end_position(&self) -> LineColumn {
        self.new_end_position
    }

    /// 当てた直後のテキスト
    #[must_use]
    pub fn text(&self) -> &RopeText {
        &self.text
    }
}

/// 前に取り出してからの変更（[`TextBuffer::take_changes`]）
#[derive(Clone)]
pub enum TextChanges {
    /// 当てた順の変更
    Each(Vec<TextChange>),
    /// 多すぎるので並べない（全文の置き換えなど）。全部変わったとみなす
    All,
}

/// 1 回の編集（元に戻す 1 段・変換中の文字の入れ替え）で集める変更。[`TextBuffer::push_changes`] で一覧に足す。
///
/// 今の一覧に足すと上限（[`MAX_LISTED_CHANGES`]）を超えると分かった時点で、集めた分も捨てて「全部変わった」にし、
/// それより後は変更を作らない。変更は当てた直後のテキストの写しを持ち、写しがある間は次の編集が Rope の節を
/// 書き換えられず写し直すので、捨てる変更は初めから作らない
struct ChangeCollector {
    changes: TextChanges,
    /// 今の一覧に、あといくつ足せるか
    room: usize,
    /// テキストを変えたパッチを 1 つでも当てたか（世代を進めるか）
    changed: bool,
}

impl ChangeCollector {
    /// 一覧 `listed` に足す変更を集め始める
    fn new(listed: &TextChanges) -> Self {
        match listed {
            TextChanges::Each(listed) => Self {
                changes: TextChanges::Each(Vec::new()),
                room: MAX_LISTED_CHANGES.saturating_sub(listed.len()),
                changed: false,
            },
            TextChanges::All => Self {
                changes: TextChanges::All,
                room: 0,
                changed: false,
            },
        }
    }

    /// `patch` を当てた直後のテキスト `after` から、変更を 1 つ集める（何も変えないパッチは集めない）
    fn note(&mut self, patch: &TextPatch, after: &RopeText) {
        if patch.is_noop() {
            return;
        }
        self.changed = true;
        if let TextChanges::Each(changes) = &mut self.changes {
            if changes.len() < self.room {
                changes.push(TextChange::of(patch, after));
            } else {
                self.changes = TextChanges::All;
            }
        }
    }
}

/// IME の変換中の文字の範囲。変換を始めたときの選択と同じ数だけ、同じ順で持つ
#[derive(Clone)]
pub struct Composition {
    /// 変換中の文字の範囲（今のテキストの位置）
    ranges: Vec<Range<usize>>,
    /// 変換中の文字
    text: String,
    /// 変換を始める前のテキスト（取り消すと戻す）
    before: RopeText,
    /// 変換を始める前の選択の一覧（取り消すと戻す。確定した文字は、この選択ごとに入れる）
    selections_before: Selections,
}

impl Composition {
    /// 変換中の文字の範囲（変換を始めたときの選択の順）
    #[must_use]
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    /// 主の選択の、変換中の文字の範囲（IME に見せる）
    #[must_use]
    pub fn primary_range(&self) -> Range<usize> {
        self.ranges
            .get(self.selections_before.primary_index())
            .cloned()
            .unwrap_or_default()
    }

    /// 変換中の文字
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// 本文の型: タブ 1 つのテキスト・選択の一覧・元に戻す履歴・IME の変換中の範囲。使い方はモジュールの説明
pub struct TextBuffer {
    text: RopeText,
    selections: Selections,
    history: EditHistory,
    composition: Option<Composition>,
    changes: TextChanges,
    /// テキストが変わるたびに増える番号（[`Self::generation`]）
    generation: u64,
}

impl TextBuffer {
    /// `text` に `selections` を置いて始める（選択はテキストの中の文字の境界に丸める）。履歴は空
    #[must_use]
    pub fn new(text: RopeText, selections: &Selections) -> Self {
        let selections = selections.clamped(&text);
        Self {
            text,
            selections,
            history: EditHistory::new(),
            composition: None,
            changes: TextChanges::Each(Vec::new()),
            generation: 0,
        }
    }

    /// テキスト
    #[must_use]
    pub fn text(&self) -> &RopeText {
        &self.text
    }

    /// 選択の一覧
    #[must_use]
    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    /// テキストの版（[`EditHistory::revision`]）
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.history.revision()
    }

    /// テキストの世代: テキストが変わるたびに（編集・元に戻す・やり直す・変換中の文字の入れ替え・確定・取り消し）
    /// 増える。選択だけが変わったときと、何も変えない編集では増えない。版（[`Self::revision`]）と違い、履歴に
    /// 入らない変換中の文字でも増える
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 裏の仕事（検索・差分・保存・色分け）に渡すテキストの写し。中身を共有するので、長さによらず安い。裏の仕事は、
    /// 写しと一緒に世代（[`Self::generation`]）を覚えておき、結果が戻ったときに今の世代と比べる。違えば、その間に
    /// テキストが変わったので、結果を捨てる
    #[must_use]
    pub fn snapshot(&self) -> RopeText {
        self.text.clone()
    }

    /// IME の変換中の範囲（変換していなければ `None`）
    #[must_use]
    pub fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }

    /// 元に戻す履歴（読むだけ。Vim のマクロの再生が、写しで元に戻すのに使う）
    #[must_use]
    pub fn history(&self) -> &EditHistory {
        &self.history
    }

    /// 元に戻す履歴を書き換える口。Vim の段のまとまり（コマンド・打つモードの間）の区切りと、段に預ける変更の前の
    /// カーソル、やり直す段を捨てるのにだけ使う。編集の記録は、テキストと一緒に [`Self::edit`] で当てる
    pub(crate) fn history_mut(&mut self) -> &mut EditHistory {
        &mut self.history
    }

    /// 編集の列（当てる順。どの範囲も、その編集を当てる時点のテキストの位置）を当て、履歴に 1 回の編集として
    /// 記録し、変更の一覧に足し、選択を `selections` に置き直す（テキストの中の文字の境界に丸める）。
    /// 変換中なら、先に確定する
    ///
    /// # Errors
    ///
    /// 範囲がテキストの外・逆向き・文字の途中の編集があれば、そのわけ（何も変えない）
    pub fn edit(&mut self, edits: Vec<Edit>, selections: &Selections) -> Result<(), PatchError> {
        self.finish_composition();
        self.apply(edits, selections)
    }

    /// 選択ごとに `f` で編集を作り、全部に当てる（1 回の編集として記録する）。後ろの選択から当てるので、前の選択の
    /// 位置はずれない。選択は、どれも当てた編集の入れた文字列の後ろのカーソルになる（打つ・消す・貼る）。
    /// 編集の範囲がほかの選択の編集と重なったら、前の編集だけを当て、重なった選択は当てた編集に合わせて動かす。
    /// 変換中なら、先に確定する
    ///
    /// # Errors
    ///
    /// [`Self::edit`] と同じ
    pub fn edit_each(
        &mut self,
        mut f: impl FnMut(&RopeText, Selection) -> Edit,
    ) -> Result<(), PatchError> {
        self.finish_composition();
        let wanted: Vec<Edit> = self
            .selections
            .as_slice()
            .iter()
            .map(|selection| f(&self.text, *selection))
            .collect();
        // テキストの前から順に並べ、前の編集と重なる編集は外す
        let mut order: Vec<usize> = (0..wanted.len()).collect();
        order.sort_by_key(|&index| (wanted[index].range.start, wanted[index].range.end));
        let mut kept: Vec<usize> = Vec::with_capacity(order.len());
        for index in order {
            let overlaps = kept
                .last()
                .is_some_and(|&last| wanted[index].range.start < wanted[last].range.end);
            if !overlaps {
                kept.push(index);
            }
        }
        let mut after: Vec<Option<Selection>> = vec![None; wanted.len()];
        let mut shift = 0isize;
        for &index in &kept {
            let edit = &wanted[index];
            let start = edit.range.start.saturating_add_signed(shift);
            after[index] = Some(Selection::cursor(start + edit.text.len()));
            shift += signed(edit.text.len()) - signed(edit.range.len());
        }
        let moved = |at: usize| moved_by(at, kept.iter().map(|&index| &wanted[index]));
        let after: Vec<Selection> = after
            .into_iter()
            .zip(self.selections.as_slice())
            .map(|(cursor, selection)| {
                cursor.unwrap_or_else(|| {
                    Selection::new(moved(selection.anchor()), moved(selection.head()))
                })
            })
            .collect();
        let selections = Selections::new(after, self.selections.primary_index())
            .unwrap_or_else(|| self.selections.clone());
        let mut edits: Vec<Edit> = Vec::with_capacity(kept.len());
        let mut wanted: Vec<Option<Edit>> = wanted.into_iter().map(Some).collect();
        for &index in kept.iter().rev() {
            if let Some(edit) = wanted[index].take() {
                edits.push(edit);
            }
        }
        self.apply(edits, &selections)
    }

    /// 選択を置き直す（テキストの中の文字の境界に丸める）。テキストは変えない。変換中なら、先に確定する
    pub fn select(&mut self, selections: &Selections) {
        self.finish_composition();
        self.selections = selections.clamped(&self.text);
    }

    /// 履歴を 1 段戻す。テキストと、その段の前の選択の一覧が戻る。`empty_last_line` は、終わりの空の行を行に数えるか
    /// （Vim のきまりでカーソルを置く所を決める）。返すのは、Vim のきまりでカーソルを置く所（[`Replay::applied`]）。
    /// 戻す段がないか、段のパッチがテキストと合わずに履歴を捨てたら `None`（テキストは変えない）。変換中なら、
    /// 先に確定する
    pub fn undo(&mut self, empty_last_line: EmptyLastLine) -> Option<CursorAfter> {
        self.finish_composition();
        let replay = self.history.undo()?;
        self.rewind(&replay, empty_last_line)
    }

    /// 履歴を 1 段進める。テキストと、その段の後の選択の一覧が戻る。ほかは [`Self::undo`] と同じ
    pub fn redo(&mut self, empty_last_line: EmptyLastLine) -> Option<CursorAfter> {
        self.finish_composition();
        let replay = self.history.redo()?;
        self.rewind(&replay, empty_last_line)
    }

    /// 履歴を 1 段戻し、当てた後のテキストで変わった所の頭（[`Replay::change_start`]）を返す。書き直している
    /// Vim の `u` が、カーソルをそこへ置く。戻す段がないか、段のパッチがテキストと合わずに履歴を捨てたら `None`
    /// （テキストは変えない）。何も変えない段なら、戻す前のカーソル。変換中なら、先に確定する
    pub fn undo_to_change(&mut self) -> Option<usize> {
        self.finish_composition();
        let replay = self.history.undo()?;
        self.rewind_to_change(&replay)
    }

    /// 履歴を 1 段進める。ほかは [`Self::undo_to_change`] と同じ
    pub fn redo_to_change(&mut self) -> Option<usize> {
        self.finish_composition();
        let replay = self.history.redo()?;
        self.rewind_to_change(&replay)
    }

    fn rewind_to_change(&mut self, replay: &Replay) -> Option<usize> {
        let before = self.selections.primary().start();
        self.rewind(replay, EmptyLastLine::Uncounted)?;
        Some(replay.change_start().unwrap_or(before))
    }

    /// 履歴の 1 回分を区切る（次の編集を新しい段にする: [`EditHistory::seal`]）。変換中なら、先に確定する
    pub fn seal(&mut self) {
        self.finish_composition();
        self.history.seal();
    }

    /// IME の変換中の文字を `text` に入れ替える（変換していなければ始める: 選択ごとに、選択の範囲を変換中の文字に
    /// する）。テキストには入れるが、履歴には入れない。選択は、どれも変換中の文字の後ろのカーソルになる
    pub fn compose(&mut self, text: &str) {
        let composition = self.composition.take().unwrap_or_else(|| Composition {
            ranges: self
                .selections
                .as_slice()
                .iter()
                .map(|selection| selection.range())
                .collect(),
            text: String::new(),
            before: self.text.clone(),
            selections_before: self.selections.clone(),
        });
        let inserted: Vec<String> = vec![text.to_string(); composition.ranges.len()];
        let ranges = self.replace_unrecorded(&composition.ranges, &inserted);
        let cursors = ranges
            .iter()
            .map(|range| Selection::cursor(range.end))
            .collect();
        self.selections = Selections::new(cursors, composition.selections_before.primary_index())
            .unwrap_or_else(|| self.selections.clone());
        self.composition = Some(Composition {
            ranges,
            text: text.to_string(),
            ..composition
        });
    }

    /// IME の変換中の文字を `text` で確定する: 変換を始める前のテキストから見た 1 つの編集（選択ごとに `text` を
    /// 入れる）として、履歴に記録する。変換していなければ、選択ごとに `text` を入れる
    pub fn commit(&mut self, text: &str) {
        self.cancel_composition();
        // 範囲は今のテキストの選択なので、外れることはない（外れたら何も変えない）
        let _ = self.apply_each_insert(text);
    }

    /// IME の変換を取り消す: 変換を始める前のテキストと選択の一覧に戻す。履歴には何も残らない
    pub fn cancel_composition(&mut self) {
        let Some(composition) = self.composition.take() else {
            return;
        };
        let originals: Vec<String> = composition
            .selections_before
            .as_slice()
            .iter()
            .map(|selection| composition.before.slice(selection.range()))
            .collect();
        self.replace_unrecorded(&composition.ranges, &originals);
        // 中身は同じテキスト。変換を始める前の Rope に戻して、塊を共有し直す
        self.text = composition.before;
        self.selections = composition.selections_before;
    }

    /// 前に取り出してからの変更の一覧を返す（一覧は空に戻る）
    pub fn take_changes(&mut self) -> TextChanges {
        std::mem::replace(&mut self.changes, TextChanges::Each(Vec::new()))
    }

    /// 履歴の外でテキストを置き換える（テストが、Vim の外で変わったテキストを作る）。選択は丸め直す
    #[cfg(test)]
    pub(crate) fn set_text_unrecorded(&mut self, text: &str) {
        self.text = RopeText::new(text);
        self.selections = self.selections.clamped(&self.text);
        self.generation = self.generation.wrapping_add(1);
    }

    /// 変換中なら、今の変換中の文字で確定する
    fn finish_composition(&mut self) {
        if let Some(composition) = &self.composition {
            let text = composition.text.clone();
            self.commit(&text);
        }
    }

    /// 選択ごとに `text` を入れる（選択の範囲を置き換える）
    fn apply_each_insert(&mut self, text: &str) -> Result<(), PatchError> {
        self.edit_each(|_, selection| Edit::new(selection.range(), text))
    }

    /// 編集の列を当てて記録する（[`Self::edit`] の中身。変換中でないこと）。写しに全部を当ててから入れ替えるので、
    /// 途中の編集が当たらなければ何も変えない
    fn apply(&mut self, edits: Vec<Edit>, selections: &Selections) -> Result<(), PatchError> {
        let before = self.selections.clone();
        let cursor = CursorBefore::at(&self.text, before.primary().start());
        let mut text = self.text.clone();
        let mut patches = Vec::with_capacity(edits.len());
        let mut changes = ChangeCollector::new(&self.changes);
        for edit in edits {
            let patch = TextPatch::replacing(&text, edit.range, &edit.text, edit.saved)?;
            text.replace(patch.old_range(), patch.new_text());
            changes.note(&patch, &text);
            patches.push(patch);
        }
        self.text = text;
        self.push_changes(changes);
        self.selections = selections.clamped(&self.text);
        self.history
            .record_selected(patches, cursor, &before, &self.selections);
        Ok(())
    }

    /// 元に戻す・やり直すの 1 段を当てる（[`Self::undo`] と [`Self::redo`] の中身）
    fn rewind(&mut self, replay: &Replay, empty_last_line: EmptyLastLine) -> Option<CursorAfter> {
        let cursor = self.selections.primary().start();
        let mut changes = ChangeCollector::new(&self.changes);
        let applied =
            replay.applied_observing(&self.text, cursor, empty_last_line, |patch, after| {
                changes.note(patch, after);
            });
        let Ok((text, landing)) = applied else {
            // 写しに当てて確かめたので、テキストは変わっていない（Shell の元に戻すと同じく、合わない履歴は捨てる）
            self.history.clear();
            return None;
        };
        self.text = text;
        self.push_changes(changes);
        self.selections = match replay.selections() {
            Some(selections) => selections.clamped(&self.text),
            None => self.selections.mapped(replay.patches()).clamped(&self.text),
        };
        Some(landing)
    }

    /// 履歴に記録せずに、範囲ごとに文字列を入れる（変換中の文字）。範囲は今のテキストの位置で、前から順に並び、
    /// 重ならないこと。後ろから当て、変更の一覧に足す。入れたあとの範囲を、同じ順で返す
    fn replace_unrecorded(
        &mut self,
        ranges: &[Range<usize>],
        texts: &[String],
    ) -> Vec<Range<usize>> {
        let mut changes = ChangeCollector::new(&self.changes);
        for (range, text) in ranges.iter().zip(texts).rev() {
            let Ok(patch) = TextPatch::new(&self.text, range.clone(), text.as_str()) else {
                continue;
            };
            self.text.replace(patch.old_range(), patch.new_text());
            changes.note(&patch, &self.text);
        }
        self.push_changes(changes);
        let mut shift = 0isize;
        ranges
            .iter()
            .zip(texts)
            .map(|(range, text)| {
                let start = range.start.saturating_add_signed(shift);
                shift += signed(text.len()) - signed(range.len());
                start..start + text.len()
            })
            .collect()
    }

    /// 集めた変更を一覧に足す（集める間に上限を超えたら「全部変わった」にする）。テキストが変わっていれば、
    /// 世代を進める（テキストを変える処理は、どれもここを通る）
    fn push_changes(&mut self, collected: ChangeCollector) {
        if collected.changed {
            self.generation = self.generation.wrapping_add(1);
        }
        match (&mut self.changes, collected.changes) {
            (TextChanges::Each(listed), TextChanges::Each(changes)) => listed.extend(changes),
            (_, TextChanges::All) => self.changes = TextChanges::All,
            (TextChanges::All, TextChanges::Each(_)) => {}
        }
    }
}

/// 位置 `at` が、前から順に並んで重ならない編集の列 `edits`（どれも当てる前のテキストの位置）を当てたあとに
/// どこになるか（[`TextPatch::map_offset`] と同じきまり: 範囲の頭とそれより前は動かさず、終わりとそれより後ろは
/// ずらし、範囲の中は範囲の頭へ寄せる）
fn moved_by<'a>(at: usize, edits: impl Iterator<Item = &'a Edit>) -> usize {
    let mut shift = 0isize;
    for edit in edits {
        if at <= edit.range.start {
            break;
        }
        if at < edit.range.end {
            return edit.range.start.saturating_add_signed(shift);
        }
        shift += signed(edit.text.len()) - signed(edit.range.len());
    }
    at.saturating_add_signed(shift)
}

fn signed(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}
