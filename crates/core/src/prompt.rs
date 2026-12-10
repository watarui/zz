//! 確かめの問い（「閉じますか？［閉じる］［キャンセル］」のような小さな窓）のボタンと、その役割。
//!
//! ボタンは、ふつうの肯定・失う側の肯定・取り消しのどれか（[`Role`]）を持つ。役割はラベルと別に持つので、
//! ラベルを訳しても落ちない（日本語の「キャンセル」も取り消しのボタンになる）。
//!
//! 問いを出す所は、作る口（[`Choices::affirm_or_cancel`]・[`Choices::lose_or_cancel`]）でボタンの並びを作り、
//! 答えたボタンの番号を役割に読む（[`Choices::role_of`]）。並びは「肯定・取り消し」に決まっていて、番号の
//! 読み方はここ 1 か所に閉じる（問いを出す所は番号を知らない）。

/// ボタンの役割
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// ふつうの肯定（開く・続ける・保存する。選んでも、保存していない変更は失わない）
    Affirm,
    /// 失う側の肯定（閉じる・開き直す。選ぶと、保存していない変更を失う）
    Lose,
    /// 取り消し（何もしない）
    Cancel,
}

impl Role {
    /// 肯定か（ふつうの肯定と失う側の肯定）
    #[must_use]
    pub const fn affirms(self) -> bool {
        matches!(self, Self::Affirm | Self::Lose)
    }
}

/// ボタン 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    /// ラベル（英語。`text!` の目印を付けて書き、Shell が今の言語に訳す）
    pub label: &'static str,
    pub role: Role,
}

/// 問いのボタンの並び（左から）。作る口は肯定のボタンと取り消しのボタンの 2 つだけを、この順に並べる
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices(Vec<Choice>);

impl Choices {
    /// ふつうの肯定（`label`）と取り消し
    #[must_use]
    pub fn affirm_or_cancel(label: &'static str) -> Self {
        Self::of(label, Role::Affirm)
    }

    /// 失う側の肯定（`label`）と取り消し
    #[must_use]
    pub fn lose_or_cancel(label: &'static str) -> Self {
        Self::of(label, Role::Lose)
    }

    fn of(label: &'static str, role: Role) -> Self {
        Self(vec![
            Choice { label, role },
            Choice {
                label: crate::text!("Cancel"),
                role: Role::Cancel,
            },
        ])
    }

    /// ボタン（左から）
    #[must_use]
    pub fn as_slice(&self) -> &[Choice] {
        &self.0
    }

    /// 答えたボタンの番号（`None` は答えずに消えた: ウインドウが閉じたなど）を、そのボタンの役割に読む。
    /// 番号がない・並びの外なら取り消し（何も失わない向き。total function）
    #[must_use]
    pub fn role_of(&self, answer: Option<usize>) -> Role {
        answer
            .and_then(|index| self.0.get(index))
            .map_or(Role::Cancel, |choice| choice.role)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 肯定のボタンが左（0 番）、取り消しが右（1 番）。ラベルは英語のまま持つ
    #[test]
    fn the_affirming_button_comes_first_and_cancel_last() {
        assert_eq!(
            Choices::affirm_or_cancel("Open").as_slice(),
            [
                Choice {
                    label: "Open",
                    role: Role::Affirm
                },
                Choice {
                    label: "Cancel",
                    role: Role::Cancel
                },
            ]
        );
        assert_eq!(
            Choices::lose_or_cancel("Close").as_slice(),
            [
                Choice {
                    label: "Close",
                    role: Role::Lose
                },
                Choice {
                    label: "Cancel",
                    role: Role::Cancel
                },
            ]
        );
    }

    /// 答えた番号を役割に読む。答えずに消えた・並びの外は取り消し
    #[test]
    fn an_answer_reads_as_the_role_of_the_button() {
        let choices = Choices::lose_or_cancel("Close");
        assert_eq!(choices.role_of(Some(0)), Role::Lose);
        assert_eq!(choices.role_of(Some(1)), Role::Cancel);
        assert_eq!(choices.role_of(Some(2)), Role::Cancel);
        assert_eq!(choices.role_of(None), Role::Cancel);
        assert_eq!(
            Choices::affirm_or_cancel("Open").role_of(Some(0)),
            Role::Affirm
        );
    }

    #[test]
    fn only_the_affirming_roles_affirm() {
        assert!(Role::Affirm.affirms());
        assert!(Role::Lose.affirms());
        assert!(!Role::Cancel.affirms());
    }
}
