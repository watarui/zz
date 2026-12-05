//! `:` を押したときに候補として並べる Ex コマンドの一覧と、その絞り込み。
//!
//! 読み取り（`ExCommand::parse`）が受け付けるものを、見せる名前と説明つきで並べる。
//! 一覧にないものも打てば実行できる（候補の先頭に「そのまま実行」を出すのは Shell）。

/// 候補の 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExEntry {
    /// 見せる名前（`:` のあと）。範囲や引数の書き方の例を含めてよい
    pub command: &'static str,
    /// 探すときに一致させるほかの名前（`buffers` など）
    pub aliases: &'static [&'static str],
    /// 説明（英語。Shell が今の言語に訳す）
    pub description: &'static str,
    /// 続けて引数を打つもの（選んでも実行せず、名前を入力欄に入れる）
    pub argument: Option<&'static str>,
}

const fn entry(
    command: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
) -> ExEntry {
    ExEntry {
        command,
        aliases,
        description,
        argument: None,
    }
}

const fn with_argument(
    command: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
    argument: &'static str,
) -> ExEntry {
    ExEntry {
        command,
        aliases,
        description,
        argument: Some(argument),
    }
}

/// 並べる順（よく使うものを先に）
pub const EX_COMMANDS: &[ExEntry] = &[
    entry("w", &["write"], crate::text!("Save")),
    entry("q", &["quit", "close"], crate::text!("Close tab")),
    entry("wq", &["x", "xit"], crate::text!("Save and close tab")),
    entry(
        "ls",
        &["buffers", "files"],
        crate::text!("Search tabs and files"),
    ),
    entry(
        "bn",
        &["bnext", "tabn", "tabnext"],
        crate::text!("Next tab"),
    ),
    entry(
        "bp",
        &["bprevious", "bN", "tabp", "tabprevious"],
        crate::text!("Previous tab"),
    ),
    with_argument(
        "b",
        &["buffer"],
        crate::text!("Go to tab by number (:b 3)"),
        "b ",
    ),
    entry("enew", &["tabnew", "new"], crate::text!("New tab")),
    with_argument(
        "e",
        &["edit", "tabe", "tabedit"],
        crate::text!("Open a file (:e ~/memo.txt)"),
        "e ",
    ),
    entry(
        "bd",
        &["bdelete", "tabc", "tabclose"],
        crate::text!("Close tab"),
    ),
    with_argument(
        "s",
        &["substitute"],
        crate::text!("Replace (:s/old/new/g, :%s for the whole file)"),
        "s/",
    ),
    with_argument(
        "%s",
        &["substitute"],
        crate::text!("Replace in the whole file (:%s/old/new/g)"),
        "%s/",
    ),
    with_argument(
        "g",
        &["global"],
        crate::text!("Run a command on matching lines (:g/word/d, :g/word/s/a/b/)"),
        "g/",
    ),
    with_argument(
        "v",
        &["vglobal"],
        crate::text!("Run a command on non-matching lines (:v/word/d)"),
        "v/",
    ),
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
        &["goto"],
        crate::text!("Go to that line (:$ for the last line)"),
    ),
    entry(
        "set wrap",
        &["set nowrap"],
        crate::text!("Wrap lines (nowrap to turn off)"),
    ),
    entry(
        "set number",
        &["set nu", "set nonumber"],
        crate::text!("Show line numbers (nonumber to hide)"),
    ),
    entry(
        "set list",
        &["set nolist"],
        crate::text!("Show invisible characters (nolist to hide)"),
    ),
    entry(
        "set table",
        &["set notable"],
        crate::text!("Show CSV / TSV as a table (notable for colored text)"),
    ),
    entry("wa", &["wall"], crate::text!("Save all tabs")),
    entry("qa", &["qall", "quitall"], crate::text!("Close all tabs")),
    entry(
        "wqa",
        &["xa", "wqall", "xall"],
        crate::text!("Save and close all tabs"),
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
    entry("pwd", &["pw"], crate::text!("Folder of the current file")),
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
        &["&&"],
        crate::text!("Repeat the last replace (&& keeps the flags)"),
    ),
    entry(
        "set ignorecase",
        &["set ic", "set noic", "set smartcase", "set scs"],
        crate::text!("Ignore case in search (noic to match case)"),
    ),
    entry("set tabstop=4", &["set ts="], crate::text!("Tab width")),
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
        .filter(|entry| hits(entry.command) || entry.aliases.iter().any(|alias| hits(alias)))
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
        matching(text).iter().map(|entry| entry.command).collect()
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
}
