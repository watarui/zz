//! `:` で打った Ex コマンドを読む関数（[`parse`]。文字列 → [`ExCommand`]）と、当てる関数（[`apply()`]。
//! [`ExCommand`] → [`super::step::Step`]）。
//!
//! 読む関数はテキストを見ず、今の様子（[`Scene`]: カーソルの行・最後の行・印）だけで読む。行の範囲は、読むときに
//! 0 始まりの半開区間に直し、テキストの中にあることを確かめる（越えれば E16）。当てる関数は、ほかのコマンドと
//! 同じく `Step` を返す（テキストを変える Ex は `Change::Edits`、Shell に頼むものは `Effect::App`）。
//!
//! パターンを使うコマンド（`:s` `:&` `:&&` `:g` `:v`）は、まだ読まない（[`uses_pattern`]）。

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "コマンドラインから読む関数と当てる関数を呼ぶまで、本番のコードからは使わない"
    )
)]

use std::ops::Range;
use std::sync::Arc;

use super::command::Joining;
use super::mark::Marks;
use super::notice::Notice;
use super::text::indent::Shift;
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis};
use crate::pattern::CaseSensitivity;
use crate::user_text::UserText;

mod address;
mod apply;
mod catalog;
mod renumber;
mod request;

use address::{address, parse_range};
use catalog::Ranged;

#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "コマンドラインから当てる関数を呼ぶまで、本番のコードからは使わない"
    )
)]
pub(super) use apply::apply;
#[expect(
    unused_imports,
    reason = "編集のあとで行と印を追う所（コマンドラインと印）から呼ぶまで、使わない"
)]
pub(super) use renumber::shifted;
pub use request::{AppRequest, InsertSource, Overwrite, TabRequest, Toggle, VimOption};

/// 読み終えた Ex コマンド。行の範囲は、読むときに 0 始まりの半開区間（空でない）に直し、テキストの中にあることを
/// 確かめてある
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    /// 空の `:`（何もしない）
    Nothing,
    /// `:10` `:$`（最後の行を越えたら最後の行）
    Goto(usize),
    /// `:d`
    Delete(Range<usize>),
    /// `:y`
    Yank(Range<usize>),
    /// `:j` `:j!`（1 行だけなら次の行と。次の行がなければ 1 行のまま）
    Join {
        lines: Range<usize>,
        joining: Joining,
    },
    /// `:>` `:<`（`:>>` のように重ねると回数）
    Shift {
        lines: Range<usize>,
        direction: Shift,
        times: usize,
    },
    /// `:m {行}`。`before` は「この行の前に入れる」（0 〜 行数。`:m0` なら 0、`:m$` なら行数）。移す行の中は
    /// 指さない（E134）
    Move {
        lines: Range<usize>,
        before: usize,
    },
    /// `:t {行}` `:co {行}`。`before` は [`ExCommand::Move`] と同じ
    Copy {
        lines: Range<usize>,
        before: usize,
    },
    /// `:sort`
    Sort(Range<usize>, SortOptions),
    /// `:retab` `:retab 4`（タブを空白に直す。幅を書けば、直したあとでタブの幅も変える）
    Retab {
        lines: Range<usize>,
        width: Option<TabWidth>,
    },
    /// `:norm キー`。範囲がなければ `lines` は `None`（今のカーソルで 1 度押す）
    Normal {
        lines: Option<Range<usize>>,
        keys: Arc<[KeyInput]>,
    },
    /// `:nohlsearch`: 検索の強調を消す（次に探すまで）
    NoHighlight,
    Undo,
    Redo,
    /// `:set ignorecase` `:set nosmartcase` `:set ic!`
    SetCase(CaseOption, Toggle),
    /// `:reg` `:di`（`:reg a0` なら書いた名前のレジスタだけ。空なら全部）
    Registers(UserText),
    /// `:marks`
    Marks,
    /// Shell に頼むもの
    App(AppRequest),
}

/// 検索で大文字小文字をどう扱うかの設定（Vim の `ignorecase` と `smartcase`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseOption {
    IgnoreCase,
    SmartCase,
}

/// `:sort` の指定（`!` で逆順、`n` で数の順、`i` で大文字小文字を区別しない、`u` で同じ行を 1 つにする）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortOptions {
    pub order: SortOrder,
    pub key: SortKey,
    pub case: CaseSensitivity,
    pub duplicates: Duplicates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    /// `:sort!`
    Descending,
}

/// 何で比べて並べるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// 行の文字列
    Text,
    /// 行の中の最初の整数（`n`。数のない行は前へ）
    Number,
}

/// 並べたあとで隣り合う同じ行をどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duplicates {
    Kept,
    /// `u`: 最初の 1 行だけを残す
    Removed,
}

/// 読むときに要る、今の様子
#[derive(Debug, Clone)]
pub struct Scene<'a> {
    /// カーソルの行
    pub current: usize,
    /// 最後の行（テキストが改行で終わるなら、その後ろの空の行は数えない）
    pub last: usize,
    /// `'a`〜`'z` と `''` の行
    pub marks: &'a Marks,
    /// 直前の選択の行（`'<` から `'>` まで。空でない）
    pub selected: Option<Range<usize>>,
}

/// どこで当てるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Within {
    /// コマンドラインで打った（`@:` も）
    Typed,
    /// `:g` が一致した行ごとに当てる。行ごとの知らせを出さず、飛ぶ前の位置を覚えない（Neovim と同じ）
    Global,
}

/// 読めなかったわけ（[`ParseError::notice`] で知らせにする）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseError {
    /// 知らないコマンドか、引数が不正（E492）
    Unknown,
    /// 範囲か行き先が最後の行を越える（E16）
    InvalidRange,
    /// 範囲に使った印が付いていない（E20）
    MarkNotSet,
    /// 範囲を受けないコマンドに範囲を付けた（E481）
    NoRangeAllowed,
    /// 名前のない `:w` `:wq` `:x` に、テキストの一部の行の範囲を付けた（E140。範囲の行だけを書く処理はない）
    PartialWrite,
    /// `:m` の行き先が移す行の中（E134）
    MoveIntoItself,
}

impl ParseError {
    /// 打った文字列 `input`（前後の空白を除いたもの）を読めなかった知らせ
    fn notice(self, input: &str) -> Notice {
        match self {
            Self::Unknown => Notice::NotAnEditorCommand(input.into()),
            Self::InvalidRange => Notice::InvalidRange,
            Self::MarkNotSet => Notice::MarkNotSet,
            Self::NoRangeAllowed => Notice::NoRangeAllowed,
            Self::PartialWrite => Notice::PartialWrite,
            Self::MoveIntoItself => Notice::MoveIntoItself,
        }
    }
}

impl ExCommand {
    /// テキストを編集（`Change::Edits`）で変えるか（`:g` の中で受けるコマンドを決めるのに使う）。Shell が変える
    /// `:r` `:{範囲}!` と、元に戻す・やり直すは含めない
    #[must_use]
    pub const fn changes_text(&self) -> bool {
        match self {
            Self::Delete(_)
            | Self::Join { .. }
            | Self::Shift { .. }
            | Self::Move { .. }
            | Self::Copy { .. }
            | Self::Sort(..)
            | Self::Retab { .. } => true,
            Self::Nothing
            | Self::Goto(_)
            | Self::Yank(_)
            | Self::Normal { .. }
            | Self::NoHighlight
            | Self::Undo
            | Self::Redo
            | Self::SetCase(..)
            | Self::Registers(_)
            | Self::Marks
            | Self::App(_) => false,
        }
    }
}

/// 打った Ex コマンド `input` を、今の様子 `scene` で読む。読めなければ、そのわけの知らせ（E492・E16・E20・
/// E481・E140・E134。どれも Neovim と同じ順で決める）
pub fn parse(input: &str, scene: &Scene<'_>) -> Result<ExCommand, Notice> {
    let trimmed = input.trim_matches(is_space);
    checked(trimmed, scene).map_err(|error| error.notice(trimmed))
}

fn checked(trimmed: &str, scene: &Scene<'_>) -> Result<ExCommand, ParseError> {
    let (explicit, rest) = parse_range(trimmed, scene)?;
    let command = parse_body(trimmed, explicit.clone(), rest, scene).ok_or(ParseError::Unknown)?;
    let whole = 0..scene.last + 1;
    let writes_part = match (&explicit, &command) {
        (None, _) | (Some(_), ExCommand::Goto(_)) => false,
        // 書くコマンドは、テキスト全体の範囲（`:%w`）なら範囲のないときと同じに書く。一部の行なら、最後の行を
        // 越えるか（E16）を見てから断る（Neovim と同じ順）
        (
            Some(range),
            ExCommand::App(
                AppRequest::Write(_) | AppRequest::WriteAndClose(_) | AppRequest::Exit(_),
            ),
        ) => *range != whole,
        // 範囲を受けるかは `:` の候補の一覧の行で決める。受けないなら、範囲の正しさより先に断る（Neovim と同じ）
        (Some(_), _) => match catalog::ranged(trimmed, &command) {
            Ranged::Takes => false,
            Ranged::Without => return Err(ParseError::NoRangeAllowed),
        },
    };
    // 行番号だけ（`:99`）は最後の行へ動く。ほかのコマンドは、最後の行を越える範囲なら何もしない（`:4d` の打ち
    // 間違いで最後の行を消さない。Vim の E16 と同じ）。`:m` `:t` の行き先も同じ（`:m+1` を最後の行で）
    let beyond = explicit.is_some_and(|range| range.end > whole.end)
        || matches!(command,
            ExCommand::Move { before, .. } | ExCommand::Copy { before, .. } if before > whole.end);
    if beyond && !matches!(command, ExCommand::Goto(_)) {
        return Err(ParseError::InvalidRange);
    }
    if writes_part {
        return Err(ParseError::PartialWrite);
    }
    if let ExCommand::Move { lines, before } = &command
        && lines.start < *before
        && *before < lines.end
    {
        return Err(ParseError::MoveIntoItself);
    }
    Ok(command)
}

/// パターンを使うコマンド（`:s` `:&` `:&&` `:g` `:v`）か。範囲を除いた本体 `body` と、その頭の名前 `name` で決める。
/// まだ読まない（読む関数は、パターンの型と一緒に足す）ので、[`parse`] は読めないコマンド（E492）にする
fn uses_pattern(body: &str, name: &str) -> bool {
    body.starts_with('&') || matches!(name, "s" | "substitute" | "g" | "global" | "v" | "vglobal")
}

/// 範囲を読んだあとの残り（`rest`。コマンド名と引数）を読む。範囲 `explicit` は最後の行で切り詰めていない。
/// `trimmed` は範囲を含めた入力全体。
///
/// 受ける名前を足したら、`:` の候補の一覧（[`catalog`]）にも載せる（`ex/catalog_tests.rs` が、ここと
/// [`parse_tabs`]・[`parse_set`] の `match name` の腕を読んで突き合わせる）
#[expect(
    clippy::too_many_lines,
    reason = "コマンド名ごとの分岐を 1 つの match に並べる"
)]
fn parse_body(
    trimmed: &str,
    explicit: Option<Range<usize>>,
    rest: &str,
    scene: &Scene<'_>,
) -> Option<ExCommand> {
    let current = scene.current..scene.current + 1;
    let whole = 0..scene.last + 1;
    let body = rest.trim_matches(is_space);

    if body.is_empty() {
        // 範囲だけなら、その最後の行へ動く（`:10` `:$`）
        return Some(explicit.map_or(ExCommand::Nothing, |range| {
            ExCommand::Goto((range.end - 1).min(scene.last))
        }));
    }
    let name_len = body
        .char_indices()
        .find(|(_, ch)| !ch.is_alphabetic())
        .map_or(body.len(), |(at, _)| at);
    let (name, after_name) = body.split_at(name_len);
    if uses_pattern(body, name) {
        return None;
    }
    let argument = after_name.trim_matches(is_space);
    let bare = |command: ExCommand| (argument.is_empty() || argument == "!").then_some(command);
    let app = ExCommand::App;
    // `:q!` `:qa!` を尋ねずに捨てる頼みにするのは、名前のすぐあとが `!` のときだけ（`:q !` は Neovim の E488。
    // zz は `:q` `:qa` と同じく、失うものがあれば尋ねる）。範囲を付けたもの（`:'<,'>q!`）は E481 で断る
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
        return Some(app(match explicit {
            Some(lines) => AppRequest::Filter {
                lines,
                command: command.into(),
            },
            None => AppRequest::RunExternal(command.into()),
        }));
    }
    let target = || parse_target(argument, scene);
    match name {
        "wa" | "wall" => {
            overwrite().map(|overwrite| app(AppRequest::Tabs(TabRequest::WriteAll(overwrite))))
        }
        "qa" | "qall" | "quita" | "quitall" if discards => {
            Some(app(AppRequest::Tabs(TabRequest::DiscardAll)))
        }
        "qa" | "qall" | "quita" | "quitall" => bare(app(AppRequest::Tabs(TabRequest::CloseAll))),
        "wqa" | "wqall" | "xa" | "xall" => overwrite()
            .map(|overwrite| app(AppRequest::Tabs(TabRequest::WriteAndCloseAll(overwrite)))),
        "sav" | "saveas" => {
            let (name, overwrite) = match argument.strip_prefix('!') {
                Some(name) => (name, Overwrite::Forced),
                None => (argument, Overwrite::Unforced),
            };
            let name = name.trim_matches(is_space);
            (!name.is_empty()).then(|| {
                app(AppRequest::SaveAs {
                    name: name.into(),
                    overwrite,
                })
            })
        }
        "e" | "edit" if argument == "!" => Some(app(AppRequest::Revert)),
        "m" | "move" => Some(ExCommand::Move {
            lines: range(),
            before: target()?,
        }),
        "t" | "co" | "copy" => Some(ExCommand::Copy {
            lines: range(),
            before: target()?,
        }),
        "norm" | "normal" => {
            let keys = after_name.strip_prefix('!').unwrap_or(after_name);
            let keys = keys.strip_prefix(is_space).unwrap_or(keys);
            (!keys.is_empty()).then(|| ExCommand::Normal {
                lines: explicit,
                keys: typed_keys(keys),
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
            Some(ExCommand::Retab {
                lines: explicit.unwrap_or(whole),
                width,
            })
        }
        "reg" | "registers" | "di" | "display" => Some(ExCommand::Registers(
            argument
                .chars()
                .filter(|ch| !is_space(*ch))
                .collect::<String>()
                .into(),
        )),
        "marks" => Some(ExCommand::Marks),
        "r" | "read" => {
            let source = match argument.strip_prefix('!') {
                Some(command) if !command.trim_matches(is_space).is_empty() => {
                    InsertSource::External(command.trim_matches(is_space).into())
                }
                Some(_) => return None,
                None if argument.is_empty() => return None,
                None => InsertSource::File(argument.into()),
            };
            // 既定はカーソルの行（範囲があればその最後の行）の下。`:0r` は先頭に差し込む
            let at = match &explicit {
                Some(range) if range.end == 1 && trimmed.starts_with('0') => 0,
                Some(range) => range.end,
                None => current.end,
            };
            Some(app(AppRequest::InsertLines { source, at }))
        }
        "w" | "write" => overwrite()
            .map(|overwrite| app(AppRequest::Write(overwrite)))
            .or_else(|| {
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
                (!name.is_empty() && !other_form).then(|| {
                    app(AppRequest::WriteCopy {
                        name: name.into(),
                        overwrite,
                    })
                })
            }),
        "q" | "quit" if discards => Some(app(AppRequest::Discard)),
        "q" | "quit" | "close" | "bd" | "bdelete" | "tabc" | "tabclose" => {
            bare(app(AppRequest::Close))
        }
        "wq" => overwrite().map(|overwrite| app(AppRequest::WriteAndClose(overwrite))),
        "x" | "xit" => overwrite().map(|overwrite| app(AppRequest::Exit(overwrite))),
        "u" | "undo" => argument.is_empty().then_some(ExCommand::Undo),
        "red" | "redo" => argument.is_empty().then_some(ExCommand::Redo),
        name if abbreviates(name, "noh", "nohlsearch") => {
            argument.is_empty().then_some(ExCommand::NoHighlight)
        }
        "d" | "delete" => argument.is_empty().then(|| ExCommand::Delete(range())),
        "y" | "yank" => argument.is_empty().then(|| ExCommand::Yank(range())),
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
                range.start..(range.start + 2).min(whole.end).max(range.end)
            };
            Some(ExCommand::Join { lines, joining })
        }
        "sor" | "sort" => {
            let order = if after_name.starts_with('!') {
                SortOrder::Descending
            } else {
                SortOrder::Ascending
            };
            let flags = argument.strip_prefix('!').unwrap_or(argument);
            let letters: Vec<char> = flags.chars().filter(|ch| !ch.is_whitespace()).collect();
            if !letters.iter().all(|ch| "nui".contains(*ch)) {
                return None;
            }
            let options = SortOptions {
                order,
                key: if letters.contains(&'n') {
                    SortKey::Number
                } else {
                    SortKey::Text
                },
                case: if letters.contains(&'i') {
                    CaseSensitivity::Insensitive
                } else {
                    CaseSensitivity::Sensitive
                },
                duplicates: if letters.contains(&'u') {
                    Duplicates::Removed
                } else {
                    Duplicates::Kept
                },
            };
            Some(ExCommand::Sort(explicit.unwrap_or(whole), options))
        }
        "set" | "se" => parse_set(argument),
        "" => {
            // `:>` `:<` `:>>`
            let first = body.chars().next()?;
            let direction = match first {
                '>' => Shift::Indent,
                '<' => Shift::Outdent,
                _ => return None,
            };
            body.chars()
                .all(|ch| ch == first)
                .then(|| ExCommand::Shift {
                    lines: range(),
                    direction,
                    times: body.chars().count(),
                })
        }
        _ => parse_tabs(name, argument).map(|request| app(AppRequest::Tabs(request))),
    }
}

/// `name` がコマンドの名前を縮めたものか（`short` 以上の長さで、`full` の頭と同じ。`:nohl` は `:nohlsearch`）
fn abbreviates(name: &str, short: &str, full: &str) -> bool {
    name.starts_with(short) && full.starts_with(name)
}

fn is_space(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// `:norm` のキー: 打った文字を 1 つずつ、修飾なしの文字のキーにする（時刻は持たない）
fn typed_keys(keys: &str) -> Arc<[KeyInput]> {
    keys.chars()
        .map(|ch| KeyInput::plain(Key::Char(ch), Millis::default()))
        .collect()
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
        // `#` は前に選んでいたタブ（Vim の alternate file）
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
        _ => None,
    }
}

/// `:retab 4` `:set ts=4` の幅
fn tab_width(text: &str) -> Option<TabWidth> {
    text.parse::<usize>().ok().and_then(TabWidth::new)
}

/// `:m` `:t` `:co` の行き先: この行の前に入れる（`0` なら先頭。`:m0` `:m-2` など）。印が付いていなければ
/// `None`（読めないコマンド）
fn parse_target(argument: &str, scene: &Scene<'_>) -> Option<usize> {
    let (line, rest) = address(argument, scene)?;
    rest.is_empty().then_some(())?;
    line.ok()
}

fn parse_set(argument: &str) -> Option<ExCommand> {
    // zz の字下げの幅はタブの幅と同じ 1 つなので、`:set sw` も同じ幅を変える
    for prefix in ["ts=", "tabstop=", "sw=", "shiftwidth="] {
        if let Some(width) = argument.strip_prefix(prefix) {
            return tab_width(width).map(|width| ExCommand::App(AppRequest::SetTabWidth(width)));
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
        _ => return None,
    };
    Some(ExCommand::App(AppRequest::SetOption(option, toggle)))
}

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod tests;
