//! 言語の定義ファイル（TOML）を読む。
//!
//! 1 つのファイルが 1 つの言語。どのファイルに使うか（判定）と、どう色を付けるか（エンジン）を書く。
//!
//! ```toml
//! name = "Env"                     # メニューに出す名前（必須。同じ名前の定義は、後から読んだものが勝つ）
//!
//! # --- 判定（どれも省略できる。強い順に paths > file_names > extensions > file_patterns > first_line） ---
//! paths = [".ssh/config"]          # パスの末尾（`/` 区切り。`*` `?` が使える）
//! file_names = [".env"]            # ファイル名そのもの
//! extensions = ["env"]             # 拡張子（大文字小文字は問わない）
//! file_patterns = [".env.*"]       # ファイル名のパターン（`*` `?`）
//! first_line = '^#!.*\bbash\b'     # 1 行目に合う正規表現
//!
//! line_comment = "#"               # 行のコメントの記号（Vim の `gc` が付け外す。省略できる）
//! sensitive = true                 # 機微なファイル（セッション・最近開いたファイル・ログに残さない）
//!
//! # --- エンジン（どれか 1 つ。どれもなければ色を付けない） ---
//! grammar = "bash"                 # 組み込みの文法（Tree-sitter）の名前
//! table = ","                      # 区切り文字（"," か "\t"）。列ごとに色を分け、表でも見せられる
//! [[rules]]                        # 正規表現のルール（上から順。書き方は syntax::rules）
//! match = '#.*'
//! scope = "comment"
//! ```
//!
//! 固定長のレコード（1 行の長さと、何桁目から何桁が何の項目かが決まっているテキスト。[`crate::records`]）も
//! エンジンの 1 つとして `[records]` に書く（読み方は `definition/records.rs`）:
//!
//! ```toml
//! name = "Sample Records"
//! file_patterns = ["SAMPLE*.TXT"]
//!
//! [records]
//! width = 40                       # 1 行の長さ（必須。unit で数える）
//! unit = "byte"                    # "byte" = 文字コードで符号化したバイト（既定） / "char" = 文字
//! encoding = "Shift_JIS"           # 文字コード（"UTF-8" "Shift_JIS" "EUC-JP" など。unit = "byte" なら必須）
//! line_ending = "CRLF"             # 期待する改行（"LF" "CRLF" "CR"。省略できる）
//!
//! [[records.kind]]                 # 行の種類（上から順に、when が全部合う最初のもの。when がなければどの行にも合う）
//! name = "Header"
//! when = [{ at = 1, len = 2, is = ["01"] }]  # at 桁目（1 から数える）から len 桁が、is のどれかに等しい
//! fields = [                       # 項目（重ならないこと。書いていない桁は名前のない所）
//!   { name = "Kind", at = 1, len = 2, values = { "01" = "Header" } },  # 値 → 意味
//!   { name = "Date", at = 3, len = 4, format = "MMDD" },               # MMDD・YDDD・YYMMDD・decimal2
//!   { name = "Total", at = 7, len = 12, align = "right", pad = "0", format = "decimal2" },
//!   { name = "Title", at = 19, len = 22 },  # align = "left"（後ろを埋める。既定）・pad = " "（既定）
//! ]
//! ```
//!
//! 項目に `sensitive = true` と書くと、その項目を伏せて描く。伏せる項目があるなら、定義のいちばん上にも
//! `sensitive = true` を書く（なければ定義の誤り）。
//!
//! Parse, Don't Validate: 文字列のまま持ち回らず、ここで一度だけ読んで検証済みの [`LanguageDefinition`] にする
//! （正規表現はコンパイル済み、色の名前は番号）。おかしな定義は、どこがおかしいかを [`LanguageDefinitionError`] で返す。

use std::collections::BTreeMap;

use regex::Regex;
use toml::{Table, Value};

use super::rules::{BlockRule, MatchRule, Rule, RuleSet, ScopeId};
use crate::encoding::TextEncoding;
use crate::i18n::Message;
use crate::records::RecordLayout;
use crate::sheet::Delimiter;

mod records;

/// 定義ファイルに書けるキー（これ以外は書き間違いとして知らせる）
const KEYS: [&str; 12] = [
    "name",
    "paths",
    "file_names",
    "extensions",
    "file_patterns",
    "first_line",
    "line_comment",
    "grammar",
    "table",
    "rules",
    "records",
    "sensitive",
];

/// エンジンのキー（どれか 1 つだけ書ける）
const ENGINES: [&str; 4] = ["grammar", "table", "rules", "records"];

/// 定義ファイルを読めなかった理由
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguageDefinitionError {
    /// TOML として読めない
    Toml(String),
    /// `name` がない・空
    MissingName,
    /// 知らないキー（書き間違い）
    UnknownKey(String),
    /// 値の型や中身がおかしい（キーの場所）
    Invalid(String),
    /// 正規表現として読めない（キーの場所と理由）
    Regex { key: String, reason: String },
    /// エンジン（`grammar` `table` `rules` `records`）を 2 つ以上書いている
    SeveralEngines,
    /// なくてはならないキーがない（キーの場所）
    MissingKey(String),
    /// 桁が `records.width` の外に出る（キーの場所と `width`）
    OutsideWidth { key: String, width: usize },
    /// 同じ行の種類の中で、項目が重なる（あとに書いた項目の場所と、先に書いた項目の場所）
    Overlap { key: String, other: String },
    /// 値の長さが、その桁の数（`len`）と違う（キーの場所と `len`）
    WrongLength { key: String, len: usize },
    /// 値に、その文字コードで書けない字がある（キーの場所・字・文字コード）
    Unencodable {
        key: String,
        character: char,
        encoding: TextEncoding,
    },
    /// 伏せる項目（項目の `sensitive = true`）があるのに、定義のいちばん上が `sensitive = true` でない
    /// （最初に書いた、伏せる項目の `sensitive` の場所）
    MaskedFieldNeedsSensitive { key: String },
}

impl LanguageDefinitionError {
    /// 誤りの種類（ログの値。キーの名前や TOML の誤りの文のような、定義ファイルの中身は含まない）
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Toml(_) => "toml",
            Self::MissingName => "missing_name",
            Self::UnknownKey(_) => "unknown_key",
            Self::Invalid(_) => "invalid",
            Self::Regex { .. } => "regex",
            Self::SeveralEngines => "several_engines",
            Self::MissingKey(_) => "missing_key",
            Self::OutsideWidth { .. } => "outside_width",
            Self::Overlap { .. } => "overlap",
            Self::WrongLength { .. } => "wrong_length",
            Self::Unencodable { .. } => "unencodable",
            Self::MaskedFieldNeedsSensitive { .. } => "masked_field_needs_sensitive",
        }
    }

    /// 利用者に見せる文
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::Toml(reason) => crate::message!("Not valid TOML: {}", reason),
            Self::MissingName => Message::new("\"name\" is missing"),
            Self::UnknownKey(key) => crate::message!("Unknown key \"{}\"", key),
            Self::Invalid(key) => crate::message!("\"{}\" has an invalid value", key),
            Self::Regex { key, reason } => {
                crate::message!("\"{}\" is not a valid regular expression: {}", key, reason)
            }
            Self::SeveralEngines => Message::new(
                "Only one of \"grammar\", \"table\", \"rules\" and \"records\" can be used",
            ),
            Self::MissingKey(key) => crate::message!("\"{}\" is missing", key),
            Self::OutsideWidth { key, width } => {
                crate::message!("\"{}\" goes past the width ({})", key, width)
            }
            Self::Overlap { key, other } => crate::message!("\"{}\" overlaps \"{}\"", key, other),
            Self::WrongLength { key, len } => {
                crate::message!("\"{}\" must be {} long, the same as \"len\"", key, len)
            }
            Self::Unencodable {
                key,
                character,
                encoding,
            } => crate::message!(
                "\"{}\" has \"{}\", which cannot be written in {}",
                key,
                character,
                encoding.display_name()
            ),
            Self::MaskedFieldNeedsSensitive { key } => crate::message!(
                "\"{}\" is sensitive, so the definition needs sensitive = true at the top",
                key
            ),
        }
    }
}

impl std::fmt::Display for LanguageDefinitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for LanguageDefinitionError {}

/// 色の付け方
#[derive(Debug, Clone)]
pub enum Engine {
    /// 色を付けない
    Plain,
    /// 組み込みの文法（エディタコンポーネントの Tree-sitter）の名前
    Grammar(String),
    /// 区切り文字で列に分ける（CSV / TSV）
    Table(Delimiter),
    /// 正規表現のルール
    Rules(RuleSet),
    /// 固定長のレコード
    Records(RecordLayout),
}

/// どのファイルに使うか
#[derive(Debug, Clone, Default)]
pub(super) struct Detection {
    /// パスの末尾のパターン（`/` で分けたもの）
    pub(super) paths: Vec<Vec<String>>,
    pub(super) file_names: Vec<String>,
    /// 小文字にした拡張子
    pub(super) extensions: Vec<String>,
    pub(super) file_patterns: Vec<String>,
    pub(super) first_line: Option<Regex>,
}

/// 機微か（言語の定義の `sensitive = true`）。機微な言語のタブは、中身もパスも手元に残さない
/// （何を残さないかは `app::document::Document` が答える）。
///
/// 大文字小文字の区別（`pattern::Case::Sensitive`）とは別の言葉で、言語の定義の印の意味だけに使う
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sensitivity {
    #[default]
    Ordinary,
    Sensitive,
}

/// 1 つの言語（検証済み）
#[derive(Debug, Clone)]
pub struct LanguageDefinition {
    name: String,
    pub(super) detection: Detection,
    engine: Engine,
    /// 行のコメントの記号（`//` `#` `--`）。囲むコメントしかない言語・コメントのない言語は `None`
    line_comment: Option<String>,
    /// 機微か（`sensitive`。書いていなければ機微でない）
    sensitivity: Sensitivity,
}

impl LanguageDefinition {
    /// 色を付けない言語（どのファイルにも自動では当たらない）
    #[must_use]
    pub fn plain(name: &str) -> Self {
        Self {
            name: name.to_string(),
            detection: Detection::default(),
            engine: Engine::Plain,
            line_comment: None,
            sensitivity: Sensitivity::Ordinary,
        }
    }

    /// 定義ファイルを読む
    ///
    /// # Errors
    ///
    /// TOML として読めない・`name` がない・知らないキーがある・値や正規表現がおかしいとき
    pub fn parse(text: &str) -> Result<Self, LanguageDefinitionError> {
        let table: Table = text.parse().map_err(|error: toml::de::Error| {
            LanguageDefinitionError::Toml(error.message().to_string())
        })?;
        if let Some(key) = table.keys().find(|key| !KEYS.contains(&key.as_str())) {
            return Err(LanguageDefinitionError::UnknownKey(key.clone()));
        }
        let name = match table.get("name").map(Value::as_str) {
            Some(Some(name)) if !name.trim().is_empty() => name.trim().to_string(),
            _ => return Err(LanguageDefinitionError::MissingName),
        };
        let detection = Detection {
            paths: strings(&table, "paths")?
                .iter()
                .map(|path| {
                    path.split('/')
                        .filter(|part| !part.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .collect(),
            file_names: strings(&table, "file_names")?,
            extensions: strings(&table, "extensions")?
                .iter()
                .map(|extension| extension.trim_start_matches('.').to_lowercase())
                .collect(),
            file_patterns: strings(&table, "file_patterns")?,
            first_line: match table.get("first_line") {
                None => None,
                Some(value) => Some(regex(value, "first_line")?),
            },
        };
        let line_comment = match table.get("line_comment") {
            None => None,
            Some(value) => match value.as_str().map(str::trim) {
                Some(mark) if !mark.is_empty() && !mark.contains(char::is_whitespace) => {
                    Some(mark.to_string())
                }
                _ => return Err(invalid("line_comment")),
            },
        };
        let sensitivity = match table.get("sensitive").map(Value::as_bool) {
            None | Some(Some(false)) => Sensitivity::Ordinary,
            Some(Some(true)) => Sensitivity::Sensitive,
            Some(None) => return Err(invalid("sensitive")),
        };
        Ok(Self {
            name,
            detection,
            engine: engine(&table, sensitivity)?,
            line_comment,
            sensitivity,
        })
    }

    /// メニューに出す名前
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn engine(&self) -> &Engine {
        &self.engine
    }

    /// 行のコメントの記号（`//` `#` `--`）。書いていなければ `None`
    #[must_use]
    pub fn line_comment(&self) -> Option<&str> {
        self.line_comment.as_deref()
    }

    /// 機微か（`sensitive = true`）
    #[must_use]
    pub const fn sensitivity(&self) -> Sensitivity {
        self.sensitivity
    }

    /// 正規表現のルール（ルールで色を付ける言語だけ）
    #[must_use]
    pub const fn rules(&self) -> Option<&RuleSet> {
        match &self.engine {
            Engine::Rules(rules) => Some(rules),
            _ => None,
        }
    }

    /// 区切り文字（CSV / TSV のような、表で見せられる言語だけ）
    #[must_use]
    pub const fn delimiter(&self) -> Option<Delimiter> {
        match &self.engine {
            Engine::Table(delimiter) => Some(*delimiter),
            _ => None,
        }
    }

    /// 固定長のレコードの形（レコードの言語だけ）
    #[must_use]
    pub const fn records(&self) -> Option<&RecordLayout> {
        match &self.engine {
            Engine::Records(layout) => Some(layout),
            _ => None,
        }
    }
}

/// エンジン（`sensitivity` は、固定長のレコードの伏せる項目を確かめるのに使う）
fn engine(table: &Table, sensitivity: Sensitivity) -> Result<Engine, LanguageDefinitionError> {
    let chosen = ENGINES
        .iter()
        .filter(|key| table.contains_key(**key))
        .count();
    if chosen > 1 {
        return Err(LanguageDefinitionError::SeveralEngines);
    }
    if let Some(value) = table.get("grammar") {
        return match value.as_str() {
            Some(name) if !name.trim().is_empty() => Ok(Engine::Grammar(name.trim().to_string())),
            _ => Err(invalid("grammar")),
        };
    }
    if let Some(value) = table.get("table") {
        return match value.as_str() {
            Some(",") => Ok(Engine::Table(Delimiter::Comma)),
            Some("\t") => Ok(Engine::Table(Delimiter::Tab)),
            _ => Err(invalid("table")),
        };
    }
    if let Some(value) = table.get("records") {
        return records::layout(value, sensitivity).map(Engine::Records);
    }
    let Some(value) = table.get("rules") else {
        return Ok(Engine::Plain);
    };
    let items = value.as_array().ok_or_else(|| invalid("rules"))?;
    let mut scopes = Scopes::default();
    let rules = items
        .iter()
        .enumerate()
        .map(|(index, item)| rule(item, &format!("rules[{index}]"), &mut scopes))
        .collect::<Result<Vec<_>, _>>()?;
    // 開いたままの範囲はルールの番号（u16）で覚えるので、数に上限を置く
    if rules.len() > usize::from(u16::MAX) {
        return Err(invalid("rules"));
    }
    Ok(Engine::Rules(RuleSet {
        rules,
        scopes: scopes.names,
    }))
}

/// 色の名前に番号を振る
#[derive(Default)]
struct Scopes {
    names: Vec<String>,
    ids: BTreeMap<String, ScopeId>,
}

impl Scopes {
    fn id(&mut self, name: &str, key: &str) -> Result<ScopeId, LanguageDefinitionError> {
        if name.trim().is_empty() {
            return Err(invalid(key));
        }
        if let Some(id) = self.ids.get(name) {
            return Ok(*id);
        }
        let id = u16::try_from(self.names.len())
            .map(ScopeId::new)
            .map_err(|_| invalid(key))?;
        self.names.push(name.to_string());
        self.ids.insert(name.to_string(), id);
        Ok(id)
    }
}

fn rule(value: &Value, key: &str, scopes: &mut Scopes) -> Result<Rule, LanguageDefinitionError> {
    let table = value.as_table().ok_or_else(|| invalid(key))?;
    let field = |name: &str| format!("{key}.{name}");
    let is_block = table.contains_key("begin") || table.contains_key("end");
    let allowed: &[&str] = if is_block {
        &["begin", "end", "skip", "scope", "inside"]
    } else {
        &["match", "scope", "captures"]
    };
    if let Some(unknown) = table.keys().find(|name| !allowed.contains(&name.as_str())) {
        return Err(LanguageDefinitionError::UnknownKey(field(unknown)));
    }
    if !is_block {
        return match_rule(table, key, scopes).map(Rule::Match);
    }
    let pattern = |name: &str| {
        table
            .get(name)
            .ok_or_else(|| invalid(&field(name)))
            .and_then(|value| regex(value, &field(name)))
    };
    let inside = match table.get("inside") {
        None => Vec::new(),
        Some(value) => value
            .as_array()
            .ok_or_else(|| invalid(&field("inside")))?
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let key = format!("{key}.inside[{index}]");
                let table = item.as_table().ok_or_else(|| invalid(&key))?;
                match_rule(table, &key, scopes)
            })
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(Rule::Block(BlockRule {
        begin: pattern("begin")?,
        end: pattern("end")?,
        skip: match table.get("skip") {
            None => None,
            Some(value) => Some(regex(value, &field("skip"))?),
        },
        scope: scope(table, key, scopes)?,
        inside,
    }))
}

fn match_rule(
    table: &Table,
    key: &str,
    scopes: &mut Scopes,
) -> Result<MatchRule, LanguageDefinitionError> {
    let field = |name: &str| format!("{key}.{name}");
    if let Some(unknown) = table
        .keys()
        .find(|name| !["match", "scope", "captures"].contains(&name.as_str()))
    {
        return Err(LanguageDefinitionError::UnknownKey(field(unknown)));
    }
    let pattern = table.get("match").ok_or_else(|| invalid(&field("match")))?;
    let regex = regex(pattern, &field("match"))?;
    let mut captures = Vec::new();
    if let Some(value) = table.get("captures") {
        let groups = value
            .as_table()
            .ok_or_else(|| invalid(&field("captures")))?;
        for (group, name) in groups {
            let key = format!("{key}.captures.{group}");
            // かっこの組の番号（1 始まり。正規表現にある組だけ）
            let index = group
                .parse::<usize>()
                .ok()
                .filter(|index| (1..regex.captures_len()).contains(index))
                .ok_or_else(|| invalid(&key))?;
            let name = name.as_str().ok_or_else(|| invalid(&key))?;
            captures.push((index, scopes.id(name, &key)?));
        }
        captures.sort_by_key(|(index, _)| *index);
    }
    let scope = scope(table, key, scopes)?;
    // 色がどこにも付かないルールは書き間違い
    if scope.is_none() && captures.is_empty() {
        return Err(invalid(&field("scope")));
    }
    Ok(MatchRule {
        regex,
        scope,
        captures,
    })
}

fn scope(
    table: &Table,
    key: &str,
    scopes: &mut Scopes,
) -> Result<Option<ScopeId>, LanguageDefinitionError> {
    let key = format!("{key}.scope");
    match table.get("scope") {
        None => Ok(None),
        Some(value) => {
            let name = value.as_str().ok_or_else(|| invalid(&key))?;
            scopes.id(name, &key).map(Some)
        }
    }
}

fn invalid(key: &str) -> LanguageDefinitionError {
    LanguageDefinitionError::Invalid(key.to_string())
}

fn regex(value: &Value, key: &str) -> Result<Regex, LanguageDefinitionError> {
    let pattern = value.as_str().ok_or_else(|| invalid(key))?;
    Regex::new(pattern).map_err(|error| LanguageDefinitionError::Regex {
        key: key.to_string(),
        reason: error.to_string(),
    })
}

/// 文字列の配列（キーがなければ空）
fn strings(table: &Table, key: &str) -> Result<Vec<String>, LanguageDefinitionError> {
    let Some(value) = table.get(key) else {
        return Ok(Vec::new());
    };
    value
        .as_array()
        .ok_or_else(|| invalid(key))?
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_string)
                .ok_or_else(|| invalid(key))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_detection_and_grammar() {
        let syntax = LanguageDefinition::parse(
            r#"
name = " Shell "
file_names = [".bashrc"]
extensions = [".SH", "bash"]
first_line = '^#!.*\bsh\b'
grammar = "bash"
"#,
        )
        .unwrap();
        assert_eq!(syntax.name(), "Shell");
        assert_eq!(syntax.detection.extensions, ["sh", "bash"]);
        assert!(matches!(syntax.engine(), Engine::Grammar(name) if name == "bash"));
        assert!(syntax.rules().is_none());
        assert_eq!(syntax.delimiter(), None);
    }

    #[test]
    fn parses_table_and_plain_engines() {
        let csv = LanguageDefinition::parse("name = \"CSV\"\ntable = \",\"\n").unwrap();
        assert_eq!(csv.delimiter(), Some(Delimiter::Comma));
        let tsv = LanguageDefinition::parse("name = \"TSV\"\ntable = \"\\t\"\n").unwrap();
        assert_eq!(tsv.delimiter(), Some(Delimiter::Tab));
        let plain =
            LanguageDefinition::parse("name = \"Notes\"\nextensions = [\"note\"]\n").unwrap();
        assert!(matches!(plain.engine(), Engine::Plain));
        assert_eq!(plain.line_comment(), None);
    }

    /// 行のコメントの記号は前後の空白を除いて読む。空・途中に空白があるものは書き間違い
    #[test]
    fn parses_the_line_comment_mark() {
        let syntax = LanguageDefinition::parse("name = \"A\"\nline_comment = \" -- \"\n").unwrap();
        assert_eq!(syntax.line_comment(), Some("--"));
        for wrong in ["\"\"", "\"<!-- -->\"", "1"] {
            assert_eq!(
                LanguageDefinition::parse(&format!("name = \"A\"\nline_comment = {wrong}\n"))
                    .unwrap_err(),
                LanguageDefinitionError::Invalid("line_comment".to_string()),
                "{wrong}"
            );
        }
    }

    #[test]
    fn reports_what_is_wrong() {
        let error = |text: &str| LanguageDefinition::parse(text).unwrap_err();
        assert!(matches!(error("name = "), LanguageDefinitionError::Toml(_)));
        assert_eq!(
            error("extensions = [\"a\"]"),
            LanguageDefinitionError::MissingName
        );
        assert_eq!(error("name = \" \""), LanguageDefinitionError::MissingName);
        assert_eq!(
            error("name = \"A\"\nextention = [\"a\"]"),
            LanguageDefinitionError::UnknownKey("extention".to_string())
        );
        assert_eq!(
            error("name = \"A\"\nextensions = \"a\""),
            LanguageDefinitionError::Invalid("extensions".to_string())
        );
        assert_eq!(
            error("name = \"A\"\ntable = \";\""),
            LanguageDefinitionError::Invalid("table".to_string())
        );
        assert_eq!(
            error("name = \"A\"\ngrammar = \"json\"\ntable = \",\""),
            LanguageDefinitionError::SeveralEngines
        );
        assert!(matches!(
            error("name = \"A\"\nfirst_line = \"(\""),
            LanguageDefinitionError::Regex { key, .. } if key == "first_line"
        ));
    }

    /// 誤りの種類（ログの値）は決まった語だけで、書いたキーの名前や値を含まない
    #[test]
    fn the_kind_of_a_mistake_holds_no_written_text() {
        let error = |text: &str| LanguageDefinition::parse(text).unwrap_err();
        let kinds = [
            error("name = 'secret"),
            error("extensions = ['secret']"),
            error("name = 'A'\nsecret = 1"),
            error("name = 'A'\nextensions = 'secret'"),
            error("name = 'A'\nfirst_line = '(secret'"),
            error("name = 'A'\ngrammar = 'json'\ntable = ','"),
        ]
        .map(|error| error.kind());
        assert_eq!(
            kinds,
            [
                "toml",
                "missing_name",
                "unknown_key",
                "invalid",
                "regex",
                "several_engines"
            ]
        );
    }

    #[test]
    fn reports_rule_mistakes_with_their_location() {
        let error =
            |rules: &str| LanguageDefinition::parse(&format!("name = \"A\"\n{rules}")).unwrap_err();
        assert_eq!(
            error("[[rules]]\nmatch = 'a'\n"),
            LanguageDefinitionError::Invalid("rules[0].scope".to_string())
        );
        assert_eq!(
            error("[[rules]]\nmatch = 'a'\nscope = \"x\"\ncolour = \"y\"\n"),
            LanguageDefinitionError::UnknownKey("rules[0].colour".to_string())
        );
        assert_eq!(
            error("[[rules]]\nbegin = 'a'\nscope = \"x\"\n"),
            LanguageDefinitionError::Invalid("rules[0].end".to_string())
        );
        // 正規表現にないかっこの組
        assert_eq!(
            error("[[rules]]\nmatch = '(a)'\ncaptures = { 2 = \"x\" }\n"),
            LanguageDefinitionError::Invalid("rules[0].captures.2".to_string())
        );
        assert!(matches!(
            error("[[rules]]\nmatch = 'a'\nscope = \"x\"\n[[rules]]\nmatch = '['\nscope = \"x\"\n"),
            LanguageDefinitionError::Regex { key, .. } if key == "rules[1].match"
        ));
    }

    #[test]
    fn error_messages_are_english() {
        assert_eq!(
            LanguageDefinitionError::UnknownKey("extention".to_string()).to_string(),
            "Unknown key \"extention\""
        );
    }

    /// `sensitive` は真偽値だけを読む（無ければ機微でない）。どのエンジンとも一緒に書ける
    #[test]
    fn sensitive_is_read_from_the_top_of_a_definition() {
        let head = "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\n";
        let sensitivity = |rest: &str| {
            LanguageDefinition::parse(&format!("{head}{rest}")).map(|d| d.sensitivity())
        };
        assert_eq!(
            sensitivity("sensitive = true\n"),
            Ok(Sensitivity::Sensitive)
        );
        assert_eq!(
            sensitivity("sensitive = false\n"),
            Ok(Sensitivity::Ordinary)
        );
        assert_eq!(sensitivity(""), Ok(Sensitivity::Ordinary));
        for wrong in ["\"yes\"", "1"] {
            assert_eq!(
                sensitivity(&format!("sensitive = {wrong}\n")),
                Err(LanguageDefinitionError::Invalid("sensitive".to_string())),
                "{wrong}"
            );
        }
        for engine in [
            "grammar = \"json\"\n",
            "table = \",\"\n",
            "[[rules]]\nmatch = 'a'\nscope = \"x\"\n",
            "[records]\nwidth = 10\nunit = \"char\"\n",
        ] {
            assert_eq!(
                sensitivity(&format!("sensitive = true\n{engine}")),
                Ok(Sensitivity::Sensitive),
                "{engine}"
            );
        }
        assert_eq!(
            LanguageDefinition::plain("Notes").sensitivity(),
            Sensitivity::Ordinary
        );
    }

    /// 作り話の固定長のレコードの定義（幅 10）。伏せる項目は、2 つ目の種類の、書いた順で 2 つ目（桁の順では 1 つ目）。
    /// 頭に `head` を置く
    fn masked_records(head: &str) -> String {
        format!(
            "name = \"Sample Records\"\n{head}[records]\nwidth = 10\nencoding = \"Shift_JIS\"\n\
             [[records.kind]]\nname = \"Header\"\nwhen = [{{ at = 1, len = 2, is = [\"01\"] }}]\n\
             fields = [{{ name = \"Kind\", at = 1, len = 2 }}]\n\
             [[records.kind]]\nname = \"Detail\"\nwhen = [{{ at = 1, len = 2, is = [\"02\"] }}]\n\
             fields = [{{ name = \"Name\", at = 7, len = 4 }}, {{ name = \"Card\", at = 3, len = 4, sensitive = true }}, \
             {{ name = \"Kind\", at = 1, len = 2 }}]\n"
        )
    }

    /// 伏せる項目があるのに、いちばん上が `sensitive = true` でなければ、定義の誤り。場所は最初に書いた伏せる項目の
    /// `sensitive`（番号は書いた順）。桁の決まりの誤りが先に出る
    #[test]
    fn a_sensitive_field_needs_a_sensitive_definition() {
        let needs = LanguageDefinitionError::MaskedFieldNeedsSensitive {
            key: "records.kind[1].fields[1].sensitive".to_string(),
        };
        for head in ["", "sensitive = false\n"] {
            assert_eq!(
                LanguageDefinition::parse(&masked_records(head)).unwrap_err(),
                needs,
                "{head}"
            );
        }
        let definition = LanguageDefinition::parse(&masked_records("sensitive = true\n")).unwrap();
        assert_eq!(definition.sensitivity(), Sensitivity::Sensitive);
        assert!(definition.records().unwrap().has_masked_field());
        // 伏せる項目が 2 つあれば、最初に書いたもの
        let two = masked_records("").replace(
            "{ name = \"Kind\", at = 1, len = 2 }]\n[[records.kind]]",
            "{ name = \"Kind\", at = 1, len = 2 }, { name = \"Pin\", at = 3, len = 2, sensitive = true }]\n[[records.kind]]",
        );
        assert_eq!(
            LanguageDefinition::parse(&two).unwrap_err(),
            LanguageDefinitionError::MaskedFieldNeedsSensitive {
                key: "records.kind[0].fields[1].sensitive".to_string(),
            }
        );
        // 項目が重なる誤りは、伏せる項目の誤りより先
        let overlapping = masked_records("").replace("at = 7, len = 4", "at = 6, len = 4");
        assert!(matches!(
            LanguageDefinition::parse(&overlapping).unwrap_err(),
            LanguageDefinitionError::Overlap { .. }
        ));
        assert_eq!(needs.kind(), "masked_field_needs_sensitive");
        assert_eq!(
            needs.to_string(),
            "\"records.kind[1].fields[1].sensitive\" is sensitive, so the definition needs sensitive = true at the top"
        );
    }

    /// 読めた固定長のレコードの定義で、伏せる項目があれば、いつも機微な言語（いちばん上の `sensitive` と、どの項目の
    /// `sensitive` の組み合わせでも）
    #[test]
    fn a_definition_with_masked_fields_is_always_sensitive() {
        let mut read = 0;
        for head in ["", "sensitive = false\n", "sensitive = true\n"] {
            for (first, second) in [
                ("", ""),
                (", sensitive = true", ""),
                ("", ", sensitive = true"),
                (", sensitive = true", ", sensitive = false"),
            ] {
                let text = format!(
                    "name = \"A\"\n{head}[records]\nwidth = 4\nunit = \"char\"\n[[records.kind]]\nname = \"Any\"\n\
                     fields = [{{ name = \"X\", at = 1, len = 2{first} }}, {{ name = \"Y\", at = 3, len = 2{second} }}]\n"
                );
                let Ok(definition) = LanguageDefinition::parse(&text) else {
                    continue;
                };
                read += 1;
                if definition.records().unwrap().has_masked_field() {
                    assert_eq!(definition.sensitivity(), Sensitivity::Sensitive, "{text}");
                }
            }
        }
        // 伏せる項目がない 1 通り × いちばん上の 3 通りと、伏せる項目がある 3 通り × 機微な 1 通り
        assert_eq!(read, 3 + 3);
    }

    /// 文法の名前が空（空白だけ）なら、読めない値として断る
    #[test]
    fn a_blank_grammar_name_is_invalid() {
        let error = |text: &str| LanguageDefinition::parse(text).unwrap_err();
        assert_eq!(
            error("name = \"A\"\ngrammar = \" \""),
            LanguageDefinitionError::Invalid("grammar".to_string())
        );
        assert_eq!(
            error("name = \"A\"\ngrammar = 1"),
            LanguageDefinitionError::Invalid("grammar".to_string())
        );
    }
}
