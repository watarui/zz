//! 画面の写し: 描く段・見えている範囲・画面の位置・スクロール。
//!
//! 法則は、全部の行の段を頭から並べた一覧（[`all_rows`]）と比べて確かめる（[`Screen`] は通しの段の番号を
//! 持たないので、番号で数えた答えと合うかを見る）

use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation as _;

use super::{Screen, ShownRow};
use crate::text::{StringText, TextSource};
use crate::vim::text::grapheme_width;
use crate::vim::{GraphemeWrap, ScreenPosition, ScreenRows as _};

fn wrap(columns: usize, tab_width: usize) -> GraphemeWrap {
    GraphemeWrap { columns, tab_width }
}

/// 全部の行の段を、文書の頭から順に並べたもの（行・行の中の段）
fn all_rows(wrap: GraphemeWrap, text: &StringText) -> Vec<(usize, usize)> {
    (0..text.line_count())
        .flat_map(|line| {
            let count = wrap
                .rows(line, &text.line(line))
                .map_or(1, |rows| rows.len());
            (0..count).map(move |row| (line, row))
        })
        .collect()
}

/// 一番上の段の、文書の頭からの通しの番号
fn top_index(screen: &Screen, text: &StringText) -> usize {
    let top = screen.top(text);
    all_rows(screen.wrap(), text)
        .iter()
        .position(|&at| at == top)
        .expect("一番上はどれかの段")
}

/// `offset` のある段の、文書の頭からの通しの番号（段の境目は後ろの段。行の終わりは最後の段）
fn row_index(wrap: GraphemeWrap, text: &StringText, offset: usize) -> usize {
    let offset = offset.min(text.len());
    let line = text.line_of(offset);
    let in_line = offset - text.line_start(line);
    let starts = wrap.rows(line, &text.line(line)).expect("段は必ず返る");
    let row = starts
        .iter()
        .rposition(|row| row.start <= in_line)
        .unwrap_or(0);
    all_rows(wrap, text)
        .iter()
        .position(|&at| at == (line, row))
        .expect("どれかの段")
}

/// 行頭から `offset` の字の頭までの見た目の列（字の途中なら、その字の頭まで）
fn line_column(text: &StringText, offset: usize, tab_width: usize) -> usize {
    let line = text.line_of(offset);
    let in_line = offset - text.line_start(line);
    let mut column = 0;
    for (at, grapheme) in text.line(line).grapheme_indices(true) {
        if at + grapheme.len() > in_line {
            break;
        }
        column += grapheme_width(grapheme, column, tab_width.max(1));
    }
    column
}

/// 全角・タブ・結合文字を混ぜた行。空の行も、段が画面より多くなる長い行も作る
fn line() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec!["a", "b", " ", "\t", "全", "角", "e\u{301}", "🙂"]);
    prop_oneof![
        3 => prop::collection::vec(piece.clone(), 0..8),
        1 => prop::collection::vec(piece, 20..60),
    ]
    .prop_map(|pieces| pieces.concat())
}

/// 行を並べたテキスト。空のテキストも、末尾の改行のあり・なしも作る
fn text() -> impl Strategy<Value = StringText> {
    (prop::collection::vec(line(), 0..12), any::<bool>()).prop_map(|(lines, newline)| {
        let mut text = lines.join("\n");
        if newline {
            text.push('\n');
        }
        StringText::new(text)
    })
}

/// 画面（段の数・列数・タブの幅は 0 からの小さい数）を、文書の頭から `scrolled` 段だけ下げたもの
fn screen_on(text: &StringText, shape: (usize, usize, usize), scrolled: usize) -> Screen {
    let (rows, columns, tab_width) = shape;
    let mut screen = Screen::new(rows, wrap(columns, tab_width));
    screen.scroll_by(text, scrolled.cast_signed());
    screen
}

fn shape() -> impl Strategy<Value = (usize, usize, usize)> {
    (0usize..12, 0usize..14, 0usize..10)
}

proptest! {
    /// 描く段の範囲は重ならず昇順で、行の中を抜けなく覆う（行の間は改行の 1 バイトだけ）
    #[test]
    fn shown_rows_cover_lines_without_gaps(text in text(), shape in shape(), scrolled in 0usize..80) {
        let screen = screen_on(&text, shape, scrolled);
        let shown = screen.shown_rows(&text);
        prop_assert!(!shown.is_empty() && shown.len() <= shape.0.max(1));
        let all = all_rows(screen.wrap(), &text);
        let top = top_index(&screen, &text);
        // 段の数: 画面いっぱいか、テキストの終わりまで
        prop_assert_eq!(shown.len(), shape.0.max(1).min(all.len() - top));
        for (index, row) in shown.iter().enumerate() {
            let (line, in_line) = all[top + index];
            prop_assert_eq!(row.line, line);
            prop_assert_eq!(row.first, in_line == 0);
            prop_assert_eq!(row.first, row.bytes.start == text.line_start(line));
            prop_assert!(row.bytes.start <= row.bytes.end);
            prop_assert!(!text.slice(row.bytes.clone()).contains('\n'));
            prop_assert_eq!(text.slice(row.bytes.clone()).len(), row.bytes.len(), "字の境界で切る");
            let line_end = text.line_start(line) + text.line(line).len();
            match shown.get(index + 1) {
                Some(next) if next.line == line => prop_assert_eq!(row.bytes.end, next.bytes.start),
                Some(next) => {
                    prop_assert_eq!(row.bytes.end, line_end);
                    prop_assert_eq!(next.bytes.start, line_end + 1);
                }
                // 行の続きの段が画面の下に切れていなければ、行の終わりまで
                None if all.get(top + index + 1).is_none_or(|next| next.0 != line) => {
                    prop_assert_eq!(row.bytes.end, line_end);
                }
                None => prop_assert!(row.bytes.end < line_end),
            }
        }
    }

    /// 全部の段が入る画面なら、描く段をつなぐとテキストに戻る
    #[test]
    fn shown_rows_of_a_tall_screen_spell_the_whole_text(text in text(), columns in 0usize..14, tab_width in 0usize..10) {
        let wrap = wrap(columns, tab_width);
        let screen = Screen::new(all_rows(wrap, &text).len(), wrap);
        let mut spelled = String::new();
        for row in screen.shown_rows(&text) {
            if row.first && row.line > 0 {
                spelled.push('\n');
            }
            spelled.push_str(&text.slice(row.bytes));
        }
        prop_assert_eq!(spelled, text.as_str());
    }

    /// 段の頭の列は、行頭からそこまでの見た目の幅（続きの段は、前の段までの幅の合計）
    #[test]
    fn shown_row_column_is_the_width_before_the_row(text in text(), shape in shape(), scrolled in 0usize..80) {
        let screen = screen_on(&text, shape, scrolled);
        let shown = screen.shown_rows(&text);
        for (index, row) in shown.iter().enumerate() {
            prop_assert_eq!(row.column, line_column(&text, row.bytes.start, shape.2));
            if row.first {
                prop_assert_eq!(row.column, 0);
            }
            // 前の段の字の幅を、前の段の頭の列から足していくと、この段の頭の列になる
            if let Some(previous) = index.checked_sub(1).map(|at| &shown[at]).filter(|_| !row.first) {
                let mut column = previous.column;
                for grapheme in text.slice(previous.bytes.clone()).graphemes(true) {
                    column += grapheme_width(grapheme, column, shape.2.max(1));
                }
                prop_assert_eq!(row.column, column);
            }
        }
    }

    /// 見せたあと、カーソルは画面の中にあり、上下に余白がある（上は文書の頭の近くでだけ欠ける）。
    /// もう空いていれば動かさない
    #[test]
    fn reveal_leaves_margins_around_the_cursor(
        text in text(), shape in shape(), scrolled in 0usize..80, cursor in 0usize..400,
    ) {
        let mut screen = screen_on(&text, shape, scrolled);
        let (rows, margin) = (shape.0.max(1), screen.scroll_margin());
        let roomy = |cell: Option<(usize, usize)>| {
            cell.is_some_and(|(row, _)| row >= margin && row + margin < rows)
        };
        let before = screen.clone();
        let was_roomy = roomy(screen.cell_of(&text, cursor));
        screen.reveal(&text, cursor);
        if was_roomy {
            prop_assert_eq!(&screen, &before, "空いていれば動かさない");
        }
        let cell = screen.cell_of(&text, cursor);
        prop_assert!(cell.is_some(), "見せたあとは見えている");
        let (row, _) = cell.expect("上で確かめた");
        let from_head = row_index(screen.wrap(), &text, cursor);
        prop_assert!(row >= margin.min(from_head), "上の余白: {row} 段目（余白 {margin}）");
        prop_assert!(row + margin < rows, "下の余白: {row} 段目（余白 {margin}・{rows} 段）");
        // 動かしたなら、足りなかった側の余白がちょうど
        if screen != before {
            prop_assert!(row == margin.min(from_head) || row + margin + 1 == rows);
        }
        let revealed = screen.clone();
        screen.reveal(&text, cursor);
        prop_assert_eq!(screen, revealed, "2 度目は動かさない");
    }

    /// 段の数だけ動かすと、通しの番号がその数だけ動く（端で止まる）。端に当たらなければ、戻すと元に戻る
    #[test]
    fn scroll_by_moves_by_rows_and_back(
        text in text(), shape in shape(), scrolled in 0usize..80, by in -90isize..90,
    ) {
        let mut screen = screen_on(&text, shape, scrolled);
        let before = screen.clone();
        let last = all_rows(screen.wrap(), &text).len() - 1;
        let from = top_index(&screen, &text);
        screen.scroll_by(&text, by);
        let wanted = from.cast_signed() + by;
        let stopped = wanted.clamp(0, last.cast_signed()).cast_unsigned();
        prop_assert_eq!(top_index(&screen, &text), stopped);
        if wanted.cast_unsigned() == stopped {
            screen.scroll_by(&text, -by);
            prop_assert_eq!(screen, before);
        }
    }

    /// 渡す見えている範囲は、描く段の最初と最後の行・その行数・描く段の範囲
    #[test]
    fn viewport_tells_the_shown_rows(text in text(), shape in shape(), scrolled in 0usize..80) {
        let screen = screen_on(&text, shape, scrolled);
        let shown = screen.shown_rows(&text);
        let viewport = screen.viewport(&text);
        let (first, last) = (shown[0].line, shown[shown.len() - 1].line);
        prop_assert_eq!(viewport.visible_lines, Some(first..=last));
        prop_assert_eq!(viewport.page_lines, last - first + 1);
        prop_assert_eq!(viewport.scroll_margin, screen.scroll_margin());
        let bytes: Vec<_> = shown.into_iter().map(|row| row.bytes).collect();
        prop_assert_eq!(viewport.visible_text, Some(bytes));
    }

    /// 画面の位置: 段は描く段の中の番号（見えていなければ `None`）、列は行頭からの通しの列から段の頭の列を
    /// 引いたもの
    #[test]
    fn cell_of_matches_the_shown_rows(text in text(), shape in shape(), scrolled in 0usize..80) {
        let screen = screen_on(&text, shape, scrolled);
        let shown = screen.shown_rows(&text);
        let top = top_index(&screen, &text);
        for offset in 0..=text.len() + 2 {
            let row = row_index(screen.wrap(), &text, offset)
                .checked_sub(top)
                .filter(|&row| row < shown.len());
            let cell = screen.cell_of(&text, offset);
            prop_assert_eq!(cell.map(|(row, _)| row), row, "offset {}", offset);
            if let Some((row, column)) = cell {
                let through = line_column(&text, offset.min(text.len()), shape.2);
                prop_assert_eq!(column, through - shown[row].column, "offset {}", offset);
            }
        }
    }

    /// どの口も、どの入力でも落ちない: テキストの外・字の途中の offset、0 の段の数・列数・タブの幅、
    /// 大きすぎる段の数、テキストが短くなって一番上が外になった画面
    #[test]
    fn every_entry_is_total(
        long in text(), short in text(), shape in shape(), other in shape(),
        offset in prop_oneof![0usize..400, Just(usize::MAX)],
        by in prop_oneof![-90isize..90, Just(isize::MIN), Just(isize::MAX)],
        to in prop::sample::select(vec![ScreenPosition::Top, ScreenPosition::Center, ScreenPosition::Bottom]),
    ) {
        let (rows, columns, tab_width) = shape;
        let mut screen = Screen::new(rows, wrap(columns, tab_width));
        screen.scroll_by(&long, by);
        screen.reveal(&long, offset);
        screen.scroll_cursor_to(&long, offset, to);
        // 別の（短いかもしれない）テキストで、同じ画面を使う
        for text in [&short, &StringText::new("")] {
            let shown = screen.shown_rows(text);
            prop_assert!(!shown.is_empty() && shown.len() <= rows.max(1));
            prop_assert!(shown.iter().all(|row| row.bytes.end <= text.len()));
            let _ = screen.viewport(text);
            let _ = screen.cell_of(text, offset);
            let mut moved = screen.clone();
            moved.scroll_by(text, by);
            moved.scroll_cursor_to(text, offset, to);
            moved.reveal(text, offset);
            prop_assert!(moved.cell_of(text, offset).is_some());
            moved.resize(other.0, wrap(other.1, other.2));
            prop_assert!(!moved.shown_rows(text).is_empty());
            moved.reveal(text, offset);
            prop_assert!(moved.cell_of(text, offset).is_some());
        }
    }
}

/// `l1`〜`l100` の 100 行と、`line` 行目（0 始まり）の頭の offset
fn hundred_lines(line: usize) -> (StringText, usize) {
    let lines: Vec<String> = (1..=100).map(|number| format!("l{number}")).collect();
    let at = lines[..line].iter().map(|line| line.len() + 1).sum();
    (StringText::new(lines.join("\n")), at)
}

fn top_line(screen: &Screen, text: &StringText) -> usize {
    screen.shown_rows(text)[0].line
}

/// 22 段と 21 段・100 行（余白は 3）で、カーソルの行を上・真ん中・下へ置いたあとの一番上の行（Neovim で
/// 確かめた。文書の終わりで下へ置くときだけは Neovim と違い、下の空きを使う）。
/// 上は余白の 3 行を空け、下はカーソルの下に 3 行を空ける。真ん中は、偶数の段では真ん中のすぐ上の段。
/// 文書の頭では頭で止まる
#[test]
fn scroll_cursor_to_places_the_cursor_line() {
    use ScreenPosition::{Bottom, Center, Top};
    // (段の数, カーソルの行, 置く所, 一番上の行)
    let cases = [
        (22, 49, Top, 46),
        (22, 49, Center, 39),
        (22, 49, Bottom, 31),
        (22, 1, Top, 0),
        (22, 1, Center, 0),
        (22, 1, Bottom, 0),
        (22, 98, Top, 95),
        (22, 98, Center, 88),
        (22, 98, Bottom, 80),
        (21, 49, Top, 46),
        (21, 49, Center, 39),
        (21, 49, Bottom, 32),
        (21, 98, Center, 88),
    ];
    for (rows, line, to, top) in cases {
        let (text, cursor) = hundred_lines(line);
        let mut screen = Screen::new(rows, wrap(80, 8));
        assert_eq!(screen.scroll_margin(), 3);
        screen.scroll_cursor_to(&text, cursor, to);
        let about = format!("{rows} 段で {line} 行目を {to:?} へ");
        assert_eq!(top_line(&screen, &text), top, "{about}");
        assert_eq!(
            screen.cell_of(&text, cursor),
            Some((line - top, 0)),
            "{about}"
        );
    }
}

/// 折り返した行を真ん中へ置いたあとの一番上の行（Neovim で確かめた）: 100 行のうち 49 行目だけが長い。
/// 20 列で、行の上に残る段は「画面の段 − 行の段」の半分（切り捨て）
#[test]
fn scroll_cursor_to_centers_a_wrapped_line() {
    // (段の数, 49 行目の字の数（20 列で 2・3・5 段）, 一番上の行)
    let cases = [
        (22, 30, 39),
        (22, 50, 40),
        (22, 90, 41),
        (21, 30, 40),
        (21, 50, 40),
        (21, 90, 41),
        (10, 50, 46),
        (9, 50, 46),
    ];
    for (rows, length, top) in cases {
        let mut lines: Vec<String> = (1..=100).map(|number| format!("l{number}")).collect();
        lines[49] = "x".repeat(length);
        let text = StringText::new(lines.join("\n"));
        let mut screen = Screen::new(rows, wrap(20, 8));
        screen.scroll_cursor_to(&text, text.line_start(49), ScreenPosition::Center);
        let shown = screen.shown_rows(&text);
        assert!(shown[0].first, "{rows} 段・{length} 字");
        assert_eq!(shown[0].line, top, "{rows} 段・{length} 字");
    }
}

/// 折り返した行は、段の全部を 1 つとして置く。段が画面に入りきらない行は、1 段目を一番上にする
#[test]
fn scroll_cursor_to_places_every_row_of_a_wrapped_line() {
    use ScreenPosition::{Bottom, Center, Top};
    // 10 行目だけが 3 段（4 列で 10 字）。10 段の画面（余白は 3）
    let mut lines = vec!["x".to_string(); 30];
    lines[10] = "abcdefghij".into();
    let text = StringText::new(lines.join("\n"));
    let cursor = text.line_start(10) + 9;
    // (置く所, 行の 1 段目の画面の段)
    for (to, row) in [(Top, 3), (Center, 3), (Bottom, 4)] {
        let mut screen = Screen::new(10, wrap(4, 8));
        screen.scroll_cursor_to(&text, cursor, to);
        assert_eq!(
            screen.cell_of(&text, text.line_start(10)),
            Some((row, 0)),
            "{to:?}"
        );
        assert_eq!(screen.cell_of(&text, cursor), Some((row + 2, 1)), "{to:?}");
    }
    // 2 段の画面には入りきらない
    for to in [Top, Center, Bottom] {
        let mut screen = Screen::new(2, wrap(4, 8));
        screen.scroll_cursor_to(&text, cursor, to);
        assert_eq!(
            screen.shown_rows(&text)[0],
            ShownRow {
                line: 10,
                first: true,
                bytes: text.line_start(10)..text.line_start(10) + 4,
                column: 0,
            },
            "{to:?}"
        );
    }
}

/// 余白は 3 段まで。低い画面では、カーソルの段と上下の余白が入るだけに減らす
#[test]
fn scroll_margin_fits_low_screens() {
    let margins: Vec<usize> = [0, 1, 2, 3, 4, 5, 6, 7, 8, 22]
        .into_iter()
        .map(|rows| Screen::new(rows, wrap(80, 8)).scroll_margin())
        .collect();
    assert_eq!(margins, [0, 0, 0, 1, 1, 2, 2, 3, 3, 3]);
}

/// 見せる: 余白が足りない側へ、ちょうど足りるだけ動かす。文書の終わりでは、下の空きを使って余白を空ける
#[test]
fn reveal_scrolls_just_enough() {
    let (text, _) = hundred_lines(0);
    let at = |line: usize| text.line_start(line);
    let mut screen = Screen::new(22, wrap(80, 8));
    // (カーソルの行, 一番上の行)。上から順に続けて見せる
    let steps = [
        (0, 0),
        (18, 0),
        (19, 1),
        (60, 42),
        (45, 42),
        (44, 41),
        (99, 81),
        (2, 0),
    ];
    for (line, top) in steps {
        screen.reveal(&text, at(line));
        assert_eq!(top_line(&screen, &text), top, "{line} 行目を見せる");
    }
}

/// 最後の段が一番上に来る所まで下げられる（その下は空き）。頭より上へは行かない
#[test]
fn scroll_by_stops_at_both_ends() {
    let text = StringText::new("a\nb\nc");
    let mut screen = Screen::new(5, wrap(80, 8));
    screen.scroll_by(&text, 10);
    assert_eq!(
        screen.shown_rows(&text),
        [ShownRow {
            line: 2,
            first: true,
            bytes: 4..5,
            column: 0
        }]
    );
    screen.scroll_by(&text, -10);
    assert_eq!(screen.shown_rows(&text).len(), 3);
    assert_eq!(top_line(&screen, &text), 0);
}

/// 続きの段の頭の列: タブは行頭からの通しの列で幅が決まり、入らない全角の字は次の段へ送られる
#[test]
fn continuation_rows_start_at_the_width_before_them() {
    let row = |first: bool, bytes, column| ShownRow {
        line: 0,
        first,
        bytes,
        column,
    };
    // 4 列・タブ 4: タブ（4）| 全（2）a（1）タブ（7 列目からなので 1）| b
    let text = StringText::new("\t全a\tb");
    let screen = Screen::new(5, wrap(4, 4));
    assert_eq!(
        screen.shown_rows(&text),
        [row(true, 0..1, 0), row(false, 1..6, 4), row(false, 6..7, 8)]
    );
    // 5 列・タブ 8: a（1）| タブ（1 列目からなので 7。1 つで段より広い）| 全（2）b（1）
    let text = StringText::new("a\t全b");
    let screen = Screen::new(5, wrap(5, 8));
    assert_eq!(
        screen.shown_rows(&text),
        [row(true, 0..1, 0), row(false, 1..2, 1), row(false, 2..6, 8)]
    );
    // 3 列: 全（2）| 角（2。1 列残るが入らない）a（1）| b
    let text = StringText::new("全角ab");
    let screen = Screen::new(5, wrap(3, 8));
    assert_eq!(
        screen.shown_rows(&text),
        [row(true, 0..3, 0), row(false, 3..7, 2), row(false, 7..8, 5)]
    );
}

/// 画面の列: 続きの段でも、タブは行頭からの通しの列で数える（段の頭から数え直さない）
#[test]
fn cell_of_counts_tabs_from_the_line_head() {
    // 6 列・タブ 4: abcdef | g（6 列目）タブ（7 列目からなので 1）x（8 列目）
    let text = StringText::new("abcdefg\tx\n\ty");
    let screen = Screen::new(5, wrap(6, 4));
    let cells: Vec<_> = (0..=text.len())
        .map(|offset| screen.cell_of(&text, offset))
        .collect();
    let expected = [
        (0, 0),
        (0, 1),
        (0, 2),
        (0, 3),
        (0, 4),
        (0, 5),
        // 段の境目は、後ろの段の頭
        (1, 0),
        (1, 1),
        (1, 2),
        // 行の終わり（改行の位置）は、最後の字の次の列
        (1, 3),
        // 次の行: タブ（0 列目からなので 4）
        (2, 0),
        (2, 4),
        (2, 5),
    ];
    assert_eq!(cells, expected.map(Some));
}

/// 画面の列: 全角の字は 2 列。字の途中の offset は字の頭に、テキストの外の offset は終わりに丸める
#[test]
fn cell_of_rounds_to_characters() {
    let text = StringText::new("全a角");
    let screen = Screen::new(3, wrap(80, 8));
    assert_eq!(screen.cell_of(&text, 0), Some((0, 0)));
    assert_eq!(screen.cell_of(&text, 1), Some((0, 0)));
    assert_eq!(screen.cell_of(&text, 3), Some((0, 2)));
    assert_eq!(screen.cell_of(&text, 4), Some((0, 3)));
    assert_eq!(screen.cell_of(&text, 5), Some((0, 3)));
    assert_eq!(screen.cell_of(&text, 7), Some((0, 5)));
    assert_eq!(screen.cell_of(&text, 700), Some((0, 5)));
}

/// 見えていない所は `None`: 一番上より上・画面の下・行の続きの段が画面の下に切れている所
#[test]
fn cell_of_is_none_outside_the_screen() {
    // 0 行目は 3 段（4 列で 10 字）、あとは 1 段ずつ
    let text = StringText::new("abcdefghij\nx\ny\nz");
    let mut screen = Screen::new(2, wrap(4, 8));
    // 見えているのは abcd と efgh。続きの段の ij と、行の終わりは見えていない
    assert_eq!(screen.cell_of(&text, 7), Some((1, 3)));
    assert_eq!(screen.cell_of(&text, 8), None);
    assert_eq!(screen.cell_of(&text, 10), None);
    assert_eq!(screen.cell_of(&text, 11), None);
    screen.scroll_by(&text, 2);
    // 見えているのは ij と x
    assert_eq!(screen.cell_of(&text, 7), None);
    assert_eq!(screen.cell_of(&text, 8), Some((0, 0)));
    assert_eq!(screen.cell_of(&text, 10), Some((0, 2)));
    assert_eq!(screen.cell_of(&text, 11), Some((1, 0)));
    assert_eq!(screen.cell_of(&text, 13), None);
}

/// 空のテキスト・改行で終わるテキスト: 空の行も 1 段として描く
#[test]
fn empty_lines_are_rows() {
    let screen = Screen::new(4, wrap(80, 8));
    let row = |line, bytes| ShownRow {
        line,
        first: true,
        bytes,
        column: 0,
    };
    let empty = StringText::new("");
    assert_eq!(screen.shown_rows(&empty), [row(0, 0..0)]);
    assert_eq!(screen.cell_of(&empty, 0), Some((0, 0)));
    assert_eq!(screen.viewport(&empty).visible_lines, Some(0..=0));
    let text = StringText::new("a\n\nb\n");
    assert_eq!(
        screen.shown_rows(&text),
        [row(0, 0..1), row(1, 2..2), row(2, 3..4), row(3, 5..5)]
    );
    assert_eq!(screen.cell_of(&text, 2), Some((1, 0)));
    assert_eq!(screen.cell_of(&text, 5), Some((3, 0)));
}

/// 大きさを替えると、一番上の行は保ち、その行の 1 段目に戻る
#[test]
fn resize_keeps_the_top_line() {
    let text = StringText::new("abcdefghij\nklmnopqrst\nu");
    let mut screen = Screen::new(3, wrap(4, 8));
    screen.scroll_by(&text, 4);
    assert_eq!(screen.shown_rows(&text)[0].bytes, 15..19);
    screen.resize(2, wrap(6, 4));
    assert_eq!(screen.wrap(), wrap(6, 4));
    let shown = screen.shown_rows(&text);
    assert_eq!(shown.len(), 2);
    assert_eq!(
        (shown[0].line, shown[0].first, shown[0].bytes.clone()),
        (1, true, 11..17)
    );
}

/// 段の数は、作ったとき・大きさを替えたときに渡した数（0 なら 1）
#[test]
fn rows_reads_the_given_size() {
    let mut screen = Screen::new(5, wrap(4, 8));
    assert_eq!(screen.rows(), 5);
    screen.resize(0, wrap(4, 8));
    assert_eq!(screen.rows(), 1);
    screen.resize(22, wrap(4, 8));
    assert_eq!(screen.rows(), 22);
    assert_eq!(Screen::new(0, wrap(4, 8)).rows(), 1);
}
