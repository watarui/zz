//! 色分け: 言語の色の付け方（`zz_core::syntax::Engine`）で、本文の画面に色を付ける。
//!
//! - Tree-sitter の言語は、上流の `SyntaxHighlighter` を、エディタコンポーネントを通さずに直接使う。解析は画面の
//!   スレッドで行わず、ハイライタごと裏のスレッドに渡して `update` を呼び、終わったら受け取る（上流の、木だけを裏で
//!   作って戻す仕組みは crate の外に公開されていない）。裏にある間は色を聞けないので、色なしで描く
//! - CSV / TSV と、正規表現のルールの言語は、`crate::highlight` の 1 行ずつ色を付けるものを使う（見えている行だけを、
//!   画面のスレッドで）
//! - 大きいテキスト（`TextSize::Large`）では、Tree-sitter とルールの色を付けない（ハイライタもワーカーも作らない）。
//!   CSV / TSV の列の色は付ける（タブの本文と同じ）
//!
//! 解析が終わるたびに色の版を上げる。版が変わったら、本文の画面は見えている行を配置し直す。
//! 読むだけの画面なので、編集をためて追いつかせる仕組みはない。テキストを置き換えたら、まるごと解析し直す。

use std::ops::Range;

use gpui_kit::base::input::{HighlightStyleResolver, Rope};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::{AppContext as _, Context, HighlightStyle, Task};
use zz_core::app::document::TextSize;
use zz_core::syntax::{Engine, Language};

use super::TextPane;
use crate::highlight::{ColumnColors, LineColoring, editor_language, line_coloring};

/// 本文の画面の色分け
pub(super) struct Colors {
    /// 色の付け方を決めた言語（同じなら作り直さず、テキストだけを渡す）
    language: Chosen,
    painter: Painter,
    /// 色の版（色が変わるたびに上がる）
    version: u64,
}

/// 色の付け方を決めたもの: 言語の名前と、色を付けるか
#[derive(Debug, Clone, PartialEq, Eq)]
enum Chosen {
    Nothing,
    Language { name: String, size: TextSize },
}

enum Painter {
    /// 色を付けない
    Off,
    /// Tree-sitter（裏で解析する）
    Grammar(Grammar),
    /// 1 行ずつ（CSV / TSV・ルール）
    Lines(Box<dyn LineColoring>),
}

/// Tree-sitter の色分けと、それを裏で解析する仕事
struct Grammar {
    /// 文法の名前
    name: String,
    slot: Slot,
    /// 裏にある間に置き換わったテキスト（戻ったら、これをもう 1 度解析する）
    waiting: Option<Rope>,
    /// 裏で解析する仕事（落とすと取り消される）
    task: Option<Task<()>>,
}

/// ハイライタがどこにあるか
enum Slot {
    /// 手もとにあり、今のテキストを解析し終えている（色を聞ける）
    Home(Box<SyntaxHighlighter>),
    /// 裏で解析している（まだ作っていないときも）
    Away,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            language: Chosen::Nothing,
            painter: Painter::Off,
            version: 0,
        }
    }
}

impl Colors {
    /// 色の版
    pub(super) fn version(&self) -> u64 {
        self.version
    }

    /// テキストを `text`（言語 `language`）に置き換えた。色の付け方が今と違えば作り直す
    pub(super) fn replace(&mut self, text: &Rope, language: &Language, cx: &mut Context<TextPane>) {
        let chosen = Chosen::Language {
            name: editor_language(language),
            size: TextSize::of_len(text.len()),
        };
        if chosen != self.language {
            self.painter = painter(language, TextSize::of_len(text.len()), cx);
            self.language = chosen;
        }
        match &mut self.painter {
            Painter::Off => {}
            Painter::Lines(lines) => lines.replace(text),
            Painter::Grammar(grammar) => grammar.parse(text.clone(), cx),
        }
        self.version += 1;
    }

    /// テキストの範囲 `range` の色（範囲はテキストの頭からのバイト）。裏で解析している間は色なし
    pub(super) fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        match &self.painter {
            Painter::Off => Vec::new(),
            Painter::Lines(lines) => lines.styles(range, resolver),
            Painter::Grammar(grammar) => match &grammar.slot {
                Slot::Home(highlighter) => highlighter.styles(range, resolver),
                Slot::Away => Vec::new(),
            },
        }
    }

    /// 裏の解析が終わった。待っているテキストがあれば、もう 1 度裏へ渡す。なければ色の版を上げる
    fn parsed(&mut self, highlighter: Box<SyntaxHighlighter>, cx: &mut Context<TextPane>) {
        let Painter::Grammar(grammar) = &mut self.painter else {
            return;
        };
        if let Some(text) = grammar.waiting.take() {
            grammar.spawn(Some(highlighter), text, cx);
        } else {
            grammar.slot = Slot::Home(highlighter);
            grammar.task = None;
            self.version += 1;
            cx.notify();
        }
    }

    /// 裏で解析しているか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn is_parsing(&self) -> bool {
        matches!(
            &self.painter,
            Painter::Grammar(Grammar {
                slot: Slot::Away,
                ..
            })
        )
    }
}

/// 言語 `language` の、大きさ `size` のテキストの色の付け方
fn painter(language: &Language, size: TextSize, cx: &mut Context<TextPane>) -> Painter {
    let heavy = matches!(size, TextSize::Large);
    match language.engine() {
        Engine::Plain => Painter::Off,
        Engine::Grammar(_) | Engine::Rules(_) if heavy => Painter::Off,
        Engine::Grammar(name) => Painter::Grammar(Grammar {
            name: name.clone(),
            slot: Slot::Away,
            waiting: None,
            task: None,
        }),
        Engine::Table(_) | Engine::Rules(_) => {
            line_coloring(language, &ColumnColors::current(cx)).map_or(Painter::Off, Painter::Lines)
        }
    }
}

impl Grammar {
    /// テキスト `text` を解析する。手もとにあれば裏へ渡し、裏にあれば戻るのを待つ
    fn parse(&mut self, text: Rope, cx: &mut Context<TextPane>) {
        match std::mem::replace(&mut self.slot, Slot::Away) {
            Slot::Home(highlighter) => self.spawn(Some(highlighter), text, cx),
            Slot::Away if self.task.is_some() => self.waiting = Some(text),
            // まだ作っていない
            Slot::Away => self.spawn(None, text, cx),
        }
    }

    /// ハイライタ（なければ裏で作る）を裏へ渡して、`text` をまるごと解析する
    fn spawn(
        &mut self,
        highlighter: Option<Box<SyntaxHighlighter>>,
        text: Rope,
        cx: &mut Context<TextPane>,
    ) {
        self.slot = Slot::Away;
        let name = self.name.clone();
        let work = cx.background_spawn(async move {
            let _span = crate::instrument::span("text_pane.parse");
            // 作るのも重い（色の付け方の問い合わせを読む）ので、裏で作る
            let mut highlighter =
                highlighter.unwrap_or_else(|| Box::new(SyntaxHighlighter::new(&name)));
            highlighter.update(None, &text, None);
            highlighter
        });
        self.task = Some(cx.spawn(async move |pane, cx| {
            let highlighter = work.await;
            let _ = pane.update(cx, |pane, cx| pane.colors.parsed(highlighter, cx));
        }));
    }
}
