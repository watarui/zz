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
#[cfg(test)]
use zz_core::syntax::LanguageDefinition;
use zz_core::syntax::{Language, Languages};

use crate::i18n::t;
use crate::paths::RealPath;

/// 今の一覧。[`install`] を呼ぶまでは組み込みの言語だけ（テストでは、いつもある機微な定義も足す:
/// `test_support::always_sensitive_definition`）
static CURRENT: LazyLock<RwLock<Arc<Languages>>> = LazyLock::new(|| {
    #[cfg(not(test))]
    let languages = Languages::builtin();
    #[cfg(test)]
    let languages = {
        let mut languages = Languages::builtin();
        languages.add(crate::test_support::always_sensitive_definition());
        languages
    };
    RwLock::new(Arc::new(languages))
});

/// 今の言語の一覧（写すのは安い）
pub fn current() -> Arc<Languages> {
    // 書く側は一覧を丸ごと入れ替えるだけなので、途中で止まっても中身は壊れない。毒されていてもそのまま読む
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// 今の一覧を入れ替える。ログにも渡す（パスが機微な言語の定義に当たるファイルの名前を伏せる。ログはこの
/// モジュールより下の層なので、一覧を自分で引かない）
fn replace(languages: Languages) {
    let languages = Arc::new(languages);
    crate::logger::use_languages(languages.clone());
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = languages;
}

/// 一覧を入れ替える（I/O ワーカーが読んだ定義の一覧。組み込みの言語に、利用者の定義を足したもの）。
///
/// 開いているタブが持つ `Language` はそのまま使える（定義への参照を自分で持っている）。テストでは、覚えさせた定義
/// （`keep_for_tests`）も足し直す
pub fn install(languages: Languages) {
    #[cfg(test)]
    let mut languages = languages;
    #[cfg(test)]
    let _kept = add_kept_for_tests(&mut languages);
    replace(languages);
}

/// テストが覚えさせた定義（[`keep_for_tests`]）
#[cfg(test)]
static KEPT_FOR_TESTS: std::sync::Mutex<Vec<LanguageDefinition>> =
    std::sync::Mutex::new(Vec::new());

/// 定義を今の一覧に足し、このあと一覧を入れ替えても（[`install`]）足し直す。
///
/// 一覧はプロセスに 1 つで、並べて動くほかのテストが組み込みの一覧に戻すので、ファイルを開くときの判定に作り話の
/// 言語を当てたいテストはこれを使う（名前と拡張子がほかに当たらない作り話の定義だけを渡す）
#[cfg(test)]
pub fn keep_for_tests(definition: LanguageDefinition) {
    let mut kept = KEPT_FOR_TESTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    kept.retain(|known| known.name() != definition.name());
    kept.push(definition);
    // 覚えた定義を足すのと一覧を入れ替えるのを、ほかのテストの入れ替えと重ねない（覚えている間に入れ替える）
    let mut languages = (*current()).clone();
    for definition in kept.iter() {
        languages.add(definition.clone());
    }
    replace(languages);
}

/// 覚えた定義を `languages` に足す。返すものを持っている間は、ほかのテストが覚えさせられない（一覧を入れ替え
/// 終えるまで持つ）
#[cfg(test)]
fn add_kept_for_tests(
    languages: &mut Languages,
) -> std::sync::MutexGuard<'static, Vec<LanguageDefinition>> {
    let kept = KEPT_FOR_TESTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    languages.add(crate::test_support::always_sensitive_definition());
    for definition in kept.iter() {
        languages.add(definition.clone());
    }
    kept
}

/// パスと中身から言語を決める（パスから決まらなければ、中身の 1 行目から）。相対パスは絶対パスにしてから当てる
/// （[`crate::paths::for_detection`]）。機微でない言語になれば、解いたパスの表の解いたパス（シンボリックリンクを
/// 解いたパス）でも当て、機微な言語に当たればそちらにする（[`crate::paths::real_path`]。ファイルを開く・読み直す
/// とき、設定を読み直して開いているタブを引き直すときに呼ぶ）。ファイルシステムには触らない。まだ解いていない
/// パス（表にない）は、字面だけで決める（開く・読み直すファイルは、読む仕事が解いて表に入れてある）
pub fn detect(path: &Path, text: &str) -> Language {
    with_real_path(&current(), path, |languages, path| {
        languages.detect(path, text)
    })
}

/// パスだけから言語を決め、機微でない言語になれば、解いたパスの表の解いたパスでも当てる（[`detect`] と同じ
/// 当て方）。中身を読んでいないときに呼ぶ: 保存するとき（機微なファイルを指すリンクへ保存したタブも機微にし、
/// 書く前にログを切り替える）と、セッションから戻したタブ・定義を読み直したタブの引き直し
pub fn detect_path_with_real_path(path: &Path) -> Language {
    detect_path_with_real_path_in(&current(), path)
}

/// [`detect_path_with_real_path`] と同じ当て方で、渡された言語の一覧から決める（定義を読み直して、新しい一覧で
/// まだ画面を作っていないタブを引き直すとき。名前の引き直しと機微の判定が、同じ一覧を見る）
pub fn detect_path_with_real_path_in(languages: &Languages, path: &Path) -> Language {
    with_real_path(languages, path, Languages::detect_path)
}

/// `detect` で言語を決め、機微でなければ、解いたパスの表の解いたパスでも決めて、機微ならそちらにする
/// （機微な定義がなければ表を引かない。まだ解いていない・解けなかったパスは字面のまま。[`crate::paths::real_path`]）
fn with_real_path(
    languages: &Languages,
    path: &Path,
    detect: impl Fn(&Languages, &str) -> Language,
) -> Language {
    let found = detect(languages, &detection_text(path));
    if found.is_sensitive() || !crate::paths::has_sensitive(languages) {
        return found;
    }
    match crate::paths::real_path(path) {
        RealPath::Resolved(real) => Some(detect(languages, &real.to_string_lossy()))
            .filter(Language::is_sensitive)
            .unwrap_or(found),
        RealPath::Unresolvable | RealPath::Unknown => found,
    }
}

/// パスだけから言語を決める（字面だけ。解いたパスの表も引かない）。相対パスは絶対パスにしてから当てる。
/// パレットの候補のように、たくさんのパスを一度に引く所で使う
pub fn detect_path(path: &Path) -> Language {
    current().detect_path(&detection_text(path))
}

/// 言語を決めるのに当てるパスの字。絶対パスにできなければ、渡されたまま（言語を決めるだけ。機微かの判定は、
/// 分からなければ機微に倒す [`crate::paths::matches_sensitive`] で）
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

    /// 開くときの言語（[`detect`]）は、解いたパスの表の解いたパス（リンクの先）が機微な定義に当たれば機微な言語に
    /// する。字面だけの引き直し（[`detect_path`]）は表を引かない。まだ解いていないパス・解けなかったパスは字面のまま。
    /// 定義の拡張子は、ほかのテストに当たらないもの
    #[test]
    fn opening_a_link_to_a_sensitive_file_detects_the_sensitive_language() {
        keep_for_tests(
            LanguageDefinition::parse(
                "name = \"Sample Linked\"\nextensions = [\"zzlinked\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        let link = Path::new("/w/link.txt");
        crate::paths::remember_real_path(link, Some(std::path::PathBuf::from("/w/real.zzlinked")));
        assert_eq!(detect(link, "x").name(), "Sample Linked");
        assert!(!detect_path(link).is_sensitive());
        assert!(!detect(Path::new("/w/never-resolved.txt"), "x").is_sensitive());
        crate::paths::remember_real_path(Path::new("/w/gone.txt"), None);
        assert!(!detect(Path::new("/w/gone.txt"), "x").is_sensitive());
    }

    /// リンクのフォルダの下の、まだ無いファイル（`~/link/new.dat`）も、表に覚えた本当の置き場で機微な定義に当てる
    /// （[`detect`] = 開く・読み直す、[`detect_path_with_real_path`] = 保存する・タブを引き直す。どちらも同じ当て方）。
    /// 定義のフォルダの名前は、ほかのテストに当たらないもの
    #[test]
    fn a_missing_file_under_a_linked_folder_detects_the_sensitive_language() {
        keep_for_tests(
            LanguageDefinition::parse(
                "name = \"Sample Vault\"\npaths = [\"zzlangvault/*\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        let missing = Path::new("/w/link/new.dat");
        crate::paths::remember_real_path(
            missing,
            Some(std::path::PathBuf::from("/w/zzlangvault/new.dat")),
        );
        assert_eq!(detect(missing, "").name(), "Sample Vault");
        assert_eq!(detect_path_with_real_path(missing).name(), "Sample Vault");
        assert!(!detect_path(missing).is_sensitive());
    }

    #[test]
    fn only_plain_text_label_is_translated() {
        let languages = Languages::builtin();
        let csv = languages.by_name("CSV").unwrap();
        assert_eq!(label(&LanguageChoice::of(&csv, false)), "CSV (Text View)");
        let plain = label(&LanguageChoice::of(&languages.plain(), false));
        assert_eq!(plain, t(zz_core::syntax::PLAIN_NAME));
    }
}
