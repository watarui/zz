//! キーの台帳のうち、割り当ての表（[`super::keymap::VIM`]）に載らないもの。
//!
//! - [`OTHER_KEYS`]: 表に載らないキー（回数・`.`・Esc・矢印・Insert の中のキーなど。エンジンのコードが受ける）
//! - [`NOTES`]: 表の外の決めごと（Neovim と意図して違う挙動・まだないもの・入れないもの）と、その理由
//!
//! Neovim と違う決めごとは、それが当たる台帳の行（割り当ての表・[`OTHER_KEYS`]・Ex コマンド）を [`Row`] で指す。
//! 指された行は、行の由来が「同じ」でも台帳に「一部違う」と出る（1 章の行だけを読んでも「まったく同じ」と
//! 取り違えない）。
//!
//! Neovim との差分テスト（`vim/tests/against_nvim.rs`）との結び目は [`Skip`] の 1 つ。差分テストが「比べない」と
//! 決める見分け 1 つにつき変種 1 つで、どの変種にも [`NOTES`] の項目がちょうど 1 つある（テストが見張る）。
//! 理由の正本はここで、差分テストは見分けだけを持つ。差分テストでの扱い（[`Compared`]）は開発の側の仕組みで、
//! 台帳の表には出さない。
//!
//! 決めごとの文は、台帳の表の列と同じ並びで持つ: Neovim では（どんな場面で何を打つと何が起きるか）・zz では（同じ
//! 場面で zz は。Neovim と違えているものだけ）・理由。Neovim と違えているものは、Neovim の文と zz の文の両方が
//! ないと書けない（[`Note::neovim`] と [`Stance::Differs`] の `zz`）。
//!
//! 文（`neovim` `zz` `reason`）はどれも英語の `crate::text!`（台帳を出すときに今の言語に訳す）。

use super::ex_catalog::ExEntry;
use super::keymap::{Binding, Chord, Lead, Origin, Places};

/// 待ちの案内の一覧（テキストオブジェクト・レジスタ・印・マクロ）。台帳はこれも並べる
pub use super::hints::{JUMP_MARK, PLAY, RECORD, REGISTERS, SET_MARK, TEXT_OBJECTS};

/// 表に載らないキー 1 つ（文法・引数・Insert など、エンジンのコードが受けるもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtherKey {
    /// キー（1 つずつ Markdown のコードとして出す）
    pub keys: &'static [&'static str],
    /// 効くモード（英語。`crate::text!`）
    pub mode: &'static str,
    /// 何をするか（英語。`crate::text!`）
    pub about: &'static str,
    pub origin: Origin,
}

/// 割り当ての表の外の決めごと 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// 関係するキー（1 つずつ Markdown のコードとして出す。空なら「—」）。違いが出る打つ例（`gu0`）でもよい
    pub keys: &'static [&'static str],
    /// Neovim と違う決めごと（[`Stance::Differs`]）が当たる台帳の行。行の「Neovim」の欄に「一部違う」と出す
    pub rows: &'static [Row],
    /// Neovim では: どんな場面で何を打つと、何が起きるか（英語。`crate::text!`）。違いが出る例を添える
    pub neovim: &'static str,
    pub stance: Stance,
    /// 理由（英語。`crate::text!`）。入れていないものは、入れたときの得と損を利用者の言葉で
    pub reason: &'static str,
}

impl Note {
    /// 当たる台帳の行を決める
    const fn on(self, rows: &'static [Row]) -> Self {
        Self { rows, ..self }
    }
}

/// 台帳の行（割り当ての表・表に載らないキー・Ex コマンドのどれか 1 つ以上）を指すもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// 割り当ての表（`keymap::VIM`）の行: 前置きとキーが同じで、効く場所が重なるもの
    Vim {
        lead: Option<Lead>,
        chord: Chord,
        places: Places,
    },
    /// 表に載らないキー（[`OTHER_KEYS`]）の行: このキーを持ち、モードが同じもの
    Other {
        key: &'static str,
        mode: &'static str,
    },
    /// Ex コマンド（`ex_catalog::EX_COMMANDS`）の行: 見せる名前（`:` のあと）が同じもの
    Ex(&'static str),
}

impl Row {
    /// 割り当ての表の、前置きのない文字のキーの行（どの場所でも）
    const fn key(ch: char) -> Self {
        Self::key_in(ch, Places::ALL)
    }

    /// 割り当ての表の、前置きのない文字のキーの、その場所の行
    const fn key_in(ch: char, places: Places) -> Self {
        Self::Vim {
            lead: None,
            chord: Chord::Char(ch),
            places,
        }
    }

    /// 割り当ての表の、前置きのない Ctrl のキーの行
    const fn ctrl(ch: char) -> Self {
        Self::Vim {
            lead: None,
            chord: Chord::Control(ch),
            places: Places::ALL,
        }
    }

    /// 割り当ての表の、前置き `lead` のあとの文字のキーの行
    const fn after(lead: Lead, ch: char) -> Self {
        Self::Vim {
            lead: Some(lead),
            chord: Chord::Char(ch),
            places: Places::ALL,
        }
    }

    /// 表に載らないキーの行
    const fn other(key: &'static str, mode: &'static str) -> Self {
        Self::Other { key, mode }
    }

    /// 割り当ての表の行 `binding` に当たるか
    #[must_use]
    pub fn is_binding(self, binding: &Binding) -> bool {
        match self {
            Self::Vim {
                lead,
                chord,
                places,
            } => lead == binding.lead && chord == binding.chord && places.overlaps(binding.places),
            Self::Other { .. } | Self::Ex(_) => false,
        }
    }

    /// 表に載らないキーの行 `other` に当たるか
    #[must_use]
    pub fn is_other_key(self, other: &OtherKey) -> bool {
        match self {
            Self::Other { key, mode } => mode == other.mode && other.keys.contains(&key),
            Self::Vim { .. } | Self::Ex(_) => false,
        }
    }

    /// Ex コマンドの行 `entry` に当たるか
    #[must_use]
    pub fn is_ex(self, entry: &ExEntry) -> bool {
        match self {
            Self::Ex(command) => command == entry.command,
            Self::Vim { .. } | Self::Other { .. } => false,
        }
    }
}

/// zz の立場
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stance {
    /// 入っているが、Neovim と意図して違う
    Differs {
        /// zz では: [`Note::neovim`] と同じ場面で、zz では何が起きるか（英語。`crate::text!`）
        zz: &'static str,
        /// 差分テストでの扱い（台帳の表には出さない）
        compared: Compared,
    },
    /// まだない。入れるつもり
    Planned,
    /// まだない。要望が出たら入れる
    OnRequest,
    /// 入れない
    Rejected,
}

/// Neovim との差分テスト（`vim/tests/against_nvim.rs`）での扱い
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compared {
    /// zz で動かして見つけたら、その例を比べない
    Skipped(Skip),
    /// そのキーを作らない
    NotGenerated,
    /// 差分テストの外（画面・Shell・Insert の素通しなど）
    OutOfScope,
}

/// 差分テストが「比べない」と決める見分け（1 つにつき変種 1 つ）。理由は [`NOTES`] の項目に書く
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Skip {
    /// 矩形選択で、保ちたい列が行末を越えたまま貼る（`y$<C-v>jjp`）。Neovim は行末を越えた列を矩形の右端に使う
    /// （落ちないことと UTF-8 の境目を壊さないことは `vim/tests/edges.rs` で確かめる）
    BlockPutPastLineEnd,
    /// 全角の文字がある行にかかる矩形選択。zz は矩形の列を書記素の数で数え、Neovim は見た目の列で数えて端の全角を割る
    BlockOverWideCharacters,
    /// 行頭で、大文字・小文字のオペレータに動かないモーションを付ける（`gu0` `g~h` `gU^` `gug0`、テキストの先頭の
    /// `g~{`。繰り返す `.` も）
    CaseOperatorAtLineStart,
    /// 始めの行が最後の行より後ろの `:{N},$`。Neovim は入れ替えてよいかを聞き、次に打つキーを答えにする
    BackwardsExRange,
    /// 失敗したモーション（最後の行で回数付きの `$` `g_`、テキストの先頭の `b` `B` `ge` `gE`、見つからない
    /// `/` `?`）。Neovim は失敗しても保ちたい列を変える
    FailedMotion,
    /// 置換モードで、`r` のあとの `R` で消すキー。Neovim は `r` の replace stack を残していて、打っていない文字を変える
    ReplaceAfterChar,
    /// 回数付きの `R` で、改行・行頭から前の行へ消すキー・Tab を打ったあとの消すキー。Neovim は打ち直すときだけ変わる
    CountedReplace,
    /// 置換モードで、`Ctrl-W` `Ctrl-U` で入力の始まりより前へ戻ってから打った Tab を消す。Neovim は Tab で上書きした
    /// 元の文字を空白のまま残す
    TabAfterWordErase,
    /// 置換モードで、`Ctrl-W` `Ctrl-U` で行頭から前の行へ戻ったあとに消す・`Ctrl-W` `Ctrl-U` がからんで空白だけの
    /// 行へ戻る。回数付きの `R` で、`Ctrl-W` `Ctrl-U` のあとに Backspace で戻ってから打つ。Neovim は replace stack と
    /// 入力の始まりがずれ、そのあとに消すと元の文字や空白だけの行の扱いが変わる
    WordEraseCombination,
    /// Ex の `:>` `:<` のあと。Neovim はカーソルを最初の空白でない文字へ動かすが、`j` `k` で保ちたい列は打つ前のまま
    ShiftCommandColumn,
    /// 消すものがない `c`（空の行の `C` `ciw` など）のあとに貼る。Neovim はレジスタを空にする
    ChangedNothing,
    /// 括弧のテキストオブジェクトで、囲む組も同じ行の後ろの組もないとき。Neovim は次の行より後ろの組を選ぶ
    BracketObjectPastTheLine,
    /// カーソルから行末まで空白だけのときの `aw` `aW`。Neovim は次の行の語まで広げる
    AroundWordPastTheLine,
    /// 最後の行で 3 行以上をつなごうとする `J` `gJ`（`3J`。繰り返す `.` も）。Neovim は行頭へ動く
    JoinFromLastLine,
    /// テキストオブジェクト（文のほか）の変更を回数付きの `.` で繰り返す（`guiW3.`）。回数付きのテキストオブジェクトになる
    CountedObjectRepeat,
    /// 編集で最後の行が空になったあとのキー。zz は改行で終わるテキストの後ろの空の行を行と数えないが、
    /// 差分テストは Neovim に 1 行として渡すので比べても意味がない
    EmptyLastLine,
    /// Visual の `f` `t` `F` `T` とその文字のすぐあとの `*` `#`。Neovim は `f` の文字を読むときに次のキーの割り当て
    /// （Visual の `*` `#` は Neovim の既定の割り当て）を先に展開するので、`f` で動く前の選択で探し、`f` が
    /// 失敗すると探さない
    StarRightAfterFind,
    /// 全角の `。` `！` `？` があるテキストで、文のモーション・テキストオブジェクト（`(` `)` `is` `as`。繰り返す
    /// `.` も）を使う。zz は文の終わりの記号とし（後ろに空白がなくても）、Neovim はしない
    WideSentenceEnd,
}

impl Skip {
    /// すべての変種（台帳のテストと差分テストが回す）
    pub const ALL: &[Self] = &[
        Self::BlockPutPastLineEnd,
        Self::BlockOverWideCharacters,
        Self::CaseOperatorAtLineStart,
        Self::BackwardsExRange,
        Self::FailedMotion,
        Self::ReplaceAfterChar,
        Self::CountedReplace,
        Self::TabAfterWordErase,
        Self::WordEraseCombination,
        Self::ShiftCommandColumn,
        Self::ChangedNothing,
        Self::BracketObjectPastTheLine,
        Self::AroundWordPastTheLine,
        Self::JoinFromLastLine,
        Self::CountedObjectRepeat,
        Self::EmptyLastLine,
        Self::StarRightAfterFind,
        Self::WideSentenceEnd,
    ];
}

const fn other(
    keys: &'static [&'static str],
    mode: &'static str,
    about: &'static str,
    origin: Origin,
) -> OtherKey {
    OtherKey {
        keys,
        mode,
        about,
        origin,
    }
}

const NORMAL: &str = crate::text!("Normal");
const NORMAL_VISUAL: &str = crate::text!("Normal / Visual");
const INSERT: &str = crate::text!("Insert");
const REPLACE: &str = crate::text!("Replace");

/// 表に載らない Vim のキー
pub const OTHER_KEYS: &[OtherKey] = &[
    other(
        &["1-9", "0"],
        NORMAL_VISUAL,
        crate::text!("Count for the next command (0 only after another digit)"),
        Origin::Neovim,
    ),
    other(
        &["."],
        NORMAL,
        crate::text!("Repeat the last change"),
        Origin::Neovim,
    ),
    other(
        &["Esc", "Ctrl-[", "Ctrl-c"],
        NORMAL_VISUAL,
        crate::text!("Drop a half-typed command and go back to Normal"),
        Origin::Neovim,
    ),
    other(
        &["Left", "Down", "Up", "Right", "Enter"],
        NORMAL_VISUAL,
        crate::text!("Same as h j k l and + (after g too)"),
        Origin::Neovim,
    ),
    other(
        &["Backspace"],
        NORMAL_VISUAL,
        crate::text!("Same as h"),
        Origin::Differs(crate::text!(
            "Stops at the start of the line (Neovim goes back to the end of the line above). Rarely relied on"
        )),
    ),
    other(
        &["PageDown", "PageUp"],
        NORMAL_VISUAL,
        crate::text!("Same as Ctrl-f and Ctrl-b"),
        Origin::Neovim,
    ),
    other(
        &["Shift-Left", "Shift-Down", "Shift-Up", "Shift-Right"],
        NORMAL_VISUAL,
        crate::text!("Start or extend a selection"),
        Origin::Differs(crate::text!(
            "Selects like other apps (Neovim moves by word or screen)"
        )),
    ),
    other(
        &["I", "A", "O", "$"],
        crate::text!("Visual Block"),
        crate::text!(
            "Insert on every line at the left / right edge; swap the left and right corners; extend to the line ends"
        ),
        Origin::Neovim,
    ),
    other(
        &["Esc", "Ctrl-[", "Ctrl-c"],
        INSERT,
        crate::text!("Back to Normal"),
        Origin::Neovim,
    ),
    other(
        &["jk", "kj"],
        INSERT,
        crate::text!("Typed quickly, back to Normal"),
        Origin::Own(crate::text!(
            "A popular mapping, built in as a setting ([vim] escape_sequences; empty to turn off)"
        )),
    ),
    other(
        &["Ctrl-w", "Ctrl-u"],
        INSERT,
        crate::text!("Delete the word before the cursor / back to the start of the line"),
        Origin::Neovim,
    ),
    other(
        &["Tab", "Backspace"],
        INSERT,
        crate::text!("Insert / delete by the indent width (smarttab)"),
        Origin::Neovim,
    ),
    other(
        &["Enter"],
        INSERT,
        crate::text!("Break the line; the new line keeps the indent"),
        Origin::Neovim,
    ),
    other(
        &["Enter", "Tab", "Shift-Tab"],
        INSERT,
        crate::text!(
            "On a Markdown list item: Enter continues the item (on an empty item, moves it one level out, or ends the list at the top level); Tab / Shift-Tab move the item one level in / out"
        ),
        Origin::Own(crate::text!(
            "Only when the language is Markdown. Neovim does not continue lists (its formatoptions have no r or o)"
        )),
    ),
    other(
        &[],
        INSERT,
        crate::text!("Other keys are left to the editor component"),
        Origin::Differs(crate::text!(
            "The OS text input keys keep working (on macOS, the Emacs-like Ctrl-A / E / K and so on)"
        )),
    ),
    other(
        &["Backspace", "Ctrl-w", "Ctrl-u"],
        REPLACE,
        crate::text!("Characters type over the text; these keys bring back the original"),
        Origin::Neovim,
    ),
    other(
        &["Enter", "Esc"],
        crate::text!("Command line (: / ?)"),
        crate::text!("Run / cancel"),
        Origin::Differs(crate::text!(
            ": opens like the command palette and lists matching Ex commands as you type"
        )),
    ),
];

/// zz にないもの（7 章）。文は台帳の表の列の順（Neovim では・理由）
const fn note(
    keys: &'static [&'static str],
    neovim: &'static str,
    stance: Stance,
    reason: &'static str,
) -> Note {
    Note {
        keys,
        rows: &[],
        neovim,
        stance,
        reason,
    }
}

/// Neovim と意図して違うもの（6 章）。文は台帳の表の列の順（Neovim では・zz では・理由）。`compared` は
/// 差分テストでの扱い（表には出さない）
const fn differs(
    keys: &'static [&'static str],
    neovim: &'static str,
    zz: &'static str,
    compared: Compared,
    reason: &'static str,
) -> Note {
    Note {
        keys,
        rows: &[],
        neovim,
        stance: Stance::Differs { zz, compared },
        reason,
    }
}

const G: Lead = Lead::G;
const SCROLL: Lead = Lead::Scroll;
/// 置換モードの行（Normal の `R` と、置換モードの中のキー）
const REPLACE_MODE: &[Row] = &[
    Row::key_in('R', Places::NORMAL),
    Row::other("Backspace", REPLACE),
];
/// テキストオブジェクトの行（Visual・オペレータのあとの `i` `a`）
const TEXT_OBJECT: &[Row] = &[
    Row::key_in('i', Places::NOT_NORMAL),
    Row::key_in('a', Places::NOT_NORMAL),
];

const fn skipped(skip: Skip) -> Compared {
    Compared::Skipped(skip)
}

const NOT_GENERATED: Compared = Compared::NotGenerated;
const OUT_OF_SCOPE: Compared = Compared::OutOfScope;
const RARELY_USED: &str = crate::text!("Rarely used");

/// 割り当ての表の外の決めごと（Neovim と意図して違うもの → 入れるつもり → 要望が出たら → 入れない の順）
pub const NOTES: &[Note] = &[
    // Neovim と違う。差分テストで見つけたら比べない
    differs(
        &["<C-v>jjp", "$<C-v>jjp"],
        crate::text!(
            "Putting with `p` over a block selection (`Ctrl-v`) that reaches past the end of a line (a line shorter than the block, or a block made with `$`) pads the short lines with spaces when the text put is a block (on c of the three lines `abcd`, `x`, `abcd`: `<C-v>jjy` and then `<C-v>jjp` makes line 2 `x` and 2 spaces)"
        ),
        crate::text!(
            "Does not pad short lines (line 2 stays `x`). The cursor may also end up in another place than in Neovim"
        ),
        skipped(Skip::BlockPutPastLineEnd),
        crate::text!(
            "Rarely used, and matching it is not worth the effort. zz only makes sure it does not crash or break characters"
        ),
    )
    .on(&[
        Row::key_in('p', Places::VISUAL),
        Row::key_in('P', Places::VISUAL),
    ]),
    differs(
        &["<C-v>jld"],
        crate::text!(
            "When a block (`Ctrl-v`) covers full-width characters, columns are counted by display width (a full-width character is 2 columns), and a character half inside the block is split into a space (from b of `abcde` down to ス of `テスト` below, `<C-v>jld` leaves `ae` and a space and ト)"
        ),
        crate::text!(
            "Counts columns by characters (a full-width character is 1 column) and never splits a character (the same keys delete only b and ス, leaving `acde` and `テト`)"
        ),
        skipped(Skip::BlockOverWideCharacters),
        crate::text!(
            "Splitting a character into a space breaks the text. zz keeps characters intact"
        ),
    )
    .on(&[Row::ctrl('v')]),
    differs(
        &["gu0", "g~h", "gU^", "g~{"],
        crate::text!(
            "With the cursor at the line start, a case operator with a motion that goes nowhere (`gu0`, `g~h`, `gU^`, or `g~{` at the start of the text) changes the character under the cursor on line 1 and the whole line on later lines"
        ),
        crate::text!(
            "Changes nothing (the motion does not move, so there is nothing to apply it to)"
        ),
        skipped(Skip::CaseOperatorAtLineStart),
        crate::text!(
            "A Vim quirk that changes text you did not expect with a motion that does not move. Matching it gains nothing"
        ),
    )
    .on(&[Row::after(G, 'u'), Row::after(G, 'U'), Row::after(G, '~')]),
    differs(
        &[":3,1d", ":2,$>"],
        crate::text!(
            "A backwards range (`:3,1d` in a 3-line text, `:2,$>` in a one-line text) asks whether to swap it (y/n) and takes the next key as the answer (y swaps and runs it; `:2,$>` still has no line 2, so E16)"
        ),
        crate::text!(
            "Swaps and runs it without asking (`:3,1d` deletes lines 1 to 3). `:2,$>`, which still goes past the last line after the swap, is E16 (invalid range) at once and does nothing"
        ),
        skipped(Skip::BackwardsExRange),
        crate::text!(
            "A backwards range is almost always meant to be swapped. Without the question, the next key is never taken as an answer"
        ),
    ),
    differs(
        &["$", "g_", "b", "B", "ge", "gE", "/", "?"],
        crate::text!(
            "A failed motion (`b` at the start of the text, a `/` search with no match, `2$` on the last line) still sets the column that `j` and `k` keep to the current one (on a of the lines `a`, `bcd`: `$bj` goes to the start of line 2)"
        ),
        crate::text!(
            "A failed motion changes nothing (the same `$bj` goes to the end of line 2)"
        ),
        skipped(Skip::FailedMotion),
        crate::text!(
            "One rule is easier to follow: a failed motion does nothing"
        ),
    )
    .on(&[
        Row::key('$'),
        Row::after(G, '_'),
        Row::key('b'),
        Row::key('B'),
        Row::after(G, 'e'),
        Row::after(G, 'E'),
        Row::key('/'),
        Row::key('?'),
    ]),
    differs(
        &["rQlR<BS>"],
        crate::text!(
            "After replacing a character with `r`, going back with Backspace in Replace mode (`R`) past where typing started also restores what `r` replaced (on a of `abc`: `rQlR<BS>` gives `abc`)"
        ),
        crate::text!(
            "Before where typing started, the cursor only moves and no character changes (the same keys leave `Qbc`)"
        ),
        skipped(Skip::ReplaceAfterChar),
        crate::text!(
            "A quirk that silently changes a character you did not type in Replace mode. Matching it gains nothing"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &["2R<CR><C-u><Esc>", "2R<Tab><BS><C-w><Esc>"],
        crate::text!(
            "In a counted `R` (`2R`), after a line break, erasing back over the line start, or erasing after a Tab, Esc retypes the count, and the retyped part acts differently from the first time (at the start of line 2 of `x`, `abc`: `2R<CR><C-u><Esc>` leaves one empty line)"
        ),
        crate::text!(
            "The result may differ from Neovim (the same keys leave two empty lines)"
        ),
        skipped(Skip::CountedReplace),
        crate::text!(
            "Rarely typed, and Neovim itself acts differently the first time and when retyping. Matching it gains nothing"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &["R<C-w><Tab><BS>"],
        crate::text!(
            "In Replace mode (`R`), after `Ctrl-w` or `Ctrl-u` goes back past where typing started, typing a Tab and erasing it with Backspace leaves spaces instead of the character the Tab replaced (on a of `xyzabcdefg`: `R<C-w><Tab><BS><Esc>` gives 3 spaces and `yzabcdefg`)"
        ),
        crate::text!(
            "Gives back the character the Tab replaced (the same keys give `xyzabcdefg` back). After going back with Backspace instead, zz leaves spaces as Neovim does"
        ),
        skipped(Skip::TabAfterWordErase),
        crate::text!(
            "Rarely typed, and matching it gains nothing (Backspace in Replace mode is the key that gives back the original, so the result of zz makes more sense)"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &["R<CR><C-w><BS>", "R<C-u>a<C-u>", "2R<C-w><BS>a"],
        crate::text!(
            "In Replace mode (`R`), after `Ctrl-w` or `Ctrl-u` goes back to the line above, erasing or typing more may turn original characters into spaces or go further back (on the space after d of `ab cd ef`: `R<CR><C-w><BS><Esc>` turns d into a space, leaving `ab c` and a space on line 1; at the start of line 2 of `ab cd`, `ef`: `R<C-u>a<C-u>` goes back to the start of line 1)"
        ),
        crate::text!(
            "Ends up unlike Neovim (the first keys delete d, leaving `ab c` on line 1; `R<C-u>a<C-u>` stops at the end of line 1). An original character on the line above may be lost"
        ),
        skipped(Skip::WordEraseCombination),
        crate::text!(
            "Rarely typed, and Neovim follows no clear rule here either. Matching it gains nothing"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &[":>", ":<"],
        crate::text!(
            "`:>` and `:<` move the cursor to the first non-blank of the shifted line, but the next `j` or `k` goes to the column from before (on d of `abcdef` with a longer line below: `:>` then `j` lands on the 4th character of the line below, the column where d was)"
        ),
        crate::text!(
            "The next `j` or `k` goes on from the column the cursor moved to (the same keys land on the 5th character, the column of the cursor after the shift)"
        ),
        skipped(Skip::ShiftCommandColumn),
        crate::text!(
            "`j` and `k` are easier to follow when they move from where you see the cursor"
        ),
    )
    .on(&[Row::Ex(">"), Row::Ex("<")]),
    differs(
        &["C", "ciw"],
        crate::text!(
            "`C` or `ciw` on an empty line (nothing to delete) empties the unnamed register, so a later `p` puts nothing. `D` and `diw` leave it alone"
        ),
        crate::text!(
            "Like `d`, a change with nothing to delete leaves the registers alone (`p` still puts what you copied before)"
        ),
        skipped(Skip::ChangedNothing),
        crate::text!(
            "Losing what you copied when nothing was deleted is a loss. One rule then covers d and c: nothing deleted, registers unchanged"
        ),
    )
    .on(&[Row::key_in('C', Places::NORMAL), Row::key('c')]),
    differs(
        &["ci(", "da["],
        crate::text!(
            "With the cursor outside any brackets and no brackets later on its line, `ci(`, `da[` and the like look for a pair on later lines and act on it, however far away"
        ),
        crate::text!(
            "Does nothing (only the pair around the cursor or a later pair on the same line is taken)"
        ),
        skipped(Skip::BracketObjectPastTheLine),
        crate::text!("Never silently change a distant line you may not see"),
    )
    .on(TEXT_OBJECT),
    differs(
        &["daw", "caw"],
        crate::text!(
            "`daw` on blanks at the end of a line deletes them, the line break and the first word of the next line, joining the lines (`ab` and 2 spaces, then `foo bar`: gives `ab bar`)"
        ),
        crate::text!("Stays on the line (deletes only the trailing blanks: `ab`)"),
        skipped(Skip::AroundWordPastTheLine),
        crate::text!(
            "When you only want to delete trailing blanks, losing a word of the next line gets in the way"
        ),
    )
    .on(&[Row::key_in('a', Places::NOT_NORMAL)]),
    differs(
        &["3J"],
        crate::text!(
            "`3J` (joining three or more lines) on the last line joins nothing, as there is no line below, but moves the cursor to the line start (`J` and `2J` do not move it)"
        ),
        crate::text!("Does nothing (like `J` and `2J`)"),
        skipped(Skip::JoinFromLastLine),
        crate::text!(
            "Moving the cursor when nothing happened is a Vim quirk. Matching it gains nothing"
        ),
    )
    .on(&[Row::key('J'), Row::after(G, 'J')]),
    differs(
        &["daw2."],
        crate::text!(
            "Repeating a text object change with a counted `.` applies it to that many objects (in `a b c d e`: `daw2.` gives `d e`)"
        ),
        crate::text!(
            "The count is ignored and one object is repeated (the same keys give `c d e`)"
        ),
        skipped(Skip::CountedObjectRepeat),
        crate::text!(
            "zz has no counted text objects (`2daw`), so `.` does not use the count either"
        ),
    )
    .on(&[Row::other(".", NORMAL)]),
    differs(
        &["S<Esc>kj"],
        crate::text!(
            "An emptied last line (`S<Esc>` on line 2 of `a`, `b`) stays a line: `k` goes up and `j` comes back to it"
        ),
        crate::text!(
            "The text now ends with a line break, and the empty line after it does not count as a line (the same `S<Esc>kj` stays on line 1)"
        ),
        skipped(Skip::EmptyLastLine),
        crate::text!(
            "zz keeps the text as it is saved: a final line break ends the last line, as when Neovim opens a file. An emptied last line cannot be told apart from it"
        ),
    ),
    differs(
        &["vfx*"],
        crate::text!(
            "In Visual mode, `*` and `#` typed right after `f` and its character search the selection from before `f` moved (and nothing when `f` fails)"
        ),
        crate::text!("Search the selection after `f` moved, as at any other time"),
        skipped(Skip::StarRightAfterFind),
        crate::text!(
            "Neovim expands its `*` mapping while `f` reads its character. A quirk of its mappings"
        ),
    )
    .on(&[
        Row::key_in('*', Places::VISUAL),
        Row::key_in('#', Places::VISUAL),
    ]),
    // Neovim と違う。差分テストはそのキーを作らない
    differs(
        &["u", "Ctrl-r"],
        crate::text!(
            "After typing in Insert mode and leaving with Esc, `u` undoes the whole Insert session (everything typed from entering to leaving). `Ctrl-r` redoes by the same unit"
        ),
        crate::text!(
            "Undoes one step of the editor history at a time (a run of typed or deleted characters and the like; one key at a time in Replace mode)"
        ),
        NOT_GENERATED,
        crate::text!(
            "The editor component (an upstream library) does not let zz group its history steps from outside (undoing a whole Insert session is planned)"
        ),
    )
    .on(&[
        Row::key_in('u', Places::NORMAL),
        Row::ctrl('r'),
        Row::Ex("u"),
        Row::Ex("red"),
    ]),
    differs(
        &["Enter"],
        crate::text!(
            "Enter in Insert mode before blanks removes the blanks after the cursor (Enter right after foo in `foo  bar`: the next line is `bar`)"
        ),
        crate::text!(
            "Keeps the blanks after the cursor (the next line is 2 spaces and `bar`), except on Markdown list items"
        ),
        NOT_GENERATED,
        crate::text!(
            "Enter in Insert mode (the line break and the kept indent) is what the editor component (an upstream library) does. Removing the blanks would mean rebuilding Enter in zz"
        ),
    )
    .on(&[Row::other("Enter", INSERT)]),
    differs(
        &["."],
        crate::text!(
            "With Tab typed as spaces (`expandtab`, as zz does), repeating with `.` typed text that had a Tab retypes the Tab, so the spaces reach the next tab stop from where it is repeated (`i<Tab><Esc>` at a line start puts 4 spaces; then `j0l.` puts 3 after the 1st character of the line below)"
        ),
        crate::text!("Inserts the same text that was typed (the same `j0l.` puts 4 spaces)"),
        NOT_GENERATED,
        crate::text!(
            "The `.` of zz remembers the text that went in, not the keys, so a repeat always inserts the same thing (not lined up to indent stops)"
        ),
    )
    .on(&[Row::other(".", NORMAL)]),
    differs(
        &["%"],
        crate::text!(
            "The matchit plugin, which Neovim loads by default, extends `%`: by file type it also jumps between word pairs such as `if` and `endif`, and between HTML tags"
        ),
        crate::text!("Only bracket pairs (`()` `[]` `{}`), as the built-in `%` of Neovim"),
        NOT_GENERATED,
        crate::text!(
            "Word pairs depend on the file type, and zz does not change Vim keys by language"
        ),
    )
    .on(&[Row::key('%')]),
    differs(
        &["g Ctrl-d", "] Ctrl-a", "f Ctrl-r", "r Ctrl-d"],
        crate::text!(
            "A Ctrl key after `g` `z` `Z` `]` `[` or after a key that waits for a character (`f` `t` `r` `m` `q` `@` and so on) drops the half-typed command and does nothing (`Ctrl-d` after `r` replaces with that control character)"
        ),
        crate::text!(
            "Works as if the Ctrl key were typed alone (`]` `Ctrl-a` on a number adds 1; `g` `Ctrl-d` scrolls half a screen)"
        ),
        NOT_GENERATED,
        crate::text!("Only typed by mistake. Matching it gains nothing"),
    ),
    // Neovim と違う。差分テストの外
    differs(
        &["/", "?", ":s", ":g"],
        crate::text!(
            "Search and substitute patterns use the Vim regex syntax (groups are `\\(` `\\)`, word boundaries `\\<` `\\>`, and `\\c` ignores case)"
        ),
        crate::text!(
            "Uses the Rust regex syntax (groups are `(` `)`, word boundaries `\\b`, and `(?i)` ignores case). No `\\<` `\\>` `\\c`"
        ),
        OUT_OF_SCOPE,
        crate::text!("The same syntax as the find bar, so there is one syntax to learn"),
    )
    .on(&[
        Row::key('/'),
        Row::key('?'),
        Row::Ex("s"),
        Row::Ex("%s"),
        Row::Ex("g"),
        Row::Ex("v"),
    ]),
    differs(
        &["Ctrl-a"],
        crate::text!(
            "`Ctrl-a` adds 1 to the number under or after the cursor (`Ctrl-x` subtracts)"
        ),
        crate::text!(
            "On Linux, it is Select All of the app and never reaches Vim (adding to a number is macOS only; to select everything with Vim keys, use `ggVG`)"
        ),
        OUT_OF_SCOPE,
        crate::text!("It is the usual Select All on Linux, where Ctrl is the shortcut modifier"),
    )
    .on(&[Row::ctrl('a')]),
    differs(
        &["q", "@"],
        crate::text!(
            "A macro recorded with `qa` is the content of register a (the keys as text). `\"ap` puts it to edit, and `\"ay$` takes it back to use again"
        ),
        crate::text!(
            "Keeps macros apart from registers (`\"ap` does not put a macro, and text in a register does not become one)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "zz keeps a macro as the keys typed and handles recording and playback within key handling. In exchange, you cannot put, edit and take back a macro"
        ),
    )
    .on(&[Row::key('q'), Row::key('@')]),
    differs(
        &["m", "'", "`", "gv"],
        crate::text!(
            "Marks (`ma`) and the selection that `gv` selects again move with lines added or deleted above them, so they keep pointing at the same text"
        ),
        crate::text!(
            "They stay put (the same line and column, or the same character position for `gv`), so after `dd` above them they point elsewhere"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "Not a problem when you set a mark and soon jump back. Moving them with edits needs a way to fix up the marks on every change"
        ),
    )
    .on(&[
        Row::key('m'),
        Row::key('\''),
        Row::key('`'),
        Row::after(G, 'v'),
    ]),
    differs(
        &["zt", "zb", "Ctrl-e", "Ctrl-y"],
        crate::text!(
            "`zt` puts the cursor line at the very top of the screen and `zb` at the very bottom (`scrolloff` is 0 by default). With `Ctrl-e` and `Ctrl-y` the cursor can reach the edge rows"
        ),
        crate::text!(
            "Keeps 3 lines above and below the cursor (`zt` shows 3 lines above it, `zb` 3 below; with `Ctrl-e` and `Ctrl-y` the cursor stays 3 lines inside the edges)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "The editor component (an upstream library) scrolls back to keep 3 lines around the cursor, so zz uses the same number"
        ),
    )
    .on(&[
        Row::after(SCROLL, 't'),
        Row::after(SCROLL, 'b'),
        Row::ctrl('e'),
        Row::ctrl('y'),
    ]),
    differs(
        &["/", "*", ":noh"],
        crate::text!(
            "Highlights every match of the search (`hlsearch` is on by default). `:noh` hides it until the next search, and `:set nohls` turns it off"
        ),
        crate::text!(
            "Highlight is always on and cannot be turned off (no `:set hls` or `:set nohls`; `:noh` hides it until the next search, as in Neovim). Only the visible part is painted"
        ),
        OUT_OF_SCOPE,
        crate::text!("Many matches in a large file must not freeze the screen"),
    )
    .on(&[Row::key('/'), Row::key('*'), Row::Ex("noh")]),
    differs(
        &["(", ")", "is", "as"],
        crate::text!(
            "A sentence ends at `.` `!` `?` followed by a space or the line end. 。！？ do not end one, so `)` in Japanese text without spaces jumps to the next paragraph"
        ),
        crate::text!(
            "。！？ also end a sentence, even with no space after them (closing 」』） may follow)"
        ),
        skipped(Skip::WideSentenceEnd),
        crate::text!("Japanese puts no space between sentences"),
    )
    .on(&[
        Row::key('('),
        Row::key(')'),
        Row::key_in('i', Places::NOT_NORMAL),
        Row::key_in('a', Places::NOT_NORMAL),
    ]),
    differs(
        &["*", "#"],
        crate::text!(
            "`*` and `#` find only matches with word boundaries on both sides. Japanese counts a run of one kind of character (kanji, hiragana, katakana) as one word, so `*` on 日本 skips the 日本 inside 日本語"
        ),
        crate::text!(
            "Only ASCII word characters count for boundaries. A Japanese word is found even inside a longer one (`*` on 日本 also stops in 日本語)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "Japanese has no clear word breaks, so searching inside longer words reaches what you look for. ASCII words are found at word boundaries, as in Neovim"
        ),
    )
    .on(&[Row::key('*'), Row::key('#')]),
    differs(
        &["w", "b", "e"],
        crate::text!(
            "々 〆 〇 count as symbols, so `w` on 人々 stops at 々 (人々 splits into two words)"
        ),
        crate::text!("They count as kanji (人々 is one word; `w` goes to the next word)"),
        OUT_OF_SCOPE,
        crate::text!("Natural word breaks for Japanese"),
    )
    .on(&[Row::key('w'), Row::key('b'), Row::key('e')]),
    differs(
        &["ci\""],
        crate::text!(
            "Between two strings (on x in `\"a\" x \"b\"`), `ci\"` takes what lies between them (x and the spaces around it) as the inside of quotes and changes it"
        ),
        crate::text!("Changes the next string (b)"),
        OUT_OF_SCOPE,
        crate::text!(
            "Changing what lies outside the strings is of no use. Taking the next string is more natural"
        ),
    )
    .on(TEXT_OBJECT),
    differs(
        &["\"a", "\"0", "\"_"],
        crate::text!(
            "By default (`clipboard` empty), neither yanks nor deletes touch the OS clipboard (only with `\"+`, as in `\"+y`)"
        ),
        crate::text!(
            "Yanks and deletes without a register name also go to the OS clipboard (like `clipboard=unnamedplus` in Neovim; the `[vim] clipboard` setting changes this). With a named register, `\"0` or `\"_`, the OS clipboard is left alone"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "Copy and paste work with other apps as they are. Naming a register means you want to keep the clipboard"
        ),
    )
    .on(&[Row::key('"')]),
    differs(
        &["R"],
        crate::text!(
            "In Replace mode (`R`), text committed by a Japanese input method types over the characters after the cursor, one by one"
        ),
        crate::text!(
            "Inserts it without typing over (the characters after it stay). With several cursors, only the main cursor gets it"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "The editor component (an upstream library) does not let zz put committed text in by typing over"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &["gj", "gk"],
        crate::text!(
            "On a wrapped line, move by screen rows. Lines wrap where they reach the window width (`linebreak` is off by default, so even in the middle of a word)"
        ),
        crate::text!(
            "Move by the screen rows of zz (zz wraps at word breaks, so rows break in other places than in Neovim)"
        ),
        OUT_OF_SCOPE,
        crate::text!("The point of `gj` and `gk` is to move by the rows you see"),
    )
    .on(&[Row::after(G, 'j'), Row::after(G, 'k')]),
    differs(
        &["g0", "g^", "g$"],
        crate::text!(
            "`g0` `g^` `g$` go to the start, the first non-blank and the end of the screen row. Without wrapping, they use the columns shown on the screen (after scrolling sideways)"
        ),
        crate::text!(
            "Use the screen rows of zz like `gj` and `gk`. Without wrapping, the whole line is one row (the same as `0` `^` `$`)"
        ),
        OUT_OF_SCOPE,
        crate::text!("The Vim keys of zz do not know the screen width or the horizontal scroll"),
    )
    .on(&[Row::after(G, '0'), Row::after(G, '^'), Row::after(G, '$')]),
    // 入れるつもり
    note(
        &["Ctrl-o", "Ctrl-i"],
        crate::text!(
            "`Ctrl-o` goes back to where the cursor was before a jump (`gg`, `G`, `/`, `%`, `'a` and the like), and `Ctrl-i` goes forward again"
        ),
        Stance::Planned,
        crate::text!(
            "Widely used. When it comes, `Ctrl-o` in Normal mode goes to Vim (on Linux it now opens a file)"
        ),
    ),
    note(
        &["u"],
        crate::text!(
            "`u` undoes everything typed in one Insert session (from entering Insert mode to leaving it) at once"
        ),
        Stance::Planned,
        crate::text!(
            "A difference you notice. One idea is for zz to count the history steps taken in an Insert session and undo that many at once"
        ),
    ),
    note(
        &["vi\"i\"", "va\"a\""],
        crate::text!(
            "In Visual mode, a quote object again grows the selection: `vi\"` then `i\"` takes the quotes too, and `va\"` then `a\"` adds the next string (on a of `\"ab\" \"cd\"`, `va\"a\"` selects both strings)"
        ),
        Stance::Planned,
        crate::text!(
            "Now `i\"` again keeps the selection, and `a\"` again moves to the next string. zz pairs quotes in its own way (`ci\"` in chapter 6), so growing needs rules of its own"
        ),
    ),
    note(
        &["<Leader>"],
        crate::text!(
            "A prefix key for your own mappings (`<Leader>`, which is `\\` unless you set `mapleader`). Neovim puts no keys of its own on it"
        ),
        Stance::Planned,
        crate::text!(
            "Requested. Space is the first candidate, so Space gets no new meaning meanwhile"
        ),
    ),
    note(
        &[],
        crate::text!(
            "No built-in way to jump to any place on the screen with a couple of keys (plugins add one)"
        ),
        Stance::Planned,
        crate::text!("Requested. You go to a place you see without counting words or lines"),
    ),
    note(
        &[],
        crate::text!(
            "Shows no list of the keys you can type (only the keys typed so far, in a corner of the screen)"
        ),
        Stance::Planned,
        crate::text!(
            "zz already lists the keys that can follow `g`, `z`, an operator and the like. Every key has its description now, so the first keys can be listed too"
        ),
    ),
    note(
        &[],
        crate::text!(
            "Shows no list of the keys you can type after an operator (`d`, `c` and the like)"
        ),
        Stance::Planned,
        crate::text!(
            "The text view lists them; the table view does not yet. The table words for each key are ready, so it can be built"
        ),
    ),
    note(
        &["Cmd-Enter", "Ctrl-Enter"],
        crate::text!("Neovim has no AI chat"),
        Stance::Planned,
        crate::text!(
            "The AI bar applies with the same key, so it needs its own context and a check on a real machine. Use :chat for now"
        ),
    ),
    // 要望が出たら
    note(
        &["gm"],
        crate::text!(
            "`gm` goes half a window width to the right of the start of the screen row"
        ),
        Stance::OnRequest,
        crate::text!(
            "The Vim keys of zz do not know the window width. Passing it in from the window is a small new path (`gM`, the middle of the line, is in)"
        ),
    ),
    note(
        &["gc", "gcc"],
        crate::text!("Toggle comments (a default of Neovim only)"),
        Stance::OnRequest,
        crate::text!("Needs the comment marks of each language"),
    ),
    note(
        &["Ctrl-r"],
        crate::text!("In Insert mode, put a register (Ctrl-r a)"),
        Stance::OnRequest,
        crate::text!(
            "Pasting the clipboard covers the usual case (Cmd-V; Shift-Insert on Linux)"
        ),
    ),
    note(
        &["Ctrl-t", "Ctrl-d"],
        crate::text!("In Insert mode, indent / outdent the line"),
        Stance::OnRequest,
        crate::text!(">> and << in Normal (and Tab / Shift-Tab on Markdown list items) cover it"),
    ),
    note(
        &["gp", "gP"],
        crate::text!("Put and leave the cursor after the text"),
        Stance::OnRequest,
        crate::text!("Easy to add on top of p and P"),
    ),
    note(
        &["Ctrl-^"],
        crate::text!("Go back to the previous tab (the alternate file)"),
        Stance::OnRequest,
        crate::text!("Needs a record of the tab you came from. gt gT and :ls cover it for now"),
    ),
    note(
        &["ga"],
        crate::text!("Show the code of the character under the cursor"),
        Stance::OnRequest,
        crate::text!("Needs a place to show it"),
    ),
    note(
        &["dv", "dV", "d Ctrl-v"],
        crate::text!(
            "Force an operator to work by characters, lines or a block (zz drops the operator)"
        ),
        Stance::OnRequest,
        crate::text!("Rarely typed. Selecting first with v, V or Ctrl-v does the same"),
    ),
    note(
        &["Ctrl-n", "Ctrl-p"],
        crate::text!(
            "In Insert mode, `Ctrl-n` and `Ctrl-p` complete the word being typed from the words in the open files, with a list of candidates to choose from"
        ),
        Stance::OnRequest,
        crate::text!(
            "Whether to add it needs discussion: the list of candidates needs a design of its own on the screen"
        ),
    ),
    note(
        &["]<Space>", "[<Space>"],
        crate::text!(
            "`]<Space>` adds an empty line below the cursor line and `[<Space>` above it, without moving the cursor (a default of Neovim only)"
        ),
        Stance::OnRequest,
        crate::text!(
            "Easy to add. Until then, `o<Esc>` and `O<Esc>` add the line (the cursor moves to it)"
        ),
    ),
    note(
        &["gx"],
        crate::text!(
            "`gx` opens the URL or file path under the cursor with the app the OS uses for it (a default of Neovim only)"
        ),
        Stance::OnRequest,
        crate::text!(
            "Handy for links in notes. It needs rules for what counts as a link, since it starts another app"
        ),
    ),
    note(
        &["Ctrl-l"],
        crate::text!(
            "`Ctrl-l` hides the search highlight (`:nohlsearch`) and redraws the screen (a default of Neovim only; in Vim it only redraws)"
        ),
        Stance::OnRequest,
        crate::text!("`:noh` does the same. A shorter key helps if you hide the highlight often"),
    ),
    note(
        &["an", "in", "]n", "[n"],
        crate::text!(
            "In Visual mode and after an operator, `an` selects the syntax node around the selection and `in` the node inside it; in Visual mode, `]n` `[n` select the next or previous node. They need a parser for the file type (a default of Neovim only)"
        ),
        Stance::OnRequest,
        crate::text!(
            "Handy for code, as the selection follows its structure. The Vim keys of zz would need to read the structure of the code, which they do not now"
        ),
    ),
    // 入れない
    note(
        &["Ctrl-w"],
        crate::text!(
            "In Normal mode, `Ctrl-w` and a key split the window, and move between and resize the split windows (`Ctrl-w s`, `Ctrl-w v`, `Ctrl-w w`)"
        ),
        Stance::Rejected,
        crate::text!(
            "zz decided it does not need splits. They would change how tabs, focus and reopening the last files work, which touches the design of all of zz"
        ),
    ),
    note(
        &["zf", "zo", "zc"],
        crate::text!(
            "`zf` folds lines into one line on the screen, and `zo` `zc` open and close folds (also `za`, `zR`, `zM` and the like)"
        ),
        Stance::Rejected,
        crate::text!(
            "The Vim keys, search and line numbers of zz would all have to know about hidden lines (`j` over a fold skips it), which touches the design of all of zz. The editor component (an upstream library) can fold, but zz does not use it"
        ),
    ),
    note(
        &[":map", "vimrc"],
        crate::text!(
            "`:map` and its kin change what keys do, and a config file (`init.vim`, `init.lua`) and plugins in Vim script or Lua add commands and keys"
        ),
        Stance::Rejected,
        crate::text!(
            "Your own keys and scripts would let you shape zz, but the key hints and this ledger could no longer say what a key does, which touches the design of all of zz. zz stays a light editor"
        ),
    ),
    note(
        &["grn", "grr", "gri", "gra", "K", "gO", "[d", "]d"],
        crate::text!(
            "With a language server (LSP) for the file, keys rename a name (`grn`), list references (`grr`) and implementations (`gri`), offer fixes (`gra`), show documentation (`K`), list symbols (`gO`) and go to the next or previous problem (`]d` `[d`)"
        ),
        Stance::Rejected,
        crate::text!(
            "zz is not an IDE. Running a language server for each language touches the design of all of zz (programs to start, settings, places to show results)"
        ),
    ),
    note(
        &["@", "Q", "]b", "[b"],
        crate::text!(
            "In Visual Line mode, `@` runs a macro and `Q` the last recorded one on each selected line; `]b` `[b` go to the next or previous buffer (defaults of Neovim only)"
        ),
        Stance::Rejected,
        crate::text!("New mappings that Vim does not have. Anything needed is decided one by one"),
    ),
    note(
        &["]q", "[q", "]Q", "[Q", "]l", "[l", "]L", "[L"],
        crate::text!(
            "`]q` `[q` go to the next or previous place, and `]Q` `[Q` to the last or first, in the quickfix list (places such as the results of `:grep` or the errors of `:make`); `]l` `[l` `]L` `[L` do the same in the location list of the window (defaults of Neovim only)"
        ),
        Stance::Rejected,
        crate::text!(
            "zz has no list of places such as search results across files or build errors, so these keys would have nothing to go through"
        ),
    ),
    note(
        &["]t", "[t", "]T", "[T"],
        crate::text!(
            "`]t` `[t` go to the next or previous match, and `]T` `[T` to the last or first, of a jump to a name (`:tag`, `Ctrl-]`) that looks the name up in a tags file made by a tool such as ctags (defaults of Neovim only)"
        ),
        Stance::Rejected,
        crate::text!(
            "zz does not read tags files. Jumping to where a name is defined needs them or a language server, and zz uses neither"
        ),
    ),
    note(
        &["]a", "[a", "]A", "[A"],
        crate::text!(
            "`]a` `[a` go to the next or previous file, and `]A` `[A` to the last or first, of the argument list (the files given on the command line) (defaults of Neovim only)"
        ),
        Stance::Rejected,
        crate::text!(
            "zz opens each file given on the command line in a tab, so `gt` and `gT` go through them"
        ),
    ),
    note(
        &["gh", "Ctrl-o"],
        crate::text!(
            "Select mode (`gh`: typing replaces the selection), and in Insert mode, running one Normal command (`Ctrl-o`)"
        ),
        Stance::Rejected,
        RARELY_USED,
    ),
    note(
        &["Ctrl-k"],
        crate::text!(
            "In Insert mode, `Ctrl-k` and two characters type a special character (a digraph: `Ctrl-k` `e:` types ë, `Ctrl-k` `Co` types ©; over 1,300 pairs)"
        ),
        Stance::Rejected,
        crate::text!(
            "The input method and the keyboard settings of the OS already type such characters. A table of over 1,300 pairs is not worth learning"
        ),
    ),
    note(
        &["gq", "gw", "g?"],
        crate::text!("Operators that format text to the line width (`gq` `gw`) or rot13 it (`g?`)"),
        Stance::Rejected,
        crate::text!("They need rules per language. :{range}! and the AI cover them"),
    ),
    note(
        &["="],
        crate::text!(
            "The `=` operator reindents lines by the indent rules of the file type (a script for each language). With none, it uses the rules for C: the inside of `{` `}` is indented, and a plain line of prose loses its indent"
        ),
        Stance::Rejected,
        crate::text!(
            "It needs indent rules for each language, which zz does not have. Without them, `=` could only copy the indent of the line above, which is of no use. `>` and `<` shift lines by hand"
        ),
    ),
    note(
        &["!"],
        crate::text!(
            "The `!` operator sends lines through a shell command and puts its output in their place (`!ip` and then `sort` sorts the paragraph)"
        ),
        Stance::Rejected,
        crate::text!(
            "Left out for now to keep things simple. `:!` with a range does the same (`:1,5!sort`)"
        ),
    ),
    note(
        &["U"],
        crate::text!("Undo all the changes on the last changed line"),
        Stance::Rejected,
        crate::text!("The editor history has no steps per line. u covers it"),
    ),
    note(
        &["'[", "']"],
        crate::text!(
            "`'[` and `']` jump to the first and last line of the text last changed or yanked (after `yip`, `'[` is the first line of the paragraph)"
        ),
        Stance::OnRequest,
        crate::text!(
            "Neovim sets them differently for each command (`yw`, `dw`, `cw`, `p`, `>>`), so operators, puts and Insert mode each need their own handling"
        ),
    ),
    note(
        &["'.", "g;", "g,"],
        crate::text!(
            "`'.` jumps to the line of the last change, and `g;` `g,` go back and forth through the places of earlier changes"
        ),
        Stance::OnRequest,
        crate::text!(
            "The history of changes lives in the editor component, outside the Vim keys of zz. They need a new path that tells the Vim keys where each change was"
        ),
    ),
    note(
        &["mA"],
        crate::text!(
            "A mark with an uppercase letter (`mA`) remembers the file too: `'A` jumps there from any other file"
        ),
        Stance::OnRequest,
        crate::text!(
            "Marks are kept for each tab. They need a place shared by all tabs and a path to open a file and move to a position in it"
        ),
    ),
    note(
        &["/foo/;/bar"],
        crate::text!(
            "A `;` after the search offset starts another search from the match found (`/foo/;/bar` goes to the bar after the next foo)"
        ),
        Stance::OnRequest,
        RARELY_USED,
    ),
    note(
        &[":s///c", ":g//p"],
        crate::text!(
            "`:s///c` asks at each match whether to replace it, and `:g//p` prints the matching lines"
        ),
        Stance::Rejected,
        crate::text!(
            "The find bar covers both: it shows every match, and replaces the current one or moves on to the next"
        ),
    ),
    note(
        &[":set et", ":set sts"],
        crate::text!(
            "`:set noet` makes the Tab key put in a tab character, and `:set sts=4` sets how far Tab and Backspace move apart from the indent width"
        ),
        Stance::OnRequest,
        crate::text!(
            "zz always turns Tab into spaces and moves by the indent width. They need new settings (`:set ts`, `:set sw` and the settings file cover the widths)"
        ),
    ),
    note(
        &["3daw", "2di("],
        crate::text!("Counted text objects (the sentence objects is and as do take a count)"),
        Stance::Rejected,
        RARELY_USED,
    ),
    note(
        &["\"1-\"9", "\"-", "\".", "\":", "\"/", "\"%"],
        crate::text!("Numbered, small-delete and read-only registers (they give E354)"),
        Stance::Rejected,
        crate::text!("Never silently put another register. Undo covers the history"),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// `Skip` のどの変種にも、比べない理由を書いた台帳の項目がちょうど 1 つある
    #[test]
    fn every_skip_has_exactly_one_note() {
        for &skip in Skip::ALL {
            let notes = NOTES
                .iter()
                .filter(|note| {
                    matches!(note.stance, Stance::Differs { compared, .. } if compared == skipped(skip))
                })
                .count();
            assert_eq!(notes, 1, "{skip:?}");
        }
    }

    /// `Skip::ALL` に同じ変種を 2 回並べない
    #[test]
    fn all_skips_are_listed_once() {
        for (index, skip) in Skip::ALL.iter().enumerate() {
            assert!(!Skip::ALL[index + 1..].contains(skip), "{skip:?}");
        }
    }

    /// 決めごとが指す行は、どれも台帳にある（キー・場所・モード・名前を打ち間違えて、どこも指さない行はない）
    #[test]
    fn every_row_a_note_points_to_exists() {
        use crate::vim::ex_catalog::EX_COMMANDS;
        use crate::vim::keymap::VIM;
        for note in NOTES {
            for &row in note.rows {
                let exists = VIM.iter().any(|binding| row.is_binding(binding))
                    || OTHER_KEYS.iter().any(|key| row.is_other_key(key))
                    || EX_COMMANDS.iter().any(|entry| row.is_ex(entry));
                assert!(exists, "{row:?}（{}）", note.neovim);
            }
        }
    }

    /// 行を指すのは Neovim と違う決めごとだけ（まだないもの・入れないものは、今ある行の印にしない）
    #[test]
    fn only_differences_point_to_rows() {
        for note in NOTES {
            if !matches!(note.stance, Stance::Differs { .. }) {
                assert!(note.rows.is_empty(), "{note:?}");
            }
        }
    }

    /// 説明と理由は空でない（Neovim と同じでないキーには理由がある。Neovim と違えているものは zz の文も）
    #[test]
    fn descriptions_and_reasons_are_not_empty() {
        let filled = |text: &str| !text.trim().is_empty();
        for key in OTHER_KEYS {
            assert!(filled(key.mode) && filled(key.about), "{key:?}");
            assert!(key.origin.reason().is_none_or(filled), "{key:?}");
        }
        for note in NOTES {
            assert!(filled(note.neovim) && filled(note.reason), "{note:?}");
            if let Stance::Differs { zz, .. } = note.stance {
                assert!(filled(zz), "{note:?}");
            }
            assert!(note.keys.iter().all(|key| filled(key)), "{note:?}");
        }
    }
}
