//! `:` を押したときに候補として並べる Ex コマンドの一覧と、その絞り込み。
//!
//! 読む関数（`parse`）が受け付けるものを、見せる名前と説明つきで並べる。読む関数が受ける名前は、
//! どれもこの一覧のどこか（見せる名前・ほかの名前・近いコマンド）に載せる（突き合わせるのは `ex/catalog_tests.rs`）。
//! 範囲を受けるコマンドの表も兼ねる（`ranged`）。実行した Ex コマンドの行の名前（`catalog_name`・[`FOLDED`]）も、
//! この一覧の行で決める。

use super::super::text::indent::Shift;
use super::{AppRequest, ExCommand, Matching, TabRequest, VimOption};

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
    /// 説明（英語）
    pub description: &'static str,
    /// 続けて引数を打つもの（選んでも実行せず、名前を入力欄に入れる）
    pub argument: Option<&'static str>,
    /// 範囲を受け付けるか（既定は [`Ranged::Without`]）
    pub ranged: Ranged,
}

/// Ex コマンドが範囲（`.,.+2` `%` `'<,'>` など）を受け付けるか。読む関数（`parse`）は、受け付けない
/// コマンドに範囲を付けたら E481 で断る（名前のない `:w` `:wq` `:x` は E140）。`:` のパレットで範囲を打ってから
/// 一覧の行を選んだとき、受け付けるコマンドなら打った範囲を残す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranged {
    /// 範囲の行に当てる（`:d` `:s` `:norm` など。`:r` は範囲の最後の行の下に入れる）
    Takes,
    /// 範囲を使わない（`:w` `:e` など）。見せる名前に範囲を含む行（`:%s`・`:10`）もこちら（パレットでは打った範囲を落とす）
    Without,
}

impl ExEntry {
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
    }
}

/// 並べる順（よく使うものを先に）
pub const EX_COMMANDS: &[ExEntry] = &[
    entry("w", &["write"], "Save"),
    entry("q", &["quit", "close"], "Close tab"),
    entry("wq", &[], "Save and close tab"),
    entry("ls", &["buffers", "files"], "Search tabs and files"),
    entry("bn", &["bnext", "tabn", "tabnext"], "Next tab"),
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
        "Previous tab",
    ),
    with_argument(
        "b",
        &["buffer"],
        "Go to tab by number (:b 3). :b# goes back to the tab you came from",
        "b ",
    ),
    entry("enew", &["tabnew", "new"], "New tab"),
    with_argument(
        "e",
        &["edit", "tabe", "tabedit"],
        "Open a file (:e ~/memo.txt)",
        "e ",
    ),
    entry("bd", &["bdelete", "tabc", "tabclose"], "Close tab"),
    with_argument(
        "s",
        &["substitute"],
        "Replace (:s/old/new/g, :%s for the whole file)",
        "s/",
    )
    .takes_range(),
    with_argument(
        "%s",
        &["substitute"],
        "Replace in the whole file (:%s/old/new/g)",
        "%s/",
    ),
    with_argument(
        "g",
        &["global"],
        "Run a command on matching lines (:g/word/d, :g/word/s/a/b/)",
        "g/",
    )
    .takes_range(),
    with_argument(
        "v",
        &["vglobal"],
        "Run a command on non-matching lines (:v/word/d)",
        "v/",
    )
    .takes_range(),
    entry(
        "sort",
        &["sor"],
        "Sort lines (u removes duplicates, ! reverses)",
    )
    .takes_range(),
    entry("d", &["delete"], "Delete lines (accepts a range)").takes_range(),
    entry("y", &["yank"], "Copy lines").takes_range(),
    entry("j", &["join"], "Join lines").takes_range(),
    entry(">", &[], "Indent").takes_range(),
    entry("<", &[], "Outdent").takes_range(),
    entry("u", &["undo"], "Undo"),
    entry("red", &["redo"], "Redo"),
    entry("noh", &["nohlsearch"], "Clear search highlight"),
    entry("10", &[], "Go to that line (:$ for the last line)"),
    entry("set wrap", &[], "Wrap lines (nowrap to turn off)").with_related(&["set nowrap"]),
    entry(
        "set number",
        &["set nu"],
        "Show line numbers (nonumber to hide)",
    )
    .with_related(&["set nonumber"]),
    entry(
        "set list",
        &[],
        "Show invisible characters (nolist to hide)",
    )
    .with_related(&["set nolist"]),
    entry(
        "set table",
        &[],
        "Show CSV / TSV as a table (notable for the text view)",
    )
    .with_related(&["set notable"]),
    entry(
        "set preview",
        &[],
        "Show Markdown as a preview (nopreview for the text)",
    )
    .with_related(&["set nopreview"]),
    entry(
        "set syntax",
        &["set syn"],
        "Syntax highlighting (nosyntax to turn off)",
    )
    .with_related(&["set nosyntax"]),
    entry("help", &["h"], "Open Keys"),
    entry("wa", &["wall"], "Save all tabs"),
    entry("qa", &["qall", "quita", "quitall"], "Close all tabs"),
    entry("wqa", &["xa", "wqall", "xall"], "Save and close all tabs"),
    entry("x", &["xit"], "Save if changed and close tab"),
    with_argument("sav", &["saveas"], "Save as (:sav ~/memo.txt)", "sav "),
    entry("e!", &["edit!"], "Discard changes and reload"),
    with_argument(
        "m",
        &["move"],
        "Move lines (:m0 to the top, :m$ to the end)",
        "m",
    )
    .takes_range(),
    with_argument(
        "t",
        &["co", "copy"],
        "Copy lines (:t. below, :t0 to the top)",
        "t",
    )
    .takes_range(),
    with_argument(
        "norm",
        &["normal"],
        "Type keys on each line (:%norm A;)",
        "norm ",
    )
    .takes_range(),
    entry(
        "retab",
        &["ret"],
        "Convert tabs to spaces (:retab 2 also changes the width)",
    )
    .takes_range(),
    entry("reg", &["registers", "di", "display"], "Show registers"),
    entry("marks", &[], "List marks (m sets, ' jumps)"),
    with_argument(
        "r",
        &["read"],
        "Insert a file (:r !date for command output)",
        "r ",
    )
    .takes_range(),
    with_argument(
        "!",
        &[],
        "Run a command (with a range, filters the lines through it)",
        "!",
    )
    .takes_range(),
    entry("&", &[], "Repeat the last replace (&& keeps the flags)")
        .with_related(&["&&"])
        .takes_range(),
    entry(
        "set ignorecase",
        &["set ic"],
        "Ignore case in search (noic to match case)",
    )
    .with_related(&["set noic", "set smartcase", "set scs"]),
    entry("set tabstop=4", &["set ts=4"], "Tab width"),
    entry("set shiftwidth=4", &["set sw=4"], "Indent width (>> <<)"),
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

/// 行の名前を引くとき（`catalog_name`）に、打った名前を持つ行でなく、ほかの行に寄せるもの。一覧の近いコマンド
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
/// 実行したコマンドの名前と、範囲を受けるか（[`ranged`]）に使う）。空の `:` は `None`。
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
        ExCommand::Shift { direction, .. } => match direction {
            Shift::Indent => ">",
            Shift::Outdent => "<",
        },
        ExCommand::Join { .. } => "j",
        ExCommand::Undo => "u",
        ExCommand::Redo => "red",
        ExCommand::NoHighlight => "noh",
        ExCommand::Move { .. } => "m",
        ExCommand::Copy { .. } => "t",
        ExCommand::Normal { .. } => "norm",
        ExCommand::RepeatSubstitute { .. } if body.starts_with('&') => "&",
        // 引数のない `:s` は `s` の行
        ExCommand::Substitute { .. } | ExCommand::RepeatSubstitute { .. } => "s",
        ExCommand::Global { matching, .. } => match matching {
            Matching::Matching => "g",
            Matching::NotMatching => "v",
        },
        ExCommand::Retab { .. } => "retab",
        ExCommand::Registers(_) => "reg",
        ExCommand::Marks => "marks",
        ExCommand::SetCase(..) => "set ignorecase",
        ExCommand::InsertLines { .. } => "r",
        ExCommand::Filter { .. } => "!",
        ExCommand::App(request) => match request {
            AppRequest::SetOption(option, _) => match option {
                VimOption::Wrap => "set wrap",
                VimOption::LineNumbers => "set number",
                VimOption::Invisibles => "set list",
                VimOption::Table => "set table",
                VimOption::Preview => "set preview",
                VimOption::Highlight => "set syntax",
            },
            AppRequest::Write(_) | AppRequest::WriteCopy { .. } => "w",
            AppRequest::Close => named(["q", "bd"], typed),
            AppRequest::Discard => "q",
            AppRequest::WriteAndClose(_) => "wq",
            AppRequest::Exit(_) => "x",
            AppRequest::Tabs(request) => match request {
                TabRequest::List => "ls",
                TabRequest::Next => "bn",
                TabRequest::Previous => "bp",
                // `Last` は Ex コマンドからは作らない（`]B`）
                TabRequest::Go(_) | TabRequest::Last => named(["b", "bn"], typed),
                TabRequest::Alternate => named(["b", "e"], typed),
                TabRequest::New => named(["enew", "e"], typed),
                TabRequest::Edit(_) => named(["e", "enew"], typed),
                TabRequest::WriteAll(_) => "wa",
                TabRequest::CloseAll | TabRequest::DiscardAll => "qa",
                TabRequest::WriteAndCloseAll(_) => "wqa",
                TabRequest::Keys => "help",
            },
            AppRequest::SaveAs { .. } => "sav",
            AppRequest::Revert => "e!",
            // 行に当てる 2 つは、当てるときに作る（読んだものは `ExCommand` の変種）
            AppRequest::InsertLines { .. } => "r",
            AppRequest::RunExternal(_) | AppRequest::Filter { .. } => "!",
            AppRequest::SetTabWidth(_) => {
                let option = set_option(body);
                named(["set tabstop=4", "set shiftwidth=4"], |listed| {
                    set_option(listed) == option
                })
            }
        },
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
    use super::super::super::mark::{Mark, Marks};
    use super::super::{Scene, parse};
    use super::*;

    fn commands(text: &str) -> Vec<&'static str> {
        matching(text).iter().map(|entry| entry.name).collect()
    }

    /// カーソルが 3 行目、最後の行が 21 行目で、`'a` が 5 行目、直前の選択が 2〜3 行目の様子で読む
    fn parsed(input: &str) -> Result<ExCommand, crate::next::notice::Notice> {
        let mut marks = Marks::default();
        marks.set_letter('a', Mark { line: 4, column: 0 });
        let scene = Scene {
            current: 2,
            last: 20,
            marks: &marks,
            selected: Some(1..3),
        };
        parse(input, &scene)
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
        assert_eq!(typed_range(" 3,5d"), "3,5");
    }

    /// 引数を続けないコマンドは、見せる名前でも、ほかの名前でも、近いコマンドでも、打てば実行できる（読む関数が
    /// 受け付ける）
    #[test]
    fn every_name_without_an_argument_runs() {
        for entry in EX_COMMANDS.iter().filter(|entry| entry.argument.is_none()) {
            let names = std::iter::once(&entry.name)
                .chain(entry.aliases)
                .chain(entry.related);
            for name in names {
                assert!(parsed(name).is_ok(), "{name} ({})", entry.name);
            }
        }
    }

    /// 引数を続ける行の、見せる名前とそのあとに続ける引数の例（`ex/catalog_tests.rs` と同じ例）
    const ARGUMENTS: &[(&str, &str)] = &[
        ("b", " 2"),
        ("e", " memo.txt"),
        ("s", "/a/b/"),
        ("%s", "/a/b/"),
        ("g", "/a/d"),
        ("v", "/a/d"),
        ("sav", " memo.txt"),
        ("m", "0"),
        ("t", "0"),
        ("norm", " x"),
        ("r", " memo.txt"),
        ("!", "date"),
    ];

    /// `input` を読んで、一覧の行の名前を引く（読めなければ落ちる）
    fn row_name(input: &str) -> Option<&'static str> {
        let command = parsed(input);
        assert!(command.is_ok(), ":{input} を読めない: {command:?}");
        command
            .ok()
            .and_then(|command| catalog_name(input, &command))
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

    /// [`FOLDED`] の行は、どれも今の寄せ方のとおり（読ませると寄せた先の行の名前になる。寄せなくなった古い行は
    /// 落ちる）。寄せた先は一覧の行で、寄せるわけがある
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
    /// `:enew` と `:tabe`、`:e x` と `:tabnew x`）は、打った名前を持つ行
    macro_rules! counts_as_row {
        ($($name:ident: $input:literal => $row:literal;)*) => {
            $(
                #[test]
                fn $name() {
                    assert_eq!(row_name($input), Some($row), ":{}", $input);
                    assert!(EX_COMMANDS.iter().any(|entry| entry.name == $row), "{}", $row);
                }
            )*
        };
    }

    counts_as_row! {
        discard_counts_as_quit: "q!" => "q";
        close_counts_as_quit: "close" => "q";
        forced_bdelete_counts_as_bd: "bd!" => "bd";
        tabclose_counts_as_bd: "tabc" => "bd";
        ranged_yank_counts_as_yank: "3 y" => "y";
        relative_repeat_with_flags_counts_as_ampersand: "-1&&" => "&";
        short_tabstop_counts_as_tabstop: "set ts=8" => "set tabstop=4";
        short_set_counts_as_set: "se tabstop=2" => "set tabstop=4";
        short_shiftwidth_counts_as_shiftwidth: "set sw=2" => "set shiftwidth=4";
        shiftwidth_counts_as_shiftwidth: "se shiftwidth=8" => "set shiftwidth=4";
        flipped_wrap_counts_as_wrap: "set wrap!" => "set wrap";
        inverted_list_counts_as_list: "set invlist" => "set list";
        nosmartcase_counts_as_ignorecase: "set nosmartcase" => "set ignorecase";
        alternate_buffer_counts_as_b: "b#" => "b";
        alternate_file_counts_as_e: "e#" => "e";
        numbered_buffer_counts_as_b: "b3" => "b";
        numbered_tabnext_counts_as_bn: "tabn 3" => "bn";
        tabnext_counts_as_bn: "tabnext" => "bn";
        tabedit_counts_as_e: "tabe" => "e";
        tabnew_counts_as_enew: "tabnew" => "enew";
        tabnew_with_a_file_counts_as_enew: "tabnew memo.txt" => "enew";
        tabedit_with_a_file_counts_as_e: "tabe memo.txt" => "e";
        bare_substitute_counts_as_s: "s" => "s";
        whole_substitute_counts_as_s: "%s" => "s";
        ranged_substitute_counts_as_s: "3,5s/a/b/g" => "s";
        selected_substitute_counts_as_s: "'<,'>s/a/b/" => "s";
        ampersand_counts_as_ampersand: "&" => "&";
        selected_repeat_with_flags_counts_as_ampersand: "'<,'>&&" => "&";
        forced_write_counts_as_w: "w!" => "w";
        forced_wq_counts_as_wq: "wq!" => "wq";
        forced_exit_counts_as_x: "x!" => "x";
        forced_wqa_counts_as_wqa: "wqa!" => "wqa";
        reversed_unique_sort_counts_as_sort: "sort! u" => "sort";
        raw_join_counts_as_j: "j!" => "j";
        relative_delete_counts_as_d: ".,+2d" => "d";
        marked_yank_counts_as_y: "'a,$y" => "y";
        last_line_counts_as_goto: "$" => "10";
        mark_counts_as_goto: "'a" => "10";
        relative_line_counts_as_goto: "+3" => "10";
        double_shift_counts_as_indent: ">>" => ">";
        outdent_counts_as_outdent: "<" => "<";
        forced_normal_counts_as_norm: "%norm! x" => "norm";
        nohl_counts_as_noh: "nohl" => "noh";
        filter_counts_as_bang: ".!sort" => "!";
        global_substitute_counts_as_g: "g/a/s/a/b/" => "g";
        inverted_global_counts_as_v: "g!/a/norm x" => "v";
        vglobal_counts_as_v: "vglobal/a/m0" => "v";
        help_with_a_topic_counts_as_help: "h dd" => "help";
        named_registers_count_as_reg: "reg a" => "reg";
        read_command_counts_as_r: "r !date" => "r";
        retab_with_a_width_counts_as_retab: "retab 2" => "retab";
    }

    /// 空の `:`（と空白だけ）は数えない
    #[test]
    fn empty_input_counts_as_nothing() {
        assert_eq!(row_name(""), None);
        assert_eq!(row_name("  "), None);
    }
}
