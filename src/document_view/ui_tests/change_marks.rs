//! 変更箇所の印（行番号の左の帯）。設定が ON なら、差分の一覧のほかのタブで帯の場所を取る。
//!
//! 比べる相手は `MemoryHost` に置く（HEAD は `with_git_status`・`with_git_head`。置かなければリポジトリの外で、
//! 保存済みの中身と比べる）。打ったあとの計算は時計を進めて待つ（[`COMPUTE_DELAY`]）。帯の印は、エディタコンポーネントが
//! 編集に追従させた今の範囲（`ranges`）で見る。どの手順のあとも、比べる相手の写しを持つのは状態機械が「読めた」と
//! 言う間だけ、を確かめる。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの期待値をそのまま書く"
)]

use std::cell::RefCell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::input::{GutterColumn, InputHitArea};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use zz_core::app::change_marks::{
    BaseSource, COMPUTE_DELAY, ChangeMarksDisplay, RowHalf, Withheld,
};
use zz_core::app::diff::DiffInput;
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::config::{AppConfig, Appearance};
use zz_core::git::{Commit, FileStatus, GitInfo, Head};

use super::super::{DocumentView, DocumentViewEvent};
use super::{
    keys, message, mode, open, open_in, open_untitled, save, selected, table, text, text_cursor,
};
use crate::actions::{
    NextDiffChange, PreviousDiffChange, RevertChange, TogglePreview, ToggleTable,
};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::registry::Compare;
use crate::test_support::{LogLine, act, capture_log, render};

/// 帯の幅（3 px）と、行番号との間（4 px）
const STRIP_WIDTH: Pixels = px(7.);

fn has_strip(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.change_marks.has_strip())
}

/// 描き直したあとの、本文の左端からテキストの左端までの幅（行番号の欄と帯を含む）
fn text_origin(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Pixels {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.editor
            .read(cx)
            .text_origin_offset()
            .expect("the editor is laid out")
    })
}

fn set_change_marks(view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext) {
    let mut config = view.read_with(cx, |view, _| view.config.clone());
    config.editor.change_marks = on;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    cx.run_until_parked();
}

fn off(config: &mut AppConfig) {
    config.editor.change_marks = false;
}

// MARK: 帯の場所

/// 設定が ON なら、開いたファイルは印がなくても帯の場所を取り、テキストが 7 px 右に寄る。OFF にすると帯を放して
/// 戻り、ON に戻すとまた取る
#[gpui_kit::test]
fn the_strip_takes_seven_pixels_while_the_setting_is_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    assert!(has_strip(&view, cx));
    let with_strip = text_origin(&view, cx);
    set_change_marks(&view, false, cx);
    assert!(!has_strip(&view, cx));
    let without = text_origin(&view, cx);
    assert_eq!(with_strip - without, STRIP_WIDTH);
    set_change_marks(&view, true, cx);
    assert!(has_strip(&view, cx));
    assert_eq!(text_origin(&view, cx), with_strip);
}

/// 行番号を消しても、帯は場所を取ったまま（テキストの左に残る）
#[gpui_kit::test]
fn the_strip_stays_without_line_numbers(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", off);
    keys(cx, ":set nonu<enter>");
    let without = text_origin(&view, cx);
    set_change_marks(&view, true, cx);
    assert!(has_strip(&view, cx));
    assert_eq!(text_origin(&view, cx) - without, STRIP_WIDTH);
}

/// タブを開いただけでは、マークを出していないわけ（`change_marks.withheld`）をログに書かない。そのあと設定を切ると、
/// `reason=disabled` を 1 行書く
#[gpui_kit::test]
fn opening_a_tab_logs_no_withheld_reason(cx: &mut TestAppContext) {
    let withheld = |lines: &[LogLine]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.text.starts_with("change_marks.withheld"))
            .map(|line| line.text.clone())
            .collect()
    };
    let mut opened = None;
    let logged = capture_log(|| opened = Some(open(cx, "a.txt", "abc\n", |_| {})));
    let (view, cx) = opened.expect("タブを開いた");
    assert_eq!(withheld(&logged), [] as [&str; 0]);
    let logged = capture_log(|| set_change_marks(&view, false, cx));
    assert_eq!(withheld(&logged), ["change_marks.withheld reason=disabled"]);
}

/// 設定を切って開いたタブには帯がない
#[gpui_kit::test]
fn a_tab_opened_with_the_setting_off_has_no_strip(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", off);
    assert!(!has_strip(&view, cx));
}

/// 無題のタブも帯の場所を取る（比べる相手がないので印は出ないが、保存したら出る。そのとき本文が動かない）
#[gpui_kit::test]
fn an_untitled_tab_reserves_the_strip(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "abc\n");
    assert!(has_strip(&view, cx));
}

/// 表で開いても帯を取ったまま（テキストに戻ったとき本文が動かない）
#[gpui_kit::test]
fn a_table_keeps_the_strip(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    assert!(view.read_with(cx, |view, _| view.body.table().is_some()));
    assert!(has_strip(&view, cx));
}

/// 差分の一覧は帯を取らない（行番号の左に自分で記号を描く）
#[gpui_kit::test]
fn the_diff_listing_has_no_strip(cx: &mut TestAppContext) {
    let side = |title: &str, text: &str| DiffInput {
        title: title.into(),
        text: text.into(),
    };
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    let diff = cx.update(|window, cx| {
        let (old, new) = (side("old.txt", "a\nb\n"), side("new.txt", "a\nc\n"));
        let config = AppConfig::default();
        let view = cx.new(|cx| DiffView::new(old, new, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    let listings = diff.read_with(cx, |diff, _| diff.listing_views());
    assert_ne!(listings.len(), 0);
    for listing in &listings {
        assert!(listing.read_with(cx, |listing, _| listing.is_diff_listing()));
        assert!(!has_strip(listing, cx));
    }
}

// MARK: 印

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
pub(super) fn in_head() -> GitInfo {
    GitInfo {
        root: PathBuf::from("/w"),
        head: Head::Branch("main".to_string()),
        file: FileStatus::Unmodified,
        last_commit: Some(Commit {
            hash: "abc1234".to_string(),
            author: "Alice".to_string(),
            when: "2 days ago".to_string(),
            subject: "Add lines".to_string(),
        }),
    }
}

/// `path` に `text` を置いた外界。`head` があれば HEAD にあり、HEAD の中身はそれ。なければリポジトリの外
pub(super) fn host_with(path: &str, text: &str, head: Option<&str>) -> Arc<MemoryHost> {
    let host = MemoryHost::default().with_file(path, text);
    Arc::new(match head {
        Some(head) => host
            .with_git_status(path, in_head())
            .with_git_head(path, head.as_bytes()),
        None => host,
    })
}

/// ガターのマークの今の範囲。比べる相手の写しを持つのは、状態機械が「読めた」と言う間だけ、と、ルーラー
/// （スクロールバーの溝）に渡したマークがいつもガターと同じ（出す・編集に追従する・消す・ガターを放す）、も確かめる
fn ranges(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    view.read_with(cx, |view, cx| {
        assert!(view.change_marks.holds_base_as_told());
        let ranges = view.change_marks.ranges(cx);
        assert_eq!(view.ruler.change_ranges(cx), ranges, "ルーラー");
        ranges
    })
}

fn display(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ChangeMarksDisplay {
    view.read_with(cx, |view, _| view.change_marks.display())
}

/// 打つのが止まってから計算し終えるまで待つ
fn wait_for_marks(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
}

/// 印がない
const NO_MARKS: [Range<usize>; 0] = [];

/// HEAD と比べた HEAD → 今: 先頭に足した行・変えた行・終わりで消した行
const HEAD: &str = "one\ntwo\nthree\nfour\n";
const NOW: &str = "zero\none\nTWO\nthree\n";
/// [`NOW`] の `zero` の行（足した）・`TWO` の行（変えた）・終わり（`four` を消した）
const NOW_MARKS: [Range<usize>; 3] = [0..5, 9..13, 19..19];

/// HEAD にあるファイルは、開いたら HEAD と比べた印を出す（足した・変えた行は行の頭から次の行の頭まで、消した所は
/// 空の範囲）。色は足した・変えた・消したで違う
#[gpui_kit::test]
fn a_file_in_head_shows_marks_against_head_when_opened(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NOW_MARKS);
    assert_eq!(display(&view, cx), ChangeMarksDisplay::Marked);
    let (colors, theme) = view.read_with(cx, |view, cx| {
        let theme = cx.theme();
        (
            view.change_marks.colors(),
            [theme.success, theme.warning, theme.danger],
        )
    });
    assert_eq!(colors, theme);
    assert_ne!(colors[0], colors[1]);
}

/// リポジトリの外のファイルは、保存済みの中身と比べる。開いたときは印がなく、打つのが止まってから計算して出す
/// （止まる前は出さない）。保存すると消える
#[gpui_kit::test]
fn a_file_outside_git_is_compared_with_the_saved_text(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\nb\nc\n", None);
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(display(&view, cx), ChangeMarksDisplay::Marked);
    assert_eq!(ranges(&view, cx), NO_MARKS);
    keys(cx, "jdd");
    cx.executor()
        .advance_clock(COMPUTE_DELAY.saturating_sub(Duration::from_millis(1)));
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NO_MARKS, "打つのが止まる前は計算しない");
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [2..2], "消した行の境目（c の行の上）");
    save(&view, cx);
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(display(&view, cx), ChangeMarksDisplay::Marked);
    // 開いたときも保存したあとも、保存していない変更がないので、比べる相手はディスクから読まずに今のテキストを写す
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
}

/// ほかのアプリが書き換えて読み直したら、保存済みの中身として読み直したものと比べる（読み直した直後は印がなく、
/// そのあと打てば読み直した中身との違いが出る）
#[gpui_kit::test]
fn reading_a_file_changed_elsewhere_compares_with_what_was_read(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\nb\nc\n", None);
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    host.write_file("/w/a.txt", "a\nX\nc\nd\n");
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
    wait_for_marks(cx);
    assert_eq!(text(&view, cx), "a\nX\nc\nd\n");
    assert_eq!(ranges(&view, cx), NO_MARKS);
    keys(cx, "jdd");
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [2..2], "読み直した中身の X を消した境目");
}

/// 保存していない変更のあるタブで比べる相手を読むときは、ディスクの保存済みの中身を読み、それと比べる（設定を
/// 入れ直して読み直す）
#[gpui_kit::test]
fn unsaved_changes_are_compared_with_the_text_on_disk(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\nb\nc\n", None);
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    keys(cx, "jdd");
    set_change_marks(&view, false, cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
    set_change_marks(&view, true, cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), 2);
    assert_eq!(ranges(&view, cx), [2..2], "ディスクの b を消した境目");
}

/// 判別すると EUC-JP の「あい」になるバイト列（1 行）。文字コードを Shift_JIS にすると、半角カナ 4 文字になる
const EUC_OR_SJIS: [u8; 5] = [0xA4, 0xA2, 0xA4, 0xA4, b'\n'];

/// 文字コードを Shift_JIS に指定して開き直す
fn reopen_as_shift_jis(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(
                super::super::FileOp::Reopen(zz_core::encoding::TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(text(view, cx), "､｢､､\n");
}

/// 文字コードを指定して開き直したタブは、HEAD の中身もタブの文字コードで読む（判別し直すと別の文字コードに読み
/// 違えて、変えていない行に印が出る）
#[gpui_kit::test]
fn head_is_read_in_the_encoding_the_tab_was_reopened_with(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_bytes("/w/a.txt", &EUC_OR_SJIS)
            .with_git_status("/w/a.txt", in_head())
            .with_git_head("/w/a.txt", &EUC_OR_SJIS),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "あい\n", "判別では EUC-JP");
    reopen_as_shift_jis(&view, cx);
    set_change_marks(&view, false, cx);
    set_change_marks(&view, true, cx);
    assert_eq!(ranges(&view, cx), NO_MARKS);
}

/// 文字コードを指定して開き直したタブに保存していない変更があれば、ディスクの保存済みの中身もタブの文字コードで読む
#[gpui_kit::test]
fn the_saved_text_is_read_in_the_encoding_the_tab_was_reopened_with(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &EUC_OR_SJIS));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    reopen_as_shift_jis(&view, cx);
    keys(cx, "ox<escape>");
    set_change_marks(&view, false, cx);
    set_change_marks(&view, true, cx);
    assert_eq!(ranges(&view, cx), [13..15], "足した x の行だけ");
}

/// HEAD と比べているなら、保存しても印は残る（HEAD の中身は変わらない）
#[gpui_kit::test]
fn saving_a_file_in_head_keeps_the_marks(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", HEAD, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NO_MARKS);
    keys(cx, "jccTWO<esc>");
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [4..8]);
    save(&view, cx);
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [4..8]);
}

/// 出した印は、計算し直すまでもエディタコンポーネントが編集に追従させる。印の頭に打った字は印の外になる（範囲が
/// 後ろへずれるだけで、行は同じ）。計算し直すと行の頭からの印になる
#[gpui_kit::test]
fn shown_marks_follow_edits_until_they_are_recomputed(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NOW_MARKS);
    keys(cx, "ggIxy<esc>");
    assert_eq!(ranges(&view, cx), [2..7, 11..15, 21..21]);
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [0..7, 11..15, 21..21]);
}

/// 変えた行を消すと、計算し直すまでもその印は境目（空の範囲）になって残る。計算し直しても同じ所に「消した」が出る
#[gpui_kit::test]
fn deleting_a_marked_line_leaves_a_boundary(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    keys(cx, "jjdd");
    assert_eq!(ranges(&view, cx), [0..5, 9..9, 15..15]);
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [0..5, 9..9, 15..15]);
}

/// 設定を切ると帯ごと印を捨て、入れ直すと読み直して出す
#[gpui_kit::test]
fn turning_the_setting_off_and_on_reads_again(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    set_change_marks(&view, false, cx);
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::Disabled)
    );
    set_change_marks(&view, true, cx);
    assert_eq!(ranges(&view, cx), NOW_MARKS);
}

/// スクロールバーの溝にも同じ印を出すが、場所は取らない（印を出しても、テキストが寄るのは左の帯の 7 px だけ）。
/// 設定を切ると、ルーラーのマークも消える
#[gpui_kit::test]
fn the_scrollbar_shows_the_same_marks_without_taking_room(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    let on_ruler = view.read_with(cx, |view, cx| view.ruler.change_ranges(cx));
    assert_eq!(on_ruler, NOW_MARKS);
    let with_marks = text_origin(&view, cx);
    assert!(cx.update(|window, _| window.try_find("ruler-change-0").is_some()));
    set_change_marks(&view, false, cx);
    assert_eq!(
        view.read_with(cx, |view, cx| view.ruler.change_ranges(cx)),
        NO_MARKS
    );
    assert_eq!(with_marks - text_origin(&view, cx), STRIP_WIDTH);
    assert!(cx.update(|window, _| window.try_find("ruler-change-0").is_none()));
}

/// 比べる相手（HEAD の中身）が大きいテキストの上限を超えたら、印を出さない
#[gpui_kit::test]
fn a_base_over_the_limit_shows_no_marks(cx: &mut TestAppContext) {
    let head = "x\n".repeat(LARGE_TEXT_BYTES / 2 + 1);
    let host = host_with("/w/a.txt", "x\n", Some(&head));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::LargeText)
    );
}

/// 今のテキストが大きいテキストの上限を超えていたら、印を出さない（比べる相手も読まない）
#[gpui_kit::test]
fn a_text_over_the_limit_shows_no_marks(cx: &mut TestAppContext) {
    let text = "x\n".repeat(LARGE_TEXT_BYTES / 2 + 1);
    let host = host_with("/w/a.txt", &text, Some("x\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::LargeText)
    );
}

/// 打って今のテキストが上限を超えたら、左の変更箇所のマークと右のルーラーの印を消す（計算し直さずに消すだけ）。
/// 上限の内に戻れば、読み直してまた出す
#[gpui_kit::test]
fn a_text_grown_over_the_limit_clears_the_marks_on_both_sides(cx: &mut TestAppContext) {
    // 上限まであと 2 バイト。1 行目だけが違う
    let rest = "x\n".repeat(LARGE_TEXT_BYTES / 2 - 2);
    let now = ["b\n", &rest].concat();
    let head = ["a\n", &rest].concat();
    let host = host_with("/w/a.txt", &now, Some(&head));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), [0..2]);
    keys(cx, "A123<esc>");
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::LargeText)
    );
    keys(cx, "u");
    cx.run_until_parked();
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [0..2]);
}

/// HEAD の中身を読めなかったら、印を出さない（知らせも出さない）
#[gpui_kit::test]
fn an_unreadable_head_shows_no_marks(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "a\n")
            .with_git_status("/w/a.txt", in_head()),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::Unreadable)
    );
}

/// 表の間は計算しない。テキストに戻したら計算し直して出す。表にしても帯と出した印は残る
#[gpui_kit::test]
fn a_table_computes_the_marks_when_it_returns_to_text(cx: &mut TestAppContext) {
    let host = host_with("/w/a.csv", "a,b\nc,X\n", Some("a,b\nc,d\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.csv", table);
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.body.table().is_some()));
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::NotYet)
    );
    act(cx, ToggleTable);
    assert!(view.read_with(cx, |view, _| view.body.table().is_none()));
    assert_eq!(ranges(&view, cx), [4..8]);
    act(cx, ToggleTable);
    assert!(view.read_with(cx, |view, _| view.body.table().is_some()));
    assert!(has_strip(&view, cx));
    assert_eq!(ranges(&view, cx), [4..8]);
}

/// 無題のタブには印を出さない。保存したら保存した中身と比べ、そのあと打てば出す
#[gpui_kit::test]
fn an_untitled_tab_shows_marks_after_it_is_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, "oadded<esc>");
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(
        display(&view, cx),
        ChangeMarksDisplay::Withheld(Withheld::Untitled)
    );
    keys(cx, ":w<enter>");
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), NO_MARKS);
    assert_eq!(display(&view, cx), ChangeMarksDisplay::Marked);
    keys(cx, "omore<esc>");
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), [11..16]);
}

// MARK: 次・前の変更へ

/// 保存済みの中身（[`EDITED`] の比べる相手）
const SAVED: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
/// [`SAVED`] の 2 行目を変え、5 行目と終わりの 9 行目を消したもの。印の始まりは 2・5・7 行目（終わりで消した所は
/// 最後の行）
const EDITED: &str = "1\nX\n3\n4\n6\n7\n8\n";

/// カーソルのある行（1 始まり）
fn cursor_line(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.cursor_row(cx) + 1)
}

/// git の外の [`SAVED`] を開いて Vim で [`EDITED`] にし、印を計算し終えて 1 行目にいる画面
fn edited_outside_git(cx: &mut TestAppContext) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let host = host_with("/w/a.txt", SAVED, None);
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    keys(cx, "jrX3jddGddgg");
    wait_for_marks(cx);
    assert_eq!(text(&view, cx), EDITED);
    assert_eq!(ranges(&view, cx), [2..4, 8..8, 14..14]);
    (view, cx)
}

/// ふつうのタブの `]c` `[c` は、変更箇所の印の始まりの行へ動く（回数・オペレータも効く）。行き先は、同じ 2 つの
/// テキストを差分モードの Neovim（`nvim --clean -d`）で比べて確かめた値
#[gpui_kit::test]
fn bracket_c_moves_between_the_marks_like_neovim_diff_mode(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    for (keys_from_here, line) in [
        ("]c", 2),
        ("]c", 5),
        ("]c", 7),
        // 尽きたら動かない
        ("]c", 7),
        ("[c", 5),
        ("[c", 2),
        ("[c", 2),
        ("gg2]c", 5),
        ("gg3]c", 7),
        ("G2[c", 2),
        ("3G[c", 2),
    ] {
        keys(cx, keys_from_here);
        assert_eq!(cursor_line(&view, cx), line, "{keys_from_here}");
    }
    // Neovim の `d]c` は、次の変更の始まりの手前の行までを消す
    keys(cx, "ggd]c");
    assert_eq!(text(&view, cx), "X\n3\n4\n6\n7\n8\n");
    keys(cx, "u4Gd[c");
    assert_eq!(text(&view, cx), "1\n4\n6\n7\n8\n");
    assert_eq!(cursor_line(&view, cx), 2);
}

/// 打った直後（計算し直す前）でも、編集に追従した印の行へ動く
#[gpui_kit::test]
fn bracket_c_follows_the_marks_before_they_are_recomputed(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    keys(cx, "]c");
    assert_eq!(cursor_line(&view, cx), 2);
    keys(cx, "ggOnew<esc>");
    assert_eq!(
        ranges(&view, cx),
        [6..8, 12..12, 18..18],
        "まだ計算し直していない"
    );
    keys(cx, "]c");
    assert_eq!(cursor_line(&view, cx), 3);
    keys(cx, "]c");
    assert_eq!(cursor_line(&view, cx), 6);
}

/// パレット・メニューの「次の変更」「前の変更」も、ふつうのタブで印の間を動く（尽きたら動かない）。動いたら Vim も
/// その行から続ける
#[gpui_kit::test]
fn the_palette_moves_between_the_marks_in_a_document_tab(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", EDITED, Some(SAVED));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), [2..4, 8..8, 14..14]);
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&view, cx), 2);
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&view, cx), 5);
    keys(cx, "j");
    assert_eq!(cursor_line(&view, cx), 6);
    act(cx, PreviousDiffChange);
    assert_eq!(cursor_line(&view, cx), 5);
    act(cx, PreviousDiffChange);
    act(cx, PreviousDiffChange);
    assert_eq!(cursor_line(&view, cx), 2);
}

/// 表の間は、印があっても「次の変更」で動かない（本文が隠れている）
#[gpui_kit::test]
fn the_palette_does_not_move_in_a_table(cx: &mut TestAppContext) {
    let host = host_with("/w/a.csv", "a,b\nc,X\n", Some("a,b\nc,d\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.csv", table);
    cx.run_until_parked();
    act(cx, ToggleTable);
    act(cx, ToggleTable);
    assert!(view.read_with(cx, |view, _| view.body.table().is_some()));
    assert_eq!(ranges(&view, cx), [4..8]);
    let before = text_cursor(&view, cx);
    act(cx, NextDiffChange);
    assert_eq!(text_cursor(&view, cx), before);
}

/// プレビューの間も、印があっても「次の変更」で動かない
#[gpui_kit::test]
fn the_palette_does_not_move_in_a_preview(cx: &mut TestAppContext) {
    let host = host_with("/w/a.md", "# A\n\nX\n", Some("# A\n\nb\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.md", |_| {});
    cx.run_until_parked();
    act(cx, TogglePreview);
    assert!(view.read_with(cx, |view, _| view.shows_preview()));
    assert_eq!(ranges(&view, cx), [5..7]);
    let before = text_cursor(&view, cx);
    act(cx, NextDiffChange);
    assert_eq!(text_cursor(&view, cx), before);
}

/// 設定を切ったタブには印がないので、`]c` でも「次の変更」でも動かない
#[gpui_kit::test]
fn nothing_moves_with_the_setting_off(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", EDITED, Some(SAVED));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", off);
    cx.run_until_parked();
    keys(cx, "]c");
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&view, cx), 1);
}

/// 無題のタブにも印がない（比べる相手がない）ので、動かない
#[gpui_kit::test]
fn nothing_moves_in_an_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, SAVED);
    keys(cx, "jrX");
    wait_for_marks(cx);
    keys(cx, "gg]c");
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&view, cx), 1);
}

// MARK: 印を押す

/// 本文の `row` 行目（0 始まり）の、上半分か下半分の y（ウインドウの座標。描いてから読む）
fn row_y(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    row: usize,
    half: RowHalf,
) -> Pixels {
    render(cx);
    view.read_with(cx, |view, cx| {
        let bounds = view
            .editor
            .read(cx)
            .row_bounds(row)
            .expect("the row is laid out");
        match half {
            RowHalf::Upper => bounds.top() + px(2.),
            RowHalf::Lower => bounds.bottom() - px(2.),
        }
    })
}

/// 本文の左端から 1 px ずつ右へ探した、`column` の列の最初の x（ウインドウの座標。1 行目の中ほどで探す）
fn column_x(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    column: GutterColumn,
) -> Pixels {
    render(cx);
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let y = state.row_bounds(0).expect("the first row is laid out").center().y;
        let left = state.input_bounds().left();
        (0..200_u16)
            .map(|dx| left + px(f32::from(dx)))
            .find(|&x| {
                state.hit_test(point(x, y)).is_some_and(|hit| {
                    matches!(hit.area, InputHitArea::Gutter { column: Some(found), .. } if found == column)
                })
            })
            .expect("the column is laid out")
    })
}

/// 本文の `offset` の位置（ウインドウの座標。描いてから読む）
fn text_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Point<Pixels> {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.editor
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .center()
    })
}

/// `x` と `row` 行目の上半分・下半分で押したときに当たる印の、比べる相手と差分のタブの行（1 始まり）
fn pressed_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    x: Pixels,
    row: usize,
    half: RowHalf,
) -> Option<(BaseSource, usize)> {
    let y = row_y(view, cx, row, half);
    view.read_with(cx, |view, cx| {
        view.change_marks
            .pressed(point(x, y), cx)
            .map(|press| (press.source, press.line))
    })
}

/// このタブが知らせた「印を押した」（比べる相手と行）を貯める
fn record_compare_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<(Compare, usize)>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, event: &DocumentViewEvent, _| {
            if let DocumentViewEvent::CompareAt { with, line } = event {
                sink.borrow_mut().push((*with, *line));
            }
        })
        .detach();
    });
    asked
}

/// 帯の印の上で押すと、その印と、比べる相手・差分のタブでカーソルを置く行が分かる（足した・変えた印は最初の行、
/// 消した所の印は境目のすぐ下の行）。消した所の印は、境目の上の行の下半分と、下の行の上半分で当たる
#[gpui_kit::test]
fn pressing_the_strip_finds_the_mark_on_the_row(cx: &mut TestAppContext) {
    use RowHalf::{Lower, Upper};
    // `X` の行を変えた・`6` の行の上で消した・終わりで消した
    let (view, cx) = edited_outside_git(cx);
    let strip = column_x(&view, cx, GutterColumn::Decorations);
    for (row, half, line) in [
        (0, Upper, None),
        (0, Lower, None),
        (1, Upper, Some(2)),
        (1, Lower, Some(2)),
        (3, Upper, None),
        (3, Lower, Some(5)),
        (4, Upper, Some(5)),
        (4, Lower, None),
        (6, Upper, None),
        (6, Lower, Some(8)),
        // 改行で終わるテキストの後ろの空の行
        (7, Upper, Some(8)),
    ] {
        assert_eq!(
            pressed_at(&view, cx, strip, row, half),
            line.map(|line| (BaseSource::Saved, line)),
            "{row} 行目の {half:?}"
        );
    }
}

/// 行番号の上・本文の上では、印のある行でも当たらない。HEAD と比べている印は、HEAD と比べる
#[gpui_kit::test]
fn only_the_strip_finds_a_mark(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", EDITED, Some(SAVED));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), [2..4, 8..8, 14..14]);
    let strip = column_x(&view, cx, GutterColumn::Decorations);
    let numbers = column_x(&view, cx, GutterColumn::LineNumbers);
    let on_text = text_at(&view, cx, 2).x;
    assert_eq!(
        pressed_at(&view, cx, strip, 1, RowHalf::Upper),
        Some((BaseSource::Head, 2))
    );
    assert_eq!(pressed_at(&view, cx, numbers, 1, RowHalf::Upper), None);
    assert_eq!(pressed_at(&view, cx, on_text, 1, RowHalf::Upper), None);
}

/// 帯の印を押すと、差分のタブを開くよう頼み、カーソルも選択もモードも動かさない（エディタコンポーネントに渡さない。
/// マウスを押したとも覚えないので、離したときの後始末もしない）。帯の印のない行を押したときは、今までどおり
/// エディタコンポーネントがカーソルを置く
#[gpui_kit::test]
fn clicking_a_mark_asks_for_the_diff_and_leaves_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    let asked = record_compare_at(&view, cx);
    let strip = column_x(&view, cx, GutterColumn::Decorations);
    keys(cx, "5GVj");
    let before = (text_cursor(&view, cx), selected(&view, cx), mode(&view, cx));
    let on_mark = point(strip, row_y(&view, cx, 1, RowHalf::Upper));
    let logged = capture_log(|| {
        cx.simulate_click(on_mark, Modifiers::none());
        cx.run_until_parked();
    });
    let released = |lines: &[LogLine]| {
        let released = lines
            .iter()
            .filter(|line| line.text == "focus.mouse_released");
        released.count()
    };
    assert_eq!(released(&logged), 0);
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(
        (text_cursor(&view, cx), selected(&view, cx), mode(&view, cx)),
        before
    );
    // 押したあとも Vim のキーはそのまま効く
    keys(cx, "<esc>gg");
    assert_eq!(cursor_line(&view, cx), 1);
    // 印のない行（`3`）は、押した行にカーソルを置く
    let no_mark = point(strip, row_y(&view, cx, 2, RowHalf::Upper));
    let logged = capture_log(|| {
        cx.simulate_click(no_mark, Modifiers::none());
        cx.run_until_parked();
    });
    assert_eq!(released(&logged), 1);
    assert_eq!(asked.borrow().len(), 1);
    assert_eq!(cursor_line(&view, cx), 3);
}

/// ステータスバーのメニュー（改行コード）を開いたまま帯の印を押すと、印のない所を押したときと同じくメニューは閉じ、
/// 差分のタブを開くよう頼む（カーソルは動かない）。印のない行を押したときも閉じる
#[gpui_kit::test]
fn clicking_a_mark_with_a_status_bar_menu_open_closes_the_menu(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    let asked = record_compare_at(&view, cx);
    let strip = column_x(&view, cx, GutterColumn::Decorations);
    let menu_open = |cx: &mut VisualTestContext| {
        render(cx);
        cx.update(|window, _| window.try_find("popup-menu").is_some())
    };
    let open_menu = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("line-ending", cx));
        cx.run_until_parked();
        assert!(menu_open(cx));
    };
    open_menu(cx);
    let on_mark = point(strip, row_y(&view, cx, 1, RowHalf::Upper));
    cx.simulate_click(on_mark, Modifiers::none());
    cx.run_until_parked();
    assert!(!menu_open(cx), "閉じる");
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(cursor_line(&view, cx), 1);
    open_menu(cx);
    let no_mark = point(strip, row_y(&view, cx, 2, RowHalf::Upper));
    cx.simulate_click(no_mark, Modifiers::none());
    cx.run_until_parked();
    assert!(!menu_open(cx));
    assert_eq!(asked.borrow().len(), 1);
}

/// 表・プレビューの間と、設定を切ったタブでは、帯の場所を押しても頼まない
#[gpui_kit::test]
fn clicking_where_no_strip_is_shown_asks_for_nothing(cx: &mut TestAppContext) {
    let host = host_with("/w/a.md", "# A\n\nX\n", Some("# A\n\nb\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.md", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), [5..7]);
    let asked = record_compare_at(&view, cx);
    let strip = column_x(&view, cx, GutterColumn::Decorations);
    let on_mark = point(strip, row_y(&view, cx, 2, RowHalf::Upper));
    act(cx, TogglePreview);
    cx.simulate_click(on_mark, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 0, "プレビュー");
    act(cx, TogglePreview);
    set_change_marks(&view, false, cx);
    cx.simulate_click(on_mark, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 0, "設定を切った");
}

// MARK: 変更を戻す

/// 保存済みと比べる印のどれも、カーソルをその行に置いてパレットの「この変更を戻す」を選ぶと、保存済みの行に戻り、
/// カーソルは戻した行の頭へ動く（変えた行・途中で消した所・終わりで消した所）。`u` 1 回で前に戻る。戻した直後は、
/// 戻した所の印が編集に追従して残り（計算し直すのを待たない）、計算し直すと消える
#[gpui_kit::test]
fn reverting_a_mark_restores_the_saved_lines_and_u_undoes_it(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    for (to_line, reverted, line, right_after, recomputed) in [
        (
            "2G",
            "1\n2\n3\n4\n6\n7\n8\n",
            2,
            vec![2..4, 8..8, 14..14],
            vec![8..8, 14..14],
        ),
        (
            "5G",
            "1\nX\n3\n4\n5\n6\n7\n8\n",
            5,
            vec![2..4, 8..8, 16..16],
            vec![2..4, 16..16],
        ),
        (
            "G",
            "1\nX\n3\n4\n6\n7\n8\n9\n",
            8,
            vec![2..4, 8..8, 14..14],
            vec![2..4, 8..8],
        ),
    ] {
        keys(cx, to_line);
        act(cx, RevertChange);
        assert_eq!(text(&view, cx), reverted, "{to_line}");
        assert_eq!(cursor_line(&view, cx), line, "{to_line}");
        assert_eq!(ranges(&view, cx), right_after, "{to_line}: 計算し直す前");
        wait_for_marks(cx);
        assert_eq!(ranges(&view, cx), recomputed, "{to_line}");
        keys(cx, "u");
        assert_eq!(text(&view, cx), EDITED, "{to_line}: u 1 回で戻る");
        wait_for_marks(cx);
        assert_eq!(ranges(&view, cx), [2..4, 8..8, 14..14], "{to_line}");
    }
}

/// HEAD と比べるファイルは、保存しても印が残り、戻すと HEAD の行になる（足した行は消え、変えた行は HEAD の行に、
/// 終わりで消した行は戻る）。全部戻すと HEAD と同じになり、計算し直すと印はなくなる
#[gpui_kit::test]
fn reverting_marks_against_head_restores_the_lines_of_head(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    save(&view, cx);
    wait_for_marks(cx);
    assert_eq!(ranges(&view, cx), NOW_MARKS);
    for (to_line, reverted, right_after, recomputed) in [
        (
            "gg",
            "one\nTWO\nthree\n",
            vec![0..0, 4..8, 14..14],
            vec![4..8, 14..14],
        ),
        ("2G", "one\ntwo\nthree\n", vec![4..8, 14..14], vec![14..14]),
        ("G", HEAD, vec![14..14], Vec::new()),
    ] {
        keys(cx, to_line);
        act(cx, RevertChange);
        assert_eq!(text(&view, cx), reverted, "{to_line}");
        assert_eq!(ranges(&view, cx), right_after, "{to_line}: 計算し直す前");
        wait_for_marks(cx);
        assert_eq!(ranges(&view, cx), recomputed, "{to_line}");
    }
    keys(cx, "u");
    assert_eq!(
        text(&view, cx),
        "one\ntwo\nthree\n",
        "u 1 回で 1 つ前に戻る"
    );
}

/// カーソルの行に印がなければ、テキストを変えずに知らせる（誤りの色でない）
#[gpui_kit::test]
fn reverting_where_no_mark_is_tells_so(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    act(cx, RevertChange);
    assert_eq!(text(&view, cx), EDITED);
    assert_eq!(
        message(&view, cx),
        ("No change on the cursor line".to_string(), false)
    );
}

/// プレビューの間は、印の行でも戻さない（本文が隠れている）
#[gpui_kit::test]
fn reverting_does_nothing_in_a_preview(cx: &mut TestAppContext) {
    let host = host_with("/w/a.md", "# A\n\nX\n", Some("# A\n\nb\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.md", |_| {});
    cx.run_until_parked();
    assert_eq!(ranges(&view, cx), [5..7]);
    keys(cx, "G");
    act(cx, TogglePreview);
    act(cx, RevertChange);
    assert_eq!(text(&view, cx), "# A\n\nX\n");
    act(cx, TogglePreview);
    act(cx, RevertChange);
    assert_eq!(text(&view, cx), "# A\n\nb\n", "テキストに戻せば戻す");
}

/// 打った直後（計算し直す前）に戻しても、見えている印（編集に追従した範囲を行に広げたもの）を相手の行に戻す: 印の
/// 中で打った分ごと戻る。印の頭で行をつないだあとでも、つないだ行ごと相手の行になり、行は壊れない。Insert モードで
/// 打っている途中に戻すと、打った分と別の段になる（`u` 1 回で戻すだけを取り消す）
#[gpui_kit::test]
fn reverting_right_after_typing_restores_whole_lines(cx: &mut TestAppContext) {
    let (view, cx) = edited_outside_git(cx);
    keys(cx, "2GAyz<esc>");
    act(cx, RevertChange);
    assert_eq!(text(&view, cx), "1\n2\n3\n4\n6\n7\n8\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "1\nXyz\n3\n4\n6\n7\n8\n");
    wait_for_marks(cx);
    keys(cx, "ggJ");
    assert_eq!(text(&view, cx), "1 Xyz\n3\n4\n6\n7\n8\n");
    act(cx, RevertChange);
    assert_eq!(text(&view, cx), "2\n3\n4\n6\n7\n8\n");
    keys(cx, "u");
    wait_for_marks(cx);
    // 計算し直すと、つないだ行は保存済みの 1・2 行目を変えた 1 行になる
    keys(cx, "Aw");
    act(cx, RevertChange);
    assert_eq!(text(&view, cx), "1\n2\n3\n4\n6\n7\n8\n");
    keys(cx, "<esc>u");
    assert_eq!(text(&view, cx), "1 Xyzw\n3\n4\n6\n7\n8\n");
}

/// 戻したテキストは、比べる相手と 1 バイトも違わない: 改行で終わらないテキストの終わりで消した・足した所、頭で
/// 消した所、CRLF のファイル（本文は LF にそろえて比べる。保存すると元の CRLF で書き、ファイルも元と同じになる）。
/// カーソルは戻した行の頭（終わりで消した所なら、足した改行の後ろの行。足した行を消したなら、その上の行）
#[gpui_kit::test]
fn reverting_gives_the_base_byte_for_byte(cx: &mut TestAppContext) {
    for (name, file, edit, to_line, base, line) in [
        ("end-removed", "a\nb\nc", "Gdd", "G", "a\nb\nc", 3),
        ("end-added", "a\nb", "Goc<esc>", "G", "a\nb", 2),
        ("head-removed", "a\nb\nc\n", "ggdd", "gg", "a\nb\nc\n", 1),
        ("crlf", "a\r\nb\r\nc\r\n", "jrX", "2G", "a\nb\nc\n", 2),
        ("crlf-end-removed", "a\r\nb\r\nc", "Gdd", "G", "a\nb\nc", 3),
    ] {
        let path = format!("/w/{name}.txt");
        let host = host_with(&path, file, None);
        let (view, cx) = open_in(cx, &host, &path, |_| {});
        cx.run_until_parked();
        keys(cx, edit);
        wait_for_marks(cx);
        assert_eq!(ranges(&view, cx).len(), 1, "{name}");
        keys(cx, to_line);
        act(cx, RevertChange);
        assert_eq!(text(&view, cx), base, "{name}");
        assert_eq!(cursor_line(&view, cx), line, "{name}");
        save(&view, cx);
        assert_eq!(
            host.bytes(&path),
            Some(file.as_bytes().to_vec()),
            "{name}: 保存したファイル"
        );
    }
}

/// 配色を当て直し、その間に書いたログの行のうち `name` で始まるものを数える
fn count_while_applying(appearance: Appearance, name: &str, cx: &mut VisualTestContext) -> usize {
    let mut config = AppConfig::default();
    config.theme.appearance = appearance;
    let lines = capture_log(|| {
        cx.update(|window, cx| crate::theme::apply(&config, window, cx));
        cx.run_until_parked();
    });
    lines
        .iter()
        .filter(|line| line.text.starts_with(name))
        .count()
}

/// 印の色が変わったら、出している印を新しい色で 1 度だけ出し直す
#[gpui_kit::test]
fn a_new_theme_recolors_the_marks(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    let before = view.read_with(cx, |view, _| view.change_marks.colors());
    let computed = count_while_applying(Appearance::Dark, "change_marks.computed", cx);
    assert_eq!(computed, 1);
    let (after, theme) = view.read_with(cx, |view, cx| {
        let theme = cx.theme();
        (
            view.change_marks.colors(),
            [theme.success, theme.warning, theme.danger],
        )
    });
    assert_eq!(after, theme);
    assert_ne!(after, before);
    assert_eq!(ranges(&view, cx), NOW_MARKS);
}

/// 配色のグローバルが触られても、印の色が同じなら計算し直さない（同じ配色を当て直したとき。テストでタブを開く
/// たびに当て直すのと同じ）
#[gpui_kit::test]
fn the_same_theme_does_not_recompute(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", NOW, Some(HEAD));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.run_until_parked();
    let before = view.read_with(cx, |view, _| view.change_marks.colors());
    let restyled = count_while_applying(
        AppConfig::default().theme.appearance,
        "change_marks.handled Restyled",
        cx,
    );
    assert_eq!(restyled, 0);
    assert_eq!(
        view.read_with(cx, |view, _| view.change_marks.colors()),
        before
    );
    assert_eq!(ranges(&view, cx), NOW_MARKS);
}
