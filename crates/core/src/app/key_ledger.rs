//! キーの台帳: どのキーが何をするか、Neovim と同じか（違えば理由）、まだないもの・入れないものとその理由を
//! 1 つの Markdown にする（`zz --keys`、パレットの `zz: show keys`、`:help`）。
//!
//! 中身は表から作り、手で書き写さない: Vim の割り当ての表（[`keymap::VIM`] と [`keymap::describe`]）、表に
//! 載らないキーと決めごと（[`crate::vim::ledger`]）、表表示の読み替え（[`grid::key_rows`]）、Ex コマンド
//! （[`EX_COMMANDS`]）、アプリのショートカット（Shell がコマンドの表から作って渡す [`Shortcut`]）。
//! 文は今の言語に訳す（どの文も英語の `crate::text!`）。
//!
//! どの章のどの表の行にも、先頭の列に番号（`章-連番`。`3-12`）を付ける。連番は章の中で通し（節をまたいでも続く）で、
//! 並びから作る（行を足すとずれる）。
//!
//! 同じ入力なら同じ出力（日付・版・OS を入れない）。

use crate::app::grid;
use crate::command::CommandId;
use crate::i18n::{Language, fill, translate};
use crate::vim::ex_catalog::EX_COMMANDS;
use crate::vim::keymap::{self, Chord, Lead, Operator, Origin, Place, Places};
use crate::vim::ledger::{self, Row, Stance};
use crate::vim::{KeyHint, ledger::Note};

/// アプリのショートカット 1 つ（Shell がコマンドの表から作って渡す。Core は Action を知らない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    /// コマンド（台帳には ID の `workspace.new_tab` を出す）
    pub id: CommandId,
    /// 名前（英語の `crate::text!`。パレット・メニューに出す名前。どこにも出さないコマンドは `None` で、ID だけを出す）
    pub label: Option<&'static str>,
    /// 割り当てたキー（空ならキーなし。パレットからだけ）
    pub keys: Vec<ShortcutKey>,
}

/// ショートカットのキー 1 つ（効く文脈ごと）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutKey {
    /// macOS のキー（GPUI の書き方のまま: `cmd-shift-p`）。空ならその OS では割り当てない
    pub macos: Vec<String>,
    /// Linux のキー
    pub linux: Vec<String>,
    /// 効く所の呼び名（英語の `crate::text!`。どこでも効くなら `None`）
    pub scope: Option<&'static str>,
    /// zz が決めたキーなら、その理由（英語の `crate::text!`）
    pub reason: Option<&'static str>,
}

/// キーの台帳（Markdown）
#[must_use]
pub fn markdown(language: Language, shortcuts: &[Shortcut]) -> String {
    let mut doc = Doc {
        language,
        out: String::new(),
        chapter: 0,
        rows: 0,
    };
    doc.introduction();
    doc.vim_keys();
    doc.other_vim_keys();
    doc.table_view();
    doc.ex_commands();
    doc.shortcuts(shortcuts);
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

/// Neovim と意図して違う決めごとを並べる章（1・2・4 章の「一部違う」が、この章の行の番号を指す）
const DIFFERENCES: usize = 6;

/// 6 章に並ぶ決めごと（Neovim と意図して違うもの）と、その「zz では」の文。並びが 6 章の行の番号になる
fn differences() -> impl Iterator<Item = (&'static Note, &'static str)> {
    ledger::NOTES.iter().filter_map(|note| match note.stance {
        Stance::Differs { zz, .. } => Some((note, zz)),
        Stance::Planned | Stance::OnRequest | Stance::Rejected => None,
    })
}

/// 6 章の行のうち、`is_row` で見分ける台帳の行を指す決めごとの連番（1 から）
fn differences_on(is_row: impl Fn(Row) -> bool) -> Vec<usize> {
    differences()
        .enumerate()
        .filter(|(_, (note, _))| note.rows.iter().any(|&row| is_row(row)))
        .map(|(index, _)| index + 1)
        .collect()
}

/// 書きかけの文書
struct Doc {
    language: Language,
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

    /// Neovim との関係のセル。`notes` は、この行を指す 6 章の決めごと（`ledger::NOTES`）の連番
    /// （[`differences_on`]）。指されていれば、同じキーでも細かい所が違うので、「同じ」でなく「一部違う（6-3）」と出す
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
        self.heading(1, crate::text!("zz keys"));
        self.paragraph(crate::text!(
            "Which key does what in zz, whether it works as in Neovim, and why where it does not. Made from the key tables of zz (zz --keys prints the same list)."
        ));
        self.paragraph(crate::text!(
            "Where: N = Normal, V = Visual, O = after an operator (d, c, y and so on)."
        ));
        self.paragraph(crate::text!(
            "Neovim: same = the key does the same as in Neovim. Partly differs = the same key, but zz differs in a detail (written in chapter 6). Differs and zz only come with the reason."
        ));
        self.paragraph(crate::text!(
            "Numbers shift when rows are added. When pointing to a row, give the key as well."
        ));
    }

    fn vim_keys(&mut self) {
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
            let rows: Vec<Vec<String>> = keymap::VIM
                .iter()
                .filter(|binding| belongs(binding.lead))
                .map(|binding| {
                    vec![
                        code(&key_name(binding.lead, binding.chord)),
                        where_of(binding.places),
                        self.cell(keymap::describe(binding.bound)),
                        self.origin(
                            binding.origin,
                            &differences_on(|row| row.is_binding(binding)),
                        ),
                    ]
                })
                .collect();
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
        let rows: Vec<Vec<String>> = ledger::OTHER_KEYS
            .iter()
            .map(|key| {
                vec![
                    codes(key.keys),
                    self.cell(key.mode),
                    self.cell(key.about),
                    self.origin(key.origin, &differences_on(|row| row.is_other_key(key))),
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
        let lists: [(&'static str, &[KeyHint]); 6] = [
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

    fn table_view(&mut self) {
        self.chapter(3, crate::text!("Table view (CSV / TSV)"));
        self.paragraph(crate::text!(
            "With Vim on, the table view reads the same Vim keys in terms of cells and rows. A key gets one row for each set of places where it does the same. — means the key does nothing there, and keys missing here do nothing in the table."
        ));
        self.heading(3, crate::text!("Keys"));
        let mut rows = Vec::new();
        for row in grid::key_rows(keymap::VIM) {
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
        let rows: Vec<Vec<String>> = grid::GRID_NOTES
            .iter()
            .map(|note| {
                let verdict = match note.verdict {
                    grid::Verdict::Keep => self.cell(crate::text!("keep")),
                    grid::Verdict::Aligned => self.cell(crate::text!("aligned with Vim")),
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
        let rows: Vec<Vec<String>> = grid::GRID_OTHER_KEYS
            .iter()
            .map(|key| vec![codes(key.keys), self.cell(key.about)])
            .collect();
        self.table(&[crate::text!("Key"), crate::text!("Does")], &rows);
    }

    fn ex_commands(&mut self) {
        self.chapter(4, crate::text!("Ex commands"));
        self.paragraph(crate::text!(
            "Type : and the command. The list that opens shows these commands as you type."
        ));
        let rows: Vec<Vec<String>> = EX_COMMANDS
            .iter()
            .map(|entry| {
                let aliases: Vec<String> = entry
                    .aliases
                    .iter()
                    .map(|alias| code(&format!(":{alias}")))
                    .collect();
                vec![
                    code(&format!(":{}", entry.command)),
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

    fn shortcuts(&mut self, shortcuts: &[Shortcut]) {
        self.chapter(5, crate::text!("App shortcuts"));
        self.paragraph(crate::text!(
            "Keys are written as the app reads them (cmd = Command, alt = Option on macOS). The view toggles share one family: ctrl-cmd on macOS, ctrl-alt on Linux. Commands without keys are in the command palette."
        ));
        self.paragraph(crate::text!(
            "On Linux with Vim on, Vim takes these Ctrl keys in the text before the shortcuts: Ctrl-r v a x d u f b e y ^ in Normal and Visual, Ctrl-w u o r t d y in Insert. Ctrl-6 is read as Ctrl-^. So Ctrl-f (find), Ctrl-d (Super-d works in the text too), Ctrl-e, Ctrl-6 (tab 6) and, in Insert, Ctrl-w (close tab), Ctrl-o (open file), Ctrl-t (new tab) and Ctrl-y (redo; Ctrl-Shift-z works in the text too) work as shortcuts only elsewhere (the find bar also opens from the command palette). In Normal and Visual, Ctrl-a adds to a number as in Neovim (Select All is in the right-click menu); in Insert it still selects all."
        ));
        let mut rows = Vec::new();
        for shortcut in shortcuts {
            let command = match shortcut.label {
                Some(label) => format!("{} {}", self.cell(label), code(shortcut.id.as_str())),
                None => code(shortcut.id.as_str()),
            };
            if shortcut.keys.is_empty() {
                rows.push(vec![
                    command,
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ]);
                continue;
            }
            for (index, key) in shortcut.keys.iter().enumerate() {
                let keys = |keys: &[String]| {
                    keys.iter()
                        .map(|key| code(key))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                let scope = self.cell(key.scope.unwrap_or(crate::text!("Anywhere")));
                rows.push(vec![
                    if index == 0 {
                        command.clone()
                    } else {
                        String::new()
                    },
                    keys(&key.macos),
                    keys(&key.linux),
                    scope,
                    key.reason
                        .map_or_else(String::new, |reason| self.cell(reason)),
                ]);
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
                crate::text!("Keys"),
                crate::text!("In Neovim"),
                crate::text!("In zz"),
                crate::text!("Why"),
            ],
            &rows,
        );
    }

    fn not_in_zz(&mut self) {
        self.chapter(7, crate::text!("Not in zz"));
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
                crate::text!("Keys"),
                crate::text!("In Neovim"),
                crate::text!("Status"),
                crate::text!("Why"),
            ],
            &rows,
        );
    }
}

/// 割り当ての表のキーの書き方: 前置きとキーを続ける（`gg` `ZZ`）。Ctrl は `Ctrl-r`、前置きのあとは `g Ctrl-a`、
/// 空白は `Space`（前置きのあとは `] Space`）
fn key_name(lead: Option<Lead>, chord: Chord) -> String {
    let key = match chord {
        Chord::Char(' ') => "Space".to_string(),
        Chord::Char(ch) => ch.to_string(),
        Chord::Control(ch) => format!("Ctrl-{ch}"),
    };
    match (lead, chord) {
        (None, _) => key,
        (Some(lead), Chord::Control(_) | Chord::Char(' ')) => format!("{} {key}", lead.key()),
        (Some(lead), Chord::Char(_)) => format!("{}{key}", lead.key()),
    }
}

/// 行の場所（`N V O`）
fn where_of(places: Places) -> String {
    let all = [
        Place::Normal,
        Place::Visual,
        Place::AfterOperator(Operator::Delete),
    ];
    let present: Vec<Place> = all
        .into_iter()
        .filter(|&place| places.contains(place))
        .collect();
    places_letters(&present)
}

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

    fn shortcuts() -> Vec<Shortcut> {
        vec![
            Shortcut {
                id: CommandId::NewTab,
                label: Some(crate::text!("New Tab")),
                keys: vec![ShortcutKey {
                    macos: vec!["cmd-t".to_string()],
                    linux: vec!["ctrl-t".to_string(), "super-t".to_string()],
                    scope: None,
                    reason: None,
                }],
            },
            Shortcut {
                id: CommandId::ShowKeys,
                label: Some(crate::text!("Show Keys")),
                keys: Vec::new(),
            },
        ]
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
    fn has_the_seven_chapters() {
        let text = markdown(Language::En, &shortcuts());
        for chapter in [
            "## 1. Vim keys",
            "## 2. Other Vim keys",
            "## 3. Table view (CSV / TSV)",
            "## 4. Ex commands",
            "## 5. App shortcuts",
            "## 6. Different from Neovim on purpose",
            "## 7. Not in zz",
        ] {
            assert!(text.contains(&format!("\n{chapter}\n")), "{chapter}");
        }
    }

    /// 割り当ての表のどの行のキーも、1 章に出る
    #[test]
    fn every_vim_key_is_in_the_first_chapter() {
        let text = markdown(Language::En, &shortcuts());
        let first = &text[..text.find("## 2.").unwrap()];
        for binding in keymap::VIM {
            let key = code(&key_name(binding.lead, binding.chord));
            assert!(first.contains(&format!("| {key} |")), "{key}");
        }
    }

    /// 表の行は、どれも見出しと同じ数のセルを持ち、空のセルがない（`|` とバッククォートのキーでも崩れない）
    #[test]
    fn every_table_row_has_all_its_cells() {
        let text = markdown(Language::En, &shortcuts());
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
        let text = markdown(Language::En, &shortcuts());
        for binding in keymap::VIM {
            if let Some(reason) = binding.origin.reason() {
                assert!(text.contains(&escape(reason)), "{reason}");
            }
        }
        for note in ledger::NOTES {
            assert!(text.contains(&escape(note.reason)), "{}", note.reason);
        }
    }

    /// 6 章の表の列は「キー・Neovim では・zz では・理由」、7 章は「キー・Neovim では・状態・理由」で、どの決めごとも
    /// 自分の行の番号のところに、その並びで出る（理由が上の行と同じなら「同上」）
    #[test]
    fn chapters_six_and_seven_show_each_note_in_its_columns() {
        let text = markdown(Language::En, &shortcuts());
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

        let sixth = table(DIFFERENCES);
        assert_eq!(sixth[0], ["No.", "Keys", "In Neovim", "In zz", "Why"]);
        let notes: Vec<(&Note, &str)> = differences().collect();
        assert_eq!(sixth.len(), notes.len() + 1);
        for (index, &(note, zz)) in notes.iter().enumerate() {
            let above = index.checked_sub(1).map(|above| notes[above].0);
            let number = format!("{DIFFERENCES}-{}", index + 1);
            assert_eq!(sixth[index + 1], expected(number, note, zz, above));
        }

        let seventh = table(7);
        assert_eq!(seventh[0], ["No.", "Keys", "In Neovim", "Status", "Why"]);
        let mut rows = 0;
        let mut above = None;
        for (stance, status) in [
            (Stance::Planned, "planned"),
            (Stance::OnRequest, "on request"),
            (Stance::Rejected, "rejected"),
        ] {
            for note in ledger::NOTES.iter().filter(|note| note.stance == stance) {
                rows += 1;
                let number = format!("7-{rows}");
                assert_eq!(seventh[rows], expected(number, note, status, above));
                above = Some(note);
            }
        }
        assert_eq!(seventh.len(), rows + 1);
    }

    /// 6 章の決めごとが指す行は、1・2・4 章の「Neovim」の欄が「同じ」でない。由来が同じ行は「一部違う」で、
    /// 指している決めごとの 6 章の行の番号をすべて並べる（`partly differs (6-3, 6-21)`）
    #[test]
    fn rows_a_difference_points_to_are_not_shown_as_same() {
        let text = markdown(Language::En, &shortcuts());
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
        // 6 章の決めごとのうち、`is_row` の行を指すものの番号（決めごとの並びから数え直す）
        let pointing = |is_row: &dyn Fn(Row) -> bool| -> Vec<String> {
            ledger::NOTES
                .iter()
                .filter(|note| matches!(note.stance, Stance::Differs { .. }))
                .enumerate()
                .filter(|(_, note)| note.rows.iter().any(|&row| is_row(row)))
                .map(|(index, _)| format!("6-{}", index + 1))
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
                let head = format!("| {key} | {} |", where_of(binding.places));
                check(binding.origin, neovim(first, &head), numbers, &head);
                marked += 1;
            }
        }
        for key in ledger::OTHER_KEYS {
            let numbers = pointing(&|row| row.is_other_key(key));
            if !numbers.is_empty() {
                let head = format!("| {} | {} |", codes(key.keys), key.mode);
                check(key.origin, neovim(second, &head), numbers, &head);
                marked += 1;
            }
        }
        for entry in EX_COMMANDS {
            let numbers = pointing(&|row| row.is_ex(entry));
            if !numbers.is_empty() {
                let head = format!("| {} |", code(&format!(":{}", entry.command)));
                check(entry.origin, neovim(fourth, &head), numbers, &head);
                marked += 1;
            }
        }
        assert!(marked > 30, "{marked}");
    }

    /// 「一部違う」の番号は、6 章のその決めごとの行を指す（書いた文書だけから確かめる）: 1 章の `w` の行は、
    /// 6 章の `w` `b` `e`（々 〆 〇 を漢字として数える）の行の番号を持つ
    #[test]
    fn partly_differs_points_to_the_row_of_chapter_six() {
        let text = markdown(Language::En, &shortcuts());
        let sixth = text.split("\n## 6. ").nth(1).unwrap();
        let number = sixth
            .lines()
            .find(|line| without_number(line).starts_with("| `w` `b` `e` |"))
            .map(|line| cells(line)[0].clone())
            .expect("6 章の `w` `b` `e` の行");
        assert!(number.starts_with("6-"), "{number}");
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
        for language in [Language::En, Language::Ja] {
            let text = markdown(language, &shortcuts());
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
            assert_eq!(chapters, (1..=7).collect::<Vec<_>>());
            // どの章にも番号の付いた行がある
            for chapter in 1..=7 {
                assert!(text.contains(&format!("| {chapter}-1 |")), "{chapter}");
            }
        }
    }

    /// 印の出ない行で、6 章に項目のあるキーはない: 6 章のキーが 1・2・4 章の行の名前（`u` `Ctrl-r` `:noh`）なら、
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
                let others: Vec<_> = ledger::OTHER_KEYS
                    .iter()
                    .filter(|other| other.keys.contains(&key))
                    .collect();
                let commands: Vec<_> = EX_COMMANDS
                    .iter()
                    .filter(|entry| format!(":{}", entry.command) == key)
                    .collect();
                if bindings.is_empty() && others.is_empty() && commands.is_empty() {
                    continue;
                }
                let points = note.rows.iter().any(|&row| {
                    bindings.iter().any(|binding| row.is_binding(binding))
                        || others.iter().any(|other| row.is_other_key(other))
                        || commands.iter().any(|entry| row.is_ex(entry))
                });
                assert!(points, "{key}（{}）", note.neovim);
            }
        }
    }

    /// 最後の列で上の行と同じ長い理由は「同上」にし、短いセル（「same」）はそのまま出す
    #[test]
    fn a_long_cell_repeated_from_the_row_above_is_written_as_same_as_above() {
        let text = markdown(Language::En, &shortcuts());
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

    /// 同じ入力なら同じ出力
    #[test]
    fn the_same_input_makes_the_same_text() {
        assert_eq!(
            markdown(Language::Ja, &shortcuts()),
            markdown(Language::Ja, &shortcuts())
        );
    }

    /// 5 章の Linux の段落に並べた Normal・Visual の Ctrl のキーは、Vim が受ける Ctrl のキー（表に Ctrl の行がある
    /// もの。`keymap::takes_control`）すべて（表の順）
    #[test]
    fn the_linux_paragraph_lists_the_ctrl_keys_vim_takes() {
        let mut taken: Vec<String> = Vec::new();
        for binding in keymap::VIM {
            if let Chord::Control(ch) = binding.chord
                && !taken.contains(&ch.to_string())
            {
                taken.push(ch.to_string());
            }
        }
        let listed = format!("Ctrl-{} in Normal and Visual", taken.join(" "));
        let text = markdown(Language::En, &shortcuts());
        assert!(text.contains(&listed), "{listed}");
    }

    /// 5 章の Linux の段落に並べた Insert の Ctrl のキーは、Insert モードの Vim が受け取る Ctrl の文字のキーすべて
    /// （Esc と同じ Ctrl-[ と Ctrl-c のほか。並びは問わない）
    #[test]
    fn the_linux_paragraph_lists_the_ctrl_keys_vim_takes_in_insert() {
        use std::collections::BTreeSet;

        let taken: BTreeSet<String> = ('a'..='z')
            .filter(|&ch| ch != 'c')
            .filter(|&ch| {
                let mut vim = crate::vim::harness::Harness::insert("ab|cd");
                vim.control(ch);
                vim.last_handled
            })
            .map(String::from)
            .collect();
        let text = markdown(Language::En, &shortcuts());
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

    /// 3 章のキーの表では、同じキーの続きの行にもキーを書く（「—」は何もしないことだけを表す）
    #[test]
    fn table_view_rows_always_name_the_key() {
        let text = markdown(Language::En, &shortcuts());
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
        let text = markdown(Language::Ja, &shortcuts());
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
            let japanese = translate(Language::Ja, english);
            assert_ne!(japanese, english);
            assert!(text.contains(&escape(japanese)), "{japanese}");
            assert!(!text.contains(&escape(english)), "{english}");
        }
    }
}
