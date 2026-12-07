//! 表のキーガイド（読むだけ。キーの処理は親の `vim_keys`）。
//!
//! - 前置き（`g` `]` `[` `<Leader>`）のあとは、テキストと同じ作り方（[`Waiting::guide`]）に、表で受け付ける
//!   （読み替えられる）割り当ての行だけを渡す
//! - オペレータ（`d` `y` `c`）のあとは、割り当ての表の行をキーを打ったときと同じ入口（親の `meaning`）で読み替えて
//!   作る。手書きの表は持たない（テキストのオペレータのあとは代表的なモーションの表）

use std::borrow::Cow;

use super::{Grid, GridKey, Span, meaning, translated};
use crate::vim::keymap::{self, Binding, Bound, Chord, Lead, Leader};
use crate::vim::{GuideEntry, KeyGuide, Waiting};

impl Grid {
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
            return Some(KeyGuide {
                contents: Vec::new(),
                more: 0,
                entries: after_operator(settings.bindings, &settings.leader, place),
                note: None,
            });
        }
        let accepted: Vec<Binding> = settings
            .bindings
            .iter()
            .filter(|binding| translated(binding.bound, place).is_some())
            .copied()
            .collect();
        Some(waiting.guide(&accepted, &settings.leader))
    }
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
