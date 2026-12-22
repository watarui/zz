//! コマンドライン（`/` `?` `:`）: 開く・打つ・確定する・閉じる。
//!
//! 打つ処理の経路は 2 つで、どちらもここの関数に合流する。キーで打つ経路（[`keyed`]）は、`press` に来たキーを
//! 読む（マクロ・`.`・テストも）。入力欄で打つ経路（[`changed`]・[`submitted`]・[`cancelled`]）は、呼ぶ側の
//! 入力欄（検索バー・パレット）が、打った文字列と読み方を渡す。どの関数も Vim とテキストを読むだけで、`Step` を
//! 返す。
//!
//! 確定した `/` `?` は、ここで探して動く（待っているオペレータがあれば、見つけた所までに当てる）。確定した `:` は
//! [`ex`] で読んで当て、`":` に覚える。

use std::iter::once;

use unicode_segmentation::UnicodeSegmentation as _;

use super::command::{Command, CommandKind, CommandLineKind, Count, Operator};
use super::ex::{self as ex_command, Scene, Within};
use super::machine::CommandLineInput;
use super::notice::Notice;
use super::search::{Pattern, find, search_reach, split_search};
use super::state::{
    CommandLine, Highlight, LastChange, LastSearch, Mode, SearchReading, Vim, Visual,
};
use super::step::{Failed, Place, Queued, Remember, Step};
use super::text::{CursorEnd, VimText};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::pattern::Direction;
use crate::text::RopeText;

impl CommandLineKind {
    /// 検索の向き（`:` なら `None`）
    pub(super) const fn direction(self) -> Option<Direction> {
        match self {
            Self::SearchForward => Some(Direction::Forward),
            Self::SearchBackward => Some(Direction::Backward),
            Self::Ex => None,
        }
    }
}

/// `/` `?` `:` を開く（`command` は開いたコマンド。待っているオペレータも込み）。Visual から開いた `:` は `'<,'>`
/// を、回数付きの `:`（`3:`）は `.,.+2` を入れて開く（Neovim と同じ）。Visual から開いた `:` は、`'<` `'>` の
/// ために選択を覚える
pub(super) fn open(
    vim: &Vim,
    command: Command,
    kind: CommandLineKind,
    text: &VimText<'_, RopeText>,
) -> Step {
    let mut step = Step::stay(vim);
    let visual = vim.visual();
    let line = match kind {
        CommandLineKind::SearchForward | CommandLineKind::SearchBackward => CommandLine::Search {
            opened: command,
            text: String::new(),
            reading: SearchReading::VIM,
            visual,
            found: None,
        },
        CommandLineKind::Ex => {
            step.remember
                .extend(vim.left_visual(text).map(Remember::Visual));
            CommandLine::Ex {
                text: prefilled(command.count, visual),
                count: command.count,
                visual,
            }
        }
    };
    step.mode = Mode::CommandLine(line);
    step
}

/// `:` を開いたときに入れておく文字列: Visual からなら `'<,'>`（回数は使わない。Neovim と同じ）、回数 `count` を
/// 付けたなら今の行から回数分の行（`1:` は `.`、`3:` は `.,.+2`）
fn prefilled(count: Option<Count>, visual: Option<Visual>) -> String {
    match (visual, count.map(Count::get)) {
        (Some(_), _) => "'<,'>".to_string(),
        (None, Some(1)) => ".".to_string(),
        (None, Some(count)) => format!(".,.+{}", count - 1),
        (None, None) => String::new(),
    }
}

/// キーで打つ経路: コマンドラインのキーを 1 つ当てる。文字は足し、BS と `Ctrl-H` は 1 文字消し（空なら閉じる）、
/// `Ctrl-W` は前の語を消し、`Ctrl-U` は全部消し、Enter は確定し、Esc は閉じる。ほかのキーは `None`（呼ぶ側に
/// 任せる）
pub(super) fn keyed(vim: &Vim, line: &CommandLine, key: KeyInput, text: &RopeText) -> Option<Step> {
    let typed = line.text();
    let reading = reading_of(line);
    let edited = match (key.key, key.modifier) {
        (Key::Enter, Modifier::None) => {
            return Some(submitted(vim, line, typed, reading, key.at, text));
        }
        (Key::Escape, Modifier::None) => return Some(cancelled(vim, line, text)),
        (Key::Backspace, Modifier::None) | (Key::Char('h'), Modifier::Control) => {
            let mut graphemes = typed.grapheme_indices(true);
            let Some((last, _)) = graphemes.next_back() else {
                return Some(cancelled(vim, line, text));
            };
            typed[..last].to_string()
        }
        (Key::Char('w'), Modifier::Control) => erase_word(typed).to_string(),
        (Key::Char('u'), Modifier::Control) => String::new(),
        (Key::Char(ch), Modifier::None) => format!("{typed}{ch}"),
        _ => return None,
    };
    Some(changed(vim, line, &edited, reading, text))
}

/// `Ctrl-W`: 後ろの空白と、その前の語（語の文字の並びか、空白でも語の文字でもない文字の並び）を消した残り
fn erase_word(typed: &str) -> &str {
    let trimmed = typed.trim_end();
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let Some(last) = trimmed.chars().next_back() else {
        return trimmed;
    };
    let word = is_word(last);
    trimmed.trim_end_matches(|ch: char| !ch.is_whitespace() && is_word(ch) == word)
}

/// 開いている `/` `?` の読み方（`:` は Vim の読み方）
pub(super) const fn reading_of(line: &CommandLine) -> SearchReading {
    match line {
        CommandLine::Search { reading, .. } => *reading,
        CommandLine::Ex { .. } => SearchReading::VIM,
    }
}

/// 入力欄から渡された文字列のうち読む所: 最初の行（貼り付けた改行の後ろは読まない）
fn first_line(input: &str) -> &str {
    input.split(['\n', '\r']).next().unwrap_or_default()
}

/// 打った文字列が `input` になった。`/` `?` なら、カーソルから回数分探して、見つけた範囲を持つ（打っている途中の
/// 検索。オフセットは当てず、知らせも出さない）。パターンは `reading` で読む
pub(super) fn changed(
    vim: &Vim,
    line: &CommandLine,
    input: &str,
    reading: SearchReading,
    text: &RopeText,
) -> Step {
    let input = first_line(input);
    let mut step = Step::stay(vim);
    step.mode = Mode::CommandLine(match line {
        CommandLine::Search { opened, visual, .. } => {
            let found = line.kind().direction().and_then(|direction| {
                let (pattern, _) = split_search(input, direction);
                if pattern.is_empty() {
                    return None;
                }
                let pattern = Pattern::new(pattern, reading, vim.memory.case).ok()?;
                let count = opened.count.map_or(1, Count::get);
                find(&VimText::new(text), &pattern, vim.cursor, count, direction)
            });
            CommandLine::Search {
                opened: *opened,
                text: input.to_string(),
                reading,
                visual: *visual,
                found,
            }
        }
        CommandLine::Ex { count, visual, .. } => CommandLine::Ex {
            text: input.to_string(),
            count: *count,
            visual: *visual,
        },
    });
    step
}

/// 閉じる（Esc・空のコマンドラインでの BS）。Visual から開いた `/` `?` は Visual に戻る。Visual から開いた `:` は、
/// 確定したときと同じく Normal に戻り、選択の始まり（行単位なら起点の行の頭と動く側の端の前の方、矩形なら左上の
/// 角）に置く（Neovim は Visual の `:` をオペレータとして扱うので、`:` を打った時点で Visual を抜けている）。保つ列は
/// 選択の始まりから決め直す（Neovim と同じ）
pub(super) fn cancelled(vim: &Vim, line: &CommandLine, text: &RopeText) -> Step {
    let mut step = Step::stay(vim);
    let (mode, at) = closed(vim, line, &VimText::new(text));
    step.mode = mode;
    step.place = Place::At(at);
    if from_visual(line) {
        step.column = None;
    }
    step
}

/// Visual から開いた `:` か
const fn from_visual(line: &CommandLine) -> bool {
    matches!(
        line,
        CommandLine::Ex {
            visual: Some(_),
            ..
        }
    )
}

/// 閉じたあとのモードとカーソル
fn closed(vim: &Vim, line: &CommandLine, text: &VimText<'_, RopeText>) -> (Mode, usize) {
    match line {
        CommandLine::Search { visual, .. } => {
            (visual.map_or(Mode::Normal, Mode::Visual), vim.cursor)
        }
        CommandLine::Ex {
            visual: Some(visual),
            ..
        } => (Mode::Normal, vim.selected(text, *visual).start),
        CommandLine::Ex { visual: None, .. } => (Mode::Normal, vim.cursor),
    }
}

/// 確定した（`at` は確定したキーの時刻）。`/` `?` は探して動き、`:` は [`ex`] に渡す
pub(super) fn submitted(
    vim: &Vim,
    line: &CommandLine,
    input: &str,
    reading: SearchReading,
    at: Millis,
    text: &RopeText,
) -> Step {
    let input = first_line(input);
    let vim_text = VimText::new(text);
    match line {
        CommandLine::Search { opened, visual, .. } => {
            let mut step = Step::stay(vim);
            step.mode = visual.map_or(Mode::Normal, Mode::Visual);
            searched(vim, *opened, input, reading, at, &vim_text, step)
        }
        CommandLine::Ex { .. } => {
            let (mode, cursor) = closed(vim, line, &vim_text);
            // Visual から開いたなら、選択の始まりへ動く前の端の保つ列を渡す。Neovim は選択の始まりへ動くときに保つ
            // 列を決め直す印を立て、値は端の列のまま残す。範囲だけの `:` や `:m` `:d` はその値の列へ動き、そのあとの
            // 保つ列は着いた所から決め直す。保つ列を変えないコマンド（`:y` など）のあとも、決め直す
            let column = from_visual(line).then(|| vim.kept_column(&vim_text));
            let closed = Vim {
                mode,
                cursor,
                column: column.or(vim.column),
                ..vim.clone()
            };
            let mut step = ex(&closed, input, Within::Typed, text);
            if column.is_some() && step.column == column {
                step.column = None;
            }
            // 空の `:` は覚えない（Neovim と同じ）。読めなかったものと、読み取り専用で断ったものも覚える
            if !input.trim().is_empty() {
                step.remember.push(Remember::Ex(input.into()));
            }
            step
        }
    }
}

/// Ex コマンドの文字列 `input` を、今のテキストで読んで当てる（確定した `:` と、`:g` の中の Ex と `@:`）。`vim` は
/// Normal で、`:` を確定したなら、閉じたあとの Vim（Visual から開いたなら選択の始まりにいる）。読めなければ、
/// そのわけを知らせて失敗する。当てたあとは Normal
pub(super) fn ex(vim: &Vim, input: &str, within: Within, text: &RopeText) -> Step {
    let scene = Scene::of(vim, &VimText::new(text));
    match ex_command::parse(input, &scene) {
        Ok(command) => ex_command::apply(vim, command, within, text),
        Err(notice) => {
            let mut step = Step {
                mode: Mode::Normal,
                ..Step::failed(vim)
            };
            step.notify(notice);
            step
        }
    }
}

/// 確定した `/` `?`: 打ったパターンとオフセットを読んで直前の検索にし（強調も出す）、カーソルから回数分探して
/// 見つけた所へ動く。待っているオペレータがあれば、見つけた所までに当てる（オフセットが行なら行単位、`e` なら最後の
/// 文字を含み、ほかは含まない）。パターンが空なら直前の検索のパターンで探し、区切りも打たなければ前のオフセットの
/// まま（`/<CR>`。`//<CR>` はオフセットを外す）。見つからなければ失敗する（E486）。
///
/// `.` のために、オペレータのあとの検索は、開いたコマンドと、打った文字のキーと Enter を覚える（`c` は打つモードの
/// 記録の頭に足し、抜けるときに覚える）。Visual の中の検索も、選択を作り直すものとして同じように覚える。
/// `step` は閉じたモードにしてある
fn searched(
    vim: &Vim,
    opened: Command,
    input: &str,
    reading: SearchReading,
    at: Millis,
    text: &VimText<'_, RopeText>,
    mut step: Step,
) -> Step {
    let fail = |mut step: Step, notice: Notice| {
        step.notify(notice);
        step.result = Err(Failed);
        step
    };
    let CommandKind::CommandLine(kind, operator) = opened.kind else {
        step.result = Err(Failed);
        return step;
    };
    let Some(direction) = kind.direction() else {
        step.result = Err(Failed);
        return step;
    };
    let (typed, offset) = split_search(input, direction);
    let (pattern, offset) = if typed.is_empty() {
        let Some(last) = &vim.memory.last_search else {
            return fail(step, Notice::NoPreviousPattern);
        };
        let offset = if input.is_empty() {
            last.offset
        } else {
            offset
        };
        (last.pattern.clone(), offset)
    } else {
        match Pattern::new(typed, reading, vim.memory.case) {
            Ok(pattern) => (pattern, offset),
            Err(notice) => return fail(step, notice),
        }
    };
    step.remember.push(Remember::Search(LastSearch {
        pattern: pattern.clone(),
        direction,
        offset,
        highlight: Highlight::Shown,
    }));
    // Visual なら行末の改行の上にも置ける
    let end = match (operator, &step.mode) {
        (None, Mode::Visual(_)) => CursorEnd::Newline,
        _ => CursorEnd::LastChar,
    };
    let count = opened.count.map_or(1, Count::get);
    let reach = match search_reach(text, &pattern, vim.cursor, direction, count, offset, end) {
        Ok(reach) => reach,
        Err(notice) => return fail(step, notice),
    };
    let keys = typed_keys(input, at);
    let Some(pending) = operator else {
        // 元の所へ戻った検索は、Neovim も打ち直さない
        if matches!(step.mode, Mode::Visual(_)) && reach.to != vim.cursor {
            let keys = keys.into_iter().map(Queued::Key);
            step.remember.push(Remember::Reselect(
                once(Queued::Command(opened)).chain(keys).collect(),
            ));
        }
        step.place = Place::At(reach.to);
        step.column = None;
        step.remember.extend(vim.jumped(text, vim.cursor, reach.to));
        return step;
    };
    let mut step = vim.operate_to(pending, opened, reach, text, step);
    match pending.operator {
        Operator::Change if matches!(step.mode, Mode::Typing(_)) => {
            step.remember.extend(keys.into_iter().map(Remember::Key));
        }
        Operator::Yank | Operator::Change => {}
        _ if step.result.is_ok() => step.remember.push(Remember::Change(LastChange {
            command: opened,
            visual: None,
            keys,
        })),
        _ => {}
    }
    step
}

/// 確定した文字列を打ち直すキー: 文字のキーの列と Enter（時刻は `at`）
fn typed_keys(input: &str, at: Millis) -> Vec<KeyInput> {
    input
        .chars()
        .map(Key::Char)
        .chain(once(Key::Enter))
        .map(|key| KeyInput::plain(key, at))
        .collect()
}

/// 入力欄で打ったコマンドラインを、マクロの記録に足すキー（`line` は渡される前のコマンドライン）: 確定は、開いた
/// ときに入れておいた文字列の後ろに打った文字のキーの列と Enter（入れておいた文字列を消したり書き換えたりしたなら、
/// `Ctrl-U` で消してから全部を打つ）。取り消しは Esc。打っている途中は足さない（キーで打つ経路の BS は記録に残り、
/// 入力欄の経路では残らない。結果は同じ）
pub(super) fn recorded_keys(
    line: &CommandLine,
    input: &CommandLineInput,
    at: Millis,
) -> Vec<KeyInput> {
    match input {
        CommandLineInput::Changed { .. } => Vec::new(),
        CommandLineInput::Cancelled => vec![KeyInput::plain(Key::Escape, at)],
        CommandLineInput::Submitted { text, .. } => {
            let text = first_line(text);
            let initial = match line {
                CommandLine::Search { .. } => String::new(),
                CommandLine::Ex { count, visual, .. } => prefilled(*count, *visual),
            };
            if let Some(rest) = text.strip_prefix(initial.as_str()) {
                typed_keys(rest, at)
            } else {
                let clear = KeyInput {
                    modifier: Modifier::Control,
                    ..KeyInput::plain(Key::Char('u'), at)
                };
                once(clear).chain(typed_keys(text, at)).collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_w_erases_the_word_before_the_cursor() {
        assert_eq!(erase_word("foo bar"), "foo ");
        assert_eq!(erase_word("foo bar  "), "foo ");
        assert_eq!(erase_word("s/a/b"), "s/a/");
        assert_eq!(erase_word("s/a/"), "s/a");
        assert_eq!(erase_word("日本語"), "");
        assert_eq!(erase_word(""), "");
    }

    #[test]
    fn a_counted_colon_opens_with_the_lines_from_the_cursor() {
        assert_eq!(prefilled(None, None), "");
        assert_eq!(prefilled(Count::new(1), None), ".");
        assert_eq!(prefilled(Count::new(3), None), ".,.+2");
    }

    #[test]
    fn only_the_first_line_of_a_pasted_text_is_read() {
        assert_eq!(first_line("foo\nbar"), "foo");
        assert_eq!(first_line("foo\r\nbar"), "foo");
        assert_eq!(first_line(""), "");
    }
}
