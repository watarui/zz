//! タブ 1 つ分のドキュメントの情報（場所・文字コード・言語・未保存か・表示の切り替え）の状態機械。
//!
//! テキスト本体はエディタの部品が持つ。ここではテキストの「付帯情報」だけを持ち、
//! テキストは [`TextSource`] で読む。
//!
//! 設計:
//! - `bool` を並べず、意味のある状態を enum にする（[`Location`] `Changes` `Access` [`Override`]）。
//! - 表示の切り替え（折り返し・行番号・不可視文字）は「設定ファイルに従う」「このタブだけ ON / OFF」の 3 つ。
//!   設定ファイルを読み直しても、このタブで切り替えたものは保つ。

use std::ops::Range;
use std::path::{Path, PathBuf};

use unicode_segmentation::UnicodeSegmentation;

use crate::config::AppConfig;
use crate::encoding::{DecodedDocument, LineEnding, TextEncoding};
use crate::sheet::Delimiter;
use crate::syntax::SyntaxLanguage;
use crate::syntax::cursor_context::CursorContext;
use crate::text::TextSource;
use crate::vim::{ModeKind, Toggle, VimOption};

/// ドキュメントの置き場所
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// ファイルに結び付いていないスクラッチパッド
    Scratch,
    File(PathBuf),
}

/// ファイルに保存していない変更があるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changes {
    Saved,
    Unsaved,
}

/// 編集できるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Editable,
    /// このタブでは編集しない（ファイルを開き直したときの読み込みだけ通す）
    ReadOnly,
}

/// 表示の設定をこのタブだけ変えているか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Override {
    /// 設定ファイルに従う
    #[default]
    FollowConfig,
    On,
    Off,
}

impl Override {
    /// 設定ファイルの値と合わせて、表示するかを決める
    #[must_use]
    pub fn resolve(self, config: bool) -> bool {
        match self {
            Self::FollowConfig => config,
            Self::On => true,
            Self::Off => false,
        }
    }

    /// 切り替えたあとの値。`Flip` は今見えている値の反対にする
    #[must_use]
    pub fn apply(self, toggle: Toggle, config: bool) -> Self {
        let on = match toggle {
            Toggle::On => true,
            Toggle::Off => false,
            Toggle::Flip => !self.resolve(config),
        };
        if on { Self::On } else { Self::Off }
    }
}

/// 言語のメニューの項目。
///
/// CSV / TSV は、表で見せるもの（`CSV`）と、列ごとに色を分けたテキストで見せるもの（`CSV (Color)`）の
/// 2 つを並べる。言語と見せ方をまとめて選べるようにするため。ほかの言語に見せ方の区別はないので、
/// 作れる組み合わせを [`LanguageChoice::ALL`] と [`LanguageChoice::of`] だけに限る（フィールドは公開しない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageChoice {
    language: SyntaxLanguage,
    layout: Layout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Layout {
    /// 見せ方の区別がない言語
    Text,
    /// CSV / TSV を表で
    Table,
    /// CSV / TSV を色分けしたテキストで
    Colored,
}

impl LanguageChoice {
    /// メニューに並べる順
    #[must_use]
    pub fn all() -> Vec<Self> {
        SyntaxLanguage::ALL
            .into_iter()
            .flat_map(|language| {
                let layouts: &[Layout] = if Delimiter::of(language).is_some() {
                    &[Layout::Table, Layout::Colored]
                } else {
                    &[Layout::Text]
                };
                layouts.iter().map(move |&layout| Self { language, layout })
            })
            .collect()
    }

    /// 今の言語と見せ方に当たる項目（`table` は表で見せているか）
    #[must_use]
    pub const fn of(language: SyntaxLanguage, table: bool) -> Self {
        let layout = match (Delimiter::of(language), table) {
            (None, _) => Layout::Text,
            (Some(_), true) => Layout::Table,
            (Some(_), false) => Layout::Colored,
        };
        Self { language, layout }
    }

    #[must_use]
    pub const fn language(self) -> SyntaxLanguage {
        self.language
    }

    /// メニューとステータスバーに出す名前
    #[must_use]
    pub fn label(self) -> String {
        let name = self.language.display_name();
        match self.layout {
            Layout::Text | Layout::Table => name.to_string(),
            Layout::Colored => format!("{name} (Color)"),
        }
    }
}

/// ドキュメントへの入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentEvent {
    /// エディタでテキストが変わった
    TextChanged,
    /// カーソルが動いた（UTF-8 のバイトオフセット）
    CursorMoved(usize),
    /// ファイルを読み込んだ（開いた・文字コードを指定して開き直した）
    Loaded {
        path: PathBuf,
        document: DecodedDocument,
    },
    /// ファイルに保存した
    Saved {
        path: PathBuf,
        encoding: TextEncoding,
        line_ending: LineEnding,
    },
    SetLanguage(SyntaxLanguage),
    /// 言語のメニューから選んだ（言語と、CSV / TSV なら見せ方も変える）
    Choose(LanguageChoice),
    /// 保存するときの文字コードを変える（中身はそのまま）
    SetEncoding(TextEncoding),
    SetLineEnding(LineEnding),
    /// 折り返し・行番号・不可視文字の表示をこのタブだけ変える
    SetOption(VimOption, Toggle),
    ToggleReadOnly,
    /// カーソル位置の説明ができた。`version` と `offset` が今と同じときだけ使う
    CursorContextReady {
        context: Option<CursorContext>,
        version: u64,
        offset: usize,
    },
    /// CSV / TSV の見出しにする行（0 始まり）
    SetCsvHeaderLine(usize),
}

/// ドキュメントが Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentCommand {
    /// テキストを置き換える
    Replace {
        range: Range<usize>,
        text: String,
    },
    MoveCursor(usize),
    /// シンタックスハイライトをやり直す（間引くのは Shell）
    Highlight,
    /// スクラッチパッド・セッションを保存する（間引くのは Shell）
    Persist,
    /// カーソル位置の説明を作り直す（間引くのは Shell）
    DescribeCursor,
    Notify(DocumentNotice),
}

/// ステータスバーに出す知らせ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentNotice {
    ReadOnly,
    Editable,
    /// 読み取り専用のタブを編集しようとした
    EditBlocked,
}

impl std::fmt::Display for DocumentNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ReadOnly => "読み取り専用にしました",
            Self::Editable => "編集できるようにしました",
            Self::EditBlocked => "読み取り専用のため編集できません",
        })
    }
}

/// 読み取り専用のタブで、Vim の操作を通すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// 通さない。Shell は Vim の状態を操作の前に戻し、[`DocumentNotice::EditBlocked`] を知らせる
    Block,
}

/// 表示の切り替え
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewOptions {
    pub wrap: Override,
    pub line_numbers: Override,
    pub invisibles: Override,
    /// CSV / TSV を表で見せる
    pub table: Override,
}

/// 次に起動したときのために保存しておく付帯情報（テキストとカーソルの位置は Shell が別に持つ）。
///
/// 書き出す形式（JSON など）は Shell が決める。ここではどの値を残すかだけを決める。
/// 版・カーソル位置の説明は作り直せるので残さない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub location: Location,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
    pub language: SyntaxLanguage,
    pub changes: Changes,
    pub access: Access,
    pub options: ViewOptions,
    pub csv_header_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    location: Location,
    encoding: TextEncoding,
    line_ending: LineEnding,
    language: SyntaxLanguage,
    changes: Changes,
    access: Access,
    options: ViewOptions,
    /// テキストが変わるたびに増える（作り終えた結果が古くないかの判定に使う）
    version: u64,
    cursor: usize,
    csv_header_line: usize,
    cursor_context: Option<CursorContext>,
}

impl Default for Document {
    fn default() -> Self {
        Self::scratch()
    }
}

impl Document {
    /// 空のスクラッチパッド
    #[must_use]
    pub fn scratch() -> Self {
        Self {
            location: Location::Scratch,
            encoding: TextEncoding::Utf8,
            line_ending: LineEnding::Lf,
            language: SyntaxLanguage::PlainText,
            changes: Changes::Saved,
            access: Access::Editable,
            options: ViewOptions::default(),
            version: 0,
            cursor: 0,
            csv_header_line: 0,
            cursor_context: None,
        }
    }

    /// 保存しておいた付帯情報から戻す
    #[must_use]
    pub fn restore(snapshot: Snapshot) -> Self {
        Self {
            location: snapshot.location,
            encoding: snapshot.encoding,
            line_ending: snapshot.line_ending,
            language: snapshot.language,
            changes: snapshot.changes,
            access: snapshot.access,
            options: snapshot.options,
            csv_header_line: snapshot.csv_header_line,
            ..Self::scratch()
        }
    }

    /// 保存しておく付帯情報
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            location: self.location.clone(),
            encoding: self.encoding,
            line_ending: self.line_ending,
            language: self.language,
            changes: self.changes,
            access: self.access,
            options: self.options,
            csv_header_line: self.csv_header_line,
        }
    }

    /// ファイルから読み込んだドキュメント。言語はパスから、分からなければ中身から推定する
    #[must_use]
    pub fn from_file(path: PathBuf, document: &DecodedDocument) -> Self {
        Self {
            language: detect(&path, &document.text),
            encoding: document.encoding,
            line_ending: document.line_ending,
            location: Location::File(path),
            ..Self::scratch()
        }
    }

    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }

    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match &self.location {
            Location::Scratch => None,
            Location::File(path) => Some(path),
        }
    }

    #[must_use]
    pub fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    #[must_use]
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    #[must_use]
    pub fn language(&self) -> SyntaxLanguage {
        self.language
    }

    #[must_use]
    pub fn changes(&self) -> Changes {
        self.changes
    }

    #[must_use]
    pub fn access(&self) -> Access {
        self.access
    }

    #[must_use]
    pub fn options(&self) -> ViewOptions {
        self.options
    }

    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    #[must_use]
    pub fn csv_header_line(&self) -> usize {
        self.csv_header_line
    }

    /// カーソル位置の説明（CSV の列名、JSON / YAML のパス）
    #[must_use]
    pub fn cursor_context(&self) -> Option<&CursorContext> {
        self.cursor_context.as_ref()
    }

    #[must_use]
    pub fn wraps(&self, config: &AppConfig) -> bool {
        self.options.wrap.resolve(config.editor.soft_wrap)
    }

    #[must_use]
    pub fn shows_line_numbers(&self, config: &AppConfig) -> bool {
        self.options
            .line_numbers
            .resolve(config.editor.line_numbers)
    }

    #[must_use]
    pub fn shows_invisibles(&self, config: &AppConfig) -> bool {
        self.options.invisibles.resolve(config.invisibles.show)
    }

    /// 表で見せるなら、その区切り文字。CSV / TSV でなければ、設定にかかわらずテキストで見せる
    #[must_use]
    pub fn table(&self, config: &AppConfig) -> Option<Delimiter> {
        Delimiter::of(self.language).filter(|_| self.options.table.resolve(config.csv.table))
    }

    /// タブやウィンドウのタイトル。スクラッチパッドは最初の空でない行（40 文字まで）
    #[must_use]
    pub fn title<T: TextSource + ?Sized>(&self, text: &T) -> String {
        const LIMIT: usize = 40;
        if let Some(name) = self.path().and_then(Path::file_name) {
            return name.to_string_lossy().into_owned();
        }
        // 先頭の 400 バイトほどだけを見る（大きなテキストを読み切らない）
        let first = (0..text.line_count())
            .take_while(|&line| text.line_start(line) < 400)
            .map(|line| text.line(line))
            .find(|line| !line.trim().is_empty());
        let Some(line) = first else {
            return "Untitled".to_string();
        };
        let trimmed = line.trim();
        let mut graphemes = trimmed.graphemes(true);
        let head: String = graphemes.by_ref().take(LIMIT).collect();
        if graphemes.next().is_some() {
            format!("{head}…")
        } else {
            head
        }
    }

    pub fn handle(&mut self, event: DocumentEvent, config: &AppConfig) -> Vec<DocumentCommand> {
        let before = self.context_key();
        let mut commands = self.react(event, config);
        if !CursorContext::supports(self.language) {
            self.cursor_context = None;
        } else if before != self.context_key() {
            commands.push(DocumentCommand::DescribeCursor);
        }
        commands
    }

    /// これが変わったらカーソル位置の説明を作り直す
    fn context_key(&self) -> (u64, usize, SyntaxLanguage) {
        (self.version, self.cursor, self.language)
    }

    fn react(&mut self, event: DocumentEvent, config: &AppConfig) -> Vec<DocumentCommand> {
        use DocumentCommand::{Highlight, MoveCursor, Notify, Persist, Replace};
        match event {
            DocumentEvent::TextChanged => {
                self.changes = Changes::Unsaved;
                self.version += 1;
                vec![Highlight, Persist]
            }
            DocumentEvent::CursorMoved(offset) => {
                self.cursor = offset;
                vec![Persist]
            }
            DocumentEvent::Loaded { path, document } => {
                self.language = detect(&path, &document.text);
                self.location = Location::File(path);
                self.encoding = document.encoding;
                self.line_ending = document.line_ending;
                self.changes = Changes::Saved;
                self.version += 1;
                self.cursor = 0;
                vec![
                    Replace {
                        range: 0..usize::MAX,
                        text: document.text,
                    },
                    MoveCursor(0),
                    Highlight,
                    Persist,
                ]
            }
            DocumentEvent::Saved {
                path,
                encoding,
                line_ending,
            } => {
                let was_scratch = self.location == Location::Scratch;
                self.location = Location::File(path);
                self.encoding = encoding;
                self.line_ending = line_ending;
                self.changes = Changes::Saved;
                if was_scratch && self.language == SyntaxLanguage::PlainText {
                    self.language = self.path().map_or(SyntaxLanguage::PlainText, |path| {
                        SyntaxLanguage::detect_path(&path.to_string_lossy())
                    });
                    return vec![Highlight, Persist];
                }
                vec![Persist]
            }
            DocumentEvent::SetLanguage(language) => {
                if language == self.language {
                    return Vec::new();
                }
                self.language = language;
                vec![Highlight, Persist]
            }
            DocumentEvent::Choose(choice) => self.choose(choice),
            DocumentEvent::SetEncoding(encoding) => {
                if encoding == self.encoding {
                    return Vec::new();
                }
                self.encoding = encoding;
                self.mark_file_unsaved();
                vec![Persist]
            }
            DocumentEvent::SetLineEnding(line_ending) => {
                if line_ending == self.line_ending {
                    return Vec::new();
                }
                self.line_ending = line_ending;
                self.mark_file_unsaved();
                vec![Persist]
            }
            DocumentEvent::SetOption(option, toggle) => {
                self.set_option(option, toggle, config);
                vec![Persist]
            }
            DocumentEvent::ToggleReadOnly => {
                let (access, notice) = match self.access {
                    Access::Editable => (Access::ReadOnly, DocumentNotice::ReadOnly),
                    Access::ReadOnly => (Access::Editable, DocumentNotice::Editable),
                };
                self.access = access;
                vec![Notify(notice), Persist]
            }
            DocumentEvent::CursorContextReady {
                context,
                version,
                offset,
            } => {
                if (version, offset) == (self.version, self.cursor) {
                    self.cursor_context = context;
                }
                Vec::new()
            }
            DocumentEvent::SetCsvHeaderLine(line) => {
                self.csv_header_line = line;
                Vec::new()
            }
        }
    }

    /// 言語のメニューから選んだ: 言語と、CSV / TSV なら表で見せるかを変える
    fn choose(&mut self, choice: LanguageChoice) -> Vec<DocumentCommand> {
        let table = match choice.layout {
            Layout::Text => self.options.table,
            Layout::Table => Override::On,
            Layout::Colored => Override::Off,
        };
        if (choice.language, table) == (self.language, self.options.table) {
            return Vec::new();
        }
        let highlight = (choice.language != self.language).then_some(DocumentCommand::Highlight);
        self.language = choice.language;
        self.options.table = table;
        highlight
            .into_iter()
            .chain([DocumentCommand::Persist])
            .collect()
    }

    fn set_option(&mut self, option: VimOption, toggle: Toggle, config: &AppConfig) {
        let options = &mut self.options;
        match option {
            VimOption::Wrap => {
                options.wrap = options.wrap.apply(toggle, config.editor.soft_wrap);
            }
            VimOption::LineNumbers => {
                options.line_numbers = options
                    .line_numbers
                    .apply(toggle, config.editor.line_numbers);
            }
            VimOption::Invisibles => {
                options.invisibles = options.invisibles.apply(toggle, config.invisibles.show);
            }
            VimOption::Table => {
                options.table = options.table.apply(toggle, config.csv.table);
            }
        }
    }

    /// 文字コードや改行コードを変えたら、ファイルなら保存し直す必要がある（スクラッチパッドは変えない）
    fn mark_file_unsaved(&mut self) {
        if let Location::File(_) = self.location {
            self.changes = Changes::Unsaved;
        }
    }

    /// 読み取り専用のタブで、Vim の操作（返した `commands` と、操作の前後のモード）を通すか。
    /// テキストを変える操作と、挿入モードに入る操作を止める。カーソルの移動は通す
    #[must_use]
    pub fn judge_vim(
        &self,
        commands: &[crate::vim::Command],
        before: ModeKind,
        after: ModeKind,
    ) -> Verdict {
        use crate::vim::Command;
        if self.access == Access::Editable {
            return Verdict::Allow;
        }
        let edits = commands.iter().any(|command| {
            matches!(
                command,
                Command::Replace { .. } | Command::Undo | Command::Redo
            )
        });
        let enters_insert = after == ModeKind::Insert && before != ModeKind::Insert;
        if edits || enters_insert {
            Verdict::Block
        } else {
            Verdict::Allow
        }
    }

    /// 読み取り専用のタブで、Vim 以外の編集（変換・置換など）を通すか
    #[must_use]
    pub fn judge_edit(&self) -> Verdict {
        match self.access {
            Access::Editable => Verdict::Allow,
            Access::ReadOnly => Verdict::Block,
        }
    }

    /// タブを閉じる前に確かめるか。ファイルの未保存の変更と、中身のあるスクラッチパッドは確かめる
    #[must_use]
    pub fn close_check<T: TextSource + ?Sized>(&self, text: &T) -> CloseCheck {
        match (&self.location, self.changes) {
            (Location::File(_), Changes::Unsaved) => CloseCheck::Confirm(Loss::UnsavedChanges),
            (Location::File(_), Changes::Saved) => CloseCheck::Close,
            (Location::Scratch, _) => {
                let blank = (0..text.line_count()).all(|line| text.line(line).trim().is_empty());
                if blank {
                    CloseCheck::Close
                } else {
                    CloseCheck::Confirm(Loss::ScratchContent)
                }
            }
        }
    }
}

/// 閉じると失うもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    /// ファイルに保存していない変更
    UnsavedChanges,
    /// スクラッチパッドの中身
    ScratchContent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseCheck {
    Close,
    /// 利用者に確かめてから閉じる
    Confirm(Loss),
}

/// パスから言語を推定し、分からなければ中身から推定する
fn detect(path: &Path, text: &str) -> SyntaxLanguage {
    match SyntaxLanguage::detect_path(&path.to_string_lossy()) {
        SyntaxLanguage::PlainText => {
            SyntaxLanguage::detect_content(text).unwrap_or(SyntaxLanguage::PlainText)
        }
        language => language,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Buffer;
    use crate::vim::Command;

    fn config() -> AppConfig {
        AppConfig::default()
    }

    fn loaded(text: &str, encoding: TextEncoding, line_ending: LineEnding) -> DecodedDocument {
        DecodedDocument {
            text: text.to_string(),
            encoding,
            line_ending,
        }
    }

    #[test]
    fn テキストが変わると未保存になりバージョンが進む() {
        let mut document = Document::scratch();
        let commands = document.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(
            commands,
            [DocumentCommand::Highlight, DocumentCommand::Persist]
        );
        assert_eq!(document.changes(), Changes::Unsaved);
        assert_eq!(document.version(), 1);
    }

    #[test]
    fn スクラッチパッドは文字コードを変えても未保存にしない() {
        let mut document = Document::scratch();
        document.handle(
            DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
            &config(),
        );
        assert_eq!(document.encoding(), TextEncoding::ShiftJis);
        assert_eq!(document.changes(), Changes::Saved);
        let mut file = Document::from_file(
            PathBuf::from("/tmp/a.csv"),
            &loaded("", TextEncoding::Utf8, LineEnding::Lf),
        );
        file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config());
        assert_eq!(file.changes(), Changes::Unsaved);
        // 同じ値なら何もしない
        assert_eq!(
            file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config()),
            []
        );
    }

    #[test]
    fn ファイルを読み込む() {
        let mut document = Document::scratch();
        document.handle(DocumentEvent::TextChanged, &config());
        let commands = document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/x.csv"),
                document: loaded("a,b\n", TextEncoding::Utf8Bom, LineEnding::Crlf),
            },
            &config(),
        );
        assert_eq!(
            commands.first(),
            Some(&DocumentCommand::Replace {
                range: 0..usize::MAX,
                text: "a,b\n".to_string()
            })
        );
        assert!(commands.contains(&DocumentCommand::Highlight));
        assert_eq!(document.language(), SyntaxLanguage::Csv);
        assert_eq!(document.encoding(), TextEncoding::Utf8Bom);
        assert_eq!(document.line_ending(), LineEnding::Crlf);
        assert_eq!(document.changes(), Changes::Saved);
    }

    #[test]
    fn 拡張子で分からなければ中身から言語を推定する() {
        let document = Document::from_file(
            PathBuf::from("/tmp/run"),
            &loaded("#!/bin/bash\necho", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert_eq!(document.language(), SyntaxLanguage::Shell);
    }

    #[test]
    fn 名前を付けて保存すると言語を推定する() {
        let mut document = Document::scratch();
        document.handle(DocumentEvent::TextChanged, &config());
        document.handle(
            DocumentEvent::Saved {
                path: PathBuf::from("/tmp/x.tsv"),
                encoding: TextEncoding::Utf8,
                line_ending: LineEnding::Lf,
            },
            &config(),
        );
        assert_eq!(document.language(), SyntaxLanguage::Tsv);
        assert_eq!(document.changes(), Changes::Saved);
        assert_eq!(document.title(&Buffer::new("a\tb")), "x.tsv");
    }

    #[test]
    fn 表示はタブごとに切り替えて設定の読み直しでも保つ() {
        let mut config = config();
        let mut document = Document::scratch();
        assert!(document.wraps(&config), "既定は設定ファイルの soft_wrap");
        assert_eq!(
            document.handle(
                DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
                &config
            ),
            [DocumentCommand::Persist]
        );
        assert!(!document.wraps(&config));
        config.editor.soft_wrap = true;
        assert!(!document.wraps(&config), "切り替えたタブは設定に従わない");

        assert!(document.shows_line_numbers(&config));
        assert!(!document.shows_invisibles(&config));
        document.handle(
            DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Off),
            &config,
        );
        document.handle(
            DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
            &config,
        );
        assert!(!document.shows_line_numbers(&config));
        assert!(document.shows_invisibles(&config));
    }

    #[test]
    fn 言語のメニューはcsvとtsvを見せ方ごとに並べる() {
        let labels: Vec<String> = LanguageChoice::all()
            .into_iter()
            .map(LanguageChoice::label)
            .collect();
        let at = labels.iter().position(|label| label == "CSV").unwrap();
        assert_eq!(
            labels[at..at + 4],
            ["CSV", "CSV (Color)", "TSV", "TSV (Color)"]
        );
        assert_eq!(labels.len(), SyntaxLanguage::ALL.len() + 2);
        assert_eq!(LanguageChoice::of(SyntaxLanguage::Csv, true).label(), "CSV");
        assert_eq!(
            LanguageChoice::of(SyntaxLanguage::Csv, false).label(),
            "CSV (Color)"
        );
        assert_eq!(
            LanguageChoice::of(SyntaxLanguage::Json, true).label(),
            "JSON"
        );
        for choice in LanguageChoice::all() {
            let table = choice.layout == Layout::Table;
            assert_eq!(LanguageChoice::of(choice.language(), table), choice);
        }
    }

    #[test]
    fn 言語のメニューから言語と見せ方を選ぶ() {
        let config = AppConfig::default();
        let mut document = Document::scratch();
        let choose = |document: &mut Document, language, table| {
            document.handle(
                DocumentEvent::Choose(LanguageChoice::of(language, table)),
                &config,
            )
        };
        let commands = choose(&mut document, SyntaxLanguage::Csv, false);
        assert_eq!(document.language(), SyntaxLanguage::Csv);
        assert_eq!(
            document.table(&config),
            None,
            "CSV (Color) はテキストで見せる"
        );
        assert!(commands.contains(&DocumentCommand::Highlight));
        let commands = choose(&mut document, SyntaxLanguage::Csv, true);
        assert_eq!(document.table(&config), Some(Delimiter::Comma));
        assert!(
            !commands.contains(&DocumentCommand::Highlight),
            "言語は同じ"
        );
        assert!(commands.contains(&DocumentCommand::Persist));
        assert_eq!(choose(&mut document, SyntaxLanguage::Csv, true), []);
        // ほかの言語にしても、表にするかの切り替えは覚えておく
        choose(&mut document, SyntaxLanguage::Json, false);
        assert_eq!(document.table(&config), None);
        document.handle(DocumentEvent::SetLanguage(SyntaxLanguage::Tsv), &config);
        assert_eq!(document.table(&config), Some(Delimiter::Tab));
    }

    #[test]
    fn 表で見せるのはcsvとtsvだけ() {
        let mut config = AppConfig::default();
        config.csv.table = false;
        let mut document = Document::scratch();
        let flip = DocumentEvent::SetOption(VimOption::Table, Toggle::Flip);
        assert_eq!(document.table(&config), None);
        document.handle(DocumentEvent::SetLanguage(SyntaxLanguage::Csv), &config);
        assert_eq!(
            document.table(&config),
            None,
            "既定は設定ファイルの csv.table"
        );
        document.handle(flip.clone(), &config);
        assert_eq!(document.table(&config), Some(Delimiter::Comma));
        document.handle(DocumentEvent::SetLanguage(SyntaxLanguage::Tsv), &config);
        assert_eq!(document.table(&config), Some(Delimiter::Tab));
        // CSV / TSV でなければ、表にする設定でもテキストで見せる
        document.handle(DocumentEvent::SetLanguage(SyntaxLanguage::Json), &config);
        assert_eq!(document.table(&config), None);
        // 設定ファイルで表にしていても、このタブで切り替えたものを保つ
        config.csv.table = true;
        let mut other = Document::scratch();
        other.handle(DocumentEvent::SetLanguage(SyntaxLanguage::Csv), &config);
        assert_eq!(other.table(&config), Some(Delimiter::Comma));
        other.handle(flip, &config);
        assert_eq!(other.table(&config), None);
    }

    #[test]
    fn 切り替えの法則() {
        for state in [Override::FollowConfig, Override::On, Override::Off] {
            for config in [true, false] {
                let flipped = state.apply(Toggle::Flip, config);
                assert_eq!(flipped.resolve(config), !state.resolve(config));
                assert_eq!(
                    flipped.apply(Toggle::Flip, config).resolve(config),
                    state.resolve(config)
                );
                assert!(state.apply(Toggle::On, config).resolve(!config));
                assert!(!state.apply(Toggle::Off, config).resolve(!config));
            }
        }
    }

    #[test]
    fn スクラッチパッドのタイトルは最初の行() {
        let document = Document::scratch();
        assert_eq!(document.title(&Buffer::new("")), "Untitled");
        assert_eq!(
            document.title(&Buffer::new("\n  \n  hello world \nnext")),
            "hello world"
        );
        assert_eq!(
            document.title(&Buffer::new("あ".repeat(50))),
            format!("{}…", "あ".repeat(40))
        );
        assert_eq!(
            document.title(&Buffer::new("あ".repeat(40))),
            "あ".repeat(40)
        );
    }

    #[test]
    fn 読み取り専用の切り替え() {
        let mut document = Document::scratch();
        assert_eq!(
            document.handle(DocumentEvent::ToggleReadOnly, &config()),
            [
                DocumentCommand::Notify(DocumentNotice::ReadOnly),
                DocumentCommand::Persist
            ]
        );
        assert_eq!(document.access(), Access::ReadOnly);
        assert_eq!(document.judge_edit(), Verdict::Block);
        document.handle(DocumentEvent::ToggleReadOnly, &config());
        assert_eq!(document.access(), Access::Editable);
        assert_eq!(document.judge_edit(), Verdict::Allow);
    }

    #[test]
    fn 読み取り専用では_vim_の編集と挿入モードを止める() {
        let mut document = Document::scratch();
        let replace = [Command::Replace {
            range: 0..1,
            text: String::new(),
        }];
        let normal = ModeKind::Normal;
        assert_eq!(document.judge_vim(&replace, normal, normal), Verdict::Allow);
        document.handle(DocumentEvent::ToggleReadOnly, &config());
        assert_eq!(document.judge_vim(&replace, normal, normal), Verdict::Block);
        assert_eq!(
            document.judge_vim(&[Command::Undo], normal, normal),
            Verdict::Block
        );
        assert_eq!(
            document.judge_vim(&[], normal, ModeKind::Insert),
            Verdict::Block
        );
        // 移動は通す
        assert_eq!(
            document.judge_vim(&[Command::MoveCursor(1)], normal, normal),
            Verdict::Allow
        );
    }

    #[test]
    fn 保存した付帯情報から戻す() {
        let mut document = Document::from_file(
            PathBuf::from("/tmp/a.csv"),
            &loaded("a", TextEncoding::ShiftJis, LineEnding::Crlf),
        );
        document.handle(DocumentEvent::TextChanged, &config());
        document.handle(DocumentEvent::ToggleReadOnly, &config());
        document.handle(
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Off),
            &config(),
        );
        document.handle(DocumentEvent::SetCsvHeaderLine(2), &config());
        let restored = Document::restore(document.snapshot());
        assert_eq!(restored.snapshot(), document.snapshot());
        assert_eq!(restored.changes(), Changes::Unsaved);
        assert_eq!(restored.access(), Access::ReadOnly);
        assert!(!restored.wraps(&config()));
        assert_eq!(restored.csv_header_line(), 2);
        assert_eq!(restored.language(), SyntaxLanguage::Csv);
    }

    #[test]
    fn 閉じる前に確かめるもの() {
        let mut scratch = Document::scratch();
        assert_eq!(
            scratch.close_check(&Buffer::new(" \n\t")),
            CloseCheck::Close
        );
        scratch.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(
            scratch.close_check(&Buffer::new("\nmemo")),
            CloseCheck::Confirm(Loss::ScratchContent)
        );
        let mut file = Document::from_file(
            PathBuf::from("/tmp/a.txt"),
            &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert_eq!(file.close_check(&Buffer::new("x")), CloseCheck::Close);
        file.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(
            file.close_check(&Buffer::new("")),
            CloseCheck::Confirm(Loss::UnsavedChanges)
        );
    }

    #[test]
    fn csvとtsvはカーソル位置の説明を作らない() {
        let mut document = Document::from_file(
            PathBuf::from("/tmp/a.csv"),
            &loaded("a,b\n1,2", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert_eq!(
            document.handle(DocumentEvent::CursorMoved(4), &config()),
            [DocumentCommand::Persist]
        );
        assert_eq!(document.cursor_context(), None);
    }

    #[test]
    fn カーソル位置の説明は今の版と位置のときだけ使う() {
        let mut document = Document::from_file(
            PathBuf::from("/tmp/a.json"),
            &loaded("{\"a\": 1}", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert_eq!(
            document.handle(DocumentEvent::CursorMoved(4), &config()),
            [DocumentCommand::Persist, DocumentCommand::DescribeCursor]
        );
        // 古い版の結果は捨てる
        document.handle(
            DocumentEvent::CursorContextReady {
                context: Some(CursorContext::Path(".old".to_string())),
                version: 99,
                offset: 4,
            },
            &config(),
        );
        assert_eq!(document.cursor_context(), None);
        document.handle(
            DocumentEvent::CursorContextReady {
                context: Some(CursorContext::Path(".a".to_string())),
                version: 0,
                offset: 4,
            },
            &config(),
        );
        assert_eq!(
            document
                .cursor_context()
                .map(ToString::to_string)
                .as_deref(),
            Some(".a")
        );
        // 説明のない言語にしたら消す
        document.handle(
            DocumentEvent::SetLanguage(SyntaxLanguage::PlainText),
            &config(),
        );
        assert_eq!(document.cursor_context(), None);
        assert_eq!(
            document.handle(DocumentEvent::CursorMoved(1), &config()),
            [DocumentCommand::Persist]
        );
    }
}
