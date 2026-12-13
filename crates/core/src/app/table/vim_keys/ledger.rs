//! キーの台帳に出す、表表示のキーの一覧（読むだけ。キーの処理は親の `vim_keys`）。
//!
//! - [`key_rows`] は、割り当ての表のキーごとに、テキストでの意味と表での意味を場所ごとに並べる。表での意味は、
//!   キーを打ったときと同じ入口（文字は親の `meaning`、Ctrl は [`control_meaning`]）から引くので、今の動きとずれない
//! - [`UNBOUND_KEYS`] は、文字でないキー（どちらの流儀でも同じ）
//! - [`TABLE_NOTES`] は、テキストと表で意味の違うキーのうち、決めた所（今のままか、Vim に寄せるか）と理由
//!
//! 文はどれも英語の `crate::text!`（台帳を出すときに今の言語に訳す）。

use super::{
    Caret, FindRequest, Motion, Operator, Shape, Skip, Span, TableMeaning, meaning, translated,
};
use crate::vim::keymap::{
    self, Binding, Bound, CharCommand, KeyCommand, Lead, Leader, PutSide, VimKey,
};

/// キー 1 つの、テキストでの意味と表での意味（場所ごと）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    pub lead: Option<Lead>,
    pub chord: VimKey,
    /// テキストか表のどちらかで意味のある場所だけ（Normal・Visual・オペレータのあとの順）
    pub places: Vec<PlaceMeaning>,
}

/// 1 つの場所での意味
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceMeaning {
    pub place: keymap::Place,
    /// テキストでの説明（その場所に表の行がなければ `None`。英語の `crate::text!`）
    pub text: Option<&'static str>,
    /// 表での説明（表では受け付けなければ `None`。英語の `crate::text!`）
    pub table: Option<&'static str>,
}

/// 割り当ての表を、表表示の読み替えに通した一覧。並びは割り当ての表の行の順（前置きとキーが同じ行は 1 つに
/// まとめる）で、そのあとに表の行にないのに表だけが受けるキー（前置きなしと `g` のあとの文字）。
/// `<Leader>` のキーは、テキストでも表でも、`<Leader>` になる場所ではその意味（`leader`）。
///
/// オペレータのあとの場所は `d` のあとで代表する。ただし表で使うオペレータ（`d` `y` `c`）のキーは、そのオペレータの
/// あと（`dd` `yy` `cc`）
#[must_use]
pub fn key_rows(bindings: &[Binding], leader: &Leader) -> Vec<KeyRow> {
    let mut keys: Vec<(Option<Lead>, VimKey)> = Vec::new();
    let printable = [None, Some(Lead::G)]
        .into_iter()
        .flat_map(|lead| (' '..='~').map(move |ch| (lead, VimKey::Char(ch))));
    for key in bindings
        .iter()
        .map(|binding| (binding.lead, binding.chord))
        .chain(printable)
    {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.into_iter()
        .filter_map(|(lead, chord)| {
            let places: Vec<PlaceMeaning> = places_of(bindings, lead, chord)
                .into_iter()
                .filter_map(|place| {
                    let text = keymap::lookup_with(bindings, leader, lead, chord, place)
                        .map(keymap::describe);
                    let table = table_meaning(bindings, leader, lead, chord, place).map(describe);
                    (text.is_some() || table.is_some()).then_some(PlaceMeaning {
                        place,
                        text,
                        table,
                    })
                })
                .collect();
            (!places.is_empty()).then_some(KeyRow {
                lead,
                chord,
                places,
            })
        })
        .collect()
}

/// 調べる場所: Normal・Visual・オペレータのあと（表で使うオペレータのキーならそのオペレータ、ほかは `d`）
fn places_of(bindings: &[Binding], lead: Option<Lead>, chord: VimKey) -> [keymap::Place; 3] {
    let normal = keymap::lookup(bindings, lead, chord, keymap::Place::Normal);
    let operator = match normal {
        Some(Bound::Operator(operator)) if Operator::of(operator).is_some() => operator,
        _ => keymap::Operator::Delete,
    };
    [
        keymap::Place::Normal,
        keymap::Place::Visual,
        keymap::Place::AfterOperator(operator),
    ]
}

/// 表での意味。キーを打ったときと同じ入口から引く（基本のキーの一覧もこれで引く）
pub(super) fn table_meaning(
    bindings: &[Binding],
    leader: &Leader,
    lead: Option<Lead>,
    chord: VimKey,
    place: keymap::Place,
) -> Option<TableMeaning> {
    match chord {
        VimKey::Char(ch) => meaning(bindings, leader, lead, ch, place),
        VimKey::Control(ch) => control_meaning(bindings, ch, place),
    }
}

/// Ctrl と文字の、表での意味: 前置きと場所によらず、前置きのない Normal の行を引いて、その場所で読み替える
/// （キーを打ったとき（`Step::control`）と同じ引き方。打ちかけの前置きは捨てる）
fn control_meaning(bindings: &[Binding], ch: char, place: keymap::Place) -> Option<TableMeaning> {
    keymap::lookup(bindings, None, VimKey::Control(ch), keymap::Place::Normal)
        .and_then(|bound| translated(bound, place))
}

/// 表での意味の説明（英語。`crate::text!`）
const fn describe(key: TableMeaning) -> &'static str {
    match key {
        TableMeaning::Move(motion) => motion_text(motion),
        TableMeaning::Lead(lead) => keymap::describe(Bound::Lead(lead)),
        TableMeaning::Operator(operator) => keymap::describe(Bound::Operator(operator.vim())),
        TableMeaning::Apply(operator, span) => apply_text(operator, span),
        TableMeaning::Edit(Caret::Start) => crate::text!("Edit the cell from its start"),
        TableMeaning::Edit(Caret::End) => crate::text!("Edit the cell from its end"),
        TableMeaning::Edit(Caret::SelectAll) => {
            crate::text!("Edit the cell with its content selected")
        }
        TableMeaning::OpenRow(PutSide::After) => crate::text!("Add a row below and edit it"),
        TableMeaning::OpenRow(PutSide::Before) => crate::text!("Add a row above and edit it"),
        TableMeaning::Paste(PutSide::After) => {
            crate::text!("Paste after the cursor (rows go below)")
        }
        TableMeaning::Paste(PutSide::Before) => {
            crate::text!("Paste before the cursor (rows go above)")
        }
        TableMeaning::PasteOver => crate::text!("Paste over the selection"),
        TableMeaning::ToggleVisual(Shape::Rows) => crate::text!("Select rows"),
        TableMeaning::ToggleVisual(Shape::Cells | Shape::Columns | Shape::All) => {
            crate::text!("Select cells")
        }
        TableMeaning::SwapEnds => crate::text!("Go to the other end of the selection"),
        TableMeaning::Undo => crate::text!("Undo"),
        TableMeaning::Redo => crate::text!("Redo"),
        TableMeaning::Find(FindRequest::Open) => crate::text!("Open the Find Bar"),
        TableMeaning::Find(FindRequest::Next) => crate::text!("Next search match"),
        TableMeaning::Find(FindRequest::Previous) => crate::text!("Previous search match"),
        TableMeaning::CommandLine => crate::text!("Type an Ex command"),
        TableMeaning::Tab(tab) => keymap::describe(Bound::Command(KeyCommand::Tab(tab))),
        TableMeaning::App(command) => keymap::describe(Bound::App(command)),
        TableMeaning::Skip(Skip::MacroRegister | Skip::CharOf(CharCommand::Record)) => {
            REFUSE_RECORDING
        }
        TableMeaning::Skip(Skip::CharOf(CharCommand::Play)) => REFUSE_PLAYING,
        TableMeaning::Skip(Skip::CharOf(_)) => DROPS_NEXT_KEY,
    }
}

const REFUSE_RECORDING: &str =
    crate::text!("Drops the next key and says macros cannot be recorded");
const REFUSE_PLAYING: &str = crate::text!("Drops the next key and says macros cannot be played");
const DROPS_NEXT_KEY: &str = crate::text!("Drops the next key");

const fn motion_text(motion: Motion) -> &'static str {
    match motion {
        Motion::Left => crate::text!("Left"),
        Motion::Right => crate::text!("Right"),
        Motion::Up => crate::text!("Up"),
        Motion::Down => crate::text!("Down"),
        Motion::NextCell => crate::text!("Next cell (on to the next row)"),
        Motion::PreviousCell => crate::text!("Previous cell (back to the previous row)"),
        Motion::RowStart => crate::text!("First cell of the row"),
        Motion::RowEnd => crate::text!("Last cell of the row"),
        Motion::Column => {
            crate::text!("Column of the count (5| is column E, without a count column A)")
        }
        Motion::FirstRow => crate::text!("First row (with a count, that row)"),
        Motion::LastRow => crate::text!("Last row (with a count, that row)"),
        Motion::PageDown => crate::text!("Scroll down a screen"),
        Motion::PageUp => crate::text!("Scroll up a screen"),
        Motion::HalfPageDown => crate::text!("Scroll down half a screen"),
        Motion::HalfPageUp => crate::text!("Scroll up half a screen"),
    }
}

const COPY_SELECTED_ROWS: &str = crate::text!("Copy the selected rows");

/// 範囲にオペレータを当てる。削除はセルを空にし、行ごとの範囲なら行を消す。書き直しは空にしてから書き始める
const fn apply_text(operator: Operator, span: Span) -> &'static str {
    match (operator, span) {
        (Operator::Delete, Span::Selection | Span::SelectedRows) => {
            crate::text!("Cut the selection (selected rows are removed, cells are emptied)")
        }
        (Operator::Delete, Span::Cell | Span::Cells) => {
            crate::text!("Cut cells from the cursor rightward (they are emptied)")
        }
        (Operator::Delete, Span::RowEnd) => {
            crate::text!("Cut to the end of the row (the cells are emptied)")
        }
        (Operator::Delete, Span::ToColumn) => {
            crate::text!(
                "Cut cells to the column of the count (not the rightmost one; they are emptied)"
            )
        }
        (Operator::Delete, Span::Rows) => crate::text!("Delete the row (a count deletes more)"),
        (Operator::Delete, Span::Down) => crate::text!("Delete this row and the row below"),
        (Operator::Delete, Span::Up) => crate::text!("Delete this row and the row above"),
        (Operator::Delete, Span::ToLastRow) => crate::text!("Delete rows down to the last row"),
        (Operator::Delete, Span::ToFirstRow) => crate::text!("Delete rows up to the first row"),
        (Operator::Yank, Span::Selection) => crate::text!("Copy the selection"),
        (Operator::Yank, Span::Rows) => crate::text!("Copy the row (a count copies more)"),
        (Operator::Yank, Span::SelectedRows) => COPY_SELECTED_ROWS,
        (Operator::Yank, _) => crate::text!("Copy (yank)"),
        (Operator::Change, Span::Cell) => crate::text!("Rewrite the cell"),
        (Operator::Change, Span::Selection) => crate::text!("Empty the selection and edit"),
        (Operator::Change, _) => crate::text!("Empty the cells and edit"),
    }
}

/// 文字でないキー 1 つ（どちらの流儀でも同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableUnboundKey {
    /// キー（1 つずつ Markdown のコードとして出す。空なら「—」）
    pub keys: &'static [&'static str],
    /// 何をするか（英語。`crate::text!`）
    pub about: &'static str,
}

const fn unbound(keys: &'static [&'static str], about: &'static str) -> TableUnboundKey {
    TableUnboundKey { keys, about }
}

/// 文字でないキー（`keys.rs` の `special_key` の順）と、Vim を使わないときの文字のキー
pub const UNBOUND_KEYS: &[TableUnboundKey] = &[
    unbound(
        &["Left", "Down", "Up", "Right"],
        crate::text!("Move one cell (with Vim, a count repeats)"),
    ),
    unbound(
        &["Home", "End"],
        crate::text!("First / last cell of the row"),
    ),
    unbound(
        &["PageUp", "PageDown"],
        crate::text!("Scroll up / down a screen"),
    ),
    unbound(&["Tab", "Shift-Tab"], crate::text!("Next / previous cell")),
    unbound(&["Enter", "F2"], crate::text!("Edit the cell from its end")),
    unbound(
        &["Delete", "Backspace"],
        crate::text!("Empty the selected cells (the register is kept)"),
    ),
    unbound(
        &["Esc"],
        crate::text!("Drop a half-typed command and the selection"),
    ),
    unbound(
        &["Shift-Left", "Shift-Down", "Shift-Up", "Shift-Right"],
        crate::text!("Select cells"),
    ),
    unbound(
        &[],
        crate::text!(
            "Without Vim, typing a character starts editing the cell (like a spreadsheet)"
        ),
    ),
];

/// テキストと表で意味の違うキーについて、決めたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableNote {
    /// キー（1 つずつ Markdown のコードとして出す）
    pub keys: &'static [&'static str],
    /// 効く場所（英語。`crate::text!`）
    pub mode: &'static str,
    /// テキストの Vim では（英語。`crate::text!`）
    pub text: &'static str,
    /// 表では今（英語。`crate::text!`）
    pub table: &'static str,
    pub verdict: TableVerdict,
    /// 理由（英語。`crate::text!`）
    pub reason: &'static str,
}

/// 決めたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableVerdict {
    /// 今のまま（テキストの Vim と違えておく）
    Keep,
    /// Vim に寄せた（「表では今」の欄が寄せた動き）
    Aligned,
}

const fn note(
    keys: &'static [&'static str],
    mode: &'static str,
    text: &'static str,
    table: &'static str,
    verdict: TableVerdict,
    reason: &'static str,
) -> TableNote {
    TableNote {
        keys,
        mode,
        text,
        table,
        verdict,
        reason,
    }
}

const VISUAL: &str = crate::text!("Visual");
const NORMAL: &str = crate::text!("Normal");
const ANYWHERE: &str = crate::text!("Anywhere");
const DOES_NOTHING: &str = crate::text!("Does nothing");
const NOT_ACCEPTED: &str = crate::text!("Not accepted");

/// テキストと表で意味の違うキーのうち、決めたこと（今のままにするか、Vim に寄せたか。ほかは [`key_rows`] の
/// 機械的な一覧のとおり）。「表では今」の文だけは手で書くので、[`key_rows`] とずれたら [`key_rows`] が正しい
pub const TABLE_NOTES: &[TableNote] = &[
    note(
        &["Space"],
        crate::text!("Normal / Visual"),
        crate::text!("Moves right (when Space is not `<Leader>`)"),
        DOES_NOTHING,
        TableVerdict::Keep,
        crate::text!(
            "Space is `<Leader>` by default (the same in the text and the table). When it is not, l already moves right, so Space gets no meaning that would have to be taken back"
        ),
    ),
    note(
        &["Y"],
        VISUAL,
        crate::text!("Yanks the selected lines"),
        COPY_SELECTED_ROWS,
        TableVerdict::Aligned,
        crate::text!(
            "Y in Normal copies the row in the table too, so they match. It destroys nothing"
        ),
    ),
    note(
        &["R"],
        VISUAL,
        crate::text!("Changes the selected lines"),
        DOES_NOTHING,
        TableVerdict::Keep,
        crate::text!("The table has nothing that rewrites whole rows"),
    ),
    note(
        &["X", "D", "C", "S"],
        VISUAL,
        crate::text!("Apply to the selected lines"),
        crate::text!("Apply to the selected cells"),
        TableVerdict::Keep,
        crate::text!(
            "Deleting rows is heavy in a table. To delete rows, select them with V and press d"
        ),
    ),
    note(
        &["O"],
        VISUAL,
        crate::text!("In a block, swaps the left and right corners (otherwise the same as o)"),
        crate::text!("Same as o (goes to the opposite corner)"),
        TableVerdict::Keep,
        crate::text!(
            "Neovim also treats O as o outside blocks. Swapping only the left and right is rarely needed"
        ),
    ),
    note(
        &["Y"],
        NORMAL,
        crate::text!("Yanks to the end of the line (y$)"),
        crate::text!("Copies the row"),
        TableVerdict::Keep,
        crate::text!(
            "Copying the row is more common in a table. It does not match D (to the end of the row), knowingly"
        ),
    ),
    note(
        &["Ctrl-R", "d Ctrl-D"],
        ANYWHERE,
        crate::text!("Looked up per place (Ctrl-R does nothing in Visual)"),
        crate::text!("Always the meaning in Normal"),
        TableVerdict::Keep,
        crate::text!(
            "The table has few places, so it does no harm. Matching would only make some keys stop working"
        ),
    ),
    note(
        &["g3t"],
        NORMAL,
        NOT_ACCEPTED,
        crate::text!("Not accepted (the digit drops the pending keys)"),
        TableVerdict::Aligned,
        crate::text!(
            "The digit used to add to the count (as in 3gt) by accident. As in Vim, a count goes before g"
        ),
    ),
    note(
        &["W", "B", "E", "e"],
        ANYWHERE,
        crate::text!("Move by WORD, or to the end of a word"),
        crate::text!("W as w, B as b, e and E as the next cell"),
        TableVerdict::Aligned,
        crate::text!("Cells have no words or WORDs. Aliases keep the fingers going"),
    ),
    note(
        &["q"],
        crate::text!("Normal / Visual"),
        keymap::describe(Bound::Command(KeyCommand::ToggleRecording)),
        REFUSE_RECORDING,
        TableVerdict::Keep,
        crate::text!(
            "The table has no replay of typed keys (. and macros). Without this, the a of qa started editing the cell"
        ),
    ),
    note(
        &["@"],
        crate::text!("Normal / Visual"),
        keymap::describe(Bound::Char(CharCommand::Play)),
        REFUSE_PLAYING,
        TableVerdict::Keep,
        crate::text!(
            "The table has no replay of typed keys (. and macros). Without this, the a of @a started editing the cell"
        ),
    ),
    note(
        &["\"", "m", "'", "`", "f", "F", "t", "T", "r"],
        ANYWHERE,
        crate::text!("Wait for the next key (a register, a mark or a character)"),
        DROPS_NEXT_KEY,
        TableVerdict::Keep,
        crate::text!(
            "The table has one register and no marks, and does not find or replace characters in a cell. Without this, the next key ran as a command (the a of ra started editing the cell)"
        ),
    ),
    note(
        &["dh", "db", "d0", "d^"],
        crate::text!("After an operator"),
        crate::text!("Apply leftward"),
        NOT_ACCEPTED,
        TableVerdict::Keep,
        crate::text!(
            "The table has no leftward span other than | (to the column of the count). The rest to be added when asked for"
        ),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vim::keymap::VIM;

    fn row(lead: Option<Lead>, chord: VimKey) -> KeyRow {
        key_rows(VIM, &Leader::default())
            .into_iter()
            .find(|row| row.lead == lead && row.chord == chord)
            .expect("一覧にあるキー")
    }

    fn at(row: &KeyRow, place: keymap::Place) -> Option<PlaceMeaning> {
        row.places
            .iter()
            .copied()
            .find(|meaning| meaning.place == place)
    }

    /// 割り当ての表のどのキーも、一覧にちょうど 1 回出る
    #[test]
    fn every_key_of_the_table_is_listed_once() {
        let rows = key_rows(VIM, &Leader::default());
        for binding in VIM {
            let found = rows
                .iter()
                .filter(|row| row.lead == binding.lead && row.chord == binding.chord)
                .count();
            assert_eq!(found, 1, "{:?} {:?}", binding.lead, binding.chord);
        }
    }

    /// 空白は、どの場所でも表では受け付けない（テキストでは右へ動く）
    #[test]
    fn space_does_nothing_in_the_table() {
        let space = row(None, VimKey::Char(' '));
        for meaning in &space.places {
            assert_eq!(meaning.table, None, "{:?}", meaning.place);
        }
        assert!(at(&space, keymap::Place::Normal).is_some_and(|meaning| meaning.text.is_some()));
    }

    /// 空白を `<Leader>` にすると、Normal・Visual ではテキストでも表でも `<Leader>`。オペレータのあとは今までどおり
    /// （テキストでは右へ、表では受け付けない）
    #[test]
    fn space_as_the_leader_is_the_leader_in_both() {
        let leader = Leader {
            key: Some(VimKey::Char(' ')),
            commands: Vec::new(),
        };
        let rows = key_rows(VIM, &leader);
        let space = rows
            .iter()
            .find(|row| row.lead.is_none() && row.chord == VimKey::Char(' '))
            .expect("空白の行");
        let leader_text = keymap::describe(Bound::Lead(Lead::Leader));
        for place in [keymap::Place::Normal, keymap::Place::Visual] {
            let meaning = at(space, place).expect("Normal・Visual の意味");
            assert_eq!(
                (meaning.text, meaning.table),
                (Some(leader_text), Some(leader_text)),
                "{place:?}"
            );
        }
        let after_d = at(
            space,
            keymap::Place::AfterOperator(keymap::Operator::Delete),
        )
        .expect("オペレータのあとの意味");
        assert_eq!(
            after_d.text,
            Some(keymap::describe(Bound::Motion(keymap::Motion::Right)))
        );
        assert_eq!(after_d.table, None);
    }

    /// Visual の `O` は、表でも両端を入れ替える
    #[test]
    fn visual_capital_o_swaps_the_ends_in_the_table() {
        let swap = at(&row(None, VimKey::Char('O')), keymap::Place::Visual);
        assert_eq!(
            swap.and_then(|meaning| meaning.table),
            Some(describe(TableMeaning::SwapEnds))
        );
    }

    /// Ctrl のキーは、表では場所によらず Normal の行を引く: Visual の `Ctrl-R` は、テキストでは効かず、表ではやり直す
    #[test]
    fn control_keys_take_the_normal_meaning_in_the_table() {
        let redo = at(&row(None, VimKey::Control('r')), keymap::Place::Visual);
        assert_eq!(redo.map(|meaning| meaning.text), Some(None));
        assert_eq!(
            redo.and_then(|meaning| meaning.table),
            Some(describe(TableMeaning::Redo))
        );
    }

    /// 表で使うオペレータのキーは、そのオペレータのあと（`dd` `yy` `cc`）を並べる
    #[test]
    fn doubled_operators_are_listed_with_their_own_operator() {
        for (ch, operator, table) in [
            (
                'd',
                keymap::Operator::Delete,
                apply_text(Operator::Delete, Span::Rows),
            ),
            (
                'y',
                keymap::Operator::Yank,
                apply_text(Operator::Yank, Span::Rows),
            ),
            (
                'c',
                keymap::Operator::Change,
                apply_text(Operator::Change, Span::Cell),
            ),
        ] {
            let doubled = at(
                &row(None, VimKey::Char(ch)),
                keymap::Place::AfterOperator(operator),
            );
            assert_eq!(
                doubled.and_then(|meaning| meaning.table),
                Some(table),
                "{ch}"
            );
        }
    }

    /// 決めたことで「表では受け付けない・何もしない」と書いたキーは、一覧でも表での意味がない
    /// （決めたことの文は手で書くので、読み替えが変わったら気づけるように）
    #[test]
    fn keys_the_notes_call_unused_have_no_table_meaning() {
        let visual = keymap::Place::Visual;
        let normal = keymap::Place::Normal;
        let after_d = keymap::Place::AfterOperator(keymap::Operator::Delete);
        for (ch, place) in [
            (' ', normal),
            (' ', visual),
            ('R', visual),
            ('B', after_d),
            ('h', after_d),
            ('b', after_d),
            ('0', after_d),
            ('^', after_d),
        ] {
            let meaning = at(&row(None, VimKey::Char(ch)), place);
            assert_eq!(
                meaning.and_then(|meaning| meaning.table),
                None,
                "{ch} {place:?}"
            );
        }
    }

    /// Vim に寄せたキーは、表でも寄せた先と同じ意味: `W` は `w`、`B` は `b`、`e` と `E` は `w`（オペレータのあとの
    /// `de` `dE` も `dw` と同じく右のセル）。Visual の `Y` は選んだ行をコピーする
    #[test]
    fn keys_aligned_with_vim_mean_the_same_in_the_table() {
        let table = |ch: char| -> Vec<(keymap::Place, Option<&'static str>)> {
            row(None, VimKey::Char(ch))
                .places
                .iter()
                .map(|meaning| (meaning.place, meaning.table))
                .collect()
        };
        for (ch, like) in [('W', 'w'), ('B', 'b'), ('e', 'w'), ('E', 'w')] {
            assert_eq!(table(ch), table(like), "{ch}");
        }
        let copy = at(&row(None, VimKey::Char('Y')), keymap::Place::Visual);
        assert_eq!(
            copy.and_then(|meaning| meaning.table),
            Some(COPY_SELECTED_ROWS)
        );
        let aligned: Vec<&str> = TABLE_NOTES
            .iter()
            .filter(|note| note.verdict == TableVerdict::Aligned)
            .flat_map(|note| note.keys.iter().copied())
            .collect();
        assert_eq!(aligned, ["Y", "g3t", "W", "B", "E", "e"]);
    }

    /// 決めたことの文は空でない
    #[test]
    fn notes_and_other_keys_are_filled() {
        let filled = |text: &str| !text.trim().is_empty();
        for note in TABLE_NOTES {
            assert!(
                filled(note.mode) && filled(note.text) && filled(note.table) && filled(note.reason),
                "{note:?}"
            );
            assert!(!note.keys.is_empty(), "{note:?}");
        }
        for key in UNBOUND_KEYS {
            assert!(filled(key.about), "{key:?}");
        }
    }
}
