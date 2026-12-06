//! パレットに並ぶ項目（並び・名前・探すための語・すること）を、タブの種類ごとに期待値で固定する。
//!
//! 値で増える項目（並べ替え・ほかのタブ・文字コード・アクセス権・改行コード・言語）は、続くものを
//! 1 行（`名前の始まり…`）にまとめ、名前が決まった項目との並びだけを見る。
//! 項目を足したり名前を変えたりしたら、ここの期待値も直す（失敗したときの差分が、変えたことの一覧になる）。

use super::*;

/// 値で増える項目の名前の始まり
const VALUE_ITEMS: &[&str] = &[
    "table: sort ",
    "diff: compare with tab ",
    "encoding: ",
    "permissions: ",
    "line ending: ",
    "language: ",
];

fn run_of(run: &Run) -> String {
    match run {
        Run::Action(action) => action.name().to_string(),
        Run::Document(event) => format!("document {event:?}"),
        Run::Compare(with) => format!("compare {with:?}"),
        Run::File(action) => format!("file {action:?}"),
    }
}

/// `主に出す名前 | 今の言語の名前 | 探すための語 | すること`
fn listing(entries: &[Entry]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(prefix) = VALUE_ITEMS
            .iter()
            .find(|prefix| entry.english.starts_with(*prefix))
        {
            let line = format!("{prefix}…");
            if lines.last() != Some(&line) {
                lines.push(line);
            }
            continue;
        }
        lines.push(format!(
            "{} | {} | {} | {}",
            entry.english,
            entry.label,
            entry.keywords.join(" / "),
            run_of(&entry.run)
        ));
    }
    lines
}

#[test]
fn entries_of_a_diff_tab() {
    assert_eq!(
        listing(&entries(Scope::Diff)),
        [
            "workspace: new tab | New Tab | 新しいタブ / scratch | zz::NewTab",
            "ai: new chat | New AI Chat | AI との新しいチャット / claude | zz::NewChat",
            "workspace: open file | Open File | ファイルを開く | zz::OpenFile",
            "file finder: toggle | Find File | ファイルを検索 / find file open recent | zz::ToggleFileFinder",
            "theme selector: toggle | Select Theme | テーマを選ぶ / color scheme | zz::SelectTheme",
            "zz: open settings | Open Settings File | 設定ファイルを開く / config preferences | zz::OpenSettings",
            "zz: open log | Open Log | ログを開く / debug performance report telemetry | zz::OpenLog",
            "zz: open themes folder | Open Themes Folder | テーマのフォルダを開く / color scheme plugin jsonc | zz::OpenThemesFolder",
            "zz: open syntax folder | Open Syntax Folder | 言語の定義のフォルダを開く / language highlight plugin toml | zz::OpenSyntaxFolder",
            "tab: close | Close Tab | タブを閉じる | zz::CloseTab",
            "tab: close others | Close Other Tabs | ほかのタブを閉じる | zz::CloseOtherTabs",
            "tab: close to the right | Close Tabs to the Right | 右のタブを閉じる | zz::CloseTabsToRight",
            "tab: reopen closed | Reopen Closed Tab | 閉じたタブを開き直す | zz::ReopenClosedTab",
            "tab: next | Next Tab | 次のタブ | zz::NextTab",
            "tab: previous | Previous Tab | 前のタブ | zz::PreviousTab",
            "tab: toggle pin | Toggle Tab Pin | タブのピン留めを切り替え | zz::TogglePin",
            "tab bar: cycle style | Cycle Tab Bar Style | タブバーのスタイルを切り替え / full flexible minimal shorten names width | zz::CycleTabStyle",
            "vim: toggle | Toggle Vim | Vim を切り替え | zz::ToggleVim",
            "diff: toggle split / unified | Diff: Toggle Unified / Split | 差分: 上下 / 左右を切り替え | zz::ToggleDiffLayout",
            "diff: toggle changes only / all lines | Diff: Toggle Changes Only / All Lines | 差分: 変更箇所だけ / 全行を切り替え | zz::ToggleDiffScope",
            "diff: next change | Diff: Next Change | 差分: 次の変更へ / ]c | zz::NextDiffChange",
            "diff: previous change | Diff: Previous Change | 差分: 前の変更へ / [c | zz::PreviousDiffChange",
        ]
    );
}

#[test]
fn entries_of_a_document_tab() {
    let others = [(DocumentId::new(1), "memo".to_string())];
    assert_eq!(
        listing(&entries(Scope::Document { others: &others })),
        [
            "workspace: new tab | New Tab | 新しいタブ / scratch | zz::NewTab",
            "ai: new chat | New AI Chat | AI との新しいチャット / claude | zz::NewChat",
            "workspace: open file | Open File | ファイルを開く | zz::OpenFile",
            "file finder: toggle | Find File | ファイルを検索 / find file open recent | zz::ToggleFileFinder",
            "theme selector: toggle | Select Theme | テーマを選ぶ / color scheme | zz::SelectTheme",
            "zz: open settings | Open Settings File | 設定ファイルを開く / config preferences | zz::OpenSettings",
            "zz: open log | Open Log | ログを開く / debug performance report telemetry | zz::OpenLog",
            "zz: open themes folder | Open Themes Folder | テーマのフォルダを開く / color scheme plugin jsonc | zz::OpenThemesFolder",
            "zz: open syntax folder | Open Syntax Folder | 言語の定義のフォルダを開く / language highlight plugin toml | zz::OpenSyntaxFolder",
            "tab: close | Close Tab | タブを閉じる | zz::CloseTab",
            "tab: close others | Close Other Tabs | ほかのタブを閉じる | zz::CloseOtherTabs",
            "tab: close to the right | Close Tabs to the Right | 右のタブを閉じる | zz::CloseTabsToRight",
            "tab: reopen closed | Reopen Closed Tab | 閉じたタブを開き直す | zz::ReopenClosedTab",
            "tab: next | Next Tab | 次のタブ | zz::NextTab",
            "tab: previous | Previous Tab | 前のタブ | zz::PreviousTab",
            "tab: toggle pin | Toggle Tab Pin | タブのピン留めを切り替え | zz::TogglePin",
            "tab bar: cycle style | Cycle Tab Bar Style | タブバーのスタイルを切り替え / full flexible minimal shorten names width | zz::CycleTabStyle",
            "vim: toggle | Toggle Vim | Vim を切り替え | zz::ToggleVim",
            "workspace: save | Save | 保存 / write | zz::Save",
            "workspace: save as | Save As | 名前を付けて保存 | zz::SaveAs",
            "file: copy path | Copy Path | パスをコピー | zz::CopyPath",
            "file: reveal in file manager | Reveal in File Manager (Finder) | ファイルマネージャ（Finder）で表示 / finder | zz::RevealInFileManager",
            "search: find | Find | 検索 / search | zz::ShowFind",
            "search: replace | Replace | 置換 | zz::ShowReplace",
            "editor: select next occurrence | Select Next Occurrence | 次の同じ語を選ぶ / multi cursor | zz::SelectNextOccurrence",
            "ai: ask | Ask AI | AI に頼む / claude | zz::ShowAi",
            "ai: send chat | Send AI Chat | AI にチャットを送る / claude | zz::SendChat",
            "ai: stop chat | Stop AI Chat | AI の返事を待つのをやめる / claude / cancel | zz::StopChat",
            "editor: toggle soft wrap | Toggle Soft Wrap | 折り返しを切り替え | document SetOption(Wrap, Flip)",
            "editor: toggle line numbers | Toggle Line Numbers | 行番号を切り替え | document SetOption(LineNumbers, Flip)",
            "editor: toggle invisibles | Toggle Invisibles | 不可視文字を切り替え / whitespace list | document SetOption(Invisibles, Flip)",
            "editor: toggle read only | Toggle Read-Only | 読み取り専用を切り替え / lock | document ToggleReadOnly",
            "table: toggle | Toggle Table / Colored Text (CSV / TSV) | 表 / 色分けしたテキストを切り替え（CSV / TSV） / csv tsv grid spreadsheet | zz::ToggleTable",
            "table: insert row above | Table: Insert Row Above | 表: 上に行を挿入 / csv tsv table grid | zz::InsertRowAbove",
            "table: insert row below | Table: Insert Row Below | 表: 下に行を挿入 / csv tsv table grid | zz::InsertRowBelow",
            "table: delete rows | Table: Delete Rows | 表: 行を削除 / csv tsv table grid | zz::DeleteRows",
            "table: insert column left | Table: Insert Column Left | 表: 左に列を挿入 / csv tsv table grid | zz::InsertColumnLeft",
            "table: insert column right | Table: Insert Column Right | 表: 右に列を挿入 / csv tsv table grid | zz::InsertColumnRight",
            "table: delete columns | Table: Delete Columns | 表: 列を削除 / csv tsv table grid | zz::DeleteColumns",
            "table: filter rows | Table: Filter Rows | 表: 絞り込み / csv tsv table grid | zz::ShowFilter",
            "table: filter by cell value | Table: Filter by Cell Value | 表: このセルの値で絞り込み / csv tsv table grid | zz::FilterByCell",
            "table: clear filter | Table: Clear Filter | 表: 絞り込みを解除 / csv tsv table grid | zz::HideFilter",
            "table: sort | Table: Sort… | 表: 並べ替え… / csv tsv table grid sort order multiple columns keys | zz::ShowSort",
            "table: copy as markdown | Table: Copy as Markdown | 表: Markdown の表としてコピー / csv tsv table grid clipboard md | zz::CopyAsMarkdown",
            "table: use this row as header | Table: Use This Row as Header | 表: この行を見出しにする / csv tsv table grid heading title freeze pin first row | zz::UseRowAsHeader",
            "table: no header row | Table: No Header Row | 表: 見出しの行なし / csv tsv table grid heading title unfreeze unpin headerless | zz::NoHeaderRow",
            "table: fit column widths | Table: Fit Column Widths | 表: 列の幅を中身に合わせる / csv tsv table grid autofit auto size resize content | zz::FitColumnWidths",
            "table: reset column widths | Table: Reset Column Widths | 表: 列の幅を初めの幅に戻す / csv tsv table grid default size resize | zz::ResetColumnWidths",
            "table: sort …",
            "diff: compare with saved | Compare: Saved File | 比較: 保存されているファイル / diff | compare Saved",
            "git: compare with HEAD | Compare: Last Commit (HEAD) | 比較: 最後のコミット（HEAD） / diff | compare Head",
            "diff: compare with clipboard | Compare: Clipboard | 比較: クリップボード / diff | compare Clipboard",
            "diff: compare with file | Compare: Choose File | 比較: ファイルを選ぶ / diff | compare File",
            "diff: compare with tab …",
            "encoding: …",
            "permissions: …",
            "line ending: …",
            "language: …",
        ]
    );
}
