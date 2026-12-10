//! 画面の絵（[`Picture`]）: 端末のセルに描く前の、純粋な形。
//!
//! 今は本文だけ（色・行番号の帯・ステータスバーはまだない）。本文は Core の [`Screen`] が決めた段
//! （[`ShownRow`]）を、書記素ごとに「描く字と幅」の並びにする。幅を決めるのは Core の数え方だけ（ratatui の
//! 数え方に任せない。折り返し・カーソルの位置と画面を合わせる）。
//!
//! ファイルの中の制御文字は端末に流さない（エスケープシーケンスで、端末の題・クリップボード・色を書き換え
//! られる）。制御文字と、幅のない字だけの書記素は、置き換えの 1 字にする。

use unicode_segmentation::UnicodeSegmentation as _;
use zz_core::layout::invisibles::Invisible;
use zz_core::text::shorten::display_width;
use zz_core::text::{StringText, TextSource};
use zz_core::vim::{GraphemeWrap, Screen, ShownRow};

/// 絵の字がない制御文字と、幅のない字だけの書記素の代わりに描く字（幅 1）
const REPLACEMENT: char = '\u{FFFD}';

/// 画面の絵
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// 上から順の段（数は画面の高さ）。どの段も、字の幅を足すと画面の幅になる
    pub rows: Vec<Vec<Glyph>>,
    /// 端末の本物のカーソルを置くセル（上からの段・左からの列。どちらも 0 始まり）。置けなければ `None`
    pub cursor: Option<(usize, usize)>,
}

/// 描く字 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    /// 描く書記素（制御文字を含まない）
    pub text: String,
    /// 見た目の幅（1 以上。2 以上なら、右のセルまで覆う）
    pub width: usize,
}

impl Glyph {
    /// 空白 1 つ
    fn blank() -> Self {
        Self {
            text: " ".to_owned(),
            width: 1,
        }
    }
}

/// 本文の絵。`screen` の段を上から `height` 段描き（テキストの終わりより下は空白）、テキストの中の `cursor`
/// （バイト）に本物のカーソルを置く。幅は `screen` の折り返しの列数。
///
/// 段をちょうど埋めた行の終わりにカーソルがあるとき（[`Screen::cell_of`] の列が幅に届く）は、Neovim と同じく
/// 次の段の頭に置く（Insert モードで次に打つ字が出る所）。次の段が画面にない（一番下の段）ときは、その段の
/// 最後の列に置く（画面の外には置かない）
pub fn body<T: TextSource + ?Sized>(
    text: &T,
    screen: &Screen,
    cursor: usize,
    height: usize,
) -> Picture {
    let GraphemeWrap { columns, tab_width } = screen.wrap();
    let mut rows: Vec<Vec<Glyph>> = screen
        .shown_rows(text)
        .iter()
        .take(height)
        .map(|shown| {
            let content = text.slice(shown.bytes.clone());
            row(&content, shown.column, columns, tab_width)
        })
        .collect();
    rows.resize(height, vec![Glyph::blank(); columns]);
    let cursor = screen
        .cell_of(text, cursor)
        .and_then(|cell| cursor_cell(cell, columns, height));
    Picture { rows, cursor }
}

/// [`Screen::cell_of`] の位置を、幅 `columns`・高さ `height` の画面のセルにする（決め方は [`body`]）
fn cursor_cell(
    (row, column): (usize, usize),
    columns: usize,
    height: usize,
) -> Option<(usize, usize)> {
    if columns == 0 || row >= height {
        None
    } else if column < columns {
        Some((row, column))
    } else if row + 1 < height {
        Some((row + 1, 0))
    } else {
        Some((row, columns - 1))
    }
}

/// 1 段の字の並び（幅の和はちょうど `columns`）。`content` は段の中身、`column` は段の頭の、行頭からの見た目の列。
///
/// 段に収まらない字（列数より広い字が段の頭にあるとき）は描かない。タブは幅の分の空白で、収まる分だけ描く
fn row(content: &str, column: usize, columns: usize, tab_width: usize) -> Vec<Glyph> {
    let mut glyphs = Vec::with_capacity(columns);
    let mut used = 0;
    for (grapheme, width) in measured(content, column, tab_width) {
        let room = columns - used;
        if grapheme == "\t" {
            let spaces = width.min(room);
            glyphs.extend(std::iter::repeat_n(Glyph::blank(), spaces));
            used += spaces;
        } else if width <= room {
            match replacement(grapheme) {
                // 置き換えの字は幅 1。書記素の幅が広ければ、残りは空白
                Some(symbol) => {
                    glyphs.push(Glyph {
                        text: symbol.to_string(),
                        width: 1,
                    });
                    glyphs.extend(std::iter::repeat_n(Glyph::blank(), width - 1));
                }
                None => glyphs.push(Glyph {
                    text: grapheme.to_owned(),
                    width,
                }),
            }
            used += width;
        }
        if width > room {
            break;
        }
    }
    glyphs.extend(std::iter::repeat_n(Glyph::blank(), columns - used));
    glyphs
}

/// 書記素の代わりに描く字。制御文字（C0・C1・DEL）は `layout::invisibles` の絵の字（`␛` など。絵がなければ
/// 置き換えの字）、幅のない字だけの書記素は置き換えの字。そのまま描くものは `None`（タブは呼ぶ前に除く）
fn replacement(grapheme: &str) -> Option<char> {
    let mut chars = grapheme.chars();
    if let (Some(ch), None) = (chars.next(), chars.next())
        && let Some(invisible @ Invisible::Control(_)) = Invisible::classify(ch)
    {
        return Some(invisible.symbol());
    }
    (grapheme.contains(char::is_control) || display_width(grapheme) == 0).then_some(REPLACEMENT)
}

/// 段の書記素と、それぞれの見た目の幅（Core の数え方: タブは行頭からの通しの列で決まり、ほかは 1 か 2）。
///
/// Core の書記素の幅の関数（`grapheme_width`）はまだ Core の外から呼べないので、Core の [`Screen`] に数えさせる:
/// 1 列ずつ折り返すと書記素 1 つが 1 段になり、段の頭の列（[`ShownRow::column`]）の差が幅になる（最後の書記素は
/// [`Screen::cell_of`] の行の終わりの列まで）。タブの幅が変わらないよう、段の頭の列をタブの幅で割った余りの数
/// だけ、幅 1 の字を前に置いて数える。置く字は制御文字（前後で必ず書記素が切れるので、段の頭の結合文字と
/// 1 つにならない）
fn measured(content: &str, column: usize, tab_width: usize) -> Vec<(&str, usize)> {
    let graphemes: Vec<&str> = content.graphemes(true).collect();
    if graphemes.is_empty() {
        return Vec::new();
    }
    let pad = column % tab_width.max(1);
    let probe = StringText::new(format!("{}{content}", "\u{0}".repeat(pad)));
    let screen = Screen::new(
        pad + graphemes.len(),
        GraphemeWrap {
            columns: 1,
            tab_width,
        },
    );
    let shown: Vec<ShownRow> = screen.shown_rows(&probe);
    let end = screen
        .cell_of(&probe, probe.len())
        .and_then(|(row, offset)| shown.get(row).map(|last| last.column + offset));
    let starts: Vec<usize> = shown
        .iter()
        .skip(pad)
        .map(|row| row.column)
        .chain(end)
        .collect();
    graphemes
        .into_iter()
        .enumerate()
        .map(|(index, grapheme)| {
            let width = match (starts.get(index), starts.get(index + 1)) {
                (Some(start), Some(next)) => next.saturating_sub(*start).max(1),
                _ => 1,
            };
            (grapheme, width)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn wrap(columns: usize, tab_width: usize) -> GraphemeWrap {
        GraphemeWrap { columns, tab_width }
    }

    /// 段ごとの字を、空白も含めてつないだもの（幅の広い字のあとの覆ったセルは書かない）
    fn texts(picture: &Picture) -> Vec<String> {
        picture
            .rows
            .iter()
            .map(|row| row.iter().map(|glyph| glyph.text.as_str()).collect())
            .collect()
    }

    fn picture(text: &str, columns: usize, height: usize, cursor: usize) -> Picture {
        let text = StringText::new(text);
        body(
            &text,
            &Screen::new(height, wrap(columns, 4)),
            cursor,
            height,
        )
    }

    /// 幅は Core の数え方: タブは行頭からの通しの列で決まり、全角・つながった絵文字は 2、結合文字は前の字と
    /// まとめて 1、制御文字・幅のない字も 1
    #[test]
    fn widths_follow_the_core_rules() {
        /// 段の中身・段の頭の列・書記素と幅
        type Case = (&'static str, usize, &'static [(&'static str, usize)]);
        let rows: &[Case] = &[
            ("a\tb", 0, &[("a", 1), ("\t", 3), ("b", 1)]),
            ("\t\t", 0, &[("\t", 4), ("\t", 4)]),
            // 続きの段: 段の頭の列が 6 なら、タブは 8 列目まで
            ("\tb", 6, &[("\t", 2), ("b", 1)]),
            ("\tb", 8, &[("\t", 4), ("b", 1)]),
            ("あい", 0, &[("あ", 2), ("い", 2)]),
            ("e\u{301}x", 0, &[("e\u{301}", 1), ("x", 1)]),
            (
                "👨\u{200d}👩\u{200d}👧",
                0,
                &[("👨\u{200d}👩\u{200d}👧", 2)],
            ),
            ("\u{1b}[", 0, &[("\u{1b}", 1), ("[", 1)]),
            ("\u{200b}", 0, &[("\u{200b}", 1)]),
            // タブのあとの段の頭が結合文字でも、前に置く字とまとまらない
            ("\u{301}x\t", 5, &[("\u{301}", 1), ("x", 1), ("\t", 1)]),
            ("", 3, &[]),
        ];
        for &(content, column, expected) in rows {
            assert_eq!(
                measured(content, column, 4),
                expected,
                "{content:?} {column}"
            );
        }
    }

    /// 制御文字は絵の字（C0・DEL）か置き換えの字（C1）、幅のない字だけの書記素も置き換えの字。端末に流さない
    #[test]
    fn control_characters_are_drawn_as_symbols() {
        let drawn = picture("\u{1b}[31m\u{7f}\u{9b}\u{200b}\r", 10, 1, 0);
        assert_eq!(texts(&drawn), ["␛[31m␡\u{fffd}\u{fffd}␍ "]);
        assert!(drawn.rows[0].iter().all(|glyph| glyph.width == 1));
    }

    /// 全角は幅 2 の字 1 つ、タブは幅の分の空白。段の終わりより右は空白、テキストの終わりより下の段も空白
    #[test]
    fn wide_characters_and_tabs_fill_cells() {
        let drawn = picture("あa\tb\n", 8, 3, 0);
        assert_eq!(texts(&drawn), ["あa b   ", "        ", "        "]);
        let widths: Vec<usize> = drawn.rows[0].iter().map(|glyph| glyph.width).collect();
        assert_eq!(widths, [2, 1, 1, 1, 1, 1, 1]);
    }

    /// 列数より広い字は描かない（1 列の画面の全角）。列数より広いタブは収まる分だけ
    #[test]
    fn glyphs_wider_than_the_screen_are_cut() {
        assert_eq!(texts(&picture("あb", 1, 2, 0)), [" ", "b"]);
        assert_eq!(texts(&picture("\tb", 2, 2, 0)), ["  ", "b "]);
    }

    /// カーソル: ふつうは `cell_of` の位置。段をちょうど埋めた行の終わりは、Neovim と同じく次の段の頭。
    /// 次の段が画面にないときは、その段の最後の列
    #[test]
    fn the_cursor_after_a_full_row_goes_to_the_next_row() {
        let rows = [
            // (テキスト, 列数, 高さ, カーソル, セル)
            ("abc", 4, 2, 1, Some((0, 1))),
            ("abc", 4, 2, 3, Some((0, 3))),
            ("abcd\nxy", 4, 2, 4, Some((1, 0))),
            ("abcdef", 4, 3, 4, Some((1, 0))),
            ("abcd", 4, 2, 4, Some((1, 0))),
            ("abcd", 4, 1, 4, Some((0, 3))),
            ("abcd\nxy", 4, 1, 4, Some((0, 3))),
            ("あい", 4, 2, 6, Some((1, 0))),
            // 見えていない
            ("a\nb\nc", 4, 2, 4, None),
            // 幅のない画面
            ("abc", 0, 2, 0, None),
        ];
        for (text, columns, height, cursor, expected) in rows {
            assert_eq!(
                picture(text, columns, height, cursor).cursor,
                expected,
                "{text:?} {columns}x{height} @{cursor}"
            );
        }
    }

    fn any_text() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec![
                "a", "b", " ", "あ", "\t", "\n", "e\u{301}", "\u{301}", "\u{1b}", "\u{9b}",
                "\u{7f}", "\u{200b}", "👍🏽", "🇯🇵", "\r",
            ]),
            0..40,
        )
        .prop_map(|parts| parts.concat())
    }

    /// 段 `row` の `column` 列を覆う字の、頭の列と字
    fn covering(row: &[Glyph], column: usize) -> Option<(usize, &str)> {
        let mut left = 0;
        for glyph in row {
            if column < left + glyph.width {
                return Some((left, glyph.text.as_str()));
            }
            left += glyph.width;
        }
        None
    }

    proptest! {
        /// どの画面でも: 段の数は高さ、どの段も幅の和は列数、字は幅 1 以上で制御文字を含まない、カーソルは画面の中。
        /// 見えている書記素の `cell_of` の位置には字の頭があり、ふつうの字ならその書記素そのもの（段に収まらない
        /// 広い字だけは空白）
        #[test]
        fn pictures_agree_with_the_screen(
            text in any_text(),
            columns in 0_usize..10,
            height in 0_usize..6,
            tab_width in 0_usize..6,
            scroll in 0_isize..4,
            cursor in 0_usize..80,
        ) {
            let source = StringText::new(text.clone());
            let mut screen = Screen::new(height, wrap(columns, tab_width));
            screen.scroll_by(&source, scroll);
            let drawn = body(&source, &screen, cursor, height);
            prop_assert_eq!(drawn.rows.len(), height);
            for row in &drawn.rows {
                prop_assert_eq!(row.iter().map(|glyph| glyph.width).sum::<usize>(), columns);
                for glyph in row {
                    prop_assert!(glyph.width >= 1);
                    prop_assert!(!glyph.text.contains(char::is_control), "{:?}", glyph);
                }
            }
            if let Some((row, column)) = drawn.cursor {
                prop_assert!(row < height && column < columns);
            }
            for (offset, grapheme) in text.grapheme_indices(true) {
                let Some((row, column)) = screen.cell_of(&source, offset) else {
                    continue;
                };
                if grapheme == "\n" || row >= height || column >= columns {
                    continue;
                }
                let Some((start, shown)) = covering(&drawn.rows[row], column) else {
                    return Err(TestCaseError::fail("no glyph at the cell"));
                };
                prop_assert_eq!(start, column, "{:?} at {}", grapheme, offset);
                if grapheme != "\t" && replacement(grapheme).is_none() && shown != grapheme {
                    prop_assert_eq!(shown, " ", "{:?} at {}", grapheme, offset);
                    prop_assert!(column + display_width(grapheme) > columns);
                }
            }
        }
    }
}
