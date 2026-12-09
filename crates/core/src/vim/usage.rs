//! 使った割り当て: 直前の [`super::Vim::handle`] で走った、キーの割り当ての表（[`super::keymap::VIM`]）の行か
//! Ex コマンドの一覧（[`super::ex_catalog::EX_COMMANDS`]）の行（[`super::Vim::used`]）。
//!
//! Shell が `handle` のあとに読んで数え、しばらく使ったあとに 1 度も使っていないキーとコマンドを見つける材料にする。
//! 依頼（[`super::VimEffect`]）には入れない（依頼の列を変えると、当て方・再生・Neovim との差分の比べに波及する）。
//! Vim はキーごとに `Copy` の小さな値を 1 つ書くだけで、文字列（[`VimUse::usage_name`]）は読む側が要るときに作る。
//!
//! 数えないもの: 再生の中で走ったもの（`.`・マクロ・`:g` の中・回数付きの打ち直し。`@a` や `:g` そのものは 1 回）、
//! 表の外のキー（回数・`.`・Esc・矢印・Enter・Backspace・Shift と矢印・`<Leader>` とそのあとのキーなど。
//! 引く前に表のキーに読み替えるもの（矢印の `h` `j` `k` `l` など）も、表のキーとしては数えない）

use super::keymap::{self, Lead, Place, VimKey};

/// 使った割り当て 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VimUse {
    /// キーの割り当ての表の行（前置き・キー）を、その場所で打った。行の場所の集まりでなく、打った場所を持つ
    /// （行の場所を変えても・行を分けても数えたものが壊れず、場所ごとの内訳も出せる）
    Key {
        lead: Option<Lead>,
        chord: VimKey,
        place: UsePlace,
    },
    /// Ex コマンドの一覧の行の見せる名前（[`super::ex_catalog::ExEntry::name`]）
    Ex(&'static str),
}

/// キーを打った場所（[`Place`] からオペレータを除いたもの。`dw` の `w` も `yw` の `w` も同じオペレータのあと）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsePlace {
    Normal,
    Visual,
    /// オペレータのあと
    Operator,
}

impl UsePlace {
    /// 表を引いた場所 `place` の、使った割り当ての場所
    #[must_use]
    pub const fn of(place: Place) -> Self {
        match place {
            Place::Normal => Self::Normal,
            Place::Visual => Self::Visual,
            Place::AfterOperator(_) => Self::Operator,
        }
    }

    /// 鍵（[`VimUse::usage_name`]）の頭に付ける字: Normal は `N`、Visual は `V`、オペレータのあとは `O`
    #[must_use]
    pub const fn letter(self) -> char {
        match self {
            Self::Normal => 'N',
            Self::Visual => 'V',
            Self::Operator => 'O',
        }
    }
}

impl VimUse {
    /// 数えたものを書き残すときの鍵。キーは「場所の字・空白・表のキーの書き方（[`keymap::key_name`]）」
    /// （`N d` `O w` `V g Ctrl-A`）、Ex コマンドは一覧の見せる名前（`w` `set wrap`）
    #[must_use]
    pub fn usage_name(&self) -> String {
        match *self {
            Self::Key { lead, chord, place } => {
                format!("{} {}", place.letter(), keymap::key_name(lead, chord))
            }
            Self::Ex(name) => name.to_string(),
        }
    }
}
