//! 最近使ったファイル（パレットとメニューから開き直す）。
//!
//! 一覧の決まり（順・上限・重複）は `zz-core` の [`RecentFiles`]。ここは変わったときの書き出しと、
//! メニューの作り直しをまとめる。[`super::Workspace`] は「開いた」「上限が変わった」を知らせるだけでよい。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::App;
use zz_core::app::recent_files::RecentFiles;
use zz_core::config::AppConfig;

use crate::host::{Answer, Host};

pub(super) struct RecentFilesTracker {
    list: RecentFiles,
    /// 一覧を読み書きする所
    host: Arc<dyn Host>,
}

impl RecentFilesTracker {
    /// 起動のときに読んでおいた一覧 `list` で始める
    pub(super) fn new(list: RecentFiles, host: Arc<dyn Host>) -> Self {
        Self { list, host }
    }

    pub(super) fn paths(&self) -> &[PathBuf] {
        self.list.paths()
    }

    /// 開いたファイルを先頭に持ってくる
    pub(super) fn touch(&mut self, path: &Path, cx: &mut App) {
        if self.list.touch(path) {
            self.changed(cx);
        }
    }

    /// まだ一覧にないものを足す（順は変えない。前回から開いたままのタブ・名前を付けて保存したもの）
    pub(super) fn include_all(&mut self, paths: &[PathBuf], cx: &mut App) {
        let mut added = false;
        for path in paths {
            added |= self.list.include(path);
        }
        if added {
            self.changed(cx);
        }
    }

    /// 設定の上限（`files.recent_limit`）に合わせる
    pub(super) fn set_limit(&mut self, config: &AppConfig, cx: &mut App) {
        if self.list.set_limit(limit(config)) {
            self.changed(cx);
        }
    }

    /// メニューの「最近使ったファイル」を作り直す（一覧か言語が変わったとき）
    pub(super) fn refresh_menus(&self, cx: &mut App) {
        crate::menu_bar::set(cx, self.list.paths());
    }

    /// 変わった: 書き出して、メニューを作り直す（書けなくても続ける）
    fn changed(&self, cx: &mut App) {
        self.save(cx);
        self.refresh_menus(cx);
    }

    /// 書き出すよう頼む（I/O ワーカーで。まだ書き始めていない前の頼みは、これに替わる）。書けなくても続ける
    /// （書けなかったことは、届いたらログに残す）
    fn save(&self, cx: &mut App) {
        log::debug!("recent.files_saved count={}", self.list.paths().len());
        let writing = self.host.write_recent(self.list.clone());
        cx.spawn(async move |_| {
            if let Answer::Done(Err(error)) = writing.await {
                log::warn!(
                    "recent.files_save_failed error={}",
                    crate::logger::value(error)
                );
            }
        })
        .detach();
    }
}

/// 最近使ったファイルを覚えておく数（設定の `files.recent_limit`）
pub(super) fn limit(config: &AppConfig) -> usize {
    usize::try_from(config.files.recent_limit).unwrap_or(RecentFiles::DEFAULT_LIMIT)
}
