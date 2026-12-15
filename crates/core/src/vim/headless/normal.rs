//! `:norm キー` と `:g/pattern/norm キー`（[`VimEffect::RunNormal`]）: 行ごとに、Vim にキーを押す（Neovim の
//! `:normal`）。
//!
//! キーは打ったキーと同じく [`HeadlessEditor::dispatch`] で Vim に渡し、依頼を当てる。Vim が受けなかった文字（Insert
//! モードで打つ文字）は、エディタの打鍵として入れる。押している間は Vim に知らせておき
//! （[`crate::vim::Vim::normal_keys_started`]）、押したキーをマクロの記録に入れず、開いたコマンドラインを呼ぶ側に
//! 見せない。

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::TextSource as _;
use crate::vim::{Event, KeptJumps, NormalLines, Reaction, VimEffect};

use super::{Dispatched, Handled, HeadlessEditor, NormalKeys, Taken};

/// `:norm` が押したキー 1 つのあと、その行の残りのキーを押すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// 続けて押す
    Continue,
    /// キーが失敗した・止めた（Neovim と同じく、その行の残りのキーは押さない）
    Stop,
}

impl HeadlessEditor {
    /// `:norm キー`。各行で `{行}G0` のあとにキー `keys` を時刻 `now` に押し、最後に Esc で抜ける（範囲がなければ
    /// 今のカーソルで押す）。キーで行が増えたり減ったりするので、その分だけ次の行をずらす（`lines` は昇順）。
    ///
    /// 元に戻す履歴では、全部の行の変更を 1 段にする（中の `u` は、それまでのこの段の変更を戻し、そのあとの変更を
    /// 新しい段にする。Neovim と同じ）。キーが失敗したら（モーションが動けない・戻す段がない）・止めたら
    /// （[`super::Editing::Blocked`]）、その行の残りのキーは押さず、次の行へ進む（Neovim と同じ）。
    ///
    /// キーでコマンドライン（`:` `/` `?`）を開いたら、その行の残りのキーはその入力で、本文には入れない。行のキーが
    /// 終わっても開いていれば取りやめる（Neovim と同じ。確定する Enter は入らない）。
    ///
    /// `:g` から頼まれたら（`global_jumps`）、押したキーの飛ぶ移動は覚えず、押し終えたら `global_jumps` の `''` と
    /// ジャンプリストに戻す。その `''` は、最初の行の最初のコマンドを打ち終えたときに決める（Neovim と同じ）。
    ///
    /// 押し終えたら [`Event::NormalKeysFinished`] を渡す（`Ctrl-O` で打った `:norm` なら、ここで Insert モードへ戻る）。
    /// 当てなかった依頼は `requests` に足す。どれかのキーを止めたら [`NormalKeys::Blocked`]
    pub(super) fn run_normal(
        &mut self,
        lines: &NormalLines,
        keys: &str,
        mut global_jumps: Option<KeptJumps>,
        now: Millis,
        requests: &mut Vec<VimEffect>,
    ) -> NormalKeys {
        let mut refused = NormalKeys::Pressed;
        let mut shift: isize = 0;
        self.buffer.history_mut().begin_group();
        self.vim.normal_keys_started();
        let starts: Vec<Option<usize>> = match lines {
            NormalLines::Cursor => vec![None],
            NormalLines::Starts(lines) => lines.iter().copied().map(Some).collect(),
        };
        for line in starts {
            let before = self.buffer.text().line_count();
            if let Some(line) = line {
                let Some(target) = line.checked_add_signed(shift) else {
                    break;
                };
                if target >= before {
                    break;
                }
                // 行頭へ動く `G` は、飛ぶ移動として覚えない（Neovim は `:norm` の行へカーソルを置くだけ）
                let kept = self.vim.kept_jumps();
                for ch in format!("{}G0", target + 1).chars() {
                    self.press_normal_key(ch, now, &mut refused, requests);
                }
                self.vim.restore_jumps(kept);
            }
            for ch in keys.chars() {
                let next = self.press_normal_key(ch, now, &mut refused, requests);
                self.settle_global_jump(global_jumps.as_mut());
                // 開いたコマンドラインには Enter が届かないので、残りのキーは打たずに下で取りやめる
                if next == Next::Stop || self.vim.command_line().is_some() {
                    break;
                }
            }
            requests.extend(self.cancel_command_line());
            let escape = KeyInput::plain(Key::Escape, now);
            if let Ok(dispatched) = self.dispatch(Event::Key(escape)) {
                requests.extend(dispatched.handled.requests);
            }
            // 打ちかけ・Insert モードのまま行のキーが終わったら、Esc で最初のコマンドを終える
            self.settle_global_jump(global_jumps.as_mut());
            // `c)` などで Insert モードを抜けたあとの `''` は、次の行へ動く前のここで決める（Neovim は抜けたときに決める）
            let cursor = self.shown_cursor();
            self.vim.settle_jump(self.buffer.text(), cursor);
            let after = self.buffer.text().line_count();
            shift += isize::try_from(after).unwrap_or(isize::MAX)
                - isize::try_from(before).unwrap_or(isize::MAX);
        }
        if let Some(kept) = global_jumps {
            self.vim.restore_jumps(kept);
        }
        requests.extend(self.handle(Event::NormalKeysFinished).requests);
        self.buffer.history_mut().end_group();
        refused
    }

    /// `:norm` のキー `ch` を時刻 `now` に押す。Vim が受けなければ、エディタの打鍵として入れる（Insert モードの文字）。
    /// 止めたら `refused` を [`NormalKeys::Blocked`] にする（中で走った `:norm` のキーを止めたときも）。当てなかった
    /// 依頼は `requests` に足す
    fn press_normal_key(
        &mut self,
        ch: char,
        now: Millis,
        refused: &mut NormalKeys,
        requests: &mut Vec<VimEffect>,
    ) -> Next {
        let input = KeyInput::plain(Key::Char(ch), now);
        let Ok(Dispatched {
            handled:
                Handled {
                    reaction,
                    requests: handled,
                },
            failed,
            normal,
        }) = self.dispatch(Event::Key(input))
        else {
            *refused = NormalKeys::Blocked;
            return Next::Stop;
        };
        requests.extend(handled);
        // 中で走った `:norm`（マクロの中の `:norm`）のキーを止めても、この行は続ける
        if normal == NormalKeys::Blocked {
            *refused = NormalKeys::Blocked;
        }
        match reaction {
            Reaction::Handled(_) if failed => Next::Stop,
            Reaction::Handled(_) => Next::Continue,
            Reaction::PassThrough => {
                if self.type_in_editor(Key::Char(ch), Modifier::None, None, requests)
                    == Taken::Blocked
                {
                    *refused = NormalKeys::Blocked;
                }
                Next::Continue
            }
        }
    }

    /// `:g/pattern/norm` のキーで 1 つのコマンドを打ち終えていたら、押し終えたあとに戻す `''`（`global_jumps`）を
    /// 今のカーソルで決める（決めるのは最初の 1 度だけ。Neovim の `checkpcmark`）
    fn settle_global_jump(&self, global_jumps: Option<&mut KeptJumps>) {
        if let Some(kept) = global_jumps
            && self.vim.ended_command()
        {
            kept.settle(self.buffer.text(), self.shown_cursor());
        }
    }
}
