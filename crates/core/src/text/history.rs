//! 元に戻す・やり直すの履歴（Undo / Redo）。
//!
//! テキストの実体は持たない。テキストに起きた編集（[`TextPatch`] の列。当てた順）を受け取って段（元に戻す 1 回で
//! 戻るまとまり）に分け、元に戻す・やり直すときに当てるパッチの列（[`Replay`]）を返す状態機械。
//!
//! - **段の区切り**: 明示の区切り（[`EditHistory::begin_group`] から [`EditHistory::end_group`] まで。入れ子にでき、
//!   いちばん外が閉じたところで 1 段になる）の中の編集は 1 段。区切りの外の編集は、打鍵の自動結合の規則
//!   （[`joins`]）でつながる間を 1 段にまとめる。[`EditHistory::seal`] は、次の編集を新しい段にする
//!   （カーソルを動かした・保存したなど、Shell が「ここで切る」と知っているとき）。
//! - **版**（[`Revision`]）: テキストの状態ごとの番号。編集のたびに新しい番号になり、元に戻す・やり直すで前の状態に
//!   戻れば、そのときの番号に戻る。保存した時の版と比べれば「変更なし」が分かる（番号が同じならテキストも同じ）。
//! - **上限**（[`MAX_HISTORY_BYTES`]）: 段が持つ文字列のバイト数の合計が上限を超えたら、古い段から捨てる。
//!   捨てた段より前の版には戻れなくなる（保存した時の版がそこにあれば、もう「変更なし」にはならない）。
//!   いちばん新しい段は、上限より大きくても捨てない（1 回の大きな編集も 1 回は戻せる）。
//! - **変える前のカーソル**（[`CursorBefore`]）: 段ごとに、その段を始めた編集を当てる直前のカーソルを 1 つ覚える
//!   （明示の区切りの中なら、区切りに預けたカーソル: [`EditHistory::set_cursor_before`]。Vim がコマンドを打ち始めた
//!   所）。元に戻したあとは、そこへ戻す。やり直したあとにカーソルを置く所は、それと当てるパッチから
//!   [`CursorTracker`] が決める（どちらも Neovim と同じきまり）
//! - **前後の置いたカーソル**: Vim の置いたカーソル（主のカーソルのほかの編集の場所）を、段の
//!   前と後で 1 組ずつ覚える（[`EditHistory::set_placed_before`]・[`EditHistory::set_placed_after`]）。元に戻す・
//!   やり直すで、置いたカーソルが段の後・前のままなら、反対側の組に戻す（[`Replay::restored_placed`]）
//!
//! 1 回の編集は、カーソルの数だけのパッチ（当てた順）。複数のカーソルの編集は、後ろの位置から当てる
//! （前の位置は後ろの編集でずれない）。

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use super::{
    COMPARE_BLOCK, EditableText, TextSource, common_prefix, common_suffix, floor_char_boundary,
    same_head, same_tail,
};

/// 段が持つ文字列のバイト数の合計の上限（置き換える前と後の文字列の長さの和を数える）
pub const MAX_HISTORY_BYTES: usize = 64 * 1024 * 1024;

/// テキストに対する 1 回の置き換え: `offset..offset + old.len()` を `new` に置き換えた。
///
/// 作るときに、範囲がテキストの中にあり、端が文字の境界にあることを確かめる（[`TextPatch::new`]）。
/// 置き換える前の文字列は、そのテキストから写す
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPatch {
    offset: usize,
    old: String,
    new: String,
    saved: SavedLines,
}

/// 置き換えを元に戻す段に記録するときに、段が保存する行（Neovim の `u_save` の範囲）。やり直したカーソルを、
/// 保存した行に変える前のカーソルがあればそこへ戻すのに使う（[`CursorTracker`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SavedLines {
    /// 変わった行だけ（Neovim は変える行ごとに保存する: `:s` `:g` `:retab` `:m`、打った文字など）。置き換えは、前と
    /// 後で同じ頭の行を削って記録する（[`TextPatch::replacing`]）
    #[default]
    Changed,
    /// 置き換える範囲にかかる行の全部（Neovim は、変わらない行も含めて範囲の全部を保存する: `>` `<` `g~` `gu`
    /// `gU` `g?`、Visual の `r` `p` `Ctrl-A`、`:>` `:<` `:sort`）。置き換えは頼んだ範囲のまま記録する
    Range,
    /// `:m` で `moved` 行を、その上の `skipped` 行の上へ動かした（範囲は飛び越える行と動かす行の全部を、入れ替えた
    /// 1 つの置き換え）。置き換えは頼んだ範囲のまま記録する。Neovim は、移した先に足す段と元の行を消す段の 2 つを
    /// 保存するので、やり直したカーソルはその 2 つの段として決める（[`CursorTracker`]）
    MovedUp { moved: usize, skipped: usize },
    /// `:m` で `moved` 行を、その下の `skipped` 行の下へ動かした（[`Self::MovedUp`] と同じく、入れ替えた 1 つの置き換え）
    MovedDown { moved: usize, skipped: usize },
}

/// パッチを作れない・当てられないわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    /// 範囲がテキストの外か、始まりが終わりより後ろ
    OutOfRange,
    /// 範囲の端が文字の途中
    NotCharBoundary,
    /// 当てる先のテキストの、置き換える所の文字列がパッチと違う
    Mismatch,
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OutOfRange => "the range is outside the text",
            Self::NotCharBoundary => "the range does not fall on character boundaries",
            Self::Mismatch => "the text does not match the patch",
        })
    }
}

impl std::error::Error for PatchError {}

impl TextPatch {
    /// `text` の `range` を `new` に置き換える編集（置き換える前の文字列は `text` から写す。写すのは範囲の分だけ）
    ///
    /// # Errors
    ///
    /// 範囲がテキストの外か逆向きなら [`PatchError::OutOfRange`]、端が文字の途中なら [`PatchError::NotCharBoundary`]
    pub fn new<T: TextSource + ?Sized>(
        text: &T,
        range: Range<usize>,
        new: impl Into<String>,
    ) -> Result<Self, PatchError> {
        check_range(text, &range)?;
        Ok(Self {
            offset: range.start,
            old: text.slice(range),
            new: new.into(),
            saved: SavedLines::Changed,
        })
    }

    /// `text` の `range` を `new` に置き換えると頼んで当てた編集（zz が当てた置き換え）。段が保存する行が範囲の全部
    /// （[`SavedLines::Range`]）か、`:m` で入れ替えた行（[`SavedLines::MovedUp`] `MovedDown`）なら、頼んだ範囲の
    /// まま持つ。変わった行だけ（[`SavedLines::Changed`]）なら、変えない所を削って持つが、頭は頼んだ所から動かし
    /// すぎない（元に戻したカーソルを置く行と所の元。[`Replay::applied`]・[`Replay::change_start`]）:
    ///
    /// - 前と後で頭から同じ行（改行まで同じ所）は削る（`:s` は範囲の行の全部を置き換えるが、変わった最初の行から）
    /// - そこが行頭なら、前と後で同じ字下げ（空白とタブ）も削る（`cc` は字下げの後から）
    /// - 行の途中で同じ文字は削らない（`cat` を `cow` にしたなら `c` から）
    /// - 前と後で同じ末尾は削る
    ///
    /// 削る所は、置き換える範囲を塊ずつ読んで比べて決め、削ったあとの分だけを写す（全体を置き換える頼みで 1 字だけ
    /// 違っても、大きなテキストの全部は写さない）
    ///
    /// # Errors
    ///
    /// [`Self::new`] と同じ
    pub fn replacing<T: TextSource + ?Sized>(
        text: &T,
        range: Range<usize>,
        new: &str,
        saved: SavedLines,
    ) -> Result<Self, PatchError> {
        if saved != SavedLines::Changed {
            return Ok(Self {
                saved,
                ..Self::new(text, range, new)?
            });
        }
        check_range(text, &range)?;
        let start = range.start;
        // 前と後で同じ頭（ここまでは前と後が同じバイトなので、`new` で見てよい）
        let common = same_head_in(text, range.clone(), new);
        let mut head = new[..common].rfind('\n').map_or(0, |newline| newline + 1);
        if head > 0 || text.line_start(text.line_of(start)) == start {
            head += new[head..common]
                .bytes()
                .take_while(|&byte| byte == b' ' || byte == b'\t')
                .count();
        }
        let room = range.len().min(new.len()) - head;
        let tail = same_tail_in(text, range.clone(), new, room);
        Ok(Self {
            offset: start + head,
            old: text.slice(start + head..range.end - tail),
            new: new[head..new.len() - tail].to_string(),
            saved,
        })
    }

    /// 本当に変わる所: 置き換える前と後で同じ頭と末尾を削った、当てる前のテキストの範囲と、そこに入れる文字列
    /// （何も変えないパッチなら `None`）。当てた結果はパッチを当てたものと同じ。
    ///
    /// エディタコンポーネントに当てるときに使う（大きな置き換えの、変わらない所まで入れ直させない）。履歴に
    /// 残すパッチは削らない（元に戻したカーソルを置く所は、頼んだ所から決める: [`Self::replacing`]）
    #[must_use]
    pub fn changed(&self) -> Option<(Range<usize>, &str)> {
        let head = common_prefix(&self.old, &self.new);
        if head == self.old.len() && head == self.new.len() {
            return None;
        }
        let tail = common_suffix(&self.old[head..], &self.new[head..]);
        let range = self.offset + head..self.offset + self.old.len() - tail;
        Some((range, &self.new[head..self.new.len() - tail]))
    }

    /// 置き換えた位置
    #[must_use]
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// 置き換える前の文字列
    #[must_use]
    pub fn old_text(&self) -> &str {
        &self.old
    }

    /// 置き換えた後の文字列
    #[must_use]
    pub fn new_text(&self) -> &str {
        &self.new
    }

    /// 当てる前のテキストで、置き換える範囲
    #[must_use]
    pub fn old_range(&self) -> Range<usize> {
        self.offset..self.offset + self.old.len()
    }

    /// 当てた後のテキストで、置き換えた文字列の範囲
    #[must_use]
    pub fn new_range(&self) -> Range<usize> {
        self.offset..self.offset + self.new.len()
    }

    /// 当てた後のテキストを、当てる前に戻すパッチ
    #[must_use]
    pub fn inverse(&self) -> Self {
        Self {
            offset: self.offset,
            old: self.new.clone(),
            new: self.old.clone(),
            saved: self.saved,
        }
    }

    /// 何も変えないパッチか（置き換える前と後が同じ）
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.old == self.new
    }

    /// 持っている文字列のバイト数（履歴の上限に数えるもの）
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.old.len() + self.new.len()
    }

    /// 当てる前のテキストの位置 `offset`（カーソルなど）が、当てた後のテキストでどこになるか。置き換える範囲の頭と
    /// それより前は動かさず、範囲の終わりとそれより後ろは伸び縮みの分だけずらし、範囲の中は範囲の頭へ寄せる
    #[must_use]
    pub fn map_offset(&self, offset: usize) -> usize {
        let range = self.old_range();
        if offset <= range.start {
            offset
        } else if offset >= range.end {
            offset - range.len() + self.new.len()
        } else {
            range.start
        }
    }

    /// `text` に当てられるか（範囲が中にあり、端が文字の境界で、置き換える所の文字列がパッチと同じ）。
    /// 写すのは範囲の分だけ
    ///
    /// # Errors
    ///
    /// 当てられなければ、そのわけ（[`Self::apply`] と同じ）
    pub fn check<T: TextSource + ?Sized>(&self, text: &T) -> Result<(), PatchError> {
        let range = self.old_range();
        if range.end > text.len() {
            return Err(PatchError::OutOfRange);
        }
        if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
            return Err(PatchError::NotCharBoundary);
        }
        if text.slice(range) == self.old {
            Ok(())
        } else {
            Err(PatchError::Mismatch)
        }
    }

    /// `text` に当てる
    ///
    /// # Errors
    ///
    /// 範囲が `text` の外なら [`PatchError::OutOfRange`]、端が文字の途中なら [`PatchError::NotCharBoundary`]、
    /// 置き換える所の文字列が違えば [`PatchError::Mismatch`]（どれも `text` は変えない）
    pub fn apply(&self, text: &mut String) -> Result<(), PatchError> {
        let range = self.old_range();
        match text.get(range.clone()) {
            Some(found) if found == self.old => {
                text.replace_range(range, &self.new);
                Ok(())
            }
            Some(_) => Err(PatchError::Mismatch),
            None if range.end > text.len() => Err(PatchError::OutOfRange),
            None => Err(PatchError::NotCharBoundary),
        }
    }
}

/// 範囲がテキストの中にあり、向きが正しく、端が文字の境界にあるか
fn check_range<T: TextSource + ?Sized>(text: &T, range: &Range<usize>) -> Result<(), PatchError> {
    if range.start > range.end || range.end > text.len() {
        return Err(PatchError::OutOfRange);
    }
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return Err(PatchError::NotCharBoundary);
    }
    Ok(())
}

/// `text` の `range`（端は文字の境界）と `new` の、先頭から同じ部分のバイト数（文字の途中では切らない）。
/// 範囲は [`COMPARE_BLOCK`] ずつ写して比べ、違った所で止める（範囲の全部は写さない）
fn same_head_in<T: TextSource + ?Sized>(text: &T, range: Range<usize>, new: &str) -> usize {
    let shared = range.len().min(new.len());
    let mut len = 0;
    while len < shared {
        let window = (shared - len).min(COMPARE_BLOCK);
        // 塊の終わりが文字の途中なら、手前の境界まで縮める（次の塊は文字の頭から）
        let start = range.start + len;
        let end = floor_char_boundary(text, start + window);
        if end == start {
            break;
        }
        let block = text.slice(start..end);
        let same = same_head(block.as_bytes(), &new.as_bytes()[len..]);
        len += same;
        if same < block.len() {
            break;
        }
    }
    // `new` の文字の境目なら、範囲でも境目（そこまでは同じバイトで、どちらもそこで文字が終わっている）
    while !new.is_char_boundary(len) {
        len -= 1;
    }
    len
}

/// `text` の `range`（端は文字の境界）と `new` の、末尾から同じ部分のバイト数（`limit` まで。文字の途中では
/// 切らない）。範囲は [`COMPARE_BLOCK`] ずつ後ろから写して比べ、違った所で止める
fn same_tail_in<T: TextSource + ?Sized>(
    text: &T,
    range: Range<usize>,
    new: &str,
    limit: usize,
) -> usize {
    let mut len = 0;
    while len < limit {
        let end = range.end - len;
        let window = (limit - len).min(COMPARE_BLOCK);
        // 塊の頭が文字の途中なら、手前の境界から始める（少し長い。`limit` を越えた分はあとで切る。次の塊の
        // 終わりは文字の頭）
        let block = text.slice(floor_char_boundary(text, end - window)..end);
        let same = same_tail(block.as_bytes(), &new.as_bytes()[..new.len() - len]);
        len += same;
        if block.is_empty() || same < block.len() {
            break;
        }
    }
    let mut len = len.min(limit);
    // 同じ末尾の頭が文字の途中なら、前と後のどちらも文字の途中（その文字の残りのバイトが同じ）
    while !new.is_char_boundary(new.len() - len) {
        len -= 1;
    }
    len
}

/// テキストの状態の番号（[`EditHistory::revision`]）。番号が同じならテキストも同じ（違う番号で同じテキストのことはある）。
/// 既定は、空の履歴の最初のテキストの版。
///
/// 番号は振った順に大きくなる（比べると、どちらの版を先に振ったかが分かる）。元に戻す・やり直すでは前に振った番号に
/// 戻るので、今の版より大きい番号は、やり直すとたどり着く版か、元に戻してから新しく編集して、もうたどり着けない版
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Revision(u64);

/// 変える前のカーソル: 段の最初の編集を記録したときのカーソル（その編集を当てる前のテキストでの行と、行頭からの
/// バイト数）。明示の区切りに預けたものがあれば、そちら（[`EditHistory::set_cursor_before`]）。元に戻す・やり直すの
/// あとにカーソルを置く所を決める（[`CursorTracker`]。Neovim の `uh_cursor`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CursorBefore {
    line: usize,
    column: usize,
}

impl CursorBefore {
    /// `text`（編集を当てる前）の `offset` にあるカーソル（テキストの外なら末尾）
    #[must_use]
    pub fn at<T: TextSource + ?Sized>(text: &T, offset: usize) -> Self {
        let offset = offset.min(text.len());
        let line = text.line_of(offset);
        Self {
            line,
            column: offset - text.line_start(line),
        }
    }

    /// 行（テストが確かめる）
    #[cfg(test)]
    pub(crate) fn line(self) -> usize {
        self.line
    }
}

/// 元に戻した・やり直したあとにカーソルを置く所（[`Replay::applied`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorAfter {
    /// 変える前のカーソル（今のテキストのオフセット。列は行の長さまでに丸め、文字の途中なら頭へ）
    At(usize),
    /// この行の、保ちたい列（Vim の `curswant`。列を決めるのは Vim）
    OnLine(usize),
    /// 行を変えていない（変えたのが、行に数えない終わりの改行だけ。保存で足した改行など）ので、元に戻す前のカーソルの
    /// まま（今のテキストのオフセット）
    Unmoved(usize),
}

/// 改行で終わるテキストの後ろの空の行（終わりの空の行）を、元に戻した・やり直したカーソルを決めるときに行に数えるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyLastLine {
    /// 数えない: 最後の改行は最後の行の終わりの印（ファイルから開いただけのテキスト。Vim を使わないときも）。
    /// その改行を足す・消すだけのパッチは、行を変えないものとして見る
    Uncounted,
    /// 数える（Vim が行として覚えている: カーソルが乗った・Vim の編集で足した）
    Counted,
}

/// 元に戻す・やり直すのパッチを当てながら、カーソルを置く所を追う（Neovim の `u_undoredo` と同じきまり）。
///
/// 元に戻したなら、変える前のカーソルへ、行も列もそのまま置く（その行があれば。Neovim 0.13 から）。ただし、
/// 下のきまりでどのかたまりも見なかった（行を変えていない）なら、元に戻す前のカーソルのまま。
///
/// やり直したなら、パッチごとに、変わる行のかたまり（最初の行 f と、当てたあとの行数 n。前と後で同じ頭と末尾の行は数えない）を
/// 当てる順に見る。変える前のカーソルの行が、段が保存した行（[`SavedLines`]。変わった行だけなら変わる行のかたまり、
/// 範囲の全部ならパッチの範囲にかかる行）か、その上下 1 行の中なら、変える前のカーソルに決める。
/// 外れていれば変わった最初の行（行が消えただけのかたまりは、最後のかたまりで、まだ何も決めていないときだけ）。
/// 決めた行より下から保存した行は見ない。決めた行が変える前のカーソルの 1 つ下なら 1 つ上にし、変える前のカーソルの行に
/// なれば変える前のカーソルへ、ならなければその行の保ちたい列へ置く。
///
/// `:m` を 1 つにした置き換え（[`SavedLines::MovedUp`] `MovedDown`）は、やり直すとき、Neovim が保存する 2 つの段
/// （移した先に足す段と、元の行を消す段）として見る（`before_patch` の中の `before_move`）。
///
/// 終わりの空の行を行に数えないなら（[`EmptyLastLine::Uncounted`]）、その行だけを変えるかたまり（終わりの改行を足した・
/// 消しただけ）は見ない（Neovim の行は改行で終わり、終わりの改行は行でない）。どのかたまりでも決まらなければ、元に戻す前の
/// カーソルのまま（[`CursorAfter::Unmoved`]）
#[derive(Debug, Clone)]
pub struct CursorTracker {
    direction: Direction,
    remembered: CursorBefore,
    /// 置く行（まだ何も決めていなければ、元に戻す前のカーソルの行）
    line: usize,
    /// 決めた行。これより下のかたまりは見ない（まだ決めていなければ `None`）
    limit: Option<usize>,
    /// まだ見ていないパッチの数
    remaining: usize,
    /// 元に戻す前のカーソル（当てたパッチの分だけずらす）
    cursor: usize,
    empty_last_line: EmptyLastLine,
}

impl CursorTracker {
    /// パッチ `patch` を `text`（当てる前）に当てる前に呼ぶ（[`Replay::patches`] の順に、全部のパッチで）
    fn before_patch<T: TextSource + ?Sized>(&mut self, patch: &TextPatch, text: &T) {
        self.remaining = self.remaining.saturating_sub(1);
        self.cursor = patch.map_offset(self.cursor);
        if patch.is_noop() {
            return;
        }
        if self.direction == Direction::Redo
            && let Some(steps) = MoveSteps::of(patch.saved, text.line_of(patch.offset))
        {
            self.before_move(steps);
            return;
        }
        let (first, lines) = changed_lines(patch, text);
        // 段が保存した行（Neovim の `u_save` の範囲。範囲の全部なら、変わらない頭と末尾の行も）
        let (top, size) = match patch.saved {
            SavedLines::Changed => (first, lines),
            SavedLines::Range | SavedLines::MovedUp { .. } | SavedLines::MovedDown { .. } => (
                text.line_of(patch.offset),
                patch.new.matches('\n').count() + 1,
            ),
        };
        if self.limit.is_some_and(|limit| top >= limit)
            || (self.empty_last_line == EmptyLastLine::Uncounted
                && only_the_empty_last_line(patch, text, first))
        {
            return;
        }
        let remembered = self.remembered.line;
        if top <= remembered + 1 && remembered <= top + size {
            self.line = remembered;
            self.limit = Some(remembered);
        } else if lines > 0 || (self.remaining == 0 && self.limit.is_none()) {
            self.line = first;
            self.limit = Some(first);
        }
    }

    /// `:m` を 1 つにした置き換えを、Neovim が保存する 2 つの段（足す段・消す段の順）としてやり直す。どちらかの段の
    /// 保存した行かその上下 1 行の中に、変える前のカーソルの行があれば、そこに決める（Neovim は、足す段で変わった
    /// 最初の行に決めたあとでも、消す段でこれを見る）。なければ、足す段で変わった最初の行（足した最初の行。消す段で
    /// 上の行が消えても、ずらさない）
    fn before_move(&mut self, steps: MoveSteps) {
        let remembered = self.remembered.line;
        // ほかのパッチで決めた行より下から保存した段は見ない（[`Self::before_patch`] と同じ）
        let seen = |top: usize| self.limit.is_none_or(|limit| top < limit);
        let near = |top: usize, size: usize| top <= remembered + 1 && remembered <= top + size;
        if (seen(steps.added) && near(steps.added, steps.moved))
            || (seen(steps.removed) && near(steps.removed, 0))
        {
            self.line = remembered;
            self.limit = Some(remembered);
        } else if seen(steps.added) {
            self.line = steps.added;
            self.limit = Some(steps.added);
        }
    }

    /// 全部のパッチを当てたあとのテキスト `text` で、カーソルを置く所
    #[must_use]
    fn finish<T: TextSource + ?Sized>(self, text: &T) -> CursorAfter {
        if self.limit.is_none() {
            return CursorAfter::Unmoved(self.cursor.min(text.len()));
        }
        let count = text.line_count();
        let remembered = self.remembered;
        if self.direction == Direction::Undo && remembered.line < count {
            return CursorAfter::At(remembered.on(text));
        }
        // 改行で終わるテキストの後ろの空の行は、行に数えない（Neovim の行は、どれも改行で終わる）
        let last = if count > 1 && text.line_start(count - 1) == text.len() {
            count - 2
        } else {
            count - 1
        };
        let mut line = self.line.min(last);
        if line > 0 && remembered.line + 1 == line {
            line -= 1;
        }
        if line != remembered.line {
            return CursorAfter::OnLine(line);
        }
        CursorAfter::At(remembered.on(text))
    }
}

impl CursorBefore {
    /// `text`（行 `line` があること）での所: 列は行の長さまでに丸め、文字の途中なら頭へ
    fn on<T: TextSource + ?Sized>(self, text: &T) -> usize {
        let start = text.line_start(self.line);
        let mut at = start + self.column.min(line_end(text, self.line) - start);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }
}

/// `:m` を 1 つにした置き換え（[`SavedLines::MovedUp`] `MovedDown`）を、Neovim の `do_move` が保存する 2 つの段に
/// したもの。段の行は、その段を当てる前のテキストで、保存した最初の行（Neovim の `ue_top` と同じ数）
#[derive(Debug, Clone, Copy)]
struct MoveSteps {
    /// 移した先に足す段（先に当てる）。当てたあとは、動かした行の数だけ行がある
    added: usize,
    /// 元の行を消す段（足す段のあとのテキストで）。当てたあとは行がない
    removed: usize,
    /// 動かした行の数
    moved: usize,
}

impl MoveSteps {
    /// `saved` が `:m` なら、置き換えの範囲の最初の行が `first` のときの 2 つの段
    fn of(saved: SavedLines, first: usize) -> Option<Self> {
        match saved {
            // 飛び越える行の上に足し、足したあとの元の行を消す
            SavedLines::MovedUp { moved, skipped } => Some(Self {
                added: first,
                removed: first + skipped + moved,
                moved,
            }),
            // 飛び越える行の下に足し、元の行を消す
            SavedLines::MovedDown { moved, skipped } => Some(Self {
                added: first + moved + skipped,
                removed: first,
                moved,
            }),
            SavedLines::Changed | SavedLines::Range => None,
        }
    }
}

/// 段を当てる向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Undo,
    Redo,
}

/// `text`（当てる前）に `patch` を当てると変わる行のかたまり（`first` から）が、改行で終わるテキストの後ろの空の行
/// だけにあるか（終わりの改行を足した・消しただけ）: 当てる前と後のどちらでも、`first` が、終わりの空の行を数えない
/// 行の数より後ろで、その行の数が変わらない（`abc` と空の行の、空の行を消す `Gdd` は、終わりの改行の後ろを消したように
/// 見えるが、中身の行が 1 つ減る）
fn only_the_empty_last_line<T: TextSource + ?Sized>(
    patch: &TextPatch,
    text: &T,
    first: usize,
) -> bool {
    let range = patch.old_range();
    let newlines = |text: &str| text.matches('\n').count();
    let before = text.line_count();
    let after = before + newlines(&patch.new) - newlines(&patch.old);
    let ended = before > 1 && text.line_start(before - 1) == text.len();
    // 当てた後のテキストの最後の文字が改行か（パッチが終わりまで届かなければ、当てる前と同じ）
    let ends = if range.end < text.len() {
        ended
    } else if patch.new.is_empty() {
        range.start > 0 && text.line_start(text.line_of(range.start)) == range.start
    } else {
        patch.new.ends_with('\n')
    };
    let lines_before = before - usize::from(ended);
    let lines_after = after - usize::from(ends);
    lines_before == lines_after && first >= lines_before
}

/// 行 `line` の終わり（改行の前）
fn line_end<T: TextSource + ?Sized>(text: &T, line: usize) -> usize {
    if line + 1 < text.line_count() {
        text.line_start(line + 1) - 1
    } else {
        text.len()
    }
}

/// 行のかたまりの 1 行: パッチの文字列を改行で分けた 1 つ（`piece`）に、パッチの前の行の頭（最初の行だけ）と、
/// パッチの後ろの行の残り（最後の行だけ）を付けたもの
#[derive(Clone, Copy)]
struct BlockLine<'a> {
    head: bool,
    piece: &'a str,
    tail: bool,
}

impl<'a> BlockLine<'a> {
    fn of(pieces: &[&'a str], index: usize) -> Self {
        Self {
            head: index == 0,
            piece: pieces[index],
            tail: index + 1 == pieces.len(),
        }
    }
}

/// `text`（当てる前）に `patch` を当てると変わる行のかたまり: 最初の行と、当てたあとの行数。前と後で同じ頭と末尾の
/// 行は数えない。
///
/// 行の頭（パッチより前）と残り（パッチより後ろ）は、比べる 2 行の両方にあれば同じなので読まない。片方にだけあれば、
/// 長さが同じときだけ、もう片方のパッチの文字列の長さまで読んで比べる（長い 1 行の全部は読まない）
fn changed_lines<T: TextSource + ?Sized>(patch: &TextPatch, text: &T) -> (usize, usize) {
    let range = patch.old_range();
    let first = text.line_of(range.start);
    let head = text.line_start(first)..range.start;
    let tail = range.end..line_end(text, text.line_of(range.end));
    let old: Vec<&str> = patch.old.split('\n').collect();
    let new: Vec<&str> = patch.new.split('\n').collect();
    let same = |a: BlockLine<'_>, b: BlockLine<'_>| {
        let len = |line: BlockLine<'_>| {
            usize::from(line.head) * head.len()
                + line.piece.len()
                + usize::from(line.tail) * tail.len()
        };
        if len(a) != len(b) {
            return false;
        }
        let bytes = |line: BlockLine<'_>, other: BlockLine<'_>| {
            let mut bytes = String::new();
            if line.head && !other.head {
                bytes.push_str(&text.slice(head.clone()));
            }
            bytes.push_str(line.piece);
            if line.tail && !other.tail {
                bytes.push_str(&text.slice(tail.clone()));
            }
            bytes
        };
        bytes(a, b) == bytes(b, a)
    };
    let shared = old.len().min(new.len());
    let above = (0..shared)
        .take_while(|&index| same(BlockLine::of(&old, index), BlockLine::of(&new, index)))
        .count();
    let below = (0..shared - above)
        .take_while(|&back| {
            same(
                BlockLine::of(&old, old.len() - 1 - back),
                BlockLine::of(&new, new.len() - 1 - back),
            )
        })
        .count();
    (first + above, new.len() - above - below)
}

/// 元に戻す・やり直すで当てるパッチの列（当てる順）と、その段の変える前のカーソル
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    direction: Direction,
    patches: Vec<TextPatch>,
    cursor: CursorBefore,
    /// 段が覚えていた置いたカーソル
    placed: Option<PlacedSwap>,
}

/// 元に戻す・やり直すで入れ替える置いたカーソルの組: 当てる前に `expected` なら、当てたあとは `restored` にする
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlacedSwap {
    expected: Arc<[usize]>,
    restored: Arc<[usize]>,
}

impl Replay {
    /// 当てたあとの置いたカーソル。`current`（当てる前の置いたカーソル）が、段が覚えていた当てる前の側の組と同じ
    /// ときだけ、反対側の組を返す（元に戻すなら段の前の組、やり直すなら後の組）。違えば `None`: 段のあとで
    /// 置いたり外したりしたので、置いたカーソルは当てた編集に追従させるだけにする
    #[must_use]
    pub fn restored_placed(&self, current: &[usize]) -> Option<&[usize]> {
        let swap = self.placed.as_ref()?;
        (*swap.expected == *current).then_some(&*swap.restored)
    }

    /// 当てるパッチ（当てる順）
    #[must_use]
    pub fn patches(&self) -> &[TextPatch] {
        &self.patches
    }

    /// 段の変える前のカーソル（テストが確かめる）
    #[cfg(test)]
    pub(crate) fn cursor(&self) -> CursorBefore {
        self.cursor
    }

    /// `text` の写しに全部のパッチを順に当て、当てたあとのテキストと、カーソルを置く所を返す。`cursor` は元に戻す前の
    /// カーソル、`empty_last_line` は終わりの空の行を行に数えるか。パッチごとに、確かめ（[`TextPatch::check`]）、
    /// カーソルの追い方（[`CursorTracker`]）に当てる前のテキストを見せ、当てる。
    ///
    /// 元に戻す・やり直すの 1 段を当てるのは、どこもこの関数（タブの画面・画面のないエディタ・`.` とマクロの中の `u`）。
    /// 写しを返すので、途中のパッチが当たらなくても、テキストが半分だけ変わることはない。当たらなかったときの扱い
    /// （履歴を捨てるか、失敗を返すか）は呼ぶ側が決める
    ///
    /// # Errors
    ///
    /// 当てられないパッチがあれば、そのわけ（[`TextPatch::check`]。`text` は変わらない）
    pub fn applied<T: EditableText + Clone>(
        &self,
        text: &T,
        cursor: usize,
        empty_last_line: EmptyLastLine,
    ) -> Result<(T, CursorAfter), PatchError> {
        let mut after = text.clone();
        let mut tracker = self.cursor_tracker(text, cursor, empty_last_line);
        for patch in &self.patches {
            patch.check(&after)?;
            tracker.before_patch(patch, &after);
            after.replace(patch.old_range(), patch.new_text());
        }
        let landing = tracker.finish(&after);
        Ok((after, landing))
    }

    /// パッチを当てながらカーソルを置く所を追う係。`cursor` は元に戻す前のカーソル（`text` は元に戻す前のテキスト）、
    /// `empty_last_line` は終わりの空の行を行に数えるか
    #[must_use]
    fn cursor_tracker<T: TextSource + ?Sized>(
        &self,
        text: &T,
        cursor: usize,
        empty_last_line: EmptyLastLine,
    ) -> CursorTracker {
        let cursor = cursor.min(text.len());
        CursorTracker {
            direction: self.direction,
            remembered: self.cursor,
            line: text.line_of(cursor),
            limit: None,
            remaining: self.patches.len(),
            cursor,
            empty_last_line,
        }
    }

    /// 当てた後のテキストで、変更の始まり（Vim を使わずに元に戻す・やり直すときにカーソルを置く所）: 何かを変える
    /// パッチの頭のうち、いちばん前。前と後で頭の文字が同じパッチ（`cat` を `cow` に）も、その文字を飛ばさずに
    /// パッチの頭（zz が当てた置き換えは [`TextPatch::replacing`] で、頼んだ所から記録する）。段の中で書いてから
    /// 元に戻した所があると、本当に違う所より手前になることがある。何も変えないなら `None`。Vim で動かすときの
    /// 置く所は [`Self::applied`]（Neovim と同じきまり）
    #[must_use]
    pub fn change_start(&self) -> Option<usize> {
        self.patches
            .iter()
            .filter(|patch| !patch.is_noop())
            .map(TextPatch::offset)
            .min()
    }

    /// `text` に順に当てる
    ///
    /// # Errors
    ///
    /// 当てられないパッチがあれば、そのわけ（[`TextPatch::apply`]）。そこまでのパッチは当てたまま
    pub fn apply(&self, text: &mut String) -> Result<(), PatchError> {
        self.patches.iter().try_for_each(|patch| patch.apply(text))
    }
}

/// 打鍵 1 回の形（区切りの外の編集を自動でつなぐときに見る）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinKind {
    /// 1 文字を打った（改行を除く）
    Typing,
    /// 1 文字を前へ消した（Backspace）
    Backspace,
    /// 1 文字を後ろへ消した（Delete）
    DeleteForward,
}

/// 打鍵の自動結合の規則: 区切りの外で続けて起きた編集 `next` を、直前の編集 `previous` につなぐなら、その打鍵の形。
/// つながないなら `None`。
///
/// `previous` は、つないできた段の最後の編集（つないだ打鍵は、カーソルごとに 1 つのパッチにまとめてある）。
/// 1 回の編集はカーソルの数だけのパッチ（当てた順。後ろの位置から）で、カーソルの数が同じで、どのカーソルでも
/// 次のどれか同じ形のときだけつなぐ:
///
/// - 打つ: 前の編集が挿入（改行を含まない）で、その終わりに 1 文字（改行を除く）を入れた。
///   ただし、空白の後に空白でない文字を打ったら、語の始まりとして切る
/// - Backspace: 前の編集が削除で、その位置の直前の 1 文字を消した
/// - Delete: 前の編集が削除で、同じ位置から 1 文字を消した
///
/// ほかは切る: 改行・まとめて入った文字（貼り付け・日本語入力の確定・括弧の自動の閉じ）・選択の置き換え・
/// 離れた位置・カーソルの数が変わった
#[must_use]
pub fn joins(previous: &[TextPatch], next: &[TextPatch]) -> Option<JoinKind> {
    let kind = continued_join(previous, next)?;
    let starts_word = |(before, after): (&TextPatch, &TextPatch)| {
        before.new.ends_with(char::is_whitespace) && !after.new.starts_with(char::is_whitespace)
    };
    if kind == JoinKind::Typing && previous.iter().zip(next).any(starts_word) {
        return None;
    }
    Some(kind)
}

/// どのカーソルでも同じ形の打鍵でつながるなら、その形（[`joins`] の空白の規則は見ない。区切りの中で
/// パッチをまとめるときにも使う）
fn continued_join(previous: &[TextPatch], next: &[TextPatch]) -> Option<JoinKind> {
    if previous.is_empty()
        || previous.len() != next.len()
        || !back_to_front(previous)
        || !back_to_front(next)
    {
        return None;
    }
    let mut found = None;
    for ((before, shift), after) in previous.iter().zip(shifts(previous)).zip(next) {
        let kind = join_after(before, shift, after)?;
        if found.is_some_and(|found| found != kind) {
            return None;
        }
        found = Some(kind);
    }
    found
}

/// 1 回の編集のパッチが、後ろの位置から順に並び、重ならない（あとのパッチは、前のパッチの範囲より前にある）
fn back_to_front(edit: &[TextPatch]) -> bool {
    edit.windows(2)
        .all(|pair| pair[1].offset + pair[1].old.len() <= pair[0].offset)
}

/// 1 回の編集の、パッチごとのずれ: そのパッチより後に当てた（前の位置の）パッチで、そのパッチの所が何バイトずれたか
fn shifts(edit: &[TextPatch]) -> Vec<isize> {
    let mut shifts = vec![0; edit.len()];
    let mut shift = 0isize;
    for (index, patch) in edit.iter().enumerate().rev() {
        shifts[index] = shift;
        shift += signed(patch.new.len()) - signed(patch.old.len());
    }
    shifts
}

fn signed(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

/// 前のパッチ `before`（今のテキストでは `shift` バイトずれた所にある）に、続くパッチ `after` が打鍵としてつながるなら、その形
fn join_after(before: &TextPatch, shift: isize, after: &TextPatch) -> Option<JoinKind> {
    let start = before.offset.checked_add_signed(shift)?;
    let typed = after.old.is_empty() && is_one_char(&after.new) && !has_newline(&after.new);
    let erased = after.new.is_empty() && is_one_char(&after.old);
    if typed && before.old.is_empty() && !before.new.is_empty() && !has_newline(&before.new) {
        return (after.offset == start + before.new.len()).then_some(JoinKind::Typing);
    }
    if erased && before.new.is_empty() && !before.old.is_empty() {
        if after.offset + after.old.len() == start {
            return Some(JoinKind::Backspace);
        }
        if after.offset == start {
            return Some(JoinKind::DeleteForward);
        }
    }
    None
}

fn is_one_char(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some() && chars.next().is_none()
}

fn has_newline(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

/// つないだ打鍵 `next` を、前の編集 `previous` のパッチにまとめる（[`continued_join`] が `kind` を返した組）
fn merge(previous: &mut [TextPatch], next: &[TextPatch], kind: JoinKind) {
    for (before, after) in previous.iter_mut().zip(next) {
        match kind {
            JoinKind::Typing => before.new.push_str(&after.new),
            // 直前の文字を消した: 前の削除の範囲を前へ広げる
            JoinKind::Backspace => {
                before.offset -= after.old.len();
                before.old.insert_str(0, &after.old);
            }
            JoinKind::DeleteForward => before.old.push_str(&after.old),
        }
    }
}

/// 区切りの外でつないでいる打鍵の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    /// 打っている
    Typing,
    /// 1 回だけ消した（前へか後ろへかはまだ決まらない）
    Erasing,
    /// 前へ消している
    Backspace,
    /// 後ろへ消している
    DeleteForward,
}

impl Run {
    /// 新しい段を始めた編集が、打鍵としてつなげるものなら、その形
    fn opening(edit: &[TextPatch]) -> Option<Self> {
        let typed = |patch: &TextPatch| {
            patch.old.is_empty() && is_one_char(&patch.new) && !has_newline(&patch.new)
        };
        let erased = |patch: &TextPatch| patch.new.is_empty() && is_one_char(&patch.old);
        if edit.iter().all(typed) {
            Some(Self::Typing)
        } else if edit.iter().all(erased) {
            Some(Self::Erasing)
        } else {
            None
        }
    }

    /// この形でつないできた段に、`kind` の打鍵を続けられるか（消す向きは途中で変えない）
    fn accepts(self, kind: JoinKind) -> bool {
        matches!(
            (self, kind),
            (Self::Typing, JoinKind::Typing)
                | (Self::Erasing | Self::Backspace, JoinKind::Backspace)
                | (Self::Erasing | Self::DeleteForward, JoinKind::DeleteForward)
        )
    }

    fn after(kind: JoinKind) -> Self {
        match kind {
            JoinKind::Typing => Self::Typing,
            JoinKind::Backspace => Self::Backspace,
            JoinKind::DeleteForward => Self::DeleteForward,
        }
    }
}

/// 次の編集をどこに足すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tail {
    /// 次の編集は新しい段にする
    Sealed,
    /// 最後の段は、区切りの外でつないできた打鍵
    Run(Run),
    /// 明示の区切りが `depth`（1 以上）重に開いている。`step` は、区切りの段を始めたか
    Group { depth: usize, step: GroupStep },
}

/// 明示の区切りの段を始めたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupStep {
    /// まだ始めていない。`opened_at` は、段を始める前に預けた変える前のカーソル
    /// （[`EditHistory::set_cursor_before`]）か、区切りの中で何も変えない編集をしたときの、最初のそのカーソル
    /// （[`EditHistory::record_edit`]）
    NotStarted { opened_at: Option<CursorBefore> },
    /// 始めた（最後の段がその区切りの段）
    Started,
}

/// 履歴の 1 段（元に戻す 1 回で戻るまとまり）
#[derive(Debug, Clone)]
struct Step {
    /// 当てた順のパッチ
    patches: Vec<TextPatch>,
    /// 最後の編集のパッチの数（`patches` の後ろから数える）。次の打鍵をつなぐか比べる相手
    last_edit: usize,
    /// この段を当てる前の版
    before: Revision,
    /// この段を当てた後の版
    after: Revision,
    /// 持っている文字列のバイト数
    bytes: usize,
    /// 変える前のカーソル（この段を始めた編集のもの）
    cursor: CursorBefore,
    /// 前後の置いたカーソル（段を始める前に預けたときだけ。[`EditHistory::set_placed_before`]）
    placed: Option<PlacedAround>,
}

/// 段の前後の置いたカーソル（Vim の、主のカーソルのほかの編集の場所）。どちらも、そのときのテキストのバイト位置の
/// 昇順。元に戻したらテキストは段の前に戻るので、前の組の位置はそのまま使える（やり直したときの後の組も同じ）
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlacedAround {
    before: Arc<[usize]>,
    after: Arc<[usize]>,
}

impl Step {
    fn new(
        edit: Vec<TextPatch>,
        before: Revision,
        after: Revision,
        cursor: CursorBefore,
        placed: Option<Arc<[usize]>>,
    ) -> Self {
        Self {
            last_edit: edit.len(),
            bytes: edit.iter().map(TextPatch::bytes).sum(),
            patches: edit,
            before,
            after,
            cursor,
            placed: placed.map(|before| PlacedAround {
                after: before.clone(),
                before,
            }),
        }
    }

    fn last_edit(&self) -> &[TextPatch] {
        &self.patches[self.patches.len() - self.last_edit..]
    }
}

/// 元に戻す・やり直すの履歴。使い方はモジュールの説明
#[derive(Debug, Clone)]
pub struct EditHistory {
    /// 元に戻せる段（古い順）
    undo: VecDeque<Step>,
    /// やり直せる段（最後が次にやり直すもの）
    redo: Vec<Step>,
    /// 今のテキストの版
    revision: Revision,
    /// 最後に振った版の番号
    issued: u64,
    /// 次の編集をどこに足すか
    tail: Tail,
    /// 明示の区切りの、まだ始まっていない段に預けた、変える前の置いたカーソル（[`Self::set_placed_before`]）
    placed_before: Option<Arc<[usize]>>,
    /// 段が持つ文字列のバイト数の合計（元に戻せる段とやり直せる段）
    bytes: usize,
    /// バイト数の上限
    limit: usize,
}

impl Default for EditHistory {
    fn default() -> Self {
        Self::new()
    }
}

/// 編集を今の段のどこに足すか
enum Placement {
    /// 最後の編集のパッチにまとめる
    Merge(JoinKind),
    /// 最後の段に、別の編集として足す（開いている区切りの段）
    Append,
    /// 新しい段にする
    NewStep,
}

impl EditHistory {
    /// 空の履歴（上限は [`MAX_HISTORY_BYTES`]）
    #[must_use]
    pub fn new() -> Self {
        Self::with_limit(MAX_HISTORY_BYTES)
    }

    /// 段が持つ文字列のバイト数の上限を `limit` にした、空の履歴
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            revision: Revision::default(),
            issued: 0,
            tail: Tail::Sealed,
            placed_before: None,
            bytes: 0,
            limit,
        }
    }

    /// 今のテキストの版
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// やり直せる段があるか
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// 元に戻せる段の数
    #[must_use]
    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }

    /// やり直せる段の数
    #[must_use]
    pub fn redo_steps(&self) -> usize {
        self.redo.len()
    }

    /// 段が持つ文字列のバイト数の合計
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// 明示の区切りが開いているか
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.tail, Tail::Group { .. })
    }

    /// 明示の区切りを開く。[`Self::end_group`] で閉じるまでの編集は 1 段になる（前の段にはつながない）。
    /// 入れ子にでき、いちばん外が閉じたところで段が閉じる
    pub fn begin_group(&mut self) {
        self.tail = match self.tail {
            Tail::Group { depth, step } => Tail::Group {
                depth: depth + 1,
                step,
            },
            Tail::Sealed | Tail::Run(_) => {
                self.placed_before = None;
                Tail::Group {
                    depth: 1,
                    step: GroupStep::NotStarted { opened_at: None },
                }
            }
        };
    }

    /// 明示の区切りを閉じる。開いていなければ何もしない。閉じた段には、あとの編集をつながない
    pub fn end_group(&mut self) {
        self.tail = match self.tail {
            Tail::Group { depth, step } if depth > 1 => Tail::Group {
                depth: depth - 1,
                step,
            },
            Tail::Group { .. } => {
                self.placed_before = None;
                Tail::Sealed
            }
            other => other,
        };
    }

    /// 次の編集を新しい段にする（打鍵のつながりを切る）。明示の区切りの中では何もしない
    pub fn seal(&mut self) {
        if let Tail::Run(_) = self.tail {
            self.tail = Tail::Sealed;
        }
    }

    /// 次の編集を新しい段にする。明示の区切りが開いていれば、開いたまま区切りの中で新しい段にする（Vim の
    /// Insert モードでカーソルを動かした。Neovim と同じく、動く前と後の入力は別の段）。区切りの段がまだ始まって
    /// いなければ、預けた変える前のカーソル（[`Self::set_cursor_before`]）は残す（まだ何も変えていない）
    pub fn cut(&mut self) {
        if !matches!(
            self.tail,
            Tail::Group {
                step: GroupStep::NotStarted { .. },
                ..
            }
        ) {
            self.tail = self.restarted();
        }
    }

    /// 明示の区切りが開いていて、区切りの段がまだ始まっていなければ、次に始める段の変える前のカーソルを `cursor`
    /// にする（Vim がコマンドを打ち始めた所。[`Self::record_edit`] の `cursor` より先に使う）。ほかのときは何もしない
    pub fn set_cursor_before(&mut self, cursor: CursorBefore) {
        if let Tail::Group {
            step: GroupStep::NotStarted { opened_at },
            ..
        } = &mut self.tail
        {
            *opened_at = Some(cursor);
        }
    }

    /// 明示の区切りが開いていて、区切りの段がまだ始まっていなければ、次に始める段の変える前の置いたカーソルを
    /// `placed`（今のテキストのバイト位置の昇順）にする（Vim がコマンドを打ち始めたときの組）。空なら、前に預けた
    /// 組を捨てる（段は置いたカーソルを覚えない。外したカーソルを元に戻すで戻さない）。ほかのときは何もしない
    pub fn set_placed_before(&mut self, placed: &[usize]) {
        if matches!(
            self.tail,
            Tail::Group {
                step: GroupStep::NotStarted { .. },
                ..
            }
        ) {
            self.placed_before = (!placed.is_empty()).then(|| Arc::from(placed));
        }
    }

    /// 明示の区切りの段を始めていて、その段が変える前の置いたカーソルを覚えていれば、変えた後の置いたカーソルを
    /// `placed`（今のテキストのバイト位置の昇順）にする（Vim が、キーの依頼を当て終えたときの組）。ほかのときは
    /// 何もしない
    pub fn set_placed_after(&mut self, placed: &[usize]) {
        if let (
            Tail::Group {
                step: GroupStep::Started,
                ..
            },
            Some(Step {
                placed: Some(around),
                ..
            }),
        ) = (self.tail, self.undo.back_mut())
            && *around.after != *placed
        {
            around.after = Arc::from(placed);
        }
    }

    /// 何も変えない変更をした: やり直せる段を捨て、打鍵のつながりを切る（Neovim は何も変えなくても段を作り、
    /// やり直せる段を捨てる。何も変えない段は作らない: [`Self::record_edit`]）
    pub fn drop_redo(&mut self) {
        for step in self.redo.drain(..) {
            self.bytes -= step.bytes;
        }
        self.seal();
    }

    /// 1 か所の編集を記録する（[`Self::record_edit`]）
    pub fn record(&mut self, patch: TextPatch, cursor: CursorBefore) {
        self.record_edit(vec![patch], cursor);
    }

    /// 1 回の編集（カーソルの数だけのパッチ。当てた順）を記録する。明示の区切りが開いていればその段に足し、
    /// 開いていなければ、打鍵の自動結合の規則（[`joins`]）でつながれば前の段に、つながらなければ新しい段にする。
    /// やり直せる段は捨てる。何も変えない編集は記録せず、打鍵のつながりを切る。
    ///
    /// `cursor` は、その編集を当てる直前のカーソル（主のカーソル）。新しい段を始めた編集のものだけを段に残す
    /// （Neovim と同じく、段の最初の変更のときのカーソル）。ただし明示の区切りの中で、段を始める前に変える前の
    /// カーソルを預けていたら（[`Self::set_cursor_before`]）それ、何も変えない編集をしていたら、最初のそのカーソル
    /// （Neovim は変える前に段を始める: 字下げだけの行の `cc` は何も変えないが、そのあと抜けて字下げを消しても、
    /// 打っても、段は `cc` のカーソルから）
    pub fn record_edit(&mut self, patches: Vec<TextPatch>, cursor: CursorBefore) {
        let edit: Vec<TextPatch> = patches
            .into_iter()
            .filter(|patch| !patch.is_noop())
            .collect();
        if edit.is_empty() {
            if let Tail::Group {
                step:
                    GroupStep::NotStarted {
                        opened_at: opened_at @ None,
                    },
                ..
            } = &mut self.tail
            {
                *opened_at = Some(cursor);
            }
            self.seal();
            return;
        }
        let cursor = match self.tail {
            Tail::Group {
                step:
                    GroupStep::NotStarted {
                        opened_at: Some(opened_at),
                    },
                ..
            } => opened_at,
            _ => cursor,
        };
        let placed = if matches!(
            self.tail,
            Tail::Group {
                step: GroupStep::NotStarted { .. },
                ..
            }
        ) {
            self.placed_before.take()
        } else {
            None
        };
        for step in self.redo.drain(..) {
            self.bytes -= step.bytes;
        }
        let before = self.revision;
        let after = self.issue();
        let added: usize = edit.iter().map(TextPatch::bytes).sum();
        let placement = self.placement(&edit);
        self.tail = match (self.tail, &placement) {
            (Tail::Group { depth, .. }, _) => Tail::Group {
                depth,
                step: GroupStep::Started,
            },
            (_, Placement::Merge(kind)) => Tail::Run(Run::after(*kind)),
            _ => Run::opening(&edit).map_or(Tail::Sealed, Tail::Run),
        };
        match (placement, self.undo.back_mut()) {
            (Placement::Merge(kind), Some(step)) => {
                let start = step.patches.len() - step.last_edit;
                merge(&mut step.patches[start..], &edit, kind);
                step.after = after;
                step.bytes += added;
            }
            (Placement::Append, Some(step)) => {
                step.last_edit = edit.len();
                step.patches.extend(edit);
                step.after = after;
                step.bytes += added;
            }
            _ => self
                .undo
                .push_back(Step::new(edit, before, after, cursor, placed)),
        }
        self.revision = after;
        self.bytes += added;
        self.trim();
    }

    /// 編集 `edit` を足す所
    fn placement(&self, edit: &[TextPatch]) -> Placement {
        let last = self.undo.back().map(Step::last_edit);
        match (self.tail, last) {
            (
                Tail::Group {
                    step: GroupStep::Started,
                    ..
                },
                Some(last),
            ) => continued_join(last, edit).map_or(Placement::Append, Placement::Merge),
            (Tail::Run(run), Some(last)) => joins(last, edit)
                .filter(|kind| run.accepts(*kind))
                .map_or(Placement::NewStep, Placement::Merge),
            _ => Placement::NewStep,
        }
    }

    /// 上限を超えていれば、古い段から捨てる（いちばん新しい段は残す）
    fn trim(&mut self) {
        while self.bytes > self.limit && self.undo.len() > 1 {
            if let Some(step) = self.undo.pop_front() {
                self.bytes -= step.bytes;
            }
        }
    }

    /// 新しい版の番号
    fn issue(&mut self) -> Revision {
        self.issued += 1;
        Revision(self.issued)
    }

    /// 最後の段を元に戻す。当てるパッチの列を返す（戻す段がなければ `None`）。
    ///
    /// 明示の区切りが開いていれば、区切りは開いたまま「この区切りの段はまだ始まっていない」に戻る: 区切りの中で
    /// それまでにした変更があればそれを戻し、なければ前の段を戻す。そのあとの区切りの中の編集は、新しい 1 段になる
    /// （Neovim の `:norm` やマクロ・Insert モードの `Ctrl-O` の中の `u` と同じ）
    pub fn undo(&mut self) -> Option<Replay> {
        self.tail = self.restarted();
        self.placed_before = None;
        let step = self.undo.pop_back()?;
        self.revision = step.before;
        let patches = step.patches.iter().rev().map(TextPatch::inverse).collect();
        let cursor = step.cursor;
        let placed = step.placed.clone().map(|around| PlacedSwap {
            expected: around.after,
            restored: around.before,
        });
        self.redo.push(step);
        Some(Replay {
            direction: Direction::Undo,
            patches,
            cursor,
            placed,
        })
    }

    /// 最後に元に戻した段をやり直す。当てるパッチの列を返す（やり直す段がなければ `None`）。
    /// 明示の区切りが開いていれば、[`Self::undo`] と同じく開いたまま、あとの編集を新しい段にする
    pub fn redo(&mut self) -> Option<Replay> {
        self.tail = self.restarted();
        self.placed_before = None;
        let step = self.redo.pop()?;
        self.revision = step.after;
        let patches = step.patches.clone();
        let cursor = step.cursor;
        let placed = step.placed.clone().map(|around| PlacedSwap {
            expected: around.before,
            restored: around.after,
        });
        self.undo.push_back(step);
        Some(Replay {
            direction: Direction::Redo,
            patches,
            cursor,
            placed,
        })
    }

    /// 履歴を捨てる（テキストを履歴の外で置き換えたとき）。今のテキストには新しい版を振る。
    /// 開いている区切りは開いたまま
    pub fn clear(&mut self) {
        self.placed_before = None;
        self.undo.clear();
        self.redo.clear();
        self.bytes = 0;
        self.tail = self.restarted();
        self.revision = self.issue();
    }

    /// 次の編集を新しい段にする所: 明示の区切りが開いていれば、深さを保って「まだ始まっていない」に戻し、
    /// 開いていなければ打鍵のつながりを切る
    fn restarted(&self) -> Tail {
        match self.tail {
            Tail::Group { depth, .. } => Tail::Group {
                depth,
                step: GroupStep::NotStarted { opened_at: None },
            },
            Tail::Sealed | Tail::Run(_) => Tail::Sealed,
        }
    }
}

#[cfg(test)]
mod tests;
