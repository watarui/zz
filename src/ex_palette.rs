//! `:` のパレット（ウインドウが出す。[Ex の開き方](crate::palette_view)）で決めたことを、`:` を押したタブの画面
//! （持ち主。文書の画面とテキストのタブ）に当てる。
//!
//! 決めたときの順序は、持ち主によらずここの [`submit`] が決める: 最近実行した Ex コマンドに足す → 表を出していて、
//! 表のコマンド（`:B11`）なら表が受ける → ほかは Vim のコマンドラインに確定する → 表を出していれば、動いたテキストの
//! カーソルのセルへ付いていく。持ち主は、Vim のコマンドラインに確定する当て方だけを持つ（[`ExPaletteOwner`]）。
//! 取り消したとき（Esc・パレットの外を押した・タブを移った）は、表の持ち主の約束の
//! [`TableOwner::cancel_command_line`] で Vim のコマンドラインを閉じる。

use gpui_kit::{Context, Window};

use crate::table_pane::{self, TableOwner};

/// `:` のパレットを開いたタブの画面。決めた Ex コマンドを Vim に確定する当て方を持ち、順序は [`submit`] に任せる
/// （表の [`TableOwner`] と同じ形）
pub(crate) trait ExPaletteOwner: TableOwner {
    /// Vim のコマンドラインを `text` で確定する（Enter と同じ）
    fn submit_to_vim(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>);
}

/// `:` のパレットで決めた `text` を当てる
pub(crate) fn submit<T: ExPaletteOwner>(
    this: &mut T,
    text: &str,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    // `:` のパレットの頭に並べるために覚える
    crate::recent_ex_commands::remember(text, cx);
    if table_pane::table_ex(this, text, window, cx) {
        return;
    }
    this.submit_to_vim(text, window, cx);
    follow_later(this, window, cx);
}

/// 表を出していれば、今の処理が終わってから（テキストが変わっていれば、変わった知らせで索引を作り直したあとで）、
/// `:10` などで動いたテキストのカーソルのセルへ付いていく
fn follow_later<T: TableOwner>(this: &T, window: &mut Window, cx: &mut Context<T>) {
    if this.table().is_none() {
        return;
    }
    let owner = cx.entity().downgrade();
    window.defer(cx, move |window, cx| {
        let _ = owner.update(cx, |this, cx| {
            table_pane::table_follow_editor(this, window, cx);
        });
    });
}
