//! `:` を押したときに候補として並べる Ex コマンドの一覧と、その絞り込み。
//!
//! 読み取り（[`super::ex::ExCommand::parse`]）が受け付けるものを、見せる名前と説明つきで並べる。
//! 一覧にないものも打てば実行できる（候補の先頭に「そのまま実行」を出すのは Shell）。

/// 候補の 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExEntry {
    /// 見せる名前（`:` のあと）。範囲や引数の書き方の例を含めてよい
    pub command: &'static str,
    /// 探すときに一致させるほかの名前（`buffers` など）
    pub aliases: &'static [&'static str],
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
    entry("w", &["write"], "保存"),
    entry("q", &["quit", "close"], "タブを閉じる"),
    entry("wq", &["x", "xit"], "保存してタブを閉じる"),
    entry("ls", &["buffers", "files"], "タブとファイルを検索"),
    entry("bn", &["bnext", "tabn", "tabnext"], "次のタブ"),
    entry(
        "bp",
        &["bprevious", "bN", "tabp", "tabprevious"],
        "前のタブ",
    ),
    with_argument("b", &["buffer"], "番号のタブへ移る（:b 3）", "b "),
    entry("enew", &["tabnew", "new"], "新しいタブ"),
    with_argument(
        "e",
        &["edit", "tabe", "tabedit"],
        "ファイルを開く（:e ~/memo.txt）",
        "e ",
    ),
    entry("bd", &["bdelete", "tabc", "tabclose"], "タブを閉じる"),
    with_argument("s", &["substitute"], "置換（:s/前/後/g、全体は :%s）", "s/"),
    with_argument(
        "%s",
        &["substitute"],
        "ファイル全体で置換（:%s/前/後/g）",
        "%s/",
    ),
    with_argument("g", &["global"], "一致する行を消す（:g/語/d）", "g/"),
    with_argument("v", &["vglobal"], "一致しない行を消す（:v/語/d）", "v/"),
    entry("sort", &["sor"], "行を並べ替え（u で重複を除く、! で逆順）"),
    entry("d", &["delete"], "行を消す（範囲を付けられる）"),
    entry("y", &["yank"], "行をコピー"),
    entry("j", &["join"], "行をつなぐ"),
    entry(">", &[], "字下げする"),
    entry("<", &[], "字下げを戻す"),
    entry("u", &["undo"], "取り消す"),
    entry("red", &["redo"], "やり直す"),
    entry("noh", &["nohlsearch"], "検索の色を消す"),
    entry("10", &["goto"], "その行へ移る（:$ で最後の行）"),
    entry("set wrap", &["set nowrap"], "折り返す（nowrap でやめる）"),
    entry(
        "set number",
        &["set nu", "set nonumber"],
        "行番号を出す（nonumber で消す）",
    ),
    entry(
        "set list",
        &["set nolist"],
        "不可視文字を出す（nolist で消す）",
    ),
    entry(
        "set table",
        &["set notable"],
        "CSV / TSV を表で出す（notable で色分けしたテキスト）",
    ),
    entry("wa", &["wall"], "すべてのタブを保存"),
    entry("qa", &["qall", "quitall"], "すべてのタブを閉じる"),
    entry("wqa", &["xa", "wqall", "xall"], "すべて保存して閉じる"),
    with_argument(
        "sav",
        &["saveas"],
        "名前を付けて保存（:sav ~/memo.txt）",
        "sav ",
    ),
    entry("e!", &["edit!"], "変更を捨てて読み直す"),
    with_argument("m", &["move"], "行を移す（:m0 で先頭、:m$ で最後）", "m"),
    with_argument(
        "t",
        &["co", "copy"],
        "行を写す（:t. で下に、:t0 で先頭）",
        "t",
    ),
    with_argument(
        "norm",
        &["normal"],
        "各行でキーを押す（:%norm A;）",
        "norm ",
    ),
    entry(
        "retab",
        &["ret"],
        "タブを空白に直す（:retab 2 で幅も変える）",
    ),
    entry("reg", &["registers", "di", "display"], "レジスタの中身"),
    entry("marks", &[], "印の一覧（m で付け、' で移る）"),
    entry("pwd", &["pw"], "今のファイルのフォルダ"),
    with_argument(
        "r",
        &["read"],
        "ファイルを読み込む（:r !date でコマンドの出力）",
        "r ",
    ),
    with_argument(
        "!",
        &[],
        "コマンドを実行（範囲を付けると行を通して置き換え）",
        "!",
    ),
    entry("&", &["&&"], "前の置換を繰り返す（&& でフラグも）"),
    entry(
        "set ignorecase",
        &["set ic", "set noic", "set smartcase", "set scs"],
        "検索で大文字小文字を区別しない（noic で区別）",
    ),
    entry("set tabstop=4", &["set ts="], "タブの幅"),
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

    #[test]
    fn matches_command_name_even_with_range() {
        assert!(commands("%s/a/b/").contains(&"s"));
        assert!(commands("'<,'>sort").contains(&"sort"));
        assert_eq!(commands("3,5d"), commands("d"));
    }
}
