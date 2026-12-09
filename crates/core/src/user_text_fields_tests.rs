//! 利用者の文字の抜けの見張り: Event・Effect の類の欄に、裸の文字列とパスがないことを、ソースを読んで確かめる。
//!
//! 根は、名前が `Event` `Effect` `Command` `Request` `Action` で終わる enum と、名前の決まりに合わない
//! [`MORE_ROOTS`]。根の欄の型からたどれる型（同じ crate の struct・enum・型の別名）の欄も見る。裸の文字列とパス
//! （[`BARE`]）があれば落ちる。利用者の文字は `UserText`、パスは `UserPath` に包む（[`crate::user_text`]）。
//! そうすれば、根の型の `derive(Debug)` の出力（ログの行）に、利用者の文字が出ない。
//!
//! - 手書きの `Debug` を持つ型の中は見ない。どう伏せるかを [`HAND_WRITTEN_DEBUG`] に書く（載っていなければ落ちる）
//! - `UserText<…>` の中と `&'static str`（コードに書いた決まった文字列）は見ない
//! - 決まった名前（Core が作る名前）を持つ欄は、理由つきで [`FIXED_NAMES`] に載せる
//! - `char` は見ない（打った 1 文字。キーは `trace` の行にだけ出す、で守る）。Shell の型も見ない
//! - 見るのは製品のコードだけ（`#[cfg(test)]` の項目と、テストのモジュールは除く）
//!
//! どの表の行も 1 度は当たること（直したあとに古い行が残ると落ちる）。
//!
//! 型の名前は、定義のあるモジュールから書く（`vim::effect::Notice`。同じ名前の型がほかのモジュールにもあるため）。
//! 欄は、enum なら `変種.欄`（名前のない欄は `変種.0`）、struct なら `欄`（名前のない欄は `0`）、型の別名なら `=`。
//! 欄の型に書いた名前は、その場に書いたパス → 同じモジュールの定義 → ファイルの中で同じ名前で終わるパス（`use`）の
//! 順に定義へたどる。どれでも決まらなければ、同じ名前の定義をすべてたどる（多めに見る）。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use crate::layering::{CodePath, code_only, declared_modules, paths, without_test_items};

/// 欄の型に出てはならない名前: 文字列とパス（借りた `&str`・`Box<str>`・`Cow<str>` も `str` で当たる）と、
/// `Debug` がパターンを出す `Regex`
const BARE: &[&str] = &[
    "String", "str", "PathBuf", "Path", "OsString", "OsStr", "Regex",
];

/// 名前の決まりに合わないが、根として見る型（理由つき）
const MORE_ROOTS: &[(&str, &str)] = &[
    (
        "app::ex_palette::ExChoice",
        "パレットで選んだ候補ですること。打った Ex を Vim に渡す",
    ),
    (
        "app::ex_palette::ExItem",
        "パレットに並べる候補。打った Ex をそのまま持つ",
    ),
];

/// 手書きの `Debug` を持つ型（中は見ない）と、どう伏せるか
const HAND_WRITTEN_DEBUG: &[(&str, &str)] = &[(
    "syntax::registry::Language",
    "言語の名前だけを出す（定義の中身は出さない）",
)];

/// 決まった名前（Core が作る名前）を持つ欄（型・欄・理由）
const FIXED_NAMES: &[(&str, &str, &str)] = &[(
    "sheet::sort_query::Sorted",
    "0",
    "列の英字（`B`）。並べ替えた鍵の列を Core が名前にしたもの",
)];

/// まだ包んでいない欄（型・欄）。包むたびに行を消し、なくなったら表ごと消す
const PENDING: &[(&str, &str)] = &[
    ("app::document::DocumentEffect", "Reload.text"),
    ("app::document::DocumentEvent", "Loaded.path"),
    ("app::document::DocumentEvent", "Saved.path"),
    ("app::ex_palette::ExChoice", "Submit.0"),
    ("app::ex_palette::ExItem", "Run.0"),
    ("app::find::FindEffect", "Replace.text"),
    ("app::find::FindEvent", "PatternChanged.0"),
    ("app::find::FindEvent", "ReplacementChanged.0"),
    ("app::table::TableEffect", "Copy.0"),
    ("app::table::TableEffect", "OpenCellEditor.text"),
    ("app::table::TableEvent", "Paste.0"),
    ("cli::Request", "Diff.new"),
    ("cli::Request", "Diff.old"),
    ("cli::Request", "Open.path"),
    ("encoding::codec::DecodedFile", "text"),
    ("pattern::Pattern", "regex"),
    ("pattern::Pattern", "text"),
    ("transform::edit::TextEdit", "text"),
    ("vim::effect::InsertSource", "External.0"),
    ("vim::effect::InsertSource", "File.0"),
    ("vim::effect::Notice", "CharacterBytes.0"),
    ("vim::effect::Notice", "CharacterCode.0"),
    ("vim::effect::Notice", "InvalidPattern.0"),
    ("vim::effect::Notice", "Marks.0"),
    ("vim::effect::Notice", "NotAnEditorCommand.0"),
    ("vim::effect::Notice", "PatternNotFound.0"),
    ("vim::effect::Notice", "Registers.0"),
    ("vim::effect::TabRequest", "Edit.0"),
    ("vim::effect::VimEffect", "CopyToClipboard.text"),
    ("vim::effect::VimEffect", "FilterThroughExternal.command"),
    ("vim::effect::VimEffect", "Replace.text"),
    ("vim::effect::VimEffect", "RunExternal.0"),
    ("vim::effect::VimEffect", "RunNormal.keys"),
    ("vim::effect::VimEffect", "SaveAs.name"),
    ("vim::ex::ExCommand", "DeleteMatching.pattern"),
    ("vim::ex::ExCommand", "External.0"),
    ("vim::ex::ExCommand", "Filter.command"),
    ("vim::ex::ExCommand", "Global.pattern"),
    ("vim::ex::ExCommand", "Normal.keys"),
    ("vim::ex::ExCommand", "Registers.0"),
    ("vim::ex::ExCommand", "SaveAs.name"),
    ("vim::ex::GlobalCommand", "Ex.0"),
    ("vim::ex::GlobalCommand", "Normal.0"),
    ("vim::ex::substitute::Substitute", "pattern"),
    ("vim::ex::substitute::Substitute", "replacement"),
    ("vim::input::Event", "ClipboardRead.0"),
    ("vim::input::Event", "CommandLineChanged.0"),
    ("vim::input::Event", "CommandLineSubmitted.0"),
];

/// 読んだソースの 1 ファイル
struct Source {
    /// crate の根からのモジュールのパス（`vim::effect`。根は空）
    module: String,
    /// コメント・文字列・テストの項目を除いたコード
    code: String,
}

/// 型の定義
struct Definition {
    /// `vim::effect::Notice`
    qualified: String,
    name: String,
    /// 定義のあるファイルの番号（[`Source`]）
    source: usize,
    is_enum: bool,
    /// 型引数の名前（たどらない）
    generics: Vec<String>,
    /// 欄の名前（`変種.欄`）と型の字句
    fields: Vec<(String, Vec<String>)>,
}

/// 見張りの結果
#[derive(Debug, Default, PartialEq, Eq)]
struct Findings {
    /// 根（モジュールから書いた名前）
    roots: BTreeSet<String>,
    /// 裸の文字列・パスを持つ欄（型・欄）
    bare: BTreeSet<(String, String)>,
    /// たどって行き着いた、手書きの `Debug` を持つ型
    hand_written: BTreeSet<String>,
}

/// `src` の下の製品のソースを、`lib.rs` から `mod` の宣言をたどって読む（`#[cfg(test)]` のモジュールは除く）
fn product_sources(src: &Path) -> Vec<Source> {
    fn visit(file: &Path, module: &str, sources: &mut Vec<Source>) {
        let source = fs::read_to_string(file).unwrap();
        let code = without_test_items(&code_only(&source));
        let is_root = matches!(
            file.file_name().and_then(|name| name.to_str()),
            Some("lib.rs" | "mod.rs")
        );
        let dir: PathBuf = if is_root {
            file.parent().unwrap().to_path_buf()
        } else {
            file.with_extension("")
        };
        for child in declared_modules(&code) {
            let flat = dir.join(format!("{child}.rs"));
            let nested = dir.join(&child).join("mod.rs");
            let child_file = if flat.is_file() { flat } else { nested };
            assert!(child_file.is_file(), "{} がない", child_file.display());
            let child_module = if module.is_empty() {
                child
            } else {
                format!("{module}::{child}")
            };
            visit(&child_file, &child_module, sources);
        }
        sources.push(Source {
            module: module.to_string(),
            code,
        });
    }
    let mut sources = Vec::new();
    visit(&src.join("lib.rs"), "", &mut sources);
    sources
}

/// コードを字句に分ける: 名前・ライフタイム（`'a`）・数・`::` `->` `=>`・ほかの 1 文字
fn tokens(code: &str) -> Vec<String> {
    let chars: Vec<char> = code.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    let word = |from: usize| {
        chars[from..]
            .iter()
            .take_while(|c| c.is_alphanumeric() || **c == '_')
            .count()
    };
    while let Some(&c) = chars.get(at) {
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        let length = if c.is_alphanumeric() || c == '_' {
            word(at)
        } else if c == '\'' {
            1 + word(at + 1)
        } else if matches!(
            (c, chars.get(at + 1)),
            (':', Some(':')) | ('-' | '=', Some('>'))
        ) {
            2
        } else {
            1
        };
        found.push(chars[at..at + length].iter().collect());
        at += length;
    }
    found
}

fn is_name(token: &str) -> bool {
    token
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
}

/// `from` の開き括弧に対応する閉じ括弧の位置（閉じていなければ末尾）
fn closing(tokens: &[String], from: usize) -> usize {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(from) {
        match token.as_str() {
            "(" | "[" | "{" | "<" => depth += 1,
            ")" | "]" | "}" | ">" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// 括弧の外の `,` で分ける（空のものは除く）
fn split_commas(tokens: &[String]) -> Vec<&[String]> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (at, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "(" | "[" | "{" | "<" => depth += 1,
            ")" | "]" | "}" | ">" => depth = depth.saturating_sub(1),
            "," if depth == 0 => {
                parts.push(&tokens[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&tokens[start..]);
    parts.retain(|part| !part.is_empty());
    parts
}

/// 頭の属性（`#[…]`）と公開の範囲（`pub` `pub(crate)`）を除いたもの
fn without_attributes(mut tokens: &[String]) -> &[String] {
    loop {
        match tokens {
            [hash, open, ..] if hash == "#" && open == "[" => {
                tokens = &tokens[closing(tokens, 1) + 1..];
            }
            [visibility, open, ..] if visibility == "pub" && open == "(" => {
                tokens = &tokens[closing(tokens, 1) + 1..];
            }
            [visibility, ..] if visibility == "pub" => tokens = &tokens[1..],
            _ => return tokens,
        }
    }
}

/// 名前のある欄（`a: T, b: U`）を、名前と型の字句に
fn named_fields(body: &[String], prefix: &str) -> Vec<(String, Vec<String>)> {
    split_commas(body)
        .into_iter()
        .filter_map(|field| {
            let field = without_attributes(field);
            let colon = field.iter().position(|token| token == ":")?;
            Some((
                format!("{prefix}{}", field[colon - 1]),
                field[colon + 1..].to_vec(),
            ))
        })
        .collect()
}

/// 名前のない欄（`(T, U)`）を、番号と型の字句に
fn tuple_fields(body: &[String], prefix: &str) -> Vec<(String, Vec<String>)> {
    split_commas(body)
        .into_iter()
        .enumerate()
        .map(|(index, field)| {
            (
                format!("{prefix}{index}"),
                without_attributes(field).to_vec(),
            )
        })
        .collect()
}

/// 型引数の名前（`<'a, T: X = Y, const N: usize>` なら `T` と `N`）
fn generic_names(generics: &[String]) -> Vec<String> {
    split_commas(generics)
        .into_iter()
        .filter_map(|part| {
            let part = part.strip_prefix(&["const".to_string()]).unwrap_or(part);
            part.first()
                .filter(|token| is_name(token))
                .map(ToString::to_string)
        })
        .collect()
}

/// ファイルの中の型の定義（struct・enum と、モジュールの直下の型の別名）
fn definitions(source: usize, module: &str, tokens: &[String]) -> Vec<Definition> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        let keyword = token.as_str();
        let is_alias = keyword == "type" && depth == 0;
        if !(matches!(keyword, "struct" | "enum") || is_alias) {
            continue;
        }
        let Some(name) = tokens.get(at + 1).filter(|name| is_name(name)) else {
            continue;
        };
        let mut next = at + 2;
        let mut generics = Vec::new();
        if tokens.get(next).is_some_and(|token| token == "<") {
            let end = closing(tokens, next);
            generics = generic_names(&tokens[next + 1..end]);
            next = end + 1;
        }
        // `where …` は飛ばす（本体の `{` `(` か、終わりの `;` `=` まで）
        while tokens
            .get(next)
            .is_some_and(|token| !matches!(token.as_str(), "{" | "(" | ";" | "="))
        {
            next += 1;
        }
        let fields = match tokens.get(next).map(String::as_str) {
            Some("=") if is_alias => {
                let end = tokens[next..]
                    .iter()
                    .position(|token| token == ";")
                    .map_or(tokens.len(), |offset| next + offset);
                vec![("=".to_string(), tokens[next + 1..end].to_vec())]
            }
            Some("(") if keyword == "struct" => {
                tuple_fields(&tokens[next + 1..closing(tokens, next)], "")
            }
            Some("{") if keyword == "struct" => {
                named_fields(&tokens[next + 1..closing(tokens, next)], "")
            }
            Some("{") if keyword == "enum" => variants(&tokens[next + 1..closing(tokens, next)]),
            _ => Vec::new(),
        };
        let qualified = if module.is_empty() {
            name.clone()
        } else {
            format!("{module}::{name}")
        };
        found.push(Definition {
            qualified,
            name: name.clone(),
            source,
            is_enum: keyword == "enum",
            generics,
            fields,
        });
    }
    found
}

/// enum の変種の欄（`変種.欄`）
fn variants(body: &[String]) -> Vec<(String, Vec<String>)> {
    split_commas(body)
        .into_iter()
        .flat_map(|variant| {
            let variant = without_attributes(variant);
            let Some(name) = variant.first() else {
                return Vec::new();
            };
            let prefix = format!("{name}.");
            match variant.get(1).map(String::as_str) {
                Some("(") => tuple_fields(&variant[2..closing(variant, 1)], &prefix),
                Some("{") => named_fields(&variant[2..closing(variant, 1)], &prefix),
                _ => Vec::new(),
            }
        })
        .collect()
}

/// 手書きの `Debug` を持つ型の名前（`impl … Debug for 名前`）
fn hand_written_debug(tokens: &[String]) -> Vec<String> {
    tokens
        .windows(3)
        .filter(|window| window[0] == "Debug" && window[1] == "for")
        .map(|window| window[2].clone())
        .collect()
}

/// 型の字句から、見ないもの（`UserText<…>` の中と `&'static str`）を除いたもの
fn without_wrapped(tokens: &[String]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        if token == "UserText" {
            at = if tokens.get(at + 1).is_some_and(|next| next == "<") {
                closing(tokens, at + 1) + 1
            } else {
                at + 1
            };
            continue;
        }
        if token == "&"
            && tokens.get(at + 1).is_some_and(|next| next == "'static")
            && tokens.get(at + 2).is_some_and(|next| next == "str")
        {
            at += 3;
            continue;
        }
        kept.push(token.clone());
        at += 1;
    }
    kept
}

/// 読んだ crate（定義と、名前から定義への索引）
struct Crate {
    sources: Vec<Source>,
    definitions: Vec<Definition>,
    by_name: BTreeMap<String, Vec<usize>>,
    /// モジュールのパス
    modules: BTreeSet<String>,
    /// ファイルごとの、コードに書いたパス（`use` も）
    paths: Vec<Vec<CodePath>>,
    /// 手書きの `Debug` を持つ定義
    hand_written: BTreeSet<usize>,
}

impl Crate {
    fn new(sources: Vec<Source>) -> Self {
        let tokens: Vec<Vec<String>> = sources.iter().map(|source| tokens(&source.code)).collect();
        let definitions: Vec<Definition> = sources
            .iter()
            .enumerate()
            .flat_map(|(index, source)| definitions(index, &source.module, &tokens[index]))
            .collect();
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, definition) in definitions.iter().enumerate() {
            by_name
                .entry(definition.name.clone())
                .or_default()
                .push(index);
        }
        let modules = sources.iter().map(|source| source.module.clone()).collect();
        let paths = sources.iter().map(|source| paths(&source.code)).collect();
        let mut read = Self {
            sources,
            definitions,
            by_name,
            modules,
            paths,
            hand_written: BTreeSet::new(),
        };
        read.hand_written = tokens
            .iter()
            .enumerate()
            .flat_map(|(source, tokens)| {
                hand_written_debug(tokens)
                    .into_iter()
                    .flat_map(|name| read.resolve(source, &[], &name))
                    .collect::<Vec<_>>()
            })
            .collect();
        read
    }

    /// `from` のモジュールで書いたパス（名前の前まで）を、crate の根からのモジュールのパスにする。
    /// モジュールでないもの（ほかの crate の `std` など・型の名前）なら `None`
    fn absolute(&self, from: &str, segments: &[String]) -> Option<String> {
        let mut module: Vec<String> = from
            .split("::")
            .filter(|part| !part.is_empty())
            .map(ToString::to_string)
            .collect();
        let mut rest = segments;
        match rest.first().map(String::as_str) {
            Some("crate") => {
                module.clear();
                rest = &rest[1..];
            }
            Some("self") => rest = &rest[1..],
            Some("super") => {
                while rest.first().is_some_and(|part| part == "super") {
                    module.pop();
                    rest = &rest[1..];
                }
            }
            Some(first) => {
                let child = if from.is_empty() {
                    first.to_string()
                } else {
                    format!("{from}::{first}")
                };
                if !self.modules.contains(&child) {
                    return None;
                }
            }
            None => {}
        }
        module.extend(rest.iter().cloned());
        Some(module.join("::"))
    }

    /// `module` のモジュール（とその下のモジュール）で定義した、名前の定義
    fn defined_under(&self, candidates: &[usize], module: &str) -> Vec<usize> {
        candidates
            .iter()
            .copied()
            .filter(|&index| {
                let own = &self.sources[self.definitions[index].source].module;
                own == module || module.is_empty() || own.starts_with(&format!("{module}::"))
            })
            .collect()
    }

    /// `source` のファイルで、`prefix::name` と書いた名前の定義
    fn resolve(&self, source: usize, prefix: &[String], name: &str) -> Vec<usize> {
        let Some(candidates) = self.by_name.get(name) else {
            return Vec::new();
        };
        let module = &self.sources[source].module;
        if !prefix.is_empty() {
            return self
                .absolute(module, prefix)
                .map_or_default(|target| self.defined_under(candidates, &target));
        }
        let same: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| self.definitions[index].source == source)
            .collect();
        if !same.is_empty() {
            return same;
        }
        // `use` などで書いたパス。ほかの crate のもの（`use std::cell::Cell`）なら、同じ名前の定義はたどらない
        let mut found = Vec::new();
        let mut external = false;
        for path in &self.paths[source] {
            let names = path
                .alias
                .as_deref()
                .or(path.segments.last().map(String::as_str));
            if names != Some(name) {
                continue;
            }
            let segments = &path.segments[..path.segments.len() - 1];
            match self.absolute(module, segments) {
                Some(target) => found.extend(self.defined_under(candidates, &target)),
                None => {
                    external |= segments
                        .first()
                        .is_some_and(|first| first.starts_with(|c: char| c.is_lowercase()));
                }
            }
        }
        if found.is_empty() && !external {
            return candidates.clone();
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// 根からたどって、裸の欄と手書きの `Debug` の型を集める
    fn findings(&self, more_roots: &[&str]) -> Findings {
        let mut findings = Findings::default();
        let mut queue: VecDeque<usize> = self
            .definitions
            .iter()
            .enumerate()
            .filter(|(_, definition)| {
                (definition.is_enum && is_root_name(&definition.name))
                    || more_roots.contains(&definition.qualified.as_str())
            })
            .map(|(index, _)| index)
            .collect();
        findings.roots = queue
            .iter()
            .map(|&index| self.definitions[index].qualified.clone())
            .collect();
        let mut seen: BTreeSet<usize> = queue.iter().copied().collect();
        while let Some(index) = queue.pop_front() {
            let definition = &self.definitions[index];
            if self.hand_written.contains(&index) {
                findings.hand_written.insert(definition.qualified.clone());
                continue;
            }
            for (field, ty) in &definition.fields {
                let ty = without_wrapped(ty);
                if ty.iter().any(|token| BARE.contains(&token.as_str())) {
                    findings
                        .bare
                        .insert((definition.qualified.clone(), field.clone()));
                }
                for (at, token) in ty.iter().enumerate() {
                    if !is_name(token) || definition.generics.contains(token) {
                        continue;
                    }
                    // 名前の前に書いたパス（`a::b::名前` の `a` `b`）
                    let mut start = at;
                    while start >= 2 && ty[start - 1] == "::" && is_name(&ty[start - 2]) {
                        start -= 2;
                    }
                    let prefix: Vec<String> = ty[start..at]
                        .iter()
                        .filter(|part| *part != "::")
                        .cloned()
                        .collect();
                    for found in self.resolve(definition.source, &prefix, token) {
                        if seen.insert(found) {
                            queue.push_back(found);
                        }
                    }
                }
            }
        }
        findings
    }
}

/// 根の名前の決まり
fn is_root_name(name: &str) -> bool {
    ["Event", "Effect", "Command", "Request", "Action"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// 裸の文字列とパスを持つ欄は、包むか、理由つきの表に載せる
#[test]
fn event_and_effect_fields_wrap_user_text() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let more_roots: Vec<&str> = MORE_ROOTS.iter().map(|(name, _)| *name).collect();
    let findings = Crate::new(product_sources(&src)).findings(&more_roots);

    let named = findings
        .roots
        .iter()
        .filter(|root| !more_roots.contains(&root.as_str()))
        .count();
    assert!(named >= 21, "根を拾えていない（{named} 個）");
    for root in &more_roots {
        assert!(findings.roots.contains(*root), "{root} の定義がない");
    }

    let allowed: BTreeSet<(String, String)> = FIXED_NAMES
        .iter()
        .map(|(ty, field, _)| (ty.to_string(), field.to_string()))
        .chain(
            PENDING
                .iter()
                .map(|(ty, field)| (ty.to_string(), field.to_string())),
        )
        .collect();
    let unwrapped: Vec<String> = findings
        .bare
        .difference(&allowed)
        .map(|(ty, field)| format!("{ty} の {field}"))
        .collect();
    assert!(
        unwrapped.is_empty(),
        "利用者の文字は UserText、パスは UserPath に包む（決まった名前なら FIXED_NAMES に理由と載せる）:\n{}",
        unwrapped.join("\n")
    );
    let stale: Vec<String> = allowed
        .difference(&findings.bare)
        .map(|(ty, field)| format!("{ty} の {field}"))
        .collect();
    assert!(
        stale.is_empty(),
        "表の行が当たらない（包んだ・消した欄の行を消す）:\n{}",
        stale.join("\n")
    );

    let listed: BTreeSet<String> = HAND_WRITTEN_DEBUG
        .iter()
        .map(|(ty, _)| ty.to_string())
        .collect();
    assert_eq!(
        findings.hand_written, listed,
        "手書きの Debug を持つ型は、どう伏せるかを HAND_WRITTEN_DEBUG に書く（たどれなくなった型の行は消す）"
    );
}

/// 読み方: 根の決まりと表の根、借りた形・入れ子の型・型の別名・パスで書いた型をたどり、包んだ欄と
/// `&'static str` と手書きの `Debug` の型の中は見ない
#[test]
fn reads_bare_fields_of_a_small_crate() {
    let source = |module: &str, code: &str| Source {
        module: module.to_string(),
        code: without_test_items(&code_only(code)),
    };
    let sources = vec![
        source(
            "a",
            r#"
use crate::b::{Inner, Shown};
/// doc の String は見ない
#[derive(Debug)]
pub enum XEffect<'a> {
    Text(String),
    Borrowed { #[doc = "x"] pub text: &'a str, kept: UserText<&'a str> },
    Path(std::path::PathBuf),
    Fixed(&'static str, char, usize),
    Nested(Vec<Inner>),
    Aliased(Alias),
    Qualified(crate::c::Notice),
    Hidden(Shown),
    Unit,
    Discriminant = 3,
}
type Alias = Option<Box<str>>;
pub struct NotARoot { text: String }
#[cfg(test)]
pub enum TestEvent { A(String) }
pub enum Choice { Run(UserText), Raw(Cow<'static, str>) }
"#,
        ),
        source(
            "b",
            "pub struct Inner(pub u8, pub(crate) OsString);\n\
             pub struct Shown { regex: Regex }\n\
             impl std::fmt::Debug for Shown { fn fmt(&self) {} }\n\
             pub struct Notice { text: String }\n",
        ),
        source("c", "pub enum Notice { Pattern(PathBuf) }\n"),
    ];
    let findings = Crate::new(sources).findings(&["a::Choice"]);
    let pairs = |items: &[(&str, &str)]| -> BTreeSet<(String, String)> {
        items
            .iter()
            .map(|(ty, field)| (ty.to_string(), field.to_string()))
            .collect()
    };
    assert_eq!(
        findings,
        Findings {
            roots: ["a::XEffect", "a::Choice"].map(ToString::to_string).into(),
            bare: pairs(&[
                ("a::XEffect", "Text.0"),
                ("a::XEffect", "Borrowed.text"),
                ("a::XEffect", "Path.0"),
                ("b::Inner", "1"),
                ("a::Alias", "="),
                ("c::Notice", "Pattern.0"),
                ("a::Choice", "Raw.0"),
            ]),
            hand_written: ["b::Shown".to_string()].into(),
        }
    );
}
