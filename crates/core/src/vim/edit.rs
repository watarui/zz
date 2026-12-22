//! 貼り付けと短い編集（`p` `P` `gp` `gP`・`r`・`~`・`J` `gJ`・`Ctrl-A` `Ctrl-X`・`]<Space>` `[<Space>`）。
//!
//! どの関数も Vim とテキストを読むだけで、結果を [`Step`] で返す。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::command::{
    Command, Count, Increment, Joining, Put, PutCursor, PutSide, RegisterName, Sequence, Sign,
};
use super::mark::Mark;
use super::notice::Notice;
use super::number;
use super::register::{Register, RegisterKind, RegisterOne, RegisterSource, Removal};
use super::span::Span;
use super::state::{Mode, Rejoin, Resume, Vim, Visual};
use super::step::{Failed, Place, Remember, Step};
use super::text::block::Block;
use super::text::case::{Case, convert_case};
use super::text::comment::{ends_in_comment, leader_to_remove};
use super::text::{DisplayColumn, VimText};
use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::pattern::Direction;
use crate::text::{Edit, RopeText};

/// 行をつないだ文字列と、最後につないだ所（行頭からのバイト数。カーソルを置く）。
///
/// `Spaced` なら、つなぐ行の行頭の空白は消し、空白 1 つでつなぐ。ただし、つなぐ行かここまでつないだものが空、
/// 前の行が空白で終わる、次の行が `)` で始まるときは空白を入れない（前の行が空白だけなら、その前の行の終わりは
/// 見ない。Neovim の `do_join` の `endcurr1`）。前の行がコメントの中で終わるなら、つなぐ行の頭のコメントの記号を
/// 消す（Neovim の既定の `formatoptions` の `j`。`Spaced` なら記号の後ろの空白も）
pub(super) fn join(
    first: String,
    rest: impl IntoIterator<Item = String>,
    joining: Joining,
) -> (String, usize) {
    let mut previous_in_comment = ends_in_comment(&first);
    let mut previous_end = first.chars().next_back();
    let mut result = first;
    let mut join_point = 0;
    for line in rest {
        let leader = if previous_in_comment {
            leader_to_remove(&line, joining == Joining::Spaced)
        } else {
            0
        };
        previous_in_comment = ends_in_comment(&line);
        let line = line.get(leader..).unwrap_or_default();
        if joining == Joining::Raw {
            join_point = result.len();
            result.push_str(line);
            continue;
        }
        let content = line.trim_start_matches([' ', '\t']);
        let needs_space = !content.is_empty()
            && !result.is_empty()
            && !matches!(previous_end, Some(' ' | '\t'))
            && !content.starts_with(')');
        previous_end = content.chars().next_back();
        join_point = result.len();
        if needs_space {
            result.push(' ');
        }
        result.push_str(content);
    }
    (result, join_point)
}

/// 行 `first` から `last` までを、つないだ文字列 `joined` に置き換える編集（`J` `:j`）。つないだものが空で、最後の
/// 行が改行で終わる空の行なら、`first` より後ろの行を改行ごと消す編集にする（同じテキストになる）。行頭から次の
/// 行頭までを空にする編集は、行を追うときに `dd` と同じく頭の行を消したとみるので、残る行が `first` だと分かる
/// ようにする（Neovim と同じく、印と `:g` の行は `first` に残る）
pub(super) fn join_edit(
    text: &VimText<'_, RopeText>,
    first: usize,
    last: usize,
    joined: String,
) -> Edit {
    let last_line = text.line_range_with_newline(last);
    if joined.is_empty() && last_line.len() == 1 {
        return Edit::new(text.line_range(first + 1).start..last_line.end, "");
    }
    Edit::new(text.lines_content(first, last), joined)
}

/// 回数に向きの符号を付ける
fn signed(count: usize, sign: Sign) -> i64 {
    let count = i64::try_from(count).unwrap_or(i64::MAX);
    match sign {
        Sign::Add => count,
        Sign::Subtract => -count,
    }
}

/// 文字列の見た目の幅（タブは `column` 列目から数える）
fn display_width(text: &str, column: usize, tab_width: TabWidth) -> usize {
    text.graphemes(true).fold(0, |width, grapheme| {
        width + grapheme_cells(grapheme, column + width, tab_width)
    })
}

/// 矩形のレジスタを、見た目の列 `column` から貼る形
struct BlockPaste<'a> {
    /// レジスタの行ごとの文字列
    pieces: Vec<&'a str>,
    column: usize,
    /// いちばん広い行の見た目の幅（後ろに文字が続く行は、この幅まで空白で埋める）
    width: usize,
    /// くり返す回数
    times: usize,
    tab_width: TabWidth,
}

impl<'a> BlockPaste<'a> {
    fn new(content: &'a str, column: usize, times: usize, tab_width: TabWidth) -> Self {
        let pieces: Vec<&str> = content.split('\n').collect();
        let width = pieces
            .iter()
            .map(|piece| display_width(piece, column, tab_width))
            .max()
            .unwrap_or(0);
        Self {
            pieces,
            column,
            width,
            times,
            tab_width,
        }
    }

    /// 1 行を貼る文字列: 矩形の幅まで空白で埋めて、回数分くり返す。後ろに文字が続かないなら、最後の 1 つは埋めない
    /// （レジスタの文字列の後ろの空白は残す。Neovim と同じ）
    fn row(&self, piece: &str, follows: bool) -> String {
        let own = display_width(piece, self.column, self.tab_width);
        let padded = format!("{piece}{}", " ".repeat(self.width.saturating_sub(own)));
        if follows {
            return padded.repeat(self.times);
        }
        let mut all = padded.repeat(self.times.saturating_sub(1));
        all.push_str(piece);
        all
    }

    /// 行 `pieces` を、`line` 行から下の行の見た目の列に入れる編集（後ろに文字が続く行は矩形の幅まで空白で埋め、
    /// 短い行は左を空白で埋め、足りない行は足す）
    fn edits(&self, text: &VimText<'_, RopeText>, pieces: &[&str], line: usize) -> Vec<Edit> {
        let (column, tab_width) = (self.column, self.tab_width);
        let mut edits = Vec::new();
        let mut appended = String::new();
        for (index, piece) in pieces.iter().enumerate() {
            let target = line + index;
            if target > text.last_line() {
                appended.push('\n');
                appended.push_str(&" ".repeat(column));
                appended.push_str(&self.row(piece, false));
                continue;
            }
            let at = text.display_offset(target, DisplayColumn::At(column), tab_width);
            let reached = text.display_column(at, tab_width);
            let line_end = text.line_range(target).end;
            let mut inserted = " ".repeat(column.saturating_sub(reached));
            inserted.push_str(&self.row(piece, at < line_end));
            edits.push(Edit::new(at..at, inserted));
        }
        if !appended.is_empty() {
            let end = text.line_range(text.last_line()).end;
            // 最後の行の行末に入れた行があれば、足す行はその後ろにつなぐ（同じ位置の 2 つの編集にしない）
            match edits.last_mut() {
                Some(edit) if edit.range == (end..end) => edit.text.push_str(&appended),
                _ => edits.push(Edit::new(end..end, appended)),
            }
        }
        edits
    }
}

/// 消す編集（`edits`。行ごとに 1 つ）に、矩形のレジスタ `paste` の中身を上から行ごとに入れる（矩形の左の列に
/// 届かない短い行は、左を空白で埋める）。余った行は、消す行 `rows` の下の行の、左の列に入れる。貼ったあとのカーソル
/// （左上の角。`gp` `gP` は最後の行の、貼ったものの後ろ）を返す。消す編集がなければ `None`
fn fill_block_rows(
    text: &VimText<'_, RopeText>,
    rows: Range<usize>,
    edits: &mut Vec<Edit>,
    paste: &BlockPaste<'_>,
    cursor: PutCursor,
) -> Option<Place> {
    let corner = edits.first().map(|edit| edit.range.start);
    let pieces = &paste.pieces;
    let (inside, below) = pieces.split_at(pieces.len().min(edits.len()));
    for (edit, piece) in edits.iter_mut().zip(inside) {
        let start = edit.range.start;
        let line_end = text.line_range(text.line(start)).end;
        let row = paste.row(piece, edit.range.end < line_end);
        // 左の列に届かない短い行は、範囲が行末の空の範囲になる
        let missing = if start == line_end {
            let reached = text.display_column(start, paste.tab_width);
            paste.column.saturating_sub(reached)
        } else {
            0
        };
        edit.text = format!("{}{row}", " ".repeat(missing));
    }
    let mut below = paste.edits(text, below, rows.end);
    // 最後の行の行末に入れた行があれば、足す行はその後ろにつなぐ（同じ位置の 2 つの編集にしない）
    if let (Some(last), Some(next)) = (edits.last_mut(), below.first())
        && last.range == next.range
    {
        last.text.push_str(&next.text);
        below.remove(0);
    }
    edits.extend(below);
    match cursor {
        PutCursor::OnText => corner.map(Place::At),
        PutCursor::PastText => Some(Place::Column {
            line: rows.start + pieces.len().saturating_sub(1),
            column: DisplayColumn::At(paste.column + paste.width * paste.times),
        }),
    }
}

/// 矩形を消す編集（`edits`。矩形の行ごとに 1 つ）に、上の行から順に `lines` を入れる。矩形の左の列 `left` に
/// 届かない短い行には入れない。入れた最初の位置を返す
fn fill_block(
    text: &VimText<'_, RopeText>,
    left: usize,
    edits: &mut [Edit],
    lines: &[&str],
    tab_width: TabWidth,
) -> Option<usize> {
    let mut first = None;
    for (edit, line) in edits.iter_mut().zip(lines) {
        let start = edit.range.start;
        if edit.range.is_empty() && text.display_column(start, tab_width) < left {
            continue;
        }
        first.get_or_insert(start);
        edit.text = (*line).to_string();
    }
    first
}

/// 行単位のレジスタの中身 `content`（どの行も改行で終わる）を、行 `line` の上（`Before`）か下に入れる編集と、
/// 入れた最初の行。改行で終わらない最後の行の下なら、終わりの改行を前に回す
fn put_lines(
    text: &VimText<'_, RopeText>,
    line: usize,
    side: PutSide,
    mut content: String,
) -> (Edit, usize) {
    let range = text.line_range_with_newline(line);
    match side {
        PutSide::Before => (Edit::new(range.start..range.start, content), line),
        PutSide::After => {
            if range.end == text.line_range(line).end {
                content.pop();
                content.insert(0, '\n');
            }
            (Edit::new(range.end..range.end, content), line + 1)
        }
    }
}

impl Vim {
    /// 貼るレジスタの中身。`"_` は何も貼らない（`None`）。空なら E353 を知らせて失敗、zz が持たないレジスタは
    /// E354。`"%` はファイルの名前、`".` は最後に入れた文字列、`"/` は直前の検索のパターン（zz が読む書き方のまま）。
    /// `":` は、まだ貼らずに失敗にする
    fn register_to_put(
        &self,
        name: Option<RegisterName>,
        step: &mut Step,
    ) -> Result<Option<Register>, Failed> {
        match name {
            Some(RegisterName::BlackHole) => Ok(None),
            Some(RegisterName::ReadOnly('%')) => match &self.settings.file_name {
                Some(file) => Ok(Some(Register {
                    text: file.clone(),
                    kind: RegisterKind::Charwise,
                })),
                None => Err(Failed),
            },
            Some(RegisterName::ReadOnly('.')) if !self.memory.last_inserted.is_empty() => {
                Ok(Some(Register {
                    text: self.memory.last_inserted.clone(),
                    kind: RegisterKind::Charwise,
                }))
            }
            Some(RegisterName::ReadOnly('.')) => {
                step.notify(Notice::NothingInRegister('.'));
                Err(Failed)
            }
            Some(RegisterName::ReadOnly(':')) => {
                if let Some(last) = &self.memory.last_ex {
                    Ok(Some(Register {
                        text: last.as_str().to_string(),
                        kind: RegisterKind::Charwise,
                    }))
                } else {
                    step.notify(Notice::NoPreviousCommandLine);
                    Err(Failed)
                }
            }
            Some(RegisterName::ReadOnly('/')) => {
                if let Some(last) = &self.memory.last_search {
                    Ok(Some(Register {
                        text: last.pattern.source().to_string(),
                        kind: RegisterKind::Charwise,
                    }))
                } else {
                    step.notify(Notice::NothingInRegister('/'));
                    Err(Failed)
                }
            }
            Some(RegisterName::ReadOnly(_)) => Err(Failed),
            Some(RegisterName::Unsupported(ch)) => {
                step.notify(Notice::InvalidRegister(ch));
                Err(Failed)
            }
            _ => {
                if let Some(register) = self.memory.registers.get(name) {
                    return Ok(Some(register.clone()));
                }
                let key = name.map_or('"', RegisterName::key);
                step.notify(Notice::NothingInRegister(key));
                Err(Failed)
            }
        }
    }

    /// `p` `P` `gp` `gP`: レジスタの中身を回数分貼る。Visual なら選択と入れ替える
    pub(super) fn put(&self, put: Put, command: Command, text: &VimText<'_, RopeText>) -> Step {
        let mut step = Step::stay(self);
        let register = match self.register_to_put(command.register, &mut step) {
            Ok(Some(register)) => register,
            Ok(None) => {
                step.leave_visual(self, text);
                return step;
            }
            Err(Failed) => {
                step.result = Err(Failed);
                return step;
            }
        };
        let times = command.count.map_or(1, Count::get);
        step.column = None;
        if let Mode::Visual(visual) = self.mode {
            self.put_over(visual, &register, put, times, text, &mut step);
            return step;
        }
        let cursor = self.cursor;
        let line = text.line(cursor);
        let tab_width = self.settings.tab_width;
        let (edits, place) = match register.kind {
            RegisterKind::Blockwise => {
                let column = match put.side {
                    PutSide::After if !text.line_range(line).is_empty() => {
                        text.display_column(text.next(cursor), tab_width)
                    }
                    _ => text.display_column(cursor, tab_width),
                };
                let paste = BlockPaste::new(&register.text, column, times, tab_width);
                let edits = paste.edits(text, &paste.pieces, line);
                // カーソルは左上の角（`gp` `gP` は最後の行の、貼ったものの後ろ）
                let place = match put.cursor {
                    PutCursor::OnText => Place::Column {
                        line,
                        column: DisplayColumn::At(column),
                    },
                    PutCursor::PastText => Place::Column {
                        line: line + register.text.matches('\n').count(),
                        column: DisplayColumn::At(column + paste.width * times),
                    },
                };
                (edits, place)
            }
            RegisterKind::Linewise => {
                let content = register.text.repeat(times);
                let lines = content.matches('\n').count();
                let (edit, first) = put_lines(text, line, put.side, content);
                let place = match put.cursor {
                    PutCursor::OnText => Place::FirstNonBlank { line: first },
                    PutCursor::PastText => Place::LineStart {
                        line: first + lines,
                    },
                };
                (vec![edit], place)
            }
            RegisterKind::Charwise => {
                let content = register.text.repeat(times);
                let at = match put.side {
                    PutSide::After if !text.line_range(line).is_empty() => text.next(cursor),
                    _ => cursor,
                };
                let end = at + content.len();
                // 複数行なら貼った頭の文字へ、1 行なら貼った最後の文字へ（Vim と同じ）。`Ctrl-O` から貼ったら、
                // 1 行は貼ったものの後ろへ（そこから打ち続ける）。`".` は、Neovim が打つモードで打ち直して抜ける
                // ので、どちらでも最後の文字へ。空なら動かない
                let typed = command.register == Some(RegisterName::ReadOnly('.'));
                let place = match put.cursor {
                    _ if content.is_empty() => Place::At(cursor),
                    PutCursor::OnText if typed && content.ends_with('\n') => Place::At(end),
                    PutCursor::OnText if typed => Place::Before(end),
                    PutCursor::OnText if content.contains('\n') => Place::At(at),
                    PutCursor::OnText if self.paused() => Place::At(end),
                    PutCursor::OnText => Place::Before(end),
                    PutCursor::PastText => Place::At(end),
                };
                // 行末に貼ったら、行末に入り直す（Normal のカーソルは最後の文字の上に置き直すので、入り直す所で
                // 行末を覚える）
                if !typed
                    && at == text.line_range(line).end
                    && !content.is_empty()
                    && !content.contains('\n')
                {
                    self.rejoin_at_line_end(line, &mut step);
                }
                (vec![Edit::new(at..at, content)], place)
            }
        };
        step.edit(text, edits, place);
        step
    }

    /// Visual の `p` `P`: 選択をレジスタの中身と入れ替える。`P` 以外は、選択から消したものを名前のないレジスタに
    /// 入れる（`"a` で貼っても名前を付けずに消す。Neovim と同じ）。レジスタと選択の一方だけが行単位なら、改行を
    /// 足して行の区切りを合わせる。矩形の選択と、文字の選択に矩形のレジスタを貼るときは、消してから `P` と同じく
    /// 貼る
    fn put_over(
        &self,
        visual: Visual,
        register: &Register,
        put: Put,
        times: usize,
        text: &VimText<'_, RopeText>,
        step: &mut Step,
    ) {
        let tab_width = self.settings.tab_width;
        let span = self.selected(text, visual).span;
        // 消すものがなければ（文字単位で何も選んでいない・空の行 1 行だけの矩形）、レジスタは変えない
        let removes = match &span {
            Span::Chars(range) => !range.is_empty(),
            Span::Lines { first, last } => !text.lines_range(*first, *last).is_empty(),
            Span::Block(block) => {
                !(block.lines.len() == 1 && text.line_range(block.first()).is_empty())
            }
        };
        if swaps(put) && removes {
            let taken = span.register(text, tab_width);
            let removal = Removal::of(taken.kind, &taken.text, RegisterOne::Lines);
            step.store(None, taken, RegisterSource::Delete(removal));
        }
        let (range, lines) = match &span {
            Span::Chars(range) => (range.clone(), false),
            Span::Lines { first, last } => (text.lines_range(*first, *last), true),
            Span::Block(block) => {
                return self.put_over_block(block, register, put, times, text, step);
            }
        };
        // 文字の選択に矩形のレジスタを貼るなら、選択を消したところに矩形として貼る（2 行目からは、選択の最後の行の
        // 下の行。消して行がつながるので、そこからつながった行の下）
        if register.kind == RegisterKind::Blockwise && !lines {
            let rows = text.line(range.start)..text.line(range.end) + 1;
            let left = text.display_column(range.start, tab_width);
            let paste = BlockPaste::new(&register.text, left, times, tab_width);
            let mut edits = vec![Edit::new(range.clone(), "")];
            let place = fill_block_rows(text, rows, &mut edits, &paste, put.cursor)
                .unwrap_or(Place::At(range.start));
            step.leave_visual(self, text);
            step.edit(text, edits, place);
            return;
        }
        let linewise_register = register.kind == RegisterKind::Linewise;
        let mut replacement = register.text.repeat(times);
        if linewise_register && !lines {
            replacement.insert(0, '\n');
        } else if !linewise_register && lines {
            replacement.push('\n');
        }
        // 改行で終わらない最後の行を選んでいたら、終わりの改行は足さない
        let open_end =
            matches!(span, Span::Lines { last, .. } if text.line_range(last).end == range.end);
        if open_end && replacement.ends_with('\n') {
            replacement.pop();
        }
        let start = range.start;
        let end = start + replacement.len();
        let first_line = text.line(start);
        let place = match put.cursor {
            // 空の文字列を貼ったら、消したところに残る
            _ if replacement.is_empty() => Place::At(start),
            // 行として貼ったら、貼った最初の行の最初の空白でない文字へ
            PutCursor::OnText if linewise_register || lines => Place::FirstNonBlank {
                line: first_line + usize::from(!lines),
            },
            PutCursor::OnText if replacement.contains('\n') => Place::At(start),
            PutCursor::OnText => Place::Before(end),
            // 行として貼ったら、貼った最後の行の次の行の頭へ
            PutCursor::PastText if linewise_register || lines => Place::LineStart {
                line: first_line
                    + replacement.matches('\n').count()
                    + usize::from(!replacement.ends_with('\n')),
            },
            PutCursor::PastText => Place::At(end),
        };
        step.leave_visual(self, text);
        step.edit(text, vec![Edit::new(range, replacement)], place);
    }

    /// 矩形の選択への `p` `P`: 矩形を消して、そこに貼る（Neovim と同じ）。1 行の文字単位のレジスタはどの行にも
    /// 同じものを、矩形のレジスタは行ごとの文字列を入れる（選択より多い行は下の行の同じ列に入れ、少なければ残りの
    /// 行は消すだけ）。矩形の左の列に届かない短い行には、文字単位のレジスタは入れず、矩形のレジスタは左を空白で
    /// 埋めて入れる。行単位のレジスタは、`P` なら矩形の上
    /// （矩形が最初の行の行末まで届き、その前に文字が残るなら、最初の行の下）、`p` なら下に貼る。複数行の文字単位の
    /// レジスタは、左上の角に貼る
    fn put_over_block(
        &self,
        block: &Block,
        register: &Register,
        put: Put,
        times: usize,
        text: &VimText<'_, RopeText>,
        step: &mut Step,
    ) {
        let tab_width = self.settings.tab_width;
        let ranges = block.ranges(text, tab_width);
        let content = register.text.repeat(times);
        let (first, last) = (block.first(), block.lines.end.saturating_sub(1));
        let start = ranges.first().map_or(self.cursor, |range| range.start);
        let mut edits: Vec<Edit> = ranges
            .iter()
            .map(|range| Edit::new(range.clone(), ""))
            .collect();
        let place = match register.kind {
            RegisterKind::Linewise => {
                let lines = content.matches('\n').count();
                // 矩形が最初の行の行末まで届き、その前に文字が残るなら、`P` でも最初の行の下に貼る（Neovim は、
                // 消したあとのカーソルが消した所より前に寄ると後ろへ貼る）
                let first_line = text.line_range(first);
                let at_line_end = ranges.first().is_some_and(|range| {
                    range.end == first_line.end && range.start > first_line.start
                });
                let (edit, top) = match put.side {
                    PutSide::Before if at_line_end => {
                        put_lines(text, first, PutSide::After, content)
                    }
                    PutSide::Before => put_lines(text, first, PutSide::Before, content),
                    PutSide::After => put_lines(text, last, PutSide::After, content),
                };
                edits.push(edit);
                match put.cursor {
                    PutCursor::OnText => Place::FirstNonBlank { line: top },
                    PutCursor::PastText => Place::LineStart { line: top + lines },
                }
            }
            RegisterKind::Charwise if content.contains('\n') => {
                let end = start + content.len();
                if let Some(edit) = edits.first_mut() {
                    edit.text = content;
                }
                match put.cursor {
                    PutCursor::OnText => Place::At(start),
                    PutCursor::PastText => Place::At(end),
                }
            }
            RegisterKind::Charwise => {
                let lines = vec![content.as_str(); ranges.len()];
                let at =
                    fill_block(text, block.left, &mut edits, &lines, tab_width).unwrap_or(start);
                match put.cursor {
                    _ if content.is_empty() => Place::At(at),
                    PutCursor::OnText => Place::Before(at + content.len()),
                    PutCursor::PastText => Place::At(at + content.len()),
                }
            }
            RegisterKind::Blockwise => {
                let paste = BlockPaste::new(&register.text, block.left, times, tab_width);
                fill_block_rows(text, block.lines.clone(), &mut edits, &paste, put.cursor)
                    .unwrap_or(Place::At(start))
            }
        };
        step.leave_visual(self, text);
        step.edit(text, edits, place);
    }

    /// `r{char}`: カーソルから回数分の文字を置き換える。行末を越えるなら何もせず失敗する（Neovim と同じ）。改行に
    /// 置き換えるなら、回数によらず 1 つだけ入れる。Visual なら、選んだ文字を（改行以外）すべて置き換える
    pub(super) fn replace_char(
        &self,
        ch: char,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        if let Mode::Visual(visual) = self.mode {
            if ch == '\n' {
                let mut step = Step::stay(self);
                step.leave_visual(self, text);
                return step;
            }
            // 行ごとの範囲に改行は入らない
            return self.transform_selection(visual, text, move |part| {
                part.graphemes(true).map(|_| ch).collect()
            });
        }
        let cursor = self.cursor;
        let line = text.line(cursor);
        let line_end = text.line_range(line).end;
        let times = count.map_or(1, Count::get);
        let mut end = cursor;
        for _ in 0..times {
            if end >= line_end {
                return Step::failed(self);
            }
            end = text.next(end);
        }
        let mut step = Step::stay(self);
        step.column = None;
        if ch == '\n' {
            // 打つモードの Enter と同じく、カーソルの前までの字下げを新しい行に入れ、カーソルの後ろの空白を消す。
            // 後ろに何も残らなければ字下げも入れず、`j` `k` で保つ列を入れるはずだった字下げの後ろにする（打つ
            // モードで字下げを消して抜けたときと同じ）。カーソルは、打つモードを抜けたときと同じく 1 つ左（字下げの
            // 最後の文字。Neovim は `r<CR>` を打つモードで入れる）
            let blanks = text
                .substring(end..line_end)
                .bytes()
                .take_while(|&byte| matches!(byte, b' ' | b'\t'))
                .count();
            let rest = end + blanks;
            let indent_end = text.indent_end(line).min(cursor);
            let indent = if rest < line_end {
                let indent = text.substring(text.line_range(line).start..indent_end);
                self.settings.auto_indent(indent)
            } else {
                let width = text.display_column(indent_end, self.settings.tab_width);
                step.column = Some(DisplayColumn::At(width));
                String::new()
            };
            let at = cursor + 1 + indent.len().saturating_sub(1);
            // 打つモードを抜けたときと同じく、打ち終わった所（新しい行の字下げの後ろ）を `gi` の位置にする
            step.remember.push(Remember::InsertMark(Mark {
                line: line + 1,
                column: indent.len(),
            }));
            step.edit(
                text,
                vec![Edit::new(cursor..rest, format!("\n{indent}"))],
                Place::At(at),
            );
            return step;
        }
        let content = ch.to_string().repeat(times);
        let last = cursor + content.len() - ch.len_utf8();
        step.edit(text, vec![Edit::new(cursor..end, content)], Place::At(last));
        step
    }

    /// Visual の選択の文字列を、行ごとに `transform` で置き換え、選択の頭へ（行単位なら最初の行の頭、矩形なら
    /// 左上の角）
    fn transform_selection(
        &self,
        visual: Visual,
        text: &VimText<'_, RopeText>,
        transform: impl Fn(&str) -> String,
    ) -> Step {
        let tab_width = self.settings.tab_width;
        let span = self.selected(text, visual).span;
        let mut step = Step::stay(self);
        step.leave_visual(self, text);
        step.column = None;
        let edits = span.transformed(text, tab_width, transform);
        step.edit(text, edits, Place::At(span.start(text, tab_width)));
        step
    }

    /// `~`: カーソルから回数分の文字の大文字・小文字を入れ替えて、右へ進む（行末で止まる）。空の行では失敗する
    pub(super) fn toggle_case_char(
        &self,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let cursor = self.cursor;
        let line_range = text.line_range(text.line(cursor));
        if line_range.is_empty() {
            return Step::failed(self);
        }
        let mut step = Step::stay(self);
        let end = (0..count.map_or(1, Count::get)).fold(cursor, |at, _| {
            if at < line_range.end {
                text.next(at)
            } else {
                at
            }
        });
        let toggled = convert_case(Case::Toggle, &text.substring(cursor..end));
        let next = cursor + toggled.len();
        step.column = None;
        // 行末まで変えて `Ctrl-O` から戻るときは、最後の文字を越えて行末に入り直す（Neovim と同じ）
        if end == line_range.end {
            self.rejoin_at_line_end(text.line(cursor), &mut step);
        }
        step.edit(text, vec![Edit::new(cursor..end, toggled)], Place::At(next));
        step
    }

    /// `Ctrl-O` のコマンドが行 `line` の最後の文字の後ろに着くので、入り直すときは行末に置く（Normal のカーソルは
    /// 最後の文字の上に寄るので、`step` に覚えさせる）。`Ctrl-O` のあとでなければ何もしない
    fn rejoin_at_line_end(&self, line: usize, step: &mut Step) {
        if let Resume::After { kind, .. } = &self.resume {
            step.remember.push(Remember::Resume(Resume::After {
                kind: kind.clone(),
                at: Rejoin::LineEnd(line),
            }));
        }
    }

    /// `J` `gJ`: カーソルの行から回数分の行（2 行より少なければ 2 行）を 1 行につなぐ。Visual なら選んだ行（1 行
    /// だけなら次の行と）。つなぐ行がなければ（最後の行）失敗する。カーソルは最後につないだ所
    pub(super) fn join(
        &self,
        joining: Joining,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let (first, last) = match self.mode {
            Mode::Visual(visual) => {
                let (first, last) = self.selected_lines(text, visual);
                (first, last.max(first + 1))
            }
            Mode::Normal | Mode::Typing(_) | Mode::CommandLine(_) => {
                let first = text.line(self.cursor);
                (first, first + count.map_or(2, Count::get).max(2) - 1)
            }
        };
        let last = last.min(text.last_line());
        let mut step = Step::stay(self);
        step.leave_visual(self, text);
        if last <= first {
            // つなげなくても、Visual なら選択の頭へ（オペレータと同じ。Neovim と同じ）
            if let Mode::Visual(visual) = self.mode {
                step.place = Place::At(self.selected(text, visual).start);
            }
            step.result = Err(Failed);
            return step;
        }
        let (joined, join_point) = join(
            text.line_text(first),
            (first + 1..=last).map(|line| text.line_text(line)),
            joining,
        );
        let at = text.line_range(first).start + join_point;
        step.column = None;
        // つないだ所が行末（空の行をつないだ）なら、`Ctrl-O` から戻るときは行末に入り直す（Neovim と同じ）
        if join_point == joined.len() {
            self.rejoin_at_line_end(first, &mut step);
        }
        step.edit(
            text,
            vec![join_edit(text, first, last, joined)],
            Place::At(at),
        );
        step
    }

    /// `Ctrl-A` `Ctrl-X`: カーソルの上か後ろの最初の数に回数を足す。カーソルは新しい数の最後の文字。数がなければ
    /// 失敗する。Visual なら、選んだ行ごとに選んだ範囲の中の最初の数に足す（`g Ctrl-A` は行ごとに 1 倍・2 倍…と
    /// 増やす）。カーソルは選択の頭
    pub(super) fn increment(
        &self,
        increment: Increment,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let delta = signed(count.map_or(1, Count::get), increment.sign);
        let mut step = Step::stay(self);
        step.column = None;
        let Mode::Visual(visual) = self.mode else {
            let line = text.line_range(text.line(self.cursor));
            let content = text.substring(line.clone());
            let Some((range, number)) = number::add(&content, self.cursor - line.start, delta)
            else {
                return Step::failed(self);
            };
            let start = line.start + range.start;
            let last = start + number.len() - 1;
            step.edit(
                text,
                vec![Edit::new(start..line.start + range.end, number)],
                Place::At(last),
            );
            return step;
        };
        let tab_width = self.settings.tab_width;
        let span = self.selected(text, visual).span;
        let mut found = 0;
        let mut edits = Vec::new();
        for row in span.rows(text, tab_width) {
            let content = text.substring(row.clone());
            let multiple = match increment.sequence {
                Sequence::Growing => found + 1,
                Sequence::Same => 1,
            };
            if let Some((range, number)) = number::add(&content, 0, delta.saturating_mul(multiple))
            {
                found += 1;
                edits.push(Edit::new(
                    row.start + range.start..row.start + range.end,
                    number,
                ));
            }
        }
        step.leave_visual(self, text);
        step.edit(text, edits, Place::At(span.start(text, tab_width)));
        step
    }

    /// `]<Space>` `[<Space>`: カーソルの行の下（Forward）/ 上に、回数分の空の行を足す。カーソルは同じ文字に残る。
    /// 下に足すときは行末（改行の前）に入れる（元に戻したカーソルがその行に残る）ので、行単位の貼り付け
    /// （`put_lines`。改行の後ろに入れる）とは分けて数える
    pub(super) fn blank_lines(
        &self,
        direction: Direction,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let cursor = self.cursor;
        let line_range = text.line_range(text.line(cursor));
        let count = count.map_or(1, Count::get);
        // 改行で終わらない最後の行は、改行で終えてから足す（終わりの空の行は行に数えないので、改行を足すだけでは
        // 足した行か、空のテキストのカーソルの行が行でなくなる）
        let open = line_range.end == text.len();
        // 下に足す行は、次の行の頭に入れる（空の行の行末は行頭でもあるので、行末に入れると、行を下へ押したことに
        // なって印が動く）
        let (at, newlines, target) = match direction {
            Direction::Forward if open => (line_range.end, count + 1, cursor),
            Direction::Forward => (line_range.end + 1, count, cursor),
            Direction::Backward => (
                line_range.start,
                count + usize::from(open && line_range.is_empty()),
                cursor + count,
            ),
        };
        let mut step = Step::stay(self);
        step.column = None;
        step.edit(
            text,
            vec![Edit::new(at..at, "\n".repeat(newlines))],
            Place::At(target),
        );
        step
    }
}

/// Visual の貼り付けで、選択から消したものをレジスタに入れるか（`P` は入れない）
fn swaps(put: Put) -> bool {
    !(put.side == PutSide::Before && put.cursor == PutCursor::OnText)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn join_all(lines: &[&str]) -> (String, usize) {
        join(
            lines[0].to_string(),
            lines[1..].iter().map(ToString::to_string),
            Joining::Spaced,
        )
    }

    #[test]
    fn join_puts_one_space_between_lines_and_drops_leading_blanks() {
        assert_eq!(join_all(&["a", "  b", "\tc"]), ("a b c".to_string(), 3));
    }

    #[test]
    fn join_adds_no_space_around_empty_lines_trailing_blanks_or_closing_parens() {
        assert_eq!(join_all(&["f(x", ")"]), ("f(x)".to_string(), 3));
        assert_eq!(join_all(&["a ", "b"]), ("a b".to_string(), 2));
        assert_eq!(join_all(&["", "b"]), ("b".to_string(), 0));
        assert_eq!(join_all(&["a", "   "]), ("a".to_string(), 1));
    }

    /// 前の行がコメントの中で終わるなら、つなぐ行の頭の記号を消す
    #[test]
    fn join_removes_the_comment_leader_of_the_joined_line() {
        assert_eq!(join_all(&["// a", "// b"]), ("// a b".to_string(), 4));
        assert_eq!(join_all(&["a", "// b"]), ("a // b".to_string(), 1));
    }

    #[test]
    fn raw_joining_keeps_the_lines_as_they_are() {
        let joined = join(
            "a ".to_string(),
            ["  b".to_string(), ")".to_string()],
            Joining::Raw,
        );
        assert_eq!(joined, ("a   b)".to_string(), 5));
    }

    proptest! {
        /// つないだ行は、元の行の中身（行頭の空白を除く）を順に並べ、間に空白を高々 1 つずつ入れたもの
        #[test]
        fn join_keeps_the_contents_in_order(lines in prop::collection::vec("[ a-z)]{0,6}", 1..6)) {
            let (joined, join_point) = join(
                lines[0].clone(),
                lines[1..].iter().cloned(),
                Joining::Spaced,
            );
            let contents: Vec<&str> = lines[1..]
                .iter()
                .map(|line| line.trim_start_matches([' ', '\t']))
                .collect();
            let minimum = lines[0].len() + contents.iter().map(|c| c.len()).sum::<usize>();
            prop_assert!(joined.len() >= minimum);
            prop_assert!(joined.len() <= minimum + contents.len());
            prop_assert!(joined.starts_with(&lines[0]));
            prop_assert!(join_point <= joined.len());
            prop_assert_eq!(joined.replace(' ', ""), lines.concat().replace(' ', ""));
        }
    }
}
