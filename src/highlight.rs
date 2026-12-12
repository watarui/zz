//! シンタックスハイライトを gpui-component のエディタコンポーネントに渡す。
//!
//! 色の付け方は言語の定義（`zz_core::syntax::Engine`）で決まる:
//!
//! - `Grammar` / `Plain`: エディタコンポーネントの Tree-sitter に任せる（ここでは言語名を渡すだけ）。
//!   gpui-kit の文法の一覧にない文法は、起動のときに [`register_grammars`] で足す
//! - `Table`（CSV / TSV）: 列ごとの色。列分けは `zz_core::syntax::delimited`、色は設定・テーマファイル・組み込みの
//!   順に決め、どの出どころの色も本文の地の上で読める濃さに直す（[`ColumnColors`]・[`readable`]）
//! - `Rules`: 定義ファイルの正規表現のルール（`zz_core::syntax::rules`）。色はテーマの `syntax` から名前で引く
//! - `Records`（固定長のレコード）: 項目ごとの背景の色。項目分けは `zz_core::syntax::record_fields`、色は
//!   テーマの色を薄めたもの（[`FieldTints`]）
//!
//! `Table`・`Rules`・`Records` は、どれも 1 行ずつ色を付ける（`zz_core::syntax::lines::LineScanner`）ので、
//! エディタコンポーネントのハイライトの差し込み口（`InputHighlighter`）には同じ [`LineHighlighter`] で載せる。
//! エディタコンポーネントは描く範囲の色だけを `styles` で聞いてくるので、色を付けるのは見えている行だけ、
//! 編集されたら覚え書きを編集した行から後ろだけ捨てる。テキスト全体の写しは作らない。
//!
//! Markdown のプレビューのコードブロックにも、同じ 3 つの色の付け方（Tree-sitter・ルール・列の色）で色を付ける
//! （[`code_block_highlighter`]。固定長のレコードの項目の色は付けない）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::input::language_config::LanguageConfig;
use gpui_kit::base::input::{
    AutoClosingPair, BracketPair, EditorState, FoldRange, HighlightStyleResolver, InputEdit,
    InputHighlighter, InputHighlighterFactory, Rope, SyntaxContext, set_language_config,
};
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::{
    GrammarConfig, HighlightTheme, LanguageRegistry, SyntaxHighlighter,
};
use gpui_kit::{App, Context, HighlightStyle, Hsla, SharedString, Window, rgb};
use zz_core::app::records::FieldMasking;
use zz_core::config::mode_colors::MIN_CONTRAST;
use zz_core::config::{AppConfig, Palette};
use zz_core::sheet::Delimiter;
use zz_core::syntax::delimited::Delimited;
use zz_core::syntax::lines::{LineScanner, LineStates, runs};
use zz_core::syntax::record_fields::{Cover, FieldPaint, FieldTint};
use zz_core::syntax::{Engine, Language, Languages, code_block_word};
use zz_core::text::{StringText, TextSource};

use crate::rope_text::RopeText;

/// ルールで色を付ける言語を、エディタコンポーネントに渡すときの名前の頭。
/// Tree-sitter の文法の名前（`json` `bash` など）とぶつからないようにする
const RULES_PREFIX: &str = "zz-rules:";

/// 固定長のレコードの言語を、エディタコンポーネントに渡すときの名前。どのレコードの言語も同じ名前にする
/// （定義は [`factory`] が持つので、名前から引き直さない）
pub const RECORDS_LANGUAGE: &str = "zz-records";

/// エディタコンポーネントに渡す言語名（`EditorState::language` / `set_highlighter`）。
///
/// 差し込み口の作り方（[`factory`]）は名前しか受け取れないので、ルールの言語は名前に言語の名前を入れておき、
/// そこから言語の一覧を引き直す
pub fn editor_language(language: &Language) -> String {
    match language.engine() {
        Engine::Plain => "text".to_string(),
        Engine::Records(_) => RECORDS_LANGUAGE.to_string(),
        Engine::Grammar(name) => name.clone(),
        Engine::Table(Delimiter::Comma) => "csv".to_string(),
        Engine::Table(Delimiter::Tab) => "tsv".to_string(),
        Engine::Rules(_) => format!("{RULES_PREFIX}{}", language.name()),
    }
}

/// 色を付けないタブで、エディタコンポーネントに渡す言語の名前の頭。文法の一覧にない名前にして、Tree-sitter の
/// 解析（色付け・折りたたみの候補・括弧を補うときに文字列の中かを見る解析）をどれも作らせない
const PLAIN_PREFIX: &str = "zz-plain:";

/// 色を付けないタブ（大きいテキスト・`:set nosyntax`）で、エディタコンポーネントに渡す言語の名前。
///
/// エディタコンポーネントは、渡した名前で色の付け方と編集の決まり（括弧・引用符を補う・括弧のあとの字下げ）の
/// 両方を引く。プレーンテキストの名前（`text`）にすると、編集の決まりもプレーンテキストのもの（どれもしない）に
/// なるので、文法の一覧にない名前（`zz-plain:rust` など）にして、編集の決まりは元の言語と同じにする。
/// エディタコンポーネントの決まりは、JSON・Python・プレーンテキストのほかは、知らない名前と同じ既定のもの（丸・
/// 角・波括弧と 2 種の引用符を補い、括弧で字下げする）。JSON の決まりは、この名前に写す
/// （[`register_editing_rules`]）。Python の `:` のあとの字下げは写さない（決まりに正規表現が要る）。
/// 文字列やコメントの中かは見ない（解析しないので、どこでも括弧を補う）。
///
/// 固定長のレコードは、プレーンテキストの名前にする（編集の決まりはどちらも「何も補わない」）
pub fn unhighlighted_language(language: &Language) -> String {
    match language.engine() {
        Engine::Plain | Engine::Records(_) => "text".to_string(),
        Engine::Grammar(_) | Engine::Table(_) | Engine::Rules(_) => {
            format!("{PLAIN_PREFIX}{}", editor_language(language))
        }
    }
}

/// 色を付けない JSON のタブの名前（[`unhighlighted_language`]）
const PLAIN_JSON: &str = "zz-plain:json";

/// 色を付けないタブの名前（[`unhighlighted_language`]）に、元の言語の編集の決まりを写す。既定の決まりと違う
/// 言語（JSON）だけ。写すのは gpui-component の JSON の決まり（波括弧・角括弧と `"` だけを補い、文字列と
/// コメントの中では補わない）と同じもの。
///
/// 固定長のレコードの名前（[`RECORDS_LANGUAGE`]）には、プレーンテキストと同じく何も補わない決まりを置く。
/// エディタコンポーネントは知らない名前に既定の決まり（括弧と引用符を補う）を当てるので、置かないと `(` を打つと
/// 2 字入り、行の長さが変わる。エディタを作るたびに呼んでよい（同じ名前の決まりを置き換える）
pub fn register_editing_rules(cx: &mut App) {
    let pairs = [
        AutoClosingPair::new("{", "}"),
        AutoClosingPair::new("[", "]"),
        AutoClosingPair::new("\"", "\""),
    ]
    .into_iter()
    .map(|pair| pair.not_in([SyntaxContext::String, SyntaxContext::Comment]));
    let json = LanguageConfig::default()
        .brackets([BracketPair::new("{", "}"), BracketPair::new("[", "]")])
        .auto_closing_pairs(pairs);
    set_language_config(PLAIN_JSON, json, cx);
    let records = LanguageConfig::default()
        .brackets(Vec::new())
        .auto_closing_pairs(Vec::new());
    set_language_config(RECORDS_LANGUAGE, records, cx);
}

/// gpui-kit の文法の一覧にない Tree-sitter の文法を、エディタコンポーネントの文法の一覧に足す
/// （起動のときに 1 回。言語の定義ファイルの `grammar` の名前で引かれる）。
///
/// 色の付け方（highlights）と、中に別の言語を埋め込む所（injections。Nix の `buildPhase = ''…''` の
/// シェルなど）は、文法の crate に入っているものを使う
pub fn register_grammars() {
    LanguageRegistry::singleton().register(
        "nix",
        &GrammarConfig::new(
            "nix",
            tree_sitter_nix::LANGUAGE.into(),
            vec![SharedString::from("bash")],
            tree_sitter_nix::HIGHLIGHTS_QUERY,
            tree_sitter_nix::INJECTIONS_QUERY,
            "",
        ),
    );
}

/// ハイライトを差し込む言語か（列ごとの色・ルール・固定長のレコードの項目の色）。
///
/// 差し込むと gpui-component の Tree-sitter のハイライトは使われなくなるので、
/// [`factory`] はこれが `true` の言語のエディタにだけ設定する
pub fn plugs_in(language: &Language) -> bool {
    match language.engine() {
        Engine::Table(_) | Engine::Rules(_) | Engine::Records(_) => true,
        Engine::Plain | Engine::Grammar(_) => false,
    }
}

/// 言語名が CSV / TSV なら区切り文字を返す
fn delimiter_for(language: &str) -> Option<Delimiter> {
    match language {
        "csv" => Some(Delimiter::Comma),
        "tsv" => Some(Delimiter::Tab),
        _ => None,
    }
}

/// テーマファイルに列の色（`csv.columns`）がないときの 12 色。(ライト, ダーク)。
/// 同梱の zz Light / zz Dark に書いた色と同じ（`crate::theme` のテストで確かめている）。
/// 色相を 30° ずつずらし、隣の列とは色相が 150° 離れるよう並べている。
#[expect(
    clippy::unreadable_literal,
    reason = "色コードは #rrggbb と同じ並びで書くほうが読みやすい"
)]
const BUILT_IN: [(u32, u32); 12] = [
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

/// 本文の背景色（色分けのテーマが持つ。なければ画面の背景色）。
///
/// 色分けのテーマを読むのはこの層なので、本文を描く側（`document_view`）もここから引く
pub(crate) fn editor_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    theme
        .highlight_theme
        .style
        .editor_background
        .unwrap_or(theme.background)
}

/// 色を、地 `background` の上で読める色にする（コントラスト比を [`MIN_CONTRAST`] 以上に。白か黒のうち地との比が
/// 高いほうへ寄せるだけなので、色相は残り、列どうしも見分けられる）。すでに満たしていればその色のまま
/// （`zz_core::config::Color::separated_from`）。
///
/// 半透明の色は、地に重ねた色で考える（`crate::theme` のラベルの色と同じ考え方）。
/// 読む字の色（列の色・レコードの形に合わない所の色）に当てる
fn readable(color: Hsla, background: Hsla) -> Hsla {
    let separated = crate::theme::to_color(background.blend(color))
        .separated_from(crate::theme::to_color(background), MIN_CONTRAST);
    Hsla::from(rgb(separated.to_u32()))
}

/// CSV / TSV の列の色（1 色以上。列の番号で繰り返す）。
///
/// 設定の `theme.csv_palette`、今の配色のテーマファイルの `csv.columns`（[`crate::theme::csv_columns`]）、
/// 組み込みの 12 色（配色の明るい / 暗いに合わせる）の順に、あるものを使い、どの出どころの色も本文の地の上で
/// 読める濃さに直す（[`readable`]。薄い色を書いたテーマ・設定でも、字が地に埋もれない）。
/// 色はハイライトの作り方（[`factory`]）を作るときに決まるので、これが変わったら作り直して差し込み直す。
/// 作り直すかを比べられるよう、決めた色を値として持つ（同じ暗い配色どうしでテーマを替えても、
/// 本文の地だけが変わって色が変わったときも気づける）
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnColors(Rc<[Hsla]>);

impl ColumnColors {
    /// 今の配色と設定から。色は本文の地（`editor_background`）の上で読める濃さに直す
    pub fn current(config: &AppConfig, cx: &App) -> Self {
        Self::choose(
            config.theme.csv_palette.as_ref(),
            crate::theme::csv_columns(cx),
            cx.theme().mode.is_dark(),
        )
        .readable_on(editor_background(cx))
    }

    /// 設定の色、テーマの色（1 色以上）、組み込みの色の順に、あるものを使う
    fn choose(custom: Option<&Palette>, themed: Option<Rc<[Hsla]>>, dark: bool) -> Self {
        match (custom, themed) {
            (Some(palette), _) => Self::from(palette),
            (None, Some(themed)) => Self(themed),
            (None, None) => Self::built_in(dark),
        }
    }

    /// 列ごとの色（1 色以上）
    pub(crate) fn colors(&self) -> Rc<[Hsla]> {
        self.0.clone()
    }

    /// どの色も、地 `background` の上で読める濃さに直したもの（[`readable`]）。
    /// テストが「この地ならこの色になる」と書けるよう、`crate` の中には開けてある
    pub(crate) fn readable_on(&self, background: Hsla) -> Self {
        Self(
            self.0
                .iter()
                .map(|&color| readable(color, background))
                .collect(),
        )
    }

    /// テーマファイルに列の色がないときの 12 色（配色が暗いか明るいかで選ぶ）
    pub(crate) fn built_in(dark: bool) -> Self {
        Self(
            BUILT_IN
                .iter()
                .map(|&(light, dark_color)| Hsla::from(rgb(if dark { dark_color } else { light })))
                .collect(),
        )
    }
}

/// 設定の `theme.csv_palette` の色
impl From<&Palette> for ColumnColors {
    fn from(palette: &Palette) -> Self {
        Self(
            palette
                .colors()
                .iter()
                .map(|color| Hsla::from(rgb(color.to_u32())))
                .collect(),
        )
    }
}

/// レコードの形に合わない所の色（赤紫。(ライト, ダーク)）: [`misfit_color`]
#[expect(
    clippy::unreadable_literal,
    reason = "色コードは #rrggbb と同じ並びで書くほうが読みやすい"
)]
const MISFIT: (u32, u32) = (0xad1f8a, 0xe27ad0);

/// レコードの形に合わない所の色（赤紫。濃さは使う所で決める）。`values` にない値の項目の色と、長さの違う行の印に
/// 使う。検索の一致（`warning`）とも、変更箇所の印（`success`・`warning`・`danger`）とも見分けられる色にする。
/// テーマには持たせず、配色の明るい / 暗い（`dark`）で選ぶ
pub fn misfit_color(dark: bool) -> Hsla {
    let (light, dark_color) = MISFIT;
    Hsla::from(rgb(if dark { dark_color } else { light }))
}

/// 今の配色で、本文の地の上で読めるレコードの形に合わない所の色（[`misfit_color`] を本文の地から離した色。
/// [`readable`]）。字と印に塗る色なので、列の色と同じ基準（コントラスト比 [`MIN_CONTRAST`] 以上）にする。
/// 同梱のテーマはどれも満たしているので色は変わらず、薄い地を書いたテーマでだけ濃くなる
pub fn readable_misfit_color(cx: &App) -> Hsla {
    readable(
        misfit_color(cx.theme().mode.is_dark()),
        editor_background(cx),
    )
}

/// 固定長のレコードの項目の色（[`FieldTint`] の 3 つ）。どれも背景に塗る（文字は本文の色のまま）。
///
/// テーマの色を薄めて作るので、どのテーマでも付き、設定は増えない。色と濃さを替えるときは [`FieldTints::current`]
/// だけを直す。色はハイライトの作り方（[`factory`]）を作るときに決まるので、配色が変わったら作り直して差し込み直す
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldTints {
    /// 種類の中で偶数番目（0 から数える）の項目
    even: Hsla,
    /// 奇数番目の項目
    odd: Hsla,
    /// `values` にない値の項目
    unknown_value: Hsla,
}

impl FieldTints {
    /// 今の配色から: 偶数番目は本文の文字の色（`foreground`）、奇数番目は `info` を薄めた色で、明るい配色では 7%・
    /// 18%、暗い配色では 12%・30%（暗い地の上では、明るい配色と同じ濃さだと項目の切れ目が見えない）。`values` に
    /// ない値は、レコードの形に合わない所の色（[`readable_misfit_color`]。本文の地から離した色）を 30% に薄めた色
    /// （検索の一致の色と見分ける）。明るい / 暗いの見分けは、列の色（[`ColumnColors::current`]）と同じ
    pub fn current(cx: &App) -> Self {
        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        let (even, odd) = if dark { (0.12, 0.30) } else { (0.07, 0.18) };
        Self {
            even: theme.foreground.opacity(even),
            odd: theme.info.opacity(odd),
            unknown_value: readable_misfit_color(cx).opacity(0.30),
        }
    }

    /// 項目の色の種類の色
    pub(crate) fn of(self, tint: FieldTint) -> Hsla {
        match tint {
            FieldTint::Even => self.even,
            FieldTint::Odd => self.odd,
            FieldTint::UnknownValue => self.unknown_value,
        }
    }
}

/// エディタコンポーネントに渡すハイライトの作り方。[`editor_language`] の名前から、列ごとの色・ルール・固定長の
/// レコードの項目の色のハイライトを作る。それ以外の言語では何も返さない。
///
/// 固定長のレコードの形は、名前から引き直さず `language`（タブの言語）から取って持つ。言語の一覧は
/// プロセスで 1 つなので、引き直すと、タブにだけ渡した定義（テスト）や読み直す前の定義を使えない。定義が替わったら
/// 作り直す（`DocumentView::sync_language`）。
///
/// 差し込むと gpui-component の Tree-sitter のハイライトは使われなくなるので、
/// [`plugs_in`] の言語のエディタにだけ設定する。
pub fn factory(
    column_colors: &ColumnColors,
    tints: FieldTints,
    masking: FieldMasking,
    tinted: bool,
    language: &Language,
) -> InputHighlighterFactory {
    let colors = column_colors.colors();
    let layout = language.records().cloned();
    Rc::new(move |language: &str| {
        let name = SharedString::from(language.to_string());
        if language == RECORDS_LANGUAGE {
            let paint = move |paint, _: &dyn HighlightStyleResolver| {
                field_style(tints, tinted, masking, paint)
            };
            return Some(Box::new(LineHighlighter::new(
                name,
                layout.clone()?,
                "highlight.records",
                paint,
            )) as Box<dyn InputHighlighter>);
        }
        if let Some(delimiter) = delimiter_for(language) {
            let colors = colors.clone();
            let paint =
                move |column: usize, _: &dyn HighlightStyleResolver| column_style(&colors, column);
            return Some(Box::new(LineHighlighter::new(
                name,
                Delimited::new(delimiter),
                "highlight.table",
                paint,
            )) as Box<dyn InputHighlighter>);
        }
        let language = crate::languages::current().by_name(language.strip_prefix(RULES_PREFIX)?)?;
        let rules = language.rules()?.clone();
        let names = rules.clone();
        let paint = move |scope, resolver: &dyn HighlightStyleResolver| {
            resolve_style(resolver, names.scope_name(scope))
        };
        Some(
            Box::new(LineHighlighter::new(name, rules, "highlight.rules", paint))
                as Box<dyn InputHighlighter>,
        )
    })
}

/// 列の色（色は 1 色以上ある（[`ColumnColors`]）。列の番号で繰り返す）
fn column_style(colors: &[Hsla], column: usize) -> HighlightStyle {
    HighlightStyle {
        color: colors.get(column % colors.len().max(1)).copied(),
        ..HighlightStyle::default()
    }
}

/// 項目の塗り: 項目は背景だけを塗る（文字の色は本文のまま。空白で埋めた項目も、端が見える）。色付けを切ったタブ
/// （`tinted` が偽）は塗らない。伏せているとき（`masking`）は、伏せる項目と読めない行の字を `fade_out` で消す
/// （字の色の alpha は、上流が下の色と混ぜて捨てるので効かない）。`●` は Shell が上に重ねる
fn field_style(
    tints: FieldTints,
    tinted: bool,
    masking: FieldMasking,
    paint: FieldPaint,
) -> HighlightStyle {
    let masks = masking == FieldMasking::Masked;
    match paint {
        FieldPaint::Field { tint, cover } => HighlightStyle {
            background_color: tinted.then(|| tints.of(tint)),
            fade_out: (masks && cover == Cover::Masked).then_some(1.0),
            ..HighlightStyle::default()
        },
        FieldPaint::Unreadable => HighlightStyle {
            fade_out: masks.then_some(1.0),
            ..HighlightStyle::default()
        },
    }
}

/// 色の種類を、エディタコンポーネントのスタイルにする関数
type Paint<M> = Box<dyn Fn(M, &dyn HighlightStyleResolver) -> HighlightStyle>;

/// 1 行ずつ色を付けるもの（[`LineScanner`]）を、エディタコンポーネントの差し込み口に載せる
struct LineHighlighter<L: LineScanner> {
    language: SharedString,
    scanner: L,
    paint: Paint<L::ColorTag>,
    /// 処理時間を記録する名前（`crate::instrument`）
    span: &'static str,
    /// 最後に知らされたテキスト（Rope の写しは安い）
    text: Rope,
    /// 行頭の状態の覚え書き。`styles` は `&self` なので `RefCell` に入れる
    states: RefCell<LineStates<L::State>>,
}

impl<L: LineScanner> LineHighlighter<L> {
    fn new(
        language: SharedString,
        scanner: L,
        span: &'static str,
        paint: impl Fn(L::ColorTag, &dyn HighlightStyleResolver) -> HighlightStyle + 'static,
    ) -> Self {
        Self {
            language,
            scanner,
            paint: Box::new(paint),
            span,
            text: Rope::new(),
            states: RefCell::new(LineStates::new()),
        }
    }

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

impl<L: LineScanner + 'static> InputHighlighter for LineHighlighter<L> {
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
        let _span = crate::instrument::span(self.span);
        let runs = runs(
            &self.scanner,
            &mut self.states.borrow_mut(),
            &RopeText(&self.text),
            range,
        );
        runs.into_iter()
            .map(|(range, mark)| {
                let style =
                    mark.map_or_else(HighlightStyle::default, |mark| (self.paint)(mark, resolver));
                (range, style)
            })
            .collect()
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Markdown のプレビューのコードブロックの色付け（`TextView` に渡す）
pub type CodeBlockHighlighter =
    dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync;

/// Markdown のプレビューのコードブロックに、エディタと同じ色を付けるもの。コードブロックに書いた言語を zz の言語に
/// 当て（[`Languages::for_code_block`]）、その言語の色の付け方（Tree-sitter・ルール・列の色）で塗る。zz の言語に
/// なければ、エディタコンポーネントの文法の一覧から名前で引く。
///
/// `TextView` は塗った色を、渡したものが同じ `Arc` の間だけ覚えておくので、作り直すのは決め手（テーマ・言語の一覧・
/// 列の色）が変わったときだけにする
pub fn code_block_highlighter(
    theme: Arc<HighlightTheme>,
    languages: Arc<Languages>,
    columns: &ColumnColors,
) -> Arc<CodeBlockHighlighter> {
    let colors: Arc<[Hsla]> = columns.colors().iter().copied().collect();
    Arc::new(move |block: &CodeBlock| {
        let Some(info) = block.lang() else {
            return Vec::new();
        };
        let code = block.code();
        match languages.for_code_block(&info) {
            Some(language) => code_styles(&language, &code, theme.as_ref(), &colors),
            // zz の言語にない文法でも、エディタコンポーネントが知っているもの（Astro・Svelte・SCSS・MDX など。
            // gpui-kit の別名）は、その文法で塗る。一覧の名前と別名は小文字なので、小文字にして引く
            None => code_block_word(&info)
                .and_then(|word| LanguageRegistry::singleton().language(&word.to_ascii_lowercase()))
                .map_or_default(|grammar| grammar_styles(&grammar.name, &code, theme.as_ref())),
        }
    })
}

/// `code` を `language` の色の付け方で塗る
fn code_styles(
    language: &Language,
    code: &str,
    theme: &dyn HighlightStyleResolver,
    colors: &[Hsla],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let whole = 0..code.len();
    let text = StringText::new(code);
    match language.engine() {
        Engine::Plain | Engine::Records(_) => Vec::new(),
        Engine::Grammar(grammar) => grammar_styles(grammar, code, theme),
        Engine::Rules(rules) => runs(rules, &mut LineStates::new(), &text, &whole)
            .into_iter()
            .filter_map(|(range, scope)| {
                Some((range, resolve_style(theme, rules.scope_name(scope?))))
            })
            .collect(),
        Engine::Table(delimiter) => runs(
            &Delimited::new(*delimiter),
            &mut LineStates::new(),
            &text,
            &whole,
        )
        .into_iter()
        .filter_map(|(range, column)| Some((range, column_style(colors, column?))))
        .collect(),
    }
}

/// Tree-sitter の文法 `grammar` で `code` を塗る。文法ごとの道具は作るのが重い（色の付け方の問い合わせを読む）ので、
/// スレッドに 1 つずつ取っておき、コードブロックごとに丸ごと読み直す
fn grammar_styles(
    grammar: &str,
    code: &str,
    theme: &dyn HighlightStyleResolver,
) -> Vec<(Range<usize>, HighlightStyle)> {
    thread_local! {
        static HIGHLIGHTERS: RefCell<HashMap<String, SyntaxHighlighter>> =
            RefCell::new(HashMap::new());
    }
    HIGHLIGHTERS.with_borrow_mut(|highlighters| {
        let highlighter = highlighters
            .entry(grammar.to_string())
            .or_insert_with(|| SyntaxHighlighter::new(grammar));
        let rope = Rope::from(code);
        // 変わった所を渡さないと、丸ごと読み直す
        highlighter.update(None, &rope, None);
        highlighter.styles(&(0..rope.len()), theme)
    })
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
    use zz_core::syntax::rules::RuleSet;
    use zz_core::syntax::{LanguageDefinition, Languages};
    use zz_core::text::StringText;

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
        LanguageDefinition::parse(DEFINITION)
            .unwrap()
            .rules()
            .unwrap()
            .clone()
    }

    /// 色の付いた所を (文字列, 色の名前) の並びにする
    fn painted(rules: &RuleSet, range: Range<usize>) -> Vec<(&'static str, String)> {
        runs(
            rules,
            &mut LineStates::new(),
            &StringText::new(TEXT),
            &range,
        )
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
        let text = StringText::new(TEXT);
        let whole = runs(&rules, &mut LineStates::new(), &text, &(0..TEXT.len()));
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
                let runs = runs(&rules, &mut states, &text, &(start..end));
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
        let text = StringText::new("12");
        let runs = runs(&rules, &mut LineStates::new(), &text, &(1..5));
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].0, 1..2);
        assert!(runs[0].1.is_some());
        assert_eq!(runs[1], (2..5, None));
    }

    #[test]
    fn edit_invalidates_states_after_the_edited_line() {
        let rules = rules();
        let mut states = LineStates::new();
        let before = StringText::new("/* a\nb\nc 1");
        let last = before.line_start(2)..before.len();
        let painted = runs(&rules, &mut states, &before, &last);
        assert_eq!(painted.len(), 1, "コメントの中: {painted:?}");
        // 1 行目でコメントを閉じる
        let after = StringText::new("/* a */\nb\nc 1");
        states.invalidate_from(0);
        let last = after.line_start(2)..after.len();
        let runs = runs(&rules, &mut states, &after, &last);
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

    /// 作り話の固定長のレコードの定義（幅 6。種類は 1 つ、項目は 2 つ）
    const RECORDS: &str = r#"
name = "Sample Records"
extensions = ["smp"]

[records]
width = 6
encoding = "Shift_JIS"

[[records.kind]]
name = "Line"
fields = [
  { name = "Kind", at = 1, len = 2, values = { "01" = "First" } },
  { name = "Code", at = 3, len = 4 },
]
"#;

    /// 組み込みの言語に、作り話の固定長のレコードの言語（[`RECORDS`]）を足した一覧
    fn with_records() -> Languages {
        let mut languages = Languages::builtin();
        languages.add(LanguageDefinition::parse(RECORDS).unwrap());
        languages
    }

    /// どの色も違う、項目の色
    const TINTS: FieldTints = FieldTints {
        even: Hsla {
            h: 0.0,
            s: 0.5,
            l: 0.5,
            a: 0.1,
        },
        odd: Hsla {
            h: 0.5,
            s: 0.5,
            l: 0.5,
            a: 0.2,
        },
        unknown_value: Hsla {
            h: 0.1,
            s: 0.5,
            l: 0.5,
            a: 0.3,
        },
    };

    #[test]
    fn editor_language_names_per_engine() {
        let languages = with_records();
        let name = |language: &str| editor_language(&languages.by_name(language).unwrap());
        assert_eq!(editor_language(&languages.plain()), "text");
        assert_eq!(name("Shell"), "bash");
        assert_eq!(name("Nix"), "nix");
        assert_eq!(name("CSV"), "csv");
        assert_eq!(name("TSV"), "tsv");
        assert_eq!(name("Config"), "zz-rules:Config");
        assert_eq!(name("Sample Records"), RECORDS_LANGUAGE);
        for language in languages.all() {
            let plugged = delimiter_for(&editor_language(language)).is_some()
                || editor_language(language).starts_with(RULES_PREFIX)
                || editor_language(language) == RECORDS_LANGUAGE;
            assert_eq!(plugs_in(language), plugged, "{}", language.name());
        }
    }

    /// 表のエンジンの言語は、どの区切り文字でも、エディタコンポーネントに渡す名前（[`editor_language`]）から
    /// 元の区切り文字に戻る（[`delimiter_for`]）
    #[test]
    fn table_languages_round_trip_through_the_editor_language_name() {
        let languages = Languages::builtin();
        for delimiter in Delimiter::ALL {
            let language = languages
                .all()
                .iter()
                .find(|language| matches!(language.engine(), Engine::Table(found) if *found == delimiter))
                .expect("a built-in table language for each delimiter");
            assert_eq!(
                delimiter_for(&editor_language(language)),
                Some(delimiter),
                "{}",
                language.name()
            );
        }
    }

    /// 項目の色は背景だけに塗る（文字の色・太さなどは本文のまま）。色は項目の色の種類ごとに決めたもの。色付けを
    /// 切ったタブ（`tinted` が偽）は背景を塗らない
    #[test]
    fn field_styles_paint_only_the_background() {
        let cases = [
            (FieldTint::Even, TINTS.even),
            (FieldTint::Odd, TINTS.odd),
            (FieldTint::UnknownValue, TINTS.unknown_value),
        ];
        for (tint, color) in cases {
            for masking in [FieldMasking::Masked, FieldMasking::Unmasked] {
                let open = FieldPaint::Field {
                    tint,
                    cover: Cover::Open,
                };
                assert_eq!(
                    field_style(TINTS, true, masking, open),
                    HighlightStyle {
                        background_color: Some(color),
                        ..HighlightStyle::default()
                    },
                    "{tint:?} {masking:?}"
                );
                assert_eq!(
                    field_style(TINTS, false, masking, open),
                    HighlightStyle::default()
                );
            }
        }
    }

    /// 伏せているとき、伏せる項目と読めない行は字を消す（`fade_out` を 1 に。字の色の alpha では消えないので、色は
    /// 使わない）。背景の色は伏せない項目と同じ。色付けを切っても消す。見せているときは消さない
    #[test]
    fn masked_fields_are_faded_out() {
        let masked = FieldPaint::Field {
            tint: FieldTint::Odd,
            cover: Cover::Masked,
        };
        for tinted in [true, false] {
            let background = tinted.then_some(TINTS.odd);
            let faded = field_style(TINTS, tinted, FieldMasking::Masked, masked);
            assert_eq!(
                faded,
                HighlightStyle {
                    background_color: background,
                    fade_out: Some(1.0),
                    ..HighlightStyle::default()
                }
            );
            assert_eq!(faded.color, None);
            assert_eq!(
                field_style(TINTS, tinted, FieldMasking::Unmasked, masked),
                HighlightStyle {
                    background_color: background,
                    ..HighlightStyle::default()
                }
            );
            assert_eq!(
                field_style(TINTS, tinted, FieldMasking::Masked, FieldPaint::Unreadable),
                HighlightStyle {
                    fade_out: Some(1.0),
                    ..HighlightStyle::default()
                }
            );
            assert_eq!(
                field_style(
                    TINTS,
                    tinted,
                    FieldMasking::Unmasked,
                    FieldPaint::Unreadable
                ),
                HighlightStyle::default()
            );
        }
    }

    /// ハイライトの作り方は、固定長のレコードの名前に、タブの言語の定義で項目の色を塗るハイライトを作る。タブの言語が
    /// レコードの言語でなければ作らない（名前から言語の一覧を引き直さない）
    #[test]
    fn the_factory_paints_record_fields_with_the_tab_language() {
        let languages = with_records();
        let colors = ColumnColors::built_in(false);
        let records = languages.by_name("Sample Records").unwrap();
        let highlighter =
            factory(&colors, TINTS, FieldMasking::Masked, true, &records)(RECORDS_LANGUAGE);
        assert_eq!(
            highlighter.map(|highlighter| highlighter.language()),
            Some(SharedString::from(RECORDS_LANGUAGE))
        );
        let csv = languages.by_name("CSV").unwrap();
        assert!(
            factory(&colors, TINTS, FieldMasking::Masked, true, &csv)(RECORDS_LANGUAGE).is_none()
        );
        // 列の色は、タブの言語にかかわらず名前で作る
        assert!(factory(&colors, TINTS, FieldMasking::Masked, true, &records)("csv").is_some());
    }

    /// 色を付けないタブの名前は、プレーンテキストと固定長のレコードなら `text`、ほかは元の名前に `zz-plain:` を
    /// 付けたもの。`zz-plain:` の名前はどれもエディタコンポーネントの文法の一覧になく（Tree-sitter のハイライタも、
    /// 括弧を補うときの解析も作られない）、どの名前にも差し込み口（[`factory`]）は色を付けない
    #[test]
    fn unhighlighted_names_have_no_grammar() {
        register_grammars();
        let languages = with_records();
        let name = |language: &str| unhighlighted_language(&languages.by_name(language).unwrap());
        assert_eq!(unhighlighted_language(&languages.plain()), "text");
        assert_eq!(name("Rust"), "zz-plain:rust");
        assert_eq!(name("JSON"), PLAIN_JSON);
        assert_eq!(name("CSV"), "zz-plain:csv");
        assert_eq!(name("Config"), "zz-plain:zz-rules:Config");
        assert_eq!(name("Sample Records"), "text");
        for language in languages
            .all()
            .iter()
            .filter(|language| !language.is_plain())
        {
            let factory = factory(
                &ColumnColors::built_in(false),
                TINTS,
                FieldMasking::Masked,
                true,
                language,
            );
            let name = unhighlighted_language(language);
            if name != "text" {
                assert!(
                    LanguageRegistry::singleton().language(&name).is_none(),
                    "{name}"
                );
            }
            assert!(factory(&name).is_none(), "{name}");
        }
    }

    /// 組み込みの言語の `grammar` の名前は、どれもエディタコンポーネントの文法の一覧で文法まで引け、色の付け方
    /// （highlights の問い合わせ）が空でなく、文法と一緒に読める（`text` に落ちない）。選んでも色が付かない言語を
    /// メニューに並べない（gpui-kit にない文法は [`register_grammars`] で足す。Cargo.toml の gpui-kit の feature で
    /// 文法を入れ忘れても落ちる）
    #[test]
    fn every_builtin_grammar_is_registered_with_highlights() {
        use gpui_kit::component::highlighter::SyntaxHighlighter;

        register_grammars();
        let registry = LanguageRegistry::singleton();
        for language in Languages::builtin().all() {
            let Some(grammar) = language.grammar() else {
                continue;
            };
            let name = language.name();
            let config = registry.language(grammar);
            assert!(
                config.as_ref().is_some_and(GrammarConfig::has_grammar),
                "{name} の文法 {grammar:?}"
            );
            assert!(
                config.is_some_and(|config| !config.highlights.trim().is_empty()),
                "{name} の色の付け方が空"
            );
            let highlighter = SyntaxHighlighter::new(grammar);
            assert_eq!(highlighter.language().as_ref(), grammar, "{name}");
        }
    }

    /// Tree-sitter の色の名前を、種類（名前の頭。`string.special.path` なら `string`）ごとに違う色にするテーマ
    struct Kinds;

    /// 見分ける種類と、その色の色相
    const KINDS: [(&str, f32); 6] = [
        ("comment", 0.0),
        ("keyword", 0.15),
        ("string", 0.3),
        ("number", 0.45),
        ("function", 0.6),
        ("property", 0.75),
    ];

    impl HighlightStyleResolver for Kinds {
        fn style(&self, name: &str) -> Option<HighlightStyle> {
            let kind = name.split('.').next()?;
            let (_, hue) = KINDS.iter().find(|(known, _)| *known == kind)?;
            Some(HighlightStyle {
                color: Some(gpui_kit::hsla(*hue, 1.0, 0.5, 1.0)),
                ..HighlightStyle::default()
            })
        }
    }

    /// エディタコンポーネントの Tree-sitter の文法 `grammar` で `text` に色を付け、
    /// `text` の中の `part`（最初に現れる所）の先頭に付いた色の種類を返す関数を作る
    fn grammar_kinds(grammar: &str, text: &str) -> impl Fn(&str) -> Option<&'static str> {
        use gpui_kit::component::highlighter::SyntaxHighlighter;

        let rope = Rope::from(text);
        let mut highlighter = SyntaxHighlighter::new(grammar);
        // 文法か色の付け方を読めなければ、`text`（色を付けない）に落ちる
        assert_eq!(highlighter.language().as_ref(), grammar);
        assert!(highlighter.update(None, &rope, None));
        let styles = highlighter.styles(&(0..rope.len()), &Kinds);
        let text = text.to_string();
        move |part| {
            let start = text.find(part).unwrap();
            let (_, style) = styles.iter().find(|(range, _)| range.contains(&start))?;
            KINDS
                .iter()
                .find(|(kind, _)| Kinds.style(kind).as_ref() == Some(style))
                .map(|(kind, _)| *kind)
        }
    }

    /// Nix: 代表的なコードが、期待の種類の色に塗られる。`buildPhase = ''…''` の中はシェルの文法で塗る
    #[test]
    fn nix_grammar_paints_representative_code() {
        register_grammars();
        let kind = grammar_kinds(
            "nix",
            "# build\n\
             { pkgs ? import <nixpkgs> { } }:\n\
             let\n  answer = 42;\nin\n\
             pkgs.mkShell {\n  \
               name = \"zz-${toString answer}\";\n  \
               src = ./.;\n  \
               buildPhase = ''\n    echo hello\n  '';\n\
             }\n",
        );
        assert_eq!(kind("# build"), Some("comment"));
        assert_eq!(kind("let"), Some("keyword"));
        assert_eq!(kind("in\n"), Some("keyword"));
        assert_eq!(kind("import"), Some("function"));
        assert_eq!(kind("mkShell"), Some("function"));
        assert_eq!(kind("<nixpkgs>"), Some("string"));
        assert_eq!(kind("42"), Some("number"));
        assert_eq!(kind("\"zz-"), Some("string"));
        assert_eq!(kind("./."), Some("string"));
        assert_eq!(kind("name ="), Some("property"));
        assert_eq!(kind("echo"), Some("function"), "シェルのコマンド名");
        assert_eq!(
            kind("hello"),
            Some("string"),
            "引数は Nix の文字列の色のまま"
        );
    }

    /// プレビューのコードブロックで、`code` の中の `part`（最初に現れる所）の先頭に付いた色の種類（[`Kinds`]）を返す。
    /// コードブロックの言語は `info`（```` ```rust ```` の `rust`）
    fn code_block_kind(info: &str, code: &str, part: &str) -> Option<&'static str> {
        register_grammars();
        let languages = Arc::new(Languages::builtin());
        let language = languages.for_code_block(info)?;
        let styles = code_styles(&language, code, &Kinds, &[Hsla::red(), Hsla::blue()]);
        let start = code.find(part).unwrap();
        let (_, style) = styles.iter().find(|(range, _)| range.contains(&start))?;
        KINDS
            .iter()
            .find(|(kind, _)| Kinds.style(kind).as_ref() == Some(style))
            .map(|(kind, _)| *kind)
    }

    /// プレビューのコードブロックは、エディタと同じ色の付け方で塗る: Tree-sitter の文法（`rs` でも `rust` でも）と、
    /// ルールの言語（Config）。知らない言語には色を付けない
    #[test]
    fn code_blocks_are_painted_like_the_editor() {
        let rust = "// note\nfn main() { let s = \"hi\"; }\n";
        for info in ["rust", "rs", "Rust ignore"] {
            assert_eq!(
                code_block_kind(info, rust, "// note"),
                Some("comment"),
                "{info}"
            );
            assert_eq!(code_block_kind(info, rust, "fn"), Some("keyword"), "{info}");
            assert_eq!(
                code_block_kind(info, rust, "\"hi\""),
                Some("string"),
                "{info}"
            );
        }
        let config = "# note\n[section]\nport = 8080\n";
        assert_eq!(code_block_kind("ini", config, "# note"), Some("comment"));
        assert_eq!(code_block_kind("ini", config, "8080"), Some("number"));
        assert_eq!(code_block_kind("mermaid", rust, "fn"), None);
        assert_eq!(code_block_kind("text", rust, "fn"), None);
    }

    /// CSV のコードブロックは、列ごとの色で塗る
    #[test]
    fn csv_code_blocks_get_column_colors() {
        let languages = Languages::builtin();
        let csv = languages.for_code_block("csv").unwrap();
        let colors = [Hsla::red(), Hsla::blue()];
        let code = "a,b,c\n";
        let styles = code_styles(&csv, code, &Kinds, &colors);
        let color_of = |part: &str| {
            let start = code.find(part).unwrap();
            styles
                .iter()
                .find(|(range, _)| range.contains(&start))
                .and_then(|(_, style)| style.color)
        };
        assert_eq!(color_of("a"), Some(Hsla::red()));
        assert_eq!(color_of("b"), Some(Hsla::blue()));
        assert_eq!(color_of("c"), Some(Hsla::red()));
    }

    /// 色付けは `TextView` が渡すコードブロックから言語と中身を読む
    #[test]
    fn the_highlighter_reads_the_language_of_the_block() {
        register_grammars();
        let highlighter = code_block_highlighter(
            HighlightTheme::default_light(),
            Arc::new(Languages::builtin()),
            &ColumnColors::built_in(false),
        );
        let painted = |lang: Option<&str>| {
            !highlighter(&CodeBlock::from_code("fn main() {}", lang)).is_empty()
        };
        assert!(painted(Some("rs")));
        assert!(!painted(Some("mermaid")));
        assert!(!painted(None));
    }

    /// zz の言語にない文法でも、エディタコンポーネントが別名で知っているもの（SCSS・Svelte など）は、その文法で塗る
    #[test]
    fn code_blocks_in_grammars_outside_zz_languages_are_painted() {
        register_grammars();
        let highlighter = code_block_highlighter(
            HighlightTheme::default_light(),
            Arc::new(Languages::builtin()),
            &ColumnColors::built_in(false),
        );
        let painted = |code: &str, lang: &str| {
            !highlighter(&CodeBlock::from_code(
                code.to_string(),
                Some(lang.to_string()),
            ))
            .is_empty()
        };
        assert!(painted("/* c */ a { color: red; }", "scss"));
        assert!(painted("<script>let a = 1;</script>", "svelte"));
        // 大文字で書いても同じ（zz の言語と同じく、大文字小文字は問わない）
        assert!(painted("/* c */ a { color: red; }", "SCSS"));
        assert!(painted("<script>let a = 1;</script>", "Svelte"));
        assert!(!painted("graph TD; A-->B", "mermaid"));
    }

    /// 文法ごとに取っておく道具を使い回しても、別々のコードブロックを交互に塗った色は、1 つずつ新しく塗ったものと同じ
    #[test]
    fn reused_grammar_highlighters_paint_each_block_afresh() {
        let blocks = [
            "// a\nfn a() {}\n",
            "let s = \"x\"; // b\n",
            "/* long\ncomment */ struct S;\n",
        ];
        let fresh = |code: &str| {
            let rope = Rope::from(code);
            let mut highlighter = SyntaxHighlighter::new("rust");
            highlighter.update(None, &rope, None);
            highlighter.styles(&(0..rope.len()), &Kinds)
        };
        for code in blocks.iter().chain(blocks.iter().rev()).chain(&blocks) {
            assert_eq!(
                grammar_styles("rust", code, &Kinds),
                fresh(code),
                "{code:?}"
            );
        }
    }

    /// 表の色: クォートの中の改行をまたいでも同じ列の色で、列の番号は色の数で繰り返す
    #[test]
    fn table_columns_continue_across_quoted_newlines_and_cycle_colors() {
        let text = StringText::new("a,\"b\nc\",d");
        let columns: Vec<_> = runs(
            &Delimited::new(Delimiter::Comma),
            &mut LineStates::new(),
            &text,
            &(0..text.len()),
        )
        .into_iter()
        .map(|(range, column)| (text.slice(range), column))
        .collect();
        assert_eq!(
            columns,
            [
                ("a".to_string(), Some(0)),
                (",".to_string(), None),
                ("\"b".to_string(), Some(1)),
                ("\n".to_string(), None),
                ("c\"".to_string(), Some(1)),
                (",".to_string(), None),
                ("d".to_string(), Some(2)),
            ]
        );
        let colors = [Hsla::red(), Hsla::blue()];
        assert_eq!(column_style(&colors, 3).color, Some(Hsla::blue()));
        assert_eq!(column_style(&colors, 4).color, Some(Hsla::red()));
    }

    /// 列の色は、設定の `csv_palette`、テーマファイルの色、組み込みの色の順に、あるものを使う
    #[test]
    fn column_colors_prefer_the_config_then_the_theme_then_the_built_in_ones() {
        use zz_core::config::Color;
        let palette = Palette::new(vec![Color::parse("#112233").unwrap()]).unwrap();
        let themed: Rc<[Hsla]> = Rc::from([Hsla::red(), Hsla::blue()]);
        let configured = ColumnColors::choose(Some(&palette), Some(themed.clone()), true);
        assert_eq!(configured, ColumnColors::from(&palette));
        assert_eq!(configured.0[..], [Hsla::from(rgb(0x0011_2233))]);
        assert_eq!(
            ColumnColors::choose(None, Some(themed.clone()), true),
            ColumnColors(themed.clone())
        );
        // テーマの色は、配色の明るい / 暗いにかかわらずそのまま使う
        assert_eq!(
            ColumnColors::choose(None, Some(themed.clone()), false),
            ColumnColors(themed)
        );
        // テーマに色がなければ、配色に合わせた組み込みの 12 色
        let dark = ColumnColors::choose(None, None, true);
        let light = ColumnColors::choose(None, None, false);
        assert_eq!(dark, ColumnColors::built_in(true));
        assert_eq!(light, ColumnColors::built_in(false));
        assert_eq!((dark.0.len(), light.0.len()), (12, 12));
        assert_eq!(dark.0[0], Hsla::from(rgb(0x00e0_6c75)));
        assert_eq!(light.0[0], Hsla::from(rgb(0x00c0_392b)));
    }

    /// `#rrggbb` の色
    fn hex(code: u32) -> Hsla {
        Hsla::from(rgb(code))
    }

    /// 色と地のコントラスト比（WCAG 2.x。`zz_core::config::Color` で数える）
    fn contrast(color: Hsla, background: Hsla) -> f64 {
        crate::theme::to_color(color).contrast_ratio(crate::theme::to_color(background))
    }

    /// 重ならない色の数（列どうしが見分けられるか）
    fn distinct(colors: &ColumnColors) -> usize {
        let mut codes: Vec<u32> = colors
            .colors()
            .iter()
            .map(|&color| crate::theme::to_color(color).to_u32())
            .collect();
        codes.sort_unstable();
        codes.dedup();
        codes.len()
    }

    /// 同梱の明るいテーマの本文の地（One Light・zz Light・Tokyo Day）
    const LIGHT_BODIES: [u32; 3] = [0x00fa_fafa, 0x00f3_f1ec, 0x00e1_e2e7];

    /// 同梱の暗いテーマの本文の地（zz Dark・One Dark）
    const DARK_BODIES: [u32; 2] = [0x0014_1414, 0x0028_2c33];

    /// 明るいテーマの地では、組み込みの 12 色のうち半分が 4.5 に届かない（One Light の `#fafafa` では 6 色。
    /// いちばん薄い黄 `#9a7d0a` は 3.79）。地に合わせて直すと、どの地でも 12 色すべてが 4.5 以上になり、
    /// 色相は残るので列どうしも見分けられる
    #[test]
    fn built_in_columns_become_readable_on_light_bodies() {
        let raw = ColumnColors::built_in(false);
        let one_light = hex(0x00fa_fafa);
        let yellow = hex(0x009a_7d0a);
        assert!(raw.colors().contains(&yellow), "組み込みの黄");
        assert!(
            (contrast(yellow, one_light) - 3.79).abs() < 0.01,
            "直す前の黄: {}",
            contrast(yellow, one_light)
        );
        let under = raw
            .colors()
            .iter()
            .filter(|&&color| contrast(color, one_light) < MIN_CONTRAST)
            .count();
        assert_eq!(under, 6, "直す前に届かない色の数");
        // 直した黄は、色相を残したまま濃くなる（`#9a7d0a` 3.79 → `#8b710a` 4.51）
        let fixed = readable(yellow, one_light);
        assert_eq!(crate::theme::to_color(fixed), hex_color("#8b710a"));
        assert!(
            (contrast(fixed, one_light) - 4.51).abs() < 0.01,
            "直したあとの黄: {}",
            contrast(fixed, one_light)
        );
        for code in LIGHT_BODIES {
            let background = hex(code);
            let fixed = raw.readable_on(background);
            for &color in fixed.colors().iter() {
                assert!(
                    contrast(color, background) >= MIN_CONTRAST,
                    "{code:06x}: {color:?} は {}",
                    contrast(color, background)
                );
            }
            assert_eq!(distinct(&fixed), 12, "{code:06x}: 見分けられる色の数");
            // 寄せるのは明るさだけなので、色相は残る（丸めの分だけずれる）
            for (&before, &after) in raw.colors().iter().zip(fixed.colors().iter()) {
                let apart = (before.h - after.h).abs();
                assert!(
                    apart.min(1.0 - apart) <= 0.01,
                    "{code:06x}: {before:?} → {after:?}"
                );
            }
        }
    }

    /// 暗いテーマの地では、組み込みの 12 色はほとんど足りている: zz Dark の `#141414` ではどれも動かさず、
    /// One Dark の `#282c33` では赤 `#e06c75`（4.39）だけを直す。直したあとはどちらも 12 色すべてが 4.5 以上
    #[test]
    fn built_in_columns_stay_readable_on_dark_bodies() {
        let raw = ColumnColors::built_in(true);
        for code in DARK_BODIES {
            let background = hex(code);
            let fixed = raw.readable_on(background);
            for &color in fixed.colors().iter() {
                assert!(
                    contrast(color, background) >= MIN_CONTRAST,
                    "{code:06x}: {color:?} は {}",
                    contrast(color, background)
                );
            }
            assert_eq!(distinct(&fixed), 12, "{code:06x}: 見分けられる色の数");
        }
        // zz Dark（#141414）はどれも足りているので、色は動かさない
        let zz_dark = hex(0x0014_1414);
        assert_eq!(raw.readable_on(zz_dark), raw);
        // One Dark（#282c33）で足りないのは赤だけ
        let one_dark = hex(0x0028_2c33);
        let red = hex(0x00e0_6c75);
        assert!(
            (contrast(red, one_dark) - 4.39).abs() < 0.01,
            "直す前の赤: {}",
            contrast(red, one_dark)
        );
        let fixed = raw.readable_on(one_dark);
        let moved: Vec<Hsla> = raw
            .colors()
            .iter()
            .zip(fixed.colors().iter())
            .filter(|(before, after)| before != after)
            .map(|(&before, _)| before)
            .collect();
        assert_eq!(moved, [red], "動かした色");
    }

    /// 設定の `theme.csv_palette` とテーマファイルの `csv.columns` に薄い色を書いても、本文の地から離す
    #[test]
    fn pale_colors_from_the_config_and_the_theme_are_separated() {
        use zz_core::config::Color;
        let background = hex(0x00fa_fafa);
        let pale = Color::parse("#eeeeee").unwrap();
        assert!(
            contrast(hex(pale.to_u32()), background) < MIN_CONTRAST,
            "直す前"
        );
        // 設定の 1 色
        let palette = Palette::new(vec![pale]).unwrap();
        let configured = ColumnColors::choose(Some(&palette), None, false).readable_on(background);
        assert_eq!(configured.colors().len(), 1);
        assert!(contrast(configured.colors()[0], background) >= MIN_CONTRAST);
        // テーマファイルの色（配色の明るい / 暗いにかかわらずそのまま使う色）も同じ
        let themed: Rc<[Hsla]> = Rc::from([hex(0x00ee_eeee), hex(0x00f0_e68c)]);
        let fixed = ColumnColors::choose(None, Some(themed), false).readable_on(background);
        for &color in fixed.colors().iter() {
            assert!(
                contrast(color, background) >= MIN_CONTRAST,
                "{color:?} は {}",
                contrast(color, background)
            );
        }
    }

    /// 半透明の色は、本文の地に重ねた色で数える（重ねたあとが薄ければ濃くする）
    #[test]
    fn semi_transparent_colors_are_judged_over_the_body() {
        let background = hex(0x00fa_fafa);
        let faint = hex(0x0011_2233).opacity(0.2);
        assert!(
            contrast(background.blend(faint), background) < MIN_CONTRAST,
            "重ねると薄い"
        );
        let fixed = readable(faint, background);
        assert!(
            contrast(fixed, background) >= MIN_CONTRAST,
            "{fixed:?} は {}",
            contrast(fixed, background)
        );
        assert!((fixed.a - 1.0).abs() < f32::EPSILON, "重ねた色にする");
    }

    /// 本文の地が変わって色が変わったら [`ColumnColors`] も変わる（ハイライトを作り直して差し込み直す）。
    /// 直した色を同じ地で数え直しても、もう動かない
    #[test]
    fn the_columns_change_with_the_body_background() {
        let raw = ColumnColors::built_in(false);
        let one_light = raw.readable_on(hex(0x00fa_fafa));
        let zz_light = raw.readable_on(hex(0x00f3_f1ec));
        assert_ne!(one_light, raw, "直した色は元の色と違う");
        assert_ne!(one_light, zz_light, "地が違えば直した色も違う");
        assert_eq!(one_light.readable_on(hex(0x00fa_fafa)), one_light);
    }

    /// レコードの形に合わない所の色も、読む字と同じ基準（4.5）で本文の地から離す。同梱のテーマの地はどれも
    /// 足りているので色は動かず、中くらいの明るさの地を書いたテーマでだけ濃くなる
    #[test]
    fn the_misfit_color_is_separated_from_the_body() {
        for code in LIGHT_BODIES {
            let background = hex(code);
            let color = misfit_color(false);
            assert!(contrast(color, background) >= MIN_CONTRAST, "{code:06x}");
            assert_eq!(readable(color, background), color, "{code:06x}");
        }
        for code in DARK_BODIES {
            let background = hex(code);
            let color = misfit_color(true);
            assert!(contrast(color, background) >= MIN_CONTRAST, "{code:06x}");
            assert_eq!(readable(color, background), color, "{code:06x}");
        }
        let background = hex(0x0080_8080);
        let color = misfit_color(false);
        assert!(contrast(color, background) < MIN_CONTRAST, "直す前");
        let fixed = readable(color, background);
        assert!(
            contrast(fixed, background) >= MIN_CONTRAST,
            "{fixed:?} は {}",
            contrast(fixed, background)
        );
    }

    /// 列の色を決める所（[`ColumnColors::current`]）が、本文の地（色分けのテーマの `editor.background`）に
    /// 合わせて直す。3 つの出どころ（テーマファイルの `csv.columns`・組み込みの 12 色・設定の
    /// `theme.csv_palette`）のどれにも効く
    #[gpui_kit::test]
    fn the_current_columns_are_readable_on_the_body(cx: &mut gpui_kit::TestAppContext) {
        use zz_core::config::{Color, NonBlank};

        /// 明るい本文の地に、薄い列の色を 1 色だけ書いたテーマと、列の色を書かないテーマ
        const THEMES: &str = r##"{
  "name": "Pale",
  "themes": [
    {
      "name": "Pale Columns",
      "mode": "light",
      // gpui-component は `highlight` に `syntax` がないと読めない
      "highlight": { "editor.background": "#fafafa", "csv.columns": ["#eeeeee"], "syntax": {} },
    },
    {
      "name": "Pale Body",
      "mode": "light",
      "highlight": { "editor.background": "#fafafa", "syntax": {} },
    },
  ],
}"##;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::register(THEMES, cx).unwrap();
        });
        let cx = cx.add_empty_window();
        let columns_with =
            |cx: &mut gpui_kit::VisualTestContext, preset: &str, palette: Option<Palette>| {
                let mut config = AppConfig::default();
                config.theme.preset = NonBlank::parse(preset).unwrap();
                config.theme.csv_palette = palette;
                cx.update(|window, cx| {
                    crate::theme::apply(&config, window, cx);
                    (editor_background(cx), ColumnColors::current(&config, cx))
                })
            };
        let pale = Color::parse("#eeeeee").unwrap();
        // テーマファイルの薄い 1 色
        let (background, themed) = columns_with(cx, "Pale Columns", None);
        assert_eq!(crate::theme::to_color(background), hex_color("#fafafa"));
        assert_eq!(themed.colors().len(), 1);
        assert_ne!(crate::theme::to_color(themed.colors()[0]), pale, "直した");
        // 組み込みの 12 色
        let (_, built_in) = columns_with(cx, "Pale Body", None);
        assert_eq!(
            built_in,
            ColumnColors::built_in(false).readable_on(background)
        );
        assert_ne!(
            built_in,
            ColumnColors::built_in(false),
            "直す前は届かない色がある"
        );
        // 設定の薄い 1 色（テーマファイルの色より優先する）
        let palette = Palette::new(vec![pale]).unwrap();
        let (_, configured) = columns_with(cx, "Pale Columns", Some(palette));
        assert_eq!(configured.colors().len(), 1);
        for colors in [&themed, &built_in, &configured] {
            for &color in colors.colors().iter() {
                assert!(
                    contrast(color, background) >= MIN_CONTRAST,
                    "{color:?} は {}",
                    contrast(color, background)
                );
            }
        }
    }

    /// `#rrggbb` の文字列の色
    fn hex_color(text: &str) -> zz_core::config::Color {
        zz_core::config::Color::parse(text).unwrap()
    }
}
