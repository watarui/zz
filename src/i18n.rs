//! 画面に出す言葉を、今の言語で作る。今の言語はいつも英語。
//!
//! コードには英語の文を書き、日本語は `zz_core::i18n` の対訳表から引く。
//!
//! ```ignore
//! t("Save As…")                               // 決まった文
//! tf!("Cannot open {}: {}", path, error)      // 値を差し込む文
//! render(&message)                            // Core が返した Message
//! ```

use zz_core::i18n::{Message, UiLanguage, translate};

/// 今の言語（いつも英語）
pub const fn language() -> UiLanguage {
    UiLanguage::En
}

/// 英語の文を、今の言語の文にする
pub fn t(english: &'static str) -> &'static str {
    translate(language(), english)
}

/// Core が返した文を、今の言語の文にする
pub fn render(message: &Message) -> String {
    message.render(language())
}

/// 値を差し込む文を、今の言語で作る: `tf!("Cannot open {}: {}", path, error)`
macro_rules! tf {
    ($template:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::render(&zz_core::message!($template $(, $arg)*))
    };
}
pub(crate) use tf;
