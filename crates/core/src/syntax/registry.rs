//! 言語の一覧と、ファイルに当てる言語の判定。
//!
//! 言語は列挙型ではなくデータ（定義ファイルから読んだ [`LanguageDefinition`]）で持つ。組み込みの言語も同じ形の定義ファイルで、
//! 実行ファイルに入れてある（`crates/core/syntaxes/*.toml`）。利用者が設定フォルダの `syntax/` に置いた定義は、
//! あとから [`Languages::add`] で足す（同じ名前なら置き換わるので、組み込みの言語も上書きできる）。
//!
//! 判定の強さは `paths` > `file_names` > `extensions` > `file_patterns` > `first_line`。
//! 同じ強さなら、後から足した定義（利用者のもの）が勝つ。

use std::ops::Range;
use std::sync::Arc;

use super::definition::{Engine, LanguageDefinition, Sensitivity};
use super::rules::RuleSet;
use crate::records::RecordLayout;
use crate::sheet::Delimiter;
use crate::text::{TextSource, floor_char_boundary, line_end};
use crate::transform::lists::Lists;

/// 色を付けない言語の名前（画面では訳して出す）
pub const PLAIN_NAME: &str = crate::text!("Plain Text");

/// 言語の判定が中身で見る長さの上限（1 行目の頭から数えたバイト）。とても長い 1 行のファイルでも、判定のために
/// 写すのはここまでにする。後回しのタブとファイルの検索のプレビューが持つ先頭の長さ（64 KiB）とそろえ、同じ
/// ファイルで判定の答えが食い違わないようにする
pub const FIRST_LINE_BYTES: usize = 64 * 1024;

/// 言語の判定が中身で見る範囲（[`Languages::detect`]）: 1 行目の頭から [`FIRST_LINE_BYTES`] まで（文字の境目で
/// 切る）。Shell が画面の本文から言語を決め直すとき、本文の全部や 1 行目の全部でなく、この範囲だけを写すために使う
#[must_use]
pub fn first_line_head<T: TextSource + ?Sized>(text: &T) -> Range<usize> {
    0..floor_char_boundary(text, line_end(text, 0).min(FIRST_LINE_BYTES))
}

/// `text` のうち、言語の判定が中身で見る所（[`first_line_head`] と同じ範囲）
fn first_line_of(text: &str) -> &str {
    let line = text.split('\n').next().unwrap_or("");
    &line[..line.floor_char_boundary(FIRST_LINE_BYTES)]
}

/// 組み込みの言語の定義（メニューに並べる順）
pub(crate) const BUILTIN: [&str; 25] = [
    include_str!("../../syntaxes/csv.toml"),
    include_str!("../../syntaxes/tsv.toml"),
    include_str!("../../syntaxes/json.toml"),
    include_str!("../../syntaxes/yaml.toml"),
    include_str!("../../syntaxes/toml.toml"),
    include_str!("../../syntaxes/xml.toml"),
    include_str!("../../syntaxes/conf.toml"),
    include_str!("../../syntaxes/env.toml"),
    include_str!("../../syntaxes/markdown.toml"),
    include_str!("../../syntaxes/sql.toml"),
    include_str!("../../syntaxes/shell.toml"),
    include_str!("../../syntaxes/html.toml"),
    include_str!("../../syntaxes/css.toml"),
    include_str!("../../syntaxes/javascript.toml"),
    include_str!("../../syntaxes/typescript.toml"),
    include_str!("../../syntaxes/tsx.toml"),
    include_str!("../../syntaxes/go.toml"),
    include_str!("../../syntaxes/rust.toml"),
    include_str!("../../syntaxes/python.toml"),
    include_str!("../../syntaxes/c.toml"),
    include_str!("../../syntaxes/cpp.toml"),
    include_str!("../../syntaxes/lua.toml"),
    include_str!("../../syntaxes/nix.toml"),
    include_str!("../../syntaxes/diff.toml"),
    include_str!("../../syntaxes/make.toml"),
];

/// 1 つの言語（定義への参照。写すのは安い）。
///
/// 同じかどうかは名前で決める（定義を読み直しても、同じ名前なら同じ言語として扱う）
#[derive(Clone)]
pub struct Language(Arc<LanguageDefinition>);

impl Language {
    /// メニューとステータスバーに出す名前
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.name()
    }

    /// この言語のファイルにふつう付ける拡張子（定義の `extensions` の先頭。なければ `None`）
    #[must_use]
    pub fn usual_extension(&self) -> Option<&str> {
        self.0.detection.extensions.first().map(String::as_str)
    }

    /// 色を付けない言語（プレーンテキスト）か
    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.name() == PLAIN_NAME
    }

    #[must_use]
    pub fn engine(&self) -> &Engine {
        self.0.engine()
    }

    /// 正規表現のルール（ルールで色を付ける言語だけ）
    #[must_use]
    pub fn rules(&self) -> Option<&RuleSet> {
        self.0.rules()
    }

    /// 区切り文字（CSV / TSV のような、表で見せられる言語だけ）
    #[must_use]
    pub fn delimiter(&self) -> Option<Delimiter> {
        self.0.delimiter()
    }

    /// 固定長のレコードの形（レコードの言語だけ）
    #[must_use]
    pub fn records(&self) -> Option<&RecordLayout> {
        self.0.records()
    }

    /// 行のコメントの記号（`//` `#` `--`。Vim の `gc` が付け外す）。囲むコメントしかない言語（Markdown・HTML・CSS）
    /// とコメントのない言語は `None`
    #[must_use]
    pub fn line_comment(&self) -> Option<&str> {
        self.0.line_comment()
    }

    /// 機微な言語か（定義の `sensitive = true`）。
    ///
    /// 等しさ（`==`）は名前だけで決めるので、定義を読み直して `sensitive` が変わっても `==` は真のまま。
    /// 機微かどうかは `==` でなく、これで比べる
    #[must_use]
    pub fn is_sensitive(&self) -> bool {
        self.0.sensitivity() == Sensitivity::Sensitive
    }

    /// パスから引いた言語 `detected` に替えるか（機微が勝つ）: `detected` が機微な言語で、自分と同じ読み込みの
    /// 定義でなければ `detected`。ほかは `None`（今の言語のまま）。
    ///
    /// 機微な定義に当たるパスのタブは、今の言語によらず機微にする（保存した・定義を読み直した・セッションから
    /// 戻したとき）。手で選んだ言語や、定義を読めない間に決まった言語のままだと、セッションや最近開いたファイルに
    /// 残ってしまうため。機微でない言語に当たるときは替えない（手で選んだ言語を残す）
    #[must_use]
    pub fn overridden_by_sensitive(&self, detected: &Self) -> Option<Self> {
        (detected.is_sensitive() && !detected.same_definition(self)).then(|| detected.clone())
    }

    /// 同じ読み込みで作った定義か。
    ///
    /// 等しさ（`==`）は名前で決めるので、定義ファイルを読み直した言語とも等しい。
    /// 読み直した定義に差し替えるべきかは、こちらで見分ける
    #[must_use]
    pub fn same_definition(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// 組み込みの文法（Tree-sitter）の名前。それ以外の色の付け方なら `None`
    #[must_use]
    pub fn grammar(&self) -> Option<&str> {
        match self.engine() {
            Engine::Grammar(name) => Some(name),
            _ => None,
        }
    }

    /// Markdown か: Markdown の文法（`grammar = "markdown"`）で色を付ける言語（定義ファイルで、ほかの拡張子に
    /// Markdown を当てても Markdown）
    #[must_use]
    pub fn is_markdown(&self) -> bool {
        self.grammar() == Some("markdown")
    }

    /// Insert モードの Enter と Tab でリストの項目を続ける・字下げを変えるか。Markdown の言語だけ
    #[must_use]
    pub fn lists(&self) -> Lists {
        if self.is_markdown() {
            Lists::Markdown
        } else {
            Lists::Off
        }
    }
}

impl PartialEq for Language {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}

impl Eq for Language {}

impl std::hash::Hash for Language {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name().hash(state);
    }
}

/// `Language(名前)`。機微な言語は名前を伏せて `Language(<sensitive>)`（ログの Event → Effect の行に、機微な
/// 言語の名前を出さない。名前から、どんなファイルを開いているかが分かることがあるため）
impl std::fmt::Debug for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_sensitive() {
            f.write_str("Language(<sensitive>)")
        } else {
            write!(f, "Language({})", self.name())
        }
    }
}

/// プレーンテキスト
impl Default for Language {
    fn default() -> Self {
        Self(Arc::new(LanguageDefinition::plain(PLAIN_NAME)))
    }
}

/// 言語の一覧。先頭はプレーンテキスト
#[derive(Debug, Clone)]
pub struct Languages {
    list: Vec<Language>,
}

impl Default for Languages {
    fn default() -> Self {
        Self::builtin()
    }
}

impl Languages {
    /// 組み込みの言語だけの一覧
    #[must_use]
    pub fn builtin() -> Self {
        let mut languages = Self {
            list: vec![Language::default()],
        };
        for text in BUILTIN {
            // 組み込みの定義がすべて読めることはテストで確かめてある。読めないものは飛ばす
            if let Ok(syntax) = LanguageDefinition::parse(text) {
                languages.add(syntax);
            }
        }
        languages
    }

    /// 定義を足す。同じ名前（大文字小文字は問わない）があれば置き換え、判定では後から足したものとして扱う
    pub fn add(&mut self, syntax: LanguageDefinition) {
        let language = Language(Arc::new(syntax));
        // プレーンテキスト（先頭）は置き換えない
        if language.name().eq_ignore_ascii_case(PLAIN_NAME) {
            return;
        }
        self.list
            .retain(|known| !known.name().eq_ignore_ascii_case(language.name()));
        self.list.push(language);
    }

    /// すべての言語（メニューに並べる順）
    #[must_use]
    pub fn all(&self) -> &[Language] {
        &self.list
    }

    /// プレーンテキスト
    #[must_use]
    pub fn plain(&self) -> Language {
        self.list.first().cloned().unwrap_or_default()
    }

    /// 名前で探す（大文字小文字は問わない）
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<Language> {
        self.list
            .iter()
            .find(|language| language.name().eq_ignore_ascii_case(name))
            .cloned()
    }

    /// ファイルのパス（`/` 区切り）から決める。決まらなければプレーンテキスト
    #[must_use]
    pub fn detect_path(&self, path: &str) -> Language {
        self.find_by_path(path).unwrap_or_else(|| self.plain())
    }

    /// パスから決め、決まらなければ中身の 1 行目（頭から [`FIRST_LINE_BYTES`] まで）から決める。パスで機微でない
    /// 言語に当たっても、1 行目が機微な定義に当たれば、そちらにする（機微が勝つ）
    #[must_use]
    pub fn detect(&self, path: &str, text: &str) -> Language {
        let found = self.find_by_path(path);
        if found.as_ref().is_some_and(Language::is_sensitive) {
            return found.unwrap_or_else(|| self.plain());
        }
        let first_line = first_line_of(text);
        let by_content = |sensitive_only: bool| {
            self.newest_first()
                .find(|language| {
                    (!sensitive_only || language.is_sensitive())
                        && first_line_matches(language, first_line)
                })
                .cloned()
        };
        by_content(true)
            .or(found)
            .or_else(|| by_content(false))
            .unwrap_or_else(|| self.plain())
    }

    /// 中身の 1 行目（`#!` や `<?xml`）から決める（頭から [`FIRST_LINE_BYTES`] まで）。決まらなければ `None`
    #[must_use]
    pub fn detect_content(&self, text: &str) -> Option<Language> {
        let first_line = first_line_of(text);
        self.newest_first()
            .find(|language| first_line_matches(language, first_line))
            .cloned()
    }

    /// パスから決める。`.` の成分は見ない。そのままの成分で当てた言語にするが、ほかの読み方（[`readings`]:
    /// `..` を字の上で畳んだ成分・名前の末尾の `:行` `:行:列` を取った名前）のどれかが機微な言語に当たれば、それに
    /// する（シンボリックリンクはたどれないので、どちらが本当の置き場か決めない。無いファイルを `名前:行` で
    /// 渡すと、Shell は名前そのままで開こうとする。どちらも機微が勝つ）
    fn find_by_path(&self, path: &str) -> Option<Language> {
        let components: Vec<&str> = path
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let found = self.find_by_components(&components);
        if found.as_ref().is_some_and(Language::is_sensitive) {
            return found;
        }
        let readings = readings(&components);
        readings
            .iter()
            .find_map(|reading| {
                self.find_by_components(reading)
                    .filter(Language::is_sensitive)
            })
            .or_else(|| {
                std::iter::once(&components)
                    .chain(&readings)
                    .find_map(|reading| self.sensitive_ignoring_case(reading))
            })
            .or(found)
    }

    /// 機微な定義にだけ、大文字小文字を区別せずに当てる（`paths`・`file_names`・`file_patterns`。`extensions` は
    /// もとから区別しない）。大文字小文字を区別しないボリューム（mac の既定）では、実体が `Work` のフォルダを
    /// `~/work` で開けて、`A.DAT` も `a.dat` と同じファイルなので、区別すると機微な定義に当たらないことがある。
    /// 機微でない定義の当たり方は変えない（区別して当てる）
    fn sensitive_ignoring_case(&self, components: &[&str]) -> Option<Language> {
        let lower: Vec<String> = components.iter().map(|part| part.to_lowercase()).collect();
        let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
        let name = *lower.last()?;
        let extension = extension_of(name);
        self.newest_first()
            .find(|language| {
                let detection = &language.0.detection;
                language.is_sensitive()
                    && (detection.paths.iter().any(|pattern| {
                        let pattern: Vec<String> =
                            pattern.iter().map(|part| part.to_lowercase()).collect();
                        path_matches(&pattern, &lower)
                    }) || detection
                        .file_names
                        .iter()
                        .any(|known| known.to_lowercase() == name)
                        || extension
                            .as_ref()
                            .is_some_and(|extension| detection.extensions.contains(extension))
                        || detection
                            .file_patterns
                            .iter()
                            .any(|pattern| glob_matches(&pattern.to_lowercase(), name)))
            })
            .cloned()
    }

    /// `/` で分けた成分（空と `.` を除いたもの）から決める。強い判定の段から順に、同じ段は後から足した定義から
    /// 当てる。ただし機微な定義は、どの段で当たっても、機微でない定義より先にする（機微が勝つ。強い段の機微でない
    /// 定義・同じ段のあとから足した機微でない定義にも勝つ）。機微でない定義どうしの当たり方は変えない
    fn find_by_components(&self, components: &[&str]) -> Option<Language> {
        let name = *components.last()?;
        let extension = extension_of(name);
        // 強い判定から順に、当たる言語を探す
        let tiers: [&dyn Fn(&Language) -> bool; 4] = [
            &|language| {
                language
                    .0
                    .detection
                    .paths
                    .iter()
                    .any(|pattern| path_matches(pattern, components))
            },
            &|language| {
                language
                    .0
                    .detection
                    .file_names
                    .iter()
                    .any(|known| known == name)
            },
            &|language| {
                extension
                    .as_ref()
                    .is_some_and(|extension| language.0.detection.extensions.contains(extension))
            },
            &|language| {
                language
                    .0
                    .detection
                    .file_patterns
                    .iter()
                    .any(|pattern| glob_matches(pattern, name))
            },
        ];
        let in_tiers = |sensitive_only: bool| {
            tiers.iter().find_map(|matches| {
                self.newest_first().find(|language| {
                    (!sensitive_only || language.is_sensitive()) && matches(language)
                })
            })
        };
        in_tiers(true).or_else(|| in_tiers(false)).cloned()
    }

    /// Markdown のコードブロックに書いた言語（[`code_block_word`]）に当てる言語。言語の名前・文法の名前（どちらも
    /// 大文字小文字は問わない）、ファイルの名前（`Makefile`）、拡張子（`rs` `yml`）の順に探す。知らない名前と、
    /// 色を付けない言語なら `None`
    #[must_use]
    pub fn for_code_block(&self, info: &str) -> Option<Language> {
        let word = code_block_word(info)?;
        let by_grammar = || {
            self.newest_first()
                .find(|language| {
                    language
                        .grammar()
                        .is_some_and(|grammar| grammar.eq_ignore_ascii_case(word))
                })
                .cloned()
        };
        self.by_name(word)
            .or_else(by_grammar)
            .or_else(|| self.find_by_path(word))
            .or_else(|| self.find_by_path(&format!("code.{word}")))
            .filter(|language| !language.is_plain())
    }

    /// 後から足したものを先に見る
    fn newest_first(&self) -> impl Iterator<Item = &Language> {
        self.list.iter().rev()
    }
}

/// Markdown のコードブロックの柵に書いた言語の名前（```` ```rust ```` の `rust`。`rust,ignore` の `,` から後ろと、
/// 空白から後ろは見ない）。書いていなければ `None`
#[must_use]
pub fn code_block_word(info: &str) -> Option<&str> {
    info.split(|c: char| c.is_whitespace() || c == ',')
        .find(|word| !word.is_empty())
}

/// 言語の 1 行目の判定（`first_line`）が `first_line` に合うか
fn first_line_matches(language: &Language, first_line: &str) -> bool {
    language
        .0
        .detection
        .first_line
        .as_ref()
        .is_some_and(|regex| regex.is_match(first_line))
}

/// ファイル名の拡張子（小文字）。`.gitignore` のように先頭の `.` だけのものは拡張子なし
fn extension_of(name: &str) -> Option<String> {
    let dot = name.rfind('.').filter(|&dot| dot > 0)?;
    let extension = &name[dot + 1..];
    (!extension.is_empty()).then(|| extension.to_lowercase())
}

/// パスの成分の、そのままでない読み方: `..` を字の上で畳んだ成分（[`fold_parents`]）と、そのままの成分・畳んだ
/// 成分それぞれの名前から末尾の `:行` `:行:列` を取ったもの（[`crate::cli::candidates`] と同じ読み方）
fn readings<'a>(components: &[&'a str]) -> Vec<Vec<&'a str>> {
    let folded = fold_parents(components);
    let mut bases = vec![components.to_vec()];
    if folded != components {
        bases.push(folded);
    }
    let mut readings = Vec::new();
    for base in bases {
        let Some((&name, folders)) = base.split_last() else {
            continue;
        };
        let mut rest = name;
        // `:行:列` まで（2 つまで）
        for _ in 0..2 {
            let Some((before, _)) = crate::cli::split_number(rest) else {
                break;
            };
            let mut reading = folders.to_vec();
            reading.push(before);
            readings.push(reading);
            rest = before;
        }
        if base != components {
            readings.push(base);
        }
    }
    readings
}

/// `..` の成分を、1 つ前の成分と字の上で打ち消す（頭の `..` は打ち消す相手がないので残す）
fn fold_parents<'a>(components: &[&'a str]) -> Vec<&'a str> {
    let mut folded: Vec<&str> = Vec::with_capacity(components.len());
    for &component in components {
        if component == ".." && folded.last().is_some_and(|last| *last != "..") {
            folded.pop();
        } else {
            folded.push(component);
        }
    }
    folded
}

/// パスの末尾が、パターン（`/` で分けたもの）に合うか
fn path_matches(pattern: &[String], components: &[&str]) -> bool {
    !pattern.is_empty()
        && components.len() >= pattern.len()
        && pattern
            .iter()
            .rev()
            .zip(components.iter().rev())
            .all(|(pattern, component)| glob_matches(pattern, component))
}

/// `*`（0 文字以上）と `?`（1 文字）のパターンに、名前の全体が合うか
fn glob_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    // 戻り先（最後の `*` の次と、そのとき名前のどこまで読んでいたか）を 1 つ覚える、よくあるやり方
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p + 1, n));
                p += 1;
            }
            Some(&ch) if ch == '?' || ch == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((after_star, consumed)) => {
                    p = after_star;
                    n = consumed + 1;
                    star = Some((after_star, consumed + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p.min(pattern.len())..].iter().all(|&ch| ch == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;
    use proptest::prelude::*;

    fn name_of(path: &str) -> String {
        Languages::builtin().detect_path(path).name().to_string()
    }

    #[test]
    fn all_builtin_definitions_parse_with_unique_names() {
        for text in BUILTIN {
            let syntax = LanguageDefinition::parse(text);
            assert!(syntax.is_ok(), "{syntax:?}\n{text}");
        }
        let languages = Languages::builtin();
        // プレーンテキストと、定義の数だけある（名前がぶつかって置き換わったものがない）
        assert_eq!(languages.all().len(), BUILTIN.len() + 1);
        assert!(languages.all()[0].is_plain());
        assert_eq!(languages.plain().name(), "Plain Text");
    }

    /// コードブロックの言語は、言語の名前・文法の名前・ファイルの名前・拡張子のどれでも引ける
    #[test]
    fn code_blocks_name_languages_by_name_grammar_file_name_or_extension() {
        let languages = Languages::builtin();
        let name = |info: &str| {
            languages
                .for_code_block(info)
                .map(|language| language.name().to_string())
        };
        let cases = [
            ("rust", "Rust"),
            ("Rust", "Rust"),
            ("rs", "Rust"),
            ("rust,ignore", "Rust"),
            ("python title=a.py", "Python"),
            ("py", "Python"),
            ("bash", "Shell"),
            ("sh", "Shell"),
            ("zsh", "Shell"),
            ("fish", "Shell"),
            ("yml", "YAML"),
            ("C++", "C++"),
            ("cpp", "C++"),
            ("make", "Makefile"),
            ("Makefile", "Makefile"),
            ("JSON", "JSON"),
            ("jsonc", "JSON"),
            ("ini", "Config"),
            ("env", "Env"),
            ("csv", "CSV"),
            ("tsv", "TSV"),
            ("md", "Markdown"),
            ("nix", "Nix"),
        ];
        for (info, expected) in cases {
            assert_eq!(name(info).as_deref(), Some(expected), "{info}");
        }
        for unknown in [
            "",
            "  ",
            "text",
            "Plain Text",
            "txt",
            "mermaid",
            "swift",
            "ruby",
            "rb",
            "java",
            "kotlin",
            "php",
            "zig",
            "scala",
            "elixir",
        ] {
            assert_eq!(name(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn detects_by_extension_case_insensitively() {
        let cases = [
            ("data.CSV", "CSV"),
            ("a.tsv", "TSV"),
            ("config.yml", "YAML"),
            ("README.md", "Markdown"),
            ("build.sh", "Shell"),
            ("index.htm", "HTML"),
            ("app.mjs", "JavaScript"),
            ("App.jsx", "JavaScript"),
            ("main.ts", "TypeScript"),
            ("App.tsx", "TSX"),
            ("main.go", "Go"),
            ("log.jsonl", "JSON"),
            ("settings.jsonc", "JSON"),
            ("Info.plist", "XML"),
            ("icon.svg", "XML"),
            ("main.rs", "Rust"),
            ("tool.py", "Python"),
            ("flake.nix", "Nix"),
            ("default.NIX", "Nix"),
            (".gitignore", "Plain Text"),
            ("notes", "Plain Text"),
            // 選んでも色が付かない（エディタコンポーネントに色の付け方がない）言語は入れていない
            ("Program.cs", "Plain Text"),
            ("main.swift", "Plain Text"),
            ("CMakeLists.txt", "Plain Text"),
            ("build.cmake", "Plain Text"),
            ("schema.graphql", "Plain Text"),
            ("query.gql", "Plain Text"),
            ("api.proto", "Plain Text"),
            // 組み込みから外した言語（設定フォルダの `syntax/` に定義を置けば足せる）
            ("app.rb", "Plain Text"),
            ("Gemfile", "Plain Text"),
            ("Main.java", "Plain Text"),
            ("Main.kt", "Plain Text"),
            ("index.php", "Plain Text"),
            ("main.zig", "Plain Text"),
            ("Main.scala", "Plain Text"),
            ("mix.exs", "Plain Text"),
        ];
        for (name, expected) in cases {
            assert_eq!(name_of(name), expected, "{name}");
        }
    }

    #[test]
    fn detects_by_path_and_file_name() {
        let cases = [
            ("/Users/me/.ssh/config", "Config"),
            ("/Users/me/.ssh/config.d/work", "Config"),
            ("/etc/ssh/sshd_config", "Config"),
            ("/etc/ssh/ssh_config.d/100-macos.conf", "Config"),
            ("/etc/apache2/httpd.conf", "Config"),
            ("/etc/my.cnf", "Config"),
            ("/p/php.ini", "Config"),
            ("/Users/me/project/config", "Plain Text"),
            ("/home/me/.config/zz/config.toml", "TOML"),
            ("/Users/me/.bash_profile", "Shell"),
            ("/p/.zshrc", "Shell"),
            ("/home/me/.config/fish/config.fish", "Shell"),
            ("/home/me/.config/fish/functions/gs.fish", "Shell"),
            ("/p/Makefile", "Makefile"),
        ];
        for (path, expected) in cases {
            assert_eq!(name_of(path), expected, "{path}");
        }
    }

    #[test]
    fn env_patterns_lose_to_known_extensions() {
        let cases = [
            (".env", "Env"),
            (".env.local", "Env"),
            (".env.example", "Env"),
            ("/p/app/.env.production", "Env"),
            ("prod.env", "Env"),
            (".envrc", "Shell"),
            ("env.prd", "Env"),
            ("env.stg-sb", "Env"),
            ("env.ts", "TypeScript"),
            ("env.d.ts", "TypeScript"),
            ("env.go", "Go"),
        ];
        for (name, expected) in cases {
            assert_eq!(name_of(name), expected, "{name}");
        }
    }

    #[test]
    fn detects_from_first_line_when_the_path_says_nothing() {
        let languages = Languages::builtin();
        let cases = [
            ("<?xml version=\"1.0\"?>\n<a/>", Some("XML")),
            ("\u{FEFF}<?xml version=\"1.0\"?>", Some("XML")),
            ("#!/bin/bash\necho", Some("Shell")),
            ("#!/usr/bin/env zsh", Some("Shell")),
            ("#!/usr/bin/env -S bash -e", Some("Shell")),
            ("#!/usr/bin/env fish", Some("Shell")),
            ("#!/usr/bin/env node", Some("JavaScript")),
            ("#!/usr/bin/env python3", Some("Python")),
            // 組み込みから外した言語
            ("#!/usr/bin/env ruby", None),
            ("#!/usr/bin/env php", None),
            ("echo", None),
            ("", None),
        ];
        for (text, expected) in cases {
            let found = languages.detect_content(text);
            assert_eq!(found.as_ref().map(Language::name), expected, "{text}");
        }
        // パスで決まるなら中身は見ない
        assert_eq!(languages.detect("/p/a.json", "#!/bin/sh").name(), "JSON");
        assert_eq!(languages.detect("/p/run", "#!/bin/sh").name(), "Shell");
        assert_eq!(languages.detect("/p/run", "hello").name(), "Plain Text");
    }

    /// 1 行目の判定は、1 行目の頭から `FIRST_LINE_BYTES` までを見る（それより後ろに当たる正規表現は当たらない）
    #[test]
    fn the_first_line_rule_looks_at_the_head_of_the_first_line_only() {
        let mut languages = Languages::builtin();
        languages.add(
            LanguageDefinition::parse("name = \"Sample Tail\"\nfirst_line = 'ZZTAIL'\n").unwrap(),
        );
        let found = |text: &str| {
            languages
                .detect_content(text)
                .map(|language| language.name().to_string())
        };
        let filler = |bytes: usize| "x".repeat(bytes);
        let within = format!("{}ZZTAIL", filler(FIRST_LINE_BYTES - "ZZTAIL".len()));
        assert_eq!(found(&within).as_deref(), Some("Sample Tail"));
        let past = format!("{}ZZTAIL", filler(FIRST_LINE_BYTES - "ZZTAIL".len() + 1));
        assert_eq!(found(&past), None);
        assert_eq!(languages.detect("/p/run", &past).name(), "Plain Text");
        assert_eq!(languages.detect("/p/run", &within).name(), "Sample Tail");
    }

    /// 言語の判定が見る範囲は、1 行目の頭から `FIRST_LINE_BYTES` まで。境目にかかる文字は含めない
    #[test]
    fn the_first_line_head_ends_at_the_line_end_or_the_limit_on_a_character_boundary() {
        let head = |text: &str| {
            let range = first_line_head(&StringText::new(text));
            assert_eq!(&text[range.clone()], first_line_of(text), "{range:?}");
            range
        };
        assert_eq!(head(""), 0..0);
        assert_eq!(head("ab\ncd"), 0..2);
        assert_eq!(head("ab"), 0..2);
        let long = "x".repeat(FIRST_LINE_BYTES + 10);
        assert_eq!(head(&long), 0..FIRST_LINE_BYTES);
        // 2 バイトの文字が上限をまたぐ
        let straddling = format!("{}é\nz", "x".repeat(FIRST_LINE_BYTES - 1));
        assert_eq!(head(&straddling), 0..FIRST_LINE_BYTES - 1);
        let ending = format!("{}é\nz", "x".repeat(FIRST_LINE_BYTES - 2));
        assert_eq!(head(&ending), 0..FIRST_LINE_BYTES);
    }

    /// 組み込みから外した言語は、利用者が正規表現のルールの定義を置けば足せる（利用者向けの文書の例と同じ定義）
    #[test]
    fn a_removed_language_comes_back_with_a_rules_definition() {
        const RUBY: &str = r##"
name = "Ruby"
extensions = ["rb", "rake", "gemspec"]
file_names = ["Gemfile", "Rakefile"]
first_line = '^#!.*\bruby\b'
line_comment = "#"

[[rules]]
match = '#.*'
scope = "comment"

[[rules]]
begin = '"'
end = '"'
skip = '\\.'
scope = "string"

[[rules]]
match = '\b(def|end|class|module|if|elsif|else|unless|while|do|return|yield)\b'
scope = "keyword"
"##;
        let mut languages = Languages::builtin();
        assert_eq!(languages.detect_path("app.rb").name(), "Plain Text");
        languages.add(LanguageDefinition::parse(RUBY).unwrap());
        let ruby = languages.detect_path("app.rb");
        assert_eq!(ruby.name(), "Ruby");
        assert!(ruby.rules().is_some());
        assert_eq!(languages.detect_path("Gemfile").name(), "Ruby");
        let found = languages.detect_content("#!/usr/bin/env ruby\nputs 1");
        assert_eq!(found.as_ref().map(Language::name), Some("Ruby"));
    }

    #[test]
    fn added_definitions_override_builtin_ones() {
        let mut languages = Languages::builtin();
        let count = languages.all().len();
        // 新しい言語: 拡張子がほかの言語とぶつかれば、後から足したほうが勝つ
        languages.add(
            LanguageDefinition::parse("name = \"Log\"\nextensions = [\"log\", \"md\"]\n").unwrap(),
        );
        assert_eq!(languages.all().len(), count + 1);
        assert_eq!(languages.detect_path("a.log").name(), "Log");
        assert_eq!(languages.detect_path("a.md").name(), "Log");
        // 同じ名前（大文字小文字は問わない）は置き換える
        languages
            .add(LanguageDefinition::parse("name = \"json\"\nextensions = [\"json\"]\n").unwrap());
        assert_eq!(languages.all().len(), count + 1);
        assert_eq!(languages.detect_path("a.jsonl").name(), "Plain Text");
        assert!(languages.by_name("JSON").unwrap().grammar().is_none());
        // プレーンテキストは置き換えられない
        languages.add(
            LanguageDefinition::parse("name = \"plain text\"\nextensions = [\"txt\"]\n").unwrap(),
        );
        assert_eq!(languages.detect_path("a.txt").name(), "Plain Text");
        assert!(languages.all()[0].is_plain());
    }

    #[test]
    fn languages_compare_by_name() {
        let languages = Languages::builtin();
        assert_eq!(languages.by_name("csv"), languages.by_name("CSV"));
        assert_ne!(languages.by_name("CSV"), languages.by_name("TSV"));
        assert_eq!(languages.by_name("nope"), None);
        assert_eq!(Language::default(), languages.plain());
        assert_eq!(
            languages.by_name("CSV").unwrap().delimiter(),
            Some(Delimiter::Comma)
        );
        assert_eq!(languages.by_name("Shell").unwrap().grammar(), Some("bash"));
        assert_eq!(languages.by_name("nix").unwrap().grammar(), Some("nix"));
        assert!(languages.by_name("Env").unwrap().rules().is_some());
    }

    /// 固定長のレコードの形は、レコードの言語（作り話の定義）だけが持つ
    #[test]
    fn only_record_languages_have_a_layout() {
        let mut languages = Languages::builtin();
        assert!(
            languages
                .all()
                .iter()
                .all(|language| language.records().is_none())
        );
        let definition = "name = \"Sample Records\"\n\
                          [records]\nwidth = 4\nencoding = \"UTF-8\"\n\
                          [[records.kind]]\nname = \"Line\"\n\
                          fields = [{ name = \"Code\", at = 1, len = 4 }]\n";
        languages.add(LanguageDefinition::parse(definition).unwrap());
        let records = languages.by_name("Sample Records").unwrap();
        assert_eq!(records.records().map(RecordLayout::width), Some(4));
    }

    /// リストを続けるのは Markdown の文法で色を付ける言語だけ（利用者の定義でも、名前ではなく文法で決まる）
    #[test]
    fn only_the_markdown_grammar_continues_lists() {
        let mut languages = Languages::builtin();
        assert_eq!(languages.detect_path("a.md").lists(), Lists::Markdown);
        for path in ["a.txt", "a.rs", "a.csv", "a.yaml"] {
            assert_eq!(languages.detect_path(path).lists(), Lists::Off, "{path}");
        }
        languages.add(
            LanguageDefinition::parse(
                "name = \"Notes\"\nextensions = [\"note\"]\ngrammar = \"markdown\"\n",
            )
            .unwrap(),
        );
        assert_eq!(languages.detect_path("a.note").lists(), Lists::Markdown);
    }

    /// 組み込みの言語の行のコメントの記号（Neovim の各 ftplugin の `commentstring` と同じもの。囲むコメントは持たない）
    #[test]
    fn builtin_languages_have_their_line_comment_marks() {
        let languages = Languages::builtin();
        let cases = [
            ("a.rs", Some("//")),
            ("a.ts", Some("//")),
            ("a.py", Some("#")),
            ("a.yaml", Some("#")),
            ("Makefile", Some("#")),
            ("a.lua", Some("--")),
            ("a.sql", Some("--")),
            ("a.md", None),
            ("a.html", None),
            ("a.css", None),
            ("a.json", None),
            ("a.txt", None),
        ];
        for (path, mark) in cases {
            assert_eq!(languages.detect_path(path).line_comment(), mark, "{path}");
        }
    }

    #[test]
    fn language_identity_follows_its_name() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let languages = Languages::builtin();
        let csv = languages.by_name("CSV").unwrap();
        assert!(!csv.is_plain());
        assert_eq!(format!("{csv:?}"), "Language(CSV)");
        // 名前が同じなら同じハッシュ、違えば（ふつうは）違うハッシュ
        let hash = |language: &Language| {
            let mut hasher = DefaultHasher::new();
            language.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&csv), hash(&languages.by_name("csv").unwrap()));
        assert_ne!(hash(&csv), hash(&languages.plain()));
    }

    #[test]
    fn dot_files_have_no_extension() {
        assert_eq!(name_of(".json"), "Plain Text");
        assert_eq!(name_of("a."), "Plain Text");
        assert_eq!(extension_of("a.JSON"), Some("json".to_string()));
    }

    #[test]
    fn glob_backtracks_over_repeated_prefixes() {
        assert!(glob_matches("*ab", "aab"));
        assert!(glob_matches("*.txt", "a.b.txt"));
        assert!(glob_matches("a*b", "ab"));
        assert!(glob_matches("*a*b", "xaxxb"));
        assert!(!glob_matches("*b", "ba"));
        assert!(!glob_matches("*ab", "aba"));
        assert!(!glob_matches("a*", "ba"));
    }

    #[test]
    fn reloaded_definitions_are_equal_but_not_the_same() {
        let before = Languages::builtin().by_name("Env").unwrap();
        let after = Languages::builtin().by_name("Env").unwrap();
        assert_eq!(before, after);
        assert!(!before.same_definition(&after));
        assert!(before.same_definition(&before.clone()));
    }

    /// 機微かは定義から引く。読み直して `sensitive` が変わっても `==` は真のままなので、`==` では見分けない
    #[test]
    fn sensitivity_follows_the_definition_not_the_name() {
        let definition = |sensitive: bool| {
            LanguageDefinition::parse(&format!(
                "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = {sensitive}\n"
            ))
            .unwrap()
        };
        let mut languages = Languages::builtin();
        languages.add(definition(true));
        let sensitive = languages.detect_path("a.zzsecret");
        assert!(sensitive.is_sensitive());
        languages.add(definition(false));
        let ordinary = languages.by_name("Sample Secret").unwrap();
        assert!(!ordinary.is_sensitive());
        assert_eq!(sensitive, ordinary);
        assert!(
            Languages::builtin()
                .all()
                .iter()
                .all(|language| !language.is_sensitive())
        );
    }

    /// 機微な言語は Debug の形で名前を伏せる（ログの Event → Effect の行に出る）。機微でない言語は名前のまま
    #[test]
    fn a_sensitive_language_hides_its_name_in_debug() {
        let mut languages = Languages::builtin();
        languages.add(
            LanguageDefinition::parse(
                "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        let sensitive = languages.detect_path("a.zzsecret");
        assert_eq!(format!("{sensitive:?}"), "Language(<sensitive>)");
        assert_eq!(
            format!("{:?}", languages.by_name("Markdown").unwrap()),
            "Language(Markdown)"
        );
    }

    /// 機微が勝つ: パスが機微な定義に当たれば、今の言語によらずその言語に替える。機微でない言語に当たるとき・
    /// 同じ定義のときは替えない
    #[test]
    fn a_sensitive_detection_overrides_any_language() {
        let definition = |sensitive: bool| {
            LanguageDefinition::parse(&format!(
                "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = {sensitive}\n"
            ))
            .unwrap()
        };
        let mut languages = Languages::builtin();
        languages.add(definition(true));
        let secret = languages.detect_path("a.zzsecret");
        let markdown = languages.by_name("Markdown").unwrap();
        let plain = languages.plain();
        for current in [&markdown, &plain] {
            let overridden = current.overridden_by_sensitive(&secret);
            assert!(overridden.is_some_and(|language| language.same_definition(&secret)));
        }
        assert_eq!(secret.overridden_by_sensitive(&secret), None);
        assert_eq!(markdown.overridden_by_sensitive(&plain), None);
        assert_eq!(plain.overridden_by_sensitive(&markdown), None);
        // 同じ名前の、機微でない前の定義からは替える（定義を読み直した）
        let mut before = Languages::builtin();
        before.add(definition(false));
        let ordinary = before.detect_path("a.zzsecret");
        assert!(ordinary.overridden_by_sensitive(&secret).is_some());
        assert_eq!(secret.overridden_by_sensitive(&ordinary), None);
    }

    /// `.` と `..` を含むパスでも、機微な定義の `paths`（1 成分・2 成分）に当たる。`..` はそのままの成分でも、
    /// 畳んだ成分でも当て、どちらかが機微なら機微。相対パスの 1 成分（`a.dat`）は、2 成分のパターンに当たらない
    /// （Shell が判定の前に絶対パスにする）
    #[test]
    fn sensitive_paths_match_through_dots() {
        let mut languages = Languages::builtin();
        for (name, pattern) in [("Sample One", "*.one"), ("Sample Two", "dir/*.two")] {
            languages.add(
                LanguageDefinition::parse(&format!(
                    "name = \"{name}\"\npaths = [\"{pattern}\"]\nsensitive = true\n"
                ))
                .unwrap(),
            );
        }
        let table = [
            // (パス, 1 成分のパターンに当たるか, 2 成分のパターンに当たるか)
            ("/x/dir/a", true, true),
            ("dir/a", true, true),
            ("/x/dir/./a", true, true),
            ("./dir/a", true, true),
            ("/x/dir/sub/../a", true, true),
            ("dir/sub/../a", true, true),
            ("/x/other/../dir/a", true, true),
            ("../dir/a", true, true),
            ("/x/dir/../other/a", true, false),
            ("a", true, false),
            ("./a", true, false),
            ("../a", true, false),
        ];
        for (path, one, two) in table {
            let sensitive = |extension: &str| {
                languages
                    .detect_path(&format!("{path}.{extension}"))
                    .is_sensitive()
            };
            assert_eq!((sensitive("one"), sensitive("two")), (one, two), "{path}");
        }
        // 機微でない言語は、畳んだ成分では当てない（そのままの成分で決める）
        languages.add(
            LanguageDefinition::parse("name = \"Sample Conf\"\npaths = [\"conf/*.zzconf\"]\n")
                .unwrap(),
        );
        assert!(languages.detect_path("/x/conf/sub/../a.zzconf").is_plain());
        assert_eq!(
            languages.detect_path("/x/conf/./a.zzconf").name(),
            "Sample Conf"
        );
    }

    /// 無いファイルを `名前:行` `名前:行:列` で渡すと、Shell は名前そのままで開こうとする。末尾の位置を取った名前が
    /// 機微な定義に当たれば機微にする（機微でない定義は、名前そのままで決める）
    #[test]
    fn sensitive_names_match_without_a_place() {
        let mut languages = Languages::builtin();
        for definition in [
            "name = \"Sample One\"\nextensions = [\"one\"]\nsensitive = true\n",
            "name = \"Sample Two\"\npaths = [\"dir/*.two\"]\nsensitive = true\n",
            "name = \"Sample Conf\"\nextensions = [\"zzconf\"]\n",
        ] {
            languages.add(LanguageDefinition::parse(definition).unwrap());
        }
        let table = [
            ("/x/a.one", true),
            ("/x/a.one:120", true),
            ("a.one:1:2", true),
            ("/x/dir/a.two:3", true),
            ("dir/sub/../a.two:3:4", true),
            ("/x/other/a.two:3", false),
            // 数字でない・空の位置と、3 つ目の位置は取らない（`cli::candidates` と同じ）
            ("/x/a.one:x", false),
            ("/x/a.one:", false),
            ("/x/a.one:1:2:3", false),
            ("/x/:12", false),
        ];
        for (path, sensitive) in table {
            assert_eq!(
                languages.detect_path(path).is_sensitive(),
                sensitive,
                "{path}"
            );
        }
        assert!(languages.detect_path("/x/a.zzconf:12").is_plain());
        assert_eq!(languages.detect_path("/x/a.one:12").name(), "Sample One");
    }

    /// 機微な定義は、どの段で当たっても勝つ（強い段の機微でない定義・同じ段のあとから足した機微でない定義・パスで
    /// 当たる機微でない定義と 1 行目で当たる機微な定義）。機微でない定義どうしは、今までどおり強い段が勝つ
    #[test]
    fn a_sensitive_definition_wins_in_any_tier() {
        let mut languages = Languages::builtin();
        for definition in [
            "name = \"Sample Weak Secret\"\nfile_patterns = [\"*.zzw\"]\nextensions = [\"zzs\"]\nsensitive = true\n",
            "name = \"Sample Strong\"\npaths = [\"conf/*.zzs\"]\nfile_names = [\"a.zzw\"]\nextensions = [\"zzt\"]\n",
            "name = \"Sample Head Secret\"\nfirst_line = '^ZZHEAD'\nsensitive = true\n",
            "name = \"Sample Ext\"\nextensions = [\"zzu\"]\n",
            "name = \"Sample Path\"\npaths = [\"conf/*.zzu\"]\n",
            "name = \"Sample Later\"\nextensions = [\"zzs\"]\n",
        ] {
            languages.add(LanguageDefinition::parse(definition).unwrap());
        }
        let name = |path: &str| languages.detect_path(path).name().to_string();
        // 段: paths（機微でない）と extensions（機微）・file_names（機微でない）と file_patterns（機微）
        assert_eq!(name("/x/conf/a.zzs"), "Sample Weak Secret");
        assert_eq!(name("/x/a.zzw"), "Sample Weak Secret");
        // 同じ段で、あとから足した機微でない定義（Sample Later）
        assert_eq!(name("/x/b.zzs"), "Sample Weak Secret");
        // 1 行目で当たる機微な定義は、パスで当たる機微でない定義に勝つ（中身を見るときだけ）
        assert_eq!(
            languages.detect("/x/a.zzu", "ZZHEAD x").name(),
            "Sample Head Secret"
        );
        assert_eq!(languages.detect("/x/a.zzu", "x").name(), "Sample Ext");
        assert_eq!(name("/x/a.zzu"), "Sample Ext");
        // 機微でない定義どうしは、強い段が勝つ
        assert_eq!(name("/x/conf/a.zzu"), "Sample Path");
        assert_eq!(name("/x/a.zzt"), "Sample Strong");
    }

    /// 機微な定義は、大文字小文字を区別しない当て方でも当たれば機微にする（`paths`・`file_names`・`file_patterns`。
    /// 位置を取った名前・`..` を畳んだ成分でも）。機微でない定義は、今までどおり区別する
    #[test]
    fn sensitive_definitions_match_ignoring_case() {
        let mut languages = Languages::builtin();
        for definition in [
            "name = \"Sample Case Path\"\npaths = [\"work/*.dat\"]\nsensitive = true\n",
            "name = \"Sample Case Name\"\nfile_names = [\"Vault.txt\"]\nsensitive = true\n",
            "name = \"Sample Case Pattern\"\nfile_patterns = [\"secret-*.log\"]\nsensitive = true\n",
            "name = \"Sample Case Plain\"\npaths = [\"conf/*.zzc\"]\nfile_names = [\"Plain.zzn\"]\n",
        ] {
            languages.add(LanguageDefinition::parse(definition).unwrap());
        }
        let table = [
            ("/x/work/a.dat", true),
            ("/x/Work/A.DAT", true),
            ("/x/WORK/a.Dat:12", true),
            ("/x/Work/sub/../a.DAT", true),
            ("/x/other/A.DAT", false),
            ("/x/vault.TXT", true),
            ("/x/SECRET-1.LOG", true),
            ("/x/secret.log", false),
        ];
        for (path, sensitive) in table {
            assert_eq!(
                languages.detect_path(path).is_sensitive(),
                sensitive,
                "{path}"
            );
        }
        // 機微でない定義は区別して当てる
        assert_eq!(
            languages.detect_path("/x/conf/a.zzc").name(),
            "Sample Case Plain"
        );
        assert!(languages.detect_path("/x/Conf/a.zzc").is_plain());
        assert!(languages.detect_path("/x/plain.zzn").is_plain());
    }

    #[test]
    fn glob_matches_whole_names() {
        assert!(glob_matches(".env.*", ".env.local"));
        assert!(!glob_matches(".env.*", ".env"));
        assert!(glob_matches("*", ""));
        assert!(glob_matches("a*b*c", "aXXbYYc"));
        assert!(!glob_matches("a*b*c", "aXXbYY"));
        assert!(glob_matches("?.txt", "a.txt"));
        assert!(!glob_matches("?.txt", "ab.txt"));
        assert!(glob_matches("あ*", "あいう"));
    }

    /// 組み込みのルール（Env）が、値・変数・コメントを塗り分ける
    #[test]
    fn builtin_env_rules_paint_keys_values_and_comments() {
        let env = Languages::builtin().by_name("Env").unwrap();
        let rules = env.rules().unwrap();
        let paint = |line: &'static str| -> Vec<(&str, String)> {
            rules
                .highlight_line(line, super::super::rules::LineState::START)
                .0
                .into_iter()
                .map(|span| (&line[span.range], rules.scope_name(span.scope).to_string()))
                .collect()
        };
        let named = |pairs: &[(&'static str, &str)]| -> Vec<(&'static str, String)> {
            pairs
                .iter()
                .map(|(text, scope)| (*text, (*scope).to_string()))
                .collect()
        };
        assert_eq!(
            paint("export API_KEY=abc$HOME # note"),
            named(&[
                ("export", "keyword"),
                ("API_KEY", "property"),
                ("=", "operator"),
                ("abc", "string"),
                ("$HOME", "variable.special"),
                (" # note", "comment"),
            ])
        );
        assert_eq!(paint("# KEY=1"), named(&[("# KEY=1", "comment")]));
        assert_eq!(
            paint("A='x $y'"),
            named(&[("A", "property"), ("=", "operator"), ("'x $y'", "string")])
        );
    }

    /// 性質テストが使う、組み込みの言語の一覧。1 例ごとに作ると、組み込みの定義を毎回読み直して 1 例に 20 ms ほど
    /// かかるので、1 度だけ作る
    static BUILTIN_LANGUAGES: std::sync::LazyLock<Languages> =
        std::sync::LazyLock::new(Languages::builtin);

    proptest! {
        /// 拡張子の大文字小文字は問わない
        #[test]
        fn extension_is_case_insensitive(stem in "[a-z]{1,6}", extension in "[a-zA-Z0-9]{1,8}") {
            let languages = &*BUILTIN_LANGUAGES;
            prop_assert_eq!(
                languages.detect_path(&format!("{stem}.{extension}")),
                languages.detect_path(&format!("{stem}.{}", extension.to_uppercase()))
            );
        }

        /// 置き場所が特別でなければ、フォルダは判定に関わらない
        #[test]
        fn directory_does_not_matter_for_ordinary_names(
            directory in "(/[a-z]{1,8}){0,3}",
            name in "[a-zA-Z0-9_-]{1,10}\\.[a-z]{1,5}",
        ) {
            let languages = &*BUILTIN_LANGUAGES;
            prop_assume!(!directory.ends_with("/config.d") && !directory.ends_with("_config.d"));
            prop_assert_eq!(
                languages.detect_path(&format!("{directory}/{name}")),
                languages.detect_path(&name)
            );
        }

        /// `*` を含まないパターンは、同じ文字列にだけ合う
        #[test]
        fn glob_without_wildcards_is_equality(pattern in "[a-z.]{0,8}", name in "[a-z.]{0,8}") {
            prop_assert_eq!(glob_matches(&pattern, &name), pattern == name);
        }

        /// `*` はどんな名前にも合い、前後に付けても合う
        #[test]
        fn star_matches_anything(name in "[a-zA-Z0-9._-]{0,12}", cut in 0usize..12) {
            prop_assert!(glob_matches("*", &name));
            let cut = cut.min(name.len());
            let pattern = format!("{}*", &name[..cut]);
            prop_assert!(glob_matches(&pattern, &name));
        }
    }
}
