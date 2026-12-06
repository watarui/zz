//! キーの案内: 続きのキーを待っている間に、次に打てるキーと短い説明を並べる。
//!
//! 待ちの種類（[`Waiting`]）は Vim の状態（モードと入力途中のキー）から決まり、並べる中身（[`KeyHints`]）は
//! 待ちの種類ごとの表（データ）で持つ。出すまでの間（[`KEY_HINT_DELAY`]）を待つのは Shell で、ここは
//! 「今は何を待っているか」「その待ちで何が打てるか」だけを答える（純粋）。
//!
//! 表のキーは、エンジンが実際に受け付けるものだけを書く。食い違いはテストが見つける（表の各キーを
//! その待ちで実際に打ち、受け付けることを確かめる。逆に、表にない ASCII の 1 文字を総当たりで打ち、
//! 受け付けないことも確かめる。オペレータのあとだけは、代表的なモーションに絞っているので逆向きは見ない）。
//!
//! レジスタ（`"`）・印（`'` とバッククォート）・マクロ（`@`）の待ちでは、表の前に、中身のあるものを中身つきで並べる
//! （[`Vim::key_hints`]。[`ContentHint`]）。覚えているものとテキストを読むだけで、中身は先頭の数十文字しか
//! 取り出さない（大きなレジスタやとても長い 1 行を写さない）。

use std::time::Duration;

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

use crate::key::{Key, KeyInput, Modifier};
use crate::search::Direction;
use crate::text::{TextSource, floor_char_boundary, line_end};

use super::Vim;
use super::state::{
    CharCommand, MacroStep, Mark, Memory, Mode, Operator, Pending, Prefix, Register,
};

/// 続きのキーを待ち始めてから案内を出すまでの間。すぐ次を打つ人には見えない
pub const KEY_HINT_DELAY: Duration = Duration::from_millis(600);

/// 案内の 1 行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyHint {
    /// 打つキー。同じ説明のキーは空白で区切って並べ（`( ) b`）、続きの文字は範囲で書く（`a-z`）
    pub keys: &'static str,
    /// 説明（英語。Shell が今の言語に訳す）
    pub description: &'static str,
}

/// 中身つきの 1 行: 中身のあるレジスタ・置いてある印・記録したマクロ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHint {
    /// 打つキー（レジスタ・印の名前）
    pub key: char,
    /// 中身の先頭（[`PREVIEW_WIDTH`] 桁まで。改行は `↵`、タブは `→`）。印は `行番号: その行の先頭`
    pub text: String,
}

/// 中身つきの行の上限。これより多ければ、最後の 1 行を残りの件数（[`KeyHints::more`]）に使う。
/// いちばん長い表（レジスタの 6 行）と合わせても 20 行に収まる
pub const CONTENT_ROWS: usize = 14;

/// 中身の先頭として出す表示幅（半角を 1、全角を 2 と数える。切り詰めの `…` を含む）
pub const PREVIEW_WIDTH: usize = 30;

/// 印の行の先頭として読むバイト数（行頭の空白を除いても [`PREVIEW_WIDTH`] 桁に足りるだけ。
/// とても長い 1 行の全体は取り出さない）
const LINE_HEAD_BYTES: usize = 256;

/// 1 つの待ちで出す案内
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHints {
    /// 中身つきの行（表より前に出す。レジスタ・印・マクロの待ちで、中身のあるものがあるときだけ）
    pub contents: Vec<ContentHint>,
    /// 中身があるのに [`Self::contents`] に出し切れなかった件数
    pub more: usize,
    pub entries: Vec<KeyHint>,
    /// 一覧のあとに添える一言（英語。一覧が代表的なものだけのとき）
    pub note: Option<&'static str>,
}

/// `g` をどこで打ったか（受け付けるキーが違う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Normal,
    Visual,
    /// オペレータのあと（`dg`）。モーションだけを受け付ける
    AfterOperator(Operator),
}

/// 続きのキーの待ち（案内を出すもの）。次の 1 文字なら何でもよい待ち（`r` `f` `t`）と、回数・レジスタだけを
/// 打ったあと、オペレータのあとの `z`（`dz`。次のキーごと捨てる）は、案内するものがないので待ちに数えない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// `g`
    G(Place),
    /// `Z`（`ZZ` `ZQ`）
    Close,
    /// `z`（`zt` `zz` `zb`）
    Scroll,
    /// オペレータ（`d` `c` `y` `>` `<` `gu` `gU` `g~`）のあと
    Operator(Operator),
    /// オペレータ・Visual モードのあとの `i` `a`
    TextObject,
    /// `"`
    Register,
    /// `m`
    SetMark,
    /// `'` とバッククォート
    JumpMark,
    /// `q`
    Record,
    /// `@`
    Play,
    /// `]`（次へ）`[`（前へ）
    Bracket(Direction),
}

impl Vim {
    /// 続きのキーを待っているなら、その待ち（Normal / Visual モードだけ）
    #[must_use]
    pub fn waiting(&self) -> Option<Waiting> {
        waiting(&self.mode, &self.pending)
    }

    /// 今の待ちで出す案内。レジスタ・印・マクロの待ちでは、中身のあるものを中身つきで表の前に並べる
    /// （なければ表だけ）。印の行は `text` から先頭だけを読む。OS のクリップボードは、覚えている中身だけ
    #[must_use]
    pub fn key_hints<T: TextSource + ?Sized>(&self, text: &T) -> Option<KeyHints> {
        let waiting = self.waiting()?;
        let sources = sources(waiting, &self.memory);
        // 多すぎるときは、最後の 1 行を残りの件数に使う
        let shown = if sources.len() > CONTENT_ROWS {
            CONTENT_ROWS - 1
        } else {
            sources.len()
        };
        let more = sources.len() - shown;
        let contents = sources
            .into_iter()
            .take(shown)
            .map(|(key, source)| ContentHint {
                key,
                text: source.preview(text),
            })
            .collect();
        Some(KeyHints {
            contents,
            more,
            ..waiting.hints()
        })
    }
}

/// 中身つきの行の出どころ（文字列にするのは、出す行だけ）
enum Source<'a> {
    Register(&'a Register),
    Mark(Mark),
    Macro(&'a [MacroStep]),
    /// 直前の Ex コマンド（`@:`）
    Ex(&'a str),
}

/// 待ちで中身つきで出すもの（キーと出どころ）。出す順に並べる
fn sources(waiting: Waiting, memory: &Memory) -> Vec<(char, Source<'_>)> {
    match waiting {
        Waiting::Register => {
            let registers = &memory.registers;
            let named = registers
                .named
                .iter()
                .map(|(name, register)| (*name, register));
            [('"', &registers.unnamed), ('0', &registers.yanked)]
                .into_iter()
                .filter_map(|(key, register)| Some((key, register.as_ref()?)))
                .chain(named)
                .chain(registers.clipboard.as_ref().map(|register| ('+', register)))
                .filter(|(_, register)| !register.text.is_empty())
                .map(|(key, register)| (key, Source::Register(register)))
                .collect()
        }
        Waiting::JumpMark => memory
            .marks
            .iter()
            .map(|(name, mark)| (*name, Source::Mark(*mark)))
            .collect(),
        Waiting::Play => {
            let macros = memory
                .macros
                .iter()
                .filter(|(_, steps)| !steps.is_empty())
                .map(|(name, steps)| (*name, Source::Macro(steps)));
            let ex = memory.last_ex.as_deref().map(|ex| (':', Source::Ex(ex)));
            macros.chain(ex).collect()
        }
        Waiting::G(_)
        | Waiting::Close
        | Waiting::Scroll
        | Waiting::Operator(_)
        | Waiting::TextObject
        | Waiting::SetMark
        | Waiting::Record
        | Waiting::Bracket(_) => Vec::new(),
    }
}

impl Source<'_> {
    fn preview<T: TextSource + ?Sized>(&self, text: &T) -> String {
        match self {
            Self::Register(register) => preview(&register.text),
            Self::Mark(mark) => {
                // 飛ぶときと同じく、なくなった行の印は最後の行
                let line = mark.line.min(text.line_count().saturating_sub(1));
                format!(
                    "{}: {}",
                    line + 1,
                    preview(line_head(text, line).trim_start())
                )
            }
            Self::Macro(steps) => preview(&typed_keys(steps)),
            Self::Ex(command) => preview(command),
        }
    }
}

/// 行の先頭（[`LINE_HEAD_BYTES`] バイトまで）。行の全体は取り出さない
fn line_head<T: TextSource + ?Sized>(text: &T, line: usize) -> String {
    let start = text.line_start(line);
    let end = line_end(text, line).max(start);
    let limit = start.saturating_add(LINE_HEAD_BYTES).min(end);
    text.slice(start..floor_char_boundary(text, limit).max(start))
}

/// マクロの歩を、打ったキーの並びとして書く（先頭の [`PREVIEW_WIDTH`] 桁に足りる分だけ）
fn typed_keys(steps: &[MacroStep]) -> String {
    let mut keys = String::new();
    for step in steps {
        // 1 文字は 1 バイト以上なので、これだけあれば切り詰めたあとの幅に足りる
        if keys.len() > PREVIEW_WIDTH * 4 {
            break;
        }
        match step {
            MacroStep::Key(input) => push_key(&mut keys, *input),
            MacroStep::Typed(text) => keys.extend(text.chars().take(PREVIEW_WIDTH + 1)),
            MacroStep::Submitted(text) => {
                keys.extend(text.chars().take(PREVIEW_WIDTH + 1));
                keys.push_str("<CR>");
            }
            MacroStep::Cancelled => keys.push_str("<Esc>"),
        }
    }
    keys
}

/// キーを Vim の書き方で足す（`x` `<Esc>` `<C-r>` `<S-Left>`）
fn push_key(keys: &mut String, input: KeyInput) {
    let prefix = match input.modifier {
        Modifier::None => "",
        Modifier::Control => "C-",
        Modifier::Platform => "D-",
        Modifier::Shift => "S-",
    };
    let name = match input.key {
        Key::Char(ch) if prefix.is_empty() => {
            keys.push(ch);
            return;
        }
        Key::Char(ch) => {
            keys.push('<');
            keys.push_str(prefix);
            keys.push(ch);
            keys.push('>');
            return;
        }
        Key::Escape => "Esc",
        Key::Enter => "CR",
        Key::Backspace => "BS",
        Key::Tab => "Tab",
        Key::Delete => "Del",
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::F2 => "F2",
    };
    keys.push('<');
    keys.push_str(prefix);
    keys.push_str(name);
    keys.push('>');
}

/// 中身の先頭を 1 行で見せる形にする: 改行は `↵`、タブは `→`、ほかの制御文字は `·` に置き換え、
/// 表示幅が [`PREVIEW_WIDTH`] を超えるなら末尾を `…` にして収める（書記素クラスタの途中では切らない）。
/// 読むのは先頭の要る分だけ（大きなレジスタの全体を数えない）
fn preview(text: &str) -> String {
    let mut shown = String::new();
    let mut used = 0;
    // `…`（幅 1）を足しても収まる所までの長さ
    let mut fits_with_ellipsis = 0;
    for grapheme in text.graphemes(true) {
        let grapheme = match grapheme {
            "\n" | "\r\n" => "↵",
            "\t" => "→",
            other if other.chars().all(char::is_control) => "·",
            other => other,
        };
        used += grapheme.width();
        if used > PREVIEW_WIDTH {
            shown.truncate(fits_with_ellipsis);
            shown.push('…');
            return shown;
        }
        shown.push_str(grapheme);
        if used < PREVIEW_WIDTH {
            fits_with_ellipsis = shown.len();
        }
    }
    shown
}

fn waiting(mode: &Mode, pending: &Pending) -> Option<Waiting> {
    let operator = pending.operator.map(|(operator, _)| operator);
    let place = match (mode, operator) {
        (Mode::Normal | Mode::Visual(_), Some(operator)) => Place::AfterOperator(operator),
        (Mode::Normal, None) => Place::Normal,
        (Mode::Visual(_), None) => Place::Visual,
        (Mode::Insert(_) | Mode::Replace(_) | Mode::CommandLine(_), _) => return None,
    };
    Some(match pending.prefix {
        Some(Prefix::G) => Waiting::G(place),
        Some(Prefix::Z) => Waiting::Close,
        // オペレータのあとの `z`（`dz`）は、次のキーが何でも打ちかけごと捨てるだけなので、案内するものがない
        Some(Prefix::Scroll) if operator.is_some() => return None,
        Some(Prefix::Scroll) => Waiting::Scroll,
        Some(Prefix::TextObject(_)) => Waiting::TextObject,
        Some(Prefix::Bracket(direction)) => Waiting::Bracket(direction),
        Some(Prefix::Char(command)) => match command {
            CharCommand::Register => Waiting::Register,
            CharCommand::SetMark => Waiting::SetMark,
            CharCommand::JumpMark(_) => Waiting::JumpMark,
            CharCommand::Record => Waiting::Record,
            CharCommand::Play => Waiting::Play,
            CharCommand::Replace | CharCommand::Find(_) => return None,
        },
        None => Waiting::Operator(operator?),
    })
}

const fn hint(keys: &'static str, description: &'static str) -> KeyHint {
    KeyHint { keys, description }
}

/// `g` のあとのモーション（どこで打っても受け付ける）
const G_MOTIONS: &[KeyHint] = &[
    hint("g", crate::text!("Go to the first line")),
    hint("e", crate::text!("Back to the end of the previous word")),
    hint("E", crate::text!("Back to the end of the previous WORD")),
    hint("_", crate::text!("Last non-blank character of the line")),
    hint("j", crate::text!("Down one display row")),
    hint("k", crate::text!("Up one display row")),
];

/// 大文字・小文字のオペレータ（Normal なら続けてモーション、Visual なら選択に当てる）
const G_CASE: &[KeyHint] = &[
    hint("u", crate::text!("Make lowercase")),
    hint("U", crate::text!("Make uppercase")),
    hint("~", crate::text!("Swap case")),
];

const G_JOIN: KeyHint = hint("J", crate::text!("Join lines without a space"));
const G_RESELECT: KeyHint = hint("v", crate::text!("Reselect the last selection"));

/// Normal モードの `g` だけが受け付けるもの
const G_NORMAL_ONLY: &[KeyHint] = &[
    hint("i", crate::text!("Insert where you last stopped typing")),
    hint("I", crate::text!("Insert at the very start of the line")),
    hint("t", crate::text!("Next tab")),
    hint("T", crate::text!("Previous tab")),
    hint("/", crate::text!("Open the find bar")),
];

const CLOSE: &[KeyHint] = &[
    hint("Z", crate::text!("Save and close tab")),
    hint("Q", crate::text!("Close tab without saving")),
];

const SCROLL: &[KeyHint] = &[
    hint("t", crate::text!("Scroll the cursor line to the top")),
    hint("z", crate::text!("Scroll the cursor line to the center")),
    hint("b", crate::text!("Scroll the cursor line to the bottom")),
];

/// オペレータのあとの、代表的なモーション（ほかのモーションも受け付ける）
const OPERATOR_TARGETS: &[KeyHint] = &[
    hint("w", crate::text!("To the next word")),
    hint("e", crate::text!("To the end of the word")),
    hint("b", crate::text!("Back to the start of the word")),
    hint("$", crate::text!("To the end of the line")),
    hint("0", crate::text!("To the start of the line")),
    hint("j", crate::text!("This line and the next")),
    hint("k", crate::text!("This line and the previous")),
    hint("G", crate::text!("To the last line")),
    hint("}", crate::text!("To the end of the paragraph")),
    hint("f t", crate::text!("To a character on the line")),
    hint("/", crate::text!("To a search match")),
    hint("i", crate::text!("Inside a text object")),
    hint("a", crate::text!("Around a text object")),
];

const TEXT_OBJECTS: &[KeyHint] = &[
    hint("w", crate::text!("Word")),
    hint("W", crate::text!("WORD (up to whitespace)")),
    hint("s", crate::text!("Sentence")),
    hint("p", crate::text!("Paragraph")),
    hint("\" ' `", crate::text!("Quoted string")),
    hint("( ) b", crate::text!("Parentheses")),
    hint("[ ]", crate::text!("Square brackets")),
    hint("{ } B", crate::text!("Curly braces")),
    hint("< >", crate::text!("Angle brackets")),
    hint("t", crate::text!("Tag")),
];

const REGISTERS: &[KeyHint] = &[
    hint("\"", crate::text!("Unnamed register")),
    hint("a-z", crate::text!("Named register")),
    hint("A-Z", crate::text!("Append to a named register")),
    hint("0", crate::text!("Last yank")),
    hint("_", crate::text!("Black hole (keeps nothing)")),
    hint("+ *", crate::text!("OS clipboard")),
];

const SET_MARK: &[KeyHint] = &[
    hint("a-z", crate::text!("Set a mark here")),
    hint("' `", crate::text!("Set the position to jump back to")),
];

const JUMP_MARK: &[KeyHint] = &[
    hint("a-z", crate::text!("Jump to a mark")),
    hint("' `", crate::text!("Jump back to where you were")),
];

const RECORD: &[KeyHint] = &[
    hint("a-z", crate::text!("Record a macro")),
    hint("A-Z", crate::text!("Append to a macro")),
];

const PLAY: &[KeyHint] = &[
    hint("a-z", crate::text!("Play a macro")),
    hint("@", crate::text!("Play the last macro again")),
    hint(":", crate::text!("Repeat the last Ex command")),
];

/// 同じオペレータを重ねるキー（`dd` `>>` `guu`）: 行に当てる
const fn line_key(operator: Operator) -> KeyHint {
    let keys = match operator {
        Operator::Delete => "d",
        Operator::Yank => "y",
        Operator::Change => "c",
        Operator::Indent => ">",
        Operator::Outdent => "<",
        Operator::Lowercase => "u",
        Operator::Uppercase => "U",
        Operator::ToggleCase => "~",
    };
    hint(keys, crate::text!("The whole line"))
}

impl Waiting {
    /// この待ちで打てる次のキーの表（中身つきの行は [`Vim::key_hints`] が足す）
    #[must_use]
    pub fn hints(self) -> KeyHints {
        let listed = |parts: &[&[KeyHint]]| KeyHints {
            contents: Vec::new(),
            more: 0,
            entries: parts.concat(),
            note: None,
        };
        match self {
            Self::G(Place::Normal) => {
                listed(&[G_MOTIONS, &[G_JOIN, G_RESELECT], G_NORMAL_ONLY, G_CASE])
            }
            Self::G(Place::Visual) => listed(&[G_MOTIONS, &[G_JOIN, G_RESELECT], G_CASE]),
            // `gugu` `gUgU` `g~g~` は `guu` と同じ（行に当てる）
            Self::G(Place::AfterOperator(operator)) => match operator.case_key() {
                Some(_) => listed(&[G_MOTIONS, &[line_key(operator)]]),
                None => listed(&[G_MOTIONS]),
            },
            Self::Close => listed(&[CLOSE]),
            Self::Scroll => listed(&[SCROLL]),
            Self::Operator(operator) => KeyHints {
                contents: Vec::new(),
                more: 0,
                entries: [&[line_key(operator)], OPERATOR_TARGETS].concat(),
                note: Some(crate::text!("Any other motion or text object works too")),
            },
            Self::TextObject => listed(&[TEXT_OBJECTS]),
            Self::Register => listed(&[REGISTERS]),
            Self::SetMark => listed(&[SET_MARK]),
            Self::JumpMark => listed(&[JUMP_MARK]),
            Self::Record => listed(&[RECORD]),
            Self::Play => listed(&[PLAY]),
            Self::Bracket(Direction::Forward) => {
                listed(&[&[hint("c", crate::text!("Next change"))]])
            }
            Self::Bracket(Direction::Backward) => {
                listed(&[&[hint("c", crate::text!("Previous change"))]])
            }
        }
    }
}

// 対訳表のテストは、ファイルの中のテストより前だけを読む。上の表の文を読ませるため、最後に置く
#[cfg(test)]
mod tests;
