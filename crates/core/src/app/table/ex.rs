//! 表に対する、宣言的な操作（[`TableExCommand`]）。
//!
//! 今は Ex コマンド（表表示の `:B11`）から作る。キーやマウスと違って「どのセルへ」を名前で
//! 言えるので、外からの操作（CLI など）を足すときも、この形に読んでから表に渡せばよい。
//!
//! Ex コマンドを読んだもの（[`TableEx`]）は、操作と、読んだ一覧（[`TABLE_EX_COMMANDS`]）の行を持つ。
//!
//! Ex コマンドの読み方（[`TableEx::parse`]）: `B11` のように **大文字** の列の名前と行の数だけなら、そのセルへ。
//! 小文字（`:b2`）は読まない。Vim のコマンドの名前は小文字で（`:b2` はタブの 2 番目、`:t1` は行を写す）、大文字で
//! 始まる名前は利用者が作るコマンドのために空けてあるので、大文字だけにすれば Vim のどのコマンドとも重ならない。
//! それ以外は表のコマンドではない（テキストの Vim に渡す。`:11` は今までどおり 11 行目へ）。
//!
//! 表の大きさは見ない（表の外のセルは、表が受け取ってから知らせる）。

use crate::sheet::CellPos;

use super::{Notice, Step};

/// 表に対する操作
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableExCommand {
    /// そのセルへ動く（選択と打ちかけのキーは捨てる）。絞り込みで隠れている行でも動く（カーソルのある行は見せる）
    Goto(CellPos),
}

/// `:` のあとに打った、表のコマンドを読んだもの（[`TableEx::parse`]）: 表に対する操作と、読んだ一覧
/// （[`TABLE_EX_COMMANDS`]）の行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableEx {
    command: TableExCommand,
    /// 読んだ一覧の行
    entry: &'static TableExEntry,
}

impl TableEx {
    /// `:` のあとに打った文字列を、表のコマンドとして読む（前後の空白は除く）。表のコマンドでなければ `None`
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let input = input.trim_matches(is_space);
        let uppercase = input.starts_with(|ch: char| ch.is_ascii_uppercase())
            && input
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .all(|ch| ch.is_ascii_uppercase());
        uppercase
            .then(|| CellPos::parse_a1(input))
            .flatten()
            .map(|pos| Self::goto(pos, &CELL_ROW))
    }

    /// 一覧の行 `entry` で読んだ、セル `pos` へ動く操作
    const fn goto(pos: CellPos, entry: &'static TableExEntry) -> Self {
        Self {
            command: TableExCommand::Goto(pos),
            entry,
        }
    }

    /// 表に対する操作
    #[must_use]
    pub const fn command(self) -> TableExCommand {
        self.command
    }

    /// 読んだ一覧の行の名前（`B11`）
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.entry.name
    }
}

/// Ex コマンドの語を区切る空白（Vim と同じく、空白とタブ）
fn is_space(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// 表表示でだけ読む Ex コマンドの一覧の行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableExEntry {
    /// 書き方の例（`:` のあと）
    pub name: &'static str,
}

/// 表表示でだけ読む Ex コマンドの一覧
pub const TABLE_EX_COMMANDS: &[TableExEntry] = &[CELL_ROW];

/// 一覧の行: セルの名前だけ（`:B11`）。表計算ソフトと同じ名前でセルを指す。小文字は Vim のコマンドに残す
/// （`:b2` は 2 番目のタブへ、`:t1` は行を写す）ので、セルを指すのは大文字だけ
const CELL_ROW: TableExEntry = TableExEntry { name: "B11" };

impl Step<'_, '_> {
    /// `:` で打った表のコマンドをする
    pub(super) fn run_ex(&mut self, ex: TableEx) {
        self.table.ran_ex = Some(ex.name());
        self.run_command(ex.command());
    }

    /// 表に対する操作をする
    fn run_command(&mut self, command: TableExCommand) {
        match command {
            TableExCommand::Goto(pos) => self.go_to_cell(pos),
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
        TableEx::parse(input).map(TableEx::command)
            == Some(TableExCommand::Goto(CellPos::new(row, column)))
    }

    #[test]
    fn reads_an_uppercase_cell_name() {
        assert!(reads_goto("B11", 10, 1));
        assert!(reads_goto("AB5", 4, 27));
        assert!(reads_goto("  B11\t", 10, 1), "前後の空白");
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
        // Neovim の `:goto`（何バイト目かへ）も表のコマンドにしない
        let goto = ["goto B11", "goto b11", "GOTO B11", "Goto B11"];
        for input in vim.into_iter().chain(malformed).chain(goto) {
            assert_eq!(TableEx::parse(input), None, "{input:?}");
        }
    }

    /// 一覧のどの行も、その書き方の例を読ませると、その行で読める
    #[test]
    fn each_row_of_the_list_reads_its_own_example() {
        for entry in TABLE_EX_COMMANDS {
            assert_eq!(
                TableEx::parse(entry.name).map(TableEx::name),
                Some(entry.name)
            );
        }
        assert_eq!(TableEx::parse(" C3 ").map(TableEx::name), Some("B11"));
    }

    proptest! {
        /// どんな文字列でも落ちない。読めたなら、大文字のセルの名前
        #[test]
        fn parsing_is_total(input in "[ A-Za-z0-9$:]{0,16}") {
            if let Some(TableExCommand::Goto(pos)) = TableEx::parse(&input).map(TableEx::command) {
                prop_assert_eq!(CellPos::parse_a1(input.trim()), Some(pos));
            }
        }

        /// セルの名前を書くと、そのセルへ動くコマンドとして読める
        #[test]
        fn written_cell_names_are_read_back(row in 0usize..100_000, column in 0usize..20_000) {
            let pos = CellPos::new(row, column);
            prop_assert_eq!(TableEx::parse(&pos.to_a1()).map(TableEx::command), Some(TableExCommand::Goto(pos)));
        }
    }
}
