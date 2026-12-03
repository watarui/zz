//! 選択範囲（複数可）に対する生成・変換。Vim の操作でできることは入れない。
//!
//! 「生成」と「変換」を sum type で分け、ID の種類・日時の書式・変換の向きもそれぞれ enum にした。
//! こうすると生成は total function（失敗しない）、変換だけが `Result` を返す、と型で分かる。

use std::hash::{BuildHasher, RandomState};

use base64::Engine as _;
use base64::engine::{GeneralPurpose, GeneralPurposeConfig, general_purpose};
use chrono::{DateTime, FixedOffset, Local, Offset as _, SecondsFormat, Utc};

use super::id::{self, XidGenerator};
use super::is_horizontal_space;
use super::json::{Json, JsonError, JsonStyle};
use super::random::SplitMix64;

/// 選択範囲にかける操作
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextTransform {
    /// カーソル位置に入れる。選択していればそれぞれを置き換える
    Generate(Generator),
    /// 選択した文字列を変える。選択がなければファイル全体
    Convert(Conversion),
}

/// 生成するもの
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Generator {
    Id(IdKind),
    Time(TimeFormat),
    /// 連番。最初の選択が数ならそこから、でなければ 1 から
    Sequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdKind {
    UuidV4,
    UuidV7,
    Ulid,
    Xid,
}

/// 現在日時の書き方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimeFormat {
    /// `2025-12-03T09:00:00+09:00`（UTC なら `Z`）
    Iso8601,
    /// 1970 年からの秒
    UnixSeconds,
}

/// 変換
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Conversion {
    Json(JsonStyle),
    Base64(Direction),
    Url(Direction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Encode,
    Decode,
}

/// 外から与えるもの。時刻と乱数の種を引数にすることで、生成も純粋関数（Functional Core）になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Environment {
    pub now: DateTime<Utc>,
    /// 日時を書くときの UTC からのずれ
    pub utc_offset: FixedOffset,
    /// 乱数の種
    pub seed: u64,
}

impl Environment {
    /// 今の時刻・ローカルのタイムゾーン・毎回変わる種。
    ///
    /// このモジュールで唯一の不純な関数（Imperative Shell 側から呼ぶ薄い入口）。テストでは使わず、値を直接作る。
    #[must_use]
    pub fn current() -> Self {
        let now = Utc::now();
        let utc_offset = now.with_timezone(&Local).offset().fix();
        // 標準ライブラリの HashMap 用の乱数の鍵（プロセスごと・呼ぶごとに変わる）で時刻を混ぜる
        let seed = RandomState::new().hash_one(now.timestamp_nanos_opt());
        Self {
            now,
            utc_offset,
            seed,
        }
    }
}

/// Base64 のデコード。末尾の余ったビットが 0 でなくても受け付ける（Foundation に合わせる）。
const BASE64_LENIENT: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

impl TextTransform {
    /// メニューに並べる順
    pub const ALL: [Self; 13] = [
        Self::Generate(Generator::Id(IdKind::UuidV4)),
        Self::Generate(Generator::Id(IdKind::UuidV7)),
        Self::Generate(Generator::Id(IdKind::Ulid)),
        Self::Generate(Generator::Id(IdKind::Xid)),
        Self::Generate(Generator::Time(TimeFormat::Iso8601)),
        Self::Generate(Generator::Time(TimeFormat::UnixSeconds)),
        Self::Generate(Generator::Sequence),
        Self::Convert(Conversion::Json(JsonStyle::Pretty)),
        Self::Convert(Conversion::Json(JsonStyle::Minify)),
        Self::Convert(Conversion::Base64(Direction::Encode)),
        Self::Convert(Conversion::Base64(Direction::Decode)),
        Self::Convert(Conversion::Url(Direction::Encode)),
        Self::Convert(Conversion::Url(Direction::Decode)),
    ];

    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Generate(Generator::Id(IdKind::UuidV4)) => "UUID (v4)",
            Self::Generate(Generator::Id(IdKind::UuidV7)) => "UUID (v7)",
            Self::Generate(Generator::Id(IdKind::Ulid)) => "ULID",
            Self::Generate(Generator::Id(IdKind::Xid)) => "XID",
            Self::Generate(Generator::Time(TimeFormat::Iso8601)) => "現在日時 (ISO 8601)",
            Self::Generate(Generator::Time(TimeFormat::UnixSeconds)) => "現在の UNIX 時刻",
            Self::Generate(Generator::Sequence) => "連番",
            Self::Convert(Conversion::Json(JsonStyle::Pretty)) => "JSON を整形",
            Self::Convert(Conversion::Json(JsonStyle::Minify)) => "JSON を 1 行に",
            Self::Convert(Conversion::Base64(Direction::Encode)) => "Base64 エンコード",
            Self::Convert(Conversion::Base64(Direction::Decode)) => "Base64 デコード",
            Self::Convert(Conversion::Url(Direction::Encode)) => "URL エンコード",
            Self::Convert(Conversion::Url(Direction::Decode)) => "URL デコード",
        }
    }

    /// 英語の名前（コマンドパレットで日本語の名前に添えて出し、英語でも探せるようにする）
    #[must_use]
    pub fn english_title(self) -> &'static str {
        match self {
            Self::Generate(Generator::Id(IdKind::UuidV4)) => "Insert UUID v4",
            Self::Generate(Generator::Id(IdKind::UuidV7)) => "Insert UUID v7",
            Self::Generate(Generator::Id(IdKind::Ulid)) => "Insert ULID",
            Self::Generate(Generator::Id(IdKind::Xid)) => "Insert XID",
            Self::Generate(Generator::Time(TimeFormat::Iso8601)) => "Insert Date Time (ISO 8601)",
            Self::Generate(Generator::Time(TimeFormat::UnixSeconds)) => "Insert Unix Time",
            Self::Generate(Generator::Sequence) => "Insert Sequence Numbers",
            Self::Convert(Conversion::Json(JsonStyle::Pretty)) => "Format JSON",
            Self::Convert(Conversion::Json(JsonStyle::Minify)) => "Minify JSON",
            Self::Convert(Conversion::Base64(Direction::Encode)) => "Base64 Encode",
            Self::Convert(Conversion::Base64(Direction::Decode)) => "Base64 Decode",
            Self::Convert(Conversion::Url(Direction::Encode)) => "URL Encode",
            Self::Convert(Conversion::Url(Direction::Decode)) => "URL Decode",
        }
    }

    /// 選択範囲ごとの文字列を変える。入力と同じ数を返す。
    ///
    /// # Errors
    ///
    /// 変換で、どれか 1 つでも読めなければその理由を返す（生成は失敗しない）。
    pub fn apply<S: AsRef<str>>(
        self,
        inputs: &[S],
        environment: &Environment,
    ) -> Result<Vec<String>, TransformError> {
        match self {
            Self::Generate(generator) => Ok(generator.generate(inputs, environment)),
            Self::Convert(conversion) => inputs
                .iter()
                .map(|input| conversion.convert(input.as_ref()))
                .collect(),
        }
    }
}

impl Generator {
    /// 入力 1 つにつき 1 つ作る。中身は見ない（連番だけは最初の入力を見る）。total function。
    pub fn generate<S: AsRef<str>>(self, inputs: &[S], environment: &Environment) -> Vec<String> {
        let now = environment.now;
        let count = inputs.len();
        let mut random = SplitMix64::new(environment.seed);
        match self {
            Self::Id(IdKind::UuidV4) => (0..count).map(|_| id::uuid_v4(&mut random)).collect(),
            Self::Id(IdKind::UuidV7) => (0..count).map(|_| id::uuid_v7(now, &mut random)).collect(),
            Self::Id(IdKind::Ulid) => (0..count).map(|_| id::ulid(now, &mut random)).collect(),
            Self::Id(IdKind::Xid) => {
                let mut generator = XidGenerator::new(&mut random);
                (0..count).map(|_| generator.next(now)).collect()
            }
            Self::Time(format) => vec![format_time(format, environment); count],
            Self::Sequence => {
                let start = inputs
                    .first()
                    .and_then(|first| {
                        first
                            .as_ref()
                            .trim_matches(is_horizontal_space)
                            .parse::<i64>()
                            .ok()
                    })
                    .unwrap_or(1);
                (0..count)
                    .map(|index| {
                        start
                            .saturating_add(i64::try_from(index).unwrap_or(i64::MAX))
                            .to_string()
                    })
                    .collect()
            }
        }
    }
}

fn format_time(format: TimeFormat, environment: &Environment) -> String {
    match format {
        TimeFormat::Iso8601 => environment
            .now
            .with_timezone(&environment.utc_offset)
            .to_rfc3339_opts(SecondsFormat::Secs, true),
        // 0 に向けて切り捨てる
        TimeFormat::UnixSeconds => (environment.now.timestamp_millis() / 1000).to_string(),
    }
}

impl Conversion {
    /// # Errors
    ///
    /// デコードや JSON の整形で、入力が読めなければその理由を返す（エンコードは失敗しない）。
    pub fn convert(self, input: &str) -> Result<String, TransformError> {
        match self {
            Self::Json(style) => Ok(Json::parse(input)?.render(style)),
            Self::Base64(Direction::Encode) => Ok(base64_encode(input)),
            Self::Base64(Direction::Decode) => base64_decode(input),
            Self::Url(Direction::Encode) => Ok(url_encode(input)),
            Self::Url(Direction::Decode) => url_decode(input),
        }
    }
}

fn base64_encode(input: &str) -> String {
    general_purpose::STANDARD.encode(input)
}

/// 空白を除いて読む。URL 向けの Base64（`-` `_`、パディングなし）も受け付ける。
fn base64_decode(input: &str) -> Result<String, TransformError> {
    let mut normalized: String = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    let padding = (4 - normalized.len() % 4) % 4;
    normalized.push_str(&"=".repeat(padding));
    let bytes = BASE64_LENIENT
        .decode(normalized)
        .map_err(|_| TransformError::InvalidBase64)?;
    String::from_utf8(bytes).map_err(|_| TransformError::InvalidBase64)
}

/// RFC 3986 の非予約文字（ASCII の英数字と `-._~`）だけを残し、ほかは UTF-8 のバイトごとに `%XX`（大文字）にする。
fn url_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    input
        .bytes()
        .flat_map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                vec![char::from(byte)]
            } else {
                vec![
                    '%',
                    char::from(HEX[usize::from(byte >> 4)]),
                    char::from(HEX[usize::from(byte & 0x0F)]),
                ]
            }
        })
        .collect()
}

/// `+` を空白にしてから `%XX` を戻す。`%` の後に 16 進 2 桁がない、または戻した結果が UTF-8 でなければエラー。
fn url_decode(input: &str) -> Result<String, TransformError> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => output.push(b' '),
            b'%' => {
                let hex = bytes
                    .get(index + 1..index + 3)
                    .and_then(|hex| std::str::from_utf8(hex).ok())
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    .ok_or(TransformError::InvalidUrlEncoding)?;
                output.push(hex);
                index += 2;
            }
            byte => output.push(byte),
        }
        index += 1;
    }
    String::from_utf8(output).map_err(|_| TransformError::InvalidUrlEncoding)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransformError {
    /// JSON として読めない（理由と場所）
    InvalidJson(JsonError),
    InvalidBase64,
    InvalidUrlEncoding,
}

impl From<JsonError> for TransformError {
    fn from(error: JsonError) -> Self {
        Self::InvalidJson(error)
    }
}

impl std::fmt::Display for TransformError {
    /// 利用者に見せる文
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidJson(error) => write!(f, "JSON として読めません: {error}"),
            Self::InvalidBase64 => {
                f.write_str("Base64 として読めません（UTF-8 の文字列でもありません）")
            }
            Self::InvalidUrlEncoding => f.write_str("URL エンコードの形が正しくありません"),
        }
    }
}

impl std::error::Error for TransformError {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    const UUID_V4: TextTransform = TextTransform::Generate(Generator::Id(IdKind::UuidV4));
    const UUID_V7: TextTransform = TextTransform::Generate(Generator::Id(IdKind::UuidV7));
    const ULID: TextTransform = TextTransform::Generate(Generator::Id(IdKind::Ulid));
    const XID: TextTransform = TextTransform::Generate(Generator::Id(IdKind::Xid));
    const ISO: TextTransform = TextTransform::Generate(Generator::Time(TimeFormat::Iso8601));
    const UNIX: TextTransform = TextTransform::Generate(Generator::Time(TimeFormat::UnixSeconds));
    const SEQUENCE: TextTransform = TextTransform::Generate(Generator::Sequence);
    const PRETTY: TextTransform = TextTransform::Convert(Conversion::Json(JsonStyle::Pretty));
    const MINIFY: TextTransform = TextTransform::Convert(Conversion::Json(JsonStyle::Minify));
    const B64_ENC: TextTransform = TextTransform::Convert(Conversion::Base64(Direction::Encode));
    const B64_DEC: TextTransform = TextTransform::Convert(Conversion::Base64(Direction::Decode));
    const URL_ENC: TextTransform = TextTransform::Convert(Conversion::Url(Direction::Encode));
    const URL_DEC: TextTransform = TextTransform::Convert(Conversion::Url(Direction::Decode));

    /// 2025-12-03T00:00:00Z、東京、種 42
    pub(crate) fn environment() -> Environment {
        Environment {
            now: DateTime::from_timestamp(1_764_720_000, 0).unwrap(),
            utc_offset: FixedOffset::east_opt(9 * 3600).unwrap(),
            seed: 42,
        }
    }

    fn apply(transform: TextTransform, inputs: &[&str]) -> Option<Vec<String>> {
        transform.apply(inputs, &environment()).ok()
    }

    fn is_uuid_v4(value: &str) -> bool {
        let parsed = uuid::Uuid::parse_str(value);
        value.len() == 36
            && value == value.to_lowercase()
            && parsed.is_ok_and(|uuid| {
                uuid.get_version_num() == 4 && uuid.get_variant() == uuid::Variant::RFC4122
            })
    }

    #[test]
    fn uuid() {
        let values = apply(UUID_V4, &["", ""]).unwrap();
        assert_eq!(values.len(), 2);
        assert_ne!(values[0], values[1], "選択ごとに別の値");
        assert!(values.iter().all(|value| is_uuid_v4(value)), "{values:?}");
        assert_eq!(
            apply(UUID_V4, &[""]),
            apply(UUID_V4, &[""]),
            "同じ種なら同じ値"
        );
    }

    #[test]
    fn uuid_v7は時刻で始まる() {
        let value = apply(UUID_V7, &[""]).unwrap().remove(0);
        // 1_764_720_000_000 ms = 0x019ae1823c00
        assert!(value.starts_with("019ae182-3c00-7"), "{value}");
        assert!(uuid::Uuid::parse_str(&value).is_ok());
    }

    #[test]
    fn ulid() {
        let values = apply(ULID, &["", ""]).unwrap();
        assert!(values.iter().all(|value| value.len() == 26));
        assert_ne!(values[0], values[1]);
    }

    #[test]
    fn xid() {
        let values = apply(XID, &["", "", ""]).unwrap();
        assert!(values.iter().all(|value| value.len() == 20));
        let mut sorted = values.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, values, "別の値で、同じ秒ならカウンタ順に並ぶ");
    }

    #[test]
    fn 日時と連番() {
        assert_eq!(apply(ISO, &[""]).unwrap(), ["2025-12-03T09:00:00+09:00"]);
        assert_eq!(apply(UNIX, &[""]).unwrap(), ["1764720000"]);
        assert_eq!(apply(SEQUENCE, &["", "", ""]).unwrap(), ["1", "2", "3"]);
        assert_eq!(
            apply(SEQUENCE, &["10", "x", "y"]).unwrap(),
            ["10", "11", "12"],
            "最初の選択が数ならそこから"
        );
        assert_eq!(apply(SEQUENCE, &[" -2\t", ""]).unwrap(), ["-2", "-1"]);
    }

    #[test]
    fn utcの日時はzで書く() {
        let utc = Environment {
            utc_offset: FixedOffset::east_opt(0).unwrap(),
            ..environment()
        };
        assert_eq!(ISO.apply(&[""], &utc).unwrap(), ["2025-12-03T00:00:00Z"]);
    }

    #[test]
    fn jsonの整形はキーの順番を保つ() {
        assert_eq!(
            apply(PRETTY, &[r#"{"z":1,"a":[1,2,{}],"s":"a, b: {c}","e":[]}"#]).unwrap(),
            [r#"{
  "z": 1,
  "a": [
    1,
    2,
    {}
  ],
  "s": "a, b: {c}",
  "e": []
}"#]
        );
        assert_eq!(
            apply(MINIFY, &["{\n  \"a\" : [ 1, \"x y\" ]\n}\n"]).unwrap(),
            [r#"{"a":[1,"x y"]}"#]
        );
        let invalid = PRETTY.apply(&["{a:1}"], &environment());
        assert!(
            matches!(invalid, Err(TransformError::InvalidJson(_))),
            "不正な JSON はエラー: {invalid:?}"
        );
    }

    #[test]
    fn base64とurlエンコード() {
        assert_eq!(
            apply(B64_ENC, &["勤務 time"]).unwrap(),
            ["5Yuk5YuZIHRpbWU="]
        );
        assert_eq!(
            apply(B64_DEC, &["5Yuk5YuZIHRpbWU="]).unwrap(),
            ["勤務 time"]
        );
        assert_eq!(
            apply(B64_DEC, &["5Yuk5YuZIHRpbWU"]).unwrap(),
            ["勤務 time"],
            "パディングなしも読む"
        );
        assert_eq!(apply(B64_DEC, &["!!!"]), None);
        assert_eq!(
            apply(URL_ENC, &["a b&c=d/勤"]).unwrap(),
            ["a%20b%26c%3Dd%2F%E5%8B%A4"]
        );
        assert_eq!(apply(URL_DEC, &["a%20b+c%E5%8B%A4"]).unwrap(), ["a b c勤"]);
    }

    #[test]
    fn base64の空白とurl向けの文字() {
        assert_eq!(
            apply(B64_DEC, &["5Yuk\n5YuZ IHRpbWU="]).unwrap(),
            ["勤務 time"]
        );
        // "??>" は標準の Base64 で "Pz8+"、URL 向けで "Pz8-"
        assert_eq!(apply(B64_DEC, &["Pz8-"]).unwrap(), ["??>"]);
        // UTF-8 でないバイト列
        assert_eq!(apply(B64_DEC, &["/w=="]), None);
    }

    #[test]
    fn 不正なurlエンコード() {
        assert_eq!(
            URL_DEC.apply(&["100%"], &environment()),
            Err(TransformError::InvalidUrlEncoding)
        );
        assert_eq!(apply(URL_DEC, &["%zz"]), None);
        assert_eq!(apply(URL_DEC, &["%FF"]), None, "UTF-8 でない");
        assert_eq!(apply(URL_ENC, &["-._~AZaz09"]).unwrap(), ["-._~AZaz09"]);
    }

    #[test]
    fn 失敗のメッセージ() {
        let error = PRETTY.apply(&["not json"], &environment()).unwrap_err();
        assert!(error.to_string().starts_with("JSON として読めません: "));
        assert_eq!(
            TransformError::InvalidBase64.to_string(),
            "Base64 として読めません（UTF-8 の文字列でもありません）"
        );
    }

    #[test]
    fn 一覧と名前() {
        let generate = TextTransform::ALL
            .iter()
            .filter(|t| matches!(t, TextTransform::Generate(_)))
            .count();
        assert_eq!(generate, 7);
        let mut titles: Vec<_> = TextTransform::ALL.iter().map(|t| t.title()).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), TextTransform::ALL.len(), "名前は重ならない");
    }

    #[test]
    fn 今の環境は呼ぶごとに種が変わる() {
        assert_ne!(Environment::current().seed, Environment::current().seed);
    }

    proptest! {
        #[test]
        fn base64はエンコードしてデコードすると元に戻る(text in ".*") {
            prop_assert_eq!(base64_decode(&base64_encode(&text)), Ok(text));
        }

        #[test]
        fn urlはエンコードしてデコードすると元に戻る(text in ".*") {
            let encoded = url_encode(&text);
            prop_assert!(encoded.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)));
            prop_assert_eq!(url_decode(&encoded), Ok(text));
        }

        #[test]
        fn 生成は入力と同じ数を返す(count in 0usize..20, seed: u64, index in 0usize..13) {
            let transform = TextTransform::ALL[index];
            let inputs = vec![""; count];
            let environment = Environment { seed, ..environment() };
            if let TextTransform::Generate(generator) = transform {
                prop_assert_eq!(generator.generate(&inputs, &environment).len(), count);
            }
        }
    }
}
