//! 言語の一覧（組み込み + 設定フォルダの `syntax/*.toml`）。
//!
//! 一覧はプロセスに 1 つ。どのファイルにどの言語を当てるかの判定・言語のメニュー・ハイライトの差し込み口が
//! 同じ一覧を見るよう、引数で持ち回らずにここに置く。Core は一覧を持たず、判定した結果（`Language`）だけを
//! 引数で受け取る。
//!
//! 起動のとき・設定を読み直すときに、I/O ワーカーが読んで作った一覧に入れ替える（[`install`]）。作り直しても、開いているタブが持つ `Language` はそのまま使える
//! （定義への参照を自分で持っている）。

use std::path::Path;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use zz_core::app::document::LanguageChoice;
use zz_core::syntax::{Language, Languages};

use crate::i18n::t;

/// 今の一覧。[`install`] を呼ぶまでは組み込みの言語だけ
static CURRENT: LazyLock<RwLock<Arc<Languages>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Languages::builtin())));

/// 今の言語の一覧（写すのは安い）
pub fn current() -> Arc<Languages> {
    // 書く側は一覧を丸ごと入れ替えるだけなので、途中で止まっても中身は壊れない。毒されていてもそのまま読む
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// 一覧を入れ替える（I/O ワーカーが読んだ定義の一覧。組み込みの言語に、利用者の定義を足したもの）。
///
/// 開いているタブが持つ `Language` はそのまま使える（定義への参照を自分で持っている）
pub fn install(languages: Languages) {
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(languages);
}

/// パスと中身から言語を決める（パスから決まらなければ、中身の 1 行目から）。相対パスは絶対パスにしてから当てる
/// （[`crate::paths::for_detection`]）
pub fn detect(path: &Path, text: &str) -> Language {
    current().detect(&detection_text(path), text)
}

/// パスだけから言語を決める。相対パスは絶対パスにしてから当てる
pub fn detect_path(path: &Path) -> Language {
    current().detect_path(&detection_text(path))
}

/// 言語を決めるのに当てるパスの字。絶対パスにできなければ、渡されたまま
fn detection_text(path: &Path) -> String {
    crate::paths::for_detection(path).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// メニューとステータスバーに出す名前（プレーンテキストだけ、今の言語に訳す。ほかは固有の名前）
pub fn label(choice: &LanguageChoice) -> String {
    if choice.language().is_plain() {
        t(zz_core::syntax::PLAIN_NAME).to_string()
    } else {
        choice.label()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_text_label_is_translated() {
        let languages = Languages::builtin();
        let csv = languages.by_name("CSV").unwrap();
        assert_eq!(label(&LanguageChoice::of(&csv, false)), "CSV (Text View)");
        let plain = label(&LanguageChoice::of(&languages.plain(), false));
        assert_eq!(plain, t(zz_core::syntax::PLAIN_NAME));
    }
}
