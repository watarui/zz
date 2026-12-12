//! Vim で動かすときの、元に戻す履歴の段のまとまり（Shell と Harness が同じものを使う）。
//!
//! - キー 1 つで返った依頼のうち、テキストを変えるものの全部を 1 段にする
//! - Insert・置換モードに入ってから抜けるまでを 1 段にする（入るキーの編集も、抜ける Esc で当てる編集も入る:
//!   `cw` の消す分）。Insert モードの `Ctrl-O` は、Normal モードのコマンドを待つ間に閉じ、戻ったら開き直す
//!   （Neovim と同じく、`Ctrl-O` の前と、コマンドの編集と、戻ってから打つ分は別の段）
//! - 打つモードの中で、Vim が知らせた所（[`StepCut`]）で段を切る（`Ctrl-W` `Ctrl-U` の前と、`Ctrl-O` のコマンドの
//!   編集のあと）
//! - 打つモードの間に Vim の外でカーソルが動いたら、まとまりは開いたまま段を切る（Neovim と同じく、動く前と後の
//!   入力は別々に戻る）
//!
//! 履歴（[`EditHistory`]）の明示の区切りを開く・閉じるだけ。Shell は、開く前と閉じる前に、それまでの編集を記録する

use crate::text::history::EditHistory;

use super::ModeKind;

/// 打つモードの中で、元に戻す段を切る所（Vim が決めて [`crate::vim::Vim::step_cut`] で知らせる。Neovim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepCut {
    /// 依頼を当てる前: 打った `Ctrl-W` `Ctrl-U`（Neovim の既定の割り当ての `<C-G>u<C-W>` `<C-G>u<C-U>`）。消す分から
    /// 新しい段
    Before,
    /// 依頼を当てたあと: Insert モードの `Ctrl-O` のコマンドを打ち終えて戻った。コマンドの編集と、戻ってから打つ分を
    /// 別の段にする
    After,
}

/// 段のまとまりの状態機械
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UndoGroups {
    /// 打つモード（Insert・置換）のまとまりを開いているか
    typing: bool,
}

impl UndoGroups {
    /// キー 1 つの依頼を当てる前に呼ぶ。`mode` は依頼を返したあとの Vim のモード（Vim を使っていなければ `None`）、
    /// `edits` は依頼にテキストを変えるものがあるか、`cut` は Vim が知らせた段を切る所。打つモードに入ったなら、
    /// 抜けるまでのまとまりを開く。テキストを変えるなら、依頼の全部のまとまりを開く。開いたまとまりの段がまだ
    /// 始まっていなければ、`placed`（キーを始めたときの置いたカーソル。[`crate::vim::Vim::placed_cursors_before_key`]）
    /// を変える前の組として預ける
    pub fn before_effects(
        &mut self,
        history: &mut EditHistory,
        mode: Option<ModeKind>,
        edits: bool,
        cut: Option<StepCut>,
        placed: &[usize],
    ) {
        if cut == Some(StepCut::Before) {
            self.cut(history);
        }
        if types(mode) && !self.typing {
            self.typing = true;
            history.begin_group();
        }
        if edits {
            history.begin_group();
        }
        history.set_placed_before(placed);
    }

    /// キー 1 つの依頼を当てたあとに呼ぶ（引数は [`Self::before_effects`] と同じ。`mode` は当てたあとのもの）。
    /// 依頼のまとまりを閉じ、打つモードを抜けていたら、打つモードのまとまりも閉じる。閉じる前に、`placed`（依頼を
    /// 当て終えたときの置いたカーソル）を、まとまりの段の変えた後の組にする
    pub fn after_effects(
        &mut self,
        history: &mut EditHistory,
        mode: Option<ModeKind>,
        edits: bool,
        cut: Option<StepCut>,
        placed: &[usize],
    ) {
        history.set_placed_after(placed);
        if edits {
            history.end_group();
        }
        if cut == Some(StepCut::After) {
            self.cut(history);
        }
        self.leave_typing(history, mode);
    }

    /// 打つモードを抜けていたら（Vim を使わない設定に切り替えたときも）、打つモードのまとまりを閉じる
    pub fn leave_typing(&mut self, history: &mut EditHistory, mode: Option<ModeKind>) {
        if !types(mode) && self.typing {
            self.typing = false;
            history.end_group();
        }
    }

    /// 打つモードのまとまりを開いているなら、次の編集から新しい段にする（まとまりは開いたまま。Vim の外でカーソルが
    /// 動いた・書き換えのあとに打つ分を分ける）。切ったなら true
    pub fn cut(self, history: &mut EditHistory) -> bool {
        if self.typing {
            history.cut();
        }
        self.typing
    }
}

/// 打つモード（Insert・置換）で Vim を使っているか
fn types(mode: Option<ModeKind>) -> bool {
    mode.is_some_and(ModeKind::types_text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;
    use crate::text::history::{CursorBefore, TextPatch};

    /// テキストに `at` から `typed` を足して記録する
    fn type_in(text: &mut String, history: &mut EditHistory, at: usize, typed: &str) {
        let patch = TextPatch::new(&StringText::new(text.as_str()), at..at, typed).unwrap();
        patch.apply(text).unwrap();
        history.record(patch, CursorBefore::default());
    }

    /// Insert モードに入ってから抜けるまでの編集は 1 段。キー 1 つの編集も 1 段
    #[test]
    fn typing_from_entering_to_leaving_is_one_step() {
        let mut groups = UndoGroups::default();
        let mut history = EditHistory::new();
        let mut text = String::from("abc\n");
        // `cw` の消す分と、打った文字と、抜ける Esc
        groups.before_effects(&mut history, Some(ModeKind::Insert), true, None, &[]);
        type_in(&mut text, &mut history, 0, "x");
        groups.after_effects(&mut history, Some(ModeKind::Insert), true, None, &[]);
        type_in(&mut text, &mut history, 1, " y");
        groups.before_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        assert_eq!(history.undo_steps(), 1);
        // Normal モードのキー 1 つ（2 か所を変えても 1 段）
        groups.before_effects(&mut history, Some(ModeKind::Normal), true, None, &[]);
        type_in(&mut text, &mut history, 0, "a");
        type_in(&mut text, &mut history, 5, "b");
        groups.after_effects(&mut history, Some(ModeKind::Normal), true, None, &[]);
        assert_eq!(history.undo_steps(), 2);
        assert!(!history.is_open());
    }

    /// Insert モードの `Ctrl-O` のコマンドの編集は、前に打った分とも、戻ってから打つ分とも別の段
    #[test]
    fn a_command_after_ctrl_o_is_a_step_of_its_own() {
        let mut groups = UndoGroups::default();
        let mut history = EditHistory::new();
        let mut text = String::from("abc\n");
        groups.before_effects(&mut history, Some(ModeKind::Insert), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Insert), false, None, &[]);
        type_in(&mut text, &mut history, 0, "x");
        // `Ctrl-O` で Normal モードのコマンドを待つ
        groups.before_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        // `Ctrl-O` の `x`。編集して Insert モードへ戻る
        groups.before_effects(&mut history, Some(ModeKind::Insert), true, None, &[]);
        type_in(&mut text, &mut history, 1, "y");
        groups.after_effects(
            &mut history,
            Some(ModeKind::Insert),
            true,
            Some(StepCut::After),
            &[],
        );
        type_in(&mut text, &mut history, 2, "z");
        groups.before_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        assert_eq!(history.undo_steps(), 3);
        assert!(!history.is_open());
    }

    /// 打つモードで打った `Ctrl-W` は、消す分から新しい段（そのあと打つ分も同じ段）
    #[test]
    fn erasing_a_word_starts_a_new_step() {
        let mut groups = UndoGroups::default();
        let mut history = EditHistory::new();
        let mut text = String::from("abc\n");
        groups.before_effects(&mut history, Some(ModeKind::Insert), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Insert), false, None, &[]);
        type_in(&mut text, &mut history, 0, "x");
        groups.before_effects(
            &mut history,
            Some(ModeKind::Insert),
            true,
            Some(StepCut::Before),
            &[],
        );
        type_in(&mut text, &mut history, 1, "y");
        groups.after_effects(
            &mut history,
            Some(ModeKind::Insert),
            true,
            Some(StepCut::Before),
            &[],
        );
        type_in(&mut text, &mut history, 2, "z");
        groups.before_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Normal), false, None, &[]);
        assert_eq!(history.undo_steps(), 2);
        assert!(!history.is_open());
    }

    /// 打つモードの間に Vim の外で動いたら、まとまりは開いたまま段を切る。Vim を使わなくなったら閉じる
    #[test]
    fn moving_while_typing_cuts_and_turning_vim_off_closes() {
        let mut groups = UndoGroups::default();
        let mut history = EditHistory::new();
        let mut text = String::from("abc\n");
        groups.before_effects(&mut history, Some(ModeKind::Insert), false, None, &[]);
        groups.after_effects(&mut history, Some(ModeKind::Insert), false, None, &[]);
        type_in(&mut text, &mut history, 0, "x");
        assert!(groups.cut(&mut history));
        type_in(&mut text, &mut history, 1, "y");
        assert_eq!(history.undo_steps(), 2);
        assert!(history.is_open());
        groups.leave_typing(&mut history, None);
        assert!(!history.is_open());
        assert!(!groups.cut(&mut history));
    }
}
