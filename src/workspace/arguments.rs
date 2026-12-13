//! 起動のときに渡された引数（[`Request`]）を開く: ファイル・位置付きのファイル・2 つのファイルの差分。
//! Finder などから「このアプリで開く」で渡されたファイル（`file://` の URL）も、ここで受ける。
//!
//! 引数の読み方は `zz_core::cli`。ここは「その名前のファイルがあるか」を [`Host`](crate::host::Host) に
//! 尋ねて候補を選び、タブを開く。
//!
//! ファイルは、ほかの入口と同じく、タブをすぐ出して裏で読む（`Workspace::open_in_background`）。1 回に渡された
//! 引数を 1 つのまとまり（[`ArgumentBatch`]）にし、全部読み終えてから、起動のときの無題のタブを片付け、開けなかった
//! ものをウインドウで知らせ、`zz --wait` の待ちを始める（[`Workspace::finish_arguments`]）。開けなかったことは
//! 端末に返さない（返すのは、その場で読む差分の引数だけ）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use smol::channel::Receiver;
use zz_core::app::open_queue::Startup;
use zz_core::app::status_notice::Severity;
use zz_core::app::tab_queries;
use zz_core::app::tabs::{CloseMode, Pin, TabId, TabsEvent};
use zz_core::cli::handoff::Handoff;
use zz_core::cli::{
    self, AfterArguments, Place, Position, Request, StartupUntitled, UntitledState,
};
use zz_core::i18n::Message;

use super::{IfMissing, Opening, StartupNotices, Workspace};
use crate::document_view::Shown;
use crate::handoff::listen::Answer;
use crate::open_urls;

/// 引数のまとまり 1 つの番号（[`ArgumentBatches`] の中で振る）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct BatchId(u64);

/// 裏で読んでいる引数のまとまり（[`Workspace`] に 1 つ）
#[derive(Default)]
pub(super) struct ArgumentBatches {
    batches: HashMap<BatchId, ArgumentBatch>,
    /// 最後に振った番号
    last: u64,
}

/// 1 回に渡された引数（起動の引数・`zz` コマンドの頼み・このアプリで開く）。全部の結果がそろったら片付ける
struct ArgumentBatch {
    /// 引数ごとの結果（渡された順。知らせもこの順に並べる）
    outcomes: Vec<Outcome>,
    /// 起動のときにあった無題のタブ（最初に呼んだときだけ。ほかは空）
    untitled: Vec<TabId>,
    /// 最初に呼んだときのまとまり（起動の引数）か
    startup: bool,
    /// そろったら続けてすること
    then: ArgumentsThen,
}

/// 引数 1 つの結果
pub(super) enum Outcome {
    /// まだ裏で読んでいる
    Reading,
    /// タブで開いた（開いていたタブを選んだときも）
    Opened,
    /// いちばん長い行がとても長いので、開かずに尋ねた
    Asked,
    /// 開けなかった（ウインドウで知らせる文と、パスが機微な定義に当たるか）
    Failed { message: Message, sensitive: bool },
    /// 読んでいる間に、利用者が読み込み中のタブを閉じた（開けなかった扱いで、知らせない）
    Dropped,
}

/// 引数を全部開き終えたら続けてすること
pub(super) enum ArgumentsThen {
    Nothing,
    /// `zz --wait` の頼み: 開いたタブで待ちを始める（[`Workspace::start_wait`]）
    Wait {
        handoff: Handoff,
        answer: Answer,
    },
}

impl Workspace {
    /// 起動のときに開くもの: 引数と、Finder などから「このアプリで開く」で渡されたファイル（`on_open_urls` が
    /// `handed` に送る）。比べられなかった差分の引数は文面を返す（端末にも出すため。開けなかったファイルは
    /// ウインドウでだけ知らせる: [`Self::open_arguments`]）。
    ///
    /// ウインドウを作るまでに届いていたファイルは、このアプリで開いて起動したときのもの（macOS は、起動を終える前に
    /// 開くファイルを渡す。ウインドウを作るのは、起動を終えたときに GPUI が呼ぶ `run` の続き）。引数のあとに足して、
    /// 引数と同じに開く（起動のときにあった空の無題のタブを閉じるかも同じに決める: [`Self::open_arguments`]）。
    /// 名前は書いたままの引数と違い、そのまま使う（[`Place::AsIs`]）。
    /// あとから届いたもの（動いている zz で開いた）は、届くたびに開くだけ（[`Self::open_urls`]）
    pub fn open_on_launch(
        &mut self,
        requests: &[Request],
        handed: Receiver<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Message> {
        let arrived: Vec<_> = std::iter::from_fn(|| handed.try_recv().ok())
            .flatten()
            .filter_map(|url| open_urls::file_path(&url))
            .map(|path| Request::Open {
                path: path.into(),
                place: Place::AsIs,
            })
            .collect();
        if !arrived.is_empty() {
            log::info!("app.files_handed_over count={}", arrived.len());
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

    /// 起動のときに渡されたものを順に開く（セッションを戻したあとに呼ぶ。[`Self::open_arguments_then`]）
    pub fn open_arguments(
        &mut self,
        requests: &[Request],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Message> {
        self.open_arguments_then(requests, ArgumentsThen::Nothing, window, cx)
    }

    /// 渡されたものを順に開き、全部開き終えたら `then` に従う。戻したタブで開いているファイルは、読み直さずに
    /// そのタブを選ぶ。ほかのファイルは、タブをすぐ出して裏で読む（[`Self::open_or_select`]）。
    ///
    /// 返すのは、比べられなかった差分の引数の文面だけ（端末にも出すため。差分はその場で読む。機微な定義に当たる
    /// パスは、パスを書かない文 [`SENSITIVE_FAILURE`] にする。端末の出力は、端末のログやスクロールの記録に残るため）。
    /// 開けなかったファイルは端末に返さず、全部読み終えてからウインドウで知らせる（[`Self::finish_arguments`]）。
    ///
    /// 起動のときにあった無題のタブを閉じるかを決めるのは、最初に呼んだときだけ（本物の起動では 1 回だけ呼ぶ）
    pub(super) fn open_arguments_then(
        &mut self,
        requests: &[Request],
        then: ArgumentsThen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Message> {
        self.argument_batches.last += 1;
        let batch = BatchId(self.argument_batches.last);
        let mut failures = Vec::new();
        let mut outcomes = Vec::new();
        for (index, request) in requests.iter().enumerate() {
            let outcome = match request {
                Request::Open { path, place } => {
                    let (path, position) = self.resolve(path, *place, cx);
                    let reading = ArgumentRead {
                        batch,
                        index,
                        position,
                        sensitive: is_sensitive_path(&path),
                    };
                    match self.open_or_select(&path, if_missing(*place), reading, window, cx) {
                        Some(Opening::Opened) => Outcome::Opened,
                        Some(Opening::Asked) => Outcome::Asked,
                        None => Outcome::Reading,
                    }
                }
                Request::Diff { old, new } => match self.compare_files(old, new, window, cx) {
                    Ok(()) => Outcome::Opened,
                    Err(message) => {
                        // 文面はフォルダの名前を含むので、ふだんも残る行にはファイルの名前だけを書く。比べられない
                        // のは外の事情（ない・読めない）なので warn
                        log::warn!(
                            "diff.compare_failed old={} new={}",
                            crate::logger::file_value(old),
                            crate::logger::file_value(new)
                        );
                        // 機微な定義に当たるパスは、端末に出す文にパスを書かない（ウインドウの知らせには、わけと
                        // パスを出す）
                        let sensitive = is_sensitive_path(old) || is_sensitive_path(new);
                        failures.push(if sensitive {
                            Message::new(SENSITIVE_FAILURE)
                        } else {
                            message.clone()
                        });
                        Outcome::Failed { message, sensitive }
                    }
                },
            };
            outcomes.push(outcome);
        }
        let batch_state = ArgumentBatch {
            outcomes,
            untitled: std::mem::take(&mut self.startup_untitled_tabs),
            startup: batch == BatchId(1),
            then,
        };
        if batch_state.is_settled() {
            self.finish_arguments(batch_state, window, cx);
        } else {
            self.argument_batches.batches.insert(batch, batch_state);
        }
        failures
    }

    /// 裏で読んでいた引数 1 つの結果を、そのまとまりに入れる。全部そろったら片付ける（[`Self::finish_arguments`]）
    pub(super) fn argument_read(
        &mut self,
        read: ArgumentRead,
        outcome: Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(batch) = self.argument_batches.batches.get_mut(&read.batch) else {
            return;
        };
        if let Some(slot) = batch.outcomes.get_mut(read.index) {
            *slot = outcome;
        }
        if batch.is_settled()
            && let Some(batch) = self.argument_batches.batches.remove(&read.batch)
        {
            self.finish_arguments(batch, window, cx);
        }
    }

    /// 引数を全部開き終えた（裏で読むものも読み終えた）: 起動のときにあった無題のタブを片付け、開けなかったものを
    /// 知らせ、`zz --wait` の頼みなら待ちを始める。
    ///
    /// 開けなかったものと起動のときの問題（起動のときに戻せなかった前回のタブも）は、ここで、選んでいるタブで
    /// まとめて知らせる（開く途中で知らせると、あとから開いたタブを選んだときに、知らせが選んでいないタブに残る）。
    ///
    /// 起動のときにあった無題のタブ（戻したもの・戻すタブがなくて作ったもの）は、引数で開けたものがあれば、
    /// 中身が空でピン留めしていないものを閉じる（開いたタブと、中身のあるタブだけにする）。何も開けなければ
    /// 残して、そこで知らせる。差分ビューアとして呼ばれて知らせるものがあれば、閉じずに選び直して、そこで知らせる
    /// （差分のタブには知らせを出す場所がなく、無題のタブを閉じると出した知らせも消えるため）
    fn finish_arguments(
        &mut self,
        batch: ArgumentBatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut shown = Vec::new();
        let mut sensitive_failed = false;
        let (mut opened, mut asked) = (false, false);
        for outcome in batch.outcomes {
            match outcome {
                Outcome::Opened => opened = true,
                Outcome::Asked => asked = true,
                Outcome::Failed { message, sensitive } => {
                    sensitive_failed |= sensitive;
                    shown.push(message);
                }
                Outcome::Reading | Outcome::Dropped => {}
            }
        }
        let mut untitled = batch.untitled;
        if batch.startup {
            // 読んでいる間に、起動のときに選んでいた戻したタブを読めずに作った無題のタブも数える
            // （[`Workspace::made_untitled_on_startup`]）
            untitled.append(&mut self.startup_untitled_tabs);
        }
        let startup = Startup {
            untitled,
            notices: !self.startup_problems.is_empty()
                || !self.startup_unopened.messages.is_empty()
                || !shown.is_empty(),
        };
        // 開く前に尋ねているもの（答えはあとで出る）は、まだ開けていない。尋ねているものしかなければ、
        // 無題のタブは答えのあとで片付ける（先に閉じると、やめたときにタブがなくなる）
        if asked && !opened {
            self.hold_startup(startup, window, cx);
        } else {
            self.settle_startup(startup, opened, window, cx);
        }
        // 知らせる順は、起動のときの問題（設定ファイルの誤りなど）、起動のときに戻せなかった前回のタブ、開けなかった
        // 引数（渡された順）。戻せなかった前回のタブは、無題のタブを片付けたあとで取る（片付けてタブを選び直したときに、
        // 起動のときに選んでいたタブを読み終えた続きが終わることがある）
        let unopened = std::mem::take(&mut self.startup_unopened);
        sensitive_failed |= unopened.sensitive;
        let mut notices = std::mem::take(&mut self.startup_problems);
        notices.extend(unopened.messages);
        if self.selection_loads.from_startup {
            // 起動のときに選んでいたタブを、まだ裏で読んでいる: 読み終えてから、戻せなかったタブの知らせを間に入れて
            // 出す（[`Workspace::settle_selection_loads`]。先に出すと、読めずに閉じるタブと一緒に知らせが消える）
            self.startup_notices = StartupNotices::Held {
                problems: notices,
                arguments: shown,
                sensitive: sensitive_failed,
            };
        } else {
            self.startup_notices = StartupNotices::Posted;
            notices.extend(shown);
            self.post_startup_notices(&notices, sensitive_failed, cx);
        }
        match batch.then {
            ArgumentsThen::Nothing => {}
            ArgumentsThen::Wait { handoff, answer } => self.start_wait(&handoff, answer, cx),
        }
    }

    /// 起動のときの知らせ（起動のときの問題・戻せなかった前回のタブ・開けなかった引数）を、選んでいるタブで 1 度に
    /// 出す（なければ何もしない）
    pub(super) fn post_startup_notices(
        &self,
        notices: &[Message],
        sensitive: bool,
        cx: &mut Context<Self>,
    ) {
        if notices.is_empty() {
            return;
        }
        // 機微なファイルを開けなかった知らせの全文（パス）を、trace の行に書かない。読む前の切り替えは、
        // そのあとに開いた・閉じたタブの見直しで戻っているかもしれないので、知らせる直前にもう 1 度切り替える
        // （次の見直しが正しい値に戻す）
        if sensitive {
            crate::logger::set_sensitive_open(true);
        }
        self.post_notice(Shown::joined(notices, Severity::Error), cx);
    }

    /// 起動のときにあった無題のタブを、それぞれ片付ける（[`Self::settle_startup_untitled`]）。`opened` は引数で
    /// 開けたものがあるか
    pub(super) fn settle_startup(
        &mut self,
        startup: Startup,
        opened: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for untitled in startup.untitled {
            self.settle_startup_untitled(untitled, opened, startup.notices, window, cx);
        }
    }

    /// 起動のときにあった無題のタブを、引数を開き終えたあとに閉じる・選ぶ
    /// （決めるのは [`zz_core::cli::Launch::startup_untitled`]）。もうなければ何もしない。選び直しても、タブによらない
    /// パレットは閉じない（[`Self::send_after_read`]）
    fn settle_startup_untitled(
        &mut self,
        untitled: TabId,
        opened: bool,
        notices: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.slots.get(&untitled) else {
            return;
        };
        let untitled_state = if tab_queries::pin_of(self.tabs.tabs(), untitled) == Pin::Pinned {
            UntitledState::Pinned
        } else if slot.is_text_empty(cx) {
            UntitledState::Empty
        } else {
            UntitledState::Written
        };
        let after = AfterArguments {
            opened,
            notices,
            untitled: untitled_state,
        };
        match self.launch.startup_untitled(after) {
            StartupUntitled::Close => {
                self.send_after_read(TabsEvent::Close(untitled, CloseMode::Normal), window, cx);
            }
            StartupUntitled::Select => {
                self.send_after_read(TabsEvent::Select(untitled), window, cx);
            }
            StartupUntitled::Keep => {}
        }
    }

    /// 引数の名前を、開くファイルとカーソルの位置にする。その名前のファイルがあれば名前のまま。
    /// なくて、末尾の `:行` `:行:列` を取った名前のファイルがあれば、位置付き（[`Place::FromName`] のとき）
    pub(super) fn resolve(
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
}

/// 裏で読む引数 1 つ（読み終えたら、まとまりの `index` 番目に結果を入れる: [`Workspace::argument_read`]）
#[derive(Debug, Clone, Copy)]
pub(super) struct ArgumentRead {
    batch: BatchId,
    index: usize,
    /// 読み終えたら置くカーソル
    pub(super) position: Option<Position>,
    /// パスが機微な定義に当たるか（開けなかった知らせの前に、ログを切り替える）
    pub(super) sensitive: bool,
}

impl ArgumentBatch {
    /// 全部の結果がそろったか
    fn is_settled(&self) -> bool {
        !self
            .outcomes
            .iter()
            .any(|outcome| matches!(outcome, Outcome::Reading))
    }
}

/// 渡されたファイルがないときにどうするか: 端末で書いた名前（起動の引数・`zz` コマンド）は、新しいファイルとして
/// 開く（VS Code の `code` と同じ）。Finder などから渡されたもの（[`Place::AsIs`]。あるはずのファイル）は知らせる
const fn if_missing(place: Place) -> IfMissing {
    match place {
        Place::FromName | Place::Line(_) => IfMissing::OpenNew,
        Place::AsIs => IfMissing::Notify,
    }
}

/// 機微な定義に当たるパスを開けなかったときに、端末に出す文（英語。対訳表のキー。パスもわけも書かない。わけは
/// ウインドウの知らせに出す）
const SENSITIVE_FAILURE: &str =
    zz_core::text!("Cannot open a sensitive file (the reason is shown in the window)");

/// パスが機微な言語の定義に当たるか（今の言語の一覧で、パスから引く。絶対パスにできなければ機微に倒す:
/// [`crate::paths::matches_sensitive`]）
fn is_sensitive_path(path: &Path) -> bool {
    crate::paths::matches_sensitive(&crate::languages::current(), path)
}
