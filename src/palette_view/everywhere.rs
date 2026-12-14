//! すべてを検索（Search Everywhere）: ファイルとコマンドを 1 つの一覧で探す。
//!
//! 候補（コマンドの項目と最近使ったものの番号、開いているタブと最近開いたファイル）はウインドウが集めて渡す。
//! 入力の読み分け（先頭の `>` でコマンドだけ）と並び（入力が空なら 3 つの段、そのほかは混ぜて同じ点数で比べる）は
//! `zz-core` の [`zz_core::app::search_everywhere`]。前に打った文字で選んだ候補を一番上に移すのも `zz-core`
//! （[`zz_core::app::palette_choices`]）。ここは並んだ行を描き、選ばれた行をイベントにするだけ。
//!
//! 行の形は Vim の `:` の一覧と同じ（[`commands::row`]）: コマンドの行は名前・添え書き・右端にキー、
//! ファイルの行はファイル名と、添え書きの位置にフォルダ（Go to File と同じ `~/…/`）。
//! 印は添え書きと同じく小さく薄く、キーの左隣に出す: 最近使ったので上に来ているコマンドは `recently used`、
//! 開いているタブは `open`。段の見出しは出さない。
//! 選ばれたら、コマンドは [`PaletteEvent::Run`]、開いているタブは [`PaletteEvent::SelectTab`]、
//! 開いていないファイルは [`PaletteEvent::OpenPath`]。その前に、打った文字と選んだ候補を覚えるよう
//! [`PaletteEvent::RememberChoice`] を出す（保存していないタブは覚えない）。プレビューは出さない。

use gpui_kit::component::command::{Command, CommandItem};
use gpui_kit::{AnyElement, IntoElement as _};
use zz_core::app::go_to_file::Candidate;
use zz_core::app::palette_choices::{Choice, PaletteChoices};
use zz_core::app::search_everywhere::{Candidates, FileItem, FileOrigin, Listed, Query, Row};

use super::commands::{self, Colors, Marked, entry_row, recently_used, row};
use super::{PaletteEvent, files};
use crate::i18n::t;
use crate::palette_entries;

pub(super) struct Everywhere {
    /// コマンドの項目（[`Row::Command`] の番号でこの並びを指す）
    entries: Vec<palette_entries::Entry>,
    /// 最近使った項目の番号（新しい順）
    recent: Vec<usize>,
    /// ファイルの候補（[`zz_core::app::search_everywhere::file_candidates`] の順。[`Row::File`] の番号でこの並びを指す）
    candidates: Vec<Candidate>,
    /// 候補ごとの、名前に添えるフォルダ（[`files::folder`]）
    folders: Vec<String>,
    /// 前に打った文字で選んだ候補
    choices: PaletteChoices,
    /// コマンドの項目ごとの、覚えるときの形（[`Self::entries`] と同じ順）
    command_choices: Vec<Choice>,
    /// ファイルの候補ごとの、覚えるときの形（[`Self::candidates`] と同じ順。保存していないタブは `None`）
    file_choices: Vec<Option<Choice>>,
    /// 今の入力で並べた行（並べる順）
    shown: Vec<Listed>,
}

impl Everywhere {
    pub(super) fn new(
        entries: Vec<palette_entries::Entry>,
        recent: Vec<usize>,
        candidates: Vec<Candidate>,
        choices: PaletteChoices,
    ) -> Self {
        let folders = candidates.iter().map(files::folder).collect();
        let command_choices = entries
            .iter()
            .map(|entry| match entry.id {
                Some(id) => Choice::Command(id),
                None => Choice::Item(entry.name.clone()),
            })
            .collect();
        let file_choices = candidates
            .iter()
            .map(|candidate| candidate.path.clone().map(Choice::File))
            .collect();
        let mut everywhere = Self {
            entries,
            recent,
            candidates,
            folders,
            choices,
            command_choices,
            file_choices,
            shown: Vec::new(),
        };
        everywhere.narrow("");
        everywhere
    }

    /// 入力欄の文字で並べ直す（読み分けも並びも Core）
    pub(super) fn narrow(&mut self, query: &str) {
        let commands: Vec<Vec<&str>> = self
            .entries
            .iter()
            .map(palette_entries::Entry::texts)
            .collect();
        let files: Vec<FileItem<'_>> = self
            .candidates
            .iter()
            .zip(&self.folders)
            .map(|(candidate, folder)| FileItem {
                origin: FileOrigin::of(&candidate.source),
                texts: files::texts(candidate, folder),
            })
            .collect();
        let candidates = Candidates {
            commands: &commands,
            recent_commands: &self.recent,
            files: &files,
        };
        let query = Query::parse(query);
        let listed = candidates.list(&query);
        self.shown = self
            .choices
            .put_first(&query, listed, |row| self.row_choice(row));
    }

    /// 行が指す候補の、覚えるときの形
    fn row_choice(&self, row: Row) -> Option<&Choice> {
        match row {
            Row::Command(index) => self.command_choices.get(index),
            Row::File(index) => self.file_choices.get(index)?.as_ref(),
        }
    }

    /// 並べた `row` 行目を選んだときに覚える形（保存していないタブは覚えない）
    pub(super) fn choice(&self, row: usize) -> Option<Choice> {
        self.row_choice(self.shown.get(row)?.row).cloned()
    }

    /// 並べた `row` 行目で決めたときのイベント
    pub(super) fn chosen(&self, row: usize) -> Option<PaletteEvent> {
        match self.shown.get(row)?.row {
            Row::Command(index) => self.entries.get(index).map(commands::run),
            Row::File(index) => files::open_event(self.candidates.get(index)?),
        }
    }

    /// ファイルの行に出すファイル名とフォルダ（それぞれの強調する文字）と印
    fn file_parts(
        &self,
        listed: &Listed,
        index: usize,
    ) -> Option<(Marked, Marked, Option<&'static str>)> {
        let candidate = self.candidates.get(index)?;
        let folder = self.folders.get(index)?;
        let open = FileOrigin::of(&candidate.source) == FileOrigin::OpenTab;
        Some((
            Marked::new(candidate.name.clone(), listed.positions(), 0),
            Marked::new(folder.clone(), listed.positions(), 1),
            open.then(|| t("open")),
        ))
    }

    /// 並べているコマンドの主に出す名前（並べる順。ファイルの行は飛ばす）
    #[cfg(test)]
    pub(super) fn command_names(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|listed| match listed.row {
                Row::Command(index) => Some(self.entries.get(index)?.name.clone()),
                Row::File(_) => None,
            })
            .collect()
    }

    /// 並べている行（強調する文字を `[…]` で囲み、添え書きは ` | ` のあと、印は `<…>`。並べる順）
    #[cfg(test)]
    pub(super) fn marked_rows(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|listed| match listed.row {
                Row::Command(index) => {
                    let (title, detail) =
                        commands::marked(self.entries.get(index)?, listed.positions());
                    Some(Marked::bracketed_row(
                        &title,
                        &detail,
                        recently_used(listed),
                    ))
                }
                Row::File(index) => {
                    let (name, folder, note) = self.file_parts(listed, index)?;
                    Some(Marked::bracketed_row(&name, &folder, note))
                }
            })
            .collect()
    }

    pub(super) fn list(&self, command: Command, colors: Colors) -> AnyElement {
        let items = self
            .shown
            .iter()
            .filter_map(|listed| self.item(listed, colors));
        command
            .items(items)
            .filterable(false)
            .placeholder(t("Search files and commands (> for commands only)"))
            .into_any_element()
    }

    /// 並べた行 1 つ（コマンドの行は Vim の `:` の一覧と同じ。ファイルの行も同じ形で、キーの代わりに印）
    fn item(&self, listed: &Listed, colors: Colors) -> Option<CommandItem> {
        match listed.row {
            Row::Command(index) => {
                let entry = self.entries.get(index)?;
                Some(entry_row(
                    entry,
                    listed.positions(),
                    recently_used(listed),
                    colors,
                ))
            }
            Row::File(index) => {
                let (name, folder, note) = self.file_parts(listed, index)?;
                Some(row(name, folder, note, None, colors))
            }
        }
    }
}
