//! ステータスバーの右側の項目（アクセス権・言語・改行コード・文字コード・読み取り専用）。
//!
//! それぞれクリックするとメニューが開き、選ぶと変えられる。同じ操作はコマンドパレットにも並べる。
//! 付帯情報（言語・改行コード・文字コード・読み取り専用）は [`DocumentEvent`] で付帯情報の状態機械に渡す。
//! アクセス権と開き直しはファイルに触れるので、ここ（Shell）で行う。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, PromptLevel, Styled as _, WeakEntity, Window, px,
};
use zz_core::app::document::{
    Access, Changes, DiskCheck, DocumentEvent, LanguageChoice, LineEndingStatus, Verdict,
};
use zz_core::encoding::{FileMode, LineEnding, TextEncoding};
use zz_core::vim::{Toggle, VimOption};

use super::DocumentView;
use super::notices::Severity;
use crate::i18n::{t, tf};

/// ファイルに触れる操作（メニューとコマンドパレットから）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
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
    /// 開いているファイルのアクセス権を読み直す（開いたとき・保存したとき）
    pub(super) fn refresh_file_mode(&mut self) {
        self.file_mode = self
            .document
            .path()
            .and_then(|path| self.host.file_mode(path).ok());
    }

    pub fn file_action(&mut self, action: FileAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.show_notice_text(t("The file has not been saved"), Severity::Error);
            cx.notify();
            return;
        };
        match action {
            FileAction::SetMode(mode) => self.set_file_mode(&path, mode),
            FileAction::ToggleExecutable => {
                if let Some(mode) = self.file_mode {
                    self.set_file_mode(&path, mode.toggling_executable());
                }
            }
            FileAction::Reopen(encoding) => self.confirm_reopen(encoding, window, cx),
            FileAction::Reload => self.confirm_reopen(self.document.encoding(), window, cx),
        }
        cx.notify();
    }

    fn set_file_mode(&mut self, path: &std::path::Path, mode: FileMode) {
        match self.host.set_file_mode(path, mode) {
            Ok(()) => {
                self.refresh_file_mode();
                self.show_notice_text(
                    tf!("Permissions set to {} ({})", mode.octal(), mode.symbolic()),
                    Severity::Info,
                );
            }
            Err(error) => {
                self.show_notice_text(tf!("Cannot change permissions: {}", error), Severity::Error);
            }
        }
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
        let answer = window.prompt(
            PromptLevel::Warning,
            &tf!("Reopen with {}?", encoding.display_name()),
            Some(t("Unsaved changes will be lost.")),
            &[t("Reopen"), t("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| this.reopen(encoding, window, cx));
            }
        })
        .detach();
    }

    pub(super) fn reopen(
        &mut self,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            return;
        };
        // ディスクの印は読む前に取る（次の保存は、読み直したものと比べる）
        let disk = self.host.disk_stamp(&path);
        // 読んだあとにほかで書き換えられていたか（ログに書く）。いま取った印と比べる（取り直すと、
        // 間に書き換えられたとき、読み直しの印とログの値が食い違う）
        let changed = self.document.judge_disk(disk, DiskCheck::Guard) == Verdict::Block;
        match self.host.load_file_as(&path, encoding) {
            Ok(document) => {
                log::debug!(
                    "external change: reloaded as {} (changed elsewhere since it was read = {changed})",
                    encoding.display_name()
                );
                let language = crate::languages::detect(&path, &document.text);
                self.send_document(
                    DocumentEvent::Loaded {
                        path,
                        document,
                        language,
                        disk,
                    },
                    window,
                    cx,
                );
                self.log_unwrapped_for_size(cx);
                self.refresh_file_mode();
                self.show_notice_text(
                    tf!("Reopened with {}", encoding.display_name()),
                    Severity::Info,
                );
            }
            Err(error) => self.show_notice_text(tf!("Cannot reopen: {}", error), Severity::Error),
        }
        cx.notify();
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
        if let Some(mode) = self.file_mode {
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
        if !self.shows_table() {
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
        let language = LanguageChoice::of(document.language(), self.shows_table());
        items.push(language_menu(language, this.clone()));
        items.push(line_ending_menu(
            document.line_ending_status(),
            this.clone(),
        ));
        items.push(encoding_menu(
            document.encoding(),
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
    action: FileAction,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, window, cx| {
            send(&this, window, cx, |view, window, cx| {
                view.file_action(action, window, cx);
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
                    FileAction::SetMode(preset),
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
                .item(file_item(
                    toggle,
                    false,
                    &this,
                    FileAction::ToggleExecutable,
                ))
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

fn encoding_menu(
    current: TextEncoding,
    is_file: bool,
    this: WeakEntity<DocumentView>,
) -> AnyElement {
    status_button("encoding", current.display_name())
        .tooltip(t("Encoding for saving"))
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
                        FileAction::Reopen(encoding),
                    )
                })
                .fold(
                    menu.separator().label(t("Reopen with Encoding")),
                    PopupMenu::item,
                )
        })
        .into_any_element()
}
