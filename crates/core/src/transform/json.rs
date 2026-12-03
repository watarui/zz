//! キーの順番を変えずに JSON を整形する。
//!
//! 値として読み込んでから書き出すと、キーの順番・数の書き方・文字列のエスケープが変わる。
//! そこで、正しい JSON かだけを先に確かめ、整形は字句だけで組み直す。
//! 文字列の中身と数はそのまま残る（`あ` は `あ` のまま、`1.0` は `1.0` のまま）。
//!
//! Parse, Don't Validate: [`Json::parse`] が smart constructor で、通ったものだけが [`Json`] になる。
//! [`Json::render`] は検証済みの値だけを受け取るので total function（失敗しない）。

/// 整形したときの 1 段のインデント
const INDENT: &str = "  ";

/// 書き出し方。`bool` でなく sum type で表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JsonStyle {
    /// 1 要素 1 行・インデント 2 文字・`": "`
    Pretty,
    /// 空白を除いて 1 行
    Minify,
}

/// 正しいと確かめた JSON のテキスト（前後の空白は除いてある）。
///
/// フィールドを公開しないので、[`Json::parse`] を通らずに作ることはできない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Json(String);

/// JSON として読めなかった理由（場所を含む）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError(String);

impl JsonError {
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JsonError {}

impl Json {
    /// smart constructor。トップレベルは配列・オブジェクト以外の値でもよい。
    ///
    /// # Errors
    ///
    /// 正しい JSON でなければ、場所を含む説明を返す。
    pub fn parse(text: &str) -> Result<Self, JsonError> {
        let trimmed = text.trim();
        serde_json::from_str::<serde_json::Value>(trimmed)
            .map(|_| Self(trimmed.to_string()))
            .map_err(|error| JsonError(error.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 書き出す。空の `{}` `[]` は中に空白があっても `{}` `[]` にまとめる。
    #[must_use]
    pub fn render(&self, style: JsonStyle) -> String {
        let pretty = style == JsonStyle::Pretty;
        let characters: Vec<char> = self.0.chars().collect();
        let mut output = String::with_capacity(self.0.len());
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut index = 0;

        let newline = |output: &mut String, depth: usize| {
            if pretty {
                output.push('\n');
                output.push_str(&INDENT.repeat(depth));
            }
        };

        while index < characters.len() {
            let character = characters[index];
            index += 1;
            if in_string {
                output.push(character);
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    in_string = false;
                }
                continue;
            }
            match character {
                '"' => {
                    in_string = true;
                    output.push(character);
                }
                '{' | '[' => {
                    // 空の {} [] はそのまま
                    let close = if character == '{' { '}' } else { ']' };
                    let next = characters[index..]
                        .iter()
                        .position(|c| !c.is_whitespace())
                        .map(|offset| index + offset);
                    if let Some(next) = next.filter(|&next| characters[next] == close) {
                        output.push(character);
                        output.push(close);
                        index = next + 1;
                        continue;
                    }
                    output.push(character);
                    depth += 1;
                    newline(&mut output, depth);
                }
                '}' | ']' => {
                    depth = depth.saturating_sub(1);
                    newline(&mut output, depth);
                    output.push(character);
                }
                ',' => {
                    output.push(character);
                    newline(&mut output, depth);
                }
                ':' => output.push_str(if pretty { ": " } else { ":" }),
                c if c.is_whitespace() => {}
                c => output.push(c),
            }
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn format(text: &str, style: JsonStyle) -> Result<String, JsonError> {
        Json::parse(text).map(|json| json.render(style))
    }

    #[test]
    fn キーの順番を保って整形する() {
        assert_eq!(
            format(
                r#"{"z":1,"a":[1,2,{}],"s":"a, b: {c}","e":[]}"#,
                JsonStyle::Pretty
            )
            .unwrap(),
            r#"{
  "z": 1,
  "a": [
    1,
    2,
    {}
  ],
  "s": "a, b: {c}",
  "e": []
}"#
        );
    }

    #[test]
    fn 一行にする() {
        assert_eq!(
            format("{\n  \"a\" : [ 1, \"x y\" ]\n}\n", JsonStyle::Minify).unwrap(),
            r#"{"a":[1,"x y"]}"#
        );
    }

    #[test]
    fn 文字列と数の書き方はそのまま() {
        assert_eq!(
            format(r#"[ "あ\"]", "あ", 1.0, 1e2, { } ]"#, JsonStyle::Minify).unwrap(),
            r#"["あ\"]","あ",1.0,1e2,{}]"#
        );
        assert_eq!(format(" 42 ", JsonStyle::Pretty).unwrap(), "42");
        assert_eq!(Json::parse(" null\n").unwrap().as_str(), "null");
    }

    #[test]
    fn 不正なjsonはエラー() {
        assert!(Json::parse("{a:1}").is_err());
        assert!(Json::parse("").is_err());
        assert!(Json::parse("[1,]").is_err());
        let error = Json::parse("{a:1}").unwrap_err();
        assert!(
            error.detail().contains("line 1 column 2"),
            "場所を含む: {error}"
        );
    }

    /// 任意の JSON の値
    pub(crate) fn json_value() -> impl Strategy<Value = serde_json::Value> {
        use serde_json::Value;
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<f64>()
                .prop_filter("有限の数", |x| x.is_finite())
                .prop_map(Value::from),
            ".*".prop_map(Value::String),
        ];
        leaf.prop_recursive(4, 32, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
                prop::collection::vec((".*", inner), 0..6)
                    .prop_map(|entries| Value::Object(entries.into_iter().collect())),
            ]
        })
    }

    proptest! {
        /// 整形も 1 行化も冪等で、行き来しても同じ形に戻る。値としての意味も変わらない。
        #[test]
        fn 整形は冪等で値を変えない(value in json_value()) {
            let source = serde_json::to_string_pretty(&value).unwrap();
            let pretty = format(&source, JsonStyle::Pretty).unwrap();
            let minified = format(&pretty, JsonStyle::Minify).unwrap();
            prop_assert_eq!(&format(&pretty, JsonStyle::Pretty).unwrap(), &pretty);
            prop_assert_eq!(&format(&minified, JsonStyle::Minify).unwrap(), &minified);
            prop_assert_eq!(&format(&minified, JsonStyle::Pretty).unwrap(), &pretty);
            // 数は書いたまま残すので、読み直した値は元のテキストを読んだ値と同じ
            // （serde_json の小数の読み取りは最後の桁が丸まることがあるため、元の値とは比べない）
            let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
            prop_assert_eq!(parse(&pretty), parse(&source));
            prop_assert_eq!(parse(&minified), parse(&source));
            prop_assert!(!minified.contains('\n'));
        }
    }
}
