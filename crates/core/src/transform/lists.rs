//! リストの項目の行で打つ Enter・Tab・Shift-Tab（Markdown）。
//!
//! - Enter: 項目の中身の途中・行末なら、次の行に同じ字下げと印を入れる（番号は 1 つ増やす。ただし兄弟（上に
//!   なければ下）と同じ番号が続いていれば（`1.` `1.`）同じ番号にする。チェックボックスは空の `[ ]` にする）。
//!   印だけで中身のない項目なら、字下げがあれば Shift-Tab と同じく 1 段浅くし、なければ印を消して項目を終える
//!   （行を空にする）
//! - Tab: 項目の行のどこにカーソルがあっても、その項目を 1 つ上の兄弟の子にする。上の項目のうち、字下げが同じか
//!   浅いいちばん近いもの（兄弟）の中身の始まりの列まで下げる（`- ` の下は 2、`1. ` の下は 3、`10. ` の下は 4）。
//!   その列が今の字下げより右にない（上の項目の子になっている・上に項目がない）なら、自分の印の幅（印と後ろの
//!   空白。`- ` は 2、`1. ` は 3）だけ下げる
//! - Shift-Tab: 上の項目のうち、字下げが浅いいちばん近いもの（親）の字下げまで戻す（親の兄弟になる）。親の
//!   中身の始まりより右にいれば（下げすぎ）、まずそこまで戻す（兄弟のない項目で Tab を押したら、Shift-Tab で
//!   元に戻る）。親が見つからなければ、自分の印の幅だけ戻す（行頭より左へは行かない）
//! - Normal の `o`（下に行を開く）: 開く行に、今の行の行末で Enter を打ったときと同じ印を入れる（[`Lists::open_below`]）
//! - Normal の `O`（上に行を開く）: 開く行に、今の行と同じ印を入れる（番号も今の行のもの。下の番号は振り直さない。
//!   Enter も振り直さない。[`Lists::open_above`]）
//!
//! `o` `O` は、中身のない項目の上では印を入れない（ふつうの `o` `O`）。そこで Enter を打てばリストを終えるので、
//! 中身のない項目をもう 1 つ増やさない。打った行は変えない（`o` `O` は今の行に触らない）。回数付き（`3o`）なら、
//! 開いた項目の下に、前の項目の行末で Enter を打ったときと同じ印で回数の分だけ続ける（[`Lists::next_item`]。中身を
//! 打たなくても続ける。Neovim の回数付きの `o` は、打った文字列を改行のあとに打ち直す）。
//!
//! Markdown の仕様では、子の項目は親の中身の始まりの列から下げる。字下げの幅の設定（既定 4）で下げると `- ` の下が
//! 2 つ余計に下がるので、Tab と Shift-Tab はリストの形に合わせる。ただし字下げにタブ文字のある項目は、今までどおり
//! 字下げの幅（`editor.tab_width`・`:set ts`）1 つ分ずつ変える（タブで字下げした文書は、タブ 1 つを 1 段として書く）。
//!
//! 柵（```` ``` ```` `~~~`）で囲んだコードブロックの中では、項目に見える行でも何もしない（[`Lists::at`]。柵は
//! 上の行を文書の頭まで見て数える）。
//!
//! 上の項目（Enter の兄弟は下の項目も）は、行を近い順に見て探す（`nearby_items`）。空の行と字下げのある行（項目の
//! 続きの段落）は飛ばし、字下げのない項目でない行（段落・見出し・区切り線など）でリストが終わったとみなして止める。
//!
//! どれもカーソルの行と上の行の文字列から、行の中の置き換え（[`LineEdit`]）か開く行の頭を決める純粋関数。リストの
//! 項目でなければ `None` を返し、呼び出し側はふつうの Enter・Tab・`o` `O` にする。Vim の Insert モードと `o` `O`
//! （`vim::engine`）と、Vim を使わないときの Shell が同じものを使う。Neovim は filetype が markdown でも
//! `formatoptions` に `r` `o` を持たず、リストを続けない。これは zz が足すもの（`o` `O` は設定 `vim.open_list_items`
//! で切れる）。

use std::ops::Range;

use crate::config::TabWidth;
use crate::key::{Key, Modifier};

/// 改行と Tab（と Vim の `o` `O`）でリストの項目を続ける・字下げを変えるか。言語で決まる（`syntax::Language::lists`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lists {
    /// 続けない（Markdown 以外）
    #[default]
    Off,
    /// Markdown のリスト（`- ` `* ` `+ ` `1. ` `1) ` と、チェックボックス `[ ]` `[x]`）
    Markdown,
}

/// 字下げを変える向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// 1 段深く（Tab）
    Deeper,
    /// 1 段浅く（Shift-Tab）
    Shallower,
}

/// カーソルの行のまわりの行: 上の行と下の行（どちらもカーソルの行に近い順）
#[derive(Debug, Clone)]
pub struct Around<A, B> {
    pub above: A,
    pub below: B,
}

/// 行の中の置き換え。位置はどれも行頭からのバイト数
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    /// 置き換える範囲
    pub range: Range<usize>,
    /// 入れる文字列（改行を含むことがある）
    pub text: String,
    /// 置き換えたあとのカーソル（置き換えたあとのテキストで、この行の行頭から数える）
    pub cursor: usize,
}

impl Lists {
    /// Insert モード（Vim を使わないときはいつも）で打ったキーの置き換え。Enter・Tab・Shift-Tab のほかは `None`。
    /// `line` はカーソル（行頭から `at` バイト）のある行、`around` はその上と下の行（字下げの行き先と、続ける番号を
    /// 決める）
    #[must_use]
    pub fn key_edit<A, B>(
        self,
        key: Key,
        modifier: Modifier,
        line: &str,
        at: usize,
        around: Around<A, B>,
        width: TabWidth,
    ) -> Option<LineEdit>
    where
        A: IntoIterator<Item: AsRef<str>>,
        B: IntoIterator<Item: AsRef<str>>,
    {
        match (key, modifier) {
            (Key::Enter, Modifier::None) => self.break_line(line, at, around, width),
            (Key::Tab, Modifier::None) => self.shift(line, at, around.above, Depth::Deeper, width),
            (Key::Tab, Modifier::Shift) => {
                self.shift(line, at, around.above, Depth::Shallower, width)
            }
            _ => None,
        }
    }

    /// `line` の `at` で Enter を打った: 項目を続ける・浅くする（Shift-Tab と同じ）・終える置き換え。
    /// 項目の行でない・カーソルが中身より前なら `None`
    #[must_use]
    pub fn break_line<A, B>(
        self,
        line: &str,
        at: usize,
        around: Around<A, B>,
        width: TabWidth,
    ) -> Option<LineEdit>
    where
        A: IntoIterator<Item: AsRef<str>>,
        B: IntoIterator<Item: AsRef<str>>,
    {
        let item = self.item(line)?;
        let rest = line.get(at..)?;
        if at < item.content {
            return None;
        }
        // 中身のない項目（中身の始まりが行末）: 字下げがあれば 1 段浅くする。なければ印を消して、項目を終える
        if item.is_empty(line) {
            if let Some(edit) = self.shift(line, at, around.above, Depth::Shallower, width) {
                return Some(edit);
            }
            return Some(LineEdit {
                range: 0..line.len(),
                text: String::new(),
                cursor: 0,
            });
        }
        // カーソルの後ろの空白は、新しい項目の印の空白と重なるので消す
        let blanks = rest.len() - rest.trim_start_matches(is_blank).len();
        let text = format!("\n{}", item.next_prefix(around, width));
        Some(LineEdit {
            range: at..at + blanks,
            cursor: at + text.len(),
            text,
        })
    }

    /// Normal の `o` で `line` の下に開く行の頭（字下げ・印・空白・空のチェックボックス）。`line` の行末で Enter を
    /// 打ったときに続ける項目と同じ（`around` は `line` の上と下の行、近い順）。項目の行でない・中身のない項目なら
    /// `None`（ふつうの `o`）
    #[must_use]
    pub fn open_below<A, B>(
        self,
        line: &str,
        around: Around<A, B>,
        width: TabWidth,
    ) -> Option<String>
    where
        A: IntoIterator<Item: AsRef<str>>,
        B: IntoIterator<Item: AsRef<str>>,
    {
        let item = self.item(line).filter(|item| !item.is_empty(line))?;
        Some(item.next_prefix(around, width))
    }

    /// Normal の `O` で `line` の上に開く行の頭。`line` と同じ字下げ・印・空白で、番号も `line` のもの（下の番号は
    /// 振り直さない）。チェックボックスは空。項目の行でない・中身のない項目なら `None`（ふつうの `O`）
    #[must_use]
    pub fn open_above(self, line: &str) -> Option<String> {
        let item = self.item(line).filter(|item| !item.is_empty(line))?;
        Some(item.prefix(item.marker))
    }

    /// 回数付きの `o` `O`（`3o`）で、開いた項目の下に足す項目の頭: `line` の行末で Enter を打ったときに続ける項目と
    /// 同じ。中身のない項目でも続ける（回数の分だけ項目を開く）。項目の行でなければ `None`
    #[must_use]
    pub fn next_item<A, B>(
        self,
        line: &str,
        around: Around<A, B>,
        width: TabWidth,
    ) -> Option<String>
    where
        A: IntoIterator<Item: AsRef<str>>,
        B: IntoIterator<Item: AsRef<str>>,
    {
        Some(self.item(line)?.next_prefix(around, width))
    }

    /// `line` で Tab（[`Depth::Deeper`]）/ Shift-Tab（[`Depth::Shallower`]）を打った: 項目の字下げを、上の行
    /// （`above`、近い順）の項目で決まる列（モジュールの説明）へ変える置き換え。深くするときは字下げの後ろに空白を
    /// 足し、浅くするときは字下げの後ろから消す（タブを消して行き過ぎたら空白で埋める）。項目の行でない・字下げが
    /// ないのに浅くするなら `None`
    #[must_use]
    pub fn shift<L: AsRef<str>>(
        self,
        line: &str,
        at: usize,
        above: impl IntoIterator<Item = L>,
        depth: Depth,
        width: TabWidth,
    ) -> Option<LineEdit> {
        let item = self.item(line)?;
        line.get(at..)?;
        let width = width.get();
        let own = item.columns(width);
        let target = if item.indent.contains('\t') {
            // タブ文字で字下げした項目は、字下げの幅 1 つ分
            match depth {
                Depth::Deeper => own.indent + width,
                Depth::Shallower if own.indent == 0 => return None,
                Depth::Shallower => own.indent.saturating_sub(width),
            }
        } else {
            let above = nearby_items(above, width).map(|(columns, _)| columns);
            match depth {
                Depth::Deeper => own.deeper(above),
                Depth::Shallower => own.shallower(above)?,
            }
        };
        let end = item.indent.len();
        let (range, text) = if target > own.indent {
            (end..end, " ".repeat(target - own.indent))
        } else {
            // 字下げは空白とタブだけ（1 文字 1 バイト）なので、1 バイトずつ戻ってよい
            let mut start = end;
            while start > 0 && indent_column(&item.indent[..start], width) > target {
                start -= 1;
            }
            let fill = target - indent_column(&item.indent[..start], width);
            (start..end, " ".repeat(fill))
        };
        // 字下げの後ろ（印の前）にいたカーソルは、印と一緒に動く
        let cursor = if at >= range.end {
            at - range.len() + text.len()
        } else if at <= range.start {
            at
        } else {
            range.start + text.len()
        };
        Some(LineEdit {
            range,
            text,
            cursor,
        })
    }

    /// 項目の行なら、その形
    fn item(self, line: &str) -> Option<Item<'_>> {
        match self {
            Self::Off => None,
            Self::Markdown => Item::parse(line),
        }
    }

    /// カーソルの行 `line` で使うリストの扱い。`line` が柵（```` ``` ```` か `~~~`）で囲んだコードブロックの中なら
    /// [`Lists::Off`]（項目に見える行でも、項目を続けない・字下げを変えない）。`above` は `line` の上の行（近い順）。
    /// `line` が項目に見えなければ、上の行を読まずにそのまま返す（どのみち何もしない）
    #[must_use]
    pub fn at<L: AsRef<str>>(self, line: &str, above: impl IntoIterator<Item = L>) -> Self {
        if self.item(line).is_some() && in_code_block(above) {
            Self::Off
        } else {
            self
        }
    }
}

/// コードブロックの柵の行（同じ `` ` `` か `~` が 3 つ以上並ぶ行）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fence {
    mark: char,
    length: usize,
    /// 柵の後ろに空白しかない（閉じる柵になれる）
    bare: bool,
}

impl Fence {
    /// 柵の行か。字下げは問わない（リストの項目の中の柵も見るため）。`` ` `` の柵の後ろ（言語の名前）に `` ` `` が
    /// あれば柵ではない（CommonMark と同じ）
    fn parse(line: &str) -> Option<Self> {
        let rest = line.trim_start_matches(is_blank);
        let mark = rest.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
        let length = rest.len() - rest.trim_start_matches(mark).len();
        let info = &rest[length..];
        if length < 3 || mark == '`' && info.contains('`') {
            return None;
        }
        Some(Self {
            mark,
            length,
            bare: info.trim_matches(is_blank).is_empty(),
        })
    }

    /// 開いた柵 `opened` を閉じるか: 同じ文字が同じ数以上並び、後ろに空白しかない
    fn closes(self, opened: Self) -> bool {
        self.bare && self.mark == opened.mark && self.length >= opened.length
    }
}

/// 上の行（近い順）を見て、その下の行が柵で囲んだコードブロックの中か。閉じていない柵の下は、文書の終わりまで
/// コードブロック（CommonMark と同じ）
fn in_code_block<L: AsRef<str>>(above: impl IntoIterator<Item = L>) -> bool {
    let fences: Vec<Fence> = above
        .into_iter()
        .filter_map(|line| Fence::parse(line.as_ref()))
        .collect();
    let mut open = None;
    for fence in fences.into_iter().rev() {
        open = match open {
            None => Some(fence),
            Some(opened) if fence.closes(opened) => None,
            Some(opened) => Some(opened),
        };
    }
    open.is_some()
}

/// 項目の印
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    /// `-` `*` `+`
    Bullet(char),
    /// `1.` `1)`。桁の数は、`01.` の 0 埋めを次の番号でも保つため
    Ordered {
        number: u32,
        digits: usize,
        delimiter: char,
    },
}

impl Marker {
    /// 印の文字数（どれも ASCII なので、バイト数・列の数も同じ）
    const fn width(self) -> usize {
        match self {
            Self::Bullet(_) => 1,
            Self::Ordered { digits, .. } => digits + 1,
        }
    }
}

/// リストの項目の行の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Item<'a> {
    /// 行頭の空白とタブ
    indent: &'a str,
    marker: Marker,
    /// 印の後ろの空白（1 文字以上）
    spacing: &'a str,
    /// チェックボックス（`[ ]` `[x]` `[X]`）があれば、その後ろの空白（行末なら空）
    task: Option<&'a str>,
    /// 中身の始まり（行頭からのバイト数。中身がなければ行末）
    content: usize,
}

impl<'a> Item<'a> {
    /// Markdown のリストの項目の始まり（字下げ・印・1 文字以上の空白）。`* * *` のような区切り線は項目にしない
    fn parse(line: &'a str) -> Option<Self> {
        let indent = &line[..line.len() - line.trim_start_matches(is_blank).len()];
        let rest = &line[indent.len()..];
        let (marker, length) = marker(rest)?;
        let after = &rest[length..];
        let spacing = &after[..after.len() - after.trim_start_matches(is_blank).len()];
        if spacing.is_empty() || is_thematic_break(line) {
            return None;
        }
        let after = &after[spacing.len()..];
        let boxed = ["[ ]", "[x]", "[X]"]
            .iter()
            .find_map(|task| after.strip_prefix(task))
            .filter(|tail| tail.is_empty() || tail.starts_with(is_blank));
        let (task, content) = match boxed {
            Some(tail) => {
                let task = &tail[..tail.len() - tail.trim_start_matches(is_blank).len()];
                (Some(task), line.len() - tail.len() + task.len())
            }
            None => (None, line.len() - after.len()),
        };
        Some(Self {
            indent,
            marker,
            spacing,
            task,
            content,
        })
    }

    /// 印だけで中身がない（中身の始まりが行末）
    fn is_empty(&self, line: &str) -> bool {
        self.content == line.len()
    }

    /// 次の項目の頭（字下げ・印・空白・空のチェックボックス）。番号は 1 つ増やす。ただし兄弟（字下げが同じで
    /// いちばん近い項目。子は飛ばし、親かリストの終わりで止まる。上になければ下）が同じ番号と区切りなら（`1.` `1.`
    /// と続けて、表示するときに数え直す書き方）、同じ番号のままにする
    fn next_prefix<A, B>(&self, around: Around<A, B>, width: TabWidth) -> String
    where
        A: IntoIterator<Item: AsRef<str>>,
        B: IntoIterator<Item: AsRef<str>>,
    {
        let marker = match self.marker {
            Marker::Bullet(_) => self.marker,
            Marker::Ordered {
                number,
                digits,
                delimiter,
            } => {
                let own = self.columns(width.get()).indent;
                let sibling = sibling(around.above, own, width.get())
                    .or_else(|| sibling(around.below, own, width.get()));
                let repeats = matches!(
                    sibling,
                    Some(Marker::Ordered { number: other, delimiter: mark, .. })
                        if other == number && mark == delimiter
                );
                Marker::Ordered {
                    number: if repeats {
                        number
                    } else {
                        number.saturating_add(1)
                    },
                    digits,
                    delimiter,
                }
            }
        };
        self.prefix(marker)
    }

    /// この項目と同じ字下げと空白で、印を `marker` にした頭（チェックボックスは空）
    fn prefix(&self, marker: Marker) -> String {
        let marker = match marker {
            Marker::Bullet(bullet) => bullet.to_string(),
            Marker::Ordered {
                number,
                digits,
                delimiter,
            } => format!("{number:0digits$}{delimiter}"),
        };
        let task = self.task.map_or_else(String::new, |spacing| {
            format!("[ ]{}", if spacing.is_empty() { " " } else { spacing })
        });
        format!("{}{marker}{}{task}", self.indent, self.spacing)
    }

    /// 字下げと中身の始まりの列（タブは `width` の倍数の列まで）
    fn columns(&self, width: usize) -> Columns {
        let indent = indent_column(self.indent, width);
        Columns {
            indent,
            body: advance(indent + self.marker.width(), self.spacing, width),
        }
    }
}

/// 項目の字下げの列と、中身の始まりの列（印と後ろの空白の次。チェックボックスは中身に入れる）。
/// Markdown の仕様では、子の項目はこの中身の始まりの列から下げる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Columns {
    indent: usize,
    body: usize,
}

impl Columns {
    /// 印の幅（印と後ろの空白の列の数）
    const fn marker(self) -> usize {
        self.body - self.indent
    }

    /// Tab の行き先の列: 上の兄弟（字下げが同じか浅い、いちばん近い項目）の中身の始まり。それが今の字下げより
    /// 右になければ（上の項目の子になっている・上に項目がない）、自分の印の幅だけ右
    fn deeper(self, mut above: impl Iterator<Item = Self>) -> usize {
        above
            .find(|item| item.indent <= self.indent)
            .map(|item| item.body)
            .filter(|&body| body > self.indent)
            .unwrap_or(self.indent + self.marker())
    }

    /// Shift-Tab の行き先の列: 上の親（字下げが浅い、いちばん近い項目）の字下げ。ただし親の中身の始まりより右に
    /// いれば（子の位置より下げすぎ。兄弟のない項目で Tab を押したあとなど）、まずその中身の始まり。親がなければ、
    /// 自分の印の幅だけ左（行頭まで）。字下げがなければ `None`
    fn shallower(self, mut above: impl Iterator<Item = Self>) -> Option<usize> {
        if self.indent == 0 {
            return None;
        }
        let parent = above.find(|item| item.indent < self.indent);
        Some(match parent {
            Some(parent) if parent.body < self.indent => parent.body,
            Some(parent) => parent.indent,
            None => self.indent.saturating_sub(self.marker()),
        })
    }
}

/// 近い順に並べた上か下の行にある項目の列と印。空の行と字下げのある行（項目の続きの段落など）は飛ばし、字下げの
/// ない項目でない行（段落・見出し・区切り線など。リストの終わり）で止める
fn nearby_items<L: AsRef<str>>(
    above: impl IntoIterator<Item = L>,
    width: usize,
) -> impl Iterator<Item = (Columns, Marker)> {
    above
        .into_iter()
        .map_while(move |line| {
            let line = line.as_ref();
            match Item::parse(line) {
                Some(item) => Some(Some((item.columns(width), item.marker))),
                None if line.is_empty() || line.starts_with(is_blank) => Some(None),
                None => None,
            }
        })
        .flatten()
}

/// 近い順に並べた上か下の行から、字下げの列が `indent` の兄弟（いちばん近いもの）の印。子（字下げが深い項目）は
/// 飛ばし、親（浅い項目）かリストの終わりで止まる
fn sibling<L: AsRef<str>>(
    lines: impl IntoIterator<Item = L>,
    indent: usize,
    width: usize,
) -> Option<Marker> {
    nearby_items(lines, width)
        .find(|(columns, _)| columns.indent <= indent)
        .filter(|(columns, _)| columns.indent == indent)
        .map(|(_, marker)| marker)
}

/// 行頭（字下げの後ろ）の印と、その長さ（バイト）。番号は 1〜9 桁（CommonMark と同じ）
fn marker(rest: &str) -> Option<(Marker, usize)> {
    let first = rest.chars().next()?;
    if matches!(first, '-' | '*' | '+') {
        return Some((Marker::Bullet(first), 1));
    }
    let digits = rest.len()
        - rest
            .trim_start_matches(|ch: char| ch.is_ascii_digit())
            .len();
    let delimiter = rest[digits..].chars().next()?;
    if !(1..=9).contains(&digits) || !matches!(delimiter, '.' | ')') {
        return None;
    }
    let number = rest[..digits].parse().ok()?;
    let marker = Marker::Ordered {
        number,
        digits,
        delimiter,
    };
    Some((marker, marker.width()))
}

/// 区切り線（同じ `-` `*` `_` が 3 つ以上で、間に空白だけ）。`- - -` は項目ではなく区切り線
fn is_thematic_break(line: &str) -> bool {
    let mut marks = line.chars().filter(|&ch| !is_blank(ch));
    let Some(first) = marks.next() else {
        return false;
    };
    matches!(first, '-' | '*' | '_') && marks.clone().count() >= 2 && marks.all(|ch| ch == first)
}

/// 字下げに使う空白（半角の空白とタブ）
const fn is_blank(ch: char) -> bool {
    matches!(ch, ' ' | '\t')
}

/// 字下げ（空白とタブだけ）の見た目の列。タブは `width` の倍数の列まで
fn indent_column(indent: &str, width: usize) -> usize {
    advance(0, indent, width)
}

/// `column` の列から `text`（空白・タブ・印。タブのほかは 1 文字 1 列）を並べた後ろの列
fn advance(column: usize, text: &str, width: usize) -> usize {
    text.chars().fold(column, |column, ch| match ch {
        '\t' => column + width - column % width,
        _ => column + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const WIDTH: TabWidth = TabWidth::DEFAULT;

    /// `|` をカーソルとして書いたテキスト（カーソルの行の上と下の行が、字下げの行き先と続ける番号を決める）に、
    /// キーの置き換えを当てたあとのテキスト（同じく `|` がカーソル）。リストでなければ `None`
    fn typed_with(marked: &str, key: Key, modifier: Modifier, width: TabWidth) -> Option<String> {
        let cursor = marked.find('|').expect("a cursor");
        let start = marked[..cursor]
            .rfind('\n')
            .map_or(0, |newline| newline + 1);
        let end = marked[cursor..]
            .find('\n')
            .map_or(marked.len(), |newline| cursor + newline);
        let (before, after) = (&marked[..start], &marked[end..]);
        let line = marked[start..end].replacen('|', "", 1);
        let around = Around {
            above: before.lines().rev(),
            below: after.lines().skip(1),
        };
        let edit = Lists::Markdown.key_edit(key, modifier, &line, cursor - start, around, width)?;
        Some(format!("{before}{}{after}", marked_after(&line, &edit)))
    }

    fn typed(marked: &str, key: Key, modifier: Modifier) -> Option<String> {
        typed_with(marked, key, modifier, WIDTH)
    }

    fn marked_after(line: &str, edit: &LineEdit) -> String {
        let mut after = line.to_string();
        after.replace_range(edit.range.clone(), &edit.text);
        after.insert(edit.cursor, '|');
        after
    }

    fn enter(marked: &str) -> Option<String> {
        typed(marked, Key::Enter, Modifier::None)
    }

    fn tab(marked: &str) -> Option<String> {
        typed(marked, Key::Tab, Modifier::None)
    }

    fn back(marked: &str) -> Option<String> {
        typed(marked, Key::Tab, Modifier::Shift)
    }

    #[test]
    fn enter_continues_bullets_with_the_same_indent_and_spacing() {
        assert_eq!(enter("- foo|").as_deref(), Some("- foo\n- |"));
        assert_eq!(enter("* foo|").as_deref(), Some("* foo\n* |"));
        assert_eq!(enter("+ foo|").as_deref(), Some("+ foo\n+ |"));
        assert_eq!(enter("    - foo|").as_deref(), Some("    - foo\n    - |"));
        assert_eq!(enter("\t-   foo|").as_deref(), Some("\t-   foo\n\t-   |"));
        assert_eq!(enter("- a\n  - b|").as_deref(), Some("- a\n  - b\n  - |"));
    }

    /// 中身の途中なら、カーソルの後ろを新しい項目の中身にする（間の空白は印の空白と重なるので消す）
    #[test]
    fn enter_in_the_middle_moves_the_rest_into_the_new_item() {
        assert_eq!(enter("- foo|bar").as_deref(), Some("- foo\n- |bar"));
        assert_eq!(enter("- foo| bar").as_deref(), Some("- foo\n- |bar"));
        assert_eq!(enter("- |foo").as_deref(), Some("- \n- |foo"));
        assert_eq!(enter("- あい|う").as_deref(), Some("- あい\n- |う"));
    }

    #[test]
    fn enter_counts_up_ordered_items() {
        assert_eq!(enter("1. one|").as_deref(), Some("1. one\n2. |"));
        assert_eq!(enter("9) nine|").as_deref(), Some("9) nine\n10) |"));
        assert_eq!(enter("  09. x|").as_deref(), Some("  09. x\n  10. |"));
        assert_eq!(enter("007. x|").as_deref(), Some("007. x\n008. |"));
    }

    /// 上の兄弟（字下げが同じでいちばん近い項目）と同じ番号が続いていれば（`1.` `1.`。表示するときに数え直す
    /// 書き方）、次の項目も同じ番号にする。子の項目は飛ばして見る。番号が違う・区切りが違う・兄弟がない（親か
    /// リストの終わりで止まる）なら 1 つ増やす
    #[test]
    fn enter_repeats_the_number_when_the_sibling_above_has_the_same_one() {
        assert_eq!(enter("1. a\n1. b|").as_deref(), Some("1. a\n1. b\n1. |"));
        assert_eq!(
            enter("1. a\n   - x\n\n1. b|").as_deref(),
            Some("1. a\n   - x\n\n1. b\n1. |")
        );
        assert_eq!(
            enter("- p\n  3) a\n  3) b|").as_deref(),
            Some("- p\n  3) a\n  3) b\n  3) |")
        );
        assert_eq!(enter("1. a\n2. b|").as_deref(), Some("1. a\n2. b\n3. |"));
        assert_eq!(enter("1) a\n1. b|").as_deref(), Some("1) a\n1. b\n2. |"));
        assert_eq!(
            enter("1. a\n   1. b|").as_deref(),
            Some("1. a\n   1. b\n   2. |")
        );
        assert_eq!(
            enter("1. a\nxyz\n1. b|").as_deref(),
            Some("1. a\nxyz\n1. b\n2. |")
        );
        assert_eq!(enter("- a\n1. b|").as_deref(), Some("- a\n1. b\n2. |"));
    }

    /// 上に兄弟がなければ（最初の項目）、下のいちばん近い兄弟（子は飛ばし、親かリストの終わりで止まる）を見る
    #[test]
    fn enter_on_the_first_item_looks_at_the_sibling_below() {
        assert_eq!(enter("1. a|\n1. b").as_deref(), Some("1. a\n1. |\n1. b"));
        assert_eq!(
            enter("1. a|\n   - x\n\n1. b").as_deref(),
            Some("1. a\n1. |\n   - x\n\n1. b")
        );
        assert_eq!(enter("1. a|\n2. b").as_deref(), Some("1. a\n2. |\n2. b"));
        assert_eq!(
            enter("- p\n  1. a|\n- q\n  1. b").as_deref(),
            Some("- p\n  1. a\n  2. |\n- q\n  1. b")
        );
        assert_eq!(
            enter("1. a|\nxyz\n1. b").as_deref(),
            Some("1. a\n2. |\nxyz\n1. b")
        );
    }

    #[test]
    fn enter_continues_tasks_with_an_empty_box() {
        assert_eq!(enter("- [ ] a|").as_deref(), Some("- [ ] a\n- [ ] |"));
        assert_eq!(enter("- [x] done|").as_deref(), Some("- [x] done\n- [ ] |"));
        assert_eq!(enter("* [X] done|").as_deref(), Some("* [X] done\n* [ ] |"));
        assert_eq!(enter("1. [x] a|").as_deref(), Some("1. [x] a\n2. [ ] |"));
        // 箱の後ろに空白がない `[x]a` は箱ではなく中身
        assert_eq!(enter("- [x]a|").as_deref(), Some("- [x]a\n- |"));
    }

    /// 字下げのない印だけの項目で Enter を打つと、印を消して項目を終える
    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        assert_eq!(enter("- |").as_deref(), Some("|"));
        assert_eq!(enter("2. |").as_deref(), Some("|"));
        assert_eq!(enter("- [ ] |").as_deref(), Some("|"));
        assert_eq!(enter("- [x]|").as_deref(), Some("|"));
        assert_eq!(enter("- a\n- |").as_deref(), Some("- a\n|"));
    }

    /// 字下げのある印だけの項目で Enter を打つと、Shift-Tab と同じく 1 段浅くする（親の字下げへ。印はそのまま）
    #[test]
    fn enter_on_an_empty_nested_item_moves_it_one_level_out() {
        assert_eq!(enter("- a\n  - |").as_deref(), Some("- a\n- |"));
        assert_eq!(
            enter("- a\n  - b\n    - |").as_deref(),
            Some("- a\n  - b\n  - |")
        );
        assert_eq!(enter("1. a\n   2. |").as_deref(), Some("1. a\n2. |"));
        assert_eq!(enter("1. a\n   - [ ] |").as_deref(), Some("1. a\n- [ ] |"));
        // 親が見つからなければ、印の幅だけ浅くする（印はそのまま）
        assert_eq!(enter("    -   |").as_deref(), Some("-   |"));
        assert_eq!(enter("        - |").as_deref(), Some("      - |"));
        assert_eq!(enter("  2. |").as_deref(), Some("2. |"));
        // タブ文字の字下げは、字下げの幅 1 つ分
        assert_eq!(enter("\t- [ ] |").as_deref(), Some("- [ ] |"));
        let two = TabWidth::new(2).expect("a width");
        assert_eq!(
            typed_with("\t\t- |", Key::Enter, Modifier::None, two).as_deref(),
            Some("\t- |")
        );
    }

    /// 項目でない行・印より前のカーソルは、ふつうの Enter にする（`None`）
    #[test]
    fn enter_elsewhere_is_left_alone() {
        for marked in [
            "foo|",
            "|- foo",
            "-| foo",
            "  |- foo",
            "-foo|",
            "-|",
            "1.foo|",
            "1234567890. x|",
            "a. x|",
            "- - -|",
            "* * *|",
            "---|",
            "> quote|",
            "|",
            "- a\nfoo|",
        ] {
            assert_eq!(enter(marked), None, "{marked:?}");
        }
        // 言語が Markdown でなければ何もしない
        let nothing = Around {
            above: [""; 0],
            below: [""; 0],
        };
        assert_eq!(Lists::Off.break_line("- foo", 5, nothing, WIDTH), None);
    }

    /// `|` のある行で `o`（`below`）か `O` を打って開いた行に、頭を入れたテキスト（`|` は頭の後ろ）。印を入れない
    /// なら `None`
    fn opened(marked: &str, below: bool) -> Option<String> {
        let cursor = marked.find('|').expect("a cursor");
        let text = marked.replacen('|', "", 1);
        let start = text[..cursor].rfind('\n').map_or(0, |newline| newline + 1);
        let end = text[cursor..]
            .find('\n')
            .map_or(text.len(), |newline| cursor + newline);
        let line = &text[start..end];
        let around = Around {
            above: text[..start].lines().rev(),
            below: text[end..].lines().skip(1),
        };
        Some(if below {
            let head = Lists::Markdown.open_below(line, around, WIDTH)?;
            format!("{}\n{head}|{}", &text[..end], &text[end..])
        } else {
            let head = Lists::Markdown.open_above(line)?;
            format!("{}{head}|\n{}", &text[..start], &text[start..])
        })
    }

    /// `o` は、今の行の行末で Enter を打ったときと同じ印の行を下に開く（カーソルの列によらない）
    #[test]
    fn open_below_continues_like_enter_at_the_line_end() {
        assert_eq!(opened("- f|oo", true).as_deref(), Some("- foo\n- |"));
        assert_eq!(
            opened("|  * foo\nbar", true).as_deref(),
            Some("  * foo\n  * |\nbar")
        );
        assert_eq!(opened("9) ni|ne", true).as_deref(), Some("9) nine\n10) |"));
        assert_eq!(
            opened("- [x] d|one", true).as_deref(),
            Some("- [x] done\n- [ ] |")
        );
        // 兄弟（上になければ下）と同じ番号が続いていれば、同じ番号
        assert_eq!(
            opened("1. a\n1. |b", true).as_deref(),
            Some("1. a\n1. b\n1. |")
        );
        assert_eq!(
            opened("1. |a\n1. b", true).as_deref(),
            Some("1. a\n1. |\n1. b")
        );
        // 下の番号は振り直さない
        assert_eq!(
            opened("1. |a\n2. b", true).as_deref(),
            Some("1. a\n2. |\n2. b")
        );
    }

    /// `O` は、今の行と同じ印（番号も今の行のもの）の行を上に開く。下の番号は振り直さない
    #[test]
    fn open_above_takes_the_marker_of_the_line() {
        assert_eq!(opened("- f|oo", false).as_deref(), Some("- |\n- foo"));
        assert_eq!(
            opened("1. a\n2. |b\n3. c", false).as_deref(),
            Some("1. a\n2. |\n2. b\n3. c")
        );
        assert_eq!(
            opened("- a\n  010) |b", false).as_deref(),
            Some("- a\n  010) |\n  010) b")
        );
        assert_eq!(
            opened("- [x] d|one", false).as_deref(),
            Some("- [ ] |\n- [x] done")
        );
        assert_eq!(
            opened("1. a\n1. |b", false).as_deref(),
            Some("1. a\n1. |\n1. b")
        );
    }

    /// 中身のない項目（そこで Enter を打てばリストを終える）と項目でない行では、`o` `O` は印を入れない
    #[test]
    fn opening_from_an_empty_item_or_another_line_adds_no_marker() {
        for marked in ["- |", "  1. |", "- [ ] |", "fo|o", "|", "- - -|", "-foo|"] {
            assert_eq!(opened(marked, true), None, "{marked:?}");
            assert_eq!(opened(marked, false), None, "{marked:?}");
        }
        let nothing = Around {
            above: [""; 0],
            below: [""; 0],
        };
        assert_eq!(Lists::Off.open_below("- foo", nothing, WIDTH), None);
        assert_eq!(Lists::Off.open_above("- foo"), None);
    }

    /// 回数付きの `o` `O` の続きは、中身のない項目からも続ける
    #[test]
    fn next_item_continues_even_an_empty_item() {
        let next = |line: &str| {
            let nothing = Around {
                above: [""; 0],
                below: [""; 0],
            };
            Lists::Markdown.next_item(line, nothing, WIDTH)
        };
        assert_eq!(next("- ").as_deref(), Some("- "));
        assert_eq!(next("  3. ").as_deref(), Some("  4. "));
        assert_eq!(next("- [x] ").as_deref(), Some("- [ ] "));
        assert_eq!(next("- a").as_deref(), Some("- "));
        assert_eq!(next("foo"), None);
    }

    /// Tab: 上の兄弟の中身の始まりまで下げて、その子にする（`- ` の下は 2、`1. ` の下は 3、`10. ` の下は 4）
    #[test]
    fn tab_nests_the_item_under_the_item_above() {
        assert_eq!(tab("- a\n- b|").as_deref(), Some("- a\n  - b|"));
        assert_eq!(tab("- a\n- |").as_deref(), Some("- a\n  - |"));
        assert_eq!(tab("- a\n|- b").as_deref(), Some("- a\n  |- b"));
        assert_eq!(tab("* a\n* b|").as_deref(), Some("* a\n  * b|"));
        assert_eq!(tab("1. a\n2. b|").as_deref(), Some("1. a\n   2. b|"));
        assert_eq!(tab("1. a\n- b|").as_deref(), Some("1. a\n   - b|"));
        assert_eq!(tab("10. a\n11. b|").as_deref(), Some("10. a\n    11. b|"));
        assert_eq!(tab("9) a\n10) b|").as_deref(), Some("9) a\n   10) b|"));
        // チェックボックスは中身の一部（子は `- ` の後ろから）
        assert_eq!(
            tab("- [ ] a\n- [ ] b|").as_deref(),
            Some("- [ ] a\n  - [ ] b|")
        );
        // 印の後ろの空白が広ければ、中身の始まりもそこ
        assert_eq!(tab("-   a\n- b|").as_deref(), Some("-   a\n    - b|"));
        // 入れ子: 同じ深さの兄弟、それより深い項目は飛ばして浅い兄弟
        assert_eq!(
            tab("- a\n  - b\n  - c|").as_deref(),
            Some("- a\n  - b\n    - c|")
        );
        assert_eq!(
            tab("- a\n  - b\n- c|").as_deref(),
            Some("- a\n  - b\n  - c|")
        );
        assert_eq!(
            tab("1. a\n   - b\n   - c|").as_deref(),
            Some("1. a\n   - b\n     - c|")
        );
        // 空の行と、字下げのある続きの行は飛ばす
        assert_eq!(
            tab("- a\n\n  more\n- b|").as_deref(),
            Some("- a\n\n  more\n  - b|")
        );
        // カーソルが字下げの中・中身の途中でも同じ
        assert_eq!(
            tab("- a\n  - b\n | - c").as_deref(),
            Some("- a\n  - b\n |   - c")
        );
        assert_eq!(tab("- a\n- b|c").as_deref(), Some("- a\n  - b|c"));
    }

    /// 兄弟が見つからない（上に項目がない・もう上の項目の子になっている・リストが途切れた）なら、印の幅だけ下げる
    #[test]
    fn tab_without_a_sibling_moves_by_the_marker() {
        assert_eq!(tab("- a|").as_deref(), Some("  - a|"));
        assert_eq!(tab("1. a|").as_deref(), Some("   1. a|"));
        assert_eq!(tab("10. a|").as_deref(), Some("    10. a|"));
        assert_eq!(tab("- [x] a|").as_deref(), Some("  - [x] a|"));
        assert_eq!(tab("- a\n  - b|").as_deref(), Some("- a\n    - b|"));
        assert_eq!(tab("1. a\n   - b|").as_deref(), Some("1. a\n     - b|"));
        // 字下げのない段落・見出し・区切り線でリストは終わる（その上の項目は見ない）
        assert_eq!(
            tab("1. a\ntext\n- b|").as_deref(),
            Some("1. a\ntext\n  - b|")
        );
        assert_eq!(tab("1. a\n# h\n- b|").as_deref(), Some("1. a\n# h\n  - b|"));
        assert_eq!(tab("1. a\n---\n- b|").as_deref(), Some("1. a\n---\n  - b|"));
    }

    /// Shift-Tab: 上の親の字下げへ戻して、親の兄弟にする
    #[test]
    fn shift_tab_moves_the_item_next_to_its_parent() {
        assert_eq!(back("- a\n  - b|").as_deref(), Some("- a\n- b|"));
        assert_eq!(
            back("- a\n  - b\n    - c|").as_deref(),
            Some("- a\n  - b\n  - c|")
        );
        assert_eq!(
            back("- a\n  - b\n    - c\n    - d|").as_deref(),
            Some("- a\n  - b\n    - c\n  - d|")
        );
        assert_eq!(back("1. a\n   - b|").as_deref(), Some("1. a\n- b|"));
        assert_eq!(back("10. a\n    11. b|").as_deref(), Some("10. a\n11. b|"));
        // カーソルが字下げの中なら、消した所へ寄せる
        assert_eq!(back("- a\n | - b").as_deref(), Some("- a\n|- b"));
        assert_eq!(back("- a\n   | - b").as_deref(), Some("- a\n  |- b"));
        assert_eq!(back("- a\n |   - b").as_deref(), Some("- a\n | - b"));
        // 字下げがなければ浅くしない・項目でない行には効かない
        assert_eq!(back("- foo|"), None);
        assert_eq!(back("- a\n- foo|"), None);
        assert_eq!(tab("foo|"), None);
        assert_eq!(back("    foo|"), None);
    }

    /// 親の中身の始まりより右にいれば（下げすぎ）、まず中身の始まりへ戻す。兄弟のない項目の Tab を Shift-Tab で
    /// 戻せる。前に字下げの幅 4 で下げた文書は、2 回で親の兄弟になる
    #[test]
    fn shift_tab_moves_an_item_indented_too_far_back_under_its_parent() {
        assert_eq!(tab("- a\n  - b|").as_deref(), Some("- a\n    - b|"));
        assert_eq!(back("- a\n    - b|").as_deref(), Some("- a\n  - b|"));
        assert_eq!(tab("1. a\n   - b|").as_deref(), Some("1. a\n     - b|"));
        assert_eq!(back("1. a\n     - b|").as_deref(), Some("1. a\n   - b|"));
        assert_eq!(
            back("- a\n    - b\n        - c|").as_deref(),
            Some("- a\n    - b\n      - c|")
        );
        assert_eq!(enter("- a\n    - |").as_deref(), Some("- a\n  - |"));
    }

    /// 親が見つからなければ、印の幅だけ戻す（行頭より左へは行かない）
    #[test]
    fn shift_tab_without_a_parent_moves_by_the_marker() {
        assert_eq!(back("  - a|").as_deref(), Some("- a|"));
        assert_eq!(back("    - a|").as_deref(), Some("  - a|"));
        assert_eq!(back("     1. a|").as_deref(), Some("  1. a|"));
        assert_eq!(back("  1. a|").as_deref(), Some("1. a|"));
        assert_eq!(back(" - a|").as_deref(), Some("- a|"));
        // 字下げのない段落でリストは終わる
        assert_eq!(
            back("- a\ntext\n    - b|").as_deref(),
            Some("- a\ntext\n  - b|")
        );
    }

    /// 字下げにタブ文字のある項目は、今までどおり字下げの幅 1 つ分（タブを消して行き過ぎたら空白で埋める）
    #[test]
    fn tab_indented_items_move_by_the_tab_width() {
        assert_eq!(back("\t- foo|").as_deref(), Some("- foo|"));
        assert_eq!(back("  \t- foo|").as_deref(), Some("- foo|"));
        assert_eq!(back("- a\n\t\t- foo|").as_deref(), Some("- a\n\t- foo|"));
        assert_eq!(tab("- a\n\t- b|").as_deref(), Some("- a\n\t    - b|"));
        let two = TabWidth::new(2).expect("a width");
        assert_eq!(
            typed_with("\t- a|", Key::Tab, Modifier::None, two).as_deref(),
            Some("\t  - a|")
        );
        assert_eq!(
            typed_with("\t- a|", Key::Tab, Modifier::Shift, two).as_deref(),
            Some("- a|")
        );
        // 空白だけで字下げした項目は、字下げの幅の設定によらない
        for width in 1..=8 {
            let width = TabWidth::new(width).expect("a width");
            assert_eq!(
                typed_with("- a\n- b|", Key::Tab, Modifier::None, width).as_deref(),
                Some("- a\n  - b|")
            );
        }
    }

    #[test]
    fn other_keys_are_left_alone() {
        for (key, modifier) in [
            (Key::Enter, Modifier::Shift),
            (Key::Enter, Modifier::Control),
            (Key::Tab, Modifier::Control),
            (Key::Char('a'), Modifier::None),
            (Key::Backspace, Modifier::None),
        ] {
            assert_eq!(typed("- foo|", key, modifier), None, "{key:?} {modifier:?}");
        }
    }

    /// 柵（```` ``` ```` `~~~`）で囲んだコードブロックの中の、項目に見える行では使わない（[`Lists::at`]）。`|` は
    /// カーソルの行の頭
    #[test]
    fn items_in_a_fenced_code_block_are_plain_lines() {
        let at = |marked: &str| {
            let (before, line) = marked.split_once('|').expect("a cursor");
            Lists::Markdown.at(line, before.lines().rev())
        };
        for marked in [
            "```\n|- a",
            "```sh\n|- a",
            "~~~\n|1. a",
            "- x\n  ```\n|  - a",
            "```\n```\n```\n|- a",
            // 閉じる柵は同じ文字で同じ数以上、後ろに空白だけ
            "````\n```\n|- a",
            "```\n~~~\n|- a",
            "```\n``` x\n|- a",
        ] {
            assert_eq!(at(marked), Lists::Off, "{marked:?}");
        }
        for marked in [
            "|- a",
            "```\n```\n|- a",
            "```\n````\n|- a",
            "~~~\n~~~ \n|- a",
            // `` ` `` の柵の後ろに `` ` `` があれば柵ではない（行の中のコード）
            "``` a ```\n|- a",
            // 2 つでは柵にならない
            "``\n|- a",
        ] {
            assert_eq!(at(marked), Lists::Markdown, "{marked:?}");
        }
        // 項目に見えない行は、上を読まない
        assert_eq!(Lists::Markdown.at("a", ["```"]), Lists::Markdown);
        assert_eq!(Lists::Off.at("- a", ["```"]), Lists::Off);
    }

    /// 項目の行（字下げ・印・空白・チェックボックス・中身）
    fn item_line() -> impl Strategy<Value = String> {
        (
            prop::sample::select(vec!["", " ", "  ", "    ", "\t", "\t  ", "  \t"]),
            prop::sample::select(vec!["-", "*", "+", "1.", "9.", "10)", "007.", "42)"]),
            prop::sample::select(vec![" ", "  ", "\t", " \t"]),
            prop::sample::select(vec!["", "[ ] ", "[x] ", "[X]  ", "[ ]"]),
            prop::sample::select(vec!["", "foo", "foo bar", "あい う", "x  ", "[y]"]),
        )
            .prop_map(|(indent, marker, spacing, task, content)| {
                format!("{indent}{marker}{spacing}{task}{content}")
            })
    }

    /// カーソルの行の上に置く行（上から下へ）: 項目、空の行、字下げのある続きの行、リストを終える行
    fn lines_above() -> impl Strategy<Value = Vec<String>> {
        let other = prop::sample::select(vec![
            "",
            "  ",
            "  more",
            "\tmore",
            "      more",
            "text",
            "# h",
            "---",
        ])
        .prop_map(String::from);
        prop::collection::vec(prop_oneof![3 => item_line(), 1 => other], 0..6)
    }

    /// 行と、その中の文字の境界のどれか
    fn line_and_cursor(
        line: impl Strategy<Value = String>,
    ) -> impl Strategy<Value = (String, usize)> {
        line.prop_flat_map(|line| {
            let boundaries: Vec<usize> = line
                .char_indices()
                .map(|(at, _)| at)
                .chain([line.len()])
                .collect();
            (Just(line), prop::sample::select(boundaries))
        })
    }

    /// 形の整ったリスト（兄弟は同じ列、子は親の中身の始まりの列。字下げは空白だけ）の行（上から下へ）。
    /// 項目の間に空の行と、字下げのある続きの行を挟む。最後の行は項目
    fn well_formed_list() -> impl Strategy<Value = Vec<String>> {
        let item = (
            any::<prop::sample::Index>(),
            prop::sample::select(vec!["-", "*", "1.", "10.", "9)"]),
            prop::sample::select(vec![" ", "  "]),
            prop::sample::select(vec!["", "[ ] ", "a", "あ b"]),
            prop::sample::select(vec![0u8, 0, 1, 2]),
        );
        prop::collection::vec(item, 1..10).prop_map(|items| {
            let mut lines = Vec::new();
            // 開いている項目（いちばん外から、最後の項目まで）の字下げと中身の始まり
            let mut open: Vec<(usize, usize)> = Vec::new();
            let last = items.len() - 1;
            for (index, (level, marker, spacing, content, extra)) in items.into_iter().enumerate() {
                // 開いている項目のどれかの兄弟か、最後の項目の子
                let level = level.index(open.len() + 1);
                let indent = match open.get(level) {
                    Some(&(indent, _)) => indent,
                    None => open.last().map_or(0, |&(_, body)| body),
                };
                open.truncate(level);
                let body = indent + marker.len() + spacing.len();
                open.push((indent, body));
                lines.push(format!("{}{marker}{spacing}{content}", " ".repeat(indent)));
                match extra {
                    _ if index == last => {}
                    1 => lines.push(String::new()),
                    2 => lines.push(format!("{}more", " ".repeat(body))),
                    _ => {}
                }
            }
            lines
        })
    }

    /// Markdown の仕様に近い親: 上の項目のうち、中身の始まりが自分の字下げ以下のいちばん近いもの（行の番号）
    fn parent(lines: &[String], line: usize) -> Option<usize> {
        let own = Item::parse(&lines[line])?.columns(WIDTH.get());
        (0..line).rev().find(|&above| {
            Item::parse(&lines[above])
                .is_some_and(|item| item.columns(WIDTH.get()).body <= own.indent)
        })
    }

    /// 1 つ前の兄弟（親が同じ、いちばん近い上の項目）
    fn previous_sibling(lines: &[String], line: usize) -> Option<usize> {
        let parent = parent(lines, line);
        (0..line).rev().find(|&above| {
            Item::parse(&lines[above]).is_some() && self::parent(lines, above) == parent
        })
    }

    /// 最後の行で `depth` に字下げを変えたあとの行（変えなければ `None`）と、置き換え
    fn shifted_last(
        lines: &[String],
        at: usize,
        depth: Depth,
        width: TabWidth,
    ) -> Option<(Vec<String>, LineEdit)> {
        let (line, above) = lines.split_last().expect("a line");
        let edit = Lists::Markdown.shift(line, at, above.iter().rev(), depth, width)?;
        let mut after = line.clone();
        after.replace_range(edit.range.clone(), &edit.text);
        let mut lines = above.to_vec();
        lines.push(after);
        Some((lines, edit))
    }

    /// 行（上から下へ）と、最後の行の文字の境界のどれか
    fn with_cursor_on_the_last_line(
        lines: impl Strategy<Value = Vec<String>>,
    ) -> impl Strategy<Value = (Vec<String>, usize)> {
        lines.prop_flat_map(|lines| {
            let last = lines.last().expect("a line");
            let boundaries: Vec<usize> = last
                .char_indices()
                .map(|(at, _)| at)
                .chain([last.len()])
                .collect();
            (Just(lines), prop::sample::select(boundaries))
        })
    }

    proptest! {
        /// Enter の置き換えは行の中の文字の境界にあり、カーソルは入れた文字列の後ろ。続けたなら、新しい行は
        /// 同じ字下げの項目で、カーソルはその中身の始まり（番号は同じか 1 つ増える。チェックボックスは空）。中身の
        /// ない項目なら、Shift-Tab と同じ置き換え（印から後ろはそのままで、カーソルは行末）か、字下げがなければ
        /// 行を空にする
        #[test]
        fn enter_opens_an_item_of_the_same_shape(
            (line, at) in line_and_cursor(item_line()),
            above in lines_above(),
            below in lines_above(),
        ) {
            let above = above.iter().rev();
            let around = Around { above: above.clone(), below: &below };
            let Some(edit) = Lists::Markdown.break_line(&line, at, around, WIDTH) else {
                // 続けないのは、カーソルが中身より前のときだけ
                let item = Item::parse(&line).expect("an item");
                prop_assert!(at < item.content);
                return Ok(());
            };
            prop_assert!(edit.range.end <= line.len());
            prop_assert!(line.is_char_boundary(edit.range.start) && line.is_char_boundary(edit.range.end));
            let mut after = line.clone();
            after.replace_range(edit.range.clone(), &edit.text);
            let old = Item::parse(&line).expect("an item");
            if old.content == line.len() {
                if indent_column(old.indent, WIDTH.get()) == 0 {
                    // 終えたなら、行は空
                    prop_assert_eq!(after, "");
                    prop_assert_eq!(edit.cursor, 0);
                    return Ok(());
                }
                // 浅くしたなら、Shift-Tab と同じ。印から後ろはそのままで、カーソルは行末
                let shallower = Lists::Markdown.shift(&line, at, above, Depth::Shallower, WIDTH);
                prop_assert_eq!(Some(&edit), shallower.as_ref());
                let new = Item::parse(&after).expect("still an item");
                prop_assert_eq!(&after[new.indent.len()..], &line[old.indent.len()..]);
                prop_assert_eq!(edit.cursor, after.len());
                return Ok(());
            }
            prop_assert_eq!(edit.cursor, edit.range.start + edit.text.len());
            let (first, second) = after.split_once('\n').expect("a new line");
            prop_assert_eq!(first, &line[..at]);
            let new = Item::parse(second).expect("the new line is an item");
            prop_assert_eq!(edit.cursor, first.len() + 1 + new.content);
            prop_assert_eq!(new.indent, old.indent);
            prop_assert_eq!(new.spacing, old.spacing);
            prop_assert_eq!(new.task.is_some(), old.task.is_some());
            prop_assert!(second[new.content..].starts_with(line[at..].trim_start_matches(is_blank)));
            match (old.marker, new.marker) {
                (Marker::Bullet(a), Marker::Bullet(b)) => prop_assert_eq!(a, b),
                (
                    Marker::Ordered { number: a, delimiter: x, .. },
                    Marker::Ordered { number: b, delimiter: y, .. },
                ) => {
                    // 同じ番号のままにするか 1 つ増やすかは、兄弟で決まる（単体テスト）
                    prop_assert!(b == a || b == a + 1, "{a} became {b}");
                    prop_assert_eq!(x, y);
                }
                (old, new) => prop_assert!(false, "{old:?} became {new:?}"),
            }
            if new.task.is_some() {
                prop_assert!(second[new.indent.len()..].contains("[ ]"));
            }
        }

        /// Tab / Shift-Tab は字下げだけを変える: 印から後ろはそのままで、カーソルは同じ文字の上（字下げの中なら
        /// 行の中の文字の境界）。深くすれば字下げの列は増え、浅くすれば減る（行頭まで）。浅くしないのは、
        /// 字下げがないときだけ
        #[test]
        fn shifting_changes_only_the_indent(
            (line, at) in line_and_cursor(item_line()),
            above in lines_above(),
            deeper in any::<bool>(),
            width in 1usize..=8,
        ) {
            let width = TabWidth::new(width).expect("a width");
            let depth = if deeper { Depth::Deeper } else { Depth::Shallower };
            let old = Item::parse(&line).expect("an item");
            let column = indent_column(old.indent, width.get());
            let Some(edit) = Lists::Markdown.shift(&line, at, above.iter().rev(), depth, width) else {
                prop_assert_eq!(depth, Depth::Shallower);
                prop_assert_eq!(column, 0);
                return Ok(());
            };
            let mut after = line.clone();
            after.replace_range(edit.range.clone(), &edit.text);
            let new = Item::parse(&after).expect("still an item");
            prop_assert_eq!(&after[new.indent.len()..], &line[old.indent.len()..]);
            let moved = indent_column(new.indent, width.get());
            match depth {
                Depth::Deeper => prop_assert!(moved > column, "{column} -> {moved}"),
                Depth::Shallower => prop_assert!(moved < column, "{column} -> {moved}"),
            }
            prop_assert!(edit.cursor <= after.len() && after.is_char_boundary(edit.cursor));
            if at >= old.indent.len() {
                prop_assert_eq!(&after[edit.cursor..], &line[at..]);
            }
        }

        /// 字下げにタブ文字のある項目は、字下げの幅 1 つ分ずつ動き、深くしてから浅くすると行もカーソルも元に戻る
        #[test]
        fn tab_indented_items_shift_by_the_width_and_back(
            (line, at) in line_and_cursor(item_line()),
            above in lines_above(),
            width in 1usize..=8,
        ) {
            prop_assume!(Item::parse(&line).expect("an item").indent.contains('\t'));
            let width = TabWidth::new(width).expect("a width");
            let above = above.iter().rev();
            let deeper = Lists::Markdown
                .shift(&line, at, above.clone(), Depth::Deeper, width)
                .expect("an item");
            let mut once = line.clone();
            once.replace_range(deeper.range.clone(), &deeper.text);
            let old = Item::parse(&line).expect("an item");
            let new = Item::parse(&once).expect("still an item");
            prop_assert_eq!(&once[new.indent.len()..], &line[old.indent.len()..]);
            prop_assert_eq!(
                indent_column(new.indent, width.get()),
                indent_column(old.indent, width.get()) + width.get()
            );
            let back = Lists::Markdown
                .shift(&once, deeper.cursor, above, Depth::Shallower, width)
                .expect("an indented item");
            let mut twice = once.clone();
            twice.replace_range(back.range.clone(), &back.text);
            prop_assert_eq!(twice, line);
            prop_assert_eq!(back.cursor, at);
        }

        /// 形の整ったリストで、Tab は項目を 1 つ前の兄弟の子にする（兄弟がなければ親は変わらない）。Shift-Tab は
        /// 親の兄弟にする（親がなければ動かない）。どちらも字下げの幅の設定によらない
        #[test]
        fn tab_and_shift_tab_follow_the_shape_of_the_list(
            (lines, at) in with_cursor_on_the_last_line(well_formed_list()),
            width in 1usize..=8,
        ) {
            let width = TabWidth::new(width).expect("a width");
            let last = lines.len() - 1;
            let (deeper, edit) = shifted_last(&lines, at, Depth::Deeper, width).expect("an item");
            let default = shifted_last(&lines, at, Depth::Deeper, WIDTH).map(|(_, edit)| edit);
            prop_assert_eq!(Some(&edit), default.as_ref());
            let expected = previous_sibling(&lines, last).or_else(|| parent(&lines, last));
            prop_assert_eq!(parent(&deeper, last), expected);
            match (parent(&lines, last), shifted_last(&lines, at, Depth::Shallower, width)) {
                (Some(old), Some((shallower, _))) => {
                    prop_assert_eq!(parent(&shallower, last), parent(&lines, old));
                }
                (None, None) => {}
                (parent, shallower) => {
                    prop_assert!(false, "parent {parent:?}, shift-tab {shallower:?}");
                }
            }
        }

        /// 形の整ったリストで、Tab のあと Shift-Tab は行もカーソルも元に戻す。Shift-Tab のあと Tab は行を元に戻し、
        /// カーソルも戻す（字下げの中にいたカーソルは、Shift-Tab で消した所へ寄るので除く）
        #[test]
        fn tab_and_shift_tab_undo_each_other_in_a_well_formed_list(
            (lines, at) in with_cursor_on_the_last_line(well_formed_list()),
        ) {
            let (deeper, edit) = shifted_last(&lines, at, Depth::Deeper, WIDTH).expect("an item");
            let (back, undo) = shifted_last(&deeper, edit.cursor, Depth::Shallower, WIDTH)
                .expect("an indented item");
            prop_assert_eq!(&back, &lines);
            prop_assert_eq!(undo.cursor, at);
            if let Some((shallower, edit)) = shifted_last(&lines, at, Depth::Shallower, WIDTH) {
                let (again, redo) = shifted_last(&shallower, edit.cursor, Depth::Deeper, WIDTH)
                    .expect("an item");
                prop_assert_eq!(&again, &lines);
                let indent = Item::parse(&lines[lines.len() - 1]).expect("an item").indent;
                if at >= indent.len() {
                    prop_assert_eq!(redo.cursor, at);
                }
            }
        }

        /// 項目の印で始まらない行には、どのキーも効かない
        #[test]
        fn lines_without_a_marker_are_left_alone(
            (line, at) in line_and_cursor("[ \\ta-z>#|`.]{0,12}"),
            above in lines_above(),
            below in lines_above(),
        ) {
            let above = above.iter().rev();
            for depth in [Depth::Deeper, Depth::Shallower] {
                prop_assert_eq!(Lists::Markdown.shift(&line, at, above.clone(), depth, WIDTH), None);
            }
            let around = Around { above: above.clone(), below: &below };
            prop_assert_eq!(Lists::Markdown.break_line(&line, at, around, WIDTH), None);
            let around = Around { above, below: &below };
            prop_assert_eq!(Lists::Markdown.open_below(&line, around, WIDTH), None);
            prop_assert_eq!(Lists::Markdown.open_above(&line), None);
        }

        /// `o` の頭は、行末で打つ Enter が入れる頭と同じ。`O` の頭は、同じ字下げ・印（番号も）・空白の、中身のない
        /// 項目。中身のない項目では、どちらも印を入れない
        #[test]
        fn opening_a_line_matches_enter_at_the_line_end(
            line in item_line(),
            above in lines_above(),
            below in lines_above(),
        ) {
            let around = || Around { above: above.iter().rev(), below: &below };
            let item = Item::parse(&line).expect("an item");
            let open = Lists::Markdown.open_below(&line, around(), WIDTH);
            let back = Lists::Markdown.open_above(&line);
            if item.is_empty(&line) {
                prop_assert_eq!(open, None);
                prop_assert_eq!(back, None);
                return Ok(());
            }
            let enter = Lists::Markdown
                .break_line(&line, line.len(), around(), WIDTH)
                .expect("an item with content");
            prop_assert_eq!(open.map(|head| format!("\n{head}")), Some(enter.text));
            let back = back.expect("an item with content");
            let new = Item::parse(&back).expect("an item");
            prop_assert!(new.is_empty(&back));
            prop_assert_eq!(new.indent, item.indent);
            prop_assert_eq!(new.spacing, item.spacing);
            prop_assert_eq!(new.marker, item.marker);
            prop_assert_eq!(new.task.is_some(), item.task.is_some());
        }
    }
}
