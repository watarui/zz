//! 名前を決めた表示幅に切り詰める（タブバーに出すファイル名）。
//!
//! 中ほどを `…` に置き換え、先頭と末尾を残す。ファイル名は拡張子で見分けることが多いので、拡張子は必ず残す。
//! 幅は半角を 1、全角を 2 と数え、書記素クラスタの途中では切らない。

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr;

/// 切り詰めた所に置く印（幅 1）
const ELLIPSIS: char = '…';

/// 拡張子として残す長さの上限（`.` の後ろの文字数）。これより長いものは名前の一部として扱う
const EXTENSION_MAX: usize = 8;

/// 表示幅（半角を 1、全角を 2 と数える。書記素クラスタごとに数えて足す）。
///
/// 表の列の幅の見積もり（`sheet::measure::display_width`。文字ごとのおおまかな数え方）とは数え方が違うので、まとめない:
/// - 結合文字・異体字セレクタ・ゼロ幅の文字は、前の文字と合わせて 1 つの書記素クラスタとして数える（`e` + U+0301 は 1）
/// - つながった絵文字（家族・肌の色つき）は、まとめて 2
/// - 全角かどうかは Unicode の幅の表で決める（`⌚` のような記号も 2）
#[must_use]
pub fn display_width(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// `name` の表示幅が `max` を超えるなら、中ほどを `…` にして `max` 以下にする。超えないならそのまま返す。
///
/// 拡張子（最後の `.` から後ろ。英数字 8 文字までで、英字を含むもの）があれば必ず残し、残りの幅を先頭と末尾に分ける
/// （`very-long-file-name.rs` を 16 桁にすると `very-lon…name.rs`）。
/// 拡張子を残すと先頭が 1 桁も残らないほど `max` が小さいときは、拡張子も名前の一部として切る。
/// `max` が 0 でも `…` は出す（幅 1。何かを省いたことは伝える）
#[must_use]
pub fn shorten_middle(name: &str, max: usize) -> Cow<'_, str> {
    if display_width(name) <= max {
        return Cow::Borrowed(name);
    }
    // すでに末尾を `…` で切ってある名前（無題のタブの名前を写した差分の片側）は、もう一度末尾で切る
    // （中ほどで切ると `…` が 2 つになる）
    if name.ends_with(ELLIPSIS) {
        return shorten_end(name, max);
    }
    // `…` の分を除いた、名前に使える幅
    let budget = max.saturating_sub(1);
    let (stem, extension) = split_extension(name)
        .filter(|(_, extension)| display_width(extension) < budget)
        .unwrap_or((name, ""));
    let kept = budget - display_width(extension);
    // 末尾は、拡張子と合わせて半分まで
    let tail = suffix_within(stem, (budget / 2).saturating_sub(display_width(extension)));
    let head = prefix_within(stem, kept - display_width(tail));
    Cow::Owned(format!("{head}{ELLIPSIS}{tail}{extension}"))
}

/// `text` の表示幅が `max` を超えるなら、末尾を `…` にして `max` 以下にする。超えないならそのまま返す。
///
/// 無題のタブの名前（本文の最初の行）のための切り方で、拡張子を探さない（文の中の `.` は拡張子ではない）。
/// すでに末尾を `…` で切ってある文は、その `…` を除いてから切る（`…` は 1 つ）。
/// `max` が 0 でも `…` は出す（幅 1）
#[must_use]
pub fn shorten_end(text: &str, max: usize) -> Cow<'_, str> {
    if display_width(text) <= max {
        return Cow::Borrowed(text);
    }
    let kept = text.strip_suffix(ELLIPSIS).unwrap_or(text);
    Cow::Owned(format!(
        "{}{ELLIPSIS}",
        prefix_within(kept, max.saturating_sub(1))
    ))
}

/// 名前を、拡張子の前と拡張子（`.` を含む）に分ける。拡張子がなければ `None`。
///
/// `.` で始まるだけの名前（`.rs`）は、前が空で、名前の全体が拡張子として返る。呼ぶ側は、幅に収まらない拡張子を
/// 名前の一部として切るので（切り詰めるのは名前が幅を超えるときだけ）、先頭の `.` をここで除かなくてよい
fn split_extension(name: &str) -> Option<(&str, &str)> {
    let dot = name.rfind('.')?;
    let (stem, extension) = name.split_at(dot);
    let letters = extension.get(1..)?;
    let valid = !letters.is_empty()
        && letters.len() <= EXTENSION_MAX
        && letters.bytes().all(|byte| byte.is_ascii_alphanumeric())
        // 数字だけなら版の番号など（`Note v1.2`）。`7z` `mp3` のように英字を含むものだけ
        && letters.bytes().any(|byte| byte.is_ascii_alphabetic());
    valid.then_some((stem, extension))
}

/// 先頭から、幅が `width` を超えないところまで
fn prefix_within(text: &str, width: usize) -> &str {
    let mut used = 0;
    let end = text
        .grapheme_indices(true)
        .find(|(_, grapheme)| {
            used += grapheme.width();
            used > width
        })
        .map_or(text.len(), |(at, _)| at);
    text.get(..end).unwrap_or(text)
}

/// 末尾から、幅が `width` を超えないところまで
fn suffix_within(text: &str, width: usize) -> &str {
    let mut used = 0;
    let start = text
        .grapheme_indices(true)
        .rev()
        .find(|(_, grapheme)| {
            used += grapheme.width();
            used > width
        })
        .map_or(0, |(at, grapheme)| at + grapheme.len());
    text.get(start..).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_name_that_fits_is_returned_as_is() {
        assert_eq!(shorten_middle("main.rs", 16), "main.rs");
        assert_eq!(shorten_middle("exactly-16-cols!", 16), "exactly-16-cols!");
        assert_eq!(shorten_middle("", 16), "");
        assert_eq!(shorten_middle("日本語のメモ.txt", 16), "日本語のメモ.txt");
    }

    #[test]
    fn the_middle_is_replaced_and_the_extension_stays() {
        assert_eq!(
            shorten_middle("very-long-file-name.rs", 16),
            "very-lon…name.rs"
        );
        assert_eq!(shorten_middle("very-long-file-name.rs", 8), "very….rs");
        assert_eq!(shorten_middle("configuration.toml", 8), "co….toml");
    }

    #[test]
    fn a_name_without_an_extension_keeps_both_ends() {
        assert_eq!(
            shorten_middle("a-long-name-without-dots", 16),
            "a-long-n…ut-dots"
        );
        // 先頭の `.` は拡張子の始まりではない
        assert_eq!(
            shorten_middle(".a-long-hidden-file-name", 16),
            ".a-long-…le-name"
        );
        // 文の中の `.`（無題のタブの名前は先頭の行）は拡張子にしない
        assert_eq!(
            shorten_middle("Hello. This is a memo of today", 16),
            "Hello. T…f today"
        );
    }

    #[test]
    fn full_width_characters_count_as_two_and_are_never_split() {
        // 全角は 2 桁。残りが 1 桁でも半分には切らない
        assert_eq!(
            shorten_middle("日本語の長いファイル名.txt", 16),
            "日本語の…名.txt"
        );
        assert_eq!(display_width("日本語の…名.txt"), 15);
        assert_eq!(shorten_middle("議事録の下書きその二", 8), "議事…二");
        // 結合文字は前の文字と一緒に残す
        assert_eq!(shorten_middle("が\u{3099}abcdefghij", 6), "が\u{3099}a…ij");
    }

    #[test]
    fn a_tiny_limit_still_shows_the_ellipsis() {
        assert_eq!(shorten_middle("abcdef.rs", 0), "…");
        assert_eq!(shorten_middle("abcdef.rs", 1), "…");
        assert_eq!(shorten_middle("abcdef.rs", 2), "a…");
        // 拡張子を残すと先頭が残らないときは、拡張子も切る
        assert_eq!(shorten_middle("abcdef.rs", 4), "ab…s");
        assert_eq!(shorten_middle("abcdef.rs", 5), "a….rs");
    }

    /// すでに末尾を `…` で切ってある名前（無題のタブの長い 1 行目）は、もう一度末尾で切る（`…` は 1 つ）
    #[test]
    fn a_name_already_cut_at_the_end_keeps_a_single_ellipsis() {
        assert_eq!(
            shorten_middle("Hello, this is a long first line…", 16),
            "Hello, this is …"
        );
        let cut = format!("{}…", "あ".repeat(40));
        assert_eq!(shorten_middle(&cut, 8), "あああ…");
        // 収まるならそのまま
        assert_eq!(shorten_middle("memo…", 8), "memo…");
    }

    /// 末尾で切る: 拡張子を探さず、先頭から幅の許すところまで残す
    #[test]
    fn shorten_end_keeps_the_head() {
        assert_eq!(shorten_end("Release note v1.2.md", 16), "Release note v1…");
        assert_eq!(shorten_end("議事録の下書きその二", 8), "議事録…");
        assert_eq!(shorten_end("memo", 8), "memo");
        assert_eq!(shorten_end("abcdef", 0), "…");
        // すでに `…` で切ってある文も、`…` は 1 つ
        assert_eq!(
            shorten_end("Hello, this is a long first line…", 16),
            "Hello, this is …"
        );
    }

    /// 最後の `.` のあとが数字だけなら拡張子ではない（`v1.2`）。英字を含むものは拡張子（`7z` `mp3`）
    #[test]
    fn digits_after_the_last_dot_are_not_an_extension() {
        assert_eq!(shorten_middle("note 1.2345", 8), "note…345");
        assert_eq!(shorten_middle("Release note v1.2", 16), "Release …te v1.2");
        assert_eq!(shorten_middle("my-archive.7z", 8), "my-a….7z");
        assert_eq!(shorten_middle("a-long-song.mp3", 8), "a-l….mp3");
    }

    /// 名前に出てきそうな文字（半角・全角・記号・結合文字・絵文字）
    fn name() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                "[a-zA-Z0-9]",
                "[-_. ]",
                "[ぁ-んァ-ヶ一-龠]",
                Just("ｱ".to_string()),
                Just("e\u{301}".to_string()),
                Just("👨‍👩‍👧".to_string()),
            ],
            0..40,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        /// 幅は上限を超えない（`…` を出すための 1 桁だけは使う）
        #[test]
        fn the_width_never_exceeds_the_limit(name in name(), max in 0usize..40) {
            let shown = shorten_middle(&name, max);
            prop_assert!(display_width(&shown) <= max.max(1), "{shown:?}");
        }

        /// どんな文字列でも落ちず、幅は上限を超えない
        #[test]
        fn any_string_is_accepted(name in any::<String>(), max in 0usize..40) {
            let shown = shorten_middle(&name, max);
            prop_assert!(display_width(&shown) <= max.max(1), "{shown:?}");
        }

        /// 末尾で切る: 収まる文は変えない。収まらない文は、元の先頭に `…` を 1 つ付けたもので、幅は上限を超えない
        #[test]
        fn shorten_end_keeps_a_head_within_the_limit(name in name(), max in 0usize..40) {
            let shown = shorten_end(&name, max);
            prop_assert!(display_width(&shown) <= max.max(1), "{shown:?}");
            if display_width(&name) <= max {
                prop_assert_eq!(shown.as_ref(), name.as_str());
            } else {
                let head = shown.strip_suffix(ELLIPSIS).unwrap();
                prop_assert!(name.starts_with(head), "{shown:?}");
                prop_assert!(!head.contains(ELLIPSIS), "{shown:?}");
            }
        }

        /// 収まる名前は変えない。収まらない名前は `…` を 1 つ入れ、先頭と末尾は元の名前のまま
        #[test]
        fn a_name_changes_only_when_it_does_not_fit(name in name(), max in 0usize..40) {
            let shown = shorten_middle(&name, max);
            if display_width(&name) <= max {
                prop_assert_eq!(shown.as_ref(), name.as_str());
            } else {
                let (head, tail) = shown.split_once(ELLIPSIS).unwrap();
                prop_assert!(name.starts_with(head), "{shown:?}");
                prop_assert!(name.ends_with(tail), "{shown:?}");
                prop_assert!(head.len() + tail.len() < name.len(), "{shown:?}");
            }
        }

        /// 拡張子は残る（上限が、先頭 1 桁・`…`・拡張子を並べられる幅なら）
        #[test]
        fn the_extension_stays(
            stem in name(),
            extension in "[a-z0-9]{0,4}[a-z][a-z0-9]{0,3}",
            max in 0usize..40,
        ) {
            prop_assume!(!stem.is_empty());
            let name = format!("{stem}.{extension}");
            let shown = shorten_middle(&name, max);
            if max >= extension.len() + 4 {
                let dotted = format!(".{extension}");
                prop_assert!(shown.ends_with(&dotted), "{shown:?}");
            }
        }

        /// すでに末尾を `…` で切ってある名前は、切り詰めても `…` が 1 つだけで、先頭は元の名前のまま
        #[test]
        fn an_already_cut_name_never_gets_a_second_ellipsis(name in name(), max in 0usize..40) {
            let cut = format!("{name}{ELLIPSIS}");
            let shown = shorten_middle(&cut, max);
            prop_assert_eq!(shown.matches(ELLIPSIS).count(), 1, "{:?}", shown);
            prop_assert!(display_width(&shown) <= max.max(1), "{shown:?}");
            let head = shown.strip_suffix(ELLIPSIS).unwrap();
            prop_assert!(name.starts_with(head), "{shown:?}");
        }

        /// 全角だけの名前でも、文字を半分に切らない（残った文字はどれも元の名前の文字）
        #[test]
        fn full_width_names_keep_whole_characters(name in "[ぁ-んァ-ヶ一-龠]{0,30}", max in 0usize..40) {
            let shown = shorten_middle(&name, max);
            prop_assert!(shown.chars().all(|c| c == ELLIPSIS || name.contains(c)));
            prop_assert!(display_width(&shown) <= max.max(1));
        }
    }
}
