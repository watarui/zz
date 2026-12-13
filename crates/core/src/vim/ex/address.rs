//! 行番号と行範囲（`%` `.` `$` `10` `3,8` `'<,'>` `'a` `+2`）を読む

use std::ops::Range;

use super::ParseError;

/// 行番号の文脈
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    /// カーソルのある行
    pub current: usize,
    /// 最後の行（テキストが改行で終わるなら、その後ろの空の行は数えない）
    pub last: usize,
    /// Visual モードから `:` を押したときの選択行（範囲を省略したときに使う）
    pub visual: Option<Range<usize>>,
    /// マーク（`m` で付けた `a`〜`z` など。直前の Visual モードの選択の始まりと終わりの `<` `>` も）と、その行
    /// （`:'a,'b` `:'<,'>` に使う）
    pub marks: Vec<(char, usize)>,
}

/// 1 つの行番号を読んだ値: 1 始まりの行番号か、決まらなかったわけ
pub(super) type Line = Result<usize, Unresolved>;

/// 行番号が決まらなかったわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unresolved {
    /// マークがまだ付いていない（Vim の E20）
    MarkNotSet,
    /// 行番号にならない（先頭の行より前へずれた・数えられないほど大きい）
    NotALine,
}

/// 範囲に使う行番号。マークがなければ [`ParseError::MarkNotSet`]（Vim の E20）、行番号にならなければ読めないコマンド
fn resolved(line: Line) -> Result<usize, ParseError> {
    line.map_err(|unresolved| match unresolved {
        Unresolved::MarkNotSet => ParseError::MarkNotSet,
        Unresolved::NotALine => ParseError::Unknown,
    })
}

/// 行範囲（`%` `.` `$` `10` `3,8` `'<,'>` `2;+1`）を読み、残りの文字列と一緒に返す。
/// 範囲がなければ `None` の範囲。付いていないマークを使っていれば [`ParseError::MarkNotSet`]、ほかの不正は
/// [`ParseError::Unknown`]。最後の行を越える範囲もそのまま返す。
///
/// `,` の前後の省いた行番号は今の行（`:,+1d` は `:.,.+1d`）。`;` は、後ろの行番号を前の行番号の行から数え、
/// 後ろを省いたら前の行番号の行（`:3;+1d` は 3〜4 行目、`:3;d` は 3 行目）。どれも Neovim と同じ
pub(super) fn parse_range<'a>(
    input: &'a str,
    lines: &Lines,
) -> Result<(Option<Range<usize>>, &'a str), ParseError> {
    if let Some(rest) = input.strip_prefix('%') {
        return Ok((Some(0..lines.last + 1), rest));
    }
    let current = Ok(lines.current + 1);
    let (first, rest) = match address(input, lines) {
        Some(found) => found,
        None if input.starts_with([',', ';']) => (current, input),
        None => return Ok((None, input)),
    };
    let (last, rest) = if let Some(after) = rest.strip_prefix(',') {
        address(after, lines).unwrap_or((current, after))
    } else if let Some(after) = rest.strip_prefix(';') {
        let from_first = Lines {
            current: resolved(first)?.saturating_sub(1),
            ..lines.clone()
        };
        address(after, &from_first).unwrap_or((first, after))
    } else {
        (first, rest)
    };
    // 0 行目（`:0` `:-` を先頭の行で）は先頭の行（Vim と同じ）
    let (first, last) = (
        resolved(first)?.saturating_sub(1),
        resolved(last)?.saturating_sub(1),
    );
    let (lower, upper) = (first.min(last), first.max(last));
    Ok((Some(lower..upper + 1), rest))
}

/// 1 つの行番号。Vim と同じ 1 始まりで、`0` は先頭の行の前（`:m0` の行き先。範囲なら先頭の行）。
/// マーク（`'a` `'<` `'>`）が付いていなければ値は [`Unresolved::MarkNotSet`]。
/// 後ろに `+2` `-1` `+`（`+1` と同じ）を続けて、そこからずらせる。`+2` だけなら今の行から
/// （`:.,+1d`）。0 より前へずれたら値は [`Unresolved::NotALine`]（読めない範囲にして、何もしない）
pub(super) fn address<'a>(input: &'a str, lines: &Lines) -> Option<(Line, &'a str)> {
    let (base, mut rest) = match base_address(input, lines) {
        Some(found) => found,
        None if input.starts_with(['+', '-']) => (Ok(lines.current + 1), input),
        None => return None,
    };
    let mut line = base;
    while let Some(sign) = rest.chars().next().filter(|ch| matches!(ch, '+' | '-')) {
        let after = &rest[1..];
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

/// ずらす前の行番号（`.` `$` `'a` `'<` `'>` `10`）。1 始まり
fn base_address<'a>(input: &'a str, lines: &Lines) -> Option<(Line, &'a str)> {
    if let Some(rest) = input.strip_prefix('.') {
        return Some((Ok(lines.current + 1), rest));
    }
    if let Some(rest) = input.strip_prefix('$') {
        return Some((Ok(lines.last + 1), rest));
    }
    if let Some(rest) = input.strip_prefix('\'') {
        let mark = rest.chars().next()?;
        let line = lines
            .marks
            .iter()
            .find(|(name, _)| *name == mark)
            .map(|(_, line)| *line + 1)
            .ok_or(Unresolved::MarkNotSet);
        return Some((line, &rest[mark.len_utf8()..]));
    }
    let digits = leading_digits(input);
    let number: usize = input.get(..digits)?.parse().ok()?;
    Some((Ok(number), &input[digits..]))
}
