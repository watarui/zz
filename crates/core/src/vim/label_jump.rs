//! 2 文字で跳ぶ（`gs`）の候補と札
//!
//! `gs` のあとに打った文字の並び（打った文字そのまま。正規表現ではない）に合う所（候補）を、画面に見えている行から
//! 全部探し（カーソルの前も後ろも）、候補ごとに 1 文字の札を配る。札を打つと、その候補の頭へ跳ぶ。
//! ここは画面に触らない関数だけ。キーの受け方は `engine/label_jump.rs`、描くのは Shell。
//!
//! 札の決まり:
//! - 候補のすぐ後ろに続く文字は、札に使わない（打った文字が続きか札かが必ず決まる）。大文字・小文字を区別しない
//!   ときは、続く文字も区別せずに外す
//! - カーソルに近い候補から順に [`LABELS`] を配る（行の隔たりで比べ、同じ行の隔たりなら位置の隔たりで比べる）
//! - 文字を足しても消しても、前に札があった候補は同じ札のまま。ただし、その札が続く文字になったら配り直す
//! - 札が足りない候補には付けない（一致の色だけ塗る。文字を足して候補が減ると付く）
//!
//! 探せるのは ASCII の英数・記号だけ（Normal・Visual では日本語入力がオンでもキーは英数のまま届くので、変換しないと
//! 打てない文字は探せない）。

use std::ops::{Range, RangeInclusive};

use crate::pattern::CaseSensitivity;
use crate::text::TextSource;

/// 札に使う文字（配る順。ホーム列から）
pub const LABELS: &str = "asdfghjklqwertyuiopzxcvbnm";

/// 1 行で探すのは、行頭からこのバイト数まで（改行のないとても長い行で、打つたびに遅くならないように）。
/// 一致はこの中で終わるものだけ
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

/// 打った文字の並び `typed` に合う所を、行 `lines` から探して札を配る（オフセットの順）。
///
/// `case` は大文字・小文字の区別（`/` の検索と同じく ignorecase と smartcase で決めたもの）。`cursor` はカーソル
/// （Visual モードなら選択の動く側の端）で、近い候補から札を配る。`previous` は 1 つ前の候補（文字を足す・消す前）で、
/// 同じ所に始まる候補は、同じ札をそのまま使う。`typed` が空か ASCII でなければ候補はない
#[must_use]
pub fn targets<T: TextSource + ?Sized>(
    text: &T,
    lines: &RangeInclusive<usize>,
    typed: &str,
    case: CaseSensitivity,
    cursor: usize,
    previous: &[JumpTarget],
) -> Vec<JumpTarget> {
    let found = find(text, lines, typed, case);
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

/// `typed` に合う所を、行の順・行の中の位置の順に全部（重なってもよい）
fn find<T: TextSource + ?Sized>(
    text: &T,
    lines: &RangeInclusive<usize>,
    typed: &str,
    case: CaseSensitivity,
) -> Vec<Found> {
    let needle = typed.as_bytes();
    if needle.is_empty() || !typed.is_ascii() {
        return Vec::new();
    }
    let last = text.line_count() - 1;
    let mut found = Vec::new();
    for line in *lines.start()..=(*lines.end()).min(last) {
        let start = text.line_start(line);
        let end = if line < last {
            text.line_start(line + 1) - 1
        } else {
            text.len()
        };
        let searched = end.min(start + LINE_LIMIT);
        let mut read = end.min(searched + NEXT_CHAR_BYTES);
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
    found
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
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::text::StringText;

    fn all_lines(text: &StringText) -> RangeInclusive<usize> {
        0..=text.line_count() - 1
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
        targets(&text, &all_lines(&text), typed, case, cursor, &[])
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
        let lines = all_lines(&text);
        let first = targets(&text, &lines, "a", CaseSensitivity::Insensitive, 8, &[]);
        assert_eq!(shown(&first), [(0, 'd'), (4, 's'), (8, 'a')]);
        let second = targets(&text, &lines, "ab", CaseSensitivity::Insensitive, 8, &first);
        assert_eq!(shown(&second), [(0, 'd'), (4, 's'), (8, 'a')]);
        let third = targets(
            &text,
            &lines,
            "aby",
            CaseSensitivity::Insensitive,
            8,
            &second,
        );
        assert_eq!(shown(&third), [(4, 's')]);
        // 消して戻っても、残っていた候補の札は同じ。ほかの候補には空いている札を近い順に
        let back = targets(&text, &lines, "ab", CaseSensitivity::Insensitive, 8, &third);
        assert_eq!(shown(&back), [(0, 'd'), (4, 's'), (8, 'a')]);
    }

    #[test]
    fn a_kept_label_that_now_continues_a_target_is_given_again() {
        // 「a」で 4 の候補が「s」をもらう。「ab」にすると 0 の候補の後ろが「s」になるので、4 の候補は配り直す
        let text = StringText::new("abs ab");
        let lines = all_lines(&text);
        let first = targets(&text, &lines, "a", CaseSensitivity::Insensitive, 0, &[]);
        assert_eq!(shown(&first), [(0, 'a'), (4, 's')]);
        let second = targets(&text, &lines, "ab", CaseSensitivity::Insensitive, 0, &first);
        assert_eq!(shown(&second), [(0, 'a'), (4, 'd')]);
    }

    #[test]
    fn only_the_given_lines_are_searched() {
        let text = StringText::new("ab\nab\nab\nab");
        let targets = targets(&text, &(1..=2), "ab", CaseSensitivity::Insensitive, 3, &[]);
        assert_eq!(shown(&targets), [(3, 'a'), (6, 's')]);
        // 行の数を越えた所は最後の行まで
        let text = StringText::new("ab");
        let beyond = super::targets(&text, &(0..=9), "ab", CaseSensitivity::Insensitive, 0, &[]);
        assert_eq!(shown(&beyond), [(0, 'a')]);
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
        let targets = targets(&text, &(0..=2), "ab", CaseSensitivity::Insensitive, 5, &[]);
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

    /// 探す文字・テキスト（絵文字・結合文字・タブ・全角を混ぜる）・見えている行・カーソルを適当に作る。
    /// テキストと足す文字には札の字（s d）も混ぜて、札にしたい字が続く文字とぶつかるようにする
    fn case_strategy() -> impl Strategy<Value = (String, String, String, usize, usize, usize)> {
        (
            "[absdABSD😀\u{301}\t あ\n]{0,80}",
            "[abAB]{1,2}",
            "[absdAB]{0,2}",
            0usize..100,
            0usize..8,
            0usize..8,
        )
    }

    proptest! {
        /// 札は重ならず、どの札も候補に続く文字（区別しないなら小文字にしたもの）と同じでない。候補は見えている行の
        /// 中の、打った並びに合う文字の境界の所
        #[test]
        fn labels_are_unique_and_never_continue_a_target(
            (text, typed, _, cursor, first, count) in case_strategy()
        ) {
            let text = StringText::new(text);
            let last = text.line_count() - 1;
            let lines = first.min(last)..=(first + count).min(last);
            let cursor = crate::text::floor_char_boundary(&text, cursor.min(text.len()));
            let case = crate::vim::state::CaseOptions::default().sensitivity(&typed);
            let targets = targets(&text, &lines, &typed, case, cursor, &[]);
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
                prop_assert!(lines.contains(&text.line_of(target.range.start)));
                let matched = text.slice(target.range.clone());
                match case {
                    CaseSensitivity::Sensitive => prop_assert_eq!(&matched, &typed),
                    CaseSensitivity::Insensitive => prop_assert!(matched.eq_ignore_ascii_case(&typed)),
                }
            }
        }

        /// 文字を足しても消しても、前に札があった候補は、その札が続く文字にならない限り同じ札のまま
        #[test]
        fn labels_stay_while_typing(
            (text, typed, more, cursor, _, _) in case_strategy()
        ) {
            let text = StringText::new(text);
            let lines = all_lines(&text);
            let cursor = crate::text::floor_char_boundary(&text, cursor.min(text.len()));
            let options = crate::vim::state::CaseOptions::default();
            let longer = format!("{typed}{more}");
            for (from, to) in [(&typed, &longer), (&longer, &typed)] {
                let before = targets(&text, &lines, from, options.sensitivity(from), cursor, &[]);
                let case = options.sensitivity(to);
                let after = targets(&text, &lines, to, case, cursor, &before);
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
