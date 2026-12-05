//! キーの案内: 続きのキーを待っている間に、次に打てるキーと短い説明を並べる。
//!
//! 待ちの種類（[`Waiting`]）は Vim の状態（モードと入力途中のキー）から決まり、並べる中身（[`KeyHints`]）は
//! 待ちの種類ごとの表（データ）で持つ。出すまでの間（[`KEY_HINT_DELAY`]）を待つのは Shell で、ここは
//! 「今は何を待っているか」「その待ちで何が打てるか」だけを答える（純粋）。
//!
//! 表のキーは、エンジンが実際に受け付けるものだけを書く。食い違いはテストが見つける（表の各キーを
//! その待ちで実際に打ち、受け付けることを確かめる。逆に、表にない ASCII の 1 文字を総当たりで打ち、
//! 受け付けないことも確かめる。オペレータのあとだけは、代表的なモーションに絞っているので逆向きは見ない）。

use std::time::Duration;

use crate::search::Direction;

use super::Vim;
use super::state::{CharCommand, Mode, Operator, Pending, Prefix};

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

/// 1 つの待ちで出す案内
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHints {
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
/// 打ったあとは、案内するものがないので待ちに数えない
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
    /// この待ちで打てる次のキー
    #[must_use]
    pub fn hints(self) -> KeyHints {
        let listed = |parts: &[&[KeyHint]]| KeyHints {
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
