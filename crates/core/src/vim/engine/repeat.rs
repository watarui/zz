//! `.` の記録と繰り返し
//!
//! Normal / Visual モードで入力途中のキーがないところからキーを記録し、テキストを変えたら直前の変更として残す。
//! Insert モードに入ったなら、抜けるときに入力した文字列も加える。`.` は記録したキーを処理し直す。
//! Visual モードの選択に当てた変更は、選択を作ったキーから残す。打ち直せない選択（`gv`・マウスなど）なら、同じ大きさを
//! 選び直すキーを頭に足す（[`Step::record_visual_selection`]）。

use std::borrow::Cow;
use std::ops::Range;

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::history::{
    CursorAfter, CursorBefore, EditHistory, EmptyLastLine, SavedLines, TextPatch,
};
use crate::text::{StringText, TextSource};
use crate::vim::Vim;
use crate::vim::effect::{CommandLineKind, Reaction, VimEffect};
use crate::vim::input::{Event, SelectionHead, View, Viewport, Wrap};
use crate::vim::placed_cursors::{FollowedEdit, followed};
use crate::vim::state::{
    ChangeRecording, CommandLine, Inserted, LastChange, Mode, ReplayStep, VisualKeys,
};
use crate::vim::text::VimText;

use super::Step;
use super::insert::untouched_indent;
use super::line_undo::save_line_before_inserting;
use super::read_only::type_inserted;

/// `before` と `after` の違う所: `before` の中の範囲と、そこに入る `after` の文字列（前後の同じ所を除く。文字の境界に合わせる）
pub(in crate::vim) fn changed_span<'b>(before: &str, after: &'b str) -> (Range<usize>, &'b str) {
    let mut prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    // 同じ所が文字の途中で終わるなら、その文字の先頭のバイトは両方に同じものがあるので、`after` も
    // 同じ位置で文字の途中になる（`before` だけ見ればよい）
    while !before.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let room = before.len().min(after.len()) - prefix;
    let mut suffix = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    // 後ろも同じく、同じ所の先頭が文字の途中なら両方とも文字の途中
    while !before.is_char_boundary(before.len() - suffix) {
        suffix -= 1;
    }
    (
        prefix..before.len() - suffix,
        &after[prefix..after.len() - suffix],
    )
}

/// 依頼の中の置き換え（範囲と入れる文字列。並んだ順）
pub(super) fn replacements(effects: &[VimEffect]) -> Vec<(Range<usize>, &str)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            VimEffect::Replace { range, text, .. } => Some((range.clone(), text.as_str())),
            _ => None,
        })
        .collect()
}

/// `from` にあったカーソルの、依頼を当てたあとの所（[`Replay::apply`] と同じく、動かした所・選んだ範囲の頭・
/// 置き換えた所の後ろ）
pub(super) fn cursor_after(effects: &[VimEffect], from: usize) -> usize {
    effects.iter().fold(from, |cursor, effect| match effect {
        VimEffect::MoveCursor(offset) => *offset,
        VimEffect::Select(range) => range.start,
        VimEffect::Replace { range, text, .. } => range.start + text.len(),
        _ => cursor,
    })
}

/// 記録したキーの頭の回数を `count` に差し替える（`3dw` を `5.` で繰り返すと `5dw`）。Visual モードの変更
/// （記録は選択を作るキーから始まる）は、差し替えずに頭に足す（Neovim 0.13 と同じ。`3vld` を `2.` で `23vld`、
/// 同じ大きさを選び直す `1vd` を `2.` で `21vd`）。
///
/// 記録は入力途中のキーがないところから始まり、テキストを変えたものだけが残る。`0` だけでは
/// 行頭へ動くだけで変更にならないので、記録が `0` で始まることはなく、頭の数字はいつも回数。
fn with_count(keys: &[KeyInput], count: usize, at: Millis) -> Vec<KeyInput> {
    let digits = if enters_visual(keys) {
        0
    } else {
        keys.iter().take_while(|key| is_digit(key)).count()
    };
    let rest = &keys[digits..];
    count
        .to_string()
        .chars()
        .map(|digit| KeyInput::plain(Key::Char(digit), at))
        .chain(rest.iter().copied())
        .collect()
}

/// 記録した変更 `keys` が、Visual モードに入るキー（`v` `V` `Ctrl-V` `gn` `gN`）から始まるか（頭の回数と
/// レジスタ `"x` のあと）。Normal モードの変更は、これらのキーから始まらない
fn enters_visual(keys: &[KeyInput]) -> bool {
    match command_keys(keys) {
        [first, ..] if first.key == Key::Char('v') => true,
        [first, ..] if first.key == Key::Char('V') => first.modifier == Modifier::None,
        [first, second, ..] => {
            first.key == Key::Char('g')
                && first.modifier == Modifier::None
                && matches!(second.key, Key::Char('n' | 'N'))
                && second.modifier == Modifier::None
        }
        _ => false,
    }
}

/// コマンドのキー `keys` のうち、コマンドそのもののキー（頭の回数とレジスタ `"x` のあと）
fn command_key(keys: &[KeyInput]) -> Option<KeyInput> {
    command_keys(keys).first().copied()
}

/// `keys` から頭の回数とレジスタ `"x` を除いたもの
fn command_keys(keys: &[KeyInput]) -> &[KeyInput] {
    let mut rest = keys;
    loop {
        match rest {
            [key, more @ ..] if is_digit(key) => rest = more,
            [quote, _, more @ ..] if quote.key == Key::Char('"') => rest = more,
            _ => return rest,
        }
    }
}

fn is_digit(key: &KeyInput) -> bool {
    matches!(key.key, Key::Char(ch) if ch.is_ascii_digit()) && key.modifier == Modifier::None
}

/// 番号のレジスタ（`"1`〜`"8`）を前に付けた変更を `.` で繰り返すときは、次の番号のレジスタを使う
/// （`"1p..` は `"2p` `"3p` を貼る。`"9` はそのまま。Vim と同じ）。前に付けたレジスタは、記録の頭の回数のあとにある。
/// Visual モードの変更（記録は選択を作るキーから始まる）では進めない（Neovim 0.13 の `.` は、選択のキーのあとの
/// レジスタを読み替えない）
fn next_numbered(keys: &mut [KeyInput]) {
    if enters_visual(keys) {
        return;
    }
    let start = keys.iter().take_while(|key| is_digit(key)).count();
    if let Some([quote, name, ..]) = keys.get_mut(start..)
        && quote.key == Key::Char('"')
        && quote.modifier == Modifier::None
        && name.modifier == Modifier::None
        && let Key::Char(digit @ '1'..='8') = name.key
        && let Some(next) = char::from_u32(u32::from(digit) + 1)
    {
        name.key = Key::Char(next);
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Normal モードの `.`（回数のほかに入力途中のキーがないとき）なら、直前の変更を繰り返して true
    pub(super) fn repeat_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let pending = self.vim.pending;
        let is_repeat = matches!(self.vim.mode, Mode::Normal)
            && !control
            && key == Key::Char('.')
            && pending.operator.is_none()
            && pending.continuation.is_none();
        if is_repeat {
            self.vim.pending.count = None;
            let finished = self.repeat_last_change(pending.count, input);
            // 繰り返した変更も、置いたカーソルのそれぞれで繰り返す（選択のキーで失敗したら、変更を終えていないので
            // 繰り返さない）
            self.finished_change = finished && self.vim.memory.last_change.is_some();
        }
        is_repeat
    }

    /// 変更を `.` で繰り返せるよう、Normal / Visual モードで入力途中のキーがないところからキーを記録する。
    /// Visual モードに入ったキーから記録を続けているなら（[`VisualKeys::Typed`]）、Visual モードのコマンドは
    /// 記録に足していく（今のコマンドの始まりを覚える）
    pub(super) fn record_key(&mut self, key: Key, control: bool, input: KeyInput) {
        if self.vim.pending.is_idle() {
            match (&self.vim.mode, &mut self.vim.memory.recording) {
                (
                    Mode::Visual(_),
                    Some(ChangeRecording {
                        keys,
                        visual_keys: VisualKeys::Typed { command },
                        ..
                    }),
                ) => *command = keys.len(),
                (Mode::Normal | Mode::Visual(_), recording) => {
                    *recording = Some(ChangeRecording::default());
                }
                _ => {}
            }
        }
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.keys.push(KeyInput {
                key,
                modifier: if control {
                    Modifier::Control
                } else {
                    Modifier::None
                },
                at: input.at,
            });
        }
    }

    /// 選択に当てた変更の記録の頭に、同じ大きさを選び直すキー `1v` を足す（Neovim 0.13 と同じ。回数付きの `v` は、
    /// 当てた選択の大きさ [`crate::vim::state::Reselect`] を選び直す）。選択を作ったキーを記録に残しているなら
    /// （[`VisualKeys::Typed`]）、記録はもう選択のキーから始まっている
    pub(super) fn record_visual_selection(&mut self, at: Millis) {
        if let Some(recording) = &mut self.vim.memory.recording
            && recording.visual_keys == VisualKeys::SameSize
        {
            let keys = ['1', 'v'].map(|ch| KeyInput::plain(Key::Char(ch), at));
            recording.keys.splice(0..0, keys);
        }
    }

    /// Normal モードのキー（`v` `V` `Ctrl-V` `gn`）で Visual モードに入った: ここから選択を作るキーを記録に残す
    /// （[`VisualKeys::Typed`]。記録はこのキーと、前に打った回数から始まっている）
    pub(super) fn keep_visual_keys(&mut self) {
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.visual_keys = VisualKeys::Typed {
                command: recording.keys.len(),
            };
        }
    }

    /// 打ち直せないもの（`gv`・マウス・ラベルジャンプ・画面送り・マクロ）で選択を作った・変えた: `.` は同じ大きさを
    /// 選び直す（[`VisualKeys::SameSize`]。Neovim の `1v`）
    pub(super) fn reselect_same_size(&mut self) {
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.visual_keys = VisualKeys::SameSize;
        }
    }

    /// Visual モードのまま、選択を変えるコマンドを打ち終えた（入力途中のキーがない）: 選択を作るキーを残している
    /// 記録（[`VisualKeys::Typed`]）から、`.` で打ち直さないものを外す。Neovim 0.13 と同じく、
    ///
    /// - 鳴らして（エラーの知らせを出さずに失敗して）カーソルが動かなかったコマンドは外す（`v` の行で `vj` の `j`）。
    ///   エラーの知らせを出したもの（見つからない `n`）は残し、打ち直したときにまた失敗する
    /// - マクロのキー（`q` `@`）は外す。画面送りのキー（`Ctrl-D` など）も、選択を動かさなければ外す
    /// - マクロ・画面送りで選択が動いた、ラベルジャンプを始めたなら、同じ大きさで選び直す
    ///
    /// `head_before` はキーを打つ前のカーソル、`out_from` はこのキーの依頼が始まる所
    pub(super) fn finish_visual_command(&mut self, head_before: usize, out_from: usize) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if !self.vim.pending.is_idle() {
            return;
        }
        if self.vim.label_jump.is_some() {
            self.reselect_same_size();
            return;
        }
        let errored = self.out[out_from..]
            .iter()
            .any(|effect| matches!(effect, VimEffect::Notify(notice) if notice.is_error()));
        let beeped = self.vim.failed && !errored;
        let moved = visual.head != head_before;
        let Some(recording) = &mut self.vim.memory.recording else {
            return;
        };
        let VisualKeys::Typed { command } = recording.visual_keys else {
            return;
        };
        let unretyped = recording
            .keys
            .get(command..)
            .and_then(command_key)
            .is_some_and(|key| {
                matches!(
                    (key.key, key.modifier),
                    (Key::Char('q' | '@'), Modifier::None)
                        | (
                            Key::Char('d' | 'u' | 'f' | 'b' | 'e' | 'y'),
                            Modifier::Control
                        )
                )
            });
        match (unretyped, moved) {
            (true, true) => recording.visual_keys = VisualKeys::SameSize,
            (true, false) => recording.keys.truncate(command),
            (false, false) if beeped => recording.keys.truncate(command),
            (false, _) => {}
        }
    }

    /// Visual モードから開いたコマンドライン（`line`）を閉じた（`submitted` なら確定した）あと: 選択を作るキーを
    /// 残している記録（[`VisualKeys::Typed`]）で、検索で選択を広げたなら打った文字と Enter を残す（確定したときに
    /// 足してある）。見つからずに動かなかった検索と、取り消したコマンドラインは外す。Ex コマンドで Visual モードを
    /// 抜けたなら、`.` で繰り返す変更ではないので記録を捨てる
    pub(super) fn finish_visual_command_line(&mut self, line: &CommandLine, submitted: bool) {
        let Some(opened) = line.visual else {
            return;
        };
        let current = self.vim.mode.visual();
        let memory = &mut self.vim.memory;
        let Some(recording) = &mut memory.recording else {
            return;
        };
        let VisualKeys::Typed { command } = recording.visual_keys else {
            return;
        };
        match current {
            Some(visual) if submitted && visual.head != opened.head => {}
            Some(_) => recording.keys.truncate(command),
            None => memory.recording = None,
        }
    }

    /// キーを処理したあと、記録中の変更を確定するか捨てる
    pub(super) fn finish_recording(&mut self) {
        let memory = &mut self.vim.memory;
        let Some(recording) = &memory.recording else {
            return;
        };
        match self.vim.mode {
            Mode::Normal if self.vim.pending.is_idle() => {
                // 何も変えない変更（やり直せる段を捨てただけ）も、`.` で繰り返す
                let changed = recording.operated
                    || self.out.iter().any(|effect| {
                        matches!(effect, VimEffect::Replace { .. } | VimEffect::DropRedo)
                    });
                if changed {
                    memory.last_change = Some(LastChange {
                        keys: recording.keys.clone(),
                        pieces: Vec::new(),
                        inserted: None,
                    });
                    self.finished_change = !recording.resumed;
                }
                memory.recording = None;
            }
            // 入力途中のキーがある間（`d2` `V3>` の `3`）と、Insert・置換モードを抜けるまでは記録を続ける。
            // Visual モードで入力途中のキーがないときの記録は、次のキーが作り直すか、選択を作るキーとして続ける
            // （[`Self::record_key`]）。オペレータのあとの検索（`d/foo`）も、確定するまで続ける（打った文字は
            // 確定したときに足す）。選択を作るキーを残しているなら、Visual モードから開いたコマンドラインも、
            // 閉じるまで続ける（[`Self::finish_visual_command_line`]）
            Mode::Normal
            | Mode::Insert(_)
            | Mode::Replace(_)
            | Mode::Visual(_)
            | Mode::CommandLine(CommandLine {
                prompt: CommandLineKind::SearchForward | CommandLineKind::SearchBackward,
                operator: Some(_),
                ..
            }) => {}
            Mode::CommandLine(CommandLine {
                visual: Some(_), ..
            }) if matches!(recording.visual_keys, VisualKeys::Typed { .. }) => {}
            Mode::CommandLine(_) => memory.recording = None,
        }
    }

    /// Insert モードを抜けるときに、記録中の変更に入力した文字列を加えて確定する。入力したものは `".` にも覚える。
    /// 置いたカーソルのそれぞれで繰り返せる変更を確定したなら true（Insert モードの途中で動いたあとの記録は、
    /// 確定しても false）
    pub(super) fn record_inserted_text(&mut self, end: usize) -> bool {
        let recording = self.vim.memory.recording.take();
        let unrecorded = recording.is_none();
        let Some(ChangeRecording {
            keys,
            insert_start: Some(start),
            pieces,
            resumed,
            ..
        }) = recording
        else {
            // `.` の記録がない入力（オペレータのあとの検索 `c/foo<CR>` から入った）も、`".` には入力の始まりから
            // 覚える。記録があって始まりがない（`Ctrl-O` から戻ってまだ何も打っていない。`Ctrl-R` で貼っただけも）
            // なら、`".` は前のまま
            if unrecorded
                && let Mode::Insert(insert) = &self.vim.mode
                && let Some(start) = insert.start
            {
                self.vim.memory.last_inserted = Some(Inserted {
                    text: self.text.substring(start..end),
                    ..Inserted::default()
                });
            }
            return false;
        };
        // 範囲が逆さま・テキストの外なら空になる（`slice` が切り詰める）
        let inserted = self.text.substring(start..end);
        self.vim.memory.last_inserted = Some(Inserted {
            pieces: pieces.clone(),
            text: inserted.clone(),
        });
        self.vim.memory.last_change = Some(LastChange {
            keys,
            pieces,
            inserted: Some(inserted),
        });
        !resumed
    }

    /// Insert モードの `Ctrl-R` で貼る（`keys` は `Ctrl-R` からレジスタの名前まで）前: `.` の記録に、ここまでに打った
    /// 文字列（入力の始まりから `cursor` まで）と貼るキーを足す。貼ったあとで、入力の始まりを貼ったものの後ろへ
    /// 置き直す（[`Self::restart_recorded_insert`]）。`Ctrl-O` から戻ってまだ何も打っていなければ、このキーから
    /// 残す（[`Self::start_typing`]。Neovim と同じ）。ただし `Ctrl-R` で貼るときは、呼ぶ側が先に
    /// [`Self::insert_recorded`] で確かめる
    pub(super) fn record_insert_keys(&mut self, cursor: usize, keys: &[KeyInput]) {
        let Some(ChangeRecording {
            insert_start,
            pieces,
            ..
        }) = &mut self.vim.memory.recording
        else {
            return;
        };
        let start = *insert_start.get_or_insert(cursor);
        pieces.push(ReplayStep::Typed(self.text.substring(start..cursor)));
        pieces.extend(keys.iter().copied().map(ReplayStep::Key));
    }

    /// `.` の記録が、入力を残し始めているか（`Ctrl-O` から戻ったか、Insert モードの中で動いたあと、まだ何も
    /// 打っていなければ false。[`Self::start_typing`]）
    pub(super) fn insert_recorded(&self) -> bool {
        matches!(
            self.vim.memory.recording,
            Some(ChangeRecording {
                insert_start: Some(_),
                ..
            })
        )
    }

    /// `.` の記録で、入力の始まりがまだなければ（`Ctrl-O` から戻ってまだ何も打っていない。
    /// [`Self::start_typing`]）`at` にする（`Ctrl-R` で打ったように入れる前）
    pub(super) fn start_recorded_insert(&mut self, at: usize) {
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start.get_or_insert(at);
        }
    }

    /// `.` の記録で、入力の始まりを `at` に置き直す（`Ctrl-R` で貼ったものの後ろ・`Ctrl-T` `Ctrl-D` のあと）
    pub(super) fn restart_recorded_insert(&mut self, at: usize) {
        if let Some(ChangeRecording {
            insert_start: Some(start),
            ..
        }) = &mut self.vim.memory.recording
        {
            *start = at;
        }
    }

    /// `.`: 記録したキーを、テキストに当てながら順に処理し直す。
    /// 回数を付けたら、元の回数の代わりに使う（`s<Esc>2.` は `2s`、`ix<Esc>3.` は `3ix<Esc>`。Vim と同じ）。
    /// 番号のレジスタは次の番号にする（[`next_numbered`]。繰り返した変更が直前の変更になるので、続けて `.` を
    /// 打てば番号が進む）。
    ///
    /// キーごとに前のキーの編集を当てたテキストが要るので、ここだけはテキストを写す。
    /// 選択のキーで失敗して止まったら false
    fn repeat_last_change(&mut self, count: Option<usize>, input: KeyInput) -> bool {
        let retyping = std::mem::replace(&mut self.vim.retyping, true);
        let finished = self.retype_last_change(count, input);
        self.vim.retyping = retyping;
        finished
    }

    /// [`Self::repeat_last_change`] の中身（打ち直すキーとして処理する）。選択のキーで失敗したら、Visual モードを
    /// 抜ける（Neovim は打ち直しを捨てたコマンドの終わりで、Visual モードを終える。上下に動くときの列は保つ）
    fn retype_last_change(&mut self, count: Option<usize>, input: KeyInput) -> bool {
        let Some(mut change) = self.vim.memory.last_change.clone() else {
            return true;
        };
        if let Some(count) = count {
            change.keys = with_count(&change.keys, count, input.at);
        }
        next_numbered(&mut change.keys);
        let mut replay = Replay::new(self);
        let (mut effects, _) = retype(self.vim, &mut replay, change, input.at);
        let stopped = self.vim.failed && self.vim.mode.visual().is_some();
        if stopped {
            let desired = self.vim.memory.desired_column;
            let escape = KeyInput::plain(Key::Escape, input.at);
            effects.extend(replay.run(self.vim, Event::Key(escape)));
            self.vim.memory.desired_column = desired;
            self.vim.failed = true;
        }
        self.out.extend(effects);
        !stopped
    }
}

/// 変更 `change` を、写し `replay` の今のカーソルで打ち直す（`.` と、置いたカーソルで繰り返す cascade）。出た依頼
/// （写しに当てたもの）と、どれかのキーが失敗したかを返す。
///
/// キーが失敗したら（鳴らした・エラーの知らせを出した）、残りのキーは打たない（Neovim は鳴らすときとエラーのときに、
/// 打ち直している残りのキーを捨てる）。モードはそのときのまま: 選択のキーで失敗したら Visual モード、読むだけの
/// レジスタへの変更（`".cw`）なら消さずに入力を始めた Insert モードに残る
pub(super) fn retype(
    vim: &mut Vim,
    replay: &mut Replay<'_>,
    change: LastChange,
    at: Millis,
) -> (Vec<VimEffect>, bool) {
    let (mut out, failed) = retype_keys(vim, replay, &change);
    if failed {
        return (out, true);
    }
    let (typed, failed) = retype_insert(vim, replay, change, at);
    out.extend(typed);
    (out, failed)
}

/// [`retype`] の前半: 変更 `change` のキーを打ち直す（Insert モードに入る変更なら、入ったところで止まる）。出た依頼と、
/// どれかのキーが失敗したかを返す
pub(super) fn retype_keys(
    vim: &mut Vim,
    replay: &mut Replay<'_>,
    change: &LastChange,
) -> (Vec<VimEffect>, bool) {
    let mut out = Vec::new();
    // オペレータのあとの検索（`d/foo<CR>`）は、コマンドラインに打った文字をため、Enter で確定する
    // （入力欄は開かない）
    let mut typed = String::new();
    for key in &change.keys {
        if matches!(vim.mode, Mode::CommandLine(_)) {
            match key.key {
                Key::Char(ch) => typed.push(ch),
                Key::Enter => {
                    let submitted = std::mem::take(&mut typed);
                    let effects =
                        replay.run(vim, Event::CommandLineSubmitted(submitted.as_str().into()));
                    out.extend(effects);
                }
                _ => {}
            }
        } else {
            out.extend(replay.run(vim, Event::Key(*key)));
        }
        if vim.failed {
            out.retain(|effect| !matches!(effect, VimEffect::OpenCommandLine(_)));
            return (out, true);
        }
    }
    out.retain(|effect| !matches!(effect, VimEffect::OpenCommandLine(_)));
    (out, false)
}

/// [`retype`] の後半: [`retype_keys`] で Insert モードに入っていたら、入力した文字列を打って抜ける。出た依頼と、
/// 抜けるのに失敗したかを返す
pub(super) fn retype_insert(
    vim: &mut Vim,
    replay: &mut Replay<'_>,
    change: LastChange,
    at: Millis,
) -> (Vec<VimEffect>, bool) {
    let mut out = Vec::new();
    let mut failed = false;
    if matches!(vim.mode, Mode::Insert(_)) {
        let inserted = change.inserted.unwrap_or_default();
        out.extend(type_inserted(vim, replay, &change.pieces, &inserted));
        let escape = KeyInput::plain(Key::Escape, at);
        out.extend(replay.run(vim, Event::Key(escape)));
        failed = vim.failed;
    }
    (out, failed)
}

/// `.` とマクロの再生で、キーごとに依頼を当てていくテキスト（エディタの代わり）。
///
/// キーごとに前のキーの編集を当てたテキストが要るので、テキストを写して持つ（[`ReplayText`]。写すのは 1 度）。
///
/// 折り返し（`wrap`）は始めたときのエディタのもの。段を尋ねるときに行の中身も渡すので、再生の途中で変えた行は
/// 答えが返らず、折り返していない行として動く（[`crate::vim::ScreenRows`]）。
///
/// 再生の中の元に戻す・やり直す（`u` `Ctrl-R`）は、エディタが渡した履歴（[`View::history`]）の写しで、エディタと
/// 同じように当てる（[`Rewind`]）。続きのキーは、戻した後のテキストと、戻した所に置いたカーソルで動く
/// （エディタは依頼を並んだ順に当てるので、続きの編集の位置は戻した後のテキストのもの）。写しのパッチが写しの
/// テキストと合わなければ、そこで再生をやめる（[`Replay::diverged`]。違うテキストの上で続きを当てない）
pub(super) struct Replay<'a> {
    buffer: ReplayText,
    selection: Range<usize>,
    viewport: Viewport,
    wrap: Wrap<'a>,
    /// 行を追うなら、行ごとのタグ（[`Replay::track_lines`]。`:g` が印を付けた行を、編集のあとも見つけるため）
    lines: Option<LineTags>,
    /// エディタが渡した元に戻す履歴（再生を始めたときのテキストに追いついたもの）
    history: Option<&'a EditHistory>,
    /// 再生の中で元に戻す・やり直すを当てた履歴の写し（初めて当てるときに作る）
    rewind: Option<Rewind>,
    /// 写しの履歴にまだ記録していない置き換え（当てた順。エディタが記録するのと同じパッチと、当てる前のカーソル。
    /// 履歴を渡されたときだけ）
    unrecorded: Vec<(TextPatch, CursorBefore)>,
    /// 写しの履歴を作る前に、何も変えない変更をした（[`VimEffect::DropRedo`]。写しを作ったら、やり直せる段を捨てる）
    redo_dropped: bool,
    /// 再生のあいだに置き換えた所の頭のうち、いちばん前（[`Self::coalesce`] がまとめた置き換えをここから始める）
    edited_from: Option<usize>,
    /// 置き換えを当てるたびに、位置を追従させる形（前後の同じ所を除いた変わった所と入れた長さ）にして並べるなら、
    /// その並び（置いたカーソルを追従させるため。[`Self::log_edits`]）
    edits: Option<Vec<FollowedEdit>>,
    /// まとめた置き換えで元に戻す段が保存する行（再生のあいだの置き換えのどれかが範囲の全部を保存したなら、
    /// まとめた範囲の全部）
    saved: SavedLines,
    /// 再生を始めたときのエディタのカーソル
    started_at: usize,
    /// 再生の最初の置き換えの、変える前のカーソル（[`Self::coalesce`] がまとめた置き換えの前に伝える。最初の
    /// 置き換えまではテキストは始めたときのまま）
    first_change_from: Option<usize>,
    /// 預かった、次の置き換えの変える前のカーソル（[`VimEffect::CursorBeforeChange`]。キー 1 つの依頼を当て終えたら
    /// 捨てる）
    change_from: Option<usize>,
    /// 再生を始めたキーで、打ち始めのカーソルが使えた（まだテキストを変えていない）ならその所。再生の中で初めて
    /// 元に戻すときに、それまでの置き換えの段が覚えるカーソルにする（エディタの段も、外のキーを当て終えたときに
    /// そこを覚える。[`VimEffect::CursorBeforeChange`]）
    origin: Option<CursorBefore>,
    /// 元に戻した・やり直したあとにカーソルを置く所（Vim が列を決める前。[`Self::run`] が置く）。あとの依頼で
    /// カーソルが動いたら捨てる
    landing: Option<CursorAfter>,
    /// 元に戻した・やり直したカーソルを決めるときに、終わりの空の行を行に数えるか（Vim が覚えているもの。キーを
    /// 渡すたびに読み直す）
    empty_last_line: EmptyLastLine,
    /// 元に戻す・やり直すを写しで当てられなかった（このあとの依頼は当てず、再生をやめる）
    diverged: bool,
    /// 直前に当てた依頼の中に、戻す（やり直す）段のなかった元に戻す・やり直すがあった（キーの失敗。Neovim と同じく
    /// 再生はそこでやめる。[`Self::run`] が読んで下ろす）
    exhausted: bool,
    /// 直前に渡したキーの依頼で当てた、元に戻す・やり直すの結果（[`Self::run`] が下ろす）
    key_rewinds: KeyRewinds,
}

/// 1 つのキーの依頼で当てた、元に戻す・やり直すの結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyRewinds {
    /// まだ当てていない
    None,
    /// 戻した（やり直した）段がある
    Rewound,
    /// 最初の元に戻す・やり直すに、戻す（やり直す）段がなかった。再生の中の Vim は段の数を知らずに飛ぶ前の位置を
    /// 覚えるので、[`Replay::run`] が取り消す（Neovim は戻す段がなければ覚えない）
    NothingFirst,
}

/// 元に戻す・やり直すの依頼か
fn is_rewind(effect: &VimEffect) -> bool {
    matches!(effect, VimEffect::Undo | VimEffect::Redo)
}

/// 再生の中の元に戻す・やり直すを、履歴の写しで当てた結果
enum Rewound {
    /// 戻した（やり直した）
    Applied,
    /// 戻す（やり直す）段がなかった。テキストは変えない
    Nothing,
    /// 履歴がないか、パッチが今のテキストと合わなかった。テキストは変えない
    Failed,
}

/// 再生の中で元に戻す・やり直すを当てる履歴の写し。
///
/// エディタは、キー 1 つで当てる依頼の全部を 1 段にする区切りを開き、置き換えの依頼を 1 つ当てるたびに、頼んだ
/// 置き換えとして、変える前のカーソルと一緒に記録する（[`TextPatch::replacing`]）。元に戻すのは、それまでの編集を
/// 記録してから（区切りの中の元に戻すは、区切りを開いたまま、あとの編集を新しい段にする。[`EditHistory::undo`]）。
/// 写しも同じパッチを同じ順で記録して戻すので、戻すテキストと、カーソルを置く所がエディタと同じになる
struct Rewind {
    history: EditHistory,
}

#[cfg(test)]
thread_local! {
    /// 再生のテキストとタグで、動かしたり写したり見たり比べたりした量の合計（テストで、行数の 2 乗にならないかを見る）
    static TALLY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// [`TALLY`] のうち、置き換えた所より後ろをその場でずらした量（`memmove`。写したり比べたりするより十分速い）
    static SHIFTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 再生のテキストとタグで、動かしたり写したり見たり比べたりした量を数える（テストのときだけ）
#[cfg(test)]
fn tally(amount: usize) {
    TALLY.with(|tally| tally.set(tally.get() + amount));
}

#[cfg(not(test))]
fn tally(_: usize) {}

/// 置き換えた所より後ろを、その場でずらした量を数える（[`tally`] にも足す。テストのときだけ）
#[cfg(test)]
fn tally_shift(amount: usize) {
    tally(amount);
    SHIFTED.with(|shifted| shifted.set(shifted.get() + amount));
}

#[cfg(not(test))]
fn tally_shift(_: usize) {}

/// 再生で依頼を当てていくテキスト。
///
/// 始めたときのテキストを 1 度だけ写して持ち（`original`）、編集が届いた所までを頭（`head`）に写して編集する。
/// まだ編集が届いていない後ろ（残り）は、始めたときのテキストのまま `original` から読む。`:g` は印の行の順に
/// 編集するので、編集はいつも頭の終わりの近くに当たり、編集のたびに動かすのは頭の終わりまでの数行だけになる
/// （全体を 1 つの String に持つと、編集のたびに後ろの全部を動かし、印の行の数 × テキストの大きさの時間になる）。
///
/// 頭は、空か、`original` の行頭 `moved` の手前の改行で終わる（編集は頭の最後の改行より前にしか当てない）。
/// `moved` が `original` の終わりなら、頭がテキストの全部
struct ReplayText {
    original: StringText,
    /// 頭へ写した所の終わり（`original` の行頭か終わり）
    moved: usize,
    /// `moved` の行（`original` の行番号。残りの最初の行）
    moved_line: usize,
    head: StringText,
    /// 始めたときと同じだと分かっている、頭と終わりのバイト数（[`Self::changed_span`] は、この外を比べない）
    unchanged: Unchanged,
}

/// 再生を始めたときのテキストと同じだと分かっている所: 前から `prefix` バイトと、後ろの `suffix` バイト。
/// 置き換えた範囲の前は動かず、後ろは終わりからの距離が変わらないので、置き換えた範囲の頭と、終わりからの距離の
/// いちばん小さいものまで
#[derive(Debug, Clone, Copy)]
struct Unchanged {
    prefix: usize,
    suffix: usize,
}

impl Unchanged {
    /// 長さ `len` のテキストの `range` を置き換えた
    fn replaced(&mut self, range: &Range<usize>, len: usize) {
        self.prefix = self.prefix.min(range.start);
        self.suffix = self.suffix.min(len - range.end);
    }
}

impl ReplayText {
    fn new(text: String) -> Self {
        let len = text.len();
        tally(len);
        let original = StringText::new(text);
        // 空のテキストは、はじめから全部が頭
        let moved_line = if len == 0 { original.line_count() } else { 0 };
        Self {
            original,
            moved: 0,
            moved_line,
            head: StringText::new(String::new()),
            unchanged: Unchanged {
                prefix: len,
                suffix: len,
            },
        }
    }

    /// 全部を頭へ写したか（頭がテキストの全部）
    fn all_moved(&self) -> bool {
        self.moved == self.original.len()
    }

    /// 頭にある、改行で終わる行の数（全部を写していなければ、残りの最初の行の今の行番号）
    fn head_lines(&self) -> usize {
        self.head.line_count() - 1
    }

    /// 頭を、今のテキストの `end` のある行の改行の後ろまで広げる（その行が最後の行なら全部）。返すのは、頭へ写した
    /// 行（`original` の行番号）
    fn reach(&mut self, end: usize) -> Range<usize> {
        let end = end.min(self.len());
        if self.all_moved() || end < self.head.len() {
            return self.moved_line..self.moved_line;
        }
        let from = self.moved_line;
        let line = self.original.line_of(end - self.head.len() + self.moved);
        let count = self.original.line_count();
        let to = if line + 1 < count {
            self.original.line_start(line + 1)
        } else {
            self.original.len()
        };
        let moved = self
            .original
            .as_str()
            .get(self.moved..to)
            .unwrap_or_default();
        tally(moved.len());
        let len = self.head.len();
        self.head.replace(len..len, moved);
        self.moved = to;
        self.moved_line = if self.all_moved() { count } else { line + 1 };
        from..self.moved_line
    }

    /// `range` を `text` に置き換える（[`StringText::replace`] と同じく、範囲は末尾と文字の境界に丸める）。
    /// 行を追うなら、置き換える行は先に [`Self::reach`] で頭へ写して、タグも写しておく（ここでも写すが、写した行は
    /// 返さない）
    fn replace(&mut self, range: &Range<usize>, text: &str) {
        self.reach(range.end);
        let end = self.floor_char_boundary(range.end);
        let start = self.floor_char_boundary(range.start.min(end));
        self.unchanged.replaced(&(start..end), self.len());
        tally_shift(self.head.len() - end);
        tally(text.len());
        self.head.replace(start..end, text);
    }

    /// 全部を頭へ写した今のテキストを `after` にする（元に戻す・やり直す。`range` は違う所。[`changed_span`]）
    fn rewound(&mut self, after: StringText, range: &Range<usize>) {
        self.unchanged.replaced(range, self.head.len());
        self.head = after;
    }

    fn floor_char_boundary(&self, offset: usize) -> usize {
        let mut at = offset.min(self.len());
        while !self.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// まだ編集が届いていない残り（始めたときのテキストのまま）
    fn rest(&self) -> &str {
        self.original.as_str().get(self.moved..).unwrap_or_default()
    }

    /// 今のテキストの `range` のバイトを、頭の分と残りの分に分けて（範囲は文字の境界でなくてよい）
    fn bytes(&self, range: Range<usize>) -> (&[u8], &[u8]) {
        let (head, rest) = (self.head.as_str().as_bytes(), self.rest().as_bytes());
        let split = head.len();
        let in_rest = |at: usize| at.saturating_sub(split).min(rest.len());
        (
            head.get(range.start.min(split)..range.end.min(split))
                .unwrap_or_default(),
            rest.get(in_rest(range.start)..in_rest(range.end))
                .unwrap_or_default(),
        )
    }

    /// 始めたときのテキストと今のテキストの違う所（`changed_span(始めたとき, 今)` と同じもの）: 始めたときの
    /// テキストの中の範囲と、今のテキストでその代わりになる所の終わり。
    ///
    /// 外枠（[`Unchanged`]）の外は同じと分かっているので比べない。比べ方は [`changed_span`] と同じ（前から同じ所を
    /// 数えてから、残りの長さを越えずに後ろから数え、どちらも文字の途中なら戻す）
    fn changed_span(&self) -> (Range<usize>, usize) {
        let before = self.original.as_str();
        let (before_len, after_len) = (before.len(), self.len());
        let known = self.unchanged.prefix.min(before_len).min(after_len);
        let (head, rest) = self.bytes(known..after_len);
        let mut prefix = known
            + before.as_bytes()[known..]
                .iter()
                .zip(head.iter().chain(rest))
                .take_while(|(a, b)| a == b)
                .count();
        while !before.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let room = before_len.min(after_len) - prefix;
        let known = self.unchanged.suffix.min(room);
        let (head, rest) = self.bytes(0..after_len - known);
        let mut suffix = known
            + before.as_bytes()[..before_len - known]
                .iter()
                .rev()
                .zip(head.iter().chain(rest).rev())
                .take(room - known)
                .take_while(|(a, b)| a == b)
                .count();
        while !before.is_char_boundary(before_len - suffix) {
            suffix -= 1;
        }
        (prefix..before_len - suffix, after_len - suffix)
    }
}

impl TextSource for ReplayText {
    fn len(&self) -> usize {
        self.head.len() + self.original.len() - self.moved
    }

    fn line_count(&self) -> usize {
        if self.all_moved() {
            return self.head.line_count();
        }
        self.head_lines() + self.original.line_count() - self.moved_line
    }

    fn line_start(&self, line: usize) -> usize {
        if self.all_moved() || line < self.head_lines() {
            return self.head.line_start(line);
        }
        let line = line - self.head_lines() + self.moved_line;
        self.head.len() + self.original.line_start(line) - self.moved
    }

    fn line_of(&self, offset: usize) -> usize {
        if self.all_moved() || offset < self.head.len() {
            return self.head.line_of(offset);
        }
        let line = self.original.line_of(offset - self.head.len() + self.moved);
        self.head_lines() + line - self.moved_line
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        if self.all_moved() || line < self.head_lines() {
            return self.head.line(line);
        }
        self.original
            .line(line - self.head_lines() + self.moved_line)
    }

    fn slice(&self, range: Range<usize>) -> String {
        let end = self.floor_char_boundary(range.end);
        let start = self.floor_char_boundary(range.start.min(end));
        let (head, rest) = self.bytes(start..end);
        // 文字の境界で切り、頭と残りの境目は行頭なので、どちらも文字の並び
        let mut text = String::with_capacity(end - start);
        text.push_str(std::str::from_utf8(head).unwrap_or_default());
        text.push_str(std::str::from_utf8(rest).unwrap_or_default());
        text
    }

    fn whole(&self) -> Cow<'_, str> {
        if self.all_moved() {
            Cow::Borrowed(self.head.as_str())
        } else if self.moved == 0 {
            Cow::Borrowed(self.original.as_str())
        } else {
            Cow::Owned(self.slice(0..self.len()))
        }
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        if self.all_moved() || offset < self.head.len() {
            return self.head.is_char_boundary(offset);
        }
        self.rest().is_char_boundary(offset - self.head.len())
    }
}

/// 行ごとのタグ。置き換えで変わった行のかたまりだけを比べて、変わらなかった行のタグを引き継ぐ
/// （Vim が行に付けた印を、行の追加・削除に合わせて動かすのと同じ役目）。タグは、行を追い始めたときの行番号。
///
/// 持つのは [`ReplayText`] の頭の行のタグだけ。残りの行は変えていないので、タグは追い始めたときの行番号のまま
/// （残りの最初の行のタグが `moved`）。追い始めたときの行のタグは、いつも行の順に並ぶ（置き換えは残すタグの順を
/// 変えず、足した行には追い始めたときの行の数より大きいタグを付ける）
struct LineTags {
    /// 頭の行のタグ（行番号の順）
    tags: Vec<usize>,
    next: usize,
    /// 追い始めたときの行の数（これより小さいタグが、そのときの行のもの）
    lines: usize,
    /// 頭へ写した、追い始めたときの行の数（残りの最初の行のタグ）
    moved: usize,
    /// 前に尋ねた、追い始めたときの行のタグ（[`Self::line_of`]）
    asked: usize,
    /// 次に尋ねるタグを探し始める所（`tags` の位置）。ここより前の、追い始めたときの行のタグは `asked` より小さい
    from: usize,
}

impl LineTags {
    /// `lines` 行のテキストで追い始める。頭の行が `moved` 行
    fn new(lines: usize, moved: usize) -> Self {
        Self {
            tags: (0..moved).collect(),
            next: lines,
            lines,
            moved,
            asked: 0,
            from: 0,
        }
    }

    fn fresh(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    /// 頭へ写した行（[`ReplayText::reach`]。タグは追い始めたときの行番号のまま）
    fn moved(&mut self, lines: Range<usize>) {
        if lines.is_empty() {
            return;
        }
        self.moved = lines.end;
        self.tags.extend(lines);
    }

    /// タグの付いた行の今の行番号（消えていれば `None`）。
    ///
    /// `:g` は印の行を前から順に尋ねるので、追い始めたときの行のタグは、前に尋ねた所から後ろへ探す（タグは行の順に
    /// 並んでいるので、尋ねたタグ以上のものに当たったら止める）。探す合計は行の数に比例する
    fn line_of(&mut self, tag: usize) -> Option<usize> {
        if (self.moved..self.lines).contains(&tag) {
            return Some(self.tags.len() + tag - self.moved);
        }
        if tag >= self.lines {
            // 再生の中で足した行（並びが決まっていないので、頭から）
            let found = self.tags.iter().position(|&t| t == tag);
            tally(found.map_or(self.tags.len(), |at| at + 1));
            return found;
        }
        if tag < self.asked {
            self.from = 0;
        }
        self.asked = tag;
        let lines = self.lines;
        let skipped = self
            .tags
            .get(self.from..)
            .unwrap_or_default()
            .iter()
            .position(|&t| t < lines && t >= tag);
        tally(skipped.map_or(self.tags.len() - self.from, |skipped| skipped + 1));
        let Some(skipped) = skipped else {
            self.from = self.tags.len();
            return None;
        };
        self.from += skipped;
        (self.tags.get(self.from) == Some(&tag)).then_some(self.from)
    }

    /// `buffer`（置き換える前）の `range` を `text` にしたときのタグの付け替え。変わった行のかたまりの中身を比べ、
    /// 同じ中身の行と、同じ数の行どうしで書き換わった行（`:s` で変えた行）にタグを引き継ぐ。消えた行のタグは
    /// なくなり、足した行には新しいタグを付ける（`:m$` で動かした行は、消えて足されたことになる）。
    ///
    /// `buffer` は [`ReplayText`] の頭（置き換える行は、頭へ写してある）
    fn replace(&mut self, buffer: &StringText, range: &Range<usize>, text: &str) {
        let first = buffer.line_of(range.start);
        let last = buffer.line_of(range.end);
        let start = buffer.line_start(first);
        let end = buffer.line_start(last) + buffer.line(last).len();
        let whole = buffer.as_str();
        let (Some(before), Some(head), Some(tail)) = (
            whole.get(start..end),
            whole.get(start..range.start),
            whole.get(range.end..end),
        ) else {
            return;
        };
        let after = format!("{head}{text}{tail}");
        let old: Vec<&str> = before.split('\n').collect();
        let new: Vec<&str> = after.split('\n').collect();
        tally(old.len() + new.len());
        let Some(span) = self.tags.get(first..=last).map(<[usize]>::to_vec) else {
            return;
        };
        let mut replaced = Vec::with_capacity(new.len());
        for op in similar::capture_diff_slices(similar::Algorithm::Myers, &old, &new) {
            let same_size = op.old_range().len() == op.new_range().len();
            match op.tag() {
                similar::DiffTag::Delete => {}
                similar::DiffTag::Equal => replaced.extend_from_slice(&span[op.old_range()]),
                similar::DiffTag::Replace if same_size => {
                    replaced.extend_from_slice(&span[op.old_range()]);
                }
                similar::DiffTag::Insert | similar::DiffTag::Replace => {
                    for _ in op.new_range() {
                        let tag = self.fresh();
                        replaced.push(tag);
                    }
                }
            }
        }
        let (removed, added) = (span.len(), replaced.len());
        if added != removed {
            tally_shift(self.tags.len() - last - 1);
        }
        self.tags.splice(first..=last, replaced);
        // 探し始める所を、置き換えた行の数の違いだけずらす（置き換えた行の中なら、その頭へ）
        if self.from > last {
            self.from = self.from - removed + added;
        } else if self.from > first {
            self.from = first;
        }
    }
}

impl<'a> Replay<'a> {
    pub(super) fn new<T: TextSource + ?Sized>(step: &Step<'_, 'a, T>) -> Self {
        Self {
            buffer: ReplayText::new(step.text.substring(0..step.text.len())),
            selection: step.view.selection.clone(),
            viewport: step.view.viewport.clone(),
            wrap: step.view.wrap,
            lines: None,
            history: step.view.history,
            rewind: None,
            unrecorded: Vec::new(),
            redo_dropped: false,
            edited_from: None,
            edits: None,
            saved: SavedLines::Changed,
            started_at: step.view.selection.start,
            first_change_from: None,
            change_from: None,
            origin: step
                .vim
                .undo_origin
                .map(|origin| CursorBefore::at(step.view.text, origin.at)),
            landing: None,
            empty_last_line: step.vim.empty_last_line(),
            diverged: false,
            exhausted: false,
            key_rewinds: KeyRewinds::None,
        }
    }

    /// まとめた置き換えの、元に戻す段が覚えるカーソルを、再生を始めたときのカーソルにする（中の最初の置き換えの所に
    /// しない）
    pub(super) fn change_from_start(&mut self) {
        self.first_change_from = Some(self.started_at);
    }

    /// 写しのテキストを、もう置き換えたか
    pub(super) const fn changed(&self) -> bool {
        self.first_change_from.is_some()
    }

    /// 元に戻す・やり直すを写しの履歴で当てられず、再生をやめたか（続きを当てると違うテキストになる）
    pub(super) fn diverged(&self) -> bool {
        self.diverged
    }

    /// 再生のあいだに出た依頼を、テキストの編集 1 つ（始めたときと違う所だけ）と、最後のカーソル・選択にまとめる。
    ///
    /// Vim と同じく、`@a` や `:g` の変更を `u` 1 回で戻せるようにし、エディタへの編集も 1 回で済ませる
    /// （何千もの編集を 1 つずつエディタに当てない）。保存・外部コマンド・元に戻すなど、テキストとの順番が
    /// 大事な依頼が混じっていれば、まとめずにそのまま返す
    pub(super) fn coalesce(&self, effects: Vec<VimEffect>, visual: bool) -> Vec<VimEffect> {
        let reorderable = effects.iter().all(|effect| {
            matches!(
                effect,
                VimEffect::MoveCursor(_)
                    | VimEffect::Select(_)
                    | VimEffect::SelectBlock(_)
                    | VimEffect::Replace { .. }
                    | VimEffect::CursorBeforeChange(_)
                    | VimEffect::DropRedo
                    | VimEffect::Notify(_)
                    | VimEffect::CopyToClipboard { .. }
                    | VimEffect::ScrollLines(_)
                    | VimEffect::SetOption(..)
                    | VimEffect::SetTabWidth(_)
            )
        });
        if !reorderable {
            return effects;
        }
        let mut selection = None;
        let mut others = Vec::new();
        for effect in effects {
            match effect {
                VimEffect::Replace { .. } | VimEffect::CursorBeforeChange(_) => {}
                VimEffect::MoveCursor(_) | VimEffect::Select(_) | VimEffect::SelectBlock(_) => {
                    selection = Some(effect);
                }
                other => others.push(other),
            }
        }
        let (range, end) = self.buffer.changed_span();
        if !range.is_empty() || end > range.start {
            // 違う所の頭ではなく、置き換え始めた所から（前と後で頭の文字が同じでも、元に戻したカーソルを置き換えた
            // 所の頭に置く。そこまでは始めたときのテキストのまま）
            let start = self
                .edited_from
                .map_or(range.start, |from| from.min(range.start));
            // 元に戻す段が覚えるカーソルは、再生の最初の置き換えのもの（Neovim と同じく、段は 1 つで、最初の変更の所）
            if let Some(from) = self.first_change_from
                && from != self.started_at
            {
                others.push(VimEffect::CursorBeforeChange(from));
            }
            others.push(VimEffect::Replace {
                range: start..range.end,
                text: self.buffer.slice(start..end).into(),
                saved: self.saved,
            });
        }
        // Visual モードで終わったなら最後の選択、でなければ最後のカーソル（編集の後ろに置き直す）
        let last = if visual {
            selection
        } else {
            Some(VimEffect::MoveCursor(self.selection.start))
        };
        others.extend(last);
        others
    }

    /// 今のカーソル
    pub(super) fn cursor(&self) -> usize {
        self.selection.start
    }

    /// 今のカーソルの行
    pub(super) fn cursor_line(&self) -> usize {
        VimText::new(&self.buffer).line(self.selection.start)
    }

    /// 行を追い始める。行のタグは今の行番号（[`Self::line_of_tag`] で、編集のあとの行番号を尋ねる）
    pub(super) fn track_lines(&mut self) {
        // 残りの行のタグは始めたときの行番号なので、もう編集したなら全部を頭へ写してから
        if self.buffer.moved > 0 {
            self.buffer.reach(self.buffer.len());
        }
        let lines = self.buffer.line_count();
        let moved = if self.buffer.all_moved() { lines } else { 0 };
        self.lines = Some(LineTags::new(lines, moved));
    }

    /// タグの付いた行の今の行番号（消えていれば `None`）。追い始めたときの行は、前から順に尋ねると速い
    /// （[`LineTags::line_of`]）
    pub(super) fn line_of_tag(&mut self, tag: usize) -> Option<usize> {
        self.lines.as_mut()?.line_of(tag)
    }

    /// 頭を、今のテキストの `end` のある行まで広げる（行を追うなら、写した行のタグも）
    fn reach(&mut self, end: usize) {
        let moved = self.buffer.reach(end);
        if let Some(lines) = &mut self.lines {
            lines.moved(moved);
        }
    }

    /// 今のテキストの、Vim が数える最後の行（改行で終わるテキストの後ろの空の行は、覚えている（`remembered`）か、
    /// カーソルがその上にあるときだけ数える。[`VimText::at_cursor`]）
    pub(super) fn last_line(&self, remembered: bool) -> usize {
        VimText::at_cursor(&self.buffer, self.selection.start, remembered).last_line()
    }

    /// 今のテキストとカーソル
    pub(super) fn text_and_cursor(&self) -> (VimText<'_, impl TextSource>, usize) {
        (VimText::new(&self.buffer), self.selection.start)
    }

    /// カーソルを `at`（文字の途中・テキストの外なら、手前の文字の境界）の、Normal モードで置ける位置へ動かす
    /// （置いたカーソルで変更を繰り返す前）
    pub(super) fn place_cursor(&mut self, at: usize) {
        let at = crate::text::floor_char_boundary(&self.buffer, at);
        let at = VimText::new(&self.buffer).clamp_normal(at);
        self.apply(&[VimEffect::MoveCursor(at)]);
    }

    /// これから当てる置き換えを、前後の同じ所を除いた変わった所と入れた長さにして並べる（[`Self::take_edits`]）
    pub(super) fn log_edits(&mut self) {
        self.edits = Some(Vec::new());
    }

    /// 並べた置き換え（当てた順）を取り出す
    pub(super) fn take_edits(&mut self) -> Vec<FollowedEdit> {
        self.edits.as_mut().map_or_else(Vec::new, std::mem::take)
    }

    /// 行の頭へカーソルを動かす依頼（当てたもの）
    pub(super) fn move_to_line(&mut self, line: usize) -> VimEffect {
        let effect = VimEffect::MoveCursor(self.buffer.line_start(line));
        self.apply(std::slice::from_ref(&effect));
        effect
    }

    /// Insert モードで打った文字列を、キーを通さずにまとめて入れる（Insert モードでなければ何もしない）
    pub(super) fn type_text(&mut self, vim: &mut Vim, inserted: &str) -> Vec<VimEffect> {
        let Mode::Insert(insert) = &mut vim.mode else {
            return Vec::new();
        };
        let at = self.selection.start;
        // 改行から始まる入力（`o` のすぐあとの Enter）なら、打ったときと同じく、何も打っていない字下げを消して入れる
        let start = if inserted.starts_with('\n') {
            let text = VimText::new(&self.buffer);
            untouched_indent(&text, &insert.on_leave, at, at).map_or(at, |indent| indent.start)
        } else {
            at
        };
        // 打ったので、自動の字下げはもう消さない。`Ctrl-O` から戻った入力なら、ここから `.` に残す
        if !inserted.is_empty() {
            insert.typed();
            if let Some(recording) = &mut vim.memory.recording {
                recording.insert_start.get_or_insert(start);
            }
        }
        let text = VimText::new(&self.buffer);
        save_line_before_inserting(&mut vim.memory.line_undo, &text, at, inserted);
        let effects = vec![
            VimEffect::Replace {
                range: start..at,
                text: inserted.into(),
                saved: SavedLines::Changed,
            },
            VimEffect::MoveCursor(start + inserted.len()),
        ];
        self.apply(&effects);
        effects
    }

    pub(super) fn run(&mut self, vim: &mut Vim, event: Event<'_>) -> Vec<VimEffect> {
        if self.diverged {
            vim.failed = true;
            return Vec::new();
        }
        let jumps = vim.kept_jumps();
        let effects = self.handle(vim, event);
        self.empty_last_line = vim.empty_last_line();
        self.key_rewinds = KeyRewinds::None;
        // 元に戻す・やり直すは 1 段ずつ当て、次の段も戻せるなら、エディタと同じく戻したカーソルを置いて Vim に
        // 知らせる（回数付きの `u` の、2 段目からの飛ぶ前の位置）
        let mut rewinds = false;
        let mut rest = effects.as_slice();
        while let Some(at) = rest.iter().position(is_rewind) {
            let (chunk, tail) = rest.split_at(at + 1);
            rewinds |= self.apply(chunk);
            rest = tail;
            if self.diverged {
                break;
            }
            if let Some(next) = tail.first()
                && is_rewind(next)
                && self.landing.is_some()
                && self.can_rewind(*next == VimEffect::Undo)
            {
                self.place_landing(vim);
                self.tell_placed(vim);
            }
        }
        if !self.diverged {
            rewinds |= self.apply(rest);
        }
        if self.key_rewinds == KeyRewinds::NothingFirst {
            vim.restore_jumps(jumps);
        }
        self.change_from = None;
        self.place_landing(vim);
        if rewinds && !self.diverged {
            // 再生の中の Vim は段の数を知らずに回数分を数えているので、戻せなかった段の分は捨てる
            vim.rewind_jumps = 0;
            self.tell_placed(vim);
        }
        if self.diverged || std::mem::take(&mut self.exhausted) {
            vim.failed = true;
        }
        effects
    }

    /// 元に戻した・やり直したなら、Vim が決めた所にカーソルを置く
    fn place_landing(&mut self, vim: &Vim) {
        if let Some(after) = self.landing.take() {
            let at = vim.cursor_after_rewind(&self.buffer, after);
            self.selection = at..at;
        }
    }

    /// 元に戻した・やり直したカーソルを置いたことを Vim に知らせる。エディタも同じく知らせて、Normal モードで置ける
    /// 位置に直してもらう。直す依頼はエディタが自分で当てるので、ここでは写しに当てるだけで返さない。
    /// 知らせはキーが失敗したかを変えない（中の再生が元に戻すでやめたなら、この再生もやめる）
    fn tell_placed(&mut self, vim: &mut Vim) {
        let failed = vim.failed;
        let adjust = self.handle(vim, Event::SelectionChanged);
        self.apply(&adjust);
        vim.failed |= failed;
    }

    /// 写しの履歴に、まだ戻せる（`undo` が false ならやり直せる）段があるか
    fn can_rewind(&self, undo: bool) -> bool {
        self.rewind.as_ref().is_some_and(|rewind| {
            if undo {
                rewind.history.undo_steps() > 0
            } else {
                rewind.history.redo_steps() > 0
            }
        })
    }

    /// 今のテキストとカーソルで、Vim に `event` を渡す。中で始まる再生（マクロの中の `@b`）には履歴を渡さない
    /// （渡せる履歴は再生を始めたときのテキストのもので、今のテキストに追いついていない。中の再生が元に戻すなら、
    /// そこでやめる）
    fn handle(&self, vim: &mut Vim, event: Event<'_>) -> Vec<VimEffect> {
        let view = View {
            text: &self.buffer,
            selection: self.selection.clone(),
            head: SelectionHead::End,
            viewport: self.viewport.clone(),
            changes: &[],
            wrap: self.wrap,
            history: None,
        };
        match vim.handle(event, &view) {
            Reaction::Handled(effects) => effects,
            Reaction::PassThrough => Vec::new(),
        }
    }

    /// 依頼をテキストとカーソルに当てる。元に戻す・やり直すを当てたなら true（当てられなければ、そこでやめて
    /// [`Self::diverged`] にする）
    pub(super) fn apply(&mut self, effects: &[VimEffect]) -> bool {
        let mut rewinds = false;
        for effect in effects {
            if matches!(
                effect,
                VimEffect::MoveCursor(_) | VimEffect::Select(_) | VimEffect::Replace { .. }
            ) {
                self.landing = None;
            }
            match effect {
                VimEffect::MoveCursor(offset) => self.selection = *offset..*offset,
                VimEffect::Select(range) => self.selection = range.clone(),
                VimEffect::CursorBeforeChange(offset) => self.change_from = Some(*offset),
                VimEffect::Replace { range, text, saved } => {
                    let cursor = self.change_from.take().unwrap_or(self.selection.start);
                    if *saved == SavedLines::Range {
                        self.saved = SavedLines::Range;
                    }
                    self.first_change_from.get_or_insert(cursor);
                    // 置き換える行までを頭へ写してから、タグを付け替える
                    self.reach(range.end);
                    if let Some(lines) = &mut self.lines {
                        lines.replace(&self.buffer.head, range, text);
                    }
                    // エディタが記録するのと同じパッチを、元に戻すときに写しの履歴に記録する（作れない範囲は
                    // 当てられないので、そこでやめる）
                    if self.history.is_some() {
                        let Ok(patch) =
                            TextPatch::replacing(&self.buffer, range.clone(), text, *saved)
                        else {
                            self.diverged = true;
                            break;
                        };
                        let cursor = CursorBefore::at(&self.buffer, cursor);
                        self.unrecorded.push((patch, cursor));
                    }
                    self.edited_from = Some(
                        self.edited_from
                            .map_or(range.start, |from| from.min(range.start)),
                    );
                    if let Some(edits) = &mut self.edits {
                        edits.push(followed(&self.buffer, range, text));
                    }
                    self.buffer.replace(range, text);
                    let end = range.start + text.len();
                    self.selection = end..end;
                }
                // エディタと同じく、やり直せる段を捨てる（まだ記録していない置き換えを記録してから）
                VimEffect::DropRedo => match &mut self.rewind {
                    Some(rewind) => {
                        for (patch, cursor) in self.unrecorded.drain(..) {
                            rewind.history.record(patch, cursor);
                        }
                        rewind.history.drop_redo();
                    }
                    None => self.redo_dropped = true,
                },
                VimEffect::Undo | VimEffect::Redo => {
                    rewinds = true;
                    match self.rewind(*effect == VimEffect::Undo) {
                        Rewound::Applied => {
                            if self.key_rewinds == KeyRewinds::None {
                                self.key_rewinds = KeyRewinds::Rewound;
                            }
                        }
                        Rewound::Nothing => {
                            self.exhausted = true;
                            if self.key_rewinds == KeyRewinds::None {
                                self.key_rewinds = KeyRewinds::NothingFirst;
                            }
                        }
                        Rewound::Failed => {
                            self.diverged = true;
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        rewinds
    }

    /// 元に戻す（`undo` が false ならやり直す）を、履歴の写しでエディタと同じように当てる: まだ記録していない
    /// 再生の置き換えを、エディタと同じく 1 つずつ記録してから戻し、カーソルを置く所を決める（列を決めるのは Vim。
    /// [`Self::run`]。ここでは行の頭に置いておく）。戻す段がなければ何もしない
    fn rewind(&mut self, undo: bool) -> Rewound {
        if self.rewind.is_none() {
            let Some(history) = self.history else {
                return Rewound::Failed;
            };
            let mut history = history.clone();
            // エディタは、キー 1 つで当てる依頼の全部を 1 段にする区切りを開いてから当てる
            history.begin_group();
            // それまでに置き換えたなら、その最初の置き換えまではテキストを変えていない
            if !self.unrecorded.is_empty()
                && let Some(origin) = self.origin
            {
                history.set_cursor_before(origin);
            }
            self.rewind = Some(Rewind { history });
        }
        let Some(rewind) = &mut self.rewind else {
            return Rewound::Failed;
        };
        for (patch, cursor) in self.unrecorded.drain(..) {
            rewind.history.record(patch, cursor);
        }
        if std::mem::take(&mut self.redo_dropped) {
            rewind.history.drop_redo();
        }
        let replay = if undo {
            rewind.history.undo()
        } else {
            rewind.history.redo()
        };
        let Some(replay) = replay else {
            return Rewound::Nothing;
        };
        // 戻すパッチはテキストのどこにでも当たるので、全部を頭へ写してから当てる
        self.reach(self.buffer.len());
        let current = &self.buffer.head;
        let mut after = current.clone();
        let mut tracker =
            replay.cursor_tracker(current, self.selection.start, self.empty_last_line);
        for patch in replay.patches() {
            if patch.check(&after).is_err() {
                return Rewound::Failed;
            }
            tracker.before_patch(patch, &after);
            after.replace(patch.old_range(), patch.new_text());
        }
        let (range, text) = changed_span(current.as_str(), after.as_str());
        if let Some(lines) = &mut self.lines {
            lines.replace(current, &range, text);
        }
        let landing = tracker.finish(&after);
        let at = match landing {
            CursorAfter::At(at) | CursorAfter::Unmoved(at) => at,
            CursorAfter::OnLine(line) => after.line_start(line),
        };
        self.selection = at..at;
        self.landing = Some(landing);
        self.buffer.rewound(after, &range);
        Rewound::Applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vim::harness::Harness;
    use proptest::prelude::*;

    fn keys(text: &str) -> Vec<KeyInput> {
        text.chars()
            .map(|ch| KeyInput::plain(Key::Char(ch), Millis(0)))
            .collect()
    }

    #[test]
    fn changed_span_trims_the_common_ends() {
        assert_eq!(changed_span("abc", "abc"), (3..3, ""));
        assert_eq!(changed_span("abc", "aXc"), (1..2, "X"));
        assert_eq!(changed_span("aaa", "aa"), (2..3, ""));
        assert_eq!(changed_span("", "x"), (0..0, "x"));
        // 「あ」と「い」は先頭の 2 バイトが同じでも、文字の途中では切らない
        assert_eq!(changed_span("xあy", "xいy"), (1..4, "い"));
        // 「é」と「ũ」は最後のバイトが同じでも、文字の途中からは残さない
        assert_eq!(changed_span("xé", "xũ"), (1..3, "ũ"));
    }

    /// `count` 行のテキスト（行ごとに番号が違う）
    fn numbered_lines(count: usize) -> String {
        use std::fmt::Write as _;
        let mut text = String::new();
        for row in 0..count {
            let _ = writeln!(text, "line {row:06}: the quick brown fox");
        }
        text
    }

    /// `:g` で印の行ごとに `:s` を動かしたときの、再生のテキストとタグで動かしたり見たりした量
    fn tally_of_global_substitute(lines: usize) -> usize {
        let mut harness = Harness::new(&format!("|{}", numbered_lines(lines)));
        let before = TALLY.with(std::cell::Cell::get);
        harness.keys(":g/9: /s/quick/slow/<CR>");
        let tally = TALLY.with(std::cell::Cell::get) - before;
        let expected = numbered_lines(lines).replace("9: the quick", "9: the slow");
        assert_eq!(harness.text.as_str(), expected);
        tally
    }

    /// `:g` の印の行ごとの仕事は、テキストの大きさによらない（行数を 2 倍にしても、合計は 2 倍ほど。
    /// 印の行ごとにテキストの後ろを全部動かしたり、タグを頭から探したりすると 4 倍になる）
    #[test]
    fn global_substitute_takes_time_proportional_to_the_lines() {
        let small = tally_of_global_substitute(2_000);
        let large = tally_of_global_substitute(4_000);
        assert!(large < small * 3, "2,000 行で {small}、4,000 行で {large}");
    }

    /// `:g` で印の行ごとに `:m0` を動かしたときの、再生のテキストとタグで写したり見たり比べたりした量（その場で
    /// ずらした量は除く）
    fn tally_of_global_move_to_the_top(lines: usize) -> usize {
        let text = numbered_lines(lines);
        let mut harness = Harness::new(&format!("|{text}"));
        let tallies = || {
            (
                TALLY.with(std::cell::Cell::get),
                SHIFTED.with(std::cell::Cell::get),
            )
        };
        let (tally, shifted) = tallies();
        harness.keys(":g/9: /m0<CR>");
        let (tally_after, shifted_after) = tallies();
        let (marked, rest): (Vec<&str>, Vec<&str>) =
            text.lines().partition(|line| line.contains("9: "));
        let mut expected = marked
            .iter()
            .rev()
            .chain(&rest)
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        expected.push('\n');
        assert_eq!(harness.text.as_str(), expected);
        (tally_after - tally) - (shifted_after - shifted)
    }

    /// `:g/x/m0` の印の行ごとの、写したり見たり比べたりする仕事は、テキストの大きさによらない（行数を 2 倍にしても、
    /// 合計は 2 倍ほど。動かす行と飛び越える行を入れ替えた 1 つの置き換えにすると、印の行ごとに先頭までの全部の行を
    /// 写して比べるので 4 倍になる）。頭の前に行を足すので、頭をその場でずらす量は、印の行ごとに頭の長さになる
    /// （`memmove`。再生のテキストの持ち方を変えない限り避けられず、写したり比べたりするより十分速い）
    #[test]
    fn global_move_to_the_top_copies_in_proportion_to_the_lines() {
        let small = tally_of_global_move_to_the_top(2_000);
        let large = tally_of_global_move_to_the_top(4_000);
        assert!(large < small * 3, "2,000 行で {small}、4,000 行で {large}");
    }

    /// `:j` と、Insert モードの `Ctrl-O` で打ったコマンドは、置き換えが 1 つまでなら、テキストを写さずに
    /// カーソルを決める（置き換えたあとのテキストは [`crate::text::Patched`] で読む）
    #[test]
    fn join_and_one_command_do_not_copy_the_text() {
        let text = numbered_lines(1_000);
        for keys in [
            ":j<CR>", ":3j!<CR>", "A<C-o>x", "i<C-o>dd", "i<C-o>j", "i<C-o>p",
        ] {
            let mut harness = Harness::new(&format!("|{text}"));
            harness.keys("yy");
            let before = TALLY.with(std::cell::Cell::get);
            harness.keys(keys);
            let tally = TALLY.with(std::cell::Cell::get) - before;
            assert!(tally < 100, "{keys}: {tally}");
        }
    }

    /// マクロの中の範囲つき `:s` のあと、同じ再生の中の編集が上の変わらない行を途中から変えると、まとめた置き換えの
    /// パッチの頭は行頭でなく、その編集の所になる（`:s` を含まないマクロと同じ決まり: 再生で変わった所の外枠を 1 つの
    /// 置き換えにまとめ、エディタはそれを頼んだ置き換えとして記録する）
    #[test]
    fn macro_patch_starts_where_the_first_change_is_even_after_a_ranged_substitute() {
        use crate::text::history::TextPatch;
        let mut harness = Harness::new("|x1 a\nb\nx2 a\n  x3 a a\nc\nx4\nlast x a\n");
        harness.keys("qq:%s/a/b/<CR>gglxqu");
        let before = harness.text.clone();
        harness.keys("@");
        let effects = match harness.handle(Event::Key(KeyInput::plain(Key::Char('q'), Millis(0)))) {
            Reaction::Handled(effects) => effects,
            Reaction::PassThrough => Vec::new(),
        };
        let patches: Vec<_> = effects
            .iter()
            .filter_map(|effect| match effect {
                VimEffect::Replace { range, text, saved } => {
                    TextPatch::replacing(&before, range.clone(), text, *saved).ok()
                }
                _ => None,
            })
            .map(|patch| {
                (
                    patch.offset(),
                    patch.old_text().to_string(),
                    patch.new_text().to_string(),
                )
            })
            .collect();
        assert_eq!(
            patches,
            [(
                1,
                "1 b\nb\nx2 b\n  x3 b a\nc\nx4\nlbst x a".to_string(),
                " b\nb\nx2 b\n  x3 b b\nc\nx4\nlbst x b".to_string(),
            )]
        );
        assert_eq!(
            harness.marked(),
            "x| b\nb\nx2 b\n  x3 b b\nc\nx4\nlbst x b\n"
        );
    }

    #[test]
    fn count_replaces_the_recorded_count() {
        assert_eq!(with_count(&keys("3dw"), 5, Millis(0)), keys("5dw"));
        assert_eq!(with_count(&keys("12x"), 2, Millis(0)), keys("2x"));
    }

    #[test]
    fn count_is_put_in_front_when_none_was_recorded() {
        assert_eq!(with_count(&keys("dw"), 5, Millis(0)), keys("5dw"));
    }

    /// Visual モードの変更は、記録した回数の前に足す（Neovim 0.13 の `.` と同じ）
    #[test]
    fn count_is_put_in_front_of_a_visual_change() {
        assert_eq!(with_count(&keys("3vld"), 2, Millis(0)), keys("23vld"));
        assert_eq!(with_count(&keys("1vd"), 2, Millis(0)), keys("21vd"));
        assert_eq!(with_count(&keys("Vjd"), 3, Millis(0)), keys("3Vjd"));
        assert_eq!(with_count(&keys("gnd"), 2, Millis(0)), keys("2gnd"));
    }

    proptest! {
        /// 違う所を置き換えると、元のテキストが新しいテキストになる
        #[test]
        fn changed_span_turns_before_into_after(before in "[ab\nあいéũ]{0,10}", after in "[ab\nあいéũ]{0,10}") {
            let (range, text) = changed_span(&before, &after);
            let mut rebuilt = before.clone();
            rebuilt.replace_range(range, text);
            prop_assert_eq!(rebuilt, after);
        }

        /// 同じ回数で差し替え直しても変わらない（Visual モードの変更は回数を足すので除く）
        #[test]
        fn replacing_the_count_is_idempotent(recorded in "([1-9][0-9]{0,2})?[a-z]{1,4}", count in 1usize..1000) {
            prop_assume!(!enters_visual(&keys(&recorded)));
            let once = with_count(&keys(&recorded), count, Millis(0));
            prop_assert_eq!(with_count(&once, count, Millis(0)), once.clone());
        }
    }

    /// 文字の境界の全部
    fn boundaries(text: &str) -> Vec<usize> {
        (0..=text.len())
            .filter(|&at| text.is_char_boundary(at))
            .collect()
    }

    /// 境界の番号 `a` `b`（大きければ回す）から、前から後ろへの範囲
    fn range_in(text: &str, a: usize, b: usize) -> Range<usize> {
        let at = boundaries(text);
        let (a, b) = (at[a % at.len()], at[b % at.len()]);
        a.min(b)..a.max(b)
    }

    /// 再生のテキストを、同じ中身の `StringText` と同じに読める
    fn reads_like(replay: &ReplayText, expected: &StringText) -> Result<(), TestCaseError> {
        prop_assert_eq!(replay.len(), expected.len());
        prop_assert_eq!(replay.line_count(), expected.line_count());
        prop_assert_eq!(replay.whole(), expected.as_str());
        // 範囲の外の行・位置は丸める
        for line in 0..expected.line_count() + 2 {
            prop_assert_eq!(replay.line_start(line), expected.line_start(line));
            prop_assert_eq!(replay.line(line), expected.line(line));
        }
        for offset in 0..=expected.len() + 1 {
            prop_assert_eq!(replay.line_of(offset), expected.line_of(offset));
            prop_assert_eq!(
                replay.is_char_boundary(offset),
                expected.is_char_boundary(offset)
            );
        }
        // 文字の途中の端は丸める
        for start in 0..=expected.len() + 1 {
            for end in start..=expected.len() + 1 {
                prop_assert_eq!(replay.slice(start..end), expected.slice(start..end));
            }
        }
        Ok(())
    }

    proptest! {
        /// 再生のテキストは、同じ編集を当てた `StringText` と同じに読め、始めたときとの違う所は、全体を比べたもの
        /// （[`changed_span`]）と同じ。編集はどこに当ててもよく、元に戻す・やり直す（全部を写してから全体を
        /// 置き換える）が混じってもよい
        #[test]
        fn replay_text_reads_and_compares_like_the_whole_text(
            text in "[ab\nあ]{0,12}",
            edits in prop::collection::vec(
                (0usize..40, 0usize..40, "[ab\nあ]{0,5}", prop::bool::weighted(0.15)),
                0..6,
            ),
        ) {
            let mut replay = ReplayText::new(text.clone());
            let mut expected = StringText::new(text.clone());
            reads_like(&replay, &expected)?;
            for (a, b, replacement, rewinds) in edits {
                let range = range_in(expected.as_str(), a, b);
                if rewinds {
                    replay.reach(replay.len());
                    let mut after = expected.clone();
                    after.replace(range, &replacement);
                    let (changed, _) = changed_span(expected.as_str(), after.as_str());
                    replay.rewound(after.clone(), &changed);
                    expected = after;
                } else {
                    replay.replace(&range, &replacement);
                    expected.replace(range, &replacement);
                }
                reads_like(&replay, &expected)?;
            }
            let (range, end) = replay.changed_span();
            let (whole_range, whole_text) = changed_span(&text, expected.as_str());
            prop_assert_eq!(range, whole_range.clone());
            prop_assert_eq!(end, whole_range.start + whole_text.len());
        }

        /// 頭の行だけにタグを持っても、全部の行にタグを持つのと同じタグの並びになり、同じ行番号を答える
        /// （尋ねる順はばらばらでもよい。`:g` は前から順に尋ねる）
        #[test]
        fn tags_of_the_head_answer_like_tags_of_every_line(
            text in "[ab\n]{0,16}",
            steps in prop::collection::vec((0usize..40, 0usize..40, "[ab\n]{0,4}", 0usize..24), 0..8),
        ) {
            let mut replay = ReplayText::new(text.clone());
            let lines = replay.line_count();
            // 空のテキストは、はじめから全部が頭（[`Replay::track_lines`] と同じ）
            let mut tags = LineTags::new(lines, if replay.all_moved() { lines } else { 0 });
            let mut whole = StringText::new(text);
            let mut every = LineTags::new(lines, lines);
            for (a, b, replacement, tag) in steps {
                let found = every.tags.iter().position(|&t| t == tag);
                prop_assert_eq!(tags.line_of(tag), found);
                let range = range_in(whole.as_str(), a, b);
                tags.moved(replay.reach(range.end));
                tags.replace(&replay.head, &range, &replacement);
                replay.replace(&range, &replacement);
                every.replace(&whole, &range, &replacement);
                whole.replace(range, &replacement);
                let mut all = tags.tags.clone();
                all.extend(tags.moved..tags.lines);
                prop_assert_eq!(&all, &every.tags);
            }
            for tag in 0..lines + 4 {
                let found = every.tags.iter().position(|&t| t == tag);
                prop_assert_eq!(tags.line_of(tag), found);
            }
        }
    }
}
