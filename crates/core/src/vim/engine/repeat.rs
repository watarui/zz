//! `.` の記録と繰り返し
//!
//! Normal / Visual モードで入力途中のキーがないところからキーを記録し、テキストを変えたら直前の変更として残す。
//! Insert モードに入ったなら、抜けるときに入力した文字列も加える。`.` は記録したキーを処理し直す。
//! Visual モードの選択に当てた変更は、選択を作り直すキーを頭に足して残す（[`Step::record_visual_selection`]）。

use std::ops::Range;

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::history::{
    CursorAfter, CursorBefore, EditHistory, EmptyLastLine, SavedLines, TextPatch,
};
use crate::text::{StringText, TextSource};
use crate::vim::Vim;
use crate::vim::effect::{CommandLineKind, Reaction, VimEffect};
use crate::vim::input::{Event, SelectionHead, View, Viewport, Wrap};
use crate::vim::state::{
    ChangeRecording, CommandLine, Inserted, LastChange, Mode, ReplayStep, Visual, VisualKind,
};
use crate::vim::text::VimText;

use super::Step;
use super::insert::untouched_indent;
use super::line_undo::save_line_before_inserting;
use super::read_only::{names_read_only, type_inserted};

/// `before` と `after` の違う所: `before` の中の範囲と、そこに入る `after` の文字列（前後の同じ所を除く。文字の境界に合わせる）
pub(super) fn changed_span<'b>(before: &str, after: &'b str) -> (Range<usize>, &'b str) {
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

/// 記録したキーの頭の回数を `count` に差し替える（`3dw` を `5.` で繰り返すと `5dw`）。
///
/// 記録は入力途中のキーがないところから始まり、テキストを変えたものだけが残る。`0` だけでは
/// 行頭へ動くだけで変更にならないので、記録が `0` で始まることはなく、頭の数字はいつも回数。
fn with_count(keys: &[KeyInput], count: usize, at: Millis) -> Vec<KeyInput> {
    let is_digit = |key: &KeyInput| {
        matches!(key.key, Key::Char(ch) if ch.is_ascii_digit()) && key.modifier == Modifier::None
    };
    let digits = keys.iter().take_while(|key| is_digit(key)).count();
    let rest = &keys[digits..];
    count
        .to_string()
        .chars()
        .map(|digit| KeyInput::plain(Key::Char(digit), at))
        .chain(rest.iter().copied())
        .collect()
}

/// 番号のレジスタ（`"1`〜`"8`）を前に付けた変更を `.` で繰り返すときは、次の番号のレジスタを使う
/// （`"1p..` は `"2p` `"3p` を貼る。`"9` はそのまま。Vim と同じ）。前に付けたレジスタは、記録の頭の回数と、
/// Visual の選択を作り直すキー（[`Step::visual_selection_keys`]）のあとにある
fn next_numbered(keys: &mut [KeyInput]) {
    let leading = |key: &KeyInput| match (key.key, key.modifier) {
        (Key::Char(ch), Modifier::None) => {
            ch.is_ascii_digit() || matches!(ch, 'v' | 'V' | 'j' | 'l' | '$')
        }
        (Key::Char('v'), Modifier::Control) => true,
        _ => false,
    };
    let start = keys.iter().take_while(|key| leading(key)).count();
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
            self.repeat_last_change(pending.count, input);
        }
        is_repeat
    }

    /// 変更を `.` で繰り返せるよう、Normal / Visual モードで入力途中のキーがないところからキーを記録する
    pub(super) fn record_key(&mut self, key: Key, control: bool, input: KeyInput) {
        if matches!(self.vim.mode, Mode::Normal | Mode::Visual(_)) && self.vim.pending.is_idle() {
            self.vim.memory.recording = Some(ChangeRecording::default());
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

    /// Visual モードの選択に当てた変更（`Vj>` `vd` `Vjc` …）を `.` で繰り返せるよう、選択を作り直すキー。Vim と同じく、`.` はカーソルの位置から同じ大きさを選び直す（行単位なら同じ行数、
    /// 文字単位の 1 行なら同じ文字数、複数行なら同じ行数で最後の行の同じ列まで、矩形なら同じ行数と幅）
    ///
    /// オペレータが上下に動くときの列（矩形の `$`）を忘れる前に作るので、キーを処理する前に呼ぶ
    pub(super) fn visual_selection_keys(&self, visual: Visual, at: Millis) -> Vec<KeyInput> {
        let key = |ch: char| KeyInput::plain(Key::Char(ch), at);
        let repeat = |times: usize, ch: char| -> Vec<KeyInput> {
            if times == 0 {
                return Vec::new();
            }
            times.to_string().chars().chain([ch]).map(key).collect()
        };
        let (lower, upper) = (visual.lower(), visual.upper());
        let lines = self.text.line(upper) - self.text.line(lower);
        let mut keys = vec![match visual.kind {
            VisualKind::Char => key('v'),
            VisualKind::Line => key('V'),
            VisualKind::Block => KeyInput {
                key: Key::Char('v'),
                modifier: Modifier::Control,
                at,
            },
        }];
        keys.extend(repeat(lines, 'j'));
        match visual.kind {
            VisualKind::Line => {}
            VisualKind::Char if lines == 0 => {
                let width = self.text.column(upper) - self.text.column(lower);
                keys.extend(repeat(width, 'l'));
            }
            VisualKind::Char => {
                keys.push(key('0'));
                keys.extend(repeat(self.text.column(upper), 'l'));
            }
            VisualKind::Block => match self.block_columns(visual) {
                (left, Some(right)) => keys.extend(repeat(right - left, 'l')),
                (_, None) => keys.push(key('$')),
            },
        }
        keys
    }

    /// 選択に当てた変更の記録の頭に、選択を作り直すキー（[`Self::visual_selection_keys`]）を足す
    pub(super) fn record_visual_selection(&mut self, keys: Vec<KeyInput>) {
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.keys.splice(0..0, keys);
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
                }
                memory.recording = None;
            }
            // 入力途中のキーがある間（`d2` `V3>` の `3`）と、Insert・置換モードを抜けるまでは記録を続ける。
            // Visual モードで入力途中のキーがないときの記録は、次のキーが作り直す（[`Self::record_key`]）。
            // オペレータのあとの検索（`d/foo`）も、確定するまで続ける（打った文字は確定したときに足す）
            Mode::Normal
            | Mode::Insert(_)
            | Mode::Replace(_)
            | Mode::Visual(_)
            | Mode::CommandLine(CommandLine {
                prompt: CommandLineKind::SearchForward | CommandLineKind::SearchBackward,
                operator: Some(_),
                ..
            }) => {}
            Mode::CommandLine(_) => memory.recording = None,
        }
    }

    /// Insert モードを抜けるときに、記録中の変更に入力した文字列を加えて確定する。入力したものは `".` にも覚える
    pub(super) fn record_inserted_text(&mut self, end: usize) {
        let Some(ChangeRecording {
            keys,
            insert_start: Some(start),
            pieces,
            ..
        }) = self.vim.memory.recording.take()
        else {
            // `.` の記録がない入力（オペレータのあとの検索 `c/foo<CR>` から入った）も、`".` には入力の始まりから
            // 覚える
            if let Mode::Insert(insert) = &self.vim.mode
                && let Some(start) = insert.start
            {
                self.vim.memory.last_inserted = Some(Inserted {
                    text: self.text.substring(start..end),
                    ..Inserted::default()
                });
            }
            return;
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
    }

    /// Insert モードの `Ctrl-R` で貼る（`keys` は `Ctrl-R` からレジスタの名前まで）前: `.` の記録に、ここまでに打った
    /// 文字列（入力の始まりから `cursor` まで）と貼るキーを足す。貼ったあとで、入力の始まりを貼ったものの後ろへ
    /// 置き直す（[`Self::restart_recorded_insert`]）。`Ctrl-O` から戻ってまだ何も打っていなければ、このキーから
    /// 残す（[`Self::start_typing`]。Neovim と同じ）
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
    fn repeat_last_change(&mut self, count: Option<usize>, input: KeyInput) {
        let retyping = std::mem::replace(&mut self.vim.retyping, true);
        self.retype_last_change(count, input);
        self.vim.retyping = retyping;
    }

    /// [`Self::repeat_last_change`] の中身（打ち直すキーとして処理する）
    fn retype_last_change(&mut self, count: Option<usize>, input: KeyInput) {
        let Some(mut change) = self.vim.memory.last_change.clone() else {
            return;
        };
        if let Some(count) = count {
            change.keys = with_count(&change.keys, count, input.at);
        }
        next_numbered(&mut change.keys);
        let mut replay = Replay::new(self);
        // オペレータのあとの検索（`d/foo<CR>`）は、コマンドラインに打った文字をため、Enter で確定する
        // （入力欄は開かない）
        let mut typed = String::new();
        for key in &change.keys {
            if !matches!(self.vim.mode, Mode::CommandLine(_)) {
                self.out.extend(replay.run(self.vim, Event::Key(*key)));
                continue;
            }
            match key.key {
                Key::Char(ch) => typed.push(ch),
                Key::Enter => {
                    let submitted = std::mem::take(&mut typed);
                    let effects = replay.run(self.vim, Event::CommandLineSubmitted(&submitted));
                    self.out.extend(effects);
                }
                _ => {}
            }
        }
        self.out
            .retain(|effect| !matches!(effect, VimEffect::OpenCommandLine(_)));
        // 読むだけのレジスタへの変更（`".cw`）は、消さずに入力を始めて鳴らしたところで止まり、Insert モードのまま
        // （Neovim は鳴らすときに残りのキーを捨てる）
        if self.vim.failed && names_read_only(&change.keys) {
            return;
        }
        if matches!(self.vim.mode, Mode::Insert(_)) {
            let inserted = change.inserted.unwrap_or_default();
            self.out.extend(type_inserted(
                self.vim,
                &mut replay,
                &change.pieces,
                &inserted,
            ));
            let escape = KeyInput::plain(Key::Escape, input.at);
            self.out.extend(replay.run(self.vim, Event::Key(escape)));
        }
    }
}

/// `.` とマクロの再生で、キーごとに依頼を当てていくテキスト（エディタの代わり）。
///
/// キーごとに前のキーの編集を当てたテキストが要るので、テキストを写して持つ。
///
/// 折り返し（`wrap`）は始めたときのエディタのもの。段を尋ねるときに行の中身も渡すので、再生の途中で変えた行は
/// 答えが返らず、折り返していない行として動く（[`crate::vim::ScreenRows`]）。
///
/// 再生の中の元に戻す・やり直す（`u` `Ctrl-R`）は、エディタが渡した履歴（[`View::history`]）の写しで、エディタと
/// 同じように当てる（[`Rewind`]）。続きのキーは、戻した後のテキストと、戻した所に置いたカーソルで動く
/// （エディタは依頼を並んだ順に当てるので、続きの編集の位置は戻した後のテキストのもの）。写しのパッチが写しの
/// テキストと合わなければ、そこで再生をやめる（[`Replay::diverged`]。違うテキストの上で続きを当てない）
pub(super) struct Replay<'a> {
    /// 再生を始めたときのテキスト（[`Replay::coalesce`] で比べる）
    original: String,
    buffer: StringText,
    selection: Range<usize>,
    viewport: Viewport,
    wrap: Wrap<'a>,
    /// 行を追うなら、行ごとの名札（[`Replay::track_lines`]。`:g` が印を付けた行を、編集のあとも見つけるため）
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

/// 行ごとの名札。置き換えで変わった行のかたまりだけを比べて、変わらなかった行の名札を引き継ぐ
/// （Vim が行に付けた印を、行の追加・削除に合わせて動かすのと同じ役目）
struct LineTags {
    tags: Vec<u64>,
    next: u64,
}

impl LineTags {
    fn new(count: usize) -> Self {
        Self {
            tags: (0..count as u64).collect(),
            next: count as u64,
        }
    }

    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// `buffer`（置き換える前）の `range` を `text` にしたときの名札の付け替え。変わった行のかたまりの中身を比べ、
    /// 同じ中身の行と、同じ数の行どうしで書き換わった行（`:s` で変えた行）に名札を引き継ぐ。消えた行の名札は
    /// なくなり、足した行には新しい名札を付ける（`:m$` で動かした行は、消えて足されたことになる）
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
        let Some(span) = self.tags.get(first..=last).map(<[u64]>::to_vec) else {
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
        self.tags.splice(first..=last, replaced);
    }
}

impl<'a> Replay<'a> {
    pub(super) fn new<T: TextSource + ?Sized>(step: &Step<'_, 'a, T>) -> Self {
        let original = step.text.substring(0..step.text.len());
        Self {
            buffer: StringText::new(original.clone()),
            original,
            selection: step.view.selection.clone(),
            viewport: step.view.viewport.clone(),
            wrap: step.view.wrap,
            lines: None,
            history: step.view.history,
            rewind: None,
            unrecorded: Vec::new(),
            redo_dropped: false,
            edited_from: None,
            saved: SavedLines::Changed,
            started_at: step.view.selection.start,
            first_change_from: None,
            change_from: None,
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
        let after = self.buffer.as_str();
        let (range, text) = changed_span(&self.original, after);
        if !range.is_empty() || !text.is_empty() {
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
                text: after[start..range.start + text.len()].to_string(),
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

    /// 行を追い始める。返すのは今の行ごとの名札（行番号の順）
    pub(super) fn track_lines(&mut self) -> Vec<u64> {
        let tags = LineTags::new(self.buffer.line_count());
        let current = tags.tags.clone();
        self.lines = Some(tags);
        current
    }

    /// 名札の付いた行の今の行番号（消えていれば `None`）
    pub(super) fn line_of_tag(&self, tag: u64) -> Option<usize> {
        self.lines.as_ref()?.tags.iter().position(|&t| t == tag)
    }

    /// 今のテキストの行の数
    pub(super) fn line_count(&self) -> usize {
        self.buffer.line_count()
    }

    /// 今のテキストとカーソル
    pub(super) fn text_and_cursor(&self) -> (VimText<'_, StringText>, usize) {
        (VimText::new(&self.buffer), self.selection.start)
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
                text: inserted.to_string(),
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
                    if let Some(lines) = &mut self.lines {
                        lines.replace(&self.buffer, range, text);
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
                    self.buffer.replace(range.clone(), text);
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
        let mut after = self.buffer.clone();
        let mut tracker =
            replay.cursor_tracker(&self.buffer, self.selection.start, self.empty_last_line);
        for patch in replay.patches() {
            if patch.check(&after).is_err() {
                return Rewound::Failed;
            }
            tracker.before_patch(patch, &after);
            after.replace(patch.old_range(), patch.new_text());
        }
        if let Some(lines) = &mut self.lines {
            let (range, text) = changed_span(self.buffer.as_str(), after.as_str());
            lines.replace(&self.buffer, &range, text);
        }
        let landing = tracker.finish(&after);
        let at = match landing {
            CursorAfter::At(at) | CursorAfter::Unmoved(at) => at,
            CursorAfter::OnLine(line) => after.line_start(line),
        };
        self.selection = at..at;
        self.landing = Some(landing);
        self.buffer = after;
        Rewound::Applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn count_replaces_the_recorded_count() {
        assert_eq!(with_count(&keys("3dw"), 5, Millis(0)), keys("5dw"));
        assert_eq!(with_count(&keys("12x"), 2, Millis(0)), keys("2x"));
    }

    #[test]
    fn count_is_put_in_front_when_none_was_recorded() {
        assert_eq!(with_count(&keys("dw"), 5, Millis(0)), keys("5dw"));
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

        /// 同じ回数で差し替え直しても変わらない
        #[test]
        fn replacing_the_count_is_idempotent(recorded in "([1-9][0-9]{0,2})?[a-z]{1,4}", count in 1usize..1000) {
            let once = with_count(&keys(&recorded), count, Millis(0));
            prop_assert_eq!(with_count(&once, count, Millis(0)), once.clone());
        }
    }
}
