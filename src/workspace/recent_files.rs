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
use zz_core::syntax::Languages;

use crate::host::{Answer, Host};
use crate::paths::SensitiveMatch;

pub(super) struct RecentFilesTracker {
    list: RecentFiles,
    /// 一覧を読み書きする所
    host: Arc<dyn Host>,
}

impl RecentFilesTracker {
    /// 起動のときに読んでおいた一覧 `list` で始める。パスが機微な定義に当たるものは落とす（定義にあとから
    /// `sensitive` を足したときの、前の一覧のため。[`Self::forget_sensitive`]）。落としたら書き出す
    pub(super) fn new(list: RecentFiles, host: Arc<dyn Host>, cx: &mut App) -> Self {
        let mut tracker = Self { list, host };
        tracker.forget_sensitive(&crate::languages::current(), cx);
        tracker
    }

    /// パスが `languages` の機微な定義に当たるものを一覧から消す（順は保つ）。当て方は開くときと同じで、解いたパスの
    /// 表の解いたパス（リンクの先）でも当てる（[`crate::paths::sensitive_match`]。足した定義に、リンクの先だけが当たる
    /// ことがあるため）。ファイルシステムには触らない。まだ解いていないパスは消さずに残し（分からないものを消すと、
    /// 機微な定義があるだけで一覧が空になる）、解いてから当て直す（`Workspace::resolve_for_sensitive`）
    pub(super) fn forget_sensitive(&mut self, languages: &Languages, cx: &mut App) {
        self.forget(
            |path| crate::paths::sensitive_match(languages, path) == SensitiveMatch::Matches,
            cx,
        );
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

    /// 起動のときの見直しは、開くときと同じように解いたパスの表の解いたパス（リンクの先）でも当てる（足した定義に、
    /// リンクの先だけが当たるパスも落として書き出す）。字面で当たるパスは今までどおり落とす。まだ解いていないパスは
    /// 落とさない（解いてから当て直す）。定義のフォルダの名前は、ほかのテストに当たらないもの
    #[gpui_kit::test]
    fn loading_drops_a_path_that_is_sensitive_only_through_a_link(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        crate::languages::keep_for_tests(
            zz_core::syntax::LanguageDefinition::parse(
                "name = \"Sample Recent\"\npaths = [\"zzrecentvault/*\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        let through_link = PathBuf::from("/w/link/data.zzrecent");
        crate::paths::remember_real_path(
            &through_link,
            Some(PathBuf::from("/w/zzrecentvault/data.zzrecent")),
        );
        let as_written = PathBuf::from("/w/zzrecentvault/plain.zzrecent");
        let kept = PathBuf::from("/w/a.txt");
        crate::paths::remember_real_path(&kept, Some(kept.clone()));
        let unknown = PathBuf::from("/w/never-resolved.txt");
        let host = Arc::new(MemoryHost::default());
        let saved = [through_link, as_written, kept.clone(), unknown.clone()];
        let read = RecentFiles::from_saved(saved, limit(&AppConfig::default()));
        let shared: Arc<dyn Host> = host.clone();
        let tracker = cx.update(|cx| RecentFilesTracker::new(read, shared, cx));
        assert_eq!(tracker.paths(), [kept.clone(), unknown.clone()]);
        // 落としたら書き出す（次の起動にも残らない）
        assert_eq!(host.recent(), [kept, unknown]);
    }
}
