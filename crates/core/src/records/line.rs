//! 1 行を、レコードとして読む: 桁の対応表（[`LineColumns`]）と、行の種類・カーソルの項目・項目の並びと値・
//! 項目の置き換え。
//!
//! 行（`\n` を含まない、LF にそろえた UTF-8 の文字列）の文字ごとに「UTF-8 のオフセット・始まりの桁」を 1 度だけ
//! 求め、行の種類（[`LineColumns::classify`]）・位置の項目（[`LineColumns::field_at`]）・項目の並び
//! （[`LineColumns::fields`]）と値（[`LineColumns::value`]）・字の桁（[`LineColumns::column_of`]）・項目の置き換え
//! （[`LineColumns::fill`]）はどれもこの表から引く（同じ行を何度も符号化しない）。
//!
//! 文字の幅は、ファイルの文字コードで実際に符号化して数える（「全角は 2」のような決まりは書かない。半角カナは
//! Shift_JIS で 1 バイト、UTF-8 で 3 バイト）。その文字コードで書けない字のある行は、幅を仮に数えずに誤りで返す。
//! ファイルごとの符号の表（[`CodeWidths`]）を渡せば、表にある字はそのファイルの符号のバイト数で数える
//! （[`RecordLayout::columns_with`]。外字・補助漢字のある行も読める）。

use std::ops::Range;

use super::layout::{
    CharUnits, ColumnSpan, ColumnUnit, FieldAlign, IN_FILE_FILLER, RecordField, RecordKind,
    RecordLayout,
};
use crate::encoding::{CodeWidths, EncodeError};
use crate::user_text::UserText;

/// 1 行の対応表: 文字ごとの UTF-8 のオフセットと始まりの桁。作るのは [`RecordLayout::columns`] と
/// [`RecordLayout::columns_with`]
#[derive(Debug, Clone)]
pub struct LineColumns<'a> {
    layout: &'a RecordLayout,
    line: &'a str,
    /// 文字ごとの UTF-8 のオフセットと、0 から数えた始まりの桁（どちらも狭義の昇順。幅 0 の文字はない）
    chars: Vec<CharColumn>,
    /// 行の長さ（レイアウトの数え方で）
    width: usize,
    /// 条件と比べる形
    compared: Compared,
    /// この表を作るのに使ったファイルの符号の表（[`LineColumns::fill`] も同じ数え方にするため）
    codes: Option<&'a CodeWidths>,
}

#[derive(Debug, Clone, Copy)]
struct CharColumn {
    offset: usize,
    column: usize,
}

/// 条件と比べる行の形
#[derive(Debug, Clone)]
enum Compared {
    /// バイトで数えるとき: 行を符号化したバイト列（桁がそのまま添え字）
    Encoded(Vec<u8>),
    /// 文字で数えるとき: 行の UTF-8 をそのまま比べる
    Utf8,
}

/// 位置の項目（[`LineColumns::field_at`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldAt<'a> {
    /// 行の種類
    pub kind: &'a RecordKind,
    pub area: RecordArea<'a>,
    /// 項目（名前のない所なら、その切れ目のない範囲）の桁。案内に「31–40 桁（10）」と出す
    pub columns: ColumnSpan,
    /// 同じ範囲の、行の中の UTF-8 のオフセット（始まりの桁がこの範囲にある文字。行が短ければ行末まで）。色を塗る・置き換える
    pub offsets: Range<usize>,
}

/// 位置が項目の中か、名前のない所（定義に書いていない桁）か
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordArea<'a> {
    Field(&'a RecordField),
    Unnamed,
}

/// 項目の値（[`LineColumns::value`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldValue<'a> {
    /// 行が短くて項目の終わりに届かない・字が項目の端をまたぐ（値として読めない）
    Incomplete,
    /// `values` を書いていない項目の中身
    Plain(&'a str),
    /// `values` にある値と、その意味
    Known { text: &'a str, meaning: &'a str },
    /// `values` にない値
    Unknown(&'a str),
}

/// 行の中の項目 1 つ（[`LineColumns::fields`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldOnLine<'a> {
    /// 種類の中での番号（桁の順。0 から）。色の偶数・奇数はこれで決める
    pub index: usize,
    pub field: &'a RecordField,
    /// 行の中の UTF-8 の範囲（[`FieldAt::offsets`] と同じ決め方: 始まりの桁が項目の中にある文字。行が短ければ
    /// 行末までで、空のこともある）
    pub offsets: Range<usize>,
    pub value: FieldValue<'a>,
}

/// 項目の置き換え（[`LineColumns::fill`]）: 行の中の UTF-8 の範囲を `text` にする
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldReplacement {
    pub range: Range<usize>,
    pub text: UserText,
}

/// 項目を置き換えられないわけ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FillError {
    /// 値に改行がある
    LineBreak,
    /// 値（か埋める字）に、その文字コードで書けない字がある（`offset` は値の中の UTF-8 のオフセット）
    Unencodable(EncodeError),
    /// 値が項目より長い（`len` は項目の長さ、`width` は値の長さ）
    TooLong { len: usize, width: usize },
    /// 行が短くて項目の終わりに届かない（`width` は行の長さ）
    LineTooShort { width: usize },
    /// 行の中の字が、項目の端をまたいでいる（2 バイトの字の 1 バイト目が項目の終わりの桁にある、など）
    CharAcrossEdge,
    /// 残りの桁が、埋める字の幅で割り切れない（全角空白で埋める項目に奇数バイトの残り、など）
    PadDoesNotFit { rest: usize, pad_width: usize },
}

impl RecordLayout {
    /// 1 行の対応表を作る（`line` は `\n` を含まない行）
    ///
    /// # Errors
    ///
    /// 行に、その文字コードで書けない字があるとき（最初のもの）
    pub fn columns<'a>(&'a self, line: &'a str) -> Result<LineColumns<'a>, EncodeError> {
        self.columns_in(line, None)
    }

    /// 1 行の対応表を、ファイルの符号の表（`codes`）で数えて作る。表にある字は、そのファイルの符号のバイト数で
    /// 数えるので、標準の書き方では書けない外字・補助漢字のある行も桁が数えられる（`line` は `\n` を含まない行）
    ///
    /// # Errors
    ///
    /// 行に、表にもなく、その文字コードでも書けない字があるとき（最初のもの）
    pub fn columns_with<'a>(
        &'a self,
        line: &'a str,
        codes: &'a CodeWidths,
    ) -> Result<LineColumns<'a>, EncodeError> {
        self.columns_in(line, Some(codes))
    }

    /// 1 行の対応表（表があればそれで数える。[`Self::columns`] と [`Self::columns_with`] の中身で、crate の中では
    /// 表があるかで呼び分けずに済む）
    ///
    /// # Errors
    ///
    /// 行に、表にもなく、その文字コードでも書けない字があるとき（最初のもの）
    pub(crate) fn columns_in<'a>(
        &'a self,
        line: &'a str,
        codes: Option<&'a CodeWidths>,
    ) -> Result<LineColumns<'a>, EncodeError> {
        let unit = self.unit();
        let mut chars = Vec::with_capacity(line.len());
        let mut encoded = Vec::new();
        let mut column = 0;
        for (offset, character) in line.char_indices() {
            chars.push(CharColumn { offset, column });
            let units = unit.units(character, offset, codes)?;
            column += units.width();
            match units {
                CharUnits::Encoded(bytes) => encoded.extend_from_slice(bytes.as_bytes()),
                // 符号そのものは持たないので、桁をそろえる詰め物を置く（[`IN_FILE_FILLER`]）
                CharUnits::InFile(code) => {
                    encoded.resize(encoded.len() + code.get(), IN_FILE_FILLER);
                }
                CharUnits::One => {}
            }
        }
        let compared = match unit {
            ColumnUnit::Byte(_) => Compared::Encoded(encoded),
            ColumnUnit::Char(_) => Compared::Utf8,
        };
        Ok(LineColumns {
            layout: self,
            line,
            chars,
            width: column,
            compared,
            codes,
        })
    }

    /// 行の長さ（レイアウトの数え方で。対応表は作らない。ファイルの符号の表は使わない = 標準の書き方で数える。
    /// 表で数えるには [`Self::measure_with`]）
    ///
    /// # Errors
    ///
    /// 行に、その文字コードで書けない字があるとき（最初のもの）
    pub fn measure(&self, line: &str) -> Result<usize, EncodeError> {
        self.measure_in(line, None)
    }

    /// 行の長さ（ファイルの符号の表 `codes` にある字は、そのファイルの符号のバイト数で数える）
    ///
    /// # Errors
    ///
    /// 行に、表にもなく、その文字コードでも書けない字があるとき（最初のもの）
    pub fn measure_with(&self, line: &str, codes: &CodeWidths) -> Result<usize, EncodeError> {
        self.measure_in(line, Some(codes))
    }

    /// 行の長さ（表があればそれで数える。[`Self::measure`] と [`Self::measure_with`] の中身）
    ///
    /// # Errors
    ///
    /// 行に、表にもなく、その文字コードでも書けない字があるとき（最初のもの）
    pub(super) fn measure_in(
        &self,
        line: &str,
        codes: Option<&CodeWidths>,
    ) -> Result<usize, EncodeError> {
        self.unit().measure(line, codes)
    }
}

impl<'a> LineColumns<'a> {
    /// 行の長さ（レイアウトの数え方で）
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// 行の種類: 上から順に、条件が全部合う最初のもの。どれにも合わなければ `None`。
    ///
    /// 条件は、その桁の中身が値のどれかに等しいこと（バイトで数えるなら、符号化したバイト列で比べる）。
    /// 行が短くて条件の桁に届かない行・字が条件の端をまたぐ行は、その種類に合わない
    #[must_use]
    pub fn classify(&self) -> Option<&'a RecordKind> {
        self.layout.kinds().iter().find(|kind| {
            kind.conditions().iter().all(|condition| {
                let span = condition.span();
                self.units(span.start(), span.end())
                    .is_some_and(|units| condition.values().iter().any(|value| value == units))
            })
        })
    }

    /// `offset`（行の中の UTF-8 のオフセット。文字の途中ならその文字、行末とその先は行の終わりの次の桁）の項目。
    /// 項目の外なら名前のない所（前の項目の終わりから次の項目の始まりまで。後ろに項目がなければ、`width` か行の
    /// 長さの長いほうまで。その先の、行の終わりの次の桁は 1 桁だけの所）。同じ切れ目のどの位置でも同じ範囲になる。
    /// 行の種類が分からない行は `None`
    #[must_use]
    pub fn field_at(&self, offset: usize) -> Option<FieldAt<'a>> {
        let kind = self.classify()?;
        let column = self.column_at(offset);
        let fields = kind.fields();
        // 項目は桁の順で重ならないので、終わりの桁も昇順
        let next = fields.partition_point(|field| field.span().end() <= column);
        let (area, columns) = match fields.get(next) {
            Some(field) if field.span().start() <= column => {
                (RecordArea::Field(field), field.span())
            }
            following => {
                let start = next
                    .checked_sub(1)
                    .and_then(|before| fields.get(before))
                    .map_or(0, |field| field.span().end());
                let (start, end) = match following {
                    Some(field) => (start, field.span().start()),
                    None => match self.layout.width().max(self.width) {
                        end if column < end => (start, end),
                        // 行の終わりの次の桁（`width` より長い行・ちょうどの行の行末）
                        _ => (column, column.saturating_add(1)),
                    },
                };
                (RecordArea::Unnamed, ColumnSpan::from_range(start, end)?)
            }
        };
        Some(FieldAt {
            kind,
            area,
            columns,
            offsets: self.offset_from(columns.start())..self.offset_from(columns.end()),
        })
    }

    /// 行の項目（桁の順。名前のない所は入れない）。行が短くて届かない項目も、空の範囲で入れる。行の種類が
    /// 分からなければ空
    #[must_use]
    pub fn fields(&self) -> Vec<FieldOnLine<'a>> {
        let Some(kind) = self.classify() else {
            return Vec::new();
        };
        kind.fields()
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let span = field.span();
                FieldOnLine {
                    index,
                    field,
                    offsets: self.offset_from(span.start())..self.offset_from(span.end()),
                    value: self.value(field),
                }
            })
            .collect()
    }

    /// 項目の値。`values` を引くときの比べ方は、行の種類の条件と同じ（バイトで数えるなら符号化したバイト列で
    /// 比べるので、文字コードが Shift_JIS なら `¥` も `\` も同じ値。文字で数えるなら書いた字のまま）
    #[must_use]
    pub fn value(&self, field: &'a RecordField) -> FieldValue<'a> {
        let span = field.span();
        let text = match (self.offset_at(span.start()), self.offset_at(span.end())) {
            (Some(start), Some(end)) => self.line.get(start..end),
            _ => None,
        };
        let Some(text) = text else {
            return FieldValue::Incomplete;
        };
        if field.values().is_empty() {
            return FieldValue::Plain(text);
        }
        match self
            .units(span.start(), span.end())
            .and_then(|units| field.meaning_of(units))
        {
            Some(meaning) => FieldValue::Known { text, meaning },
            None => FieldValue::Unknown(text),
        }
    }

    /// `offset`（行の中の UTF-8 のオフセット。文字の途中ならその文字）の字の桁（1 から数える）。行末とその先は、
    /// 行の長さ + 1（行の終わりの次の桁）
    #[must_use]
    pub fn column_of(&self, offset: usize) -> usize {
        self.column_at(offset) + 1
    }

    /// `field` の中身を `value` にする置き換え。値を `align` の側に寄せ、残りの桁を `pad` で埋める
    /// （当てたあとも行の長さは変わらない）
    ///
    /// # Errors
    ///
    /// 値に改行がある・その文字コードで書けない字がある・値が項目より長い・行が短くて項目の終わりに届かない・
    /// 行の中の字が項目の端をまたいでいる・残りの桁が埋める字の幅で割り切れない、とき（この順に見る）
    pub fn fill(&self, field: &RecordField, value: &str) -> Result<FieldReplacement, FillError> {
        if value.contains(['\n', '\r']) {
            return Err(FillError::LineBreak);
        }
        let unit = self.layout.unit();
        let width = unit
            .measure(value, self.codes)
            .map_err(FillError::Unencodable)?;
        let span = field.span();
        let len = span.len();
        if width > len {
            return Err(FillError::TooLong { len, width });
        }
        if self.width < span.end() {
            return Err(FillError::LineTooShort { width: self.width });
        }
        let (Some(start), Some(end)) = (self.offset_at(span.start()), self.offset_at(span.end()))
        else {
            return Err(FillError::CharAcrossEdge);
        };
        let pad_width = unit
            .units(field.pad(), 0, self.codes)
            .map_err(FillError::Unencodable)?
            .width();
        let rest = len - width;
        if !rest.is_multiple_of(pad_width) {
            return Err(FillError::PadDoesNotFit { rest, pad_width });
        }
        let pads = field.pad().to_string().repeat(rest / pad_width);
        let text = match field.align() {
            FieldAlign::Left => format!("{value}{pads}"),
            FieldAlign::Right => format!("{pads}{value}"),
        };
        Ok(FieldReplacement {
            range: start..end,
            text: UserText::new(text),
        })
    }

    /// 桁 `start..end` の中身を、条件と比べる形で。端が字の途中・行の外なら `None`
    fn units(&self, start: usize, end: usize) -> Option<&[u8]> {
        match &self.compared {
            Compared::Encoded(bytes) => {
                self.offset_at(start)?;
                self.offset_at(end)?;
                bytes.get(start..end)
            }
            Compared::Utf8 => self
                .line
                .as_bytes()
                .get(self.offset_at(start)?..self.offset_at(end)?),
        }
    }

    /// 桁 `column` で始まる文字の UTF-8 のオフセット（行の長さちょうどなら行末）。字の途中・行の外なら `None`
    fn offset_at(&self, column: usize) -> Option<usize> {
        if column == self.width {
            return Some(self.line.len());
        }
        let index = self.chars.partition_point(|char| char.column < column);
        self.chars
            .get(index)
            .filter(|char| char.column == column)
            .map(|char| char.offset)
    }

    /// 始まりの桁が `column` より前でない最初の文字の UTF-8 のオフセット（なければ行末）
    fn offset_from(&self, column: usize) -> usize {
        let index = self.chars.partition_point(|char| char.column < column);
        self.chars
            .get(index)
            .map_or(self.line.len(), |char| char.offset)
    }

    /// 桁の範囲 `span` にかかる文字の UTF-8 のオフセットの範囲（始まりの桁を含む字の頭から。両端をまたぐ字も入れる。
    /// 行が短ければ、届いた所まで）
    #[must_use]
    pub fn touching(&self, span: ColumnSpan) -> Range<usize> {
        self.head_of(span.start())..self.offset_from(span.end())
    }

    /// レイアウトの幅より先（UTF-8 のオフセット。幅の桁を含む字の頭から行末まで。幅をまたぐ字も入れる）。行の長さが
    /// 幅以下なら `None`
    #[must_use]
    pub fn past_width(&self) -> Option<Range<usize>> {
        (self.width > self.layout.width())
            .then(|| self.head_of(self.layout.width())..self.line.len())
    }

    /// 桁 `column` を含む文字の UTF-8 のオフセット（行の長さ以上なら行末）
    fn head_of(&self, column: usize) -> usize {
        if column >= self.width {
            return self.line.len();
        }
        let index = self.chars.partition_point(|char| char.column <= column);
        index
            .checked_sub(1)
            .and_then(|index| self.chars.get(index))
            .map_or(0, |char| char.offset)
    }

    /// `offset` を含む文字の始まりの桁（行末とその先は行の長さ）
    fn column_at(&self, offset: usize) -> usize {
        if offset >= self.line.len() {
            return self.width;
        }
        let index = self.chars.partition_point(|char| char.offset <= offset);
        index
            .checked_sub(1)
            .and_then(|index| self.chars.get(index))
            .map_or(0, |char| char.column)
    }
}
