//! カーソルの上下に残す画面の行（折り返したあとの行）の数の既定（[`SCROLL_MARGIN`]）。
//!
//! Shell のテキストのタブが、この数を本文の画面に渡す。スクロールの計算は [`crate::layout::scroll`] にある。

/// カーソルの上下に残す画面の行の数（Vim の 'scrolloff'）。キーでカーソルを動かしたあと・検索バーで一致へ動いたり
/// 置き換えたりしたあと・元に戻したあと・差分の一覧で変更へ動いたあと・同じ語を選ぶ（Cmd-D）で出現を足したあと・
/// `zz file:line` で行を指して開いたあとに、zz がこの数を空けてスクロールする（Shell の本文の画面。
/// [`crate::layout::scroll::follow`]）。マウス・ホイール・表表示・スクロールだけの頼みでは空けない。Vim の `zt`
/// `Ctrl-E` なども同じ数を空ける（[`crate::layout::screen::Viewport::scroll_margin`]）。画面が低ければ
/// [`crate::layout::scroll::Screen::margin`] で抑える。
///
/// ファイルの終わりでも、最後の行の下の空きを使って空ける。Neovim は最後の行より下へはスクロールしないので、そこは
/// 違う（利用者が決めた）
pub const SCROLL_MARGIN: usize = 3;
