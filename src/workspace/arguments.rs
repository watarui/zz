//! 起動のときに渡された引数（[`Request`]）を開く: ファイル・位置付きのファイル・2 つのファイルの差分。
//!
//! 引数の読み方は `zz_core::cli`。ここは「その名前のファイルがあるか」を [`Host`](crate::host::Host) に
//! 尋ねて候補を選び、タブを開く。

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use zz_core::app::tabs::{CloseMode, TabId, TabsEvent};
use zz_core::cli::{self, AfterArguments, Place, Position, Request, StartupScratch};

use super::{Open, Workspace};
use crate::i18n::tf;
use crate::tab_content::TabContent;

impl Workspace {
    /// 起動のときに渡されたものを順に開く（セッションを戻したあとに呼ぶ）。戻したタブで開いているファイルは、
    /// 読み直さずにそのタブを選ぶ。開けなかったものは文面を返す（端末にも出すため）。
    ///
    /// 開けなかったものと起動のときの問題は、開き終えてから、選んでいるタブでまとめて知らせる
    /// （開く途中で知らせると、あとから開いたタブを選んだときに、知らせが選んでいないタブに残る）。
    ///
    /// 起動のときに作った空のスクラッチパッド（戻すタブがなかったときのもの）は、引数で開いたタブがあれば閉じる
    /// （開いたタブだけにする。書いてあれば閉じない）。何も開けなければ残して、そこで知らせる。
    /// 差分ビューアとして呼ばれて知らせるものがあれば、閉じずに選び直して、そこで知らせる
    /// （差分のタブには知らせを出す場所がなく、スクラッチパッドを閉じると出した知らせも消えるため）
    pub fn open_arguments(
        &mut self,
        requests: &[Request],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let mut failures = Vec::new();
        for request in requests {
            let opened = match request {
                Request::Open { path, place } => {
                    let (path, position) = self.resolve(path, *place, cx);
                    self.open_argument(&path, position, window, cx)
                }
                Request::Diff { old, new } => self.compare_files(old, new, window, cx),
            };
            if let Err(message) = opened {
                log::error!("{message}");
                failures.push(message);
            }
        }
        let mut notices = std::mem::take(&mut self.startup_problems);
        notices.extend(failures.iter().cloned());
        if let Some(scratch) = self.startup_scratch.take() {
            self.settle_startup_scratch(scratch, !notices.is_empty(), window, cx);
        }
        if !notices.is_empty() {
            self.show_error(notices.join(" / "), cx);
        }
        failures
    }

    /// 起動のときに作った空のスクラッチパッドを、引数を開き終えたあとに閉じる・選ぶ
    /// （決めるのは [`zz_core::cli::Launch::startup_scratch`]）。もうなければ何もしない
    fn settle_startup_scratch(
        &mut self,
        scratch: TabId,
        notices: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.content(scratch).and_then(TabContent::document) else {
            return;
        };
        let after = AfterArguments {
            others: self.tabs.tabs().len() > 1,
            // スクラッチパッドは、書くと保存していない変更があることになる（作ったときの版から変わる）
            untouched: !view.read(cx).has_unsaved_changes(),
            notices,
        };
        match self.launch.startup_scratch(after) {
            StartupScratch::Close => {
                self.send(TabsEvent::Close(scratch, CloseMode::Normal), window, cx);
            }
            StartupScratch::Select => self.send(TabsEvent::Select(scratch), window, cx),
            StartupScratch::Keep => {}
        }
    }

    /// 引数の名前を、開くファイルとカーソルの位置にする。その名前のファイルがあれば名前のまま。
    /// なくて、末尾の `:行` `:行:列` を取った名前のファイルがあれば、位置付き
    fn resolve(
        &self,
        path: &Path,
        place: Place,
        cx: &Context<Self>,
    ) -> (PathBuf, Option<Position>) {
        match place {
            Place::Line(line) => (path.to_path_buf(), Some(Position { line, column: 1 })),
            Place::FromName => cli::candidates(path)
                .into_iter()
                // ディスクから消えていても、タブで開いていれば「ある」
                .find(|(path, _)| {
                    self.host.canonical_path(path).is_some() || self.find_file(path, cx).is_some()
                })
                .unwrap_or_else(|| (path.to_path_buf(), None)),
        }
    }

    /// ファイルをタブで開き（開いていればそのタブを選び）、位置があればカーソルを置く。読めなければ理由
    fn open_argument(
        &mut self,
        path: &Path,
        position: Option<Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.select_open_file(path, window, cx) {
            let (path, loaded) = self
                .host
                .load_file(path)
                .map_err(|error| tf!("Cannot open {}: {}", path.display(), error))?;
            self.open(Open::File(path, loaded), window, cx);
        }
        let view = self
            .find_file(path, cx)
            .and_then(|(id, _)| self.content(id))
            .and_then(TabContent::document)
            .cloned();
        if let (Some(view), Some(position)) = (view, position) {
            view.update(cx, |view, cx| view.go_to_position(position, window, cx));
        }
        Ok(())
    }
}
