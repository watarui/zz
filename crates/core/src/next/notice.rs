//! 知らせ: ステータスバーに出す文面。Vim の知らせは Neovim と同じ文面

use std::fmt;

use unicode_segmentation::UnicodeSegmentation;

use crate::user_text::UserText;

/// 知らせ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// `gc` で、言語に行のコメントがない
    NoLineComment,
    /// 3 行以上をヤンクした（Neovim の 'report'）
    LinesYanked(usize),
    /// 3 行以上を消した
    FewerLines(usize),
    MarkNotSet,
    NothingInRegister(char),
    InvalidRegister(char),
    /// `ga`（カーソルの見た目の 1 文字。空の行なら空）
    CharacterCode(UserText),
    /// `g8`（[`Notice::CharacterCode`] と同じ文字の UTF-8 のバイト）
    CharacterBytes(UserText),
    /// 検索で見つからない（パターン）
    PatternNotFound(UserText),
    /// 正規表現として読めない検索のパターン
    InvalidPattern(UserText),
    /// まだ探していないのに、直前の検索を使った（`n` `gn` と空の `/`）
    NoPreviousPattern,
    /// `*` `#` で、カーソルの行に単語がない（Visual の `*` `#` で、選んだ文字列が空）
    NoStringUnderCursor,
    /// E492（読めない Ex コマンド。打った文字列）
    NotAnEditorCommand(UserText),
    /// E16（範囲か行き先が最後の行を越える）
    InvalidRange,
    /// E481（範囲を受けないコマンドに範囲を付けた）
    NoRangeAllowed,
    /// E140（名前のない `:w` `:wq` `:x` に、テキストの一部の行の範囲を付けた）
    PartialWrite,
    /// E134（`:m` の行き先が移す行の中）
    MoveIntoItself,
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLineComment => {
                f.write_str("This language has no line comment, so gc does nothing")
            }
            // 1 のときは単数形（Vim と同じ文面）
            Self::LinesYanked(1) => f.write_str("1 line yanked"),
            Self::LinesYanked(count) => write!(f, "{count} lines yanked"),
            Self::FewerLines(1) => f.write_str("1 line less"),
            Self::FewerLines(count) => write!(f, "{count} fewer lines"),
            Self::MarkNotSet => f.write_str("E20: Mark not set"),
            Self::NothingInRegister(name) => write!(f, "E353: Nothing in register {name}"),
            Self::InvalidRegister(name) => write!(f, "E354: Invalid register name: '{name}'"),
            Self::PatternNotFound(pattern) => {
                write!(f, "E486: Pattern not found: {}", pattern.as_str())
            }
            Self::InvalidPattern(pattern) => {
                write!(f, "E383: Invalid search string: {}", pattern.as_str())
            }
            Self::NoPreviousPattern => f.write_str("E35: No previous regular expression"),
            Self::NoStringUnderCursor => f.write_str("E348: No string under cursor"),
            Self::CharacterCode(character) | Self::CharacterBytes(character)
                if character.is_empty() =>
            {
                f.write_str("NUL")
            }
            Self::CharacterCode(character) => character_code(f, character),
            Self::NotAnEditorCommand(input) => {
                write!(f, "E492: Not an editor command: {}", input.as_str())
            }
            Self::InvalidRange => f.write_str("E16: Invalid range"),
            Self::NoRangeAllowed => f.write_str("E481: No range allowed"),
            Self::PartialWrite => f.write_str("E140: Use ! to write partial buffer"),
            Self::MoveIntoItself => f.write_str("E134: Cannot move a range of lines into itself"),
            Self::CharacterBytes(character) => {
                let chars: Vec<String> = character
                    .chars()
                    .map(|ch| {
                        let mut bytes = [0; 4];
                        let hex: Vec<String> = ch
                            .encode_utf8(&mut bytes)
                            .bytes()
                            .map(|byte| format!("{byte:02x}"))
                            .collect();
                        hex.join(" ")
                    })
                    .collect();
                f.write_str(&chars.join(" + "))
            }
        }
    }
}

/// `ga` の文面（Neovim と同じ）。ASCII の文字は `<a>  97,  Hex 61,  Octal 141`、ほかは
/// `<€> 8364, Hex 20ac, Octal 20254`。続く文字は空白で区切って並べ、合成する文字は `< ́>` のように空白に重ねる。
/// zz はダイグラフを持たないので、Neovim がダイグラフのある文字で出す `Oct … Digr …` は出さない
fn character_code(f: &mut fmt::Formatter<'_>, character: &str) -> fmt::Result {
    for (index, ch) in character.chars().enumerate() {
        let code = u32::from(ch);
        if index == 0 && ch.is_ascii() {
            let shown = match ch {
                '\u{7f}' => "^?".to_string(),
                ch if ch.is_ascii_control() => {
                    format!("^{}", char::from_u32(code + 0x40).unwrap_or('?'))
                }
                ch => ch.to_string(),
            };
            write!(f, "<{shown}>  {code},  Hex {code:02x},  Octal {code:03o}")?;
            continue;
        }
        if index > 0 {
            f.write_str(" ")?;
        }
        // 前の文字に付くもの（結合文字・ZWJ・肌の色など）は、Neovim と同じく空白に重ねて見せる
        let composing = index > 0 && format!("a{ch}").graphemes(true).count() == 1;
        let space = if composing { " " } else { "" };
        if ch.is_control() {
            write!(f, "<{space}<{code:02x}>>")?;
        } else {
            write!(f, "<{space}{ch}>")?;
        }
        if code < 0x10000 {
            write!(f, " {code}, Hex {code:04x}, Octal {code:o}")?;
        } else {
            write!(f, " {code}, Hex {code:08x}, Octal {code:o}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_codes_read_like_neovim() {
        let code = Notice::CharacterCode("a".into()).to_string();
        assert_eq!(code, "<a>  97,  Hex 61,  Octal 141");
        let euro = Notice::CharacterCode("€".into()).to_string();
        assert_eq!(euro, "<€> 8364, Hex 20ac, Octal 20254");
        let bytes = Notice::CharacterBytes("é".into()).to_string();
        assert_eq!(bytes, "c3 a9");
    }
}
