//! 固定長のレコードの項目の入力欄（項目の値を、桁を保って直す）の状態機械（sans-IO）。
//!
//! カーソルの項目を 1 行の入力欄で直す。開くときは、今の値から埋める字を除いたもの（[`RecordField::unpadded`]）を
//! 入力欄に入れ、確定のときに [`LineColumns::fill`] で寄せて埋めて、その項目の範囲だけを置き換える。だから、この道
//! では行の長さも、項目の外の桁も変わらない。何も直さずに確定すれば、本文に触れずに閉じる。
//!
//! - 開けない所（レコードでない行・項目の外・行が短くて項目の終わりに届かない・字が項目の端をまたぐ・値に制御文字が
//!   ある、など）では開かず、わけ（[`EditRefusal`]）を知らせる。行を伸ばして開くことはしない。
//! - 項目に入らない値（長すぎる・その文字コードで書けない字がある・残りが埋める字の幅で割り切れない）も、入力欄には
//!   打てる。確定できないだけ（Enter を押しても本文は変わらず、入力欄は開いたまま）。入るかどうかは、打つたびに
//!   [`FieldEdit::room`] が答える（Shell が入力欄の横に出す）。打つ途中で断らないので、日本語の変換の途中の字
//!   （変換すれば短くなる字）でも変換が壊れない。
//! - 開いている間に本文が変わったら閉じる（覚えている行の番号が古くなるので、違う行を置き換えない）。言語が替わった・
//!   定義を読み直したときも閉じる（項目の桁が変わりうる）。
//!
//! 桁は、そのファイルの符号の表（[`CodeWidths`]）で数える。表にある字（外字・補助漢字）は、そのファイルの符号の
//! バイト数で数えるので、標準の書き方では書けない字のある行でも入力欄が開き、その字を打っても項目に入る。表のない
//! ファイル（UTF-8 など）は空の表を渡す（どの字も標準の書き方で数える）。帯の印・バー・保存の確かめと同じ数え方。
//!
//! 読む量: 開く・確定のたびに、その 1 行の対応表を 1 度作る（[`LONG_LINE_BYTES`] を超える行は読まずに断る）。
//! [`FieldEdit::room`] は行を読まず、入力欄の値を 1 度測るだけ。全文は読まない。
//!
//! 項目と種類の名前（定義の中身）と値（本文）は、Event と Effect では [`UserText`] に包むか、持たない
//! （知らせは決まった形だけで、文にするのは Shell）。

use std::borrow::Cow;
use std::ops::Range;
use std::ptr;

use crate::encoding::{CodeWidths, EncodeError, TextEncoding};
use crate::layout::LONG_LINE_BYTES;
use crate::records::{
    ColumnSpan, FieldReplacement, FieldValue, FillError, LineColumns, RecordArea, RecordField,
    RecordLayout, record_lines,
};
use crate::text::TextSource;
use crate::user_text::UserText;

#[cfg(test)]
mod tests;

/// 項目の入力欄。開いている間、どの行のどの項目かを覚える
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldEdit {
    state: State,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum State {
    #[default]
    Closed,
    Open(OpenField),
}

/// 開いている項目（入力欄の横に「種類 › 項目名 · 桁」を出すのに使う）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenField {
    /// 行の番号（0 から）
    line: usize,
    /// 行の種類の番号（[`RecordLayout::kinds`] の中で。0 から）
    kind_index: usize,
    /// 種類の中での項目の番号（[`RecordKind::fields`](crate::records::RecordKind::fields) の中で。
    /// [`FieldOnLine::index`](crate::records::FieldOnLine::index) と同じ）
    index: usize,
    /// 行の種類の名前
    kind: String,
    /// 項目の名前
    name: String,
    /// 項目の桁
    columns: ColumnSpan,
}

impl OpenField {
    /// 行の種類の名前
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// 項目の名前
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 項目の桁
    #[must_use]
    pub const fn columns(&self) -> ColumnSpan {
        self.columns
    }

    /// 定義 `layout` の中のこの項目が、伏せる項目か。開いたときと定義が違って項目が見つからなければ真（分からなければ
    /// 伏せる）
    #[must_use]
    pub fn is_masked(&self, layout: &RecordLayout) -> bool {
        self.field_in(layout).is_none_or(RecordField::is_masked)
    }

    /// 定義の中の、この項目（種類と項目の番号・名前・桁が、どれも開いたときと同じもの）。行は読まない
    fn field_in<'a>(&self, layout: &'a RecordLayout) -> Option<&'a RecordField> {
        let kind = layout
            .kinds()
            .get(self.kind_index)
            .filter(|kind| kind.name() == self.kind)?;
        kind.fields()
            .get(self.index)
            .filter(|field| field.name() == self.name && field.span() == self.columns)
    }

    /// 行 `line` の対応表（ファイルの符号の表 `codes` で数える）と、その中のこの項目（行の種類が、開いたときと
    /// 同じとき）
    fn find_on<'a>(
        &self,
        layout: &'a RecordLayout,
        line: &'a str,
        codes: &'a CodeWidths,
    ) -> Option<(LineColumns<'a>, &'a RecordField)> {
        let field = self.field_in(layout)?;
        let columns = layout.columns_with(line, codes).ok()?;
        let kind = columns.classify()?;
        let same = layout
            .kinds()
            .get(self.kind_index)
            .is_some_and(|expected| ptr::eq(expected, kind));
        same.then_some((columns, field))
    }
}

/// 項目の入力欄への入力
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldEditEvent<'a> {
    /// コマンド: `cursor`（テキストの中の UTF-8 のオフセット。テキストの終わりより先なら終わり）の項目で開く
    Open { cursor: usize },
    /// 入力欄で Enter を押した（そのときの入力欄の値）
    Submitted(UserText<&'a str>),
    /// Esc を押した・フォーカスが外れた
    Cancelled,
    /// 本文が変わった
    TextChanged,
    /// 言語が替わった・定義を読み直した・本文がテキストでなくなった
    LayoutChanged,
}

/// 項目の入力欄の機能が Shell にしてほしいこと（返した順に当てる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEditEffect {
    /// 入力欄を開き、`value`（埋める字を除いた今の値）を入れる
    OpenInput { value: UserText },
    /// 本文の `range`（テキストの中の UTF-8 の範囲。1 つの行の中）を `text` にする（元に戻す 1 段）。カーソルは
    /// `range.start`。このあとに必ず [`FieldEditEffect::CloseInput`] が続く
    Replace { range: Range<usize>, text: UserText },
    /// 入力欄を閉じ、フォーカスを本文へ戻す
    CloseInput,
    /// 知らせる
    Notify(FieldEditNotice),
}

/// 知らせ（文にするのは Shell。名前も値も持たない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldEditNotice {
    /// レコードの言語でない
    NotRecords,
    /// 開けない
    Refused(EditRefusal),
    /// 開いている間に本文が変わったので閉じた
    ClosedByChange,
}

/// 項目の入力欄を開けないわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditRefusal {
    /// レコードでない行（最後の改行のあとの空の行）・名前のない所・`width` より先
    NotOnField,
    /// 行の種類が分からない
    UnknownKind,
    /// 行が [`LONG_LINE_BYTES`] を超える（行を読まない）
    LineTooLong,
    /// 行に、その文字コードで書けない字がある（桁を数えられない）
    LineUnencodable { encoding: TextEncoding },
    /// 行が短くて項目の終わりに届かない（行を伸ばして開くことはしない）
    LineTooShort,
    /// 行の中の字が項目の端をまたぐ
    CharAcrossEdge,
    /// 値に制御文字（タブなど）がある（1 行の入力欄に入れると落ちて、何も直さずに確定しても値が変わる）
    ControlCharacter,
}

/// 入力欄の値が、開いている項目に入るか（[`FieldEdit::room`]）。入る（[`FieldRoom::Fits`]）ときだけ確定できる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldRoom {
    /// 入る。`rest` は残りの桁（確定すると埋める字で埋める）
    Fits { rest: usize },
    /// 長さは入るが、残りの桁 `rest` が埋める字の幅 `pad_width` で割り切れない（全角空白で埋める項目に、奇数の残り）
    PadDoesNotFit { rest: usize, pad_width: usize },
    /// `over` 桁はみ出す
    TooLong { over: usize },
    /// その文字コードで書けない字がある（最初の 1 字）
    Unencodable {
        character: char,
        encoding: TextEncoding,
    },
    /// 改行がある（1 行の入力欄は改行を落とすので、ふつうは起きない）
    LineBreak,
}

/// 確定した値を当てた結果
enum Submission {
    /// 値が項目に入らない（開いたまま）
    DoesNotFit,
    /// 埋めたものが今の中身と同じ（本文に触れずに閉じる）
    Unchanged,
    /// テキストの `range` を `text` にする
    Replace { range: Range<usize>, text: UserText },
    /// 項目を引き直せない（開いたあとに本文か定義が変わった）
    Lost,
}

impl FieldEdit {
    /// 入力を 1 つ受け取る。`layout` は今の言語のレコードの形（レコードの言語でなければ `None`）、`text` は今の本文、
    /// `codes` はそのファイルの符号の表（なければ [`CodeWidths::default`]）。
    ///
    /// どの状態とどの入力の組にも答えがある（書いていない組は何もしない）:
    ///
    /// | 状態 | 入力 | 返すもの | 次 |
    /// | --- | --- | --- | --- |
    /// | 閉 | `Open` | 開けたら `OpenInput`。`layout` がなければ `Notify(NotRecords)`、開けなければ `Notify(Refused(わけ))` | 開けたら開 |
    /// | 開 | `Open` | 何もしない（もう開いている） | 開 |
    /// | 開 | `Submitted` | 入らない値なら何もしない。今の中身と同じなら `CloseInput`。ほかは `Replace`・`CloseInput`。項目を引き直せなければ `CloseInput`・`Notify(ClosedByChange)` | 入らなければ開、ほかは閉 |
    /// | 開 | `Cancelled`・`LayoutChanged` | `CloseInput` | 閉 |
    /// | 開 | `TextChanged` | `CloseInput`・`Notify(ClosedByChange)` | 閉 |
    pub fn handle(
        &mut self,
        event: FieldEditEvent<'_>,
        layout: Option<&RecordLayout>,
        text: &impl TextSource,
        codes: &CodeWidths,
    ) -> Vec<FieldEditEffect> {
        let State::Open(open) = &self.state else {
            let FieldEditEvent::Open { cursor } = event else {
                return Vec::new();
            };
            let Some(layout) = layout else {
                return vec![FieldEditEffect::Notify(FieldEditNotice::NotRecords)];
            };
            return match open_at(layout, text, cursor, codes) {
                Ok((open, value)) => {
                    self.state = State::Open(open);
                    vec![FieldEditEffect::OpenInput { value }]
                }
                Err(refusal) => vec![FieldEditEffect::Notify(FieldEditNotice::Refused(refusal))],
            };
        };
        let effects = match event {
            FieldEditEvent::Open { .. } => return Vec::new(),
            FieldEditEvent::Submitted(value) => match submit(open, layout, text, &value, codes) {
                Submission::DoesNotFit => return Vec::new(),
                Submission::Unchanged => vec![FieldEditEffect::CloseInput],
                Submission::Replace {
                    range,
                    text: filled,
                } => vec![
                    FieldEditEffect::Replace {
                        range,
                        text: filled,
                    },
                    FieldEditEffect::CloseInput,
                ],
                Submission::Lost => closed_by_change(),
            },
            FieldEditEvent::Cancelled | FieldEditEvent::LayoutChanged => {
                vec![FieldEditEffect::CloseInput]
            }
            FieldEditEvent::TextChanged => closed_by_change(),
        };
        self.state = State::Closed;
        effects
    }

    /// 開いている項目（閉じていれば `None`）
    #[must_use]
    pub const fn open(&self) -> Option<&OpenField> {
        match &self.state {
            State::Closed => None,
            State::Open(open) => Some(open),
        }
    }

    /// 入力欄の値 `value` が、開いている項目に入るか（打つたびに呼ぶ。行は読まない）。`codes` はそのファイルの
    /// 符号の表（なければ [`CodeWidths::default`]）。閉じている・`layout` に開いた項目が見つからない
    /// （定義を読み直した）なら `None`。
    ///
    /// 見る順は確定のとき（[`LineColumns::fill`]）と同じ: 改行 → 書けない字 → はみ出す → 埋めが割り切れない。
    /// 開いたあとに本文が変わっていなければ、[`FieldRoom::Fits`] のときだけ確定で閉じる
    #[must_use]
    pub fn room(
        &self,
        layout: &RecordLayout,
        value: &str,
        codes: &CodeWidths,
    ) -> Option<FieldRoom> {
        let field = self.open()?.field_in(layout)?;
        Some(room(layout, field, value, codes))
    }
}

/// 開いている間に本文が変わったので閉じる
fn closed_by_change() -> Vec<FieldEditEffect> {
    vec![
        FieldEditEffect::CloseInput,
        FieldEditEffect::Notify(FieldEditNotice::ClosedByChange),
    ]
}

/// 行 `line` の中身。レコードでない行（最後の改行のあとの空の行）と、[`LONG_LINE_BYTES`] を超える行は読まない
/// （行の長さは、行の頭どうしの差で見る）
fn record_line<T: TextSource>(text: &T, line: usize) -> Result<Cow<'_, str>, EditRefusal> {
    if line >= record_lines(text) {
        return Err(EditRefusal::NotOnField);
    }
    let start = text.line_start(line);
    let end = if line + 1 < text.line_count() {
        // 次の行の頭の前は改行
        text.line_start(line + 1).saturating_sub(1)
    } else {
        text.len()
    };
    if end.saturating_sub(start) > LONG_LINE_BYTES {
        return Err(EditRefusal::LineTooLong);
    }
    Ok(text.line(line))
}

/// `cursor` の項目を開けるか。開けるなら、覚える項目と、入力欄に入れる値（埋める字を除いたもの）。
/// 桁はファイルの符号の表 `codes` で数える
fn open_at(
    layout: &RecordLayout,
    text: &impl TextSource,
    cursor: usize,
    codes: &CodeWidths,
) -> Result<(OpenField, UserText), EditRefusal> {
    let cursor = cursor.min(text.len());
    let line = text.line_of(cursor);
    let content = record_line(text, line)?;
    let columns = match layout.columns_with(&content, codes) {
        Ok(columns) => columns,
        Err(EncodeError::Unrepresentable { encoding, .. }) => {
            return Err(EditRefusal::LineUnencodable { encoding });
        }
    };
    let at = columns
        .field_at(cursor.saturating_sub(text.line_start(line)))
        .ok_or(EditRefusal::UnknownKind)?;
    // `width` より先は、項目の外（項目はどれも `width` の中にある）
    let RecordArea::Field(field) = at.area else {
        return Err(EditRefusal::NotOnField);
    };
    let value = match columns.value(field) {
        FieldValue::Incomplete if columns.width() < field.span().last() => {
            return Err(EditRefusal::LineTooShort);
        }
        FieldValue::Incomplete => return Err(EditRefusal::CharAcrossEdge),
        FieldValue::Plain(value)
        | FieldValue::Known { text: value, .. }
        | FieldValue::Unknown(value) => field.unpadded(value),
    };
    if value.chars().any(char::is_control) {
        return Err(EditRefusal::ControlCharacter);
    }
    // 行の種類と項目は、どちらも `layout` の中を指している
    let kind_index = layout
        .kinds()
        .iter()
        .position(|kind| ptr::eq(kind, at.kind))
        .ok_or(EditRefusal::UnknownKind)?;
    let index = at
        .kind
        .fields()
        .iter()
        .position(|other| ptr::eq(other, field))
        .ok_or(EditRefusal::NotOnField)?;
    let open = OpenField {
        line,
        kind_index,
        index,
        kind: at.kind.name().to_string(),
        name: field.name().to_string(),
        columns: field.span(),
    };
    Ok((open, UserText::new(value.to_string())))
}

/// 確定した値 `value` を、開いている項目に当てる（桁はファイルの符号の表 `codes` で数える）
fn submit(
    open: &OpenField,
    layout: Option<&RecordLayout>,
    text: &impl TextSource,
    value: &str,
    codes: &CodeWidths,
) -> Submission {
    let Some(layout) = layout else {
        return Submission::Lost;
    };
    let Ok(content) = record_line(text, open.line) else {
        return Submission::Lost;
    };
    let Some((columns, field)) = open.find_on(layout, &content, codes) else {
        return Submission::Lost;
    };
    match columns.fill(field, value) {
        Ok(FieldReplacement {
            range,
            text: filled,
        }) => {
            if content.get(range.clone()) == Some(filled.as_str()) {
                return Submission::Unchanged;
            }
            let start = text.line_start(open.line);
            Submission::Replace {
                range: start + range.start..start + range.end,
                text: filled,
            }
        }
        // 開いたときは読めた項目なので、行が短い・字が端をまたぐのは、行が変わったとき
        Err(FillError::LineTooShort { .. } | FillError::CharAcrossEdge) => Submission::Lost,
        Err(
            FillError::LineBreak
            | FillError::Unencodable(_)
            | FillError::TooLong { .. }
            | FillError::PadDoesNotFit { .. },
        ) => Submission::DoesNotFit,
    }
}

/// 値 `value` が項目 `field` に入るか（[`LineColumns::fill`] が値と埋める字だけで決める誤りと、同じ順に見る）。
/// 長さはファイルの符号の表 `codes` で数える（表にある外字は、そのファイルの符号のバイト数）
fn room(layout: &RecordLayout, field: &RecordField, value: &str, codes: &CodeWidths) -> FieldRoom {
    let unencodable = |error: EncodeError| {
        let EncodeError::Unrepresentable {
            character,
            encoding,
            ..
        } = error;
        FieldRoom::Unencodable {
            character,
            encoding,
        }
    };
    if value.contains(['\n', '\r']) {
        return FieldRoom::LineBreak;
    }
    let width = match layout.measure_with(value, codes) {
        Ok(width) => width,
        Err(error) => return unencodable(error),
    };
    let len = field.span().len();
    let Some(rest) = len.checked_sub(width) else {
        return FieldRoom::TooLong { over: width - len };
    };
    // 埋める字は定義を読むときに確かめてあるので、書けないことはない（書けなければ `fill` と同じく書けない字）
    let pad_width = match layout.measure_with(field.pad().encode_utf8(&mut [0; 4]), codes) {
        Ok(width) => width,
        Err(error) => return unencodable(error),
    };
    if rest.is_multiple_of(pad_width) {
        FieldRoom::Fits { rest }
    } else {
        FieldRoom::PadDoesNotFit { rest, pad_width }
    }
}
