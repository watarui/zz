//! ステータスバーの右側の項目（アクセス権・言語・改行コード・文字コード・読み取り専用）。
//!
//! それぞれクリックするとメニューが開き、選ぶと変えられる。同じ操作はコマンドパレットにも並べる。
//! 付帯情報（言語・改行コード・文字コード・読み取り専用）は [`DocumentEvent`] で付帯情報の状態機械に渡す。
//! アクセス権と開き直しはファイルに触れるので、ここ（Shell）で I/O ワーカーに頼み、届いてから当てる。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use gpui_kit::{AnyElement, App, Context, IntoElement as _, Styled as _, WeakEntity, Window, px};
use zz_core::app::document::{
    Access, Changes, DiskStamp, DocumentEvent, LanguageChoice, LineEndingStatus, ReadTicket,
    Reading,
};
use zz_core::encoding::{DecodedFile, FileMode, KeptCounts, LineEnding, TextEncoding};
use zz_core::i18n::{Message, UiLanguage};
use zz_core::message;
use zz_core::prompt::Choices;
use zz_core::vim::{Toggle, VimOption};

use super::notices::Shown;
use super::{Body, DocumentView};
use crate::host::LoadError;
use crate::i18n::{t, tf};
use crate::prompt;

/// ファイルに触れる操作（メニューとコマンドパレットから）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    SetMode(FileMode),
    /// 実行できるかを切り替える（`chmod +x` / `-x`）
    ToggleExecutable,
    /// 文字コードを指定して開き直す
    Reopen(TextEncoding),
    /// 今の文字コードで読み直す（パレットの「ファイルを読み直す」。Vim の `:e!` と違い、保存していない変更が
    /// あれば確かめる）
    Reload,
}

/// 言語のメニューの高さの上限（言語が多いのでスクロールさせる）
const MENU_HEIGHT: f32 = 360.;

impl DocumentView {
    /// 開いているファイルのアクセス権を、調べる仕事で読み直す（開いた・読み直した・外の変更を当てた・アクセス権を
    /// 変えたとき。保存したときは、書く仕事の結果で受ける）。届いたときに別のファイルのタブになっていれば捨てる
    /// （同じファイルの仕事は頼んだ順に終わるので、古い結果が新しい結果のあとに届くことはない）
    pub(super) fn refresh_file_mode(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.file_mode = None;
            return;
        };
        let probed = self.host.probe(&path);
        cx.spawn(async move |this, cx| {
            let mode = probed.await.mode();
            let _ = this.update(cx, |this, cx| {
                if this.document.path() == Some(path.as_path()) && this.file_mode != mode {
                    this.file_mode = mode;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn file_op(&mut self, op: FileOp, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.show_notice(Shown::error(&Message::new("The file has not been saved")));
            cx.notify();
            return;
        };
        match op {
            FileOp::SetMode(mode) => self.set_file_mode(&path, mode, cx),
            FileOp::ToggleExecutable => {
                if let Some(mode) = self.file_mode {
                    self.set_file_mode(&path, mode.toggling_executable(), cx);
                }
            }
            FileOp::Reopen(encoding) => self.confirm_reopen(encoding, window, cx),
            FileOp::Reload => self.confirm_reopen(self.document.encoding(), window, cx),
        }
        cx.notify();
    }

    /// アクセス権を変える仕事を頼み、届いたら知らせる（変えられたら、アクセス権を読み直す）。待っている間は何も出さず、
    /// 閉じたタブには知らせない
    fn set_file_mode(&mut self, path: &std::path::Path, mode: FileMode, cx: &mut Context<Self>) {
        let setting = self.host.set_file_mode(path, mode);
        cx.spawn(async move |this, cx| {
            let set = setting.await;
            let _ = this.update(cx, |this, cx| {
                match set {
                    Ok(()) => {
                        this.refresh_file_mode(cx);
                        this.show_notice(Shown::info(&message!(
                            "Permissions set to {} ({})",
                            mode.octal(),
                            mode.symbolic()
                        )));
                    }
                    Err(error) => {
                        this.show_notice(Shown::error(&message!(
                            "Cannot change permissions: {}",
                            error
                        )));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 保存していない変更があれば確かめてから開き直す
    fn confirm_reopen(
        &mut self,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.changes() == Changes::Saved {
            self.reopen(encoding, window, cx);
            return;
        }
        let answer = prompt::ask(
            &tf!("Reopen with {}?", encoding.display_name()),
            Some(t("Unsaved changes will be lost.")),
            &Choices::lose_or_cancel(zz_core::text!("Reopen")),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.affirms() {
                let _ = this.update_in(cx, |this, window, cx| this.reopen(encoding, window, cx));
            }
        })
        .detach();
    }

    /// 開いたばかりの仮の画面で、裏で読み始めた（読み終えたら、同じ画面に読んだものを入れる。それまでは読み込み中と
    /// 出し、編集と保存と読み直しを止める）。読み終えたときに確かめる、この読み込みの番号を返す
    pub fn start_loading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ReadTicket> {
        self.send_document(DocumentEvent::OpeningStarted, window, cx);
        cx.notify();
        self.document.read_ticket()
    }

    /// 今待っている読み込みの番号（[`Document::read_ticket`](zz_core::app::document::Document::read_ticket)）
    pub fn read_ticket(&self) -> Option<ReadTicket> {
        self.document.read_ticket()
    }

    /// `encoding` で裏で読み直す（`:e!`・パレットの「ファイルを読み直す」・文字コードを指定して開き直す）。読み終える
    /// までは編集と保存を止め、読んだら置き換える。読んでいる間にもう 1 度頼んだら、前の読み込みは捨てる
    pub(super) fn reopen(
        &mut self,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            return;
        };
        // 書いている途中（書き終えてから頼んでもらう）と、読み込み中のタブでは読み直さない
        if let Some(notice) = self.document.reread_blocked() {
            self.show_notice(&notice);
            cx.notify();
            return;
        }
        // 読み終えるまで、テキストを変える編集と保存を止める（ステータスバーに読み込み中と出す）
        self.send_document(DocumentEvent::ReadStarted, window, cx);
        let Some(ticket) = self.document.read_ticket() else {
            return;
        };
        // ディスクの印は読む前に取る（次の保存は、読み直したものと比べる）
        let reading = self
            .host
            .read_file(&path, crate::host::ReadAs::Exactly(encoding));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let crate::host::FileRead {
                stamp: disk,
                file: loaded,
                ..
            } = reading.await;
            // タブを閉じていれば何もしない
            let held = || log::debug!("external_change.held what=reopen reason=composing");
            if !super::external_change::composition_ended(&this, held, cx).await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                // あとでもう 1 度頼んだなら、そちらを待つ
                if this.document.read_ticket() != Some(ticket) {
                    log::debug!("file.read_dropped reason=superseded");
                    return;
                }
                this.apply_reopen(path, disk, loaded, window, cx);
            });
        })
        .detach();
    }

    /// 裏で読んだもので開き直す（読めなければ知らせる）。`disk` は読む前に取った印
    fn apply_reopen(
        &mut self,
        path: std::path::PathBuf,
        disk: Option<DiskStamp>,
        loaded: Result<DecodedFile, LoadError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            Ok(document) => {
                // 読んだあとにほかで書き換えられていたか（ログに書く）。読む前に取った印と比べる（取り直すと、
                // 間に書き換えられたとき、読み直しの印とログの値が食い違う）
                let changed = self.document.changed_elsewhere(disk);
                // 知らせとログは読んだ結果の文字コードで（UTF-8 の BOM のあり・なしは、指定よりファイルに従う）
                let read_as = document.encoding.display_name();
                log::debug!(
                    "external_change.reloaded_as encoding={} changed_elsewhere={changed}",
                    crate::logger::value(read_as)
                );
                // カーソルは、読み終えたときのもの（読んでいる間に動かしたなら、動かした所）を保つ
                let reading = Reading::Asked {
                    cursor: self.kept_cursor(cx),
                };
                self.apply_reading(path, document, disk, reading, window, cx);
                self.show_notice(Shown::info(&message!("Reopened with {}", read_as)));
            }
            Err(error) => {
                self.send_document(DocumentEvent::ReadFailed, window, cx);
                self.show_notice(Shown::error(&message!("Cannot reopen: {}", error)));
            }
        }
        cx.notify();
    }

    /// 文字コードの項目のツールチップ。読んだときの符号の記録があれば、「保存する文字コード」の下に
    /// [`kept_bytes_line`] の 1 行を足す（開いたときは何も知らせないので、記録が効いているかはこのツールチップと
    /// debug のログで分かる）
    fn encoding_tooltip(&self) -> String {
        let saving = t("Encoding for saving");
        match kept_bytes_line(self.document.kept_bytes(), crate::i18n::language()) {
            Some(kept) => format!("{saving}\n{kept}"),
            None => saving.to_string(),
        }
    }

    /// ステータスバーの右側のメニュー（アクセス権・読み取り専用・言語・改行コード・文字コード）
    pub(super) fn render_status_menus(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // 差分の一覧は保存するファイルではないので、言語・改行コード・文字コードは出さない
        if self.is_diff_listing() {
            return Vec::new();
        }
        let this = cx.entity().downgrade();
        let document = &self.document;
        let mut items = Vec::new();
        if self.config.window.status_bar_permissions
            && let Some(mode) = self.file_mode
        {
            items.push(mode_menu(mode, this.clone()));
        }
        // 読み取り専用と折り返しの切り替え（Zed のように小さなアイコンで）
        let read_only = document.access() == Access::ReadOnly;
        let (icon, tooltip) = if read_only {
            (IconName::Lock, t("Read-only (click to make editable)"))
        } else {
            (IconName::LockOpen, t("Editable (click to make read-only)"))
        };
        items.push(
            status_icon("read-only", icon, tooltip, read_only, cx)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.send_document(DocumentEvent::ToggleReadOnly, window, cx);
                }))
                .into_any_element(),
        );
        // 表表示では折り返さないので出さない
        let wraps_shown = match self.body {
            Body::Table { .. } => false,
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => true,
        };
        if wraps_shown {
            let soft_wraps = document.soft_wraps(&self.config);
            let (wrap_icon, tooltip) = if soft_wraps {
                (
                    IconName::TextWrap,
                    t("Wrapping at the window width (click to turn off)"),
                )
            } else {
                (
                    IconName::ArrowRightToLine,
                    t("Not wrapping (click to wrap at the window width)"),
                )
            };
            items.push(
                // 折り返すときは折り返しの矢印、折り返さないときは右端の線まで伸びる矢印（形で見分ける）
                status_icon("wrap", wrap_icon, tooltip, soft_wraps, cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_document(
                            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
            );
        }
        // CSV / TSV は、表（CSV）か色分けしたテキスト（CSV (Text View)）かも、言語のメニューで選ぶ
        let shows_table = match self.body {
            Body::Table { .. } => true,
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => false,
        };
        let language = LanguageChoice::of(document.language(), shows_table);
        items.push(language_menu(language, this.clone()));
        items.push(line_ending_menu(
            document.line_ending_status(),
            this.clone(),
        ));
        items.push(encoding_menu(
            document.encoding(),
            self.encoding_tooltip(),
            document.path().is_some(),
            this,
        ));
        items
    }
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
fn document_item(
    label: impl Into<gpui_kit::SharedString>,
    checked: bool,
    this: &WeakEntity<DocumentView>,
    event: DocumentEvent,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, window, cx| {
            send(&this, window, cx, |view, window, cx| {
                view.send_document(event.clone(), window, cx);
            });
        })
}

/// 選ばれたらファイルに触れる操作をするメニューの項目
fn file_item(
    label: impl Into<gpui_kit::SharedString>,
    checked: bool,
    this: &WeakEntity<DocumentView>,
    op: FileOp,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, window, cx| {
            send(&this, window, cx, |view, window, cx| {
                view.file_op(op, window, cx);
            });
        })
}

fn send(
    this: &WeakEntity<DocumentView>,
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut DocumentView, &mut Window, &mut Context<DocumentView>),
) {
    let _ = this.update(cx, |view, cx| f(view, window, cx));
}

fn mode_menu(mode: FileMode, this: WeakEntity<DocumentView>) -> AnyElement {
    status_button("file-mode", mode.octal())
        .tooltip(mode.symbolic())
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            let presets = FileMode::PRESETS.into_iter().map(|preset| {
                file_item(
                    format!("{}  {}", preset.octal(), preset.symbolic()),
                    preset == mode,
                    &this,
                    FileOp::SetMode(preset),
                )
            });
            let toggle = if mode.is_executable() {
                t("Make Non-Executable")
            } else {
                t("Make Executable")
            };
            presets
                .fold(menu, PopupMenu::item)
                .separator()
                .item(file_item(toggle, false, &this, FileOp::ToggleExecutable))
        })
        .into_any_element()
}

fn language_menu(current: LanguageChoice, this: WeakEntity<DocumentView>) -> AnyElement {
    status_button("language", crate::languages::label(&current))
        .tooltip(t("Language"))
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            LanguageChoice::all(&crate::languages::current())
                .into_iter()
                .map(|choice| {
                    document_item(
                        crate::languages::label(&choice),
                        choice == current,
                        &this,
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
        LineEndingStatus::Mixed(ending) => tf!("{} (mixed)", ending.display_name()),
    }
}

/// そろっていないときは、先頭にチェックの付いた今の状態を出す。その下の LF / CRLF / CR を選ぶとそろう
fn line_ending_menu(current: LineEndingStatus, this: WeakEntity<DocumentView>) -> AnyElement {
    status_button("line-ending", line_ending_label(current))
        .tooltip(t("Line ending for saving"))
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
                        DocumentEvent::SetLineEnding(line_ending),
                    )
                }))
                .fold(menu, PopupMenu::item)
        })
        .into_any_element()
}

/// 文字コードの項目のツールチップに足す 1 行: 読んだときのバイト列のまま書く行の数と、このファイルの符号の表の
/// 字の数（記録がなければ `None`）
fn kept_bytes_line(kept: Option<KeptCounts>, language: UiLanguage) -> Option<String> {
    // 出すのは行の数（読んだときのバイト列で書く行）と、字の数（このファイルの符号で書く、符号の表の字）だけ。
    // バイトの数は出さない（記録の `Debug` がログに出す）
    let KeptCounts {
        lines,
        bytes: _,
        codes,
    } = kept?;
    Some(message!("Written as read: {} lines, {} characters", lines, codes).render(language))
}

fn encoding_menu(
    current: TextEncoding,
    tooltip: String,
    is_file: bool,
    this: WeakEntity<DocumentView>,
) -> AnyElement {
    status_button("encoding", current.display_name())
        .tooltip(tooltip)
        .dropdown_menu(move |menu: PopupMenu, _, _| {
            let save = TextEncoding::ALL.into_iter().map(|encoding| {
                document_item(
                    encoding.display_name(),
                    encoding == current,
                    &this,
                    DocumentEvent::SetEncoding(encoding),
                )
            });
            let menu = save.fold(menu.label(t("Encoding for saving")), PopupMenu::item);
            if !is_file {
                return menu;
            }
            TextEncoding::ALL
                .into_iter()
                .map(|encoding| {
                    file_item(
                        encoding.display_name(),
                        false,
                        &this,
                        FileOp::Reopen(encoding),
                    )
                })
                .fold(
                    menu.separator().label(t("Reopen with Encoding")),
                    PopupMenu::item,
                )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 記録があるときだけ、ツールチップに足す 1 行を作る（英語と日本語）。出すのは行の数と符号の表の字の数で、
    /// バイトの数は出さない
    #[test]
    fn the_kept_bytes_line_counts_the_lines_written_as_read() {
        let counts = Some(KeptCounts {
            lines: 12,
            bytes: 1_200,
            codes: 3,
        });
        assert_eq!(
            kept_bytes_line(counts, UiLanguage::En).as_deref(),
            Some("Written as read: 12 lines, 3 characters")
        );
        assert_eq!(
            kept_bytes_line(counts, UiLanguage::Ja).as_deref(),
            Some("読んだときの符号のまま書く: 12 行・3 字")
        );
        assert_eq!(kept_bytes_line(None, UiLanguage::En), None);
    }
}
