//! 基本のキーの一覧（F1・`<Leader>?`）: 待ちがなくても、今の画面でよく使うキーを見出しつきの段に分けて並べる。
//!
//! 並べるもの（段の見出しと、行ごとの割り当て先と説明）はデータで持ち、キーは今の割り当てから引く
//! （割り当てを替えたら、替えたキーを出す。`<Leader>` に取られたキーのように今は効かない割り当て先は出さない）。
//! `<Leader>` の段は設定の `<Leader>` のキーとコマンドから作る。表表示の一覧も同じ作り方（[`build`]）で、
//! 割り当て先を表の言葉で書く（`app::table` の `vim_keys/guide.rs`）。

use std::borrow::Cow;

use super::{GuideEntry, GuideSection, KeyGuide};
use crate::pattern::Direction;
use crate::vim::CommandLineKind;
use crate::vim::keymap::{
    self, Binding, Bound, CharCommand, CharFind, CharFindStop, InsertAt, KeyCommand, Leader,
    Motion, Operator, Place, PutSide, VisualKind, key_name,
};

/// 一覧の 1 行: 割り当て先（この順にキーを並べる）と説明（英語の `crate::text!`）
pub(crate) struct Item<T: 'static> {
    targets: &'static [T],
    description: &'static str,
}

pub(crate) const fn item<T>(targets: &'static [T], description: &'static str) -> Item<T> {
    Item {
        targets,
        description,
    }
}

/// 一覧の段: 見出し（英語の `crate::text!`）と行
pub(crate) struct Section<T: 'static> {
    pub(crate) title: &'static str,
    pub(crate) items: &'static [Item<T>],
}

pub(crate) const MOVE: &str = crate::text!("Move");
pub(crate) const EDIT: &str = crate::text!("Edit");
pub(crate) const SELECT_AND_SEARCH: &str = crate::text!("Select and search");
const LEADER: &str = crate::text!("<Leader> (app commands)");

// テキストと表で同じ説明
pub(crate) const ARROWS: &str = crate::text!("Left / down / up / right");
pub(crate) const HALF_PAGE: &str = crate::text!("Half a screen down / up");
pub(crate) const OPERATORS: &str = crate::text!("Delete / change / copy, then a motion");
pub(crate) const PASTE: &str = crate::text!("Paste after / before");
pub(crate) const UNDO_REDO: &str = crate::text!("Undo / redo");
pub(crate) const MATCHES: &str = crate::text!("Next / previous match");
pub(crate) const EX: &str = crate::text!("Type an Ex command");

/// 一覧のあとに添える、閉じ方
pub(crate) const CLOSING: &str =
    crate::text!("Esc closes this list. Any other key closes it and works as usual");

const fn motion(motion: Motion) -> Bound {
    Bound::Motion(motion)
}

const fn command(command: KeyCommand) -> Bound {
    Bound::Command(command)
}

const fn find(stop: CharFindStop) -> Bound {
    Bound::Char(CharCommand::Find(CharFind {
        direction: Direction::Forward,
        stop,
    }))
}

const fn half_page(direction: Direction) -> Bound {
    command(KeyCommand::ScrollPage {
        half: true,
        direction,
    })
}

/// テキストの一覧（Normal で打つキー）
const TEXT: &[Section<Bound>] = &[
    Section {
        title: MOVE,
        items: &[
            item(
                &[
                    motion(Motion::Left),
                    motion(Motion::Down),
                    motion(Motion::Up),
                    motion(Motion::Right),
                ],
                ARROWS,
            ),
            item(
                &[
                    motion(Motion::WordForward { big: false }),
                    motion(Motion::WordBackward { big: false }),
                ],
                crate::text!("Next word / back a word"),
            ),
            item(
                &[motion(Motion::LineStart), motion(Motion::LineEnd)],
                crate::text!("Start / end of the line"),
            ),
            item(
                &[
                    motion(Motion::FirstLine(None)),
                    motion(Motion::LastLine(None)),
                ],
                crate::text!("First / last line"),
            ),
            item(
                &[
                    half_page(Direction::Forward),
                    half_page(Direction::Backward),
                ],
                HALF_PAGE,
            ),
            item(
                &[find(CharFindStop::On), find(CharFindStop::Before)],
                crate::text!("To a character on the line"),
            ),
        ],
    },
    Section {
        title: EDIT,
        items: &[
            item(
                &[
                    command(KeyCommand::Insert(InsertAt::Cursor)),
                    command(KeyCommand::Insert(InsertAt::After)),
                ],
                crate::text!("Insert before / after the cursor"),
            ),
            item(
                &[
                    command(KeyCommand::OpenLine(Direction::Forward)),
                    command(KeyCommand::OpenLine(Direction::Backward)),
                ],
                crate::text!("Open a line below / above and insert"),
            ),
            item(
                &[
                    Bound::Operator(Operator::Delete),
                    Bound::Operator(Operator::Change),
                    Bound::Operator(Operator::Yank),
                ],
                OPERATORS,
            ),
            item(
                &[command(KeyCommand::Operate(
                    Operator::Delete,
                    Motion::Right,
                ))],
                crate::text!("Delete the character"),
            ),
            item(
                &[
                    command(KeyCommand::Put(PutSide::After)),
                    command(KeyCommand::Put(PutSide::Before)),
                ],
                PASTE,
            ),
            item(
                &[command(KeyCommand::Undo), command(KeyCommand::Redo)],
                UNDO_REDO,
            ),
        ],
    },
    Section {
        title: SELECT_AND_SEARCH,
        items: &[
            item(
                &[
                    command(KeyCommand::Visual(VisualKind::Char)),
                    command(KeyCommand::Visual(VisualKind::Line)),
                    command(KeyCommand::Visual(VisualKind::Block)),
                ],
                crate::text!("Select characters / lines / a block"),
            ),
            item(
                &[
                    command(KeyCommand::CommandLine(CommandLineKind::SearchForward)),
                    command(KeyCommand::CommandLine(CommandLineKind::SearchBackward)),
                ],
                crate::text!("Search forward / backward"),
            ),
            item(
                &[
                    command(KeyCommand::SearchAgain { reversed: false }),
                    command(KeyCommand::SearchAgain { reversed: true }),
                ],
                MATCHES,
            ),
            item(&[command(KeyCommand::CommandLine(CommandLineKind::Ex))], EX),
        ],
    },
];

/// テキストの基本のキーの一覧
pub(crate) fn text(bindings: &[Binding], leader: &Leader) -> KeyGuide {
    build(TEXT, |&target| text_key(bindings, leader, target), leader)
}

/// 割り当て先 `target` に Normal で効くキー（表の順で初めのもの。`<Leader>` に取られたキーは除く）
fn text_key(bindings: &[Binding], leader: &Leader, target: Bound) -> Option<String> {
    bindings
        .iter()
        .filter(|binding| binding.bound == target && binding.places.contains(Place::Normal))
        .find(|binding| {
            keymap::lookup_with(bindings, leader, binding.lead, binding.chord, Place::Normal)
                == Some(target)
        })
        .map(|binding| key_name(binding.lead, binding.chord))
}

/// 段のデータから一覧を作る。行のキーは `key` が割り当て先ごとに引き（効くキーのない割り当て先は飛ばす。
/// どれもなければ行ごと出さない）、最後に `<Leader>` の段を足す
pub(crate) fn build<T>(
    sections: &[Section<T>],
    key: impl Fn(&T) -> Option<String>,
    leader: &Leader,
) -> KeyGuide {
    let mut sections: Vec<GuideSection> = sections
        .iter()
        .map(|section| GuideSection {
            title: section.title,
            entries: section
                .items
                .iter()
                .filter_map(|item| {
                    let keys: Vec<String> = item.targets.iter().filter_map(&key).collect();
                    (!keys.is_empty()).then(|| GuideEntry {
                        keys: Cow::Owned(keys.join(" ")),
                        description: item.description,
                    })
                })
                .collect(),
        })
        .chain(leader_section(leader))
        .collect();
    sections.retain(|section| !section.entries.is_empty());
    KeyGuide {
        contents: Vec::new(),
        more: 0,
        entries: Vec::new(),
        sections,
        note: Some(CLOSING),
    }
}

/// `<Leader>` の段: 設定の `<Leader>` のキーと、そのあとのキー（`Space f`）。`<Leader>` を使わないなら出さない
fn leader_section(leader: &Leader) -> Option<GuideSection> {
    leader.key?;
    let entries = leader
        .commands
        .iter()
        .filter_map(|command| {
            Some(GuideEntry {
                keys: Cow::Owned(leader.keys(command)?),
                description: command.label,
            })
        })
        .collect();
    Some(GuideSection {
        title: LEADER,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::CommandId;
    use crate::vim::keymap::{LeaderCommand, VIM, VimKey};

    /// 段ごとの（見出し、キーの並び）
    fn keys(guide: &KeyGuide) -> Vec<(&'static str, Vec<String>)> {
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

    fn space_leader() -> Leader {
        Leader {
            key: Some(VimKey::Char(' ')),
            commands: vec![
                LeaderCommand {
                    key: 'f',
                    command: CommandId::GoToFile,
                    label: "Go to File",
                },
                LeaderCommand {
                    key: '?',
                    command: CommandId::ToggleKeyGuide,
                    label: "Key Guide",
                },
            ],
        }
    }

    /// 既定の割り当てでは、段ごとにこのキー。`<Leader>` を使わなければ `<Leader>` の段はない
    #[test]
    fn the_text_overview_lists_the_basic_keys_by_section() {
        let guide = text(VIM, &Leader::default());
        assert_eq!(
            keys(&guide),
            [
                (
                    MOVE,
                    strings(&["h j k l", "w b", "0 $", "gg G", "Ctrl-D Ctrl-U", "f t"])
                ),
                (
                    EDIT,
                    strings(&["i a", "o O", "d c y", "x", "p P", "u Ctrl-R"])
                ),
                (
                    SELECT_AND_SEARCH,
                    strings(&["v V Ctrl-V", "/ ?", "n N", ":"])
                ),
            ]
        );
        assert!(guide.entries.is_empty() && guide.contents.is_empty());
        assert_eq!(guide.note, Some(CLOSING));
    }

    /// `<Leader>` の段は、設定の `<Leader>` のキーとそのあとのキー（`Space f`）。名前は設定から
    #[test]
    fn the_leader_section_uses_the_leader_key_of_the_settings() {
        let guide = text(VIM, &space_leader());
        let leader = guide.sections.last().expect("<Leader> の段");
        assert_eq!(leader.title, LEADER);
        let entries: Vec<(&str, &str)> = leader
            .entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .collect();
        assert_eq!(
            entries,
            [("Space f", "Go to File"), ("Space ?", "Key Guide")]
        );
        let comma = Leader {
            key: Some(VimKey::Char(',')),
            ..space_leader()
        };
        let guide = text(VIM, &comma);
        let leader = guide.sections.last().expect("<Leader> の段");
        assert_eq!(
            leader.entries.first().map(|entry| entry.keys.as_ref()),
            Some(", f")
        );
    }

    /// `<Leader>` に取られたキーは、もとの割り当て先の行に出さない（`x` を `<Leader>` にすると、`x` の行が消える）
    #[test]
    fn keys_taken_by_the_leader_are_not_listed() {
        let leader = Leader {
            key: Some(VimKey::Char('x')),
            ..space_leader()
        };
        let guide = text(VIM, &leader);
        let edit = guide
            .sections
            .iter()
            .find(|section| section.title == EDIT)
            .expect("編集の段");
        assert!(
            edit.entries.iter().all(|entry| entry.keys != "x"),
            "{edit:?}"
        );
        assert_eq!(
            guide
                .sections
                .last()
                .map(|section| section.entries[0].keys.as_ref()),
            Some("x f")
        );
    }
}
