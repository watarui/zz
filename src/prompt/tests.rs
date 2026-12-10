//! 確かめの問いのテスト: 上流に渡すボタンの役割（言語によらない）。

use gpui_kit::PromptButton;
use zz_core::i18n::UiLanguage;
use zz_core::prompt::Choices;

use super::buttons;

/// 日本語でも、取り消しのボタンは上流の取り消しのボタンになる（macOS の Escape が効く）。肯定のボタンは、
/// ふつうなら `Ok`、失う側なら `Other`
#[test]
fn buttons_keep_their_roles_in_japanese() {
    assert_eq!(
        buttons(&Choices::lose_or_cancel("Close"), UiLanguage::Ja),
        [
            PromptButton::new("閉じる"),
            PromptButton::cancel("キャンセル")
        ]
    );
    assert_eq!(
        buttons(&Choices::affirm_or_cancel("Open"), UiLanguage::Ja),
        [PromptButton::ok("開く"), PromptButton::cancel("キャンセル")]
    );
    let japanese = buttons(&Choices::lose_or_cancel("Close"), UiLanguage::Ja);
    assert!(japanese[1].is_cancel(), "{japanese:?}");
}

/// 英語のラベルは訳さずに渡す（画面を出さないテストは、ボタンを英語のラベルで押す）
#[test]
fn buttons_keep_english_labels_in_english() {
    let english = buttons(&Choices::affirm_or_cancel("Save Anyway"), UiLanguage::En);
    let labels: Vec<&str> = english
        .iter()
        .map(|button| button.label().as_ref())
        .collect();
    assert_eq!(labels, ["Save Anyway", "Cancel"]);
}
