//! すべてを検索で打った文字と、そのとき選んだ候補の組（パレットの選んだ記録）。
//!
//! 選んだときに、打った文字（[`Query`] の語を小文字にして空白 1 つでつないだもの。先頭の `>` は
//! 含めない）と、選んだ候補（[`Choice`]）を組にして覚える。次に、覚えた文字が今の文字で始まるなら、その候補を
//! 一致の良さより先に、一番上に並べる（[`PaletteChoices::put_first`]。新しく選んだものほど上）。
//!
//! 同じ文字の組は 1 つだけで、新しく選んだものに替わる。新しい順に [`PaletteChoices::LIMIT`] 組まで。フィールドを
//! 公開せず、[`PaletteChoices::chose`] でしか足せないので、この 2 つは常に成り立つ。読み書き（どこにどう保存するか）は
//! Shell が決める。

use std::path::PathBuf;

use super::fuzzy::FuzzyQuery;
use super::search_everywhere::{Listed, Query, Row};
use crate::command::CommandId;

/// 選んだ候補（次の起動でも同じ候補を指せる形）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// 表に載ったコマンド
    Command(CommandId),
    /// 値で増える項目（表の ID がない。`encoding: save as UTF-8` などの名前で指す）
    Item(String),
    /// ファイル（開いているタブも、最近開いたファイルも、パスで指す）
    File(PathBuf),
}

/// すべてを検索で打った文字と選んだ候補の組（新しい順）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteChoices {
    /// 打った文字と選んだ候補（新しい順。文字は重ならず、空でない）
    pairs: Vec<(String, Choice)>,
}

impl PaletteChoices {
    /// 覚える組の数
    pub const LIMIT: usize = 200;

    /// 保存しておいた組（新しい順）から作る。文字は読み直してそろえ、空になるものと 2 度目の文字は捨て、
    /// [`Self::LIMIT`] 組までにする
    pub fn from_saved(pairs: impl IntoIterator<Item = (String, Choice)>) -> Self {
        let mut choices = Self::default();
        for (typed, choice) in pairs {
            let typed = FuzzyQuery::new(&typed).text();
            if choices.pairs.len() == Self::LIMIT
                || typed.is_empty()
                || choices.pairs.iter().any(|(known, _)| *known == typed)
            {
                continue;
            }
            choices.pairs.push((typed, choice));
        }
        choices
    }

    /// 入力欄の文字 `text` で `choice` を選んだことを覚える。何も打っていなければ覚えない。
    /// 覚えているものが変わったか（保存し直すか）を返す
    pub fn chose(&mut self, text: &str, choice: Choice) -> bool {
        let typed = key(&Query::parse(text));
        if typed.is_empty() {
            return false;
        }
        if self
            .pairs
            .first()
            .is_some_and(|(known, chosen)| *known == typed && *chosen == choice)
        {
            return false;
        }
        self.pairs.retain(|(known, _)| *known != typed);
        self.pairs.insert(0, (typed, choice));
        self.pairs.truncate(Self::LIMIT);
        true
    }

    /// 覚えている組（新しい順。保存に使う）
    #[must_use]
    pub fn pairs(&self) -> &[(String, Choice)] {
        &self.pairs
    }

    /// すべてを検索の並び `listed` のうち、今の入力 `query` で始まる文字で前に選んだ候補を、新しく選んだ順に先頭へ
    /// 移す（ほかの行の順は変えない）。今の入力に一致していない候補は、並びにないので出さない。入力が空なら
    /// そのまま。`choice_of` は行が指す候補（覚えられない行は `None`）
    #[must_use]
    pub fn put_first<'a>(
        &self,
        query: &Query,
        listed: Vec<Listed>,
        choice_of: impl Fn(Row) -> Option<&'a Choice>,
    ) -> Vec<Listed> {
        let typed = key(query);
        if typed.is_empty() {
            return listed;
        }
        let mut first = Vec::new();
        let mut rest = listed;
        for (_, choice) in self
            .pairs
            .iter()
            .filter(|(known, _)| known.starts_with(&typed))
        {
            if let Some(at) = rest
                .iter()
                .position(|listed| choice_of(listed.row) == Some(choice))
            {
                first.push(rest.remove(at));
            }
        }
        first.extend(rest);
        first
    }
}

/// 覚える文字（語を小文字にして空白 1 つでつないだもの。先頭の `>` は含めない）
fn key(query: &Query) -> String {
    match query {
        Query::Mixed(query) | Query::Commands(query) => query.text(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::search_everywhere::Reason;

    fn file(path: &str) -> Choice {
        Choice::File(PathBuf::from(path))
    }

    fn listed(rows: &[Row]) -> Vec<Listed> {
        rows.iter()
            .map(|&row| Listed {
                row,
                reason: Reason::Matched(Vec::new()),
            })
            .collect()
    }

    fn rows(listed: &[Listed]) -> Vec<Row> {
        listed.iter().map(|listed| listed.row).collect()
    }

    /// 打った文字は、語を小文字にして空白 1 つでつないで覚える（先頭の `>` は含めない）。空なら覚えない
    #[test]
    fn the_typed_text_is_kept_in_one_form() {
        let mut choices = PaletteChoices::default();
        assert!(choices.chose("  New   TAB ", Choice::Command(CommandId::NewTab)));
        assert!(choices.chose(">save", Choice::Command(CommandId::Save)));
        assert!(!choices.chose("   ", Choice::Command(CommandId::Quit)));
        assert!(!choices.chose(">", Choice::Command(CommandId::Quit)));
        assert_eq!(
            choices.pairs(),
            [
                ("save".to_string(), Choice::Command(CommandId::Save)),
                ("new tab".to_string(), Choice::Command(CommandId::NewTab)),
            ]
        );
    }

    /// 同じ文字でもう一度選ぶと、前の組に替わって一番新しくなる。同じ組なら変わらない
    #[test]
    fn choosing_again_with_the_same_text_replaces_the_pair() {
        let mut choices = PaletteChoices::default();
        assert!(choices.chose("me", file("/w/memo.md")));
        assert!(choices.chose("ne", Choice::Command(CommandId::NewTab)));
        assert!(choices.chose("me", file("/w/meeting.md")));
        assert!(!choices.chose("me", file("/w/meeting.md")));
        assert_eq!(
            choices.pairs(),
            [
                ("me".to_string(), file("/w/meeting.md")),
                ("ne".to_string(), Choice::Command(CommandId::NewTab)),
            ]
        );
    }

    /// 覚えるのは新しい順に LIMIT 組まで
    #[test]
    fn only_the_newest_pairs_are_kept() {
        let mut choices = PaletteChoices::default();
        for n in 0..=PaletteChoices::LIMIT {
            choices.chose(&format!("t{n}"), Choice::Item(format!("item {n}")));
        }
        assert_eq!(choices.pairs().len(), PaletteChoices::LIMIT);
        assert_eq!(choices.pairs()[0].0, format!("t{}", PaletteChoices::LIMIT));
        assert!(choices.pairs().iter().all(|(typed, _)| typed != "t0"));
    }

    /// 保存しておいた組は、文字をそろえ直し、空の文字と 2 度目の文字を捨てる
    #[test]
    fn saved_pairs_are_read_back_in_one_form() {
        let choices = PaletteChoices::from_saved([
            ("Save".to_string(), Choice::Command(CommandId::Save)),
            (" ".to_string(), Choice::Command(CommandId::Quit)),
            ("save".to_string(), Choice::Command(CommandId::SaveAs)),
            ("me".to_string(), file("/w/memo.md")),
        ]);
        assert_eq!(
            choices.pairs(),
            [
                ("save".to_string(), Choice::Command(CommandId::Save)),
                ("me".to_string(), file("/w/memo.md")),
            ]
        );
    }

    /// 今の文字で始まる文字で前に選んだ候補を、新しく選んだ順に先頭へ移す。ほかの行の順は変えない
    #[test]
    fn earlier_choices_for_the_typed_text_come_first() {
        let mut choices = PaletteChoices::default();
        choices.chose("memo", file("/w/memo.md"));
        choices.chose("mee", file("/w/meeting.md"));
        let (memo, meeting) = (file("/w/memo.md"), file("/w/meeting.md"));
        let choice_of = |row: Row| match row {
            Row::File(0) => Some(&memo),
            Row::File(1) => Some(&meeting),
            _ => None,
        };
        let shown = [Row::Command(0), Row::File(0), Row::Command(1), Row::File(1)];
        // `me` は `memo` と `mee` の頭。新しく選んだ `mee` のほうが上
        let put = choices.put_first(&Query::parse("me"), listed(&shown), choice_of);
        assert_eq!(
            rows(&put),
            [Row::File(1), Row::File(0), Row::Command(0), Row::Command(1)]
        );
        // `mem` で始まるのは `memo` だけ
        let put = choices.put_first(&Query::parse("mem"), listed(&shown), choice_of);
        assert_eq!(
            rows(&put),
            [Row::File(0), Row::Command(0), Row::Command(1), Row::File(1)]
        );
        // 覚えた文字より長く打ったら、前の選び方は使わない
        let put = choices.put_first(&Query::parse("memos"), listed(&shown), choice_of);
        assert_eq!(rows(&put), shown);
    }

    /// 今の並びにない候補（今の文字に一致しない）は出さない。入力が空なら並びを変えない
    #[test]
    fn choices_not_in_the_list_and_empty_input_change_nothing() {
        let mut choices = PaletteChoices::default();
        choices.chose("ne", Choice::Command(CommandId::NewTab));
        let new_tab = Choice::Command(CommandId::NewTab);
        let choice_of = |row: Row| match row {
            Row::Command(1) => Some(&new_tab),
            _ => None,
        };
        let shown = [Row::Command(0), Row::File(0)];
        let put = choices.put_first(&Query::parse("ne"), listed(&shown), choice_of);
        assert_eq!(rows(&put), shown);
        let all = [Row::Command(0), Row::Command(1)];
        let put = choices.put_first(&Query::parse(""), listed(&all), choice_of);
        assert_eq!(rows(&put), all);
    }

    /// `>` のあとに打った文字でも、同じ文字として覚え、同じく先頭へ移す
    #[test]
    fn text_after_greater_than_counts_as_the_same_text() {
        let mut choices = PaletteChoices::default();
        choices.chose("new", Choice::Command(CommandId::NewTab));
        let new_tab = Choice::Command(CommandId::NewTab);
        let choice_of = |row: Row| match row {
            Row::Command(1) => Some(&new_tab),
            _ => None,
        };
        let shown = [Row::Command(0), Row::Command(1)];
        let put = choices.put_first(&Query::parse(">ne"), listed(&shown), choice_of);
        assert_eq!(rows(&put), [Row::Command(1), Row::Command(0)]);
    }
}
