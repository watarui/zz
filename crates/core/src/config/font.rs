//! 本文のフォントの候補（`editor.font_family`）。
//!
//! VS Code の `editor.fontFamily` と同じく CSS の `font-family` の書き方で、カンマで区切って並べる
//! （`"'PlemolJP Console NF', 'Cica', Menlo, monospace"`）。名前は引用符で囲んでも囲まなくてもよい。
//! 画面は、入っているフォントの名前と比べて最初に見つかったものを使う（[`FontFamilies::choose`]）。
//! GPUI は見つからない名前のフォントで文字を並べようとすると落ちるので、入っていない名前は使わない。
//!
//! 書いていないとき（と候補の `monospace`）は、OS が等幅に選ぶフォントを使う（[`system_monospace`]。
//! Linux は fontconfig の `monospace`。引くのは Shell）。使えなければエディタコンポーネントの既定のフォント。

use std::fmt;

/// フォントの候補 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontFamily {
    /// フォントの名前
    Named(String),
    /// 総称の `monospace`（`ui-monospace` も）。エディタの既定の等幅フォント
    Monospace,
}

/// フォントの候補を優先する順に並べたもの。空にはならない（smart constructor の [`FontFamilies::parse`] で作る）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFamilies(Vec<FontFamily>);

/// 使うフォント
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice<'a> {
    /// 入っているフォント（名前は入っているフォントの書き方）
    Installed(&'a str),
    /// エディタの既定の等幅フォント（`monospace` に当たったか、どれも入っていない）
    Default,
}

impl FontFamilies {
    /// カンマで区切った候補を読む。引用符が閉じていない・候補が 1 つもないなら `None`。
    /// 空の候補（`a,,b`）は読み飛ばす
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut families = Vec::new();
        let mut rest = text.trim_start();
        while !rest.is_empty() {
            let (family, after) = match rest.chars().next() {
                Some(quote @ ('\'' | '"')) => quoted(&rest[1..], quote)?,
                _ => bare(rest),
            };
            families.extend(family);
            rest = after.strip_prefix(',').unwrap_or(after).trim_start();
        }
        (!families.is_empty()).then_some(Self(families))
    }

    #[must_use]
    pub fn families(&self) -> &[FontFamily] {
        &self.0
    }

    /// 入っているフォント（`installed`）から使うものを選ぶ。
    ///
    /// 前から順に、入っている名前（大文字・小文字は区別しない）か `monospace` に当たったところで決める。
    /// どれも入っていなければ既定の等幅フォント
    #[must_use]
    pub fn choose<'a>(&self, installed: &'a [String]) -> FontChoice<'a> {
        for family in &self.0 {
            match family {
                FontFamily::Monospace => return FontChoice::Default,
                FontFamily::Named(name) => {
                    if let Some(found) = installed_name(name, installed) {
                        return FontChoice::Installed(found);
                    }
                }
            }
        }
        FontChoice::Default
    }
}

/// 設定にフォントが書かれていないときのフォント。OS が等幅に選ぶフォント（`system`。Linux の fontconfig の
/// `monospace`）が入っていれば（`installed` にあれば）それ。引けなかった・入っていないなら、エディタの既定の等幅フォント
#[must_use]
pub fn system_monospace<'a>(system: Option<&str>, installed: &'a [String]) -> FontChoice<'a> {
    system
        .and_then(|name| installed_name(name, installed))
        .map_or(FontChoice::Default, FontChoice::Installed)
}

/// `name` が入っていれば、入っているフォントの書き方の名前（大文字・小文字は区別しない）
fn installed_name<'a>(name: &str, installed: &'a [String]) -> Option<&'a str> {
    installed
        .iter()
        .find(|i| i.eq_ignore_ascii_case(name))
        .map(String::as_str)
}

/// 引用符で囲んだ名前（`body` は開きの引用符の後ろ）と、その後ろ。閉じていない・後ろがカンマでないなら `None`
fn quoted(body: &str, quote: char) -> Option<(Option<FontFamily>, &str)> {
    let close = body.find(quote)?;
    let after = body[close + quote.len_utf8()..].trim_start();
    if !(after.is_empty() || after.starts_with(',')) {
        return None;
    }
    let name = body[..close].trim();
    Some((
        (!name.is_empty()).then(|| FontFamily::Named(name.to_string())),
        after,
    ))
}

/// 引用符なしの名前と、その後ろ。途中の空白は 1 つにまとめる（CSS と同じ）
fn bare(text: &str) -> (Option<FontFamily>, &str) {
    let end = text.find(',').unwrap_or(text.len());
    let name = text[..end].split_whitespace().collect::<Vec<_>>().join(" ");
    let family = match name.to_ascii_lowercase().as_str() {
        "" => None,
        "monospace" | "ui-monospace" => Some(FontFamily::Monospace),
        _ => Some(FontFamily::Named(name)),
    };
    (family, &text[end..])
}

/// 設定ファイルに書く形（名前は引用符で囲む）
impl fmt::Display for FontFamilies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, family) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            match family {
                FontFamily::Named(name) if name.contains('\'') => write!(f, "\"{name}\"")?,
                FontFamily::Named(name) => write!(f, "'{name}'")?,
                FontFamily::Monospace => f.write_str("monospace")?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn named(name: &str) -> FontFamily {
        FontFamily::Named(name.to_string())
    }

    fn installed(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    /// 設定ファイルに書く形: 名前は引用符で囲み、`'` を含むなら `"` で囲む
    #[test]
    fn writes_the_list_back() {
        let families = FontFamilies::parse("Cica, \"O'Font\", monospace").unwrap();
        assert_eq!(families.to_string(), "'Cica', \"O'Font\", monospace");
        assert_eq!(families.families().len(), 3);
    }

    #[test]
    fn reads_a_css_font_family_list() {
        let families = FontFamilies::parse("'PlemolJP Console NF', \"Cica\", Menlo, monospace");
        assert_eq!(
            families.map(|f| f.0),
            Some(vec![
                named("PlemolJP Console NF"),
                named("Cica"),
                named("Menlo"),
                FontFamily::Monospace,
            ])
        );
    }

    #[test]
    fn a_single_name_needs_no_quotes() {
        assert_eq!(
            FontFamilies::parse("SF Mono").map(|f| f.0),
            Some(vec![named("SF Mono")])
        );
        assert_eq!(
            FontFamilies::parse("  Source   Code  Pro ").map(|f| f.0),
            Some(vec![named("Source Code Pro")])
        );
    }

    #[test]
    fn empty_entries_are_skipped() {
        assert_eq!(
            FontFamilies::parse("a,, ,b,").map(|f| f.0),
            Some(vec![named("a"), named("b")])
        );
    }

    #[test]
    fn rejects_blank_lists_and_broken_quotes() {
        assert_eq!(FontFamilies::parse(""), None);
        assert_eq!(FontFamilies::parse(" , ''"), None);
        assert_eq!(FontFamilies::parse("'Cica"), None);
        assert_eq!(FontFamilies::parse("'Cica' Menlo"), None);
    }

    #[test]
    fn chooses_the_first_installed_family() {
        let families = FontFamilies::parse("'PlemolJP Console NF', 'Cica', 'Menlo', monospace");
        let families = families.unwrap();
        let fonts = installed(&["Menlo", "Cica"]);
        assert_eq!(families.choose(&fonts), FontChoice::Installed("Cica"));
        let fonts = installed(&["Menlo"]);
        assert_eq!(families.choose(&fonts), FontChoice::Installed("Menlo"));
        assert_eq!(families.choose(&[]), FontChoice::Default);
    }

    #[test]
    fn names_match_ignoring_case_and_use_the_installed_spelling() {
        let families = FontFamilies::parse("menlo").unwrap();
        let fonts = installed(&["Menlo"]);
        assert_eq!(families.choose(&fonts), FontChoice::Installed("Menlo"));
    }

    #[test]
    fn monospace_stops_the_search_at_the_default_font() {
        let families = FontFamilies::parse("Nope, monospace, Menlo").unwrap();
        let fonts = installed(&["Menlo"]);
        assert_eq!(families.choose(&fonts), FontChoice::Default);
    }

    /// 書いていないときは、OS が等幅に選ぶフォントが入っていればそれ（入っているフォントの書き方で）
    #[test]
    fn unset_uses_the_system_monospace_when_installed() {
        let fonts = installed(&["DejaVu Sans Mono", "PlemolJP Console NF"]);
        assert_eq!(
            system_monospace(Some("PlemolJP Console NF"), &fonts),
            FontChoice::Installed("PlemolJP Console NF")
        );
        assert_eq!(
            system_monospace(Some("dejavu sans mono"), &fonts),
            FontChoice::Installed("DejaVu Sans Mono")
        );
    }

    /// 引けなかった・入っていない（画面が知らない名前）なら、エディタの既定の等幅フォント
    #[test]
    fn unset_falls_back_to_the_default_font() {
        let fonts = installed(&["DejaVu Sans Mono"]);
        assert_eq!(system_monospace(None, &fonts), FontChoice::Default);
        assert_eq!(
            system_monospace(Some("PlemolJP Console NF"), &fonts),
            FontChoice::Default
        );
        assert_eq!(system_monospace(Some("Cica"), &[]), FontChoice::Default);
    }

    fn families() -> impl Strategy<Value = Vec<FontFamily>> {
        let family = prop_oneof![
            "[A-Za-z0-9][A-Za-z0-9 '-]{0,12}[A-Za-z0-9]".prop_map(FontFamily::Named),
            Just(FontFamily::Monospace),
        ];
        prop::collection::vec(family, 1..5)
    }

    proptest! {
        /// 書き出した形を読むと元に戻る
        #[test]
        fn display_round_trips(families in families()) {
            // `monospace` という名前のフォントは総称と区別できないので除く
            prop_assume!(families.iter().all(|f| match f {
                FontFamily::Named(name) => !name.eq_ignore_ascii_case("monospace")
                    && !name.eq_ignore_ascii_case("ui-monospace")
                    && !name.contains("  "),
                FontFamily::Monospace => true,
            }));
            let families = FontFamilies(families);
            prop_assert_eq!(FontFamilies::parse(&families.to_string()), Some(families));
        }

        /// 選ぶのは入っているフォントの名前か既定のフォント
        #[test]
        fn choice_is_installed_or_default(
            families in families(),
            fonts in prop::collection::vec("[A-Za-z]{1,6}", 0..5),
        ) {
            match FontFamilies(families).choose(&fonts) {
                FontChoice::Installed(name) => prop_assert!(fonts.iter().any(|f| f == name)),
                FontChoice::Default => {}
            }
        }
    }
}
