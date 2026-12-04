//! 日本語の対訳表（英語の文 → 日本語の文）。
//!
//! 英語の文はコードに書いたものと 1 字も違わないこと（`catalog_tests` が確かめる）。
//! 並びは英語の文の順（`catalog_tests` が確かめる）にしておくと、探しやすく、差分も読みやすい。

use std::collections::HashMap;
use std::sync::OnceLock;

/// 対訳表。`{}` の数（`{0}` のような番号でもよい）は英語と合わせる
pub(super) const TABLE: &[(&str, &str)] = &[
    ("\"name\" is missing", "\"name\" がありません"),
    (
        "\"{}\" has an invalid value",
        "\"{}\" の値が正しくありません",
    ),
    (
        "\"{}\" is not a valid regular expression: {}",
        "\"{}\" は正規表現として読めません: {}",
    ),
    (
        "AI: Cannot rewrite text over {} KB (questions still work). Select a range first",
        "AI: {} KB を超えるテキストは書き換えられません（質問には答えられます）。範囲を選んでから頼んでください",
    ),
    ("AI: No changes", "AI: 変更はありませんでした"),
    (
        "AI: The text has changed, so the result was not applied",
        "AI: テキストが変わったため適用できませんでした",
    ),
    ("AI: {}", "AI: {}"),
    (
        "Cannot edit in the table: unclosed \" (fix it in the text view)",
        "閉じていない \" があるため表では編集できません（テキスト表示で直してください）",
    ),
    (
        "Cannot edit: the tab is read-only",
        "読み取り専用のため編集できません",
    ),
    (
        "Cannot read syntax {}: {}",
        "言語の定義 {} を読めません: {}",
    ),
    (
        "Cannot read the built-in theme {}: {}",
        "同梱のテーマ {} を読めません: {}",
    ),
    ("Cannot read theme {}: {}", "テーマ {} を読めません: {}"),
    ("Cannot write {}: {}", "{} に書けません: {}"),
    ("Clear search highlight", "検索の色を消す"),
    ("Close all tabs", "すべてのタブを閉じる"),
    ("Close tab", "タブを閉じる"),
    ("Conflicted", "競合"),
    (
        "Convert tabs to spaces (:retab 2 also changes the width)",
        "タブを空白に直す（:retab 2 で幅も変える）",
    ),
    ("Copy lines", "行をコピー"),
    (
        "Copy lines (:t. below, :t0 to the top)",
        "行を写す（:t. で下に、:t0 で先頭）",
    ),
    (
        "Delete lines (accepts a range)",
        "行を消す（範囲を付けられる）",
    ),
    (
        "Delete matching lines (:g/word/d)",
        "一致する行を消す（:g/語/d）",
    ),
    (
        "Delete non-matching lines (:v/word/d)",
        "一致しない行を消す（:v/語/d）",
    ),
    ("Discard changes and reload", "変更を捨てて読み直す"),
    ("Folder of the current file", "今のファイルのフォルダ"),
    ("Go to tab by number (:b 3)", "番号のタブへ移る（:b 3）"),
    (
        "Go to that line (:$ for the last line)",
        "その行へ移る（:$ で最後の行）",
    ),
    (
        "Ignore case in search (noic to match case)",
        "検索で大文字小文字を区別しない（noic で区別）",
    ),
    ("Ignored", "無視"),
    ("Indent", "字下げする"),
    (
        "Insert a file (:r !date for command output)",
        "ファイルを読み込む（:r !date でコマンドの出力）",
    ),
    ("Invalid regular expression: /{}/", "不正な正規表現: /{}/"),
    (
        "Invalid regular expression: {}\n{}",
        "正規表現が正しくありません: {}\n{}",
    ),
    ("Invalid value for {}", "{} の値が不正です"),
    ("Join lines", "行をつなぐ"),
    (
        "List marks (m sets, ' jumps)",
        "印の一覧（m で付け、' で移る）",
    ),
    ("Logging is not available", "ログを書けない環境です"),
    ("Modified", "変更あり"),
    (
        "Move lines (:m0 to the top, :m$ to the end)",
        "行を移す（:m0 で先頭、:m$ で最後）",
    ),
    ("New tab", "新しいタブ"),
    ("Next tab", "次のタブ"),
    ("Not found", "見つかりません"),
    ("Not valid TOML: {}", "TOML として読めません: {}"),
    (
        "Only one of \"grammar\", \"table\" and \"rules\" can be used",
        "\"grammar\" \"table\" \"rules\" は、どれか 1 つだけ書けます",
    ),
    (
        "Open a file (:e ~/memo.txt)",
        "ファイルを開く（:e ~/memo.txt）",
    ),
    ("Outdent", "字下げを戻す"),
    ("Plain Text", "プレーンテキスト"),
    ("Previous tab", "前のタブ"),
    ("Redo", "やり直す"),
    (
        "Repeat the last replace (&& keeps the flags)",
        "前の置換を繰り返す（&& でフラグも）",
    ),
    (
        "Replace (:s/old/new/g, :%s for the whole file)",
        "置換（:s/前/後/g、全体は :%s）",
    ),
    (
        "Replace in the whole file (:%s/old/new/g)",
        "ファイル全体で置換（:%s/前/後/g）",
    ),
    (
        "Run a command (with a range, filters the lines through it)",
        "コマンドを実行（範囲を付けると行を通して置き換え）",
    ),
    ("Save", "保存"),
    ("Save all tabs", "すべてのタブを保存"),
    ("Save and close all tabs", "すべて保存して閉じる"),
    ("Save and close tab", "保存してタブを閉じる"),
    (
        "Save as (:sav ~/memo.txt)",
        "名前を付けて保存（:sav ~/memo.txt）",
    ),
    ("Search tabs and files", "タブとファイルを検索"),
    ("Settings reloaded", "設定を読み込みました"),
    (
        "Show CSV / TSV as a table (notable for colored text)",
        "CSV / TSV を表で出す（notable で色分けしたテキスト）",
    ),
    (
        "Show invisible characters (nolist to hide)",
        "不可視文字を出す（nolist で消す）",
    ),
    (
        "Show line numbers (nonumber to hide)",
        "行番号を出す（nonumber で消す）",
    ),
    ("Show registers", "レジスタの中身"),
    (
        "Sort lines (u removes duplicates, ! reverses)",
        "行を並べ替え（u で重複を除く、! で逆順）",
    ),
    ("Staged", "ステージ済み"),
    ("Switched to editable", "編集できるようにしました"),
    ("Switched to read-only", "読み取り専用にしました"),
    ("Tab width", "タブの幅"),
    (
        "The text has changed, so the result was not applied",
        "テキストが変わったため適用できませんでした",
    ),
    (
        "Type keys on each line (:%norm A;)",
        "各行でキーを押す（:%norm A;）",
    ),
    ("Undo", "取り消す"),
    ("Unknown key \"{}\"", "知らないキー \"{}\""),
    ("Unmodified", "変更なし"),
    ("Untracked", "追加前"),
    (
        "Wrap lines (nowrap to turn off)",
        "折り返す（nowrap でやめる）",
    ),
    (
        "[{}] must be a table",
        "[{}] はテーブルである必要があります",
    ),
    ("{} fewer rows", "{} fewer rows"),
    ("{} more rows", "{} more rows"),
    (
        "{} must be an array of strings",
        "{} は文字列の配列を指定してください",
    ),
    (
        "{} must be one of {}",
        "{} は {} のいずれかを指定してください",
    ),
    (
        "{} must be true or false",
        "{} は true / false を指定してください",
    ),
    ("{} replaced", "{} 件置換しました"),
    ("{} rows yanked", "{} rows yanked"),
    ("⋯ {} lines", "⋯ {} 行"),
];

/// 英語の文に当たる日本語の文。
///
/// 画面を描くたびに何度も引くので、最初に引いたときに表を作っておく（中身は定数なので、結果は変わらない）
pub(super) fn lookup(english: &str) -> Option<&'static str> {
    static INDEX: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    INDEX
        .get_or_init(|| TABLE.iter().copied().collect())
        .get(english)
        .copied()
}
