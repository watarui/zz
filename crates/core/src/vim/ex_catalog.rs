//! `:` を押したときに候補として並べる Ex コマンドの一覧と、その絞り込み。
//!
//! 読み取り（`ExCommand::parse`）が受け付けるものを、見せる名前と説明つきで並べる。読み取りが受ける名前は、
//! どれもこの一覧のどこか（見せる名前・ほかの名前・近いコマンド）に載せる（突き合わせるのは `vim/ex/catalog_tests.rs`）。
//! 一覧にないものも打てば実行できる（候補の先頭に「そのまま実行」を出すのは `app::ex_palette`）。
//! キーの台帳（`app::key_ledger`）もこの一覧を並べ、Neovim との関係（[`ExEntry::origin`]）を出す。
//! 実行した Ex コマンドの行の名前（ログの `ex.ran` の行に書く。[`catalog_name`]・[`FOLDED`]）も、この一覧の行で決める。

use super::effect::{TabRequest, VimOption};
use super::ex::{ExCommand, Matching, ShiftDirection};
use super::keymap::Origin;

/// 候補の 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExEntry {
    /// 見せる名前（`:` のあと）。範囲や引数の書き方の例を含めてよい
    pub name: &'static str,
    /// 同じコマンドのほかの名前（`buffers` など）。探すときに一致させ、そのまま打てばこの行を選ぶ
    pub aliases: &'static [&'static str],
    /// 探すときに一致させる、することの違う近いコマンド（`set nowrap` `&&` など）。そのまま打っても
    /// この行は選ばず、打ったものを実行する（[`Self::name`] を実行すると、打ったものと違うことをするため）
    pub related: &'static [&'static str],
    /// 説明（英語。Shell が今の言語に訳す）
    pub description: &'static str,
    /// 続けて引数を打つもの（選んでも実行せず、名前を入力欄に入れる）
    pub argument: Option<&'static str>,
    /// 範囲を受け付けるか（既定は [`Ranged::Without`]）
    pub ranged: Ranged,
    /// Neovim の同じ名前のコマンドとの関係（キーの台帳に出す。既定は [`Origin::Neovim`]）
    pub origin: Origin,
}

/// Ex コマンドが範囲（`.,.+2` `%` `'<,'>` など）を受け付けるか。読み取り（`ExCommand::parse`）は、受け付けない
/// コマンドに範囲を付けたら E481 で断る（名前のない `:w` `:wq` `:x` は E140）。`:` のパレットで範囲を打ってから
/// 一覧の行を選んだとき、受け付けるコマンドなら打った範囲を残す（`app::ex_palette`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranged {
    /// 範囲の行に当てる（`:d` `:s` `:norm` など。`:r` は範囲の最後の行の下に入れる）
    Takes,
    /// 範囲を使わない（`:w` `:e` など）。見せる名前に範囲を含む行（`:%s`・`:10`）もこちら（パレットでは打った範囲を落とす）
    Without,
}

impl ExEntry {
    /// Neovim にもあるが、することが違う。理由は英語の `crate::text!`
    const fn differs(self, reason: &'static str) -> Self {
        Self {
            origin: Origin::Differs(reason),
            ..self
        }
    }

    /// zz だけのコマンド。理由は英語の `crate::text!`
    const fn own(self, reason: &'static str) -> Self {
        Self {
            origin: Origin::Own(reason),
            ..self
        }
    }

    /// することの違う近いコマンド（[`Self::related`]）
    const fn with_related(self, related: &'static [&'static str]) -> Self {
        Self { related, ..self }
    }

    /// 範囲を受け付ける（[`Ranged::Takes`]）
    const fn takes_range(self) -> Self {
        Self {
            ranged: Ranged::Takes,
            ..self
        }
    }
}

const fn entry(
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
) -> ExEntry {
    ExEntry {
        name,
        aliases,
        related: &[],
        description,
        argument: None,
        ranged: Ranged::Without,
        origin: Origin::Neovim,
    }
}

const fn with_argument(
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
    argument: &'static str,
) -> ExEntry {
    ExEntry {
        name,
        aliases,
        related: &[],
        description,
        argument: Some(argument),
        ranged: Ranged::Without,
        origin: Origin::Neovim,
    }
}

/// バッファを扱うコマンドの理由（zz のバッファはタブ）
const BUFFERS_ARE_TABS: &str = crate::text!(
    "zz has a tab for each buffer, so the buffer commands and the tab commands do the same"
);
/// パターンを書くコマンドの理由
const RUST_REGEX: &str =
    crate::text!("Patterns use the Rust regex syntax (as in the find bar), not the Vim one");
/// すべてのタブを閉じるコマンドの理由
const CLOSES_TABS: &str =
    crate::text!("Closes the tabs that are not pinned. The app keeps running");
/// `:tabstyle` の理由
const TAB_STYLE: &str = crate::text!(
    "The tab bar of zz. An Ex command rather than a key: it is rarely changed, and : lists it as you type"
);

/// 並べる順（よく使うものを先に）
pub const EX_COMMANDS: &[ExEntry] = &[
    entry("w", &["write"], crate::text!("Save")),
    entry("q", &["quit", "close"], crate::text!("Close tab")),
    entry("wq", &[], crate::text!("Save and close tab")),
    entry(
        "ls",
        &["buffers", "files"],
        crate::text!("Search tabs and files"),
    )
    .differs(crate::text!(
        "Opens the search for tabs and files instead of printing a list (pick one to go there)"
    )),
    entry(
        "bn",
        &["bnext", "tabn", "tabnext"],
        crate::text!("Next tab"),
    )
    .differs(BUFFERS_ARE_TABS),
    entry(
        "bp",
        &[
            "bprevious",
            "bN",
            "bNext",
            "tabp",
            "tabprevious",
            "tabN",
            "tabNext",
        ],
        crate::text!("Previous tab"),
    )
    .differs(BUFFERS_ARE_TABS),
    with_argument(
        "b",
        &["buffer"],
        crate::text!("Go to tab by number (:b 3). :b# goes back to the tab you came from"),
        "b ",
    )
    .differs(BUFFERS_ARE_TABS),
    entry("enew", &["tabnew", "new"], crate::text!("New tab")).differs(BUFFERS_ARE_TABS),
    with_argument(
        "e",
        &["edit", "tabe", "tabedit"],
        crate::text!("Open a file (:e ~/memo.txt)"),
        "e ",
    )
    .differs(BUFFERS_ARE_TABS),
    entry(
        "bd",
        &["bdelete", "tabc", "tabclose"],
        crate::text!("Close tab"),
    )
    .differs(BUFFERS_ARE_TABS),
    with_argument(
        "s",
        &["substitute"],
        crate::text!("Replace (:s/old/new/g, :%s for the whole file)"),
        "s/",
    )
    .differs(RUST_REGEX)
    .takes_range(),
    with_argument(
        "%s",
        &["substitute"],
        crate::text!("Replace in the whole file (:%s/old/new/g)"),
        "%s/",
    )
    .differs(RUST_REGEX),
    with_argument(
        "g",
        &["global"],
        crate::text!("Run a command on matching lines (:g/word/d, :g/word/s/a/b/)"),
        "g/",
    )
    .differs(RUST_REGEX)
    .takes_range(),
    with_argument(
        "v",
        &["vglobal"],
        crate::text!("Run a command on non-matching lines (:v/word/d)"),
        "v/",
    )
    .differs(RUST_REGEX)
    .takes_range(),
    entry(
        "sort",
        &["sor"],
        crate::text!("Sort lines (u removes duplicates, ! reverses)"),
    )
    .takes_range(),
    entry(
        "d",
        &["delete"],
        crate::text!("Delete lines (accepts a range)"),
    )
    .takes_range(),
    entry("y", &["yank"], crate::text!("Copy lines")).takes_range(),
    entry("j", &["join"], crate::text!("Join lines")).takes_range(),
    entry(">", &[], crate::text!("Indent")).takes_range(),
    entry("<", &[], crate::text!("Outdent")).takes_range(),
    entry("u", &["undo"], crate::text!("Undo")),
    entry("red", &["redo"], crate::text!("Redo")),
    entry(
        "noh",
        &["nohlsearch"],
        crate::text!("Clear search highlight"),
    ),
    entry(
        "10",
        &[],
        crate::text!("Go to that line (:$ for the last line)"),
    ),
    entry(
        "set wrap",
        &[],
        crate::text!("Wrap lines (nowrap to turn off)"),
    )
    .with_related(&["set nowrap"]),
    entry(
        "set number",
        &["set nu"],
        crate::text!("Show line numbers (nonumber to hide)"),
    )
    .with_related(&["set nonumber"]),
    entry(
        "set list",
        &[],
        crate::text!("Show invisible characters (nolist to hide)"),
    )
    .with_related(&["set nolist"]),
    entry(
        "set table",
        &[],
        crate::text!("Show CSV / TSV as a table (notable for the text view)"),
    )
    .with_related(&["set notable"])
    .own(crate::text!("Switches CSV / TSV to the table view of zz")),
    entry(
        "set preview",
        &[],
        crate::text!("Show Markdown as a preview (nopreview for the text)"),
    )
    .with_related(&["set nopreview"])
    .own(crate::text!("Switches Markdown to the preview of zz")),
    entry(
        "set syntax",
        &["set syn"],
        crate::text!("Syntax highlighting (nosyntax to turn off)"),
    )
    .with_related(&["set nosyntax"])
    .own(crate::text!(
        "Turns the highlighting of zz on and off for the tab (large text opens without it). In Neovim, syntax names the syntax file"
    )),
    entry(
        "set mask",
        &[],
        crate::text!("Mask sensitive record fields (nomask to show them)"),
    )
    .with_related(&["set nomask"])
    .own(crate::text!(
        "Masks the sensitive fields of fixed-width records in the tab (on when a tab opens)"
    )),
    with_argument(
        "tabstyle",
        &[],
        crate::text!("Change the tab bar style (:tabstyle minimal, flexible or full)"),
        "tabstyle ",
    )
    .own(TAB_STYLE),
    entry("help", &["h"], crate::text!("Open Keys")).differs(crate::text!(
        "Opens the list of zz keys (which key does what, and how it differs from Neovim) instead of the Vim help"
    )),
    entry("wa", &["wall"], crate::text!("Save all tabs")),
    entry(
        "qa",
        &["qall", "quita", "quitall"],
        crate::text!("Close all tabs"),
    )
    .differs(CLOSES_TABS),
    entry(
        "wqa",
        &["xa", "wqall", "xall"],
        crate::text!("Save and close all tabs"),
    )
    .differs(CLOSES_TABS),
    entry(
        "x",
        &["xit"],
        crate::text!("Save if changed and close tab"),
    ),
    with_argument(
        "sav",
        &["saveas"],
        crate::text!("Save as (:sav ~/memo.txt)"),
        "sav ",
    ),
    entry("e!", &["edit!"], crate::text!("Discard changes and reload")),
    with_argument(
        "m",
        &["move"],
        crate::text!("Move lines (:m0 to the top, :m$ to the end)"),
        "m",
    )
    .takes_range(),
    with_argument(
        "t",
        &["co", "copy"],
        crate::text!("Copy lines (:t. below, :t0 to the top)"),
        "t",
    )
    .takes_range(),
    with_argument(
        "norm",
        &["normal"],
        crate::text!("Type keys on each line (:%norm A;)"),
        "norm ",
    )
    .takes_range(),
    entry(
        "retab",
        &["ret"],
        crate::text!("Convert tabs to spaces (:retab 2 also changes the width)"),
    )
    .takes_range(),
    entry(
        "reg",
        &["registers", "di", "display"],
        crate::text!("Show registers"),
    ),
    entry("marks", &[], crate::text!("List marks (m sets, ' jumps)")),
    entry("pwd", &["pw"], crate::text!("Folder of the current file")).differs(crate::text!(
        "zz has no working directory, so it shows the folder of the current file"
    )),
    with_argument(
        "r",
        &["read"],
        crate::text!("Insert a file (:r !date for command output)"),
        "r ",
    )
    .takes_range(),
    with_argument(
        "!",
        &[],
        crate::text!("Run a command (with a range, filters the lines through it)"),
        "!",
    )
    .takes_range(),
    entry(
        "&",
        &[],
        crate::text!("Repeat the last replace (&& keeps the flags)"),
    )
    .with_related(&["&&"])
    .takes_range(),
    entry(
        "set ignorecase",
        &["set ic"],
        crate::text!("Ignore case in search (noic to match case)"),
    )
    .with_related(&["set noic", "set smartcase", "set scs"]),
    entry("set tabstop=4", &["set ts=4"], crate::text!("Tab width")),
    entry(
        "set shiftwidth=4",
        &["set sw=4"],
        crate::text!("Indent width (>> <<)"),
    )
    .differs(crate::text!(
        "zz has one width for indenting and tabs, so this also changes the tab width (:set ts)"
    )),
    entry(
        "set textwidth=79",
        &["set tw=79"],
        crate::text!("Line width for gq and gw (0 means 79)"),
    ),
];

/// `:` のあとに打った文字（`text`）に合う候補。空なら全部。
///
/// 範囲（`%` `'<,'>` `3,5` `.,.+2`）を前に付けていても、そのあとのコマンド名で選ぶ
#[must_use]
pub fn matching(text: &str) -> Vec<&'static ExEntry> {
    let name = command_name(text).to_lowercase();
    if name.is_empty() {
        return EX_COMMANDS.iter().collect();
    }
    let hits = |candidate: &str| candidate.to_lowercase().starts_with(&name);
    EX_COMMANDS
        .iter()
        .filter(|entry| {
            std::iter::once(&entry.name)
                .chain(entry.aliases)
                .chain(entry.related)
                .any(|candidate| hits(candidate))
        })
        .collect()
}

/// 範囲（`%` `.` `$` `3,5` `'<,'>`、回数を付けた `:` が入れる `.,.+2`）を除いたコマンド名（空白と `/` より前）
fn command_name(text: &str) -> &str {
    let (_, rest) = split_range(text);
    rest.split([' ', '/']).next().unwrap_or_default()
}

/// 打った文字の頭の範囲（前の空白は除く）。範囲がなければ空
#[must_use]
pub fn typed_range(text: &str) -> &str {
    split_range(text).0
}

/// 打った文字を、頭の範囲（前の空白は除く）と残りに分ける
fn split_range(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let mut rest = text;
    loop {
        let mut chars = rest.chars();
        match chars.next() {
            // `'<` `'a` などの印は 2 文字で 1 つ
            Some('\'') => {
                chars.next();
                rest = chars.as_str();
            }
            Some(ch)
                if ch.is_ascii_digit() || matches!(ch, '%' | '.' | '$' | ',' | ';' | '+' | '-') =>
            {
                rest = chars.as_str();
            }
            _ => break,
        }
    }
    text.split_at(text.len() - rest.len())
}

/// 打った名前と違う行に寄せるもの 1 つ（[`FOLDED`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Folded {
    /// 打つもの（`:` のあとの、範囲を除いた名前。引数を続けるものも名前だけ）。一覧の行の見せる名前なら
    /// （`%s`）、その行のほかの名前も同じく寄せる
    pub typed: &'static str,
    /// 寄せる行の見せる名前（[`ExEntry::name`]）
    pub row: &'static str,
    /// 寄せるわけ
    pub reason: &'static str,
}

/// `no` を付けた `:set` の寄せ方のわけ
const TOGGLED: &str = "`no` を付けた形（`inv` や `!` で入れ替えるのも）は、同じ設定の入り切り。一覧も 1 行にまとめ、\
     `no` の形は近いコマンドに載せる";
/// `:set smartcase` の寄せ方のわけ
const WITH_IGNORE_CASE: &str = "`smartcase` は `ignorecase` と組で効く設定で、一覧も自分の行を持たず、\
     `set ignorecase` の行の近いコマンドに載せる（`set nosmartcase` も）";

/// 行の名前を引くとき（[`catalog_name`]）に、打った名前を持つ行でなく、ほかの行に寄せるもの。一覧の近いコマンド
/// （[`ExEntry::related`]）は、どれもここで載っている行に寄せる。ここにない名前は、その名前を見せる名前か
/// ほかの名前に持つ行にする（`:x` は `wq`、`:tabn` は `bn`、`:tabe` は `e`）
pub const FOLDED: &[Folded] = &[
    Folded {
        typed: "%s",
        row: "s",
        reason: "範囲は数えない（`:3,5s` も `:'<,'>s` も `s`）。一覧の `%s` の行は、ファイル全体の置換を\
                 探しやすくするための行で、することは `s` と同じ",
    },
    Folded {
        typed: "g!",
        row: "v",
        reason: "`:g!` は `:v` と同じ（一致しない行ごとに動かす）",
    },
    Folded {
        typed: "set nowrap",
        row: "set wrap",
        reason: TOGGLED,
    },
    Folded {
        typed: "set nonumber",
        row: "set number",
        reason: TOGGLED,
    },
    Folded {
        typed: "set nolist",
        row: "set list",
        reason: TOGGLED,
    },
    Folded {
        typed: "set notable",
        row: "set table",
        reason: TOGGLED,
    },
    Folded {
        typed: "set nopreview",
        row: "set preview",
        reason: TOGGLED,
    },
    Folded {
        typed: "set nosyntax",
        row: "set syntax",
        reason: TOGGLED,
    },
    Folded {
        typed: "set nomask",
        row: "set mask",
        reason: TOGGLED,
    },
    Folded {
        typed: "set noic",
        row: "set ignorecase",
        reason: TOGGLED,
    },
    Folded {
        typed: "set smartcase",
        row: "set ignorecase",
        reason: WITH_IGNORE_CASE,
    },
    Folded {
        typed: "set scs",
        row: "set ignorecase",
        reason: WITH_IGNORE_CASE,
    },
    Folded {
        typed: "&&",
        row: "&",
        reason: "`:&&` はフラグを引き継ぐ `:&`（Normal の `&` と同じ）。一覧も `&` の行の近いコマンドに載せる",
    },
];

/// 読んだ Ex コマンド `command`（打ったもの `input` を読んだもの）の、一覧の行の見せる名前（[`ExEntry::name`]。
/// ログの `ex.ran` の行と、範囲を受けるか（[`ranged`]）に使う）。空の `:` は `None`。
///
/// 読んだものの変種で引く（変種を足したら、ここで行を決めないとコンパイルが通らない）。1 つの変種が一覧の 2 行に
/// 当たる所（`:q` と `:bd`、`:set ts` と `:set sw`、`:b#` と `:e#` など）は、打った名前を持つ行にする。
/// 打った名前と違う行に寄せるもの（`:%s` は `s`、`:g!` は `v`、`:set nowrap` は `set wrap` など）は [`FOLDED`]
pub(super) fn catalog_name(input: &str, command: &ExCommand) -> Option<&'static str> {
    let body = typed_body(input);
    let name = typed_name(body);
    let typed = |listed: &str| listed == name;
    Some(match command {
        ExCommand::Nothing => return None,
        ExCommand::Goto(_) => "10",
        ExCommand::Delete(_) => "d",
        ExCommand::Yank(_) => "y",
        ExCommand::Sort(..) => "sort",
        ExCommand::DeleteMatching {
            delete: matching, ..
        }
        | ExCommand::Global { matching, .. } => match matching {
            Matching::Matching => "g",
            Matching::NonMatching => "v",
        },
        ExCommand::Shift { direction, .. } => match direction {
            ShiftDirection::Indent => ">",
            ShiftDirection::Outdent => "<",
        },
        ExCommand::Join { .. } => "j",
        ExCommand::Set(option, _) => match option {
            VimOption::Wrap => "set wrap",
            VimOption::LineNumbers => "set number",
            VimOption::Invisibles => "set list",
            VimOption::Table => "set table",
            VimOption::Preview => "set preview",
            VimOption::Highlight => "set syntax",
            VimOption::Mask => "set mask",
        },
        // `:&` `:&&`（引数のない `:s` も前の置換を繰り返すが、打った名前の `s` の行）
        ExCommand::RepeatSubstitute { .. } if body.starts_with('&') => "&",
        ExCommand::Substitute(_) | ExCommand::RepeatSubstitute { .. } => "s",
        ExCommand::Write(_) | ExCommand::WriteCopy { .. } => "w",
        ExCommand::Quit => named(["q", "bd"], typed),
        ExCommand::Discard => "q",
        ExCommand::WriteQuit(_) => "wq",
        ExCommand::Exit(_) => "x",
        ExCommand::Undo => "u",
        ExCommand::Redo => "red",
        ExCommand::NoHighlight => "noh",
        ExCommand::Tabs(request) => match request {
            TabRequest::List => "ls",
            TabRequest::Next => "bn",
            TabRequest::Previous => "bp",
            TabRequest::Go(_) => named(["b", "bn"], typed),
            TabRequest::Alternate => named(["b", "e"], typed),
            TabRequest::New => named(["enew", "e"], typed),
            TabRequest::Edit(_) => named(["e", "enew"], typed),
            TabRequest::WriteAll(_) => "wa",
            TabRequest::CloseAll | TabRequest::DiscardAll => "qa",
            TabRequest::Style(_) => "tabstyle",
            TabRequest::Keys => "help",
            // Ex コマンドでは作らない（`]B` だけ）
            TabRequest::Last => return None,
        },
        ExCommand::WriteQuitAll(_) => "wqa",
        ExCommand::SaveAs { .. } => "sav",
        ExCommand::Revert => "e!",
        ExCommand::Move { .. } => "m",
        ExCommand::Copy { .. } => "t",
        ExCommand::Normal { .. } => "norm",
        ExCommand::Retab { .. } => "retab",
        ExCommand::Registers(_) => "reg",
        ExCommand::Marks => "marks",
        ExCommand::WorkingDirectory => "pwd",
        ExCommand::Read { .. } => "r",
        ExCommand::External(_) | ExCommand::Filter { .. } => "!",
        ExCommand::SetCase(..) => "set ignorecase",
        ExCommand::SetTabStop(_) => {
            let option = set_option(body);
            named(["set tabstop=4", "set shiftwidth=4"], |listed| {
                set_option(listed) == option
            })
        }
        ExCommand::SetTextWidth(_) => "set textwidth=79",
    })
}

/// 読んだ Ex コマンド `command`（打ったもの `input` を読んだもの）が範囲を受けるか。[`catalog_name`] と同じ行の
/// [`ExEntry::ranged`] で決める（受けるかどうかの表は、この一覧の 1 つだけ）
pub(super) fn ranged(input: &str, command: &ExCommand) -> Ranged {
    catalog_name(input, command)
        .and_then(|name| EX_COMMANDS.iter().find(|entry| entry.name == name))
        .map_or(Ranged::Without, |entry| entry.ranged)
}

/// 2 つの行（見せる名前）のうち、`typed` に合う名前（見せる名前かほかの名前）を持つ行。2 つ目の行が持たなければ
/// 1 つ目の行
fn named(rows: [&'static str; 2], typed: impl Fn(&str) -> bool) -> &'static str {
    let [first, second] = rows;
    let lists = EX_COMMANDS
        .iter()
        .filter(|entry| entry.name == second)
        .flat_map(|entry| std::iter::once(&entry.name).chain(entry.aliases))
        .any(|listed| typed(listed));
    if lists { second } else { first }
}

/// 打った Ex コマンドの本体: 範囲（`%` `.` `$` `10` `3,5` `'<,'>` `'a` `+2`）と、その前後の空白を除いたもの
/// （`3,5 bd!` なら `bd!`。読み取りと同じく、範囲のあとの空白も除く）
fn typed_body(input: &str) -> &str {
    let mut rest = input.trim_start_matches([' ', '\t']);
    loop {
        let mut chars = rest.chars();
        match chars.next() {
            // `'<` `'a` などの印は 2 文字で 1 つ
            Some('\'') => {
                chars.next();
            }
            Some(ch) if ch.is_ascii_digit() || matches!(ch, '%' | '.' | '$' | ',' | '+' | '-') => {}
            _ => break,
        }
        rest = chars.as_str();
    }
    rest.trim_start_matches([' ', '\t'])
}

/// 本体の頭の英字の並び（コマンドの名前。`bd!` なら `bd`、`tabn3` なら `tabn`。`&&` `>` `!` では空）
fn typed_name(body: &str) -> &str {
    let end = body
        .find(|ch: char| !ch.is_alphabetic())
        .unwrap_or(body.len());
    &body[..end]
}

/// `:set` のオプションの名前（`set sw=4` なら `sw`）。`:set` でなければ空
fn set_option(body: &str) -> &str {
    let name = typed_name(body);
    if !matches!(name, "set" | "se") {
        return "";
    }
    body[name.len()..]
        .trim_start_matches([' ', '\t'])
        .split(['=', ' ', '\t', '!'])
        .next()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::ex::Lines;
    use super::*;

    fn commands(text: &str) -> Vec<&'static str> {
        matching(text).iter().map(|entry| entry.name).collect()
    }

    /// 同じことをするキーと Ex コマンドは、同じ説明（`ZZ` と `:x`）
    #[test]
    fn keys_that_run_an_ex_command_share_its_description() {
        use super::super::keymap::{Bound, KeyCommand, describe};
        let of = |name: &str| {
            EX_COMMANDS
                .iter()
                .find(|entry| entry.name == name)
                .map(|entry| entry.description)
        };
        assert_eq!(
            Some(describe(Bound::Command(KeyCommand::SaveAndClose))),
            of("x")
        );
    }

    #[test]
    fn filters_by_name_or_alias_prefix() {
        assert_eq!(matching("").len(), EX_COMMANDS.len());
        assert!(commands("bu").contains(&"ls"), "buffers の頭でも出る");
        assert!(commands("bu").contains(&"b"));
        assert_eq!(commands("wq"), ["wq", "wqa"]);
        assert!(
            commands("se")
                .iter()
                .all(|c| c.starts_with("set") || *c == "s" || *c == "%s")
        );
    }

    /// `:noh` から `:nohlsearch` までのどの長さで打っても、検索の強調を消す候補が出る
    #[test]
    fn every_abbreviation_of_nohlsearch_offers_it() {
        for end in 1..="nohlsearch".len() {
            let typed = &"nohlsearch"[..end];
            assert!(commands(typed).contains(&"noh"), "{typed}");
        }
    }

    #[test]
    fn matches_command_name_even_with_range() {
        assert!(commands("%s/a/b/").contains(&"s"));
        assert!(commands("'<,'>sort").contains(&"sort"));
        assert_eq!(commands("3,5d"), commands("d"));
        // 回数を付けた `:` が入れる範囲（`3:` の `.,.+2`）と、`+` `-` のずれも範囲（`'<,'>` と同じ扱い）
        assert_eq!(commands(".,.+2"), commands(""));
        assert_eq!(commands(".,.+2norm"), commands("norm"));
        assert_eq!(commands(".-1,+3s"), commands("s"));
    }

    /// 引数を続けないコマンドは、見せる名前でも、ほかの名前でも、近いコマンドでも、打てば実行できる（読み取りが受け付ける）
    #[test]
    fn every_name_without_an_argument_runs() {
        let lines = super::super::ex::Lines {
            current: 0,
            last: 20,
            marks: Vec::new(),
        };
        for entry in EX_COMMANDS.iter().filter(|entry| entry.argument.is_none()) {
            let names = std::iter::once(&entry.name)
                .chain(entry.aliases)
                .chain(entry.related);
            for name in names {
                assert!(
                    super::super::ex::ExCommand::parse(name, &lines).is_ok(),
                    "{name} ({})",
                    entry.name
                );
            }
        }
    }

    /// Neovim と違うコマンド・zz だけのコマンドには理由がある。zz だけの `:tabstyle` も並ぶ
    #[test]
    fn commands_unlike_neovim_have_a_reason() {
        for entry in EX_COMMANDS {
            assert!(
                entry
                    .origin
                    .reason()
                    .is_none_or(|reason| !reason.trim().is_empty()),
                "{}",
                entry.name
            );
        }
        let entry = EX_COMMANDS.iter().find(|entry| entry.name == "tabstyle");
        assert!(entry.is_some_and(|entry| matches!(entry.origin, Origin::Own(_))));
    }

    /// 引数を続ける行の、見せる名前とそのあとに続ける引数の例（`ex/catalog_tests.rs` と同じ例）
    const ARGUMENTS: &[(&str, &str)] = &[
        ("b", " 2"),
        ("e", " memo.txt"),
        ("s", "/a/b/"),
        ("%s", "/a/b/"),
        ("g", "/a/d"),
        ("v", "/a/d"),
        ("tabstyle", " minimal"),
        ("sav", " memo.txt"),
        ("m", "0"),
        ("t", "0"),
        ("norm", " x"),
        ("r", " memo.txt"),
        ("!", "date"),
    ];

    fn lines() -> Lines {
        Lines {
            current: 2,
            last: 20,
            marks: vec![('a', 4), ('<', 1), ('>', 2)],
        }
    }

    /// `input` を読んで、一覧の行の名前を引く（読めなければ落ちる）
    fn row_name(input: &str) -> Option<&'static str> {
        let command = ExCommand::parse(input, &lines()).expect(input);
        catalog_name(input, &command)
    }

    /// 見せる名前が `row` の行の引数の例（[`ARGUMENTS`] になければ空）
    fn argument(row: &str) -> &'static str {
        ARGUMENTS
            .iter()
            .find(|(listed, _)| *listed == row)
            .map_or("", |(_, argument)| argument)
    }

    /// 一覧のどの行も、見せる名前とほかの名前を読ませると、その行の名前になる（行ごと [`FOLDED`] に寄せる行は、
    /// 寄せた先の行で）
    #[test]
    fn every_row_counts_its_names_as_itself() {
        for entry in EX_COMMANDS {
            if entry.argument.is_some() {
                assert!(
                    ARGUMENTS.iter().any(|(name, _)| *name == entry.name),
                    "ARGUMENTS に引数の例がない: {}",
                    entry.name
                );
            }
            let expected = FOLDED
                .iter()
                .find(|folded| folded.typed == entry.name)
                .map_or(entry.name, |folded| folded.row);
            let argument = entry.argument.map_or("", |_| argument(entry.name));
            for name in std::iter::once(&entry.name).chain(entry.aliases) {
                let input = format!("{name}{argument}");
                assert_eq!(
                    row_name(&input),
                    Some(expected),
                    ":{input}（{} の行）",
                    entry.name
                );
            }
        }
    }

    /// 一覧の近いコマンドは、どれも [`FOLDED`] でその行に寄せる
    #[test]
    fn related_commands_are_folded_into_their_row() {
        for entry in EX_COMMANDS {
            for related in entry.related {
                let folded = FOLDED.iter().find(|folded| folded.typed == *related);
                assert_eq!(
                    folded.map(|folded| folded.row),
                    Some(entry.name),
                    "{related}（{} の行）",
                    entry.name
                );
            }
        }
    }

    /// [`FOLDED`] の行は、どれも今の寄せ方のとおり（読ませると寄せた先の行の名前になる。寄せなくなった古い行は落ちる）。
    /// 寄せた先は一覧の行で、寄せるわけがある
    #[test]
    fn folded_rows_are_current() {
        for folded in FOLDED {
            // 引数を続けるもの（`%s` `g!`）は、その行（`g!` は `g`）の引数の例を続ける
            let input = format!(
                "{}{}",
                folded.typed,
                argument(folded.typed.trim_end_matches('!'))
            );
            assert_eq!(row_name(&input), Some(folded.row), ":{input}");
            assert!(
                EX_COMMANDS.iter().any(|entry| entry.name == folded.row),
                "{}",
                folded.row
            );
            assert_ne!(folded.typed, folded.row);
            assert!(!folded.reason.trim().is_empty(), "{}", folded.typed);
        }
    }

    /// 一覧にない書き方も、変種と打った名前で行を決める: 範囲・`!`・`no` `inv`・縮めた名前・引数の違いは同じ行。
    /// 1 つの変種が 2 行に当たるもの（`:q` と `:bd`、`:set ts` と `:set sw`、`:b#` と `:e#`、`:b 3` と `:tabn 3`、
    /// `:enew` と `:tabe`、`:e x` と `:tabnew x`、`:s` と `:&`）は、打った名前を持つ行
    #[test]
    fn other_spellings_count_as_the_row_of_the_typed_name() {
        let cases = [
            ("q!", "q"),
            ("close", "q"),
            ("bd!", "bd"),
            ("tabc", "bd"),
            ("3 y", "y"),
            ("-1&&", "&"),
            ("set ts=8", "set tabstop=4"),
            ("se tabstop=2", "set tabstop=4"),
            ("set sw=2", "set shiftwidth=4"),
            ("se shiftwidth=8", "set shiftwidth=4"),
            ("set wrap!", "set wrap"),
            ("set invlist", "set list"),
            ("set nosmartcase", "set ignorecase"),
            ("b#", "b"),
            ("e#", "e"),
            ("b3", "b"),
            ("tabn 3", "bn"),
            ("tabnext", "bn"),
            ("tabe", "e"),
            ("tabnew", "enew"),
            ("tabnew memo.txt", "enew"),
            ("tabe memo.txt", "e"),
            ("s", "s"),
            ("%s", "s"),
            ("3,5s/a/b/g", "s"),
            ("'<,'>s/a/b/", "s"),
            ("&", "&"),
            ("'<,'>&&", "&"),
            ("w!", "w"),
            ("wq!", "wq"),
            ("x!", "x"),
            ("wqa!", "wqa"),
            ("sort! u", "sort"),
            ("j!", "j"),
            (".,+2d", "d"),
            ("'a,$y", "y"),
            ("$", "10"),
            ("'a", "10"),
            ("+3", "10"),
            (">>", ">"),
            ("<", "<"),
            ("%norm! x", "norm"),
            ("nohl", "noh"),
            (".!sort", "!"),
            ("g/a/s/a/b/", "g"),
            ("g!/a/norm x", "v"),
            ("vglobal/a/m0", "v"),
            ("tabstyle", "tabstyle"),
            ("h dd", "help"),
            ("reg a", "reg"),
            ("r !date", "r"),
            ("retab 2", "retab"),
            ("set tw=0", "set textwidth=79"),
        ];
        for (input, row) in cases {
            assert_eq!(row_name(input), Some(row), ":{input}");
            assert!(EX_COMMANDS.iter().any(|entry| entry.name == row), "{row}");
        }
    }

    /// 空の `:`（と空白だけ）は数えない
    #[test]
    fn empty_input_counts_as_nothing() {
        assert_eq!(row_name(""), None);
        assert_eq!(row_name("  "), None);
    }
}
