//! キーガイドの中身つきの行: 中身のあるレジスタ・置いてある印・記録したマクロを、表の前に並べる。

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr as _;

use super::{KeyGuide, guide};
use crate::key::{Key, KeyInput, Modifier};
use crate::next::keymap::CharCommand;
use crate::next::parse::Continuation;
use crate::next::state::Vim;
use crate::text::{RopeText, TextSource as _, floor_char_boundary, line_end};

/// 中身つきの 1 行: 中身のあるレジスタ・置いてある印・記録したマクロ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideContent {
    /// 打つキー（レジスタ・印の名前）
    pub key: char,
    /// 中身の先頭（[`PREVIEW_WIDTH`] 桁まで。改行は `↵`、タブは `→`）。印は `行番号: その行の先頭`
    pub text: String,
}

/// 中身つきの行の上限。これより多ければ、最後の 1 行を残りの件数（[`KeyGuide::more`]）に使う。
/// いちばん長い表（レジスタの 8 行）と合わせても 20 行に収まる
pub const CONTENT_ROWS: usize = 12;

/// 中身の先頭として出す表示幅（半角を 1、全角を 2 と数える。切り詰めの `…` を含む）
pub const PREVIEW_WIDTH: usize = 30;

/// 印の行の先頭として読むバイト数（行頭の空白を除いても [`PREVIEW_WIDTH`] 桁に足りるだけ。
/// とても長い 1 行の全体は取り出さない）
const LINE_HEAD_BYTES: usize = 256;

impl Vim {
    /// 打ちかけのあとに打てるキー（[`guide`]）。レジスタ・印・マクロの待ちでは、中身のあるものを中身つきで表の前に
    /// 並べる（なければ表だけ）。印の行は `text` から先頭だけを読む。OS のクリップボードは、覚えている中身だけ
    #[must_use]
    pub fn key_guide(&self, text: &RopeText) -> Option<KeyGuide> {
        let pending = self.pending();
        let listed = guide(&self.context(), &pending)?;
        let mut contents = match pending.continuation() {
            Some(Continuation::Char(command)) => self.contents(command, text),
            _ => Vec::new(),
        };
        // 多すぎるときは、最後の 1 行を残りの件数に使う
        let more = if contents.len() > CONTENT_ROWS {
            contents.len() - (CONTENT_ROWS - 1)
        } else {
            0
        };
        contents.truncate(contents.len() - more);
        Some(KeyGuide {
            contents,
            more,
            ..listed
        })
    }

    /// 1 文字待ち `command` で、中身のあるもの（レジスタは `:reg` の順、印は `:marks` の順）
    fn contents(&self, command: CharCommand, text: &RopeText) -> Vec<GuideContent> {
        let content = |key: char, text: String| GuideContent { key, text };
        match command {
            CharCommand::Register => self
                .listed_registers()
                .filter(|(_, text)| !text.is_empty())
                .map(|(key, text)| content(key, preview(text)))
                .collect(),
            CharCommand::JumpMark(_) => self
                .listed_marks()
                .filter(|(_, mark)| mark.line < text.line_count())
                .map(|(key, mark)| {
                    let head = line_head(text, mark.line);
                    let line = mark.line + 1;
                    content(key, format!("{line}: {}", preview(head.trim_start())))
                })
                .collect(),
            CharCommand::Play => {
                let macros = self.memory.macros.iter();
                let macros = macros.filter(|(_, keys)| !keys.is_empty());
                let ex = self.memory.last_ex.as_ref();
                macros
                    .map(|(name, keys)| content(*name, preview(&typed_keys(keys))))
                    .chain(ex.map(|ex| content(':', preview(ex.as_str()))))
                    .collect()
            }
            CharCommand::SetMark
            | CharCommand::Record
            | CharCommand::Replace
            | CharCommand::Find(_) => Vec::new(),
        }
    }
}

/// 行の先頭（[`LINE_HEAD_BYTES`] バイトまで）。行の全体は取り出さない
fn line_head(text: &RopeText, line: usize) -> String {
    let start = text.line_start(line);
    let end = line_end(text, line).max(start);
    let limit = start.saturating_add(LINE_HEAD_BYTES).min(end);
    text.slice(start..floor_char_boundary(text, limit).max(start))
}

/// マクロを、打ったキーの並びとして書く（先頭の [`PREVIEW_WIDTH`] 桁に足りる分だけ。どのキーも 1 桁より広い）
fn typed_keys(inputs: &[KeyInput]) -> String {
    let mut keys = String::new();
    for input in inputs.iter().take(PREVIEW_WIDTH + 1) {
        push_key(&mut keys, *input);
    }
    keys
}

/// キーを Vim の書き方で足す（`x` `<Esc>` `<C-r>` `<S-Left>`）
fn push_key(keys: &mut String, input: KeyInput) {
    let prefix = match input.modifier {
        Modifier::None => "",
        Modifier::Control => "C-",
        Modifier::Primary => "D-",
        Modifier::Shift => "S-",
    };
    let name = match input.key {
        Key::Char(ch) if prefix.is_empty() => {
            keys.push(ch);
            return;
        }
        Key::Char(ch) => {
            keys.push('<');
            keys.push_str(prefix);
            keys.push(ch);
            keys.push('>');
            return;
        }
        Key::Escape => "Esc",
        Key::Enter => "CR",
        Key::Backspace => "BS",
        Key::Tab => "Tab",
        Key::Delete => "Del",
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::F2 => "F2",
    };
    keys.push('<');
    keys.push_str(prefix);
    keys.push_str(name);
    keys.push('>');
}

/// 中身の先頭を 1 行で見せる形にする: 改行は `↵`、タブは `→`、ほかの制御文字は `·` に置き換え、
/// 表示幅が [`PREVIEW_WIDTH`] を超えるなら末尾を `…` にして収める（書記素クラスタの途中では切らない）。
/// 読むのは先頭の要る分だけ（大きなレジスタの全体を数えない）
fn preview(text: &str) -> String {
    let mut shown = String::new();
    let mut used = 0;
    // `…`（幅 1）を足しても収まる所までの長さ
    let mut fits_with_ellipsis = 0;
    for grapheme in text.graphemes(true) {
        let grapheme = match grapheme {
            "\n" | "\r\n" => "↵",
            "\t" => "→",
            other if other.chars().all(char::is_control) => "·",
            other => other,
        };
        used += grapheme.width();
        if used > PREVIEW_WIDTH {
            shown.truncate(fits_with_ellipsis);
            shown.push('…');
            return shown;
        }
        shown.push_str(grapheme);
        if used < PREVIEW_WIDTH {
            fits_with_ellipsis = shown.len();
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::next::harness::Harness;
    use crate::next::state::Settings;

    fn after(harness: &mut Harness, prefix: &str) -> KeyGuide {
        harness.keys(prefix);
        let guide = harness.vim.key_guide(harness.buffer.text());
        guide.expect("続きのキーを待っている")
    }

    fn contents(guide: &KeyGuide) -> Vec<(char, &str)> {
        let rows = guide.contents.iter();
        rows.map(|row| (row.key, row.text.as_str())).collect()
    }

    #[test]
    fn registers_with_contents_are_listed_before_the_table() {
        let mut harness = Harness::new("|one two\nthree\n");
        harness.keys("\"ayyj\"byw");
        let guide = after(&mut harness, "\"");
        assert_eq!(
            contents(&guide),
            [('"', "three"), ('a', "one two↵"), ('b', "three")]
        );
        assert_eq!(guide.more, 0);
        assert_ne!(guide.entries, []);
    }

    /// 読むだけのレジスタは、中身があれば最後に `:reg` と同じ順で出す
    #[test]
    fn read_only_registers_are_listed_last() {
        let settings = Settings {
            file_name: Some("/w/a.md".to_string()),
            ..Settings::default()
        };
        let mut harness = Harness::with_settings("|one\n", settings);
        harness.keys("ixy<Esc>:s/o/O/<CR>");
        let guide = after(&mut harness, "\"");
        assert_eq!(
            contents(&guide),
            [('.', "xy"), (':', "s/o/O/"), ('%', "/w/a.md"), ('/', "o")]
        );
    }

    #[test]
    fn marks_show_their_line() {
        let mut harness = Harness::new("one\n  |two\n");
        harness.keys("mb");
        assert_eq!(contents(&after(&mut harness, "'")), [('b', "2: two")]);
    }

    #[test]
    fn macros_show_their_keys_and_the_last_ex_command() {
        let mut harness = Harness::new("|one\n");
        harness.keys("qaix<Esc>q:noh<CR>");
        assert_eq!(
            contents(&after(&mut harness, "@")),
            [('a', "ix<Esc>"), (':', "noh")]
        );
    }

    #[test]
    fn nothing_remembered_leaves_only_the_table() {
        let mut harness = Harness::new("|one\n");
        assert_eq!(contents(&after(&mut harness, "\"")), []);
    }

    /// 印を付ける `m` は、置いてある印があっても表だけ
    #[test]
    fn setting_a_mark_lists_no_contents() {
        let mut harness = Harness::new("|one\n");
        harness.keys("ma");
        assert_eq!(contents(&after(&mut harness, "m")), []);
    }

    /// 上限を越えたら、最後の 1 行を残りの件数に使う
    #[test]
    fn too_many_contents_leave_a_count() {
        let mut harness = Harness::new("|one\n");
        for name in 'a'..='n' {
            harness.keys(&format!("m{name}"));
        }
        let guide = after(&mut harness, "'");
        assert_eq!((guide.contents.len(), guide.more), (CONTENT_ROWS - 1, 3));
    }

    #[test]
    fn preview_replaces_line_breaks_tabs_and_control_characters() {
        assert_eq!(preview("a\nb\tc"), "a↵b→c");
        assert_eq!(preview("a\r\nb"), "a↵b");
        assert_eq!(preview("a\u{1b}b\u{7f}"), "a·b·");
        assert_eq!(preview(""), "");
    }

    #[test]
    fn preview_is_cut_to_the_width_with_an_ellipsis() {
        let exact = "a".repeat(PREVIEW_WIDTH);
        assert_eq!(preview(&exact), exact);
        let long = "a".repeat(PREVIEW_WIDTH + 1);
        assert_eq!(
            preview(&long),
            format!("{}…", "a".repeat(PREVIEW_WIDTH - 1))
        );
        // 置き換えた文字も 1 桁と数える
        let lines = "ab\n".repeat(20);
        assert_eq!(preview(&lines), format!("{}ab…", "ab↵".repeat(9)));
    }

    #[test]
    fn preview_counts_full_width_characters_as_two() {
        let exact = "あ".repeat(PREVIEW_WIDTH / 2);
        assert_eq!(preview(&exact), exact);
        // 1 文字多いと、`…` の分を空けるために 2 文字減る（全角の途中では切らない）
        let long = "あ".repeat(PREVIEW_WIDTH / 2 + 1);
        let cut = preview(&long);
        assert_eq!(cut, format!("{}…", "あ".repeat(PREVIEW_WIDTH / 2 - 1)));
        assert_eq!(cut.width(), PREVIEW_WIDTH - 1);
        // 半角 1 つのあとの全角
        let mixed = format!("a{long}");
        assert_eq!(preview(&mixed), format!("a{}…", "あ".repeat(14)));
    }

    #[test]
    fn preview_never_splits_a_grapheme_cluster() {
        // 家族の絵文字（ZWJ でつないだ 1 つの書記素クラスタ）
        let family = "👨\u{200d}👩\u{200d}👧";
        let text = family.repeat(40);
        let cut = preview(&text);
        let kept = cut.strip_suffix('…').expect("cut");
        assert_ne!(kept, "");
        assert_eq!(kept, family.repeat(kept.len() / family.len()));
    }

    /// [`preview`] の置き換えと同じもの（テストの見本）
    fn replaced(grapheme: &str) -> &str {
        match grapheme {
            "\n" => "↵",
            "\t" => "→",
            "\u{1b}" => "·",
            other => other,
        }
    }

    proptest! {
        /// どんな文字列でも、幅は上限以下で、制御文字は残らない。切るのは収まらないときだけで、残すのは先頭
        #[test]
        fn preview_fits_the_width_and_has_no_control_characters(
            text in "[a-cあ😀\\n\\t\u{1b}\u{301}\u{200d} ]{0,60}",
        ) {
            let shown = preview(&text);
            prop_assert!(shown.width() <= PREVIEW_WIDTH, "{shown:?}");
            let control = shown.chars().any(char::is_control);
            prop_assert!(!control);
            let whole: String = text.graphemes(true).map(replaced).collect();
            if let Some(kept) = shown.strip_suffix('…') {
                prop_assert!(whole.width() > PREVIEW_WIDTH);
                prop_assert!(whole.starts_with(kept));
            } else {
                prop_assert_eq!(&shown, &whole);
            }
        }
    }

    /// 大きなレジスタでも、結果は先頭だけで決まる
    #[test]
    fn preview_of_a_large_register_depends_only_on_its_head() {
        let head = "x".repeat(PREVIEW_WIDTH + 1);
        let large = format!("{head}{}", "y\n".repeat(100_000));
        assert_eq!(preview(&large), preview(&head));
    }

    /// 長い行は、先頭だけを読んで切り詰める
    #[test]
    fn a_mark_on_a_long_line_shows_its_head() {
        let mut harness = Harness::new(&format!("|a\n{}", "あ".repeat(400)));
        harness.keys("jma");
        let expected = format!("2: {}…", "あ".repeat(14));
        assert_eq!(
            contents(&after(&mut harness, "`")),
            [('a', expected.as_str())]
        );
    }
}
