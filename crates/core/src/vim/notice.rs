//! 知らせ: ステータスバーに出す文面。Vim の知らせは Neovim と同じ文面

use std::fmt;

use unicode_segmentation::UnicodeSegmentation;

use super::text::indent::Shift;
use crate::i18n::Message;
use crate::user_text::UserText;

/// 知らせ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// `gc` で、言語に行のコメントがない
    NoLineComment,
    /// 3 行以上をヤンクした（Neovim の 'report'）
    LinesYanked(usize),
    /// 3 行以上を消した（全部の行を消したときは [`Notice::NoLinesInBuffer`]）
    FewerLines(usize),
    /// 全部の行を消した（消した行の数によらない。Neovim と同じ）
    NoLinesInBuffer,
    MarkNotSet,
    /// 印の行が、テキストの最後の行より後ろ（消えた行に寄せたジャンプリストの位置）
    MarkPastTheEnd,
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
    /// まだ探していないのに、直前の検索を使った（`n` `gn` と空の `/`・`:s//x/`）
    NoPreviousPattern,
    /// まだ置換していないのに、直前の置換を使った（`&` `:&` `:&&`）
    NoPreviousSubstitute,
    /// まだ Ex コマンドを確定していないのに、直前の Ex コマンドを使った（`@:`）
    NoPreviousCommandLine,
    /// 2 か所以上を置換した（`:s`。置換した数と行の数）
    Substitutions {
        count: usize,
        lines: usize,
    },
    /// `:g` で、どの行もパターンに一致しない（パターン。Neovim と同じく E486 にしない）
    NoLineMatched(UserText),
    /// `:v` で、どの行もパターンに一致した（パターン）
    EveryLineMatched(UserText),
    /// `:g` の中で受けないコマンド（テキストを変える Ex と `norm` のほか。打った文字列）
    NotInGlobal(UserText),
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
    /// 3 行以上を足した（`:t`）
    MoreLines(usize),
    /// 3 行以上を移した（`:m`）
    LinesMoved(usize),
    /// 3 行以上の字下げを `times` 回ずらした（`:>` `:<`）
    LinesShifted {
        lines: usize,
        direction: Shift,
        times: usize,
    },
    /// `:reg`（名前と中身。空なら `Registers: (empty)`）
    Registers(Vec<(char, UserText)>),
    /// `:marks`（印・行（1 始まり）・列（0 始まり）・その行の文字。空なら E283）
    Marks(Vec<(char, usize, usize, UserText)>),
}

impl Notice {
    /// エラーか（色を変えて出す）。Neovim が E 番号を付けるものと、受けなかった Ex コマンド
    #[must_use]
    pub const fn is_error(&self) -> bool {
        match self {
            Self::MarkNotSet
            | Self::MarkPastTheEnd
            | Self::NothingInRegister(_)
            | Self::InvalidRegister(_)
            | Self::PatternNotFound(_)
            | Self::InvalidPattern(_)
            | Self::NoPreviousPattern
            | Self::NoPreviousSubstitute
            | Self::NoPreviousCommandLine
            | Self::NotInGlobal(_)
            | Self::NoStringUnderCursor
            | Self::NotAnEditorCommand(_)
            | Self::InvalidRange
            | Self::NoRangeAllowed
            | Self::PartialWrite
            | Self::MoveIntoItself => true,
            Self::NoLineComment
            | Self::LinesYanked(_)
            | Self::FewerLines(_)
            | Self::NoLinesInBuffer
            | Self::CharacterCode(_)
            | Self::CharacterBytes(_)
            | Self::Substitutions { .. }
            | Self::NoLineMatched(_)
            | Self::EveryLineMatched(_)
            | Self::MoreLines(_)
            | Self::LinesMoved(_)
            | Self::LinesShifted { .. }
            | Self::Registers(_)
            | Self::Marks(_) => false,
        }
    }

    /// Vim にはない知らせの文（ログにはひな形で書く）。Vim の知らせと、利用者の文字の入る知らせは `None`（ログには、
    /// 伏せた `Debug` の形で書く）。画面には、どちらも [`fmt::Display`] の文面を出す
    #[must_use]
    pub fn message(&self) -> Option<Message> {
        match self {
            Self::NoLineComment => Some(Message::new(NO_LINE_COMMENT)),
            _ => None,
        }
    }
}

const NO_LINE_COMMENT: &str = "This language has no line comment, so gc does nothing";

impl fmt::Display for Notice {
    #[expect(
        clippy::too_many_lines,
        reason = "知らせの文面を、変種ごとに 1 つの match に並べて見渡せるようにする"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLineComment => f.write_str(NO_LINE_COMMENT),
            // 1 のときは単数形（Vim と同じ文面）
            Self::LinesYanked(1) => f.write_str("1 line yanked"),
            Self::LinesYanked(count) => write!(f, "{count} lines yanked"),
            Self::FewerLines(1) => f.write_str("1 line less"),
            Self::FewerLines(count) => write!(f, "{count} fewer lines"),
            Self::NoLinesInBuffer => f.write_str("--No lines in buffer--"),
            Self::MarkNotSet => f.write_str("E20: Mark not set"),
            Self::MarkPastTheEnd => f.write_str("E19: Mark has invalid line number"),
            Self::NothingInRegister(name) => write!(f, "E353: Nothing in register {name}"),
            Self::InvalidRegister(name) => write!(f, "E354: Invalid register name: '{name}'"),
            Self::PatternNotFound(pattern) => {
                write!(f, "E486: Pattern not found: {}", pattern.as_str())
            }
            Self::InvalidPattern(pattern) => {
                write!(f, "E383: Invalid search string: {}", pattern.as_str())
            }
            Self::NoPreviousPattern => f.write_str("E35: No previous regular expression"),
            Self::NoPreviousSubstitute => {
                f.write_str("E33: No previous substitute regular expression")
            }
            Self::NoPreviousCommandLine => f.write_str("E30: No previous command line"),
            Self::Substitutions { count, lines } => {
                let count = if *count == 1 {
                    "1 substitution".to_string()
                } else {
                    format!("{count} substitutions")
                };
                let lines = if *lines == 1 {
                    "1 line".to_string()
                } else {
                    format!("{lines} lines")
                };
                write!(f, "{count} on {lines}")
            }
            Self::NoLineMatched(pattern) => write!(f, "Pattern not found: {}", pattern.as_str()),
            Self::EveryLineMatched(pattern) => {
                write!(f, "Pattern found in every line: {}", pattern.as_str())
            }
            Self::NotInGlobal(input) => write!(f, "Not allowed in :g: {}", input.as_str()),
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
            Self::MoreLines(1) => f.write_str("1 more line"),
            Self::MoreLines(count) => write!(f, "{count} more lines"),
            Self::LinesMoved(1) => f.write_str("1 line moved"),
            Self::LinesMoved(count) => write!(f, "{count} lines moved"),
            Self::LinesShifted {
                lines,
                direction,
                times,
            } => {
                let lines = if *lines == 1 {
                    "1 line".to_string()
                } else {
                    format!("{lines} lines")
                };
                let operator = match direction {
                    Shift::Indent => '>',
                    Shift::Outdent => '<',
                };
                let times = if *times == 1 {
                    "1 time".to_string()
                } else {
                    format!("{times} times")
                };
                write!(f, "{lines} {operator}ed {times}")
            }
            Self::Registers(registers) if registers.is_empty() => f.write_str("Registers: (empty)"),
            Self::Registers(registers) => {
                let shown: Vec<String> = registers
                    .iter()
                    .map(|(name, text)| format!("\"{name}  {}", preview(text)))
                    .collect();
                f.write_str(&shown.join("   "))
            }
            Self::Marks(marks) if marks.is_empty() => f.write_str("E283: No marks set"),
            Self::Marks(marks) => {
                let shown: Vec<String> = marks
                    .iter()
                    .map(|(mark, line, column, text)| {
                        format!("{mark} {line}:{column} {}", preview(text))
                    })
                    .collect();
                f.write_str(&shown.join("   "))
            }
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

/// ステータスバーの 1 行に収まるよう、改行を `^J`、タブを `^I` にして、60 文字より長ければ縮める
fn preview(text: &str) -> String {
    const LIMIT: usize = 60;
    let flat = text.replace('\n', "^J").replace('\t', "^I");
    if flat.chars().count() > LIMIT {
        let mut short: String = flat.chars().take(LIMIT).collect();
        short.push('…');
        short
    } else {
        flat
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

    /// 言語に行のコメントがない知らせだけ、文をひな形でログに書ける。どちらもエラーではない
    #[test]
    fn only_the_notice_vim_does_not_have_carries_a_message() {
        assert!(Notice::NoLineComment.message().is_some());
        assert!(!Notice::NoLineComment.is_error());
        assert!(Notice::LinesYanked(3).message().is_none());
    }

    #[test]
    fn a_notice_with_an_e_number_is_an_error() {
        assert!(Notice::MarkPastTheEnd.is_error());
        assert!(Notice::MoveIntoItself.is_error());
        assert!(!Notice::NoLinesInBuffer.is_error());
        assert!(!Notice::MoreLines(3).is_error());
    }

    /// レジスタと印の中身は、改行やタブを記号にして 1 行に収め、長ければ縮める
    #[test]
    fn registers_and_marks_are_shown_on_one_line() {
        let one = |text: &str| Notice::Registers(vec![('"', text.into())]).to_string();
        assert_eq!(one("a\tb\nc"), "\"\"  a^Ib^Jc");
        let long = "x".repeat(61);
        assert_eq!(one(&long), format!("\"\"  {}…", "x".repeat(60)));
        let exactly = "y".repeat(60);
        assert_eq!(one(&exactly), format!("\"\"  {exactly}"));
        assert_eq!(
            Notice::Registers(vec![('"', "a".into()), ('a', "c\n".into())]).to_string(),
            "\"\"  a   \"a  c^J"
        );
        assert_eq!(
            Notice::Registers(Vec::new()).to_string(),
            "Registers: (empty)"
        );
        assert_eq!(
            Notice::Marks(vec![
                ('a', 3, 0, "line\n".into()),
                ('b', 1, 2, "top".into())
            ])
            .to_string(),
            "a 3:0 line^J   b 1:2 top"
        );
        assert_eq!(Notice::Marks(Vec::new()).to_string(), "E283: No marks set");
    }

    /// 字下げをずらした知らせは、行と回数が 1 なら単数形（Neovim と同じ）
    #[test]
    fn shifted_lines_read_like_neovim() {
        let shifted = |lines, direction, times| {
            Notice::LinesShifted {
                lines,
                direction,
                times,
            }
            .to_string()
        };
        assert_eq!(shifted(3, Shift::Indent, 1), "3 lines >ed 1 time");
        assert_eq!(shifted(4, Shift::Outdent, 2), "4 lines <ed 2 times");
        assert_eq!(shifted(1, Shift::Indent, 3), "1 line >ed 3 times");
    }
}
