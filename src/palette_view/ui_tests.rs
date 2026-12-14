//! パレットだけを見えないウインドウに出し、キーを送って返るイベントを確かめるテスト。
//!
//! ウインドウ（Workspace）を作らないので、パレットが返すデータ（[`PaletteEvent`]）だけを見る。
//! イベントを受けてからの動き（タブを移る・閉じる・テーマを書く）は `workspace::ui_tests` で確かめる。
//! 一覧の行が切れないこと（[`super::list_height`]）は、描いた行の位置で確かめる（終わりの節）。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::input::Undo;
use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    Action as _, App, Bounds, Entity, Pixels, Role, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use zz_core::app::ex_palette::RecentExCommands;
use zz_core::app::go_to_file::{Candidate, Preview, Source};
use zz_core::app::palette_choices::{Choice, PaletteChoices};
use zz_core::app::tabs::TabId;

use super::list_height::{self, VISIBLE_ROWS};
use super::{PaletteContent, PaletteEvent, PaletteView, PreviewSource, Previewed};
use crate::actions::{CloseTab, NewTab, TogglePin};
use crate::palette_entries::{Entry, Run};
use crate::test_support::{capture_log, input, press, primary};

/// 受け取ったイベント（読みやすい文にしたもの）
type Events = Rc<RefCell<Vec<String>>>;

fn describe(event: &PaletteEvent) -> String {
    match event {
        PaletteEvent::Run { run, id } => {
            let run = match run {
                Run::Action(action) => format!("run {}", action.name()),
                _ => "run".to_string(),
            };
            match id {
                Some(id) => format!("{run} as {}", id.as_str()),
                None => run,
            }
        }
        PaletteEvent::SelectTab(id) => format!("tab {}", id.get()),
        PaletteEvent::OpenPath(path) => format!("open {}", path.display()),
        PaletteEvent::PreviewTheme(name) => format!("preview {name}"),
        PaletteEvent::ChooseTheme(name) => format!("choose {name}"),
        PaletteEvent::SubmitEx(text) => format!("ex {text}"),
        PaletteEvent::RememberChoice { typed, choice } => match choice {
            Choice::Command(id) => format!("remember {typed:?} as {}", id.as_str()),
            Choice::Item(name) => format!("remember {typed:?} as {name}"),
            Choice::File(path) => format!("remember {typed:?} as {}", path.display()),
        },
        PaletteEvent::Dismissed => "dismissed".to_string(),
    }
}

/// パレットを見えないウインドウに出し、返るイベントを集める
fn open(
    cx: &mut TestAppContext,
    content: PaletteContent,
) -> (Entity<PaletteView>, Events, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| PaletteView::new(content, window, cx));
    cx.update(|window, _| window.activate_window());
    let events = Events::default();
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event, _| {
            sink.borrow_mut().push(describe(event));
        })
        .detach();
    });
    cx.run_until_parked();
    (view, events, cx)
}

fn taken(events: &Events) -> Vec<String> {
    events.borrow_mut().drain(..).collect()
}

fn entry(english: &str, run: Run) -> Entry {
    Entry {
        label: String::new(),
        name: english.to_string(),
        keywords: Vec::new(),
        id: None,
        run,
    }
}

fn commands() -> Vec<Entry> {
    vec![
        entry("tab: close", Run::Action(Box::new(CloseTab))),
        entry("workspace: new tab", Run::Action(Box::new(NewTab))),
    ]
}

/// ファイルの候補も最近使ったものもない、すべてを検索（コマンドだけを並べるときは `>` を打つ）
fn listed(entries: Vec<Entry>) -> PaletteContent {
    PaletteContent::Everywhere {
        entries,
        recent: Vec::new(),
        candidates: Vec::new(),
        choices: PaletteChoices::default(),
    }
}

#[gpui_kit::test]
fn enter_runs_the_narrowed_command(cx: &mut TestAppContext) {
    let (_, events, cx) = open(cx, listed(commands()));
    input(cx, "new tab");
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        [
            "remember \"new tab\" as workspace: new tab".to_string(),
            format!("run {}", NewTab.name())
        ]
    );
}

/// 入力欄の元に戻す・やり直すは、アプリのショートカット（macOS は Cmd-Z / Cmd-Shift-Z、Linux は Ctrl-Z /
/// Ctrl-Shift-Z）でも効く（Linux の Ctrl-Shift-Z は zz が入力欄に割り当てる）
#[gpui_kit::test]
fn undo_and_redo_in_the_query(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, listed(commands()));
    input(cx, "new");
    assert_eq!(query(&view, cx), "new");
    press(cx, &primary("z"));
    assert_eq!(query(&view, cx), "");
    press(cx, &primary("shift-z"));
    assert_eq!(query(&view, cx), "new");
}

/// 並べている名前（並べる順）
fn names(view: &Entity<PaletteView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| view.command_names())
}

/// 語ごとのあいまい検索: `tab pi` で `tab: toggle pin` が出て、先頭に来る
#[gpui_kit::test]
fn words_find_commands_by_fuzzy_match(cx: &mut TestAppContext) {
    let entries =
        crate::palette_entries::entries(crate::palette_entries::PaletteGroupScope::Document {
            others: &[],
        });
    let (view, events, cx) = open(cx, listed(entries));
    input(cx, "tab pi");
    assert_eq!(
        names(&view, cx).first().map(String::as_str),
        Some("tab: toggle pin")
    );
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        [
            "remember \"tab pi\" as tab.toggle_pin".to_string(),
            format!("run {} as tab.toggle_pin", TogglePin.name())
        ]
    );
}

/// `>` のあとが空なら最近使ったもの（新しい順）を上に出し、残りは元の順。
/// 打ち始めたら一致の良い順で、最近使ったかどうかは点数が同じときだけ効く
#[gpui_kit::test]
fn recent_commands_come_first_and_break_ties(cx: &mut TestAppContext) {
    let entries = vec![
        entry("tab: close", Run::Action(Box::new(CloseTab))),
        entry("workspace: new tab", Run::Action(Box::new(NewTab))),
        entry("tab bar: cycle style", Run::Action(Box::new(TogglePin))),
    ];
    let content = PaletteContent::Everywhere {
        entries,
        recent: vec![2, 1],
        candidates: Vec::new(),
        choices: PaletteChoices::default(),
    };
    let (view, events, cx) = open(cx, content);
    input(cx, ">");
    assert_eq!(
        names(&view, cx),
        ["tab bar: cycle style", "workspace: new tab", "tab: close"]
    );
    // `tab c` は `tab: close` と `tab bar: cycle style` が同点（最近使ったほうが上）。
    // `workspace: new tab` は `c` が語の頭でないので点が低く、最近使っていても下
    input(cx, "tab c");
    assert_eq!(
        names(&view, cx),
        ["tab bar: cycle style", "tab: close", "workspace: new tab"]
    );
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        [
            "remember \">tab c\" as tab bar: cycle style".to_string(),
            format!("run {}", TogglePin.name())
        ]
    );
}

/// 一致の良い順に並べ直す（語の頭から続けて一致するものが、離れて一致するものより上）
#[gpui_kit::test]
fn commands_are_ordered_by_how_well_they_match(cx: &mut TestAppContext) {
    let (view, events, cx) = open(cx, listed(commands()));
    input(cx, ">");
    assert_eq!(names(&view, cx), ["tab: close", "workspace: new tab"]);
    // `nt` は `workspace: new tab` の語の頭 2 つ。`tab: close` には `n` がない
    input(cx, "nt");
    assert_eq!(names(&view, cx), ["workspace: new tab"]);
    press(cx, "backspace");
    press(cx, "backspace");
    // `ta` はどちらも語の頭から続けて一致する（同点）ので、名前の短い順
    input(cx, "ta");
    assert_eq!(names(&view, cx), ["tab: close", "workspace: new tab"]);
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        [
            "remember \">ta\" as workspace: new tab".to_string(),
            format!("run {}", NewTab.name())
        ]
    );
}

/// 並べている行の文字（強調する文字を `[…]` で囲み、添え書きは ` | ` のあと）
fn marked(view: &Entity<PaletteView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| view.marked_rows())
}

/// 名前と添え書きを持つ項目
fn labeled(english: &str, label: &str) -> Entry {
    Entry {
        label: label.to_string(),
        ..entry(english, Run::Action(Box::new(TogglePin)))
    }
}

/// コマンドの一覧は、あいまい検索が一致させた文字を強調する。続いた文字は 1 つにまとめ、
/// 何も打っていなければ強調しない
#[gpui_kit::test]
fn commands_mark_the_matched_characters(cx: &mut TestAppContext) {
    let entries = vec![
        labeled("tab bar: cycle style", "Cycle Tab Bar Style"),
        labeled("editor: toggle soft wrap", "折り返しを切り替え"),
    ];
    let (view, _, cx) = open(cx, listed(entries));
    input(cx, ">");
    assert_eq!(
        marked(&view, cx),
        [
            "tab bar: cycle style | Cycle Tab Bar Style",
            "editor: toggle soft wrap | 折り返しを切り替え",
        ]
    );
    // 名前と添え書きで同点なら名前のほうを強調する
    input(cx, "tab cy");
    assert_eq!(
        marked(&view, cx),
        ["[tab] bar: [cy]cle style | Cycle Tab Bar Style"]
    );
    for _ in 0.."tab cy".len() {
        press(cx, "backspace");
    }
    // 添え書きで一致したら、添え書きの中を文字の境界で強調する
    input(cx, "折返");
    assert_eq!(
        marked(&view, cx),
        ["editor: toggle soft wrap | [折]り[返]しを切り替え"]
    );
}

#[gpui_kit::test]
fn escape_dismisses(cx: &mut TestAppContext) {
    let (_, events, cx) = open(cx, listed(commands()));
    input(cx, "tab");
    press(cx, "escape");
    assert_eq!(taken(&events), ["dismissed"]);
}

#[gpui_kit::test]
fn themes_preview_while_moving_and_choose_on_enter(cx: &mut TestAppContext) {
    let content = PaletteContent::Themes {
        names: vec!["Dark".into(), "Light".into()],
        current: "Dark".into(),
    };
    let (_, events, cx) = open(cx, content);
    taken(&events);
    press(cx, "down");
    assert_eq!(taken(&events), ["preview Light"]);
    press(cx, "enter");
    assert_eq!(taken(&events), ["choose Light"]);
}

fn three_themes_at_light() -> PaletteContent {
    PaletteContent::Themes {
        names: vec!["Dark".into(), "Light".into(), "Solarized".into()],
        current: "Light".into(),
    }
}

/// 今のテーマの行を選んだ状態で開くので、開いてすぐ決めてもテーマは変わらない
#[gpui_kit::test]
fn themes_open_at_the_current_theme(cx: &mut TestAppContext) {
    let (_, events, cx) = open(cx, three_themes_at_light());
    press(cx, "enter");
    assert_eq!(taken(&events), ["choose Light"]);
}

#[gpui_kit::test]
fn themes_move_from_the_current_theme(cx: &mut TestAppContext) {
    let (_, events, cx) = open(cx, three_themes_at_light());
    taken(&events);
    press(cx, "down");
    assert_eq!(taken(&events), ["preview Solarized"]);
    press(cx, "up");
    press(cx, "up");
    assert_eq!(taken(&events), ["preview Light", "preview Dark"]);
}

/// テーマもあいまい検索で絞り込み、先頭に来たテーマを試しに当てる
#[gpui_kit::test]
fn themes_narrow_by_fuzzy_match_and_preview_the_first(cx: &mut TestAppContext) {
    let (_, events, cx) = open(cx, three_themes_at_light());
    taken(&events);
    input(cx, "slz");
    assert_eq!(taken(&events), ["preview Solarized"]);
    press(cx, "enter");
    assert_eq!(taken(&events), ["choose Solarized"]);
}

/// テーマの名前も、一致した文字を強調する
#[gpui_kit::test]
fn themes_mark_the_matched_characters(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, three_themes_at_light());
    assert_eq!(marked(&view, cx), ["Dark", "Light", "Solarized"]);
    input(cx, "slz");
    assert_eq!(marked(&view, cx), ["[S]o[l]ari[z]ed"]);
}

/// 候補の名前をそのまま中身にする
struct NamePreviews;

impl PreviewSource for NamePreviews {
    fn preview(&self, candidate: &Candidate, _: &App) -> Previewed {
        Previewed::Now(Some(Preview::Text(vec![format!(
            "contents of {}",
            candidate.name
        )])))
    }
}

fn preview_text(view: &Entity<PaletteView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.preview_text(cx).unwrap_or_default())
}

#[gpui_kit::test]
fn files_preview_the_selected_candidate_and_open_it(cx: &mut TestAppContext) {
    let candidates = vec![
        Candidate {
            name: "memo".to_string(),
            path: None,
            source: Source::Tab(TabId::new(3)),
        },
        Candidate {
            name: "b.txt".to_string(),
            path: Some(PathBuf::from("/w/b.txt")),
            source: Source::Directory,
        },
    ];
    let content = PaletteContent::Files {
        candidates,
        previews: Box::new(NamePreviews),
        directory: None,
    };
    let (view, events, cx) = open(cx, content);
    assert_eq!(preview_text(&view, cx), "contents of memo");
    press(cx, "down");
    assert_eq!(preview_text(&view, cx), "contents of b.txt");
    press(cx, "enter");
    assert_eq!(taken(&events), ["open /w/b.txt"]);
}

/// 3 行の中身を返す読む入口
struct LinesPreviews;

impl PreviewSource for LinesPreviews {
    fn preview(&self, candidate: &Candidate, _: &App) -> Previewed {
        Previewed::Now(Some(Preview::Text(vec![
            format!("first of {}", candidate.name),
            String::new(),
            "third".to_string(),
        ])))
    }
}

/// プレビューは、本文の画面に、行番号を付けて中身の行を描く
#[gpui_kit::test]
fn files_preview_draws_the_lines_with_numbers(cx: &mut TestAppContext) {
    let content = PaletteContent::Files {
        candidates: vec![Candidate {
            name: "a.rs".to_string(),
            path: Some(PathBuf::from("/w/a.rs")),
            source: Source::Directory,
        }],
        previews: Box::new(LinesPreviews),
        directory: None,
    };
    let (view, _, cx) = open(cx, content);
    crate::test_support::render(cx);
    let rows = view.read_with(cx, |view, cx| match &view.content {
        super::OpenContent::Files(files) => files.preview_pane().read(cx).shown_rows(),
        _ => Vec::new(),
    });
    let shown: Vec<(Option<usize>, &str)> = rows
        .iter()
        .map(|row| (row.number, row.text.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (Some(1), "first of a.rs"),
            (Some(2), ""),
            (Some(3), "third")
        ]
    );
}

/// 100 行の中身を返す読む入口
struct LongPreviews;

impl PreviewSource for LongPreviews {
    fn preview(&self, _: &Candidate, _: &App) -> Previewed {
        let lines = (1..=100).map(|line| format!("line {line}")).collect();
        Previewed::Now(Some(Preview::Text(lines)))
    }
}

/// プレビューの上でホイールを回すと、プレビューの見えている行が変わる
#[gpui_kit::test]
fn files_preview_scrolls_with_the_wheel(cx: &mut TestAppContext) {
    let content = PaletteContent::Files {
        candidates: vec![recent_file("a.txt")],
        previews: Box::new(LongPreviews),
        directory: None,
    };
    let (view, _, cx) = open(cx, content);
    crate::test_support::render(cx);
    let pane = view.read_with(cx, |view, _| match &view.content {
        super::OpenContent::Files(files) => Some(files.preview_pane().clone()),
        _ => None,
    });
    let Some(pane) = pane else {
        unreachable!("ファイルの検索を開いている");
    };
    let first = |cx: &mut VisualTestContext| {
        pane.read_with(cx, |pane, _| pane.shown_text().first().cloned())
    };
    assert_eq!(first(cx).as_deref(), Some("line 1"));
    let middle = pane.read_with(cx, |pane, _| pane.middle());
    let Some(middle) = middle else {
        unreachable!("プレビューを描いた");
    };
    cx.simulate_event(ScrollEvent {
        position: middle,
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        ..ScrollEvent::default()
    });
    crate::test_support::render(cx);
    assert_eq!(first(cx).as_deref(), Some("line 4"));
}

/// `memo`（開いているタブ）と `b.txt`（同じフォルダ）の 2 つを候補にしたファイルの検索
fn two_files() -> PaletteContent {
    let candidates = vec![
        Candidate {
            name: "memo".to_string(),
            path: None,
            source: Source::Tab(TabId::new(3)),
        },
        Candidate {
            name: "b.txt".to_string(),
            path: Some(PathBuf::from("/w/b.txt")),
            source: Source::Directory,
        },
    ];
    PaletteContent::Files {
        candidates,
        previews: Box::new(NamePreviews),
        directory: None,
    }
}

/// 打って候補を絞ると、残った先頭の候補をプレビューに出す。
///
/// ここだけ `cx.simulate_input` で打つ。`window.input`（[`input`]）は 1 文字ごとに描き直すが、その間に
/// 知らせ（effects）を流さないので、描くときに一覧が先に選び直してしまい、選び直したことの知らせ
/// （`on_select`）が届かない。本物は知らせを流してから描くので、`simulate_input` の順と同じになる
#[gpui_kit::test]
fn files_preview_the_first_candidate_left_after_narrowing(cx: &mut TestAppContext) {
    let (view, events, cx) = open(cx, two_files());
    cx.simulate_input("b.t");
    assert_eq!(preview_text(&view, cx), "contents of b.txt");
    press(cx, "enter");
    assert_eq!(taken(&events), ["open /w/b.txt"]);
}

/// ファイルもあいまい検索で絞り込む。先頭の行のまま候補が入れ替わっても、プレビューは先頭の候補に合わせる
/// （こちらは 1 文字ずつ描き直す `input` で打つ）
#[gpui_kit::test]
fn files_narrow_by_fuzzy_match_and_preview_the_first(cx: &mut TestAppContext) {
    let (view, events, cx) = open(cx, two_files());
    assert_eq!(preview_text(&view, cx), "contents of memo");
    input(cx, "btx");
    assert_eq!(preview_text(&view, cx), "contents of b.txt");
    press(cx, "enter");
    assert_eq!(taken(&events), ["open /w/b.txt"]);
}

/// ファイルの検索は、ファイル名とフォルダの一致した文字を強調する。濁点を別の文字（U+3099）で書いた名前
/// でも、見た目の 1 文字を丸ごと強調する（文字の途中で切らない）
#[gpui_kit::test]
fn files_mark_the_matched_characters(cx: &mut TestAppContext) {
    let candidates = vec![
        Candidate {
            name: "b.txt".to_string(),
            path: Some(PathBuf::from("/w/b.txt")),
            source: Source::Directory,
        },
        Candidate {
            name: "か\u{3099}ぎ.md".to_string(),
            path: Some(PathBuf::from("/w/か\u{3099}ぎ.md")),
            source: Source::Directory,
        },
    ];
    let content = PaletteContent::Files {
        candidates,
        previews: Box::new(NamePreviews),
        directory: None,
    };
    let (view, _, cx) = open(cx, content);
    input(cx, "btx");
    assert_eq!(marked(&view, cx), ["[b].[tx]t | /w/"]);
    for _ in 0..3 {
        press(cx, "backspace");
    }
    input(cx, "か");
    assert_eq!(marked(&view, cx), ["[か\u{3099}]ぎ.md | /w/"]);
    press(cx, "backspace");
    // フォルダで一致したら、フォルダの中を強調する
    input(cx, "w/");
    assert_eq!(
        marked(&view, cx),
        ["b.txt | /[w/]", "か\u{3099}ぎ.md | /[w/]"]
    );
}

/// 候補が 1 つもなくなったら、前に出していた候補のプレビューを残さない
#[gpui_kit::test]
fn files_hide_the_preview_when_nothing_matches(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx, two_files());
    let previewing = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("go-to-file-preview").is_some()
        })
    };
    assert!(previewing(cx));
    input(cx, "nothing like this");
    assert!(!previewing(cx));
}

/// 文字でないファイルは、中身の代わりにプレビューがないことを出す
#[gpui_kit::test]
fn files_say_that_a_binary_file_has_no_preview(cx: &mut TestAppContext) {
    struct BinaryPreviews;
    impl PreviewSource for BinaryPreviews {
        fn preview(&self, _: &Candidate, _: &App) -> Previewed {
            Previewed::Now(Some(Preview::Binary))
        }
    }
    let content = PaletteContent::Files {
        candidates: vec![Candidate {
            name: "image.png".to_string(),
            path: Some(PathBuf::from("/w/image.png")),
            source: Source::Directory,
        }],
        previews: Box::new(BinaryPreviews),
        directory: None,
    };
    let (view, _, cx) = open(cx, content);
    assert_eq!(
        preview_text(&view, cx),
        "(Not text, so there is no preview)"
    );
}

#[gpui_kit::test]
fn files_choose_an_open_tab(cx: &mut TestAppContext) {
    let candidates = vec![Candidate {
        name: "memo".to_string(),
        path: None,
        source: Source::Tab(TabId::new(3)),
    }];
    let content = PaletteContent::Files {
        candidates,
        previews: Box::new(NamePreviews),
        directory: None,
    };
    let (_, events, cx) = open(cx, content);
    press(cx, "enter");
    assert_eq!(taken(&events), ["tab 3"]);
}

fn query(view: &Entity<PaletteView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.state.read(cx).query(cx).to_string())
}

#[gpui_kit::test]
fn ex_starts_with_the_text_from_vim_and_submits_typed_commands(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: "'<,'>".to_string(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (view, events, cx) = open(cx, content);
    assert_eq!(query(&view, cx), "'<,'>");
    input(cx, "sort");
    press(cx, "enter");
    assert_eq!(taken(&events), ["ex '<,'>sort"]);
}

/// `:` で決めたことは、Event → Effect の行（`palette.handled`）に Enter 1 回で 1 行、debug に書く（打つたびの
/// 候補の作り直しは書かない。入力欄の文字は書かず、Vim に渡す文字は伏せた形）
#[gpui_kit::test]
fn ex_writes_one_handled_line_per_enter(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: String::new(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (_, events, cx) = open(cx, content);
    let lines = capture_log(|| {
        input(cx, "sort");
        press(cx, "enter");
    });
    assert_eq!(taken(&events), ["ex sort"]);
    let handled: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("palette.handled "))
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        handled,
        [(
            log::Level::Debug,
            "palette.handled Choose(0) -> Submit(\"sort\")"
        )]
    );
}

#[gpui_kit::test]
fn ex_fills_commands_that_take_an_argument(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: String::new(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (view, events, cx) = open(cx, content);
    // 先頭は打ったものをそのまま実行する行、2 行目が引数を打つ `:e`（別名 `edit`）
    input(cx, "edit");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(taken(&events), Vec::<String>::new());
    assert_eq!(query(&view, cx), "e ");
}

/// `:` の `Ctrl-M` `Ctrl-J` は Enter と同じ（Vim のコマンドラインと同じ読み替え）。選んでいる行で決める
#[gpui_kit::test]
fn ex_ctrl_m_and_ctrl_j_choose_like_enter(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: String::new(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (view, events, cx) = open(cx, content);
    input(cx, "sort");
    press(cx, "ctrl-m");
    assert_eq!(taken(&events), ["ex sort"]);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.state
                .update(cx, |state, cx| state.set_query("", window, cx));
        });
    });
    input(cx, "edit");
    press(cx, "down");
    press(cx, "ctrl-j");
    assert_eq!(taken(&events), Vec::<String>::new());
    assert_eq!(query(&view, cx), "e ");
}

/// 範囲を打ってから一覧の行を選ぶと、範囲を受け付けるコマンド（`:d`）なら範囲を残し、受け付けないコマンド（`:e`）
/// なら落とす
#[gpui_kit::test]
fn ex_keeps_a_typed_range_only_for_a_command_that_takes_it(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: ".,.+2".to_string(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (view, events, cx) = open(cx, content);
    // 先頭は打ったものをそのまま実行する行、2 行目が `:d`（別名 `delete`）
    input(cx, "de");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(taken(&events), ["ex .,.+2d"]);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.state
                .update(cx, |state, cx| state.set_query(".,.+2", window, cx));
        });
    });
    input(cx, "edit");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(taken(&events), Vec::<String>::new());
    assert_eq!(query(&view, cx), "e ");
}

#[gpui_kit::test]
fn ex_runs_ordinary_commands(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: String::new(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (_, events, cx) = open(cx, content);
    // 先頭は打ったものをそのまま実行する行、そのあと `:enew`（別名 `new`）、そのあとふつうのコマンド
    input(cx, "new tab");
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(taken(&events), [format!("run {}", NewTab.name())]);
}

/// 一覧の名前・別名をそのまま打って Enter を押すと、打ったとおりのコマンドを Vim に渡す（`:set syntax` で
/// `:set wrap` を渡さない）。同じ意味の別名（`set nu`・`bN`）は一覧の行の名前で渡す。一覧のどの名前・どの別名でも
/// そうなることは `zz-core` の `app::ex_palette` のテストが総なめで確かめる
#[gpui_kit::test]
fn ex_enter_hands_over_the_command_as_typed(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: String::new(),
        entries: commands(),
        recent: RecentExCommands::default(),
    };
    let (view, events, cx) = open(cx, content);
    for (typed, handed) in [
        ("set syntax", "set syntax"),
        ("set nosyntax", "set nosyntax"),
        ("set nowrap", "set nowrap"),
        ("set list", "set list"),
        ("set number", "set number"),
        ("set nu", "set number"),
        ("bN", "bp"),
        ("&&", "&&"),
        ("10", "10"),
    ] {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.state
                    .update(cx, |state, cx| state.set_query("", window, cx));
            });
        });
        input(cx, typed);
        press(cx, "enter");
        assert_eq!(taken(&events), [format!("ex {handed}")], "{typed}");
    }
}

/// `>` のあとが空なら、最近使ったので上に来ている行の右に `recently used` と添える。打ち始めたら添えない
#[gpui_kit::test]
fn recent_commands_are_marked_while_the_query_is_empty(cx: &mut TestAppContext) {
    let entries = vec![
        entry("tab: close", Run::Action(Box::new(CloseTab))),
        entry("workspace: new tab", Run::Action(Box::new(NewTab))),
        entry("tab bar: cycle style", Run::Action(Box::new(TogglePin))),
    ];
    let content = PaletteContent::Everywhere {
        entries,
        recent: vec![2, 1],
        candidates: Vec::new(),
        choices: PaletteChoices::default(),
    };
    let (view, _, cx) = open(cx, content);
    input(cx, ">");
    assert_eq!(
        marked(&view, cx),
        [
            "tab bar: cycle style <recently used>",
            "workspace: new tab <recently used>",
            "tab: close",
        ]
    );
    // どれも満点。名前の頭から一致する 2 つの中では最近使ったものが上（印は付けない）。`workspace: new tab` は
    // 名前の頭から一致しないので、最近使っていても下
    input(cx, "tab");
    assert_eq!(
        marked(&view, cx),
        [
            "[tab] bar: cycle style",
            "[tab]: close",
            "workspace: new [tab]"
        ]
    );
}

// ---- すべてを検索 ----

/// 開いているタブ（ID と名前とファイルの場所）
fn open_tab(id: u128, name: &str, path: Option<&str>) -> Candidate {
    Candidate {
        name: name.to_string(),
        path: path.map(PathBuf::from),
        source: Source::Tab(TabId::new(id)),
    }
}

/// 最近開いたファイル（`/w/` の中）
fn recent_file(name: &str) -> Candidate {
    Candidate {
        name: name.to_string(),
        path: Some(PathBuf::from(format!("/w/{name}"))),
        source: Source::Recent,
    }
}

/// 4 つのコマンド（どれも最近使った）、開いているタブ 2 つ、最近開いたファイル 12 個のすべてを検索
fn everywhere() -> PaletteContent {
    let entries = vec![
        entry("tab: close", Run::Action(Box::new(CloseTab))),
        entry("workspace: new tab", Run::Action(Box::new(NewTab))),
        entry("tab bar: cycle style", Run::Action(Box::new(TogglePin))),
        entry("edit: undo", Run::Action(Box::new(Undo))),
    ];
    let mut candidates = vec![
        open_tab(3, "memo", None),
        open_tab(4, "a.txt", Some("/w/a.txt")),
    ];
    candidates.extend((1..=12).map(|n| recent_file(&format!("r{n}.txt"))));
    PaletteContent::Everywhere {
        entries,
        recent: vec![2, 0, 3, 1],
        candidates,
        choices: PaletteChoices::default(),
    }
}

/// 入力が空なら、直前に使ったコマンド 3 つ（`recently used`）・開いているタブ全部（`open`）・
/// 最近開いたファイル 10 個の 3 つの段。段の見出しは出さない
#[gpui_kit::test]
fn everywhere_lists_three_sections_when_the_query_is_empty(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx, everywhere());
    let rows = marked(&view, cx);
    assert_eq!(
        rows[..5],
        [
            "tab bar: cycle style <recently used>",
            "tab: close <recently used>",
            "edit: undo <recently used>",
            "memo <open>",
            "a.txt | /w/ <open>",
        ]
    );
    let recent: Vec<String> = (1..=10).map(|n| format!("r{n}.txt | /w/")).collect();
    assert_eq!(rows[5..], recent[..]);
}

/// `>` で始めるとコマンドだけ（ファイルの名前に一致しても出さない）。`>` だけなら最近使ったものに印
#[gpui_kit::test]
fn everywhere_lists_only_commands_after_a_greater_than(cx: &mut TestAppContext) {
    let (view, events, cx) = open(cx, everywhere());
    input(cx, ">");
    assert_eq!(
        marked(&view, cx),
        [
            "tab bar: cycle style <recently used>",
            "tab: close <recently used>",
            "edit: undo <recently used>",
            "workspace: new tab <recently used>",
        ]
    );
    // `a` はファイル（`a.txt`・`memo` の出どころの語 `tab`）にも一致するが、コマンドだけを出す
    // 同点なので、最近使った順
    input(cx, " a");
    assert_eq!(
        marked(&view, cx),
        [
            "t[a]b bar: cycle style",
            "t[a]b: close",
            "worksp[a]ce: new tab"
        ]
    );
    // ファイルにしかない文字では何も出ない（Enter を押しても何も選ばない）
    input(cx, ".txt");
    assert_eq!(marked(&view, cx), Vec::<String>::new());
    press(cx, "enter");
    assert_eq!(taken(&events), Vec::<String>::new());
}

/// `:` はふつうの字: `:` を含むコマンドとファイルが混ざって出る（Vim の Ex コマンドの行は出ない）
#[gpui_kit::test]
fn a_leading_colon_is_an_ordinary_character_in_everywhere(cx: &mut TestAppContext) {
    let content = PaletteContent::Everywhere {
        entries: commands(),
        recent: Vec::new(),
        candidates: vec![open_tab(3, "memo", None), recent_file("10:30.txt")],
        choices: PaletteChoices::default(),
    };
    let (view, _, cx) = open(cx, content);
    input(cx, ":");
    assert_eq!(
        marked(&view, cx),
        ["10[:]30.txt | /w/", "tab[:] close", "workspace[:] new tab"]
    );
}

/// そのほかの入力では、ファイルとコマンドを同じ点数で比べて混ぜる（同点なら最近開いたファイルがコマンドより先）。
/// 一致した文字を強調する
#[gpui_kit::test]
fn everywhere_mixes_files_and_commands(cx: &mut TestAppContext) {
    let content = PaletteContent::Everywhere {
        entries: commands(),
        recent: Vec::new(),
        candidates: vec![open_tab(3, "memo", None), recent_file("news.txt")],
        choices: PaletteChoices::default(),
    };
    let (view, events, cx) = open(cx, content);
    input(cx, "new");
    assert_eq!(
        marked(&view, cx),
        ["[new]s.txt | /w/", "workspace: [new] tab"]
    );
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        [
            "remember \"new\" as workspace: new tab".to_string(),
            format!("run {}", NewTab.name())
        ]
    );
}

/// 選んだ行ごとのイベント: コマンドは実行、開いているタブは移る、開いていないファイルは開く
#[gpui_kit::test]
fn everywhere_turns_each_kind_of_row_into_its_event(cx: &mut TestAppContext) {
    // パレットだけを出しているので、決めても閉じない（閉じるのはウインドウ）。同じ一覧で続けて選ぶ
    let (_, events, cx) = open(cx, everywhere());
    // 1 行目は直前に使ったコマンド
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        [
            "remember \"\" as tab bar: cycle style".to_string(),
            format!("run {}", TogglePin.name())
        ]
    );
    // 4 行目は開いているタブ
    for _ in 0..3 {
        press(cx, "down");
    }
    press(cx, "enter");
    // 保存していないタブは、覚える形（パス）がないので覚えない
    assert_eq!(taken(&events), ["tab 3"]);
    // 6 行目は最近開いたファイル
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(
        taken(&events),
        ["remember \"\" as /w/r1.txt", "open /w/r1.txt"]
    );
}

// ---- 一覧の高さ（いちばん下の行が切れない） ----

/// 一覧の中で切れている行がない: どの行も、一覧に丸ごと見えているか、一覧の外にあるか、一覧に重なるのが行の上下の
/// 空き（上流の行の `py_1p5`。文字のない所）までに収まる。丸ごと見えている行はちょうど [`VISIBLE_ROWS`] 個で、
/// 一覧の高さはこちらが求めた高さ（[`list_height::in_window`]）。
///
/// 一覧の範囲は、検索欄の下の区切り線（上流の `border_b_1`。1px を画面の画素にそろえた太さ）の下から、検索欄と
/// 一覧を入れた上流の要素（`command`）の下端まで。行の位置は上流が測って並べたもの。上流の行の高さがこちらの
/// 求め方と違えば、ずれて切れる
fn assert_no_row_is_cut(cx: &mut VisualTestContext) {
    let (list, rows, blank, expected) = cx.update(|window, cx| {
        window.render_frame(cx);
        let bottom = window.find("command").bounds().bottom();
        let search = window.within("command").find_all_by_role(Role::TextInput);
        assert_eq!(search.len(), 1, "検索欄は 1 つ");
        // 区切り線の太さも画面の画素にそろう（倍率 1.25 なら 1 画素の 0.8px）
        let top = search[0].bounds().bottom() + window.pixel_snap(px(1.));
        let rows: Vec<Bounds<Pixels>> = window
            .find_all_by_role(Role::ListBoxOption)
            .iter()
            .map(ElementSnapshot::bounds)
            .collect();
        (
            top..bottom,
            rows,
            window.pixel_snap(window.rem_size() * 0.375),
            list_height::in_window(window),
        )
    });
    // 行のうち、一覧の中に見えている高さ（一覧の外なら 0 以下）
    let shown = |row: &Bounds<Pixels>| row.bottom().min(list.end) - row.top().max(list.start);
    // 倍率が整数でない画面では、画素の刻み（1.25 なら 0.8px）が 2 進の小数で割り切れず、位置の足し引きに
    // 1px の 1 万分の 1 ほどの誤差が出る。それより十分大きく、画素の刻みより十分小さい差までを同じと見る
    let same = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
    for row in &rows {
        let shown = shown(row);
        assert!(
            shown <= blank || same(shown, row.size.height),
            "行が切れている: {row:?} のうち {shown:?} だけが一覧 {list:?} に見えている"
        );
    }
    let whole = rows
        .iter()
        .filter(|row| same(shown(row), row.size.height))
        .count();
    assert_eq!(
        whole,
        usize::from(VISIBLE_ROWS),
        "丸ごと見えている行の数（一覧 {list:?}、行 {rows:?}）"
    );
    assert!(
        same(list.end - list.start, expected),
        "一覧の高さ: {:?}（求めた高さは {expected:?}）",
        list.end - list.start
    );
}

/// 開いた直後と、キーで 1 行ずつ下へ動かして一覧の下端を越え、上へ戻して上端を越えるまでの、どの時点でも切れない
fn assert_no_row_is_cut_while_moving(cx: &mut VisualTestContext) {
    assert_no_row_is_cut(cx);
    for _ in 0..usize::from(VISIBLE_ROWS) + 2 {
        press(cx, "down");
        assert_no_row_is_cut(cx);
    }
    for _ in 0..=usize::from(VISIBLE_ROWS) {
        press(cx, "up");
        assert_no_row_is_cut(cx);
    }
}

/// 20 個のコマンド（キーの割り当てがあるもの・ないもの、添え書きがあるもの・ないものを混ぜる）
fn twenty_commands() -> Vec<Entry> {
    (0..20)
        .map(|n| {
            let run = match n % 3 {
                0 => Run::Action(Box::new(CloseTab)),
                1 => Run::Action(Box::new(NewTab)),
                _ => Run::Action(Box::new(TogglePin)),
            };
            let mut entry = entry(&format!("command {n}"), run);
            if n % 2 == 0 {
                entry.label = format!("detail {n}");
            }
            entry
        })
        .collect()
}

/// すべてを検索（コマンドの行・開いているタブの行・最近開いたファイルの行）
#[gpui_kit::test]
fn no_row_is_cut_in_search_everywhere(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx, everywhere());
    assert_no_row_is_cut_while_moving(cx);
}

/// ファイルの検索（一覧の下にプレビューがあっても、一覧の下端で切れない）
#[gpui_kit::test]
fn no_row_is_cut_in_go_to_file(cx: &mut TestAppContext) {
    let mut candidates = vec![
        open_tab(3, "memo", None),
        open_tab(4, "a.txt", Some("/w/a.txt")),
    ];
    candidates.extend((1..=9).map(|n| recent_file(&format!("r{n}.txt"))));
    candidates.extend((1..=9).map(|n| Candidate {
        name: format!("d{n}.txt"),
        path: Some(PathBuf::from(format!("/w/d{n}.txt"))),
        source: Source::Directory,
    }));
    let content = PaletteContent::Files {
        candidates,
        previews: Box::new(NamePreviews),
        directory: None,
    };
    let (_, _, cx) = open(cx, content);
    assert_no_row_is_cut_while_moving(cx);
}

/// テーマの選択（今のテーマが一覧の下のほうにあり、開いた直後からその行まで動かしてある）
#[gpui_kit::test]
fn no_row_is_cut_in_select_theme(cx: &mut TestAppContext) {
    let content = PaletteContent::Themes {
        names: (0..20).map(|n| format!("theme {n}").into()).collect(),
        current: "theme 12".into(),
    };
    let (_, _, cx) = open(cx, content);
    assert_no_row_is_cut_while_moving(cx);
}

/// Vim の `:`（Vim のコマンドの行と、ふつうのコマンドの行）
#[gpui_kit::test]
fn no_row_is_cut_in_the_ex_palette(cx: &mut TestAppContext) {
    let content = PaletteContent::Ex {
        text: String::new(),
        entries: twenty_commands(),
        recent: RecentExCommands::default(),
    };
    let (_, _, cx) = open(cx, content);
    assert_no_row_is_cut_while_moving(cx);
}

/// 倍率 1.25 の画面（画素は 0.8px 刻み）でも、一覧に行がちょうど 8 個見え、切れる行がない
#[gpui_kit::test]
fn no_row_is_cut_at_a_scale_of_1_25(cx: &mut TestAppContext) {
    let content = PaletteContent::Everywhere {
        entries: twenty_commands(),
        recent: vec![3, 5],
        candidates: Vec::new(),
        choices: PaletteChoices::default(),
    };
    let (_, _, cx) = open(cx, content);
    // `>` でコマンドを全部並べる（最近使ったものの印 `recently used` の行も混ぜる）
    input(cx, ">");
    cx.simulate_scale_factor_change(1.25);
    cx.run_until_parked();
    assert_eq!(cx.update(|window, _| window.scale_factor()), 1.25);
    assert_no_row_is_cut_while_moving(cx);
}

/// 倍率 1.5 の画面（画素は 2/3px 刻み）でも、一覧に行がちょうど 8 個見え、切れる行がない
#[gpui_kit::test]
fn no_row_is_cut_at_a_scale_of_1_5(cx: &mut TestAppContext) {
    let content = PaletteContent::Everywhere {
        entries: twenty_commands(),
        recent: vec![3, 5],
        candidates: Vec::new(),
        choices: PaletteChoices::default(),
    };
    let (_, _, cx) = open(cx, content);
    // `>` でコマンドを全部並べる（最近使ったものの印 `recently used` の行も混ぜる）
    input(cx, ">");
    cx.simulate_scale_factor_change(1.5);
    cx.run_until_parked();
    assert_eq!(cx.update(|window, _| window.scale_factor()), 1.5);
    assert_no_row_is_cut_while_moving(cx);
}

/// 行をマウスで押すと、その行で決まる（Enter と同じイベント）
#[gpui_kit::test]
fn clicking_a_row_chooses_it(cx: &mut TestAppContext) {
    let (_, events, cx) = open(cx, three_themes_at_light());
    taken(&events);
    let row = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_all_by_role(Role::ListBoxOption)[2].bounds()
    });
    // 押す前に、マウスが行の上に来る（選んでいる行が移る）
    cx.simulate_mouse_move(row.center(), None, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(taken(&events), ["preview Solarized"]);
    cx.simulate_click(row.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(taken(&events), ["choose Solarized"]);
}
