//! 固定長のレコードの項目の入力欄（`<Leader>e`・パレットの `Edit Record Field`）。
//!
//! カーソルの項目の値を、桁を保って直す。開いている間は、本文の下の案内バーがそのまま入力欄になる（左に
//! 「種類 › 項目 · 桁」、まん中に入力欄、右に入るかどうかと残りの桁）。Enter で確定し、Esc（`Ctrl-[`）か
//! フォーカスが外れたら何も変えずに閉じる。
//!
//! 開けるか・確定で本文の何をどう置き換えるか・いつ閉じるかは Core の状態機械（[`FieldEdit`]）が決める。ここは
//! 入力欄を持ち、起きたこと（Enter・フォーカスが外れた）をタブの画面に渡して、バーの中身を描くだけ。返った依頼
//! （[`FieldEditEffect`]）を当てるのはタブの画面の解釈器（`DocumentView::send_field_edit`）で、知らせとログの文は
//! ここの関数（[`notice_message`]・[`refusal_reason`]・[`close_reason`]）で作る。
//!
//! - 項目に入らない値（長すぎる・定義の文字コードで書けない字がある）も打てる。確定できないだけ（Enter を押しても
//!   本文は変わらず、開いたまま）。入るかどうかは、打つたびにバーの右に出す（[`room_text`]）
//! - 入力欄の値と、項目・種類の名前は利用者のものなので、ログ・題・セッションに出さない（ログは決まった語だけ）。
//!   閉じたら入力欄を空にし（元に戻す履歴も消える）、値をどこにも残さない
//! - 項目を伏せているタブの伏せる項目では、入力欄を伏せ字にし（上流の `set_masked`。コピー・切り取りも上流が断る）、
//!   右の文に書けない字を出さない。伏せたまま打って確定できる。左の種類・項目・桁と、右の残りの桁は出す

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement as _, ParentElement, Styled, Subscription, TestSupportExt as _, Window, div,
};
use zz_core::app::field_edit::{
    EditRefusal, FieldEdit, FieldEditEffect, FieldEditEvent, FieldEditNotice, FieldRoom,
};
use zz_core::encoding::CodeWidths;
use zz_core::i18n::{Message, UiLanguage};
use zz_core::records::RecordLayout;
use zz_core::syntax::Language;
use zz_core::text::TextSource;

use super::records::field_message;
use super::{Body, DocumentView};
use crate::actions::{CancelRecordFieldEdit, RECORD_FIELD_CONTEXT};
use crate::registry::OnCommand as _;

/// バーの左（項目の種類・名前・桁）。テストと場面が探す名前
pub(super) const NAME_ID: &str = "field-edit-name";
/// バーのまん中（入力欄）
pub(super) const INPUT_ID: &str = "field-edit-input";
/// バーの右（入るかどうかと残りの桁）
pub(super) const ROOM_ID: &str = "field-edit-room";

/// 項目の入力欄
pub(super) struct FieldEditView {
    machine: FieldEdit,
    input: Entity<InputState>,
    /// 開いたときの言語（定義を読み直した・言語を替えたかを見る。閉じていれば `None`）
    language: Option<Language>,
    /// 入力欄を伏せ字にしているか（[`Self::sync_masking`] で入力欄に設定した値）
    masked: bool,
    /// 入力欄の知らせ（Enter・フォーカスが外れた・中身が変わった）の購読
    _subscription: Subscription,
}

impl FieldEditView {
    /// 入力欄を作り、その知らせをタブの画面へ渡す購読を持つ（Vim のコマンドラインの入力欄と同じ作り方）
    pub(super) fn new(window: &mut Window, cx: &mut Context<DocumentView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let value = input.read(cx).value();
                    this.send_field_edit(
                        FieldEditEvent::Submitted(value.as_str().into()),
                        window,
                        cx,
                    );
                }
                // 閉じていれば何も起きない（確定して本文へフォーカスを戻したときも、ここへ来る）
                // ウインドウがほかのアプリの後ろへ回ったときも、フォーカスが外れたと届く。そのときは閉じない
                // （戻ればフォーカスは入力欄に戻り、打ちかけの値のまま続けられる）
                InputEvent::Blur if !window.is_window_active() => {}
                InputEvent::Blur => this.send_field_edit(FieldEditEvent::Cancelled, window, cx),
                // 右の残りの桁を描き直す
                InputEvent::Change => cx.notify(),
                InputEvent::Focus => {}
            },
        );
        Self {
            machine: FieldEdit::default(),
            input,
            language: None,
            masked: false,
            _subscription: subscription,
        }
    }

    /// 開いているか
    pub(super) const fn is_open(&self) -> bool {
        self.machine.open().is_some()
    }

    /// 状態機械に起きたことを渡す（`layout` は今のレコードの形。本文がテキストでなければ `None`）。開いていれば、
    /// 開いたときの言語を覚える。
    ///
    /// この構造体は文書を持たないので、ファイルの符号の表（`codes`）は呼び元のタブの画面から受け取る
    /// （`DocumentView::send_field_edit` が `Document::code_widths` を渡す）
    pub(super) fn handle(
        &mut self,
        event: FieldEditEvent<'_>,
        language: &Language,
        layout: Option<&RecordLayout>,
        text: &impl TextSource,
        codes: &CodeWidths,
    ) -> Vec<FieldEditEffect> {
        let effects = self.machine.handle(event, layout, text, codes);
        if !self.is_open() {
            self.language = None;
        } else if self.language.is_none() {
            self.language = Some(language.clone());
        }
        effects
    }

    /// 開いているのに、言語の定義が開いたときと違う（読み直した・替えた）か、本文がテキストでなくなったか
    pub(super) fn left_behind(&self, language: &Language, body: &Body) -> bool {
        self.language
            .as_ref()
            .is_some_and(|opened| !opened.same_definition(language) || !matches!(body, Body::Text))
    }

    /// 入力欄に `value` を入れてフォーカスを置く（カーソルは終わり）。入れたあとの値が `value` と違えば（入力欄が
    /// 字を落とした）`false`
    pub(super) fn show(&self, value: &str, window: &mut Window, cx: &mut App) -> bool {
        self.input.update(cx, |input, cx| {
            input.set_value(value.to_string(), window, cx);
            input.focus(window, cx);
        });
        self.input.read(cx).value() == value
    }

    /// 入力欄を伏せ字にするかを、開いている項目と今の伏せ方に合わせる。`masks` は項目を伏せているタブのレコードの形
    /// （見せている間・伏せる項目のない定義なら `None`）。閉じていれば伏せ字にしない
    pub(super) fn sync_masking(
        &mut self,
        masks: Option<&RecordLayout>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let masked = self
            .machine
            .open()
            .zip(masks)
            .is_some_and(|(open, layout)| open.is_masked(layout));
        if masked != self.masked {
            self.masked = masked;
            self.input
                .update(cx, |input, cx| input.set_masked(masked, window, cx));
            log::debug!("records.field_edit_masked on={masked}");
        }
    }

    /// 入力欄にフォーカスを置き直す（開いたまま、ほかのコマンドから戻ってきたとき）
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 入力欄を空にする（閉じたとき。値も元に戻す履歴も残さない）
    pub(super) fn clear(&self, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.set_value(String::new(), window, cx));
    }

    /// 入力欄にフォーカスがあるか
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    /// 入力欄がフォーカスを持って変換中か（日本語入力などで確定前の文字がある）
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        self.has_focus(window, cx) && self.input.read(cx).is_composing()
    }

    /// 開いていれば、案内バーの中身（左に項目、まん中に入力欄、右に入るかどうか。入れ物は案内バーが描く）。`layout` は今のレコードの形、
    /// `codes` はファイルの符号の表
    pub(super) fn render_bar(
        &self,
        layout: Option<&RecordLayout>,
        codes: &CodeWidths,
        cx: &Context<DocumentView>,
    ) -> Option<AnyElement> {
        let BarText { name, room, warns } = self.bar_text(layout, codes, cx)?;
        let theme = cx.theme();
        let bar = h_flex()
            .key_context(RECORD_FIELD_CONTEXT)
            .flex_1()
            .min_w_0()
            .gap_3()
            .on_command(cx.listener(|this, _: &CancelRecordFieldEdit, window, cx| {
                this.send_field_edit(FieldEditEvent::Cancelled, window, cx);
            }))
            .child(div().id(NAME_ID).flex_none().child(name).test_support())
            .child(
                div()
                    .id(INPUT_ID)
                    .flex_1()
                    .min_w_0()
                    .text_color(theme.foreground)
                    .child(Input::new(&self.input).xsmall().w_full())
                    .test_support(),
            )
            .child(
                div()
                    .id(ROOM_ID)
                    .flex_none()
                    .when(warns, |this| this.text_color(theme.warning))
                    .child(room)
                    .test_support(),
            );
        Some(bar.into_any_element())
    }

    /// 開いていれば、バーの左と右に出す文（今の言語）。右は入力欄の値が入るか（`layout` に項目が見つからなければ空）。
    /// 桁は `codes`（ファイルの符号の表）で数える
    pub(super) fn bar_text(
        &self,
        layout: Option<&RecordLayout>,
        codes: &CodeWidths,
        cx: &App,
    ) -> Option<BarText> {
        let open = self.machine.open()?;
        let language = crate::i18n::language();
        let name = field_message(open.kind(), open.name(), open.columns()).render(language);
        let (room, warns) = layout
            .and_then(|layout| {
                self.machine
                    .room(layout, &self.input.read(cx).value(), codes)
            })
            .map_or_else(Default::default, |room| {
                room_text(room, self.masked, language)
            });
        Some(BarText { name, room, warns })
    }

    /// 入力欄の値が、開いている項目に入るか（テストが読む）
    #[cfg(test)]
    pub(super) fn room(
        &self,
        layout: &RecordLayout,
        codes: &CodeWidths,
        cx: &App,
    ) -> Option<FieldRoom> {
        self.machine
            .room(layout, &self.input.read(cx).value(), codes)
    }

    /// 入力欄の値（テストが読む）
    #[cfg(test)]
    pub(super) fn value(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// 入力欄を伏せ字にしているか（テストが読む。上流の入力欄の値）
    #[cfg(test)]
    pub(super) fn is_masked(&self, cx: &App) -> bool {
        self.input.read(cx).presentation().is_masked()
    }

    /// 入力欄（テストと場面が日本語入力の確定前の文字を入れる）
    #[cfg(any(test, feature = "scene-player"))]
    pub(super) const fn input(&self) -> &Entity<InputState> {
        &self.input
    }
}

/// 入力欄を開いている間のバーの文
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BarText {
    /// 左: 項目の種類・名前・桁
    pub(super) name: String,
    /// 右: 入るかどうか（[`room_text`]）
    pub(super) room: String,
    /// 右を注意の色にするか
    pub(super) warns: bool,
}

/// バーの右に出す、入力欄の値が項目に入るかの文と、注意の色にするか（入って確定できるときだけ、ふつうの色）。
/// `masked`（入力欄を伏せ字にしている）なら、書けない字を出さない
fn room_text(room: FieldRoom, masked: bool, language: UiLanguage) -> (String, bool) {
    let render = |message: Message| message.render(language);
    match room {
        FieldRoom::Fits { rest } => (render(zz_core::message!("{} left", rest)), false),
        FieldRoom::PadDoesNotFit { rest, pad_width } => (
            render(zz_core::message!(
                "{} left, but the pad takes {}",
                rest,
                pad_width
            )),
            true,
        ),
        FieldRoom::TooLong { over } => (render(zz_core::message!("{} over", over)), true),
        FieldRoom::Unencodable { encoding, .. } if masked => (
            render(zz_core::message!(
                "A character is not in {}",
                encoding.display_name()
            )),
            true,
        ),
        FieldRoom::Unencodable {
            character,
            encoding,
        } => (
            render(zz_core::message!(
                "{} is not in {}",
                character,
                encoding.display_name()
            )),
            true,
        ),
        FieldRoom::LineBreak => (
            render(Message::new("A line break does not fit in a field")),
            true,
        ),
    }
}

/// 知らせの文（名前も値も入れない。入らなかった字は知らせでなくバーに出す）
pub(super) fn notice_message(notice: FieldEditNotice) -> Message {
    match notice {
        FieldEditNotice::NotRecords => Message::new("Not a fixed-width records tab"),
        FieldEditNotice::ClosedByChange => Message::new("Field edit cancelled: the text changed"),
        FieldEditNotice::Refused(refusal) => match refusal {
            EditRefusal::NotOnField => Message::new("No field here"),
            EditRefusal::UnknownKind => Message::new("Unknown record kind"),
            EditRefusal::LineTooLong => Message::new("Line too long to read as a record"),
            EditRefusal::LineUnencodable { encoding } => zz_core::message!(
                "Cannot edit the field: the line has a character that is not in {}",
                encoding.display_name()
            ),
            EditRefusal::LineTooShort => {
                Message::new("Cannot edit the field: the line is too short")
            }
            EditRefusal::CharAcrossEdge => {
                Message::new("Cannot edit the field: a character crosses its edge")
            }
            EditRefusal::ControlCharacter => {
                Message::new("Cannot edit the field here: it has a control character")
            }
        },
    }
}

/// 開けなかったわけの、ログに書く決まった語（開けなかった知らせでなければ `None`）
pub(super) const fn refusal_reason(notice: FieldEditNotice) -> Option<&'static str> {
    let reason = match notice {
        FieldEditNotice::ClosedByChange => return None,
        FieldEditNotice::NotRecords => "not_records",
        FieldEditNotice::Refused(refusal) => match refusal {
            EditRefusal::NotOnField => "not_on_field",
            EditRefusal::UnknownKind => "unknown_kind",
            EditRefusal::LineTooLong => "line_too_long",
            EditRefusal::LineUnencodable { .. } => "line_unencodable",
            EditRefusal::LineTooShort => "line_too_short",
            EditRefusal::CharAcrossEdge => "char_across_edge",
            EditRefusal::ControlCharacter => "control_character",
        },
    };
    Some(reason)
}

/// 入力欄を閉じたわけの、ログに書く決まった語（`event` を渡して `effects` が返ったとき）。確定しようとして項目を
/// 引き直せなかったときは、本文が変わったので閉じた
pub(super) fn close_reason(event: FieldEditEvent<'_>, effects: &[FieldEditEffect]) -> &'static str {
    let changed = effects.contains(&FieldEditEffect::Notify(FieldEditNotice::ClosedByChange));
    match event {
        _ if changed => "text_changed",
        FieldEditEvent::Submitted(_) => "submitted",
        FieldEditEvent::Cancelled => "cancelled",
        FieldEditEvent::TextChanged => "text_changed",
        FieldEditEvent::LayoutChanged => "layout_changed",
        // 開くときには閉じない
        FieldEditEvent::Open { .. } => "opened",
    }
}

#[cfg(test)]
mod tests {
    use zz_core::encoding::TextEncoding;
    use zz_core::user_text::UserText;

    use super::*;

    fn texts(room: FieldRoom) -> [(String, bool); 2] {
        [
            room_text(room, false, UiLanguage::En),
            room_text(room, false, UiLanguage::Ja),
        ]
    }

    /// 入るときだけふつうの色。ほかは注意の色で、わけを英語と日本語で出す
    #[test]
    fn room_text_says_whether_the_value_fits() {
        let cases: [(FieldRoom, &str, &str, bool); 6] = [
            (FieldRoom::Fits { rest: 3 }, "3 left", "残り 3", false),
            (FieldRoom::Fits { rest: 0 }, "0 left", "残り 0", false),
            (
                FieldRoom::PadDoesNotFit {
                    rest: 3,
                    pad_width: 2,
                },
                "3 left, but the pad takes 2",
                "残り 3（埋める字は 2 桁）",
                true,
            ),
            (
                FieldRoom::TooLong { over: 2 },
                "2 over",
                "2 桁はみ出す",
                true,
            ),
            (
                FieldRoom::Unencodable {
                    character: '€',
                    encoding: TextEncoding::ShiftJis,
                },
                "€ is not in Shift_JIS",
                "€ は Shift_JIS にない",
                true,
            ),
            (
                FieldRoom::LineBreak,
                "A line break does not fit in a field",
                "改行は項目に入らない",
                true,
            ),
        ];
        for (room, english, japanese, warns) in cases {
            assert_eq!(
                texts(room),
                [(english.to_string(), warns), (japanese.to_string(), warns)],
                "{room:?}"
            );
        }
    }

    /// 伏せ字の入力欄では、書けない字を出さない。ほかの文（残りの桁など）は同じ
    #[test]
    fn a_masked_input_hides_the_unencodable_character() {
        let unencodable = FieldRoom::Unencodable {
            character: '€',
            encoding: TextEncoding::ShiftJis,
        };
        assert_eq!(
            room_text(unencodable, true, UiLanguage::En),
            ("A character is not in Shift_JIS".to_string(), true)
        );
        assert_eq!(
            room_text(unencodable, true, UiLanguage::Ja),
            ("Shift_JIS にない字がある".to_string(), true)
        );
        for room in [FieldRoom::Fits { rest: 3 }, FieldRoom::TooLong { over: 2 }] {
            assert_eq!(
                room_text(room, true, UiLanguage::En),
                room_text(room, false, UiLanguage::En)
            );
        }
    }

    /// 開けなかったわけはどれも、決まった語でログに書き、別々の文で知らせる。本文が変わって閉じたのは、開けなかった
    /// わけでない
    #[test]
    fn every_refusal_has_its_own_notice_and_log_word() {
        let notices = [
            FieldEditNotice::NotRecords,
            FieldEditNotice::Refused(EditRefusal::NotOnField),
            FieldEditNotice::Refused(EditRefusal::UnknownKind),
            FieldEditNotice::Refused(EditRefusal::LineTooLong),
            FieldEditNotice::Refused(EditRefusal::LineUnencodable {
                encoding: TextEncoding::ShiftJis,
            }),
            FieldEditNotice::Refused(EditRefusal::LineTooShort),
            FieldEditNotice::Refused(EditRefusal::CharAcrossEdge),
            FieldEditNotice::Refused(EditRefusal::ControlCharacter),
        ];
        let words: Vec<&str> = notices.iter().filter_map(|&n| refusal_reason(n)).collect();
        assert_eq!(
            words,
            [
                "not_records",
                "not_on_field",
                "unknown_kind",
                "line_too_long",
                "line_unencodable",
                "line_too_short",
                "char_across_edge",
                "control_character"
            ]
        );
        let mut shown: Vec<String> = notices
            .iter()
            .map(|&notice| notice_message(notice).render(UiLanguage::En))
            .collect();
        shown.sort();
        shown.dedup();
        assert_eq!(shown.len(), notices.len(), "{shown:?}");
        assert_eq!(refusal_reason(FieldEditNotice::ClosedByChange), None);
        assert_eq!(
            notice_message(FieldEditNotice::Refused(EditRefusal::LineUnencodable {
                encoding: TextEncoding::ShiftJis
            }))
            .render(UiLanguage::Ja),
            "項目を直せません: 行に Shift_JIS にない字があります"
        );
    }

    /// 閉じたわけは、渡したことから決まる。確定しても項目を引き直せなかったなら、本文が変わったので閉じた
    #[test]
    fn close_reason_follows_the_event() {
        let close = [FieldEditEffect::CloseInput];
        let lost = [
            FieldEditEffect::CloseInput,
            FieldEditEffect::Notify(FieldEditNotice::ClosedByChange),
        ];
        let submitted = FieldEditEvent::Submitted(UserText::new("12"));
        assert_eq!(close_reason(submitted, &close), "submitted");
        assert_eq!(close_reason(submitted, &lost), "text_changed");
        assert_eq!(close_reason(FieldEditEvent::Cancelled, &close), "cancelled");
        assert_eq!(
            close_reason(FieldEditEvent::TextChanged, &lost),
            "text_changed"
        );
        assert_eq!(
            close_reason(FieldEditEvent::LayoutChanged, &close),
            "layout_changed"
        );
    }
}
