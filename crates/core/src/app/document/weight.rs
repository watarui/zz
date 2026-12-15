//! テキストの重さ（[`TextWeight`]）。
//!
//! 開いたとき（ファイルを読んだ・読み直した・セッションから戻した）に 1 度だけ決め、重いテキストでは、画面を
//! 止める機能を、このタブで切り替えていなければ切る。決めるのは読んだときだけで、編集で重さが変わっても決め直さない
//! （打っている途中で急に全行を折り返したり解析し直したりして止まらないように）。
//!
//! 重さの軸は 2 つで、互いに独立している（大きくて行が短い・小さくて行が長い、のどちらも起きる）:
//!
//! - 大きさ（[`TextSize`]）: テキスト全体が [`LARGE_TEXT_BYTES`] を超えるか。全行を相手にする仕事（折り返し・
//!   不可視文字・色付けの解析）が重くなる
//! - 行の長さ（[`LineLength`]）: いちばん長い行が [`LONG_LINE_BYTES`] を超えるか。行の全部を相手にする仕事
//!   （1 行の組み直し）が重くなる。折り返すと、打つたびに長い行を折り返し直すので、1 字が折り返さないときの
//!   約 5 倍かかる（64 KiB の行で 72 ms、1 MB の行で 1.1 秒）
//!
//! | 機能 | 切る重さ |
//! | --- | --- |
//! | 折り返し | 大きい・長い行がある |
//! | 不可視文字 | 大きい |
//! | 色付け（Tree-sitter・正規表現のルール。CSV / TSV の列の色は切らない） | 大きい |
//!
//! 行数や平均の行の長さは持たない（それで決まる機能がない）。
//!
//! いちばん長い行が [`crate::layout::HUGE_LINE_BYTES`] 以上のファイルは、切っても重いので、開く前に尋ねる
//! （[`HugeLine`]。尋ねるのは Shell）。

use crate::i18n::Message;
use crate::layout::{LONG_LINE_BYTES, huge_line};
use crate::syntax::Language;

use super::Override;

/// 開いたときのテキストがこのバイト数を超えたら、大きいテキストとして折り返さずに開く（[`TextSize`]）。
///
/// 数えるのは、改行を LF にそろえた UTF-8 のテキストのバイト数で、ディスクの上のファイルの大きさではない
/// （CRLF のファイルは改行の数だけ、Shift_JIS・UTF-16 のファイルは文字コードの違いの分だけ、ディスクの大きさとずれる）
pub const LARGE_TEXT_BYTES: usize = 1024 * 1024;

/// 開いたとき（ファイルを読んだ・読み直した・セッションから戻した）のテキストの大きさ。
///
/// エディタコンポーネントは、折り返すなら開くときに全行を画面のスレッドで折り返す（10 MB のログで開くのに
/// 数秒かかり、メモリも数倍になる）。そこで大きいテキストは、このタブで切り替えていなければ、設定（`editor.soft_wrap`）が
/// 折り返すでも折り返さない。差分の一覧も、一覧のテキストの大きさで同じに決める。
/// 大きいテキストに、あとから折り返しを入れるときは、止まるわけを先に知らせる（[`super::Document::soft_wrap_notice`]）。
///
/// 不可視文字も、大きいテキストでは、このタブで切り替えていなければ見せない（記号を重ねる場所を読む手間が行の頭からの
/// 長さに比例し、改行のない長い行の終わりの方では 1 フレームごとに重くなる）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum TextSize {
    #[default]
    Ordinary,
    /// [`LARGE_TEXT_BYTES`] を超える
    Large,
}

impl TextSize {
    #[must_use]
    pub const fn of(text: &str) -> Self {
        Self::of_len(text.len())
    }

    /// バイト数 `len` のテキストの大きさ（[`Self::of`] と同じ。全文を 1 つの文字列で持たないときに使う）
    #[must_use]
    pub const fn of_len(len: usize) -> Self {
        if len > LARGE_TEXT_BYTES {
            Self::Large
        } else {
            Self::Ordinary
        }
    }

    /// 切り替えていないときの折り返し。`config` は設定の値で、大きいテキストなら折り返さない
    #[must_use]
    pub const fn soft_wrap(self, config: bool) -> bool {
        match self {
            Self::Ordinary => config,
            Self::Large => false,
        }
    }

    /// 切り替えていないときに不可視文字を見せるか（開いたタブではいつも見せる）。大きいテキストなら見せない
    #[must_use]
    pub const fn shows_invisibles(self) -> bool {
        match self {
            Self::Ordinary => true,
            Self::Large => false,
        }
    }

    /// 切り替えていないときに言語の色を付けるか。大きいテキストなら付けない（[`TextWeight::highlights`]）
    #[must_use]
    pub const fn highlights(self) -> bool {
        match self {
            Self::Ordinary => true,
            Self::Large => false,
        }
    }

    /// 大きいので折り返さずにいるか: 大きく、このタブ（差分の一覧なら上のバーのボタン）で選んでおらず（`choice`）、
    /// 設定（`config`）では折り返す。Shell がログに書く
    #[must_use]
    pub fn turns_off_soft_wrap(self, choice: Override, config: bool) -> bool {
        self == Self::Large && choice == Override::FollowConfig && config
    }
}

/// 開いたときのテキストの、いちばん長い行の長さ
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum LineLength {
    #[default]
    Ordinary,
    /// [`LONG_LINE_BYTES`] を超える行がある（改行は数えない）
    Long,
}

impl LineLength {
    #[must_use]
    pub fn of(text: &str) -> Self {
        if text.split('\n').any(|line| line.len() > LONG_LINE_BYTES) {
            Self::Long
        } else {
            Self::Ordinary
        }
    }
}

/// テキストの重さ: 大きさと行の長さ（モジュールの説明）。作るのは [`Self::of`] だけ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextWeight {
    size: TextSize,
    lines: LineLength,
}

impl TextWeight {
    /// `text` の重さ。大きさはバイト数で決まるので、なめるのは行の長さを見る 1 回だけ
    #[must_use]
    pub fn of(text: &str) -> Self {
        Self {
            size: TextSize::of(text),
            lines: LineLength::of(text),
        }
    }

    #[must_use]
    pub const fn size(self) -> TextSize {
        self.size
    }

    #[must_use]
    pub const fn lines(self) -> LineLength {
        self.lines
    }

    /// 切り替えていないときの折り返し。`config` は設定の値で、大きいテキストと長い行のあるテキストは折り返さない
    #[must_use]
    pub const fn soft_wrap(self, config: bool) -> bool {
        match self.lines {
            LineLength::Ordinary => self.size.soft_wrap(config),
            LineLength::Long => false,
        }
    }

    /// 重い（大きい・長い行がある）ので折り返さずにいるか: 重く、このタブで選んでおらず（`choice`）、設定（`config`）
    /// では折り返す。Shell がログに書く
    #[must_use]
    pub fn turns_off_soft_wrap(self, choice: Override, config: bool) -> bool {
        choice == Override::FollowConfig && config && !self.soft_wrap(config)
    }

    /// 切り替えていないときに不可視文字を見せるか（[`TextSize::shows_invisibles`]）
    #[must_use]
    pub const fn shows_invisibles(self) -> bool {
        self.size.shows_invisibles()
    }

    /// 切り替えていないときに言語の色を付けるか。大きいテキストは付けない（Tree-sitter は、編集のたびに少し待って
    /// 全文を解析し直し、折りたたみの候補も全文から取り直す。大きさで打ち切らないので、裏で CPU を使い続け、
    /// 古い木を捨てる仕事は画面のスレッドに残る。正規表現のルールの言語も同じく切る）
    #[must_use]
    pub const fn highlights(self) -> bool {
        self.size.highlights()
    }

    /// `before` より重いか（どちらかの軸で軽い側から重い側に変わった）
    #[must_use]
    pub fn heavier_than(self, before: Self) -> bool {
        self.size > before.size || self.lines > before.lines
    }
}

/// 開く前に尋ねるファイル: いちばん長い行が [`crate::layout::HUGE_LINE_BYTES`] 以上（開くだけで秒の単位で止まる）。
///
/// 行の長さは読むまで分からないので、Shell は読んだあと・タブを作る前に尋ね、やめたら何も開かない。尋ねるのは
/// 利用者が開いたとき（ファイルを開く・最近使ったファイル・コマンドラインの引数・ドロップ）だけで、もう開いている
/// もの（セッションから戻す・読み直す）には尋ねない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HugeLine {
    /// いちばん長い行のバイト数
    bytes: usize,
}

impl HugeLine {
    /// 読んだ本文 `text` から。尋ねなくてよければ `None`（[`HUGE_LINE_BYTES`] より短い本文はなめない）
    ///
    /// [`HUGE_LINE_BYTES`]: crate::layout::HUGE_LINE_BYTES
    #[must_use]
    pub fn of(text: &str) -> Option<Self> {
        huge_line(text).map(|bytes| Self { bytes })
    }

    /// いちばん長い行のバイト数（Shell がログに書く）
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.bytes
    }

    /// 尋ねるときの説明: 長い行の長さ（MB。小数 1 桁）と、重くなること。JSON の文法の言語（`language`）なら、
    /// 開く前に外部のツールで整形しておくこと（zz は JSON を整形しない）
    #[must_use]
    pub fn detail(self, language: &Language) -> Message {
        let template = if language.grammar() == Some("json") {
            "Its longest line is {} MB. Opening it, moving in it and typing will be slow. To avoid this, format it beforehand, for example: jq . in.json > out.json"
        } else {
            "Its longest line is {} MB. Opening it, moving in it and typing will be slow."
        };
        Message::with(template, vec![self.megabytes()])
    }

    /// いちばん長い行の長さ（MB。小数 1 桁で、切り捨て）
    fn megabytes(self) -> String {
        const MIB: usize = 1024 * 1024;
        let tenths = self.bytes.saturating_mul(10) / MIB;
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// 大きさは [`TextSize::of`] と同じで、行の長さは「改行で区切った行のどれかが上限より長い」と同じ
    #[test]
    fn the_two_axes_are_decided_independently() {
        let long = "x".repeat(LONG_LINE_BYTES + 1);
        let at_the_limit = "x".repeat(LONG_LINE_BYTES);
        let large = "line\n".repeat(LARGE_TEXT_BYTES / 5 + 1);
        let cases = [
            (
                "abc\n".to_string(),
                TextSize::Ordinary,
                LineLength::Ordinary,
            ),
            (
                at_the_limit.clone(),
                TextSize::Ordinary,
                LineLength::Ordinary,
            ),
            (
                format!("{at_the_limit}\n{long}"),
                TextSize::Ordinary,
                LineLength::Long,
            ),
            (large.clone(), TextSize::Large, LineLength::Ordinary),
            (
                format!("{large}{long}\n"),
                TextSize::Large,
                LineLength::Long,
            ),
        ];
        for (text, size, lines) in cases {
            let weight = TextWeight::of(&text);
            assert_eq!((weight.size(), weight.lines()), (size, lines));
        }
        assert_eq!(TextWeight::default(), TextWeight::of(""));
    }

    /// 開く前に尋ねるのは、いちばん長い行が 4 MiB 以上のファイル。説明は長さを MB で書き、JSON の言語なら、先に
    /// 整形しておくことを添える
    #[test]
    fn a_file_with_a_huge_line_is_asked_about_before_opening() {
        use crate::layout::HUGE_LINE_BYTES;
        use crate::syntax::Languages;

        let languages = Languages::builtin();
        let (plain, json) = (languages.plain(), languages.by_name("JSON").unwrap());
        let below = "x".repeat(HUGE_LINE_BYTES - 1);
        assert_eq!(HugeLine::of(&below), None);
        let huge = format!("[{}]\n", "1,".repeat(HUGE_LINE_BYTES / 2));
        let asked = HugeLine::of(&huge).unwrap();
        assert_eq!(asked.bytes(), HUGE_LINE_BYTES + 2, "[ と ] も行のうち");
        assert_eq!(
            asked.detail(&plain).to_string(),
            "Its longest line is 4.0 MB. Opening it, moving in it and typing will be slow."
        );
        assert!(
            asked
                .detail(&json)
                .to_string()
                .ends_with("format it beforehand, for example: jq . in.json > out.json")
        );
    }

    proptest! {
        /// [`TextWeight::of`] の大きさは [`TextSize::of`] と同じで、行の長さは、行（改行を除く）を 1 つずつ写して
        /// 長さを比べたものと同じ。行の長さは上限の前後を、行の数と全体の大きさは上限をまたぐように選ぶ
        #[test]
        fn weight_is_the_size_and_the_longest_line(
            lengths in proptest::collection::vec(
                prop_oneof![
                    0usize..8,
                    LONG_LINE_BYTES - 2..LONG_LINE_BYTES + 3,
                ],
                0..20,
            ),
            padding in prop_oneof![Just(0usize), LARGE_TEXT_BYTES - 64..LARGE_TEXT_BYTES + 64],
            ends_with_newline in any::<bool>(),
        ) {
            let mut text = lengths
                .iter()
                .map(|&length| "y".repeat(length))
                .collect::<Vec<_>>()
                .join("\n");
            // 短い行を並べて、全体を上限の前後の大きさにする
            let missing = padding.saturating_sub(text.len());
            text.push_str(&"\nab".repeat(missing.div_ceil(3)));
            if ends_with_newline {
                text.push('\n');
            }
            let weight = TextWeight::of(&text);
            prop_assert_eq!(weight.size(), TextSize::of(&text));
            let longest = text.lines().map(str::len).max().unwrap_or(0);
            prop_assert_eq!(weight.lines() == LineLength::Long, longest > LONG_LINE_BYTES);
        }
    }
}
