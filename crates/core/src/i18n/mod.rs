//! 画面に出す文（メニュー・パレット・知らせ）。画面の言葉は英語だけ。
//!
//! - 決まった文: コードに英語の文字列をそのまま書く。
//! - 値を差し込む文: [`Message`]（`{}` を順に置き換える。Core は文字列でなく `Message` をデータとして返し、
//!   Shell が見せるときに文にする）
//!
//! コメントと doc コメントは対象外（日本語のまま）。

use crate::user_text::UserText;

/// 値を差し込む文（英語のひな形と、`{}` に順に入れる値）。
///
/// Core のエラーや知らせは、文字列ではなくこの形で返す（effects as data と同じく、文面を作るのを最後まで遅らせる）。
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

    /// 英語のひな形
    #[must_use]
    pub const fn template(&self) -> &'static str {
        self.template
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

/// 見せる文（ひな形に値を差し込んだもの）
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&fill(self.template, &self.args))
    }
}

impl From<&'static str> for Message {
    fn from(template: &'static str) -> Self {
        Self::new(template)
    }
}

/// ひな形の `{}` を、値で順に置き換える。
///
/// `{0}` `{1}` のように番号でも指せる。値が足りない `{}` はそのまま残し、余った値は捨てる（total function。
/// 食い違いはテストで見つける）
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

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn fills_placeholders_in_order_or_by_index() {
        let args = ["a.txt".to_string(), "denied".to_string()];
        assert_eq!(
            fill("Cannot open {}: {}", &args),
            "Cannot open a.txt: denied"
        );
        assert_eq!(fill("{1}: {0}", &args), "denied: a.txt");
        // 足りない値・番号でないものはそのまま、余った値は捨てる
        assert_eq!(fill("{} {} {}", &args), "a.txt denied {}");
        assert_eq!(fill("{name} {", &args), "{name} {");
        assert_eq!(fill("plain", &args), "plain");
    }

    #[test]
    fn message_fills_the_template() {
        let message = crate::message!("Line {} of {}", 3, 10);
        assert_eq!(message.to_string(), "Line 3 of 10");
        assert_eq!(message.template(), "Line {} of {}");
        assert_eq!(Message::from("Save").to_string(), "Save");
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
