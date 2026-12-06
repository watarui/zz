//! ウインドウが受ける Action（キー・メニュー・パレット・タブの画面から送られる）。
//!
//! 定義だけを置く。受け口は [`crate::workspace::Workspace`] の `Render`（と、機能ごとのモジュールの `*_actions`）。
//! 送る側にはタブの画面（`document_view` のステータスバー・右クリックメニュー・git のメニュー）もあるので、
//! どの画面にも属さない中立のモジュールに置く（タブの画面が上位のウインドウを知らずに済む）。
//!
//! 差分の見せ方の Action（[`ToggleDiffLayout`] など）もここに置く。受けるのは差分のタブ（`diff_view`）と、
//! AI のバーに埋め込む差分の一覧（`diff_rows`）の 2 つで、`diff_rows` はタブの画面（`document_view`）の部品なので、
//! 差分のタブ（タブの画面を使う上の層）に置くと依存が輪になる。
//!
//! タブの画面（`document_view`）が受ける Action と、タブの画面が付けるキーの文脈の名前も、ここに置く（受け口は
//! 機能ごとのモジュール）。コマンドの表（[`crate::registry`]）はこれらを使い、タブの画面は表から右クリックの
//! メニューを作るので、表をタブの画面より下の層に置くため。

use std::path::PathBuf;

gpui_kit::actions!(
    zz,
    [
        NewTab,
        /// AI とのチャットを始める新しいタブ（Markdown のスクラッチパッド）を開く
        NewChat,
        CloseTab,
        /// この起動の間に閉じた、ファイルのあるタブを開き直す（いちばん新しく閉じたものから）
        ReopenClosedTab,
        NextTab,
        PreviousTab,
        TogglePin,
        Save,
        SaveAs,
        OpenFile,
        /// コマンドパレットを開く / 閉じる
        TogglePalette,
        /// ファイルの検索（開いているタブ・最近使ったファイル・同じフォルダ）を開く / 閉じる
        ToggleFileFinder,
        /// テーマの選択を開く / 閉じる
        SelectTheme,
        /// 終了する（開いているものはセッションに書き出してから）
        Quit,
        /// 設定ファイルをタブで開く（なければひな形を作る）
        OpenSettings,
        /// ログファイルをタブで開く（開く前に、処理時間の集計を書き足す）
        OpenLog,
        /// キーの台帳（どのキーが何をするか・Neovim と同じか）を、読み取り専用の Markdown のタブで開く
        ShowKeys,
        /// テーマファイルを置くフォルダ（設定フォルダの `themes`）をファイルマネージャで開く
        OpenThemesFolder,
        /// 言語の定義ファイルを置くフォルダ（設定フォルダの `syntax`）をファイルマネージャで開く
        OpenSyntaxFolder,
        /// 保存されているファイルと比べる
        CompareWithSaved,
        /// 最後のコミット（git の HEAD）と比べる
        CompareWithHead,
        /// クリップボードと比べる
        CompareWithClipboard,
        /// 選んだファイルと比べる
        CompareWithFile,
        /// Vim の操作を ON / OFF にする（すべてのタブ。設定ファイルは書き換えない）
        ToggleVim,
        /// タブバーのスタイルを次のものにする（full → flexible → minimal。設定ファイルは書き換えない）
        CycleTabStyle,
        /// 選んでいるタブ以外（ピン留めしたものを除く）を閉じる
        CloseOtherTabs,
        /// 選んでいるタブより右（ピン留めしたものを除く）を閉じる
        CloseTabsToRight,
        /// 選んでいるタブのファイルのパスをクリップボードに入れる
        CopyPath,
        /// 選んでいるタブのファイルを Finder（ファイルマネージャ）で見せる
        RevealInFileManager,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectLastTab,
        /// 差分の並べ方（上下 / 左右）を切り替える
        ToggleDiffLayout,
        /// 差分を変更箇所だけにするか全行にするかを切り替える
        ToggleDiffScope,
        /// 次の変更へ（Vim の `]c`）
        NextDiffChange,
        /// 前の変更へ（Vim の `[c`）
        PreviousDiffChange,
    ]
);

// MARK: タブの画面が受ける Action

gpui_kit::actions!(
    zz,
    [
        // 検索バー（`document_view::find_bar`）
        /// 検索バーを開く
        ShowFind,
        /// 検索・置換バーを開く
        ShowReplace,
        HideFind,
        FindNext,
        FindPrevious,
        /// 選択中の文字列を検索語にする
        UseSelectionForFind,
        /// 次の入力欄へ（Tab。欄は 2 つなので、もう一方の欄へ）
        FocusNextFindField,
        /// 前の入力欄へ（Shift-Tab。欄は 2 つなので、もう一方の欄へ）
        FocusPreviousFindField,
        // AI に頼むバー（`document_view::ai_bar`）
        /// AI に頼むバーを開く
        ShowAi,
        /// AI に頼むバーを閉じる（待っていれば取り消す）
        HideAi,
        // AI とのチャット（`document_view::chat`）
        /// 今のタブのテキストの全体を会話として AI に送り、返事を末尾に書き足す
        SendChat,
        /// AI の返事を待つのをやめる
        StopChat,
        // 同じ語を選ぶ（`document_view::multi_cursor`）
        /// カーソルのある語を選ぶ。選んでいれば、同じ文字列の次の出現を選択に足す
        SelectNextOccurrence,
        // Vim のコマンドライン（`document_view::command_line`）
        /// コマンドラインを閉じる（`Escape`）
        CancelCommandLine,
        // 表示の切り替え（`document_view::toggles`）
        ToggleWrap,
        ToggleLineNumbers,
        ToggleInvisibles,
        ToggleReadOnly,
        // 表表示（`document_view::grid`。列ごとの並べ替えは値で増える項目なので、表表示の側に置く）
        /// CSV / TSV を表で見せるか、テキストで見せるかを切り替える
        ToggleTable,
        InsertRowAbove,
        InsertRowBelow,
        DeleteRows,
        InsertColumnLeft,
        InsertColumnRight,
        DeleteColumns,
        /// 絞り込みの入力欄を開く
        ShowFilter,
        /// 絞り込みをやめて、入力欄を閉じる
        HideFilter,
        /// カーソルのセルと同じ値の行だけにする
        FilterByCell,
        /// 並べ替えの入力欄を開く（複数の列で並べ替える）
        ShowSort,
        /// 何も変えずに、並べ替えの入力欄を閉じる
        HideSort,
        /// 選んでいる範囲（1 セルだけなら表のすべて）を、Markdown の表としてコピーする
        CopyAsMarkdown,
        /// カーソルのある行を見出しの行にする（列の番号の下に固定し、並べ替えで動かさない）
        UseRowAsHeader,
        /// 見出しの行を持たない表として扱う（どの行も本文として並べ替え・絞り込む）
        NoHeaderRow,
        /// すべての列の幅を、中身が見える幅にする
        FitColumnWidths,
        /// すべての列の幅を、表を開いたときの幅に戻す
        ResetColumnWidths,
    ]
);

// MARK: タブの画面のキーの文脈

/// 検索バーのキーの文脈（`Escape` で閉じる）
pub const FIND_BAR_CONTEXT: &str = "FindBar";

/// AI のバーのキーの文脈（`Escape` で閉じる）
pub const AI_BAR_CONTEXT: &str = "AiBar";

/// Vim のコマンドラインのキーの文脈
pub const COMMAND_LINE_CONTEXT: &str = "VimCommandLine";

/// 表表示のキーの文脈（コピー・ペーストなどのショートカットを割り当てる）
pub const TABLE_CONTEXT: &str = "CsvTable";

/// チャットを始めたタブのキーの文脈（本文の Enter で送る）
pub const CHAT_CONTEXT: &str = "AiChat";

/// 表の絞り込みの入力欄のキーの文脈（`Escape` で絞り込みをやめる）
pub const FILTER_CONTEXT: &str = "CsvFilter";

/// 表の並べ替えの入力欄のキーの文脈（`Escape` で何も変えずに閉じる）
pub const SORT_CONTEXT: &str = "CsvSort";

/// 最近使ったファイルを開く（メニューの項目ごとにパスを持つ）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}
