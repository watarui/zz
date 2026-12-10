//! 確かめの問い（「閉じますか？［閉じる］［キャンセル］」のような小さな窓）のボタンと、その役割。
//!
//! ボタンは、ふつうの肯定・失う側の肯定・取り消しのどれか（[`Role`]）を持つ。役割はラベルと別に持つので、
//! ラベルを訳しても落ちない（日本語の「キャンセル」も取り消しのボタンになる）。
//!
//! 問いを出す所は、作る口（[`Choices::affirm_or_cancel`]・[`Choices::lose_or_cancel`]）でボタンの並びを作り、
//! 答えたボタンの番号を役割に読む（[`Choices::role_of`]）。並びは「肯定・取り消し」に決まっていて、番号の
//! 読み方はここ 1 か所に閉じる（問いを出す所は番号を知らない）。
//!
//! 問いの窓のキーの表（[`on_key`]）もここに置く。窓（Shell）はボタンの役割の並びとフォーカスのある番号だけを渡し、
//! 答える・フォーカスを移す・何もしないのどれかを受け取る。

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

/// 問いの窓で押したキー（窓が見るものだけを分ける。ほかは [`PromptKey::Other`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKey {
    Enter,
    Space,
    Escape,
    Tab,
    /// `Shift-Tab`
    BackTab,
    Left,
    Right,
    /// 修飾キーなしの 1 字（`Shift` つきは入れない。大文字は `Other`）
    Char(char),
    /// `Ctrl` だけを押しながらの 1 字
    CtrlChar(char),
    /// そのほか全部（ほかの修飾キーつき・ほかの名前のキー）
    Other,
}

/// キーを 1 つ押した結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// その番号のボタンで答える
    Answer(usize),
    /// フォーカスをその番号のボタンへ移す
    Focus(usize),
    /// 何もしない（キーは後ろへも渡さない）
    Nothing,
}

/// 取り消しのボタンの番号（ないなら `None`）
#[must_use]
pub fn cancel_index(roles: &[Role]) -> Option<usize> {
    roles.iter().position(|role| *role == Role::Cancel)
}

/// 肯定のボタン（取り消しでない最初のボタン）の番号（ないなら `None`）
#[must_use]
pub fn affirm_index(roles: &[Role]) -> Option<usize> {
    roles.iter().position(|role| role.affirms())
}

/// 最初にフォーカスを置くボタン: 取り消しのボタン。取り消しのない問いは最後のボタン（ボタンがなければ 0）
#[must_use]
pub fn initial_focus(roles: &[Role]) -> usize {
    cancel_index(roles).unwrap_or_else(|| roles.len().saturating_sub(1))
}

/// 問いの窓のキーの表（OS・言語で変えない）。`roles` はボタンの役割（左から）、`focused` はフォーカスのあるボタン。
///
/// | キー | 結果 |
/// | --- | --- |
/// | `Enter`・`Space` | フォーカスのあるボタンで答える |
/// | `Escape`・`Ctrl-[`・`Ctrl-c`・`Ctrl-g`・`n` | 取り消しのボタンで答える |
/// | `y` | 肯定のボタン（取り消しでない最初のボタン）で答える |
/// | `Tab`・`→`・`l` | フォーカスを右へ（端で回る） |
/// | `Shift-Tab`・`←`・`h` | フォーカスを左へ（端で回る） |
/// | そのほか | 何もしない |
///
/// 答える先のボタンがない（取り消しのない問いの `Escape` など）・フォーカスが並びの外なら、何もしない
#[must_use]
pub fn on_key(roles: &[Role], focused: usize, key: PromptKey) -> Outcome {
    let count = roles.len();
    let answer = |index: Option<usize>| index.map_or(Outcome::Nothing, Outcome::Answer);
    match key {
        PromptKey::Enter | PromptKey::Space => answer((focused < count).then_some(focused)),
        PromptKey::Escape | PromptKey::CtrlChar('[' | 'c' | 'g') | PromptKey::Char('n') => {
            answer(cancel_index(roles))
        }
        PromptKey::Char('y') => answer(affirm_index(roles)),
        PromptKey::Tab | PromptKey::Right | PromptKey::Char('l') if focused < count => {
            Outcome::Focus((focused + 1) % count)
        }
        PromptKey::BackTab | PromptKey::Left | PromptKey::Char('h') if focused < count => {
            Outcome::Focus((focused + count - 1) % count)
        }
        _ => Outcome::Nothing,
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

    /// 「閉じる・キャンセル」の並び
    const CLOSE: [Role; 2] = [Role::Lose, Role::Cancel];

    /// 最初のフォーカスは取り消しのボタン。取り消しのない問いは最後のボタン
    #[test]
    fn the_first_focus_is_on_cancel() {
        assert_eq!(initial_focus(&CLOSE), 1);
        assert_eq!(initial_focus(&[Role::Cancel, Role::Affirm]), 0);
        assert_eq!(initial_focus(&[Role::Affirm, Role::Lose]), 1);
        assert_eq!(initial_focus(&[]), 0);
    }

    /// 表の全行（フォーカスは取り消しのボタン = 1 番）
    #[test]
    fn keys_follow_the_table() {
        let table = [
            (PromptKey::Enter, Outcome::Answer(1)),
            (PromptKey::Space, Outcome::Answer(1)),
            (PromptKey::Escape, Outcome::Answer(1)),
            (PromptKey::CtrlChar('['), Outcome::Answer(1)),
            (PromptKey::CtrlChar('c'), Outcome::Answer(1)),
            (PromptKey::CtrlChar('g'), Outcome::Answer(1)),
            (PromptKey::Char('n'), Outcome::Answer(1)),
            (PromptKey::Char('y'), Outcome::Answer(0)),
            (PromptKey::Tab, Outcome::Focus(0)),
            (PromptKey::Right, Outcome::Focus(0)),
            (PromptKey::Char('l'), Outcome::Focus(0)),
            (PromptKey::BackTab, Outcome::Focus(0)),
            (PromptKey::Left, Outcome::Focus(0)),
            (PromptKey::Char('h'), Outcome::Focus(0)),
        ];
        for (key, outcome) in table {
            assert_eq!(on_key(&CLOSE, 1, key), outcome, "{key:?}");
        }
    }

    /// Enter と Space はフォーカスのあるボタンで答える
    #[test]
    fn enter_answers_with_the_focused_button() {
        assert_eq!(on_key(&CLOSE, 0, PromptKey::Enter), Outcome::Answer(0));
        assert_eq!(on_key(&CLOSE, 0, PromptKey::Space), Outcome::Answer(0));
        // 取り消しのキーと y は、フォーカスによらない
        assert_eq!(on_key(&CLOSE, 0, PromptKey::Escape), Outcome::Answer(1));
        assert_eq!(on_key(&CLOSE, 1, PromptKey::Char('y')), Outcome::Answer(0));
    }

    /// フォーカスは端で回る
    #[test]
    fn focus_wraps_around_at_both_ends() {
        let three = [Role::Affirm, Role::Lose, Role::Cancel];
        assert_eq!(on_key(&three, 2, PromptKey::Tab), Outcome::Focus(0));
        assert_eq!(on_key(&three, 0, PromptKey::BackTab), Outcome::Focus(2));
        assert_eq!(on_key(&three, 0, PromptKey::Right), Outcome::Focus(1));
        assert_eq!(on_key(&three, 2, PromptKey::Left), Outcome::Focus(1));
    }

    /// `y` は取り消しでない最初のボタン（取り消しが先に並んでいても）
    #[test]
    fn y_answers_with_the_first_button_that_is_not_cancel() {
        let cancel_first = [Role::Cancel, Role::Lose, Role::Affirm];
        assert_eq!(
            on_key(&cancel_first, 0, PromptKey::Char('y')),
            Outcome::Answer(1)
        );
        assert_eq!(
            on_key(&[Role::Cancel], 0, PromptKey::Char('y')),
            Outcome::Nothing
        );
    }

    /// 取り消しのない問いは、取り消しのキーでは答えない（Enter と y では答える）
    #[test]
    fn a_prompt_without_cancel_ignores_the_cancel_keys() {
        let without = [Role::Affirm, Role::Lose];
        for key in [
            PromptKey::Escape,
            PromptKey::CtrlChar('c'),
            PromptKey::Char('n'),
        ] {
            assert_eq!(on_key(&without, 1, key), Outcome::Nothing, "{key:?}");
        }
        assert_eq!(on_key(&without, 1, PromptKey::Enter), Outcome::Answer(1));
        assert_eq!(
            on_key(&without, 1, PromptKey::Char('y')),
            Outcome::Answer(0)
        );
    }

    /// 表にないキー（ほかの字・ほかの Ctrl の字・修飾キーつき）は何もしない
    #[test]
    fn other_keys_do_nothing() {
        for key in [
            PromptKey::Other,
            PromptKey::Char('d'),
            PromptKey::Char('x'),
            PromptKey::Char(':'),
            PromptKey::Char('Y'),
            PromptKey::Char('N'),
            PromptKey::CtrlChar('w'),
            PromptKey::CtrlChar('y'),
        ] {
            assert_eq!(on_key(&CLOSE, 1, key), Outcome::Nothing, "{key:?}");
        }
    }

    /// フォーカスが並びの外・ボタンがない問いでは、何もしない（落ちない）
    #[test]
    fn a_focus_outside_the_buttons_does_nothing() {
        assert_eq!(on_key(&CLOSE, 5, PromptKey::Enter), Outcome::Nothing);
        assert_eq!(on_key(&CLOSE, 5, PromptKey::Tab), Outcome::Nothing);
        assert_eq!(on_key(&[], 0, PromptKey::Tab), Outcome::Nothing);
        assert_eq!(on_key(&[], 0, PromptKey::Enter), Outcome::Nothing);
        assert_eq!(on_key(&[], 0, PromptKey::Escape), Outcome::Nothing);
    }
}
