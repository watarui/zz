//! キーの一覧: どのキーが何をするかを 1 つの Markdown にする（`zz --keys`、パレットの `zz: show keys`、`:help`）。
//!
//! 中身は割り当ての表から作り、手で書き写さない: Vim の割り当ての表（[`keymap::VIM`] と [`keymap::describe`]）、
//! Ex コマンド（[`EX_COMMANDS`]）、アプリのショートカット（Shell がコマンドの表と設定から作って渡す
//! [`AppCommandKeys`]）、`<Leader>`（Shell が設定から作って渡す [`Leader`]）。表表示とプレビューのキーは、その
//! タブのキーガイドで見る。文は今の言語に訳す（どの文も英語の `crate::text!`）。
//!
//! キーは渡された設定で効いているもの（アプリの中では今の設定、`zz --keys` では既定の設定）。設定で既定から
//! 変えた行には印を付ける。同じ入力なら同じ出力（日付・版・OS を入れない）。

use crate::app::double_shift;
use crate::command::CommandId;
use crate::config::{KeysConfig, VimConfig};
use crate::i18n::{UiLanguage, fill, translate};
use crate::vim::ex_catalog::EX_COMMANDS;
use crate::vim::keymap::{self, Binding, Bound, Lead, Leader, Operator, Place, VimKey, key_name};

/// アプリのショートカット 1 つ（Shell がコマンドの表と設定から作って渡す。Core は Action を知らない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppCommandKeys {
    /// コマンド（一覧には ID の `workspace.new_tab` を出す）
    pub id: CommandId,
    /// 名前（英語の `crate::text!`。パレット・メニューに出す名前。どこにも出さないコマンドは `None` で、ID だけを出す）
    pub label: Option<&'static str>,
    /// 割り当てたキー（空ならキーなし。パレットからだけ）
    pub keys: Vec<ListedKey>,
    /// 設定（`[keys.shortcuts]`）で既定のキーから変えた（一覧に印を付ける）
    pub changed: bool,
}

/// ショートカットのキー 1 つ（効く文脈ごと）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedKey {
    /// macOS のキー（GPUI の書き方のまま: `cmd-shift-p`）。空ならその OS では割り当てない
    pub macos: Vec<String>,
    /// Linux のキー
    pub linux: Vec<String>,
    /// 効く所の呼び名（英語の `crate::text!`。どこでも効くなら `None`）
    pub scope: Option<&'static str>,
    /// zz が決めたキーなら、その理由（英語の `crate::text!`）
    pub reason: Option<&'static str>,
}

/// キーの一覧（Markdown）。`shortcuts` と `leader` は、出す設定で効いているもの。`label_jump` は設定
/// `vim.label_jump`（切っていれば `gs` の行を出さない。[`keymap::without_label_jump`] の表から作る）
#[must_use]
pub fn markdown(
    language: UiLanguage,
    shortcuts: &[AppCommandKeys],
    leader: &Leader,
    label_jump: bool,
) -> String {
    let mut doc = Doc {
        language,
        out: String::new(),
    };
    let bindings = if label_jump {
        keymap::VIM
    } else {
        keymap::without_label_jump()
    };
    doc.introduction();
    doc.vim_keys(bindings, leader);
    doc.ex_commands();
    doc.shortcuts(shortcuts);
    doc.leader_keys(leader);
    doc.out
}

/// 空のセルに出すもの
const NONE: &str = "—";

/// 「Vim のキー」の章の名前（見出しにも、`<Leader>` の章の文から指すときにも使う）
const VIM_KEYS: &str = crate::text!("Vim keys");

/// 「Vim のキー」の章の小見出しに入る行か（前置きで分ける）
type Belongs = fn(Option<Lead>) -> bool;

/// 書きかけの文書
struct Doc {
    language: UiLanguage,
    out: String,
}

impl Doc {
    fn t(&self, english: &'static str) -> &'static str {
        translate(self.language, english)
    }

    fn heading(&mut self, level: usize, english: &'static str) {
        let title = self.t(english);
        self.out.push_str(&"#".repeat(level));
        self.out.push(' ');
        self.out.push_str(title);
        self.out.push_str("\n\n");
    }

    fn paragraph(&mut self, english: &'static str) {
        let text = self.t(english);
        self.out.push_str(text);
        self.out.push_str("\n\n");
    }

    /// 表。見出しは英語の `crate::text!` で、セルは書き上げたもの（空なら「—」）
    fn table(&mut self, header: &[&'static str], rows: &[Vec<String>]) {
        let header: Vec<&str> = header.iter().map(|title| self.t(title)).collect();
        self.row(&header);
        self.out.push('|');
        self.out.push_str(&" --- |".repeat(header.len()));
        self.out.push('\n');
        for row in rows {
            let cells: Vec<&str> = row
                .iter()
                .map(|cell| if cell.is_empty() { NONE } else { cell.as_str() })
                .collect();
            self.row(&cells);
        }
        self.out.push('\n');
    }

    /// 表の 1 行
    fn row(&mut self, cells: &[&str]) {
        self.out.push_str("| ");
        self.out.push_str(&cells.join(" | "));
        self.out.push_str(" |\n");
    }

    /// 訳した文をセルに入れる形にする
    fn cell(&self, english: &'static str) -> String {
        escape(self.t(english))
    }

    /// コマンドのセル: 名前と ID（名前がなければ ID だけ）
    fn command_name(&self, id: CommandId, label: Option<&'static str>) -> String {
        match label {
            Some(label) => format!("{} {}", self.cell(label), code(id.as_str())),
            None => code(id.as_str()),
        }
    }

    /// 設定で既定から変えたなら、印を添える
    fn mark(&self, text: String, changed: bool) -> String {
        if changed {
            format!(
                "{text} {}",
                self.cell(crate::text!("(changed in settings)"))
            )
        } else {
            text
        }
    }

    fn introduction(&mut self) {
        self.heading(1, crate::text!("Keys"));
        self.paragraph(crate::text!(
            "Which key does what in zz. Made from the key tables of zz and the settings: in the app, the keys of your settings (rows changed from the defaults are marked); zz --keys prints the default keys. The keys of the table view and the Markdown preview are in their key guide (F1)."
        ));
        self.paragraph(crate::text!(
            "Where: N = Normal, V = Visual, O = after an operator (d, c, y and so on)."
        ));
    }

    /// 「Vim のキー」の章。`<Leader>` のキーがあれば「最初のキー」の頭に `<Leader>` の行を置き、そのキーの表の行からは
    /// `<Leader>` になる場所（Normal・Visual）を外す（外して場所が残らなければ行ごと出さない）
    fn vim_keys(&mut self, bindings: &[Binding], leader: &Leader) {
        self.heading(2, VIM_KEYS);
        let groups: [(&'static str, Belongs); 5] = [
            (crate::text!("First key"), |lead| lead.is_none()),
            (crate::text!("After g"), |lead| lead == Some(Lead::G)),
            (crate::text!("After Z"), |lead| lead == Some(Lead::Z)),
            (crate::text!("After z"), |lead| lead == Some(Lead::Scroll)),
            (crate::text!("After ] or ["), |lead| {
                matches!(lead, Some(Lead::Bracket(_)))
            }),
        ];
        for (title, belongs) in groups {
            let mut rows: Vec<Vec<String>> = Vec::new();
            if belongs(None)
                && let Some(key) = leader.key
            {
                rows.push(vec![
                    self.mark(
                        code(&key_name(None, key)),
                        Some(key) != default_leader_key(),
                    ),
                    places_letters(&[Place::Normal, Place::Visual]),
                    self.cell(keymap::describe(Bound::Lead(Lead::Leader))),
                ]);
            }
            rows.extend(
                bindings
                    .iter()
                    .filter(|binding| belongs(binding.lead))
                    .filter_map(|binding| {
                        let places = typed_places(binding, leader);
                        (!places.is_empty()).then(|| {
                            vec![
                                code(&key_name(binding.lead, binding.chord)),
                                places_letters(&places),
                                self.cell(keymap::describe(binding.bound)),
                            ]
                        })
                    }),
            );
            self.heading(3, title);
            self.table(
                &[
                    crate::text!("Key"),
                    crate::text!("Where"),
                    crate::text!("Does"),
                ],
                &rows,
            );
        }
    }

    fn ex_commands(&mut self) {
        self.heading(2, crate::text!("Ex commands"));
        self.paragraph(crate::text!(
            "Type : and the command. The list that opens shows these commands as you type."
        ));
        let rows: Vec<Vec<String>> = EX_COMMANDS
            .iter()
            .map(|entry| {
                // 同じコマンドのほかの名前と、することの違う近いコマンド（`:set nowrap`）を並べる
                let aliases: Vec<String> = entry
                    .aliases
                    .iter()
                    .chain(entry.related)
                    .map(|alias| code(&format!(":{alias}")))
                    .collect();
                vec![
                    code(&format!(":{}", entry.name)),
                    aliases.join(" "),
                    self.cell(entry.description),
                ]
            })
            .collect();
        self.table(
            &[
                crate::text!("Command"),
                crate::text!("Also"),
                crate::text!("Does"),
            ],
            &rows,
        );
    }

    fn shortcuts(&mut self, shortcuts: &[AppCommandKeys]) {
        self.heading(2, crate::text!("App shortcuts"));
        self.paragraph(crate::text!(
            "Keys are written as the app reads them (cmd = Command, alt = Option on macOS). The view toggles share one family: ctrl-cmd on macOS, ctrl-alt on Linux. Commands without keys are in the command palette."
        ));
        let mut rows = Vec::new();
        for shortcut in shortcuts {
            let command = self.mark(
                self.command_name(shortcut.id, shortcut.label),
                shortcut.changed,
            );
            let mut keys: Vec<Vec<String>> = shortcut
                .keys
                .iter()
                .map(|key| self.shortcut_cells(key))
                .collect();
            if shortcut.id == double_shift::COMMAND {
                keys.push(self.double_shift_cells());
            }
            if keys.is_empty() {
                rows.push(vec![
                    command,
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ]);
                continue;
            }
            for (index, cells) in keys.into_iter().enumerate() {
                let name = if index == 0 {
                    command.clone()
                } else {
                    String::new()
                };
                rows.push(std::iter::once(name).chain(cells).collect());
            }
        }
        self.table(
            &[
                crate::text!("Command"),
                crate::text!("macOS"),
                crate::text!("Linux"),
                crate::text!("Where"),
                crate::text!("Why"),
            ],
            &rows,
        );
    }

    /// ショートカットのキー 1 つの、コマンドの右のセル（macOS・Linux・効く所・理由）
    fn shortcut_cells(&self, key: &ListedKey) -> Vec<String> {
        let keys = |keys: &[String]| {
            keys.iter()
                .map(|key| code(key))
                .collect::<Vec<_>>()
                .join(" ")
        };
        vec![
            keys(&key.macos),
            keys(&key.linux),
            self.cell(key.scope.unwrap_or(crate::text!("Anywhere"))),
            key.reason
                .map_or_else(String::new, |reason| self.cell(reason)),
        ]
    }

    /// Shift 2 回（[`double_shift::COMMAND`] の行に足す）の、コマンドの右のセル。Shift 2 回はキーの割り当てでなく
    /// ウインドウの見張りが受けるので、コマンドの表（Shell が渡す [`AppCommandKeys`]）には入らない。間の長さは
    /// [`double_shift::MAX_INTERVAL`] から書く
    fn double_shift_cells(&self) -> Vec<String> {
        let keys = code(double_shift::KEYS);
        let millis = double_shift::MAX_INTERVAL.as_millis().to_string();
        let reason = fill(
            self.t(crate::text!(
                "Shift alone, twice within {} ms, with no other key, click or scroll between. Not counted while an input method is composing text. Turn off with double_shift = false under [palette] in the settings"
            )),
            &[millis],
        );
        vec![
            keys.clone(),
            keys,
            self.cell(crate::text!("Anywhere")),
            escape(&reason),
        ]
    }

    /// `<Leader>` のあとのキー（効いているものだけ。`<Leader>` を使わない設定なら表を出さない）
    fn leader_keys(&mut self, leader: &Leader) {
        self.heading(2, crate::text!("Keys after `<Leader>`"));
        let Some(key) = leader.key else {
            self.paragraph(crate::text!(
                "`<Leader>` is not used (`leader` is `\"none\"` under `[vim]` in the settings). Set a key there to run app commands with it and the key after it ([keys.leader])."
            ));
            return;
        };
        let key = self.mark(
            code(&key_name(None, key)),
            Some(key) != default_leader_key(),
        );
        let text = fill(
            self.t(crate::text!(
                "`<Leader>` is {}, set with vim.leader. In Normal and Visual mode, in the text and in the table, the key after it runs an app command. After an operator or another prefix, the key keeps the meaning it has in the chapter \"{}\". The keys after it are set in [keys.leader]."
            )),
            &[key, self.t(VIM_KEYS).to_string()],
        );
        self.out.push_str(&text);
        self.out.push_str("\n\n");
        let defaults = KeysConfig::default().leader;
        let rows: Vec<Vec<String>> = leader
            .commands
            .iter()
            .map(|command| {
                let changed = defaults.get(&command.key) != Some(&Some(command.command));
                vec![
                    code(&key_name(Some(Lead::Leader), VimKey::Char(command.key))),
                    self.mark(
                        self.command_name(command.command, Some(command.label)),
                        changed,
                    ),
                ]
            })
            .collect();
        self.table(&[crate::text!("Key"), crate::text!("Command")], &rows);
    }
}

/// 既定の設定の `<Leader>` のキー（変えていれば一覧に印を付ける）
fn default_leader_key() -> Option<VimKey> {
    VimConfig::default().leader
}

/// 割り当ての表の行を打てる場所（Normal・Visual・オペレータのあとの順。オペレータのあとは `d` で代表する）:
/// `<Leader>` のキーの前置きのない行からは、`<Leader>` になる場所（Normal・Visual）を外す（残らなければ空）
fn typed_places(binding: &Binding, leader: &Leader) -> Vec<Place> {
    let all = [
        Place::Normal,
        Place::Visual,
        Place::AfterOperator(Operator::Delete),
    ];
    all.into_iter()
        .filter(|&place| binding.places.contains(place))
        .filter(|&place| binding.lead.is_some() || !leader.starts(binding.chord, place))
        .collect()
}

/// 場所の書き方（`N V O`）
fn places_letters(places: &[Place]) -> String {
    places
        .iter()
        .map(|place| match place {
            Place::Normal => "N",
            Place::Visual => "V",
            Place::AfterOperator(_) => "O",
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Markdown のコード（表のセルの中に置く）。バッククォートを含むなら 2 重のバッククォートで囲み、`|` は `\|` にする
fn code(text: &str) -> String {
    let text = text.replace('|', "\\|");
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

/// 表のセルに入れる文（`|` は `\|` に）
fn escape(text: &str) -> String {
    text.replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vim::keymap::LeaderCommand;

    fn shortcuts() -> Vec<AppCommandKeys> {
        vec![
            AppCommandKeys {
                id: CommandId::NewTab,
                label: Some(crate::text!("New Tab")),
                keys: vec![ListedKey {
                    macos: vec!["cmd-t".to_string()],
                    linux: vec!["ctrl-t".to_string()],
                    scope: None,
                    reason: None,
                }],
                changed: false,
            },
            AppCommandKeys {
                id: CommandId::ShowKeys,
                label: Some(crate::text!("Keys")),
                keys: Vec::new(),
                changed: false,
            },
        ]
    }

    /// 既定の設定と同じ `<Leader>`（Space のあとに `f` `p` `/` `d` `k`。名前は Shell の表の代わり）
    fn leader() -> Leader {
        let command = |key: char, command: CommandId, label: &'static str| LeaderCommand {
            key,
            command,
            label,
        };
        Leader {
            key: default_leader_key(),
            commands: vec![
                command('/', CommandId::OpenFind, "Find"),
                command('d', CommandId::CompareWithHead, "Compare with HEAD"),
                command('f', CommandId::GoToFile, "Go to File"),
                command('k', CommandId::ShowKeys, "Keys"),
                command('p', CommandId::ToggleCommandPalette, "Command Palette"),
            ],
        }
    }

    /// 既定の設定の一覧
    fn key_list(language: UiLanguage) -> String {
        markdown(language, &shortcuts(), &leader(), true)
    }

    /// 章（`## <title>`）の、見出しのあとから次の章の前まで
    fn chapter<'a>(text: &'a str, title: &str) -> &'a str {
        let part = text.split(&format!("\n## {title}\n\n")).nth(1).unwrap();
        part.split("\n## ").next().unwrap()
    }

    /// 表の行（`|` で始まる行）のセル。`\|` は区切りに数えない
    fn cells(line: &str) -> Vec<String> {
        let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
        let mut cells = vec![String::new()];
        let mut chars = inner.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' if chars.peek() == Some(&'|') => {
                    chars.next();
                    cells.last_mut().unwrap().push('|');
                }
                '|' => cells.push(String::new()),
                _ => cells.last_mut().unwrap().push(ch),
            }
        }
        cells.iter().map(|cell| cell.trim().to_string()).collect()
    }

    /// 表の行（見出しと区切りの行を除く）のセル
    fn rows(text: &str) -> Vec<Vec<String>> {
        text.lines()
            .filter(|line| line.starts_with('|') && !line.starts_with("| ---"))
            .map(cells)
            .collect()
    }

    /// 章は 4 つで、書いた並びのまま。番号は振らない
    #[test]
    fn the_four_chapters_are_written_in_order() {
        let text = key_list(UiLanguage::En);
        let headings: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("## "))
            .collect();
        assert_eq!(
            headings,
            [
                "## Vim keys",
                "## Ex commands",
                "## App shortcuts",
                "## Keys after `<Leader>`",
            ]
        );
    }

    /// 割り当ての表のどの行のキーも、「Vim のキー」の章に出る（`<Leader>` にした Space も、オペレータのあとの行が残る）
    #[test]
    fn every_vim_key_is_in_the_vim_keys_chapter() {
        let text = key_list(UiLanguage::En);
        let vim = chapter(&text, "Vim keys");
        for binding in keymap::VIM {
            let key = code(&key_name(binding.lead, binding.chord));
            assert!(vim.contains(&format!("| {key} |")), "{key}");
        }
    }

    /// どの Ex コマンドも、「Ex コマンド」の章に出る
    #[test]
    fn every_ex_command_is_in_the_ex_commands_chapter() {
        let text = key_list(UiLanguage::En);
        let ex = chapter(&text, "Ex commands");
        for entry in EX_COMMANDS {
            let name = code(&format!(":{}", entry.name));
            assert!(ex.contains(&format!("| {name} |")), "{name}");
        }
    }

    /// 表の行は、どれも見出しと同じ数のセルを持ち、空のセルがない（`|` とバッククォートのキーでも崩れない）
    #[test]
    fn every_table_row_has_all_its_cells() {
        let text = key_list(UiLanguage::En);
        let mut width = 0;
        for line in text.lines() {
            if !line.starts_with('|') {
                width = 0;
                continue;
            }
            if line.starts_with("| ---") {
                continue;
            }
            let row = cells(line);
            if width == 0 {
                width = row.len();
            }
            assert_eq!(row.len(), width, "{line}");
            assert!(row.iter().all(|cell| !cell.is_empty()), "{line}");
        }
    }

    /// 「Vim のキー」の章: `<Leader>` のキー（既定は Space）は「最初のキー」の頭に `<Leader>` の行があり、
    /// 表の Space の行はオペレータのあとだけになる。使わない設定なら、`<Leader>` の行はなく Space はどこでも右へ
    #[test]
    fn the_leader_key_is_shown_in_the_vim_keys_chapter() {
        let space = |leader: &Leader| -> Vec<Vec<String>> {
            let text = markdown(UiLanguage::En, &shortcuts(), leader, true);
            rows(chapter(&text, "Vim keys"))
                .into_iter()
                .filter(|row| row[0] == "`Space`")
                .collect()
        };
        let with = space(&leader());
        assert_eq!(
            with,
            [
                [
                    "`Space`",
                    "N V",
                    "Run an app command (the next key says which)"
                ],
                ["`Space`", "O", "Right"],
            ]
        );
        let without = space(&Leader {
            key: None,
            ..leader()
        });
        assert_eq!(without, [["`Space`", "N V O", "Right"]]);
    }

    /// `<Leader>` のあとのキーの章: `<Leader>` のキーと、そのあとのキーで呼ぶコマンド（名前と ID）
    #[test]
    fn the_leader_chapter_lists_the_keys_after_it() {
        let text = key_list(UiLanguage::En);
        let leader_keys = chapter(&text, "Keys after `<Leader>`");
        assert!(leader_keys.starts_with("`<Leader>` is `Space`, set with vim.leader."));
        assert_eq!(
            rows(leader_keys),
            [
                ["Key", "Command"],
                ["`<Leader>/`", "Find `find.open`"],
                ["`<Leader>d`", "Compare with HEAD `diff.compare_with_head`"],
                ["`<Leader>f`", "Go to File `palette.go_to_file`"],
                ["`<Leader>k`", "Keys `zz.show_keys`"],
                ["`<Leader>p`", "Command Palette `palette.commands`"],
            ]
        );
        assert!(
            !text.contains("(changed in settings)"),
            "既定の設定に印はない"
        );
    }

    /// `<Leader>` のキーと、そのあとのキーを設定で変えると、変えた行に印が付く
    #[test]
    fn leader_keys_changed_in_settings_are_marked() {
        // `,` にして、`f` を保存に変え、`w` を足す
        let mut changed = leader();
        changed.key = Some(VimKey::Char(','));
        changed.commands[2] = LeaderCommand {
            key: 'f',
            command: CommandId::Save,
            label: "Save",
        };
        changed.commands.push(LeaderCommand {
            key: 'w',
            command: CommandId::Save,
            label: "Save",
        });
        let text = markdown(UiLanguage::En, &shortcuts(), &changed, true);
        let leader_keys = chapter(&text, "Keys after `<Leader>`");
        assert!(
            leader_keys
                .starts_with("`<Leader>` is `,` (changed in settings), set with vim.leader.")
        );
        let listed = rows(leader_keys);
        assert_eq!(
            listed[3],
            ["`<Leader>f`", "Save `file.save` (changed in settings)"]
        );
        assert_eq!(
            listed[6],
            ["`<Leader>w`", "Save `file.save` (changed in settings)"]
        );
        assert_eq!(listed[1][1], "Find `find.open`", "変えていない行");
        assert!(
            chapter(&text, "Vim keys").contains("| `,` (changed in settings) | N V |"),
            "「Vim のキー」の章の `<Leader>` の行"
        );
    }

    /// `<Leader>` を使わない設定なら、そう書いて表を出さない
    #[test]
    fn the_leader_chapter_says_when_the_leader_is_not_used() {
        let off = Leader {
            key: None,
            ..leader()
        };
        let text = markdown(UiLanguage::En, &shortcuts(), &off, true);
        let leader_keys = chapter(&text, "Keys after `<Leader>`");
        assert!(leader_keys.starts_with("`<Leader>` is not used"));
        assert_eq!(rows(leader_keys), Vec::<Vec<String>>::new());
    }

    /// ショートカットの章: すべてを検索の行に Shift 2 回が出る（理由には間の長さ（`MAX_INTERVAL`）と、止める設定を
    /// 書く）。ほかのコマンドの行には出ない
    #[test]
    fn search_everywhere_lists_double_shift() {
        let mut list = shortcuts();
        list.push(AppCommandKeys {
            id: CommandId::ToggleSearchEverywhere,
            label: Some(crate::text!("Search Everywhere")),
            keys: Vec::new(),
            changed: false,
        });
        let text = markdown(UiLanguage::En, &list, &leader(), true);
        let lines: Vec<&str> = chapter(&text, "App shortcuts")
            .lines()
            .filter(|line| line.contains("shift shift"))
            .collect();
        assert_eq!(
            lines,
            [
                "| Search Everywhere `palette.search_everywhere` | `shift shift` | `shift shift` | Anywhere | Shift alone, twice within 350 ms, with no other key, click or scroll between. Not counted while an input method is composing text. Turn off with double_shift = false under [palette] in the settings |"
            ]
        );
        assert!(!key_list(UiLanguage::En).contains("shift shift"));
    }

    /// ショートカットの章: 設定で変えたショートカットは、コマンドの欄に印が付く
    #[test]
    fn shortcuts_changed_in_settings_are_marked() {
        let mut changed = shortcuts();
        changed[1].changed = true;
        let text = markdown(UiLanguage::En, &changed, &leader(), true);
        let shortcuts = chapter(&text, "App shortcuts");
        assert!(
            shortcuts.contains("| Keys `zz.show_keys` (changed in settings) |"),
            "{shortcuts}"
        );
        assert!(shortcuts.contains("| New Tab `workspace.new_tab` |"));
    }

    /// 設定 `vim.label_jump` を切った一覧は、`g` のあとの `gs` の行を出さない（キーガイドと同じ）
    #[test]
    fn the_key_list_leaves_out_gs_when_label_jump_is_off() {
        for label_jump in [true, false] {
            let text = markdown(UiLanguage::En, &shortcuts(), &leader(), label_jump);
            let gs = rows(chapter(&text, "Vim keys"))
                .into_iter()
                .filter(|row| row[0] == "`gs`")
                .count();
            assert_eq!(gs, usize::from(label_jump), "{label_jump}");
        }
    }

    /// 同じ入力なら同じ出力
    #[test]
    fn the_same_input_makes_the_same_text() {
        assert_eq!(key_list(UiLanguage::Ja), key_list(UiLanguage::Ja));
    }
}
