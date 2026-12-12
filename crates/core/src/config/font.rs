//! 本文のフォントの候補（`editor.font_family`）。
//!
//! VS Code の `editor.fontFamily` と同じく CSS の `font-family` の書き方で、カンマで区切って並べる
//! （`"'Fira Code', 'PlemolJP Console NF', monospace"`）。名前は引用符で囲んでも囲まなくてもよい。
//! 画面は、入っているフォントの名前と比べて最初に見つかったものを本文のフォントにし、そのあとに書いた
//! 入っているものを、本文のフォントにない字を借りる先にする（書いた順。[`FontFamilies::choose`]）。CSS と同じく、
//! 英字は 1 つめのフォント、日本語は 2 つめのフォント、と書き分けられる。
//! GPUI は見つからない名前のフォントで文字を並べようとすると落ちるので、入っていない名前は使わない。
//!
//! 書いていないときは、先に使うフォント（[`PREFERRED_MONO_FONTS`]。Zed の既定の本文のフォントと IBM Plex Mono）の
//! うち入っている最初のものを使う（[`preferred_mono_font`]。フォントは同梱しない）。どれも入っていないときと、
//! 候補の `monospace` は、OS が等幅に選ぶフォントを使う（macOS は SF Mono、Linux は fontconfig の `monospace`
//! （[`system_font`]）。引くのは Shell）。使えなければエディタコンポーネントの既定のフォント。
//! UI のフォントも、テーマが決めていなければ Linux では OS が UI 向きに選ぶもの（fontconfig の `sans-serif`）。
//!
//! 書いたどのフォントにもない字（DejaVu Sans Mono の日本語など）は、Linux では OS が言語ごとに等幅に選ぶフォント
//! （fontconfig の `monospace:lang=ja` など）から借りる（[`fallback_fonts`]。書いたものより後ろ）。
//! macOS は OS（Core Text）が、書いたものの後ろで借りる。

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

/// 候補から選んだ、本文のフォントと、それにない字を借りる先
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenFonts<'a> {
    /// 本文のフォント
    pub primary: FontChoice<'a>,
    /// 本文のフォントのあとに書いた候補のうち、入っているもの（書いた順。`monospace` は [`FontChoice::Default`]）。
    /// 本文のフォントにない字を、この順に借りる。本文のフォントと同じもの・重なりは、借りる先を並べるときに除く
    /// （[`fallback_fonts`]。`monospace` がどのフォントになるかは Shell が決めるため）
    pub fallbacks: Vec<FontChoice<'a>>,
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

    /// 入っているフォント（`installed`）から、本文のフォントと、それにない字を借りる先を選ぶ。
    ///
    /// 本文のフォントは、前から順に、入っている名前（大文字・小文字は区別しない）か `monospace` に当たったところで
    /// 決める。どれも入っていなければ既定の等幅フォント（借りる先もない）。借りる先は、そのあとに書いた候補の
    /// うち入っているもの（書いた順）
    #[must_use]
    pub fn choose<'a>(&self, installed: &'a [String]) -> ChosenFonts<'a> {
        let choice = |family: &FontFamily| match family {
            FontFamily::Monospace => Some(FontChoice::Default),
            FontFamily::Named(name) => installed_name(name, installed).map(FontChoice::Installed),
        };
        let mut rest = self.0.iter();
        let primary = rest
            .by_ref()
            .find_map(choice)
            .unwrap_or(FontChoice::Default);
        ChosenFonts {
            primary,
            fallbacks: rest.filter_map(choice).collect(),
        }
    }
}

/// 設定やテーマにフォントが書かれていないときのフォント。OS が選ぶフォント（`system`。Linux の fontconfig の
/// `monospace` や `sans-serif`）が入っていれば（`installed` にあれば）それ。引けなかった・入っていないなら、
/// コンポーネントの既定のフォント
#[must_use]
pub fn system_font<'a>(system: Option<&str>, installed: &'a [String]) -> FontChoice<'a> {
    system
        .and_then(|name| installed_name(name, installed))
        .map_or(FontChoice::Default, FontChoice::Installed)
}

/// 設定に本文のフォントが書かれていないとき、OS が等幅に選ぶフォントより先に使うフォント（この順に、入っている
/// 最初のもの）。Zed の既定の本文のフォント（Lilex。Zed の設定の `buffer_font_family` の既定 `.ZedMono` が指す）と、
/// その前の Zed の既定（Zed Plex Mono）の元の IBM Plex Mono
pub const PREFERRED_MONO_FONTS: [&str; 2] = ["Lilex", "IBM Plex Mono"];

/// 設定に本文のフォントが書かれていないときに先に使うフォント: [`PREFERRED_MONO_FONTS`] のうち、入っている
/// （`is_installed` が真の）最初のもの。どれも入っていなければ `None`（OS が等幅に選ぶフォントを使う）。
/// 入っているかは Shell が尋ねる（入っているフォントを全部調べると macOS では遅いので、名前ごとに尋ねる）
#[must_use]
pub fn preferred_mono_font(is_installed: impl Fn(&str) -> bool) -> Option<&'static str> {
    PREFERRED_MONO_FONTS
        .into_iter()
        .find(|name| is_installed(name))
}

/// 本文のフォントにない字を借りるフォントを、OS に尋ねる言語（この順に借りる）。
/// 日本語・中国語（簡体字）・韓国語。書き方は fontconfig の `lang` のもの
pub const FALLBACK_LANGS: [&str; 3] = ["ja", "zh-cn", "ko"];

/// 本文のフォントにない字を借りるフォント 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FallbackFont<'a> {
    /// フォントの名前（GPUI に渡す名前）
    pub family: &'a str,
    /// どこから来たか
    pub source: FallbackSource<'a>,
}

/// 借りるフォントの出どころ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackSource<'a> {
    /// 設定の `font_family` で、本文のフォントのあとに書いたもの
    Written,
    /// OS がこの言語（`ja` など）の字に選んだもの（同じフォントを選んだ言語が複数あれば、最初のもの）
    System(&'a str),
}

/// 本文のフォント（`primary`）にない字を借りるフォントを、借りる順に並べる。
///
/// 先に `written`（設定の `font_family` で本文のフォントのあとに書いたもの。[`ChosenFonts::fallbacks`] を Shell が
/// 名前にしたもので、入っているものか既定の等幅フォント）を書いた順に、続けて `system`（OS が言語ごとに等幅に
/// 選ぶフォント。言語と名前。Linux は fontconfig の `monospace:lang=ja` など。引けなかった言語は `None`）を
/// その順に並べる。`system` のうち入っていない（GPUI が知らない）ものは除き、名前は入っているフォントの書き方にする。
/// どちらも、本文のフォントと同じもの・前に出たものは除く（大文字・小文字は区別しない）
#[must_use]
pub fn fallback_fonts<'a>(
    written: &[&'a str],
    system: &[(&'a str, Option<&str>)],
    primary: &str,
    installed: &'a [String],
) -> Vec<FallbackFont<'a>> {
    let written = written.iter().map(|&family| FallbackFont {
        family,
        source: FallbackSource::Written,
    });
    let system = system.iter().filter_map(|&(lang, name)| {
        let family = installed_name(name?, installed)?;
        Some(FallbackFont {
            family,
            source: FallbackSource::System(lang),
        })
    });
    let mut fonts: Vec<FallbackFont<'a>> = Vec::new();
    for font in written.chain(system) {
        let seen = |family: &str| family.eq_ignore_ascii_case(font.family);
        if seen(primary) || fonts.iter().any(|other| seen(other.family)) {
            continue;
        }
        fonts.push(font);
    }
    fonts
}

/// ログに書く形（`Cica (font_family)`・`PlemolJP Console NF (ja)`）
impl fmt::Display for FallbackFont<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.source {
            FallbackSource::Written => write!(f, "{} (font_family)", self.family),
            FallbackSource::System(lang) => write!(f, "{} ({lang})", self.family),
        }
    }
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

    fn preferred_among(names: &[&str]) -> Option<&'static str> {
        let installed = installed(names);
        preferred_mono_font(|name| installed.iter().any(|installed| installed == name))
    }

    /// 設定にフォントがないときは、Zed の既定の本文のフォント（Lilex）を、IBM Plex Mono より先に使う
    #[test]
    fn lilex_comes_before_ibm_plex_mono() {
        assert_eq!(
            preferred_among(&["Menlo", "IBM Plex Mono", "Lilex"]),
            Some("Lilex")
        );
    }

    #[test]
    fn ibm_plex_mono_is_used_without_lilex() {
        assert_eq!(
            preferred_among(&["DejaVu Sans Mono", "IBM Plex Mono"]),
            Some("IBM Plex Mono")
        );
    }

    /// どちらも入っていなければ、OS が等幅に選ぶフォントに任せる
    #[test]
    fn neither_installed_leaves_it_to_the_os() {
        assert_eq!(preferred_among(&["DejaVu Sans Mono", "Menlo"]), None);
        assert_eq!(preferred_among(&[]), None);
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

    fn primary<'a>(families: &FontFamilies, fonts: &'a [String]) -> FontChoice<'a> {
        families.choose(fonts).primary
    }

    #[test]
    fn chooses_the_first_installed_family() {
        let families = FontFamilies::parse("'PlemolJP Console NF', 'Cica', 'Menlo', monospace");
        let families = families.unwrap();
        let fonts = installed(&["Menlo", "Cica"]);
        assert_eq!(primary(&families, &fonts), FontChoice::Installed("Cica"));
        let fonts = installed(&["Menlo"]);
        assert_eq!(primary(&families, &fonts), FontChoice::Installed("Menlo"));
        assert_eq!(primary(&families, &[]), FontChoice::Default);
    }

    #[test]
    fn names_match_ignoring_case_and_use_the_installed_spelling() {
        let families = FontFamilies::parse("menlo").unwrap();
        let fonts = installed(&["Menlo"]);
        assert_eq!(primary(&families, &fonts), FontChoice::Installed("Menlo"));
    }

    #[test]
    fn monospace_stops_the_search_at_the_default_font() {
        let families = FontFamilies::parse("Nope, monospace, Menlo").unwrap();
        let fonts = installed(&["Menlo"]);
        assert_eq!(primary(&families, &fonts), FontChoice::Default);
    }

    /// 本文のフォントのあとに書いた候補のうち入っているものが、書いた順に借りる先になる（本文のフォントより前の
    /// 入っていない名前と、あとの入っていない名前は飛ばす。`monospace` は既定の等幅フォント）
    #[test]
    fn the_families_after_the_chosen_one_are_fallbacks_in_written_order() {
        let families = FontFamilies::parse(
            "Nope, 'Fira Code', Missing, 'PlemolJP Console NF', monospace, cica",
        )
        .unwrap();
        let fonts = installed(&["Cica", "Fira Code", "PlemolJP Console NF"]);
        assert_eq!(
            families.choose(&fonts),
            ChosenFonts {
                primary: FontChoice::Installed("Fira Code"),
                fallbacks: vec![
                    FontChoice::Installed("PlemolJP Console NF"),
                    FontChoice::Default,
                    FontChoice::Installed("Cica"),
                ],
            }
        );
    }

    /// 1 つだけ書いたとき・どれも入っていないときは、借りる先はない（OS が借りる先だけ）
    #[test]
    fn a_single_or_missing_family_has_no_written_fallbacks() {
        let fonts = installed(&["Cica"]);
        let only = FontFamilies::parse("Cica").unwrap();
        assert_eq!(only.choose(&fonts).fallbacks, []);
        let missing = FontFamilies::parse("Nope, Missing").unwrap();
        assert_eq!(
            missing.choose(&fonts),
            ChosenFonts {
                primary: FontChoice::Default,
                fallbacks: Vec::new(),
            }
        );
    }

    /// 書いていないときは、OS が等幅に選ぶフォントが入っていればそれ（入っているフォントの書き方で）
    #[test]
    fn unset_uses_the_system_font_when_installed() {
        let fonts = installed(&["DejaVu Sans Mono", "PlemolJP Console NF"]);
        assert_eq!(
            system_font(Some("PlemolJP Console NF"), &fonts),
            FontChoice::Installed("PlemolJP Console NF")
        );
        assert_eq!(
            system_font(Some("dejavu sans mono"), &fonts),
            FontChoice::Installed("DejaVu Sans Mono")
        );
    }

    /// 引けなかった・入っていない（画面が知らない名前）なら、エディタの既定の等幅フォント
    #[test]
    fn unset_falls_back_to_the_default_font() {
        let fonts = installed(&["DejaVu Sans Mono"]);
        assert_eq!(system_font(None, &fonts), FontChoice::Default);
        assert_eq!(
            system_font(Some("PlemolJP Console NF"), &fonts),
            FontChoice::Default
        );
        assert_eq!(system_font(Some("Cica"), &[]), FontChoice::Default);
    }

    fn fallback(family: &'static str, lang: &'static str) -> FallbackFont<'static> {
        FallbackFont {
            family,
            source: FallbackSource::System(lang),
        }
    }

    fn written(family: &'static str) -> FallbackFont<'static> {
        FallbackFont {
            family,
            source: FallbackSource::Written,
        }
    }

    /// 借りるフォントは言語の順に並び、同じフォントは最初の言語の 1 つだけ。名前は入っているフォントの書き方
    #[test]
    fn fallbacks_keep_the_language_order_without_repeats() {
        let fonts = installed(&[
            "DejaVu Sans Mono",
            "Noto Sans Mono CJK KR",
            "PlemolJP Console NF",
        ]);
        let system = [
            ("ja", Some("PlemolJP Console NF")),
            ("zh-cn", Some("plemoljp console nf")),
            ("ko", Some("Noto Sans Mono CJK KR")),
        ];
        assert_eq!(
            fallback_fonts(&[], &system, "DejaVu Sans Mono", &fonts),
            [
                fallback("PlemolJP Console NF", "ja"),
                fallback("Noto Sans Mono CJK KR", "ko"),
            ]
        );
    }

    /// 本文のフォントと同じもの・入っていない（GPUI が知らない）もの・引けなかった言語は借りない
    #[test]
    fn fallbacks_skip_the_body_font_and_unknown_fonts() {
        let fonts = installed(&["PlemolJP Console NF", "Noto Sans Mono CJK SC"]);
        let system = [
            ("ja", Some("PlemolJP Console NF")),
            ("zh-cn", None),
            ("ko", Some("Not Installed")),
        ];
        assert_eq!(
            fallback_fonts(&[], &system, "plemoljp console nf", &fonts),
            []
        );
        let system = [
            ("ja", Some("BIZ UDGothic")),
            ("zh-cn", Some("Noto Sans Mono CJK SC")),
        ];
        assert_eq!(
            fallback_fonts(&[], &system, "PlemolJP Console NF", &fonts),
            [fallback("Noto Sans Mono CJK SC", "zh-cn")]
        );
        assert_eq!(fallback_fonts(&[], &[], "PlemolJP Console NF", &fonts), []);
    }

    /// 設定に書いた借り先が先（書いた順）で、OS が選ぶ借り先はそのあと。書いたものと同じ OS の借り先は
    /// 重ねない。書いたものは Shell が名前にしたもの（入っているフォントか既定の等幅フォント）なので、そのまま使う
    #[test]
    fn written_fallbacks_come_before_the_system_ones() {
        let fonts = installed(&["Fira Code", "PlemolJP Console NF", "Noto Sans Mono CJK KR"]);
        let system = [
            ("ja", Some("plemoljp console nf")),
            ("zh-cn", Some("Noto Sans Mono CJK KR")),
            ("ko", Some("Noto Sans Mono CJK KR")),
        ];
        assert_eq!(
            fallback_fonts(
                &["PlemolJP Console NF", ".SF NS Mono"],
                &system,
                "Fira Code",
                &fonts
            ),
            [
                written("PlemolJP Console NF"),
                written(".SF NS Mono"),
                fallback("Noto Sans Mono CJK KR", "zh-cn"),
            ]
        );
    }

    /// 書いた借り先でも、本文のフォントと同じもの・前に書いたものと同じものは除く（`monospace` が本文のフォントと
    /// 同じフォントになったときなど）
    #[test]
    fn written_fallbacks_skip_the_body_font_and_repeats() {
        let fonts = installed(&["Cica", "Menlo"]);
        assert_eq!(
            fallback_fonts(&["cica", "Menlo", "MENLO"], &[], "Cica", &fonts),
            [written("Menlo")]
        );
    }

    #[test]
    fn fallback_fonts_are_logged_with_where_they_come_from() {
        assert_eq!(
            fallback("PlemolJP Console NF", "ja").to_string(),
            "PlemolJP Console NF (ja)"
        );
        assert_eq!(written("Cica").to_string(), "Cica (font_family)");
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

        /// 選ぶのは入っているフォントの名前か既定のフォント。借りる先も同じで、数は本文のフォントのあとの候補まで
        #[test]
        fn choice_is_installed_or_default(
            families in families(),
            fonts in prop::collection::vec("[A-Za-z]{1,6}", 0..5),
        ) {
            let families = FontFamilies(families);
            let chosen = families.choose(&fonts);
            prop_assert!(chosen.fallbacks.len() < families.families().len());
            for choice in std::iter::once(chosen.primary).chain(chosen.fallbacks) {
                match choice {
                    FontChoice::Installed(name) => prop_assert!(fonts.iter().any(|f| f == name)),
                    FontChoice::Default => {}
                }
            }
        }

        /// 借りるフォントは本文のフォントとも互いとも違う。書いたものが書いた順に先に並び、OS が選ぶものは
        /// 入っているもので、OS が選んだ順にそのあとに並ぶ
        #[test]
        fn fallbacks_are_distinct_and_ordered(
            written in prop::collection::vec("[A-Ca-c]{1,2}", 0..4),
            system in prop::collection::vec(prop::option::of("[A-Ca-c]{1,2}"), 0..5),
            primary in "[A-Ca-c]{1,2}",
            fonts in prop::collection::vec("[A-C]{1,2}", 0..6),
        ) {
            let written: Vec<&str> = written.iter().map(String::as_str).collect();
            let system: Vec<(&str, Option<&str>)> =
                system.iter().map(|name| ("ja", name.as_deref())).collect();
            let chosen = fallback_fonts(&written, &system, &primary, &fonts);
            let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
            let (mut last_written, mut last_system) = (None, None);
            for (i, font) in chosen.iter().enumerate() {
                prop_assert!(!same(font.family, &primary));
                prop_assert!(chosen[..i].iter().all(|other| !same(other.family, font.family)));
                match font.source {
                    FallbackSource::Written => {
                        prop_assert!(last_system.is_none(), "書いたものは OS の借り先より前");
                        // 書いた中で、このフォントが最初に出た位置は、前のものより後ろ
                        let first = written.iter().position(|name| same(name, font.family));
                        prop_assert!(first > last_written);
                        last_written = first;
                    }
                    FallbackSource::System(_) => {
                        prop_assert!(fonts.iter().any(|f| f == font.family));
                        let first = system.iter().position(|(_, name)| {
                            name.is_some_and(|name| same(name, font.family))
                        });
                        prop_assert!(first > last_system);
                        last_system = first;
                    }
                }
            }
            // 書いたもので本文のフォントと違うものは、どれも借りる先に入る（入っているかは見ない）
            for name in &written {
                prop_assert!(same(name, &primary) || chosen.iter().any(|font| same(font.family, name)));
            }
        }
    }
}
