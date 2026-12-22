//! 表のキーガイド（読むだけ。キーの処理は親の `vim_keys`）。
//!
//! - 前置き（`g` `]` `[` `<Leader>`）のあとは、割り当ての表の行のうち、表で受け付ける（読み替えられる）ものを
//!   テキストと同じ説明で並べる
//! - オペレータ（`d` `y` `c`）のあとは、割り当ての表の行をキーを打ったときと同じ入口（親の `meaning`）で読み替えて
//!   作る。手書きの表は持たない（テキストのオペレータのあとは代表的なモーションの表）
//! - 基本のキーの一覧（F1・`<Leader>?`）は、テキストと同じ作り方で、並べる割り当て先を表の言葉で書く。キーは、
//!   割り当ての表の行をキーを打ったときと同じ入口（親の `meaning`）で読み替えて引く

use std::borrow::Cow;

use super::{
    Caret, FindRequest, Motion, Operator, Shape, Span, Table, TableMeaning, control_meaning,
    meaning, translated,
};
use crate::key::VimKey;
use crate::next::command::PutSide;
use crate::next::guide::{self, GuideEntry, KeyGuide, Section, item};
use crate::next::keymap::{Bound, Keymap, Lead, Place, describe, key_name};

impl Table {
    /// 続きのキーを待っている前置き（キーガイドを出すまでの間が変わる: [`guide::delay`]）
    #[must_use]
    pub const fn lead(&self) -> Option<Lead> {
        self.pending.lead
    }

    /// 続きのキーを待っているなら、そのキーガイド。割り当ての表のうち、表で受け付ける（読み替えられる）行だけから
    /// 作る。Visual・オペレータのあとの `]` `[` のあとに表が受けるキーはないので出さない
    #[must_use]
    pub fn key_guide(&self) -> Option<KeyGuide> {
        let place = self.place()?;
        let keymap = &self.settings.vim_keys;
        let entries = match self.pending.lead {
            Some(Lead::Leader) => guide::leader_entries(&keymap.leader),
            Some(lead) if takes_keys_after(lead, place) => after_lead(keymap, lead, place),
            Some(_) => return None,
            None => {
                self.pending.operator?;
                after_operator(keymap, place)
            }
        };
        Some(KeyGuide::listing(entries, None))
    }

    /// 基本のキーの一覧（F1・`<Leader>?`）。モードによらず、Normal で打つ今の割り当てのキー。
    /// セルを書いている途中は `None`
    #[must_use]
    pub fn key_guide_overview(&self) -> Option<KeyGuide> {
        self.place()?;
        let keymap = &self.settings.vim_keys;
        let key = |&target: &TableMeaning| table_key(keymap, target);
        Some(guide::overview_of(TABLE, key, &keymap.leader))
    }
}

/// 表の基本のキーの一覧（Normal で打つキーの、表での意味）
const TABLE: &[Section<TableMeaning>] = &[
    Section {
        title: guide::MOVE,
        items: &[
            item(
                &[
                    TableMeaning::Move(Motion::Left),
                    TableMeaning::Move(Motion::Down),
                    TableMeaning::Move(Motion::Up),
                    TableMeaning::Move(Motion::Right),
                ],
                "Left / down / up / right",
            ),
            item(
                &[
                    TableMeaning::Move(Motion::NextCell),
                    TableMeaning::Move(Motion::PreviousCell),
                ],
                "Next / previous cell",
            ),
            item(
                &[
                    TableMeaning::Move(Motion::RowStart),
                    TableMeaning::Move(Motion::RowEnd),
                ],
                "First / last cell of the row",
            ),
            item(
                &[
                    TableMeaning::Move(Motion::FirstRow),
                    TableMeaning::Move(Motion::LastRow),
                ],
                "First / last row",
            ),
            item(
                &[
                    TableMeaning::Move(Motion::HalfPageDown),
                    TableMeaning::Move(Motion::HalfPageUp),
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
                    TableMeaning::Edit(Caret::Start),
                    TableMeaning::Edit(Caret::End),
                ],
                "Edit the cell from its start / end",
            ),
            item(
                &[
                    TableMeaning::OpenRow(PutSide::After),
                    TableMeaning::OpenRow(PutSide::Before),
                ],
                "Add a row below / above and edit it",
            ),
            item(
                &[
                    TableMeaning::Operator(Operator::Delete),
                    TableMeaning::Operator(Operator::Change),
                    TableMeaning::Operator(Operator::Yank),
                ],
                "Delete / change / copy, then a motion",
            ),
            item(
                &[TableMeaning::Apply(Operator::Delete, Span::Cells)],
                "Cut the cell (it is emptied)",
            ),
            item(
                &[
                    TableMeaning::Paste(PutSide::After),
                    TableMeaning::Paste(PutSide::Before),
                ],
                "Paste after / before",
            ),
            item(&[TableMeaning::Undo, TableMeaning::Redo], "Undo / redo"),
        ],
    },
    Section {
        title: guide::SELECT_AND_SEARCH,
        items: &[
            item(
                &[
                    TableMeaning::ToggleVisual(Shape::Cells),
                    TableMeaning::ToggleVisual(Shape::Rows),
                ],
                "Select cells / rows",
            ),
            item(
                &[TableMeaning::Find(FindRequest::Open)],
                "Open the Find Bar",
            ),
            item(
                &[
                    TableMeaning::Find(FindRequest::Next),
                    TableMeaning::Find(FindRequest::Previous),
                ],
                "Next / previous match",
            ),
            item(&[TableMeaning::CommandLine], "Type an Ex command"),
        ],
    },
];

/// 表での意味が `target` になる、Normal のキー（割り当ての表の順で初めのもの）。キーを打ったときと同じ入口から引く
fn table_key(keymap: &Keymap, target: TableMeaning) -> Option<String> {
    let place = Place::Normal;
    keymap
        .bindings
        .iter()
        .filter(|binding| binding.places.contains(place))
        .find(|binding| {
            let meaning = match binding.key {
                VimKey::Char(ch) => meaning(keymap, binding.lead, ch, place),
                VimKey::Control(ch) => control_meaning(keymap, ch, place),
            };
            meaning == Some(target)
        })
        .map(|binding| key_name(binding.lead, binding.key))
}

/// 前置き `lead` を打ったあとに、表が受けるキーがあるか
fn takes_keys_after(lead: Lead, place: Place) -> bool {
    match lead {
        Lead::G | Lead::Leader => true,
        Lead::Bracket(_) => place == Place::Normal,
        Lead::Z | Lead::Scroll => false,
    }
}

/// 前置き（`g` `]` `[`）のあとのキーガイド: 割り当ての表の、キーガイドに出す行のうち、表で受け付けるもの（表の順）
fn after_lead(keymap: &Keymap, lead: Lead, place: Place) -> Vec<GuideEntry> {
    keymap
        .listed(lead, place)
        .filter(|binding| translated(binding.bound, place).is_some())
        .filter_map(|binding| {
            Some(GuideEntry {
                keys: Cow::Borrowed(binding.key.label()?),
                description: describe(binding.bound),
            })
        })
        .collect()
}

/// オペレータのあと（`place`）のキーガイド: 割り当ての表の前置きなしの文字のキーを、キーを打ったときと同じく読み替え、
/// 範囲を決めるキーと前置きを並べる（表の順。同じ説明のキーは 1 行にまとめる）。同じオペレータを重ねるキー
/// （`dd` `cc`）は先頭に出す
fn after_operator(keymap: &Keymap, place: Place) -> Vec<GuideEntry> {
    let mut rows: Vec<(bool, &'static str, Vec<&'static str>)> = Vec::new();
    let first_keys = keymap
        .bindings
        .iter()
        .filter(|binding| binding.lead.is_none() && binding.places.contains(place));
    for binding in first_keys {
        let VimKey::Char(ch) = binding.key else {
            continue;
        };
        let Some(label) = binding.key.label() else {
            continue;
        };
        let description = match meaning(keymap, None, ch, place) {
            Some(TableMeaning::Apply(_, span)) => span_text(span),
            Some(TableMeaning::Lead(lead)) => {
                takes_keys_after(lead, place).then(|| describe(Bound::Lead(lead)))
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
