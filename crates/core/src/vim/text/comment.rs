//! コメントの記号。`J` でつなぐ行の先頭の記号を消す（Neovim の既定の `formatoptions` の `j`）。`gc` で行の
//! コメントを付け外す（[`toggle_comments`]）。
//!
//! `J` の記号は Neovim の filetype がないときの既定の `comments`（`s1:/*,mb:*,ex:*/,://,b:#,:%,:XCOMM,n:>,fb:-,fb:•`）。
//! zz は言語で `J` の動きを変えないので、どの言語でもこれを使う。`gc` の記号は言語の定義の `line_comment`。
//!
//! 最初の行だけの記号（`f` の `-` `•`）は、コメントの記号として扱わない（Neovim 0.13 と同じ）。前の行がコメントの
//! 中で終わるかを後ろから探すときも、この記号を飛ばしてその前の記号を探す（`// a -` はコメントの中で終わる。
//! Neovim の `get_last_leader_offset` の `skip_first`）。

/// 3 部分のコメント（`/*` `*` `*/`）のどこか。ほかは 1 行のコメント
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Line,
    /// 最初の行だけの記号（`f`。`-` `•`）。コメントの記号として扱わない（次の行に付いていれば別の項目の
    /// 始まりなので、つなぐときに消さない。前の行の最後にあれば飛ばして、その前の記号を見る。
    /// [`ends_in_comment`] と [`leader_to_remove`]）
    FirstOnly,
    Start,
    Middle,
    End,
}

/// `comments` の 1 つ
struct Part {
    text: &'static str,
    kind: Kind,
    /// 後ろに空白か行末が要る（`b`）
    blank: bool,
    /// 入れ子にできる（`n`。`> > a`）
    nests: bool,
}

const fn part(text: &'static str, kind: Kind, blank: bool, nests: bool) -> Part {
    Part {
        text,
        kind,
        blank,
        nests,
    }
}

/// 並びも `comments` と同じ（先に書いたものから当てる）
const PARTS: [Part; 10] = [
    part("/*", Kind::Start, false, false),
    part("*", Kind::Middle, true, false),
    part("*/", Kind::End, false, false),
    part("//", Kind::Line, false, false),
    part("#", Kind::Line, true, false),
    part("%", Kind::Line, false, false),
    part("XCOMM", Kind::Line, false, false),
    part(">", Kind::Line, false, true),
    part("-", Kind::FirstOnly, true, false),
    part("•", Kind::FirstOnly, true, false),
];

const fn is_white(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// `line` の `at` バイト目から `part` の記号がある
fn matches_at(line: &[u8], at: usize, part: &Part) -> bool {
    let text = part.text.as_bytes();
    line.get(at..).is_some_and(|rest| rest.starts_with(text))
        && (!part.blank || line.get(at + text.len()).is_none_or(|&byte| is_white(byte)))
}

/// 行頭のコメントの記号（Neovim の `get_leader_len`）。行頭の空白と入れ子の記号を含めた長さ（バイト）と、
/// 最初の記号。`with_space` なら記号の後ろの空白も長さに含める
fn leader(line: &str, with_space: bool) -> Option<(usize, &'static Part)> {
    let bytes = line.as_bytes();
    let mut at = 0;
    let mut length = 0;
    let mut first: Option<&'static Part> = None;
    loop {
        while bytes.get(at).copied().is_some_and(is_white) {
            at += 1;
        }
        // 3 部分のコメントの途中（`*`）は終わり（`*/`）の頭でもあるので、終わりも探して長い方を使う
        let mut middle: Option<&'static Part> = None;
        let mut found: Option<&'static Part> = None;
        for part in &PARTS {
            if middle.is_some() && !matches!(part.kind, Kind::Middle | Kind::End) {
                break;
            }
            if first.is_some() && !part.nests {
                continue;
            }
            if !matches_at(bytes, at, part) {
                continue;
            }
            if part.kind == Kind::Middle {
                middle = Some(part);
                continue;
            }
            if middle.is_some_and(|middle| part.text.len() > middle.text.len()) {
                middle = None;
            }
            found = Some(part);
            break;
        }
        let Some(part) = middle.or(found) else {
            break;
        };
        at += part.text.len();
        length = at;
        while bytes.get(at).copied().is_some_and(is_white) {
            at += 1;
        }
        if with_space {
            length = at;
        }
        first.get_or_insert(part);
        if !part.nests {
            break;
        }
    }
    first.map(|part| (length, part))
}

/// `J` でつなぐ行から消す、行頭のコメントの記号の長さ（バイト。行頭の空白を含め、`with_space` なら後ろの空白も）。
/// 記号がない、3 部分のコメントの終わり（`*/`）、最初の行だけの記号（`-` `•`）なら 0
#[must_use]
pub fn leader_to_remove(line: &str, with_space: bool) -> usize {
    match leader(line, with_space) {
        Some((length, part)) if !matches!(part.kind, Kind::End | Kind::FirstOnly) => length,
        _ => 0,
    }
}

/// 行がコメントの中で終わる（行の中の最後のコメントの記号が、3 部分のコメントの終わり `*/` でない）。
/// 最初の行だけの記号 `-` `•` は記号として見ず、飛ばしてその前を探す（`// a -` はコメントの中で終わり、
/// `a -` は終わらない）。Neovim の `get_last_leader_offset` に `skip_first` を渡したもの。
/// この行に `J` でつなぐ次の行だけ、記号を消す
#[must_use]
pub fn ends_in_comment(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut last: Option<&'static Part> = None;
    let mut lower = 0;
    let mut at = bytes.len();
    // 後ろから探す。入れ子にできる記号なら、その前の記号も探す
    while at > lower {
        at -= 1;
        let Some(part) = PARTS.iter().find(|part| {
            part.kind != Kind::FirstOnly
                && matches_at(bytes, at, part)
                // 途中（`*`）は行頭の空白のあとだけ（`a * b` の `*` はコメントではない）
                && (part.kind != Kind::Middle || bytes[..at].iter().copied().all(is_white))
        }) else {
            continue;
        };
        last = Some(part);
        if part.nests {
            continue;
        }
        lower = at;
        // 見つけた記号の頭が、ほかの記号の終わりと重なるなら（`*/` と `/*`）、重なる分だけ前からも探す
        let found = part.text.as_bytes();
        for other in PARTS.iter().filter(|other| !std::ptr::eq(*other, part)) {
            let other = other.text.as_bytes();
            let mut offset = other.len().min(at);
            while offset > 0 && offset + found.len() > other.len() {
                offset -= 1;
                if other[offset..] == found[..other.len() - offset] {
                    lower = lower.min(at - offset);
                }
            }
        }
    }
    last.is_some_and(|part| part.kind != Kind::End)
}

/// Lua の `%s`（空白・タブ・改行・垂直タブ・改ページ・復帰）
const fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

fn indent_of(line: &str) -> &str {
    let rest = line.trim_start_matches(is_space);
    line.get(..line.len() - rest.len()).unwrap_or_default()
}

fn is_blank(line: &str) -> bool {
    line.chars().all(is_space)
}

/// コメントの行か（空白のあとに記号 `mark`）
#[must_use]
pub fn is_comment(line: &str, mark: &str) -> bool {
    line.trim_start_matches(is_space).starts_with(mark)
}

/// 行のコメントを付け外しする（Neovim の `runtime/lua/vim/_comment.lua` と同じ）:
///
/// - 空白だけでない行がすべてコメントなら外す。`m ` を先に、なければ `m` を外し、残りが空白だけなら前の字下げも
///   消す
/// - そうでなければ付ける。空白だけでない行のいちばん短い字下げの後ろに `m ` を入れ、空白だけの行は `字下げ m`
#[must_use]
pub fn toggle_comments(lines: &[String], mark: &str) -> Vec<String> {
    let mut indent: Option<&str> = None;
    let mut commented = true;
    for line in lines.iter().filter(|line| !is_blank(line)) {
        let own = indent_of(line);
        if indent.is_none_or(|shortest| own.len() < shortest.len()) {
            indent = Some(own);
        }
        commented &= is_comment(line, mark);
    }
    if commented {
        return lines.iter().map(|line| uncomment(line, mark)).collect();
    }
    let indent = indent.unwrap_or_default();
    lines
        .iter()
        .map(|line| {
            if is_blank(line) {
                format!("{indent}{mark}")
            } else {
                let rest = line.get(indent.len()..).unwrap_or(line);
                format!("{indent}{mark} {rest}")
            }
        })
        .collect()
}

fn uncomment(line: &str, mark: &str) -> String {
    let indent = indent_of(line);
    let rest = line.get(indent.len()..).unwrap_or(line);
    let spaced = format!("{mark} ");
    let Some(body) = rest
        .strip_prefix(spaced.as_str())
        .or_else(|| rest.strip_prefix(mark))
    else {
        return line.to_string();
    };
    if is_blank(body) {
        body.to_string()
    } else {
        format!("{indent}{body}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_go_after_the_shortest_indent_and_come_off_when_all_lines_have_them() {
        let lines = |lines: &[&str]| lines.iter().map(ToString::to_string).collect::<Vec<_>>();
        let commented = toggle_comments(&lines(&["  a", "    b", "", "  c"]), "//");
        assert_eq!(commented, ["  // a", "  //   b", "  //", "  // c"]);
        assert_eq!(
            toggle_comments(&commented, "//"),
            ["  a", "    b", "", "  c"]
        );
    }

    /// 期待値は Neovim（`nvim --clean`、filetype なし）で確かめた
    #[test]
    fn a_line_ends_in_a_comment_unless_its_last_leader_closes_one() {
        for line in [
            "// a",
            "x = 1; // a",
            "a //",
            "# a",
            "x # a",
            "> a",
            "/* a",
            "- a // b",
        ] {
            assert!(ends_in_comment(line), "{line:?}");
        }
        for line in [
            "",
            "x = 1;",
            "#a",
            "#!x",
            "a#b",
            "-a",
            "- a",
            "a - b",
            "• a",
            "/* a */",
            "/* a */ x",
            "// a */",
            "a * b",
        ] {
            assert!(!ends_in_comment(line), "{line:?}");
        }
        assert!(
            ends_in_comment(" * a"),
            "行頭の `*` は 3 部分のコメントの途中"
        );
        assert!(
            !ends_in_comment("a -"),
            "最初の行だけの記号は、`J` のコメントの記号として扱わない（Neovim 0.13）"
        );
    }

    /// 最初の行だけの記号（`-` `•`）は飛ばして、その前の記号を見る（Neovim の `get_last_leader_offset` の
    /// `skip_first`）。期待値は Neovim 0.13.0（`nvim --clean`、filetype なし）の `J` で確かめた
    #[test]
    fn a_first_line_only_leader_at_the_end_is_skipped() {
        for line in ["// a -", "// a - b", "//-", "// a •", "- a // b -", "# a -"] {
            assert!(ends_in_comment(line), "{line:?}");
        }
        for line in ["a -", "-", "/* a */ -"] {
            assert!(!ends_in_comment(line), "{line:?}");
        }
    }

    /// 見つけた記号の頭がほかの記号の終わりと重なるなら、重なる分だけ前も探し、前の記号を最後の記号とする。
    /// 期待値は Neovim（`nvim --clean`、filetype なし）の `J` で確かめた
    #[test]
    fn a_leader_overlapping_the_one_before_it_gives_way() {
        assert!(
            !ends_in_comment("a*/*"),
            "`/*` の `/` は `*/` の終わりでもあるので、最後の記号は `*/`"
        );
        assert!(
            ends_in_comment("x*/# y"),
            "`#` はどの記号の終わりとも重ならないので、その前の `*/` は探さない"
        );
    }

    #[test]
    fn the_leader_to_remove_includes_blanks_around_it() {
        assert_eq!(leader_to_remove("// b", true), 3);
        assert_eq!(leader_to_remove("  //  b", true), 6);
        assert_eq!(
            leader_to_remove("//   b", false),
            2,
            "gJ は後ろの空白を残す"
        );
        assert_eq!(leader_to_remove("/// b", true), 2, "`///` は `//` と `/`");
        assert_eq!(leader_to_remove("> > b", true), 4, "`>` は入れ子ごと");
        assert_eq!(leader_to_remove(">> b", true), 3);
        assert_eq!(leader_to_remove(" * b", true), 3);
        assert_eq!(leader_to_remove("XCOMM b", true), 6);
    }

    #[test]
    fn some_lines_keep_their_leader() {
        assert_eq!(leader_to_remove("b", true), 0);
        assert_eq!(leader_to_remove("#b", true), 0, "`#` は後ろに空白が要る");
        assert_eq!(leader_to_remove("-b", true), 0);
        assert_eq!(
            leader_to_remove(" */", true),
            0,
            "3 部分のコメントの終わりは残す"
        );
        assert_eq!(
            leader_to_remove("- b", true),
            0,
            "最初の行だけの記号は、次の行の別の項目の始まりなので残す（Neovim 0.13）"
        );
        assert_eq!(leader_to_remove("  • b", true), 0);
    }
}
