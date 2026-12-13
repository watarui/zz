//! タブ 1 つ分の文書の付帯情報（場所・文字コード・言語・未保存か・表示の切り替え）の状態機械。
//!
//! テキスト本体はエディタコンポーネントが持つ。ここではテキストの「付帯情報」だけを持ち、
//! テキストは [`TextSource`] で読む。
//!
//! 設計:
//! - `bool` を並べず、意味のある状態を enum にする（[`Location`] `Changes` `Access` [`Override`]）。
//! - 保存していない変更があるか（`Changes`）は、テキストの版（元に戻す履歴の [`Revision`]）で決める: 保存した版に
//!   戻れば（元に戻して保存した時のテキストになれば）、保存していない変更はない。文字コード・改行コードだけを
//!   変えたときは、テキストが同じでも保存していない変更にする。
//! - 表示の切り替え（折り返し・行番号・不可視文字・言語の色付け）は「設定ファイルに従う」「このタブだけ ON / OFF」の 3 つ。
//!   タブの幅は「設定ファイルに従う」か「このタブだけの幅」。
//!   設定ファイルを読み直しても、このタブで切り替えたものは保つ。
//! - 開いたときのテキストが重い（[`LARGE_TEXT_BYTES`] を超える・[`crate::layout::LONG_LINE_BYTES`] を超える行がある）
//!   タブは、このタブで切り替えていなければ折り返さない（[`TextWeight`]）。あとから折り返しを入れるときは、先に知らせる（[`Document::soft_wrap_notice`]）。
//! - ファイルを読んだとき・保存したときのディスクの印（[`DiskStamp`]）を覚え、今の印と比べてほかで書き換えられたかを
//!   決める（[`Document::changed_elsewhere`]。印を取るのは Shell）。保存の前なら書かずに止め
//!   （[`Document::judge_save`]）、タブに戻ったときなら、保存していない変更もやり直せる段もなければ読み直し、
//!   あれば知らせる（[`DocumentEvent::Returned`]）。

use crate::i18n::Message;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use unicode_segmentation::UnicodeSegmentation;

mod disk;
mod weight;

pub use disk::{
    DiskStamp, DiskTicket, FileWork, KnownDisk, NotWritten, ReadTicket, SaveForce, SaveVerdict,
    WriteIf,
};
pub use weight::{HugeLine, LARGE_TEXT_BYTES, LineLength, TextSize, TextWeight};

/// 重いので切ったもの（[`DocumentNotice::LargeText`]。[`Document::opening_notice`] は、どれかが `true` のときだけ
/// 作る）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnedOff {
    /// 折り返し（設定では折り返す）
    pub soft_wrap: bool,
    /// 不可視文字
    pub invisibles: bool,
    /// 言語の色付け（色のある言語で、CSV / TSV の列の色ではない）
    pub highlight: bool,
}

impl TurnedOff {
    /// 切ったものがあるか
    #[must_use]
    pub const fn any(self) -> bool {
        self.soft_wrap || self.invisibles || self.highlight
    }

    /// 知らせの文: 切ったものと、それぞれの戻し方（Vim なら `:set`、使わないならコマンドパレットの項目）。
    /// パレットの項目の名前は、コマンドの表（Shell の `registry`）と合わせる
    const fn message(self, keymap: KeyStyle) -> Message {
        use KeyStyle::{Plain, Vim};
        let text = match (self.soft_wrap, self.invisibles, self.highlight, keymap) {
            // 何も切っていなければ知らせを作らないので、すべてと同じ文にしておく
            (true, true, true, Vim) | (false, false, false, Vim) => crate::text!(
                "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: :set wrap, :set list, :set syntax"
            ),
            (true, true, false, Vim) => crate::text!(
                "Large text: soft wrap and invisibles are off. To turn on: :set wrap, :set list"
            ),
            (true, false, true, Vim) => crate::text!(
                "Large text: soft wrap and syntax highlighting are off. To turn on: :set wrap, :set syntax"
            ),
            (false, true, true, Vim) => crate::text!(
                "Large text: invisibles and syntax highlighting are off. To turn on: :set list, :set syntax"
            ),
            (true, false, false, Vim) => {
                crate::text!("Large text: soft wrap is off. To turn on: :set wrap")
            }
            (false, true, false, Vim) => {
                crate::text!("Large text: invisibles are off. To turn on: :set list")
            }
            (false, false, true, Vim) => {
                crate::text!("Large text: syntax highlighting is off. To turn on: :set syntax")
            }
            (true, true, true, Plain) | (false, false, false, Plain) => crate::text!(
                "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: \"Toggle Soft Wrap\", \"Toggle Invisibles\", \"Toggle Syntax Highlighting\" in the command palette"
            ),
            (true, true, false, Plain) => crate::text!(
                "Large text: soft wrap and invisibles are off. To turn on: \"Toggle Soft Wrap\", \"Toggle Invisibles\" in the command palette"
            ),
            (true, false, true, Plain) => crate::text!(
                "Large text: soft wrap and syntax highlighting are off. To turn on: \"Toggle Soft Wrap\", \"Toggle Syntax Highlighting\" in the command palette"
            ),
            (false, true, true, Plain) => crate::text!(
                "Large text: invisibles and syntax highlighting are off. To turn on: \"Toggle Invisibles\", \"Toggle Syntax Highlighting\" in the command palette"
            ),
            (true, false, false, Plain) => crate::text!(
                "Large text: soft wrap is off. To turn on: \"Toggle Soft Wrap\" in the command palette"
            ),
            (false, true, false, Plain) => crate::text!(
                "Large text: invisibles are off. To turn on: \"Toggle Invisibles\" in the command palette"
            ),
            (false, false, true, Plain) => crate::text!(
                "Large text: syntax highlighting is off. To turn on: \"Toggle Syntax Highlighting\" in the command palette"
            ),
        };
        Message::new(text)
    }
}

use crate::app::records::{FieldMasking, SaveConcerns, save_concerns_with};
use crate::config::{AppConfig, FinalNewline, KeyStyle, TabTitle, TabWidth};
use crate::encoding::{
    CodeWidths, DecodedFile, DefaultLineEndings, KeptCounts, LineEnding, OriginalBytes,
    OriginalLineEndings, SaveBytes, SaveLineEndings, TextEncoding, original_bytes,
};
use crate::git::FileStatus;
use crate::sheet::Delimiter;
use crate::sheet::line_endings::{self, Judged};
use crate::syntax::{Language, Languages};
use crate::text::history::Revision;
use crate::text::{EmptiedNewline, StringText, TextSource, floor_char_boundary, line_end};
use crate::transform::lists::Lists;
use crate::user_text::{UserPath, UserText};
use crate::vim::keymap::{self, Leader};
use crate::vim::{ModeKind, Overwrite, Settings, Toggle, VimOption};

/// 文書の置き場所
#[derive(Clone, PartialEq, Eq)]
pub enum Location {
    /// ファイルに結び付いていない無題のタブ
    Untitled,
    File(PathBuf),
}

/// パスは利用者のパスと同じく伏せる（[`UserPath`] の `Debug`。ふだんはファイルの名前だけ）。付帯情報ごと渡す
/// Event（[`DocumentEvent::Opened`]）のログの行に、フォルダの名前を出さないため
impl std::fmt::Debug for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Untitled => f.write_str("Untitled"),
            Self::File(path) => f
                .debug_tuple("File")
                .field(&UserPath::from(path.clone()))
                .finish(),
        }
    }
}

impl Location {
    /// ファイルの場所（無題のタブなら `None`）
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Untitled => None,
            Self::File(path) => Some(path),
        }
    }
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
/// CSV / TSV は、表で見せるもの（`CSV`）と、列ごとに色を分けたテキストで見せるもの（`CSV (Text View)`）の
/// 2 つを並べる。言語と見せ方をまとめて選べるようにするため。ほかの言語に見せ方の区別はないので、
/// 作れる組み合わせを [`LanguageChoice::all`] と [`LanguageChoice::of`] だけに限る（フィールドは公開しない）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageChoice {
    language: Language,
    layout: BodyLayout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BodyLayout {
    /// 見せ方の区別がない言語
    Plain,
    /// CSV / TSV を表で
    Table,
    /// CSV / TSV を色分けしたテキストで
    Text,
}

impl LanguageChoice {
    /// メニューに並べる順（言語の一覧は Shell が持つので、引数で受け取る）
    #[must_use]
    pub fn all(languages: &Languages) -> Vec<Self> {
        languages
            .all()
            .iter()
            .flat_map(|language| {
                let layouts: &[BodyLayout] = if language.delimiter().is_some() {
                    &[BodyLayout::Table, BodyLayout::Text]
                } else {
                    &[BodyLayout::Plain]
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
            (None, _) => BodyLayout::Plain,
            (Some(_), true) => BodyLayout::Table,
            (Some(_), false) => BodyLayout::Text,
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
            BodyLayout::Plain | BodyLayout::Table => name.to_string(),
            BodyLayout::Text => format!("{name} (Text View)"),
        }
    }
}

/// 付帯情報（[`Document`]）への入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentEvent {
    /// エディタでテキストが変わった。今のテキストの版（元に戻す履歴の版。保存した版に戻れば、保存していない変更はない）
    TextChanged(Revision),
    /// カーソルが動いた（UTF-8 のバイトオフセット）
    CursorMoved(usize),
    /// ファイルを読み込んだ（開いた・文字コードを指定して開き直した・ほかで書き換えられたので読み直した）。
    /// テキストの置き換えを返し、その結果として次に届く [`Self::TextChanged`] は、保存していない変更にしない
    Loaded {
        path: UserPath,
        document: DecodedFile,
        /// ファイルの名前と読んだ中身から Shell が決めた言語（言語の一覧は Shell が持つ）
        language: Language,
        /// ファイルの名前と読む前の中身から Shell が決めた言語。今の言語がこれと違えば（言語のメニューで選んだ）、
        /// 読み直しても今の言語を保つ。同じなら `language` にする（`#!` を書き足されたなど）
        detected_before: Language,
        /// 読む前に取ったディスクの印（取れなければ `None`）
        disk: Option<DiskStamp>,
        /// 何のために読んだか（読んだあとのカーソルと知らせが変わる）
        reading: Reading,
    },
    /// タブに戻った（タブを選んだ・ウインドウにフォーカスが戻った。起動して選んでいるタブを見せたときも）。
    /// `disk` は Shell が取ったディスクの今の印（ファイルがない・取れなければ `None`）。
    ///
    /// 読んだあと（保存したあと）にほかで書き換えられていれば（[`Document::changed_elsewhere`]）、保存していない
    /// 変更がなければ読み直してもらい（[`DocumentEffect::ReadAgain`]。Vim の 'autoread'）、あれば保存の前に止めた
    /// ときと同じ知らせを出す（[`DocumentNotice::ChangedOnDisk`]。Vim の W12）。やり直せる段があれば、読んで中身を
    /// 比べ、同じなら印だけ覚え直し、違えば読み直さずに知らせる（読み直すと、元に戻した変更へやり直しで戻れなく
    /// なる）。同じ書き換え（同じ印）には 1 度だけ応じる（読めなかった・知らせたあとに戻っても繰り返さない）。
    /// ただし知らせたあとで、保存していない変更もやり直せる段もなくなったら、もう 1 度応じて読み直す。読み直しが
    /// 届く前に編集・保存して、届いたものを捨てたときも、もう 1 度応じる。消えたファイルには何もしない
    Returned {
        disk: Option<DiskStamp>,
        /// 元に戻す履歴にやり直せる段があるか（履歴は Shell が持つ）
        can_redo: bool,
    },
    /// ファイルに保存した
    Saved {
        path: UserPath,
        /// 保存したテキストの版
        revision: Revision,
        encoding: TextEncoding,
        /// 保存した内容の改行の記録（[`Document::after_save`]。既定だけで同じに書けるなら `None`）
        original_line_endings: Option<OriginalLineEndings>,
        /// 保存した内容の符号の記録（[`Document::after_save_bytes`]。標準の書き方だけで書いたなら `None`）
        original_bytes: Option<OriginalBytes>,
        /// 保存先のパスから Shell が判定した言語。
        /// 無題のタブを保存して、言語がプレーンテキストのときと、機微な言語のとき（今の言語によらず替える。
        /// [`Language::overridden_by_sensitive`]）だけ使う
        detected: Language,
        /// 書いたあとに取ったディスクの印（取れなければ `None`）
        disk: Option<DiskStamp>,
    },
    SetLanguage(Language),
    /// 言語の定義ファイルを読み直した: 今の言語と同じ名前の、新しい定義（Shell が一覧から引いたもの）。
    /// 機微か（[`Document::is_sensitive`]）が変わったときは、書き出しも頼む
    DefinitionReloaded(Language),
    /// 言語の定義ファイルを読み直したあと、ファイルのパスから引き直した言語（Shell が今の一覧で判定したもの）。
    /// 機微な言語なら、今の言語によらず替え、書き出しも頼む（[`Language::overridden_by_sensitive`]。定義を読めない
    /// 間に開いたタブも機微にする）。機微でない言語なら何もしない
    Redetected(Language),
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
    /// CSV / TSV の見出しにする行（0 始まり）。`None` は見出しなし（どの行も本文として並べ替え・絞り込む）
    SetHeaderRow(Option<usize>),
    /// CSV / TSV の表で、左から何列を固定するか（横にスクロールしても残す。0 は固定しない）
    FreezeColumns(usize),
    /// ファイルの git の状態を読み始めた（開いたとき・保存したとき・タブに戻ったとき）。ファイルを開いてから初めてで、
    /// 設定（`files.read_only_tracked`）が ON なら、状態が届くまでテキストを変える編集を止め、上限を待つよう頼む
    /// （[`DocumentEffect::WaitForGit`]）
    GitReading,
    /// ファイルの git の状態を読んだ（`None` はリポジトリの外か、読めなかった）。ファイルを開いてから初めて
    /// 届いたもので、設定（`files.read_only_tracked`）が ON なら、管理されているファイルを読み取り専用にする
    GitRead(Option<FileStatus>),
    /// git の状態を待つ上限を過ぎた（[`DocumentEffect::WaitForGit`] の `wait` だけ待って、Shell が渡す）。まだ
    /// 届いていなければ編集を通す（あとで届いて管理されていれば、それでも読み取り専用にする）
    GitWaitOver,
    /// 利用者が頼んで、このタブのファイルを裏で読み始めた（`:e!`・読み直す・文字コードを指定して開き直す）。読み終える
    /// （[`Self::Loaded`]・[`Self::ReadFailed`]）まで、テキストを変える編集と保存を止め、タブに戻ったときの確かめも
    /// しない。前に頼んだ読み込み（[`Document::read_ticket`]）と、裏で尋ねているディスクの印・読み直しの結果は古くなる
    ReadStarted,
    /// 読み込み中のタブ（仮の画面）で、開く・戻すための読み込みを裏で始めた。読み終えたら、同じ画面に読んだ中身を
    /// 入れる（[`Self::Opened`]）。それまでは [`Self::ReadStarted`] と同じくテキストを変える編集と保存を止め、
    /// 読み直しも止める（[`Document::reread_blocked`]。読み直しが読めないと、空の中身のまま保存できてしまう）。
    /// 今の言語を、仮の画面を作ったときの言語として覚える（読み込み中に選び直したかを、読み終えたときに見る）
    OpeningStarted,
    /// 読み込み中のタブ（仮の画面）で、開く・戻すための読み込みを読み終えた。画面は作り直さず、同じ画面に読んだ中身を
    /// 入れる（[`DocumentEffect::Populate`]）。`document` は読んだもので作った付帯情報（ファイルなら
    /// [`Document::from_file`]、戻したタブならセッションから戻したもの）、`text` は読んだ中身、`cursor` は入れたあとの
    /// カーソル（Shell が決めた `text` の中のバイトオフセット）。付帯情報は、読んだものから決まるものを `document` から、
    /// 読み込み中に利用者が変えられるものを今のものから取る（`Document::opened`）。読み込み中のタブでなければ
    /// 何もしない
    Opened {
        document: Box<Document>,
        text: UserText<Arc<str>>,
        cursor: usize,
    },
    /// 頼んで読み始めたファイルを読めなかった（知らせるのは Shell）
    ReadFailed,
    /// このタブの保存で、裏で書き始めた（名前を付けて保存も）。書き終える（[`Self::Saved`]・[`Self::WriteFailed`]）まで
    /// 保存済みにせず、タブに戻ったときの確かめもしない（自分の書き込みで印が変わっていく）。保存の依頼は、書き終えて
    /// から受け直す（[`SaveVerdict::AfterWriting`]）。裏で尋ねているディスクの印・読み直しの結果は古くなる。
    /// 書くテキストの版を添える（変化の知らせより先に届くことがある。マクロの `x:w`）
    WriteStarted(Revision),
    /// 書けなかった（知らせるのは Shell）。`disk` は、このタブのファイルに書こうとして書けなかったあとに Shell が
    /// 取った、ディスクの今の印（ファイルがない・取れない・ほかのファイルに書こうとしたなら `None`）。書く直前に
    /// ほかで書き換えられていないことは確かめたので、そのあとの変化は自分の書きかけとみなして、この印を覚え直す
    /// （その場で書く保存が途中で失敗してファイルが変わっても、次の保存は止めずに書き直す）
    WriteFailed {
        disk: Option<DiskStamp>,
    },
}

/// 設定の `files.read_only_tracked` が ON のとき、開いたファイルの git の状態が届くまで、テキストを変える編集を
/// 止めておく上限。過ぎても届かなければ編集を通す（git の応答が遅いリポジトリで、打てない時間を長くしない）
pub const GIT_WAIT_LIMIT: Duration = Duration::from_secs(2);

/// 何のためにファイルを読んだか（[`DocumentEvent::Loaded`]）。どれもカーソルは読む前と同じ行と列（`cursor`）に置く
/// （Neovim の `:e!` と 'autoread' と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// 利用者が頼んだ（`:e!`・パレットの「ファイルを読み直す」・文字コードを指定して開き直す）。カーソルの行を画面の
    /// 真ん中に置く（[`DocumentEffect::CenterCursorLine`]。Neovim の `:e!` と同じ）
    Asked { cursor: KeptCursor },
    /// タブに戻ったときに、ほかで書き換えられていたので読み直した（[`DocumentEffect::ReadAgain`]）。画面は動かさず
    /// （Neovim の 'autoread' と同じ）、読み直したと知らせる
    ChangedElsewhere { cursor: KeptCursor },
    /// [`Self::ChangedElsewhere`] と同じく読み直したが、テキストが今のものと同じだった（`touch` で時刻だけ変わった・
    /// 同じ中身を書き直した）。テキストは置き換えず（元に戻す段を増やさず、打っている段も切らない）、印と、
    /// 文字コード・改行コードなどの付帯情報だけを読んだものにする。文字コード・改行コード・符号の記録（同じ字を
    /// どの符号で書いていたか）も同じなら知らせない
    Unchanged,
}

/// 読み直しても保つカーソルの所（[`Reading`]）: 行（0 から）と、行の頭からのバイト数（Neovim と同じく、列は文字
/// でなくバイトで保つ）。`keeping` は、終わりの空の行を行に数えるかと、カーソルを文字の上に置くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptCursor {
    pub line: usize,
    pub byte: usize,
    pub keeping: CursorKeeping,
}

/// 読み直したあとのカーソルの置き方（[`KeptCursor`]）。Vim を使うかとモードで決まる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKeeping {
    /// Vim を使わない: 改行で終わるテキストの終わりの空の行も行に数える
    Plain,
    /// Vim の Normal 以外のモード: 終わりの空の行は行に数えない（Vim と同じ）
    Vim,
    /// Vim の Normal モード: 終わりの空の行は行に数えず、文字の上に置く（行の終わりより後ろに置かない）
    VimOnChar,
}

impl KeptCursor {
    /// `text` の `offset` の所（テキストの外は末尾）
    #[must_use]
    pub fn at<T: TextSource + ?Sized>(text: &T, offset: usize, keeping: CursorKeeping) -> Self {
        let offset = offset.min(text.len());
        let line = text.line_of(offset);
        Self {
            line,
            byte: offset - text.line_start(line),
            keeping,
        }
    }

    /// 読み直した `text` での所: ない行は最後の行に（改行で終わるテキストの終わりの空の行は、Vim を使うなら Vim と
    /// 同じく行に数えない）、行の長さを超える列は行の終わり（文字の上に置くなら最後の文字）に、書記素（結合文字や
    /// 絵文字の並びを含む、見た目の 1 文字）の途中はその頭に丸める
    fn offset_in<T: TextSource + ?Sized>(self, text: &T) -> usize {
        let mut last = text.line_count().saturating_sub(1);
        if last > 0 && text.line_start(last) == text.len() && self.keeping != CursorKeeping::Plain {
            last -= 1;
        }
        let line = self.line.min(last);
        let content = text.line(line);
        let byte = self.byte.min(content.len());
        let heads = content.grapheme_indices(true).map(|(head, _)| head);
        let head = if self.keeping == CursorKeeping::VimOnChar {
            heads.take_while(|&head| head <= byte).last()
        } else {
            heads
                .chain([content.len()])
                .take_while(|&head| head <= byte)
                .last()
        };
        text.line_start(line) + head.unwrap_or(0)
    }
}

/// 付帯情報（[`Document`]）が Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentEffect {
    /// 折り返しを、続く置き換え（[`Self::Reload`]）より先に切る。読み直して折り返さなくなるとき（大きいテキストを
    /// 読んだ・言語が変わって従う設定が変わった）だけ、`Reload` の前に返す。
    ///
    /// エディタコンポーネントは、折り返したまま全文を置き換えると、新しい全文をその場で折り返す（大きいテキストでは
    /// 画面が止まる）。読み直して折り返すようになるときは、Shell が置き換えたあとで入れる
    TurnOffSoftWrap,
    /// ファイルを読み直した中身でテキスト全体を置き換える（利用者の編集ではないので、読み取り専用のタブでも通す）
    Reload {
        text: UserText,
    },
    /// 読み込み中のタブ（仮の画面）に、読んだ中身を入れる（[`DocumentEvent::Opened`]。利用者の編集ではないので、
    /// 読み取り専用のタブでも通す）。開くのは編集ではないので、元に戻す履歴は入れた中身から始め（空の中身へは
    /// 戻れない）、テキストの変化として付帯情報には知らせない（入れた中身が最初の版）
    Populate {
        text: UserText<Arc<str>>,
    },
    MoveCursor(usize),
    /// カーソルの行を画面の真ん中に置く（`zz` と同じ。利用者が頼んだ読み直しのあと: [`Reading::Asked`]）
    CenterCursorLine,
    /// ほかで書き換えられたファイルを、今の文字コードで読み直す（[`DocumentEvent::Returned`] で、保存していない
    /// 変更がないとき。やり直せる段があれば、中身が違っても置き換えずに知らせる）。読めたら
    /// [`DocumentEvent::Loaded`] を [`Reading::ChangedElsewhere`]（テキストが今のものと同じなら
    /// [`Reading::Unchanged`]）で渡す。読めなければ Shell が知らせる。`disk` は
    /// 読む前の印（`Returned` で受け取ったもの。取り直さない）。読んだものが届いたら、当てる前に `ticket` が今の
    /// ものか（[`Document::is_current`]）を尋ね、古ければ捨てる
    ReadAgain {
        disk: DiskStamp,
        ticket: DiskTicket,
    },
    /// シンタックスハイライトをやり直す（間引くのは Shell）。読み直して色付けをやめるとき（大きいテキストを読んだ）
    /// だけ、[`Self::Reload`] の前に返す（色を付けたまま置き換えると、エディタコンポーネントは新しい全文を解析する）。
    /// ほかの読み直しでは `Reload` のあと
    Highlight,
    /// セッション（タブの並びと無題のタブ）を書き出す（persist。間引くのは Shell）
    Persist,
    Notify(DocumentNotice),
    /// `wait` だけ待ってから [`DocumentEvent::GitWaitOver`] を渡す（git の状態が届くまで編集を止めている間の上限。
    /// [`GIT_WAIT_LIMIT`]）
    WaitForGit {
        wait: Duration,
    },
}

/// ステータスバーに出す知らせ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentNotice {
    ReadOnly,
    Editable,
    /// 読み取り専用のタブを編集しようとした
    EditBlocked,
    /// プレビューで見せている間に編集しようとした
    PreviewBlocksEdit,
    /// 開いたファイルの git の状態が届く前に編集しようとした（設定の `files.read_only_tracked`。届くまで止める）
    CheckingGit,
    /// 読み取り専用のタブのファイルに書こうとした（保存・`:w`）
    SaveBlocked,
    /// `:sav 名前` の名前に、もう何かある（今のファイルでない）ので、`!` なしでは書かなかった（Neovim の E13）
    FileExists,
    /// `:x` `ZZ`（保存していない変更なし）で、読んだ・保存したことのあるファイルがほかで消えていたので、作り直さずに
    /// 閉じた（Neovim の E211 と同じ考え）。ファイルの名前は出さない（閉じたあとの、ほかのタブに出る）
    ClosedFileGone,
    /// ファイルが機微な定義に当たるタブで、ほかの言語を選んだ（替えなかった。[`DocumentEvent::Choose`]）
    SensitiveLanguageKept,
    /// git で管理されているファイルなので、読み取り専用にした（設定の `files.read_only_tracked`）
    TrackedReadOnly,
    /// 大きいテキストに折り返しを入れるので、しばらく画面が止まる（[`Document::soft_wrap_notice`]）
    SlowSoftWrap,
    /// このタブのファイルが、読んだあと（保存したあと）にほかで書き換えられていた。保存の前なら書かずに止めた
    /// （[`Document::judge_save`]）。タブに戻ったときなら、保存していない変更かやり直せる段があるので読み直さなかった
    /// （[`DocumentEvent::Returned`]）。文には上書きと読み直しのやり方を添える。キーの流儀で書き方を変える
    /// （Vim なら `:w!` `:e!`、Vim を使わないならコマンドパレットの項目）
    ChangedOnDisk(KeyStyle),
    /// タブに戻ったときに、ほかで書き換えられていたので読み直した（保存していない変更はなかった）
    Reloaded,
    /// 開いた（読み直して重くなった）テキストが大きいので、折り返し・不可視文字・色付けのうち [`TurnedOff`] を
    /// 切った（[`Document::opening_notice`]）。文には切ったものの戻し方を添える。キーの流儀で書き方を変える
    /// （Vim なら `:set`、Vim を使わないならコマンドパレットの項目）
    LargeText(TurnedOff, KeyStyle),
    /// 開いた（読み直して重くなった）テキストに長い行があり、折り返していない。折り返しの戻し方を添える（書き方は
    /// [`Self::LargeText`] と同じくキーの流儀で変える）
    LongLine(KeyStyle),
    /// 項目の伏せ字を切り替えようとしたが、このタブの言語の定義に伏せる項目がない
    NoMaskedFields,
    /// 利用者が頼んだ読み込みの途中に、編集・保存しようとした（読み終えるまで止める）
    FileLoading,
    /// 書いている途中に、名前を付けて保存しようとした（書き終えるまで止める。このタブのファイルへの保存は、書き終えて
    /// から受け直す）
    FileSaving,
}

impl DocumentNotice {
    /// エラーか（色を変えて出す）。止めた・断ったものがエラー
    #[must_use]
    pub const fn is_error(self) -> bool {
        match self {
            Self::EditBlocked
            | Self::PreviewBlocksEdit
            | Self::CheckingGit
            | Self::SaveBlocked
            | Self::FileExists
            | Self::SensitiveLanguageKept
            | Self::FileLoading
            | Self::FileSaving
            | Self::ChangedOnDisk(_) => true,
            Self::ReadOnly
            | Self::Editable
            | Self::TrackedReadOnly
            | Self::SlowSoftWrap
            | Self::Reloaded
            | Self::ClosedFileGone
            | Self::LargeText(..)
            | Self::LongLine(..)
            | Self::NoMaskedFields => false,
        }
    }

    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub const fn message(self) -> Message {
        match self {
            Self::ReadOnly => Message::new("Switched to read-only"),
            Self::Editable => Message::new("Switched to editable"),
            Self::EditBlocked => Message::new("Cannot edit: the tab is read-only"),
            Self::PreviewBlocksEdit => Message::new("The preview does not change the text"),
            Self::CheckingGit => Message::new("Checking the git status"),
            Self::SaveBlocked => Message::new("Cannot save: the tab is read-only"),
            Self::FileExists => Message::new("E13: File exists (add ! to override)"),
            Self::ClosedFileGone => {
                Message::new("Closed without writing: the file was deleted elsewhere")
            }
            Self::SensitiveLanguageKept => {
                Message::new("Cannot change the language: the file matches a sensitive definition")
            }
            Self::TrackedReadOnly => Message::new("Opened read-only: the file is tracked by git"),
            Self::SlowSoftWrap => Message::new("Large text: wrapping lines may take a while"),
            // パレットの項目の名前は、コマンドの表（Shell の `registry`）と合わせる
            Self::ChangedOnDisk(KeyStyle::Vim) => Message::new(
                "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!",
            ),
            Self::ChangedOnDisk(KeyStyle::Plain) => Message::new(
                "This file was changed elsewhere after it was opened. To overwrite: \"Save (Overwrite Other Changes)\", to reload: \"Reload File\" in the command palette",
            ),
            Self::Reloaded => Message::new("Reloaded: the file was changed elsewhere"),
            Self::LargeText(off, keymap) => off.message(keymap),
            Self::LongLine(KeyStyle::Vim) => {
                Message::new("Long lines: soft wrap is off. To wrap: :set wrap")
            }
            Self::LongLine(KeyStyle::Plain) => Message::new(
                "Long lines: soft wrap is off. To wrap: \"Toggle Soft Wrap\" in the command palette",
            ),
            Self::NoMaskedFields => Message::new("No masked fields in this file"),
            Self::FileLoading => Message::new("The file is still loading"),
            Self::FileSaving => Message::new("The file is still being saved"),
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
/// 空の無題のタブの「Untitled」は画面の言語で見せるので、文字列にせず区別して返す
/// （ファイル名や本文の行は訳さない。同じ文字列の行を訳してしまわないよう、型で分ける）。
/// 無題のタブの最初の行は切り詰めずに持ち、見せる所ごとに 1 度だけ切る（タブバーは幅で末尾を切る:
/// [`Self::tab_title`]。ほかは [`Self::LINE_LIMIT`] 文字で切る: [`Self::render`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabName {
    /// ファイル名
    File(String),
    /// 無題のタブの最初の空でない行（前後の空白を除く。行の頭の 4 KiB まで）
    Line(String),
    /// 空の無題のタブ
    Untitled,
}

/// 空の無題のタブのタイトル（英語。対訳表のキー）
const UNTITLED: &str = crate::text!("Untitled");

/// 無題のタブのタイトル（[`Document::title`]）は、テキストの先頭からこのバイト数より前で始まる行だけを見る
/// （大きなテキストを読み切らない）
const TITLE_LOOKS_AT: usize = 400;

impl TabName {
    /// タブバーの外（ウインドウのタイトル・ダイアログ・パレット・保存先の名前の候補）に出す、無題のタブの行の
    /// 長さの上限（書記素クラスタの数）。超える行は、ここで切って `…` を付ける
    pub const LINE_LIMIT: usize = 40;

    /// 見せる文。`Untitled` は `language` に訳し、無題のタブの行は [`Self::LINE_LIMIT`] 文字で切る
    #[must_use]
    pub fn render(self, language: crate::i18n::UiLanguage) -> String {
        match self {
            Self::File(name) => name,
            Self::Line(line) => limited(&line).into_owned(),
            Self::Untitled => crate::i18n::translate(language, UNTITLED).to_string(),
        }
    }

    /// タブバーに出す名前（切り詰める前）。無題のタブの行は切らずに渡し、タブバーが幅で末尾を 1 度だけ切る
    #[must_use]
    pub fn tab_title(&self, language: crate::i18n::UiLanguage) -> TabTitle<'_> {
        match self {
            Self::File(name) => TabTitle::Name(name),
            Self::Line(line) => TabTitle::Line(line),
            Self::Untitled => TabTitle::Name(crate::i18n::translate(language, UNTITLED)),
        }
    }
}

/// 無題のタブの行を [`TabName::LINE_LIMIT`] 文字に切る（超えたら `…` を付ける）
fn limited(line: &str) -> Cow<'_, str> {
    let mut graphemes = line.grapheme_indices(true);
    match graphemes.nth(TabName::LINE_LIMIT) {
        Some((at, _)) => Cow::Owned(format!("{}…", line.get(..at).unwrap_or(line))),
        None => Cow::Borrowed(line),
    }
}

/// 英語の文
impl std::fmt::Display for TabName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(name) => f.write_str(name),
            Self::Line(line) => f.write_str(&limited(line)),
            Self::Untitled => f.write_str(UNTITLED),
        }
    }
}

/// 操作を通すか（読み取り専用のタブとプレビューの間の Vim の操作・編集、読み取り専用のタブの書き込み）。
/// 自分のファイルへの保存は [`SaveVerdict`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// 通さない。編集なら、Shell は（Vim の操作なら Vim の状態を操作の前に戻して）[`Document::blocked_edit_notice`] を知らせる
    Block,
}

/// ファイルに書く先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteTarget {
    /// このタブのファイル（別の名前で指していても同じファイルなら）。保存・`:w`・`:wa`
    OwnFile,
    /// 別のファイル（名前を付けて保存・`:sav`）。無題のタブの保存も
    OtherFile,
}

/// 表示の切り替え
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewOptions {
    pub soft_wrap: Override,
    pub line_numbers: Override,
    pub invisibles: Override,
    /// CSV / TSV を表で見せる
    pub table: Override,
    /// Markdown をプレビューで見せる（既定は見せない）
    pub preview: Override,
    /// このタブだけのタブの幅。`None` なら設定ファイルの `editor.tab_width`
    pub tab_width: Option<TabWidth>,
    /// 言語の色付け（`:set syntax`・メニュー・パレット。選んでいなければ、開いたときのテキストの重さで決める）
    pub highlight: Override,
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
    pub line_endings: DefaultLineEndings,
    /// セルの中の改行を見分ける区切り文字（読み込んだときの言語のもの。あとで言語を変えても変わらない）
    pub cell_delimiter: Option<Delimiter>,
    /// 混在の記録を持っていたか（記録そのものは残さない。戻すときにファイルを読んで作り直す）
    pub mixed_line_endings: bool,
    pub language: Language,
    pub changes: Changes,
    pub access: Access,
    pub options: ViewOptions,
    pub header_row: Option<usize>,
    /// 読んだとき・保存したときのディスクの印か、新しいファイルとして開いたこと（[`Document::disk`]）。保存して
    /// いない変更を残したタブは、次に起動したときもこれと比べ、閉じている間にほかで書き換えられた（新しいファイルなら
    /// 作られた）ことに気づく。ファイルを読み直して戻すタブは、Shell が読む前に取った印に置き換えてから戻す
    pub disk: KnownDisk,
    /// 表で左から固定する列の数（0 は固定しない）
    pub frozen_columns: usize,
}

impl Snapshot {
    /// 戻すと機微なタブになるか（[`Document::is_sensitive`] と同じ答え）。まだ画面を作っていないタブに、文書を
    /// 作らずに答える（タブが替わるたび・打つたびに尋ねられるので、付帯情報を写さない）
    #[must_use]
    pub fn is_sensitive(&self) -> bool {
        self.language.is_sensitive()
    }
}

/// ステータスバーに出す改行コードの状態
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEndingStatus {
    /// そろっている
    Uniform(LineEnding),
    /// CSV / TSV で、行の区切りとセルの中が違う
    Split(DefaultLineEndings),
    /// 混在の記録がある（行の区切りの既定）
    Mixed(LineEnding),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    location: Location,
    encoding: TextEncoding,
    /// 新しく増えた改行の既定
    line_endings: DefaultLineEndings,
    /// セルの中の改行を見分ける区切り文字。読み込んだときの言語のもので、あとで言語を変えても判定し直さない
    cell_delimiter: Option<Delimiter>,
    /// 混在したファイルを読んだときの改行の記録（既定だけで元どおりに書けるファイルにはない）
    original_line_endings: Option<OriginalLineEndings>,
    /// 読んだとき・保存したときの符号の記録（標準の書き方で元どおりに書けるファイルにはない）。保存の文字コードを
    /// 変えても捨てない（記録の文字コードで書くときだけ使う）。セッションには残さない
    original_bytes: Option<OriginalBytes>,
    language: Language,
    /// ファイルが機微な定義に当たったか（開いた・読み直したときに決めた言語、保存したときと定義を読み直したときに
    /// Shell が決めた言語が機微か: [`DocumentEvent::Redetected`]）。1 度当たれば下げない（機微でない名前で保存し
    /// 直しても、タブは機微のままなので、守りも残す）。当たったタブは、今の言語が機微な間、言語を選び直しても
    /// 替えない（[`Self::language_is_kept`]。定義から `sensitive` を外すと外れる）。無題のタブと、戻したばかりの
    /// タブ（Shell が引き直すまで）は `false`
    detected_sensitive: bool,
    /// 今のテキストの版（[`DocumentEvent::TextChanged`] で受け取る）
    revision: Revision,
    /// ファイル（無題のタブなら作ったとき）と同じテキストの版。分からなければ（保存していない変更を残して
    /// 戻したタブ）`None`。今の版がこれと同じなら、テキストに保存していない変更はない
    saved: Option<Revision>,
    /// 保存したあとに文字コード・改行コードを変えたか（テキストは同じでも、保存し直す必要がある）
    format_changed: bool,
    access: Access,
    options: ViewOptions,
    /// 開いたときのテキストの重さ（読むたびに決め直す。編集では変えない）
    weight: TextWeight,
    /// テキストが変わるたびに増える（作り終えた結果が古くないかの判定に使う）
    generation: u64,
    /// 保存した回数（裏でディスクに尋ねた結果が古いかの判定に使う: [`DiskTicket`]）
    saves: u64,
    /// ほかで書き換えられたファイルの読み直しを頼んだ回数（同じく [`DiskTicket`]）
    reads: u64,
    /// CSV / TSV の見出しにする行（0 始まり）。`None` は見出しなし
    header_row: Option<usize>,
    /// CSV / TSV の表で左から固定する列の数（0 は固定しない。表の列より多くてもよい。描くときに表の列までにする）
    frozen_columns: usize,
    /// 次に届くテキストの変化が何によるものか
    next_change: ChangeSource,
    /// git で管理されているかを確かめて、読み取り専用にするか決めるのを待っているか
    tracked_check: TrackedCheck,
    /// ファイルを読んだとき・保存したときのディスクの印か、開いたときにファイルがなかった（新しいファイル）こと。
    /// 分からなければ（無題のタブ・印を取れなかった）ほかで書き換えられたかを確かめない。セッションから戻したタブは
    /// 残しておいたもの（[`Snapshot::disk`]）
    disk: KnownDisk,
    /// タブに戻ったときに、もう応じたほかの書き換えの印と、どう応じたか。同じ書き換えに何度も応じない
    /// （[`DocumentEvent::Returned`]）が、応じたときから変わったら応じ直す（[`Answer`]）。読んだ・保存したら忘れる
    noticed: Option<(DiskStamp, Answer)>,
    /// 改行で終わっていたテキストを空にしてから入れ直したか（保存で終わりの改行を戻す: [`Self::adds_final_newline`]）
    emptied_newline: EmptiedNewline,
    /// 項目の伏せ字（タブごと。別の言語へ替えたら伏せに戻す: [`Self::replace_language`]。セッションには書かない）
    field_masking: FieldMasking,
    /// 裏のスレッドでしている、このタブのファイルの読み書き
    busy: Busy,
}

/// 裏のスレッドでしている、このタブのファイルの読み書き（[`Document::busy`]。外から見える形は [`FileWork`]）
#[derive(Debug, Clone, PartialEq, Eq)]
enum Busy {
    Idle,
    /// ファイルを読んでいる。`read` は頼んだ読み込みの番号（[`ReadTicket`]）
    Reading {
        read: u64,
        purpose: ReadPurpose,
    },
    /// 保存のために書いている。書き始めたときのテキストの世代と、書くテキストの版と、文字コード・改行コードの既定
    /// （書いている間に編集した・変えたなら、書き終えても今の版・今の文字コードを保ち、保存していない変更を残す。
    /// 編集したかは [`Document::edited_while_writing`]）
    Writing {
        generation: u64,
        revision: Revision,
        encoding: TextEncoding,
        line_endings: DefaultLineEndings,
    },
}

/// 何のためにファイルを読んでいるか（[`Busy::Reading`]）
#[derive(Debug, Clone, PartialEq, Eq)]
enum ReadPurpose {
    /// 読み込み中のタブ（仮の画面）で、開く・戻すために読んでいる（[`DocumentEvent::OpeningStarted`]）。`language` は
    /// 読み始めたときの言語（仮の画面を作ったときの言語。[`Document::language_after_opening`]）
    Opening { language: Language },
    /// 利用者が頼んで読み直している（[`DocumentEvent::ReadStarted`]）
    Rereading,
}

/// タブに戻ったときに、ほかの書き換えにどう応じたか（[`Document::noticed`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// 保存していない変更かやり直せる段があるので知らせた。どちらもなくなったら（元に戻した・やり直しを使い切った）
    /// 応じ直して読み直す
    Told,
    /// 読み直してもらった（頼んだときの世代）。世代が変わったら（読み直しが届く前に編集した・保存した）、届いた
    /// 読み直しは捨てられるので、応じ直す。読めなかったときは世代が変わらないので、同じ書き換えに繰り返さない
    ReadAgain(DiskTicket),
    /// やり直せる段があるので、読んで中身を比べてもらった（頼んだときの世代。世代の扱いは [`Self::ReadAgain`] と
    /// 同じ）。同じなら印だけ覚え直し、違えば読み直さずに知らせる（[`Self::Told`] になる）
    Compare(DiskTicket),
}

/// 開いたファイルが git で管理されているかを確かめて、読み取り専用にするか（設定の `files.read_only_tracked`）。
///
/// git は裏で動かす。設定が ON なら、読み始めてから結果が届くまで、テキストを変える編集を止める（上限は
/// [`GIT_WAIT_LIMIT`]。git が失敗した・リポジトリの外なら、届いたときに止めるのをやめる）。上限を過ぎてから
/// 届くまでに打った文字は残し、管理されていればそれでも読み取り専用にする（保存していない変更は、読み取り専用を
/// 解けば保存できる）。届く前に利用者が読み取り専用を切り替えたら、それに従う
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackedCheck {
    /// ファイルを開いて、まだ git の状態を読み始めていない
    Opened,
    /// 設定が ON なので、git の状態が届くまでテキストを変える編集を止めている
    Holding,
    /// git の状態が届くのを待っているが、編集は通す（読み始めたときに設定が OFF だった・上限を過ぎた）
    Waiting,
    /// 決めた・決めない（届いた・利用者が切り替えた・ファイルを開いたのではない）
    Done,
}

/// テキストの変化が何によるものか。
///
/// エディタコンポーネントは、利用者の編集でも Shell の置き換えでも同じ知らせ（[`DocumentEvent::TextChanged`]）を
/// 出すので、変化の知らせだけでは読み直しかどうかが分からない。読み直しの置き換え（[`DocumentEffect::Reload`]）を
/// 頼んだら、次に届く変化はその結果（ファイルと同じテキストの版）なので、ここに覚えておく
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeSource {
    /// ふつうの編集
    Edit,
    /// ファイルの読み直し。中身はファイルと同じなので、保存していない変更にしない
    Reload,
}

impl Default for Document {
    fn default() -> Self {
        Self::untitled()
    }
}

/// 付帯情報の 1 つ（`slot`）を `value` にする。変わったときだけ残してもらう（同じ値なら何も頼まない）
fn persist_change<T: PartialEq>(slot: &mut T, value: T) -> Vec<DocumentEffect> {
    if *slot == value {
        return Vec::new();
    }
    *slot = value;
    vec![DocumentEffect::Persist]
}

impl Document {
    /// 空の無題のタブ
    #[must_use]
    pub fn untitled() -> Self {
        Self {
            location: Location::Untitled,
            encoding: TextEncoding::Utf8,
            line_endings: DefaultLineEndings::uniform(LineEnding::Lf),
            cell_delimiter: None,
            original_line_endings: None,
            original_bytes: None,
            language: Language::default(),
            detected_sensitive: false,
            revision: Revision::default(),
            saved: Some(Revision::default()),
            format_changed: false,
            access: Access::Editable,
            options: ViewOptions::default(),
            weight: TextWeight::default(),
            generation: 0,
            saves: 0,
            reads: 0,
            header_row: Some(0),
            frozen_columns: 0,
            next_change: ChangeSource::Edit,
            tracked_check: TrackedCheck::Done,
            disk: KnownDisk::Unknown,
            noticed: None,
            emptied_newline: EmptiedNewline::default(),
            field_masking: FieldMasking::default(),
            busy: Busy::Idle,
        }
    }

    /// 差分の一覧（読み取り専用の無題のタブ）。折り返すかは作るときに決める（差分ビューアが、並べ方と
    /// 選んだものと一覧の大きさから決めた値。設定を読み直しても、このタブとして選んだものと同じく変えない）。
    /// `text` は一覧のテキストで、重さ（[`TextWeight`]）を決める。
    ///
    /// 作ったあとで決めると、エディタコンポーネントは最初に配置する前に折り返しを入れられ、幅 0 で全文を折り返す
    #[must_use]
    pub fn diff_listing(soft_wrap: bool, text: &str) -> Self {
        let soft_wrap = if soft_wrap {
            Override::On
        } else {
            Override::Off
        };
        Self {
            access: Access::ReadOnly,
            options: ViewOptions {
                soft_wrap,
                ..ViewOptions::default()
            },
            weight: TextWeight::of(text),
            ..Self::untitled()
        }
    }

    /// zz が作った中身（キーの台帳）を見せる、読むだけの無題のタブ。作ったときから読み取り専用なので、
    /// 切り替えの知らせは出さない
    #[must_use]
    pub fn disposable(language: Language) -> Self {
        Self {
            language,
            access: Access::ReadOnly,
            ..Self::untitled()
        }
    }

    /// 保存しておいた付帯情報と、戻したタブのテキスト（ファイルを読み直したもの・セッションに残したもの）から
    /// 戻す。テキストの重さは、ここで決め直す（[`TextWeight`]）。混在の記録と符号の記録はない（ファイルを読んで
    /// 作り直したら [`Self::set_original_line_endings`]・[`Self::set_original_bytes`] で渡す）。ディスクの印は、
    /// 残しておいたもの（[`Snapshot::disk`]）
    #[must_use]
    pub fn restore(snapshot: Snapshot, text: &str) -> Self {
        Self {
            location: snapshot.location,
            encoding: snapshot.encoding,
            line_endings: snapshot.line_endings,
            cell_delimiter: snapshot.cell_delimiter,
            language: snapshot.language,
            detected_sensitive: false,
            // 戻したタブのテキストは、新しい履歴の最初の版
            saved: match snapshot.changes {
                Changes::Saved => Some(Revision::default()),
                Changes::Unsaved => None,
            },
            access: snapshot.access,
            options: snapshot.options,
            weight: TextWeight::of(text),
            header_row: snapshot.header_row,
            disk: snapshot.disk,
            frozen_columns: snapshot.frozen_columns,
            ..Self::untitled()
        }
    }

    /// 保存しておく付帯情報
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            location: self.location.clone(),
            encoding: self.encoding,
            line_endings: self.line_endings,
            cell_delimiter: self.cell_delimiter,
            mixed_line_endings: self.original_line_endings.is_some(),
            language: self.language.clone(),
            changes: self.changes(),
            access: self.access,
            options: self.options,
            header_row: self.header_row,
            disk: self.disk,
            frozen_columns: self.frozen_columns,
        }
    }

    /// ファイルから読み込んだ文書の付帯情報。`language` は、パスと中身から Shell が判定した言語、`disk` は読む前に
    /// 取ったディスクの印（新しいファイルとして開いたなら [`KnownDisk::Absent`] で、`document` は空の中身）。
    /// git の状態（[`DocumentEvent::GitRead`]）が届いたら、設定に従って読み取り専用にするかを決める
    #[must_use]
    pub fn from_file(
        path: PathBuf,
        document: &DecodedFile,
        language: Language,
        disk: KnownDisk,
    ) -> Self {
        let mut opened = Self {
            tracked_check: TrackedCheck::Opened,
            detected_sensitive: language.is_sensitive(),
            ..Self::untitled()
        };
        opened.set_file(path, document, language, disk);
        opened
    }

    /// 読んだファイルから決まる付帯情報（場所・言語・文字コード・改行コード・区切り文字・符号の記録・ディスクの印・
    /// テキストの重さ）を、そのファイルのものにする（開いたとき・読み直したとき）
    fn set_file(
        &mut self,
        path: PathBuf,
        document: &DecodedFile,
        language: Language,
        disk: KnownDisk,
    ) {
        let cell_delimiter = language.delimiter();
        let Judged { defaults, original } =
            line_endings::judge(&document.text, &document.line_endings, cell_delimiter);
        self.location = Location::File(path);
        self.replace_language(language);
        self.encoding = document.encoding;
        self.line_endings = defaults;
        self.cell_delimiter = cell_delimiter;
        self.original_line_endings = original;
        self.original_bytes.clone_from(&document.original_bytes);
        self.disk = disk;
        self.noticed = None;
        self.weight = TextWeight::of(&document.text);
    }

    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }

    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.location.path()
    }

    #[must_use]
    pub fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    /// 新しく増えた改行の既定
    #[must_use]
    pub fn line_endings(&self) -> DefaultLineEndings {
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

    /// 今のテキストを保存するときの改行コード（変わっていない行は読み込んだときの改行コードのまま）。
    /// 読み込んだときの行とは、どんな大きさでも最後まで比べる（打ち切らない）
    #[must_use]
    pub fn save_line_endings(&self, text: &str) -> SaveLineEndings {
        line_endings::for_save(
            text,
            self.cell_delimiter,
            self.line_endings,
            self.original_line_endings.as_ref(),
        )
    }

    /// 保存するとき、テキストの末尾に改行を足して書くか（設定の `files.final_newline`。本文にも、書けたあとで
    /// 足す）。足すのは、空でなく改行で終わらないテキストだけ（空のファイルは空のまま書く。Vim と同じ）。テキストは
    /// 改行を LF にして持つので、足すのは `\n`（書くときに、ほかの新しい行と同じく、ファイルの改行コードにする）。
    /// 利用者の編集でないものを通さない間（読み取り専用のタブを `:w!` で書く・プレビュー）は、足さずにテキストの
    /// まま書く。
    ///
    /// Vim を使うときは、改行で終わっていたテキストを空にしてから入れ直したものに、設定によらず、空にしたことで
    /// 落ちた改行を戻す（[`EmptiedNewline`]。Neovim と同じ。Vim を使わないときは、全部選んで貼ったときと同じく
    /// テキストのまま）。Vim が終わりの空の行を行として数えている（`counts_trailing_line`）なら、その行にも改行を
    /// 付ける（`ggdG` のあとの `ix<CR><Esc>` は `x` と空の行を書く）
    #[must_use]
    pub fn adds_final_newline(
        &self,
        text: &str,
        counts_trailing_line: bool,
        config: &AppConfig,
    ) -> bool {
        if text.is_empty() || self.judge_edit() != Verdict::Allow {
            return false;
        }
        let unterminated = !text.ends_with('\n');
        let restores = config.keymap == KeyStyle::Vim
            && self
                .emptied_newline
                .restores(unterminated || counts_trailing_line);
        match config.files.final_newline {
            FinalNewline::Keep => restores,
            FinalNewline::Add => restores || unterminated,
        }
    }

    /// テキストが変わった（Shell が変化の知らせ [`DocumentEvent::TextChanged`] の前に渡す）: 改行で終わっていた
    /// テキストを空にしたかを追う（[`Self::adds_final_newline`]）
    pub fn note_text<T: TextSource + ?Sized>(&mut self, text: &T) {
        self.emptied_newline.note(text);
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

    /// 今のテキストを保存するときの、バイト列の計画（変えていない行は、読んだとき・保存したときのバイト列のまま。
    /// 書く文字コードは [`Self::encoding`]。記録がない・記録と違う文字コードで書くなら空の計画）。`text` は書く
    /// テキスト（末尾に改行を足すなら、足したもの。[`Self::save_line_endings`] に渡すものと同じ）
    #[must_use]
    pub fn save_bytes(&self, text: &str) -> SaveBytes {
        original_bytes::for_save(text, self.encoding, self.original_bytes.as_ref())
    }

    /// 保存した内容の符号の記録（[`DocumentEvent::Saved`] で渡す）。`written` はいまファイルに書いたバイト列そのまま、
    /// `text` と `saved` は、書いたテキストと、書くときに渡した計画（[`Self::save_bytes`]）。
    ///
    /// 書いたバイト列を渡すので、保存で本文を符号化するのは 1 度きり（記録は「ディスクにあるものそのまま」になる）
    #[must_use]
    pub fn after_save_bytes(
        &self,
        written: &[u8],
        text: &str,
        saved: &SaveBytes,
    ) -> Option<OriginalBytes> {
        original_bytes::after_save(written, text, self.encoding, saved)
    }

    /// セッションから戻したタブに、ファイルを読み直して作った符号の記録を渡す
    pub fn set_original_bytes(&mut self, original: Option<OriginalBytes>) {
        self.original_bytes = original;
    }

    /// 符号の記録の大きさ（記録がなければ `None`）
    #[must_use]
    pub fn kept_bytes(&self) -> Option<KeptCounts> {
        self.original_bytes.as_ref().map(OriginalBytes::counts)
    }

    /// このファイルの符号の表（「この字は、このファイルで書けるか・何バイトか」。[`CodeWidths`]）。
    ///
    /// 固定長のレコードの桁を数える側が使う（表にある外字・補助漢字は「書ける字」で、その符号のバイト数で数える）。
    /// 記録がない・記録と違う文字コードで書くタブは空の表: そのときは保存も記録を使わず、標準の書き方で書くので、
    /// 数え方もそろえる
    #[must_use]
    pub fn code_widths(&self) -> CodeWidths {
        match &self.original_bytes {
            Some(original) if original.encoding() == self.encoding => original.code_widths(),
            _ => CodeWidths::default(),
        }
    }

    /// 覚えているディスクの状態（読んだとき・保存したときの印か、新しいファイルか、分からないか）
    #[must_use]
    pub fn disk(&self) -> KnownDisk {
        self.disk
    }

    /// 新しいファイルとして開いて、まだ保存していない（読み直してもいない）タブか。ステータスバーに新しいファイルと
    /// 出し、保存するときは親のフォルダを作る
    #[must_use]
    pub fn is_new_file(&self) -> bool {
        self.disk == KnownDisk::Absent
    }

    /// 読んだ・保存したことのあるファイル（ディスクの印を持つ）が、今はない（ほかで消された）か。`now` はディスクの
    /// 今の印（なければ `None`）。新しいファイルとして開いて、まだ書いていないタブは数えない
    #[must_use]
    pub fn file_gone(&self, now: Option<DiskStamp>) -> bool {
        matches!(self.disk, KnownDisk::Stamp(_)) && now.is_none()
    }

    #[must_use]
    pub const fn language(&self) -> &Language {
        &self.language
    }

    /// 保存していない変更があるか: テキストが保存した版と違うか、保存したあとに文字コード・改行コードを変えた
    #[must_use]
    pub fn changes(&self) -> Changes {
        if self.saved == Some(self.revision) && !self.format_changed {
            Changes::Saved
        } else {
            Changes::Unsaved
        }
    }

    #[must_use]
    pub fn access(&self) -> Access {
        self.access
    }

    #[must_use]
    pub fn options(&self) -> ViewOptions {
        self.options
    }

    /// 開いたときのテキストの重さ（Shell がログに書く）
    #[must_use]
    pub fn weight(&self) -> TextWeight {
        self.weight
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 裏でディスクに尋ねる（タブに戻ったときに印を取る）のを始めるときの世代。結果が届いたら
    /// [`Self::is_current`] で尋ねる（[`DiskTicket`]）
    #[must_use]
    pub fn disk_ticket(&self) -> DiskTicket {
        DiskTicket {
            generation: self.generation,
            saves: self.saves,
            changes: self.changes(),
            reads: self.reads,
        }
    }

    /// 裏でディスクに尋ねた結果が今のものか（尋ね始めたときの世代 `ticket` から、保存・読み直し・編集・新しい読み直しの
    /// 依頼がなかったか）。古ければ Shell は結果を捨てる（タブに戻ったときの印・[`DocumentEffect::ReadAgain`] の
    /// 読み直し）
    #[must_use]
    pub fn is_current(&self, ticket: DiskTicket) -> bool {
        self.disk_ticket() == ticket
    }

    /// 裏のスレッドでしている、このタブのファイルの読み書き（していなければ `None`。ステータスバーに出す）
    #[must_use]
    pub const fn file_work(&self) -> Option<FileWork> {
        match self.busy {
            Busy::Idle => None,
            Busy::Reading { .. } => Some(FileWork::Reading),
            Busy::Writing { .. } => Some(FileWork::Writing),
        }
    }

    /// 読み込み中のタブ（仮の画面）で、開く読み込みの途中か（読んだものを [`DocumentEvent::Opened`] で入れられる）
    #[must_use]
    pub const fn is_opening(&self) -> bool {
        matches!(
            self.busy,
            Busy::Reading {
                purpose: ReadPurpose::Opening { .. },
                ..
            }
        )
    }

    /// 利用者が頼んで読んでいる読み込みの番号（読んでいなければ `None`）。頼んだときに受け取ったものと違えば、
    /// 読んだものは古いので捨てる（あとでもう 1 度頼んだ）
    #[must_use]
    pub const fn read_ticket(&self) -> Option<ReadTicket> {
        match self.busy {
            Busy::Reading { read, .. } => Some(ReadTicket(read)),
            Busy::Idle | Busy::Writing { .. } => None,
        }
    }

    /// 今は読み直し（`:e!`・読み直す・文字コードを指定して開き直す）を頼めないなら、知らせること。書いている途中
    /// （書き終えてから頼んでもらう）と、読み込み中のタブ（読み直しが読めないと、空の中身のまま保存できてしまう）
    /// では頼めない
    #[must_use]
    pub const fn reread_blocked(&self) -> Option<DocumentNotice> {
        match self.busy {
            Busy::Writing { .. } => Some(DocumentNotice::FileSaving),
            Busy::Reading {
                purpose: ReadPurpose::Opening { .. },
                ..
            } => Some(DocumentNotice::FileLoading),
            Busy::Idle
            | Busy::Reading {
                purpose: ReadPurpose::Rereading,
                ..
            } => None,
        }
    }

    /// CSV / TSV の見出しにする行（0 始まり。ふつうは 1 行目）。`None` は見出しなし
    #[must_use]
    pub fn header_row(&self) -> Option<usize> {
        self.header_row
    }

    /// CSV / TSV の表で左から固定する列の数（0 は固定しない）
    #[must_use]
    pub fn frozen_columns(&self) -> usize {
        self.frozen_columns
    }

    #[must_use]
    pub fn soft_wraps(&self, config: &AppConfig) -> bool {
        self.options
            .soft_wrap
            .resolve(self.default_soft_wrap(config))
    }

    /// 開いたときのテキストが重い（大きい・長い行がある）ので、折り返さずにいるか（設定では折り返すが、このタブで
    /// 切り替えていない）。Shell がログに書く
    #[must_use]
    pub fn soft_wrap_off_for_size(&self, config: &AppConfig) -> bool {
        self.weight
            .turns_off_soft_wrap(self.options.soft_wrap, self.configured_soft_wrap(config))
    }

    /// 折り返しを入れる前に出す知らせ。今のテキストが大きく（`size`。開いたときの重さではない。無題のタブに
    /// 貼って大きくなったときも）、エディタコンポーネントが折り返していない（`wrapped` が `false`）のに、このタブは
    /// 折り返すときだけ返す。
    ///
    /// エディタコンポーネントは、折り返しを入れたその場で全文を折り返し、大きいテキストでは画面が何秒も止まる。
    /// Shell は、この知らせを描いてから折り返しを入れる（止まるわけを先に見せる）。開いたときは、エディタコンポーネント
    /// を作るときに折り返しを渡すので（`wrapped` が初めから今の値）、知らせない
    #[must_use]
    pub fn soft_wrap_notice(
        &self,
        wrapped: bool,
        config: &AppConfig,
        size: TextSize,
    ) -> Option<DocumentNotice> {
        (size == TextSize::Large && !wrapped && self.soft_wraps(config))
            .then_some(DocumentNotice::SlowSoftWrap)
    }

    /// タブで切り替えていないときの折り返し: 設定の値（[`Self::configured_soft_wrap`]）。ただし開いたときの
    /// テキストが重ければ（大きい・長い行がある）折り返さない
    fn default_soft_wrap(&self, config: &AppConfig) -> bool {
        self.weight.soft_wrap(self.configured_soft_wrap(config))
    }

    /// 設定の折り返し: CSV / TSV は `csv.soft_wrap`、ほかは `editor.soft_wrap`
    fn configured_soft_wrap(&self, config: &AppConfig) -> bool {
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
    pub fn shows_invisibles(&self) -> bool {
        self.options
            .invisibles
            .resolve(self.weight.shows_invisibles())
    }

    /// 言語の色を付けるか。付けないなら、Shell はエディタコンポーネントに言語を渡さない（プレーンテキストにする）
    #[must_use]
    pub fn highlights(&self) -> bool {
        self.options.highlight.resolve(self.default_highlight())
    }

    /// 項目の伏せ字（タブの切り替え。伏せる項目のない言語でも持っている）
    #[must_use]
    pub const fn field_masking(&self) -> FieldMasking {
        self.field_masking
    }

    /// 今、項目を伏せて描くか（言語の定義に伏せる項目があり、このタブが伏せているとき）
    #[must_use]
    pub fn masks_fields(&self) -> bool {
        self.field_masking == FieldMasking::Masked && self.has_masked_fields()
    }

    /// 言語の定義に、伏せる項目があるか
    fn has_masked_fields(&self) -> bool {
        self.language
            .records()
            .is_some_and(crate::records::RecordLayout::has_masked_field)
    }

    /// タブで切り替えていないときの色付け: 開いたときのテキストが重ければ付けない（[`TextWeight::highlights`]）。
    /// CSV / TSV の列の色と固定長のレコードの項目の色は、見えている行にだけ付けるので、重くても付ける
    fn default_highlight(&self) -> bool {
        self.language.delimiter().is_some()
            || self.language.records().is_some()
            || self.weight.highlights()
    }

    /// 開いたとき・読み直して重くなったときに出す知らせ: テキストが重いので、このタブで選んでいない機能を切った。
    /// 長い行があって折り返しを切ったなら、長い行の知らせ（大きくもあれば、大きいほうは Shell がログに書く）。
    /// そうでなければ、大きいので切ったもの（[`TurnedOff`]）。挙げるのは本当に切ったものだけ（設定でもともと
    /// 折り返さない・CSV / TSV の列の色・色のないプレーンテキスト・このタブで選び直したものは挙げない）。切ったものが
    /// ない・zz が作った読むだけのタブ（差分の一覧。折り返しは差分のビューアが決める）なら出さない
    #[must_use]
    pub fn opening_notice(&self, config: &AppConfig) -> Option<DocumentNotice> {
        if self.is_disposable() {
            return None;
        }
        let soft_wrap = self.soft_wrap_off_for_size(config);
        if soft_wrap && self.weight.lines() == LineLength::Long {
            return Some(DocumentNotice::LongLine(config.keymap));
        }
        let off = TurnedOff {
            soft_wrap,
            invisibles: self.options.invisibles == Override::FollowConfig
                && !self.weight.shows_invisibles(),
            highlight: self.options.highlight == Override::FollowConfig
                && !self.default_highlight()
                && !self.language.is_plain(),
        };
        off.any()
            .then_some(DocumentNotice::LargeText(off, config.keymap))
    }

    /// タブの幅（エディタのタブの表示と、Vim の `>>` `<<` `:retab` の幅）
    #[must_use]
    pub fn tab_width(&self, config: &AppConfig) -> TabWidth {
        self.options.tab_width.unwrap_or(config.editor.tab_width)
    }

    /// このタブの Vim の設定。字下げの幅は [`Self::tab_width`]（このタブで `:set ts` したならその幅）。リストを
    /// 続けるかは言語で、`o` `O` で続けるかは言語と設定 `vim.open_list_items` で決める。ラベルジャンプ（`gs`）を
    /// 切ったなら、その行を除いた表。`<Leader>` の表 `leader` は、コマンドの名前を引くので呼ぶ側が作る
    #[must_use]
    pub fn vim_settings(&self, config: &AppConfig, leader: Leader) -> Settings {
        let bindings = if config.vim.label_jump {
            keymap::VIM
        } else {
            keymap::without_label_jump()
        };
        Settings {
            escape_sequences: config.vim.escape_sequences.clone(),
            escape_timeout_ms: u64::from(config.vim.escape_timeout_ms),
            shift_width: self.tab_width(config),
            clipboard: config.vim.clipboard,
            bindings,
            leader,
            lists: self.language.lists(),
            open_lists: if config.vim.open_list_items {
                self.language.lists()
            } else {
                Lists::Off
            },
            file_name: self.path().map(|path| path.display().to_string()),
            line_comment: self.language.line_comment().map(str::to_string),
        }
    }

    /// 表で見せるなら、その区切り文字。CSV / TSV でなければ、設定にかかわらずテキストで見せる
    #[must_use]
    pub fn table(&self, config: &AppConfig) -> Option<Delimiter> {
        self.language
            .delimiter()
            .filter(|_| self.options.table.resolve(config.csv.table))
    }

    /// プレビューで見せるか。Markdown でなければ、切り替えにかかわらずテキストで見せる
    #[must_use]
    pub fn previews(&self) -> bool {
        self.language.is_markdown() && self.options.preview.resolve(false)
    }

    /// タブやウィンドウのタイトル。無題のタブは最初の空でない行（切り詰めずに返す: [`TabName`]）。項目を伏せている
    /// 無題のタブは、本文から作らない（[`TabName::Untitled`]。行の頭の項目の値を、タブバー・ダイアログ・パレットに
    /// 出さない）。
    ///
    /// 行は頭の 4 KiB だけを読む（描くたびに呼ぶので、100 MB の 1 行を貼った無題のタブでも行を丸ごと読まない。
    /// 4 KiB の先にしか字がない行は、空白だけの行とみなす）
    #[must_use]
    pub fn title<T: TextSource + ?Sized>(&self, text: &T) -> TabName {
        const READS: usize = 4 * 1024;
        if let Some(name) = self.path().and_then(Path::file_name) {
            return TabName::File(name.to_string_lossy().into_owned());
        }
        if self.masks_fields() {
            return TabName::Untitled;
        }
        let head = |line: usize| {
            let start = text.line_start(line);
            let end = line_end(text, line).min(start.saturating_add(READS));
            text.slice(start..floor_char_boundary(text, end))
        };
        let first = (0..text.line_count())
            .take_while(|&line| text.line_start(line) < TITLE_LOOKS_AT)
            .map(head)
            .find(|line| !line.trim().is_empty());
        let Some(line) = first else {
            return TabName::Untitled;
        };
        TabName::Line(line.trim().to_string())
    }

    /// 保存先を尋ねるときに入れておく名前の候補。ファイルがあればその名前、無題のタブはタイトルに言語の拡張子
    /// （Markdown なら `.md`。拡張子のない言語とプレーンテキストは `.txt`）を付ける。
    /// タイトルの中のパスの区切り（`/` など）は `-` にする: 区切りが残ると、Linux の保存のダイアログは
    /// 名前をフォルダの下のパスとして返し、無いフォルダに書こうとして保存できない（macOS のダイアログは
    /// 名前の中の `/` を `:` にして書くので起きない）。
    ///
    /// 機微なタブは、ファイルの名前もタイトル（本文の 1 行目）も渡さず、決まった名前（`Untitled` に言語の拡張子）に
    /// する。候補はダイアログ（Linux はポータルという別のプロセス）へ渡るため
    #[must_use]
    pub fn suggested_name<T: TextSource + ?Sized>(
        &self,
        text: &T,
        language: crate::i18n::UiLanguage,
    ) -> String {
        let extension = self.language.usual_extension().unwrap_or("txt");
        if self.is_sensitive() {
            return format!("{}.{extension}", TabName::Untitled.render(language));
        }
        if let Some(name) = self.path().and_then(Path::file_name) {
            return name.to_string_lossy().into_owned();
        }
        let title: String = self
            .title(text)
            .render(language)
            .chars()
            .map(|c| if std::path::is_separator(c) { '-' } else { c })
            .collect();
        format!("{title}.{extension}")
    }

    /// `text` の先頭のうち、[`Self::title`] が見る行をすべて含む所まで（行の終わりで切る）。全文を持っているが
    /// 行の索引はまだ作っていないとき（画面を作っていない後回しのタブ）に、先頭だけで同じタイトルを決めるのに使う
    #[must_use]
    pub fn title_head(text: &str) -> &str {
        let from = (TITLE_LOOKS_AT..=text.len().max(TITLE_LOOKS_AT))
            .find(|&at| text.is_char_boundary(at))
            .unwrap_or(text.len())
            .min(text.len());
        let end = text[from..].find('\n').map_or(text.len(), |at| from + at);
        &text[..end]
    }

    pub fn handle(&mut self, event: DocumentEvent, config: &AppConfig) -> Vec<DocumentEffect> {
        use DocumentEffect::{Highlight, Notify, Persist};
        match event {
            DocumentEvent::TextChanged(revision) => {
                self.generation += 1;
                self.revision = revision;
                // 空にした版を元に戻している間は、改行を戻さない（[`EmptiedNewline::revise`]）
                self.emptied_newline.revise(revision);
                // 元に戻して読んだ・保存した版に戻ったら、空にしたことを忘れる（ファイルと同じ中身）
                if self.saved == Some(revision) {
                    self.emptied_newline.forget();
                }
                match std::mem::replace(&mut self.next_change, ChangeSource::Edit) {
                    ChangeSource::Edit => vec![Highlight, Persist],
                    // 読み直した中身はファイルと同じ。読み込んだときに、ハイライトと書き出しは頼んである
                    ChangeSource::Reload => {
                        self.saved = Some(revision);
                        self.emptied_newline.forget();
                        vec![Highlight]
                    }
                }
            }
            // カーソルだけでは書き出さない（未保存のタブの全文を写すことになる）。カーソルの位置はセッションを
            // 書き出すたびに読むので、ほかの変化・終了・ウインドウを閉じるときに一緒に残る
            DocumentEvent::CursorMoved(_) => Vec::new(),
            DocumentEvent::Loaded {
                path,
                document,
                language,
                detected_before,
                disk,
                reading,
            } => {
                self.detected_sensitive |= language.is_sensitive();
                let language = self.language_after_reading(language, &detected_before);
                let _ = self.read_ended();
                self.loaded(path.into_inner(), document, language, disk, reading, config)
            }
            DocumentEvent::Returned { disk, can_redo } => self.returned(disk, can_redo, config),
            DocumentEvent::Saved {
                path,
                revision,
                encoding,
                original_line_endings,
                original_bytes,
                detected,
                disk,
            } => self.saved(
                path.into_inner(),
                revision,
                encoding,
                (original_line_endings, original_bytes),
                detected,
                disk,
            ),
            DocumentEvent::SetLanguage(language) => self.set_language(language),
            DocumentEvent::DefinitionReloaded(language) => self.definition_reloaded(language),
            DocumentEvent::Redetected(detected) => self.redetected(&detected),
            DocumentEvent::Choose(choice) => self.choose(choice),
            DocumentEvent::SetEncoding(encoding) => self.set_encoding(encoding),
            DocumentEvent::SetLineEnding(line_ending) => {
                let uniform = DefaultLineEndings::uniform(line_ending);
                if self.line_endings == uniform && self.original_line_endings.is_none() {
                    return Vec::new();
                }
                self.line_endings = uniform;
                self.original_line_endings = None;
                self.mark_format_changed();
                vec![Persist]
            }
            DocumentEvent::SetOption(option, toggle) => self.set_option(option, toggle, config),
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
                // git の状態が届く前でも、利用者が決めたものに従う
                self.tracked_check = TrackedCheck::Done;
                vec![Notify(notice), Persist]
            }
            DocumentEvent::SetHeaderRow(row) => persist_change(&mut self.header_row, row),
            DocumentEvent::FreezeColumns(count) => persist_change(&mut self.frozen_columns, count),
            DocumentEvent::GitReading => self.git_reading(config),
            DocumentEvent::GitRead(status) => self.git_read(status, config),
            DocumentEvent::GitWaitOver => {
                if self.tracked_check == TrackedCheck::Holding {
                    self.tracked_check = TrackedCheck::Waiting;
                }
                Vec::new()
            }
            DocumentEvent::ReadStarted => self.read_started(ReadPurpose::Rereading),
            DocumentEvent::OpeningStarted => self.opening_started(),
            DocumentEvent::Opened {
                document,
                text,
                cursor,
            } => self.opened(*document, text, cursor, config),
            DocumentEvent::ReadFailed => self.read_ended(),
            DocumentEvent::WriteStarted(revision) => self.write_started(revision),
            DocumentEvent::WriteFailed { disk } => self.write_failed(disk),
        }
    }

    /// 文字コードを選び直した
    fn set_encoding(&mut self, encoding: TextEncoding) -> Vec<DocumentEffect> {
        if encoding == self.encoding {
            return Vec::new();
        }
        // 符号の記録は捨てない（選び間違えて戻したときにも使えるように。使うのは記録の文字コードで書くときだけ）
        self.encoding = encoding;
        self.mark_format_changed();
        vec![DocumentEffect::Persist]
    }

    /// 読み込み中のタブ（仮の画面）で、開く・戻すために読み始めた。今の言語を覚える（読み終えたときに、読み込み中に
    /// 選び直したかを見る）
    fn opening_started(&mut self) -> Vec<DocumentEffect> {
        self.read_started(ReadPurpose::Opening {
            language: self.language.clone(),
        })
    }

    /// 読み始めた: 前に頼んだ読み込みと、裏で尋ねている印・読み直しを古くする。読み直しを頼めない間
    /// （[`Document::reread_blocked`]）なら読み始めない（[`Document::read_ticket`] は変わらない。Shell は頼まない）
    fn read_started(&mut self, purpose: ReadPurpose) -> Vec<DocumentEffect> {
        if self.reread_blocked().is_some() {
            return Vec::new();
        }
        self.reads += 1;
        self.busy = Busy::Reading {
            read: self.reads,
            purpose,
        };
        Vec::new()
    }

    /// 保存で書き始めた: 書き始めたときの世代と文字コード・改行コードを覚え、裏で尋ねている印・読み直しを古くする
    fn write_started(&mut self, revision: Revision) -> Vec<DocumentEffect> {
        self.saves += 1;
        self.busy = Busy::Writing {
            generation: self.generation,
            revision,
            encoding: self.encoding,
            line_endings: self.line_endings,
        };
        Vec::new()
    }

    /// 書けなかった: 保存していない変更のまま、書いていない状態に戻る。`disk`（書けなかったあとのこのタブのファイルの
    /// 印）があれば覚え直す（[`DocumentEvent::WriteFailed`]）。書いている間に止めていたセッションの書き出しを、
    /// 頼み直す（保存していない本文を残す）
    fn write_failed(&mut self, disk: Option<DiskStamp>) -> Vec<DocumentEffect> {
        if !matches!(self.busy, Busy::Writing { .. }) {
            return Vec::new();
        }
        self.busy = Busy::Idle;
        if let Some(stamp) = disk {
            self.disk = KnownDisk::Stamp(stamp);
        }
        vec![DocumentEffect::Persist]
    }

    /// 頼んだ読み込みが終わった（読めた・読めなかった）。書いている途中なら、書き終えるまでそのまま
    fn read_ended(&mut self) -> Vec<DocumentEffect> {
        if matches!(self.busy, Busy::Reading { .. }) {
            self.busy = Busy::Idle;
        }
        Vec::new()
    }

    /// git の状態を読み始めた: ファイルを開いてから初めてなら、設定が ON のときは届くまで編集を止め、上限を待つよう
    /// 頼む。保存・タブに戻るたびにも読み始めるが、2 度目からは何もしない
    fn git_reading(&mut self, config: &AppConfig) -> Vec<DocumentEffect> {
        if self.tracked_check != TrackedCheck::Opened {
            return Vec::new();
        }
        if !config.files.read_only_tracked {
            self.tracked_check = TrackedCheck::Waiting;
            return Vec::new();
        }
        self.tracked_check = TrackedCheck::Holding;
        vec![DocumentEffect::WaitForGit {
            wait: GIT_WAIT_LIMIT,
        }]
    }

    /// git の状態が届いた: ファイルを開いてから初めてなら、設定が ON で管理されているファイル（追加前・無視は
    /// 管理の外）を読み取り専用にする。読み直すたび（保存・タブを選び直す）に届くが、2 度目からは何もしない
    fn git_read(&mut self, status: Option<FileStatus>, config: &AppConfig) -> Vec<DocumentEffect> {
        let waiting = std::mem::replace(&mut self.tracked_check, TrackedCheck::Done);
        let tracked = status.is_some_and(FileStatus::is_tracked);
        // 待っている間は、利用者が読み取り専用を切り替えていないので、読み取り専用ではない
        if waiting == TrackedCheck::Done || !tracked || !config.files.read_only_tracked {
            return Vec::new();
        }
        self.access = Access::ReadOnly;
        vec![
            DocumentEffect::Notify(DocumentNotice::TrackedReadOnly),
            DocumentEffect::Persist,
        ]
    }

    /// ファイルに保存した: 保存先と保存した版を覚える。無題のタブなら保存先から言語も決める。保存先が機微な
    /// 定義に当たれば、無題でなくても・今の言語によらず、その言語にする（機微が勝つ。名前を付けて保存したタブを
    /// セッションと最近開いたファイルに残さない）。セルの区切り文字は、無題のタブのときだけ決める（ファイルの
    /// タブは読み込んだときの言語のもの）。`written` は、書いた内容の改行の記録と符号の記録（次の保存は、いま書いた
    /// ものを「もと」にする）
    fn saved(
        &mut self,
        path: PathBuf,
        revision: Revision,
        encoding: TextEncoding,
        written: (Option<OriginalLineEndings>, Option<OriginalBytes>),
        detected: Language,
        disk: Option<DiskStamp>,
    ) -> Vec<DocumentEffect> {
        use DocumentEffect::{Highlight, Persist};
        let was_untitled = self.location == Location::Untitled;
        self.location = Location::File(path);
        // 書いている間に編集した・文字コードや改行コードを変えたなら、今の版・今の文字コードを保つ（保存していない
        // 変更が残る）
        let (edited, format_kept) = match std::mem::replace(&mut self.busy, Busy::Idle) {
            Busy::Writing {
                generation,
                revision: written,
                encoding: before,
                line_endings,
            } => (
                self.edited_while_writing(generation, written),
                before == self.encoding && line_endings == self.line_endings,
            ),
            Busy::Idle | Busy::Reading { .. } => (false, true),
        };
        if format_kept {
            self.encoding = encoding;
            self.format_changed = false;
        }
        (self.original_line_endings, self.original_bytes) = written;
        // 保存したテキストの版が今の版（変化の知らせより先に届くことがある）。書いている間に編集していれば、今の版は
        // その編集のもの
        if !edited {
            self.revision = revision;
        }
        self.saved = Some(revision);
        self.saves += 1;
        // 次の保存は、いま書いたものと比べる
        self.disk = KnownDisk::from(disk);
        self.noticed = None;
        self.emptied_newline.forget();
        self.detected_sensitive |= detected.is_sensitive();
        let language = if was_untitled && self.language.is_plain() {
            Some(detected)
        } else {
            self.language.overridden_by_sensitive(&detected)
        };
        let Some(language) = language else {
            return vec![Persist];
        };
        if was_untitled {
            self.cell_delimiter = language.delimiter();
        }
        self.replace_language(language);
        vec![Highlight, Persist]
    }

    /// ファイルを読み込んだ: 付帯情報をファイルのものにし、テキストを置き換えてもらう（[`Reading::Unchanged`] なら
    /// 置き換えない）。読んだテキストの大きさ・言語で折り返さなくなるなら、置き換える前に折り返しを切ってもらう
    /// （[`DocumentEffect::TurnOffSoftWrap`]）。色付けをやめるなら、置き換える前に色付けを合わせてもらう
    /// （[`DocumentEffect::Highlight`]。ほかのときは置き換えたあと）。カーソルと知らせは、何のために読んだか
    /// （`reading`）で決める
    fn loaded(
        &mut self,
        path: PathBuf,
        document: DecodedFile,
        language: Language,
        disk: Option<DiskStamp>,
        reading: Reading,
        config: &AppConfig,
    ) -> Vec<DocumentEffect> {
        let (cursor, after) = match reading {
            Reading::Asked { cursor } => (cursor, Some(DocumentEffect::CenterCursorLine)),
            Reading::ChangedElsewhere { cursor } => {
                // やり直せる段があるので比べてもらい、中身が違った: 読み直さずに知らせる（やり直しの段を残す。印は
                // 覚え直さないので、保存は止めたまま）
                if let Some((disk, Answer::Compare(_))) = self.noticed {
                    self.noticed = Some((disk, Answer::Told));
                    let notice = DocumentNotice::ChangedOnDisk(config.keymap);
                    return vec![DocumentEffect::Notify(notice)];
                }
                (
                    cursor,
                    Some(DocumentEffect::Notify(DocumentNotice::Reloaded)),
                )
            }
            // テキストが同じなので、言語も折り返しもそのまま。置き換えないので、次に届く変化は利用者の編集
            Reading::Unchanged => {
                let (encoding, line_endings) = (self.encoding, self.line_endings);
                let original = self.original_line_endings.take();
                let bytes = self.original_bytes.take();
                let language = self.language.clone();
                self.set_file(path, &document, language, KnownDisk::from(disk));
                // 文字コード（BOM も）・改行コード・符号の記録（同じ字の符号）が変わっていれば、読み直したと知らせる
                // （次の保存はそれで書く）
                let same_format = encoding == self.encoding
                    && line_endings == self.line_endings
                    && original == self.original_line_endings
                    && bytes == self.original_bytes;
                let notice =
                    (!same_format).then_some(DocumentEffect::Notify(DocumentNotice::Reloaded));
                return [DocumentEffect::Persist]
                    .into_iter()
                    .chain(notice)
                    .collect();
            }
        };
        let wrapped = self.soft_wraps(config);
        let highlighted = self.highlights();
        let before = self.weight;
        self.set_file(path, &document, language, KnownDisk::from(disk));
        let turn_off =
            (wrapped && !self.soft_wraps(config)).then_some(DocumentEffect::TurnOffSoftWrap);
        // 色付けをやめるなら、置き換える前に合わせてもらう（色を付けたまま置き換えると、エディタコンポーネントは新しい
        // 全文を解析する）。続ける・始めるなら置き換えたあと（先に合わせると、始めるときに今の全文を解析する）
        let (highlight_before, highlight_after) = if highlighted && !self.highlights() {
            (Some(DocumentEffect::Highlight), None)
        } else {
            (None, Some(DocumentEffect::Highlight))
        };
        // 重くなったら、切ったものを知らせる（読み直したという知らせより後に出して、そちらを見せる）
        let heavier = self
            .weight
            .heavier_than(before)
            .then(|| self.opening_notice(config))
            .flatten()
            .map(DocumentEffect::Notify);
        // 置き換えの結果として届く次の変化の版を、ファイルと同じ版にする。届くまでは今の版を同じとみなす
        self.saved = Some(self.revision);
        self.format_changed = false;
        self.generation += 1;
        self.next_change = ChangeSource::Reload;
        let text = StringText::new(document.text.into_inner());
        let cursor = cursor.offset_in(&text);
        turn_off
            .into_iter()
            .chain(highlight_before)
            .chain([
                DocumentEffect::Reload {
                    text: text.into_string().into(),
                },
                DocumentEffect::MoveCursor(cursor),
            ])
            .chain(highlight_after)
            .chain([DocumentEffect::Persist])
            .chain(after)
            .chain(heavier)
            .collect()
    }

    /// 読み込み中のタブ（仮の画面）で、開く・戻す読み込みを読み終えた（[`DocumentEvent::Opened`]）: 画面を作り直さずに
    /// 中身を入れるので、仮の画面の付帯情報（自分）と、読んだもので作った付帯情報 `read` を合わせる。
    ///
    /// - 読んだものから決まるもの（[`Self::set_file`] が決めるもの）と、保存済みかは `read` のもの
    /// - 読み込み中に利用者が変えられるもの（表示の切り替え・読み取り専用・見出しの行・固定する列・項目の伏せ字）と、
    ///   git の状態を待つかは自分のもの（何も変えていなければ `read` と同じ）。git の状態は、仮の画面を作ったときに
    ///   読み始めている
    /// - 言語は [`Self::language_after_opening`]。ファイルが機微な定義に当たったかは、どちらかが当たっていれば当たった
    /// - 世代は自分のものから続けて上げる（仮の画面で頼んだ裏の問い合わせを古くする。セッションの書き出しは、エディタと
    ///   世代の組で本文の変化を見るので、作り直さない画面では世代が上がらないと変化を見落とす）。保存の回数と読み直しの
    ///   回数も自分のものから続ける
    /// - テキストの版は、入れた中身を最初の版にする（Shell は元に戻す履歴を入れた中身で作り直す）
    ///
    /// 返すのは、折り返しを切る（折り返していて、読んだもので折り返さなくなるときだけ）・色付け・中身を入れる・
    /// カーソル（文字の境目に丸める）・書き出し・開いたときの知らせ（重ければ。[`Self::opening_notice`]）の順。
    /// 読み込み中のタブでなければ何もしない（ログは、受けた Event と空の結果を Shell が書く）
    fn opened(
        &mut self,
        read: Document,
        text: UserText<Arc<str>>,
        cursor: usize,
        config: &AppConfig,
    ) -> Vec<DocumentEffect> {
        let Busy::Reading {
            purpose: ReadPurpose::Opening {
                language: opened_as,
            },
            ..
        } = &self.busy
        else {
            return Vec::new();
        };
        let opened_as = opened_as.clone();
        let wrapped = self.soft_wraps(config);
        self.detected_sensitive |= read.detected_sensitive;
        let language = self.language_after_opening(read.language.clone(), &opened_as);
        let placeholder = std::mem::replace(self, read);
        self.options = placeholder.options;
        self.access = placeholder.access;
        self.header_row = placeholder.header_row;
        self.frozen_columns = placeholder.frozen_columns;
        self.field_masking = placeholder.field_masking;
        self.tracked_check = placeholder.tracked_check;
        self.detected_sensitive = placeholder.detected_sensitive;
        self.language = placeholder.language;
        self.replace_language(language);
        self.generation = placeholder.generation + 1;
        self.saves = placeholder.saves;
        self.reads = placeholder.reads;
        self.revision = Revision::default();
        self.next_change = ChangeSource::Edit;
        self.busy = Busy::Idle;
        let turn_off =
            (wrapped && !self.soft_wraps(config)).then_some(DocumentEffect::TurnOffSoftWrap);
        let cursor = text.floor_char_boundary(cursor);
        let notice = self.opening_notice(config).map(DocumentEffect::Notify);
        turn_off
            .into_iter()
            .chain([
                DocumentEffect::Highlight,
                DocumentEffect::Populate { text },
                DocumentEffect::MoveCursor(cursor),
                DocumentEffect::Persist,
            ])
            .chain(notice)
            .collect()
    }

    /// 中身を入れたあとの言語（[`Self::opened`]）: 読み込み中に選び直していなければ（今の言語が、仮の画面を作ったときの
    /// 言語 `opened_as` のまま）読んだものの言語 `read`、選び直していれば選んだ言語。どちらでも、`read` が機微な
    /// 定義に当たればそれにする（[`Self::language_after_reading`] と同じ決まり）。決まった言語が今の言語と同じ名前なら、
    /// 今の言語にする（読み込み中に言語の定義を読み直していれば、今の言語のほうが新しい定義を持つ）
    fn language_after_opening(&self, read: Language, opened_as: &Language) -> Language {
        let language = self.language_after_reading(read, opened_as);
        if language == self.language {
            self.language.clone()
        } else {
            language
        }
    }

    /// 読んだあとの言語: 今の言語がファイルの名前と読む前の中身から決めたもの（`detected_before`）なら、読んだ
    /// 中身から決めたもの（`detected`）にする。違えば（言語のメニューで選んだ）今の言語を保つ。ただし読んだ中身が
    /// 機微な定義に当たれば、今の言語によらずそれにする（[`Language::overridden_by_sensitive`]。機微が勝つ）
    ///
    /// ファイルが機微な定義に当たったタブは、今の言語が機微な間、機微でない言語へは替えない（[`Self::language_is_kept`]。
    /// 1 行目だけで当たっていた定義に、ほかのアプリが書き換えた 1 行目・書きかけの空のファイル・別の文字コードで
    /// 読んだ中身が当たらなくなっても、守りを下げない）
    fn language_after_reading(&self, detected: Language, detected_before: &Language) -> Language {
        if !detected.is_sensitive() && self.language_is_kept(&detected) {
            return self.language.clone();
        }
        if self.language == *detected_before {
            return detected;
        }
        self.language
            .overridden_by_sensitive(&detected)
            .unwrap_or_else(|| self.language.clone())
    }

    /// タブに戻った（[`DocumentEvent::Returned`]）: ほかで書き換えられていて、その書き換えにまだ応じていなければ
    /// （[`Self::answered`]）、保存していない変更があれば知らせ、なければ新しい世代で読み直してもらう。やり直せる段が
    /// あれば、読んで中身を比べるだけ（同じなら印だけ覚え直し、違えば読み直さずに知らせる: [`Self::loaded`]）。
    /// どう応じたかを覚える（[`Answer`]）
    fn returned(
        &mut self,
        now: Option<DiskStamp>,
        can_redo: bool,
        config: &AppConfig,
    ) -> Vec<DocumentEffect> {
        // 読み書きの途中なら確かめない（書いている間は自分の書き込みで印が変わっていく。読んでいる間は、読み終えたら
        // 印を覚え直す）
        if self.busy != Busy::Idle {
            return Vec::new();
        }
        let Some(now) = now.filter(|&now| self.changed_elsewhere(Some(now))) else {
            return Vec::new();
        };
        if self.answered(now, can_redo) {
            return Vec::new();
        }
        let effect = if self.changes() == Changes::Unsaved {
            self.noticed = Some((now, Answer::Told));
            DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(config.keymap))
        } else {
            self.reads += 1;
            let ticket = self.disk_ticket();
            let answer = if can_redo {
                Answer::Compare(ticket)
            } else {
                Answer::ReadAgain(ticket)
            };
            self.noticed = Some((now, answer));
            DocumentEffect::ReadAgain { disk: now, ticket }
        };
        vec![effect]
    }

    /// 黙って読み直すと失うものがあるか: 保存していない変更か、やり直せる段（`can_redo`。読み直しは編集なので、
    /// 元に戻した変更へやり直しで戻れなくなる）。知らせたあと、これがなくなったら応じ直す
    fn reading_loses(&self, can_redo: bool) -> bool {
        self.changes() == Changes::Unsaved || can_redo
    }

    /// 印 `now` の書き換えに、もう応じたか（[`Answer`]）: 知らせたなら、まだ読み直して失うものがあるうちは応じた。
    /// 読み直して（比べて）もらったなら、頼んだときの世代のままなら応じた（読み直しを待っている・読めなかった）
    fn answered(&self, now: DiskStamp, can_redo: bool) -> bool {
        match self.noticed {
            Some((disk, Answer::Told)) => disk == now && self.reading_loses(can_redo),
            Some((disk, Answer::ReadAgain(ticket) | Answer::Compare(ticket))) => {
                disk == now && self.is_current(ticket)
            }
            None => false,
        }
    }

    /// 言語のメニューから選んだ: 言語と、CSV / TSV なら表で見せるかを変える
    /// 言語の定義を読み直した: 今の言語と同じ名前の新しい定義なら差し替えて、色を付け直してもらう。機微か
    /// （[`Self::is_sensitive`]）が変わったら、セッションに残すかも変わるので書き出しも頼む（`==` は名前だけで
    /// 比べるので、機微かは別に比べる）
    fn definition_reloaded(&mut self, language: Language) -> Vec<DocumentEffect> {
        // 別の言語の定義や、同じ定義なら何もしない（言語は変えず、定義だけを差し替える）
        if language != self.language || language.same_definition(&self.language) {
            return Vec::new();
        }
        let flipped = language.is_sensitive() != self.language.is_sensitive();
        self.language = language;
        if flipped {
            vec![DocumentEffect::Highlight, DocumentEffect::Persist]
        } else {
            vec![DocumentEffect::Highlight]
        }
    }

    /// 言語を替える（[`DocumentEvent::SetLanguage`]。ファイルが機微な定義に当たるタブは替えない）
    fn set_language(&mut self, language: Language) -> Vec<DocumentEffect> {
        if language == self.language {
            return Vec::new();
        }
        if self.language_is_kept(&language) {
            return vec![DocumentEffect::Notify(
                DocumentNotice::SensitiveLanguageKept,
            )];
        }
        self.replace_language(language);
        vec![DocumentEffect::Highlight, DocumentEffect::Persist]
    }

    /// Shell が引き直した言語（[`DocumentEvent::Redetected`]）: 機微な定義に当たれば覚え（下げない）、機微な言語なら
    /// 今の言語によらず替える（[`Language::overridden_by_sensitive`]）
    fn redetected(&mut self, detected: &Language) -> Vec<DocumentEffect> {
        self.detected_sensitive |= detected.is_sensitive();
        match self.language.overridden_by_sensitive(detected) {
            Some(language) => {
                self.replace_language(language);
                vec![DocumentEffect::Highlight, DocumentEffect::Persist]
            }
            None => Vec::new(),
        }
    }

    /// 言語を `language` にする。別の言語（名前が違う）になったら、項目の伏せ字を伏せるに戻す（見せたのは前の定義の
    /// 項目なので、伏せる項目のある別の定義で中身を見せたままにしない）。同じ名前の定義を読み直したときは保つ
    fn replace_language(&mut self, language: Language) {
        if language != self.language {
            self.field_masking = FieldMasking::Masked;
        }
        self.language = language;
    }

    /// `language` へ替えるのを止めるか: ファイルが機微な定義に当たったタブで、今の言語が機微な間に、今と違う言語へ
    /// 替えるとき（言語を選び直す入口はどれもここを通る: [`Self::choose`]・[`DocumentEvent::SetLanguage`]）。
    /// 定義から `sensitive` を外して今の言語が機微でなくなれば止めない（いつも今の定義に従う）
    fn language_is_kept(&self, language: &Language) -> bool {
        self.detected_sensitive && self.language.is_sensitive() && *language != self.language
    }

    /// 言語のメニュー・パレットで言語（と CSV / TSV の見せ方）を選んだ。ファイルが機微な定義に当たるタブ
    /// （[`Self::detected_sensitive`]）は、ほかの言語へは替えず、替えられないと知らせる（機微が勝つ。同じ言語の
    /// まま見せ方を替えるのは効く）。手で機微な言語を選んだだけのタブは、選び直せば替わる
    fn choose(&mut self, choice: LanguageChoice) -> Vec<DocumentEffect> {
        if self.language_is_kept(&choice.language) {
            return vec![DocumentEffect::Notify(
                DocumentNotice::SensitiveLanguageKept,
            )];
        }
        let table = match choice.layout {
            BodyLayout::Plain => self.options.table,
            BodyLayout::Table => Override::On,
            BodyLayout::Text => Override::Off,
        };
        if choice.language == self.language && table == self.options.table {
            return Vec::new();
        }
        let highlight = (choice.language != self.language).then_some(DocumentEffect::Highlight);
        self.replace_language(choice.language);
        self.options.table = table;
        highlight
            .into_iter()
            .chain([DocumentEffect::Persist])
            .collect()
    }

    /// 表示の切り替えをこのタブだけ変え、書き出してもらう（セッションに残す）。色付けを選び直したら、色も付け直して
    /// もらう。項目の伏せ字は書き出さない（[`Self::set_masking`]）
    fn set_option(
        &mut self,
        option: VimOption,
        toggle: Toggle,
        config: &AppConfig,
    ) -> Vec<DocumentEffect> {
        let default_soft_wrap = self.default_soft_wrap(config);
        let default_invisibles = self.weight.shows_invisibles();
        let default_highlight = self.default_highlight();
        let options = &mut self.options;
        match option {
            VimOption::Wrap => {
                options.soft_wrap = options.soft_wrap.apply(toggle, default_soft_wrap);
            }
            VimOption::LineNumbers => {
                options.line_numbers = options
                    .line_numbers
                    .apply(toggle, config.editor.line_numbers);
            }
            VimOption::Invisibles => {
                options.invisibles = options.invisibles.apply(toggle, default_invisibles);
            }
            VimOption::Table => {
                options.table = options.table.apply(toggle, config.csv.table);
            }
            VimOption::Preview => {
                options.preview = options.preview.apply(toggle, false);
            }
            VimOption::Highlight => {
                options.highlight = options.highlight.apply(toggle, default_highlight);
                return vec![DocumentEffect::Highlight, DocumentEffect::Persist];
            }
            VimOption::Mask => return self.set_masking(toggle),
        }
        vec![DocumentEffect::Persist]
    }

    /// 項目の伏せ字を切り替え、描き直してもらう（色付けと同じ道。書き出さない: 機微なタブはセッションに残さず、
    /// 開き直すと伏せに戻る）。伏せる項目のない言語では、変えずに知らせるだけ
    fn set_masking(&mut self, toggle: Toggle) -> Vec<DocumentEffect> {
        if !self.has_masked_fields() {
            return vec![DocumentEffect::Notify(DocumentNotice::NoMaskedFields)];
        }
        let masking = match (toggle, self.field_masking) {
            (Toggle::On, _) | (Toggle::Flip, FieldMasking::Unmasked) => FieldMasking::Masked,
            (Toggle::Off, _) | (Toggle::Flip, FieldMasking::Masked) => FieldMasking::Unmasked,
        };
        if masking == std::mem::replace(&mut self.field_masking, masking) {
            return Vec::new();
        }
        vec![DocumentEffect::Highlight]
    }

    /// 文字コードや改行コードを変えたら、ファイルなら保存し直す必要がある（無題のタブは変えない）。
    /// テキストを元に戻しても、保存するまで保存していない変更のまま
    fn mark_format_changed(&mut self) {
        if let Location::File(_) = self.location {
            self.format_changed = true;
        }
    }

    /// 編集を止めるわけ（プレビューで見せている間・読み取り専用のタブ・git の状態を待っている間。重なれば、この順の
    /// 先のもの）。止めないなら `None`
    fn edit_block(&self) -> Option<DocumentNotice> {
        if self.previews() {
            Some(DocumentNotice::PreviewBlocksEdit)
        } else if matches!(self.busy, Busy::Reading { .. }) {
            Some(DocumentNotice::FileLoading)
        } else if self.access == Access::ReadOnly {
            Some(DocumentNotice::EditBlocked)
        } else {
            (self.tracked_check == TrackedCheck::Holding).then_some(DocumentNotice::CheckingGit)
        }
    }

    /// 編集を止めることがあるか（プレビューで見せている間・頼んだ読み込みの途中・読み取り専用のタブ・git の状態を
    /// 待っている間）。Shell は、Vim の操作を止めたときに戻せるよう、そのときだけ操作の前の Vim を取っておく
    #[must_use]
    pub fn blocks_edits(&self) -> bool {
        self.edit_block().is_some()
    }

    /// エディタコンポーネントを読み取り専用にするか（利用者がエディタコンポーネントで直にする編集を捨てさせる。
    /// 読み取り専用のタブと、git の状態を待っている間と、頼んだ読み込みの途中。プレビューの間はエディタコンポーネントを
    /// 出さない）
    #[must_use]
    pub fn editor_read_only(&self) -> bool {
        self.access == Access::ReadOnly
            || self.tracked_check == TrackedCheck::Holding
            || matches!(self.busy, Busy::Reading { .. })
    }

    /// 止めた編集の知らせ（[`Self::judge_vim`]・[`Self::judge_edit`] が止めたとき）
    #[must_use]
    pub fn blocked_edit_notice(&self) -> DocumentNotice {
        self.edit_block().unwrap_or(DocumentNotice::EditBlocked)
    }

    /// 読み取り専用のタブ・プレビュー・git の状態を待っている間に、Vim の操作（返した `effects` と、操作の前後の
    /// モード）を通すか。テキストを変える操作と、挿入モードに入る操作を止める。カーソルの移動は通す
    #[must_use]
    pub fn judge_vim(
        &self,
        effects: &[crate::vim::VimEffect],
        before: ModeKind,
        after: ModeKind,
    ) -> Verdict {
        if !self.blocks_edits() {
            return Verdict::Allow;
        }
        let edits = effects.iter().any(crate::vim::VimEffect::edits_text);
        // Insert・置換モードに入るのも止める（入ってから打つ文字は Vim を通らない・止める前に上書きが始まる）
        let enters_typing = after.types_text() && !before.types_text();
        if edits || enters_typing {
            Verdict::Block
        } else {
            Verdict::Allow
        }
    }

    /// 読み取り専用のタブ・プレビュー・git の状態を待っている間に、Vim 以外の編集（変換・置換・メニューの元に戻す・
    /// 貼り付けなど）を通すか
    #[must_use]
    pub fn judge_edit(&self) -> Verdict {
        if self.blocks_edits() {
            Verdict::Block
        } else {
            Verdict::Allow
        }
    }

    /// 読み取り専用のタブで、ファイルに書くのを通すか。止めるのはこのタブのファイルへの上書きだけで、
    /// 別のファイルへの名前を付けて保存と、`!` を付けたもの（`:w!`）は通す（Vim と同じ）
    #[must_use]
    pub fn judge_write(&self, target: WriteTarget, overwrite: Overwrite) -> Verdict {
        match (self.access, target, overwrite) {
            (Access::ReadOnly, WriteTarget::OwnFile, Overwrite::Unforced) => Verdict::Block,
            (Access::Editable, ..) | (_, WriteTarget::OtherFile, _) | (_, _, Overwrite::Forced) => {
                Verdict::Allow
            }
        }
    }

    /// ディスクの今の印 `now` が、読んだとき・保存したときの印と違うか（読んだあとにほかで書き換えられたか）。
    /// 保存の前（[`Self::judge_save`]）もタブに戻ったとき（[`DocumentEvent::Returned`]）も、これで比べる。
    /// 印を持たない（無題のタブ・取れなかった）・今はファイルがない（消えた）ときは、書き換えられたとしない
    #[must_use]
    pub fn changed_elsewhere(&self, now: Option<DiskStamp>) -> bool {
        self.disk.changed_since(now)
    }

    /// このタブのファイルに保存するか（保存・`:w`・`:wq`・`:wa`・パレットの上書き。名前を付けて保存は
    /// [`Self::judge_write`] だけで、ほかで書き換えられたかは見ない）。先に読み取り専用を見て、次にほかで
    /// 書き換えられたかを見る（どちらでも止めるなら、読み取り専用と答える）。何を押し切るかは `force`。`now` は
    /// 保存の前に Shell が取ったディスクの今の印（ファイルがなければ `None`。消えていれば書いて作り直す）
    #[must_use]
    pub fn judge_save(&self, force: SaveForce, now: Option<DiskStamp>) -> SaveVerdict {
        match self.busy {
            Busy::Reading { .. } => return SaveVerdict::Reading,
            Busy::Writing { .. } => return SaveVerdict::AfterWriting,
            Busy::Idle => {}
        }
        if self.judge_write(WriteTarget::OwnFile, force.overwrite()) == Verdict::Block {
            return SaveVerdict::ReadOnly;
        }
        match (self.changed_elsewhere(now), force) {
            (false, _) => SaveVerdict::Write,
            (true, SaveForce::Unforced) => SaveVerdict::ChangedElsewhere,
            (true, SaveForce::OtherChanges | SaveForce::Forced) => {
                SaveVerdict::WriteOverOtherChanges
            }
        }
    }

    /// このタブのファイルへの保存の書く仕事に添える、書いてよい条件。押し切らなければ、読んだとき・保存したときの
    /// ディスクの状態のままなら書く（書く直前にほかで書き換えられていたら書かない）。ほかの変更を押し切るなら
    /// いつでも書く
    #[must_use]
    pub fn write_if(&self, force: SaveForce) -> WriteIf {
        if force.stops_for_other_changes() {
            WriteIf::Unchanged(self.disk)
        } else {
            WriteIf::Always
        }
    }

    /// 固定長のレコードの言語なら、保存の前に気になる所（[`save_concerns_with`]。文書の文字コードと、そろっていれば
    /// その改行で比べる）。気になる所がない・レコードの言語でなければ `None`。`text` は今の本文で、レコードの言語なら
    /// 全部読む（[`Self::judge_save`] と違い、書くか止めるかは決めない。尋ねるかは Shell が決める）。
    ///
    /// 桁は、このファイルの符号の表（[`Self::code_widths`]）で数える: 読んだときの符号で書ける外字・補助漢字は
    /// 「書けない字」に数えないので、そういう行があっても尋ねない（書けるのに尋ねつづけない）
    #[must_use]
    pub fn records_save_concerns<T: TextSource>(&self, text: &T) -> Option<SaveConcerns> {
        let layout = self.language.records()?;
        let line_ending = match self.line_ending_status() {
            LineEndingStatus::Uniform(line_ending) => Some(line_ending),
            LineEndingStatus::Split(_) | LineEndingStatus::Mixed(_) => None,
        };
        save_concerns_with(
            layout,
            text,
            self.encoding,
            line_ending,
            &self.code_widths(),
        )
    }

    /// 使い捨てのタブか: 読むだけで、作ったときのまま（利用者の編集がない）の無題のタブ。中身は zz が
    /// 作ったもの（キーの台帳・差分の一覧）なので、閉じても失うものがなく、作り直せるので次の起動に残さない。
    /// 編集できるようにして書けば、ふつうの無題のタブになる
    #[must_use]
    pub fn is_disposable(&self) -> bool {
        self.location == Location::Untitled
            && self.access == Access::ReadOnly
            && self.changes() == Changes::Saved
    }

    /// 機微なタブか（今の言語が機微。定義の `sensitive = true`）。中身もパスも手元に残さない。
    ///
    /// 状態は持たず、いつも今の言語に従う（機微でない言語へ選び直せば、その時から守らない）
    #[must_use]
    pub fn is_sensitive(&self) -> bool {
        self.language.is_sensitive()
    }

    /// セッションに残すか。使い捨てのタブ（作り直せる）と機微なタブ（残してはいけない）と、手付かずの新しいファイルの
    /// タブ（保存していない変更のない新しいファイル）は残さない
    #[must_use]
    pub fn keeps_in_session(&self) -> bool {
        !self.is_disposable() && !self.is_sensitive() && !self.is_untouched_new_file()
    }

    /// 新しいファイルとして開いて、保存していない変更もないタブか（セッションに残さない。戻すときにファイルがなく、
    /// 開けないため。閉じても失うものはない）
    fn is_untouched_new_file(&self) -> bool {
        self.is_new_file() && self.changes() == Changes::Saved
    }

    /// 最近開いたファイルに足すか（機微なタブと、まだファイルのない新しいファイルのタブは足さない）。読み込み中の
    /// タブ（開く・戻す読み込みの途中）も足さない（中身で機微になるファイルかは、読み終えるまで分からない）
    #[must_use]
    pub fn remembers_as_recent(&self) -> bool {
        let opening = matches!(
            self.busy,
            Busy::Reading {
                purpose: ReadPurpose::Opening { .. },
                ..
            }
        );
        !opening && !self.is_sensitive() && !self.is_new_file()
    }

    /// ウインドウを閉じる・終了する前に確かめるか（セッションを書く、ふつうの起動で）。
    /// セッションに残るタブは確かめない。残らないタブは、タブを閉じるときと同じ（[`Self::close_check`]）
    #[must_use]
    pub fn quit_check<T: TextSource + ?Sized>(&self, text: &T) -> CloseCheck {
        if self.keeps_in_session() {
            CloseCheck::Close
        } else {
            self.close_check(text)
        }
    }

    /// タブを閉じる前に確かめるか。ファイルの未保存の変更と、中身のある（空白だけでない）無題のタブは
    /// 確かめる。使い捨てのタブ（[`Self::is_disposable`]）は確かめない。
    ///
    /// 書いている保存が、書けたら失うものをなくすなら（書き始めてから編集も文字コード・改行コードの変更もない）、
    /// 書き終えてから決め直す（[`CloseCheck::AfterWriting`]）
    #[must_use]
    pub fn close_check<T: TextSource + ?Sized>(&self, text: &T) -> CloseCheck {
        let loss = match (&self.location, self.changes()) {
            (Location::File(_), Changes::Unsaved) => Loss::UnsavedChanges,
            (Location::File(_), Changes::Saved) => return CloseCheck::Close,
            (Location::Untitled, _) if self.is_disposable() => return CloseCheck::Close,
            (Location::Untitled, _) => {
                let blank = (0..text.line_count()).all(|line| text.line(line).trim().is_empty());
                if blank {
                    return CloseCheck::Close;
                }
                Loss::UntitledContent
            }
        };
        if self.writing_saves_everything() {
            CloseCheck::AfterWriting(loss)
        } else {
            CloseCheck::Confirm(loss)
        }
    }

    /// 書き始めたとき（世代 `generation`、書く版 `written`）から、テキストを変えたか。書き始めてから変化の知らせが
    /// 届き、今の版が書く版と違うときだけ変えたとする（同じ処理の中の編集と保存（マクロの `x:w`）は、編集の知らせが
    /// 書き始めたあとに届くが、届いた版は書く版と同じ。変えて元に戻したときも、版が同じならテキストも同じ）
    fn edited_while_writing(&self, generation: u64, written: Revision) -> bool {
        generation != self.generation && self.revision != written
    }

    /// 書いている保存が書けたら、保存していない変更がなくなるか（書き始めてから、編集も文字コード・改行コードの変更も
    /// ない。[`Self::saved`] が今の版・今の文字コードを保たずに、書いたものを保存済みにする）
    fn writing_saves_everything(&self) -> bool {
        match self.busy {
            Busy::Writing {
                generation,
                revision,
                encoding,
                line_endings,
            } => {
                !self.edited_while_writing(generation, revision)
                    && encoding == self.encoding
                    && line_endings == self.line_endings
            }
            Busy::Idle | Busy::Reading { .. } => false,
        }
    }
}

/// 閉じると失うもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    /// ファイルに保存していない変更
    UnsavedChanges,
    /// 無題のタブの中身
    UntitledContent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseCheck {
    Close,
    /// 利用者に確かめてから閉じる
    Confirm(Loss),
    /// 裏で書いている保存が書けたら、失うものはなくなる。書き終えてから決め直す（書けなければ、決め直すと
    /// `Confirm` になる）。書き終えるのを待てなければ `Confirm` と同じく確かめる。
    ///
    /// `:w` のすぐあとの `:q` のように、保存を頼んで書き終える前に閉じようとしたときに、保存していない変更が
    /// あるとして尋ねないため
    AfterWriting(Loss),
}

impl CloseCheck {
    /// これから書く保存（`:wqa` で、読み終えてから書く戻したタブ）が書けたら失うものがなくなるなら、書き終えてから
    /// 決め直す答え（[`Self::AfterWriting`]）にする。書いて消えるのは、ファイルに保存していない変更だけ
    #[must_use]
    pub const fn once_written(self) -> Self {
        match self {
            Self::Confirm(Loss::UnsavedChanges) => Self::AfterWriting(Loss::UnsavedChanges),
            other => other,
        }
    }
}

// ファイルの末尾に置く（対訳表のテストは、`mod tests` より後ろを読まない）
#[cfg(test)]
mod tests;
