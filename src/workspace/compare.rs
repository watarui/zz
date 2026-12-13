//! 比較: 選んでいるタブ（変更後）をほかのもの（変更前）と比べて、差分ビューアを新しいタブで開く。
//!
//! 相手は [`Compare`]（保存されているファイル・git の HEAD・クリップボード・ほかのタブ・選んだファイル）。
//! 起動の引数からは、タブを通さずに 2 つのファイルを比べる（`compare_files`）。
//!
//! 比べる 2 つがどちらも同じ区切り文字の CSV / TSV なら、行の中の変わった所をセルごとに比べる
//! （[`Granularity::between`]）。区切り文字は、タブならその言語、ファイルならパスと中身から決めた言語のもの。
//! 相手がタブと同じファイルの別の版（保存されているファイル・git の HEAD）なら、相手もタブの区切り文字で読む。
//! クリップボードには言語がないので、相手にすると文字ごとに比べる。
//! [`Workspace`] には「選んでいるタブを読む」「タブを足す（`attach_content`）」「知らせる（`show_error`）」だけを頼む。
//!
//! 比べる 2 つのどちらかが機微なら（言語の定義に `sensitive = true`）、差分のタブも機微として数える
//! （`Workspace::sensitive_diffs`。ログの切り替え・ウインドウの題・タブの隅の印）。機微かは区切り文字と同じ言語
//! から決める（同じファイルの別の版はタブに合わせ、クリップボードは機微でない）。ファイルや git を読み終えて開く
//! ときに、元のタブの今の値も見る（読んでいる間に機微になったタブ）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Div, Entity, WeakEntity, Window};
use zz_core::app::diff::{self, Granularity};
use zz_core::app::document::{DocumentNotice, FileWork};
use zz_core::app::tabs::{TabId, TabsEvent};
use zz_core::config::SideTitle;
use zz_core::encoding::{LineEnding, TextEncoding};
use zz_core::i18n::Message;
use zz_core::message;
use zz_core::sheet::Delimiter;

use super::actions::{CompareWithClipboard, CompareWithFile, CompareWithHead, CompareWithSaved};
use super::{AfterLoad, Workspace};
use crate::diff_view::{DiffEvent, DiffView};
use crate::document_view::DocumentView;
use crate::host::Host;
use crate::i18n::t;
use crate::registry::{Compare, OnCommand as _};
use crate::tab_content::TabContent;

impl Workspace {
    /// 比べる操作の受け口
    pub(super) fn compare_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_command(cx.listener(|this, _: &CompareWithSaved, window, cx| {
            this.compare(Compare::Saved, window, cx);
        }))
        .on_command(cx.listener(|this, _: &CompareWithHead, window, cx| {
            this.compare(Compare::Head, window, cx);
        }))
        .on_command(cx.listener(|this, _: &CompareWithClipboard, window, cx| {
            this.compare(Compare::Clipboard, window, cx);
        }))
        .on_command(cx.listener(|this, _: &CompareWithFile, window, cx| {
            this.compare(Compare::File, window, cx);
        }))
    }

    /// 選んでいるタブ（変更後）を、ほかのもの（変更前）と比べて差分ビューアを開く
    pub(super) fn compare(&mut self, with: Compare, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.selected_document().cloned() else {
            return;
        };
        let new = side_of(&view, cx);
        let old = match with {
            // 裏で読んでから開く。同じファイルの別の版なので、タブの区切り文字で読む
            Compare::Saved => {
                match saved_path(&view, cx) {
                    Ok(path) => {
                        let title = SideTitle::versioned(file_name(&path), t(" (saved)"));
                        self.compare_with_file(
                            path,
                            title,
                            new,
                            Reading::LikeTheTab,
                            None,
                            window,
                            cx,
                        );
                    }
                    Err(message) => self.show_error(&message, cx),
                }
                return;
            }
            // git から読むのを待ってから開く
            Compare::Head => {
                match saved_path(&view, cx) {
                    Ok(path) => self.compare_with_head(path, new, None, window, cx),
                    Err(message) => self.show_error(&message, cx),
                }
                return;
            }
            Compare::Clipboard => cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .map(|text| Compared {
                    side: diff::DiffInput {
                        title: t("Clipboard").into(),
                        text: LineEnding::normalize(&text).into(),
                    },
                    delimiter: None,
                    sensitive: false,
                    tab: None,
                    encoding: None,
                })
                .ok_or(Message::new("No text on the clipboard")),
            Compare::Tab(id) => {
                // まだ画面を作っていないタブなら、裏で読み終えてから比べる（選びはしない: [`Self::compare_with_loaded`]）
                if self.is_deferred(id) {
                    self.load_deferred(id, AfterLoad::Compare(new), window, cx);
                    return;
                }
                let Some(other) = self.content(id).and_then(TabContent::document) else {
                    return;
                };
                // 読んでいる途中のタブ（読み込み中と出す空の中身）とは比べない
                if other.read(cx).file_work() == Some(FileWork::Reading) {
                    self.show_error(&DocumentNotice::FileLoading.message(), cx);
                    return;
                }
                Ok(side_of(other, cx))
            }
            // ファイルを選んでもらってから開く
            Compare::File => {
                Self::compare_with_chosen_file(new, window, cx);
                return;
            }
        };
        self.open_diff_or_tell(old, new, with, None, window, cx);
    }

    /// 比べる相手のタブを裏で読み終えた（[`Workspace::load_deferred`]）: 頼んだときの選んでいたタブ（変更後）の中身
    /// `new` と比べて、差分ビューアを開く
    pub(super) fn compare_with_loaded(
        &mut self,
        other: &Entity<DocumentView>,
        new: Compared,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_diff_or_tell(
            Ok(side_of(other, cx)),
            new,
            Compare::Tab(id),
            None,
            window,
            cx,
        );
    }

    /// 変更箇所の印を押した: `view` のタブ（変更後）を、印と同じ相手（保存されているファイルか HEAD）と比べて
    /// 差分ビューアを開き、計算が済んだら今のテキストの `line` 行目（1 始まり）の変更の頭にカーソルを置く。
    /// 相手の読み方と、読めないときの知らせは「比べる」と同じ
    pub(super) fn compare_at(
        &mut self,
        view: &Entity<DocumentView>,
        with: Compare,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match saved_path(view, cx) {
            Ok(path) => path,
            Err(message) => {
                self.show_error(&message, cx);
                return;
            }
        };
        let (new, at) = (side_of(view, cx), Some(diff::Anchor::New(line)));
        match with {
            Compare::Saved => {
                let title = SideTitle::versioned(file_name(&path), t(" (saved)"));
                self.compare_with_file(path, title, new, Reading::LikeTheTab, at, window, cx);
            }
            Compare::Head => self.compare_with_head(path, new, at, window, cx),
            // 印の相手は、保存されているファイルか HEAD だけ
            Compare::Clipboard | Compare::File | Compare::Tab(_) => {}
        }
    }

    /// 最後のコミットに入っている中身を git から（[`Host`] 越しに）読み、裏で文字コードを
    /// 判別してから差分ビューアを開く（`open_at` は [`Self::open_diff`]）
    fn compare_with_head(
        &self,
        path: PathBuf,
        new: Compared,
        open_at: Option<diff::Anchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.host.git_head_contents(&path);
        // 同じファイルの別の版なので、タブの文字コードで読む（読めなければ判別する）
        let encoding = new.encoding;
        cx.spawn_in(window, async move |this, cx| {
            let decoded = match head.await {
                // 判別と、比べるテキストへの写しは中身の長さに比例するので、画面のスレッドでしない
                Ok(bytes) => cx
                    .background_executor()
                    .spawn(async move {
                        match encoding {
                            Some(encoding) => zz_core::encoding::decode_like(&bytes, encoding),
                            None => zz_core::encoding::decode(&bytes),
                        }
                        .map(|document| Arc::<str>::from(document.text.into_inner()))
                    })
                    .await
                    .map_err(|_| t("Unknown encoding").to_string()),
                Err(error) => Err(error),
            };
            let old = decoded
                .map(|text| Compared {
                    // 同じファイルの別の版なので、タブの区切り文字で読み、タブが機微なら機微
                    delimiter: new.delimiter,
                    sensitive: new.sensitive,
                    tab: None,
                    encoding: None,
                    side: diff::DiffInput {
                        title: SideTitle::versioned(file_name(&path), t(" (HEAD)")),
                        text,
                    },
                })
                .map_err(|error| message!("Cannot compare with HEAD: {}", error));
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_diff_or_tell(old, new, Compare::Head, open_at, window, cx);
            });
        })
        .detach();
    }

    /// 比べるファイルを尋ねてから差分ビューアを開く
    fn compare_with_chosen_file(new: Compared, window: &mut Window, cx: &mut Context<Self>) {
        Self::ask_for_files(false, window, cx, move |this, paths, window, cx| {
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let title = file_name(&path).into();
            this.compare_with_file(path, title, new, Reading::ByItself, None, window, cx);
        });
    }

    /// ファイルを裏で読んで（[`read_side`]）から差分ビューアを開く（`open_at` は [`Self::open_diff`]）。読めなければ
    /// 理由を知らせる
    #[expect(
        clippy::too_many_arguments,
        reason = "変更箇所の印から開くときだけ、読み終えたあとに差分のタブへ渡す行を運ぶ"
    )]
    fn compare_with_file(
        &self,
        path: PathBuf,
        title: SideTitle,
        new: Compared,
        reading: Reading,
        open_at: Option<diff::Anchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = self.host.clone();
        // タブと同じファイルの別の版なら、タブの文字コードで読む（読めなければ判別する）
        let encoding = match reading {
            Reading::LikeTheTab => new.encoding,
            Reading::ByItself => None,
        };
        let read = cx
            .background_executor()
            .spawn(async move { read_side(host.as_ref(), &path, title, encoding) });
        // タブと同じファイルの別の版なら保存されているもの、ほかは選んだファイル
        let with = match reading {
            Reading::LikeTheTab => Compare::Saved,
            Reading::ByItself => Compare::File,
        };
        cx.spawn_in(window, async move |this, cx| {
            let old = read.await.map(|old| match reading {
                Reading::LikeTheTab => old.read_like(&new),
                Reading::ByItself => old,
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_diff_or_tell(old, new, with, open_at, window, cx);
            });
        })
        .detach();
    }

    /// 2 つのファイル（`old` が変更前、`new` が変更後）を比べて差分ビューアを開く。読めなければ理由。
    /// 名前が同じなら（`a/x.txt` と `b/x.txt`）、見分けられるように渡されたパスをそのまま見出しにする。
    ///
    /// 起動の引数から呼ぶ。読めなかった理由を呼んだ側へ返すので、ファイルはここで（画面のスレッドで）読む
    pub(super) fn compare_files(
        &mut self,
        old: &Path,
        new: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Message> {
        let (old_title, new_title) = match (file_name(old), file_name(new)) {
            (old_name, new_name) if old_name == new_name => {
                (old.display().to_string(), new.display().to_string())
            }
            names => names,
        };
        let old = read_side(self.host.as_ref(), old, old_title.into(), None)?;
        let new = read_side(self.host.as_ref(), new, new_title.into(), None)?;
        self.open_diff(old, new, Compare::File, None, window, cx);
        Ok(())
    }

    /// 変更前が用意できていれば差分ビューアを開き、できなければ理由を知らせる（`with` は変更前の種類。`open_at` は
    /// [`Self::open_diff`]）
    fn open_diff_or_tell(
        &mut self,
        old: Result<Compared, Message>,
        new: Compared,
        with: Compare,
        open_at: Option<diff::Anchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match old {
            Ok(old) => self.open_diff(old, new, with, open_at, window, cx),
            Err(message) => self.show_error(&message, cx),
        }
    }

    /// 差分ビューアを新しいタブで開く（タブは先に開き、差分はビューアが裏で計算する）。`with` は変更前の種類
    /// （ログに書く。起動の引数で渡された 2 つのファイルは、選んだファイルと同じ `Compare::File`）。`open_at` が
    /// あれば、計算が済んだら、その行の変更の頭にカーソルを置く（変更箇所の印から開いたとき）
    fn open_diff(
        &mut self,
        old: Compared,
        new: Compared,
        with: Compare,
        open_at: Option<diff::Anchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
        let (config, host) = (self.config.clone(), self.host.clone());
        let granularity = Granularity::between(old.delimiter, new.delimiter);
        // 読み終える前に元のタブが機微になっていれば、それも数える
        let sensitive = old.is_sensitive(cx) || new.is_sensitive(cx);
        if sensitive {
            // 差分の画面を作る前にログを切り替える（タブを開いたあとの見直しが正しい値に直す）
            crate::logger::set_sensitive_open(true);
        }
        log::debug!(
            "diff.opened old={} granularity={}",
            old_name(with),
            granularity_name(granularity)
        );
        let view = cx.new(|cx| {
            DiffView::with_granularity(old.side, new.side, granularity, config, host, window, cx)
        });
        if let Some(anchor) = open_at {
            view.update(cx, |view, _| view.opening_at(anchor));
        }
        let subscriptions = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, _, event: &DiffEvent, window, cx| match event {
                    DiffEvent::CloseRequested => this.request_close(id, window, cx),
                    DiffEvent::ClipboardWritten => this.clipboard_written(Some(id), cx),
                    // 文書のタブと同じく、Vim の処理が終わってから動かす
                    DiffEvent::Tabs(request) => {
                        let request = request.clone();
                        Self::later(window, cx, move |this, window, cx| {
                            this.tab_request(request, window, cx);
                        });
                    }
                },
            ),
        ];
        if sensitive {
            self.sensitive_diffs.insert(id);
        }
        // 元のタブがあとで機微になっても、差分のタブを機微として数えるために覚える（[`Workspace::review_sensitive`]）
        let sources: Vec<_> = [old.tab.clone(), new.tab.clone()]
            .into_iter()
            .flatten()
            .collect();
        if !sources.is_empty() {
            self.diff_sources.insert(id, sources);
        }
        self.attach_content(id, TabContent::Diff(view), subscriptions);
        self.send(TabsEvent::Open(id), window, cx);
    }

    /// 比べる相手にできるほかの文書のタブ（ID と名前。まだ画面を作っていないタブも）
    pub(super) fn other_documents(&self, cx: &App) -> Vec<(TabId, String)> {
        let selected = self.tabs.selected();
        self.slots_in_order()
            .filter(|(tab, slot)| tab.id != selected && slot.is_document())
            .map(|(tab, slot)| (tab.id, slot.title(cx)))
            .collect()
    }
}

/// 比べる片側と、その区切り文字（CSV / TSV でなければ `None`）と、機微か
pub(super) struct Compared {
    side: diff::DiffInput,
    delimiter: Option<Delimiter>,
    /// 機微な言語のもの（タブならその言語、ファイルならパスと中身から決めた言語。クリップボードは `false`）。
    /// 頼んだときの値
    sensitive: bool,
    /// タブの今の中身なら、そのタブ（差分を開くときに、今も機微かを見直す: [`Self::is_sensitive`]）
    tab: Option<WeakEntity<DocumentView>>,
    /// タブの今の中身なら、そのタブの文字コード（同じファイルの別の版を、この文字コードで読む）
    encoding: Option<TextEncoding>,
}

/// 読んだファイルの区切り文字の決め方
#[derive(Clone, Copy)]
enum Reading {
    /// タブと同じファイルの別の版（保存されているもの）なので、タブの区切り文字で読む（[`Compared::read_like`]）
    LikeTheTab,
    /// ほかのファイルなので、パスと中身から決める
    ByItself,
}

/// ファイルを読んで、比べる片側にする（区切り文字はパスと中身から決める）。読めなければ理由。`encoding` があれば
/// その文字コードで読み、読めなければ判別する（タブと同じファイルの別の版）。なければ判別する。
/// 読むのも判別もファイルの長さに比例するので、どのスレッドで呼んでもよい
fn read_side(
    host: &dyn Host,
    path: &Path,
    title: SideTitle,
    encoding: Option<TextEncoding>,
) -> Result<Compared, Message> {
    match encoding {
        Some(encoding) => host.load_file_like(path, encoding),
        None => host.load_file(path).map(|(_, loaded)| loaded),
    }
    .map(|loaded| {
        let language = crate::languages::detect(path, &loaded.text);
        Compared {
            delimiter: language.delimiter(),
            sensitive: language.is_sensitive(),
            tab: None,
            encoding: None,
            side: diff::DiffInput {
                title,
                text: loaded.text.into_inner().into(),
            },
        }
    })
    .map_err(|error| message!("Cannot read {}: {}", path.display(), error))
}

impl Compared {
    /// `tab` と同じファイルの別の版（保存されているもの）として、タブの区切り文字で読む。
    /// タブの言語を手で変えていても（`.txt` を CSV に、`.csv` をふつうのテキストに）、両側が同じ読み方になる。
    /// 機微かもタブに合わせる
    fn read_like(self, tab: &Self) -> Self {
        Self {
            delimiter: tab.delimiter,
            sensitive: self.sensitive || tab.sensitive,
            ..self
        }
    }

    /// 機微か: 頼んだときに機微だったか、タブの側なら今のタブが機微か（ファイルや git を読み終える前に、元の
    /// タブが機微になった（機微な名前で保存した・機微な言語を選んだ）ときも、差分のタブを機微として数える）
    fn is_sensitive(&self, cx: &App) -> bool {
        self.sensitive
            || self
                .tab
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .is_some_and(|view| view.read(cx).is_sensitive())
    }
}

/// タブの今の中身（保存前の変更も含む）。区切り文字は、タブの今の言語のもの
fn side_of(entity: &Entity<DocumentView>, cx: &App) -> Compared {
    let view = entity.read(cx);
    let snapshot = view.session_parts(cx).0;
    Compared {
        side: diff::DiffInput {
            title: view.title(cx).into(),
            text: view.text(cx),
        },
        delimiter: snapshot.language.delimiter(),
        sensitive: view.is_sensitive(),
        tab: Some(entity.downgrade()),
        encoding: Some(snapshot.encoding),
    }
}

/// 変更前の種類の名前（ログの `diff.opened old=`）
const fn old_name(with: Compare) -> &'static str {
    match with {
        Compare::Saved => "saved",
        Compare::Head => "head",
        Compare::Clipboard => "clipboard",
        Compare::File => "file",
        Compare::Tab(_) => "tab",
    }
}

/// 行の中を比べる細かさの名前（ログの `diff.opened granularity=`）
const fn granularity_name(granularity: Granularity) -> &'static str {
    match granularity {
        Granularity::Characters => "characters",
        Granularity::Cells(_) => "cells",
    }
}

/// タブのファイルの場所。保存していないタブなら、比べられない理由
fn saved_path(view: &Entity<DocumentView>, cx: &App) -> Result<PathBuf, Message> {
    view.read(cx)
        .path()
        .map(Path::to_path_buf)
        .ok_or(Message::new("Cannot compare: the tab has not been saved"))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
