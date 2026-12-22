//! `:s` を読む（パターン・置換文字列・フラグ）と当てる（[`substitute`]）。`:&` `:&&` と Normal の `&` は、直前の
//! 置換を繰り返す（[`repeat_substitution`]）。
//!
//! 置き換えた行ごとに、行の中身を置き換える編集を 1 つ作り、範囲の全部を 1 つの `Step`（元に戻す 1 段）にする

use std::ops::Range;

use super::super::mark::Mark;
use super::super::notice::Notice;
use super::super::search::Pattern;
use super::super::state::{
    CaseRule, Highlight, LastSearch, Occurrences, SearchReading, Substitution, Syntax, Vim,
};
use super::super::step::{Failed, Place, Remember, Step};
use super::super::text::{DisplayColumn, VimText};
use super::apply::{followed_jumps, for_each_line};
use super::{Flags, Within, is_space};
use crate::pattern::Direction;
use crate::pattern::{CaseChange, CaseSensitivity, EmptyMatches, Replacement, ReplacementPiece};
use crate::text::{Edit, RopeText};
use crate::user_text::UserText;

/// `:s/パターン/置換文字列/フラグ` の、範囲のほか
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubstituteArgs {
    /// 空なら直前の検索のパターン（`*` のあとの `:%s//new/g`）
    pub pattern: UserText,
    /// 置換文字列（Vim の書き方のまま。当てるときに [`replacement`] で読む）
    pub replacement: UserText,
    pub occurrences: Occurrences,
    /// 大文字小文字の区別（フラグの `i` `I`。なければ設定で決める）
    pub case: CaseRule,
}

impl SubstituteArgs {
    /// `body` は `s` のあとの `/pattern/replacement/flags`（前の空白は飛ばす。Vim と同じく `:s /a/b/` も読む）。
    /// 区切りの文字の前の `\` は、パターンからは外し、置換文字列には残す（置換文字列の `\x` は `x` なので、
    /// 区切りが `&` のときの `\&` も、そのままの文字になる。Neovim と同じ）
    pub(super) fn parse(body: &str) -> Option<Self> {
        let body = body.trim_start_matches(is_space);
        let delimiter = body.chars().next()?;
        if delimiter.is_alphanumeric() || delimiter == '\\' {
            return None;
        }
        let (pattern, rest) = pattern_and_rest(&body[delimiter.len_utf8()..], delimiter);
        let (replacement, flags) =
            rest.map_or(("", None), |rest| split_at_delimiter(rest, delimiter));
        let flags = flags.unwrap_or_default();
        if !flags.chars().all(|ch| "giI".contains(ch)) {
            return None;
        }
        let case = if flags.contains('I') {
            CaseRule::Fixed(CaseSensitivity::Sensitive)
        } else if flags.contains('i') {
            CaseRule::Fixed(CaseSensitivity::Insensitive)
        } else {
            CaseRule::Options
        };
        Some(Self {
            pattern: pattern.into(),
            replacement: replacement.into(),
            occurrences: if flags.contains('g') {
                Occurrences::All
            } else {
                Occurrences::First
            },
            case,
        })
    }
}

/// 区切りの文字 `delimiter` のあとの `text` から、パターン（`\` の付かない次の区切りの文字の前まで。区切りの
/// 文字の前の `\` は外す）と、その区切りのあと（区切りがなければ `None`）を読む（`:s` と `:g` で同じ）
pub(super) fn pattern_and_rest(text: &str, delimiter: char) -> (String, Option<&str>) {
    let (pattern, rest) = split_at_delimiter(text, delimiter);
    let mut unescaped = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            unescaped.push(ch);
            continue;
        }
        match chars.next() {
            Some(next) if next == delimiter => unescaped.push(next),
            Some(next) => {
                unescaped.push('\\');
                unescaped.push(next);
            }
            None => unescaped.push('\\'),
        }
    }
    (unescaped, rest)
}

/// `text` を、`\` の付かない最初の `delimiter` の前と、そのあと（なければ `None`）に分ける（`\` は次の 1 文字と
/// 組で読む）
fn split_at_delimiter(text: &str, delimiter: char) -> (&str, Option<&str>) {
    let mut escaping = false;
    for (index, ch) in text.char_indices() {
        if escaping {
            escaping = false;
        } else if ch == '\\' {
            escaping = true;
        } else if ch == delimiter {
            return (&text[..index], Some(&text[index + ch.len_utf8()..]));
        }
    }
    (text, None)
}

/// Vim の置換文字列（Neovim の `sub-replace-special`）を読む（total function）:
///
/// - `&` と `\0` は一致した全体、`\1`〜`\9` はグループ（数字は 1 桁だけ。`\12` は `\1` と `2`）
/// - `\u` `\l` `\U` `\L` `\e` `\E` は大文字・小文字の指定（[`CaseChange`]）
/// - `\n` `\r` は改行、`\t` はタブ。ほかの `\x` は `x`（`\&` は `&`、`\\` は `\`）。末尾の `\` はそのまま
/// - `~` はただの文字（Vim の「前の置換文字列」は持たない）
pub(in crate::next) fn replacement(replacement: &str) -> Replacement {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = replacement.chars();
    while let Some(ch) = chars.next() {
        let piece = match ch {
            '&' => ReplacementPiece::Group(0),
            '\\' => match chars.next() {
                Some(digit @ '0'..='9') => ReplacementPiece::Group(digit as usize - '0' as usize),
                Some('u') => ReplacementPiece::Case(CaseChange::UpperNext),
                Some('l') => ReplacementPiece::Case(CaseChange::LowerNext),
                Some('U') => ReplacementPiece::Case(CaseChange::Upper),
                Some('L') => ReplacementPiece::Case(CaseChange::Lower),
                Some('e' | 'E') => ReplacementPiece::Case(CaseChange::End),
                escaped => {
                    text.push(match escaped {
                        Some('n' | 'r') => '\n',
                        Some('t') => '\t',
                        Some(other) => other,
                        None => '\\',
                    });
                    continue;
                }
            },
            _ => {
                text.push(ch);
                continue;
            }
        };
        if !text.is_empty() {
            pieces.push(ReplacementPiece::Text(std::mem::take(&mut text)));
        }
        pieces.push(piece);
    }
    if !text.is_empty() {
        pieces.push(ReplacementPiece::Text(text));
    }
    Replacement::from_pieces(pieces)
}

/// `:s` `:g` のパターン `source`: 空なら直前の検索のパターン（なければ E35。大文字小文字のフラグ `case` があれば、
/// それで読み直す）。空でなければ Vim の読み方で読む（読めなければ E383）。同じパターンを前の置換か直前の検索で
/// 組み立ててあれば、それを使う（`:g` の中の `:s` は行ごとに読むので、正規表現を行ごとに組み立て直さない）。
///
/// 使ったパターンを直前の検索として覚え、強調も出す（そのあとの `n` で探せる。向きとオフセットは変えず、フラグの
/// `i` `I` は残さない。Vim と同じ）
pub(super) fn pattern(
    vim: &Vim,
    source: &str,
    case: CaseRule,
    step: &mut Step,
) -> Result<Pattern, Failed> {
    let memory = &vim.memory;
    let last = memory.last_search.as_ref();
    let built = if source.is_empty() {
        let Some(last) = last else {
            step.notify(Notice::NoPreviousPattern);
            return Err(Failed);
        };
        match case {
            CaseRule::Options => last.pattern.clone(),
            case => built(
                vim,
                last.pattern.source(),
                last.pattern.reading().syntax,
                case,
                step,
            )?,
        }
    } else {
        built(vim, source, Syntax::Regex, case, step)?
    };
    // フラグの `i` `I` は直前の検索に残さない（`n` は設定の `ignorecase` `smartcase` で探す。Neovim と同じ）
    let searched = match case {
        CaseRule::Options => built.clone(),
        CaseRule::IgnoreCase | CaseRule::Fixed(_) => self::built(
            vim,
            built.source(),
            built.reading().syntax,
            CaseRule::Options,
            step,
        )?,
    };
    let shown =
        last.is_some_and(|last| last.pattern == searched && last.highlight == Highlight::Shown);
    if !shown {
        step.remember.push(Remember::Search(LastSearch {
            pattern: searched,
            direction: last.map_or(Direction::Forward, |last| last.direction),
            offset: last.map_or_default(|last| last.offset),
            highlight: Highlight::Shown,
        }));
    }
    Ok(built)
}

/// `source` を `syntax` と `case` で読んだパターン。前の置換か直前の検索に同じものがあれば、それを使う
fn built(
    vim: &Vim,
    source: &str,
    syntax: Syntax,
    case: CaseRule,
    step: &mut Step,
) -> Result<Pattern, Failed> {
    let memory = &vim.memory;
    let reading = SearchReading { syntax, case };
    let sensitivity = memory.case.sensitivity(case, source);
    let same = |pattern: &Pattern| {
        pattern.source() == source
            && pattern.reading() == reading
            && pattern.built().case_sensitivity() == sensitivity
    };
    let known = memory
        .last_substitution
        .as_ref()
        .map(|last| &last.pattern)
        .into_iter()
        .chain(memory.last_search.as_ref().map(|last| &last.pattern))
        .find(|pattern| same(pattern));
    if let Some(known) = known {
        return Ok(known.clone());
    }
    Pattern::new(source, reading, memory.case).map_err(|notice| {
        step.notify(notice);
        Failed
    })
}

/// `:s` の置換（覚えるもの）。パターンが空なら直前の検索のパターン
pub(super) fn substitution(
    vim: &Vim,
    what: &SubstituteArgs,
    step: &mut Step,
) -> Result<Substitution, Failed> {
    let pattern = pattern(vim, what.pattern.as_str(), what.case, step)?;
    Ok(Substitution {
        pattern,
        replacement: what.replacement.clone(),
        occurrences: what.occurrences,
    })
}

/// 直前の置換 `last` のパターンを、`:g` `:v` のパターン `pattern` に替えたもの（置換文字列とフラグは `last` のまま。
/// フラグの `i` `I` で読んでいたら、`pattern` もそれで読み直す）。Neovim と同じく、`:g` のパターンは直前の置換の
/// パターンにもなる
pub(super) fn with_global_pattern(
    vim: &Vim,
    last: &Substitution,
    pattern: &Pattern,
    step: &mut Step,
) -> Result<Substitution, Failed> {
    let pattern = match last.pattern.reading().case {
        CaseRule::Options => pattern.clone(),
        case @ (CaseRule::IgnoreCase | CaseRule::Fixed(_)) => {
            built(vim, pattern.source(), pattern.reading().syntax, case, step)?
        }
    };
    Ok(Substitution {
        pattern,
        ..last.clone()
    })
}

/// `:&` `:&&` と Normal の `&`: 直前の置換を `lines` に繰り返す（なければ E33）。`flags` が
/// [`Flags::Dropped`] なら、フラグを引き継がない（1 行に 1 か所、大文字小文字は設定で読み直す）。`$` のあと
/// （行末に保つ列）なら、カーソルは置き換えた行の行末
pub(in crate::next) fn repeat_substitution(
    vim: &Vim,
    lines: &Range<usize>,
    flags: Flags,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let Some(last) = &vim.memory.last_substitution else {
        step.notify(Notice::NoPreviousSubstitute);
        step.result = Err(Failed);
        return;
    };
    let substitution = match flags {
        Flags::Kept => last.clone(),
        Flags::Dropped => {
            let pattern = &last.pattern;
            let pattern = match pattern.reading().case {
                CaseRule::Options => pattern.clone(),
                CaseRule::IgnoreCase | CaseRule::Fixed(_) => {
                    let Ok(pattern) = built(
                        vim,
                        pattern.source(),
                        pattern.reading().syntax,
                        CaseRule::Options,
                        step,
                    ) else {
                        step.result = Err(Failed);
                        return;
                    };
                    pattern
                }
            };
            Substitution {
                pattern,
                occurrences: Occurrences::First,
                ..last.clone()
            }
        }
    };
    substitute(vim, lines, &substitution, within, text, step);
    // `$` で行末に保っていた列なら、置き換えた行の行末へ動き、行末に保ち続ける（Neovim と同じ。Vi に合わせた癖で、
    // くり返すときだけ。`:g` の中では動かない）
    if let (Within::Typed, Some(DisplayColumn::End), Place::FirstNonBlank { line }) =
        (within, vim.column, step.place)
    {
        step.place = Place::Column {
            line,
            column: DisplayColumn::End,
        };
        step.column = Some(DisplayColumn::End);
    }
}

/// `lines` の各行を `what` で置換する（1 つの `Step`）。カーソルは最後に置き換えた行（置き換えで足した改行の分だけ
/// 下へ）の最初の空白でない文字。2 か所以上なら数を知らせる。置き換えたら、始める前の位置を飛ぶ前の位置として
/// 覚える（Neovim と同じ）。どの行も置き換えなければ E486 で失敗する。`:g` の中（[`Within::Global`]）では、
/// 見つからなくても失敗にせず、知らせも出さず、飛ぶ前の位置も覚えない
pub(super) fn substitute(
    vim: &Vim,
    lines: &Range<usize>,
    what: &Substitution,
    within: Within,
    text: &VimText<'_, RopeText>,
    step: &mut Step,
) {
    let replacement = replacement(what.replacement.as_str());
    let built = what.pattern.built();
    let mut edits: Vec<Edit> = Vec::new();
    let (mut count, mut last, mut added) = (0, 0, 0);
    for_each_line(text, lines.clone(), |line, start, content| {
        let Some((result, replaced)) =
            substitute_line(built, content, &replacement, what.occurrences)
        else {
            return;
        };
        added += result.matches('\n').count();
        count += replaced;
        last = line;
        edits.push(Edit::new(start..start + content.len(), result));
    });
    let Some(last_edit) = edits.last() else {
        if within == Within::Typed {
            step.notify(what.pattern.not_found());
            step.result = Err(Failed);
        }
        return;
    };
    let landed = last + added;
    if within == Within::Typed {
        // 当てたあとのカーソルの列（最後に置き換えた行の、最後の改行の後ろの最初の空白でない文字）
        let tail = last_edit.text.rsplit('\n').next().unwrap_or_default();
        let column = tail.len() - tail.trim_start_matches([' ', '\t']).len();
        let from = Mark::at(text, vim.cursor);
        let stays = |mark: Mark| {
            mark == Mark {
                line: landed,
                column,
            }
        };
        step.remember
            .extend(followed_jumps(from, &edits, text, stays));
        if count > 1 {
            step.notify(Notice::Substitutions {
                count,
                lines: edits.len(),
            });
        }
    }
    step.edit(text, edits, Place::FirstNonBlank { line: landed });
    step.column = None;
    step.substituted = true;
}

/// 1 行を置換した結果と、置き換えた数（置き換えなければ `None`）
fn substitute_line(
    pattern: &crate::pattern::Pattern,
    content: &str,
    replacement: &Replacement,
    occurrences: Occurrences,
) -> Option<(String, usize)> {
    match occurrences {
        Occurrences::All => {
            let result = pattern.replace_all(content, replacement, EmptyMatches::LikeVim);
            (result.count > 0).then_some((result.text, result.count))
        }
        Occurrences::First => pattern
            .regex()
            .and_then(|regex| regex.find(content))
            .and_then(|found| pattern.replace_at(content, found.range(), replacement))
            .map(|replaced| (replaced.text, 1)),
    }
}
