//! `gq` `gw`: 行を整形する（Neovim の `format_lines` と `internal_format`。既定の `formatoptions` の `tcqj`）。
//!
//! 段落（空白だけでない行が続き、行頭のコメントの記号が同じもの）ごとに 1 行につなぎ、`textwidth` を超える分を
//! 空白で折り返す。折り返した行には、コメントの記号（`//` `#` `>` など）を付け直し、字下げをそろえる。
//! 空白のない所（日本語の文の中など）では折り返さない（Neovim の既定の `formatoptions` に `m` がない）。
//!
//! 字下げはそのまま写す（Neovim は `expandtab` ならタブを空白に直すが、zz は `o` と同じく元の字下げを使う）。

use unicode_segmentation::UnicodeSegmentation;

use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;

use super::comments::{self, CommentLeader, Kind};

/// `textwidth` が 0 のときの幅（Neovim はウィンドウの幅 − 1 と 79 の小さい方。zz は画面の幅を知らないので 79）
pub const DEFAULT_TEXT_WIDTH: usize = 79;

/// 段落の区切りになる nroff のマクロ（Neovim の `paragraphs` と `sections` の既定。2 文字ずつ。空白は行末か
/// 空白に当たる）
const MACROS: &[u8] = b"IPLPPPQPP TPHPLIPpLpItpplpipbpSHNHH HUnhsh";

/// 整形の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Formatted {
    /// 整形した行（範囲の行と置き換える）
    pub lines: Vec<String>,
    /// 覚えておいた位置（`gw` のカーソル）の行き先: `lines` の中の行と、行頭からのバイト数。行末を越えることが
    /// ある（Neovim は折り返しで消した空白の上の位置を前の行に残し、最後にカーソルを置ける所へ丸める）
    pub tracked: Option<(usize, usize)>,
    /// 最後に整形した段落の最後の行が、幅を超えるのに折り返せなかったなら、その行の最後の空白でない文字（`lines`
    /// の中の行とバイト数）。Neovim は折り返す所を探すのにカーソルを幅の列へ動かして戻し、そこで覚えた見た目の列を
    /// 古いまま残す: 整形のあとのカーソルがちょうどこの位置なら、上下に動くときの列が幅になる
    pub stuck: Option<(usize, usize)>,
    /// どこかで折り返したか（Neovim は折り返すたびに行を開き、`U` で戻す行を忘れる）
    pub broke: bool,
}

const fn is_white(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// `lines`（範囲の行）を幅 `width`（見た目の列）に整形する。`tracked` は `lines` の中の位置（行とバイト数）で、
/// 整形したあとの行き先を [`Formatted::tracked`] に返す。`above(k)` は範囲より上の行（0 がすぐ上。なければ
/// `None`。3 部分のコメントの始めを探すのに使う）
pub(super) fn format_lines(
    lines: &[String],
    width: usize,
    tab_width: TabWidth,
    tracked: Option<(usize, usize)>,
    above: &dyn Fn(usize) -> Option<String>,
) -> Formatted {
    let column_on = |line: usize| {
        tracked
            .filter(|&(tracked_line, _)| tracked_line == line)
            .map(|(_, column)| column)
    };
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut moved = None;
    let mut stuck = None;
    let mut broke = false;
    let mut index = 0;
    while index < lines.len() {
        let first = &lines[index];
        let leader = comments::format_leader(first);
        if !in_paragraph(first, leader) {
            if let Some(column) = column_on(index) {
                moved = Some((out.len(), column));
            }
            out.push(first.clone());
            index += 1;
            continue;
        }
        // 段落の行を 1 行につなぐ。つないで幅の 3 倍より長くなったら、次をつなぐ前に折り返し、最後の行に
        // つないでいく（Neovim の `force_format`。段落が続くかも、その最後の行で見る）
        let mut joined = first.clone();
        let mut column = column_on(index);
        let mut last = index;
        while let Some(next) = lines.get(last + 1) {
            let next_leader = comments::format_leader(next);
            if !in_paragraph(next, next_leader) || !continues(&joined, leader, next, next_leader) {
                break;
            }
            if last > index && joined.len() > width * 3 {
                let broken =
                    break_line(joined, width, tab_width, column, &Earlier::new(&out, above));
                let mut pieces = broken.pieces;
                broke |= pieces.len() > 1;
                joined = pieces.pop().unwrap_or_default();
                column = match broken.moved {
                    Some((piece, column)) if piece < pieces.len() => {
                        moved = Some((out.len() + piece, column));
                        None
                    }
                    piece_column => piece_column.map(|(_, column)| column),
                };
                out.extend(pieces);
            }
            last += 1;
            let joined_column = join(&mut joined, next, next_leader, column_on(last));
            column = column.or(joined_column);
        }
        let start = out.len();
        let broken = break_line(joined, width, tab_width, column, &Earlier::new(&out, above));
        if let Some((piece, column)) = broken.moved {
            moved = Some((start + piece, column));
        }
        stuck = broken
            .stuck
            .map(|column| (start + broken.pieces.len() - 1, column));
        broke |= broken.pieces.len() > 1;
        out.extend(broken.pieces);
        index = last + 1;
    }
    Formatted {
        lines: out,
        tracked: moved,
        stuck,
        broke,
    }
}

/// 段落に入る行か（Neovim の `fmt_check_par` の逆）: コメントの記号のあとに空白でない文字があり、記号が 3 部分の
/// コメントの終わり（`*/`）でなく、nroff のマクロや改ページで始まらない
fn in_paragraph(line: &str, leader: Option<CommentLeader>) -> bool {
    let length = leader.map_or(0, |leader| leader.len);
    let rest = line.get(length..).unwrap_or_default();
    !rest.trim_start_matches([' ', '\t']).is_empty()
        && leader.is_none_or(|leader| leader.kind != Kind::End)
        && !starts_section(line)
}

/// nroff のマクロ（`.PP` `.SH` など）か改ページで始まる行（Neovim の `startPS`）
fn starts_section(line: &str) -> bool {
    let bytes = line.as_bytes();
    match bytes.first() {
        Some(b'\x0c') => true,
        Some(b'.') => {
            let (first, second) = (bytes.get(1).copied(), bytes.get(2).copied());
            let ends = |byte: Option<u8>| matches!(byte, None | Some(b' '));
            MACROS.chunks(2).any(|pair| {
                let (one, two) = (pair[0], pair.get(1).copied());
                (Some(one) == first || (one == b' ' && ends(first)))
                    && (two == second || (ends(two) && (first.is_none() || ends(second))))
            })
        }
        _ => false,
    }
}

/// 段落が次の行へ続くか（Neovim の `same_leader` と、そのあとの `//` の決まり）。`joined` はここまでつないだ行、
/// `leader` はその（段落の最初の行の）コメントの記号
fn continues(
    joined: &str,
    leader: Option<CommentLeader>,
    next: &str,
    next_leader: Option<CommentLeader>,
) -> bool {
    same_leader(joined, leader, next, next_leader)
        // 次の行が `//` で始まり、この行の文の後ろに `//` のコメントがあれば、段落は続く
        || next_leader.is_some_and(|leader| leader.kind == Kind::Line && leader.text == "//")
            && line_comment_column(joined).is_some()
}

/// 2 つの行のコメントの記号が同じか（Neovim の `same_leader`）
fn same_leader(
    joined: &str,
    leader: Option<CommentLeader>,
    next: &str,
    next_leader: Option<CommentLeader>,
) -> bool {
    let Some(leader) = leader else {
        return next_leader.is_none();
    };
    match leader.kind {
        // 最初の行だけの記号（`-`）: 次の行に記号がなければ続く
        Kind::FirstOnly => return next_leader.is_none(),
        Kind::End => return false,
        // 3 部分のコメントの始め（`/*`）: 後ろに文があり、次の行が途中（`*`）なら続く
        Kind::Start => {
            return joined.len() > leader.len
                && next_leader.is_some_and(|next| next.kind == Kind::Middle);
        }
        Kind::Line | Kind::Middle => {}
    }
    // 空白でない文字が同じ並びか（空白の数は問わない）
    let (line1, line2) = (joined.as_bytes(), next.as_bytes());
    let next_length = next_leader.map_or(0, |next| next.len);
    let mut index1 = line1.iter().take_while(|&&byte| is_white(byte)).count();
    let mut index2 = 0;
    while index2 < next_length {
        let byte = line2[index2];
        if is_white(byte) {
            while line1.get(index1).copied().is_some_and(is_white) {
                index1 += 1;
            }
        } else if line1.get(index1) == Some(&byte) {
            index1 += 1;
        } else {
            break;
        }
        index2 += 1;
    }
    index2 == next_length && index1 == leader.len
}

/// 行の中の `//` のコメントの位置（Neovim の `check_linecomment`。`*//*` の `//` は除く。Neovim は文字列の
/// 中の `//` も除くが、zz は見ない）
fn line_comment_column(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    (0..bytes.len().saturating_sub(1)).find(|&at| {
        bytes[at] == b'/'
            && bytes[at + 1] == b'/'
            && (at == 0 || bytes[at - 1] != b'*' || bytes.get(at + 2) != Some(&b'*'))
    })
}

/// `next` の行を `joined` につなぐ（Neovim の `format_lines` の中のつなぎ方: 次の行のコメントの記号を消してから、
/// `formatoptions` を使わない `J`）。`column` は `next` の中の覚えておいた位置で、つないだあとの `joined` の中の
/// 位置を返す（Neovim の `mark_col_adjust` と同じに動かす。消した記号と空白の上なら、つないだ所のあたりへ）
fn join(
    joined: &mut String,
    next: &str,
    next_leader: Option<CommentLeader>,
    column: Option<usize>,
) -> Option<usize> {
    let leader = next_leader.map_or(0, |leader| leader.len);
    let rest = next.get(leader..).unwrap_or_default();
    let column = column.map(|column| column.saturating_sub(leader));
    let content = rest.trim_start_matches([' ', '\t']);
    let removed = rest.len() - content.len();
    let space = !content.is_empty()
        && !content.starts_with(')')
        && !joined.is_empty()
        && !joined.ends_with([' ', '\t']);
    // 空白を入れる位置（入れなければ、つないだ文字列の頭）
    let joint = joined.len();
    if space {
        joined.push(' ');
    }
    joined.push_str(content);
    let spaces_removed = removed.cast_signed() - isize::from(space);
    let shift = joint.cast_signed() - spaces_removed;
    column.map(|column| {
        let column = column.cast_signed();
        if shift < 0 && column <= -shift {
            0
        } else if column < spaces_removed {
            joint
        } else {
            (column + shift).cast_unsigned()
        }
    })
}

/// 行の頭から `end` バイトまでの見た目の幅
pub(super) fn display_width(line: &str, end: usize, tab_width: TabWidth) -> usize {
    line.get(..end)
        .unwrap_or(line)
        .graphemes(true)
        .fold(0, |column, grapheme| {
            column + grapheme_cells(grapheme, column, tab_width)
        })
}

/// 見た目の列 `column` にかかる文字の先頭（行が短ければ行末。Neovim の Insert モードの `coladvance`）
fn offset_at(line: &str, column: usize, tab_width: TabWidth) -> usize {
    let mut start = 0;
    for (at, grapheme) in line.grapheme_indices(true) {
        start += grapheme_cells(grapheme, start, tab_width);
        if column < start {
            return at;
        }
    }
    line.len()
}

/// 折り返す行より上の行（3 部分のコメントの始めを探すため）
struct Earlier<'a> {
    /// 範囲の中で整形し終えた行
    formatted: &'a [String],
    /// 範囲より上の行（[`format_lines`] の `above`）
    above: &'a dyn Fn(usize) -> Option<String>,
}

impl<'a> Earlier<'a> {
    const fn new(formatted: &'a [String], above: &'a dyn Fn(usize) -> Option<String>) -> Self {
        Self { formatted, above }
    }
}

/// 1 行を折り返した結果
struct Broken {
    pieces: Vec<String>,
    /// 覚えておいた位置の行き先（何番目の行と、行頭からのバイト数）
    moved: Option<(usize, usize)>,
    /// 最後の行が幅を超えるのに折り返せなかったなら、その最後の空白でない文字（[`Formatted::stuck`]）
    stuck: Option<usize>,
}

/// 1 行を幅 `width` で折り返す（Neovim の `internal_format`）。`column` は覚えておいた位置
fn break_line(
    line: String,
    width: usize,
    tab_width: TabWidth,
    column: Option<usize>,
    earlier: &Earlier,
) -> Broken {
    let mut pieces = Vec::new();
    let mut current = line;
    let mut column = column;
    let mut moved = None;
    let mut stuck = None;
    // 記号のない行を折り返したら、その先の行にも記号を付けない
    let mut comments_on = true;
    loop {
        let split = match break_point(&current, width, tab_width, &mut comments_on) {
            Break::At(split) => split,
            Break::Fits => break,
            Break::Stuck(last) => {
                stuck = Some(last);
                break;
            }
        };
        let leader = comments_on
            .then(|| comments::format_leader(&current))
            .flatten();
        let mut next = match leader {
            // 3 部分のコメントが前の行に残す所で終わるなら、記号を付けず、始めの行の字下げにそろえる
            Some(leader) => match comment_end(&current, leader, split.blank) {
                Some(end) => {
                    let lines = pieces.iter().rev().chain(earlier.formatted.iter().rev());
                    let outside = (0..).map_while(earlier.above);
                    comment_start_indent(&current, end, lines.cloned().chain(outside))
                        .unwrap_or_else(|| indentation(&current).to_string())
                }
                None => continued_leader(&current, leader),
            },
            None => indentation(&current).to_string(),
        };
        let prefix = next.len();
        next.push_str(&current[split.word..]);
        if let Some(at) = column {
            if at >= split.word {
                column = Some(at - split.word + prefix);
            } else {
                moved = Some((pieces.len(), at));
                column = None;
            }
        }
        current.truncate(split.blank);
        pieces.push(current);
        current = next;
    }
    if let Some(at) = column {
        moved = Some((pieces.len(), at));
    }
    pieces.push(current);
    Broken {
        pieces,
        moved,
        stuck,
    }
}

/// 折り返す所: 空白の始まり（前の行の終わり）と、空白のあとの語の始まり（次の行に送る）
struct Split {
    blank: usize,
    word: usize,
}

/// 折り返す所を探した結果
enum Break {
    /// 幅に収まる（行頭の 1 文字だけのときも、Neovim は探さない）
    Fits,
    /// 幅を超えるが、折り返せる空白がない。最後の空白でない文字のバイト数。幅の列の文字がタブか、幅の列で
    /// 始まらない（全角の文字の 2 桁目）なら、Neovim は見た目の列を覚えないので `Fits` にする
    /// （[`Formatted::stuck`]）
    Stuck(usize),
    At(Split),
}

/// 幅を超える行を折り返す所（Neovim の `internal_format` の探し方）。最後の空白でない文字から前へ空白を探し、
/// 空白の前までが幅に収まる最初の空白で折る。収まる空白がなければ、いちばん前の空白で折る（長い語は折らない）。
/// 字下げの中とコメントの記号の中では折らない。`comments_on` は記号を見るか（記号のない行を見たら切る）
fn break_point(line: &str, width: usize, tab_width: TabWidth, comments_on: &mut bool) -> Break {
    let bytes = line.as_bytes();
    // カーソルは最後の空白でない文字（空白だけなら行頭）
    let (last, last_char) = line
        .char_indices()
        .rev()
        .find(|&(_, ch)| !matches!(ch, '\t'..='\r' | ' '))
        .unwrap_or((0, ' '));
    if display_width(line, last + last_char.len_utf8(), tab_width) <= width {
        return Break::Fits;
    }
    let leader = if *comments_on {
        comments::format_leader(line).map_or(0, |leader| leader.len)
    } else {
        0
    };
    if leader == 0 {
        *comments_on = false;
    }
    if last == 0 {
        return Break::Fits;
    }
    let want = offset_at(line, width, tab_width);
    let mut found = None;
    let mut at = last;
    loop {
        if is_white(bytes[at]) {
            while at > 0 && is_white(bytes[at]) {
                at = previous(line, at);
            }
            if at < leader || (at == 0 && is_white(bytes[0])) {
                break;
            }
            // 空白の始まり
            at = next_char(line, at);
            found = Some(at);
            if at <= want {
                break;
            }
        }
        if at == 0 {
            break;
        }
        at = previous(line, at);
    }
    match found {
        Some(blank) => Break::At(Split {
            blank,
            word: blank
                + bytes[blank..]
                    .iter()
                    .take_while(|&&byte| is_white(byte))
                    .count(),
        }),
        None if bytes.get(want) == Some(&b'\t') => Break::Fits,
        // 幅の列が全角の文字の 2 桁目なら、Neovim の `coladvance` は失敗して見た目の列を覚えない
        None if display_width(line, want, tab_width) != width => Break::Fits,
        None => Break::Stuck(last),
    }
}

/// `at` の前の文字の頭
fn previous(line: &str, at: usize) -> usize {
    line[..at]
        .char_indices()
        .next_back()
        .map_or(0, |(start, _)| start)
}

/// `at` の次の文字の頭
fn next_char(line: &str, at: usize) -> usize {
    line[at..]
        .chars()
        .next()
        .map_or(at, |ch| at + ch.len_utf8())
}

/// 3 部分のコメントの記号で始まる行で、コメントが前の行に残す所で終わるなら、終わり（`*/`）の位置（Neovim の
/// `open_line` の `comment_end`）。始め・途中の記号（`/*` `*`）なら、記号のあとから `blank`（前の行に残す所の
/// 終わり）までの `*/`。終わりの記号で始まる行なら、その記号
fn comment_end(line: &str, leader: CommentLeader, blank: usize) -> Option<usize> {
    match leader.kind {
        Kind::Start | Kind::Middle => {
            let kept = line.get(leader.len..blank)?;
            kept.find("*/").map(|at| leader.len + at)
        }
        Kind::End => Some(indentation(line).len()),
        Kind::Line | Kind::FirstOnly => None,
    }
}

/// コメントの終わり（`line` の `end` の `*/`）から前へ、始め（`/*`）を探し、その行の字下げ（Neovim の
/// `findmatch` が `*/` から探すとき: 前のコメントの終わりかテキストの頭までで、いちばん前の `/*`）。`earlier` は
/// `line` より上の行を近い順に。見つからなければ `None`
fn comment_start_indent(
    line: &str,
    end: usize,
    earlier: impl Iterator<Item = String>,
) -> Option<String> {
    let mut found: Option<String> = None;
    let mut scan = |text: &str, limit: usize| -> Option<Option<String>> {
        let bytes = text.as_bytes();
        let line_comment = line_comment_column(text).unwrap_or(usize::MAX);
        for at in (1..limit).rev() {
            let (before, here) = (bytes[at - 1], bytes[at]);
            if before == b'/'
                && here == b'*'
                && (at == 1 || bytes[at - 2] != b'*')
                && at < line_comment
            {
                found = Some(indentation(text).to_string());
            } else if before == b'*' && here == b'/' {
                // 前のコメントの終わり: それより後ろの始めを使う（`/*/` なら、その始め）
                if found.is_some() {
                    return Some(found.take());
                }
                let opens = at > 1 && bytes[at - 2] == b'/' && at <= line_comment;
                return Some(opens.then(|| indentation(text).to_string()));
            }
        }
        None
    };
    if let Some(result) = scan(line, end) {
        return result;
    }
    for text in earlier {
        if let Some(result) = scan(&text, text.len()) {
            return result;
        }
    }
    found
}

/// 行頭の空白
fn indentation(line: &str) -> &str {
    let content = line.trim_start_matches([' ', '\t']);
    &line[..line.len() - content.len()]
}

/// 折り返した次の行の頭に付けるもの（Neovim の `open_line` のコメントの記号の扱い）。ふつうは記号をそのまま
/// （行頭の空白と後ろの空白も）。最初の行だけの記号（`-` `•`）は同じ幅の空白に、3 部分のコメントの始め（`/*`）は
/// 途中の記号（`*`）にする
fn continued_leader(line: &str, leader: CommentLeader) -> String {
    let text = &line[..leader.len];
    match leader.kind {
        Kind::FirstOnly => {
            let mut out = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(ch) = chars.next() {
                if matches!(ch, ' ' | '\t') {
                    out.push(ch);
                } else if chars.peek() != Some(&'\t') {
                    // タブの前の文字は空白にせず消す（字下げの幅を変えない）
                    let width = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
                    out.extend(std::iter::repeat_n(' ', width.max(1)));
                }
            }
            out
        }
        // `s1:/*,mb:*`: 始めの記号を途中の記号に替えて 1 列右へずらし、後ろの空白を 1 つ減らす（文の位置は
        // そろえる。タブがあれば減らさない）。始めの記号の後ろに空白がなければ、途中の記号の後ろに空白を 1 つ
        // 入れる（途中の記号は後ろに空白が要る `b`）
        Kind::Start => {
            let indent = indentation(text);
            let after = &text[indent.len() + leader.text.len()..];
            let mut middle = format!("* {after}");
            if middle.ends_with(' ') && !middle.contains('\t') {
                middle.pop();
            }
            if after.is_empty() {
                middle.push(' ');
            }
            format!("{indent} {middle}")
        }
        Kind::Line | Kind::Middle | Kind::End => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(lines: &[&str], width: usize) -> Vec<String> {
        let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
        format_lines(&lines, width, TabWidth::DEFAULT, None, &|_| None).lines
    }

    /// 期待値は Neovim（`nvim --clean`、`textwidth` を決めて `gq`）で確かめた
    #[test]
    fn paragraphs_are_joined_and_broken_at_blanks() {
        assert_eq!(
            format(&["aaa bbb ccc ddd eee   "], 10),
            ["aaa bbb", "ccc ddd", "eee   "]
        );
        assert_eq!(
            format(&["aaa", "    bbb", "  ccc ddd eee fff"], 10),
            ["aaa bbb", "ccc ddd", "eee fff"]
        );
        assert_eq!(
            format(&["aaaaaaaaaaaaaa bbb ccc"], 10),
            ["aaaaaaaaaaaaaa", "bbb ccc"]
        );
        assert_eq!(format(&["  aaa  bbb   ccc"], 10), ["  aaa  bbb", "  ccc"]);
        assert_eq!(format(&["aaa (bbb", ") ccc"], 30), ["aaa (bbb) ccc"]);
        assert_eq!(
            format(&["日本語 テキスト 日本語 テキスト"], 10),
            ["日本語", "テキスト", "日本語", "テキスト"]
        );
        assert_eq!(
            format(&["日本語のテキスト", "です"], 10),
            ["日本語のテキスト", "です"]
        );
    }

    #[test]
    fn comment_leaders_are_repeated_or_blanked() {
        assert_eq!(
            format(&["// aaa bbb ccc ddd eee"], 10),
            ["// aaa bbb", "// ccc ddd", "// eee"]
        );
        assert_eq!(
            format(&["> > aaa", "> > bbb ccc ddd", "> eee"], 10),
            ["> > aaa", "> > bbb", "> > ccc", "> > ddd", "> eee"]
        );
        assert_eq!(
            format(&["  - aaa bbb ccc"], 10),
            ["  - aaa", "    bbb", "    ccc"]
        );
        assert_eq!(
            format(&["• aaa bbb ccc ddd eee"], 10),
            ["• aaa bbb", "  ccc ddd", "  eee"]
        );
        assert_eq!(
            format(&["- aaa", "  bbb", "- ccc"], 10),
            ["- aaa bbb", "- ccc"]
        );
        assert_eq!(
            format(&["/* aaa bbb ccc ddd eee */"], 10),
            ["/* aaa bbb", " * ccc ddd", " * eee */"]
        );
        assert_eq!(
            format(&["/* aaa", " * bbb ccc ddd eee fff", " */"], 10),
            ["/* aaa bbb", " * ccc ddd", " * eee fff", " */"]
        );
        // 記号のあとの文を次の行の `//` とつなぐ（記号で始まらない行なので、折り返しても記号を付けない）
        assert_eq!(
            format(&["x = 1; // aaa", "// bbb ccc ddd eee"], 10),
            ["x = 1; //", "aaa bbb", "ccc ddd", "eee"]
        );
        assert_eq!(format(&["# aaa", "# # bbb"], 20), ["# aaa # bbb"]);
        // 3 部分のコメントが前の行に残す所で終わるなら、記号を付けず、始めの行の字下げにそろえる
        assert_eq!(format(&["    /* */ (e)"], 12), ["    /* */", "    (e)"]);
        assert_eq!(format(&["/* */ bb )"], 8), ["/* */ bb", ")"]);
        assert_eq!(format(&["* # */ /* ) /*"], 13), ["* # */ /* )", "/*"]);
        assert_eq!(format(&["* */ dddddddd"], 2), ["* */", "dddddddd"]);
        assert_eq!(
            format(&["• (e) • > bb /*", "/* */ *"], 3),
            ["• (e)", "  • >", "    bb", "    /*", "/* */", "    *"]
        );
        assert_eq!(
            format(&["    - 日本語 */ aaa )"], 2),
            ["    - 日本語", "      */ aaa", "      )"]
        );
        // 後ろに空白のない始めの記号は、途中の記号の後ろに空白を入れる
        assert_eq!(
            format(&["    - aaa /*", ") /* *"], 12),
            ["    - aaa", "      /*) /*", "       * *"]
        );
        assert_eq!(
            format(&["#aaa bbb ccc ddd eee"], 10),
            ["#aaa bbb", "ccc ddd", "eee"]
        );
    }

    /// つないだ行が幅の 3 倍より長くなったら、次をつなぐ前に折り返す。段落が続くかは、その最後の行で見る
    #[test]
    fn long_joined_lines_are_broken_before_joining_more() {
        assert_eq!(
            format(&["(e) // (e) •", "dddddddd // *", "  ) */ -"], 9),
            ["(e) //", "(e) •", "dddddddd", "// *) */", "// -"]
        );
        assert_eq!(
            format(&["c", "  aaa aaa //", "  日本語"], 2),
            ["c", "aaa", "aaa", "// 日本語"]
        );
        // 段落の最初の行は、長くても先に折り返さない
        assert_eq!(
            format(&["  aaa aaa //", "  日本語"], 2),
            ["  aaa", "  aaa", "  //", "  日本語"]
        );
    }

    #[test]
    fn nroff_macros_and_blank_lines_end_paragraphs() {
        assert_eq!(
            format(&["aaa bbb", ".PP", "ccc ddd"], 10),
            ["aaa bbb", ".PP", "ccc ddd"]
        );
        assert_eq!(
            format(&["aaa bbb", ".P", "ccc ddd"], 10),
            ["aaa bbb", ".P", "ccc ddd"]
        );
        assert_eq!(
            format(&["aaa bbb", ".Px", "ccc ddd"], 10),
            ["aaa bbb", ".Px ccc", "ddd"]
        );
        assert_eq!(
            format(&["aaa bbb", ".SH x", "ccc ddd"], 10),
            ["aaa bbb", ".SH x", "ccc ddd"]
        );
        assert_eq!(
            format(&["aaa", "", "  ", "bbb"], 10),
            ["aaa", "", "  ", "bbb"]
        );
    }
}
