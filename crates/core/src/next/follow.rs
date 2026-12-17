//! Vim の外で変わった選択（クリック・ドラッグ・すべてを選択）に合わせる値（[`followed`]）。当てるのは
//! `machine`（[`Vim::follow`]）。

use std::iter::once;

use super::command::VisualKind;
use super::insert::{cut, cut_change};
use super::state::{Caret, Mode, Rejoin, Resume, TypingKind, Vim, Visual};
use super::step::{Place, Remember, Seam, Step};
use super::text::VimText;
use crate::text::{RopeText, Selection, Selections};

/// `selections` に合わせる `Step`。
///
/// 打つモードで主の選択が空なら、入力を区切って全部の選択の頭で打ち続ける（Replace は主の選択だけ）。空でなければ、
/// 入力を `Ctrl-O` と同じに区切って Visual にし、Visual を抜けたら入り直す（Neovim の Insert の中の選択と同じ）。
///
/// ほかのモードでは、選択が空なら Normal、空でなければ Visual にする。テキストの全部を選んだなら、全部の行の行単位の
/// Visual（`ggVG` と同じ）。Visual の中なら、抜ける前の選択を `gv` のために覚える（Neovim でクリックして抜けた
/// ときと同じ）
pub(super) fn followed(vim: &Vim, text: &RopeText, selections: &Selections) -> Step {
    let text = VimText::new(text);
    let primary = selections.primary();
    let mut step = Step::stay(vim);
    if let Mode::Typing(typing) = &vim.mode {
        if primary.is_empty() {
            let replace = matches!(typing.kind, TypingKind::Replace(_));
            let others = selections
                .as_slice()
                .iter()
                .enumerate()
                .filter(|&(index, _)| index != selections.primary_index() && !replace)
                .map(|(_, selection)| Caret::at(selection.head()));
            let carets: Vec<Caret> = once(Caret::at(primary.head())).chain(others).collect();
            return cut(vim, typing, &text, Vec::new(), &carets);
        }
        step.remember
            .extend(cut_change(vim, typing, vim.memory.typing_keys.clone()));
        step.remember.push(Remember::Resume(Resume::After {
            kind: typing.kind.fresh(),
            at: Rejoin::Cursor,
        }));
        step.seam = Seam::CutAfter;
    } else {
        step.leave_visual(vim, &text);
    }
    step.column = None;
    (step.mode, step.place) = match visual_of(&text, primary) {
        Some((visual, head)) => (Mode::Visual(visual), Place::At(head)),
        None => (Mode::Normal, Place::At(text.clamp_normal(primary.head()))),
    };
    step
}

/// 空でない選択を、Visual の選択と動く側の端にする（動く側の端は選択の最後の文字。選択は終わりの文字を含まない）。
/// 空なら `None`
fn visual_of(text: &VimText<'_, RopeText>, selection: Selection) -> Option<(Visual, usize)> {
    let visual = |kind, anchor| Visual { kind, anchor };
    if selection.is_empty() {
        None
    } else if selection.start() == 0 && selection.end() >= text.content_end() {
        let head = text.line_range(text.last_line()).start;
        Some((visual(VisualKind::Line, 0), head))
    } else if selection.head() >= selection.anchor() {
        let head = text.previous(selection.head());
        Some((visual(VisualKind::Char, selection.anchor()), head))
    } else {
        let anchor = text.previous(selection.anchor());
        Some((visual(VisualKind::Char, anchor), selection.head()))
    }
}
