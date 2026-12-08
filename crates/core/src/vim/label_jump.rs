//! 2 文字で跳ぶ（`gs`）の候補と札
//!
//! `gs` のあとに打った文字の並び（打った文字そのまま。正規表現ではない）に合う所（候補）を、画面に見えている所から
//! 全部探し（カーソルの前も後ろも）、候補ごとに 1 文字の札を配る。札を打つと、その候補の頭へ跳ぶ。
//! 候補は頭から終わりまで見えているものだけ（折り返した行の、見えていない所にかかる一致には札を描けない）。
//! ここは画面に触らない関数だけ。キーの受け方は `engine/label_jump.rs`、描くのは Shell。
//!
//! 札の決まり:
//! - 候補のすぐ後ろに続く文字は、札に使わない（打った文字が続きか札かが必ず決まる）。大文字・小文字を区別しない
//!   ときは、続く文字も区別せずに外す
//! - カーソルに近い候補から順に [`LABELS`] を配る（行の隔たりで比べ、同じ行の隔たりなら位置の隔たりで比べる）
//! - 文字を足しても消しても、前に札があった候補は同じ札のまま。ただし、その札が続く文字になったら配り直す
//! - 札が足りない候補には付けない（一致の色だけ塗る。文字を足して候補が減ると付く）
//!
//! 探せるのは ASCII の英数・記号と空白だけ（Normal・Visual では日本語入力がオンでもキーは英数のまま届くので、変換しないと
//! 打てない文字は探せない）。

use std::ops::Range;

use crate::pattern::CaseSensitivity;
use crate::text::{TextSource, floor_char_boundary};

/// 札に使う文字（配る順。ホーム列から）
pub const LABELS: &str = "asdfghjklqwertyuiopzxcvbnm";

/// 1 行で探すのは、見えている所の頭（行頭か、その行の見えている所の頭）からこのバイト数まで（改行のないとても長い
/// 行で、打つたびに遅くならないように）。一致はこの中で終わるものだけ
pub const LINE_LIMIT: usize = 64 * 1024;

/// 続く文字を読むために、探す所より先に読むバイト数（UTF-8 の 1 文字は 4 バイトまで）
const NEXT_CHAR_BYTES: usize = 4;

/// 候補 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpTarget {
    /// 合った所（テキスト全体のバイトオフセット）。跳ぶ先は頭（`range.start`）
    pub range: Range<usize>,
    /// 札。札が足りなければ `None`
    pub label: Option<char>,
}

/// 探して見つけた所（札を配る前）
struct Found {
    range: Range<usize>,
    line: usize,
    /// 一致のすぐ後ろの文字（行末なら `None`）
    next: Option<char>,
}

/// 打った文字の並び `typed` に合う所を、見えている所 `visible`（テキストのバイトの範囲の並び。重なっても、
/// 順が前後してもよい）から探して札を配る（オフセットの順）。候補は頭から終わりまで、つながって見えているもの。
///
/// `case` は大文字・小文字の区別（`/` の検索と同じく ignorecase と smartcase で決めたもの）。`cursor` はカーソル
/// （Visual モードなら選択の動く側の端）で、近い候補から札を配る。`previous` は 1 つ前の候補（文字を足す・消す前）で、
/// 同じ所に始まる候補は、同じ札をそのまま使う。`typed` が空か ASCII でなければ候補はない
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
        let searched = end.min(start + LINE_LIMIT);
        // 続く文字は、見えている所の外でも読む（札にしない文字を決めるため）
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

/// 候補ごとの札（`found` と同じ順）
fn labels(
    found: &[Found],
    case: CaseSensitivity,
    cursor: usize,
    cursor_line: usize,
    previous: &[JumpTarget],
) -> Vec<Option<char>> {
    let continuing: Vec<char> = found
        .iter()
        .filter_map(|found| found.next)
        .map(|next| match case {
            CaseSensitivity::Insensitive => next.to_ascii_lowercase(),
            CaseSensitivity::Sensitive => next,
        })
        .collect();
    let usable = |label: char| !continuing.contains(&label);
    let mut labels: Vec<Option<char>> = vec![None; found.len()];
    let mut used = Vec::new();
    for (index, found) in found.iter().enumerate() {
        let kept = previous
            .binary_search_by_key(&found.range.start, |target| target.range.start)
            .ok()
            .and_then(|at| previous[at].label);
        if let Some(label) = kept
            && usable(label)
            && !used.contains(&label)
        {
            labels[index] = Some(label);
            used.push(label);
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
    let mut free = LABELS
        .chars()
        .filter(|&label| usable(label) && !used.contains(&label));
    for index in nearest {
        if labels[index].is_none() {
            labels[index] = free.next();
        }
    }
    labels
}

/// いちばん近い候補（Enter で跳ぶ先）。比べ方は札を配る順と同じ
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

    /// 候補を「頭のオフセットと札」で並べる（札がなければ `-`）
    fn shown(targets: &[JumpTarget]) -> Vec<(usize, char)> {
        targets
            .iter()
            .map(|target| (target.range.start, target.label.unwrap_or('-')))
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
        // 「ab」の後ろに続く a s d は札にしない（打つと続きになる）
        let text = "aba abs abd ab";
        let targets = found(text, "ab", 0);
        assert_eq!(shown(&targets), [(0, 'f'), (4, 'g'), (8, 'h'), (12, 'j')]);
    }

    #[test]
    fn without_case_a_following_capital_is_left_out_as_its_small_letter() {
        // 小文字だけ打てば大文字も合う。後ろの「A」は札の「a」として使わない
        let targets = found("abA xx", "ab", 0);
        assert_eq!(shown(&targets), [(0, 's')]);
        // 大文字を混ぜれば区別するので、「aB」には合わない。続く「s」だけを外す
        let targets = found("aBs ab", "aB", 0);
        assert_eq!(shown(&targets), [(0, 'a')]);
    }

    #[test]
    fn targets_beyond_the_labels_get_none() {
        let text = "x ".repeat(LABELS.len() + 2);
        let targets = found(&text, "x", 0);
        assert_eq!(targets.len(), LABELS.len() + 2);
        let labelled = targets
            .iter()
            .filter(|target| target.label.is_some())
            .count();
        assert_eq!(labelled, LABELS.len());
        // 遠い 2 つ（最後の 2 つ）に札がない
        assert!(
            targets[LABELS.len()..]
                .iter()
                .all(|target| target.label.is_none())
        );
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
        // 消して戻っても、残っていた候補の札は同じ。ほかの候補には空いている札を近い順に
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
        assert_eq!(starts(&[3..4, 4..5]), [3]);
        // 一致の途中で切れて、間が見えていない
        assert_eq!(starts(&[0..4, 5..8]), [0, 6]);
        assert_eq!(starts(&[]), Vec::<usize>::new());
    }

    #[test]
    fn matches_overlap_and_may_be_under_the_cursor() {
        assert_eq!(shown(&found("aaa", "aa", 0)), [(0, 's'), (1, 'd')]);
    }

    #[test]
    fn non_ascii_text_is_passed_over_and_cannot_be_typed() {
        // 絵文字・日本語を飛ばして合わせる。後ろの文字が ASCII でなくても札は配る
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
        // 続く文字（x と「あ」と行末）は札にしない。近い順に a から
        assert_eq!(shown(&targets[..2]), [(0, 'a'), (1, 's')]);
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
    /// テキストと足す文字には札の字（s d）も混ぜて、札にしたい字が続く文字とぶつかるようにする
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
        /// 札は重ならず、どの札も候補に続く文字（区別しないなら小文字にしたもの）と同じでない。候補は見えている所に
        /// 収まる、打った並びに合う文字の境界の所。見えている所の中の合う所は全部候補にする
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
            let labels: Vec<char> = targets.iter().filter_map(|target| target.label).collect();
            let mut unique = labels.clone();
            unique.sort_unstable();
            unique.dedup();
            prop_assert_eq!(unique.len(), labels.len());
            for label in &labels {
                prop_assert!(!continuing.contains(label), "{:?} は続く文字", label);
            }
            // 札のない候補があるのは、使える札を使い切ったときだけ
            if targets.iter().any(|target| target.label.is_none()) {
                for label in LABELS.chars() {
                    prop_assert!(labels.contains(&label) || continuing.contains(&label));
                }
            }
            for target in &targets {
                prop_assert!(text.is_char_boundary(target.range.start));
                prop_assert!(visible.start <= target.range.start && target.range.end <= visible.end);
                let matched = text.slice(target.range.clone());
                match case {
                    CaseSensitivity::Sensitive => prop_assert_eq!(&matched, &typed),
                    CaseSensitivity::Insensitive => prop_assert!(matched.eq_ignore_ascii_case(&typed)),
                }
            }
            // 見落としがない（見えている所に収まる合う所は全部候補。テキストは短いので行の長さの上限は効かない）
            let all = text.slice(0..text.len());
            let end = visible.end.min(text.len());
            let expected: Vec<usize> = (visible.start..end)
                .filter(|&at| at + typed.len() <= end)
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

        /// 文字を足しても消しても、前に札があった候補は、その札が続く文字にならない限り同じ札のまま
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
                for target in &after {
                    let kept = before
                        .iter()
                        .find(|old| old.range.start == target.range.start)
                        .and_then(|old| old.label);
                    if let Some(kept) = kept
                        && !continuing.contains(&kept)
                    {
                        prop_assert_eq!(target.label, Some(kept), "{:?} → {:?}", from, to);
                    }
                }
            }
        }
    }
}
