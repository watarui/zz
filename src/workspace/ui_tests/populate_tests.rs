//! 読み込み中のタブ（仮の画面）で開いたもの・打ちかけたものが、読み終えても続く。
//!
//! 読み終えても画面を作り直さず、仮の画面に読んだものを入れる（`Workspace::populate`）。ファイルを開く途中と、戻した
//! タブを読む途中の 2 つの入口ごとに、読み込み中に開いたものごとの `#[test]` にする（下の `carried_over!` の呼び出しが
//! その一覧）。読み込み中を作るのは [`MemoryHost::hold_lane`]（読むファイルのレーンを止める）、読み終えさせるのは
//! [`Loading::finish`]。
//!
//! 確認ダイアログを出している間に読み終えるテストは、ダイアログの窓を入れる `prompt_tests` にある（窓を入れるのは
//! そのファイルだけ）。
//!
//! 仮の画面は文書の画面だけのものなので、どのテストも文書の画面で開く（[`document_view_config`]）。テキストのタブで
//! 開くときの読み込み中の表示は、キーを受けない（`text_pane_loading_tests`）。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Changes, DocumentEvent};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::ModeKind;

use super::{act, file, input, open_arguments, open_path, open_with, press, session};
use crate::actions::{OpenFilter, OpenFind, OpenReplace, OpenSort};
use crate::document_view::{DocumentView, FocusPlace};
use crate::host::memory::MemoryHost;
use crate::table_pane::TableOwner as _;
use crate::test_support::{document_view_config, keys};
use crate::workspace::Workspace;

/// テキストのファイルの中身（`pha` は 1 行目の 6 バイト目と、2 行目の 16 バイト目）
const TEXT: &str = "one alpha\ntwo alpha\n";

/// 表で開く CSV の中身
const PEOPLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n";

/// 文書の画面で開き、Vim を使う設定
fn with_vim() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Vim,
        ..document_view_config()
    }
}

/// 文書の画面で開き、Vim を使わない設定
fn without_vim() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Plain,
        ..document_view_config()
    }
}

/// 読み込み中のタブを作る入口
#[derive(Debug, Clone, Copy)]
enum Entry {
    /// ファイルを開く途中（`Workspace::open_in_background`）
    OpeningAFile,
    /// 起動のときに選んでいた、戻したタブを読む途中（`Workspace::load_deferred`）
    ReadingARestoredTab,
}

/// 読み込み中のタブを選んでいるウインドウ
struct Loading<'a> {
    host: Arc<MemoryHost>,
    workspace: Entity<Workspace>,
    /// 読み込み中と出している仮の画面
    view: Entity<DocumentView>,
    /// 止めているレーン（読むファイル・本文のファイルのフォルダ）
    lane: &'static str,
    cx: &'a mut VisualTestContext,
}

/// `path` に `text` を置き、`entry` の入口で読み込み中のタブを作る（読むのは止めたまま）
fn loading<'a>(
    entry: Entry,
    path: &'static str,
    text: &str,
    config: AppConfig,
    cx: &'a mut TestAppContext,
) -> Loading<'a> {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (workspace, cx) = match entry {
        Entry::OpeningAFile => {
            let (workspace, cx) = open_with(cx, &host, None, config);
            host.hold_lane(path);
            open_path(&workspace, cx, path);
            (workspace, cx)
        }
        Entry::ReadingARestoredTab => {
            host.hold_lane(path);
            // 前の起動で開いていたときの言語を残したタブ
            let mut tab = file(1, path);
            tab.snapshot.language = crate::languages::detect(Path::new(path), text);
            open_with(cx, &host, Some(session(vec![tab], 1)), config)
        }
    };
    let view = selected_document(&workspace, cx);
    assert_eq!(text_of(&view, cx), "", "読み込み中は空の中身");
    assert!(
        view.read_with(cx, |view, _| view.file_work().is_some()),
        "読み込み中"
    );
    Loading {
        host,
        workspace,
        view,
        lane: path,
        cx,
    }
}

impl Loading<'_> {
    /// 止めていた読み込みを渡して読み終えさせる。タブの画面は、読む前と同じ Entity のまま（作り直さない）
    fn finish(&mut self) {
        self.host.release_lane(self.lane);
        self.cx.run_until_parked();
        let view = selected_document(&self.workspace, self.cx);
        assert_eq!(
            view.entity_id(),
            self.view.entity_id(),
            "画面を作り直さない"
        );
        assert!(
            view.read_with(self.cx, |view, _| view.file_work().is_none()),
            "読み終えた"
        );
    }

    fn text(&mut self) -> String {
        text_of(&self.view, self.cx)
    }

    fn place(&mut self) -> FocusPlace {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| view.read(cx).focus_place(window, cx))
    }

    fn mode(&mut self) -> ModeKind {
        self.view.read_with(self.cx, |view, _| view.vim_mode())
    }

    /// タブの画面の要約（`summary`）のうち、`name=` で始まる語（`cursor=6` `table=1:1`）
    fn summary_word(&mut self, name: &str) -> String {
        let summary = self.view.read_with(self.cx, DocumentView::summary);
        let prefix = format!("{name}=");
        summary
            .split_whitespace()
            .find(|word| word.starts_with(&prefix))
            .unwrap_or_default()
            .to_string()
    }

    fn summary(&mut self) -> String {
        self.view.read_with(self.cx, DocumentView::summary)
    }

    /// 検索バーのフォーカスのある欄と、2 つの欄の中身
    fn find_fields(&mut self) -> (Option<&'static str>, String, String) {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| view.read(cx).find_fields(window, cx))
    }
}

fn selected_document(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<DocumentView> {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .selected_document()
            .cloned()
            .expect("a document tab is selected")
    })
}

fn text_of(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.text(cx).to_string())
}

/// 入口ごと・読み込み中に開いたものごとに `#[test]` を作る（呼び出しが一覧）
macro_rules! carried_over {
    ($($name:ident,)*) => {
        mod opening_a_file {
            use gpui_kit::TestAppContext;
            $(
                #[gpui_kit::test]
                fn $name(cx: &mut TestAppContext) {
                    super::$name(super::Entry::OpeningAFile, cx);
                }
            )*
        }

        mod reading_a_restored_tab {
            use gpui_kit::TestAppContext;
            $(
                #[gpui_kit::test]
                fn $name(cx: &mut TestAppContext) {
                    super::$name(super::Entry::ReadingARestoredTab, cx);
                }
            )*
        }
    };
}

carried_over! {
    find_bar,
    replace_field,
    filter_bar,
    sort_bar,
    ex_palette,
    ex_palette_on_a_table,
    vim_search_forward,
    vim_search_backward,
    vim_visual,
    vim_pending_operator,
    without_vim_keys,
    entering_insert_mode,
}

/// 検索バー: 読み込み中に開いて `al` と打ち、読み終えて `pha` と打つと、検索欄が `alpha` で、フォーカスは検索欄の
/// まま。一致は読んだ中身のもので、最初の一致を選んでいる。本文は読んだまま
fn find_bar(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    act(tab.cx, OpenFind);
    keys(tab.cx, "al");
    tab.finish();
    keys(tab.cx, "pha");
    assert_eq!(
        tab.find_fields(),
        (Some("pattern"), "alpha".to_string(), String::new())
    );
    assert_eq!(tab.place(), FocusPlace::FindInput);
    assert_eq!(
        tab.view.read_with(tab.cx, |view, _| view.find_matches()),
        (2, Some(0)),
        "{}",
        tab.summary()
    );
    assert_eq!(tab.text(), TEXT);
}

/// 置換欄: 読み込み中に置換を開き、検索欄に `a`、置換欄に `x` と打ち、読み終えて `y` と打つと、置換欄が `xy`
fn replace_field(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    act(tab.cx, OpenReplace);
    keys(tab.cx, "a");
    press(tab.cx, "tab");
    keys(tab.cx, "x");
    tab.finish();
    keys(tab.cx, "y");
    assert_eq!(
        tab.find_fields(),
        (Some("replacement"), "a".to_string(), "xy".to_string())
    );
    assert_eq!(tab.text(), TEXT);
}

/// 絞り込みバー（CSV の表）: 読み込み中に開いて `B:to` と打ち、読み終えて `kyo` と打つと、入力欄が `B:tokyo` で、
/// 残るのは読んだ表の `tokyo` の行。フォーカスは入力欄のまま
fn filter_bar(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/p.csv", PEOPLE, with_vim(), cx);
    act(tab.cx, OpenFilter);
    keys(tab.cx, "B:to");
    tab.finish();
    keys(tab.cx, "kyo");
    tab.cx.run_until_parked();
    let view = tab.view.clone();
    assert_eq!(
        view.read_with(tab.cx, |view, cx| view
            .table()
            .map(|pane| pane.read(cx).filter_query()))
            .as_deref(),
        Some("B:tokyo")
    );
    assert_eq!(
        view.read_with(tab.cx, |view, cx| {
            view.table()
                .map_or_else(Vec::new, |pane| pane.read(cx).body_rows(cx))
        }),
        [1, 3, 5]
    );
    assert_eq!(tab.place(), FocusPlace::FilterInput);
}

/// 並べ替えバー（CSV の表）: 読み込み中に開いて `B` と打ち、読み終えて Enter を押すと、読んだ表が B 列の順に並ぶ
fn sort_bar(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/p.csv", PEOPLE, with_vim(), cx);
    act(tab.cx, OpenSort);
    keys(tab.cx, "B");
    tab.finish();
    keys(tab.cx, "<enter>");
    tab.cx.run_until_parked();
    assert_eq!(
        tab.text(),
        "name,city\ndan,kyoto\nbob,osaka\nann,tokyo\ncid,tokyo\neve,tokyo\n",
        "{}",
        tab.summary()
    );
}

/// `:` のパレット: 読み込み中に開いて `s/a/` と打ち、読み終えて `b/` と打って決めると、読んだ中身のカーソルの行で
/// `a` が `b` に替わる
fn ex_palette(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    press(tab.cx, ":");
    input(tab.cx, "s/a/");
    tab.finish();
    input(tab.cx, "b/");
    press(tab.cx, "enter");
    assert_eq!(tab.text(), "one blpha\ntwo alpha\n", "{}", tab.summary());
    assert_eq!(tab.mode(), ModeKind::Normal);
}

/// `:` のパレット（CSV の表）: 読み込み中に開いて `B` と打ち、読み終えて `2` と打って決めると、表のカーソルが B2
fn ex_palette_on_a_table(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/p.csv", PEOPLE, with_vim(), cx);
    press(tab.cx, ":");
    input(tab.cx, "B");
    tab.finish();
    input(tab.cx, "2");
    press(tab.cx, "enter");
    assert_eq!(tab.summary_word("table"), "table=1:1", "{}", tab.summary());
}

/// Vim の `/`: 読み込み中に開いて `ph` と打ち、読み終えて `a` と打って決めると、カーソルが最初の `pha` に動き、
/// Normal モードに戻る。本文は変わらない
fn vim_search_forward(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    keys(tab.cx, "/ph");
    assert_eq!(tab.mode(), ModeKind::CommandLine);
    tab.finish();
    keys(tab.cx, "a<enter>");
    assert_eq!(tab.summary_word("cursor"), "cursor=6", "{}", tab.summary());
    assert_eq!(tab.mode(), ModeKind::Normal);
    assert_eq!(tab.text(), TEXT);
}

/// Vim の `?`: 読み込み中に開いて `ph` と打ち、読み終えて `a` と打って決めると、カーソルが最後の `pha` に動く
fn vim_search_backward(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    keys(tab.cx, "?ph");
    tab.finish();
    keys(tab.cx, "a<enter>");
    assert_eq!(tab.summary_word("cursor"), "cursor=16", "{}", tab.summary());
    assert_eq!(tab.mode(), ModeKind::Normal);
}

/// Vim の Visual モード: 読み込み中に `v`、読み終えて `l` と `y` を打つと、読んだ中身の頭の 2 文字をヤンクした
/// （`P` で貼ると頭に入る）
fn vim_visual(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    keys(tab.cx, "v");
    assert_eq!(tab.mode(), ModeKind::Visual);
    tab.finish();
    assert_eq!(tab.mode(), ModeKind::Visual);
    keys(tab.cx, "ly");
    assert_eq!(tab.mode(), ModeKind::Normal);
    keys(tab.cx, "P");
    assert_eq!(tab.text(), "onone alpha\ntwo alpha\n", "{}", tab.summary());
}

/// Vim の打ちかけのキー: 読み込み中に `d`、読み終えて `w` を打つと、読んだ中身の頭の語が消える
fn vim_pending_operator(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    keys(tab.cx, "d");
    tab.finish();
    assert_eq!(
        tab.view
            .read_with(tab.cx, |view, _| view.vim_pending_keys()),
        "d"
    );
    keys(tab.cx, "w");
    assert_eq!(tab.text(), "alpha\ntwo alpha\n", "{}", tab.summary());
}

/// Vim を使わないとき: 読み込み中に本文に打った `x` は入らず、読み終えて打った `y` は本文の頭に入る。フォーカスは
/// 本文のまま
fn without_vim_keys(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, without_vim(), cx);
    input(tab.cx, "x");
    assert_eq!(tab.text(), "");
    tab.finish();
    assert_eq!(tab.place(), FocusPlace::Editor);
    input(tab.cx, "y");
    assert_eq!(tab.text(), "yone alpha\ntwo alpha\n", "{}", tab.summary());
}

/// Insert モードに入ろうとする: 読み込み中の `i` は止まって知らせ、読み終えたときは Normal モード。そのあとは
/// Insert モードに入って打てる
fn entering_insert_mode(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    keys(tab.cx, "i");
    assert_eq!(tab.mode(), ModeKind::Normal);
    assert!(
        tab.view
            .read_with(tab.cx, |view, _| view.notice_text().is_some()),
        "止めたことを知らせる"
    );
    tab.finish();
    assert_eq!(tab.mode(), ModeKind::Normal);
    keys(tab.cx, "iy<esc>");
    assert_eq!(tab.text(), "yone alpha\ntwo alpha\n", "{}", tab.summary());
    assert_eq!(tab.mode(), ModeKind::Normal);
}

// ---- 表のほか ----

/// 読み終えた直後の `u` は何もしない（読み込み中の空の中身に戻らない）。ファイルは保存済みのまま
fn undo_right_after_reading(entry: Entry, cx: &mut TestAppContext) {
    let mut tab = loading(entry, "/w/a.txt", TEXT, with_vim(), cx);
    tab.finish();
    keys(tab.cx, "u");
    assert_eq!(tab.text(), TEXT);
    assert!(
        !tab.view
            .read_with(tab.cx, |view, _| view.has_unsaved_changes())
    );
}

#[gpui_kit::test]
fn undo_right_after_opening_a_file_does_nothing(cx: &mut TestAppContext) {
    undo_right_after_reading(Entry::OpeningAFile, cx);
}

#[gpui_kit::test]
fn undo_right_after_reading_a_restored_tab_does_nothing(cx: &mut TestAppContext) {
    undo_right_after_reading(Entry::ReadingARestoredTab, cx);
}

/// 保存していない変更を残した戻したタブは、読み終えても保存していない変更のまま。直後の `u` は何もしない
#[gpui_kit::test]
fn a_restored_tab_with_unsaved_changes_stays_unsaved(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_session_text("/s/1.txt", b"edited\n"),
    );
    // 本文はセッションの本文のファイルにある（読むのは、そのフォルダのレーン）
    host.hold_lane("/s");
    let mut edited = file(1, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    let reference = crate::host::TextRef::new("/s/1.txt".to_string(), 7);
    edited.text = Some(crate::host::SessionText::File(crate::host::TextFile::new(
        std::path::PathBuf::from("/s/1.txt"),
        reference,
        "edited\n",
    )));
    let (workspace, cx) = open_with(cx, &host, Some(session(vec![edited], 1)), with_vim());
    let view = selected_document(&workspace, cx);
    assert_eq!(text_of(&view, cx), "");
    let mut tab = Loading {
        host,
        workspace,
        view,
        lane: "/s",
        cx,
    };
    tab.finish();
    assert_eq!(tab.text(), "edited\n");
    assert!(
        tab.view
            .read_with(tab.cx, |view, _| view.has_unsaved_changes())
    );
    keys(tab.cx, "u");
    assert_eq!(tab.text(), "edited\n");
}

/// 起動の引数の `ファイル:行` で開き、読み込み中に検索バーで語を打っていたら、読み終えたときにその行を置いてから、
/// その行から後ろの最初の一致を選ぶ（1 行目の一致ではない）
#[gpui_kit::test]
fn a_file_line_argument_with_the_find_bar_open_selects_the_match_after_the_line(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\nbeta\nalpha\nbeta\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    // `+行` の位置は名前を調べずに決まるので、タブはすぐ出る（`ファイル:行` の形は、先に名前を調べる）
    open_arguments(&workspace, cx, &["+3", "/w/a.txt"]);
    let view = selected_document(&workspace, cx);
    let mut tab = Loading {
        host,
        workspace,
        view,
        lane: "/w/a.txt",
        cx,
    };
    act(tab.cx, OpenFind);
    keys(tab.cx, "alpha");
    tab.finish();
    assert_eq!(
        tab.view.read_with(tab.cx, |view, _| view.find_matches()),
        (2, Some(1)),
        "{}",
        tab.summary()
    );
    assert_eq!(
        tab.view
            .read_with(tab.cx, |view, cx| view.editor().read(cx).selected_range()),
        11..16
    );
}

/// 読み込み中に `:set nowrap` と打つと、読み終えても折り返さない
#[gpui_kit::test]
fn set_nowrap_while_reading_is_kept(cx: &mut TestAppContext) {
    let mut tab = loading(Entry::OpeningAFile, "/w/a.txt", TEXT, with_vim(), cx);
    assert!(tab.view.read_with(tab.cx, |view, _| view.soft_wraps()));
    press(tab.cx, ":");
    input(tab.cx, "set nowrap");
    press(tab.cx, "enter");
    assert!(!tab.view.read_with(tab.cx, |view, _| view.soft_wraps()));
    tab.finish();
    assert!(!tab.view.read_with(tab.cx, |view, _| view.soft_wraps()));
    assert_eq!(tab.text(), TEXT);
}

/// 読み込み中に言語を選ぶと、読み終えても選んだ言語のまま（読んだ中身で選び直さない）
#[gpui_kit::test]
fn a_language_chosen_while_reading_is_kept(cx: &mut TestAppContext) {
    let mut tab = loading(Entry::OpeningAFile, "/w/a.txt", TEXT, with_vim(), cx);
    let rust = zz_core::syntax::Languages::builtin()
        .by_name("Rust")
        .expect("Rust is built in");
    let view = tab.view.clone();
    tab.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(rust), window, cx);
        });
    });
    tab.cx.run_until_parked();
    tab.finish();
    let language = view.read_with(tab.cx, |view, cx| {
        view.editor().read(cx).language_name().to_string()
    });
    assert_eq!(language, "rust");
    assert_eq!(tab.text(), TEXT);
}
