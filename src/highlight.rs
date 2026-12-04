//! シンタックスハイライトを gpui-component のエディタコンポーネントに渡す。
//!
//! 色の付け方は言語の定義（`zz_core::syntax::Engine`）で決まる:
//!
//! - `Grammar` / `Plain`: エディタコンポーネントの Tree-sitter に任せる（ここでは言語名を渡すだけ）
//! - `Table`（CSV / TSV）: 列ごとの色。列分けは `zz_core` の `syntax::delimited`
//! - `Rules`: 定義ファイルの正規表現のルール（`syntax::rules`）。色はテーマの `syntax` から名前で引く
//!
//! `Table` と `Rules` は、エディタコンポーネントのハイライトの差し込み口（`InputHighlighter`）を使う。
//! エディタコンポーネントは描く範囲の色だけを `styles` で聞いてくるので、大きなファイルでも色を付けるのは
//! 見えている行だけで済む。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};
use gpui_kit::{Context, HighlightStyle, Hsla, SharedString, Window, rgb};
use zz_core::config::Palette;
use zz_core::sheet::Delimiter;
use zz_core::syntax::delimited::{self, Cell};
use zz_core::syntax::rules::{LineStates, RuleSet, ScopeId};
use zz_core::syntax::{Engine, Language};
use zz_core::text::TextSource;

use crate::rope_text::RopeText;

/// ルールで色を付ける言語を、エディタコンポーネントに渡すときの名前の頭。
/// Tree-sitter の文法の名前（`json` `bash` など）とぶつからないようにする
const RULES_PREFIX: &str = "zz-rules:";

/// エディタコンポーネントに渡す言語名（`EditorState::language` / `set_highlighter`）。
///
/// 差し込み口の作り方（[`factory`]）は名前しか受け取れないので、ルールの言語は名前に言語の名前を入れておき、
/// そこから言語の一覧を引き直す
pub fn editor_language(language: &Language) -> String {
    match language.engine() {
        Engine::Plain => "text".to_string(),
        Engine::Grammar(name) => name.clone(),
        Engine::Table(Delimiter::Comma) => "csv".to_string(),
        Engine::Table(Delimiter::Tab) => "tsv".to_string(),
        Engine::Rules(_) => format!("{RULES_PREFIX}{}", language.name()),
    }
}

/// ハイライトを差し込む言語か（列ごとの色か、ルール）。
///
/// 差し込むと gpui-component の Tree-sitter のハイライトは使われなくなるので、
/// [`factory`] はこれが `true` の言語のエディタにだけ設定する
pub fn plugs_in(language: &Language) -> bool {
    match language.engine() {
        Engine::Table(_) | Engine::Rules(_) => true,
        Engine::Plain | Engine::Grammar(_) => false,
    }
}

/// 言語名が CSV / TSV なら区切り文字を返す
fn delimiter_for(language: &str) -> Option<u8> {
    match language {
        "csv" => Some(delimited::COMMA),
        "tsv" => Some(delimited::TAB),
        _ => None,
    }
}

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

/// エディタコンポーネントに渡すハイライトの作り方。[`editor_language`] の名前から、列ごとの色かルールの
/// ハイライトを作る。それ以外の言語では何も返さない。
///
/// 差し込むと gpui-component の Tree-sitter のハイライトは使われなくなるので、
/// [`plugs_in`] の言語のエディタにだけ設定する。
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
        if let Some(delimiter) = delimiter_for(language) {
            return Some(Box::new(DelimitedHighlighter {
                language: SharedString::from(language.to_string()),
                delimiter,
                colors: colors.clone(),
                cells: Vec::new(),
            }) as Box<dyn InputHighlighter>);
        }
        let name = language.strip_prefix(RULES_PREFIX)?;
        let rules = crate::languages::current().by_name(name)?.rules()?.clone();
        Some(Box::new(RuleHighlighter {
            language: SharedString::from(language.to_string()),
            rules,
            text: Rope::new(),
            states: RefCell::new(LineStates::new()),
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

/// 定義ファイルのルールで色を付ける
struct RuleHighlighter {
    language: SharedString,
    rules: RuleSet,
    /// 最後に知らされたテキスト（Rope の写しは安い）
    text: Rope,
    /// 行頭の状態の覚え書き。`styles` は `&self` なので `RefCell` に入れる
    states: RefCell<LineStates>,
}

impl RuleHighlighter {
    /// テキストが変わった。`line` 行目より後ろの、行頭の状態の覚え書きを捨てる
    fn changed(&mut self, text: &Rope, line: usize) {
        self.text = text.clone();
        self.states.get_mut().invalidate_from(line);
    }
}

/// 編集の始まりの行（編集のあとのテキストで数える。始まりより前は編集で変わらない）
fn edited_line(edit: &InputEdit, text: &Rope) -> usize {
    RopeText(text).line_of(edit.start_byte)
}

impl InputHighlighter for RuleHighlighter {
    fn language(&self) -> SharedString {
        self.language.clone()
    }

    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        // 編集の位置が分からなければ、先頭から見直す
        let line = edit.map_or(0, |edit| edited_line(&edit, text));
        self.changed(text, line);
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        // どの編集の始まりよりも前の行は変わっていない。いちばん上の行から後ろを見直す
        let line = edits
            .iter()
            .map(|(edit, text)| edited_line(edit, text))
            .min();
        if let (Some(line), Some((_, text))) = (line, edits.last()) {
            self.changed(text, line);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let _span = crate::telemetry::span("highlight.rules");
        let runs = scope_runs(
            &self.rules,
            &mut self.states.borrow_mut(),
            &RopeText(&self.text),
            range,
        );
        runs.into_iter()
            .map(|(range, scope)| {
                let style = scope.map_or_else(HighlightStyle::default, |scope| {
                    resolve_style(resolver, self.rules.scope_name(scope))
                });
                (range, style)
            })
            .collect()
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// `range` を隙間なく覆う、重ならない範囲の並び（エディタコンポーネントの約束）。色のない所は `None`。
///
/// 色を付けるのは `range` に重なる行だけ。最初の行の行頭の状態は `states` から引き（分かっていなければ、
/// 分かっている行から順に読んで求める）、あとは行ごとに次の行の状態を受け渡す
fn scope_runs<T: TextSource + ?Sized>(
    rules: &RuleSet,
    states: &mut LineStates,
    text: &T,
    range: &Range<usize>,
) -> Vec<(Range<usize>, Option<ScopeId>)> {
    let mut runs = Vec::new();
    if range.is_empty() {
        return runs;
    }
    let mut cursor = range.start;
    let first = text.line_of(range.start.min(text.len()));
    let mut state = states.state_at(first, rules, text);
    for line in first..text.line_count() {
        let line_start = text.line_start(line);
        if line_start >= range.end {
            break;
        }
        let (spans, next) = rules.highlight_line(&text.line(line), state);
        state = next;
        for span in spans {
            let start = (line_start + span.range.start).max(cursor);
            let end = (line_start + span.range.end).min(range.end);
            if start >= end {
                continue;
            }
            if cursor < start {
                runs.push((cursor..start, None));
            }
            runs.push((start..end, Some(span.scope)));
            cursor = end;
        }
    }
    if cursor < range.end {
        runs.push((cursor..range.end, None));
    }
    runs
}

/// 色の名前からスタイルを引く。テーマになければ、名前の末尾の `.xxx` を落として引き直す
/// （`variable.special` → `variable`）。どれもなければ色を付けない
fn resolve_style(resolver: &dyn HighlightStyleResolver, name: &str) -> HighlightStyle {
    let mut name = name;
    loop {
        if let Some(style) = resolver.style(name) {
            return style;
        }
        match name.rfind('.') {
            Some(dot) => name = &name[..dot],
            None => return HighlightStyle::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::syntax::{Languages, Syntax};
    use zz_core::text::Buffer;

    const DEFINITION: &str = r#"
name = "Test"

[[rules]]
begin = '/\*'
end = '\*/'
scope = "comment"

[[rules]]
match = '"[^"]*"'
scope = "string"

[[rules]]
match = '\b\d+\b'
scope = "number"
"#;

    const TEXT: &str = "a = 12 /* あ\nまだ \"x\" コメント */ \"文字\" 3\n\nlast 45";

    fn rules() -> RuleSet {
        Syntax::parse(DEFINITION).unwrap().rules().unwrap().clone()
    }

    /// 色の付いた所を (文字列, 色の名前) の並びにする
    fn painted(rules: &RuleSet, range: Range<usize>) -> Vec<(&'static str, String)> {
        scope_runs(rules, &mut LineStates::new(), &Buffer::new(TEXT), &range)
            .into_iter()
            .filter_map(|(range, scope)| Some((&TEXT[range], rules.scope_name(scope?).to_string())))
            .collect()
    }

    #[test]
    fn paints_whole_text_across_lines() {
        let rules = rules();
        let named = |text: &'static str, scope: &str| (text, scope.to_string());
        assert_eq!(
            painted(&rules, 0..TEXT.len()),
            [
                named("12", "number"),
                named("/* あ", "comment"),
                named("まだ \"x\" コメント */", "comment"),
                named("\"文字\"", "string"),
                named("3", "number"),
                named("45", "number"),
            ]
        );
    }

    #[test]
    fn range_starting_inside_block_knows_the_line_state() {
        let rules = rules();
        let second_line = TEXT.find("まだ").unwrap();
        let painted = painted(&rules, second_line..TEXT.len());
        assert_eq!(painted[0].1, "comment", "前の行から開いたままのコメント");
        assert_eq!(painted[1], ("\"文字\"", "string".to_string()));
    }

    /// どの範囲を聞かれても、範囲を隙間なく覆い、重ならず、全体を塗ったときと同じ色になる
    #[test]
    fn runs_cover_any_range_without_gaps_or_overlaps() {
        let rules = rules();
        let text = Buffer::new(TEXT);
        let whole = scope_runs(&rules, &mut LineStates::new(), &text, &(0..TEXT.len()));
        let scope_at = |offset: usize| {
            whole
                .iter()
                .find(|(range, _)| range.contains(&offset))
                .and_then(|(_, scope)| *scope)
        };
        let boundaries: Vec<usize> = (0..=TEXT.len())
            .filter(|&offset| TEXT.is_char_boundary(offset))
            .collect();
        // 覚え書きを使い回しても（聞かれる順がばらばらでも）結果は変わらない
        let mut states = LineStates::new();
        for &start in boundaries.iter().rev() {
            for &end in boundaries.iter().filter(|&&end| end >= start) {
                let runs = scope_runs(&rules, &mut states, &text, &(start..end));
                let mut cursor = start;
                for (range, scope) in &runs {
                    assert_eq!(range.start, cursor, "{start}..{end}: {runs:?}");
                    assert!(range.start < range.end, "{start}..{end}: {runs:?}");
                    assert_eq!(*scope, scope_at(range.start), "{start}..{end}: {runs:?}");
                    assert_eq!(*scope, scope_at(range.end - 1), "{start}..{end}: {runs:?}");
                    cursor = range.end;
                }
                assert_eq!(cursor, end, "{start}..{end}: {runs:?}");
            }
        }
    }

    #[test]
    fn range_past_the_end_is_still_covered() {
        let rules = rules();
        let text = Buffer::new("12");
        let runs = scope_runs(&rules, &mut LineStates::new(), &text, &(1..5));
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].0, 1..2);
        assert!(runs[0].1.is_some());
        assert_eq!(runs[1], (2..5, None));
    }

    #[test]
    fn edit_invalidates_states_after_the_edited_line() {
        let rules = rules();
        let mut states = LineStates::new();
        let before = Buffer::new("/* a\nb\nc 1");
        let last = before.line_start(2)..before.len();
        let runs = scope_runs(&rules, &mut states, &before, &last);
        assert_eq!(runs.len(), 1, "コメントの中: {runs:?}");
        // 1 行目でコメントを閉じる
        let after = Buffer::new("/* a */\nb\nc 1");
        states.invalidate_from(0);
        let last = after.line_start(2)..after.len();
        let runs = scope_runs(&rules, &mut states, &after, &last);
        let number = runs.last().and_then(|(_, scope)| *scope).unwrap();
        assert_eq!(rules.scope_name(number), "number");
    }

    struct Theme;

    impl HighlightStyleResolver for Theme {
        fn style(&self, name: &str) -> Option<HighlightStyle> {
            (name == "variable").then(|| HighlightStyle {
                fade_out: Some(0.5),
                ..HighlightStyle::default()
            })
        }
    }

    #[test]
    fn style_falls_back_to_parent_scope_name() {
        let direct = resolve_style(&Theme, "variable");
        assert_eq!(direct.fade_out, Some(0.5));
        assert_eq!(resolve_style(&Theme, "variable.special.x"), direct);
        assert_eq!(
            resolve_style(&Theme, "comment.doc"),
            HighlightStyle::default()
        );
    }

    #[test]
    fn editor_language_names_per_engine() {
        let languages = Languages::builtin();
        let name = |language: &str| editor_language(&languages.by_name(language).unwrap());
        assert_eq!(editor_language(&languages.plain()), "text");
        assert_eq!(name("Shell"), "bash");
        assert_eq!(name("CSV"), "csv");
        assert_eq!(name("TSV"), "tsv");
        assert_eq!(name("Config"), "zz-rules:Config");
        for language in languages.all() {
            let plugged = delimiter_for(&editor_language(language)).is_some()
                || editor_language(language).starts_with(RULES_PREFIX);
            assert_eq!(plugs_in(language), plugged, "{}", language.name());
        }
    }
}
