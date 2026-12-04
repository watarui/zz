//! シンタックスハイライトの対象言語と、その判定

/// シンタックスハイライトの対象言語。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SyntaxLanguage {
    #[default]
    PlainText,
    Csv,
    Tsv,
    Json,
    Yaml,
    Toml,
    Sql,
    Markdown,
    Shell,
    Html,
    Css,
    JavaScript,
    TypeScript,
    Tsx,
    Go,
    Xml,
    /// 「キーワード 値」形式の設定ファイル（`~/.ssh/config` `httpd.conf` `nginx.conf` `*.ini` など）
    Conf,
    /// 環境変数の定義（`.env` `.env.local` など）
    Env,
}

/// シェルの設定ファイル（拡張子がない）
const SHELL_FILE_NAMES: &[&str] = &[
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".bash_aliases",
    ".profile",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".envrc",
];

impl SyntaxLanguage {
    /// すべての言語（メニューに並べる順）
    pub const ALL: [Self; 18] = [
        Self::PlainText,
        Self::Csv,
        Self::Tsv,
        Self::Json,
        Self::Yaml,
        Self::Toml,
        Self::Sql,
        Self::Markdown,
        Self::Shell,
        Self::Html,
        Self::Css,
        Self::JavaScript,
        Self::TypeScript,
        Self::Tsx,
        Self::Go,
        Self::Xml,
        Self::Conf,
        Self::Env,
    ];

    /// ステータスバーやメニューに出す名前
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::PlainText => "なし",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Sql => "SQL",
            Self::Markdown => "Markdown",
            Self::Shell => "Shell",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Tsx => "TSX",
            Self::Go => "Go",
            Self::Xml => "XML",
            Self::Conf => "Config",
            Self::Env => "Env",
        }
    }

    /// gpui-component のエディタコンポーネントに渡す言語名。
    ///
    /// gpui-component の Tree-sitter にない言語（`csv` `tsv` `xml` `conf` `env`）は、エディタコンポーネントでは
    /// プレーンテキストとして扱われる。このうち CSV / TSV / Config / Env は zz-core の
    /// トークナイザ（[`super::delimited`] [`super::conf`] [`super::dotenv`]）で色を付ける。
    #[must_use]
    pub fn editor_language(self) -> &'static str {
        match self {
            Self::PlainText => "text",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Sql => "sql",
            Self::Markdown => "markdown",
            Self::Shell => "bash",
            Self::Html => "html",
            Self::Css => "css",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::Go => "go",
            Self::Xml => "xml",
            Self::Conf => "conf",
            Self::Env => "env",
        }
    }

    /// 拡張子（大文字小文字は問わない、先頭の `.` は不要）から言語を推定する。
    #[must_use]
    pub fn detect_extension(extension: &str) -> Self {
        match extension.to_lowercase().as_str() {
            "csv" => Self::Csv,
            "tsv" | "tab" => Self::Tsv,
            // JSONC（コメント付き）と JSON Lines も JSON の文法で読める。
            "json" | "jsonc" | "json5" | "geojson" | "jsonl" | "ndjson" => Self::Json,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "sql" => Self::Sql,
            "md" | "markdown" | "mdown" | "mkd" => Self::Markdown,
            "sh" | "bash" | "zsh" | "ksh" | "command" => Self::Shell,
            "html" | "htm" | "xhtml" => Self::Html,
            "css" => Self::Css,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "go" => Self::Go,
            "xml" | "plist" | "svg" | "xsd" | "xsl" | "xslt" | "rss" | "atom" | "xib"
            | "storyboard" | "entitlements" | "mobileconfig" | "csproj" | "fsproj" | "vbproj"
            | "props" | "targets" | "resx" | "xaml" | "wsdl" | "gpx" | "kml" => Self::Xml,
            "conf" | "cfg" | "cnf" | "ini" => Self::Conf,
            "env" => Self::Env,
            _ => Self::PlainText,
        }
    }

    /// ファイルのパス（`/` 区切り）から言語を推定する。
    /// `config` のように名前だけでは決まらないものは、置き場所も見る。
    #[must_use]
    pub fn detect_path(path: &str) -> Self {
        let components: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let Some((&name, rest)) = components.split_last() else {
            return Self::PlainText;
        };
        let parent = rest.last().copied().unwrap_or("");
        let grandparent = rest.iter().rev().nth(1).copied();
        if name == "ssh_config"
            || name == "sshd_config"
            || (parent == ".ssh" && name == "config")
            || (parent == "config.d" && grandparent == Some(".ssh"))
            || parent == "ssh_config.d"
            || parent == "sshd_config.d"
        {
            return Self::Conf;
        }
        Self::detect_file_name(name)
    }

    /// 中身の先頭（`#!` のシバンや `<?xml`）から言語を推定する。分からなければ `None`。
    #[must_use]
    pub fn detect_content(text: &str) -> Option<Self> {
        if text.starts_with("<?xml") || text.starts_with("\u{FEFF}<?xml") {
            return Some(Self::Xml);
        }
        let shebang = text.strip_prefix("#!")?;
        let line = shebang.split('\n').next().unwrap_or("");
        // `#!/bin/bash` や `#!/usr/bin/env -S bash -e` の、パスの最後の部分かそのあとの語
        let names: Vec<&str> = line
            .split([' ', '\t'])
            .filter_map(|word| word.split('/').rfind(|part| !part.is_empty()))
            .collect();
        let shells = ["sh", "bash", "zsh", "ksh", "dash", "ash"];
        if names.iter().any(|name| shells.contains(name)) {
            return Some(Self::Shell);
        }
        if names
            .iter()
            .any(|name| matches!(*name, "node" | "deno" | "bun"))
        {
            return Some(Self::JavaScript);
        }
        None
    }

    /// ファイル名から言語を推定する。
    #[must_use]
    pub fn detect_file_name(file_name: &str) -> Self {
        if SHELL_FILE_NAMES.contains(&file_name) {
            return Self::Shell;
        }
        // `.env` `.env.local` `.env.production`（`.envrc` はシェル）
        if file_name == ".env" || file_name.starts_with(".env.") {
            return Self::Env;
        }
        let Some(dot) = file_name.rfind('.').filter(|&dot| dot > 0) else {
            return Self::PlainText;
        };
        let language = Self::detect_extension(&file_name[dot + 1..]);
        // `env.prd` `env.stg-sb` のような環境ごとの定義。`env.ts` `env.go` などは拡張子の言語を優先する
        if language == Self::PlainText && file_name.starts_with("env.") {
            return Self::Env;
        }
        language
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_csv_and_others() {
        assert_eq!(
            SyntaxLanguage::detect_file_name("data.CSV"),
            SyntaxLanguage::Csv
        );
        assert_eq!(
            SyntaxLanguage::detect_file_name("a.tsv"),
            SyntaxLanguage::Tsv
        );
        assert_eq!(
            SyntaxLanguage::detect_file_name("config.yml"),
            SyntaxLanguage::Yaml
        );
        assert_eq!(
            SyntaxLanguage::detect_file_name("README.md"),
            SyntaxLanguage::Markdown
        );
        assert_eq!(
            SyntaxLanguage::detect_file_name(".gitignore"),
            SyntaxLanguage::PlainText
        );
        assert_eq!(
            SyntaxLanguage::detect_file_name("Makefile"),
            SyntaxLanguage::PlainText
        );
    }

    #[test]
    fn detects_from_path() {
        let cases = [
            ("/Users/me/.ssh/config", SyntaxLanguage::Conf),
            ("/Users/me/.ssh/config.d/work", SyntaxLanguage::Conf),
            ("/etc/ssh/sshd_config", SyntaxLanguage::Conf),
            ("/etc/ssh/ssh_config.d/100-macos.conf", SyntaxLanguage::Conf),
            ("/etc/apache2/httpd.conf", SyntaxLanguage::Conf),
            ("/etc/my.cnf", SyntaxLanguage::Conf),
            ("/p/setup.cfg", SyntaxLanguage::Conf),
            ("/p/php.ini", SyntaxLanguage::Conf),
            ("/Users/me/project/config", SyntaxLanguage::PlainText),
            ("/home/me/.config/zz/config.toml", SyntaxLanguage::Toml),
        ];
        for (path, expected) in cases {
            assert_eq!(SyntaxLanguage::detect_path(path), expected, "{path}");
        }
    }

    #[test]
    fn detects_env_from_file_name() {
        let cases = [
            (".env", SyntaxLanguage::Env),
            (".env.local", SyntaxLanguage::Env),
            (".env.example", SyntaxLanguage::Env),
            ("prod.env", SyntaxLanguage::Env),
            (".envrc", SyntaxLanguage::Shell),
            ("env.prd", SyntaxLanguage::Env),
            ("env.stg-sb", SyntaxLanguage::Env),
            ("env.ts", SyntaxLanguage::TypeScript),
            ("env.d.ts", SyntaxLanguage::TypeScript),
            ("env.go", SyntaxLanguage::Go),
        ];
        for (name, expected) in cases {
            assert_eq!(SyntaxLanguage::detect_file_name(name), expected, "{name}");
        }
        assert_eq!(
            SyntaxLanguage::detect_path("/p/app/.env.production"),
            SyntaxLanguage::Env
        );
    }

    #[test]
    fn detects_tree_sitter_languages() {
        let cases = [
            ("build.sh", SyntaxLanguage::Shell),
            (".zshrc", SyntaxLanguage::Shell),
            ("index.htm", SyntaxLanguage::Html),
            ("site.css", SyntaxLanguage::Css),
            ("app.mjs", SyntaxLanguage::JavaScript),
            ("App.jsx", SyntaxLanguage::JavaScript),
            ("main.ts", SyntaxLanguage::TypeScript),
            ("App.tsx", SyntaxLanguage::Tsx),
            ("main.go", SyntaxLanguage::Go),
            ("log.jsonl", SyntaxLanguage::Json),
            ("settings.jsonc", SyntaxLanguage::Json),
            ("Info.plist", SyntaxLanguage::Xml),
            ("icon.svg", SyntaxLanguage::Xml),
        ];
        for (name, expected) in cases {
            assert_eq!(SyntaxLanguage::detect_file_name(name), expected, "{name}");
        }
        assert_eq!(
            SyntaxLanguage::detect_path("/Users/me/.bash_profile"),
            SyntaxLanguage::Shell
        );
    }

    #[test]
    fn detects_from_content() {
        let cases = [
            ("<?xml version=\"1.0\"?>\n<a/>", Some(SyntaxLanguage::Xml)),
            ("\u{FEFF}<?xml version=\"1.0\"?>", Some(SyntaxLanguage::Xml)),
            ("#!/bin/bash\necho", Some(SyntaxLanguage::Shell)),
            ("#!/usr/bin/env zsh", Some(SyntaxLanguage::Shell)),
            ("#!/usr/bin/env -S bash -e", Some(SyntaxLanguage::Shell)),
            ("#!/usr/bin/env node", Some(SyntaxLanguage::JavaScript)),
            ("#!/usr/bin/env python3", None),
            ("echo", None),
        ];
        for (text, expected) in cases {
            assert_eq!(SyntaxLanguage::detect_content(text), expected, "{text}");
        }
    }

    // ここから下は zz で足したテスト

    #[test]
    fn editor_language_names() {
        assert_eq!(SyntaxLanguage::Shell.editor_language(), "bash");
        assert_eq!(SyntaxLanguage::PlainText.editor_language(), "text");
        assert_eq!(SyntaxLanguage::Csv.editor_language(), "csv");
        assert_eq!(SyntaxLanguage::Tsv.editor_language(), "tsv");
        // 名前はすべて違う
        let mut names: Vec<&str> = SyntaxLanguage::ALL
            .iter()
            .map(|language| language.editor_language())
            .collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SyntaxLanguage::ALL.len());
    }

    #[test]
    fn display_names() {
        assert_eq!(SyntaxLanguage::PlainText.display_name(), "なし");
        assert_eq!(SyntaxLanguage::Conf.display_name(), "Config");
    }

    proptest::proptest! {
        /// 拡張子の大文字小文字は問わない
        #[test]
        fn extension_is_case_insensitive(extension in "[a-zA-Z0-9]{0,12}") {
            proptest::prop_assert_eq!(
                SyntaxLanguage::detect_extension(&extension),
                SyntaxLanguage::detect_extension(&extension.to_uppercase())
            );
        }

        /// 置き場所が特別でなければ、パスの判定はファイル名の判定と同じ
        #[test]
        fn path_detection_matches_file_name_detection(
            directory in "(/[a-z]{1,8}){0,3}",
            name in "[.a-zA-Z0-9_-]{1,16}",
        ) {
            let path = format!("{directory}/{name}");
            let special = ["ssh_config", "sshd_config", "config"].contains(&name.as_str())
                || directory.ends_with("/config.d");
            proptest::prop_assume!(!special && name.chars().any(|ch| ch != '.'));
            proptest::prop_assert_eq!(
                SyntaxLanguage::detect_path(&path),
                SyntaxLanguage::detect_file_name(&name)
            );
        }
    }
}
