//! Markdown のリスト（言語が Markdown のときの Insert モードの Enter・Tab・Shift-Tab と、Normal の `o` `O`）。
//!
//! 行の置き換えそのものの仕様は `transform::lists`。ここでは Vim の経路（`.` の繰り返し・マクロ・元に戻す単位・
//! 回数・言語が Markdown でないとき）を確かめる。Neovim は filetype が markdown でも
//! リストを続けないので、差分テスト（`against_nvim`）は言語を決めずに比べ、この動きは比べない。

use super::Harness;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::TextSource as _;
use crate::transform::lists::Lists;
use crate::vim::{Event, ModeKind, Settings, VimEffect};

/// 言語が Markdown のタブの設定（`o` `O` でも続ける）
fn markdown() -> Settings {
    Settings {
        lists: Lists::Markdown,
        ..Settings::default()
    }
}

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`。言語は Markdown
fn check(cases: &[(&str, &str, &str)]) {
    for &(before, keys, after) in cases {
        let mut vim = Harness::with_settings(before, markdown());
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}

#[test]
fn enter_in_insert_mode_continues_and_ends_items() {
    check(&[
        ("- fo|o", "A<CR>bar<Esc>", "- foo\n- ba|r"),
        ("  * fo|o", "A<CR>bar<Esc>", "  * foo\n  * ba|r"),
        ("1. o|ne", "A<CR>two<Esc>", "1. one\n2. tw|o"),
        ("- [x] d|one", "A<CR>next<Esc>", "- [x] done\n- [ ] nex|t"),
        // 中身の途中: 後ろは新しい項目の中身になる
        ("- foo|bar", "i<CR><Esc>", "- foo\n-| bar"),
        // 印だけの項目でもう 1 度 Enter: 字下げがあれば 1 段浅くし（親の字下げへ）、なければ印を消して項目を終える
        ("- fo|o", "A<CR><CR>x<Esc>", "- foo\n|x"),
        ("- a\n  - fo|o", "A<CR><CR>x<Esc>", "- a\n  - foo\n- |x"),
        ("- a\n  - fo|o", "A<CR><CR><CR>x<Esc>", "- a\n  - foo\n|x"),
        (
            "1. a\n   1. b\n      1. fo|o",
            "A<CR><CR>x<Esc>",
            "1. a\n   1. b\n      1. foo\n   2. |x",
        ),
        // 上に親がなければ、印の幅だけ浅くする
        ("    - fo|o", "A<CR><CR>x<Esc>", "    - foo\n  - |x"),
        // 項目でない行・印より前は、ふつうの Enter（エディタに任せる）
        ("fo|o", "A<CR>x<Esc>", "foo\n|x"),
        ("|- foo", "i<CR>x<Esc>", "\n|x- foo"),
    ]);
}

/// Enter で番号の桁が増え、チェックボックスは空にし、入れ子の項目の記号だけの項目は親の字下げへ浅くしてから終える
#[test]
fn enter_continues_numbers_checkboxes_and_nested_items() {
    check(&[
        (
            "9. ca|t\n- [x] dog",
            "A<CR>ten<Esc>jA<CR>owl<Esc>",
            "9. cat\n10. ten\n- [x] dog\n- [ ] ow|l",
        ),
        (
            "1. cat\n   - ki|t",
            "A<CR><CR>dog<Esc>",
            "1. cat\n   - kit\n- do|g",
        ),
        (
            "1. cat\n   - kit\n- do|g",
            "A<CR><CR>end<Esc>",
            "1. cat\n   - kit\n- dog\nen|d",
        ),
    ]);
}

/// `1.` `1.` と同じ番号が続いていれば、Enter で続ける項目も同じ番号にする（最初の項目では下の兄弟を見る）
#[test]
fn enter_repeats_the_number_of_items_numbered_alike() {
    check(&[
        (
            "1. cat\n1. do|g",
            "A<CR>owl<Esc>",
            "1. cat\n1. dog\n1. ow|l",
        ),
        (
            "1. ca|t\n1. dog",
            "A<CR>owl<Esc>",
            "1. cat\n1. ow|l\n1. dog",
        ),
    ]);
}

/// 項目を続けて打った入力は、記号だけの項目を終えたあとも、元に戻す 1 回で入る前に戻る（やり直すと戻る）
#[test]
fn an_insert_with_list_keys_is_undone_at_once() {
    let mut vim = Harness::with_settings("- ca|t", markdown());
    vim.keys("A<CR>dog<CR><CR>end<Esc>");
    assert_eq!(vim.text().whole(), "- cat\n- dog\nend");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "- cat");
    vim.keys("<C-r>");
    assert_eq!(vim.text().whole(), "- cat\n- dog\nend");
}

/// `o` は、今の行の行末で Enter を打ったときと同じ印の行を下に開く。`O` は、今の行と同じ印（番号も今の行の
/// もの）の行を上に開く。どちらも下の番号は振り直さない（Enter と同じ）
#[test]
fn open_line_continues_items() {
    check(&[
        ("- fo|o", "ox<Esc>", "- foo\n- |x"),
        ("- fo|o", "Ox<Esc>", "- |x\n- foo"),
        ("  * f|oo\nbar", "ox<Esc>", "  * foo\n  * |x\nbar"),
        ("- [x] d|one", "ox<Esc>", "- [x] done\n- [ ] |x"),
        ("- [x] d|one", "Ox<Esc>", "- [ ] |x\n- [x] done"),
        ("1. |a\n2. b", "ox<Esc>", "1. a\n2. |x\n2. b"),
        ("1. a\n2. |b\n3. c", "Ox<Esc>", "1. a\n2. |x\n2. b\n3. c"),
        // 同じ番号が続いていれば同じ番号
        ("1. a\n1. |b", "ox<Esc>", "1. a\n1. b\n1. |x"),
        ("1. |a\n1. b", "ox<Esc>", "1. a\n1. |x\n1. b"),
        // 打たずに抜けても印は残る（自動の字下げのように消さない）。続けて Enter を打てば、Insert モードの Enter と
        // 同じくリストを終える
        ("- fo|o", "o<Esc>", "- foo\n-| "),
        ("- fo|o", "o<CR>x<Esc>", "- foo\n|x"),
        // 項目でない行は、今までどおり字下げだけ
        ("  fo|o", "ox<Esc>", "  foo\n  |x"),
    ]);
}

/// 中身のない項目の上の `o` `O` は、印を入れない（字下げだけ。Neovim と同じ）。そこで Enter を打てばリストを
/// 終えるので、中身のない項目をもう 1 つ増やさない。今の行は変えない
#[test]
fn open_line_on_an_empty_item_adds_no_marker() {
    check(&[
        ("- a\n- |", "ox<Esc>", "- a\n- \n|x"),
        ("- a\n  - |", "ox<Esc>", "- a\n  - \n  |x"),
        ("- [ ] |", "Ox<Esc>", "|x\n- [ ] "),
    ]);
}

/// 回数付きの `o` `O` は、開いた項目の下に、前の項目の行末で Enter を打ったときと同じ印で回数の分だけ続ける
/// （番号は進む。同じ番号が続いていれば同じ番号。打たずに抜けても続ける）
#[test]
fn counted_open_line_continues_items() {
    check(&[
        ("- fo|o", "3ox<Esc>", "- foo\n- x\n- x\n- |x"),
        (
            "1. fo|o\n9. z",
            "3ox<Esc>",
            "1. foo\n2. x\n3. x\n4. |x\n9. z",
        ),
        ("1. a\n2. |b", "3Ox<Esc>", "1. a\n2. x\n3. x\n4. |x\n2. b"),
        ("1. a\n1. |b", "2ox<Esc>", "1. a\n1. b\n1. x\n1. |x"),
        ("1. |a", "3Ox<Esc>", "1. x\n1. x\n1. |x\n1. a"),
        ("- fo|o", "3o<Esc>", "- foo\n- \n- \n-| "),
    ]);
}

/// `.` は `o` `O` を打ち直すので、繰り返す所の行で印を決め直す。元に戻すは 1 回で開く前に戻る。マクロも同じ
#[test]
fn repeating_undoing_and_macros_open_items_again() {
    check(&[
        ("1. |a", "ox<Esc>.", "1. a\n2. x\n3. |x"),
        ("- |a\n- b", "ox<Esc>j.", "- a\n- x\n- b\n- |x"),
        ("- a\n- |b", "Ox<Esc>j.", "- a\n- x\n- |x\n- b"),
        ("- |a", "ox<Esc>2.", "- a\n- x\n- x\n- |x"),
        ("- |a\n- b", "qaox<Esc>jq@a", "- a\n- x\n- b\n- |x"),
        ("1. |a\n2. b", "qaOx<Esc>jjq@a", "1. x\n1. a\n2. x\n2. |b"),
    ]);
    for keys in ["ox<Esc>u", "3Ox<Esc>u", "2o<Esc>u"] {
        let mut vim = Harness::with_settings("1. a\n2. |b", markdown());
        vim.keys(keys);
        assert_eq!(vim.text().whole(), "1. a\n2. b", "{keys:?}");
    }
}

/// `o` `O` が入れた項目の印を Insert モードの Backspace で消してから打った入力は、`.` もマクロも同じことをする
/// （印を消した Backspace も打ち直すので、印のない行ができる）
#[test]
fn erasing_the_marker_after_open_line_is_repeated() {
    check(&[
        ("- |a\n- b", "o<BS><BS>x<Esc>j.", "- a\nx\n- b\n|x"),
        ("- a\n- |b", "O<BS><BS>x<Esc>j.", "- a\nx\n|x\n- b"),
        ("1. |a\n2. b", "o<BS><BS><BS>x<Esc>j.", "1. a\nx\n2. b\n|x"),
        ("- |a\n- b", "qqo<BS><BS>x<Esc>jq@q", "- a\nx\n- b\n|x"),
        // 印の空白だけを消した入力も、そのとおりに繰り返す
        ("- |a\n- b", "o<BS>x<Esc>j.", "- a\n-x\n- b\n-|x"),
        // 入る前からあった字を消す Backspace も、繰り返す
        ("ab|cd\nefgh", "A<BS><BS>x<Esc>j.", "abx\nef|x"),
    ]);
}

/// 回数付きの挿入（`3A`・`3i`）で Enter を打つと、打った文字列（Enter で入れた印も、同じ番号のまま）を回数の分だけ
/// 繰り返す。番号は進めない（回数付きの挿入は打った文字列を入れ直す。回数付きの `o` `O` とは違う）
#[test]
fn counted_insert_repeats_the_typed_marker() {
    check(&[
        ("1. |a", "3A<CR>x<Esc>", "1. a\n2. x\n2. x\n2. |x"),
        ("- |a", "2A<CR>x<Esc>", "- a\n- x\n- |x"),
    ]);
}

/// 柵（```` ``` ```` `~~~`）で囲んだコードブロックの中では、項目に見える行でも Enter・Tab・`o` `O` はふつうのキー
#[test]
fn list_keys_in_a_fenced_code_block_are_plain_keys() {
    check(&[
        ("```\n- fo|o\n```", "A<CR>x<Esc>", "```\n- foo\n|x\n```"),
        ("```\n- fo|o\n```", "ox<Esc>", "```\n- foo\n|x\n```"),
        ("```\n- fo|o\n```", "Ox<Esc>", "```\n|x\n- foo\n```"),
        ("~~~\n  1. fo|o", "ox<Esc>", "~~~\n  1. foo\n  |x"),
        ("```\n- a\n- b|", "A<Tab>x<Esc>", "```\n- a\n- b |x"),
        // 閉じた柵の下は、また項目を続ける
        ("```\n```\n- fo|o", "ox<Esc>", "```\n```\n- foo\n- |x"),
    ]);
}

/// Tab は上の項目の中身の始まりまで下げて子にし、Shift-Tab は親の字下げへ戻す（字下げの幅の設定ではなく、リストの形）
#[test]
fn tab_and_shift_tab_in_insert_mode_shift_the_item() {
    check(&[
        ("- fo|o", "A<CR><Tab>x<Esc>", "- foo\n  - |x"),
        ("1. fo|o", "A<CR><Tab>x<Esc>", "1. foo\n   2. |x"),
        ("10. fo|o", "A<CR><Tab>x<Esc>", "10. foo\n    11. |x"),
        ("- [ ] fo|o", "A<CR><Tab>x<Esc>", "- [ ] foo\n  - [ ] |x"),
        ("- a\n  - fo|o", "A<S-Tab>x<Esc>", "- a\n- foo|x"),
        ("- fo|o", "A<CR><Tab><S-Tab>x<Esc>", "- foo\n- |x"),
        // 上の項目で行き先が決まる（自分の印の幅ではない）
        ("1. a\n- fo|o", "A<Tab>x<Esc>", "1. a\n   - foo|x"),
        ("1. a\n   - fo|o", "A<S-Tab>x<Esc>", "1. a\n- foo|x"),
        // 上の行は近い順に見る（いちばん近い兄弟 `- b` の子にする。`1. a` ではない）
        ("1. a\n- b\n- |c", "A<Tab>x<Esc>", "1. a\n- b\n  - c|x"),
        (
            "- a\n  - b\n    - |c",
            "A<S-Tab>x<Esc>",
            "- a\n  - b\n  - c|x",
        ),
        // 上に項目がなければ、印の幅だけ下げる
        ("- fo|o", "A<Tab>x<Esc>", "  - foo|x"),
        // 項目でない行の Tab は今までどおり（次の字下げの位置まで空白）
        ("fo|o", "A<Tab>x<Esc>", "foo |x"),
    ]);
    // 字下げにタブ文字のある項目は、今までどおり字下げの幅（`:set ts`）1 つ分
    let mut vim = Harness::with_settings("- a\n\t- fo|o", markdown());
    vim.keys("A<Tab>x<Esc>");
    assert_eq!(vim.marked(), "- a\n\t    - foo|x");
    vim.keys("A<S-Tab><S-Tab>y<Esc>");
    assert_eq!(vim.marked(), "- a\n- foox|y");
    // 項目でない行・字下げのない項目の Shift-Tab は受け取らない（エディタに任せる）
    for text in ["fo|o", "- fo|o"] {
        let mut vim = Harness::with_settings(text, markdown());
        vim.keys("A");
        vim.press((Key::Tab, Modifier::Shift), 10);
        assert!(!vim.last_handled, "{text:?}");
    }
    // Normal モードの Shift-Tab も受け取らない
    let mut vim = Harness::with_settings("    - fo|o", markdown());
    vim.press((Key::Tab, Modifier::Shift), 10);
    assert!(!vim.last_handled);
    assert_eq!(vim.marked(), "    - fo|o");
}

/// 言語が Markdown でなければ（既定の設定）、Enter と Tab は今までどおり
#[test]
fn other_languages_keep_the_plain_keys() {
    for (before, keys, after) in [
        ("- fo|o", "A<CR>x<Esc>", "- foo\n|x"),
        ("- fo|o", "A<Tab>x<Esc>", "- foo   |x"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}

/// 項目を続ける・字下げを変える置き換えは 1 つ（エディタでは元に戻す 1 回で戻る）
#[test]
fn each_list_key_is_a_single_replacement() {
    for (before, key, modifier) in [
        ("- foo|", Key::Enter, Modifier::None),
        ("- |", Key::Enter, Modifier::None),
        ("- foo|", Key::Tab, Modifier::None),
        ("- a\n  - foo|", Key::Tab, Modifier::Shift),
    ] {
        let mut vim = Harness::insert_with_settings(before, markdown());
        let input = KeyInput {
            key,
            modifier,
            at: Millis(10),
        };
        let reaction = vim.handle(Event::Key(input));
        let replaced = reaction
            .effects()
            .iter()
            .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
            .count();
        assert_eq!(replaced, 1, "{key:?} on {before:?}: {reaction:?}");
    }
    // Harness の元に戻す（反応 1 つで 1 段）でも、1 回で項目の前に戻る
    let mut vim = Harness::with_settings("- fo|o", markdown());
    vim.keys("A<CR><Esc>u");
    assert_eq!(vim.text().whole(), "- foo");
}

/// 字下げを変えても、`Ctrl-U` が 1 度止まる入力の始まりは同じ文字の所（字下げの分ずらす）
#[test]
fn ctrl_u_still_stops_where_the_typing_started() {
    check(&[
        ("- fo|o", "A<Tab>xy<C-u><Esc>", "  - fo|o"),
        ("- a\n  - fo|o", "A<S-Tab>xy<C-u><Esc>", "- a\n- fo|o"),
    ]);
}

/// `.` は入力した文字列を繰り返す。印は入力に含まれ、入力の始まりより前を変えた字下げ・印は含まない
#[test]
fn repeat_inserts_what_was_typed() {
    check(&[
        // 続けた印と中身を、別の項目の後ろに入れる
        ("- a|\n- b", "A<CR>x<Esc>j.", "- a\n- x\n- b\n- |x"),
        // 入力の始まり（行末）より前に入れた字下げは、`.` に入らない（打った `x` だけ）
        ("- a\n- b|\n- c", "A<Tab>x<Esc>j.", "- a\n  - bx\n- c|x"),
        // 印を消して終えた項目: 消した印の後ろから始めた入力も、消した所からの入力になる
        ("- a\n- |", "A<CR>x<Esc>k.", "- a|x\nx"),
        // 1 段浅くした項目も同じ（浅くした字下げは入力の始まりより前なので、`.` に入らない）
        ("- a\n  - |", "A<CR>x<Esc>k.", "- a|x\n- x"),
    ]);
}

/// マクロも、打った文字列を記録する。`.` と同じく、入力の始まりより前に入れた字下げは記録に入らない
/// （zz のマクロは Insert モードのキーではなく打った文字列を残すので、`Ctrl-W` で消した所と同じく打ち直さない）
#[test]
fn macros_record_the_typed_text() {
    check(&[
        ("- |a\n- b", "qaA<CR>x<Esc>jq@a", "- a\n- x\n- b\n- |x"),
        ("- |a\n- b", "qaA<Tab>x<Esc>jq@a", "  - ax\n- b|x"),
    ]);
}

/// 印を入れたあとに何も打たずに抜けても、印は残す（自動の字下げのように消さない）
#[test]
fn leaving_right_after_a_new_item_keeps_the_marker() {
    let mut vim = Harness::with_settings("- fo|o", markdown());
    vim.keys("A<CR><Esc>");
    assert_eq!(vim.marked(), "- foo\n-| ");
    let mut vim = Harness::with_settings("- fo|o", markdown());
    vim.keys_with_interval("A<CR>jk", 50);
    assert_eq!(vim.marked(), "- foo\n-| ");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// `j` と `k` の間にリストのキーを押したら、`jk` で抜けない
#[test]
fn list_keys_between_j_and_k_do_not_leave() {
    for (before, keys, after) in [
        ("- a\n  - fo|o", "Aj<S-Tab>k", "- a\n- foojk|"),
        ("- a\n- fo|o", "Aj<Tab>k", "- a\n  - foojk|"),
    ] {
        let mut vim = Harness::with_settings(before, markdown());
        vim.keys_with_interval(keys, 10);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Insert, "{keys:?} on {before:?}");
    }
}
