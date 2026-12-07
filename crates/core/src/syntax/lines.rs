//! 1 行ずつ色を付ける仕組み（どの色の付け方にも共通の部分）。
//!
//! 色の付け方（正規表現のルール・CSV / TSV の列分け）は [`LineScanner`] を実装する。行をまたぐのは
//! 「行頭の状態」（開いたままのコメント・クォートの中の続きなど）だけなので、行頭の状態が同じなら、
//! その行の色は行の中身だけで決まる。
//!
//! ここから 2 つのことが言える。どちらも大きなファイルを軽く保つための形:
//!
//! - 色を付けるのは頼まれた範囲（見えている行）だけでよい。その最初の行の行頭の状態は、先頭から順に
//!   求めて覚えておく（[`LineStates`]）。見ていない後ろの行は読まない
//! - 編集されたら、編集した行より後ろの覚え書きを捨てるだけでよい（[`LineStates::invalidate_from`]）。
//!   テキスト全体を読み直したり、写しを作ったりしない

use std::fmt::Debug;
use std::ops::Range;

use crate::text::TextSource;

/// 1 行に色を付けるもの
pub trait LineScanner {
    /// 行頭の状態（前の行から持ち越すもの）。`Default` はテキストの先頭の状態
    type State: Copy + Eq + Default + Debug;
    /// 色の種類（色の名前の番号・列の番号など。どの色にするかは Shell が決める）
    type ColorTag: Copy + Eq + Debug;

    /// 改行を含まない 1 行に色を付ける
    fn scan(&self, line: &str, state: Self::State) -> Scanned<Self::ColorTag, Self::State>;

    /// 行をまたぐ状態がないか。ないなら、行頭の状態を求めるためにほかの行を読まずに済む
    fn is_stateless(&self) -> bool {
        false
    }
}

/// 1 行に色を付けた結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanned<M, S> {
    /// 色を付ける範囲と色の種類。範囲は行頭からのバイトオフセットで、昇順で重ならず、
    /// 文字の境界にある（色のない所は入れない）
    pub marks: Vec<(Range<usize>, M)>,
    /// 次の行の行頭の状態
    pub next: S,
}

/// 行頭の状態を求めるときに、1 回で写して読む行の数（写しの大きさを抑える）
const BATCH_LINES: usize = 4096;

/// 各行の行頭の状態の覚え書き。
///
/// 先頭から順に求めて覚えておき、編集されたら、その行より後ろを捨てる。
/// 求めるのは頼まれた行までなので、大きなファイルでも、見ていない後ろの行は読まない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineStates<S> {
    /// `starts[i]` は `i` 行目の行頭の状態。分かっている行まで（1 つ以上）
    starts: Vec<S>,
}

impl<S: Copy + Default> Default for LineStates<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Copy + Default> LineStates<S> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            starts: vec![S::default()],
        }
    }

    /// `line` 行目が変わった: その行より後ろの状態を捨てる（その行の行頭の状態は、前の行で決まるので残す）
    pub fn invalidate_from(&mut self, line: usize) {
        self.starts.truncate(line + 1);
    }

    /// `line` 行目の行頭の状態。まだ分かっていなければ、分かっている行から順に読んで求める
    pub fn state_at<L, T>(&mut self, line: usize, scanner: &L, text: &T) -> S
    where
        L: LineScanner<State = S> + ?Sized,
        T: TextSource + ?Sized,
    {
        if scanner.is_stateless() {
            return S::default();
        }
        let line = line.min(text.line_count().saturating_sub(1));
        while self.starts.len() <= line {
            let known = self.starts.len() - 1;
            // 行ごとに引くと、Rope では行の数だけ木をたどる（100 万行で 0.3 秒）。まとめて 1 回で写して、改行で割る
            let until = line.min(known + BATCH_LINES);
            let block = text.slice(text.line_start(known)..text.line_start(until));
            let mut lines = block.split_terminator('\n');
            for index in known..until {
                let state = self.starts.last().copied().unwrap_or_default();
                let next = match lines.next() {
                    Some(content) => scanner.scan(content, state).next,
                    None => scanner.scan(&text.line(index), state).next,
                };
                self.starts.push(next);
            }
        }
        self.starts.get(line).copied().unwrap_or_default()
    }

    /// 覚えている行の数（テストで、後ろの行を読んでいないことを確かめる）
    #[cfg(test)]
    #[must_use]
    pub fn known_lines(&self) -> usize {
        self.starts.len()
    }
}

/// `range` を隙間なく覆う、重ならない範囲の並び。色のない所は `None`。
///
/// 色を付けるのは `range` に重なる行だけ。最初の行の行頭の状態は `states` から引き（分かっていなければ、
/// 分かっている行から順に読んで求める）、あとは行ごとに次の行の状態を受け渡す。
/// テキストの末尾を越える範囲も覆う（越えた分は色なし）
pub fn runs<L, T>(
    scanner: &L,
    states: &mut LineStates<L::State>,
    text: &T,
    range: &Range<usize>,
) -> Vec<(Range<usize>, Option<L::ColorTag>)>
where
    L: LineScanner + ?Sized,
    T: TextSource + ?Sized,
{
    let mut runs = Vec::new();
    if range.is_empty() {
        return runs;
    }
    let mut cursor = range.start;
    let first = text.line_of(range.start.min(text.len()));
    let mut state = states.state_at(first, scanner, text);
    for line in first..text.line_count() {
        let line_start = text.line_start(line);
        if line_start >= range.end {
            break;
        }
        let line_marks = scanner.scan(&text.line(line), state);
        state = line_marks.next;
        for (span, mark) in line_marks.marks {
            let start = (line_start + span.start).max(cursor);
            let end = (line_start + span.end).min(range.end);
            if start >= end {
                continue;
            }
            if cursor < start {
                runs.push((cursor..start, None));
            }
            runs.push((start..end, Some(mark)));
            cursor = end;
        }
    }
    if cursor < range.end {
        runs.push((cursor..range.end, None));
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;

    /// `(` から `)` まで（行をまたいでよい）を 0、数字を 1 で塗る、小さな色の付け方
    struct Parens;

    impl LineScanner for Parens {
        /// かっこの中か
        type State = bool;
        type ColorTag = u8;

        fn scan(&self, line: &str, open: bool) -> Scanned<u8, bool> {
            let mut marks = Vec::new();
            let mut open = open;
            let mut start = 0;
            for (at, ch) in line.char_indices() {
                match ch {
                    '(' if !open => {
                        open = true;
                        start = at;
                    }
                    ')' if open => {
                        open = false;
                        marks.push((start..at + 1, 0));
                    }
                    '0'..='9' if !open => marks.push((at..at + 1, 1)),
                    _ => {}
                }
            }
            if open {
                marks.push((start..line.len(), 0));
                // 次の行は行頭から開いたまま
                return Scanned { marks, next: true };
            }
            Scanned { marks, next: false }
        }
    }

    const TEXT: &str = "a 1 (b\nc\nd) 2\n(e)";

    fn painted(text: &str, range: Range<usize>) -> Vec<(&str, Option<u8>)> {
        runs(
            &Parens,
            &mut LineStates::new(),
            &StringText::new(text),
            &range,
        )
        .into_iter()
        .map(|(range, mark)| (&text[range], mark))
        .collect()
    }

    #[test]
    fn paints_across_lines_and_fills_the_gaps() {
        assert_eq!(
            painted(TEXT, 0..TEXT.len()),
            [
                ("a ", None),
                ("1", Some(1)),
                (" ", None),
                ("(b", Some(0)),
                ("\n", None),
                ("c", Some(0)),
                ("\n", None),
                ("d)", Some(0)),
                (" ", None),
                ("2", Some(1)),
                ("\n", None),
                ("(e)", Some(0)),
            ]
        );
    }

    #[test]
    fn a_range_in_the_middle_knows_the_state_of_its_first_line() {
        let start = TEXT.find('c').unwrap();
        assert_eq!(painted(TEXT, start..start + 1), [("c", Some(0))]);
    }

    #[test]
    fn only_lines_up_to_the_asked_one_are_read() {
        let text = StringText::new("(\n\n\n\n\n\n\n)");
        let mut states = LineStates::new();
        let start = text.line_start(2);
        let _ = runs(&Parens, &mut states, &text, &(start..start + 1));
        assert_eq!(states.known_lines(), 3);
    }

    /// 離れた行の行頭の状態は、行を 1 つずつ読んで受け渡したときと同じ（空の行・末尾の改行・まとめて読む数をまたぐ所も）
    #[test]
    fn far_lines_get_the_same_state_as_scanning_line_by_line() {
        let lines: Vec<String> = (0..BATCH_LINES * 2 + 50)
            .map(|index| match index % 7 {
                0 => "(".to_string(),
                3 => ") 1".to_string(),
                5 => String::new(),
                _ => format!("x{index}"),
            })
            .collect();
        for ending in ["", "\n"] {
            let text = StringText::new(lines.join("\n") + ending);
            let mut expected = vec![false];
            for line in 0..text.line_count() - 1 {
                let state = expected.last().copied().unwrap_or_default();
                expected.push(Parens.scan(&text.line(line), state).next);
            }
            let asked = [1, 2, 8, BATCH_LINES - 1, BATCH_LINES, BATCH_LINES + 1];
            let asked = asked.into_iter().chain([text.line_count() - 1, usize::MAX]);
            for line in asked {
                let last = line.min(text.line_count() - 1);
                // 先頭から 1 回で求めても、途中まで分かっている所から続けても同じ
                let mut states = LineStates::new();
                assert_eq!(
                    states.state_at(line, &Parens, &text),
                    expected[last],
                    "{line}"
                );
                assert_eq!(states.known_lines(), last + 1, "{line}");
                states.invalidate_from(last / 2);
                assert_eq!(
                    states.state_at(line, &Parens, &text),
                    expected[last],
                    "{line}"
                );
                assert_eq!(states.starts, expected[..=last], "{line}");
            }
        }
    }

    #[test]
    fn invalidating_keeps_earlier_lines() {
        let before = StringText::new("(\nx\ny");
        let mut states = LineStates::new();
        assert!(states.state_at(2, &Parens, &before));
        // 0 行目でかっこを閉じた
        let after = StringText::new("()\nx\ny");
        states.invalidate_from(0);
        assert_eq!(states.known_lines(), 1);
        assert!(!states.state_at(2, &Parens, &after));
    }

    #[test]
    fn ranges_past_the_end_and_empty_ranges() {
        let text = StringText::new("1");
        let mut states = LineStates::new();
        assert_eq!(
            runs(&Parens, &mut states, &text, &(0..4)),
            [(0..1, Some(1)), (1..4, None)]
        );
        assert_eq!(runs(&Parens, &mut states, &text, &(1..1)), []);
    }
}
