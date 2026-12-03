//! コマンドパレットに並べる操作。
//!
//! メニューバーのない Linux のデスクトップでも困らないよう、すべての操作をここから呼べるようにする。
//! 項目は「名前・探すための語・すること」のデータで、選ばれたものを Workspace が実行する。
//! Action を項目に直接付けないのは、パレットから送るとタブの中（検索バーなど）まで届かないから。

use gpui_kit::Action;
use zz_core::app::document::DocumentEvent;
use zz_core::encoding::{FileMode, LineEnding, TextEncoding};
use zz_core::syntax::SyntaxLanguage;
use zz_core::transform::text_transform::TextTransform;
use zz_core::vim::{Toggle, VimOption};

use zz_core::app::tabs::DocumentId;

use crate::diff_view::{ToggleDiffLayout, ToggleDiffScope};
use crate::document_view::{FileAction, ShowAi, ShowFind, ShowReplace};
use crate::workspace::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CopyPath, NewTab, NextTab, OpenFile, OpenSettings,
    PreviousTab, RevealInFileManager, Save, SaveAs, TogglePin,
};

/// パレットで選ばれたときにすること
pub enum Run {
    /// 選んでいるタブにフォーカスを戻してから送る
    Action(Box<dyn Action>),
    /// 選んでいるタブの付帯情報に渡す
    Document(DocumentEvent),
    /// 選んでいるタブの選択範囲に生成・変換をかける
    Transform(TextTransform),
    /// 選んでいるタブを比べて差分ビューアを開く
    Compare(Compare),
    /// 選んでいるタブのファイルに触れる操作（アクセス権・開き直し）
    File(FileAction),
}

/// 選んでいるタブと比べるもの（変更前として左 / 上に出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    /// 保存されているファイル
    Saved,
    Clipboard,
    /// 選んだファイル
    File,
    /// ほかのタブ
    Tab(DocumentId),
}

pub struct Entry {
    pub label: String,
    /// 英語の名前など、探すときに一致させる語
    pub keywords: Vec<&'static str>,
    pub run: Run,
}

fn entry(label: impl Into<String>, keywords: &[&'static str], run: Run) -> Entry {
    Entry {
        label: label.into(),
        keywords: keywords.to_vec(),
        run,
    }
}

fn action(label: &str, keywords: &[&'static str], action: impl Action) -> Entry {
    entry(label, keywords, Run::Action(Box::new(action)))
}

fn document(label: impl Into<String>, keywords: &[&'static str], event: DocumentEvent) -> Entry {
    entry(label, keywords, Run::Document(event))
}

/// パレットに並べる操作（並べる順）。`others` は比べる相手にできるほかのタブ（ID と名前）
pub fn entries(others: &[(DocumentId, String)]) -> Vec<Entry> {
    let mut entries = vec![
        action("新しいタブ", &["new tab scratch"], NewTab),
        action("ファイルを開く", &["open file"], OpenFile),
        action(
            "設定ファイルを開く",
            &["settings config preferences"],
            OpenSettings,
        ),
        action("保存", &["save write"], Save),
        action("名前を付けて保存", &["save as"], SaveAs),
        action("タブを閉じる", &["close tab"], CloseTab),
        action("次のタブ", &["next tab"], NextTab),
        action("前のタブ", &["previous tab"], PreviousTab),
        action("タブのピン留めを切り替え", &["pin tab"], TogglePin),
        action("ほかのタブを閉じる", &["close other tabs"], CloseOtherTabs),
        action("右のタブを閉じる", &["close tabs right"], CloseTabsToRight),
        action("パスをコピー", &["copy path"], CopyPath),
        action(
            "ファイルマネージャ（Finder）で表示",
            &["reveal finder file manager"],
            RevealInFileManager,
        ),
        action("検索", &["find search"], ShowFind),
        action("置換", &["replace"], ShowReplace),
        action("AI に頼む", &["ai claude ask"], ShowAi),
        document(
            "折り返しを切り替え",
            &["wrap soft"],
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
        ),
        document(
            "行番号を切り替え",
            &["line numbers"],
            DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Flip),
        ),
        document(
            "不可視文字を切り替え",
            &["invisibles whitespace list"],
            DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
        ),
        document(
            "読み取り専用を切り替え",
            &["read only lock"],
            DocumentEvent::ToggleReadOnly,
        ),
    ];
    let compare = |label: String, with| entry(label, &["compare diff"], Run::Compare(with));
    entries.extend([
        compare("比較: 保存されているファイル".to_string(), Compare::Saved),
        compare("比較: クリップボード".to_string(), Compare::Clipboard),
        compare("比較: ファイルを選ぶ".to_string(), Compare::File),
    ]);
    entries.extend(
        others
            .iter()
            .map(|(id, title)| compare(format!("比較: タブ「{title}」"), Compare::Tab(*id))),
    );
    entries.extend([
        action(
            "差分: 上下 / 左右を切り替え",
            &["diff layout split unified"],
            ToggleDiffLayout,
        ),
        action(
            "差分: 変更箇所だけ / 全行を切り替え",
            &["diff scope all changes"],
            ToggleDiffScope,
        ),
    ]);
    entries.extend(TextTransform::ALL.map(|transform| {
        let (verb, keywords): (_, &[&'static str]) = match transform {
            TextTransform::Generate(_) => ("生成", &["generate insert uuid ulid xid date time"]),
            TextTransform::Convert(_) => ("変換", &["convert transform json base64 url"]),
        };
        entry(
            format!("{verb}: {}", transform.title()),
            keywords,
            Run::Transform(transform),
        )
    }));
    entries.extend(file_entries());
    entries
}

/// 文字コード・アクセス権・改行コード・言語
fn file_entries() -> Vec<Entry> {
    let mut entries: Vec<Entry> = TextEncoding::ALL
        .map(|encoding| {
            document(
                format!("保存する文字コード: {}", encoding.display_name()),
                &["encoding charset"],
                DocumentEvent::SetEncoding(encoding),
            )
        })
        .into();
    entries.extend(TextEncoding::ALL.map(|encoding| {
        entry(
            format!("文字コードを指定して開き直す: {}", encoding.display_name()),
            &["reopen encoding charset"],
            Run::File(FileAction::Reopen(encoding)),
        )
    }));
    entries.push(entry(
        "実行できるかを切り替え",
        &["chmod executable permission mode"],
        Run::File(FileAction::ToggleExecutable),
    ));
    entries.extend(FileMode::PRESETS.map(|mode| {
        entry(
            format!("アクセス権: {}  {}", mode.octal(), mode.symbolic()),
            &["chmod permission mode"],
            Run::File(FileAction::SetMode(mode)),
        )
    }));
    entries.extend(LineEnding::ALL.map(|line_ending| {
        document(
            format!("保存する改行コード: {}", line_ending.display_name()),
            &["line ending eol newline"],
            DocumentEvent::SetLineEnding(line_ending),
        )
    }));
    entries.extend(SyntaxLanguage::ALL.map(|language| {
        document(
            format!("言語: {}", language.display_name()),
            &["language syntax mode"],
            DocumentEvent::SetLanguage(language),
        )
    }));
    entries
}
