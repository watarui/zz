//! 行番号と行範囲（`%` `.` `$` `10` `3,8` `'<,'>` `'a` `+2`）を読む

use std::ops::Range;

use super::{ParseError, Scene};

/// 1 つの行番号を読んだ値: 1 始まりの行番号か、決まらなかったわけ
pub(super) type Line = Result<usize, Unresolved>;

/// 行番号が決まらなかったわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unresolved {
    /// 印がまだ付いていない（Vim の E20）
    MarkNotSet,
    /// 行番号にならない（先頭の行より前へずれた・数えられないほど大きい）
    NotALine,
}

/// 読んだ範囲
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TypedRange {
    /// 0 始まりの半開区間（最後の行を越えることもある）
    Lines(Range<usize>),
    /// 行番号にならない行を指す（先頭の行より前・数えられないほど大きい）。コマンドを読んでから E16 で断る
    NotALine,
}

/// 行範囲（`%` `.` `$` `10` `3,8` `'<,'>` `2;+1`）を読み、残りの文字列と一緒に返す。範囲がなければ `None`。
/// 付いていない印を使っていれば [`ParseError::MarkNotSet`]（Vim の E20。コマンドを読む前に断る）。最後の行を
/// 越える範囲も、そのまま返す。
///
/// `,` の前後の省いた行番号は今の行（`:,+1d` は `:.,.+1d`）。`;` は、後ろの行番号を前の行番号の行から数え、
/// 後ろを省いたら前の行番号の行（`:3;+1d` は 3〜4 行目、`:3;d` は 3 行目）。3 つ以上の行番号は、最後の 2 つを
/// 範囲にする（`:1,2,3d` は 2〜3 行目。Visual から開いた `:'<,'>` の後ろに打った範囲も）。どれも Neovim と同じ
pub(super) fn parse_range<'a>(
    input: &'a str,
    scene: &Scene<'_>,
) -> Result<(Option<TypedRange>, &'a str), ParseError> {
    if let Some(rest) = input.strip_prefix('%') {
        return Ok((Some(TypedRange::Lines(0..scene.last + 1)), rest));
    }
    let current = Ok(scene.current + 1);
    let (mut last, mut rest) = match address(input, scene) {
        Some(found) => found,
        None if input.starts_with([',', ';']) => (current, input),
        None => return Ok((None, input)),
    };
    let mut first = last;
    // `;` で数え始める行を、後ろの行番号すべてに残す（Neovim はカーソルを動かす）
    let mut here = scene.clone();
    loop {
        // 範囲から落ちる行番号の印も確かめる（Neovim は読むたびに E20 で断る）
        if last == Err(Unresolved::MarkNotSet) {
            return Err(ParseError::MarkNotSet);
        }
        let next = if let Some(after) = rest.strip_prefix(',') {
            address(after, &here).unwrap_or((Ok(here.current + 1), after))
        } else if let Some(after) = rest.strip_prefix(';') {
            // 前の行番号が行にならなければ、範囲はたいてい E16 になるので、後ろは先頭の行から数える
            here.current = last.map_or(0, |line| line.saturating_sub(1));
            address(after, &here).unwrap_or((last, after))
        } else {
            break;
        };
        first = last;
        (last, rest) = next;
    }
    let range = match (first, last) {
        (Err(Unresolved::MarkNotSet), _) | (_, Err(Unresolved::MarkNotSet)) => {
            return Err(ParseError::MarkNotSet);
        }
        (Err(Unresolved::NotALine), _) | (_, Err(Unresolved::NotALine)) => TypedRange::NotALine,
        (Ok(first), Ok(last)) => {
            // 0 行目（`:0` `:-` を先頭の行で）は先頭の行（Vim と同じ）
            let (first, last) = (first.saturating_sub(1), last.saturating_sub(1));
            TypedRange::Lines(first.min(last)..first.max(last) + 1)
        }
    };
    Ok((Some(range), rest))
}

/// 1 つの行番号。Vim と同じ 1 始まりで、`0` は先頭の行の前（`:m0` の行き先。範囲なら先頭の行）。
/// 印（`'a` `''` `'<` `'>`）が付いていなければ値は [`Unresolved::MarkNotSet`]。
/// 後ろに `+2` `-1` `+`（`+1` と同じ）を続けて、そこからずらせる（符号のない数は `+` と同じ。`.2` は `.+2`、
/// `'>1` は `'>+1`。Neovim と同じ）。`+2` だけなら今の行から（`:.,+1d`）。0 より前へずれたら値は
/// [`Unresolved::NotALine`]（範囲なら E16、`:m` `:t` の行き先なら読めないコマンド）
pub(super) fn address<'a>(input: &'a str, scene: &Scene<'_>) -> Option<(Line, &'a str)> {
    let (base, mut rest) = match base_address(input, scene) {
        Some(found) => found,
        None if input.starts_with(['+', '-']) => (Ok(scene.current + 1), input),
        None => return None,
    };
    let mut line = base;
    while let Some(next) = rest
        .chars()
        .next()
        .filter(|ch| matches!(ch, '+' | '-') || ch.is_ascii_digit())
    {
        let (sign, after) = if next.is_ascii_digit() {
            ('+', rest)
        } else {
            (next, &rest[1..])
        };
        let digits = leading_digits(after);
        let amount = if digits == 0 {
            1
        } else {
            after[..digits].parse().ok()?
        };
        rest = &after[digits..];
        line = line.and_then(|line| {
            if sign == '+' {
                line.checked_add(amount)
            } else {
                line.checked_sub(amount)
            }
            .ok_or(Unresolved::NotALine)
        });
    }
    Some((line, rest))
}

/// 先頭の数字の桁数（バイト数）
fn leading_digits(input: &str) -> usize {
    input.len()
        - input
            .trim_start_matches(|ch: char| ch.is_ascii_digit())
            .len()
}

/// ずらす前の行番号（`.` `$` `'a` `''` `'<` `'>` `10`）。1 始まり
fn base_address<'a>(input: &'a str, scene: &Scene<'_>) -> Option<(Line, &'a str)> {
    if let Some(rest) = input.strip_prefix('.') {
        return Some((Ok(scene.current + 1), rest));
    }
    if let Some(rest) = input.strip_prefix('$') {
        return Some((Ok(scene.last + 1), rest));
    }
    if let Some(rest) = input.strip_prefix('\'') {
        let name = rest.chars().next()?;
        let line = mark_line(name, scene)
            .map(|line| line + 1)
            .ok_or(Unresolved::MarkNotSet);
        return Some((line, &rest[name.len_utf8()..]));
    }
    let digits = leading_digits(input);
    let number: usize = input.get(..digits)?.parse().ok()?;
    Some((Ok(number), &input[digits..]))
}

/// 印 `'{name}` の行（0 始まり）。`a`〜`z` は付けた印、`'` は飛ぶ前の位置、`<` `>` は直前の選択の最初と最後の行
fn mark_line(name: char, scene: &Scene<'_>) -> Option<usize> {
    match name {
        '\'' => scene.marks.context().map(|mark| mark.line),
        '<' => scene.selected.as_ref().map(|lines| lines.start),
        '>' => scene
            .selected
            .as_ref()
            .map(|lines| lines.end.saturating_sub(1)),
        letter => scene.marks.letter(letter).map(|mark| mark.line),
    }
}
