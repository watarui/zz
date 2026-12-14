//! あいまい検索（fuzzy）: パレットの絞り込みと並べ替え。
//!
//! # 一致の決まり
//!
//! 打った文字を空白で語に分ける。どの語も、候補の文字列（名前・添える名前・探すための語）のどれか 1 つの中に、
//! 文字の順を保って現れれば（間に別の文字が挟まってよい）一致とする。語どうしの順は問わない。
//! 大文字小文字は区別しない（1 文字どうしの小文字にそろえて比べる。日本語はそのまま比べる）。
//!
//! # 点数
//!
//! 語ごとに、その語の現れ方のうち最も点の高いものを取り、足し合わせる。
//! - 一致した 1 文字ごとに [`MATCH`] 点
//! - その文字が語の頭（文字列の先頭・空白や記号の直後・小文字から大文字に変わる所）にあるか、すぐ前の文字に
//!   続いて一致したら、さらに [`BONUS`] 点
//!
//! どの文字も 1 + 2 = 3 点が上限なので、入力で取れる最高点は「文字の数 × 3」。
//! 候補の名前をそのまま打つと、どの語も語の頭から続けて一致するので最高点になる。
//!
//! 例（入力 `tab cy`）: `tab bar: cycle style` は `tab` が先頭から、`cy` が語の頭から続けて一致するので
//! 15 点（最高点）。`tab: copy` は `y` が `p` のあとに離れて一致するので 13 点。`tab: close` は `y` がなく一致しない。
//!
//! # 並べる順
//!
//! [`rank`] は、次の順に比べて並べる。入力が空なら、優先するものを先に、残りを元の順に並べる。
//!
//! 1. 点数の高い順
//! 2. 語が打った順に現れるもの（[`FuzzyMatch::ordered`]）
//! 3. 名前（候補の最初の文字列）で一致した語の多い順（[`FuzzyMatch::in_name`]）。添える名前・探すための語・
//!    出どころの語（`tab` `recent`）での一致は、名前での一致より下になる
//! 4. 名前の頭か、`分類: すること` の「すること」の頭から一致した語の多い順（[`FuzzyMatch::at_start`]）
//! 5. 一致した文字の間に挟まった文字の少ない順（[`FuzzyMatch::spread`]）
//! 6. 呼ぶ側が優先するもの（最近使ったものなど）
//! 7. 名前の短い順 → 元の順
//!
//! [`rank_by`] は「呼ぶ側が優先するもの」を、呼ぶ側が候補ごとに作る鍵にしたもの（ほかの決まりは同じ）。
//!
//! 語の順を問わないので、`table: sort z to a` と打つと `table: sort a to z` も満点で一致する。打った順に
//! 現れるほう（`z to a`）を上にするのが [`FuzzyMatch::ordered`]。
//!
//! # 強調
//!
//! 一致した文字の位置（[`FuzzyMatch::positions`]・[`Ranked::positions`]）は文字（`char`）の頭のバイトの位置。
//! 画面で強調する範囲は [`emphasis`] が書記素（見た目の 1 文字）の境界に広げて返す（Shell は照合をやり直さない）。

use std::cmp::Reverse;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use crate::pattern::lower;

/// 一致した 1 文字の点
pub const MATCH: usize = 1;

/// 語の頭の文字と、すぐ前の文字に続いて一致した文字に足す点
pub const BONUS: usize = 2;

/// 打った文字を語に分けたもの（打つたびに一度だけ作る。比べやすいよう小文字にそろえておく）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FuzzyQuery {
    words: Vec<Vec<char>>,
    /// 語をつないだもの（打った順に現れるかを見る）
    joined: Vec<char>,
}

/// 一致したことと、その点数・並べるときに比べるもの・一致した文字の位置
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: usize,
    /// 語が打った順に、どれか 1 つの文字列に現れるか（同点のときに上にする）
    pub ordered: bool,
    /// 名前（最初の文字列）で一致した語の数
    pub in_name: usize,
    /// 名前の頭か、名前の `: ` のすぐあと（`分類: すること` の「すること」の頭）から一致した語の数
    pub at_start: usize,
    /// 語ごとの、一致した文字の間に挟まった文字の数の合計（続けて一致すれば 0）
    pub spread: usize,
    /// 一致した文字の位置（何番目の文字列か・その中のバイトの位置）。昇順で、同じ位置は 1 つだけ
    pub positions: Vec<(usize, usize)>,
}

#[cfg(test)]
impl FuzzyMatch {
    /// `text` 番目の文字列で一致した文字の位置（バイト。昇順）。製品は [`FuzzyMatch::positions`] を [`emphasis`] に
    /// 渡す。テストで、一致した文字を文字列ごとに拾うのに使う
    pub(crate) fn positions_in(&self, text: usize) -> impl Iterator<Item = usize> + '_ {
        self.positions
            .iter()
            .filter(move |(at_text, _)| *at_text == text)
            .map(|(_, at)| *at)
    }
}

/// 並べた候補 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    /// 渡した候補の何番目か
    pub index: usize,
    /// 一致した文字の位置（[`FuzzyMatch::positions`] と同じ形。入力が空なら空）
    pub positions: Vec<(usize, usize)>,
}

impl FuzzyQuery {
    #[must_use]
    pub fn new(text: &str) -> Self {
        let words: Vec<Vec<char>> = text
            .split_whitespace()
            .map(|word| word.chars().map(lower).collect())
            .collect();
        let joined = words.concat();
        Self { words, joined }
    }

    /// 語を空白 1 つでつないだもの（小文字にそろえたもの。打ち方の違う同じ入力が同じ文字になる）
    #[must_use]
    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|word| word.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// 空白だけか、何も打っていない（どの候補にも一致する）
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// 候補（`texts` の文字列のどれか）に一致するか。入力が空なら、点数 0 で一致する
    #[must_use]
    pub fn matches(&self, texts: &[&str]) -> Option<FuzzyMatch> {
        let haystacks: Vec<Vec<CharCell>> = texts.iter().map(|text| cells(text)).collect();
        let mut score = 0;
        let (mut in_name, mut at_start, mut spread) = (0, 0, 0);
        let mut positions = Vec::new();
        for word in &self.words {
            // どの文字列で一番よく一致するか（同点なら前の文字列）
            let mut best: Option<(usize, usize, Vec<usize>)> = None;
            for (text, haystack) in haystacks.iter().enumerate() {
                if let Some((points, cells)) = align(word, haystack)
                    && best.as_ref().is_none_or(|(known, _, _)| points > *known)
                {
                    best = Some((points, text, cells));
                }
            }
            let (points, text, found) = best?;
            score += points;
            if text == 0 {
                in_name += 1;
                if found.first().is_some_and(|&cell| haystacks[0][cell].start) {
                    at_start += 1;
                }
            }
            spread += found
                .windows(2)
                .map(|pair| pair[1] - pair[0] - 1)
                .sum::<usize>();
            positions.extend(
                found
                    .into_iter()
                    .map(|cell| (text, haystacks[text][cell].at)),
            );
        }
        positions.sort_unstable();
        positions.dedup();
        let ordered = self.joined.is_empty()
            || haystacks
                .iter()
                .any(|haystack| is_subsequence(&self.joined, haystack));
        Some(FuzzyMatch {
            score,
            ordered,
            in_name,
            at_start,
            spread,
            positions,
        })
    }
}

impl FuzzyMatch {
    /// 並べるときに比べる良さ（大きいほうが上）: 点数 → 語の順 → 名前での一致 → 頭からの一致 → 間の狭さ
    pub(crate) fn quality(&self) -> (usize, bool, usize, usize, Reverse<usize>) {
        (
            self.score,
            self.ordered,
            self.in_name,
            self.at_start,
            Reverse(self.spread),
        )
    }
}

/// 候補（どれも文字列の並び。最初の文字列を名前とする）を `query` に一致する良い順に並べ、一致しないものを除く。
///
/// `preferred` は同点のときに上にする候補の番号（優先する順。範囲の外と 2 度目は無視する）。
/// 入力が空なら、`preferred` の候補を先に、残りを元の順に並べる
#[must_use]
pub fn rank(query: &FuzzyQuery, candidates: &[Vec<&str>], preferred: &[usize]) -> Vec<Ranked> {
    let mut priority = vec![usize::MAX; candidates.len()];
    for (order, &index) in preferred.iter().enumerate() {
        if let Some(slot) = priority.get_mut(index)
            && *slot == usize::MAX
        {
            *slot = order;
        }
    }
    rank_by(query, candidates, |index| priority[index])
}

/// [`rank`] と同じ決まりで並べる。ただし一致の良さ（[`FuzzyMatch`] の点数から間の狭さまで）が同じときに上にするものを、優先する候補の番号の
/// 代わりに、候補の番号から作る鍵 `tie`（小さいほうが上）で決める。鍵も同じなら、名前の短い順 → 元の順。
/// 入力が空なら、鍵の順（同じなら元の順）に並べる。
///
/// 種類の違う候補を混ぜて並べるとき（すべてを検索）に、同点のときの順を種類で決めるのに使う。
/// `tie` には `candidates` の中の番号だけを渡す
#[must_use]
pub fn rank_by<K: Ord>(
    query: &FuzzyQuery,
    candidates: &[Vec<&str>],
    tie: impl Fn(usize) -> K,
) -> Vec<Ranked> {
    if query.is_empty() {
        let mut indices: Vec<usize> = (0..candidates.len()).collect();
        // 安定な並べ替えなので、鍵が同じものは元の順のまま
        indices.sort_by_key(|&index| tie(index));
        return indices
            .into_iter()
            .map(|index| Ranked {
                index,
                positions: Vec::new(),
            })
            .collect();
    }
    let mut found: Vec<(usize, FuzzyMatch)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, texts)| query.matches(texts).map(|found| (index, found)))
        .collect();
    let name_length = |index: usize| {
        candidates[index]
            .first()
            .map_or(0, |name| name.chars().count())
    };
    found
        .sort_by_key(|(index, found)| (Reverse(found.quality()), tie(*index), name_length(*index)));
    found
        .into_iter()
        .map(|(index, found)| Ranked {
            index,
            positions: found.positions,
        })
        .collect()
}

/// `nth` 番目の文字列 `text` の中で、強調する範囲（バイト。昇順で、重ならず、隣り合わない）。
///
/// `positions` は [`FuzzyMatch::positions`]・[`Ranked::positions`] と同じ形（何番目の文字列か・バイトの位置）で、
/// そのうち `nth` 番目の文字列のものを使う。一致した文字を含む書記素（見た目の 1 文字）を丸ごと強調する:
/// 濁点を別の文字（U+3099）で書いた「が」の「か」に一致したら、濁点まで含める（見た目の 1 文字の途中で
/// 色や太さを変えない）。隣り合う書記素は 1 つの範囲につなぐ。`text` の外の位置は無視する
#[must_use]
pub fn emphasis(positions: &[(usize, usize)], nth: usize, text: &str) -> Vec<Range<usize>> {
    let mut wanted: Vec<usize> = positions
        .iter()
        .filter(|(at_text, _)| *at_text == nth)
        .map(|(_, at)| *at)
        .collect();
    wanted.sort_unstable();
    let mut wanted = wanted.into_iter().peekable();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (start, grapheme) in text.grapheme_indices(true) {
        if wanted.peek().is_none() {
            break;
        }
        let end = start + grapheme.len();
        let mut hit = false;
        while wanted.next_if(|&at| at < end).is_some() {
            hit = true;
        }
        if !hit {
            continue;
        }
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

/// 探される文字列の 1 文字
struct CharCell {
    /// バイトの位置
    at: usize,
    /// 小文字にそろえた文字
    ch: char,
    /// 語の頭か（文字列の先頭・空白や記号の直後・小文字から大文字に変わる所）
    head: bool,
    /// 文字列の先頭か、`: ` のすぐあとか（`分類: すること` の「すること」の頭）
    start: bool,
}

fn cells(text: &str) -> Vec<CharCell> {
    // 1 つ前と 2 つ前の文字
    let mut previous: (Option<char>, Option<char>) = (None, None);
    text.char_indices()
        .map(|(at, ch)| {
            let head = previous.0.is_none_or(|previous| {
                !previous.is_alphanumeric() || (previous.is_lowercase() && ch.is_uppercase())
            });
            let start = previous.0.is_none() || previous == (Some(' '), Some(':'));
            previous = (Some(ch), previous.0);
            CharCell {
                at,
                ch: lower(ch),
                head,
                start,
            }
        })
        .collect()
}

/// 表の 1 つの升: 語の `j` 文字目を `i` 文字目に当てたときの最高点と、`j - 1` 文字目を当てた所
#[derive(Clone, Copy)]
struct MatrixEntry {
    score: usize,
    from: usize,
}

/// `word` が `haystack` に順に現れるとき、最も点の高い現れ方（点数と、当てた文字の番号）。現れなければ `None`。
///
/// 語の `j` 文字目を `i` 文字目に当てたときの最高点を表にして、前の文字から順に埋める（動的計画法）。
/// 前の文字がすぐ前（`i - 1`）なら続いた一致、それより前なら離れた一致。同点なら左に寄せる
fn align(word: &[char], haystack: &[CharCell]) -> Option<(usize, Vec<usize>)> {
    if !is_subsequence(word, haystack) {
        return None;
    }
    let mut table: Vec<Vec<Option<MatrixEntry>>> = vec![vec![None; haystack.len()]; word.len()];
    for (j, &wanted) in word.iter().enumerate() {
        // 前の文字を `i - 2` 以前に当てたもののうち最高（離れた一致の元）
        let mut farther: Option<MatrixEntry> = None;
        for (i, cell) in haystack.iter().enumerate() {
            if j > 0 && i >= 2 {
                let before = table[j - 1][i - 2].map(|step| MatrixEntry {
                    score: step.score,
                    from: i - 2,
                });
                farther = better(farther, before);
            }
            if cell.ch != wanted {
                continue;
            }
            let here = MATCH + if cell.head { BONUS } else { 0 };
            table[j][i] = if j == 0 {
                Some(MatrixEntry {
                    score: here,
                    from: i,
                })
            } else {
                let next_to = i
                    .checked_sub(1)
                    .and_then(|previous| table[j - 1][previous].map(|step| (previous, step)))
                    .map(|(previous, step)| MatrixEntry {
                        score: step.score + MATCH + BONUS,
                        from: previous,
                    });
                let apart = farther.map(|step| MatrixEntry {
                    score: step.score + here,
                    from: step.from,
                });
                better(next_to, apart)
            };
        }
    }
    let last = table.last()?;
    let (mut i, end) = last
        .iter()
        .enumerate()
        .filter_map(|(i, step)| step.map(|step| (i, step)))
        .fold(
            None,
            |best: Option<(usize, MatrixEntry)>, (i, step)| match best {
                Some((_, known)) if known.score >= step.score => best,
                _ => Some((i, step)),
            },
        )?;
    // 最後の文字から、前の文字を当てた所をたどる
    let mut found = Vec::with_capacity(word.len());
    for row in table.iter().rev() {
        found.push(i);
        i = row[i].map_or(i, |step| step.from);
    }
    found.reverse();
    Some((end.score, found))
}

/// 点の高いほう（同点なら先に渡したほう）
fn better(first: Option<MatrixEntry>, second: Option<MatrixEntry>) -> Option<MatrixEntry> {
    match (first, second) {
        (Some(a), Some(b)) => Some(if b.score > a.score { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// `word` の文字が `haystack` に順に現れるか（表を作る前に、現れない文字列を安く除く）
fn is_subsequence(word: &[char], haystack: &[CharCell]) -> bool {
    let mut rest = haystack.iter();
    word.iter()
        .all(|&wanted| rest.by_ref().any(|cell| cell.ch == wanted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn score(query: &str, texts: &[&str]) -> Option<usize> {
        FuzzyQuery::new(query)
            .matches(texts)
            .map(|found| found.score)
    }

    /// 並べた結果の名前（最初の文字列）
    fn ranked<'a>(query: &str, candidates: &[Vec<&'a str>], preferred: &[usize]) -> Vec<&'a str> {
        rank(&FuzzyQuery::new(query), candidates, preferred)
            .into_iter()
            .map(|ranked| candidates[ranked.index][0])
            .collect()
    }

    #[test]
    fn words_match_as_subsequences_in_any_order() {
        let style = ["tab bar: cycle style"];
        assert_eq!(score("tab cy", &style), Some(15));
        assert_eq!(score("cy tab", &style), Some(15));
        assert_eq!(score("tbcs", &style), Some(12));
        assert_eq!(score("tab cy", &["tab: close"]), None);
        assert_eq!(score("tab cy", &["tab: copy"]), Some(13));
    }

    #[test]
    fn case_is_ignored() {
        assert_eq!(score("TAB CY", &["tab bar: cycle style"]), Some(15));
        assert_eq!(score("tab", &["Cycle Tab Bar Style"]), Some(9));
    }

    /// 語の頭: 先頭・空白や記号の直後・小文字から大文字に変わる所
    #[test]
    fn heads_of_words_score_higher() {
        // `n` も `t` も語の頭
        assert_eq!(score("nt", &["workspace: new tab"]), Some(6));
        // `t` は語の頭でも続きでもない
        assert_eq!(score("nt", &["tab: next"]), Some(4));
        assert_eq!(score("fm", &["file_manager"]), Some(6));
        assert_eq!(score("fm", &["FileManager"]), Some(6));
        assert_eq!(score("fm", &["filemanager"]), Some(4));
    }

    /// 日本語の名前でも、文字の順に現れれば一致する
    #[test]
    fn japanese_names_match_too() {
        let wrap = ["editor: toggle soft wrap", "折り返しの切り替え"];
        assert_eq!(score("折り", &wrap), Some(6));
        assert_eq!(score("折返", &wrap), Some(4));
        assert_eq!(score("返し 切替", &wrap), Some(6));
        assert_eq!(score("し折", &wrap), None);
        // 全角の空白でも語に分ける
        assert_eq!(score("折り　切り", &wrap), Some(10));
    }

    /// 語は 1 つの文字列の中に現れる（文字列をまたがない）。語ごとに別の文字列でもよい
    #[test]
    fn each_word_stays_in_one_text() {
        let close = ["tab: close", "タブを閉じる"];
        assert_eq!(score("close 閉じ", &close), Some(15 + 4));
        assert_eq!(score("se閉", &close), None);
    }

    /// 一致した文字の位置は、強調して見せるのに使える（文字列ごと・バイトの位置）
    #[test]
    fn positions_point_at_the_matched_characters() {
        let found = FuzzyQuery::new("tab 閉じ").matches(&["tab: close", "タブを閉じる"]);
        assert_eq!(
            found.map(|found| found.positions),
            Some(vec![(0, 0), (0, 1), (0, 2), (1, 9), (1, 12)])
        );
        // 左にある離れた一致（`c` と `y`）より、点の高い続いた一致を取る
        let found = FuzzyQuery::new("cy").matches(&["copy cycle"]);
        assert_eq!(
            found
                .as_ref()
                .map(|found| found.positions_in(0).collect::<Vec<_>>()),
            Some(vec![5, 6])
        );
    }

    /// 強調する範囲（`text` 番目の文字列の中の文字）
    fn highlighted(query: &str, texts: &[&str], nth: usize) -> Vec<String> {
        let positions = FuzzyQuery::new(query)
            .matches(texts)
            .map_or_else(Vec::new, |found| found.positions);
        emphasis(&positions, nth, texts[nth])
            .into_iter()
            .map(|range| texts[nth][range].to_string())
            .collect()
    }

    /// 強調する範囲は、続いて一致した文字をまとめたもの。日本語も文字の境界で切る
    #[test]
    fn emphasis_join_neighbouring_matches() {
        assert_eq!(
            highlighted("tab cy", &["tab bar: cycle style"], 0),
            ["tab", "cy"]
        );
        let wrap = ["editor: toggle soft wrap", "折り返しの切り替え"];
        assert_eq!(highlighted("折返", &wrap, 1), ["折", "返"]);
        assert_eq!(highlighted("折り", &wrap, 1), ["折り"]);
        // ほかの文字列の位置は使わない
        assert_eq!(highlighted("折り", &wrap, 0), Vec::<String>::new());
        assert_eq!(emphasis(&[(0, 0)], 0, ""), Vec::<Range<usize>>::new());
    }

    /// 一致した文字を含む書記素（見た目の 1 文字）を丸ごと強調する
    #[test]
    fn emphasis_cover_whole_graphemes() {
        // 濁点を別の文字で書いた「が」（か + U+3099）の「か」に一致したら、濁点ごと
        let decomposed = "か\u{3099}き.txt";
        assert_eq!(highlighted("か", &[decomposed], 0), ["か\u{3099}"]);
        assert_eq!(highlighted("かき", &[decomposed], 0), ["か\u{3099}き"]);
        assert_eq!(highlighted("e", &["cafe\u{301} menu"], 0), ["e\u{301}"]);
        // 肌の色を付けた絵文字も 1 文字
        let thumbs = "👍🏽 ok";
        assert_eq!(emphasis(&[(0, 0)], 0, thumbs), vec![0.."👍🏽".len()]);
        // 文字の途中や外の位置でも落ちない
        assert_eq!(emphasis(&[(0, 1), (0, 99)], 0, "折り"), vec![0..3]);
    }

    /// 同じ点数なら、名前で一致したものが、ほかの文字列（出どころの語 `tab` など）で一致したものより上
    #[test]
    fn a_match_in_the_name_ranks_above_one_in_another_text() {
        let candidates = vec![vec!["memo", "tab"], vec!["tab: close to the right"]];
        assert_eq!(
            ranked("tab", &candidates, &[]),
            ["tab: close to the right", "memo"]
        );
    }

    /// 同じ点数なら、`分類: すること` の「すること」の頭から一致したものが、中ほどの語で一致したものより上
    /// （名前が長くても）
    #[test]
    fn a_match_from_the_start_of_the_action_ranks_above_one_inside_it() {
        let candidates = vec![
            vec!["view: toggle soft wrap"],
            vec!["file: save all open tabs"],
        ];
        assert_eq!(
            ranked("s", &candidates, &[]),
            ["file: save all open tabs", "view: toggle soft wrap"]
        );
    }

    /// 同じ点数なら、一致した文字の間が狭いものが上（名前が長くても）
    #[test]
    fn a_tighter_match_ranks_above_a_looser_one() {
        let candidates = vec![vec!["fxxxo"], vec!["fxo-long-name"]];
        assert_eq!(ranked("fo", &candidates, &[]), ["fxo-long-name", "fxxxo"]);
    }

    #[test]
    fn ranks_by_score_then_start_then_preference_then_shortness() {
        let candidates = vec![
            vec!["tab: close to the right"],
            vec!["workspace: new tab"],
            vec!["tab bar: cycle style"],
            vec!["tab: close"],
            vec!["table: sort"],
        ];
        assert_eq!(ranked("tab cy", &candidates, &[]), ["tab bar: cycle style"]);
        // どれも満点。名前の頭から一致するものが先で、その中は名前の短い順
        assert_eq!(
            ranked("tab", &candidates, &[]),
            [
                "tab: close",
                "table: sort",
                "tab bar: cycle style",
                "tab: close to the right",
                "workspace: new tab",
            ]
        );
        // 同点なら優先するもの（優先する順）が先
        assert_eq!(
            ranked("tab", &candidates, &[0, 2])[..3],
            [
                "tab: close to the right",
                "tab bar: cycle style",
                "tab: close"
            ]
        );
        // 優先しても、点数の低いものは上にしない（`ts` は `table: sort` と `tab bar: cycle style` が満点）
        assert_eq!(
            ranked("ts", &candidates, &[0]),
            [
                "table: sort",
                "tab bar: cycle style",
                "tab: close to the right",
                "tab: close",
            ]
        );
    }

    /// 語の順は問わずに一致するが、同点なら打った順に現れるものが上
    #[test]
    fn words_in_the_typed_order_win_a_tie() {
        let candidates = vec![vec!["table: sort a to z"], vec!["table: sort z to a"]];
        assert_eq!(
            ranked("table: sort z to a", &candidates, &[]),
            ["table: sort z to a", "table: sort a to z"]
        );
        assert_eq!(
            ranked("table: sort a to z", &candidates, &[]),
            ["table: sort a to z", "table: sort z to a"]
        );
        // 打った順に現れるかは、優先するものより先に見る
        assert_eq!(
            ranked("z a", &candidates, &[0]),
            ["table: sort z to a", "table: sort a to z"]
        );
    }

    /// 呼ぶ側の鍵は、同点のときに名前の長さより先に効く。鍵も同じなら名前の短い順 → 元の順。入力が空なら鍵の順
    #[test]
    fn rank_by_breaks_ties_with_the_given_key_before_the_name_length() {
        let candidates = vec![
            vec!["tab: close to the right"],
            vec!["tab: close"],
            vec!["table: sort"],
            vec!["tab bar: cycle style"],
        ];
        let keyed = |query: &str, keys: [u8; 4]| -> Vec<&str> {
            rank_by(&FuzzyQuery::new(query), &candidates, |index| keys[index])
                .into_iter()
                .map(|ranked| candidates[ranked.index][0])
                .collect()
        };
        assert_eq!(
            keyed("tab", [0, 1, 1, 1]),
            [
                "tab: close to the right",
                "tab: close",
                "table: sort",
                "tab bar: cycle style"
            ]
        );
        assert_eq!(
            keyed("", [2, 1, 2, 0]),
            [
                "tab bar: cycle style",
                "tab: close",
                "tab: close to the right",
                "table: sort"
            ]
        );
        // 鍵があっても、点数の低いものは上にしない
        assert_eq!(keyed("ts", [0, 0, 1, 1])[0], "table: sort");
    }

    #[test]
    fn empty_query_puts_preferred_first_and_keeps_the_rest_in_order() {
        let candidates = vec![vec!["a"], vec!["b"], vec!["c"], vec!["d"]];
        assert_eq!(ranked("", &candidates, &[2, 9, 2, 0]), ["c", "a", "b", "d"]);
        assert_eq!(ranked("  ", &candidates, &[]), ["a", "b", "c", "d"]);
    }

    /// 小さな文字の集まりから作る文字列（一致しやすいよう、文字の種類を絞る）
    fn text() -> impl Strategy<Value = String> {
        "[abcAB :_折返し]{0,12}"
    }

    fn texts() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(text(), 0..4)
    }

    fn borrowed(texts: &[String]) -> Vec<&str> {
        texts.iter().map(String::as_str).collect()
    }

    /// 書記素が 1 文字でないもの（濁点・アクセントを別の文字で書いたもの）を混ぜた文字列
    fn composed_text() -> impl Strategy<Value = String> {
        "[abA :折返しかe\u{3099}\u{301}]{0,10}"
    }

    fn composed_texts() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(composed_text(), 1..4)
    }

    /// `text` 番目の文字列で一致した文字（位置の順に拾い、小文字にそろえる）
    fn picked(found: &FuzzyMatch, texts: &[&str], text: usize) -> Vec<char> {
        found
            .positions_in(text)
            .filter_map(|at| texts[text].get(at..)?.chars().next())
            .map(lower)
            .collect()
    }

    /// `word` が `chars` に順に現れるか
    fn is_subsequence_of(word: &[char], chars: &[char]) -> bool {
        let mut rest = chars.iter();
        word.iter().all(|wanted| rest.any(|ch| ch == wanted))
    }

    /// 打った文字が `text` に順に現れるか（比べるための素朴な実装）
    fn naive_subsequence(word: &str, text: &str) -> bool {
        let mut rest = text.chars().map(lower);
        word.chars()
            .map(lower)
            .all(|wanted| rest.any(|ch| ch == wanted))
    }

    proptest! {
        /// 空の入力（空白だけも）はどの候補にも、点数 0 で一致する
        #[test]
        fn empty_query_matches_everything(spaces in "[ \t]{0,3}", texts in texts()) {
            let found = FuzzyQuery::new(&spaces).matches(&borrowed(&texts));
            prop_assert_eq!(found, Some(FuzzyMatch { score: 0, ordered: true, in_name: 0, at_start: 0, spread: 0, positions: Vec::new() }));
        }

        /// 一致するのは、どの語もどれかの文字列に順に現れるときだけ（素朴な実装と同じ）
        #[test]
        fn matches_exactly_when_every_word_is_a_subsequence(query in text(), texts in texts()) {
            let expected = query
                .split_whitespace()
                .all(|word| texts.iter().any(|text| naive_subsequence(word, text)));
            prop_assert_eq!(FuzzyQuery::new(&query).matches(&borrowed(&texts)).is_some(), expected);
        }

        /// 入力に（空白でない）文字を足すと、一致は増えない（どこに足しても）
        #[test]
        fn adding_a_character_never_adds_a_match(
            query in text(),
            at in 0usize..13,
            ch in "[abcAB:_折返し]",
            texts in texts(),
        ) {
            let at = query.char_indices().map(|(at, _)| at).nth(at).unwrap_or(query.len());
            let longer = format!("{}{ch}{}", &query[..at], &query[at..]);
            let texts = borrowed(&texts);
            if FuzzyQuery::new(&longer).matches(&texts).is_some() {
                prop_assert!(FuzzyQuery::new(&query).matches(&texts).is_some());
            }
        }

        /// 候補の文字列そのものを打つと、必ず一致して最高点（空白でない文字の数 × 3）になり、語は打った順に現れる。
        /// どの候補も最高点を超えない
        #[test]
        fn a_text_itself_matches_with_the_full_score(text in text(), others in texts()) {
            let query = FuzzyQuery::new(&text);
            let full_score = text.split_whitespace().map(|word| word.chars().count()).sum::<usize>()
                * (MATCH + BONUS);
            let mut texts = borrowed(&others);
            texts.push(&text);
            prop_assert_eq!(
                query.matches(&texts).map(|found| (found.score, found.ordered)),
                Some((full_score, true))
            );
            if let Some(found) = query.matches(&borrowed(&others)) {
                prop_assert!(found.score <= full_score);
            }
        }

        /// 大文字小文字を変えても同じ
        #[test]
        fn case_does_not_matter(query in "[abcAB :]{0,8}", texts in texts()) {
            let texts = borrowed(&texts);
            prop_assert_eq!(
                FuzzyQuery::new(&query.to_uppercase()).matches(&texts),
                FuzzyQuery::new(&query.to_lowercase()).matches(&texts)
            );
        }

        /// 一致した位置は、文字列の中の文字の境界で、打った文字のどれかに当たる。昇順で重ならない
        #[test]
        fn positions_are_matched_characters(query in text(), texts in texts()) {
            let texts = borrowed(&texts);
            let Some(found) = FuzzyQuery::new(&query).matches(&texts) else {
                return Ok(());
            };
            let typed: Vec<char> = query.chars().map(lower).collect();
            prop_assert!(found.positions.windows(2).all(|pair| pair[0] < pair[1]));
            for &(text, at) in &found.positions {
                let ch = texts[text][at..].chars().next().map(lower);
                prop_assert!(ch.is_some_and(|ch| typed.contains(&ch)));
            }
            let letters = query.split_whitespace().map(|word| word.chars().count());
            prop_assert!(found.positions.len() <= letters.clone().sum::<usize>());
            prop_assert!(found.positions.len() >= letters.max().unwrap_or(0));
        }

        /// 1 語なら、一致した位置の文字を順に拾うと、打った文字（小文字にそろえたもの）になる。位置は 1 つの文字列の中
        #[test]
        fn picked_characters_spell_a_single_word(
            word in "[abA折返しかe\u{3099}\u{301}]{1,5}",
            texts in composed_texts(),
        ) {
            let texts = borrowed(&texts);
            let Some(found) = FuzzyQuery::new(&word).matches(&texts) else {
                return Ok(());
            };
            let typed: Vec<char> = word.chars().map(lower).collect();
            let spelled: Vec<usize> = (0..texts.len())
                .filter(|&text| found.positions_in(text).next().is_some())
                .collect();
            prop_assert_eq!(spelled.len(), 1);
            prop_assert_eq!(picked(&found, &texts, spelled[0]), typed);
        }

        /// 語がいくつあっても、どの語も、どれか 1 つの文字列で一致した位置の文字を順に拾ったものの中に順に現れる
        #[test]
        fn every_word_is_spelled_by_the_picked_characters_of_one_text(
            query in composed_text(),
            texts in composed_texts(),
        ) {
            let texts = borrowed(&texts);
            let Some(found) = FuzzyQuery::new(&query).matches(&texts) else {
                return Ok(());
            };
            for word in query.split_whitespace() {
                let word: Vec<char> = word.chars().map(lower).collect();
                prop_assert!(
                    (0..texts.len()).any(|text| is_subsequence_of(&word, &picked(&found, &texts, text))),
                    "{:?} は {:?} のどこにも順に現れない", word, found.positions
                );
            }
        }

        /// 強調する範囲は、書記素の境界で切った、昇順で隣り合わない範囲。一致した位置をすべて含み、
        /// 範囲の中のどの書記素にも一致した位置がある（余分に強調しない）
        #[test]
        fn emphasis_are_whole_graphemes_around_the_matches(
            query in composed_text(),
            texts in composed_texts(),
        ) {
            let texts = borrowed(&texts);
            let Some(found) = FuzzyQuery::new(&query).matches(&texts) else {
                return Ok(());
            };
            for (nth, text) in texts.iter().enumerate() {
                let ranges = emphasis(&found.positions, nth, text);
                let graphemes: Vec<Range<usize>> = text
                    .grapheme_indices(true)
                    .map(|(at, grapheme)| at..at + grapheme.len())
                    .collect();
                prop_assert!(ranges.iter().all(|range| range.start < range.end));
                prop_assert!(ranges.windows(2).all(|pair| pair[0].end < pair[1].start));
                for range in &ranges {
                    prop_assert!(graphemes.iter().any(|g| g.start == range.start));
                    prop_assert!(graphemes.iter().any(|g| g.end == range.end));
                }
                for at in found.positions_in(nth) {
                    prop_assert!(ranges.iter().any(|range| range.contains(&at)));
                }
                for grapheme in graphemes.iter().filter(|g| ranges.iter().any(|r| r.contains(&g.start))) {
                    prop_assert!(found.positions_in(nth).any(|at| grapheme.contains(&at)));
                }
            }
        }

        /// 並べた結果は、一致する候補をちょうど 1 回ずつ含み、点数の高い順
        #[test]
        fn rank_lists_each_match_once_by_score(
            query in text(),
            candidates in prop::collection::vec(texts(), 0..6),
            preferred in prop::collection::vec(0usize..8, 0..4),
        ) {
            let candidates: Vec<Vec<&str>> = candidates.iter().map(|texts| borrowed(texts)).collect();
            let query = FuzzyQuery::new(&query);
            let ranked = rank(&query, &candidates, &preferred);
            let mut indices: Vec<usize> = ranked.iter().map(|ranked| ranked.index).collect();
            let scores: Vec<usize> = indices
                .iter()
                .filter_map(|&index| query.matches(&candidates[index]).map(|found| found.score))
                .collect();
            prop_assert_eq!(scores.len(), indices.len());
            prop_assert!(scores.windows(2).all(|pair| pair[0] >= pair[1]));
            indices.sort_unstable();
            let expected: Vec<usize> = (0..candidates.len())
                .filter(|&index| query.matches(&candidates[index]).is_some())
                .collect();
            prop_assert_eq!(indices, expected);
        }

        /// 同じ候補が 2 つあれば、優先したほうが上
        #[test]
        fn preferred_wins_a_tie(query in text(), texts in texts(), first in any::<bool>()) {
            let candidates = vec![borrowed(&texts), borrowed(&texts)];
            let preferred = usize::from(first);
            let ranked = rank(&FuzzyQuery::new(&query), &candidates, &[preferred]);
            if let Some(top) = ranked.first() {
                prop_assert_eq!(top.index, preferred);
            }
        }
    }
}
