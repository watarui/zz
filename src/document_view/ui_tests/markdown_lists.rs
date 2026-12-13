//! Markdown のリスト: 言語が Markdown のタブで、Enter が項目を続け（印だけの項目では終え）、Tab と Shift-Tab が
//! 項目の字下げを変える。Vim の Insert モードと Vim を使わないときの両方で、本物のエディタコンポーネントで確かめる。
//! Vim の `o` `O` も項目を続ける（設定で切れる）。
//!
//! 行の置き換えの仕様は `zz_core::transform::lists`、Vim の経路（`.`・マクロ・回数）は Core のテスト。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{mode, open, selected, text, without_vim};
use crate::test_support::{keys, press, primary, summary};

/// 言語のメニューで `name` の言語にする
fn choose(view: &Entity<DocumentView>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current().by_name(name).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&language, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn insert_mode_enter_continues_and_ends_items(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "- cat\n", |_| {});
    keys(cx, "A<enter>dog<esc>");
    assert_eq!(text(&view, cx), "- cat\n- dog\n", "{}", summary(&view, cx));
    // 番号は 1 つ進め、チェックボックスは空にする
    let (view, cx) = open(cx, "a.md", "9. cat\n- [x] dog\n", |_| {});
    keys(cx, "A<enter>ten<esc>jA<enter>owl<esc>");
    assert_eq!(text(&view, cx), "9. cat\n10. ten\n- [x] dog\n- [ ] owl\n");
    // 印だけの項目でもう 1 度 Enter を押すと、字下げがあれば 1 段浅くし（親の字下げへ）、なければ印を消して項目を終える
    let (view, cx) = open(cx, "a.md", "1. cat\n   - kit\n", |_| {});
    keys(cx, "jA<enter><enter>dog<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n   - kit\n- dog\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "A<enter><enter>end<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n   - kit\n- dog\nend\n",
        "{}",
        summary(&view, cx)
    );
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `1.` `1.` と同じ番号が続いていれば、次の項目も同じ番号にする（Vim の Insert モードでも、Vim を使わないときも。
/// 最初の項目では下の兄弟を見る）
#[gpui_kit::test]
fn enter_repeats_the_number_of_items_numbered_alike(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "1. cat\n1. dog\n", |_| {});
    keys(cx, "jA<enter>owl<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n1. dog\n1. owl\n",
        "{}",
        summary(&view, cx)
    );
    let (view, cx) = open(cx, "a.md", "1. cat\n1. dog\n", without_vim);
    keys(cx, "<down><end><enter>owl");
    assert_eq!(
        text(&view, cx),
        "1. cat\n1. dog\n1. owl\n",
        "{}",
        summary(&view, cx)
    );
    // 最初の項目では、下の兄弟を見る
    let (view, cx) = open(cx, "a.md", "1. cat\n1. dog\n", |_| {});
    keys(cx, "A<enter>owl<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n1. owl\n1. dog\n",
        "{}",
        summary(&view, cx)
    );
    let (view, cx) = open(cx, "a.md", "1. cat\n1. dog\n", without_vim);
    keys(cx, "<end><enter>owl");
    assert_eq!(
        text(&view, cx),
        "1. cat\n1. owl\n1. dog\n",
        "{}",
        summary(&view, cx)
    );
}

/// 柵（```` ``` ````）で囲んだコードブロックの中では、項目に見える行でも Enter はふつうの改行（Vim の Insert
/// モードでも、Vim を使わないときも）
#[gpui_kit::test]
fn enter_in_a_fenced_code_block_does_not_continue_items(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "```\n- cat\n```\n", |_| {});
    keys(cx, "jA<enter>dog<esc>");
    assert_eq!(
        text(&view, cx),
        "```\n- cat\ndog\n```\n",
        "{}",
        summary(&view, cx)
    );
    let (view, cx) = open(cx, "a.md", "```\n- cat\n```\n", without_vim);
    keys(cx, "<down><end><enter>dog");
    assert_eq!(
        text(&view, cx),
        "```\n- cat\ndog\n```\n",
        "{}",
        summary(&view, cx)
    );
}

/// 何も打たずに抜けても印は残す。元に戻す 1 回で、続ける前に戻る
#[gpui_kit::test]
fn insert_mode_continuation_is_undone_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "- cat\n", |_| {});
    keys(cx, "A<enter><esc>");
    assert_eq!(text(&view, cx), "- cat\n- \n", "{}", summary(&view, cx));
    keys(cx, "u");
    assert_eq!(text(&view, cx), "- cat\n", "{}", summary(&view, cx));
}

/// Normal の `o` `O` も項目を続ける（`o` は次の番号、`O` は今の行の番号）。元に戻す 1 回で開く前に戻る。
/// 設定（`vim.open_list_items`）で切ると、Neovim と同じく字下げだけの行を開く
#[gpui_kit::test]
fn open_line_continues_items_unless_turned_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "1. cat\n", |_| {});
    keys(cx, "odog<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n2. dog\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "Oowl<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n2. owl\n2. dog\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "u");
    assert_eq!(
        text(&view, cx),
        "1. cat\n2. dog\n",
        "{}",
        summary(&view, cx)
    );
    let off = |config: &mut AppConfig| config.vim.open_list_items = false;
    let (view, cx) = open(cx, "a.md", "1. cat\n", off);
    keys(cx, "odog<esc>Oowl<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\nowl\ndog\n",
        "{}",
        summary(&view, cx)
    );
    // Insert モードの Enter は、切っても続ける
    keys(cx, "ggA<enter>eel<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n2. eel\nowl\ndog\n",
        "{}",
        summary(&view, cx)
    );
}

/// `o` が入れた印を Backspace で消してから打った入力を `.` で繰り返すと、印を消したところまで同じことをする
/// （印のない行。Backspace は Vim が受けて `.` に残す）
#[gpui_kit::test]
fn erasing_the_marker_after_open_line_is_repeated_by_dot(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "- cat\n- dog\n", |_| {});
    keys(cx, "o<backspace><backspace>owl<esc>j.");
    assert_eq!(
        text(&view, cx),
        "- cat\nowl\n- dog\nowl\n",
        "{}",
        summary(&view, cx)
    );
    // 入る前からあった字を消す Backspace も、繰り返す
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", |_| {});
    keys(cx, "A<backspace><backspace>x<esc>j.");
    assert_eq!(text(&view, cx), "abx\nefx\n", "{}", summary(&view, cx));
}

/// Tab は上の項目の中身の始まりまで下げ（`- ` の下は 2、`1. ` の下は 3）、Shift-Tab は親の字下げへ戻す。
/// 字下げの幅の設定（既定 4）にはよらない
#[gpui_kit::test]
fn insert_mode_tabs_shift_items(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "- cat\n", |_| {});
    keys(cx, "A<enter><tab>dog<esc>");
    assert_eq!(
        text(&view, cx),
        "- cat\n  - dog\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "A<s-tab><s-tab>!<esc>");
    assert_eq!(text(&view, cx), "- cat\n- dog!\n", "{}", summary(&view, cx));
    let (view, cx) = open(cx, "a.md", "1. cat\n- dog\n", |_| {});
    keys(cx, "jA<tab>!<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n   - dog!\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "A<s-tab>?<esc>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n- dog!?\n",
        "{}",
        summary(&view, cx)
    );
    // 項目でない行の Shift-Tab は、今までどおりエディタが字下げを戻す
    let (view, cx) = open(cx, "a.md", "        cat\n", |_| {});
    keys(cx, "A<s-tab><esc>");
    assert_eq!(text(&view, cx), "    cat\n", "{}", summary(&view, cx));
}

/// Vim を使わないときも同じ。置き換えは 1 つの編集で、元に戻す 1 回で戻る
#[gpui_kit::test]
fn without_vim_enter_and_tabs_work_on_items(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "1. cat\n", without_vim);
    keys(cx, "<end><enter>dog");
    assert_eq!(
        text(&view, cx),
        "1. cat\n2. dog\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "<tab>");
    assert_eq!(text(&view, cx), "1. cat\n   2. dog\n");
    assert_eq!(selected(&view, cx), 16..16);
    keys(cx, "<s-tab>");
    assert_eq!(text(&view, cx), "1. cat\n2. dog\n");
    assert_eq!(selected(&view, cx), 13..13);
    keys(cx, "<enter><enter>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n2. dog\n\n",
        "{}",
        summary(&view, cx)
    );
    // 印だけの項目を終えた行で Enter を押すと、ふつうの改行
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "1. cat\n2. dog\n\n\n");
    // 字下げのある印だけの項目で Enter を押すと、1 段浅くする
    let (view, cx) = open(cx, "a.md", "- cat\n", without_vim);
    keys(cx, "<end><enter><tab>");
    assert_eq!(text(&view, cx), "- cat\n  - \n", "{}", summary(&view, cx));
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "- cat\n- \n", "{}", summary(&view, cx));
    // 上の項目で行き先が決まる（`1. ` の下は 3。自分の印の幅の 2 ではない）
    let (view, cx) = open(cx, "a.md", "1. cat\n- dog\n", without_vim);
    keys(cx, "<down><end><tab>");
    assert_eq!(
        text(&view, cx),
        "1. cat\n   - dog\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "<s-tab>");
    assert_eq!(text(&view, cx), "1. cat\n- dog\n", "{}", summary(&view, cx));
    let (view, cx) = open(cx, "a.md", "- cat\n", without_vim);
    keys(cx, "<end><enter>");
    assert_eq!(text(&view, cx), "- cat\n- \n");
    press(cx, &primary("z"));
    assert_eq!(text(&view, cx), "- cat\n", "{}", summary(&view, cx));
}

/// 言語が Markdown でなければ、Enter と Tab は今までどおり。言語のメニューで Markdown にすれば続ける
#[gpui_kit::test]
fn other_languages_keep_the_plain_keys_until_markdown_is_chosen(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "- cat\n", |_| {});
    keys(cx, "A<enter>dog<esc>");
    assert_eq!(text(&view, cx), "- cat\ndog\n", "{}", summary(&view, cx));
    choose(&view, cx, "Markdown");
    keys(cx, "A<enter>owl<esc>");
    assert_eq!(
        text(&view, cx),
        "- cat\ndog\nowl\n",
        "項目でない行は続けない"
    );
    keys(cx, "ggA<enter>owl<esc>");
    assert_eq!(
        text(&view, cx),
        "- cat\n- owl\ndog\nowl\n",
        "{}",
        summary(&view, cx)
    );
    // Markdown でない言語に戻せば、続けない
    choose(&view, cx, "Plain Text");
    keys(cx, "ggA<enter>emu<esc>");
    assert_eq!(text(&view, cx), "- cat\nemu\n- owl\ndog\nowl\n");
    // Vim を使わないときも同じ
    let (view, cx) = open(cx, "a.txt", "- cat\n", without_vim);
    keys(cx, "<end><enter>dog");
    assert_eq!(text(&view, cx), "- cat\ndog\n", "{}", summary(&view, cx));
}
