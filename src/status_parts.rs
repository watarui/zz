//! ステータスバーの部品（テキストのタブが使う）: 左下のモード表示、その右に出す文字（打ちかけの
//! キー・マクロの記録・知らせ）、右側の切り替えのアイコンとメニュー（読み取り専用・折り返し・言語・改行コード・
//! 文字コード）と、数えた位置・選択の要約を覚えるもの（[`Memo`]）。
//!
//! メニューで選んだものは、付帯情報へのイベントにして、タブの画面の入口（[`SendDocument`]）に渡す。ファイルを
//! 開き直す項目（文字コードを指定して開き直す）は、タブの画面が [`Reopen::Offered`] を渡したときだけ並べる。

use std::cell::Cell;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
    rgb,
};
use zz_core::app::document::{Access, Document, DocumentEvent, LanguageChoice, LineEndingStatus};
use zz_core::config::{AppConfig, TabWidth};
use zz_core::encoding::{LineEnding, TextEncoding};
use zz_core::next::ModeKind;
use zz_core::next::{Toggle, VimOption};

use crate::actions::ToggleVim;
use crate::view_toggles::SendDocument;

/// 左下のモード表示（テストで位置を読む）
pub const MODE_BADGE_ID: &str = "mode";

/// 言語のメニューの高さの上限（言語が多いのでスクロールさせる）
const MENU_HEIGHT: f32 = 360.;

/// 最後に数えたものと、その結果を 1 つ覚える（位置の列・選択の要約。数える手間は行頭からの長さ・選択の広さに
/// 比例するので、描くたびには数え直さない）。何を数えたか（`K`）が同じなら、前の結果（`V`）を使う。
///
/// 描くとき（`&self`）に覚えさせるので `Cell` に入れる。取り出して戻すだけなので、借用の重なりで落ちることはない
pub struct Memo<K, V> {
    latest: Cell<Option<(K, V)>>,
    /// 数えた回数（テストで、描くたびに数え直していないことを確かめる）
    #[cfg(test)]
    counted: Cell<usize>,
}

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self {
            latest: Cell::new(None),
            #[cfg(test)]
            counted: Cell::new(0),
        }
    }
}

impl<K: PartialEq, V: Copy> Memo<K, V> {
    /// `key` の結果。前に数えたものと同じなら、数えずに前の結果を返す
    pub fn get(&self, key: K, count: impl FnOnce(&K) -> V) -> V {
        let (key, found) = self
            .latest
            .take()
            .filter(|(counted, _)| *counted == key)
            .unwrap_or_else(|| {
                #[cfg(test)]
                self.counted.set(self.counted.get() + 1);
                let found = count(&key);
                (key, found)
            });
        self.latest.set(Some((key, found)));
        found
    }

    /// 覚えを捨てる（テキストが変わった・変わったかもしれない）
    pub fn forget(&self) {
        self.latest.take();
    }

    /// 数えた回数
    #[cfg(test)]
    pub fn counted(&self) -> usize {
        self.counted.get()
    }
}

/// どのテキストのどこで行と列を数えたか（同じなら、行と列も同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountedAt {
    /// テキストの版
    pub generation: u64,
    /// テキストの長さ（版が上がる前にテキストが変わっていても、長さが違えば古い結果を使わない）
    pub len: usize,
    /// カーソルの位置（バイト）
    pub offset: usize,
    /// そのタブのタブの幅（`:set ts` で変わる）
    pub tab_width: TabWidth,
}

/// モード表示の右に出す文字: マクロを記録している間は、打ちかけのキー `pending` の前に出し（Vim の
/// 「recording @a」）、知らせ `message` はその後ろに続ける
pub fn status_text(pending: String, recording: Option<char>, message: Option<&str>) -> String {
    let pending = match recording {
        Some(register) => format!("Recording @{register} {pending}")
            .trim_end()
            .to_string(),
        None => pending,
    };
    match message {
        Some(message) if pending.is_empty() => message.to_string(),
        Some(message) => format!("{pending}  {message}"),
        None => pending,
    }
}

/// ステータスバー左のモード表示。押すと Vim を ON / OFF にする。Vim を使うとき（`mode` が `Some`）はモードの名前
/// （`NORMAL` など）、使わないときはキーボードのアイコンだけを控えめな色で出す（「VIM OFF」の文字や、Vim のモードの
/// 名前に見える文字は出さない）
pub fn mode_badge(mode: Option<ModeKind>, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let tooltip = if mode.is_some() {
        "Toggle Vim on / off"
    } else {
        "Vim is off (click to turn on)"
    };
    // ステータスバーの左下の角を、高さいっぱいにモードの色で塗る（ボタンの形にはしない）
    let badge = div()
        .id(MODE_BADGE_ID)
        .h_full()
        .px_3()
        .flex()
        .items_center()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tooltip).build(window, cx)
        })
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleVim), cx));
    let badge = match mode {
        Some(mode) => badge.child(mode.display_name()),
        None => badge.child(
            Icon::new(IconName::Keyboard)
                .small()
                .text_color(theme.muted_foreground),
        ),
    };
    match mode.and_then(|mode| crate::theme::mode_badge(mode, cx)) {
        Some(colors) => badge
            .bg(rgb(colors.background.to_u32()))
            .text_color(rgb(colors.text.to_u32()))
            .test_support(),
        None => badge.text_color(theme.muted_foreground).test_support(),
    }
}

/// 本文をどう見せているか（右側の項目が変わる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBody {
    /// テキスト（プレビューも含む）。折り返しの切り替えを出す
    Text,
    /// 表。折り返さないので折り返しの切り替えは出さず、言語のメニューは表のほうを選んだ印にする
    Table,
}

/// ファイルに触れる操作（ステータスバーのメニューとコマンドパレットから。テキストのタブが受ける）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    /// 文字コードを指定して開き直す
    Reopen(TextEncoding),
    /// 今の文字コードで読み直す（パレットの「ファイルを読み直す」。Vim の `:e!` と違い、保存していない変更が
    /// あれば確かめる）
    Reload,
}

/// 文字コードを指定してファイルを開き直す、タブの画面の入口
pub type ReopenWith<T> = fn(&mut T, TextEncoding, &mut Window, &mut Context<T>);

/// 文字コードのメニューに、開き直す項目を並べるか
pub enum Reopen<T> {
    /// 並べ、選ばれたらこの入口に渡す
    Offered(ReopenWith<T>),
    /// 並べない（ファイルのないタブ・開き直せない画面）
    Unavailable,
}

impl<T> Clone for Reopen<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Reopen<T> {}

/// ステータスバーの右側の項目（読み取り専用・折り返しの切り替えと、言語・改行コード・文字コードのメニュー）。
/// 選んだものは付帯情報へのイベントにして `send` に渡す
pub fn document_items<T: 'static>(
    document: &Document,
    config: &AppConfig,
    body: StatusBody,
    reopen: Reopen<T>,
    send: SendDocument<T>,
    cx: &mut Context<T>,
) -> Vec<AnyElement> {
    let this = cx.entity().downgrade();
    let mut items = Vec::new();
    // 読み取り専用と折り返しの切り替え（小さなアイコンで）
    let read_only = document.access() == Access::ReadOnly;
    let (icon, tooltip) = if read_only {
        (IconName::Lock, "Read-only (click to make editable)")
    } else {
        (IconName::LockOpen, "Editable (click to make read-only)")
    };
    items.push(
        status_icon("read-only", icon, tooltip, read_only, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                send(this, DocumentEvent::ToggleReadOnly, window, cx);
            }))
            .into_any_element(),
    );
    if body == StatusBody::Text {
        let soft_wraps = document.soft_wraps(config);
        let (wrap_icon, tooltip) = if soft_wraps {
            (
                IconName::TextWrap,
                "Wrapping at the window width (click to turn off)",
            )
        } else {
            (
                IconName::ArrowRightToLine,
                "Not wrapping (click to wrap at the window width)",
            )
        };
        items.push(
            // 折り返すときは折り返しの矢印、折り返さないときは右端の線まで伸びる矢印（形で見分ける）
            status_icon("wrap", wrap_icon, tooltip, soft_wraps, cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let flip = DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip);
                    send(this, flip, window, cx);
                }))
                .into_any_element(),
        );
    }
    // CSV / TSV は、表（CSV）か色分けしたテキスト（CSV (Text View)）かも、言語のメニューで選ぶ
    let language = LanguageChoice::of(document.language(), body == StatusBody::Table);
    items.push(language_menu(language, this.clone(), send));
    items.push(line_ending_menu(
        document.line_ending_status(),
        this.clone(),
        send,
    ));
    let reopen = match document.path() {
        Some(_) => reopen,
        None => Reopen::Unavailable,
    };
    items.push(encoding_menu(document.encoding(), reopen, this, send));
    items
}

fn status_button(id: &'static str, label: impl Into<gpui_kit::SharedString>) -> Button {
    Button::new(id).ghost().xsmall().label(label)
}

/// 切り替えのアイコン。地の色は変えず（ステータスバーのほかの項目とそろえる）、オンは文字の色ではっきり、
/// オフはほかの項目と同じ薄い色で描く
fn status_icon(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    on: bool,
    cx: &App,
) -> Button {
    let theme = cx.theme();
    let color = if on {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(Icon::new(icon).text_color(color))
        .tooltip(tooltip)
}

/// 選ばれたら付帯情報に渡すメニューの項目
fn document_item<T: 'static>(
    label: impl Into<gpui_kit::SharedString>,
    checked: bool,
    this: &WeakEntity<T>,
    send: SendDocument<T>,
    event: DocumentEvent,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, window, cx| {
            let _ = this.update(cx, |view, cx| send(view, event.clone(), window, cx));
        })
}

fn language_menu<T: 'static>(
    current: LanguageChoice,
    this: WeakEntity<T>,
    send: SendDocument<T>,
) -> AnyElement {
    status_button("language", current.label())
        .tooltip("Language")
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            LanguageChoice::all(&crate::languages::current())
                .into_iter()
                .map(|choice| {
                    document_item(
                        choice.label(),
                        choice == current,
                        &this,
                        send,
                        DocumentEvent::Choose(choice),
                    )
                })
                .fold(
                    menu.scrollable(true).max_h(px(MENU_HEIGHT)),
                    PopupMenu::item,
                )
        })
        .into_any_element()
}

/// 改行コードのボタンの名前（`CRLF`・CSV / TSV で行とセルの中が違えば `CRLF / LF`・混在なら `CRLF (mixed)`）
fn line_ending_label(status: LineEndingStatus) -> String {
    match status {
        LineEndingStatus::Uniform(ending) => ending.display_name().to_string(),
        LineEndingStatus::Split(endings) => format!(
            "{} / {}",
            endings.line.display_name(),
            endings.in_cell.display_name()
        ),
        LineEndingStatus::Mixed(ending) => format!("{} (mixed)", ending.display_name()),
    }
}

/// そろっていないときは、先頭にチェックの付いた今の状態を出す。その下の LF / CRLF / CR を選ぶとそろう
fn line_ending_menu<T: 'static>(
    current: LineEndingStatus,
    this: WeakEntity<T>,
    send: SendDocument<T>,
) -> AnyElement {
    status_button("line-ending", line_ending_label(current))
        .tooltip("Line ending for saving")
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            let kept = match current {
                LineEndingStatus::Uniform(_) => None,
                LineEndingStatus::Split(_) | LineEndingStatus::Mixed(_) => {
                    Some(PopupMenuItem::new(line_ending_label(current)).checked(true))
                }
            };
            kept.into_iter()
                .chain(LineEnding::ALL.into_iter().map(|line_ending| {
                    document_item(
                        line_ending.display_name(),
                        current == LineEndingStatus::Uniform(line_ending),
                        &this,
                        send,
                        DocumentEvent::SetLineEnding(line_ending),
                    )
                }))
                .fold(menu, PopupMenu::item)
        })
        .into_any_element()
}

fn encoding_menu<T: 'static>(
    current: TextEncoding,
    reopen: Reopen<T>,
    this: WeakEntity<T>,
    send: SendDocument<T>,
) -> AnyElement {
    status_button("encoding", current.display_name())
        .tooltip("Encoding for saving")
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            let save = TextEncoding::ALL.into_iter().map(|encoding| {
                document_item(
                    encoding.display_name(),
                    encoding == current,
                    &this,
                    send,
                    DocumentEvent::SetEncoding(encoding),
                )
            });
            let menu = save.fold(menu.label("Encoding for saving"), PopupMenu::item);
            let Reopen::Offered(reopen) = reopen else {
                return menu;
            };
            TextEncoding::ALL
                .into_iter()
                .map(|encoding| {
                    let this = this.clone();
                    PopupMenuItem::new(encoding.display_name())
                        .checked(false)
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |view, cx| reopen(view, encoding, window, cx));
                        })
                })
                .fold(
                    menu.separator().label("Reopen with Encoding"),
                    PopupMenu::item,
                )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_shows_pending_keys_before_notice() {
        assert_eq!(status_text(String::new(), None, None), "");
        assert_eq!(status_text("2d".to_string(), None, None), "2d");
        assert_eq!(status_text(String::new(), None, Some("Saved")), "Saved");
        assert_eq!(
            status_text("2d".to_string(), None, Some("Saved")),
            "2d  Saved"
        );
    }

    #[test]
    fn status_shows_the_recording_macro_before_pending_keys() {
        assert_eq!(status_text(String::new(), Some('a'), None), "Recording @a");
        assert_eq!(
            status_text("2".to_string(), Some('a'), Some("Saved")),
            "Recording @a 2  Saved"
        );
    }
}
