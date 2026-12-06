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
//! 理由の正本はここで、差分テストは見分けだけを持つ。
//!
//! 文（`about` と `reason`）はどれも英語の `crate::text!`（台帳を出すときに今の言語に訳す）。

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
    /// 関係するキーや機能（1 つずつ Markdown のコードとして出す。空なら「—」）。打つ例（`gu0`）でもよい
    pub keys: &'static [&'static str],
    /// Neovim と違う決めごと（[`Stance::Differs`]）が当たる台帳の行。行の「Neovim」の欄に「一部違う」と出す
    pub rows: &'static [Row],
    /// zz がどうするか・何の機能か（英語。`crate::text!`）
    pub about: &'static str,
    pub stance: Stance,
    /// 理由（英語。`crate::text!`）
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
    Differs(Compared),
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
    /// 行頭で、大文字・小文字のオペレータ（`g?` も）に動かないモーションを付ける（`gu0` `g~h` `gU^`、テキストの先頭の
    /// `g~{`。オペレータのあとの `v` で空にした範囲 `g~v~` `g?vip` と、コメントでない行の `gUgc` も。繰り返す `.` も）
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
    /// 編集で最後の行が空になったあとのキー。zz は改行で終わるテキストの後ろの空の行を行と数えないが、
    /// 差分テストは Neovim に 1 行として渡すので比べても意味がない
    EmptyLastLine,
    /// Insert モードの `Ctrl-R` で、矩形のレジスタか、自動で入れた字下げに何も打っていない行（`o` の直後）・
    /// 回数付きの入力に行単位のレジスタを貼る（打たずに貼るもの）。矩形の `c` の中で何行かを入れる。
    /// `Ctrl-R` で貼った入力を回数付きの `.` で繰り返す。Neovim は矩形の幅を行末より先まで覚え、`o` の直後は
    /// 字下げの前に貼って字下げを残し、回数の分だけ貼り直し、矩形の `c` は最初の行に入れたものを下の行にも写す
    RegisterPutInInsert,
    /// Insert モードの `Ctrl-T` `Ctrl-D` を、回数付きの入力（`3A` `2o`）か矩形の挿入の中で打つ。それを含む入力を
    /// 回数付きの `.` で繰り返す。Neovim は回数の分だけキーを打ち直して何度もずらし、矩形では字下げの一部を
    /// ほかの行に写す
    CountedInsertShift,
    /// 2 つの文字列の間（行頭から数えて偶数個の引用符のあとで、後ろにも引用符がある所）で引用符のテキストオブジェクト
    /// を当てる。zz は次の文字列を、Neovim は前の文字列の閉じ側から次の引用符までを選ぶ
    QuoteBetweenStrings,
    /// Backspace・`Ctrl-W`・`Ctrl-U`・Tab を打った置換モードの入力を、`".`（`".p`、Insert モードの `Ctrl-R .`）で
    /// 入力し直す。zz は上書きした文字列を入れ、Neovim は打ったキーを Insert モードで打ち直す（Backspace は前の
    /// 文字を消し、Tab は次のタブ位置まで埋める）
    ReplaceKeysRetyped,
    /// 失敗したコマンド（鳴らすもの）のすぐあとの `gc`（`t(gcc`。Visual の `gc` も）。Neovim の `gc` は割り当て
    /// （マッピング）で、失敗したコマンドが先読みして置き換えた `gc` を捨てる（`beep_flush`）
    MappingAfterFailure,
    /// テキストが空のとき（すべての行を消したあと）に行を消す・変える（`dd` `cc` `S`）。Neovim は行のないバッファと
    /// して何も消さず、番号のレジスタをずらさない（`op_delete` の `ML_EMPTY`）。zz は空の行を 1 つ消したとして `"1` に入れる
    EmptyText,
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
        Self::EmptyLastLine,
        Self::RegisterPutInInsert,
        Self::CountedInsertShift,
        Self::QuoteBetweenStrings,
        Self::ReplaceKeysRetyped,
        Self::MappingAfterFailure,
        Self::EmptyText,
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
        &["\"1-\"9", "\"-"],
        NORMAL_VISUAL,
        crate::text!(
            "Numbered registers keep the last deletes of lines, newest first; \"- keeps the last delete within a line"
        ),
        Origin::Neovim,
    ),
    other(
        &["\".", "\":", "\"/", "\"%"],
        NORMAL_VISUAL,
        crate::text!(
            "Read-only registers: the last insert (\".p types it again), command line, search pattern and file name"
        ),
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
        &["dgc", "gcgc"],
        crate::text!("After an operator"),
        crate::text!(
            "gc is the commented lines around the cursor (gcgc uncomments them; nothing if the line is not a comment)"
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
        &["Ctrl-r"],
        INSERT,
        crate::text!(
            "Insert a register as typed (Ctrl-r a); Ctrl-r Ctrl-o puts it as is, Ctrl-r Ctrl-p fixes its indent"
        ),
        Origin::Neovim,
    ),
    other(
        &["Ctrl-t", "Ctrl-d"],
        INSERT,
        crate::text!(
            "Indent / outdent the line by the indent width; 0 Ctrl-d deletes the typed 0 and all the indent"
        ),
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

const fn note(
    keys: &'static [&'static str],
    about: &'static str,
    stance: Stance,
    reason: &'static str,
) -> Note {
    Note {
        keys,
        rows: &[],
        about,
        stance,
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

const fn skipped(skip: Skip) -> Stance {
    Stance::Differs(Compared::Skipped(skip))
}

const NOT_GENERATED: Stance = Stance::Differs(Compared::NotGenerated);
const OUT_OF_SCOPE: Stance = Stance::Differs(Compared::OutOfScope);
const RARELY_USED: &str = crate::text!("Rarely used");

/// 割り当ての表の外の決めごと（Neovim と意図して違うもの → 入れるつもり → 要望が出たら → 入れない の順）
pub const NOTES: &[Note] = &[
    // Neovim と違う。差分テストで見つけたら比べない
    note(
        &["y$<C-v>jjp"],
        crate::text!(
            "When a block put reaches past the line end, the put text and the cursor may differ from Neovim"
        ),
        skipped(Skip::BlockPutPastLineEnd),
        crate::text!("Rarely used. zz only makes sure it does not crash or break UTF-8"),
    )
    .on(&[
        Row::key_in('p', Places::VISUAL),
        Row::key_in('P', Places::VISUAL),
    ]),
    note(
        &["Ctrl-v"],
        crate::text!(
            "Block columns count characters (a full-width one is one column), and a full-width character is never split"
        ),
        skipped(Skip::BlockOverWideCharacters),
        crate::text!(
            "Neovim counts display columns and turns a full-width character at the edge into spaces. zz keeps characters intact"
        ),
    )
    .on(&[Row::ctrl('v')]),
    note(
        &["gu0", "g~h", "gU^", "g~{", "g~v~", "gUgc"],
        crate::text!(
            "At the line start, a case operator with a motion that does not move (or an empty range made with v, as in g~v~) changes nothing"
        ),
        skipped(Skip::CaseOperatorAtLineStart),
        crate::text!("Neovim changes one character (the whole line on later lines). A Vim quirk"),
    )
    .on(&[Row::after(G, 'u'), Row::after(G, 'U'), Row::after(G, '~'), Row::after(G, '?')]),
    note(
        &[":2,$>"],
        crate::text!(
            "A range that starts past the last line (:2,$ in a one-line text) is E16 and does nothing"
        ),
        skipped(Skip::BackwardsExRange),
        crate::text!(
            "A typo must not change the last line (Neovim takes it as a backwards range and asks whether to swap it)"
        ),
    ),
    note(
        &["$", "g_", "b", "B", "ge", "gE", "/", "?"],
        crate::text!(
            "A failed motion (a counted $ on the last line, b at the start of the text, a search with no match) changes neither the cursor nor the remembered column"
        ),
        skipped(Skip::FailedMotion),
        crate::text!(
            "Neovim updates the remembered column even when the motion fails. zz keeps one rule: a failed motion changes nothing"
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
    note(
        &["rQR<BS>"],
        crate::text!(
            "In Replace mode after r, erasing back past where typing started does not undo what r replaced"
        ),
        skipped(Skip::ReplaceAfterChar),
        crate::text!(
            "Neovim changes a character you did not type there. A quirk that silently changes another place"
        ),
    )
    .on(REPLACE_MODE),
    note(
        &["2R<CR><C-u>", "2R<Tab><BS><C-w>"],
        crate::text!(
            "In a counted R, a line break, erasing back over the line start, or erasing after a Tab may end up unlike Neovim"
        ),
        skipped(Skip::CountedReplace),
        crate::text!("Neovim only acts differently when it retypes the count. Rarely typed"),
    )
    .on(REPLACE_MODE),
    note(
        &["R<C-w><Tab><BS>"],
        crate::text!(
            "In Replace mode, after Ctrl-W or Ctrl-U goes back past where typing started, erasing a Tab gives back the characters it replaced"
        ),
        skipped(Skip::TabAfterWordErase),
        crate::text!(
            "Neovim leaves spaces there (as zz does after going back with Backspace). A quirk of its replace stack, rarely typed"
        ),
    )
    .on(REPLACE_MODE),
    note(
        &["R<CR><C-w><BS>", "R<C-u>a<C-u>", "2R<C-w><BS>a"],
        crate::text!(
            "In Replace mode, erasing after Ctrl-W or Ctrl-U went back to the line above, going back to a blank line with Ctrl-W or Ctrl-U involved, or typing after Ctrl-W and Backspace in a counted R may end up unlike Neovim"
        ),
        skipped(Skip::WordEraseCombination),
        crate::text!(
            "Rarely typed, and matching gains nothing: quirks of the replace stack of Neovim and of where it starts typing"
        ),
    )
    .on(REPLACE_MODE),
    note(
        &[":>", ":<"],
        crate::text!("After :> or :<, j and k go on from the column the cursor moved to"),
        skipped(Skip::ShiftCommandColumn),
        crate::text!(
            "Neovim moves the cursor to the first non-blank but keeps the column from before for j and k. A Vim quirk"
        ),
    )
    .on(&[Row::Ex(">"), Row::Ex("<")]),
    note(
        &["C", "ciw"],
        crate::text!(
            "A change with nothing to delete (C on an empty line, ciw on a blank) leaves the registers alone"
        ),
        skipped(Skip::ChangedNothing),
        crate::text!(
            "Neovim empties the register. Keeping it is more useful, and one rule covers d and c: nothing deleted, registers unchanged"
        ),
    )
    .on(&[Row::key_in('C', Places::NORMAL), Row::key('c')]),
    note(
        &["ci(", "da["],
        crate::text!(
            "A bracket text object takes the pair around the cursor or a later pair on the same line"
        ),
        skipped(Skip::BracketObjectPastTheLine),
        crate::text!(
            "Neovim also takes a pair on a later line. zz does not silently change distant lines"
        ),
    )
    .on(TEXT_OBJECT),
    note(
        &["daw", "caw"],
        crate::text!("aw and aW stay on the line when only blanks follow the cursor"),
        skipped(Skip::AroundWordPastTheLine),
        crate::text!("Neovim reaches for a word on the next line. A Vim quirk"),
    )
    .on(&[Row::key_in('a', Places::NOT_NORMAL)]),
    note(
        &["3J"],
        crate::text!("On the last line, joining three or more lines does nothing (like 2J)"),
        skipped(Skip::JoinFromLastLine),
        crate::text!("Neovim moves to the line start. A Vim quirk"),
    )
    .on(&[Row::key('J'), Row::after(G, 'J')]),
    note(
        &[],
        crate::text!("The empty line after a final line break does not count as a line"),
        skipped(Skip::EmptyLastLine),
        crate::text!("Gives the same result as editing the file in Neovim"),
    ),
    note(
        &["o<C-r>a", "3i<C-r>a"],
        crate::text!(
            "When Ctrl-r in Insert mode puts lines or a block: right after o the unused indent goes at once; with a count (3i, 3.) they are put once; a block is as wide as its longest line. In a block change (c), several lines go in once"
        ),
        skipped(Skip::RegisterPutInInsert),
        crate::text!(
            "Neovim leaves the indent after the cursor, puts them again for the count, keeps the width the block was selected with, and copies what went into the first line of a block change into the lines below. Rarely typed"
        ),
    )
    .on(&[Row::other("Ctrl-r", INSERT)]),
    note(
        &["3A<C-t>", "2o<C-d>", "<C-v>jI<C-t>"],
        crate::text!(
            "Ctrl-t and Ctrl-d in a counted insert (3A, 3., 2o) or a block insert shift the line once; the text typed is repeated or copied without the shift"
        ),
        skipped(Skip::CountedInsertShift),
        crate::text!(
            "Neovim types the keys again for the count and shifts each time, and in a block copies part of the indent into the other lines. Rarely typed"
        ),
    )
    .on(&[Row::other("Ctrl-t", INSERT)]),
    note(
        &["ci\""],
        crate::text!("Between two strings, the next string is taken"),
        skipped(Skip::QuoteBetweenStrings),
        crate::text!("Vim pairs quotes counting from the line start. The zz way is more natural"),
    )
    .on(TEXT_OBJECT),
    note(
        &["R<BS>a<Esc>\".p"],
        crate::text!(
            "After Replace mode with Backspace, Ctrl-w, Ctrl-u or Tab, \". holds the text it left"
        ),
        skipped(Skip::ReplaceKeysRetyped),
        crate::text!(
            "Neovim keeps the keys and types them again in Insert mode, where Backspace erases. Rarely typed"
        ),
    )
    .on(&[Row::other("\".", NORMAL_VISUAL)]),
    note(
        &["t(gcc"],
        crate::text!("gc right after a command that failed works"),
        skipped(Skip::MappingAfterFailure),
        crate::text!(
            "In Neovim gc is a mapping, and a failed command throws away the mapped keys it has already read ahead. A quirk"
        ),
    )
    .on(&[Row::after(G, 'c')]),
    note(
        &["ddS<C-r>1"],
        crate::text!(
            "When the text is empty (every line deleted), dd, cc and S still put an empty line into \"1"
        ),
        skipped(Skip::EmptyText),
        crate::text!(
            "Neovim keeps no line in such a text and leaves the registers alone. zz always has a line. Rarely typed"
        ),
    )
    .on(&[Row::other("\"1-\"9", NORMAL_VISUAL)]),
    // Neovim と違う。差分テストはそのキーを作らない
    note(
        &["u", "Ctrl-r"],
        crate::text!(
            "Undo goes back one step of the editor history (not one Insert session; in Replace mode, one key)"
        ),
        NOT_GENERATED,
        crate::text!("The editor component has no public way to group its history"),
    )
    .on(&[
        Row::key_in('u', Places::NORMAL),
        Row::ctrl('r'),
        Row::Ex("u"),
        Row::Ex("red"),
    ]),
    note(
        &["Enter"],
        crate::text!(
            "In Insert mode, Enter keeps the blanks after the cursor (outside Markdown list items)"
        ),
        NOT_GENERATED,
        crate::text!("Line breaks and indentation are left to the editor component"),
    )
    .on(&[Row::other("Enter", INSERT)]),
    note(
        &["."],
        crate::text!("Repeating typed text that had a Tab inserts the same text"),
        NOT_GENERATED,
        crate::text!("Neovim retypes the keys, so the number of spaces changes with the column"),
    )
    .on(&[Row::other(".", NORMAL)]),
    note(
        &["\"%p"],
        crate::text!("\"% holds the full path of the file"),
        NOT_GENERATED,
        crate::text!(
            "Neovim gives the name as it was opened (often relative to the current folder). zz opens files by their full path"
        ),
    )
    .on(&[Row::other("\"%", NORMAL_VISUAL)]),
    note(
        &["Vj:s/a/b/", "\":p", "@:"],
        crate::text!(
            "After : from Visual mode, \": and @: keep the command without '<,'> (@: works on the cursor line)"
        ),
        NOT_GENERATED,
        crate::text!(
            "zz applies the selected lines without writing '<,'> into the command line, and '<,'> needs the selection marks"
        ),
    )
    .on(&[Row::other("\":", NORMAL_VISUAL)]),
    note(
        &["gc", "gcc"],
        crate::text!(
            "Only line comments (// # --). In Markdown, HTML, XML, CSS, PHP, JSON and plain text, gc tells so and does nothing"
        ),
        NOT_GENERATED,
        crate::text!(
            "Neovim wraps each line in the block comment of the file type (<!-- -->, /* */) and warns without one. Can be added"
        ),
    )
    .on(&[Row::after(G, 'c')]),
    note(
        &["%"],
        crate::text!("Only the built-in % (brackets). No word pairs such as if / endif"),
        NOT_GENERATED,
        crate::text!(
            "Word pairs come from a plugin and depend on the file type. zz does not change Vim keys by language"
        ),
    )
    .on(&[Row::key('%')]),
    note(
        &["g Ctrl-d", "] Ctrl-a", "f Ctrl-r", "r Ctrl-d"],
        crate::text!(
            "A Ctrl key typed after g z Z ] [ or after a key that waits for a character (f t r m q @ and so on) works as if typed alone (g Ctrl-d scrolls)"
        ),
        NOT_GENERATED,
        crate::text!(
            "Neovim cancels the pending key and does nothing (r Ctrl-d puts in the control character). Rarely typed, so not matched"
        ),
    ),
    // Neovim と違う。差分テストの外
    note(
        &["/", "?", ":s", ":g"],
        crate::text!(
            "Patterns use the Rust regex syntax (groups are plain parentheses; no \\< or \\c)"
        ),
        OUT_OF_SCOPE,
        crate::text!("The same syntax as the find bar"),
    )
    .on(&[
        Row::key('/'),
        Row::key('?'),
        Row::Ex("s"),
        Row::Ex("%s"),
        Row::Ex("g"),
        Row::Ex("v"),
    ]),
    note(
        &["Ctrl-a"],
        crate::text!(
            "On Linux, Select All of the app; Vim never gets it (adding to a number is macOS only; in Vim, select all with ggVG)"
        ),
        OUT_OF_SCOPE,
        crate::text!("It is the usual Select All on Linux"),
    )
    .on(&[Row::ctrl('a')]),
    note(
        &["q", "@"],
        crate::text!("Macros are kept apart from registers (\"ap does not put a macro)"),
        OUT_OF_SCOPE,
        crate::text!("Keeps recording and playback inside the Vim state machine"),
    )
    .on(&[Row::key('q'), Row::key('@')]),
    note(
        &["m", "'", "`", "gv"],
        crate::text!(
            "Marks, and the last selection that gv selects again, do not move with edits (lines added or deleted above them)"
        ),
        OUT_OF_SCOPE,
        crate::text!("Rarely a problem"),
    )
    .on(&[
        Row::key('m'),
        Row::key('\''),
        Row::key('`'),
        Row::after(G, 'v'),
    ]),
    note(
        &["zt", "zb", "Ctrl-e", "Ctrl-y"],
        crate::text!("Leave 3 lines above and below the cursor"),
        OUT_OF_SCOPE,
        crate::text!(
            "The editor component scrolls back to keep 3 lines around the cursor, so zz uses the same number"
        ),
    )
    .on(&[
        Row::after(SCROLL, 't'),
        Row::after(SCROLL, 'b'),
        Row::ctrl('e'),
        Row::ctrl('y'),
    ]),
    note(
        &["/", "*", ":noh"],
        crate::text!(
            "Search highlight is always on (no :set hls) and only the visible part is painted"
        ),
        OUT_OF_SCOPE,
        crate::text!("Many matches in a large file must not freeze the screen"),
    )
    .on(&[Row::key('/'), Row::key('*'), Row::Ex("noh")]),
    note(
        &["*", "#"],
        crate::text!("Word boundaries are ASCII word characters"),
        OUT_OF_SCOPE,
        crate::text!("Finds English words inside Japanese sentences"),
    )
    .on(&[Row::key('*'), Row::key('#')]),
    note(
        &["w", "b", "e"],
        crate::text!("々 〆 〇 count as kanji"),
        OUT_OF_SCOPE,
        crate::text!("Natural for Japanese (in Vim, 人々 splits into two words)"),
    )
    .on(&[Row::key('w'), Row::key('b'), Row::key('e')]),
    note(
        &["\"a", "\"0", "\"_"],
        crate::text!("Writing to a named register, \"0 or \"_ leaves the OS clipboard alone"),
        OUT_OF_SCOPE,
        crate::text!("Naming a register means you want to keep the clipboard"),
    )
    .on(&[Row::key('"')]),
    note(
        &["R"],
        crate::text!(
            "Text committed by a Japanese input method is inserted, not typed over. Only at the main cursor"
        ),
        OUT_OF_SCOPE,
        crate::text!("The editor component has no public way to type over text"),
    )
    .on(REPLACE_MODE),
    note(
        &["gj", "gk"],
        crate::text!("Move by the display rows of zz (wrapped at word boundaries)"),
        OUT_OF_SCOPE,
        crate::text!("The point is to move by the rows you see"),
    )
    .on(&[Row::after(G, 'j'), Row::after(G, 'k')]),
    // 入れるつもり
    note(
        &["Ctrl-o", "Ctrl-i"],
        crate::text!("Jump list"),
        Stance::Planned,
        crate::text!("Widely used. When it comes, Ctrl-O in Normal moves from Open File to Vim"),
    ),
    note(
        &["u"],
        crate::text!("Undo one Insert session at a time"),
        Stance::Planned,
        crate::text!("A difference you notice. Counting the steps in the Shell is one idea"),
    ),
    note(
        &["''"],
        crate::text!("When the jump goes nowhere new, go one jump further back"),
        Stance::Planned,
        crate::text!("Together with the jump list"),
    ),
    note(
        &["Vl", "V$"],
        crate::text!("In Visual Line, move to the line break"),
        Stance::Planned,
        crate::text!("Done for Visual and Visual Block"),
    ),
    note(
        &["<C-v>A"],
        crate::text!("Remove the automatic indent when leaving without typing"),
        Stance::Planned,
        crate::text!("After leaving Insert mode can do two jobs"),
    ),
    note(
        &["vi\"i\"", "va\"a\""],
        crate::text!(
            "In Visual, a quote object over a wider selection grows it (i\" takes the quotes too, a\" the next string)"
        ),
        Stance::Planned,
        crate::text!(
            "Neovim grows it by where the selection ends (on a quote, just inside the quotes). zz pairs quotes differently (ci\"), so the quote object has to be rebuilt"
        ),
    ),
    note(
        &["Leader"],
        crate::text!("A configurable prefix key"),
        Stance::Planned,
        crate::text!(
            "Requested. Space is the first candidate, so Space gets no new meaning meanwhile"
        ),
    ),
    note(
        &[],
        crate::text!("Jump to any visible place with a couple of keys"),
        Stance::Planned,
        crate::text!("Requested"),
    ),
    note(
        &[],
        crate::text!("Hints for the first key"),
        Stance::Planned,
        crate::text!("The descriptions are ready, so it can be built"),
    ),
    note(
        &[],
        crate::text!("Hints after an operator in the table view"),
        Stance::Planned,
        crate::text!("The table descriptions are ready, so it can be built"),
    ),
    note(
        &["Cmd-Enter", "Ctrl-Enter"],
        crate::text!("Send the AI chat"),
        Stance::Planned,
        crate::text!(
            "The AI bar applies with the same key, so it needs its own context and a check on a real machine. Use :chat for now"
        ),
    ),
    // 要望が出たら
    note(
        &["g0", "g^", "g$", "gm"],
        crate::text!("Start, first non-blank, end and middle of the display row"),
        Stance::OnRequest,
        crate::text!("Can be built from the same row data as gj and gk"),
    ),
    note(
        &["(", ")", "is", "as"],
        crate::text!("Treat 。！？ as the end of a sentence"),
        Stance::OnRequest,
        crate::text!("It would make these keys zz-only and skip more cases in the diff test"),
    ),
    note(
        &["^ Ctrl-d"],
        crate::text!(
            "In Insert mode, delete all the indent of the line and give it back on the next line"
        ),
        Stance::OnRequest,
        crate::text!("Rarely typed. 0 Ctrl-d deletes all the indent"),
    ),
    note(
        &["g*", "g#"],
        crate::text!("Search the word under the cursor, also inside longer words"),
        Stance::OnRequest,
        crate::text!("Easy to add on top of * and #"),
    ),
    note(
        &["[(", "[{", "])", "]}"],
        crate::text!("Jump to the unclosed bracket around the cursor"),
        Stance::OnRequest,
        crate::text!("Can be built from the bracket search of the text objects"),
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
    // 入れない
    note(
        &["Ctrl-w"],
        crate::text!("Split windows"),
        Stance::Rejected,
        crate::text!("zz has no splits (decided they are not needed)"),
    ),
    note(
        &["zf", "zo", "zc"],
        crate::text!("Folding"),
        Stance::Rejected,
        crate::text!("zz has no folding"),
    ),
    note(
        &[":map", "vimrc"],
        crate::text!("Remapping keys, Vim script and plugins"),
        Stance::Rejected,
        crate::text!("Beyond a lightweight editor"),
    ),
    note(
        &["gr", "K", "gO", "[d", "]d"],
        crate::text!("The LSP mappings of Neovim"),
        Stance::Rejected,
        crate::text!("zz is not an IDE"),
    ),
    note(
        &["*", "#", "@", "Q", "]b", "[b"],
        crate::text!("Other defaults of Neovim only (* # @ Q in Visual, ]b [b and the like)"),
        Stance::Rejected,
        crate::text!("New mappings that Vim does not have. Anything needed is decided one by one"),
    ),
    note(
        &["gh", "Ctrl-o", "Ctrl-n", "Ctrl-p", "Ctrl-k"],
        crate::text!("Select mode; in Insert mode, one Normal command, completion and digraphs"),
        Stance::Rejected,
        RARELY_USED,
    ),
    note(
        &["=", "!"],
        crate::text!("Operators that reindent or filter through a command"),
        Stance::Rejected,
        crate::text!("They need rules per language. :{range}! and the AI cover them"),
    ),
    note(
        &["mA", "'[", "'.", "g;", "g,"],
        crate::text!("Uppercase marks, automatic marks and the change list"),
        Stance::Rejected,
        RARELY_USED,
    ),
    note(
        &["/foo/e", "3/", "gn"],
        crate::text!("Search offsets, counted searches and the match as a text object"),
        Stance::Rejected,
        RARELY_USED,
    ),
    note(
        &[":s///c", ":g//p"],
        crate::text!("Confirming each replacement, printing matching lines and the like"),
        Stance::Rejected,
        crate::text!("Replace in the find bar covers it"),
    ),
    note(
        &[":set sw", ":set et"],
        crate::text!("Other :set options"),
        Stance::Rejected,
        crate::text!("The settings file and :set ts cover them"),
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
                .filter(|note| note.stance == skipped(skip))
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
                assert!(exists, "{row:?}（{}）", note.about);
            }
        }
    }

    /// 行を指すのは Neovim と違う決めごとだけ（まだないもの・入れないものは、今ある行の印にしない）
    #[test]
    fn only_differences_point_to_rows() {
        for note in NOTES {
            if !matches!(note.stance, Stance::Differs(_)) {
                assert!(note.rows.is_empty(), "{note:?}");
            }
        }
    }

    /// 説明と理由は空でない（Neovim と同じでないキーには理由がある）
    #[test]
    fn descriptions_and_reasons_are_not_empty() {
        let filled = |text: &str| !text.trim().is_empty();
        for key in OTHER_KEYS {
            assert!(filled(key.mode) && filled(key.about), "{key:?}");
            assert!(key.origin.reason().is_none_or(filled), "{key:?}");
        }
        for note in NOTES {
            assert!(filled(note.about) && filled(note.reason), "{note:?}");
            assert!(note.keys.iter().all(|key| filled(key)), "{note:?}");
        }
    }
}
