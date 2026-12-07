//! 表のキーガイド（読むだけ。キーの処理は親の `vim_keys`）。
//!
//! - 前置き（`g` `]` `[` `<Leader>`）のあとは、テキストと同じ作り方（[`Waiting::guide`]）に、表で受け付ける
//!   （読み替えられる）割り当ての行だけを渡す
//! - オペレータ（`d` `y` `c`）のあとは、割り当ての表の行をキーを打ったときと同じ入口（親の `meaning`）で読み替えて
//!   作る。手書きの表は持たない（テキストのオペレータのあとは代表的なモーションの表）
//! - 基本のキーの一覧（F1・`<Leader>?`）は、テキストと同じ作り方で、並べる割り当て先を表の言葉で書く。キーは、
//!   割り当ての表の行を台帳と同じ入口（`ledger::table_meaning`）で読み替えて引く

use std::borrow::Cow;

use super::ledger::table_meaning;
use super::{
    Caret, FindRequest, GridKey, Motion, Operator, Shape, Span, Table, meaning, translated,
};
use crate::vim::keymap::{self, Binding, Bound, Chord, Lead, Leader, PutSide, key_name};
use crate::vim::overview::{self, Section, item};
use crate::vim::{GuideEntry, KeyGuide, Waiting};

impl Table {
    /// 続きのキーを待っているなら、その待ち（キーガイドを出すもの。表では `g` `<Leader>` のあと、Normal の `]` `[` の
    /// あと、オペレータ（`d` `y` `c`）のあと。Visual・オペレータのあとの `]` `[` のあとに表が受けるキーはない）
    #[must_use]
    pub fn waiting(&self) -> Option<Waiting> {
        let place = self.place()?;
        if let Some(lead) = self.pending.prefix {
            return lead_waiting(lead, place);
        }
        let (operator, _) = self.pending.operator?;
        Some(Waiting::Operator(operator.vim()))
    }

    /// 今の待ちで出すキーガイド。割り当ての表のうち、表で受け付ける（読み替えられる）行だけから作る
    #[must_use]
    pub fn key_guide(&self) -> Option<KeyGuide> {
        let waiting = self.waiting()?;
        let place = self.place()?;
        let settings = &self.settings;
        if let Waiting::Operator(_) = waiting {
            return Some(KeyGuide::listing(
                after_operator(settings.bindings, &settings.leader, place),
                None,
            ));
        }
        let accepted: Vec<Binding> = settings
            .bindings
            .iter()
            .filter(|binding| translated(binding.bound, place).is_some())
            .copied()
            .collect();
        Some(waiting.guide(&accepted, &settings.leader))
    }

    /// 基本のキーの一覧（F1・`<Leader>?`）。モードによらず、Normal で打つ今の割り当てのキー。
    /// セルを書いている途中は `None`
    #[must_use]
    pub fn key_guide_overview(&self) -> Option<KeyGuide> {
        self.place()?;
        let settings = &self.settings;
        let key = |&target: &GridKey| table_key(settings.bindings, &settings.leader, target);
        Some(overview::build(TABLE, key, &settings.leader))
    }
}

/// 表の基本のキーの一覧（Normal で打つキーの、表での意味）
const TABLE: &[Section<GridKey>] = &[
    Section {
        title: overview::MOVE,
        items: &[
            item(
                &[
                    GridKey::Move(Motion::Left),
                    GridKey::Move(Motion::Down),
                    GridKey::Move(Motion::Up),
                    GridKey::Move(Motion::Right),
                ],
                overview::ARROWS,
            ),
            item(
                &[
                    GridKey::Move(Motion::NextCell),
                    GridKey::Move(Motion::PreviousCell),
                ],
                crate::text!("Next / previous cell"),
            ),
            item(
                &[
                    GridKey::Move(Motion::RowStart),
                    GridKey::Move(Motion::RowEnd),
                ],
                crate::text!("First / last cell of the row"),
            ),
            item(
                &[
                    GridKey::Move(Motion::FirstRow),
                    GridKey::Move(Motion::LastRow),
                ],
                crate::text!("First / last row"),
            ),
            item(
                &[
                    GridKey::Move(Motion::HalfPageDown),
                    GridKey::Move(Motion::HalfPageUp),
                ],
                overview::HALF_PAGE,
            ),
        ],
    },
    Section {
        title: overview::EDIT,
        items: &[
            item(
                &[GridKey::Edit(Caret::Start), GridKey::Edit(Caret::End)],
                crate::text!("Edit the cell from its start / end"),
            ),
            item(
                &[
                    GridKey::OpenRow(PutSide::After),
                    GridKey::OpenRow(PutSide::Before),
                ],
                crate::text!("Add a row below / above and edit it"),
            ),
            item(
                &[
                    GridKey::Operator(Operator::Delete),
                    GridKey::Operator(Operator::Change),
                    GridKey::Operator(Operator::Yank),
                ],
                overview::OPERATORS,
            ),
            item(
                &[GridKey::Apply(Operator::Delete, Span::Cells)],
                crate::text!("Cut the cell (it is emptied)"),
            ),
            item(
                &[
                    GridKey::Paste(PutSide::After),
                    GridKey::Paste(PutSide::Before),
                ],
                overview::PASTE,
            ),
            item(&[GridKey::Undo, GridKey::Redo], overview::UNDO_REDO),
        ],
    },
    Section {
        title: overview::SELECT_AND_SEARCH,
        items: &[
            item(
                &[
                    GridKey::ToggleVisual(Shape::Cells),
                    GridKey::ToggleVisual(Shape::Rows),
                ],
                crate::text!("Select cells / rows"),
            ),
            item(
                &[GridKey::Find(FindRequest::Open)],
                crate::text!("Open the find bar"),
            ),
            item(
                &[
                    GridKey::Find(FindRequest::Next),
                    GridKey::Find(FindRequest::Previous),
                ],
                overview::MATCHES,
            ),
            item(&[GridKey::CommandLine], overview::EX),
        ],
    },
];

/// 表での意味が `target` になる、Normal のキー（割り当ての表の順で初めのもの）
fn table_key(bindings: &[Binding], leader: &Leader, target: GridKey) -> Option<String> {
    bindings
        .iter()
        .filter(|binding| binding.places.contains(keymap::Place::Normal))
        .find(|binding| {
            table_meaning(
                bindings,
                leader,
                binding.lead,
                binding.chord,
                keymap::Place::Normal,
            ) == Some(target)
        })
        .map(|binding| key_name(binding.lead, binding.chord))
}

/// 前置き `lead` を打ったあとの待ち（そのあとに表が受けるキーがあるものだけ）
fn lead_waiting(lead: Lead, place: keymap::Place) -> Option<Waiting> {
    match lead {
        Lead::G => Some(Waiting::G(place)),
        Lead::Bracket(direction) if place == keymap::Place::Normal => {
            Some(Waiting::Bracket(direction, place))
        }
        Lead::Leader => Some(Waiting::Leader(place)),
        Lead::Bracket(_) | Lead::Z | Lead::Scroll => None,
    }
}

/// オペレータのあと（`place`）のキーガイド: 割り当ての表の、キーガイドに出す前置きなしの文字のキーを、キーを打ったときと
/// 同じく読み替え、範囲を決めるキーと前置きを並べる（表の順。同じ説明のキーは 1 行にまとめる）。同じオペレータを重ねる
/// キー（`dd` `cc`）は先頭に出す
fn after_operator(bindings: &[Binding], leader: &Leader, place: keymap::Place) -> Vec<GuideEntry> {
    let mut seen: Vec<char> = Vec::new();
    let mut rows: Vec<(bool, &'static str, Vec<&'static str>)> = Vec::new();
    for binding in keymap::listed(bindings, None, place) {
        let Chord::Char(ch) = binding.chord else {
            continue;
        };
        if seen.contains(&ch) {
            continue;
        }
        seen.push(ch);
        let Some(label) = binding.chord.label() else {
            continue;
        };
        let description = match meaning(bindings, leader, None, ch, place) {
            Some(GridKey::Apply(_, span)) => span_text(span),
            Some(GridKey::Lead(lead)) => lead_waiting(lead, place)
                .is_some()
                .then(|| keymap::describe(Bound::Lead(lead))),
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
        Span::Rows => crate::text!("The whole row"),
        Span::Cell => crate::text!("The cell"),
        Span::Cells => crate::text!("The cell (with a count, more to the right)"),
        Span::RowEnd => crate::text!("To the end of the row"),
        Span::Down => crate::text!("This row and the next"),
        Span::Up => crate::text!("This row and the previous"),
        Span::ToLastRow => crate::text!("To the last row"),
        Span::ToFirstRow => crate::text!("To the first row"),
        Span::Selection | Span::SelectedRows => return None,
    })
}
