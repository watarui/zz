//! `cargo xtask glossary <用語の表>`: 用語の表（Markdown）とコードを照合する。
//!
//! ```sh
//! cargo xtask glossary <用語の表のパス>   # 食い違いを並べ、1 つでもあれば 0 以外で終わる
//! ```
//!
//! 用語の表はリポジトリの外にあるので、パスを引数で受け取る。読むのは、見出しの行が
//! `| コード上の名前 | 日本語の用語 | 意味 |` の表だけ。確かめるのは 2 つ:
//!
//! - 「コード上の名前」の欄に `` ` `` で囲んで書いた識別子が、コードのどこかにある。`TabSlot{Shown,Deferred}` は
//!   `TabSlot`・`Shown`・`Deferred` の 3 つ、`prompt::ask` は `prompt`・`ask` の 2 つ、`External…` は `External` で
//!   始まる識別子があればよい。識別子の形でないもの（`session.lock`・`cargo xtask perf` など）は見ない
//! - どの欄でも、「どこでも使わない言葉:」のあとに書いた名前と言葉が、コードのどこにもない。`` ` `` で囲んだものは
//!   名前、「」で囲んだものは言葉。「。」で終わる（括弧の中は見ない）。名前の当て方は、やめた名前のテスト
//!   （`src/retired_names_tests.rs`）と同じ: 小文字だけの名前は、識別子を `_` で切った語の並びに続けて出たら当たり、
//!   そのほかは識別子が同じときだけ当たる。言葉は、大文字と小文字を区別せず、どこかに含まれていれば当たる
//!
//! 「どこでも使わない言葉（改名待ち）:」のあとに書いたものは、同じように探して並べるが、使っていても落とさない
//! （やめると決めたが、コードの改名がまだのもの。改名が済んだら「（改名待ち）」を消す）。
//!
//! 表にない語を使っても落とさない。「使わない言葉:」（「どこでも」のないもの）は、その行の意味で使わない言葉で、
//! ほかの意味では使ってよいので見ない。
//!
//! 読むのは `crates`・`src`・`xtask/src` の下の `.rs`。コメントと文字列も読む（コメントと文字列を外す関数は
//! `zz-core` のテスト用の機能の中にあり、xtask から使うと、まとめてビルドしたときに製品にもその機能が入るため）。
//! そのため、名前がコメントにだけ残っていても「ある」と数える。やめた名前の表（`src/retired_names_tests.rs`）は、
//! やめた名前と言葉をそのまま並べているので、使わない名前と言葉を探すときは読まない。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 照合する表の見出しの行
const TABLE_HEADER: &str = "| コード上の名前 | 日本語の用語 | 意味 |";

/// どこでも使わない名前と言葉を並べる所の頭と、そこに並べたものを今もう落とすか
const RETIRED_LABELS: [(&str, Retirement); 2] = [
    ("どこでも使わない言葉:", Retirement::Enforced),
    ("どこでも使わない言葉（改名待ち）:", Retirement::Pending),
];

/// やめた名前と言葉をそのまま並べているので、使わない名前と言葉を探さないファイル（根からのパス）
const RETIRED_TABLE_FILE: &str = "src/retired_names_tests.rs";

/// 表に書いた識別子
#[derive(Debug, Clone, PartialEq, Eq)]
enum Name {
    /// 同じ識別子があればよい
    Exact(String),
    /// これで始まる識別子があればよい（`External…`）
    Prefix(String),
}

/// どこでも使わない名前・言葉を、使っていたら落とすか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Retirement {
    /// 使っていたら落とす
    Enforced,
    /// コードの改名を待っている。使っていても並べるだけで落とさない
    Pending,
}

/// どこでも使わない名前か言葉の 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
struct Retired {
    /// 書いてある表のファイルの行（1 から）
    table_line: usize,
    /// 名前か言葉
    text: String,
    retirement: Retirement,
}

/// 表から読んだもの。行は表のファイルの行（1 から）
#[derive(Debug, Default, PartialEq, Eq)]
struct Entries {
    /// 「コード上の名前」の欄の識別子
    names: Vec<(usize, Name)>,
    /// どこでも使わない名前
    retired_names: Vec<Retired>,
    /// どこでも使わない言葉
    retired_words: Vec<Retired>,
}

/// 食い違い。`table_line` は表のファイルの行、`line` はコードのファイルの行（どちらも 1 から）
#[derive(Debug, PartialEq, Eq)]
enum Problem {
    /// 表に書いた識別子がコードにない
    Missing { table_line: usize, name: String },
    /// どこでも使わない名前をコードで使っている
    RetiredName {
        file: String,
        line: usize,
        name: String,
        table_line: usize,
        retirement: Retirement,
    },
    /// どこでも使わない言葉をコードで使っている
    RetiredWord {
        file: String,
        line: usize,
        word: String,
        table_line: usize,
        retirement: Retirement,
    },
}

impl Problem {
    /// 照合を落とすか（改名待ちの名前と言葉は落とさない）
    fn fails(&self) -> bool {
        match self {
            Self::Missing { .. } => true,
            Self::RetiredName { retirement, .. } | Self::RetiredWord { retirement, .. } => {
                *retirement == Retirement::Enforced
            }
        }
    }

    fn describe(&self, table: &str) -> String {
        let pending = |retirement: &Retirement| match retirement {
            Retirement::Enforced => "",
            Retirement::Pending => ", pending rename",
        };
        match self {
            Self::Missing { table_line, name } => {
                format!("{table}:{table_line}: `{name}` is not in the code")
            }
            Self::RetiredName {
                file,
                line,
                name,
                table_line,
                retirement,
            } => format!(
                "{file}:{line}: retired name `{name}` ({table}:{table_line}{})",
                pending(retirement)
            ),
            Self::RetiredWord {
                file,
                line,
                word,
                table_line,
                retirement,
            } => format!(
                "{file}:{line}: retired word 「{word}」 ({table}:{table_line}{})",
                pending(retirement)
            ),
        }
    }
}

/// コマンドの入口。落とす食い違いがなければ `Ok(true)`
pub fn run(args: &[String]) -> Result<bool, String> {
    let [table] = args else {
        return Err("usage: cargo xtask glossary <path to the glossary>".to_string());
    };
    let table_path = Path::new(table);
    let text = fs::read_to_string(table_path).map_err(|error| format!("{table}: {error}"))?;
    let entries = entries(&text);
    if entries.names.is_empty() {
        return Err(format!(
            "{table}: no table headed `{TABLE_HEADER}` (is this the glossary?)"
        ));
    }
    let root = super::root();
    let sources = sources(&root)?;
    let problems = check(&entries, &sources);
    let shown = table_path
        .file_name()
        .map_or_else(|| table.clone(), |name| name.to_string_lossy().into_owned());
    for problem in &problems {
        println!("{}", problem.describe(&shown));
    }
    let failing = problems.iter().filter(|problem| problem.fails()).count();
    println!(
        "glossary: {} names, {} retired names, {} retired words, {} files; {failing} problems, {} pending",
        entries.names.len(),
        entries.retired_names.len(),
        entries.retired_words.len(),
        sources.len(),
        problems.len() - failing
    );
    Ok(failing == 0)
}

/// `crates`・`src`・`xtask/src` の下の `.rs` を読む（根からのパスと中身）
fn sources(root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut files = Vec::new();
    for dir in ["crates", "src", "xtask/src"] {
        rust_files(&root.join(dir), &mut files)?;
    }
    // 根を取り違えて、ほとんど読めていないときは止める
    if files.len() < 300 {
        return Err(format!(
            "only {} source files under {}",
            files.len(),
            root.display()
        ));
    }
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let relative = path.strip_prefix(root).unwrap_or(&path);
            Ok((relative.to_string_lossy().replace('\\', "/"), text))
        })
        .collect()
}

/// フォルダの下の `.rs` すべて（名前の順）
fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))? {
        entries.push(
            entry
                .map_err(|error| format!("{}: {error}", dir.display()))?
                .path(),
        );
    }
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// 表から、識別子とどこでも使わない名前・言葉を読む
fn entries(text: &str) -> Entries {
    let mut entries = Entries::default();
    let mut in_table = false;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line == TABLE_HEADER {
            in_table = true;
            continue;
        }
        if !line.starts_with('|') {
            in_table = false;
            continue;
        }
        if !in_table || line.starts_with("| ---") {
            continue;
        }
        let cells = cells(line);
        if let Some(first) = cells.first() {
            for span in code_spans(first) {
                entries
                    .names
                    .extend(names_in(span).into_iter().map(|name| (number, name)));
            }
        }
        for cell in &cells {
            for (label, retirement) in RETIRED_LABELS {
                let Some(at) = cell.find(label) else {
                    continue;
                };
                let (names, words) = retired_in(&cell[at + label.len()..]);
                let retired = |text| Retired {
                    table_line: number,
                    text,
                    retirement,
                };
                entries.retired_names.extend(names.into_iter().map(retired));
                entries.retired_words.extend(words.into_iter().map(retired));
            }
        }
    }
    entries
}

/// 表の 1 行を欄に分ける（`` ` `` の中の `|` では分けない）
fn cells(line: &str) -> Vec<&str> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    let mut cells = Vec::new();
    let mut in_code = false;
    let mut start = 0;
    for (at, c) in inner.char_indices() {
        match c {
            '`' => in_code = !in_code,
            '|' if !in_code => {
                cells.push(inner[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    cells.push(inner[start..].trim());
    cells
}

/// `` ` `` で囲んだ所の中身
fn code_spans(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// 識別子か（ASCII の英字か `_` で始まり、英数字と `_` だけ）
fn is_identifier(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `` ` `` の中身を識別子に分ける（識別子の形でなければ空）
fn names_in(span: &str) -> Vec<Name> {
    let mut names = Vec::new();
    for part in span
        .split(['{', '}', ','])
        .flat_map(|part| part.split("::"))
    {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let name = match part.strip_suffix('…') {
            Some(head) if is_identifier(head) => Name::Prefix(head.to_string()),
            None if is_identifier(part) => Name::Exact(part.to_string()),
            _ => return Vec::new(),
        };
        names.push(name);
    }
    names
}

/// 「どこでも使わない言葉:」のあとの、名前（`` ` `` で囲む）と言葉（「」で囲む）。「。」で終わり、括弧の中は見ない
fn retired_in(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut names, mut words) = (Vec::new(), Vec::new());
    let mut depth = 0_usize;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '（' | '(' => depth += 1,
            '）' | ')' => depth = depth.saturating_sub(1),
            '。' if depth == 0 => break,
            '`' | '「' => {
                let close = if c == '`' { '`' } else { '」' };
                let Some(end) = after.find(close) else {
                    break;
                };
                if depth == 0 {
                    let item = after[..end].to_string();
                    if c == '`' {
                        names.push(item);
                    } else {
                        words.push(item);
                    }
                }
                rest = &after[end + close.len_utf8()..];
                continue;
            }
            _ => {}
        }
        rest = after;
    }
    (names, words)
}

/// テキストの中の識別子の形の語（ASCII の英数字と `_` の並び。数で始まるものは除く）と、その行（1 から）
fn identifiers(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(start) = rest.find(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            let word = &rest[start..];
            let end = word
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(word.len());
            let identifier = &word[..end];
            if !identifier.starts_with(|c: char| c.is_ascii_digit()) {
                found.push((index + 1, identifier));
            }
            rest = &word[end..];
        }
    }
    found
}

/// 識別子が、どこでも使わない名前に当たるか（当て方はこのファイルの先頭）
fn matches_retired(identifier: &str, retired: &str) -> bool {
    let lowercase = |name: &str| !name.chars().any(char::is_uppercase);
    if !lowercase(retired) {
        return identifier == retired;
    }
    if !lowercase(identifier) {
        return false;
    }
    let words: Vec<&str> = identifier.split('_').collect();
    let retired: Vec<&str> = retired.split('_').collect();
    words.windows(retired.len()).any(|window| window == retired)
}

/// 表とコードを照合する。`sources` は根からのパスと中身
fn check(entries: &Entries, sources: &[(String, String)]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut used = HashSet::new();
    for (_, text) in sources {
        used.extend(identifiers(text).into_iter().map(|(_, word)| word));
    }
    for (table_line, name) in &entries.names {
        let (found, shown) = match name {
            Name::Exact(name) => (used.contains(name.as_str()), name.clone()),
            Name::Prefix(head) => (
                used.iter().any(|word| word.starts_with(head.as_str())),
                format!("{head}…"),
            ),
        };
        if !found {
            problems.push(Problem::Missing {
                table_line: *table_line,
                name: shown,
            });
        }
    }
    let words: Vec<(&Retired, String)> = entries
        .retired_words
        .iter()
        .map(|retired| (retired, retired.text.to_lowercase()))
        .collect();
    for (file, text) in sources {
        if file == RETIRED_TABLE_FILE {
            continue;
        }
        for (line, identifier) in identifiers(text) {
            for retired in &entries.retired_names {
                if matches_retired(identifier, &retired.text) {
                    problems.push(Problem::RetiredName {
                        file: file.clone(),
                        line,
                        name: identifier.to_string(),
                        table_line: retired.table_line,
                        retirement: retired.retirement,
                    });
                }
            }
        }
        for (index, line) in text.to_lowercase().lines().enumerate() {
            for (retired, lowered) in &words {
                if line.contains(lowered.as_str()) {
                    problems.push(Problem::RetiredWord {
                        file: file.clone(),
                        line: index + 1,
                        word: retired.text.clone(),
                        table_line: retired.table_line,
                        retirement: retired.retirement,
                    });
                }
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
# 用語集

| コード上の名前 | 日本語の用語 | 意味 |
| --- | --- | --- |
| `TabSlot{Shown,Deferred}` / `prompt::ask` | タブ | 説明。使わない言葉: `Pane`。どこでも使わない言葉: `OldName` `old_name`（`Kept` は別のもの）「古い言葉」。`AfterStop` |
| `External…` / `session.lock` / `cargo xtask perf` / plain | 外部 | `NotAName`。どこでも使わない言葉（改名待ち）: 「待つ言葉」 |

| ほかの表 | 列 |
| --- | --- |
| `Elsewhere` | どこでも使わない言葉: `Skipped` |
";

    fn exact(name: &str) -> Name {
        Name::Exact(name.to_string())
    }

    fn retired(table_line: usize, text: &str, retirement: Retirement) -> Retired {
        Retired {
            table_line,
            text: text.to_string(),
            retirement,
        }
    }

    #[test]
    fn reads_names_from_the_first_column_of_glossary_tables_only() {
        let entries = entries(TABLE);
        assert_eq!(
            entries.names,
            [
                (5, exact("TabSlot")),
                (5, exact("Shown")),
                (5, exact("Deferred")),
                (5, exact("prompt")),
                (5, exact("ask")),
                (6, Name::Prefix("External".to_string())),
            ]
        );
    }

    #[test]
    fn reads_retired_names_and_words_after_the_label_up_to_the_full_stop() {
        let entries = entries(TABLE);
        assert_eq!(
            entries.retired_names,
            [
                retired(5, "OldName", Retirement::Enforced),
                retired(5, "old_name", Retirement::Enforced)
            ]
        );
        assert_eq!(
            entries.retired_words,
            [
                retired(5, "古い言葉", Retirement::Enforced),
                retired(6, "待つ言葉", Retirement::Pending)
            ]
        );
    }

    #[test]
    fn splits_cells_outside_code_spans() {
        assert_eq!(cells("| `a | b` | c |"), ["`a | b`", "c"]);
    }

    #[test]
    fn skips_spans_that_are_not_identifiers() {
        assert_eq!(names_in("session.lock"), []);
        assert_eq!(names_in("--accept --reason"), []);
        assert_eq!(names_in("shot = \"名前\""), []);
        assert_eq!(
            names_in("Verdict{Regression, Same}"),
            [exact("Verdict"), exact("Regression"), exact("Same")]
        );
    }

    #[test]
    fn retired_names_match_like_the_retired_names_test() {
        assert!(matches_retired("tile", "tile"));
        assert!(matches_retired("open_tile_now", "tile"));
        assert!(!matches_retired("tileset", "tile"));
        assert!(!matches_retired("Tile", "tile"));
        assert!(matches_retired("Tile", "Tile"));
        assert!(!matches_retired("TileSet", "Tile"));
        assert!(matches_retired("show_side_notes", "side_notes"));
        assert!(!matches_retired("side_note", "side_notes"));
    }

    fn sources(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files
            .iter()
            .map(|&(path, text)| (path.to_string(), text.to_string()))
            .collect()
    }

    /// 表どおりのコード（どの名前もあり、使わない名前と言葉はない）
    const FOLLOWING: &str = "struct TabSlot;\nenum E { Shown, Deferred }\nmod prompt { fn ask() {} }\nstruct ExternalCommand;\n";

    #[test]
    fn finds_missing_names_and_retired_names_and_words() {
        let entries = entries(TABLE);
        let code = sources(&[
            (
                "src/a.rs",
                &FOLLOWING.replace("ExternalCommand", "external_command"),
            ),
            (
                "src/b.rs",
                "// OldName と書いたコメント\nfn open_old_name_now() {}\nfn kept() { let OldNames = 1; }\n// 古い言葉\n",
            ),
            (
                RETIRED_TABLE_FILE,
                "(\"OldName\", \"NewName\"), // 古い言葉\n",
            ),
        ]);
        let problems = check(&entries, &code);
        assert_eq!(
            problems,
            [
                Problem::Missing {
                    table_line: 6,
                    name: "External…".to_string()
                },
                Problem::RetiredName {
                    file: "src/b.rs".to_string(),
                    line: 1,
                    name: "OldName".to_string(),
                    table_line: 5,
                    retirement: Retirement::Enforced
                },
                Problem::RetiredName {
                    file: "src/b.rs".to_string(),
                    line: 2,
                    name: "open_old_name_now".to_string(),
                    table_line: 5,
                    retirement: Retirement::Enforced
                },
                Problem::RetiredWord {
                    file: "src/b.rs".to_string(),
                    line: 4,
                    word: "古い言葉".to_string(),
                    table_line: 5,
                    retirement: Retirement::Enforced
                },
            ]
        );
        assert!(problems.iter().all(Problem::fails));
    }

    #[test]
    fn words_waiting_for_a_rename_are_listed_but_do_not_fail() {
        let entries = entries(TABLE);
        let code = sources(&[("src/a.rs", FOLLOWING), ("src/c.rs", "// 待つ言葉\n")]);
        let problems = check(&entries, &code);
        assert_eq!(
            problems,
            [Problem::RetiredWord {
                file: "src/c.rs".to_string(),
                line: 1,
                word: "待つ言葉".to_string(),
                table_line: 6,
                retirement: Retirement::Pending
            }]
        );
        assert!(!problems[0].fails());
        assert_eq!(
            problems[0].describe("glossary.md"),
            "src/c.rs:1: retired word 「待つ言葉」 (glossary.md:6, pending rename)"
        );
    }

    #[test]
    fn passes_when_the_code_follows_the_table() {
        let entries = entries(TABLE);
        assert_eq!(check(&entries, &sources(&[("src/a.rs", FOLLOWING)])), []);
    }
}
