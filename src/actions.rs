//! ウインドウが受ける Action（キー・メニュー・パレット・タブの画面から送られる）。
//!
//! 定義だけを置く。受け口は [`crate::workspace::Workspace`] の `Render`（と、機能ごとのモジュールの `*_actions`）。
//! 送る側にはタブの画面（`document_view` のステータスバー・右クリックメニュー・git のメニュー）もあるので、
//! どの画面にも属さない中立のモジュールに置く（タブの画面が上位のウインドウを知らずに済む）。
//!
//! 差分の見せ方の Action（[`ToggleDiffLayout`] など）もここに置く。受けるのは差分のタブ（`diff_view`）だが、
//! コマンドの表（[`crate::registry`]）がキーを割り当てるのに使うので、差分のタブ（表より上の層）には置かない。
//!
//! タブの画面（`document_view`）が受ける Action と、タブの画面が付けるキーの文脈の名前も、ここに置く（受け口は
//! 機能ごとのモジュール）。コマンドの表（[`crate::registry`]）はこれらを使い、タブの画面は表から右クリックの
//! メニューを作るので、表をタブの画面より下の層に置くため。

use std::path::PathBuf;

use zz_core::app::change_marks::RowHalf;
use zz_core::config::TabStyle;

/// zz の Action の名前の頭（`zz::Save`。下の `actions!` の名前空間）。ほかの名前空間の Action（元に戻す・コピー・
/// 一覧の上下・入力欄のキーなど）は上流のコンポーネントのもので、受け口も上流にある
/// （[`crate::registry::CommandRow::handled_upstream`]）
pub const NAMESPACE: &str = "zz::";

gpui_kit::actions!(
    zz,
    [
        NewTab,
        CloseTab,
        /// この起動の間に閉じた、ファイルのあるタブを開き直す（いちばん新しく閉じたものから）
        ReopenClosedTab,
        NextTab,
        PreviousTab,
        TogglePin,
        Save,
        SaveAs,
        /// 保存する。読んだあとにほかで書き換えられていても上書きする（読み取り専用は押し切らない）
        SaveOverwriting,
        /// 選んでいるタブのファイルを読み直す（保存していない変更があれば確かめてから捨てる。Vim の `:e!`）
        ReloadFile,
        OpenFile,
        /// コマンドパレットを開く / 閉じる
        ToggleCommandPalette,
        /// ファイルの検索（開いているタブ・最近使ったファイル・同じフォルダ）を開く / 閉じる
        GoToFile,
        /// すべてを検索（ファイルとコマンドを混ぜて探す）を開く / 閉じる
        ToggleSearchEverywhere,
        /// テーマの選択を開く / 閉じる
        SelectTheme,
        /// 初期設定（言語・キー・テーマ）を順に聞く
        RunSetup,
        /// 終了する（開いているものはセッションに書き出してから）
        Quit,
        /// 設定ファイルをタブで開く（なければひな形を作る）
        OpenSettings,
        /// ログファイルをタブで開く（開く前に、処理時間の集計を書き足す）
        OpenLog,
        /// キーの台帳（どのキーが何をするか・Neovim と同じか）を、読み取り専用の Markdown のタブで開く
        ShowKeys,
        /// 使用回数の表（どのコマンド・Ex コマンド・Vim のキーを何回使ったか。0 回のものが先）を、読み取り専用の
        /// Markdown のタブで開く（開く前に、貯めた回数を書き戻す）
        ShowUsage,
        /// 入力の記録を始める（打った入力と、始めた時のタブの本文・設定の既定と違う所を、流し直せる場面として
        /// データフォルダの `recordings` に残す）
        RecordScene,
        /// 入力の記録を止めて、場面を書き出す
        StopRecording,
        /// 端末から zz を開く `zz` コマンドを入れる（macOS は `/usr/local/bin/zz` にこの実行ファイルへのリンクを置く。
        /// Linux はパッケージが入れているので、そう知らせるだけ）
        InstallShellCommand,
        /// アプリのメニュー（macOS のメニューバーと同じもの）を、タイトルバーの左の ≡ ボタンの下に出す
        /// （Linux だけ。macOS は OS のメニューバーがある）
        OpenAppMenu,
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
        OpenFind,
        /// 検索・置換バーを開く
        OpenReplace,
        CloseFind,
        FindNext,
        FindPrevious,
        /// 選択中の文字列を検索語にする
        UseSelectionForFind,
        /// 次の入力欄へ（Tab。欄は 2 つなので、もう一方の欄へ）
        FocusNextFindField,
        /// 前の入力欄へ（Shift-Tab。欄は 2 つなので、もう一方の欄へ）
        FocusPreviousFindField,
        // 同じ語を選ぶ（`document_view::multi_cursor`）
        /// カーソルのある語を選ぶ。選んでいれば、同じ文字列の次の出現を選択に足す
        SelectNextOccurrence,
        // JSON の整形（`document_view::reformat`）
        /// テキストの全体を JSON として整形する（文字列とコメントの外の空白を、改行と字下げに置き直す）
        FormatJson,
        /// テキストの全体を JSON として詰める（文字列とコメントの外の空白を除く）
        CompactJson,
        // 変更箇所の印（`document_view::change_marks`）
        /// カーソルのある行の変更を、比べる相手（HEAD か保存済みのファイル）の中身に戻す
        RevertChange,
        // 固定長のレコードの項目の入力欄（`document_view::field_edit`）
        /// カーソルの項目の値を、桁を保って直す入力欄を開く
        EditRecordField,
        /// 項目の入力欄を、何も変えずに閉じる（`Escape`）
        CancelRecordFieldEdit,
        // Vim のコマンドライン（`document_view::command_line`）
        /// コマンドラインを閉じる（`Escape`）
        CancelCommandLine,
        // キーガイド（`document_view::key_guide`）
        /// 今の画面の基本のキーの一覧（キーガイド）を開く / 閉じる
        ToggleKeyGuide,
        // 表示の切り替え（`document_view::view_toggles`）
        ToggleSoftWrap,
        ToggleLineNumbers,
        ToggleInvisibles,
        /// 言語の色を付けるか（大きいテキストは付けずに開く）を、このタブだけ切り替える
        ToggleHighlight,
        /// 固定長のレコードの伏せる項目を伏せるか（開いたときは伏せる）を、このタブだけ切り替える
        ToggleFieldMasking,
        ToggleReadOnly,
        // Markdown のプレビュー（`document_view::preview`）
        /// Markdown をプレビューで見せるか、テキストで見せるかを切り替える
        TogglePreview,
        // 表表示（`document_view::table`。列ごとの並べ替えは値で増える項目なので、表表示の側に置く）
        /// CSV / TSV を表で見せるか、テキストで見せるかを切り替える
        ToggleTable,
        InsertRowAbove,
        InsertRowBelow,
        DeleteRows,
        InsertColumnLeft,
        InsertColumnRight,
        DeleteColumns,
        /// 絞り込みの入力欄を開く
        OpenFilter,
        /// 絞り込みをやめて、入力欄を閉じる
        ClearFilter,
        /// カーソルのセルと同じ値の行だけにする
        FilterByCellValue,
        /// 並べ替えの入力欄を開く（複数の列で並べ替える）
        OpenSort,
        /// 何も変えずに、並べ替えの入力欄を閉じる
        CloseSort,
        /// 選んでいる範囲（1 セルだけなら表のすべて）を、Markdown の表としてコピーする
        CopyAsMarkdown,
        /// カーソルのある行を見出しの行にする（列の名前（A, B, C …）の下に固定し、並べ替えで動かさない）
        UseThisRowAsHeader,
        /// 見出しの行を持たない表として扱う（どの行も本文として並べ替え・絞り込む）
        NoHeaderRow,
        /// 左の列からカーソルの列までを固定する（横にスクロールしても残す）
        FreezeColumns,
        /// 列の固定をやめる
        UnfreezeColumns,
        /// すべての列の幅を、中身が見える幅にする
        FitColumnWidths,
        /// すべての列の幅を、表を開いたときの幅に戻す
        ResetColumnWidths,
    ]
);

// MARK: タブの画面のキーの文脈

/// 検索バーのキーの文脈（`Escape` で閉じる）
pub const FIND_BAR_CONTEXT: &str = "FindBar";

/// Vim のコマンドラインのキーの文脈
pub const COMMAND_LINE_CONTEXT: &str = "VimCommandLine";

/// 表表示のキーの文脈（コピー・ペーストなどのショートカットを割り当てる）
pub const TABLE_CONTEXT: &str = "Table";

/// Markdown のプレビューのキーの文脈（コピーとすべてを選ぶのショートカットを割り当てる）
pub const PREVIEW_CONTEXT: &str = "MarkdownPreview";

/// 表の絞り込みの入力欄のキーの文脈（`Escape` で絞り込みをやめる）
pub const FILTER_CONTEXT: &str = "TableFilter";

/// 表の並べ替えの入力欄のキーの文脈（`Escape` で何も変えずに閉じる）
pub const SORT_CONTEXT: &str = "TableSort";

/// 固定長のレコードの項目の入力欄のキーの文脈（`Escape` で何も変えずに閉じる）
pub const RECORD_FIELD_CONTEXT: &str = "RecordFieldEdit";

/// タブバーのスタイルを選ぶ（タブの右クリックメニューの項目ごとにスタイルを持つ。このウインドウの間だけ）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct ChooseTabStyle {
    pub style: TabStyle,
}

/// 最近使ったファイルを開く（メニューの項目ごとにパスを持つ）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}

/// 変更箇所の印の右クリックメニューで、押した印の差分を開く（押した本文の行と、行の上半分か下半分か）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct OpenDiffHere {
    pub row: usize,
    pub half: RowHalf,
}

/// 変更箇所の印の右クリックメニューで、押した印の変更を比べる相手の中身に戻す（押した本文の行と、行の上半分か
/// 下半分か）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct RevertChangeHere {
    pub row: usize,
    pub half: RowHalf,
}

// 宣言した Action が、コマンドの表に行を持ち、受け口を持つかのテスト（受け口はソースを読む）
#[cfg(test)]
mod tests;
