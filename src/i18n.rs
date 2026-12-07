//! 画面に出す言葉を、今の言語（設定の `[ui] language`）で作る。
//!
//! コードには英語の文を書き、日本語は `zz_core::i18n` の対訳表から引く。
//!
//! ```ignore
//! t("Save As…")                               // 決まった文
//! tf!("Cannot open {}: {}", path, error)      // 値を差し込む文
//! render(&message)                            // Core が返した Message
//! ```
//!
//! 今の言語はプロセスに 1 つ（設定を読んだときに入れる）。画面のどこからでも同じ言語で引けるよう、
//! 引数で持ち回らずにここに置く。

use std::sync::atomic::{AtomicU8, Ordering};

use zz_core::i18n::{Message, UiLanguage, translate};

/// 今の言語（[`UiLanguage`] を数にしたもの）
static LANGUAGE: AtomicU8 = AtomicU8::new(0);

const fn code(language: UiLanguage) -> u8 {
    match language {
        UiLanguage::En => 0,
        UiLanguage::Ja => 1,
    }
}

/// 言語を切り替える（設定を読んだとき）
pub fn set_language(language: UiLanguage) {
    LANGUAGE.store(code(language), Ordering::Relaxed);
}

/// 今の言語
pub fn language() -> UiLanguage {
    if LANGUAGE.load(Ordering::Relaxed) == code(UiLanguage::Ja) {
        UiLanguage::Ja
    } else {
        UiLanguage::En
    }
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
