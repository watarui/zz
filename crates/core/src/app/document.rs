//! タブ 1 つ分のドキュメントの情報（場所・文字コード・言語・未保存か・表示の切り替え）の状態機械。
//!
//! テキスト本体はエディタコンポーネントが持つ。ここではテキストの「付帯情報」だけを持ち、
//! テキストは [`TextSource`] で読む。
//!
//! 設計:
//! - `bool` を並べず、意味のある状態を enum にする（[`Location`] `Changes` `Access` [`Override`]）。
//! - 表示の切り替え（折り返し・行番号・不可視文字）は「設定ファイルに従う」「このタブだけ ON / OFF」の 3 つ。
//!   タブの幅は「設定ファイルに従う」か「このタブだけの幅」。
//!   設定ファイルを読み直しても、このタブで切り替えたものは保つ。

use crate::i18n::Message;
use std::path::{Path, PathBuf};

use unicode_segmentation::UnicodeSegmentation;

use crate::config::{AppConfig, TabWidth};
use crate::encoding::{
    DecodedDocument, LineEnding, LineEndings, OriginalLineEndings, SaveLineEndings, TextEncoding,
};
use crate::sheet::Delimiter;
use crate::sheet::line_endings::{self, Judged};
use crate::syntax::{Language, Languages};
use crate::text::TextSource;
use crate::vim::{ModeKind, Overwrite, Toggle, VimOption};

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
/// 作れる組み合わせを [`LanguageChoice::all`] と [`LanguageChoice::of`] だけに限る（フィールドは公開しない）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageChoice {
    language: Language,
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
    /// メニューに並べる順（言語の一覧は Shell が持つので、引数で受け取る）
    #[must_use]
    pub fn all(languages: &Languages) -> Vec<Self> {
        languages
            .all()
            .iter()
            .flat_map(|language| {
                let layouts: &[Layout] = if language.delimiter().is_some() {
                    &[Layout::Table, Layout::Colored]
                } else {
                    &[Layout::Text]
                };
                layouts.iter().map(move |&layout| Self {
                    language: language.clone(),
                    layout,
                })
            })
            .collect()
    }

    /// 今の言語と見せ方に当たる項目（`table` は表で見せているか）
    #[must_use]
    pub fn of(language: &Language, table: bool) -> Self {
        let layout = match (language.delimiter(), table) {
            (None, _) => Layout::Text,
            (Some(_), true) => Layout::Table,
            (Some(_), false) => Layout::Colored,
        };
        Self {
            language: language.clone(),
            layout,
        }
    }

    #[must_use]
    pub const fn language(&self) -> &Language {
        &self.language
    }

    /// メニューとステータスバーに出す名前（英語。プレーンテキストの名前は Shell が訳す）
    #[must_use]
    pub fn label(&self) -> String {
        let name = self.language.name();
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
    /// ファイルを読み込んだ（開いた・文字コードを指定して開き直した）。
    /// テキストの置き換えを返し、その結果として次に届く [`Self::TextChanged`] は、保存していない変更にしない
    Loaded {
        path: PathBuf,
        document: DecodedDocument,
        /// パスと中身から Shell が判定した言語（言語の一覧は Shell が持つ）
        language: Language,
    },
    /// ファイルに保存した
    Saved {
        path: PathBuf,
        encoding: TextEncoding,
        /// 保存した内容の改行の記録（[`Document::after_save`]。既定だけで同じに書けるなら `None`）
        original_line_endings: Option<OriginalLineEndings>,
        /// 保存先のパスから Shell が判定した言語。
        /// スクラッチパッドを保存して、言語がプレーンテキストのときだけ使う
        detected: Language,
    },
    SetLanguage(Language),
    /// 言語の定義ファイルを読み直した: 今の言語と同じ名前の、新しい定義（Shell が一覧から引いたもの）
    DefinitionReloaded(Language),
    /// 言語のメニューから選んだ（言語と、CSV / TSV なら見せ方も変える）
    Choose(LanguageChoice),
    /// 保存するときの文字コードを変える（中身はそのまま）
    SetEncoding(TextEncoding),
    /// 保存するときの改行コードを 1 つにそろえる（行の区切りもセルの中も。混在の記録も捨てる）
    SetLineEnding(LineEnding),
    /// 折り返し・行番号・不可視文字の表示をこのタブだけ変える
    SetOption(VimOption, Toggle),
    /// タブの幅をこのタブだけ変える（Vim の `:set ts` `:retab {幅}`）
    SetTabWidth(TabWidth),
    ToggleReadOnly,
    /// CSV / TSV の見出しにする行（0 始まり）
    SetCsvHeaderLine(usize),
}

/// ドキュメントが Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentCommand {
    /// ファイルを読み直した中身でテキスト全体を置き換える（利用者の編集ではないので、読み取り専用のタブでも通す）
    Reload {
        text: String,
    },
    MoveCursor(usize),
    /// シンタックスハイライトをやり直す（間引くのは Shell）
    Highlight,
    /// スクラッチパッド・セッションを保存する（間引くのは Shell）
    Persist,
    Notify(DocumentNotice),
}

/// ステータスバーに出す知らせ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentNotice {
    ReadOnly,
    Editable,
    /// 読み取り専用のタブを編集しようとした
    EditBlocked,
    /// 読み取り専用のタブのファイルに書こうとした（保存・`:w`）
    SaveBlocked,
}

impl DocumentNotice {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub const fn message(self) -> Message {
        match self {
            Self::ReadOnly => Message::new("Switched to read-only"),
            Self::Editable => Message::new("Switched to editable"),
            Self::EditBlocked => Message::new("Cannot edit: the tab is read-only"),
            Self::SaveBlocked => Message::new("Cannot save: the tab is read-only"),
        }
    }
}

/// 英語の文
impl std::fmt::Display for DocumentNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// タブやウィンドウのタイトル。
///
/// 空のスクラッチパッドの「Untitled」は画面の言語で見せるので、文字列にせず区別して返す
/// （ファイル名や本文の行は訳さない。同じ文字列の行を訳してしまわないよう、型で分ける）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Title {
    /// ファイル名か、スクラッチパッドの最初の空でない行
    Text(String),
    /// 空のスクラッチパッド
    Untitled,
}

/// 空のスクラッチパッドのタイトル（英語。対訳表のキー）
const UNTITLED: &str = crate::text!("Untitled");

impl Title {
    /// 見せる文。`Untitled` は `language` に訳す
    #[must_use]
    pub fn render(self, language: crate::i18n::Language) -> String {
        match self {
            Self::Text(text) => text,
            Self::Untitled => crate::i18n::translate(language, UNTITLED).to_string(),
        }
    }
}

/// 英語の文
impl std::fmt::Display for Title {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Untitled => f.write_str(UNTITLED),
        }
    }
}

/// 読み取り専用のタブで、Vim の操作を通すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// 通さない。Shell は Vim の状態を操作の前に戻し、[`DocumentNotice::EditBlocked`] を知らせる
    Block,
}

/// ファイルに書く先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteTarget {
    /// このタブのファイル（別の名前で指していても同じファイルなら）。保存・`:w`・`:wa`
    OwnFile,
    /// 別のファイル（名前を付けて保存・`:sav`）。スクラッチパッドの保存も
    OtherFile,
}

/// 表示の切り替え
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewOptions {
    pub wrap: Override,
    pub line_numbers: Override,
    pub invisibles: Override,
    /// CSV / TSV を表で見せる
    pub table: Override,
    /// このタブだけのタブの幅。`None` なら設定ファイルの `editor.tab_width`
    pub tab_width: Option<TabWidth>,
}

/// 次に起動したときのために保存しておく付帯情報（テキストとカーソルの位置は Shell が別に持つ）。
///
/// 書き出す形式（JSON など）は Shell が決める。ここではどの値を残すかだけを決める。
/// 版は作り直せるので残さない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub location: Location,
    pub encoding: TextEncoding,
    /// 新しく増えた改行の既定
    pub line_endings: LineEndings,
    /// 混在の記録を持っていたか（記録そのものは残さない。戻すときにファイルを読んで作り直す）
    pub mixed_line_endings: bool,
    pub language: Language,
    pub changes: Changes,
    pub access: Access,
    pub options: ViewOptions,
    pub csv_header_line: usize,
}

/// ステータスバーに出す改行コードの状態
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEndingStatus {
    /// そろっている
    Uniform(LineEnding),
    /// CSV / TSV で、行の区切りとセルの中が違う
    Split(LineEndings),
    /// 混在の記録がある（行の区切りの既定）
    Mixed(LineEnding),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    location: Location,
    encoding: TextEncoding,
    /// 新しく増えた改行の既定
    line_endings: LineEndings,
    /// セルの中の改行を見分ける区切り文字。読み込んだときの言語のもので、あとで言語を変えても判定し直さない
    cell_delimiter: Option<Delimiter>,
    /// 混在したファイルを読んだときの改行の記録（既定だけで元どおりに書けるファイルにはない）
    original_line_endings: Option<OriginalLineEndings>,
    language: Language,
    changes: Changes,
    access: Access,
    options: ViewOptions,
    /// テキストが変わるたびに増える（作り終えた結果が古くないかの判定に使う）
    version: u64,
    csv_header_line: usize,
    /// 次に届くテキストの変化が何によるものか
    next_change: ChangeSource,
}

/// テキストの変化が何によるものか。
///
/// エディタコンポーネントは、利用者の編集でも Shell の置き換えでも同じ知らせ（[`DocumentEvent::TextChanged`]）を
/// 出すので、変化の知らせだけでは読み直しかどうかが分からない。読み直しの置き換え（[`DocumentCommand::Reload`]）を
/// 頼んだら、次に届く変化はその結果なので、ここに覚えておく
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeSource {
    /// ふつうの編集（保存していない変更になる）
    Edit,
    /// ファイルの読み直し。中身はファイルと同じなので、保存していない変更にしない
    Reload,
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
            line_endings: LineEndings::uniform(LineEnding::Lf),
            cell_delimiter: None,
            original_line_endings: None,
            language: Language::default(),
            changes: Changes::Saved,
            access: Access::Editable,
            options: ViewOptions::default(),
            version: 0,
            csv_header_line: 0,
            next_change: ChangeSource::Edit,
        }
    }

    /// 保存しておいた付帯情報から戻す。混在の記録はない（ファイルを読んで作り直したら
    /// [`Self::set_original_line_endings`] で渡す）
    #[must_use]
    pub fn restore(snapshot: Snapshot) -> Self {
        Self {
            location: snapshot.location,
            encoding: snapshot.encoding,
            line_endings: snapshot.line_endings,
            cell_delimiter: snapshot.language.delimiter(),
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
            line_endings: self.line_endings,
            mixed_line_endings: self.original_line_endings.is_some(),
            language: self.language.clone(),
            changes: self.changes,
            access: self.access,
            options: self.options,
            csv_header_line: self.csv_header_line,
        }
    }

    /// ファイルから読み込んだドキュメント。`language` は、パスと中身から Shell が判定した言語
    #[must_use]
    pub fn from_file(path: PathBuf, document: &DecodedDocument, language: Language) -> Self {
        let cell_delimiter = language.delimiter();
        let judged = line_endings::judge(&document.text, &document.line_endings, cell_delimiter);
        Self {
            language,
            encoding: document.encoding,
            line_endings: judged.defaults,
            cell_delimiter,
            original_line_endings: judged.original,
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

    /// 新しく増えた改行の既定
    #[must_use]
    pub fn line_endings(&self) -> LineEndings {
        self.line_endings
    }

    #[must_use]
    pub fn line_ending_status(&self) -> LineEndingStatus {
        if self.original_line_endings.is_some() {
            LineEndingStatus::Mixed(self.line_endings.line)
        } else if self.line_endings.is_uniform() {
            LineEndingStatus::Uniform(self.line_endings.line)
        } else {
            LineEndingStatus::Split(self.line_endings)
        }
    }

    /// 今のテキストを保存するときの改行コード（変わっていない行は読み込んだときの改行コードのまま）
    #[must_use]
    pub fn save_line_endings(&self, text: &str) -> SaveLineEndings {
        line_endings::for_save(
            text,
            self.cell_delimiter,
            self.line_endings,
            self.original_line_endings.as_ref(),
        )
    }

    /// 保存した内容の改行の記録（[`DocumentEvent::Saved`] で渡す）
    #[must_use]
    pub fn after_save(&self, text: &str, saved: &SaveLineEndings) -> Option<OriginalLineEndings> {
        line_endings::after_save(text, self.cell_delimiter, self.line_endings, saved)
    }

    /// セッションから戻したタブに、ファイルを読み直して作った混在の記録を渡す
    pub fn set_original_line_endings(&mut self, original: Option<OriginalLineEndings>) {
        self.original_line_endings = original;
    }

    #[must_use]
    pub const fn language(&self) -> &Language {
        &self.language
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

    #[must_use]
    pub fn wraps(&self, config: &AppConfig) -> bool {
        self.options.wrap.resolve(self.default_wrap(config))
    }

    /// タブで切り替えていないときの折り返し: CSV / TSV は `csv.soft_wrap`、ほかは `editor.soft_wrap`
    fn default_wrap(&self, config: &AppConfig) -> bool {
        if self.language.delimiter().is_some() {
            config.csv.soft_wrap
        } else {
            config.editor.soft_wrap
        }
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

    /// タブの幅（エディタのタブの表示と、Vim の `>>` `<<` `:retab` の幅）
    #[must_use]
    pub fn tab_width(&self, config: &AppConfig) -> TabWidth {
        self.options.tab_width.unwrap_or(config.editor.tab_width)
    }

    /// 表で見せるなら、その区切り文字。CSV / TSV でなければ、設定にかかわらずテキストで見せる
    #[must_use]
    pub fn table(&self, config: &AppConfig) -> Option<Delimiter> {
        self.language
            .delimiter()
            .filter(|_| self.options.table.resolve(config.csv.table))
    }

    /// タブやウィンドウのタイトル。スクラッチパッドは最初の空でない行（40 文字まで）
    #[must_use]
    pub fn title<T: TextSource + ?Sized>(&self, text: &T) -> Title {
        const LIMIT: usize = 40;
        if let Some(name) = self.path().and_then(Path::file_name) {
            return Title::Text(name.to_string_lossy().into_owned());
        }
        // 先頭の 400 バイトほどだけを見る（大きなテキストを読み切らない）
        let first = (0..text.line_count())
            .take_while(|&line| text.line_start(line) < 400)
            .map(|line| text.line(line))
            .find(|line| !line.trim().is_empty());
        let Some(line) = first else {
            return Title::Untitled;
        };
        let trimmed = line.trim();
        let mut graphemes = trimmed.graphemes(true);
        let head: String = graphemes.by_ref().take(LIMIT).collect();
        if graphemes.next().is_some() {
            Title::Text(format!("{head}…"))
        } else {
            Title::Text(head)
        }
    }

    pub fn handle(&mut self, event: DocumentEvent, config: &AppConfig) -> Vec<DocumentCommand> {
        use DocumentCommand::{Highlight, Notify, Persist};
        match event {
            DocumentEvent::TextChanged => {
                self.version += 1;
                match std::mem::replace(&mut self.next_change, ChangeSource::Edit) {
                    ChangeSource::Edit => {
                        self.changes = Changes::Unsaved;
                        vec![Highlight, Persist]
                    }
                    // 読み込んだときに、ハイライトと書き出しは頼んである
                    ChangeSource::Reload => vec![Highlight],
                }
            }
            // カーソルだけでは書き出さない（未保存のタブの全文を写すことになる）。カーソルの位置はセッションを
            // 書き出すたびに読むので、ほかの変化・終了・ウインドウを閉じるときに一緒に残る
            DocumentEvent::CursorMoved(_) => Vec::new(),
            DocumentEvent::Loaded {
                path,
                document,
                language,
            } => self.loaded(path, document, language),
            DocumentEvent::Saved {
                path,
                encoding,
                original_line_endings,
                detected,
            } => {
                let was_scratch = self.location == Location::Scratch;
                self.location = Location::File(path);
                self.encoding = encoding;
                self.original_line_endings = original_line_endings;
                self.changes = Changes::Saved;
                if was_scratch && self.language.is_plain() {
                    self.cell_delimiter = detected.delimiter();
                    self.language = detected;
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
            DocumentEvent::DefinitionReloaded(language) => {
                // 別の言語の定義や、同じ定義なら何もしない（言語は変えず、定義だけを差し替える）
                if language != self.language || language.same_definition(&self.language) {
                    return Vec::new();
                }
                self.language = language;
                vec![Highlight]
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
                let uniform = LineEndings::uniform(line_ending);
                if self.line_endings == uniform && self.original_line_endings.is_none() {
                    return Vec::new();
                }
                self.line_endings = uniform;
                self.original_line_endings = None;
                self.mark_file_unsaved();
                vec![Persist]
            }
            DocumentEvent::SetOption(option, toggle) => {
                self.set_option(option, toggle, config);
                vec![Persist]
            }
            DocumentEvent::SetTabWidth(width) => {
                // 設定と同じ幅でも覚える（設定を変えても、`:set ts` で決めたタブは変わらない。`:set wrap` と同じ）
                self.options.tab_width = Some(width);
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
            DocumentEvent::SetCsvHeaderLine(line) => {
                self.csv_header_line = line;
                Vec::new()
            }
        }
    }

    /// ファイルを読み込んだ: 付帯情報をファイルのものにし、テキストを置き換えてもらう
    fn loaded(
        &mut self,
        path: PathBuf,
        document: DecodedDocument,
        language: Language,
    ) -> Vec<DocumentCommand> {
        self.language = language;
        self.location = Location::File(path);
        self.encoding = document.encoding;
        let cell_delimiter = self.language.delimiter();
        let Judged { defaults, original } =
            line_endings::judge(&document.text, &document.line_endings, cell_delimiter);
        self.line_endings = defaults;
        self.cell_delimiter = cell_delimiter;
        self.original_line_endings = original;
        self.changes = Changes::Saved;
        self.version += 1;
        // 置き換えの結果として届く次の変化は、保存していない変更にしない
        self.next_change = ChangeSource::Reload;
        vec![
            DocumentCommand::Reload {
                text: document.text,
            },
            DocumentCommand::MoveCursor(0),
            DocumentCommand::Highlight,
            DocumentCommand::Persist,
        ]
    }

    /// 言語のメニューから選んだ: 言語と、CSV / TSV なら表で見せるかを変える
    fn choose(&mut self, choice: LanguageChoice) -> Vec<DocumentCommand> {
        let table = match choice.layout {
            Layout::Text => self.options.table,
            Layout::Table => Override::On,
            Layout::Colored => Override::Off,
        };
        if choice.language == self.language && table == self.options.table {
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
        let default_wrap = self.default_wrap(config);
        let options = &mut self.options;
        match option {
            VimOption::Wrap => {
                options.wrap = options.wrap.apply(toggle, default_wrap);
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
        if self.access == Access::Editable {
            return Verdict::Allow;
        }
        let edits = commands.iter().any(crate::vim::Command::edits_text);
        // Insert・置換モードに入るのも止める（入ってから打つ文字は Vim を通らない・止める前に上書きが始まる）
        let enters_typing = after.types_text() && !before.types_text();
        if edits || enters_typing {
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

    /// 読み取り専用のタブで、ファイルに書くのを通すか。止めるのはこのタブのファイルへの上書きだけで、
    /// 別のファイルへの名前を付けて保存と、`!` を付けたもの（`:w!`）は通す（Vim と同じ）
    #[must_use]
    pub fn judge_write(&self, target: WriteTarget, overwrite: Overwrite) -> Verdict {
        match (self.access, target, overwrite) {
            (Access::ReadOnly, WriteTarget::OwnFile, Overwrite::Guarded) => Verdict::Block,
            (Access::Editable, ..) | (_, WriteTarget::OtherFile, _) | (_, _, Overwrite::Forced) => {
                Verdict::Allow
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::DetectedLineEndings;
    use crate::text::Buffer;
    use crate::vim::Command;

    fn config() -> AppConfig {
        AppConfig::default()
    }

    /// 組み込みの言語を名前で引く
    fn language(name: &str) -> Language {
        Languages::builtin().by_name(name).unwrap()
    }

    /// Shell がする判定（パスから、分からなければ中身から）と同じ形で、ファイルのドキュメントを作る
    fn from_file(path: &str, document: &DecodedDocument) -> Document {
        let language = Languages::builtin().detect(path, &document.text);
        Document::from_file(PathBuf::from(path), document, language)
    }

    /// 読んだ結果（改行コードは `line_ending` の 1 種類）
    fn loaded(text: &str, encoding: TextEncoding, line_ending: LineEnding) -> DecodedDocument {
        DecodedDocument {
            text: text.to_string(),
            encoding,
            line_endings: DetectedLineEndings::Uniform(line_ending),
        }
    }

    /// バイト列から読んだ結果
    fn decoded(raw: &str) -> DecodedDocument {
        crate::encoding::decode(raw.as_bytes()).unwrap()
    }

    /// 混在したファイルは記録を持ち、メニューで 1 つにそろえると記録を捨てる。そろったあとに同じものを選んでも何もしない
    #[test]
    fn choosing_a_line_ending_drops_the_mixed_record() {
        let mut file = from_file("/tmp/a.txt", &decoded("a\r\nb\nc\r\n"));
        assert_eq!(
            file.line_ending_status(),
            LineEndingStatus::Mixed(LineEnding::Crlf)
        );
        assert!(file.snapshot().mixed_line_endings);
        assert_eq!(
            file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config()),
            [DocumentCommand::Persist]
        );
        assert_eq!(
            file.line_ending_status(),
            LineEndingStatus::Uniform(LineEnding::Crlf)
        );
        assert!(!file.snapshot().mixed_line_endings);
        assert_eq!(file.changes(), Changes::Unsaved);
        assert_eq!(
            file.save_line_endings("a\nb\nc\n"),
            SaveLineEndings::Uniform(LineEnding::Crlf)
        );
        assert_eq!(
            file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config()),
            []
        );
    }

    /// Excel 型の CSV は行とセルの中で別の既定を持つ。読み込んだあとに言語を変えても判定し直さない
    #[test]
    fn excel_style_csv_keeps_its_line_endings_when_the_language_changes() {
        let mut file = from_file("/tmp/a.csv", &decoded("a,\"x\ny\"\r\nb,c\r\n"));
        let split = LineEndings {
            line: LineEnding::Crlf,
            in_cell: LineEnding::Lf,
        };
        assert_eq!(file.line_ending_status(), LineEndingStatus::Split(split));
        file.handle(DocumentEvent::SetLanguage(Language::default()), &config());
        assert_eq!(file.line_ending_status(), LineEndingStatus::Split(split));
        assert_eq!(
            file.save_line_endings("a,\"x\ny\"\nb,c\n"),
            SaveLineEndings::PerLine(vec![LineEnding::Lf, LineEnding::Crlf, LineEnding::Crlf])
        );
        // 付帯情報を残して戻しても同じ既定（記録はない）
        let restored = Document::restore(file.snapshot());
        assert_eq!(restored.line_endings(), split);
    }

    /// セッションから戻した CSV / TSV も、セルの中の改行を言語の区切り文字で見分けて、行の区切りと
    /// セルの中の改行をそれぞれの既定で保存する（区切り文字は付帯情報に残さず、戻すときに言語から作り直す）
    #[test]
    fn restored_csv_and_tsv_save_line_breaks_in_cells_by_their_own_default() {
        let split = LineEndings {
            line: LineEnding::Crlf,
            in_cell: LineEnding::Lf,
        };
        for (path, saved, text) in [
            ("/tmp/a.csv", "a,\"x\ny\"\r\nb,c\r\n", "a,\"x\ny\"\nb,c\n"),
            (
                "/tmp/a.tsv",
                "a\t\"x\ny\"\r\nb\tc\r\n",
                "a\t\"x\ny\"\nb\tc\n",
            ),
        ] {
            let file = from_file(path, &decoded(saved));
            assert_eq!(file.line_endings(), split, "{path}");
            let restored = Document::restore(file.snapshot());
            let save = restored.save_line_endings(text);
            assert_eq!(save.apply(text), saved, "{path}");
            // 既定だけで書けたので、混在の記録は持たない
            assert_eq!(restored.after_save(text, &save), None, "{path}");
            // すべて CRLF で書いたなら、セルの中の改行が既定と違うので記録を持つ
            let all_crlf = SaveLineEndings::Uniform(LineEnding::Crlf);
            assert!(restored.after_save(text, &all_crlf).is_some(), "{path}");
        }
    }

    /// 保存したあとの記録を受け取る（既定だけで書けるようになったら記録はなくなる）
    #[test]
    fn saving_replaces_the_mixed_record() {
        let mut file = from_file("/tmp/a.txt", &decoded("a\r\nb\n"));
        let save = file.save_line_endings("a\nb\n");
        assert_eq!(
            save,
            SaveLineEndings::PerLine(vec![LineEnding::Crlf, LineEnding::Lf])
        );
        let original = file.after_save("a\nb\n", &save);
        assert!(original.is_some());
        file.handle(
            DocumentEvent::Saved {
                path: PathBuf::from("/tmp/a.txt"),
                encoding: TextEncoding::Utf8,
                original_line_endings: original,
                detected: Language::default(),
            },
            &config(),
        );
        assert_eq!(
            file.line_ending_status(),
            LineEndingStatus::Mixed(LineEnding::Crlf)
        );
        let uniform = SaveLineEndings::Uniform(LineEnding::Crlf);
        assert_eq!(file.after_save("a\nb\n", &uniform), None);
    }

    /// カーソルが動いただけでは書き出しを頼まない（未保存のタブの全文を写すことになる）
    #[test]
    fn moving_the_cursor_alone_does_not_ask_to_persist() {
        let mut document = Document::scratch();
        let commands = document.handle(DocumentEvent::CursorMoved(3), &AppConfig::default());
        assert_eq!(commands, []);
    }

    #[test]
    fn text_change_marks_unsaved_and_bumps_version() {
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
    fn scratch_encoding_change_stays_saved() {
        let mut document = Document::scratch();
        document.handle(
            DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
            &config(),
        );
        assert_eq!(document.encoding(), TextEncoding::ShiftJis);
        assert_eq!(document.changes(), Changes::Saved);
        let mut file = from_file(
            "/tmp/a.csv",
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
    fn load_file() {
        let mut document = Document::scratch();
        document.handle(DocumentEvent::TextChanged, &config());
        let commands = document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/x.csv"),
                document: loaded("a,b\n", TextEncoding::Utf8Bom, LineEnding::Crlf),
                language: language("CSV"),
            },
            &config(),
        );
        assert_eq!(
            commands.first(),
            Some(&DocumentCommand::Reload {
                text: "a,b\n".to_string()
            })
        );
        assert!(commands.contains(&DocumentCommand::Highlight));
        assert_eq!(document.language(), &language("CSV"));
        assert_eq!(document.encoding(), TextEncoding::Utf8Bom);
        // CSV で行が CRLF、セルの中の改行がない: セルの中の既定は LF
        assert_eq!(
            document.line_endings(),
            LineEndings {
                line: LineEnding::Crlf,
                in_cell: LineEnding::Lf
            }
        );
        assert_eq!(document.changes(), Changes::Saved);
    }

    /// 読み直しで頼んだ置き換えのあとに届く最初の変化は、読み直しのもの（保存していない変更にしない）。
    /// その次の変化からは、ふつうの編集
    #[test]
    fn text_change_from_reload_keeps_the_document_saved() {
        let mut document = from_file(
            "/tmp/a.txt",
            &loaded("abc", TextEncoding::Utf8, LineEnding::Lf),
        );
        document.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(document.changes(), Changes::Unsaved);
        document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/a.txt"),
                document: loaded("abc", TextEncoding::ShiftJis, LineEnding::Lf),
                language: language("Plain Text"),
            },
            &config(),
        );
        let version = document.version();
        let commands = document.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(document.changes(), Changes::Saved);
        assert!(commands.contains(&DocumentCommand::Highlight));
        assert!(document.version() > version, "テキストは変わった");
        document.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(document.changes(), Changes::Unsaved);
    }

    #[test]
    fn detects_language_from_content_without_extension() {
        let document = from_file(
            "/tmp/run",
            &loaded("#!/bin/bash\necho", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert_eq!(document.language(), &language("Shell"));
    }

    #[test]
    fn save_as_detects_language() {
        let mut document = Document::scratch();
        document.handle(DocumentEvent::TextChanged, &config());
        document.handle(
            DocumentEvent::Saved {
                path: PathBuf::from("/tmp/x.tsv"),
                encoding: TextEncoding::Utf8,
                original_line_endings: None,
                detected: language("TSV"),
            },
            &config(),
        );
        assert_eq!(document.language(), &language("TSV"));
        assert_eq!(document.changes(), Changes::Saved);
        assert_eq!(document.title(&Buffer::new("a\tb")).to_string(), "x.tsv");
    }

    #[test]
    fn view_options_are_per_tab_and_survive_config_reload() {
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
    fn tab_width_follows_the_config_until_set_for_the_tab() {
        let mut config = config();
        let mut document = Document::scratch();
        assert_eq!(document.tab_width(&config), TabWidth::DEFAULT);
        config.editor.tab_width = TabWidth::new(8).unwrap();
        assert_eq!(document.tab_width(&config), TabWidth::new(8).unwrap());
        let two = TabWidth::new(2).unwrap();
        assert_eq!(
            document.handle(DocumentEvent::SetTabWidth(two), &config),
            [DocumentCommand::Persist]
        );
        config.editor.tab_width = TabWidth::DEFAULT;
        assert_eq!(document.tab_width(&config), two, "設定を変えても保つ");
        // セッションから戻しても同じ
        let restored = Document::restore(document.snapshot());
        assert_eq!(restored.tab_width(&config), two);
    }

    #[test]
    fn language_menu_lists_csv_tsv_per_view_mode() {
        let languages = Languages::builtin();
        let labels: Vec<String> = LanguageChoice::all(&languages)
            .iter()
            .map(LanguageChoice::label)
            .collect();
        let at = labels.iter().position(|label| label == "CSV").unwrap();
        assert_eq!(
            labels[at..at + 4],
            ["CSV", "CSV (Color)", "TSV", "TSV (Color)"]
        );
        assert_eq!(labels.len(), languages.all().len() + 2);
        assert_eq!(LanguageChoice::of(&language("CSV"), true).label(), "CSV");
        assert_eq!(
            LanguageChoice::of(&language("CSV"), false).label(),
            "CSV (Color)"
        );
        assert_eq!(LanguageChoice::of(&language("JSON"), true).label(), "JSON");
        for choice in LanguageChoice::all(&languages) {
            let table = choice.layout == Layout::Table;
            assert_eq!(LanguageChoice::of(choice.language(), table), choice);
        }
    }

    #[test]
    fn choose_language_and_view_from_menu() {
        let config = AppConfig::default();
        let mut document = Document::scratch();
        let choose = |document: &mut Document, name: &str, table| {
            document.handle(
                DocumentEvent::Choose(LanguageChoice::of(&language(name), table)),
                &config,
            )
        };
        let commands = choose(&mut document, "CSV", false);
        assert_eq!(document.language(), &language("CSV"));
        assert_eq!(
            document.table(&config),
            None,
            "CSV (Color) はテキストで見せる"
        );
        assert!(commands.contains(&DocumentCommand::Highlight));
        let commands = choose(&mut document, "CSV", true);
        assert_eq!(document.table(&config), Some(Delimiter::Comma));
        assert!(
            !commands.contains(&DocumentCommand::Highlight),
            "言語は同じ"
        );
        assert!(commands.contains(&DocumentCommand::Persist));
        assert_eq!(choose(&mut document, "CSV", true), []);
        // ほかの言語にしても、表にするかの切り替えは覚えておく
        choose(&mut document, "JSON", false);
        assert_eq!(document.table(&config), None);
        document.handle(DocumentEvent::SetLanguage(language("TSV")), &config);
        assert_eq!(document.table(&config), Some(Delimiter::Tab));
    }

    #[test]
    fn reloaded_definition_replaces_the_language_and_highlights_again() {
        let config = AppConfig::default();
        let mut document = Document::scratch();
        document.handle(DocumentEvent::SetLanguage(language("Env")), &config);
        let reloaded = Languages::builtin().by_name("Env").unwrap();
        assert_eq!(
            document.handle(DocumentEvent::DefinitionReloaded(reloaded.clone()), &config),
            [DocumentCommand::Highlight]
        );
        assert!(document.language().same_definition(&reloaded));
        // 同じ定義をもう一度渡しても、何もしない
        assert_eq!(
            document.handle(DocumentEvent::DefinitionReloaded(reloaded), &config),
            []
        );
        // 別の言語の定義では、言語を変えない（言語を変えるのは SetLanguage）
        assert_eq!(
            document.handle(DocumentEvent::DefinitionReloaded(language("JSON")), &config),
            []
        );
        assert_eq!(document.language().name(), "Env");
    }

    /// CSV / TSV の折り返しの既定は `csv.soft_wrap`（既定は折り返さない）。タブで切り替えたものは設定に従わない
    #[test]
    fn csv_and_tsv_wrap_by_their_own_setting() {
        let mut config = AppConfig::default();
        assert!(config.editor.soft_wrap && !config.csv.soft_wrap);
        let mut document = Document::scratch();
        assert!(document.wraps(&config));
        document.handle(DocumentEvent::SetLanguage(language("CSV")), &config);
        assert!(!document.wraps(&config), "CSV は折り返さない");
        document.handle(DocumentEvent::SetLanguage(language("TSV")), &config);
        assert!(!document.wraps(&config));
        config.csv.soft_wrap = true;
        assert!(document.wraps(&config), "設定で折り返す");
        config.csv.soft_wrap = false;
        // 折り返しのボタン・`:set wrap` は、CSV の既定から切り替える
        document.handle(
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
            &config,
        );
        assert!(document.wraps(&config));
        config.editor.soft_wrap = false;
        assert!(document.wraps(&config), "切り替えたタブは設定に従わない");
        document.handle(DocumentEvent::SetLanguage(language("JSON")), &config);
        assert!(document.wraps(&config));
    }

    #[test]
    fn table_view_only_for_csv_and_tsv() {
        let mut config = AppConfig::default();
        config.csv.table = false;
        let mut document = Document::scratch();
        let flip = DocumentEvent::SetOption(VimOption::Table, Toggle::Flip);
        assert_eq!(document.table(&config), None);
        document.handle(DocumentEvent::SetLanguage(language("CSV")), &config);
        assert_eq!(
            document.table(&config),
            None,
            "既定は設定ファイルの csv.table"
        );
        document.handle(flip.clone(), &config);
        assert_eq!(document.table(&config), Some(Delimiter::Comma));
        document.handle(DocumentEvent::SetLanguage(language("TSV")), &config);
        assert_eq!(document.table(&config), Some(Delimiter::Tab));
        // CSV / TSV でなければ、表にする設定でもテキストで見せる
        document.handle(DocumentEvent::SetLanguage(language("JSON")), &config);
        assert_eq!(document.table(&config), None);
        // 設定ファイルで表にしていても、このタブで切り替えたものを保つ
        config.csv.table = true;
        let mut other = Document::scratch();
        other.handle(DocumentEvent::SetLanguage(language("CSV")), &config);
        assert_eq!(other.table(&config), Some(Delimiter::Comma));
        other.handle(flip, &config);
        assert_eq!(other.table(&config), None);
    }

    #[test]
    fn toggle_laws() {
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
    fn scratch_title_is_first_line() {
        let document = Document::scratch();
        let title = |text: &str| document.title(&Buffer::new(text));
        assert_eq!(title(""), Title::Untitled);
        assert_eq!(
            title("\n  \n  hello world \nnext"),
            Title::Text("hello world".to_string())
        );
        assert_eq!(
            title(&"あ".repeat(50)),
            Title::Text(format!("{}…", "あ".repeat(40)))
        );
        assert_eq!(title(&"あ".repeat(40)), Title::Text("あ".repeat(40)));
    }

    /// 空のスクラッチパッドのタイトルだけを訳す。本文の行は同じ文字列でも訳さない
    #[test]
    fn only_the_untitled_title_is_translated() {
        use crate::i18n::Language as Ui;
        let document = Document::scratch();
        assert_eq!(document.title(&Buffer::new("")).to_string(), "Untitled");
        assert_eq!(
            document.title(&Buffer::new("")).render(Ui::Ja),
            crate::i18n::translate(Ui::Ja, "Untitled")
        );
        assert_eq!(
            document.title(&Buffer::new("Untitled")).render(Ui::Ja),
            "Untitled"
        );
    }

    #[test]
    fn toggle_read_only() {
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

    /// 読み取り専用で止めるのは、自分のファイルへの `!` のない書き込みだけ
    #[test]
    fn read_only_blocks_only_unforced_writes_to_its_own_file() {
        use Overwrite::{Forced, Guarded};
        use WriteTarget::{OtherFile, OwnFile};
        let mut document = Document::scratch();
        let cases = [
            (OwnFile, Guarded),
            (OwnFile, Forced),
            (OtherFile, Guarded),
            (OtherFile, Forced),
        ];
        for (target, overwrite) in cases {
            assert_eq!(document.judge_write(target, overwrite), Verdict::Allow);
        }
        document.handle(DocumentEvent::ToggleReadOnly, &config());
        let verdicts = cases.map(|(target, overwrite)| document.judge_write(target, overwrite));
        assert_eq!(
            verdicts,
            [
                Verdict::Block,
                Verdict::Allow,
                Verdict::Allow,
                Verdict::Allow
            ]
        );
    }

    #[test]
    fn read_only_blocks_vim_edits_and_insert_mode() {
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
        assert_eq!(
            document.judge_vim(&[], normal, ModeKind::Replace),
            Verdict::Block
        );
        // `:r` と `:{範囲}!` は、外部コマンドを動かす前に止める
        let read = Command::Insert {
            source: crate::vim::InsertSource::Shell("date".to_string()),
            at: 0,
            newline_before: false,
        };
        let filter = Command::Filter {
            range: 0..1,
            command: "sort".to_string(),
        };
        for command in [read, filter] {
            assert_eq!(
                document.judge_vim(&[command], normal, normal),
                Verdict::Block
            );
        }
        // 移動と、出力を知らせるだけの `:!` は通す
        assert_eq!(
            document.judge_vim(&[Command::MoveCursor(1)], normal, normal),
            Verdict::Allow
        );
        assert_eq!(
            document.judge_vim(&[Command::RunShell("date".to_string())], normal, normal),
            Verdict::Allow
        );
    }

    #[test]
    fn restore_from_saved_metadata() {
        let mut document = from_file(
            "/tmp/a.csv",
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
        assert_eq!(restored.language(), &language("CSV"));
        // 読み込んだときの文字コード・改行コードと、タブごとの表示の切り替えも残る
        assert_eq!(restored.encoding(), TextEncoding::ShiftJis);
        assert_eq!(restored.line_endings().line, LineEnding::Crlf);
        assert_ne!(document.options(), ViewOptions::default());
        assert_eq!(restored.options(), document.options());
    }

    /// 開いたファイルを保存しても、言語は選び直さない（判定し直すのは、スクラッチパッドを初めて保存したときだけ）
    #[test]
    fn saving_a_file_keeps_its_language() {
        let mut document = from_file(
            "/tmp/notes",
            &loaded("plain", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert!(document.language().is_plain());
        let commands = document.handle(
            DocumentEvent::Saved {
                path: PathBuf::from("/tmp/notes.tsv"),
                encoding: TextEncoding::Utf8,
                original_line_endings: None,
                detected: language("TSV"),
            },
            &config(),
        );
        assert!(document.language().is_plain());
        assert_eq!(commands, [DocumentCommand::Persist]);
    }

    /// 読み直すたびに版が上がる（色分けなどの作り直しの合図）
    #[test]
    fn loading_bumps_the_version() {
        let mut document = Document::scratch();
        let before = document.version();
        document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/x.txt"),
                document: loaded("a", TextEncoding::Utf8, LineEnding::Lf),
                language: language("Plain Text"),
            },
            &config(),
        );
        assert_eq!(document.version(), before + 1);
    }

    /// スクラッチパッドの題名は先頭の 400 バイトほどだけから探す
    #[test]
    fn scratch_title_looks_only_near_the_top() {
        let document = Document::scratch();
        let late = format!("{}abc", "\n".repeat(400));
        assert_eq!(document.title(&Buffer::new(late)), Title::Untitled);
        let early = format!("{}abc", "\n".repeat(399));
        assert_eq!(
            document.title(&Buffer::new(early)),
            Title::Text("abc".into())
        );
    }

    #[test]
    fn notices_read_in_english() {
        assert_eq!(
            DocumentNotice::ReadOnly.to_string(),
            "Switched to read-only"
        );
        assert_eq!(
            DocumentNotice::SaveBlocked.to_string(),
            "Cannot save: the tab is read-only"
        );
    }

    #[test]
    fn close_check_conditions() {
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
        let mut file = from_file(
            "/tmp/a.txt",
            &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        );
        assert_eq!(file.close_check(&Buffer::new("x")), CloseCheck::Close);
        file.handle(DocumentEvent::TextChanged, &config());
        assert_eq!(
            file.close_check(&Buffer::new("")),
            CloseCheck::Confirm(Loss::UnsavedChanges)
        );
    }

    /// セッションから戻したタブに、ファイルを読み直して作った混在の記録を渡すと、元の改行のまま保存する
    #[test]
    fn a_restored_document_takes_the_mixed_record_made_from_the_file() {
        let file = from_file("/tmp/a.txt", &decoded("a\r\nb\n"));
        let per_line = SaveLineEndings::PerLine(vec![LineEnding::Crlf, LineEnding::Lf]);
        assert_eq!(file.save_line_endings("a\nb\n"), per_line);
        let original = file.after_save("a\nb\n", &per_line);
        assert!(original.is_some());
        // 戻しただけでは混在の記録がないので、多いほうにそろえて書く
        let mut restored = Document::restore(file.snapshot());
        assert_ne!(restored.save_line_endings("a\nb\n"), per_line);
        restored.set_original_line_endings(original);
        assert_eq!(restored.save_line_endings("a\nb\n"), per_line);
        assert_eq!(
            restored.line_ending_status(),
            LineEndingStatus::Mixed(LineEnding::Crlf)
        );
    }
}
