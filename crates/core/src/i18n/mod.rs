//! 画面に出す言葉（メニュー・パレット・知らせ）の言語。
//!
//! **英語が主で、日本語は従。** コードには英語の文をそのまま書く（`t("Save As…")`）。
//! 画面で見た言葉でそのまま grep でき、訳がなくても英語で動く。日本語は、英語の文をキーにした対訳表
//! （`ja`）から引く（gettext と同じ考え方）。
//!
//! - 決まった文: [`translate`]（Shell では `t("…")`）
//! - 値を差し込む文: [`Message`]（`{}` を順に置き換える。Core は言語を知らずに `Message` をデータとして返し、
//!   Shell が今の言語で文にする）
//!
//! 対訳表と、コードに書かれた文が食い違っていないか（訳し忘れ・使われなくなった訳）は、
//! テスト（`catalog_tests`）がソースを読んで確かめる。
//!
//! コメントと doc コメントは対象外（日本語のまま）。

mod ja;

#[cfg(test)]
mod catalog_tests;

use crate::user_text::UserText;

/// 画面に出す言葉の言語
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiLanguage {
    /// 英語（既定）
    #[default]
    En,
    /// 日本語
    Ja,
}

/// 英語の文を、その言語の文にする。対訳がなければ英語のまま返す（total function）
#[must_use]
pub fn translate(language: UiLanguage, english: &'static str) -> &'static str {
    match language {
        UiLanguage::En => english,
        UiLanguage::Ja => ja::lookup(english).unwrap_or(english),
    }
}

/// 値を差し込む文（英語のひな形と、`{}` に順に入れる値）。
///
/// Core のエラーや知らせは、文字列ではなくこの形で返す。どの言語で見せるかは Shell が決める
/// （effects as data と同じく、文面を作るのを最後まで遅らせる）。
///
/// 値にはパス・検索語・ファイルの中身のような利用者の文字が入るので、`Debug` は値を利用者の文字として伏せる
/// （[`crate::user_text::UserText`] と同じ。ひな形はコードに書いた決まった文なので、そのまま出す）
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Message {
    template: &'static str,
    args: Vec<String>,
}

impl Message {
    /// 値を差し込まない文
    #[must_use]
    pub const fn new(template: &'static str) -> Self {
        Self {
            template,
            args: Vec::new(),
        }
    }

    /// `{}` に順に入れる値を付ける
    #[must_use]
    pub fn with(template: &'static str, args: Vec<String>) -> Self {
        Self { template, args }
    }

    /// 英語のひな形（対訳表のキー）
    #[must_use]
    pub const fn template(&self) -> &'static str {
        self.template
    }

    /// その言語の文にする
    #[must_use]
    pub fn render(&self, language: UiLanguage) -> String {
        fill(translate(language, self.template), &self.args)
    }
}

/// `derive(Debug)` と同じ形で、値だけを [`UserText`] として出す（伏せていれば `<5 bytes>`、見せていれば `"a.txt"`）
impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let args: Vec<UserText<&str>> = self
            .args
            .iter()
            .map(|arg| UserText::new(arg.as_str()))
            .collect();
        f.debug_struct("Message")
            .field("template", &self.template)
            .field("args", &args)
            .finish()
    }
}

/// 英語の文
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render(UiLanguage::En))
    }
}

impl From<&'static str> for Message {
    fn from(template: &'static str) -> Self {
        Self::new(template)
    }
}

/// ひな形の `{}` を、値で順に置き換える。
///
/// 訳では語順が変わるので、`{0}` `{1}` のように番号でも指せる。値が足りない `{}` はそのまま残し、
/// 余った値は捨てる（total function。食い違いはテストで見つける）
#[must_use]
pub fn fill(template: &str, args: &[String]) -> String {
    let mut text = String::with_capacity(template.len());
    let mut next = 0;
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        text.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            text.push_str(&rest[open..]);
            return text;
        };
        let inside = &after[..close];
        let index = if inside.is_empty() {
            next += 1;
            Some(next - 1)
        } else {
            inside.parse::<usize>().ok()
        };
        match index.and_then(|index| args.get(index)) {
            Some(arg) => text.push_str(arg),
            // 値がない・番号でない `{…}` はそのまま残す
            None => text.push_str(&rest[open..open + close + 2]),
        }
        rest = &after[close + 1..];
    }
    text.push_str(rest);
    text
}

/// 値を差し込む文を作る: `message!("Cannot open {}: {}", path.display(), error)`
#[macro_export]
macro_rules! message {
    ($template:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::Message::with($template, vec![$($arg.to_string()),*])
    };
}

/// あとで Shell が訳して見せる、決まった文の目印: `text!("Plain Text")`。
///
/// 中身はそのままの `&'static str`。一覧の定数など、その場では言語が分からないところに書く
/// （目印があると、対訳表のテストが訳し忘れを見つけられる）
#[macro_export]
macro_rules! text {
    ($text:literal) => {
        $text
    };
}

/// ひな形の中の差し込み口（`{}` と `{番号}`）の数え方。対訳表のテストで、英語と訳が同じ値を使うかを比べる
#[cfg(test)]
pub(crate) fn placeholders(template: &str) -> Vec<usize> {
    let mut indexes = Vec::new();
    let mut next = 0;
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let inside = &after[..close];
        if inside.is_empty() {
            indexes.push(next);
            next += 1;
        } else if let Ok(index) = inside.parse::<usize>() {
            indexes.push(index);
        }
        rest = &after[close + 1..];
    }
    indexes.sort_unstable();
    indexes
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn english_is_returned_as_is() {
        assert_eq!(translate(UiLanguage::En, "Save"), "Save");
        assert_eq!(
            translate(UiLanguage::Ja, "no such message"),
            "no such message"
        );
    }

    #[test]
    fn japanese_is_looked_up_in_the_table() {
        assert_eq!(translate(UiLanguage::Ja, "{} rows"), "{} 行");
        assert_eq!(crate::message!("{} rows", 3).render(UiLanguage::Ja), "3 行");
    }

    #[test]
    fn fills_placeholders_in_order_or_by_index() {
        let args = ["a.txt".to_string(), "denied".to_string()];
        assert_eq!(
            fill("Cannot open {}: {}", &args),
            "Cannot open a.txt: denied"
        );
        assert_eq!(
            fill("{1}: {0} を開けません", &args),
            "denied: a.txt を開けません"
        );
        // 足りない値・番号でないものはそのまま、余った値は捨てる
        assert_eq!(fill("{} {} {}", &args), "a.txt denied {}");
        assert_eq!(fill("{name} {", &args), "{name} {");
        assert_eq!(fill("plain", &args), "plain");
    }

    #[test]
    fn message_renders_in_english_by_default() {
        let message = crate::message!("Line {} of {}", 3, 10);
        assert_eq!(message.to_string(), "Line 3 of 10");
        assert_eq!(message.template(), "Line {} of {}");
        assert_eq!(Message::from("Save").render(UiLanguage::En), "Save");
    }

    /// `Debug` は `derive` と同じ形（テストのビルドは利用者の文字を見せる）。値は利用者の文字として出すので、
    /// 伏せているときは長さだけになる（伏せた形は `user_text` のテストが確かめる）
    #[test]
    fn message_debug_reads_as_derived_and_shows_the_values_as_user_text() {
        let message = crate::message!("Saved {}", "/home/someone/a.txt");
        assert_eq!(
            format!("{message:?}"),
            r#"Message { template: "Saved {}", args: ["/home/someone/a.txt"] }"#
        );
        let args = [UserText::new("/home/someone/a.txt")];
        assert_eq!(
            format!("{message:?}"),
            format!(r#"Message {{ template: "Saved {{}}", args: {args:?} }}"#)
        );
    }

    proptest! {
        /// 差し込み口のない文は変わらない
        #[test]
        fn text_without_braces_is_unchanged(text in "[^{}]{0,40}", args in proptest::collection::vec(".{0,5}", 0..3)) {
            prop_assert_eq!(fill(&text, &args), text);
        }

        /// 差し込んだ値はもう一度解釈しない（値の中の `{}` はそのまま出る）
        #[test]
        fn arguments_are_not_reinterpreted(arg in "[a-z{}0-9]{0,10}") {
            prop_assert_eq!(fill("<{}>", std::slice::from_ref(&arg)), format!("<{arg}>"));
        }
    }
}
