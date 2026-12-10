//! 画面の絵（[`Picture`]）: 端末のセルに描く前の、純粋な形。
//!
//! 上から本文と、一番下の段のステータスバー（色・行番号の帯はまだない）。状態機械（[`App`]）を読んで作る。
//! 本文は Core の [`Screen`] が決めた段（[`ShownRow`](zz_core::vim::ShownRow)）を、書記素ごとに「描く字と幅」の
//! 並びにする。幅を決めるのは Core の数え方（[`grapheme_width`]）だけ（ratatui の数え方に任せない。折り返し・
//! カーソルの位置と画面を合わせる）。
//!
//! 見え方は Neovim に合わせる: 段の終わりに収まらない幅の広い字は次の段へ送り、空いた最後の列に `>` を描く。
//! テキストの終わりより下の段の頭には `~` を描く（空の行と見分ける）。
//!
//! ファイルの中の制御文字は端末に流さない（エスケープシーケンスで、端末の題・クリップボード・色を書き換え
//! られる）。制御文字と、幅のない字だけの書記素は、置き換えの 1 字にする。ステータスバーに出す名前・知らせ・
//! コマンドラインの文字も、本文と同じ所（`row`）を通す。

use unicode_segmentation::UnicodeSegmentation as _;
use zz_core::layout::invisibles::Invisible;
use zz_core::text::TextSource;
use zz_core::text::shorten::display_width;
use zz_core::vim::{GraphemeWrap, Screen, grapheme_width};

use crate::app::App;

/// 絵の字がない制御文字と、幅のない字だけの書記素の代わりに描く字（幅 1）
const REPLACEMENT: char = '\u{FFFD}';

/// 段に収まらない幅の広い字の代わりに、段の最後の列に描く印（Neovim と同じ）
const DOES_NOT_FIT: &str = ">";

/// テキストの終わりより下の段の頭に描く印（Neovim と同じ）
const PAST_THE_END: &str = "~";

/// ステータスバーに入りきらないとき、右を切った所（最後の列）に描く印（幅 1）
const CUT_OFF: &str = "…";

/// 画面の絵
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// 上から順の段（数は画面の高さ。幅か高さが 0 なら空）。どの段も、字の幅を足すと画面の幅になる
    pub rows: Vec<Vec<Glyph>>,
    /// 端末の本物のカーソル。見えていなければ `None`
    pub cursor: Option<Cursor>,
    /// Vim の `Q` で置いたカーソルのうち、見えているもののセル（上からの段・左からの列）。字を反転して描く
    pub placed: Vec<(usize, usize)>,
}

/// 描く字 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    /// 描く書記素（制御文字を含まない）
    pub text: String,
    /// 見た目の幅（1 以上。2 以上なら、右のセルまで覆う）
    pub width: usize,
}

/// 本物のカーソルを置くセル（上からの段・左からの列。どちらも 0 始まり）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    /// このセルに置く
    At { row: usize, column: usize },
    /// 一番下の段をちょうど埋めた行の終わり。Neovim と同じく次の段の頭に置きたいが、画面に次の段がない
    /// （Shell が 1 段スクロールして描き直す）。持っているセルは、描き直せないときに置く所（その段の最後の列）
    BelowTheBottom { row: usize, column: usize },
}

impl Glyph {
    /// 1 セルの字
    fn narrow(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            width: 1,
        }
    }

    /// 空白 1 つ
    fn blank() -> Self {
        Self::narrow(" ")
    }
}

/// 画面全体の絵: 本文と、高さ 2 以上ならその下のステータスバー。コマンドラインと問いの間は、カーソルを
/// ステータスバーの打った文字の後ろに置く。幅か高さが 0 の端末には何も描かない
#[must_use]
pub fn of(app: &App) -> Picture {
    let (columns, rows) = app.size();
    if columns == 0 || rows == 0 {
        return Picture {
            rows: Vec::new(),
            cursor: None,
            placed: Vec::new(),
        };
    }
    let mut picture = body(app.text(), app.screen(), app.cursor());
    picture.placed = placed_cells(app.text(), app.screen(), app.placed_cursors());
    if app.shows_status_bar() {
        let (bar, cursor) = status_bar(app, columns, app.screen().wrap().tab_width);
        picture.rows.push(bar);
        if let Some(column) = cursor {
            let row = picture.rows.len() - 1;
            picture.cursor = Some(Cursor::At { row, column });
        }
    }
    picture
}

/// ステータスバーの段と、そこに置くカーソルの列（コマンドラインと問いの間だけ）。
///
/// 問い・コマンドライン（`:` と打った文字列）は、それだけを出す。ふだんは左にモード・ファイルの名前（保存して
/// いない変更があれば後ろに `[+]`）・マクロの記録・打ちかけのキーと知らせ、右に `行:列`。入らなければ右を落とし、
/// 左も入りきらなければ右を切って最後の列に `…` を描く
fn status_bar(app: &App, columns: usize, tab_width: usize) -> (Vec<Glyph>, Option<usize>) {
    let typed = app.question().or_else(|| {
        app.command_line()
            .map(|(kind, typed)| format!("{}{typed}", kind.symbol()))
    });
    if let Some(typed) = typed {
        let width: usize = measured(&typed, 0, tab_width).map(|(_, width)| width).sum();
        let cursor = width.min(columns - 1);
        return (row(&typed, 0, columns, tab_width, false), Some(cursor));
    }
    let mut name = app.file_name();
    if app.has_unsaved_changes() {
        name.push_str(" [+]");
    }
    let recording = app
        .recording_macro()
        .map(|register| format!("Recording @{register}"));
    let pending = app.pending_keys();
    let notice = app.notice().map(|(text, _)| text.to_owned());
    let left = [
        Some(app.mode().display_name().to_owned()),
        Some(name),
        recording,
        Some(pending),
        notice,
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("  ");
    let (line, column) = app.position();
    let right = format!("{line}:{column}");
    let width =
        |text: &str| -> usize { measured(text, 0, tab_width).map(|(_, width)| width).sum() };
    let (left_width, right_width) = (width(&left), width(&right));
    let bar = if left_width + 2 + right_width <= columns {
        let gap = " ".repeat(columns - left_width - right_width);
        format!("{left}{gap}{right}")
    } else {
        left
    };
    let mut glyphs = row(&bar, 0, columns, tab_width, false);
    if left_width > columns {
        cut_off(&mut glyphs, columns);
    }
    (glyphs, None)
}

/// 入りきらなかった段の右を切り、最後の列に `…` を描く（幅の和は `columns` のまま。幅の広い字が最後の列に
/// かかれば、その字ごと落として空白で埋める）。`columns` は 1 以上
fn cut_off(glyphs: &mut Vec<Glyph>, columns: usize) {
    let mut used: usize = glyphs.iter().map(|glyph| glyph.width).sum();
    while used >= columns
        && let Some(last) = glyphs.pop()
    {
        used -= last.width;
    }
    glyphs.extend(std::iter::repeat_n(Glyph::blank(), columns - 1 - used));
    glyphs.push(Glyph::narrow(CUT_OFF));
}

/// 本文の絵。`screen` の段を上から全部描き（テキストの終わりより下の段は `~`）、テキストの中の `cursor`
/// （バイト）に本物のカーソルを置く。幅は `screen` の折り返しの列数。
///
/// 段をちょうど埋めた行の終わりにカーソルがあるとき（[`Screen::cell_of`] の列が幅に届く）は、Neovim と同じく
/// 次の段の頭に置く（Insert モードで次に打つ字が出る所）。次の段が画面にない（一番下の段）ときは
/// [`Cursor::BelowTheBottom`]
pub fn body<T: TextSource + ?Sized>(text: &T, screen: &Screen, cursor: usize) -> Picture {
    let GraphemeWrap { columns, tab_width } = screen.wrap();
    let height = screen.rows();
    let mut rows: Vec<Vec<Glyph>> = screen
        .shown_rows(text)
        .iter()
        .map(|shown| {
            let content = text.slice(shown.bytes.clone());
            let wrapped = wrapped_before_a_glyph(text, shown.bytes.end);
            row(&content, shown.column, columns, tab_width, wrapped)
        })
        .collect();
    rows.resize(height, past_the_end(columns));
    let cursor = screen
        .cell_of(text, cursor)
        .and_then(|cell| cursor_cell(cell, columns, height));
    Picture {
        rows,
        cursor,
        placed: Vec::new(),
    }
}

/// 置いたカーソル `placed`（昇順のバイト）のうち、`screen` に見えているもののセル。段の幅に届く列（行の終わりを
/// ちょうど埋めた段の後ろ）は描かない
fn placed_cells<T: TextSource + ?Sized>(
    text: &T,
    screen: &Screen,
    placed: &[usize],
) -> Vec<(usize, usize)> {
    let shown = screen.shown_rows(text);
    let (Some(first), Some(last)) = (shown.first(), shown.last()) else {
        return Vec::new();
    };
    let (start, end) = (first.bytes.start, last.bytes.end);
    let columns = screen.wrap().columns;
    placed[placed.partition_point(|&at| at < start)..placed.partition_point(|&at| at <= end)]
        .iter()
        .filter_map(|&at| screen.cell_of(text, at))
        .filter(|&(_, column)| column < columns)
        .collect()
}

/// [`Screen::cell_of`] の位置を、幅 `columns`・高さ `height` の画面のセルにする（決め方は [`body`]）
fn cursor_cell((row, column): (usize, usize), columns: usize, height: usize) -> Option<Cursor> {
    if columns == 0 || row >= height {
        None
    } else if column < columns {
        Some(Cursor::At { row, column })
    } else if row + 1 < height {
        Some(Cursor::At {
            row: row + 1,
            column: 0,
        })
    } else {
        Some(Cursor::BelowTheBottom {
            row,
            column: columns - 1,
        })
    }
}

/// `end`（段の終わり）のあとに、同じ行の字（タブでない）が続くか。続くなら、その字が段に収まらずに次の段へ
/// 送られた所（Core の折り返しは、収まらない字の前でだけ段を分ける）
fn wrapped_before_a_glyph<T: TextSource + ?Sized>(text: &T, end: usize) -> bool {
    // 字 1 つは多くて 4 バイト（字の途中で切れた所は、`slice` が字の頭に丸める）
    let next = text.slice(end..end.saturating_add(4)).chars().next();
    next.is_some_and(|ch| ch != '\n' && ch != '\t')
}

/// テキストの終わりより下の段（頭に `~`、あとは空白）
fn past_the_end(columns: usize) -> Vec<Glyph> {
    let mut glyphs = vec![Glyph::blank(); columns];
    if let Some(first) = glyphs.first_mut() {
        *first = Glyph::narrow(PAST_THE_END);
    }
    glyphs
}

/// 1 段の字の並び（幅の和はちょうど `columns`）。`content` は段の中身、`column` は段の頭の、行頭からの見た目の列、
/// `wrapped` は段のあとに同じ行の字が続くか。
///
/// タブは幅の分の空白で、収まる分だけ描く。幅の広い字が段に収まらない（次の段へ送られた・列数より広い字が
/// 段の頭にある）ときは、空いた最後の列に `>` を描く
fn row(
    content: &str,
    column: usize,
    columns: usize,
    tab_width: usize,
    wrapped: bool,
) -> Vec<Glyph> {
    let mut glyphs = Vec::with_capacity(columns);
    let mut used = 0;
    let mut cut = wrapped;
    for (grapheme, width) in measured(content, column, tab_width) {
        let room = columns - used;
        if grapheme == "\t" {
            let spaces = width.min(room);
            glyphs.extend(std::iter::repeat_n(Glyph::blank(), spaces));
            used += spaces;
            if width > room {
                break;
            }
        } else if width > room {
            cut = true;
            break;
        } else {
            match replacement(grapheme) {
                // 置き換えの字は幅 1。書記素の幅が広ければ、残りは空白
                Some(symbol) => {
                    glyphs.push(Glyph::narrow(&symbol.to_string()));
                    glyphs.extend(std::iter::repeat_n(Glyph::blank(), width - 1));
                }
                None => glyphs.push(Glyph {
                    text: grapheme.to_owned(),
                    width,
                }),
            }
            used += width;
        }
    }
    glyphs.extend(std::iter::repeat_n(Glyph::blank(), columns - used));
    if cut
        && used < columns
        && let Some(last) = glyphs.last_mut()
    {
        *last = Glyph::narrow(DOES_NOT_FIT);
    }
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

/// 段の書記素と、それぞれの見た目の幅（Core の数え方。タブの幅は行頭からの通しの列で決まるので、段の頭の列
/// `column` から数える）
fn measured(content: &str, column: usize, tab_width: usize) -> impl Iterator<Item = (&str, usize)> {
    let tab_width = tab_width.max(1);
    content
        .graphemes(true)
        .scan(column, move |column, grapheme| {
            let width = grapheme_width(grapheme, *column, tab_width);
            *column += width;
            Some((grapheme, width))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use zz_core::text::StringText;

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
        body(&text, &Screen::new(height, wrap(columns, 4)), cursor)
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
            let measured: Vec<(&str, usize)> = measured(content, column, 4).collect();
            assert_eq!(measured, expected, "{content:?} {column}");
        }
    }

    /// 制御文字は絵の字（C0・DEL）か置き換えの字（C1）、幅のない字だけの書記素も置き換えの字。端末に流さない
    #[test]
    fn control_characters_are_drawn_as_symbols() {
        let drawn = picture("\u{1b}[31m\u{7f}\u{9b}\u{200b}\r", 10, 1, 0);
        assert_eq!(texts(&drawn), ["␛[31m␡\u{fffd}\u{fffd}␍ "]);
        assert!(drawn.rows[0].iter().all(|glyph| glyph.width == 1));
    }

    /// 全角は幅 2 の字 1 つ、タブは幅の分の空白。段の終わりより右は空白
    #[test]
    fn wide_characters_and_tabs_fill_cells() {
        let drawn = picture("あa\tb\nc", 8, 2, 0);
        assert_eq!(texts(&drawn), ["あa b   ", "c       "]);
        let widths: Vec<usize> = drawn.rows[0].iter().map(|glyph| glyph.width).collect();
        assert_eq!(widths, [2, 1, 1, 1, 1, 1, 1]);
    }

    /// 段に収まらない幅の広い字は、次の段へ送って空いた最後の列に `>`（Neovim と同じ）。列数より広い字が段の
    /// 頭にあれば、その段に `>`。タブは送っても `>` を描かず、列数より広ければ収まる分だけ空白
    #[test]
    fn wide_characters_that_do_not_fit_leave_a_mark() {
        let rows: [(&str, usize, usize, &[&str]); 7] = [
            ("aaaあb", 4, 2, &["aaa>", "あb "]),
            // 送った字が画面の下にあっても印は出す
            ("aaaあb", 4, 1, &["aaa>"]),
            // 段がちょうど埋まったら印はない
            ("abcあ", 3, 2, &["abc", "あ "]),
            // タブは送っても印はない
            ("aa\tb", 3, 2, &["aa ", "  b"]),
            ("あb", 1, 2, &[">", "b"]),
            ("\tb", 2, 2, &["  ", "b "]),
            // 行の終わりの空きには印はない
            ("aaa\nあ", 4, 2, &["aaa ", "あ  "]),
        ];
        for (text, columns, height, expected) in rows {
            assert_eq!(
                texts(&picture(text, columns, height, 0)),
                expected,
                "{text:?} {columns}x{height}"
            );
        }
    }

    /// テキストの終わりより下の段は、頭に `~`（空の行と見分ける。Neovim と同じ）。最後の段まで下げても同じ
    #[test]
    fn rows_past_the_end_start_with_a_tilde() {
        assert_eq!(texts(&picture("a", 3, 3, 0)), ["a  ", "~  ", "~  "]);
        assert_eq!(texts(&picture("", 3, 2, 0)), ["   ", "~  "]);
        assert_eq!(texts(&picture("a\n\nb", 2, 4, 0)), ["a ", "  ", "b ", "~ "]);
        let text = StringText::new("a\nb");
        let mut screen = Screen::new(3, wrap(3, 4));
        screen.scroll_by(&text, 1);
        assert_eq!(texts(&body(&text, &screen, 0)), ["b  ", "~  ", "~  "]);
    }

    /// 置いたカーソル: 見えている段にあるものだけ、`cell_of` のセル（折り返した段・全角のあとも）
    #[test]
    fn placed_cursors_are_the_cells_of_the_shown_rows() {
        let text = StringText::new("abc\nあいうえ\nghi");
        let mut screen = Screen::new(3, wrap(4, 4));
        let placed = [1, 4, 10, 17];
        assert_eq!(
            placed_cells(&text, &screen, &placed),
            [(0, 1), (1, 0), (2, 0)]
        );
        screen.scroll_by(&text, 2);
        assert_eq!(placed_cells(&text, &screen, &placed), [(0, 0), (1, 0)]);
        assert_eq!(placed_cells(&text, &screen, &[]), []);
    }

    /// カーソル: ふつうは `cell_of` の位置。段をちょうど埋めた行の終わりは、Neovim と同じく次の段の頭。
    /// 次の段が画面にないときは、一番下の段の下に置きたいことを返す（Shell が 1 段スクロールする）
    #[test]
    fn the_cursor_after_a_full_row_goes_to_the_next_row() {
        let at = |row, column| Some(Cursor::At { row, column });
        let below = |row, column| Some(Cursor::BelowTheBottom { row, column });
        let rows = [
            // (テキスト, 列数, 高さ, カーソル, セル)
            ("abc", 4, 2, 1, at(0, 1)),
            ("abc", 4, 2, 3, at(0, 3)),
            ("abcd\nxy", 4, 2, 4, at(1, 0)),
            ("abcdef", 4, 3, 4, at(1, 0)),
            ("abcd", 4, 2, 4, at(1, 0)),
            ("abcd", 4, 1, 4, below(0, 3)),
            ("abcd\nxy", 4, 1, 4, below(0, 3)),
            ("ab\nabcd", 4, 2, 7, below(1, 3)),
            ("あい", 4, 2, 6, at(1, 0)),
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
        /// どの画面でも: 段の数は高さ（0 なら 1）、どの段も幅の和は列数、字は幅 1 以上で制御文字を含まない、カーソルは画面の中。
        /// テキストの終わりより下の段は `~` で始まる。見えている書記素の `cell_of` の位置には字の頭があり、ふつうの
        /// 字ならその書記素そのもの（段に収まらない広い字だけは空白か `>`）
        #[test]
        fn pictures_agree_with_the_screen(
            text in any_text(),
            columns in 0_usize..10,
            rows in 0_usize..6,
            tab_width in 0_usize..6,
            scroll in 0_isize..4,
            cursor in 0_usize..80,
        ) {
            let source = StringText::new(text.clone());
            let mut screen = Screen::new(rows, wrap(columns, tab_width));
            screen.scroll_by(&source, scroll);
            let drawn = body(&source, &screen, cursor);
            let height = rows.max(1);
            prop_assert_eq!(drawn.rows.len(), height);
            for row in &drawn.rows {
                prop_assert_eq!(row.iter().map(|glyph| glyph.width).sum::<usize>(), columns);
                for glyph in row {
                    prop_assert!(glyph.width >= 1);
                    prop_assert!(!glyph.text.contains(char::is_control), "{:?}", glyph);
                }
            }
            match drawn.cursor {
                Some(Cursor::At { row, column }) => {
                    prop_assert!(row < height && column < columns);
                }
                Some(Cursor::BelowTheBottom { row, column }) => {
                    prop_assert!(row + 1 == height && column + 1 == columns);
                }
                None => {}
            }
            // テキストの終わりより下の段は `~` で始まる
            let shown = screen.shown_rows(&source).len();
            for row in drawn.rows.iter().skip(shown) {
                prop_assert!(row.first().is_none_or(|glyph| glyph.text == "~"));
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
                    prop_assert!(shown == " " || shown == ">", "{:?} at {}: {:?}", grapheme, offset, shown);
                    prop_assert!(column + display_width(grapheme) > columns);
                }
            }
        }
    }
}
