//! `:s` を読む（パターン・置換文字列・フラグ）

use std::ops::Range;

use crate::pattern::{CaseChange, Replacement, ReplacementPiece};
use crate::user_text::UserText;

use super::is_space;

/// `:[range]s/pattern/replacement/[flags]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Substitute {
    pub lines: Range<usize>,
    /// 空なら直前の検索のパターン（`*` のあとの `:%s//new/g`）
    pub pattern: UserText,
    /// 置換文字列（Vim の書き方のまま）。`~`（前の置換文字列）は実行するときの前の置換文字列で決まるので、
    /// 実行するたびに [`expand_previous_replacement`] で広げてから [`replacement_from_vim`] で読む
    /// （`:&` で繰り返すと、そのときの前の置換文字列で広げ直す。Neovim と同じ）
    pub replacement: UserText,
    pub occurrences: Occurrences,
    /// `None` なら smartcase（パターンに大文字があれば区別する）
    pub case: Option<crate::pattern::CaseSensitivity>,
}

/// 1 行の中で置き換える数
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occurrences {
    First,
    /// `g`
    All,
}

impl Substitute {
    /// `body` は `s` のあとの `/pattern/replacement/flags`（前の空白は飛ばす。Vim と同じく `:s /a/b/` も読む）。
    /// 区切りの文字の前の `\` は、パターンからは外し、置換文字列には残す（置換文字列の `\x` は `x` なので、
    /// 区切りが `&` `~` のときの `\&` `\~` も、そのままの文字になる。Neovim と同じ）
    pub fn parse(body: &str, lines: Range<usize>) -> Option<Self> {
        let body = body.trim_start_matches(is_space);
        let delimiter = body.chars().next()?;
        if delimiter.is_alphanumeric() || delimiter == '\\' {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut escaping = false;
        for ch in body[delimiter.len_utf8()..].chars() {
            if escaping {
                if ch != delimiter || parts.len() == 1 {
                    current.push('\\');
                }
                current.push(ch);
                escaping = false;
            } else if ch == '\\' {
                escaping = true;
            } else if ch == delimiter && parts.len() < 2 {
                parts.push(std::mem::take(&mut current));
            } else {
                current.push(ch);
            }
        }
        if escaping {
            current.push('\\');
        }
        parts.push(current);
        let mut parts = parts.into_iter();
        let pattern = parts.next()?;
        let replacement = parts.next().unwrap_or_default();
        let flags = parts.next().unwrap_or_default();
        if !flags.chars().all(|ch| "giI".contains(ch)) {
            return None;
        }
        let case = if flags.contains('I') {
            Some(crate::pattern::CaseSensitivity::Sensitive)
        } else if flags.contains('i') {
            Some(crate::pattern::CaseSensitivity::Insensitive)
        } else {
            None
        };
        Some(Self {
            lines,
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

/// Vim の置換文字列（Neovim の `sub-replace-special`）を読む（total function）:
///
/// - `&` と `\0` は一致した全体、`\1`〜`\9` はグループ（数字は 1 桁だけ。`\12` は `\1` と `2`）
/// - `\u` `\l` `\U` `\L` `\e` `\E` は大文字・小文字の指定（[`CaseChange`]）
/// - `\n` `\r` は改行、`\t` はタブ。ほかの `\x` は `x`（`\&` は `&`、`\\` は `\`）。末尾の `\` はそのまま
pub fn replacement_from_vim(replacement: &str) -> Replacement {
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

/// 置換文字列の `~` を前の置換文字列 `previous` に置き換える（Neovim の `regtilde`。total function）。
/// `\` と次の 1 文字は飛ばす（`\~` は [`replacement_from_vim`] で `~` そのものになる）。
///
/// 置き換えるのは文字列のままで、読むのはそのあと（前の置換文字列の `&` は新しい一致になり、末尾の `\` は
/// 後ろの文字とつながる。Neovim と同じ）。置き換えたあとの文字列が、次の「前の置換文字列」になる
pub fn expand_previous_replacement(replacement: &str, previous: &str) -> String {
    let mut expanded = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '~' => expanded.push_str(previous),
            '\\' => {
                expanded.push(ch);
                expanded.extend(chars.next());
            }
            _ => expanded.push(ch),
        }
    }
    expanded
}
