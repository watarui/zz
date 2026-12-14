//! `:` で入力した Ex コマンドを読む
//!
//! Parse, Don't Validate: 入力は [`ExCommand::parse`] で一度だけ読み、行範囲も解決済みの値にする。
//! 実行する側（`engine`）は文字列を見ない。

use std::ops::Range;

use crate::config::{ConfigEnum as _, TabStyle, TabWidth};
use crate::user_text::UserText;

use super::effect::{InsertSource, Overwrite, TabRequest, Toggle, VimOption};
use super::ex_catalog::{self, Ranged};

mod address;
mod substitute;

use address::{address, parse_range};

pub use address::Lines;
pub use substitute::{Occurrences, Substitute, expand_previous_replacement, replacement_from_vim};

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
        pattern: UserText,
        delete: Matching,
    },
    /// `:g/pattern/コマンド`（`d` のほか）。一致した行（`:g!` `:v` は一致しない行）ごとに、その行でコマンドを動かす
    Global {
        lines: Range<usize>,
        /// 空なら直前の検索のパターン
        pattern: UserText,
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
    /// `:q!`: 保存していない変更を捨てて、尋ねずに閉じる
    Discard,
    /// `:wq` `:wq!`（いつも書いてから閉じる）
    WriteQuit(Overwrite),
    /// `:x` `:x!`（保存していない変更があるときだけ書いてから閉じる）
    Exit(Overwrite),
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
    /// `:w ファイル` `:w! ファイル`（このタブの名前は変えずに、テキストをそのファイルに書く。無題のタブなら `:sav` と同じ）
    WriteCopy {
        name: UserText,
        overwrite: Overwrite,
    },
    /// `:sav ファイル` `:sav! ファイル`
    SaveAs {
        name: UserText,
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
    /// `:norm キー`。範囲がなければ `lines` は `None`
    Normal {
        lines: Option<Range<usize>>,
        keys: UserText,
    },
    /// `:retab` `:retab 4`（タブを空白に直す。幅を書けばタブの幅も変える）
    Retab {
        lines: Range<usize>,
        width: Option<TabWidth>,
    },
    /// `:reg` `:di`（`:reg a0` なら書いた名前のレジスタだけ）
    Registers(UserText),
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
    External(UserText),
    /// `:{範囲}!コマンド`
    Filter {
        lines: Range<usize>,
        command: UserText,
    },
    /// `:&`（`keep_flags` なら `:&&`。前の置換の `g` などを引き継ぐ）
    RepeatSubstitute {
        lines: Range<usize>,
        keep_flags: bool,
    },
    /// `:set ignorecase` `:set smartcase`
    SetCase(CaseOption, Toggle),
    /// `:set tabstop=4`（`:set shiftwidth=4` も）
    SetTabStop(TabWidth),
    /// `:set textwidth=79`（`gq` `gw` で整形する幅。0 なら 79）
    SetTextWidth(usize),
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
    Normal(UserText),
    /// ほかの Ex コマンド（`s/a/b/` `m0` `t$` `j` `>` …）。行ごとに読み直す（`.` がその行になる）
    Ex(UserText),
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
    /// 範囲に使ったマークが付いていない（Vim の E20）
    MarkNotSet,
    /// 範囲を受けないコマンドに範囲を付けた（Vim の E481）
    NoRangeAllowed,
    /// 名前のない `:w` `:wq` `:x` に、テキストの一部の行の範囲を付けた（Vim の E140。範囲の行だけを書く処理はない）
    PartialWrite,
}

impl ExCommand {
    /// 読めなければ [`ParseError`]
    pub fn parse(input: &str, lines: &Lines) -> Result<Self, ParseError> {
        let trimmed = input.trim_matches(is_space);
        let (explicit, rest) = parse_range(trimmed, lines)?;
        let command =
            Self::parse_body(trimmed, explicit.clone(), rest, lines).ok_or(ParseError::Unknown)?;
        let writes_part = match (&explicit, &command) {
            (None, _) | (Some(_), Self::Goto(_)) => false,
            // 書くコマンドは、テキスト全体の範囲（`:%w`）なら範囲のないときと同じに書く。一部の行なら、最後の行を
            // 越えるか（E16）を見てから断る（Neovim と同じ順）
            (Some(range), Self::Write(_) | Self::WriteQuit(_) | Self::Exit(_)) => {
                *range != (0..lines.last + 1)
            }
            // 範囲を受けるかは `:` の候補の一覧の行で決める。受けないなら、範囲の正しさより先に断る（Neovim と同じ）
            (Some(_), _) => match ex_catalog::ranged(trimmed, &command) {
                Ranged::Takes => false,
                Ranged::Without => return Err(ParseError::NoRangeAllowed),
            },
        };
        // 行番号だけ（`:99`）は最後の行へ動く。ほかのコマンドは、最後の行を越える範囲なら何もしない
        // （`:4d` の打ち間違いで最後の行を消さない。Vim の E16 と同じ）
        // `:m` `:t` の行き先も同じ（`:m+1` を最後の行で）
        let beyond = explicit.is_some_and(|range| range.end > lines.last + 1)
            || matches!(command, Self::Move { to, .. } | Self::Copy { to, .. } if to > lines.last + 1);
        if beyond && !matches!(command, Self::Goto(_)) {
            return Err(ParseError::InvalidRange);
        }
        if writes_part {
            return Err(ParseError::PartialWrite);
        }
        Ok(command)
    }

    /// 範囲を読んだあとの残り（`rest`。コマンド名と引数）を読む。範囲は最後の行で切り詰めていない。
    /// `trimmed` は範囲を含めた入力全体。
    ///
    /// 受ける名前を足したら、`:` の候補の一覧（[`super::ex_catalog`]）にも載せる（`ex/catalog_tests.rs` が、
    /// ここと [`parse_tabs`]・[`parse_set`] の `match name` の腕を読んで突き合わせる）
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
        let current = lines.current..lines.current + 1;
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
        // `:q!` `:qa!` を尋ねずに捨てる頼みにするのは、名前のすぐあとが `!` のときだけ（`:q !` は Neovim の E488。
        // zz は `:q` `:qa` と同じく、失うものがあれば尋ねる）。範囲を付けたもの（`:'<,'>q!`）は、`parse` が E481 で断る
        let discards = after_name.trim_end_matches(is_space) == "!";
        // 書くコマンドの `!` は、読み取り専用のタブのファイルにも書く（`:w!` `:wq!` `:wa!`）
        let overwrite = || match argument {
            "" => Some(Overwrite::Unforced),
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
                    command: command.into(),
                },
                None => Self::External(command.into()),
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
            "qa" | "qall" | "quita" | "quitall" if discards => {
                Some(Self::Tabs(TabRequest::DiscardAll))
            }
            "qa" | "qall" | "quita" | "quitall" => bare(Self::Tabs(TabRequest::CloseAll)),
            "wqa" | "wqall" | "xa" | "xall" => overwrite().map(Self::WriteQuitAll),
            "sav" | "saveas" => {
                let (name, overwrite) = match argument.strip_prefix('!') {
                    Some(name) => (name, Overwrite::Forced),
                    None => (argument, Overwrite::Unforced),
                };
                let name = name.trim_matches(is_space);
                (!name.is_empty()).then(|| Self::SaveAs {
                    name: name.into(),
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
                    lines: explicit,
                    keys: keys.into(),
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
                    lines: explicit.unwrap_or(whole),
                    width,
                })
            }
            "reg" | "registers" | "di" | "display" => Some(Self::Registers(
                argument
                    .chars()
                    .filter(|ch| !is_space(*ch))
                    .collect::<String>()
                    .into(),
            )),
            "marks" => Some(Self::Marks),
            "pw" | "pwd" => bare(Self::WorkingDirectory),
            "r" | "read" => {
                let source = match argument.strip_prefix('!') {
                    Some(command) if !command.trim_matches(is_space).is_empty() => {
                        InsertSource::External(command.trim_matches(is_space).into())
                    }
                    Some(_) => return None,
                    None if argument.is_empty() => return None,
                    None => InsertSource::File(argument.into()),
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
            "w" | "write" => overwrite().map(Self::Write).or_else(|| {
                // 範囲の行だけを書く `:1,2w ファイル` `:'<,'>w ファイル` は受けない（テキスト全体を書いてしまうので）
                if explicit.is_some() {
                    return None;
                }
                let (name, overwrite) = match after_name.strip_prefix('!') {
                    Some(name) => (name, Overwrite::Forced),
                    None => (after_name, Overwrite::Unforced),
                };
                let name = name.trim_matches(is_space);
                // コマンドに渡す `:w !コマンド` と、足す `:w >> ファイル` は受けない
                let other_form = name.starts_with('!') || name.starts_with(">>");
                (!name.is_empty() && !other_form).then(|| Self::WriteCopy {
                    name: name.into(),
                    overwrite,
                })
            }),
            "q" | "quit" if discards => Some(Self::Discard),
            "q" | "quit" | "close" | "bd" | "bdelete" | "tabc" | "tabclose" => bare(Self::Quit),
            "wq" => overwrite().map(Self::WriteQuit),
            "x" | "xit" => overwrite().map(Self::Exit),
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
                let lines = explicit.unwrap_or(whole);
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
                let range = explicit.unwrap_or(whole);
                let matching = if invert {
                    Matching::NonMatching
                } else {
                    Matching::Matching
                };
                if matches!(command, "d" | "delete") {
                    return Some(Self::DeleteMatching {
                        lines: range,
                        pattern: pattern.into(),
                        delete: matching,
                    });
                }
                // 中のコマンドは、印の行ごとにその行をカーソルの行として読み直す（Vim と同じ。`.` `+1` `$` は
                // その行から）。ここでは読めるかと種類だけを決めるので、どの行からの範囲と行き先も届くよう、
                // 長いテキストの中ほどにいるものとして読む（`:g` を打った行で読むと、最後の行で打った `m+1` を
                // 範囲の外として断ってしまう）
                let anywhere = Lines {
                    current: usize::MAX / 4,
                    last: usize::MAX / 2,
                    marks: lines.marks.clone(),
                };
                // コマンドがなければ Vim は一致した行を並べて見せる（`:p`）。zz では読めないコマンドにする。
                // `:g` の中の `:g` は Vim でも使えない（E147）
                let command = match Self::parse(command, &anywhere) {
                    _ if command.is_empty() => return None,
                    Ok(Self::Normal { keys, .. }) => GlobalCommand::Normal(keys),
                    Ok(Self::Global { .. } | Self::DeleteMatching { .. }) | Err(_) => return None,
                    Ok(_) => GlobalCommand::Ex(command.into()),
                };
                Some(Self::Global {
                    lines: range,
                    pattern: pattern.into(),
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

/// タブ（バッファ）を扱うコマンド: `:ls` `:bn` `:bp` `:b 3` `:b#` `:enew` `:e ファイル`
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
        // `#` は前に選んでいたタブ（Vim の alternate file。`Ctrl-^` と同じ）
        "b" | "buffer" | "e" | "edit" if argument == "#" => Some(TabRequest::Alternate),
        "b" | "buffer" | "tabn" | "tabnext" => number(),
        "enew" | "tabnew" | "tabe" | "tabedit" | "new" if argument.is_empty() => {
            Some(TabRequest::New)
        }
        "e" | "edit" | "tabe" | "tabedit" | "tabnew" | "new" if !argument.is_empty() => {
            Some(TabRequest::Edit(argument.into()))
        }
        // 引数（`:help dd` の項目）は見ない。キーの一覧を開いて、その中を検索してもらう
        "h" | "help" => Some(TabRequest::Keys),
        // 引数なしなら次のスタイルへ。知らない名前は読めない
        "tabstyle" => match argument {
            "" => Some(TabRequest::Style(None)),
            name => TabStyle::CHOICES
                .iter()
                .find(|(choice, _)| *choice == name)
                .map(|&(_, style)| TabRequest::Style(Some(style))),
        },
        _ => None,
    }
}

/// `:retab 4` `:set ts=4` の幅
fn tab_width(text: &str) -> Option<TabWidth> {
    text.parse::<usize>().ok().and_then(TabWidth::new)
}

/// `:m` `:t` `:co` の行き先。移した先の上にある行の数（`0` なら先頭。`:m0` `:m-2` など）。マークが付いていなければ
/// `None`（読めないコマンド）
fn parse_target(argument: &str, lines: &Lines) -> Option<usize> {
    let (line, rest) = address(argument, lines)?;
    rest.is_empty().then_some(())?;
    line.ok()
}

fn parse_set(argument: &str) -> Option<ExCommand> {
    // zz の字下げの幅はタブの幅と同じ 1 つなので、`:set sw` も同じ幅を変える
    for prefix in ["ts=", "tabstop=", "sw=", "shiftwidth="] {
        if let Some(width) = argument.strip_prefix(prefix) {
            return tab_width(width).map(ExCommand::SetTabStop);
        }
    }
    for prefix in ["tw=", "textwidth="] {
        if let Some(width) = argument.strip_prefix(prefix) {
            return width.parse().ok().map(ExCommand::SetTextWidth);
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
        "preview" => VimOption::Preview,
        "syn" | "syntax" => VimOption::Highlight,
        "mask" => VimOption::Mask,
        _ => return None,
    };
    Some(ExCommand::Set(option, toggle))
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod tests;
