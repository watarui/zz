//! ラベルジャンプ（`gs`）の状態機械: ラベルで跳ぶ・やめる・Backspace・Enter・Visual・数・ジャンプリスト・マクロ・
//! 見えている所が分からないとき・途中で変わったとき・設定で切ったとき。
//!
//! Neovim の `gs` は数の秒だけ待つキーで、この跳ぶ動きは Neovim の本体にないので、Neovim とは比べない。
//! 候補とラベルの決まりそのものは `vim/label_jump.rs` の単体テストと proptest が見る。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "見えている所（範囲の並び）が 1 つだけの例を書く"
)]

use proptest::prelude::*;

use super::Harness;
use crate::key::{Key, Modifier};
use crate::text::TextSource;
use crate::vim::keymap::{self, Lead, Place};
use crate::vim::state::Mode;
use crate::vim::{Event, Label, ModeKind, Settings, VisibleLines, Waiting};

/// 全部が見えている画面で始める
fn on_screen(marked: &str) -> Harness {
    let mut harness = Harness::new(marked);
    show_everything(&mut harness);
    harness
}

fn show_everything(harness: &mut Harness) {
    let last = harness.text.line_count() - 1;
    harness.viewport.visible_lines = Some(VisibleLines::uniform(0..=last));
    harness.viewport.visible_text = Some(vec![0..harness.text.len()]);
}

/// 今の候補を「頭のオフセットとラベル」で並べる（ラベルがなければ `-`。2 文字のラベルは `+`: 1 文字のラベルだけの例に使う）
fn labels(harness: &Harness) -> Vec<(usize, char)> {
    harness
        .vim
        .label_jump_targets()
        .iter()
        .map(|target| {
            let label = match target.label {
                Some(Label::One(label)) => label,
                Some(Label::Two(..)) => '+',
                None => '-',
            };
            (target.range.start, label)
        })
        .collect()
}

/// 今の候補を「頭のオフセットと、あと打つラベルを書いた字」で並べる（ラベルがなければ空）
fn written(harness: &Harness) -> Vec<(usize, String)> {
    harness
        .vim
        .label_jump_targets()
        .iter()
        .map(|target| {
            let label = target
                .label
                .map_or_else(String::new, |label| label.to_string());
            (target.range.start, label)
        })
        .collect()
}

/// 「x」の候補が 30 個（0 から 2 バイトおき）。続く空白はラベルでないので使える字は 26 で、近い 25 個に m を除く
/// 1 文字のラベル、遠い 5 個（50・52・54・56・58）に m で始まる 2 文字のラベル
fn many() -> String {
    format!("|{}", "x ".repeat(30))
}

/// 遠い 5 個に付く 2 文字のラベル（頭は m）
fn far() -> Vec<(usize, String)> {
    ["ma", "ms", "md", "mf", "mg"]
        .iter()
        .enumerate()
        .map(|(index, label)| (50 + 2 * index, (*label).to_string()))
        .collect()
}

#[test]
fn two_letter_labels_narrow_by_their_head_and_jump_by_the_second() {
    let mut vim = on_screen(&many());
    vim.keys("gsx");
    let all = written(&vim);
    assert_eq!(all.len(), 30);
    assert_eq!(all[0], (0, "a".to_string()));
    assert_eq!(all[25..], far()[..]);
    // 頭を打つと、その頭の候補だけが残り、ラベルは 2 文字目
    vim.keys("m");
    assert_eq!(vim.vim.pending_keys(), "gsxm");
    assert_eq!(
        labels(&vim),
        [(50, 'a'), (52, 's'), (54, 'd'), (56, 'f'), (58, 'g')]
    );
    assert!(!vim.vim.ended_command());
    vim.keys("d");
    assert_eq!(vim.selection, 54..54);
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.vim.pending_keys(), "");
    assert!(vim.vim.ended_command());
    // 跳ぶ前の位置へ戻れる
    vim.keys("``");
    assert_eq!(vim.selection, 0..0);
}

/// 頭のあとに 2 文字目でない字を打つと、受け取らずに見つからないと知らせる（頭も打った並びもそのまま）。
/// Backspace は頭だけを消し、Esc はやめる
#[test]
fn after_a_head_a_wrong_key_is_refused_and_backspace_drops_the_head() {
    let mut vim = on_screen(&many());
    vim.keys("gsxm");
    vim.keys("z");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("E486: Pattern not found: xmz")
    );
    assert_eq!(vim.vim.pending_keys(), "gsxm");
    assert_eq!(labels(&vim).len(), 5);
    assert_eq!(vim.selection, 0..0);
    vim.keys("<BS>");
    assert_eq!(vim.vim.pending_keys(), "gsx");
    assert_eq!(written(&vim)[25..], far()[..]);
    // 1 文字のラベルはそのまま跳ぶ
    vim.keys("s");
    assert_eq!(vim.selection, 2..2);
    vim.keys("gsxm<Esc>");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.selection, 2..2);
}

/// 頭を打ったあとの Enter は、残った候補のうちカーソルにいちばん近いものへ
#[test]
fn enter_after_a_head_goes_to_the_nearest_remaining_target() {
    let mut vim = on_screen(&many());
    vim.keys("gsxm<CR>");
    assert_eq!(vim.selection, 50..50);
}

#[test]
fn two_letter_labels_work_in_visual_mode() {
    for (keys, kind) in [
        ("v", ModeKind::Visual),
        ("V", ModeKind::VisualLine),
        ("<C-v>", ModeKind::VisualBlock),
    ] {
        let mut vim = on_screen(&many());
        vim.keys(keys);
        vim.keys("gsxmf");
        assert_eq!(vim.mode(), kind, "{keys}");
        assert_eq!(vim.vim.visual_head(), Some(56), "{keys}");
    }
}

/// 「b」の候補は 4（s）・8（d）・12（f）。続く「a」はラベルにしない。「ba」にしてもラベルは同じ（続く r と z もラベルでない）
const TEXT: &str = "|foo bar\nbaz bar";

#[test]
fn typing_a_label_jumps_to_the_start_of_its_target() {
    let mut vim = on_screen(TEXT);
    vim.keys("gs");
    assert_eq!(vim.vim.pending_keys(), "gs");
    assert_eq!(labels(&vim), []);
    vim.keys("ba");
    assert_eq!(vim.vim.pending_keys(), "gsba");
    assert_eq!(labels(&vim), [(4, 's'), (8, 'd'), (12, 'f')]);
    assert!(!vim.vim.ended_command());
    vim.keys("d");
    assert_eq!(vim.marked(), "foo bar\n|baz bar");
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.vim.pending_keys(), "");
    assert!(vim.vim.ended_command());
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn escape_stops_without_moving_or_remembering_a_jump() {
    for stop in ["<Esc>", "<C-[>", "<C-c>"] {
        let mut vim = on_screen(TEXT);
        vim.keys("gsba");
        let jumps = (vim.vim.memory.jumps.clone(), vim.vim.memory.marks.clone());
        vim.keys(stop);
        assert_eq!(vim.marked(), TEXT, "{stop}");
        assert_eq!(labels(&vim), [], "{stop}");
        assert_eq!(vim.vim.pending_keys(), "", "{stop}");
        assert_eq!(
            (vim.vim.memory.jumps.clone(), vim.vim.memory.marks.clone()),
            jumps,
            "{stop}"
        );
        // 次のキーはふつうの Normal のキー
        vim.keys("w");
        assert_eq!(vim.marked(), "foo |bar\nbaz bar", "{stop}");
    }
}

/// 空白・矢印・Tab・Vim の Ctrl のキーでもやめる（キーそのものは効かない）
#[test]
fn other_keys_stop_and_are_dropped() {
    for key in ["<Right>", "<Tab>", "<C-d>", "<S-Right>", "é"] {
        let mut vim = on_screen(TEXT);
        vim.keys("gsb");
        vim.keys(key);
        assert!(vim.last_handled, "{key}");
        assert_eq!(vim.marked(), TEXT, "{key}");
        assert_eq!(labels(&vim), [], "{key}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{key}");
    }
}

/// 空白も探す文字（`foo b` を探せる。ラベルは英字だけなので空白とはぶつからない）
#[test]
fn a_space_is_typed_like_other_characters() {
    let mut vim = on_screen("|foo bar\nfoo baz\nfoox");
    vim.keys("gsfoo ");
    assert_eq!(vim.vim.pending_keys(), "gsfoo ");
    // 「foox」は合わない。続く「b」はラベルにしない
    assert_eq!(labels(&vim), [(0, 'a'), (8, 's')]);
    // 「foo b」にすると続く「a」がラベルにできなくなるので、0 のラベルは配り直す
    vim.keys("b");
    assert_eq!(labels(&vim), [(0, 'd'), (8, 's')]);
    vim.keys("s");
    assert_eq!(vim.marked(), "foo bar\n|foo baz\nfoox");
}

/// 合う所がなくなる空白は受け取らず、跳ぶ途中のまま。続けて打った文字も、ふつうのコマンドとしては走らない
/// （`gsbar b` の `b` で 1 語戻らない）
#[test]
fn a_space_that_leaves_no_target_keeps_the_jump() {
    let mut vim = on_screen("foo |bar");
    vim.keys("gsbar ");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("E486: Pattern not found: bar ")
    );
    assert_eq!(vim.vim.pending_keys(), "gsbar");
    vim.keys("b");
    assert_eq!(vim.vim.pending_keys(), "gsbar");
    assert_eq!(vim.marked(), "foo |bar");
    vim.keys("<Esc>");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.marked(), "foo |bar");
}

/// アプリのショートカット（Cmd と、Vim が使わない Ctrl のキー）は受け取らず、跳ぶ途中のまま
#[test]
fn app_shortcuts_pass_through_and_keep_the_jump() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsba");
    vim.press((Key::Char('s'), Modifier::Primary), 10);
    assert!(!vim.last_handled);
    vim.press((Key::Char('s'), Modifier::Control), 10);
    assert!(!vim.last_handled);
    assert_eq!(vim.vim.pending_keys(), "gsba");
    vim.keys("f");
    assert_eq!(vim.marked(), "foo bar\nbaz |bar");
}

#[test]
fn backspace_removes_a_character_and_stops_when_nothing_is_left() {
    let mut vim = on_screen(TEXT);
    // `z` はラベルでない（続く文字）ので足す。候補が 1 つになっても自動では跳ばない
    vim.keys("gsbaz");
    assert_eq!(labels(&vim), [(8, 'd')]);
    assert_eq!(vim.marked(), TEXT);
    // 消すと、1 つ前の候補とラベルに戻る（打つ前に見ていたラベルのまま）
    vim.keys("<BS>");
    assert_eq!(vim.vim.pending_keys(), "gsba");
    assert_eq!(labels(&vim), [(4, 's'), (8, 'd'), (12, 'f')]);
    vim.keys("<BS>");
    assert_eq!(vim.vim.pending_keys(), "gsb");
    vim.keys("<BS>");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.marked(), TEXT);
    // `gs` だけでの Backspace もやめる。どちらも `h` にはならない
    vim.keys("w");
    vim.keys("gs<BS>");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
}

#[test]
fn enter_jumps_to_the_nearest_target() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsba<CR>");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
    // 候補がまだなければ（何も打っていない）何もしない
    vim.keys("gs<CR>");
    assert_eq!(vim.vim.pending_keys(), "gs");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
}

/// 候補がなくなる文字は受け取らず、見つからないと知らせる（失敗。マクロはそこで止まる）。打った並びは変えない
#[test]
fn a_character_that_leaves_no_target_is_refused() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsbax");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("E486: Pattern not found: bax")
    );
    assert!(vim.vim.failed());
    assert_eq!(vim.vim.pending_keys(), "gsba");
    assert_eq!(labels(&vim), [(4, 's'), (8, 'd'), (12, 'f')]);
    assert_eq!(vim.marked(), TEXT);
}

/// 小文字だけなら大文字・小文字を区別せず、大文字を混ぜたら区別する（`/` と同じ）
#[test]
fn case_is_ignored_unless_a_capital_is_typed() {
    let mut vim = on_screen("|Foo foo");
    vim.keys("gsf");
    assert_eq!(labels(&vim), [(0, 'a'), (4, 's')]);
    vim.keys("<Esc>gsF");
    assert_eq!(labels(&vim), [(0, 'a')]);
}

/// 記号も数字も打った文字として探す。`.` は繰り返しにならず、跳んだあとの `.` は前の変更を繰り返す
#[test]
fn symbols_are_searched_and_dot_is_not_a_repeat() {
    let mut vim = on_screen("|xa.b a.c");
    vim.keys("x");
    assert_eq!(vim.marked(), "|a.b a.c");
    vim.keys("gs.");
    assert_eq!(vim.marked(), "|a.b a.c");
    assert_eq!(labels(&vim), [(1, 'a'), (5, 's')]);
    vim.keys("s.");
    assert_eq!(vim.marked(), "a.b a|c");
}

/// 数は使わない（捨てる）。レジスタの名前も捨てる
#[test]
fn a_count_is_dropped() {
    let mut vim = on_screen(TEXT);
    vim.keys("3gs");
    assert_eq!(vim.vim.pending_keys(), "gs");
    vim.keys("bad");
    assert_eq!(vim.marked(), "foo bar\n|baz bar");
    vim.keys("x");
    assert_eq!(vim.marked(), "foo bar\n|az bar");
    // 「ba」の候補は、カーソルの行の 11（s）と上の行の 4（d）
    vim.keys("\"agsbas");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.marked(), "foo bar\naz |bar");
}

/// 跳ぶ前の位置をジャンプリストと `''` に覚える（同じ行の中でも）
#[test]
fn the_place_before_a_jump_is_remembered() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsbad<C-o>");
    assert_eq!(vim.marked(), TEXT);
    vim.keys("<C-i>");
    assert_eq!(vim.marked(), "foo bar\n|baz bar");
    let mut vim = on_screen(TEXT);
    vim.keys("gsbad''");
    assert_eq!(vim.marked(), TEXT);
    let mut vim = on_screen(TEXT);
    vim.keys("gsbas``");
    assert_eq!(vim.marked(), TEXT);
}

/// Visual モードでは選択の動く側の端が跳び、選択が伸びる（文字・行・矩形）。Esc は跳ぶのをやめるだけで、
/// Visual モードのまま
#[test]
fn in_visual_mode_the_moving_end_jumps() {
    for (keys, kind) in [
        ("v", ModeKind::Visual),
        ("V", ModeKind::VisualLine),
        ("<C-v>", ModeKind::VisualBlock),
    ] {
        let mut vim = on_screen("f|oo bar\nbaz bar");
        vim.keys(keys);
        vim.keys("gsba<Esc>");
        assert_eq!(vim.mode(), kind, "{keys}");
        assert_eq!(vim.vim.visual_head(), Some(1), "{keys}");
        vim.keys("gsbaf");
        assert_eq!(vim.mode(), kind, "{keys}");
        assert_eq!(vim.vim.visual_head(), Some(12), "{keys}");
        let anchor = match vim.vim.mode {
            Mode::Visual(visual) => Some(visual.anchor),
            _ => None,
        };
        assert_eq!(anchor, Some(1), "{keys}");
        // 抜けたあとの `Ctrl-O` で跳ぶ前の位置へ
        vim.keys("<Esc><C-o>");
        assert_eq!(vim.marked(), "f|oo bar\nbaz bar", "{keys}");
    }
}

/// オペレータのあとでは効かない: `dgs` は打ちかけを捨てるだけ（続く文字はふつうのキー）
#[test]
fn after_an_operator_it_drops_the_command() {
    let mut vim = on_screen(TEXT);
    vim.keys("dgs");
    assert!(vim.vim.pending.is_idle());
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.marked(), TEXT);
    assert_eq!(vim.messages, Vec::<String>::new());
    vim.keys("w");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
}

/// Insert モードの `Ctrl-O` のあとでは何もしない（跳ぶ途中のまま Insert モードへ戻らない）
#[test]
fn after_ctrl_o_in_insert_mode_it_does_nothing() {
    let mut vim = on_screen(TEXT);
    vim.keys("i<C-o>gs");
    assert_eq!(vim.mode(), ModeKind::Insert);
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(labels(&vim), []);
}

/// 見えている行が分からない（描く前）なら、知らせて何もしない（失敗ではない）
#[test]
fn without_the_screen_it_tells_and_does_nothing() {
    let mut vim = Harness::new(TEXT);
    vim.keys("gs");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("The screen is not drawn yet, so gs does nothing")
    );
    assert!(!vim.vim.failed());
    assert_eq!(vim.vim.pending_keys(), "");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
}

/// 見えている所だけを探す（折り返した行の途中までしか見えていなければ、見えている所にすぐ後ろの文字まで収まる一致だけ）
#[test]
fn only_what_is_visible_is_searched() {
    let mut vim = on_screen("|bar\nbar\nbar\nbar");
    vim.viewport.visible_text = Some(vec![4..12]);
    vim.keys("gsb");
    // 続く「a」はラベルにしない
    assert_eq!(labels(&vim), [(4, 's'), (8, 'd')]);
    let mut vim = on_screen("|ab ab ab ab");
    vim.viewport.visible_text = Some(vec![1..10]);
    vim.keys("gsa");
    // 末尾の「a」は、ラベルを重ねるすぐ後ろの「b」が見えていないので外す
    assert_eq!(labels(&vim), [(3, 'a'), (6, 's')]);
    // 「ab」でも、末尾の一致は「b」が見えていないので外す
    vim.keys("b");
    assert_eq!(labels(&vim), [(3, 'a'), (6, 's')]);
}

/// 跳ぶ途中に見えている所が変わったら（ホイール・ウインドウの大きさ・折り返し）、次のキーでやめて知らせる。
/// キーは効かない（ラベルは前に見えていた所に配ったもので、ラベルの字が見えていない候補へ跳ばないように）
#[test]
fn the_view_moving_stops_the_jump_at_the_next_key() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsb");
    assert_eq!(labels(&vim), [(4, 's'), (8, 'd'), (12, 'f')]);
    vim.viewport.visible_text = Some(vec![8..15]);
    vim.keys("s");
    assert_eq!(vim.marked(), TEXT);
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("The view moved, so gs stopped (type gs again)")
    );
    // 打ち直せば、新しく見えている所でラベルを配る（続く「a」はラベルにしない）
    vim.keys("gsb");
    assert_eq!(labels(&vim), [(8, 's'), (12, 'd')]);
    // 見えている所が分からなくなっても同じ
    vim.viewport.visible_text = None;
    vim.keys("a");
    assert_eq!(vim.marked(), TEXT);
    assert_eq!(labels(&vim), []);
}

/// マウスで選択を変えた・ファイルを読み直した・Vim を入れ直した・Shell がやめさせたら、やめる
#[test]
fn outside_changes_stop_the_jump() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsba");
    vim.selection = 2..2;
    vim.handle(Event::SelectionChanged);
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.vim.pending_keys(), "");
    let mut vim = on_screen(TEXT);
    vim.keys("gsba");
    vim.vim.text_reloaded();
    assert_eq!(labels(&vim), []);
    let mut vim = on_screen(TEXT);
    vim.keys("gsba");
    vim.handle(Event::Activated);
    assert_eq!(labels(&vim), []);
    let mut vim = on_screen(TEXT);
    vim.keys("vgsba");
    vim.drop_visual();
    assert_eq!(labels(&vim), []);
    // Shell がやめさせる（選択の動かないテキストの変更・タブがフォーカスを失った）。カーソルも選択もそのまま
    let mut vim = on_screen(TEXT);
    vim.keys("vgsba");
    vim.vim.stop_label_jump();
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.mode(), ModeKind::Visual);
    vim.keys("l");
    assert_eq!(vim.vim.visual_head(), Some(1));
}

/// マクロは打ったキーをそのまま記録し、再生ではそのときの画面とカーソルでラベルを決めて跳ぶ
#[test]
fn a_macro_replays_the_typed_keys() {
    let mut vim = on_screen("|ab ab\nab ab");
    // カーソルから近い順: 0（カーソルの上）・3・6・9。ラベルは a s d f
    vim.keys("qagsasq");
    assert_eq!(vim.marked(), "ab |ab\nab ab");
    // 同じ所から再生すれば同じ所へ
    vim.keys("0@a");
    assert_eq!(vim.marked(), "ab |ab\nab ab");
    // 別の所から再生すると、そこから近い順に配ったラベルで跳ぶ（3 からは 0 が「s」）
    vim.keys("@a");
    assert_eq!(vim.marked(), "|ab ab\nab ab");
}

/// マクロの再生が跳ぶ途中で止まったら（探す文字がない）、跳ぶ途中を残さない。次のキーはふつうのキー。
/// Visual Line の行ごとの再生でも同じ
#[test]
fn a_macro_stopped_while_jumping_leaves_no_jump() {
    let mut vim = on_screen(TEXT);
    // 「x」はないので断られる（記録は続く）。Esc でやめて記録を終える
    vim.keys("qagsx<Esc>q");
    vim.keys("@a");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(labels(&vim), []);
    vim.keys("j");
    assert_eq!(vim.marked(), "foo bar\n|baz bar");
    vim.keys("Vk@a");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(labels(&vim), []);
    vim.keys("k");
    assert_eq!(vim.marked(), "|foo bar\nbaz bar");
}

/// 描く前（見えている行が分からない）にマクロを再生したら、`gs` で失敗にして止める。続く文字をふつうのキーとして
/// 走らせない（`b` で戻って `a` で入力を始め、ラベルの `d` を打ち込んでしまう）
#[test]
fn a_macro_stops_at_gs_without_the_screen() {
    let mut vim = on_screen(TEXT);
    vim.keys("qagsbadq");
    assert_eq!(vim.marked(), "foo bar\n|baz bar");
    vim.keys("ggw");
    vim.viewport.visible_text = None;
    vim.keys("@a");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("The screen is not drawn yet, so gs does nothing")
    );
}

/// 設定で切ると、表に `gs` の行がない: 打ちかけを捨てるだけで、知らせず、キーガイドにも出ない
#[test]
fn turned_off_in_settings_gs_does_nothing() {
    let settings = Settings {
        bindings: keymap::without_label_jump(),
        ..Settings::default()
    };
    let mut vim = Harness::with_settings(TEXT, settings);
    show_everything(&mut vim);
    vim.keys("gs");
    assert_eq!(vim.vim.pending_keys(), "");
    assert_eq!(vim.messages, Vec::<String>::new());
    assert_eq!(labels(&vim), []);
    vim.keys("w");
    assert_eq!(vim.marked(), "foo |bar\nbaz bar");
    let listed = |bindings| {
        Waiting::G(Place::Normal)
            .guide(bindings, &keymap::Leader::default())
            .entries
            .iter()
            .any(|entry| entry.keys == "s")
    };
    assert!(listed(keymap::VIM));
    assert!(!listed(keymap::without_label_jump()));
    // 切ったのは `gs` の行だけ
    assert_eq!(keymap::without_label_jump().len(), keymap::VIM.len() - 1);
    let bound = keymap::lookup(
        keymap::VIM,
        Some(Lead::G),
        keymap::VimKey::Char('s'),
        Place::Normal,
    );
    assert_eq!(
        bound,
        Some(keymap::Bound::Command(keymap::KeyCommand::LabelJump))
    );
}

/// 見えている文字（Shell が段ごとに位置を当てて求める）が要るのは、跳ぶ途中か打ちかけのときだけ。
/// 跳ぶキーは、どれも先に打つキーのあと（打ちかけのあと）にある
#[test]
fn the_visible_text_is_needed_only_while_pending_or_jumping() {
    let mut vim = on_screen(TEXT);
    assert!(!vim.vim.needs_visible_text());
    vim.keys("g");
    assert!(vim.vim.needs_visible_text());
    vim.keys("s");
    assert!(vim.vim.needs_visible_text());
    vim.keys("b");
    assert!(vim.vim.needs_visible_text());
    vim.keys("<Esc>");
    assert!(!vim.vim.needs_visible_text());
    let jumps: Vec<_> = keymap::VIM
        .iter()
        .filter(|binding| binding.bound == keymap::Bound::Command(keymap::KeyCommand::LabelJump))
        .collect();
    assert_eq!(jumps.len(), 1);
    assert!(jumps.iter().all(|binding| binding.lead.is_some()));
}

/// 跳ぶ途中に設定で切ったら、跳ぶ途中もやめる
#[test]
fn turning_it_off_stops_a_jump() {
    let mut vim = on_screen(TEXT);
    vim.keys("gsba");
    vim.vim.set_settings(Settings::default());
    assert_eq!(vim.vim.pending_keys(), "gsba");
    vim.vim.set_settings(Settings {
        bindings: keymap::without_label_jump(),
        ..Settings::default()
    });
    assert_eq!(labels(&vim), []);
    assert_eq!(vim.vim.pending_keys(), "");
}

proptest! {
    /// 跳ぶ先は文字の境界で、見えている所に収まる、打った並びに合う所。Esc でやめたら、カーソル・選択・ジャンプリスト・
    /// `''` は元のまま。絵文字・結合文字・タブ・全角と、ラベルの字（s d。続く文字とぶつかる）を混ぜる
    #[test]
    fn jumps_land_on_targets_and_escape_changes_nothing(
        text in "[absdABSD😀\u{301}\t あ\n]{1,80}",
        typed in "[abAB ]{1,2}",
        cursor in 0usize..100,
        first in 0usize..100,
        count in 0usize..100,
        pick in 0usize..40,
    ) {
        let mut vim = Harness::new(&text);
        let first = crate::text::floor_char_boundary(&vim.text, first.min(vim.text.len()));
        let visible = first..first + count;
        vim.viewport.visible_text = Some(vec![visible.clone()]);
        vim.selection = 0..0;
        // カーソルを置き直す（Normal モードで置ける所に Vim が直す）
        let cursor = crate::text::floor_char_boundary(&vim.text, cursor.min(vim.text.len()));
        vim.selection = cursor..cursor;
        vim.handle(Event::SelectionChanged);
        let before = (
            vim.selection.clone(),
            vim.vim.memory.jumps.clone(),
            vim.vim.memory.marks.clone(),
        );
        // 打った並びの文字を打つ。今のラベル・2 文字のラベルの頭と同じ文字は、跳んでしまうので打たない
        let type_in = |vim: &mut Harness| {
            vim.keys("gs");
            for ch in typed.chars() {
                let label = vim.vim.label_jump_targets().iter().any(|target| match target.label {
                    Some(Label::One(label) | Label::Two(label, _)) => label == ch,
                    None => false,
                });
                if !label {
                    vim.keys(&ch.to_string());
                }
            }
        };
        type_in(&mut vim);
        vim.keys("<Esc>");
        prop_assert_eq!(
            (vim.selection.clone(), vim.vim.memory.jumps.clone(), vim.vim.memory.marks.clone()),
            before.clone()
        );
        prop_assert_eq!(vim.vim.pending_keys(), "");
        // ラベルのある候補を 1 つ選んで跳ぶ
        type_in(&mut vim);
        let typed = vim.vim.label_jump.as_ref().map_or_else(String::new, |jump| jump.typed.clone());
        let targets: Vec<_> = vim
            .vim
            .label_jump_targets()
            .iter()
            .filter_map(|target| Some((target.range.clone(), target.label?)))
            .collect();
        if targets.is_empty() {
            prop_assert_eq!(vim.selection.clone(), before.0);
            return Ok(());
        }
        let (range, label) = targets[pick % targets.len()].clone();
        vim.keys(&label.to_string());
        prop_assert_eq!(vim.vim.pending_keys(), "");
        prop_assert_eq!(vim.selection.clone(), range.start..range.start);
        prop_assert!(vim.text.is_char_boundary(range.start));
        prop_assert!(visible.start <= range.start && range.end <= visible.end);
        prop_assert!(vim.text.slice(range).eq_ignore_ascii_case(&typed));
    }
}
