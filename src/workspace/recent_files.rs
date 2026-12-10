//! 最近使ったファイル（パレットとメニューから開き直す）。
//!
//! 一覧の決まり（順・上限・重複）は `zz-core` の [`RecentFiles`]。ここは変わったときの書き出しと、
//! メニューの作り直しをまとめる。[`super::Workspace`] は「開いた」「上限が変わった」「機微なファイルを忘れる」を
//! 知らせるだけでよい（機微なファイルは一覧に残さない）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::App;
use zz_core::app::recent_files::RecentFiles;
use zz_core::config::AppConfig;

use crate::host::Host;

pub(super) struct RecentFilesTracker {
    list: RecentFiles,
    /// 一覧を読み書きする所
    host: Arc<dyn Host>,
}

impl RecentFilesTracker {
    /// 保存しておいた一覧を読む（なければ空）。パスから引いた言語が機微なものは落とす（定義にあとから
    /// `sensitive` を足したときの、前の一覧のため）。落としたら書き出す
    pub(super) fn load(config: &AppConfig, host: Arc<dyn Host>) -> Self {
        let mut tracker = Self {
            list: host.load_recent(limit(config)),
            host,
        };
        if tracker
            .list
            .retain(|path| !crate::languages::detect_path(path).is_sensitive())
        {
            tracker.save();
        }
        tracker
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

    /// `sensitive` が真のパス（機微なファイル）を一覧から消す（順は保つ）
    pub(super) fn forget(&mut self, sensitive: impl Fn(&Path) -> bool, cx: &mut App) {
        if self.list.retain(|path| !sensitive(path)) {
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
        self.save();
        self.refresh_menus(cx);
    }

    /// 書き出す（書けなくても続ける）
    fn save(&self) {
        log::debug!("recent.files_saved count={}", self.list.paths().len());
        if let Err(error) = self.host.save_recent(&self.list) {
            log::warn!(
                "recent.files_save_failed error={}",
                crate::logger::value(error)
            );
        }
    }
}

/// 最近使ったファイルを覚えておく数（設定の `files.recent_limit`）
fn limit(config: &AppConfig) -> usize {
    usize::try_from(config.files.recent_limit).unwrap_or(RecentFiles::DEFAULT_LIMIT)
}
