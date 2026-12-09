//! いちばん長い行がとても長いファイル（[`HugeLine`]）を、開く前に尋ねる。
//!
//! 行の長さは読むまで分からないので、読んだあと・タブを作る前に尋ね、やめたら何も開かない（最近使ったファイルにも
//! 載せない）。尋ねるのは利用者が開いたとき（[`Workspace::open_or_select`] を通るもの: ファイルを開く・最近使った
//! ファイル・コマンドラインの引数・ドロップ・`:e ファイル`）だけ。セッションから戻す・ほかで書き換えられて読み直す・
//! `:e!` はここを通らないので尋ねない。
//!
//! ダイアログは重ねずに 1 つずつ出す（いくつも落としたときなど）。答えを待つ間に読んだものは列に並べ、答えが出たら
//! 次を尋ねる

use std::collections::VecDeque;
use std::path::PathBuf;

use gpui_kit::{Context, PromptLevel, Window};
use zz_core::app::document::HugeLine;
use zz_core::cli::Position;

use super::{Open, Workspace};
use crate::i18n::{t, tf};

/// 開く前に尋ねるファイルの列（[`Workspace`] に 1 つ）
#[derive(Default)]
pub(super) struct HugeLineQueue {
    waiting: VecDeque<Waiting>,
    /// ダイアログを出して、答えを待っているか
    asking: bool,
}

/// 尋ねて、答えを待っているファイル（読んだもの）
struct Waiting {
    path: PathBuf,
    open: Open,
    huge: HugeLine,
    /// 開いたらカーソルを置く所（コマンドラインの引数の `:行`）
    position: Option<Position>,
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
    /// 読んだもの `open` をタブで開き、`position` があればカーソルを置く。読んだファイルのいちばん長い行が
    /// とても長ければ、開かずに尋ねる（[`Opening::Asked`]）
    pub(super) fn open_read(
        &mut self,
        open: Open,
        position: Option<Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Opening {
        let Open::File { path, loaded, .. } = &open else {
            self.open(open, window, cx);
            return Opening::Opened;
        };
        let path = path.clone();
        let language = crate::languages::detect(&path, &loaded.text);
        let Some(huge) = HugeLine::of(&loaded.text, &language) else {
            self.open(open, window, cx);
            if let Some(position) = position {
                self.go_to_position(&path, position, window, cx);
            }
            return Opening::Opened;
        };
        log::info!(
            "asking before opening {} (longest line {} bytes)",
            crate::logger::name_of(&path),
            huge.bytes()
        );
        self.huge_lines.waiting.push_back(Waiting {
            path,
            open,
            huge,
            position,
        });
        self.ask_next_huge_line(window, cx);
        Opening::Asked
    }

    /// 列の先頭のファイルを尋ねる（尋ねている間・列が空なら何もしない）
    fn ask_next_huge_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.huge_lines.asking {
            return;
        }
        let Some(waiting) = self.huge_lines.waiting.front() else {
            return;
        };
        let title = tf!("Open \"{}\"?", crate::logger::name_of(&waiting.path));
        let detail = waiting.huge.detail().render(crate::i18n::language());
        self.huge_lines.asking = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(&detail),
            &[t("Open"), t("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let open = answer.await == Ok(0);
            let _ = this.update_in(cx, |this, window, cx| {
                this.answered_huge_line(open, window, cx);
            });
        })
        .detach();
    }

    /// 尋ねた答え。開くなら開いて、次を尋ねる
    fn answered_huge_line(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.huge_lines.asking = false;
        if let Some(waiting) = self.huge_lines.waiting.pop_front() {
            let name = crate::logger::name_of(&waiting.path);
            if open {
                log::info!("opening {name} after asking");
                self.open(waiting.open, window, cx);
                if let Some(position) = waiting.position {
                    self.go_to_position(&waiting.path, position, window, cx);
                }
            } else {
                log::info!("not opening {name}");
            }
        }
        self.ask_next_huge_line(window, cx);
    }
}
