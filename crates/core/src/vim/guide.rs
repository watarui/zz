//! キーガイド: 続きのキーを待っている間に、次に打てるキーと短い説明を並べる（[`guide`]）。待ちがなくても出す
//! 基本のキーの一覧（[`overview`]）も作る。
//!
//! 中身は、キーを読む関数と同じ割り当ての表（[`Keymap`]）と、テキストオブジェクトの表（[`OBJECTS`]）から作る。
//! 1 文字待ちのあとに打てる名前（レジスタ・印・マクロ）の行はここに書き、名前の型の `parse` と食い違わない
//! ことをテストが確かめる。レジスタ・印・マクロの中身は [`Vim::key_guide`]（`contents`）が添える。出すまでの間
//! （[`delay`]）を待つのは Shell。

use std::borrow::Cow;
use std::time::Duration;

use crate::key::VimKey;
use crate::pattern::Direction;

use super::command::{
    CharFind, CharFindStop, CommandKind, CommandLineKind, InsertAt, Motion, Operation, Operator,
    PageSize, Put, PutCursor, PutSide, Scope, Scroll, Target, VisualKind, Way, WordKind,
};
use super::keymap::{Bound, CharCommand, Keymap, Lead, Leader, OBJECTS, Place, describe, key_name};
use super::parse::{Context, Continuation, Pending};
#[cfg(doc)]
use super::state::Vim;

mod contents;

pub use contents::{CONTENT_ROWS, GuideContent, PREVIEW_WIDTH};

/// 続きのキーを待ち始めてからキーガイドを出すまでの間。すぐ次を打つ人には見えない
pub const KEY_GUIDE_DELAY: Duration = Duration::from_millis(600);

/// `<Leader>` のあとのキーガイドを出すまでの間（ほかの待ちより短い。`<Leader>` は覚えていないキーを探すために
/// 打つことが多い）
pub const LEADER_GUIDE_DELAY: Duration = Duration::from_millis(150);

/// 基本のキーの一覧のあとに添える、閉じ方
pub const CLOSING: &str = "Esc closes this list. Any other key closes it and works as usual";

/// キーガイドの 1 行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideEntry {
    /// 打つキー。同じ説明のキーは空白で区切って並べ（`( ) b`）、続きの文字は範囲で書く（`a-z`）
    pub keys: Cow<'static, str>,
    /// 説明（英語）
    pub description: &'static str,
}

/// 見出しつきの段（基本のキーの一覧の「移動」「編集」など）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideSection {
    /// 見出し（英語）
    pub title: &'static str,
    pub entries: Vec<GuideEntry>,
}

/// キーガイド（と、基本のキーの一覧）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyGuide {
    /// 中身つきの行（表より前に出す。レジスタ・印・マクロの待ちで、中身のあるものがあるときだけ）
    pub contents: Vec<GuideContent>,
    /// 中身があるのに [`Self::contents`] に出し切れなかった件数
    pub more: usize,
    pub entries: Vec<GuideEntry>,
    /// 見出しつきの段（基本のキーの一覧だけで、待ちのキーガイドでは空）
    pub sections: Vec<GuideSection>,
    /// 一覧のあとに添える一言（英語）
    pub note: Option<&'static str>,
}

impl KeyGuide {
    pub(crate) const fn listing(entries: Vec<GuideEntry>, note: Option<&'static str>) -> Self {
        Self {
            contents: Vec::new(),
            more: 0,
            entries,
            sections: Vec::new(),
            note,
        }
    }
}

/// キーガイドを出すまでの間。`lead` は、続きのキーを待っている前置き（Vim なら [`Pending::lead`]。表とプレビューは、
/// 自分の打ちかけの前置き）
#[must_use]
pub const fn delay(lead: Option<Lead>) -> Duration {
    match lead {
        Some(Lead::Leader) => LEADER_GUIDE_DELAY,
        _ => KEY_GUIDE_DELAY,
    }
}

/// 打ちかけ `pending` のあとに打てるキー。待っていなければ `None`（回数・レジスタだけを打ったとき、
/// 次の 1 文字なら何でもよい `r` `f` `t` のあと、オペレータのあとの `z` も）
#[must_use]
pub fn guide(context: &Context, pending: &Pending) -> Option<KeyGuide> {
    let keymap = context.keymap;
    let place = pending.place(context.mode);
    Some(match (pending.continuation(), pending.operator()) {
        (None, operator) => operator_guide(keymap, operator?.operator),
        (Some(Continuation::Lead(Lead::Leader)), _) => {
            KeyGuide::listing(leader_entries(&keymap.leader), None)
        }
        // オペレータのあとの `z`（`dz`）は、次のキーが何でも打ちかけごと捨てる
        (Some(Continuation::Lead(Lead::Scroll)), Some(_)) => return None,
        (Some(Continuation::Lead(lead)), _) => {
            KeyGuide::listing(after_lead(keymap, lead, place), None)
        }
        (Some(Continuation::Object(_)), _) => KeyGuide::listing(object_entries(), None),
        (Some(Continuation::Char(command)), _) => {
            KeyGuide::listing(arguments(command)?.to_vec(), None)
        }
    })
}

const fn entry(keys: &'static str, description: &'static str) -> GuideEntry {
    GuideEntry {
        keys: Cow::Borrowed(keys),
        description,
    }
}

/// 一覧の 1 行: 割り当て先（この順にキーを並べる。表表示の一覧は表の言葉で書く）と説明（英語）
pub(crate) struct Item<T: 'static = Bound> {
    targets: &'static [T],
    description: &'static str,
}

pub(crate) const fn item<T>(targets: &'static [T], description: &'static str) -> Item<T> {
    Item {
        targets,
        description,
    }
}

const fn motion(motion: Motion) -> Bound {
    Bound::Motion(motion)
}

const fn command(command: CommandKind) -> Bound {
    Bound::Command(command)
}

const fn find(stop: CharFindStop) -> Bound {
    Bound::Wait(CharCommand::Find(CharFind {
        direction: Direction::Forward,
        stop,
    }))
}

/// オペレータのあとの、代表的なモーション（ほかのモーションも受け付ける）
const OPERATOR_TARGETS: &[Item] = &[
    item(
        &[motion(Motion::WordForward(WordKind::Word))],
        "To the next word",
    ),
    item(
        &[motion(Motion::WordEnd(WordKind::Word))],
        "To the end of the word",
    ),
    item(
        &[motion(Motion::WordBackward(WordKind::Word))],
        "Back to the start of the word",
    ),
    item(&[motion(Motion::LineEnd)], "To the end of the line"),
    item(&[motion(Motion::LineStart)], "To the start of the line"),
    item(&[motion(Motion::Down)], "This line and the next"),
    item(&[motion(Motion::Up)], "This line and the previous"),
    item(&[motion(Motion::LastLine)], "To the last line"),
    item(
        &[motion(Motion::Paragraph(Direction::Forward))],
        "To the end of the paragraph",
    ),
    item(
        &[find(CharFindStop::On), find(CharFindStop::Before)],
        "To a character on the line",
    ),
    item(
        &[command(CommandKind::CommandLine(
            CommandLineKind::SearchForward,
            None,
        ))],
        "To a search match",
    ),
    item(&[Bound::Object(Scope::Inner)], "Inside a text object"),
    item(&[Bound::Object(Scope::Around)], "Around a text object"),
];

/// オペレータのあと: 同じオペレータを重ねるキー（行）と、代表的なモーション
fn operator_guide(keymap: &Keymap, operator: Operator) -> KeyGuide {
    let place = Place::AfterOperator(operator);
    let mut entries = vec![GuideEntry {
        keys: Cow::Owned(operator.line_key().to_string()),
        description: "The whole line",
    }];
    entries.extend(items(OPERATOR_TARGETS, |&target| {
        key_for(keymap, place, target)
    }));
    KeyGuide::listing(entries, Some("Any other motion or text object works too"))
}

/// 前置き（`g` `Z` `z` `]` `[`）のあと: 表の、キーガイドに出す行（表の順。説明は割り当て先から引く）。
/// オペレータのあとでは、オペレータの行は同じオペレータのものだけを「行に当てる」として出す（`gugu`）
fn after_lead(keymap: &Keymap, lead: Lead, place: Place) -> Vec<GuideEntry> {
    keymap
        .listed(lead, place)
        .filter_map(|binding| {
            let keys = binding.key.label()?;
            match (binding.bound, place) {
                (Bound::Operator(Operator::Comment), Place::AfterOperator(_)) => {
                    Some(entry(keys, "The commented lines around the cursor"))
                }
                (Bound::Operator(operator), Place::AfterOperator(pending)) => {
                    (operator == pending).then(|| entry(keys, "The whole line"))
                }
                _ => Some(entry(keys, describe(binding.bound))),
            }
        })
        .collect()
}

/// `<Leader>` のあと: 割り当てたコマンドの名前（設定の順。キーガイドに書けない文字のキーは出さない）
pub(crate) fn leader_entries(leader: &Leader) -> Vec<GuideEntry> {
    leader
        .commands
        .iter()
        .filter_map(|command| Some(entry(VimKey::Char(command.key).label()?, command.label)))
        .collect()
}

/// `i` `a` のあと: テキストオブジェクトの表の、続いた同じ説明の行を 1 行にまとめる（`( ) b`）
fn object_entries() -> Vec<GuideEntry> {
    let mut entries: Vec<GuideEntry> = Vec::new();
    for object in OBJECTS {
        match entries.last_mut() {
            Some(last) if last.description == object.description => {
                let keys = last.keys.to_mut();
                keys.push(' ');
                keys.push(object.key);
            }
            _ => entries.push(GuideEntry {
                keys: Cow::Owned(object.key.to_string()),
                description: object.description,
            }),
        }
    }
    entries
}

/// 1 文字待ちのあとに打てる名前。何でもよい待ち（`r` `f` `t`）は `None`
const fn arguments(command: CharCommand) -> Option<&'static [GuideEntry]> {
    match command {
        CharCommand::Register => Some(REGISTERS),
        CharCommand::SetMark => Some(SET_MARK),
        CharCommand::JumpMark(_) => Some(JUMP_MARK),
        CharCommand::Record => Some(RECORD),
        CharCommand::Play => Some(PLAY),
        CharCommand::Replace | CharCommand::Find(_) => None,
    }
}

const REGISTERS: &[GuideEntry] = &[
    entry("\"", "Unnamed register"),
    entry("a-z", "Named register"),
    entry("A-Z", "Append to a named register"),
    entry("0", "Last yank"),
    entry(
        "1-9 -",
        "Deleted text (1 is the newest, - was within a line)",
    ),
    entry("_", "Black hole (keeps nothing)"),
    entry("+ *", "OS clipboard"),
    entry(
        ". : % /",
        "Read-only: last insert, command line, file name, search",
    ),
];

const SET_MARK: &[GuideEntry] = &[
    entry("a-z", "Set a mark here"),
    entry("' `", "Set the position to jump back to"),
];

const JUMP_MARK: &[GuideEntry] = &[
    entry("a-z", "Jump to a mark"),
    entry("' `", "Jump back to where you were"),
    entry("< >", "Start / end of the last selection"),
    entry("^", "Where you last left Insert mode"),
];

const RECORD: &[GuideEntry] = &[
    entry("a-z", "Record a macro"),
    entry("A-Z", "Append to a macro"),
];

const PLAY: &[GuideEntry] = &[
    entry("a-z", "Play a macro"),
    entry("@", "Play the last macro again"),
    entry(":", "Repeat the last Ex command"),
];

/// 割り当て先 `target` に `place` で効くキー（表の順で初めのもの。Normal・Visual で `<Leader>` に取られた
/// キーは除く）
fn key_for(keymap: &Keymap, place: Place, target: Bound) -> Option<String> {
    let taken_by_leader = !matches!(place, Place::AfterOperator(_));
    keymap
        .bindings
        .iter()
        .filter(|binding| binding.bound == target && binding.places.contains(place))
        .find(|binding| {
            !(taken_by_leader && binding.lead.is_none() && keymap.leader.key == Some(binding.key))
        })
        .map(|binding| key_name(binding.lead, binding.key))
}

/// 一覧の行から、キーガイドの行を作る。行のキーは `key` が割り当て先ごとに引き（効くキーのない割り当て先は
/// 飛ばす。どれもなければ行ごと出さない）
fn items<T>(rows: &[Item<T>], key: impl Fn(&T) -> Option<String>) -> Vec<GuideEntry> {
    rows.iter()
        .filter_map(|item| {
            let keys: Vec<String> = item.targets.iter().filter_map(&key).collect();
            (!keys.is_empty()).then(|| GuideEntry {
                keys: Cow::Owned(keys.join(" ")),
                description: item.description,
            })
        })
        .collect()
}

/// 基本のキーの一覧の段: 見出し（英語）と行
pub(crate) struct Section<T: 'static = Bound> {
    pub(crate) title: &'static str,
    pub(crate) items: &'static [Item<T>],
}

pub const MOVE: &str = "Move";
pub const EDIT: &str = "Edit";
pub const SELECT_AND_SEARCH: &str = "Select and search";
pub const LEADER: &str = "<Leader> (app commands)";

const fn page(direction: Direction) -> Bound {
    command(CommandKind::Scroll(Scroll::Page {
        size: PageSize::Half,
        direction,
    }))
}

const fn put(side: PutSide) -> Bound {
    command(CommandKind::Put(Put {
        side,
        cursor: PutCursor::OnText,
    }))
}

/// 基本のキーの一覧（Normal で打つキー）
const OVERVIEW: &[Section] = &[
    Section {
        title: MOVE,
        items: &[
            item(
                &[
                    motion(Motion::Left),
                    motion(Motion::Down),
                    motion(Motion::Up),
                    motion(Motion::Right),
                ],
                "Left / down / up / right",
            ),
            item(
                &[
                    motion(Motion::WordForward(WordKind::Word)),
                    motion(Motion::WordBackward(WordKind::Word)),
                ],
                "Next word / back a word",
            ),
            item(
                &[motion(Motion::LineStart), motion(Motion::LineEnd)],
                "Start / end of the line",
            ),
            item(
                &[motion(Motion::FirstLine), motion(Motion::LastLine)],
                "First / last line",
            ),
            item(
                &[page(Direction::Forward), page(Direction::Backward)],
                "Half a screen down / up",
            ),
            item(
                &[find(CharFindStop::On), find(CharFindStop::Before)],
                "To a character on the line",
            ),
        ],
    },
    Section {
        title: EDIT,
        items: &[
            item(
                &[
                    command(CommandKind::Insert(InsertAt::Cursor)),
                    command(CommandKind::Insert(InsertAt::After)),
                ],
                "Insert before / after the cursor",
            ),
            item(
                &[
                    command(CommandKind::OpenLine(Direction::Forward)),
                    command(CommandKind::OpenLine(Direction::Backward)),
                ],
                "Open a line below / above and insert",
            ),
            item(
                &[
                    Bound::Operator(Operator::Delete),
                    Bound::Operator(Operator::Change),
                    Bound::Operator(Operator::Yank),
                ],
                "Delete / change / copy, then a motion",
            ),
            item(
                &[command(CommandKind::Operate(Operation {
                    operator: Operator::Delete,
                    target: Target::Motion(Motion::Right),
                    forced: None,
                }))],
                "Delete the character",
            ),
            item(
                &[put(PutSide::After), put(PutSide::Before)],
                "Paste after / before",
            ),
            item(
                &[command(CommandKind::Undo), command(CommandKind::Redo)],
                "Undo / redo",
            ),
            item(&[command(CommandKind::Repeat)], "Repeat the last change"),
        ],
    },
    Section {
        title: SELECT_AND_SEARCH,
        items: &[
            item(
                &[
                    command(CommandKind::Visual(VisualKind::Char)),
                    command(CommandKind::Visual(VisualKind::Line)),
                    command(CommandKind::Visual(VisualKind::Block)),
                ],
                "Select characters / lines / a block",
            ),
            item(
                &[
                    command(CommandKind::CommandLine(
                        CommandLineKind::SearchForward,
                        None,
                    )),
                    command(CommandKind::CommandLine(
                        CommandLineKind::SearchBackward,
                        None,
                    )),
                ],
                "Search forward / backward",
            ),
            item(
                &[
                    motion(Motion::SearchAgain(Way::Same)),
                    motion(Motion::SearchAgain(Way::Reversed)),
                ],
                "Next / previous match",
            ),
            item(
                &[command(CommandKind::CommandLine(CommandLineKind::Ex, None))],
                "Type an Ex command",
            ),
        ],
    },
];

/// 基本のキーの一覧: Normal で打つ今の割り当てのキーを、見出しつきの段に分けて並べる。最後に `<Leader>` の段を
/// 足す（`<Leader>` を使わないなら出さない）
#[must_use]
pub fn overview(keymap: &Keymap) -> KeyGuide {
    overview_of(
        OVERVIEW,
        |&target| key_for(keymap, Place::Normal, target),
        &keymap.leader,
    )
}

/// 段のデータ `sections` から、基本のキーの一覧を作る。行のキーは `key` が割り当て先ごとに引き、最後に
/// `<Leader>` の段を足す
pub(crate) fn overview_of<T>(
    sections: &[Section<T>],
    key: impl Fn(&T) -> Option<String>,
    leader: &Leader,
) -> KeyGuide {
    let mut sections: Vec<GuideSection> = sections
        .iter()
        .map(|section| GuideSection {
            title: section.title,
            entries: items(section.items, &key),
        })
        .chain(leader_section(leader))
        .collect();
    sections.retain(|section| !section.entries.is_empty());
    KeyGuide {
        sections,
        ..KeyGuide::listing(Vec::new(), Some(CLOSING))
    }
}

/// `<Leader>` の段: 設定の `<Leader>` のキーと、そのあとのキー（`Space f`）
fn leader_section(leader: &Leader) -> Option<GuideSection> {
    leader.key?;
    let entries = leader
        .commands
        .iter()
        .filter_map(|command| {
            Some(GuideEntry {
                keys: Cow::Owned(leader.keys(command)?),
                description: command.label,
            })
        })
        .collect();
    Some(GuideSection {
        title: LEADER,
        entries,
    })
}

#[cfg(test)]
mod tests;
