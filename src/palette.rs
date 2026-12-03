//! コマンドパレットに並べる操作。
//!
//! メニューバーのない Linux のデスクトップでも困らないよう、すべての操作をここから呼べるようにする。
//! 項目は「名前・探すための語・すること」のデータで、選ばれたものを Workspace が実行する。
//! Action を項目に直接付けないのは、パレットから送るとタブの中（検索バーなど）まで届かないから。

use gpui_kit::Action;
use zz_core::app::document::DocumentEvent;
use zz_core::encoding::{LineEnding, TextEncoding};
use zz_core::syntax::SyntaxLanguage;
use zz_core::transform::text_transform::TextTransform;
use zz_core::vim::{Toggle, VimOption};

use crate::document_view::{ShowFind, ShowReplace};
use crate::workspace::{CloseTab, NewTab, NextTab, OpenFile, PreviousTab, Save, SaveAs, TogglePin};

/// パレットで選ばれたときにすること
pub enum Run {
    /// 選んでいるタブにフォーカスを戻してから送る
    Action(Box<dyn Action>),
    /// 選んでいるタブの付帯情報に渡す
    Document(DocumentEvent),
    /// 選んでいるタブの選択範囲に生成・変換をかける
    Transform(TextTransform),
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

/// パレットに並べる操作（並べる順）
pub fn entries() -> Vec<Entry> {
    let mut entries = vec![
        action("新しいタブ", &["new tab scratch"], NewTab),
        action("ファイルを開く", &["open file"], OpenFile),
        action("保存", &["save write"], Save),
        action("名前を付けて保存", &["save as"], SaveAs),
        action("タブを閉じる", &["close tab"], CloseTab),
        action("次のタブ", &["next tab"], NextTab),
        action("前のタブ", &["previous tab"], PreviousTab),
        action("タブのピン留めを切り替え", &["pin tab"], TogglePin),
        action("検索", &["find search"], ShowFind),
        action("置換", &["replace"], ShowReplace),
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
    entries.extend(TextEncoding::ALL.map(|encoding| {
        document(
            format!("保存する文字コード: {}", encoding.display_name()),
            &["encoding charset"],
            DocumentEvent::SetEncoding(encoding),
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
