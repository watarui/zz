//! Vim の `:` で開くパレットの候補と、選んだ候補ですること。
//!
//! 候補は次の順に並べる。
//! 1. 打った Ex コマンドをそのまま実行（何か打っていて、一覧の行とそのまま同じでないとき）。
//!    一覧の行の名前か同じコマンドのほかの名前とそのまま同じなら、代わりにその行を先頭に出す（Enter で打ったとおりに走る）
//! 2. Vim の `:` コマンドの一覧（[`ex_catalog`]。打ったコマンド名で絞り込む）
//! 3. ふつうのコマンド（コマンドパレットの項目。打った文字を含むもの）
//!
//! ふつうのコマンドの中身（送る Action など）は Shell のもの。ここは探すための語（[`SearchTerms`]）だけを
//! 受け取り、候補は渡された並びの番号（[`ExItem::AppCommand`]）で指す。番号で指すので、Shell は項目を
//! そのまま引ける（参照の同一性で探し直さなくてよい）。

use crate::vim::ex_catalog::{self, ExEntry};

/// ふつうのコマンドを探すための語（主の名前・添え書き・探すための語）。
///
/// 打つたびにすべての項目を調べるので、作るときに一度だけ小文字にしておく（smart constructor）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTerms(Vec<String>);

impl SearchTerms {
    pub fn new<S: AsRef<str>>(terms: impl IntoIterator<Item = S>) -> Self {
        Self(
            terms
                .into_iter()
                .map(|term| term.as_ref().to_lowercase())
                .collect(),
        )
    }

    /// `needle`（小文字にしたもの）をどれかの語が含むか。空ならいつも含む
    fn contains(&self, needle: &str) -> bool {
        needle.is_empty() || self.0.iter().any(|term| term.contains(needle))
    }
}

/// 並べる候補
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExItem {
    /// 打ったもの（前後の空白を除く）をそのまま実行
    Run(String),
    /// Vim の `:` コマンドの一覧の行
    Catalog(&'static ExEntry),
    /// ふつうのコマンド（[`ExPalette::new`] に渡した並びの何番目か）
    AppCommand(usize),
}

/// 選んだ候補ですること
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExChoice {
    /// Vim に渡して実行する
    Submit(String),
    /// 入力欄をこの文字にして、続けて引数を打ってもらう（パレットは開いたまま）
    Fill(&'static str),
    /// ふつうのコマンドを実行する（何番目の項目か）
    AppCommand(usize),
}

impl ExItem {
    /// この候補を選んだときにすること（total function）
    #[must_use]
    pub fn choice(&self) -> ExChoice {
        match self {
            Self::Run(text) => ExChoice::Submit(text.clone()),
            Self::Catalog(entry) => match entry.argument {
                Some(argument) => ExChoice::Fill(argument),
                None => ExChoice::Submit(entry.name.to_string()),
            },
            Self::AppCommand(index) => ExChoice::AppCommand(*index),
        }
    }
}

/// `:` のパレットの候補を作るもの（開いている間、ふつうのコマンドの探すための語を持つ）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExPalette {
    commands: Vec<SearchTerms>,
}

impl ExPalette {
    /// `commands` はふつうのコマンドの探すための語（並べる順）
    #[must_use]
    pub fn new(commands: Vec<SearchTerms>) -> Self {
        Self { commands }
    }

    /// 入力欄の文字から候補を並べる。先頭の `:` は癖で打っても無いものとして扱う
    #[must_use]
    pub fn items(&self, query: &str) -> Vec<ExItem> {
        let text = ex_text(query);
        let trimmed = text.trim();
        let mut catalog = ex_catalog::matching(text);
        // 一覧の行の名前か同じコマンドのほかの名前にそのまま一致すれば、その行を先頭にし、打ったものを実行する行は
        // 出さない（Enter でその行を選ぶ）。ほかの行の並びは変えない。することの違う近いコマンド（`set nowrap`）は
        // 一致に数えず、打ったものを実行する行を出す
        let listed = catalog.iter().position(|entry| {
            entry.argument.is_none() && (entry.name == trimmed || entry.aliases.contains(&trimmed))
        });
        let mut items = Vec::new();
        match listed {
            Some(row) => items.push(ExItem::Catalog(catalog.remove(row))),
            None if !trimmed.is_empty() => items.push(ExItem::Run(trimmed.to_string())),
            None => {}
        }
        items.extend(catalog.into_iter().map(ExItem::Catalog));
        let needle = trimmed.to_lowercase();
        items.extend(
            self.commands
                .iter()
                .enumerate()
                .filter(|(_, terms)| terms.contains(&needle))
                .map(|(index, _)| ExItem::AppCommand(index)),
        );
        items
    }

    /// 入力欄が `query` のとき、`row` 行目を選んだらすること。行がなければ `None`
    #[must_use]
    pub fn choose(&self, query: &str, row: usize) -> Option<ExChoice> {
        self.items(query).get(row).map(ExItem::choice)
    }
}

/// 入力欄の文字から、先頭の `:` を 1 つ除いたもの（癖で `:` を打っても同じに扱う）
#[must_use]
pub fn ex_text(query: &str) -> &str {
    query.strip_prefix(':').unwrap_or(query)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vim::{ExCommand, Lines};
    use proptest::prelude::*;

    fn palette() -> ExPalette {
        ExPalette::new(vec![
            SearchTerms::new(["workspace: new tab", "New Tab", "untitled"]),
            SearchTerms::new(["tab: close", "Close Tab"]),
            SearchTerms::new(["editor: toggle soft wrap", "折り返し"]),
        ])
    }

    fn commands(items: &[ExItem]) -> Vec<usize> {
        items
            .iter()
            .filter_map(|item| match item {
                ExItem::AppCommand(index) => Some(*index),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn empty_query_lists_the_whole_catalog_then_every_command() {
        let items = palette().items("");
        assert_eq!(items.len(), ex_catalog::EX_COMMANDS.len() + 3);
        assert!(matches!(items[0], ExItem::Catalog(entry) if entry.name == "w"));
        assert_eq!(commands(&items), [0, 1, 2]);
    }

    #[test]
    fn typed_command_runs_as_is_unless_listed_exactly() {
        // `w` は一覧にそのままある
        let items = palette().items("w");
        assert!(matches!(items[0], ExItem::Catalog(entry) if entry.name == "w"));
        // 別名でも一致すれば、打ったものを実行する行は出さない
        assert!(!matches!(palette().items("write")[0], ExItem::Run(_)));
        // 範囲や引数つきは、打ったものをそのまま実行する行を先頭に出す
        assert_eq!(
            palette().items(" %s/a/b/g ")[0],
            ExItem::Run("%s/a/b/g".to_string())
        );
        // 引数を打つもの（`e`）は、名前だけ打っても実行する行を出す
        assert_eq!(palette().items("e")[0], ExItem::Run("e".to_string()));
    }

    fn catalog_names(items: &[ExItem]) -> Vec<&'static str> {
        items
            .iter()
            .filter_map(|item| match item {
                ExItem::Catalog(entry) => Some(entry.name),
                _ => None,
            })
            .collect()
    }

    /// 一覧の行とそのまま同じ名前を打つと、その行が先頭に来て、ほかの行は一覧の順のまま続く。することの違う
    /// 近いコマンド（`set nowrap`）を打つと、打ったものを実行する行が先頭で、一覧の行は同じ名前で探したときと同じに並ぶ
    #[test]
    fn an_exactly_typed_name_comes_first_and_the_rest_keeps_its_order() {
        let palette = palette();
        let set = catalog_names(&palette.items("set"));
        let syntax = palette.items("set syntax");
        assert!(matches!(syntax[0], ExItem::Catalog(entry) if entry.name == "set syntax"));
        let rest: Vec<&str> = set
            .iter()
            .copied()
            .filter(|name| *name != "set syntax")
            .collect();
        assert_eq!(catalog_names(&syntax[1..]), rest);
        let nowrap = palette.items("set nowrap");
        assert_eq!(nowrap[0], ExItem::Run("set nowrap".to_string()));
        assert_eq!(catalog_names(&nowrap), set);
        // 大文字小文字も見る: `bN` は前のタブ（`bp` の別名）で、`bn` ではない
        assert!(matches!(palette.items("bN")[0], ExItem::Catalog(entry) if entry.name == "bp"));
        // 行の番号だけの行（`10`）は、範囲として読むので一覧の全部が並ぶ。その中でも先頭に来る
        assert!(matches!(palette.items("10")[0], ExItem::Catalog(entry) if entry.name == "10"));
    }

    #[test]
    fn leading_colon_is_ignored() {
        assert_eq!(palette().items(":w"), palette().items("w"));
        assert_eq!(ex_text("::w"), ":w");
    }

    #[test]
    fn commands_match_any_term_ignoring_case() {
        assert_eq!(commands(&palette().items("NEW")), [0]);
        assert_eq!(commands(&palette().items("tab")), [0, 1]);
        assert_eq!(commands(&palette().items("折り")), [2]);
        assert_eq!(
            commands(&palette().items("nothing like this")),
            [] as [usize; 0]
        );
    }

    #[test]
    fn choosing_decides_submit_fill_or_command() {
        let palette = palette();
        assert_eq!(
            palette.choose("w", 0),
            Some(ExChoice::Submit("w".to_string()))
        );
        assert_eq!(
            palette.choose("3,5d", 0),
            Some(ExChoice::Submit("3,5d".to_string()))
        );
        let edit = palette
            .items("edit")
            .iter()
            .position(|item| matches!(item, ExItem::Catalog(entry) if entry.name == "e"));
        assert_eq!(
            edit.and_then(|row| palette.choose("edit", row)),
            Some(ExChoice::Fill("e "))
        );
        let close = palette.items("close").len() - 1;
        assert_eq!(
            palette.choose("close", close),
            Some(ExChoice::AppCommand(1))
        );
        assert_eq!(palette.choose("close", close + 1), None);
    }

    /// `typed` を打って Enter（先頭の行を選ぶ）を押したとき、打ったとおりのコマンドが走るか。
    /// 渡すものが打ったものと同じ文字か、読んだ結果が同じコマンドなら走る（`write` を打って `w` を渡すのはよい）。
    /// 走らなければ、何を打って何を選んだかの文
    fn runs_as_typed(palette: &ExPalette, typed: &str) -> Result<(), String> {
        let lines = Lines {
            current: 0,
            last: 20,
            visual: None,
            marks: Vec::new(),
        };
        let parse = |text: &str| ExCommand::parse(text, &lines).ok();
        let expected = ex_text(typed).trim();
        let submitted = match palette.choose(typed, 0) {
            Some(ExChoice::Submit(submitted)) => submitted,
            other => return Err(format!("{typed:?}: 先頭の行は {other:?}")),
        };
        let typed_command = parse(expected);
        if submitted == expected || (typed_command.is_some() && parse(&submitted) == typed_command)
        {
            Ok(())
        } else {
            Err(format!(
                "{typed:?}（{typed_command:?}）: 先頭の行は {submitted:?}（{:?}）",
                parse(&submitted)
            ))
        }
    }

    /// 一覧に載るどの名前（見せる名前・別名・近いコマンド）と、`:set` のオプションのどの書き方（`no` `inv` `!` `?`
    /// `=値`、縮めた `se`）も、前後に空白を付けても `:` を付けても
    fn typed_names() -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for entry in ex_catalog::EX_COMMANDS {
            names.push(entry.name.to_string());
            names.extend(entry.aliases.iter().map(ToString::to_string));
            names.extend(entry.related.iter().map(ToString::to_string));
        }
        // `:set` のオプションの名前（`no` を除き、`=` より前）と、値を書くものか
        let mut options: Vec<(String, bool)> = Vec::new();
        for name in &names {
            let Some(option) = name.strip_prefix("set ") else {
                continue;
            };
            let (option, valued) = match option.split_once('=') {
                Some((option, _)) => (option, true),
                None => (option.strip_prefix("no").unwrap_or(option), false),
            };
            if !options.iter().any(|(known, _)| known == option) {
                options.push((option.to_string(), valued));
            }
        }
        for (option, valued) in options {
            let forms = if valued {
                ["=0", "=2", "=4", "=8", "=79", "?", ""]
                    .map(|value| format!("{option}{value}"))
                    .to_vec()
            } else {
                vec![
                    option.clone(),
                    format!("no{option}"),
                    format!("inv{option}"),
                    format!("{option}!"),
                    format!("{option}?"),
                ]
            };
            for form in forms {
                names.push(format!("set {form}"));
                names.push(format!("se {form}"));
            }
        }
        names.sort();
        names.dedup();
        names
            .into_iter()
            .flat_map(|name| [format!(":{name}"), format!("  {name} "), name])
            .collect()
    }

    /// 一覧のどの名前・どの別名・`:set` のどの書き方をそのまま打って Enter を押しても、打ったとおりのコマンドが走る
    /// （`:set syntax` で `:set wrap`、`:set nowrap` で折り返しが入る、`:10` で保存する、`:bN` で次のタブへ、
    /// `:&&` でフラグを引き継がない、といった取り違えをしない）
    #[test]
    fn enter_on_an_exactly_typed_name_runs_what_was_typed() {
        let palette = palette();
        let wrong: Vec<String> = typed_names()
            .iter()
            .filter_map(|typed| runs_as_typed(&palette, typed).err())
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    fn query() -> impl Strategy<Value = String> {
        "[:% a-zA-Z0-9'<>,/!.$]{0,10}"
    }

    fn terms() -> impl Strategy<Value = Vec<Vec<String>>> {
        prop::collection::vec(prop::collection::vec("[a-zA-Z :]{0,8}", 0..3), 0..8)
    }

    proptest! {
        /// 先頭の `:` は 1 つなら打っても打たなくても同じ候補になる（除くのは 1 つだけなので、
        /// `:` で始まる文字列に足すと 2 つになり、別のものになる）
        #[test]
        fn leading_colon_does_not_change_items(text in query(), terms in terms()) {
            prop_assume!(!text.starts_with(':'));
            let palette = ExPalette::new(terms.iter().map(SearchTerms::new).collect());
            prop_assert_eq!(palette.items(&format!(":{text}")), palette.items(&text));
        }

        /// ふつうのコマンドの番号は、渡した並びの中にあり、順を保って重ならない
        #[test]
        fn command_indices_are_in_range_and_ascending(text in query(), terms in terms()) {
            let palette = ExPalette::new(terms.iter().map(SearchTerms::new).collect());
            let indices = commands(&palette.items(&text));
            prop_assert!(indices.iter().all(|index| *index < terms.len()));
            prop_assert!(indices.windows(2).all(|pair| pair[0] < pair[1]));
        }

        /// そのまま実行する行は、何か打ったときに先頭に 1 つだけ出て、中身は打ったものの前後の空白を除いたもの
        #[test]
        fn run_row_is_first_and_at_most_one(text in query(), terms in terms()) {
            let palette = ExPalette::new(terms.iter().map(SearchTerms::new).collect());
            let items = palette.items(&text);
            let runs: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, item)| matches!(item, ExItem::Run(_)))
                .map(|(row, _)| row)
                .collect();
            prop_assert!(runs.is_empty() || runs == [0]);
            if let Some(ExItem::Run(run)) = items.first() {
                prop_assert_eq!(run.as_str(), ex_text(&text).trim());
                prop_assert!(!run.is_empty());
            }
            if ex_text(&text).trim().is_empty() {
                prop_assert!(runs.is_empty());
                prop_assert_eq!(commands(&items).len(), terms.len());
            }
        }

        /// 並んだ行はどれも選べ、並びの外は選べない
        #[test]
        fn every_listed_row_can_be_chosen(text in query(), terms in terms(), extra in 0usize..5) {
            let palette = ExPalette::new(terms.iter().map(SearchTerms::new).collect());
            let items = palette.items(&text);
            for (row, item) in items.iter().enumerate() {
                prop_assert_eq!(palette.choose(&text, row), Some(item.choice()));
            }
            prop_assert_eq!(palette.choose(&text, items.len() + extra), None);
        }
    }
}
