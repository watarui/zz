//! レジスタ: ヤンク・削除したテキストを覚え、貼るときに返す。書き方の決まりは Neovim と同じ

use std::collections::BTreeMap;

use super::command::RegisterName;
use crate::config::ClipboardSync;

/// ヤンク・削除したテキストの形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterKind {
    Charwise,
    /// 行単位（終わりに改行を含む）
    Linewise,
    /// 矩形（行ごとの文字列を改行でつないで持つ）
    Blockwise,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub kind: RegisterKind,
}

impl Register {
    /// ほかのアプリでコピーされた文字列をレジスタにするときの形（終わりが改行なら行単位）
    #[must_use]
    pub fn from_clipboard(text: &str) -> Self {
        let kind = if text.ends_with('\n') {
            RegisterKind::Linewise
        } else {
            RegisterKind::Charwise
        };
        Self {
            text: text.to_string(),
            kind,
        }
    }

    /// `"A` などで後ろに足す（Vim と同じ）。どちらかが行単位なら、行単位にして行の区切りをそろえる
    /// （文字単位の `foo` に行単位の `bar` を足すと `foo\nbar\n`）。矩形なら行として並べる
    #[must_use]
    fn appended(self, more: Self) -> Self {
        let lines = |mut text: String| {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text
        };
        match (self.kind, more.kind) {
            (RegisterKind::Linewise, _) | (_, RegisterKind::Linewise) => Self {
                text: lines(self.text) + &lines(more.text),
                kind: RegisterKind::Linewise,
            },
            (RegisterKind::Blockwise, _) | (_, RegisterKind::Blockwise) => Self {
                text: format!("{}\n{}", self.text, more.text),
                kind: RegisterKind::Blockwise,
            },
            (RegisterKind::Charwise, RegisterKind::Charwise) => Self {
                text: self.text + &more.text,
                kind: RegisterKind::Charwise,
            },
        }
    }
}

/// レジスタに入れたテキストの出どころ（`"0` に入るのはヤンクだけ。`vim.clipboard = "yank"` ではヤンクだけ
/// クリップボードに書く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterSource {
    Yank,
    /// 削除・変更・Visual モードの貼り付けで置き換えたテキスト
    Delete(Removal),
}

/// 消したテキストを、番号のレジスタと `"-` のどちらに入れるか（Neovim の `op_delete`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// 行単位か、行をまたいで消した: `"1` に入れ、番号のレジスタを 1 つずつずらす（`"9` は消える）
    Lines,
    /// 1 行の中から消した: 名前を付けなければ `"-` に入れる
    InLine,
    /// 1 行の中から `%` `(` `)` `{` `}` `` ` `` `/` `?` `n` `N` `*` `#` で消した: `"1` にも入れる（Vi と同じ）
    InLineNumbered,
}

/// 消したものを `"1` に入れるか（Neovim の `use_reg_one`）。行単位か、行をまたいで消したものは、どちらでも入れる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterOne {
    /// 行単位か、行をまたいで消したものだけ
    Lines,
    /// 1 行の中から消したものも（[`Removal::InLineNumbered`]）
    Always,
}

impl Removal {
    /// 消したテキスト `text` の形と、`"1` に入れるかから決める
    #[must_use]
    pub fn of(kind: RegisterKind, text: &str, register_one: RegisterOne) -> Self {
        if kind == RegisterKind::Linewise || text.contains('\n') {
            Self::Lines
        } else {
            match register_one {
                RegisterOne::Lines => Self::InLine,
                RegisterOne::Always => Self::InLineNumbered,
            }
        }
    }

    const fn numbered(self) -> bool {
        matches!(self, Self::Lines | Self::InLineNumbered)
    }
}

/// レジスタの中身。
///
/// 名前のないレジスタ（`""`）は、Vim と同じく最後に書いたレジスタの中身（`"ayy` のあとの `p` は `a` を貼る）。
/// `"_` 以外のどの名前に書いても、名前のないレジスタも同じ中身になる
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Registers {
    unnamed: Option<Register>,
    /// `"0`
    yanked: Option<Register>,
    /// `"1`〜`"9`（`"1` が先頭）
    numbered: [Option<Register>; 9],
    /// `"-`
    small_delete: Option<Register>,
    /// `"a`〜`"z`
    named: BTreeMap<char, Register>,
    /// `"+`: OS のクリップボードの、最後に知っている中身（自分で書いたもの・呼ぶ側が知らせたもの）。
    /// これと違う中身を知らされたら、ほかでコピーされたとみなして名前のないレジスタにも入れる
    clipboard: Option<Register>,
}

/// 番号のレジスタ（`'1'`〜`'9'`）の、[`Registers::numbered`] での位置
fn slot(digit: char) -> Option<usize> {
    let number = usize::try_from(digit.to_digit(10)?).ok()?;
    number.checked_sub(1)
}

impl Registers {
    /// `name`（`None` は前置きなし）のレジスタの中身。`"_` と、読むだけのレジスタは何も持たない
    #[must_use]
    pub fn get(&self, name: Option<RegisterName>) -> Option<&Register> {
        match name {
            None | Some(RegisterName::Unnamed) => self.unnamed.as_ref(),
            Some(RegisterName::Named(letter) | RegisterName::Append(letter)) => {
                self.named.get(&letter)
            }
            Some(RegisterName::Yanked) => self.yanked.as_ref(),
            Some(RegisterName::Numbered(digit)) => self.numbered.get(slot(digit)?)?.as_ref(),
            Some(RegisterName::SmallDelete) => self.small_delete.as_ref(),
            Some(
                RegisterName::BlackHole | RegisterName::ReadOnly(_) | RegisterName::Unsupported(_),
            ) => None,
            Some(RegisterName::Clipboard) => self.clipboard.as_ref(),
        }
    }

    /// ヤンク・削除（`source`）した `register` を `name` に書く（Neovim と同じ）:
    /// - 前置きなし: ヤンクなら `"0` に。設定（`sync`）がつなぐと決めていれば OS のクリップボードにも
    ///   （[`ClipboardSync::Yank`] はヤンクだけ）
    /// - `""`: `"0` に（消したものも）。クリップボードは前置きなしと同じ
    /// - `"a`: `a` に（`"0` とクリップボードは変えない）。`"A` は `a` の後ろに足す
    /// - `"0` `"1`〜`"9` `"-`: そのレジスタに
    /// - `"+`: クリップボードに（`sync` に関わらず）
    /// - `"_` と読むだけのレジスタ: どこにも書かない（番号のレジスタもずらさない）
    /// - zz が持たない名前（`"#` など）: 前置きなしと同じ
    ///
    /// 消したものは、名前に関わらず（`"_` を除く）、番号のレジスタに入れるもの（[`Removal`]）ならずらして `"1` に
    /// 入れ、前置きなしで 1 行の中から消したなら `"-` にも入れる。名前のないレジスタは最後に書いたものと同じ中身
    /// （`"A` で足したなら足したあとの `a`）。OS のクリップボードに書くなら、その中身を返す
    pub fn write(
        &mut self,
        name: Option<RegisterName>,
        register: Register,
        source: RegisterSource,
        sync: ClipboardSync,
    ) -> Option<Register> {
        let mut copied = None;
        let mut stored = match name {
            Some(RegisterName::BlackHole | RegisterName::ReadOnly(_)) => return None,
            None | Some(RegisterName::Unnamed | RegisterName::Unsupported(_)) => {
                if source == RegisterSource::Yank || name == Some(RegisterName::Unnamed) {
                    self.yanked = Some(register.clone());
                }
                let sync = match sync {
                    ClipboardSync::Always => true,
                    ClipboardSync::Yank => source == RegisterSource::Yank,
                    ClipboardSync::Never => false,
                };
                if sync {
                    copied = Some(register.clone());
                }
                register.clone()
            }
            Some(RegisterName::Named(letter)) => {
                self.named.insert(letter, register.clone());
                register.clone()
            }
            Some(RegisterName::Append(letter)) => {
                let joined = match self.named.remove(&letter) {
                    Some(old) => old.appended(register.clone()),
                    None => register.clone(),
                };
                self.named.insert(letter, joined.clone());
                joined
            }
            Some(RegisterName::Yanked) => {
                self.yanked = Some(register.clone());
                register.clone()
            }
            Some(RegisterName::Numbered(digit)) => {
                if let Some(slot) = slot(digit).and_then(|slot| self.numbered.get_mut(slot)) {
                    *slot = Some(register.clone());
                }
                register.clone()
            }
            Some(RegisterName::SmallDelete) => {
                self.small_delete = Some(register.clone());
                register.clone()
            }
            Some(RegisterName::Clipboard) => {
                copied = Some(register.clone());
                register.clone()
            }
        };
        if let RegisterSource::Delete(removal) = source {
            if removal.numbered() {
                self.numbered.rotate_right(1);
                self.numbered[0] = Some(register.clone());
                // `"A` で足したなら、名前のないレジスタは足したあとの `a` のまま
                if !matches!(name, Some(RegisterName::Append(_))) {
                    stored = register.clone();
                }
            }
            if removal != Removal::Lines
                && matches!(name, None | Some(RegisterName::Unsupported(_)))
            {
                self.small_delete = Some(register.clone());
                stored = register;
            }
        }
        if let Some(copied) = &copied {
            self.clipboard = Some(copied.clone());
        }
        self.unnamed = Some(stored);
        copied
    }

    /// 呼ぶ側が読んだ OS のクリップボードの中身。最後に知っている中身と違えば `"+` に入れ、クリップボードと
    /// つなぐ設定（`sync` が [`ClipboardSync::Never`] 以外）なら、`p` で貼れるよう名前のないレジスタにも入れる
    pub fn clipboard_read(&mut self, text: &str, sync: ClipboardSync) {
        if self
            .clipboard
            .as_ref()
            .is_some_and(|known| known.text == text)
        {
            return;
        }
        if text.is_empty() {
            self.clipboard = None;
            return;
        }
        self.clipboard_known(Register::from_clipboard(text), sync);
    }

    /// OS のクリップボードの中身が `register` だと分かった（[`Self::clipboard_read`] と同じ所に入れる）
    pub fn clipboard_known(&mut self, register: Register, sync: ClipboardSync) {
        if sync != ClipboardSync::Never {
            self.unnamed = Some(register.clone());
        }
        self.clipboard = Some(register);
    }
}
