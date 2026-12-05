//! エディタコンポーネントの Rope を、Core が読む [`TextSource`] として見せる

use std::borrow::Cow;
use std::ops::Range;

use gpui_kit::base::input::{Rope, RopeExt as _};
use zz_core::text::{TextSource, floor_char_boundary};

/// Rope を [`TextSource`] として読む（orphan rule のための newtype）
pub struct RopeText<'a>(pub &'a Rope);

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

    /// 行が Rope の 1 つの塊に収まっていれば（ほとんどの行）、写さずにそのまま貸す。
    /// 塊をまたぐ行だけ写す（色分けは見えている行ごとにこれを呼ぶので、描くたびの確保を減らす）
    fn line(&self, line: usize) -> Cow<'_, str> {
        let slice = self.0.slice_line(line);
        slice
            .as_str()
            .map_or_else(|| Cow::Owned(slice.to_string()), Cow::Borrowed)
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

/// 2 つの Rope が最初に違う位置（`new` のバイトオフセット。文字の途中なら手前の境界）。同じなら `None`。
///
/// 結果は行ごとに比べる `zz_core::text::first_difference` と同じ。こちらは塊をそのまま比べるので、
/// 末尾の近くで違う大きなテキストでも、行の数だけ Rope を引かない（元に戻すたびに呼ぶ）
pub fn first_difference(old: &Rope, new: &Rope) -> Option<usize> {
    let mut old_chunks = old.chunks().map(str::as_bytes);
    let mut new_chunks = new.chunks().map(str::as_bytes);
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
        if before_head != after_head {
            let same = before_head
                .iter()
                .zip(after_head)
                .take_while(|(old, new)| old == new)
                .count();
            return Some(floor_char_boundary(&RopeText(new), offset + same));
        }
        (before, after) = (before_rest, after_rest);
        offset += shared;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::syntax::lines::{LineScanner, LineStates, Scanned};
    use zz_core::text::Buffer;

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
                &Buffer::new(old.as_str()),
                &Buffer::new(new.as_str()),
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
        let (rope, buffer) = (RopeText(&rope), Buffer::new(text.as_str()));
        assert_eq!(rope.line_count(), buffer.line_count());
        for line in 0..buffer.line_count() {
            assert_eq!(rope.line(line), buffer.line(line), "{line}");
            assert_eq!(rope.line_start(line), buffer.line_start(line), "{line}");
        }
        assert!(matches!(rope.line(0), Cow::Borrowed(_)));
    }

    /// どの範囲も、`String` に写して切り出したときと同じ（塊をまたぐ範囲・文字の途中の端・テキストの外も）
    #[test]
    fn slices_match_a_buffer_with_the_same_text() {
        let long = "あいう".repeat(2_000);
        let text = format!("one\n\n{long}\nlast😀\n");
        let rope = Rope::from(text.as_str());
        let (rope, buffer) = (RopeText(&rope), Buffer::new(text.as_str()));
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
            type Mark = ();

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
