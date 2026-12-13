//! ラベルジャンプ（`gs`）の候補とラベル
//!
//! `gs` のあとに打った文字の並び（打った文字そのまま。正規表現ではない）に合う所（候補）を、画面に見えている所から
//! 全部探し（カーソルの前も後ろも）、候補ごとにラベル（1 文字か 2 文字）を配る。ラベルを打つと、その候補の頭へ跳ぶ。
//! 候補は頭から終わりまで見えていて、ラベルを重ねるすぐ後ろの文字（行末なら改行の所）も見えているものだけ（折り返した
//! 行の見えていない所にかかる一致と、右の端ちょうどで終わる一致には、ラベルを描けない）。
//! ここは画面に触らない関数だけ。キーの受け方は `engine/label_jump.rs`、描くのは Shell。
//!
//! ラベルの決まり:
//! - 候補のすぐ後ろに続く文字は、ラベルに使わない（打った文字が続きかラベルかが必ず決まる）。大文字・小文字を区別しない
//!   ときは、続く文字も区別せずに外す
//! - カーソルに近い候補から順に [`LABELS`] を配る（行の隔たりで比べ、同じ行の隔たりなら位置の隔たりで比べる）
//! - 1 文字のラベルで足りなければ、2 文字のラベル（[`Label::Two`]。頭の文字と 2 文字目）を混ぜる: 使える字（続く文字でない
//!   [`LABELS`]）の後ろから頭に回し、近い候補から 1 文字のラベル、残りの候補に 2 文字のラベルを配る。頭に回した字は 1 文字のラベルに
//!   使わない（打った字が 1 文字のラベルか頭かが必ず決まる）。2 文字目は [`LABELS`] の全部（頭を打てばラベルを打っていると
//!   決まるので、続く文字でもよい）。頭に回す字は、全部の候補にラベルが付く最も少ない数にする（1 文字のラベルをなるべく残す）
//! - 文字を足しても消しても、前にラベルがあった候補は同じラベルのまま。ただし、そのラベルが続く文字になったら配り直す。
//!   2 文字のラベルが混ざるときは、前のラベルが今の配り方でも使える（1 文字のラベルなら頭に回した字でない・2 文字のラベルなら頭が
//!   今も頭）ときだけ同じラベルのまま（候補の数で頭に回す字の数が変わるので、1 文字だけのときほどは残らない）
//! - ラベルが足りない候補には付けない（一致の色だけ塗る。使える字を全部頭に回しても足りないとき。文字を足して候補が
//!   減ると付く）
//!
//! 探せるのは ASCII の英数・記号と空白だけ（Normal・Visual では日本語入力がオンでもキーは英数のまま届くので、変換しないと
//! 打てない文字は探せない）。

use std::collections::HashMap;
use std::ops::Range;

use crate::pattern::CaseSensitivity;
use crate::text::{TextSource, floor_char_boundary};

/// ラベルに使う文字（配る順。ホーム列から）
pub const LABELS: &str = "asdfghjklqwertyuiopzxcvbnm";

/// 1 行で探すのは、見えている所の頭（行頭か、その行の見えている所の頭）からこのバイト数まで（改行のないとても長い
/// 行で、打つたびに遅くならないように）。一致はこの中で終わるものだけ
pub const LINE_LIMIT: usize = 64 * 1024;

/// 続く文字を読むために、探す所より先に読むバイト数（UTF-8 の 1 文字は 4 バイトまで）
const NEXT_CHAR_BYTES: usize = 4;

/// ラベル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Label {
    /// 1 文字のラベル
    One(char),
    /// 2 文字のラベル（頭の文字と 2 文字目）。頭の文字は、どの 1 文字のラベルとも違う
    Two(char, char),
}

impl Label {
    /// ラベルの字の数（描くとき、一致の後ろの何文字ぶんに重ねるか）
    #[must_use]
    pub const fn char_count(self) -> usize {
        match self {
            Self::One(_) => 1,
            Self::Two(..) => 2,
        }
    }
}

impl std::fmt::Display for Label {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::One(label) => write!(f, "{label}"),
            Self::Two(head, second) => write!(f, "{head}{second}"),
        }
    }
}

/// 候補 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpTarget {
    /// 合った所（テキスト全体のバイトオフセット）。跳ぶ先は頭（`range.start`）
    pub range: Range<usize>,
    /// ラベル。ラベルが足りなければ `None`
    pub label: Option<Label>,
}

/// 探して見つけた所（ラベルを配る前）
struct Found {
    range: Range<usize>,
    line: usize,
    /// 一致のすぐ後ろの文字（行末なら `None`）
    next: Option<char>,
}

/// 打った文字の並び `typed` に合う所を、見えている所 `visible`（テキストのバイトの範囲の並び。重なっても、
/// 順が前後してもよい）から探してラベルを配る（オフセットの順）。候補は頭から終わりまで、つながって見えていて、すぐ後ろの
/// 文字（行末なら改行）も見えているもの。テキストの終わりで終わる一致は、終わりまで見えていれば候補（ラベルは最後の文字の
/// 右に描く）。
///
/// `case` は大文字・小文字の区別（`/` の検索と同じく ignorecase と smartcase で決めたもの）。`cursor` はカーソル
/// （Visual モードなら選択の動く側の端）で、近い候補からラベルを配る。`previous` は 1 つ前の候補（文字を足す・消す前）で、
/// 同じ所に始まる候補は、同じラベルをそのまま使う。`typed` が空か ASCII でなければ候補はない
#[must_use]
pub fn targets<T: TextSource + ?Sized>(
    text: &T,
    visible: &[Range<usize>],
    typed: &str,
    case: CaseSensitivity,
    cursor: usize,
    previous: &[JumpTarget],
) -> Vec<JumpTarget> {
    let found = find(text, visible, typed, case);
    let labels = labels(&found, case, cursor, text.line_of(cursor), previous);
    found
        .into_iter()
        .zip(labels)
        .map(|(found, label)| JumpTarget {
            range: found.range,
            label,
        })
        .collect()
}

/// 見えている所を、頭の順に、重なる・つながるものをまとめて並べる（テキストの長さまで）
fn merged(visible: &[Range<usize>], length: usize) -> Vec<Range<usize>> {
    let mut sorted: Vec<Range<usize>> = visible
        .iter()
        .map(|range| range.start.min(length)..range.end.min(length))
        .filter(|range| !range.is_empty())
        .collect();
    sorted.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in sorted {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// `typed` に合う所を、`visible` の中から位置の順に全部（重なってもよい）
fn find<T: TextSource + ?Sized>(
    text: &T,
    visible: &[Range<usize>],
    typed: &str,
    case: CaseSensitivity,
) -> Vec<Found> {
    let needle = typed.as_bytes();
    if needle.is_empty() || !typed.is_ascii() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for range in merged(visible, text.len()) {
        find_in(text, &range, needle, case, &mut found);
    }
    found
}

/// `needle` に合う所を、つながって見えている所 `visible` の中から探して `found` に足す
fn find_in<T: TextSource + ?Sized>(
    text: &T,
    visible: &Range<usize>,
    needle: &[u8],
    case: CaseSensitivity,
    found: &mut Vec<Found>,
) {
    let from = floor_char_boundary(text, visible.start);
    let to = visible.end;
    let last = text.line_count() - 1;
    for line in text.line_of(from)..=text.line_of(to) {
        let line_end = if line < last {
            text.line_start(line + 1) - 1
        } else {
            text.len()
        };
        let start = text.line_start(line).max(from);
        let end = line_end.min(to);
        if start >= end {
            continue;
        }
        // 一致は、ラベルを重ねるすぐ後ろの文字まで見えているものだけ。見えている所が行末より前（改行の所も含めて）で
        // 終わるなら、その終わりで終わる一致は外す。テキストの終わりで終わる一致は外さない
        let last_end = if end == to && to < text.len() {
            end - 1
        } else {
            end
        };
        let searched = last_end.min(start + LINE_LIMIT);
        // 続く文字は、見えている所の外でも読む（ラベルにしない文字を決めるため）
        let mut read = line_end.min(searched + NEXT_CHAR_BYTES);
        while !text.is_char_boundary(read) {
            read -= 1;
        }
        let window = text.slice(start..read);
        let bytes = window.as_bytes();
        let limit = (searched - start).min(bytes.len());
        // ASCII のバイトは文字の途中に現れないので、合った所の頭と終わりは文字の境界
        for at in 0..(limit + 1).saturating_sub(needle.len()) {
            let candidate = &bytes[at..at + needle.len()];
            let same = match case {
                CaseSensitivity::Sensitive => candidate == needle,
                CaseSensitivity::Insensitive => candidate.eq_ignore_ascii_case(needle),
            };
            if same {
                let after = at + needle.len();
                found.push(Found {
                    range: start + at..start + after,
                    line,
                    next: window[after..].chars().next(),
                });
            }
        }
    }
}

/// 候補ごとのラベル（`found` と同じ順）
fn labels(
    found: &[Found],
    case: CaseSensitivity,
    cursor: usize,
    cursor_line: usize,
    previous: &[JumpTarget],
) -> Vec<Option<Label>> {
    let continuing: Vec<char> = found
        .iter()
        .filter_map(|found| found.next)
        .map(|next| match case {
            CaseSensitivity::Insensitive => next.to_ascii_lowercase(),
            CaseSensitivity::Sensitive => next,
        })
        .collect();
    let usable: Vec<char> = LABELS
        .chars()
        .filter(|label| !continuing.contains(label))
        .collect();
    let pool = pool(&usable, found.len());
    let place: HashMap<Label, usize> = pool
        .iter()
        .enumerate()
        .map(|(index, &label)| (label, index))
        .collect();
    let mut used = vec![false; pool.len()];
    let mut labels: Vec<Option<Label>> = vec![None; found.len()];
    for (index, found) in found.iter().enumerate() {
        let kept = previous
            .binary_search_by_key(&found.range.start, |target| target.range.start)
            .ok()
            .and_then(|at| previous[at].label)
            .and_then(|label| Some((label, *place.get(&label)?)));
        if let Some((label, at)) = kept
            && !used[at]
        {
            labels[index] = Some(label);
            used[at] = true;
        }
    }
    let mut nearest: Vec<usize> = (0..found.len()).collect();
    nearest.sort_by_key(|&index| {
        let found = &found[index];
        (
            found.line.abs_diff(cursor_line),
            found.range.start.abs_diff(cursor),
            found.range.start,
        )
    });
    let mut free = pool
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(&label, _)| label);
    for index in nearest {
        if labels[index].is_none() {
            labels[index] = free.next();
        }
    }
    labels
}

/// `count` 個の候補に配るラベル（配る順）。`usable` はラベルに使える字（続く文字でないもの。[`LABELS`] の順）。
/// 足りる限り 1 文字のラベルだけ。足りなければ `usable` の後ろから頭に回し、全部にラベルが付く最も少ない数にする
/// （全部を頭に回しても足りなければ全部）
fn pool(usable: &[char], count: usize) -> Vec<Label> {
    let seconds = LABELS.chars().count();
    let heads = (0..=usable.len())
        .find(|&heads| usable.len() - heads + heads * seconds >= count)
        .unwrap_or(usable.len());
    let (singles, heads) = usable.split_at(usable.len() - heads);
    singles
        .iter()
        .map(|&label| Label::One(label))
        .chain(
            heads
                .iter()
                .flat_map(|&head| LABELS.chars().map(move |second| Label::Two(head, second))),
        )
        .collect()
}

/// いちばん近い候補（Enter で跳ぶ先）。比べ方はラベルを配る順と同じ
#[must_use]
pub fn nearest<'t, T: TextSource + ?Sized>(
    text: &T,
    targets: &'t [JumpTarget],
    cursor: usize,
) -> Option<&'t JumpTarget> {
    let cursor_line = text.line_of(cursor);
    targets.iter().min_by_key(|target| {
        (
            text.line_of(target.range.start).abs_diff(cursor_line),
            target.range.start.abs_diff(cursor),
            target.range.start,
        )
    })
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "見えている所（範囲の並び）が 1 つだけの例を書く"
)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::text::StringText;

    fn everything(text: &StringText) -> Vec<Range<usize>> {
        vec![0..text.len()]
    }

    /// 候補を「頭のオフセットとラベル」で並べる（ラベルがなければ `-`。2 文字のラベルは `+`: 1 文字のラベルだけの例に使う）
    fn shown(targets: &[JumpTarget]) -> Vec<(usize, char)> {
        targets
            .iter()
            .map(|target| {
                let label = match target.label {
                    Some(Label::One(label)) => label,
                    Some(Label::Two(..)) => '+',
                    None => '-',
                };
                (target.range.start, label)
            })
            .collect()
    }

    /// ラベルを書いた字で（ラベルがなければ空）
    fn written(targets: &[JumpTarget]) -> Vec<String> {
        targets
            .iter()
            .map(|target| {
                target
                    .label
                    .map_or_else(String::new, |label| label.to_string())
            })
            .collect()
    }

    fn found(text: &str, typed: &str, cursor: usize) -> Vec<JumpTarget> {
        let text = StringText::new(text);
        let case = crate::vim::state::CaseOptions::default().sensitivity(typed);
        targets(&text, &everything(&text), typed, case, cursor, &[])
    }

    #[test]
    fn labels_go_to_the_nearest_targets_first() {
        // カーソルは 2 行目の頭。同じ行の候補、上と下の行の候補の順。上下が同じ隔たりなら、近い位置から
        let text = "ab ab\nab x ab\nab";
        assert_eq!(
            shown(&found(text, "ab", 6)),
            [(0, 'f'), (3, 'd'), (6, 'a'), (11, 's'), (14, 'g')]
        );
    }

    #[test]
    fn a_character_that_follows_a_target_is_not_a_label() {
        // 「ab」の後ろに続く a s d はラベルにしない（打つと続きになる）
        let text = "aba abs abd ab";
        let targets = found(text, "ab", 0);
        assert_eq!(shown(&targets), [(0, 'f'), (4, 'g'), (8, 'h'), (12, 'j')]);
    }

    #[test]
    fn without_case_a_following_capital_is_left_out_as_its_small_letter() {
        // 小文字だけ打てば大文字も合う。後ろの「A」はラベルの「a」として使わない
        let targets = found("abA xx", "ab", 0);
        assert_eq!(shown(&targets), [(0, 's')]);
        // 大文字を混ぜれば区別するので、「aB」には合わない。続く「s」だけを外す
        let targets = found("aBs ab", "aB", 0);
        assert_eq!(shown(&targets), [(0, 'a')]);
    }

    /// 続く大文字が、それ自体も候補のとき（「aA」で「a」）。続く「A」は小文字の「a」としてラベルから外し、
    /// 行末で終わる候補にもラベルを配る（重なる 2 つの候補に s と d）
    #[test]
    fn a_following_capital_that_is_also_a_target_is_left_out_as_its_small_letter() {
        assert_eq!(shown(&found("aA", "a", 0)), [(0, 's'), (1, 'd')]);
    }

    /// 1 文字のラベルで足りなければ、使える字の後ろ（m）を頭に回し、近い候補から 1 文字のラベル（m を除く 25 字）、
    /// 残りに 2 文字のラベル
    #[test]
    fn two_letter_labels_are_mixed_in_when_one_letter_is_not_enough() {
        let text = "x ".repeat(LABELS.len() + 2);
        let targets = found(&text, "x", 0);
        assert_eq!(targets.len(), LABELS.len() + 2);
        let written = written(&targets);
        let singles: Vec<String> = LABELS
            .chars()
            .filter(|&label| label != 'm')
            .map(String::from)
            .collect();
        assert_eq!(written[..25], singles[..]);
        assert_eq!(written[25..], ["ma", "ms", "md"]);
    }

    /// 頭に回す字は、全部にラベルが付く最も少ない数。続く文字（s）は頭にも 1 文字のラベルにも使わないが、2 文字目には使う
    #[test]
    fn as_few_heads_as_needed_and_none_continues_a_target() {
        // 「xs」の候補が 60 個。使える字は s を除く 25 字で、頭が 2 つ（n と m）なら 23 + 52 = 75 個
        let text = "xs ".repeat(60);
        let targets = found(&text, "x", 0);
        let written = written(&targets);
        assert!(written.iter().all(|label| !label.is_empty()));
        let heads: Vec<char> = targets
            .iter()
            .filter_map(|target| match target.label {
                Some(Label::Two(head, _)) => Some(head),
                _ => None,
            })
            .collect();
        assert_eq!(heads.first(), Some(&'n'));
        assert_eq!(heads.last(), Some(&'m'));
        assert!(written.iter().all(|label| !label.starts_with('s')));
        assert!(
            written
                .iter()
                .all(|label| label.len() == 2 || !"nm".contains(label.as_str()))
        );
        assert_eq!(written[23], "na");
        assert_eq!(written[24], "ns");
    }

    #[test]
    fn targets_beyond_the_labels_get_none() {
        // 使える字を全部頭に回しても（26 × 26）足りない
        let all = LABELS.len() * LABELS.len();
        let text = "x ".repeat(all + 2);
        let targets = found(&text, "x", 0);
        assert_eq!(targets.len(), all + 2);
        // 遠い 2 つ（最後の 2 つ）にラベルがない
        assert!(
            targets[..all]
                .iter()
                .all(|target| matches!(target.label, Some(Label::Two(..))))
        );
        assert!(targets[all..].iter().all(|target| target.label.is_none()));
    }

    /// 2 文字のラベルが混ざるときも、前のラベルが今の配り方で使えれば同じラベルのまま
    #[test]
    fn a_two_letter_label_is_kept_while_its_head_stays_a_head() {
        // 「xa」「xb」が交互に 20 個ずつ。「x」なら 40 個で頭は m の 1 つ、「xb」なら 20 個で 1 文字のラベルだけ
        let text = StringText::new("xa xb ".repeat(20));
        let visible = everything(&text);
        let case = CaseSensitivity::Insensitive;
        let first = targets(&text, &visible, "x", case, 0, &[]);
        let second = targets(&text, &visible, "x ", case, 0, &first);
        assert_eq!(second, []);
        // 頭のままなら 2 文字のラベルは残る（打った並びを変えずに、前のラベルから決め直す）
        let again = targets(&text, &visible, "x", case, 0, &first);
        assert_eq!(again, first);
        let narrower = targets(&text, &visible, "xb", case, 0, &first);
        assert!(
            narrower
                .iter()
                .all(|target| matches!(target.label, Some(Label::One(_))))
        );
        // 1 文字のラベルだった候補は同じラベルのまま
        for target in &narrower {
            let before = first
                .iter()
                .find(|old| old.range.start == target.range.start);
            if let Some(Label::One(label)) = before.and_then(|old| old.label) {
                assert_eq!(target.label, Some(Label::One(label)));
            }
        }
    }

    #[test]
    fn a_target_keeps_its_label_while_typing() {
        let text = StringText::new("abx aby abz");
        let visible = everything(&text);
        let first = targets(&text, &visible, "a", CaseSensitivity::Insensitive, 8, &[]);
        assert_eq!(shown(&first), [(0, 'd'), (4, 's'), (8, 'a')]);
        let second = targets(
            &text,
            &visible,
            "ab",
            CaseSensitivity::Insensitive,
            8,
            &first,
        );
        assert_eq!(shown(&second), [(0, 'd'), (4, 's'), (8, 'a')]);
        let third = targets(
            &text,
            &visible,
            "aby",
            CaseSensitivity::Insensitive,
            8,
            &second,
        );
        assert_eq!(shown(&third), [(4, 's')]);
        // 消して戻っても、残っていた候補のラベルは同じ。ほかの候補には空いているラベルを近い順に
        let back = targets(
            &text,
            &visible,
            "ab",
            CaseSensitivity::Insensitive,
            8,
            &third,
        );
        assert_eq!(shown(&back), [(0, 'd'), (4, 's'), (8, 'a')]);
    }

    #[test]
    fn a_kept_label_that_now_continues_a_target_is_given_again() {
        // 「a」で 4 の候補が「s」をもらう。「ab」にすると 0 の候補の後ろが「s」になるので、4 の候補は配り直す
        let text = StringText::new("abs ab");
        let visible = everything(&text);
        let first = targets(&text, &visible, "a", CaseSensitivity::Insensitive, 0, &[]);
        assert_eq!(shown(&first), [(0, 'a'), (4, 's')]);
        let second = targets(
            &text,
            &visible,
            "ab",
            CaseSensitivity::Insensitive,
            0,
            &first,
        );
        assert_eq!(shown(&second), [(0, 'a'), (4, 'd')]);
    }

    #[test]
    fn only_what_is_visible_is_searched() {
        let text = StringText::new("ab\nab\nab\nab");
        let targets = targets(&text, &[3..9], "ab", CaseSensitivity::Insensitive, 3, &[]);
        assert_eq!(shown(&targets), [(3, 'a'), (6, 's')]);
        // テキストの長さを越えた所は末尾まで
        let text = StringText::new("ab");
        let beyond = super::targets(&text, &[0..99], "ab", CaseSensitivity::Insensitive, 0, &[]);
        assert_eq!(shown(&beyond), [(0, 'a')]);
    }

    /// 折り返した行の途中から見えているとき・途中まで見えているときは、見えている所に収まる一致だけ。
    /// 見えている所の端にかかる一致は外す
    #[test]
    fn a_match_cut_by_the_visible_edge_is_left_out() {
        let text = StringText::new("ab ab ab ab");
        let case = CaseSensitivity::Insensitive;
        // 3 から 10 まで見えている（頭の「ab」と、末尾の「ab」の「b」は見えない）
        let targets = targets(&text, &[3..10], "ab", case, 3, &[]);
        assert_eq!(shown(&targets), [(3, 'a'), (6, 's')]);
        // 一致の途中から見えていれば、その一致は外す
        let starts: Vec<usize> = super::targets(&text, &[1..11], "ab", case, 3, &[])
            .iter()
            .map(|target| target.range.start)
            .collect();
        assert_eq!(starts, [3, 6, 9]);
    }

    /// 見えている所が離れていれば（折り返さない長い行を横にスクロールしている）、それぞれの中だけ。
    /// 順が前後しても、重なっても、つながっていても同じ（つながった所をまたぐ一致は候補）
    #[test]
    fn visible_parts_are_searched_one_by_one() {
        let text = StringText::new("ab ab ab\nab ab ab");
        let case = CaseSensitivity::Insensitive;
        let starts = |visible: &[Range<usize>]| -> Vec<usize> {
            targets(&text, visible, "ab", case, 0, &[])
                .iter()
                .map(|target| target.range.start)
                .collect()
        };
        assert_eq!(starts(&[3..6, 12..15]), [3, 12]);
        assert_eq!(starts(&[12..15, 3..6]), [3, 12]);
        assert_eq!(starts(&[3..5, 4..6]), [3]);
        assert_eq!(starts(&[3..4, 4..6]), [3]);
        // 一致の途中で切れて、間が見えていない
        assert_eq!(starts(&[0..4, 5..9]), [0, 6]);
        assert_eq!(starts(&[]), Vec::<usize>::new());
    }

    /// ラベルを重ねるすぐ後ろの文字（行末なら改行）が見えていない一致は外す（右の端ちょうどで終わる一致）。
    /// テキストの終わりで終わる一致は、終わりまで見えていれば候補
    #[test]
    fn a_match_needs_the_character_after_it_to_be_visible() {
        let text = StringText::new("ab ab ab\nab ab ab");
        let case = CaseSensitivity::Insensitive;
        let starts = |visible: &[Range<usize>]| -> Vec<usize> {
            targets(&text, visible, "ab", case, 0, &[])
                .iter()
                .map(|target| target.range.start)
                .collect()
        };
        // 3 の「ab」のすぐ後ろの空白が見えていない
        assert_eq!(starts(&[0..5]), [0]);
        assert_eq!(starts(&[0..6]), [0, 3]);
        // 行末の「ab」は、改行の所まで見えていれば候補
        assert_eq!(starts(&[0..8]), [0, 3]);
        assert_eq!(starts(&[0..9]), [0, 3, 6]);
        // テキストの終わりの「ab」
        assert_eq!(starts(&[9..17]), [9, 12, 15]);
        assert_eq!(starts(&[9..16]), [9, 12]);
    }

    #[test]
    fn matches_overlap_and_may_be_under_the_cursor() {
        assert_eq!(shown(&found("aaa", "aa", 0)), [(0, 's'), (1, 'd')]);
    }

    #[test]
    fn non_ascii_text_is_passed_over_and_cannot_be_typed() {
        // 絵文字・日本語を飛ばして合わせる。後ろの文字が ASCII でなくてもラベルは配る
        let text = "😀ab あab\u{301}";
        let targets = found(text, "ab", 0);
        assert_eq!(shown(&targets), [(4, 'a'), (10, 's')]);
        assert_eq!(found(text, "あ", 0), []);
        assert_eq!(found(text, "", 0), []);
    }

    #[test]
    fn a_long_line_is_searched_only_at_its_start() {
        let mut line = "x".repeat(LINE_LIMIT - 2);
        line.push_str("abab");
        let targets = found(&line, "ab", 0);
        // 64KB で終わる 1 つ目だけ（2 つ目は越える）。越えた所の「a」も続く文字として外す
        assert_eq!(shown(&targets), [(LINE_LIMIT - 2, 's')]);
    }

    /// 64KB の切れ目が全角の字の途中に来ても、字の境界で読む。切れ目の手前までの一致は全部、次の行も探す
    #[test]
    fn a_long_line_cut_inside_a_wide_character() {
        let mut text = "x".repeat(LINE_LIMIT - 1);
        // 1 つ目の「あ」が LINE_LIMIT - 1 から LINE_LIMIT + 2 まで（切れ目をまたぐ）
        text.push_str("ああ\nx");
        let targets = found(&text, "x", 0);
        assert_eq!(targets.len(), LINE_LIMIT);
        assert_eq!(
            targets[LINE_LIMIT - 2].range,
            LINE_LIMIT - 2..LINE_LIMIT - 1
        );
        // 次の行の「x」
        let next_line = LINE_LIMIT - 1 + "ああ\n".len();
        assert_eq!(targets[LINE_LIMIT - 1].range, next_line..next_line + 1);
        // 候補が多いので、続く文字（x と「あ」と行末）でない 25 字を全部頭に回す。近い順に aa から
        assert_eq!(written(&targets[..2]), ["aa", "as"]);
        assert!(
            targets[25 * LABELS.len()..]
                .iter()
                .all(|target| target.label.is_none())
        );
    }

    #[test]
    fn the_nearest_target_is_on_the_nearest_line() {
        let text = StringText::new("ab\nxxxxxxxxx ab\nab");
        let targets = targets(
            &text,
            &everything(&text),
            "ab",
            CaseSensitivity::Insensitive,
            5,
            &[],
        );
        let nearest = nearest(&text, &targets, 5).map(|target| target.range.start);
        assert_eq!(nearest, Some(13));
        assert_eq!(super::nearest(&text, &[], 5), None);
    }

    /// 候補のすぐ後ろの文字（行末の改行も。区別しないなら小文字にしたもの）
    fn continuing(text: &StringText, targets: &[JumpTarget], case: CaseSensitivity) -> Vec<char> {
        targets
            .iter()
            .filter_map(|target| text.slice(target.range.end..text.len()).chars().next())
            .map(|next| match case {
                CaseSensitivity::Insensitive => next.to_ascii_lowercase(),
                CaseSensitivity::Sensitive => next,
            })
            .collect()
    }

    /// 探す文字・テキスト（絵文字・結合文字・タブ・全角を混ぜる）・見えている所（頭と長さのバイト）・カーソルを適当に作る。
    /// テキストと足す文字にはラベルの字（s d）も混ぜて、ラベルにしたい字が続く文字とぶつかるようにする
    fn case_strategy() -> impl Strategy<Value = (String, String, String, usize, usize, usize)> {
        (
            "[absdABSD😀\u{301}\t あ\n]{0,80}",
            "[abAB ]{1,2}",
            "[absdAB]{0,2}",
            0usize..100,
            0usize..100,
            0usize..100,
        )
    }

    proptest! {
        /// ラベルは重ならず、どのラベルも候補に続く文字（区別しないなら小文字にしたもの）と同じでない。候補は見えている所に
        /// すぐ後ろの文字まで収まる（テキストの終わりで終わるものは終わりまで）、打った並びに合う文字の境界の所。見えている所の
        /// 中のそういう所は全部候補にする
        #[test]
        fn labels_are_unique_and_never_continue_a_target(
            (text, typed, _, cursor, first, count) in case_strategy()
        ) {
            let text = StringText::new(text);
            let first = floor_char_boundary(&text, first.min(text.len()));
            let visible = first..first + count;
            let cursor = floor_char_boundary(&text, cursor.min(text.len()));
            let case = crate::vim::state::CaseOptions::default().sensitivity(&typed);
            let targets = targets(&text, std::slice::from_ref(&visible), &typed, case, cursor, &[]);
            let continuing = continuing(&text, &targets, case);
            let labels: Vec<Label> = targets.iter().filter_map(|target| target.label).collect();
            let mut unique: Vec<String> = labels.iter().map(ToString::to_string).collect();
            unique.sort_unstable();
            unique.dedup();
            prop_assert_eq!(unique.len(), labels.len());
            let singles: Vec<char> = labels
                .iter()
                .filter_map(|label| match label {
                    Label::One(label) => Some(*label),
                    Label::Two(..) => None,
                })
                .collect();
            let heads: Vec<char> = labels
                .iter()
                .filter_map(|label| match label {
                    Label::Two(head, _) => Some(*head),
                    Label::One(_) => None,
                })
                .collect();
            // 1 文字のラベルも頭も続く文字でなく、頭は 1 文字のラベルと重ならない（打った字がどれか必ず決まる）
            for label in singles.iter().chain(&heads) {
                prop_assert!(!continuing.contains(label), "{:?} は続く文字", label);
                prop_assert!(LABELS.contains(*label));
            }
            for head in &heads {
                prop_assert!(!singles.contains(head), "{:?} は 1 文字のラベルで頭", head);
            }
            let usable = LABELS.chars().filter(|label| !continuing.contains(label)).count();
            if heads.is_empty() {
                // 1 文字のラベルで足りるなら 2 文字のラベルは使わない
                prop_assert!(targets.len() > usable || targets.iter().all(|target| target.label.is_some()));
            } else {
                // 2 文字のラベルを使うのは 1 文字のラベルで足りないときだけで、頭に回す字は最も少ない
                prop_assert!(targets.len() > usable);
                let mut distinct = heads.clone();
                distinct.sort_unstable();
                distinct.dedup();
                let fewer = distinct.len() - 1;
                prop_assert!(usable - fewer + fewer * LABELS.len() < targets.len());
            }
            // ラベルのない候補があるのは、使える字を全部頭に回しても足りないときだけ
            if targets.iter().any(|target| target.label.is_none()) {
                prop_assert!(targets.len() > usable * LABELS.len());
            }
            for target in &targets {
                prop_assert!(text.is_char_boundary(target.range.start));
                prop_assert!(visible.start <= target.range.start);
                prop_assert!(
                    target.range.end < visible.end
                        || (target.range.end == visible.end && visible.end == text.len())
                );
                let matched = text.slice(target.range.clone());
                match case {
                    CaseSensitivity::Sensitive => prop_assert_eq!(&matched, &typed),
                    CaseSensitivity::Insensitive => prop_assert!(matched.eq_ignore_ascii_case(&typed)),
                }
            }
            // 見落としがない（見えている所にすぐ後ろの文字まで収まる合う所は全部候補。テキストは短いので行の長さの上限は
            // 効かない）
            let all = text.slice(0..text.len());
            let end = visible.end.min(text.len());
            let expected: Vec<usize> = (visible.start..end)
                .filter(|&at| at + typed.len() < end || at + typed.len() == text.len())
                .filter(|&at| all.is_char_boundary(at) && all.is_char_boundary(at + typed.len()))
                .filter(|&at| {
                    let candidate = &all[at..at + typed.len()];
                    match case {
                        CaseSensitivity::Sensitive => candidate == typed,
                        CaseSensitivity::Insensitive => candidate.eq_ignore_ascii_case(&typed),
                    }
                })
                .collect();
            let starts: Vec<usize> = targets.iter().map(|target| target.range.start).collect();
            prop_assert_eq!(starts, expected);
        }

        /// 配るラベルは、使える字のどの組み合わせ・候補の数でも: 重ならず、接頭辞にならない（1 文字のラベルと頭が違う）。
        /// 1 文字のラベルと頭は使える字だけ。足りる限り数は候補以上で、頭に回す字は最も少ない
        #[test]
        fn the_pool_is_prefix_free_and_uses_as_few_heads_as_needed(
            unusable in proptest::collection::vec(proptest::sample::select(LABELS.chars().collect::<Vec<_>>()), 0..26),
            count in 0usize..800,
        ) {
            let usable: Vec<char> = LABELS.chars().filter(|label| !unusable.contains(label)).collect();
            let pool = pool(&usable, count);
            let mut unique = pool.clone();
            unique.sort_unstable_by_key(ToString::to_string);
            unique.dedup();
            prop_assert_eq!(unique.len(), pool.len());
            let mut heads = Vec::new();
            for label in &pool {
                match *label {
                    Label::One(label) => {
                        prop_assert!(usable.contains(&label));
                        prop_assert!(!pool.contains(&Label::Two(label, 'a')));
                    }
                    Label::Two(head, second) => {
                        prop_assert!(usable.contains(&head));
                        prop_assert!(LABELS.contains(second));
                        prop_assert!(!pool.contains(&Label::One(head)));
                        if !heads.contains(&head) {
                            heads.push(head);
                        }
                    }
                }
            }
            let capacity = usable.len() * LABELS.len();
            prop_assert_eq!(pool.len() >= count, count <= capacity.max(usable.len()));
            if let Some(fewer) = heads.len().checked_sub(1) {
                prop_assert!(usable.len() - fewer + fewer * LABELS.len() < count);
            }
        }

        /// 文字を足しても消しても、1 文字のラベルだけのあいだは、前にラベルがあった候補は、そのラベルが続く文字にならない限り
        /// 同じラベルのまま
        #[test]
        fn labels_stay_while_typing(
            (text, typed, more, cursor, _, _) in case_strategy()
        ) {
            let text = StringText::new(text);
            let visible = everything(&text);
            let cursor = floor_char_boundary(&text, cursor.min(text.len()));
            let options = crate::vim::state::CaseOptions::default();
            let longer = format!("{typed}{more}");
            for (from, to) in [(&typed, &longer), (&longer, &typed)] {
                let before = targets(&text, &visible, from, options.sensitivity(from), cursor, &[]);
                let case = options.sensitivity(to);
                let after = targets(&text, &visible, to, case, cursor, &before);
                let continuing = continuing(&text, &after, case);
                let one_letter = |targets: &[JumpTarget]| {
                    targets.iter().all(|target| !matches!(target.label, Some(Label::Two(..))))
                };
                if !one_letter(&before) || !one_letter(&after) {
                    continue;
                }
                for target in &after {
                    let kept = before
                        .iter()
                        .find(|old| old.range.start == target.range.start)
                        .and_then(|old| old.label);
                    if let Some(Label::One(kept)) = kept
                        && !continuing.contains(&kept)
                    {
                        prop_assert_eq!(target.label, Some(Label::One(kept)), "{:?} → {:?}", from, to);
                    }
                }
            }
        }
    }
}
