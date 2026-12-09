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

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Div, Entity, Window};
use zz_core::app::diff::{self, Granularity};
use zz_core::app::tabs::{TabId, TabsEvent};
use zz_core::encoding::LineEnding;
use zz_core::sheet::Delimiter;

use super::Workspace;
use super::actions::{CompareWithClipboard, CompareWithFile, CompareWithHead, CompareWithSaved};
use crate::diff_view::{DiffEvent, DiffView};
use crate::document_view::{DocumentView, Shown};
use crate::host::Host;
use crate::i18n::{t, tf};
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
                        let title = tf!("{} (saved)", file_name(&path));
                        self.compare_with_file(path, title, new, Reading::LikeTheTab, window, cx);
                    }
                    Err(message) => self.post_notice(Shown::opaque("compare_saved", message), cx),
                }
                return;
            }
            // git から読むのを待ってから開く
            Compare::Head => {
                match saved_path(&view, cx) {
                    Ok(path) => self.compare_with_head(path, new, window, cx),
                    Err(message) => self.post_notice(Shown::opaque("compare_head", message), cx),
                }
                return;
            }
            Compare::Clipboard => cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .map(|text| Compared {
                    side: diff::DiffInput {
                        title: t("Clipboard").to_string(),
                        text: LineEnding::normalize(&text).into(),
                    },
                    delimiter: None,
                })
                .ok_or_else(|| t("No text on the clipboard").to_string()),
            Compare::Tab(id) => {
                // まだ画面を作っていないタブなら、読み込んでから比べる（選びはしない）
                if let Err(unopened) = self.load_deferred(id, window, cx) {
                    self.post_notice(Shown::opaque("compare_tab", unopened.into_message()), cx);
                    return;
                }
                let Some(other) = self.content(id).and_then(TabContent::document) else {
                    return;
                };
                Ok(side_of(other, cx))
            }
            // ファイルを選んでもらってから開く
            Compare::File => {
                Self::compare_with_chosen_file(new, window, cx);
                return;
            }
        };
        self.open_diff_or_tell(old, new, with, window, cx);
    }

    /// 最後のコミットに入っている中身を git から（[`Host`] 越しに）読み、裏で文字コードを
    /// 判別してから差分ビューアを開く
    fn compare_with_head(
        &self,
        path: PathBuf,
        new: Compared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.host.git_head_contents(&path);
        cx.spawn_in(window, async move |this, cx| {
            let decoded = match head.await {
                // 判別と、比べるテキストへの写しは中身の長さに比例するので、画面のスレッドでしない
                Ok(bytes) => cx
                    .background_executor()
                    .spawn(async move {
                        zz_core::encoding::decode(&bytes)
                            .map(|document| Arc::<str>::from(document.text.into_inner()))
                    })
                    .await
                    .map_err(|_| t("Unknown encoding").to_string()),
                Err(error) => Err(error),
            };
            let old = decoded
                .map(|text| Compared {
                    // 同じファイルの別の版なので、タブの区切り文字で読む
                    delimiter: new.delimiter,
                    side: diff::DiffInput {
                        title: tf!("{} (HEAD)", file_name(&path)),
                        text,
                    },
                })
                .map_err(|error| tf!("Cannot compare with HEAD: {}", error));
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_diff_or_tell(old, new, Compare::Head, window, cx);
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
            let title = file_name(&path);
            this.compare_with_file(path, title, new, Reading::ByItself, window, cx);
        });
    }

    /// ファイルを裏で読んで（[`read_side`]）から差分ビューアを開く。読めなければ理由を知らせる
    fn compare_with_file(
        &self,
        path: PathBuf,
        title: String,
        new: Compared,
        reading: Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = self.host.clone();
        let read = cx
            .background_executor()
            .spawn(async move { read_side(host.as_ref(), &path, title) });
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
                this.open_diff_or_tell(old, new, with, window, cx);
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
    ) -> Result<(), String> {
        let (old_title, new_title) = match (file_name(old), file_name(new)) {
            (old_name, new_name) if old_name == new_name => {
                (old.display().to_string(), new.display().to_string())
            }
            names => names,
        };
        let old = read_side(self.host.as_ref(), old, old_title)?;
        let new = read_side(self.host.as_ref(), new, new_title)?;
        self.open_diff(old, new, Compare::File, window, cx);
        Ok(())
    }

    /// 変更前が用意できていれば差分ビューアを開き、できなければ理由を知らせる（`with` は変更前の種類）
    fn open_diff_or_tell(
        &mut self,
        old: Result<Compared, String>,
        new: Compared,
        with: Compare,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match old {
            Ok(old) => self.open_diff(old, new, with, window, cx),
            Err(message) => self.post_notice(Shown::opaque("compare_old", message), cx),
        }
    }

    /// 差分ビューアを新しいタブで開く（タブは先に開き、差分はビューアが裏で計算する）。`with` は変更前の種類
    /// （ログに書く。起動の引数で渡された 2 つのファイルは、選んだファイルと同じ `Compare::File`）
    fn open_diff(
        &mut self,
        old: Compared,
        new: Compared,
        with: Compare,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
        let (config, host) = (self.config.clone(), self.host.clone());
        let granularity = Granularity::between(old.delimiter, new.delimiter);
        log::debug!(
            "diff.opened old={} granularity={}",
            old_name(with),
            granularity_name(granularity)
        );
        let view = cx.new(|cx| {
            DiffView::with_granularity(old.side, new.side, granularity, config, host, window, cx)
        });
        let subscriptions = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, _, event: &DiffEvent, window, cx| match event {
                    DiffEvent::CloseRequested => this.request_close(id, window, cx),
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

/// 比べる片側と、その区切り文字（CSV / TSV でなければ `None`）
struct Compared {
    side: diff::DiffInput,
    delimiter: Option<Delimiter>,
}

/// 読んだファイルの区切り文字の決め方
#[derive(Clone, Copy)]
enum Reading {
    /// タブと同じファイルの別の版（保存されているもの）なので、タブの区切り文字で読む（[`Compared::read_like`]）
    LikeTheTab,
    /// ほかのファイルなので、パスと中身から決める
    ByItself,
}

/// ファイルを読んで、比べる片側にする（区切り文字はパスと中身から決める）。読めなければ理由。
/// 読むのも判別もファイルの長さに比例するので、どのスレッドで呼んでもよい
fn read_side(host: &dyn Host, path: &Path, title: String) -> Result<Compared, String> {
    host.load_file(path)
        .map(|(_, loaded)| Compared {
            delimiter: crate::languages::detect(path, &loaded.text).delimiter(),
            side: diff::DiffInput {
                title,
                text: loaded.text.into_inner().into(),
            },
        })
        .map_err(|error| tf!("Cannot read {}: {}", path.display(), error))
}

impl Compared {
    /// `tab` と同じファイルの別の版（保存されているもの）として、タブの区切り文字で読む。
    /// タブの言語を手で変えていても（`.txt` を CSV に、`.csv` をふつうのテキストに）、両側が同じ読み方になる
    fn read_like(self, tab: &Self) -> Self {
        Self {
            delimiter: tab.delimiter,
            ..self
        }
    }
}

/// タブの今の中身（保存前の変更も含む）。区切り文字は、タブの今の言語のもの
fn side_of(view: &Entity<DocumentView>, cx: &App) -> Compared {
    let view = view.read(cx);
    Compared {
        side: diff::DiffInput {
            title: view.title(cx),
            text: view.text(cx),
        },
        delimiter: view.session_parts(cx).0.language.delimiter(),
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
fn saved_path(view: &Entity<DocumentView>, cx: &App) -> Result<PathBuf, String> {
    view.read(cx)
        .path()
        .map(Path::to_path_buf)
        .ok_or_else(|| t("Cannot compare: the tab has not been saved").to_string())
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
