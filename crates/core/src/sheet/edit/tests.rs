use super::super::Rect;
use super::super::tests::values as read;
use super::*;
use proptest::prelude::*;

const CSV: Delimiter = Delimiter::Comma;

// 続いた行・矩形で呼ぶための包み（ほとんどのテストは、行を飛ばさない）

fn span(rows: Range<usize>) -> Vec<usize> {
    rows.collect()
}

fn fill(sheet: &Sheet, text: &str, rect: Rect, value: &str) -> Option<TextEdit> {
    super::fill(sheet, text, &span(rect.rows()), &rect.columns(), value)
}

fn clear(sheet: &Sheet, text: &str, rect: Rect) -> Option<TextEdit> {
    super::clear(sheet, text, &span(rect.rows()), &rect.columns())
}

fn delete_rows(sheet: &Sheet, text: &str, rows: Range<usize>) -> Option<TextEdit> {
    super::delete_rows(sheet, text, &span(rows))
}

fn raw_rows(sheet: &Sheet, text: &str, rows: Range<usize>) -> Vec<String> {
    super::raw_rows(sheet, text, &span(rows))
}

fn values(sheet: &Sheet, text: &str, rect: Rect) -> Vec<Vec<String>> {
    super::values(sheet, text, &span(rect.rows()), &rect.columns())
}

fn apply(text: &str, replacement: Option<&TextEdit>) -> String {
    match replacement {
        Some(replacement) => format!(
            "{}{}{}",
            &text[..replacement.range.start],
            replacement.text,
            &text[replacement.range.end..]
        ),
        None => text.to_string(),
    }
}

fn set(text: &str, row: usize, column: usize, value: &str) -> String {
    let sheet = Sheet::parse(text, CSV);
    let replacement = set_cell(&sheet, text, CellPos::new(row, column), value);
    apply(text, replacement.as_ref())
}

fn rect(top: usize, left: usize, bottom: usize, right: usize) -> Rect {
    Rect::new(CellPos::new(top, left), CellPos::new(bottom, right))
}

fn block(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect()
}

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

#[test]
fn rewrites_only_scattered_rows() {
    let text = "a,1\nb,2\nc,3\nd,4\n";
    let sheet = Sheet::parse(text, CSV);
    let run = |replacement: Option<TextEdit>| apply(text, replacement.as_ref());
    // 間の行（1 行目）には触らない
    assert_eq!(
        run(super::clear(&sheet, text, &[0, 2], &(1..2))),
        "a,\nb,2\nc,\nd,4\n"
    );
    assert_eq!(
        run(super::fill(&sheet, text, &[1, 3], &(0..1), "x")),
        "a,1\nx,2\nc,3\nx,4\n"
    );
    assert_eq!(run(super::delete_rows(&sheet, text, &[0, 2, 3])), "b,2\n");
    assert_eq!(
        super::values(&sheet, text, &[1, 3, 9], &(0..2)),
        block(&[&["b", "2"], &["d", "4"]])
    );
    assert_eq!(super::raw_rows(&sheet, text, &[3, 0]), ["d,4", "a,1"]);
    // 書く行が足りなければ、残りは末尾に足す
    let pasted = block(&[&["p"], &["q"], &["r"]]);
    assert_eq!(
        run(super::write_rows(&sheet, text, &[1, 3], 0, &pasted)),
        "a,1\np,2\nc,3\nq,4\nr\n"
    );
    assert_eq!(super::clear(&sheet, text, &[], &(0..2)), None);
    assert_eq!(super::clear(&sheet, text, &[9], &(0..2)), None);
}

/// 空の 1 セルだけをコピーすると空の文字列（改行で閉じるのは、2 行以上で最後の行が空のときだけ）
#[test]
fn single_empty_cell_copies_as_empty_text() {
    assert_eq!(to_clipboard(&block(&[&[""]])), "");
    assert_eq!(to_clipboard(&block(&[&["a"], &[""]])), "a\n\n");
}

/// 前後の同じ部分を削るとき、文字の途中では切らない（先頭のバイトだけ違う文字: é と ũ）
#[test]
fn minimal_replacement_keeps_whole_characters() {
    let text = "xé";
    let replacement = minimal(text, 0..text.len(), "xũ").unwrap();
    assert_eq!(replacement.range, 1..text.len());
    assert_eq!(replacement.text, "ũ");
}

/// 前の [`minimal`]（前後を 1 バイトずつ比べ、後ろは前の同じ所と重ならない長さまで）を写したもの
fn minimal_byte_by_byte(text: &str, range: Range<usize>, replacement: &str) -> Option<TextEdit> {
    let old = text.get(range.clone())?;
    if old == replacement {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(replacement.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let limit = old.len().min(replacement.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(replacement.bytes().rev())
        .take(limit)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) {
        suffix -= 1;
    }
    Some(TextEdit {
        range: range.start + prefix..range.end - suffix,
        text: replacement
            .get(prefix..replacement.len() - suffix)?
            .to_string(),
    })
}

/// 同じ所が比べる塊（4 KiB）をまたぐ長さにもなる、短い字の並びの繰り返し（先頭のバイトだけ同じ字 `あ` `い` も入れる）
fn repeated() -> impl Strategy<Value = String> {
    ("[ab,\nあい😀]{0,6}", 0usize..1500).prop_map(|(unit, times)| unit.repeat(times))
}

proptest! {
    /// 前後の同じ所を塊ずつ比べても、1 バイトずつ比べたときと同じ置き換えになる
    #[test]
    fn minimal_is_the_same_as_comparing_byte_by_byte(
        head in repeated(),
        old_middle in "[ab,\nあい😀]{0,4}",
        new_middle in "[ab,\nあい😀]{0,4}",
        tail in repeated(),
        before in "[ab\n]{0,3}",
        after in "[ab\n]{0,3}",
    ) {
        let old = format!("{head}{old_middle}{tail}");
        let text = format!("{before}{old}{after}");
        let range = before.len()..before.len() + old.len();
        // 前も後ろも同じ（前の同じ所と後ろの同じ所が重なりうる）
        let replacement = format!("{head}{new_middle}{tail}");
        prop_assert_eq!(
            minimal(&text, range.clone(), &replacement),
            minimal_byte_by_byte(&text, range.clone(), &replacement)
        );
        // 前だけ同じ・後ろだけ同じ
        for replacement in [format!("{head}{new_middle}"), format!("{new_middle}{tail}")] {
            prop_assert_eq!(
                minimal(&text, range.clone(), &replacement),
                minimal_byte_by_byte(&text, range.clone(), &replacement)
            );
        }
    }
}

/// 末尾の空のセルは、表にある行では書き足した分を落とすが、新しく足す行では貼った形のまま残す
#[test]
fn trailing_empty_cells_are_kept_only_on_added_rows() {
    let text = "a,1\n";
    let sheet = Sheet::parse(text, CSV);
    let pasted = block(&[&["p", "", ""], &["q", "", ""]]);
    assert_eq!(
        apply(
            text,
            super::write_rows(&sheet, text, &[0], 0, &pasted).as_ref()
        ),
        "p,\nq,,\n"
    );
}

#[test]
fn writes_value_to_cell() {
    let text = "a,b\nc,d";
    let sheet = Sheet::parse(text, CSV);
    assert_eq!(
        set_cell(&sheet, text, CellPos::new(1, 0), "x"),
        Some(TextEdit {
            range: 4..5,
            text: "x".to_string()
        }),
        "置き換えるのはそのセルだけ"
    );
    assert_eq!(set(text, 1, 0, "x"), "a,b\nx,d");
    assert_eq!(set(text, 0, 1, ""), "a,\nc,d");
    assert_eq!(set("", 0, 0, "x"), "x");
}

#[test]
fn quotes_values_containing_delimiters_or_newlines() {
    assert_eq!(set("a,b", 0, 1, "p,q"), "a,\"p,q\"");
    assert_eq!(set("a,b", 0, 0, "l1\nl2"), "\"l1\nl2\",b");
    assert_eq!(set("a,b", 0, 0, "say \"hi\""), "\"say \"\"hi\"\"\",b");
}

#[test]
fn same_value_makes_no_change() {
    let text = "\"abc\",b";
    let sheet = Sheet::parse(text, CSV);
    // いらないクォートが付いていても、値が同じならそのまま
    assert_eq!(set_cell(&sheet, text, CellPos::new(0, 0), "abc"), None);
    assert_eq!(set_cell(&sheet, text, CellPos::new(0, 1), "b"), None);
}

#[test]
fn replaces_only_changed_part() {
    let text = "a,hello,c";
    let sheet = Sheet::parse(text, CSV);
    assert_eq!(
        set_cell(&sheet, text, CellPos::new(0, 1), "help"),
        Some(TextEdit {
            range: 5..7,
            text: "p".to_string()
        })
    );
    // 文字の途中では切らない（「あ」と「い」は先頭の 2 バイトが同じ）
    let text = "あ";
    let sheet = Sheet::parse(text, CSV);
    assert_eq!(
        set_cell(&sheet, text, CellPos::new(0, 0), "い"),
        Some(TextEdit {
            range: 0..3,
            text: "い".to_string()
        })
    );
}

#[test]
fn writing_past_row_end_pads_with_empty_cells() {
    assert_eq!(set("a\nb,c,d", 0, 2, "x"), "a,,x\nb,c,d");
    assert_eq!(set("a\nb,c,d", 0, 1, "x"), "a,x\nb,c,d");
    // 空を書いても行は伸びない
    assert_eq!(set("a\nb,c,d", 0, 2, ""), "a\nb,c,d");
}

#[test]
fn writes_value_block() {
    let text = "a,b\nc,d";
    let sheet = Sheet::parse(text, CSV);
    let pasted = write(
        &sheet,
        text,
        CellPos::new(0, 1),
        &block(&[&["1", "2"], &["3", "4"]]),
    );
    assert_eq!(apply(text, pasted.as_ref()), "a,1,2\nc,3,4");
}

#[test]
fn adds_rows_for_overflow() {
    let paste = |text: &str, at: CellPos, values: &[&[&str]]| {
        let sheet = Sheet::parse(text, CSV);
        apply(text, write(&sheet, text, at, &block(values)).as_ref())
    };
    let below = CellPos::new(1, 0);
    assert_eq!(
        paste("a\nb\n", below, &[&["x"], &["y"], &["z"]]),
        "a\nx\ny\nz\n"
    );
    assert_eq!(paste("a\nb", below, &[&["x"], &["y"]]), "a\nx\ny");
    // 新しい行は、左を空のセルで埋める
    assert_eq!(
        paste("a,b", CellPos::new(0, 1), &[&["1"], &["2"]]),
        "a,1\n,2"
    );
}

#[test]
fn untouched_cells_keep_their_quoting() {
    assert_eq!(set("\"x\",y,\"p,q\"", 0, 1, "z"), "\"x\",z,\"p,q\"");
}

#[test]
fn fills_with_same_value() {
    let text = "a,b,c\nd,e,f\n";
    let sheet = Sheet::parse(text, CSV);
    let filled = fill(&sheet, text, rect(0, 1, 1, 2), "x");
    assert_eq!(apply(text, filled.as_ref()), "a,x,x\nd,x,x\n");
}

#[test]
fn clears_rectangle() {
    let text = "a,b,c\nd,e,f\ng,h,i\n";
    let sheet = Sheet::parse(text, CSV);
    let cleared = clear(&sheet, text, rect(0, 1, 1, 2));
    assert_eq!(apply(text, cleared.as_ref()), "a,,\nd,,\ng,h,i\n");
    // 表の外にはみ出していてもよい。もう空なら何もしない
    let text = "a,\nb";
    let sheet = Sheet::parse(text, CSV);
    assert_eq!(clear(&sheet, text, rect(0, 1, 9, 9)), None);
}

#[test]
fn clearing_last_row_keeps_row() {
    // 改行で終わらないテキストでは、空の行を改行で閉じる
    assert_eq!(set("a\nb", 1, 0, ""), "a\n\n");
    assert_eq!(read("a\n\n", CSV), [vec!["a"], vec![""]]);
    assert_eq!(set("a\nb\n", 1, 0, ""), "a\n\n");
    assert_eq!(set("a", 0, 0, ""), "", "1 行だけなら空のテキスト");
    assert_eq!(set("a\n", 0, 0, ""), "\n");
}

#[test]
fn deletes_rows() {
    let delete = |text: &str, rows: Range<usize>| {
        let sheet = Sheet::parse(text, CSV);
        apply(text, delete_rows(&sheet, text, rows).as_ref())
    };
    assert_eq!(delete("a\nb\nc\n", 1..2), "a\nc\n");
    assert_eq!(delete("a\nb\nc\n", 0..1), "b\nc\n");
    assert_eq!(delete("a\nb\nc\n", 1..3), "a\n");
    assert_eq!(delete("a\nb\nc", 2..3), "a\nb");
    assert_eq!(delete("a\nb\nc", 0..3), "");
    assert_eq!(delete("a\nb\nc\n", 0..9), "");
    assert_eq!(delete("a\nb", 5..9), "a\nb", "表の外");
    // 空の行が最後に残るなら、改行で閉じたままにする
    assert_eq!(delete("a\n\nb", 2..3), "a\n\n");
    assert_eq!(delete("a\n\nb\n", 2..3), "a\n\n");
}

#[test]
fn inserts_rows() {
    let insert = |text: &str, at: usize, new: &[&str]| {
        let sheet = Sheet::parse(text, CSV);
        apply(text, insert_rows(&sheet, text, at, &lines(new)).as_ref())
    };
    assert_eq!(insert("a\nb\n", 0, &["x"]), "x\na\nb\n");
    assert_eq!(insert("a\nb\n", 1, &["x", "y"]), "a\nx\ny\nb\n");
    assert_eq!(insert("a\nb\n", 2, &["x"]), "a\nb\nx\n");
    assert_eq!(insert("a\nb", 2, &["x"]), "a\nb\nx");
    assert_eq!(insert("a\nb", 9, &["x"]), "a\nb\nx", "行の数以上なら末尾");
    // 空の行を末尾に足すときは、改行で閉じる
    assert_eq!(insert("a", 1, &[""]), "a\n\n");
    assert_eq!(insert("a\n", 1, &[""]), "a\n\n");
    // 空のテキストは空の行 1 つ。その前後に入れても、その行は残る
    assert_eq!(insert("", 0, &["x"]), "x\n\n");
    assert_eq!(insert("", 1, &["x"]), "\nx");
    assert_eq!(insert("a", 1, &[]), "a");
}

#[test]
fn blank_row_and_raw_rows() {
    let text = "\"a,1\",b,c\nd";
    let sheet = Sheet::parse(text, CSV);
    assert_eq!(blank_row(&sheet), ",,");
    assert_eq!(raw_rows(&sheet, text, 0..9), ["\"a,1\",b,c", "d"]);
    assert_eq!(blank_row(&Sheet::parse("a\tb", Delimiter::Tab)), "\t");
    assert_eq!(blank_row(&Sheet::parse("", CSV)), "");
    assert_eq!(
        row_values(&raw_rows(&sheet, text, 0..9), CSV),
        block(&[&["a,1", "b", "c"], &["d"]])
    );
}

#[test]
fn inserts_column() {
    let insert = |text: &str, at: usize| {
        let sheet = Sheet::parse(text, CSV);
        apply(text, insert_column(&sheet, text, at).as_ref())
    };
    assert_eq!(insert("a,b\nc,d\n", 0), ",a,b\n,c,d\n");
    assert_eq!(insert("a,b\nc,d\n", 1), "a,,b\nc,,d\n");
    assert_eq!(insert("a,b\nc,d\n", 2), "a,b,\nc,d,\n");
    // その列に届かない短い行はそのまま
    assert_eq!(insert("a\nb,c,d", 2), "a\nb,c,,d");
}

#[test]
fn deletes_columns() {
    let delete = |text: &str, columns: Range<usize>| {
        let sheet = Sheet::parse(text, CSV);
        apply(text, delete_columns(&sheet, text, &columns).as_ref())
    };
    assert_eq!(delete("a,b,c\nd,e,f\n", 1..2), "a,c\nd,f\n");
    assert_eq!(delete("a,b,c\nd,e,f\n", 0..2), "c\nf\n");
    assert_eq!(delete("a,b,c\nd,e,f", 2..3), "a,b\nd,e");
    assert_eq!(delete("a\nb,c", 1..2), "a\nb");
    // すべての列を消すと、空の行だけが残る
    assert_eq!(delete("a,b\nc,d", 0..2), "\n\n");
}

#[test]
fn sorts_rows() {
    let sort = |text: &str, rows: Range<usize>, column: usize, order: Order| {
        let sheet = Sheet::parse(text, CSV);
        apply(
            text,
            sort_rows(&sheet, text, rows, &SortKeys::one(column, order.into())).as_ref(),
        )
    };
    let text = "name,n\nb,10\na,9\nc,100\n";
    // 数は数の大小で（文字列としてなら 10 < 100 < 9）
    assert_eq!(
        sort(text, 1..4, 1, Order::Ascending),
        "name,n\na,9\nb,10\nc,100\n"
    );
    assert_eq!(
        sort(text, 1..4, 1, Order::Descending),
        "name,n\nc,100\nb,10\na,9\n"
    );
    assert_eq!(
        sort(text, 1..4, 0, Order::Ascending),
        "name,n\na,9\nb,10\nc,100\n"
    );
    assert_eq!(
        sort(text, 1..4, 0, Order::Descending),
        text.replace("b,10\na,9\nc,100", "c,100\nb,10\na,9")
    );
    // 見出しも含めると、文字列は数の後ろ
    assert_eq!(
        sort(text, 0..4, 1, Order::Ascending),
        "a,9\nb,10\nc,100\nname,n\n"
    );
}

#[test]
fn sorts_with_chosen_comparison() {
    let sort = |text: &str, by: SortBy, order: Order| {
        let sheet = Sheet::parse(text, CSV);
        let rows = 0..sheet.row_count();
        let sorted = apply(
            text,
            sort_rows(&sheet, text, rows, &SortKeys::one(0, Sort::new(by, order))).as_ref(),
        );
        sorted
            .lines()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let text = "b\nB\n10\na\n\n9\nCc";
    assert_eq!(sort(text, SortBy::Auto, Order::Ascending), "9 10 B Cc a b ");
    assert_eq!(sort(text, SortBy::Text, Order::Ascending), "10 9 a B b Cc ");
    assert_eq!(
        sort(text, SortBy::Text, Order::Descending),
        "Cc b B a 9 10 "
    );
    // 数として読めない値は、空の値の前（元の順のまま）
    assert_eq!(
        sort(text, SortBy::Number, Order::Descending),
        "10 9 b B a Cc "
    );
    assert_eq!(
        sort(text, SortBy::Length, Order::Ascending),
        "b B a 9 10 Cc "
    );
    assert_eq!(
        sort(text, SortBy::Length, Order::Descending),
        "10 Cc b B a 9 "
    );
    let dates = "2026-10-01\nx\n2026/2/1 9:00\n2025年12月31日\n2026-02-01";
    assert_eq!(
        sort(dates, SortBy::Date, Order::Ascending),
        "2025年12月31日 2026-02-01 2026/2/1 9:00 2026-10-01 x"
    );
    assert_eq!(
        sort(dates, SortBy::Date, Order::Descending),
        "2026-10-01 2026/2/1 9:00 2026-02-01 2025年12月31日 x"
    );
}

#[test]
fn sorting_by_second_then_first_column_orders_by_both() {
    let text = "tokyo,3\nosaka,1\ntokyo,1\nosaka,2\n";
    let sheet = Sheet::parse(text, CSV);
    let by_number = apply(
        text,
        sort_rows(
            &sheet,
            text,
            0..4,
            &SortKeys::one(1, Sort::new(SortBy::Number, Order::Ascending)),
        )
        .as_ref(),
    );
    let sheet = Sheet::parse(&by_number, CSV);
    let both = apply(
        &by_number,
        sort_rows(
            &sheet,
            &by_number,
            0..4,
            &SortKeys::one(0, Sort::new(SortBy::Text, Order::Ascending)),
        )
        .as_ref(),
    );
    assert_eq!(both, "osaka,1\nosaka,2\ntokyo,1\ntokyo,3\n");
}

#[test]
fn sorts_by_several_keys_at_once() {
    let text = "tokyo,3,b\nosaka,1,a\ntokyo,1,c\nosaka,2,d\ntokyo,1,a\n";
    let sheet = Sheet::parse(text, CSV);
    let sort = |keys: &[(usize, SortBy, Order)]| {
        let keys = keys
            .iter()
            .map(|&(column, by, order)| SortKey {
                column,
                sort: Sort::new(by, order),
            })
            .collect();
        let keys = SortKeys::new(keys).expect("keys");
        apply(text, sort_rows(&sheet, text, 0..5, &keys).as_ref())
    };
    // 1 つ目の鍵が同じ行は 2 つ目の鍵で、それも同じなら 3 つ目の鍵で
    assert_eq!(
        sort(&[
            (0, SortBy::Text, Order::Ascending),
            (1, SortBy::Number, Order::Descending),
        ]),
        "osaka,2,d\nosaka,1,a\ntokyo,3,b\ntokyo,1,c\ntokyo,1,a\n",
        "どの鍵でも同じ行（tokyo,1）は元の順のまま"
    );
    assert_eq!(
        sort(&[
            (0, SortBy::Text, Order::Descending),
            (1, SortBy::Number, Order::Ascending),
            (2, SortBy::Text, Order::Ascending),
        ]),
        "tokyo,1,a\ntokyo,1,c\ntokyo,3,b\nosaka,1,a\nosaka,2,d\n"
    );
}

#[test]
fn sort_keys_are_never_empty() {
    assert_eq!(SortKeys::new(Vec::new()), None);
    let key = SortKey {
        column: 2,
        sort: Order::Descending.into(),
    };
    assert_eq!(
        SortKeys::new(vec![key]),
        Some(SortKeys::one(2, Order::Descending.into()))
    );
}

#[test]
fn sort_puts_empty_last_and_is_stable() {
    let sort = |text: &str, order: Order| {
        let sheet = Sheet::parse(text, CSV);
        let rows = 0..sheet.row_count();
        apply(
            text,
            sort_rows(&sheet, text, rows, &SortKeys::one(0, order.into())).as_ref(),
        )
    };
    let text = "2,a\n,b\n1,c\n2,d\n,e\nx,f";
    assert_eq!(sort(text, Order::Ascending), "1,c\n2,a\n2,d\nx,f\n,b\n,e");
    assert_eq!(sort(text, Order::Descending), "x,f\n2,a\n2,d\n1,c\n,b\n,e");
    // クォートした値も、行ごと動く
    assert_eq!(
        sort("\"b,1\",x\n\"a\nz\",y\n", Order::Ascending),
        "\"a\nz\",y\n\"b,1\",x\n"
    );
    // もう並んでいれば変えない
    let sheet = Sheet::parse("1\n2\n", CSV);
    assert_eq!(
        sort_rows(
            &sheet,
            "1\n2\n",
            0..2,
            &SortKeys::one(0, Order::Ascending.into())
        ),
        None
    );
}

#[test]
fn reads_rectangle_values() {
    let text = "a,\"p,q\"\nc";
    let sheet = Sheet::parse(text, CSV);
    assert_eq!(
        values(&sheet, text, rect(0, 0, 5, 1)),
        block(&[&["a", "p,q"], &["c", ""]])
    );
}

#[test]
fn clipboard_is_tab_separated() {
    assert_eq!(
        to_clipboard(&block(&[&["a", "p,q"], &["l1\nl2", "t\tt"]])),
        "a\tp,q\n\"l1\nl2\"\t\"t\tt\""
    );
    assert_eq!(
        from_clipboard("a\tb\r\nc\td\r\n"),
        block(&[&["a", "b"], &["c", "d"]])
    );
    // カンマでは分けない
    assert_eq!(from_clipboard("a,b"), block(&[&["a,b"]]));
    assert_eq!(from_clipboard(""), block(&[&[""]]));
}

/// セルの値
fn cell() -> impl Strategy<Value = String> {
    "[ab,\"\n\tあ ]{0,3}"
}

/// 並べ替えで比べ方ごとに違いが出る値（数・日付・大文字と小文字・長さ・空）と、ふつうのセル
fn sortable_cell() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(vec![
            "",
            "1",
            "2",
            "10",
            "-3",
            "a",
            "B",
            "b",
            "aa",
            "x y",
            "2026-01-02",
            "2025/12/31",
        ])
        .prop_map(str::to_string),
        cell(),
    ]
}

fn sort_by() -> impl Strategy<Value = SortBy> {
    prop::sample::select(vec![
        SortBy::Auto,
        SortBy::Text,
        SortBy::Number,
        SortBy::Date,
        SortBy::Length,
    ])
}

/// クォートが閉じている表（行ごとの値・末尾の改行・区切り）とそのテキスト
fn table() -> impl Strategy<Value = (Vec<Vec<String>>, Delimiter, String)> {
    table_of(cell(), 5)
}

/// セルを `cell` で作った、`max_rows` 行より少ない表
fn table_of(
    cell: impl Strategy<Value = String>,
    max_rows: usize,
) -> impl Strategy<Value = (Vec<Vec<String>>, Delimiter, String)> {
    (
        prop::collection::vec(prop::collection::vec(cell, 1..4), 1..max_rows),
        prop_oneof![Just(Delimiter::Comma), Just(Delimiter::Tab)],
        any::<bool>(),
    )
        .prop_map(|(rows, delimiter, newline)| {
            let lines: Vec<String> = rows
                .iter()
                .map(|row| {
                    let cells: Vec<_> = row.iter().map(|value| quote(value, delimiter)).collect();
                    join(&cells, delimiter)
                })
                .collect();
            let mut text = lines.join("\n");
            // 空の行で終わるなら、改行で閉じないと行にならない
            let ends_blank = lines.len() > 1 && lines.last().is_some_and(String::is_empty);
            if newline || ends_blank {
                text.push('\n');
            }
            (rows, delimiter, text)
        })
}

/// 行にない列は空として読む
fn at(rows: &[Vec<String>], row: usize, column: usize) -> &str {
    rows.get(row)
        .and_then(|cells| cells.get(column))
        .map_or("", String::as_str)
}

fn check(text: &str, replacement: Option<&TextEdit>) -> Result<String, TestCaseError> {
    if let Some(replacement) = replacement {
        prop_assert!(replacement.range.start <= replacement.range.end);
        prop_assert!(replacement.range.end <= text.len());
        prop_assert!(text.is_char_boundary(replacement.range.start));
        prop_assert!(text.is_char_boundary(replacement.range.end));
        prop_assert_ne!(&text[replacement.range.clone()], replacement.text.as_str());
    }
    Ok(apply(text, replacement))
}

proptest! {
    #[test]
    fn built_table_reads_back_same_values((rows, delimiter, text) in table()) {
        prop_assert_eq!(read(&text, delimiter), rows);
    }

    /// 書いたセルは書いた値になり、ほかのセルは変わらない。行ははみ出した分だけ増える
    #[test]
    fn only_written_cell_changes(
        (rows, delimiter, text) in table(),
        row in 0usize..5,
        column in 0usize..5,
        pasted in prop::collection::vec(prop::collection::vec(cell(), 1..3), 1..3),
    ) {
        let sheet = Sheet::parse(&text, delimiter);
        let top = CellPos::new(row.min(rows.len() - 1), column);
        let result = check(&text, write(&sheet, &text, top, &pasted).as_ref())?;
        let after = read(&result, delimiter);
        prop_assert_eq!(after.len(), rows.len().max(top.row + pasted.len()));
        let width = rows.iter().chain(&after).map(Vec::len).max().unwrap_or(0);
        for row in 0..after.len() {
            for column in 0..width {
                let written = row
                    .checked_sub(top.row)
                    .and_then(|r| pasted.get(r))
                    .and_then(|values| values.get(column.checked_sub(top.column)?));
                let expected = written.map_or_else(|| at(&rows, row, column), String::as_str);
                prop_assert_eq!(at(&after, row, column), expected, "{} {}", row, column);
            }
        }
    }

    /// 空にした矩形は空になり、ほかのセルも行と列の数も変わらない
    #[test]
    fn clearing_keeps_shape(
        (rows, delimiter, text) in table(),
        a in (0usize..5, 0usize..5),
        b in (0usize..5, 0usize..5),
    ) {
        let sheet = Sheet::parse(&text, delimiter);
        let rect = Rect::new(CellPos::new(a.0, a.1), CellPos::new(b.0, b.1));
        let result = check(&text, clear(&sheet, &text, rect).as_ref())?;
        let after = read(&result, delimiter);
        prop_assert_eq!(after.len(), rows.len());
        for (row, cells) in rows.iter().enumerate() {
            prop_assert_eq!(after[row].len(), cells.len());
            for (column, value) in cells.iter().enumerate() {
                let expected = if rect.contains(CellPos::new(row, column)) { "" } else { value };
                prop_assert_eq!(after[row][column].as_str(), expected);
            }
        }
    }

    #[test]
    fn deleting_rows_keeps_remaining_rows(
        (rows, delimiter, text) in table(),
        start in 0usize..6,
        len in 0usize..4,
    ) {
        let sheet = Sheet::parse(&text, delimiter);
        let result = check(&text, delete_rows(&sheet, &text, start..start + len).as_ref())?;
        let mut expected = rows.clone();
        let from = start.min(expected.len());
        expected.drain(from..(start + len).min(expected.len()));
        if expected.is_empty() {
            expected.push(vec![String::new()]);
        }
        prop_assert_eq!(read(&result, delimiter), expected);
    }

    #[test]
    fn inserted_rows_appear_at_position(
        (rows, delimiter, text) in table(),
        new in prop::collection::vec(prop::collection::vec(cell(), 1..4), 0..3),
        at in 0usize..6,
    ) {
        let sheet = Sheet::parse(&text, delimiter);
        let new_lines: Vec<String> = new
            .iter()
            .map(|row| {
                let cells: Vec<_> = row.iter().map(|value| quote(value, delimiter)).collect();
                join(&cells, delimiter)
            })
            .collect();
        let result = check(&text, insert_rows(&sheet, &text, at, &new_lines).as_ref())?;
        let mut expected = rows.clone();
        let position = at.min(expected.len());
        expected.splice(position..position, new.iter().cloned());
        prop_assert_eq!(read(&result, delimiter), expected);
    }

    #[test]
    fn reinserting_raw_rows_duplicates_row((rows, delimiter, text) in table(), row in 0usize..5) {
        let sheet = Sheet::parse(&text, delimiter);
        let row = row.min(rows.len() - 1);
        let copied = raw_rows(&sheet, &text, row..row + 1);
        let result = check(&text, insert_rows(&sheet, &text, row, &copied).as_ref())?;
        let mut expected = rows.clone();
        expected.insert(row, rows[row].clone());
        prop_assert_eq!(read(&result, delimiter), expected);
    }

    #[test]
    fn inserting_column_adds_empty_cells_at_position((rows, delimiter, text) in table(), at in 0usize..5) {
        let sheet = Sheet::parse(&text, delimiter);
        let result = check(&text, insert_column(&sheet, &text, at).as_ref())?;
        let mut expected = rows.clone();
        for cells in &mut expected {
            if at <= cells.len() {
                cells.insert(at, String::new());
            }
        }
        prop_assert_eq!(read(&result, delimiter), expected);
    }

    #[test]
    fn deleting_columns_keeps_remaining_columns(
        (rows, delimiter, text) in table(),
        start in 0usize..5,
        len in 0usize..3,
    ) {
        let sheet = Sheet::parse(&text, delimiter);
        let columns = start..start + len;
        let result = check(&text, delete_columns(&sheet, &text, &columns).as_ref())?;
        let expected: Vec<Vec<String>> = rows
            .iter()
            .map(|cells| {
                let kept: Vec<String> = cells
                    .iter()
                    .enumerate()
                    .filter(|(column, _)| !columns.contains(column))
                    .map(|(_, value)| value.clone())
                    .collect();
                if kept.is_empty() { vec![String::new()] } else { kept }
            })
            .collect();
        prop_assert_eq!(read(&result, delimiter), expected);
    }

    /// 並べ替えても行は増えも減りもせず、その列の値は順に並び、もう一度並べ替えても変わらない
    #[test]
    fn sort_only_permutes_rows(
        (rows, delimiter, text) in table(),
        column in 0usize..3,
        descending in any::<bool>(),
    ) {
        let order = if descending { Order::Descending } else { Order::Ascending };
        let sheet = Sheet::parse(&text, delimiter);
        let all = 0..sheet.row_count();
        let result = check(&text, sort_rows(&sheet, &text, all.clone(), &SortKeys::one(column, order.into())).as_ref())?;
        let after = read(&result, delimiter);
        let mut expected = rows.clone();
        let mut sorted = after.clone();
        expected.sort();
        sorted.sort();
        prop_assert_eq!(sorted, expected, "行の集まりは変わらない");
        let keys: Vec<CompareValue<'_>> = after
            .iter()
            .map(|cells| CompareValue::new(Cow::Borrowed(at(std::slice::from_ref(cells), 0, column)), SortBy::Auto))
            .collect();
        for pair in keys.windows(2) {
            prop_assert_ne!(pair[0].compare(&pair[1], order), std::cmp::Ordering::Greater);
        }
        let sheet = Sheet::parse(&result, delimiter);
        prop_assert_eq!(sort_rows(&sheet, &result, all, &SortKeys::one(column, order.into())), None);
    }

    /// 鍵の並びで並べた結果は、最後の鍵から順に 1 つずつ安定に並べた結果と同じ。行の集まりも変わらない
    #[test]
    fn sorting_by_keys_equals_stable_sorts_from_the_last_key(
        (rows, delimiter, text) in table_of(sortable_cell(), 9),
        keys in prop::collection::vec((0usize..4, sort_by(), any::<bool>()), 1..4),
        start in 0usize..3,
    ) {
        let keys: Vec<SortKey> = keys
            .into_iter()
            .map(|(column, by, descending)| {
                let order = if descending { Order::Descending } else { Order::Ascending };
                SortKey { column, sort: Sort::new(by, order) }
            })
            .collect();
        let sheet = Sheet::parse(&text, delimiter);
        let range = start..sheet.row_count();
        let all = SortKeys::new(keys.clone()).expect("keys");
        let at_once = check(&text, sort_rows(&sheet, &text, range.clone(), &all).as_ref())?;
        let mut one_by_one = text.clone();
        for key in keys.iter().rev() {
            let sheet = Sheet::parse(&one_by_one, delimiter);
            let one = SortKeys::one(key.column, key.sort);
            one_by_one = check(&one_by_one, sort_rows(&sheet, &one_by_one, range.clone(), &one).as_ref())?;
        }
        prop_assert_eq!(read(&at_once, delimiter), read(&one_by_one, delimiter));
        let after = read(&at_once, delimiter);
        let kept = start.min(rows.len());
        prop_assert_eq!(&after[..kept], &rows[..kept], "範囲の外の行は動かない");
        let (mut sorted, mut expected) = (after, rows);
        sorted.sort();
        expected.sort();
        prop_assert_eq!(sorted, expected, "行の集まりは変わらない");
        let sheet = Sheet::parse(&at_once, delimiter);
        prop_assert_eq!(sort_rows(&sheet, &at_once, range, &all), None, "もう一度並べても変わらない");
    }

    /// コピーして貼ると同じ値
    #[test]
    fn clipboard_round_trip_keeps_values(values in prop::collection::vec(prop::collection::vec(cell(), 1..4), 1..4)) {
        prop_assert_eq!(from_clipboard(&to_clipboard(&values)), values);
    }

    /// クォートが閉じていないなど、どんなテキストでも止まらず、置き換えは文字の境目に収まる
    #[test]
    fn replacement_is_on_char_boundaries_for_any_text(
        text in "[a,\"\nあ😀]{0,16}",
        row in 0usize..4,
        column in 0usize..4,
        value in cell(),
    ) {
        let sheet = Sheet::parse(&text, CSV);
        let pos = CellPos::new(row, column);
        check(&text, set_cell(&sheet, &text, pos, &value).as_ref())?;
        check(&text, clear(&sheet, &text, Rect::new(CellPos::default(), pos)).as_ref())?;
        check(&text, delete_rows(&sheet, &text, row..row + 1).as_ref())?;
        check(&text, insert_rows(&sheet, &text, row, std::slice::from_ref(&value)).as_ref())?;
        check(&text, insert_column(&sheet, &text, column).as_ref())?;
        check(&text, delete_columns(&sheet, &text, &(column..column + 1)).as_ref())?;
    }
}
