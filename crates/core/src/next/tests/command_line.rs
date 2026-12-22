//! コマンドライン（`/` `?` `:` を開く・打つ・確定する・閉じる）と、入力欄で打つ経路

use crate::key::{Key, Modifier};
use crate::mode::ModeKind;
use crate::next::command::CommandLineKind;
use crate::next::harness::Harness;
use crate::next::machine::{CommandLineInput, Editing, Taken};
use crate::next::state::{CaseRule, SearchReading, Syntax};
use crate::next::step::Effect;
use crate::pattern::CaseSensitivity;

/// 入力欄で打った文字列が変わった（Vim の読み方）
fn changed(text: &str) -> CommandLineInput {
    CommandLineInput::Changed {
        text: text.to_string(),
        reading: SearchReading::VIM,
    }
}

/// 入力欄で確定した（Vim の読み方）
fn submitted(text: &str) -> CommandLineInput {
    CommandLineInput::Submitted {
        text: text.to_string(),
        reading: SearchReading::VIM,
    }
}

/// 開いたときに出す頼み
fn opened(kind: CommandLineKind, text: &str) -> Effect {
    Effect::OpenCommandLine {
        kind,
        text: text.into(),
    }
}

cases! {
    backspace_erases_a_typed_char: "|ab ac", "/ab<BS>c<CR>" => "ab |ac";
    backspace_on_an_empty_line_closes_it: "|ab ac", "/<BS>x" => "|b ac";
    control_h_erases_a_typed_char: "|ab ac", "/ab<C-h>c<CR>" => "ab |ac";
    control_w_erases_the_word: "|ab ac", "/x ab<C-w><C-w>ac<CR>" => "ab |ac";
    control_u_erases_everything: "|ab ac", "/xyz<C-u>ac<CR>" => "ab |ac";
    escape_closes_without_moving: "|ab ac", "/ac<Esc>" => "|ab ac";
    search_after_ctrl_o_resumes_typing: "|abc\n", "ix<C-o>/b<CR>y<Esc>" => "xa|ybc\n";
    cancelled_search_after_ctrl_o_resumes_typing: "|abc\n", "ix<C-o>/b<Esc>y<Esc>" => "x|yabc\n";
    a_search_in_visual_extends_the_selection: "|ab cd ef", "v/d<CR>d" => "| ef";
    a_cancelled_search_in_visual_keeps_the_selection: "|ab cd ef", "vl/d<Esc>d" => "| cd ef";
    dot_after_a_visual_search_searches_again: "|ab cd\nabxxxc\n", "v/c<CR>dj0." => "d\n|\n";
    dot_after_a_visual_search_with_an_offset_searches_again: "|ab cd ab cd ab cd\n", "v/d/b-1<CR>d0." => "|d ab cd\n";
    dot_after_a_backward_visual_search_searches_again: "ab cd ab cd ab c|d\n", "v?d<CR>d$." => "ab |c\n";
    dot_after_a_change_of_a_visual_search_searches_again: "|ab cd ab cd ab cd\n", "v/d<CR>cXY<Esc>." => "XX|Y ab cd\n";
    dot_after_a_block_search_searches_again: "|ab cd\nab cd ab\nab cd\n", "<C-v>/cd ab<CR>dj0." => "d\n|d ab\nab cd\n";
    dot_after_a_visual_search_uses_its_own_pattern: "|ab cd ab cd ab cd\n", "v/d<CR>d/b<CR>." => " a| ab cd\n";
    dot_after_a_visual_search_back_to_the_same_place_keeps_the_size: "-7 |abc defg\n", "v?a<CR>d0." => "|7 bc defg\n";
    dot_after_a_cancelled_visual_search_keeps_the_size: "|ab cd\n", "v/d<Esc>d." => "| cd\n";
    a_macro_of_a_search: "|a1 a2 a3 a4", "qa/a<CR>q@a" => "a1 a2 |a3 a4";
    a_macro_of_a_delete_to_a_search: "|a1 a2 a3 a4", "qad/a<CR>q@a" => "|a3 a4";
    // Visual から開いた `:` は、閉じたら保つ列を選択の始まりから決め直す（Neovim と同じ）
    a_cancelled_colon_from_visual_forgets_the_kept_column: "abc|d\nab\nabcd\n", "jv:<Esc>j" => "abcd\nab\na|bcd\n";
    a_yank_from_visual_forgets_the_kept_column: "abc|d\nab\nabcd\n", "jv:y<CR>j" => "abcd\nab\na|bcd\n";
    a_goto_from_visual_forgets_the_kept_column: "abc|d\nab\nabcd\n", "jv:<CR>j" => "abcd\nab\na|bcd\n";
    // 範囲だけの `:` と `:m` は、選択の端の列へ動く（Neovim と同じ）
    a_goto_from_visual_goes_to_the_column_of_the_moved_end: "a|bcd\nabcd\nabcd\nabcd\n", "vll:<C-u>4<CR>" => "abcd\nabcd\nabcd\nabc|d\n";
    a_move_from_visual_goes_to_the_column_of_the_moved_end: "  |-\n", "V:m$<CR>" => "  |-\n";
}

#[test]
fn slash_opens_the_command_line() {
    let mut vim = Harness::new("|ab");
    vim.keys("/");
    assert_eq!(vim.mode(), ModeKind::CommandLine);
    assert_eq!(vim.effects, [opened(CommandLineKind::SearchForward, "")]);
    assert_eq!(
        vim.vim.command_line_text(),
        Some((CommandLineKind::SearchForward, ""))
    );
}

#[test]
fn question_mark_opens_a_backward_search() {
    let mut vim = Harness::new("|ab");
    vim.keys("?a");
    assert_eq!(vim.effects, [opened(CommandLineKind::SearchBackward, "")]);
    assert_eq!(
        vim.vim.command_line_text(),
        Some((CommandLineKind::SearchBackward, "a"))
    );
}

#[test]
fn enter_closes_the_command_line() {
    let mut vim = Harness::new("|ab");
    vim.keys("/b");
    vim.effects.clear();
    vim.keys("<CR>");
    assert_eq!(vim.effects, [Effect::CloseCommandLine]);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.vim.command_line_text(), None);
}

/// 流している途中で開いて閉じたもの（`.`・マクロ）は、頼みを出さない
#[test]
fn opening_and_closing_inside_a_macro_asks_nothing() {
    let mut vim = Harness::new("|a1 a2 a3");
    vim.keys("qa/a<CR>q");
    vim.effects.clear();
    vim.keys("@a");
    assert_eq!(vim.effects, []);
    assert_eq!(vim.marked(), "a1 a2 |a3");
}

#[test]
fn colon_from_visual_opens_with_the_selection() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("vj:");
    assert_eq!(vim.effects, [opened(CommandLineKind::Ex, "'<,'>")]);
}

#[test]
fn a_counted_colon_opens_with_the_lines() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("3:");
    assert_eq!(vim.effects, [opened(CommandLineKind::Ex, ".,.+2")]);
}

/// Visual から開いた `:` は、閉じたら Normal に戻り、選択の始まりに置く（`'<` `'>` も覚える）
#[test]
fn closing_colon_from_visual_goes_to_the_selection_start() {
    let cases = [
        ("ab|c\ndef\nghi\n", "Vj:<Esc>", "|abc\ndef\nghi\n"),
        ("abc\nd|ef\nghi\n", "Vk:<Esc>", "a|bc\ndef\nghi\n"),
        ("abc\nde|f\nghi\n", "vkh:<Esc>", "a|bc\ndef\nghi\n"),
        ("abcd\ndef|g\nghi\n", "<C-v>kh:<Esc>", "ab|cd\ndefg\nghi\n"),
        ("ab|cd\ndefg\nghi\n", "<C-v>jh:<Esc>", "a|bcd\ndefg\nghi\n"),
    ];
    for (before, keys, after) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys}");
    }
    let mut vim = Harness::new("ab|c\ndef\nghi\n");
    vim.keys("vj:<Esc>gv<Esc>");
    assert_eq!(vim.marked(), "abc\nde|f\nghi\n");
}

/// Visual から確定した `:` は、選択の行に当てて Normal に戻る
#[test]
fn a_submitted_colon_from_visual_applies_to_the_selected_lines() {
    let mut vim = Harness::new("ab|c\ndef\nghi\n");
    vim.keys("vj:d<CR>");
    assert_eq!(vim.last, Taken::Done);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "|ghi\n");
}

/// 読めない `:` は、わけを知らせて失敗にする（Normal に戻る）
#[test]
fn an_unknown_colon_fails_and_goes_back_to_normal() {
    let mut vim = Harness::new("ab|c\ndef\n");
    vim.keys("vj:zzz<CR>");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.messages, ["E492: Not an editor command: '<,'>zzz"]);
}

/// 入力欄で打つ経路: 打っている途中は見つけた範囲を選び、取り消したら開いた所に戻る
#[test]
fn the_input_field_selects_the_match_while_typing() {
    let mut vim = Harness::new("|abc abd");
    vim.keys("/");
    vim.command_line(changed("abd"));
    assert_eq!(vim.selection(), (4, 7));
    assert_eq!(vim.messages, Vec::<String>::new());
    vim.command_line(changed("zzz"));
    assert_eq!(vim.selection(), (0, 0));
    vim.command_line(changed("("));
    assert_eq!(vim.messages, Vec::<String>::new());
    vim.command_line(CommandLineInput::Cancelled);
    assert_eq!(vim.marked(), "|abc abd");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.effects.last(), Some(&Effect::CloseCommandLine));
}

#[test]
fn the_input_field_submits_a_search() {
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("/");
    vim.command_line(changed("fo"));
    vim.command_line(submitted("foo"));
    assert_eq!(vim.marked(), "foo bar |foo");
    assert_eq!(vim.mode(), ModeKind::Normal);
    vim.keys("n");
    assert_eq!(vim.marked(), "|foo bar foo");
}

#[test]
fn the_input_field_reads_only_the_first_line() {
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("/");
    vim.command_line(submitted("bar\nfoo"));
    assert_eq!(vim.marked(), "foo |bar foo");
}

/// 検索バーのボタンで決めた読み方（文字どおり・大文字小文字を区別する）で探し、`n` も同じ読み方で探す
#[test]
fn the_input_field_reads_with_the_given_reading() {
    let reading = SearchReading {
        syntax: Syntax::Literal,
        case: CaseRule::Fixed(CaseSensitivity::Sensitive),
    };
    let mut vim = Harness::new("|a.b axb A.B a.b");
    vim.keys("/");
    vim.command_line(CommandLineInput::Submitted {
        text: "a.b".to_string(),
        reading,
    });
    assert_eq!(vim.marked(), "a.b axb A.B |a.b");
    vim.keys("n");
    assert_eq!(vim.marked(), "|a.b axb A.B a.b");
}

/// 開いていなければ受けない
#[test]
fn the_input_field_is_passed_without_a_command_line() {
    let mut vim = Harness::new("|ab");
    vim.command_line(submitted("b"));
    assert_eq!(vim.last, Taken::Passed);
    assert_eq!(vim.marked(), "|ab");
}

/// マクロの記録には、確定した文字列を文字のキーの列と Enter として足す（取り消したら Esc）
#[test]
fn the_input_field_records_the_submitted_keys() {
    let mut vim = Harness::new("|a1 a2 a3 a4");
    vim.keys("qa/");
    vim.command_line(changed("x"));
    vim.command_line(changed("a"));
    vim.command_line(submitted("a"));
    vim.keys("/");
    vim.command_line(CommandLineInput::Cancelled);
    vim.keys("q");
    let recorded: Vec<(Key, Modifier)> = vim.vim.memory.macros[&'a']
        .iter()
        .map(|key| (key.key, key.modifier))
        .collect();
    let plain = |key| (key, Modifier::None);
    assert_eq!(
        recorded,
        [
            plain(Key::Char('/')),
            plain(Key::Char('a')),
            plain(Key::Enter),
            plain(Key::Char('/')),
            plain(Key::Escape),
        ]
    );
    vim.keys("@a");
    assert_eq!(vim.marked(), "a1 a2 |a3 a4");
}

/// 開いたときに入れておいた文字列（`'<,'>`）は、打ったものとして記録しない（流すと、開いたときにまた入る）
#[test]
fn the_input_field_does_not_record_the_prefilled_text() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("qavj:");
    vim.command_line(submitted("'<,'>d"));
    vim.keys("q");
    let recorded: String = vim.vim.memory.macros[&'a']
        .iter()
        .filter_map(|key| match key.key {
            Key::Char(ch) => Some(ch),
            _ => None,
        })
        .collect();
    assert_eq!(recorded, "vj:d");
}

/// 開いたときに入れておいた文字列を書き換えたら、`Ctrl-U` で消してから全部を打ったことにする
#[test]
fn the_input_field_records_a_rewritten_prefill_after_control_u() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("qa3:");
    vim.command_line(submitted("1d"));
    vim.keys("q");
    let recorded: Vec<(Key, Modifier)> = vim.vim.memory.macros[&'a']
        .iter()
        .map(|key| (key.key, key.modifier))
        .collect();
    assert_eq!(recorded[2], (Key::Char('u'), Modifier::Control));
}

/// `.` は、入力欄で確定したオペレータのあとの検索も繰り返す
#[test]
fn dot_repeats_a_delete_to_a_search_from_the_input_field() {
    let mut vim = Harness::new("|a1 a2 a3 a4");
    vim.keys("d/");
    vim.command_line(submitted("a"));
    assert_eq!(vim.marked(), "|a2 a3 a4");
    vim.keys(".");
    assert_eq!(vim.marked(), "|a3 a4");
}

/// 読み取り専用では、オペレータのあとの検索を断ってコマンドラインを閉じる（直前の検索は覚える）
#[test]
fn read_only_refuses_a_delete_to_a_search_and_closes_the_line() {
    let mut vim = Harness::new("|a1 a2 a3");
    vim.editing = Editing::Blocked;
    vim.keys("d/a<CR>");
    assert_eq!(vim.last, Taken::Blocked);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "|a1 a2 a3");
    assert_eq!(vim.register('"'), None);
    vim.keys("n");
    assert_eq!(vim.marked(), "a1 |a2 a3");
}

#[test]
fn read_only_refuses_a_change_to_a_search() {
    let mut vim = Harness::new("|a1 a2 a3");
    vim.editing = Editing::Blocked;
    vim.keys("c/a<CR>");
    assert_eq!(vim.last, Taken::Blocked);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "|a1 a2 a3");
}

/// 読み取り専用でも、探して動くのはよい
#[test]
fn read_only_allows_a_search() {
    let mut vim = Harness::new("|a1 a2 a3");
    vim.editing = Editing::Blocked;
    vim.keys("/a<CR>");
    assert_eq!(vim.last, Taken::Done);
    assert_eq!(vim.marked(), "a1 |a2 a3");
}

/// 開いている間に Vim の外で選択が変わったら、閉じてから合わせる
#[test]
fn an_outside_selection_closes_the_command_line() {
    let mut vim = Harness::new("|ab cd");
    vim.keys("/c");
    vim.select(4, 4);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "ab c|d");
}

/// 流し終えてもコマンドラインが開いたままなら、閉じる
#[test]
fn a_macro_ending_in_the_command_line_closes_it() {
    let mut vim = Harness::new("|/ab\nab");
    vim.keys("\"ay$j0");
    vim.keys("@a");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.effects, []);
}

/// コマンドラインで受けないキー（矢印）は、呼ぶ側に任せる
#[test]
fn other_keys_are_passed() {
    let mut vim = Harness::new("|ab");
    vim.keys("/a<Left>");
    assert_eq!(vim.last, Taken::Passed);
    assert_eq!(vim.mode(), ModeKind::CommandLine);
}
