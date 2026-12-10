//! キーの台帳: どのキーが何をするか、Neovim と同じか（違えば理由）、まだないもの・入れないものとその理由を
//! 1 つの Markdown にする（`zz --keys`、パレットの `zz: show keys`、`:help`）。
//!
//! 中身は表から作り、手で書き写さない: Vim の割り当ての表（[`keymap::VIM`] と [`keymap::describe`]）、表に
//! 載らないキーと決めごと（[`crate::vim::ledger`]）、表表示の読み替え（[`table::key_rows`]）、Ex コマンド
//! （[`EX_COMMANDS`]）、アプリのショートカット（Shell がコマンドの表と設定から作って渡す [`AppCommandKeys`]）、
//! `<Leader>`（Shell が設定から作って渡す [`Leader`]）。文は今の言語に訳す（どの文も英語の `crate::text!`）。
//!
//! キーは渡された設定で効いているもの（アプリの中では今の設定、`zz --keys` では既定の設定）。設定で既定から
//! 変えた行には印を付ける。
//!
//! どの章のどの表の行にも、先頭の列に番号（`章-連番`。`3-12`）を付ける。連番は章の中で通し（節をまたいでも続く）で、
//! 並びから作る（行を足すとずれる）。
//!
//! 同じ入力なら同じ出力（日付・版・OS を入れない）。

use crate::app::{double_shift, table};
use crate::command::CommandId;
use crate::config::{KeysConfig, VimConfig};
use crate::i18n::{UiLanguage, fill, translate};
use crate::vim::ex_catalog::EX_COMMANDS;
use crate::vim::keymap::{
    self, Binding, Bound, Lead, Leader, Operator, Origin, Place, Places, VimKey, key_name,
};
use crate::vim::ledger::{self, Row, Stance};
use crate::vim::{GuideEntry, ledger::Note};

/// アプリのショートカット 1 つ（Shell がコマンドの表と設定から作って渡す。Core は Action を知らない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppCommandKeys {
    /// コマンド（台帳には ID の `workspace.new_tab` を出す）
    pub id: CommandId,
    /// 名前（英語の `crate::text!`。パレット・メニューに出す名前。どこにも出さないコマンドは `None` で、ID だけを出す）
    pub label: Option<&'static str>,
    /// 割り当てたキー（空ならキーなし。パレットからだけ）
    pub keys: Vec<LedgerKey>,
    /// 設定（`[keys.shortcuts]`）で既定のキーから変えた（台帳に印を付ける）
    pub changed: bool,
}

/// ショートカットのキー 1 つ（効く文脈ごと）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerKey {
    /// macOS のキー（GPUI の書き方のまま: `cmd-shift-p`）。空ならその OS では割り当てない
    pub macos: Vec<String>,
    /// Linux のキー
    pub linux: Vec<String>,
    /// 効く所の呼び名（英語の `crate::text!`。どこでも効くなら `None`）
    pub scope: Option<&'static str>,
    /// zz が決めたキーなら、その理由（英語の `crate::text!`）
    pub reason: Option<&'static str>,
}

/// キーの台帳（Markdown）。`shortcuts` と `leader` は、出す設定で効いているもの
#[must_use]
pub fn markdown(language: UiLanguage, shortcuts: &[AppCommandKeys], leader: &Leader) -> String {
    let mut doc = Doc {
        language,
        out: String::new(),
        chapter: 0,
        rows: 0,
    };
    doc.introduction();
    doc.vim_keys(leader);
    doc.other_vim_keys();
    doc.table_view(leader);
    doc.ex_commands();
    doc.shortcuts(shortcuts);
    doc.leader_keys(leader);
    doc.differences();
    doc.not_in_zz();
    doc.out
}

/// 空のセルに出すもの
const NONE: &str = "—";

/// 上の行と同じなら「同上」にするセルの長さ（文字の数）。短いセル（「同じ」・キーの場所など）はそのまま出す
const REPEATED_FROM: usize = 24;

/// 1 章の小見出しに入る行か（前置きで分ける）
type Belongs = fn(Option<Lead>) -> bool;

/// `<Leader>` のあとのキーを並べる章
const LEADER: usize = 6;

/// Neovim と意図して違う決めごとを並べる章（1・2・4 章の「一部違う」が、この章の行の番号を指す）
const DIFFERENCES: usize = 7;

/// zz にないものを並べる章
const NOT_IN_ZZ: usize = 8;

/// Ex コマンドの章
const EX_CHAPTER: usize = 4;

/// 7 章に並ぶ決めごと（Neovim と意図して違うもの）と、その「zz では」の文。並びが 7 章の行の番号になる
fn differences() -> impl Iterator<Item = (&'static Note, &'static str)> {
    ledger::NOTES.iter().filter_map(|note| match note.stance {
        Stance::Differs { zz, .. } => Some((note, zz)),
        Stance::Planned | Stance::OnRequest | Stance::Rejected => None,
    })
}

/// 7 章の行のうち、`is_row` で見分ける台帳の行を指す決めごとの連番（1 から）
fn differences_on(is_row: impl Fn(Row) -> bool) -> Vec<usize> {
    differences()
        .enumerate()
        .filter(|(_, (note, _))| note.rows.iter().any(|&row| is_row(row)))
        .map(|(index, _)| index + 1)
        .collect()
}

/// 書きかけの文書
struct Doc {
    language: UiLanguage,
    out: String,
    /// 書いている章の番号（1 から。章を始める前は 0）
    chapter: usize,
    /// 書いている章で、もう番号を付けた表の行の数
    rows: usize,
}

impl Doc {
    fn t(&self, english: &'static str) -> &'static str {
        translate(self.language, english)
    }

    /// 章を始める（見出しは `## 6. …`）。行の番号の連番は 1 からにする
    fn chapter(&mut self, number: usize, english: &'static str) {
        self.chapter = number;
        self.rows = 0;
        let title = self.t(english);
        self.out.push_str("## ");
        self.out.push_str(&number.to_string());
        self.out.push_str(". ");
        self.out.push_str(title);
        self.out.push_str("\n\n");
    }

    fn heading(&mut self, level: usize, english: &'static str) {
        let title = self.t(english);
        self.out.push_str(&"#".repeat(level));
        self.out.push(' ');
        self.out.push_str(title);
        self.out.push_str("\n\n");
    }

    /// 章の番号などを埋める段落（番号の直書きを避ける）
    fn paragraph_filled(&mut self, english: &'static str, args: &[String]) {
        let text = fill(self.t(english), args);
        self.out.push_str(&text);
        self.out.push_str("\n\n");
    }

    fn paragraph(&mut self, english: &'static str) {
        let text = self.t(english);
        self.out.push_str(text);
        self.out.push_str("\n\n");
    }

    /// 表。見出しは英語の `crate::text!` で、セルは書き上げたもの（空なら「—」）。先頭に番号の列を足す（`章-連番`）。
    /// 最後の列（理由・Neovim との関係）の長いセルが上の行と同じなら「同上」にする（同じ理由が続く行を読みやすく）
    fn table(&mut self, header: &[&'static str], rows: &[Vec<String>]) {
        let header: Vec<&str> = std::iter::once(crate::text!("No."))
            .chain(header.iter().copied())
            .map(|title| self.t(title))
            .collect();
        self.row(&header);
        self.out.push('|');
        self.out.push_str(&" --- |".repeat(header.len()));
        self.out.push('\n');
        let same = self.cell(crate::text!("Same as above"));
        let mut above: Option<&Vec<String>> = None;
        for row in rows {
            self.rows += 1;
            let number = format!("{}-{}", self.chapter, self.rows);
            let cells: Vec<&str> = std::iter::once(number.as_str())
                .chain(row.iter().enumerate().map(|(column, cell)| {
                    let repeated = column + 1 == row.len()
                        && cell.chars().count() >= REPEATED_FROM
                        && above.is_some_and(|above| above.get(column) == Some(cell));
                    if cell.is_empty() {
                        NONE
                    } else if repeated {
                        same.as_str()
                    } else {
                        cell.as_str()
                    }
                }))
                .collect();
            self.row(&cells);
            above = Some(row);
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

    /// Neovim との関係のセル。`notes` は、この行を指す 7 章の決めごと（`ledger::NOTES`）の連番
    /// （[`differences_on`]）。指されていれば、同じキーでも細かい所が違うので、「同じ」でなく「一部違う（7-3）」と出す
    fn origin(&self, origin: Origin, notes: &[usize]) -> String {
        match origin {
            Origin::Neovim if !notes.is_empty() => {
                let numbers: Vec<String> = notes
                    .iter()
                    .map(|note| format!("{DIFFERENCES}-{note}"))
                    .collect();
                let numbers = numbers.join(self.t(crate::text!(", ")));
                escape(&fill(
                    self.t(crate::text!("partly differs ({})")),
                    &[numbers],
                ))
            }
            Origin::Neovim => self.cell(crate::text!("same")),
            Origin::Differs(reason) => {
                format!(
                    "{}: {}",
                    self.cell(crate::text!("differs")),
                    self.cell(reason)
                )
            }
            Origin::Own(reason) => {
                format!(
                    "{}: {}",
                    self.cell(crate::text!("zz only")),
                    self.cell(reason)
                )
            }
        }
    }

    fn introduction(&mut self) {
        self.heading(1, crate::text!("Keys"));
        self.paragraph(crate::text!(
            "Which key does what in zz, whether it works as in Neovim, and why where it does not. Made from the key tables of zz and the settings: in the app, the keys of your settings (rows changed from the defaults are marked); zz --keys prints the default keys."
        ));
        self.paragraph(crate::text!(
            "Where: N = Normal, V = Visual, O = after an operator (d, c, y and so on)."
        ));
        self.paragraph_filled(
            crate::text!(
                "Neovim: same = the key does the same as in Neovim. Partly differs = the same key, but zz differs in a detail (written in chapter {}). Differs and zz only come with the reason."
            ),
            &[DIFFERENCES.to_string()],
        );
        self.paragraph(crate::text!(
            "Numbers shift when rows are added. When pointing to a row, give the key as well."
        ));
    }

    /// 1 章。`<Leader>` のキーがあれば「最初のキー」の頭に `<Leader>` の行を置き、そのキーの表の行からは
    /// `<Leader>` になる場所（Normal・Visual）を外す（外して場所が残らなければ行ごと出さない）
    fn vim_keys(&mut self, leader: &Leader) {
        self.chapter(1, crate::text!("Vim keys"));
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
                    self.origin(
                        // 章の番号は直書き。`Origin::Own` は i18n のキーをそのまま持ち、埋める口がない
                        Origin::Own(crate::text!(
                            "The key is set with vim.leader. The keys after it are in chapter 6"
                        )),
                        &[],
                    ),
                ]);
            }
            rows.extend(
                keymap::VIM
                    .iter()
                    .filter(|binding| belongs(binding.lead))
                    .filter_map(|binding| {
                        let places = typed_places(binding, leader);
                        (!places.is_empty()).then(|| {
                            vec![
                                code(&key_name(binding.lead, binding.chord)),
                                places_letters(&places),
                                self.cell(keymap::describe(binding.bound)),
                                self.origin(
                                    binding.origin,
                                    &differences_on(|row| row.is_binding(binding)),
                                ),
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
                    crate::text!("Neovim"),
                ],
                &rows,
            );
        }
    }

    fn other_vim_keys(&mut self) {
        self.chapter(2, crate::text!("Other Vim keys"));
        self.heading(3, crate::text!("Keys outside the table"));
        let rows: Vec<Vec<String>> = ledger::UNBOUND_KEYS
            .iter()
            .map(|key| {
                vec![
                    codes(key.keys),
                    self.cell(key.mode),
                    self.cell(key.about),
                    self.origin(key.origin, &differences_on(|row| row.is_unbound_key(key))),
                ]
            })
            .collect();
        self.table(
            &[
                crate::text!("Key"),
                crate::text!("Mode"),
                crate::text!("Does"),
                crate::text!("Neovim"),
            ],
            &rows,
        );
        let lists: [(&'static str, &[GuideEntry]); 6] = [
            (
                crate::text!("Text objects (after i or a)"),
                ledger::TEXT_OBJECTS,
            ),
            (crate::text!("Registers (after \")"), ledger::REGISTERS),
            (crate::text!("Set a mark (after m)"), ledger::SET_MARK),
            (
                crate::text!("Jump to a mark (after ' or `)"),
                ledger::JUMP_MARK,
            ),
            (crate::text!("Record a macro (after q)"), ledger::RECORD),
            (crate::text!("Play a macro (after @)"), ledger::PLAY),
        ];
        for (title, hints) in lists {
            self.heading(3, title);
            let rows: Vec<Vec<String>> = hints
                .iter()
                .map(|hint| {
                    let keys: Vec<&str> = hint.keys.split(' ').collect();
                    vec![codes(&keys), self.cell(hint.description)]
                })
                .collect();
            self.table(&[crate::text!("Key"), crate::text!("Does")], &rows);
        }
    }

    fn table_view(&mut self, leader: &Leader) {
        self.chapter(3, crate::text!("Table view (CSV / TSV)"));
        self.paragraph(crate::text!(
            "With Vim on, the table view reads the same Vim keys in terms of cells and rows. A key gets one row for each set of places where it does the same. — means the key does nothing there, and keys missing here do nothing in the table."
        ));
        self.heading(3, crate::text!("Keys"));
        let mut rows = Vec::new();
        for row in table::key_rows(keymap::VIM, leader) {
            let key = code(&key_name(row.lead, row.chord));
            // 説明の組が同じ場所はまとめる
            let mut groups: Vec<(Vec<Place>, Option<&'static str>, Option<&'static str>)> =
                Vec::new();
            for meaning in &row.places {
                match groups
                    .iter_mut()
                    .find(|(_, text, table)| (*text, *table) == (meaning.text, meaning.table))
                {
                    Some((places, ..)) => places.push(meaning.place),
                    None => groups.push((vec![meaning.place], meaning.text, meaning.table)),
                }
            }
            // キーは行ごとに書く（空の欄の「—」は「そこでは何もしない」だけにする）
            for (places, text, table) in groups {
                rows.push(vec![
                    key.clone(),
                    places_letters(&places),
                    text.map_or_else(String::new, |text| self.cell(text)),
                    table.map_or_else(String::new, |table| self.cell(table)),
                ]);
            }
        }
        self.table(
            &[
                crate::text!("Key"),
                crate::text!("Where"),
                crate::text!("Text"),
                crate::text!("Table"),
            ],
            &rows,
        );
        self.heading(3, crate::text!("Where the table differs from the text"));
        let rows: Vec<Vec<String>> = table::TABLE_NOTES
            .iter()
            .map(|note| {
                let verdict = match note.verdict {
                    table::TableVerdict::Keep => self.cell(crate::text!("keep")),
                    table::TableVerdict::Aligned => self.cell(crate::text!("aligned with Vim")),
                };
                vec![
                    codes(note.keys),
                    self.cell(note.mode),
                    self.cell(note.text),
                    self.cell(note.table),
                    verdict,
                    self.cell(note.reason),
                ]
            })
            .collect();
        self.table(
            &[
                crate::text!("Key"),
                crate::text!("Mode"),
                crate::text!("Text"),
                crate::text!("Table now"),
                crate::text!("Decision"),
                crate::text!("Why"),
            ],
            &rows,
        );
        self.heading(3, crate::text!("Other keys"));
        let rows: Vec<Vec<String>> = table::TABLE_UNBOUND_KEYS
            .iter()
            .map(|key| vec![codes(key.keys), self.cell(key.about)])
            .collect();
        self.table(&[crate::text!("Key"), crate::text!("Does")], &rows);
        self.heading(3, crate::text!("Ex commands in the table"));
        self.paragraph_filled(
            crate::text!(
                "Besides the Ex commands (chapter {}), : in the table view reads these. In the text view they are not commands."
            ),
            &[EX_CHAPTER.to_string()],
        );
        let rows: Vec<Vec<String>> = table::TABLE_EX_COMMANDS
            .iter()
            .map(|entry| {
                vec![
                    code(&format!(":{}", entry.name)),
                    self.cell(entry.description),
                    self.origin(entry.origin, &[]),
                ]
            })
            .collect();
        self.table(
            &[
                crate::text!("Command"),
                crate::text!("Does"),
                crate::text!("Neovim"),
            ],
            &rows,
        );
    }

    fn ex_commands(&mut self) {
        self.chapter(EX_CHAPTER, crate::text!("Ex commands"));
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
                    self.origin(entry.origin, &differences_on(|row| row.is_ex(entry))),
                ]
            })
            .collect();
        self.table(
            &[
                crate::text!("Command"),
                crate::text!("Also"),
                crate::text!("Does"),
                crate::text!("Neovim"),
            ],
            &rows,
        );
    }

    fn shortcuts(&mut self, shortcuts: &[AppCommandKeys]) {
        self.chapter(5, crate::text!("App shortcuts"));
        self.paragraph(crate::text!(
            "Keys are written as the app reads them (cmd = Command, alt = Option on macOS). The view toggles share one family: ctrl-cmd on macOS, ctrl-alt on Linux. Commands without keys are in the command palette."
        ));
        self.paragraph(crate::text!(
            "On Linux with Vim on, Vim takes these Ctrl keys in the text before the shortcuts: Ctrl-R V A X D U F B E Y ^ O I L in Normal and Visual, Ctrl-W U O R T D Y in Insert. Ctrl-6 is read as Ctrl-^. So Ctrl-F (find), Ctrl-O (open file), Ctrl-D (Super-d works in the text too), Ctrl-E, Ctrl-6 (tab 6) and, in Insert, Ctrl-W (close tab), Ctrl-T (new tab) and Ctrl-Y (redo; Ctrl-Shift-z works in the text too) work as shortcuts only elsewhere (the find bar and Open File are also in the command palette). In Normal and Visual, Ctrl-A adds to a number as in Neovim (Select All is in the right-click menu); in Insert it still selects all."
        ));
        self.paragraph(crate::text!(
            "In Normal and Visual, Ctrl-H is Backspace (h), Ctrl-J and Ctrl-N are j, Ctrl-P is k and Ctrl-M is Enter (+); in Insert and Replace, Ctrl-H is Backspace, Ctrl-J and Ctrl-M are Enter and Ctrl-I is Tab (as in Neovim). In the text, these keys give way to a shortcut on the same key: on Linux, Ctrl-H (replace, in every mode) and Ctrl-P (go to file) stay shortcuts; on macOS, Ctrl-H in Insert and Replace stays the text-field key."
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
        self.heading(3, crate::text!("Markdown preview"));
        self.paragraph(crate::text!(
            "In the preview (Toggle Markdown Preview, :set preview) nothing is typed, so these keys read on with or without Vim. <Leader> keys do not work there. Keys opens in the preview."
        ));
        let rows: Vec<Vec<String>> = super::preview::KEYS
            .iter()
            .map(|row| vec![codes(&row.names()), self.cell(row.description)])
            .collect();
        self.table(&[crate::text!("Key"), crate::text!("Does")], &rows);
    }

    /// 5 章のキー 1 つの、コマンドの右のセル（macOS・Linux・効く所・理由）
    fn shortcut_cells(&self, key: &LedgerKey) -> Vec<String> {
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

    /// 5 章の Shift 2 回（[`double_shift::COMMAND`] の行に足す）の、コマンドの右のセル。Shift 2 回はキーの割り当てでなく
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

    /// 6 章: `<Leader>` のあとのキー（効いているものだけ。`<Leader>` を使わない設定なら表を出さない）
    fn leader_keys(&mut self, leader: &Leader) {
        self.chapter(LEADER, crate::text!("Keys after `<Leader>`"));
        let Some(key) = leader.key else {
            self.paragraph(crate::text!(
                "`<Leader>` is not used (vim.leader = \"none\"). Set a key there to run app commands with it and the key after it ([keys.leader])."
            ));
            return;
        };
        let key = self.mark(
            code(&key_name(None, key)),
            Some(key) != default_leader_key(),
        );
        let text = fill(
            self.t(crate::text!(
                "`<Leader>` is {}, set with vim.leader. In Normal and Visual mode, in the text and in the table, the key after it runs an app command. After an operator or another prefix, the key keeps its meaning in chapter 1. The keys after it are set in [keys.leader]."
            )),
            &[key],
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

    fn differences(&mut self) {
        self.chapter(
            DIFFERENCES,
            crate::text!("Different from Neovim on purpose"),
        );
        self.paragraph(crate::text!(
            "The automatic comparison with Neovim (the diff test) also treats these differences as allowed."
        ));
        let rows: Vec<Vec<String>> = differences()
            .map(|(note, zz)| {
                vec![
                    codes(note.keys),
                    self.cell(note.neovim),
                    self.cell(zz),
                    self.cell(note.reason),
                ]
            })
            .collect();
        self.table(
            &[
                crate::text!("Key"),
                crate::text!("In Neovim"),
                crate::text!("In zz"),
                crate::text!("Why"),
            ],
            &rows,
        );
    }

    fn not_in_zz(&mut self) {
        self.chapter(NOT_IN_ZZ, crate::text!("Not in zz"));
        let order = [
            (Stance::Planned, crate::text!("planned")),
            (Stance::OnRequest, crate::text!("on request")),
            (Stance::Rejected, crate::text!("rejected")),
        ];
        let mut rows = Vec::new();
        for (stance, status) in order {
            let notes = ledger::NOTES.iter().filter(|note| note.stance == stance);
            rows.extend(notes.map(|note: &Note| {
                vec![
                    codes(note.keys),
                    self.cell(note.neovim),
                    self.cell(status),
                    self.cell(note.reason),
                ]
            }));
        }
        self.table(
            &[
                crate::text!("Key"),
                crate::text!("In Neovim"),
                crate::text!("Status"),
                crate::text!("Why"),
            ],
            &rows,
        );
    }
}

/// 既定の設定の `<Leader>` のキー（変えていれば台帳に印を付ける）
fn default_leader_key() -> Option<VimKey> {
    VimConfig::default().leader
}

/// 行の場所（Normal・Visual・オペレータのあとの順。オペレータのあとは `d` で代表する）
fn places_in(places: Places) -> Vec<Place> {
    let all = [
        Place::Normal,
        Place::Visual,
        Place::AfterOperator(Operator::Delete),
    ];
    all.into_iter()
        .filter(|&place| places.contains(place))
        .collect()
}

/// 割り当ての表の行を打てる場所（Normal・Visual・オペレータのあとの順）: `<Leader>` のキーの前置きのない行からは、
/// `<Leader>` になる場所（Normal・Visual）を外す（残らなければ空）。使用回数の表（[`crate::app::usage`]）も、
/// この決め方で Vim のキーの行の場所を出す
pub(crate) fn typed_places(binding: &Binding, leader: &Leader) -> Vec<Place> {
    places_in(binding.places)
        .into_iter()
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

/// キーを 1 つずつコードにして並べる（なければ空）
fn codes(keys: &[&str]) -> String {
    keys.iter()
        .map(|key| code(key))
        .collect::<Vec<_>>()
        .join(" ")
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
                keys: vec![LedgerKey {
                    macos: vec!["cmd-t".to_string()],
                    linux: vec!["ctrl-t".to_string(), "super-t".to_string()],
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

    /// 既定の設定の台帳
    fn ledger(language: UiLanguage) -> String {
        markdown(language, &shortcuts(), &leader())
    }

    /// `## {chapter}. ` の章の、見出しのあとから次の章の前まで
    fn chapter(text: &str, chapter: usize) -> &str {
        let part = text.split(&format!("\n## {chapter}. ")).nth(1).unwrap();
        let part = part.split("\n## ").next().unwrap();
        part.split_once("\n\n").map_or(part, |(_, body)| body)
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

    /// 表の行から、先頭の番号の列を外したもの（`| 1-3 | `w` | …` → `| `w` | …`）
    fn without_number(line: &str) -> &str {
        line.match_indices('|')
            .nth(1)
            .map_or(line, |(index, _)| &line[index..])
    }

    #[test]
    fn has_the_eight_chapters() {
        let text = ledger(UiLanguage::En);
        for chapter in [
            "## 1. Vim keys",
            "## 2. Other Vim keys",
            "## 3. Table view (CSV / TSV)",
            "## 4. Ex commands",
            "## 5. App shortcuts",
            "## 6. Keys after `<Leader>`",
            "## 7. Different from Neovim on purpose",
            "## 8. Not in zz",
        ] {
            assert!(text.contains(&format!("\n{chapter}\n")), "{chapter}");
        }
    }

    /// 表表示でだけ読む Ex コマンド（`:B11` `:goto B11`）は、3 章の終わりに並び、4 章（どこでも読む Ex コマンド）には
    /// 出さない。日本語では説明と Neovim との関係も訳す
    #[test]
    fn table_ex_commands_close_the_table_chapter() {
        let text = ledger(UiLanguage::En);
        let table = chapter(&text, 3);
        let section = table
            .split("### Ex commands in the table\n\n")
            .nth(1)
            .unwrap();
        let rows: Vec<Vec<String>> = section
            .lines()
            .filter(|line| line.starts_with('|') && !line.starts_with("| ---"))
            .skip(1)
            .map(|line| cells(without_number(line)))
            .collect();
        let names: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
        assert_eq!(names, ["`:B11`", "`:goto B11`"]);
        assert!(rows[0][2].starts_with("zz only: "), "{rows:?}");
        assert!(rows[1][2].starts_with("differs: "), "{rows:?}");
        assert!(!chapter(&text, 4).contains("B11"));
        let japanese = ledger(UiLanguage::Ja);
        let table = chapter(&japanese, 3);
        assert!(table.contains("### 表の Ex コマンド\n"));
        assert!(table.contains("そのセルへ移る"));
        assert!(table.contains("Neovim の :goto"));
    }

    /// 割り当ての表のどの行のキーも、1 章に出る（`<Leader>` にした Space も、オペレータのあとの行が残る）
    #[test]
    fn every_vim_key_is_in_the_first_chapter() {
        let text = ledger(UiLanguage::En);
        let first = &text[..text.find("## 2.").unwrap()];
        for binding in keymap::VIM {
            let key = code(&key_name(binding.lead, binding.chord));
            assert!(first.contains(&format!("| {key} |")), "{key}");
        }
    }

    /// 表の行は、どれも見出しと同じ数のセルを持ち、空のセルがない（`|` とバッククォートのキーでも崩れない）
    #[test]
    fn every_table_row_has_all_its_cells() {
        let text = ledger(UiLanguage::En);
        let mut columns = None;
        for line in text.lines() {
            if !line.starts_with('|') {
                columns = None;
                continue;
            }
            let row = cells(line);
            let columns = *columns.get_or_insert(row.len());
            assert_eq!(row.len(), columns, "{line}");
            assert!(row.iter().all(|cell| !cell.is_empty()), "{line}");
        }
        assert!(text.contains("| `\\|` |"), "`|` の行");
        assert!(text.contains("| `` ` `` |"), "バッククォートの行");
    }

    /// zz だけのキーと Neovim と違うキーには、理由が出る
    #[test]
    fn reasons_are_shown() {
        let text = ledger(UiLanguage::En);
        for binding in keymap::VIM {
            if let Some(reason) = binding.origin.reason() {
                assert!(text.contains(&escape(reason)), "{reason}");
            }
        }
        for note in ledger::NOTES {
            assert!(text.contains(&escape(note.reason)), "{}", note.reason);
        }
    }

    /// 7 章の表の列は「キー・Neovim では・zz では・理由」、8 章は「キー・Neovim では・状態・理由」で、どの決めごとも
    /// 自分の行の番号のところに、その並びで出る（理由が上の行と同じなら「同上」）
    #[test]
    fn chapters_seven_and_eight_show_each_note_in_its_columns() {
        let text = ledger(UiLanguage::En);
        // 章の表の行（見出しの行と、番号の付いた行）
        let table = |chapter: usize| -> Vec<Vec<String>> {
            let part = text.split(&format!("\n## {chapter}. ")).nth(1).unwrap();
            let part = part.split("\n## ").next().unwrap();
            part.lines()
                .filter(|line| line.starts_with('|') && !line.starts_with("| ---"))
                .map(cells)
                .collect()
        };
        // 決めごとから組み立てた行（`cells` は `\|` を `|` に戻すので、ここもそろえる）
        let expected = |number: String, note: &Note, third: &str, above: Option<&Note>| {
            let keys = if note.keys.is_empty() {
                NONE.to_string()
            } else {
                codes(note.keys).replace("\\|", "|")
            };
            let repeated = above.is_some_and(|above| above.reason == note.reason)
                && note.reason.chars().count() >= REPEATED_FROM;
            let reason = if repeated {
                "Same as above"
            } else {
                note.reason
            };
            vec![
                number,
                keys,
                note.neovim.to_string(),
                third.to_string(),
                reason.to_string(),
            ]
        };

        let seventh = table(DIFFERENCES);
        assert_eq!(seventh[0], ["No.", "Key", "In Neovim", "In zz", "Why"]);
        let notes: Vec<(&Note, &str)> = differences().collect();
        assert_eq!(seventh.len(), notes.len() + 1);
        for (index, &(note, zz)) in notes.iter().enumerate() {
            let above = index.checked_sub(1).map(|above| notes[above].0);
            let number = format!("{DIFFERENCES}-{}", index + 1);
            assert_eq!(seventh[index + 1], expected(number, note, zz, above));
        }

        let eighth = table(NOT_IN_ZZ);
        assert_eq!(eighth[0], ["No.", "Key", "In Neovim", "Status", "Why"]);
        let mut rows = 0;
        let mut above = None;
        for (stance, status) in [
            (Stance::Planned, "planned"),
            (Stance::OnRequest, "on request"),
            (Stance::Rejected, "rejected"),
        ] {
            for note in ledger::NOTES.iter().filter(|note| note.stance == stance) {
                rows += 1;
                let number = format!("{NOT_IN_ZZ}-{rows}");
                assert_eq!(eighth[rows], expected(number, note, status, above));
                above = Some(note);
            }
        }
        assert_eq!(eighth.len(), rows + 1);
    }

    /// 7 章の決めごとが指す行は、1・2・4 章の「Neovim」の欄が「同じ」でない。由来が同じ行は「一部違う」で、
    /// 指している決めごとの 7 章の行の番号をすべて並べる（`partly differs (7-3, 7-21)`）
    #[test]
    fn rows_a_difference_points_to_are_not_shown_as_same() {
        let text = ledger(UiLanguage::En);
        let part = |from: &str, to: &str| {
            let start = text.find(from).unwrap();
            &text[start..start + text[start..].find(to).unwrap()]
        };
        let first = part("## 1.", "## 2.");
        let second = part("## 2.", "### Text objects");
        let fourth = part("## 4.", "## 5.");
        // 行の頭（キーの列から）で引いた行の、最後のセル（「同上」なら、上の行のセル）
        let neovim = |chapter: &str, head: &str| -> Vec<String> {
            let lines: Vec<&str> = chapter.lines().collect();
            let found: Vec<String> = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| without_number(line).starts_with(head))
                .map(|(index, _)| {
                    lines[..=index]
                        .iter()
                        .rev()
                        .map(|line| cells(line).pop().unwrap())
                        .find(|cell| cell != "Same as above")
                        .unwrap()
                })
                .collect();
            assert!(!found.is_empty(), "{head}");
            found
        };
        // 7 章の決めごとのうち、`is_row` の行を指すものの番号（決めごとの並びから数え直す）
        let pointing = |is_row: &dyn Fn(Row) -> bool| -> Vec<String> {
            ledger::NOTES
                .iter()
                .filter(|note| matches!(note.stance, Stance::Differs { .. }))
                .enumerate()
                .filter(|(_, note)| note.rows.iter().any(|&row| is_row(row)))
                .map(|(index, _)| format!("{DIFFERENCES}-{}", index + 1))
                .collect()
        };
        let check = |origin: Origin, cells: Vec<String>, numbers: Vec<String>, head: &str| {
            assert!(!numbers.is_empty(), "{head}");
            for cell in cells {
                assert_ne!(cell, "same", "{head}");
                if origin == Origin::Neovim {
                    assert_eq!(
                        cell,
                        format!("partly differs ({})", numbers.join(", ")),
                        "{head}"
                    );
                }
            }
        };
        let mut marked = 0;
        for binding in keymap::VIM {
            let numbers = pointing(&|row| row.is_binding(binding));
            if !numbers.is_empty() {
                let key = code(&key_name(binding.lead, binding.chord));
                let head = format!("| {key} | {} |", places_letters(&places_in(binding.places)));
                check(binding.origin, neovim(first, &head), numbers, &head);
                marked += 1;
            }
        }
        for key in ledger::UNBOUND_KEYS {
            let numbers = pointing(&|row| row.is_unbound_key(key));
            if !numbers.is_empty() {
                let head = format!("| {} | {} |", codes(key.keys), key.mode);
                check(key.origin, neovim(second, &head), numbers, &head);
                marked += 1;
            }
        }
        for entry in EX_COMMANDS {
            let numbers = pointing(&|row| row.is_ex(entry));
            if !numbers.is_empty() {
                let head = format!("| {} |", code(&format!(":{}", entry.name)));
                check(entry.origin, neovim(fourth, &head), numbers, &head);
                marked += 1;
            }
        }
        assert!(marked > 30, "{marked}");
    }

    /// 「一部違う」の番号は、7 章のその決めごとの行を指す（書いた文書だけから確かめる）: 1 章の `w` の行は、
    /// 7 章の `w` `b` `e`（々 〆 〇 を漢字として数える）の行の番号を持つ
    #[test]
    fn partly_differs_points_to_the_row_of_chapter_seven() {
        let text = ledger(UiLanguage::En);
        let number = chapter(&text, DIFFERENCES)
            .lines()
            .find(|line| without_number(line).starts_with("| `w` `b` `e` |"))
            .map(|line| cells(line)[0].clone())
            .expect("7 章の `w` `b` `e` の行");
        assert!(number.starts_with("7-"), "{number}");
        let first = text.split("\n## 2. ").next().unwrap();
        let neovim = first
            .lines()
            .find(|line| without_number(line).starts_with("| `w` | N V O |"))
            .map(|line| cells(line).pop().unwrap())
            .expect("1 章の `w` の行");
        assert!(
            neovim.starts_with("partly differs (") && neovim.contains(&number),
            "{neovim} / {number}"
        );
    }

    /// どの章の表の行にも、先頭の列に `章-連番` の番号がある。連番は章ごとに 1 から抜けなく続く（節・表をまたいでも）
    #[test]
    fn rows_are_numbered_from_one_in_each_chapter() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let text = ledger(language);
            let header = translate(language, crate::text!("No."));
            let mut chapters = Vec::new();
            let mut next = 0;
            for line in text.lines() {
                if let Some(title) = line.strip_prefix("## ") {
                    let (number, _) = title.split_once(". ").unwrap();
                    chapters.push(number.parse::<usize>().unwrap());
                    next = 1;
                    continue;
                }
                if !line.starts_with('|') {
                    continue;
                }
                let first = cells(line).swap_remove(0);
                if first == header || first == "---" {
                    continue;
                }
                let chapter = chapters.last().copied().expect("章より前に表はない");
                assert_eq!(first, format!("{chapter}-{next}"), "{line}");
                next += 1;
            }
            assert_eq!(chapters, (1..=8).collect::<Vec<_>>());
            // どの章にも番号の付いた行がある
            for chapter in 1..=8 {
                assert!(text.contains(&format!("| {chapter}-1 |")), "{chapter}");
            }
        }
    }

    /// 印の出ない行で、7 章に項目のあるキーはない: 7 章のキーが 1・2・4 章の行の名前（`u` `Ctrl-R` `:noh`）なら、
    /// その項目は、その名前の行を指している。同じ名前でも意味の違う行（Visual の `u`）までは指さなくてよい。
    /// 打つ例（`gu0` `ci(`）は行の名前でないので見ない
    #[test]
    fn keys_in_chapter_six_point_to_their_rows() {
        let differences = ledger::NOTES
            .iter()
            .filter(|note| matches!(note.stance, Stance::Differs { .. }));
        for note in differences {
            for &key in note.keys {
                let bindings: Vec<_> = keymap::VIM
                    .iter()
                    .filter(|binding| key_name(binding.lead, binding.chord) == key)
                    .collect();
                let others: Vec<_> = ledger::UNBOUND_KEYS
                    .iter()
                    .filter(|other| other.keys.contains(&key))
                    .collect();
                let commands: Vec<_> = EX_COMMANDS
                    .iter()
                    .filter(|entry| format!(":{}", entry.name) == key)
                    .collect();
                if bindings.is_empty() && others.is_empty() && commands.is_empty() {
                    continue;
                }
                let points = note.rows.iter().any(|&row| {
                    bindings.iter().any(|binding| row.is_binding(binding))
                        || others.iter().any(|other| row.is_unbound_key(other))
                        || commands.iter().any(|entry| row.is_ex(entry))
                });
                assert!(points, "{key}（{}）", note.neovim);
            }
        }
    }

    /// 最後の列で上の行と同じ長い理由は「同上」にし、短いセル（「same」）はそのまま出す
    #[test]
    fn a_long_cell_repeated_from_the_row_above_is_written_as_same_as_above() {
        let text = ledger(UiLanguage::En);
        let row = |key: &str| {
            let line = text
                .lines()
                .find(|line| without_number(line).starts_with(&format!("| {key} |")))
                .expect("the row of the key");
            cells(without_number(line))
        };
        assert!(row("`:bn`")[3].starts_with("differs: "));
        assert_eq!(row("`:bp`")[3], "Same as above");
        assert_eq!(row("`h`")[3], "same");
        assert_eq!(row("`l`")[3], "same");
    }

    /// 1 章: `<Leader>` のキー（既定は Space）は「最初のキー」の頭に `<Leader>` の行があり、表の Space の行は
    /// オペレータのあとだけになる。使わない設定なら、`<Leader>` の行はなく Space はどこでも右へ
    #[test]
    fn the_leader_key_is_shown_in_the_first_chapter() {
        let rows = |leader: &Leader| -> Vec<Vec<String>> {
            let text = markdown(UiLanguage::En, &shortcuts(), leader);
            let first = chapter(&text, 1).to_string();
            first
                .lines()
                .filter(|line| without_number(line).starts_with("| `Space` |"))
                .map(|line| cells(without_number(line)))
                .collect()
        };
        let with = rows(&leader());
        assert_eq!(with.len(), 2, "{with:?}");
        assert_eq!(with[0][1], "N V");
        assert_eq!(with[0][2], "Run an app command (the next key says which)");
        assert!(with[0][3].starts_with("zz only: "), "{:?}", with[0]);
        assert_eq!(with[1][1], "O");
        let without = rows(&Leader {
            key: None,
            ..leader()
        });
        assert_eq!(without.len(), 1, "{without:?}");
        assert_eq!(without[0][1], "N V O");
    }

    /// 6 章: `<Leader>` のキーと、そのあとのキーで呼ぶコマンド（名前と ID）。既定から変えた行と、変えた
    /// `<Leader>` のキーに印が付く。使わない設定なら表を出さない
    #[test]
    fn chapter_six_lists_the_keys_after_the_leader() {
        let rows = |text: &str| -> Vec<Vec<String>> {
            chapter(text, LEADER)
                .lines()
                .filter(|line| line.starts_with('|') && !line.starts_with("| ---"))
                .map(cells)
                .collect()
        };
        let text = ledger(UiLanguage::En);
        assert!(chapter(&text, LEADER).starts_with("`<Leader>` is `Space`, set with vim.leader."));
        assert_eq!(
            rows(&text),
            [
                ["No.", "Key", "Command"],
                ["6-1", "`<Leader>/`", "Find `find.open`"],
                [
                    "6-2",
                    "`<Leader>d`",
                    "Compare with HEAD `diff.compare_with_head`"
                ],
                ["6-3", "`<Leader>f`", "Go to File `palette.go_to_file`"],
                ["6-4", "`<Leader>k`", "Keys `zz.show_keys`"],
                ["6-5", "`<Leader>p`", "Command Palette `palette.commands`"],
            ]
        );
        assert!(
            !text.contains("(changed in settings)"),
            "既定の設定に印はない"
        );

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
        let text = markdown(UiLanguage::En, &shortcuts(), &changed);
        assert!(
            chapter(&text, LEADER)
                .starts_with("`<Leader>` is `,` (changed in settings), set with vim.leader.")
        );
        let listed = rows(&text);
        assert_eq!(
            listed[3],
            [
                "6-3",
                "`<Leader>f`",
                "Save `file.save` (changed in settings)"
            ]
        );
        assert_eq!(
            listed[6],
            [
                "6-6",
                "`<Leader>w`",
                "Save `file.save` (changed in settings)"
            ]
        );
        assert_eq!(listed[1][2], "Find `find.open`", "変えていない行");
        let first = chapter(&text, 1);
        assert!(
            first.contains("| `,` (changed in settings) | N V |"),
            "1 章の `<Leader>` の行"
        );

        let off = Leader {
            key: None,
            ..leader()
        };
        let text = markdown(UiLanguage::En, &shortcuts(), &off);
        assert!(chapter(&text, LEADER).starts_with("`<Leader>` is not used"));
        assert_eq!(rows(&text), Vec::<Vec<String>>::new());
    }

    /// 5 章: すべてを検索の行に Shift 2 回が出る（キーがなければその行に、キーを割り当てていれば、そのキーの次の行に）。
    /// 理由には間の長さ（`MAX_INTERVAL`）と、止める設定を書く。ほかのコマンドの行には出ない
    #[test]
    fn search_everywhere_lists_double_shift() {
        let everywhere = |keys: Vec<LedgerKey>, changed: bool| AppCommandKeys {
            id: CommandId::ToggleSearchEverywhere,
            label: Some(crate::text!("Search Everywhere")),
            keys,
            changed,
        };
        let row = "| `shift shift` | `shift shift` | Anywhere | Shift alone, twice within 350 ms, with no other key, click or scroll between. Not counted while an input method is composing text. Turn off with double_shift = false under [palette] in the settings |";
        let mut list = shortcuts();
        list.push(everywhere(Vec::new(), false));
        let text = markdown(UiLanguage::En, &list, &leader());
        let rows: Vec<&str> = chapter(&text, 5)
            .lines()
            .filter(|line| line.contains("shift shift"))
            .map(without_number)
            .collect();
        assert_eq!(
            rows,
            [format!(
                "| Search Everywhere `palette.search_everywhere` {row}"
            )]
        );
        // 割り当てたキーがあれば、その次の行（コマンドの欄は空）
        let key = LedgerKey {
            macos: vec!["ctrl-alt-o".to_string()],
            linux: vec!["ctrl-alt-o".to_string()],
            scope: None,
            reason: None,
        };
        let mut list = shortcuts();
        list.push(everywhere(vec![key], true));
        let text = markdown(UiLanguage::En, &list, &leader());
        let fifth: Vec<&str> = chapter(&text, 5).lines().map(without_number).collect();
        let at = fifth
            .iter()
            .position(|line| line.contains("`ctrl-alt-o`"))
            .expect("the assigned key");
        assert!(
            fifth[at].starts_with(
                "| Search Everywhere `palette.search_everywhere` (changed in settings) |"
            ),
            "{}",
            fifth[at]
        );
        assert_eq!(fifth[at + 1], format!("| — {row}"));
        // 日本語
        let japanese = markdown(UiLanguage::Ja, &list, &leader());
        assert!(
            chapter(&japanese, 5).contains(
                "| `shift shift` | `shift shift` | どこでも | Shift だけを 350 ms 以内に 2 回"
            ),
            "{japanese}"
        );
        // ほかの行には出ない
        assert!(!ledger(UiLanguage::En).contains("shift shift"));
    }

    /// 5 章: 設定で変えたショートカットは、コマンドの欄に印が付く
    #[test]
    fn shortcuts_changed_in_settings_are_marked() {
        let mut changed = shortcuts();
        changed[1].changed = true;
        let text = markdown(UiLanguage::En, &changed, &leader());
        let fifth = chapter(&text, 5);
        assert!(
            fifth.contains("| Keys `zz.show_keys` (changed in settings) |"),
            "{fifth}"
        );
        assert!(fifth.contains("| New Tab `workspace.new_tab` |"));
        let japanese = markdown(UiLanguage::Ja, &changed, &leader());
        assert!(chapter(&japanese, 5).contains("（設定で変更）"));
    }

    /// 同じ入力なら同じ出力
    #[test]
    fn the_same_input_makes_the_same_text() {
        assert_eq!(ledger(UiLanguage::Ja), ledger(UiLanguage::Ja));
    }

    /// 5 章の Linux の段落に並べた Normal・Visual の Ctrl のキーは、Vim が受ける Ctrl のキー（表に Ctrl の行がある
    /// もの。`keymap::binds_ctrl`）すべて（表の順）
    #[test]
    fn the_linux_paragraph_lists_the_ctrl_keys_vim_takes() {
        let mut taken: Vec<String> = Vec::new();
        for binding in keymap::VIM {
            if let VimKey::Control(ch) = binding.chord
                && !taken.contains(&ch.to_ascii_uppercase().to_string())
            {
                taken.push(ch.to_ascii_uppercase().to_string());
            }
        }
        let listed = format!("Ctrl-{} in Normal and Visual", taken.join(" "));
        let text = ledger(UiLanguage::En);
        assert!(text.contains(&listed), "{listed}");
    }

    /// 5 章の Linux の段落に並べた Insert の Ctrl のキーは、Insert モードの Vim が受け取る Ctrl の文字のキーすべて
    /// （Esc と同じ Ctrl-[ と Ctrl-C のほか。並びは問わない）
    #[test]
    fn the_linux_paragraph_lists_the_ctrl_keys_vim_takes_in_insert() {
        use std::collections::BTreeSet;

        // ほかのキーの別名（次の段落に書く）は除く
        let taken: BTreeSet<String> = ('a'..='z')
            .filter(|&ch| ch != 'c' && keymap::control_alias(ch, true).is_none())
            .filter(|&ch| {
                let mut vim = crate::vim::harness::Harness::insert("ab|cd");
                vim.control(ch);
                vim.last_handled
            })
            .map(|ch| ch.to_ascii_uppercase().to_string())
            .collect();
        let text = ledger(UiLanguage::En);
        let listed: BTreeSet<String> = text
            .split(" in Insert.")
            .next()
            .and_then(|before| before.rsplit("Ctrl-").next())
            .unwrap_or_default()
            .split_whitespace()
            .map(String::from)
            .collect();
        assert_eq!(listed, taken);
    }

    /// 5 章の別名の段落に並べた Ctrl のキーは、読み替える Ctrl の文字のキーすべて（`keymap::control_alias`）
    #[test]
    fn the_alias_paragraph_lists_every_alias_key() {
        let text = ledger(UiLanguage::En);
        let paragraph = text
            .lines()
            .find(|line| line.starts_with("In Normal and Visual, Ctrl-H is Backspace"))
            .unwrap();
        let (normal, rest) = paragraph.split_once("; in Insert and Replace, ").unwrap();
        let (typing, _) = rest.split_once(" (as in Neovim)").unwrap();
        for (part, in_typing) in [(normal, false), (typing, true)] {
            for ch in 'a'..='z' {
                let listed = part.contains(&format!("Ctrl-{}", ch.to_ascii_uppercase()));
                let aliased = keymap::control_alias(ch, in_typing).is_some();
                assert_eq!(listed, aliased, "Ctrl-{ch} typing={in_typing}");
            }
        }
    }

    /// 3 章のキーの表では、同じキーの続きの行にもキーを書く（「—」は何もしないことだけを表す）
    #[test]
    fn table_view_rows_always_name_the_key() {
        let text = ledger(UiLanguage::En);
        let chapter = text
            .split("## 3. ")
            .nth(1)
            .and_then(|rest| rest.split("### ").nth(1))
            .unwrap();
        let rows: Vec<Vec<String>> = chapter
            .lines()
            .filter(|line| line.starts_with('|'))
            .skip(2)
            .map(|line| cells(without_number(line)))
            .collect();
        assert!(rows.len() > 50);
        for row in rows {
            assert_ne!(row[0], "—", "{row:?}");
        }
    }

    /// 日本語で作ると、見出し・説明・理由が訳で出る
    #[test]
    fn japanese_translates_headings_descriptions_and_reasons() {
        let text = ledger(UiLanguage::Ja);
        // Vim のキーの理由（Neovim と違うキー・zz だけのキー）
        let reason = keymap::VIM
            .iter()
            .find_map(|binding| binding.origin.reason())
            .unwrap();
        for english in [
            crate::text!("Vim keys"),
            crate::text!("Go to the first line"),
            reason,
        ] {
            let japanese = translate(UiLanguage::Ja, english);
            assert_ne!(japanese, english);
            assert!(text.contains(&escape(japanese)), "{japanese}");
            assert!(!text.contains(&escape(english)), "{english}");
        }
    }
}
