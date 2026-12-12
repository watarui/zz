//! 後回しのタブ（セッションから戻して、まだ画面を作っていないタブ）を裏のスレッドで読めなかったときに、そのタブを
//! どうするかの決め方。
//!
//! Shell（`Workspace::load_deferred`）は、読み終えたときに、何のために読んだか（[`LoadPurpose`]）・読めなかったわけ
//! （[`LoadFailure`]）・今もそのタブを選んでいるか（[`Selection`]）を渡し、答え（[`AfterFailedLoad`]）に従う。
//!
//! 読んでいる間に、利用者がほかのタブを選ぶこともある。今もそのタブを選んでいれば、何のために読んだかによらず、選んだ
//! ときと同じに扱う（選んだまま空の画面にしない）。

/// 何のために読んだか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadPurpose {
    /// 選んだので見せる
    Show,
    /// 機微なタブの見直しで、本文をメモリーに読む（読めたら、次の書き出しでセッションから外れる）。`has_text` は、
    /// 本文を持つか（保存していない変更・無題のタブの中身。持たないタブは、保存済みのファイルを指すだけ）
    Review { has_text: bool },
    /// 利用者のコマンド（`:wa`・ほかのタブと比べる）が中身を使う
    Command,
}

/// 読めなかったわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadFailure {
    /// 開けない（ファイルが消えた・読む権限がない）
    Unreadable,
    /// 残した本文を今は読めない（一時的かもしれない。本文のファイルは指したまま残す）
    Postponed,
}

/// 読み終えたときに、そのタブを選んでいるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// 選んでいる
    Selected,
    /// ほかのタブを選んでいる
    Elsewhere,
}

/// 読めなかったタブをどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedTab {
    /// 閉じる（最後のタブなら、空の無題のタブを開いてから）
    Close,
    /// 後回しのタブに戻す（もう 1 度選ばれたら読み直す）
    Keep,
    /// 後回しのタブに戻し、ほかのタブを選ぶ（今は読めないタブを、選んだまま空の画面にしない）
    KeepAndSelectAnother,
}

/// 読めなかったときにすること（[`after_failed_load`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterFailedLoad {
    pub tab: FailedTab,
    /// 読めなかったことを、選んでいるタブで知らせるか（知らせないときも、ログには書く）
    pub tell: Tell,
}

/// 読めなかったことを知らせるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tell {
    /// 選んでいるタブで知らせる
    Notice,
    /// 知らせない（機微なタブの見直しは、利用者が頼んだことではない）
    Quietly,
}

/// 後回しのタブを読めなかったときに、そのタブをどうするか。
///
/// | 読んだわけ | 今も選んでいる | 開けない | 今は読めない |
/// | --- | --- | --- | --- |
/// | どれでも | はい | 閉じて知らせる | 戻してほかを選び、知らせる |
/// | 選んだ | いいえ | 閉じて知らせる | 戻して知らせる |
/// | 機微なタブの見直し | いいえ | 本文を持てば戻し、持たなければ閉じる（知らせない） | 同じ |
/// | コマンド | いいえ | 戻して知らせる | 同じ |
///
/// 開けないタブを閉じても、本文は失わない: 開けないのは、本文を持たないタブ（保存済みのファイルを読み直す）か、本文の
/// ファイルがなくて保存済みのファイルを読み直したタブだけ。機微なタブの見直しで本文を持つタブを戻すのは、セッションに
/// 書き続けるため（閉じると、指されなくなった本文のファイルが次の書き出しで消える）
#[must_use]
pub const fn after_failed_load(
    purpose: LoadPurpose,
    failure: LoadFailure,
    selection: Selection,
) -> AfterFailedLoad {
    let (tab, tell) = match (selection, purpose, failure) {
        (Selection::Selected, _, LoadFailure::Unreadable)
        | (Selection::Elsewhere, LoadPurpose::Show, LoadFailure::Unreadable) => {
            (FailedTab::Close, Tell::Notice)
        }
        (Selection::Selected, _, LoadFailure::Postponed) => {
            (FailedTab::KeepAndSelectAnother, Tell::Notice)
        }
        (Selection::Elsewhere, LoadPurpose::Show, LoadFailure::Postponed)
        | (Selection::Elsewhere, LoadPurpose::Command, _) => (FailedTab::Keep, Tell::Notice),
        (Selection::Elsewhere, LoadPurpose::Review { has_text: true }, _) => {
            (FailedTab::Keep, Tell::Quietly)
        }
        (Selection::Elsewhere, LoadPurpose::Review { has_text: false }, _) => {
            (FailedTab::Close, Tell::Quietly)
        }
    };
    AfterFailedLoad { tab, tell }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(
        purpose: LoadPurpose,
        failure: LoadFailure,
        selection: Selection,
    ) -> (FailedTab, Tell) {
        let decided = after_failed_load(purpose, failure, selection);
        (decided.tab, decided.tell)
    }

    #[test]
    fn a_selected_tab_that_cannot_be_opened_is_closed_with_a_notice() {
        assert_eq!(
            after(
                LoadPurpose::Show,
                LoadFailure::Unreadable,
                Selection::Selected
            ),
            (FailedTab::Close, Tell::Notice)
        );
    }

    #[test]
    fn a_selected_tab_whose_text_cannot_be_read_now_is_kept_and_another_is_selected() {
        assert_eq!(
            after(
                LoadPurpose::Show,
                LoadFailure::Postponed,
                Selection::Selected
            ),
            (FailedTab::KeepAndSelectAnother, Tell::Notice)
        );
    }

    #[test]
    fn a_tab_left_while_it_was_read_is_still_closed_when_it_cannot_be_opened() {
        assert_eq!(
            after(
                LoadPurpose::Show,
                LoadFailure::Unreadable,
                Selection::Elsewhere
            ),
            (FailedTab::Close, Tell::Notice)
        );
    }

    #[test]
    fn a_tab_left_while_it_was_read_is_kept_when_its_text_cannot_be_read_now() {
        assert_eq!(
            after(
                LoadPurpose::Show,
                LoadFailure::Postponed,
                Selection::Elsewhere
            ),
            (FailedTab::Keep, Tell::Notice)
        );
    }

    #[test]
    fn a_reviewed_sensitive_tab_with_text_is_kept_quietly() {
        let review = LoadPurpose::Review { has_text: true };
        assert_eq!(
            after(review, LoadFailure::Unreadable, Selection::Elsewhere),
            (FailedTab::Keep, Tell::Quietly)
        );
        assert_eq!(
            after(review, LoadFailure::Postponed, Selection::Elsewhere),
            (FailedTab::Keep, Tell::Quietly)
        );
    }

    #[test]
    fn a_reviewed_sensitive_tab_without_text_is_closed_quietly() {
        let review = LoadPurpose::Review { has_text: false };
        assert_eq!(
            after(review, LoadFailure::Unreadable, Selection::Elsewhere),
            (FailedTab::Close, Tell::Quietly)
        );
    }

    /// 見直しで読んでいる間に利用者が選んだら、選んだときと同じに扱う（選んだまま空の画面にしない）
    #[test]
    fn a_reviewed_tab_selected_while_it_was_read_is_treated_as_selected() {
        let review = LoadPurpose::Review { has_text: true };
        assert_eq!(
            after(review, LoadFailure::Postponed, Selection::Selected),
            (FailedTab::KeepAndSelectAnother, Tell::Notice)
        );
        assert_eq!(
            after(review, LoadFailure::Unreadable, Selection::Selected),
            (FailedTab::Close, Tell::Notice)
        );
    }

    #[test]
    fn a_tab_read_for_a_command_is_kept_with_a_notice() {
        assert_eq!(
            after(
                LoadPurpose::Command,
                LoadFailure::Unreadable,
                Selection::Elsewhere
            ),
            (FailedTab::Keep, Tell::Notice)
        );
        assert_eq!(
            after(
                LoadPurpose::Command,
                LoadFailure::Postponed,
                Selection::Elsewhere
            ),
            (FailedTab::Keep, Tell::Notice)
        );
    }

    #[test]
    fn a_tab_read_for_a_command_and_selected_meanwhile_is_treated_as_selected() {
        assert_eq!(
            after(
                LoadPurpose::Command,
                LoadFailure::Unreadable,
                Selection::Selected
            ),
            (FailedTab::Close, Tell::Notice)
        );
    }
}
