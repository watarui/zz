//! 折り返した段で上下に動く `gj` `gk`。
//!
//! 段は Shell が渡す（[`crate::layout::screen::ScreenRows`]）。ここでは、決まった列数で書記素ごとに切る段（[`Harness::wrap_at`]。
//! Neovim の既定の `wrap` と同じ形）を渡し、期待値は Neovim（`nvim --clean --headless`・`columns=20`・`nonumber`）で
//! 確かめた。zz のエディタのように語の区切りで切れて、続きの段を字下げした段は、手で並べた段（[`Rows`]）で確かめる。

use crate::text::TextSource as _;
use proptest::prelude::*;

use super::Harness;
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis};
use crate::layout::cache::LayoutCache;
use crate::layout::cache::testing::measure;
use crate::layout::screen::ScreenRows;
use crate::layout::scroll::testing::screen;
use crate::layout::scroll::{Screen, SoftWrap};
use crate::layout::soft_wrap::ScreenRow;
use crate::vim::Settings;
use crate::vim::state::ReplayStep;
use crate::vim::text::DisplayColumn;

/// 46 文字（20 列で 20 / 20 / 6 文字の 3 段）・`short`・36 文字（20 / 16 の 2 段）
const TEXT: &str =
    "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n";

/// 保ちたい列が行末（`$` のあと。Neovim の `MAXCOL`）
const END: usize = usize::MAX;

/// `text` の（行, 列）（1 始まり。Neovim の `line('.')` `col('.')`）にカーソルを置き、`columns` 列で折り返す
fn wrapped(text: &str, line: usize, column: usize, columns: usize) -> Harness {
    let offset = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum::<usize>()
        + column
        - 1;
    let mut vim = Harness::new(&format!("{}|{}", &text[..offset], &text[offset..]));
    vim.wrap_at(columns);
    vim
}

/// [`TEXT`] を 20 列で折り返す
fn at(line: usize, column: usize) -> Harness {
    wrapped(TEXT, line, column, 20)
}

/// カーソルの（行, 列, 保ちたい列）。どれも 1 始まりで、Neovim の `line('.')` `col('.')` `getcurpos()[4]`
/// （行末なら [`END`]。ASCII のテキストだけで使う）
fn position(vim: &Harness) -> (usize, usize, usize) {
    let text = vim.text().whole();
    let cursor = vim.selection().start;
    let line = text[..cursor].matches('\n').count() + 1;
    let start = text[..cursor].rfind('\n').map_or(0, |at| at + 1);
    let column = cursor - start + 1;
    let want = match vim.vim.memory.desired_column {
        Some(DisplayColumn::At(want)) => want + 1,
        Some(DisplayColumn::End) => END,
        None => column,
    };
    (line, column, want)
}

/// `(行, 列, キー, 行き先の (行, 列, 保ちたい列))`
type Move<'a> = (usize, usize, &'a str, (usize, usize, usize));

/// `(行, 列, キー, 結果のテキスト, 結果の (行, 列))`
type Edit<'a> = (usize, usize, &'a str, &'a str, (usize, usize));

/// [`Move`] を [`TEXT`] で順に確かめる
fn check_moves(cases: &[Move<'_>]) {
    for &(line, column, keys, expected) in cases {
        let mut vim = at(line, column);
        vim.keys(keys);
        assert_eq!(position(&vim), expected, "({line}, {column}) {keys:?}");
    }
}

/// [`Edit`] を [`TEXT`] で順に確かめる
fn check_edits(cases: &[Edit<'_>]) {
    for &(line, column, keys, text, cursor) in cases {
        let mut vim = at(line, column);
        vim.keys(keys);
        let (line_after, column_after, _) = position(&vim);
        assert_eq!(
            (&*vim.text().whole(), (line_after, column_after)),
            (text, cursor),
            "({line}, {column}) {keys:?}"
        );
    }
}

// MARK: 動き

/// 段で動き、画面の列を保つ。保ちたい列は行頭からの通しの列で覚える（次の行へ移ると段の中の列）
#[test]
fn moves_by_screen_rows_and_keeps_the_screen_column() {
    check_moves(&[
        (1, 3, "gj", (1, 23, 23)),
        (1, 3, "gjgj", (1, 43, 43)),
        (1, 3, "gjgjgj", (2, 3, 3)),
        (1, 3, "gjgjgjgj", (3, 3, 3)),
        (1, 3, "gjgjgjgjgj", (3, 23, 23)),
        (3, 3, "gk", (2, 3, 3)),
        (3, 3, "gkgk", (1, 43, 43)),
        (3, 3, "gkgkgk", (1, 23, 23)),
        (3, 23, "gk", (3, 3, 3)),
        (3, 23, "gkgk", (2, 3, 3)),
        (3, 23, "gkgkgk", (1, 43, 43)),
        (1, 43, "gk", (1, 23, 23)),
        (1, 3, "3gj", (2, 3, 3)),
        (1, 3, "4gj", (3, 3, 3)),
        (1, 3, "gj0", (1, 1, 1)),
    ]);
}

/// 段の列はタブの幅（Vim の設定の `shift_width`。Neovim の `tabstop`）で数える: 11 列目のタブは、幅が 4 なら 2 列、
/// 8 なら 6 列を取り、2 段目の頭の字が変わる（Neovim 0.13・`columns=20`・`tabstop` 4 と 8 で確かめた）
#[test]
fn screen_rows_count_tabs_with_the_tab_width() {
    let text = "a|bcdefghij\tklmnopqrstuvwxyzABCDEFGH\nx";
    for (width, expected) in [(4, (1, 21, 22)), (8, (1, 17, 22))] {
        let settings = Settings {
            shift_width: TabWidth::new(width).unwrap_or_default(),
            ..Settings::default()
        };
        let mut vim = Harness::with_settings(text, settings);
        vim.wrap_at(20);
        vim.keys("gj");
        assert_eq!(position(&vim), expected, "tabstop {width}");
    }
}

/// 段が短くて手前で止まっても保ちたい列は進み、そのあとの `j` `k` はその通しの列へ
#[test]
fn the_kept_column_runs_on_past_short_rows_and_lines() {
    check_moves(&[
        (1, 18, "gjgj", (1, 46, 58)),
        (1, 18, "gjgjgj", (2, 5, 18)),
        (1, 3, "gjj", (2, 5, 23)),
        (1, 3, "gjgjj", (2, 5, 43)),
        (1, 18, "jgj", (3, 18, 18)),
        (1, 18, "jgjgj", (3, 36, 38)),
    ]);
}

/// `$` のあとは段の終わりに付き、保ちたい列は行末のまま
#[test]
fn after_dollar_it_sticks_to_the_ends_of_rows() {
    check_moves(&[
        (1, 3, "$gj", (2, 5, END)),
        (1, 3, "$gjgj", (3, 20, END)),
        (1, 3, "$gjgjgj", (3, 36, END)),
    ]);
}

/// 最初の段の `gk`・最後の段の `gj` は失敗する。回数が多すぎれば動けるだけ動いて失敗する
#[test]
fn fails_at_the_first_and_last_rows_and_runs_out_of_rows() {
    for (line, column, keys, expected) in [
        (1, 3, "gk", (1, 3, 3)),
        (3, 23, "gj", (3, 23, 23)),
        (1, 3, "9gk", (1, 3, 3)),
        (1, 3, "9gj", (3, 23, 23)),
        (3, 23, "9gk", (1, 3, 3)),
    ] {
        let mut vim = at(line, column);
        vim.keys(keys);
        assert_eq!(position(&vim), expected, "({line}, {column}) {keys:?}");
        assert!(vim.vim.failed, "({line}, {column}) {keys:?} fails");
    }
    let mut vim = at(1, 3);
    vim.keys("4gj");
    assert!(!vim.vim.failed, "4gj reaches the last row");
}

/// 失敗したらマクロが止まる（回数が多すぎて動けるだけ動いたときも。`9j` は止まらない）
#[test]
fn a_failed_screen_row_move_stops_a_macro() {
    let macro_of = |keys: &str| -> Vec<ReplayStep> {
        keys.chars()
            .map(|ch| ReplayStep::Key(KeyInput::plain(Key::Char(ch), Millis(0))))
            .collect()
    };
    for (line, column, keys, text, cursor) in [
        (1, 3, "9gjx", TEXT, (3, 23)),
        (3, 23, "gjx", TEXT, (3, 23)),
        (
            1,
            3,
            "9jx",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshort\nabdefghijklmnopqrstuvwxyz0123456789\n",
            (3, 3),
        ),
    ] {
        let mut vim = at(line, column);
        vim.vim.memory.macros.insert('a', macro_of(keys));
        vim.keys("@a");
        let (line_after, column_after, _) = position(&vim);
        assert_eq!(
            (&*vim.text().whole(), (line_after, column_after)),
            (text, cursor),
            "({line}, {column}) @a = {keys:?}"
        );
    }
}

// MARK: オペレータ・Visual・`.`

/// オペレータは排他的な文字単位（`$` のあとは包含）。行の頭で終わる範囲は前の行の行末で終え、行頭からなら行単位
#[test]
fn operators_take_an_exclusive_characterwise_range() {
    check_edits(&[
        (
            1,
            3,
            "dgj",
            "abwxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            1,
            43,
            "dgj",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 43),
        ),
        (
            1,
            3,
            "d2gj",
            "abGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            1,
            3,
            "2dgj",
            "abGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            3,
            23,
            "dgk",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshort\nabwxyz0123456789\n",
            (3, 3),
        ),
        (
            2,
            3,
            "dgk",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 43),
        ),
        (
            1,
            3,
            "$dgj",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHI\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 45),
        ),
        (
            1,
            41,
            "dgj",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCD\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 40),
        ),
        (
            2,
            1,
            "dgj",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (2, 1),
        ),
        (
            1,
            3,
            "cgjX<Esc>",
            "abXwxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            1,
            3,
            "ygjP",
            "abcdefghijklmnopqrstuvcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 22),
        ),
        (
            1,
            3,
            "dgj.",
            "abGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
    ]);
}

/// 端で失敗したオペレータは何もしない。回数が多すぎればカーソルだけ動く（Neovim と同じ）
#[test]
fn failed_operators_change_nothing() {
    check_edits(&[
        (3, 23, "dgj", TEXT, (3, 23)),
        (1, 3, "dgk", TEXT, (1, 3)),
        (1, 3, "d9gj", TEXT, (3, 23)),
    ]);
}

/// 行単位の `>` のあとは、段で動いたあとの保ちたい列へ
#[test]
fn shifting_lands_on_the_column_kept_by_the_screen_row_move() {
    check_edits(&[
        (
            1,
            3,
            ">gj",
            "    abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 23),
        ),
        (
            1,
            3,
            ">4gj",
            "    abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\n    short\n    abcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
    ]);
}

/// Visual: 文字単位は包含、`$` のあとの行の最後の段は改行まで、行単位は行ごと、矩形は列で
#[test]
fn visual_selections_follow_screen_rows() {
    check_edits(&[
        (
            1,
            3,
            "vgjd",
            "abxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            1,
            3,
            "vgjgjgjd",
            "abrt\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            1,
            3,
            "v$gjd",
            "ababcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (1, 3, "v$gjgjd", "abuvwxyz0123456789\n", (1, 3)),
        (
            1,
            3,
            "Vgjd",
            "short\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 5),
        ),
        (
            1,
            3,
            "<C-v>gjd",
            "abxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            1,
            3,
            "<C-v>gjgjgjd",
            "abdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshrt\nabcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
    ]);
}

// MARK: 折り返さないとき

/// 折り返さないなら `j` `k` と同じ（行単位。回数が多すぎても端の行で止まって成功する）
#[test]
fn without_wrapping_it_is_j_and_k() {
    for (line, column, keys, text, cursor) in [
        (1, 3, "gj", TEXT, (2, 3)),
        (3, 3, "gk", TEXT, (2, 3)),
        (1, 3, "5gj", TEXT, (3, 3)),
        (
            1,
            3,
            "dgj",
            "abcdefghijklmnopqrstuvwxyz0123456789\n",
            (1, 3),
        ),
        (
            3,
            3,
            "dgk",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\n",
            (1, 3),
        ),
    ] {
        let mut vim = at(line, column);
        vim.wrap = None;
        vim.keys(keys);
        let (line_after, column_after, _) = position(&vim);
        assert_eq!(
            (&*vim.text().whole(), (line_after, column_after)),
            (text, cursor),
            "({line}, {column}) {keys:?}"
        );
        assert!(!vim.vim.failed, "({line}, {column}) {keys:?}");
    }
}

// MARK: zz のエディタの段（語の区切り・字下げ）

/// 行ごとに並べた段（並べていない行は分からない）
struct Rows(Vec<Vec<ScreenRow>>);

impl ScreenRows for Rows {
    fn rows(&self, line: usize, _text: &str) -> Option<Vec<ScreenRow>> {
        self.0.get(line).cloned()
    }
}

fn row(start: usize, indent: usize) -> ScreenRow {
    ScreenRow { start, indent }
}

/// 語の区切りで切れて長さの違う段と、続きの段の字下げ: 画面の x（字下げを含む）を保つ
#[test]
fn keeps_the_screen_x_over_indented_rows_of_different_lengths() {
    // `    one two three four five` を `    one two ` / `three four ` / `five` の 3 段に（続きの段は 4 列下げて描く）
    let rows = || {
        Box::new(Rows(vec![
            vec![row(0, 0), row(12, 4), row(23, 4)],
            vec![row(0, 0)],
        ]))
    };
    for (from, keys, to) in [
        // `one` の `o`（x = 4）→ 続きの段の頭（x = 4 は字下げの右）
        (
            "    |one two three four five\nnext line",
            "gj",
            "    one two |three four five\nnext line",
        ),
        (
            "    |one two three four five\nnext line",
            "gjgj",
            "    one two three four |five\nnext line",
        ),
        // `two` の `w`（x = 9）→ `three ` の後ろの空白（x = 4 + 5）→ `five` より右なので最後の文字 → 戻る
        (
            "    one t|wo three four five\nnext line",
            "gj",
            "    one two three| four five\nnext line",
        ),
        (
            "    one t|wo three four five\nnext line",
            "gjgj",
            "    one two three four fiv|e\nnext line",
        ),
        (
            "    one t|wo three four five\nnext line",
            "gjgjgk",
            "    one two three| four five\nnext line",
        ),
        (
            "    one t|wo three four five\nnext line",
            "gjgjgkgk",
            "    one t|wo three four five\nnext line",
        ),
        // 続きの段の x = 4 + 2 は、次の行の 6 列目
        (
            "    one two th|ree four five\nnext line",
            "gjgj",
            "    one two three four five\nnext l|ine",
        ),
        // 字下げの中の x（`  ` の 2 列目）は、続きの段の頭へ
        (
            "  |  one two three four five\nnext line",
            "gj",
            "    one two |three four five\nnext line",
        ),
        // 次の行から戻ると最後の段。x = 2 は続きの段の字下げの中なので、段の頭へ
        (
            "    one two three four five\nne|xt line",
            "gk",
            "    one two three four |five\nnext line",
        ),
        (
            "    one two three four five\nnext l|ine",
            "gk",
            "    one two three four fi|ve\nnext line",
        ),
    ] {
        let mut vim = Harness::new(from);
        vim.wrap = Some(rows());
        vim.keys(keys);
        assert_eq!(vim.marked(), to, "{from:?} {keys:?}");
    }
}

/// 段が分からない行（`None`）とおかしな段（頭が 0 でない・逆順・文字の途中・行より後ろ）は、1 段の行として扱う
#[test]
fn unknown_or_broken_rows_count_as_one_row() {
    let text_unknown = "abcdef\nあいうえお";
    let mut vim = Harness::new(&format!("a|{}", &text_unknown[1..]));
    vim.wrap = Some(Box::new(Rows(vec![vec![row(0, 0), row(3, 0)]])));
    vim.keys("gj");
    assert_eq!(
        vim.marked(),
        "abcd|ef\nあいうえお",
        "the first line has two rows"
    );
    vim.keys("gj");
    // 2 行目は分からないので 1 段。x = 1 は `あ`（0〜1 列）にかかる
    assert_eq!(
        vim.marked(),
        "abcdef\n|あいうえお",
        "the second line is unknown"
    );
    // 1 段目の頭が 0 でない字下げ・文字の途中・行の終わりより後ろは使わない
    let broken = vec![row(0, 3), row(4, 0), row(1, 0), row(15, 0), row(99, 0)];
    let mut vim = Harness::new("あいうえ|お\nx");
    vim.wrap = Some(Box::new(Rows(vec![broken])));
    vim.keys("gk");
    assert!(vim.vim.failed, "one row: nothing above");
    assert_eq!(vim.marked(), "あいうえ|お\nx");
}

// MARK: 表示の計算のキャッシュの段

/// 幅 4 マス（1 マス 10 px）で折り返す画面
fn four_cells() -> Screen {
    Screen {
        width: 40.0,
        ..screen(5, SoftWrap::On)
    }
}

/// 測った行は、キャッシュの画面の行を段として答える。測っていない行と、長さが測った行と違う行は分からない
#[test]
fn a_layout_cache_answers_the_rows_of_measured_lines() {
    let mut cache = LayoutCache::default();
    measure(&mut cache, 0, "abcdefghij", &four_cells());
    assert_eq!(
        cache.rows(0, "abcdefghij"),
        Some(vec![row(0, 0), row(4, 0), row(8, 0)])
    );
    assert_eq!(cache.rows(1, "xy"), None, "not measured");
    assert_eq!(cache.rows(0, "abcdefghijk"), None, "changed since measured");
}

/// `gj` `gk` は、キャッシュの画面の行で動く（全角は 2 マス）。測っていない行は 1 段
#[test]
fn moves_over_the_rows_of_a_layout_cache() {
    let screen = four_cells();
    let mut cache = LayoutCache::default();
    // `abcあいd` は `abc` `あい` `d` の 3 段（`abc` のあとの `あ` は 2 マス余らないので次の段へ）。
    // 2 行目は測っていない
    measure(&mut cache, 0, "abcあいd", &screen);
    let mut vim = Harness::new("a|bcあいd\nxyz");
    vim.wrap = Some(Box::new(cache));
    vim.keys("gj");
    assert_eq!(vim.marked(), "abc|あいd\nxyz", "x = 1 is in `あ`");
    vim.keys("gj");
    assert_eq!(
        vim.marked(),
        "abcあい|d\nxyz",
        "a short row stops at its end"
    );
    vim.keys("gj");
    assert_eq!(vim.marked(), "abcあいd\nx|yz", "one row");
    vim.keys("gkgk");
    assert_eq!(vim.marked(), "abc|あいd\nxyz");
}

// MARK: 法則

/// Normal で置ける所（改行の上は空の行だけ）
fn normal_positions(text: &str) -> Vec<usize> {
    text.char_indices()
        .filter(|&(at, ch)| ch != '\n' || at == 0 || text[..at].ends_with('\n'))
        .map(|(at, _)| at)
        .collect()
}

proptest! {
    /// 回数 n の `gj` `gk` は、1 つずつ n 回と同じ所へ着く（端で止まるときも）。着く所はいつも Normal で
    /// 置ける文字の頭
    #[test]
    fn a_count_is_the_same_as_repeating(
        content in "[ab日\t \n]{1,40}",
        start in any::<prop::sample::Index>(),
        columns in 3_usize..9,
        count in 1_usize..6,
        down in any::<bool>(),
    ) {
        let starts = normal_positions(&content);
        prop_assume!(!starts.is_empty());
        let at = starts[start.index(starts.len())];
        let marked = format!("{}|{}", &content[..at], &content[at..]);
        let key = if down { "gj" } else { "gk" };
        let mut counted = Harness::new(&marked);
        counted.wrap_at(columns);
        counted.keys(&format!("{count}{key}"));
        let mut repeated = Harness::new(&marked);
        repeated.wrap_at(columns);
        repeated.keys(&key.repeat(count));
        prop_assert_eq!(counted.marked(), repeated.marked());
        prop_assert_eq!(
            counted.vim.memory.desired_column,
            repeated.vim.memory.desired_column
        );
        let cursor = counted.selection().start;
        let text = counted.text().whole();
        prop_assert!(text.is_char_boundary(cursor));
        prop_assert!(cursor >= text.len() || normal_positions(&text).contains(&cursor));
    }

    /// `gj` で動けたら、続く `gk` で元の所へ戻る（`gk` のあとの `gj` も）
    #[test]
    fn a_move_back_returns_to_the_start(
        content in "[ab日\t \n]{1,40}",
        start in any::<prop::sample::Index>(),
        columns in 3_usize..9,
        down in any::<bool>(),
    ) {
        let starts = normal_positions(&content);
        prop_assume!(!starts.is_empty());
        let at = starts[start.index(starts.len())];
        let marked = format!("{}|{}", &content[..at], &content[at..]);
        let (there, back) = if down { ("gj", "gk") } else { ("gk", "gj") };
        let mut vim = Harness::new(&marked);
        vim.wrap_at(columns);
        vim.keys(there);
        prop_assume!(!vim.vim.failed);
        vim.keys(back);
        prop_assert_eq!(vim.marked(), marked);
    }
}

// MARK: ミューテーションテストで見逃していた所

/// 行の終わりから始まる段（中身のない段）は段に数えない: 最後の段からの `gj` は次の行へ動く
#[test]
fn a_row_starting_at_the_end_of_the_line_is_not_a_row() {
    let mut vim = Harness::new("ab|c\nxyz");
    vim.wrap = Some(Box::new(Rows(vec![vec![row(0, 0), row(3, 0)]])));
    vim.keys("gj");
    assert_eq!(vim.marked(), "abc\nxy|z");
    assert!(!vim.vim.failed);
}

/// 行の最後の段の終わりは、ふつうは行の最後の文字。改行の位置に置くのは、頼まれたとき（文字・矩形の Visual）だけ。
/// `$` のあと（保ちたい列が行末）でも、段がその x より短いときでも同じ
#[test]
fn the_end_of_the_last_row_is_the_newline_position_only_when_asked() {
    use crate::text::StringText;
    use crate::vim::text::VimText;

    let buffer = StringText::new("abcdef\nab\n");
    let text = VimText::new(&buffer);
    let landed = |want, past_end| {
        text.screen_move(
            None,
            5,
            want,
            1,
            true,
            past_end,
            crate::config::TabWidth::DEFAULT,
        )
        .map(|moved| (moved.offset, moved.column))
    };
    assert_eq!(
        landed(DisplayColumn::End, false),
        Some((8, DisplayColumn::End))
    );
    assert_eq!(
        landed(DisplayColumn::End, true),
        Some((9, DisplayColumn::End))
    );
    assert_eq!(
        landed(DisplayColumn::At(5), false),
        Some((8, DisplayColumn::At(5)))
    );
    assert_eq!(
        landed(DisplayColumn::At(5), true),
        Some((9, DisplayColumn::At(5)))
    );
}

/// 文字単位の Visual で回数分を動き切れなかった `gj` `gk` も、動かす側を動けるだけ動かす。
/// `$` のあとなら、着いた行の改行の位置まで選ぶ（Neovim と同じ）
#[test]
fn a_partial_screen_row_move_in_charwise_visual_moves_the_head() {
    for (text, keys, expected) in [
        ("a|bc\nde\nfgh", "v9gjd", "a|h"),
        ("abc\nde\nf|gh", "v9gkd", "a|h"),
        ("abc\nde\nf|gh", "v$9gkd", "abc|h"),
        ("a|bc\nde\nfgh", "v$9gjd", "|a"),
    ] {
        let mut vim = Harness::new(text);
        vim.wrap_at(20);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}
