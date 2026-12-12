//! キーガイド: 続きのキーを待っている間に、次に打てるキーと短い説明を並べる。
//!
//! 待ちの種類（[`Waiting`]）は Vim の状態（モードと入力途中のキー）から決まり、並べる中身（[`KeyGuide`]）は
//! 待ちの種類ごとの表（データ）で持つ。出すまでの間（[`KEY_GUIDE_DELAY`]）を待つのは Shell で、ここは
//! 「今は何を待っているか」「その待ちで何が打てるか」だけを答える（純粋）。
//!
//! 表のキーは、エンジンが実際に受け付けるものだけを書く。食い違いはテストが見つける（表の各キーを
//! その待ちで実際に打ち、受け付けることを確かめる。逆に、表にない ASCII の 1 文字を総当たりで打ち、
//! 受け付けないことも確かめる。オペレータのあとだけは、代表的なモーションに絞っているので逆向きは見ない）。
//!
//! レジスタ（`"`）・印（`'` とバッククォート）・マクロ（`@`）の待ちでは、表の前に、中身のあるものを中身つきで並べる
//! （[`Vim::key_guide`]。[`GuideContent`]）。覚えているものとテキストを読むだけで、中身は先頭の数十文字しか
//! 取り出さない（大きなレジスタやとても長い 1 行を写さない）。
//!
//! 待ちがなくても、F1 と `<Leader>?` で「基本のキー」の一覧を見出しつきの段（[`GuideSection`]）で出す
//! （[`Vim::key_guide_overview`]。並べるものは `overview` のデータで、キーは今の割り当てから引く）。

use std::borrow::Cow;
use std::time::Duration;

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

use crate::key::{Key, KeyInput, Modifier};
use crate::pattern::Direction;
use crate::text::{TextSource, floor_char_boundary, line_end};

use super::Vim;
use super::keymap::{self, Binding, Bound, Lead, Leader, Place, VimKey, place};

pub(crate) mod overview;
use super::state::{
    CharCommand, Continuation, Mark, MatchesKeyWait, Memory, Mode, Operator, Pending,
    READ_ONLY_REGISTERS, Register, ReplayStep,
};

/// 続きのキーを待ち始めてからキーガイドを出すまでの間。すぐ次を打つ人には見えない
pub const KEY_GUIDE_DELAY: Duration = Duration::from_millis(600);

/// `<Leader>` のあとのキーガイドを出すまでの間（ほかの待ちより短い。`<Leader>` は覚えていないキーを探すために打つことが多い）
pub const LEADER_GUIDE_DELAY: Duration = Duration::from_millis(150);

/// キーガイドの 1 行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideEntry {
    /// 打つキー。同じ説明のキーは空白で区切って並べ（`( ) b`）、続きの文字は範囲で書く（`a-z`）。
    /// 決まった表のものは書いたまま、割り当ての表から作るもの（同じ説明のキーをまとめる）は作った文字列
    pub keys: Cow<'static, str>,
    /// 説明（英語。Shell が今の言語に訳す）
    pub description: &'static str,
}

/// 中身つきの 1 行: 中身のあるレジスタ・置いてある印・記録したマクロ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideContent {
    /// 打つキー（レジスタ・印の名前）
    pub key: char,
    /// 中身の先頭（[`PREVIEW_WIDTH`] 桁まで。改行は `↵`、タブは `→`）。印は `行番号: その行の先頭`
    pub text: String,
}

/// 中身つきの行の上限。これより多ければ、最後の 1 行を残りの件数（[`KeyGuide::more`]）に使う。
/// いちばん長い表（レジスタの 8 行）と合わせても 20 行に収まる
pub const CONTENT_ROWS: usize = 12;

/// 中身の先頭として出す表示幅（半角を 1、全角を 2 と数える。切り詰めの `…` を含む）
pub const PREVIEW_WIDTH: usize = 30;

/// 印の行の先頭として読むバイト数（行頭の空白を除いても [`PREVIEW_WIDTH`] 桁に足りるだけ。
/// とても長い 1 行の全体は取り出さない）
const LINE_HEAD_BYTES: usize = 256;

/// 1 つの待ちで出すキーガイド（と、基本のキーの一覧）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyGuide {
    /// 中身つきの行（表より前に出す。レジスタ・印・マクロの待ちで、中身のあるものがあるときだけ）
    pub contents: Vec<GuideContent>,
    /// 中身があるのに [`Self::contents`] に出し切れなかった件数
    pub more: usize,
    pub entries: Vec<GuideEntry>,
    /// 見出しつきの段（[`Self::entries`] のあとに出す。基本のキーの一覧だけで、待ちのキーガイドでは空）
    pub sections: Vec<GuideSection>,
    /// 一覧のあとに添える一言（英語。一覧が代表的なものだけのときと、基本のキーの一覧の閉じ方）
    pub note: Option<&'static str>,
}

/// 見出しつきの段（基本のキーの一覧の「移動」「編集」など）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideSection {
    /// 見出し（英語。Shell が今の言語に訳す）
    pub title: &'static str,
    pub entries: Vec<GuideEntry>,
}

/// 続きのキーの待ち（キーガイドを出すもの）。次の 1 文字なら何でもよい待ち（`r` `f` `t`）と、回数・レジスタだけを
/// 打ったあと、オペレータのあとの `z`（`dz`。次のキーごと捨てる）は、キーガイドに出すものがないので待ちに数えない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// `g`
    G(Place),
    /// `Z`（`ZZ` `ZQ`）
    Close,
    /// `z`（`zt` `zz` `zb`。Normal では `zq` も）
    Scroll(Place),
    /// `zq`（どの一致にカーソルを置くかの検索のキー）
    PlaceAtMatches,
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
    /// `]`（次へ）`[`（前へ）。打った場所で受け付けるキーが違う（`]b` は Normal だけ）
    Bracket(Direction, Place),
    /// `<Leader>`（Normal・Visual）
    Leader(Place),
}

impl Vim {
    /// 続きのキーを待っているなら、その待ち（Normal / Visual モードだけ）
    #[must_use]
    pub fn waiting(&self) -> Option<Waiting> {
        waiting(&self.mode, &self.pending)
    }

    /// 今の待ちで出すキーガイド。レジスタ・印・マクロの待ちでは、中身のあるものを中身つきで表の前に並べる
    /// （なければ表だけ）。印の行は `text` から先頭だけを読む。OS のクリップボードは、覚えている中身だけ
    #[must_use]
    pub fn key_guide<T: TextSource + ?Sized>(&self, text: &T) -> Option<KeyGuide> {
        let waiting = self.waiting()?;
        let sources = sources(waiting, &self.memory, self.settings.file_name.as_deref());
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
            .map(|(key, source)| GuideContent {
                key,
                text: source.preview(text),
            })
            .collect();
        Some(KeyGuide {
            contents,
            more,
            ..waiting.guide(self.settings.bindings, &self.settings.leader)
        })
    }

    /// 基本のキーの一覧（F1・`<Leader>?`）。モードによらず、Normal で打つ今の割り当てのキー
    #[must_use]
    pub fn key_guide_overview(&self) -> KeyGuide {
        overview::text(self.settings.bindings, &self.settings.leader)
    }
}

/// 中身つきの行の出どころ（文字列にするのは、出す行だけ）
enum Source<'a> {
    Register(&'a Register),
    Mark(Mark),
    Macro(&'a [ReplayStep]),
    /// 直前の Ex コマンド（`@:`）
    Ex(&'a str),
    /// 読むだけのレジスタの中身（`".` `":` `"%` `"/`）
    Text(String),
}

/// 待ちで中身つきで出すもの（キーと出どころ）。出す順に並べる（レジスタは `:reg` と同じ順）。`file_name` は `"%`
fn sources<'a>(
    waiting: Waiting,
    memory: &'a Memory,
    file_name: Option<&str>,
) -> Vec<(char, Source<'a>)> {
    match waiting {
        Waiting::Register => {
            let registers = &memory.registers;
            let numbered = ('1'..='9').zip(&registers.numbered);
            let named = registers
                .named
                .iter()
                .map(|(name, register)| (*name, register));
            [('"', &registers.unnamed), ('0', &registers.yanked)]
                .into_iter()
                .chain(numbered)
                .filter_map(|(key, register)| Some((key, register.as_ref()?)))
                .chain(named)
                .chain(
                    registers
                        .small_delete
                        .as_ref()
                        .map(|register| ('-', register)),
                )
                .chain(registers.clipboard.as_ref().map(|register| ('+', register)))
                .filter(|(_, register)| !register.text.is_empty())
                .map(|(key, register)| (key, Source::Register(register)))
                .chain(READ_ONLY_REGISTERS.into_iter().filter_map(|key| {
                    let text = memory.read_only_register(key, file_name)?;
                    (!text.is_empty()).then_some((key, Source::Text(text)))
                }))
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
        | Waiting::Scroll(_)
        | Waiting::PlaceAtMatches
        | Waiting::Operator(_)
        | Waiting::TextObject
        | Waiting::SetMark
        | Waiting::Record
        | Waiting::Bracket(..)
        | Waiting::Leader(_) => Vec::new(),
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
            Self::Text(text) => preview(text),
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
fn typed_keys(steps: &[ReplayStep]) -> String {
    let mut keys = String::new();
    for step in steps {
        // 1 文字は 1 バイト以上なので、これだけあれば切り詰めたあとの幅に足りる
        if keys.len() > PREVIEW_WIDTH * 4 {
            break;
        }
        match step {
            ReplayStep::Key(input) => push_key(&mut keys, *input),
            ReplayStep::Typed(text) => keys.extend(text.chars().take(PREVIEW_WIDTH + 1)),
            ReplayStep::Submitted(text) => {
                keys.extend(text.chars().take(PREVIEW_WIDTH + 1));
                keys.push_str("<CR>");
            }
            ReplayStep::Cancelled => keys.push_str("<Esc>"),
        }
    }
    keys
}

/// キーを Vim の書き方で足す（`x` `<Esc>` `<C-r>` `<S-Left>`）
fn push_key(keys: &mut String, input: KeyInput) {
    let prefix = match input.modifier {
        Modifier::None => "",
        Modifier::Control => "C-",
        Modifier::Primary => "D-",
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
    let place = place(mode, pending)?;
    Some(match pending.continuation {
        Some(Continuation::Lead(Lead::G)) => Waiting::G(place),
        Some(Continuation::Lead(Lead::Z)) => Waiting::Close,
        // オペレータのあとの `z`（`dz`）は、次のキーが何でも打ちかけごと捨てるだけなので、キーガイドに出すものがない
        Some(Continuation::Lead(Lead::Scroll)) if operator.is_some() => return None,
        Some(Continuation::Lead(Lead::Scroll)) => Waiting::Scroll(place),
        Some(Continuation::Lead(Lead::Bracket(direction))) => Waiting::Bracket(direction, place),
        Some(Continuation::Lead(Lead::Leader)) => Waiting::Leader(place),
        Some(Continuation::TextObject(_)) => Waiting::TextObject,
        Some(Continuation::Char(command)) => match command {
            CharCommand::Register => Waiting::Register,
            CharCommand::SetMark => Waiting::SetMark,
            CharCommand::JumpMark(_) => Waiting::JumpMark,
            CharCommand::Record => Waiting::Record,
            CharCommand::Play => Waiting::Play,
            CharCommand::Replace | CharCommand::Find(_) => return None,
        },
        Some(Continuation::PlaceAtMatches(MatchesKeyWait::First)) => Waiting::PlaceAtMatches,
        // `zqg` のあとは `n`（`gN` も）だけなので、出さない
        Some(Continuation::PlaceAtMatches(MatchesKeyWait::AfterG)) => return None,
        None => Waiting::Operator(operator?),
    })
}

const fn entry(keys: &'static str, description: &'static str) -> GuideEntry {
    GuideEntry {
        keys: Cow::Borrowed(keys),
        description,
    }
}

/// オペレータのあとの、代表的なモーション（ほかのモーションも受け付ける）
const OPERATOR_TARGETS: &[GuideEntry] = &[
    entry("w", crate::text!("To the next word")),
    entry("e", crate::text!("To the end of the word")),
    entry("b", crate::text!("Back to the start of the word")),
    entry("$", crate::text!("To the end of the line")),
    entry("0", crate::text!("To the start of the line")),
    entry("j", crate::text!("This line and the next")),
    entry("k", crate::text!("This line and the previous")),
    entry("G", crate::text!("To the last line")),
    entry("}", crate::text!("To the end of the paragraph")),
    entry("f t", crate::text!("To a character on the line")),
    entry("/", crate::text!("To a search match")),
    entry("i", crate::text!("Inside a text object")),
    entry("a", crate::text!("Around a text object")),
];

pub const TEXT_OBJECTS: &[GuideEntry] = &[
    entry("w", crate::text!("Word")),
    entry("W", crate::text!("WORD (up to whitespace)")),
    entry("s", crate::text!("Sentence")),
    entry("p", crate::text!("Paragraph")),
    entry(
        "l",
        crate::text!("Line (il: without the blanks at the ends, al: all lines)"),
    ),
    entry("\" ' `", crate::text!("Quoted string")),
    entry("( ) b", crate::text!("Parentheses")),
    entry("[ ]", crate::text!("Square brackets")),
    entry("{ } B", crate::text!("Curly braces")),
    entry("< >", crate::text!("Angle brackets")),
    entry("t", crate::text!("Tag")),
];

pub const REGISTERS: &[GuideEntry] = &[
    entry("\"", crate::text!("Unnamed register")),
    entry("a-z", crate::text!("Named register")),
    entry("A-Z", crate::text!("Append to a named register")),
    entry("0", crate::text!("Last yank")),
    entry(
        "1-9 -",
        crate::text!("Deleted text (1 is the newest, - was within a line)"),
    ),
    entry("_", crate::text!("Black hole (keeps nothing)")),
    entry("+ *", crate::text!("OS clipboard")),
    entry(
        ". : % /",
        crate::text!("Read-only: last insert, command line, file name, search"),
    ),
];

pub const SET_MARK: &[GuideEntry] = &[
    entry("a-z", crate::text!("Set a mark here")),
    entry("' `", crate::text!("Set the position to jump back to")),
];

pub const JUMP_MARK: &[GuideEntry] = &[
    entry("a-z", crate::text!("Jump to a mark")),
    entry("' `", crate::text!("Jump back to where you were")),
    entry("< >", crate::text!("Start / end of the last selection")),
];

pub const RECORD: &[GuideEntry] = &[
    entry("a-z", crate::text!("Record a macro")),
    entry("A-Z", crate::text!("Append to a macro")),
];

/// `zq` のあと: 一致すべてにカーソルを置く検索のキー
pub const PLACE_AT_MATCHES: &[GuideEntry] = &[
    entry("n N", crate::text!("Every match of the last search")),
    entry(
        "* #",
        crate::text!("Every match of the word under the cursor"),
    ),
    entry("g", crate::text!("gn: every match of the last search")),
];

pub const PLAY: &[GuideEntry] = &[
    entry("a-z", crate::text!("Play a macro")),
    entry("@", crate::text!("Play the last macro again")),
    entry(":", crate::text!("Repeat the last Ex command")),
];

/// 同じオペレータを重ねるキー（`dd` `>>` `guu`。`g` のあとなら `gugu` の `u`）: 行に当てる
const fn line_key(operator: Operator) -> GuideEntry {
    let keys = match operator {
        Operator::Delete => "d",
        Operator::Yank => "y",
        // `cc` `gcc`
        Operator::Change | Operator::Comment => "c",
        Operator::Indent => ">",
        Operator::Outdent => "<",
        Operator::Lowercase => "u",
        Operator::Uppercase => "U",
        Operator::ToggleCase => "~",
        Operator::Rot13 => "?",
        Operator::Format => "q",
        Operator::FormatKeepCursor => "w",
    };
    entry(keys, crate::text!("The whole line"))
}

/// 前置き（`g` `Z` `z` `]` `[`）のあとのキーガイド。キーの割り当ての表（`bindings`）の、キーガイドに出す行から作る（表の順。
/// 説明は割り当て先から引く [`keymap::describe`]）。
/// オペレータのあとでは、オペレータの行は同じオペレータのものだけを「行に当てる」として出す
/// （`gugu` `gUgU` `g~g~` は `guu` と同じ）
fn after_lead(bindings: &[Binding], lead: Lead, place: Place) -> Vec<GuideEntry> {
    keymap::listed(bindings, Some(lead), place)
        .filter_map(|binding| {
            let keys = binding.chord.label()?;
            match (binding.bound, place) {
                // オペレータのあとの `gc` は、どのオペレータのあとでもコメントの行（`gcgc` も）
                (Bound::Operator(Operator::Comment), Place::AfterOperator(_)) => Some(entry(
                    keys,
                    crate::text!("The commented lines around the cursor"),
                )),
                (Bound::Operator(operator), Place::AfterOperator(pending)) => {
                    (operator == pending).then(|| line_key(operator))
                }
                _ => Some(entry(keys, keymap::describe(binding.bound))),
            }
        })
        .collect()
}

/// `<Leader>` のあとのキーガイド: 割り当てたコマンドの名前（`leader` の順。キーガイドに書けない文字のキーは出さない）
fn after_leader(leader: &Leader) -> Vec<GuideEntry> {
    leader
        .commands
        .iter()
        .filter_map(|command| Some(entry(VimKey::Char(command.key).label()?, command.label)))
        .collect()
}

impl Waiting {
    /// 待ち始めてからキーガイドを出すまでの間（`<Leader>` は [`LEADER_GUIDE_DELAY`]、ほかは [`KEY_GUIDE_DELAY`]）
    #[must_use]
    pub const fn delay(self) -> Duration {
        match self {
            Self::Leader(_) => LEADER_GUIDE_DELAY,
            _ => KEY_GUIDE_DELAY,
        }
    }

    /// この待ちで打てる次のキーの表（中身つきの行は [`Vim::key_guide`] が足す）。`g` `Z` `z` `]` `[` のあとは
    /// キーの割り当ての表（`bindings`）から、`<Leader>` のあとは `leader` から作る
    #[must_use]
    pub fn guide(self, bindings: &[Binding], leader: &Leader) -> KeyGuide {
        let listed = |parts: &[&[GuideEntry]]| KeyGuide::listing(parts.concat(), None);
        let after =
            |lead: Lead, place: Place| KeyGuide::listing(after_lead(bindings, lead, place), None);
        match self {
            Self::G(place) => after(Lead::G, place),
            // `Z` は Normal でだけ待つ
            Self::Close => after(Lead::Z, Place::Normal),
            Self::Scroll(place) => after(Lead::Scroll, place),
            Self::PlaceAtMatches => listed(&[PLACE_AT_MATCHES]),
            Self::Bracket(direction, place) => after(Lead::Bracket(direction), place),
            Self::Operator(operator) => KeyGuide::listing(
                match operator {
                    // `gww` は `gw` と `w`（次の語まで）。`gwgw` は `g` のあとのキーガイドに出る
                    Operator::FormatKeepCursor => OPERATOR_TARGETS.to_vec(),
                    _ => [&[line_key(operator)], OPERATOR_TARGETS].concat(),
                },
                Some(crate::text!("Any other motion or text object works too")),
            ),
            Self::TextObject => listed(&[TEXT_OBJECTS]),
            Self::Register => listed(&[REGISTERS]),
            Self::SetMark => listed(&[SET_MARK]),
            Self::JumpMark => listed(&[JUMP_MARK]),
            Self::Record => listed(&[RECORD]),
            Self::Play => listed(&[PLAY]),
            Self::Leader(_) => KeyGuide::listing(after_leader(leader), None),
        }
    }
}

impl KeyGuide {
    /// 中身つきの行と見出しつきの段のない、キーの表だけのキーガイド
    #[must_use]
    pub const fn listing(entries: Vec<GuideEntry>, note: Option<&'static str>) -> Self {
        Self {
            contents: Vec::new(),
            more: 0,
            entries,
            sections: Vec::new(),
            note,
        }
    }
}

// 対訳表のテストは、ファイルの中のテストより前だけを読む。上の表の文を読ませるため、最後に置く。
// キーの割り当ての表のテストが、受け付けるかの確かめ方を借りる
#[cfg(test)]
pub(in crate::vim) mod tests;
