//! リストの項目の行で打つ Enter・Tab・Shift-Tab（Markdown）。
//!
//! - Enter: 項目の中身の途中・行末なら、次の行に同じ字下げと印を入れる（番号は 1 つ増やし、チェックボックスは
//!   空の `[ ]` にする）。印だけで中身のない項目なら、字下げがあれば 1 段浅くし（Shift-Tab と同じ）、なければ
//!   印を消して項目を終える（行を空にする）
//! - Tab / Shift-Tab: 項目の行のどこにカーソルがあっても、その項目の字下げを 1 段（字下げの幅）深く / 浅くする
//!
//! どれも行の文字列とカーソルの位置から、行の中の置き換え（[`LineEdit`]）を決める純粋関数。リストの項目で
//! なければ `None` を返し、呼び出し側はふつうの Enter・Tab にする。Vim の Insert モード（`vim::engine`）と、
//! Vim を使わないときの Shell が同じものを使う。Neovim は filetype が markdown でも `formatoptions` に `r` `o` を
//! 持たず、リストを続けない。これは zz が足すもので、Vim の `o` `O` には効かせない。

use std::ops::Range;

use crate::config::TabWidth;
use crate::key::{Key, Modifier};

/// 改行と Tab でリストの項目を続ける・字下げを変えるか。言語で決まる（`syntax::Language::lists`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lists {
    /// 続けない（Markdown 以外）
    #[default]
    Off,
    /// Markdown のリスト（`- ` `* ` `+ ` `1. ` `1) ` と、チェックボックス `[ ]` `[x]`）
    Markdown,
}

/// 字下げを変える向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// 1 段深く（Tab）
    Deeper,
    /// 1 段浅く（Shift-Tab）
    Shallower,
}

/// 行の中の置き換え。位置はどれも行頭からのバイト数
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    /// 置き換える範囲
    pub range: Range<usize>,
    /// 入れる文字列（改行を含むことがある）
    pub text: String,
    /// 置き換えたあとのカーソル（置き換えたあとのテキストで、この行の行頭から数える）
    pub cursor: usize,
}

impl Lists {
    /// Insert モード（Vim を使わないときはいつも）で打ったキーの置き換え。Enter・Tab・Shift-Tab のほかは `None`
    #[must_use]
    pub fn key_edit(
        self,
        key: Key,
        modifier: Modifier,
        line: &str,
        at: usize,
        width: TabWidth,
    ) -> Option<LineEdit> {
        match (key, modifier) {
            (Key::Enter, Modifier::None) => self.break_line(line, at, width),
            (Key::Tab, Modifier::None) => self.shift(line, at, Depth::Deeper, width),
            (Key::Tab, Modifier::Shift) => self.shift(line, at, Depth::Shallower, width),
            _ => None,
        }
    }

    /// `line` の `at` で Enter を打った: 項目を続ける・浅くする・終える置き換え（浅くする幅は `width`）。
    /// 項目の行でない・カーソルが中身より前なら `None`
    #[must_use]
    pub fn break_line(self, line: &str, at: usize, width: TabWidth) -> Option<LineEdit> {
        let item = self.item(line)?;
        let rest = line.get(at..)?;
        if at < item.content {
            return None;
        }
        // 中身のない項目（中身の始まりが行末）: 字下げがあれば 1 段浅くする。なければ印を消して、項目を終える
        if item.content == line.len() {
            if let Some(edit) = self.shift(line, at, Depth::Shallower, width) {
                return Some(edit);
            }
            return Some(LineEdit {
                range: 0..line.len(),
                text: String::new(),
                cursor: 0,
            });
        }
        // カーソルの後ろの空白は、新しい項目の印の空白と重なるので消す
        let blanks = rest.len() - rest.trim_start_matches(is_blank).len();
        let text = format!("\n{}", item.next_prefix());
        Some(LineEdit {
            range: at..at + blanks,
            cursor: at + text.len(),
            text,
        })
    }

    /// `line` で Tab（[`Depth::Deeper`]）/ Shift-Tab（[`Depth::Shallower`]）を打った: 項目の字下げを `width` 1 つ分
    /// 変える置き換え。深くするときは字下げの後ろに空白を足し、浅くするときは字下げの後ろから消す（タブを消して
    /// 行き過ぎたら空白で埋める）ので、深くして浅くすると元に戻る。項目の行でない・字下げがないのに浅くするなら `None`
    #[must_use]
    pub fn shift(self, line: &str, at: usize, depth: Depth, width: TabWidth) -> Option<LineEdit> {
        let item = self.item(line)?;
        line.get(at..)?;
        let end = item.indent.len();
        let width = width.get();
        let (range, text) = match depth {
            Depth::Deeper => (end..end, " ".repeat(width)),
            Depth::Shallower => {
                let column = indent_column(item.indent, width);
                if column == 0 {
                    return None;
                }
                let target = column.saturating_sub(width);
                let mut start = end;
                while start > 0 && indent_column(&item.indent[..start], width) > target {
                    start -= 1;
                }
                let fill = target - indent_column(&item.indent[..start], width);
                (start..end, " ".repeat(fill))
            }
        };
        // 字下げの後ろ（印の前）にいたカーソルは、印と一緒に動く
        let cursor = if at >= range.end {
            at - range.len() + text.len()
        } else if at <= range.start {
            at
        } else {
            range.start + text.len()
        };
        Some(LineEdit {
            range,
            text,
            cursor,
        })
    }

    /// 項目の行なら、その形
    fn item(self, line: &str) -> Option<Item<'_>> {
        match self {
            Self::Off => None,
            Self::Markdown => Item::parse(line),
        }
    }
}

/// 項目の印
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    /// `-` `*` `+`
    Bullet(char),
    /// `1.` `1)`。桁の数は、`01.` の 0 埋めを次の番号でも保つため
    Ordered {
        number: u32,
        digits: usize,
        delimiter: char,
    },
}

/// リストの項目の行の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Item<'a> {
    /// 行頭の空白とタブ
    indent: &'a str,
    marker: Marker,
    /// 印の後ろの空白（1 文字以上）
    spacing: &'a str,
    /// チェックボックス（`[ ]` `[x]` `[X]`）があれば、その後ろの空白（行末なら空）
    task: Option<&'a str>,
    /// 中身の始まり（行頭からのバイト数。中身がなければ行末）
    content: usize,
}

impl<'a> Item<'a> {
    /// Markdown のリストの項目の始まり（字下げ・印・1 文字以上の空白）。`* * *` のような区切り線は項目にしない
    fn parse(line: &'a str) -> Option<Self> {
        let indent = &line[..line.len() - line.trim_start_matches(is_blank).len()];
        let rest = &line[indent.len()..];
        let (marker, length) = marker(rest)?;
        let after = &rest[length..];
        let spacing = &after[..after.len() - after.trim_start_matches(is_blank).len()];
        if spacing.is_empty() || is_thematic_break(line) {
            return None;
        }
        let after = &after[spacing.len()..];
        let boxed = ["[ ]", "[x]", "[X]"]
            .iter()
            .find_map(|task| after.strip_prefix(task))
            .filter(|tail| tail.is_empty() || tail.starts_with(is_blank));
        let (task, content) = match boxed {
            Some(tail) => {
                let task = &tail[..tail.len() - tail.trim_start_matches(is_blank).len()];
                (Some(task), line.len() - tail.len() + task.len())
            }
            None => (None, line.len() - after.len()),
        };
        Some(Self {
            indent,
            marker,
            spacing,
            task,
            content,
        })
    }

    /// 次の項目の頭（字下げ・印・空白・空のチェックボックス）
    fn next_prefix(&self) -> String {
        let marker = match self.marker {
            Marker::Bullet(bullet) => bullet.to_string(),
            Marker::Ordered {
                number,
                digits,
                delimiter,
            } => format!("{:0digits$}{delimiter}", number.saturating_add(1)),
        };
        let task = self.task.map_or_else(String::new, |spacing| {
            format!("[ ]{}", if spacing.is_empty() { " " } else { spacing })
        });
        format!("{}{marker}{}{task}", self.indent, self.spacing)
    }
}

/// 行頭（字下げの後ろ）の印と、その長さ（バイト）。番号は 1〜9 桁（CommonMark と同じ）
fn marker(rest: &str) -> Option<(Marker, usize)> {
    let first = rest.chars().next()?;
    if matches!(first, '-' | '*' | '+') {
        return Some((Marker::Bullet(first), 1));
    }
    let digits = rest.len()
        - rest
            .trim_start_matches(|ch: char| ch.is_ascii_digit())
            .len();
    let delimiter = rest[digits..].chars().next()?;
    if !(1..=9).contains(&digits) || !matches!(delimiter, '.' | ')') {
        return None;
    }
    let number = rest[..digits].parse().ok()?;
    Some((
        Marker::Ordered {
            number,
            digits,
            delimiter,
        },
        digits + 1,
    ))
}

/// 区切り線（同じ `-` `*` `_` が 3 つ以上で、間に空白だけ）。`- - -` は項目ではなく区切り線
fn is_thematic_break(line: &str) -> bool {
    let mut marks = line.chars().filter(|&ch| !is_blank(ch));
    let Some(first) = marks.next() else {
        return false;
    };
    matches!(first, '-' | '*' | '_') && marks.clone().count() >= 2 && marks.all(|ch| ch == first)
}

/// 字下げに使う空白（半角の空白とタブ）
const fn is_blank(ch: char) -> bool {
    matches!(ch, ' ' | '\t')
}

/// 字下げ（空白とタブだけ）の見た目の列。タブは `width` の倍数の列まで
fn indent_column(indent: &str, width: usize) -> usize {
    indent.chars().fold(0, |column, ch| match ch {
        '\t' => column + width - column % width,
        _ => column + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const WIDTH: TabWidth = TabWidth::DEFAULT;

    /// `|` をカーソルとして書いた行に、キーの置き換えを当てたあとのテキスト（同じく `|` がカーソル）。
    /// リストでなければ `None`
    fn typed(marked: &str, key: Key, modifier: Modifier) -> Option<String> {
        let at = marked.find('|').expect("a cursor");
        let line = marked.replacen('|', "", 1);
        let edit = Lists::Markdown.key_edit(key, modifier, &line, at, WIDTH)?;
        Some(marked_after(&line, &edit))
    }

    fn marked_after(line: &str, edit: &LineEdit) -> String {
        let mut after = line.to_string();
        after.replace_range(edit.range.clone(), &edit.text);
        after.insert(edit.cursor, '|');
        after
    }

    fn enter(marked: &str) -> Option<String> {
        typed(marked, Key::Enter, Modifier::None)
    }

    #[test]
    fn enter_continues_bullets_with_the_same_indent_and_spacing() {
        assert_eq!(enter("- foo|").as_deref(), Some("- foo\n- |"));
        assert_eq!(enter("* foo|").as_deref(), Some("* foo\n* |"));
        assert_eq!(enter("+ foo|").as_deref(), Some("+ foo\n+ |"));
        assert_eq!(enter("    - foo|").as_deref(), Some("    - foo\n    - |"));
        assert_eq!(enter("\t-   foo|").as_deref(), Some("\t-   foo\n\t-   |"));
    }

    /// 中身の途中なら、カーソルの後ろを新しい項目の中身にする（間の空白は印の空白と重なるので消す）
    #[test]
    fn enter_in_the_middle_moves_the_rest_into_the_new_item() {
        assert_eq!(enter("- foo|bar").as_deref(), Some("- foo\n- |bar"));
        assert_eq!(enter("- foo| bar").as_deref(), Some("- foo\n- |bar"));
        assert_eq!(enter("- |foo").as_deref(), Some("- \n- |foo"));
        assert_eq!(enter("- あい|う").as_deref(), Some("- あい\n- |う"));
    }

    #[test]
    fn enter_counts_up_ordered_items() {
        assert_eq!(enter("1. one|").as_deref(), Some("1. one\n2. |"));
        assert_eq!(enter("9) nine|").as_deref(), Some("9) nine\n10) |"));
        assert_eq!(enter("  09. x|").as_deref(), Some("  09. x\n  10. |"));
        assert_eq!(enter("007. x|").as_deref(), Some("007. x\n008. |"));
    }

    #[test]
    fn enter_continues_tasks_with_an_empty_box() {
        assert_eq!(enter("- [ ] a|").as_deref(), Some("- [ ] a\n- [ ] |"));
        assert_eq!(enter("- [x] done|").as_deref(), Some("- [x] done\n- [ ] |"));
        assert_eq!(enter("* [X] done|").as_deref(), Some("* [X] done\n* [ ] |"));
        assert_eq!(enter("1. [x] a|").as_deref(), Some("1. [x] a\n2. [ ] |"));
        // 箱の後ろに空白がない `[x]a` は箱ではなく中身
        assert_eq!(enter("- [x]a|").as_deref(), Some("- [x]a\n- |"));
    }

    /// 字下げのない印だけの項目で Enter を打つと、印を消して項目を終える
    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        assert_eq!(enter("- |").as_deref(), Some("|"));
        assert_eq!(enter("2. |").as_deref(), Some("|"));
        assert_eq!(enter("- [ ] |").as_deref(), Some("|"));
        assert_eq!(enter("- [x]|").as_deref(), Some("|"));
    }

    /// 字下げのある印だけの項目で Enter を打つと、Shift-Tab と同じく 1 段浅くする（印はそのまま）
    #[test]
    fn enter_on_an_empty_nested_item_moves_it_one_level_out() {
        assert_eq!(enter("    -   |").as_deref(), Some("-   |"));
        assert_eq!(enter("        - |").as_deref(), Some("    - |"));
        assert_eq!(enter("  2. |").as_deref(), Some("2. |"));
        assert_eq!(enter("\t- [ ] |").as_deref(), Some("- [ ] |"));
        // 字下げの幅は設定に従う
        let two = TabWidth::new(2).expect("a width");
        let edit = Lists::Markdown.break_line("    - ", 6, two);
        assert_eq!(
            edit.map(|edit| marked_after("    - ", &edit)).as_deref(),
            Some("  - |")
        );
    }

    /// 項目でない行・印より前のカーソルは、ふつうの Enter にする（`None`）
    #[test]
    fn enter_elsewhere_is_left_alone() {
        for marked in [
            "foo|",
            "|- foo",
            "-| foo",
            "  |- foo",
            "-foo|",
            "-|",
            "1.foo|",
            "1234567890. x|",
            "a. x|",
            "- - -|",
            "* * *|",
            "---|",
            "> quote|",
            "|",
        ] {
            assert_eq!(enter(marked), None, "{marked:?}");
        }
        // 言語が Markdown でなければ何もしない
        assert_eq!(Lists::Off.break_line("- foo", 5, WIDTH), None);
    }

    #[test]
    fn tab_and_shift_tab_shift_the_item_by_one_level() {
        let tab = |marked| typed(marked, Key::Tab, Modifier::None);
        let back = |marked| typed(marked, Key::Tab, Modifier::Shift);
        assert_eq!(tab("- foo|").as_deref(), Some("    - foo|"));
        assert_eq!(tab("- |").as_deref(), Some("    - |"));
        assert_eq!(tab("|- foo").as_deref(), Some("    |- foo"));
        assert_eq!(tab("  - f|oo").as_deref(), Some("      - f|oo"));
        assert_eq!(tab("1. x|").as_deref(), Some("    1. x|"));
        assert_eq!(back("    - foo|").as_deref(), Some("- foo|"));
        assert_eq!(back("      - foo|").as_deref(), Some("  - foo|"));
        assert_eq!(back("  - foo|").as_deref(), Some("- foo|"));
        // カーソルが字下げの中なら、消した所へ寄せる
        assert_eq!(back("  |    - foo").as_deref(), Some("  |- foo"));
        // タブは見た目の列で数え、行き過ぎたら空白で埋める
        assert_eq!(back("\t- foo|").as_deref(), Some("- foo|"));
        assert_eq!(back("  \t- foo|").as_deref(), Some("- foo|"));
        // 字下げがなければ浅くしない・項目でない行には効かない
        assert_eq!(back("- foo|"), None);
        assert_eq!(tab("foo|"), None);
        assert_eq!(back("    foo|"), None);
        // 字下げの幅は設定に従う
        let two = TabWidth::new(2).expect("a width");
        let edit = Lists::Markdown.shift("- a", 3, Depth::Deeper, two);
        assert_eq!(
            edit.map(|edit| marked_after("- a", &edit)).as_deref(),
            Some("  - a|")
        );
        let edit = Lists::Markdown.shift("\t- a", 4, Depth::Shallower, two);
        assert_eq!(
            edit.map(|edit| marked_after("\t- a", &edit)).as_deref(),
            Some("- a|")
        );
    }

    #[test]
    fn other_keys_are_left_alone() {
        for (key, modifier) in [
            (Key::Enter, Modifier::Shift),
            (Key::Enter, Modifier::Control),
            (Key::Tab, Modifier::Control),
            (Key::Char('a'), Modifier::None),
            (Key::Backspace, Modifier::None),
        ] {
            assert_eq!(typed("- foo|", key, modifier), None, "{key:?} {modifier:?}");
        }
    }

    /// 項目の行（字下げ・印・空白・チェックボックス・中身）
    fn item_line() -> impl Strategy<Value = String> {
        (
            prop::sample::select(vec!["", " ", "  ", "    ", "\t", "\t  ", "  \t"]),
            prop::sample::select(vec!["-", "*", "+", "1.", "9.", "10)", "007.", "42)"]),
            prop::sample::select(vec![" ", "  ", "\t", " \t"]),
            prop::sample::select(vec!["", "[ ] ", "[x] ", "[X]  ", "[ ]"]),
            prop::sample::select(vec!["", "foo", "foo bar", "あい う", "x  ", "[y]"]),
        )
            .prop_map(|(indent, marker, spacing, task, content)| {
                format!("{indent}{marker}{spacing}{task}{content}")
            })
    }

    /// 行と、その中の文字の境界のどれか
    fn line_and_cursor(
        line: impl Strategy<Value = String>,
    ) -> impl Strategy<Value = (String, usize)> {
        line.prop_flat_map(|line| {
            let boundaries: Vec<usize> = line
                .char_indices()
                .map(|(at, _)| at)
                .chain([line.len()])
                .collect();
            (Just(line), prop::sample::select(boundaries))
        })
    }

    proptest! {
        /// Enter の置き換えは行の中の文字の境界にあり、カーソルは入れた文字列の後ろ。続けたなら、新しい行は
        /// 同じ字下げの項目で、カーソルはその中身の始まり（番号は 1 つ増え、チェックボックスは空）。中身のない
        /// 項目なら、字下げを 1 段浅くするか、字下げがなければ行を空にする
        #[test]
        fn enter_opens_an_item_of_the_same_shape((line, at) in line_and_cursor(item_line())) {
            let Some(edit) = Lists::Markdown.break_line(&line, at, WIDTH) else {
                // 続けないのは、カーソルが中身より前のときだけ
                let item = Item::parse(&line).expect("an item");
                prop_assert!(at < item.content);
                return Ok(());
            };
            prop_assert!(edit.range.end <= line.len());
            prop_assert!(line.is_char_boundary(edit.range.start) && line.is_char_boundary(edit.range.end));
            let mut after = line.clone();
            after.replace_range(edit.range.clone(), &edit.text);
            let old = Item::parse(&line).expect("an item");
            if old.content == line.len() {
                let column = indent_column(old.indent, WIDTH.get());
                if column == 0 {
                    // 終えたなら、行は空
                    prop_assert_eq!(after, "");
                    prop_assert_eq!(edit.cursor, 0);
                    return Ok(());
                }
                // 浅くしたなら、印から後ろはそのままで、カーソルは行末
                let new = Item::parse(&after).expect("still an item");
                prop_assert_eq!(indent_column(new.indent, WIDTH.get()), column.saturating_sub(WIDTH.get()));
                prop_assert_eq!(&after[new.indent.len()..], &line[old.indent.len()..]);
                prop_assert_eq!(edit.cursor, after.len());
                return Ok(());
            }
            prop_assert_eq!(edit.cursor, edit.range.start + edit.text.len());
            let (first, second) = after.split_once('\n').expect("a new line");
            prop_assert_eq!(first, &line[..at]);
            let new = Item::parse(second).expect("the new line is an item");
            prop_assert_eq!(edit.cursor, first.len() + 1 + new.content);
            prop_assert_eq!(new.indent, old.indent);
            prop_assert_eq!(new.spacing, old.spacing);
            prop_assert_eq!(new.task.is_some(), old.task.is_some());
            prop_assert!(second[new.content..].starts_with(line[at..].trim_start_matches(is_blank)));
            match (old.marker, new.marker) {
                (Marker::Bullet(a), Marker::Bullet(b)) => prop_assert_eq!(a, b),
                (
                    Marker::Ordered { number: a, delimiter: x, .. },
                    Marker::Ordered { number: b, delimiter: y, .. },
                ) => {
                    prop_assert_eq!(a + 1, b);
                    prop_assert_eq!(x, y);
                }
                (old, new) => prop_assert!(false, "{old:?} became {new:?}"),
            }
            if new.task.is_some() {
                prop_assert!(second[new.indent.len()..].contains("[ ]"));
            }
        }

        /// 深くしてから浅くすると、行もカーソルも元に戻る。中身（印から後ろ）は変わらない
        #[test]
        fn deeper_then_shallower_is_the_identity(
            (line, at) in line_and_cursor(item_line()),
            width in 1usize..=8,
        ) {
            let width = TabWidth::new(width).expect("a width");
            let deeper = Lists::Markdown.shift(&line, at, Depth::Deeper, width).expect("an item");
            let mut once = line.clone();
            once.replace_range(deeper.range.clone(), &deeper.text);
            let old = Item::parse(&line).expect("an item");
            let new = Item::parse(&once).expect("still an item");
            prop_assert_eq!(&once[new.indent.len()..], &line[old.indent.len()..]);
            prop_assert_eq!(
                indent_column(new.indent, width.get()),
                indent_column(old.indent, width.get()) + width.get()
            );
            let back = Lists::Markdown
                .shift(&once, deeper.cursor, Depth::Shallower, width)
                .expect("an indented item");
            let mut twice = once.clone();
            twice.replace_range(back.range.clone(), &back.text);
            prop_assert_eq!(twice, line);
            prop_assert_eq!(back.cursor, at);
        }

        /// 浅くすると、字下げの列は幅 1 つ分（なければ 0 まで）減り、カーソルは行の中の文字の境界にある
        #[test]
        fn shallower_removes_one_level((line, at) in line_and_cursor(item_line())) {
            let Some(edit) = Lists::Markdown.shift(&line, at, Depth::Shallower, WIDTH) else {
                prop_assert_eq!(indent_column(Item::parse(&line).expect("an item").indent, 4), 0);
                return Ok(());
            };
            let mut after = line.clone();
            after.replace_range(edit.range.clone(), &edit.text);
            let old = indent_column(Item::parse(&line).expect("an item").indent, 4);
            let new = indent_column(Item::parse(&after).expect("an item").indent, 4);
            prop_assert_eq!(new, old.saturating_sub(4));
            prop_assert!(edit.cursor <= after.len() && after.is_char_boundary(edit.cursor));
        }

        /// 項目の印で始まらない行には、どのキーも効かない
        #[test]
        fn lines_without_a_marker_are_left_alone(
            (line, at) in line_and_cursor("[ \\ta-z>#|`.]{0,12}"),
        ) {
            for depth in [Depth::Deeper, Depth::Shallower] {
                prop_assert_eq!(Lists::Markdown.shift(&line, at, depth, WIDTH), None);
            }
            prop_assert_eq!(Lists::Markdown.break_line(&line, at, WIDTH), None);
        }
    }
}
