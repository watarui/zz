//! キー入力の解釈
//!
//! 1 回の [`super::Vim::handle`] の間だけ [`Step`] を作り、状態を書き換えながら依頼（[`VimEffect`]）を積む。
//! 編集後のテキストで位置を決めるとき（消したあとのカーソルなど）は、テキストを写さずに
//! [`crate::text::Patched`] で編集後の行だけを読む。
//!
//! `Step` のメソッドは機能ごとにファイルを分けている（どれも `impl Step` を足す形）。
//! 直したい機能のファイルを開けばよいように、置き場所は「その機能を直す人が開くファイル」で決めている。
//!
//! | ファイル | 中身 |
//! |---|---|
//! | `engine.rs` | `Step` の定義、イベントの振り分け、キーの入口、どの機能も使う基本の操作 |
//! | `engine/normal.rs` | Normal / Visual モードのキーの振り分け（回数・`g` などの前置き・`r` `f` `m` のあとの 1 文字・Ctrl）。どのキーが何かは [`super::keymap`] の表で引く |
//! | `engine/key_command.rs` | 表でコマンド（`i` `o` `x` `p` `u` `n` `gt` `zt` `ZZ` `Ctrl-D` …）に当たったキーの実行と、そのあとの片付け |
//! | `engine/motion.rs` | モーション（`hjkl` `w` `e` `f` `%` `H` `M` `L` `gg` `G` `{` `}` …）の行き先とスクロール（`Ctrl-D` など） |
//! | `engine/operator.rs` | オペレータ（`d` `c` `y` `>` `<` `gu` `gU` `g~`）を範囲に当てる |
//! | `engine/text_object.rs` | テキストオブジェクト（`iw` `a"` `i(` `it` `ip` …） |
//! | `engine/comment.rs` | コメントの付け外し（`gc` `gcc`、オペレータのあとの `gc`） |
//! | `engine/edit.rs` | オペレータを使わない小さな編集（`r` `~` `J`） |
//! | `engine/line_undo.rs` | `U`（最後に変えた 1 行を戻す）と、そのために変える前の行を覚える |
//! | `engine/increment.rs` | 数を足す・引く（`Ctrl-A` `Ctrl-X`。Visual の `g Ctrl-A` で連番） |
//! | `engine/visual.rs` | Visual モード（文字・行）の選択とコマンド、Shift + 矢印、外から選択が変わったとき |
//! | `engine/block.rs` | 矩形選択（範囲の計算・`I` `A` `O`・オペレータ・矩形の貼り付け） |
//! | `engine/insert.rs` | Insert モードに入る・抜ける（`jk` で抜ける処理を含む） |
//! | `engine/insert_register.rs` | Insert モードの `Ctrl-R`（レジスタを打ったように入れる・貼る） |
//! | `engine/insert_shift.rs` | Insert モードの `Ctrl-T` `Ctrl-D`（行の字下げをずらす） |
//! | `engine/one_command.rs` | Insert モードの `Ctrl-O`（Normal モードのコマンドを 1 つ打って Insert モードへ戻る） |
//! | `engine/replace.rs` | 置換モード（`R`。打った文字で上書きし、Backspace で戻す） |
//! | `engine/register.rs` | レジスタ・クリップボード・貼り付け（`p` `P`） |
//! | `engine/read_only.rs` | 読むだけのレジスタ（`".` `":` `"/` `"%`。`".p` で入力し直す・書こうとしたら断る） |
//! | `engine/repeat.rs` | `.` の記録と繰り返し |
//! | `engine/macros.rs` | マクロ（`q` で記録、`@` で再生） |
//! | `engine/placed_cursors.rs` | 置いたカーソル（`Q` `gQ` `Ctrl-L` `]C` `[C`）と、主のカーソルの変更をそれぞれで繰り返す（cascade） |
//! | `engine/marks.rs` | 印（`m` `'` `` ` `` `:marks`）と、ジャンプリスト（`Ctrl-O` `Ctrl-I`）。飛ぶ前の位置を覚える所 |
//! | `engine/label_jump.rs` | ラベルジャンプ（`gs`）の途中のキー（文字を足す・ラベルで跳ぶ・やめる） |
//! | `engine/search.rs` | 検索（`/` `?` の確定、`n` `N` `*` `#`） |
//! | `engine/command_line.rs` | コマンドライン（`/` `?` `:`）を開く・入力・確定・取り消し |
//! | `engine/execute.rs` | Ex コマンドの実行（解析は [`super::ex`]） |
//! | `engine/global.rs` | `:g/pattern/コマンド`（印を付けた行ごとにコマンドを動かす） |
//! | `engine/lines.rs` | 行をまとめて書き換える Ex コマンド（`:m` `:t` `:sort` `:g` `:retab`） |
//! | `engine/substitute.rs` | 置換（`:s` `:&`） |

mod block;
mod command_line;
mod comment;
mod edit;
mod execute;
mod format;
mod global;
mod increment;
mod insert;
mod insert_register;
mod insert_shift;
mod key_command;
mod label_jump;
mod line_undo;
mod lines;
mod macros;
mod marks;
mod motion;
mod normal;
mod one_command;
mod operator;
mod placed_cursors;
mod read_only;
mod register;
mod repeat;
mod replace;
mod search;
mod substitute;
mod text_object;
mod visual;

use std::ops::Range;

use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Modifier};
use crate::text::history::{EditHistory, SavedLines};
use crate::text::{Patched, TextSource};

use super::effect::{Notice, Reaction, VimEffect};
use super::input::{Event, View};
use super::keymap;
use super::state::{
    CharCommand, Continuation, Mode, Pending, RegisterName, ReplayStep, TrailingLine, UndoOrigin,
    Visual, VisualKind,
};
use super::text::{DisplayColumn, VimText};
use super::{Vim, VimUse};

pub(super) use repeat::changed_span;

pub(super) fn handle<T: TextSource + ?Sized>(
    vim: &mut Vim,
    event: Event<'_>,
    view: &View<'_, T>,
) -> Reaction {
    vim.failed = false;
    vim.step_cut = None;
    // 使った割り当てと打ち始めのカーソルは、外側の入口（打ったキー・確定したコマンドなど）ごとに決め直す。中の再生
    // （`.`・マクロ・`:g`）もこの入口を通るが、そのキーは始めたコマンドの中（`Q` `:g` が入れた割り当ても残す）
    let outermost = !vim.replaying();
    let typing = vim.mode().types_text();
    if outermost {
        vim.used = None;
        placed_cursors::begin_key(vim, &event, view.selection.start);
        note_undo_origin(vim, event, view);
    }
    if vim.mode.visual().is_none() {
        vim.selected_through_final_newline = false;
    }
    let rewind_jumps = std::mem::take(&mut vim.rewind_jumps);
    let one_command = vim.one_command.is_some();
    let visual = vim.mode.visual();
    let pending = vim.pending;
    let cursor = visual.map_or(view.selection.start, |visual| visual.head);
    let register = vim.pending.register;
    let force = vim.pending.force;
    // 終わりの空の行は、カーソルが乗ったら覚える。Insert モードで Vim の外（マウス）で動いたなら、動く前の位置も
    // 見る（Enter で足した行から、キーを打たずに離れた）。直前の Vim の編集で改行で終わるようになったなら、その
    // 編集で足した行として覚える（[`TrailingLine::Edited`]）
    let remembered = vim.remembers_trailing_line();
    let remembered = match event {
        Event::InsertCursorMoved { from } => {
            VimText::at_cursor(view.text, from, remembered).counts_trailing_line()
        }
        _ => remembered,
    };
    let text = VimText::at_cursor(view.text, cursor, remembered);
    vim.trailing_line = if text.counts_trailing_line() {
        TrailingLine::Remembered
    } else {
        TrailingLine::Forgotten
    };
    let unterminated = !text.raw_ends_with_newline();
    let mut step = Step {
        vim,
        register,
        force,
        register_one: false,
        ex_origin: None,
        pressed: pressed_key(event),
        text,
        view,
        out: Vec::new(),
        finished_change: false,
        escaped_visual: false,
        left_insert: None,
    };
    let handled = step.dispatch(event, rewind_jumps);
    if !handled {
        return Reaction::PassThrough;
    }
    // Insert モードの `Ctrl-O` のあと: コマンドを打ち終えたら Insert モードへ戻る
    if one_command {
        step.finish_one_command(event, visual, pending);
    }
    step.finish_key_at_cursors(one_command);
    // 中の再生（`.`・マクロ）もこの入口を通る。ここで立てなければ、そこで決めたものを残す
    if unterminated && step.out.iter().any(is_vim_edit) {
        step.vim.trailing_line = TrailingLine::Edited;
    }
    if outermost {
        step.tell_undo_origin(typing);
    }
    Reaction::Handled(step.out)
}

/// 外側の入口で受ける `event` が、コマンドの最初のキーか: 打ちかけのない Normal モードで受けたキーで、Insert モードの
/// `Ctrl-O` のコマンドの中でない（元に戻す段の打ち始め [`UndoOrigin`] と、置いたカーソルの打ち始め
/// [`super::state::Memory::cascade_origin`] を決める）
pub(super) fn starts_command(vim: &Vim, event: &Event<'_>) -> bool {
    matches!(event, Event::Key(_))
        && matches!(vim.mode, Mode::Normal)
        && vim.pending.is_idle()
        && vim.one_command.is_none()
}

/// 外側の入口で `event` を受ける前に、打ち始めのカーソル（[`UndoOrigin`]）を決め直す: テキストが変わっていたら
/// 捨て、Normal モードで打ちかけのないときのキー（コマンドの最初のキー）なら今のカーソルにする。Insert モードの
/// `Ctrl-O` のコマンド・`:norm` が押すキー・ラベルジャンプの途中の文字は、始めたコマンドの中。打つモードの外で Vim の外
/// （マウスなど）から選択が変わったら捨てる（Visual モードの選択を Vim の外で作った）
fn note_undo_origin<T: TextSource + ?Sized>(vim: &mut Vim, event: Event<'_>, view: &View<'_, T>) {
    let revision = view.history.map(EditHistory::revision);
    vim.undo_origin = vim.undo_origin.filter(|origin| origin.revision == revision);
    // ラベルジャンプの途中の文字と `:norm` が押すキーも、始めたコマンドの中（元に戻す段は、跳ぶ・`:norm` を始めた所を
    // 覚える）。置いたカーソルの打ち始め（[`placed_cursors::begin_key`]）は、この 2 つを見ない
    let starts = starts_command(vim, &event) && vim.label_jump.is_none() && !vim.pressing_normal();
    if starts {
        vim.undo_origin = Some(UndoOrigin {
            at: view.selection.start,
            revision,
        });
    } else if matches!(event, Event::SelectionChanged) && !vim.mode().types_text() {
        vim.undo_origin = None;
    }
}

/// 終わりの空の行を足したら覚える Vim の編集か（[`TrailingLine::Edited`]）: テキストを変える依頼のうち、
/// 元に戻す・やり直すを除くもの。戻す・やり直すは前のテキストに戻すだけで、足した行の覚えは戻さない（台帳の決めごと）。
/// やり直せる段を捨てるだけのものも除く（テキストを変えない）
fn is_vim_edit(effect: &VimEffect) -> bool {
    effect.edits_text()
        && !matches!(
            effect,
            VimEffect::Undo | VimEffect::Redo | VimEffect::DropRedo
        )
}

/// 依頼 `effects` を当てたあと、エディタが次の置き換えと一緒に記録するカーソル（`selection` は依頼の前のエディタの
/// カーソル）: 最後の編集より後ろで預けた変える前のカーソル、なければ依頼で動いた所。エディタに任せた編集で動いて
/// 分からなければ `None`
fn recorded_cursor(effects: &[VimEffect], selection: usize) -> Option<usize> {
    /// 最後の依頼が置いたカーソル
    enum Landed {
        /// カーソルを置く依頼をまだ見ていない
        NotSeen,
        /// 置いた位置が分かる
        At(usize),
        /// エディタに任せた編集で動いたので、置いた位置が分からない
        Unknown,
    }
    let mut deposit = None;
    let mut editor = Landed::NotSeen;
    for effect in effects.iter().rev() {
        let at = match effect {
            VimEffect::CursorBeforeChange(at) => {
                deposit.get_or_insert(*at);
                continue;
            }
            // テキストもカーソルも変えない
            VimEffect::DropRedo => continue,
            VimEffect::MoveCursor(at) => Landed::At(*at),
            VimEffect::Select(range) => Landed::At(range.start),
            VimEffect::SelectBlock(ranges) => ranges
                .first()
                .map_or(Landed::Unknown, |range| Landed::At(range.start)),
            VimEffect::Replace { range, text, .. } => Landed::At(range.start + text.len()),
            // エディタに任せた編集で動いた所は分からない
            effect if effect.edits_text() => Landed::Unknown,
            _ => continue,
        };
        if matches!(editor, Landed::NotSeen) {
            editor = at;
        }
        // 編集より前に預けたものは、その編集が使った
        if effect.edits_text() {
            break;
        }
    }
    deposit.or(match editor {
        Landed::NotSeen => Some(selection),
        Landed::At(at) => Some(at),
        Landed::Unknown => None,
    })
}

/// キーの入口の読み替え: `PageDown` / `PageUp`（修飾キーなし）は `Ctrl-F` / `Ctrl-B`（1 画面。Vim と同じ）。
/// Ctrl の一部を別のキーに割り当て直している環境では、Ctrl-F / Ctrl-B が届かないため。
/// 入口で読み替えるので、`.` とマクロにも `Ctrl-F` / `Ctrl-B` として残る（どのモードでも同じ。
/// Insert・置換・コマンドラインのモードでは受け取らず、エディタに任せる）
fn paged(input: KeyInput) -> KeyInput {
    let ch = match (input.key, input.modifier) {
        (Key::PageDown, Modifier::None) => 'f',
        (Key::PageUp, Modifier::None) => 'b',
        _ => return input,
    };
    KeyInput {
        key: Key::Char(ch),
        modifier: Modifier::Control,
        ..input
    }
}

/// キーの入口の読み替え: ほかのキーの別名の Ctrl と文字（[`keymap::control_alias`]。`Ctrl-H` は Backspace、
/// Normal・Visual の `Ctrl-N` は下の矢印など）は、修飾キーなしのそのキーにする。入口で読み替えるので、`.` と
/// マクロにも読み替えた先のキーとして残り、どこでもそのキーを打ったのと同じに動く。`typing` は、文字を打つ
/// モード（Insert・置換）か
fn unaliased(input: KeyInput, typing: bool) -> KeyInput {
    let (Key::Char(ch), Modifier::Control) = (input.key, input.modifier) else {
        return input;
    };
    match keymap::control_alias(ch, typing) {
        Some(key) => KeyInput {
            key,
            modifier: Modifier::None,
            ..input
        },
        None => input,
    }
}

/// 打ったキーそのものが表のキー（文字か、Ctrl と文字）なら、そのキー。矢印・Enter・Backspace（引く前に `h` `j`
/// `k` `l` `+` に読み替える）や Shift と矢印など、表の外のキーと、キーでない入力は `None`（使った割り当てとして
/// 数えない）。`PageDown` / `PageUp` は、入口で読み替えた `Ctrl-F` / `Ctrl-B` にする（読み替えたあとの状態は、
/// `Ctrl-F` / `Ctrl-B` を打ったときと同じ）
fn pressed_key(event: Event<'_>) -> Option<keymap::VimKey> {
    let Event::Key(input) = event else {
        return None;
    };
    let input = paged(input);
    match (input.key, input.modifier) {
        (Key::Char(ch), Modifier::None) => Some(keymap::VimKey::Char(ch)),
        (Key::Char(ch), Modifier::Control) => Some(keymap::VimKey::Control(ch)),
        _ => None,
    }
}

/// 1 回の [`Vim::handle`] の間の作業場所。状態（`vim`）を書き換え、エディタへの依頼を `out` に積む
struct Step<'v, 'a, T: TextSource + ?Sized> {
    vim: &'v mut Vim,
    /// このキーで当てるコマンドのレジスタ（前のキーまでに `"a` などで選んだもの。打ちかけのキーを捨てても、
    /// このキーの間は残す）
    register: Option<RegisterName>,
    /// このキーで当てるオペレータの範囲の形（前のキーまでに `dv` などで決めたもの。[`Pending::force`]。
    /// テキストオブジェクトや検索の確定は、打ちかけを捨ててから当てるので、このキーの間は残す）
    force: Option<VisualKind>,
    /// このキーのモーションで消したものは、1 行の中でも `"1` に入れる（`%` `(` `)` `{` `}` `` ` `` `/` `?` `n` `N`
    /// `*` `#`。Neovim の `use_reg_one`。[`crate::vim::state::Removal::numbered`]）
    register_one: bool,
    /// `:` で確定した Ex コマンドを始めたときのカーソル（`:` を開く前の位置へ戻した所。[`Step::ex_cursor`]）
    ex_origin: Option<usize>,
    /// 打ったキーそのものが表のキーなら、そのキー（[`pressed_key`]）。表の行を使ったと
    /// 数えるのは、このキーで引いた行だけ（矢印で引いた `h` や、Shift と矢印で打つ `v` は数えない）
    pressed: Option<keymap::VimKey>,
    text: VimText<'a, T>,
    view: &'v View<'a, T>,
    out: Vec<VimEffect>,
    /// このキーで、`.` で繰り返せる変更を終えた（置いたカーソルのそれぞれでも繰り返す。[`Step::cascade`]）
    finished_change: bool,
    /// このキーで、オペレータを当てずに Visual モードを抜けた（Esc・同じ `v`・`gt`・選択の語を探す `*`、行ごとの
    /// マクロなど）。回数付きの `v` が選び直す大きさ（[`super::state::Reselect`]）を覚えない
    escaped_visual: bool,
    /// このキーで Insert モードを抜けて変更を終えたなら、入力した範囲（入力の始まりから、抜ける前のカーソルまで）。
    /// 置いたカーソルのそれぞれで繰り返すとき、入力を始める所がここに重なったカーソルは、主のカーソルとまとめる
    /// （[`Step::cascade`]）
    left_insert: Option<std::ops::Range<usize>>,
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// このキーの出来事を、種類ごとの処理へ渡す（Vim が受けなかったら `false`）。
    /// `rewind_jumps` は、回数付きの元に戻すの途中で残っている段の数
    fn dispatch(&mut self, event: Event<'_>, rewind_jumps: usize) -> bool {
        match event {
            Event::Key(input) => self.key(input),
            Event::CommandLineChanged(input) => {
                self.command_line_changed(input.into_inner());
                true
            }
            Event::CommandLineSubmitted(input) => {
                self.record_macro_step(ReplayStep::Submitted(input.to_string()));
                self.submit_command_line(input.into_inner());
                self.finish_recording();
                true
            }
            Event::CommandLineCancelled => {
                self.record_macro_step(ReplayStep::Cancelled);
                self.cancel_command_line();
                self.finish_recording();
                true
            }
            Event::Activated => {
                self.activate();
                true
            }
            // Vim の外（マウスなど）で選択が変わったら、ラベルジャンプの途中はやめる
            Event::SelectionChanged => {
                self.vim.label_jump = None;
                if rewind_jumps > 0 {
                    // 回数付きの元に戻すの途中の段: 置いた所を次の段の飛ぶ前の位置として覚える（`''` はまだ決めない）
                    self.vim.rewind_jumps = rewind_jumps - 1;
                    let cursor = self.cursor();
                    self.remember_rewind_jump(cursor);
                } else {
                    // 元に戻したカーソルをエディタが置いて知らせたら、戻す前に覚えた `''` を決める
                    self.settle_jump_after_insert();
                }
                self.selection_changed();
                true
            }
            Event::InsertCursorMoved { from } => {
                self.insert_cursor_moved(from);
                true
            }
            Event::ClipboardRead(text) => {
                self.clipboard_read(text.into_inner());
                true
            }
            Event::SelectionCopied => {
                self.selection_copied();
                true
            }
            Event::NormalKeysFinished => {
                self.vim.normal_keys_finished();
                true
            }
            Event::CursorToggledAt(at) => self.toggle_cursor_by_click(at),
        }
    }

    // MARK: キーの入口

    /// Normal / Visual モードで Vim が使う Ctrl のキー（キーの割り当ての表に Ctrl の行があるもの。
    /// [`keymap::binds_ctrl`]）。`Ctrl-[` `Ctrl-C` は入口で Esc に読み替えている。
    /// 文字でないキー（矢印など）は、Ctrl が付いていても Vim のキーとして扱う
    fn binds_ctrl(&self, key: Key) -> bool {
        match key {
            Key::Char(ch) => keymap::binds_ctrl(self.vim.settings.bindings, ch),
            _ => true,
        }
    }

    fn key(&mut self, input: KeyInput) -> bool {
        let input = paged(input);
        let input = match (&self.vim.mode, self.vim.pending.continuation) {
            // コマンドラインのキーは、入力欄を持つホストが受ける（ここでは読み替えない）。前置き（`g` `<Leader>`
            // など）のあとも読み替えない（`g Ctrl-N` は `gj` にならない。Neovim と同じ）
            (Mode::CommandLine(_), _)
            | (Mode::Normal | Mode::Visual(_), Some(Continuation::Lead(_))) => input,
            (Mode::Insert(_) | Mode::Replace(_), _) => unaliased(input, true),
            // `r` のあとの `Ctrl-J` `Ctrl-M` は Enter（`r Enter` と同じく改行に置き換える）
            (Mode::Normal | Mode::Visual(_), Some(Continuation::Char(CharCommand::Replace))) => {
                unaliased(input, true)
            }
            (Mode::Normal | Mode::Visual(_), _) => unaliased(input, false),
        };
        // ラベルジャンプの途中は、表を引かずに打った文字・ラベルとして受ける（`.` も繰り返しにしない）
        if self.vim.label_jump.is_some() {
            return self.label_jump_key(input);
        }
        if input.modifier == Modifier::Shift {
            // Insert モードの Shift-Tab は、リストの項目の行なら字下げを浅くする（でなければエディタに任せる）
            return self.list_key(input.key, input.modifier) || self.shift_arrow(input);
        }
        let (key, control) = match (input.key, input.modifier) {
            (_, Modifier::Primary | Modifier::Shift) => return false,
            // Insert モードの Delete は、`.` で繰り返せるよう Vim が消す（`Ctrl-R` のあとは受けない）
            (Key::Delete, Modifier::None) if matches!(&self.vim.mode, Mode::Insert(insert) if insert.register.is_none()) => {
                (Key::Delete, false)
            }
            // 表のためのキーと、修飾キーの付いた PageDown / PageUp は使わない（Shell も渡さない）
            (Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::F2, _) => {
                return false;
            }
            (Key::Char('[' | 'c'), Modifier::Control) => (Key::Escape, false),
            (key, modifier) => (key, modifier == Modifier::Control),
        };
        match self.vim.mode {
            // `Ctrl-R` のあとの `Ctrl-O` はレジスタの入れ方（`Ctrl-R Ctrl-O a`）
            Mode::Insert(ref insert)
                if control && key == Key::Char('o') && insert.register.is_none() =>
            {
                self.insert_one_command(input);
                true
            }
            Mode::Insert(ref insert) => {
                // `Ctrl-R` のあとのレジスタの名前は、打った文字ではない（入れたなら `insert_register.rs` が入力の
                // 始まりを置く）
                let register_name = insert.register.is_some();
                let pending = self.escape_pending();
                let handled = self.insert_key(key, control, input);
                if !register_name {
                    self.start_typing(key, control, pending);
                }
                handled
            }
            // 受け取ったキーだけ `.` とマクロに記録する（矢印などエディタに任せたキーは、Insert モードと同じく残さない）
            Mode::Replace(_) => {
                match self.replace_takes(key, control) {
                    replace::Taking::Pass => return false,
                    // テキストの先頭での Backspace は何もしない。`.` にも残さない（Vim と同じ）
                    replace::Taking::Nothing => return true,
                    replace::Taking::Key => {}
                }
                self.record_macro_step(ReplayStep::Key(input));
                self.record_key(key, control, input);
                self.replace_key(key, control, input);
                self.finish_recording();
                true
            }
            Mode::CommandLine(_) => false,
            // Vim が使わない Ctrl のキーは受け取らず、打ちかけのキーも残す。アプリのショートカット
            // （Linux では修飾キーが Ctrl なので Ctrl-S の保存など）に任せる
            Mode::Normal | Mode::Visual(_) if control && !self.binds_ctrl(key) => false,
            Mode::Normal | Mode::Visual(_) => {
                self.settle_jump_after_insert();
                self.record_macro_step(ReplayStep::Key(input));
                if self.repeat_key(key, control, input) {
                    return true;
                }
                self.record_key(key, control, input);
                let visual_before = self.vim.mode.visual();
                let before = self.vim.visual_to_remember(&self.text);
                let visual_from = visual_before.map(|visual| self.visual_change_from(visual));
                let out_from = self.out.len();
                self.normal_key(key, control);
                if let Some(visual) = visual_before {
                    self.finish_visual_command(visual.head, out_from);
                }
                // Visual モードの選択を変えたなら、元に戻す段が覚えるカーソルは選択の頭（オペレータは自分で出す）
                if let Some(from) = visual_from
                    && !self
                        .out
                        .iter()
                        .any(|effect| matches!(effect, VimEffect::CursorBeforeChange(_)))
                {
                    self.change_from_before_edits(from);
                }
                if let (Some(before), Some(visual)) = (before, visual_before)
                    && self.vim.mode.visual().is_none()
                {
                    // `gv` と `:'<,'>` のために、抜ける直前の選択を覚えておく
                    self.vim.memory.last_visual = Some(before);
                    // オペレータを当てたなら（Ex コマンドは除く）、回数付きの `v` のために選択の大きさを覚える
                    if !self.escaped_visual && !matches!(self.vim.mode, Mode::CommandLine(_)) {
                        self.vim.memory.reselect = Some(self.reselect_of(visual, before.column));
                    }
                    self.record_visual_selection(input.at);
                }
                self.finish_recording();
                true
            }
        }
    }

    /// Vim を ON にしたとき: Normal モードにして、カーソルを置ける位置に丸める
    fn activate(&mut self) {
        self.vim.mode = Mode::Normal;
        self.clear_pending();
        self.vim.label_jump = None;
        let target = self.text.clamp_normal(self.view.selection.start);
        self.move_cursor(target);
    }

    // MARK: 基本の操作

    /// Normal モードのカーソル（Visual モードでは動かす側の端）
    fn cursor(&self) -> usize {
        self.vim
            .mode
            .visual()
            .map_or(self.view.selection.start, |visual| visual.head)
    }

    /// 行を移るときに保つ列（Neovim の `curswant`）。`j` `k` `$` のあとはその列、ほかは `from` の列
    /// （タブの上ならタブの最後の桁）。
    ///
    /// 矩形選択の中だけは、タブの最初の桁にする。矩形の列は書記素の数で決めるので、タブの最後の桁の真下へ
    /// 動くと、タブの行でタブより右の文字まで矩形に入ってしまう（`<C-v>jd` で余分に消す）
    fn kept_column(&self, from: usize) -> DisplayColumn {
        let in_block = matches!(
            self.vim.mode.visual(),
            Some(Visual {
                kind: VisualKind::Block,
                ..
            })
        );
        self.vim.memory.desired_column.unwrap_or_else(|| {
            let width = self.tab_width();
            DisplayColumn::At(if in_block {
                self.text.display_column(from, width)
            } else {
                self.text.cursor_display_column(from, width)
            })
        })
    }

    /// 行単位の `d` `>` `<` `:m` `:t` のあと、`from` で保っていた列へ置く（[`operator::Landing`]。Insert モードの
    /// `Ctrl-O` のコマンドなら、行末の後ろにも置く）
    fn kept_landing(&self, from: usize) -> operator::Landing {
        operator::Landing::Kept {
            column: self.kept_column(from),
            tab_width: self.tab_width(),
            past_end: self.vim.one_command.is_some(),
        }
    }

    /// タブの幅（見た目の列を数えるのに使う。zz は字下げの幅と同じ。`:set ts` は両方を変える）
    fn tab_width(&self) -> TabWidth {
        self.vim.settings.shift_width
    }

    fn clear_pending(&mut self) {
        self.vim.pending = Pending::default();
    }

    /// オペレータの前と後の回数を掛け合わせて取り出す（なければ 1）
    fn take_count(&mut self) -> usize {
        let pending = &mut self.vim.pending;
        let operator_count = pending
            .operator
            .as_mut()
            .and_then(|(_, count)| count.take());
        let count = operator_count.unwrap_or(1) * pending.count.take().unwrap_or(1);
        count.max(1)
    }

    fn move_cursor(&mut self, offset: usize) {
        self.out.push(VimEffect::MoveCursor(offset));
    }

    /// 次の置き換えの、変える前のカーソルを `offset` にする（元に戻す段が覚えるカーソル。[`VimEffect::CursorBeforeChange`]）。
    /// エディタがその置き換えと一緒に記録するカーソル（ここまでの依頼で預けた所か、動いた所）と同じなら出さない。
    /// 打ち始めのカーソルが使えれば、外側の入口で入れ替える（[`Self::tell_undo_origin`]）
    pub(super) fn change_from(&mut self, offset: usize) {
        if recorded_cursor(&self.out, self.view.selection.start) != Some(offset) {
            self.out.push(VimEffect::CursorBeforeChange(offset));
        }
    }

    /// 外側の入口の依頼を積み終えたら、打ち始めのカーソル（[`UndoOrigin`]。まだ何も変えていないもの）をエディタに
    /// 伝える（[`VimEffect::CursorBeforeChange`]。元に戻す段が覚え、元に戻すとそこへ戻る。Neovim 0.13）。
    ///
    /// - テキストを変える依頼があれば、最初のものの前に入れ、それまでに積んだ変える前のカーソル（コマンドが置く
    ///   範囲の頭など。打ち始めのカーソルがないときのもの）は除く。伝えたら捨てる
    /// - 元に戻す・やり直すが先にあれば、伝えずに捨てる（テキストが変わる）
    /// - 打つモードに入った（`typing` は受ける前に打つモードだったか）なら、最後に足す（打つモードの段のまとまりに
    ///   預け、打った文字の段が覚える）。捨てない
    fn tell_undo_origin(&mut self, typing: bool) {
        let Some(origin) = self.vim.undo_origin else {
            return;
        };
        let first = self.out.iter().position(|effect| {
            is_vim_edit(effect) || matches!(effect, VimEffect::Undo | VimEffect::Redo)
        });
        let Some(first) = first else {
            if !typing && self.vim.mode().types_text() {
                self.out.push(VimEffect::CursorBeforeChange(origin.at));
            }
            return;
        };
        self.vim.undo_origin = None;
        if !is_vim_edit(&self.out[first]) {
            return;
        }
        let tail = self.out.split_off(first);
        self.out
            .retain(|effect| !matches!(effect, VimEffect::CursorBeforeChange(_)));
        if recorded_cursor(&self.out, self.view.selection.start) != Some(origin.at) {
            self.out.push(VimEffect::CursorBeforeChange(origin.at));
        }
        self.out.extend(tail);
    }

    /// [`Self::change_from`] を、積んだ依頼のうち最初にテキストを変えるものの前に入れる（変えるものがなければ何もしない）
    fn change_from_before_edits(&mut self, offset: usize) {
        let Some(first) = self.out.iter().position(VimEffect::edits_text) else {
            return;
        };
        if recorded_cursor(&self.out[..first], self.view.selection.start) != Some(offset) {
            self.out
                .insert(first, VimEffect::CursorBeforeChange(offset));
        }
    }

    /// Normal モードならカーソルを、Visual モードなら選択の動く側の端を動かす
    fn move_cursor_or_head(&mut self, offset: usize) {
        let target = self.text.clamp_normal(offset);
        match self.vim.mode.visual() {
            Some(visual) => self.set_visual(Visual {
                head: target,
                ..visual
            }),
            None => self.move_cursor(target),
        }
    }

    /// 積んだカーソルの移動を取り消す（あとで決め直すとき）
    fn remove_cursor_moves(&mut self) {
        self.out
            .retain(|effect| !matches!(effect, VimEffect::MoveCursor(_)));
    }

    /// テキストを変えたら、上下に動くときの列は決め直す（`r` `p` `~` のあとの `j` は今の列から。Vim と同じ）。
    /// 元に戻す段は変わった行だけを保存する（[`SavedLines::Changed`]）
    fn replace(&mut self, range: Range<usize>, text: impl Into<String>) {
        self.replace_saving(range, text, SavedLines::Changed);
    }

    /// [`Self::replace`] と同じだが、元に戻す段が保存する行を `saved` にする（Neovim がコマンドの範囲の全部を
    /// 保存するなら [`SavedLines::Range`]）
    fn replace_saving(&mut self, range: Range<usize>, text: impl Into<String>, saved: SavedLines) {
        self.vim.memory.desired_column = None;
        let text = text.into();
        // 範囲の全部を保存するもの（Neovim の `u_save`）は、何も変えなくても Neovim が段を作り、やり直せる段を捨てる。
        // zz は何も変えない段は作らないが、やり直せる段は同じく捨てる
        if saved == SavedLines::Range && text == self.text.substring(range.clone()) {
            self.drop_redo();
            return;
        }
        self.out.push(VimEffect::Replace {
            range,
            text: text.into(),
            saved,
        });
    }

    /// 何も変えない変更をした: やり直せる段を捨てる（[`VimEffect::DropRedo`]）
    fn drop_redo(&mut self) {
        self.out.push(VimEffect::DropRedo);
    }

    /// [`Self::replace`] と同じだが、何も変えないなら置き換えずに、やり直せる段を捨てる（Neovim が変える前に段を
    /// 始めるもの: 同じ文字への `r`、文字でないものの `~`）
    fn replace_or_drop_redo(&mut self, range: Range<usize>, text: String) {
        if text == self.text.substring(range.clone()) {
            self.vim.memory.desired_column = None;
            self.drop_redo();
        } else {
            self.replace(range, text);
        }
    }

    /// `range` を `text` に置き換え、置き換えたあとのテキストで決めた位置（`cursor`）へカーソルを動かす
    fn replace_and_move(
        &mut self,
        range: Range<usize>,
        text: String,
        cursor: impl FnOnce(&VimText<'_, Patched<'_, T>>) -> usize,
    ) {
        self.replace_saving_and_move(range, text, SavedLines::Changed, cursor);
    }

    /// [`Self::replace_and_move`] と同じだが、元に戻す段が保存する行を `saved` にする
    fn replace_saving_and_move(
        &mut self,
        range: Range<usize>,
        text: String,
        saved: SavedLines,
        cursor: impl FnOnce(&VimText<'_, Patched<'_, T>>) -> usize,
    ) {
        let target = self.after(range.clone(), &text, cursor);
        self.replace_saving(range, text, saved);
        self.move_cursor(target);
    }

    /// [`Self::replace_saving_and_move`] と同じだが、中身が変わらなければ置き換えない
    /// （変わらない編集で、`.` の記録や元に戻す履歴を増やさないため）
    fn replace_changed_and_move(
        &mut self,
        range: Range<usize>,
        text: String,
        saved: SavedLines,
        cursor: impl FnOnce(&VimText<'_, Patched<'_, T>>) -> usize,
    ) {
        let target = self.after(range.clone(), &text, cursor);
        // 範囲の全部を保存するものは、変わらなくても渡す（やり直せる段を捨てる: [`Self::replace_saving`]）
        if saved == SavedLines::Range || text != self.text.substring(range.clone()) {
            self.replace_saving(range, text, saved);
        }
        self.move_cursor(target);
    }

    /// 割り当ての表の行か Ex コマンドの一覧の行を使った（[`super::Vim::used`]）。再生の中なら何もしない
    fn note_use(&mut self, used: VimUse) {
        if !self.vim.replaying() {
            self.vim.used = Some(used);
        }
    }

    fn notify(&mut self, notice: Notice) {
        if notice.is_error() {
            self.vim.failed = true;
        }
        self.out.push(VimEffect::Notify(notice));
    }

    /// 編集を当てたあとのテキストで値を求める
    fn after<R>(
        &self,
        range: Range<usize>,
        replacement: &str,
        f: impl FnOnce(&VimText<'_, Patched<'_, T>>) -> R,
    ) -> R {
        let patched = self.text.patched(range, replacement);
        f(&VimText::new(&patched))
    }
}
