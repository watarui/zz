//! 1 つのウインドウ（タイトルバーのタブと、選んでいるタブの画面）。
//!
//! タブの並びは `zz-core` の状態機械（[`Tabs`]）。ここは返った依頼（[`TabsEffect`]）を解釈して、
//! タブごとの画面（[`TabContent`]: 文書の [`DocumentView`] か、テキストのタブの [`TextTab`] か、読み込み中の表示の
//! [`LoadingView`] か、差分の `DiffView`）を出し入れする。
//!
//! このファイルは全体の流れ（作る・開く・状態機械とのやり取り・描画・Action の受け口）だけを持ち、
//! 機能はモジュールに分ける。どれも `impl Workspace` を足す形で、触るフィールドを絞っている。
//! Action の定義は、タブの画面やメニューからも送るので中立の [`crate::actions`] に置く。
//!
//! | モジュール | 役割 | 触るフィールド |
//! |---|---|---|
//! | [`tab_bar`] | タイトルバー・タブの描画・右クリックメニュー | `tabs`（読むだけ）・`tab_bar` |
//! | [`close`] | 閉じる前の確認 | `tabs`（読むだけ） |
//! | [`palette_control`] | パレット（[`crate::palette_view`]）の開閉と、選ばれたことの解釈 | `palette`・`recent_commands`・`config`（読むだけ） |
//! | [`palette_sources`] | ファイルの検索の候補・テーマの選択の反映 | `recent`（読むだけ）・`config` |
//! | [`arguments`] | 起動の引数（ファイル・位置・差分）を開く。起動のときにあった空の無題のタブを閉じる | `startup_problems`・`startup_unopened`・`startup_untitled_tabs`（開き終えたら空にする） |
//! | [`handoff`] | 端末の `zz` が動いている zz に渡したファイルを開き、前に出す・`--wait` の待ち | `waiting` |
//! | [`huge_line`] | いちばん長い行がとても長いファイルを、開く前に尋ねる | `huge_lines` |
//! | [`compare`] | 比較と差分ビューア | `config`（読むだけ） |
//! | [`config_watch`] | 設定の監視と反映 | `config`・`recent`・`keymap` |
//! | [`double_shift`] | Shift 2 回の見張り（すべてを検索を開く） | `double_shift`・`config`（読むだけ） |
//! | [`persist`] | セッションの書き出しと復元 | `persisting`・`session_persister`・`recent` |
//! | [`recent_files`] | 最近使ったファイル | （`Workspace` に触らない） |
//!
//! タブと画面には、下の小さな入口（`content` `documents` `selected_document` `send` `attach_content` `show_error`）を通して触る。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Div, Entity, ExternalPaths,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Task, Window, div,
};
use zz_core::app::closed::ClosedTabs;
use zz_core::app::deferred_load::{self, FailedTab, LoadFailure, LoadPurpose, Selection};
use zz_core::app::document::{
    DiskStamp, Document, DocumentEvent, DocumentNotice, HugeLine, KnownDisk, ReadTicket,
};
use zz_core::app::key_list;
use zz_core::app::palette_choices::PaletteChoices;
use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::app::status_notice::Severity;
use zz_core::app::tab_queries::Others;
use zz_core::app::tabs::{CloseMode, Tab, TabId, Tabs, TabsEffect, TabsEvent};
use zz_core::cli::{self, Launch};
use zz_core::config::{AppConfig, KeyStyle, NonBlank};
use zz_core::encoding::DecodedFile;
use zz_core::i18n::Message;
use zz_core::message;
use zz_core::text::RopeText;
use zz_core::vim::{Overwrite, TabRequest, Toggle, VimOption};

// 機能ごとのモジュールは、この取り込みを通して `super::actions::…` で使う
use crate::actions::{
    self, CloseOtherTabs, CloseTab, CloseTabsToRight, CopyPath, NewTab, NextTab, OpenFile, OpenLog,
    OpenRecent, OpenSettings, OpenSyntaxFolder, OpenThemesFolder, PreviousTab, Quit, ReloadFile,
    ReopenClosedTab, RevealInFileManager, Save, SaveAs, SaveOverwriting, TogglePin, ToggleVim,
};
use crate::document_view::{DocumentView, DocumentViewEvent};
use crate::host::{FileRead, Host, HostFuture, ReadAs, Reveal, WriteOutcome, WriteWatch};
use crate::host::{Session, SessionTab};
use crate::loading_view::LoadingView;
use crate::notices::Shown;
use crate::status_parts::FileOp;
use crate::tab_content::TabContent;
use crate::text_tab::{TextTab, TextTabEvent};
use crate::theme::UiFallbacks as _;

mod arguments;
mod close;
mod compare;
mod config_watch;
mod double_shift;
mod exit_wait;
mod handoff;
mod huge_line;
mod palette_control;
mod palette_sources;
mod persist;
mod recent_files;
mod tab_bar;
mod tab_slot;
#[cfg(test)]
mod ui_tests;
mod write_all;
mod zz_command;

use double_shift::DoubleShiftWatch;
use huge_line::{HugeLineQueue, Opening};
use palette_control::OpenPalette;
use recent_files::RecentFilesTracker;
use tab_bar::TabBarState;
use tab_slot::{Deferred, TabSlot};

/// まだ画面を作っていないタブを開けなかったわけ（[`Workspace::load_deferred`]）
enum Unopened {
    /// 開けない（ファイルを読めないなど）。選んでいたなら、タブを閉じる。`kept` は、開く前に残した本文を戻せなかった
    /// 知らせ（壊れた本文を移した先など）で、開けなかったことと一緒に知らせる
    Failed {
        message: Message,
        kept: Option<Message>,
    },
    /// 残した本文を今は読めない（一時的かもしれない）。タブはそのまま残し、もう 1 度選ばれたら読み直す
    Postponed(Message),
}

impl Unopened {
    /// 知らせる文（残した本文を戻せなかった知らせがあれば、その後ろに開けなかったこと）
    fn into_messages(self) -> Vec<Message> {
        match self {
            Self::Failed { message, kept } => kept.into_iter().chain([message]).collect(),
            Self::Postponed(message) => vec![message],
        }
    }

    /// 読めなかったわけ（Core が、タブをどうするかを決める: [`deferred_load::after_failed_load`]）
    const fn failure(&self) -> LoadFailure {
        match self {
            Self::Failed { .. } => LoadFailure::Unreadable,
            Self::Postponed(_) => LoadFailure::Postponed,
        }
    }
}

/// 読み込めなかったタブの知らせ（[`SelectionLoads`]。知らせるのは [`Workspace::post_unopened`]）
#[derive(Default)]
struct UnopenedTabs {
    /// 読み込めなかったタブごとの知らせる文
    messages: Vec<Message>,
}

impl UnopenedTabs {
    fn push(&mut self, message: Message) {
        self.messages.push(message);
    }

    fn extend(&mut self, other: Self) {
        self.messages.extend(other.messages);
    }
}

/// まだ画面を作っていないタブを、裏で読み終えたあとにすること（[`Workspace::load_deferred`]）
enum AfterLoad {
    /// 選んだので見せる
    Show,
    /// `:wa`（`:wa!`）で書く。書かなかったら `:wa` がまとめて知らせる
    Write(Overwrite, crate::document_view::BatchReport),
    /// 比べる相手にする: 読めたら、頼んだときの選んでいたタブ（変更後）の中身と比べて、差分ビューアを開く
    Compare(compare::Compared),
}

impl AfterLoad {
    /// 何のために読んだか（読めなかったときに、タブをどうするかを決める）
    const fn purpose(&self) -> LoadPurpose {
        match self {
            Self::Show => LoadPurpose::Show,
            Self::Write(..) | Self::Compare(_) => LoadPurpose::Command,
        }
    }
}

/// 読み込み中と出した仮の画面（文書の画面）か読み込み中の表示（テキストのタブで開くとき）と、そこで始めた読み込みの
/// 番号。読み終えたときに、タブがまだその画面で、その読み込みを待っているかを見る（読んでいる間に閉じた・ほかの
/// 読み込みに替わったなら、結果を当てない）
#[derive(Clone, Copy)]
struct Placeholder {
    view: gpui_kit::EntityId,
    ticket: Option<ReadTicket>,
}

impl Placeholder {
    /// 開く・戻す読み込みを始めた仮の画面か読み込み中の表示 `content`（仮の画面は、ここで読み込みを始める:
    /// [`DocumentView::start_loading`]。読み込み中の表示は、作ったときに始めてある）。テキストのタブ・差分の
    /// タブなら `None`
    fn start(content: &TabContent, window: &mut Window, cx: &mut App) -> Option<Self> {
        match content {
            TabContent::Document(view) => Some(Self {
                ticket: view.update(cx, |view, cx| view.start_loading(window, cx)),
                view: view.entity_id(),
            }),
            TabContent::Loading(view) => Some(Self {
                ticket: view.read(cx).read_ticket(),
                view: view.entity_id(),
            }),
            TabContent::Text(_) | TabContent::Diff(_) => None,
        }
    }

    /// タブの中身 `content` が、まだこの仮の画面か読み込み中の表示で、この読み込みを待っているか
    fn awaited_by(self, content: Option<&TabContent>, cx: &App) -> bool {
        match content {
            Some(TabContent::Document(view)) => {
                view.entity_id() == self.view && view.read(cx).read_ticket() == self.ticket
            }
            Some(TabContent::Loading(view)) => {
                view.entity_id() == self.view && view.read(cx).read_ticket() == self.ticket
            }
            Some(TabContent::Text(_) | TabContent::Diff(_)) | None => false,
        }
    }
}

/// 裏で読み終えた、まだ画面を作っていなかったタブ（[`Workspace::load_deferred`]）
struct DeferredRead {
    id: TabId,
    /// 読み込み中と出した仮の画面（読んでいる間に閉じたかを見る）
    placeholder: Placeholder,
    then: AfterLoad,
    loaded: Result<Loaded, Unopened>,
}

/// 読めた、まだ画面を作っていなかったタブ: 開くものと、残した本文を戻せなかったなら知らせる文
struct Loaded {
    open: Open,
    problem: Option<Message>,
}

/// 選んだ、まだ画面を作っていないタブを裏で読んでいる間の記録。読めなかったタブを閉じて次を選び、今は読めない
/// タブを飛ばしてほかを選ぶ間（続けて選んだタブも同じ記録に足す）、読めなかったタブの知らせを貯める。読みかけがなく、
/// 選んでいるタブが画面を作ってあるタブになったら終わり、貯めた知らせを 1 度に出す
/// （[`Workspace::settle_selection_loads`]）
#[derive(Default)]
struct SelectionLoads {
    /// 選んだときに読み始めて、まだ読み終えていないタブ
    pending: Vec<TabId>,
    /// 読めなかったタブの知らせ
    unopened: UnopenedTabs,
    /// 今は読めなかったタブ（終わるまで選び直さない。同じ知らせを並べず、同じ本文を読み直さない）
    postponed: Vec<TabId>,
    /// 起動のときに選んでいたタブから始まった（知らせは、引数を開き終えてから出す: [`StartupNotices`]）
    from_startup: bool,
}

/// 起動のときの知らせ（起動のときの問題・戻せなかった前回のタブ・開けなかった引数）を出したか
/// （[`Workspace::open_arguments`]）
#[derive(Default)]
enum StartupNotices {
    /// 引数をまだ開き終えていない（起動のときに選んでいたタブを読めなかった知らせは `startup_unopened` に貯める）
    #[default]
    BeforeArguments,
    /// 引数を開き終えたが、起動のときに選んでいたタブをまだ裏で読んでいる。読み終えたら、読めなかったタブの知らせを
    /// 間に入れて 1 度に出す（先に出すと、読めずに閉じるタブと一緒に知らせが消える）
    Held {
        problems: Vec<Message>,
        arguments: Vec<Message>,
    },
    /// 出した
    Posted,
}

/// まだ読んでいるもの 1 つ（[`Workspace::still_reading`]）
#[cfg(any(test, feature = "scene-player"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StillReading {
    /// 起動の引数を、まだタブに出していない（`ファイル:行` の形の名前を I/O ワーカーで調べている）
    Arguments,
    /// 読み込み中のタブ（ファイルを開く・戻したタブを読む・差分の引数のファイルを読む途中と、頼んだ読み直し）。
    /// 文書のタブと読み込み中の表示は読んでいるファイルのパス（無題のタブを戻しているときは `None`）、差分のタブは
    /// `None`
    Tab(Option<PathBuf>),
}

pub struct Workspace {
    /// 今の設定（設定ファイルの値に、実行中に切り替えた [`Self::keymap`] を重ねたもの）
    config: AppConfig,
    /// 実行中に切り替えたキーの流儀（`ToggleVim`）。設定ファイルは書き換えないので、
    /// 読み直した設定の上に重ねる（`None` なら設定ファイルに従う）
    keymap: Option<KeyStyle>,
    /// テーマのパレットで決めて、設定ファイルに書いたテーマ。それで起きた設定の読み直しでは `Settings reloaded` を
    /// 出さない（テーマを替えたという知らせを残す）。読み直したら・書けなかったら空にする
    written_theme: Option<NonBlank>,
    /// ファイル・設定・データフォルダへの入口（テストでは記憶だけのもの）
    host: Arc<dyn Host>,
    /// タブの並びと選択（状態機械）
    tabs: Tabs,
    /// タブごとの画面（まだ作っていないタブは保存しておいた中身）。`tabs` のタブと 1 対 1
    /// （[`Self::attach_content`] で足し、`TabsEffect::Discard` で外す）
    slots: HashMap<TabId, TabSlot>,
    /// 最後に作った ID（同じ ID を作らないように）
    last_id: u128,
    /// タブの並びの横スクロール
    tab_bar: TabBarState,
    /// 開いているパレット
    palette: Option<OpenPalette>,
    /// 最近使ったファイル（パレットとメニューから開き直す）
    recent: RecentFilesTracker,
    /// パレットから最近実行したコマンド（パレットを開いたときに上に並べる）
    recent_commands: RecentCommands,
    /// すべてを検索で打った文字と選んだ候補（選ぶたびに覚えて保存する）
    palette_choices: PaletteChoices,
    /// Shift 2 回の見張り（ウインドウに 1 つ）
    double_shift: DoubleShiftWatch,
    /// この起動の間に閉じた、ファイルのあるタブ（開き直すために覚える。セッションには残さない）
    closed: ClosedTabs,
    /// セッションの書き出しを待っている処理
    persisting: Option<Task<()>>,
    /// セッションの書き出しを順に通す（裏のスレッドと終了するときの書き出しが重なっても壊さない）
    session_persister: Arc<persist::SessionPersister>,
    /// 起動の種類。セッションを持たない起動（差分ビューア・ほかの zz がセッションを使っている）なら、セッションを
    /// 戻さず、書き出しもしない（[`Launch::keeps_session`]）
    launch: Launch,
    /// 起動のときの問題（まだ知らせていないもの）。引数を開き終えたあとに、そのとき選んでいるタブで 1 度だけ
    /// 知らせて忘れる（[`Self::open_arguments`]。先に知らせると、開いたタブを選んだときに見えなくなり、
    /// 知らせ直すとログに 2 行出るため）
    startup_problems: Vec<Message>,
    /// 起動のときに選んでいた前回のタブを戻せなかった知らせ（まだ知らせていないもの）。起動のときの問題と同じく、
    /// 引数を開き終えたあとに、そのとき選んでいるタブで 1 度だけ知らせる（[`Self::open_arguments`]。すぐに
    /// 知らせると、引数で開いたタブが前面になって見えなくなる。戻せなかったときに作った無題のタブは、引数で
    /// 開けたものがあれば閉じるので、知らせごと消える）
    startup_unopened: UnopenedTabs,
    /// 起動のときの知らせを出したか（起動のときに選んでいたタブを裏で読んでいる間は、引数を開き終えても待つ）
    startup_notices: StartupNotices,
    /// 選んだ、まだ画面を作っていないタブを裏で読んでいる間の記録
    selection_loads: SelectionLoads,
    /// 読み込んでいるタブに、読み終えたら置くカーソル（起動の引数・`zz` コマンドの `ファイル:行` で、まだ画面を作って
    /// いないタブを選んだ: [`Self::go_to_position`]）
    positions_after_load: HashMap<TabId, cli::Position>,
    /// 起動のときにあった無題のタブ（セッションから戻したもの・戻すタブがなくて作ったもの）。
    /// 引数を開き終えたら、それぞれ閉じるかを決めて忘れる（[`Self::open_arguments`]）
    startup_untitled_tabs: Vec<TabId>,
    /// 開く前に尋ねるファイル（いちばん長い行がとても長いもの）の列
    huge_lines: HugeLineQueue,
    /// 端末の `zz --wait` の待ち（[`handoff`]）
    waiting: handoff::Waiting,
    /// 裏で読んでいる、渡された引数のまとまり（[`arguments`]）
    argument_batches: arguments::ArgumentBatches,
    /// 書いている保存を書き終えるのを待っている、閉じる依頼（[`close`]）
    closing_after_writing: Vec<close::CloseAfterWriting>,
    /// 閉じたタブが裏で書いている保存（書き終えたものは見るときに忘れる）。終了するとき・ウインドウを閉じるときに、
    /// 開いているタブの保存と一緒に待つ（[`close`]）
    writes_after_close: Vec<WriteOutcome>,
    /// ウインドウを閉じる前の、書き終えるのを待つ段と覆い（[`close`]）
    exit_wait: exit_wait::ExitWait,
    /// 終了するとき・ウインドウを閉じるときに頼んだ、設定・データのフォルダの書く仕事の終わり（閉じる前に待つ:
    /// [`close`]）
    exit_data_writes: exit_wait::ExitDataWrites,
    /// 前の起動が残した保存の一時ファイルのうち、まだ消せていないもの（はじめは戻したセッションのもの。消し終えたら
    /// 消せずに残ったもの）。セッションに書き出し、次の起動でもう 1 度消す（[`persist`]）
    save_temporaries: Vec<PathBuf>,
    /// 最後に書き出したセッションの、タブごとの中身。裏で保存を書いているタブは、書き終えるまでこれを書き出す
    /// （[`persist`]）
    last_session_tabs: HashMap<TabId, SessionTab>,
    _lifecycle: [Subscription; 4],
    /// 設定ファイルが変わったら読み直す処理
    _watching_config: Task<()>,
    /// ステータスバーで知らせたこと（古い順。画面を出さないテストで確かめる）
    #[cfg(test)]
    notices_shown: std::cell::RefCell<Vec<String>>,
    /// 作った文書の画面の数（設定 `text_pane` を入れたら作らないことを、画面を出さないテストで確かめる）
    #[cfg(test)]
    document_views_made: usize,
}

/// ファイルの名前として書かれたか。末尾が `/` の名前（フォルダのつもり）と `..` で終わる名前は違う（新しいファイル
/// として開いても、保存で書けないため）
fn names_a_file(path: &Path) -> bool {
    path.file_name().is_some() && !path.as_os_str().as_encoded_bytes().ends_with(b"/")
}

/// 開くファイルがないときにどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IfMissing {
    /// 空の新しいファイルとして開く（保存したらできる）。起動の引数・`zz` コマンドから渡されたファイル・`:e`
    OpenNew,
    /// 開けないと知らせる（ほかの入口: 最近使ったファイル・閉じたタブを開き直す・ドロップなど）
    Notify,
}

/// 裏で読み終えたファイル（[`Workspace::open_in_background`]）: 仮の画面を出したタブと、その画面（読んでいる間に
/// 閉じたかを見る）、読んだパスと結果
struct Read {
    id: TabId,
    placeholder: Placeholder,
    path: PathBuf,
    missing: IfMissing,
    /// 何のために開いたか（読み終えたあとの知らせ方）
    purpose: ReadFor,
    /// 読んだもの（読む前に取ったディスクの印と、解いたパスも）
    result: FileRead,
}

/// 選んでいるタブを見せたきっかけ（パレットを閉じるか・フォーカスを置くかを決める: [`Workspace::show_selected`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabShown {
    /// ほかのタブへ移った・タブを開いた・閉じた（下の 2 つでないもの）
    Switched,
    /// ファイル・引数を開く途中の結果で、ほかのタブを選び直した（開けなかった仮のタブを閉じた・起動のときの無題の
    /// タブを片付けた）
    Reselected,
}

/// 裏で読んで開くファイルを、何のために開いたか（[`Workspace::open_in_background`]）
#[derive(Debug, Clone, Copy)]
enum ReadFor {
    /// ふつうに開く（開けなければ、すぐ知らせる）
    Open,
    /// 渡された引数（起動の引数・`zz` コマンド・このアプリで開く）。結果は引数のまとまりに返し、知らせるのは
    /// まとまりを全部読み終えてから（[`Workspace::argument_read`]）
    Argument(arguments::ArgumentRead),
}

impl ReadFor {
    /// 開いたらカーソルを置く位置（引数の `ファイル:行`）
    const fn position(self) -> Option<cli::Position> {
        match self {
            Self::Argument(argument) => argument.position,
            Self::Open => None,
        }
    }
}

/// タブの中身の種類（[`Workspace::text_tab_of`]）
enum TabKind {
    /// テキストのタブ（本文の画面）で開く
    Text(Box<crate::text_tab::Opened>),
    /// テキストのタブで開くファイル・戻したタブを読む間の、読み込み中の表示（付帯情報は仮のもの）
    Loading(Box<Document>),
    /// 文書の画面で開く
    Document(Open),
}

/// 開くもの
pub enum Open {
    Untitled,
    /// キーの一覧（Markdown の中身。読むだけの使い捨てのタブで見せる）
    Keys(String),
    /// 読んだファイル（[`Workspace::opening`]）
    File {
        path: PathBuf,
        loaded: DecodedFile,
        /// 読む前に取ったディスクの印か、ファイルがなかった（新しいファイル。`loaded` は空の中身）こと
        disk: KnownDisk,
    },
    /// 保存しておいたタブ（付帯情報は大きいので箱に入れる。ほかの形の大きさをそろえる）
    Restored {
        document: Box<Document>,
        text: Arc<str>,
        cursor: usize,
        /// いちばん上に見えていた行（テキストのタブだけが使う）
        top_line: usize,
    },
    /// 読み込み中と出す仮の画面（空の中身。[`DocumentView::placeholder`]）。付帯情報は、ファイルを開くならパスで
    /// 決めた言語で作ったもの、戻したタブなら保存しておいたもの。読み終えたら、同じ画面に読んだもの（[`Self::File`]・
    /// [`Self::Restored`]）を入れる（[`Workspace::populate`]）。テキストのタブで開くときは、仮の画面の代わりに
    /// 読み込み中の表示（[`LoadingView`]）を出し、読み終えたらテキストのタブに差し替える
    Placeholder(Box<Document>),
}

/// まだ画面を作っていなかったタブを読む（I/O ワーカーで: [`Workspace::load_deferred`]）。本文のファイルを読み、
/// 本文を持たないタブは保存済みのファイルを読み直す（保存していない変更のあるタブも、記録を作り直すために読むことが
/// ある: [`persist::file_to_read`]）。ディスクの印は読む前に取る（保存していない変更を残したタブは、セッションに
/// 残した印のまま）。読んだファイルの解いたパスは、読む仕事が解いたパスの表に覚える
async fn read_deferred(
    host: &dyn Host,
    id: TabId,
    deferred: &Deferred,
) -> Result<Loaded, Unopened> {
    let text = match deferred.text_file() {
        Some(file) => Some(host.read_session_text(file).await),
        None => None,
    };
    let opening = match deferred.opening(text) {
        Ok(opening) => opening,
        Err(message) => {
            log::warn!("session.tab_postponed tab={}", id.get());
            return Err(Unopened::Postponed(message));
        }
    };
    let problem = opening.problem;
    let read = match persist::file_to_read(&opening.session_tab) {
        Some((path, encoding)) => Some(host.read_file(&path, ReadAs::Like(encoding)).await),
        None => None,
    };
    match persist::open_from_session(opening.session_tab, read) {
        Ok(open) => Ok(Loaded { open, problem }),
        // 残した本文を戻せず（壊れていて移した・なかった）、ディスクのファイルも開けなかった: 戻せなかったこと（移した
        // 先）も知らせる
        Err(message) => Err(Unopened::Failed {
            message,
            kept: problem,
        }),
    }
}

/// 起動のときに読んだ、前の起動から残っているもの（[`Workspace::new`] に渡す）
pub struct Remembered {
    /// 戻すセッション（読まなかった・なかったときは `None`）
    pub session: Option<Session>,
    /// 最近使ったファイル
    pub recent: RecentFiles,
    /// パレットで最近実行したコマンド
    pub recent_commands: RecentCommands,
    /// すべてを検索で打った文字と選んだ候補
    pub palette_choices: PaletteChoices,
}

impl Remembered {
    /// 最近使ったファイルとコマンドと、すべてを検索で選んだ候補を読み（I/O ワーカーの仕事を待つ）、`session` と合わせる。待つので、ウインドウを
    /// 出す前の起動の準備（とテスト）だけが呼ぶ
    pub fn read(session: Option<Session>, host: &dyn Host) -> Self {
        smol::block_on(async {
            Self {
                session,
                recent: host.read_recent(RecentFiles::LIMIT).await,
                recent_commands: host.read_recent_commands().await,
                palette_choices: host.read_palette_choices().await,
            }
        })
    }
}

impl Workspace {
    /// 保存しておいたセッションがあれば戻し、なければ空の無題のタブで始める（中身が空の無題のタブは、
    /// 戻したものも作ったものも、引数で開けたものがあれば閉じる: [`Self::open_arguments`]）。
    /// 戻すときは、選んでいるタブだけファイルを読んで画面を作る（ほかは選ばれたときに）。
    /// `problems` と、選んでいたタブを戻せなかった知らせは覚えておき、起動の引数を開き終えたとき
    /// （[`Self::open_arguments`]。引数がなくても、ウインドウを作った続きで 1 度呼ぶ）に、そのとき選んでいるタブの
    /// ステータスバーに出す
    pub fn new(
        config: AppConfig,
        remembered: Remembered,
        launch: Launch,
        problems: &[Message],
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // 並びを戻して、選んでいるタブの画面を作り終えるまで
        let restoring = crate::instrument::span("session.restore");
        let Remembered {
            session,
            recent,
            recent_commands,
            palette_choices,
        } = remembered;
        let session = session.filter(|_| launch.keeps_session());
        let from_session = session.is_some();
        let save_temporaries = session
            .as_ref()
            .map_or_else(Vec::new, |session| session.save_temporaries.clone());
        let (tabs, restored) = persist::restore(session);
        let restored_tabs = restored.len();
        crate::theme::apply(&config, window, cx);
        let last_id = tabs
            .tabs()
            .iter()
            .map(|tab| tab.id.get())
            .max()
            .unwrap_or(0);
        let mut this = Self {
            tabs,
            slots: HashMap::new(),
            last_id,
            tab_bar: TabBarState::new(),
            palette: None,
            recent: RecentFilesTracker::new(recent, host.clone()),
            recent_commands,
            palette_choices,
            double_shift: DoubleShiftWatch::new(window, cx),
            closed: ClosedTabs::default(),
            persisting: None,
            session_persister: Arc::default(),
            launch,
            startup_problems: problems.to_vec(),
            startup_unopened: UnopenedTabs::default(),
            startup_notices: StartupNotices::default(),
            selection_loads: SelectionLoads::default(),
            positions_after_load: HashMap::new(),
            startup_untitled_tabs: Vec::new(),
            huge_lines: HugeLineQueue::default(),
            waiting: handoff::Waiting::default(),
            argument_batches: arguments::ArgumentBatches::default(),
            closing_after_writing: Vec::new(),
            writes_after_close: Vec::new(),
            exit_wait: exit_wait::ExitWait::default(),
            exit_data_writes: exit_wait::ExitDataWrites::default(),
            save_temporaries,
            last_session_tabs: HashMap::new(),
            _lifecycle: Self::lifecycle(window, cx),
            _watching_config: config_watch::watch_config(host.clone(), window, cx),
            config,
            keymap: None,
            written_theme: None,
            host,
            #[cfg(test)]
            notices_shown: std::cell::RefCell::default(),
            #[cfg(test)]
            document_views_made: 0,
        };
        for session_tab in restored {
            let id = session_tab.tab.id;
            let deferred = Deferred::new(session_tab);
            this.slots.insert(id, TabSlot::Deferred(deferred));
        }
        if this.slots.is_empty() {
            this.insert_document(this.tabs.selected(), Open::Untitled, window, cx);
        }
        // 選んでいるタブを裏で読み始める（戻したタブがどれも読めなければ、空の無題のタブを作る）。読めなかったタブは、
        // 引数を開き終えてから知らせる
        this.selection_loads.from_startup = true;
        this.load_selected(window, cx);
        // 前の起動が残した保存の一時ファイルを、裏で消す
        this.remove_save_temporaries(cx);
        if from_session {
            // 戻したタブの数と、そのうちまだ読み込んでいない（選ばれたときに読む）タブの数
            let deferred = this
                .slots
                .values()
                .filter(|slot| matches!(slot, TabSlot::Deferred(_)))
                .count();
            log::info!("session.restored tabs={restored_tabs} deferred={deferred}");
        }
        // 起動のときにあった無題のタブ（保存先のない文書のタブ）。作ったものも戻したものも同じに扱う
        this.startup_untitled_tabs = this
            .slots_in_order()
            .filter(|(_, slot)| slot.is_document() && slot.path(cx).is_none())
            .map(|(tab, _)| tab.id)
            .collect();
        drop(restoring);
        this.remember_open_files(cx);
        this.recent.refresh_menus(cx);
        // `problems` はここでは知らせない。引数を開き終えたとき（[`Self::open_arguments`]）に、そのとき選んでいる
        // タブで 1 度だけ知らせる（ここでも知らせると、同じ知らせがログに 2 行出る）
        this.focus_selected(window, cx);
        this
    }

    /// ウインドウと一緒に生きる購読
    fn lifecycle(window: &mut Window, cx: &mut Context<Self>) -> [Subscription; 4] {
        // ウインドウを閉じようとしたとき（OS の閉じるボタンなど）。失うものがあれば確かめてから
        // （[`Self::may_close_window`]）
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close_window(window, cx))
                .unwrap_or(true)
        });
        [
            // OS の外観（ライト / ダーク）が変わったら合わせる
            cx.observe_window_appearance(window, |this, window, cx| {
                crate::theme::apply(&this.config, window, cx);
            }),
            // ウインドウが前に来たら、選んでいるタブを選び直したことにする（git の状態を読み直す）
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    return;
                }
                match this.selected_content().cloned() {
                    Some(TabContent::Document(view)) => {
                        view.update(cx, |view, cx| view.returned(window, cx));
                    }
                    Some(TabContent::Text(tab)) => {
                        tab.update(cx, |tab, cx| tab.returned(window, cx));
                    }
                    Some(TabContent::Loading(_) | TabContent::Diff(_)) | None => {}
                }
            }),
            // ウインドウが消えるとき（Workspace が消えるとき）と終了するとき: 閉じる前に待ち終えていなければ（ウインドウを
            // 直に消した・OS から直に終了を頼まれた）、裏で書いている保存を上限までブロックして待ち、終わる前の書き出し
            // （`--wait` の返事・セッション・クリップボード）を頼んで、同じ上限まで待つ（尋ねる先は
            // もうない。GPUI は終了の Future を少ししか待たない）
            cx.on_release(Self::finish_on_exit),
            cx.on_app_quit(|this, cx| {
                this.finish_on_exit(cx);
                async {}
            }),
        ]
    }

    // ---- 開く ----

    /// 新しいタブで開く。同じファイルを開いていれば、そのタブを選ぶ。開いたファイルは最近使ったファイルの先頭に
    /// 出す
    pub fn open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        let mut opened = None;
        if let Open::File { path, .. } = &open {
            if self.select_open_file(path, window, cx) {
                return;
            }
            opened = Some(path.clone());
        }
        let id = self.next_id();
        self.insert_document(id, open, window, cx);
        let remembers = self
            .content(id)
            .is_some_and(|content| content.remembers_as_recent(cx));
        if let Some(path) = opened
            && remembers
        {
            self.recent.touch(&path, cx);
        }
        self.send(TabsEvent::Open(id), window, cx);
    }

    /// 読んだもの `loaded`（読む前の印 `disk`）を、開くもの（[`Open::File`]）にする。ファイルがなく（`NotFound`）、
    /// `missing` が [`IfMissing::OpenNew`] なら、空の新しいファイルとして開くもの（[`KnownDisk::Absent`]。文字コードは
    /// UTF-8）にする。
    /// 名前は絶対パスにするだけで、`.` `..` もシンボリックリンクも解かない（保存先はそのまま）
    fn opening(
        path: &Path,
        missing: IfMissing,
        disk: Option<DiskStamp>,
        loaded: Result<DecodedFile, crate::host::LoadError>,
    ) -> Result<Open, Message> {
        let failed =
            |error: &dyn std::fmt::Display| message!("Cannot open {}: {}", path.display(), error);
        match loaded {
            // 相対パスで開いても、保存先がずれないように絶対パスにしておく
            Ok(loaded) => Ok(Open::File {
                path: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
                loaded,
                disk: KnownDisk::from(disk),
            }),
            Err(crate::host::LoadError::Io(error))
                if missing == IfMissing::OpenNew
                    && error.kind() == std::io::ErrorKind::NotFound
                    && names_a_file(path) =>
            {
                let path = std::path::absolute(path).map_err(|error| failed(&error))?;
                log::info!("file.opened_new name={}", crate::logger::file_value(&path));
                Ok(Open::File {
                    path,
                    loaded: DecodedFile::empty(),
                    disk: KnownDisk::Absent,
                })
            }
            Err(error) => Err(failed(&error)),
        }
    }

    /// ファイルを読んでタブで開く。読めなければ選んでいるタブで知らせる（[`Self::open_or_select`]）
    pub fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path_or(path, IfMissing::Notify, window, cx);
    }

    /// [`Self::open_path`] と同じく開く。ファイルがないときは `missing` に従う（`:e` は新しいファイルとして開く）。
    /// 開いているファイル・尋ねているファイルでなければ、タブをすぐ出して裏で読む（[`Self::open_in_background`]）
    fn open_path_or(
        &mut self,
        path: &Path,
        missing: IfMissing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.select_open_file(path, window, cx) || self.waiting_to_open(path, None) {
            return;
        }
        self.open_in_background(path, missing, ReadFor::Open, window, cx);
    }

    /// タブをすぐ出し（読み終えるまでは、空の中身で読み込み中と出し、編集と保存を止める仮の画面。テキストのタブで
    /// 開くときは、キーを受けない読み込み中の表示）、I/O ワーカーでパスを解いてから（[`Self::probed`]。別の名前で
    /// 開いている同じファイルなら、読まずにそのタブを選ぶ）ファイルを読む。読めたら、同じ画面に読んだものを入れる
    /// （テキストのタブで開くときは、テキストのタブに差し替える: [`Self::read_in_background`]）
    fn open_in_background(
        &mut self,
        path: &Path,
        missing: IfMissing,
        purpose: ReadFor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let id = self.next_id();
        let placeholder = crate::document_view::file_placeholder(path.clone());
        self.insert_document(id, Open::Placeholder(Box::new(placeholder)), window, cx);
        let Some(content) = self.content(id).cloned() else {
            return;
        };
        let Some(placeholder) = Placeholder::start(&content, window, cx) else {
            return;
        };
        self.send(TabsEvent::Open(id), window, cx);
        log::debug!("file.open_started tab={}", id.get());
        let host = self.host.clone();
        let probing = host.probe(&path);
        cx.spawn_in(window, async move |this, cx| {
            // 調べる仕事が、解いたパスを解いたパスの表に覚える
            probing.await;
            let reads = this.update_in(cx, |this, window, cx| {
                this.probed(id, placeholder, &path, purpose, window, cx)
            });
            if !matches!(reads, Ok(true)) {
                return;
            }
            let read = host.read_file(&path, ReadAs::Detect).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let read = Read {
                    id,
                    placeholder,
                    path,
                    missing,
                    purpose,
                    result: read,
                };
                this.read_in_background(read, window, cx);
            });
        })
        .detach();
    }

    /// 開くファイル `path` のパスを解き終えた（[`Self::open_in_background`]。解いたパスは解いたパスの表にある）: 同じ
    /// ファイルを別の名前で開いているタブがあれば、仮のタブを閉じてそのタブにする（仮のタブを選んでいたなら選び、最近
    /// 使ったファイルの先頭に出し、引数の位置があればカーソルを置く）。尋ねているファイル（いちばん長い行がとても長い）
    /// なら、位置だけを覚え直して仮のタブを閉じる。どちらでもなければ、読む仕事を頼むので `true`。解いている間に仮の
    /// タブを閉じていたら、何もせずに `false`
    fn probed(
        &mut self,
        id: TabId,
        placeholder: Placeholder,
        path: &Path,
        purpose: ReadFor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !placeholder.awaited_by(self.content(id), cx) {
            self.open_dropped(purpose, window, cx);
            return false;
        }
        let position = purpose.position();
        let same = self.tabs_of_file(path, cx).find(|&(tab, _)| tab != id);
        let outcome = if let Some((other, opened)) = same {
            log::debug!("file.open_same_file tab={}", other.get());
            let selected = self.tabs.selected() == id;
            self.close_placeholder(id, window, cx);
            if self
                .slots
                .get(&other)
                .is_some_and(|slot| slot.remembers_as_recent(cx))
            {
                self.recent.touch(&opened, cx);
            }
            if selected {
                self.send_after_read(TabsEvent::Select(other), window, cx);
            }
            if let Some(position) = position {
                self.go_to_position(path, position, window, cx);
            }
            arguments::Outcome::Opened
        } else if self.waiting_to_open(path, position) {
            self.close_placeholder(id, window, cx);
            arguments::Outcome::Asked
        } else {
            return true;
        };
        if let ReadFor::Argument(argument) = purpose {
            self.argument_read(argument, outcome, window, cx);
        }
        false
    }

    /// 開くファイルを読み終える前に、仮のタブを閉じていた。渡された引数なら、結果を引数のまとまりに返す
    fn open_dropped(&mut self, purpose: ReadFor, window: &mut Window, cx: &mut Context<Self>) {
        log::debug!("file.open_dropped reason=closed");
        if let ReadFor::Argument(argument) = purpose {
            self.argument_read(argument, arguments::Outcome::Dropped, window, cx);
        }
    }

    /// 裏で読み終えた（[`Self::open_in_background`]）: 仮の画面に、読んだものを入れる（[`Self::populate`]。画面は
    /// 作り直さず、フォーカスも置き直さない。読み込み中の表示なら、テキストのタブに差し替える）。読めなければ仮のタブを
    /// 閉じて知らせる。いちばん長い行がとても長ければ、仮のタブを閉じて尋ねる（開くのは答えのあと）。読んでいる間に
    /// 仮のタブを閉じていたら、何もしない。渡された引数なら、知らせずに結果を引数のまとまりに返す
    /// （[`Self::argument_read`]。読めたらカーソルも置く）
    fn read_in_background(&mut self, read: Read, window: &mut Window, cx: &mut Context<Self>) {
        if !read.placeholder.awaited_by(self.content(read.id), cx) {
            self.open_dropped(read.purpose, window, cx);
            return;
        }
        let opened = Self::opening(
            &read.path,
            read.missing,
            read.result.stamp,
            read.result.file,
        );
        let huge = matches!(&opened, Ok(Open::File { loaded, .. }) if HugeLine::of(&loaded.text).is_some());
        let position = read.purpose.position();
        let outcome = match opened {
            Ok(open) if !huge => {
                self.populate(read.id, open, position, window, cx);
                // 中身を入れた画面か、差し替えたテキストのタブに尋ねる
                if self
                    .content(read.id)
                    .is_some_and(|content| content.remembers_as_recent(cx))
                {
                    self.recent.touch(&read.path, cx);
                }
                self.schedule_persist(cx);
                cx.notify();
                arguments::Outcome::Opened
            }
            Ok(open) => {
                self.close_placeholder(read.id, window, cx);
                match self.open_read(open, position, window, cx) {
                    Opening::Opened => arguments::Outcome::Opened,
                    Opening::Asked => arguments::Outcome::Asked,
                }
            }
            Err(message) => {
                self.close_placeholder(read.id, window, cx);
                match read.purpose {
                    ReadFor::Open => self.show_error(&message, cx),
                    // 文面はフォルダの名前を含むので、ふだんも残る行にはファイルの名前だけを書く。開けないのは
                    // 外の事情（ない・読めない）なので warn。知らせるのは引数を全部読み終えてから
                    ReadFor::Argument(_) => {
                        log::warn!(
                            "file.open_failed name={}",
                            crate::logger::file_value(&read.path)
                        );
                    }
                }
                arguments::Outcome::Failed { message }
            }
        };
        if let ReadFor::Argument(argument) = read.purpose {
            self.argument_read(argument, outcome, window, cx);
        }
    }

    /// 読み終えるまでの仮のタブを閉じる（尋ねない。閉じたタブの一覧にも入れない）。最後のタブなら、空の無題のタブを
    /// 開いてから閉じる。仮のタブを選んでいれば、前に選んでいたタブに戻ってから閉じる（開けなかったファイルで、選ぶ
    /// タブが隣へずれないように）
    fn close_placeholder(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.tabs().len() == 1 {
            let untitled = self.next_id();
            self.insert_document(untitled, Open::Untitled, window, cx);
            self.send_after_read(TabsEvent::Open(untitled), window, cx);
        } else if self.tabs.selected() == id {
            self.send_after_read(TabsEvent::SelectAlternate, window, cx);
        }
        // 画面を先に外す（閉じたタブの一覧に入れない）
        self.slots.remove(&id);
        self.send_after_read(TabsEvent::Close(id, CloseMode::Force), window, cx);
    }

    /// 渡された引数のファイルを開く: 開いているファイルなら、読み直さずにそのタブを選び（ディスクから消えていても、
    /// タブの中身はある）、`reading.position` があればカーソルを置く（[`Opening::Opened`]）。尋ねているファイル
    /// （いちばん長い行がとても長い）なら、位置だけを覚え直す（[`Opening::Asked`]）。どちらでもなければ、タブをすぐ
    /// 出して裏で読み（[`Self::open_in_background`]。ファイルがなければ `missing` に従う）、`None` を返す（結果は
    /// 読み終えてから引数のまとまりに返す）
    fn open_or_select(
        &mut self,
        path: &Path,
        missing: IfMissing,
        reading: arguments::ArgumentRead,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Opening> {
        if self.select_open_file(path, window, cx) {
            if let Some(position) = reading.position {
                self.go_to_position(path, position, window, cx);
            }
            return Some(Opening::Opened);
        }
        if self.waiting_to_open(path, reading.position) {
            return Some(Opening::Asked);
        }
        self.open_in_background(path, missing, ReadFor::Argument(reading), window, cx);
        None
    }

    /// 開いているファイル `path` のタブで、カーソルを `position` に置く（開いていなければ何もしない。読み込んでいる
    /// タブなら、読み終えてから置く）
    fn go_to_position(
        &mut self,
        path: &Path,
        position: cli::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, _)) = self.find_file(path, cx) else {
            return;
        };
        // 読み込んでいるタブなら、読み終えてから置く（読み込み中と出す仮の画面は、中身が空）
        if matches!(self.slots.get(&id), Some(TabSlot::Loading { .. })) {
            self.positions_after_load.insert(id, position);
            return;
        }
        match self.content(id).cloned() {
            Some(TabContent::Document(view)) => {
                view.update(cx, |view, cx| view.go_to_position(position, window, cx));
            }
            Some(TabContent::Text(tab)) => {
                tab.update(cx, |tab, cx| tab.go_to_position(position, window, cx));
            }
            // ファイルを開いている途中の読み込み中の表示は、カーソルを持たない（文書の画面の仮の画面でも、置いた位置は
            // 中身を入れると先頭に戻る）
            Some(TabContent::Loading(_) | TabContent::Diff(_)) | None => {}
        }
    }

    fn open_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        for path in paths {
            self.open_path(path, window, cx);
        }
    }

    /// キーの一覧を今の設定のキー（`[keys]` と `vim.leader`）で開く。同じ中身の
    /// キーの一覧のタブ（使い捨てのまま）があれば、新しく開かずにそのタブを選ぶ
    fn open_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = key_list::markdown(
            &crate::shortcuts::app_command_keys(&self.config.keys.shortcuts),
            &crate::registry::leader(&self.config),
        );
        self.open_disposable(text, window, cx);
    }

    /// zz が作った Markdown（キーの一覧）を、読むだけの使い捨てのタブで開く。同じ中身のタブ
    /// （使い捨てのまま）があれば、新しく開かずにそのタブを選ぶ
    fn open_disposable(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.slots_in_order().find_map(|(tab, slot)| {
            let same = match slot.content()? {
                TabContent::Document(view) => {
                    let view = view.read(cx);
                    view.is_disposable() && *view.text(cx) == *text
                }
                TabContent::Text(text_tab) => {
                    let text_tab = text_tab.read(cx);
                    text_tab.is_disposable() && *text_tab.whole_text() == *text
                }
                TabContent::Loading(_) | TabContent::Diff(_) => false,
            };
            same.then_some(tab.id)
        });
        match open {
            Some(id) => self.send(TabsEvent::Select(id), window, cx),
            None => self.open(Open::Keys(text), window, cx),
        }
    }

    /// 設定ファイルをタブで開く（なければひな形を作る）
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let making = self.host.make_config();
        cx.spawn_in(window, async move |this, cx| {
            let made = making.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Ok(path) => this.open_path(&path, window, cx),
                Err(message) => this.show_error(&message, cx),
            });
        })
        .detach();
    }

    /// ログファイルをタブで開く。開く前に、ここまでの処理時間の集計を書き足しておく
    fn open_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::instrument::log_report();
        log::logger().flush();
        match crate::logger::current_file() {
            Some(path) => self.open_path(&path, window, cx),
            None => self.show_error(&Message::new("Logging is not available"), cx),
        }
    }

    /// 設定フォルダの中のフォルダ（テーマ・言語の定義）を、なければ作ってファイルマネージャで開く（作るのは I/O
    /// ワーカーで、作り終えてから開く。待っている間は何も出さない）
    fn open_folder(&self, dir: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(dir) = dir else {
            self.show_error(
                &Message::new("Cannot locate the settings folder (HOME is not set)"),
                cx,
            );
            return;
        };
        let creating = self.host.create_dir(&dir);
        cx.spawn(async move |this, cx| {
            let created = creating.await;
            let _ = this.update(cx, |this, cx| match created {
                Ok(()) => this.host.reveal(&dir, Reveal::Open, cx),
                Err(error) => {
                    this.show_error(&message!("Cannot create {}: {}", dir.display(), error), cx);
                }
            });
        })
        .detach();
    }

    /// ファイルを尋ねて、選ばれたら `then` に渡す（取り消されたら何もしない）
    fn ask_for_files(
        multiple: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| then(this, paths, window, cx));
        })
        .detach();
    }

    /// そのファイルを開いているタブがあれば選び、最近使ったファイルの先頭に出す。
    /// 選んだら `true`
    fn select_open_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, opened)) = self.find_file(path, cx) else {
            return false;
        };
        if self
            .slots
            .get(&id)
            .is_some_and(|slot| slot.remembers_as_recent(cx))
        {
            self.recent.touch(&opened, cx);
        }
        self.send(TabsEvent::Select(id), window, cx);
        true
    }

    /// そのファイルを開いているタブと、そのタブで開いたパス。ファイルシステムには触らない。
    /// 別の名前（`..` を含むパス・シンボリックリンク）で開いていても、解いたパスの表に解いたパスがあれば見つける
    /// （[`crate::paths::real_or_absolute`]）。まだ画面を作っていないタブも探す（選ぶと、そのタブで読み込む）
    fn find_file(&self, path: &Path, cx: &App) -> Option<(TabId, PathBuf)> {
        self.tabs_of_file(path, cx).next()
    }

    /// そのファイルを開いているすべてのタブと、そのタブで開いたパス（並びの順）。ふつうは 1 つまでだが、名前を
    /// 付けて保存やセッションで 2 つになることもある。
    ///
    /// 同じファイルとみなすのは、絶対パスにした字面が同じか、解いたパス（覚えていなければ字面のまま）が同じとき。
    /// 解いたパスはシンボリックリンクを含まないので、片方の解いたパスがもう片方の字面と同じなら、同じファイル。
    /// まだ一度も解いていないタブ（セッションから戻して、まだ読んでいないタブなど）を別の名前で開くと、見つけない
    fn tabs_of_file<'a>(
        &'a self,
        path: &Path,
        cx: &'a App,
    ) -> impl Iterator<Item = (TabId, PathBuf)> + 'a {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let real = crate::paths::real_or_absolute(&path);
        self.slots_in_order().filter_map(move |(tab, slot)| {
            let opened = slot.path(cx)?;
            let same = opened == path || crate::paths::real_or_absolute(&opened) == real;
            same.then_some((tab.id, opened))
        })
    }

    /// まだ画面を作っていないタブを、裏のスレッドで読み込み始める（選ばずに）: 読み込み中と出す仮の画面（テキストの
    /// タブで開くときは、キーを受けない読み込み中の表示）に替え（[`TabSlot::Loading`]。空の中身で、編集と保存を
    /// 止める）、読み終えたら `then` に従う（[`Self::deferred_read`]）。まだ作っていないタブでなければ、何もせずに
    /// `false`
    fn load_deferred(
        &mut self,
        id: TabId,
        then: AfterLoad,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let deferred = match self.slots.remove(&id) {
            Some(TabSlot::Deferred(deferred)) => deferred,
            Some(other) => {
                self.slots.insert(id, other);
                return false;
            }
            None => return false,
        };
        let (placeholder, subscriptions) = self.tab_content(id, deferred.placeholder(), window, cx);
        // 仮の付帯情報からは、仮の画面か読み込み中の表示しか作らない
        let Some(started) = Placeholder::start(&placeholder, window, cx) else {
            self.slots.insert(id, TabSlot::Deferred(deferred));
            return false;
        };
        let reading = deferred.clone();
        self.slots.insert(
            id,
            TabSlot::loading(
                placeholder,
                subscriptions,
                deferred,
                if matches!(then, AfterLoad::Write(..)) {
                    tab_slot::LoadingFor::Writing
                } else {
                    tab_slot::LoadingFor::Other
                },
            ),
        );
        log::debug!("session.load_started tab={}", id.get());
        let host = self.host.clone();
        let placeholder = started;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = read_deferred(host.as_ref(), id, &reading).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let read = DeferredRead {
                    id,
                    placeholder,
                    then,
                    loaded,
                };
                this.deferred_read(read, window, cx);
            });
        })
        .detach();
        true
    }

    /// 裏で読み終えた、まだ画面を作っていなかったタブ（[`Self::load_deferred`]）: 読めたら、仮の画面のタブを画面を
    /// 作ったタブ（[`TabSlot::Shown`]）にし、同じ画面に読んだものを入れて（読み込み中の表示なら、テキストのタブに
    /// 差し替えて）`then` に従う（[`Self::show_loaded`]）。読めなければ、まだ作っていないタブに戻し、閉じるか・ほかを
    /// 選ぶか・知らせるかを Core に決めてもらう（[`Self::load_failed`]）。読んでいる間にタブを閉じていたら、何もしない
    fn deferred_read(&mut self, read: DeferredRead, window: &mut Window, cx: &mut Context<Self>) {
        self.selection_loads.pending.retain(|&id| id != read.id);
        let waiting = matches!(
            self.slots.get(&read.id),
            Some(TabSlot::Loading { content, .. }) if read.placeholder.awaited_by(Some(content), cx)
        );
        if waiting
            && let Some(TabSlot::Loading {
                content,
                _subscriptions: subscriptions,
                deferred,
                ..
            }) = self.slots.remove(&read.id)
        {
            match read.loaded {
                // 仮の画面と購読をそのまま使う（読み終えたことの合図は、ここで落ちる）
                Ok(loaded) => {
                    self.attach_content(read.id, content, subscriptions);
                    self.show_loaded(read.id, loaded, read.then, window, cx);
                }
                Err(unopened) => {
                    self.positions_after_load.remove(&read.id);
                    self.load_failed(read.id, deferred, unopened, &read.then, window, cx);
                }
            }
            self.schedule_persist(cx);
        } else {
            self.positions_after_load.remove(&read.id);
            log::debug!("session.load_dropped reason=closed");
        }
        self.settle_selection_loads(cx);
        cx.notify();
    }

    /// 読めた、まだ画面を作っていなかったタブ `id` の仮の画面に、読んだものを入れ（[`Self::populate`]。画面は作り直さず、
    /// フォーカスも置き直さない。読み込み中の表示なら、テキストのタブに差し替える。読み込み中に置くよう頼まれた位置が
    /// あれば置く）、`then` に従う。テキストのタブに差し替えたなら、書く・比べるのは、差し替えたテキストのタブ
    fn show_loaded(
        &mut self,
        id: TabId,
        loaded: Loaded,
        then: AfterLoad,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = self.positions_after_load.remove(&id);
        self.populate(id, loaded.open, position, window, cx);
        // 残した本文を戻せなかった（ファイルのタブはディスクのファイルで、無題のタブは空で開いた）
        if let Some(problem) = loaded.problem {
            self.post_notice(Shown::error(&problem), cx);
        }
        let Some(content) = self.content(id).cloned() else {
            return;
        };
        match then {
            AfterLoad::Show => {}
            AfterLoad::Write(overwrite, report) => {
                write_all::write_in_batch(&content, overwrite, report, window, cx);
            }
            AfterLoad::Compare(new) => self.compare_with_loaded(&content, new, id, window, cx),
        }
    }

    /// 選んでいるタブを見せる（`shown` はきっかけ）。パレットを出していなければ、フォーカスを置く。パレットを出して
    /// いれば、閉じるかを決める:
    /// - ほかのタブへ移った: 閉じる（閉じるとフォーカスを置く）。開いたままだと、フォーカスは移った先のタブにあるのに
    ///   パレットが残り、`:` のパレットなら前のタブの Vim がコマンドラインのまま、テーマなら試しに当てたテーマのまま
    ///   になる
    /// - ファイル・引数を開く途中の結果で選び直した: タブによらないパレット（テーマ）は閉じずに、キーを
    ///   届けたままにする。ほかは閉じる（並べた中身が、前に選んでいたタブのもの）
    ///
    /// 閉じずにおいたパレットは、閉じたときに選んでいるタブへフォーカスを置く（[`Self::close_palette`]）
    fn show_selected(&mut self, shown: TabShown, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.palette else {
            self.focus_selected(window, cx);
            return;
        };
        let closes = match shown {
            TabShown::Switched => true,
            TabShown::Reselected => open.scope.belongs_to_tab(),
        };
        if closes {
            self.close_palette(palette_control::PaletteClosedBy::TabSwitch, window, cx);
        }
    }

    /// 読めなかった、まだ画面を作っていなかったタブ `id` を、まだ作っていないタブに戻し、Core の決めたとおりに閉じる・
    /// ほかを選ぶ・知らせる（[`deferred_load::after_failed_load`]）。知らせは貯めて、選んだタブを読む続きが終わったら
    /// 1 度に出す（[`Self::settle_selection_loads`]）
    fn load_failed(
        &mut self,
        id: TabId,
        deferred: Deferred,
        unopened: Unopened,
        then: &AfterLoad,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = if self.tabs.selected() == id {
            Selection::Selected
        } else {
            Selection::Elsewhere
        };
        let purpose = then.purpose();
        self.slots.insert(id, TabSlot::Deferred(deferred));
        let decided = deferred_load::after_failed_load(purpose, unopened.failure(), selection);
        for message in unopened.into_messages() {
            self.selection_loads.unopened.push(message);
        }
        match decided {
            FailedTab::Keep => {}
            FailedTab::Close => self.close_unloaded(id, window, cx),
            FailedTab::KeepAndSelectAnother => {
                self.selection_loads.postponed.push(id);
                let skipped = self.selection_loads.postponed.clone();
                self.select_other_than(&skipped, window, cx);
                self.focus_selected(window, cx);
            }
        }
    }

    /// 読めなかった、まだ画面を作っていないタブを閉じる（尋ねない。閉じたタブの一覧にも入れない）。最後のタブなら、
    /// 空の無題のタブを開いてから。選んでいたなら、閉じたあとに選ばれたタブを見せる（まだ作っていなければ読み始める）。
    /// タブの並びの依頼は当てずに捨てる（画面はないので外すのはここで、選ばれたタブはここで見せる）
    fn close_unloaded(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.tabs.selected() == id;
        if self.tabs.tabs().len() == 1 {
            let untitled = self.next_id();
            self.insert_document(untitled, Open::Untitled, window, cx);
            self.handle_tabs(TabsEvent::Open(untitled), window, cx);
            self.made_untitled_on_startup(untitled);
        }
        self.slots.remove(&id);
        self.handle_tabs(TabsEvent::Close(id, CloseMode::Force), window, cx);
        if selected {
            self.focus_selected(window, cx);
        }
    }

    /// 裏の保存を待ったあと（終了する・ウインドウを閉じるとき）、書けた保存を各タブの付帯情報に当てる（セッションに
    /// 保存済みのファイルとして残す: [`DocumentView::settle_write_on_quit`]）
    fn settle_writes_on_quit(&self, cx: &mut App) {
        let contents: Vec<TabContent> = self
            .contents_in_order()
            .map(|(_, content)| content.clone())
            .collect();
        for content in contents {
            match content {
                TabContent::Document(view) => {
                    view.update(cx, |view, _| view.settle_write_on_quit());
                }
                TabContent::Text(tab) => tab.update(cx, |tab, _| tab.settle_write_on_quit()),
                TabContent::Loading(_) | TabContent::Diff(_) => {}
            }
        }
    }

    /// 選んでいるタブがまだ画面を作っていないタブなら、裏で読み始める（[`Self::load_deferred`]。読めなければ、読み
    /// 終えたときに閉じて次のタブを選ぶ: [`Self::load_failed`]）。今は読めなかったタブ（[`SelectionLoads::postponed`]）
    /// なら読み直さず、ほかのタブを選ぶ（なければ空の無題のタブを開く）。読みかけがなく、選んでいるタブが画面を作って
    /// あれば、読めなかったタブの知らせを出す（[`Self::settle_selection_loads`]）
    fn load_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        loop {
            let id = self.tabs.selected();
            if !matches!(self.slots.get(&id), Some(TabSlot::Deferred(_))) {
                break;
            }
            // 今は読めなかったタブが選ばれた（開けなかったタブを閉じたなど）: 戻らない。ほかのタブか、なければ新しい
            // 無題のタブを選ぶ
            if self.selection_loads.postponed.contains(&id) {
                let skipped = self.selection_loads.postponed.clone();
                self.select_other_than(&skipped, window, cx);
                continue;
            }
            if self.load_deferred(id, AfterLoad::Show, window, cx) {
                self.selection_loads.pending.push(id);
            }
            break;
        }
        self.settle_selection_loads(cx);
    }

    /// 選んだタブを読む続き（[`SelectionLoads`]）が終わったら（読みかけがなく、選んでいるタブが画面を作ってある）、
    /// 読めなかったタブの知らせを、選んでいるタブで 1 度に出す。起動のときに選んでいたタブからの続きなら、引数を開き
    /// 終えるまで待ち、起動のときの問題・開けなかった引数と一緒に出す（[`StartupNotices`]）
    fn settle_selection_loads(&mut self, cx: &mut Context<Self>) {
        let shown = matches!(
            self.slots.get(&self.tabs.selected()),
            Some(TabSlot::Shown { .. })
        );
        if !shown || !self.selection_loads.pending.is_empty() {
            return;
        }
        let loads = std::mem::take(&mut self.selection_loads);
        if loads.from_startup {
            match std::mem::replace(&mut self.startup_notices, StartupNotices::Posted) {
                StartupNotices::BeforeArguments => {
                    self.startup_notices = StartupNotices::BeforeArguments;
                    self.startup_unopened.extend(loads.unopened);
                    return;
                }
                StartupNotices::Held {
                    problems,
                    arguments,
                } => {
                    let mut notices = problems;
                    notices.extend(loads.unopened.messages);
                    notices.extend(arguments);
                    self.post_startup_notices(&notices, cx);
                    return;
                }
                StartupNotices::Posted => {}
            }
        }
        self.post_unopened(&loads.unopened, cx);
    }

    /// 読み込めなかったタブを、選んでいるタブで知らせる（なければ何もしない）
    fn post_unopened(&self, unopened: &UnopenedTabs, cx: &mut Context<Self>) {
        if unopened.messages.is_empty() {
            return;
        }
        self.post_notice(Shown::joined(&unopened.messages, Severity::Error), cx);
    }

    /// タブの中身を作って載せる（[`Self::tab_content`]。タブの並びには、呼び出し側が足す）
    fn insert_document(
        &mut self,
        id: TabId,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (content, subscriptions) = self.tab_content(id, open, window, cx);
        self.attach_content(id, content, subscriptions);
    }

    /// タブの中身を作る: 設定の `editor.text_pane` を入れていれば（[`Self::text_tab_of`]）テキストのタブか読み込み中の
    /// 表示、ほかは文書の画面
    fn tab_content(
        &mut self,
        id: TabId,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (TabContent, Vec<Subscription>) {
        match self.text_tab_of(open) {
            TabKind::Text(opened) => {
                let (tab, subscriptions) = self.text_tab(id, *opened, window, cx);
                (TabContent::Text(tab), subscriptions)
            }
            TabKind::Loading(document) => {
                let (config, host) = (self.config.clone(), self.host.clone());
                let view = cx.new(|cx| LoadingView::new(config, host, *document, cx));
                // 頼みを出さず、名前も変わらないので、購読は要らない
                (TabContent::Loading(view), Vec::new())
            }
            TabKind::Document(open) => {
                let (view, subscriptions) = self.document_view(id, open, window, cx);
                (TabContent::Document(view), subscriptions)
            }
        }
    }

    /// 開くものを、テキストのタブ（本文の画面）で開くか。設定の `editor.text_pane` を入れていれば、テキストのタブか、
    /// 読み込み中の表示（[`Self::text_kind`]）。設定はここでだけ読む（開いているタブは入れ替えない）
    fn text_tab_of(&self, open: Open) -> TabKind {
        if !self.config.editor.text_pane {
            return TabKind::Document(open);
        }
        self.text_kind(open)
    }

    /// テキストのタブで開くときの中身（設定は見ない）: 仮の付帯情報（[`Open::Placeholder`]）なら読み込み中の表示、
    /// ほか（無題・ファイル・戻したタブ・キーの一覧。プレビュー・表で見せるものも）はテキストのタブ
    fn text_kind(&self, open: Open) -> TabKind {
        // 読んだ文字列から Rope を作る（写しを挟まない）
        let opened = match open {
            Open::Untitled => crate::text_tab::Opened {
                document: Document::untitled(),
                text: RopeText::new(""),
                cursor: 0,
                top_line: 0,
            },
            Open::Keys(text) => self.keys_opened(&text),
            Open::File { path, loaded, disk } => {
                let language = crate::languages::detect(&path, &loaded.text);
                crate::text_tab::Opened {
                    text: RopeText::new(&loaded.text),
                    document: Document::from_file(path, &loaded, language, disk),
                    cursor: 0,
                    top_line: 0,
                }
            }
            Open::Restored {
                document,
                text,
                cursor,
                top_line,
            } => crate::text_tab::Opened {
                document: *document,
                text: RopeText::new(&text),
                cursor,
                top_line,
            },
            Open::Placeholder(document) => return TabKind::Loading(document),
        };
        TabKind::Text(Box::new(opened))
    }

    /// キーの一覧 `text` を見せる、読むだけの使い捨てのテキストのタブの中身。キーの一覧は読むためのものなので、
    /// プレビューで開く（`q` で閉じる）
    fn keys_opened(&self, text: &str) -> crate::text_tab::Opened {
        let markdown = crate::languages::current()
            .by_name("Markdown")
            .unwrap_or_default();
        let mut opened = crate::text_tab::Opened::disposable(text, markdown);
        // 返る依頼（セッションに残し直す）は要らない（使い捨てのタブはセッションに残さない）
        let _ = opened.document.handle(
            DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
            &self.config,
        );
        opened
    }

    /// テキストのタブと、タブからの頼みの購読を作る（載せるのは呼び出し側）
    fn text_tab(
        &mut self,
        id: TabId,
        opened: crate::text_tab::Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<TextTab>, Vec<Subscription>) {
        let (config, host) = (self.config.clone(), self.host.clone());
        let tab = cx.new(|cx| TextTab::new(config, host, opened, window, cx));
        let subscriptions = vec![
            // タイトルや未保存の印を描き直す
            cx.observe(&tab, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &tab,
                window,
                move |this, emitter, event: &TextTabEvent, window, cx| match event {
                    TextTabEvent::CloseRequested => this.request_close(id, window, cx),
                    TextTabEvent::DiscardRequested => this.discard(id, window, cx),
                    TextTabEvent::CloseWithNotice(notice) => {
                        let shown = Shown::from(notice);
                        this.request_close(id, window, cx);
                        if !this.slots.contains_key(&id) {
                            this.post_notice(shown, cx);
                        }
                    }
                    // Vim の処理の途中なので、終わってから動かす（タブを移るとフォーカスも移る）
                    TextTabEvent::Tabs(request) => {
                        let request = request.clone();
                        Self::later(window, cx, move |this, window, cx| {
                            this.tab_request(request, window, cx);
                        });
                    }
                    TextTabEvent::PersistRequested => this.schedule_persist(cx),
                    TextTabEvent::FilesDropped(paths) => this.open_paths(paths, window, cx),
                    // Vim の処理の途中なので、終わってから開く（パレットにフォーカスが移る）
                    TextTabEvent::ExPalette(text) => {
                        let (text, tab) = (text.clone(), TabContent::Text(emitter.clone()));
                        Self::later(window, cx, move |this, window, cx| {
                            this.open_ex_palette(tab, &text, window, cx);
                        });
                    }
                    // マウスの処理の途中なので、終わってから開く（新しいタブにフォーカスが移る）
                    TextTabEvent::CompareAt { with, line } => {
                        let (with, line) = (*with, *line);
                        let content = TabContent::Text(emitter.clone());
                        Self::later(window, cx, move |this, window, cx| {
                            this.compare_at(&content, with, line, window, cx);
                        });
                    }
                },
            ),
        ];
        (tab, subscriptions)
    }

    /// タブ `id` の読み込み中と出した仮の画面に、読んだもの `open`（[`Open::File`]・[`Open::Restored`]）を入れ、
    /// `position` があればカーソルを置く（[`DocumentView::populate_file`]・[`DocumentView::populate_restored`]）。
    /// 読み込み中の表示なら、読んだもののテキストのタブに差し替える（[`Self::replace_with_text_tab`]。読み込み中の
    /// 表示を出したのはテキストのタブで開くときなので、設定は読み直さない）。
    ///
    /// フォーカスは置き直さない（同じ画面の中か、パレット・問いにあるまま）。選んでいるタブなら、戻ってきたときと
    /// 同じく、ほかで書き換えられていないかを確かめる（[`DocumentView::returned`]。仮の画面は付帯情報が違うので、
    /// 選んだときに確かめたものは古い）
    fn populate(
        &mut self,
        id: TabId,
        open: Open,
        position: Option<cli::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.content(id).cloned() {
            Some(TabContent::Document(view)) => {
                self.populate_document(id, &view, open, position, window, cx);
            }
            Some(TabContent::Loading(loading)) => {
                if let TabKind::Text(opened) = self.text_kind(open) {
                    self.replace_with_text_tab(id, &loading, *opened, position, window, cx);
                }
            }
            Some(TabContent::Text(_) | TabContent::Diff(_)) | None => {}
        }
    }

    /// 読み込み中の表示 `loading` のタブ `id` を、読んだもの `opened` のテキストのタブに替える（`position` があれば
    /// カーソルをそこに置く）。読み込み中の表示に出ていた知らせは引き継ぐ。選んでいて、パレットを出していなければ、
    /// フォーカスを置く。問いを出している間なら、答えたあとで置き直す（上流は、答えたら問いの前のフォーカスに戻す。
    /// それは、もうない読み込み中の表示のもの）
    fn replace_with_text_tab(
        &mut self,
        id: TabId,
        loading: &Entity<LoadingView>,
        mut opened: crate::text_tab::Opened,
        position: Option<cli::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(position) = position {
            opened.cursor = cli::offset_at(&opened.text, position);
        }
        let notice = loading
            .read(cx)
            .shown_notice()
            .map(|(text, severity)| (text.to_string(), severity));
        let (tab, subscriptions) = self.text_tab(id, opened, window, cx);
        if let Some((text, severity)) = notice {
            tab.update(cx, |tab, cx| tab.take_over_notice(text, severity, cx));
        }
        let content = TabContent::Text(tab);
        let selected = self.tabs.selected() == id && self.palette.is_none();
        if selected {
            content.on_selected(window, cx);
        }
        self.attach_content(id, content, subscriptions);
        if selected && window.has_active_prompt() {
            Self::focus_after_prompt(id, window, cx);
        }
        log::debug!("file.opened_as_text_tab tab={}", id.get());
    }

    /// 出ている問いに答えたあとで、タブ `id` をまだ選んでいて、パレットも次の問いも出ていなければ、そのタブに
    /// フォーカスを置く
    fn focus_after_prompt(id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let answered = crate::prompt::answered(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            answered.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let selected = this.tabs.selected() == id && this.palette.is_none();
                if selected && !window.has_active_prompt() {
                    this.focus_selected(window, cx);
                }
            });
        })
        .detach();
    }

    /// 仮の画面 `view` に読んだもの `open` を入れる（[`Self::populate`] の、文書の画面のまま開くとき）
    fn populate_document(
        &self,
        id: TabId,
        view: &Entity<DocumentView>,
        open: Open,
        position: Option<cli::Position>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let selected = self.tabs.selected() == id;
        view.update(cx, |view, cx| match open {
            Open::File { path, loaded, disk } => {
                view.populate_file(path, loaded, disk, position, window, cx);
            }
            Open::Restored {
                document,
                text,
                cursor,
                ..
            } => view.populate_restored(*document, text, cursor, position, window, cx),
            // 読んで開くものではない
            Open::Untitled | Open::Keys(_) | Open::Placeholder(_) => {}
        });
        if selected {
            view.update(cx, |view, cx| view.returned(window, cx));
        }
    }

    /// 文書の画面と、画面からの知らせの購読を作る（載せるのは呼び出し側）
    fn document_view(
        &mut self,
        id: TabId,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<DocumentView>, Vec<Subscription>) {
        #[cfg(test)]
        {
            self.document_views_made += 1;
        }
        let (config, host) = (self.config.clone(), self.host.clone());
        let view = cx.new(|cx| match open {
            Open::Untitled => DocumentView::untitled(config, host, String::new(), window, cx),
            Open::Keys(text) => {
                let markdown = crate::languages::current()
                    .by_name("Markdown")
                    .unwrap_or_default();
                // キーの一覧は読むためのものなので、プレビューで開く（`q` で閉じる）
                let mut view = DocumentView::disposable(config, host, text, markdown, window, cx);
                view.send_document(
                    DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
                    window,
                    cx,
                );
                view
            }
            Open::File { path, loaded, disk } => {
                DocumentView::file(config, host, path, loaded, disk, window, cx)
            }
            Open::Restored {
                document,
                text,
                cursor,
                ..
            } => DocumentView::restored(config, host, *document, text, cursor, window, cx),
            Open::Placeholder(document) => {
                DocumentView::placeholder(config, host, *document, window, cx)
            }
        });
        view.update(cx, |view, _| view.use_ex_palette());
        let subscriptions = vec![
            // タイトルや未保存の印を描き直す
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, emitter, event: &DocumentViewEvent, window, cx| match event {
                    DocumentViewEvent::CloseRequested => this.request_close(id, window, cx),
                    DocumentViewEvent::DiscardRequested => this.discard(id, window, cx),
                    // 閉じたときだけ、閉じたあとに選ばれたタブに知らせる（ピン留めしたタブは閉じない）
                    DocumentViewEvent::CloseWithNotice(notice) => {
                        let shown = Shown::from(notice);
                        this.request_close(id, window, cx);
                        if !this.slots.contains_key(&id) {
                            this.post_notice(shown, cx);
                        }
                    }
                    // Vim の処理の途中なので、終わってから動かす（タブを移るとフォーカスも移る）
                    DocumentViewEvent::Tabs(request) => {
                        let request = request.clone();
                        Self::later(window, cx, move |this, window, cx| {
                            this.tab_request(request, window, cx);
                        });
                    }
                    DocumentViewEvent::PersistRequested => this.schedule_persist(cx),
                    DocumentViewEvent::FilesDropped(paths) => this.open_paths(paths, window, cx),
                    DocumentViewEvent::ExPalette(text) => {
                        let (text, tab) = (text.clone(), TabContent::Document(emitter.clone()));
                        Self::later(window, cx, move |this, window, cx| {
                            this.open_ex_palette(tab, &text, window, cx);
                        });
                    }
                    // マウスの処理の途中なので、終わってから開く（新しいタブにフォーカスが移る）
                    DocumentViewEvent::CompareAt { with, line } => {
                        let (with, line) = (*with, *line);
                        let content = TabContent::Document(emitter.clone());
                        Self::later(window, cx, move |this, window, cx| {
                            this.compare_at(&content, with, line, window, cx);
                        });
                    }
                },
            ),
        ];
        (view, subscriptions)
    }

    /// 今の処理（画面からの知らせの途中など）が終わってから動かす
    fn later(
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| run(this, window, cx));
        });
    }

    // ---- タブと画面 ----

    /// 新しいタブの ID
    fn next_id(&mut self) -> TabId {
        self.last_id += 1;
        TabId::new(self.last_id)
    }

    /// 画面をタブに載せる
    fn attach_content(&mut self, id: TabId, content: TabContent, subscriptions: Vec<Subscription>) {
        self.slots
            .insert(id, TabSlot::shown(content, subscriptions));
    }

    /// タブの状態機械に入力を渡し、返った依頼を当てる
    fn send(&mut self, event: TabsEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.send_shown(event, TabShown::Switched, window, cx);
    }

    /// ファイル・引数を開く途中の結果（開けなかった仮のタブを閉じる・起動のときの無題のタブを片付ける）で、タブの
    /// 状態機械に入力を渡し、返った依頼を当てる。ほかのタブを選び直しても、タブによらないパレットは閉じない
    /// （[`Self::show_selected`]）
    fn send_after_read(&mut self, event: TabsEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.send_shown(event, TabShown::Reselected, window, cx);
    }

    /// タブの状態機械に入力を渡し、返った依頼を当てる（選んでいるタブを見せるきっかけは `shown`）
    fn send_shown(
        &mut self,
        event: TabsEvent,
        shown: TabShown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let effects = self.handle_tabs(event, window, cx);
        self.apply(effects, shown, window, cx);
        self.schedule_persist(cx);
    }

    /// タブの状態機械に入力を渡し、Event → Effect の行（`tabs.handled`）を書く。返った依頼を当てるのは呼ぶ側
    /// （[`Self::send`]。セッションを戻す途中で画面を作っているループは、当てずに捨てる）。
    /// 選んでいるタブが替わったら、離れたタブの画面に知らせる（[`Self::leave_tab`]）。閉じたタブは、当てずに捨てる
    /// 道でも `--wait` の待ちに知らせる
    fn handle_tabs(
        &mut self,
        event: TabsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<TabsEffect> {
        let before = self.tabs.selected();
        let effects = self.tabs.handle(event);
        log::debug!(
            "tabs.handled {} -> {}",
            crate::logger::shape(&event),
            crate::logger::shape(&effects)
        );
        self.leave_tab(before, window, cx);
        self.notify_waits_of_closed_tabs(&effects);
        effects
    }

    /// 選んでいたタブ `before` からほかのタブへ移ったなら、離れたタブの画面に知らせる（Visual モードを抜ける。表表示なら
    /// 表の選択をやめる。Vim の `gt` `gT` と同じ）。キー・タブバー・パレット・ファイルを開く・差分のタブを開くなど、タブを移るどの入口も
    /// タブの状態機械を通るので、ここ 1 か所で頼む。同じタブを選び直したとき・閉じたタブ（もうない）・まだ画面を
    /// 作っていないタブには頼まない
    fn leave_tab(&self, before: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let still_open = self.tabs.tabs().iter().any(|tab| tab.id == before);
        if self.tabs.selected() == before || !still_open {
            return;
        }
        if let Some(content) = self.content(before).cloned() {
            content.on_left(window, cx);
        }
    }

    /// タブの並びの依頼を当てる（選んでいるタブを見せるきっかけは `shown`）
    fn apply(
        &mut self,
        effects: Vec<TabsEffect>,
        shown: TabShown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                TabsEffect::Show(_) => self.show_selected(shown, window, cx),
                TabsEffect::Discard(id) => {
                    let slot = self.slots.remove(&id);
                    if let Some(content) = slot.as_ref().and_then(TabSlot::content) {
                        let watches = content.take_write_watches(cx);
                        self.report_writes_after_close(watches, cx);
                    }
                    // ファイルのあるタブなら、開き直せるように覚える（まだ画面を作っていないタブも。
                    // 無題のタブと差分ビューアにはパスがない）
                    if let Some(path) = slot.and_then(|slot| slot.path(cx)) {
                        self.closed.push(&path);
                    }
                }
                // 最後のタブを閉じた。OS の閉じるボタンと同じく、閉じる前に空のセッションを書き出し、閉じたタブが
                // 裏で書いている保存（`:q!`）と一緒に、書き終えるのを待ってから閉じる
                TabsEffect::CloseWindow => {
                    if self.exit_wait_lets_window_close(window, cx) {
                        window.remove_window();
                    }
                }
                TabsEffect::PinnedNotClosed => {}
            }
        }
        cx.notify();
    }

    fn select_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.send(TabsEvent::SelectIndex(index), window, cx);
    }

    /// まだ画面を作っていないタブか（読み込んでいるタブは含まない）
    fn is_deferred(&self, id: TabId) -> bool {
        matches!(self.slots.get(&id), Some(TabSlot::Deferred(_)))
    }

    /// 作ってある画面（まだ作っていないタブは `None`。読み込んでいるタブは、読み込み中と出す仮の画面）
    fn content(&self, id: TabId) -> Option<&TabContent> {
        self.slots.get(&id)?.content()
    }

    /// 作ってあるすべての画面（順は決まっていない）
    fn all_contents(&self) -> impl Iterator<Item = &TabContent> {
        self.slots.values().filter_map(TabSlot::content)
    }

    /// すべてのタブに載せているもの（並びの順。まだ画面を作っていないタブも）
    fn slots_in_order(&self) -> impl Iterator<Item = (Tab, &TabSlot)> {
        self.tabs
            .tabs()
            .iter()
            .filter_map(|tab| Some((*tab, self.slots.get(&tab.id)?)))
    }

    /// 画面を作ってあるタブ（並びの順）
    fn contents_in_order(&self) -> impl Iterator<Item = (Tab, &TabContent)> {
        self.slots_in_order()
            .filter_map(|(tab, slot)| Some((tab, slot.content()?)))
    }

    /// 画面を作ってある文書のタブ（並びの順。差分ビューアと、まだ作っていないタブは除く。テストで確かめる）
    #[cfg(test)]
    fn documents(&self) -> impl Iterator<Item = (Tab, &Entity<DocumentView>)> {
        self.contents_in_order()
            .filter_map(|(tab, content)| Some((tab, content.document()?)))
    }

    fn selected_content(&self) -> Option<&TabContent> {
        self.content(self.tabs.selected())
    }

    /// 選んでいるタブが文書なら、その画面（テストとシナリオの再生が使う）
    #[cfg(any(test, feature = "scene-player"))]
    pub(crate) fn selected_document(&self) -> Option<&Entity<DocumentView>> {
        self.selected_content()?.document()
    }

    /// 選んでいるタブがテキストのタブなら、そのタブ（テストとシナリオの再生が使う）
    #[cfg(any(test, feature = "scene-player"))]
    pub(crate) fn selected_text_tab(&self) -> Option<&Entity<TextTab>> {
        match self.selected_content()? {
            TabContent::Text(tab) => Some(tab),
            TabContent::Document(_) | TabContent::Loading(_) | TabContent::Diff(_) => None,
        }
    }

    /// 開いている `:` のパレットの入力欄の文字（`:` のパレットを開いていなければ `None`。テストで確かめる）
    #[cfg(test)]
    pub(crate) fn ex_palette_query(&self, cx: &App) -> Option<String> {
        self.palette
            .as_ref()
            .filter(|open| matches!(open.scope, palette_control::PaletteScope::Ex(_)))
            .map(|open| open.view.read(cx).query_text(cx))
    }

    /// パレットを開いているか（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn palette_is_open(&self) -> bool {
        self.palette.is_some()
    }

    /// まだ読んでいるもの（起動の引数をまだタブに出していなければ頭に [`StillReading::Arguments`]、続けて読み込み中の
    /// タブを並びの順に。なければ空）。シナリオの再生が、最初の手順の前に、開いたファイルを読み終えるのを待つのに使う
    #[cfg(any(test, feature = "scene-player"))]
    pub(crate) fn still_reading(&self, cx: &App) -> Vec<StillReading> {
        let arguments = self
            .startup_arguments_unplaced()
            .then_some(StillReading::Arguments);
        let tabs = self
            .contents_in_order()
            .filter_map(|(_, content)| match content {
                TabContent::Document(view) => {
                    let view = view.read(cx);
                    (view.file_work() == Some(zz_core::app::document::FileWork::Reading))
                        .then(|| StillReading::Tab(view.path().map(Path::to_path_buf)))
                }
                // 読み込み中の表示（ファイルを開く・戻したタブを読む途中）
                TabContent::Loading(view) => {
                    let view = view.read(cx);
                    Some(StillReading::Tab(view.path().map(Path::to_path_buf)))
                }
                // 読み終えてから作る
                TabContent::Text(_) => None,
                TabContent::Diff(view) => view
                    .read(cx)
                    .is_reading()
                    .then_some(StillReading::Tab(None)),
            });
        arguments.into_iter().chain(tabs).collect()
    }

    /// 選んでいるタブのファイルの場所（無題のタブや差分なら `None`）
    fn selected_path(&self, cx: &App) -> Option<PathBuf> {
        self.selected_content()?.path(cx)
    }

    /// 選んでいるタブのファイルがあるフォルダ
    fn selected_folder(&self, cx: &App) -> Option<PathBuf> {
        self.selected_path(cx)?.parent().map(Path::to_path_buf)
    }

    /// `:e` に書かれた名前をパスにする。選んでいるタブが文書なら `:sav` `:r` と同じ
    /// [`DocumentView::resolve_name`]、テキストのタブなら `:sav` `:r` と同じ [`TextTab::resolve_name`]（どちらも、
    /// 相対パスは基準のフォルダが届いてから決まる）、差分のタブなら相対パスはホームフォルダ（決まっていなければ `/`）
    /// から
    fn resolve_name(&self, name: &str, cx: &App) -> HostFuture<PathBuf> {
        match self.selected_content() {
            Some(TabContent::Document(view)) => return view.read(cx).resolve_name(name),
            Some(TabContent::Text(tab)) => return tab.read(cx).resolve_name(name),
            // 読み込み中の表示は `:e` を打てない
            Some(TabContent::Loading(_) | TabContent::Diff(_)) | None => {}
        }
        let home = self.host.home_dir();
        let base = home.clone().unwrap_or_else(|| PathBuf::from("/"));
        Box::pin(std::future::ready(crate::paths::resolve(
            name,
            &base,
            home.as_deref(),
        )))
    }

    /// `skipped` でないタブのうち、選んでいるタブにいちばん近いものを選ぶ（右を先に見る）。なければ空の無題の
    /// タブを開いて選ぶ
    fn select_other_than(
        &mut self,
        skipped: &[TabId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<TabId> = self.tabs.tabs().iter().map(|tab| tab.id).collect();
        let at = ids
            .iter()
            .position(|&id| id == self.tabs.selected())
            .unwrap_or(0);
        let nearest = (1..ids.len())
            .flat_map(|distance| [at.checked_add(distance), at.checked_sub(distance)])
            .flatten()
            .filter_map(|index| ids.get(index).copied())
            .find(|id| !skipped.contains(id));
        if let Some(id) = nearest {
            self.handle_tabs(TabsEvent::Select(id), window, cx);
        } else {
            let untitled = self.next_id();
            self.insert_document(untitled, Open::Untitled, window, cx);
            self.handle_tabs(TabsEvent::Open(untitled), window, cx);
            self.made_untitled_on_startup(untitled);
        }
    }

    /// 戻したタブを読めずに作った無題のタブ `id` を、引数を開き終える前なら、起動のときにあった無題のタブに数える
    /// （引数で開けたものがあれば閉じる: [`Self::finish_arguments`]。読み終えるのが引数を開き終えたあとなら数えない）
    fn made_untitled_on_startup(&mut self, id: TabId) {
        if self.selection_loads.from_startup
            && matches!(self.startup_notices, StartupNotices::BeforeArguments)
        {
            self.startup_untitled_tabs.push(id);
        }
    }

    /// 選んでいるタブにフォーカスを置く（まだ画面を作っていなければ、裏で読み始めて、読み込み中と出す仮の画面に置く）
    fn focus_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_selected(window, cx);
        if let Some(content) = self.selected_content() {
            content.on_selected(window, cx);
        }
    }

    /// 選んでいるタブのステータスバーに、うまくいかなかったことを知らせる
    fn show_error(&self, message: &Message, cx: &mut Context<Self>) {
        self.post_notice(Shown::error(message), cx);
    }

    /// 閉じるタブ（文書の画面かテキストのタブ）が裏で書いている保存（`:w ファイル` の写しも）`watches` を引き取り、
    /// 書けなかったらログに書いて、選んでいるタブで知らせる（閉じたタブの画面には出せない。書いたつもりで本文を
    /// 捨てたままにしない）。書いている途中の保存は、終了するとき・ウインドウを閉じるときに待つものとして覚える
    fn report_writes_after_close(&mut self, watches: Vec<WriteWatch>, cx: &mut Context<Self>) {
        use crate::host::NotSaved;
        use zz_core::app::document::{DocumentNotice, NotWritten};
        for watch in watches {
            if watch.outcome.is_writing() {
                self.writes_after_close.push(watch.outcome.clone());
            }
            cx.spawn(async move |this, cx| {
                // 送る側は送らずに、書き終えたときに落ちる
                let _ = watch.written.recv().await;
                // タブの画面がまだあって、結果を取り出して知らせたなら何もしない
                let Some(Err(not_saved)) = watch.outcome.take() else {
                    return;
                };
                let name = watch
                    .path
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                let _ = this.update(cx, |this, cx| match not_saved {
                    NotSaved::Failed { error, .. } => {
                        log::warn!("file.write_failed_after_close");
                        this.show_error(&message!("Cannot save {}: {}", name, error), cx);
                    }
                    // 書く直前の確かめで書かなかった（ファイルは前のまま）
                    NotSaved::Refused { reason, .. } => {
                        log::warn!("file.write_refused_after_close reason={reason:?}");
                        let notice = match reason {
                            NotWritten::ChangedElsewhere => {
                                DocumentNotice::ChangedOnDisk(this.config.keymap)
                            }
                            NotWritten::Exists => DocumentNotice::FileExists,
                        };
                        this.post_notice(Shown::from(&notice), cx);
                    }
                });
            })
            .detach();
        }
    }

    /// 選んでいるタブのステータスバーに、したことを知らせる
    fn show_info(&self, message: &Message, cx: &mut Context<Self>) {
        self.post_notice(Shown::info(message), cx);
    }

    /// 選んでいるタブが読み込み中の表示なので、頼まれた操作（保存・読み直し・付帯情報を変える・比べる）をせずに、
    /// 読み込み中と知らせる（文書の画面の仮の画面が止めるのと同じ知らせ）
    fn refuse_while_loading(&self, cx: &mut Context<Self>) {
        self.post_notice(Shown::from(&DocumentNotice::FileLoading), cx);
    }

    /// 選んでいるタブのステータスバーに知らせる（ログはタブの画面の口が書く）。差分のタブなら、差分の一覧の画面の
    /// ステータスバーに出す（[`DiffView::post_notice`](crate::diff_view::DiffView::post_notice)）。見せる先がなければ
    /// （差分を計算している間・まだ画面を作っていないタブ）捨て、捨てたことをログに書く（`debug`、エラーは
    /// `warn` の行にはひな形だけ。全文は `trace` の行に）
    fn post_notice(&self, shown: Shown, cx: &mut Context<Self>) {
        #[cfg(test)]
        self.notices_shown
            .borrow_mut()
            .push(shown.text().to_string());
        let posted = match self.selected_content().cloned() {
            Some(TabContent::Document(view)) => {
                view.update(cx, |view, cx| view.post_notice(shown, cx));
                Ok(())
            }
            Some(TabContent::Text(tab)) => {
                tab.update(cx, |tab, cx| tab.post_notice(shown, cx));
                Ok(())
            }
            Some(TabContent::Loading(view)) => {
                view.update(cx, |view, cx| view.post_notice(shown, cx));
                Ok(())
            }
            Some(TabContent::Diff(view)) => view.update(cx, |view, cx| view.post_notice(shown, cx)),
            None => Err(shown),
        };
        let Err(shown) = posted else {
            return;
        };
        match shown.severity() {
            Severity::Info => {
                log::debug!(
                    "notice.dropped kind=info{} reason=no_document",
                    shown.logged()
                );
            }
            Severity::Error => {
                log::warn!(
                    "notice.dropped kind=error{} reason=no_document",
                    shown.logged()
                );
            }
        }
        log::trace!(
            "notice.dropped kind={} text={} reason=no_document",
            shown.kind(),
            crate::logger::value(shown.text())
        );
    }

    // ---- 選んでいるタブへの操作 ----

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_content().cloned() {
            Some(TabContent::Document(view)) => view.update(cx, |view, cx| view.save(window, cx)),
            Some(TabContent::Text(tab)) => tab.update(cx, |tab, cx| tab.save(window, cx)),
            Some(TabContent::Loading(_)) => self.refuse_while_loading(cx),
            Some(TabContent::Diff(_)) | None => {}
        }
    }

    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_content().cloned() {
            Some(TabContent::Document(view)) => {
                view.update(cx, |view, cx| view.save_as(window, cx));
            }
            Some(TabContent::Text(tab)) => tab.update(cx, |tab, cx| tab.save_as(window, cx)),
            Some(TabContent::Loading(_)) => self.refuse_while_loading(cx),
            Some(TabContent::Diff(_)) | None => {}
        }
    }

    /// パレットの「保存（ほかの変更を上書き）」
    fn save_overwriting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_content().cloned() {
            Some(TabContent::Document(view)) => {
                view.update(cx, |view, cx| view.save_overwriting(window, cx));
            }
            Some(TabContent::Text(tab)) => {
                tab.update(cx, |tab, cx| tab.save_overwriting(window, cx));
            }
            Some(TabContent::Loading(_)) => self.refuse_while_loading(cx),
            Some(TabContent::Diff(_)) | None => {}
        }
    }

    /// パレットの「ファイルを読み直す」
    fn reload_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_content().cloned() {
            Some(TabContent::Document(view)) => view.update(cx, |view, cx| {
                view.file_op(FileOp::Reload, window, cx);
            }),
            Some(TabContent::Text(tab)) => tab.update(cx, |tab, cx| {
                tab.file_op(FileOp::Reload, window, cx);
            }),
            Some(TabContent::Loading(_)) => self.refuse_while_loading(cx),
            Some(TabContent::Diff(_)) | None => {}
        }
    }

    fn copy_path(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.selected_path(cx) {
            let text = path.display().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            self.show_info(&message!("Copied path: {}", text), cx);
        }
    }

    /// いちばん新しく閉じたファイルのタブを開き直す。すでに開いているものは飛ばす。開くものがなければ知らせる。
    /// 開く位置もカーソルも、ふつうに開くときと同じ（ファイルが消えていれば、開けなかったと知らせて忘れる）
    fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 開いているかを尋ねる間は一覧を手元に取り出す（`find_file` が `self` を読むため）
        let mut closed = std::mem::take(&mut self.closed);
        let path = closed.pop_unopened(|path| self.find_file(path, cx).is_some());
        self.closed = closed;
        match path {
            Some(path) => self.open_path(&path, window, cx),
            None => self.show_error(&Message::new("No closed tab to reopen"), cx),
        }
    }

    fn reveal_in_file_manager(&self, cx: &mut Context<Self>) {
        if let Some(path) = self.selected_path(cx) {
            self.host.reveal(&path, Reveal::Select, cx);
        }
    }

    /// Vim の `:ls` `:bn` `:b 3` `:b#` `:enew` `:e ファイル` `:wa` `:qa`
    fn tab_request(&mut self, request: TabRequest, window: &mut Window, cx: &mut Context<Self>) {
        match request {
            TabRequest::List => self.go_to_file(window, cx),
            TabRequest::Next => self.send(TabsEvent::SelectNext, window, cx),
            TabRequest::Previous => self.send(TabsEvent::SelectPrevious, window, cx),
            TabRequest::Go(index) => self.select_index(index, window, cx),
            TabRequest::Last => self.send(TabsEvent::SelectLast, window, cx),
            TabRequest::Alternate => self.send(TabsEvent::SelectAlternate, window, cx),
            TabRequest::New => self.open(Open::Untitled, window, cx),
            TabRequest::Edit(name) => {
                let resolving = self.resolve_name(&name, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let path = resolving.await;
                    // Neovim と同じく、ない名前は新しいファイルとして開く（`[New]`）
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.open_path_or(&path, IfMissing::OpenNew, window, cx);
                    });
                })
                .detach();
            }
            TabRequest::WriteAll(overwrite) => self.write_all(overwrite, window, cx),
            TabRequest::CloseAll => self.close_unpinned(window, cx),
            TabRequest::DiscardAll => self.discard_unpinned(window, cx),
            TabRequest::Keys => self.open_keys(window, cx),
        }
    }
}

impl Workspace {
    /// タブの並びへの操作の受け口
    fn tab_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &NewTab, window, cx| {
            this.open(Open::Untitled, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
            this.request_close(this.tabs.selected(), window, cx);
        }))
        .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
            this.reopen_closed_tab(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| {
            this.close_others(Others::All, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseTabsToRight, window, cx| {
            this.close_others(Others::ToRight, window, cx);
        }))
        .on_action(cx.listener(|this, _: &NextTab, window, cx| {
            this.send(TabsEvent::SelectNext, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
            this.send(TabsEvent::SelectPrevious, window, cx);
        }))
        .on_action(cx.listener(|this, _: &TogglePin, window, cx| {
            this.send(TabsEvent::TogglePin(this.tabs.selected()), window, cx);
        }))
    }

    /// ファイルと設定への操作の受け口
    fn file_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.save_as(window, cx)))
            .on_action(cx.listener(|this, _: &SaveOverwriting, window, cx| {
                this.save_overwriting(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReloadFile, window, cx| {
                this.reload_file(window, cx);
            }))
            .on_action(cx.listener(|_, _: &OpenFile, window, cx| {
                Self::ask_for_files(true, window, cx, |this, paths, window, cx| {
                    this.open_paths(&paths, window, cx);
                });
            }))
            .on_action(cx.listener(|this, action: &OpenRecent, window, cx| {
                this.open_path(&action.path, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenLog, window, cx| this.open_log(window, cx)))
            .on_action(cx.listener(|this, _: &actions::ShowKeys, window, cx| {
                this.open_keys(window, cx);
            }))
            .on_action(cx.listener(Self::install_zz_command))
            .on_action(cx.listener(|this, _: &OpenThemesFolder, _, cx| {
                this.open_folder(crate::paths::themes_dir(), cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSyntaxFolder, _, cx| {
                this.open_folder(crate::paths::syntax_dir(), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleVim, window, cx| {
                this.toggle_vim(window, cx);
            }))
            // 終了。失うものがなければ、アプリの受け口（どのウインドウも書き終えるのを待ってから終了する）に渡す。
            // 確かめるときは、答えを待ってウインドウを閉じる（ウインドウがなくなればアプリは終わる）
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.loss_lets_window_close(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &CopyPath, _, cx| this.copy_path(cx)))
            .on_action(cx.listener(|this, _: &RevealInFileManager, _, cx| {
                this.reveal_in_file_manager(cx);
            }))
            // 届くのは Linux だけ（macOS には F10 の割り当ても ≡ ボタンもない）
            .on_action(cx.listener(|this, _: &actions::OpenAppMenu, window, cx| {
                this.show_app_menu(window, cx);
            }))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 1 フレーム分（ここから、ウインドウの中身を描き終えるまで）を `frame` として測る
        let frame_started = std::time::Instant::now();
        crate::instrument::frame_drawn();
        if let Some(content) = self.selected_content() {
            let title = content.title(cx);
            window.set_window_title(&format!("{title} — zz"));
        }
        let selected = self.selected_content().map(TabContent::view);
        let palette = self.palette_view();
        let title_bar = self.render_title_bar(cx);
        let content = v_flex()
            .size_full()
            .relative()
            .bg(cx.theme().background)
            // UI のフォントにない字（日本語など）を、OS が選ぶフォントから借りる（Linux だけ）
            .ui_fallbacks(cx)
            // Finder などからファイルを落としたら、それぞれタブで開く
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, window, cx| {
                this.open_paths(dropped.paths(), window, cx);
            }))
            .map(|root| Self::tab_actions(root, cx))
            .map(|root| Self::file_actions(root, cx))
            .map(|root| Self::palette_actions(root, cx))
            .map(|root| Self::compare_actions(root, cx))
            // マウスの押下とスクロールを、ほかの要素より先に見る（いちばん前の子にする）
            .child(Self::double_shift_mouse(cx))
            .child(title_bar)
            .child(div().flex_1().min_h_0().children(selected))
            .children(palette);
        // 閉じる前に書き終えるのを待っている間は、中身の上に覆いを重ねる。中身の兄弟にするのは、覆いにフォーカスが
        // あるとき、メニューから来た操作が中身の受け口（タブ・ファイルの操作）に届かないように
        let content = match self.exit_wait.cover() {
            Some(cover) => div()
                .size_full()
                .relative()
                .child(content)
                .child(cover.clone())
                .into_any_element(),
            None => content.into_any_element(),
        };
        // Linux ではウインドウの枠を自分で描く（デスクトップのタイトルバーを出さない）が、影とリサイズの縁は
        // gpui-kit の Root が付ける（ここで包むと 2 重になり、中身が内側へずれる）
        crate::instrument::element::timed(content, "workspace.prepaint", "workspace.paint")
            .since("frame", frame_started)
    }
}
