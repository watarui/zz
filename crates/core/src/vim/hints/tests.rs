//! 案内の表が、エンジンが実際に受け付けるキーとずれていないことを確かめる。
//!
//! 待ちごとに、その待ちに入るキー（`g` `dg` `vi` …）を打ってから 1 文字を打ち、「受け付けない」
//! （打ちかけを捨てるだけで、何も変わらない）かどうかを見る。
//!
//! - 表のキーは、どれかのテキストで受け付ける
//! - 表にない ASCII の 1 文字は、どのテキストでも受け付けない（受け付けるのに表に出さないと決めたものは
//!   [`Case::unlisted`] に理由つきで書き、本当に受け付けることも確かめる）
//!
//! オペレータのあとは代表的なモーションだけを出すので、逆向き（表にないキー）は見ない。

use std::collections::BTreeSet;

use super::*;
use crate::vim::harness::Harness;
use crate::vim::state::{MacroStep, Mark, Memory};
use crate::vim::{Key, KeyInput, Millis, ModeKind, Modifier};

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

const fn operator(prefix: &'static str, operator: Operator) -> Case {
    Case {
        exhaustive: false,
        ..case(prefix, Waiting::Operator(operator))
    }
}

const CASES: &[Case] = &[
    case("g", Waiting::G(Place::Normal)),
    case("2g", Waiting::G(Place::Normal)),
    case("vg", Waiting::G(Place::Visual)),
    case("Vg", Waiting::G(Place::Visual)),
    case("dg", Waiting::G(Place::AfterOperator(Operator::Delete))),
    case("gug", Waiting::G(Place::AfterOperator(Operator::Lowercase))),
    case("gUg", Waiting::G(Place::AfterOperator(Operator::Uppercase))),
    case(
        "g~g",
        Waiting::G(Place::AfterOperator(Operator::ToggleCase)),
    ),
    case("Z", Waiting::Close),
    case("z", Waiting::Scroll),
    case("vz", Waiting::Scroll),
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
    case("di", Waiting::TextObject),
    case("ya", Waiting::TextObject),
    case("vi", Waiting::TextObject),
    case("va", Waiting::TextObject),
    Case {
        // Vim にはあるが zz が持たないレジスタ。選べるが、使うと E354 になるので出さない
        unlisted: "1-9 - . : / % # =",
        ..case("\"", Waiting::Register)
    },
    case("m", Waiting::SetMark),
    Case {
        // 最後に Insert モードを抜けた位置（`gi` が使う印）。`gi` を案内しているので出さない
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
    case("]", Waiting::Bracket(Direction::Forward)),
    case("[", Waiting::Bracket(Direction::Backward)),
    case("d]", Waiting::Bracket(Direction::Forward)),
];

/// どのキーも何かが起きるようにしたテキスト（カーソルは `|`）。引用符・括弧・タグの中、山括弧の中、字下げのある行
const TEXTS: &[&str] = &[
    "First line here.\n<a>{ [ ( \"x 'y `z wW|wW zz` y' x\" ) ] }</a> One. Two words here.\nthird Line\n\nnext paragraph\nlast\n",
    "top\n    some <fo|O bar> baz\nbottom\n",
];

/// 印・マクロ・直前の選択・変更の一覧を用意して、`prefix` を打ったところ
fn waiting_harness(text: &str, prefix: &str) -> Harness {
    let mut harness = Harness::new(text);
    // 直前の選択（`gv`）
    harness.keys("vl<Esc>h");
    let memory = &mut harness.vim.memory;
    for name in ('a'..='z').chain(['\'', '^']) {
        memory.marks.insert(name, Mark { line: 0, column: 1 });
    }
    for name in 'a'..='z' {
        let step = MacroStep::Key(KeyInput::plain(Key::Char('l'), Millis(0)));
        memory.macros.insert(name, vec![step]);
    }
    memory.last_macro = Some('a');
    memory.last_ex = Some("2".to_string());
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

/// 待ちで `key` を打つと受け付けるか。受け付けないとは、打ちかけを捨てるだけで何も変わらないこと
/// （モード・覚えているもの・テキスト・選択が同じで、エディタへの依頼もない。誤りの知らせだけなら受け付けていない）
fn accepts(text: &str, prefix: &str, key: char) -> bool {
    let mut harness = waiting_harness(text, prefix);
    let before = (
        harness.vim.mode.clone(),
        memory_without_recording(&harness),
        harness.marked(),
        harness.selection.clone(),
        harness.others.len(),
    );
    let messages = harness.messages.len();
    harness.press((Key::Char(key), Modifier::None), 10);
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
    TEXTS.iter().any(|text| accepts(text, prefix, key))
}

/// 表の書き方（空白で区切る。`a-z` は範囲）を、1 文字ずつのキーにする
fn expand(keys: &str) -> Vec<char> {
    keys.split(' ')
        .flat_map(|token| {
            let chars: Vec<char> = token.chars().collect();
            match chars[..] {
                [from, '-', to] => (from..=to).collect(),
                [key] => vec![key],
                _ => panic!("{keys:?} の {token:?} は 1 文字でも範囲でもない"),
            }
        })
        .collect()
}

fn listed(hints: &KeyHints) -> Vec<char> {
    hints
        .entries
        .iter()
        .flat_map(|entry| expand(entry.keys))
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
        for key in listed(&case.waiting.hints()) {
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
        let listed: BTreeSet<char> = listed(&case.waiting.hints()).into_iter().collect();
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
    for prefix in ["r", "f", "F", "t", "T", "df", "vt"] {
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
        assert_eq!(harness.mode(), ModeKind::Command, "{prefix:?}");
        assert_eq!(harness.vim.waiting(), None, "{prefix:?}");
    }
}

/// 帯に収まる数で、同じキーを 2 度出さず、説明が空でない
#[test]
fn each_list_is_short_and_has_no_duplicate_keys() {
    for case in CASES {
        let hints = case.waiting.hints();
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
        let noted = case.waiting.hints().note.is_some();
        assert_eq!(noted, !case.exhaustive, "{}", case.prefix);
    }
}
