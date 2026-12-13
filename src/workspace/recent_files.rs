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

use crate::host::{Answer, Host};

pub(super) struct RecentFilesTracker {
    list: RecentFiles,
    /// 一覧を読み書きする所
    host: Arc<dyn Host>,
}

impl RecentFilesTracker {
    /// 起動のときに読んでおいた一覧 `list` で始める。パスが機微な定義に当たるものは落とす（定義にあとから
    /// `sensitive` を足したときの、前の一覧のため）。落としたら書き出す。
    ///
    /// 当て方は開くときと同じで、シンボリックリンクも解く（[`crate::paths::matches_sensitive`]。足した定義に、
    /// リンクの先だけが当たることがあるため。機微な定義があって、字面で当たらないときだけ問う）
    pub(super) fn new(list: RecentFiles, host: Arc<dyn Host>, cx: &mut App) -> Self {
        let mut tracker = Self { list, host };
        let languages = crate::languages::current();
        if tracker
            .list
            .retain(|path| !crate::paths::matches_sensitive(&languages, path))
        {
            tracker.save(cx);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::memory::MemoryHost;

    /// 起動のときの見直しは、開くときと同じようにシンボリックリンクを解いて当てる（足した定義に、リンクの
    /// 先だけが当たるパスも落として書き出す）。字面で当たるパスは今までどおり落とす。
    ///
    /// リンクのフォルダは本物の一時フォルダに作り（判定はファイルシステムに問うので）、一覧はメモリーの
    /// 外界が持つ。定義のフォルダの名前は、ほかのテストに当たらないもの
    #[cfg(unix)]
    #[gpui_kit::test]
    fn loading_drops_a_path_that_is_sensitive_only_through_a_link(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let folder = format!("zzrecent-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("zz-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(&folder)).unwrap();
        std::os::unix::fs::symlink(dir.join(&folder), dir.join("link")).unwrap();
        crate::languages::keep_for_tests(
            zz_core::syntax::LanguageDefinition::parse(&format!(
                "name = \"Sample Recent\"\npaths = [\"{folder}/*\"]\nsensitive = true\n"
            ))
            .unwrap(),
        );
        let through_link = dir.join("link").join("data.zzrecent");
        let as_written = dir.join(&folder).join("plain.zzrecent");
        let kept = PathBuf::from("/w/a.txt");
        let host = Arc::new(MemoryHost::default());
        let saved = [through_link, as_written, kept.clone()];
        let read = RecentFiles::from_saved(saved, limit(&AppConfig::default()));
        let shared: Arc<dyn Host> = host.clone();
        let tracker = cx.update(|cx| RecentFilesTracker::new(read, shared, cx));
        assert_eq!(tracker.paths(), std::slice::from_ref(&kept));
        // 落としたら書き出す（次の起動にも残らない）
        assert_eq!(host.recent(), [kept]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
