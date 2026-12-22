//! テキストのタブ（`TextTab`）: Core の画面のないエディタ（`Editor`。Vim と本文の型）と付帯情報
//! （`Document`）を持ち、本文の画面（`TextPane`）で描く。
//!
//! 編集を当てるのは Core だけで、ここはテキストを変えない。キーを Core のキーに直して渡し（[`keys`]）、返った依頼の
//! うちテキストに関わらないもの（知らせ・閉じる・タブの操作・アプリのコマンド・スクロール・クリップボード）を
//! 実行する（[`effects`]）。ファイル・無題のタブ・キーの一覧・差分の一覧は、どれもこれで開く（作るのはウインドウ）。
//! 保存・ほかで書き換えられたときの読み直し・`:e!` は [`saving`]・[`reading`]。`:r`・外部コマンドは [`ex`]。
//!
//! 言語が Markdown なら、本文の画面の上にプレビューを重ねて出せる（[`preview`]）。CSV / TSV なら、本文の画面の
//! 代わりに表を出せる（[`table`]）。
//!
//! 差分のタブの一覧の画面にもなる（[`TextTab::diff_listing`]。一覧だけの決まりは [`diff_listing`]）。
//!
//! 本文の上に、検索・置換バーを出す（[`find`]）。画面の下に、ステータスバーを出す（[`status_bar`]）。モード表示の
//! 右には、本文の画面で打っているコマンドラインか、最後の知らせ（[`Notices`]。しばらくしたら消す）を出す。Vim の `:` は、ウインドウが出す `:` のパレットで打つ（[`command_line`]）。

mod actions;
mod change_marks;
mod command_line;
mod compare;
mod diff_listing;
mod effects;
mod ex;
mod find;
mod git;
mod ime;
mod key_guide;
mod keys;
mod mouse;
mod preview;
mod reading;
mod saving;
#[cfg(feature = "scene-player")]
mod scene_points;
mod status_bar;
mod table;
mod text_copy;

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{
    App, AppContext as _, BackgroundExecutor, Context, ElementInputHandler, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Task, Window, canvas, div,
};
use zz_core::app::document::{
    Access, Changes, CloseCheck, Document, DocumentEvent, Location, Loss, QueuedExternalChange,
    QueuedSave,
};
use zz_core::app::screen::SCROLL_MARGIN;
use zz_core::app::status_notice::Severity;
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::key::Millis;
use zz_core::layout::gutter::LineNumbers;
use zz_core::layout::scroll::SoftWrap;
use zz_core::layout::view::{IndentGuides, Invisibles};
use zz_core::next::ModeKind;
use zz_core::next::TabRequest;
use zz_core::next::editor::{Editing, Editor, Pressed, Taken};
use zz_core::text::history::Revision;
use zz_core::text::{RopeText, TextSource as _};

use crate::find_bar::FindBarView;
use crate::host::{Host, SessionText, TextVersion, WriteWatches};
use crate::notices::{Notices, Shown};
use crate::text_pane::{ChangeBase, Highlight, PaneOptions, Reach, TextPane};

/// テキストのタブ
pub struct TextTab {
    editor: Editor,
    document: Document,
    pane: Entity<TextPane>,
    config: AppConfig,
    /// 付帯情報に最後に渡したテキストの版（保存していない変更の印に使う）
    shown: Revision,
    /// 本文の画面に最後に渡したテキストの世代（変わったら、測ったものを捨てて描き直してもらう。変換中の文字でも
    /// 変わる）
    drawn: u64,
    /// キーの時刻を数える時計（`jk` の待ちなど。GPUI の時間で数える）
    clock: Clock,
    /// ステータスバーに出している知らせと、それを消すタイマー
    notices: Notices,
    /// このタブで写したあと、まだ読み戻していない OS のクリップボード（次のキーの前に読んで Vim に渡す）
    clipboard: ClipboardState,
    /// 本文の上で左のボタンを押したまま引いているときの、押した所の単位と範囲
    pressed: mouse::Pressed,
    /// ファイル・セッションに触る入口
    host: Arc<dyn Host>,
    /// 裏で書いている保存（書いていなければ `None`）
    writing: Option<saving::Writing>,
    /// 書いている間・変換の途中に頼まれた、このタブのファイルへの保存
    queued_save: Option<QueuedSave>,
    /// 変換の途中に頼まれた、ほかのファイルへの保存と写し（変換が終わったら頼まれた順に書く）
    writes_after_composition: Vec<saving::DeferredWrite>,
    /// 変換の途中に届いた、外の変更を確かめた結果（タブに戻ったときの印か、読み直した中身。変換が終わったら決め直す:
    /// [`reading`]）
    queued_external_change: Option<QueuedExternalChange>,
    /// 裏で書いている保存と `:w ファイル` の写しの、書き終えた合図と結果（タブを閉じたらウインドウに渡す）
    write_watches: WriteWatches,
    /// `:!` `:r !` `:{範囲}!` で動かしている外部コマンド（[`ex`]）。捨てるとプロセスも止まる（タブを閉じたとき・次の
    /// コマンドを動かしたとき）
    running_command: Option<Task<()>>,
    /// ステータスバーの位置と選択の要約を、最後に数えた所（描くたびには数え直さない）
    status: status_bar::Counted,
    /// 検索・置換バー
    find: FindBarView,
    /// Vim の `/` `?` で検索バーを開く前のスクロール位置（取り消したら戻す。`/` `?` を打っていなければ `None`）
    search_scroll: Option<zz_core::layout::scroll::Scroll>,
    /// 本文の場所に出すもの（本文の画面か、その上に重ねたプレビュー）
    body: preview::Body,
    /// 今の世代の全文の写し（全文を 1 つの文字列で使う処理は、ここから借りる）
    text_copy: text_copy::TextCopy,
    /// ファイルか、差分の一覧か（[`diff_listing`]）
    role: diff_listing::Role,
    /// ステータスバーの git の表示（[`git`]）
    git: git::Git,
    /// 続きのキーと、基本のキーの一覧を出す帯（[`key_guide`]）
    key_guide: key_guide::KeyGuideBand,
    _subscriptions: Vec<Subscription>,
}

/// ウインドウへの頼み
#[derive(Debug, Clone)]
pub enum TextTabEvent {
    /// `:q`: 閉じる（保存していない変更があれば、ウインドウが尋ねる）
    CloseRequested,
    /// `:q!` `ZQ`: 保存していない変更を捨てて閉じる
    DiscardRequested,
    /// 閉じて、閉じたあとのタブに知らせる（`:x` で、ファイルがほかで消えていた）
    CloseWithNotice(zz_core::app::document::DocumentNotice),
    /// `:ls` `:bn` などのタブの並びへの頼み
    Tabs(TabRequest),
    /// テキストが変わったので、セッションに残し直す
    PersistRequested,
    /// ファイルが落とされた（本文の画面の上に重ねたプレビューが受ける。ウインドウが開く）
    FilesDropped(Vec<std::path::PathBuf>),
    /// Vim の `:` を開いた: `:` のパレットを出す（中身は Vim が入れた最初の文字。Visual からなら `'<,'>`）。決めたら
    /// [`TextTab::submit_ex_palette`]、取り消したら [`TextTab::cancel_ex_palette`] を呼んでもらう。出す所がなければ
    /// （差分の一覧）、打った文字は Core が持ち、ステータスバーに出す
    ExPalette(String),
    /// 変更箇所の印を押した: 印と同じ相手（`with`）の差分のタブを開き、今のテキストの `line` 行目（1 始まり）の変更の
    /// 頭にカーソルを置く（[`change_marks`]）
    CompareAt {
        with: crate::registry::Compare,
        line: usize,
    },
}

impl EventEmitter<TextTabEvent> for TextTab {}

impl EventEmitter<find::TextEdited> for TextTab {}

/// キーの時刻を数える時計
struct Clock {
    executor: BackgroundExecutor,
    started: Instant,
}

impl Clock {
    fn now(&self) -> Millis {
        let elapsed = self.executor.now().saturating_duration_since(self.started);
        Millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
    }
}

/// OS のクリップボードを読み戻すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipboardState {
    /// 読んだ中身が Vim のレジスタにある
    Read,
    /// 次のキーの前に読む（タブを選んだ・このタブで写した）
    Unread,
}

/// 作るときの中身: 付帯情報・テキスト・カーソル・いちばん上に見えている行（セッションから戻すとき）
pub struct Opened {
    pub document: Document,
    pub text: RopeText,
    pub cursor: usize,
    pub top_line: usize,
}

impl Opened {
    /// zz が作った中身 `text`（キーの一覧）を見せる、読むだけの使い捨てのタブ（[`Document::disposable`]。閉じる前に
    /// 確かめず、セッションに残さない）
    pub fn disposable(text: &str, language: zz_core::syntax::Language) -> Self {
        Self {
            document: Document::disposable(language),
            text: RopeText::new(text),
            cursor: 0,
            top_line: 0,
        }
    }
}

impl TextTab {
    pub fn new(
        config: AppConfig,
        host: Arc<dyn Host>,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Opened {
            mut document,
            text,
            cursor,
            top_line,
        } = opened;
        let cursor = zz_core::text::floor_char_boundary(&text, cursor.min(text.len()));
        let settings = document.vim_settings(&config, crate::registry::leader(&config));
        let mut editor = Editor::new(text, cursor, settings);
        // 改行で終わっているかを、付帯情報が追い始める（空にしてから入れ直したテキストの保存で、終わりの改行を戻す）
        document.note_text(editor.text());
        // Vim に渡した Event と反応を、ログに書く（`ex.handled`・`ex.ran`・`vim.handled`）
        editor.on_vim_handled(crate::logger::vim_handled);
        editor.set_key_style(config.keymap);
        // Vim を切っていれば、行の終わり（改行の前）にも置ける（作ったときは Vim の Normal モードで、置ける所に直る）
        if config.keymap == KeyStyle::Plain {
            editor.place_cursor(cursor);
        }
        let options = pane_options(&document, &config);
        // 変更箇所の印は、開いた時点のテキストと比べる（無題のタブは比べない）。保存していない変更を残して戻したタブは、
        // 戻した本文でなく、ディスクの保存済みの中身と比べる（比べるときに読む）。保存したら保存した中身、読み直したら
        // 読んだ中身と比べ直す
        let base = match (document.path(), document.changes()) {
            (None, _) => ChangeBase::Nothing,
            (Some(_), Changes::Saved) => ChangeBase::Text(editor.text().clone()),
            (Some(_), Changes::Unsaved) => ChangeBase::OnDisk,
        };
        let pane = cx.new(|cx| {
            let mut pane = TextPane::new(options, Reach::Editing, cx);
            pane.compare_with(base, cx);
            pane
        });
        let interceptor = Self::intercept_keys(cx);
        let mouse = cx.subscribe_in(&pane, window, Self::pane_event);
        let (find, [pattern, replacement]) = FindBarView::new(window, cx);
        let edited = cx.subscribe_in(
            &cx.entity(),
            window,
            |this, _, _: &find::TextEdited, window, cx| this.text_edited(window, cx),
        );
        // 配色（OS の外観の明るい / 暗いやテーマ）が変わったら、本文とプレビューのコードブロックの列の色を合わせる
        let theme_changed =
            cx.observe_global_in::<gpui_kit::component::Theme>(window, |this, window, cx| {
                let language = this.document.language().clone();
                let highlight = Highlight::from(this.document.highlights());
                this.pane
                    .update(cx, |pane, cx| pane.theme_changed(&language, highlight, cx));
                this.sync_preview(window, cx);
            });
        let mut this = Self {
            shown: editor.revision(),
            drawn: editor.buffer().generation(),
            editor,
            document,
            pane,
            config,
            clock: Clock {
                executor: cx.background_executor().clone(),
                started: cx.background_executor().now(),
            },
            notices: Notices::default(),
            clipboard: ClipboardState::Unread,
            pressed: mouse::Pressed::Released,
            host,
            writing: None,
            queued_save: None,
            writes_after_composition: Vec::new(),
            queued_external_change: None,
            write_watches: WriteWatches::default(),
            running_command: None,
            status: status_bar::Counted::default(),
            find,
            search_scroll: None,
            body: preview::Body::Text,
            text_copy: text_copy::TextCopy::default(),
            role: diff_listing::Role::File,
            git: git::Git::default(),
            key_guide: key_guide::KeyGuideBand::default(),
            _subscriptions: vec![
                interceptor,
                mouse,
                pattern,
                replacement,
                edited,
                theme_changed,
            ],
        };
        this.send_text(cx);
        this.show_selections(cx);
        // テキストが重ければ、切ったものと戻し方を知らせる
        if let Some(notice) = this.document.opening_notice(&this.config) {
            this.notice(notice);
        }
        // 残したいちばん上の行から描き、そこからカーソルが見えなければ見える所までスクロールする
        this.pane.update(cx, |pane, cx| {
            pane.scroll_to_line(top_line, cx);
            pane.reveal_cursor(cx);
        });
        // プレビュー・表で見せていたタブ（セッションから戻した）は、プレビュー・表で開く
        this.sync_body(window, cx);
        this.refresh_git(window, cx);
        this
    }

    /// 開いているファイル（無題のタブなら `None`）
    pub fn path(&self) -> Option<&std::path::Path> {
        self.document.path()
    }

    /// タブの名前
    pub fn tab_name(&self) -> zz_core::app::document::TabName {
        self.document.title(self.editor.text())
    }

    pub fn title(&self) -> String {
        self.tab_name().render()
    }

    /// 保存していない変更があるか
    pub fn has_unsaved_changes(&self) -> bool {
        self.document.changes() == Changes::Unsaved
    }

    /// 読み取り専用か
    pub fn is_read_only(&self) -> bool {
        self.document.access() == Access::ReadOnly
    }

    /// 閉じる前に確かめるか。変換中の文字は版に出ず、書いている保存にも入らないので、変換の途中なら確かめる
    pub fn close_check(&self) -> CloseCheck {
        match self.document.close_check(self.editor.text()) {
            CloseCheck::Close | CloseCheck::AfterWriting(_)
                if self.editor.composition().is_some() =>
            {
                CloseCheck::Confirm(Loss::UnsavedChanges)
            }
            check => check,
        }
    }

    /// このタブのファイルに保存するか（付帯情報が、ディスクを見ずに決める。`:wa` も使う）
    pub fn judge_save(
        &self,
        force: zz_core::app::document::SaveForce,
    ) -> zz_core::app::document::SaveVerdict {
        self.document.judge_save(force)
    }

    /// 最近開いたファイルに足すか
    pub fn remembers_as_recent(&self) -> bool {
        self.document.remembers_as_recent()
    }

    /// 使い捨てのタブか（[`Document::is_disposable`]。キーの一覧）
    pub fn is_disposable(&self) -> bool {
        self.document.is_disposable()
    }

    /// 本文が 0 文字か
    pub fn is_text_empty(&self) -> bool {
        self.editor.text().len() == 0
    }

    /// 次に起動したときのために保存しておく中身（付帯情報・テキスト・カーソル）。セッションに残さないタブ（使い
    /// 捨て・手付かずの新しいファイル）は `None`。テキストは無題のタブと保存していないファイルだけで、Rope の
    /// clone（O(1)）を渡す。版（このタブの番号と文書の世代）を添え、本文が変わっていなければ書き直させない
    pub fn session_parts(
        &self,
    ) -> Option<(zz_core::app::document::Snapshot, Option<SessionText>, usize)> {
        if !self.document.keeps_in_session() {
            return None;
        }
        let snapshot = self.document.snapshot();
        let keep_text =
            snapshot.location == Location::Untitled || snapshot.changes == Changes::Unsaved;
        let text = keep_text.then(|| self.session_text());
        Some((snapshot, text, self.editor.shown_cursor()))
    }

    /// セッションに残す本文（Rope の clone。版を添える）
    fn session_text(&self) -> SessionText {
        let version = TextVersion {
            view: self.pane.entity_id().as_u64(),
            generation: self.document.generation(),
        };
        SessionText::live(self.editor.text().rope().clone(), version)
    }

    /// 裏のスレッドでしている読み書き（[`Document::file_work`]）
    pub fn file_work(&self) -> Option<zz_core::app::document::FileWork> {
        self.document.file_work()
    }

    /// いちばん上に見えている行（セッションに残す・左右に並べた差分の一覧をそろえる）
    pub fn top_line(&self, cx: &App) -> usize {
        self.pane.read(cx).top_line()
    }

    /// 本文の画面（差分のタブが、スクロールの知らせを受ける）
    pub(crate) fn pane(&self) -> &Entity<TextPane> {
        &self.pane
    }

    /// このタブを選んだ: 本文の画面（表で書いているセルがあればその入力欄）にフォーカスを置き、カーソルの点滅を
    /// 始めから数え直し、クリップボードを次のキーの前に読み直し、ほかで書き換えられていないかを確かめる
    pub fn on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_body(window, cx);
        self.pane.update(cx, TextPane::restart_blink);
        self.clipboard = ClipboardState::Unread;
        self.restart_key_guide();
        self.returned(window, cx);
    }

    /// ほかのタブを選んで離れた: 検索バーで `/` `?` を打っていたら取り消す。Visual モードなら抜ける（Vim の `gt` と
    /// 同じく Normal モードに戻り、上下に動くときの列を保つ）。表を出しているなら、表に知らせて表の選択をやめる（表の
    /// `gt` と同じ。テキストの Vim はいつも Normal モード）
    pub fn on_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 検索バーで打っている `/` `?` は取り消す（戻ってきたとき、本文のキーが見えないコマンドラインに入らない）
        if self.find.types_vim_search() {
            self.send_find(zz_core::app::find::FindEvent::Hide, window, cx);
        }
        if crate::table_pane::table_left(self, window, cx) {
            return;
        }
        if self.editor.mode().is_visual() {
            self.editor.leave_visual_for_tab();
            self.show_changes(cx);
            log::debug!("vim.visual_left by=tab_switch");
            cx.notify();
        }
    }

    /// 設定を読み直した: 覚え直し、Vim の設定と本文の画面の見せ方と表を替える（本文の画面で開くかは、タブを作る
    /// ときにだけ読む）
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self
            .document
            .vim_settings(&config, crate::registry::leader(&config));
        self.editor.set_settings(settings);
        self.editor.set_key_style(config.keymap);
        self.config = config;
        // 言語の定義ファイルを読み直していれば、同じ名前の新しい定義に差し替えて色を付け直す
        let languages = crate::languages::current();
        if let Some(language) = languages.by_name(self.document.language().name()) {
            self.send_document(DocumentEvent::DefinitionReloaded(language), window, cx);
        }
        let options = self.pane_options();
        self.pane
            .update(cx, |pane, cx| pane.set_options(options, cx));
        crate::table_pane::sync_table_settings(self, cx);
        // 設定で表で見せるかが変わったかもしれない
        self.sync_body(window, cx);
        // Vim を切り替えたら、カーソルの形と検索の一致の塗りも変わる
        self.show_selections(cx);
        cx.notify();
    }

    /// ウインドウが出す知らせ（ファイルを開けなかったなど。ログにはひな形を書く）
    pub fn post_notice(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.notices.post(shown);
        cx.notify();
    }

    /// 読み込み中の表示に出ていた知らせ（文 `text`・重さ `severity`）を、差し替えたこのタブで出し続ける（ログには
    /// 出したときに書いてあるので、書かない）。このタブがもう知らせを出していれば（重いテキストを開いたときの知らせ）、
    /// そちらを残す（中身を入れたときの知らせが、読み込み中の知らせを替える）
    pub fn take_over_notice(&mut self, text: String, severity: Severity, cx: &mut Context<Self>) {
        if self.notices.text().is_some() {
            return;
        }
        self.notices.show(text, severity);
        cx.notify();
    }

    /// 本文の画面にフォーカスがあるか
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.pane
            .read(cx)
            .focus_handle()
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// 今の世代の全文。世代が同じなら前と同じ写し（同じ `Arc`）を貸すので、何度呼んでも写すのは世代ごとに 1 回。
    /// 全文を 1 つの文字列で使う処理（保存・プレビュー・次の同じ語を選ぶ・ファイルの検索のプレビュー）は、ここから
    /// 借りる
    pub fn whole_text(&self) -> Arc<str> {
        self.text_copy
            .get(self.editor.buffer().generation(), self.editor.text())
    }

    /// テキストの版が変わっていれば付帯情報に渡し、世代が変わっていれば本文の画面に描き直してもらう。版が
    /// 変わったら true
    fn show_text(&mut self, cx: &mut Context<Self>) -> bool {
        let revision = self.editor.revision();
        let changed = revision != self.shown;
        if changed {
            self.tell_revision(revision);
        }
        if self.editor.buffer().generation() != self.drawn {
            self.send_text(cx);
        }
        changed
    }

    /// テキストの版 `revision` を付帯情報に渡す（版を渡すだけで、付帯情報の依頼（残し直す）は呼び出し側が出す）
    fn tell_revision(&mut self, revision: Revision) {
        self.shown = revision;
        // 改行で終わっていたテキストを空にしたかを、版の前に渡す（保存で末尾の改行を戻すかに使う）
        self.document.note_text(self.editor.text());
        let _ = self
            .document
            .handle(DocumentEvent::TextChanged(revision), &self.config);
    }

    /// 今のテキストと、前に渡してからの変更の一覧と、色を付けるか（付帯情報が決める）を本文の
    /// 画面に渡す。世代が変わっていれば、変わったと知らせる（[`find::TextEdited`]）
    fn send_text(&mut self, cx: &mut Context<Self>) {
        let generation = self.editor.buffer().generation();
        if generation != self.drawn {
            cx.emit(find::TextEdited);
            self.preview_text_changed(cx);
        }
        self.drawn = generation;
        let text = self.editor.text().clone();
        let changes = self.editor.take_changes();
        let language = self.document.language().clone();
        let highlight = Highlight::from(self.document.highlights());
        self.pane.update(cx, |pane, cx| {
            pane.edited(text, &changes, &language, highlight, cx);
        });
    }

    /// Core の入口を呼ぶ前に、最後に描いた画面の見えている範囲と折り返した行の段（`H` `L` `Ctrl-F` `gj` など）と、
    /// テキストを変える操作を通すか（読み取り専用のタブなどでは止める）を渡す
    fn prepare(&mut self, cx: &App) {
        let pane = self.pane.read(cx);
        self.editor.set_screen(pane.viewport(), pane.screen_rows());
        let editing = if self.document.blocks_edits() {
            Editing::Blocked
        } else {
            Editing::Allowed
        };
        self.editor.set_editing(editing);
    }

    /// Core の入口が返したあと: 止めたなら止めたと知らせ、返った依頼を実行する。だれかが受けたら（止めたときも）
    /// true
    fn finish(&mut self, pressed: Pressed, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Pressed { taken, requests } = pressed;
        if taken == Taken::Blocked {
            self.notice_edit_blocked();
        }
        self.after_press(requests, window, cx);
        taken != Taken::Nobody
    }

    /// テキストを変える操作を止めた（読み取り専用のタブなど）と知らせる
    fn notice_edit_blocked(&mut self) {
        let notice = self.document.blocked_edit_notice();
        self.set_notice(Shown::of(&notice));
    }

    /// Vim の外で選択を置いた（マウス・次の同じ語を選ぶ）: Core に渡して Vim に知らせ、返った依頼を実行する
    fn select(
        &mut self,
        selections: &zz_core::text::Selections,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare(cx);
        let requests = self.editor.select(selections);
        self.after_press(requests, window, cx);
    }

    /// 行・列（1 始まり。`ファイル:行:列` で開いた）にカーソルを置き、見えるようにスクロールする。範囲の外は端に
    /// 丸める。Vim の外で置いたカーソルとして渡すので、Normal モードなら置ける位置に直る
    pub fn go_to_position(
        &mut self,
        position: zz_core::cli::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = zz_core::cli::offset_at(self.editor.text(), position);
        self.select(&zz_core::text::Selections::cursor(offset), window, cx);
        // 表で見せているなら、指した位置のセルへ
        crate::table_pane::table_follow_offset(self, offset, window, cx);
        cx.notify();
    }

    /// 選択の一覧と、Core が決める塗り方・カーソルの形と、IME の変換中の文字の範囲と、塗る検索の一致を、本文の
    /// 画面に渡す
    fn show_selections(&mut self, cx: &mut Context<Self>) {
        let selections = self.editor.drawn_selections();
        let (shape, cursor) = (self.editor.selection_shape(), self.editor.cursor_shape());
        let composition = self
            .editor
            .composition()
            .map_or_else(Vec::new, |composition| composition.ranges().to_vec());
        let empty_last_line = self.drawn_empty_last_line();
        let matches = self.painted_matches();
        self.pane.update(cx, |pane, cx| {
            pane.select(&selections, shape, cursor, cx);
            pane.mark_composition(composition, cx);
            pane.count_empty_last_line(empty_last_line, cx);
            pane.highlight_matches(matches, cx);
        });
    }

    /// 知らせを出す。ログには、文のひな形か知らせの形を書き、全文は `trace` の行にだけ書く（[`Notices::post`]）
    fn set_notice(&mut self, shown: Shown) {
        self.notices.post(shown);
    }

    /// ステータスバーのモード表示の右に出す文: 本文の画面で打っているコマンドライン、なければ知らせ（`:` のパレットで
    /// 打っている文字は、パレットの入力欄に見えている）
    fn message_text(&self) -> Option<(String, Severity)> {
        if let Some((kind, typed)) = self.command_line_on_body() {
            return Some((format!("{}{typed}", kind.symbol()), Severity::Info));
        }
        self.notices
            .shown()
            .map(|(text, severity)| (text.to_string(), severity))
    }
}

/// 本文の画面の見せ方: 折り返し・タブの幅・行番号は付帯情報（このタブで切り替えていなければ設定）から、カーソルの
/// 上下の余白はタブの本文と同じ値、点滅は設定から。不可視文字は付帯情報（大きいテキストでなければ見せる）から。
/// 字下げの線は、字下げで構造を表す言語（プレーンテキスト以外）でだけ引く
fn pane_options(document: &Document, config: &AppConfig) -> PaneOptions {
    PaneOptions {
        soft_wrap: if document.soft_wraps(config) {
            SoftWrap::On
        } else {
            SoftWrap::Off
        },
        tab_width: document.tab_width(config),
        scroll_margin: SCROLL_MARGIN,
        line_numbers: if document.shows_line_numbers(config) {
            LineNumbers::Shown
        } else {
            LineNumbers::Hidden
        },
        blinking: config.cursor.blinking,
        invisibles: if document.shows_invisibles() {
            Invisibles::Shown
        } else {
            Invisibles::Hidden
        },
        indent_guides: if document.language().is_plain() {
            IndentGuides::Hidden
        } else {
            IndentGuides::Shown
        },
        change_marks: config.editor.change_marks.into(),
    }
}

impl Render for TextTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）。前に描いて
        // から出した知らせは、設定が ON なら OS の通知にも出す
        let notices_of: fn(&mut Self) -> &mut Notices = |tab| &mut tab.notices;
        self.notices.schedule_clear(notices_of, cx);
        self.notices.send_os(&self.config, self.host.as_ref(), cx);
        // フォーカスが移るとウインドウごと描き直すので、描くたびに決めて本文の画面に渡す
        let cursor = self.cursor_display(window, cx);
        self.pane.update(cx, |pane, _| pane.display_cursor(cursor));
        let status_bar = self.owns_status_bar().then(|| self.render_status_bar(cx));
        let find_bar = self.render_find_bar(cx);
        let filter_bar = crate::table_pane::render_filter_bar(self, cx);
        let sort_bar = crate::table_pane::render_sort_bar(self, cx);
        // 表を出している間は、本文の画面を描かない
        let body = match self.render_table_body(cx) {
            Some(table) => table,
            None => self.render_text_body(cx),
        };
        let body = self.with_key_guide(body, window, cx);
        let element = crate::view_toggles::on_view_toggles(div(), Self::send_document, cx);
        // プレビューのときだけ効くショートカット（コピー・すべてを選ぶ）のための文脈
        let element = if self.shows_preview() {
            element.key_context(crate::actions::PREVIEW_CONTEXT)
        } else {
            element
        };
        let element = self.with_table_root(element, cx);
        let element = crate::table_pane::with_table_actions(element, cx);
        Self::with_edit_actions(element, cx)
            .on_action(cx.listener(Self::toggle_preview))
            .on_action(cx.listener(Self::toggle_key_guide))
            .size_full()
            .flex()
            .flex_col()
            .children(find_bar)
            .children(filter_bar)
            .children(sort_bar)
            .child(body)
            .children(status_bar)
    }
}

impl TextTab {
    /// 本文の場所: 本文の画面と、IME の受け口と、重ねたプレビュー
    fn render_text_body(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        // IME の受け口は、描くたびに登録し直す（文字を打てるモードの間だけ。フォーカスがなければ GPUI が登録しない）
        let input = self
            .pane
            .read(cx)
            .focus_handle()
            .cloned()
            .filter(|_| self.takes_text_input())
            .map(|focus| (focus, cx.entity()));
        let input_handler = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                if let Some((focus, tab)) = input {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, tab), cx);
                }
            },
        )
        .absolute()
        .size_full();
        let preview = self.render_preview(cx);
        let body = div().relative().flex_1().min_h_0();
        // Vim を切っている間だけ、Linux のコピー・切り取り・貼り付け・すべてを選ぶ・やり直すのショートカットが効く文脈に
        // する（Vim を使っている間は、同じキーが Vim のキー）。Vim の Insert モードの間は、Vim が受けない Linux の
        // Ctrl-V（貼り付け）が効く文脈にする
        let body = match self.editor.key_style() {
            KeyStyle::Plain => body.key_context(crate::actions::TEXT_WITHOUT_VIM_CONTEXT),
            KeyStyle::Vim if self.editor.mode() == ModeKind::Insert => {
                body.key_context(crate::actions::VIM_INSERT_CONTEXT)
            }
            KeyStyle::Vim => body,
        };
        body.child(self.pane.clone())
            .child(input_handler)
            .children(preview)
            .into_any_element()
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod ui_tests;
