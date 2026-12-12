//! 場面（`scene-player` の feature）が、本文の行と桁・表のセルを押す所をタブの画面に聞き、本文に文字を入れる

use gpui_kit::base::input::{EditorState, InputHitArea, InputState, RopeExt as _};
use gpui_kit::{
    App, ElementId, Entity, EntityInputHandler, Focusable as _, Pixels, Point, Window, point, px,
};
use zz_core::sheet::CellPos;

use super::DocumentView;
use super::table::cell_id;

/// 本文の桁を押す所を探すとき、その桁の縦棒からずらして試す幅（論理ピクセル。試す順）
const NUDGES: [f32; 4] = [1., -1., 2., -2.];

impl DocumentView {
    /// 本文の `line` 行目の `column` 桁目（どちらも 1 から。桁は文字で数え、行の終わりの次の桁まで）の文字の左の端
    /// （ウインドウの座標）。表表示・行や桁がない・本文の見えている所の外なら `Err`（押しても思った所に当たらない）
    pub(crate) fn line_point(
        &self,
        line: usize,
        column: usize,
        cx: &App,
    ) -> Result<Point<Pixels>, String> {
        if self.body.table().is_some() {
            return Err(format!("line {line}: the tab shows a table"));
        }
        let state = self.editor.read(cx);
        let text = state.text();
        let count = text.lines_len().max(1);
        let Some(index) = line.checked_sub(1).filter(|index| *index < count) else {
            return Err(format!("line {line}: the text has {count} lines"));
        };
        let line_text = text.slice_line(index);
        let length = line_text.chars().count();
        let Some(skip) = column.checked_sub(1).filter(|skip| *skip <= length) else {
            return Err(format!(
                "line {line} column {column}: the line has {length} characters"
            ));
        };
        let offset = text.line_start_offset(index)
            + line_text
                .chars()
                .take(skip)
                .map(char::len_utf8)
                .sum::<usize>();
        let Some(caret) = state.range_to_bounds(&(offset..offset)) else {
            return Err(format!("line {line} is not laid out"));
        };
        // 縦棒の近くで、押すとその行のその桁にカーソルが来る所を、描いた結果（上流の当たりの判定）で探す。まず縦棒の
        // 少し右（その桁の文字の左半分。縦棒そのものの上は、行の頭では行番号との境に近い）。行の最後の文字は、左半分を
        // 押しても行の終わりに当たる（上流の判定）ので、縦棒の少し左（前の文字の右半分）も試す。横にスクロールしていると
        // 行番号の欄に重なり、本文の外なら当たらない
        let hits_the_column = |at: Point<Pixels>| {
            state.hit_test(at).is_some_and(|hit| {
                !hit.spacer
                    && hit.row == Some(index)
                    && matches!(hit.area, InputHitArea::Text { offset: found, .. } if found == offset)
            })
        };
        NUDGES
            .iter()
            .map(|nudge| point(caret.left() + px(*nudge), caret.center().y))
            .find(|at| hits_the_column(*at))
            .ok_or_else(|| {
                if column == 1 {
                    format!("line {line} is out of the view")
                } else {
                    format!("line {line} column {column} is out of the view")
                }
            })
    }

    /// 表のセル（`B3` の形）の要素の id と、見出しに隠れずに見える上の境（ウインドウの座標）。
    /// 表表示でない・名前が読めないなら `Err`
    pub(crate) fn cell_element(&self, name: &str, cx: &App) -> Result<(ElementId, Pixels), String> {
        let Some(table) = self.body.table() else {
            return Err(format!("cell {name}: the tab does not show a table"));
        };
        let pos = CellPos::parse_a1(name)
            .ok_or_else(|| format!("cell {name:?} is not a cell name like B3"))?;
        Ok((cell_id(pos), table.read(cx).uncovered_top(pos.row, cx)))
    }

    /// 文字を本文の入力欄に入れる。日本語入力で確定した文字と同じ口（上流の入力欄の `replace_text_in_range` に
    /// 範囲なしで渡し、今の選択か変換中の文字を置き換える）なので、キーの割り当ても Vim のキーも通らない。
    /// 本文の入力欄にフォーカスがない（検索バー・パレット・表のセルなど）なら `Err`（検索バーなどには手順 `commit`
    /// で入れる）
    pub(crate) fn type_text(
        this: &Entity<Self>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let editor = this.read(cx).editor.clone();
        if !editor.read(cx).focus_handle(cx).is_focused(window) {
            return Err("text: the text of the selected tab does not have the focus".to_string());
        }
        editor.update(cx, |state, cx| {
            state.replace_text_in_range(None, text, window, cx);
        });
        Ok(())
    }

    /// 日本語入力の変換の途中の文字を、フォーカスのある入力欄に入れる（OS の日本語入力と同じ口: 上流の入力欄の
    /// `replace_and_mark_text_in_range` に範囲なしで渡し、今の変換の途中の文字か選択を置き換える。空なら変換を
    /// やめる）。入れられる入力欄（[`Self::focused_input`]）にフォーカスがなければ `Err`
    pub(crate) fn compose(
        this: &Entity<Self>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let input = this
            .read(cx)
            .focused_input(window, cx)
            .ok_or_else(|| no_input_for("preedit"))?;
        input.put(text, Ime::Preedit, window, cx);
        Ok(())
    }

    /// 日本語入力で確定した文字を、フォーカスのある入力欄に入れる（OS の日本語入力と同じ口: 上流の入力欄の
    /// `replace_text_in_range` に範囲なしで渡し、今の変換の途中の文字か選択を置き換える）。入れられる入力欄
    /// （[`Self::focused_input`]）にフォーカスがなければ `Err`
    pub(crate) fn commit(
        this: &Entity<Self>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let input = this
            .read(cx)
            .focused_input(window, cx)
            .ok_or_else(|| no_input_for("commit"))?;
        input.put(text, Ime::Commit, window, cx);
        Ok(())
    }

    /// フォーカスのある、場面が日本語入力の文字を入れられる入力欄（本文・Vim のコマンドライン・検索バーの 2 つの欄・
    /// レコードの項目の入力欄）。ほか（表のセル・絞り込み・並べ替え、ウインドウの問いなど）なら `None`
    fn focused_input(&self, window: &Window, cx: &App) -> Option<TextInput> {
        let focused =
            |input: &&Entity<InputState>| input.read(cx).focus_handle(cx).is_focused(window);
        if self.editor.read(cx).focus_handle(cx).is_focused(window) {
            return Some(TextInput::Body(self.editor.clone()));
        }
        [&self.vim.command_line]
            .into_iter()
            .find(focused)
            .or_else(|| self.find.focused_input(window, cx))
            .or_else(|| {
                self.field_edit
                    .has_focus(window, cx)
                    .then(|| self.field_edit.input())
            })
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

/// 場面が日本語入力の文字を入れられる入力欄
enum TextInput {
    /// 本文の入力欄
    Body(Entity<EditorState>),
    /// 1 行の入力欄（Vim のコマンドライン・検索バー・レコードの項目）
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

/// 上流の入力欄に、範囲なしで（今の変換の途中の文字か選択を置き換えて）`text` を `ime` として入れる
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
        "{step}: no input that takes text has the focus (the text, the command line, the find bar \
         or the field of a record)"
    )
}
