//! 利用者のコマンドと AI の結果を、テキストの置き換えと置き換え後の選択に直す。
//!
//! 状態に触れない純粋関数としてここに置き、
//! 結果は effects as data（[`Edit`]: 置き換えと選択の値）で返す。
//! コマンドを動かす・ビジュアルモードを抜ける・ステータスに出すのは呼ぶ側の仕事。
//! 範囲はすべて UTF-8 のバイトオフセット。

// 範囲を 1 つだけ持つ Vec を、わざと作っている（選択が 1 つの場合）
#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;

use crate::config::{CommandInput, CommandOutput};

/// テキストの一部の置き換え。`range` は置き換える前のテキストでの範囲。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

/// 置き換えた後の選択。カーソルだけか範囲を選ぶかで扱いが違うので sum type にした。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionAfter {
    /// カーソルだけ（範囲を選ばない）
    Cursor(usize),
    /// 置き換えた範囲をそれぞれ選ぶ（置き換えた後のテキストでの範囲）
    Ranges(Vec<Range<usize>>),
}

/// 置き換え（前から順、重ならない）と、その後の選択
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub replacements: Vec<Replacement>,
    pub selection: SelectionAfter,
}

impl Edit {
    /// `text` に置き換えを当てた結果。画面側がエディタ部品に渡す代わりに、テストで結果を確かめるのにも使う。
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        let (mut output, rest) = self.replacements.iter().fold(
            (String::with_capacity(text.len()), 0),
            |(mut output, from), replacement| {
                output.push_str(text.get(from..replacement.range.start).unwrap_or_default());
                output.push_str(&replacement.text);
                (output, replacement.range.end)
            },
        );
        output.push_str(text.get(rest..).unwrap_or_default());
        output
    }

    /// 置き換えを 1 つにまとめる（最初の置き換えの先頭から最後の置き換えの末尾まで）。
    ///
    /// エディタ部品は 1 回の置き換えを 1 回の「元に戻す」にするので、複数の範囲への結果も
    /// 1 回で戻せるように、まとめてから渡す。置き換えがなければ `None`。
    #[must_use]
    pub fn merged(&self, text: &str) -> Option<Replacement> {
        let first = self.replacements.first()?;
        let last = self.replacements.last()?;
        let range = first.range.start..last.range.end;
        let inner = Self {
            replacements: self
                .replacements
                .iter()
                .map(|replacement| Replacement {
                    range: replacement.range.start - range.start
                        ..replacement.range.end - range.start,
                    text: replacement.text.clone(),
                })
                .collect(),
            selection: SelectionAfter::Cursor(0),
        };
        let text = inner.apply(text.get(range.clone()).unwrap_or_default());
        Some(Replacement { range, text })
    }
}

/// 利用者のコマンドを 1 回動かす分。矩形選択なら行ごとに 1 つずつ作る
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// 結果を入れる範囲（動かす前のテキストでの範囲）
    pub range: Range<usize>,
    /// 動かす前の `range` の中身（結果を当てる前に、変わっていないか比べる）
    pub original: String,
    /// 標準入力に渡すもの（`input = "none"` なら空）
    pub stdin: String,
    /// 何番目か（1 始まり）。環境変数 `ZZ_INDEX` で渡し、連番を作れるようにする
    pub index: usize,
}

/// 利用者のコマンドを、どの範囲に何を渡して動かすかを決める。
///
/// - `selections` が空なら `current`（今の選択）を使う。範囲はテキストの中に収め、文字の境目にそろえる。
/// - 選択範囲を渡すコマンドは、どれも何も選んでいなければファイル全体を渡す。
#[must_use]
pub fn command_jobs(
    input: CommandInput,
    text: &str,
    selections: &[Range<usize>],
    current: Range<usize>,
) -> Vec<Job> {
    let mut ranges: Vec<Range<usize>> = if selections.is_empty() {
        vec![clamp(text, &current)]
    } else {
        selections.iter().map(|range| clamp(text, range)).collect()
    };
    ranges.sort_by_key(|range| range.start);
    if input == CommandInput::Selection && ranges.iter().all(Range::is_empty) {
        ranges = vec![0..text.len()];
    }
    ranges
        .into_iter()
        .enumerate()
        .map(|(at, range)| {
            let original = text.get(range.clone()).unwrap_or_default().to_string();
            let stdin = match input {
                CommandInput::Selection => original.clone(),
                CommandInput::None => String::new(),
            };
            Job {
                range,
                original,
                stdin,
                index: at + 1,
            }
        })
        .collect()
}

/// 結果をテキストのどこに入れるか（[`CommandOutput`] のうち、テキストを変えるもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// 渡した範囲を置き換える
    Replace,
    /// 範囲の後ろに入れる
    Insert,
}

impl Placement {
    /// テキストを変えない使い道（クリップボード・ステータスバー）なら `None`
    #[must_use]
    pub const fn of(output: CommandOutput) -> Option<Self> {
        match output {
            CommandOutput::Replace => Some(Self::Replace),
            CommandOutput::Insert => Some(Self::Insert),
            CommandOutput::Clipboard | CommandOutput::Show => None,
        }
    }
}

/// 利用者のコマンドの結果（`outputs` は `jobs` と同じ順）をテキストに入れる。
///
/// - 範囲の中身が改行で終わっていなければ、結果の最後の改行を 1 つ落とす（`uuidgen` や `echo` の改行）。
///   改行で終わる範囲（行ごとの選択）なら、結果も改行で終える。
/// - 1 か所なら、置き換えは入れた文字の先頭に、生成（何も渡さない）と後ろに入れるときは末尾にカーソルを置く。
///   複数なら入れたそれぞれを選ぶ。
///
/// # Errors
///
/// コマンドを動かしている間に範囲の中身が変わっていたら [`TextChanged`] を返す（テキストは変えない）。
pub fn command_edit(
    placement: Placement,
    input: CommandInput,
    text: &str,
    jobs: &[Job],
    outputs: Vec<String>,
) -> Result<Edit, TextChanged> {
    if jobs
        .iter()
        .any(|job| text.get(job.range.clone()) != Some(job.original.as_str()))
    {
        return Err(TextChanged);
    }
    let cursor = match (placement, input) {
        (Placement::Replace, CommandInput::Selection) => Cursor::Start,
        _ => Cursor::End,
    };
    let (ranges, outputs) = jobs
        .iter()
        .zip(outputs)
        .map(|(job, output)| {
            let output = fit_newline(output, &job.original);
            let range = match placement {
                Placement::Replace => job.range.clone(),
                Placement::Insert => job.range.end..job.range.end,
            };
            (range, output)
        })
        .unzip();
    Ok(replace(ranges, outputs, cursor))
}

/// 結果の最後の改行を、範囲の中身に合わせる
fn fit_newline(mut output: String, original: &str) -> String {
    if original.ends_with('\n') {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
    } else if output.ends_with('\n') {
        output.pop();
    }
    output
}

/// 置き換えが 1 か所のとき、カーソルをどこに置くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cursor {
    /// 入れた文字の先頭（変換・AI の結果）
    Start,
    /// 入れた文字の後ろ（生成。続けて打てるように）
    End,
}

/// AI や利用者のコマンドの結果を適用できなかった（頼んだ後にテキストが変わった）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChanged;

impl std::fmt::Display for TextChanged {
    /// 利用者に見せる文
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("テキストが変わったため適用できませんでした")
    }
}

impl std::error::Error for TextChanged {}

/// AI の書き換えの結果を `range` に入れる。カーソルは入れた文字の先頭に置く。
///
/// # Errors
///
/// `range` の今の中身が、AI に渡したとき（`original`）と違えば [`TextChanged`] を返す。
pub fn ai_result_edit(
    text: &str,
    range: Range<usize>,
    original: &str,
    replacement: String,
) -> Result<Edit, TextChanged> {
    if text.get(range.clone()) != Some(original) {
        return Err(TextChanged);
    }
    Ok(replace(vec![range], vec![replacement], Cursor::Start))
}

/// テキストの中に収め、文字の境目にそろえる（後ろが前より前なら空の範囲にする）
fn clamp(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(range.start);
    let end = text.floor_char_boundary(range.end).max(start);
    start..end
}

/// 前から順の置き換えと、置き換えた後のテキストでの範囲（前の置き換えで伸び縮みした分だけずらす）
fn replace(ranges: Vec<Range<usize>>, outputs: Vec<String>, cursor: Cursor) -> Edit {
    let (replacements, new_ranges): (Vec<_>, Vec<_>) = ranges
        .into_iter()
        .zip(outputs)
        .scan(0isize, |shift, (range, text)| {
            let start = range.start.saturating_add_signed(*shift);
            *shift += signed(text.len()) - signed(range.len());
            let new_range = start..start + text.len();
            Some((Replacement { range, text }, new_range))
        })
        .unzip();
    let selection = match (new_ranges.as_slice(), cursor) {
        ([only], Cursor::Start) => SelectionAfter::Cursor(only.start),
        ([only], Cursor::End) => SelectionAfter::Cursor(only.end),
        _ => SelectionAfter::Ranges(new_ranges),
    };
    Edit {
        replacements,
        selection,
    }
}

/// テキストの長さは `isize::MAX` を超えない
fn signed(length: usize) -> isize {
    isize::try_from(length).unwrap_or(isize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn replacement(range: Range<usize>, text: &str) -> Replacement {
        Replacement {
            range,
            text: text.to_string(),
        }
    }

    /// `jobs` の標準入力をそれぞれ `convert` に通した結果を当てる（コマンドを動かした代わり）
    fn run(
        placement: Placement,
        input: CommandInput,
        text: &str,
        selections: &[Range<usize>],
        current: Range<usize>,
        convert: impl Fn(&Job) -> String,
    ) -> Edit {
        let jobs = command_jobs(input, text, selections, current);
        let outputs = jobs.iter().map(convert).collect();
        command_edit(placement, input, text, &jobs, outputs).unwrap()
    }

    fn upper(job: &Job) -> String {
        job.stdin.to_uppercase()
    }

    #[test]
    fn 矩形選択なら行ごとに番号を付けて動かす() {
        let text = "id: x\nid: y\n";
        let jobs = command_jobs(CommandInput::None, text, &[10..11, 4..5], 0..0);
        assert_eq!(
            jobs.iter()
                .map(|job| (job.range.clone(), job.stdin.as_str(), job.index))
                .collect::<Vec<_>>(),
            [(4..5, "", 1), (10..11, "", 2)]
        );
        let edit = run(
            Placement::Replace,
            CommandInput::None,
            text,
            &[10..11, 4..5],
            0..0,
            |job| format!("{}\n", job.index),
        );
        assert_eq!(
            edit.replacements,
            [replacement(4..5, "1"), replacement(10..11, "2")]
        );
        assert_eq!(edit.selection, SelectionAfter::Ranges(vec![4..5, 10..11]));
        assert_eq!(edit.apply(text), "id: 1\nid: 2\n");
    }

    #[test]
    fn 選択範囲を渡すコマンドは選択がなければファイル全体() {
        let edit = run(
            Placement::Replace,
            CommandInput::Selection,
            "abc\n",
            &[],
            2..2,
            upper,
        );
        assert_eq!(edit.replacements, [replacement(0..4, "ABC\n")]);
        assert_eq!(edit.selection, SelectionAfter::Cursor(0));
    }

    #[test]
    fn 何も渡さないコマンドはカーソルの位置に入れて後ろに置く() {
        let edit = run(
            Placement::Replace,
            CommandInput::None,
            "ts=",
            &[],
            3..3,
            |_| "1764720000\n".to_string(),
        );
        assert_eq!(
            edit,
            Edit {
                replacements: vec![replacement(3..3, "1764720000")],
                selection: SelectionAfter::Cursor(13),
            }
        );
    }

    #[test]
    fn 後ろに入れるときは選択範囲を残す() {
        let edit = run(
            Placement::Insert,
            CommandInput::Selection,
            "abc def",
            &[],
            0..3,
            |job| format!(" = {}\n", job.stdin.len()),
        );
        assert_eq!(edit.apply("abc def"), "abc = 3 def");
        assert_eq!(edit.selection, SelectionAfter::Cursor(7));
    }

    #[test]
    fn 行ごとの選択なら結果も改行で終える() {
        let edit = run(
            Placement::Replace,
            CommandInput::Selection,
            "b\na\nz",
            &[],
            0..4,
            |_| "a\nb".to_string(),
        );
        assert_eq!(edit.apply("b\na\nz"), "a\nb\nz");
    }

    #[test]
    fn 範囲はバイトオフセットで数える() {
        // 「あ」は 3 バイト、「😀」は 4 バイト
        let text = "あ,😀";
        let edit = run(
            Placement::Replace,
            CommandInput::Selection,
            text,
            &[4..8, 0..3],
            0..0,
            |job| format!("<{}>", job.stdin),
        );
        assert_eq!(
            edit.replacements,
            [replacement(0..3, "<あ>"), replacement(4..8, "<😀>")]
        );
        // 1 つ目で 2 バイト増えるので、2 つ目は 2 バイト後ろへずれる
        assert_eq!(edit.selection, SelectionAfter::Ranges(vec![0..5, 6..12]));
        assert_eq!(edit.apply(text), "<あ>,<😀>");
    }

    #[test]
    fn 選択がなければ今の選択を使う_範囲は文字の境目にそろえる() {
        // 「あ」の途中からテキストの外まで
        let jobs = command_jobs(CommandInput::Selection, "xあy", &[], 2..100);
        assert_eq!(jobs[0].range, 1..5);
        assert_eq!(jobs[0].stdin, "あy");
    }

    #[test]
    fn 動かしている間にテキストが変わったら当てない() {
        let jobs = command_jobs(CommandInput::Selection, "hello", &[], 0..5);
        let changed = command_edit(
            Placement::Replace,
            CommandInput::Selection,
            "HELLO",
            &jobs,
            vec!["x".to_string()],
        );
        assert_eq!(changed, Err(TextChanged));
    }

    #[test]
    fn テキストを変えない使い道() {
        assert_eq!(Placement::of(CommandOutput::Clipboard), None);
        assert_eq!(Placement::of(CommandOutput::Show), None);
        assert_eq!(
            Placement::of(CommandOutput::Insert),
            Some(Placement::Insert)
        );
    }

    #[test]
    fn aiの結果を適用する() {
        assert_eq!(
            ai_result_edit("hello world", 6..11, "world", "zz".to_string()),
            Ok(Edit {
                replacements: vec![replacement(6..11, "zz")],
                selection: SelectionAfter::Cursor(6),
            })
        );
        let changed = ai_result_edit("hello world", 6..11, "WORLD", "x".to_string());
        assert_eq!(changed, Err(TextChanged));
        assert_eq!(
            TextChanged.to_string(),
            "テキストが変わったため適用できませんでした"
        );
        assert_eq!(
            ai_result_edit("hello", 3..9, "lo", "x".to_string()),
            Err(TextChanged),
            "テキストの外"
        );
    }

    /// 重ならない範囲にする
    fn disjoint(raw: &[(usize, usize)]) -> Vec<Range<usize>> {
        let mut bounds: Vec<usize> = raw.iter().flat_map(|&(a, b)| [a, b]).collect();
        bounds.sort_unstable();
        bounds.chunks(2).map(|pair| pair[0]..pair[1]).collect()
    }

    proptest! {
        /// 置き換えた後の選択は、置き換えた後のテキストで、入れた文字列そのものを指す
        #[test]
        fn 置き換え後の選択は入れた文字列を指す(
            text in "[a-zあ😀,]{0,30}",
            raw in prop::collection::vec((0usize..130, 0usize..130), 2..5),
        ) {
            let edit = run(Placement::Replace, CommandInput::Selection, &text, &disjoint(&raw), 0..0, upper);
            let result = edit.apply(&text);
            let ranges = match &edit.selection {
                SelectionAfter::Ranges(ranges) => ranges.clone(),
                // どれも空だったのでファイル全体を 1 つとして渡した
                SelectionAfter::Cursor(_) => vec![0..result.len()],
            };
            for (range, replacement) in ranges.iter().zip(&edit.replacements) {
                prop_assert_eq!(&result[range.clone()], replacement.text.as_str());
            }
        }

        /// まとめた置き換えを当てても、1 つずつ当てたのと同じ結果になる
        #[test]
        fn まとめた置き換えは同じ結果になる(
            text in "[a-zあ😀,]{0,30}",
            raw in prop::collection::vec((0usize..130, 0usize..130), 2..5),
        ) {
            let edit = run(Placement::Replace, CommandInput::Selection, &text, &disjoint(&raw), 0..0, upper);
            let merged = edit.merged(&text).unwrap();
            let single = Edit {
                replacements: vec![merged],
                selection: SelectionAfter::Cursor(0),
            };
            prop_assert_eq!(single.apply(&text), edit.apply(&text));
        }
    }

    #[test]
    fn 置き換えがなければまとめない() {
        let edit = Edit {
            replacements: Vec::new(),
            selection: SelectionAfter::Cursor(0),
        };
        assert_eq!(edit.merged("abc"), None);
    }
}
