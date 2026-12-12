//! キーガイドの表が、エンジンが実際に受け付けるキーとずれていないことを確かめる。
//!
//! 待ちごとに、その待ちに入るキー（`g` `dg` `vi` …）を打ってから 1 文字を打ち、「受け付けない」
//! （打ちかけを捨てるだけで、何も変わらない）かどうかを見る。
//!
//! - 表のキーは、どれかのテキストで受け付ける
//! - 表にない ASCII の 1 文字は、どのテキストでも受け付けない（受け付けるのに表に出さないと決めたものは
//!   [`Case::unlisted`] に理由つきで書き、本当に受け付けることも確かめる）
//!
//! オペレータのあとは代表的なモーションだけを出すので、逆向き（表にないキー）は見ない。
//!
//! 後ろ半分は、中身つきの行（レジスタ・印・マクロ）: 中身のあるものだけが出ること、切り詰めと置き換え、
//! 上限と残りの件数、行の全体を取り出さないこと、中身つきの行のキーもエンジンが受け付けること。

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::ops::Range;

use proptest::prelude::*;

use super::*;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::StringText;
use crate::text::shorten::display_width;
use crate::vim::ModeKind;
use crate::vim::harness::Harness;
use crate::vim::placed_cursors::{LastPlaced, PlacedCursors};
use crate::vim::state::{
    Highlight, LastSearch, Mark, Memory, RegisterKind, ReplayStep, SearchSource, SmartCase,
};

/// 待ちに入るキーと、その待ち
struct Case {
    prefix: &'static str,
    waiting: Waiting,
    /// 受け付けるが、表には出さないキー（表と同じ書き方）
    unlisted: &'static str,
    /// 表にないキーを受け付けないことまで確かめるか
    exhaustive: bool,
}

const fn case(prefix: &'static str, waiting: Waiting) -> Case {
    Case {
        prefix,
        waiting,
        unlisted: "",
        exhaustive: true,
    }
}

/// `g` のあとで、受け付けるがキーガイドには出さない `g^` `gM` `gN` `gE` `ga` `g8` `gI` `gP` `g#` `g_` `gQ`（キーガイドを帯に
/// 収まる数にする）と、rot13 の `g?`・`gq` とほぼ同じ `gw`（表の説明）
const fn g(prefix: &'static str) -> Case {
    Case {
        unlisted: "? w ^ M N E a 8 I P # _ Q",
        ..case(prefix, Waiting::G(Place::Normal))
    }
}

/// Visual モード・オペレータのあとの `g`。`gI` は入力に入らずに 0 桁目へ動くだけ（オペレータは捨てる。
/// Neovim と同じ）。`0` と同じことをする癖なので、受け付けるがキーガイドには出さない（`g^` `gM` `gN` `gE` `ga` `g8` `g#`
/// `g_` も [`g`] と同じく出さない）
const fn g_without_insert(prefix: &'static str, place: Place) -> Case {
    Case {
        // `ga` `g8` はオペレータのあとでは受け付けない
        unlisted: if matches!(place, Place::AfterOperator(_)) {
            "I ^ M N E # _"
        } else {
            "I ^ M N E a 8 # _"
        },
        ..case(prefix, Waiting::G(place))
    }
}

/// Visual モードの `g`: [`g_without_insert`] のほか、rot13 の `g?` と `gw` もキーガイドに出さない
const fn g_in_visual(prefix: &'static str) -> Case {
    Case {
        unlisted: "I ? w ^ M N E a 8 P # _",
        ..case(prefix, Waiting::G(Place::Visual))
    }
}

const fn operator(prefix: &'static str, operator: Operator) -> Case {
    Case {
        exhaustive: false,
        ..case(prefix, Waiting::Operator(operator))
    }
}

const CASES: &[Case] = &[
    g("g"),
    g("2g"),
    g_in_visual("vg"),
    g_in_visual("Vg"),
    g_without_insert("dg", Place::AfterOperator(Operator::Delete)),
    g_without_insert("gug", Place::AfterOperator(Operator::Lowercase)),
    g_without_insert("gUg", Place::AfterOperator(Operator::Uppercase)),
    g_without_insert("g~g", Place::AfterOperator(Operator::ToggleCase)),
    Case {
        // rot13 は `g` のあとのキーガイドに出さない（表の説明）ので、`g?g?` の `?` も出ない
        unlisted: "I ? ^ M N E # _",
        ..case("g?g", Waiting::G(Place::AfterOperator(Operator::Rot13)))
    },
    g_without_insert("gqg", Place::AfterOperator(Operator::Format)),
    Case {
        // `gw` も `g` のあとのキーガイドに出さないので、`gwgw` の `w` も出ない
        unlisted: "I w ^ M N E # _",
        ..case(
            "gwg",
            Waiting::G(Place::AfterOperator(Operator::FormatKeepCursor)),
        )
    },
    case("Z", Waiting::Close),
    case("z", Waiting::Scroll(Place::Normal)),
    case("vz", Waiting::Scroll(Place::Visual)),
    case("zq", Waiting::PlaceAtMatches),
    operator("d", Operator::Delete),
    operator("2d", Operator::Delete),
    operator("d2", Operator::Delete),
    operator("\"ad", Operator::Delete),
    operator("y", Operator::Yank),
    operator("c", Operator::Change),
    operator(">", Operator::Indent),
    operator("<", Operator::Outdent),
    operator("gu", Operator::Lowercase),
    operator("gU", Operator::Uppercase),
    operator("g~", Operator::ToggleCase),
    operator("g?", Operator::Rot13),
    operator("gq", Operator::Format),
    operator("gw", Operator::FormatKeepCursor),
    case("di", Waiting::TextObject),
    case("ya", Waiting::TextObject),
    case("vi", Waiting::TextObject),
    case("va", Waiting::TextObject),
    Case {
        // Vim にはあるが zz が持たないレジスタ。選べるが、使うと E354 になるので出さない
        unlisted: "# =",
        ..case("\"", Waiting::Register)
    },
    case("m", Waiting::SetMark),
    Case {
        // 最後に Insert モードを抜けた位置（`gi` が使う印）。`gi` をキーガイドに出しているので出さない
        unlisted: "^",
        ..case("'", Waiting::JumpMark)
    },
    Case {
        unlisted: "^",
        ..case("`", Waiting::JumpMark)
    },
    Case {
        unlisted: "^",
        ..case("d'", Waiting::JumpMark)
    },
    case("q", Waiting::Record),
    Case {
        // `@A` は `@a` と同じ
        unlisted: "A-Z",
        ..case("@", Waiting::Play)
    },
    case("]", Waiting::Bracket(Direction::Forward, Place::Normal)),
    case("[", Waiting::Bracket(Direction::Backward, Place::Normal)),
    case("v[", Waiting::Bracket(Direction::Backward, Place::Visual)),
    case(
        "d]",
        Waiting::Bracket(Direction::Forward, Place::AfterOperator(Operator::Delete)),
    ),
];

/// どのキーも何かが起きるようにしたテキスト（カーソルは `|`）。引用符・括弧・タグの中、山括弧の中、字下げのある行、
/// 引用符の外の括弧の中（`[(` `])` などは引用符の中からは外の括弧を探さない。Neovim と同じ）
pub(in crate::vim) const TEXTS: &[&str] = &[
    "First line here.\n<a>{ [ ( \"x 'y `z wW|wW zz` y' x\" ) ] }</a> One. Two words here.\nthird Line\n\nnext paragraph\nlast\n",
    "top\n    some <fo|O bar> baz\nbottom\n",
    "f(a {b |c} d)\n",
];

/// 印・マクロ・直前の選択・直前の検索・変更の一覧を用意して、`prefix` を打ったところ
fn waiting_harness(text: &str, prefix: &str) -> Harness {
    let mut harness = Harness::new(text);
    // 直前の選択（`gv`。`'<` `'>` で飛んで動くよう、カーソルの前後にまたがる）
    harness.keys("hvll<Esc>h");
    let memory = &mut harness.vim.memory;
    for name in ('a'..='z').chain(['\'', '^']) {
        memory.marks.insert(name, Mark { line: 0, column: 1 });
    }
    for name in 'a'..='z' {
        let step = ReplayStep::Key(KeyInput::plain(Key::Char('l'), Millis(0)));
        memory.macros.insert(name, vec![step]);
    }
    memory.last_macro = Some('a');
    // 置いたカーソル（`]C` `[C` が動き、`Q` が外し、`gQ` が知らせる）と前の組
    memory.placed = PlacedCursors::new([0, 3]).unwrap();
    memory.last_placed = Some(LastPlaced {
        cursors: PlacedCursors::new([1]).unwrap(),
        main: 1,
    });
    memory.last_ex = Some("2".to_string());
    // 直前の検索（`gn`）
    memory.last_search = Some(LastSearch {
        pattern: "e".to_string(),
        direction: crate::pattern::Direction::Forward,
        smart_case: SmartCase::Applies,
        highlight: Highlight::Shown,
        source: SearchSource::Typed,
    });
    let register = Register {
        text: "x".to_string(),
        kind: RegisterKind::Charwise,
    };
    memory.registers.unnamed = Some(register.clone());
    memory.registers.yanked = Some(register.clone());
    memory.registers.clipboard = Some(register.clone());
    for name in 'a'..='z' {
        memory.registers.named.insert(name, register.clone());
    }
    harness.changes = vec![0, 2];
    harness.keys(prefix);
    harness
}

/// 比べるもの（`.` の記録は、キーを打つだけで変わるので除く）
fn memory_without_recording(harness: &Harness) -> Memory {
    Memory {
        recording: None,
        ..harness.vim.memory.clone()
    }
}

/// 待ちで `press` を打つと受け付けるか。受け付けないとは、打ちかけを捨てるだけで何も変わらないこと
/// （モード・覚えているもの・テキスト・選択が同じで、エディタへの依頼もない。誤りの知らせだけなら受け付けていない）。
/// キーの割り当ての表のテストも使う
pub(in crate::vim) fn accepts(text: &str, prefix: &str, press: (Key, Modifier)) -> bool {
    let mut harness = waiting_harness(text, prefix);
    let before = (
        harness.vim.mode.clone(),
        memory_without_recording(&harness),
        harness.marked(),
        harness.selection.clone(),
        harness.others.len(),
    );
    let messages = harness.messages.len();
    harness.press(press, 10);
    let after = (
        harness.vim.mode.clone(),
        memory_without_recording(&harness),
        harness.marked(),
        harness.selection.clone(),
        harness.others.len(),
    );
    let only_complained = harness.messages.len() == messages || harness.vim.failed;
    let rejected = harness.vim.pending.is_idle() && before == after && only_complained;
    !rejected
}

fn accepted_somewhere(prefix: &str, key: char) -> bool {
    TEXTS
        .iter()
        .any(|text| accepts(text, prefix, (Key::Char(key), Modifier::None)))
}

/// 表の書き方（空白で区切る。`a-z` は範囲）を、1 文字ずつのキーにする
fn expand(keys: &str) -> Vec<char> {
    keys.split(' ')
        .flat_map(|token| {
            if token == "Space" {
                return vec![' '];
            }
            let chars: Vec<char> = token.chars().collect();
            if let [from, '-', to] = chars[..] {
                return (from..=to).collect();
            }
            assert_eq!(chars.len(), 1, "{keys:?}: {token:?}");
            chars
        })
        .collect()
}

fn listed(hints: &KeyGuide) -> Vec<char> {
    hints
        .entries
        .iter()
        .flat_map(|entry| expand(&entry.keys))
        .collect()
}

#[test]
fn each_prefix_waits_as_expected() {
    for case in CASES {
        for text in TEXTS {
            let harness = waiting_harness(text, case.prefix);
            assert_eq!(harness.vim.waiting(), Some(case.waiting), "{}", case.prefix);
        }
    }
}

#[test]
fn every_listed_key_is_accepted_by_the_engine() {
    for case in CASES {
        for key in listed(&case.waiting.guide(keymap::VIM, &Leader::default())) {
            assert!(
                accepted_somewhere(case.prefix, key),
                "{} のあとの {key:?} は表にあるのに、エンジンが受け付けない",
                case.prefix
            );
        }
    }
}

#[test]
fn every_accepted_ascii_key_is_listed() {
    for case in CASES.iter().filter(|case| case.exhaustive) {
        let listed: BTreeSet<char> = listed(&case.waiting.guide(keymap::VIM, &Leader::default()))
            .into_iter()
            .collect();
        let unlisted: BTreeSet<char> = if case.unlisted.is_empty() {
            BTreeSet::new()
        } else {
            expand(case.unlisted).into_iter().collect()
        };
        assert!(listed.is_disjoint(&unlisted), "{}", case.prefix);
        for key in ' '..='~' {
            let accepted = accepted_somewhere(case.prefix, key);
            if unlisted.contains(&key) {
                assert!(
                    accepted,
                    "{} のあとの {key:?} は「受け付けるが出さない」としたのに、受け付けない",
                    case.prefix
                );
            } else if !listed.contains(&key) {
                assert!(
                    !accepted,
                    "{} のあとの {key:?} をエンジンが受け付けるのに、表にない",
                    case.prefix
                );
            }
        }
    }
}

#[test]
fn nothing_is_hinted_when_not_waiting_for_a_continuation() {
    // 何も打っていない・回数だけ・レジスタを選んだだけ・Visual モードに入っただけ
    for prefix in ["", "2", "\"a", "v", "V", "<C-v>", "v2"] {
        let harness = waiting_harness(TEXTS[0], prefix);
        assert_eq!(harness.vim.waiting(), None, "{prefix:?}");
    }
    // 次の 1 文字なら何でもよい待ち
    // オペレータのあとの `z` も、次のキーが何でも打ちかけごと捨てるだけ
    for prefix in ["r", "f", "F", "t", "T", "df", "vt", "dz", "2dz", "gUz"] {
        let harness = waiting_harness(TEXTS[0], prefix);
        assert!(!harness.vim.pending.is_idle(), "{prefix:?}");
        assert_eq!(harness.vim.waiting(), None, "{prefix:?}");
    }
    // 待ちを終えた・やめた
    for prefix in ["gg", "g<Esc>", "d<Esc>", "dd", "\"<Esc>", "vi<Esc>"] {
        let harness = waiting_harness(TEXTS[0], prefix);
        assert_eq!(harness.vim.waiting(), None, "{prefix:?}");
    }
}

#[test]
fn nothing_is_hinted_while_typing_text_or_a_command() {
    // Insert・置換モード
    for prefix in ["i", "ig", "a\"", "R", "Rd", "cw"] {
        let harness = waiting_harness(TEXTS[0], prefix);
        assert_eq!(harness.vim.waiting(), None, "{prefix:?}");
    }
    // コマンドライン・検索
    for prefix in [":", "/", "?", "d/"] {
        let harness = waiting_harness(TEXTS[0], prefix);
        assert_eq!(harness.mode(), ModeKind::CommandLine, "{prefix:?}");
        assert_eq!(harness.vim.waiting(), None, "{prefix:?}");
    }
}

/// 帯に収まる数で、同じキーを 2 度出さず、説明が空でない
#[test]
fn each_list_is_short_and_has_no_duplicate_keys() {
    for case in CASES {
        let hints = case.waiting.guide(keymap::VIM, &Leader::default());
        assert!(!hints.entries.is_empty(), "{}", case.prefix);
        assert!(hints.entries.len() <= 20, "{}", case.prefix);
        let keys = listed(&hints);
        let unique: BTreeSet<char> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len(), "{}: {keys:?}", case.prefix);
        for entry in &hints.entries {
            assert!(!entry.description.is_empty(), "{}", entry.keys);
        }
    }
}

/// 代表的なものだけを出す待ち（オペレータのあと）にだけ、一言を添える
#[test]
fn only_operator_lists_carry_a_note() {
    for case in CASES {
        let noted = case
            .waiting
            .guide(keymap::VIM, &Leader::default())
            .note
            .is_some();
        assert_eq!(noted, !case.exhaustive, "{}", case.prefix);
    }
}

// ---- 中身つきの行 ----

/// `prefix` を打ったあとのキーガイド
fn hints_after(harness: &mut Harness, prefix: &str) -> KeyGuide {
    harness.keys(prefix);
    harness.vim.key_guide(&harness.text).expect("waiting")
}

fn contents(hints: &KeyGuide) -> Vec<(char, &str)> {
    let rows = hints.contents.iter();
    rows.map(|row| (row.key, row.text.as_str())).collect()
}

fn register(text: &str) -> Register {
    Register {
        text: text.to_string(),
        kind: RegisterKind::Charwise,
    }
}

#[test]
fn registers_with_contents_are_listed_before_the_table() {
    let mut harness = Harness::new("|one two\nthree\n");
    harness.keys("\"ayyj\"byw");
    let hints = hints_after(&mut harness, "\"");
    // 名前のないレジスタは最後に書いたもの。`"0` とクリップボードは、名前を付けたヤンクでは変わらない
    assert_eq!(
        contents(&hints),
        [('"', "three"), ('a', "one two↵"), ('b', "three")]
    );
    assert_eq!(hints.more, 0);
    // 表はそのまま後ろに残る
    assert_eq!(
        hints.entries,
        Waiting::Register
            .guide(keymap::VIM, &Leader::default())
            .entries
    );
}

#[test]
fn the_yank_register_and_the_known_clipboard_are_listed() {
    let mut harness = Harness::new("|one two\n");
    harness.keys("yw");
    let hints = hints_after(&mut harness, "\"");
    assert_eq!(
        contents(&hints),
        [('"', "one "), ('0', "one "), ('+', "one ")]
    );
}

/// 読むだけのレジスタは、中身があれば最後に `:reg` と同じ順（`.` `:` `%` `/`）で出す。`"/` は Vim の書き方
#[test]
fn read_only_registers_are_listed_last() {
    let settings = crate::vim::Settings {
        file_name: Some("/w/a.md".to_string()),
        ..crate::vim::Settings::default()
    };
    let mut harness = Harness::with_settings("|one\n", settings);
    harness.keys("ixy<Esc>*:s/o/O/<CR>");
    let hints = hints_after(&mut harness, "\"");
    assert_eq!(
        contents(&hints),
        [('.', "xy"), (':', "s/o/O/"), ('%', "/w/a.md"), ('/', "o")]
    );
    // 空の入力（`i<Esc>`）は出さない
    let mut harness = Harness::new("|one\n");
    harness.keys("i<Esc>");
    let hints = hints_after(&mut harness, "\"");
    assert_eq!(contents(&hints), []);
}

#[test]
fn nothing_remembered_leaves_only_the_table() {
    for prefix in ["\"", "'", "`", "@", "d'"] {
        let mut harness = Harness::new("|one\n");
        let hints = hints_after(&mut harness, prefix);
        let waiting = harness.vim.waiting().expect("waiting");
        assert_eq!(
            hints,
            waiting.guide(keymap::VIM, &Leader::default()),
            "{prefix}"
        );
        assert!(hints.contents.is_empty(), "{prefix}");
    }
}

#[test]
fn empty_registers_and_macros_are_not_listed() {
    let mut harness = Harness::new("|one\n");
    let memory = &mut harness.vim.memory;
    memory.registers.unnamed = Some(register(""));
    memory.registers.named.insert('a', register(""));
    memory.registers.named.insert('b', register("kept"));
    memory.macros.insert('a', Vec::new());
    assert_eq!(contents(&hints_after(&mut harness, "\"")), [('b', "kept")]);
    harness.keys("<Esc>");
    assert_eq!(contents(&hints_after(&mut harness, "@")), []);
}

/// 中身つきの行は、レジスタ・印・マクロの待ちだけ（印を付ける `m` と記録先の `q` は表のまま）
#[test]
fn other_waits_have_no_contents() {
    for case in CASES {
        let harness = waiting_harness(TEXTS[0], case.prefix);
        let hints = harness.vim.key_guide(&harness.text).expect("waiting");
        let with_contents = matches!(
            case.waiting,
            Waiting::Register | Waiting::JumpMark | Waiting::Play
        );
        assert_eq!(!hints.contents.is_empty(), with_contents, "{}", case.prefix);
        assert_eq!(
            hints.entries,
            case.waiting.guide(keymap::VIM, &Leader::default()).entries
        );
        assert_eq!(
            hints.note,
            case.waiting.guide(keymap::VIM, &Leader::default()).note
        );
    }
}

#[test]
fn not_waiting_has_no_hints() {
    let harness = waiting_harness(TEXTS[0], "\"a");
    assert_eq!(harness.vim.key_guide(&harness.text), None);
}

#[test]
fn preview_replaces_line_breaks_tabs_and_control_characters() {
    assert_eq!(preview("a\nb\tc"), "a↵b→c");
    assert_eq!(preview("a\r\nb"), "a↵b");
    assert_eq!(preview("a\u{1b}b\u{7f}"), "a·b·");
    assert_eq!(preview(""), "");
}

#[test]
fn preview_is_cut_to_the_width_with_an_ellipsis() {
    let exact = "a".repeat(PREVIEW_WIDTH);
    assert_eq!(preview(&exact), exact);
    let long = "a".repeat(PREVIEW_WIDTH + 1);
    assert_eq!(
        preview(&long),
        format!("{}…", "a".repeat(PREVIEW_WIDTH - 1))
    );
    // 置き換えた文字も 1 桁と数える
    let lines = "ab\n".repeat(20);
    assert_eq!(preview(&lines), format!("{}ab…", "ab↵".repeat(9)));
}

#[test]
fn preview_counts_full_width_characters_as_two() {
    let exact = "あ".repeat(PREVIEW_WIDTH / 2);
    assert_eq!(preview(&exact), exact);
    // 1 文字多いと、`…` の分を空けるために 2 文字減る（全角の途中では切らない）
    let long = "あ".repeat(PREVIEW_WIDTH / 2 + 1);
    let cut = preview(&long);
    assert_eq!(cut, format!("{}…", "あ".repeat(PREVIEW_WIDTH / 2 - 1)));
    assert_eq!(display_width(&cut), PREVIEW_WIDTH - 1);
    // 半角 1 つのあとの全角
    let mixed = format!("a{long}");
    assert_eq!(preview(&mixed), format!("a{}…", "あ".repeat(14)));
}

#[test]
fn preview_never_splits_a_grapheme_cluster() {
    // 家族の絵文字（ZWJ でつないだ 1 つの書記素クラスタ）
    let family = "👨\u{200d}👩\u{200d}👧";
    let text = family.repeat(40);
    let cut = preview(&text);
    let kept = cut.strip_suffix('…').expect("cut");
    assert_ne!(kept, "");
    assert_eq!(kept, family.repeat(kept.len() / family.len()));
}

/// [`preview`] の置き換えと同じもの（テストの見本）
fn replaced(grapheme: &str) -> &str {
    match grapheme {
        "\n" => "↵",
        "\t" => "→",
        "\u{1b}" => "·",
        other => other,
    }
}

proptest! {
    /// どんな文字列でも、幅は上限以下で、制御文字は残らない。切るのは収まらないときだけで、残すのは先頭
    #[test]
    fn preview_fits_the_width_and_has_no_control_characters(
        text in "[a-cあ😀\\n\\t\u{1b}\u{301}\u{200d} ]{0,60}",
    ) {
        let shown = preview(&text);
        prop_assert!(display_width(&shown) <= PREVIEW_WIDTH, "{shown:?}");
        let control = shown.chars().any(char::is_control);
        prop_assert!(!control);
        let whole: String = text.graphemes(true).map(replaced).collect();
        if let Some(kept) = shown.strip_suffix('…') {
            prop_assert!(display_width(&whole) > PREVIEW_WIDTH);
            prop_assert!(whole.starts_with(kept));
        } else {
            prop_assert_eq!(&shown, &whole);
        }
    }
}

/// 大きなレジスタでも、結果は先頭だけで決まる
#[test]
fn preview_of_a_large_register_depends_only_on_its_head() {
    let head = "x".repeat(PREVIEW_WIDTH + 1);
    let large = format!("{head}{}", "y\n".repeat(100_000));
    assert_eq!(preview(&large), preview(&head));
}

#[test]
fn marks_are_listed_with_the_line_number_and_the_head_of_the_line() {
    let mut harness = Harness::new("|first\n    second line\n\tthird\n");
    harness.keys("jmajmbgg");
    for prefix in ["'", "`", "d'"] {
        let hints = hints_after(&mut harness, prefix);
        // `'` は `gg` で飛ぶ前の位置。行頭の空白は出さない
        assert_eq!(
            contents(&hints),
            [
                ('\'', "3: third"),
                ('a', "2: second line"),
                ('b', "3: third")
            ],
            "{prefix}"
        );
        assert_eq!(
            hints.entries,
            Waiting::JumpMark
                .guide(keymap::VIM, &Leader::default())
                .entries
        );
        harness.keys("<Esc>");
    }
}

/// `gi` が使う印（`^`）も、置いてあれば出す
#[test]
fn the_mark_where_insert_mode_was_left_is_listed() {
    let mut harness = Harness::new("|first\nsecond\n");
    harness.keys("ji<Esc>");
    assert_eq!(
        contents(&hints_after(&mut harness, "'")),
        [('^', "2: second")]
    );
}

/// なくなった行の印は、飛ぶ先と同じ最後の行。長い行は切り詰める
#[test]
fn a_mark_past_the_end_shows_the_last_line_and_long_lines_are_cut() {
    let long = "あ".repeat(40);
    let mut harness = Harness::new(&format!("|a\nb\n{long}"));
    let mark = Mark {
        line: 99,
        column: 0,
    };
    harness.vim.memory.marks.insert('z', mark);
    let hints = hints_after(&mut harness, "'");
    let expected = format!("3: {}…", "あ".repeat(14));
    assert_eq!(contents(&hints), [('z', expected.as_str())]);
}

/// 行や全体を丸ごと取り出した回数と、取り出した範囲のいちばん長いものを覚えるテキスト
/// （とても長い 1 行で重くならないことを確かめる）
struct HeadOnly {
    buffer: StringText,
    whole_reads: Cell<usize>,
    longest_slice: Cell<usize>,
}

impl TextSource for HeadOnly {
    fn len(&self) -> usize {
        self.buffer.len()
    }

    fn line_count(&self) -> usize {
        self.buffer.line_count()
    }

    fn line_start(&self, line: usize) -> usize {
        self.buffer.line_start(line)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.buffer.line_of(offset)
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        self.whole_reads.set(self.whole_reads.get() + 1);
        self.buffer.line(line)
    }

    fn slice(&self, range: Range<usize>) -> String {
        let longest = self.longest_slice.get().max(range.len());
        self.longest_slice.set(longest);
        self.buffer.slice(range)
    }

    fn whole(&self) -> Cow<'_, str> {
        self.whole_reads.set(self.whole_reads.get() + 1);
        self.buffer.whole()
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.buffer.is_char_boundary(offset)
    }
}

#[test]
fn a_mark_on_a_huge_line_reads_only_its_head() {
    let huge = format!("short\n  {}\nlast\n", "あいう ".repeat(200_000));
    let mut harness = Harness::new("|a\n");
    for (name, line) in [('a', 0), ('b', 1), ('c', 2), ('d', 3)] {
        let mark = Mark { line, column: 0 };
        harness.vim.memory.marks.insert(name, mark);
    }
    harness.keys("'");
    let text = HeadOnly {
        buffer: StringText::new(huge),
        whole_reads: Cell::new(0),
        longest_slice: Cell::new(0),
    };
    let hints = harness.vim.key_guide(&text).expect("waiting");
    assert_eq!(
        contents(&hints),
        [
            ('a', "1: short"),
            ('b', "2: あいう あいう あいう あいう …"),
            ('c', "3: last"),
            ('d', "4: "),
        ]
    );
    assert_eq!(text.whole_reads.get(), 0);
    assert!(text.longest_slice.get() <= 256, "{:?}", text.longest_slice);
}

#[test]
fn macros_are_listed_as_the_keys_that_were_typed() {
    let mut harness = Harness::new("|one\ntwo\nthree\n");
    harness.keys("qaihello <Esc>jq");
    harness.keys("qbq");
    harness.keys("qc<C-v>j<Esc>:");
    harness.command_line("s/o/0/");
    harness.keys("q");
    let hints = hints_after(&mut harness, "@");
    assert_eq!(
        contents(&hints),
        [
            ('a', "ihello <Esc>j"),
            ('c', "<C-v>j<Esc>:s/o/0/<CR>"),
            (':', "s/o/0/"),
        ]
    );
    assert_eq!(
        hints.entries,
        Waiting::Play.guide(keymap::VIM, &Leader::default()).entries
    );
}

#[test]
fn a_long_macro_is_cut() {
    let mut harness = Harness::new("|one\n");
    let typed = ReplayStep::Typed("x".repeat(100_000));
    let key = ReplayStep::Key(KeyInput::plain(Key::Char('i'), Millis(0)));
    let escape = ReplayStep::Key(KeyInput::plain(Key::Escape, Millis(0)));
    let steps = vec![key, typed, escape];
    let steps = std::iter::repeat_n(steps, 1000).flatten().collect();
    harness.vim.memory.macros.insert('a', steps);
    let hints = hints_after(&mut harness, "@");
    let expected = format!("i{}…", "x".repeat(PREVIEW_WIDTH - 2));
    assert_eq!(contents(&hints), [('a', expected.as_str())]);
}

/// 切り詰めたあとの幅に足りる分までは書く（足りないうちに書くのをやめない）
#[test]
fn a_macro_is_written_far_enough_to_fill_the_width() {
    // 全角の文字は 3 バイトで 2 桁。バイトの数ではなく、幅を超えるまで書いてから切る
    let wide = ReplayStep::Key(KeyInput::plain(Key::Char('あ'), Millis(0)));
    let steps: Vec<ReplayStep> = std::iter::repeat_n(wide, 20).collect();
    let expected = format!("{}…", "あ".repeat(PREVIEW_WIDTH / 2 - 1));
    assert_eq!(preview(&typed_keys(&steps)), expected);
    // 打った文字は幅より 1 文字多く取る（ちょうど幅の分だけ取ると、切り詰めの印が付かない）
    let steps = [ReplayStep::Typed("x".repeat(PREVIEW_WIDTH + 10))];
    let expected = format!("{}…", "x".repeat(PREVIEW_WIDTH - 1));
    assert_eq!(preview(&typed_keys(&steps)), expected);
}

#[test]
fn special_keys_are_written_the_vim_way() {
    let key = |key, modifier| {
        ReplayStep::Key(KeyInput {
            key,
            modifier,
            at: Millis(0),
        })
    };
    let steps = [
        key(Key::Char('x'), Modifier::None),
        key(Key::Char('r'), Modifier::Control),
        key(Key::Enter, Modifier::None),
        key(Key::Backspace, Modifier::None),
        key(Key::Tab, Modifier::None),
        key(Key::Left, Modifier::Shift),
        key(Key::Up, Modifier::None),
        ReplayStep::Cancelled,
    ];
    assert_eq!(typed_keys(&steps), "x<C-r><CR><BS><Tab><S-Left><Up><Esc>");
}

/// 中身のあるものが多いときは、上限の 1 つ手前まで出して、残りの件数を数える。表と合わせても 20 行まで
#[test]
fn too_many_contents_are_cut_and_the_rest_is_counted() {
    // 名前のないレジスタ + `"0` + `a`〜`z` + クリップボード + `":` + `"/` = 31
    let harness = waiting_harness(TEXTS[0], "\"");
    let hints = harness.vim.key_guide(&harness.text).expect("waiting");
    assert_eq!(hints.contents.len(), CONTENT_ROWS - 1);
    assert_eq!(hints.more, 31 - (CONTENT_ROWS - 1));
    let keys: String = hints.contents.iter().map(|row| row.key).collect();
    assert_eq!(keys, "\"0abcdefghi");
    for case in CASES {
        let harness = waiting_harness(TEXTS[0], case.prefix);
        let hints = harness.vim.key_guide(&harness.text).expect("waiting");
        let rows = hints.contents.len() + usize::from(hints.more > 0) + hints.entries.len();
        assert!(rows <= 20, "{}: {rows}", case.prefix);
    }
}

/// ちょうど上限の数なら、すべて出す（残りの件数の行に 1 行を使わない）
#[test]
fn exactly_the_limit_is_listed_in_full() {
    let mut harness = Harness::new("|one\n");
    let registers = &mut harness.vim.memory.registers;
    for name in ('a'..='z').take(CONTENT_ROWS) {
        registers.named.insert(name, register("x"));
    }
    let hints = hints_after(&mut harness, "\"");
    assert_eq!((hints.contents.len(), hints.more), (CONTENT_ROWS, 0));
    harness.keys("<Esc>");
    let registers = &mut harness.vim.memory.registers;
    registers.named.insert('z', register("x"));
    let hints = hints_after(&mut harness, "\"");
    assert_eq!((hints.contents.len(), hints.more), (CONTENT_ROWS - 1, 2));
}

/// 中身つきの行のキーも、その待ちで打てばエンジンが受け付ける（出し切れない分も含めて確かめる）
#[test]
fn every_key_with_contents_is_accepted_by_the_engine() {
    for case in CASES {
        let harness = waiting_harness(TEXTS[0], case.prefix);
        let file_name = Some("/w/a.md");
        let sources = sources(case.waiting, &harness.vim.memory, file_name);
        for (key, _) in sources {
            assert!(
                accepted_somewhere(case.prefix, key),
                "{} のあとの {key:?} は中身つきで出るのに、エンジンが受け付けない",
                case.prefix
            );
        }
    }
}
