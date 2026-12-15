//! 読み込み中の表示（[`LoadingView`]）: テキストのタブで開くとき（設定の `editor.text_pane`。既定）に、ファイルを
//! 開く途中と、戻したタブ（後回しのタブ）を読む途中に、テキストのタブの代わりに出すタブの中身。
//!
//! 出すのは、ファイルの名前と、読み込み中であることと、ウインドウが出した知らせだけ。読み込み中に打ったキーは
//! 受けない（Vim にも検索バーにも渡さない）。フォーカスは持つので、アプリのコマンド（タブを閉じる・移る・パレットを
//! 開く・終了など）は、今までどおりウインドウが受ける。読み終えたら、ウインドウがテキストのタブを作って差し替える
//! （ここは読んだものを受けない）。
//!
//! 打ったものを受けないのは、受けると、読み込み中に変えた値を読んだ結果と合わせる規則・読み込みの番号の照合・
//! 知らせの保留が要るため（文書の画面の仮の画面は受けて、読み終えた中身を同じ画面に入れる）。
//!
//! タブの名前・閉じる前の確認・`:wa` で書くか・セッションに残すものは、仮の付帯情報（パスで決めた言語。戻したタブ
//! なら残したもの。中身は空で、開く読み込みの途中）から、文書の画面の仮の画面と同じ規則で答える。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestSupportExt as _, Window, div, px, rems,
};
use zz_core::app::document::{
    Access, Changes, CloseCheck, Document, DocumentEvent, FileWork, ReadTicket, SaveForce,
    SaveVerdict, Snapshot, TabName,
};
use zz_core::app::status_notice::Severity;
use zz_core::config::AppConfig;
use zz_core::text::StringText;

use crate::host::{Host, SessionText};
use crate::notices::{Notices, Shown};

/// 読み込み中であることを出す要素の ID（文書の画面とテキストのタブのステータスバーで、裏のスレッドの読み書きを出す
/// 要素と同じ ID）
const FILE_WORK_ID: &str = "file-work";

/// 読み込み中の表示
pub struct LoadingView {
    /// 仮の付帯情報（中身は空。開く読み込みの途中: [`DocumentEvent::OpeningStarted`]）
    document: Document,
    /// キーを受けずにフォーカスを持つ所
    focus: FocusHandle,
    /// 下のバーに出す知らせと、それを消すタイマー
    notices: Notices,
    /// 知らせを OS の通知にも出すかを決める設定
    config: AppConfig,
    /// OS の通知に出す入口
    host: Arc<dyn Host>,
}

impl LoadingView {
    /// 仮の付帯情報 `document` で作り、開く読み込みを始める（読み終えるまで、保存と読み直しを止める）
    pub fn new(
        config: AppConfig,
        host: Arc<dyn Host>,
        mut document: Document,
        cx: &mut Context<Self>,
    ) -> Self {
        // 返る依頼はない（読み始めたことを覚えるだけ）
        let _ = document.handle(DocumentEvent::OpeningStarted, &config);
        Self {
            document,
            focus: cx.focus_handle(),
            notices: Notices::default(),
            config,
            host,
        }
    }

    /// 待っている読み込みの番号（ウインドウが、読み終えたときに同じ読み込みかを確かめる）
    pub fn read_ticket(&self) -> Option<ReadTicket> {
        self.document.read_ticket()
    }

    /// 読んでいるファイル（無題のタブを戻しているときは `None`）
    pub fn path(&self) -> Option<&Path> {
        self.document.path()
    }

    /// タブの名前（ファイルの名前。中身はまだないので、無題のタブは空の無題のタブの名前）
    pub fn tab_name(&self) -> TabName {
        self.document.title(&StringText::new(""))
    }

    pub fn title(&self) -> String {
        self.tab_name().render()
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.document.changes() == Changes::Unsaved
    }

    pub fn is_read_only(&self) -> bool {
        self.document.access() == Access::ReadOnly
    }

    /// `:wa` で書くか（読み込みの途中なので書かない: [`SaveVerdict::Reading`]）
    pub fn judge_save(&self, force: SaveForce) -> SaveVerdict {
        self.document.judge_save(force)
    }

    /// 閉じる前に確かめるか（中身はまだないので、空の中身で答える）
    pub fn close_check(&self) -> CloseCheck {
        self.document.close_check(&StringText::new(""))
    }

    /// 最近使ったファイルに足すか（開けるかは読み終えるまで分からないので、足さない）
    pub fn remembers_as_recent(&self) -> bool {
        self.document.remembers_as_recent()
    }

    /// 裏のスレッドでしている読み書き（読み込み中）
    pub fn file_work(&self) -> Option<FileWork> {
        self.document.file_work()
    }

    /// セッションに残す中身（付帯情報・本文・カーソル）。本文は持たない（中身はまだない）ので、ファイルを開く途中
    /// なら保存済みのファイルのタブとして残り、次に戻すときに読み直す。戻したタブを読む途中は、ウインドウが後回しの
    /// タブの中身から答える（ここには尋ねない）。セッションに残さないタブは `None`
    pub fn session_parts(&self) -> Option<(Snapshot, Option<SessionText>, usize)> {
        self.document
            .keeps_in_session()
            .then(|| (self.document.snapshot(), None, 0))
    }

    /// このタブを選んだ: フォーカスを置く（キーは受けないが、アプリのコマンドはウインドウに届く）
    pub fn on_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    /// 設定を読み直した（知らせを OS の通知にも出すかに使う）
    pub fn set_config(&mut self, config: AppConfig) {
        self.config = config;
    }

    /// ウインドウが出す知らせ（ログにはひな形を書く）
    pub fn post_notice(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.notices.post(shown);
        cx.notify();
    }

    /// 出ている知らせの文と重さ（読み終えて差し替えるテキストのタブに引き継ぐ）
    pub fn shown_notice(&self) -> Option<(&str, Severity)> {
        self.notices.shown()
    }
}

impl Render for LoadingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 出ている知らせを、しばらくしたら消す。前に描いてから出した知らせは、設定が ON なら OS の通知にも出す
        // （タブの画面と同じ）
        let notices_of: fn(&mut Self) -> &mut Notices = |view| &mut view.notices;
        self.notices.schedule_clear(notices_of, cx);
        self.notices.send_os(&self.config, self.host.as_ref(), cx);
        let theme = cx.theme();
        let notice = self.notices.shown().map(|(text, severity)| {
            let color = match severity {
                Severity::Info => theme.foreground,
                Severity::Error => theme.danger,
            };
            div()
                .min_w_0()
                .truncate()
                .text_color(color)
                .child(text.to_string())
        });
        // 本文の場所は空のまま、下のバー（ステータスバーの場所）に、ファイルの名前と読み込み中であることを出す
        let bar = h_flex()
            .h(px(28.))
            .flex_none()
            .overflow_hidden()
            .items_center()
            .gap_2()
            .px(rems(0.75))
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .child(div().flex_none().child(self.title()))
            .child(
                div()
                    .id(FILE_WORK_ID)
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child("Loading")
                    .test_support(),
            )
            .children(notice);
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(div().flex_1().min_h_0())
            .child(bar)
    }
}
