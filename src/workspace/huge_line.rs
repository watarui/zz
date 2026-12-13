//! いちばん長い行がとても長いファイル（[`HugeLine`]）を、開く前に尋ねる。
//!
//! 行の長さは読むまで分からないので、読んだあと・タブを作る前に尋ね、やめたら何も開かない（最近使ったファイルにも
//! 載せない）。尋ねるのは利用者が開いたとき（裏で読み終えたとき: `Workspace::read_in_background`。ファイルを開く・
//! 最近使ったファイル・コマンドラインの引数・ドロップ・`:e ファイル`）だけ。セッションから戻す・ほかで書き換えられて読み直す・
//! `:e!` はここを通らないので尋ねない。
//!
//! 列の決まり（1 つずつ尋ねる・同じファイルは 1 回・起動のときの無題のタブを答えのあとで片付ける）は Core の
//! [`OpenQueue`]。ここはダイアログを出して、答えのとおりに開く

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use zz_core::app::document::HugeLine;
use zz_core::app::open_queue::{OpenQueue, Startup, Waiting};
use zz_core::cli::Position;
use zz_core::prompt::Choices;
use zz_core::syntax::Language;

use super::{Open, Workspace};
use crate::i18n::tf;
use crate::prompt;

/// 開く前に尋ねるファイルの列（[`Workspace`] に 1 つ）
pub(super) type HugeLineQueue = OpenQueue<Pending>;

/// 尋ねて、開くのを待っているもの: 読んだファイル（[`Open::File`]）と、そのいちばん長い行
pub(super) struct Pending {
    open: Open,
    huge: HugeLine,
}

/// 読んだファイルをどうしたか（[`Workspace::open_read`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Opening {
    /// タブで開いた（開いていたタブを選んだときも）
    Opened,
    /// いちばん長い行がとても長いので、開かずに尋ねた（開くのは答えのあと）
    Asked,
}

impl Workspace {
    /// 同じファイルかを比べるパス（[`OpenQueue`] の列のパス）: 絶対パスにして、解いたパスを覚えていればそれ
    /// （[`Workspace::real_paths`]。ファイルシステムには触らない）
    fn same_file(&self, path: &Path) -> PathBuf {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.real_path(&path).to_path_buf()
    }

    /// `path` を尋ねているなら、開いたときの位置を `position` にして `true`（読み直さない）
    pub(super) fn waiting_to_open(&mut self, path: &Path, position: Option<Position>) -> bool {
        let path = self.same_file(path);
        self.huge_lines.wait_again(&path, position)
    }

    /// 読んだもの `open` をタブで開き、`position` があればカーソルを置く。読んだファイルのいちばん長い行が
    /// とても長ければ、開かずに尋ねる（[`Opening::Asked`]）
    pub(super) fn open_read(
        &mut self,
        open: Open,
        position: Option<Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Opening {
        let huge = match &open {
            Open::File { path, loaded, .. } => {
                HugeLine::of(&loaded.text).map(|huge| (path.clone(), huge))
            }
            Open::Untitled | Open::Keys(_) | Open::Restored { .. } | Open::Placeholder(_) => None,
        };
        let Some((path, huge)) = huge else {
            let path = file_path(&open).map(Path::to_path_buf);
            self.open(open, window, cx);
            if let (Some(path), Some(position)) = (path, position) {
                self.go_to_position(&path, position, window, cx);
            }
            return Opening::Opened;
        };
        log::info!(
            "file.open_asked name={} reason=huge_line longest_line_bytes={}",
            crate::logger::file_value(&path),
            huge.bytes()
        );
        self.huge_lines.push(Waiting {
            path: self.same_file(&path),
            item: Pending { open, huge },
            position,
        });
        self.ask_next_huge_line(window, cx);
        Opening::Asked
    }

    /// 列の先頭のファイルを尋ねる（尋ねている間・列が空なら何もしない）。ほかの問い（閉じる前の問いなど）が出て
    /// いれば、その答えのあとで尋ねる（端末から開いたときなど、利用者が問いに答えている最中にも並ぶので、取り消し
    /// として開かずに終えない）
    fn ask_next_huge_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_prompt() {
            if !self.huge_lines.is_empty() {
                let answered = prompt::answered(window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    answered.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.ask_next_huge_line(window, cx);
                    });
                })
                .detach();
            }
            return;
        }
        let Some(waiting) = self.huge_lines.ask() else {
            return;
        };
        let (title, detail) = match &waiting.item.open {
            Open::File { path, loaded, .. } => {
                let language = crate::languages::detect(path, &loaded.text);
                (
                    tf!("Open \"{}\"?", crate::logger::name_of(path)),
                    waiting.item.huge.detail(&language),
                )
            }
            // 並べるのは読んだファイルだけ
            Open::Untitled | Open::Keys(_) | Open::Restored { .. } | Open::Placeholder(_) => (
                tf!("Open \"{}\"?", crate::logger::name_of(&waiting.path)),
                waiting.item.huge.detail(&Language::default()),
            ),
        };
        let detail = detail.render(crate::i18n::language());
        let answer = prompt::ask(
            &title,
            Some(&detail),
            &Choices::affirm_or_cancel(zz_core::text!("Open")),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let open = answer.await.affirms();
            let _ = this.update_in(cx, |this, window, cx| {
                this.answered_huge_line(open, window, cx);
            });
        })
        .detach();
    }

    /// 尋ねた答え。開くなら開いて、預かった起動のときの無題のタブを片付け、次を尋ねる
    fn answered_huge_line(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let answered = self.huge_lines.answer(open);
        match answered.open {
            Some(waiting) => {
                let path = file_path(&waiting.item.open).map(Path::to_path_buf);
                if let Some(path) = &path {
                    log::info!(
                        "file.open_confirmed name={}",
                        crate::logger::file_value(path)
                    );
                }
                self.open(waiting.item.open, window, cx);
                if let (Some(path), Some(position)) = (path, waiting.position) {
                    self.go_to_position(&path, position, window, cx);
                }
            }
            None => log::info!("file.open_declined reason=huge_line"),
        }
        if let Some((startup, opened)) = answered.settle {
            self.settle_startup(startup, opened, window, cx);
        }
        self.ask_next_huge_line(window, cx);
    }

    /// 起動の引数で尋ねているものしかないときに、起動のときの無題のタブを答えのあとまで預ける
    /// （尋ねているものがなければ、開けたものがないとしてすぐ片付ける）
    pub(super) fn hold_startup(
        &mut self,
        startup: Startup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(startup) = self.huge_lines.hold_startup(startup) {
            self.settle_startup(startup, false, window, cx);
        }
    }
}

/// 読んだファイルのパス（開くパス）
fn file_path(open: &Open) -> Option<&Path> {
    match open {
        Open::File { path, .. } => Some(path),
        Open::Untitled | Open::Keys(_) | Open::Restored { .. } | Open::Placeholder(_) => None,
    }
}
