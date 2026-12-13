//! タブ 1 つ分の画面（エディタ・Vim・ステータスバー・検索バー・表表示）。
//!
//! 状態機械は `zz-core` のもの（Vim は [`Vim`]、付帯情報は [`Document`]、ほかに検索バー・表）。
//! ここは起きたこと（キー・マウス・テキストの変化）を状態機械に渡し、返った依頼（`XxxEffect`）を
//! エディタコンポーネント（`EditorState`）に当てる解釈器。テキスト本体はエディタコンポーネントが持つ。
//!
//! このファイルは [`DocumentView`] の定義・作り方・描き方（全体の流れ）だけを持ち、機能はモジュールに分けている。
//! `DocumentView` が持つのは、土台（設定・外界・付帯情報・エディタコンポーネント）と、機能ごとの型が 1 つずつ
//! （[`VimSide`] [`FindBarView`] など）。新しい機能もフィールドを直に足さず、自分のモジュールに自分の型を持つ。
//! 機能の中で済む処理はその型のメソッドにし、エディタ・フォーカス・知らせなど `DocumentView` 全体に触れる依頼は、
//! 型がデータ（`FindBarEffect` など）で返して、ここで解釈する。機能のモジュールに `impl DocumentView` を書くのは、
//! この解釈器と、アクション・キー・マウスの入口だけ。本文の場所に出すものの種類（テキスト・差分の一覧・表）は
//! [`Body`] で、種類を足すときはそこに足し、`match` が教える場所を直す:
//!
//! | モジュール | 役割 |
//! | --- | --- |
//! | `editor` | エディタコンポーネントの用意と、選択・スクロールなどの操作。テキストを変える唯一の入口（`change_text`。読み取り専用の判定） |
//! | `edit_history` | 元に戻す・やり直す（テキストに起きた編集を Core の履歴に記録し、その履歴で当てる。上流の履歴は使わない） |
//! | `key_input` | GPUI のキーを zz-core のキーに直す（Vim と表で共通） |
//! | `vim_input` | キーの横取り（`intercept_keystrokes`）と、キーをどこへ回すか |
//! | `vim_effects` | Vim の状態機械と、その Shell 側の持ち物（`VimSide`: コマンドラインの入力欄・矩形選択の覚え・`:!` の外部コマンド・キーの時刻）。Vim に起きたことを渡し、返った依頼（`VimEffect`）を当てる解釈器。クリップボードの読み込み |
//! | `ex_effects` | Ex コマンドの依頼のうち、ファイルや外部コマンドを扱うもの |
//! | `focus` | Insert モード以外でフォーカスをエディタから外す仕組みと、マウス・メニューのアクションの橋渡し |
//! | `selection` | Vim の外（マウスなど）で選択が変わったことの見張り |
//! | `sync` | 設定と付帯情報（言語・折り返し・行番号・不可視文字・表表示）の反映と、エディタコンポーネントに最後に入れた値の覚え（`Applied`）。大きいテキストの折り返しは、知らせを描いてから入れる |
//! | `saving` | 保存・名前を付けて保存 |
//! | `external_change` | タブに戻ったときに、ほかで書き換えられたファイルに気づく（ディスクの印を付帯情報に渡し、頼まれたら読み直す） |
//! | `status_bar` `status_menus` `git_menu` `command_line` | ステータスバーと、そこに出すメニューとコマンドライン |
//! | `notices` | ステータスバーに一時的に出す知らせ（重さと、消すタイマー） |
//! | `cursor` `selection_corners` `invisibles` `diff_listing` | 本文に重ねて描くもの（カーソル・選択の角・不可視文字・差分の印。差分の一覧は `Body::DiffListing`） |
//! | `change_marks` | 行番号の左の帯に出す変更箇所の印（足した・変えた・消した行） |
//! | `ruler` | ルーラー（スクロールバーの溝）。変更箇所のマークと検索バーの一致を描き、上流のスクロールバーを重ねる |
//! | `label_jump` | ラベルジャンプ（`gs`）の一致とラベルを本文に重ねて描く。テキストが変わった・タブがフォーカスを失ったら跳ぶ途中をやめる |
//! | `key_guide` | キーガイド（続きのキーを待ったまま間が空いたら、ステータスバーのすぐ上に出す帯） |
//! | `selection_summary` | 選択の要約（ステータスバーの位置の左に出す行数・文字数、表の個数・合計・平均） |
//! | `find_bar` `multi_cursor` `view_toggles` `body_menu` | 検索・置換、同じ語を選ぶ、表示の切り替え、右クリックメニュー |
//! | `recording_parts` | 入力の記録を始める時に写すタブの状態（本文を保存と同じバイト列に・カーソルの行と桁）と、断るわけ |
//! | `preview` | Markdown のプレビュー（`Body::Preview`）。`PreviewPane` は Entity で、`TextView` で描く。フォーカスはふだんタブの置き場所に置く（マウスで選ぶと `TextView` が取る）。キーで読み進め、`q` でテキストに戻す |
//! | `table` | CSV / TSV の表表示（`Body::Table`）。表（`TablePane`）は Entity で、自分の描画・入力欄・セルのマウスを持ち、フォーカスは持たない。表の中で済むことを済ませ、タブの画面に頼むことを `Outcome` にする（タブの画面から頼んだことは戻り値、表の中で始まったことは `emit`）。`DocumentView` の側は `table/in_document.rs` だけ（表を出す・しまう所、表に頼む入口と知らせの購読、頼まれたことを当てる解釈器、表のアクションの受け口、表とバーを置く所） |

mod body_menu;
mod change_marks;
mod command_line;
pub(super) mod cursor;
mod diff_listing;
mod edit_history;
mod editor;
mod ex_effects;
mod external_change;
mod field_edit;
mod find_bar;
mod focus;
mod git_menu;
mod guide_bar;
mod invisibles;
mod key_guide;
mod key_input;
mod label_jump;
mod layout_memo;
mod match_marks;
mod multi_cursor;
mod notices;
mod placed_cursors;
mod preview;
mod recording_parts;
mod records;
mod ruler;
mod saving;
#[cfg(feature = "scene-player")]
mod scene_points;
mod selection;
mod selection_corners;
mod selection_summary;
mod shared_text;
mod status_bar;
mod status_fit;
mod status_menus;
mod sync;
mod table;
#[cfg(test)]
mod ui_tests;
mod view_toggles;
mod vim_effects;
mod vim_input;

pub(crate) use command_line::is_enter_alias;
#[cfg(test)]
pub use focus::FocusPlace;
pub(crate) use notices::Shown;
pub use recording_parts::{MAX_BODY_BYTES, Refusal};
pub use saving::{BatchReport, Skipped};
pub use status_menus::FileOp;
#[cfg(feature = "scene-player")]
pub(crate) use table::ROW_NUMBER_ID;
pub use table::sort_items;
pub use vim_input::UserKeys;

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme as _, Theme,
    input::{EditorState, InputEditsEvent, InputEvent},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};
use zz_core::app::change_marks::ChangeMarksEvent;
use zz_core::app::document::Verdict;
use zz_core::app::document::{
    Access, Changes, CloseCheck, Document, DocumentEvent, KnownDisk, Location, Snapshot, TabName,
};
use zz_core::app::field_edit::{EditRefusal, FieldEditEffect, FieldEditEvent, FieldEditNotice};
use zz_core::app::find::FindEvent;
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::encoding::DecodedFile;
use zz_core::pattern::Direction;
use zz_core::vim::{Event, ModeKind, Toggle, Vim, VimOption};

use crate::actions::EditRecordField;
use crate::actions::{NextDiffChange, PREVIEW_CONTEXT, PreviousDiffChange, TABLE_CONTEXT};
use crate::highlight::editor_background;
use crate::highlight::{ColumnColors, FieldTints};
use crate::host::Host;
use crate::registry::OnCommand as _;
use crate::rope_text::RopeText;
use change_marks::ChangeMarksView;
use cursor::Blink;
use find_bar::FindBarView;
use focus::FocusState;
use git_menu::GitStatus;
use invisibles::InvisibleMarks;
use key_guide::KeyGuideBand;
use match_marks::MatchMarks;
use notices::Notices;
use selection::SelectionWatch;
use selection_summary::SummaryMemo;
use shared_text::TextCopy;
use status_bar::{PositionMemo, StatusBarOwner};
use sync::Applied;
use vim_effects::VimSide;

/// 画面の外（タブの並び）に知らせること
pub enum DocumentViewEvent {
    /// `:q` などでタブを閉じたい
    CloseRequested,
    /// `:q!` `ZQ` でタブを、保存していない変更を捨てて、尋ねずに閉じたい
    DiscardRequested,
    /// タブを閉じて、閉じたあとに選ばれたタブにこの知らせを出してほしい（閉じたタブの上では見えない）
    CloseWithNotice(zz_core::app::document::DocumentNotice),
    /// `:ls` `:bn` `:e` など、タブの並びへの頼み
    Tabs(zz_core::vim::TabRequest),
    /// `:` を押した。パレットに `:` 付きで候補を出してほしい（Vim が入れた最初の文字）
    ExPalette(String),
    /// 保存しておく中身が変わった（セッション（タブの並びと無題のタブ）を書き出してほしい）
    PersistRequested,
    /// 表の上にファイルが落とされた。ウインドウに落とされたときと同じく、それぞれタブで開いてほしい
    /// （表の層は下のエディタへのマウスを遮るので、ウインドウの受け口には届かない）
    FilesDropped(Vec<std::path::PathBuf>),
    /// 帯の変更箇所の印を押した。印と同じ相手（`with`）の差分のタブを開き、今のテキストの `line` 行目（1 始まり）の
    /// 変更の頭にカーソルを置いてほしい
    CompareAt {
        with: crate::registry::Compare,
        line: usize,
    },
    /// クリップボードへ書いた（機微なタブなら、あとで消してほしい）
    ClipboardWritten,
}

/// 英語の文を見せる文にする関数（ふつうは今の言語に訳す [`crate::i18n::t`]）。
/// 入力欄の案内を入れ直すときに渡す（テストでは目印の文に置き換えて、入れ直されたかを確かめる）
type Translate = fn(&'static str) -> &'static str;

/// 本文の場所に出しているもの。表と差分の一覧が同時に出ることはない（差分の一覧は表にしない）
enum Body {
    /// テキスト（エディタコンポーネント）
    Text,
    /// 差分の一覧（テキストに重ねて描く印を持つ）
    DiffListing(diff_listing::DiffMarks),
    /// CSV / TSV の表（エディタコンポーネントは表の下に隠して描く）。`_outcomes` は、表の中で始まったことの
    /// 知らせ（表が頼むこと）の購読
    Table {
        pane: Entity<table::TablePane>,
        _outcomes: Subscription,
    },
    /// Markdown のプレビュー（エディタコンポーネントはプレビューの下に隠して描く）
    Preview(Entity<preview::PreviewPane>),
}

impl Body {
    /// 表表示なら、表
    fn table(&self) -> Option<&Entity<table::TablePane>> {
        match self {
            Self::Table { pane, .. } => Some(pane),
            Self::Text | Self::DiffListing(_) | Self::Preview(_) => None,
        }
    }

    /// 表表示なら表を取り出して、テキストに戻す（表でなければそのまま）
    fn take_table(&mut self) -> Option<Entity<table::TablePane>> {
        match std::mem::replace(self, Self::Text) {
            Self::Table { pane, .. } => Some(pane),
            other => {
                *self = other;
                None
            }
        }
    }

    /// 差分の一覧なら、重ねて描く印
    fn diff_marks(&self) -> Option<&diff_listing::DiffMarks> {
        match self {
            Self::DiffListing(diff_marks) => Some(diff_marks),
            Self::Text | Self::Table { .. } | Self::Preview(_) => None,
        }
    }
}

/// タブ 1 つ分の画面。機能ごとの状態は、その機能のモジュールの型にまとめて持つ
pub struct DocumentView {
    config: AppConfig,
    /// ファイルの読み書きとアクセス権（テストでは記憶だけのもの）
    host: Arc<dyn Host>,
    /// 付帯情報（ファイル・文字コード・言語・表示の切り替え）
    document: Document,
    /// エディタコンポーネント（テキスト本体と選択を持つ）
    editor: Entity<EditorState>,
    /// 今の版の全文の写し（[`Self::text`] で貸す。同じ版を何度も写さない）
    text_copy: TextCopy,
    /// ステータスバーに出す選択の要約の覚え（同じ選択を描くたびに数え直さない）
    selection_summary: SummaryMemo,
    /// ステータスバーに出す行と列の覚え（同じテキストの同じ所を描くたびに数え直さない）
    status_position: PositionMemo,
    /// ステータスバーの幅の覚え（狭いウインドウで、何をどこまで出すかを決める）
    status_measure: Rc<status_fit::StatusMeasure>,
    /// エディタコンポーネントに最後に入れた値（変わったときだけ入れ直すための覚え）
    applied: Applied,
    /// 元に戻す履歴（テキストに起きた編集の記録）
    history: edit_history::EditRecorder,

    /// Vim の状態機械と、その Shell 側の持ち物（コマンドラインの入力欄・矩形選択の覚え・`:!` の外部コマンドなど）
    vim: VimSide,

    /// フォーカスの置き場所と、マウス・アクションの橋渡しの状態
    focus: FocusState,
    /// Vim の外で選択が変わったことの見張り
    selection: SelectionWatch,
    /// カーソルの点滅
    cursor: Blink,
    /// エディタコンポーネントが描かない不可視文字
    invisibles: InvisibleMarks,
    /// 行番号の左の帯に出す変更箇所の印
    change_marks: ChangeMarksView,
    /// ルーラー（スクロールバーの溝）
    ruler: ruler::RulerView,
    /// 固定長のレコードの言語のタブの、ステータスバーの項目・長さの印
    records: records::RecordsView,
    /// 本文の下に出す案内バー（固定長のレコード・CSV / TSV・JSON で、カーソルの所が何か）
    guide_bar: guide_bar::GuideBarView,
    /// 固定長のレコードの項目の入力欄（開いている間は、案内バーの中身になる）
    field_edit: field_edit::FieldEditView,
    /// Vim の検索の強調表示（'hlsearch'）
    match_marks: MatchMarks,

    /// ステータスバーに出す知らせ
    notices: Notices,
    /// キーガイド（続きのキーを待ったまま間が空いたら出す帯）
    key_guide: KeyGuideBand,
    /// ステータスバーを誰が描くか
    status_bar_owner: StatusBarOwner,
    /// 開いているファイルのアクセス権（無題のタブや読めないときは `None`）
    file_mode: Option<zz_core::encoding::FileMode>,
    /// 開いているファイルの git の情報
    git: GitStatus,
    /// タブに戻ったときのディスクの印を、裏で取っている途中か
    stamp_check: external_change::StampCheck,
    /// 書いている間に頼まれた保存（書き終えてから、保存の段取りをはじめからする）
    queued_save: Option<saving::QueuedSave>,
    /// 裏で書いている保存（書き始めたときに決めたものと、結果の置き場）
    in_flight: Option<saving::InFlight>,
    /// 裏で書いている保存と `:w ファイル` の写しの、書き終えた合図と結果（タブを閉じたら Workspace に渡す）
    write_watches: Vec<saving::WriteWatch>,

    /// 検索・置換バー
    find: FindBarView,
    /// 配置のあとに見せ直すための見張り（開いたばかりのタブ・検索バーを閉じて本文が高くなったとき）
    layout_watch: editor::LayoutWatch,
    /// 本文の場所に出しているもの（テキスト・差分の一覧・CSV / TSV の表）
    body: Body,

    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DocumentViewEvent> for DocumentView {}

/// ファイル `path` を読む間の仮の画面の付帯情報（[`DocumentView::placeholder`]）: 言語はパスで決め、中身は空。
/// ディスクの印はまだ知らない。パスは字面と解いたパスの表で当て、ファイルシステムには触らない（まだ解いていなければ
/// 字面だけ。読み終えたら、読む仕事が解いたパスと読んだ中身で決め直す: [`DocumentView::populate_file`]）
pub fn file_placeholder(path: PathBuf) -> Document {
    let language = crate::languages::detect(&path, "");
    Document::from_file(path, &DecodedFile::empty(), language, KnownDisk::Unknown)
}

/// 作り方
impl DocumentView {
    /// 空の無題のタブ
    pub fn untitled(
        config: AppConfig,
        host: Arc<dyn Host>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(config, host, Document::untitled(), text.into(), window, cx)
    }

    /// zz が作った中身（キーの台帳）を見せる、読むだけの無題のタブ（[`Document::disposable`]）
    pub fn disposable(
        config: AppConfig,
        host: Arc<dyn Host>,
        text: String,
        language: zz_core::syntax::Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let document = Document::disposable(language);
        Self::new(config, host, document, text.into(), window, cx)
    }

    /// 使い捨てのタブか（[`Document::is_disposable`]。閉じる前に確かめず、セッションに残さない）
    pub fn is_disposable(&self) -> bool {
        self.document.is_disposable()
    }

    /// 機微なタブか（[`Document::is_sensitive`]。今の言語が機微）
    pub fn is_sensitive(&self) -> bool {
        self.document.is_sensitive()
    }

    /// セッションに残すか（[`Document::keeps_in_session`]。使い捨てのタブと機微なタブは残さない）
    pub fn keeps_in_session(&self) -> bool {
        self.document.keeps_in_session()
    }

    /// 新しいファイルとして開いて、まだ保存していないタブか（[`Document::is_new_file`]）
    pub fn is_new_file(&self) -> bool {
        self.document.is_new_file()
    }

    /// 裏のスレッドでしている読み書き（[`Document::file_work`]）
    pub fn file_work(&self) -> Option<zz_core::app::document::FileWork> {
        self.document.file_work()
    }

    /// 最近開いたファイルに足すか（[`Document::remembers_as_recent`]）
    pub fn remembers_as_recent(&self) -> bool {
        self.document.remembers_as_recent()
    }

    /// 読み込み中と出す仮の画面: 付帯情報 `document` と空の中身で作る。読み終えたら、画面を作り直さずに、同じ画面へ
    /// 読んだものを入れる（[`Self::populate_file`]・[`Self::populate_restored`]）。読み込みを始めるのは呼び出し側
    /// （[`Self::start_loading`]）
    pub fn placeholder(
        config: AppConfig,
        host: Arc<dyn Host>,
        document: Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(config, host, document, SharedString::default(), window, cx)
    }

    /// 読み込んだファイル（`disk` は読む前に取ったディスクの印。新しいファイルなら [`KnownDisk::Absent`] と空の中身）。
    /// 裏で読むときと同じく、仮の画面を作って読み込みを始め、その場で中身を入れる
    pub fn file(
        config: AppConfig,
        host: Arc<dyn Host>,
        path: PathBuf,
        loaded: DecodedFile,
        disk: KnownDisk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = file_placeholder(path.clone());
        let mut this = Self::placeholder(config, host, placeholder, window, cx);
        this.start_loading(window, cx);
        this.populate_file(path, loaded, disk, None, window, cx);
        this
    }

    /// 保存しておいた付帯情報とテキストから戻す（テキストはセッションから読んだものを写さずに渡す）。裏で読むときと
    /// 同じく、残した付帯情報と空の中身で仮の画面を作って読み込みを始め、その場で中身を入れる
    pub fn restored(
        config: AppConfig,
        host: Arc<dyn Host>,
        document: Document,
        text: Arc<str>,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = Document::restore(document.snapshot(), "");
        let mut this = Self::placeholder(config, host, placeholder, window, cx);
        this.start_loading(window, cx);
        this.populate_restored(document, text, cursor, None, window, cx);
        this
    }

    fn new(
        config: AppConfig,
        host: Arc<dyn Host>,
        document: Document,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let _span = crate::instrument::span("document.new");
        let column_colors = ColumnColors::current(&config, cx);
        let field_tints = FieldTints::current(cx);
        let state = editor::new_state(
            &config,
            &document,
            &column_colors,
            field_tints,
            text,
            window,
            cx,
        );
        let (find, find_subscriptions) = FindBarView::new(window, cx);
        let (command_line, command_line_subscription) = command_line::create(window, cx);
        // 配色（OS の外観の明るい / 暗いやテーマ）が変わったら、列の色を合わせる（プレビューのコードブロックも。
        // 変更箇所の印は、印の色が変わったときだけ出し直す）
        let theme_changed = cx.observe_global_in::<Theme>(window, |this, window, cx| {
            this.sync_language(cx);
            this.sync_preview(window, cx);
            this.change_marks.sync_colors(&this.document, cx);
            this.records.sync_colors(cx);
            this.sync_find_ruler(cx);
        });
        let focus = FocusState::new(cx);
        let focus_lost = Self::stop_jumping_on_focus_out(&focus.holder, window, cx);
        let ruler = {
            let view = cx.entity().downgrade();
            let on_press: ruler::OnPress = Rc::new(move |target, window, cx| {
                let _ = view.update(cx, |this, cx| this.press_ruler(target, window, cx));
            });
            ruler::RulerView::new(&state, on_press, cx)
        };
        let subscriptions = Self::watch_editor(&state, window, cx)
            .into_iter()
            .chain(find_subscriptions)
            .chain([command_line_subscription, theme_changed, focus_lost])
            .collect();
        let mut this = Self {
            text_copy: TextCopy::default(),
            selection_summary: SummaryMemo::default(),
            status_position: PositionMemo::default(),
            status_measure: Rc::default(),
            applied: Applied::new(&config, &document, column_colors, field_tints),
            history: edit_history::EditRecorder::new(state.read(cx).text().clone()),
            vim: VimSide::new(
                document.vim_settings(&config, crate::registry::leader(&config)),
                command_line,
                cx.background_executor().clone(),
            ),
            focus,
            selection: SelectionWatch::default(),
            cursor: Blink::new(cx.background_executor().now()),
            invisibles: InvisibleMarks::new(&state, cx),
            change_marks: ChangeMarksView::new(
                &state,
                &host,
                document.location(),
                state.read(cx).text().len(),
                ruler.changes(),
                cx,
            ),
            ruler,
            records: records::RecordsView::new(state.clone(), cx),
            guide_bar: guide_bar::GuideBarView::new(state.clone()),
            field_edit: field_edit::FieldEditView::new(window, cx),
            match_marks: MatchMarks::new(&state, cx),
            notices: Notices::default(),
            key_guide: KeyGuideBand::default(),
            status_bar_owner: StatusBarOwner::Own,
            file_mode: None,
            git: GitStatus::default(),
            queued_save: None,
            in_flight: None,
            stamp_check: external_change::StampCheck::Idle,
            write_watches: Vec::new(),
            find,
            layout_watch: editor::LayoutWatch::default(),
            body: Body::Text,
            config,
            host,
            document,
            editor: state,
            _subscriptions: subscriptions,
        };
        this.start(window, cx);
        this
    }

    /// エディタコンポーネントの知らせ（テキスト・フォーカス・状態の変化）と、キーを受け取る
    fn watch_editor(
        state: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 4] {
        let weak = cx.entity().downgrade();
        [
            cx.subscribe_in(state, window, |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => this.text_changed(window, cx),
                    // Insert モード以外でエディタをクリックしてフォーカスが移ったら、取り戻す
                    InputEvent::Focus if !this.typing_directly() => {
                        this.sync_focus(window, cx);
                    }
                    _ => {}
                }
                cx.notify();
            }),
            // 範囲つきの変化の知らせ（`InputEvent::Change` の直前に届く）を、元に戻す履歴に記録する
            cx.subscribe(state, |this, state, event: &InputEditsEvent, cx| {
                this.record_direct_edit(event.edits(), cx);
                this.record_notice(event.edits());
                this.history.edited_at(state.read(cx).cursor());
            }),
            // エディタコンポーネントの状態が変わったら、Vim の外で選択が変わっていないかを見て、ブロックカーソルを描き直す
            cx.observe_in(state, window, |this, _, window, cx| {
                this.editor_changed(window, cx);
            }),
            // エディタコンポーネントより先にキーを受け取る。ここで止めたキーはエディタコンポーネントに届かず、文字も入らない
            cx.intercept_keystrokes(move |event, window, cx| {
                let Some(this) = weak.upgrade() else { return };
                let handled = this.update(cx, |this, cx| this.handle_key(event, window, cx));
                if handled {
                    cx.stop_propagation();
                }
            }),
        ]
    }

    /// 作った直後: Vim と付帯情報に知らせ、表示の設定を合わせる（ファイルのタブのアクセス権は、読んだものを入れる
    /// ときに読む: [`Self::populate`]）
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // エディタコンポーネントは自分にフォーカスがあるときしか選択を描かない。Insert 以外ではフォーカスを
        // 置き場所に移すので、そこにフォーカスがあるときも選択（Visual・マウス）を描かせる
        let holder = self.focus.holder.clone();
        self.editor
            .update(cx, |state, cx| state.set_selection_focus(Some(holder), cx));
        self.send_to_vim(Event::Activated, window, cx);
        self.document
            .note_text(&RopeText(self.editor.read(cx).text()));
        self.send_document(DocumentEvent::CursorMoved(0), window, cx);
        self.sync_view_options(window, cx);
        self.tell_weight(cx);
        self.refresh_git(window, cx);
    }
}

/// 読み込み中のタブ（仮の画面）に、読んだものを入れる
impl DocumentView {
    /// 読んだファイルを入れる（[`Self::populate`]。言語はパスと中身で決める。パスは字面と、読む仕事が解いて表に覚えた
    /// 解いたパスで当て、ファイルシステムには触らない。カーソルは `position` がなければ先頭）
    pub fn populate_file(
        &mut self,
        path: PathBuf,
        loaded: DecodedFile,
        disk: KnownDisk,
        position: Option<zz_core::cli::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = crate::languages::detect(&path, &loaded.text);
        let read = Document::from_file(path, &loaded, language, disk);
        let text = Arc::from(loaded.text.into_inner());
        self.populate(read, text, 0, position, window, cx);
    }

    /// 戻したタブの付帯情報 `document` とテキストを入れる（[`Self::populate`]。カーソルは `position` がなければ
    /// 残した `cursor`）。ファイルが機微な定義に当たるかを、今の言語の一覧で引き直して渡す（言語を選び直せるかに使う）
    pub fn populate_restored(
        &mut self,
        document: Document,
        text: Arc<str>,
        cursor: usize,
        position: Option<zz_core::cli::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.populate(document, text, cursor, position, window, cx) {
            return;
        }
        if let Some(detected) = self.detected_now(cx) {
            self.send_document(DocumentEvent::Redetected(detected), window, cx);
        }
    }

    /// 読み込み中のタブ（空の中身の仮の画面）に、読んだ中身 `text` を入れる（[`DocumentEffect::Populate`]）。
    ///
    /// 利用者の編集ではないので、元に戻す履歴は入れた中身から始め直す（空の中身へは戻れない。付帯情報も入れた中身を
    /// 最初の版にしている）。エディタコンポーネントは入れても変化を知らせないので、テキストから描く機能には自分で
    /// 配る。検索バーには、カーソルを置いてから画面が知らせる（[`DocumentView::populate`]）
    ///
    /// [`DocumentEffect::Populate`]: zz_core::app::document::DocumentEffect::Populate
    pub(super) fn populate_text(
        &mut self,
        text: std::sync::Arc<str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _span = crate::instrument::span("editor.populate");
        self.forget_text_copy();
        // ラベルジャンプの途中なら、やめる（候補が空の中身の所を指す）
        self.vim.machine.stop_label_jump();
        self.editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
        let rope = self.editor.read(cx).text().clone();
        self.history = edit_history::EditRecorder::new(rope);
        // 改行で終わっているかを、付帯情報が追う（保存で終わりの改行を戻す）
        self.document
            .note_text(&RopeText(self.editor.read(cx).text()));
        self.distribute_text(window, cx);
    }

    /// 読んだもので作った付帯情報 `read` と中身 `text` を入れる。画面を作り直さないので、Vim のモード・打ちかけの
    /// キー・開いているコマンドライン・検索バー・フォーカスはそのまま続く。中身で決まるもの（言語・重さ・折り返し・
    /// 色付け・表・プレビュー）は付帯情報が決め直す（[`DocumentEvent::Opened`]）。
    ///
    /// カーソルは、位置 `position`（起動の引数の `ファイル:行`）があればそこ、なければ `cursor`（文字の境目に丸める）。
    /// そのあとで Vim に知らせ（[`Self::vim_text_populated`]）、検索バーに一致を選び直してもらい、表表示なら表の
    /// カーソルをそのセルへ動かし、カーソルを見せる。開く読み込みの途中でなければ（仮の画面でない・もう入れた）、
    /// 何もせずに `false`
    fn populate(
        &mut self,
        read: Document,
        text: Arc<str>,
        cursor: usize,
        position: Option<zz_core::cli::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.document.is_opening() {
            log::debug!("document.populate_skipped reason=not_opening");
            return false;
        }
        let _span = crate::instrument::span("document.populate");
        let event = DocumentEvent::Opened {
            document: Box::new(read),
            text: zz_core::user_text::UserText::new(text),
            cursor,
        };
        self.send_document(event, window, cx);
        log::debug!(
            "document.populated bytes={} generation={}",
            self.editor.read(cx).text().len(),
            self.document.generation()
        );
        let cursor = match position {
            Some(position) => {
                let text = RopeText(self.editor.read(cx).text());
                let offset = zz_core::cli::offset_at(&text, position);
                self.select(offset..offset, cx);
                offset
            }
            None => self.editor.read(cx).cursor(),
        };
        self.vim_text_populated(cursor, window, cx);
        self.send_find(FindEvent::TextPopulated, window, cx);
        self.table_follow_editor(window, cx);
        self.reveal_cursor(cx);
        self.log_weight(cx);
        self.refresh_file_mode(cx);
        cx.notify();
        true
    }
}

#[cfg(test)]
thread_local! {
    /// このスレッドで、テキストの変化の知らせを受けて、配る前に履歴を追いつかせた回数（配るときに追いつかせて
    /// いないかを数える）
    static CATCH_UPS_BEFORE_DISTRIBUTING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// このスレッドで、テキストの変化の知らせを受けて、配る前に履歴を追いつかせた回数
#[cfg(test)]
pub(crate) fn catch_ups_before_distributing() -> usize {
    CATCH_UPS_BEFORE_DISTRIBUTING.with(std::cell::Cell::get)
}

/// 起きたことを機能に配る
impl DocumentView {
    /// テキストが変わった。前に配ったときと同じ版（同じテキスト）なら配らない（`:norm` は行ごとに変化の知らせが
    /// 来るが、全部の行を当ててから届くので、配るのは 1 回）
    fn text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _span = crate::instrument::span("document.text_changed");
        // 版が同じならテキストも同じ、に頼って省くので、省く前に記録し損ねた編集を記録する（省かないときは追いつかせ
        // ない。追いつかせるには、今のテキストと履歴の写しを比べる手間がかかる）
        if self.history.unchanged_since_distributed() {
            #[cfg(test)]
            CATCH_UPS_BEFORE_DISTRIBUTING.with(|count| count.set(count.get() + 1));
            self.catch_up_history(cx);
        }
        let Some(revision) = self.history.revision_to_distribute() else {
            return;
        };
        // 先に付帯情報に知らせて版を上げる。そのあとで全文を借りる表の索引・検索バー・不可視文字が、
        // 新しい版の写しを 1 つだけ作って共有する
        self.forget_text_copy();
        // ラベルジャンプの途中なら、やめる（候補が古いテキストの所を指す。選択が動かない変更では Vim は気づかない）
        self.vim.machine.stop_label_jump();
        // 改行で終わっていたテキストを空にしたかを、付帯情報が追う（保存で終わりの改行を戻す）
        self.document
            .note_text(&RopeText(self.editor.read(cx).text()));
        self.send_document(DocumentEvent::TextChanged(revision), window, cx);
        self.distribute_text(window, cx);
        self.send_find(FindEvent::TextChanged, window, cx);
    }

    /// テキストが変わったことを、テキストから描く機能（表・プレビュー・不可視文字・変更箇所の印・固定長のレコードの
    /// バー・項目の入力欄）に配る。付帯情報と検索バーには、呼び出し側が知らせる（テキストが変わったときと、読み込み中の
    /// タブに中身を入れたときで、知らせ方が違う）
    fn distribute_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table_text_changed(window, cx);
        self.preview_text_changed(cx);
        if self.invisibles.is_shown() {
            let view = cx.entity().downgrade();
            self.invisibles.mark(view, &self.config.invisibles, cx);
        }
        let len = self.editor.read(cx).text().len();
        self.change_marks
            .send(ChangeMarksEvent::TextChanged { len }, &self.document, cx);
        self.records.text_changed(cx);
        self.guide_bar.text_changed(cx);
        if self.field_edit.is_open() {
            self.send_field_edit(FieldEditEvent::TextChanged, window, cx);
        }
    }

    /// エディタコンポーネントの状態が変わった（選択・スクロール・テキスト）
    fn editor_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // テキストを変えずに Vim の外で動いたか（Vim が置いたカーソルは除く: `A` で行末へ動いて入る）
        let (moved, outside) = {
            let state = self.editor.read(cx);
            let outside = !self.selection.placed(&state.selected_range());
            let moved = self
                .history
                .moved(state.cursor(), state.text())
                .filter(|_| outside);
            (moved, outside)
        };
        // エディタコンポーネントがキーで自分で動かしたカーソル（Vim を使わないときの矢印・打った字）も、上下に
        // 余白を空けて見せる。マウスで動かしているときは、指している所をずらさない。zz が置いた選択は、置いたほうが
        // 決める（Vim のキーなら `send_to_vim`、検索バーなら `send_find`、元に戻す・やり直すなら `undo_or_redo` が
        // 空ける）
        let reveals = outside && !self.focus.mouse_pressed();
        self.check_selection(window, cx);
        if let Some(from) = moved {
            self.moved_while_typing(from, cx);
        }
        if reveals {
            self.reveal_cursor(cx);
        }
        self.sync_cursor(cx);
        // カーソルや改行の記号はエディタコンポーネントの配置から描くので、スクロールなどでも描き直す
        cx.notify();
    }

    /// このタブを選んだ: モードに合わせてフォーカスを置く
    pub fn on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_focus(window, cx);
        self.restart_key_guide();
        self.returned(window, cx);
        self.wrap_when_selected(window, cx);
    }

    /// ほかのタブを選んで、このタブを離れた: Visual モードなら抜ける（Vim の `gt` `gT` と同じく Normal モードに戻り、
    /// カーソルは動かしていた側の端に置く。抜ける前の選択は `gv` のために Vim が覚える）。Insert モードの `Ctrl-O`
    /// から入った Visual モードなら、Esc で抜けたときと同じく Insert モードへ戻る（カーソルは端のまま。戻って
    /// 打つ分は、抜ける Esc までの 1 段）。
    /// `gt` で離れたときは、Vim がもう抜けているので何もしない。表表示なら、表に知らせて表の選択をやめる（表の `gt` と
    /// 同じ。テキストの Vim はいつも Normal モード）。プレビューでは、テキストの Vim はいつも Normal モードなので何もしない
    pub fn on_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wrap_when_left();
        if self.table_left(window, cx) {
            return;
        }
        let Some(head) = self.active_vim().and_then(Vim::visual_head) else {
            return;
        };
        self.drop_visual_outside_vim(|vim, text| vim.drop_visual_for_tab(text), cx);
        let cursor = {
            let text = RopeText(self.editor.read(cx).text());
            let head = zz_core::text::floor_char_boundary(&text, head);
            if self.vim.mode() == ModeKind::Normal {
                zz_core::vim::clamp_normal(&text, head)
            } else {
                head
            }
        };
        self.place_cursor(cursor, cx);
        log::debug!("vim.visual_left by=tab_switch");
        cx.notify();
    }

    /// タブやウインドウに戻ってきた。ほかのところでファイルを書き換えた・コミットした・コピーしたかもしれないので
    /// 読み直す（ファイルは、ほかで書き換えられていれば）。
    /// カーソルの点滅も始めから数え直す（動かさずにいて点滅をやめていても、戻ってきたらまた点滅する）
    pub fn returned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_disk(window, cx);
        self.cursor.forget();
        self.sync_cursor(cx);
        self.refresh_git(window, cx);
        self.read_clipboard(window, cx);
    }

    /// 入力欄（検索・置換・絞り込み）の案内を入れ直す（設定を読み直して言語が変わったかもしれないとき）
    fn label_inputs(&self, label: Translate, window: &mut Window, cx: &mut App) {
        self.find.label_inputs(label, window, cx);
        if let Some(pane) = self.body.table() {
            pane.update(cx, |pane, cx| pane.label_inputs(label, window, cx));
        }
    }
}

/// ルーラー（スクロールバーの溝）の検索バーの一致のマーク
impl DocumentView {
    /// 検索バーの一致を、ルーラーのマークにそろえる（色は本文の一致の塗りと同じ）。プレビューの一致は描いた文字の
    /// 位置で、テキストの位置ではないので出さず、閉じたときに放すだけ（隠したエディタのマークは、テキストに戻って
    /// 数え直したときに出し直す）
    fn sync_find_ruler(&mut self, cx: &mut App) {
        if self.shows_preview() {
            if !self.find.is_open() {
                self.ruler.clear_matches();
            }
            return;
        }
        let color = cx.theme().warning.opacity(match_marks::FOUND_ALPHA);
        self.find.sync_ruler(&self.ruler, color);
    }
}

/// 入力欄の案内をテストで確かめる
#[cfg(test)]
impl DocumentView {
    fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        let mut placeholders = self.find.placeholders(cx);
        if let Some(pane) = self.body.table() {
            placeholders.extend(pane.read(cx).placeholders(cx));
        }
        placeholders
    }

    /// 案内を目印の文に置き換える（設定を読み直したときに入れ直されるかを確かめる）
    fn overwrite_placeholders(&self, window: &mut Window, cx: &mut App) {
        self.label_inputs(|_| "stale", window, cx);
    }
}

/// 外から読むもの
impl DocumentView {
    /// テストが読む、Vim のモード（Vim を使わないときも状態機械のモード）
    #[cfg(test)]
    pub fn vim_mode(&self) -> zz_core::vim::ModeKind {
        self.vim.mode()
    }

    /// テストが読む、Vim の打ちかけのキー（モードの表示の右に出す。`Ctrl-O` のコマンドの待ちの `(insert)` など）
    #[cfg(test)]
    pub fn vim_pending_keys(&self) -> String {
        self.vim.machine.pending_keys()
    }

    /// テストが読む、検索バーを開いているか
    #[cfg(test)]
    pub fn find_bar_state(&self) -> zz_core::app::find::BarState {
        self.find.machine().state()
    }

    /// テストが読む、検索バーのフォーカスのある欄（`"pattern"` か `"replacement"`）と、2 つの欄の中身（検索語・
    /// 置換文字列）
    #[cfg(test)]
    pub fn find_fields(&self, window: &Window, cx: &App) -> (Option<&'static str>, String, String) {
        self.find.fields(window, cx)
    }

    /// テストが読む、検索バーの一致の数と、選んでいる一致の番号
    #[cfg(test)]
    pub fn find_matches(&self) -> (usize, Option<usize>) {
        let machine = self.find.machine();
        (machine.matches().len(), machine.current())
    }

    /// テストが読む、カーソルの点滅を数え始めた時
    #[cfg(test)]
    pub fn blink_started(&self) -> std::time::Instant {
        self.cursor.started()
    }

    /// テストが失敗したときに読む、今の状態の要約（モード・カーソル・選択・見えている行・表・知らせ・テキスト）
    #[cfg(test)]
    pub fn summary(&self, cx: &App) -> String {
        let state = self.editor.read(cx);
        let text = state.text().to_string();
        let cursor = state.cursor();
        let before = text.get(..cursor).unwrap_or_default();
        let line = before.matches('\n').count();
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count();
        let visible = state
            .visible_row_range()
            .map_or_else(|| "-".to_string(), |rows| format!("{rows:?}"));
        let table = self.table_cursor(cx).map_or_else(
            || "-".to_string(),
            |(row, column)| format!("{row}:{column}"),
        );
        let message = self.notices.text().unwrap_or_default();
        let error = if self.notices.shows_error() {
            " (error)"
        } else {
            ""
        };
        format!(
            "mode={:?} cursor={cursor} (line {line}, column {column}) selection={:?} visible={visible} \
             table={table} message={message:?}{error}\ntext={text:?}",
            self.shown_mode(cx),
            state.selected_range(),
        )
    }

    /// Vim のキーで動かしているなら、Vim の状態機械（[`KeyStyle::Plain`] なら `None`）。
    ///
    /// タブの画面がキーの流儀で分けるのはここだけにする（流儀が変わったかを見る `set_config` と、表に流儀を渡す所を除く）。
    /// Vim を使わないときも状態機械はあるが、そのモード・打ちかけのキー・検索の強調・Visual の端は見せも使いもせず、
    /// Normal に戻すこともしない（このメソッドを通して読む）
    fn active_vim(&self) -> Option<&Vim> {
        match self.config.keymap {
            KeyStyle::Vim => Some(&self.vim.machine),
            KeyStyle::Plain => None,
        }
    }

    /// Vim のキーで動かしているなら、そのモード（[`KeyStyle::Plain`] なら `None`）
    fn active_vim_mode(&self) -> Option<ModeKind> {
        self.active_vim().map(Vim::mode)
    }

    /// 行・列（1 始まり）にカーソルを置き、上下に 3 段を空けて見せる（開いたばかりで、まだ描いていなければ
    /// 描いたあとに）。範囲の外は端に丸める
    pub fn go_to_position(
        &mut self,
        position: zz_core::cli::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = zz_core::cli::offset_at(&RopeText(self.editor.read(cx).text()), position);
        // Normal モードなら、置ける位置（行の最後の文字）に直る。Vim が OFF なら行の終わりに置ける
        self.place_cursor_outside_vim(offset, window, cx);
        self.reveal_cursor(cx);
        // 表で開いたなら、置いたカーソルのセルへ
        self.table_follow_editor(window, cx);
        cx.notify();
    }

    /// 開いているファイル（無題のタブなら `None`）
    pub fn path(&self) -> Option<&std::path::Path> {
        self.document.path()
    }

    /// タブやウインドウのタイトル
    pub fn title(&self, cx: &App) -> String {
        self.tab_name(cx).render(crate::i18n::language())
    }

    /// タブの名前（訳す前。無題のタブの行は切り詰めていない: タブバーは幅で切る）
    pub fn tab_name(&self, cx: &App) -> TabName {
        self.document.title(&RopeText(self.editor.read(cx).text()))
    }

    /// 今の版の全文。版が同じなら前と同じ写し（同じ `Arc`）を貸すので、何度呼んでも写すのは版ごとに 1 回。
    /// 全文を 1 つの文字列で使う処理（セッション・表・不可視文字・検索バー・保存・差分）は、ここから借りる
    pub fn text(&self, cx: &App) -> Arc<str> {
        self.text_copy
            .get(self.document.generation(), self.editor.read(cx).text())
    }

    /// 写しと、テキストから数えた選択の要約とステータスバーの行と列の覚えを捨てる。テキストが変わったとき、Shell が
    /// エディタのテキストを変えたときに呼ぶ（版は変化の知らせが届いてから上がるので、それまでに借りる人に古い写しを貸さない）
    fn forget_text_copy(&self) {
        self.text_copy.forget();
        self.selection_summary.forget();
        self.status_position.forget();
    }

    /// 保存していない変更があるか（タブの印に使う）
    pub fn has_unsaved_changes(&self) -> bool {
        self.document.changes() == Changes::Unsaved
    }

    /// 読み取り専用か（タブの印に使う）
    pub fn is_read_only(&self) -> bool {
        self.document.access() == Access::ReadOnly
    }

    /// タブを閉じる前に確かめるか
    pub fn close_check(&self, cx: &App) -> CloseCheck {
        self.document
            .close_check(&RopeText(self.editor.read(cx).text()))
    }

    /// ウインドウを閉じる・終了する前に確かめるか（[`Document::quit_check`]。セッションに残るタブは確かめない）
    pub fn quit_check(&self, cx: &App) -> CloseCheck {
        self.document
            .quit_check(&RopeText(self.editor.read(cx).text()))
    }

    /// 次に起動したときのために保存しておく中身（付帯情報・テキスト・カーソルの位置）。
    /// テキストは無題のタブと保存していないファイルだけ。エディタコンポーネントの Rope の clone（O(1)）を渡し、
    /// 画面のスレッドでは全文を写さない（書くのは裏のスレッドで、塊ごとに流す）。
    /// 版（この画面の番号と文書の世代）を添え、前に書いたときから本文が変わっていなければ書き直させない
    pub fn session_parts(&self, cx: &App) -> (Snapshot, Option<crate::host::SessionText>, usize) {
        use crate::host::{SessionText, TextVersion};
        let snapshot = self.document.snapshot();
        let keep_text =
            snapshot.location == Location::Untitled || snapshot.changes == Changes::Unsaved;
        let editor = self.editor.read(cx);
        let text = keep_text.then(|| {
            let version = TextVersion {
                view: self.editor.entity_id().as_u64(),
                generation: self.document.generation(),
            };
            SessionText::live(editor.text().clone(), version)
        });
        (snapshot, text, editor.cursor())
    }

    /// 裏で保存を書いている間に終了する・ウインドウを閉じるときに残す中身（[`Self::session_parts`] と同じだが、
    /// 保存していない変更として本文ごと残す）。書き終える前にプロセスが終わると、ファイルが書きかけになりうるため
    pub fn session_parts_while_writing(
        &self,
        cx: &App,
    ) -> (Snapshot, Option<crate::host::SessionText>, usize) {
        use crate::host::{SessionText, TextVersion};
        let (mut snapshot, text, cursor) = self.session_parts(cx);
        snapshot.changes = Changes::Unsaved;
        let text = text.or_else(|| {
            let version = TextVersion {
                view: self.editor.entity_id().as_u64(),
                generation: self.document.generation(),
            };
            Some(SessionText::live(
                self.editor.read(cx).text().clone(),
                version,
            ))
        });
        (snapshot, text, cursor)
    }

    /// 本文が 0 文字か（写さずに長さで答える）
    pub fn is_text_empty(&self, cx: &App) -> bool {
        self.editor.read(cx).text().len() == 0
    }

    /// エディタコンポーネントの状態（差分ビューアが左右のスクロールをそろえるのに使う）
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// このタブの入力欄（本文・Vim のコマンドライン・検索バー・表のセル / 絞り込み / 並べ替え）のどれかが、
    /// フォーカスを持って変換中か（日本語入力などで確定前の文字がある）。ウインドウの Shift 2 回の見張りが、
    /// 変換中の Shift を数えないために見る
    pub fn is_composing(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        let composing =
            |focus: gpui_kit::FocusHandle, marked: bool| marked && focus.is_focused(window);
        let editor = self.editor.read(cx);
        let command_line = self.vim.command_line.read(cx);
        composing(editor.focus_handle(cx), editor.is_composing())
            || composing(command_line.focus_handle(cx), command_line.is_composing())
            || self.find.is_composing(window, cx)
            || self.table_is_composing(window, cx)
            || self.field_edit.is_composing(window, cx)
    }

    /// 折り返しているか
    pub fn soft_wraps(&self) -> bool {
        self.document.soft_wraps(&self.config)
    }

    /// 折り返しを決める（差分を左右に並べるときは、行の高さをそろえるために折り返さない）
    pub fn set_soft_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        let toggle = if wrap { Toggle::On } else { Toggle::Off };
        self.send_document(
            DocumentEvent::SetOption(VimOption::Wrap, toggle),
            window,
            cx,
        );
    }
}

impl Render for DocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = crate::instrument::span("document.render");
        self.schedule_notice_clear(cx);
        self.send_os_notices(cx);
        let find_bar = self.find.render(cx);
        let filter_bar = self.render_filter_bar(cx);
        let sort_bar = self.render_sort_bar(cx);
        let ex_bar = self.render_ex_bar(cx);
        let status_bar = (self.status_bar_owner == StatusBarOwner::Own)
            .then(|| self.render_status_bar(window, cx));
        let (top_margin, body, overlays) = self.render_body(window, cx);
        let guide_bar = self.render_guide_bar(cx);
        // 本文の場所: 上の余白・本文・本文に重ねて描くもの・キーガイドの帯。GPUI はあとの子を上に描くので、帯は
        // いちばんあとに置き、本文の場所の上の端か下の端に重ねる（本文の行は動かさない）
        let body_area = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .children(top_margin)
            .children(body)
            .children(overlays)
            .children(self.render_key_guide(window, cx));
        let root = v_flex()
            .size_full()
            .relative()
            .track_focus(&self.focus.holder);
        // 表表示のときだけ効くショートカット（コピーなど）と、プレビューのときだけ効くキーのための文脈
        let root = match self.body {
            Body::Table { .. } => root.key_context(TABLE_CONTEXT),
            Body::Preview(_) => root.key_context(PREVIEW_CONTEXT),
            Body::Text | Body::DiffListing(_) => root,
        };
        let root = Self::with_mouse_tracking(root, cx);
        let root = Self::with_edit_actions(root, cx);
        let root = self.with_ignored_edit_notice(root, cx);
        let root = Self::with_table_actions(root, cx);
        Self::with_feature_actions(root, cx)
            .children(find_bar)
            .children(filter_bar)
            .children(sort_bar)
            .child(body_area)
            .children(guide_bar)
            .children(status_bar)
            .children(ex_bar)
    }
}

impl DocumentView {
    /// 本文の場所に出すもの: 上の余白・本文（エディタか表）・本文に重ねて描くもの。
    /// 本文に重ねるもの（検索の印・差分の印・改行の記号・選択の角・カーソル・ラベルジャンプのラベル）は、テキストと
    /// 差分の一覧でだけ描く
    fn render_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Div>, Option<AnyElement>, Vec<AnyElement>) {
        // 本文の右クリックメニュー（読み取り専用のタブでは、テキストを変える項目を選べなくする）
        let read_only = self.document.access() == Access::ReadOnly;
        let editor = self
            .render_editor(cx)
            .context_menu(body_menu::body_menu(read_only));
        // 表表示とプレビューでは、エディタは下に隠れていて溝は見えないので、溝のマークを描かない
        self.ruler.set_visibility(match self.body {
            Body::Table { .. } | Body::Preview(_) => ruler::Visibility::Hidden,
            Body::Text | Body::DiffListing(_) => ruler::Visibility::Shown,
        });
        match self.body {
            // 表表示なら、本文の場所に表を出す（エディタは表の下に隠して描く）
            Body::Table { .. } => (None, self.render_table(editor, cx), Vec::new()),
            // プレビューなら、本文の場所にプレビューを出す（エディタはプレビューの下に隠して描く）
            Body::Preview(_) => (None, self.render_preview(editor, cx), Vec::new()),
            Body::Text | Body::DiffListing(_) => {
                // 伏せているレコードの形は、スペースとタブの記号と伏せる重ね描きの両方が要る（描くたびに 1 回だけ写す）
                let masking = records::masking_layout(&self.document)
                    .cloned()
                    .map(Rc::new);
                let overlays = [
                    Some(Self::watch_layout(cx)),
                    self.watch_change_mark_presses(cx),
                    self.restyle_editor(window, cx),
                    self.render_match_marks(window, cx),
                    self.render_diff_marks(window, cx),
                    self.invisibles.render_newline_marks(
                        &self.editor,
                        &self.config.invisibles,
                        window,
                        cx,
                    ),
                    self.invisibles.render_blank_marks(
                        &self.editor,
                        &self.config.invisibles,
                        masking.clone(),
                        window,
                        cx,
                    ),
                    self.records.render_masks(
                        masking,
                        self.applied.fade_is_plugged(),
                        self.corner_ground(cx),
                        window,
                        cx,
                    ),
                    self.render_selection_corners(window, cx),
                    placed_cursors::render(self.active_vim(), &self.editor, window, cx),
                    self.render_cursor(window, cx),
                    self.render_label_jump(window, cx),
                ];
                // タブバーと本文の 1 行目の間に少し余白を置く
                let top_margin = div().h(px(6.)).flex_none().bg(editor_background(cx));
                (
                    Some(top_margin),
                    Some(
                        // エディタコンポーネントの配置と描画（中にスパンを置けないので外から測る）
                        crate::instrument::element::timed(
                            editor,
                            "editor.prepaint",
                            "editor.paint",
                        )
                        .into_any_element(),
                    ),
                    overlays.into_iter().flatten().collect(),
                )
            }
        }
    }

    /// 検索・同じ語を選ぶ・JSON の整形・表示の切り替え・キーガイド・変更の間を動くアクションを受ける
    fn with_feature_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            // 差分の一覧は一覧の変更の間、テキストは変更箇所の印の間を動く（表・プレビューでは動かない）
            .on_command(cx.listener(|this, _: &NextDiffChange, window, cx| {
                this.jump_to_change(Direction::Forward, window, cx);
            }))
            .on_command(cx.listener(|this, _: &PreviousDiffChange, window, cx| {
                this.jump_to_change(Direction::Backward, window, cx);
            }))
            .on_command(cx.listener(Self::open_find))
            .on_command(cx.listener(Self::open_replace))
            .on_command(cx.listener(Self::close_find))
            .on_command(cx.listener(Self::find_next))
            .on_command(cx.listener(Self::find_previous))
            .on_command(cx.listener(Self::use_selection_for_find))
            .on_command(cx.listener(Self::select_next_occurrence))
            .on_command(cx.listener(Self::revert_change))
            .on_command(cx.listener(Self::open_field_edit))
            // 変更箇所の印の右クリックのメニュー（押した印の行を値に持つので、コマンドの表の外）
            .on_action(cx.listener(Self::open_diff_here))
            .on_action(cx.listener(Self::revert_change_here))
            .on_command(cx.listener(Self::toggle_soft_wrap))
            .on_command(cx.listener(Self::toggle_line_numbers))
            .on_command(cx.listener(Self::toggle_invisibles))
            .on_command(cx.listener(Self::toggle_highlight))
            .on_command(cx.listener(Self::toggle_field_masking))
            .on_command(cx.listener(Self::toggle_read_only))
            .on_command(cx.listener(Self::toggle_preview))
            .on_command(cx.listener(Self::toggle_key_guide))
    }
}

/// 固定長のレコードの項目の入力欄（`field_edit`）の入口と、返った依頼（`FieldEditEffect`）の解釈器
impl DocumentView {
    /// コマンド: カーソル（描いているカーソル）の項目の入力欄を開く。もう開いていれば、入力欄にフォーカスを置き直す。
    /// レコードの言語のテキストで、読み取り専用・プレビューの間は開かずに知らせる（レコードでなければ、そう知らせる）
    fn open_field_edit(
        &mut self,
        _: &EditRecordField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.field_edit.is_open() {
            self.field_edit.focus(window, cx);
            return;
        }
        let records =
            self.document.language().records().is_some() && matches!(self.body, Body::Text);
        if records && self.admit_edit(cx) == Verdict::Block {
            return;
        }
        let cursor = self.shown_cursor(cx);
        self.send_field_edit(FieldEditEvent::Open { cursor }, window, cx);
    }

    /// 項目の入力欄に起きたことを渡し、返った依頼を順に当てる。読むのはエディタコンポーネントの Rope（全文を写さない）
    fn send_field_edit(
        &mut self,
        event: FieldEditEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = self.document.language().clone();
        let layout = language
            .records()
            .filter(|_| matches!(self.body, Body::Text));
        // 桁は、このファイルの符号の表で数える（外字のある行でも開ける。帯の印・保存の確かめと同じ数え方）
        let codes = self.document.code_widths();
        let effects = self.field_edit.handle(
            event,
            &language,
            layout,
            &RopeText(self.editor.read(cx).text()),
            &codes,
        );
        // 開いた項目が伏せる項目なら、値を入れる前に伏せ字にする（閉じたら戻す）
        self.field_edit
            .sync_masking(records::masking_layout(&self.document), window, cx);
        let reason = field_edit::close_reason(event, &effects);
        for effect in effects {
            match effect {
                FieldEditEffect::OpenInput { value } => {
                    if self.field_edit.show(&value, window, cx) {
                        log::debug!("records.field_edit_opened");
                    } else {
                        // 入力欄が字を落とした（Core が制御文字のある値を先に断るので、ふつうは起きない）。確定すると
                        // 値が変わるので開かない
                        self.send_field_edit(FieldEditEvent::Cancelled, window, cx);
                        self.notify_field_edit(FieldEditNotice::Refused(
                            EditRefusal::ControlCharacter,
                        ));
                    }
                }
                FieldEditEffect::Replace { range, text } => {
                    self.commit_field_edit(range, &text, window, cx);
                }
                FieldEditEffect::CloseInput => {
                    // 入力欄にフォーカスがあるときだけ本文へ戻す（ほかを押してフォーカスが外れたなら、そこに置いたまま）
                    let focused = self.field_edit.has_focus(window, cx);
                    self.field_edit.clear(window, cx);
                    if focused {
                        self.sync_focus(window, cx);
                    }
                    log::debug!("records.field_edit_closed reason={reason}");
                }
                FieldEditEffect::Notify(notice) => self.notify_field_edit(notice),
            }
        }
        cx.notify();
    }

    /// 項目の入力欄の知らせを出す。開けなかったわけは、決まった語でログにも書く
    fn notify_field_edit(&mut self, notice: FieldEditNotice) {
        if let Some(reason) = field_edit::refusal_reason(notice) {
            log::debug!("records.field_edit_refused reason={reason}");
        }
        self.show_notice(Shown::info(&field_edit::notice_message(notice)));
    }

    /// 確定した値で項目の範囲を置き換え（元に戻す 1 段。Insert モードで打っている途中なら、打った分と別の段）、
    /// カーソルを項目の頭に置く。置き方は JSON の整形のあとと同じ（Vim のキーで動かしているなら、Vim に置ける所へ
    /// 直してもらう。Visual モードは抜ける）。読み取り専用・プレビューなら当てない（知らせるのは `change_text`）
    fn commit_field_edit(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = range.start;
        let change = editor::TextChange::Replace { range, text };
        if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
            return;
        }
        let mut cursor = start;
        let vim_places = self.vim_places_cursor();
        if vim_places {
            cursor = self
                .vim
                .machine
                .off_trailing_line(&RopeText(self.editor.read(cx).text()), cursor);
        }
        self.place_cursor(cursor, cx);
        if vim_places {
            self.send_to_vim(Event::SelectionChanged, window, cx);
        }
        self.reveal_cursor(cx);
        log::debug!("records.field_edit_committed");
    }

    /// 開いている項目の入力欄を、言語の定義が開いたときと違う（読み直した・替えた）か、本文がテキストでなくなったら
    /// 閉じる（付帯情報に起きたことのたびに呼ばれる）
    fn close_stale_field_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .field_edit
            .left_behind(self.document.language(), &self.body)
        {
            self.send_field_edit(FieldEditEvent::LayoutChanged, window, cx);
        }
    }

    /// テストが読む、項目の入力欄を開いていて、入力欄にフォーカスがあるか
    #[cfg(test)]
    pub fn field_edit_focused(&self, window: &Window, cx: &App) -> bool {
        self.field_edit.is_open() && self.field_edit.has_focus(window, cx)
    }

    /// 案内バー（出さないタブなら `None`）。出す種類を決め直してから、描いているカーソルの所を描く。項目の入力欄を
    /// 開いていれば、中身を入力欄にする
    fn render_guide_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.guide_bar
            .place(&self.document, &self.body, self.config.window, cx);
        let cursor = self.shown_cursor(cx);
        let editing = self.field_edit.render_bar(
            self.document.language().records(),
            &self.document.code_widths(),
            cx,
        );
        self.guide_bar.render(&self.document, cursor, editing, cx)
    }
}
