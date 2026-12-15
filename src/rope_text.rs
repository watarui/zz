//! Rope と文字列を比べる関数（同じテキストか）と、Rope の全文の写し。
//! Rope を [`TextSource`](zz_core::text::TextSource) として読むのは Core の [`RopeText`]

use gpui_kit::base::input::Rope;
use zz_core::text::{RopeText, TextSource as _};

/// 前から塊で読めるテキスト。Rope どうしも、Rope と 1 つの文字列も、同じ関数で比べる
/// （読み直した中身を、Rope にせずに今のテキストと比べる）
trait Chunked {
    /// 前から順の塊
    fn front_chunks(&self) -> impl Iterator<Item = &[u8]>;

    /// `offset` が文字の境界か
    fn is_boundary(&self, offset: usize) -> bool;
}

impl Chunked for Rope {
    fn front_chunks(&self) -> impl Iterator<Item = &[u8]> {
        self.chunks().map(str::as_bytes)
    }

    fn is_boundary(&self, offset: usize) -> bool {
        RopeText(self).is_char_boundary(offset)
    }
}

impl Chunked for str {
    fn front_chunks(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(self.as_bytes())
    }

    fn is_boundary(&self, offset: usize) -> bool {
        self.is_char_boundary(offset)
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::input::RopeExt as _;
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
}
