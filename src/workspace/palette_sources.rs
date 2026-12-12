//! パレットで選ぶ 3 つの材料集めと、選ばれたことの反映: ファイルの検索（Cmd-P）・すべてを検索・テーマの選択。
//!
//! - ファイルの検索: 開いているタブ・最近使ったファイル・同じフォルダのファイルを候補にしてパレットに渡す。
//!   プレビューのために、候補の中身を読む入口（[`FilePreviews`]）も一緒に渡す。
//!   選ばれたファイルが開いていればそのタブに移り、開いていなければ新しいタブで開く（[`super::palette_control`]）。
//! - すべてを検索: コマンドパレットと同じ項目と、開いているタブ・最近使ったファイルを渡す（同じフォルダのファイルと
//!   プレビューはない）。選ばれたことの反映はコマンドパレット・ファイルの検索と同じ（[`super::palette_control`]）。
//! - テーマの選択: テーマの名前を渡す。選んでいる行のテーマを試しに当て、決めたら設定ファイルの
//!   `theme.preset` に書く（設定ファイルをタブで開いていれば、ディスクでなくそのタブの文に）。Esc などで閉じたら
//!   元のテーマに戻す（[`super::palette_control`]）。
//!
//! 候補の並びとプレビューの切り出しは `zz-core` の [`go_to_file`] と [`search_everywhere`]。ディスクは [`Host`] 越しに読む。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, Context, Window};
use zz_core::app::document::Verdict;
use zz_core::app::go_to_file::{self, Candidate, OpenTab, Preview, Source};
use zz_core::app::search_everywhere;
use zz_core::app::setup::{self, SetupChoice};
use zz_core::app::tabs::TabId;
use zz_core::config::NonBlank;
use zz_core::message;

use super::palette_control::PaletteScope;
use super::tab_slot::TabText;
use super::{Workspace, config_watch};
use crate::config_file::WriteProblem;
use crate::host::Host;
use crate::i18n::t;
use crate::palette_view::{PaletteContent, PreviewSource};
use crate::tab_content::TabContent;

/// プレビューのために読む先頭の大きさ
const PREVIEW_BYTES: u64 = 64 * 1024;
/// 同じフォルダから拾うファイルの数の上限（大きなフォルダで固まらないように）
const DIRECTORY_LIMIT: usize = 2000;

/// ファイルの検索の候補の中身を読む入口: 開いているタブは保存前の中身、ほかはディスクの先頭。機微なタブと、機微な
/// 定義に当たるファイル（パスか、ディスクから読んだ先頭・保存しておいた本文の 1 行目で当たるもの）は、中身を出さない
/// （素の本文には、伏せる項目の値も出る）。
///
/// プレビューを出すのは選んだ 1 件だけなので、ここはシンボリックリンクを解いて当てる
/// （[`crate::languages::detect_path_resolving`]。リンクの先だけが機微な定義に当たるファイルの中身を出さない。
/// 解くのは機微な定義があって字面で当たらないときだけなので、問うのは 1 回）。候補の一覧そのものは字面だけで
/// 当てる（打つたびに何十件も引くので解かない）
struct FilePreviews {
    host: Arc<dyn Host>,
    tabs: HashMap<TabId, TabText>,
}

impl PreviewSource for FilePreviews {
    fn preview(&self, candidate: &Candidate, cx: &App) -> Option<Preview> {
        if candidate
            .path
            .as_deref()
            .is_some_and(|path| crate::languages::detect_path_resolving(path).is_sensitive())
        {
            return None;
        }
        match (&candidate.source, &candidate.path) {
            (Source::Tab(id), _) if self.tabs.contains_key(id) => match self.tabs.get(id)? {
                TabText::View(view) => {
                    let view = view.read(cx);
                    (!view.is_sensitive()).then(|| go_to_file::preview_text(&view.text(cx)))
                }
                // 画面を作れば 1 行目で機微なタブになる本文もあるので、パスのあるタブは本文でも当て直す
                TabText::FromSession(text) => (!candidate
                    .path
                    .as_deref()
                    .is_some_and(|path| crate::languages::detect(path, text).is_sensitive()))
                .then(|| go_to_file::preview_text(text)),
                TabText::Sensitive => None,
            },
            // まだ画面を作っていない保存済みのファイルのタブは、ディスクの先頭（タブは作らない）。1 行目だけで
            // 機微な定義に当たるファイルもあるので、読んだ先頭でも当て直す（タブで開くときと同じ判定）
            (_, Some(path)) => {
                let bytes = self.host.read_head(path, PREVIEW_BYTES)?;
                (!crate::languages::detect(path, &String::from_utf8_lossy(&bytes)).is_sensitive())
                    .then(|| go_to_file::preview(&bytes))
            }
            (_, None) => None,
        }
    }
}

impl Workspace {
    pub(super) fn go_to_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Files,
            |this, _, cx| {
                let _span = crate::instrument::span("go_to_file.candidates");
                PaletteContent::Files {
                    candidates: this.go_to_file_candidates(cx),
                    previews: Box::new(FilePreviews {
                        host: this.host.clone(),
                        tabs: this
                            .slots_in_order()
                            .filter_map(|(tab, slot)| Some((tab.id, slot.tab_text()?)))
                            .collect(),
                    }),
                }
            },
            window,
            cx,
        );
    }

    /// すべてを検索を開く（開いていれば閉じる）
    pub(super) fn search_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Everywhere,
            |this, _, cx| {
                let (entries, recent) = this.palette_entries_and_recent(cx);
                let candidates = this.with_open_tabs(cx, |open| {
                    search_everywhere::file_candidates(open, this.recent.paths())
                });
                PaletteContent::Everywhere {
                    entries,
                    recent,
                    candidates,
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn select_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Themes,
            |_, _, cx| theme_choices(cx),
            window,
            cx,
        );
    }

    /// 候補: 開いているタブ（並び順）・最近使ったファイル・選んでいるファイルと同じフォルダのファイル
    fn go_to_file_candidates(&self, cx: &App) -> Vec<Candidate> {
        let directory = self
            .selected_folder(cx)
            .map_or_else(Vec::new, |dir| self.host.list_files(&dir, DIRECTORY_LIMIT));
        self.with_open_tabs(cx, |open| {
            go_to_file::candidates(open, self.recent.paths(), &directory)
        })
    }

    /// 開いているタブ（並び順。ID・ファイルの場所・名前）を、候補を作る `make` に渡す
    fn with_open_tabs<R>(&self, cx: &App, make: impl FnOnce(&[OpenTab<'_>]) -> R) -> R {
        let tabs: Vec<(_, Option<PathBuf>, String)> = self
            .slots_in_order()
            .map(|(tab, slot)| (tab.id, slot.path(cx), slot.title(cx)))
            .collect();
        let open: Vec<OpenTab<'_>> = tabs
            .iter()
            .map(|(id, path, title)| OpenTab {
                id: *id,
                path: path.as_deref(),
                title,
            })
            .collect();
        make(&open)
    }

    /// 選んでいる行のテーマを試しに当てる（設定はまだ変えない）
    pub(super) fn preview_theme(
        &mut self,
        name: &NonBlank,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut config = self.config.clone();
        config.theme.preset = name.clone();
        crate::theme::apply(&config, window, cx);
    }

    /// 選んだテーマをその場で全体に当てて、設定ファイルの `theme.preset` に書く（[`Self::write_settings`]）
    pub(super) fn choose_theme(
        &mut self,
        name: &NonBlank,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.theme.preset = name.clone();
        self.push_config(window, cx);
        match self.write_settings(&[SetupChoice::Theme(name.as_str().into())], window, cx) {
            Ok(Written::File) => self.show_info(&message!("Theme set to {}", name), cx),
            Ok(Written::Tab) => self.show_info(
                &message!(
                    "Theme set to {} (in the open settings tab: save it to keep the choice)",
                    name
                ),
                cx,
            ),
            Err(failure) => self.show_error(
                &message!("Cannot write the settings file: {}", failure.text),
                cx,
            ),
        }
    }

    /// 値（テーマの選択の `theme.preset`・初期設定の言語とキーとテーマ）を設定ファイルに書き、書いた先を返す。
    ///
    /// ふつうはディスクの設定ファイルに書く。設定ファイルをタブで開いていても、そのタブに保存していない変更が
    /// なければディスクに書き、タブは書いたものを読み直す（「ほかで書き換えられた」とは知らせない。画面をまだ
    /// 作っていないタブは、開くときに新しい中身を読む）。
    ///
    /// タブに保存していない変更があるときだけ、ディスクではなくそのタブの文を書き換える（ふつうの編集なので元に戻せ、
    /// タブは変更ありのまま。保存は利用者がする。いくつ書いても編集は 1 回）。ディスクに書くと、そのタブの古い文を
    /// あとで保存したときに古い値で上書きしてしまうため。書き換えの計算は、ディスクに書くときと同じ Core の関数。
    /// まだ画面を作っていないタブは、読み込んでから書き換える（選ばない）。
    ///
    /// 読み取り専用のタブと、2 つ以上のタブで開いているときは、どこにも書かずにわけを返す（どちらかに書くと、
    /// もう片方の古い文で上書きされうる）
    pub(super) fn write_settings(
        &mut self,
        choices: &[SetupChoice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Written, WriteFailure> {
        let tabs: Vec<TabId> = match self.host.config_path() {
            Some(path) => self.tabs_of_file(&path, cx).map(|(id, _)| id).collect(),
            None => Vec::new(),
        };
        let id = match tabs.as_slice() {
            [] => return self.write_settings_to_file(choices, window, cx),
            [id] => *id,
            _ => {
                return Err(WriteFailure {
                    reason: "many_tabs",
                    text: t("The settings file is open in more than one tab").to_string(),
                });
            }
        };
        let (read_only, unsaved) = self.slots.get(&id).map_or((false, false), |slot| {
            (slot.is_read_only(cx), slot.has_unsaved_changes(cx))
        });
        if read_only {
            return Err(read_only_tab());
        }
        if !unsaved {
            let written = self.write_settings_to_file(choices, window, cx)?;
            if let Some(view) = self.content(id).and_then(TabContent::document).cloned() {
                view.update(cx, |view, cx| view.read_own_write(window, cx));
            }
            return Ok(written);
        }
        self.load_deferred(id, window, cx)
            .map_err(|unopened| WriteFailure {
                reason: "unopened_tab",
                text: crate::i18n::render(&unopened.into_message()),
            })?;
        // ファイルを開いているのは文書のタブだけ（差分ビューアにはパスがない）なので、読み込めば画面がある
        // （なければ、開いていないときと同じくディスクに書く）
        let Some(view) = self.content(id).and_then(TabContent::document).cloned() else {
            return self.write_settings_to_file(choices, window, cx);
        };
        // 当てた文を先に作る（行の置き換えでは書けない書き方なら、タブも書き換えない）
        let text = view.read(cx).text(cx);
        let Some(edited) = setup::written_into(&text, choices).text() else {
            return Err(WriteFailure {
                reason: WriteProblem::Unwritable.reason(),
                text: WriteProblem::Unwritable.text(),
            });
        };
        match view.update(cx, |view, cx| view.rewrite_text(|_| edited, window, cx)) {
            Verdict::Allow => {
                log::debug!("config.written to=tab count={}", choices.len());
                Ok(Written::Tab)
            }
            Verdict::Block => Err(read_only_tab()),
        }
    }

    /// 値をディスクの設定ファイルへ書き（[`Self::write_settings_to_disk`]）、設定の見張りを始め直す。
    ///
    /// 自分が書いた分では設定を読み直さないよう、書いたあと（書けなくても）見張りを今の更新日時から始め直す（前の
    /// 見張りは、捨てると止まる）。読み直すと、書いた側の知らせ（テーマを替えた・初期設定を終えた）を
    /// `Settings reloaded` が上書きする。値はもう当ててあるので、読み直しても変わるものはない
    fn write_settings_to_file(
        &mut self,
        choices: &[SetupChoice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Written, WriteFailure> {
        let written = self.write_settings_to_disk(choices);
        #[expect(
            clippy::used_underscore_binding,
            reason = "持っているだけの欄（捨てると止まる処理）を、始め直すために入れ替える"
        )]
        {
            self._watching_config = config_watch::watch_config(self.host.clone(), window, cx);
        }
        written?;
        log::debug!("config.written to=file count={}", choices.len());
        Ok(Written::File)
    }

    /// 値をディスクの設定ファイルへ書く（いくつでも、読み直してから当てて 1 回で書く）
    pub(super) fn write_settings_to_disk(
        &self,
        choices: &[SetupChoice],
    ) -> Result<(), WriteFailure> {
        self.host
            .write_config_choices(choices)
            .map_err(|problem| WriteFailure {
                reason: problem.reason(),
                text: problem.text(),
            })
    }
}

/// 設定の値を書いた先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Written {
    /// ディスクの設定ファイル（次の起動から効く）
    File,
    /// 保存していない変更のある、設定ファイルのタブの文（タブを保存するまで、ディスクの設定は変わらない）
    Tab,
}

/// 設定ファイルを読み取り専用のタブで開いているので書けない
fn read_only_tab() -> WriteFailure {
    WriteFailure {
        reason: "read_only_tab",
        text: t("The settings file is open in a read-only tab").to_string(),
    }
}

/// 設定ファイルに書けなかったわけ
pub(super) struct WriteFailure {
    /// ログに書く名前
    pub(super) reason: &'static str,
    /// 利用者に知らせる文（今の言語。OS のエラーの文を含みうるので、ログには書かない）
    pub(super) text: String,
}

/// テーマの一覧（テーマの選択と、初期設定の 3 つ目）。
///
/// 設定フォルダに置いたばかりのテーマも選べるように、開くたびに読み直す。読めなかったものは読むときに
/// ファイルの名前だけでログに書く（`theme.load_failed`）。ここでは数だけを debug に、フォルダの名前を含む文面は
/// trace に書く
pub(super) fn theme_choices(cx: &mut App) -> PaletteContent {
    let problems = crate::theme::load(cx);
    if !problems.is_empty() {
        log::debug!(
            "palette.source_failed source=themes problems={}",
            problems.len()
        );
    }
    for problem in problems {
        log::trace!(
            "palette.source_failed source=themes problem={}",
            crate::logger::value(crate::i18n::render(&problem))
        );
    }
    PaletteContent::Themes {
        names: crate::theme::names(cx),
        current: crate::theme::current(cx),
    }
}
