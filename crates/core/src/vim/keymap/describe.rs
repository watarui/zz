//! 割り当て先が何をするかの説明（キーガイドとキーの一覧が出す）。
//!
//! 割り当て先の enum を `_` なしで網羅するので、変種を足したら説明を書かないとコンパイルが通らない。
//! 文は短い英語の命令形（`crate::text!`。Shell が今の言語に訳す）で、キーの名前を入れない
//! （割り当てを替えても嘘にならないように）。Normal と Visual で意味が違うものは、1 文に両方を書く。

use crate::pattern::Direction;
use crate::vim::effect::{CommandLineKind, ScreenPosition};

use super::{
    BlockReach, Bound, CharCommand, CharFind, CharFindStop, InsertAt, KeyCommand, Lead, MarkJump,
    Motion, Operator, PutSide, Scope, ScreenLine, Sign, TabMove, VisualKind,
};

/// 割り当て先が何をするか（英語。`crate::text!`）。キーガイドとキーの一覧の両方がこれを出す
#[must_use]
pub const fn describe(bound: Bound) -> &'static str {
    match bound {
        Bound::Motion(motion) => motion_text(motion),
        Bound::Operator(operator) => operator_text(operator),
        Bound::Lead(lead) => lead_text(lead),
        Bound::Char(command) => char_text(command),
        Bound::TextObject(Scope::Inner) => crate::text!("Inside a text object"),
        Bound::TextObject(Scope::Around) => crate::text!("Around a text object"),
        Bound::Command(command) => command_text(command),
        // キーガイドとキーの一覧は、コマンドの名前（`LeaderCommand::label`）を出す
        Bound::App(_) => crate::text!("Run an app command"),
    }
}

const fn motion_text(motion: Motion) -> &'static str {
    use Direction::{Backward, Forward};
    match motion {
        Motion::Left => crate::text!("Left"),
        Motion::Right => crate::text!("Right"),
        Motion::Up => crate::text!("Up"),
        Motion::Down => crate::text!("Down"),
        Motion::ScreenRow(Forward) => crate::text!("Down one display row"),
        Motion::ScreenRow(Backward) => crate::text!("Up one display row"),
        Motion::WordForward { big: false } => crate::text!("To the next word"),
        Motion::WordForward { big: true } => crate::text!("To the next WORD"),
        Motion::WordBackward { big: false } => crate::text!("Back to the start of the word"),
        Motion::WordBackward { big: true } => crate::text!("Back to the start of the WORD"),
        Motion::WordEnd { big: false } => crate::text!("To the end of the word"),
        Motion::WordEnd { big: true } => crate::text!("To the end of the WORD"),
        Motion::WordEndBackward { big: false } => {
            crate::text!("Back to the end of the previous word")
        }
        Motion::WordEndBackward { big: true } => {
            crate::text!("Back to the end of the previous WORD")
        }
        Motion::LineStart => crate::text!("To the start of the line"),
        Motion::FirstNonBlank => crate::text!("To the first non-blank character of the line"),
        Motion::LineEnd => crate::text!("To the end of the line"),
        Motion::FirstLine(_) => crate::text!("Go to the first line"),
        Motion::LastLine(_) => crate::text!("Go to the last line (with a count, that line)"),
        Motion::FindChar { find, .. } => find_text(find),
        Motion::Screen(ScreenLine::Top(_)) => crate::text!("To the top line of the screen"),
        Motion::Screen(ScreenLine::Middle) => crate::text!("To the middle line of the screen"),
        Motion::Screen(ScreenLine::Bottom(_)) => crate::text!("To the bottom line of the screen"),
        Motion::MatchingBracket => crate::text!("To the matching bracket"),
        Motion::Percent(_) => crate::text!("To that percentage of the file"),
        Motion::Paragraph(Forward) => crate::text!("To the end of the paragraph"),
        Motion::Paragraph(Backward) => crate::text!("Back to the start of the paragraph"),
        Motion::Sentence(Forward) => crate::text!("To the next sentence"),
        Motion::Sentence(Backward) => crate::text!("Back to the start of the sentence"),
        Motion::LineFirstNonBlank(Forward) => {
            crate::text!("Down to the first non-blank character of the line")
        }
        Motion::LineFirstNonBlank(Backward) => {
            crate::text!("Up to the first non-blank character of the line")
        }
        Motion::CurrentLineFirstNonBlank => {
            crate::text!("To the first non-blank character (a count goes down lines)")
        }
        Motion::LastNonBlank => crate::text!("Last non-blank character of the line"),
        Motion::Column => crate::text!("To the column given by the count"),
        Motion::Mark { jump, .. } => mark_text(jump),
        Motion::ScreenRowStart {
            first_non_blank: false,
        } => crate::text!("Start of the screen line"),
        Motion::ScreenRowStart {
            first_non_blank: true,
        } => crate::text!("First non-blank character of the screen line"),
        Motion::ScreenRowEnd => crate::text!("End of the screen line"),
        Motion::LineMiddle(_) => {
            crate::text!("Middle of the line (with a count, that percentage of its width)")
        }
        Motion::DiffChange(Forward) => crate::text!("Next change"),
        Motion::DiffChange(Backward) => crate::text!("Previous change"),
        Motion::Unclosed {
            open, direction, ..
        } => match (open, direction) {
            ('(', Backward) => crate::text!("Back to the enclosing ("),
            (_, Backward) => crate::text!("Back to the enclosing {"),
            ('(', Forward) => crate::text!("To the enclosing )"),
            (_, Forward) => crate::text!("To the enclosing }"),
        },
    }
}

const fn operator_text(operator: Operator) -> &'static str {
    match operator {
        Operator::Delete => crate::text!("Delete"),
        Operator::Yank => crate::text!("Copy (yank)"),
        Operator::Change => crate::text!("Change (delete, then type)"),
        Operator::Indent => crate::text!("Indent"),
        Operator::Outdent => crate::text!("Outdent"),
        Operator::Lowercase => crate::text!("Make lowercase"),
        Operator::Uppercase => crate::text!("Make uppercase"),
        Operator::ToggleCase => crate::text!("Swap case"),
        Operator::Rot13 => crate::text!("Shift letters by 13 (rot13)"),
        Operator::Format => crate::text!("Format the lines"),
        Operator::FormatKeepCursor => crate::text!("Format the lines and keep the cursor"),
        Operator::Comment => crate::text!("Comment or uncomment the lines"),
    }
}

const fn lead_text(lead: Lead) -> &'static str {
    match lead {
        Lead::G => crate::text!("More commands follow"),
        Lead::Z => crate::text!("Close the tab (the next key says how)"),
        Lead::Scroll => crate::text!("Scroll the cursor line (the next key says where)"),
        Lead::Bracket(Direction::Forward) => {
            crate::text!("Jump forward (the next key says to what)")
        }
        Lead::Bracket(Direction::Backward) => {
            crate::text!("Jump backward (the next key says to what)")
        }
        Lead::Leader => crate::text!("Run an app command (the next key says which)"),
    }
}

const fn char_text(command: CharCommand) -> &'static str {
    match command {
        CharCommand::Replace => {
            crate::text!(
                "Replace the character with the next one typed (every selected one in Visual)"
            )
        }
        CharCommand::Find(find) => find_text(find),
        CharCommand::SetMark => crate::text!("Set a mark here"),
        CharCommand::JumpMark(jump) => mark_text(jump),
        CharCommand::Record => crate::text!("Record a macro"),
        CharCommand::Play => {
            crate::text!("Play a macro (in Visual Line, once on each selected line)")
        }
        CharCommand::Register => crate::text!("Choose a register for the next command"),
    }
}

/// `f` `F` `t` `T`（`;` `,` で繰り返すときも同じ文）
const fn find_text(find: CharFind) -> &'static str {
    match (find.direction, find.stop) {
        (Direction::Forward, CharFindStop::On) => {
            crate::text!("Forward to a character on the line")
        }
        (Direction::Backward, CharFindStop::On) => crate::text!("Back to a character on the line"),
        (Direction::Forward, CharFindStop::Before) => {
            crate::text!("Forward to just before a character on the line")
        }
        (Direction::Backward, CharFindStop::Before) => {
            crate::text!("Back to just after a character on the line")
        }
    }
}

const fn mark_text(jump: MarkJump) -> &'static str {
    match jump {
        MarkJump::Line => crate::text!("Jump to the line of a mark"),
        MarkJump::Exact => crate::text!("Jump to the exact position of a mark"),
    }
}

const fn jump_text(direction: Direction) -> &'static str {
    match direction {
        Direction::Backward => crate::text!("Go back to an older place in the jump list"),
        Direction::Forward => crate::text!("Go forward to a newer place in the jump list"),
    }
}

const fn command_text(command: KeyCommand) -> &'static str {
    use Direction::{Backward, Forward};
    match command {
        KeyCommand::Insert(at) => insert_text(at),
        KeyCommand::ReplaceMode => crate::text!("Type over the text (Replace mode)"),
        KeyCommand::OpenLine(Forward) => crate::text!("Open a line below and insert"),
        KeyCommand::OpenLine(Backward) => crate::text!("Open a line above and insert"),
        KeyCommand::Visual(VisualKind::Char) => crate::text!("Select characters (Visual)"),
        KeyCommand::Visual(VisualKind::Line) => crate::text!("Select lines (Visual Line)"),
        KeyCommand::Visual(VisualKind::Block) => crate::text!("Select a block (Visual Block)"),
        KeyCommand::ForceMotion(VisualKind::Char) => crate::text!(
            "Make the operator work by characters (a characterwise motion switches inclusive / exclusive)"
        ),
        KeyCommand::ForceMotion(VisualKind::Line) => {
            crate::text!("Make the operator work by lines")
        }
        KeyCommand::ForceMotion(VisualKind::Block) => {
            crate::text!("Make the operator work on a block")
        }
        KeyCommand::SwapVisualEnds => crate::text!("Go to the other end of the selection"),
        KeyCommand::Reselect => crate::text!("Reselect the last selection"),
        KeyCommand::VisualLines { operator, block } => visual_lines_text(operator, block),
        KeyCommand::Operate(operator, motion) => operate_text(operator, motion),
        KeyCommand::OperateLines(Operator::Change) => crate::text!("Change the whole line"),
        KeyCommand::OperateLines(operator) => operator_text(operator),
        KeyCommand::ToggleCaseChar => {
            crate::text!("Swap the case of the character under the cursor")
        }
        KeyCommand::Join(super::Joining::Spaced) => {
            crate::text!("Join lines with a space (the selected lines in Visual)")
        }
        KeyCommand::Join(super::Joining::Raw) => crate::text!("Join lines without a space"),
        KeyCommand::RepeatSubstitute => crate::text!("Repeat the last replace on this line"),
        KeyCommand::Put(PutSide::After) => {
            crate::text!("Put after the cursor (over the selection in Visual)")
        }
        KeyCommand::Put(PutSide::Before) => {
            crate::text!("Put before the cursor (over the selection in Visual)")
        }
        KeyCommand::PutPast(PutSide::After) => {
            crate::text!("Put after the cursor and move past it (over the selection in Visual)")
        }
        KeyCommand::PutPast(PutSide::Before) => {
            crate::text!("Put before the cursor and move past it (over the selection in Visual)")
        }
        KeyCommand::Increment { sign, progressive } => increment_text(sign, progressive),
        KeyCommand::Undo => crate::text!("Undo"),
        KeyCommand::UndoLine => crate::text!("Undo all the changes on the last changed line"),
        KeyCommand::Redo => crate::text!("Redo"),
        KeyCommand::RepeatFind { reversed: false } => {
            crate::text!("Repeat the last character find")
        }
        KeyCommand::RepeatFind { reversed: true } => {
            crate::text!("Repeat the last character find, the other way")
        }
        KeyCommand::SearchAgain { .. }
        | KeyCommand::SearchWord(_)
        | KeyCommand::SearchWordPart(_)
        | KeyCommand::SelectMatch(_)
        | KeyCommand::SearchSelection(_) => search_text(command),
        KeyCommand::CommandLine(CommandLineKind::SearchForward) => crate::text!("Search forward"),
        KeyCommand::CommandLine(CommandLineKind::SearchBackward) => crate::text!("Search backward"),
        KeyCommand::CommandLine(CommandLineKind::Ex) => crate::text!("Type an Ex command"),
        KeyCommand::ToggleRecording => crate::text!("Record a macro (again to stop recording)"),
        KeyCommand::PlaceAtMatches
        | KeyCommand::ToggleCursor
        | KeyCommand::PlaceCursorsOnLines
        | KeyCommand::ClearCursors
        | KeyCommand::RestoreCursors
        | KeyCommand::StepCursor(_) => cursors_text(command),
        KeyCommand::ScrollPage { half, direction } => scroll_page_text(half, direction),
        KeyCommand::ScrollView(Forward) => crate::text!("Scroll the view down a line"),
        KeyCommand::ScrollView(Backward) => crate::text!("Scroll the view up a line"),
        KeyCommand::ScrollCursorTo(position) => scroll_cursor_text(position),
        KeyCommand::Jump(direction) => jump_text(direction),
        KeyCommand::Tab(tab) => tab_text(tab),
        KeyCommand::SaveAndClose => crate::text!("Save if changed and close tab"),
        KeyCommand::CloseWithoutSaving => crate::text!("Close tab without saving"),
        KeyCommand::LineStartOnly => {
            crate::text!("Only moves to the start of the line (an operator is dropped)")
        }
        KeyCommand::BlankLines(Forward) => {
            crate::text!("Add a blank line below (a count adds more)")
        }
        KeyCommand::BlankLines(Backward) => {
            crate::text!("Add a blank line above (a count adds more)")
        }
        KeyCommand::CharacterCode => {
            crate::text!("Show the code of the character under the cursor (decimal, hex, octal)")
        }
        KeyCommand::CharacterBytes => {
            crate::text!("Show the UTF-8 bytes of the character under the cursor")
        }
        KeyCommand::LabelJump => {
            crate::text!("Jump to a place on the screen: type its first characters, then its label")
        }
    }
}

/// `n` `N` `*` `#` `g*` `g#` `gn` `gN`（ほかのコマンドには文がない）
const fn search_text(command: KeyCommand) -> &'static str {
    use Direction::{Backward, Forward};
    match command {
        KeyCommand::SearchAgain { reversed: false } => crate::text!("Next search match"),
        KeyCommand::SearchAgain { reversed: true } => crate::text!("Previous search match"),
        KeyCommand::SearchWord(Forward) => {
            crate::text!("Search forward for the word under the cursor")
        }
        KeyCommand::SearchWord(Backward) => {
            crate::text!("Search backward for the word under the cursor")
        }
        KeyCommand::SearchWordPart(Forward) => {
            crate::text!("Search forward for the word under the cursor, also inside longer words")
        }
        KeyCommand::SearchWordPart(Backward) => {
            crate::text!("Search backward for the word under the cursor, also inside longer words")
        }
        KeyCommand::SelectMatch(Forward) => {
            crate::text!("Select the next match of the last search")
        }
        KeyCommand::SelectMatch(Backward) => {
            crate::text!("Select the previous match of the last search")
        }
        KeyCommand::SearchSelection(Forward) => {
            crate::text!("Search forward for the selected text")
        }
        KeyCommand::SearchSelection(Backward) => {
            crate::text!("Search backward for the selected text")
        }
        _ => "",
    }
}

/// `zq` `Q` `gQ` `Ctrl-L` `]C` `[C`（ほかのコマンドには文がない）
const fn cursors_text(command: KeyCommand) -> &'static str {
    match command {
        KeyCommand::PlaceAtMatches => crate::text!(
            "Place a cursor at every match of the search typed next: n N gn (the last search), * # (the word under the cursor)"
        ),
        KeyCommand::ToggleCursor => crate::text!(
            "Place a cursor at the cursor, or remove the one there (1Q only places, 2Q only removes). A change made at the cursor is made at each placed cursor too"
        ),
        KeyCommand::PlaceCursorsOnLines => {
            crate::text!("Place a cursor on each selected line, at the cursor's column")
        }
        KeyCommand::ClearCursors => {
            crate::text!("Remove the placed cursors and hide the search highlight")
        }
        KeyCommand::RestoreCursors => crate::text!(
            "Place again the cursors removed last, and go back to where the cursor was then"
        ),
        KeyCommand::StepCursor(Direction::Forward) => {
            crate::text!("Move the cursor to the next placed cursor")
        }
        KeyCommand::StepCursor(Direction::Backward) => {
            crate::text!("Move the cursor to the previous placed cursor")
        }
        _ => "",
    }
}

/// `gt` `gT` `]b` `[b` `]B` `[B`
const fn tab_text(tab: TabMove) -> &'static str {
    match tab {
        TabMove::Neighbor(Direction::Forward) => crate::text!("Next tab"),
        TabMove::Neighbor(Direction::Backward) => crate::text!("Previous tab"),
        TabMove::Cycle(Direction::Forward) => {
            crate::text!("Next tab (a count moves that many tabs)")
        }
        TabMove::Cycle(Direction::Backward) => {
            crate::text!("Previous tab (a count moves that many tabs)")
        }
        TabMove::End(Direction::Forward) => {
            crate::text!("Last tab (with a count, the tab of that number)")
        }
        TabMove::End(Direction::Backward) => {
            crate::text!("First tab (with a count, the tab of that number)")
        }
        TabMove::Alternate => {
            crate::text!("Tab you came from (Ctrl-6 too. With a count, the tab of that number)")
        }
    }
}

/// `Ctrl-A` `Ctrl-X`（`progressive` は Visual の `g Ctrl-A` `g Ctrl-X`）
const fn increment_text(sign: Sign, progressive: bool) -> &'static str {
    match (sign, progressive) {
        (Sign::Add, false) => crate::text!("Add to the number under the cursor"),
        (Sign::Subtract, false) => crate::text!("Subtract from the number under the cursor"),
        (Sign::Add, true) => crate::text!("Add more on each selected line (makes a sequence)"),
        (Sign::Subtract, true) => crate::text!("Subtract more on each selected line"),
    }
}

/// `Ctrl-D` `Ctrl-U`（`half`）と `Ctrl-F` `Ctrl-B`
const fn scroll_page_text(half: bool, direction: Direction) -> &'static str {
    match (half, direction) {
        (true, Direction::Forward) => crate::text!("Scroll down half a screen"),
        (true, Direction::Backward) => crate::text!("Scroll up half a screen"),
        (false, Direction::Forward) => crate::text!("Scroll down a screen"),
        (false, Direction::Backward) => crate::text!("Scroll up a screen"),
    }
}

const fn scroll_cursor_text(position: ScreenPosition) -> &'static str {
    match position {
        ScreenPosition::Top => crate::text!("Scroll the cursor line to the top"),
        ScreenPosition::Center => crate::text!("Scroll the cursor line to the center"),
        ScreenPosition::Bottom => crate::text!("Scroll the cursor line to the bottom"),
    }
}

const fn insert_text(at: InsertAt) -> &'static str {
    match at {
        InsertAt::Cursor => crate::text!("Insert before the cursor"),
        InsertAt::After => crate::text!("Insert after the cursor"),
        InsertAt::FirstNonBlank => crate::text!("Insert at the first non-blank character"),
        InsertAt::LineEnd => crate::text!("Insert at the end of the line"),
        InsertAt::LineStart => crate::text!("Insert at the very start of the line"),
        InsertAt::LastInsert => crate::text!("Insert where you last stopped typing"),
    }
}

/// Visual の大文字の `X` `D` `Y` `C` `S` `R`（表にない組み合わせは、オペレータの説明）
const fn visual_lines_text(operator: Operator, block: BlockReach) -> &'static str {
    match (operator, block) {
        (Operator::Delete, BlockReach::AsIs) => {
            crate::text!("Delete the selected lines (a block: just the block)")
        }
        (Operator::Yank, BlockReach::AsIs) => {
            crate::text!("Copy the selected lines (a block: just the block)")
        }
        (Operator::Delete, BlockReach::ToLineEnd) => {
            crate::text!("Delete the selected lines (a block: to the end of the line)")
        }
        (Operator::Change, BlockReach::ToLineEnd) => {
            crate::text!("Change the selected lines (a block: to the end of the line)")
        }
        (Operator::Change, BlockReach::WholeLines) => crate::text!("Change the selected lines"),
        (operator, _) => operator_text(operator),
    }
}

/// モーションにオペレータを当てるコマンド（`s` `Y` `D` `C`。表にない組み合わせは、オペレータの説明）
const fn operate_text(operator: Operator, motion: Motion) -> &'static str {
    match (operator, motion) {
        (Operator::Delete, Motion::Right) => {
            crate::text!("Delete the character under the cursor (the selection in Visual)")
        }
        (Operator::Delete, Motion::Left) => crate::text!("Delete the character before the cursor"),
        (Operator::Change, Motion::Right) => {
            crate::text!("Change the character under the cursor (the selection in Visual)")
        }
        (Operator::Yank, Motion::LineEnd) => crate::text!("Copy to the end of the line"),
        (Operator::Delete, Motion::LineEnd) => crate::text!("Delete to the end of the line"),
        (Operator::Change, Motion::LineEnd) => crate::text!("Change to the end of the line"),
        (operator, _) => operator_text(operator),
    }
}
