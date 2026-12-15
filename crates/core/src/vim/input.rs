//! Vim に渡す入力（イベント・画面の情報）。キーの型は表と共通（[`crate::key`]）

use std::ops::{Range, RangeInclusive};

use crate::key::KeyInput;
use crate::layout::cache::LayoutCache;
use crate::layout::soft_wrap::ScreenRow;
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
    /// Vim の外（アプリのコピー・カットのキーとメニュー）で、エディタコンポーネントが今の選択をクリップボードに写す
    /// 直前。Visual モードなら、次に読むクリップボードがその選択なら、Vim のキーで写したときの種類（矩形・文字単位）で
    /// レジスタに入れる。Visual モードでなければ何もしない
    SelectionCopied,
    /// Shell の `:norm` がキーを押し終えた（押し始めは [`crate::vim::Vim::normal_keys_started`]）。Insert モードの
    /// `Ctrl-O` で打った `:norm` なら、ここで Insert モードへ戻る
    NormalKeysFinished,
}

/// 画面に見えている範囲
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewport {
    /// 見えている行と、行ごとの段の数。`H` `M` `L` で使う。分からなければ `None`
    pub visible_lines: Option<VisibleLines>,
    /// 1 画面の行数（`Ctrl-D` `Ctrl-F` で使う）
    pub page_lines: usize,
    /// エディタがカーソルの上下に残す行数（Vim の 'scrolloff'）。`Ctrl-E` `Ctrl-Y` `H` `M` `L` でカーソルを
    /// これより端へ置かない（置くとエディタが見える所へスクロールし直す）
    pub scroll_margin: usize,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            visible_lines: None,
            page_lines: 30,
            scroll_margin: 0,
        }
    }
}

/// 見えている行と、行ごとに画面に全部見えている段（折り返したあとの画面の行）の数（[`Viewport::visible_lines`]）。
///
/// エディタはカーソルの上下の余白を段で数えるので、`H` `M` `L` も段で数える（行で数えると、折り返した長い行が
/// 見えているとき、エディタが余白を空けるためにスクロールし直す）。段のある行だけを持つ（畳んで隠れた行は持たない
/// ので、持つ数は見えている段の数までで、畳んだ行の数によらない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleLines {
    /// 段のある行と、その行の全部見えている段の数（上から順に。行は増えていく。空にしない。段の数は 1 以上）
    shown: Vec<(usize, usize)>,
    /// 一番上の行の頭（1 段目）が、上の端より上に隠れているか（折り返した長い行の途中から見えている）
    head_hidden: bool,
}

impl VisibleLines {
    /// 全部見えている段ごとの行（上から順に）から作る（`head_hidden` は一番上の行の頭が隠れているか）。
    /// 前の段より上の行を指す段は、前の段の行に数える。段がなければ `None`
    #[must_use]
    pub fn from_rows(lines: impl IntoIterator<Item = usize>, head_hidden: bool) -> Option<Self> {
        let mut shown: Vec<(usize, usize)> = Vec::new();
        for line in lines {
            match shown.last_mut() {
                Some((last, rows)) if line <= *last => *rows += 1,
                _ => shown.push((line, 1)),
            }
        }
        (!shown.is_empty()).then_some(Self { shown, head_hidden })
    }

    /// どの行も 1 段で、一番上の行の頭が見えている `lines`（逆さなら頭の 1 行）
    #[cfg(test)]
    pub(crate) fn uniform(lines: RangeInclusive<usize>) -> Self {
        let first = *lines.start();
        let last = (*lines.end()).max(first);
        Self {
            shown: (first..=last).map(|line| (line, 1)).collect(),
            head_hidden: false,
        }
    }

    /// 見えている行（両端を含む。間に畳んで隠れた行があることもある）
    #[must_use]
    pub fn lines(&self) -> RangeInclusive<usize> {
        let first = self.shown.first().map_or(0, |&(line, _)| line);
        let last = self.shown.last().map_or(first, |&(line, _)| line);
        first..=last
    }

    /// 段のある行と、その行の全部見えている段の数（上から順に）
    #[must_use]
    pub fn shown(&self) -> &[(usize, usize)] {
        &self.shown
    }

    /// 一番上の行の頭が、上の端より上に隠れているか
    #[must_use]
    pub fn head_hidden(&self) -> bool {
        self.head_hidden
    }
}

/// 行がどの段に折り返されているかを答える（`gj` `gk` が使う）。
///
/// 段はフォントの幅で決まるので、Vim は作れない。表示の計算のキャッシュ（[`LayoutCache`]）が測った行から答えるか、
/// Shell がエディタコンポーネントの折り返しから答える。trait にしたのは、`gj` が回数分の行だけを、そのとき
/// 尋ねるため（全部の行の段を前もって作らない）
pub trait ScreenRows {
    /// `line` 行目（中身は `text`。改行を含まない）の段を、1 段目から順に返す。`text` がその行の今の中身と違う
    /// （`.` やマクロの再生の途中で変えた行）など、分からなければ `None`（折り返していない 1 段の行として扱う）
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>>;
}

/// 表示の計算のキャッシュが、測った行の画面の行を段として答える。測っていない行と、長さが測った行と違う行
/// （`.` やマクロの再生の途中で変えた行）は分からない（`None`）。キャッシュはテキストを持たないので、長さが同じで
/// 中身だけが違う行は見分けない
impl ScreenRows for LayoutCache {
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let layout = self.line(line)?;
        (layout.len() == text.len()).then(|| layout.rows().to_vec())
    }
}

/// 表示の計算のキャッシュが測った行のうち、折り返した行（段が 2 つ以上）の段の写し。画面のないエディタに持たせる
/// （キャッシュは本文の画面が持つので、借りずに写す）。1 段の行は写さない: 答えないとき（`None`）も 1 段の行として
/// 扱うので同じ。答え方は [`LayoutCache`] と同じ（長さが写したときと違う行は分からない）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrappedRows {
    /// 行ごとの、写したときの行の長さ（バイト）と段
    lines: std::collections::BTreeMap<usize, (usize, Vec<ScreenRow>)>,
}

impl WrappedRows {
    /// `cache` が測った行のうち、折り返した行の段を写す
    #[must_use]
    pub fn of(cache: &LayoutCache) -> Self {
        let lines = cache
            .lines()
            .filter(|(_, layout)| layout.rows().len() > 1)
            .map(|(line, layout)| (line, (layout.len(), layout.rows().to_vec())))
            .collect();
        Self { lines }
    }
}

impl ScreenRows for WrappedRows {
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let (len, rows) = self.lines.get(&line)?;
        (*len == text.len()).then(|| rows.clone())
    }
}

/// 長い行を折り返して見せているか
#[derive(Clone, Copy)]
pub enum Wrap<'a> {
    /// 折り返さない（`nowrap`）。`gj` `gk` は `j` `k` と同じ
    Off,
    /// 折り返す。`gj` `gk` は段で動き、段の区切りは渡したものが答える
    On(&'a dyn ScreenRows),
}

impl std::fmt::Debug for Wrap<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("Off"),
            Self::On(_) => f.write_str("On"),
        }
    }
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
