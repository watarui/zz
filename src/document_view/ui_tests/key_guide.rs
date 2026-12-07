//! キーガイド: 続きのキーを待ったまま間が空いたときだけ、ステータスバーのすぐ上に帯で出る。
//! F1・`<Leader>?`・ステータスバーの右端の案内からは、基本のキーの一覧をすぐ出す。
//!
//! 待ちの種類と一覧の中身は `zz-core` のテストで確かめている。ここでは画面とのつなぎ込み
//! （間を待つタイマー・次のキーや Esc で消えること・出さない場面・描く場所・案内に出すキー）を確かめる。

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::command::CommandId;
use zz_core::config::ShortcutKey;
use zz_core::vim::keymap::VimKey;
use zz_core::vim::{KEY_GUIDE_DELAY, ModeKind};

use super::super::DocumentView;
use super::super::key_guide::BAND_ID;
use super::super::status_bar::{KEY_GUIDE_HINT_ID, MODE_BADGE_ID};
use super::{TABLE, act, keys, mode, open, table, text, without_vim};
use crate::actions::OpenFind;
use crate::test_support::render;

const TEXT: &str = "first line\nsecond \"quoted\" line\nthird line\n";

/// 時計を進める（タイマーが切れていれば、その先まで動かす）
fn wait(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

/// キーガイドが出るだけの間を空ける
fn pause(cx: &mut VisualTestContext) {
    wait(cx, KEY_GUIDE_DELAY + Duration::from_millis(1));
}

/// 出しているキーガイド（キーと説明）
fn hints(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<Vec<(String, &'static str)>> {
    view.read_with(cx, |view, cx| {
        view.shown_key_guide(cx).map(|hints| {
            let entries = hints.entries.iter();
            entries
                .map(|hint| (hint.keys.to_string(), hint.description))
                .collect()
        })
    })
}

/// キーガイドの 1 行（キーと説明）
fn row(keys: &str, description: &'static str) -> (String, &'static str) {
    (keys.to_string(), description)
}

/// 出しているキーガイドの、中身つきの行（キーと中身）
fn contents(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(char, String)> {
    view.read_with(cx, |view, cx| {
        let hints = view.shown_key_guide(cx);
        let contents = hints.into_iter().flat_map(|hints| hints.contents);
        contents.map(|row| (row.key, row.text)).collect()
    })
}

/// 帯を描いているか
fn drawn(cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|window, _| window.try_find(BAND_ID).is_some())
}

#[gpui_kit::test]
fn pausing_after_g_shows_the_keys_that_can_follow(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    keys(cx, "g");
    assert!(!drawn(cx), "打った直後は出さない");
    // 間が空く少し前までは出ない
    wait(cx, KEY_GUIDE_DELAY * 9 / 10);
    assert!(!drawn(cx));
    wait(cx, KEY_GUIDE_DELAY / 5);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(
        shown.contains(&row("g", "Go to the first line")),
        "{shown:?}"
    );
    assert!(shown.contains(&row("u", "Make lowercase")), "{shown:?}");
    assert!(drawn(cx));
}

#[gpui_kit::test]
fn typing_the_next_key_right_away_never_shows_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jg");
    wait(cx, KEY_GUIDE_DELAY / 2);
    keys(cx, "g");
    assert_eq!(super::text_cursor(&view, cx), 0);
    // 待ちが終わったあとは、いくら待っても出ない（掛けたタイマーは取り消されている）
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
}

#[gpui_kit::test]
fn the_next_key_hides_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jg");
    pause(cx);
    assert!(drawn(cx));
    keys(cx, "g");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(super::text_cursor(&view, cx), 0);
}

#[gpui_kit::test]
fn escape_hides_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "d");
    pause(cx);
    assert!(drawn(cx));
    keys(cx, "<esc>");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    pause(cx);
    assert!(!drawn(cx));
    assert_eq!(text(&view, cx), TEXT);
}

/// 待ちが続いても、キーを打つたびに間を数え直す（`d` のあとの回数、`d` のあとの `i`）
#[gpui_kit::test]
fn each_key_restarts_the_pause(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "d");
    wait(cx, KEY_GUIDE_DELAY / 2);
    keys(cx, "2");
    wait(cx, KEY_GUIDE_DELAY / 2 + Duration::from_millis(10));
    assert!(!drawn(cx), "`2` を打ってからは、まだ間が空いていない");
    pause(cx);
    let operator = hints(&view, cx).expect("the hints are shown");
    assert!(
        operator.contains(&row("d", "The whole line")),
        "{operator:?}"
    );
    // 待ちが変わったら、前のキーガイドを消して、間が空いてから次のキーガイドを出す
    keys(cx, "i");
    assert!(!drawn(cx));
    pause(cx);
    let objects = hints(&view, cx).expect("the hints are shown");
    assert!(objects.contains(&row("w", "Word")), "{objects:?}");
    assert!(
        !objects.contains(&row("d", "The whole line")),
        "{objects:?}"
    );
}

#[gpui_kit::test]
fn the_operator_hints_end_with_a_note(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "y");
    pause(cx);
    let note = view.read_with(cx, |view, cx| {
        view.shown_key_guide(cx).and_then(|hints| hints.note)
    });
    assert_eq!(note, Some("Any other motion or text object works too"));
}

#[gpui_kit::test]
fn the_hints_are_shown_in_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jwvi");
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(shown.contains(&row("\" ' `", "Quoted string")), "{shown:?}");
    keys(cx, "\"");
    assert!(!drawn(cx));
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    // 選んだだけ（待ちがない）なら出ない
    pause(cx);
    assert!(!drawn(cx));
}

#[gpui_kit::test]
fn nothing_is_shown_while_typing_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "ig");
    pause(cx);
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert!(text(&view, cx).starts_with("gfirst"));
}

#[gpui_kit::test]
fn nothing_is_shown_in_the_command_line_or_search(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    for prompt in ["/", ":"] {
        keys(cx, prompt);
        assert_eq!(mode(&view, cx), ModeKind::CommandLine);
        keys(cx, "g");
        pause(cx);
        assert_eq!(hints(&view, cx), None, "{prompt}");
        assert!(!drawn(cx), "{prompt}");
        keys(cx, "<esc>");
    }
}

/// 次の 1 文字なら何でもよい待ち（`f` `r`）と、回数だけのときはキーガイドに出すものがない
#[gpui_kit::test]
fn nothing_is_shown_when_any_character_can_follow(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    for prefix in ["f", "r", "3"] {
        keys(cx, prefix);
        pause(cx);
        assert_eq!(hints(&view, cx), None, "{prefix}");
        assert!(!drawn(cx), "{prefix}");
        keys(cx, "<esc>");
    }
}

#[gpui_kit::test]
fn the_setting_turns_the_hints_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config.vim.key_guide = false;
    });
    keys(cx, "g");
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    // キーはふつうに効く
    keys(cx, "jgg");
    assert_eq!(super::text_cursor(&view, cx), 0);
}

#[gpui_kit::test]
fn nothing_is_shown_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    keys(cx, "g");
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
}

/// 表表示では表のキーガイドを出す: `g` のあとは、表で受け付ける `gg` `gt` `gT` だけ（本文の Vim の `gu` などは出さない）。
/// 帯はステータスバーのすぐ上。次のキーで消える
#[gpui_kit::test]
fn pausing_after_g_in_the_table_view_shows_the_keys_the_table_takes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jg");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    assert_eq!(
        hints(&view, cx),
        Some(vec![
            row("g", "Go to the first line"),
            row("t", "Next tab"),
            row("T", "Previous tab"),
        ])
    );
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        let bottom = band.origin.y + band.size.height;
        assert!(
            (bottom - status_top).abs() <= gpui_kit::px(1.),
            "{band:?} {status_top:?}"
        );
    });
    keys(cx, "g");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(super::cursor(&view, cx), (0, 0));
    // オペレータのあとの `g` も、表で受け付けるものだけ
    keys(cx, "dg");
    pause(cx);
    assert_eq!(
        hints(&view, cx),
        Some(vec![row("g", "Go to the first line")])
    );
}

/// 表表示でも、オペレータ（`d` `y` `c`）のあとで間が空くとキーガイドを出す（表の読み替えから作ったもの）。
/// 次のキーはそのまま効き、帯は消える
#[gpui_kit::test]
fn pausing_after_an_operator_in_the_table_view_shows_what_it_applies_to(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jd");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert_eq!(shown.first(), Some(&row("d", "The whole row")), "{shown:?}");
    assert!(
        shown.contains(&row(
            "l w W e E",
            "The cell (with a count, more to the right)"
        )),
        "{shown:?}"
    );
    assert!(drawn(cx));
    keys(cx, "d");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
}

/// 表表示でも、カーソルのセルの行が帯にかかるとき（いちばん下の行にいる）は、帯を上の端に出す
#[gpui_kit::test]
fn the_band_moves_to_the_top_when_it_would_cover_the_cursor_row_of_the_table(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.csv", &super::big(300, 3), table);
    keys(cx, "G");
    render(cx);
    keys(cx, "d");
    pause(cx);
    // 出す場所は、描いて帯の高さが分かってから決まる
    render(cx);
    render(cx);
    assert_eq!(super::cursor(&view, cx), (299, 0));
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let cell = window.find(super::cell(299, 0)).bounds();
        assert!(band.bottom() <= cell.top(), "{band:?} {cell:?}");
        assert_eq!(band.size.width, window.viewport_size().width);
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        assert!(cell.bottom() <= status_top, "{cell:?} {status_top:?}");
    });
    assert!(hints(&view, cx).is_some());
}

/// フォーカスがほかへ移ったら（検索バーを開いた）消える
#[gpui_kit::test]
fn moving_the_focus_away_hides_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "g");
    pause(cx);
    assert!(drawn(cx));
    act(cx, OpenFind);
    assert!(!drawn(cx));
    assert_eq!(hints(&view, cx), None);
}

/// 帯はステータスバーのすぐ上に、ウインドウの幅いっぱいに重ねる（本文を動かさない）
#[gpui_kit::test]
fn the_band_sits_just_above_the_status_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    render(cx);
    let editor_before = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    keys(cx, "g");
    pause(cx);
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        let bottom = band.origin.y + band.size.height;
        assert!(
            (bottom - status_top).abs() <= gpui_kit::px(1.),
            "{band:?} {status_top:?}"
        );
        assert_eq!(band.origin.x, gpui_kit::px(0.));
        assert_eq!(band.size.width, window.viewport_size().width);
        assert!(band.size.height > gpui_kit::px(0.));
        assert!(band.origin.y > gpui_kit::px(0.), "{band:?}");
    });
    let editor_after = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    assert_eq!(
        editor_before, editor_after,
        "本文の見えている行は変わらない"
    );
}

/// カーソルの行が帯にかかるとき（画面のいちばん下の行にいる）は、帯を本文の上の端に出す（本文は動かさない）
#[gpui_kit::test]
fn the_band_moves_to_the_top_when_it_would_cover_the_cursor(cx: &mut TestAppContext) {
    let long = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &long, |_| {});
    keys(cx, "G");
    render(cx);
    // `G` はカーソルの下に余白を空けるので、ホイールで表示だけを戻したのと同じく、カーソルを動かさずに
    // 余白の分だけ上へスクロールして、カーソルの行を画面のいちばん下にする
    let margin = isize::try_from(super::super::editor::SCROLL_MARGIN).unwrap_or_default();
    view.update(cx, |view, cx| view.scroll_lines(-margin, cx));
    render(cx);
    let rows_before = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    keys(cx, "g");
    pause(cx);
    // 出す場所は、描いて帯の高さが分かってから決まる
    render(cx);
    render(cx);
    let caret = view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let cursor = state.cursor();
        state.range_to_bounds(&(cursor..cursor))
    });
    let caret = caret.expect("the cursor is laid out");
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        assert!(band.bottom() <= caret.top(), "{band:?} {caret:?}");
        assert_eq!(band.size.width, window.viewport_size().width);
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        assert!(caret.bottom() <= status_top, "{caret:?} {status_top:?}");
    });
    let rows_after = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    assert_eq!(rows_before, rows_after, "本文の見えている行は変わらない");
    assert!(hints(&view, cx).is_some());
}

/// 帯の中は段組み: 幅があれば横に並べ、狭ければ段を増やす（はみ出さない）
#[gpui_kit::test]
fn the_entries_flow_into_as_many_columns_as_fit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "g");
    pause(cx);
    let count = hints(&view, cx).expect("the hints are shown").len();
    let band = |cx: &mut VisualTestContext| {
        render(cx);
        cx.update(|window, _| {
            let band = window.find(BAND_ID).bounds();
            assert_eq!(band.size.width, window.viewport_size().width);
            band.size.height
        })
    };
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)));
    let wide = band(cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(800.)));
    let narrow = band(cx);
    assert!(wide < narrow, "{wide:?} {narrow:?}");
    // 広ければ 1 行に 1 つではない（1 つの高さは 16 px より大きい）
    assert!(count >= 12, "{count}");
    assert!(wide < gpui_kit::px(16. * 12.), "{wide:?}");
    // 狭くても、キーガイドは出たまま（待ちは変わっていない）
    assert_eq!(hints(&view, cx).map(|shown| shown.len()), Some(count));
}

/// レジスタの待ちでは、中身のあるレジスタを中身つきで出す（表はそのあとに残る）
#[gpui_kit::test]
fn pausing_after_a_quote_shows_the_registers_with_their_contents(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "\"");
    pause(cx);
    // ファイルの名前（`"%`。読むだけのレジスタ）はいつも出る
    let file = view.read_with(cx, |view, _| {
        view.path().map(|path| path.display().to_string())
    });
    let file = file.expect("a file");
    assert_eq!(
        contents(&view, cx),
        [('%', file.clone())],
        "何も入れていなければファイルの名前と表だけ"
    );
    assert!(drawn(cx));
    keys(cx, "ayy");
    assert_eq!(hints(&view, cx), None);
    keys(cx, "\"");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    let first = "first line↵".to_string();
    assert_eq!(
        contents(&view, cx),
        [('"', first.clone()), ('a', first), ('%', file)]
    );
    let table = hints(&view, cx).expect("the hints are shown");
    assert!(table.contains(&row("a-z", "Named register")), "{table:?}");
    assert!(drawn(cx));
    // 出ている行のキーを打てば、そのレジスタが選ばれる
    keys(cx, "ap");
    assert_eq!(text(&view, cx), format!("first line\n{TEXT}"));
}

/// 印の待ちでは、置いてある印を行番号とその行の先頭つきで出す（今のテキストから読む）
#[gpui_kit::test]
fn pausing_after_an_apostrophe_shows_the_marks_with_their_lines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jmagg'");
    pause(cx);
    assert_eq!(
        contents(&view, cx),
        [
            ('\'', "2: second \"quoted\" line".to_string()),
            ('a', "2: second \"quoted\" line".to_string()),
        ]
    );
    assert!(drawn(cx));
    keys(cx, "a");
    assert_eq!(super::text_cursor(&view, cx), "first line\n".len());
    // 行を書き換えたら、出るのは書き換えたあとの行
    keys(cx, "ggxj0Dix<esc>`");
    pause(cx);
    let shown = contents(&view, cx);
    assert!(shown.contains(&('a', "2: x".to_string())), "{shown:?}");
}

/// マクロの待ちでは、記録したマクロを打ったキーの並びで出す
#[gpui_kit::test]
fn pausing_after_an_at_sign_shows_the_recorded_macros(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "qaxjq@");
    pause(cx);
    assert_eq!(contents(&view, cx), [('a', "xj".to_string())]);
    assert!(drawn(cx));
}

// MARK: 基本のキーの一覧（F1・`<Leader>?`）

/// 出している基本のキーの一覧の段（見出しと、キーの並び）。一覧を出していなければ `None`
fn overview(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<Vec<(&'static str, Vec<String>)>> {
    view.read_with(cx, |view, cx| {
        let guide = view.shown_key_guide(cx)?;
        let sections = guide.sections.iter().map(|section| {
            let keys = section.entries.iter().map(|entry| entry.keys.to_string());
            (section.title, keys.collect())
        });
        Some(sections.collect::<Vec<_>>()).filter(|sections| !sections.is_empty())
    })
}

/// 段の見出しの並び
fn titles(sections: &[(&'static str, Vec<String>)]) -> Vec<&'static str> {
    sections.iter().map(|(title, _)| *title).collect()
}

/// 見出しの段のキーの並び
fn section_keys(sections: &[(&'static str, Vec<String>)], title: &str) -> Vec<String> {
    sections
        .iter()
        .find(|(shown, _)| *shown == title)
        .map_or_default(|(_, keys)| keys.clone())
}

/// F1 で、間を空けずに基本のキーの一覧を出す（見出しつきの段。`<Leader>` の段は設定のキー）。もう一度 F1 で閉じる。
/// テキストは変わらない
#[gpui_kit::test]
fn f1_opens_the_overview_right_away_and_f1_closes_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1>");
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(
        titles(&sections),
        [
            "Move",
            "Edit",
            "Select and search",
            "<Leader> (app commands)"
        ]
    );
    assert!(
        section_keys(&sections, "Move").contains(&"h j k l".to_string()),
        "{sections:?}"
    );
    let leader = section_keys(&sections, "<Leader> (app commands)");
    assert!(leader.contains(&"Space ?".to_string()), "{leader:?}");
    assert!(drawn(cx), "間を空けずに出す");
    // 時間がたっても出たまま
    pause(cx);
    assert!(drawn(cx));
    keys(cx, "<f1>");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(text(&view, cx), TEXT);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `<Leader>?` でも開く（`?` は後ろ向きの検索のまま。`<Leader>` のあとだけ一覧になる）
#[gpui_kit::test]
fn leader_and_question_mark_open_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert!(drawn(cx));
    keys(cx, "<esc>?");
    assert_eq!(mode(&view, cx), ModeKind::CommandLine, "`?` だけなら検索");
    assert_eq!(overview(&view, cx), None);
}

/// 一覧を出している間の `<Leader>?` は閉じる（`<Leader>` のキーで閉じたあと、`?` で開き直さない。macOS の
/// ステータスバーの案内 `Space ?` で開いた一覧を、同じキーで閉じられる）。F1 で開いた一覧も同じ。閉じたあとの
/// `<Leader>?` はまた開く
#[gpui_kit::test]
fn leader_and_question_mark_close_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    keys(cx, " ?");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some(), "閉じたあとはまた開く");
    keys(cx, "<f1><f1> ?");
    assert_eq!(overview(&view, cx), None);
    assert_eq!(text(&view, cx), TEXT);
}

/// `<Leader>` と、一覧を開くキーを設定で変えていても、一覧を出している間にそのキーで閉じる
#[gpui_kit::test]
fn the_leader_keys_of_the_settings_also_close_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config.vim.leader = Some(VimKey::Char(','));
        config.keys.leader.insert('?', None);
        config
            .keys
            .leader
            .insert('h', Some(CommandId::ToggleKeyGuide));
    });
    keys(cx, ",h");
    assert!(overview(&view, cx).is_some());
    keys(cx, ",h");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

/// 一覧を出している間に `<Leader>` のあとほかのキーを打てば、今までどおり閉じてそのコマンドが走る（`<Leader>/` で
/// 検索バーが開く）。割り当てのないキーで終えても閉じ、そのあとの `<Leader>?` は一覧を開く
#[gpui_kit::test]
fn other_keys_after_the_leader_close_the_overview_and_run(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1> x");
    assert_eq!(overview(&view, cx), None);
    assert_eq!(
        text(&view, cx),
        TEXT,
        "割り当てのないキーは打ちかけごと捨てる"
    );
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    keys(cx, " /");
    assert_eq!(overview(&view, cx), None);
    let state = view.read_with(cx, |view, _| view.find.machine().state());
    assert_eq!(state, BarState::Open);
}

/// Esc は一覧を閉じるだけ（Visual のまま）。ほかのキーは、閉じてからそのまま効く
#[gpui_kit::test]
fn escape_only_closes_the_overview_and_other_keys_still_work(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "v<f1>");
    assert!(overview(&view, cx).is_some());
    keys(cx, "<esc>");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(mode(&view, cx), ModeKind::Visual, "Esc は一覧を閉じるだけ");
    keys(cx, "<esc><f1>j");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(
        super::text_cursor(&view, cx),
        "first line\n".len(),
        "j は効く"
    );
    // 続きのキーを待つキーなら、待ちのキーガイドがいつもどおり出る
    keys(cx, "<f1>g");
    assert_eq!(overview(&view, cx), None);
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(
        shown.contains(&row("g", "Go to the first line")),
        "{shown:?}"
    );
}

/// 表表示では、表で効くキーの一覧を出す。ほかのキーは閉じてから表で効く
#[gpui_kit::test]
fn the_overview_in_the_table_view_lists_the_table_keys(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<f1>");
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(
        section_keys(&sections, "Select and search"),
        ["v V", "/", "n N", ":"]
    );
    assert!(drawn(cx));
    keys(cx, "j");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(super::cursor(&view, cx), (1, 0));
}

/// 表表示でも、一覧を出している間の `<Leader>?` は閉じる
#[gpui_kit::test]
fn leader_and_question_mark_close_the_overview_in_the_table_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    keys(cx, " ?");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

/// 設定でキーガイドを切っていても、F1 の一覧は出す（開くと頼まれたもの）
#[gpui_kit::test]
fn the_overview_opens_even_with_the_key_guide_setting_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config.vim.key_guide = false;
    });
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    assert!(drawn(cx));
}

/// Vim を使っていなければ開かない
#[gpui_kit::test]
fn the_overview_needs_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    keys(cx, "<f1>");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

/// フォーカスがほかへ移ったら（検索バーを開いた）閉じる
#[gpui_kit::test]
fn moving_the_focus_away_closes_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1>");
    assert!(drawn(cx));
    act(cx, OpenFind);
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

// MARK: ステータスバーの案内

/// ステータスバーの右端の案内に出しているキー（案内を描いていなければ `None`）
fn hint(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    render(cx);
    let drawn = cx.update(|window, _| window.try_find(KEY_GUIDE_HINT_ID).is_some());
    let keys = cx.update(|window, cx| view.read(cx).key_guide_hint(window));
    assert_eq!(drawn, keys.is_some(), "描くのはキーがあるときだけ");
    keys
}

/// ステータスバーの右端の案内を押す（押したあとの後回しの処理も済ませる）
fn click_hint(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(KEY_GUIDE_HINT_ID, cx));
    cx.run_until_parked();
}

/// 右端の案内は、Linux は F1、macOS は `Space ?`（Mac の F1 は fn が要る）。押しても一覧を開き、もう一度押すと閉じる
#[gpui_kit::test]
fn the_status_bar_shows_the_key_and_a_click_opens_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let expected = if cfg!(target_os = "macos") {
        "Space ?"
    } else {
        "F1"
    };
    assert_eq!(hint(&view, cx).as_deref(), Some(expected));
    click_hint(cx);
    assert!(overview(&view, cx).is_some());
    assert!(drawn(cx));
    click_hint(cx);
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    // 押したあとも本文のキーが効く
    keys(cx, "j");
    assert_eq!(super::text_cursor(&view, cx), "first line\n".len());
}

/// 割り当てを変えたら、変えたキーを出す（F1 を外すと `<Leader>` のキー。`<Leader>` も変えたらそのキー）
#[gpui_kit::test]
fn the_status_bar_shows_the_leader_of_the_settings_without_f1(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, Vec::new());
        config.vim.leader = Some(VimKey::Char(','));
    });
    assert_eq!(hint(&view, cx).as_deref(), Some(", ?"));
}

/// `<Leader>` から外して F1 を F2 にすると、F2 を出す
#[gpui_kit::test]
fn the_status_bar_shows_the_shortcut_of_the_settings(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        let f2 = ShortcutKey::parse("f2").expect("a key");
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, vec![f2]);
        config.keys.leader.insert('?', None);
    });
    assert_eq!(hint(&view, cx).as_deref(), Some("F2"));
}

/// 開くキーがなければ、案内を出さない
#[gpui_kit::test]
fn the_status_bar_hint_needs_a_key(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, Vec::new());
        config.keys.leader.insert('?', None);
    });
    assert_eq!(hint(&view, cx), None);
}

/// Vim を使っていなければ出さない（一覧は Vim のキーの一覧なので）
#[gpui_kit::test]
fn the_status_bar_hint_needs_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    assert_eq!(hint(&view, cx), None);
}
