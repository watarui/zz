//! 言語の一覧と、ファイルに当てる言語の判定。
//!
//! 言語は列挙型ではなくデータ（定義ファイルから読んだ [`Syntax`]）で持つ。組み込みの言語も同じ形の定義ファイルで、
//! 実行ファイルに入れてある（`crates/core/syntaxes/*.toml`）。利用者が設定フォルダの `syntax/` に置いた定義は、
//! あとから [`Languages::add`] で足す（同じ名前なら置き換わるので、組み込みの言語も上書きできる）。
//!
//! 判定の強さは `paths` > `file_names` > `extensions` > `file_patterns` > `first_line`。
//! 同じ強さなら、後から足した定義（利用者のもの）が勝つ。

use std::sync::Arc;

use super::definition::{Engine, Syntax};
use super::rules::RuleSet;
use crate::sheet::Delimiter;
use crate::transform::lists::Lists;

/// 色を付けない言語の名前（画面では訳して出す）
pub const PLAIN_NAME: &str = crate::text!("Plain Text");

/// 組み込みの言語の定義（メニューに並べる順）
pub(crate) const BUILTIN: [&str; 33] = [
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
    include_str!("../../syntaxes/ruby.toml"),
    include_str!("../../syntaxes/c.toml"),
    include_str!("../../syntaxes/cpp.toml"),
    include_str!("../../syntaxes/java.toml"),
    include_str!("../../syntaxes/kotlin.toml"),
    include_str!("../../syntaxes/php.toml"),
    include_str!("../../syntaxes/lua.toml"),
    include_str!("../../syntaxes/zig.toml"),
    include_str!("../../syntaxes/scala.toml"),
    include_str!("../../syntaxes/elixir.toml"),
    include_str!("../../syntaxes/nix.toml"),
    include_str!("../../syntaxes/lean.toml"),
    include_str!("../../syntaxes/diff.toml"),
    include_str!("../../syntaxes/make.toml"),
];

/// 1 つの言語（定義への参照。写すのは安い）。
///
/// 同じかどうかは名前で決める（定義を読み直しても、同じ名前なら同じ言語として扱う）
#[derive(Clone)]
pub struct Language(Arc<Syntax>);

impl Language {
    /// メニューとステータスバーに出す名前
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.name()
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

    /// 行のコメントの記号（`//` `#` `--`。Vim の `gc` が付け外す）。囲むコメントしかない言語（Markdown・HTML・CSS）
    /// とコメントのない言語は `None`
    #[must_use]
    pub fn line_comment(&self) -> Option<&str> {
        self.0.line_comment()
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

    /// Insert モードの Enter と Tab でリストの項目を続ける・字下げを変えるか。Markdown の文法
    /// （`grammar = "markdown"`）で色を付ける言語だけ（定義ファイルで、ほかの拡張子に Markdown を当てても効く）
    #[must_use]
    pub fn lists(&self) -> Lists {
        match self.grammar() {
            Some("markdown") => Lists::Markdown,
            _ => Lists::Off,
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

impl std::fmt::Debug for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Language({})", self.name())
    }
}

/// プレーンテキスト
impl Default for Language {
    fn default() -> Self {
        Self(Arc::new(Syntax::plain(PLAIN_NAME)))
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
            if let Ok(syntax) = Syntax::parse(text) {
                languages.add(syntax);
            }
        }
        languages
    }

    /// 定義を足す。同じ名前（大文字小文字は問わない）があれば置き換え、判定では後から足したものとして扱う
    pub fn add(&mut self, syntax: Syntax) {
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

    /// パスから決め、決まらなければ中身の 1 行目から決める
    #[must_use]
    pub fn detect(&self, path: &str, text: &str) -> Language {
        self.find_by_path(path)
            .or_else(|| self.detect_content(text))
            .unwrap_or_else(|| self.plain())
    }

    /// 中身の 1 行目（`#!` や `<?xml`）から決める。決まらなければ `None`
    #[must_use]
    pub fn detect_content(&self, text: &str) -> Option<Language> {
        let first_line = text.split('\n').next().unwrap_or("");
        self.newest_first()
            .find(|language| {
                language
                    .0
                    .detection
                    .first_line
                    .as_ref()
                    .is_some_and(|regex| regex.is_match(first_line))
            })
            .cloned()
    }

    fn find_by_path(&self, path: &str) -> Option<Language> {
        let components: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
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
                    .any(|pattern| path_matches(pattern, &components))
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
        tiers
            .iter()
            .find_map(|matches| self.newest_first().find(|language| matches(language)))
            .cloned()
    }

    /// 後から足したものを先に見る
    fn newest_first(&self) -> impl Iterator<Item = &Language> {
        self.list.iter().rev()
    }
}

/// ファイル名の拡張子（小文字）。`.gitignore` のように先頭の `.` だけのものは拡張子なし
fn extension_of(name: &str) -> Option<String> {
    let dot = name.rfind('.').filter(|&dot| dot > 0)?;
    let extension = &name[dot + 1..];
    (!extension.is_empty()).then(|| extension.to_lowercase())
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
    use proptest::prelude::*;

    fn name_of(path: &str) -> String {
        Languages::builtin().detect_path(path).name().to_string()
    }

    #[test]
    fn all_builtin_definitions_parse_with_unique_names() {
        for text in BUILTIN {
            let syntax = Syntax::parse(text);
            assert!(syntax.is_ok(), "{syntax:?}\n{text}");
        }
        let languages = Languages::builtin();
        // プレーンテキストと、定義の数だけある（名前がぶつかって置き換わったものがない）
        assert_eq!(languages.all().len(), BUILTIN.len() + 1);
        assert!(languages.all()[0].is_plain());
        assert_eq!(languages.plain().name(), "Plain Text");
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
            ("Main.lean", "Lean"),
            ("lakefile.lean", "Lean"),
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
            ("#!/usr/bin/env node", Some("JavaScript")),
            ("#!/usr/bin/env python3", Some("Python")),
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

    #[test]
    fn added_definitions_override_builtin_ones() {
        let mut languages = Languages::builtin();
        let count = languages.all().len();
        // 新しい言語: 拡張子がほかの言語とぶつかれば、後から足したほうが勝つ
        languages.add(Syntax::parse("name = \"Log\"\nextensions = [\"log\", \"md\"]\n").unwrap());
        assert_eq!(languages.all().len(), count + 1);
        assert_eq!(languages.detect_path("a.log").name(), "Log");
        assert_eq!(languages.detect_path("a.md").name(), "Log");
        // 同じ名前（大文字小文字は問わない）は置き換える
        languages.add(Syntax::parse("name = \"json\"\nextensions = [\"json\"]\n").unwrap());
        assert_eq!(languages.all().len(), count + 1);
        assert_eq!(languages.detect_path("a.jsonl").name(), "Plain Text");
        assert!(languages.by_name("JSON").unwrap().grammar().is_none());
        // プレーンテキストは置き換えられない
        languages.add(Syntax::parse("name = \"plain text\"\nextensions = [\"txt\"]\n").unwrap());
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

    /// リストを続けるのは Markdown の文法で色を付ける言語だけ（利用者の定義でも、名前ではなく文法で決まる）
    #[test]
    fn only_the_markdown_grammar_continues_lists() {
        let mut languages = Languages::builtin();
        assert_eq!(languages.detect_path("a.md").lists(), Lists::Markdown);
        for path in ["a.txt", "a.rs", "a.csv", "a.yaml"] {
            assert_eq!(languages.detect_path(path).lists(), Lists::Off, "{path}");
        }
        languages.add(
            Syntax::parse("name = \"Notes\"\nextensions = [\"note\"]\ngrammar = \"markdown\"\n")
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

    /// 組み込みのルール（Lean）が、代表的なコードを期待の種類に塗り分ける。ブロックのコメントは行をまたぐ
    #[test]
    fn builtin_lean_rules_paint_representative_code() {
        use super::super::rules::LineState;

        let lean = Languages::builtin().by_name("Lean").unwrap();
        let rules = lean.rules().unwrap();
        let paint = |line: &'static str, state: LineState| {
            let (spans, next) = rules.highlight_line(line, state);
            let painted: Vec<(&str, &str)> = spans
                .into_iter()
                .map(|span| (&line[span.range], rules.scope_name(span.scope)))
                .collect();
            (painted, next)
        };
        let line = |line: &'static str| paint(line, LineState::START).0;
        assert_eq!(
            line("theorem add_zero' (n : Nat) : n + 0 = n := by simp -- done"),
            [
                ("theorem", "keyword"),
                ("add_zero'", "function"),
                ("0", "number"),
                (":=", "operator"),
                ("by", "keyword"),
                ("-- done", "comment"),
            ]
        );
        assert_eq!(
            line("@[simp] def isA (c : Char) : Bool := c == 'a' && true"),
            [
                ("@[simp]", "attribute"),
                ("def", "keyword"),
                ("isA", "function"),
                (":=", "operator"),
                ("'a'", "string"),
                ("true", "boolean"),
            ]
        );
        assert_eq!(
            line("structure Point where"),
            [
                ("structure", "keyword"),
                ("Point", "type"),
                ("where", "keyword"),
            ]
        );
        assert_eq!(
            line("example (p : Prop) : ∀ n : Nat, n = n := fun n => rfl"),
            [
                ("example", "keyword"),
                ("Prop", "type"),
                ("∀", "keyword"),
                (":=", "operator"),
                ("fun", "keyword"),
                ("=>", "operator"),
            ]
        );
        assert_eq!(
            line(r#"#eval s!"x = {x}\n" ++ "a\"b""#),
            [
                ("#eval", "preproc"),
                ("s!\"x = ", "string"),
                ("{x}", "embedded"),
                ("\\n", "string.escape"),
                ("\"", "string"),
                ("\"a", "string"),
                ("\\\"", "string.escape"),
                ("b\"", "string"),
            ]
        );
        assert_eq!(
            line("have h' := h₁' x"),
            [("have", "keyword"), (":=", "operator")],
            "名前の ' は文字ではない"
        );
        // ブロックのコメント（ドキュメント）は行をまたぐ
        let (first, open) = paint("/-- A point.", LineState::START);
        assert_eq!(first, [("/-- A point.", "comment.doc")]);
        assert_ne!(open, LineState::START);
        let (second, closed) = paint("  -- still a comment -/ def p := 1", open);
        assert_eq!(
            second,
            [
                ("  -- still a comment -/", "comment.doc"),
                ("def", "keyword"),
                ("p", "function"),
                (":=", "operator"),
                ("1", "number"),
            ]
        );
        assert_eq!(closed, LineState::START);
        assert_eq!(
            line("/- a -/ open Nat"),
            [("/- a -/", "comment"), ("open", "keyword")]
        );
    }

    proptest! {
        /// 拡張子の大文字小文字は問わない
        #[test]
        fn extension_is_case_insensitive(stem in "[a-z]{1,6}", extension in "[a-zA-Z0-9]{1,8}") {
            let languages = Languages::builtin();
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
            let languages = Languages::builtin();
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
