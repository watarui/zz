//! Vim に渡す入力（イベント・エディタの様子）。キーの型は表と共通（[`crate::key`]）、画面の型は
//! [`crate::layout::screen`]

use std::ops::Range;

use crate::key::KeyInput;
use crate::layout::screen::{Viewport, Wrap};
use crate::text::history::EditHistory;
use crate::user_text::UserText;

/// Vim に起きたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    Key(KeyInput),
    /// コマンドラインの文字が変わった（`/` `?` ならインクリメンタル検索する）
    CommandLineChanged(UserText<&'a str>),
    /// コマンドラインで Enter を押した
    CommandLineSubmitted(UserText<&'a str>),
    /// コマンドラインを Esc で閉じた
    CommandLineCancelled,
    /// Vim を ON にした・ファイルを開いた。Normal モードにしてカーソルを置ける位置に直す
    Activated,
    /// マウスなどで、Vim の外から選択範囲が変わった
    SelectionChanged,
    /// Insert・置換モードで、Vim の外（矢印キー・マウス）でテキストを変えずにカーソルが動いた。`from` は動く前の
    /// カーソル（Insert モードなら、そこまでの入力で `.` の記録を区切る。置換モードなら、動いた先から入力を始め直す）
    InsertCursorMoved {
        from: usize,
    },
    /// OS のクリップボードの今の中身（ウインドウに戻ったとき・エディタでコピーしたときに Shell が読む）
    ClipboardRead(UserText<&'a str>),
    /// Vim の外（アプリのコピー・カットのキーとメニュー）で、Shell が今の選択をクリップボードに写す直前。
    /// Visual モードなら、次に読むクリップボードがその選択なら、Vim のキーで写したときの種類（矩形・文字単位）で
    /// レジスタに入れる。Visual モードでなければ何もしない
    SelectionCopied,
    /// `:norm` がキーを押し終えた（押し始めは [`crate::vim::Vim::normal_keys_started`]）。Insert モードの
    /// `Ctrl-O` で打った `:norm` なら、ここで Insert モードへ戻る
    NormalKeysFinished,
}

/// エディタの選択のどちらの端にカーソルがあるか。Vim の外で選んだ選択から Visual モードに入るとき、カーソル（head）を
/// どちらに置くかを決める
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionHead {
    /// 終わりの側（上から下へ引っ張った選択・Vim のキーで置いた選択。選択がないときも）
    #[default]
    End,
    /// 始まりの側（下から上へ引っ張った選択・カーソルから Shift + ← で広げた選択）
    Start,
}

/// Vim が読むエディタの今の様子
#[derive(Debug, Clone)]
pub struct View<'a, T: ?Sized> {
    pub text: &'a T,
    /// エディタの選択範囲（Normal・Insert モードでは空でカーソルの位置）
    pub selection: Range<usize>,
    /// 選択のどちらの端にカーソルがあるか
    pub head: SelectionHead,
    pub viewport: Viewport,
    /// 変更の始まりの行（0 始まり、昇順）。`]c` `[c` で飛ぶ先。差分の一覧は一覧の変更の始まり、ふつうの文書は変更箇所の
    /// 印の始まりを渡す
    pub changes: &'a [usize],
    /// 長い行を折り返しているか（`gj` `gk` が段で動くか）
    pub wrap: Wrap<'a>,
    /// テキストの元に戻す履歴（`text` に追いついたもの。元に戻す・やり直すをこの履歴で当てるエディタが渡す）。
    /// マクロ・`:g` の再生の中の `u` `Ctrl-R` を写しで当てて、続きのキーを戻した後のテキストとカーソルで動かすのに
    /// 使う。`None` なら、再生の中の `u` `Ctrl-R` は再生のテキストを変えない
    pub history: Option<&'a EditHistory>,
}

impl<'a, T: ?Sized> View<'a, T> {
    /// カーソルの位置だけ（画面の情報は既定値。折り返さない）
    #[must_use]
    pub fn new(text: &'a T, cursor: usize) -> Self {
        Self {
            text,
            selection: cursor..cursor,
            head: SelectionHead::End,
            viewport: Viewport::default(),
            changes: &[],
            wrap: Wrap::Off,
            history: None,
        }
    }
}
