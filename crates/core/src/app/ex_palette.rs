//! Vim の `:` で開くパレットの候補と、選んだ候補ですること。
//!
//! 候補は次の順に並べる。
//! 1. 打った Ex コマンドをそのまま実行（何か打っていて、一覧の行とそのまま同じでないとき）。
//!    一覧の行の名前か同じコマンドのほかの名前とそのまま同じなら、代わりにその行を先頭に出す（Enter で打ったとおりに走る）
//! 2. 最近実行した Ex コマンド（[`RecentExCommands`]。新しい順に、打った文字で始まるもの。何も打っていなければ全部）
//! 3. Vim の Ex コマンドの一覧（[`ex_catalog`]。打ったコマンド名で絞り込む）
//! 4. ふつうのコマンド（コマンドパレットの項目。打った文字を含むもの）
//!
//! 範囲（`.,.+2` `%` など）を打ってから一覧の行を選んだら、範囲を受け付けるコマンド（[`Ranged::Takes`]）のときだけ
//! 範囲を残す（`.,.+2` のあとで `:d` の行を選ぶと `.,.+2d`）。受け付けないコマンドでは範囲を落とす。
//!
//! ふつうのコマンドの中身（送る Action など）は Shell のもの。ここは探すための語（[`SearchTerms`]）だけを
//! 受け取り、候補は渡された並びの番号（[`ExItem::AppCommand`]）で指す。番号で指すので、Shell は項目を
//! そのまま引ける（参照の同一性で探し直さなくてよい）。

use std::collections::VecDeque;

use crate::next::ex_catalog::{self, ExEntry, Ranged};
use crate::user_text::UserText;

/// 最近実行した Ex コマンド（新しい順）。打ったとおりの文字（前後の空白と、先頭の `:` を 1 つ除く）で持ち、同じものは
/// 1 つにまとめて新しい所へ動かす。[`Self::LIMIT`] 件まで。覚えるのはアプリを閉じるまで（ファイルに残さない）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentExCommands(VecDeque<UserText>);

impl RecentExCommands {
    /// 覚えておく数
    pub const LIMIT: usize = 10;

    /// 実行した Ex コマンドを覚える。空なら覚えない
    pub fn remember(&mut self, text: &str) {
        let text = ex_text(text).trim();
        if text.is_empty() {
            return;
        }
        self.0.retain(|known| known.as_str() != text);
        self.0.push_front(text.into());
        self.0.truncate(Self::LIMIT);
    }

    /// 新しい順
    pub fn iter(&self) -> impl Iterator<Item = &UserText> {
        self.0.iter()
    }
}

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
    Run(UserText),
    /// 最近実行した Ex コマンド（そのまま実行する）
    Recent(UserText),
    /// Vim の Ex コマンドの一覧の行
    Catalog(&'static ExEntry),
    /// ふつうのコマンド（[`ExPalette::new`] に渡した並びの何番目か）
    AppCommand(usize),
}

/// 選んだ候補ですること
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExChoice {
    /// Vim に渡して実行する
    Submit(UserText),
    /// 入力欄をこの文字にして、続けて引数を打ってもらう（パレットは開いたまま）
    Fill(UserText),
    /// ふつうのコマンドを実行する（何番目の項目か）
    AppCommand(usize),
}

impl ExItem {
    /// 頭に範囲 `range` を打ってあるときに、この候補を選んだらすること（total function）。一覧の行は、範囲を
    /// 受け付けるコマンドなら範囲を残す
    #[must_use]
    pub fn choice(&self, range: &str) -> ExChoice {
        match self {
            Self::Run(text) | Self::Recent(text) => ExChoice::Submit(text.clone()),
            Self::Catalog(entry) => {
                let range = match entry.ranged {
                    Ranged::Takes => range,
                    Ranged::Without => "",
                };
                match entry.argument {
                    Some(argument) => ExChoice::Fill(format!("{range}{argument}").into()),
                    None => ExChoice::Submit(format!("{range}{}", entry.name).into()),
                }
            }
            Self::AppCommand(index) => ExChoice::AppCommand(*index),
        }
    }
}

/// `:` のパレットの候補を作るもの（開いている間、ふつうのコマンドの探すための語と、開いたときの最近の Ex コマンドを持つ）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExPalette {
    commands: Vec<SearchTerms>,
    recent: RecentExCommands,
}

impl ExPalette {
    /// `commands` はふつうのコマンドの探すための語（並べる順）
    #[must_use]
    pub fn new(commands: Vec<SearchTerms>) -> Self {
        Self {
            commands,
            recent: RecentExCommands::default(),
        }
    }

    /// 一覧に並べる最近の Ex コマンド
    #[must_use]
    pub fn with_recent(self, recent: RecentExCommands) -> Self {
        Self { recent, ..self }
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
            None if !trimmed.is_empty() => items.push(ExItem::Run(trimmed.into())),
            None => {}
        }
        // 最近のものは、打った文字（後ろの空白は残す: `e ` は `e a.txt` に合い、`earlier` には合わない）で始まるもの。
        // 打ったものと同じものは、上の行と同じことをするので出さない
        let typed = text.trim_start();
        items.extend(
            self.recent
                .iter()
                .filter(|recent| recent.starts_with(typed) && recent.as_str() != trimmed)
                .map(|recent| ExItem::Recent(recent.clone())),
        );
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
        let range = ex_catalog::typed_range(ex_text(query));
        self.items(query).get(row).map(|item| item.choice(range))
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
    use crate::next::mark::Marks;
    use crate::next::{Scene, parse_ex};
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
            ExItem::Run("%s/a/b/g".into())
        );
        // 引数を打つもの（`e`）は、名前だけ打っても実行する行を出す
        assert_eq!(palette().items("e")[0], ExItem::Run("e".into()));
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
        assert_eq!(nowrap[0], ExItem::Run("set nowrap".into()));
        assert_eq!(catalog_names(&nowrap), set);
        // 大文字小文字も見る: `bN` は前のタブ（`bp` の別名）で、`bn` ではない
        assert!(matches!(palette.items("bN")[0], ExItem::Catalog(entry) if entry.name == "bp"));
        // 行の番号だけの行（`10`）は、範囲として読むので一覧の全部が並ぶ。その中でも先頭に来る
        assert!(matches!(palette.items("10")[0], ExItem::Catalog(entry) if entry.name == "10"));
    }

    /// `texts` を古い順に実行した、最近の Ex コマンド
    fn recent(texts: &[&str]) -> RecentExCommands {
        let mut recent = RecentExCommands::default();
        for text in texts {
            recent.remember(text);
        }
        recent
    }

    fn recent_rows(items: &[ExItem]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|item| match item {
                ExItem::Recent(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// 同じものは 1 つにまとめて新しい所へ動かし、前後の空白と先頭の `:` は除き、空は覚えず、上限を超えたら古いものを忘れる
    #[test]
    fn recent_commands_keep_the_newest_once() {
        let commands = recent(&["w", " %s/a/b/g ", ":sort", "w", "  "]);
        let texts: Vec<&str> = commands.iter().map(UserText::as_str).collect();
        assert_eq!(texts, ["w", "sort", "%s/a/b/g"]);
        let many: Vec<String> = (0..=RecentExCommands::LIMIT)
            .map(|n| n.to_string())
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let commands = recent(&many);
        assert_eq!(commands.iter().count(), RecentExCommands::LIMIT);
        assert_eq!(commands.iter().last().map(UserText::as_str), Some("1"));
    }

    /// 何も打っていなければ、最近のものを新しい順に一覧の頭に並べ、そのあとに一覧の全部が続く
    #[test]
    fn recent_commands_come_first_when_nothing_is_typed() {
        let palette = palette().with_recent(recent(&["w", "%s/a/b/g"]));
        let items = palette.items("");
        assert_eq!(
            items[..2],
            [
                ExItem::Recent("%s/a/b/g".into()),
                ExItem::Recent("w".into())
            ]
        );
        assert_eq!(
            catalog_names(&items),
            catalog_names(&self::palette().items(""))
        );
        assert_eq!(items.len(), ex_catalog::EX_COMMANDS.len() + 3 + 2);
    }

    /// 打ったら、打った文字で始まる最近のものを、そのまま実行する行（か、そのまま同じ一覧の行）のすぐ後ろに並べる。
    /// 打ったものと同じものは出さない
    #[test]
    fn recent_commands_starting_with_the_typed_text_follow_the_first_row() {
        let palette =
            palette().with_recent(recent(&["w", "s/x/y/", "e a.txt", "earlier 1f", "s/a/b/g"]));
        let items = palette.items("s");
        assert_eq!(items[0], ExItem::Run("s".into()));
        assert_eq!(recent_rows(&items[1..3]), ["s/a/b/g", "s/x/y/"]);
        assert!(matches!(items[3], ExItem::Catalog(_)));
        assert_eq!(recent_rows(&palette.items("s/a/b/g")), [] as [&str; 0]);
        assert_eq!(recent_rows(&palette.items("s/x")), ["s/x/y/"]);
        // 後ろの空白は残して比べる
        assert_eq!(recent_rows(&palette.items("e ")), ["e a.txt"]);
        assert_eq!(recent_rows(&palette.items("e")), ["earlier 1f", "e a.txt"]);
        // そのまま同じ一覧の行が先頭のときも、同じものは出さない
        let items = palette.items("w");
        assert!(matches!(items[0], ExItem::Catalog(entry) if entry.name == "w"));
        assert_eq!(recent_rows(&items), [] as [&str; 0]);
        assert_eq!(recent_rows(&palette.items("x")), [] as [&str; 0]);
    }

    /// 最近のものを選ぶと、打ってある範囲によらず、覚えたとおりに実行する
    #[test]
    fn choosing_a_recent_command_submits_it_as_it_was() {
        let palette = palette().with_recent(recent(&["'<,'>s/a/b/", "w"]));
        assert_eq!(palette.choose("", 0), Some(ExChoice::Submit("w".into())));
        assert_eq!(
            palette.choose("'<,'>", 1),
            Some(ExChoice::Submit("'<,'>s/a/b/".into()))
        );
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
        assert_eq!(palette.choose("w", 0), Some(ExChoice::Submit("w".into())));
        assert_eq!(
            palette.choose("3,5d", 0),
            Some(ExChoice::Submit("3,5d".into()))
        );
        let edit = palette
            .items("edit")
            .iter()
            .position(|item| matches!(item, ExItem::Catalog(entry) if entry.name == "e"));
        assert_eq!(
            edit.and_then(|row| palette.choose("edit", row)),
            Some(ExChoice::Fill("e ".into()))
        );
        let close = palette.items("close").len() - 1;
        assert_eq!(
            palette.choose("close", close),
            Some(ExChoice::AppCommand(1))
        );
        assert_eq!(palette.choose("close", close + 1), None);
    }

    /// 一覧の行を選んだときの、打った範囲: 範囲を受け付けるコマンドなら残し、受け付けないコマンドなら落とす
    fn chosen(query: &str, name: &str) -> Option<ExChoice> {
        let palette = palette();
        let row = palette
            .items(query)
            .iter()
            .position(|item| matches!(item, ExItem::Catalog(entry) if entry.name == name))?;
        palette.choose(query, row)
    }

    #[test]
    fn a_typed_range_is_kept_for_a_command_that_takes_it() {
        assert_eq!(
            chosen(".,.+2", "d"),
            Some(ExChoice::Submit(".,.+2d".into()))
        );
        assert_eq!(
            chosen("%so", "sort"),
            Some(ExChoice::Submit("%sort".into()))
        );
        assert_eq!(
            chosen("'<,'>", "norm"),
            Some(ExChoice::Fill("'<,'>norm ".into()))
        );
        assert_eq!(chosen(" 3,5 s", "s"), Some(ExChoice::Fill("3,5s/".into())));
        // 先頭の `:` は癖で打ったもの（範囲に含めない）
        assert_eq!(
            chosen(":$-1,$>", ">"),
            Some(ExChoice::Submit("$-1,$>".into()))
        );
    }

    #[test]
    fn a_typed_range_is_dropped_for_a_command_that_does_not_take_it() {
        assert_eq!(chosen(".,.+2", "w"), Some(ExChoice::Submit("w".into())));
        assert_eq!(chosen("3,5e", "e"), Some(ExChoice::Fill("e ".into())));
        // 見せる名前に範囲を含む行は、その範囲のまま
        assert_eq!(chosen("3,5", "%s"), Some(ExChoice::Fill("%s/".into())));
    }

    #[test]
    fn nothing_is_added_without_a_typed_range() {
        assert_eq!(chosen("de", "d"), Some(ExChoice::Submit("d".into())));
        assert_eq!(chosen("", "s"), Some(ExChoice::Fill("s/".into())));
    }

    /// `typed` を打って Enter（先頭の行を選ぶ）を押したとき、打ったとおりのコマンドが走るか。
    /// 渡すものが打ったものと同じ文字か、読んだ結果が同じコマンドなら走る（`write` を打って `w` を渡すのはよい）。
    /// 走らなければ、何を打って何を選んだかの文
    fn runs_as_typed(palette: &ExPalette, typed: &str) -> Result<(), String> {
        let marks = Marks::default();
        let scene = Scene {
            current: 0,
            last: 20,
            marks: &marks,
            selected: None,
        };
        let parse = |text: &str| parse_ex(text, &scene).ok();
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

    fn recent_texts() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(query(), 0..15)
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

        /// 最近のものは、そのまま実行する行（か、そのまま同じ一覧の行）の後ろ、一覧の行の前に、新しい順で続けて並び、
        /// どれも打った文字で始まって、打ったものと同じではなく、重ならない
        #[test]
        fn recent_rows_follow_the_first_row(text in query(), texts in recent_texts()) {
            let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
            let commands = recent(&texts);
            let palette = ExPalette::new(Vec::new()).with_recent(commands.clone());
            let items = palette.items(&text);
            let rows: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, item)| matches!(item, ExItem::Recent(_)))
                .map(|(row, _)| row)
                .collect();
            // 何か打っていれば、先頭はそのまま実行する行か、そのまま同じ一覧の行
            let first = usize::from(!ex_text(&text).trim().is_empty());
            prop_assert!(rows.iter().enumerate().all(|(n, row)| *row == first + n), "{:?}", rows);
            let listed = recent_rows(&items);
            let typed = ex_text(&text).trim_start();
            prop_assert!(listed.iter().all(|row| row.starts_with(typed) && *row != ex_text(&text).trim()));
            let expected: Vec<&str> = commands
                .iter()
                .map(UserText::as_str)
                .filter(|row| listed.contains(row))
                .collect();
            prop_assert_eq!(listed, expected);
        }

        /// 並んだ行はどれも選べ、並びの外は選べない
        #[test]
        fn every_listed_row_can_be_chosen(
            text in query(),
            terms in terms(),
            texts in recent_texts(),
            extra in 0usize..5,
        ) {
            let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
            let palette = ExPalette::new(terms.iter().map(SearchTerms::new).collect())
                .with_recent(recent(&texts));
            let items = palette.items(&text);
            for (row, item) in items.iter().enumerate() {
                let range = ex_catalog::typed_range(ex_text(&text));
                prop_assert_eq!(palette.choose(&text, row), Some(item.choice(range)));
            }
            prop_assert_eq!(palette.choose(&text, items.len() + extra), None);
        }
    }
}
