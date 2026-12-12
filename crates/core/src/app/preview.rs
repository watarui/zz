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
//! | `gs` | ラベルジャンプ（打った文字に合う見えている所にラベルを出し、ラベルを打つとそこを画面の上の端へ。[`jump`]） |
//! | `q` | プレビューをやめる（使い捨てのタブなら閉じる。決めるのは Shell） |
//! | `:` | Vim のコマンドラインを開く（Vim を使うときだけ） |
//! | `?` | キーガイド（このキーの一覧）を開く / 閉じる（帯はテキストと同じ。出すのは Shell） |
//! | `<Leader>`（既定は Space） | テキストと同じく、次の 1 文字でアプリのコマンドを呼ぶ（`<Leader>?` でキーガイド、`<Leader>m` でテキストへ） |
//!
//! キーの表（[`KEYS`]）が正本で、キーの台帳の節も、キーガイドも、キーを受け取るのもこの表から引く（表にキーを足せば、
//! 台帳とキーガイドに出て、打てば効く）:
//! - キーガイドの一覧（[`key_guide_overview`]）は表をそのまま 1 段に、`g` の待ち（[`PreviewKeys::key_guide`]）は
//!   表の `g` で始まるキー（`gg`）の続きを並べる。設定 `vim.label_jump` を切っていれば、どちらにも台帳にも `gs` の
//!   行を出さない（[`shown_rows`]。テキストのキーガイドと同じく、効かないキーを出さない）
//! - [`PreviewKeys::handle`] は、打ったキーを台帳の書き方（`j` `Ctrl-D` `PageDown`。`g` のあとなら `gg`）にして
//!   表を引く。`g` を打って続きを待つのは、表に `g` で始まるキーがあるとき
//!
//! 表で決まらないものは表から引かない: `<Leader>`（行はあるが、打つキーと次の 1 文字で呼ぶコマンドはテキストと同じ
//! 設定から引く。待ちのキーガイドもテキストと同じコマンドの一覧）と、打ちかけの `g` をやめる Esc（台帳に出さない）。

pub mod blocks;
pub mod jump;
pub mod location;

use std::borrow::Cow;

use crate::command::CommandId;
use crate::key::{Key, KeyInput, Modifier, Reaction};
use crate::pattern::Direction;
use crate::vim::keymap::{self, Leader, VimKey};
use crate::vim::{GuideEntry, GuideSection, KeyGuide, Place, Waiting, overview};

/// キーガイドを開く / 閉じるキー（`<Leader>` を使わないとき、ステータスバーの案内に出す。`<Leader>?` も効く）
pub const KEY_GUIDE_KEY: &str = "?";

/// キーの台帳での `<Leader>` の書き方（[`KEYS`]）
pub const LEADER_KEY: &str = "<Leader>";

/// プレビューのキーの表。キーの台帳とキーガイドに出し（行ごとに、キーと何をするか）、[`PreviewKeys::handle`] が
/// 打ったキーを引く
pub const KEYS: &[PreviewKeyRow] = &[
    row(
        &[
            scroll("j", Scroll::Down(Step::Line)),
            scroll("k", Scroll::Up(Step::Line)),
            scroll("Down", Scroll::Down(Step::Line)),
            scroll("Up", Scroll::Up(Step::Line)),
        ],
        crate::text!("Scroll down / up a line"),
    ),
    row(
        &[
            scroll("Ctrl-D", Scroll::Down(Step::HalfPage)),
            scroll("Ctrl-U", Scroll::Up(Step::HalfPage)),
        ],
        crate::text!("Scroll down / up half a screen"),
    ),
    row(
        &[
            scroll("PageDown", Scroll::Down(Step::Page)),
            scroll("Ctrl-F", Scroll::Down(Step::Page)),
            scroll("PageUp", Scroll::Up(Step::Page)),
            scroll("Ctrl-B", Scroll::Up(Step::Page)),
        ],
        crate::text!("Scroll down / up a screen"),
    ),
    // `g` の待ちのキーガイドに `gg` だけを出せるよう、先頭と末尾は分けて書く
    row(
        &[scroll("gg", Scroll::Top), scroll("Home", Scroll::Top)],
        crate::text!("Go to the top"),
    ),
    row(
        &[scroll("G", Scroll::Bottom), scroll("End", Scroll::Bottom)],
        crate::text!("Go to the bottom"),
    ),
    row(
        &[key("/", PreviewEffect::Find)],
        crate::text!("Open the Find Bar"),
    ),
    row(
        &[
            key("n", PreviewEffect::FindNext(Direction::Forward)),
            key("N", PreviewEffect::FindNext(Direction::Backward)),
        ],
        crate::text!("Next / previous match"),
    ),
    // 設定 `vim.label_jump` を切っていれば、Shell が何もしない（キーガイドと台帳にも出さない。[`shown_rows`]）
    row(
        &[key("gs", PreviewEffect::LabelJump)],
        crate::text!("Jump to a place on the screen: type its first characters, then its label"),
    ),
    row(
        &[key("q", PreviewEffect::Leave)],
        crate::text!("Back to the text (closes the Keys tab)"),
    ),
    row(
        &[key(":", PreviewEffect::CommandLine)],
        crate::text!("Vim command line (with Vim on)"),
    ),
    row(
        &[RowKey {
            name: LEADER_KEY,
            does: Does::Leader,
        }],
        crate::text!("App commands, as in the text"),
    ),
    row(
        &[key(KEY_GUIDE_KEY, PreviewEffect::KeyGuide)],
        crate::text!("Key Guide"),
    ),
];

/// プレビューのキーの表の 1 行（台帳とキーガイドの一覧の 1 行）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewKeyRow {
    /// 行のキー（並べる順）
    keys: &'static [RowKey],
    /// 何をするか（英語の `crate::text!`）
    pub description: &'static str,
}

impl PreviewKeyRow {
    /// 行のキーの、台帳での書き方（並べる順）
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.keys.iter().map(|key| key.name).collect()
    }

    /// ラベルジャンプ（`gs`）の行か
    fn is_label_jump(&self) -> bool {
        self.keys
            .iter()
            .any(|key| key.does == Does::Effect(PreviewEffect::LabelJump))
    }
}

/// キーガイドとキーの台帳に出す、表（[`KEYS`]）の行（表の順）。`label_jump` は設定 `vim.label_jump` で、切って
/// いればラベルジャンプ（`gs`）の行を除く
pub fn shown_rows(label_jump: bool) -> impl Iterator<Item = &'static PreviewKeyRow> {
    KEYS.iter()
        .filter(move |row| label_jump || !row.is_label_jump())
}

/// 表の行のキー 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowKey {
    /// 台帳での書き方（`j` `Ctrl-D` `PageDown` `gg`）。[`typed_name`] が打ったキーをこの書き方にして引く
    name: &'static str,
    does: Does,
}

/// 表のキーを打ったときにすること
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// この依頼を返す
    Effect(PreviewEffect),
    /// `<Leader>`: 打つキーも、次の 1 文字で呼ぶコマンドも設定で決まるので、表からは引かない
    /// （[`PreviewKeys::handle`] がテキストと同じ `<Leader>` の設定から引く）
    Leader,
}

/// 表の行
const fn row(keys: &'static [RowKey], description: &'static str) -> PreviewKeyRow {
    PreviewKeyRow { keys, description }
}

/// 打つと `effect` を頼むキー
const fn key(name: &'static str, effect: PreviewEffect) -> RowKey {
    RowKey {
        name,
        does: Does::Effect(effect),
    }
}

/// 打つと `scroll` へ動かすキー
const fn scroll(name: &'static str, scroll: Scroll) -> RowKey {
    key(name, PreviewEffect::Scroll(scroll))
}

/// 表のキーをすべて（行の順・行の中の順）
fn row_keys() -> impl Iterator<Item = &'static RowKey> {
    KEYS.iter().flat_map(|row| row.keys)
}

/// 表で `name` と書くキーを打ったときの依頼（表にない・`<Leader>` なら `None`）
fn effect_of(name: &str) -> Option<PreviewEffect> {
    row_keys()
        .find(|key| key.name == name)
        .and_then(|key| match key.does {
            Does::Effect(effect) => Some(effect),
            Does::Leader => None,
        })
}

/// 表のキーのうち `g` で始まるもの（`gg`）の、`g` のあとの書き方（`g`）
fn after_g_name(name: &str) -> Option<&str> {
    name.strip_prefix('g').filter(|rest| !rest.is_empty())
}

/// 打ったキーの、台帳での書き方（表のキーと比べて引く）。`lead` は前置き（`g` のあとなら `gg`）。
/// 書き方があるのは、修飾なしの文字と Ctrl と文字（[`keymap::key_name`] の書き方）と、前置きのないときの修飾なしの
/// 文字でないキー（[`key_label`]）。`Ctrl-D` は Ctrl と `d` で、Ctrl と大文字（Shell は送らない）は書き方を持たない
fn typed_name(input: KeyInput, lead: Option<keymap::Lead>) -> Option<String> {
    let chord = match (input.modifier, input.key) {
        (Modifier::None, Key::Char(ch)) => VimKey::Char(ch),
        (Modifier::Control, Key::Char(ch)) if !ch.is_ascii_uppercase() => VimKey::Control(ch),
        (Modifier::None, key) if lead.is_none() => return key_label(key).map(str::to_string),
        _ => return None,
    };
    Some(keymap::key_name(lead, chord))
}

/// 文字でないキーの、台帳での書き方（文字のキーは `None`）
const fn key_label(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::Char(_) => return None,
        Key::Escape => "Esc",
        Key::Enter => "Enter",
        Key::Backspace => "Backspace",
        Key::Tab => "Tab",
        Key::Delete => "Delete",
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::F2 => "F2",
    })
}

/// プレビューの基本のキーの一覧（F1・[`KEY_GUIDE_KEY`]）: キーの台帳と同じ表を、見出しつきの 1 段にする
/// （テキストの一覧と同じく、最後に閉じ方を添える）。`label_jump` は設定 `vim.label_jump`（[`shown_rows`]）
#[must_use]
pub fn key_guide_overview(label_jump: bool) -> KeyGuide {
    let entries = shown_rows(label_jump)
        .map(|row| GuideEntry {
            keys: Cow::Owned(row.names().join(" ")),
            description: row.description,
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

/// `g` のあとに打てるキー: 表の `g` で始まるキー（`gg`）の続きと、その行の説明（`label_jump` は [`shown_rows`]）
fn after_g(label_jump: bool) -> Vec<GuideEntry> {
    shown_rows(label_jump)
        .flat_map(|row| {
            row.keys.iter().filter_map(move |key| {
                Some(GuideEntry {
                    keys: Cow::Borrowed(after_g_name(key.name)?),
                    description: row.description,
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
    /// ラベルジャンプの途中に入る（`gs`。途中のキーは [`jump::PreviewJump`] が受ける）
    LabelJump,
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
    /// キーを受け取る。受け取らないキーは [`Reaction::PassThrough`]。`leader` はテキストと同じ `<Leader>` の設定。
    /// 打ったキーは表（[`KEYS`]）から引く
    pub fn handle(&mut self, input: KeyInput, leader: &Leader) -> Reaction<PreviewEffect> {
        let lead = std::mem::take(&mut self.lead);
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
        // `g` のあとは、まず `g` で始まるキー（`gg`）として引く。表になければ `g` をやめて、そのキーだけで引く
        if lead == Lead::G
            && let Some(effect) =
                typed_name(input, Some(keymap::Lead::G)).and_then(|name| effect_of(&name))
        {
            return Reaction::Handled(vec![effect]);
        }
        if plain == Some(VimKey::Char('g'))
            && row_keys().any(|key| after_g_name(key.name).is_some())
        {
            self.lead = Lead::G;
            return Reaction::Handled(Vec::new());
        }
        if let Some(effect) = typed_name(input, None).and_then(|name| effect_of(&name)) {
            return Reaction::Handled(vec![effect]);
        }
        match (input.modifier, input.key) {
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

    /// 今の待ちで出すキーガイド（`g` のあとに打てるキーか、`<Leader>` のあとのコマンド）。`label_jump` は設定
    /// `vim.label_jump`（[`shown_rows`]）
    #[must_use]
    pub fn key_guide(self, leader: &Leader, label_jump: bool) -> Option<KeyGuide> {
        match self.waiting()? {
            Waiting::G(_) => Some(KeyGuide::listing(after_g(label_jump), None)),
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

    /// キーの台帳に出すキーは、どれも打つとその行に書いた依頼になる（`gg` は 2 つ続けて。`<Leader>` は表では
    /// 決まらないので `<Leader>?` で、設定のコマンドを呼ぶ）。台帳の書き方を打つキーにするのは、`handle` の
    /// 読み方（[`typed_name`]）と別に書く（書き間違えたキー・同じ書き方の 2 つ目のキー・`<Leader>` や `g` の待ちに
    /// 取られるキーを見つける）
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
        for row in KEYS {
            for &RowKey { name, does } in row.keys {
                let mut keys = PreviewKeys::default();
                let mut typed = vec![input(name)];
                // `gg` `gs` は `g` を打ってから
                if after_g_name(name).is_some() {
                    typed.insert(0, key(Key::Char('g')));
                }
                let expected = match does {
                    Does::Effect(effect) => effect,
                    Does::Leader => {
                        typed.push(key(Key::Char('?')));
                        PreviewEffect::RunApp(CommandId::ToggleKeyGuide)
                    }
                };
                let reactions: Vec<_> = typed
                    .into_iter()
                    .map(|typed| press(&mut keys, typed))
                    .collect();
                let (last, before) = reactions.split_last().unwrap();
                assert_eq!(last, &Reaction::Handled(vec![expected]), "{name}");
                assert!(
                    before
                        .iter()
                        .all(|reaction| reaction == &Reaction::Handled(Vec::new())),
                    "{name}: {before:?}"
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
        let guide = key_guide_overview(true);
        assert_eq!(guide.sections.len(), 1, "1 段");
        let section = guide.sections.first().unwrap();
        let rows: Vec<(&str, &str)> = section
            .entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .collect();
        let ledger: Vec<(String, &str)> = KEYS
            .iter()
            .map(|row| (row.names().join(" "), row.description))
            .collect();
        let ledger: Vec<(&str, &str)> = ledger
            .iter()
            .map(|(keys, description)| (keys.as_str(), *description))
            .collect();
        assert_eq!(rows, ledger);
        // 表から作った期待値だけでは、表の書き方を壊しても一緒に変わるので、決まった文字列でも確かめる
        assert_eq!(
            rows.first(),
            Some(&("j k Down Up", "Scroll down / up a line"))
        );
        assert!(rows.contains(&("gg Home", "Go to the top")), "{rows:?}");
        assert!(rows.contains(&("G End", "Go to the bottom")), "{rows:?}");
        assert_eq!(rows.last(), Some(&(KEY_GUIDE_KEY, "Key Guide")));
        assert!(guide.entries.is_empty() && guide.contents.is_empty());
        assert_eq!(guide.note, Some(overview::CLOSING));
    }

    /// `g` を打つと待ちになり、キーガイドは `g`（先頭へ）だけ。そのキーを打つと先頭へ動き、待ちは消える
    #[test]
    fn the_key_guide_after_g_lists_what_follows_g() {
        let mut keys = PreviewKeys::default();
        assert_eq!(keys.waiting(), None);
        assert_eq!(keys.key_guide(&leader(), true), None);
        press(&mut keys, key(Key::Char('g')));
        assert_eq!(keys.waiting(), Some(Waiting::G(Place::Normal)));
        let guide = keys.key_guide(&leader(), true).expect("g を待っている");
        let rows: Vec<(&str, &str)> = guide
            .entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .collect();
        assert_eq!(
            rows,
            [
                ("g", "Go to the top"),
                (
                    "s",
                    "Jump to a place on the screen: type its first characters, then its label"
                )
            ]
        );
        assert_eq!(scrolls(&mut keys, key(Key::Char('g'))), Some(Scroll::Top));
        assert_eq!(keys.waiting(), None);
        assert_eq!(keys.key_guide(&leader(), true), None);
        // ほかのキーでも待ちは消える
        press(&mut keys, key(Key::Char('g')));
        press(&mut keys, key(Key::Escape));
        assert_eq!(keys.waiting(), None);
    }

    /// 設定 `vim.label_jump` を切ると、一覧にも `g` の待ちにも `gs` の行を出さない（ほかの行は同じ）
    #[test]
    fn the_key_guide_leaves_out_gs_when_label_jump_is_off() {
        let listed = |guide: &KeyGuide| -> Vec<String> {
            guide
                .sections
                .iter()
                .flat_map(|section| &section.entries)
                .chain(&guide.entries)
                .map(|entry| entry.keys.to_string())
                .collect()
        };
        let on = listed(&key_guide_overview(true));
        let off = listed(&key_guide_overview(false));
        assert!(on.iter().any(|keys| keys == "gs"), "{on:?}");
        let without_gs: Vec<String> = on.into_iter().filter(|keys| keys != "gs").collect();
        assert_eq!(off, without_gs);
        let mut keys = PreviewKeys::default();
        press(&mut keys, key(Key::Char('g')));
        let after_g = keys.key_guide(&leader(), false).expect("g を待っている");
        assert_eq!(listed(&after_g), ["g"]);
    }

    /// アプリのショートカット（Cmd・Ctrl-Tab など）と、プレビューで使わないキーは渡す。`Ctrl-D` は Ctrl と `d` で、
    /// Ctrl と `D` は渡す
    #[test]
    fn passes_keys_it_does_not_use() {
        let mut keys = PreviewKeys::default();
        let primary = KeyInput {
            key: Key::Char('j'),
            modifier: Modifier::Primary,
            at: Millis(0),
        };
        let shifted_down = KeyInput {
            key: Key::Down,
            modifier: Modifier::Shift,
            at: Millis(0),
        };
        for input in [
            primary,
            ctrl('w'),
            ctrl('D'),
            shifted_down,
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
        let guide = keys.key_guide(&leader(), true).expect("キーガイド");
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
