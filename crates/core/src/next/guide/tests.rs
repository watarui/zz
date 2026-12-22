//! キーガイドのテスト: キーガイドに出すキーは打てて、待ちで打てるキーはキーガイドに出る（法則）。

use super::*;
use crate::command::CommandId;
use crate::key::Key;
use crate::next::command::RegisterName;
use crate::next::keymap::{Binding, GuideListing, LeaderCommand, Places, key};
use crate::next::parse::tests::{inputs, keymap, press, run};
use crate::next::parse::{CommandMode, Parsed, Recording, parse};

const MODES: [CommandMode; 4] = [
    CommandMode::Normal,
    CommandMode::Visual(VisualKind::Char),
    CommandMode::Visual(VisualKind::Line),
    CommandMode::Visual(VisualKind::Block),
];

/// キーガイドを出す打ちかけ（モードごとに、続きを待つものだけを使う）
const WAITS: &[&str] = &[
    "g", "z", "Z", "]", "[", "<Space>", "i", "a", "\"", "m", "'", "`", "q", "@", "d", "dg", "d]",
    "d[", "di", "gu", "gug", "gc", "gcg", "y", "c", ">",
];

fn context(keymap: &Keymap, mode: CommandMode) -> Context<'_> {
    Context {
        keymap,
        mode,
        recording: Recording::Stopped,
    }
}

/// 打ちかけと、そのキーガイド（途中で打ち終えた・続きを待たない・キーガイドを出さないなら `None`）
fn waiting(context: &Context, keys: &str) -> Option<(Pending, KeyGuide)> {
    let mut pending = Pending::default();
    for input in inputs(keys) {
        let Parsed::Incomplete(next) = parse(context, pending, input) else {
            return None;
        };
        pending = next;
    }
    Some((pending, guide(context, &pending)?))
}

/// キーガイドの行のキーを 1 文字ずつに分ける（`a-z` は範囲、`Space` は空白）
fn expand(keys: &str) -> Vec<char> {
    keys.split(' ')
        .flat_map(|token| {
            let chars: Vec<char> = token.chars().collect();
            match (token, chars.as_slice()) {
                ("Space", _) => vec![' '],
                (_, &[first, '-', last]) => (first..=last).collect(),
                _ => chars,
            }
        })
        .collect()
}

fn accepts(context: &Context, pending: Pending, ch: char) -> bool {
    matches!(
        parse(
            context,
            pending,
            press(Key::Char(ch), crate::key::Modifier::None)
        ),
        Parsed::Incomplete(_) | Parsed::Complete(_)
    )
}

/// キーガイドに出すキーは、その待ちで打つと受け付ける
#[test]
fn every_key_a_guide_lists_is_accepted() {
    let keymap = keymap();
    let mut refused = Vec::new();
    for mode in MODES {
        let context = context(&keymap, mode);
        for keys in WAITS {
            let Some((pending, guide)) = waiting(&context, keys) else {
                continue;
            };
            for entry in &guide.entries {
                for ch in expand(&entry.keys) {
                    if !accepts(&context, pending, ch) {
                        refused.push((mode, *keys, ch));
                    }
                }
            }
        }
    }
    assert_eq!(refused, [], "キーガイドに出すのに受け付けないキー");
}

/// 前置き・テキストオブジェクト・1 文字待ちのあとで受け付ける ASCII の文字は、キーガイドに出す（キーガイドに出さない
/// 行と、zz が持たないレジスタ `#` `=` を除く）。オペレータのあとは代表的なモーションだけを出すので見ない
#[test]
fn every_character_a_wait_accepts_is_listed() {
    let keymap = keymap();
    let mut unlisted = Vec::new();
    for mode in MODES {
        let context = context(&keymap, mode);
        for keys in WAITS {
            let Some((pending, guide)) = waiting(&context, keys) else {
                continue;
            };
            let Some(continuation) = pending.continuation() else {
                continue;
            };
            let listed: Vec<char> = guide
                .entries
                .iter()
                .flat_map(|entry| expand(&entry.keys))
                .collect();
            for ch in ' '..='~' {
                let excepted = match continuation {
                    Continuation::Lead(lead) => keymap.bindings.iter().any(|binding| {
                        binding.lead == Some(lead)
                            && binding.key == VimKey::Char(ch)
                            && binding.places.contains(pending.place(mode))
                            && binding.listing == GuideListing::Unlisted
                    }),
                    Continuation::Char(CharCommand::Register) => {
                        matches!(RegisterName::parse(ch), Some(RegisterName::Unsupported(_)))
                    }
                    Continuation::Char(_) | Continuation::Object(_) => false,
                };
                if accepts(&context, pending, ch) && !listed.contains(&ch) && !excepted {
                    unlisted.push((mode, *keys, ch));
                }
            }
        }
    }
    assert_eq!(unlisted, [], "受け付けるのにキーガイドに出さないキー");
}

/// 段ごとのキーの並び
fn section_keys(guide: &KeyGuide) -> Vec<(&'static str, Vec<String>)> {
    guide
        .sections
        .iter()
        .map(|section| {
            let keys = section.entries.iter().map(|entry| entry.keys.to_string());
            (section.title, keys.collect())
        })
        .collect()
}

fn strings(keys: &[&str]) -> Vec<String> {
    keys.iter().map(ToString::to_string).collect()
}

#[test]
fn the_overview_lists_the_basic_keys_by_section() {
    let guide = overview(&keymap());
    assert_eq!(
        section_keys(&guide),
        [
            (
                MOVE,
                strings(&["h j k l", "w b", "0 $", "gg G", "Ctrl-D Ctrl-U", "f t"])
            ),
            (
                EDIT,
                strings(&["i a", "o O", "d c y", "x", "p P", "u Ctrl-R", "."])
            ),
            (
                SELECT_AND_SEARCH,
                strings(&["v V Ctrl-V", "/ ?", "n N", ":"])
            ),
            (LEADER, strings(&["Space f"])),
        ]
    );
    assert_eq!(guide.note, Some(CLOSING));
}

#[test]
fn keys_taken_by_the_leader_are_not_in_the_overview() {
    let mut keymap = keymap();
    keymap.leader.key = Some(VimKey::Char('x'));
    let guide = overview(&keymap);
    let edit = guide
        .sections
        .iter()
        .find(|section| section.title == EDIT)
        .map(|section| section.entries.iter().map(|entry| entry.keys.to_string()));
    assert!(edit.is_some_and(|mut keys| keys.all(|keys| keys != "x")));
}

#[test]
fn the_overview_has_no_leader_section_without_a_leader_key() {
    let guide = overview(&Keymap::default());
    assert!(guide.sections.iter().all(|section| section.title != LEADER));
}

/// 別の表を渡すと、読むキーとキーガイドの両方が変わる
#[test]
fn another_table_changes_what_is_read_and_listed() {
    const OTHER: &[Binding] = &[
        key('x', Places::ALL, Bound::Motion(Motion::Left)),
        key('g', Places::ALL, Bound::Lead(Lead::G)),
        key('q', Places::ALL, Bound::Motion(Motion::Right)).after(Lead::G),
    ];
    let keymap = Keymap {
        bindings: OTHER,
        leader: Leader::default(),
    };
    let context = context(&keymap, CommandMode::Normal);
    assert_eq!(
        run(&context, "x"),
        Parsed::Complete(crate::next::command::Command {
            count: None,
            register: None,
            kind: CommandKind::Move(Motion::Left),
        })
    );
    let entries = waiting(&context, "g").map(|(_, guide)| guide.entries);
    assert_eq!(entries, Some(vec![entry("q", "Right")]));
}

#[test]
fn the_operator_guide_starts_with_the_whole_line() {
    let keymap = keymap();
    let context = context(&keymap, CommandMode::Normal);
    let guide = waiting(&context, "gu").map(|(_, guide)| guide);
    let first = guide.as_ref().and_then(|guide| guide.entries.first());
    assert_eq!(first, Some(&entry("u", "The whole line")));
    assert!(guide.is_some_and(|guide| guide.note.is_some()));
}

#[test]
fn the_object_guide_puts_keys_of_one_object_on_one_row() {
    let keymap = keymap();
    let context = context(&keymap, CommandMode::Normal);
    let entries = waiting(&context, "di").map(|(_, guide)| guide.entries);
    assert!(entries.is_some_and(|entries| entries.contains(&entry("( ) b", "Parentheses"))));
}

#[test]
fn nothing_is_listed_after_a_count_a_character_wait_or_dz() {
    let keymap = keymap();
    let context = context(&keymap, CommandMode::Normal);
    for keys in ["3", "\"a", "r", "f", "dz"] {
        assert!(
            matches!(run(&context, keys), Parsed::Incomplete(_)),
            "{keys}"
        );
        assert_eq!(waiting(&context, keys), None, "{keys}");
    }
}

#[test]
fn the_guide_after_the_leader_shows_sooner() {
    let keymap = keymap();
    let context = context(&keymap, CommandMode::Normal);
    let delays = ["<Space>", "g"].map(|keys| match run(&context, keys) {
        Parsed::Incomplete(pending) => Some(delay(pending.lead())),
        _ => None,
    });
    assert_eq!(delays, [Some(LEADER_GUIDE_DELAY), Some(KEY_GUIDE_DELAY)]);
}

#[test]
fn the_guide_after_the_leader_names_the_commands() {
    let mut keymap = keymap();
    keymap.leader.commands.push(LeaderCommand {
        key: 'k',
        command: CommandId::ShowKeys,
        label: "Keys",
    });
    let context = context(&keymap, CommandMode::Normal);
    let entries = waiting(&context, "<Space>").map(|(_, guide)| guide.entries);
    assert_eq!(
        entries,
        Some(vec![entry("f", "Go to File"), entry("k", "Keys")])
    );
}
