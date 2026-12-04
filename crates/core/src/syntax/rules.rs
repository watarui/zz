//! 正規表現のルールで色を分ける（言語の定義ファイルの `[[rules]]`）。
//!
//! 1 行ずつ読む。ルールは 2 種類:
//!
//! - **match**: 正規表現に合った範囲に色（[`ScopeId`]）を付ける。`captures` で、かっこの組ごとに別の色も付けられる
//! - **begin / end**: `begin` から `end` までを 1 つの範囲にする（文字列やブロックコメント）。行をまたいでよい。
//!   中では `skip`（`\\.` のようなエスケープ）を読み飛ばし、`inside` の match ルールで一部を塗り分けられる
//!
//! 行の中では、今の位置から先でいちばん手前に合うルールを選ぶ（同じ位置なら先に書いたルール）。
//!
//! 行をまたぐのは「開いたままの begin / end」だけなので、行頭の状態（[`LineState`]）が同じなら、
//! その行の色は行の中身だけで決まる。編集のあとは、状態が前と同じになる行まで読み直せば足りる（[`LineStates`]）。
//!
//! `regex` crate の正規表現（先読み・後読み・後方参照はない。かわりに、入力の長さに比例する時間で必ず終わる）。

use std::ops::Range;

use regex::Regex;

use crate::text::TextSource;

/// 色の名前（テーマの `syntax` のキー。`comment` `string` `keyword` など）の番号。
/// 名前は [`RuleSet::scope_name`] で引く
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScopeId(u16);

impl ScopeId {
    pub(super) const fn new(index: u16) -> Self {
        Self(index)
    }
}

/// 行の中の、色を付ける範囲（行頭からのバイトオフセット）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub scope: ScopeId,
}

/// 行頭の状態: 前の行から開いたままの begin / end があるか。
///
/// 不透明型（中身はルールの番号）。比べられればよい
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LineState(Option<u16>);

impl LineState {
    /// テキストの先頭の状態（何も開いていない）
    pub const START: Self = Self(None);
}

/// 正規表現に合った範囲への色の付け方
#[derive(Debug, Clone)]
pub(super) struct MatchRule {
    pub(super) regex: Regex,
    /// 合った範囲全体の色
    pub(super) scope: Option<ScopeId>,
    /// かっこの組（1 始まり）ごとの色。番号の昇順
    pub(super) captures: Vec<(usize, ScopeId)>,
}

/// 開始から終了までの範囲
#[derive(Debug, Clone)]
pub(super) struct BlockRule {
    pub(super) begin: Regex,
    pub(super) end: Regex,
    /// 中で読み飛ばすもの（エスケープ）。ここに合った範囲の中では `end` を探さない
    pub(super) skip: Option<Regex>,
    pub(super) scope: Option<ScopeId>,
    /// 中の一部を塗り分ける match ルール
    pub(super) inside: Vec<MatchRule>,
}

#[derive(Debug, Clone)]
pub(super) enum Rule {
    Match(MatchRule),
    Block(BlockRule),
}

/// 1 つの言語のルールの並び。作るのは定義ファイルの解析（[`super::definition`]）だけ
#[derive(Debug, Clone)]
pub struct RuleSet {
    pub(super) rules: Vec<Rule>,
    pub(super) scopes: Vec<String>,
}

impl RuleSet {
    /// 色の名前
    #[must_use]
    pub fn scope_name(&self, scope: ScopeId) -> &str {
        self.scopes
            .get(usize::from(scope.0))
            .map_or("", String::as_str)
    }

    /// 行をまたぐルール（begin / end）がないか。なければ、どの行も行の中身だけで色が決まる
    #[must_use]
    pub fn is_stateless(&self) -> bool {
        !self.rules.iter().any(|rule| matches!(rule, Rule::Block(_)))
    }

    /// 1 行に色を付ける。`line` は改行を含まない行の中身、`state` は行頭の状態。
    ///
    /// 返す範囲は昇順で重ならない（色のない所は入らない）。2 つ目は次の行の行頭の状態
    #[must_use]
    pub fn highlight_line(&self, line: &str, state: LineState) -> (Vec<Span>, LineState) {
        let mut spans = Vec::new();
        let mut at = 0;
        // 前の行から開いたままの範囲の続き
        if let Some(block) = self.open_block(state) {
            let Some(end) = close_block(block, line, 0) else {
                push_block(&mut spans, block, line, 0..line.len());
                return (spans, state);
            };
            push_block(&mut spans, block, line, 0..end);
            at = end;
        }
        // ルールごとの「次に合う場所」。今の位置より手前になったものだけ探し直す
        let mut next: Vec<Option<Found>> = self
            .rules
            .iter()
            .map(|rule| find_from(rule, line, at))
            .collect();
        loop {
            // いちばん手前に合うルール（同じ位置なら先に書いたもの）
            let Some((index, found)) = next
                .iter()
                .enumerate()
                .filter_map(|(index, found)| found.as_ref().map(|found| (index, found)))
                .min_by_key(|(index, found)| (found.range.start, *index))
            else {
                return (spans, LineState::START);
            };
            let range = found.range.clone();
            match &self.rules[index] {
                Rule::Match(rule) => {
                    push_match(&mut spans, rule, line, &range, 0..line.len());
                    at = range.end;
                }
                Rule::Block(block) => {
                    let Some(end) = close_block(block, line, range.end) else {
                        push_block(&mut spans, block, line, range.start..line.len());
                        let open = u16::try_from(index).ok();
                        return (spans, LineState(open));
                    };
                    push_block(&mut spans, block, line, range.start..end);
                    at = end;
                }
            }
            for (rule, found) in self.rules.iter().zip(next.iter_mut()) {
                if found.as_ref().is_some_and(|found| found.range.start < at) {
                    *found = find_from(rule, line, at);
                }
            }
        }
    }

    /// 状態が指している、開いたままの範囲のルール
    fn open_block(&self, state: LineState) -> Option<&BlockRule> {
        match self.rules.get(usize::from(state.0?))? {
            Rule::Block(block) => Some(block),
            Rule::Match(_) => None,
        }
    }
}

/// ルールが合った場所
struct Found {
    range: Range<usize>,
}

/// `from` 以降で、ルール（範囲のルールなら begin）が最初に合う場所。空の一致は数えない
fn find_from(rule: &Rule, line: &str, from: usize) -> Option<Found> {
    let regex = match rule {
        Rule::Match(rule) => &rule.regex,
        Rule::Block(block) => &block.begin,
    };
    find_non_empty(regex, line, from).map(|range| Found { range })
}

/// `from` 以降の、空でない最初の一致。
///
/// 空の一致（`a*` が何もない所に合うなど）を採ると先へ進めなくなるので、1 文字ずらして探し直す
fn find_non_empty(regex: &Regex, line: &str, from: usize) -> Option<Range<usize>> {
    let mut from = from;
    while from <= line.len() {
        let found = regex.find_at(line, from)?;
        if !found.is_empty() {
            return Some(found.range());
        }
        from = next_boundary(line, found.end())?;
    }
    None
}

/// 次の文字の境界（行末なら `None`）
fn next_boundary(line: &str, at: usize) -> Option<usize> {
    let rest = line.get(at..)?;
    rest.chars().next().map(|ch| at + ch.len_utf8())
}

/// 範囲の終わり（`end` に合った所の後ろ）を `from` 以降で探す。その行で閉じなければ `None`
fn close_block(block: &BlockRule, line: &str, from: usize) -> Option<usize> {
    let mut from = from;
    loop {
        let end = find_non_empty(&block.end, line, from);
        let skip = block
            .skip
            .as_ref()
            .and_then(|skip| find_non_empty(skip, line, from));
        match (end, skip) {
            // 読み飛ばすものが手前（か同じ位置）にあれば、その後ろから探し直す
            (end, Some(skip)) if end.as_ref().is_none_or(|end| skip.start <= end.start) => {
                from = skip.end;
            }
            (Some(end), _) => return Some(end.end),
            (None, _) => return None,
        }
    }
}

/// match ルールの色を足す。`within` の外にはみ出す分は切る
fn push_match(
    spans: &mut Vec<Span>,
    rule: &MatchRule,
    line: &str,
    range: &Range<usize>,
    within: Range<usize>,
) {
    let mut pieces: Vec<Span> = Vec::new();
    if !rule.captures.is_empty()
        && let Some(captures) = rule.regex.captures_at(line, range.start)
    {
        for &(group, scope) in &rule.captures {
            if let Some(found) = captures.get(group)
                && !found.is_empty()
            {
                pieces.push(Span {
                    range: found.range(),
                    scope,
                });
            }
        }
        pieces.sort_by_key(|piece| piece.range.start);
    }
    layer(spans, range.clone(), rule.scope, pieces, within);
}

/// 範囲のルールの色を足す（`inside` のルールで塗り分けたうえで）
fn push_block(spans: &mut Vec<Span>, block: &BlockRule, line: &str, range: Range<usize>) {
    let mut pieces: Vec<Span> = Vec::new();
    let mut at = range.start;
    while at < range.end {
        // 中のルールのうち、いちばん手前に合うもの
        let Some((rule, found)) = block
            .inside
            .iter()
            .filter_map(|rule| find_non_empty(&rule.regex, line, at).map(|found| (rule, found)))
            .filter(|(_, found)| found.end <= range.end)
            .min_by_key(|(_, found)| found.start)
        else {
            break;
        };
        push_match(&mut pieces, rule, line, &found, range.clone());
        at = found.end;
    }
    layer(spans, range.clone(), block.scope, pieces, range);
}

/// `range` を `base` の色で塗り、その上に `pieces`（昇順）を重ねて、重ならない並びにして足す
fn layer(
    spans: &mut Vec<Span>,
    range: Range<usize>,
    base: Option<ScopeId>,
    pieces: Vec<Span>,
    within: Range<usize>,
) {
    let mut push = |range: Range<usize>, scope: ScopeId| {
        let range = range.start.max(within.start)..range.end.min(within.end);
        if !range.is_empty() {
            spans.push(Span { range, scope });
        }
    };
    let mut at = range.start;
    for piece in pieces {
        // 前の一片と重なるものは捨てる（かっこの組が入れ子のとき）
        if piece.range.start < at || piece.range.end > range.end {
            continue;
        }
        if let Some(base) = base {
            push(at..piece.range.start, base);
        }
        at = piece.range.end;
        push(piece.range, piece.scope);
    }
    if let Some(base) = base {
        push(at..range.end, base);
    }
}

/// 各行の行頭の状態の覚え書き。
///
/// 見えている行の色を付けるには、その行の行頭の状態が要る。先頭から順に求めて覚えておき、
/// 編集されたら、その行より後ろを捨てる（[`LineStates::invalidate_from`]）。
/// 求めるのは頼まれた行までなので、大きなファイルでも、見ていない後ろの行は読まない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineStates {
    /// `starts[i]` は `i` 行目の行頭の状態。分かっている行まで（1 つ以上）
    starts: Vec<LineState>,
}

impl Default for LineStates {
    fn default() -> Self {
        Self::new()
    }
}

impl LineStates {
    #[must_use]
    pub fn new() -> Self {
        Self {
            starts: vec![LineState::START],
        }
    }

    /// `line` 行目が変わった: その行より後ろの状態を捨てる（その行の行頭の状態は、前の行で決まるので残す）
    pub fn invalidate_from(&mut self, line: usize) {
        self.starts.truncate(line + 1);
    }

    /// `line` 行目の行頭の状態。まだ分かっていなければ、分かっている行から順に読んで求める
    pub fn state_at<T: TextSource + ?Sized>(
        &mut self,
        line: usize,
        rules: &RuleSet,
        text: &T,
    ) -> LineState {
        if rules.is_stateless() {
            return LineState::START;
        }
        let line = line.min(text.line_count().saturating_sub(1));
        while self.starts.len() <= line {
            let known = self.starts.len() - 1;
            let state = self.starts.last().copied().unwrap_or_default();
            let (_, next) = rules.highlight_line(&text.line(known), state);
            self.starts.push(next);
        }
        self.starts.get(line).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::definition::Syntax;
    use crate::text::Buffer;
    use proptest::prelude::*;

    fn rules(toml: &str) -> RuleSet {
        let syntax = Syntax::parse(&format!("name = \"Test\"\n{toml}")).unwrap();
        syntax.rules().unwrap().clone()
    }

    /// 行に色を付けて、(範囲の文字列, 色の名前) の並びにする
    fn painted<'a>(rules: &'a RuleSet, line: &'a str, state: LineState) -> Vec<(&'a str, &'a str)> {
        rules
            .highlight_line(line, state)
            .0
            .into_iter()
            .map(|span| (&line[span.range], rules.scope_name(span.scope)))
            .collect()
    }

    const ENV_LIKE: &str = r#"
[[rules]]
match = '#.*'
scope = "comment"

[[rules]]
match = '^\s*(export)\s+'
captures = { 1 = "keyword" }

[[rules]]
match = '([A-Za-z_][A-Za-z0-9_]*)\s*(=)'
captures = { 1 = "property", 2 = "operator" }

[[rules]]
begin = '"'
end = '"'
skip = '\\.'
scope = "string"
inside = [{ match = '\$\{[^}]*\}', scope = "variable.special" }]
"#;

    #[test]
    fn match_rules_paint_whole_match_or_captures() {
        let rules = rules(ENV_LIKE);
        assert_eq!(
            painted(&rules, "export KEY=1 # note", LineState::START),
            [
                ("export", "keyword"),
                ("KEY", "property"),
                ("=", "operator"),
                ("# note", "comment"),
            ]
        );
    }

    #[test]
    fn earliest_match_wins_and_ties_go_to_the_first_rule() {
        let rules = rules(
            r#"
[[rules]]
match = 'ab'
scope = "keyword"
[[rules]]
match = 'abc'
scope = "string"
[[rules]]
match = 'x'
scope = "number"
"#,
        );
        assert_eq!(
            painted(&rules, "x abc", LineState::START),
            [("x", "number"), ("ab", "keyword")]
        );
    }

    #[test]
    fn block_spans_lines_and_skips_escapes() {
        let rules = rules(ENV_LIKE);
        let (spans, state) = rules.highlight_line(r#"A="one \" two"#, LineState::START);
        assert_ne!(state, LineState::START);
        assert_eq!(spans.last().unwrap().range, 2..13);
        // 次の行で閉じる。閉じたあとはふつうのルールに戻る
        assert_eq!(
            painted(&rules, r#"three" # done"#, state),
            [("three\"", "string"), ("# done", "comment")]
        );
        let (_, after) = rules.highlight_line(r#"three" # done"#, state);
        assert_eq!(after, LineState::START);
    }

    #[test]
    fn inside_rules_split_the_block() {
        let rules = rules(ENV_LIKE);
        assert_eq!(
            painted(&rules, r#"A="x${HOME}y""#, LineState::START),
            [
                ("A", "property"),
                ("=", "operator"),
                ("\"x", "string"),
                ("${HOME}", "variable.special"),
                ("y\"", "string"),
            ]
        );
    }

    #[test]
    fn skip_after_the_end_does_not_keep_the_block_open() {
        let rules = rules(ENV_LIKE);
        // 閉じたあとに `\y` があっても、文字列は閉じたまま
        let (spans, state) = rules.highlight_line(r#""x" \y"#, LineState::START);
        assert_eq!(state, LineState::START);
        assert_eq!(spans[0].range, 0..3);
    }

    #[test]
    fn nested_captures_keep_the_outer_one() {
        let rules =
            rules("[[rules]]\nmatch = '((a)b)'\ncaptures = { 1 = \"keyword\", 2 = \"string\" }\n");
        assert_eq!(painted(&rules, "ab", LineState::START), [("ab", "keyword")]);
    }

    #[test]
    fn empty_matches_do_not_stall() {
        let rules = rules("[[rules]]\nmatch = 'a*'\nscope = \"keyword\"\n");
        assert_eq!(
            painted(&rules, "bbaab", LineState::START),
            [("aa", "keyword")]
        );
        assert_eq!(painted(&rules, "あいう", LineState::START), []);
    }

    #[test]
    fn line_states_are_computed_lazily_and_invalidated_by_edits() {
        let rules = rules(ENV_LIKE);
        let text = Buffer::new("A=\"one\ntwo\nthree\" # c\nB=2");
        let mut states = LineStates::new();
        assert_eq!(states.state_at(0, &rules, &text), LineState::START);
        assert_ne!(states.state_at(2, &rules, &text), LineState::START);
        assert_eq!(states.state_at(3, &rules, &text), LineState::START);
        // 1 行目で引用符を閉じると、2 行目からは開いていない
        let edited = Buffer::new("A=\"one\"\ntwo\nthree\" # c\nB=2");
        states.invalidate_from(0);
        assert_eq!(states.state_at(1, &rules, &edited), LineState::START);
        // 範囲外の行は最後の行に丸める
        let last = states.state_at(3, &rules, &edited);
        assert_eq!(states.state_at(99, &rules, &edited), last);
    }

    #[test]
    fn stateless_rule_sets_never_read_the_text() {
        let rules = rules("[[rules]]\nmatch = '#.*'\nscope = \"comment\"\n");
        assert!(rules.is_stateless());
        let mut states = LineStates::new();
        let text = Buffer::new("a\nb\nc");
        assert_eq!(states.state_at(2, &rules, &text), LineState::START);
        assert_eq!(states, LineStates::new());
    }

    proptest! {
        /// 範囲は昇順で重ならず、行の中に収まり、文字の境界にある
        #[test]
        fn spans_are_ordered_disjoint_and_on_char_boundaries(
            line in "[a-zA-Z_=#\"\\\\${} あ]{0,40}",
            open in proptest::bool::ANY,
        ) {
            let rules = rules(ENV_LIKE);
            // 開いたままの状態は、閉じない行を読ませて作る
            let state = if open {
                rules.highlight_line("A=\"", LineState::START).1
            } else {
                LineState::START
            };
            let (spans, _) = rules.highlight_line(&line, state);
            let mut at = 0;
            for span in &spans {
                prop_assert!(span.range.start >= at, "{spans:?}");
                prop_assert!(span.range.start < span.range.end);
                prop_assert!(span.range.end <= line.len());
                prop_assert!(line.is_char_boundary(span.range.start));
                prop_assert!(line.is_char_boundary(span.range.end));
                at = span.range.end;
            }
        }

        /// まとめて求めた行頭の状態は、行ごとに順に求めたものと同じ（覚え書きは結果を変えない）
        #[test]
        fn cached_states_match_sequential_highlighting(
            lines in proptest::collection::vec("[a-z=#\" ]{0,12}", 1..8),
            ask in 0usize..8,
        ) {
            let rules = rules(ENV_LIKE);
            let text = Buffer::new(lines.join("\n"));
            let ask = ask.min(lines.len() - 1);
            let mut expected = LineState::START;
            for line in &lines[..ask] {
                expected = rules.highlight_line(line, expected).1;
            }
            let mut states = LineStates::new();
            // 先に後ろの行を聞いても、手前の行を聞いても同じ
            let _ = states.state_at(lines.len() - 1, &rules, &text);
            prop_assert_eq!(states.state_at(ask, &rules, &text), expected);
        }
    }
}
