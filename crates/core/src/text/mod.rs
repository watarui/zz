//! Core がテキストを読むための trait と、その実装
//!
//! テキスト本体は画面側のエディタコンポーネント（GPUI の Rope）が持つ。Core は [`TextSource`] 越しに行単位で読み、
//! キーのたびにテキスト全体を写さない。オフセットはすべて UTF-8 のバイトオフセット、行番号は 0 始まり。
//!
//! - [`StringText`]: `String` と行頭の位置を持つ実装。テストと、`.` の繰り返しのように編集を当てながら読み進める処理で使う。
//! - [`EditableText`]: 書き換えられるテキスト（[`TextSource`] に置き換えを足したもの）。
//! - [`Patched`]: 別の [`TextSource`] に編集を 1 つ当てた後のテキスト。写しを作らず、変わった行だけを持つ。
//!   「消したあとのカーソルを行頭の空白の後ろに置く」のように、編集後のテキストで位置を決めるときに使う。
//! - 文字の境界の計算（[`floor_char_boundary`] [`previous_char`] [`next_char`] など）: 行を写さずに歩く。
//! - 選んでいる範囲の行数と文字数（[`selection_summary`]。ステータスバーに出す）。
//! - 名前を表示幅に切り詰める（[`shorten`]。タブバーに出す）。
//! - 元に戻す・やり直すの履歴（[`history`]。テキストに起きた編集を段にまとめ、戻すときに当てるパッチを返す）。
//! - 改行で終わっていたテキストを空にしてから入れ直したものに、保存で終わりの改行を戻すか（[`EmptiedNewline`]）。

mod boundary;
mod emptied_newline;
pub mod history;
pub mod selection_summary;
pub mod shorten;

pub use boundary::{floor_char_boundary, last_char_on_line, line_end, next_char, previous_char};
pub use emptied_newline::EmptiedNewline;

use std::borrow::Cow;
use std::ops::Range;

/// 行単位で読めるテキスト。
///
/// 行は `\n` で区切り、行の中身に `\n` は含めない。空のテキストも 1 行（空行）とみなすので、行数は 1 以上。
/// 範囲外の行番号・オフセットは最後の行・末尾に丸める（total function）。
pub trait TextSource {
    /// バイト数
    fn len(&self) -> usize;

    /// 行数（1 以上）
    fn line_count(&self) -> usize;

    /// 行の先頭のオフセット
    fn line_start(&self, line: usize) -> usize;

    /// オフセットを含む行。行末の `\n` はその行に含める（末尾のオフセットは最後の行）。
    fn line_of(&self, offset: usize) -> usize;

    /// 行の中身（`\n` を含まない）
    fn line(&self, line: usize) -> Cow<'_, str>;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 範囲の文字列。範囲は文字の境界にあること（そうでなければ境界まで縮める）。
    fn slice(&self, range: Range<usize>) -> String {
        let end = range.end.min(self.len());
        let start = range.start.min(end);
        let (first, last) = (self.line_of(start), self.line_of(end));
        let mut result = String::with_capacity(end - start);
        for line in first..=last {
            let line_start = self.line_start(line);
            let content = self.line(line);
            let from = start.saturating_sub(line_start).min(content.len());
            let to = end.saturating_sub(line_start).min(content.len());
            result.push_str(content.get(from..to).unwrap_or_default());
            // 行末の改行が範囲に入っていれば足す（最後の行の改行は `end` より後ろなので入らない）
            let newline = line_start + content.len();
            if (start..end).contains(&newline) {
                result.push('\n');
            }
        }
        result
    }

    /// 全体の文字列。全体を 1 つの文字列で持っている実装（[`StringText`] や、Shell の版ごとの写し）は
    /// 写さずに貸す。持っていなければ [`Self::slice`] で写す
    fn whole(&self) -> Cow<'_, str> {
        Cow::Owned(self.slice(0..self.len()))
    }

    /// `offset` が文字の境界か（先頭と末尾も境界。改行は 1 文字。テキストの外なら false）。
    ///
    /// 既定は行を読んで調べる。全体を 1 つの文字列で持つ実装や Rope は、行を写さずに答える
    /// （文字の境界の計算は描くたびに呼ぶので、1 行が長いテキストで行を写さないため）
    fn is_char_boundary(&self, offset: usize) -> bool {
        if offset > self.len() {
            return false;
        }
        let line = self.line_of(offset);
        let column = offset - self.line_start(line);
        self.line(line).is_char_boundary(column)
    }
}

/// 書き換えられるテキスト。画面のないエディタ（`vim::HeadlessEditor`）が、置き換えを当てるのに使う。
/// テストは [`StringText`]、ターミナル版は Rope で実装する
pub trait EditableText: TextSource {
    /// `range` を `replacement` に置き換える。総関数: 範囲がテキストの外・文字の途中なら、境界まで縮める
    /// （[`StringText::replace`] と同じ。落とさない）
    fn replace(&mut self, range: Range<usize>, replacement: &str);
}

impl EditableText for StringText {
    fn replace(&mut self, range: Range<usize>, replacement: &str) {
        StringText::replace(self, range, replacement);
    }
}

/// `String` と行頭の位置を持つテキスト
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringText {
    text: String,
    /// 各行の先頭のオフセット（先頭は 0）
    starts: Vec<usize>,
}

impl StringText {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let starts = line_starts(&text);
        Self { text, starts }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// 中身の文字列（行頭の位置は捨てる。写さない）
    #[must_use]
    pub fn into_string(self) -> String {
        self.text
    }

    /// 範囲を置き換える。範囲は末尾と文字の境界に丸める。
    ///
    /// 行頭の位置は、置き換えた所の中だけ数え直し、後ろはずらす（マクロや `:g` の再生で何千回も置き換えるので、
    /// 全体を数え直さない）
    pub fn replace(&mut self, range: Range<usize>, replacement: &str) {
        let end = floor_boundary(&self.text, range.end);
        let start = floor_boundary(&self.text, range.start.min(end));
        self.text.replace_range(start..end, replacement);
        // 置き換えた範囲の中の改行の次（`start` より後ろで `end` まで）の行頭を、新しい改行の次に入れ替える
        let first = self.starts.partition_point(|&at| at <= start);
        let last = self.starts.partition_point(|&at| at <= end);
        let tail = self.starts.len() - last;
        let inserted = replacement
            .match_indices('\n')
            .map(|(at, _)| start + at + 1);
        self.starts.splice(first..last, inserted);
        let shift = replacement.len().wrapping_sub(end - start);
        let len = self.starts.len();
        for at in &mut self.starts[len - tail..] {
            *at = at.wrapping_add(shift);
        }
    }
}

impl From<&str> for StringText {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect()
}

fn floor_boundary(text: &str, offset: usize) -> usize {
    (0..=offset.min(text.len()))
        .rev()
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(0)
}

impl TextSource for StringText {
    fn len(&self) -> usize {
        self.text.len()
    }

    fn line_count(&self) -> usize {
        self.starts.len()
    }

    fn line_start(&self, line: usize) -> usize {
        self.starts
            .get(line)
            .or(self.starts.last())
            .copied()
            .unwrap_or(0)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        let start = self.line_start(line);
        let rest = self.text.get(start..).unwrap_or_default();
        Cow::Borrowed(rest.split('\n').next().unwrap_or_default())
    }

    fn slice(&self, range: Range<usize>) -> String {
        let end = floor_boundary(&self.text, range.end);
        let start = floor_boundary(&self.text, range.start.min(end));
        self.text[start..end].to_string()
    }

    fn whole(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.text)
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.text.is_char_boundary(offset)
    }
}

/// 別のテキストに編集を 1 つ当てた後のテキスト。
///
/// 写しを作らず、編集で変わった行（編集の範囲を含む行）だけを新しく持つ。それより前の行はそのまま、
/// 後ろの行は行番号とオフセットをずらして元のテキストから読む。重ねて当てることもできる（`Patched<Patched<T>>`）。
#[derive(Debug)]
pub struct Patched<'a, T: TextSource + ?Sized> {
    base: &'a T,
    /// 変わった最初の行（元のテキストでも当てた後でも同じ行番号）
    first_line: usize,
    /// 元のテキストで変わった行の数
    removed_lines: usize,
    /// 当てた後の、変わった行
    lines: Vec<String>,
    /// 変わった最初の行の先頭のオフセット（元のテキストでも当てた後でも同じ）
    start: usize,
    /// 当てた後のバイト数
    len: usize,
    /// 変わった行より後ろのオフセットのずれ
    shift: isize,
}

impl<'a, T: TextSource + ?Sized> Patched<'a, T> {
    /// `range` を `replacement` に置き換えた後のテキスト
    pub fn new(base: &'a T, range: Range<usize>, replacement: &str) -> Self {
        let end = range.end.min(base.len());
        let start = range.start.min(end);
        let (first_line, last_line) = (base.line_of(start), base.line_of(end));
        let line_start = base.line_start(first_line);
        let last_start = base.line_start(last_line);
        let first = base.line(first_line);
        let last = base.line(last_line);
        let head = first.get(..start - line_start).unwrap_or(&first);
        let tail = last.get(end - last_start..).unwrap_or_default();
        let joined = [head, replacement, tail].concat();
        let lines: Vec<String> = joined.split('\n').map(str::to_string).collect();
        let len = base.len() - (end - start) + replacement.len();
        Self {
            base,
            first_line,
            removed_lines: last_line - first_line + 1,
            lines,
            start: line_start,
            len,
            shift: signed(len) - signed(base.len()),
        }
    }

    /// 変わった行の後ろの行が、元のテキストで何行目か
    fn base_line(&self, line: usize) -> usize {
        line + self.removed_lines - self.lines.len()
    }

    /// 変わった行の最後の文字の後ろ（当てた後のオフセット）
    fn changed_end(&self) -> usize {
        self.start + self.lines.iter().map(String::len).sum::<usize>() + self.lines.len() - 1
    }
}

fn signed(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

fn shifted(offset: usize, shift: isize) -> usize {
    offset.saturating_add_signed(shift)
}

impl<T: TextSource + ?Sized> TextSource for Patched<'_, T> {
    fn len(&self) -> usize {
        self.len
    }

    fn line_count(&self) -> usize {
        self.base.line_count() + self.lines.len() - self.removed_lines
    }

    fn line_start(&self, line: usize) -> usize {
        let line = line.min(self.line_count() - 1);
        if line <= self.first_line {
            return self.base.line_start(line);
        }
        let index = line - self.first_line;
        if index < self.lines.len() {
            return self.start
                + self.lines[..index]
                    .iter()
                    .map(|l| l.len() + 1)
                    .sum::<usize>();
        }
        shifted(self.base.line_start(self.base_line(line)), self.shift)
    }

    fn line_of(&self, offset: usize) -> usize {
        if offset < self.start {
            return self.base.line_of(offset);
        }
        if offset > self.changed_end() {
            let base = self.base.line_of(shifted(offset, -self.shift));
            return base + self.lines.len() - self.removed_lines;
        }
        let mut line_start = self.start;
        for (index, line) in self.lines.iter().enumerate() {
            if offset <= line_start + line.len() {
                return self.first_line + index;
            }
            line_start += line.len() + 1;
        }
        self.first_line + self.lines.len() - 1
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        let line = line.min(self.line_count() - 1);
        if line < self.first_line {
            return self.base.line(line);
        }
        match self.lines.get(line - self.first_line) {
            Some(content) => Cow::Borrowed(content),
            None => self.base.line(self.base_line(line)),
        }
    }
}

/// 同じ所を比べるときの塊の大きさ（バイト）。塊ごとに `==` で比べ（まとめて比べるので、1 バイトずつより
/// ずっと速い）、違った塊の中だけを 1 バイトずつ見る
const COMPARE_BLOCK: usize = 4 * 1024;

/// 2 つのテキストの、先頭から同じ部分のバイト数（文字の途中では切らない）。
///
/// テキストが外から変わったときに、どこから変わったかを知るのに使う（その場所へカーソルを付いていかせる）。
/// 大きなテキストの全体どうしも比べるので、4 KiB の塊ずつ比べる
#[must_use]
pub fn common_prefix(a: &str, b: &str) -> usize {
    let mut len = same_head(a.as_bytes(), b.as_bytes());
    // 文字の途中まで同じ（先頭のバイトだけ同じ別の文字）なら、文字の境目まで戻す。`a` の境目なら `b` でも境目
    // （そこまでは同じバイトで、`b` もそこで文字が終わっている）
    while !a.is_char_boundary(len) {
        len -= 1;
    }
    len
}

/// 2 つのテキストの、末尾から同じ部分のバイト数（文字の途中では切らない）。4 KiB の塊ずつ比べる
#[must_use]
pub fn common_suffix(a: &str, b: &str) -> usize {
    let mut len = same_tail(a.as_bytes(), b.as_bytes());
    // 同じ部分の頭が文字の途中なら、前と後のどちらも文字の途中（その文字の残りのバイトが同じ）
    while !a.is_char_boundary(a.len() - len) {
        len -= 1;
    }
    len
}

/// 2 つのバイト列の、先頭から同じ部分のバイト数（文字の境界は見ない）
fn same_head(a: &[u8], b: &[u8]) -> usize {
    let shared = a.len().min(b.len());
    let mut len = 0;
    while len < shared {
        let end = (len + COMPARE_BLOCK).min(shared);
        let (x, y) = (&a[len..end], &b[len..end]);
        if x != y {
            return len + x.iter().zip(y).take_while(|(x, y)| x == y).count();
        }
        len = end;
    }
    len
}

/// 2 つのバイト列の、末尾から同じ部分のバイト数（文字の境界は見ない）
fn same_tail(a: &[u8], b: &[u8]) -> usize {
    let shared = a.len().min(b.len());
    let mut len = 0;
    while len < shared {
        let end = (len + COMPARE_BLOCK).min(shared);
        let (x, y) = (
            &a[a.len() - end..a.len() - len],
            &b[b.len() - end..b.len() - len],
        );
        if x != y {
            return len
                + x.iter()
                    .rev()
                    .zip(y.iter().rev())
                    .take_while(|(x, y)| x == y)
                    .count();
        }
        len = end;
    }
    len
}

/// 2 つのテキストが最初に違う位置（`new` のバイトオフセット）。同じなら `None`。
///
/// 行ごとに比べるので、テキスト全体を写さない（Rope のまま比べられる）。外のコマンドの出力を入れる前に、入れる所より
/// 前が変わっていないかを確かめるのに使う（元に戻したカーソルの置き場所には使わない。それは
/// [`history::Replay::cursor_tracker`] と [`history::Replay::change_start`]）。行が足されただけ・消されただけの
/// ときは、同じだった最後の行の末尾
#[must_use]
pub fn first_difference<A, B>(old: &A, new: &B) -> Option<usize>
where
    A: TextSource + ?Sized,
    B: TextSource + ?Sized,
{
    let shared = old.line_count().min(new.line_count());
    for line in 0..shared {
        let (before, after) = (old.line(line), new.line(line));
        if before != after {
            return Some(new.line_start(line) + common_prefix(&after, &before));
        }
    }
    (old.line_count() != new.line_count()).then(|| {
        let last = shared.saturating_sub(1);
        new.line_start(last) + new.line(last).len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn first_difference_points_into_the_new_text() {
        let at =
            |old: &str, new: &str| first_difference(&StringText::new(old), &StringText::new(new));
        assert_eq!(at("one\ntwo\n", "one\ntwo\n"), None);
        assert_eq!(at("one\ntwo\n", "one\ntwX\n"), Some(6));
        // 行が足された・消された（`dd` を元に戻したなど）
        // （`three` と `two` は先頭の `t` まで同じ）
        assert_eq!(at("one\nthree", "one\ntwo\nthree"), Some(5));
        assert_eq!(at("one\nxyz", "one\ntwo\nxyz"), Some(4));
        assert_eq!(at("one\ntwo\n", "one\n"), Some(4));
        assert_eq!(at("a", "a\nb"), Some(1));
        // 文字の途中では切らない
        assert_eq!(at("xあ", "xい"), Some(1));
    }

    #[test]
    fn common_prefix_length() {
        assert_eq!(common_prefix("abc", "abd"), 2);
        assert_eq!(common_prefix("abc", "abc"), 3);
        assert_eq!(common_prefix("abc", "abcd"), 3);
        assert_eq!(common_prefix("", "abc"), 0);
        // 「あ」と「い」は先頭の 2 バイトが同じ
        assert_eq!(common_prefix("xあ", "xい"), 1);
    }

    /// テストで比べるために、行の並びから全体を組み立てる
    fn whole(text: &impl TextSource) -> String {
        (0..text.line_count())
            .map(|line| text.line(line).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn buffer_lines() {
        let buffer = StringText::new("ab\n\ncd\n");
        assert_eq!(buffer.line_count(), 4);
        assert_eq!(buffer.line(0), "ab");
        assert_eq!(buffer.line(1), "");
        assert_eq!(buffer.line(3), "");
        assert_eq!(buffer.line_start(2), 4);
        assert_eq!(buffer.line_of(2), 0, "改行はその行に含める");
        assert_eq!(buffer.line_of(3), 1);
        assert_eq!(buffer.line_of(7), 3);
        assert_eq!(buffer.slice(1..5), "b\n\nc");
        assert_eq!(StringText::new("").line_count(), 1);
    }

    /// 全体を持っている `StringText` は写さずに貸し、持っていない Patched は写す
    #[test]
    fn whole_borrows_only_what_is_held_as_one_string() {
        let buffer = StringText::new("ab\ncd");
        assert!(matches!(buffer.whole(), Cow::Borrowed("ab\ncd")));
        let patched = Patched::new(&buffer, 1..4, "X");
        assert!(matches!(patched.whole(), Cow::Owned(text) if text == "aXd"));
    }

    #[test]
    fn patched_lines() {
        let buffer = StringText::new("one\ntwo\nthree\nfour");
        let patched = Patched::new(&buffer, 5..9, "X\nY");
        assert_eq!(whole(&patched), "one\ntX\nYhree\nfour");
        assert_eq!(patched.line_count(), 4);
        assert_eq!(patched.line_start(3), 13);
        assert_eq!(patched.line_of(14), 3);
        assert_eq!(patched.line_of(6), 1);
        assert_eq!(patched.slice(0..patched.len()), "one\ntX\nYhree\nfour");
    }

    fn arbitrary_text() -> impl Strategy<Value = String> {
        "[ab\nあ]{0,12}"
    }

    #[test]
    fn common_suffix_length() {
        assert_eq!(common_suffix("abc", "xbc"), 2);
        assert_eq!(common_suffix("abc", "abc"), 3);
        assert_eq!(common_suffix("abc", "zabc"), 3);
        assert_eq!(common_suffix("", "abc"), 0);
        // 「é」と「©」は最後のバイトが同じ
        assert_eq!(common_suffix("éx", "©x"), 1);
    }

    /// 1 バイトずつ比べた、先頭から同じ部分（塊で比べる前のもの）
    fn common_prefix_by_bytes(a: &str, b: &str) -> usize {
        let mut len = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
        while !a.is_char_boundary(len) {
            len -= 1;
        }
        len
    }

    /// 1 バイトずつ比べた、末尾から同じ部分
    fn common_suffix_by_bytes(a: &str, b: &str) -> usize {
        let mut len = a
            .bytes()
            .rev()
            .zip(b.bytes().rev())
            .take_while(|(x, y)| x == y)
            .count();
        while !a.is_char_boundary(a.len() - len) {
            len -= 1;
        }
        len
    }

    proptest! {
        /// 同じ部分は両方の文字の境目で終わり、その先の文字は違う
        #[test]
        fn common_prefix_ends_on_char_boundary(a in "[abあい😀]{0,8}", b in "[abあい😀]{0,8}") {
            let len = common_prefix(&a, &b);
            prop_assert!(a.is_char_boundary(len) && b.is_char_boundary(len));
            prop_assert_eq!(&a[..len], &b[..len]);
            prop_assert!(a[len..].chars().next().is_none() || a[len..].chars().next() != b[len..].chars().next());
        }

        /// 塊ずつ比べても、1 バイトずつ比べたのと同じ（塊をいくつもまたぐ長さで、同じ所に別々の文字を入れた 2 つ。
        /// 文字は、先頭のバイトだけ同じもの（あ・い）と末尾のバイトだけ同じもの（é・©）を混ぜる）
        #[test]
        fn comparing_in_blocks_matches_comparing_bytes(
            unit in "[ab\nあé😀]{1,5}",
            count in 0usize..2_500,
            at in any::<prop::sample::Index>(),
            a_part in "[ab\nいé©😀]{0,3}",
            b_part in "[ab\nいé©😀]{0,3}",
        ) {
            let base = unit.repeat(count);
            let boundaries: Vec<usize> = (0..=base.len()).filter(|&at| base.is_char_boundary(at)).collect();
            let at = boundaries[at.index(boundaries.len())];
            let a = format!("{}{a_part}{}", &base[..at], &base[at..]);
            let b = format!("{}{b_part}{}", &base[..at], &base[at..]);
            prop_assert_eq!(common_prefix(&a, &b), common_prefix_by_bytes(&a, &b));
            prop_assert_eq!(common_suffix(&a, &b), common_suffix_by_bytes(&a, &b));
            // 片方がもう片方の頭・末尾だけのとき
            prop_assert_eq!(common_prefix(&a, &base[..at]), common_prefix_by_bytes(&a, &base[..at]));
            prop_assert_eq!(common_suffix(&b, &base[at..]), common_suffix_by_bytes(&b, &base[at..]));
        }

        /// Patched は、同じ編集を当てた StringText と同じ行・位置を返す
        #[test]
        fn patched_equals_edited_buffer(
            text in arbitrary_text(),
            replacement in arbitrary_text(),
            a in 0usize..40,
            b in 0usize..40,
        ) {
            let base = StringText::new(text.clone());
            let boundaries: Vec<usize> = (0..=text.len()).filter(|&at| text.is_char_boundary(at)).collect();
            let start = boundaries[a % boundaries.len()];
            let end = boundaries[b % boundaries.len()].max(start);
            let patched = Patched::new(&base, start..end, &replacement);
            let mut expected = base.clone();
            expected.replace(start..end, &replacement);
            prop_assert_eq!(whole(&patched), expected.as_str());
            prop_assert_eq!(patched.whole(), expected.as_str());
            prop_assert_eq!(patched.len(), expected.len());
            prop_assert_eq!(patched.line_count(), expected.line_count());
            // 範囲の外の行は最後の行に丸める
            for line in 0..expected.line_count() + 2 {
                prop_assert_eq!(patched.line_start(line), expected.line_start(line));
                prop_assert_eq!(patched.line(line), expected.line(line));
            }
            prop_assert_eq!(patched.is_empty(), expected.as_str().is_empty());
            for offset in 0..=expected.len() {
                prop_assert_eq!(patched.line_of(offset), expected.line_of(offset));
            }
        }
    }

    proptest! {
        /// 置き換えたあとの行頭の位置は、置き換えたテキストを数え直したものと同じ
        #[test]
        fn replacing_keeps_line_starts_in_sync(
            text in "[ab\nあ]{0,16}",
            start in 0usize..20,
            length in 0usize..8,
            replacement in "[x\nい]{0,6}",
        ) {
            let mut buffer = StringText::new(text.as_str());
            buffer.replace(start..start + length, &replacement);
            let expected = StringText::new(buffer.as_str());
            prop_assert_eq!(buffer, expected);
        }

        /// `EditableText` 越しに置き換えても、直に置き換えたのと同じ（範囲がテキストの外・文字の途中・逆向きでも
        /// 落ちずに縮める）
        #[test]
        fn replacing_through_the_trait_matches_replacing_directly(
            text in "[ab\nあ]{0,16}",
            start in 0usize..20,
            end in 0usize..20,
            replacement in "[x\nい]{0,6}",
        ) {
            fn edit(text: &mut impl EditableText, range: Range<usize>, replacement: &str) {
                text.replace(range, replacement);
            }
            let mut direct = StringText::new(text.as_str());
            direct.replace(start..end, &replacement);
            let mut through = StringText::new(text.as_str());
            edit(&mut through, start..end, &replacement);
            prop_assert_eq!(through, direct);
        }
    }

    proptest! {
        /// 最初に違う位置は、全体を写して比べたときの共通の先頭の長さと同じ（違いがあれば）
        #[test]
        fn first_difference_matches_whole_text_comparison(
            old in "[ab\nあ]{0,12}",
            new in "[ab\nあ]{0,12}",
        ) {
            let found = first_difference(&StringText::new(old.as_str()), &StringText::new(new.as_str()));
            if old == new {
                prop_assert_eq!(found, None);
            } else {
                let found = found.unwrap();
                prop_assert!(new.is_char_boundary(found.min(new.len())));
                // 行ごとの比べ方では、改行の手前までしか同じとは言えないことがある（行が足された・消された）。
                // どちらにしても、共通の先頭を越えない
                prop_assert!(found <= common_prefix(&new, &old));
            }
        }
    }
}
