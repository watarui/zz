//! 保存時の改行コード。メモリ上は常に LF で持つ。

use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnding {
    Lf,
    Crlf,
    Cr,
}

impl LineEnding {
    pub const ALL: [Self; 3] = [Self::Lf, Self::Crlf, Self::Cr];

    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Cr => "CR",
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// 最初に現れた改行を返す。改行がなければ `None`。
    #[must_use]
    pub fn detect(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let index = bytes.iter().position(|&b| b == b'\n' || b == b'\r')?;
        Some(match (bytes[index], bytes.get(index + 1)) {
            (b'\n', _) => Self::Lf,
            (_, Some(b'\n')) => Self::Crlf,
            _ => Self::Cr,
        })
    }

    /// CRLF と CR を LF にそろえる。CR がなければ写さない（大きいファイルの読み込みで全文を写さないため）
    #[must_use]
    pub fn normalize(text: &str) -> Cow<'_, str> {
        if !text.contains('\r') {
            return Cow::Borrowed(text);
        }
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    }

    /// LF をこの改行コードに置き換える。LF のままでよいとき・改行がないときは写さない（大きいファイルの保存で
    /// 全文を写さないため）
    #[must_use]
    pub fn apply(self, text: &str) -> Cow<'_, str> {
        if self == Self::Lf || !text.contains('\n') {
            return Cow::Borrowed(text);
        }
        Cow::Owned(text.replace('\n', self.as_str()))
    }
}

/// 読み込んだテキストにあった改行コード
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedLineEndings {
    /// 改行がない
    None,
    /// 1 種類だけ
    Uniform(LineEnding),
    /// 混在。改行ごとに、出てきた順（LF にそろえたテキストの `\n` と 1 対 1）
    Mixed(Vec<LineEnding>),
}

impl DetectedLineEndings {
    /// 読んだままのテキスト（LF にそろえる前）の改行を、出てきた順に調べる
    #[must_use]
    pub fn detect(raw: &str) -> Self {
        let bytes = raw.as_bytes();
        // CR がなければ、改行はどれも LF（大きいファイルでも 1 バイトずつ見て回らない）
        if !bytes.contains(&b'\r') {
            return if bytes.contains(&b'\n') {
                Self::Uniform(LineEnding::Lf)
            } else {
                Self::None
            };
        }
        let mut first: Option<(LineEnding, usize)> = None;
        let mut mixed: Option<Vec<LineEnding>> = None;
        let mut index = 0;
        while index < bytes.len() {
            let ending = match bytes[index] {
                b'\n' => LineEnding::Lf,
                b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                    index += 1;
                    LineEnding::Crlf
                }
                b'\r' => LineEnding::Cr,
                _ => {
                    index += 1;
                    continue;
                }
            };
            index += 1;
            match (&mut mixed, &mut first) {
                (Some(all), _) => all.push(ending),
                (None, None) => first = Some((ending, 1)),
                (None, Some((seen, count))) if *seen == ending => *count += 1,
                (None, Some((seen, count))) => {
                    let mut all = vec![*seen; *count];
                    all.push(ending);
                    mixed = Some(all);
                }
            }
        }
        match (mixed, first) {
            (Some(all), _) => Self::Mixed(all),
            (None, Some((ending, _))) => Self::Uniform(ending),
            (None, None) => Self::None,
        }
    }
}

/// 改行の種類。CSV / TSV では、クォートしたセルの中の改行と行の区切りを分ける
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BreakKind {
    /// 行の区切り（CSV / TSV 以外では、すべての改行）
    Line,
    /// クォートしたセルの中の改行
    InCell,
}

/// 新しく増えた改行の既定（行の区切りとセルの中）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DefaultLineEndings {
    /// 行の区切り（CSV / TSV 以外では、すべての改行）
    pub line: LineEnding,
    /// クォートしたセルの中の改行
    pub in_cell: LineEnding,
}

impl DefaultLineEndings {
    /// どの改行も同じ改行コード
    #[must_use]
    pub const fn uniform(ending: LineEnding) -> Self {
        Self {
            line: ending,
            in_cell: ending,
        }
    }

    #[must_use]
    pub fn is_uniform(self) -> bool {
        self.line == self.in_cell
    }

    /// その種類の改行の既定
    #[must_use]
    pub const fn of(self, kind: BreakKind) -> LineEnding {
        match kind {
            BreakKind::Line => self.line,
            BreakKind::InCell => self.in_cell,
        }
    }
}

/// 混在したファイルを読んだときの改行の記録（既定だけで元どおりに書けるファイルにはない）。
/// テキストの写しは持たず、行ごとのハッシュで保存のときの差分をとる。
///
/// `Debug` は手書き: 行ごとのハッシュは本文から作った値なので、行の数だけを出す（調べる役にも立たない）。
/// 改行ごとの改行コードと種類は、改行コードと種類ごとの数にまとめる（1 行ずつ並べると、大きいファイルでは
/// ログの上限で切れて何もわからない）。セルの中の改行は ` in cell` をつけて分ける（CSV / TSV で、行の区切りと
/// セルの中で改行コードが違うのが、混在したファイルのよくある形なので）
/// （`OriginalLineEndings { lines: <4 lines>, endings: <2 CRLF, 1 LF in cell> }`。行の数は先に書く）
#[derive(Clone, PartialEq, Eq)]
pub struct OriginalLineEndings {
    /// 改行ごとの改行コードと種類
    endings: Vec<(LineEnding, BreakKind)>,
    /// 行ごとのハッシュ（[`line_hashes`]）
    lines: Vec<u64>,
}

impl std::fmt::Debug for OriginalLineEndings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OriginalLineEndings")
            .field("lines", &format_args!("<{} lines>", self.lines.len()))
            .field("endings", &EndingCounts(&self.endings))
            .finish()
    }
}

/// 改行の記録の、改行コードと種類ごとの数（`Debug` だけに使う）。多い順に並べ、同じ数なら行の区切り・セルの中、
/// LF・CRLF・CR の順。改行がなければ `<none>`
struct EndingCounts<'a>(&'a [(LineEnding, BreakKind)]);

impl std::fmt::Debug for EndingCounts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let index = |ending: LineEnding| match ending {
            LineEnding::Lf => 0,
            LineEnding::Crlf => 1,
            LineEnding::Cr => 2,
        };
        let (mut line, mut in_cell) = ([0_usize; 3], [0_usize; 3]);
        for &(ending, kind) in self.0 {
            match kind {
                BreakKind::Line => line[index(ending)] += 1,
                BreakKind::InCell => in_cell[index(ending)] += 1,
            }
        }
        let mut counts: Vec<(usize, LineEnding, &str)> = [(line, ""), (in_cell, " in cell")]
            .into_iter()
            .flat_map(|(counts, suffix)| {
                LineEnding::ALL
                    .into_iter()
                    .map(move |ending| (counts[index(ending)], ending, suffix))
            })
            .filter(|&(count, ..)| count > 0)
            .collect();
        // 同じ数の並びは保つ（安定な並べ替え）
        counts.sort_by_key(|&(count, ..)| std::cmp::Reverse(count));
        if counts.is_empty() {
            return f.write_str("<none>");
        }
        f.write_str("<")?;
        for (position, (count, ending, suffix)) in counts.into_iter().enumerate() {
            if position > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{count} {}{suffix}", ending.display_name())?;
        }
        f.write_str(">")
    }
}

impl OriginalLineEndings {
    /// LF にそろえたテキストと、その改行ごとの改行コードと種類から作る。改行の数が合わなければ `None`
    #[must_use]
    pub fn new(text: &str, endings: Vec<(LineEnding, BreakKind)>) -> Option<Self> {
        (endings.len() == break_count(text)).then(|| Self {
            endings,
            lines: line_hashes(text),
        })
    }

    #[must_use]
    pub fn endings(&self) -> &[(LineEnding, BreakKind)] {
        &self.endings
    }

    #[must_use]
    pub fn lines(&self) -> &[u64] {
        &self.lines
    }
}

/// LF にそろえたテキストの改行の数
#[must_use]
pub fn break_count(text: &str) -> usize {
    text.bytes().filter(|&byte| byte == b'\n').count()
}

/// 行ごとのハッシュ。行は改行で区切った中身で、末尾の改行の後ろは行にしない（空のテキストは空の行 1 つ）。
/// 改行で終わるテキストなら行の数と改行の数が同じ、終わらなければ行が 1 つ多い
#[must_use]
pub fn line_hashes(text: &str) -> Vec<u64> {
    let body = if text.is_empty() {
        text
    } else {
        text.strip_suffix('\n').unwrap_or(text)
    };
    body.split('\n').map(line_hash).collect()
}

/// 1 行（改行を含めない中身）のハッシュ。同じプロセスの中では、同じ中身なら同じ値
#[must_use]
pub(crate) fn line_hash(line: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    line.hash(&mut hasher);
    hasher.finish()
}

/// 保存するときの改行コード
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveLineEndings {
    /// すべての改行を同じ改行コードで
    Uniform(LineEnding),
    /// LF にそろえたテキストの改行ごと（足りなければ残りは LF。[`crate::encoding::encode`] に渡す前に数をそろえる）
    PerLine(Vec<LineEnding>),
}

impl SaveLineEndings {
    /// LF をこの改行コードに置き換える。すべて LF で書くなら写さない（[`LineEnding::apply`]）
    #[must_use]
    pub fn apply<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self {
            Self::Uniform(ending) => ending.apply(text),
            Self::PerLine(endings) => {
                let mut out = String::with_capacity(text.len() + endings.len());
                let mut endings = endings.iter();
                let mut pieces = text.split('\n').peekable();
                while let Some(piece) = pieces.next() {
                    out.push_str(piece);
                    if pieces.peek().is_some() {
                        out.push_str(endings.next().copied().unwrap_or(LineEnding::Lf).as_str());
                    }
                }
                Cow::Owned(out)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_normalizes_line_endings() {
        assert_eq!(LineEnding::detect("abc"), None);
        assert_eq!(LineEnding::detect("a\r\nb\nc"), Some(LineEnding::Crlf));
        assert_eq!(LineEnding::detect("a\rb\r\n"), Some(LineEnding::Cr));
        assert_eq!(LineEnding::detect("a\nb\r\n"), Some(LineEnding::Lf));
        assert_eq!(LineEnding::detect("a\r"), Some(LineEnding::Cr));
        assert_eq!(LineEnding::normalize("a\r\nb\rc\n\r\r\n"), "a\nb\nc\n\n\n");
        assert_eq!(LineEnding::Cr.apply("a\nb\n"), "a\rb\r");
        assert_eq!(LineEnding::Crlf.apply("a\n\nb"), "a\r\n\r\nb");
        assert_eq!(LineEnding::Lf.apply("a\nb"), "a\nb");
    }

    #[test]
    fn normalizing_text_without_cr_does_not_copy() {
        assert!(matches!(
            LineEnding::normalize("a\nb\n"),
            Cow::Borrowed("a\nb\n")
        ));
        assert!(matches!(LineEnding::normalize(""), Cow::Borrowed("")));
        assert!(matches!(LineEnding::normalize("a\r\nb"), Cow::Owned(_)));
    }

    #[test]
    fn display_names() {
        let names: Vec<&str> = LineEnding::ALL.iter().map(|e| e.display_name()).collect();
        assert_eq!(names, ["LF", "CRLF", "CR"]);
    }

    /// 改行の記録の `Debug`（保存した Event の Debug に入ってログに出る）は、行ごとのハッシュ（本文から作った値）を
    /// 出さず、行の数だけを出す。改行は、改行コードと種類ごとの数にまとめる（多い順。セルの中は ` in cell`）
    #[test]
    fn original_line_endings_debug_shows_only_counts() {
        let endings = vec![
            (LineEnding::Crlf, BreakKind::Line),
            (LineEnding::Lf, BreakKind::InCell),
            (LineEnding::Crlf, BreakKind::Line),
        ];
        let original = OriginalLineEndings::new("a\n\"b\nc\"\nd", endings).unwrap();
        let shown = format!("{original:?}");
        assert_eq!(
            shown,
            "OriginalLineEndings { lines: <4 lines>, endings: <2 CRLF, 1 LF in cell> }"
        );
        for hash in original.lines() {
            assert!(!shown.contains(&hash.to_string()), "{shown}");
        }
        // 同じ数なら行の区切りが先で、LF・CRLF・CR の順
        let endings = vec![
            (LineEnding::Cr, BreakKind::InCell),
            (LineEnding::Cr, BreakKind::Line),
            (LineEnding::Lf, BreakKind::Line),
        ];
        let original = OriginalLineEndings::new("a\nb\nc\n", endings).unwrap();
        assert_eq!(
            format!("{original:?}"),
            "OriginalLineEndings { lines: <3 lines>, endings: <1 LF, 1 CR, 1 CR in cell> }"
        );
        // 改行がなければ none
        let original = OriginalLineEndings::new("abc", Vec::new()).unwrap();
        assert_eq!(
            format!("{original:?}"),
            "OriginalLineEndings { lines: <1 lines>, endings: <none> }"
        );
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        proptest! {
            /// LF にそろえるのは冪等で、結果に CR は残らない
            #[test]
            fn normalization_is_idempotent(text in "[a\r\nあ]*") {
                let once = LineEnding::normalize(&text);
                prop_assert!(!once.contains('\r'));
                prop_assert_eq!(LineEnding::normalize(&once), once.clone());
            }

            /// LF だけのテキストは、どの改行コードにしてから LF に戻しても元に戻る
            #[test]
            fn line_ending_conversion_round_trips(text in "[a\nあ😀]*") {
                for ending in LineEnding::ALL {
                    let applied = ending.apply(&text);
                    prop_assert_eq!(LineEnding::normalize(&applied), text.as_str());
                }
            }
        }
    }
}
