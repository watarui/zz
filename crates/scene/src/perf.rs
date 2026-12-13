//! 場面の再生が書く時間の表（出力のフォルダの `perf.tsv`）: 書く形（[`table`]）と読む形（[`parse`]）。
//!
//! 書くのは zz の場面の再生、読むのは `cargo xtask`。同じ所に置いて、形がずれないようにする。
//!
//! タブ区切りで、頭の行は列の名前。時間はマイクロ秒（下はタブを空白で書いたもの）:
//!
//! ```text
//! kind  name  count  total_us  max_us
//! open  -  1  412000  412000
//! step  01  1  1500  1500
//! span  vim.key  3  900  400
//! ```
//!
//! - `open`: 起動から最初の手順の前まで（開いたファイルを読み終えて中身を入れるまでを入れる。名前付きパイプは
//!   除く。ウインドウを作れなかった・読み終える前に止まったら行がない）
//! - `step`: 手順 1 つ（名前は `result.txt` と同じ番号。絵を撮る手順は、絵を撮って書く時間）。行った順に並ぶ
//! - `span`: 計装のスパンの集計（回数・合計・最大。名前の順）
//!
//! 入れるのは決まった語・番号・スパンの名前・数だけ（場面の説明・手順の中身・ファイルの名前は入れない）。

use std::fmt::Write as _;
use std::time::Duration;

/// 時間の表のファイルの名前（場面の出力のフォルダに書く）
pub const FILE: &str = "perf.tsv";

/// 列の名前の行
const COLUMNS: &str = "kind\tname\tcount\ttotal_us\tmax_us";

/// スパン 1 つの集計
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// 名前（`vim.key`）
    pub name: String,
    /// 回数
    pub count: u64,
    /// 合計（µs）
    pub total_us: u64,
    /// 最大（µs）
    pub max_us: u64,
}

/// 1 場面ぶんの時間（[`parse`] で読んだもの）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timing {
    /// 起動から最初の手順の前まで（µs。ウインドウを作れなかったら `None`）
    pub open_us: Option<u64>,
    /// 手順ごとの時間（µs。1 番目の手順から順に。途中で止まった場面は、止まった手順の前まで）
    pub steps_us: Vec<u64>,
    /// スパンの集計
    pub spans: Vec<Span>,
}

/// 時間の表の中身を作る。`opened` は起動から最初の手順の前まで、`steps` は手順ごとの時間（行った順）
#[must_use]
pub fn table(opened: Option<Duration>, steps: &[Duration], spans: &[Span]) -> String {
    let micros = |elapsed: &Duration| u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
    let mut table = format!("{COLUMNS}\n");
    if let Some(opened) = &opened {
        let micros = micros(opened);
        let _ = writeln!(table, "open\t-\t1\t{micros}\t{micros}");
    }
    for (index, elapsed) in steps.iter().enumerate() {
        let micros = micros(elapsed);
        let _ = writeln!(table, "step\t{:02}\t1\t{micros}\t{micros}", index + 1);
    }
    let mut spans: Vec<&Span> = spans.iter().collect();
    spans.sort_by(|a, b| a.name.cmp(&b.name));
    for span in spans {
        let _ = writeln!(
            table,
            "span\t{}\t{}\t{}\t{}",
            span.name, span.count, span.total_us, span.max_us
        );
    }
    table
}

/// 時間の表を読む。
///
/// # Errors
///
/// 頭の行が違う・列の数が違う・数でない・知らない種類・手順の番号が 1 から順でないときは、何行目かを添えた説明
pub fn parse(text: &str) -> Result<Timing, String> {
    let mut lines = text.lines();
    if lines.next() != Some(COLUMNS) {
        return Err(format!("line 1: expected the header {COLUMNS:?}"));
    }
    let mut timing = Timing::default();
    for (number, line) in (2..).zip(lines) {
        let failed = |what: &str| format!("line {number}: {what}: {line:?}");
        let columns: Vec<&str> = line.split('\t').collect();
        let &[kind, name, count, total, max] = columns.as_slice() else {
            return Err(failed("expected 5 columns"));
        };
        let value = |text: &str| text.parse::<u64>().map_err(|_| failed("not a number"));
        let (count, total_us, max_us) = (value(count)?, value(total)?, value(max)?);
        match kind {
            "open" if timing.open_us.is_none() => timing.open_us = Some(total_us),
            "step" => {
                let expected = timing.steps_us.len() + 1;
                if name.parse::<usize>().ok() != Some(expected) {
                    return Err(failed("steps must be numbered from 1 in order"));
                }
                timing.steps_us.push(total_us);
            }
            "span" => timing.spans.push(Span {
                name: name.to_string(),
                count,
                total_us,
                max_us,
            }),
            _ => return Err(failed("unknown or repeated kind")),
        }
    }
    Ok(timing)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn us(micros: u64) -> Duration {
        Duration::from_micros(micros)
    }

    fn span(name: &str, count: u64, total_us: u64, max_us: u64) -> Span {
        Span {
            name: name.to_string(),
            count,
            total_us,
            max_us,
        }
    }

    /// 起動・手順（番号は `result.txt` と同じ 2 桁）・スパン（名前の順）の行を、マイクロ秒で並べる
    #[test]
    fn the_table_lists_the_open_the_steps_and_the_spans_in_micros() {
        let spans = [
            span("vim.key", 3, 900, 400),
            span("editor.prepaint", 12, 60_000, 20_000),
        ];
        let table = table(
            Some(us(412_000)),
            &[us(1_500), us(0), us(2_000_000)],
            &spans,
        );
        assert_eq!(
            table,
            "kind\tname\tcount\ttotal_us\tmax_us\n\
             open\t-\t1\t412000\t412000\n\
             step\t01\t1\t1500\t1500\n\
             step\t02\t1\t0\t0\n\
             step\t03\t1\t2000000\t2000000\n\
             span\teditor.prepaint\t12\t60000\t20000\n\
             span\tvim.key\t3\t900\t400\n"
        );
    }

    /// ウインドウを作れなかった・手順を 1 つも行えなかった・スパンがないときは、頭の行だけ
    #[test]
    fn the_table_of_a_scene_that_did_not_start_is_only_the_header() {
        let text = table(None, &[], &[]);
        assert_eq!(text, "kind\tname\tcount\ttotal_us\tmax_us\n");
        assert_eq!(parse(&text), Ok(Timing::default()));
    }

    /// どの行も 5 列で、名前の列のほかは決まった語と数だけ（手順の中身やファイルの名前が入る列がない）
    #[test]
    fn every_row_is_a_kind_a_name_and_three_numbers() {
        let table = table(Some(us(5)), &[us(1); 120], &[span("file.load", 1, 7, 7)]);
        for row in table.lines().skip(1) {
            let columns: Vec<&str> = row.split('\t').collect();
            assert_eq!(columns.len(), 5, "{row}");
            assert!(["open", "step", "span"].contains(&columns[0]), "{row}");
            assert!(
                columns[2..].iter().all(|n| n.parse::<u64>().is_ok()),
                "{row}"
            );
        }
        // 100 本目からあとの手順も、番号がそのまま出る
        assert!(table.contains("step\t120\t1\t1\t1\n"));
    }

    /// 書いたものを読むと、同じ値に戻る（スパンは名前の順）
    #[test]
    fn a_written_table_reads_back() {
        let spans = [span("vim.key", 3, 900, 400), span("frame", 2, 50, 30)];
        let text = table(Some(us(7)), &[us(1); 101], &spans);
        assert_eq!(
            parse(&text),
            Ok(Timing {
                open_us: Some(7),
                steps_us: vec![1; 101],
                spans: vec![span("frame", 2, 50, 30), span("vim.key", 3, 900, 400)],
            })
        );
    }

    /// 壊れた表は、何行目かを言って読まない
    #[test]
    fn a_broken_table_is_not_read() {
        let header = "kind\tname\tcount\ttotal_us\tmax_us\n";
        let broken = |rows: &str| parse(&format!("{header}{rows}")).unwrap_err();
        assert!(parse("").unwrap_err().starts_with("line 1"));
        assert!(parse("kind\tname\n").unwrap_err().starts_with("line 1"));
        assert!(broken("step\t01\t1\t5\n").starts_with("line 2: expected 5 columns"));
        assert!(broken("step\t01\t1\tfast\t5\n").starts_with("line 2: not a number"));
        assert!(broken("mark\tx\t1\t5\t5\n").starts_with("line 2: unknown"));
        // 手順の番号が飛ぶ・起動の行が 2 つ
        assert!(broken("step\t01\t1\t5\t5\nstep\t03\t1\t5\t5\n").starts_with("line 3: steps"));
        assert!(broken("open\t-\t1\t5\t5\nopen\t-\t1\t5\t5\n").starts_with("line 3: unknown"));
    }
}
