//! キーの台帳のうち、割り当ての表（[`super::keymap::VIM`]）に載らないもの。
//!
//! - [`UNBOUND_KEYS`]: 表に載らないキー（回数・`.`・Esc・矢印・Insert の中のキーなど。エンジンのコードが受ける）
//! - [`NOTES`]: 表の外の決めごと（Neovim と意図して違う挙動・まだないもの・入れないもの）と、その理由
//!
//! Neovim と違う決めごとは、それが当たる台帳の行（割り当ての表・[`UNBOUND_KEYS`]・Ex コマンド）を [`Row`] で指す。
//! 指された行は、行の由来が「同じ」でも台帳に「一部違う」と出る（キーの表の行だけを読んでも「まったく同じ」と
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
use super::keymap::{Binding, Lead, Origin, Places, VimKey};

/// 待ちのキーガイドの一覧（テキストオブジェクト・レジスタ・印・マクロ）。台帳はこれも並べる
pub use super::guide::{
    JUMP_MARK, PLACE_AT_MATCHES, PLAY, RECORD, REGISTERS, SET_MARK, TEXT_OBJECTS,
};

/// 表に載らないキー 1 つ（文法・引数・Insert など、エンジンのコードが受けるもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnboundKey {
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
        chord: VimKey,
        places: Places,
    },
    /// 表に載らないキー（[`UNBOUND_KEYS`]）の行: このキーを持ち、モードが同じもの
    Unbound {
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
            chord: VimKey::Char(ch),
            places,
        }
    }

    /// 割り当ての表の、前置きのない Ctrl のキーの行
    const fn ctrl(ch: char) -> Self {
        Self::Vim {
            lead: None,
            chord: VimKey::Control(ch),
            places: Places::ALL,
        }
    }

    /// 割り当ての表の、前置き `lead` のあとの文字のキーの行
    const fn after(lead: Lead, ch: char) -> Self {
        Self::Vim {
            lead: Some(lead),
            chord: VimKey::Char(ch),
            places: Places::ALL,
        }
    }

    /// 表に載らないキーの行
    const fn unbound(key: &'static str, mode: &'static str) -> Self {
        Self::Unbound { key, mode }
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
            Self::Unbound { .. } | Self::Ex(_) => false,
        }
    }

    /// 表に載らないキーの行 `other` に当たるか
    #[must_use]
    pub fn is_unbound_key(self, other: &UnboundKey) -> bool {
        match self {
            Self::Unbound { key, mode } => mode == other.mode && other.keys.contains(&key),
            Self::Vim { .. } | Self::Ex(_) => false,
        }
    }

    /// Ex コマンドの行 `entry` に当たるか
    #[must_use]
    pub fn is_ex(self, entry: &ExEntry) -> bool {
        match self {
            Self::Ex(command) => command == entry.name,
            Self::Vim { .. } | Self::Unbound { .. } => false,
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
    /// 矩形選択の上で、矩形の右端に届かない行があるのに貼る（`$` で選んだ矩形も）。Normal モードで、行によって幅の
    /// 違う矩形（`$` でヤンクした矩形など）を貼る。`$` でヤンクした矩形を貼ると、Neovim は矩形の左端に届かない行を
    /// 矩形の幅より 1 つ多い空白にし、ほかの行は矩形の幅までしか埋めない（zz は空白の行も含めた、いちばん広い行
    /// まで埋める）。落ちないことと UTF-8 の境目を壊さないことは `vim/tests/edges.rs` で確かめる
    BlockPutPastLineEnd,
    /// 全角の文字がある行にかかる矩形選択。zz は矩形の列を書記素の数で数え、Neovim は見た目の列で数えて端の全角を割る
    /// （タブ文字も同じく違うが、差分テストの作る例にタブ文字は入らないので見分けない）
    BlockOverWideCharacters,
    /// 行頭で、大文字・小文字のオペレータ（`g?` も）に動かないモーションを付ける（`gu0` `g~h` `gU^` `gug0`、テキストの
    /// 先頭の `g~{`。オペレータのあとの `v` で空にした範囲 `g~v~` `g?vip` と、コメントでない行の `gUgc` も。繰り返す
    /// `.` も）
    CaseOperatorAtLineStart,
    /// 始めの行が最後の行より後ろの `:{N},$`。Neovim は入れ替えてよいかを聞き、次に打つキーを答えにする
    BackwardsExRange,
    /// 失敗したモーション（最後の行で回数付きの `$` `g_`、テキストの先頭の `b` `B` `ge` `gE`、見つからない
    /// `/` `?` `n` `N`（パターンがない `n` `N` も））。Neovim は失敗しても保ちたい列を変える
    FailedMotion,
    /// 置換モードで、`r` のあとの `R` で消すキー。Neovim は `r` の replace stack を残していて、打っていない文字を変える
    ReplaceAfterChar,
    /// 置換モードで、`Ctrl-W` `Ctrl-U` で行頭から前の行へ戻った直後に消す・`Ctrl-W` `Ctrl-U` がからんで空白だけの
    /// 行へ戻る。Neovim は前の行へ戻ると replace stack がずれ、そのあとに消すと元の文字や空白だけの行の扱いが変わる。
    /// 回数が 3 以上の置換モード（`3R`）で `Ctrl-W` `Ctrl-U` を打ってから抜けるときも（抜けるときに打ち直した分で起きる）
    WordEraseCombination,
    /// 回数付きの置換モード（`2R` から）で、消すキーで改行を消して前の行へ戻ってから抜ける。Neovim は抜けるときに
    /// 打ち直した分でも、自動の字下げと改行を足して消し直す。zz は、打ち直した分でカーソルの前の字下げを消す
    /// （行頭の空白のあとで `<CR><BS><BS>`）
    CountedReplaceLineJoin,
    /// カーソルがもう行（折り返さないので画面の行も同じ）の最初の空白でない文字にあって動かない `g^`（Normal・Visual）。
    /// Neovim は `j` `k` で保ちたい列を 0 にする（動いたときは zz と同じく今の列）
    ScreenLineStartInPlace,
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
    /// テキストの最後の行が空で、その上にカーソルがあるときの `iw` `iW`。Neovim は前の行の最後の文字まで戻って選ぶ
    InnerWordOnEmptyLastLine,
    /// Visual の `f` `t` `F` `T` とその文字のすぐあとの `*` `#`。Neovim は `f` の文字を読むときに次のキーの割り当て
    /// （Visual の `*` `#` は Neovim の既定の割り当て）を先に展開するので、`f` で動く前の選択で探し、`f` が
    /// 失敗すると探さない
    StarRightAfterFind,
    /// 全角の `。` `！` `？` があるテキストで、文のモーション・テキストオブジェクト（`(` `)` `is` `as`。繰り返す
    /// `.` も）を使う。zz は文の終わりの記号とし（後ろに空白がなくても）、Neovim はしない
    WideSentenceEnd,
    /// ASCII でない語の文字（`é`・全角の英字・漢字・かななど）がある行で、Normal の `*` `#`（オペレータのあとも）を
    /// 打つ。zz は ASCII の語の文字だけを語の境目に数えるので長い語の途中でも止まり、Neovim は止まらない（`ｆｏ` の
    /// 中の `ｏ`。Neovim の `iskeyword` は `é` も語の文字にするので、`café` の中の `caf`）
    WideWordStar,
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
    /// テキストが空のとき（すべての行を消したあと）か空の 1 行だけのときに行を消す・変える（`dd` `cc` `S`）。
    /// Neovim は行のないバッファとして何も消さず、番号のレジスタをずらさない（`op_delete` の `ML_EMPTY`）。zz は、`cc`
    /// `S` では空の行を 1 つ消したとして `"1` に入れる。`d` は、テキストが空（`""`）ならレジスタを変えない（Neovim と
    /// 同じ）が、ほかのキーで 1 行だけの行を空にしたあとも同じなので、空の 1 行をレジスタに入れる Neovim と違う。空の 1 行だけのテキストの `dd` は、Neovim は保存すると改行を 1 つ書き、zz は
    /// 何も書かない。そこへ行単位の Visual の `p` `P` で何も貼らないか空の行を 1 つだけ貼ると、Neovim は空の行を
    /// 1 つ持つバッファになって改行を 1 つ書き、zz は空のテキストのままで何も書かない。空の 1 行に行を貼ると、Neovim は
    /// 貼った行の後ろに空の行を残し、zz は残さない。文字単位の Visual の `p` `P` で行を貼ると、Neovim は貼ったあとの
    /// 終わりの空の行を消し、zz は残す
    EmptyText,
    /// Insert モードの `Ctrl-R` で打ったように入れた改行を含む入力を、`.` か `".`（`".p`、Insert モードの
    /// `Ctrl-R .`）で繰り返す。zz は入った文字（改行のあとの自動の字下げも）をそのまま入れ、Neovim は打った文字を
    /// 打ち直す（改行のたびに、そこでの字下げを入れ、カーソルの後ろの空白を消す）
    LineBreakRetyped,
    /// Visual モードで、空のレジスタ（何も取らなかったヤンクのあとも）か `"_` を `p` `P` で貼る（まだ何も入力して
    /// いない `".` を行単位の選択に貼るのも）。Neovim は選択を消してから失敗し、zz は選択を残す
    EmptyRegisterVisualPut,
    /// 行を足す・消す・動かす編集のときに覚えていた位置（`a`〜`z` の印・`''`・ジャンプリスト）へ、`'a` `` `a ``
    /// `''`（バッククォート 2 つも）`Ctrl-O` `Ctrl-I` で動く。Neovim は印を行に合わせて動かし、zz は動かさない。
    /// `gc` で行をコメントにした・外したときの `''` も（Neovim は消し、zz は残す）
    MarkMovedByEdit,
    /// テキストを変えなかった変更（字下げのない行の `<`、小文字だけの `gu`、何も上書きしていない置換モードの
    /// Backspace、字下げのない行の Insert モードの `Ctrl-D`、何も変えないマクロなど）か、置換モードで何も変えない
    /// 消すキー（`Ctrl-W` `Ctrl-U`、まだテキストを変えていないときの Backspace）を打った入力のあとの `u` `Ctrl-R`。
    /// Neovim は何も変えない段を作り、置換モードではその消すキーを打った所から段を始める。zz はテキストを変えた
    /// ものだけを、変えた所から段にする。`Ctrl-R` は、zz がやり直せる段を残したときだけ（zz も何も変えない変更の
    /// 多くでやり直せる段を捨てる）
    EmptyUndoStep,
    /// 元に戻す・やり直すで、改行で終わるテキストになる（後ろに空の最後の行が戻る）。Neovim はその空の行を行として
    /// 数え、zz はカーソルが乗るまで数えない。差分テストは、数えない間に zz のカーソルが数える最後の行に来た例だけを
    /// 比べない
    EmptyLastLineRewound,
    /// 前置き（`g` `z` `Z` `]` `[`）か 1 文字を待つキー（`f` `t` `r` `m` `q` `@` など）のあとの Ctrl のキー（`Z<C-r>`）。
    /// zz はその Ctrl のキーだけを打ったのと同じに効き、Neovim は打ちかけごと捨てる。差分テストはこの形を作らないが、
    /// オペレータのあとの検索が失敗すると（`c/語<CR>`）、Insert モードで打つつもりのキーが Normal モードに届いて
    /// この形になる
    ControlAfterPrefix,
    /// 置いたカーソルがあるときに、主のカーソルではテキストを変えなかった変更（記号の上の `~`、大文字だけの語の
    /// `gUiw`、空にした行の `D`）。Neovim はほかのカーソルで繰り返さず、zz は繰り返す。主のカーソルの所に置いた
    /// カーソルも、zz は主のカーソルと一緒に動かす
    MainCursorChangedNothing,
    /// 置いたカーソルがあるときの変更で、あるカーソルの変更がほかのカーソルに届く（ほかのカーソルの字・行・すぐ
    /// 後ろの字を消す・変える。2 つのカーソルの変更が重なる）。同じ所に寄ったカーソルのどれを残すか、繰り返す順、
    /// 行末より後ろに残ったカーソルの扱いが、Neovim と zz で違う
    CursorsReachEachOther,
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
        Self::WordEraseCombination,
        Self::CountedReplaceLineJoin,
        Self::ScreenLineStartInPlace,
        Self::ShiftCommandColumn,
        Self::ChangedNothing,
        Self::BracketObjectPastTheLine,
        Self::AroundWordPastTheLine,
        Self::JoinFromLastLine,
        Self::InnerWordOnEmptyLastLine,
        Self::StarRightAfterFind,
        Self::WideSentenceEnd,
        Self::WideWordStar,
        Self::RegisterPutInInsert,
        Self::CountedInsertShift,
        Self::QuoteBetweenStrings,
        Self::ReplaceKeysRetyped,
        Self::MappingAfterFailure,
        Self::EmptyText,
        Self::LineBreakRetyped,
        Self::EmptyRegisterVisualPut,
        Self::MarkMovedByEdit,
        Self::EmptyUndoStep,
        Self::EmptyLastLineRewound,
        Self::ControlAfterPrefix,
        Self::MainCursorChangedNothing,
        Self::CursorsReachEachOther,
    ];
}

const fn unbound(
    keys: &'static [&'static str],
    mode: &'static str,
    about: &'static str,
    origin: Origin,
) -> UnboundKey {
    UnboundKey {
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
pub const UNBOUND_KEYS: &[UnboundKey] = &[
    unbound(
        &["1-9", "0"],
        NORMAL_VISUAL,
        crate::text!("Count for the next command (0 only after another digit)"),
        Origin::Neovim,
    ),
    unbound(
        &["."],
        NORMAL,
        crate::text!("Repeat the last change"),
        Origin::Neovim,
    ),
    unbound(
        &["\"1-\"9", "\"-"],
        NORMAL_VISUAL,
        crate::text!(
            "Numbered registers keep the last deletes of lines, newest first; \"- keeps the last delete within a line"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["\".", "\":", "\"/", "\"%"],
        NORMAL_VISUAL,
        crate::text!(
            "Read-only registers: the last insert (\".p types it again), command line, search pattern and file name"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["Esc", "Ctrl-[", "Ctrl-C"],
        NORMAL_VISUAL,
        crate::text!("Drop a half-typed command and go back to Normal"),
        Origin::Neovim,
    ),
    unbound(
        &["Left", "Down", "Up", "Right", "Enter"],
        NORMAL_VISUAL,
        crate::text!("Same as h j k l and + (after g too)"),
        Origin::Neovim,
    ),
    unbound(
        &["Backspace"],
        NORMAL_VISUAL,
        crate::text!("Same as h"),
        Origin::Differs(crate::text!(
            "Stops at the start of the line (Neovim goes back to the end of the line above). Rarely relied on"
        )),
    ),
    unbound(
        &["PageDown", "PageUp"],
        NORMAL_VISUAL,
        crate::text!("Same as Ctrl-F and Ctrl-B"),
        Origin::Neovim,
    ),
    unbound(
        &["Shift-Left", "Shift-Down", "Shift-Up", "Shift-Right"],
        NORMAL_VISUAL,
        crate::text!("Start or extend a selection"),
        Origin::Differs(crate::text!(
            "Selects like other apps (Neovim moves by word or screen)"
        )),
    ),
    unbound(
        &["Alt-click"],
        NORMAL,
        crate::text!(
            "Place a cursor where you click, or remove the one there (Option-click on macOS). The cursor stays where it is"
        ),
        Origin::Differs(crate::text!(
            "Neovim uses Ctrl-click, which is a right click on macOS. zz uses Alt-click as VS Code does"
        )),
    ),
    unbound(
        &["I", "A", "O", "$"],
        crate::text!("Visual Block"),
        crate::text!(
            "Insert on every line at the left / right edge; swap the left and right corners; extend to the line ends"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["dgc", "gcgc"],
        crate::text!("After an operator"),
        crate::text!(
            "gc is the commented lines around the cursor (gcgc uncomments them; nothing if the line is not a comment)"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["Esc", "Ctrl-[", "Ctrl-C"],
        INSERT,
        crate::text!("Back to Normal"),
        Origin::Neovim,
    ),
    unbound(
        &["jk", "kj"],
        INSERT,
        crate::text!("Typed quickly, back to Normal"),
        Origin::Own(crate::text!(
            "A popular mapping, built in as a setting ([vim] escape_sequences; empty to turn off)"
        )),
    ),
    unbound(
        &["Ctrl-O"],
        INSERT,
        crate::text!("Run one Normal command, then back to Insert"),
        Origin::Neovim,
    ),
    unbound(
        &["Ctrl-W", "Ctrl-U"],
        INSERT,
        crate::text!("Delete the word before the cursor / back to the start of the line"),
        Origin::Neovim,
    ),
    unbound(
        &["Ctrl-R"],
        INSERT,
        crate::text!(
            "Insert a register as typed (Ctrl-R a); Ctrl-R Ctrl-O puts it as is, Ctrl-R Ctrl-P fixes its indent"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["Ctrl-T", "Ctrl-D"],
        INSERT,
        crate::text!(
            "Indent / outdent the line by the indent width; 0 Ctrl-D deletes the typed 0 and all the indent"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["Ctrl-Y"],
        INSERT,
        crate::text!(
            "Insert the character above the cursor (at the same column of the line above)"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["Tab", "Backspace"],
        INSERT,
        crate::text!("Insert / delete by the indent width (smarttab)"),
        Origin::Neovim,
    ),
    unbound(
        &["Delete"],
        INSERT,
        crate::text!(
            "Delete the character after the cursor; at the end of a line, join the next line"
        ),
        Origin::Neovim,
    ),
    unbound(
        &["Enter"],
        INSERT,
        crate::text!("Break the line; the new line keeps the indent"),
        Origin::Neovim,
    ),
    unbound(
        &["Enter", "Tab", "Shift-Tab"],
        INSERT,
        crate::text!(
            "On a Markdown list item: Enter continues the item (on an empty item, moves it one level out, or ends the list at the top level); Tab / Shift-Tab move the item one level in / out"
        ),
        Origin::Own(crate::text!(
            "Only when the language is Markdown. Neovim does not continue lists (its formatoptions have no r or o)"
        )),
    ),
    unbound(
        &[],
        INSERT,
        crate::text!("Other keys are left to the editor component"),
        Origin::Differs(crate::text!(
            "The OS text input keys keep working (on macOS, the Emacs-like Ctrl-A / E / K and so on)"
        )),
    ),
    unbound(
        &["Backspace", "Ctrl-W", "Ctrl-U"],
        REPLACE,
        crate::text!("Characters type over the text; these keys bring back the original"),
        Origin::Neovim,
    ),
    unbound(
        &["Enter", "Esc"],
        crate::text!("Command line (: / ?)"),
        crate::text!("Run / cancel"),
        Origin::Differs(crate::text!(
            ": opens like the command palette and lists matching Ex commands as you type"
        )),
    ),
];

/// zz にないもの（台帳の「zz にないもの」の章）。文は台帳の表の列の順（Neovim では・理由）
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

/// Neovim と意図して違うもの（台帳の「わざと Neovim と違えているもの」の章）。文は台帳の表の列の順
/// （Neovim では・zz では・理由）。`compared` は差分テストでの扱い（表には出さない）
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
    Row::unbound("Backspace", REPLACE),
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
        &["$<C-v>jjy<C-v>jjp", "$<C-v>jjy0P"],
        crate::text!(
            "A block yanked with `$` turns each line short of the block into spaces one wider than the block, and putting it pads the other lines only to the block width (on a of the three lines `abc`, `d`, `efgh`: `$<C-v>jjy` and then `<C-v>jjp` makes line 3 `efghh`, and `0P` makes the lines `c abc`, `   d`, `ghefgh`)"
        ),
        crate::text!(
            "Pads the other lines to the widest line of the block, the line of spaces included (line 3 becomes `efgh h`, and `0P` makes `c  abc`, `   d`, `gh efgh`). The cursor may also end up in another place than in Neovim"
        ),
        skipped(Skip::BlockPutPastLineEnd),
        crate::text!(
            "Rarely used, and matching it means keeping the block width in the register apart from its text. zz only makes sure it does not crash or break characters"
        ),
    )
    .on(&[
        Row::key_in('p', Places::NO_OPERATOR),
        Row::key_in('P', Places::NO_OPERATOR),
    ]),
    differs(
        &["v\"ap", "v\"_p", "V\".p"],
        crate::text!(
            "Visual `p` `P` with an empty register (nothing put in it yet, or an empty yank such as `Y` on an empty line) deletes the selection and then fails with E353. With `\"_` it deletes the selection and puts nothing. `\".` with nothing typed yet deletes a linewise selection and then fails with E29"
        ),
        crate::text!(
            "Keeps the selection and its text, reports E353 (E29 for `\".`) and fails (stopping a macro). With `\"_` it does nothing"
        ),
        skipped(Skip::EmptyRegisterVisualPut),
        crate::text!(
            "When there is nothing to put, deleting the selection only loses text. Without a register name the register shares the OS clipboard, so it is rarely empty"
        ),
    )
    .on(&[Row::key_in('p', Places::VISUAL), Row::key_in('P', Places::VISUAL)]),
    differs(
        &["<C-v>jld"],
        crate::text!(
            "When a block (`Ctrl-V`) covers full-width characters or tabs, columns are counted by display width (a full-width character is 2 columns, and a tab reaches the next tab stop), and a character half inside the block is split into spaces (from b of `abcde` down to ス of `テスト` below, `<C-v>jld` leaves `ae` and a space and ト)"
        ),
        crate::text!(
            "Counts columns by characters (a full-width character or a tab is 1 column) and never splits a character (the same keys delete only b and ス, leaving `acde` and `テト`)"
        ),
        skipped(Skip::BlockOverWideCharacters),
        crate::text!(
            "Splitting a character into a space breaks the text. zz keeps characters intact"
        ),
    )
    .on(&[Row::ctrl('v')]),
    differs(
        &["gu0", "g~h", "gU^", "g~{", "g~v~", "gUgc"],
        crate::text!(
            "With the cursor at the line start, a case operator (`gu` `gU` `g~` `g?`) with a motion that goes nowhere (`gu0`, `g~h`, `gU^`, or `g~{` at the start of the text), with a range made empty by `v` (`g~v~`), or with `gc` on a line that is not a comment (`gUgc`) changes the character under the cursor on line 1 and the whole line on later lines"
        ),
        crate::text!(
            "Changes nothing (the range is empty, so there is nothing to apply it to)"
        ),
        skipped(Skip::CaseOperatorAtLineStart),
        crate::text!(
            "A Vim quirk that changes text you did not expect with a motion that does not move. Matching it gains nothing"
        ),
    )
    .on(&[
        Row::after(G, 'u'),
        Row::after(G, 'U'),
        Row::after(G, '~'),
        Row::after(G, '?'),
    ]),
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
        &["$", "g_", "b", "B", "ge", "gE", "/", "?", "n", "N"],
        crate::text!(
            "A failed motion (`b` at the start of the text, a `/` search with no match, `2$` on the last line) still sets the column that `j` and `k` keep to the current one (on a of the lines `a`, `bcd`: `$bj` goes to the start of line 2)"
        ),
        crate::text!(
            "A failed motion changes nothing (the same `$bj` goes to the end of line 2). A counted `b` or `ge` that reaches the start of the text partway fails but stays there, as in Neovim"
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
        Row::key('n'),
        Row::key('N'),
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
        &["R<CR><C-w><BS>", "R<CR><BS><C-u>"],
        crate::text!(
            "In Replace mode (`R`), erasing right after `Ctrl-W` or `Ctrl-U` goes back to the line above, or erasing back to a line with only blanks with `Ctrl-W` or `Ctrl-U` (or with Backspace after them), may turn original characters into spaces (on the space after d of `ab cd ef`: `R<CR><C-w><BS><Esc>` turns d into a space, leaving `ab c` and a space on line 1)"
        ),
        crate::text!(
            "Ends up unlike Neovim (the same keys delete d, leaving `ab c` on line 1). An original character on the line above may be lost. The same goes for a count (`3R`), which retypes these keys when leaving Replace mode"
        ),
        skipped(Skip::WordEraseCombination),
        crate::text!(
            "Rarely typed, and Neovim follows no clear rule here either. Matching it gains nothing"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &["3R<CR><BS><BS>"],
        crate::text!(
            "In a counted Replace mode (`3R`), Enter right after the indent and two Backspaces (taking back the automatic indent and the line break) undo each other, also when the count repeats them (on the first non-blank of `  abc`: `3R<CR><BS><BS><Esc>` leaves `  abc`)"
        ),
        crate::text!(
            "The repeats for the count delete the indent before the cursor (the same keys leave `abc`)"
        ),
        skipped(Skip::CountedReplaceLineJoin),
        crate::text!(
            "Rarely typed: the keys take back what they typed, so the count has nothing to repeat. Matching it gains nothing"
        ),
    )
    .on(REPLACE_MODE),
    differs(
        &["g^"],
        crate::text!(
            "A `g^` that does not move (the cursor is already on the first non-blank) sets the column that `j` and `k` keep to the start of the line (on a of `    abc` with a longer line below: `g^j` lands at the start of the line below)"
        ),
        crate::text!(
            "`g^` keeps the column of the cursor whether it moves or not (the same keys land on the 5th character of the line below)"
        ),
        skipped(Skip::ScreenLineStartInPlace),
        crate::text!(
            "Looks like a quirk of Neovim: when `g^` moves, Neovim also keeps the column it moved to"
        ),
    )
    .on(&[Row::after(G, '^')]),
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
        &["diw", "ciw"],
        crate::text!(
            "`iw` on an empty line that is the last line of the text reaches back to the last character of the line above (`ab` and an empty line: `diw` gives `a`)"
        ),
        crate::text!("Selects only the empty line, as on any other empty line"),
        skipped(Skip::InnerWordOnEmptyLastLine),
        crate::text!(
            "Deleting a character of the line above from an empty line is a Vim quirk. Matching it gains nothing"
        ),
    )
    .on(TEXT_OBJECT),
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
    differs(
        &["o<C-r>a", "3i<C-r>a"],
        crate::text!(
            "When `Ctrl-R` in Insert mode puts several lines or a block without typing them: right after `o` the automatic indent stays after the put lines; in a counted insert (`3i`, or a counted `.`) they are put again for the count; a block keeps the width it was selected with; and in a block change (`c` on a `Ctrl-V` selection) what went into the first line is copied to the lines below"
        ),
        crate::text!(
            "Right after `o` the unused indent goes away; in a counted insert they are put once; a block is as wide as its longest line; several lines go into a block change once"
        ),
        skipped(Skip::RegisterPutInInsert),
        crate::text!("Details of putting without typing that are rarely met. Matching them gains little"),
    )
    .on(&[Row::unbound("Ctrl-R", INSERT)]),
    differs(
        &["3A<C-t>", "2o<C-d>", "<C-v>jI<C-t>"],
        crate::text!(
            "`Ctrl-T` and `Ctrl-D` in a counted insert (`3A<C-t>x<Esc>`, `2o`, or a counted `.`) shift the line again each time the typed keys are repeated, and in a block insert (`<C-v>jI`) part of the indent is copied into the other lines"
        ),
        crate::text!(
            "Shift the line once; the typed text is repeated or copied without the shift"
        ),
        skipped(Skip::CountedInsertShift),
        crate::text!(
            "Rarely typed. zz repeats the text that went in, not the keys"
        ),
    )
    .on(&[Row::unbound("Ctrl-T", INSERT)]),
    differs(
        &["3i<Del>", "3A<BS>", "3A<C-w>"],
        crate::text!(
            "`Delete` in a counted insert (`3ix<Del><Esc>`), and Backspace, `Ctrl-W` or `Ctrl-U` there before where typing started (`3A<BS>x<Esc>`, `3A<C-w>x<Esc>`), delete again each time the typed keys are repeated"
        ),
        crate::text!("Deletes once; only the typed text is repeated"),
        NOT_GENERATED,
        crate::text!("Rarely typed. zz repeats the text that went in, not the keys"),
    )
    .on(&[
        Row::unbound("Delete", INSERT),
        Row::unbound("Backspace", INSERT),
        Row::unbound("Ctrl-W", INSERT),
    ]),
    differs(
        &["ci\""],
        crate::text!(
            "Between two strings (on x in `\"a\" x \"b\"`), `ci\"` takes what lies between them (x and the spaces around it) as the inside of quotes and changes it"
        ),
        crate::text!("Changes the next string (b)"),
        skipped(Skip::QuoteBetweenStrings),
        crate::text!(
            "Changing what lies outside the strings is of no use. Taking the next string is more natural"
        ),
    )
    .on(TEXT_OBJECT),
    differs(
        &["R<Tab><Esc>\".p"],
        crate::text!(
            "`\".` keeps the keys typed in Replace mode, and `\".p` (or `Ctrl-R .` in Insert mode) types them again in Insert mode, where Backspace erases and Tab fills up to the next tab stop from there (on a of `xab`: `R<Tab><Esc>` puts 3 spaces, and `\".p` then puts 4 more)"
        ),
        crate::text!(
            "After Replace mode with Backspace, `Ctrl-W`, `Ctrl-U` or Tab, `\".` holds the text Replace mode left (the same `\".p` puts the same 3 spaces)"
        ),
        skipped(Skip::ReplaceKeysRetyped),
        crate::text!(
            "Typed characters and Backspace in Insert mode are left to the editor component, so zz cannot type keys again. Rarely typed"
        ),
    )
    .on(&[Row::unbound("\".", NORMAL_VISUAL)]),
    differs(
        &["kyyjI<C-r>\"<Esc>gg."],
        crate::text!(
            "`.` and `\".p` (or `Ctrl-R .` in Insert mode) type the last insert again, so a line break that `Ctrl-R` typed gets the indent of the line where it is repeated, and the blanks after the cursor go away (on c of `  ab` and `cd`: `kyyjI<C-r>\"<Esc>` puts `  ab` above `cd`, and `gg.` then indents the new second line by 4 spaces)"
        ),
        crate::text!(
            "Inserts the same text that went in, with the indent it got the first time (the same `gg.` indents it by 2 spaces)"
        ),
        skipped(Skip::LineBreakRetyped),
        crate::text!(
            "The `.` of zz remembers the text that went in, not the keys (as with Tab). Repeating a line break that `Ctrl-R` typed is rare"
        ),
    )
    .on(&[Row::unbound("Ctrl-R", INSERT)]),
    differs(
        &["A<C-r><C-o>."],
        crate::text!(
            "In Insert mode, `Ctrl-R Ctrl-O .` and `Ctrl-R Ctrl-P .` type the last insert again and stay in Insert mode before its last character (after `ixy<Esc>` on c of `abc d`, `A<C-r><C-o>.z<Esc>` makes it `abxyc dxzy`)"
        ),
        crate::text!(
            "Types `i` and then the last insert, and leaves Insert mode (the same keys make it `abxyc dixy`)"
        ),
        NOT_GENERATED,
        RARELY_USED,
    )
    .on(&[Row::unbound("Ctrl-R", INSERT)]),
    differs(
        &["t(gcc"],
        crate::text!(
            "`gc` right after a command that fails does nothing: `gc` is a mapping, and a failed command (`t(` on a line without `(`) throws away the keys it has already read ahead (`t(gcc` leaves the line as it is)"
        ),
        crate::text!("`gc` works as usual (`t(gcc` comments the line)"),
        skipped(Skip::MappingAfterFailure),
        crate::text!("A quirk of mappings in Neovim. Matching it gains nothing"),
    )
    .on(&[Row::after(G, 'c')]),
    differs(
        &["ddS<C-r>1", "ddV\"_P", "ddvp", "yyDVp", "xddp", "ddpdd"],
        crate::text!(
            "When every line is deleted, the text has no line, and `dd`, `cc` and `S` there leave the registers alone (on the one line `ab`: `ddS<C-r>1` puts `ab` back). Visual `p` `P` there drop the empty line left at the end: putting nothing or one empty line over a linewise selection leaves one empty line, and saving writes one line break (`ddV\"_P` on `ab`); putting lines over a characterwise selection leaves no empty line after them (`ddvp` on `ab`: an empty line and `ab`). When the text is one empty line, `dd` there puts the empty line into the registers and leaves it (saving writes one line break; `xddp` on `a` gives one empty line), and putting lines over it with Visual `p` keeps an empty line after them (`yyDVp` on `ab`: `ab` and an empty line). Putting lines with `p` into the text with no line leaves an empty line above them, and deleting the put lines again leaves that empty line (saving writes one line break; `ddpdd` on `ab`)"
        ),
        crate::text!(
            "The text always has a line, so `S` there puts the empty line into `\"1` (the same keys put an empty line). Deleting in an empty text leaves the registers alone, also when other keys emptied its one line (`xddp` on `a` puts `a` back). After `ddV\"_P` the text stays empty and saving writes nothing; after `ddvp` an empty last line stays after `ab`. `dd` on one empty line leaves an empty text (saving writes nothing), and the same `yyDVp` gives `ab` only. The same `ddpdd` leaves an empty text (saving writes nothing)"
        ),
        skipped(Skip::EmptyText),
        crate::text!("Rarely met. Gives the same result unless the text has no line or only one empty line"),
    )
    .on(&[Row::unbound("\"1-\"9", NORMAL_VISUAL)]),
    differs(
        &["m", "'", "`", "gv", "Ctrl-O", "Ctrl-I"],
        crate::text!(
            "Marks (`ma`), the place before a jump (`''`), the places in the jump list (`Ctrl-O`) and the selection that `gv` selects again move with lines added or deleted above them, so they keep pointing at the same text. `gc` forgets `''` when it is on a line that `gc` comments or uncomments"
        ),
        crate::text!(
            "They stay put (the same line and column, or the same character position for `gv`), so after `dd` above them they point elsewhere"
        ),
        skipped(Skip::MarkMovedByEdit),
        crate::text!(
            "Not a problem when you set a mark and soon jump back. Moving them with edits needs a way to fix up the marks on every change"
        ),
    )
    .on(&[
        Row::key('m'),
        Row::key('\''),
        Row::key('`'),
        Row::after(G, 'v'),
        Row::ctrl('o'),
        Row::ctrl('i'),
    ]),
    differs(
        &["g Ctrl-D", "] Ctrl-A", "f Ctrl-R", "r Ctrl-D"],
        crate::text!(
            "A Ctrl key after `g` `z` `Z` `]` `[` or after a key that waits for a character (`f` `t` `r` `m` `q` `@` and so on) drops the half-typed command and does nothing (`Ctrl-D` after `r` replaces with that control character)"
        ),
        crate::text!(
            "Works as if the Ctrl key were typed alone (`]` `Ctrl-A` on a number adds 1; `g` `Ctrl-D` scrolls half a screen)"
        ),
        skipped(Skip::ControlAfterPrefix),
        crate::text!("Only typed by mistake. Matching it gains nothing"),
    ),
    differs(
        &["jQk~"],
        crate::text!(
            "With cursors placed, a change that changes nothing at the main cursor (`~` on `!`) is not made at the other cursors (on `!` of the lines `!a` and `bc`: `jQk~` leaves `bc`)"
        ),
        crate::text!(
            "Makes the change at the other cursors all the same (the same keys make `Bc`). A cursor placed where the main cursor is moves with it"
        ),
        skipped(Skip::MainCursorChangedNothing),
        crate::text!("Decided when the cursors were made, with no recorded reason"),
    )
    .on(&[
        Row::key_in('Q', Places::NORMAL),
        Row::key_in('Q', Places::VISUAL),
    ]),
    differs(
        &["0QwQdd", "lQ0QrZ", "2lQ0Qj2lde"],
        crate::text!(
            "When the change at one cursor reaches another cursor, cursors that meet keep the one before, so the change is made again where a cursor before the main cursor met it (on the lines `  foo bar` and a space, from a of bar: `0QwQdd` deletes both lines). `r` also moves the cursor just after it (on `abcd`: `lQ0QrZ` gives `Zbcd`). The change is made at the cursors in the order they were placed (on the lines `'s'` and `\"q r\"`: `2lQ0Qj2lde` leaves `\"`), and a cursor left past the end of its line by another cursor's change stays there"
        ),
        crate::text!(
            "Cursors that meet always become one, and it does not make the change again if one of them moved with the main cursor (the same `0QwQdd` deletes one line). `r` leaves the cursor just after it (`ZZcd`). The change is made from the top cursor down (`2lQ0Qj2lde` leaves `q\"`), and a cursor left past the end of its line goes onto its last character"
        ),
        skipped(Skip::CursorsReachEachOther),
        crate::text!(
            "The order of placing is not shown on the screen, so a result that depends on it cannot be foreseen. Cursors are always on a character, like the main cursor, and cursors that meet always become one"
        ),
    )
    .on(&[
        Row::key_in('Q', Places::NORMAL),
        Row::key_in('Q', Places::VISUAL),
    ]),
    // Neovim と違う。差分テストはそのキーを作らない
    differs(
        &["q", "@a"],
        crate::text!(
            "A macro keeps the arrow keys pressed in Insert mode (recording `ixy<Left>z<Esc>` into register a and playing it on `abc` gives `xzyabc`)"
        ),
        crate::text!(
            "A macro keeps what was typed in Insert mode as text, without the arrow keys (the same `@a` gives `xzabc`). Undo steps and `\".` are cut at the move as in Neovim, and so is `.`, as in Vim (`.` of Neovim types the moves again)"
        ),
        NOT_GENERATED,
        crate::text!(
            "The editor component (an upstream library) types the text and moves the cursor, and a macro plays the typed text back in one piece. Keeping the moves would mean playing the arrow keys on zz's copy of the text"
        ),
    )
    .on(&[Row::key('q'), Row::key('@')]),
    differs(
        &["@a"],
        crate::text!(
            "A macro that plays another macro which undoes goes on after the undo (register b holds `u` and register a holds `@bx`: `@a` undoes, then `x` deletes)"
        ),
        crate::text!(
            "Stops at the undo inside the inner macro: it undoes, but the keys after it are not played (the same `@a` only undoes). A `u` in the macro you play yourself goes on as in Neovim"
        ),
        NOT_GENERATED,
        crate::text!(
            "Rarely met. To go on, zz would have to bring its copy of the undo history up to the text after every key of the outer macro. Stopping never changes the wrong place"
        ),
    )
    .on(&[Row::key('@')]),
    differs(
        &["Q"],
        crate::text!(
            "With cursors placed (Neovim 0.13), what you type in Insert mode shows at every cursor as you type, each cursor has its own registers, Visual `Q` also makes motions move every cursor, and a macro played with `@` runs at every cursor"
        ),
        crate::text!(
            "What you type in Insert mode goes to the other cursors when you leave Insert mode, as `.` would repeat it. The registers are shared, motions move only the main cursor, and `@`, `:s`, `:g` and undo change only at the main cursor"
        ),
        NOT_GENERATED,
        crate::text!(
            "The cursors other than the main one are drawn by zz, not by the editor component (an upstream library), so typing goes to the main cursor only and the others get the same change as `.` repeats it"
        ),
    )
    .on(&[
        Row::key_in('Q', Places::NORMAL),
        Row::key_in('Q', Places::VISUAL),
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
    .on(&[Row::unbound("Enter", INSERT)]),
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
    .on(&[Row::unbound(".", NORMAL)]),
    differs(
        &["ixy<Left>z<Esc>."],
        crate::text!(
            "After moving with the arrow keys, Home, End or the word moves in Insert mode, `.` types the whole insert again, the moves included (on `abc`, `ixy<Left>z<Esc>$.` gives `xzyabxzyc`)"
        ),
        crate::text!(
            "Repeats with `i` only what was typed after the last move, as Vim does (the same keys give `xzyabzc`). Undo steps and `\".` are cut at the move as in Neovim"
        ),
        NOT_GENERATED,
        crate::text!(
            "The editor component (an upstream library) moves the cursor in Insert mode, and the `.` of zz remembers the text that went in, not the keys"
        ),
    )
    .on(&[Row::unbound(".", NORMAL)]),
    differs(
        &["Ctrl-O ."],
        crate::text!(
            "In Insert mode, `Ctrl-O .` repeats the change made before this Insert session"
        ),
        crate::text!(
            "Repeats the text typed before `Ctrl-O` (zz records the typed text when `Ctrl-O` ends it, as with Esc)"
        ),
        NOT_GENERATED,
        RARELY_USED,
    )
    .on(&[Row::unbound("Ctrl-O", INSERT)]),
    differs(
        &["\"%p"],
        crate::text!(
            "`\"%` holds the name of the file as it was opened, often relative to the current folder (after `nvim notes/a.md`, `\"%p` puts `notes/a.md`)"
        ),
        crate::text!(
            "Holds the full path of the file (it changes when the file is saved under another name)"
        ),
        NOT_GENERATED,
        crate::text!("zz opens files by their full path and has no current folder for each tab"),
    )
    .on(&[Row::unbound("\"%", NORMAL_VISUAL)]),
    differs(
        &["\"#p", "\"=5*5<CR>p", "\"#dd"],
        crate::text!(
            "`\"#` holds the name of the alternate file, the one edited before in the window (E23 when there is none), and `\"=` asks for an expression and puts its value (`\"=5*5<CR>p` puts 25; `Ctrl-R =` in Insert mode too). A yank or delete into `\"#` does nothing (`\"#dd` keeps the line)"
        ),
        crate::text!(
            "There are no `\"#` and `\"=` registers. Putting from them (also with `Ctrl-R` in Insert mode) reports E354 (invalid register name) and puts nothing. A yank or delete into them reports E354 and goes on as without a register name (`\"#dd` deletes the line into the unnamed register)"
        ),
        NOT_GENERATED,
        crate::text!(
            "A zz tab holds one file, so there is no alternate file (`Ctrl-^` goes to the tab you came from), and expressions need Vim script, which zz does not have. E354 says so instead of putting another register, and a delete still keeps what it deleted"
        ),
    )
    .on(&[Row::key('"'), Row::unbound("Ctrl-R", INSERT)]),
    differs(
        &["Vj:s/a/b/", "\":p", "@:"],
        crate::text!(
            "After `:` from Visual mode, `\":` and `@:` hold the command with `'<,'>` in front (after `Vj:s/a/b/`, `@:` runs it again on the lines last selected)"
        ),
        crate::text!(
            "They hold the command without `'<,'>` (`@:` then works on the cursor line)"
        ),
        NOT_GENERATED,
        crate::text!(
            "zz applies the selected lines without writing `'<,'>` into the command line, and `'<,'>` needs the selection marks"
        ),
    )
    .on(&[Row::unbound("\":", NORMAL_VISUAL)]),
    differs(
        &["gc", "gcc"],
        crate::text!(
            "`gc` and `gcc` use the `commentstring` of the file type, which may be a block comment: each line is wrapped in `<!-- -->` in Markdown and HTML, and in `/* */` in CSS. With no `commentstring`, `gc` warns"
        ),
        crate::text!(
            "Only line comments (`//`, `#`, `--`). In Markdown, HTML, XML, CSS, JSON and plain text, `gc` tells so and does nothing"
        ),
        NOT_GENERATED,
        crate::text!(
            "Line comments cover code. Block comments can be added (wrap and unwrap each line)"
        ),
    )
    .on(&[Row::after(G, 'c')]),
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
        &["1234567890<C-a>"],
        crate::text!(
            "A count stops growing at 999999999 (on 0, `1234567890<C-a>` makes 999999999)"
        ),
        crate::text!("A count stops growing at 99999 (the same keys make 99999)"),
        NOT_GENERATED,
        crate::text!(
            "A count past 99999 is only typed by mistake. A smaller limit keeps such a count from repeating an insert or a put for a long time"
        ),
    )
    .on(&[Row::unbound("1-9", NORMAL_VISUAL)]),
    differs(
        &["u", "Ctrl-R"],
        crate::text!(
            "An empty last line brought back by undo or redo is a line: on `abc`, `]<Space>u<C-r>j` goes to line 2"
        ),
        crate::text!(
            "An empty last line brought back by undo or redo does not count as a line until the cursor goes onto it (the same keys stay on line 1). One added by an edit with Vim keys counts at once, as in Neovim"
        ),
        skipped(Skip::EmptyLastLineRewound),
        crate::text!(
            "zz keeps the text as it is saved: a final line break ends the last line, as when Neovim opens a file. The undo history keeps only the changes to the text, so an empty last line it brings back cannot be told apart from that"
        ),
    )
    .on(&[Row::key_in('u', Places::NORMAL), Row::ctrl('r')]),
    differs(
        &["u", "Ctrl-R"],
        crate::text!(
            "A change that changes nothing (`<` on a line without indent, `gu` on lowercase text, Backspace in Replace mode before anything is typed over) still makes an undo step, so `u` undoes it: the text stays and only the cursor moves. In Replace mode the step starts where such a key is typed (on f of `abc def`, `RZ<C-w><C-w>x<Esc>u` goes back to f)"
        ),
        crate::text!(
            "Only changes to the text make undo steps: `u` undoes the change before, and a step in Replace mode starts where the text first changes (the same keys go back to d, where x was typed). A change that changes nothing still drops the steps to redo, as in Neovim"
        ),
        skipped(Skip::EmptyUndoStep),
        crate::text!(
            "An undo that changes nothing looks as if it did not work. The undo history keeps only the changes to the text"
        ),
    )
    .on(&[Row::key_in('u', Places::NORMAL), Row::ctrl('r')]),
    differs(
        &["Ctrl-I"],
        crate::text!(
            "Tab is the same key as `Ctrl-I`: in Normal mode it goes forward in the jump list"
        ),
        crate::text!("Only `Ctrl-I` goes forward. Tab in Normal mode does nothing"),
        NOT_GENERATED,
        crate::text!(
            "zz tells Tab and `Ctrl-I` apart, as other apps do. Tab in Normal mode stays free, so pressing it by habit does not move the cursor"
        ),
    )
    .on(&[Row::ctrl('i')]),
    differs(
        &["qa", "gs", "@a"],
        crate::text!("`gs` sleeps for the count in seconds, in a macro too"),
        crate::text!(
            "`gs` jumps to a place on the screen. A macro keeps the typed keys, so when played it may jump to another place: the labels depend on the screen and the cursor at that time"
        ),
        NOT_GENERATED,
        crate::text!(
            "The labels are given to the places you see, so that a key or two pick a place. To jump to the same text every time, use `/` in the macro"
        ),
    )
    .on(&[Row::after(G, 's')]),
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
        &["Ctrl-O", "Ctrl-I"],
        crate::text!(
            "The jump list also keeps places in other files: `Ctrl-O` goes back into the file you were in before"
        ),
        crate::text!(
            "Each tab has its own jump list: `Ctrl-O` and `Ctrl-I` go only through places in the file of this tab and never switch tabs"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "A zz tab holds one file, and each tab keeps its own Vim state. Going back across tabs needs a jump list shared by the tabs (`gt` and `Ctrl-^` switch tabs)"
        ),
    )
    .on(&[Row::ctrl('o'), Row::ctrl('i')]),
    differs(
        &["''", "Ctrl-O"],
        crate::text!(
            "Right after a file is opened, `''` and the jump list hold the start of line 1, so before any jump `''` and `Ctrl-O` go there"
        ),
        crate::text!(
            "Both start empty: before the first jump, `''` says the mark is not set and `Ctrl-O` does nothing"
        ),
        OUT_OF_SCOPE,
        crate::text!("Rarely needed: `gg` goes to the top of the file"),
    )
    .on(&[Row::key('\''), Row::ctrl('o')]),
    differs(
        &["o", "O"],
        crate::text!(
            "`o` and `O` open a line with the indent only, also on a Markdown list item (formatoptions has no o): `ob` on `- a` makes the new line `b`"
        ),
        crate::text!(
            "In Markdown, `o` on a list item opens the next item as Enter at the end of the line does (`ob` on `1. a` makes `2. b`), and `O` opens an item with the same marker and number above (the numbers below stay). `3o` opens three items. On an item with nothing after the marker, they open a line with the indent only. Turned off with `vim.open_list_items = false`"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "In a Markdown list, the next item is what you open a line for. It follows the same rules as Enter in Insert mode, so `o` and Enter give the same marker"
        ),
    )
    .on(&[Row::key_in('o', Places::NORMAL), Row::key_in('O', Places::NORMAL)]),
    // カーソルを動かすキー（`j` `k` `G` など）はどれも 3 行を残してスクロールするが、行き先は Neovim と同じなので、
    // 文の例に出すだけでキーの欄には載せず、行も指さない（載せたキーの行は指す決まり）。行き先が変わる `H` `L` と、
    // 表示の位置を決めるキーだけを指す（`M` の行き先は真ん中の行のままで、Neovim と同じ）
    differs(
        &["H", "L", "zt", "zb", "Ctrl-E", "Ctrl-Y"],
        crate::text!(
            "`scrolloff` is 0 by default, so the cursor can be on the top or bottom row: `j` on the bottom row scrolls one line and the cursor stays there, and `G` puts the last line on the bottom row. `H` and `L` go to the top and bottom rows, `zt` puts the cursor line at the very top of the screen and `zb` at the very bottom, and with `Ctrl-E` and `Ctrl-Y` the cursor can reach the edge rows"
        ),
        crate::text!(
            "Keeps 3 lines above and below the cursor, as with `scrolloff=3`: moving the cursor scrolls to show 3 lines past it, and at the end of the text `G` shows 3 empty rows below the last line (Neovim does not scroll past the last line). `H` and `L` go to the 4th line from the top and bottom (to the first or last line of the text when it is in view), `zt` shows 3 lines above the cursor line and `zb` 3 below, and with `Ctrl-E` and `Ctrl-Y` the cursor stays 3 lines inside the edges"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "You see the lines before and after the cursor as you move, also at the end of the text"
        ),
    )
    .on(&[
        Row::key('H'),
        Row::key('L'),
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
            "`*` and `#` find only matches with word boundaries on both sides. `iskeyword` (by default `@,48-57,_,192-255`) makes Latin-1 letters such as é word characters, so `*` on caf skips the caf inside café. Japanese counts a run of one kind of character (kanji, hiragana, katakana) as one word, so `*` on 日本 skips the 日本 inside 日本語"
        ),
        crate::text!(
            "Only ASCII word characters count for boundaries, and there is no `iskeyword`. `*` on caf also stops in café, and a word with other characters is found even inside a longer one (`*` on café also stops in cafés, and `*` on 日本 in 日本語)"
        ),
        skipped(Skip::WideWordStar),
        crate::text!(
            "Japanese has no clear word breaks, so searching inside longer words reaches what you look for. Taking only ASCII word characters for boundaries also finds an English word right before Japanese (zz in zzは), and makes letters such as é end a word"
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
    differs(
        &["gt", "gT"],
        crate::text!(
            "In Visual mode, `gt` and `gT` end Visual mode when they go to another tab page. When the tab page stays the same (only one tab page, `1gt` on the first one, a count past the last one), Visual mode goes on"
        ),
        crate::text!(
            "Visual mode ends whenever `gt` or `gT` is typed in it, even when the tab stays the same. When the tab changes, it is the same as in Neovim (Normal mode when you come back, and `gv` selects the same text again)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "The Vim keys of zz do not know how many tabs there are or which one is shown, so they cannot tell whether the tab will change"
        ),
    )
    .on(&[Row::after(G, 't'), Row::after(G, 'T')]),
    // `j` `G` の行き先は Neovim と同じ（`text.rs` の `last_line`）。違うのは、描いた行と、Insert・置換モードで
    // その行を押したとき（Shell の `selection.rs` が置き直さない。UI テスト `a_click_after_the_final_newline_*`）
    differs(
        &["j", "G"],
        crate::text!(
            "A final line break ends the last line, and nothing is drawn after it: a file with the lines `a` and `b` and a final line break shows lines 1 and 2 only. A click below line 2 puts the cursor on line 2 in any mode"
        ),
        crate::text!(
            "The editor component also draws an empty row numbered 3 after the final line break. `j` and `G` stop on line 2 as in Neovim, and clicking that row in Normal or Visual mode puts the cursor at the start of line 2. In Insert and Replace mode, clicking that row puts the cursor on it, and what you type goes after the final line break (typing `c` there makes the lines `a`, `b` and `c`, with no final line break)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "The editor component (an upstream library) draws that row, and zz does not change upstream libraries. In Insert and Replace mode the row may be one you have just added with Enter, so a click puts the cursor where you click"
        ),
    )
    .on(&[Row::key('j'), Row::key('G')]),
    // `:g` の中の `:norm` は Shell が打つので、差分テスト（Core だけを動かす）の外
    differs(
        &[":g/c/norm @q", ":g/c/norm .", "''"],
        crate::text!(
            "`:g/pattern/norm` settles the mark `''` right after the first command on the first line: if the cursor is still where `:g` put it, `''` goes back to the one before. When that command is `@q` or `.`, it ends before the keys are played back, so the cursor has not moved yet (on the lines `a`, `b`, `c` with `k` in register q, `3G:g/c/norm @q` and then `''` goes to line 1)"
        ),
        crate::text!(
            "Settles `''` after the keys are played back, as if they had been typed (the same keys and `''` go to line 3, where `:g` started, as `:g/c/norm k` does in both)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "Rarely used. zz plays a macro or `.` back within the key that starts it, so there is no moment before the playback to compare with"
        ),
    )
    .on(&[Row::Ex("g"), Row::Ex("v"), Row::key('\'')]),
    // 保存の道は Shell なので、差分テストの外
    differs(
        &[":w", ":wa", ":wq"],
        crate::text!(
            "When the file was changed elsewhere (by another app) after it was read, `:w` and `:wa` warn that it has changed and ask whether to write anyway (y/n). `:wq` always writes, so it asks even when there are no changes to save"
        ),
        crate::text!(
            "Does not ask: `:w` stops without writing (`:wq` also keeps the tab open) and shows a message that names `:w!` (overwrite) and `:e!` (reload). `:wa` saves the other files and names the ones it skipped (`:wa!` overwrites them). `:wq` with no changes closes the tab without writing, as `:x` and `ZZ` do in both"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "A question in the middle of typing keys stops them. Nothing is lost by stopping: the other change stays on disk and yours in the tab until you choose with `:w!` or `:e!`"
        ),
    )
    .on(&[Row::Ex("w"), Row::Ex("wa"), Row::Ex("wq"), Row::Ex("x")]),
    // 閉じるのは Shell なので、差分テストの外
    differs(
        &[":q!", "ZQ", ":qa!"],
        crate::text!(
            "Closes without asking and without writing, discarding the changes (`:qa!`: of every buffer)"
        ),
        crate::text!(
            "Closes the tab without asking and without writing, but does not close a pinned tab (`:qa!` closes every tab that is not pinned)"
        ),
        OUT_OF_SCOPE,
        crate::text!("A pinned tab stays until you unpin it, as with `:q` and `:qa`"),
    )
    .on(&[Row::Ex("q"), Row::Ex("qa"), Row::after(Lead::Z, 'Q')]),
    differs(
        &[":close!", ":bd!", ":tabc!"],
        crate::text!(
            "`:bd!` deletes the buffer and discards its changes. `:close!` and `:tabc!` close the window or tab page and keep the changed buffer hidden"
        ),
        crate::text!("The same as `:q`: asks before closing a tab that has unsaved changes"),
        OUT_OF_SCOPE,
        crate::text!(
            "zz has no hidden buffers, so closing the tab loses the changes. Only `:q!` and `:qa!` discard without asking"
        ),
    )
    .on(&[Row::Ex("q")]),
    // ほかで書き換えられたファイルに気づく時と、気づいたあと（付帯情報の `DocumentEvent::Returned`）
    differs(
        &[":e!"],
        crate::text!(
            "With `autoread` on (the default), a file changed outside is noticed when Neovim gets the focus back (for every buffer), when you enter its buffer and on `:checktime`. A buffer without changes is read again quietly, keeping the cursor line and column. A buffer with changes gets the W12 warning, which asks whether to load the file"
        ),
        crate::text!(
            "Checks the selected tab when the window gets the focus back or the command palette (also the `:` line) closes, and any other tab when you select it. A tab without unsaved changes is read again, keeping the cursor line and column, and the status bar says so. A tab with unsaved changes is not read: the status bar shows the notice of a blocked save, once for each change. There is no `:checktime` (`:e!` reads the file again)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "Tabs you are not looking at are checked when you look at them, so coming back to the window does not read every open file. A notice does not stop your typing as a question does"
        ),
    )
    .on(&[Row::Ex("e!")]),
    differs(
        &[":e!"],
        crate::text!(
            "When the file was deleted outside, says E211 (the file is no longer available) and keeps the buffer"
        ),
        crate::text!(
            "Says nothing and keeps the tab as it is (saving creates the file again. `:x` and `ZZ` with no changes close the tab without creating it, and say so)"
        ),
        OUT_OF_SCOPE,
        crate::text!(
            "Files often disappear for a moment, as when you switch branches, and the tab still has everything"
        ),
    )
    .on(&[Row::Ex("e!")]),
    // 入れるつもり
    note(
        &["vi\"i\"", "va\"a\""],
        crate::text!(
            "In Visual mode, a quote object again grows the selection: `vi\"` then `i\"` takes the quotes too, and `va\"` then `a\"` adds the next string (on a of `\"ab\" \"cd\"`, `va\"a\"` selects both strings)"
        ),
        Stance::Planned,
        crate::text!(
            "Now `i\"` again keeps the selection, and `a\"` again moves to the next string. zz pairs quotes in its own way (see the `ci\"` row), so growing needs rules of its own"
        ),
    ),
    note(
        &["dgs", "."],
        crate::text!(
            "No built-in way to jump to a place on the screen with a couple of keys. Plugins that add one also work after an operator (`d` and the jump deletes up to the place)"
        ),
        Stance::Planned,
        crate::text!(
            "`gs` works in Normal and Visual mode only (after an operator, it drops the operator). After an operator, `.` must find the same place again although the labels may have changed"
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
        &["^ Ctrl-D"],
        crate::text!(
            "In Insert mode, `^ Ctrl-D` deletes all the indent of the line and gives it back on the next line (for a label in code)"
        ),
        Stance::OnRequest,
        crate::text!("Rarely typed. `0 Ctrl-D` deletes all the indent"),
    ),
    note(
        &["R Ctrl-O"],
        crate::text!(
            "In Replace mode (`R`), `Ctrl-O` runs one Normal command and comes back to Replace mode"
        ),
        Stance::OnRequest,
        crate::text!(
            "Rarely typed. Replace mode records `.` key by key, so coming back to it needs its own work (Insert mode has `Ctrl-O`)"
        ),
    ),
    note(
        &["Ctrl-N", "Ctrl-P"],
        crate::text!(
            "In Insert mode, `Ctrl-N` and `Ctrl-P` complete the word being typed from the words in the open files, with a list of candidates to choose from"
        ),
        Stance::OnRequest,
        crate::text!(
            "Whether to add it needs discussion: the list of candidates needs a design of its own on the screen"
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
        &["Ctrl-W"],
        crate::text!(
            "In Normal mode, `Ctrl-W` and a key split the window, and move between and resize the split windows (`Ctrl-W s`, `Ctrl-W v`, `Ctrl-W w`)"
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
            "Your own keys and scripts would let you shape zz, but the key guide and this ledger could no longer say what a key does, which touches the design of all of zz. zz stays a light editor"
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
        &["gh"],
        crate::text!(
            "Select mode (`gh`): typing replaces the selection, as in other editors"
        ),
        Stance::OnRequest,
        crate::text!(
            "A new mode touches how modes are kept, how the first typed character goes in, Japanese input, `.` and the table view (about 600 to 1000 lines). Rarely used"
        ),
    ),
    note(
        &["Ctrl-K"],
        crate::text!(
            "In Insert mode, `Ctrl-K` and two characters type a special character (a digraph: `Ctrl-K` `e:` types ë, `Ctrl-K` `Co` types ©; over 1,300 pairs)"
        ),
        Stance::Rejected,
        crate::text!(
            "The input method and the keyboard settings of the OS already type such characters. A table of over 1,300 pairs is not worth learning"
        ),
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
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 保存して閉じる・閉じる Ex コマンドは、どれも Neovim と違う所を書いた項目に指されている（台帳で「一部違う」と
    /// 出る。`:x` が `:wq` の別名から自分の行になったとき、指す項目から外れたことがある）
    #[test]
    fn saving_and_closing_commands_are_pointed_at_by_their_notes() {
        for name in ["w", "wa", "wq", "x", "q", "qa"] {
            assert!(
                NOTES.iter().any(|note| note.rows.contains(&Row::Ex(name))),
                ":{name}"
            );
        }
    }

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
                    || UNBOUND_KEYS.iter().any(|key| row.is_unbound_key(key))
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
        for key in UNBOUND_KEYS {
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
