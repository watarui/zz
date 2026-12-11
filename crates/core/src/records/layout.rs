//! レコードの形（1 行の長さ・桁の数え方・行の種類・項目）と、それを読むときに 1 度だけする確かめ。
//!
//! 定義に書いたままの形（[`LayoutSpec`] と、その中の [`KindSpec`] [`ConditionSpec`] [`FieldSpec`]）を
//! [`RecordLayout::new`] が確かめて、確かめた形（[`RecordLayout`] [`RecordKind`] [`KindCondition`] [`RecordField`]）に
//! する（Parse, Don't Validate）。確かめた形は中身を見せず、読む口だけを持つので、確かめていない形は作れない。
//! 項目が `width` に収まる・重ならない・`is` と `values` の長さが `len` と同じ、のような「いくつかの値の間の決まり」は、
//! レイアウト全体を見ないと確かめられないので、ここで 1 度にする。

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use crate::encoding::{
    CodeWidths, EncodeError, EncodedChar, LineEnding, TextEncoding, encode_char,
};

/// 1 から数える桁と長さ（smart constructor。桁 0・長さ 0 は作れない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ColumnSpan {
    /// 0 から数えた始まりの桁
    start: usize,
    len: NonZeroUsize,
}

impl ColumnSpan {
    /// `at` 桁目（1 から数える）から `len` 桁。`at` か `len` が 0、または終わりの桁が数えられないほど大きければ `None`
    #[must_use]
    pub fn new(at: usize, len: usize) -> Option<Self> {
        let start = at.checked_sub(1)?;
        let len = NonZeroUsize::new(len)?;
        start.checked_add(len.get())?;
        Some(Self { start, len })
    }

    /// 0 から数えた桁の範囲 `start..end` から作る（`start < end` のときだけ）
    pub(super) fn from_range(start: usize, end: usize) -> Option<Self> {
        let len = NonZeroUsize::new(end.checked_sub(start)?)?;
        Some(Self { start, len })
    }

    /// 始まりの桁（1 から数える）
    #[must_use]
    pub const fn at(self) -> usize {
        self.start + 1
    }

    /// 桁の数（1 以上）
    #[must_use]
    #[expect(
        clippy::len_without_is_empty,
        reason = "桁の数は 1 以上で、空の範囲は作れない（定義の `len` と同じ名前にする）"
    )]
    pub const fn len(self) -> usize {
        self.len.get()
    }

    /// 終わりの桁（1 から数える。この桁まで入る）
    #[must_use]
    pub const fn last(self) -> usize {
        self.start + self.len.get()
    }

    /// 0 から数えた始まりの桁
    pub(super) const fn start(self) -> usize {
        self.start
    }

    /// 0 から数えた終わりの桁（この桁は入らない）
    pub(super) const fn end(self) -> usize {
        self.start + self.len.get()
    }
}

/// 桁の数え方（定義の `unit` と `encoding`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnUnit {
    /// ファイルの文字コードで符号化したバイト（`unit = "byte"`。既定）。バイトで数えるには文字コードが要るので、
    /// 文字コードを持たない形は作れない
    Byte(TextEncoding),
    /// 文字（`unit = "char"`）。文字コードを書いてあれば、その文字コードで書けない字を確かめる
    Char(Option<TextEncoding>),
}

/// 1 文字を数えた結果
pub(super) enum CharUnits {
    /// バイトで数えるとき: 符号化したバイト列（幅はそのバイト数）
    Encoded(EncodedChar),
    /// バイトで数えるとき: ファイルの符号の表にあって、読んだときの符号で書く字（幅はその符号のバイト数。
    /// 符号そのものは持たない。[`CodeWidths`]）
    InFile(NonZeroUsize),
    /// 文字で数えるとき: 幅は 1
    One,
}

impl CharUnits {
    pub(super) fn width(&self) -> usize {
        match self {
            Self::Encoded(encoded) => encoded.as_bytes().len(),
            Self::InFile(width) => width.get(),
            Self::One => 1,
        }
    }
}

/// 条件と比べる形に置く、ファイルの符号で書く字の代わりのバイト。
///
/// 符号そのものは持たないので、桁をそろえるだけの詰め物を、その符号のバイト数だけ置く。表に入るのは標準と違う符号で
/// 書かれた字だけなので、定義に書いた値（標準の書き方で符号化したもの）と等しくなることはなく、符号そのものを
/// 置いたときと答えは変わらない。`FF` は Shift_JIS・EUC-JP・UTF-8 のどの符号にも出てこないバイトで、表が空でない
/// のは Shift_JIS・EUC-JP のときだけ
pub(super) const IN_FILE_FILLER: u8 = 0xFF;

impl ColumnUnit {
    /// ファイルの文字コード（文字で数えて、文字コードを書いていなければ `None`）
    #[must_use]
    pub const fn encoding(self) -> Option<TextEncoding> {
        match self {
            Self::Byte(encoding) => Some(encoding),
            Self::Char(encoding) => encoding,
        }
    }

    /// 1 文字を数える。`offset` は誤りに入れる、文字の UTF-8 のオフセット。
    ///
    /// `codes` はファイルの符号の表（なければ `None`）。表にある字は、そのファイルの符号のバイト数で数える
    /// （標準の書き方では書けない外字・補助漢字も「書ける字」。書くときもその符号で書かれる）。表にない字は、
    /// 今までどおり標準の書き方で数える
    pub(super) fn units(
        self,
        character: char,
        offset: usize,
        codes: Option<&CodeWidths>,
    ) -> Result<CharUnits, EncodeError> {
        let unrepresentable = |encoding| EncodeError::Unrepresentable {
            character,
            offset,
            encoding,
        };
        let in_file = |encoding| codes.and_then(|codes| codes.width_of(character, encoding));
        match self {
            Self::Byte(encoding) => match in_file(encoding) {
                Some(width) => Ok(CharUnits::InFile(width)),
                None => encode_char(character, encoding)
                    .map(CharUnits::Encoded)
                    .ok_or_else(|| unrepresentable(encoding)),
            },
            Self::Char(None) => Ok(CharUnits::One),
            Self::Char(Some(encoding)) => {
                if encode_char(character, encoding).is_some() || in_file(encoding).is_some() {
                    Ok(CharUnits::One)
                } else {
                    Err(unrepresentable(encoding))
                }
            }
        }
    }

    /// 文字列の長さ（この数え方で。`codes` は [`Self::units`] と同じ）。書けない字があれば、最初のものを返す
    pub(super) fn measure(
        self,
        text: &str,
        codes: Option<&CodeWidths>,
    ) -> Result<usize, EncodeError> {
        text.char_indices()
            .try_fold(0, |width, (offset, character)| {
                Ok(width + self.units(character, offset, codes)?.width())
            })
    }

    /// 条件と比べる形と、その長さ: バイトで数えるなら符号化したバイト列、文字で数えるなら UTF-8 のバイト列
    /// （ファイルの符号で書く字は [`IN_FILE_FILLER`]）
    fn comparable(
        self,
        text: &str,
        codes: Option<&CodeWidths>,
    ) -> Result<(Vec<u8>, usize), EncodeError> {
        let mut bytes = Vec::with_capacity(text.len());
        let mut width = 0;
        for (offset, character) in text.char_indices() {
            let units = self.units(character, offset, codes)?;
            width += units.width();
            match units {
                CharUnits::Encoded(encoded) => bytes.extend_from_slice(encoded.as_bytes()),
                CharUnits::InFile(code) => bytes.resize(bytes.len() + code.get(), IN_FILE_FILLER),
                CharUnits::One => {
                    bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
        }
        Ok((bytes, width))
    }
}

/// 項目に収まらない所をどちらに埋めるか（定義の `align`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldAlign {
    /// 値を前に寄せ、後ろを埋める（既定）
    #[default]
    Left,
    /// 値を後ろに寄せ、前を埋める
    Right,
}

/// 項目の値の読み方（定義の `format`。案内に読める形を添えるのに使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldFormat {
    /// 月日（`MMDD`）
    Mmdd,
    /// 年の末尾 1 桁と、年の初めからの日（`YDDD`）
    Yddd,
    /// 年の末尾 2 桁と月日（`YYMMDD`）
    Yymmdd,
    /// 末尾 2 桁が小数の数（`decimal2`）
    Decimal2,
}

impl FieldFormat {
    pub const ALL: [Self; 4] = [Self::Mmdd, Self::Yddd, Self::Yymmdd, Self::Decimal2];

    /// 定義に書く名前
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mmdd => "MMDD",
            Self::Yddd => "YDDD",
            Self::Yymmdd => "YYMMDD",
            Self::Decimal2 => "decimal2",
        }
    }

    /// 定義に書いた名前から（ASCII の大文字小文字は問わない）。知らない名前なら `None`（書き間違い）
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.name().eq_ignore_ascii_case(name))
    }
}

/// 定義に書いたままのレイアウト（確かめる前）。[`RecordLayout::new`] で確かめる
#[derive(Debug, Clone)]
pub struct LayoutSpec {
    /// 1 行の長さ（`unit` で数える）
    pub width: NonZeroUsize,
    pub unit: ColumnUnit,
    /// 期待する改行（書いていなければ `None`）
    pub line_ending: Option<LineEnding>,
    /// 行の種類（書いた順。上から順に、条件が全部合う最初のもの）
    pub kinds: Vec<KindSpec>,
}

/// 定義に書いたままの行の種類（`[[records.kind]]`）
#[derive(Debug, Clone)]
pub struct KindSpec {
    pub name: String,
    /// 条件（`when`。全部合うこと。1 つもなければ、どの行にも合う）
    pub when: Vec<ConditionSpec>,
    /// 項目（書いた順）
    pub fields: Vec<FieldSpec>,
}

/// 定義に書いたままの条件（`when` の 1 つ）: 桁の中身が `is` のどれかに等しい
#[derive(Debug, Clone)]
pub struct ConditionSpec {
    pub span: ColumnSpan,
    pub is: Vec<String>,
}

/// 定義に書いたままの項目（`fields` の 1 つ）
#[derive(Debug, Clone)]
pub struct FieldSpec {
    pub name: String,
    pub span: ColumnSpan,
    pub align: FieldAlign,
    /// 埋める 1 文字
    pub pad: char,
    /// 値 → 意味
    pub values: BTreeMap<String, String>,
    pub format: Option<FieldFormat>,
    /// 伏せる項目か（定義の `sensitive`）
    pub masked: bool,
}

/// 確かめたレイアウト（言語の定義の `[records]`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordLayout {
    width: NonZeroUsize,
    unit: ColumnUnit,
    line_ending: Option<LineEnding>,
    kinds: Vec<RecordKind>,
}

/// 行の種類
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordKind {
    name: String,
    when: Vec<KindCondition>,
    /// 桁の順で、重ならない
    fields: Vec<RecordField>,
}

/// 行の種類の条件: 桁の中身が、どれかの値に等しい
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindCondition {
    span: ColumnSpan,
    /// 比べる値（バイトで数えるなら符号化したバイト列、文字で数えるなら UTF-8）。どれも長さが `span` と同じ。1 つ以上
    is: Vec<Vec<u8>>,
}

/// 項目
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordField {
    name: String,
    span: ColumnSpan,
    align: FieldAlign,
    pad: char,
    values: BTreeMap<String, String>,
    /// `values` のキーを、行の種類の条件と同じく比べる形にしたもの（バイトで数えるなら符号化したバイト列、
    /// 文字で数えるなら UTF-8）と、その意味。キーの昇順
    compared: Vec<(Vec<u8>, String)>,
    format: Option<FieldFormat>,
    /// 伏せる項目か（定義の `sensitive`。ファイルが機微か（言語の定義のいちばん上の `sensitive`）と分けるため、
    /// コードの中では「伏せる」と呼ぶ）
    masked: bool,
}

/// レイアウトを確かめて見つかった誤り。番号はどれも、定義に書いた順（0 から数える）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordLayoutError {
    /// 条件の桁が `width` の外に出る
    ConditionOutsideWidth { kind: usize, condition: usize },
    /// 条件の `is` が空
    NoConditionValues { kind: usize, condition: usize },
    /// 条件の値に、その文字コードで書けない字がある
    ConditionValueUnencodable {
        kind: usize,
        condition: usize,
        value: usize,
        error: EncodeError,
    },
    /// 条件の値の長さが `len` と違う（決して合わないので書き間違い）
    ConditionValueLength {
        kind: usize,
        condition: usize,
        value: usize,
        len: usize,
    },
    /// 項目が `width` からはみ出す
    FieldOutsideWidth { kind: usize, field: usize },
    /// 埋める字が、その文字コードで書けない
    PadUnencodable {
        kind: usize,
        field: usize,
        error: EncodeError,
    },
    /// `values` のキーに、その文字コードで書けない字がある
    FieldValueUnencodable {
        kind: usize,
        field: usize,
        value: String,
        error: EncodeError,
    },
    /// `values` のキーの長さが `len` と違う（決して合わないので書き間違い）
    FieldValueLength {
        kind: usize,
        field: usize,
        value: String,
        len: usize,
    },
    /// 同じ種類の中で項目が重なる（`field` があとに書いたほう、`other` が先に書いたほう）
    FieldsOverlap {
        kind: usize,
        field: usize,
        other: usize,
    },
}

impl RecordLayout {
    /// 定義に書いたままのレイアウトを確かめる（smart constructor）。種類は書いた順、条件は種類ごとに書いた順、
    /// 項目は種類ごとに桁の順にして持つ
    ///
    /// # Errors
    ///
    /// 条件・項目の桁が `width` の外に出る・`is` が空・`is` の値と `values` のキーの長さが `len` と違う・
    /// その文字コードで書けない字がある・同じ種類の中で項目が重なる、とき（最初に見つけたもの）
    pub fn new(spec: LayoutSpec) -> Result<Self, RecordLayoutError> {
        let LayoutSpec {
            width,
            unit,
            line_ending,
            kinds,
        } = spec;
        let kinds = kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| record_kind(index, kind, width.get(), unit))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            width,
            unit,
            line_ending,
            kinds,
        })
    }

    /// 1 行の長さ（[`Self::unit`] で数える）
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width.get()
    }

    #[must_use]
    pub const fn unit(&self) -> ColumnUnit {
        self.unit
    }

    /// ファイルの文字コード（文字で数えて、文字コードを書いていなければ `None`）
    #[must_use]
    pub const fn encoding(&self) -> Option<TextEncoding> {
        self.unit.encoding()
    }

    /// 期待する改行（書いていなければ `None`）
    #[must_use]
    pub const fn line_ending(&self) -> Option<LineEnding> {
        self.line_ending
    }

    /// 行の種類（書いた順）
    #[must_use]
    pub fn kinds(&self) -> &[RecordKind] {
        &self.kinds
    }

    /// 伏せる項目が、どれかの種類に 1 つでもあるか（呼ぶたびに項目をなめる。項目の数は定義に書いた数なので小さいが、
    /// 1 行ごとに呼ぶ所では、要る行でだけ呼ぶ）
    #[must_use]
    pub fn has_masked_field(&self) -> bool {
        self.kinds
            .iter()
            .flat_map(RecordKind::fields)
            .any(RecordField::is_masked)
    }
}

impl RecordKind {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 条件（書いた順）
    #[must_use]
    pub fn conditions(&self) -> &[KindCondition] {
        &self.when
    }

    /// 項目（桁の順で、重ならない）
    #[must_use]
    pub fn fields(&self) -> &[RecordField] {
        &self.fields
    }
}

impl KindCondition {
    #[must_use]
    pub const fn span(&self) -> ColumnSpan {
        self.span
    }

    /// 比べる値（バイトで数えるなら符号化したバイト列、文字で数えるなら UTF-8）
    pub(super) fn values(&self) -> &[Vec<u8>] {
        &self.is
    }
}

impl RecordField {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn span(&self) -> ColumnSpan {
        self.span
    }

    #[must_use]
    pub const fn align(&self) -> FieldAlign {
        self.align
    }

    /// 埋める 1 文字
    #[must_use]
    pub const fn pad(&self) -> char {
        self.pad
    }

    /// 値 → 意味
    #[must_use]
    pub const fn values(&self) -> &BTreeMap<String, String> {
        &self.values
    }

    #[must_use]
    pub const fn format(&self) -> Option<FieldFormat> {
        self.format
    }

    /// 項目の値から、埋める字を除く（左寄せなら後ろの、右寄せなら前の `pad` を全部。反対の側と、間の `pad` は
    /// 残す）。[`LineColumns::fill`](super::LineColumns::fill) の逆: 行から読んだ値（[`FieldValue`](super::FieldValue)
    /// が読めるもの）なら、これを `fill` に渡すと元の値に戻る（除いた `pad` の数だけ `fill` が埋め直す）
    #[must_use]
    pub fn unpadded<'a>(&self, value: &'a str) -> &'a str {
        match self.align {
            FieldAlign::Left => value.trim_end_matches(self.pad),
            FieldAlign::Right => value.trim_start_matches(self.pad),
        }
    }

    /// 伏せる項目か（定義の `sensitive`）
    #[must_use]
    pub const fn is_masked(&self) -> bool {
        self.masked
    }

    /// 項目の中身を比べる形にしたもの（`units`）の意味。`values` になければ `None`。同じ形になるキーが 2 つあれば
    /// （文字コードが Shift_JIS のときの `¥1` と `\1` など）、キーの昇順で先のもの
    pub(super) fn meaning_of(&self, units: &[u8]) -> Option<&str> {
        self.compared
            .iter()
            .find(|(value, _)| value == units)
            .map(|(_, meaning)| meaning.as_str())
    }
}

/// 1 つの種類を確かめる（`index` は書いた順の番号）。
///
/// 定義はどのファイルにも結び付かないので、ファイルの符号の表は使わない（定義に書いた値は、いつも標準の書き方で
/// 数えて比べる形にする。だから、外字の書いてある定義は今までどおり誤り）
fn record_kind(
    index: usize,
    spec: KindSpec,
    width: usize,
    unit: ColumnUnit,
) -> Result<RecordKind, RecordLayoutError> {
    let KindSpec { name, when, fields } = spec;
    let when = when
        .into_iter()
        .enumerate()
        .map(|(condition, spec)| kind_condition(index, condition, &spec, width, unit))
        .collect::<Result<_, _>>()?;
    for (field, spec) in fields.iter().enumerate() {
        check_field(index, field, spec, width, unit)?;
    }
    // 桁の順に並べる（同じ桁から始まるものは書いた順）。重なっていれば、桁の順で隣どうしのどれかが重なる
    let mut fields: Vec<(usize, FieldSpec)> = fields.into_iter().enumerate().collect();
    fields.sort_by_key(|(field, spec)| (spec.span.start(), *field));
    for pair in fields.windows(2) {
        if let [(before, first), (after, second)] = pair
            && first.span.end() > second.span.start()
        {
            return Err(RecordLayoutError::FieldsOverlap {
                kind: index,
                field: *before.max(after),
                other: *before.min(after),
            });
        }
    }
    let fields = fields
        .into_iter()
        .map(|(field, spec)| {
            let compared = spec
                .values
                .iter()
                .map(|(value, meaning)| {
                    // 書けない字は `check_field` が先に断っている（ここで誤りになるなら、同じ誤りを返す）
                    let (bytes, _) = unit.comparable(value, None).map_err(|error| {
                        RecordLayoutError::FieldValueUnencodable {
                            kind: index,
                            field,
                            value: value.clone(),
                            error,
                        }
                    })?;
                    Ok((bytes, meaning.clone()))
                })
                .collect::<Result<_, _>>()?;
            Ok(RecordField {
                name: spec.name,
                span: spec.span,
                align: spec.align,
                pad: spec.pad,
                values: spec.values,
                compared,
                format: spec.format,
                masked: spec.masked,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(RecordKind { name, when, fields })
}

fn kind_condition(
    kind: usize,
    condition: usize,
    spec: &ConditionSpec,
    width: usize,
    unit: ColumnUnit,
) -> Result<KindCondition, RecordLayoutError> {
    if spec.span.end() > width {
        return Err(RecordLayoutError::ConditionOutsideWidth { kind, condition });
    }
    if spec.is.is_empty() {
        return Err(RecordLayoutError::NoConditionValues { kind, condition });
    }
    let len = spec.span.len();
    let is = spec
        .is
        .iter()
        .enumerate()
        .map(|(value, text)| {
            let (bytes, width) = unit.comparable(text, None).map_err(|error| {
                RecordLayoutError::ConditionValueUnencodable {
                    kind,
                    condition,
                    value,
                    error,
                }
            })?;
            if width != len {
                return Err(RecordLayoutError::ConditionValueLength {
                    kind,
                    condition,
                    value,
                    len,
                });
            }
            Ok(bytes)
        })
        .collect::<Result<_, _>>()?;
    Ok(KindCondition {
        span: spec.span,
        is,
    })
}

fn check_field(
    kind: usize,
    field: usize,
    spec: &FieldSpec,
    width: usize,
    unit: ColumnUnit,
) -> Result<(), RecordLayoutError> {
    if spec.span.end() > width {
        return Err(RecordLayoutError::FieldOutsideWidth { kind, field });
    }
    unit.units(spec.pad, 0, None)
        .map_err(|error| RecordLayoutError::PadUnencodable { kind, field, error })?;
    let len = spec.span.len();
    for value in spec.values.keys() {
        let measured = unit.measure(value, None).map_err(|error| {
            RecordLayoutError::FieldValueUnencodable {
                kind,
                field,
                value: value.clone(),
                error,
            }
        })?;
        if measured != len {
            return Err(RecordLayoutError::FieldValueLength {
                kind,
                field,
                value: value.clone(),
                len,
            });
        }
    }
    Ok(())
}
