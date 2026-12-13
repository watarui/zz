//! 確かめの問い（「閉じますか？［閉じる］［キャンセル］」のような小さな窓）のボタンと、その役割。
//!
//! ボタンは、ふつうの肯定・失う側の肯定・取り消しのどれか（[`Role`]）を持つ。役割はラベルと別に持つので、
//! ラベルを訳しても落ちない（日本語の「キャンセル」も取り消しのボタンになる）。
//!
//! 問いを出す所は、作る口（[`Choices::affirm_or_cancel`]・[`Choices::lose_or_cancel`]）でボタンの並びを作り、
//! 答えたボタンの番号を役割に読む（[`Choices::role_of`]）。並びは「肯定・取り消し」に決まっていて、番号の
//! 読み方はここ 1 か所に閉じる（問いを出す所は番号を知らない）。
//!
//! 問いの窓の状態（[`PromptState`]。フォーカスのあるボタンと、答えたか）とキーの表もここに置く。窓（Shell）は
//! キーとクリックを [`PromptState::handle`] に渡し、答える・描き直すを受け取る（[`PromptEffect`]）。ボタンは作る口の
//! 並びの 2 つだけ（[`Button`]）なので、3 つ以上のボタンや取り消しのない問いの場合分けは持たない。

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

    /// 失う側の肯定（`label`）と、`cancel` と名付けた取り消し（「終了する」と「待つ」のように、取り消すと今の
    /// ことを続ける問い）
    #[must_use]
    pub fn lose_or(label: &'static str, cancel: &'static str) -> Self {
        Self(vec![
            Choice {
                label,
                role: Role::Lose,
            },
            Choice {
                label: cancel,
                role: Role::Cancel,
            },
        ])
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

/// 問いの窓のボタン。並びは作る口（[`Choices`]）の並びと同じで、左が肯定、右が取り消し
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// 左の、肯定のボタン（ふつうの肯定か、失う側の肯定）
    Affirm,
    /// 右の、取り消しのボタン
    Cancel,
}

impl Button {
    /// ボタンの番号（左から）
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Affirm => 0,
            Self::Cancel => 1,
        }
    }

    /// 番号（左から）のボタン。並びの外なら `None`
    #[must_use]
    pub const fn at(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Affirm),
            1 => Some(Self::Cancel),
            _ => None,
        }
    }

    /// 隣のボタン（2 つなので、左右どちらへ移っても、端で回っても同じ）
    const fn other(self) -> Self {
        match self {
            Self::Affirm => Self::Cancel,
            Self::Cancel => Self::Affirm,
        }
    }
}

/// 窓に渡ったボタンの役割の並び（左から）が、作る口の並び（肯定 1 つと取り消し 1 つ）か。
/// 問いはどれも [`Choices`] から作るので、そうでない並びは来ない（来たら Shell はキーで答えない）
#[must_use]
pub fn is_choices(roles: &[Role]) -> bool {
    matches!(roles, [Role::Affirm | Role::Lose, Role::Cancel])
}

/// 問いの窓に届いたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptEvent {
    /// キーを 1 つ押した
    Key(PromptKey),
    /// ボタンを押した（マウス）
    Click(Button),
}

/// 窓（Shell）にしてほしいこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptEffect {
    /// そのボタンで答える（窓は上流に答えを渡して消える）
    Answer(Button),
    /// フォーカスのあるボタンが変わったので描き直す
    Redraw,
}

/// 問いの窓の状態（窓 1 つに 1 つ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptState {
    /// 答えを待っている（`focused` はフォーカスのあるボタン）
    Asking { focused: Button },
    /// 答えた（あとのキーとクリックでは何もしない。上流が窓を手放すまでの間）
    Answered,
}

impl Default for PromptState {
    fn default() -> Self {
        Self::new()
    }
}

impl PromptState {
    /// 出したばかりの窓。最初のフォーカスは取り消しのボタン（Enter だけでは何も失わない）
    #[must_use]
    pub const fn new() -> Self {
        Self::Asking {
            focused: Button::Cancel,
        }
    }

    /// フォーカスのあるボタン（答えたあとは `None`）
    #[must_use]
    pub const fn focused(self) -> Option<Button> {
        match self {
            Self::Asking { focused } => Some(focused),
            Self::Answered => None,
        }
    }

    /// 答えたか
    #[must_use]
    pub const fn is_answered(self) -> bool {
        matches!(self, Self::Answered)
    }

    /// キーかクリックを 1 つ受ける。キーの表（OS・言語で変えない）:
    ///
    /// | キー | 結果 |
    /// | --- | --- |
    /// | `Enter`・`Space` | フォーカスのあるボタンで答える |
    /// | `Escape`・`Ctrl-[`・`Ctrl-c`・`Ctrl-g`・`n` | 取り消しのボタンで答える |
    /// | `y` | 肯定のボタンで答える |
    /// | `Tab`・`→`・`l`・`Shift-Tab`・`←`・`h` | フォーカスを隣のボタンへ（ボタンは 2 つなので、どれも同じ） |
    /// | そのほか | 何もしない（キーは後ろへも渡さない） |
    ///
    /// 答えたあとは、何を受けても何もしない（2 度答えない）
    pub fn handle(&mut self, event: PromptEvent) -> Option<PromptEffect> {
        let Self::Asking { focused } = *self else {
            return None;
        };
        let answer = match event {
            PromptEvent::Click(button) => button,
            PromptEvent::Key(key) => match key {
                PromptKey::Enter | PromptKey::Space => focused,
                PromptKey::Escape | PromptKey::CtrlChar('[' | 'c' | 'g') | PromptKey::Char('n') => {
                    Button::Cancel
                }
                PromptKey::Char('y') => Button::Affirm,
                PromptKey::Tab
                | PromptKey::BackTab
                | PromptKey::Right
                | PromptKey::Left
                | PromptKey::Char('l' | 'h') => {
                    *self = Self::Asking {
                        focused: focused.other(),
                    };
                    return Some(PromptEffect::Redraw);
                }
                _ => return None,
            },
        };
        *self = Self::Answered;
        Some(PromptEffect::Answer(answer))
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

    /// 取り消しに名前を付けた問いも、失う側の肯定が左、取り消しが右。取り消しのボタンは付けた名前で出す
    #[test]
    fn the_cancel_button_can_be_named() {
        let choices = Choices::lose_or("Quit", "Wait");
        assert_eq!(
            choices.as_slice(),
            [
                Choice {
                    label: "Quit",
                    role: Role::Lose
                },
                Choice {
                    label: "Wait",
                    role: Role::Cancel
                },
            ]
        );
        assert_eq!(choices.role_of(None), Role::Cancel);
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

    fn press(state: &mut PromptState, key: PromptKey) -> Option<PromptEffect> {
        state.handle(PromptEvent::Key(key))
    }

    /// 最初のフォーカスは取り消しのボタン
    #[test]
    fn the_first_focus_is_on_cancel() {
        assert_eq!(PromptState::new().focused(), Some(Button::Cancel));
    }

    /// Enter・Space は、フォーカスのあるボタンで答える（最初は取り消し）
    #[test]
    fn enter_answers_with_the_focused_button() {
        for key in [PromptKey::Enter, PromptKey::Space] {
            let mut state = PromptState::new();
            assert_eq!(
                press(&mut state, key),
                Some(PromptEffect::Answer(Button::Cancel)),
                "{key:?}"
            );
            let mut state = PromptState::Asking {
                focused: Button::Affirm,
            };
            assert_eq!(
                press(&mut state, key),
                Some(PromptEffect::Answer(Button::Affirm)),
                "{key:?}"
            );
        }
    }

    #[test]
    fn escape_answers_cancel() {
        cancels(PromptKey::Escape);
    }

    #[test]
    fn ctrl_bracket_answers_cancel() {
        cancels(PromptKey::CtrlChar('['));
    }

    #[test]
    fn ctrl_c_answers_cancel() {
        cancels(PromptKey::CtrlChar('c'));
    }

    #[test]
    fn ctrl_g_answers_cancel() {
        cancels(PromptKey::CtrlChar('g'));
    }

    #[test]
    fn n_answers_cancel() {
        cancels(PromptKey::Char('n'));
    }

    /// 取り消しのキーは、フォーカスが肯定のボタンにあっても取り消しで答える
    fn cancels(key: PromptKey) {
        let mut state = PromptState::Asking {
            focused: Button::Affirm,
        };
        assert_eq!(
            press(&mut state, key),
            Some(PromptEffect::Answer(Button::Cancel))
        );
        assert!(state.is_answered());
    }

    /// `y` は、フォーカスによらず肯定のボタンで答える
    #[test]
    fn y_answers_with_the_affirming_button() {
        let mut state = PromptState::new();
        assert_eq!(
            press(&mut state, PromptKey::Char('y')),
            Some(PromptEffect::Answer(Button::Affirm))
        );
    }

    #[test]
    fn tab_moves_the_focus() {
        moves_the_focus(PromptKey::Tab);
    }

    #[test]
    fn shift_tab_moves_the_focus() {
        moves_the_focus(PromptKey::BackTab);
    }

    #[test]
    fn right_moves_the_focus() {
        moves_the_focus(PromptKey::Right);
    }

    #[test]
    fn left_moves_the_focus() {
        moves_the_focus(PromptKey::Left);
    }

    #[test]
    fn l_moves_the_focus() {
        moves_the_focus(PromptKey::Char('l'));
    }

    #[test]
    fn h_moves_the_focus() {
        moves_the_focus(PromptKey::Char('h'));
    }

    /// フォーカスを隣へ移し、もう 1 度で戻る（ボタンは 2 つなので端で回る）
    fn moves_the_focus(key: PromptKey) {
        let mut state = PromptState::new();
        assert_eq!(press(&mut state, key), Some(PromptEffect::Redraw));
        assert_eq!(state.focused(), Some(Button::Affirm));
        assert_eq!(press(&mut state, key), Some(PromptEffect::Redraw));
        assert_eq!(state.focused(), Some(Button::Cancel));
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
            let mut state = PromptState::new();
            assert_eq!(press(&mut state, key), None, "{key:?}");
            assert_eq!(state, PromptState::new(), "{key:?}");
        }
    }

    /// ボタンを押したら、そのボタンで答える
    #[test]
    fn a_click_answers_with_the_button() {
        for button in [Button::Affirm, Button::Cancel] {
            let mut state = PromptState::new();
            assert_eq!(
                state.handle(PromptEvent::Click(button)),
                Some(PromptEffect::Answer(button))
            );
        }
    }

    /// 答えたあとは、キーでもクリックでも 2 度答えない
    #[test]
    fn nothing_happens_after_the_answer() {
        let mut state = PromptState::new();
        press(&mut state, PromptKey::Escape);
        assert_eq!(state.focused(), None);
        assert_eq!(press(&mut state, PromptKey::Char('y')), None);
        assert_eq!(press(&mut state, PromptKey::Tab), None);
        assert_eq!(state.handle(PromptEvent::Click(Button::Affirm)), None);
        assert!(state.is_answered());
    }

    /// ボタンの番号は作る口の並び（左が肯定、右が取り消し）
    #[test]
    fn buttons_are_numbered_as_the_choices_are_laid_out() {
        let choices = Choices::lose_or_cancel("Close");
        for button in [Button::Affirm, Button::Cancel] {
            assert_eq!(Button::at(button.index()), Some(button));
        }
        assert_eq!(choices.role_of(Some(Button::Affirm.index())), Role::Lose);
        assert_eq!(choices.role_of(Some(Button::Cancel.index())), Role::Cancel);
        assert_eq!(Button::at(2), None);
    }

    /// 作る口の並び（肯定 1 つと取り消し 1 つ）だけを、窓のボタンの並びとして受ける
    #[test]
    fn only_the_choices_layout_is_accepted() {
        for choices in [
            Choices::affirm_or_cancel("Open"),
            Choices::lose_or_cancel("Close"),
        ] {
            let roles: Vec<Role> = choices
                .as_slice()
                .iter()
                .map(|choice| choice.role)
                .collect();
            assert!(is_choices(&roles), "{roles:?}");
        }
        assert!(!is_choices(&[]));
        assert!(!is_choices(&[Role::Cancel]));
        assert!(!is_choices(&[Role::Cancel, Role::Affirm]));
        assert!(!is_choices(&[Role::Affirm, Role::Lose]));
        assert!(!is_choices(&[Role::Affirm, Role::Lose, Role::Cancel]));
    }
}
