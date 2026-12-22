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
//! - **前後の選択の一覧**（[`Selections`]）: 段は、最初の編集の前と、最後の編集の後の選択の一覧を持つ。元に戻すと
//!   前の一覧、やり直すと後の一覧を返す（[`Replay::selections`]）
//!
//! 1 回の編集は、カーソルの数だけのパッチ（当てた順）。複数のカーソルの編集は、後ろの位置から当てる
//! （前の位置は後ろの編集でずれない）。

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;

use super::selection::Selections;
use super::{COMPARE_BLOCK, EditableText, TextSource, floor_char_boundary, same_head, same_tail};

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
        })
    }

    /// `text` の `range` を `new` に置き換えると頼んで当てた編集（zz が当てた置き換え）。変えない所を削って持つが、
    /// 頭は頼んだ所から動かしすぎない（元に戻したカーソルを置く所の元。[`Replay::change_start`]）:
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
    ) -> Result<Self, PatchError> {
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
        })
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

/// 元に戻す・やり直すで当てるパッチの列（当てる順）と、当てたあとの選択の一覧
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    patches: Vec<TextPatch>,
    selections: Selections,
}

impl Replay {
    /// 当てたあとの選択の一覧: 元に戻すなら段の最初の編集の前、やり直すなら段の最後の編集の後
    #[must_use]
    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    /// `text` の写しに全部のパッチを順に当てて返す。パッチごとに、確かめて（[`TextPatch::check`]）から当て、その
    /// パッチと当てた直後のテキストを `observe` に見せる（本文の型が、当てた変更を 1 つずつ記録する:
    /// [`super::TextChange`]）。
    ///
    /// 写しを返すので、途中のパッチが当たらなくても、テキストが半分だけ変わることはない。当たらなかったときに履歴を
    /// 捨てるかは、呼ぶ側が決める
    ///
    /// # Errors
    ///
    /// 当てられないパッチがあれば、そのわけ（[`TextPatch::check`]。`text` は変わらない）
    pub fn applied<T: EditableText + Clone>(
        &self,
        text: &T,
        mut observe: impl FnMut(&TextPatch, &T),
    ) -> Result<T, PatchError> {
        let mut after = text.clone();
        for patch in &self.patches {
            patch.check(&after)?;
            after.replace(patch.old_range(), patch.new_text());
            observe(patch, &after);
        }
        Ok(after)
    }

    /// 当てた後のテキストで、変更の始まり（Vim の `u` がカーソルを置く所）: 何かを変えるパッチの頭のうち、いちばん前。
    /// 前と後で頭の文字が同じパッチ（`cat` を `cow` に）も、その文字を飛ばさずにパッチの頭（zz が当てた置き換えは
    /// [`TextPatch::replacing`] で、頼んだ所から記録する）。段の中で書いてから元に戻した所があると、本当に違う所より
    /// 手前になることがある。何も変えないなら `None`
    #[must_use]
    pub fn change_start(&self) -> Option<usize> {
        self.patches
            .iter()
            .filter(|patch| !patch.is_noop())
            .map(TextPatch::offset)
            .min()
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
    /// まだ始めていない
    NotStarted,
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
    /// 最初の編集の前の選択の一覧
    selections_before: Selections,
    /// 最後の編集の後の選択の一覧
    selections_after: Selections,
}

impl Step {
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
            Tail::Sealed | Tail::Run(_) => Tail::Group {
                depth: 1,
                step: GroupStep::NotStarted,
            },
        };
    }

    /// 明示の区切りを閉じる。開いていなければ何もしない。閉じた段には、あとの編集をつながない
    pub fn end_group(&mut self) {
        self.tail = match self.tail {
            Tail::Group { depth, step } if depth > 1 => Tail::Group {
                depth: depth - 1,
                step,
            },
            Tail::Group { .. } => Tail::Sealed,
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
    /// Insert モードでカーソルを動かした。Neovim と同じく、動く前と後の入力は別の段）
    pub fn cut(&mut self) {
        self.tail = self.restarted();
    }

    /// 何も変えない変更をした: やり直せる段を捨て、打鍵のつながりを切る（Neovim は何も変えなくても段を作り、
    /// やり直せる段を捨てる。何も変えない段は作らない: [`Self::record_edit`]）
    pub fn drop_redo(&mut self) {
        for step in self.redo.drain(..) {
            self.bytes -= step.bytes;
        }
        self.seal();
    }

    /// 1 回の編集（カーソルの数だけのパッチ。当てた順）と、その前後の選択の一覧を記録する。明示の区切りが開いていれば
    /// その段に足し、開いていなければ、打鍵の自動結合の規則（[`joins`]）でつながれば前の段に、つながらなければ新しい
    /// 段にする。やり直せる段は捨てる。何も変えない編集は記録せず、打鍵のつながりを切る
    pub fn record_edit(
        &mut self,
        patches: Vec<TextPatch>,
        selections_before: &Selections,
        selections_after: &Selections,
    ) {
        let edit: Vec<TextPatch> = patches
            .into_iter()
            .filter(|patch| !patch.is_noop())
            .collect();
        if edit.is_empty() {
            self.seal();
            return;
        }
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
                step.selections_after = selections_after.clone();
            }
            (Placement::Append, Some(step)) => {
                step.last_edit = edit.len();
                step.patches.extend(edit);
                step.after = after;
                step.bytes += added;
                step.selections_after = selections_after.clone();
            }
            _ => self.undo.push_back(Step {
                last_edit: edit.len(),
                patches: edit,
                before,
                after,
                bytes: added,
                selections_before: selections_before.clone(),
                selections_after: selections_after.clone(),
            }),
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
        let step = self.undo.pop_back()?;
        self.revision = step.before;
        let patches = step.patches.iter().rev().map(TextPatch::inverse).collect();
        let selections = step.selections_before.clone();
        self.redo.push(step);
        Some(Replay {
            patches,
            selections,
        })
    }

    /// 最後に元に戻した段をやり直す。当てるパッチの列を返す（やり直す段がなければ `None`）。
    /// 明示の区切りが開いていれば、[`Self::undo`] と同じく開いたまま、あとの編集を新しい段にする
    pub fn redo(&mut self) -> Option<Replay> {
        self.tail = self.restarted();
        let step = self.redo.pop()?;
        self.revision = step.after;
        let patches = step.patches.clone();
        let selections = step.selections_after.clone();
        self.undo.push_back(step);
        Some(Replay {
            patches,
            selections,
        })
    }

    /// 履歴を捨てる（テキストを履歴の外で置き換えたとき）。今のテキストには新しい版を振る。
    /// 開いている区切りは開いたまま
    pub fn clear(&mut self) {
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
                step: GroupStep::NotStarted,
            },
            Tail::Sealed | Tail::Run(_) => Tail::Sealed,
        }
    }
}

#[cfg(test)]
mod tests;
