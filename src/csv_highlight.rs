//! CSV / TSV の列ごとの色を gpui-component のエディタコンポーネントに渡す。
//!
//! エディタコンポーネントのハイライトの差し込み口（`InputHighlighter`）を使う。列分けは `zz_core` の
//! `syntax::delimited`。エディタコンポーネントは描く範囲の色だけを `styles` で聞いてくるので、
//! 大きなファイルでも色を付けるのは見えている行だけで済む。

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};
use gpui_kit::{Context, HighlightStyle, Hsla, SharedString, Window, rgb};
use zz_core::config::Palette;
use zz_core::syntax::delimited::{self, Cell};

/// 列の色（12 色）。(ライト, ダーク)。
/// 色相を 30° ずつずらし、隣の列とは色相が 150° 離れるよう並べている。
#[expect(
    clippy::unreadable_literal,
    reason = "色コードは #rrggbb と同じ並びで書くほうが読みやすい"
)]
const PALETTE: [(u32, u32); 12] = [
    (0xc0392b, 0xe06c75), // 赤
    (0x00876b, 0x4ec9a0), // 青緑
    (0xad1f8a, 0xe27ad0), // 赤紫
    (0x5b8c00, 0xb5d36b), // 黄緑
    (0x3f51b5, 0x8c9eff), // 藍
    (0xd35400, 0xf0a050), // 橙
    (0x00838f, 0x56b6c2), // 水色
    (0xc2185b, 0xf48fb1), // 桃
    (0x2e7d32, 0x98c379), // 緑
    (0x8e44ad, 0xc678dd), // 紫
    (0x9a7d0a, 0xe5c07b), // 黄
    (0x1f6feb, 0x61afef), // 青
];

/// 言語名が CSV / TSV なら区切り文字を返す。
pub fn delimiter_for(language: &str) -> Option<u8> {
    match language {
        "csv" => Some(delimited::COMMA),
        "tsv" => Some(delimited::TAB),
        _ => None,
    }
}

/// エディタコンポーネントに渡すハイライトの作り方。CSV / TSV 以外の言語では何も返さない。
///
/// 差し込むと gpui-component の Tree-sitter のハイライトは使われなくなるので、
/// CSV / TSV のエディタにだけ設定する。
///
/// `custom` は設定の `theme.csv_palette`。なければ配色（明るい / 暗い）に合わせた 12 色を使う。
pub fn factory(dark: bool, custom: Option<&Palette>) -> InputHighlighterFactory {
    let colors: Rc<[Hsla]> = match custom {
        Some(palette) => palette
            .colors()
            .iter()
            .map(|color| Hsla::from(rgb(color.to_u32())))
            .collect(),
        None => PALETTE
            .iter()
            .map(|&(light, dark_color)| Hsla::from(rgb(if dark { dark_color } else { light })))
            .collect(),
    };
    Rc::new(move |language: &str| {
        let delimiter = delimiter_for(language)?;
        Some(Box::new(DelimitedHighlighter {
            language: SharedString::from(language.to_string()),
            delimiter,
            colors: colors.clone(),
            cells: Vec::new(),
        }) as Box<dyn InputHighlighter>)
    })
}

struct DelimitedHighlighter {
    language: SharedString,
    delimiter: u8,
    /// 列の色（1 色以上。列番号で繰り返す）
    colors: Rc<[Hsla]>,
    cells: Vec<Cell>,
}

impl DelimitedHighlighter {
    /// テキスト全体を列に分け直す。
    ///
    /// クォートの中の改行で列がずれるので、編集した行だけでは決まらない。
    /// 毎回全体を見直す（かかった時間は `csv.tokenize` として記録される。重ければ、編集した場所から後ろだけ見直す）。
    fn retokenize(&mut self, text: &Rope) {
        let _span = crate::telemetry::span("csv.tokenize");
        self.cells = delimited::tokenize(&text.to_string(), self.delimiter);
    }
}

impl InputHighlighter for DelimitedHighlighter {
    fn language(&self) -> SharedString {
        self.language.clone()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        self.retokenize(text);
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        // 最後の編集のあとのテキストだけ見れば足りる
        if let Some((_, text)) = edits.last() {
            self.retokenize(text);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        // エディタコンポーネントの約束: `range` を隙間なく覆う、重ならない範囲の並びを返す
        let mut styles = Vec::new();
        let mut cursor = range.start;
        for cell in delimited::overlapping(&self.cells, range) {
            let start = cell.range.start.max(range.start);
            let end = cell.range.end.min(range.end);
            if cursor < start {
                styles.push((cursor..start, HighlightStyle::default()));
            }
            // 色は 1 色以上ある（既定は 12 色、設定の `Palette` は空にできない）
            let color = self.colors.get(cell.column % self.colors.len().max(1));
            styles.push((
                start..end,
                HighlightStyle {
                    color: color.copied(),
                    ..HighlightStyle::default()
                },
            ));
            cursor = end;
        }
        if cursor < range.end {
            styles.push((cursor..range.end, HighlightStyle::default()));
        }
        styles
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}
