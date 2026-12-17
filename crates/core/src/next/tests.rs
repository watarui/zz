//! 書き直している Vim のテスト（[`super::harness::Harness`] で、キーを押してテキストとカーソルを確かめる）

/// 1 ケースから 1 つの `#[test]` を作る: 前のテキスト（カーソルは `|`）でキーを押すと、あとのテキストになる
/// （打つモードなら、全部のカーソルに `|`）。期待値は、ことわりがなければ Neovim（`nvim --clean --headless` と
/// zz の既定の 'autoindent' 'shiftwidth=4' 'expandtab'）で確かめた
macro_rules! cases {
    ($(
        $(#[$attribute:meta])*
        $name:ident: $before:literal, $keys:literal => $after:literal;
    )*) => {
        $(
            $(#[$attribute])*
            #[test]
            fn $name() {
                let mut vim = $crate::next::harness::Harness::new($before);
                vim.keys($keys);
                assert_eq!(vim.marked(), $after, "{:?} on {:?}", $keys, $before);
            }
        )*
    };
}

mod against_nvim;
mod command_line;
mod edits;
mod ex;
mod insert;
mod laws;
mod macros;
mod motions;
mod objects;
mod operators;
mod read_only;
mod repeat;
mod replace;
mod search;
mod speed;
mod steps;
mod visual;
