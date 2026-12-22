//! `:g` `:g!` `:v` を読む（[`parse`]）と当てる（[`global`]）。
//!
//! 当てると、一致した行の列を持つ枠を 1 つ返す（行ごとに流す。`machine` が、まだ流していない行の番号を編集の
//! たびに直す）。中のコマンドが `norm` ならキーの列を、ほかの Ex なら Ex コマンドの文字列（流すときに、その時点の
//! テキストで読み直す）を流す。`:g/pat/d` だけは、一致した行を 1 つの編集でまとめて消す

use std::ops::Range;
use std::sync::Arc;

use super::super::mark::Mark;
use super::super::notice::Notice;
use super::super::register::{RegisterOne, RegisterSource, Removal};
use super::super::search::Pattern;
use super::super::span::Span;
use super::super::state::{Mode, Vim};
use super::super::step::{
    Failed, Feed, GlobalInner, GlobalRun, OnFail, Origin, Place, Queued, Rounds, Step,
};
use super::super::text::VimText;
use super::apply::{followed_jumps, for_each_line, removed_lines, removed_notice};
use super::substitute::pattern_and_rest;
use super::{ExCommand, GlobalCommand, Matching, Scene, Within, is_space, parse as parse_ex};
use crate::text::{Edit, RopeText};

/// 消した行のうち、番号のレジスタ（`"1`〜`"9`）に残る数
const NUMBERED_REGISTERS: usize = 9;

/// `:g` の、名前（`g` `global` `v` `vglobal`）のあと `after_name`（`!/パターン/コマンド`）を読む。区切りは英数字の
/// ほかの 1 文字（前の空白は飛ばす。Vim と同じく `:g /word/d` も読む）。コマンドが空か、読めなければ `None`
pub(super) fn parse(
    name: &str,
    after_name: &str,
    lines: Range<usize>,
    scene: &Scene<'_>,
) -> Option<ExCommand> {
    let (spec, invert) = match after_name.strip_prefix('!') {
        Some(spec) => (spec, true),
        None => (after_name, name.starts_with('v')),
    };
    let spec = spec.trim_start_matches(is_space);
    let delimiter = spec.chars().next()?;
    if delimiter.is_alphanumeric() || delimiter == '\\' {
        return None;
    }
    let (pattern, command) = pattern_and_rest(&spec[delimiter.len_utf8()..], delimiter);
    // 終わりの空白は、中の `:norm` のキーに残す
    let command = command?.trim_start_matches(is_space);
    let matching = if invert {
        Matching::NotMatching
    } else {
        Matching::Matching
    };
    // コマンドがなければ Vim は一致した行を並べて見せる（`:p`）。zz では読めないコマンドにする
    if command.trim_end_matches(is_space).is_empty() {
        return None;
    }
    let command = match parse_ex(command, &anywhere(scene)) {
        _ if matches!(command.trim_end_matches(is_space), "d" | "delete") => GlobalCommand::Delete,
        Ok(ExCommand::Normal { lines: None, keys }) => GlobalCommand::Normal(keys),
        Ok(_) => GlobalCommand::Ex(command.into()),
        Err(_) => return None,
    };
    Some(ExCommand::Global {
        lines,
        pattern: pattern.into(),
        matching,
        command,
    })
}

/// `:g` の中の Ex コマンド `command` を受けるか（[`ExCommand::runs_in_global`]）
pub(super) fn runs(command: &str, scene: &Scene<'_>) -> bool {
    parse_ex(command, &anywhere(scene)).is_ok_and(|command| command.runs_in_global())
}

/// 中のコマンドを、読めるかと種類だけを決めるために読む様子。中のコマンドは、一致した行ごとにその行をカーソルの
/// 行として読み直す（Vim と同じ。`.` `+1` `$` はその行から）ので、どの行からの範囲と行き先も届くよう、長い
/// テキストの中ほどにいるものとして読む（`:g` を打った行で読むと、最後の行で打った `m+1` を範囲の外として断る）
fn anywhere<'a>(scene: &Scene<'a>) -> Scene<'a> {
    Scene {
        current: usize::MAX / 4,
        last: usize::MAX / 2,
        ..scene.clone()
    }
}

/// `:g`: `lines` の中で `pattern` に一致する（`matching` が [`Matching::NotMatching`] なら一致しない）行ごとに
/// `command` を当てる枠を返す。一致する行がなければ知らせだけ（Neovim と同じく失敗にしない）。始める前の位置を、
/// 飛ぶ前の位置として 1 度だけ覚える（あとの編集で印と一緒に動く。終わったときに確かめる。[`GlobalRun`]）
pub(super) fn global(
    vim: &Vim,
    lines: &Range<usize>,
    pattern: &Pattern,
    matching: Matching,
    command: GlobalCommand,
    text: &VimText<'_, RopeText>,
) -> Step {
    let mut step = Step {
        mode: Mode::Normal,
        ..Step::stay(vim)
    };
    let Some(regex) = pattern.built().regex() else {
        step.result = Err(Failed);
        return step;
    };
    let mut matched = Vec::new();
    for_each_line(text, lines.clone(), |line, _, content| {
        if regex.is_match(content) == (matching == Matching::Matching) {
            matched.push(line);
        }
    });
    if matched.is_empty() {
        step.notify(match matching {
            Matching::Matching => Notice::NoLineMatched(pattern.source().into()),
            Matching::NotMatching => Notice::EveryLineMatched(pattern.source().into()),
        });
        return step;
    }
    let from = Mark::at(text, vim.cursor);
    let (items, inner, on_fail): (Arc<[Queued]>, _, _) = match command {
        GlobalCommand::Delete => return delete_lines(vim, &matched, from, text, step),
        GlobalCommand::Normal(keys) => (
            keys.iter().map(|&key| Queued::Key(key)).collect(),
            GlobalInner::Normal,
            OnFail::SkipRound,
        ),
        GlobalCommand::Ex(command) => (
            Arc::new([Queued::Ex(Arc::from(command.as_str()), Within::Global)]),
            GlobalInner::Ex,
            OnFail::StopAll,
        ),
    };
    step.remember
        .extend(followed_jumps(from, &[], text, |_| false));
    // 回の頭で行頭へ動いても、上下に動くときに保つ列は、打つ前のまま（Neovim と同じ）
    step.column = Some(vim.kept_column(text));
    step.feeds.push(Feed {
        items,
        rounds: Rounds::Global(
            matched,
            GlobalRun {
                inner,
                previous: vim.memory.marks.context(),
                substituted: false,
            },
        ),
        origin: Origin::Macro,
        on_fail,
    });
    step
}

/// `:g/pat/d` `:v/pat/d`: 一致した行 `matched`（前から順）を 1 つの編集でまとめて消す。行ごとの `:d` と同じく、
/// 消した行を順に番号のレジスタへ入れ（名前のないレジスタには最後に消した行が残る）、カーソルは最後に消した行の
/// 所（そこへ詰まった次の行）の最初の空白でない文字
fn delete_lines(
    vim: &Vim,
    matched: &[usize],
    from: Mark,
    text: &VimText<'_, RopeText>,
    mut step: Step,
) -> Step {
    // 番号のレジスタは、順に入れると古いものから押し出されるので、最後の 9 行だけを入れれば同じになる
    let stored = matched.len().saturating_sub(NUMBERED_REGISTERS);
    for &line in &matched[stored..] {
        let span = Span::Lines {
            first: line,
            last: line,
        };
        let register = span.register(text, vim.settings.tab_width);
        let removal = Removal::of(register.kind, &register.text, RegisterOne::Lines);
        step.store(None, register, RegisterSource::Delete(removal));
    }
    // 行ごとの `:d` は、空の 1 行だけになったテキストでは何もしないので、全部の行を消すとき、最後の行が空なら残る
    let last_line = text.last_line();
    let deleted = match matched.split_last() {
        Some((&last, rest))
            if matched.len() == last_line + 1 && text.line_range(last).is_empty() =>
        {
            rest
        }
        _ => matched,
    };
    let mut edits: Vec<Edit> = Vec::new();
    let mut runs = deleted.iter().copied().peekable();
    while let Some(first) = runs.next() {
        let mut last = first;
        while runs.next_if(|&line| line == last + 1).is_some() {
            last += 1;
        }
        edits.extend(removed_lines(text, first, last));
    }
    let landed = deleted.last().map_or(0, |&last| last + 1 - deleted.len());
    // 当てたあとのカーソルの行の、消す前の行（最後に消した行の次の行。なければ、残った最後の行）
    let landed_before = match deleted.last() {
        Some(&last) if last == last_line => (0..last)
            .rev()
            .find(|line| deleted.binary_search(line).is_err()),
        Some(&last) => Some(last + 1),
        None => Some(0),
    };
    let landed_mark = landed_before.map(|before| Mark {
        line: before - deleted.partition_point(|&line| line < before),
        column: text.first_non_blank(before) - text.line_range(before).start,
    });
    step.remember
        .extend(followed_jumps(from, &edits, text, |mark| {
            Some(mark) == landed_mark
        }));
    step.edit(text, edits, Place::FirstNonBlank { line: landed });
    step.column = None;
    if let Some(notice) = removed_notice(deleted.len(), text) {
        step.notify(notice);
    }
    step
}
