//! 改行コードの混在の扱い（読み込んだときの判定と、保存するときの改行コード）。
//!
//! メモリ上のテキストは LF だけ。読み込んだときに、新しく増えた改行の既定（[`DefaultLineEndings`]）を決め、
//! 既定だけでは元どおりに書けない混在したファイルは、改行ごとの記録（[`OriginalLineEndings`]）を持つ。
//! 保存するときは、読み込んだときの行と比べて、変わっていない行の改行コードを引き継ぎ、増えた行は既定で書く。
//! CSV / TSV では、クォートしたセルの中の改行と行の区切りを分ける（`line_breaks`）。
//! 行の比べ方は時計で打ち切らないので、結果は入力だけで決まる。先頭と末尾の同じ行を先に対にして、
//! 残った所が `MIDDLE_LIMIT` 行を超えるときだけ、位置ごとの引き継ぎで済ませる。
//!
//! 改行の種類を見分けるのに表の読み方を使うので、型（`encoding`）ではなく表（`sheet`）の側に置く。

use similar::{Algorithm, DiffOp, capture_diff_slices};

/// 先頭と末尾の同じ行を取り除いたあと、Myers に渡す行の数（両側の合計）の上限。
/// 超えたら、残った所は位置ごとに引き継ぐ。Myers の手間は要素数の 2 乗まで増えるので、
/// 画面のスレッドで走る保存を待たせないために量で切る（`transform::line_diff` の区切りと同じ考え方）
const MIDDLE_LIMIT: usize = 20_000;

use super::{Delimiter, line_breaks};
use crate::encoding::line_ending::line_hashes;
use crate::encoding::{
    BreakKind, DefaultLineEndings, DetectedLineEndings, LineEnding, OriginalLineEndings,
    SaveLineEndings,
};

/// 読み込んだときの判定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    /// 新しく増えた改行の既定
    pub defaults: DefaultLineEndings,
    /// 既定だけでは元どおりに書けないときの、改行ごとの記録
    pub original: Option<OriginalLineEndings>,
}

/// 読み込んだテキスト（LF にそろえたもの）と、そこにあった改行コードから、既定と記録を決める。
/// `delimiter` は CSV / TSV の区切り文字（ほかの言語は `None`。すべての改行を行の区切りとして数える）
#[must_use]
pub fn judge(text: &str, detected: &DetectedLineEndings, delimiter: Option<Delimiter>) -> Judged {
    let uniform = |ending| Judged {
        defaults: DefaultLineEndings::uniform(ending),
        original: None,
    };
    match detected {
        DetectedLineEndings::None => uniform(LineEnding::Lf),
        DetectedLineEndings::Uniform(ending) => {
            // CSV / TSV で行が CRLF、セルの中の改行がない: あとで足すセルの中の改行は、Excel や
            // スプレッドシートの書き出しと同じ LF にする
            let excel = delimiter.is_some()
                && *ending == LineEnding::Crlf
                && !line_breaks(text, delimiter).contains(&BreakKind::InCell);
            if excel {
                Judged {
                    defaults: DefaultLineEndings {
                        line: LineEnding::Crlf,
                        in_cell: LineEnding::Lf,
                    },
                    original: None,
                }
            } else {
                uniform(*ending)
            }
        }
        DetectedLineEndings::Mixed(all) => {
            let kinds = line_breaks(text, delimiter);
            // LF にそろえたテキストの改行と 1 対 1 なので数は合う。合わなければ記録を持たない
            if kinds.len() != all.len() {
                return uniform(all.first().copied().unwrap_or(LineEnding::Lf));
            }
            let of = |wanted: BreakKind| {
                all.iter()
                    .zip(&kinds)
                    .filter(move |(_, kind)| **kind == wanted)
                    .map(|(ending, _)| *ending)
            };
            let defaults = match (
                majority(of(BreakKind::Line)),
                majority(of(BreakKind::InCell)),
            ) {
                (Some(line), Some(in_cell)) => DefaultLineEndings { line, in_cell },
                // セルの中に改行がない
                (Some(line), None) => DefaultLineEndings {
                    line,
                    in_cell: if delimiter.is_some() && line == LineEnding::Crlf {
                        LineEnding::Lf
                    } else {
                        line
                    },
                },
                // 行の区切りがない（ファイル全体が 1 つの複数行のセルなど）
                (None, Some(in_cell)) => DefaultLineEndings::uniform(in_cell),
                (None, None) => DefaultLineEndings::uniform(LineEnding::Lf),
            };
            let reproduced = all
                .iter()
                .zip(&kinds)
                .all(|(ending, kind)| *ending == defaults.of(*kind));
            let original = if reproduced {
                None
            } else {
                OriginalLineEndings::new(text, all.iter().copied().zip(kinds).collect())
            };
            Judged { defaults, original }
        }
    }
}

/// いちばん多い改行コード。同数なら先に出てきたほう
fn majority(endings: impl Iterator<Item = LineEnding>) -> Option<LineEnding> {
    // 出てきた順に数える
    let mut counts: Vec<(LineEnding, usize)> = Vec::new();
    for ending in endings {
        match counts.iter_mut().find(|(seen, _)| *seen == ending) {
            Some((_, count)) => *count += 1,
            None => counts.push((ending, 1)),
        }
    }
    counts
        .into_iter()
        .fold(
            None,
            |best: Option<(LineEnding, usize)>, (ending, count)| match best {
                Some((_, most)) if most >= count => best,
                _ => Some((ending, count)),
            },
        )
        .map(|(ending, _)| ending)
}

/// 保存するときの改行コード。`text` は今のテキスト（LF）。読み込んだときの行とは最後まで比べる
#[must_use]
pub(crate) fn for_save(
    text: &str,
    delimiter: Option<Delimiter>,
    defaults: DefaultLineEndings,
    original: Option<&OriginalLineEndings>,
) -> SaveLineEndings {
    if original.is_none() && (delimiter.is_none() || defaults.is_uniform()) {
        return SaveLineEndings::Uniform(defaults.line);
    }
    let kinds = line_breaks(text, delimiter);
    let mut endings: Vec<LineEnding> = kinds.iter().map(|kind| defaults.of(*kind)).collect();
    if let Some(original) = original {
        inherit(text, &kinds, original, &mut endings);
    }
    collapse(endings, defaults.line)
}

/// 読み込んだときの行と比べて、変わっていない行（中身だけ変えた行も）の改行コードを引き継ぐ。
/// 改行の種類（行の区切り / セルの中）が変わった所と、増えた行は既定のまま
fn inherit(
    text: &str,
    kinds: &[BreakKind],
    original: &OriginalLineEndings,
    endings: &mut [LineEnding],
) {
    let mut keep = |old: usize, new: usize| {
        if let (Some(&(ending, kind)), Some(&now)) = (original.endings().get(old), kinds.get(new))
            && kind == now
        {
            endings[new] = ending;
        }
    };
    let lines = line_hashes(text);
    let old = original.lines();
    if lines == old {
        for index in 0..kinds.len() {
            keep(index, index);
        }
        return;
    }
    // 先頭と末尾の同じ行は、どう並べても対になるので Myers に渡さない
    // （大きなファイルを少し変えただけなら、これでほとんどの行が片付く）
    let mut head = 0;
    while head < old.len() && head < lines.len() && old[head] == lines[head] {
        keep(head, head);
        head += 1;
    }
    let mut tail = 0;
    while old.len() - tail > head
        && lines.len() - tail > head
        && old[old.len() - 1 - tail] == lines[lines.len() - 1 - tail]
    {
        keep(old.len() - 1 - tail, lines.len() - 1 - tail);
        tail += 1;
    }
    let (old_middle, new_middle) = (
        &old[head..old.len() - tail],
        &lines[head..lines.len() - tail],
    );
    // 残った所が大きすぎるなら、位置ごとに引き継ぐ（Myers の手間は要素数の 2 乗まで増えるので、量で切る。
    // 保存は画面のスレッドで走るため、ここは待たせられない）
    if old_middle.len() + new_middle.len() > MIDDLE_LIMIT {
        for offset in 0..old_middle.len().min(new_middle.len()) {
            keep(head + offset, head + offset);
        }
        return;
    }
    for op in capture_diff_slices(Algorithm::Myers, old_middle, new_middle) {
        let (old_index, new_index, len) = match op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => (old_index, new_index, len),
            // 行の数が同じ置き換え: 行の中を編集した
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } if old_len == new_len => (old_index, new_index, old_len),
            _ => continue,
        };
        for offset in 0..len {
            keep(head + old_index + offset, head + new_index + offset);
        }
    }
}

/// すべて同じなら 1 つに
fn collapse(endings: Vec<LineEnding>, fallback: LineEnding) -> SaveLineEndings {
    match endings.first() {
        None => SaveLineEndings::Uniform(fallback),
        Some(first) if endings.iter().all(|ending| ending == first) => {
            SaveLineEndings::Uniform(*first)
        }
        Some(_) => SaveLineEndings::PerLine(endings),
    }
}

/// 保存したあとの記録（保存した内容が次の「元」になる）。既定だけで同じに書けるなら `None`
#[must_use]
pub(crate) fn after_save(
    text: &str,
    delimiter: Option<Delimiter>,
    defaults: DefaultLineEndings,
    saved: &SaveLineEndings,
) -> Option<OriginalLineEndings> {
    if *saved == SaveLineEndings::Uniform(defaults.line)
        && (delimiter.is_none() || defaults.is_uniform())
    {
        return None;
    }
    let kinds = line_breaks(text, delimiter);
    let endings = match saved {
        SaveLineEndings::Uniform(ending) => vec![*ending; kinds.len()],
        SaveLineEndings::PerLine(endings) => endings.clone(),
    };
    let reproduced = endings
        .iter()
        .zip(&kinds)
        .all(|(ending, kind)| *ending == defaults.of(*kind));
    if reproduced && endings.len() == kinds.len() {
        return None;
    }
    OriginalLineEndings::new(text, endings.into_iter().zip(kinds).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::{TextEncoding, decode, encode};
    use LineEnding::{Cr, Crlf, Lf};
    use proptest::prelude::*;

    const CSV: Option<Delimiter> = Some(Delimiter::Comma);

    /// 読み込む（バイト列から判定まで）
    fn read(raw: &str, delimiter: Option<Delimiter>) -> (String, Judged) {
        let decoded = decode(raw.as_bytes()).unwrap();
        let judged = judge(&decoded.text, &decoded.line_endings, delimiter);
        (decoded.text.into_inner(), judged)
    }

    /// 編集したテキストを保存したときのバイト列
    fn write(text: &str, delimiter: Option<Delimiter>, judged: &Judged) -> String {
        let save = for_save(text, delimiter, judged.defaults, judged.original.as_ref());
        String::from_utf8(
            encode(text, TextEncoding::Utf8, &save)
                .unwrap()
                .into_owned(),
        )
        .unwrap()
    }

    fn split(line: LineEnding, in_cell: LineEnding) -> DefaultLineEndings {
        DefaultLineEndings { line, in_cell }
    }

    #[test]
    fn judges_each_kind_of_file() {
        // 改行なし
        assert_eq!(read("a,b", CSV).1.defaults, DefaultLineEndings::uniform(Lf));
        // 1 種類
        assert_eq!(
            read("a\r\nb\r\n", None).1.defaults,
            DefaultLineEndings::uniform(Crlf)
        );
        assert_eq!(
            read("a\rb", None).1.defaults,
            DefaultLineEndings::uniform(Cr)
        );
        // CSV で行が CRLF、セルの中の改行がない: セルの中は LF（Excel / スプレッドシート）
        let (_, judged) = read("a,b\r\nc,d\r\n", CSV);
        assert_eq!(judged.defaults, split(Crlf, Lf));
        assert_eq!(judged.original, None);
        // 同じ CRLF でも、CSV でなければそろえる
        assert_eq!(
            read("a,b\r\nc,d\r\n", None).1.defaults,
            DefaultLineEndings::uniform(Crlf)
        );
        // セルの中にも CRLF がある CSV は、すべて CRLF
        let (_, judged) = read("a,\"x\r\ny\"\r\nc,d\r\n", CSV);
        assert_eq!(judged.defaults, DefaultLineEndings::uniform(Crlf));
        assert_eq!(judged.original, None);
        // Excel 型（行は CRLF、セルの中は LF）: 既定だけで書けるので記録は持たない
        let (_, judged) = read("a,\"x\ny\"\r\nc,d\r\n", CSV);
        assert_eq!(judged.defaults, split(Crlf, Lf));
        assert_eq!(judged.original, None);
    }

    #[test]
    fn mixed_files_keep_a_record_and_take_the_majority() {
        let (_, judged) = read("a\r\nb\nc\r\nd", None);
        assert_eq!(judged.defaults, DefaultLineEndings::uniform(Crlf));
        let original = judged.original.unwrap();
        assert_eq!(
            original.endings(),
            [
                (Crlf, BreakKind::Line),
                (Lf, BreakKind::Line),
                (Crlf, BreakKind::Line)
            ]
        );
        // 末尾に改行がなければ、行が改行より 1 つ多い
        assert_eq!(original.lines().len(), 4);
        // 同数なら先に出てきたほう
        assert_eq!(
            read("a\nb\r\n", None).1.defaults,
            DefaultLineEndings::uniform(Lf)
        );
        assert_eq!(
            read("a\r\nb\n", None).1.defaults,
            DefaultLineEndings::uniform(Crlf)
        );
        // CSV で行の区切りが混在し、セルの中の改行がない: 行の多数派が CRLF ならセルの中は LF
        let (_, judged) = read("a\r\nb\r\nc\n", CSV);
        assert_eq!(judged.defaults, split(Crlf, Lf));
        assert!(judged.original.is_some());
        // 行の区切りがない（全体が 1 つの複数行のセル）: 行の区切りもセルの中の多数派
        let (_, judged) = read("\"a\nb\r\nc\nd\"", CSV);
        assert_eq!(judged.defaults, DefaultLineEndings::uniform(Lf));
        assert!(judged.original.is_some());
        // セルの中が混在、行は CRLF だけ
        let (_, judged) = read("\"a\nb\r\nc\n\"\r\nx\r\n", CSV);
        assert_eq!(judged.defaults, split(Crlf, Lf));
        assert!(judged.original.is_some());
    }

    /// 多いほうは、あとから出てきても多いほう（先に出てきたほうを選ぶのは同数のときだけ）
    #[test]
    fn the_majority_wins_even_when_it_comes_later() {
        assert_eq!(
            read("a\nb\r\nc\r\n", None).1.defaults,
            DefaultLineEndings::uniform(Crlf)
        );
        assert_eq!(
            read("a\rb\nc\rd\ne\n", None).1.defaults,
            DefaultLineEndings::uniform(Lf)
        );
    }

    /// 行の数が変わる置き換え（1 行を 2 行に・2 行を 1 行に）では、置き換えた行は既定で書く。
    /// 置き換えの外の行は、それぞれの改行コードのまま
    #[test]
    fn lines_replaced_by_a_different_number_of_lines_use_the_default() {
        let raw = "a\r\nb\nc\r\nd\n";
        let (_, judged) = read(raw, None);
        assert_eq!(judged.defaults, DefaultLineEndings::uniform(Crlf));
        assert_eq!(
            write("a\nX\nY\nc\nd\n", None, &judged),
            "a\r\nX\r\nY\r\nc\r\nd\n"
        );
        assert_eq!(write("a\nX\nd\n", None, &judged), "a\r\nX\r\nd\n");
    }

    /// CSV で行の区切りとセルの中の既定が違っても、テキストにある改行が 1 種類で書けるなら 1 つにまとめる
    #[test]
    fn saving_collapses_to_one_ending_when_every_break_uses_it() {
        let excel = split(Crlf, Lf);
        assert_eq!(
            for_save("a,b\nc,d\n", CSV, excel, None),
            SaveLineEndings::Uniform(Crlf)
        );
        assert_eq!(
            for_save("\"a\nb\"\nc\n", CSV, excel, None),
            SaveLineEndings::PerLine(vec![Lf, Crlf, Crlf])
        );
        assert_eq!(
            for_save("a,b", CSV, excel, None),
            SaveLineEndings::Uniform(Crlf)
        );
    }

    #[test]
    fn adding_a_cell_break_to_an_excel_style_csv_uses_lf() {
        let (text, judged) = read("a,b\r\nc,d\r\n", CSV);
        assert_eq!(text, "a,b\nc,d\n");
        let edited = "a,\"b\nB\"\nc,d\ne,f\n";
        assert_eq!(write(edited, CSV, &judged), "a,\"b\nB\"\r\nc,d\r\ne,f\r\n");
    }

    #[test]
    fn an_added_line_uses_the_default_and_the_rest_keep_theirs() {
        let raw = "a\r\nb\nc\r\nd\n";
        let (text, judged) = read(raw, None);
        assert_eq!(write(&text, None, &judged), raw);
        assert_eq!(
            write("a\nb\nX\nc\nd\n", None, &judged),
            "a\r\nb\nX\r\nc\r\nd\n"
        );
        assert_eq!(write("a\nc\nd\n", None, &judged), "a\r\nc\r\nd\n");
        assert_eq!(write("a\nB\nc\nd\n", None, &judged), "a\r\nB\nc\r\nd\n");
    }

    /// 変わった所が大きすぎるときは、位置ごとに引き継ぐ（Myers に渡さない）。
    /// 先頭と末尾の同じ行は、大きさに関わらず引き継ぐ
    #[test]
    fn a_huge_change_keeps_the_endings_by_position() {
        // CRLF と LF が交互の 2 万行（記録を持つ）
        let raw: String = (0..20_000)
            .map(|n| if n % 2 == 0 { "a\r\n" } else { "b\n" })
            .collect();
        let (text, judged) = read(&raw, None);
        assert!(judged.original.is_some());
        assert_eq!(write(&text, None, &judged), raw);
        // 真ん中の 1 行だけ変える: 先頭と末尾の対で片付くので、ほかの行は元のまま
        let mut lines: Vec<&str> = text.split('\n').collect();
        lines[10_000] = "X";
        let edited = lines.join("\n");
        let written = write(&edited, None, &judged);
        assert_eq!(written.matches("\r\n").count(), 10_000);
        // 全部の行を変える: `MIDDLE_LIMIT` を超えるので位置ごと（行の数は変えないので、元の並びのまま）
        let all: String = (0..20_000)
            .map(|n| if n % 2 == 0 { "A\n" } else { "B\n" })
            .collect();
        let written = write(&all, None, &judged);
        assert_eq!(written.matches("\r\n").count(), 10_000);
        assert!(written.starts_with("A\r\nB\n"));
    }

    #[test]
    fn saving_updates_the_record() {
        let defaults = DefaultLineEndings::uniform(Crlf);
        assert_eq!(
            after_save("a\nb\n", None, defaults, &SaveLineEndings::Uniform(Crlf)),
            None
        );
        let mixed = SaveLineEndings::PerLine(vec![Crlf, Lf]);
        let record = after_save("a\nb\n", None, defaults, &mixed).unwrap();
        assert_eq!(
            record.endings(),
            [(Crlf, BreakKind::Line), (Lf, BreakKind::Line)]
        );
        // セルの中も行も既定どおりなら、記録はなくなる
        let excel = split(Crlf, Lf);
        let saved = SaveLineEndings::PerLine(vec![Lf, Crlf]);
        assert_eq!(after_save("\"a\nb\"\nc", CSV, excel, &saved), None);
        // すべて CRLF で書いたが、既定ではセルの中が LF: 記録が要る
        let saved = SaveLineEndings::Uniform(Crlf);
        assert!(after_save("\"a\nb\"\nc", CSV, excel, &saved).is_some());
    }

    /// 改行コードの 1 つ
    fn ending() -> impl Strategy<Value = LineEnding> {
        prop::sample::select(vec![Lf, Crlf, Cr])
    }

    /// 行を `endings` でつないだテキスト（最後に改行を付けるかも選ぶ）
    fn joined(lines: &[String], endings: &[LineEnding], trailing: bool) -> String {
        let mut raw = String::new();
        for (index, line) in lines.iter().enumerate() {
            raw.push_str(line);
            if index + 1 < lines.len() || trailing {
                raw.push_str(endings[index % endings.len()].as_str());
            }
        }
        raw
    }

    proptest! {
        /// どんな混在のバイト列でも、編集せずに読んで書くと元と同じ
        #[test]
        fn unedited_files_are_written_back_unchanged(
            raw in "[a,\"\r\n]{0,40}",
            csv: bool,
        ) {
            // CR の直後の LF は CRLF として読む。CR だけの改行が LF の前に来ると読み方が変わるので、
            // 元のバイト列も同じ読み方で作る
            let delimiter = csv.then_some(Delimiter::Comma);
            let (text, judged) = read(&raw, delimiter);
            prop_assert_eq!(write(&text, delimiter, &judged), raw);
        }

        /// 1 行だけ変えた・足した・消したとき、ほかの行の改行コードは変わらない
        #[test]
        fn editing_one_line_keeps_the_others(
            count in 2usize..12,
            endings in prop::collection::vec(ending(), 1..6),
            trailing: bool,
            at in any::<prop::sample::Index>(),
            edit in 0u8..3,
            csv: bool,
        ) {
            let delimiter = csv.then_some(Delimiter::Comma);
            // 行の中身はすべて違う（同じ行があると、差分がどちらに合わせるかが決まらない）
            let lines: Vec<String> = (0..count).map(|n| format!("l{n}")).collect();
            let raw = joined(&lines, &endings, trailing);
            let (text, judged) = read(&raw, delimiter);
            let at = at.index(count);
            let mut edited: Vec<String> = lines.clone();
            match edit {
                0 => edited[at] = "changed".to_string(),
                1 => edited.insert(at, "added".to_string()),
                _ => { edited.remove(at); }
            }
            let mut new_text = edited.join("\n");
            if trailing { new_text.push('\n'); }
            prop_assume!(new_text != text);
            let written = write(&new_text, delimiter, &judged);
            // 元の行ごとの改行（最後の行は、改行で終わるときだけ）
            let original_ending = |line: usize| {
                (line + 1 < count || trailing).then(|| endings[line % endings.len()])
            };
            // 書いたものを行に分け、残した行の後ろの改行を元と比べる
            let decoded = decode(written.as_bytes()).unwrap();
            let after: Vec<LineEnding> = match &decoded.line_endings {
                DetectedLineEndings::None => Vec::new(),
                DetectedLineEndings::Uniform(ending) => vec![*ending; decoded.text.matches('\n').count()],
                DetectedLineEndings::Mixed(all) => all.clone(),
            };
            for (new_index, line) in edited.iter().enumerate() {
                let Some(old_index) = lines.iter().position(|old| old == line) else { continue };
                // 最後の行は、後ろに続く行が変わると改行の有無が変わりうるので比べない
                if new_index + 1 == edited.len() || old_index + 1 == count { continue; }
                prop_assert_eq!(after.get(new_index).copied(), original_ending(old_index), "{:?} → {:?}", raw, written);
            }
        }

        /// 2 行を 1 つの複数行のセルにまとめると（行の数は同じでも改行の種類が変わる）、セルの中の改行は既定になる
        #[test]
        fn merging_lines_into_a_cell_uses_the_cell_default(
            endings in prop::collection::vec(ending(), 3..4),
        ) {
            let raw = format!("a{}b{}c{}", endings[0].as_str(), endings[1].as_str(), endings[2].as_str());
            let (_, judged) = read(&raw, CSV);
            let written = write("\"a\nb\"\nc\n", CSV, &judged);
            let expected = format!("\"a{}b\"{}c{}", judged.defaults.in_cell.as_str(), endings[1].as_str(), endings[2].as_str());
            prop_assert_eq!(written, expected);
        }

        /// 改行の走査は表の読み方と同じ: セルの中の改行は、どれかのセルの範囲の中にある。行の区切りはセルの外
        #[test]
        fn line_breaks_follow_the_sheet(text in "[a,\"\n]{0,40}") {
            let sheet = super::super::Sheet::parse(&text, Delimiter::Comma);
            let breaks: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
            let kinds = line_breaks(&text, CSV);
            prop_assert_eq!(kinds.len(), breaks.len());
            let inside = |at: usize| {
                (0..sheet.row_count()).any(|row| {
                    (0..sheet.column_count()).any(|column| {
                        sheet
                            .cell_range(super::super::CellPos::new(row, column))
                            .is_some_and(|range| range.start <= at && at < range.end)
                    })
                })
            };
            for (at, kind) in breaks.into_iter().zip(kinds) {
                prop_assert_eq!(inside(at), kind == BreakKind::InCell, "{:?} at {}", text, at);
            }
        }

        /// 1 種類で書くのは、LF をその改行コードに置き換えるのと同じ
        #[test]
        fn uniform_saving_is_the_same_as_applying(text in "[a\n]{0,20}", ending in ending()) {
            prop_assert_eq!(SaveLineEndings::Uniform(ending).apply(&text), ending.apply(&text));
            let per_line = SaveLineEndings::PerLine(vec![ending; text.matches('\n').count()]);
            prop_assert_eq!(per_line.apply(&text), ending.apply(&text));
        }
    }
}
