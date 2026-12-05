//! `:` で入力した Ex コマンドを読む
//!
//! Parse, Don't Validate: 入力は [`ExCommand::parse`] で一度だけ読み、行範囲も解決済みの値にする。
//! 実行する側（`engine`）は文字列を見ない。

use std::ops::Range;

use crate::config::TabWidth;
use crate::search::{CaseChange, Replacement, ReplacementPiece};

use super::command::{InsertSource, Overwrite, TabRequest, Toggle, VimOption};

/// 読んだ Ex コマンド。行範囲は 0 始まりで、最後の行の次までの半開区間。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    /// `:10` `:$`
    Goto(usize),
    /// `:d`
    Delete(Range<usize>),
    /// `:y`
    Yank(Range<usize>),
    /// `:sort`
    Sort(Range<usize>, SortOptions),
    /// `:g/pattern/d`（`keep` が [`Matching::NonMatching`] なら一致した行を消す。`:g!` `:v` は逆）
    DeleteMatching {
        lines: Range<usize>,
        /// 空なら直前の検索のパターン
        pattern: String,
        delete: Matching,
    },
    /// `:g/pattern/コマンド`（`d` のほか）。一致した行（`:g!` `:v` は一致しない行）ごとに、その行でコマンドを動かす
    Global {
        lines: Range<usize>,
        /// 空なら直前の検索のパターン
        pattern: String,
        matching: Matching,
        command: GlobalCommand,
    },
    /// `:>` `:<`（`>>` のように重ねると回数）
    Shift {
        lines: Range<usize>,
        direction: ShiftDirection,
        times: usize,
    },
    /// `:j`
    Join {
        lines: Range<usize>,
        joining: Joining,
    },
    /// `:set wrap` `:set nonu` `:set list!`
    Set(VimOption, Toggle),
    Substitute(Substitute),
    /// `:w` `:w!`
    Write(Overwrite),
    Quit,
    /// `:wq` `:x` `:wq!` `:x!`
    WriteQuit(Overwrite),
    Undo,
    Redo,
    /// `:nohlsearch`: 検索の強調表示を消す（次に探すまで）
    NoHighlight,
    /// 何もしない（空の `:`）
    Nothing,
    /// `:ls` `:bn` `:e` など、タブの並びへの頼み
    Tabs(TabRequest),
    /// `:wqa` `:xa` `:wqa!` `:xa!`
    WriteQuitAll(Overwrite),
    /// `:sav ファイル` `:sav! ファイル`
    SaveAs {
        name: String,
        overwrite: Overwrite,
    },
    /// `:e!`
    Revert,
    /// `:m {行}`。`to` は移した先の上にある行の数（`:m0` なら 0、`:m$` なら最後の行の数）
    Move {
        lines: Range<usize>,
        to: usize,
    },
    /// `:t {行}` `:co {行}`。`to` は [`ExCommand::Move`] と同じ
    Copy {
        lines: Range<usize>,
        to: usize,
    },
    /// `:norm キー`
    Normal {
        lines: Range<usize>,
        keys: String,
    },
    /// `:retab` `:retab 4`（タブを空白に直す。幅を書けばタブの幅も変える）
    Retab {
        lines: Range<usize>,
        width: Option<TabWidth>,
    },
    /// `:reg` `:di`（`:reg a0` なら書いた名前のレジスタだけ）
    Registers(String),
    /// `:marks`
    Marks,
    /// `:pwd`
    WorkingDirectory,
    /// `:r ファイル` `:r !コマンド`。`to` は差し込む先の上にある行の数（既定はカーソルの行の下）
    Read {
        to: usize,
        source: InsertSource,
    },
    /// `:!コマンド`
    Shell(String),
    /// `:{範囲}!コマンド`
    Filter {
        lines: Range<usize>,
        command: String,
    },
    /// `:&`（`keep_flags` なら `:&&`。前の置換の `g` などを引き継ぐ）
    RepeatSubstitute {
        lines: Range<usize>,
        keep_flags: bool,
    },
    /// `:set ignorecase` `:set smartcase`
    SetCase(CaseOption, Toggle),
    /// `:set tabstop=4`
    SetTabStop(TabWidth),
}

/// 検索で大文字小文字をどう扱うかの設定（Vim の `ignorecase` と `smartcase`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseOption {
    IgnoreCase,
    SmartCase,
}

/// `:g` で選ぶ行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matching {
    /// 一致する行（`:g`）
    Matching,
    /// 一致しない行（`:g!` `:v`）
    NonMatching,
}

/// `:g` が選んだ行ごとに動かすコマンド
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalCommand {
    /// `norm キー`（Shell がエディタで押す。[`ExCommand::Normal`] と同じ）
    Normal(String),
    /// ほかの Ex コマンド（`s/a/b/` `m0` `t$` `j` `>` …）。行ごとに読み直す（`.` がその行になる）
    Ex(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftDirection {
    Indent,
    Outdent,
}

/// `:sort` の指定（`!` で逆順、`n` で数値順、`u` で重複を除く、`i` で大文字小文字を区別しない）
#[expect(
    clippy::struct_excessive_bools,
    reason = "Vim の 4 つの独立したフラグそのまま"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SortOptions {
    pub reverse: bool,
    pub numeric: bool,
    pub unique: bool,
    pub ignore_case: bool,
}

/// Ex コマンドを読めなかった理由
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// 知らないコマンドか、引数が不正
    Unknown,
    /// 範囲が最後の行を越える
    InvalidRange,
}

/// 行番号の文脈
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    /// カーソルのある行
    pub current: usize,
    /// 最後の行（テキストが改行で終わるなら、その後ろの空の行は数えない）
    pub last: usize,
    /// Visual モードから `:` を押したときの選択行（範囲を省略したときと `'<,'>` に使う）
    pub visual: Option<Range<usize>>,
    /// `m` で付けた印と、その行（`:'a,'b` に使う）
    pub marks: Vec<(char, usize)>,
}

impl ExCommand {
    /// 読めなければ [`ParseError`]
    pub fn parse(input: &str, lines: &Lines) -> Result<Self, ParseError> {
        let trimmed = input.trim_matches(is_space);
        let (explicit, rest) = parse_range(trimmed, lines).ok_or(ParseError::Unknown)?;
        let command =
            Self::parse_body(trimmed, explicit.clone(), rest, lines).ok_or(ParseError::Unknown)?;
        // 行番号だけ（`:99`）は最後の行へ動く。ほかのコマンドは、最後の行を越える範囲なら何もしない
        // （`:4d` の打ち間違いで最後の行を消さない。Vim の E16 と同じ）
        // `:m` `:t` の行き先も同じ（`:m+1` を最後の行で）
        let beyond = explicit.is_some_and(|range| range.end > lines.last + 1)
            || matches!(command, Self::Move { to, .. } | Self::Copy { to, .. } if to > lines.last + 1);
        if beyond && !matches!(command, Self::Goto(_)) {
            return Err(ParseError::InvalidRange);
        }
        Ok(command)
    }

    /// 範囲を読んだあとの残り（`rest`。コマンド名と引数）を読む。範囲は最後の行で切り詰めていない。
    /// `trimmed` は範囲を含めた入力全体
    #[expect(
        clippy::too_many_lines,
        reason = "コマンド名ごとの分岐を 1 つの match に並べる"
    )]
    fn parse_body(
        trimmed: &str,
        explicit: Option<Range<usize>>,
        rest: &str,
        lines: &Lines,
    ) -> Option<Self> {
        let current = lines
            .visual
            .clone()
            .unwrap_or(lines.current..lines.current + 1);
        let whole = 0..lines.last + 1;
        let body = rest.trim_matches(is_space);

        if body.is_empty() {
            // 範囲だけなら、その最後の行へ移動する（`:10` `:$`）
            return Some(explicit.map_or(Self::Nothing, |range| {
                Self::Goto((range.end - 1).min(lines.last))
            }));
        }
        let name_len = body
            .char_indices()
            .find(|(_, ch)| !ch.is_alphabetic())
            .map_or(body.len(), |(at, _)| at);
        let (name, after_name) = body.split_at(name_len);
        let argument = after_name.trim_matches(is_space);
        let bare = |command: Self| (argument.is_empty() || argument == "!").then_some(command);
        // 書くコマンドの `!` は、読み取り専用のタブのファイルにも書く（`:w!` `:wq!` `:wa!`）
        let overwrite = || match argument {
            "" => Some(Overwrite::Guarded),
            "!" => Some(Overwrite::Forced),
            _ => None,
        };
        let range = || explicit.clone().unwrap_or_else(|| current.clone());

        if let Some(command) = body.strip_prefix('!') {
            // `:!コマンド`。範囲があれば、その行をコマンドに通して置き換える
            let command = command.trim_matches(is_space);
            if command.is_empty() {
                return None;
            }
            return Some(match explicit {
                Some(lines) => Self::Filter {
                    lines,
                    command: command.to_string(),
                },
                None => Self::Shell(command.to_string()),
            });
        }
        if let Some(flags) = body.strip_prefix('&') {
            let keep_flags = match flags.trim_matches(is_space) {
                "" => false,
                "&" => true,
                _ => return None,
            };
            return Some(Self::RepeatSubstitute {
                lines: range(),
                keep_flags,
            });
        }
        let target = || parse_target(argument, lines);
        // `:r` の既定はカーソルの行（範囲があればその最後の行）の下
        let below = || explicit.as_ref().map_or(current.end, |range| range.end);
        match name {
            "wa" | "wall" => {
                overwrite().map(|overwrite| Self::Tabs(TabRequest::WriteAll(overwrite)))
            }
            "qa" | "qall" | "quita" | "quitall" => bare(Self::Tabs(TabRequest::CloseAll)),
            "wqa" | "wqall" | "xa" | "xall" => overwrite().map(Self::WriteQuitAll),
            "sav" | "saveas" => {
                let (name, overwrite) = match argument.strip_prefix('!') {
                    Some(name) => (name, Overwrite::Forced),
                    None => (argument, Overwrite::Guarded),
                };
                let name = name.trim_matches(is_space);
                (!name.is_empty()).then(|| Self::SaveAs {
                    name: name.to_string(),
                    overwrite,
                })
            }
            "e" | "edit" if argument == "!" => Some(Self::Revert),
            "m" | "move" => {
                let to = target()?;
                let lines = range();
                // 移す行の中へは移せない（E134）
                (to <= lines.start || to >= lines.end).then_some(Self::Move { lines, to })
            }
            "t" | "co" | "copy" => Some(Self::Copy {
                lines: range(),
                to: target()?,
            }),
            "norm" | "normal" => {
                let keys = after_name.strip_prefix('!').unwrap_or(after_name);
                let keys = keys.strip_prefix(is_space).unwrap_or(keys);
                (!keys.is_empty()).then(|| Self::Normal {
                    lines: range(),
                    keys: keys.to_string(),
                })
            }
            "ret" | "retab" => {
                let width = argument
                    .strip_prefix('!')
                    .unwrap_or(argument)
                    .trim_matches(is_space);
                let width = if width.is_empty() {
                    None
                } else {
                    Some(tab_width(width)?)
                };
                Some(Self::Retab {
                    lines: explicit.unwrap_or_else(|| lines.visual.clone().unwrap_or(whole)),
                    width,
                })
            }
            "reg" | "registers" | "di" | "display" => Some(Self::Registers(
                argument.chars().filter(|ch| !is_space(*ch)).collect(),
            )),
            "marks" => Some(Self::Marks),
            "pw" | "pwd" => bare(Self::WorkingDirectory),
            "r" | "read" => {
                let source = match argument.strip_prefix('!') {
                    Some(command) if !command.trim_matches(is_space).is_empty() => {
                        InsertSource::Shell(command.trim_matches(is_space).to_string())
                    }
                    Some(_) => return None,
                    None if argument.is_empty() => return None,
                    None => InsertSource::File(argument.to_string()),
                };
                // `:0r` は先頭に差し込む
                let to =
                    if trimmed.starts_with('0') && explicit.as_ref().is_some_and(|r| r.end == 1) {
                        0
                    } else {
                        below()
                    };
                Some(Self::Read { to, source })
            }
            "w" | "write" => overwrite().map(Self::Write),
            "q" | "quit" | "close" | "bd" | "bdelete" | "tabc" | "tabclose" => bare(Self::Quit),
            "wq" | "x" | "xit" => overwrite().map(Self::WriteQuit),
            "u" | "undo" => argument.is_empty().then_some(Self::Undo),
            "red" | "redo" => argument.is_empty().then_some(Self::Redo),
            name if abbreviates(name, "noh", "nohlsearch") => {
                argument.is_empty().then_some(Self::NoHighlight)
            }
            "d" | "delete" => argument.is_empty().then(|| Self::Delete(range())),
            "y" | "yank" => argument.is_empty().then(|| Self::Yank(range())),
            "j" | "join" => {
                let joining = match argument {
                    "" => Joining::Spaced,
                    "!" => Joining::Raw,
                    _ => return None,
                };
                let range = range();
                // 1 行だけなら次の行とつなぐ
                let lines = if range.len() > 1 {
                    range
                } else {
                    range.start..(range.start + 2).min(lines.last + 1)
                };
                Some(Self::Join { lines, joining })
            }
            "sor" | "sort" => {
                let reverse = after_name.starts_with('!');
                let flags = argument.strip_prefix('!').unwrap_or(argument);
                let letters: Vec<char> = flags.chars().filter(|ch| !ch.is_whitespace()).collect();
                if !letters.iter().all(|ch| "nui".contains(*ch)) {
                    return None;
                }
                let options = SortOptions {
                    reverse,
                    numeric: letters.contains(&'n'),
                    unique: letters.contains(&'u'),
                    ignore_case: letters.contains(&'i'),
                };
                let lines = explicit.unwrap_or_else(|| lines.visual.clone().unwrap_or(whole));
                Some(Self::Sort(lines, options))
            }
            "g" | "global" | "v" | "vglobal" => {
                let (spec, invert) = match after_name.strip_prefix('!') {
                    Some(spec) => (spec, true),
                    None => (after_name, name.starts_with('v')),
                };
                // 区切りの前の空白は飛ばす（Vim と同じく `:g /word/d` も読む）
                let spec = spec.trim_start_matches(is_space);
                let delimiter = spec.chars().next()?;
                if delimiter.is_alphanumeric() {
                    return None;
                }
                let (pattern, command) = spec[delimiter.len_utf8()..].split_once(delimiter)?;
                let command = command.trim_matches(is_space);
                let range = explicit.unwrap_or_else(|| lines.visual.clone().unwrap_or(whole));
                let matching = if invert {
                    Matching::NonMatching
                } else {
                    Matching::Matching
                };
                if matches!(command, "d" | "delete") {
                    return Some(Self::DeleteMatching {
                        lines: range,
                        pattern: pattern.to_string(),
                        delete: matching,
                    });
                }
                // コマンドがなければ Vim は一致した行を並べて見せる（`:p`）。zz では読めないコマンドにする。
                // `:g` の中の `:g` は Vim でも使えない（E147）
                let command = match Self::parse(command, lines) {
                    _ if command.is_empty() => return None,
                    Ok(Self::Normal { keys, .. }) => GlobalCommand::Normal(keys),
                    Ok(Self::Global { .. } | Self::DeleteMatching { .. }) | Err(_) => return None,
                    Ok(_) => GlobalCommand::Ex(command.to_string()),
                };
                Some(Self::Global {
                    lines: range,
                    pattern: pattern.to_string(),
                    matching,
                    command,
                })
            }
            "set" | "se" => parse_set(argument),
            // `:s` だけなら前の置換を繰り返す
            "s" | "substitute" if argument.is_empty() => Some(Self::RepeatSubstitute {
                lines: range(),
                keep_flags: false,
            }),
            "s" | "substitute" => Substitute::parse(after_name, range()).map(Self::Substitute),
            "" => {
                // `:>` `:<` `:>>`
                let first = body.chars().next()?;
                let direction = match first {
                    '>' => ShiftDirection::Indent,
                    '<' => ShiftDirection::Outdent,
                    _ => return None,
                };
                body.chars().all(|ch| ch == first).then(|| Self::Shift {
                    lines: range(),
                    direction,
                    times: body.chars().count(),
                })
            }
            _ => parse_tabs(name, argument).map(Self::Tabs),
        }
    }
}

/// 行のつなぎ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joining {
    /// `J` `:j`: 行頭の空白を消し、空白 1 つでつなぐ
    Spaced,
    /// `gJ` `:j!`: そのままつなぐ（空白を足しも消しもしない）
    Raw,
}

/// `name` がコマンドの名前を縮めたものか（`short` 以上の長さで、`full` の頭と同じ。`:nohl` は `:nohlsearch`）
fn abbreviates(name: &str, short: &str, full: &str) -> bool {
    name.starts_with(short) && full.starts_with(name)
}

fn is_space(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// タブ（バッファ）を扱うコマンド: `:ls` `:bn` `:bp` `:b 3` `:enew` `:e ファイル`
fn parse_tabs(name: &str, argument: &str) -> Option<TabRequest> {
    let bare = |request: TabRequest| argument.is_empty().then_some(request);
    // 1 始まりの番号を、ここで 0 始まりの位置にする（`:b 0` は読めない）
    let number = || {
        argument
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .map(TabRequest::Go)
    };
    match name {
        "ls" | "buffers" | "files" => bare(TabRequest::List),
        "bn" | "bnext" => bare(TabRequest::Next),
        "bp" | "bprevious" | "bN" | "bNext" | "tabp" | "tabprevious" | "tabN" | "tabNext" => {
            bare(TabRequest::Previous)
        }
        // `:tabn` だけなら次、`:tabn 3` なら 3 番目
        "tabn" | "tabnext" if argument.is_empty() => Some(TabRequest::Next),
        "b" | "buffer" | "tabn" | "tabnext" => number(),
        "enew" | "tabnew" | "tabe" | "tabedit" | "new" if argument.is_empty() => {
            Some(TabRequest::New)
        }
        "e" | "edit" | "tabe" | "tabedit" | "tabnew" | "new" if !argument.is_empty() => {
            Some(TabRequest::Edit(argument.to_string()))
        }
        _ => None,
    }
}

/// `:retab 4` `:set ts=4` の幅
fn tab_width(text: &str) -> Option<TabWidth> {
    text.parse::<usize>().ok().and_then(TabWidth::new)
}

/// `:m` `:t` `:co` の行き先。移した先の上にある行の数（`0` なら先頭。`:m0` `:m-2` など）
fn parse_target(argument: &str, lines: &Lines) -> Option<usize> {
    let (line, rest) = address(argument, lines)?;
    rest.is_empty().then_some(())?;
    line
}

fn parse_set(argument: &str) -> Option<ExCommand> {
    for prefix in ["ts=", "tabstop="] {
        if let Some(width) = argument.strip_prefix(prefix) {
            return tab_width(width).map(ExCommand::SetTabStop);
        }
    }
    let (name, toggle) = if let Some(name) = argument.strip_suffix('!') {
        (name, Toggle::Flip)
    } else if let Some(name) = argument.strip_prefix("inv") {
        (name, Toggle::Flip)
    } else if let Some(name) = argument.strip_prefix("no") {
        (name, Toggle::Off)
    } else {
        (argument, Toggle::On)
    };
    let option = match name {
        "ic" | "ignorecase" => return Some(ExCommand::SetCase(CaseOption::IgnoreCase, toggle)),
        "scs" | "smartcase" => return Some(ExCommand::SetCase(CaseOption::SmartCase, toggle)),
        "wrap" => VimOption::Wrap,
        "nu" | "number" => VimOption::LineNumbers,
        "list" => VimOption::Invisibles,
        "table" => VimOption::Table,
        _ => return None,
    };
    Some(ExCommand::Set(option, toggle))
}

/// 行範囲（`%` `.` `$` `10` `3,8` `'<,'>`）を読み、残りの文字列と一緒に返す。
/// 範囲がなければ `None` の範囲。不正なら `None`。最後の行を越える範囲もそのまま返す。
fn parse_range<'a>(input: &'a str, lines: &Lines) -> Option<(Option<Range<usize>>, &'a str)> {
    if let Some(rest) = input.strip_prefix('%') {
        return Some((Some(0..lines.last + 1), rest));
    }
    let Some((first, rest)) = address(input, lines) else {
        return Some((None, input));
    };
    let (last, rest) = match rest.strip_prefix(',') {
        Some(after) => address(after, lines)?,
        None => (first, rest),
    };
    // 0 行目（`:0` `:-` を先頭の行で）は先頭の行（Vim と同じ）
    let (first, last) = (first?.saturating_sub(1), last?.saturating_sub(1));
    let (lower, upper) = (first.min(last), first.max(last));
    Some((Some(lower..upper + 1), rest))
}

/// 1 つの行番号。Vim と同じ 1 始まりで、`0` は先頭の行の前（`:m0` の行き先。範囲なら先頭の行）。
/// `'<` `'>` で Visual の選択がなければ値は `None`。
/// 後ろに `+2` `-1` `+`（`+1` と同じ）を続けて、そこからずらせる。`+2` だけなら今の行から
/// （`:.,+1d`）。0 より前へずれたら値は `None`（読めない範囲にして、何もしない）
fn address<'a>(input: &'a str, lines: &Lines) -> Option<(Option<usize>, &'a str)> {
    let (base, mut rest) = match base_address(input, lines) {
        Some(found) => found,
        None if input.starts_with(['+', '-']) => (Some(lines.current + 1), input),
        None => return None,
    };
    let mut line = base;
    while let Some(sign) = rest.chars().next().filter(|ch| matches!(ch, '+' | '-')) {
        let after = &rest[1..];
        let digits = leading_digits(after);
        let amount = if digits == 0 {
            1
        } else {
            after[..digits].parse().ok()?
        };
        rest = &after[digits..];
        line = line.and_then(|line| {
            if sign == '+' {
                line.checked_add(amount)
            } else {
                line.checked_sub(amount)
            }
        });
    }
    Some((line, rest))
}

/// 先頭の数字の桁数（バイト数）
fn leading_digits(input: &str) -> usize {
    input.len()
        - input
            .trim_start_matches(|ch: char| ch.is_ascii_digit())
            .len()
}

/// ずらす前の行番号（`.` `$` `'<` `'>` `'a` `10`）。1 始まり
fn base_address<'a>(input: &'a str, lines: &Lines) -> Option<(Option<usize>, &'a str)> {
    if let Some(rest) = input.strip_prefix('.') {
        return Some((Some(lines.current + 1), rest));
    }
    if let Some(rest) = input.strip_prefix('$') {
        return Some((Some(lines.last + 1), rest));
    }
    if let Some(rest) = input.strip_prefix("'<") {
        return Some((lines.visual.as_ref().map(|range| range.start + 1), rest));
    }
    if let Some(rest) = input.strip_prefix("'>") {
        return Some((lines.visual.as_ref().map(|range| range.end), rest));
    }
    if let Some(rest) = input.strip_prefix('\'') {
        let mark = rest.chars().next()?;
        let line = lines
            .marks
            .iter()
            .find(|(name, _)| *name == mark)
            .map(|(_, line)| *line + 1);
        return Some((line, &rest[mark.len_utf8()..]));
    }
    let digits = leading_digits(input);
    let number: usize = input.get(..digits)?.parse().ok()?;
    Some((Some(number), &input[digits..]))
}

/// `:[range]s/pattern/replacement/[flags]`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Substitute {
    pub lines: Range<usize>,
    /// 空なら直前の検索のパターン（`*` のあとの `:%s//new/g`）
    pub pattern: String,
    /// 置換文字列（Vim の書き方のまま）。`~`（前の置換文字列）は実行するときの前の置換文字列で決まるので、
    /// 実行するたびに [`expand_previous_replacement`] で広げてから [`replacement_from_vim`] で読む
    /// （`:&` で繰り返すと、そのときの前の置換文字列で広げ直す。Neovim と同じ）
    pub replacement: String,
    pub occurrences: Occurrences,
    /// `None` なら smartcase（パターンに大文字があれば区別する）
    pub case: Option<crate::search::CaseSensitivity>,
}

/// 1 行の中で置き換える数
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occurrences {
    First,
    /// `g`
    All,
}

impl Substitute {
    /// `body` は `s` のあとの `/pattern/replacement/flags`（前の空白は飛ばす。Vim と同じく `:s /a/b/` も読む）。
    /// 区切りの文字の前の `\` は、パターンからは外し、置換文字列には残す（置換文字列の `\x` は `x` なので、
    /// 区切りが `&` `~` のときの `\&` `\~` も、そのままの文字になる。Neovim と同じ）
    pub fn parse(body: &str, lines: Range<usize>) -> Option<Self> {
        let body = body.trim_start_matches(is_space);
        let delimiter = body.chars().next()?;
        if delimiter.is_alphanumeric() || delimiter == '\\' {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut escaping = false;
        for ch in body[delimiter.len_utf8()..].chars() {
            if escaping {
                if ch != delimiter || parts.len() == 1 {
                    current.push('\\');
                }
                current.push(ch);
                escaping = false;
            } else if ch == '\\' {
                escaping = true;
            } else if ch == delimiter && parts.len() < 2 {
                parts.push(std::mem::take(&mut current));
            } else {
                current.push(ch);
            }
        }
        if escaping {
            current.push('\\');
        }
        parts.push(current);
        let mut parts = parts.into_iter();
        let pattern = parts.next()?;
        let replacement = parts.next().unwrap_or_default();
        let flags = parts.next().unwrap_or_default();
        if !flags.chars().all(|ch| "giI".contains(ch)) {
            return None;
        }
        let case = if flags.contains('I') {
            Some(crate::search::CaseSensitivity::Sensitive)
        } else if flags.contains('i') {
            Some(crate::search::CaseSensitivity::Insensitive)
        } else {
            None
        };
        Some(Self {
            lines,
            pattern,
            replacement,
            occurrences: if flags.contains('g') {
                Occurrences::All
            } else {
                Occurrences::First
            },
            case,
        })
    }
}

/// Vim の置換文字列（Neovim の `sub-replace-special`）を読む（total function）:
///
/// - `&` と `\0` は一致した全体、`\1`〜`\9` はグループ（数字は 1 桁だけ。`\12` は `\1` と `2`）
/// - `\u` `\l` `\U` `\L` `\e` `\E` は大文字・小文字の指定（[`CaseChange`]）
/// - `\n` `\r` は改行、`\t` はタブ。ほかの `\x` は `x`（`\&` は `&`、`\\` は `\`）。末尾の `\` はそのまま
pub fn replacement_from_vim(replacement: &str) -> Replacement {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = replacement.chars();
    while let Some(ch) = chars.next() {
        let piece = match ch {
            '&' => ReplacementPiece::Group(0),
            '\\' => match chars.next() {
                Some(digit @ '0'..='9') => ReplacementPiece::Group(digit as usize - '0' as usize),
                Some('u') => ReplacementPiece::Case(CaseChange::UpperNext),
                Some('l') => ReplacementPiece::Case(CaseChange::LowerNext),
                Some('U') => ReplacementPiece::Case(CaseChange::Upper),
                Some('L') => ReplacementPiece::Case(CaseChange::Lower),
                Some('e' | 'E') => ReplacementPiece::Case(CaseChange::End),
                escaped => {
                    text.push(match escaped {
                        Some('n' | 'r') => '\n',
                        Some('t') => '\t',
                        Some(other) => other,
                        None => '\\',
                    });
                    continue;
                }
            },
            _ => {
                text.push(ch);
                continue;
            }
        };
        if !text.is_empty() {
            pieces.push(ReplacementPiece::Text(std::mem::take(&mut text)));
        }
        pieces.push(piece);
    }
    if !text.is_empty() {
        pieces.push(ReplacementPiece::Text(text));
    }
    Replacement::from_pieces(pieces)
}

/// 置換文字列の `~` を前の置換文字列 `previous` に置き換える（Neovim の `regtilde`。total function）。
/// `\` と次の 1 文字は飛ばす（`\~` は [`replacement_from_vim`] で `~` そのものになる）。
///
/// 置き換えるのは文字列のままで、読むのはそのあと（前の置換文字列の `&` は新しい一致になり、末尾の `\` は
/// 後ろの文字とつながる。Neovim と同じ）。置き換えたあとの文字列が、次の「前の置換文字列」になる
pub fn expand_previous_replacement(replacement: &str, previous: &str) -> String {
    let mut expanded = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '~' => expanded.push_str(previous),
            '\\' => {
                expanded.push(ch);
                expanded.extend(chars.next());
            }
            _ => expanded.push(ch),
        }
    }
    expanded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(current: usize, last: usize) -> Lines {
        Lines {
            marks: Vec::new(),
            current,
            last,
            visual: None,
        }
    }

    #[test]
    fn parses_ranges() {
        let parse = |input| ExCommand::parse(input, &lines(2, 9)).ok();
        assert_eq!(parse("3,5d"), Some(ExCommand::Delete(2..5)));
        assert_eq!(parse("%y"), Some(ExCommand::Yank(0..10)));
        assert_eq!(parse(".,$d"), Some(ExCommand::Delete(2..10)));
        assert_eq!(parse("10"), Some(ExCommand::Goto(9)));
        assert_eq!(parse("$"), Some(ExCommand::Goto(9)));
        assert_eq!(parse("5,3d"), Some(ExCommand::Delete(2..5)), "逆順でもよい");
        assert_eq!(parse("'<,'>d"), None, "Visual の選択がなければ不正");
        assert_eq!(parse(""), Some(ExCommand::Nothing));
        assert_eq!(parse("foo"), None);
    }

    /// `.` `$` `'a` や数のあとに `+2` `-1` `+` を続けてずらせる。`+2` だけなら今の行から。先頭より前へは読まない
    #[test]
    fn parses_relative_addresses() {
        let parse = |input| ExCommand::parse(input, &lines(4, 9)).ok();
        assert_eq!(parse(".,+2d"), Some(ExCommand::Delete(4..7)));
        assert_eq!(parse("-,+d"), Some(ExCommand::Delete(3..6)));
        assert_eq!(parse("$-1,$d"), Some(ExCommand::Delete(8..10)));
        assert_eq!(parse("2+3d"), Some(ExCommand::Delete(4..5)));
        assert_eq!(parse(".+1-2d"), Some(ExCommand::Delete(3..4)));
        assert_eq!(parse("+"), Some(ExCommand::Goto(5)));
        assert_eq!(parse("-9d"), None, "先頭より前");
    }

    /// 最後の行を越える範囲は E16。行番号だけなら最後の行へ動く。読めないものは別の誤り
    #[test]
    fn ranges_beyond_the_last_line_are_invalid_except_for_goto() {
        let parse = |input| ExCommand::parse(input, &lines(0, 2));
        assert_eq!(parse("4d"), Err(ParseError::InvalidRange));
        assert_eq!(parse("m4"), Err(ParseError::InvalidRange));
        assert_eq!(parse("t4"), Err(ParseError::InvalidRange));
        assert_eq!(parse("2,9s/a/b/"), Err(ParseError::InvalidRange));
        assert_eq!(
            parse("3d"),
            Ok(ExCommand::Delete(2..3)),
            "最後の行までならよい"
        );
        assert_eq!(parse("99"), Ok(ExCommand::Goto(2)));
        assert_eq!(parse("4foo"), Err(ParseError::Unknown));
        assert_eq!(parse("'<,'>d"), Err(ParseError::Unknown));
    }

    /// 印（`'a`）の行を範囲に使える。ない印なら読まない
    #[test]
    fn parses_ranges_with_marks() {
        let with_marks = Lines {
            marks: vec![('a', 1), ('b', 3)],
            ..lines(0, 9)
        };
        let parse = |input| ExCommand::parse(input, &with_marks).ok();
        assert_eq!(parse("'ad"), Some(ExCommand::Delete(1..2)));
        assert_eq!(parse("'b,'ad"), Some(ExCommand::Delete(1..4)));
        assert_eq!(parse("'zd"), None);
    }

    /// 元に戻す・やり直す・検索の強調を消す（短い名前でも長い名前でも）。元に戻すに回数は付けられない
    #[test]
    fn parses_undo_redo_and_nohlsearch() {
        let parse = |input| ExCommand::parse(input, &lines(0, 0)).ok();
        for name in ["u", "undo"] {
            assert_eq!(parse(name), Some(ExCommand::Undo), "{name}");
        }
        for name in ["red", "redo"] {
            assert_eq!(parse(name), Some(ExCommand::Redo), "{name}");
        }
        // `:noh` から `:nohlsearch` までのどの長さでも
        for end in "noh".len()..="nohlsearch".len() {
            let name = &"nohlsearch"[..end];
            assert_eq!(parse(name), Some(ExCommand::NoHighlight), "{name}");
        }
        for name in ["no", "nohx", "nohlsearchx", "noh 1"] {
            assert_eq!(parse(name), None, "{name}");
        }
        assert_eq!(parse("u 2"), None);
    }

    /// 動かせないものは読まない（`:g` は行を消すことしかできない。`:e` はファイル名が要る）
    #[test]
    fn refuses_commands_it_cannot_run() {
        let parse = |input| ExCommand::parse(input, &lines(0, 3)).ok();
        // `:g` の中の `:g`（E147）と、読めないコマンドを続けた `:g` も読まない
        for input in [
            "g/a/p",
            "g/a/g/b/d",
            "g/a/v/b/s/x/y/",
            "g/a/",
            "g/a/zzz",
            "e",
            "edit",
        ] {
            assert_eq!(parse(input), None, ":{input}");
        }
    }

    /// `:g` のあとのコマンド。`d` は行をまとめて消し、`norm` は Shell に、ほかは行ごとに読み直す
    #[test]
    fn global_takes_any_command_but_another_global() {
        let parse = |input| ExCommand::parse(input, &lines(0, 3)).ok();
        let global = |matching, command| {
            Some(ExCommand::Global {
                lines: 0..4,
                pattern: "a".to_string(),
                matching,
                command,
            })
        };
        assert_eq!(
            parse("g/a/s/x/y/"),
            global(Matching::Matching, GlobalCommand::Ex("s/x/y/".to_string()))
        );
        assert_eq!(
            parse("v/a/ m0"),
            global(Matching::NonMatching, GlobalCommand::Ex("m0".to_string()))
        );
        assert_eq!(
            parse("g!/a/norm A;"),
            global(
                Matching::NonMatching,
                GlobalCommand::Normal("A;".to_string())
            )
        );
        assert!(matches!(
            parse("g/a/delete"),
            Some(ExCommand::DeleteMatching { .. })
        ));
    }

    /// `:` の候補のうち、引数を続けて打たないものは、そのまま実行できる（候補と読み取りが食い違わない）
    #[test]
    fn every_catalog_entry_without_an_argument_parses() {
        let entries = crate::vim::ex_catalog::EX_COMMANDS
            .iter()
            .filter(|entry| entry.argument.is_none());
        for entry in entries {
            assert!(
                ExCommand::parse(entry.command, &lines(0, 20)).is_ok(),
                "{}",
                entry.command
            );
        }
    }

    #[test]
    fn parses_tab_commands() {
        let parse = |input| ExCommand::parse(input, &lines(0, 0)).ok();
        let tabs = |request| Some(ExCommand::Tabs(request));
        assert_eq!(parse("ls"), tabs(TabRequest::List));
        assert_eq!(parse("buffers"), tabs(TabRequest::List));
        assert_eq!(parse("bn"), tabs(TabRequest::Next));
        assert_eq!(parse("tabn"), tabs(TabRequest::Next));
        assert_eq!(parse("bp"), tabs(TabRequest::Previous));
        assert_eq!(
            parse("b 3"),
            tabs(TabRequest::Go(2)),
            "0 始まりの位置にする"
        );
        assert_eq!(parse("tabn 1"), tabs(TabRequest::Go(0)));
        assert_eq!(parse("b 0"), None);
        assert_eq!(parse("enew"), tabs(TabRequest::New));
        assert_eq!(parse("tabnew"), tabs(TabRequest::New));
        assert_eq!(
            parse("e ~/memo.txt"),
            tabs(TabRequest::Edit("~/memo.txt".to_string()))
        );
        assert_eq!(
            parse("tabe a b.md"),
            tabs(TabRequest::Edit("a b.md".to_string()))
        );
        assert_eq!(parse("bd"), Some(ExCommand::Quit));
    }

    #[test]
    fn reads_the_replacement_string() {
        use ReplacementPiece::{Case, Group, Text};
        let read = |text| replacement_from_vim(text);
        let pieces = |pieces| Replacement::from_pieces(pieces);
        assert_eq!(
            read(r"\1-&"),
            pieces(vec![Group(1), Text("-".into()), Group(0)])
        );
        assert_eq!(read(r"\&$"), pieces(vec![Text("&$".into())]));
        assert_eq!(read(r"a\nb\t\r"), pieces(vec![Text("a\nb\t\n".into())]));
        assert_eq!(read(r"\\"), pieces(vec![Text(r"\".into())]));
        assert_eq!(read("x\\"), pieces(vec![Text(r"x\".into())]), "末尾の \\");
        assert_eq!(
            read(r"\12"),
            pieces(vec![Group(1), Text("2".into())]),
            "数字は 1 桁"
        );
        assert_eq!(
            read(r"\u\l\U\L\e\Ex"),
            pieces(vec![
                Case(CaseChange::UpperNext),
                Case(CaseChange::LowerNext),
                Case(CaseChange::Upper),
                Case(CaseChange::Lower),
                Case(CaseChange::End),
                Case(CaseChange::End),
                Text("x".into()),
            ])
        );
        assert_eq!(read(""), pieces(Vec::new()));
    }

    #[test]
    fn parses_substitute() {
        let substitute = Substitute::parse("/a\\/b/c/gI", 0..1);
        assert_eq!(
            substitute,
            Some(Substitute {
                lines: 0..1,
                pattern: "a/b".to_string(),
                replacement: "c".to_string(),
                occurrences: Occurrences::All,
                case: Some(crate::search::CaseSensitivity::Sensitive),
            })
        );
        assert_eq!(
            Substitute::parse("//c/", 0..1).map(|substitute| substitute.pattern),
            Some(String::new()),
            "空のパターンは直前の検索のパターン（実行するときに決める）"
        );
        assert_eq!(
            Substitute::parse("/a/b\\/c/", 0..1).map(|substitute| substitute.replacement),
            Some("b\\/c".to_string()),
            "区切りの前の `\\` は置換文字列に残す"
        );
        assert_eq!(Substitute::parse("/a/b/x", 0..1), None, "知らないフラグ");
        assert_eq!(
            Substitute::parse("/a/b/g/", 0..1),
            None,
            "フラグのあとの区切りは不正（Vim と同じ）"
        );
        assert_eq!(
            Substitute::parse(" /a/b/", 0..1).map(|substitute| substitute.pattern),
            Some("a".to_string()),
            "区切りの前の空白は飛ばす"
        );
        assert_eq!(Substitute::parse("  ", 0..1), None);
        // 英数字と `\` は区切りにできない（Vim でも `:s1a1b1` は回数の指定、`:s\` は前のパターンを使う別の書き方）
        assert_eq!(Substitute::parse("1a1b1", 0..1), None);
        assert_eq!(Substitute::parse(r"\a\b\", 0..1), None);
    }

    /// 利用者が打つものなので、どんな文字列でも落ちない（読めなければ `ParseError`）。
    /// 範囲・コマンド名・区切りになる文字に寄せて作る
    mod never_panics {
        use super::*;
        use proptest::prelude::*;

        fn ex_input() -> impl Strategy<Value = String> {
            let piece = prop_oneof![
                Just("%".to_string()),
                Just(".".to_string()),
                Just("$".to_string()),
                Just(",".to_string()),
                Just(";".to_string()),
                Just("'a".to_string()),
                Just("'<".to_string()),
                Just("+".to_string()),
                Just("-".to_string()),
                Just("!".to_string()),
                Just("/".to_string()),
                Just("\\".to_string()),
                Just(" ".to_string()),
                Just("&&".to_string()),
                Just("18446744073709551616".to_string()),
                prop::sample::select(vec![
                    "s", "g", "v", "d", "y", "j", "m", "t", "sort", "retab", "norm", "r", "w", "q",
                    "e", "b", "set", "noh", ">", "<", "ts=", "wrap",
                ])
                .prop_map(str::to_string),
                "[0-9]{1,3}",
                "[a-zé表]{1,3}",
                any::<char>().prop_map(String::from),
            ];
            proptest::collection::vec(piece, 0..12).prop_map(|pieces| pieces.concat())
        }

        proptest! {
            #[test]
            fn ex_command_parse_never_panics(
                input in ex_input(),
                current in 0usize..20,
                last in 0usize..20,
                visual in proptest::option::of((0usize..25, 0usize..25)),
            ) {
                let lines = Lines {
                    marks: vec![('a', current / 2)],
                    current: current.min(last),
                    last,
                    visual: visual.map(|(a, b)| a.min(b)..a.max(b) + 1),
                };
                let _ = ExCommand::parse(&input, &lines);
            }
        }
    }
}
