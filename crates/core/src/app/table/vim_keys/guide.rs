//! 表のキーガイド（読むだけ。キーの処理は親の `vim_keys`）。
//!
//! - 前置き（`g` `]` `[` `<Leader>`）とオペレータ（`d` `y` `c`）のあとは、割り当ての表の行のキーを、打ったときと同じ
//!   入口（親の `read`）で打ちかけに続けて読み、表で受けるものを並べる。手書きの表は持たない（テキストの
//!   オペレータのあとは代表的なモーションの表）。前置きのあとの説明はテキストと同じ
//! - 基本のキーの一覧（F1・`<Leader>?`）は、テキストと同じ作り方で、割り当て先ごとの説明を表の言葉で書く

use std::borrow::Cow;

use super::{Read, Span, Table, TableMeaning, read};
use crate::key::{Key, KeyInput, Millis, VimKey};
use crate::pattern::Direction;
use crate::vim::command::{
    self, CommandKind, CommandLineKind, InsertAt, Motion, Operation, PageSize, Put, PutCursor,
    PutSide, Scroll, Target, VisualKind, Way, WordKind,
};
use crate::vim::guide::{self, GuideEntry, KeyGuide, Section, item};
use crate::vim::keymap::{Bound, Keymap, Lead, Place, describe, key_name};
use crate::vim::parse::{CommandMode, Continuation, Pending};

impl Table {
    /// 続きのキーを待っている前置き（キーガイドを出すまでの間が変わる: [`guide::delay`]）
    #[must_use]
    pub const fn lead(&self) -> Option<Lead> {
        self.pending.lead()
    }

    /// 続きのキーを待っているなら、そのキーガイド。続くどのキーも表で受けないとき（`z`・`gu`・オペレータのあとの
    /// `]` など）は出さない
    #[must_use]
    pub fn key_guide(&self) -> Option<KeyGuide> {
        let mode = self.command_mode()?;
        let keymap = &self.settings.vim_keys;
        let entries = match self.pending.continuation() {
            Some(Continuation::Lead(Lead::Leader)) => {
                return Some(KeyGuide::listing(
                    guide::leader_entries(&keymap.leader),
                    None,
                ));
            }
            Some(Continuation::Lead(lead)) => after_lead(keymap, mode, self.pending, lead),
            Some(Continuation::Char(_) | Continuation::Object(_)) => return None,
            None => {
                self.pending.operator()?;
                after_operator(keymap, mode, self.pending)
            }
        };
        (!entries.is_empty()).then(|| KeyGuide::listing(entries, None))
    }

    /// 基本のキーの一覧（F1・`<Leader>?`）。モードによらず、Normal で打つ今の割り当てのキー。
    /// セルを書いている途中は `None`
    #[must_use]
    pub fn key_guide_overview(&self) -> Option<KeyGuide> {
        self.command_mode()?;
        let keymap = &self.settings.vim_keys;
        let key = |&target: &Bound| normal_key(keymap, target);
        Some(guide::overview_of(TABLE, key, &keymap.leader))
    }
}

const fn motion(motion: Motion) -> Bound {
    Bound::Motion(motion)
}

const fn command(command: CommandKind) -> Bound {
    Bound::Command(command)
}

const fn half_page(direction: Direction) -> Bound {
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

/// 表の基本のキーの一覧（Normal で打つキー）。割り当て先はテキストの言葉、説明は表での意味
const TABLE: &[Section] = &[
    Section {
        title: guide::MOVE,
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
                "Next / previous cell",
            ),
            item(
                &[motion(Motion::LineStart), motion(Motion::LineEnd)],
                "First / last cell of the row",
            ),
            item(
                &[motion(Motion::FirstLine), motion(Motion::LastLine)],
                "First / last row",
            ),
            item(
                &[
                    half_page(Direction::Forward),
                    half_page(Direction::Backward),
                ],
                "Half a screen down / up",
            ),
        ],
    },
    Section {
        title: guide::EDIT,
        items: &[
            item(
                &[
                    command(CommandKind::Insert(InsertAt::Cursor)),
                    command(CommandKind::Insert(InsertAt::After)),
                ],
                "Edit the cell from its start / end",
            ),
            item(
                &[
                    command(CommandKind::OpenLine(Direction::Forward)),
                    command(CommandKind::OpenLine(Direction::Backward)),
                ],
                "Add a row below / above and edit it",
            ),
            item(
                &[
                    Bound::Operator(command::Operator::Delete),
                    Bound::Operator(command::Operator::Change),
                    Bound::Operator(command::Operator::Yank),
                ],
                "Delete / change / copy, then a motion",
            ),
            item(
                &[command(CommandKind::Operate(Operation {
                    operator: command::Operator::Delete,
                    target: Target::Motion(Motion::Right),
                    forced: None,
                }))],
                "Cut the cell (it is emptied)",
            ),
            item(
                &[put(PutSide::After), put(PutSide::Before)],
                "Paste after / before",
            ),
            item(
                &[command(CommandKind::Undo), command(CommandKind::Redo)],
                "Undo / redo",
            ),
        ],
    },
    Section {
        title: guide::SELECT_AND_SEARCH,
        items: &[
            item(
                &[
                    command(CommandKind::Visual(VisualKind::Char)),
                    command(CommandKind::Visual(VisualKind::Line)),
                ],
                "Select cells / rows",
            ),
            item(
                &[command(CommandKind::CommandLine(
                    CommandLineKind::SearchForward,
                    None,
                ))],
                "Open the Find Bar",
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

/// 割り当て先が `target` の、Normal のキー（割り当ての表の順で初めのもの。`<Leader>` に取られたキーは除く）
fn normal_key(keymap: &Keymap, target: Bound) -> Option<String> {
    keymap
        .bindings
        .iter()
        .filter(|binding| binding.bound == target && binding.places.contains(Place::Normal))
        .find(|binding| binding.lead.is_some() || keymap.leader.key != Some(binding.key))
        .map(|binding| key_name(binding.lead, binding.key))
}

/// 打ちかけに続けて割り当ての表の `key` を打ったときの読み方。キーガイドに書けないキー（Ctrl 付きなど）は `None`
fn read_listed(
    keymap: &Keymap,
    mode: CommandMode,
    pending: Pending,
    key: VimKey,
) -> Option<(&'static str, Read)> {
    let VimKey::Char(ch) = key else {
        return None;
    };
    let input = KeyInput::plain(Key::Char(ch), Millis(0));
    Some((key.label()?, read(keymap, mode, pending, input)))
}

/// 前置き `lead` まで打った `pending` のあとのキーガイド: 割り当ての表の、キーガイドに出す行のうち、表で受けるもの
/// （表の順）
fn after_lead(keymap: &Keymap, mode: CommandMode, pending: Pending, lead: Lead) -> Vec<GuideEntry> {
    keymap
        .listed(lead, pending.place(mode))
        .filter_map(
            |binding| match read_listed(keymap, mode, pending, binding.key)? {
                (label, Read::Run(..)) => Some(GuideEntry {
                    keys: Cow::Borrowed(label),
                    description: describe(binding.bound),
                }),
                _ => None,
            },
        )
        .collect()
}

/// オペレータまで打った `pending` のあとのキーガイド: 割り当ての表の前置きなしの文字のキーを、打ったときと同じく
/// 読み、範囲を決めるキーと、そのあとに受けるキーのある前置きを並べる（表の順。同じ説明のキーは 1 行にまとめる）。
/// 同じオペレータを重ねるキー（`dd` `cc`）は先頭に出す
fn after_operator(keymap: &Keymap, mode: CommandMode, pending: Pending) -> Vec<GuideEntry> {
    let place = pending.place(mode);
    let mut rows: Vec<(bool, &'static str, Vec<&'static str>)> = Vec::new();
    let first_keys = keymap
        .bindings
        .iter()
        .filter(|binding| binding.lead.is_none() && binding.places.contains(place));
    for binding in first_keys {
        let Some((label, read)) = read_listed(keymap, mode, pending, binding.key) else {
            continue;
        };
        let description = match (read, binding.bound) {
            (Read::Run(TableMeaning::Apply(_, span), _), _) => span_text(span),
            (Read::Wait(next), Bound::Lead(lead)) => {
                (!after_lead(keymap, mode, next, lead).is_empty()).then(|| describe(binding.bound))
            }
            _ => None,
        };
        let Some(description) = description else {
            continue;
        };
        let doubled = matches!(binding.bound, Bound::Operator(_));
        match rows.iter_mut().find(|(_, text, _)| *text == description) {
            Some((_, _, keys)) => keys.push(label),
            None => rows.push((doubled, description, vec![label])),
        }
    }
    rows.sort_by_key(|(doubled, _, _)| !doubled);
    rows.into_iter()
        .map(|(_, description, keys)| GuideEntry {
            keys: Cow::Owned(keys.join(" ")),
            description,
        })
        .collect()
}

/// オペレータを当てる範囲の説明（オペレータのあとで決まるものだけ。選んでいる範囲は Visual で当てるので `None`）
const fn span_text(span: Span) -> Option<&'static str> {
    Some(match span {
        Span::Rows => "The whole row",
        Span::Cell => "The cell",
        Span::Cells => "The cell (with a count, more to the right)",
        Span::RowEnd => "To the end of the row",
        Span::ToColumn => "To the column of the count (not the rightmost cell)",
        Span::Down => "This row and the next",
        Span::Up => "This row and the previous",
        Span::ToLastRow => "To the last row",
        Span::ToFirstRow => "To the first row",
        Span::Selection | Span::SelectedRows => return None,
    })
}
