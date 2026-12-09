//! `:` を押したときに候補として並べる Ex コマンドの一覧と、その絞り込み。
//!
//! 読み取り（`ExCommand::parse`）が受け付けるものを、見せる名前と説明つきで並べる。読み取りが受ける名前は、
//! どれもこの一覧のどこか（見せる名前・ほかの名前・近いコマンド）に載せる（突き合わせるのは `vim/ex/catalog_tests.rs`）。
//! 一覧にないものも打てば実行できる（候補の先頭に「そのまま実行」を出すのは `app::ex_palette`）。
//! キーの台帳（`app::key_ledger`）もこの一覧を並べ、Neovim との関係（[`ExEntry::origin`]）を出す。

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
    /// Neovim の同じ名前のコマンドとの関係（キーの台帳に出す。既定は [`Origin::Neovim`]）
    pub origin: Origin,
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
    entry("wq", &["x", "xit"], crate::text!("Save and close tab")),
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
    .differs(RUST_REGEX),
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
    .differs(RUST_REGEX),
    with_argument(
        "v",
        &["vglobal"],
        crate::text!("Run a command on non-matching lines (:v/word/d)"),
        "v/",
    )
    .differs(RUST_REGEX),
    entry(
        "sort",
        &["sor"],
        crate::text!("Sort lines (u removes duplicates, ! reverses)"),
    ),
    entry(
        "d",
        &["delete"],
        crate::text!("Delete lines (accepts a range)"),
    ),
    entry("y", &["yank"], crate::text!("Copy lines")),
    entry("j", &["join"], crate::text!("Join lines")),
    entry(">", &[], crate::text!("Indent")),
    entry("<", &[], crate::text!("Outdent")),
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
    ),
    with_argument(
        "t",
        &["co", "copy"],
        crate::text!("Copy lines (:t. below, :t0 to the top)"),
        "t",
    ),
    with_argument(
        "norm",
        &["normal"],
        crate::text!("Type keys on each line (:%norm A;)"),
        "norm ",
    ),
    entry(
        "retab",
        &["ret"],
        crate::text!("Convert tabs to spaces (:retab 2 also changes the width)"),
    ),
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
    ),
    with_argument(
        "!",
        &[],
        crate::text!("Run a command (with a range, filters the lines through it)"),
        "!",
    ),
    entry(
        "&",
        &[],
        crate::text!("Repeat the last replace (&& keeps the flags)"),
    )
    .with_related(&["&&"]),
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
/// 範囲（`%` `'<,'>` `3,5`）を前に付けていても、そのあとのコマンド名で選ぶ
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

/// 範囲（`%` `.` `$` `3,5` `'<,'>`）を除いたコマンド名（空白と `/` より前）
fn command_name(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        let mut chars = rest.chars();
        match chars.next() {
            // `'<` `'a` などの印は 2 文字で 1 つ
            Some('\'') => {
                chars.next();
                rest = chars.as_str();
            }
            Some(ch) if ch.is_ascii_digit() || matches!(ch, '%' | '.' | '$' | ',' | ';') => {
                rest = chars.as_str();
            }
            _ => break,
        }
    }
    rest.split([' ', '/']).next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands(text: &str) -> Vec<&'static str> {
        matching(text).iter().map(|entry| entry.name).collect()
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
    }

    /// 引数を続けないコマンドは、見せる名前でも、ほかの名前でも、近いコマンドでも、打てば実行できる（読み取りが受け付ける）
    #[test]
    fn every_name_without_an_argument_runs() {
        let lines = super::super::ex::Lines {
            current: 0,
            last: 20,
            visual: None,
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
}
