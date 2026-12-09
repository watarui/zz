//! Markdown のプレビューのキー（sans-IO）。
//!
//! プレビューでは文字を打たないので、Vim を使うときも使わないときも同じキーで読み進める。
//! 受け取らないキー（アプリのショートカットなど）は渡す。
//!
//! | キー | すること |
//! | --- | --- |
//! | `j` `Down` / `k` `Up` | 1 行ぶん下 / 上へ |
//! | `Ctrl-d` / `Ctrl-u` | 半画面下 / 上へ |
//! | `PageDown` `Ctrl-f` / `PageUp` `Ctrl-b` | 1 画面下 / 上へ |
//! | `gg` `Home` / `G` `End` | 先頭 / 末尾へ |
//! | `/` | 検索バーを開く（探すのは描いた文字） |
//! | `n` / `N` | 次 / 前の一致へ |
//! | `q` | プレビューをやめる（使い捨てのタブなら閉じる。決めるのは Shell） |
//! | `:` | Vim のコマンドラインを開く（Vim を使うときだけ） |
//! | `?` | キーガイド（このキーの一覧）を開く / 閉じる（帯はテキストと同じ。出すのは Shell） |
//! | `<Leader>`（既定は Space） | テキストと同じく、次の 1 文字でアプリのコマンドを呼ぶ（`<Leader>?` でキーガイド、`<Leader>m` でテキストへ） |
//!
//! キーの台帳の表（[`KEYS`]）から、キーガイドも作る: 一覧（[`key_guide_overview`]）は表をそのまま 1 段に、
//! `g` の待ち（[`PreviewKeys::key_guide`]）は表の `g` で始まるキー（`gg`）の続きを、`<Leader>` の待ちはテキストと同じ
//! コマンドの一覧を並べる。

pub mod blocks;

use std::borrow::Cow;

use crate::command::CommandId;
use crate::key::{Key, KeyInput, Modifier, Reaction};
use crate::pattern::Direction;
use crate::vim::keymap::{Leader, VimKey};
use crate::vim::{GuideEntry, GuideSection, KeyGuide, Place, Waiting, overview};

/// キーガイドを開く / 閉じるキー（`<Leader>` を使わないとき、ステータスバーの案内に出す。`<Leader>?` も効く）
pub const KEY_GUIDE_KEY: &str = "?";

/// キーの台帳での `<Leader>` の書き方（[`KEYS`]）
pub const LEADER_KEY: &str = "<Leader>";

/// キーの台帳とキーガイドに出す、プレビューのキー（キーと、何をするか。英語の `crate::text!`）。
/// どのキーも [`PreviewKeys::handle`] が受け取る（テストで見張る）
pub const KEYS: &[(&[&str], &str)] = &[
    (
        &["j", "k", "Down", "Up"],
        crate::text!("Scroll down / up a line"),
    ),
    (
        &["Ctrl-D", "Ctrl-U"],
        crate::text!("Scroll down / up half a screen"),
    ),
    (
        &["PageDown", "Ctrl-F", "PageUp", "Ctrl-B"],
        crate::text!("Scroll down / up a screen"),
    ),
    // `g` の待ちのキーガイドに `gg` だけを出せるよう、先頭と末尾は分けて書く
    (&["gg", "Home"], crate::text!("Go to the top")),
    (&["G", "End"], crate::text!("Go to the bottom")),
    (&["/"], crate::text!("Open the Find Bar")),
    (&["n", "N"], crate::text!("Next / previous match")),
    (
        &["q"],
        crate::text!("Back to the text (closes the Keys tab)"),
    ),
    (&[":"], crate::text!("Vim command line (with Vim on)")),
    (&[LEADER_KEY], crate::text!("App commands, as in the text")),
    (&[KEY_GUIDE_KEY], crate::text!("Key Guide")),
];

/// プレビューの基本のキーの一覧（F1・[`KEY_GUIDE_KEY`]）: キーの台帳と同じ表を、見出しつきの 1 段にする
/// （テキストの一覧と同じく、最後に閉じ方を添える）
#[must_use]
pub fn key_guide_overview() -> KeyGuide {
    let entries = KEYS
        .iter()
        .map(|(keys, description)| GuideEntry {
            keys: Cow::Owned(keys.join(" ")),
            description,
        })
        .collect();
    KeyGuide {
        sections: vec![GuideSection {
            title: crate::text!("Markdown preview"),
            entries,
        }],
        note: Some(overview::CLOSING),
        ..KeyGuide::listing(Vec::new(), None)
    }
}

/// `g` のあとに打てるキー: 表の `g` で始まるキー（`gg`）の続きと、その行の説明
fn after_g() -> Vec<GuideEntry> {
    KEYS.iter()
        .flat_map(|&(keys, description)| {
            keys.iter().filter_map(move |&key| {
                let rest = key.strip_prefix('g').filter(|rest| !rest.is_empty())?;
                Some(GuideEntry {
                    keys: Cow::Borrowed(rest),
                    description,
                })
            })
        })
        .collect()
}

/// プレビューの中で動かす向きと量
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    Down(Step),
    Up(Step),
    /// 先頭
    Top,
    /// 末尾
    Bottom,
}

/// キー 1 つで動かす量
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Line,
    HalfPage,
    /// 1 画面（前の画面の最後の数行は残す。残す量は Shell が決める）
    Page,
}

/// プレビューのキーで頼むこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewEffect {
    Scroll(Scroll),
    /// 検索バーを開く（`/`）
    Find,
    /// 次 / 前の一致へ（`n` / `N`）
    FindNext(Direction),
    /// プレビューをやめる（`q`）
    Leave,
    /// Vim のコマンドラインを開く（`:`）
    CommandLine,
    /// キーガイド（このキーの一覧）を開く / 閉じる（`?`）
    KeyGuide,
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー）
    RunApp(CommandId),
}

/// 打ちかけのキー（次のキーを待っている前置き）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Lead {
    #[default]
    None,
    /// `g`（次の `g` で先頭へ）
    G,
    /// `<Leader>`（次の 1 文字でアプリのコマンド）
    Leader,
}

/// プレビューのキーの状態（打ちかけの前置き）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PreviewKeys {
    lead: Lead,
}

impl PreviewKeys {
    /// キーを受け取る。受け取らないキーは [`Reaction::PassThrough`]。`leader` はテキストと同じ `<Leader>` の設定
    pub fn handle(&mut self, input: KeyInput, leader: &Leader) -> Reaction<PreviewEffect> {
        let lead = std::mem::take(&mut self.lead);
        let scroll = |scroll| Reaction::Handled(vec![PreviewEffect::Scroll(scroll)]);
        let plain = match (input.modifier, input.key) {
            (Modifier::None, Key::Char(ch)) => Some(VimKey::Char(ch)),
            _ => None,
        };
        if lead == Lead::Leader {
            // 割り当てのないキー（Esc も）は、打ちかけの `<Leader>` をやめるだけ
            let command = plain.and_then(|chord| leader.command(chord));
            return Reaction::Handled(command.map(PreviewEffect::RunApp).into_iter().collect());
        }
        if plain.is_some_and(|chord| leader.starts(chord, Place::Normal)) {
            self.lead = Lead::Leader;
            return Reaction::Handled(Vec::new());
        }
        match (input.modifier, input.key) {
            (Modifier::None, Key::Char('g')) if lead == Lead::G => scroll(Scroll::Top),
            (Modifier::None, Key::Char('g')) => {
                self.lead = Lead::G;
                Reaction::Handled(Vec::new())
            }
            (Modifier::None, Key::Char('j') | Key::Down) => scroll(Scroll::Down(Step::Line)),
            (Modifier::None, Key::Char('k') | Key::Up) => scroll(Scroll::Up(Step::Line)),
            (Modifier::Control, Key::Char('d')) => scroll(Scroll::Down(Step::HalfPage)),
            (Modifier::Control, Key::Char('u')) => scroll(Scroll::Up(Step::HalfPage)),
            (Modifier::None, Key::PageDown) | (Modifier::Control, Key::Char('f')) => {
                scroll(Scroll::Down(Step::Page))
            }
            (Modifier::None, Key::PageUp) | (Modifier::Control, Key::Char('b')) => {
                scroll(Scroll::Up(Step::Page))
            }
            (Modifier::None, Key::Home) => scroll(Scroll::Top),
            (Modifier::None, Key::Char('G') | Key::End) => scroll(Scroll::Bottom),
            (Modifier::None, Key::Char('/')) => Reaction::Handled(vec![PreviewEffect::Find]),
            (Modifier::None, Key::Char('n')) => {
                Reaction::Handled(vec![PreviewEffect::FindNext(Direction::Forward)])
            }
            (Modifier::None, Key::Char('N')) => {
                Reaction::Handled(vec![PreviewEffect::FindNext(Direction::Backward)])
            }
            (Modifier::None, Key::Char('q')) => Reaction::Handled(vec![PreviewEffect::Leave]),
            (Modifier::None, Key::Char(':')) => Reaction::Handled(vec![PreviewEffect::CommandLine]),
            (Modifier::None, Key::Char('?')) => Reaction::Handled(vec![PreviewEffect::KeyGuide]),
            // 打ちかけの `g` をやめる（`<Leader>` は上でやめる）
            (Modifier::None, Key::Escape) => Reaction::Handled(Vec::new()),
            _ => Reaction::PassThrough,
        }
    }

    /// 続きのキーを待っているなら、その待ち（`g` と `<Leader>` のあと。キーガイドを出すまでの間はテキストと同じ）
    #[must_use]
    pub const fn waiting(self) -> Option<Waiting> {
        match self.lead {
            Lead::None => None,
            Lead::G => Some(Waiting::G(Place::Normal)),
            Lead::Leader => Some(Waiting::Leader(Place::Normal)),
        }
    }

    /// 今の待ちで出すキーガイド（`g` のあとに打てるキーか、`<Leader>` のあとのコマンド）
    #[must_use]
    pub fn key_guide(self, leader: &Leader) -> Option<KeyGuide> {
        match self.waiting()? {
            Waiting::G(_) => Some(KeyGuide::listing(after_g(), None)),
            waiting => Some(waiting.guide(&[], leader)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::Millis;
    use crate::vim::keymap::LeaderCommand;

    fn key(key: Key) -> KeyInput {
        KeyInput::plain(key, Millis(0))
    }

    /// 既定の `<Leader>`（Space）と、そのあとの `?` `m`
    fn leader() -> Leader {
        let command = |key, command| LeaderCommand {
            key,
            command,
            label: "",
        };
        Leader {
            key: Some(VimKey::Char(' ')),
            commands: vec![
                command('?', CommandId::ToggleKeyGuide),
                command('m', CommandId::TogglePreview),
            ],
        }
    }

    fn press(keys: &mut PreviewKeys, input: KeyInput) -> Reaction<PreviewEffect> {
        keys.handle(input, &leader())
    }

    fn ctrl(ch: char) -> KeyInput {
        KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at: Millis(0),
        }
    }

    fn scrolls(keys: &mut PreviewKeys, input: KeyInput) -> Option<Scroll> {
        match press(keys, input) {
            Reaction::Handled(effects) => match effects.as_slice() {
                [PreviewEffect::Scroll(scroll)] => Some(*scroll),
                _ => None,
            },
            Reaction::PassThrough => None,
        }
    }

    #[test]
    fn moves_by_lines_pages_and_ends() {
        let mut keys = PreviewKeys::default();
        let mut scroll = |input| scrolls(&mut keys, input);
        assert_eq!(scroll(key(Key::Char('j'))), Some(Scroll::Down(Step::Line)));
        assert_eq!(scroll(key(Key::Down)), Some(Scroll::Down(Step::Line)));
        assert_eq!(scroll(key(Key::Char('k'))), Some(Scroll::Up(Step::Line)));
        assert_eq!(scroll(key(Key::Up)), Some(Scroll::Up(Step::Line)));
        assert_eq!(scroll(ctrl('d')), Some(Scroll::Down(Step::HalfPage)));
        assert_eq!(scroll(ctrl('u')), Some(Scroll::Up(Step::HalfPage)));
        assert_eq!(scroll(key(Key::PageDown)), Some(Scroll::Down(Step::Page)));
        assert_eq!(scroll(ctrl('f')), Some(Scroll::Down(Step::Page)));
        assert_eq!(scroll(key(Key::PageUp)), Some(Scroll::Up(Step::Page)));
        assert_eq!(scroll(ctrl('b')), Some(Scroll::Up(Step::Page)));
        assert_eq!(scroll(key(Key::Home)), Some(Scroll::Top));
        assert_eq!(scroll(key(Key::Char('G'))), Some(Scroll::Bottom));
        assert_eq!(scroll(key(Key::End)), Some(Scroll::Bottom));
    }

    #[test]
    fn gg_goes_to_the_top_and_other_keys_cancel_the_g() {
        let mut keys = PreviewKeys::default();
        assert_eq!(
            press(&mut keys, key(Key::Char('g'))),
            Reaction::Handled(Vec::new())
        );
        assert_eq!(scrolls(&mut keys, key(Key::Char('g'))), Some(Scroll::Top));
        // `g` `j` は `j` だけが効き、次の `g` はまた待つ
        press(&mut keys, key(Key::Char('g')));
        assert_eq!(
            scrolls(&mut keys, key(Key::Char('j'))),
            Some(Scroll::Down(Step::Line))
        );
        assert_eq!(
            press(&mut keys, key(Key::Char('g'))),
            Reaction::Handled(Vec::new())
        );
        // Esc で打ちかけの `g` をやめる
        press(&mut keys, key(Key::Escape));
        assert_eq!(
            press(&mut keys, key(Key::Char('g'))),
            Reaction::Handled(Vec::new())
        );
    }

    /// `/` は検索バーを開き、`n` / `N` は次 / 前の一致へ
    #[test]
    fn slash_opens_the_find_bar_and_n_moves_between_matches() {
        let mut keys = PreviewKeys::default();
        assert_eq!(
            press(&mut keys, key(Key::Char('/'))),
            Reaction::Handled(vec![PreviewEffect::Find])
        );
        assert_eq!(
            press(&mut keys, key(Key::Char('n'))),
            Reaction::Handled(vec![PreviewEffect::FindNext(Direction::Forward)])
        );
        assert_eq!(
            press(&mut keys, key(Key::Char('N'))),
            Reaction::Handled(vec![PreviewEffect::FindNext(Direction::Backward)])
        );
    }

    #[test]
    fn q_leaves_and_colon_opens_the_command_line() {
        let mut keys = PreviewKeys::default();
        assert_eq!(
            press(&mut keys, key(Key::Char('q'))),
            Reaction::Handled(vec![PreviewEffect::Leave])
        );
        assert_eq!(
            press(&mut keys, key(Key::Char(':'))),
            Reaction::Handled(vec![PreviewEffect::CommandLine])
        );
    }

    /// キーの台帳に出すキーは、どれも受け取る（`gg` は 2 つ続けて）
    #[test]
    fn every_key_in_the_ledger_is_handled() {
        let input = |name: &str| match name {
            "Down" => key(Key::Down),
            "Up" => key(Key::Up),
            "Space" | LEADER_KEY => key(Key::Char(' ')),
            "PageDown" => key(Key::PageDown),
            "PageUp" => key(Key::PageUp),
            "Home" => key(Key::Home),
            "End" => key(Key::End),
            _ => match name.strip_prefix("Ctrl-") {
                Some(letter) => ctrl(letter.to_ascii_lowercase().chars().next().unwrap()),
                None => key(Key::Char(name.chars().last().unwrap())),
            },
        };
        for (names, _) in KEYS {
            for name in *names {
                let mut keys = PreviewKeys::default();
                // `gg` は 2 つ続けて、`<Leader>` は `<Leader>?` で
                let mut typed = vec![input(name)];
                match *name {
                    "gg" => typed.push(input(name)),
                    LEADER_KEY => typed.push(key(Key::Char('?'))),
                    _ => {}
                }
                let reactions: Vec<_> = typed
                    .into_iter()
                    .map(|typed| press(&mut keys, typed))
                    .collect();
                let last = reactions.last().cloned().unwrap();
                assert!(
                    matches!(last, Reaction::Handled(ref effects) if !effects.is_empty()),
                    "{name}: {last:?}"
                );
            }
        }
    }

    /// ステータスバーの案内に出すキー（[`KEY_GUIDE_KEY`]）は、キーガイドを開く / 閉じる
    #[test]
    fn the_key_guide_key_toggles_the_key_guide() {
        let mut keys = PreviewKeys::default();
        assert_eq!(KEY_GUIDE_KEY.chars().count(), 1, "1 文字のキー");
        let ch = KEY_GUIDE_KEY.chars().next().unwrap();
        assert_eq!(
            press(&mut keys, key(Key::Char(ch))),
            Reaction::Handled(vec![PreviewEffect::KeyGuide])
        );
    }

    /// 一覧は、キーの台帳と同じ表をそのまま 1 段に並べ、テキストの一覧と同じ閉じ方を添える
    #[test]
    fn the_overview_lists_the_ledger_keys_in_one_section() {
        let guide = key_guide_overview();
        assert_eq!(guide.sections.len(), 1, "1 段");
        let section = guide.sections.first().unwrap();
        let rows: Vec<(&str, &str)> = section
            .entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .collect();
        let ledger: Vec<(String, &str)> = KEYS
            .iter()
            .map(|(keys, description)| (keys.join(" "), *description))
            .collect();
        let ledger: Vec<(&str, &str)> = ledger
            .iter()
            .map(|(keys, description)| (keys.as_str(), *description))
            .collect();
        assert_eq!(rows, ledger);
        assert_eq!(rows.last(), Some(&(KEY_GUIDE_KEY, "Key Guide")));
        assert!(guide.entries.is_empty() && guide.contents.is_empty());
        assert_eq!(guide.note, Some(overview::CLOSING));
    }

    /// `g` を打つと待ちになり、キーガイドは `g`（先頭へ）だけ。そのキーを打つと先頭へ動き、待ちは消える
    #[test]
    fn the_key_guide_after_g_lists_what_follows_g() {
        let mut keys = PreviewKeys::default();
        assert_eq!(keys.waiting(), None);
        assert_eq!(keys.key_guide(&leader()), None);
        press(&mut keys, key(Key::Char('g')));
        assert_eq!(keys.waiting(), Some(Waiting::G(Place::Normal)));
        let guide = keys.key_guide(&leader()).expect("g を待っている");
        let rows: Vec<(&str, &str)> = guide
            .entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .collect();
        assert_eq!(rows, [("g", "Go to the top")]);
        assert_eq!(scrolls(&mut keys, key(Key::Char('g'))), Some(Scroll::Top));
        assert_eq!(keys.waiting(), None);
        assert_eq!(keys.key_guide(&leader()), None);
        // ほかのキーでも待ちは消える
        press(&mut keys, key(Key::Char('g')));
        press(&mut keys, key(Key::Escape));
        assert_eq!(keys.waiting(), None);
    }

    /// アプリのショートカット（Cmd・Ctrl-Tab など）と、プレビューで使わないキーは渡す
    #[test]
    fn passes_keys_it_does_not_use() {
        let mut keys = PreviewKeys::default();
        let primary = KeyInput {
            key: Key::Char('j'),
            modifier: Modifier::Primary,
            at: Millis(0),
        };
        for input in [
            primary,
            ctrl('w'),
            key(Key::Tab),
            key(Key::Enter),
            key(Key::Char('x')),
        ] {
            assert_eq!(press(&mut keys, input), Reaction::PassThrough, "{input:?}");
        }
    }

    /// Space は `<Leader>`（ページを送らない）。次の 1 文字でアプリのコマンドを呼び、割り当てのないキーと Esc はやめる
    /// だけ。待っている間はテキストと同じ `<Leader>` の待ちで、キーガイドはコマンドの一覧
    #[test]
    fn space_is_the_leader_and_the_next_key_runs_an_app_command() {
        let mut keys = PreviewKeys::default();
        assert_eq!(
            press(&mut keys, key(Key::Char(' '))),
            Reaction::Handled(Vec::new())
        );
        assert_eq!(keys.waiting(), Some(Waiting::Leader(Place::Normal)));
        let guide = keys.key_guide(&leader()).expect("キーガイド");
        let listed: Vec<&str> = guide
            .entries
            .iter()
            .map(|entry| entry.keys.as_ref())
            .collect();
        assert_eq!(listed, ["?", "m"]);
        assert_eq!(
            press(&mut keys, key(Key::Char('?'))),
            Reaction::Handled(vec![PreviewEffect::RunApp(CommandId::ToggleKeyGuide)])
        );
        assert_eq!(keys.waiting(), None);
        press(&mut keys, key(Key::Char(' ')));
        assert_eq!(
            press(&mut keys, key(Key::Char('m'))),
            Reaction::Handled(vec![PreviewEffect::RunApp(CommandId::TogglePreview)])
        );
        // 割り当てのないキーと Esc はやめるだけ（`j` でも動かない）
        for other in [Key::Char('j'), Key::Escape] {
            press(&mut keys, key(Key::Char(' ')));
            assert_eq!(press(&mut keys, key(other)), Reaction::Handled(Vec::new()));
            assert_eq!(keys.waiting(), None);
        }
        // `<Leader>` を使わない設定なら、Space は受け取らない
        let mut keys = PreviewKeys::default();
        assert_eq!(
            keys.handle(key(Key::Char(' ')), &Leader::default()),
            Reaction::PassThrough
        );
    }
}
