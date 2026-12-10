//! 固定長のレコードの言語のタブで出すもの: 本文の下（ステータスバーの上）のレコードのバー（カーソルの位置の項目の
//! 案内と、カーソルの桁と行の長さ）と、ステータスバーのレコードの長さの項目（形の合わない行の数と、定義と違う
//! 文字コード・改行コード）。
//!
//! 案内を作るのは Core（[`zz_core::app::records::readout`]）で、ここは今の言語の文にして描くだけ。読むのは描くたびに
//! カーソルの行 1 行だけ（その行の桁の対応表を作る。覚えない）で、テキスト全体は読まない。
//!
//! 形の合わない行は、テキスト全体を裏で確かめて数える（[`zz_core::app::records::check`]）。見張り始めたとき・定義が
//! 替わったときはすぐ、打ったときは打ち終えて [`CHECK_DELAY`] 待ってから。待つ間に打てば前の確かめを捨てて待ち直す
//! ので、裏で確かめている間にテキストが変わっても、古い結果は届かない。全文の写しは作らない（Rope を裏へ渡す）。
//!
//! 出すのは、言語にレコードの形（`records()`）があり、本文がテキストのタブだけ（[`RecordsView::place`]）。
//! レコードでない行（最後の改行のあとの空の行）でも、本文の高さが動かないよう、バーは出したまま左右を空にする。
//!
//! 項目の名前・値・意味は定義ファイルの中身か本文なので、ログには出さない（見張っているかと、数だけを書く）。

use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme as _, h_flex, input::EditorState, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, Task, TestSupportExt as _, div, px,
};
use zz_core::app::document::{Document, LineEndingStatus};
use zz_core::app::records::{
    CHECK_DELAY, LengthCheck, ReadoutPlace, ReadoutValue, RecordReadout, check, readout,
};
use zz_core::encoding::TextEncoding;
use zz_core::i18n::{Message, UiLanguage};
use zz_core::records::{ColumnSpan, ColumnUnit, FieldReading, RecordLayout};
use zz_core::syntax::Language;

use super::{Body, DocumentView};
use crate::rope_text::RopeText;

/// レコードのバー（テストと場面が探す名前）
pub(super) const BAR_ID: &str = "records-bar";
/// バーの左（項目の案内）
pub(super) const READOUT_ID: &str = "field-readout";
/// バーの右（桁と行の長さ）
pub(super) const LENGTH_ID: &str = "line-length";
/// ステータスバーのレコードの長さの項目
pub(super) const STATUS_ID: &str = "records";

/// レコードのバーとステータスバーの項目の状態
pub(super) struct RecordsView {
    /// エディタコンポーネント（テキストを読むだけ）
    editor: Entity<EditorState>,
    state: Watching,
    /// 最後にバーを描いたときのカーソル（描いているカーソルを渡されたかを、テストで見る）
    #[cfg(test)]
    drawn_cursor: std::cell::Cell<Option<usize>>,
}

/// レコードの形のある言語を見ているか
enum Watching {
    /// レコードの言語でない・本文がテキストでない
    Off,
    On {
        /// `records()` が `Some` の言語
        language: Language,
        /// 待ってから確かめる途中（捨てると止まる）
        checking: Option<Task<()>>,
        /// 最後の確かめ（まだなら `None`）
        check: Option<LengthCheck>,
    },
}

impl RecordsView {
    pub(super) const fn new(editor: Entity<EditorState>) -> Self {
        Self {
            editor,
            state: Watching::Off,
            #[cfg(test)]
            drawn_cursor: std::cell::Cell::new(None),
        }
    }

    /// 言語と本文の種類に合わせて、見張るかを決める（付帯情報に起きたことのたびに呼ばれる。前と同じなら何もしない）。
    /// 見張り始めたとき・定義が替わったときは、待たずに確かめる
    pub(super) fn place(
        &mut self,
        language: &Language,
        body: &Body,
        cx: &mut Context<DocumentView>,
    ) {
        let records = language.records().is_some() && matches!(body, Body::Text);
        match (&mut self.state, records) {
            (Watching::Off, false) => {}
            (Watching::Off, true) => {
                self.state = Watching::On {
                    language: language.clone(),
                    checking: None,
                    check: None,
                };
                log::debug!("records.watching on=true");
                self.check_after(Duration::ZERO, cx);
                cx.notify();
            }
            (Watching::On { .. }, false) => {
                // 確かめの途中なら捨てる
                self.state = Watching::Off;
                log::debug!("records.watching on=false");
                cx.notify();
            }
            (
                Watching::On {
                    language: watched, ..
                },
                true,
            ) => {
                // 定義を読み直した・別のレコードの言語にした（前の確かめは、新しい結果が届くまで出しておく）
                if !language.same_definition(watched) {
                    *watched = language.clone();
                    self.check_after(Duration::ZERO, cx);
                    cx.notify();
                }
            }
        }
    }

    /// テキストが変わった: 打ち終えて [`CHECK_DELAY`] 待ってから確かめ直す（前の確かめは捨てる）
    pub(super) fn text_changed(&mut self, cx: &mut Context<DocumentView>) {
        self.check_after(CHECK_DELAY, cx);
    }

    /// `wait` だけ待ってから、テキスト全体を裏で確かめる（前の確かめは捨てる。見張っていなければ何もしない）。
    /// 待ち終えたときのテキスト（Rope。写さない）と言語で確かめる
    fn check_after(&mut self, wait: Duration, cx: &mut Context<DocumentView>) {
        let Watching::On { checking, .. } = &mut self.state else {
            return;
        };
        *checking = Some(cx.spawn(async move |view, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(Some((rope, language))) = view.update(cx, |this, cx| {
                let records = &this.records;
                let Watching::On { language, .. } = &records.state else {
                    return None;
                };
                Some((records.editor.read(cx).text().clone(), language.clone()))
            }) else {
                return;
            };
            let (checked, elapsed) = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("records.check");
                    let started = Instant::now();
                    let checked = language
                        .records()
                        .map(|layout| check(layout, &RopeText(&rope)));
                    (checked, started.elapsed())
                })
                .await;
            let Some(checked) = checked else {
                return;
            };
            let _ = view.update(cx, |this, cx| this.records.checked(checked, elapsed, cx));
        }));
    }

    /// 確かめ終えた（この間にテキストが変わっていれば、この仕事は捨てられていて、ここへは来ない）
    fn checked(&mut self, result: LengthCheck, elapsed: Duration, cx: &mut Context<DocumentView>) {
        let Watching::On { check, .. } = &mut self.state else {
            return;
        };
        // 数だけ（どの行か・行の中身は書かない）
        log::debug!(
            "records.checked problems={} wrong_length={} unencodable={} ms={}",
            result.problems(),
            result.wrong_length,
            result.unencodable,
            elapsed.as_millis()
        );
        *check = Some(result);
        // ステータスバーを描き直す
        cx.notify();
    }

    /// 形の合わない行の数（見張っていない・まだ確かめていなければ `None`）
    #[cfg(test)]
    pub(super) fn problems(&self) -> Option<usize> {
        match &self.state {
            Watching::On {
                check: Some(check), ..
            } => Some(check.problems()),
            _ => None,
        }
    }

    /// `cursor` の項目の案内（見張っていなければ `None`）。読むのはカーソルの行だけ
    pub(super) fn readout(&self, cursor: usize, cx: &App) -> Option<RecordReadout> {
        let Watching::On { language, .. } = &self.state else {
            return None;
        };
        let layout = language.records()?;
        Some(readout(
            layout,
            &RopeText(self.editor.read(cx).text()),
            cursor,
        ))
    }

    /// レコードのバー（見張っていなければ `None`）。`cursor` は描いているカーソル
    pub(super) fn render_bar(&self, cursor: usize, cx: &App) -> Option<AnyElement> {
        let readout = self.readout(cursor, cx)?;
        #[cfg(test)]
        self.drawn_cursor.set(Some(cursor));
        let text = BarText::of(&readout, crate::i18n::language());
        let theme = cx.theme();
        let color = |warns: bool| -> Hsla {
            if warns {
                theme.warning
            } else {
                theme.muted_foreground
            }
        };
        // 幅が足りなければ、左を折り返さずに切り詰める（右は縮めない）
        let bar = h_flex()
            .id(BAR_ID)
            .h(px(24.))
            .flex_none()
            .px_3()
            .gap_4()
            .justify_between()
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .id(READOUT_ID)
                    .min_w_0()
                    .truncate()
                    .text_color(color(text.left_warns))
                    .child(text.left)
                    .test_support(),
            )
            .child(
                div()
                    .id(LENGTH_ID)
                    .flex_none()
                    .text_color(color(text.right_warns))
                    .child(text.right)
                    .test_support(),
            )
            .test_support();
        Some(bar.into_any_element())
    }

    /// 最後にバーを描いたときのカーソル
    #[cfg(test)]
    pub(super) fn drawn_cursor(&self) -> Option<usize> {
        self.drawn_cursor.get()
    }

    /// ステータスバーの項目の文と、注意の色にするか（見張っていなければ `None`）
    pub(super) fn status(&self, document: &Document) -> Option<(String, bool)> {
        let Watching::On {
            language, check, ..
        } = &self.state
        else {
            return None;
        };
        Some(status_text(
            language.records()?,
            check.as_ref(),
            document.encoding(),
            document.line_ending_status(),
            crate::i18n::language(),
        ))
    }

    /// ステータスバーのレコードの長さの項目（見張っていなければ `None`）。押しても何も起きない（ボタンにしない）
    pub(super) fn render_status(&self, document: &Document, cx: &App) -> Option<AnyElement> {
        let (text, warns) = self.status(document)?;
        let Watching::On { language, .. } = &self.state else {
            return None;
        };
        let tooltip = length_tooltip(language.records()?.unit(), crate::i18n::language());
        let warning = cx.theme().warning;
        let item = div()
            .id(STATUS_ID)
            .flex_none()
            .when(warns, |this| this.text_color(warning))
            .child(text)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .test_support();
        Some(item.into_any_element())
    }
}

/// ステータスバーの項目の文と、注意の色にするか。いつもレコードの長さ（`width`）を出し、形の合わない行があれば
/// その数を、定義の文字コード・改行コードと文書のものが違えば、定義のほうを添える（どれかを添えたら注意の色）。
/// `UTF-8` と `UTF-8 (BOM)` は違う文字コードとして比べる（受け取る側は BOM で失敗しうる）
fn status_text(
    layout: &RecordLayout,
    check: Option<&LengthCheck>,
    encoding: TextEncoding,
    line_ending: LineEndingStatus,
    language: UiLanguage,
) -> (String, bool) {
    let render = |message: Message| message.render(language);
    let mut notes = Vec::new();
    if let Some(check) = check.filter(|check| check.problems() > 0) {
        notes.push(render(zz_core::message!("lines off: {}", check.problems())));
    }
    if let Some(expected) = layout.encoding().filter(|expected| *expected != encoding) {
        notes.push(render(zz_core::message!(
            "expects {}",
            expected.display_name()
        )));
    }
    if let Some(expected) = layout
        .line_ending()
        .filter(|expected| line_ending != LineEndingStatus::Uniform(*expected))
    {
        notes.push(render(zz_core::message!(
            "expects {}",
            expected.display_name()
        )));
    }
    let warns = !notes.is_empty();
    let text = notes
        .into_iter()
        .fold(layout.width().to_string(), |text, note| {
            render(zz_core::message!("{} · {}", text, note))
        });
    (text, warns)
}

/// ステータスバーの項目のツールチップ（`width` を何で数えるか）
fn length_tooltip(unit: ColumnUnit, language: UiLanguage) -> String {
    match unit {
        ColumnUnit::Byte(encoding) => {
            zz_core::message!("Record length in bytes ({})", encoding.display_name())
                .render(language)
        }
        ColumnUnit::Char(_) => Message::new("Record length in characters").render(language),
    }
}

/// バーに出す文（左: 項目の案内、右: 桁と行の長さ）と、どちらを注意の色にするか
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct BarText {
    left: String,
    right: String,
    left_warns: bool,
    right_warns: bool,
}

impl BarText {
    /// 案内を `language` の文にする。右は桁を数えられた行だけに出し（種類の分からない行にも出す）、行の長さが
    /// `width` と違えば注意の色にする。左は、知らない値・`format` に合わない値・種類の分からない行・桁を数えられない
    /// 行・長すぎる行を注意の色にする
    fn of(readout: &RecordReadout, language: UiLanguage) -> Self {
        let render = |message: Message| message.render(language);
        match readout {
            RecordReadout::Outside => Self::default(),
            RecordReadout::TooLong => Self {
                left: render(Message::new("Line too long to read as a record")),
                left_warns: true,
                ..Self::default()
            },
            RecordReadout::Unencodable {
                character,
                encoding,
            } => Self {
                left: render(zz_core::message!(
                    "Cannot count columns: {} is not in {}",
                    character,
                    encoding.display_name()
                )),
                left_warns: true,
                ..Self::default()
            },
            RecordReadout::Line(line) => {
                let (left, left_warns) = place_text(&line.place, language);
                Self {
                    left,
                    right: render(zz_core::message!(
                        "col {} · length {} / {}",
                        line.column,
                        line.length,
                        line.width
                    )),
                    left_warns,
                    right_warns: line.length != line.width,
                }
            }
        }
    }
}

/// 行の上のどこにいるかの文と、注意の色にするか
fn place_text(place: &ReadoutPlace, language: UiLanguage) -> (String, bool) {
    let render = |message: Message| message.render(language);
    match place {
        ReadoutPlace::UnknownKind => (render(Message::new("Unknown record kind")), true),
        ReadoutPlace::PastEnd { kind } => {
            (render(zz_core::message!("{} › End of record", kind)), false)
        }
        ReadoutPlace::Unnamed { kind, columns } => (render(unnamed_message(kind, *columns)), false),
        ReadoutPlace::Field {
            kind,
            name,
            columns,
            value,
        } => {
            let (value, warns) = value_text(value, language);
            (render(field_message(kind, name, *columns)) + &value, warns)
        }
    }
}

/// 項目の種類・名前・桁（1 桁の項目は桁を 1 つだけ）
fn field_message(kind: &str, name: &str, columns: ColumnSpan) -> Message {
    if columns.len() == 1 {
        zz_core::message!("{} › {} · col {} (1)", kind, name, columns.at())
    } else {
        zz_core::message!(
            "{} › {} · cols {}–{} ({})",
            kind,
            name,
            columns.at(),
            columns.last(),
            columns.len()
        )
    }
}

/// 名前のない所の種類と桁
fn unnamed_message(kind: &str, columns: ColumnSpan) -> Message {
    if columns.len() == 1 {
        zz_core::message!("{} › (unnamed) · col {} (1)", kind, columns.at())
    } else {
        zz_core::message!(
            "{} › (unnamed) · cols {}–{} ({})",
            kind,
            columns.at(),
            columns.last(),
            columns.len()
        )
    }
}

/// 項目の値の文（項目の案内のあとに続ける。出さないなら空）と、注意の色にするか
fn value_text(value: &ReadoutValue, language: UiLanguage) -> (String, bool) {
    let render = |message: Message| message.render(language);
    match value {
        ReadoutValue::None => (String::new(), false),
        ReadoutValue::Known { text, meaning } => (
            render(zz_core::message!(" · {} = {}", text, meaning)),
            false,
        ),
        ReadoutValue::Unknown { text } => (
            render(zz_core::message!(" · {} = unknown value", text)),
            true,
        ),
        ReadoutValue::Read { text, reading } => (
            render(zz_core::message!(
                " · {} = {}",
                text,
                reading_text(reading, language)
            )),
            false,
        ),
        ReadoutValue::Invalid { text, format } => (
            render(zz_core::message!(" · {} is not {}", text, format.name())),
            true,
        ),
    }
}

/// 読める形の文。`YDDD` は年が決まらないので、うるう年で月日が変わる日（60 日目から）は両方を出し、うるう年にしか
/// ない 366 日目はそう添える
fn reading_text(reading: &FieldReading, language: UiLanguage) -> String {
    let month_day = |(month, day): (u8, u8)| FieldReading::MonthDay { month, day }.to_string();
    match reading {
        FieldReading::YearDay {
            common: Some(common),
            leap,
            ..
        } if common != leap => zz_core::message!(
            "{} ({} in a leap year)",
            month_day(*common),
            month_day(*leap)
        )
        .render(language),
        FieldReading::YearDay {
            common: None, leap, ..
        } => zz_core::message!("{} (leap years only)", month_day(*leap)).render(language),
        reading => reading.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use zz_core::app::records::LineReadout;
    use zz_core::encoding::{DefaultLineEndings, LineEnding};
    use zz_core::records::FieldFormat;
    use zz_core::syntax::LanguageDefinition;

    use super::*;

    fn span(at: usize, len: usize) -> ColumnSpan {
        ColumnSpan::new(at, len).unwrap()
    }

    /// 長さ `length`・幅 40 の行の `column` 桁目の案内
    fn line(column: usize, length: usize, place: ReadoutPlace) -> RecordReadout {
        RecordReadout::Line(LineReadout {
            column,
            length,
            width: 40,
            place,
        })
    }

    fn field(name: &str, columns: ColumnSpan, value: ReadoutValue) -> ReadoutPlace {
        ReadoutPlace::Field {
            kind: "Detail".to_string(),
            name: name.to_string(),
            columns,
            value,
        }
    }

    /// 英語と日本語のバーの文
    fn shown(readout: &RecordReadout) -> [BarText; 2] {
        [
            BarText::of(readout, UiLanguage::En),
            BarText::of(readout, UiLanguage::Ja),
        ]
    }

    /// 英語と日本語の左の文と、左が注意の色か（言語で変わらないことも確かめる）
    fn left(readout: &RecordReadout) -> (String, String, bool) {
        let [en, ja] = shown(readout);
        assert_eq!(en.left_warns, ja.left_warns);
        (en.left, ja.left, en.left_warns)
    }

    fn texts(en: &str, ja: &str, warns: bool) -> (String, String, bool) {
        (en.to_string(), ja.to_string(), warns)
    }

    /// 項目の値の文（英語・日本語・注意の色か）
    fn value(value: ReadoutValue) -> (String, String, bool) {
        left(&line(19, 40, field("Amount", span(19, 12), value)))
    }

    #[test]
    fn fields_show_kind_name_and_columns() {
        assert_eq!(
            left(&line(
                20,
                40,
                field("Amount", span(19, 12), ReadoutValue::None)
            )),
            texts(
                "Detail › Amount · cols 19–30 (12)",
                "Detail › Amount · 19–30 桁（12）",
                false
            )
        );
        // 1 桁の項目は、桁を 1 つだけ
        assert_eq!(
            left(&line(3, 40, field("Type", span(3, 1), ReadoutValue::None))),
            texts(
                "Detail › Type · col 3 (1)",
                "Detail › Type · 3 桁（1）",
                false
            )
        );
        let unnamed = |columns| ReadoutPlace::Unnamed {
            kind: "Detail".to_string(),
            columns,
        };
        assert_eq!(
            left(&line(13, 40, unnamed(span(12, 7)))),
            texts(
                "Detail › (unnamed) · cols 12–18 (7)",
                "Detail › （名前のない所）· 12–18 桁（7）",
                false
            )
        );
        assert_eq!(
            left(&line(4, 40, unnamed(span(4, 1)))),
            texts(
                "Detail › (unnamed) · col 4 (1)",
                "Detail › （名前のない所）· 4 桁（1）",
                false
            )
        );
        let past_end = ReadoutPlace::PastEnd {
            kind: "Detail".to_string(),
        };
        assert_eq!(
            left(&line(41, 40, past_end)),
            texts("Detail › End of record", "Detail › 行の終わり", false)
        );
    }

    #[test]
    fn values_follow_the_field() {
        assert_eq!(
            value(ReadoutValue::Known {
                text: "A".to_string(),
                meaning: "Add".to_string(),
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · A = Add",
                "Detail › Amount · 19–30 桁（12）· A = Add",
                false
            )
        );
        assert_eq!(
            value(ReadoutValue::Unknown {
                text: "X".to_string(),
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · X = unknown value",
                "Detail › Amount · 19–30 桁（12）· X = 知らない値",
                true
            )
        );
        assert_eq!(
            value(ReadoutValue::Read {
                text: "000000012345".to_string(),
                reading: FieldReading::Decimal("123.45".to_string()),
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · 000000012345 = 123.45",
                "Detail › Amount · 19–30 桁（12）· 000000012345 = 123.45",
                false
            )
        );
        assert_eq!(
            value(ReadoutValue::Invalid {
                text: "1307".to_string(),
                format: FieldFormat::Mmdd,
            }),
            texts(
                "Detail › Amount · cols 19–30 (12) · 1307 is not MMDD",
                "Detail › Amount · 19–30 桁（12）· 1307 は MMDD でない",
                true
            )
        );
    }

    /// `YDDD` は、うるう年で月日が変わる日だけ両方を出し、366 日目はうるう年にしかないと添える
    #[test]
    fn year_days_show_the_leap_year_only_when_it_differs() {
        let year_day = |common, leap| {
            let (en, ja, _) = value(ReadoutValue::Read {
                text: "6341".to_string(),
                reading: FieldReading::YearDay {
                    year_digit: 6,
                    common,
                    leap,
                },
            });
            let tail = |text: String| text.split(" = ").nth(1).unwrap_or_default().to_string();
            (tail(en), tail(ja))
        };
        assert_eq!(
            year_day(Some((12, 7)), (12, 6)),
            (
                "12/07 (12/06 in a leap year)".to_string(),
                "12/07（うるう年は 12/06）".to_string()
            )
        );
        assert_eq!(
            year_day(Some((2, 28)), (2, 28)),
            ("02/28".to_string(), "02/28".to_string())
        );
        assert_eq!(
            year_day(None, (12, 31)),
            (
                "12/31 (leap years only)".to_string(),
                "12/31（うるう年だけ）".to_string()
            )
        );
    }

    #[test]
    fn the_right_side_shows_the_column_and_length() {
        let [en, ja] = shown(&line(19, 40, ReadoutPlace::UnknownKind));
        assert_eq!(
            (en.right.as_str(), ja.right.as_str()),
            ("col 19 · length 40 / 40", "19 桁目 · 長さ 40 / 40")
        );
        assert!(!en.right_warns);
        // 長さが width と違えば注意の色
        for length in [39, 41] {
            let [en, ja] = shown(&line(19, length, ReadoutPlace::UnknownKind));
            assert!(en.right_warns && ja.right_warns, "{length}");
        }
    }

    /// 種類の分からない行も、右（桁と長さ）は出す。桁を数えられない行・長すぎる行・レコードでない行は、右を出さない
    #[test]
    fn lines_without_fields() {
        let unknown = line(5, 40, ReadoutPlace::UnknownKind);
        assert_eq!(
            left(&unknown),
            texts("Unknown record kind", "知らない種類の行", true)
        );
        assert_eq!(shown(&unknown)[0].right, "col 5 · length 40 / 40");
        let unencodable = RecordReadout::Unencodable {
            character: 'é',
            encoding: TextEncoding::ShiftJis,
        };
        assert_eq!(
            left(&unencodable),
            texts(
                "Cannot count columns: é is not in Shift_JIS",
                "桁を数えられない: é は Shift_JIS にない",
                true
            )
        );
        assert_eq!(
            left(&RecordReadout::TooLong),
            texts(
                "Line too long to read as a record",
                "行が長すぎて、レコードとして読めない",
                true
            )
        );
        for readout in [unencodable, RecordReadout::TooLong] {
            assert!(shown(&readout).iter().all(|text| text.right.is_empty()));
        }
        assert_eq!(
            shown(&RecordReadout::Outside),
            [BarText::default(), BarText::default()]
        );
    }

    /// 作り話の定義（幅 40。`rest` に文字コード・改行コード・数え方を書く）のレイアウト
    fn layout(rest: &str) -> RecordLayout {
        let definition = format!("name = \"Sample\"\n[records]\nwidth = 40\n{rest}");
        LanguageDefinition::parse(&definition)
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }

    /// 文字コードが `Shift_JIS` で、改行コードが CRLF の定義
    fn shift_jis_crlf() -> RecordLayout {
        layout("encoding = \"Shift_JIS\"\nline_ending = \"CRLF\"\n")
    }

    fn problems(wrong_length: usize, unencodable: usize) -> LengthCheck {
        LengthCheck {
            marks: Vec::new(),
            wrong_length,
            unencodable,
        }
    }

    /// 英語と日本語のステータスバーの文と、注意の色か（言語で変わらないことも確かめる）
    fn status(
        layout: &RecordLayout,
        check: Option<&LengthCheck>,
        encoding: TextEncoding,
        line_ending: LineEndingStatus,
    ) -> (String, String, bool) {
        let (en, warns) = status_text(layout, check, encoding, line_ending, UiLanguage::En);
        let (ja, ja_warns) = status_text(layout, check, encoding, line_ending, UiLanguage::Ja);
        assert_eq!(warns, ja_warns);
        (en, ja, warns)
    }

    const CRLF: LineEndingStatus = LineEndingStatus::Uniform(LineEnding::Crlf);

    /// そろっていれば長さだけ。まだ確かめていなくても長さは出す
    #[test]
    fn the_status_shows_the_record_length() {
        let layout = shift_jis_crlf();
        let fits = problems(0, 0);
        for check in [Some(&fits), None] {
            assert_eq!(
                status(&layout, check, TextEncoding::ShiftJis, CRLF),
                texts("40", "40", false)
            );
        }
    }

    #[test]
    fn the_status_counts_lines_that_do_not_fit() {
        assert_eq!(
            status(
                &shift_jis_crlf(),
                Some(&problems(2, 1)),
                TextEncoding::ShiftJis,
                CRLF
            ),
            texts("40 · lines off: 3", "40・合わない行: 3", true)
        );
    }

    /// 定義と違う文字コード・改行コードは、定義のほうを添える。混在と、CSV のようにセルの中だけ違うのも、そろって
    /// いないとみなす
    #[test]
    fn the_status_names_what_the_definition_expects() {
        let layout = shift_jis_crlf();
        assert_eq!(
            status(&layout, None, TextEncoding::Utf8, CRLF),
            texts("40 · expects Shift_JIS", "40・Shift_JIS のはず", true)
        );
        let crlf = |line| DefaultLineEndings {
            line,
            in_cell: LineEnding::Crlf,
        };
        for line_ending in [
            LineEndingStatus::Uniform(LineEnding::Lf),
            LineEndingStatus::Mixed(LineEnding::Crlf),
            LineEndingStatus::Split(crlf(LineEnding::Lf)),
        ] {
            assert_eq!(
                status(&layout, None, TextEncoding::ShiftJis, line_ending),
                texts("40 · expects CRLF", "40・CRLF のはず", true),
                "{line_ending:?}"
            );
        }
        assert_eq!(
            status(
                &layout,
                Some(&problems(1, 0)),
                TextEncoding::EucJp,
                LineEndingStatus::Uniform(LineEnding::Lf)
            ),
            texts(
                "40 · lines off: 1 · expects Shift_JIS · expects CRLF",
                "40・合わない行: 1・Shift_JIS のはず・CRLF のはず",
                true
            )
        );
    }

    /// UTF-8 と UTF-8 (BOM) は違う文字コード。定義に書いていなければ比べない
    #[test]
    fn the_status_tells_the_byte_order_mark_apart() {
        let utf8 = layout("encoding = \"UTF-8\"\n");
        let lf = LineEndingStatus::Uniform(LineEnding::Lf);
        assert_eq!(
            status(&utf8, None, TextEncoding::Utf8Bom, lf),
            texts("40 · expects UTF-8", "40・UTF-8 のはず", true)
        );
        let chars = layout("unit = \"char\"\n");
        assert_eq!(
            status(&chars, None, TextEncoding::Utf16Le, CRLF),
            texts("40", "40", false)
        );
    }

    #[test]
    fn the_tooltip_says_what_the_length_counts() {
        let tooltip = |unit| {
            (
                length_tooltip(unit, UiLanguage::En),
                length_tooltip(unit, UiLanguage::Ja),
            )
        };
        assert_eq!(
            tooltip(ColumnUnit::Byte(TextEncoding::ShiftJis)),
            (
                "Record length in bytes (Shift_JIS)".to_string(),
                "レコードの長さ（Shift_JIS でのバイト数）".to_string()
            )
        );
        assert_eq!(
            tooltip(ColumnUnit::Char(None)),
            (
                "Record length in characters".to_string(),
                "レコードの長さ（文字数）".to_string()
            )
        );
    }
}
