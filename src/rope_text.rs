//! エディタコンポーネントの Rope を、Core が読む [`TextSource`] として見せる。
//! 2 つの Rope を比べる関数（最初に違う所・違う所だけのパッチ）も置く

use std::borrow::Cow;
use std::ops::Range;

use gpui_kit::base::input::{Rope, RopeExt as _};
use zz_core::text::history::TextPatch;
use zz_core::text::{EditableText, TextSource, floor_char_boundary};

/// Rope を [`TextSource`] として読む（orphan rule のための newtype）
pub struct RopeText<'a>(pub &'a Rope);

/// Rope を持ち、[`EditableText`] として書き換える（orphan rule のための newtype。元に戻す・やり直すの 1 段を、
/// Core の [`zz_core::text::history::Replay::applied`] で Rope の写しに当てる）。読み方は [`RopeText`] と同じ
#[derive(Clone)]
pub struct RopeBuffer(pub Rope);

impl TextSource for RopeBuffer {
    fn len(&self) -> usize {
        RopeText(&self.0).len()
    }

    fn line_count(&self) -> usize {
        RopeText(&self.0).line_count()
    }

    fn line_start(&self, line: usize) -> usize {
        RopeText(&self.0).line_start(line)
    }

    fn line_of(&self, offset: usize) -> usize {
        RopeText(&self.0).line_of(offset)
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        rope_line(&self.0, line)
    }

    fn slice(&self, range: Range<usize>) -> String {
        RopeText(&self.0).slice(range)
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        RopeText(&self.0).is_char_boundary(offset)
    }
}

impl EditableText for RopeBuffer {
    fn replace(&mut self, range: Range<usize>, replacement: &str) {
        self.0.replace(range, replacement);
    }
}

/// Rope の行の中身。行が Rope の 1 つの塊に収まっていれば（ほとんどの行）、写さずにそのまま貸す。
/// 塊をまたぐ行だけ写す（色分けは見えている行ごとにこれを呼ぶので、描くたびの確保を減らす）
fn rope_line(rope: &Rope, line: usize) -> Cow<'_, str> {
    let slice = rope.slice_line(line);
    slice
        .as_str()
        .map_or_else(|| Cow::Owned(slice.to_string()), Cow::Borrowed)
}

impl TextSource for RopeText<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn line_count(&self) -> usize {
        self.0.lines_len().max(1)
    }

    fn line_start(&self, line: usize) -> usize {
        self.0.line_start_offset(line.min(self.line_count() - 1))
    }

    fn line_of(&self, offset: usize) -> usize {
        self.0.offset_to_point(offset.min(self.0.len())).row
    }

    /// 写さずに貸せる行は貸す（[`rope_line`]）
    fn line(&self, line: usize) -> Cow<'_, str> {
        rope_line(self.0, line)
    }

    /// 範囲の分だけを Rope から写す（既定の実装は行ごとに読むので、行の一部が要るだけでも、塊をまたぐ長い行を
    /// 丸ごと写す）。文字の途中の端は、手前の境界に寄せる
    fn slice(&self, range: Range<usize>) -> String {
        let end = floor_char_boundary(self, range.end);
        let start = floor_char_boundary(self, range.start.min(end));
        let mut text = String::with_capacity(end - start);
        for chunk in self.0.slice(start..end).chunks() {
            text.push_str(chunk);
        }
        text
    }

    /// 行を写さずに Rope に尋ねる（カーソルを描くたびに呼ぶので、1 行が長くても重くしない）
    fn is_char_boundary(&self, offset: usize) -> bool {
        offset <= self.0.len() && self.0.is_char_boundary(offset)
    }
}

/// 前からも後ろからも塊で読めるテキスト。Rope どうしも、Rope と 1 つの文字列も、同じ関数で比べる
/// （読み直した中身を、Rope にせずに今のテキストと比べる）
trait Chunked {
    /// バイト数
    fn bytes_len(&self) -> usize;

    /// 前から順の塊
    fn front_chunks(&self) -> impl Iterator<Item = &[u8]>;

    /// 後ろから順の塊
    fn back_chunks(&self) -> impl Iterator<Item = &[u8]>;

    /// `offset` が文字の境界か
    fn is_boundary(&self, offset: usize) -> bool;

    /// 範囲の文字列（端は文字の境界）
    fn copy(&self, range: Range<usize>) -> String;
}

impl Chunked for Rope {
    fn bytes_len(&self) -> usize {
        self.len()
    }

    fn front_chunks(&self) -> impl Iterator<Item = &[u8]> {
        self.chunks().map(str::as_bytes)
    }

    fn back_chunks(&self) -> impl Iterator<Item = &[u8]> {
        let (mut chunks, _) = self.chunks_at(self.len());
        std::iter::from_fn(move || chunks.prev()).map(str::as_bytes)
    }

    fn is_boundary(&self, offset: usize) -> bool {
        RopeText(self).is_char_boundary(offset)
    }

    fn copy(&self, range: Range<usize>) -> String {
        RopeText(self).slice(range)
    }
}

impl Chunked for str {
    fn bytes_len(&self) -> usize {
        self.len()
    }

    fn front_chunks(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(self.as_bytes())
    }

    fn back_chunks(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(self.as_bytes())
    }

    fn is_boundary(&self, offset: usize) -> bool {
        self.is_char_boundary(offset)
    }

    fn copy(&self, range: Range<usize>) -> String {
        self.get(range).unwrap_or_default().to_string()
    }
}

/// 2 つのテキスト（Rope か文字列）が最初に違う位置（`new` のバイトオフセット。文字の途中なら手前の境界）。
/// 同じなら `None`。
///
/// 結果は行ごとに比べる `zz_core::text::first_difference` と同じ。こちらは塊をそのまま比べるので、
/// 末尾の近くで違う大きなテキストでも、行の数だけ Rope を引かない（元に戻すたびに呼ぶ）。
/// 両方が共有している塊（片方を写してから編集した、編集の外の塊）は、中身を比べずに同じとみなす
fn first_difference(old: &(impl Chunked + ?Sized), new: &(impl Chunked + ?Sized)) -> Option<usize> {
    let mut old_chunks = old.front_chunks();
    let mut new_chunks = new.front_chunks();
    let (mut before, mut after): (&[u8], &[u8]) = (&[], &[]);
    let mut offset = 0;
    loop {
        if before.is_empty() {
            before = old_chunks
                .find(|chunk| !chunk.is_empty())
                .unwrap_or_default();
        }
        if after.is_empty() {
            after = new_chunks
                .find(|chunk| !chunk.is_empty())
                .unwrap_or_default();
        }
        let shared = before.len().min(after.len());
        if shared == 0 {
            // どちらかが尽きた。両方なら同じ。片方だけなら、短いほうの末尾から違う
            return (before.len() != after.len()).then_some(offset);
        }
        let (before_head, before_rest) = before.split_at_checked(shared)?;
        let (after_head, after_rest) = after.split_at_checked(shared)?;
        if !same_bytes(before_head, after_head) {
            let same = before_head
                .iter()
                .zip(after_head)
                .take_while(|(old, new)| old == new)
                .count();
            let mut at = offset + same;
            while !new.is_boundary(at) {
                at -= 1;
            }
            return Some(at);
        }
        (before, after) = (before_rest, after_rest);
        offset += shared;
    }
}

/// Rope の全文を 1 つの文字列に写す（長さの分を先に取っておき、塊を前から順に足す）。
/// 全文の写しを作るのはここだけにする（版の写し・検索バーの数え・セッション・変更箇所の印の計算）
pub fn whole(rope: &Rope) -> String {
    let mut text = String::with_capacity(rope.len());
    for chunk in rope.chunks() {
        text.push_str(chunk);
    }
    text
}

/// Rope と文字列が同じテキストか。文字列を Rope にせず、塊を前から順に比べて、違った所で止める
pub fn same_text(rope: &Rope, text: &str) -> bool {
    rope.len() == text.len() && first_difference(rope, text).is_none()
}

/// 同じ長さのバイト列が同じか。同じ所を指していれば（共有している塊）、中身を比べない
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    std::ptr::eq(a, b) || a == b
}

/// 2 つのテキストの、末尾から同じ部分のバイト数（`limit` まで。`new` の文字の途中では切らない）。
/// 塊を後ろから比べるので、写さない
fn same_tail(old: &(impl Chunked + ?Sized), new: &(impl Chunked + ?Sized), limit: usize) -> usize {
    let mut old_chunks = old.back_chunks();
    let mut new_chunks = new.back_chunks();
    let (mut before, mut after): (&[u8], &[u8]) = (&[], &[]);
    let mut same = 0;
    while same < limit {
        if before.is_empty() {
            before = old_chunks
                .find(|chunk| !chunk.is_empty())
                .unwrap_or_default();
        }
        if after.is_empty() {
            after = new_chunks
                .find(|chunk| !chunk.is_empty())
                .unwrap_or_default();
        }
        let shared = before.len().min(after.len()).min(limit - same);
        if shared == 0 {
            break;
        }
        let (before_rest, before_tail) = before.split_at(before.len() - shared);
        let (after_rest, after_tail) = after.split_at(after.len() - shared);
        if !same_bytes(before_tail, after_tail) {
            same += before_tail
                .iter()
                .rev()
                .zip(after_tail.iter().rev())
                .take_while(|(old, new)| old == new)
                .count();
            break;
        }
        (before, after) = (before_rest, after_rest);
        same += shared;
    }
    // 文字の途中から同じなら、文字の始まりまで減らす（同じ部分はどちらでも文字の始まりから始まる）
    while same > 0 && !new.is_boundary(new.bytes_len() - same) {
        same -= 1;
    }
    same
}

/// `old` を `new` にする、違う所だけを置き換えるパッチ（同じなら `None`）。
///
/// 先頭の同じ所は [`first_difference`]、末尾の同じ所は塊を後ろから比べて求め、間だけを文字列に写す
/// （大きなテキストの 1 文字が変わっても、写すのは数バイト）。比べる手間は同じ所の長さに比例するが、
/// 共有している塊は中身を比べないので、片方を写してから編集した Rope どうしなら、ほぼ塊の数だけ
pub fn diff_patch(old: &Rope, new: &Rope) -> Option<TextPatch> {
    patch_between(old, new)
}

/// Rope を文字列 `new` にする、違う所だけを置き換えるパッチ（同じなら `None`）。[`diff_patch`] と同じだが、
/// `new` を Rope にしない（読み直した中身をエディタコンポーネントに当てる前に、変わる所だけを求める）
pub fn diff_patch_str(old: &Rope, new: &str) -> Option<TextPatch> {
    patch_between(old, new)
}

/// [`diff_patch`] の中身（`new` は Rope でも文字列でもよい）
fn patch_between(old: &Rope, new: &(impl Chunked + ?Sized)) -> Option<TextPatch> {
    let start = first_difference(old, new)?;
    let tail = same_tail(old, new, old.len().min(new.bytes_len()) - start);
    let replacement = new.copy(start..new.bytes_len() - tail);
    TextPatch::new(&RopeText(old), start..old.len() - tail, replacement).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::syntax::lines::{LineScanner, LineStates, Scanned};
    use zz_core::text::StringText;

    /// 最初に違う位置は、行ごとに比べたとき（Core の `first_difference`）と同じ
    /// （同じ・行の途中・行が足された / 消された・片方がもう片方の前半・文字の途中・塊をまたぐ長いテキスト）
    #[test]
    fn first_difference_matches_the_line_by_line_one() {
        let long = "あいう\n".repeat(3_000);
        let cases = [
            ("", ""),
            ("", "a"),
            ("a", ""),
            ("one\ntwo\n", "one\ntwo\n"),
            ("one\ntwo\n", "one\ntwX\n"),
            ("one\nthree", "one\ntwo\nthree"),
            ("one\ntwo\n", "one\n"),
            ("one\n", "one\ntwo\n"),
            ("a", "a\nb"),
            ("a\nb", "a"),
            ("ab\n", "ab"),
            ("xあ", "xい"),
            ("xあ", "xあい"),
        ];
        let cases = cases.map(|(old, new)| (old.to_string(), new.to_string()));
        let long_cases = [
            (long.clone(), long.clone()),
            (long.clone(), format!("{long}x")),
            (format!("{long}あ"), format!("{long}い")),
            (format!("{long}a{long}"), format!("{long}b{long}")),
            (format!("x{long}"), long.clone()),
            (
                long.clone(),
                long.replacen("あいう\nあ", "あいう\nい", 2_000),
            ),
        ];
        for (old, new) in cases.into_iter().chain(long_cases) {
            let expected = zz_core::text::first_difference(
                &StringText::new(old.as_str()),
                &StringText::new(new.as_str()),
            );
            let found = first_difference(&Rope::from(old.as_str()), &Rope::from(new.as_str()));
            // 長い文字列を失敗の文に並べない
            assert!(
                found == expected,
                "{found:?} != {expected:?} ({} bytes, {} bytes)",
                old.len(),
                new.len()
            );
        }
    }

    /// どの行も、`String` に写して読んだときと同じ（塊をまたぐ長い行も）
    #[test]
    fn lines_match_a_buffer_with_the_same_text() {
        let long = "あいう".repeat(2_000);
        let text = format!("one\n\n{long}\nlast");
        let rope = Rope::from(text.as_str());
        let (rope, buffer) = (RopeText(&rope), StringText::new(text.as_str()));
        assert_eq!(rope.line_count(), buffer.line_count());
        for line in 0..buffer.line_count() {
            assert_eq!(rope.line(line), buffer.line(line), "{line}");
            assert_eq!(rope.line_start(line), buffer.line_start(line), "{line}");
        }
        assert!(matches!(rope.line(0), Cow::Borrowed(_)));
    }

    /// 改行で終わるテキストは、終わりの空の行も 1 行に数える（`String` と同じ。変更箇所の印は、ファイルの終わりで
    /// 消した所をこの行の頭に置く）
    #[test]
    fn a_final_newline_starts_an_empty_last_line() {
        for text in ["", "a", "a\n", "a\nb\n", "\n\n"] {
            let rope = Rope::from(text);
            let (rope, buffer) = (RopeText(&rope), StringText::new(text));
            assert_eq!(rope.line_count(), buffer.line_count(), "{text:?}");
            let last = buffer.line_count() - 1;
            assert_eq!(rope.line_start(last), buffer.line_start(last), "{text:?}");
        }
        assert_eq!(RopeText(&Rope::from("a\n")).line_count(), 2);
    }

    /// どの範囲も、`String` に写して切り出したときと同じ（塊をまたぐ範囲・文字の途中の端・テキストの外も）
    #[test]
    fn slices_match_a_buffer_with_the_same_text() {
        let long = "あいう".repeat(2_000);
        let text = format!("one\n\n{long}\nlast😀\n");
        let rope = Rope::from(text.as_str());
        let (rope, buffer) = (RopeText(&rope), StringText::new(text.as_str()));
        let ends = [0, 1, 3, 4, 5, 6, 7, 9_000, 9_001, 18_004, 18_005, 18_010];
        let ends = ends.into_iter().chain(text.len() - 6..=text.len() + 2);
        for start in ends.clone() {
            for end in ends.clone() {
                // 長い文字列を失敗の文に並べない
                assert!(
                    rope.slice(start..end) == buffer.slice(start..end),
                    "{start}..{end}"
                );
            }
        }
    }

    /// 行頭の状態（色分けが行をまたいで持ち越すもの）は、Rope をまとめて写して求めても、行を 1 つずつ読んで
    /// 受け渡したときと同じ（Rope の塊をまたぐ大きさ・全角の文字・空の行・塊より長い行・末尾の改行の有無）
    #[test]
    fn line_states_from_a_rope_match_scanning_line_by_line() {
        /// `(` で開き `)` で閉じる（行をまたぐ）。状態は、開いているか
        struct Parens;

        impl LineScanner for Parens {
            type State = bool;
            type ColorTag = ();

            fn scan(&self, line: &str, open: bool) -> Scanned<(), bool> {
                let next = line.chars().fold(open, |open, ch| match ch {
                    '(' => true,
                    ')' => false,
                    _ => open,
                });
                Scanned {
                    marks: Vec::new(),
                    next,
                }
            }
        }

        let lines: Vec<String> = (0..12_000)
            .map(|index| match index % 11 {
                0 => "あ(".to_string(),
                4 => "い) 1".to_string(),
                6 => String::new(),
                9 if index % 1_000 == 9 => "(う)え(".repeat(700),
                _ => format!("かな{index}"),
            })
            .collect();
        for ending in ["", "\n"] {
            let text = lines.join("\n") + ending;
            let rope = Rope::from(text.as_str());
            assert!(rope.chunks().count() > 8, "塊をまたぐ大きさ");
            let rope = RopeText(&rope);
            let count = rope.line_count();
            let mut expected = vec![false];
            for line in text.split('\n').take(count - 1) {
                let state = expected.last().copied().unwrap_or_default();
                expected.push(Parens.scan(line, state).next);
            }
            let mut states = LineStates::new();
            // 途中まで求めてから続けても、後ろを捨ててから求め直しても同じ
            for line in [1, 9, 10, 4_095, 4_096, 4_097, 9_000, count - 1, usize::MAX] {
                let last = line.min(count - 1);
                assert_eq!(
                    states.state_at(line, &Parens, &rope),
                    expected[last],
                    "{line}"
                );
                states.invalidate_from(last / 2);
                assert_eq!(
                    states.state_at(line, &Parens, &rope),
                    expected[last],
                    "{line}"
                );
            }
            let mut fresh = LineStates::new();
            for line in (0..count).rev().step_by(997) {
                assert_eq!(
                    fresh.state_at(line, &Parens, &rope),
                    expected[line],
                    "{line}"
                );
            }
        }
    }

    /// 違う所だけのパッチを `old` に当てると `new` になり、パッチはそれ以上縮まない（置き換える前と後の文字列の、
    /// 最初の文字どうし・最後の文字どうしが違う。片方が空なら挿入か削除）。`new` を文字列のまま比べても、
    /// 同じパッチになり、同じテキストかどうかも合う
    fn check_diff_patch(
        old: &Rope,
        new: &Rope,
    ) -> Result<(), proptest::test_runner::TestCaseError> {
        use proptest::prelude::*;
        let mut text = old.to_string();
        let new_text = new.to_string();
        prop_assert!(diff_patch_str(old, &new_text) == diff_patch(old, new));
        prop_assert_eq!(same_text(old, &new_text), text == new_text);
        let Some(patch) = diff_patch(old, new) else {
            prop_assert_eq!(text, new_text);
            return Ok(());
        };
        patch.apply(&mut text).unwrap();
        prop_assert!(*new == text.as_str(), "当てても新しいテキストにならない");
        let (before, after) = (patch.old_text(), patch.new_text());
        prop_assert!(
            before.is_empty()
                || after.is_empty()
                || (before.chars().next() != after.chars().next()
                    && before.chars().last() != after.chars().last()),
            "{before:?} → {after:?}"
        );
        Ok(())
    }

    proptest::proptest! {
        /// 文字は、先頭のバイトだけ同じもの（あ・い）と、末尾のバイトだけ同じもの（é・©）を混ぜる
        #[test]
        fn diff_patch_turns_the_old_text_into_the_new_one(
            old in "[ab\nあいé©😀]{0,12}",
            new in "[ab\nあいé©😀]{0,12}",
        ) {
            check_diff_patch(&Rope::from(old.as_str()), &Rope::from(new.as_str()))?;
        }

        /// 写してから編集した Rope（編集の外の塊を共有する。塊をまたぐ大きさ）でも同じ
        #[test]
        fn diff_patch_of_an_edited_copy(
            line in "[ab\nあいé😀]{1,8}",
            edits in proptest::collection::vec((0usize..100_000, 0usize..2_000, "[ab\nい©]{0,4}"), 1..4),
        ) {
            let text = line.repeat(4_000);
            let old = Rope::from(text.as_str());
            let mut new = old.clone();
            for (at, len, replacement) in edits {
                let start = floor_char_boundary(&RopeText(&new), at % (new.len() + 1));
                let end = floor_char_boundary(&RopeText(&new), (start + len).min(new.len())).max(start);
                new.replace(start..end, &replacement);
            }
            check_diff_patch(&old, &new)?;
        }
    }

    /// 10 MB ほどのテキストの真ん中で 1 文字変えても、パッチは変えた所だけ（写すのは数バイト）。
    /// 写してから編集した Rope どうしでも、別々に作った Rope どうしでも同じ
    #[test]
    fn diff_patch_of_a_large_text_holds_only_the_change() {
        let line = "line of text あ\n";
        let text = line.repeat(600_000);
        let old = Rope::from(text.as_str());
        // 真ん中の行の `l` を置き換える
        let at = 300_000 * line.len();
        let mut edited = old.clone();
        edited.replace(at..at + 1, "xい");
        let separate = Rope::from(edited.to_string().as_str());
        for new in [&edited, &separate] {
            let patch = diff_patch(&old, new).unwrap();
            assert_eq!(patch.offset(), at);
            assert_eq!(patch.bytes(), 1 + "xい".len());
        }
        let patch = diff_patch_str(&old, &edited.to_string()).unwrap();
        assert_eq!(patch.offset(), at);
        assert_eq!(patch.bytes(), 1 + "xい".len());
    }

    /// 全文の写しは、塊をまたぐ大きさでも、写してから編集した Rope でも元の文字列と同じ（空も）
    #[test]
    fn whole_copies_every_chunk_in_order() {
        assert_eq!(whole(&Rope::from("")), "");
        let text = "line あ😀\n".repeat(20_000);
        let mut rope = Rope::from(text.as_str());
        assert_eq!(whole(&rope), text);
        rope.replace(5..8, "い");
        let mut edited = text.clone();
        edited.replace_range(5..8, "い");
        assert_eq!(whole(&rope), edited);
    }

    /// 文字の境界も、`String` に写して調べたときと同じ（末尾とその外も）
    #[test]
    fn char_boundaries_match_the_string() {
        let text = format!("aあ\n😀{}\n", "い".repeat(100));
        let rope = Rope::from(text.as_str());
        for offset in 0..=text.len() + 2 {
            assert_eq!(
                RopeText(&rope).is_char_boundary(offset),
                text.is_char_boundary(offset),
                "{offset}"
            );
        }
    }
}
