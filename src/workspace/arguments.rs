//! 起動のときに渡された引数（[`Request`]）を開く: ファイル・位置付きのファイル・2 つのファイルの差分。
//! Finder などから「このアプリで開く」で渡されたファイル（`file://` の URL）も、ここで受ける。
//!
//! 引数の読み方は `zz_core::cli`。ここは「その名前のファイルがあるか」を [`Host`](crate::host::Host) に
//! 尋ねて候補を選び、タブを開く。

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use smol::channel::Receiver;
use zz_core::app::tab_queries;
use zz_core::app::tabs::{CloseMode, Pin, TabId, TabsEvent};
use zz_core::cli::{self, AfterArguments, Place, Position, Request, ScratchState, StartupScratch};

use super::{Open, Workspace};
use crate::i18n::tf;
use crate::open_urls;
use crate::tab_content::TabContent;

impl Workspace {
    /// 起動のときに開くもの: 引数と、Finder などから「このアプリで開く」で渡されたファイル（`on_open_urls` が
    /// `handed` に送る）。開けなかったものは文面を返す（端末にも出すため）。
    ///
    /// ウインドウを作るまでに届いていたファイルは、このアプリで開いて起動したときのもの（macOS は、起動を終える前に
    /// 開くファイルを渡す。ウインドウを作るのは、起動を終えたときに GPUI が呼ぶ `run` の続き）。引数のあとに足して、
    /// 引数と同じに開く（起動のときにあった空のスクラッチパッドを閉じるかも同じに決める: [`Self::open_arguments`]）。
    /// 名前は書いたままの引数と違い、そのまま使う（[`Place::AsIs`]）。
    /// あとから届いたもの（動いている zz で開いた）は、届くたびに開くだけ（[`Self::open_urls`]）
    pub fn open_on_launch(
        &mut self,
        requests: &[Request],
        handed: Receiver<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let arrived: Vec<_> = std::iter::from_fn(|| handed.try_recv().ok())
            .flatten()
            .filter_map(|url| open_urls::file_path(&url))
            .map(|path| Request::Open {
                path,
                place: Place::AsIs,
            })
            .collect();
        if !arrived.is_empty() {
            log::info!("{} file(s) were handed over at launch", arrived.len());
        }
        let failures = self.open_arguments(&[requests, &arrived].concat(), window, cx);
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(urls) = handed.recv().await {
                let opened =
                    this.update_in(cx, |this, window, cx| this.open_urls(&urls, window, cx));
                if opened.is_err() {
                    break;
                }
            }
        })
        .detach();
        failures
    }

    /// 動いている zz に Finder などから渡されたファイル（`file://` の URL）を、それぞれタブで開く（開いていれば
    /// そのタブを選ぶ）。起動のときにあった無題のタブは閉じない（決めるのは起動のときだけ）
    fn open_urls(&mut self, urls: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let paths: Vec<_> = urls
            .iter()
            .filter_map(|url| open_urls::file_path(url))
            .collect();
        self.open_paths(&paths, window, cx);
    }

    /// 起動のときに渡されたものを順に開く（セッションを戻したあとに呼ぶ）。戻したタブで開いているファイルは、
    /// 読み直さずにそのタブを選ぶ。開けなかったものは文面を返す（端末にも出すため）。
    ///
    /// 開けなかったものと起動のときの問題は、開き終えてから、選んでいるタブでまとめて知らせる
    /// （開く途中で知らせると、あとから開いたタブを選んだときに、知らせが選んでいないタブに残る）。
    ///
    /// 起動のときにあったスクラッチパッド（戻したもの・戻すタブがなくて作ったもの）は、引数で開けたものがあれば、
    /// 中身が空でピン留めしていないものを閉じる（開いたタブと、中身のあるタブだけにする）。何も開けなければ
    /// 残して、そこで知らせる。差分ビューアとして呼ばれて知らせるものがあれば、閉じずに選び直して、そこで知らせる
    /// （差分のタブには知らせを出す場所がなく、スクラッチパッドを閉じると出した知らせも消えるため）。
    /// 閉じるかを決めるのは、最初に呼んだときだけ（本物の起動では 1 回だけ呼ぶ）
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
        let opened = failures.len() < requests.len();
        for scratch in std::mem::take(&mut self.startup_scratches) {
            self.settle_startup_scratch(scratch, opened, !notices.is_empty(), window, cx);
        }
        if !notices.is_empty() {
            self.show_error(notices.join(" / "), cx);
        }
        failures
    }

    /// 起動のときにあったスクラッチパッドを、引数を開き終えたあとに閉じる・選ぶ
    /// （決めるのは [`zz_core::cli::Launch::startup_scratch`]）。もうなければ何もしない
    fn settle_startup_scratch(
        &mut self,
        scratch: TabId,
        opened: bool,
        notices: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.slots.get(&scratch) else {
            return;
        };
        let scratch_state = if tab_queries::pin_of(self.tabs.tabs(), scratch) == Pin::Pinned {
            ScratchState::Pinned
        } else if slot.is_text_empty(cx) {
            ScratchState::Empty
        } else {
            ScratchState::Written
        };
        let after = AfterArguments {
            opened,
            notices,
            scratch: scratch_state,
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
    /// なくて、末尾の `:行` `:行:列` を取った名前のファイルがあれば、位置付き（[`Place::FromName`] のとき）
    fn resolve(
        &self,
        path: &Path,
        place: Place,
        cx: &Context<Self>,
    ) -> (PathBuf, Option<Position>) {
        match place {
            Place::Line(line) => (path.to_path_buf(), Some(Position { line, column: 1 })),
            Place::AsIs => (path.to_path_buf(), None),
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
