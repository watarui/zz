//! 割り当て先が何をするかの説明（キーガイドとキーの一覧が出す）。
//!
//! 割り当て先の enum を `_` なしで網羅するので、変種を足したら説明を書かないとコンパイルが通らない。
//! 文は短い英語の命令形で、キーの名前を入れない（割り当てを替えても嘘にならないように）。Normal と Visual で
//! 意味が違うものは、1 文に両方を書く。

use crate::pattern::Direction;

use super::{Bound, CharCommand, Lead};
use crate::next::command::{
    BlockReach, CharFind, CharFindStop, CommandKind, CommandLineKind, InsertAt, Joining, MarkJump,
    Motion, Operation, Operator, PageSize, Pair, PutCursor, PutSide, Scope, ScreenLine,
    ScreenPosition, Scroll, Sequence, Sign, SwapEnds, TabMove, Target, VisualKind, Way, WordKind,
    WordMatch,
};

/// 割り当て先が何をするか（英語）
#[must_use]
pub const fn describe(bound: Bound) -> &'static str {
    match bound {
        Bound::Motion(motion) => motion_text(motion),
        Bound::Operator(operator) => operator_text(operator),
        Bound::Lead(lead) => lead_text(lead),
        Bound::Wait(command) => char_text(command),
        Bound::Object(Scope::Inner) => "Inside a text object",
        Bound::Object(Scope::Around) => "Around a text object",
        Bound::Force(VisualKind::Char) => {
            "Make the operator work by characters (a characterwise motion switches inclusive / exclusive)"
        }
        Bound::Force(VisualKind::Line) => "Make the operator work by lines",
        Bound::Force(VisualKind::Block) => "Make the operator work on a block",
        Bound::Command(command) => command_text(command),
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
        Motion::WordForward(WordKind::Word) => "To the next word",
        Motion::WordForward(WordKind::BigWord) => "To the next WORD",
        Motion::WordBackward(WordKind::Word) => "Back to the start of the word",
        Motion::WordBackward(WordKind::BigWord) => "Back to the start of the WORD",
        Motion::WordEnd(WordKind::Word) => "To the end of the word",
        Motion::WordEnd(WordKind::BigWord) => "To the end of the WORD",
        Motion::WordEndBackward(WordKind::Word) => "Back to the end of the previous word",
        Motion::WordEndBackward(WordKind::BigWord) => "Back to the end of the previous WORD",
        Motion::LineStart => "To the start of the line",
        Motion::FirstNonBlank => "To the first non-blank character of the line",
        Motion::LineEnd => "To the end of the line",
        Motion::FirstLine => "Go to the first line (with a count, that line)",
        Motion::LastLine => "Go to the last line (with a count, that line)",
        Motion::FindChar { find, .. } => find_text(find),
        Motion::RepeatFind(Way::Same) => "Repeat the last character find",
        Motion::RepeatFind(Way::Reversed) => "Repeat the last character find, the other way",
        Motion::ScreenLine(ScreenLine::Top) => "To the top line of the screen",
        Motion::ScreenLine(ScreenLine::Middle) => "To the middle line of the screen",
        Motion::ScreenLine(ScreenLine::Bottom) => "To the bottom line of the screen",
        Motion::MatchingBracket => {
            "To the matching bracket (with a count, that percentage of the file)"
        }
        Motion::Paragraph(Forward) => "To the end of the paragraph",
        Motion::Paragraph(Backward) => "Back to the start of the paragraph",
        Motion::LineFirstNonBlank(Forward) => "Down to the first non-blank character of the line",
        Motion::LineFirstNonBlank(Backward) => "Up to the first non-blank character of the line",
        Motion::CurrentLineFirstNonBlank => {
            "To the first non-blank character (a count goes down lines)"
        }
        Motion::LastNonBlank => "Last non-blank character of the line",
        Motion::Column => "To the column given by the count",
        Motion::Mark { jump, .. } => mark_text(jump),
        Motion::DiffChange(Forward) => "Next change",
        Motion::DiffChange(Backward) => "Previous change",
        Motion::ScreenRowStart => "Start of the screen line",
        Motion::ScreenRowFirstNonBlank => "First non-blank character of the screen line",
        Motion::ScreenRowEnd => "End of the screen line",
        Motion::LineMiddle => "Middle of the line (with a count, that percentage of its width)",
        Motion::Unclosed {
            pair: Pair::Paren,
            direction: Backward,
        } => "Back to the enclosing (",
        Motion::Unclosed {
            direction: Backward,
            ..
        } => "Back to the enclosing {",
        Motion::Unclosed {
            pair: Pair::Paren,
            direction: Forward,
        } => "To the enclosing )",
        Motion::Unclosed {
            direction: Forward, ..
        } => "To the enclosing }",
        Motion::SearchAgain(Way::Same) => "Next search match",
        Motion::SearchAgain(Way::Reversed) => "Previous search match",
        Motion::SearchWord {
            direction: Forward,
            word: WordMatch::Whole,
        } => "Search forward for the word under the cursor",
        Motion::SearchWord {
            direction: Backward,
            word: WordMatch::Whole,
        } => "Search backward for the word under the cursor",
        Motion::SearchWord {
            direction: Forward,
            word: WordMatch::Part,
        } => "Search forward for the word under the cursor, also inside longer words",
        Motion::SearchWord {
            direction: Backward,
            word: WordMatch::Part,
        } => "Search backward for the word under the cursor, also inside longer words",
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
        CharCommand::Record => "Record a macro (again to stop recording)",
        CharCommand::Play => "Play a macro (in Visual Line, once on each selected line)",
        CharCommand::Register => "Choose a register for the next command",
    }
}

/// `f` `F` `t` `T`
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

const fn command_text(command: CommandKind) -> &'static str {
    use Direction::{Backward, Forward};
    match command {
        CommandKind::Move(motion) => motion_text(motion),
        CommandKind::Operate(operation) => operate_text(operation),
        CommandKind::SelectObject(_) => "Select a text object",
        CommandKind::Put(put) => match (put.side, put.cursor) {
            (PutSide::After, PutCursor::OnText) => {
                "Put after the cursor (over the selection in Visual)"
            }
            (PutSide::Before, PutCursor::OnText) => {
                "Put before the cursor (over the selection in Visual)"
            }
            (PutSide::After, PutCursor::PastText) => {
                "Put after the cursor and move past it (over the selection in Visual)"
            }
            (PutSide::Before, PutCursor::PastText) => {
                "Put before the cursor and move past it (over the selection in Visual)"
            }
        },
        CommandKind::ReplaceChar(_) => "Replace the character",
        CommandKind::ToggleCaseChar => "Swap the case of the character under the cursor",
        CommandKind::Join(Joining::Spaced) => {
            "Join lines with a space (the selected lines in Visual)"
        }
        CommandKind::Join(Joining::Raw) => "Join lines without a space",
        CommandKind::Increment(increment) => match (increment.sign, increment.sequence) {
            (Sign::Add, Sequence::Same) => "Add to the number under the cursor",
            (Sign::Subtract, Sequence::Same) => "Subtract from the number under the cursor",
            (Sign::Add, Sequence::Growing) => "Add more on each selected line (makes a sequence)",
            (Sign::Subtract, Sequence::Growing) => "Subtract more on each selected line",
        },
        CommandKind::RepeatSubstitute => "Repeat the last replace on this line",
        CommandKind::BlankLines(Forward) => "Add a blank line below (a count adds more)",
        CommandKind::BlankLines(Backward) => "Add a blank line above (a count adds more)",
        CommandKind::Insert(at) => insert_text(at),
        CommandKind::BlockInsert(_) => "Insert on every line of the block",
        CommandKind::OpenLine(Forward) => "Open a line below and insert",
        CommandKind::OpenLine(Backward) => "Open a line above and insert",
        CommandKind::ReplaceMode => "Type over the text (Replace mode)",
        CommandKind::Visual(VisualKind::Char) => "Select characters (Visual)",
        CommandKind::Visual(VisualKind::Line) => "Select lines (Visual Line)",
        CommandKind::Visual(VisualKind::Block) => "Select a block (Visual Block)",
        CommandKind::Reselect => "Reselect the last selection",
        CommandKind::SwapEnds(SwapEnds::Opposite) => "Go to the other end of the selection",
        CommandKind::SwapEnds(SwapEnds::SameLine) => {
            "Go to the other end of the block on the same line"
        }
        CommandKind::SelectMatch(Forward) => "Select the next match of the last search",
        CommandKind::SelectMatch(Backward) => "Select the previous match of the last search",
        CommandKind::SearchSelection(Forward) => "Search forward for the selected text",
        CommandKind::SearchSelection(Backward) => "Search backward for the selected text",
        CommandKind::CommandLine(CommandLineKind::SearchForward, _) => "Search forward",
        CommandKind::CommandLine(CommandLineKind::SearchBackward, _) => "Search backward",
        CommandKind::CommandLine(CommandLineKind::Ex, _) => "Type an Ex command",
        CommandKind::Repeat => "Repeat the last change",
        CommandKind::Undo => "Undo",
        CommandKind::Redo => "Redo",
        CommandKind::Record(_) => "Record a macro",
        CommandKind::StopRecording => "Stop recording the macro",
        CommandKind::Play(_) => "Play a macro",
        CommandKind::SetMark(_) => "Set a mark here",
        CommandKind::Jump(Backward) => "Go back to an older place in the jump list",
        CommandKind::Jump(Forward) => "Go forward to a newer place in the jump list",
        CommandKind::Scroll(scroll) => scroll_text(scroll),
        CommandKind::NoHighlight => "Clear search highlight",
        CommandKind::Tab(tab) => tab_text(tab),
        CommandKind::SaveAndClose => "Save if changed and close tab",
        CommandKind::CloseWithoutSaving => "Close tab without saving",
        CommandKind::CharacterCode => {
            "Show the code of the character under the cursor (decimal, hex, octal)"
        }
        CommandKind::CharacterBytes => "Show the UTF-8 bytes of the character under the cursor",
        // キーガイドとキーの一覧は、コマンドの名前（`LeaderCommand::label`）を出す
        CommandKind::App(_) => "Run an app command",
    }
}

const fn scroll_text(scroll: Scroll) -> &'static str {
    match scroll {
        Scroll::Page {
            size: PageSize::Half,
            direction: Direction::Forward,
        } => "Scroll down half a screen",
        Scroll::Page {
            size: PageSize::Half,
            direction: Direction::Backward,
        } => "Scroll up half a screen",
        Scroll::Page {
            size: PageSize::Full,
            direction: Direction::Forward,
        } => "Scroll down a screen",
        Scroll::Page {
            size: PageSize::Full,
            direction: Direction::Backward,
        } => "Scroll up a screen",
        Scroll::Lines(Direction::Forward) => "Scroll the view down a line",
        Scroll::Lines(Direction::Backward) => "Scroll the view up a line",
        Scroll::CursorTo(ScreenPosition::Top) => "Scroll the cursor line to the top",
        Scroll::CursorTo(ScreenPosition::Center) => "Scroll the cursor line to the center",
        Scroll::CursorTo(ScreenPosition::Bottom) => "Scroll the cursor line to the bottom",
    }
}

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

/// オペレータを決まった範囲に当てるキー（表にない組み合わせは、オペレータの説明）
const fn operate_text(operation: Operation) -> &'static str {
    match (operation.operator, operation.target) {
        (Operator::Delete, Target::Motion(Motion::Right)) => {
            "Delete the character under the cursor"
        }
        (Operator::Delete, Target::Motion(Motion::Left)) => {
            "Delete the character before the cursor"
        }
        (Operator::Change, Target::Motion(Motion::Right)) => {
            "Change the character under the cursor"
        }
        (Operator::Change, Target::Lines) => "Change the whole line",
        (Operator::Yank, Target::Motion(Motion::LineEnd)) => "Copy to the end of the line",
        (Operator::Delete, Target::Motion(Motion::LineEnd)) => "Delete to the end of the line",
        (Operator::Change, Target::Motion(Motion::LineEnd)) => "Change to the end of the line",
        (Operator::Delete, Target::Selection) => "Delete the selection",
        (Operator::Change, Target::Selection) => "Change the selection",
        (Operator::Delete, Target::SelectedLines(BlockReach::AsIs)) => {
            "Delete the selected lines (a block: just the block)"
        }
        (Operator::Yank, Target::SelectedLines(BlockReach::AsIs)) => {
            "Copy the selected lines (a block: just the block)"
        }
        (Operator::Delete, Target::SelectedLines(BlockReach::ToLineEnd)) => {
            "Delete the selected lines (a block: to the end of the line)"
        }
        (Operator::Change, Target::SelectedLines(BlockReach::ToLineEnd)) => {
            "Change the selected lines (a block: to the end of the line)"
        }
        (Operator::Change, Target::SelectedLines(BlockReach::WholeLines)) => {
            "Change the selected lines"
        }
        (operator, _) => operator_text(operator),
    }
}
