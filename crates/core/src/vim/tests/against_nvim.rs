//! Neovim と比べる差分テスト（たくさん比べるのは手で動かす）
//!
//! zz の Vim は **Neovim を基準にする**（Vim ではない）。同じテキスト・カーソルに同じキーを送り、
//! `nvim --clean --headless` と [`Harness`] のテキストとカーソルを比べる。キーは `feedkeys(…, "tx")` で
//! 打ったキーとして渡す（`:normal` は失敗したキーのあとを捨てるので、打ったときと違う）。食い違いは、
//! コマンド・行・語を減らして短くしてから並べる。
//!
//! ```sh
//! cargo test -p zz-core against_nvim -- --ignored --nocapture
//! ZZ_VIM_CASES=5000 ZZ_VIM_SEED=7 cargo test -p zz-core against_nvim -- --ignored --nocapture
//! # 筋を狙って流す（筋の名前は `FOCUS`）
//! ZZ_VIM_FOCUS=comment cargo test -p zz-core against_nvim -- --ignored --nocapture
//! # 1 つだけ比べる（カーソルは `|`、行は `\n` で区切る）
//! ZZ_VIM_TEXT='foo\nb|ar' ZZ_VIM_KEYS='dk' cargo test -p zz-core against_nvim -- --ignored --nocapture
//! ```
//!
//! 比べる Neovim は `ZZ_NVIM_BIN`（なければ `PATH` の `nvim`）。期待値は Neovim 0.13.0 で確かめた。Neovim でない・
//! 0.13 より古ければ動かさない（0.12 とは元に戻したあとのカーソルなどが違う）。Nix の devShell では `ZZ_NVIM_BIN` に
//! 公式の配布物の 0.13.0 を入れてある（`flake.nix`）。
//!
//! ふだんの `cargo test` でも、Neovim があれば種を決めた少しの例（[`a_sample_of_random_cases_matches_nvim`]）と
//! 決めた例（[`percent_is_compared_with_the_builtin_percent`]）を比べる（CI の Linux は devShell で動かすので
//! 比べる。macOS の CI は Neovim がないので比べない）。違ってよいと決めていない違いがあれば落ちる。
//!
//! zz の Vim は、Vim と既定が違うものも Neovim の既定に合わせている（`Y` は `y$`、`nostartofline`、
//! `formatoptions` の `j`、`smarttab`、`&` は `:&&`、`nrformats` に `octal` がない）。zz の設定で決まるもの
//! （字下げの幅など。Neovim と既定が同じものも、はっきりさせるために書く）は [`ZZ_DEFAULTS`] で Neovim の側を
//! 合わせる。filetype は決めない（中身や名前で決まると `comments` などが変わる。zz は言語で Vim の動きを変えない。
//! ただ 1 つの例外の Markdown のリスト（[`Settings::lists`](crate::vim::Settings::lists) と `o` `O` の [`Settings::open_lists`](crate::vim::Settings::open_lists)）は
//! Neovim にない動きなので、比べるときは既定の「続けない」）。
//!
//! Neovim が `--clean` でも読み込むプラグイン matchit は読み込まない（`g:loaded_matchit`）。zz の `%` は
//! Neovim に組み込みの `%`（`:help %` `:help N%`）に合わせる。zz はプラグインを対象にせず、matchit が足す
//! 語の組（`if` と `endif` など）は filetype で決まるので、zz にはない。matchit を読み込むと、オペレータの
//! あとの `%` を文字単位の Visual で当て（`d3%` `d50%` が行単位にならずに何もしない・文字に当たる、行を
//! またぐ `d%` も行単位にならない）、括弧のない行の `d%` `>%` がカーソルの文字・行に当たる。
//!
//! 違ってよいと決めたもの・まだ決めていないものは、作るキーに入れない:
//! - Insert モードの Enter: エディタコンポーネントに任せていて、カーソルの後ろの空白を残す
//!   （Neovim は 'autoindent' のとき消す）
//! - 前置き・1 文字を待つキー・オペレータのあとの Ctrl のキー（`g<C-d>` `f<C-r>` `d<C-r>`）: zz はそれだけを
//!   打ったのと同じに効く（Neovim は何もしない）
//! - 最後の行が空のテキスト: zz は改行で終わるテキストの後ろの空の行を、カーソルが乗るか Vim の編集で足すまで
//!   行として数えないが、ここでは Neovim に 1 行として渡すので、比べても意味がない（作る例の最後の空の行は外す）。
//!   編集で空の最後の行ができたら（空にした・`]<Space>` で足したなど）、zz も行として数えるので比べる
//!   （`ZZ_VIM_EOL=1` のときは、どちらも改行で終わるファイルなので比べる）
//! - Neovim だけの既定のキーの割り当て（`gr*` `[d` など。Visual の `*` `#` は zz にもある）。zz に入れた Visual Line の
//!   `@` は、決めた中身のマクロ（[`MACROS`]）で作る。`]<Space>` `[<Space>` も作る（[`blank_lines_command`]）
//! - 置いたカーソルのキー（`Q` `gQ` `Ctrl-L` `]C` `[C` `zq`。Neovim 0.13 から）: ふだんの作り手は、例の
//!   [`PLACED_CURSORS_PERCENT`] を置いたカーソルの例（[`placed_cursors_case`]）に替える。重点モード
//!   `ZZ_VIM_FOCUS=placed-cursors` は、全部をその例にする。置いたカーソルの例は、Neovim にキーを打ったように渡す
//!   （[`Input::Typed`]）。わざと Neovim と違えている所は、作らないことで外す（理由は設計文書の「置いたカーソル」）:
//!   - `zq` で Neovim は主のカーソルを一致の頭へ動かし、zz は動かさない（利用者の判断）。`zq` の前に `*N` を打ち、
//!     主のカーソルを一致の頭に置いてから作る
//!   - Visual の `Q` のあと、Neovim は移動も置いたカーソルで繰り返す（follow mode）。zz は主のカーソルだけ動かす。
//!     Visual の `Q` は置くキーの最後にだけ作る
//!   - 1 行だけのバッファの Visual の `Q` で、Neovim は列 0 に置き、主のカーソルも列 0 へ動かす（2 行以上では主の
//!     カーソルの列に置くので、Neovim の中で一貫しない癖）。zz は主のカーソルの列に置く。2〜5 行で作り、Visual の
//!     `Q` より前には行を消すキーを作らない
//!   - Neovim のレジスタはカーソルごと、zz は 1 組。`p` `P` と Insert の `Ctrl-R` は作らない
//!   - 変更が失敗したカーソルを zz は消す（Neovim は残す）。空の行を作らず、空の行で失敗する変更（`x` など）が
//!     失敗しないようにする
//!   - `>>` `<<` のあとの置いたカーソルの列が違う。作らない
//!   - マクロ・`:s`・`:g`・`:normal`・Insert の `Ctrl-O`・Insert の中の移動を、zz は主のカーソルでだけ動かす。作らない
//!   - zz に入れていない Neovim のキー（`zq` のあとの `n` `N` `gn` `*` `#` のほかの移動・Visual の `zq`・`q=`・
//!     `g Ctrl-A`）と、置いたカーソルがないときの `]C` `[C`（Neovim は前の組へ跳ぶ）、オペレータのあとの `]C` `[C`
//!     は作らない（置いたカーソルがないときの `]C` `[C` は、`Ctrl-L` や `2Q` のあとにできることがある）
//!
//!   作り方では外せない違いは、打ったあとで見分けて比べない（[`CursorRepeats`]。どう違うかは [`Skip`] の変種の doc）:
//!   - 主のカーソルが何も変えない変更（記号の上の `~`、変更で空にした行の `D`）: Neovim はほかのカーソルで繰り返さず、
//!     zz は繰り返す。主のカーソルと同じ所にあるカーソルも、zz は主のカーソルに合わせて動かす（Neovim は動かさない）
//!     ので、あとのキーの結果も変わる（[`Skip::MainCursorChangedNothing`]）
//!   - あるカーソルの変更がほかのカーソルに届くとき（[`Skip::CursorsReachEachOther`]）。次の 3 つの違いは、どれも
//!     カーソルの変更がほかのカーソルの字・行・すぐ後ろの字に届くか、2 つの変更が重なるときにだけ出る。どの違いが
//!     結果を変えたかは、Neovim の繰り返す順とまとめ方を写さないと分からないので、届いたことで見分ける:
//!     - 変更で同じ位置に寄ったカーソル: zz は 1 つにまとめ、その中に主のカーソルと一緒に動くカーソル（変更を始めた
//!       ときに主のカーソルの所にあったもの）があれば、まとめたカーソルでは繰り返さない。Neovim は前にあった方を
//!       残すので、主のカーソルより前にあったカーソルが寄ると繰り返し、後ろにあったカーソルが寄ると繰り返さない
//!       （`"  foo b|ar\n "` に `0QwQdd` で Neovim は 2 行消し、`"  abc def|g\nxyz"` に `Qhh1Qdd` では 1 行消す。行の
//!       字を置き換える `g~~` でも、置き換えた中のカーソルが寄るので同じ）。Neovim は `r` も消してから入れる編集として
//!       当てるので、すぐ後ろの字のカーソルも寄る（`"|abcd"` に `lQ0QrZ` で Neovim は `Zbcd`、zz は `ZZcd`）。置いた
//!       時点で主のカーソルと重なるカーソルを、Neovim は同じ行のほかのカーソルの変更のあとで繰り返すことがある
//!       （`"en|d."` に `eQbQg~~` で 3 回反転）
//!     - 繰り返しで行が縮んだとき、zz は置いたカーソルも Normal モードで置ける位置（字の上）に寄せる。Neovim は行末より
//!       後ろに残すので、zz で主のカーソルと重なって 1 つにまとまったカーソルが、Neovim では次の変更でも繰り返す
//!       （`"\"q |r\"\nfoo bar"` に `jQ*NzqgnD.`）
//!     - 繰り返す順: Neovim は置いた順、zz は上から。あるカーソルの変更が別のカーソルの字まで届くと、結果が変わる
//!       （`"|'s'\n\"q r\""` に `2lQ0Qj2lde` で Neovim は `"`、`Q2lQjde` では zz と同じく `q"`）
//!
//!   短くするとき（[`shrink`]）は、この作り方の決まりを守らない（空の行ができるなど）。食い違いの例を読むときは、
//!   上の違いに当たっていないかを先に見る。Normal モードの Alt-クリックはキーでないので作らない。
//! - Visual の引用符のテキストオブジェクト（`vi"` など）: 選択が 1 文字より広いときの広げ方を写していない
//!   （まだ入れていない）
//! - `gs`: Neovim は回数の秒だけ待つキー。zz はラベルジャンプ（跳ぶ先は画面に見えている所で決まるので、比べても
//!   意味がない。確かめるのは `vim/tests/label_jump.rs`）
//! - `]c` `[c`: Neovim は差分モードの外では動かない（カーソルも、`d]c` のテキストも変わらない）。zz はどのタブでも、
//!   行番号の横の変更箇所の印の間を動く（印は Shell が渡す。Harness は持たないので、ここで作っても両方とも動かず、
//!   比べても意味がない）。行き先のきまりは差分モードの Neovim と同じで、確かめるのは `vim/tests/extra.rs` の
//!   `bracket_c_jumps_between_changes_like_neovim_diff_mode`
//!
//! 違ってよいと決めたもので、キーを作るときに避けられないものは、zz で動かして見つけたらその例を比べない
//! （打つ前に見分けるのは [`known_difference`]、打ったあとで決まるものは [`run_zz_noting`]）。見分けは
//! [`Skip`] の変種 1 つずつで、変種の doc に Neovim とどう違うかを書く。
//! [`against_nvim`] は終わりに、変種ごとに比べなかった件数を出す。
//!
//! 置換モードは、打つ文字・Backspace・Enter・Tab・`Ctrl-W`・`Ctrl-U` と回数を作る（`jk` は zz の設定なので作らない）。
//! テキストオブジェクトには、オペレータのあとでも Visual でも、ときどき回数を付ける（`2daw` `v3ip`）。
//!
//! レジスタは、オペレータ・`x` `X` `D` `Y` `p` `P`・選択に当てる Visual の操作（`p` のほか）の前に
//! `"a` `"b` `"A` `"0` `"1` `"2` `"-` `"_` を付ける。`"+` は OS のクリップボードなので比べない。オペレータのあとには、
//! ときどき `v` `V` `Ctrl-V`（範囲の形を決める）も付ける。Insert モードでは `Ctrl-R` で `"` `a` `0` `1` `-` の
//! レジスタも入れ、`Ctrl-T` `Ctrl-D` `0 Ctrl-D` で字下げをずらす。
//!
//! 作らないキーで、違ってよいと決めたもの: Tab を含む入力の `.`（Neovim はキーを打ち直すので列で空白の数が
//! 変わる。zz は入れた文字列を繰り返す）。1 文字を読むキー（`f` `t` `F` `T` `r`）の直後の、回数のない
//! `]<Space>` `[<Space>`（Neovim はそれが失敗すると、直後のキーをマッピングとして読まないので何もしない。
//! `]<Space>` が Neovim ではマッピングなのは Neovim の作りで、zz は空の行を足す。回数を付けて作る）。
//! Insert モードの `Ctrl-O` のあとの `.`（Neovim は今の入力より前の変更を繰り返す。zz は `Ctrl-O` で終えた今の入力を
//! 繰り返す）。`Ctrl-O` は、入力を始めて打ち、コマンドを 1 つ打って戻り、また打って抜ける形で作る（[`one_command`]）。
//!
//! 保ちたい列（Neovim の `curswant`）は、Neovim と同じく見た目の列で数える（全角は 2、タブは `tabstop`）。
//! `ZZ_VIM_WIDE=0` で全角の文字を使わない例だけを作る。`ZZ_VIM_EOL=1` なら、改行で終わるファイルとして比べる。
//! `ZZ_VIM_FOCUS=<筋>` なら、その筋に当たる形だけを作る（[`FOCUS`]。まだ直していない違いの別の形を探すとき。
//! 整形だけを比べるのは `ZZ_VIM_FOCUS=format`）。`ZZ_VIM_TYPED=1` なら、Neovim にキーを打ったように渡す
//! （置いたカーソルの例を `ZZ_VIM_TEXT` `ZZ_VIM_KEYS` で 1 つずつ比べるとき。[`typed_input`]）。
//!
//! コメントの付け外し（`gc` `gcc`、Visual の `gc`、オペレータのあとの `gc`）は、行のコメントの記号を `//` として
//! 比べる（Neovim の `commentstring` は `// %s`。filetype は決めないので [`ZZ_DEFAULTS`] で）。行の頭には
//! ときどき `//` を付ける。
//!
//! 元に戻す・やり直す（`u` `Ctrl-R`。回数も）は、1 つ目のコマンドより後ろに差し込む（[`history_command`]）。Harness は
//! Shell と同じ履歴と段のまとまり（`EditHistory`・`UndoGroups`）で戻すので、段は Neovim と同じ（Normal モードの
//! コマンド 1 つで 1 段、Insert モードに入ってから抜けるまでで 1 段、`Ctrl-O` と、打った `Ctrl-W` `Ctrl-U` の前で切れる。
//! マクロ・`.`・`:g` は 1 段）。
//! 戻したあとのカーソルと保ちたい列も、最後のテキストとカーソルで比べる（途中のずれは後ろのキーで表に出る）。
//! テキストを変えない変更のあと（Neovim だけが段を作る。[`UndoSteps`]）と、改行で終わるテキストに戻ったとき（Neovim は
//! 後ろの空の行を行に数える）は比べない（違ってよいと決めたもの）。
//!
//! 飛ぶ移動のあとで、前の位置へ戻る `''`（バッククォート 2 つも）とジャンプリストをたどる `Ctrl-O` `Ctrl-I`（回数も）を打つ形も
//! 作る（[`jump_command`]）。Neovim はファイルを開いた所（1 行目の最初の空白でない文字）を `''` とジャンプリストに
//! 覚えているので、ジャンプリストは `clearjumps` で空にし、zz の `''` はそこにしてから始める（違ってよいと決めたもの）。
//! 行を足す・消す・動かす編集の前から覚えていた位置（印・`''`・ジャンプリスト）を使うと比べない（Neovim は
//! 行に合わせて動かす。[`MovedMarks`]）。

use std::ops::{Range, RangeInclusive};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use super::Harness;
use crate::key::{Key, KeyInput, Modifier};
use crate::text::history::EmptyLastLine;
use crate::text::{EmptiedNewline, StringText};
use crate::vim::effect::CommandLineKind;
use crate::vim::keymap::{Lead, Place, VimKey};
use crate::vim::state::{
    CharCommand, Continuation, LastChange, Mark, Mode, OnLeave, Operator, Register, RegisterInsert,
    RegisterKind, RegisterName, Registers, ReplayStep, Scope, Visual, VisualKind,
};
use crate::vim::text::{DisplayColumn, VimText};
use crate::vim::{CursorsEvent, PlacedCursors, Settings, StepCut};

/// 差分テストが「比べない」と決める見分け（1 つにつき変種 1 つ）。変種の doc に、Neovim とどう違うかを書く
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Skip {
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
    /// を当てる。zz は次の文字列を、Neovim は前の文字列の閉じ側から次の引用符までを選ぶ（選択が 1 文字より広い
    /// Visual で重ねるときは、どちらも行頭から組むので同じ）
    QuoteBetweenStrings,
    /// 選択が 1 文字より広い Visual で、選択の後ろの端が ASCII でない文字で、そのすぐ後ろが引用符のときに、引用符の
    /// テキストオブジェクトを重ねる（`"あい"` の中身を選んで `i"`）。選択が引用符の中身かを、Neovim はバイトで
    /// 確かめるので中身と見ず、zz は文字で確かめて中身と見る
    WideQuoteInside,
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
    /// 多くでやり直せる段を捨てる）。Visual モードの `@`（選んだ行ごとにマクロを動かす）で、`r` `~` が変える文字が
    /// なくて失敗した行のある段を戻す・やり直すときも、同じ根の違いとして比べない: Neovim はその行も段に数えて
    /// カーソルを置き、zz は実際に変わった行に置く（テキストは同じ）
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
    /// すべての変種（終わりに、変種ごとに比べなかった件数を出す）
    const ALL: &[Self] = &[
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
        Self::WideQuoteInside,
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

/// 乱数（xorshift64*）。依存を増やさず、種で同じ例を作り直せる
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n).unwrap();
        usize::try_from(self.next() % n).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// 1 つの例。カーソルは行（0 始まり）と行頭からのバイト数。キーはコマンドごと（短くするときの単位）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Case {
    lines: Vec<String>,
    cursor: (usize, usize),
    commands: Vec<String>,
    input: Input,
}

/// Neovim へのキーの渡し方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    /// `feedkeys(…, "tx")`（ふだんの例）
    Fed,
    /// 打ったように `nvim_input` で（置いたカーソルの例。[`typed_input`]）
    Typed,
}

impl Input {
    /// 1 つずつ比べる例（`ZZ_VIM_TEXT` `ZZ_VIM_KEYS` と、コードに書いた例）の渡し方: 置いたカーソルの重点モードか
    /// `ZZ_VIM_TYPED=1` なら打ったように
    fn from_env() -> Self {
        if typed_input() {
            Self::Typed
        } else {
            Self::Fed
        }
    }
}

impl Case {
    /// カーソルを `|` で書き込んだテキスト（行は `\n` で区切る）と、1 つのコマンドの例
    fn from_marked(marked: &str, keys: &str) -> Self {
        let offset = marked.find('|').unwrap_or(0);
        let text = marked.replacen('|', "", 1);
        let before = &text[..offset];
        let line = before.matches('\n').count();
        let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1);
        Self {
            lines: text.split('\n').map(str::to_string).collect(),
            cursor: (line, column),
            commands: vec![keys.to_string()],
            input: Input::from_env(),
        }
    }

    fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn offset(&self) -> usize {
        let (line, column) = self.cursor;
        self.lines[..line]
            .iter()
            .map(|line| line.len() + 1)
            .sum::<usize>()
            + column
    }

    fn marked(&self) -> String {
        let mut text = self.text();
        text.insert(self.offset(), '|');
        text
    }
}

/// テキストと、カーソル（行と、行頭からのバイト数）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outcome {
    text: String,
    cursor: (usize, usize),
}

impl Outcome {
    fn marked(&self) -> String {
        let (line, column) = self.cursor;
        let mut lines: Vec<String> = self.text.split('\n').map(str::to_string).collect();
        if let Some(text) = lines.get_mut(line)
            && text.is_char_boundary(column.min(text.len()))
        {
            text.insert(column.min(text.len()), '|');
        }
        lines.join("\n")
    }
}

const WORDS: &[&str] = &[
    "foo",
    "bar",
    "a",
    "x1",
    "-7",
    "009",
    "0x1f",
    "foo.bar",
    "(b c)",
    "{d}",
    "[e]",
    "\"q r\"",
    "'s'",
    "<i>t</i>",
    ",",
    "-",
    "日本語",
    "テスト。",
    "ｆｏｏ",
    "!?",
    // 文の終わり（`.` `!` `?` のあとに閉じの記号が続いてもよい）
    "end.",
    "ok!)",
    "why?'",
    "x.]",
];
const INDENTS: &[&str] = &["", "", "", "  ", "    "];
const FIND_TARGETS: &[&str] = &["o", "a", "b", ".", "(", ")", "{", "}", "語", "\"", " "];
const MOTIONS: &[&str] = &[
    "h", "l", "j", "k", "w", "W", "b", "B", "e", "E", "0", "^", "$", "G", "gg", "ge", "gE", "%",
    "{", "}", "+", "-", "_", "g_", "(", ")", "[(", "[{", "])", "]}", "g0", "g^", "g$", "gM",
];
/// 検索のパターン（Vim の正規表現と Rust の `regex` で意味が同じものだけ。zz の検索は `regex` の書き方）
const SEARCH_PATTERNS: &[&str] = &["o", "foo", "b", "a", "x1", "bar", "語"];
/// 検索のオフセット（区切りの後ろ。空ならオフセットなし）
const SEARCH_OFFSETS: &[&str] = &[
    "", "", "", "", "e", "e+1", "e-1", "s-1", "b+2", "+1", "-", "s+3",
];
/// 直前の検索の一致を使うキー。`gn` `gN` は Visual モードに入るので、Normal モードへ戻る（見つからなくても同じ
/// ように続く。Visual モードの `gn` `gN` は `visual_command`）
const MATCH_KEYS: &[&str] = &[
    "gn<Esc>", "gN<Esc>", "dgn", "dgN", "cgn<Esc>", "2gn<Esc>", "//e<CR>",
];
/// 直前の選択の `'<` `'>`。選んですぐ使う（あいだに編集すると、Neovim はマークを動かす）。Normal モードで打つ Ex
/// コマンドの範囲にも使う
const VISUAL_MARK_KEYS: &[&str] = &[
    "vj<Esc>`<",
    "Vk<Esc>`>",
    "<C-v>jl<Esc>d`<",
    "v$<Esc>y'>",
    "Vj<Esc>:'<,'>d<CR>",
];
const EX_COMMANDS: &[&str] = &[
    ":s/o/Z/",
    ":s/o/Z/g",
    ":%s/a/Z/g",
    ":d",
    ":j",
    ":>",
    ":<",
    ":m0",
    ":t.",
    ":g/o/d",
    ":v/o/d",
    ":2",
    ":$",
    ":y",
    ":2,$>",
    ":.,+1d",
    ":m+1",
    ":m-2",
    ":-",
    ":s//Z/",
    ":s/o/\\u&/g",
    ":%s/[a-z][a-z]*/\\L\\u&/g",
    ":s/fo*/\\U&x\\Ey/",
    ":s/a/\\U&\\lB/g",
    ":s/[a-z]/\\u\\0\\e-/g",
    // 置換文字列の `~`（前の置換文字列。同じ例の前の `:s` で決まる）と `\~`
    ":s/o/~Z/",
    ":%s/a/\\~~/g",
    ":s/o/<&>/<CR>:s/[ab]/~\\u~/g",
    ":s/a/~x/<CR>:%&&",
];
/// 飛ぶ移動（`''` とジャンプリストに前の位置を覚える）と、覚えるかが紛らわしいもの（`:2` は覚えない。`:s` は
/// 置き換えたら覚える。`m'` は今の位置を覚える）。`H` `M` `L` は画面の高さで決まるので作らない
const JUMPS: &[&str] = &[
    "G",
    "gg",
    "3G",
    "2gg",
    "50%",
    "%",
    "{",
    "}",
    "(",
    ")",
    "n",
    "N",
    "*",
    "#",
    "/o<CR>",
    "?a<CR>",
    ":2<CR>",
    ":$<CR>",
    ":s/o/Z/<CR>",
    ":g/o/s/o/Q/<CR>",
    ":><CR>",
    "m'",
    "m`",
    "y}",
    "dG",
];
const OBJECTS: &[&str] = &[
    "iw", "aw", "iW", "aW", "i(", "a(", "ib", "i{", "a{", "i[", "a[", "i\"", "a\"", "i'", "a'",
    "it", "at", "ip", "ap", "i<", "a<", "is", "as", "il", "al",
];
/// Visual で重ねる文のテキストオブジェクト
const SENTENCE_OBJECTS: &[&str] = &["is", "as"];
/// Visual で選択を作り直すか広げるテキストオブジェクト（文のほか）。引用符は作らない（モジュールの説明）
const VISUAL_OBJECTS: &[&str] = &[
    "iw", "aw", "iW", "aW", "i(", "a(", "ib", "i{", "a{", "i[", "a[", "it", "at", "ip", "ap", "i<",
    "a<", "il", "al",
];
const OPERATORS: &[&str] = &[
    "d", "c", "y", ">", "<", "gu", "gU", "g~", "g?", "gq", "gw", "gc",
];
/// Insert モードで打つもの（`Ctrl-R` でレジスタも入れ（`Ctrl-R .` は入力し直す）、`Ctrl-T` `Ctrl-D` で字下げをずらし、
/// `Ctrl-Y` で上の行の文字を写す）。Insert モードに入れなかったとき（`c` のモーションが失敗した）に Normal の `Ctrl-D`
/// `Ctrl-Y`（画面送り）にならないよう、その前は `a`（Normal なら Insert に入る）
const TYPED: &[&str] = &[
    "",
    "Z",
    "Z Z",
    "<C-r>\"",
    "Z<C-r>a",
    "<C-r>0",
    "<C-r>1",
    "Z<C-r>-",
    "<C-t>Z",
    "a<C-d>",
    "a0<C-d>",
    "<C-r>.",
    "Z<C-r>/",
    "<C-r>:",
    "a<C-y>",
    "a<C-y><C-y>",
];
/// `<…>` で書くキー（[`Harness::keys`] と同じ書き方）
const SPECIAL_KEYS: &[&str] = &[
    "Esc", "CR", "BS", "Tab", "C-v", "C-r", "C-a", "C-x", "C-w", "C-u", "C-t", "C-d", "C-o", "C-y",
    "C-i", "C-h", "C-j", "C-n", "C-p", "C-m", "C-l",
];
/// 置換モード（`R`）で打つもの（`j` `k` は入れない。`jk` で抜けるのは zz の設定）
const REPLACED: &[&str] = &[
    "Z", "Z Z", "語", "<BS>", "<BS>", "<CR>", "<Tab>", "<C-w>", "<C-u>",
];
/// 始めにレジスタに入れておく文字列
const REGISTER: &str = "R";
/// 記録して再生するマクロの中身。再生の中のキーは比べない違い（[`Skip`]）を見分けられないので、当たらない
/// ものだけ（最後の行を空にしない・テキストオブジェクトを使わない）。記録するのは、ほかで使わないレジスタ `q`
/// （zz はマクロをレジスタと別に持つ。`"q` で貼ったり上書きしたりしない）
const MACROS: &[&str] = &[
    "~", "rX", "A!<Esc>", "I- <Esc>", "j", "w", "dd", "yyp", "0f r-",
];

/// 画面の上で 2 列になる文字を含む語
fn is_wide(word: &str) -> bool {
    !word.is_ascii()
}

fn line(rng: &mut Rng, wide: bool) -> String {
    let words: Vec<&str> = (0..rng.below(5))
        .map(|_| {
            loop {
                let word = rng.pick(WORDS);
                if wide || !is_wide(word) {
                    break word;
                }
            }
        })
        .collect();
    // ときどきコメントの行（`gc` で外す・オペレータのあとの `gc` で選ぶ）
    let mark = if rng.chance(15) {
        rng.pick(&["// ", "//"])
    } else {
        ""
    };
    format!("{}{mark}{}", rng.pick(INDENTS), words.join(" "))
}

fn count(rng: &mut Rng) -> &'static str {
    if rng.chance(20) {
        rng.pick(&["2", "3"])
    } else {
        ""
    }
}

/// 回数とモーション。回数のあとの `0` は回数の桁になるので、`0` には回数を付けない
fn counted_motion(rng: &mut Rng) -> String {
    let count = count(rng);
    let motion = motion(rng);
    if motion == "0" {
        motion
    } else {
        format!("{count}{motion}")
    }
}

fn motion(rng: &mut Rng) -> String {
    if rng.chance(25) {
        let find = rng.pick(&["f", "t", "F", "T"]);
        format!("{find}{}", rng.pick(FIND_TARGETS))
    } else if rng.chance(10) {
        rng.pick(&[";", ","]).to_string()
    } else {
        rng.pick(MOTIONS).to_string()
    }
}

/// オペレータ・消す・貼るキーの前に付けるレジスタ（4 回に 1 回）。名前付き・追記・ヤンク・番号・小さな削除・
/// ブラックホール・読むだけのレジスタ（書けば断る）。`"+` は OS のクリップボードなので比べない。`"%` は Neovim 側が
/// 一時ファイルの名前になるので作らない
fn register(rng: &mut Rng) -> &'static str {
    if rng.chance(25) {
        rng.pick(&[
            "\"a", "\"b", "\"A", "\"0", "\"1", "\"2", "\"-", "\"_", "\".", "\"/", "\":",
        ])
    } else {
        ""
    }
}

/// Insert モードで打つ文字と、抜ける Esc
fn typed(rng: &mut Rng) -> String {
    format!("{}<Esc>", rng.pick(TYPED))
}

/// 置換モード（`R`）: 打つもの 0〜3 つと Esc
fn replace_command(rng: &mut Rng) -> String {
    let typed: String = (0..rng.below(4)).map(|_| rng.pick(REPLACED)).collect();
    format!("{}R{typed}<Esc>", count(rng))
}

fn operator_command(rng: &mut Rng) -> String {
    let register = register(rng);
    let operator = rng.pick(OPERATORS);
    let (width, unset) = if matches!(operator, "gq" | "gw") {
        text_width(rng)
    } else {
        (String::new(), "")
    };
    let mut count = count(rng);
    let target = match rng.below(3) {
        0 => motion(rng),
        // オペレータのあとの `gc` は、カーソルのまわりのコメントの行（`dgc` `gcgc`）
        1 if rng.chance(10) => "gc".to_string(),
        1 => rng.pick(OBJECTS).to_string(),
        // `dd` `>>` `guu` `gUU` `g~~` `gcc`
        _ => operator.chars().last().unwrap().to_string(),
    };
    let rest = if operator == "c" {
        typed(rng)
    } else {
        String::new()
    };
    if target == "0" {
        count = "";
    }
    let force = force(rng);
    format!("{width}{register}{count}{operator}{force}{target}{rest}{unset}")
}

/// オペレータのあとに付ける `v` `V` `Ctrl-V`（範囲の形を決める。ときどき）
fn force(rng: &mut Rng) -> &'static str {
    if rng.chance(15) {
        rng.pick(&["v", "V", "<C-v>"])
    } else {
        ""
    }
}

/// `gq` `gw` の前に、整形する幅を半分の割合で狭く決める（短い行でも折り返すように）。あとで 0 に戻すキーも
/// 返す（Neovim は幅を決めると Insert モードで打った文字も折り返すが、zz は折り返さない）
fn text_width(rng: &mut Rng) -> (String, &'static str) {
    if rng.chance(50) {
        (
            format!(":set tw={}<CR>", 3 + rng.below(20)),
            ":set tw=0<CR>",
        )
    } else {
        (String::new(), "")
    }
}

fn visual_command(rng: &mut Rng) -> String {
    let start = rng.pick(&["v", "V", "<C-v>"]);
    // 動かすキーのほか、テキストオブジェクト（選択を作り直すか広げる。重ねることもある）
    let mut object = false;
    let moves: String = (0..=rng.below(3))
        .map(|_| {
            if rng.chance(15) {
                object = true;
                format!("{}{}", count(rng), rng.pick(SENTENCE_OBJECTS))
            } else if rng.chance(25) {
                object = true;
                format!("{}{}", count(rng), rng.pick(VISUAL_OBJECTS))
            } else if rng.chance(20) {
                // 直前の検索の一致まで選択を広げる（テキストオブジェクトと同じく、選択を文字単位にする）
                object = true;
                rng.pick(&["gn", "gN"]).to_string()
            } else {
                motion(rng)
            }
        })
        .collect();
    // `".p` は入力したものがなければ Visual モードのまま（Neovim と同じ）なので、Esc で抜けておく
    let mut actions = vec![
        "d",
        "y",
        "c",
        "~",
        "u",
        "U",
        ">",
        "<",
        "J",
        "rQ",
        "p",
        "x",
        "<Esc>",
        "o<Esc>",
        "O<Esc>",
        "X",
        "D",
        "Y",
        "C",
        "S",
        "<C-a>",
        "<C-x>",
        "g<C-a>",
        "gp",
        "gP",
        "g?",
        "gq",
        "gw",
        "gc",
        "\".p<Esc>",
        "\".P<Esc>",
        "\".gp<Esc>",
        "*",
        "#",
    ];
    // `I` `A` は矩形だけ（テキストオブジェクトは選択を文字単位にすることがあり、文字単位の `I` `A` は zz にない）
    if start == "<C-v>" && !object {
        actions.extend(["I", "A"]);
    }
    let action = rng.pick(&actions);
    let rest = if matches!(action, "c" | "I" | "A" | "C" | "S") {
        typed(rng)
    } else {
        String::new()
    };
    // 選択に当てる操作の前のレジスタ（使わない操作でも、当てたら捨てる）。`p` には付けない（空のレジスタを
    // 貼ることがある。`run_nvim` の `setreg` の説明。`".p` は貼らずに入力し直すので Neovim と同じ）
    let register = if matches!(
        action,
        "d" | "y" | "c" | "~" | "u" | "U" | ">" | "<" | "J" | "x" | "X" | "D" | "Y" | "C" | "S"
    ) {
        register(rng)
    } else {
        ""
    };
    let (width, unset) = if matches!(action, "gq" | "gw") {
        text_width(rng)
    } else {
        (String::new(), "")
    };
    format!("{width}{start}{moves}{register}{action}{rest}{unset}")
}

/// マクロを記録して `@q` `@@` で再生する（Visual Line の `@` は Neovim の既定の割り当てで Vim にないもののうち、
/// zz に入れたもの。選んだ行ごと）。`Q` は作らない（置いたカーソルのキーは、まだ作らない: モジュールの頭の注）
fn macro_command(rng: &mut Rng) -> String {
    let record = format!("qq{}q", rng.pick(MACROS));
    let play = if rng.chance(50) {
        format!("{}{}", count(rng), rng.pick(&["@q", "@@"]))
    } else {
        let lines = rng.pick(&["", "j", "k", "2j", "G", "gg"]);
        format!("V{lines}{}@q", count(rng))
    };
    match rng.below(3) {
        0 => record,
        1 => play,
        _ => record + &play,
    }
}

/// Neovim の既定の割り当てで Vim にないもののうち、zz に入れたもの: 空の行を足す `]<Space>` `[<Space>`
fn blank_lines_command(rng: &mut Rng) -> String {
    format!("{}{} ", count(rng), rng.pick(&["]", "["]))
}

/// Insert モードの `Ctrl-O`: 入力を始めて打ち、`Ctrl-O` と Normal モードのコマンドを 1 つ打って戻り、また打って
/// 抜ける。コマンドは Insert モードに入らないもの（Esc で終わらないもの。打ち終えて戻るのを比べる）と、
/// コマンドラインを 1 回だけ使うもの。`.` は作らない（モジュールの説明の「作らないキー」）
fn one_command(rng: &mut Rng) -> String {
    let start = rng.pick(&["i", "a", "I", "A", "o", "O"]);
    let before = rng.pick(TYPED);
    let command = loop {
        let command = match rng.below(6) {
            0 | 1 => counted_motion(rng),
            2 => {
                let key = rng.pick(&["x", "X", "D", "J", "~", "p", "P", "Y", "rQ"]);
                let register = if matches!(key, "x" | "X" | "D" | "p" | "P" | "Y") {
                    register(rng)
                } else {
                    ""
                };
                format!("{register}{}{key}", count(rng))
            }
            3 => operator_command(rng),
            4 => visual_command(rng),
            _ => match rng.below(3) {
                0 => format!("{}{}<CR>", rng.pick(&["/", "?"]), rng.pick(SEARCH_PATTERNS)),
                1 => format!("{}<CR>", rng.pick(EX_COMMANDS)),
                _ => rng.pick(&["*", "#", "n", "N", "dn"]).to_string(),
            },
        };
        // コマンドラインのあとに続きがあるもの（`:set tw=…<CR>` で囲んだ `gq` `gw` も）は 1 つのコマンドでない
        let continues = command
            .find("<CR>")
            .is_some_and(|at| at + "<CR>".len() < command.len());
        if !command.ends_with("<Esc>") && !continues {
            break command;
        }
    };
    format!("{start}{before}<C-o>{command}{}", typed(rng))
}

/// コマンドが 1 文字を読むキー（`f` `t` `F` `T` `r` とその文字）で終わるかもしれない（違っても困らない）
fn ends_with_char(keys: &str) -> bool {
    let before = keys.chars().rev().nth(1);
    matches!(before, Some('f' | 't' | 'F' | 'T' | 'r'))
}

fn command(rng: &mut Rng) -> String {
    match rng.below(11) {
        0..=2 => counted_motion(rng),
        3 | 4 => operator_command(rng),
        5 => {
            let key = rng.pick(&[
                "x", "X", "D", "J", "~", "p", "P", "Y", ".", "<C-a>", "<C-x>", "gp", "gP", "U",
            ]);
            let register = if matches!(key, "x" | "X" | "D" | "p" | "P" | "Y" | "gp" | "gP") {
                register(rng)
            } else {
                ""
            };
            format!("{register}{}{key}", count(rng))
        }
        6 => {
            let key = rng.pick(&["i", "a", "I", "A", "o", "O", "s", "S", "C"]);
            format!("{key}{}", typed(rng))
        }
        7 => format!("{}r{}", count(rng), rng.pick(&["Q", "-"])),
        8 => visual_command(rng),
        9 => replace_command(rng),
        _ => match rng.below(3) {
            0 => {
                let operator = rng.pick(&["", "", "d", "c"]);
                let force = if operator.is_empty() { "" } else { force(rng) };
                let delimiter = rng.pick(&["/", "?"]);
                // 回数（`3/foo`）とオフセット（`/foo/e`）も付ける
                let offset = match rng.pick(SEARCH_OFFSETS) {
                    "" => String::new(),
                    offset => format!("{delimiter}{offset}"),
                };
                let search = format!(
                    "{}{operator}{force}{delimiter}{}{offset}<CR>",
                    count(rng),
                    rng.pick(SEARCH_PATTERNS)
                );
                if operator == "c" {
                    search + &typed(rng)
                } else {
                    search
                }
            }
            1 => format!("{}<CR>", rng.pick(EX_COMMANDS)),
            _ if rng.chance(25) => rng.pick(MATCH_KEYS).to_string(),
            _ if rng.chance(15) => rng.pick(VISUAL_MARK_KEYS).to_string(),
            _ => rng
                .pick(&[
                    "*", "#", "n", "N", "dn", "ma", "'a", "`a", "d'a", "g*", "g#", "dg*",
                ])
                .to_string(),
        },
    }
}

fn case(rng: &mut Rng, wide: bool) -> Case {
    let lines: Vec<String> = (0..=rng.below(4)).map(|_| line(rng, wide)).collect();
    let commands = |rng: &mut Rng| (0..=rng.below(3)).map(|_| command(rng)).collect();
    let case = case_on(rng, lines, commands);
    // [`PLACED_CURSORS_PERCENT`] の例は、置いたカーソルの例（[`placed_cursors_case_with`]）に替える。別の乱数で決めて
    // 作る（ほかの例は、替える前と同じ種で同じ例になる）
    let mut placed = Rng(rng.0 ^ 0x3C6E_F372_FE94_F82B);
    if placed.chance(PLACED_CURSORS_PERCENT) {
        return placed_cursors_case_with(&mut placed, wide);
    }
    case
}

/// ふだんの作り手（[`case`]）で、置いたカーソルの例に替える割合（%）
const PLACED_CURSORS_PERCENT: usize = 10;

/// いくつか飛んでから、前の位置へ戻る（`''` とバッククォート 2 つ）・ジャンプリストをたどる（`Ctrl-O` `Ctrl-I`。ときどき
/// 回数も）。始めは飛ぶ移動（前のコマンドが 1 文字を読むキーで終わっても、Ctrl のキーを読ませない。モジュールの
/// 説明の「作らないキー」）
fn jump_command(rng: &mut Rng) -> String {
    let mut keys = String::new();
    for _ in 0..=rng.below(3) {
        keys += rng.pick(JUMPS);
    }
    for _ in 0..=rng.below(4) {
        let count = rng.pick(&["", "", "", "2", "3", "9"]);
        match rng.below(7) {
            0..=2 => keys.extend([count, "<C-o>"]),
            3 | 4 => keys.extend([count, "<C-i>"]),
            5 => keys += rng.pick(&["''", "``"]),
            _ => keys += rng.pick(JUMPS),
        }
    }
    keys
}

/// 元に戻す・やり直す（回数も。やり直すものがないこともある）。ときどき後ろに `j` か `k`（置いたあとの保ちたい列を見る）
fn history_command(rng: &mut Rng) -> String {
    let keys = rng.pick(&["u", "u", "u<C-r>", "uu", "2u", "u<C-r>u", "<C-r>"]);
    let after = rng.pick(&["", "", "j", "k"]);
    format!("{keys}{after}")
}

/// 行 `lines`（最後の空の行は外す）にカーソルを置き、`commands` でコマンドを作った例
fn case_on(
    rng: &mut Rng,
    mut lines: Vec<String>,
    commands: impl FnOnce(&mut Rng) -> Vec<String>,
) -> Case {
    while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let row = rng.below(lines.len());
    let starts: Vec<usize> = lines[row].char_indices().map(|(at, _)| at).collect();
    let column = if starts.is_empty() {
        0
    } else {
        starts[rng.below(starts.len())]
    };
    let mut commands = commands(rng);
    // マクロ（[`macro_command`]）は別の乱数で決めて足す（ほかのコマンドは、足す前と同じ種で同じ例になる）
    let mut macros = Rng(rng.0 ^ 0x9E37_79B9_7F4A_7C15);
    if macros.chance(15) {
        let at = macros.below(commands.len() + 1);
        commands.insert(at, macro_command(&mut macros));
    }
    // 空の行を足すキー（[`blank_lines_command`]）も、同じく別の乱数で
    let mut blank = Rng(rng.0 ^ 0xC2B2_AE3D_27D4_EB4F);
    if blank.chance(10) {
        let at = blank.below(commands.len() + 1);
        let mut keys = blank_lines_command(&mut blank);
        // 1 文字を読むキーの直後なら回数を付ける（モジュールの説明の「作らないキー」）
        let previous = at.checked_sub(1).and_then(|before| commands.get(before));
        if previous.is_some_and(|keys| ends_with_char(keys)) && keys.starts_with(['[', ']']) {
            keys.insert(0, '1');
        }
        commands.insert(at, keys);
    }
    // Insert モードの `Ctrl-O`（[`one_command`]）も、同じく別の乱数で
    let mut one = Rng(rng.0 ^ 0x1656_67B1_9E37_79F9);
    if one.chance(10) {
        let at = one.below(commands.len() + 1);
        commands.insert(at, one_command(&mut one));
    }
    // 飛んでから戻る・たどるキー（[`jump_command`]）も、同じく別の乱数で
    let mut jumps = Rng(rng.0 ^ 0x27D4_EB2F_1656_67C5);
    if jumps.chance(20) {
        let at = jumps.below(commands.len() + 1);
        commands.insert(at, jump_command(&mut jumps));
    }
    // 元に戻す・やり直す（[`history_command`]）も、同じく別の乱数で。戻すものを作ってから（1 つ目のコマンドより後ろ）
    let mut history = Rng(rng.0 ^ 0x85EB_CA77_C2B2_AE63);
    if history.chance(25) {
        let at = 1 + history.below(commands.len());
        let mut keys = history_command(&mut history);
        // 1 文字を読むキーの直後なら回数を付ける（`Ctrl-R` を読ませない。モジュールの説明の「作らないキー」）
        if commands
            .get(at - 1)
            .is_some_and(|keys| ends_with_char(keys))
        {
            keys.insert(0, '1');
        }
        commands.insert(at, keys);
    }
    Case {
        lines,
        cursor: (row, column),
        commands,
        input: Input::Fed,
    }
}

/// 整形を比べるときの語（`ZZ_VIM_FOCUS=format`）。コメントの記号（Neovim の既定の `comments`）を多めに
const FORMAT_WORDS: &[&str] = &[
    "//",
    "#",
    ">",
    "*",
    "/*",
    "*/",
    "-",
    "•",
    "%",
    "aaa",
    "bb",
    "c",
    "dddddddd",
    "日本語",
    "end.",
    "(e)",
    ")",
];

/// 整形を比べる例: 記号の多い行に、幅を決めて `gq` `gw` を当てる
fn format_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(5))
        .map(|_| {
            let words: Vec<&str> = (0..rng.below(7)).map(|_| rng.pick(FORMAT_WORDS)).collect();
            format!("{}{}", rng.pick(INDENTS), words.join(" "))
        })
        .collect();
    case_on(rng, lines, |rng| {
        (0..=rng.below(2)).map(|_| format_command(rng)).collect()
    })
}

/// 幅を決めて整形し、幅を 0 に戻す（[`text_width`] の説明）
fn format_command(rng: &mut Rng) -> String {
    let operator = rng.pick(&["gq", "gw"]);
    let keys = match rng.below(6) {
        0 => format!("{}{operator}{}", count(rng), &operator[1..]),
        1 => format!(
            "{operator}{}",
            rng.pick(&[
                "ip", "ap", "j", "k", "G", "gg", "}", "{", "l", "w", "$", "2j"
            ])
        ),
        2 => format!(
            "{}{}{operator}",
            rng.pick(&["v", "V", "<C-v>"]),
            rng.pick(&["", "j", "k", "jj", "ip", "G", "w"])
        ),
        3 => ".".to_string(),
        4 => format!("{}.", rng.pick(&["j", "k", "w", "G"])),
        _ => format!("{operator}{operator}"),
    };
    format!(":set tw={}<CR>{keys}:set tw=0<CR>", rng.below(25))
}

/// 例を 1 つ作る（[`case`] と筋ごとの作り手）
type MakeCase = fn(&mut Rng) -> Case;

/// 重点モード（`ZZ_VIM_FOCUS=<筋>`）の作り手
///
/// ふだんの作り手（[`case`]）は操作を広く混ぜるので、1 つの筋に当たる例は 1500 件に数十件しか出ない
/// （`gc` は 88 件、`gq` は 55 件、`".` は 46 件）。筋が分かっているときは、**その形を必ず入れて作る**ほうが
/// 速い。筋は [`UNFIXED_DIFFERENCES`] と同じ並び。`trailing-line` は `ZZ_VIM_EOL=1` と合わせて流す。
///
/// 作らないキーの決まり（モジュールの説明）はここでも守る: Insert の `<C-o>` のあとに `.` を付けない、
/// 1 文字を待つキーのあとに Ctrl のキーを付けない。
const FOCUS: &[(&str, MakeCase)] = &[
    ("insert-ctrl-o", insert_ctrl_o_case),
    ("undo-redo", undo_redo_case),
    ("comment", comment_case),
    ("jumps", jumps_case),
    ("replace-erase", replace_erase_case),
    ("format-undo", format_undo_case),
    ("trailing-line", trailing_line_case),
    // 置いたカーソル（キーを打ったように Neovim へ渡す。[`typed_input`]）
    ("placed-cursors", placed_cursors_case),
    // 整形だけ（前は `ZZ_VIM_FORMAT=1`）
    ("format", format_case),
];

/// 筋 **`".` と Insert の `<C-o>`**: 入力の中で `<C-o>` を打ち、最後に挿入した文字（`".`）を貼る
fn insert_ctrl_o_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(3)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = vec![one_command(rng)];
        // `".` を貼る（Insert の `<C-o>` のあとなので `.` は打たない）
        if rng.chance(70) {
            commands.push(format!(
                "{}\".{}",
                count(rng),
                rng.pick(&["p", "P", "gp", "gP"])
            ));
        }
        if rng.chance(40) {
            commands.push(counted_motion(rng));
        }
        commands
    })
}

/// 筋 **やり直しのあとのカーソル**: 何か変えてから `u` と `<C-r>` を打つ（マクロで変えることも）
fn undo_redo_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let change = match rng.below(3) {
            0 => operator_command(rng),
            1 => visual_command(rng),
            _ => macro_command(rng),
        };
        let mut commands = vec![change, history_command(rng)];
        if rng.chance(50) {
            commands.push(history_command(rng));
        }
        commands
    })
}

/// 筋 **`gc`（コメントの付け外し）**: コメントの記号の多いテキストで、`gc` を必ず打つ
fn comment_case(rng: &mut Rng) -> Case {
    let mut lines = Vec::new();
    for _ in 0..=rng.below(4) {
        let words: Vec<&str> = (0..rng.below(4)).map(|_| rng.pick(WORDS)).collect();
        // 半分はコメントの行（記号の数も変える）
        let mark = if rng.chance(50) {
            rng.pick(&["// ", "//", "// // ", "//// "])
        } else {
            ""
        };
        lines.push(format!("{}{mark}{}", rng.pick(INDENTS), words.join(" ")));
    }
    case_on(rng, lines, |rng| {
        let mut commands = vec![comment_command(rng)];
        // 繰り返す `.`（`gc` の繰り返しも比べる）
        if rng.chance(25) {
            commands.push(format!("{}.", rng.pick(&["", "j", "k", "w"])));
        }
        if rng.chance(50) {
            commands.push(comment_command(rng));
        }
        if rng.chance(30) {
            commands.push(history_command(rng));
        }
        commands
    })
}

/// `gc` を打つキー（行・モーション・テキストオブジェクト・Visual・`gcgc`・繰り返す `.`）
fn comment_command(rng: &mut Rng) -> String {
    let register = register(rng);
    match rng.below(5) {
        0 => format!("{register}{}gcc", count(rng)),
        1 => format!("{register}{}gc{}", count(rng), motion(rng)),
        2 => format!("{register}gc{}", rng.pick(OBJECTS)),
        3 => format!(
            "{}{}gc",
            rng.pick(&["v", "V", "<C-v>"]),
            rng.pick(&["", "j", "k", "jj", "ip", "G", "w"])
        ),
        _ => format!("{register}gcgc"),
    }
}

/// 筋 **Normal の `<C-o>` `<C-i>`（跳んだ所の記録）**: 何度か跳んでから、記録をたどる
fn jumps_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(5)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut jumps = jump_command(rng);
        // 記録をたどるキーを必ず 1 つ入れる（[`jump_command`] は跳ぶだけで終わることがある）
        if !jumps.contains("<C-o>") && !jumps.contains("<C-i>") {
            jumps += rng.pick(&["<C-o>", "<C-i>", "2<C-o>", "<C-o><C-i>"]);
        }
        let mut commands = vec![jumps];
        // 跳んだあとに編集すると、記録の位置がずれる
        if rng.chance(50) {
            commands.push(operator_command(rng));
            commands.push(jump_command(rng));
        }
        commands
    })
}

/// 筋 **置換モードの `<BS>` `<C-w>` `<C-u>`**: 打つ前の文字に戻すキーを必ず入れる
fn replace_erase_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(3)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut typed = String::new();
        for _ in 0..=rng.below(4) {
            typed += rng.pick(REPLACED);
        }
        // 打つ前の文字に戻すキーを必ず 1 つ入れる
        typed += rng.pick(&["<BS>", "<C-w>", "<C-u>"]);
        let mut commands = vec![format!("{}R{typed}<Esc>", count(rng))];
        if rng.chance(50) {
            commands.push(operator_command(rng));
        }
        if rng.chance(30) {
            commands.push(history_command(rng));
        }
        commands
    })
}

/// 筋 **`gq`（整形）を元に戻す**: 整形してから `u` と `<C-r>` を打つ
fn format_undo_case(rng: &mut Rng) -> Case {
    let mut case = format_case(rng);
    // `.`（前の整形の繰り返し）だけの例になったら、先に整形を 1 つ入れる
    if !case.commands.iter().any(|keys| formats(keys)) {
        let mut first = format_command(rng);
        while !formats(&first) {
            first = format_command(rng);
        }
        case.commands.insert(0, first);
    }
    case.commands.push(history_command(rng));
    if rng.chance(40) {
        case.commands.push(format_command(rng));
        case.commands.push(history_command(rng));
    }
    case
}

/// 整形するキー（`gq` `gw`）が入っているか
fn formats(keys: &str) -> bool {
    keys.contains("gq") || keys.contains("gw")
}

/// 筋 **最後の空の行の数え方**（`ZZ_VIM_EOL=1` と合わせて流す）: 全部消す・録った `dd` を範囲に流す
fn trailing_line_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let keys = match rng.below(4) {
            // 録った `dd` を Visual の範囲に流す
            0 | 1 => format!(
                "qqddqV{}{}@q",
                rng.pick(&["", "j", "2j", "G", "gg"]),
                count(rng)
            ),
            // 全部消す
            2 => rng
                .pick(&["Vasd", "VGd", "ggVGd", ":%d<CR>", ":v/o/d<CR>", "dG"])
                .to_string(),
            _ => format!("qq{}q{}@q", rng.pick(MACROS), count(rng)),
        };
        let mut commands = vec![keys];
        if rng.chance(40) {
            commands.push(rng.pick(&["p", "P", "] ", "o<Esc>", "u"]).to_string());
        }
        commands
    })
}

/// 筋 **置いたカーソル**: カーソルを置いてから、主のカーソルで変更する（置いたカーソルのそれぞれでも繰り返す）。
/// わざと Neovim と違えている所は作らない（モジュールの説明の「置いたカーソル」）: 空の行（変更が失敗した
/// カーソルを zz は消す・主のカーソルが何も変えなくても zz は繰り返す）、Visual の `Q` のあとの移動（Neovim は
/// follow mode で、置いたカーソルも動かす）、レジスタを読む変更（Neovim はカーソルごとのレジスタ）、`>>` `<<`
/// （置いたカーソルの列が違う）、マクロ・`:s`・`:g`・Insert の `Ctrl-O`（zz は主のカーソルでだけ動かす）
fn placed_cursors_case(rng: &mut Rng) -> Case {
    placed_cursors_case_with(rng, true)
}

/// [`placed_cursors_case`] の作り手。`wide` は全角の文字を使うか（ふだんの作り手の `ZZ_VIM_WIDE`）
fn placed_cursors_case_with(rng: &mut Rng, wide: bool) -> Case {
    let lines = (0..=1 + rng.below(4))
        .map(|_| {
            let line = line(rng, wide);
            if line.trim().is_empty() {
                format!("{line}foo bar")
            } else {
                line
            }
        })
        .collect();
    case_on_plainly(rng, lines, |rng| {
        let mut commands = Vec::new();
        let places = 1 + rng.below(3);
        for at in 0..places {
            // Visual の `Q` は follow mode を始めるので、置くのはそれで終える
            if at + 1 == places && rng.chance(25) {
                commands.push(format!(
                    "{}{}Q",
                    rng.pick(&["V", "V", "v", "<C-v>"]),
                    rng.pick(&["j", "2j", "k", "ip", "G", "gg"])
                ));
                break;
            }
            commands.push(place_cursor_command(rng));
        }
        for _ in 0..=rng.below(2) {
            commands.push(rng.pick(PLACED_CURSOR_CHANGES).to_string());
        }
        if rng.chance(20) {
            commands.push(".".to_string());
        }
        if rng.chance(20) {
            commands.push("u".to_string());
        }
        commands
    })
}

/// 置いたカーソルのそれぞれで繰り返す変更（レジスタを読まない・`.` で繰り返せる・空でない行で失敗しないもの）
const PLACED_CURSOR_CHANGES: &[&str] = &[
    "x",
    "rZ",
    "~",
    "dw",
    "de",
    "D",
    "cwZ<Esc>",
    "C;<Esc>",
    "s-<Esc>",
    "iZ<Esc>",
    "aab<Esc>",
    "AZ<Esc>",
    "I// <Esc>",
    "oZ<Esc>",
    "OZ<Esc>",
    "dd",
    "J",
    "gUiw",
    "g~~",
    "guw",
];

/// カーソルを置く・外す・消す・戻す・移るキー（Visual の `Q` は [`placed_cursors_case`] が作る）。`zq` の前には
/// `*N` を打ち、主のカーソルを一致の頭に置いておく（Neovim は `zq` で主のカーソルを一致の頭へ動かし、zz は
/// 動かさない。モジュールの説明の「置いたカーソル」）
fn place_cursor_command(rng: &mut Rng) -> String {
    match rng.below(9) {
        0..=3 => format!(
            "{}{}Q",
            rng.pick(&["", "j", "k", "w", "b", "e", "$", "0", "gg", "G", "2j", "l"]),
            rng.pick(&["", "", "", "1", "2"])
        ),
        4..=6 => format!("*Nzq{}", rng.pick(&["*", "#", "n", "N", "gn"])),
        7 => format!("<C-l>{}", rng.pick(&["", "gQ", "gQ"])),
        _ => format!("{}{}", count(rng), rng.pick(&["]C", "[C"])),
    }
}

/// 行 `lines`（最後の空の行は外す）にカーソルを置き、`commands` でコマンドを作った例。[`case_on`] と違い、
/// マクロ・空の行を足すキー・Insert の `Ctrl-O`・飛ぶ移動・元に戻すを足さない
fn case_on_plainly(
    rng: &mut Rng,
    mut lines: Vec<String>,
    commands: impl FnOnce(&mut Rng) -> Vec<String>,
) -> Case {
    while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let row = rng.below(lines.len());
    let starts: Vec<usize> = lines[row].char_indices().map(|(at, _)| at).collect();
    let column = if starts.is_empty() {
        0
    } else {
        starts[rng.below(starts.len())]
    };
    Case {
        lines,
        cursor: (row, column),
        commands: commands(rng),
        input: Input::Typed,
    }
}

/// Neovim にキーを、打ったように（`nvim_input`）渡すか。置いたカーソルの重点モードか、`ZZ_VIM_TYPED=1` のとき。
/// 置いたカーソルで繰り返すのは Neovim の主ループで、`feedkeys(…, "tx")` で渡すと Normal モードの変更を繰り返さない
/// （Insert モードで打ったものは繰り返す）。`nvim_input` で渡したキーは主ループが読む
fn typed_input() -> bool {
    std::env::var("ZZ_VIM_FOCUS").is_ok_and(|name| name == "placed-cursors")
        || setting("ZZ_VIM_TYPED", 0) != 0
}

/// `nvim_input` に渡す、Vim の文字列（`"…"`）の中身。`<Esc>` などはそのまま、`<` は `<lt>` にする
fn input_string(keys: &str) -> String {
    let mut out = String::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        if ch == '<'
            && let Some(close) = rest.find('>')
            && SPECIAL_KEYS.contains(&&rest[1..close])
        {
            out.push_str(&rest[..=close]);
            rest = &rest[close + 1..];
            continue;
        }
        match ch {
            '<' => out.push_str("<lt>"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// Vim の文字列（`"…"`）の中身。`<Esc>` などは `\<Esc>` にする
fn vim_string(keys: &str) -> String {
    let mut out = String::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        if ch == '<'
            && let Some(close) = rest.find('>')
            && SPECIAL_KEYS.contains(&&rest[1..close])
        {
            out.push('\\');
            out.push_str(&rest[..=close]);
            rest = &rest[close + 1..];
            continue;
        }
        if matches!(ch, '\\' | '"') {
            out.push('\\');
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// `ZZ_VIM_FOCUS=<筋>` で選んだ作り手（[`FOCUS`]）。書いていなければ `None`、名前が違えば止まる
fn focus() -> Option<MakeCase> {
    let name = std::env::var("ZZ_VIM_FOCUS").ok()?;
    if name.is_empty() {
        return None;
    }
    let found = FOCUS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|&(_, make)| make);
    assert!(
        found.is_some(),
        "ZZ_VIM_FOCUS={name} は知らない筋。どれか: {}",
        FOCUS
            .iter()
            .map(|(key, _)| *key)
            .collect::<Vec<_>>()
            .join(" / ")
    );
    found
}

/// `ZZ_VIM_EOL=1` なら、zz にも改行で終わるテキストを渡す（Vim と同じファイルを編集したときの結果を比べる）。
/// 既定では zz には最後の改行のないテキストを渡し、Vim の書き出した最後の改行を外して比べる
fn ends_with_newline() -> bool {
    setting("ZZ_VIM_EOL", 0) != 0
}

/// 比べる Neovim（環境変数 `ZZ_NVIM_BIN`。なければ `PATH` の `nvim`）
fn nvim_program() -> String {
    std::env::var("ZZ_NVIM_BIN").unwrap_or_else(|_| "nvim".to_string())
}

/// 比べる Neovim のいちばん古い版（期待値はこの版で確かめた。0.12 とは元に戻したあとのカーソルなどが違う）
const OLDEST_NVIM: (u32, u32) = (0, 13);

/// 比べる Neovim の版（`nvim --version` の 1 行目）。見つからない・Neovim でない・[`OLDEST_NVIM`] より古ければ、
/// そのわけ
fn nvim_version() -> Result<String, String> {
    let program = nvim_program();
    let version = Process::new(&program)
        .arg("--version")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .ok_or_else(|| format!("{program} が見つからない（ZZ_NVIM_BIN で Neovim を指す）"))?;
    let first = version.lines().next().unwrap_or_default().to_string();
    // 基準は Neovim（Vim とは既定の設定とキーの割り当てが違う）
    let Some(number) = first.strip_prefix("NVIM v") else {
        return Err(format!(
            "{program} は Neovim ではない（ZZ_NVIM_BIN で Neovim を指す。devShell では設定済み）: {first}"
        ));
    };
    if major_minor(number).is_some_and(|version| version >= OLDEST_NVIM) {
        Ok(first)
    } else {
        let (major, minor) = OLDEST_NVIM;
        Err(format!(
            "{program} は Neovim {major}.{minor} より古い（ZZ_NVIM_BIN で {major}.{minor} 以降を指す。devShell では設定済み）: {first}"
        ))
    }
}

/// `0.13.0` `0.14.0-dev-123+g…` の (major, minor)
fn major_minor(number: &str) -> Option<(u32, u32)> {
    let mut parts = number.split(['.', '-', '+']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

#[test]
fn nvim_versions_are_read_as_major_and_minor() {
    assert_eq!(major_minor("0.13.0"), Some((0, 13)));
    assert_eq!(major_minor("0.14.0-dev-12+gabc"), Some((0, 14)));
    assert_eq!(major_minor("1.0.0"), Some((1, 0)));
    assert_eq!(major_minor("x.y"), None);
    assert!(major_minor("0.12.6").is_some_and(|version| version < OLDEST_NVIM));
}

/// ふだんの `cargo test` で Neovim と比べるテストの入口: 比べる Neovim があれば、例を置く一時ディレクトリ
/// （テストごとに別。終わったら消す）。`ZZ_NVIM_BIN` を決めていなくて `PATH` に Neovim がない・古ければ `None`
/// （比べない。macOS の CI など）。`ZZ_NVIM_BIN` を決めているのに Neovim でない・古ければ落とす
fn nvim_temp_dir(name: &str) -> Option<std::path::PathBuf> {
    if let Err(reason) = nvim_version() {
        assert!(std::env::var_os("ZZ_NVIM_BIN").is_none(), "{reason}");
        eprintln!("{name}: Neovim と比べない（{reason}）");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("zz-against-nvim-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// `(テキスト, キー)` の例をそれぞれ Neovim と比べ、食い違ったものを並べる（Neovim が止まった例は数えない）
fn differences(cases: &[(&str, &str)], dir: &Path) -> Vec<String> {
    cases
        .iter()
        .filter_map(|&(marked, keys)| {
            let case = Case::from_marked(marked, keys);
            let (vim, zz) = differs(&case, dir)?;
            let zz = zz.map_or_else(|| "（落ちた）".to_string(), |zz| zz.marked());
            Some(format!(
                "keys {keys:?} before {marked:?} nvim {:?} zz {zz:?}",
                vim.marked()
            ))
        })
        .collect()
}

/// zz の既定に合わせる（字下げは前の行を引き継ぐ、ずらす幅とタブの幅は 4 で空白、`J` で空白を 2 つにしない、
/// 検索は小文字だけなら大文字と小文字を区別しない、0 で始まる数を 8 進数にしない、`gc` の行のコメントは `//`）
const ZZ_DEFAULTS: &str = "set autoindent shiftwidth=4 tabstop=4 expandtab nojoinspaces ignorecase smartcase nrformats=bin,hex commentstring=//\\ %s";

/// Neovim が終わるのを待つ長さ。Neovim はエラーを出したあと、それを読ませるために約 1 秒ずつ待つことがある
/// （Insert モードの `Ctrl-O` のあとの失敗した検索など）。待ちは 1 件で 4〜5 秒になることがあり、待つ長さを
/// それに近くすると、負荷で終わるのが少し遅れただけで捨てる件が実行ごとに変わる。待ちの合計よりずっと長くして、
/// 時間で切るのは Neovim が本当に止まったときだけにする
const NVIM_TIMEOUT: Duration = Duration::from_secs(60);

/// Neovim で動かす。[`NVIM_TIMEOUT`] のうちに終わらなかった・読めなかったら `None`
fn run_nvim(case: &Case, dir: &Path) -> Option<Outcome> {
    let input = dir.join("in");
    let output = dir.join("out.txt");
    let position = dir.join("pos.txt");
    std::fs::write(&input, case.text() + "\n").ok()?;
    let _ = std::fs::remove_file(&output);
    let _ = std::fs::remove_file(&position);
    let (line, column) = case.cursor;
    let keys = case.commands.concat();
    let write_position = format!(
        "call writefile([line('.') .. ' ' .. col('.')], '{}')",
        position.display()
    );
    let write_text = format!("wq! {}", output.display());
    // キーを打ったように渡すなら（[`Input::Typed`]）、Normal モードに戻してから位置と中身を書き出すところまで、
    // 主ループに読ませる（`-c` は先に終わるので、`q!` を後ろに置かない）
    let commands = if case.input == Input::Typed {
        vec![format!(
            "call nvim_input(\"{}<C-\\\\><C-n>:{write_position}<CR>:{write_text}<CR>\")",
            input_string(&keys)
        )]
    } else {
        vec![
            format!("call feedkeys(\"{}\", \"tx\")", vim_string(&keys)),
            write_position,
            write_text,
            "q!".to_string(),
        ]
    };
    let mut child = Process::new(nvim_program())
        // 利用者の設定・プラグイン・shada を読まず、スワップファイルを作らない
        .args(["--clean", "--headless", "-n", "-i", "NONE"])
        .args(["--cmd", "set fileencodings=utf-8"])
        // filetype を決めない（中身や名前で決まると `comments` などが変わる。zz は言語で Vim の動きを変えない）
        .args(["--cmd", "let g:did_load_filetypes = 1"])
        // matchit を読み込まない（zz の `%` は組み込みの `%`。モジュールの説明）
        .args(["--cmd", "let g:loaded_matchit = 1"])
        // モードを表示しない（表示すると、エラーのあとで Visual モードに入るたびに、エラーを読ませるために
        // 数秒待つ。テキストとカーソルは変わらない）
        .args(["--cmd", "set noshowmode"])
        .args(["-c", ZZ_DEFAULTS])
        // レジスタを空にしない（空のレジスタでの Visual の `p` は、Neovim では選択を消してから失敗する。
        // zz では OS のクリップボードとつないでいて空になることがまずないので、比べない）
        .args(["-c", &format!("call setreg('\"', '{REGISTER}', 'c')")])
        .arg("-c")
        .arg(format!("call cursor({}, {})", line + 1, column + 1))
        // ファイルを開いた所を覚えたジャンプリストを空にする（`''` はそこのまま。zz の側も合わせる）
        .args(["-c", "clearjumps"])
        .args(commands.iter().flat_map(|command| ["-c", command.as_str()]))
        .arg(&input)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if started.elapsed() > NVIM_TIMEOUT {
            let _ = child.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let text = std::fs::read_to_string(&output).ok()?;
    // 改行で終わるファイルとして比べるなら、最後の改行もそのまま比べる
    let text = if ends_with_newline() {
        text
    } else {
        text.strip_suffix('\n').unwrap_or(&text).to_string()
    };
    let position = std::fs::read_to_string(&position).ok()?;
    let mut numbers = position
        .split_whitespace()
        .map(|number| number.parse::<usize>().ok());
    let (Some(Some(line)), Some(Some(column))) = (numbers.next(), numbers.next()) else {
        return None;
    };
    Some(Outcome {
        text,
        cursor: (line - 1, column - 1),
    })
}

/// zz の Vim（[`Harness`]）で動かす。落ちたら `None`
fn run_zz(case: &Case) -> Option<Outcome> {
    run_zz_noting(case).map(|(outcome, _)| outcome)
}

/// zz で動かす。落ちたら `None`。違ってよいと決めた操作をしたなら、最初に当たったその見分けも返す:
/// 打つ前に見分けるもの（[`known_difference`]）と、打ったあとで決まるもの（失敗したモーション・消すものが
/// ない `c` のあとの貼り付け）
fn run_zz_noting(case: &Case) -> Option<(Outcome, Option<Skip>)> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut vim = start_zz(case);
        let concatenated = case.commands.concat();
        let keys = key_tokens(&concatenated);
        let mut repeats = CursorRepeats::default();
        let mut known = None;
        let mut typed = Typed::default();
        // 消すものがない `c` をしたか（そのあとに貼ると Neovim と違う。[`changed_nothing`]）
        let mut changed_nothing_before = false;
        // 直前のキーが失敗したか・失敗したすぐあとに `g` を打ったか（[`Skip::MappingAfterFailure`]）
        let mut failed_before = false;
        let mut g_after_failure = false;
        let mut moved = MovedMarks::default();
        let mut steps = UndoSteps::default();
        // 改行で終わっていたテキストを空にしてから入れ直したか（保存で終わりの改行を戻す。Shell と同じく、
        // テキストが変わるたびに追う）
        let mut emptied_newline = EmptiedNewline::new(&vim.text);
        let mut uncounted_last_line = UncountedLastLine::default();
        for (index, &key) in keys.iter().enumerate() {
            repeats.before(&vim, index);
            known = known
                .or_else(|| known_difference(&vim, key, typed))
                .or((changed_nothing_before && pastes(&vim, key)).then_some(Skip::ChangedNothing))
                .or(moved.used(&vim, key).then_some(Skip::MarkMovedByEdit))
                .or(steps.reached(&vim, key).then_some(Skip::EmptyUndoStep));
            steps.before(&vim, key);
            let last_change = vim.vim.memory.last_change.clone();
            let rewind = rewinds(&vim, key);
            let text_before = vim.text.as_str().to_string();
            let line_move = moves_lines(&vim, key);
            typed.note(&vim, key);
            let before = may_change(&vim, key).then(|| {
                (
                    vim.text.as_str().to_string(),
                    vim.vim.memory.registers.clone(),
                )
            });
            known = known.or((g_after_failure && key == "c").then_some(Skip::MappingAfterFailure));
            g_after_failure = failed_before
                && key == "g"
                && vim.vim.pending.is_idle()
                && matches!(vim.vim.mode, Mode::Normal | Mode::Visual(_));
            let on_failure = column_on_failure(&vim, key);
            let before_shift = shifts_lines(&vim, key).then(|| remembered_column(&vim));
            let screen_line_start_from = screen_line_start(&vim, key).then(|| vim_cursor(&vim));
            vim.keys(key);
            // `g^` で動かなかったのに、保ちたい列が 0 でない（[`Skip::ScreenLineStartInPlace`]）
            let in_place = screen_line_start_from.is_some_and(|from| {
                from == vim_cursor(&vim) && kept_column_at_cursor(&vim) != DisplayColumn::At(0)
            });
            known = known.or(in_place.then_some(Skip::ScreenLineStartInPlace));
            let emptied = emptied_with_an_empty_line(&text_before, vim.text.as_str());
            known = known.or(emptied.then_some(Skip::EmptyText));
            failed_before = vim.vim.failed;
            let failed = on_failure
                .is_some_and(|on_failure| vim.vim.failed && kept_column_differs(&vim, on_failure));
            known = known.or(failed.then_some(Skip::FailedMotion));
            let shifted = before_shift.is_some_and(|before| remembered_column(&vim) != before);
            known = known.or(shifted.then_some(Skip::ShiftCommandColumn));
            moved.note(&vim, &text_before, line_move);
            steps.after(&vim, key, last_change.as_ref());
            let reached = uncounted_last_line.reached(&vim, rewind);
            known = known.or(reached.then_some(Skip::EmptyLastLineRewound));
            emptied_newline.note(&vim.text);
            changed_nothing_before |= before
                .is_some_and(|(text, registers)| changed_nothing(&vim, key, &text, &registers));
            if known.is_none() {
                known = repeats.after(&vim, case, &keys[..=index]);
            }
        }
        let text = vim.text.as_str().to_string();
        let offset = vim.selection.start.min(text.len());
        let before = &text[..offset];
        let line = before.matches('\n').count();
        let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1);
        // 改行で終わるファイルとして比べるなら、保存するもの。改行で終わらないファイルとして比べるときは、Neovim が
        // 書いた最後の改行を外して比べるので、保存で戻す改行も足さない
        let text = if ends_with_newline() {
            saved_text(&vim, emptied_newline)
        } else {
            text
        };
        let outcome = Outcome {
            text,
            cursor: (line, column),
        };
        (outcome, known)
    }))
    .ok()
}

/// zz の Vim（[`Harness`]）を、例の始めの状態にする（Neovim の起動のときの状態に合わせる）
fn start_zz(case: &Case) -> Harness {
    let settings = Settings {
        escape_sequences: Vec::new(),
        line_comment: Some("//".to_string()),
        ..Settings::default()
    };
    let mut vim = Harness::with_settings("", settings);
    // Neovim の `setreg('"', …)` は `"0` にも入る
    let register = Register {
        text: REGISTER.to_string(),
        kind: RegisterKind::Charwise,
    };
    vim.vim.memory.registers.unnamed = Some(register.clone());
    vim.vim.memory.registers.yanked = Some(register);
    let newline = if ends_with_newline() { "\n" } else { "" };
    vim.text = StringText::new(case.text() + newline);
    // Neovim はファイルを開いた所（1 行目の最初の空白でない文字）を `''` に覚えている
    let opened = VimText::new(&vim.text).first_non_blank(0);
    vim.vim.memory.marks.insert(
        '\'',
        Mark {
            line: 0,
            column: opened,
        },
    );
    let start = case.offset();
    vim.selection = start..start;
    // `--headless` の Neovim は 80 列の画面に折り返す（`g0` `g$` の段）
    vim.wrap_at(80);
    vim
}

/// 置いたカーソルで繰り返したコマンドが、zz がわざと Neovim と違えている所に当たったかを見分ける
/// （[`Skip::MainCursorChangedNothing`]・[`Skip::CursorsReachEachOther`]）。
///
/// 見分けるには、コマンドを始めたときの状態から、主のカーソルと置いたカーソルのそれぞれだけで同じキーを打ち直し、
/// 1 つずつの編集の範囲を求める（[`Harness`] は写せないので、例の頭から打ち直す。置いたカーソルの例は短い）
#[derive(Debug, Default)]
struct CursorRepeats {
    /// 今のコマンドの最初のキーの番号（打ちかけのない Normal モードで受けたキー）
    command_start: usize,
}

impl CursorRepeats {
    /// キー `index` を打つ前
    fn before(&mut self, vim: &Harness, index: usize) {
        if matches!(vim.vim.mode, Mode::Normal) && vim.vim.pending.is_idle() {
            self.command_start = index;
        }
    }

    /// `keys`（例の頭から今打ったキーまで）の最後のキーを打ったあと: 置いたカーソルで変更を繰り返したなら、
    /// わざと違えている所に当たったか
    fn after(&self, vim: &Harness, case: &Case, keys: &[&str]) -> Option<Skip> {
        // 置いたカーソルが変更で主のカーソルの所に寄せられてまとまると、繰り返す数は 0 になる（それも見る）
        let Some(CursorsEvent::Cascaded { .. }) = vim.vim.cursors_event() else {
            return None;
        };
        let (prefix, command) = keys.split_at(self.command_start);
        let start = replayed(case, prefix);
        let main = start.selection.start;
        let mut cursors: Vec<usize> = start.vim.placed_cursors().to_vec();
        cursors.push(main);
        cursors.sort_unstable();
        cursors.dedup();
        let before = start.text.as_str().to_string();
        let spans: Vec<(usize, Option<Range<usize>>)> = cursors
            .iter()
            .map(|&at| (at, alone(case, prefix, command, at, &before)))
            .collect();
        // 主のカーソルが何も変えなかったのに、置いたカーソルのそれぞれで繰り返した
        if spans.iter().any(|(at, span)| *at == main && span.is_none()) {
            return Some(Skip::MainCursorChangedNothing);
        }
        let reaches = spans.iter().enumerate().any(|(index, (_, span))| {
            let Some(span) = span else {
                return false;
            };
            spans.iter().enumerate().any(|(other, (at, other_span))| {
                other != index
                    && (span.start <= *at && *at <= span.end
                        || other_span
                            .as_ref()
                            .is_some_and(|other_span| spans_meet(span, other_span)))
            })
        });
        reaches.then_some(Skip::CursorsReachEachOther)
    }
}

/// 例の始めの状態から `keys` を打った zz
fn replayed(case: &Case, keys: &[&str]) -> Harness {
    let mut vim = start_zz(case);
    for key in keys {
        vim.keys(key);
    }
    vim
}

/// `prefix` を打った状態で、置いたカーソルを外し、主のカーソルを `at` に置いて `command` を打ったときの編集の範囲
/// （打つ前のテキスト `before` の位置）。テキストが変わらなければ `None`
fn alone(
    case: &Case,
    prefix: &[&str],
    command: &[&str],
    at: usize,
    before: &str,
) -> Option<Range<usize>> {
    let mut vim = replayed(case, prefix);
    vim.vim.memory.placed = PlacedCursors::default();
    vim.vim.memory.cascade_origin = None;
    vim.selection = at..at;
    for key in command {
        vim.keys(key);
    }
    edited_span(before, vim.text.as_str(), at)
}

/// `before` を `after` に変えた 1 つの編集の範囲（`before` の位置）。同じ文字が並んでいて位置が決まらないときは、
/// `near` に近い所にする（1 つのカーソルの編集は、そのカーソルの近くで起きる）。変わっていなければ `None`
fn edited_span(before: &str, after: &str, near: usize) -> Option<Range<usize>> {
    if before == after {
        return None;
    }
    let (old, new) = (before.as_bytes(), after.as_bytes());
    let shorter = old.len().min(new.len());
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    // 前と後ろの同じ所の長さの和は、短いほうの長さまで。その中で頭の長さを動かせる
    let kept = (prefix + suffix).min(shorter);
    let start = near.clamp(kept.saturating_sub(suffix), prefix.min(kept));
    Some(start..old.len() - (kept - start))
}

/// 2 つのカーソルの編集の範囲が、順に当てると結果が変わるほど重なるか: 空でない範囲どうしが重なる、空の範囲
/// （入れただけ）がほかの範囲の中にある、同じ所に入れた
fn spans_meet(a: &Range<usize>, b: &Range<usize>) -> bool {
    match (a.is_empty(), b.is_empty()) {
        (false, false) => a.start < b.end && b.start < a.end,
        (true, false) => b.start < a.start && a.start < b.end,
        (false, true) => a.start < b.start && b.start < a.end,
        (true, true) => a.start == b.start,
    }
}

/// zz が保存するテキスト: 空にしてから入れ直したテキストには、Shell が保存で終わりの改行を戻す（Vim が行として
/// 数えている終わりの空の行にも付ける。[`crate::app::document::Document::adds_final_newline`]）
fn saved_text(vim: &Harness, emptied_newline: EmptiedNewline) -> String {
    let mut text = vim.text.as_str().to_string();
    let open_last_line = !text.is_empty()
        && (!text.ends_with('\n') || vim.vim.empty_last_line() == EmptyLastLine::Counted);
    if emptied_newline.restores(open_last_line) {
        text.push('\n');
    }
    text
}

/// キーを 1 つずつに分ける（`<Esc>` などは 1 つ）
fn key_tokens(keys: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        let length = if ch == '<'
            && let Some(close) = rest.find('>')
            && SPECIAL_KEYS.contains(&&rest[1..close])
        {
            close + 1
        } else {
            ch.len_utf8()
        };
        out.push(&rest[..length]);
        rest = &rest[length..];
    }
    out
}

/// 置換モードの癖（[`replace_quirk`]）を見分けるために、それまでに打ったキーから覚えておくこと
#[derive(Debug, Clone, Copy, Default)]
struct Typed {
    /// `r` を打った（Neovim はそのあとの `R` まで replace stack を残す）
    replaced_char: bool,
    /// 直前に、Visual の `f` `t` `F` `T` の文字を打った（[`Skip::StarRightAfterFind`]）
    find_char: bool,
    /// 今の置換モードで打ったもの（置換モードを抜けたら忘れる）
    replace: ReplaceTyped,
    /// 最後に入力したもの（`".`）について
    inserted: InsertedTyped,
}

/// 最後に入力したもの（`".`）について（[`Skip::ReplaceKeysRetyped`]）
#[derive(Debug, Clone, Copy, Default)]
struct InsertedTyped {
    /// Backspace・`Ctrl-W`・`Ctrl-U`・Tab を打った置換モードの入力（`Ctrl-R .` で入れ直した入力もそのまま）
    erasing_replace: bool,
    /// 今の Insert モードで `Ctrl-R .` を打った
    retyped_in_insert: bool,
}

/// 今の置換モードで打ったもの
#[derive(Debug, Clone, Copy, Default)]
struct ReplaceTyped {
    erased: Erased,
    /// 直前のキーが、行頭から前の行へ戻った `Ctrl-W` `Ctrl-U`（[`Skip::WordEraseCombination`]）
    word_erase_back: bool,
    line_break: LineBreak,
}

/// 今の置換モードで打った改行（[`Skip::CountedReplaceLineJoin`]）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum LineBreak {
    #[default]
    None,
    /// Enter で改行を打った
    Typed,
    /// 打った改行を、消すキーで前の行へ戻って消した
    TakenBack,
}

/// 今の置換モードで、消すキーと Tab を打ったか（打ったもののうち強いもの）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Erased {
    #[default]
    Nothing,
    /// Backspace・Tab を打った（[`Skip::ReplaceKeysRetyped`]）
    Chars,
    /// `Ctrl-W` `Ctrl-U` も打った（[`Skip::ReplaceKeysRetyped`] と [`Skip::WordEraseCombination`]）
    Words,
}

impl Typed {
    /// 次に `key` を打つ（打つ前のモードで覚える）
    fn note(&mut self, vim: &Harness, key: &str) {
        let mode = &vim.vim.mode;
        self.replaced_char |= key == "r" && matches!(mode, Mode::Normal | Mode::Visual(_));
        match mode {
            Mode::Replace(_) if key == "<Esc>" => {
                self.inserted.erasing_replace = self.replace.erased != Erased::Nothing;
            }
            Mode::Insert(insert) if insert.register.is_some() && key == "." => {
                self.inserted.retyped_in_insert = true;
            }
            Mode::Insert(_) if key == "<Esc>" => {
                self.inserted.erasing_replace &= self.inserted.retyped_in_insert;
                self.inserted.retyped_in_insert = false;
            }
            Mode::Normal if key == "r" && vim.vim.pending.is_idle() => {
                self.inserted.erasing_replace = false;
            }
            _ => {}
        }
        self.find_char = matches!(mode, Mode::Visual(_))
            && matches!(
                vim.vim.pending.continuation,
                Some(Continuation::Char(CharCommand::Find(_)))
            );
        self.replace = if matches!(mode, Mode::Replace(_)) {
            self.replace.after(vim, key)
        } else {
            ReplaceTyped::default()
        };
    }
}

impl ReplaceTyped {
    /// 置換モードで、次に `key` を打ったあと（打つ前のカーソルで見る）
    fn after(self, vim: &Harness, key: &str) -> Self {
        let word_erase = matches!(key, "<C-w>" | "<C-u>");
        Self {
            erased: self.erased.max(if word_erase {
                Erased::Words
            } else if erases(key) || key == "<Tab>" {
                Erased::Chars
            } else {
                Erased::Nothing
            }),
            word_erase_back: word_erase && back_to_line_above(vim),
            line_break: match self.line_break {
                LineBreak::None if key == "<CR>" => LineBreak::Typed,
                LineBreak::Typed if erases(key) && back_to_line_above(vim) => LineBreak::TakenBack,
                line_break => line_break,
            },
        }
    }
}

/// 次に `key` を打つと、違ってよいと決めた操作になるなら、その見分け（どう違うかは [`Skip`] の変種の doc）
fn known_difference(vim: &Harness, key: &str, typed: Typed) -> Option<Skip> {
    if matches!(vim.vim.mode, Mode::Replace(_)) {
        return replace_quirk(vim, key, typed);
    }
    let star_right_after_find = typed.find_char
        && matches!(vim.vim.mode, Mode::Visual(_))
        && vim.vim.pending.continuation.is_none()
        && matches!(key, "*" | "#");
    let checks: [(Skip, bool); 21] = [
        (
            Skip::BlockOverWideCharacters,
            block_over_wide_characters(vim),
        ),
        (Skip::BackwardsExRange, backwards_ex_range(vim, key)),
        (
            Skip::CaseOperatorAtLineStart,
            case_operator_at_line_start(vim, key),
        ),
        (
            Skip::BracketObjectPastTheLine,
            bracket_object_past_the_line(vim, key),
        ),
        (
            Skip::AroundWordPastTheLine,
            around_word_past_the_line(vim, key),
        ),
        (Skip::JoinFromLastLine, joins_from_the_last_line(vim, key)),
        (
            Skip::InnerWordOnEmptyLastLine,
            inner_word_on_empty_last_line(vim, key),
        ),
        (Skip::BlockPutPastLineEnd, block_put_past_line_end(vim, key)),
        (Skip::RegisterPutInInsert, register_put_in_insert(vim, key)),
        (Skip::CountedInsertShift, counted_insert_shift(vim, key)),
        (Skip::QuoteBetweenStrings, quote_between_strings(vim, key)),
        (Skip::WideQuoteInside, wide_quote_inside(vim, key)),
        (
            Skip::ReplaceKeysRetyped,
            typed.inserted.erasing_replace && reads_last_inserted(vim, key),
        ),
        (Skip::EmptyText, deletes_lines_in_empty_text(vim, key)),
        (Skip::EmptyText, visual_put_into_empty_text(vim, key)),
        (Skip::LineBreakRetyped, line_break_retyped(vim, key)),
        (Skip::StarRightAfterFind, star_right_after_find),
        (Skip::WideSentenceEnd, wide_sentence_end(vim, key)),
        (Skip::WideWordStar, wide_word_star(vim, key)),
        (
            Skip::EmptyRegisterVisualPut,
            empty_register_visual_put(vim, key),
        ),
        (Skip::ControlAfterPrefix, control_after_prefix(vim, key)),
    ];
    checks
        .into_iter()
        .find_map(|(skip, applies)| applies.then_some(skip))
}

/// 次に `key` を打つと、前置き（`g` `z` `Z` `]` `[`）か 1 文字を待つキーのあとの Ctrl のキーになる
/// （[`Skip::ControlAfterPrefix`]）。前置きのあとの行がある Ctrl のキー（`g<C-a>`）は除く
fn control_after_prefix(vim: &Harness, key: &str) -> bool {
    let Some(ch) = key
        .strip_prefix("<C-")
        .and_then(|rest| rest.strip_suffix('>'))
        .and_then(|rest| {
            let mut chars = rest.chars();
            chars.next().filter(|_| chars.next().is_none())
        })
    else {
        return false;
    };
    let place = match vim.vim.mode {
        Mode::Normal => Place::Normal,
        Mode::Visual(_) => Place::Visual,
        _ => return false,
    };
    match vim.vim.pending.continuation {
        Some(Continuation::Lead(lead)) => crate::vim::keymap::lookup(
            vim.vim.settings.bindings,
            Some(lead),
            VimKey::Control(ch),
            place,
        )
        .is_none(),
        Some(Continuation::Char(_)) => true,
        Some(Continuation::TextObject(_) | Continuation::PlaceAtMatches(_)) | None => false,
    }
}

/// 次に `key` を打つと、始めの行が最後の行より後ろの `:{N},$`（後ろ向きの範囲）を送る。Neovim は入れ替えて
/// よいかを聞いて、次に打つキーを答えにする。zz は最後の行を越える範囲として E16 にして何もしない
fn backwards_ex_range(vim: &Harness, key: &str) -> bool {
    let Mode::CommandLine(command_line) = &vim.vim.mode else {
        return false;
    };
    if key != "<CR>" || command_line.prompt != CommandLineKind::Ex {
        return false;
    }
    let text = command_line.text.trim_start_matches(':');
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let lines = VimText::at_cursor(
        &vim.text,
        vim.selection.start,
        vim.vim.remembers_trailing_line(),
    )
    .last_line()
        + 1;
    text[digits..].starts_with(",$")
        && text[..digits]
            .parse::<usize>()
            .is_ok_and(|first| first > lines)
}

/// 失敗しても Neovim が保ちたい列を変えるモーションで、変えた先（[`Skip::FailedMotion`]）
#[derive(Debug, Clone, Copy)]
enum OnFailure {
    /// `$` `g_`: 行末
    LineEnd,
    /// `b` `B` `ge` `gE`・検索: カーソルの列
    Cursor,
}

/// 次に `key` を打つと、失敗しても Neovim が保ちたい列を変えるモーションで動くなら、変えた先: `$` `g_`（`D` `C` `Y`
/// の中の `$` も。最後の行で回数を付けると失敗する）、`b` `B` `ge` `gE`（テキストの先頭で失敗する）、検索（`/` `?` の
/// コマンドラインの Enter と `n` `N`。見つからない・パターンがないと失敗する）。zz は失敗したモーションは何も変えない（そのあとの `j` `k` の
/// 行き先が変わることがある。失敗したかと、保ちたい列が違ってしまったかは、打ったあとに確かめる）。Visual モードの
/// `D` `C` `Y` は `$` を使わない（選んだ行全体に当てる）ので、保ちたい列を行末にするのは矩形の `D` `C` だけ
/// （Neovim の `v_visop`）
fn column_on_failure(vim: &Harness, key: &str) -> Option<OnFailure> {
    let pending = &vim.vim.pending;
    let to_line_end = match vim.vim.mode.visual() {
        None => matches!(key, "D" | "C" | "Y"),
        Some(visual) => visual.kind == VisualKind::Block && matches!(key, "D" | "C"),
    };
    match &vim.vim.mode {
        Mode::Normal | Mode::Visual(_) => match (pending.continuation, key) {
            (None, "$") | (Some(Continuation::Lead(Lead::G)), "_") => Some(OnFailure::LineEnd),
            (None, _) if to_line_end && pending.operator.is_none() => Some(OnFailure::LineEnd),
            (None, "b" | "B" | "n" | "N") | (Some(Continuation::Lead(Lead::G)), "e" | "E") => {
                Some(OnFailure::Cursor)
            }
            _ => None,
        },
        Mode::CommandLine(line) if key == "<CR>" && line.prompt != CommandLineKind::Ex => {
            Some(OnFailure::Cursor)
        }
        _ => None,
    }
}

/// 失敗したモーションのあと、zz の保ちたい列が、Neovim の変えた先（[`OnFailure`]）と違うか。同じなら比べ続ける
/// （保ちたい列を決めていなければ、zz も次に使うときにカーソルの列にする）
fn kept_column_differs(vim: &Harness, on_failure: OnFailure) -> bool {
    let kept = vim.vim.memory.desired_column;
    let column = match (on_failure, kept) {
        (OnFailure::LineEnd, _) => return kept != Some(DisplayColumn::End),
        (OnFailure::Cursor, None) => return false,
        (OnFailure::Cursor, Some(DisplayColumn::End)) => return true,
        (OnFailure::Cursor, Some(DisplayColumn::At(column))) => column,
    };
    let visual = vim.vim.mode.visual();
    let cursor = visual.map_or(vim.selection.start, |visual| visual.head);
    let text = VimText::new(&vim.text);
    let width = vim.vim.settings.shift_width;
    let current = if visual.is_some_and(|visual| visual.kind == VisualKind::Block) {
        text.display_column(cursor, width)
    } else {
        text.cursor_display_column(cursor, width)
    };
    column != current
}

/// 次に `key` を打つと、Ex の `:>` `:<`（範囲が付いても）を送る（[`Skip::ShiftCommandColumn`]。Neovim は
/// カーソルを最初の空白でない文字へ動かすが、`j` `k` で保ちたい列は打つ前のまま。zz は動いた先の列にする。
/// 保ちたい列が変わったかは、打ったあとに [`remembered_column`] で確かめる）
fn shifts_lines(vim: &Harness, key: &str) -> bool {
    submitted_ex_command(vim, key).is_some_and(|rest| rest.starts_with(['>', '<']))
}

/// 次に `key` を打つと Ex のコマンドを送るなら、その中身から頭の `:` と空白と範囲（`2` `.,$` `%` `'<,'>`
/// `'a,'b` など）を飛ばした残り
fn submitted_ex_command<'a>(vim: &'a Harness, key: &str) -> Option<&'a str> {
    let Mode::CommandLine(command_line) = &vim.vim.mode else {
        return None;
    };
    if key != "<CR>" || command_line.prompt != CommandLineKind::Ex {
        return None;
    }
    let mut rest = command_line.text.as_str();
    loop {
        rest = rest.trim_start_matches(|ch: char| {
            ch.is_ascii_digit() || matches!(ch, ':' | '.' | '$' | '%' | ',' | ';' | '+' | '-' | ' ')
        });
        // 印（`'a` `'<`）は引用符と名前の 1 文字
        let Some(mark) = rest.strip_prefix('\'') else {
            return Some(rest);
        };
        let mut chars = mark.chars();
        chars.next();
        rest = chars.as_str();
    }
}

/// 次に `key` を打つと、行を動かす Ex コマンド（`:m0` `:g/x/m0` など）を送る。中身の同じ行を入れ替えると
/// テキストは変わらないが、Neovim は印を行と一緒に動かす（[`MovedMarks`]）
fn moves_lines(vim: &Harness, key: &str) -> bool {
    submitted_ex_command(vim, key).is_some_and(|rest| {
        rest.starts_with('m') || (rest.starts_with(['g', 'v']) && rest.contains("/m"))
    })
}

/// 元に戻す段のうち、Neovim と違ってよいと決めたもの（[`Skip::EmptyUndoStep`]）を見分けるために覚えること。
/// Neovim はテキストを変えなかった変更（`.` で繰り返す変更を覚えたコマンドと、マクロ）も段にし、置換モードでは
/// 何も変えない消すキーからも段を始める。zz はテキストを変えたものだけを、変えた所から段にする。違うのはその段まで
/// 戻すときなので、zz の元に戻せる段の数で、どこまで戻すと違うかを覚える
#[derive(Default)]
struct UndoSteps {
    /// 今のコマンド
    command: CommandTyped,
    /// 最後に、`.` で繰り返す変更を覚えたコマンドのキー（同じコマンドを続けて打っても覚えたものは変わらないので、
    /// キーで見分ける）
    change_keys: String,
    /// 次に打つキーについて（[`Self::before`] で覚え、[`Self::after`] で使う）
    key: KeyTyped,
    /// zz の元に戻せる段がこの数より多くないときに `u` を打つと、Neovim と違う段を戻す
    reaches: Option<usize>,
    /// 何も変えない段を Neovim が作ったとき、zz にやり直せる段が残った（Neovim は段を作ってやり直せる段を捨てるので、
    /// `Ctrl-R` が違う。zz がテキストを変えてやり直せる段を捨てるまで）。zz も何も変えない変更の多くでやり直せる段を
    /// 捨てる（[`crate::vim::VimEffect::DropRedo`]）ので、残るのは何も変えないマクロ（差分テストは、マクロを動かしたら
    /// 何も変えなくても段を作ったと見る）など
    redo_kept: bool,
    /// Visual モードの `@`（選んだ行ごとにマクロを動かす）で、テキストを変え、マクロに `r` `~` があった段のうち、
    /// いちばん後ろの段の番号（zz の元に戻せる段の数）。Neovim は、`r` `~` が変える文字がなくて失敗した行も段に
    /// 数えるので、元に戻す・やり直すのあとのカーソルが、何も変わらなかった行に置かれることがある。zz は実際に
    /// 変わった行に置く（何も変えない段と同じ根の違い）。どの行で失敗したかは見ず、`r` `~` があれば見分ける
    char_change_step: Option<usize>,
}

/// 今のコマンド（Normal モードで何も待っていないときから打ったもの）について
#[derive(Default)]
struct CommandTyped {
    /// 打ち始める前のテキスト
    start: String,
    /// 打ったキー
    keys: String,
    /// Insert・置換モードに入った
    entered: bool,
    /// Insert・置換モードで、Neovim なら段を始めるキー（テキストを変えたキーと `Ctrl-D` `Ctrl-T`）を打った
    typed: bool,
    /// マクロを動かしたか（`@`）
    played: Played,
}

/// コマンドの中でマクロを動かしたか（`@`）
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Played {
    #[default]
    No,
    /// Normal モードの `@`
    Once,
    /// Visual モードの `@`（選んだ行ごとに動かす）
    OnLines,
}

/// 次に打つキーについて
#[derive(Default)]
struct KeyTyped {
    /// 打つ前のテキスト（Insert・置換モードで打つときだけ）
    before: Option<String>,
    /// Insert モードの `Ctrl-D` `Ctrl-T`（Neovim は何も変えなくても段を始める）
    shifts: bool,
    /// このキーで終わるコマンドは、何も変えなくても Neovim が段を作る: 数を足す・引く（`Ctrl-A` `Ctrl-X`。`g` の
    /// あとも、Visual モードでも。Neovim は数を探す前に段を始める）と、Ex の `:>` `:<` `:m`
    steps_anyway: bool,
    /// 置換モードで、Neovim なら段を始める消すキー。そこから始まる zz の段の数
    erasing: Option<usize>,
}

impl UndoSteps {
    /// 次に `key` を打つ前に呼ぶ。置換モードの消すキーのうち、`Ctrl-W` `Ctrl-U`（Neovim の既定の割り当ての
    /// `Ctrl-G u` で段を切る）と、入力でまだテキストを変えていないときの Backspace は、Neovim ではそこから段を始める
    /// （何も変えなくても）。zz は次にテキストを変えた所から始めるので、何も変えなかったら違う
    fn before(&mut self, vim: &Harness, key: &str) {
        let mode = &vim.vim.mode;
        let text = vim.text.as_str();
        let command = &mut self.command;
        if *mode == Mode::Normal && vim.vim.pending.is_idle() {
            *command = CommandTyped {
                start: text.to_string(),
                ..CommandTyped::default()
            };
        }
        command.keys.push_str(key);
        if vim.vim.pending.continuation.is_none() && key == "@" {
            match mode {
                Mode::Normal if command.played == Played::No => command.played = Played::Once,
                Mode::Visual(_) => command.played = Played::OnLines,
                _ => {}
            }
        }
        let typing = matches!(mode, Mode::Insert(_) | Mode::Replace(_));
        command.entered |= typing;
        let erasing = matches!(mode, Mode::Replace(_))
            && erases(key)
            && (key != "<BS>" || text == command.start);
        self.key = KeyTyped {
            before: typing.then(|| text.to_string()),
            shifts: matches!(mode, Mode::Insert(_)) && matches!(key, "<C-d>" | "<C-t>"),
            steps_anyway: adds_or_subtracts(vim, key) || ex_steps_anyway(vim, key),
            erasing: erasing.then(|| vim.undo_steps() + 1),
        };
    }

    /// `key` を打ったあとに呼ぶ（`last_change` は打つ前の `.` で繰り返す変更）: コマンドを打ち終えて（Insert モードの
    /// `Ctrl-O` のコマンドなら戻って）、`.` で繰り返す変更を覚えたかマクロを動かしたのに、テキストが始める前と同じなら、
    /// Neovim は何も変えない段を作った（Insert モードに入って段を始めるキーを打たずに抜けたものは段にならない）
    fn after(&mut self, vim: &Harness, key: &str, last_change: Option<&LastChange>) {
        let text = vim.text.as_str();
        let typed = std::mem::take(&mut self.key);
        if let Some(before) = &typed.before {
            self.command.typed |= text != before || typed.shifts;
            if let Some(steps) = typed.erasing
                && text == before
            {
                self.reach(steps);
            }
        }
        let resumed = vim.vim.step_cut() == Some(StepCut::After);
        if !(vim.vim.mode == Mode::Normal && vim.vim.pending.is_idle() || resumed) {
            return;
        }
        let command = &self.command;
        let recorded = vim.vim.memory.last_change.as_ref() != last_change;
        if recorded {
            self.change_keys.clone_from(&command.keys);
        }
        let repeated = key == "." && last_change.is_some();
        let played = command.played != Played::No && !vim.vim.failed;
        let change = recorded
            || played
            || repeated
            || typed.steps_anyway
            || command.keys == self.change_keys;
        let char_change_on_lines =
            command.played == Played::OnLines && text != command.start && played_char_change(vim);
        if change && text == command.start && (command.typed || !command.entered) {
            self.reach(vim.undo_steps());
            self.redo_kept |= vim.redo_steps() > 0;
        }
        self.redo_kept &= vim.redo_steps() > 0;
        if char_change_on_lines {
            let step = vim.undo_steps();
            self.reach(step);
            self.char_change_step = Some(self.char_change_step.map_or(step, |last| last.max(step)));
        }
    }

    /// zz の元に戻せる段が `steps` より多くないときに `u` を打つと、Neovim と違う段を戻す
    fn reach(&mut self, steps: usize) {
        self.reaches = Some(self.reaches.map_or(steps, |reaches| reaches.max(steps)));
    }

    /// 次に `key` を打つと、Neovim と違う段を戻す（回数付きの `u` は、戻す段のどれかが違えば）か、Neovim が捨てた
    /// 段をやり直す（`Ctrl-R`）
    fn reached(&self, vim: &Harness, key: &str) -> bool {
        let count = vim.vim.pending.count.unwrap_or(1);
        rewinds(vim, key)
            && match key {
                "u" => self
                    .reaches
                    .is_some_and(|reaches| vim.undo_steps() < reaches + count),
                _ => {
                    vim.redo_steps() > 0
                        && (self.redo_kept
                            || self
                                .char_change_step
                                .is_some_and(|step| vim.undo_steps() < step))
                }
            }
    }
}

/// 最後に動かしたマクロに `r` か `~` のキーがある（[`UndoSteps::char_change_step`]）。マクロとして記録していない
/// レジスタ（ヤンクした文字列）を動かしたなら、ありうるものとして見る。`@:`（Ex コマンドの繰り返し）は見ない
fn played_char_change(vim: &Harness) -> bool {
    let memory = &vim.vim.memory;
    match memory.last_macro {
        None | Some(':') => false,
        Some(name) => memory.macros.get(&name).is_none_or(|steps| {
            steps.iter().any(|step| {
                matches!(
                    step,
                    ReplayStep::Key(KeyInput {
                        key: Key::Char('r' | '~'),
                        modifier: Modifier::None,
                        ..
                    })
                )
            })
        }),
    }
}

/// 次に `key` を打つと、数を足す・引く（`Ctrl-A` `Ctrl-X`。`g` のあとも、Visual モードでも。オペレータのあとは
/// オペレータを捨てるだけ）
fn adds_or_subtracts(vim: &Harness, key: &str) -> bool {
    matches!(vim.vim.mode, Mode::Normal | Mode::Visual(_))
        && vim.vim.pending.operator.is_none()
        && matches!(
            vim.vim.pending.continuation,
            None | Some(Continuation::Lead(Lead::G))
        )
        && matches!(key, "<C-a>" | "<C-x>")
}

/// 次に `key` を打つと、何も変えなくても Neovim が段を作る Ex のコマンドを送る: `:>` `:<`（空の行・字下げのない行）と
/// `:m`（同じ行どうしを入れ替える。動かない `:m` は Neovim も段を作らないが、比べるのは違ったときだけなので、
/// 見分けすぎても困らない）。範囲も（`:'<,'>>` も）
fn ex_steps_anyway(vim: &Harness, key: &str) -> bool {
    submitted_ex_command(vim, key).is_some_and(|text| {
        let name: String = text.chars().take_while(char::is_ascii_alphabetic).collect();
        text.starts_with(['>', '<']) || matches!(name.as_str(), "m" | "mo" | "mov" | "move")
    })
}

/// 次に `key` を打つと、元に戻す・やり直す（Normal モードの `u` `Ctrl-R`。回数も）
fn rewinds(vim: &Harness, key: &str) -> bool {
    vim.vim.mode == Mode::Normal
        && vim.vim.pending.continuation.is_none()
        && vim.vim.pending.operator.is_none()
        && matches!(key, "u" | "<C-r>")
}

/// 元に戻す・やり直すで戻った終わりの空の行を、zz がまだ数えていない間か（[`Skip::EmptyLastLineRewound`]）。
/// 改行で終わらないファイルとして比べるとき、元に戻す・やり直すで改行で終わるテキストになると、Neovim では後ろに
/// 空の行がある。zz はカーソルが乗るまで数えないので、数えない間に zz のカーソルが数える最後の行に来た例だけを
/// 比べない（Neovim では、その下にまだ行がある）
#[derive(Default)]
struct UncountedLastLine(bool);

impl UncountedLastLine {
    /// キーを打ったあとに呼ぶ（`rewind` は、そのキーが元に戻す・やり直すか）。比べないなら真
    fn reached(&mut self, vim: &Harness, rewind: bool) -> bool {
        let cursor = vim_cursor(vim);
        let counted = vim.vim.empty_last_line() == EmptyLastLine::Counted;
        let view = VimText::at_cursor(&vim.text, cursor, counted);
        self.0 = (self.0 || (rewind && !ends_with_newline())) && view.ends_with_newline();
        self.0 && view.line(cursor) == view.last_line()
    }
}

/// 行を足す・消す・動かす編集のときに覚えていた位置（`a`〜`z` の印・`''`・ジャンプリストの位置）。Neovim は
/// 行に合わせて動かし、zz は動かさない（違ってよいと決めたもの）。それを使うキー（`'a` `''` バッククォート 2 つ `Ctrl-O` `Ctrl-I`）を
/// 打つ例は比べない（[`Skip::MarkMovedByEdit`]）。位置そのもので覚えるので、編集のあとで同じ位置を覚え直した
/// ものも比べない（比べないほうへ倒す）
#[derive(Default)]
struct MovedMarks {
    stale: Vec<Mark>,
    /// `gc` で行をコメントにした・外したときに、置き換えた行にあった `''`（と、`''` を決め直すときに戻る 1 つ前のもの）。
    /// Neovim の `gc` は行を置き換え（`nvim_buf_set_lines`）、ほかの印とジャンプリストは `lockmarks` で残すが、置き換えた
    /// 行の `''` は消す（ほかの行の `''` は残す）。zz は残す
    forgotten_context: Vec<Mark>,
}

impl MovedMarks {
    /// 次に `key` を打つと、行を動かす編集のときに覚えていた位置へ動く
    fn used(&self, vim: &Harness, key: &str) -> bool {
        if self.stale.is_empty() && self.forgotten_context.is_empty() {
            return false;
        }
        let memory = &vim.vim.memory;
        let pending = &vim.vim.pending;
        match pending.continuation {
            Some(Continuation::Char(CharCommand::JumpMark(_))) => {
                let name = match key {
                    "`" => '\'',
                    _ => key.chars().next().unwrap_or_default(),
                };
                memory.marks.get(&name).is_some_and(|mark| {
                    self.stale.contains(mark)
                        || (name == '\'' && self.forgotten_context.contains(mark))
                })
            }
            None if vim.vim.mode == Mode::Normal
                && pending.operator.is_none()
                && matches!(key, "<C-o>" | "<C-i>") =>
            {
                memory
                    .jumps
                    .places()
                    .iter()
                    .any(|place| self.stale.contains(place))
            }
            _ => false,
        }
    }

    /// `key` を打ったあと（打つ前のテキストは `before`。`moves` は行を動かす Ex コマンド）: 行の数が変わった・
    /// 2 行以上が変わった（`gq` で行をつないで分け直した・`:m` で入れ替えたものも含む）なら、今覚えている位置を
    /// すべて動いたものにする（1 行の中の編集では、Neovim も印を動かさない）。行をコメントにした・外した
    /// （[`toggles_comment`]）なら、`gc` が置き換えたかもしれない行（[`replaced_by_comment`]）にある `''` を
    /// 消えたものにする（[`Self::forgotten_context`]）
    fn note(&mut self, vim: &Harness, before: &str, moves: bool) {
        let before: Vec<&str> = before.split('\n').collect();
        let after: Vec<&str> = vim.text.as_str().split('\n').collect();
        let changed = before
            .iter()
            .zip(&after)
            .filter(|(before, after)| before != after)
            .count();
        let memory = &vim.vim.memory;
        if let Some(replaced) = replaced_by_comment(&before, &after) {
            let forgotten = [memory.marks.get(&'\'').copied(), memory.previous_context];
            self.forgotten_context.extend(
                forgotten
                    .into_iter()
                    .flatten()
                    .filter(|mark| replaced.contains(&mark.line)),
            );
        }
        if !(moves || before.len() != after.len() || changed >= 2) {
            return;
        }
        self.stale.extend(memory.marks.values().copied());
        self.stale.extend(memory.previous_context);
        self.stale.extend(memory.jumps.places());
    }
}

/// 行 `before` を `gc` でコメントにした・外したと見える（`//` を足した・外しただけ。zz と Neovim の `commentstring` は
/// `// %s`）。`I// ` と打った・`x` で消したものも入るが、比べないほうへ倒す
fn toggles_comment(before: &str, after: &str) -> bool {
    let bare = |line: &str| line.replace("// ", "").replace("//", "");
    before != after && bare(before) == bare(after)
}

/// 行の数が変わらず、コメントにした・外した行（[`toggles_comment`]）があれば、`gc` が置き換えたかもしれない行
/// （Neovim はそこにある `''` を消す）。最初と最後のその行の間に、上下の続く空の行を足す。コメントを外すとき、範囲の
/// 空の行は変わらないが置き換えられるので、範囲の端の空の行も含める（比べないほうへ倒す。間の行はみな含む）
fn replaced_by_comment(before: &[&str], after: &[&str]) -> Option<RangeInclusive<usize>> {
    if before.len() != after.len() {
        return None;
    }
    let toggled = || (0..after.len()).filter(|&line| toggles_comment(before[line], after[line]));
    let first = toggled().next()?;
    let last = toggled().next_back()?;
    let blank = |line: usize| after[line].trim().is_empty();
    let start = (0..first).rev().take_while(|&line| blank(line)).last();
    let end = (last + 1..after.len())
        .take_while(|&line| blank(line))
        .last();
    Some(start.unwrap_or(first)..=end.unwrap_or(last))
}

/// Vim のカーソル（Visual では選択の動く端）
fn vim_cursor(vim: &Harness) -> usize {
    vim.vim
        .mode
        .visual()
        .map_or(vim.selection.start, |visual| visual.head)
}

/// `j` `k` で保ちたい列（決めていなければ、Vim のカーソルの列。Visual でも動く端で数える）
fn kept_column_at_cursor(vim: &Harness) -> DisplayColumn {
    vim.vim.memory.desired_column.unwrap_or_else(|| {
        let text = VimText::new(&vim.text);
        let width = vim.vim.settings.shift_width;
        DisplayColumn::At(text.cursor_display_column(vim_cursor(vim), width))
    })
}

/// 次に `key` を打つと、Normal か Visual のモーションの `g^`（オペレータのあとは除く。[`Skip::ScreenLineStartInPlace`]）
fn screen_line_start(vim: &Harness, key: &str) -> bool {
    let pending = &vim.vim.pending;
    key == "^"
        && matches!(vim.vim.mode, Mode::Normal | Mode::Visual(_))
        && pending.operator.is_none()
        && pending.continuation == Some(Continuation::Lead(Lead::G))
}

/// `j` `k` で保ちたい列（決めていなければカーソルの列）
fn remembered_column(vim: &Harness) -> DisplayColumn {
    vim.vim.memory.desired_column.unwrap_or_else(|| {
        let text = VimText::new(&vim.text);
        let width = vim.vim.settings.shift_width;
        DisplayColumn::At(text.cursor_display_column(vim.selection.start, width))
    })
}

/// 次に `key` を打つと、大文字・小文字のオペレータ（`gu` `gU` `g~` と `g?`）が行頭から動かないモーション（`0` `g0`
/// `h`、回数のない `|`、最初の空白でない文字が行頭の `^` `g^`、行頭に着く `gM`、テキストの先頭の `{` `(`）で当たる
/// （それを繰り返す `.` も）。Neovim は空の範囲の終わりを 1 文字戻すので、最初の行では 1 文字、ほかの行では
/// 行全体を変える。zz は何も変えない。オペレータのあとの `v` で排他的な文字単位にしたモーション・テキスト
/// オブジェクトも、行頭から打つか、テキストオブジェクトなら（`g~v~` `g?vip`。行頭から行頭までの空の範囲になり
/// うる）。コメントでない行の行頭からのオペレータのあとの `gc`（`gUgc`）も空の範囲
fn case_operator_at_line_start(vim: &Harness, key: &str) -> bool {
    let pending = &vim.vim.pending;
    if vim.vim.mode != Mode::Normal {
        return false;
    }
    let case_operator = matches!(
        pending.operator,
        Some((
            Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase | Operator::Rot13,
            _
        ))
    );
    if case_operator && pending.force == Some(VisualKind::Char) {
        let cursor = vim.selection.start;
        let text = VimText::new(&vim.text);
        return text.line_range(text.line(cursor)).start == cursor
            || matches!(pending.continuation, Some(Continuation::TextObject(_)));
    }
    // オペレータのあとの `gc` は、コメントの行でなければカーソルの位置の空の範囲
    if case_operator && pending.continuation == Some(Continuation::Lead(Lead::G)) && key == "c" {
        return empty_comment_object_at_line_start(vim);
    }
    // モーションのキー（`g0` などは `g` から）と回数
    let (motion, count) = match (pending.operator, pending.continuation, key) {
        (
            Some((
                Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase | Operator::Rot13,
                operator_count,
            )),
            prefix,
            _,
        ) => {
            let lead = match prefix {
                None => "",
                Some(Continuation::Lead(Lead::G)) => "g",
                Some(_) => return false,
            };
            let count = match (operator_count, pending.count) {
                (None, None) => None,
                (first, second) => Some(first.unwrap_or(1) * second.unwrap_or(1)),
            };
            (format!("{lead}{key}"), count)
        }
        (None, None, ".") => {
            let Some(change) = &vim.vim.memory.last_change else {
                return false;
            };
            let keys: Vec<Option<char>> = change.keys.iter().map(plain_char).collect();
            let case_operator = keys
                .windows(2)
                .any(|pair| matches!(pair, [Some('g'), Some('u' | 'U' | '~' | '?')]));
            if !case_operator {
                return false;
            }
            // オペレータのあとの `v`（上と同じく、テキストオブジェクトなら行頭でなくても）
            let forced = keys
                .windows(3)
                .any(|keys| matches!(keys, [Some('g'), Some('u' | 'U' | '~' | '?'), Some('v')]));
            if forced {
                let cursor = vim.selection.start;
                let text = VimText::new(&vim.text);
                return text.line_range(text.line(cursor)).start == cursor
                    || keys
                        .iter()
                        .rev()
                        .nth(1)
                        .is_some_and(|key| matches!(key, Some('i' | 'a')));
            }
            if keys.ends_with(&[Some('g'), Some('c')]) {
                return empty_comment_object_at_line_start(vim);
            }
            let motion = match keys.as_slice() {
                [.., Some('g'), Some(last @ ('0' | '^' | 'M'))] => format!("g{last}"),
                [.., Some(last)] => last.to_string(),
                _ => return false,
            };
            (motion, pending.count.or_else(|| repeated_count(&keys)))
        }
        _ => return false,
    };
    let cursor = vim.selection.start;
    let text = VimText::new(&vim.text);
    let line = text.line(cursor);
    text.line_range(line).start == cursor
        && match motion.as_str() {
            "0" | "g0" | "h" => true,
            "|" => count.is_none_or(|count| count <= 1),
            "^" | "g^" => text.first_non_blank(line) == cursor,
            "gM" => {
                let tab = vim.vim.settings.shift_width;
                let width = text.display_column(text.line_range(line).end, tab);
                let column = match count {
                    Some(percent @ 1..=100) => width * percent / 100,
                    _ => width / 2,
                };
                text.display_offset(line, DisplayColumn::At(column), tab) == cursor
            }
            "{" | "(" => cursor == 0,
            _ => false,
        }
}

/// テキストが空の 1 行だけか（[`Skip::EmptyText`]。行のないバッファも）: 改行で終わるテキストとして比べる
/// （`ends_with_newline`）なら改行 1 つだけか空、でなければ空（zz は、行のないバッファと空の 1 行を見分けない）
fn one_empty_line(text: &str, ends_with_newline: bool) -> bool {
    text.is_empty() || ends_with_newline && text == "\n"
}

/// 改行で終わるテキストとして比べるときに、空の行を含むテキスト `before` を空にした（[`Skip::EmptyText`]）。
/// Neovim は、消さなかった空の行を 1 つ持つバッファになって保存で改行を 1 つ書くことがあり（行のないテキストに
/// 貼った行をまた消す `ddpdd`）、zz は空のテキストにして何も書かない
fn emptied_with_an_empty_line(before: &str, after: &str) -> bool {
    ends_with_newline()
        && after.is_empty()
        && !one_empty_line(before, true)
        && (before.starts_with('\n') || before.contains("\n\n"))
}

/// 次に `key` を打つと、空の 1 行だけのテキスト（[`one_empty_line`]）で行を消す・変えるオペレータを始める
/// （[`Skip::EmptyText`]。行単位になるかは分からないので、`d` `c` `S` を打ち始めたら比べない）
fn deletes_lines_in_empty_text(vim: &Harness, key: &str) -> bool {
    let pending = &vim.vim.pending;
    // マクロの中の `dd` も（Neovim の行単位の Visual の `@` は、選んだ行ごとに `:normal @` で再生する）
    let plays_macro = pending.continuation == Some(Continuation::Char(CharCommand::Play));
    one_empty_line(vim.text.as_str(), ends_with_newline())
        && (plays_macro
            || vim.vim.mode == Mode::Normal
                && pending.operator.is_none()
                && pending.continuation.is_none()
                && matches!(key, "d" | "c" | "S"))
}

/// 次に `key` を打つと、空の 1 行だけのテキスト（[`one_empty_line`]）で Visual の `p` `P` が、Neovim と違うものを
/// 残す（[`Skip::EmptyText`]）。Neovim は選択を消したあとに行のないバッファなら、貼ったあとの最後の空の行を消す:
/// 行単位の選択に何も貼らないか空の行を 1 つだけ貼ると空の行を 1 つ持つバッファになって、保存すると改行を 1 つ
/// 書き（zz は空のテキストのままで何も書かない）、文字単位・矩形の選択に行を貼ると、zz が残す終わりの空の行がない。
/// 空の 1 行（行のないバッファでない）の行単位の選択に行を貼ると、Neovim は貼った行の後ろに空の行を残す（zz は
/// 残さない。行のないバッファかを zz は見分けないので、行単位の選択にはいつも比べない）
fn visual_put_into_empty_text(vim: &Harness, key: &str) -> bool {
    let Some(visual) = vim.vim.mode.visual() else {
        return false;
    };
    if !one_empty_line(vim.text.as_str(), ends_with_newline()) || !matches!(key, "p" | "P") {
        return false;
    }
    let put = match vim.vim.pending.register {
        Some(RegisterName::BlackHole) => None,
        Some(RegisterName::ReadOnly(name)) => {
            vim.vim
                .memory
                .read_only_register(name, None)
                .map(|text| Register {
                    text,
                    kind: RegisterKind::Charwise,
                })
        }
        Some(RegisterName::Unsupported(_)) => return false,
        name => vim.vim.memory.registers.get(name).cloned(),
    };
    visual.kind == VisualKind::Line || put.is_some_and(|put| put.kind == RegisterKind::Linewise)
}

/// カーソルが行頭にあって、その行がコメントでない（オペレータのあとの `gc` がカーソルの位置の空の範囲になる。
/// 大文字・小文字のオペレータなら [`case_operator_at_line_start`] の癖に当たる）
fn empty_comment_object_at_line_start(vim: &Harness) -> bool {
    let cursor = vim.selection.start;
    let text = VimText::new(&vim.text);
    let line = text.line(cursor);
    text.line_range(line).start == cursor
        && !text
            .line_text(line)
            .trim_start_matches([' ', '\t'])
            .starts_with("//")
}

/// 繰り返す変更のキーにある回数（数字の並びの積。`0` で始まる並びはモーションの `0`、`"` のあとはレジスタ）
fn repeated_count(keys: &[Option<char>]) -> Option<usize> {
    let mut counts = Vec::new();
    let mut digits = String::new();
    let mut previous = None;
    for &key in keys {
        match key {
            Some(digit @ '0'..='9')
                if previous != Some(Some('"')) && (digit != '0' || !digits.is_empty()) =>
            {
                digits.push(digit);
            }
            _ if !digits.is_empty() => counts.push(std::mem::take(&mut digits)),
            _ => {}
        }
        previous = Some(key);
    }
    if !digits.is_empty() {
        counts.push(digits);
    }
    (!counts.is_empty()).then(|| {
        counts
            .iter()
            .map(|count| count.parse::<usize>().unwrap_or(1))
            .product()
    })
}

/// 矩形の Visual で、矩形の行に全角の文字がある（zz は矩形の列を書記素の数で数え、Neovim は見た目の列で
/// 数えるので、選ぶ文字が違う）。オペレータのあとの `Ctrl-V` で矩形にするときも
fn block_over_wide_characters(vim: &Harness) -> bool {
    // オペレータのあとの `Ctrl-V` で矩形にするなら、どこまで届くか分からないのでテキスト全体を見る
    let forced = match &vim.vim.mode {
        Mode::CommandLine(line) => line.force == Some(VisualKind::Block),
        _ => vim.vim.pending.force == Some(VisualKind::Block),
    };
    if forced {
        return vim
            .text
            .as_str()
            .chars()
            .any(|ch| unicode_width::UnicodeWidthChar::width(ch) == Some(2));
    }
    let Some(visual) = vim.vim.mode.visual() else {
        return false;
    };
    if visual.kind != VisualKind::Block {
        return false;
    }
    let text = VimText::new(&vim.text);
    let lines = text.line_range(text.line(visual.lower())).start
        ..text.line_range(text.line(visual.upper())).end;
    vim.text.as_str()[lines]
        .chars()
        .any(|ch| unicode_width::UnicodeWidthChar::width(ch) == Some(2))
}

/// 次に `key` を打つと、括弧のテキストオブジェクトが次の行より後ろの組を選ぶかもしれない（Neovim は選び、
/// zz は同じ行までしか探さない）: `di(` などの `(`、またはそれを繰り返す `.` で、カーソルを囲む組も同じ行の
/// 後ろの組もなく（回数を付けたら、その数だけ外側・後ろの組がなく）、次の行より後ろに組がある。選択が 1 文字
/// より広い Visual では、カーソルの代わりに選択の前の端から探す
fn bracket_object_past_the_line(vim: &Harness, key: &str) -> bool {
    let object = object_about_to_be_selected(vim, key).map(|(_, object)| object);
    let (open, close) = match object {
        Some('(' | ')' | 'b') => ('(', ')'),
        Some('[' | ']') => ('[', ']'),
        Some('{' | '}' | 'B') => ('{', '}'),
        Some('<' | '>') => ('<', '>'),
        _ => return false,
    };
    let visual = vim.vim.mode.visual();
    let cursor = visual.map_or(vim.selection.start, |visual| visual.head);
    let text = VimText::new(&vim.text);
    let count = object_count(vim, key);
    let found = match visual {
        Some(visual) if visual.anchor != visual.head => text
            .visual_bracket_pair(visual.lower(), open, close, count)
            .is_some(),
        _ => text
            .counted_bracket_pair(cursor, open, close, count)
            .is_some(),
    };
    if found {
        return false;
    }
    let cursor = visual.map_or(cursor, Visual::lower);
    let line_end = text.line_range(text.line(cursor)).end;
    vim.text.as_str()[line_end..]
        .find(open)
        .is_some_and(|at| text.bracket_pair(line_end + at, open, close).is_some())
}

/// 次に `key` を打つと選ぶテキストオブジェクトに付く回数: `d2i(` などのオペレータと前の回数をかけたもの。
/// 繰り返す `.` なら、`.` の回数か、直前の変更の頭の回数
fn object_count(vim: &Harness, key: &str) -> usize {
    let pending = &vim.vim.pending;
    let operator_count = pending.operator.and_then(|(_, count)| count);
    if key != "." || pending.continuation.is_some() {
        return operator_count.unwrap_or(1) * pending.count.unwrap_or(1);
    }
    pending.count.unwrap_or_else(|| {
        let keys = vim
            .vim
            .memory
            .last_change
            .as_ref()
            .map(|change| &change.keys);
        let digits: String = keys
            .into_iter()
            .flatten()
            .map_while(|key| plain_char(key).filter(char::is_ascii_digit))
            .collect();
        digits.parse().unwrap_or(1)
    })
}

/// 直前の変更（`.` で繰り返すもの）でオペレータのあとに選んだテキストオブジェクトの `i` `a` と文字
/// （`d2iw` `gUa(` の `('i', 'w')` `('a', '(')`）
fn repeated_object(vim: &Harness) -> Option<(char, char)> {
    let change = vim.vim.memory.last_change.as_ref()?;
    change.keys.windows(3).find_map(|keys| {
        let [before, scope, object] = keys else {
            return None;
        };
        let (before, scope) = (plain_char(before)?, plain_char(scope)?);
        // オペレータか回数のあと（オペレータのあとの `v` `V` で形を決めたものも）
        let after_operator = matches!(
            before,
            'd' | 'c' | 'y' | '>' | '<' | 'u' | 'U' | '~' | '?' | 'v' | 'V'
        ) || before.is_ascii_digit();
        (after_operator && matches!(scope, 'i' | 'a')).then_some((scope, plain_char(object)?))
    })
}

/// 次に `key` を打つと選ぶテキストオブジェクトの `i` `a` と文字: `di` などのあとの文字か、それを繰り返す `.`
fn object_about_to_be_selected(vim: &Harness, key: &str) -> Option<(char, char)> {
    let pending = &vim.vim.pending;
    match pending.continuation {
        Some(Continuation::TextObject(scope)) => {
            let scope = if scope == Scope::Inner { 'i' } else { 'a' };
            Some((scope, key.chars().next()?))
        }
        None if key == "." && pending.operator.is_none() && vim.vim.mode == Mode::Normal => {
            repeated_object(vim)
        }
        _ => None,
    }
}

/// 次に `key` を打つと、`aw` `aW` が次の行へ広がるかもしれない（Neovim は広げ、zz は行の中にとどめる。
/// 空の行の `daw`、空白だけの行の `caw` `>aw` など）: カーソルから行末まで空白だけ（空の行も）。選択が 1 文字より
/// 広い Visual で重ねるときは、Neovim と同じく行をまたいで広げる
fn around_word_past_the_line(vim: &Harness, key: &str) -> bool {
    if !matches!(
        object_about_to_be_selected(vim, key),
        Some(('a', 'w' | 'W'))
    ) {
        return false;
    }
    let visual = vim.vim.mode.visual();
    if visual.is_some_and(|visual| visual.anchor != visual.head) {
        return false;
    }
    let cursor = visual.map_or(vim.selection.start, |visual| visual.head);
    let text = VimText::new(&vim.text);
    let line_end = text.line_range(text.line(cursor)).end;
    vim.text.as_str()[cursor.min(line_end)..line_end]
        .trim_matches([' ', '\t'])
        .is_empty()
}

/// 次に `key` を打つと、テキストの最後の行が空で、その上にカーソルがあるときの `iw` `iW` になる: Neovim は後ろへ
/// 広げられないので前の行の最後の文字まで戻って選ぶ（`ab` と空の行で `diw` が `a` にする）。zz は空の行だけを選ぶ。
/// 最後の行は zz の数え方で見る（改行で終わるテキストなら、最後の改行の前の行）
fn inner_word_on_empty_last_line(vim: &Harness, key: &str) -> bool {
    if !matches!(
        object_about_to_be_selected(vim, key),
        Some(('i', 'w' | 'W'))
    ) {
        return false;
    }
    let cursor = vim
        .vim
        .mode
        .visual()
        .map_or(vim.selection.start, |visual| visual.head);
    let text = VimText::at_cursor(&vim.text, cursor, vim.vim.remembers_trailing_line());
    let line = text.line(cursor);
    line > 0 && line == text.last_line() && text.line_range(line).is_empty()
}

/// 次に `key` を打つと、文のモーション・テキストオブジェクト（`(` `)` `is` `as`、`(` `)` を含む変更を繰り返す
/// `.` も）が当たり、テキストに全角の `。` `！` `？` がある（zz は文の終わりの記号とし、Neovim はしない。後ろに
/// 空白や行末が続いても、文の終わりかどうかが違う）
fn wide_sentence_end(vim: &Harness, key: &str) -> bool {
    let pending = &vim.vim.pending;
    let normal = matches!(vim.vim.mode, Mode::Normal | Mode::Visual(_));
    let motion = normal && pending.continuation.is_none() && matches!(key, "(" | ")");
    let repeated = key == "."
        && normal
        && vim.vim.memory.last_change.as_ref().is_some_and(|change| {
            change
                .keys
                .iter()
                .any(|input| matches!(plain_char(input), Some('(' | ')')))
        });
    let object = matches!(object_about_to_be_selected(vim, key), Some((_, 's')));
    (motion || repeated || object) && vim.text.as_str().contains(['。', '！', '？'])
}

/// 次に `key` を打つと、ASCII でない語の文字（全角の英字・漢字・かななど）がある行で Normal の `*` `#` になる
/// （[`Skip::WideWordStar`]。オペレータのあとも。`g*` `g#` と Visual の `*` `#` は境目を付けないので比べる）。
/// カーソルの語にあるかは見ないが、外しすぎても困らない
fn wide_word_star(vim: &Harness, key: &str) -> bool {
    if vim.vim.mode != Mode::Normal
        || vim.vim.pending.continuation.is_some()
        || !matches!(key, "*" | "#")
    {
        return false;
    }
    let text = VimText::new(&vim.text);
    let line = text.line_range(text.line(vim.selection.start));
    vim.text.as_str()[line]
        .chars()
        .any(|ch| !ch.is_ascii() && ch.is_alphanumeric())
}

/// 修飾キーのない文字のキー
fn plain_char(input: &KeyInput) -> Option<char> {
    match (input.key, input.modifier) {
        (Key::Char(ch), Modifier::None) => Some(ch),
        _ => None,
    }
}

/// 次に `key` を打つと、最後の行で 3 行以上をつなごうとする `J` `gJ`（それを繰り返す `.` も）になる:
/// Neovim はつなぐ行がないまま行頭へ動く（`2J` は何もしない）。zz は `2J` と同じく何もしない
fn joins_from_the_last_line(vim: &Harness, key: &str) -> bool {
    let pending = &vim.vim.pending;
    if vim.vim.mode != Mode::Normal || pending.operator.is_some() {
        return false;
    }
    let count = match (pending.continuation, key) {
        (None | Some(Continuation::Lead(Lead::G)), "J") => pending.count,
        (None, ".") => {
            let Some(change) = &vim.vim.memory.last_change else {
                return false;
            };
            let keys: Vec<Option<char>> = change.keys.iter().map(plain_char).collect();
            let digits = keys
                .iter()
                .take_while(|ch| ch.is_some_and(|ch| ch.is_ascii_digit()))
                .count();
            if !matches!(keys[digits..], [Some('J')] | [Some('g'), Some('J')]) {
                return false;
            }
            let recorded: String = keys[..digits].iter().flatten().collect();
            pending.count.or_else(|| recorded.parse().ok())
        }
        _ => return false,
    };
    let text = VimText::at_cursor(
        &vim.text,
        vim.selection.start,
        vim.vim.remembers_trailing_line(),
    );
    count.is_some_and(|count| count >= 3) && text.line(vim.selection.start) == text.last_line()
}

/// 次に `key` を打つと、矩形選択の `p` `P` で矩形が行末を越える（`$` で選んだか、矩形の右端に届かない行が
/// ある）か、Normal モードの `p` `P` で行によって幅の違う矩形（`$` でヤンクした矩形など）を貼る。
/// `rp` の `p` なども数えるが、外しすぎても困らない
fn block_put_past_line_end(vim: &Harness, key: &str) -> bool {
    if !matches!(key, "p" | "P") {
        return false;
    }
    let Some(visual) = vim.vim.mode.visual() else {
        return matches!(vim.vim.mode, Mode::Normal)
            && vim
                .vim
                .memory
                .registers
                .get(vim.vim.pending.register)
                .is_some_and(|register| {
                    // `$` でヤンクした矩形では、矩形の左端に届かない行が、ほかのどの行より広い空白になる
                    let widest = |spaces: bool| {
                        register
                            .text
                            .split('\n')
                            .filter(|piece| {
                                (!piece.is_empty() && piece.chars().all(|c| c == ' ')) == spaces
                            })
                            .map(|piece| piece.chars().count())
                            .max()
                    };
                    register.kind == RegisterKind::Blockwise && widest(true) > widest(false)
                });
    };
    if visual.kind != VisualKind::Block {
        return false;
    }
    if vim.vim.memory.desired_column == Some(DisplayColumn::End) {
        return true;
    }
    let text = VimText::new(&vim.text);
    let right = text.column(visual.anchor).max(text.column(visual.head));
    (text.line(visual.lower())..=text.line(visual.upper())).any(|line| {
        let range = text.line_range(line);
        vim.text.as_str()[range].chars().count() <= right
    })
}

/// 次に `key` を打つと、Visual モードの `p` `P` で、空のレジスタ（何も取らなかったヤンクのあとも）か `"_` を貼る
/// （[`Skip::EmptyRegisterVisualPut`]）。まだ何も入力していない `".` は、行単位の選択に貼るときだけ（文字単位・
/// 矩形なら、Neovim も選択を残す）。`rp` の `p` なども数えるが、外しすぎても困らない
fn empty_register_visual_put(vim: &Harness, key: &str) -> bool {
    let Some(visual) = vim.vim.mode.visual() else {
        return false;
    };
    if !matches!(key, "p" | "P") {
        return false;
    }
    match vim.vim.pending.register {
        Some(RegisterName::BlackHole) => true,
        Some(RegisterName::ReadOnly('.')) => {
            visual.kind == VisualKind::Line && vim.vim.memory.last_inserted.is_none()
        }
        Some(RegisterName::ReadOnly(_) | RegisterName::Unsupported(_)) => false,
        name => vim
            .vim
            .memory
            .registers
            .get(name)
            .is_none_or(|register| register.text.is_empty()),
    }
}

/// 次に `key` を打つと、Insert モードの `Ctrl-R` が行か矩形を貼って、Neovim と違ってよいものになる
/// （[`Skip::RegisterPutInInsert`]）: 矩形を貼る、`o` の直後の字下げに何も打っていない行か回数付きの入力で行を
/// 貼る、矩形の `c` の中で何行かを入れる、行か矩形を貼った入力を回数付きの `.` で繰り返す
fn register_put_in_insert(vim: &Harness, key: &str) -> bool {
    match &vim.vim.mode {
        Mode::Insert(insert) => {
            let Some(how) = insert.register else {
                return false;
            };
            let mut chars = key.chars();
            let (Some(name), None) = (chars.next(), chars.next()) else {
                return false;
            };
            // 矩形の `c` の中で何行かを入れる（打っても貼っても）
            let block_change = matches!(&insert.on_leave, OnLeave::ReplicateBlock(block) if block.leave_at.is_none())
                && RegisterName::parse(name)
                    .and_then(|name| vim.vim.memory.registers.get(Some(name)))
                    .is_some_and(|register| register.text.trim_end_matches('\n').contains('\n'));
            block_change
                || put_kind(vim, how, name).is_some_and(|kind| match kind {
                    RegisterKind::Blockwise => true,
                    RegisterKind::Linewise => {
                        insert.on_leave == OnLeave::StripAutoIndent || insert.repeat.is_some()
                    }
                    RegisterKind::Charwise => false,
                })
        }
        Mode::Normal => {
            let pending = &vim.vim.pending;
            key == "."
                && pending.count.is_some()
                && pending.operator.is_none()
                && pending.continuation.is_none()
                && vim.vim.memory.last_change.as_ref().is_some_and(|change| {
                    // 貼るキーは `Ctrl-R`（`Ctrl-O` `Ctrl-P`）と名前。名前は今のレジスタで見る
                    change.pieces.iter().any(|piece| match piece {
                        ReplayStep::Key(KeyInput {
                            key: Key::Char(name),
                            modifier: Modifier::None,
                            ..
                        }) => put_kind(vim, RegisterInsert::NoIndent, *name)
                            .is_some_and(|kind| kind != RegisterKind::Charwise),
                        _ => false,
                    })
                })
        }
        _ => false,
    }
}

/// 次に `key` を打つと、引用符のテキストオブジェクトを 2 つの文字列の間で当てる（[`Skip::QuoteBetweenStrings`]）:
/// カーソルが引用符の上になく、その前に（行頭から数えて。`\` のあとの引用符は数えない）偶数個の引用符があり、
/// 後ろにも引用符がある。選択が 1 文字より広い Visual で重ねるときは除く（Neovim も行頭から組む）
fn quote_between_strings(vim: &Harness, key: &str) -> bool {
    let mut chars = key.chars();
    let (Some(Continuation::TextObject(_)), Some(quote @ ('"' | '\'' | '`')), None) =
        (vim.vim.pending.continuation, chars.next(), chars.next())
    else {
        return false;
    };
    let cursor = match vim.vim.mode.visual() {
        Some(visual) if visual.anchor != visual.head => return false,
        Some(visual) => visual.head,
        None => vim.selection.start,
    };
    let text = VimText::new(&vim.text);
    let line = text.line_range(text.line(cursor));
    let column = cursor - line.start;
    let (mut before, mut after) = (0_usize, 0_usize);
    let mut escaped = false;
    for (index, ch) in vim.text.as_str()[line].char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            match index.cmp(&column) {
                std::cmp::Ordering::Less => before += 1,
                std::cmp::Ordering::Equal => return false,
                std::cmp::Ordering::Greater => after += 1,
            }
        }
    }
    before > 0 && before.is_multiple_of(2) && after > 0
}

/// 次に `key` を打つと、選択が 1 文字より広い Visual で、後ろの端の ASCII でない文字のすぐ後ろが引用符のときに、
/// 引用符のテキストオブジェクトを重ねる（[`Skip::WideQuoteInside`]）
fn wide_quote_inside(vim: &Harness, key: &str) -> bool {
    let mut chars = key.chars();
    let (Some(Continuation::TextObject(_)), Some(quote @ ('"' | '\'' | '`')), None, Some(visual)) = (
        vim.vim.pending.continuation,
        chars.next(),
        chars.next(),
        vim.vim.mode.visual(),
    ) else {
        return false;
    };
    let text = VimText::new(&vim.text);
    let upper = visual.upper();
    visual.anchor != visual.head
        && text.char_at(upper).is_some_and(|ch| !ch.is_ascii())
        && text.char_at(text.next(upper)) == Some(quote)
}

/// 次に `key` を打つと、Insert モードの `Ctrl-T` `Ctrl-D` を回数付きの入力か矩形の挿入の中で打つか、それを含む
/// 入力を回数付きの `.` で繰り返す（[`Skip::CountedInsertShift`]。Neovim は回数の分だけ打ち直してずらす）
fn counted_insert_shift(vim: &Harness, key: &str) -> bool {
    match &vim.vim.mode {
        Mode::Insert(insert) => {
            matches!(key, "<C-t>" | "<C-d>")
                && insert.register.is_none()
                && (insert.repeat.is_some()
                    || matches!(insert.on_leave, OnLeave::ReplicateBlock(_)))
        }
        Mode::Normal => {
            let pending = &vim.vim.pending;
            key == "."
                && pending.count.is_some()
                && pending.operator.is_none()
                && pending.continuation.is_none()
                && vim.vim.memory.last_change.as_ref().is_some_and(|change| {
                    change.pieces.iter().any(|piece| {
                        matches!(
                            piece,
                            ReplayStep::Key(KeyInput {
                                key: Key::Char('t' | 'd'),
                                modifier: Modifier::Control,
                                ..
                            })
                        )
                    })
                })
        }
        _ => false,
    }
}

/// Insert モードの `Ctrl-R`（入れ方 `how`）でレジスタ `name` を打たずに貼るなら、その形
fn put_kind(vim: &Harness, how: RegisterInsert, name: char) -> Option<RegisterKind> {
    let name = RegisterName::parse(name)?;
    let register = vim.vim.memory.registers.get(Some(name))?;
    (!register.text.is_empty() && how.puts(name, register)).then_some(register.kind)
}

/// 置換モードで、違ってよいと決めたものになるキー:
/// - `r` のあとの `R` で消すキー（[`Skip::ReplaceAfterChar`]。Neovim は `r` の replace stack を、あいだに
///   別の変更があっても残していて、打っていない文字を変える）
/// - 行頭から前の行へ戻った `Ctrl-W` `Ctrl-U` のすぐあとの消すキーと、空白だけの行へ戻る消すキー（`Ctrl-W`
///   `Ctrl-U` か、それを打ったあとの Backspace）（[`Skip::WordEraseCombination`]。Neovim は前の行へ戻ると
///   replace stack がずれ、そのあとに消すと元の文字や空白だけの行の扱いが変わる。前の行へ戻るキーそのものと、
///   Backspace だけで戻るのは比べる）。回数が 3 以上の置換モード（`3R`）で `Ctrl-W` `Ctrl-U` を打ってから抜ける Esc も
///   （どちらも抜けるときに打ったキーを打ち直し、2 回目の打ち直しの `Ctrl-W` `Ctrl-U` が前の行へ戻ったあとの消すキーで
///   違う。差分テストの seed 7 で見つけた `3R<C-u><Tab><BS><Esc>`。回数が 2 の形は比べて同じ）
fn replace_quirk(vim: &Harness, key: &str, typed: Typed) -> Option<Skip> {
    let erases = erases(key);
    let count = match &vim.vim.mode {
        Mode::Replace(replace) => replace.count,
        _ => 1,
    };
    let word_erased = typed.replace.erased == Erased::Words;
    if key == "<Esc>" && count > 2 && word_erased {
        return Some(Skip::WordEraseCombination);
    }
    if key == "<Esc>" && count > 1 && typed.replace.line_break == LineBreak::TakenBack {
        return Some(Skip::CountedReplaceLineJoin);
    }
    if erases && typed.replaced_char {
        Some(Skip::ReplaceAfterChar)
    } else if erases
        && (typed.replace.word_erase_back
            || back_to_blank_line(vim) && (key != "<BS>" || word_erased))
    {
        Some(Skip::WordEraseCombination)
    } else {
        None
    }
}

/// 置換モードで消すキー（Backspace・`Ctrl-W`・`Ctrl-U`）
fn erases(key: &str) -> bool {
    matches!(key, "<BS>" | "<C-w>" | "<C-u>")
}

/// カーソルが 2 行目から後ろの行頭にある（消すキーで前の行へ戻る）
fn back_to_line_above(vim: &Harness) -> bool {
    let text = VimText::new(&vim.text);
    let cursor = vim.selection.start;
    let line = text.line(cursor);
    line > 0 && text.line_range(line).start == cursor
}

/// カーソルが行頭にあり、前の行が空白だけ（空も。消すキーで空白だけの行へ戻る）
fn back_to_blank_line(vim: &Harness) -> bool {
    let text = VimText::new(&vim.text);
    let line = text.line(vim.selection.start);
    back_to_line_above(vim) && text.indent_end(line - 1) == text.line_range(line - 1).end
}

/// 次に `key` を打つと `c` をするかもしれない: オペレータの `c` の続きのキー・`c` `s` `C` そのもの・`.`
/// （消すものがなかったかは、打ったあとに [`changed_nothing`] で確かめる）
fn may_change(vim: &Harness, key: &str) -> bool {
    if !matches!(vim.vim.mode, Mode::Normal | Mode::Visual(_)) {
        return false;
    }
    let pending = &vim.vim.pending;
    matches!(pending.operator, Some((Operator::Change, _)))
        || (pending.continuation.is_none() && matches!(key, "c" | "s" | "C" | "."))
}

/// 打った `key` が、消すものがない `c` だった（違ってよいと決めた操作。そのあとに貼ると [`Skip::ChangedNothing`]）:
/// レジスタを変えずに、テキストを変えないまま Insert モードに入った。`.` は入力まで繰り返して抜けるので、繰り返したのが `c` で、
/// レジスタが変わらなかったこと（`"_c` も数えるが、外しすぎても困らない）
fn changed_nothing(vim: &Harness, key: &str, text: &str, registers: &Registers) -> bool {
    if vim.vim.memory.registers != *registers {
        return false;
    }
    if key == "." {
        return vim.vim.memory.last_change.as_ref().is_some_and(|change| {
            change
                .keys
                .iter()
                .any(|input| matches!(input.key, Key::Char('c' | 's' | 'C')))
        });
    }
    matches!(vim.vim.mode, Mode::Insert(_)) && vim.text.as_str() == text
}

/// 次に `key` を打つと貼る（Normal と Visual の `p` `P` `gp` `gP`。`"a` などは前置きなので、そのあとの `p` `P`）
fn pastes(vim: &Harness, key: &str) -> bool {
    match &vim.vim.mode {
        // Insert モードの `Ctrl-R` のあとのレジスタの名前
        Mode::Insert(insert) => insert.register.is_some(),
        Mode::Normal | Mode::Visual(_) => {
            matches!(
                vim.vim.pending.continuation,
                None | Some(Continuation::Lead(Lead::G))
            ) && vim.vim.pending.operator.is_none()
                && matches!(key, "p" | "P")
        }
        _ => false,
    }
}

/// 次に `key` を打つと、最後に入力したもの（`".`）を入れる: `".p` `".gP` など、Insert モードの `Ctrl-R .`
/// 次に `key` を打つと、改行を含む入力（Insert モードの `Ctrl-R` で打ったように入れたもの）を `.` か `".` で
/// 繰り返す（[`Skip::LineBreakRetyped`]。差分テストは Insert モードで Enter を打たないので、入力の改行は
/// `Ctrl-R` で入れたもの）
fn line_break_retyped(vim: &Harness, key: &str) -> bool {
    let has_line_break = |pieces: &[ReplayStep], text: &str| {
        text.contains('\n')
            || pieces
                .iter()
                .any(|piece| matches!(piece, ReplayStep::Typed(typed) if typed.contains('\n')))
    };
    let memory = &vim.vim.memory;
    if reads_last_inserted(vim, key) {
        return memory
            .last_inserted
            .as_ref()
            .is_some_and(|inserted| has_line_break(&inserted.pieces, &inserted.text));
    }
    let pending = &vim.vim.pending;
    matches!(vim.vim.mode, Mode::Normal)
        && key == "."
        && pending.operator.is_none()
        && pending.continuation.is_none()
        && memory.last_change.as_ref().is_some_and(|change| {
            has_line_break(
                &change.pieces,
                change.inserted.as_deref().unwrap_or_default(),
            )
        })
}

fn reads_last_inserted(vim: &Harness, key: &str) -> bool {
    match &vim.vim.mode {
        Mode::Insert(insert) => insert.register.is_some() && key == ".",
        _ => pastes(vim, key) && vim.vim.pending.register == Some(RegisterName::ReadOnly('.')),
    }
}

/// Neovim と違えば（違ってよいと決めた操作をしたなら比べない）、両方の結果
fn differs(case: &Case, dir: &Path) -> Option<(Outcome, Option<Outcome>)> {
    differs_from(case, run_nvim(case, dir)?)
}

/// zz が Neovim の結果 `expected` と違えば（違ってよいと決めた操作をしたなら比べない）、両方の結果
fn differs_from(case: &Case, expected: Outcome) -> Option<(Outcome, Option<Outcome>)> {
    compare(case, expected).ok().flatten()
}

/// zz を動かして Neovim の結果 `expected` と比べる。違えば両方の結果。違ってよいと決めた操作をしたなら、
/// 比べずにその見分け（`Err`）。ただし何も変えない段まで戻した例（[`Skip::EmptyUndoStep`]）は、Neovim が戻す段が
/// 1 つずれても、zz に戻す段がなくなって同じテキストとカーソルに終わることが多いので、違ったときだけ比べない
fn compare(case: &Case, expected: Outcome) -> Result<Option<(Outcome, Option<Outcome>)>, Skip> {
    let actual = match run_zz_noting(case) {
        Some((outcome, Some(Skip::EmptyUndoStep))) if outcome == expected => return Ok(None),
        Some((_, Some(skip))) => return Err(skip),
        actual => actual.map(|(outcome, _)| outcome),
    };
    Ok((actual.as_ref() != Some(&expected)).then_some((expected, actual)))
}

/// 1 つ小さくした例（コマンド・カーソルのない行・行の最後の語を 1 つ外す）
fn smaller(case: &Case) -> Vec<Case> {
    let mut out = Vec::new();
    if case.commands.len() > 1 {
        for index in 0..case.commands.len() {
            let mut smaller = case.clone();
            smaller.commands.remove(index);
            out.push(smaller);
        }
    }
    for index in 0..case.lines.len() {
        if index != case.cursor.0 {
            let mut smaller = case.clone();
            smaller.lines.remove(index);
            if index < smaller.cursor.0 {
                smaller.cursor.0 -= 1;
            }
            out.push(smaller);
        }
    }
    for index in 0..case.lines.len() {
        let Some(space) = case.lines[index].rfind(' ') else {
            continue;
        };
        let mut smaller = case.clone();
        smaller.lines[index].truncate(space);
        let fits = index != case.cursor.0 || case.cursor.1 < space || case.cursor.1 == 0;
        if fits {
            out.push(smaller);
        }
    }
    // 最後の行が空の例は作らない（モジュールの説明）
    out.retain(|case| !(case.lines.len() > 1 && case.lines.last().is_some_and(String::is_empty)));
    out
}

fn shrink(mut case: Case, dir: &Path) -> Case {
    while let Some(next) = smaller(&case)
        .into_iter()
        .find(|candidate| differs(candidate, dir).is_some())
    {
        case = next;
    }
    case
}

/// 指定した 1 つの例を両方で動かして見せる
fn compare_one(marked: &str, keys: &str, dir: &Path) {
    let case = Case::from_marked(marked, keys);
    let vim = run_nvim(&case, dir).map_or_else(|| "（止まった）".to_string(), |vim| vim.marked());
    let zz = run_zz(&case).map_or_else(|| "（落ちた）".to_string(), |zz| zz.marked());
    println!(
        "keys {keys:?}\n  before {:?}\n  nvim   {vim:?}\n  zz     {zz:?}",
        case.marked()
    );
}

fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// 比べないのは、消すものがない `c` をしたあとに貼った例だけ（Neovim は要らない）
#[test]
fn only_pastes_after_changes_with_nothing_to_delete_are_skipped() {
    // 2 行目（空の行）から始める
    let skipped = |keys: &str| {
        let case = Case {
            lines: vec!["ab".to_string(), String::new(), "cd".to_string()],
            cursor: (1, 0),
            commands: vec![keys.to_string()],
            input: Input::Fed,
        };
        run_zz_noting(&case).and_then(|(_, known)| known).is_some()
    };
    for keys in [
        "CZ<Esc>p",
        "ciwZ<Esc>p",
        "<C-v>cZ<Esc>p",
        "<C-v>sZ<Esc>p",
        "<C-v>CZ<Esc>p",
        "kclZ<Esc>j.p",
    ] {
        assert!(skipped(keys), "{keys}");
    }
    // 貼らなければ比べる。消したものがある `c`・行単位の `c`・2 行以上の矩形・Insert モードに入るほかのキーも比べる
    for keys in [
        "CZ<Esc>",
        "ciwZ<Esc>",
        "<C-v>cZ<Esc>",
        "kclZ<Esc>p",
        "kclZ<Esc>.p",
        "ccZ<Esc>p",
        "SZ<Esc>p",
        "<C-v>jcZ<Esc>p",
        "iZ<Esc>p",
        "AZ<Esc>.p",
    ] {
        assert!(!skipped(keys), "{keys}");
    }
}

/// Visual モードで空のレジスタを貼るのは比べない。まだ何も入力していない `".` は、行単位の選択に貼るときだけ
/// （文字単位・矩形なら、Neovim も選択を残す）
#[test]
fn only_empty_registers_put_over_a_selection_are_skipped() {
    let empty_put = Some(Skip::EmptyRegisterVisualPut);
    for (marked, keys, skip) in [
        ("|\nabc", "Yjvlp", empty_put),
        ("a|b\ncd", "V\"_p", empty_put),
        ("a|b\ncd", "V\".p", empty_put),
        ("a|b\ncd", "Vj\".gP", empty_put),
        ("a|b\ncd", "v\".p", None),
        ("a|b\ncd", "<C-v>j\".p", None),
        ("a|b\ncd", "ix<Esc>V\".p", None),
        ("a|b\ncd", "yyjVp", None),
    ] {
        assert_eq!(skipped(marked, keys), skip, "{marked:?} {keys:?}");
    }
}

/// 空の 1 行だけのテキスト（[`Skip::EmptyText`]）: 改行で終わるテキストとして比べるなら改行 1 つ、でなければ空
/// （zz は、行のないバッファと空の 1 行を見分けない）
#[test]
fn one_empty_line_depends_on_the_final_newline() {
    assert!(one_empty_line("", false));
    assert!(one_empty_line("", true));
    assert!(one_empty_line("\n", true));
    assert!(!one_empty_line("\n", false));
    assert!(!one_empty_line("\n\n", true));
    assert!(!one_empty_line(" ", false));
}

/// `run_zz_noting` で、違ってよいと決めた操作をしたので比べない例なら、その見分け
fn skipped(marked: &str, keys: &str) -> Option<Skip> {
    run_zz_noting(&Case::from_marked(marked, keys)).and_then(|(_, known)| known)
}

/// [`Skip`] のどの変種にも、zz で動かすとその変種で比べなくなる例がある（Neovim は要らない）
#[test]
fn every_skip_has_a_case() {
    for &skip in Skip::ALL {
        let (marked, keys) = match skip {
            Skip::BlockPutPastLineEnd => ("|ab\nc\nde", "$<C-v>jjp"),
            Skip::BlockOverWideCharacters => ("|ab\nテスト", "<C-v>jd"),
            Skip::CaseOperatorAtLineStart => ("|abc", "gU0"),
            Skip::BackwardsExRange => ("a|b", ":2,$><CR>"),
            Skip::FailedMotion => ("|a\nbcd", "$bj"),
            Skip::ReplaceAfterChar => ("|abc", "rQlRZ<BS><BS>"),
            Skip::WordEraseCombination => (" | ", "R<CR><C-w><BS>"),
            Skip::CountedReplaceLineJoin => ("  |abc", "3R<CR><BS><BS><Esc>"),
            Skip::ScreenLineStartInPlace => ("  |ab\n0123", "g^j"),
            Skip::ShiftCommandColumn => ("  a|bc", ":<<CR>"),
            Skip::ChangedNothing => ("|\nab", "CZ<Esc>p"),
            Skip::BracketObjectPastTheLine => ("|x\n(a)", "di("),
            Skip::AroundWordPastTheLine => ("|  \nfoo", "daw"),
            Skip::JoinFromLastLine => ("a|b", "3J"),
            Skip::InnerWordOnEmptyLastLine => ("ab\n|", "diw"),
            Skip::RegisterPutInInsert => ("|a\nb", "<C-v>jy$a<C-r>0<Esc>"),
            Skip::CountedInsertShift => ("|ab", "3A<C-t>Z<Esc>"),
            Skip::QuoteBetweenStrings => ("\"a\" |b \"c\"", "di\""),
            Skip::WideQuoteInside => ("\"|あい\"", "vi\"i\""),
            Skip::ReplaceKeysRetyped => ("a|bc", "R<BS>Z<Esc>\".p"),
            Skip::MappingAfterFailure => ("a|bc\nd", "t(gcc"),
            Skip::EmptyText => ("a|b", "ddS<C-r>1<Esc>"),
            Skip::LineBreakRetyped => ("  ab\n|cd", "kyyjI<C-r>\"<Esc>gg."),
            Skip::StarRightAfterFind => ("|ab ab", "vfb*"),
            Skip::WideSentenceEnd => ("|テスト。foo", ")"),
            Skip::WideWordStar => ("|ｏ ｆｏ", "*"),
            Skip::EmptyRegisterVisualPut => ("|\nabc", "Yjvlp"),
            Skip::MarkMovedByEdit => ("|a\nb", "Gdd''"),
            Skip::EmptyUndoStep => ("|ab", "<<u"),
            Skip::EmptyLastLineRewound => ("|ab", "] u<C-r>"),
            Skip::ControlAfterPrefix => ("a|bc", "xuZ<C-r>"),
            Skip::MainCursorChangedNothing => ("|!a\nbc", "jQk~"),
            Skip::CursorsReachEachOther => ("  foo b|ar\n ", "0QwQdd"),
        };
        assert_eq!(skipped(marked, keys), Some(skip), "{marked:?} {keys:?}");
    }
}

/// テキストを変えなかった変更（マクロも）か、置換モードで何も変えない消すキーで Neovim が作った段まで `u` で戻すときだけ
/// 比べない（変えた変更や、Insert モードに入って何も変えずに抜けたものは比べる。そのあとの変更を戻すだけなら比べる）
#[test]
fn only_undo_after_unchanged_edits_is_skipped() {
    for (marked, keys) in [
        ("|ab", "<<u"),
        ("|ab", "<<xuu"),
        ("|ab", "<<x2u"),
        ("|    ab", "<<<<u"),
        ("|ab\ncd", "Vjuu"),
        ("|    ab", "<<.u"),
        ("|ab", "qqrbq@qu"),
        ("|1", "ix<C-o>~<Esc>u"),
        ("a|b", "R<BS>Z<Esc>u"),
        ("ab |cd", "RZ<C-w><C-w>Y<Esc>u"),
        // 数のない `Ctrl-A` `Ctrl-X`（Visual モードでも）
        ("|ab", "<C-a>u"),
        ("|ab", "vg<C-x>u"),
        ("|ab", "xV<C-a>uu"),
        // Ex の `:>`（空の行）・`:<`（字下げのない行）。印の範囲や空白のあとでも
        ("|\nab", ":><CR>u"),
        ("|ab", ":<<CR>Gu"),
        ("|ab\ncd", ":%<<CR>u"),
        ("|\nab", "ma:'a,'a><CR>u"),
        ("|\nab", ": ><CR>u"),
        // 同じ行どうしを入れ替える `:m`
        ("\n|\na", ":m0<CR>u"),
        ("ab\n|ab", ":m0<CR>Gu"),
        ("ab\n|ab", "ma:'am0<CR>Gu"),
        // Visual モードの `@` で、`r` `~` が失敗した行のある段（Neovim はその行も段に数え、カーソルを置く）
        ("|\n009", "qqrXqVG@qu"),
        ("|\n009", "qqrXqVG@qu<C-r>"),
        ("|\n009", "qq~qVG@qu"),
        ("|\n009", "qqrXqVG@qxuu"),
    ] {
        assert_eq!(
            skipped(marked, keys),
            Some(Skip::EmptyUndoStep),
            "{marked:?} {keys:?}"
        );
    }
    for (marked, keys) in [
        ("|ab", "<<"),
        ("|ab", "xu"),
        ("|    ab", "<<u"),
        ("|ab", "i<Esc>u"),
        ("|ab", "i<C-r>a<Esc>u"),
        ("|ab", "<<xu"),
        ("|ab", "<<x<C-r>"),
        ("|ab\ncd", "xu<C-r>"),
        ("|ab\ncd", "xu<<x<C-r>"),
        ("|ab\ncd", "xu<<xu<C-r>"),
        // zz も何も変えない変更でやり直せる段を捨てる（`<<` `gu` `r` `~` `Ctrl-A`、空の範囲の `d` `c`、Insert モードの
        // `Ctrl-D` など）
        ("|ab\ncd", "xui<C-d><Esc><C-r>"),
        ("|ab\ncd", "xu<<<C-r>"),
        ("|ab\ncd", "xujguu<C-r>"),
        ("|ab\ncd", "xura<C-r>"),
        ("|ab\ncd", "xu<C-a><C-r>"),
        ("|ab\ncd", "xud0<C-r>"),
        ("a|b", "RZ<BS>Y<Esc>u"),
        ("ab |cd", "RZ<C-w>Y<Esc>u"),
        ("|1", "<C-a>u"),
        ("|ab", "x<C-a>"),
        ("|ab", ":s/z/y/<CR>u"),
        ("|ab", ":marks<CR>u"),
        // オペレータのあとの `Ctrl-A` はオペレータを捨てるだけ
        ("|ab", "d<C-a>u"),
        // Visual モードの `@` でも、`r` `~` のないマクロと、範囲でなく 1 行で動かしたマクロは比べる
        ("|\n009", "qqxqVG@qu"),
        ("|\n009", "qqrXqj@qggu<C-r>"),
        ("|a\n009", "qqrXqVG@qxu"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 何も変えない段まで戻した例は、Neovim と同じテキストとカーソルに終われば比べて通す（違ったときだけ比べない）
#[test]
fn undo_to_an_empty_step_is_skipped_only_when_it_differs() {
    let case = Case::from_marked("a|b", "<<u");
    let same = Outcome {
        text: "ab".to_string(),
        cursor: (0, 1),
    };
    let moved = Outcome {
        text: "ab".to_string(),
        cursor: (0, 0),
    };
    assert_eq!(compare(&case, same), Ok(None));
    assert_eq!(compare(&case, moved), Err(Skip::EmptyUndoStep));
    // ほかの見分けは、同じに終わっても比べない
    let case = Case::from_marked("|a\nb", "Gdd''");
    let same = Outcome {
        text: "a".to_string(),
        cursor: (0, 0),
    };
    assert_eq!(compare(&case, same), Err(Skip::MarkMovedByEdit));
}

/// 行を足す・消す・動かす編集のときに覚えていた位置を使うときだけ比べない（1 行の中の編集のあとや、編集の
/// あとで覚えた位置なら比べる）
#[test]
fn only_places_remembered_before_lines_moved_are_skipped() {
    for (marked, keys) in [
        ("|a\nb", "Gdd''"),
        ("|a\nb\nc", "Gdd<C-o>"),
        ("|a\nb\nc", "Gyyp<C-i>"),
        ("|a\nb\nc", "maGdd`a"),
        ("|a\na\nb", "G:m0<CR><C-o>"),
        // 中身の同じ行を印の範囲で入れ替える（テキストは変わらない）
        ("|a\na", "Gma:'am0<CR><C-o>"),
        ("|a\nb\nc", "G:%s/./Z/<CR>``"),
        // `gc` のあとの `''`（Neovim は消すので `` ` `` `` ` `` は失敗する）。乱数の差分テストの種 2 で見つかった例
        ("b|ar\n009", "\".gcc:2<CR>3<C-i>``"),
        ("|a\nb", "gcc:2<CR>''"),
        // コメントを外すときの範囲の端の空の行は変わらないが、置き換えられて `''` が消える（上の端でも下の端でも）
        ("|\n// a\nx", "m'gcj''"),
        ("|// a\n\nx", "jm'kgcj''"),
    ] {
        assert_eq!(
            skipped(marked, keys),
            Some(Skip::MarkMovedByEdit),
            "{marked:?} {keys:?}"
        );
    }
    for (marked, keys) in [
        ("|ab\ncd", "Gx<C-o>"),
        ("|ab\ncd", "Gx''"),
        ("|ab\ncd\nef", "ddjgg<C-o>"),
        ("|ab\ncd\nef", "ddjgg''"),
        ("|ab\ncd", "Gdd"),
        // `gc` は `''` だけを消す（ほかの印とジャンプリストは残す）。`gc` のあとで覚えた `''` も比べる
        ("|a\nb\nc", "Ggggcc<C-o>"),
        ("a|b\nc\nd", "magcc:3<CR>`a"),
        ("|a\nb\nc", "gccjG''"),
        // `gc` が置き換えない行の `''` は残る（上でも下でも）
        ("|a\nb\nc\nd", "Gggjgcc''"),
        ("|a\nb\nc\nd", "3Gm'gggcc''"),
        ("|a\n\nc\nd", "Gm'ggjgcc''"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// Normal モードの `p` `P` は、`$` でヤンクした矩形のうち、矩形の左端に届かない行（空白になる）があるものを
/// 貼るときだけ比べない（ほかの矩形は、`$` でヤンクしても Neovim と同じに貼る）
#[test]
fn only_blocks_yanked_with_dollar_over_short_lines_are_skipped_in_normal_mode() {
    assert_eq!(
        skipped("|abc\nd\nefgh", "$<C-v>jjy0P"),
        Some(Skip::BlockPutPastLineEnd)
    );
    for (marked, keys) in [
        ("a|bc\nde\nfghi", "$<C-v>jjy0P"),
        ("abc|d\nd\nef", "<C-v>jjy0P"),
        ("|abc\nd\nef", "<C-v>jjly0P"),
        ("|abc\ndef", "yiw0P"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 括弧のテキストオブジェクトは、囲む組も同じ行の後ろの組もなく、次の行より後ろに組があるときだけ比べない
#[test]
fn only_bracket_objects_that_would_reach_past_the_line_are_skipped() {
    for (marked, keys) in [
        ("f|oo.bar\nx.] (b c)", "ca(Z<Esc>"),
        ("|\n[e] (b c)", "g~a("),
        ("|\nx1 <i>t</i>", "\"bgUa<"),
        ("{d} foo.ba|r\n    {d} 0x1f [e]", "gUi["),
        ("|x\n(a)", "vi(d"),
        ("|x\n(a)", "dib"),
        // 繰り返し（`.`）も
        ("(|a)\nx\n(b)", "di(j."),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    // 囲む組・同じ行の後ろの組があるとき、どこにも組がないときは比べる
    for (marked, keys) in [
        ("(a|b)", "di("),
        ("(a\n|b)", "di("),
        ("|x (a)", "di("),
        ("|x\ny", "di("),
        ("|x\n(b", "di("),
        ("|x\n(a)", "di{"),
        ("(|a)\nx (b)", "di(j."),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// `J` `gJ` は、最後の行で 3 行以上をつなごうとするとき（それを繰り返す `.` も）だけ比べない
#[test]
fn only_joins_of_three_or_more_lines_from_the_last_line_are_skipped() {
    for (marked, keys) in [
        ("  |(b", "3J"),
        ("a\n  b|c", "3J"),
        ("a|b", "5J"),
        ("a|b", "3gJ"),
        ("|a\nb\nc\n  dd", "3Jj$."),
        ("|a\nb\n  dd", "Jj$3."),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    for (marked, keys) in [
        ("a|b", "2J"),
        ("a|b\nc", "3J"),
        ("a|b\nc\nd", "3J"),
        ("|a\nb\nc\n  dd", "2Jj$."),
        ("|a\nb\nc", "v3J"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// `aw` `aW` は、カーソルから行末まで空白だけ（空の行も）のときだけ比べない（Neovim は次の行へ広げる）
#[test]
fn only_around_words_that_would_reach_past_the_line_are_skipped() {
    for (marked, keys) in [
        ("|  \nfoo", "daw"),
        ("|\nfoo bar", ">aW"),
        ("foo|  \nbar", "daw"),
        ("|  ", "daw"),
        ("|  \nfoo", "caWZ<Esc>"),
        ("a |b\n\nc", "dawj."),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    for (marked, keys) in [
        ("a |b c", "daw"),
        ("a b|c", "daw"),
        ("|  a", "daw"),
        ("|\nfoo", "diw"),
        ("|  \nfoo", "diW"),
        ("a |b\nc d", "dawj."),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 改行で終わっていたテキストを空にしてから入れ直したものは、保存で終わりの改行を戻すので、Neovim と同じものを
/// 書く（Neovim は空でないバッファに最後の改行を付ける。期待値は改行で終わるファイルとして書いたもの）。空にした
/// あとの Visual の `p` `P` には、行のないバッファの Neovim と違うものを残して比べないものがある（行単位の選択に
/// 何も貼らないか空の行だけを貼ると、Neovim は空の行を残すので改行 1 つを書き、zz は空のまま。文字単位の選択に
/// 行を貼ると、Neovim は終わりの空の行を消す）
#[test]
fn a_text_emptied_and_filled_again_is_saved_like_neovim() {
    let saved_after = |marked: &str, keys: &str| {
        let mut vim = Harness::new(marked);
        let mut emptied_newline = EmptiedNewline::new(&vim.text);
        for key in key_tokens(keys) {
            vim.keys(key);
            emptied_newline.note(&vim.text);
        }
        saved_text(&vim, emptied_newline)
    };
    let compared = None;
    let empty_text = Some(Skip::EmptyText);
    for (marked, keys, saved, skip) in [
        ("|ab\n", "ddix<Esc>", "x\n", compared),
        ("|ab\n", "ddp", "\nab\n", compared),
        ("a|b\ncd\n", "dGOZ<Esc>", "Z\n\n", compared),
        ("|ab\n", "dd3] ", "\n\n\n\n", compared),
        ("|ab\n", "ddix<CR><Esc>", "x\n\n", compared),
        ("|ab\n", "dd", "", compared),
        ("|ab\n", "yyddVp", "ab\n", empty_text),
        ("|ab\n", "ddyyVpix<Esc>", "x\n", empty_text),
        ("|ab\n", "ddvp", "\nab\n\n", empty_text),
        ("|ab\n", "\"aylddv\"ap", "a\n", compared),
        ("|ab\n", "ddV\".P", "", empty_text),
        ("|ab\n", "ddyyVp", "", empty_text),
        ("|ab\n", "ddv\".P", "", compared),
        // 改行で終わらなかったテキストは、改行なしのまま（`files.final_newline = "keep"`）
        ("|ab", "ddix<Esc>", "x", compared),
    ] {
        assert_eq!(saved_after(marked, keys), saved, "{marked:?} {keys:?}");
        assert_eq!(skipped(marked, keys), skip, "{marked:?} {keys:?}");
    }
    // 元に戻して改行で終わるテキストに戻ったものは、改行で終わらないファイルとして比べるときだけ、別の見分けで
    // 比べない
    assert_eq!(saved_after("|ab\n", "dduix<Esc>"), "xab\n");
}

/// `iw` `iW` は、空の最後の行（改行で終わるテキストなら、最後の改行の前の空の行）の上でだけ比べない
#[test]
fn only_inner_words_on_an_empty_last_line_are_skipped() {
    for (marked, keys) in [
        ("ab\n|", "diw"),
        ("ab\n|\n", "diw"),
        ("ab\n|\n", ">iW"),
        ("|ab", "] G>iw"),
    ] {
        assert_eq!(
            skipped(marked, keys),
            Some(Skip::InnerWordOnEmptyLastLine),
            "{marked:?} {keys:?}"
        );
    }
    for (marked, keys) in [("|\n", "diw"), ("ab\n|\ncd", "diw"), ("ab\n|cd\n", "diw")] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 始めの行が最後の行より後ろの `:{N},$` は、比べない（後ろ向きの範囲で、Neovim は入れ替えてよいかを聞く）
#[test]
fn only_backwards_ex_ranges_are_skipped() {
    assert!(skipped("a|b", ":2,$><CR>x").is_some());
    assert!(skipped("a|b\nc", ":3,$><CR>x").is_some());
    // 前向きの範囲（カーソルが動くので、`:>` の保ちたい列としては比べない）
    assert_ne!(
        skipped("a|b\nc", ":2,$><CR>x"),
        Some(Skip::BackwardsExRange)
    );
    assert_eq!(skipped("a|b", ":2<CR>x"), None);
}

/// Ex の `:>` `:<` は、`j` `k` で保ちたい列が打つ前と変わったときだけ比べない（Neovim は打つ前の列のまま）
#[test]
fn only_ex_shifts_that_change_the_remembered_column_are_skipped() {
    for (marked, keys) in [
        ("  a|bc\nxxxxxx", ":<<CR>j"),
        ("  a|bc\nxxxxxx", ":><CR>j"),
        ("  a|bc\nxxxxxx", ":1<<CR>"),
        ("  a|bc\nxxxxxx", ":.,$><CR>"),
        ("  a|bc\nxxxxxx", "Vjk:><CR>"),
        ("|abc\nxxxxxx", "$:><CR>"),
        ("  |abc\nxxxxxx", ":<<CR>j"),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    for (marked, keys) in [
        ("|abc\nxxxxxx", ":<<CR>j"),
        ("|ab\n    xxxxxx", ":2<<CR>"),
        ("  a|bc\nxxxxxx", ":2<CR>"),
        ("  a|bc\nxxxxxx", ":s/a/b/<CR>"),
        ("  a|bc\nxxxxxx", "<<j"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 失敗した `$` `g_`（`D` `C` `Y` の中の `$` も）・`b` `B` `ge` `gE`・検索のあと、保ちたい列が Neovim と違って
/// しまったら比べない。成功したとき・保ちたい列が同じとき・ほかのモーションの失敗は比べる
#[test]
fn only_cases_with_a_failed_motion_that_neovim_remembers_are_skipped() {
    for (marked, keys) in [
        ("| ", "3g_>ip"),
        ("ab\n|c", "3$k"),
        ("a|b", "2D"),
        ("a|b", "\"a2Yx"),
        ("a\n|b", "v3$d"),
        ("|a\nbcd", "$bj"),
        ("|a\nbcd", "$Bj"),
        ("|a\nbcd", "$gej"),
        ("|a\nbcd", "$gEj"),
        ("|a\nbcd", "$/zzz<CR>j"),
        ("a\n|bcd", "$?zzz<CR>k"),
        ("|ab\ncd", "$d/zzz<CR>"),
        ("a\nbc|d", "kbj"),
        ("    (b\n|\na", "b2ggn2%"),
        ("|abcdef\nab\nabcdef", "$jNj"),
        ("|abcdef\nab\nabcdef", "/zz<CR>$jnj"),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    for (marked, keys) in [
        ("a|b\nc", "2D"),
        ("|ab\nc", "3$"),
        ("|ab", "$"),
        ("ab\n|c", "3jk"),
        ("a |b\ncd", "bj"),
        ("ab |cd", "gej"),
        ("|a\nbcd", "$/b<CR>j"),
        ("|a\nbcd", "$hj"),
        ("|a\nbcd", "$fzj"),
        // 失敗しても、保ちたい列がカーソルの列のまま
        ("|a\nbcd", "bj"),
        ("|a\nbcd", "/zzz<CR>j"),
        ("|ab\ncd", "d/zzz<CR>"),
        ("ab\n|c", "$3$k"),
        ("|a\nbcd", "nj"),
        ("|ab\nbcd", "/b<CR>$nj"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 動かない `g^` は、Normal でも Visual でも比べない。動いた `g^` は比べる（差分テストの seed 9 で見つけた形も）
#[test]
fn only_a_screen_line_start_in_place_is_skipped() {
    for (marked, keys) in [("  |ab\n0123", "g^j"), ("    |テスト。\n//", "Vg^D")] {
        assert_eq!(
            skipped(marked, keys),
            Some(Skip::ScreenLineStartInPlace),
            "{marked:?} {keys:?}"
        );
    }
    for (marked, keys) in [("  a|b\n0123", "g^j"), ("|  ab\n0123", "Vg^D")] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 置換モードは、`r` のあとの `R` で消すキーと、行頭から前の行へ戻った `Ctrl-W` `Ctrl-U` のすぐあとの消すキー・
/// `Ctrl-W` `Ctrl-U` がからんで空白だけの行へ戻る消すキー・回数付きの `R` で打った改行を消して抜けるキーだけ比べない
#[test]
fn only_replace_quirks_are_skipped() {
    assert_eq!(
        skipped("|abc", "rQlRZ<BS><Esc>"),
        Some(Skip::ReplaceAfterChar)
    );
    // 差分テスト（`:g` のあとの `''` で行頭の字下げの後ろへ戻ってからの `3R`）で見つけた形
    assert_eq!(
        skipped(
            "  //- x.] \"q r|\"",
            "2gg:g/o/s/o/Q/<CR>``3R<CR><BS><BS><Esc>"
        ),
        Some(Skip::CountedReplaceLineJoin)
    );
    // 差分テスト（seed 7・11 × 5000）で見つけた形（前の行へ戻った `Ctrl-W` のすぐあとの Backspace、Backspace で
    // 戻ってから空白だけの行へ戻る `Ctrl-U`）
    for (marked, keys) in [
        ("ab cd| ef", "R<CR><C-w><BS><Esc>"),
        (" | ", "R<CR><C-w><BS><Esc>"),
        ("   | ", "R<CR><BS><C-u><Esc>"),
        // 回数が 3 以上の `R` で `Ctrl-U` を打って抜ける（seed 7 × 1500）
        ("0x1f\n  <i>t</i> , |foo.bar", "3R<C-u><Tab><BS><Esc>"),
    ] {
        assert_eq!(
            skipped(marked, keys),
            Some(Skip::WordEraseCombination),
            "{marked:?} {keys:?}"
        );
    }
    // 回数付きの `R` の改行・行頭からの消すキー・Tab のあとの消すキー、`Ctrl-W` `Ctrl-U` のあとに打った Tab を
    // 消すキー、前の行へ戻ってから文字を打ったあとの `Ctrl-W` `Ctrl-U`、回数付きの `R` で `Ctrl-W` と Backspace
    // のあとに打つ文字は比べる（Neovim の既定の割り当て `<C-G>u<C-W>` に合わせて同じになった）。
    // `Ctrl-W` `Ctrl-U` で前の行へ戻るキーそのもの・戻ったあと文字を打ってからの Backspace・空白だけでない行へ
    // 戻る消すキー・Backspace だけで前の行へ戻るのも比べる。前の置換モードで戻ったことは忘れる
    for (marked, keys) in [
        ("|abc", "2RZ<CR><Esc>"),
        ("a\n|bc", "2R<BS><Esc>"),
        ("|abcd", "2R<Tab><BS><Esc>"),
        ("|abcd", "2R<Tab>Z<C-w><Esc>"),
        ("x|ab", "R<C-w><Tab><BS><Esc>"),
        ("xy  |ab", "R<C-u><Tab>Z<C-w><Esc>"),
        ("ab cd\n|ef", "R<C-w>Z<C-w><Esc>"),
        ("  ,\n|\n ", "R<C-u>語<C-u><Esc>"),
        ("why?' -7 -7| ｆｏｏ", "2R<C-w><BS><Tab><Esc>"),
        ("ab cd| x", "2R<C-w><BS>Z<Esc>"),
        ("|abc", "RZ<BS><Esc>"),
        ("|abc", "R<Tab><BS><Esc>"),
        ("|abcd", "2RZ<BS><Esc>"),
        ("|abcd", "2R<Tab><Esc>2RZ<BS><Esc>"),
        ("x|ab", "R<Tab><C-w><Esc>"),
        ("xy  |ab", "R<BS><BS><BS><BS><Tab><BS><Esc>"),
        ("x|ab", "R<C-w><Esc>R<Tab><BS><Esc>"),
        ("   | ", "R<CR><BS><Esc>"),
        (" | ", "R<CR><BS><BS><Esc>"),
        ("ab cd| ef", "R<CR><C-w><Esc>"),
        ("ab cd| ef", "R<CR><C-w>Z<BS><Esc>"),
        ("  ,\n|\n ", "R<C-u>語<BS><Esc>"),
        ("  x| y", "R<CR><BS><C-u><Esc>"),
        ("ab\nc|d", "R<C-w><BS><Esc>"),
        ("ab cd\n|ef", "R<BS>Z<C-u><Esc>"),
        ("ab cd| ef", "R<CR>xy<C-w><Esc>"),
        ("ab cd| x", "R<C-w><BS><Tab><Esc>"),
        ("ab cd| x", "2R<C-w><BS><Esc>"),
        ("ab cd| x", "2R<C-w><Tab><Esc>"),
        ("ab\n|cd", "R<C-u><Esc>j$R<C-w><Esc>"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 大文字・小文字のオペレータは、行頭から動かないモーション（`0` `h` `|` `^`、テキストの先頭の `{` `(`）を
/// 付けたときだけ比べない
#[test]
fn only_case_operators_with_motions_that_stay_at_the_line_start_are_skipped() {
    for (marked, keys) in [
        ("\n|[e]", "g~^"),
        ("\n|abc def", "g~0"),
        ("\n|abc def", "gUh"),
        ("|abc def", "gU0"),
        ("\n|[e] x", "\"0g~^"),
        ("ab|c\nabc", "gU0j0."),
        ("a\n|foo", "g~|"),
        ("|foo", "g~{"),
        ("|foo\nbar", "gU("),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    for (marked, keys) in [
        ("\nx|abc def", "gU0"),
        ("\n  |[e] x", "g~^"),
        ("\n|abc def", "d0"),
        ("\n|abc", "gUl"),
        ("ab|c\nabc", "gU0j$."),
        ("|foo", "g~3|"),
        ("x\n\n|foo", "g~{"),
        ("a\n|foo", "g~("),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 矩形の Visual は、矩形の行に全角の文字があるときだけ比べない（矩形の列は書記素の数で数える）
#[test]
fn only_blocks_over_lines_with_wide_characters_are_skipped() {
    for (marked, keys) in [
        ("   | [e]\n  テスト。", "<C-v>+0rQ"),
        ("  テスト。\n!? |a", "<C-v>ggx"),
        ("  x.] ｆｏ|ｏ", "<C-v>Bf}rQ"),
        ("|  \nｆｏｏ", "<C-v>jcZ<Esc>"),
    ] {
        assert!(skipped(marked, keys).is_some(), "{marked:?} {keys:?}");
    }
    for (marked, keys) in [
        ("|ab\ncd", "<C-v>jd"),
        ("|ab\ncd\nテスト", "<C-v>jd"),
        ("|テスト\nab", "vjd"),
    ] {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
}

/// 改行で終わらないテキストとして比べるとき（`ZZ_VIM_EOL` なし）、最後の行が空になったあとのキーも比べる
/// （Vim の編集で足した・カーソルが乗った最後の空の行は、zz も行として数える）。Neovim と比べるのは Neovim が
/// あるときだけ
#[test]
fn keys_after_the_last_line_becomes_empty_are_compared() {
    let cases = [
        ("|ab\ncd", "<C-v>j$dj"),
        ("|abc", "] j"),
        ("|", "Ofoo<Esc>j"),
        ("|", "ifoo<Esc>yyddPj"),
        ("|a\nb", "S<Esc>j"),
        ("a\n|b", "S<Esc>kj"),
        ("a\n|b", "ddo<Esc>kx"),
    ];
    for (marked, keys) in cases {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
    let Some(dir) = nvim_temp_dir("empty-last-line") else {
        return;
    };
    let found = differences(&cases, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// すべての行を消したあとの `d` は、レジスタを変えない（Neovim は行のないバッファでは何もしない）。ランダムな例では、
/// 空のテキストで `d` を打ち始めたら比べない（[`Skip::EmptyText`]。zz は行のないバッファと空の 1 行を見分けない）
/// ので、ここでは比べない見分けを使わずに比べる
#[test]
fn deleting_after_every_line_is_deleted_is_compared() {
    let Some(dir) = nvim_temp_dir("empty-text-delete") else {
        return;
    };
    let mut found = Vec::new();
    for (marked, keys) in [
        ("|a", "ddddp"),
        ("|a", "dd:d<CR>p"),
        ("|a", "ddVdp"),
        ("|a", "ddxp"),
        ("|a\nb", "dddddd\"2p"),
    ] {
        let case = Case::from_marked(marked, keys);
        let expected = run_nvim(&case, &dir).map(|nvim| nvim.marked());
        let actual = run_zz_noting(&case).map(|(zz, _)| zz.marked());
        if expected != actual {
            found.push(format!(
                "keys {keys:?} before {marked:?} nvim {expected:?} zz {actual:?}"
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// `%` は Neovim に組み込みの `%` と比べる（matchit を読み込まない。モジュールの説明）。Neovim があるときだけ
#[test]
fn percent_is_compared_with_the_builtin_percent() {
    let Some(dir) = nvim_temp_dir("percent") else {
        return;
    };
    let found = differences(
        &[
            // 回数付きの `%` は行単位（`N%`）
            ("  why?' bar a (|b", "3c%Z Z<Esc>"),
            ("  |-7", "\"a3d%"),
            ("a\n|b\nc\nd", "d50%"),
            // 括弧のない行の `%` は失敗する。行をまたぐ `d%` は行単位になる
            ("009| foo", ">%"),
            ("009| foo", "d%"),
            ("  |(\na\n)\n  b", "d%"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 空にも一致するパターンの `:s`（空の一致を Neovim 0.13 と同じ規則で置き換える）。パターンは、Vim と Rust の
/// regex で同じ意味になるものだけ。Neovim があるときだけ
#[test]
fn substitute_with_empty_matches_is_compared_with_neovim() {
    let Some(dir) = nvim_temp_dir("empty-matches") else {
        return;
    };
    let found = differences(
        &[
            ("|baaac", ":s/a*/X/g<CR>"),
            ("|baaacaa", ":s/a*/X/g<CR>"),
            ("|aaa", ":s/a*/X/g<CR>"),
            ("|abc", ":s/x*/-/g<CR>"),
            ("|あい", ":s/x*/-/g<CR>"),
            ("|a,b", ":s/,*/-/g<CR>"),
            ("|abba", ":s/b*/X/g<CR>"),
            ("|abc", ":s/$/X/g<CR>"),
            ("|abc", ":s/^/X/g<CR>"),
            ("|baaac", ":s/a*/X/<CR>"),
            ("|ab\n\ncd", ":%s/x*/-/g<CR>"),
            ("a\n|foo bar", ":%s/o*/-/g<CR>u"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// ジャンプリスト（`Ctrl-O` `Ctrl-I`）と、飛ぶ前の位置 `''` との関わり。Neovim があるときだけ
#[test]
fn jumps_are_compared_with_neovim() {
    let Some(dir) = nvim_temp_dir("jumps") else {
        return;
    };
    let lines = "|a\nb\nc\nd\ne\nf\ng\nh";
    let many = format!(
        "|{}",
        (0..120)
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let climb = (1..=110)
        .flat_map(|line| [line.to_string(), "G".to_string()])
        .collect::<String>()
        + "99<C-o>";
    let found = differences(
        &[
            // 戻る・進む。回数。たどれなければ動かない
            (lines, "3G5G7G<C-o>"),
            (lines, "3G5G7G<C-o><C-o>"),
            (lines, "3G5G7G<C-o><C-o><C-i>"),
            (lines, "3G5G7G2<C-o>"),
            (lines, "3G5G7G3<C-o>"),
            (lines, "3G5G7G4<C-o>"),
            (lines, "3G5G7G9<C-o>"),
            (lines, "3G5G7G<C-i>"),
            (lines, "3G5G7G<C-o><C-o>2<C-i>"),
            (lines, "3G5G7G<C-o><C-o>3<C-i>"),
            // 戻っている途中で飛ぶと末尾に足す（先は切らない）
            (lines, "3G5G7G<C-o><C-o>2G<C-o>"),
            (lines, "3G5G7G<C-o><C-o>2G<C-o><C-o>"),
            (lines, "3G5G7G<C-o><C-o>2G<C-o><C-o><C-o>"),
            // 同じ行は 1 つにまとめる
            (lines, "3G5G3G<C-o>"),
            (lines, "3G5G3G<C-o><C-o>"),
            (lines, "3G5G3G<C-o><C-o><C-o>"),
            (lines, "Gggj<C-o>"),
            // 先端から戻ると今の位置も覚える（`''` もそこ）
            (lines, "3G5G<C-o>''"),
            (lines, "3G5G<C-o><C-o>''"),
            (lines, "3G5G<C-o>``<C-o>"),
            (lines, "5G<C-o><C-i>''"),
            // `''` と `m'` も覚える。`:2` は覚えない。`:s` は置き換えたら覚える
            (lines, "3G''<C-o>"),
            (lines, "3G''<C-o><C-o>"),
            (lines, "3Gm'5G<C-o><C-o>"),
            (lines, "3Gm'j5G<C-o><C-o>"),
            (lines, "3G:6<CR><C-o>"),
            (lines, "3G:6<CR>''"),
            (lines, "3G:6<CR>:s/f/Z/<CR><C-o>"),
            (lines, "3G:6<CR>:s/q/Z/<CR><C-o>"),
            (lines, "3G:6<CR>:s/f/Z/<CR>''"),
            (lines, "3G:6<CR>:1s/a/Z/<CR><C-o><C-o>"),
            (lines, "3G:6<CR>:g/b/s/b/Z/<CR><C-o>"),
            (lines, "3G:6<CR>:g/b/s/b/Z/<CR>''"),
            (lines, "3G:6<CR>:g/[bc]/s/./Z/<CR><C-o><C-o>"),
            (lines, "2G:4d<CR><C-o>"),
            (lines, "3G:6<CR>:1><CR><C-o>"),
            // 列も覚える。行が短くなっていれば行末
            ("ab|cd\nx\nefgh", "G$<C-o>"),
            ("abcd\nx\nef|gh", "gg$x<C-o><C-i>"),
            ("x\naあ|b\ny", "ggj$xk<C-o>"),
            ("abcde|f\nx\nabcdefgh", "G$<C-o>jj"),
            // 検索・`*`・`%`・文
            ("foo |bar\nx\nfoo bar", "/bar<CR>n<C-o><C-o><C-i>"),
            ("foo |bar\nx\nfoo bar", "*<C-o>"),
            ("(a\n|b\n)", "%<C-o><C-i>"),
            ("a. b. |c.\n\nd. e.", "(((<C-o>2<C-o>"),
            // 括弧・タグのテキストオブジェクトも、選ぶ前の位置を覚える（見つからなくても。選択を広げるときは覚えない）
            ("a (b|c) <x>y</x>\nz\nq", "yi(j''"),
            ("a (b|c) <x>y</x>\nz\nq", "vi(<Esc>j<C-o>"),
            ("a (b|c) <x>y</x>\nz\nq", "vlli(<Esc>j<C-o>"),
            ("a (bc) <x>|y</x>\nz\nq", "yitj<C-o>"),
            ("a (bc)\n|z\nq", "di(k<C-o>"),
            ("a (bc)\n|z\nq", "di(k''"),
            // `gc` のあとも、ほかの印とジャンプリストは残る（Neovim は `''` だけを消す）
            ("|a\nb\nc", "Ggggcc<C-o>"),
            ("a|b\nc\nd", "magcc:3<CR>`a"),
            ("|a\nb\nc", "gccjG''"),
            // `gc` が置き換えない行の `''` は Neovim も残す
            ("|a\nb\nc\nd", "Gggjgcc''"),
            ("|a\nb\nc\nd", "3Gm'gggcc''"),
            ("|a\n\nc\nd", "Gm'ggjgcc''"),
            // オペレータのあとの `Ctrl-O` は打ちかけを捨てる。Visual では何もしない
            (lines, "3G5Gd<C-o>j"),
            (lines, "3G5Gv<C-o>d"),
            // Insert モードの `Ctrl-O` のあとの Normal の `Ctrl-O`
            (lines, "3G5Gi<C-o><C-o>Z<Esc>"),
            // マクロの中で
            (lines, "qq3G<C-o>q5G@q"),
            (lines, "qq<C-o>jq@q"),
            // Visual とオペレータのあとの `Ctrl-O` `Ctrl-I` は失敗するので、マクロはそこで止まる
            (lines, "3G5Gqqv<C-o><Esc>jq@q"),
            (lines, "3G5Gqqv<C-i>d<Esc>jq@q"),
            (lines, "3G5Gqqd<C-o>jq@q"),
            (lines, "3G5Gqqy<C-i>jq2@q"),
            // 100 か所を超えたら一番古いものを捨てる
            (&many, &climb),
            (&many, &format!("{climb}<C-o>")),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// ほかのキーの別名の Ctrl と文字（`keymap::control_alias`）。Normal・Visual・オペレータのあとの `Ctrl-H`（Backspace）・
/// `Ctrl-J` `Ctrl-N`（`j`）・`Ctrl-P`（`k`）・`Ctrl-M`（`+`）と、Insert・置換モードの `Ctrl-H`（Backspace）・
/// `Ctrl-J` `Ctrl-M`（Enter）・`Ctrl-I`（Tab）と、コマンドラインの `Ctrl-J` `Ctrl-M`（Enter）・`Ctrl-H`（Backspace）。
/// 回数・`.`・マクロでも。Neovim があるときだけ
#[test]
fn control_aliases_are_compared_with_neovim() {
    let Some(dir) = nvim_temp_dir("aliases") else {
        return;
    };
    let lines = "ab|cd\n  efgh\nij\nklmn\nop\nqr";
    let last = "abcd\nef\n  gh\nij|kl";
    let found = differences(
        &[
            // `Ctrl-H` は Backspace（行頭の Backspace は比べない: zz は `h` と同じく行頭で止まり、Neovim は既定の
            // 'whichwrap' で前の行の終わりへ移る。決めた違い）
            (lines, "<C-h>"),
            (lines, "3<C-h>"),
            (lines, "d<C-h>"),
            (lines, "d2<C-h>"),
            (lines, "v<C-h>d"),
            (lines, "$d<C-h>."),
            (lines, "$qqd<C-h>q@q"),
            // `Ctrl-J` `Ctrl-N` は `j`（オペレータのあとは行単位）
            (lines, "<C-j>"),
            (lines, "<C-n>"),
            (lines, "2<C-j>"),
            (lines, "3<C-n>"),
            (lines, "9<C-n>"),
            (lines, "d<C-j>"),
            (lines, "d<C-n>"),
            (lines, "d2<C-n>"),
            (lines, "y<C-n>P"),
            (lines, "><C-j>"),
            (lines, "v<C-n>d"),
            (lines, "V<C-j>d"),
            (lines, "<C-v><C-n>d"),
            (lines, "d<C-n>."),
            (lines, "qq<C-n>xq2@q"),
            (lines, "$<C-n><C-n>"),
            // `Ctrl-P` は `k`
            (last, "<C-p>"),
            (last, "2<C-p>"),
            (last, "9<C-p>"),
            (last, "d<C-p>"),
            (last, "d2<C-p>"),
            (last, "v<C-p>d"),
            (last, "V<C-p>y<C-p>p"),
            (last, "d<C-p>."),
            (last, "qq<C-p>xq@q"),
            (last, "$<C-p><C-p>"),
            // `Ctrl-M` は Enter（`+`: 次の行の最初の空白でない文字）
            (lines, "<C-m>"),
            (lines, "2<C-m>"),
            (lines, "9<C-m>"),
            (lines, "d<C-m>"),
            (lines, "v<C-m>d"),
            (lines, "d<C-m>."),
            (lines, "qq<C-m>xq@q"),
            // 前置きのあとでは読み替えない（`g Ctrl-N` は `gj` にならず、何もしない）
            (lines, "g<C-n>"),
            (lines, "g<C-j>"),
            (lines, "dg<C-n>"),
            (last, "g<C-p>"),
            // `r` のあとの `Ctrl-M` `Ctrl-J` は改行に置き換える
            (lines, "r<C-m>"),
            (lines, "r<C-j>"),
            // Insert モード
            (lines, "iXY<C-h>Z<Esc>"),
            (lines, "a<C-h><C-h>Z<Esc>"),
            (lines, "j0i<C-h>Z<Esc>"),
            (lines, "jA<C-h><C-h>Z<Esc>"),
            (lines, "i<C-j>Z<Esc>"),
            (lines, "i<C-m>Z<Esc>"),
            (lines, "jA<C-j>Z<Esc>"),
            (lines, "i<C-i>Z<Esc>"),
            (lines, "jI<C-i><C-h>Z<Esc>"),
            (lines, "iXY<C-h>Z<Esc>j."),
            (lines, "qqiXY<C-h>Z<Esc>jq@q"),
            // Enter のあとに空白が残る行は比べない（Insert モードの Enter の、決めた違い）
            (lines, "qqi<C-j>Z<Esc>jjq@q"),
            // 置換モード
            (lines, "RXY<C-h>Z<Esc>"),
            (lines, "RXY<C-h><C-h><C-h>Z<Esc>"),
            (lines, "RX<C-j>Y<Esc>"),
            (lines, "RX<C-m>Y<Esc>"),
            (lines, "R<C-i>Z<Esc>"),
            // コマンドライン: `Ctrl-J` `Ctrl-M` は Enter、`Ctrl-H` は Backspace
            (lines, ":s/c/X/<C-m>"),
            (lines, ":s/c/X/<C-j>"),
            (lines, ":s/c/XY<C-h>Z/<C-j>"),
            (lines, "/k<C-m>x"),
            (lines, "/k<C-j>x"),
            (lines, "?b<C-h>a<C-m>x"),
            (lines, "d/i<C-m>"),
            (lines, "d/[jn]<C-j>."),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Neovim の既定の割り当てで、zz に入れたもの（Visual Line の `@`・`]<Space>` `[<Space>`）
#[test]
fn neovim_defaults_are_compared() {
    let Some(dir) = nvim_temp_dir("defaults") else {
        return;
    };
    let found = differences(
        &[
            ("|a,b\nc,d\ne,f", "qq0f,r;jq2@q"),
            ("|a,b\nc,d\ne,f", "qqxqqbjq@q@b@@"),
            ("|foo\nbar\nbaz", "qqA!<Esc>qjVj@q"),
            ("|a\nbo\nco\nd", "qqddqVjj@q"),
            ("|ab c\nde f\ngh i", "qqf r-<Esc>qggVjj@q."),
            ("|foo\nbar", "Vj@q"),
            // 上下に動くときの列: いつも行頭（上へ広げた選択でも）
            ("!?\n  why|?'", "Vgg@qqqddq"),
            ("ab|cdef\nabcdef\nabcdef\nabcdef\nabcdef", "qqjqjVk@q"),
            ("ab|cdef\nabcdef\nabcdef\nabcdef\nabcdef", "qqjqVj@q"),
            ("ab|cdef\nabcdef\nabcdef\nabcdef\nabcdef", "qqddqjVk@q"),
            ("ab|cdef\nabcdef\nabcdef\nabcdef\nabcdef", "jjVk@zdd"),
            ("ab|cdef\nabcdef\nabcdef\nabcdef\nabcdef", "qqrXqjVk@qj"),
            // 上へ広げた選択でマクロを再生し、元に戻したあとのカーソル
            ("ab|cdef\nabcdef\nabcdef", "qqxqjVk@qu"),
            ("ab\nc|de\nfg", "] k"),
            ("ab\nc|de\nfg", "2[ j3.k"),
            ("abcde|fg\nab", "j] kx"),
            ("a|b\ncd", "v] d"),
            ("a|b\ncd", "d] x"),
            ("  a|b\ncd", "qq[ jq@q"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Insert モードの Backspace で、入力の始まりより前（入る前からあった字・`o` の自動の字下げ・改行）を消した入力の
/// `.` とマクロ: 消した Backspace も打ち直す（Neovim と同じ）
#[test]
fn backspace_before_typing_is_repeated() {
    let Some(dir) = nvim_temp_dir("backspace-before-typing") else {
        return;
    };
    let found = differences(
        &[
            ("abc|d\nefgh", "A<BS><BS>x<Esc>j."),
            ("abc|d\nefgh", "A<BS><BS><Esc>j."),
            ("abc|d\nefgh", "Ay<BS><BS><BS>x<Esc>j."),
            ("ab|c\ndef", "i<BS>x<Esc>j."),
            ("a|b\nc", "o<BS>x<Esc>j."),
            ("    a|b\nc", "o<BS>x<Esc>j."),
            ("    a|b\nc", "o<BS><BS>x<Esc>j."),
            ("abc|d\nefgh", "qqA<BS><BS>x<Esc>jq@q"),
            ("a|b\nc", "qqo<BS>x<Esc>jq@q"),
            ("abc|d\nefgh", "A<BS><BS>x<Esc>u"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Insert モードの `Ctrl-W` `Ctrl-U` で、入力の始まりより前（入る前からあった語・`o` の自動の字下げ・リストの印・
/// 改行）を消した入力の `.` とマクロ: 消したキーも打ち直す（Neovim と同じ）
#[test]
fn word_erase_before_typing_is_repeated() {
    let Some(dir) = nvim_temp_dir("word-erase-before-typing") else {
        return;
    };
    let found = differences(
        &[
            ("foo ba|r\nbaz qux", "A<C-w>X<Esc>j."),
            ("foo ba|r\nbaz qux", "A<C-u>X<Esc>j."),
            ("    foo ba|r\n    baz qux", "A<C-u>X<Esc>j."),
            ("    foo ba|r\n    baz qux", "A<C-u><C-u>X<Esc>j."),
            ("foo ba|r\nbaz qux", "A baz<C-w><C-w><C-w>X<Esc>j."),
            ("foo ba|r\nbaz qux", "Ay<C-w>X<Esc>j."),
            ("foo ba|r\nbaz qux", "i<C-w>X<Esc>j."),
            ("foo ba|r\nbaz qux", "A<C-w>X<C-w>Y<Esc>j."),
            ("foo ba|r\nbaz qux", "A<C-w><BS>x<Esc>j."),
            ("foo ba|r\nbaz qux", "A<BS><C-w>x<Esc>j."),
            ("ab\nc|d\nef\ngh", "I<C-w>X<Esc>j."),
            ("foo\nba|r\nbaz\nqux", "jI<C-u>X<Esc>j."),
            ("    a|b\n    c", "o<C-w>x<Esc>j."),
            ("    a|b\n    c", "o<C-u>x<Esc>j."),
            ("- a|\n- b", "o<C-w>x<Esc>j."),
            ("foo bar b|az\nqux quux corge", "ciw<C-w>X<Esc>j."),
            ("foo bar b|az\nqux quux corge", "s<C-u>X<Esc>j."),
            ("foo ba|r\nbaz qux", "yiwA<C-r>\"xy<C-w>Z<Esc>j."),
            ("foo ba|r\nbaz qux", "qqA<C-w>X<Esc>jq@q"),
            ("foo ba|r\nbaz qux", "qqA<C-u>X<Esc>jq@q@@"),
            ("foo ba|r\nbaz qux", "A<C-w>X<Esc>\".p"),
            ("foo ba|r\nbaz qux", "A<C-w>X<Esc>jA<C-r>.<Esc>"),
            ("foo ba|r\nbaz qux", "A<C-w>X<Esc>j.u"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Insert モードの `Ctrl-O`: 戻る位置（行末で押した・上下に動くときの列・消して行末に残った・`~`・貼った後ろ・
/// 矩形の挿入・自動の字下げ）と、`.`・マクロ
#[test]
fn insert_ctrl_o_is_compared() {
    let Some(dir) = nvim_temp_dir("ctrl-o") else {
        return;
    };
    let found = differences(
        &[
            ("ab|cd\nef gh", "A<C-o>jy<Esc>"),
            ("ab\nc|d\nef\n\ngh", "A<C-o>ky<Esc>"),
            ("ab|cd\nef gh", "ix<C-o>$y<Esc>"),
            ("ab|cd\nef gh", "ix<C-o>2xy<Esc>"),
            ("ab\nc|d\nef\n\ngh", "i<C-o>2Dy<Esc>"),
            ("abc\nd|e", "A<C-o>ddy<Esc>"),
            ("ab\nc|d\nef\n\ngh", "i<C-o>3~y<Esc>"),
            ("ab|cd\nef gh", "ix<C-o>pZ<Esc>"),
            ("ab|cd\nef gh", "ylA<C-o>Py<Esc>"),
            ("ab|cd\nef gh", "A<C-o>vhdy<Esc>"),
            ("    a|b\ncd", "o<C-o>ky<Esc>"),
            ("a|bc\ndef\nghi", "<C-v>jIx<C-o>:<Esc>y<Esc>"),
            ("ab|cd\nef gh", "3ix<C-o>0y<Esc>j."),
            ("ab|cd\nef gh", "ix<C-o>x<Esc>."),
            ("ab|cd\nef gh", "qqA!<C-o>0-<Esc>jq@q"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 何も変えない変更のあとの `Ctrl-R`（Neovim は何も変えなくても段を作り、やり直せる段を捨てる。zz も捨てる）
#[test]
fn redo_after_a_change_that_changes_nothing_is_compared() {
    let Some(dir) = nvim_temp_dir("redo") else {
        return;
    };
    let found = differences(
        &[
            ("|ab", "xu<<<C-r>"),
            ("|\nab", "jxuk>><C-r>"),
            ("|ab", "xura<C-r>"),
            ("|1b", "xu~<C-r>"),
            ("|ab", "xuguu<C-r>"),
            ("|ab", "xud0<C-r>"),
            ("|\nab", "jxukx<C-r>"),
            ("|ab", "xuc0<Esc><C-r>"),
            ("|\nab", "jxukS<Esc><C-r>"),
            ("|ab", "xu<C-a><C-r>"),
            ("|ab", "xuV<C-a><C-r>"),
            ("|ab", "xu:<<CR><C-r>"),
            ("|a\nb", "xu:sort<CR><C-r>"),
            ("|ab", "xugqq<C-r>"),
            ("|aa", "xuVra<C-r>"),
            ("|1b", "xuv~<C-r>"),
            ("|ab", "xu<<.<C-r>"),
            ("|ab", "ra:s/b/x/<CR>u.<C-r>"),
            ("|ab", "qqraqxu@q<C-r>"),
            ("|abc", "qqxura<C-r>$q0@q"),
            ("|ab", "xui<C-o><<<Esc><C-r>"),
            ("|ab", "xui<C-d><Esc><C-r>"),
            ("|ab", "xuA<C-d><Esc><C-r>"),
            ("|ab", "xui<Esc><C-r>"),
            ("|\nab", "jxukD<C-r>"),
            ("|\nab", "jxukdiw<C-r>"),
            ("|ab", "xudh<C-r>"),
            ("|ab", "xud|<C-r>"),
            ("|ab", "xudfz<C-r>"),
            ("|ab", "xu:s/z/y/<CR><C-r>"),
            ("ab\n|ab", "xuk:m0<CR><C-r>"),
            ("ab\n|ab", "xu:m0<CR><C-r>"),
            ("|a\na\na", "xu:1,2m3<CR><C-r>"),
            ("|\n\nab", "jjxugg<C-v>j><C-r>"),
            ("|a\nb\nab", "jjxugg<C-v>j<<C-r>"),
            ("|1\n2\nab", "jjxugg<C-v>j~<C-r>"),
            ("|a\na\nab", "jjxugg<C-v>jra<C-r>"),
            ("|a\nb\nab", "jjxugg<C-v>ju<C-r>"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 元に戻す・やり直すのカーソル。元に戻すと打ち始めのカーソルへ戻る（乱数の例で比べる）ので、ここはやり直すと
/// 範囲の全部を保存するコマンドが、頭の行が変わらなくても範囲の中の変える前のカーソルへ戻るものと、Insert モードで
/// 打ったあとの `Ctrl-O` のコマンド（打ち始めのカーソルを使えず、Neovim がそのコマンドで当てる前に動かす所。行単位の
/// `c` で 2 行以上なら 2 行目の、バイトで数えた同じ列）
#[test]
fn undo_cursor_is_compared() {
    let Some(dir) = nvim_temp_dir("undo") else {
        return;
    };
    let blank = "|\n\n\nab\ncd";
    let indented = "|a\nb\nc\n    d\ne";
    let found = differences(
        &[
            (indented, "4<<u<C-r>"),
            (blank, "V3j>u<C-r>"),
            (blank, ":1,4><CR>u<C-r>"),
            (indented, "<C-v>3j<u<C-r>"),
            (blank, "g~3ju<C-r>"),
            (blank, "V3jrxu<C-r>"),
            ("|a\nb\nc\nz\ny", ":1,5sort<CR>u<C-r>"),
            ("a\n\nb\n|c", "V3kgqu<C-r>"),
            ("|a\nb\nc\n\td\ne", ":1,4retab!<CR>u<C-r>"),
            ("日本語|x\nabcdefghijk", "aZ<C-o>2ccY<Esc>u"),
            ("abc d|ef\nghi", "aZ<C-o>d0<Esc>u"),
            ("abc def\ngh|i", "aZ<C-o>vkd<Esc>u"),
        ],
        &dir,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// `cases` を比べる。どれも違ってよいと決めた操作（[`Skip`]）に当たらないこと（当たると比べずに通ってしまう）は、
/// Neovim がなくても確かめる
fn assert_compared(name: &str, cases: &[(&str, &str)]) {
    for &(marked, keys) in cases {
        assert_eq!(skipped(marked, keys), None, "{marked:?} {keys:?}");
    }
    let Some(dir) = nvim_temp_dir(name) else {
        return;
    };
    let found = differences(cases, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Insert の `<C-o>` から戻ってまだ何も打たないうちに `<C-r>` で貼ったもの（何行かの番号・名前付きのレジスタ、
/// `<C-r><C-o>`）は、`".` に残らない（Neovim は次に文字を打つまで入力を記録し直さない）
#[test]
fn register_puts_right_after_insert_ctrl_o_are_compared() {
    assert_compared(
        "insert-ctrl-o-put",
        &[
            ("  | \n<i>t</i>", "i<C-r>0<C-o>dis<C-r>1<Esc>v[(W\".p<Esc>"),
            ("a|b\ncd", "yjiX<C-o>0<C-r>0<Esc>G\".p"),
            ("a|b\ncd", "yjiX<C-o>0<C-r>0Y<Esc>G\".p"),
            ("a|b\ncd", "yjiX<C-o>0<C-r>0<C-r>0Y<Esc>G\".p"),
            ("a|b\ncd", "yiwiX<C-o>0<C-r><C-o>0<Esc>G\".p"),
            ("a|b\ncd", "yiwiX<C-o>0<C-r><C-o>0Y<Esc>G\".p"),
            ("a|b\ncd", "yiwiX<C-o>0Y<C-r><C-o>0<Esc>G\".p"),
            ("a|b\ncd\nef", "iR<C-o>dj<C-r>1<Esc>G\".p"),
            ("a|b\ncd", "iR<C-o>dG<C-r>1<Esc>G\".p"),
        ],
    );
}

/// Insert モードの `Ctrl-O` のあとの Visual モードの `~` `g~` は、行の最後の文字を変えても選択の始まりへ戻る
/// （Normal モードの `~` はカーソルを右へ進めるので、行の最後の文字を変えたら行末へ）
#[test]
fn case_toggle_in_visual_mode_after_insert_ctrl_o_is_compared() {
    assert_compared(
        "insert-ctrl-o-visual-tilde",
        &[
            ("b|ar", "a<C-o>v~x<Esc>"),
            ("b|ar", "a<C-o>vg~x<Esc>"),
            ("b|ar", "a<C-o>vhg~x<Esc>"),
            ("b|arz", "a<C-o>v~x<Esc>"),
            ("b|ar", "a<C-o>~x<Esc>"),
            ("b|ar", "a<C-o>vU x<Esc>"),
            ("b|ar", "aa0<C-d><C-o>vgNgngg~a0<C-d><Esc>"),
        ],
    );
}

/// `//` からのコメントのある行の `%`（コメントの外から始めたら、コメントの中の括弧を使わない。文字列の中の `//` は
/// コメントでない）
#[test]
fn percent_around_line_comments_is_compared() {
    assert_compared(
        "percent-comment",
        &[
            ("  // [e] x.] ok!)| ,", "2g0%nm'<C-o><C-o>9<C-o>"),
            ("|a // [e]", "%"),
            ("|a (x) // [e]", "%"),
            ("a |// [e]", "%"),
            ("|(a // ) b)", "%"),
            ("(a // |) b)", "%"),
            ("|(a // x\n b)", "%"),
            ("|(a\n// )\n)", "%"),
            ("a (\nb // (\n|)", "%"),
            ("|// [e] xy", "%"),
            ("|a \"//\" [e]", "%"),
            ("|a \"x\"// [e]", "%"),
            ("|a 'x'// [e]", "%"),
            ("|a '\"' // [e]", "%"),
            ("|a \"x// [e]", "%"),
            ("|a */* // [e]", "%"),
            ("|a *//* [e]", "%"),
            ("|(a // )\nb)", "d%"),
        ],
    );
}

/// 字下げの中からの `it` `at`（最初の空白でない文字から探す。空白だけの行なら行末から）
#[test]
fn tag_objects_from_the_indent_are_compared() {
    assert_compared(
        "tag-indent",
        &[
            ("    <i>t</i> ｆ|ｏｏ", "R<BS><C-w><C-u><Esc>g?at"),
            ("   | <i>t</i> ｆｏｏ", "g?at"),
            ("   | <i>t</i> foo", "dit"),
            ("   | <i>t</i> foo", "vit<Esc>"),
            ("   | <i>t</i> foo", "vatd"),
            ("  |  \n<i>t</i>", "dat"),
            ("<b>\n  |  \n<i>t</i></b>", "dat"),
            ("<b>\n |  </b>", "dit"),
            ("<b>\n |  \n</b>", "vat<Esc>"),
        ],
    );
}

/// オペレータのあとの `v` `Ctrl-V` で形を決めた引用符のテキストオブジェクトは、範囲の後ろの文字まで含める
/// （Neovim の `i"` `a"` は、行の終わりで終わるのでなければ、その文字の手前までの排他的な範囲なので、`v` で包含に
/// 替わる。回数のない `dvi"` は閉じる引用符まで消す）
#[test]
fn forced_quote_objects_are_compared() {
    assert_compared(
        "forced-quote",
        &[
            ("(|b c) 's'", "dvi'"),
            ("x '|sa'", "dvi'"),
            ("x '|sa' y", "dvi'"),
            ("x '|sa'", "cvi'Z<Esc>"),
            ("x '|sa'", "d<C-v>i'"),
            ("x '|sa' y", "yvi'P"),
            ("x |'' y", "dvi'"),
            ("x '|sa' y", "dv2i'"),
            ("x '|sa' y", "dva'"),
            ("x '|sa'", "dv2i'"),
            ("x '|sa'", "dva'"),
            ("x '|sa'", "d<C-v>a'"),
            ("x '|sa' y", "d<C-v>a'"),
            ("x '|sa' y", "d<C-v>2i'"),
            ("x '|sa'  y", "cva'Z<Esc>"),
            ("x '|sa'  ", "dva'"),
            ("x '|sa'  ", "d<C-v>a'"),
            ("'|sa'", "dv2i'"),
            ("x \"|sa\" y", "dvi\""),
            ("|x `sa` y", "dvi`"),
        ],
    );
}

/// Visual モードで重ねた引用符のテキストオブジェクトは、選択を広げる（`vi"` のあとの `i"` は引用符も、
/// `va"` のあとの `a"` は次の文字列も含める）
#[test]
fn quote_objects_grow_in_visual_mode_are_compared() {
    assert_compared(
        "visual-quote-grow",
        &[
            ("x \"|ab\" \"cd\" y", "vi\"i\"d"),
            ("x \"|ab\" \"cd\" y", "vi\"i\"i\"d"),
            ("x \"|ab\" \"cd\" y", "va\"a\"d"),
            ("x \"|ab\" \"cd\" y", "va\"a\"a\"d"),
            ("x \"|ab\" \"cd\" y", "vi\"a\"d"),
            ("x \"|ab\" \"cd\" y", "va\"i\"d"),
            ("x \"|ab\" \"cd\" y", "vi\"i\"a\"d"),
            ("x \"|ab\" \"cd\" y", "vi\"oi\"d"),
            ("x \"|ab\" \"cd\" y", "va\"oa\"d"),
            ("x \"|ab\" \"cd\" y", "va\"oi\"d"),
            ("x \"a|b\" \"cd\" y", "vhi\"d"),
            ("x \"a|b\" \"cd\" y", "vha\"d"),
            ("x \"|abc\" \"cd\" y", "vli\"d"),
            ("x \"|abc\" \"cd\" y", "vla\"d"),
            ("x \"|ab\" \"cd\" y", "vf\"i\"d"),
            ("x \"|ab\" \"cd\" y", "vf\"a\"d"),
            ("x \"ab\" \"c|d\" y", "vF\"i\"d"),
            ("x \"ab\" \"c|d\" y", "vF\"a\"d"),
            ("x \"ab\"| \"cd\" y", "vli\"d"),
            ("x \"ab\"| \"cd\" y", "vla\"d"),
            ("x \"ab\"| \"cd\" y", "vhi\"d"),
            ("|x \"ab\" \"cd\" y", "vli\"d"),
            ("|x \"ab\" \"cd\" y", "vla\"d"),
            ("x \"ab\" \"cd\" |y", "vhi\"d"),
            ("x \"|ab\" \"cd\" y", "vi\"2i\"d"),
            ("x \"|ab\" \"cd\" y", "va\"2a\"d"),
            ("x \"|ab\"\ny", "vji\"d"),
            ("x \"|ab\" \"cd\" y", "Vli\"d"),
            ("x \"|ab\" \"cd\" y", "<C-v>li\"d"),
            ("x \"|ab\" \"cd\" y", "<C-v>i\"i\"d"),
            ("x \"|a\\\"b\" \"cd\" y", "vi\"i\"d"),
            ("x \"|\" \"cd\" y", "vli\"d"),
            ("x '|ab' 'cd' y", "vi'i'd"),
            ("x '|ab' 'cd' y", "va'a'd"),
            ("x \"|ab\" \"cd\" y", "vi\"i\"<Esc>"),
            ("x \"|ab\" \"cd\" y", "va\"a\"<Esc>"),
        ],
    );
}

/// `gc` が当てる行（Neovim の `'[` `']` の行）と、そのあとのカーソル（範囲の始まり。短い行では最後の文字）
#[test]
fn comment_ranges_are_compared() {
    assert_compared(
        "comment-range",
        &[
            ("    x.]\n|bar", "\"_gcB"),
            ("    x.]\n|bar", "gcBj."),
            ("ab\n|cd", "gcb"),
            ("ab |cd\n\nef", "gc2w"),
            ("ab |cd\n\nef", "gc/ef<CR>"),
            ("  ab\n  |cd", "gcb"),
            ("//[e]\n    why?' 0|x1f", "\"2gcgg"),
            ("//ab\n    w|hy", "gck"),
            ("ab\n    why?' 0|x1f", "gck"),
            ("// ab\n    why?' 0|x1f", "gck"),
        ],
    );
}

/// Visual モードを抜けたあと、ほかの行や選んだ行の中で文字を足し消ししてからの `gv` と `` `< `` `` `> ``（Neovim は行と列で
/// 覚えていて、同じ行と列を選び直す）。行を足し消しする編集は、行を追いかけない違い（キーの一覧）なので入れない
#[test]
fn reselecting_after_editing_characters_is_compared() {
    assert_compared(
        "gv-after-edit",
        &[
            ("ab\n|cd\nef", "vl<Esc>ggix<Esc>gvd"),
            ("ab\n|cd\nef", "vl<Esc>ggxgvd"),
            ("ab\nc|def\ngh", "vl<Esc>0xxgvd"),
            ("ab\n|cd\nef", "Vj<Esc>ggix<Esc>gvd"),
            ("ab\nc|de\nfgh", "<C-v>jl<Esc>ggix<Esc>gvd"),
            ("ab\ncd|ef\ngh", "v$<Esc>ggix<Esc>gvd"),
            ("ab\n|cd\nef", "vl<Esc>ggix<Esc>vgvd"),
            ("ab\n|cd\nef", "vl<Esc>ggix<Esc>`>x"),
            ("ab\n|cd\nef", "vl<Esc>ggix<Esc>`<x"),
        ],
    );
}

/// Normal モードで打った Ex コマンドの範囲と行き先の `'<` `'>`（Neovim は直前の Visual モードの選択の行にする）。
/// Visual モードを一度も使っていなければ、マークがないので何もしない（E20）
#[test]
fn visual_marks_in_ex_commands_from_normal_mode_are_compared() {
    assert_compared(
        "ex-visual-marks",
        &[
            ("ab\n|cd\nef", "vl<Esc>:'<,'>d<CR>"),
            ("ab\n|cd\nef\ngh", "Vj<Esc>gg:'<d<CR>"),
            ("ab\n|cd\nef\ngh", "Vj<Esc>gg:'>d<CR>"),
            ("ab\ncd\n|ef\ngh", "Vk<Esc>G:'<,'>d<CR>"),
            ("ab\nc|de\nfgh", "<C-v>jl<Esc>gg:'<,'>d<CR>"),
            ("foo\n|foo\nfoo", "vj<Esc>gg:'<,'>s/o/Z/<CR>"),
            ("ab\ncd\n|ef\ngh", "V<Esc>gg:m'><CR>"),
            ("ab\n|cd\nef", ":'<,'>d<CR>"),
            ("ab\n|cd\nef", ":'>d<CR>"),
        ],
    );
}

/// Visual モードから開いた `:`（コマンドラインに `'<,'>` を入れて開く）で実行したコマンドと、`":` と `@:` `@@`
/// （`'<,'>` の付いたまま覚えるので、`@:` は直前の選択の行にもう一度当たる）。`:` だけの Enter（`'>` の行へ動く）、
/// `'<,'>` を消して打ったコマンド（選択の始まりの行に当たる）、範囲のまま打ったコマンドのあとのカーソル（選択の
/// 始まり）も比べる。`:norm` と `:!` は Shell が動かすので、ここでは比べない（`vim/tests/ex_more.rs` の
/// `repeating_normal_from_visual_mode_runs_on_the_selected_lines`・`bang_from_visual_mode_filters_the_selected_lines`
/// が、選んだ行に頼むことを確かめる）
#[test]
fn colon_register_after_visual_mode_is_compared() {
    let lines = "|aaa\naaa\naaa\naaa";
    let letters = "|abcd\nefgh\nijkl\nmnop";
    assert_compared(
        "visual-colon-register",
        &[
            (lines, "Vj:s/a/b/<CR>\":p"),
            (lines, "Vj:s/a/b/<CR>\":P"),
            (lines, "Vj:s/a/b/<CR>i<C-r>:<Esc>"),
            (lines, "Vj:s/a/b/<CR>j@:"),
            (lines, "Vj:s/a/b/<CR>G@:"),
            (lines, "Vj:s/a/b/<CR>G2@:"),
            (lines, "Vj:s/a/b/<CR>@@"),
            (lines, "Vj:s/a/b/<CR>G@:@@"),
            (lines, "Vj:s/a/b/<CR>G@:jk@@"),
            (lines, "Vj:s/a/b/<CR>GVk<Esc>@:"),
            (lines, "vj:s/a/b/<CR>G@:"),
            (lines, "jVk:s/a/b/<CR>G@:"),
            (lines, "<C-v>j:s/a/b/<CR>G@:"),
            (lines, "Vj:s/a/b/<CR>G@:u"),
            (lines, "Vj:s/a/b/<CR>G@:u<C-r>"),
            (lines, "Vj:y<CR>G@:p"),
            (lines, "Vj:%s/a/b/<CR>\":p"),
            (lines, "Vj3:s/a/b/<CR>\":p"),
            (lines, "Vj:<CR>\":p"),
            (lines, "jVk:<CR>\":p"),
            (lines, "Vj:<Esc>\":p"),
            (lines, "Vj:<C-u><CR>\":p"),
            (lines, "Vj:<BS><BS><BS><BS><BS><CR>\":p"),
            (lines, "Vj:<C-u>2,3s/a/b/<CR>@:"),
            (lines, "Vj:<BS><BS><BS><BS><BS>3s/a/b/<CR>\":p"),
            (letters, "jjVk:<C-u>s/./Z/<CR>"),
            (letters, "jll<C-v>jh:<C-u>s/./Z/<CR>"),
            (letters, "jjVk:<C-u>.,+1d<CR>"),
            (letters, "jllVj:y<CR>x"),
            (letters, "jjllVk:y<CR>x"),
            (letters, "jlvjl:y<CR>x"),
            (letters, "jll<C-v>jh:y<CR>x"),
            (letters, "jjll<C-v>kh:y<CR>x"),
            (letters, "jjll<C-v>kh:<CR>x"),
            (letters, "jVj:s/z/b/<CR>x"),
            (letters, "llvj$:<CR>x"),
            (letters, "v$j:<CR>x"),
        ],
    );
}

/// Visual モードから開いた `:` を Esc（空の入力欄での Backspace も）で閉じたあとのモードとカーソル（Normal モードで
/// 選択の始まり）と、そのあとの `gv`・`j`。Visual モードから開いた `/` を閉じたときは、Visual モードに戻る
#[test]
fn closing_colon_from_visual_mode_is_compared() {
    let letters = "a|bcd\nefgh\nijkl\nmnop";
    assert_compared(
        "visual-colon-close",
        &[
            (letters, "Vj:<Esc>x"),
            (letters, "jVk:<Esc>x"),
            (letters, "jjVk:<Esc>x"),
            (letters, "lvj:<Esc>x"),
            (letters, "jlvkh:<Esc>x"),
            (letters, "jl<C-v>kh:<Esc>x"),
            (letters, "l<C-v>jh:<Esc>x"),
            (letters, "v$j:<Esc>x"),
            (letters, "Vj:<BS><BS><BS><BS><BS><BS>x"),
            (letters, "Vj:s<BS><BS><BS><BS><BS><BS><BS>x"),
            (letters, "Vj:<Esc>gvd"),
            (letters, "lllvjh:<Esc>jx"),
            (letters, "Vj/<Esc>d"),
            (letters, "vj?<Esc>d"),
        ],
    );
}

/// 範囲を受けない Ex コマンドに範囲（Visual モードから開いた `:` の `'<,'>` も）を付けると、E481 で断って何もしない。
/// 最後の行を越える範囲でも E481。名前のない `:w` に一部の行の範囲を付けると E140 で、書かない。どれも Normal
/// モードに戻り、カーソルは選択の始まり。`:w!` は Neovim が範囲の行だけを書く（zz は E140）ので比べない
#[test]
fn a_range_on_a_command_that_takes_none_is_compared() {
    let lines = "a|bc\ndef\nghi\njkl";
    assert_compared(
        "no-range-allowed",
        &[
            (lines, "xjVj:noh<CR>"),
            (lines, "xjVj:set ic<CR>"),
            (lines, "xjVj:reg<CR>"),
            (lines, "xjVj:marks<CR>"),
            (lines, "xjVj:e!<CR>"),
            (lines, "xjVj:red<CR>"),
            (lines, "xjVj:wa<CR>"),
            (lines, "xjVj:w<CR>"),
            (lines, "xjlvj:w<CR>"),
            (lines, "x:1,2noh<CR>"),
            (lines, "x:2,9noh<CR>"),
            (lines, "x:3,2set ic<CR>"),
            (lines, "x:1,2w<CR>"),
            (lines, "x:2w<CR>"),
        ],
    );
}

/// 置換モードで同じ文字を打って上書きしたあと・空の括弧や引用符やタグへの `di(` `di"` `dit` のあとの `Ctrl-R`
/// （Neovim は何も変えなくても段を作り、やり直せる段を捨てる。zz も捨てる）
#[test]
fn redo_after_typing_over_the_same_characters_or_an_empty_object_is_compared() {
    assert_compared(
        "redo-empty",
        &[
            ("|abc", "xuRa<Esc><C-r>"),
            ("|abc", "xuRab<Esc><C-r>"),
            ("|abc", "xuRa<BS><Esc><C-r>"),
            ("|abc", "xuR<BS><Esc><C-r>"),
            ("|abc", "xuRaZb<Esc>u<C-r>"),
            ("|abc", "xuRa<Esc>.<C-r>"),
            ("|ab()", "xuf(di(<C-r>"),
            ("|ab()", "xu$di(<C-r>"),
            ("|ab\"\"", "xuf\"di\"<C-r>"),
            ("|ab''", "xuf'di'<C-r>"),
            ("|ab<a></a>", "xuf>dit<C-r>"),
            ("|ab()", "xuf(ci(<Esc><C-r>"),
            ("|ab()", "xuf(yi(<C-r>"),
            ("|ab()", "xuf(da(<C-r>"),
        ],
    );
}

/// 始めの行や終わりの行を省いた範囲（`:,+1d` は `:.,.+1d`）と、`;` で区切った範囲（後ろを前の行から数える）
#[test]
fn ranges_with_an_omitted_address_are_compared() {
    let lines = "a\nb\n|c\nd\ne\nf";
    assert_compared(
        "omitted-address",
        &[
            (lines, ":,+1d<CR>"),
            (lines, ":,d<CR>"),
            (lines, ":,$d<CR>"),
            (lines, ":2,d<CR>"),
            (lines, ":;+1d<CR>"),
            (lines, ":2;+1d<CR>"),
            (lines, ":4;d<CR>"),
            (lines, ":,+1d<CR>u"),
            (lines, ":,+1y<CR>P"),
        ],
    );
}

/// 回数を付けた `:`（`3:` は `:.,.+2`）のあとの `@:` に回数を付ける
#[test]
fn counted_command_lines_repeated_with_a_count_are_compared() {
    let lines = "|a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk";
    assert_compared(
        "counted-at-colon",
        &[
            (lines, "2:d<CR>2@:"),
            (lines, "3:d<CR>2@:"),
            (lines, ":d<CR>2@:"),
            (lines, "2:d<CR>@:"),
            (lines, "2:s/$/x/<CR>3@:"),
            (lines, "3:s/$/x/<CR>j2@:"),
            (lines, "3:d<CR>u2@:"),
            (lines, "2:d<CR>2@:@:"),
            (lines, "2:d<CR>2@:u"),
            (lines, "2:d<CR>3@:."),
            (lines, "2:d<CR>9@:"),
        ],
    );
}

/// Insert モードの `Ctrl-O` のあとの `q` で記録を止めたマクロ（Neovim は止めた `Ctrl-O` を入れない）。再生すると
/// Insert モードで終わる
#[test]
fn macros_stopped_after_insert_ctrl_o_are_compared() {
    let lines = "|a\nb1\nc\nb2";
    assert_compared(
        "macro-ctrl-o",
        &[
            (lines, "qqAx<C-o>qy<Esc>"),
            (lines, "qqAx<C-o>qy<Esc>j@qZ<Esc>"),
            (lines, "qqAx<C-o>qy<Esc>j@q0Z<Esc>"),
            (lines, "qqAx<C-o>q<Esc>j@q<Esc>"),
            (lines, "qqA<C-o>qy<Esc>j@qZ<Esc>"),
            (lines, "qqAx<C-o>qy<Esc>j@qZ<Esc>u"),
            (lines, "qqAx<C-o>qy<Esc>j@qZ<Esc>."),
            (lines, "qqAx<C-o>qy<Esc>j@qZ<Esc>j."),
            (lines, "qqAx<C-o>qy<Esc>j@q<Esc>j."),
            (lines, "qqAx<C-o>qy<Esc>j@qZ<C-o>0W<Esc>j."),
        ],
    );
}

/// 閉じ括弧の前の字下げと空白だけの行を戻る `i(`（開き括弧で止まる）
#[test]
fn inner_blocks_back_to_the_open_bracket_are_compared() {
    assert_compared(
        "inner-block-indent",
        &[
            ("(\n  |  )", "di("),
            ("  (\n\n   \n  |)", "di("),
            ("(\n\n  |)", "di("),
            ("x(\n  |  )", "ci(Z<Esc>"),
            ("(\n   \n  |)", "vi(d"),
        ],
    );
}

/// `:g` の中のコマンドの範囲と行き先（印の行ごとにその行から読む。`:g` を打った行からは読まない）と、中のコマンドが
/// エラーになった行で止めること（`:s` の見つからないでは止めない）
#[test]
fn global_commands_read_on_each_marked_line_are_compared() {
    assert_compared(
        "global-each-line",
        &[
            ("a\nxb\nc\nxd\n|e", ":g/x/m+1<CR>"),
            ("a\nxb\nc\nxd\n|e", ":g/x/m+1<CR>u"),
            ("a\nxb\nc\nxd\n|e", ":g/x/m+1<CR>u<C-r>"),
            ("xa\nxb\nc\n|xd", ":g/x/m+2<CR>"),
            ("xa\nb\nxc\nd\n|xe", ":g/x/.,+1d<CR>"),
            ("xa\nb\nxc\nd\n|xe", ":g/x/.,+1d<CR>u"),
            ("|xa\nb\nxc\nd\nxe", ":g/x/m+1<CR>"),
            ("|xa\nb\nxc\nd\nxe", ":g/x/m+1<CR>u<C-r>"),
            ("xa\nb\n|xc\nd", ":g/x/m-2<CR>"),
            ("  xa\n  b\n  |xc\n  d", ":g/x/m-2<CR>"),
            ("a\nb\n  xc\nd\n  |xe", ":g/x/.,+1d<CR>"),
            ("|b\nxa\nc\nxd\ne\nxf", ":g/x/s/a/Q/<CR>"),
            ("|b\nc\nd\nxa", "qq:g/x/m-3<CR>Aq<Esc>q@q"),
        ],
    );
}

/// `:m` を戻してやり直したあとのカーソル（Neovim が保存する、足す段と消す段の 2 つとして置く。動かす行・飛び越える
/// 行・その外から打ったもの）
#[test]
fn redo_after_moving_lines_is_compared() {
    let lines = "a\nb\nc\nd\ne\nf\ng";
    let at = |line: usize| {
        let mut marked = lines.to_string();
        marked.insert(2 * line, '|');
        marked
    };
    let cases: Vec<(String, &str)> = vec![
        (at(3), ":6m1<CR>u<C-r>"),
        (at(4), ":6m1<CR>u<C-r>"),
        (at(5), ":6m1<CR>u<C-r>"),
        (at(6), ":6m1<CR>u<C-r>"),
        (at(3), ":2m6<CR>u<C-r>"),
        (at(0), ":3m4<CR>u<C-r>"),
        (at(5), ":3m4<CR>u<C-r>"),
        (at(1), ":1m$<CR>u<C-r>"),
        (at(5), ":1m$<CR>u<C-r>"),
        (at(2), ":7m0<CR>u<C-r>"),
        (at(4), ":5,6m1<CR>u<C-r>"),
        (at(2), ":2,3m6<CR>u<C-r>"),
        (at(3), ":m0<CR>u<C-r>"),
        (at(3), ":m$<CR>u<C-r>"),
        (at(3), ":6m1<CR>u"),
        ("  ab\n  c|d\nef\ngh".to_string(), ":4m0<CR>u<C-r>"),
        ("ab\n|ab\nab\ncd".to_string(), ":4m0<CR>u<C-r>"),
    ];
    let cases: Vec<(&str, &str)> = cases
        .iter()
        .map(|(marked, keys)| (marked.as_str(), *keys))
        .collect();
    assert_compared("move-redo", &cases);
}

/// 最初の行だけの記号（`-` `•`）で終わるコメントの行への `J`（記号を飛ばして、その前の記号でコメントの中と見る）
#[test]
fn joins_after_a_first_line_only_leader_are_compared() {
    assert_compared(
        "join-first-only",
        &[
            ("    // テスト。| -\n    //", "J"),
            ("|// a -\n// b", "J"),
            ("|// a - b\n// c", "J"),
            ("|//-\n// b", "J"),
            ("|// a •\n// b", "J"),
            ("|- a // b -\n// c", "J"),
            ("|a -\n// b", "J"),
            ("|/* a */ -\n// b", "J"),
        ],
    );
}

/// 行単位の Visual で、読むだけのレジスタを付けた変更（`c` と、行全体に当てる `S` `R` `C`）。Neovim は消さずに、
/// 起点の行の行頭とカーソルの前の方から入力を始める（上へ選んだらカーソルの所。`$` なら行末より後ろ）
#[test]
fn read_only_register_changes_over_selected_lines_are_compared() {
    assert_compared(
        "read-only-visual-change",
        &[
            ("ab\nc|d", "Vk$\"/c<Esc>"),
            ("a|bc\nabc", "Vj\"/cZ<Esc>"),
            ("abc\nab|c", "Vk\"/cZ<Esc>"),
            ("abc\nabc|d", "Vk\"/cZ<Esc>"),
            ("    abc\n  ab|c", "Vk\"/c<Esc>"),
            ("abc\nab|c", "vk\"/SZ<Esc>"),
            ("abc\nab|c", "Vk\"/RZ<Esc>"),
            ("abc\nab|c", "vk\"/CZ<Esc>"),
            ("abc\nab|c", "<C-v>k\"/SZ<Esc>"),
            ("abc\nab|c", "<C-v>k$\"/S<Esc>"),
            ("abc\nab|c", "Vk\".c<Esc>"),
            ("abcd\nab|cd\nx", "Vjk\"/cZ<Esc>"),
            ("abc\nabc\nab|c", "Vk\"/cQ<Esc>ll.<Esc>"),
        ],
    );
}

/// まだ直していない、Neovim との違い（`(何が違うか, テキスト, キー)`）
///
/// 広く流して見つかった食い違いを、**直すまでここに置く**。[`the_differences_we_have_not_fixed_are_still_there`]
/// が「今も違う」ことを見張るので、**直すと落ちる**: そのときはこの一覧から外して、合う例を近くのテスト
/// （`vim/tests/` の筋ごとのファイル）に移す。ほかの直しのついでに直っていた取りこぼしにも、ここで気づく。
///
/// 違ってよいと決めた差は、ここでなく [`Skip`] に書く（比べない）。
///
/// 改行で終わるテキストのときだけ出る違いは、ここに置けない（改行で終わるかは `ZZ_VIM_EOL` で決まり、
/// テストは並んで走るので 1 件ずつ切り替えられない）。**最後の空の行の数え方**は、重点モード
/// （`ZZ_VIM_FOCUS=trailing-line ZZ_VIM_EOL=1`）を実行して確かめる
const UNFIXED_DIFFERENCES: &[(&str, &str, &str)] = &[];

/// 重点モード（[`FOCUS`]）は、その筋に当たるキーを**必ず**作る（Neovim は要らない。作るだけなので速い）。
/// ふだんの作り手だと 1500 件に数十件しか出ない（`gc` は 88 件、`gq` は 55 件、`".` は 46 件）
#[test]
fn each_focus_makes_the_keys_of_its_own_thread() {
    // 筋ごとに、どのキーが入っていれば「当たっている」か
    let wanted: &[(&str, &[&str])] = &[
        ("insert-ctrl-o", &["<C-o>"]),
        ("undo-redo", &["u", "<C-r>"]),
        ("comment", &["gc"]),
        ("jumps", &["<C-o>", "<C-i>"]),
        ("replace-erase", &["<BS>", "<C-w>", "<C-u>"]),
        ("format-undo", &["gq", "gw"]),
        ("trailing-line", &["@q", "d"]),
        ("placed-cursors", &["Q", "zq", "<C-l>", "]C", "[C"]),
        // `.` は前の整形の繰り返し（[`format_case`] はそれだけの例も作る）
        ("format", &["gq", "gw", "."]),
    ];
    assert_eq!(wanted.len(), FOCUS.len(), "筋が増えたら、この表にも足す");
    for &(name, hallmarks) in wanted {
        let found = FOCUS.iter().find(|(key, _)| *key == name);
        let Some(&(_, make)) = found else {
            unreachable!("{name} が FOCUS にない")
        };
        let mut rng = Rng(1);
        for _ in 0..300 {
            let keys = make(&mut rng).commands.join("");
            assert!(
                hallmarks.iter().any(|hallmark| keys.contains(hallmark)),
                "{name}: {hallmarks:?} のどれも入っていない: {keys:?}"
            );
        }
    }
}

/// [`UNFIXED_DIFFERENCES`] が今も違うことを見張る（直ったら落ちて、一覧から外すよう言う）。
/// Neovim がないときは比べない
#[test]
fn the_differences_we_have_not_fixed_are_still_there() {
    let Some(dir) = nvim_temp_dir("unfixed") else {
        return;
    };
    let mut fixed: Vec<&str> = Vec::new();
    let mut stalled: Vec<&str> = Vec::new();
    for &(what, marked, keys) in UNFIXED_DIFFERENCES {
        let case = Case::from_marked(marked, keys);
        // Neovim が止まった例は「直った」と言えない（見分けて、別に言う）
        if run_nvim(&case, &dir).is_none() {
            stalled.push(what);
            continue;
        }
        if differences(&[(marked, keys)], &dir).is_empty() {
            fixed.push(what);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        stalled.is_empty(),
        "Neovim が止まったので比べられなかった: {}",
        stalled.join(" / ")
    );
    assert!(
        fixed.is_empty(),
        "もう Neovim と同じになっている。`UNFIXED_DIFFERENCES` から外して、合う例を筋ごとのテストに移す:\n  {}",
        fixed.join("\n  ")
    );
}

#[test]
#[ignore = "Neovim が要る（手で動かす）"]
fn against_nvim() {
    let version = nvim_version();
    assert!(version.is_ok(), "{}", version.unwrap_err());
    let dir = std::env::temp_dir().join(format!("zz-against-nvim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if let (Ok(marked), Ok(keys)) = (std::env::var("ZZ_VIM_TEXT"), std::env::var("ZZ_VIM_KEYS")) {
        compare_one(&marked.replace("\\n", "\n"), &keys, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let cases: usize = setting("ZZ_VIM_CASES", 500);
    let seed: u64 = setting("ZZ_VIM_SEED", 1);
    let wide = setting("ZZ_VIM_WIDE", 1) != 0;
    let sample = match focus() {
        Some(make) => random_sample(cases, seed, &dir, make),
        None => random_sample(cases, seed, &dir, |rng| case(rng, wide)),
    };
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "{} / {cases} 件を Neovim で動かした。違ってよいと決めた操作をしたので比べなかった件数:",
        sample.ran
    );
    for (skip, count) in &sample.skipped {
        eprintln!("  {skip:?}: {count}");
    }
    assert!(
        sample.report.is_empty(),
        "{} / {cases} 件が Neovim と違う。短くしたもの:\n{}",
        sample.failures,
        sample.report.join("\n")
    );
    sample.assert_all_ran(cases, seed);
}

/// ふだんの `cargo test` で、種を決めた少しの例を Neovim と比べる（Neovim があるときだけ。CI の Linux では
/// devShell の Neovim と比べる）。作るキーや zz を変えて、決めていない違いが出たら気づくため。1 件に
/// Neovim を 1 回起こすので、時間がかからないよう少しにする（たくさん比べるのは手で動かす [`against_nvim`]）。
/// 落ちたら、並べた例を `ZZ_VIM_TEXT` `ZZ_VIM_KEYS` で 1 つずつ比べる
#[test]
fn a_sample_of_random_cases_matches_nvim() {
    let Some(dir) = nvim_temp_dir("sample") else {
        return;
    };
    let (cases, seed) = (200, 2);
    let sample = random_sample(cases, seed, &dir, |rng| case(rng, true));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        sample.report.is_empty(),
        "{} / {cases} 件（ZZ_VIM_SEED={seed}）が Neovim と違う。短くしたもの:\n{}",
        sample.failures,
        sample.report.join("\n")
    );
    sample.assert_all_ran(cases, seed);
}

/// [`random_sample`] の結果
struct Sample {
    /// Neovim で動いた件数
    ran: usize,
    /// Neovim から結果を受け取れなかった例（[`NVIM_TIMEOUT`] のうちに終わらなかったなど）の説明。比べていないので、
    /// 食い違いが隠れているかもしれない
    stalled: Vec<String>,
    /// 違ってよいと決めた操作をしたので比べなかった件数（[`Skip::ALL`] の順に、どの変種も）
    skipped: Vec<(Skip, usize)>,
    /// Neovim と違った件数
    failures: usize,
    /// 短くした違う例（40 件まで）の説明
    report: Vec<String>,
}

impl Sample {
    /// どの例も Neovim で動いたこと。動かなかった例は比べていないので、捨てて通さずに落とす（件数が実行ごとに
    /// 変わると、変更の前後で件数を比べられない。Neovim が動かずに比べないまま通ることもない）
    fn assert_all_ran(&self, cases: usize, seed: u64) {
        assert!(
            self.stalled.is_empty(),
            "{} / {cases} 件（ZZ_VIM_SEED={seed}）で Neovim から結果を受け取れなかった（{} 秒で終わらなかったなど）:\n{}",
            self.stalled.len(),
            NVIM_TIMEOUT.as_secs(),
            self.stalled.join("\n")
        );
    }
}

/// 種 `seed` から `cases` 件の例を `make` で作って Neovim と比べる
fn random_sample(cases: usize, seed: u64, dir: &Path, make: impl Fn(&mut Rng) -> Case) -> Sample {
    // xorshift の種は 0 にしない
    let mut rng = Rng(seed.max(1));
    let mut found: Vec<Case> = Vec::new();
    let mut skipped: Vec<(Skip, usize)> = Skip::ALL.iter().map(|&skip| (skip, 0)).collect();
    let (mut ran, mut failures) = (0, 0);
    let mut stalled = Vec::new();
    for _ in 0..cases {
        let case = make(&mut rng);
        let Some(expected) = run_nvim(&case, dir) else {
            stalled.push(format!(
                "keys {:?}\n  before {:?}",
                case.commands.concat(),
                case.marked()
            ));
            continue;
        };
        ran += 1;
        match compare(&case, expected) {
            Ok(Some(_)) => {}
            Ok(None) => continue,
            Err(skip) => {
                if let Some((_, count)) = skipped.iter_mut().find(|(known, _)| *known == skip) {
                    *count += 1;
                }
                continue;
            }
        }
        failures += 1;
        if found.len() < 40 {
            let small = shrink(case, dir);
            if !found.contains(&small) {
                found.push(small);
            }
        }
    }
    let report = found
        .iter()
        .filter_map(|case| {
            let (vim, zz) = differs(case, dir)?;
            let zz = zz.map_or_else(|| "（落ちた）".to_string(), |zz| zz.marked());
            Some(format!(
                "keys {:?}\n  before {:?}\n  nvim   {:?}\n  zz     {:?}",
                case.commands.concat(),
                case.marked(),
                vim.marked(),
                zz
            ))
        })
        .collect();
    Sample {
        ran,
        stalled,
        skipped,
        failures,
        report,
    }
}
