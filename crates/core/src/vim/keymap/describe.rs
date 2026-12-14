//! 割り当て先が何をするかの説明（キーガイドとキーの一覧が出す）。
//!
//! 割り当て先の enum を `_` なしで網羅するので、変種を足したら説明を書かないとコンパイルが通らない。
//! 文は短い英語の命令形で、キーの名前を入れない
//! （割り当てを替えても嘘にならないように）。Normal と Visual で意味が違うものは、1 文に両方を書く。

use crate::pattern::Direction;
use crate::vim::effect::{CommandLineKind, ScreenPosition};

use super::{
    BlockReach, Bound, CharCommand, CharFind, CharFindStop, InsertAt, KeyCommand, Lead, MarkJump,
    Motion, Operator, PutSide, Scope, ScreenLine, Sign, TabMove, VisualKind,
};

/// 割り当て先が何をするか（英語）。キーガイドとキーの一覧の両方がこれを出す
#[must_use]
pub const fn describe(bound: Bound) -> &'static str {
    match bound {
        Bound::Motion(motion) => motion_text(motion),
        Bound::Operator(operator) => operator_text(operator),
        Bound::Lead(lead) => lead_text(lead),
        Bound::Char(command) => char_text(command),
        Bound::TextObject(Scope::Inner) => "Inside a text object",
        Bound::TextObject(Scope::Around) => "Around a text object",
        Bound::Command(command) => command_text(command),
        // キーガイドとキーの一覧は、コマンドの名前（`LeaderCommand::label`）を出す
        Bound::App(_) => "Run an app command",
    }
}

const fn motion_text(motion: Motion) -> &'static str {
    use Direction::{Backward, Forward};
    match motion {
        Motion::Left => "Left",
        Motion::Right => "Right",
        Motion::Up => "Up",
        Motion::Down => "Down",
        Motion::ScreenRow(Forward) => "Down one display row",
        Motion::ScreenRow(Backward) => "Up one display row",
        Motion::WordForward { big: false } => "To the next word",
        Motion::WordForward { big: true } => "To the next WORD",
        Motion::WordBackward { big: false } => "Back to the start of the word",
        Motion::WordBackward { big: true } => "Back to the start of the WORD",
        Motion::WordEnd { big: false } => "To the end of the word",
        Motion::WordEnd { big: true } => "To the end of the WORD",
        Motion::WordEndBackward { big: false } => "Back to the end of the previous word",
        Motion::WordEndBackward { big: true } => "Back to the end of the previous WORD",
        Motion::LineStart => "To the start of the line",
        Motion::FirstNonBlank => "To the first non-blank character of the line",
        Motion::LineEnd => "To the end of the line",
        Motion::FirstLine(_) => "Go to the first line",
        Motion::LastLine(_) => "Go to the last line (with a count, that line)",
        Motion::FindChar { find, .. } => find_text(find),
        Motion::Screen(ScreenLine::Top(_)) => "To the top line of the screen",
        Motion::Screen(ScreenLine::Middle) => "To the middle line of the screen",
        Motion::Screen(ScreenLine::Bottom(_)) => "To the bottom line of the screen",
        Motion::MatchingBracket => "To the matching bracket",
        Motion::Percent(_) => "To that percentage of the file",
        Motion::Paragraph(Forward) => "To the end of the paragraph",
        Motion::Paragraph(Backward) => "Back to the start of the paragraph",
        Motion::Sentence(Forward) => "To the next sentence",
        Motion::Sentence(Backward) => "Back to the start of the sentence",
        Motion::LineFirstNonBlank(Forward) => "Down to the first non-blank character of the line",
        Motion::LineFirstNonBlank(Backward) => "Up to the first non-blank character of the line",
        Motion::CurrentLineFirstNonBlank => {
            "To the first non-blank character (a count goes down lines)"
        }
        Motion::LastNonBlank => "Last non-blank character of the line",
        Motion::Column => "To the column given by the count",
        Motion::Mark { jump, .. } => mark_text(jump),
        Motion::ScreenRowStart {
            first_non_blank: false,
        } => "Start of the screen line",
        Motion::ScreenRowStart {
            first_non_blank: true,
        } => "First non-blank character of the screen line",
        Motion::ScreenRowEnd => "End of the screen line",
        Motion::LineMiddle(_) => "Middle of the line (with a count, that percentage of its width)",
        Motion::DiffChange(Forward) => "Next change",
        Motion::DiffChange(Backward) => "Previous change",
        Motion::Unclosed {
            open, direction, ..
        } => match (open, direction) {
            ('(', Backward) => "Back to the enclosing (",
            (_, Backward) => "Back to the enclosing {",
            ('(', Forward) => "To the enclosing )",
            (_, Forward) => "To the enclosing }",
        },
    }
}

const fn operator_text(operator: Operator) -> &'static str {
    match operator {
        Operator::Delete => "Delete",
        Operator::Yank => "Copy (yank)",
        Operator::Change => "Change (delete, then type)",
        Operator::Indent => "Indent",
        Operator::Outdent => "Outdent",
        Operator::Lowercase => "Make lowercase",
        Operator::Uppercase => "Make uppercase",
        Operator::ToggleCase => "Swap case",
        Operator::Rot13 => "Shift letters by 13 (rot13)",
        Operator::Format => "Format the lines",
        Operator::FormatKeepCursor => "Format the lines and keep the cursor",
        Operator::Comment => "Comment or uncomment the lines",
    }
}

const fn lead_text(lead: Lead) -> &'static str {
    match lead {
        Lead::G => "More commands follow",
        Lead::Z => "Close the tab (the next key says how)",
        Lead::Scroll => "Scroll the cursor line (the next key says where)",
        Lead::Bracket(Direction::Forward) => "Jump forward (the next key says to what)",
        Lead::Bracket(Direction::Backward) => "Jump backward (the next key says to what)",
        Lead::Leader => "Run an app command (the next key says which)",
    }
}

const fn char_text(command: CharCommand) -> &'static str {
    match command {
        CharCommand::Replace => {
            "Replace the character with the next one typed (every selected one in Visual)"
        }
        CharCommand::Find(find) => find_text(find),
        CharCommand::SetMark => "Set a mark here",
        CharCommand::JumpMark(jump) => mark_text(jump),
        CharCommand::Record => "Record a macro",
        CharCommand::Play => "Play a macro (in Visual Line, once on each selected line)",
        CharCommand::Register => "Choose a register for the next command",
    }
}

/// `f` `F` `t` `T`（`;` `,` で繰り返すときも同じ文）
const fn find_text(find: CharFind) -> &'static str {
    match (find.direction, find.stop) {
        (Direction::Forward, CharFindStop::On) => "Forward to a character on the line",
        (Direction::Backward, CharFindStop::On) => "Back to a character on the line",
        (Direction::Forward, CharFindStop::Before) => {
            "Forward to just before a character on the line"
        }
        (Direction::Backward, CharFindStop::Before) => "Back to just after a character on the line",
    }
}

const fn mark_text(jump: MarkJump) -> &'static str {
    match jump {
        MarkJump::Line => "Jump to the line of a mark",
        MarkJump::Exact => "Jump to the exact position of a mark",
    }
}

const fn jump_text(direction: Direction) -> &'static str {
    match direction {
        Direction::Backward => "Go back to an older place in the jump list",
        Direction::Forward => "Go forward to a newer place in the jump list",
    }
}

const fn command_text(command: KeyCommand) -> &'static str {
    use Direction::{Backward, Forward};
    match command {
        KeyCommand::Insert(at) => insert_text(at),
        KeyCommand::ReplaceMode => "Type over the text (Replace mode)",
        KeyCommand::OpenLine(Forward) => "Open a line below and insert",
        KeyCommand::OpenLine(Backward) => "Open a line above and insert",
        KeyCommand::Visual(VisualKind::Char) => "Select characters (Visual)",
        KeyCommand::Visual(VisualKind::Line) => "Select lines (Visual Line)",
        KeyCommand::Visual(VisualKind::Block) => "Select a block (Visual Block)",
        KeyCommand::ForceMotion(VisualKind::Char) => {
            "Make the operator work by characters (a characterwise motion switches inclusive / exclusive)"
        }
        KeyCommand::ForceMotion(VisualKind::Line) => "Make the operator work by lines",
        KeyCommand::ForceMotion(VisualKind::Block) => "Make the operator work on a block",
        KeyCommand::SwapVisualEnds => "Go to the other end of the selection",
        KeyCommand::Reselect => "Reselect the last selection",
        KeyCommand::VisualLines { operator, block } => visual_lines_text(operator, block),
        KeyCommand::Operate(operator, motion) => operate_text(operator, motion),
        KeyCommand::OperateLines(Operator::Change) => "Change the whole line",
        KeyCommand::OperateLines(operator) => operator_text(operator),
        KeyCommand::ToggleCaseChar => "Swap the case of the character under the cursor",
        KeyCommand::Join(super::Joining::Spaced) => {
            "Join lines with a space (the selected lines in Visual)"
        }
        KeyCommand::Join(super::Joining::Raw) => "Join lines without a space",
        KeyCommand::RepeatSubstitute => "Repeat the last replace on this line",
        KeyCommand::Put(PutSide::After) => "Put after the cursor (over the selection in Visual)",
        KeyCommand::Put(PutSide::Before) => "Put before the cursor (over the selection in Visual)",
        KeyCommand::PutPast(PutSide::After) => {
            "Put after the cursor and move past it (over the selection in Visual)"
        }
        KeyCommand::PutPast(PutSide::Before) => {
            "Put before the cursor and move past it (over the selection in Visual)"
        }
        KeyCommand::Increment { sign, progressive } => increment_text(sign, progressive),
        KeyCommand::Undo => "Undo",
        KeyCommand::UndoLine => "Undo all the changes on the last changed line",
        KeyCommand::Redo => "Redo",
        KeyCommand::RepeatFind { reversed: false } => "Repeat the last character find",
        KeyCommand::RepeatFind { reversed: true } => {
            "Repeat the last character find, the other way"
        }
        KeyCommand::SearchAgain { .. }
        | KeyCommand::SearchWord(_)
        | KeyCommand::SearchWordPart(_)
        | KeyCommand::SelectMatch(_)
        | KeyCommand::SearchSelection(_) => search_text(command),
        KeyCommand::CommandLine(CommandLineKind::SearchForward) => "Search forward",
        KeyCommand::CommandLine(CommandLineKind::SearchBackward) => "Search backward",
        KeyCommand::CommandLine(CommandLineKind::Ex) => "Type an Ex command",
        KeyCommand::ToggleRecording => "Record a macro (again to stop recording)",
        KeyCommand::NoHighlight => "Clear search highlight",
        KeyCommand::ScrollPage { half, direction } => scroll_page_text(half, direction),
        KeyCommand::ScrollView(Forward) => "Scroll the view down a line",
        KeyCommand::ScrollView(Backward) => "Scroll the view up a line",
        KeyCommand::ScrollCursorTo(position) => scroll_cursor_text(position),
        KeyCommand::Jump(direction) => jump_text(direction),
        KeyCommand::Tab(tab) => tab_text(tab),
        KeyCommand::SaveAndClose => "Save if changed and close tab",
        KeyCommand::CloseWithoutSaving => "Close tab without saving",
        KeyCommand::LineStartOnly => "Only moves to the start of the line (an operator is dropped)",
        KeyCommand::BlankLines(Forward) => "Add a blank line below (a count adds more)",
        KeyCommand::BlankLines(Backward) => "Add a blank line above (a count adds more)",
        KeyCommand::CharacterCode => {
            "Show the code of the character under the cursor (decimal, hex, octal)"
        }
        KeyCommand::CharacterBytes => "Show the UTF-8 bytes of the character under the cursor",
    }
}

/// `n` `N` `*` `#` `g*` `g#` `gn` `gN`（ほかのコマンドには文がない）
const fn search_text(command: KeyCommand) -> &'static str {
    use Direction::{Backward, Forward};
    match command {
        KeyCommand::SearchAgain { reversed: false } => "Next search match",
        KeyCommand::SearchAgain { reversed: true } => "Previous search match",
        KeyCommand::SearchWord(Forward) => "Search forward for the word under the cursor",
        KeyCommand::SearchWord(Backward) => "Search backward for the word under the cursor",
        KeyCommand::SearchWordPart(Forward) => {
            "Search forward for the word under the cursor, also inside longer words"
        }
        KeyCommand::SearchWordPart(Backward) => {
            "Search backward for the word under the cursor, also inside longer words"
        }
        KeyCommand::SelectMatch(Forward) => "Select the next match of the last search",
        KeyCommand::SelectMatch(Backward) => "Select the previous match of the last search",
        KeyCommand::SearchSelection(Forward) => "Search forward for the selected text",
        KeyCommand::SearchSelection(Backward) => "Search backward for the selected text",
        _ => "",
    }
}

/// `gt` `gT` `]b` `[b` `]B` `[B`
const fn tab_text(tab: TabMove) -> &'static str {
    match tab {
        TabMove::Neighbor(Direction::Forward) => "Next tab",
        TabMove::Neighbor(Direction::Backward) => "Previous tab",
        TabMove::Cycle(Direction::Forward) => "Next tab (a count moves that many tabs)",
        TabMove::Cycle(Direction::Backward) => "Previous tab (a count moves that many tabs)",
        TabMove::End(Direction::Forward) => "Last tab (with a count, the tab of that number)",
        TabMove::End(Direction::Backward) => "First tab (with a count, the tab of that number)",
        TabMove::Alternate => {
            "Tab you came from (Ctrl-6 too. With a count, the tab of that number)"
        }
    }
}

/// `Ctrl-A` `Ctrl-X`（`progressive` は Visual の `g Ctrl-A` `g Ctrl-X`）
const fn increment_text(sign: Sign, progressive: bool) -> &'static str {
    match (sign, progressive) {
        (Sign::Add, false) => "Add to the number under the cursor",
        (Sign::Subtract, false) => "Subtract from the number under the cursor",
        (Sign::Add, true) => "Add more on each selected line (makes a sequence)",
        (Sign::Subtract, true) => "Subtract more on each selected line",
    }
}

/// `Ctrl-D` `Ctrl-U`（`half`）と `Ctrl-F` `Ctrl-B`
const fn scroll_page_text(half: bool, direction: Direction) -> &'static str {
    match (half, direction) {
        (true, Direction::Forward) => "Scroll down half a screen",
        (true, Direction::Backward) => "Scroll up half a screen",
        (false, Direction::Forward) => "Scroll down a screen",
        (false, Direction::Backward) => "Scroll up a screen",
    }
}

const fn scroll_cursor_text(position: ScreenPosition) -> &'static str {
    match position {
        ScreenPosition::Top => "Scroll the cursor line to the top",
        ScreenPosition::Center => "Scroll the cursor line to the center",
        ScreenPosition::Bottom => "Scroll the cursor line to the bottom",
    }
}

const fn insert_text(at: InsertAt) -> &'static str {
    match at {
        InsertAt::Cursor => "Insert before the cursor",
        InsertAt::After => "Insert after the cursor",
        InsertAt::FirstNonBlank => "Insert at the first non-blank character",
        InsertAt::LineEnd => "Insert at the end of the line",
        InsertAt::LineStart => "Insert at the very start of the line",
        InsertAt::LastInsert => "Insert where you last stopped typing",
    }
}

/// Visual の大文字の `X` `D` `Y` `C` `S` `R`（表にない組み合わせは、オペレータの説明）
const fn visual_lines_text(operator: Operator, block: BlockReach) -> &'static str {
    match (operator, block) {
        (Operator::Delete, BlockReach::AsIs) => {
            "Delete the selected lines (a block: just the block)"
        }
        (Operator::Yank, BlockReach::AsIs) => "Copy the selected lines (a block: just the block)",
        (Operator::Delete, BlockReach::ToLineEnd) => {
            "Delete the selected lines (a block: to the end of the line)"
        }
        (Operator::Change, BlockReach::ToLineEnd) => {
            "Change the selected lines (a block: to the end of the line)"
        }
        (Operator::Change, BlockReach::WholeLines) => "Change the selected lines",
        (operator, _) => operator_text(operator),
    }
}

/// モーションにオペレータを当てるコマンド（`s` `Y` `D` `C`。表にない組み合わせは、オペレータの説明）
const fn operate_text(operator: Operator, motion: Motion) -> &'static str {
    match (operator, motion) {
        (Operator::Delete, Motion::Right) => {
            "Delete the character under the cursor (the selection in Visual)"
        }
        (Operator::Delete, Motion::Left) => "Delete the character before the cursor",
        (Operator::Change, Motion::Right) => {
            "Change the character under the cursor (the selection in Visual)"
        }
        (Operator::Yank, Motion::LineEnd) => "Copy to the end of the line",
        (Operator::Delete, Motion::LineEnd) => "Delete to the end of the line",
        (Operator::Change, Motion::LineEnd) => "Change to the end of the line",
        (operator, _) => operator_text(operator),
    }
}
