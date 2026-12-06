//! ウインドウが受ける Action（キー・メニュー・パレット・タブの画面から送られる）。
//!
//! 定義だけを置く。受け口は [`crate::workspace::Workspace`] の `Render`（と、機能ごとのモジュールの `*_actions`）。
//! 送る側にはタブの画面（`document_view` のステータスバー・右クリックメニュー・git のメニュー）もあるので、
//! どの画面にも属さない中立のモジュールに置く（タブの画面が上位のウインドウを知らずに済む）。
//!
//! 差分の見せ方の Action（[`ToggleDiffLayout`] など）もここに置く。受けるのは差分のタブ（`diff_view`）と、
//! AI のバーに埋め込む差分の一覧（`diff_rows`）の 2 つで、`diff_rows` はタブの画面（`document_view`）の部品なので、
//! 差分のタブ（タブの画面を使う上の層）に置くと依存が輪になる。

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

/// 最近使ったファイルを開く（メニューの項目ごとにパスを持つ）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}
