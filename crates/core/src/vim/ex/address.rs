//! 行番号と行範囲（`%` `.` `$` `10` `3,8` `'<,'>` `'a` `+2`）を読む

use std::ops::Range;

/// 行番号の文脈
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    /// カーソルのある行
    pub current: usize,
    /// 最後の行（テキストが改行で終わるなら、その後ろの空の行は数えない）
    pub last: usize,
    /// Visual モードから `:` を押したときの選択行（範囲を省略したときと `'<,'>` に使う）
    pub visual: Option<Range<usize>>,
    /// `m` で付けた印と、その行（`:'a,'b` に使う）
    pub marks: Vec<(char, usize)>,
}

/// 行範囲（`%` `.` `$` `10` `3,8` `'<,'>` `2;+1`）を読み、残りの文字列と一緒に返す。
/// 範囲がなければ `None` の範囲。不正なら `None`。最後の行を越える範囲もそのまま返す。
///
/// `,` の前後の省いた行番号は今の行（`:,+1d` は `:.,.+1d`）。`;` は、後ろの行番号を前の行番号の行から数え、
/// 後ろを省いたら前の行番号の行（`:3;+1d` は 3〜4 行目、`:3;d` は 3 行目）。どれも Neovim と同じ
pub(super) fn parse_range<'a>(
    input: &'a str,
    lines: &Lines,
) -> Option<(Option<Range<usize>>, &'a str)> {
    if let Some(rest) = input.strip_prefix('%') {
        return Some((Some(0..lines.last + 1), rest));
    }
    let current = Some(lines.current + 1);
    let (first, rest) = match address(input, lines) {
        Some(found) => found,
        None if input.starts_with([',', ';']) => (current, input),
        None => return Some((None, input)),
    };
    let (last, rest) = if let Some(after) = rest.strip_prefix(',') {
        address(after, lines).unwrap_or((current, after))
    } else if let Some(after) = rest.strip_prefix(';') {
        let from_first = Lines {
            current: first?.saturating_sub(1),
            ..lines.clone()
        };
        address(after, &from_first).unwrap_or((first, after))
    } else {
        (first, rest)
    };
    // 0 行目（`:0` `:-` を先頭の行で）は先頭の行（Vim と同じ）
    let (first, last) = (first?.saturating_sub(1), last?.saturating_sub(1));
    let (lower, upper) = (first.min(last), first.max(last));
    Some((Some(lower..upper + 1), rest))
}

/// 1 つの行番号。Vim と同じ 1 始まりで、`0` は先頭の行の前（`:m0` の行き先。範囲なら先頭の行）。
/// `'<` `'>` で Visual の選択がなければ値は `None`。
/// 後ろに `+2` `-1` `+`（`+1` と同じ）を続けて、そこからずらせる。`+2` だけなら今の行から
/// （`:.,+1d`）。0 より前へずれたら値は `None`（読めない範囲にして、何もしない）
pub(super) fn address<'a>(input: &'a str, lines: &Lines) -> Option<(Option<usize>, &'a str)> {
    let (base, mut rest) = match base_address(input, lines) {
        Some(found) => found,
        None if input.starts_with(['+', '-']) => (Some(lines.current + 1), input),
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

/// ずらす前の行番号（`.` `$` `'<` `'>` `'a` `10`）。1 始まり
fn base_address<'a>(input: &'a str, lines: &Lines) -> Option<(Option<usize>, &'a str)> {
    if let Some(rest) = input.strip_prefix('.') {
        return Some((Some(lines.current + 1), rest));
    }
    if let Some(rest) = input.strip_prefix('$') {
        return Some((Some(lines.last + 1), rest));
    }
    if let Some(rest) = input.strip_prefix("'<") {
        return Some((lines.visual.as_ref().map(|range| range.start + 1), rest));
    }
    if let Some(rest) = input.strip_prefix("'>") {
        return Some((lines.visual.as_ref().map(|range| range.end), rest));
    }
    if let Some(rest) = input.strip_prefix('\'') {
        let mark = rest.chars().next()?;
        let line = lines
            .marks
            .iter()
            .find(|(name, _)| *name == mark)
            .map(|(_, line)| *line + 1);
        return Some((line, &rest[mark.len_utf8()..]));
    }
    let digits = leading_digits(input);
    let number: usize = input.get(..digits)?.parse().ok()?;
    Some((Some(number), &input[digits..]))
}
