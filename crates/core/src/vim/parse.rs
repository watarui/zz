//! キーを読む: Normal・Visual で打ったキーを 1 つずつ受け取り、コマンドを打ち終えたら [`Command`] を返す
//! （[`parse`]）。
//!
//! テキストを見ない純粋な関数で、打ちかけ（[`Pending`]）を受け取り、続きを待つなら新しい打ちかけを返す。
//! 打ちかけは決まった大きさの値で、どんなキーの列でも大きくならない（回数は頭打ち、レジスタの名前は上書き）。
//! キーの意味は割り当ての表（[`Keymap`]）から引き、Vim の文法（回数・レジスタ・同じオペレータを重ねる形・Esc）は
//! ここで読む。Insert・置換・コマンドラインのキーは読まない。

use crate::key::{Key, KeyInput, Modifier, VimKey};

use super::command::{
    Command, CommandKind, Count, MarkName, Motion, Operation, Operator, PendingOperator,
    RegisterName, Replay, Scope, Target, TextObject, VisualKind,
};
use super::keymap::{Bound, CharCommand, Keymap, Lead, Place, object_kind};

/// キーを読むときに見る、Vim の今の様子
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub keymap: &'a Keymap,
    pub mode: CommandMode,
    pub recording: Recording,
}

/// コマンドを打つモード
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandMode {
    Normal,
    Visual(VisualKind),
}

/// マクロを記録しているか（記録中の `q` は、レジスタを待たずに記録を止める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recording {
    Stopped,
    Running,
}

/// 打ちかけ: コマンドを打ち終えるまでのキー（`2d3` `dg` `di` `"a2`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pending {
    /// `"a` などで選んだレジスタ
    register: Option<RegisterName>,
    /// レジスタの名前・オペレータの前に打ち終えた回数（あとの回数と掛ける）
    before: Option<Count>,
    /// 打っている回数
    count: Option<Count>,
    operator: Option<PendingOperator>,
    continuation: Option<Continuation>,
}

/// 続きの待ち: 次のキーの読み方（なければ表を引く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Continuation {
    /// 前置き（`g` `Z` `z` `]` `[` `<Leader>`）のあとのキー
    Lead(Lead),
    /// `r` `f` `m` などのあとの 1 文字
    Char(CharCommand),
    /// オペレータ・Visual のあとの `i` `a` に続く、テキストオブジェクトの中身
    Object(Scope),
}

/// 1 つのキーを読んだ結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parsed {
    /// 続きを待つ
    Incomplete(Pending),
    /// コマンドを打ち終えた
    Complete(Command),
    /// Esc（`Ctrl-[` `Ctrl-C` も）: 打ちかけを捨てる。Visual なら抜ける
    Escaped,
    /// 打ちかけだけを捨てる（1 文字・テキストオブジェクトを待っているときの Esc と、Tab）
    Cancelled,
    /// 受け付けないキー: 打ちかけを捨てて失敗にする（Neovim が鳴らすときで、マクロはそこで止まる）
    Refused,
    /// Vim のキーでない（Cmd・Shift の付いたキー、表にない Ctrl のキーなど）。打ちかけは変えず、アプリに任せる
    Passed,
}

impl Pending {
    /// 何も打ちかけていないか
    #[must_use]
    pub fn is_idle(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub const fn continuation(&self) -> Option<Continuation> {
        self.continuation
    }

    /// 前置き（`g` `z` `<Leader>` など）のあとのキーを待っていれば、その前置き
    #[must_use]
    pub const fn lead(&self) -> Option<Lead> {
        match self.continuation {
            Some(Continuation::Lead(lead)) => Some(lead),
            _ => None,
        }
    }

    /// Neovim なら Normal のコマンドを 1 つ終えた所（何も打ちかけていないか、レジスタの名前かオペレータを打ち終えた）
    pub(super) fn ends_normal_command(&self) -> bool {
        self.is_idle()
            || (self.continuation.is_none() && (self.register.is_some() || self.operator.is_some()))
    }

    /// 今打っている回数（オペレータ・レジスタの名前の前に打ち終えた回数は含まない。`2d3` なら 3）
    #[must_use]
    pub const fn count(&self) -> Option<Count> {
        self.count
    }

    /// 待っているオペレータ
    #[must_use]
    pub const fn operator(&self) -> Option<PendingOperator> {
        self.operator
    }

    /// 今キーを打つ場所（オペレータを待っていれば、そのあと）
    #[must_use]
    pub const fn place(&self, mode: CommandMode) -> Place {
        match (self.operator, mode) {
            (Some(pending), _) => Place::AfterOperator(pending.operator),
            (None, CommandMode::Normal) => Place::Normal,
            (None, CommandMode::Visual(kind)) => Place::Visual(kind),
        }
    }

    /// ステータスバーに出す打ちかけのキー（`2"ad`）。前に打ち終えた回数・レジスタ・オペレータ・範囲の形・回数・
    /// 続きの待ちの順に並べる
    #[must_use]
    pub fn typed(&self) -> String {
        let mut typed = String::new();
        if let Some(before) = self.before {
            typed.push_str(&before.get().to_string());
        }
        if let Some(register) = self.register {
            typed.push('"');
            typed.push(register.key());
        }
        if let Some(pending) = self.operator {
            typed.push_str(pending.operator.key());
            typed.push_str(match pending.forced {
                None => "",
                Some(VisualKind::Char) => "v",
                Some(VisualKind::Line) => "V",
                Some(VisualKind::Block) => "^V",
            });
        }
        if let Some(count) = self.count {
            typed.push_str(&count.get().to_string());
        }
        match self.continuation {
            None => {}
            Some(Continuation::Lead(lead)) => typed.push_str(lead.key()),
            Some(Continuation::Char(command)) => typed.push(command.key()),
            Some(Continuation::Object(Scope::Inner)) => typed.push('i'),
            Some(Continuation::Object(Scope::Around)) => typed.push('a'),
        }
        typed
    }
}

/// 打ちかけ `pending` に続けてキー `input` を読む
#[must_use]
pub fn parse(context: &Context, pending: Pending, input: KeyInput) -> Parsed {
    match read(context, &pending, input) {
        None => Parsed::Passed,
        Some(Read::Escape) => match pending.continuation {
            Some(Continuation::Char(_) | Continuation::Object(_)) => Parsed::Cancelled,
            Some(Continuation::Lead(_)) | None => Parsed::Escaped,
        },
        Some(read) => pending.next(context, read),
    }
}

/// 読み替えたあとのキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Escape,
    /// 修飾なしのキー
    Key(Key),
    /// Ctrl と文字（表に Ctrl の行があるもの）
    Control(char),
}

/// キーを読み替える。Vim のキーでなければ `None`。
///
/// - PageDown・PageUp は `Ctrl-F` `Ctrl-B`、`Ctrl-[` `Ctrl-C` は Esc
/// - ほかのキーの別名の Ctrl は、そのキー（Neovim と同じ）。`Ctrl-H` は Backspace、`Ctrl-M` は Enter、
///   `Ctrl-J` `Ctrl-N` は下、`Ctrl-P` は上。`r` のあとは文字を打つときと同じく、`Ctrl-J` は Enter、`Ctrl-I` は
///   Tab。前置きのあとは読み替えない（`g Ctrl-N` は `gj` にならない）
/// - Cmd・Shift の付いたキー、表のためのキー（Delete・Home・End・F2）、表に行のない Ctrl のキーは、Vim のキーでない
fn read(context: &Context, pending: &Pending, input: KeyInput) -> Option<Read> {
    match (input.key, input.modifier) {
        (_, Modifier::Primary | Modifier::Shift) => None,
        (Key::PageDown, Modifier::None) => Some(Read::Control('f')),
        (Key::PageUp, Modifier::None) => Some(Read::Control('b')),
        (Key::Escape, _) | (Key::Char('[' | 'c'), Modifier::Control) => Some(Read::Escape),
        (Key::Char(ch), Modifier::Control) => match alias(ch, pending.continuation) {
            Some(key) => Some(Read::Key(key)),
            None => context.keymap.binds_ctrl(ch).then_some(Read::Control(ch)),
        },
        (Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::F2, _)
        | (_, Modifier::Control) => None,
        (key, Modifier::None) => Some(Read::Key(key)),
    }
}

/// 打つモードで（`r` のあとも）、Ctrl と `ch` がほかのキーの別名なら、そのキー
#[must_use]
pub const fn typing_alias(ch: char) -> Option<Key> {
    match ch {
        'h' => Some(Key::Backspace),
        'j' | 'm' => Some(Key::Enter),
        'i' => Some(Key::Tab),
        _ => None,
    }
}

/// Ctrl と `ch` が、ほかのキーの別名なら、そのキー（Normal・Visual モード。`continuation` は続きの待ち）
#[must_use]
pub const fn alias(ch: char, continuation: Option<Continuation>) -> Option<Key> {
    match (continuation, ch) {
        (Some(Continuation::Lead(_)), _) => None,
        (Some(Continuation::Char(CharCommand::Replace)), 'i' | 'j') | (_, 'h' | 'm') => {
            typing_alias(ch)
        }
        (_, 'j' | 'n') => Some(Key::Down),
        (_, 'p') => Some(Key::Up),
        _ => None,
    }
}

/// 表を引く文字: 矢印・Backspace・Enter は `h` `l` `k` `j` `+`（Neovim と同じ）。Tab は `None`（Neovim の
/// `Ctrl-I` と違い、何もしない）
const fn command_char(key: Key) -> Option<char> {
    match key {
        Key::Char(ch) => Some(ch),
        Key::Left | Key::Backspace => Some('h'),
        Key::Right => Some('l'),
        Key::Up => Some('k'),
        Key::Down => Some('j'),
        Key::Enter => Some('+'),
        Key::Tab
        | Key::Escape
        | Key::Delete
        | Key::Home
        | Key::End
        | Key::PageUp
        | Key::PageDown
        | Key::F2 => None,
    }
}

impl Pending {
    fn next(mut self, context: &Context, read: Read) -> Parsed {
        match self.continuation.take() {
            Some(Continuation::Char(command)) => self.char_argument(command, read),
            Some(Continuation::Object(scope)) => match read {
                Read::Key(Key::Char(ch)) => object_kind(ch).map_or(Parsed::Refused, |kind| {
                    self.object(TextObject { kind, scope })
                }),
                Read::Key(_) | Read::Control(_) | Read::Escape => Parsed::Refused,
            },
            Some(Continuation::Lead(Lead::Leader)) => match read {
                Read::Key(Key::Char(ch)) => context
                    .keymap
                    .leader
                    .command(ch)
                    // `<Leader>` の前の回数とレジスタは使わない
                    .map_or(Parsed::Refused, |id| {
                        Parsed::Complete(Command {
                            count: None,
                            register: None,
                            kind: CommandKind::App(id),
                        })
                    }),
                Read::Key(_) | Read::Control(_) | Read::Escape => Parsed::Refused,
            },
            Some(Continuation::Lead(lead)) => match table_key(read) {
                Some(key) => {
                    let place = self.place(context.mode);
                    context
                        .keymap
                        .lookup(Some(lead), key, place)
                        .map_or(Parsed::Refused, |bound| self.bound(context, bound))
                }
                None => Parsed::Cancelled,
            },
            None => match table_key(read) {
                Some(key) => self.first(context, key),
                None => Parsed::Cancelled,
            },
        }
    }

    /// 続きの待ちのないキー: 回数・`<Leader>`・同じオペレータを重ねる形を見てから、表を引く
    fn first(mut self, context: &Context, key: VimKey) -> Parsed {
        if self.operator.is_none() && context.keymap.leader.key == Some(key) {
            return self.wait(Continuation::Lead(Lead::Leader));
        }
        if let VimKey::Char(ch) = key {
            if let Some(digit) = ch.to_digit(10)
                && (digit > 0 || self.count.is_some())
            {
                self.count = Count::pushed(self.count, digit);
                return Parsed::Incomplete(self);
            }
            // `gcc` は Neovim では `gc` と別の割り当てなので、間に `v` `V` `Ctrl-V` をはさむと（`gcVc`）`c` は
            // 別のオペレータになって打ちかけをやめる
            if let Some(pending) = self.operator
                && pending.operator.line_key() == ch
                && !(pending.operator == Operator::Comment && pending.forced.is_some())
            {
                return self.operate(pending, Target::Lines);
            }
        }
        let place = self.place(context.mode);
        context
            .keymap
            .lookup(None, key, place)
            .map_or(Parsed::Refused, |bound| self.bound(context, bound))
    }

    /// 表で引いた割り当て先
    fn bound(mut self, context: &Context, bound: Bound) -> Parsed {
        match bound {
            Bound::Motion(motion) => self.motion(motion),
            Bound::Operator(operator) => self.operator_key(context.mode, operator),
            Bound::Lead(lead) => self.wait(Continuation::Lead(lead)),
            Bound::Wait(CharCommand::Record) if context.recording == Recording::Running => {
                self.complete(CommandKind::StopRecording)
            }
            Bound::Wait(command) => self.wait(Continuation::Char(command)),
            Bound::Object(scope) => self.wait(Continuation::Object(scope)),
            Bound::Force(kind) => match self.operator {
                Some(pending) => {
                    self.operator = Some(PendingOperator {
                        forced: Some(kind),
                        ..pending
                    });
                    Parsed::Incomplete(self)
                }
                None => Parsed::Refused,
            },
            Bound::Command(CommandKind::CommandLine(kind, _)) => {
                self.complete(CommandKind::CommandLine(kind, self.operator))
            }
            Bound::Command(CommandKind::SelectMatch(direction)) => match self.operator {
                Some(pending) => self.operate(pending, Target::Match(direction)),
                None => self.complete(CommandKind::SelectMatch(direction)),
            },
            // オペレータのあとで効くほかのコマンド（`Ctrl-R`）は、オペレータを捨てる
            Bound::Command(command) => self.complete(command),
        }
    }

    /// オペレータのキー: Visual なら選択に当て、オペレータを待っていなければ待つ。待っているオペレータと同じなら
    /// 行に当てる（`gugu`）。オペレータのあとの `gc` は、どのオペレータでもコメントの行（`dgc` `gcgc`）
    fn operator_key(mut self, mode: CommandMode, operator: Operator) -> Parsed {
        match (mode, self.operator) {
            (CommandMode::Visual(_), _) => self.complete(CommandKind::Operate(Operation {
                operator,
                target: Target::Selection,
                forced: None,
            })),
            (CommandMode::Normal, None) => {
                self.before = Count::times(self.before, self.count.take());
                self.operator = Some(PendingOperator {
                    operator,
                    forced: None,
                });
                Parsed::Incomplete(self)
            }
            (CommandMode::Normal, Some(pending)) if operator == Operator::Comment => {
                self.operate(pending, Target::Comments)
            }
            (CommandMode::Normal, Some(pending)) if operator == pending.operator => {
                self.operate(pending, Target::Lines)
            }
            (CommandMode::Normal, Some(_)) => Parsed::Refused,
        }
    }

    /// `r` `f` `m` などのあとの 1 文字。Enter は `r` のあとだけ改行、Tab はタブ
    fn char_argument(mut self, command: CharCommand, read: Read) -> Parsed {
        let ch = match (read, command) {
            (Read::Key(Key::Char(ch)), _) => ch,
            (Read::Key(Key::Enter), CharCommand::Replace) => '\n',
            (Read::Key(Key::Tab), _) => '\t',
            _ => return Parsed::Refused,
        };
        match command {
            CharCommand::Replace => self.complete(CommandKind::ReplaceChar(ch)),
            CharCommand::Find(find) => self.motion(Motion::FindChar { find, target: ch }),
            CharCommand::SetMark => match MarkName::parse(ch) {
                Some(name @ (MarkName::Letter(_) | MarkName::Context)) => {
                    self.complete(CommandKind::SetMark(name))
                }
                Some(MarkName::LastSelection(_) | MarkName::LastInsert) | None => Parsed::Refused,
            },
            CharCommand::JumpMark(jump) => MarkName::parse(ch).map_or(Parsed::Refused, |name| {
                self.motion(Motion::Mark { name, jump })
            }),
            CharCommand::Record => match RegisterName::parse(ch) {
                Some(name @ (RegisterName::Named(_) | RegisterName::Append(_))) => {
                    self.complete(CommandKind::Record(name))
                }
                _ => Parsed::Refused,
            },
            CharCommand::Play => Replay::parse(ch).map_or(Parsed::Refused, |replay| {
                self.complete(CommandKind::Play(replay))
            }),
            // レジスタの前の回数は、あとの回数と掛ける（`2"a3yy` は 6 行。Neovim と同じ）
            CharCommand::Register => match RegisterName::parse(ch) {
                Some(name) => {
                    self.register = Some(name);
                    self.before = Count::times(self.before, self.count.take());
                    Parsed::Incomplete(self)
                }
                None => Parsed::Refused,
            },
        }
    }

    fn wait(mut self, continuation: Continuation) -> Parsed {
        self.continuation = Some(continuation);
        Parsed::Incomplete(self)
    }

    /// モーション: オペレータを待っていればその範囲、でなければ動く
    fn motion(self, motion: Motion) -> Parsed {
        match self.operator {
            Some(pending) => self.operate(pending, Target::Motion(motion)),
            None => self.complete(CommandKind::Move(motion)),
        }
    }

    /// テキストオブジェクト: オペレータを待っていればその範囲、でなければ（Visual）選ぶ
    fn object(self, object: TextObject) -> Parsed {
        match self.operator {
            Some(pending) => self.operate(pending, Target::Object(object)),
            None => self.complete(CommandKind::SelectObject(object)),
        }
    }

    fn operate(self, pending: PendingOperator, target: Target) -> Parsed {
        self.complete(CommandKind::Operate(Operation {
            operator: pending.operator,
            target,
            forced: pending.forced,
        }))
    }

    fn complete(self, kind: CommandKind) -> Parsed {
        Parsed::Complete(Command {
            count: Count::times(self.before, self.count),
            register: self.register,
            kind,
        })
    }
}

/// 表を引くキー（Tab は `None`）
const fn table_key(read: Read) -> Option<VimKey> {
    match read {
        Read::Control(ch) => Some(VimKey::Control(ch)),
        Read::Key(key) => match command_char(key) {
            Some(ch) => Some(VimKey::Char(ch)),
            None => None,
        },
        Read::Escape => None,
    }
}

#[cfg(test)]
pub(super) mod tests;
