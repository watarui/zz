//! シナリオ（`scene-player` の feature）が、本文の行と桁・表のセルを押す所をテキストのタブに聞き、本文と入力欄に
//! 文字を入れる。
//!
//! 本文に文字を入れる入口は、OS の日本語入力と同じく、テキストのタブの IME の受け口（`EntityInputHandler`）。受け口を
//! 登録するのは文字を打てる間（Insert モード・置換モード・Vim を切っているとき。[`TextTab::takes_text_input`]）
//! だけなので、Normal モードの本文には入れられない（シナリオは止まる）。

use gpui_kit::base::input::InputState;
use gpui_kit::{App, ElementId, Entity, EntityInputHandler, Pixels, Point, Window};
use zz_core::sheet::CellPos;
use zz_core::text::TextSource as _;

use super::TextTab;
use super::body::Body;
use crate::table_pane::{TableOwner as _, cell_id};

impl TextTab {
    /// 本文の `line` 行目の `column` 桁目（どちらも 1 から。桁は文字で数え、行の終わりの次の桁まで）の文字の左の端の
    /// 少し右（ウインドウの座標）。表・プレビューを出している・行や桁がない・本文の見えている所の外なら `Err`（押しても
    /// 思った所に当たらない）
    pub(crate) fn line_point(
        &self,
        line: usize,
        column: usize,
        cx: &App,
    ) -> Result<Point<Pixels>, String> {
        match self.body {
            Body::Text => {}
            Body::Table(_) => return Err(format!("line {line}: the tab shows a table")),
            Body::Preview(_) => return Err(format!("line {line}: the tab shows the preview")),
        }
        let text = self.editor.text();
        let count = text.line_count();
        let Some(index) = line.checked_sub(1).filter(|index| *index < count) else {
            return Err(format!("line {line}: the text has {count} lines"));
        };
        let line_text = text.line(index);
        let length = line_text.chars().count();
        let Some(skip) = column.checked_sub(1).filter(|skip| *skip <= length) else {
            return Err(format!(
                "line {line} column {column}: the line has {length} characters"
            ));
        };
        let offset = text.line_start(index)
            + line_text
                .chars()
                .take(skip)
                .map(char::len_utf8)
                .sum::<usize>();
        // 描いた画面の行で探し、押したときと同じ決め方でその桁に当たるかを確かめる（横にスクロールしていると、行番号
        // の欄に重なるか本文の外になる）
        let pane = self.text_screen.pane().read(cx);
        pane.point_of(offset)
            .filter(|at| pane.offset_of_point(*at) == Some(offset))
            .ok_or_else(|| {
                if column == 1 {
                    format!("line {line} is out of the view")
                } else {
                    format!("line {line} column {column} is out of the view")
                }
            })
    }

    /// 表のセル（`B3` の形）の要素の id と、見出しに隠れずに見える上の境（ウインドウの座標）。表を出していない・
    /// 名前が読めないなら `Err`
    pub(crate) fn cell_element(&self, name: &str, cx: &App) -> Result<(ElementId, Pixels), String> {
        let Some(table) = self.table() else {
            return Err(format!("cell {name}: the tab does not show a table"));
        };
        let pos = CellPos::parse_a1(name)
            .ok_or_else(|| format!("cell {name:?} is not a cell name like B3"))?;
        Ok((cell_id(pos), table.read(cx).uncovered_top(pos.row, cx)))
    }

    /// 文字を本文に入れる。日本語入力で確定した文字と同じ入口（IME の受け口の `replace_text_in_range` に範囲なしで
    /// 渡す）なので、キーの割り当ても Vim のキーも通らない。本文の画面にフォーカスがない（検索バー・パレット・表の
    /// セルなど）か、本文が文字を受けない（Normal モード・読み取り専用）なら `Err`
    pub(crate) fn type_text(
        this: &Entity<Self>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        if !this.read(cx).has_focus(window, cx) {
            return Err("text: the text of the selected tab does not have the focus".to_string());
        }
        if !this.read(cx).takes_text_input() {
            return Err(
                "text: the text of the selected tab does not take text (Normal mode or read-only)"
                    .to_string(),
            );
        }
        this.update(cx, |tab, cx| {
            tab.replace_text_in_range(None, text, window, cx);
        });
        Ok(())
    }

    /// 日本語入力の変換の途中の文字を、フォーカスのある入力欄に入れる（OS の日本語入力と同じ入口:
    /// `replace_and_mark_text_in_range` に範囲なしで渡し、今の変換の途中の文字か選択を置き換える。空なら変換を
    /// やめる）。入れられる入力欄（[`Self::focused_input`]）にフォーカスがなければ `Err`
    pub(crate) fn compose(
        this: &Entity<Self>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        Self::focused_input(this, window, cx)
            .ok_or_else(|| no_input_for("preedit"))?
            .put(text, Ime::Preedit, window, cx);
        Ok(())
    }

    /// 日本語入力で確定した文字を、フォーカスのある入力欄に入れる（OS の日本語入力と同じ入口: `replace_text_in_range`
    /// に範囲なしで渡し、今の変換の途中の文字か選択を置き換える）。入れられる入力欄（[`Self::focused_input`]）に
    /// フォーカスがなければ `Err`
    pub(crate) fn commit(
        this: &Entity<Self>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        Self::focused_input(this, window, cx)
            .ok_or_else(|| no_input_for("commit"))?
            .put(text, Ime::Commit, window, cx);
        Ok(())
    }

    /// フォーカスのある、シナリオが日本語入力の文字を入れられる入力欄（文字を受ける本文・検索バーの 2 つの欄）。
    /// ほか（Normal モードの本文・表のセル・絞り込み・並べ替え・パレット・ウインドウの問いなど）なら `None`
    fn focused_input(this: &Entity<Self>, window: &Window, cx: &App) -> Option<TextInput> {
        let tab = this.read(cx);
        if tab.has_focus(window, cx) {
            return tab
                .takes_text_input()
                .then(|| TextInput::Body(this.clone()));
        }
        tab.find
            .focused_input(window, cx)
            .map(|input| TextInput::Line(input.clone()))
    }
}

/// 日本語入力が入れるもの
#[derive(Clone, Copy)]
enum Ime {
    /// 変換の途中の文字（下線の付いた、確定する前の文字）
    Preedit,
    /// 確定した文字
    Commit,
}

/// シナリオが日本語入力の文字を入れられる入力欄
enum TextInput {
    /// 本文（テキストのタブの IME の受け口）
    Body(Entity<TextTab>),
    /// 1 行の入力欄（検索バーの検索欄・置換欄）
    Line(Entity<InputState>),
}

impl TextInput {
    /// `text` を `ime` として入れる
    fn put(&self, text: &str, ime: Ime, window: &mut Window, cx: &mut App) {
        match self {
            Self::Body(input) => put_by_ime(input, text, ime, window, cx),
            Self::Line(input) => put_by_ime(input, text, ime, window, cx),
        }
    }
}

/// 入力欄に、範囲なしで（今の変換の途中の文字か選択を置き換えて）`text` を `ime` として入れる
fn put_by_ime<T: EntityInputHandler>(
    input: &Entity<T>,
    text: &str,
    ime: Ime,
    window: &mut Window,
    cx: &mut App,
) {
    input.update(cx, |state, cx| match ime {
        Ime::Preedit => state.replace_and_mark_text_in_range(None, text, None, window, cx),
        Ime::Commit => state.replace_text_in_range(None, text, window, cx),
    });
}

/// 日本語入力の文字を入れられる入力欄にフォーカスがないときの文（`step` は手順の名前）
fn no_input_for(step: &str) -> String {
    format!(
        "{step}: no input that takes text has the focus (the text in a mode that takes text, or the \
         find bar)"
    )
}
