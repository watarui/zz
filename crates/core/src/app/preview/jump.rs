//! プレビューのラベルジャンプ（`gs`）の途中のキー（sans-IO）。
//!
//! 候補とラベルの決め方は、テキストの `gs` と同じ（Vim の `label_jump` の関数を使う）。キーの受け方もテキストと
//! 同じにする。違うのは次のこと:
//! - 探す相手は、跳ぶ途中に入ったときに見えていた描いた文字（`**bold**` なら `bold`。範囲は Shell が渡す）
//! - プレビューにはカーソルがないので、見えている所の頭（画面のいちばん上）をカーソルの代わりにする（ラベルは上の候補から
//!   配り、Enter はいちばん上の候補へ跳ぶ）
//! - 大文字・小文字はいつも区別する（Neovim の既定の `noignorecase` と同じ。プレビューは Vim の設定を読まない）
//! - 跳ぶと、その候補の頭が画面の上の端に来るようにスクロールする（するのは Shell）
//!
//! キー:
//! - 文字（ASCII の英数・記号と空白）: 1 文字のラベルなら、その候補へ跳ぶ。2 文字のラベルの頭なら、その頭の候補だけを残して
//!   2 文字目を見せる。どちらでもなければ打った並びに足し、候補とラベルを決め直す（足すと候補がなくなる文字は受け取らず、
//!   見つからないと知らせる）。2 文字のラベルの頭を打ったあとは、2 文字目なら跳び、ほかの字は見つからないと知らせる
//! - Backspace: 1 文字消して前の候補とラベルに戻す（頭を打っていれば頭を消す。何も残らなければやめる）
//! - Enter: いちばん上の候補へ跳ぶ（なければ何もしない）
//! - Esc・`Ctrl-[`・`Ctrl-C` と、ほかの修飾なしのキー: やめる
//! - Cmd と、ほかの Ctrl のキー: 受け取らない（跳ぶ途中のまま。アプリのショートカットに任せる）

use std::ops::Range;

use crate::key::{Key, KeyInput, Modifier, Reaction};
use crate::pattern::CaseSensitivity;
use crate::text::TextSource;
use crate::user_text::UserText;
use crate::vim::label_jump::{nearest, targets};
use crate::vim::{JumpTarget, Label};

/// 跳ぶ途中のキーで頼むこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpEffect {
    /// 候補とラベルが変わった（描き直す）
    Redraw,
    /// 描いた文字の位置 `0` へ跳ぶ（その位置が画面の上の端に来るようにスクロールする）。跳ぶ途中は終わった
    Jump(usize),
    /// 跳ぶのをやめた（ラベルと一致の色を消す）
    Stop,
    /// 打った並び（`0`）に合う所が見えていない（打った字は受け取らず、跳ぶ途中のまま）
    NotFound(UserText),
}

/// プレビューの跳ぶ途中（`gs` のあと）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewJump {
    /// 跳ぶ途中に入ったときに見えていた描いた文字の範囲。ここから探す
    seen: Vec<Range<usize>>,
    /// `gs` のあとに打った文字の並び
    typed: String,
    /// 打った長さごとの候補とラベル（オフセットの順）。`steps[i]` は `typed` の頭の `i + 1` 文字のもの。Backspace では
    /// 1 つ前に戻す（前に見せたラベルのまま）
    steps: Vec<Vec<JumpTarget>>,
    /// 打った 2 文字のラベルの頭（[`Label::Two`] の頭）。打ったら、その頭の候補だけを残して 2 文字目を待つ
    head: Option<char>,
}

impl PreviewJump {
    /// 見えている描いた文字の範囲 `seen` から探す、何も打っていない跳ぶ途中
    #[must_use]
    pub const fn new(seen: Vec<Range<usize>>) -> Self {
        Self {
            seen,
            typed: String::new(),
            steps: Vec::new(),
            head: None,
        }
    }

    /// 打った並びの候補とラベル（2 文字のラベルの頭を打っていても全部）。何も打っていなければ空
    fn targets(&self) -> &[JumpTarget] {
        self.steps.last().map_or(&[], Vec::as_slice)
    }

    /// 見せる候補と、あと打つラベル（オフセットの順）。2 文字のラベルの頭を打っていれば、その頭の候補だけで、ラベルは
    /// 2 文字目（[`Label::One`]）
    #[must_use]
    pub fn shown(&self) -> Vec<JumpTarget> {
        let Some(head) = self.head else {
            return self.targets().to_vec();
        };
        self.targets()
            .iter()
            .filter_map(|target| match target.label {
                Some(Label::Two(first, second)) if first == head => Some(JumpTarget {
                    range: target.range.clone(),
                    label: Some(Label::One(second)),
                }),
                _ => None,
            })
            .collect()
    }

    /// 最後の 1 文字を消し、前の候補とラベルに戻す（頭を打っていれば頭だけを消す）。何も残らなければ false
    fn pop(&mut self) -> bool {
        if self.head.take().is_some() {
            return true;
        }
        self.typed.pop();
        self.steps.pop();
        !self.typed.is_empty()
    }

    /// キーを受け取る。`text` は描いた文字（跳ぶ途中に入ったときと同じもの）。受け取らないキーは
    /// [`Reaction::PassThrough`]
    pub fn handle<T: TextSource + ?Sized>(
        &mut self,
        input: KeyInput,
        text: &T,
    ) -> Reaction<JumpEffect> {
        let plain = input.modifier == Modifier::None;
        match (input.key, input.modifier) {
            (_, Modifier::Primary) => return Reaction::PassThrough,
            (Key::Char(ch), Modifier::Control) if !matches!(ch, '[' | 'c') => {
                return Reaction::PassThrough;
            }
            _ => {}
        }
        let effect = match input.key {
            Key::Backspace if plain => {
                if self.pop() {
                    JumpEffect::Redraw
                } else {
                    JumpEffect::Stop
                }
            }
            Key::Enter if plain => {
                let shown = self.shown();
                match nearest(text, &shown, self.top()) {
                    Some(target) => JumpEffect::Jump(target.range.start),
                    None => return Reaction::Handled(Vec::new()),
                }
            }
            Key::Char(ch) if plain && (ch.is_ascii_graphic() || ch == ' ') => self.typed(ch, text),
            // Esc・`Ctrl-[`・`Ctrl-C` と、ほかのキー
            _ => JumpEffect::Stop,
        };
        Reaction::Handled(vec![effect])
    }

    /// 文字 `ch` を打った（ラベルか、2 文字のラベルの頭か、打った並びの続き）
    fn typed<T: TextSource + ?Sized>(&mut self, ch: char, text: &T) -> JumpEffect {
        let shown = self.shown();
        if let Some(target) = shown
            .iter()
            .find(|target| target.label == Some(Label::One(ch)))
        {
            return JumpEffect::Jump(target.range.start);
        }
        if let Some(head) = self.head {
            return JumpEffect::NotFound(format!("{}{head}{ch}", self.typed).into());
        }
        if shown
            .iter()
            .any(|target| matches!(target.label, Some(Label::Two(first, _)) if first == ch))
        {
            self.head = Some(ch);
            return JumpEffect::Redraw;
        }
        let typed = format!("{}{ch}", self.typed);
        let found = targets(
            text,
            &self.seen,
            &typed,
            CaseSensitivity::Sensitive,
            self.top(),
            self.targets(),
        );
        if found.is_empty() {
            return JumpEffect::NotFound(typed.into());
        }
        self.typed = typed;
        self.steps.push(found);
        JumpEffect::Redraw
    }

    /// カーソルの代わりの位置: 見えている所の頭
    fn top(&self) -> usize {
        self.seen
            .iter()
            .map(|range| range.start)
            .min()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::Millis;
    use crate::text::StringText;

    fn plain(key: Key) -> KeyInput {
        KeyInput::plain(key, Millis(0))
    }

    fn press(jump: &mut PreviewJump, text: &str, key: Key) -> Reaction<JumpEffect> {
        jump.handle(plain(key), &StringText::new(text.to_string()))
    }

    fn typed(jump: &mut PreviewJump, text: &str, keys: &str) -> Vec<JumpEffect> {
        keys.chars()
            .flat_map(|ch| match press(jump, text, Key::Char(ch)) {
                Reaction::Handled(effects) => effects,
                Reaction::PassThrough => Vec::new(),
            })
            .collect()
    }

    fn labels(jump: &PreviewJump) -> Vec<(Range<usize>, Option<Label>)> {
        jump.shown()
            .into_iter()
            .map(|target| (target.range, target.label))
            .collect()
    }

    /// 見えている所が 1 つの範囲
    fn seen(range: Range<usize>) -> Vec<Range<usize>> {
        std::iter::once(range).collect()
    }

    const TEXT: &str = "alpha beta\ngamma beta\nbeta end";

    fn whole() -> PreviewJump {
        PreviewJump::new(seen(0..TEXT.len()))
    }

    #[test]
    fn labels_go_from_the_top_of_the_screen() {
        let mut jump = whole();
        assert_eq!(
            typed(&mut jump, TEXT, "be"),
            [JumpEffect::Redraw, JumpEffect::Redraw]
        );
        assert_eq!(
            labels(&jump),
            [
                (6..8, Some(Label::One('a'))),
                (17..19, Some(Label::One('s'))),
                (22..24, Some(Label::One('d'))),
            ]
        );
    }

    #[test]
    fn a_label_jumps_to_the_start_of_its_match() {
        let mut jump = whole();
        typed(&mut jump, TEXT, "be");
        assert_eq!(typed(&mut jump, TEXT, "s"), [JumpEffect::Jump(17)]);
    }

    #[test]
    fn only_the_seen_text_is_searched() {
        let mut jump = PreviewJump::new(seen(11..TEXT.len()));
        typed(&mut jump, TEXT, "be");
        assert_eq!(
            labels(&jump),
            [
                (17..19, Some(Label::One('a'))),
                (22..24, Some(Label::One('s'))),
            ]
        );
    }

    #[test]
    fn a_character_with_no_match_is_refused() {
        let mut jump = whole();
        typed(&mut jump, TEXT, "be");
        assert_eq!(
            typed(&mut jump, TEXT, "x"),
            [JumpEffect::NotFound("bex".into())]
        );
        assert_eq!(labels(&jump).len(), 3);
    }

    #[test]
    fn enter_jumps_to_the_top_match() {
        let mut jump = whole();
        typed(&mut jump, TEXT, "be");
        assert_eq!(
            press(&mut jump, TEXT, Key::Enter),
            Reaction::Handled(vec![JumpEffect::Jump(6)])
        );
    }

    #[test]
    fn backspace_goes_back_and_stops_when_nothing_is_left() {
        let mut jump = whole();
        typed(&mut jump, TEXT, "be");
        assert_eq!(
            press(&mut jump, TEXT, Key::Backspace),
            Reaction::Handled(vec![JumpEffect::Redraw])
        );
        assert_eq!(
            press(&mut jump, TEXT, Key::Backspace),
            Reaction::Handled(vec![JumpEffect::Stop])
        );
    }

    #[test]
    fn escape_stops() {
        let mut jump = whole();
        typed(&mut jump, TEXT, "be");
        assert_eq!(
            press(&mut jump, TEXT, Key::Escape),
            Reaction::Handled(vec![JumpEffect::Stop])
        );
    }

    #[test]
    fn ctrl_c_stops() {
        let mut jump = whole();
        let input = KeyInput {
            key: Key::Char('c'),
            modifier: Modifier::Control,
            at: Millis(0),
        };
        assert_eq!(
            jump.handle(input, &StringText::new(TEXT.to_string())),
            Reaction::Handled(vec![JumpEffect::Stop])
        );
    }

    #[test]
    fn app_shortcuts_pass_through_and_keep_jumping() {
        let mut jump = whole();
        typed(&mut jump, TEXT, "be");
        let input = KeyInput {
            key: Key::Char('w'),
            modifier: Modifier::Primary,
            at: Millis(0),
        };
        assert_eq!(
            jump.handle(input, &StringText::new(TEXT.to_string())),
            Reaction::PassThrough
        );
        assert_eq!(labels(&jump).len(), 3);
    }

    #[test]
    fn upper_and_lower_case_are_told_apart() {
        let mut jump = whole();
        assert_eq!(
            typed(&mut jump, TEXT, "B"),
            [JumpEffect::NotFound("B".into())]
        );
    }

    #[test]
    fn many_matches_get_two_character_labels() {
        let text = "ab ".repeat(40);
        let mut jump = PreviewJump::new(seen(0..text.len()));
        typed(&mut jump, &text, "ab");
        let shown = jump.shown();
        let two = shown
            .iter()
            .find_map(|target| match target.label {
                Some(Label::Two(head, second)) => Some((target.range.start, head, second)),
                _ => None,
            })
            .expect("2 文字のラベルがない");
        let (start, head, second) = two;
        assert_eq!(
            typed(&mut jump, &text, &head.to_string()),
            [JumpEffect::Redraw]
        );
        assert_eq!(
            typed(&mut jump, &text, &second.to_string()),
            [JumpEffect::Jump(start)]
        );
    }
}
