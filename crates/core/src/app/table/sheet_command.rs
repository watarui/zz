//! 表に対する、宣言的な操作（[`SheetCommand`]）。
//!
//! 今は Ex コマンド（表表示の `:B11` `:goto B11`）から作る。キーやマウスと違って「どのセルへ」を名前で
//! 言えるので、外からの操作（CLI など）を足すときも、この形に読んでから表に渡せばよい。
//!
//! Ex コマンドの読み方（[`SheetCommand::parse_ex`]）:
//! - `B11` のように **大文字** の列の名前と行の数だけなら、そのセルへ。小文字（`:b2`）は読まない。Vim の
//!   コマンドの名前は小文字で（`:b2` はタブの 2 番目、`:t1` は行を写す）、大文字で始まる名前は利用者が
//!   作るコマンドのために空けてあるので、大文字だけにすれば Vim のどのコマンドとも重ならない。
//! - `goto B11`（`goto` のあとに空白とセルの名前）。セルの名前は大文字でも小文字でもよい（`goto` が
//!   表のコマンドだと言っているので、Vim のコマンドと取り違えない）。
//! - どちらでもなければ表のコマンドではない（テキストの Vim に渡す。`:11` は今までどおり 11 行目へ）。
//!
//! 表の大きさは見ない（表の外のセルは、表が受け取ってから知らせる）。

use crate::sheet::CellPos;
use crate::vim::keymap::Origin;

use super::{Notice, Step};

/// 表に対する操作
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetCommand {
    /// そのセルへ動く（選択と打ちかけのキーは捨てる）。絞り込みで隠れている行でも動く（カーソルのある行は見せる）
    Goto(CellPos),
}

/// `goto` のあとにセルの名前を書くコマンドの名前
const GOTO: &str = "goto";

impl SheetCommand {
    /// `:` のあとに打った文字列を、表のコマンドとして読む（前後の空白は除く）。表のコマンドでなければ `None`
    #[must_use]
    pub fn parse_ex(input: &str) -> Option<Self> {
        let input = input.trim_matches(is_space);
        if let Some(name) = input.strip_prefix(GOTO)
            && name.starts_with(is_space)
        {
            return CellPos::parse_a1(name.trim_start_matches(is_space)).map(Self::Goto);
        }
        let uppercase = input.starts_with(|ch: char| ch.is_ascii_uppercase())
            && input
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .all(|ch| ch.is_ascii_uppercase());
        uppercase
            .then(|| CellPos::parse_a1(input))
            .flatten()
            .map(Self::Goto)
    }
}

/// Ex コマンドの語を区切る空白（Vim と同じく、空白とタブ）
fn is_space(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// 表表示でだけ読む Ex コマンド（キーの台帳に出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetExEntry {
    /// 書き方の例（`:` のあと）
    pub name: &'static str,
    /// 説明（英語の `crate::text!`）
    pub description: &'static str,
    /// Neovim の同じ名前のコマンドとの関係
    pub origin: Origin,
}

/// 表表示でだけ読む Ex コマンドの一覧
pub const SHEET_EX_COMMANDS: &[SheetExEntry] = &[
    SheetExEntry {
        name: "B11",
        description: crate::text!(
            "Go to the cell: the column letters shown above the table and the row number on the left. Uppercase letters only"
        ),
        origin: Origin::Own(crate::text!(
            "Names a cell as a spreadsheet does. Lowercase is left to the Vim commands (:b2 goes to tab 2, :t1 copies a line), so only uppercase names a cell"
        )),
    },
    SheetExEntry {
        name: "goto B11",
        description: crate::text!("Go to the cell (the letters may be lowercase: :goto b11)"),
        origin: Origin::Differs(crate::text!(
            "Neovim's :goto goes to a byte of the buffer. zz reads it only in the table view, as a cell"
        )),
    },
];

impl Step<'_, '_> {
    /// 表に対する操作をする
    pub(super) fn run_command(&mut self, command: SheetCommand) {
        match command {
            SheetCommand::Goto(pos) => self.go_to_cell(pos),
        }
    }

    /// セルへ動く。表の外なら知らせて動かない。書いている途中なら動かない（表の外で位置が決まったときと同じ）
    fn go_to_cell(&mut self, pos: CellPos) {
        let last = self.sheet().last();
        if pos.row > last.row || pos.column > last.column {
            self.notify(Notice::NoSuchCell { cell: pos, last });
            return;
        }
        if !self.editing() {
            self.jump(pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// `input` を読んだ結果が、`row` 行 `column` 列（0 始まり）へ動くコマンド
    fn reads_goto(input: &str, row: usize, column: usize) -> bool {
        SheetCommand::parse_ex(input) == Some(SheetCommand::Goto(CellPos::new(row, column)))
    }

    #[test]
    fn reads_an_uppercase_cell_name() {
        assert!(reads_goto("B11", 10, 1));
        assert!(reads_goto("AB5", 4, 27));
        assert!(reads_goto("  B11\t", 10, 1), "前後の空白");
    }

    #[test]
    fn reads_goto_with_a_cell_name_in_either_case() {
        assert!(reads_goto("goto B11", 10, 1));
        assert!(reads_goto("goto b11", 10, 1));
        assert!(reads_goto("goto\t  aB5", 4, 27));
    }

    /// Vim のコマンド（`:11` `:b2` `:t1` `:m0` `:$`）と、セルの名前として読めないものは、表のコマンドにしない
    #[test]
    fn leaves_ex_commands_and_other_text_to_vim() {
        // Vim のコマンド（行番号・記号・小文字の名前・大文字と小文字の混ざった名前）
        let vim = [
            "", "11", "$", "b2", "t1", "m0", "j", "d", "b11", "bN", "Ab5",
        ];
        // セルの名前として読めない
        let malformed = ["B", "B0", "B 11", "B11 x", "$B$11", "B11:C12", "Ｂ11"];
        // `goto` の書き方として読めない（名前の綴り・空白・セルの名前）
        let goto = ["goto", "goto ", "goto 11", "goto B0", "gotoB11", "Goto B11"];
        let other_goto = ["GOTO B11", "go B11", "goto B11 C1"];
        for input in vim
            .into_iter()
            .chain(malformed)
            .chain(goto)
            .chain(other_goto)
        {
            assert_eq!(SheetCommand::parse_ex(input), None, "{input:?}");
        }
    }

    proptest! {
        /// どんな文字列でも落ちない。読めたなら、大文字のセルの名前か `goto` のあとのセルの名前
        #[test]
        fn parsing_is_total(input in "[ A-Za-z0-9$:]{0,16}") {
            if let Some(SheetCommand::Goto(pos)) = SheetCommand::parse_ex(&input) {
                let name = input.trim().strip_prefix(GOTO).map_or(input.trim(), str::trim);
                prop_assert_eq!(CellPos::parse_a1(name), Some(pos));
            }
        }

        /// セルの名前を書くと、そのセルへ動くコマンドとして読める
        #[test]
        fn written_cell_names_are_read_back(row in 0usize..100_000, column in 0usize..20_000) {
            let pos = CellPos::new(row, column);
            prop_assert_eq!(SheetCommand::parse_ex(&pos.to_a1()), Some(SheetCommand::Goto(pos)));
            let lower = format!("goto {}", pos.to_a1().to_ascii_lowercase());
            prop_assert_eq!(SheetCommand::parse_ex(&lower), Some(SheetCommand::Goto(pos)));
        }
    }
}
