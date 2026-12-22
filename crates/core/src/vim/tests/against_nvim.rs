//! Neovim と比べる差分テスト（たくさん比べるのは手で動かす）
//!
//! Vim の基準は Neovim（`nvim --clean --headless`）。同じテキスト・カーソルに同じキーを送り、Neovim と
//! [`Harness`] のテキストとカーソルを比べる。キーは `feedkeys(…, "tx")` で打ったキーとして渡す（`:normal` は失敗した
//! キーのあとを捨てるので、打ったときと違う）。食い違いは、コマンド・行・語を減らして短くしてから並べる。
//!
//! ```sh
//! cargo test -p zz-core vim::tests::against_nvim -- --ignored --nocapture
//! ZZ_VIM_CASES=5000 ZZ_VIM_SEED=7 cargo test -p zz-core vim::tests::against_nvim -- --ignored --nocapture
//! # 筋を狙って流す（筋の名前は `FOCUS`）
//! ZZ_VIM_FOCUS=block cargo test -p zz-core vim::tests::against_nvim -- --ignored --nocapture
//! # 1 つだけ比べる（カーソルは `|`、行は `\n` で区切る。最後に `\n` を書けば改行で終わるファイル）
//! ZZ_VIM_TEXT='foo\nb|ar\n' ZZ_VIM_KEYS='dk' cargo test -p zz-core vim::tests::against_nvim -- --ignored --nocapture
//! ```
//!
//! 比べる Neovim は `ZZ_NVIM_BIN`（なければ `PATH` の `nvim`）。期待値は Neovim 0.13.0 で確かめた。Neovim でない・0.13 より
//! 古ければ動かさない。ふだんの `cargo test` でも、Neovim があれば種を決めた少しの例
//! （[`a_sample_of_random_cases_matches_nvim`]）を比べ、違ってよいと決めていない違いがあれば落ちる。
//!
//! テキストはファイルとして渡す。改行で終わるファイル（4 件に 3 件）は、Neovim が書いたファイルとそのまま比べる。
//! 改行で終わらないファイルは、Neovim が書くときに足す最後の改行と zz の最後の改行を外して比べる。終わりの空の行は
//! Neovim と同じく行に数えないので、最後の行が空の例も作る。
//!
//! zz の設定で決まるもの（字下げは空白・幅は 4、`J` で空白を 2 つにしない、検索は小文字だけなら大文字と小文字を区別
//! しない（`ignorecase` `smartcase`）、0 で始まる数を 8 進数にしない）は
//! [`ZZ_DEFAULTS`] で Neovim の側を合わせる。filetype は決めない。Neovim が `--clean` でも読み込むプラグイン matchit は
//! 読み込まない（zz の `%` は組み込みの `%`）。
//!
//! 起動したままの Neovim の状態のうち、結果を変えるものは比べる前にそろえる: `''` は 1 行目の行頭、ジャンプリストは
//! 空、名前のないレジスタ（と `"0`）は `R`（zz の側も同じにする）。キーを打ち終えたら、Neovim のカーソルを置ける所へ
//! 寄せてから読む（矩形の `<` などは、次のコマンドまで行末より後ろに残す。zz はコマンドのたびに寄せる）。
//!
//! 作るキー（ステップ 2a と 2b で当てるもの）: 動き（回数も）、オペレータ `d` `y` `>` `<` `gu` `gU` `g~` `g?` と
//! モーション・テキストオブジェクト・重ねた形（`dd` `gUU` `gugu`）・オペレータのあとの `v` `V` `Ctrl-V`、`x` `X` `D` `Y`、
//! `p` `P` `gp` `gP`（レジスタの名前つきも）、`r` `~` `J` `gJ` `Ctrl-A` `Ctrl-X` `]<Space>` `[<Space>`、Visual（文字・
//! 行・矩形）とその中のオペレータ・`o` `O`・`gv`・テキストオブジェクト、印（`m` `'` `` ` ``）、`Ctrl-O` `Ctrl-I`、`u`
//! `Ctrl-R`。打つモードに入るもの（`i` `a` `I` `A` `gI` `gi` `o` `O` `s` `S` `C` `cc` `c` `R`、Visual の `c` `s` `S` `C`
//! `R`、矩形の `I` `A` `c` `s` `$A`。回数も）と、打つモードのキー（文字・Enter・BS・Delete・Tab・`Ctrl-W` `Ctrl-U`
//! `Ctrl-T` `Ctrl-D` `Ctrl-Y` `Ctrl-R`・矢印・Home・End・`Ctrl-O` のあとの Normal のコマンド（動き・`dd` `x` `p`・`.`・
//! `@q`・`u`・`dw` `cw`・Visual のオペレータ）。矩形の入力では、文字・Enter・BS・`Ctrl-W`・矢印・Home・End）、`.`（回数
//! も）、マクロ（`q` で記録して `@q` `2@q` `@@`。記録するキーの `Ctrl-O @q` は `Ctrl-O l` にする）。レジスタは、
//! オペレータ・`x` `X` `D` `Y` `p` `P`・選択に当てる Visual の操作（`p` のほか）・打つモードに入るもの（読むだけの
//! レジスタは除く）の前に付ける。検索: `/` `?`（回数・オフセット付きも。コマンドラインの中の BS・`Ctrl-W`・`Ctrl-U`
//! と、Esc で閉じるもの）、`n` `N` `*` `#` `g*` `g#`、`gn` `gN`（オペレータのあとも）、オペレータのあとの検索、Visual
//! の中の検索と `*` `#`、`Ctrl-O` のあとの検索。パターンは、Vim の正規表現と Rust の `regex` で意味が同じものだけ
//! （[`SEARCH_PATTERNS`]）。Ex: `:s`（フラグ `g` `i` `I` も）`:&` `:&&` `:g` `:g!` `:v`（中は `d` `:s` `norm` `m`
//! `t` `j` `>`）`:norm` `:d` `:y` `:m` `:t` `:j` `:j!` `:>` `:<` `:sort`（`!` `n` `u` `i`）と、範囲（`%` `.,+1` `2,$`
//! など）、`@:` `&`。パターンは Vim と Rust の `regex` で意味が同じ文字だけ（[`EX_PATTERNS`]）、置換文字列は `~` を
//! 使わない（[`REPLACEMENTS`]）。`:g` の中には、Shell に頼むものと空のコマンドを書かない。
//!
//! 作らないキー（まだ当てない・違ってよいと決めたもの）:
//! - `gq` `gw`、文のモーションとテキストオブジェクト（`(` `)` `is` `as`。zz にない）、`gc`
//! - 画面の大きさで決まるもの（`H` `M` `L` `Ctrl-D` など）と、Neovim では差分モードでだけ動く `]c` `[c`
//! - `Space` `Backspace`（zz は行頭・行末で止まる）
//! - 元に戻す・やり直す（`u` `Ctrl-R`）は、最後のコマンドとしてだけ作り、テキストだけを比べる。zz は戻した変更の頭に
//!   カーソルを置き、Neovim と違ってよいと決めている（そのあとのキーはカーソルで結果が変わる）。`Ctrl-O u` は打つ
//!   モードの中でも作り、そのあとに打ったキーがあれば比べない（[`Skip::KeysAfterUndo`]）
//! - 選択が 1 文字より広い Visual でのテキストオブジェクトは、よく使う重ね方（[`WIDENED`]）だけを作る。細かい
//!   広げ方は違ってよいと決めている（[`Skip::WidenedObjectDetails`]）
//! - 文字を読むコマンド（`f` `t` `r` `m` など。それで終わるかもしれない `.` `@` も）の直後の、Neovim の割り当て
//!   （`]<Space>` `[<Space>` と Normal の `Y`）。文字を読むコマンドが失敗すると Neovim は割り当てを捨て、成功しても
//!   割り当ての変更を前の変更と同じ元に戻す段に入れるので、前に `1` を付けて作る
//! - `g?` のあとの `v` `V` `Ctrl-V` に続く `?`（Neovim は検索にする）。重ねた形は `g?g?` で作る
//! - 文字・行単位の Visual の `I` `A` と、zz の打つモードにないキー（`Ctrl-A` `Ctrl-V` など）。どちらも zz にない。
//!   マクロが途中で止まると Visual や打つモードのまま次のキーを受けるので、出たら比べない
//!   （[`Skip::VisualInsertOutsideBlock`] [`Skip::KeyNotTakenInTyping`]）
//!
//! 違ってよいと決めたもので、キーを作るときに避けられないものは、zz で動かして見つけたらその例を比べない
//! （[`Watch`] が見分ける）。見分けは [`Skip`] の変種 1 つずつで、変種の doc に Neovim とどう違うかを書く。
//! [`against_nvim`] は終わりに、変種ごとに比べなかった件数を出す。
//!
//! 打つモード・`.`・マクロ（ステップ 2b）で、違ってよいと決めたもの（端の場合。合わせない）:
//!
//! | 違い | 例 | Neovim | zz |
//! | --- | --- | --- | --- |
//! | Visual の `X` のあとの `.` | `vlX.` | 2 回目は文字の範囲 | 2 回目も行を消す |
//! | Visual のコマンドのあとの、回数付きの `.` | `vlx3.` | 選択の大きさに回数を掛ける | コマンドの回数を置き換える |
//! | 空の行の `C` がレジスタを変えるか | 空の行で `C<Esc>p` | 空にする | 変えない（`D` と同じ） |
//! | 回数付きの Insert の中の上下の矢印の列 | `2i  <Up>x<Esc>` | 列 0 | 保った列 |
//! | `R<C-o>` のあとの入力の `.` | `R<C-o>lab<Esc>0.` | 挿入として繰り返す | 上書きとして繰り返す |
//! | Visual の中で失敗したモーションのあとの `.` | `vEUu.`（`E` が失敗） | 何もしない | `U` を繰り返す |
//! | 打った `Ctrl-W` で区切った入力の `u` のあとのカーソル | `ifoo<C-w>bar<Esc>u` | 入力の終わり | 変更の頭 |
//! | マクロが Visual のまま終わる、行単位の Visual の `@` | `qqvldqVj@q` | Visual を次の行へ持ち越す | 行ごとに抜ける |
//! | `gv` で選び直した選択の `.` が、テキストの終わりを越えるとき | `Vk<Esc>gvd.` を最後の行で | 残りの行を消す | 失敗する |
//! | `gv` で選び直した選択の `.` の大きさ（全角の文字かタブのある行） | `日本` で `vl<Esc>gvd`、`abcd` で `.` | 表示の列で測る（4 文字を消す） | 文字の数で測る（2 文字を消す） |
//! | `gv` で選び直した矩形の `.` が、矩形より短い行に当たるとき | `ab` `c` と空の行で `<C-v>lj<Esc>gvdj.` | 矩形を作り直して当てる | 失敗する |
//! | `Ctrl-O` の中の `.` | `xiy<C-o>.` | `Ctrl-O` の前の変更（`x`） | 区切った今の入力（`iy`） |
//! | Visual の空のレジスタの `p` | | 選択を消してから失敗する | 何も変えずに失敗する |
//! | `"` `.` など（名前付き・番号・クリップボード・文字単位の `-` のほか）の `Ctrl-R` | `vjyo<C-r>"<Esc>` | 打ったものとして入れる（改行に字下げが付く） | そのまま 1 つの編集で入れる |
//! | 行単位のレジスタの `Ctrl-R` | `"ayyo<C-r>a<Esc>` | 2 行以上なら今の行の上に入れる。1 行なら割った行の字下げを変える | カーソルの所にそのまま入れる |
//! | `Ctrl-R` で入れた入力の `.`（レジスタの中身が変わったとき） | `i<C-r>"<Esc>lyl.` | 入った文字を打ち直す | レジスタを読み直す |
//!
//! 写さないと決めた Neovim の細かい動き（よく使うものと易しいものに限る方針。どれも [`Skip`] の変種で比べない）:
//!
//! - `0 Ctrl-D`（打った `0` を消して、字下げを全部消す）と `^ Ctrl-D`（[`Skip::ShiftAfterTypedZero`]）
//! - `Ctrl-R -` で、改行を含む文字単位の `-` を入れるときの決まり（[`Skip::SmallDeleteRegisterWithNewline`]）
//! - Replace モードの `Ctrl-W` `Ctrl-U` が、行頭では上の行へ動くだけになる決まり（[`Skip::ReplaceEraseAtLineStart`]）
//! - `A<C-o>0` が 1 文字の行で行末に入り直さない決まり（[`Skip::LineStartInCtrlOAtLastCharacter`]）と、`A<C-o>dd` で
//!   保ちたい列を残す決まり（[`Skip::ColumnAfterOperatorInCtrlO`]）
//!
//! 検索で、違ってよいと決めたもの（[`Skip`] の変種で比べない）:
//!
//! - `"/` の書き方。zz は Rust の `regex` で書く（`*` の `\<foo\>` は `(?-u:\b)foo(?-u:\b)`。
//!   [`Skip::StarPatternRegister`]）
//! - 失敗した検索のあとの保ちたい列（ほかの失敗したモーションと同じ。[`Skip::FailedMotion`]）と、一巡りして
//!   カーソルの所に着く検索に行頭で当てる大文字・小文字のオペレータ（[`Skip::CaseOperatorAtLineStart`]）
//!
//! 違ってよいかをまだ決めていないもの（仮に比べない。[`Skip`] の変種の doc に「仮」と書く）:
//!
//! - マクロの中で、コマンドラインを Esc で閉じる（[`Skip::EscapeOnCommandLineInMacro`]）
//! - `Ctrl-O` のあとの検索が、オフセットで最後の行の行末へ出る（[`Skip::SearchPastTheEndInCtrlO`]）
//! - `Ctrl-O` のあとのマクロが、途中で失敗して止まる（[`Skip::FailedMacroInCtrlO`]）
//! - 1 つの入力で、`Ctrl-O` のあとに `".` を貼り、もう一度 `Ctrl-O` を打ったあとの `".`
//!   （[`Skip::DotRegisterAfterPutInCtrlO`]）
//! - 打つモードで編集のキーを打ったあとの `".`（[`Skip::EditingKeyInDotRegister`]）と、自動の字下げのあとの
//!   `Ctrl-R -`（[`Skip::BlankPastedAfterAutoIndent`]）
//! - 行末まで伸ばした矩形の Visual の `*` `#`（[`Skip::StarOnBlockToLineEnd`]）
//! - Visual の `gI` `gi`（[`Skip::GInsertInVisual`]）
//! - 回数付きの入力で、入力の始まりが動いたあとの `Ctrl-W` `Ctrl-U`（[`Skip::CountedEraseAfterMovedStart`]）
//! - マクロが打つモードのまま終わったあとに続けて打った入力の `u`（[`Skip::UndoAfterMacroLeftTyping`]）
//! - 範囲付きの `:norm` で、回の中の編集が行の数を変える（[`Skip::NormalRangeFollowsLines`]。設計と Neovim の食い違い）
//! - 空の一致を持つ直前の検索の `n` `N` `gn` `gN`（[`Skip::EmptyMatchSearch`]。設計と Neovim の食い違い）
//! - オペレータのあとの `gI`（[`Skip::OperatorThenLineStartInsert`]）
//! - オペレータのあとの `:`（[`Skip::OperatorThenExCommand`]）と、パターンがなくて断った `:s` の置換文字列を
//!   `&` でくり返す（[`Skip::SubstituteWithoutPattern`]）
//!
//! Ex で、違ってよいと決めたもの（[`Skip`] の変種で比べない）: 後ろ向きの範囲（[`Skip::BackwardsExRange`]）、
//! `:>` `:<` のあとの保つ列（[`Skip::ShiftCommandColumn`]）、最後の行までを消す `:d` のあとの保つ列
//! （[`Skip::ColumnAfterLastLinesDeleted`]。仮）、ASCII の語の文字でない文字を含む語の `*` `#`
//! （[`Skip::StarInsideLongerWord`]）。`:g` の中の合計の知らせは、知らせを比べないので見分けない。範囲の行番号を
//! `,` `;` を挟まずに続けた Ex（[`Skip::JoinedExAddresses`]）と、`q:`（[`Skip::CommandLineWindow`]）と、行末から消した `Ctrl-O` のあとの
//! オペレータ（[`Skip::LineEndAfterOperatorInCtrlO`]）は、違ってよいかをまだ決めていない（仮）
//!
//! 印と、マクロが Visual の中で止まったあとのキーで、違ってよいかをまだ決めていないもの（仮）: 行を動かす編集の前の
//! 飛ぶ前の位置とジャンプリスト（[`Skip::JumpAfterMovedLines`]）、文字単位で行をまたいで消したあとの印
//! （[`Skip::MarkAfterCharwiseJoin`]）、行頭で Enter を打って割った行の印（[`Skip::MarkAfterEnterAtLineStart`]）、
//! 字下げにタブがある行の `>` `<`（[`Skip::ShiftOverTabIndent`]）、Visual の選択の頭のタブ
//! （[`Skip::TabAtVisualHead`]）、最後の選択の行を最後の行まで消したあとの `` `< ``
//! （[`Skip::SelectionMarkAfterLastLinesDeleted`]）、オペレータを飛ぶ動きに当てたあとの `''`
//! （[`Skip::ContextAfterOperatorInPlace`]）、改行を含む `".` を貼る（[`Skip::DotRegisterWithNewline`]）、Visual の
//! `r<CR>`（[`Skip::VisualReplaceWithNewline`]）、`gv` の行単位の選択に当てた変更の `$` のあとの `.`
//! （[`Skip::SizedLinesDotAfterDollar`]）、空の行だけの矩形に行単位で貼る（[`Skip::LinesPutOverEmptyBlock`]）
//!
//! zz に入れないと決めたもの: Normal の `U`（[`Skip::LineUndo`]）
//!
//! Neovim の不具合として合わせないもの（Vim 9.1 は zz と同じ。[`Skip`] の変種で比べない）:
//!
//! - 同じ Visual の中で `a` `i` `o` `r`（大文字も）を探す `f` `t` `F` `T` のあとの、回数付きの矩形の `I` `A`。Neovim は
//!   そのあとに打ったキーまで文字として打ち直す（[`Skip::CountedBlockInsertAfterFind`]）

use std::num::NonZero;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::config::ClipboardSync;
use crate::pattern::Direction;
use crate::vim::command::{
    BlockReach, Command, CommandKind, Count, InsertAt, MarkName, Motion, ObjectKind, Operation,
    Operator, PutCursor, PutSide, RegisterName, Replay, Scope, SelectionEnd, Target, TextObject,
    VisualKind, Way,
};
use crate::vim::harness::Harness;
use crate::vim::machine::Taken;
use crate::vim::mark::{JumpList, Mark, Marks};
use crate::vim::motion::{Reach, Reaching};
use crate::vim::parse::tests::inputs;
use crate::vim::parse::{Context, Parsed, Pending, Recording, parse};
use crate::vim::register::{Register, RegisterKind, RegisterSource};
use crate::vim::state::{CommandLine, LastChange, LastVisual, Mode, Rejoin, Resume};
use crate::vim::step::Queued;
use crate::vim::text::block::corner_columns;
use crate::vim::text::{CursorEnd, DisplayColumn, VimText};

/// 差分テストが「比べない」と決める見分け（1 つにつき変種 1 つ）。変種の doc に、Neovim とどう違うかを書く
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    /// 失敗したモーション（最後の行で回数付きの `$` `g_`、テキストの先頭の `b` `B` `ge` `gE`、テキストの終わりの
    /// `w` `W`（行末で打った `Ctrl-O` のあとでは `e` `E` も）、付けていない印への `` `a `` `'a`、見つからない `/` `?` `n` `N`。オペレータのあとも）と、失敗したテキストオブジェクト。Neovim は失敗
    /// しても `j` `k` で保つ列を変え、zz は失敗したモーションは何も変えない
    FailedMotion,
    /// カーソルがもう段の最初の空白でない文字にあって動かない `g^`（オペレータのあとも）。Neovim は `j` `k` で保つ
    /// 列を 0 にする
    ScreenLineStartInPlace,
    /// 行頭で、大文字・小文字のオペレータ（`g?` も）に動かないモーションを付ける（`gu0` `g~h` `gU^`、テキストの先頭の
    /// `g~{`、オペレータのあとの `v` で空にした範囲 `g~v~`、一巡りしてカーソルの所に着く検索 `g~n` `g~*`）。Neovim
    /// は 1 行目ではカーソルの 1 文字を、ほかの行では行全体を変え、zz は何も変えない
    CaseOperatorAtLineStart,
    /// 最後の行で 3 行以上をつなごうとする `J` `gJ`（`3J`）。Neovim は行頭へ動き、zz は何もしない
    JoinFromLastLine,
    /// 行を足す・消す・2 行以上を変える編集（行単位の Visual で貼るのも）の前から覚えていた飛ぶ前の位置
    /// （`''` など）とジャンプリスト（`Ctrl-O` `Ctrl-I`）を使う。Neovim は消えた行の位置を、同じ行のジャンプ
    /// リストの位置を 1 つにまとめる（列は見ない）・`''` を前に覚えていた位置に戻す（`checkpcmark`）などの細かい
    /// 決まりで動かし、zz はその一部を写していない（`dG` のあとの `3<C-o>` と `''` など。`:m` は比べる。仮）
    JumpAfterMovedLines,
    /// テキストを変えるコマンドが何も変えなかったあとの `u` `Ctrl-R`（字下げのない行の `<`、小文字だけの `gu`、打つ
    /// モードの最後の行の行末の `Del`、Replace モードで何も消さない BS、一致した所を同じ文字列に置き換えた `:s`
    /// `&`、並んだ行の `:sort`、空の行の `x` を当てた `:norm` など）。
    /// Neovim は何も変えない段を作り、zz は作らない。空の行を含む範囲に `:norm x` などを当てたあとの `u` も、
    /// Neovim は何も変えなかった空の行も段に入れていて、カーソルをそこへ動かすことがある
    EmptyUndoStep,
    /// 単語のテキストオブジェクトが行の終わりを越えそうなとき: カーソルから行末まで空白だけ（空の行も）の `aw` `aW`、
    /// 後ろに空白のない行の最後の単語の `aw`（矩形で違いが出る）と、回数を付けて行末に届く `3iw` `2aW` など。
    /// Neovim は次の行まで広げ（届かなければカーソルを動かして失敗し）、zz は行の中にとどめる
    WordObjectPastTheLine,
    /// テキストの最後の行が空で、その上にカーソルがあるときの `iw` `iW`。Neovim は前の行の最後の文字まで戻って選び、
    /// zz は空の行だけを選ぶ
    InnerWordOnEmptyLastLine,
    /// 括弧のテキストオブジェクトで、カーソルを囲む組も同じ行の後ろの組もないとき（zz は失敗する。`.` でくり返した
    /// ときと、`.` が `vi(` の選択を作り直すときも）。Neovim は次の行より後ろの組を選ぶ
    BracketObjectPastTheLine,
    /// 選択が 1 文字より広い Visual でのテキストオブジェクトのうち、違ってよいと決めた細かい広げ方: 単語が行の終わりに
    /// 届く（Neovim は次の行へ）、開き括弧から始まる選択、広げられ
    /// ない括弧とタグ、複数バイトの文字で終わる文字列の中身（Neovim は中身を選んでいるとみない）、`\` のある行の
    /// 引用符、行頭の引用符から前へ広げる `i"`
    WidenedObjectDetails,
    /// 2 つの文字列の間（行頭から数えて偶数個の引用符のあとで、後ろにも引用符がある所）で引用符のテキストオブジェクト
    /// を当てる。zz は次の文字列を、Neovim は前の文字列の閉じ側から次の引用符までを選ぶ
    QuoteBetweenStrings,
    /// 全角の文字かタブにかかる矩形（Visual の矩形。オペレータのあとの `Ctrl-V` と、矩形で当てた変更の `.` は、どこまで
    /// 届くか分からないので、届きうる行に全角の文字かタブがあるとき）と、矩形のレジスタを貼る列が全角の文字かタブの
    /// 途中に当たるとき。zz は端にかかった文字を丸ごと含め、Neovim は空白に割る
    BlockOverWideCharacters,
    /// 行のないテキスト（空のテキスト）での `p` `P`（Visual でも）と、空の 1 行だけのテキストか、すべての行を選んだ
    /// 行単位の Visual での `p` `P`（`.` で選び直したときも）。Neovim は行のないバッファ（すべての行を消したあと・Visual で選択を消したあと）に
    /// 貼ると、空の行を残す（`ab` で `ddp` は空の行と `ab`）。選択を消して行がなくなったときは、カーソルを最後の行の
    /// 行末へ動かす。空のテキストで打つモードに入ったときも同じで、Neovim は打ったあとの行に改行を付ける（`O` は
    /// 空の行を残す）。空のテキストに行を足す・書く Ex コマンド（`:t.` `:s/^/x/`）と `&` も、Neovim は空の 1 行が
    /// あるとみて、改行で終わる行にする
    EmptyText,
    /// 改行で終わらないテキストで、最後の行を空にする（`x` `D` `r<CR>`、空の行の下の最後の行を消す `dd` など）。zz は
    /// 最後の改行のあとの空の行を行に数えないので、空になった最後の行は行でなくなり（テキストは改行で終わる）、
    /// Neovim は空の行として残す。違ってよいかは決めていない
    OpenLastLineEmptied,
    /// まだ何も入力していない `".` を `gp` `gP` で貼る（Visual でも）。Neovim は E29 で失敗したうえで、カーソルを
    /// 1 文字右へ動かし（貼ったものの後ろへ動かす `l` を、貼れたかを見ずに打つ）、zz は何もしない。違ってよいかは
    /// 決めていない。`Ctrl-O` のあとでは
    /// `p` `P` でも、Neovim はカーソルを動かしたり、マクロを止めずに続けたりする
    DotRegisterPutBeforeInsert,
    /// 改行を含む `".` を、字下げのある行か Visual で貼るか、改行の隣に空白がある `".` を貼る。Neovim は打つモードで
    /// 打ち直すので、貼った所の字下げが入り、改行の後ろの空白が消える。zz は入った文字を貼る（仮）
    DotRegisterWithNewline,
    /// `$` で行末まで動かした（保つ列が行末の）文字単位の Visual の `Ctrl-A` `Ctrl-X`。Neovim は、選択の終わりに
    /// かかった数を行末まで読み（`{d}` と `  0x1f` の 2 行の x の上で `vgg$<C-a>` は `0x20`）、zz は選択の中だけを
    /// 読む（同じキーで `1x1f`）。違ってよいかは決めていない
    NumberPastTheSelectionAfterDollar,
    /// 行末まで（`$`）の矩形で取ったものを貼る（設計で決めた違い）。Neovim は矩形の左端に届かない行を矩形の幅より
    /// 1 つ多い空白にし、貼るときはほかの行を矩形の幅までしか埋めない。zz はほかの行を矩形のいちばん広い行まで埋める
    BlockToLineEndPut,
    /// どの行も右端に届かない矩形（空の行だけの矩形、Visual の `g$` で改行の上まで広げた矩形）で取ったものを貼る。
    /// Neovim はレジスタに矩形の幅を覚え、貼るとき後ろに文字がある行を矩形の幅まで空白で埋める（空の行の矩形を
    /// `ab` の前に貼ると ` ab`）。zz のレジスタは行の中身だけを持ち、いちばん広い行までしか埋めない。違ってよいかは
    /// 決めていない
    BlockWiderThanItsRows,
    /// 矩形の左端に届かない行がある矩形をレジスタに取って（`y` `d` `c` と、Visual の `p` `gp` `gP`）貼る。Neovim は
    /// その行を矩形の幅の空白として取り、zz は空の行として取る。違ってよいかは決めていない（行末まで（`$`）の矩形では、違ってよいと決めている）
    BlockTakenOverShortLines,
    /// 打つモードのキー（Space・Backspace・Delete・Tab・矢印・Home・End・`Ctrl-W` `Ctrl-U` `Ctrl-T` `Ctrl-D`
    /// `Ctrl-Y`）を、打つモードの外でコマンドとして打つ（打つモードに入るコマンドが失敗したとき）。zz の Normal の
    /// Space と Backspace は行頭・行末で止まり（2a で決めた違い）、ほかは画面の動き・窓のコマンドか、zz が受けない
    TypingKeyOutsideTyping,
    /// 打つモードの中で矢印・Home・End を打った入力を `.` でくり返す。zz は矢印で入力を区切り、矢印のあとに打った
    /// キーだけをくり返す（設計で決めた違い）。Neovim 0.13 は矢印も打ち直す
    ArrowThenDot,
    /// `Ctrl-R`（`Ctrl-R Ctrl-R` なども）で入れた入力を `.` でくり返すとき、入れたあとにレジスタの中身が変わって
    /// いる（くり返す変更が書き換える `C<C-r>"<Esc>.` も）。zz はレジスタを読み直し（利用者が決めた違い）、Neovim
    /// は入った文字を打ち直す
    RegisterThenDot,
    /// 文字・矩形の Visual（行単位から `iW` などで変えたものも）の `X` `D` `C` `S` `R`（選んだ行の全体に当てる）を
    /// `.` でくり返す。Neovim は選び直した
    /// 範囲に、行の全体でなく文字の範囲として当てる（`vlX` のあとの `.` は 2 文字を消す）。zz は行の全体に当てる
    /// （2b で違ってよいと決めた）
    WholeLinesFromVisualThenDot,
    /// 行単位のレジスタを `Ctrl-R`（`Ctrl-R Ctrl-R` なども）で入れる。zz は中身をそのまま 1 つの編集でカーソルの所に
    /// 入れ（利用者が決めた違い）、Neovim は 2 行以上なら `P` と同じく今の行の上に入れてカーソルを今の行の行頭へ
    /// 動かし、1 行なら行を割ったあとの行の字下げを変える
    LinewiseRegister,
    /// 回数を付けた `.` で、Visual で当てた変更をくり返す。Neovim は回数を `3v` のように選択の大きさに掛け、
    /// さらに選び直した範囲から数え直す。zz はコマンドの回数を置き換える。回数を付けた Visual の `I` `A`（`2I`）を
    /// `.` でくり返すときも、Neovim はその回数を捨て、zz は残す（2b で違ってよいと決めた）
    CountedVisualDot,
    /// 空の行での `C`（`c$`）`cg_` `ce` と `ciw` `ciW`。Neovim は空の文字列をレジスタに入れ（どれも終わりを含む動きなので、
    /// 範囲が空にならない）、zz はレジスタを変えない（2b で違ってよいと決めた）
    EmptyChangeOnEmptyLine,
    /// 回数を付けて入った打つモードで、`<Up>` `<Down>` か `Ctrl-O` を打つ。Neovim は回数のあるときは保ちたい列を
    /// 置き直さず、入る前の列を使う（`2i  <Up>` は列 0 へ動く）。zz は打っていたカーソルの列を使う（2b で違って
    /// よいと決めた）
    ColumnInCountedInsert,
    /// `Ctrl-Y`（上の行の文字を写す）を含む入力を、`.` か回数でくり返す。zz は `Ctrl-Y` を打ち直し（設計で決めた
    /// こと: 入力はいつも打ったキーで覚える）、Neovim は写した文字を打ち直す
    CopiedCharacterRetyped,
    /// 空のレジスタを Visual で貼る。Neovim は選択を消してから失敗し、zz は何も変えずに失敗する（失敗した `Step` は
    /// 編集を持たない、と 2a で決めた）
    VisualPutOfEmptyRegister,
    /// `gv` で選び直した（大きさで覚えた）選択に当てた変更を、下に行が足りない所で `.` でくり返す。Neovim は最後の
    /// 行までの選択にして当て、zz は選び直す動きが失敗して何もしない（2b で違ってよいと決めた）
    SizedVisualDotPastTheEnd,
    /// `gv` で選び直した行単位の選択に当てた変更を、`$` のあとの `.` でくり返す。Neovim は選び直すときに保つ列を
    /// 置き直し、zz は行末のまま当てる（仮）
    SizedLinesDotAfterDollar,
    /// `gv` で選び直した文字・矩形の選択に当てた変更を `.` でくり返すとき、選び直した選択の行か、`.` が当たる行に
    /// 全角の文字かタブがある。zz は選択の大きさを文字の数で覚え、Neovim は表示の列で覚える（`日本` で
    /// `vl<Esc>gvd` のあと、`abcd` の上の `.` は、Neovim は 4 文字を、zz は 2 文字を消す）。違ってよいと決めた
    SizedVisualDotOverWideCharacters,
    /// `gv` で選び直した矩形に当てた変更を `.` でくり返すとき、`.` が当たる行に、矩形の右端に届かない行がある。
    /// Neovim は表示の列で矩形を作り直して当て、zz は短い行で右へ動けずに失敗する。違ってよいと決めた
    SizedBlockDotOverShortLines,
    /// 打つモードで、矢印のあと文字を打つ前に、そのまま入れるレジスタ（`Ctrl-R -` `Ctrl-R Ctrl-O` など）を入れ、
    /// あとで BS・`Ctrl-W`・`Ctrl-U` を打つ。Neovim は、そのあとに打った文字から入力が始まったとみて、入れた文字の
    /// 手前で止まる。zz は矢印の所から始まったとみる。Neovim の癖として合わせない
    PasteAfterArrowErased,
    /// 矩形の `I` `A` `c` などで、Enter か `Ctrl-R` を打つ。zz は選んだ行にカーソルを並べた Insert として打ち
    /// （設計で決めたこと）、Neovim は最初の行だけに打って、抜けるときに下の行へ写す（途中で改行したら写さない。
    /// `Ctrl-R` で入れたものは写すとは限らない）
    BlockTypingKey,
    /// 矩形の `I` `A` `c` などで、矢印・Home・End を打つ。zz はどの行のカーソルも動かして打ち続ける（設計で決めた、
    /// カーソルを並べた Insert の形）。Neovim は最初の行のカーソルだけを動かし、抜けるときに、最初の行から出て
    /// いなければ増えた分を下の行へ写して矩形の左の列へ戻り、出ていれば写さない
    BlockTypingMove,
    /// 矩形の `I` `A` `c` などで、入力の始まりにいるカーソルがあるときに BS・`Ctrl-W`・`Ctrl-U` を打つ（入力の前の
    /// 文字や改行を消す）。zz はどの行でも消す（設計で決めた、カーソルを並べた Insert の形）。Neovim は最初の行
    /// だけで消し、抜けるときに最初の行が増えていなければ下の行へ写さない（打った分をちょうど消して抜けたときも。
    /// zz は `A` で短い行を埋めた空白を残す）
    BlockTypingErasePastStart,
    /// Replace モードの `Ctrl-U` `Ctrl-W` を、`.` か回数でくり返す。行頭では、Neovim は打ったときは前の行の行末へ
    /// 動き（既定の割り当てが前に付ける `<C-G>u` が入力の始まりを置き直すため）、くり返すときは割り当てを通さない
    /// ので前の行とつなぐ。zz はどちらも動く。Neovim の癖として合わせない
    ReplaceEraseRepeated,
    /// `.` やマクロの中で失敗した、1 文字を読むコマンド（`r` `f` `t` `m` など）のすぐあとの、Neovim の既定の割り当て
    /// （`[<Space>` `]<Space>`、Normal の `Y`、Visual の `@`）。Neovim は割り当てを捨て、zz は当てる。Neovim の癖として
    /// 合わせない（打ったキーでは、作るときに割り当ての前に回数を付けて避ける。[`ends_with_char`]）
    MappingAfterFailedCharCommand,
    /// Replace モードで `Ctrl-O` のあとに打った入力の `.`。Neovim は `i` で打ち直し（上書きでなく挿入になる）、zz は
    /// `R` で打ち直す（2b で違ってよいと決めた）
    ReplaceRetypedAfterCtrlO,
    /// 失敗した `Ctrl-A` `Ctrl-X`・貼り付け（空のレジスタの `p` など）・Visual で当てた変更（最後の行の `VJ` など）の
    /// あとの `.`。Neovim は失敗したそれらも直前の変更に覚え、zz は成功したコマンドだけを覚える（設計で決めたこと）
    FailedChangeThenDot,
    /// Visual で前へ進む語の動き（`w` `e` `E` など）・検索（`n` `/foo<CR>` など）か画面の行の動き（`gj` `gk`。回数の
    /// 分は動けなかった `2gk` など）か、カーソルを行の頭へ動かしたテキストオブジェクト（最後の 1 行だけの段落の
    /// `Vip`）が失敗してから当てた変更の `.`。Neovim は、失敗した動きを選び直すキーに残すことがあり（`k` や `b` の失敗は
    /// 残さない）、くり返して失敗すると `.` をやめる。zz は失敗したキーをいつも残さない（2b で違ってよいと決めた）
    FailedMotionInVisualThenDot,
    /// 打つモードの `Ctrl-W` `Ctrl-U`（Neovim の既定の割り当ては、前に `<C-G>u` を付ける）で段を切ったあとの `u`
    /// `Ctrl-R`。Neovim は、切った段を戻すとカーソルを切ったときの位置に置き、マクロの中で切っても段を分ける。
    /// zz は戻した変更の頭に置き、マクロは `u` 1 回で全部を戻す（マクロは設計で決めた違い。カーソルの位置は 2b で
    /// 違ってよいと決めた）
    UndoAfterCut,
    /// 行単位の Visual で、Visual に入る・抜けるキー（`v` `V`）を含むマクロを `@` で流す。zz は行ごとに Normal から
    /// 流し、Neovim は行ごとの `:normal` で、前の行で入った Visual を次の行へ持ち越す（2b で違ってよいと決めた）
    VisualLinePlayAcrossModes,
    /// `Ctrl-O` のあとの `.`（`Ctrl-O` のあとに流すマクロの中も）で、`Ctrl-O` が今の入力を直前の変更として覚え
    /// 直していたとき。zz は区切った今の入力をくり返し（2b で決めた違い）、Neovim は `Ctrl-O` の前の変更をくり返す
    DotInCtrlO,
    /// `Ctrl-O` のあとに流したマクロが、中のコマンド（一致のない検索や `fz` など）の失敗で止まる。Neovim は
    /// 打つモードに戻らずに Normal に残り、zz は打つモードに戻る（仮）
    FailedMacroInCtrlO,
    /// `Ctrl-O` のあとのオペレータ（`x` `dd` `Vd` など）で、カーソルが行の最後の文字に止まり、オペレータの前に
    /// 保っていた列がそれより右にある。Neovim はオペレータのあとも保ちたい列を残し、入り直すときに行末へ動く。
    /// zz はオペレータで保ちたい列を消し、カーソルの所に入り直す（写さないと決めた Neovim の細かい動き）
    ColumnAfterOperatorInCtrlO,
    /// 自動の字下げ（`o` `O` `S` `cc` と打つモードの Enter）のあと何も打たずに、`-` レジスタ（`Ctrl-R -`。
    /// `Ctrl-R Ctrl-R -` なども）で空白で終わる文字列を入れる。Neovim 0.13 は `-` を入れたあとも字下げしたままと
    /// みて、Esc で行末の空白を消し（`-` が `"ab "` なら `ab`。ほかのレジスタでは消さない）、zz は入れた文字列を
    /// 残す（仮）
    BlankPastedAfterAutoIndent,
    /// `.` レジスタ（`".p`、打つモードの `Ctrl-R .`）を、最後の入力で BS・Del・Tab・`Ctrl-H`・`Ctrl-W`・`Ctrl-U`・
    /// `Ctrl-D`・`Ctrl-T` を打ったあとに読む。Neovim は打ったキーをそのまま覚えて打ち直し（`ix<C-w>y` は `x^Wy`。
    /// 入力の始まりより前も消し、字下げも変える）、zz は入れた文字列だけを覚える（仮）
    EditingKeyInDotRegister,
    /// 行末まで伸ばした（`$`）矩形の Visual で、動く側の端の列が反対の端の列より左か同じか、反対の端が空の行にある
    /// ときの `*` `#`。Neovim の既定の
    /// 割り当ては、そのときは行末まで伸ばしたことを見ずに、両端の列の間だけで探す文字列を作り（`abc` と空の行で
    /// `<C-v>j$*` は `\Va\n`）、zz は行末まで取る（仮）
    StarOnBlockToLineEnd,
    /// Visual で `gI` `gi` を打つ（止まったマクロが Visual に残したまま `@@` で流すときなど）。Neovim は行頭へ、
    /// `gi` では最後に入力した所へ動いてから鳴らし、zz は動かずに鳴らす（仮）
    GInsertInVisual,
    /// マクロが打つモードのまま終わった（`<C-o>j` が失敗して止まったなど）あとに、続けて打ってから `u` `Ctrl-R` で
    /// 戻す。Neovim はマクロのあとに打ったキーから段を分け、zz はマクロと同じ入力の段に続ける（仮）
    UndoAfterMacroLeftTyping,
    /// 回数付きの入力で `Ctrl-W` `Ctrl-U` を打ち、入力の始まりが動く（`Ctrl-T` `Ctrl-D` で字下げを変えた、改行や
    /// 始まりより前を消したなど）。くり返す回で、zz は動いた入力の始まりで止まり、Neovim はそこで止まらずに字下げの
    /// 後ろか語の頭まで消す（`  -` で `2a<C-t>a<C-u><Esc>` は `-` も消す。仮）
    CountedEraseAfterMovedStart,
    /// 始めの行が終わりの行より後ろの Ex の範囲（1 行のテキストで `:2,$s/a/b/`。`@:` も）。Neovim は入れ替えてよいかを
    /// 聞き、y か n を打つまで次に打つキーを答えに取る。zz は聞かずに入れ替える（入れ替えても最後の行を越えるので
    /// E16。違ってよいと決めている）
    BackwardsExRange,
    /// Ex の `:>` `:<`（`:g` の中も・`@:` も）で、上下に動くときに保つ列が変わる。Neovim は打つ前の列のまま、zz は
    /// 動いた先の列にする（違ってよいと決めている）
    ShiftCommandColumn,
    /// カーソルの下の、最後の行までを Ex の `:d` で消す（カーソルは残った最後の行の、同じ所のまま）。消した最初の行に
    /// 保っていた列があれば、Neovim は上下に動くときに保つ列をそのまま残し（`abcd` の d から空の行へ `j` で動いて
    /// `:$d` のあとの `k` は d へ）、なければカーソルの列にする。zz はどちらもカーソルの列にする（仮）
    ColumnAfterLastLinesDeleted,
    /// Visual で、選択の頭へ動いたカーソルがタブの上にあり、そのまま Visual を抜けてからほかの行へ動く。保つ列を、
    /// Neovim はタブの始めの列に、zz は Normal と同じくタブの終わりの列にする（仮）
    TabAtVisualHead,
    /// 最後の選択の端の行を、テキストの最後の行まで消したあとの、その端の印（`` `< `` `'>` など）。Neovim は失敗し、
    /// zz は残った最後の行へ動く（仮）
    SelectionMarkAfterLastLinesDeleted,
    /// オペレータを飛ぶ動き（`G` `%` `}` など）に当てて、カーソルの所から後ろを変えたあとの `''`。Neovim は、編集の
    /// あとのカーソルが当てる前の位置から離れていれば（行末から寄った・打った文字の後ろにいるなど）、当てる前の位置を
    /// 覚え、zz は覚えない（仮）
    ContextAfterOperatorInPlace,
    /// 字下げにタブがある行をずらす `>` `<`（`:>` `:<` と、`:norm` の中も）。Neovim は字下げ全体を
    /// 'expandtab' の空白で入れ直し、zz はタブで字下げした行にタブを足し引きする（仮）
    ShiftOverTabIndent,
    /// 範囲付きの `:norm` と行単位の Visual の `@` で、回の中の編集が行の数を変える。zz はまだ流していない行を編集に
    /// 合わせて追い、Neovim は行の番号のまま流す（最後の行より後ろなら最後の行で。仮）
    NormalRangeFollowsLines,
    /// 直前の検索のパターン（`:s/^/x/` `:g/$/…` で決めたものも）が、今のテキストに空の一致（`^` `$` `a*` など）を
    /// 持ち、それを `n` `N` `gn` `gN`（オペレータのあとも）で使う。zz の検索は空の一致を取らず、Neovim は取る（仮）
    EmptyMatchSearch,
    /// オペレータのあとに `:` を打つ（失敗した `gn` のあとの `d` が待ったままのときなど）。Neovim は Ex コマンドを
    /// 動きとして当てる（`d:1,2s/a/x/<CR>` は置換してから、動いた所までを消す）。zz はオペレータのあとの `:` を
    /// 受けず、オペレータを捨てて残りのキーをコマンドとして読む（仮）
    OperatorThenExCommand,
    /// 1 つの入力で、`Ctrl-O` のあとに `".` を貼り（`p` `P`）、もう一度 `Ctrl-O` を打ったあとの `".` と `.`。Neovim は
    /// 2 回目の `Ctrl-O` のあとに打ったキーも文字として `".` に入れ（`i1<C-o>".P<C-o>l<Esc>` の `".` は `l`）、あとの
    /// 入力のあとにも残ることがある。zz は打った文字だけを覚える。Neovim の癖として合わせない（仮）
    DotRegisterAfterPutInCtrlO,
    /// オペレータのあとに `gI` を打つ（失敗した `gn` のあとの `d` が待ったままのときなど）。Neovim は行頭へ動いてから
    /// オペレータを捨て、zz は動かずに捨てる（仮）
    OperatorThenLineStartInsert,
    /// パターンがなくて断った `:s`（直前の検索がないときの `:s//x/`）のあとの、置換をくり返す `&` `:&` `:&&`。
    /// Neovim は断っても置換文字列とフラグを覚え、あとの `:g` のパターンと合わせて置換する。zz は何も覚えない（仮）
    SubstituteWithoutPattern,
    /// ASCII の語の文字でない文字を含む語（`ｆｏｏ` `日本`）の上の `*` `#`（オペレータのあとも、`.` でくり返した
    /// ときも）で、その語がもっと長い語の中にもある。zz は ASCII の語の文字だけを境目に数え、長い語の中でも止まる
    /// （設計で決めた違い）。Neovim は `iskeyword` と文字の種類で語を分け、長い語の中は飛ばす
    StarInsideLongerWord,
    /// 範囲の行番号のすぐ後ろに、`,` `;` を挟まずに別の行番号（`$` `.` `'a` `%`）を続けた Ex（Visual から開いた
    /// `:'<,'>` の後ろに範囲を打ったときに出る。`:'<,'>$m$`）。Neovim は後ろの行番号を読み飛ばして当て（`:2$d` は 2 行目
    /// を消す）、zz は読めないコマンド（E492）にする（仮）
    JoinedExAddresses,
    /// `q:` `q/` `q?`。Neovim はコマンドラインのウィンドウを開き、zz にはない（失敗したオペレータに `q` を取られた
    /// あとの `qq:` などで出る。仮）
    CommandLineWindow,
    /// `Ctrl-O` のあとのオペレータが、行末（最後の文字の後ろ）から消して終わった（`  Ra b` の下に `o` で開いた行で
    /// `<C-o>d/b` は、前の行の b まで戻って消す）。Neovim は打つモードに戻るまでカーソルを最後の文字へ寄せず、行末に
    /// 入り直す。zz は最後の文字の上へ寄せてから入り直す（仮）
    LineEndAfterOperatorInCtrlO,
    /// 文字単位で 2 行以上にまたがって、最後の行の頭の一部まで消した（`d` `c`）あとの `a`〜`z` の印と `gi`。Neovim
    /// は最後の行の印を、消した文字の数を引かずに前の行の残りの長さだけずらす（`x1` と ` x  ` の x の後ろで止めた
    /// 入力のあと、`dg#` で `x1` から消すと、`gi` は残った ` x  ` の空白でなく 1 文字右に入る）。zz は残った文字に
    /// 合わせて動かす（仮）
    MarkAfterCharwiseJoin,
    /// 打つモードで、行頭で Enter を打って割った行の `a`〜`z` の印と `gi`（`I<CR>`、空の行の `cc<CR>`）。Neovim は
    /// 割った行の印を上に残った行に置き（`O` で開いたときは下へ動かす）、zz は `O` と同じく下へ動かす（編集の形が
    /// 同じで見分けない。仮）
    MarkAfterEnterAtLineStart,
    /// Visual の `r<CR>`（作るキーにはなく、マクロが Visual の中で止まったあとに出る）。Neovim は選んだ文字を CR の
    /// 文字に置き換え、zz は Visual を抜けるだけ（仮）
    VisualReplaceWithNewline,
    /// Normal の `U`（行の変更を元に戻す。作るキーにはなく、マクロが Visual の中で止まり、次の `Ctrl-V` などが Visual
    /// を抜けたあとの `U` で出る）。zz には入れない（`u` と `Ctrl-R` で足りる。違ってよいと決めている）
    LineUndo,
    /// 空の行だけを選んだ矩形に、行単位のレジスタを貼る（`p` `P` `gp` `gP`）。Neovim は消すものがなく、前の変更の
    /// 頭の印（`'[`）の列で上か下かを決め、zz はいつも上に貼る（仮）
    LinesPutOverEmptyBlock,
    /// `*` `#` `g*` `g#`（Visual の `*` `#` も）で決めた検索のパターンを `"/` で読む（`"/p`、打つモードの
    /// `Ctrl-R /`）。Neovim は Vim の正規表現で書き（`\<foo\>` `\Vfoo`）、zz は Rust の `regex` で書く（`"/` の
    /// 書き方は違ってよいと決めている）
    StarPatternRegister,
    /// マクロの中で、コマンドライン（`/` `?`）を Esc で閉じる。Neovim は打ったキーでない Esc を Enter と同じに
    /// 確定する（Vi の名残。`qq/x<Esc>q@q` は記録するときは閉じ、流すときは探す）。zz は打ったときと同じに閉じる
    /// （マクロは打ち直しと同じ、と決めている。仮）
    EscapeOnCommandLineInMacro,
    /// `Ctrl-O` のあとの検索（`n` `/foo/e+1<CR>` など。オペレータのあとも）が、オフセットで最後の行の最後の文字より
    /// 後ろへ出る。Neovim は `Ctrl-O` のあとはカーソルを行末（最後の文字の後ろ）に置けるので、そこへ動いて行末に
    /// 入り直す（オペレータは行末までに当てる）。zz は最後の文字の上で止まる（写さないと決めた Neovim の細かい
    /// 動き。仮）
    SearchPastTheEndInCtrlO,
    /// 行末で打った `Ctrl-O` のあとの `0` `^` が、その行の最後の文字に止まる（1 文字の行など）。Neovim は `0` `^`
    /// のあとは行末に入り直さない。zz はほかの動きと同じに行末に入り直す（写さないと決めた Neovim の細かい動き）
    LineStartInCtrlOAtLastCharacter,
    /// 名前付き（`a`〜`z` `A`〜`Z`）・番号（`0`〜`9`）・クリップボード（`+` `*`）・文字単位の `-` のほかのレジスタ
    /// （`"` `.` など）を `Ctrl-R` で入れ、中身に改行かタブがある（`Ctrl-R Ctrl-R` でも。`.` は
    /// `Ctrl-R Ctrl-O` なども）。Neovim 0.13 はその文字を打ったものとして入れ（改行のあとに字下げが付き、タブは空白に
    /// なる）、zz はどのレジスタも中身をそのまま 1 つの編集で入れる（利用者が決めた違い）
    TypedRegister,
    /// Replace モードで、行頭で `Ctrl-W` `Ctrl-U` を打つか、それで消したあとに行頭か字下げの中で BS を打つ。Neovim は前の行の行末へ動くだけで（既定の割り当てが前に
    /// 付ける `<C-G>u` が入力の始まりを置き直すため）、zz は前の行とつなぐ（写さないと決めた Neovim の細かい動き）
    ReplaceEraseAtLineStart,
    /// 打った `0` か `^` の直後の、打つモードの `Ctrl-D`（`Ctrl-R` で打ったレジスタの中身の最後の文字も）。Neovim は
    /// `0 Ctrl-D`（打った `0` を消して字下げを全部消す）・`^ Ctrl-D`（字下げを消し、次の行で戻す）にする。zz は
    /// ふつうの `Ctrl-D`（写さないと決めた Neovim の細かい動き）
    ShiftAfterTypedZero,
    /// 打つモードで、入力の始まりが動いたあとの `Ctrl-W` `Ctrl-U`: 右へ動いた（矢印・End。何も打たずに同じ行で
    /// 動いたときも。何か打ったあとの、動かなかった矢印・End も）、左へ動いたが入った所より右にいる（`ixy<Left><C-u>`。Replace モードも）、何か打ってから下へ
    /// 動いた、ほかの行の、入った所の列より右へ動いた（`o` `O` で開いた行に入った所は行頭）、`Ctrl-O` のあと行末に入り直した、BS・`Ctrl-W`・`Ctrl-U` で入力の始まりより前（改行も）を消した。zz
    /// は、動いた先・入り直した行末・消して着いた所で 1 度止まる。Neovim は、左右へ動いたときは元の始まりで（既定の
    /// 割り当てが前に付ける `<C-G>u` は、元の始まりを置き直さない）、行末に
    /// 入り直したときは最後の文字の前で、行の中で始まりより前を消したあとは元の始まりの列で止まり、改行を消した
    /// あとは前の行で止まらない。違ってよいかは決めていない
    EraseAfterMovedStart,
    /// マクロの中の `Ctrl-O` のあとで、打つモードに入るオペレータ（`cw` など）を打つ。Neovim は、打ったキーでない
    /// ときは、その入力を Esc で抜けたあと `Ctrl-O` の前の打つモードに入り直す。zz は打ったときと同じに Normal に
    /// 戻る（マクロは打ち直しと同じ、と決めている）。Neovim の癖として合わせない
    ChangeInCtrlOInMacro,
    /// `Ctrl-O u` で元に戻したあとに、Esc のほかのキーを打つ。zz は戻した変更の頭にカーソルを置き（違ってよいと
    /// 決めている）、そのあとのキーはカーソルで結果が変わる（元に戻すのは、ふだんは最後のコマンドとしてだけ作る）
    KeysAfterUndo,
    /// 文字・行単位の Visual で `I` `A` を打つ（作るキーにはなく、マクロを Visual の中で流したときに出る）。zz には
    /// ない（2b で入れたのは矩形の `I` `A` だけ）。Neovim は選んだ範囲の前・後ろに打つ
    VisualInsertOutsideBlock,
    /// 打つモードで、zz の打つモードにないキー（`Ctrl-A` `Ctrl-X` `Ctrl-V` など）を打つ（マクロが打つモードの途中で
    /// 止まったあとの、Normal のコマンドのキーなど）。zz は受けず（2b で入れた打つモードのキーの表にないものは、
    /// アプリに任せる）、Neovim は `Ctrl-A` で最後に打った文字列を入れ、`Ctrl-V` で次の文字をそのまま入れるなどする
    KeyNotTakenInTyping,
    /// `Ctrl-R -` で、改行を含む文字単位の `-`（`"-c{` などで入れたもの）を入れる。Neovim は文字単位の `-` を
    /// そのまま入れ、さらに中身を行の数だけくり返して入れる（2 行なら 2 度）。zz はほかのレジスタと同じに、打った
    /// ものとして入れる（写さないと決めた Neovim の細かい動き）
    SmallDeleteRegisterWithNewline,
    /// 同じ Visual の中で `a` `i` `o` `r`（大文字も）を探す `f` `t` `F` `T` が成功したあとの、回数付きの矩形の
    /// `I` `A`（`<C-v>fo3A0<Esc>`）。Neovim 0.13 は回数の分を打ち直すとき、探した文字を打つモードに入るキーと
    /// 読み違え、そのあとに打ったキー（動き・`A` など）まで文字として入れる（`o` なら行も開く）。zz と Vim 9.1 は、
    /// 打った文字だけを打ち直す。Neovim の不具合として合わせない
    CountedBlockInsertAfterFind,
}

impl Skip {
    /// すべての変種（終わりに、変種ごとに比べなかった件数を出す）
    const ALL: &[Self] = &[
        Self::FailedMotion,
        Self::ScreenLineStartInPlace,
        Self::CaseOperatorAtLineStart,
        Self::JoinFromLastLine,
        Self::JumpAfterMovedLines,
        Self::EmptyUndoStep,
        Self::WordObjectPastTheLine,
        Self::InnerWordOnEmptyLastLine,
        Self::BracketObjectPastTheLine,
        Self::WidenedObjectDetails,
        Self::QuoteBetweenStrings,
        Self::BlockOverWideCharacters,
        Self::EmptyText,
        Self::OpenLastLineEmptied,
        Self::DotRegisterPutBeforeInsert,
        Self::DotRegisterWithNewline,
        Self::NumberPastTheSelectionAfterDollar,
        Self::BlockToLineEndPut,
        Self::BlockWiderThanItsRows,
        Self::BlockTakenOverShortLines,
        Self::TypingKeyOutsideTyping,
        Self::ArrowThenDot,
        Self::RegisterThenDot,
        Self::WholeLinesFromVisualThenDot,
        Self::LinewiseRegister,
        Self::CountedVisualDot,
        Self::EmptyChangeOnEmptyLine,
        Self::ColumnInCountedInsert,
        Self::CopiedCharacterRetyped,
        Self::FailedChangeThenDot,
        Self::ReplaceRetypedAfterCtrlO,
        Self::ReplaceEraseRepeated,
        Self::BlockTypingKey,
        Self::BlockTypingMove,
        Self::BlockTypingErasePastStart,
        Self::PasteAfterArrowErased,
        Self::VisualPutOfEmptyRegister,
        Self::SizedVisualDotPastTheEnd,
        Self::SizedLinesDotAfterDollar,
        Self::SizedVisualDotOverWideCharacters,
        Self::SizedBlockDotOverShortLines,
        Self::MappingAfterFailedCharCommand,
        Self::FailedMotionInVisualThenDot,
        Self::UndoAfterCut,
        Self::VisualLinePlayAcrossModes,
        Self::DotInCtrlO,
        Self::FailedMacroInCtrlO,
        Self::ColumnAfterOperatorInCtrlO,
        Self::BlankPastedAfterAutoIndent,
        Self::EditingKeyInDotRegister,
        Self::StarOnBlockToLineEnd,
        Self::GInsertInVisual,
        Self::CountedEraseAfterMovedStart,
        Self::UndoAfterMacroLeftTyping,
        Self::BackwardsExRange,
        Self::ShiftCommandColumn,
        Self::ColumnAfterLastLinesDeleted,
        Self::ShiftOverTabIndent,
        Self::TabAtVisualHead,
        Self::SelectionMarkAfterLastLinesDeleted,
        Self::ContextAfterOperatorInPlace,
        Self::NormalRangeFollowsLines,
        Self::EmptyMatchSearch,
        Self::OperatorThenExCommand,
        Self::DotRegisterAfterPutInCtrlO,
        Self::OperatorThenLineStartInsert,
        Self::SubstituteWithoutPattern,
        Self::StarInsideLongerWord,
        Self::JoinedExAddresses,
        Self::CommandLineWindow,
        Self::LineEndAfterOperatorInCtrlO,
        Self::MarkAfterCharwiseJoin,
        Self::MarkAfterEnterAtLineStart,
        Self::VisualReplaceWithNewline,
        Self::LineUndo,
        Self::LinesPutOverEmptyBlock,
        Self::StarPatternRegister,
        Self::EscapeOnCommandLineInMacro,
        Self::SearchPastTheEndInCtrlO,
        Self::LineStartInCtrlOAtLastCharacter,
        Self::TypedRegister,
        Self::ReplaceEraseAtLineStart,
        Self::ShiftAfterTypedZero,
        Self::EraseAfterMovedStart,
        Self::ChangeInCtrlOInMacro,
        Self::KeysAfterUndo,
        Self::VisualInsertOutsideBlock,
        Self::KeyNotTakenInTyping,
        Self::SmallDeleteRegisterWithNewline,
        Self::CountedBlockInsertAfterFind,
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

/// 1 つの例。キーはコマンドごと（短くするときの単位）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Case {
    lines: Vec<String>,
    /// 改行で終わるファイルか
    eol: bool,
    /// 行（0 始まり）と、行頭からのバイト数
    cursor: (usize, usize),
    commands: Vec<String>,
}

impl Case {
    /// カーソルを `|` で書き込んだテキスト（行は `\n` で区切る。最後が `\n` なら改行で終わるファイル）と、1 つの
    /// コマンドの例
    fn from_marked(marked: &str, keys: &str) -> Self {
        let offset = marked.find('|').unwrap_or(0);
        let text = marked.replacen('|', "", 1);
        let (body, eol) = match text.strip_suffix('\n') {
            Some(body) => (body, true),
            None => (text.as_str(), false),
        };
        let lines: Vec<String> = body.split('\n').map(str::to_string).collect();
        let before = &text[..offset];
        let line = before.matches('\n').count().min(lines.len() - 1);
        let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1);
        Self {
            lines,
            eol,
            cursor: (line, column),
            commands: vec![keys.to_string()],
        }
    }

    /// ファイルの中身
    fn text(&self) -> String {
        let mut text = self.lines.join("\n");
        if self.eol {
            text.push('\n');
        }
        text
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

    /// 改行で終わらないファイルの最後の行が空（それは改行で終わるファイルと同じなので作らない）
    fn ends_with_an_open_empty_line(&self) -> bool {
        !self.eol && self.lines.len() > 1 && self.lines.last().is_some_and(String::is_empty)
    }
}

/// テキストと、カーソル（行と、行頭からのバイト数）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outcome {
    text: String,
    cursor: (usize, usize),
}

impl Outcome {
    /// テキスト `text` の位置 `offset` にカーソルがある結果
    fn at(text: String, offset: usize) -> Self {
        let offset = offset.min(text.len());
        let before = &text[..offset];
        let line = before.matches('\n').count();
        let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1);
        Self {
            text,
            cursor: (line, column),
        }
    }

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

    /// 同じ結果か。改行で終わらないファイル（`eol` が偽）なら最後の改行を外して比べ、`text_only` ならカーソルは比べない
    fn matches(&self, other: &Self, eol: bool, text_only: bool) -> bool {
        let text = |outcome: &Self| {
            if eol {
                outcome.text.clone()
            } else {
                let text = &outcome.text;
                text.strip_suffix('\n').unwrap_or(text).to_string()
            }
        };
        text(self) == text(other) && (text_only || self.cursor == other.cursor)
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
    "end.",
    "ok!)",
    "why?'",
    "x.]",
];
const INDENTS: &[&str] = &["", "", "", "", "", "", "  ", "  ", "    ", "    ", "\t"];
const FIND_TARGETS: &[&str] = &["o", "a", "b", ".", "(", ")", "{", "}", "語", "\"", " "];
const MOTIONS: &[&str] = &[
    "h", "l", "j", "k", "w", "W", "b", "B", "e", "E", "0", "^", "$", "G", "gg", "ge", "gE", "%",
    "{", "}", "+", "-", "_", "g_", "|", "[(", "[{", "])", "]}", "g0", "g^", "g$", "gM", "gj", "gk",
    "<CR>",
];
const OBJECTS: &[&str] = &[
    "iw", "aw", "iW", "aW", "i(", "a(", "ib", "i{", "a{", "i[", "a[", "i\"", "a\"", "i'", "a'",
    "it", "at", "ip", "ap", "i<", "a<", "il", "al",
];
const OPERATORS: &[&str] = &["d", "y", ">", "<", "gu", "gU", "g~", "g?"];
/// Visual で選択に当てる操作（選択を抜ける）
const VISUAL_ACTIONS: &[&str] = &[
    "d", "y", "x", "X", "D", "Y", "~", "u", "U", "gu", "gU", "g~", "g?", ">", "<", "J", "gJ", "rQ",
    "p", "P", "gp", "gP", "<C-a>", "<C-x>", "g<C-a>", "g<C-x>", "<Esc>", "o<Esc>", "O<Esc>",
];
/// 回数付きで Visual に入るキー（最後にオペレータを当てた選択の大きさに回数を掛ける）と、選択に当てる操作
const COUNTED_VISUAL: &[&str] = &[
    "1vd", "3vd", "2Vd", "2<C-v>d", "3vy", "2v>", "1vjd", "2v<Esc>",
];
/// Visual でテキストオブジェクトを重ねるか、選択を広げてから当てるキー
const WIDENED: &[&str] = &[
    "vi\"i\"",
    "vi\"i\"i\"",
    "va\"a\"",
    "va\"i\"",
    "vi\"a\"",
    "vi\"oi\"",
    "vli\"",
    "vha\"",
    "vi'i'",
    "vawaw",
    "vawoaw",
    "vhaw",
    "vawo2aw",
    "viwiw",
    "viwoiw",
    "vaWaW",
    "vitit",
    "vititit",
    "vitat",
    "vatat",
    "vlit",
    "vi(i(",
    "va(a(",
    "vlli(",
    "vhhi(",
    "vi{i{",
    "va[a[",
    "vipip",
    "vapap",
];
/// 矩形をヤンクして、行の数の違う矩形に貼るキー
const BLOCK_OVER_BLOCK: &[&str] = &[
    "<C-v>jlyj<C-v>jjp",
    "<C-v>jjly$<C-v>jP",
    "<C-v>lywj<C-v>jjgp",
];
/// レジスタを前に付ける Visual の操作
const VISUAL_REGISTER_ACTIONS: &[&str] = &[
    "d", "y", "x", "X", "D", "Y", "~", "u", "U", "gu", "gU", "g~", "g?", ">", "<", "J", "gJ",
];
/// 印を付ける・使うキー
const MARK_KEYS: &[&str] = &[
    "ma", "mb", "'a", "`a", "'b", "`b", "d'a", "y`a", "d`b", "g~'a", "`^", "'^", "d`^", "y'^",
];
/// 直前の選択の `'<` `'>`
const VISUAL_MARK_KEYS: &[&str] = &["vj<Esc>`<", "Vk<Esc>`>", "<C-v>jl<Esc>d`<", "v$<Esc>y'>"];
/// 飛ぶ移動（`''` とジャンプリストに前の位置を覚える）と、覚えるかが紛らわしいもの（`m'` は今の位置を覚える）
const JUMPS: &[&str] = &[
    "G", "gg", "3G", "2gg", "50%", "%", "{", "}", "m'", "m`", "y}", "dG", "'a", "`a", "ma",
];
/// 元に戻す・やり直す（回数も。やり直すものがないこともある）
const HISTORY: &[&str] = &[
    "u", "u", "uu", "2u", "u<C-r>", "u<C-r>u", "<C-r>", "3u<C-r>",
];
/// `<…>` で書くキー（[`inputs`] と同じ書き方）
const SPECIAL_KEYS: &[&str] = &[
    "Esc", "CR", "C-v", "C-a", "C-x", "C-o", "C-i", "C-r", "BS", "Del", "Tab", "Left", "Right",
    "Up", "Down", "Home", "End", "C-w", "C-u", "C-t", "C-d", "C-y",
];
/// 打つモードに入るキー（Normal から）
const ENTERS: &[&str] = &[
    "i", "a", "I", "A", "gI", "gi", "o", "O", "s", "S", "C", "cc", "R",
];
/// 打つモードで打つ文字の列
const TYPED_TEXT: &[&str] = &["x", "foo", " ", "  ", "日本", "-", "}", "0", "a b"];
/// 打つモードのキー（Insert）
const INSERT_KEYS: &[&str] = &[
    "<CR>",
    "<CR>",
    "<BS>",
    "<BS>",
    "<Del>",
    "<Tab>",
    "<C-w>",
    "<C-u>",
    "<C-t>",
    "<C-d>",
    "<C-y>",
    "<C-r>a",
    "<C-r>\"",
    "<C-r>-",
    "<C-r><C-r>\"",
    "<Left>",
    "<Right>",
    "<Up>",
    "<Down>",
    "<Home>",
    "<End>",
];
/// 打つモードのキー（Replace）
const REPLACE_KEYS: &[&str] = &[
    "<CR>", "<BS>", "<BS>", "<Tab>", "<C-w>", "<C-u>", "<Left>", "<Right>", "<Up>", "<Down>",
    "<Home>", "<End>",
];
/// `Ctrl-O` のあとに打つ Normal のコマンド（`.`・マクロ・元に戻す・オペレータ・Visual のオペレータも）
const PAUSED: &[&str] = &[
    "l", "h", "$", "0", "w", "b", "j", "k", "dd", "x", "p", "zz", "2w", ".", "@q", "u", "dw", "cw",
    "vd", "Vd", "vly", "v~", "/o<CR>", "?a<CR>", "n", "N", "*", "#", "dn", "d/b<CR>", "/<BS>",
    "/x<Esc>", "~", "3~", "\".p", "\".P", "J", "gJ", "vjJ", "g$", ">$", ">g$", "<g$",
];
/// 矩形の入力で、文字のほかに打つキー
const BLOCK_KEYS: &[&str] = &[
    "<CR>", "<BS>", "<C-w>", "<Left>", "<Right>", "<Up>", "<Down>", "<Home>", "<End>",
];
/// Visual で打つモードに入るキー（矩形でないとき）
const VISUAL_ENTERS: &[&str] = &["c", "s", "S", "C", "R"];
/// 矩形の Visual で打つモードに入るキー（`$` で行末まで伸ばすものも）
const BLOCK_ENTERS: &[&str] = &["I", "A", "c", "s", "$A"];
/// 始めにレジスタに入れておく文字列
const REGISTER: &str = "R";
/// 検索のパターン（Vim の正規表現と Rust の `regex` で意味が同じものだけ。zz の検索は `regex` の書き方）。大文字を
/// 含むものは、smartcase で大文字と小文字を区別する
const SEARCH_PATTERNS: &[&str] = &[
    "o", "foo", "b", "a", "x1", "bar", "語", "Foo", "e.", "[()]", " ", "oo*",
];
/// 検索のオフセット（区切りの後ろ。空ならオフセットなし）
const SEARCH_OFFSETS: &[&str] = &[
    "", "", "", "", "e", "e+1", "e-1", "s-1", "b+2", "+1", "-", "s+3",
];
/// 直前の検索の一致を使うキー（`gn` `gN` は Visual に入るので、抜けるか、オペレータのあとで使う）と、直前の
/// パターンで探し直すもの
const MATCH_KEYS: &[&str] = &[
    "gn<Esc>", "gN<Esc>", "dgn", "dgN", "2gn<Esc>", "gnd", "//e<CR>", "/<CR>", "?<CR>", "//<CR>",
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
    format!("{}{}", rng.pick(INDENTS), words.join(" "))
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
/// ブラックホール・読むだけのレジスタ。`"+` は OS のクリップボードなので比べない。`"%` は Neovim 側が一時ファイルの
/// 名前になるので作らない
fn register(rng: &mut Rng) -> &'static str {
    if rng.chance(25) {
        rng.pick(&[
            "\"a", "\"b", "\"A", "\"0", "\"1", "\"2", "\"-", "\"_", "\".", "\"/", "\":",
        ])
    } else {
        ""
    }
}

/// オペレータのあとに付ける `v` `V` `Ctrl-V`（範囲の形を決める。ときどき）
fn force(rng: &mut Rng) -> &'static str {
    if rng.chance(15) {
        rng.pick(&["v", "V", "<C-v>"])
    } else {
        ""
    }
}

/// 同じオペレータを重ねた形（`dd` `>>` `guu` `gugu`）
fn doubled(rng: &mut Rng, operator: &str) -> String {
    match operator.strip_prefix('g') {
        Some(_) if rng.chance(50) => operator.to_string(),
        Some(second) => second.to_string(),
        None => operator.to_string(),
    }
}

fn operator_command(rng: &mut Rng) -> String {
    let register = register(rng);
    let operator = rng.pick(OPERATORS);
    let mut count = count(rng);
    let mut target = match rng.below(3) {
        0 => motion(rng),
        1 => format!("{}{}", self::count(rng), rng.pick(OBJECTS)),
        _ => doubled(rng, operator),
    };
    if target == "0" {
        count = "";
    }
    let force = force(rng);
    // Neovim は `g?` のあとの `v` などに続く `?` を、重ねた形でなく検索にする
    if !force.is_empty() && target == "?" {
        target = operator.to_string();
    }
    format!("{register}{count}{operator}{force}{target}")
}

/// 1 つのキーで済む編集（回数も。消す・貼るキーにはレジスタも）
fn edit_command(rng: &mut Rng) -> String {
    let key = rng.pick(&[
        "x", "X", "D", "Y", "p", "P", "gp", "gP", "J", "gJ", "~", "<C-a>", "<C-x>", "rQ", "r-",
        "r<CR>",
    ]);
    let register = if matches!(key, "x" | "X" | "D" | "Y" | "p" | "P" | "gp" | "gP") {
        register(rng)
    } else {
        ""
    };
    format!("{register}{}{key}", count(rng))
}

fn visual_command(rng: &mut Rng) -> String {
    let start = rng.pick(&["v", "V", "<C-v>"]);
    let mut keys = start.to_string();
    // テキストオブジェクトは、選択が 1 文字のとき（入った直後）だけ（モジュールの説明）
    if rng.chance(25) {
        keys += count(rng);
        keys += rng.pick(OBJECTS);
    }
    for _ in 0..rng.below(3) {
        if rng.chance(12) {
            keys += &visual_search(rng);
        } else {
            keys += &counted_motion(rng);
        }
        if rng.chance(15) {
            keys += rng.pick(&["o", "O"]);
        }
    }
    // 選んだ文字列を探す `*` `#`（選択を抜ける。Neovim の既定の割り当て。1 文字を読むキーの直後には打たない
    // （Neovim は、`f` の文字を読むときに次のキーの割り当てを先に展開する））
    if rng.chance(8) && !ends_with_char(&keys) {
        return format!("{keys}{}{}", count(rng), rng.pick(&["*", "#"]));
    }
    let action = rng.pick(VISUAL_ACTIONS);
    let register = if VISUAL_REGISTER_ACTIONS.contains(&action) {
        register(rng)
    } else {
        ""
    };
    // ときどき、抜けて動いてから `gv` で選び直して当てる
    if rng.chance(15) {
        keys = format!("{keys}<Esc>{}gv", counted_motion(rng));
    }
    format!("{keys}{register}{action}")
}

/// 空の行を足す `]<Space>` `[<Space>`
fn blank_lines_command(rng: &mut Rng) -> String {
    format!("{}{} ", count(rng), rng.pick(&["]", "["]))
}

/// Visual で、探して選択を広げるキー（`gn` `gN` は直前の検索の一致まで、`g*` `g#` は動き）
fn visual_search(rng: &mut Rng) -> String {
    match rng.below(3) {
        0 => {
            let delimiter = rng.pick(&["/", "?"]);
            let pattern = rng.pick(SEARCH_PATTERNS);
            let line = command_line_keys(rng, pattern);
            format!("{}{delimiter}{line}", count(rng))
        }
        1 => rng.pick(&["gn", "gN", "n", "N"]).to_string(),
        _ => rng.pick(&["g*", "g#"]).to_string(),
    }
}

/// コマンドラインで `text` を打って確定する（ときどき Esc で閉じる）キー。ときどき、打ちかけを BS・`Ctrl-W`・
/// `Ctrl-U` で消してから打つ
fn command_line_keys(rng: &mut Rng, text: &str) -> String {
    let erased = match rng.below(10) {
        0 => "q<BS>",
        1 => "zq <C-w><C-w>",
        2 => "x.<C-u>",
        3 => "ab<BS><BS>",
        _ => "",
    };
    let close = if rng.chance(8) { "<Esc>" } else { "<CR>" };
    format!("{erased}{text}{close}")
}

/// Ex のパターン（[`SEARCH_PATTERNS`] と同じく、Vim の正規表現と Rust の `regex` で意味が同じもの。行頭・行末も）
const EX_PATTERNS: &[&str] = &[
    "o", "foo", "b", "a", "x1", "bar", "語", "Foo", "e.", "[()]", " ", "oo*", "^ *", "$", "^",
];
/// 置換文字列（`&` と大文字・小文字を変えるもの。前の置換文字列を読む `~` は使わない）
const REPLACEMENTS: &[&str] = &["Z", "", "<&>", "\\u&", "\\U&x\\Ey", "-&&-", "\\L&"];
/// `:s` のフラグ
const SUBSTITUTE_FLAGS: &[&str] = &["", "", "g", "i", "gI"];
/// Ex の範囲
const EX_RANGES: &[&str] = &["", "", "", "%", ".,+1", "2,$", "1,2", "$", ".-1,."];
/// 範囲のあとに書く、パターンを使わない Ex コマンド
const EX_LINE_COMMANDS: &[&str] = &[
    "d", "y", "j", "j!", ">", "<", ">>", "m0", "m$", "m+1", "m-2", "t.", "t0", "co$", "sort",
    "sort!", "sort n", "sort u", "sort i", "&&", "&", "s",
];
/// `:norm` で打つキー
const NORMAL_KEYS: &[&str] = &["x", "A!", "dw", "I-", "0D", "ix", "~", ">>", "J"];

/// `:s/パターン/置換文字列/フラグ`（パターンが空なら直前の検索）
fn substitute(rng: &mut Rng) -> String {
    let pattern = if rng.chance(10) {
        ""
    } else {
        rng.pick(EX_PATTERNS)
    };
    format!(
        "s/{pattern}/{}/{}",
        rng.pick(REPLACEMENTS),
        rng.pick(SUBSTITUTE_FLAGS)
    )
}

/// `:g` `:v` `:g!` の中のコマンド（Shell に頼むものと空のコマンドは書かない）
fn global_inner(rng: &mut Rng) -> String {
    match rng.below(9) {
        0 | 1 => "d".to_string(),
        2 | 3 => substitute(rng),
        4 => format!("norm {}", rng.pick(NORMAL_KEYS)),
        _ => rng
            .pick(&["m0", "t$", "j", ">", "s//-/g", "norm dd"])
            .to_string(),
    }
}

/// Ex コマンドを 1 つ（`:` から `<CR>` まで）。ときどき `@:` でくり返す
fn ex_command(rng: &mut Rng) -> String {
    let range = rng.pick(EX_RANGES);
    let body = match rng.below(12) {
        0..=3 => format!("{range}{}", substitute(rng)),
        4..=6 => format!("{range}{}", rng.pick(EX_LINE_COMMANDS)),
        7 | 8 => format!(
            "{range}{}/{}/{}",
            rng.pick(&["g", "g", "v", "g!"]),
            rng.pick(EX_PATTERNS),
            global_inner(rng)
        ),
        9 | 10 => format!("{range}norm {}", rng.pick(NORMAL_KEYS)),
        _ => rng.pick(&["2", "$", "+1", "-"]).to_string(),
    };
    let again = match rng.below(8) {
        0 => rng.pick(&["@:", "2@:", "j@:"]),
        1 => rng.pick(&["&", "j&"]),
        _ => "",
    };
    format!(":{body}<CR>{again}")
}

/// 検索: `/` `?`（回数・オペレータ・オフセット・コマンドラインの中の BS など）、`n` `N`、`*` `#` `g*` `g#`、
/// `gn` `gN`、直前のパターンで探し直すもの。オペレータの `c` のあとは打って抜ける
fn search_command(rng: &mut Rng) -> String {
    let operator = rng.pick(&["", "", "", "", "d", "d", "c", "y", "g~"]);
    let register = if operator.is_empty() {
        ""
    } else {
        writable_register(rng)
    };
    let keys = match rng.below(10) {
        0..=3 => {
            let force = if operator.is_empty() { "" } else { force(rng) };
            let delimiter = rng.pick(&["/", "?"]);
            let offset = match rng.pick(SEARCH_OFFSETS) {
                "" => String::new(),
                offset => format!("{delimiter}{offset}"),
            };
            let pattern = format!("{}{offset}", rng.pick(SEARCH_PATTERNS));
            let line = command_line_keys(rng, &pattern);
            format!("{register}{}{operator}{force}{delimiter}{line}", count(rng))
        }
        4 | 5 => {
            let next = rng.pick(&["n", "N"]);
            format!("{register}{}{operator}{next}", count(rng))
        }
        6 | 7 => {
            let star = rng.pick(&["*", "#", "g*", "g#"]);
            format!("{register}{}{operator}{star}", count(rng))
        }
        8 => rng.pick(MATCH_KEYS).to_string(),
        _ => format!("{register}{operator}{}", rng.pick(&["gn", "gN"])),
    };
    if operator == "c" && !keys.ends_with("<Esc>") {
        format!("{keys}{}<Esc>", rng.pick(TYPED_TEXT))
    } else {
        keys
    }
}

/// コマンドが 1 文字を読むキー（`f` `t` `F` `T` `r` `m` `'` `` ` `` とその文字）で終わるかもしれない（違っても
/// 困らない。`.` と `@` は、くり返すコマンドがそれで終わるかもしれない）。Neovim は文字を読むときに次のキーの割り当て
/// （[`starts_with_a_mapping`]）を先に展開するので、文字を読むコマンドが失敗すると割り当てを捨て、成功しても割り当て
/// の変更を前の変更と同じ元に戻す段に入れる（`r<CR>]<Space>u` は両方を戻す）
fn ends_with_char(keys: &str) -> bool {
    let keys = key_tokens(keys);
    let before = keys.len().checked_sub(2).and_then(|index| keys.get(index));
    matches!(
        before,
        Some(&("f" | "t" | "F" | "T" | "r" | "m" | "'" | "`" | "@"))
    ) || keys.last() == Some(&".")
}

/// コマンドが、Neovim の既定の割り当て（`]<Space>` `[<Space>`、Normal の `Y`）で始まる。前に回数 `1` を付ければ
/// 割り当てで始まらない
fn starts_with_a_mapping(keys: &str) -> bool {
    keys.starts_with("] ") || keys.starts_with("[ ") || keys.starts_with('Y')
}

fn command(rng: &mut Rng) -> String {
    match rng.below(17) {
        0..=2 => counted_motion(rng),
        3 | 4 => operator_command(rng),
        5 => edit_command(rng),
        6 | 7 => visual_command(rng),
        8 => rng.pick(MARK_KEYS).to_string(),
        9 if rng.chance(30) => rng.pick(VISUAL_MARK_KEYS).to_string(),
        9 if rng.chance(30) => rng.pick(COUNTED_VISUAL).to_string(),
        9 if rng.chance(20) => rng.pick(BLOCK_OVER_BLOCK).to_string(),
        9 if rng.chance(60) => {
            format!("{}{}", rng.pick(WIDENED), rng.pick(&["d", "y", "<Esc>"]))
        }
        9 => blank_lines_command(rng),
        10 | 11 => typing_command(rng),
        12 | 13 => search_command(rng),
        14 => ex_command(rng),
        _ => dot_command(rng),
    }
}

/// 打つモードに入るコマンドの前に付けるレジスタ（読むだけのレジスタは除く。入れずに失敗すると、打つつもりの
/// キーを Normal で打つことになる）
fn writable_register(rng: &mut Rng) -> &'static str {
    match register(rng) {
        "\"." | "\"/" | "\":" => "",
        register => register,
    }
}

/// 打つモードで打つキーを 1 つ（文字の列も）。`replace` なら Replace モード、`block` なら矩形の Insert
fn typed_key(rng: &mut Rng, replace: bool, block: bool) -> String {
    if rng.chance(if block { 60 } else { 45 }) {
        return rng.pick(TYPED_TEXT).to_string();
    }
    if block {
        return rng.pick(BLOCK_KEYS).to_string();
    }
    if rng.chance(12) {
        return format!("<C-o>{}", rng.pick(PAUSED));
    }
    let keys = if replace { REPLACE_KEYS } else { INSERT_KEYS };
    rng.pick(keys).to_string()
}

/// 打つモードに入るキー（回数・レジスタ・Visual も）と、Replace か・矩形か
fn enter_typing(rng: &mut Rng) -> (String, bool, bool) {
    match rng.below(10) {
        0..=5 => {
            let key = rng.pick(ENTERS);
            let register = if matches!(key, "s" | "S" | "C" | "cc") {
                writable_register(rng)
            } else {
                ""
            };
            (format!("{register}{}{key}", count(rng)), key == "R", false)
        }
        6 | 7 => {
            let target = if rng.chance(50) {
                motion(rng)
            } else {
                format!("{}{}", count(rng), rng.pick(OBJECTS))
            };
            let count = if target == "0" { "" } else { count(rng) };
            (
                format!("{}{count}c{target}", writable_register(rng)),
                false,
                false,
            )
        }
        8 => {
            let mut keys = rng.pick(&["v", "V"]).to_string();
            for _ in 0..=rng.below(2) {
                keys += &counted_motion(rng);
            }
            let key = rng.pick(VISUAL_ENTERS);
            (format!("{keys}{key}"), false, false)
        }
        _ => {
            let mut keys = "<C-v>".to_string();
            for _ in 0..=rng.below(2) {
                keys += &counted_motion(rng);
            }
            let key = rng.pick(BLOCK_ENTERS);
            (format!("{keys}{}{key}", count(rng)), false, true)
        }
    }
}

/// 打つモードに入り、いくつか打って Esc で抜ける
fn typing_command(rng: &mut Rng) -> String {
    let (mut keys, replace, block) = enter_typing(rng);
    let mut moved = false;
    for _ in 0..=rng.below(4) {
        let key = typed_key(rng, replace, block);
        // Neovim（v0.13.0）は、矩形の `c` で矢印で動いたあとに 2 列の文字を打つと止まる（`a|b` `ab` で
        // `<C-v>jc<Left>日<Esc>`）。矢印で動いた矩形の入力は比べない（[`Skip::BlockTypingMove`]）ので、動いたあとは
        // 2 列の文字を打たない
        let key = if moved && is_wide(&key) {
            "x".to_string()
        } else {
            key
        };
        moved |= block
            && matches!(
                key.as_str(),
                "<Left>" | "<Right>" | "<Up>" | "<Down>" | "<Home>" | "<End>"
            );
        keys += &key;
    }
    keys + "<Esc>"
}

/// 最後の変更をくり返す `.`（ときどき回数も）
fn dot_command(rng: &mut Rng) -> String {
    format!("{}.", count(rng))
}

/// マクロ: `qq` で記録し、動いてから `@q`（回数も）・`@@` で流す（ほかのレジスタと混ざらないよう、マクロは `q` に
/// だけ記録する）。記録するキーの `Ctrl-O @q` は `Ctrl-O l` にする（自分を呼ぶマクロは、Neovim では止まらない）
fn macro_command(rng: &mut Rng) -> String {
    let mut keys = "qq".to_string();
    for _ in 0..=rng.below(2) {
        let recorded = match rng.below(3) {
            0 => typing_command(rng),
            _ => command(rng),
        };
        keys += &recorded.replace("<C-o>@q", "<C-o>l");
    }
    keys += "q";
    keys += &counted_motion(rng);
    keys += rng.pick(&["@q", "@q", "2@q", "@q@@"]);
    keys
}

/// いくつか飛んでから、前の位置へ戻る（`''` とバッククォート 2 つ）・ジャンプリストをたどる（`Ctrl-O` `Ctrl-I`。
/// ときどき回数も）。始めは飛ぶ移動（前のコマンドが 1 文字を読むキーで終わっても、Ctrl のキーを読ませない）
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

fn case(rng: &mut Rng, wide: bool) -> Case {
    let lines: Vec<String> = (0..=rng.below(4)).map(|_| line(rng, wide)).collect();
    let commands = |rng: &mut Rng| (0..=rng.below(3)).map(|_| command(rng)).collect();
    case_on(rng, lines, commands)
}

/// 行 `lines` にカーソルを置き、`commands` でコマンドを作った例。改行で終わるかと、ほかの筋のキー（空の行を足す・
/// 飛ぶ・元に戻す）は別の乱数で決めて足す（足す前と同じ種で同じ例になる）
fn case_on(
    rng: &mut Rng,
    lines: Vec<String>,
    commands: impl FnOnce(&mut Rng) -> Vec<String>,
) -> Case {
    let row = rng.below(lines.len());
    let starts: Vec<usize> = lines[row].char_indices().map(|(at, _)| at).collect();
    let column = if starts.is_empty() {
        0
    } else {
        starts[rng.below(starts.len())]
    };
    let mut commands = commands(rng);
    let mut more = Rng(rng.0 ^ 0x9E37_79B9_7F4A_7C15);
    let mut eol = more.chance(75);
    let empty_last = lines.len() > 1 && lines.last().is_some_and(String::is_empty);
    eol |= empty_last;
    if more.chance(10) {
        let at = more.below(commands.len() + 1);
        commands.insert(at, blank_lines_command(&mut more));
    }
    if more.chance(20) {
        let at = more.below(commands.len() + 1);
        commands.insert(at, jump_command(&mut more));
    }
    if more.chance(8) {
        let at = more.below(commands.len() + 1);
        commands.insert(at, macro_command(&mut more));
    }
    // 元に戻す・やり直すは最後に（モジュールの説明）
    if more.chance(25) {
        let mut keys = more.pick(HISTORY).to_string();
        if commands.last().is_some_and(|keys| ends_with_char(keys)) {
            keys.insert(0, '1');
        }
        commands.push(keys);
    }
    // 1 文字を読むキーの直後の割り当てには回数を付ける（[`ends_with_char`]）
    for index in 1..commands.len() {
        if ends_with_char(&commands[index - 1]) && starts_with_a_mapping(&commands[index]) {
            commands[index].insert(0, '1');
        }
    }
    Case {
        lines,
        eol,
        cursor: (row, column),
        commands,
    }
}

/// 例を 1 つ作る（[`case`] と筋ごとの作り手）
type MakeCase = fn(&mut Rng) -> Case;

/// 重点モード（`ZZ_VIM_FOCUS=<筋>`）の作り手。ふだんの作り手は操作を広く混ぜるので、1 つの筋に当たる例は少ない。
/// 筋が分かっているときは、その形を必ず入れて作るほうが速い
const FOCUS: &[(&str, MakeCase)] = &[
    ("undo-redo", undo_redo_case),
    ("jumps", jumps_case),
    ("block", block_case),
    ("put", put_case),
    ("typing", typing_case),
    ("repeat", repeat_case),
    ("macro", macro_case),
    ("search", search_case),
    ("ex", ex_case),
];

/// 筋 **打つモード**: 打つモードに入って打ち、抜ける（間に動きも）
fn typing_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = vec![typing_command(rng)];
        for _ in 0..rng.below(3) {
            commands.push(match rng.below(3) {
                0 => counted_motion(rng),
                _ => typing_command(rng),
            });
        }
        commands
    })
}

/// 筋 **`.`**: 変えて、動いてから `.` でくり返す
fn repeat_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = Vec::new();
        for _ in 0..=rng.below(2) {
            commands.push(match rng.below(4) {
                0 => operator_command(rng),
                1 => edit_command(rng),
                2 => visual_command(rng),
                _ => typing_command(rng),
            });
            commands.push(counted_motion(rng));
            commands.push(dot_command(rng));
        }
        commands
    })
}

/// 筋 **検索**: 探して動く・オペレータに当てる・Visual で探して広げる・`Ctrl-O` のあとに探す・`.` でくり返す
fn search_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = vec![search_command(rng)];
        for _ in 0..rng.below(4) {
            commands.push(match rng.below(8) {
                0..=2 => search_command(rng),
                3 => counted_motion(rng),
                4 => dot_command(rng),
                5 if rng.chance(50) => searched_visual_dot(rng),
                5 => visual_command(rng),
                6 => typing_command(rng),
                _ => format!(
                    "{}{}<C-o>{}{}<Esc>",
                    rng.pick(ENTERS),
                    rng.pick(TYPED_TEXT),
                    rng.pick(&["/o<CR>", "?a<CR>", "n", "N", "*", "dn", "/<BS>", "/x<Esc>"]),
                    rng.pick(TYPED_TEXT)
                ),
            });
        }
        commands
    })
}

/// Visual の中で探して選んでから変え、動いてから `.` でくり返す
fn searched_visual_dot(rng: &mut Rng) -> String {
    let delimiter = rng.pick(&["/", "?"]);
    let pattern = rng.pick(SEARCH_PATTERNS);
    format!(
        "{}{}{}{delimiter}{pattern}{}<CR>{}{}{}",
        rng.pick(&["v", "v", "V", "<C-v>"]),
        counted_motion(rng),
        count(rng),
        rng.pick(&["", "", "{}e", "{}+1", "{}s-1"])
            .replace("{}", delimiter),
        rng.pick(&["d", "~", "gU", "cx<Esc>", "rQ", "p"]),
        counted_motion(rng),
        dot_command(rng)
    )
}

/// 筋 **Ex**: Ex コマンドと、その前後に動き・検索・変更・マクロ
fn ex_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(5)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = vec![ex_command(rng)];
        for _ in 0..rng.below(4) {
            commands.push(match rng.below(8) {
                0..=2 => ex_command(rng),
                3 => counted_motion(rng),
                4 => search_command(rng),
                5 if rng.chance(50) => rng.pick(MARK_KEYS).to_string(),
                5 => marked_move(rng),
                6 => format!("qq{}q{}@q", ex_command(rng), counted_motion(rng)),
                _ => command(rng),
            });
        }
        commands
    })
}

/// 印を付けて動いてから、`:m` で行を移し、印・飛ぶ前の位置・ジャンプリスト・入力を終えた所へ戻る
fn marked_move(rng: &mut Rng) -> String {
    format!(
        "ma{}:{}{}<CR>{}",
        counted_motion(rng),
        rng.pick(EX_RANGES),
        rng.pick(&["m0", "m$", "m+1", "m-2", "m1"]),
        rng.pick(&["'a", "`a", "''", "``", "<C-o>", "2<C-o>", "gix<Esc>", "`<"])
    )
}

/// 筋 **マクロ**: 記録して流す
fn macro_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| vec![macro_command(rng)])
}

/// 筋 **元に戻す・やり直す**: いくつか変えてから `u` と `<C-r>` を打つ
fn undo_redo_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    let mut case = case_on(rng, lines, |rng| {
        (0..=rng.below(2))
            .map(|_| match rng.below(3) {
                0 => operator_command(rng),
                1 => edit_command(rng),
                _ => visual_command(rng),
            })
            .collect()
    });
    if !case.commands.last().is_some_and(|keys| {
        HISTORY
            .iter()
            .any(|history| keys.trim_start_matches('1') == *history)
    }) {
        case.commands.push(rng.pick(HISTORY).to_string());
    }
    case
}

/// 筋 **`Ctrl-O` `Ctrl-I`（跳んだ所の記録）と印**: 何度か跳んでから、記録をたどる
fn jumps_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(5)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut jumps = jump_command(rng);
        if !jumps.contains("<C-o>") && !jumps.contains("<C-i>") {
            jumps += rng.pick(&["<C-o>", "<C-i>", "2<C-o>", "<C-o><C-i>"]);
        }
        let mut commands = vec![jumps];
        if rng.chance(50) {
            commands.push(operator_command(rng));
            commands.push(jump_command(rng));
        }
        commands
    })
}

/// 筋 **矩形**: 矩形の Visual で選んで当てる（矩形のヤンクを貼るのも）
fn block_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4) + 1).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = Vec::new();
        for _ in 0..=rng.below(2) {
            let mut keys = visual_command(rng);
            while !keys.starts_with("<C-v>") {
                keys = visual_command(rng);
            }
            commands.push(keys);
            if rng.chance(40) {
                commands.push(counted_motion(rng));
                commands.push(rng.pick(&["p", "P", "gp", "gP"]).to_string());
            }
        }
        commands
    })
}

/// 筋 **レジスタと貼り付け**: 名前つきのレジスタにヤンク・削除してから貼る
fn put_case(rng: &mut Rng) -> Case {
    let lines = (0..=rng.below(4)).map(|_| line(rng, true)).collect();
    case_on(rng, lines, |rng| {
        let mut commands = Vec::new();
        for _ in 0..=rng.below(3) {
            commands.push(match rng.below(3) {
                0 => operator_command(rng),
                1 => visual_command(rng),
                _ => counted_motion(rng),
            });
            let name = rng.pick(&["", "\"a", "\"A", "\"0", "\"1", "\"2", "\"-"]);
            let put = rng.pick(&["p", "P", "gp", "gP"]);
            commands.push(format!("{name}{}{put}", count(rng)));
        }
        commands
    })
}

/// Vim の文字列（`"…"`）の中身。`<Esc>` などは `\<Esc>` にする
fn vim_string(keys: &str) -> String {
    let mut out = String::new();
    for key in key_tokens(keys) {
        if key.len() > 1 && key.starts_with('<') {
            out.push('\\');
            out.push_str(key);
        } else {
            if matches!(key, "\\" | "\"") {
                out.push('\\');
            }
            out.push_str(key);
        }
    }
    out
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

/// 比べる Neovim（環境変数 `ZZ_NVIM_BIN`。なければ `PATH` の `nvim`）
fn nvim_program() -> String {
    std::env::var("ZZ_NVIM_BIN").unwrap_or_else(|_| "nvim".to_string())
}

/// 比べる Neovim のいちばん古い版（期待値はこの版で確かめた）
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

/// ふだんの `cargo test` で Neovim と比べるテストの入口: 比べる Neovim があれば、例を置く一時ディレクトリ
/// （テストごとに別）。`ZZ_NVIM_BIN` を決めていなくて `PATH` に Neovim がない・古ければ `None`（比べない）。
/// `ZZ_NVIM_BIN` を決めているのに Neovim でない・古ければ落とす
fn nvim_temp_dir(name: &str) -> Option<std::path::PathBuf> {
    if let Err(reason) = nvim_version() {
        assert!(std::env::var_os("ZZ_NVIM_BIN").is_none(), "{reason}");
        eprintln!("{name}: Neovim と比べない（{reason}）");
        return None;
    }
    let dir = std::env::temp_dir().join(format!(
        "zz-next-against-nvim-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// zz の既定に合わせる（字下げは空白で、ずらす幅とタブの幅は 4、`J` で空白を 2 つにしない、検索は小文字だけなら大文字と
/// 小文字を区別しない、0 で始まる数を 8 進数にしない）
const ZZ_DEFAULTS: &str = "set autoindent shiftwidth=4 tabstop=4 expandtab nojoinspaces ignorecase smartcase nrformats=bin,hex";

/// Neovim が終わるのを待つ長さ。時間で切るのは Neovim が本当に止まったときだけにする（エラーのあとで約 1 秒ずつ
/// 待つことがあるので、それよりずっと長くする）
const NVIM_TIMEOUT: Duration = Duration::from_secs(60);

/// Neovim で動かす。[`NVIM_TIMEOUT`] のうちに終わらなかった・読めなかったら `None`
fn run_nvim(case: &Case, dir: &Path) -> Option<Outcome> {
    let input = dir.join("in");
    let output = dir.join("out.txt");
    let position = dir.join("pos.txt");
    std::fs::write(&input, case.text()).ok()?;
    let _ = std::fs::remove_file(&output);
    let _ = std::fs::remove_file(&position);
    let (line, column) = case.cursor;
    let keys = case.commands.concat();
    let write_position = format!(
        "call writefile([line('.') .. ' ' .. col('.')], '{}')",
        position.display()
    );
    let write_text = format!("wq! {}", output.display());
    let commands = [
        format!("call feedkeys(\"{}\", \"tx\")", vim_string(&keys)),
        // カーソルを置ける所へ寄せる（矩形の `<` などは行末より後ろに置いたままにし、次のコマンドで寄せる。zz は
        // コマンドのたびに寄せる）
        "call cursor(line('.'), col('.'))".to_string(),
        write_position,
        write_text,
        "q!".to_string(),
    ];
    let mut child = Process::new(nvim_program())
        // 利用者の設定・プラグイン・shada を読まず、スワップファイルを作らない
        .args(["--clean", "--headless", "-n", "-i", "NONE"])
        .args(["--cmd", "set fileencodings=utf-8"])
        // filetype を決めない（zz は言語で Vim の動きを変えない）
        .args(["--cmd", "let g:did_load_filetypes = 1"])
        // matchit を読み込まない（zz の `%` は組み込みの `%`）
        .args(["--cmd", "let g:loaded_matchit = 1"])
        // モードを表示しない（表示すると、エラーのあとで Visual モードに入るたびに数秒待つ）
        .args(["--cmd", "set noshowmode"])
        .args(["-c", ZZ_DEFAULTS])
        // 名前のないレジスタを空にしない（`"0` にも入る。zz の側も合わせる）
        .args(["-c", &format!("call setreg('\"', '{REGISTER}', 'c')")])
        // 1 行目の行頭を `''` に覚え直す。起動したままの `''` は、その前の `''` も覚えていて、最初のコマンドが
        // `''` の所で終わるとそちらに戻す（`checkpcmark`）
        .args(["-c", "call cursor(1, 1) | normal! m'"])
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

/// 例をそれぞれ Neovim で動かす（いくつかのスレッドで並べて。結果は例の順）
fn run_nvim_all(cases: &[Case], dir: &Path) -> Vec<Option<Outcome>> {
    let threads = std::thread::available_parallelism().map_or(1, NonZero::get);
    let chunk = cases.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = cases
            .chunks(chunk)
            .enumerate()
            .map(|(index, chunk)| {
                let dir = dir.join(index.to_string());
                scope.spawn(move || {
                    std::fs::create_dir_all(&dir).expect("一時ディレクトリを作れない");
                    chunk
                        .iter()
                        .map(|case| run_nvim(case, &dir))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("Neovim を動かすスレッドが落ちた"))
            .collect()
    })
}

/// zz で動かした結果
struct ZzRun {
    outcome: Outcome,
    /// 違ってよいと決めた操作をしたなら、最初に当たったその見分け
    skip: Option<Skip>,
    /// 元に戻す・やり直すを打った（テキストだけを比べる）
    rewound: bool,
}

/// zz の Vim（[`Harness`]）を、例の始めの状態にする（Neovim の起動のときの状態に合わせる）
fn start_zz(case: &Case) -> Harness {
    let mut vim = Harness::new(&case.marked());
    // Neovim の `setreg('"', …)` は `"0` にも入る
    let register = Register {
        text: REGISTER.to_string(),
        kind: RegisterKind::Charwise,
    };
    let _ =
        vim.vim
            .memory
            .registers
            .write(None, register, RegisterSource::Yank, ClipboardSync::Never);
    // Neovim の側は、1 行目の行頭を `''` に覚えてから始める
    vim.vim
        .memory
        .marks
        .set_context(crate::vim::mark::Mark { line: 0, column: 0 });
    // `--headless` の Neovim は 80 列の画面に折り返す（`g0` `g$` `gj` の段）
    vim.wrap_at(80);
    vim
}

/// zz で動かす。落ちたら `None`
fn run_zz(case: &Case) -> Option<ZzRun> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut vim = start_zz(case);
        let mut watch = Watch::default();
        let keys = case.commands.concat();
        for key in key_tokens(&keys) {
            for input in inputs(key) {
                watch.press(&mut vim, input);
            }
        }
        // Neovim の `feedkeys(…, "x")` は、打つモードで終わったら抜ける（`Ctrl-R` の待ちも取りやめる）
        for _ in 0..2 {
            if matches!(vim.vim.mode, Mode::Typing(_)) {
                vim.keys("<Esc>");
            }
        }
        ZzRun {
            outcome: Outcome::at(vim.text(), vim.vim.cursor),
            skip: watch.skip,
            rewound: watch.rewound,
        }
    }))
    .ok()
}

/// 次に `input` を打つと打ち終えるコマンド（打つモードとコマンドラインで打つキーはコマンドでない。確定する
/// Enter は [`submitted_search`]）
fn completed(vim: &Harness, input: crate::key::KeyInput) -> Option<Command> {
    if matches!(vim.vim.mode, Mode::Typing(_) | Mode::CommandLine(_)) {
        return None;
    }
    let context = Context {
        keymap: &vim.vim.settings.keymap,
        mode: vim.vim.command_mode(),
        recording: Recording::Stopped,
    };
    match parse(&context, vim.vim.pending(), input) {
        Parsed::Complete(command) => Some(command),
        _ => None,
    }
}

/// `input` が開いている `/` `?` を確定する Enter なら、コマンドラインを閉じた Vim の写しと、確定して当てるもの。
/// 確定した検索は、そのパターンとオフセットで探し直す `n` と同じに見る（オペレータと回数はそのまま）
/// コマンドが直前の検索のパターンで探す（`n` `N`・確定した `/` `?`・`gn` `gN`。オペレータのあとも）
const fn uses_last_pattern(command: &Command) -> bool {
    matches!(
        command.kind,
        CommandKind::Move(Motion::SearchAgain(_))
            | CommandKind::SelectMatch(_)
            | CommandKind::Operate(Operation {
                target: Target::Motion(Motion::SearchAgain(_)) | Target::Match(_),
                ..
            })
    )
}

/// 直前の検索のパターンが、今のテキストに空の一致を持つ（[`Skip::EmptyMatchSearch`]）
fn last_pattern_matches_empty(vim: &Harness) -> bool {
    let Some(last) = &vim.vim.memory.last_search else {
        return false;
    };
    let Some(regex) = last.pattern.built().regex() else {
        return false;
    };
    let text = format!("{}\n", vim.text());
    regex.find_iter(&text).any(|found| found.is_empty())
}

/// 次に `input` を打つと送る Ex コマンド（`:` のコマンドラインの Enter。頭の `:` は付けない）
fn submitted_ex(vim: &Harness, input: crate::key::KeyInput) -> Option<String> {
    let Mode::CommandLine(CommandLine::Ex { text, .. }) = &vim.vim.mode else {
        return None;
    };
    (input.key == crate::key::Key::Enter && input.modifier == crate::key::Modifier::None)
        .then(|| text.clone())
}

/// Ex コマンドを、範囲（`2,$` `.,+1` `%` `'<,'>` など。前の `:` と空白も）と残りに分ける
fn split_ex_range(ex: &str) -> (&str, &str) {
    let mut chars = ex.char_indices().peekable();
    let mut end = ex.len();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '0'..='9' | '.' | '$' | '%' | ',' | ';' | '+' | '-' | ' ' | ':' => {}
            // 印は引用符と名前の 1 文字
            '\'' => {
                chars.next();
            }
            _ => {
                end = at;
                break;
            }
        }
    }
    (ex[..end].trim_start_matches([':', ' ']), &ex[end..])
}

/// Ex の範囲 `range` の始めと終わりの行（1 から。`current` は今の行、`lines` は行の数、`mark` は印の名前から行
/// （1 から）を返す）。行番号が 3 つ以上なら最後の 2 つ（Neovim と同じ）。範囲がない・付いていない印を使う・
/// 読めないなら `None`
fn ex_range_bounds(
    range: &str,
    current: usize,
    lines: usize,
    mark: impl Fn(char) -> Option<usize>,
) -> Option<(usize, usize)> {
    let address = |text: &str, current: usize| -> Option<usize> {
        let text = text.trim();
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        let (mut line, mut rest) = match text.chars().next() {
            Some('.') => (current, &text[1..]),
            Some('$') => (lines, &text[1..]),
            Some('\'') => {
                let name = text[1..].chars().next()?;
                (mark(name)?, &text[1 + name.len_utf8()..])
            }
            Some(_) if digits > 0 => (text[..digits].parse().ok()?, &text[digits..]),
            _ => (current, text),
        };
        // 符号のない数は `+` と同じ（`'>2` は `'>+2`）
        while let Some(next) = rest.chars().next() {
            let (sign, after) = if next.is_ascii_digit() {
                ('+', rest)
            } else {
                (next, &rest[1..])
            };
            let number = after.chars().take_while(char::is_ascii_digit).count();
            let amount = if number == 0 {
                1
            } else {
                after[..number].parse().ok()?
            };
            line = match sign {
                '+' => line + amount,
                '-' => line.checked_sub(amount)?,
                _ => return None,
            };
            rest = &after[number..];
        }
        Some(line)
    };
    if range.is_empty() {
        return None;
    }
    if range == "%" {
        return Some((1, lines));
    }
    // `;` のあとの行番号は、前の行番号の行から数える
    let mut here = current;
    let mut bounds: Option<(usize, usize)> = None;
    let mut start = 0;
    let mut chars = range.char_indices().chain([(range.len(), ',')]);
    while let Some((at, separator)) = chars.next() {
        match separator {
            // 印は引用符と名前の 1 文字
            '\'' => {
                chars.next();
            }
            ',' | ';' => {
                let line = address(&range[start..at], here)?;
                bounds = Some((bounds.map_or(line, |(_, last)| last), line));
                if separator == ';' {
                    here = line;
                }
                start = at + 1;
            }
            _ => {}
        }
    }
    bounds
}

/// Ex コマンド `command`（範囲を除いたもの。`:g` の中は `inner`）が、空の行に一致する `:s` か、置換をくり返す
/// `:&` `:~` `:s` か（[`Skip::EmptyText`]）
fn substitutes_an_empty_line(command: &str, inner: Option<&str>) -> bool {
    let substitutes = |command: &str| {
        if command.starts_with(['&', '~']) {
            return true;
        }
        let name: String = command
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        if !matches!(name.as_str(), "s" | "substitute") {
            return false;
        }
        let rest = &command[name.len()..];
        let Some(delimiter) = rest.chars().next().filter(|ch| !ch.is_ascii_whitespace()) else {
            return true;
        };
        let pattern = rest[delimiter.len_utf8()..]
            .split(delimiter)
            .next()
            .unwrap_or_default();
        pattern.is_empty() || regex::Regex::new(pattern).is_ok_and(|regex| regex.is_match(""))
    };
    substitutes(command) || inner.is_some_and(substitutes)
}

/// テキスト `before` から `after` へ、2 行以上にまたがって、最後の行の頭の一部まで消したか
/// （[`Skip::MarkAfterCharwiseJoin`]）
fn deleted_into_a_line(before: &str, after: &str) -> bool {
    let (old, new) = (before.as_bytes(), after.as_bytes());
    if new.len() >= old.len() {
        return false;
    }
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(new.len() - prefix);
    let end = old.len() - suffix;
    old[prefix..end].contains(&b'\n') && old[end - 1] != b'\n'
}

/// テキスト `before` から消した所の頭が、消したあとの空でない行の行末で、カーソルがそこにない
/// （[`Skip::LineEndAfterOperatorInCtrlO`]）
fn deleted_from_line_end(vim: &Harness, before: &str) -> bool {
    let after = vim.text();
    if after.len() >= before.len() {
        return false;
    }
    let start = before
        .bytes()
        .zip(after.bytes())
        .position(|(old, new)| old != new)
        .unwrap_or(after.len());
    let text = VimText::new(vim.buffer.text());
    let range = text.line_range(text.line(start));
    start == range.end && !range.is_empty() && vim.vim.cursor != start
}

/// 範囲 `range` に、`,` `;` を挟まずに続けた行番号（`'>$` `2.`）があるか（[`Skip::JoinedExAddresses`]）
fn joined_addresses(range: &str) -> bool {
    let mut after_address = false;
    let mut chars = range.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '.' | '$' | '\'' | '%' if after_address => return true,
            // 印は引用符と名前の 1 文字
            '\'' => {
                chars.next();
                after_address = true;
            }
            '.' | '$' | '%' | '+' | '-' | '0'..='9' => after_address = true,
            ',' | ';' => after_address = false,
            _ => {}
        }
    }
    false
}

/// 範囲を除いた Ex コマンド `command` が、何も変えなくても（失敗しなければ）Neovim が元に戻す段を作るものか: 一致
/// した行を同じ文字列に置き換えた `:s` `:&` `:&&`、すでに並んだ行の `:sort`（1 行だけなら作らない）、字下げの
/// 変わらない `:>` `:<`、何も変えない変更（空の行の `x` など）を含む `:norm`。zz は何も変えなければ段を作らない
/// （[`Skip::EmptyUndoStep`]。`:g` の中で一致しなかった `:s` も、ここでは段を作るものに数える）
fn keeps_an_undo_step(command: &str, more_than_one_line: bool) -> bool {
    let name: String = command
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    command.starts_with(['&', '>', '<'])
        || matches!(name.as_str(), "s" | "substitute")
        || name.starts_with("norm")
        || (name.starts_with("sor") && more_than_one_line)
}

/// 範囲を除いた Ex コマンド `command`（`:g` なら中のコマンド `inner`）が、空の行では何も変えない変更（`x` `dw`
/// `0D` `>>`）を、空の行を含む範囲（`bounds`。なければ、`:norm` は今の行 `current`、`:g` はテキスト全体）に当てる
/// `:norm` か（[`ExSent::empty_line_change`]）
fn changes_empty_lines(
    vim: &Harness,
    command: &str,
    inner: Option<&str>,
    bounds: Option<(usize, usize)>,
    current: usize,
    lines: usize,
) -> bool {
    let (normal, whole) = match inner {
        Some(inner) => (inner, (1, lines)),
        None => (command, (current, current)),
    };
    let Some(keys) = normal.strip_prefix("norm") else {
        return false;
    };
    let keys = keys.trim_start_matches(|ch: char| ch.is_ascii_alphabetic() || ch == '!');
    if !matches!(keys.trim(), "x" | "dw" | "0D" | ">>") {
        return false;
    }
    let (first, last) = bounds.unwrap_or(whole);
    vim.text()
        .split('\n')
        .take(lines)
        .enumerate()
        .any(|(index, line)| (first..=last).contains(&(index + 1)) && line.is_empty())
}

/// `:g` の名前のあと `after_name`（`!/パターン/コマンド`）が当たる行の数（`vglobal` なら `:v`。範囲は `bounds`、
/// なければテキスト全体。パターンが読めなければ 0）
fn global_lines(
    vim: &Harness,
    after_name: &str,
    vglobal: bool,
    bounds: Option<(usize, usize)>,
    lines: usize,
) -> usize {
    let invert = vglobal != after_name.starts_with('!');
    let spec = after_name
        .strip_prefix('!')
        .unwrap_or(after_name)
        .trim_start();
    let Some(delimiter) = spec.chars().next() else {
        return 0;
    };
    let Some((source, _)) = spec[delimiter.len_utf8()..].split_once(delimiter) else {
        return 0;
    };
    let pattern = if source.is_empty() {
        vim.vim
            .memory
            .last_search
            .as_ref()
            .map(|last| last.pattern.clone())
    } else {
        crate::vim::search::Pattern::new(
            source,
            crate::vim::state::SearchReading::VIM,
            vim.vim.memory.case,
        )
        .ok()
    };
    let Some(regex) = pattern.as_ref().and_then(|pattern| pattern.built().regex()) else {
        return 0;
    };
    let (first, last) = bounds.unwrap_or((1, lines));
    let text = vim.text();
    text.split('\n')
        .take(lines)
        .enumerate()
        .filter(|(index, line)| {
            (first..=last).contains(&(index + 1)) && regex.is_match(line) != invert
        })
        .count()
}

/// `:g` の名前のあと（`!/パターン/コマンド`）から、中のコマンド
fn global_inner_command(after_name: &str) -> Option<&str> {
    let spec = after_name
        .strip_prefix('!')
        .unwrap_or(after_name)
        .trim_start();
    let delimiter = spec.chars().next()?;
    let (_, command) = spec[delimiter.len_utf8()..].split_once(delimiter)?;
    Some(command.trim())
}

fn submitted_search(vim: &Harness, input: crate::key::KeyInput) -> Option<(Harness, Command)> {
    let Mode::CommandLine(CommandLine::Search { opened, visual, .. }) = &vim.vim.mode else {
        return None;
    };
    if input.key != crate::key::Key::Enter || input.modifier != crate::key::Modifier::None {
        return None;
    }
    let CommandKind::CommandLine(kind, operator) = opened.kind else {
        return None;
    };
    // 確定して覚える検索は、オペレータを外して確定した写しから取る（見つからなくても覚える）
    let mut found = vim.fork();
    if let Mode::CommandLine(CommandLine::Search { opened, .. }) = &mut found.vim.mode {
        opened.kind = CommandKind::CommandLine(kind, None);
    }
    found.press(input);
    let motion = Motion::SearchAgain(Way::Same);
    let kind = match operator {
        Some(pending) => CommandKind::Operate(Operation {
            operator: pending.operator,
            target: Target::Motion(motion),
            forced: pending.forced,
        }),
        None => CommandKind::Move(motion),
    };
    let mut closed = vim.fork();
    closed.vim.mode = visual.map_or(Mode::Normal, Mode::Visual);
    closed.vim.memory.last_search = found.vim.memory.last_search;
    Some((closed, Command { kind, ..*opened }))
}

/// コマンドを打つ前の様子
struct Before {
    text: String,
    cursor: usize,
    mode: Mode,
    /// 選択の両端の行（Visual なら今の選択、ほかは最後の選択）
    selected_lines: Option<(usize, usize)>,
    last_change: Option<LastChange>,
    /// `Ctrl-O` のあとのコマンドを待っていた
    paused: bool,
    /// 打ちかけのキーがなかった
    idle: bool,
}

impl Before {
    fn of(vim: &Harness) -> Self {
        Self {
            text: vim.text(),
            cursor: vim.vim.cursor,
            mode: vim.vim.mode.clone(),
            selected_lines: match vim.vim.visual() {
                Some(visual) => {
                    let text = VimText::new(vim.buffer.text());
                    Some((text.line(visual.anchor), text.line(vim.vim.cursor)))
                }
                None => vim
                    .vim
                    .memory
                    .last_visual
                    .map(|last| (last.anchor.line, last.head.line)),
            },
            last_change: vim.vim.memory.last_change.clone(),
            paused: vim.vim.resume != Resume::No,
            idle: vim.vim.pending().is_idle(),
        }
    }

    /// `last_line` より下の行にあった、選択の端
    fn selection_ends(&self, last_line: usize) -> Vec<SelectionEnd> {
        let Some((one, other)) = self.selected_lines else {
            return Vec::new();
        };
        [
            (SelectionEnd::Start, one.min(other)),
            (SelectionEnd::End, one.max(other)),
        ]
        .into_iter()
        .filter(|&(_, line)| line > last_line)
        .map(|(end, _)| end)
        .collect()
    }
}

/// 違ってよいと決めた操作（[`Skip`]）を、コマンドを打つ前と後に見分ける
#[expect(
    clippy::struct_excessive_bools,
    reason = "違ってよい操作ごとの、互いに独立した見分けの印"
)]
#[derive(Default)]
struct Watch {
    skip: Option<Skip>,
    rewound: bool,
    /// テキストを変えるコマンドが、何も変えなかった（[`Skip::EmptyUndoStep`]）
    unchanged_change: bool,
    /// 行を足す・消す・2 行以上を変える編集のときに覚えていた飛ぶ前の位置（[`Skip::JumpAfterMovedLines`]）
    moved: Vec<Option<Mark>>,
    /// Neovim と違う所へ動かしたかもしれない印と入力を終えた所を、動かした編集のあとに覚えたもの（文字単位で行を
    /// またいで消した・行頭で Enter を打った。[`Skip::MarkAfterCharwiseJoin`] [`Skip::MarkAfterEnterAtLineStart`]）
    shifted_marks: Vec<(Skip, Marks, Option<Mark>)>,
    /// 行を足す・消す・2 行以上を変える編集のときに、ジャンプリストに位置があった
    jumps_moved: bool,
    /// Neovim と形の違う矩形のレジスタを取ったかもしれない（あとの `p` `P` を比べない見分け。
    /// [`Skip::BlockToLineEndPut`] [`Skip::BlockWiderThanItsRows`] [`Skip::BlockTakenOverShortLines`]）
    block_taken: Option<Skip>,
    /// 今の打つモードで、`.` が Neovim と違ってよいキーを打った（[`Skip::ArrowThenDot`] など）
    typing_skip: Option<Skip>,
    /// 最後の変更を打ったときの [`Self::typing_skip`]
    last_change_skip: Option<Skip>,
    /// 今の打つモードで `Ctrl-R` で入れたレジスタの名前と、そのときの中身（空のものは入れない。
    /// [`Skip::RegisterThenDot`]）
    pasted: Vec<(char, String)>,
    /// 最後の変更を打ったときの [`Self::pasted`]
    last_change_pasted: Vec<(char, String)>,
    /// 打つモードで、直前に `Ctrl-R` を打った
    after_ctrl_r: bool,
    /// 打つモードで、直前に `Ctrl-R` のあとの `Ctrl-R` `Ctrl-O` `Ctrl-P` を打った（その文字。[`Skip::TypedRegister`]）
    register_prefix: Option<char>,
    /// オペレータを飛ぶ動きに当てたか（[`Skip::ContextAfterOperatorInPlace`]）
    operator_jumped: bool,
    /// そのときの `''`（変わっていなければ、zz は当てる前の位置を覚えなかった）
    context_at_operator: Option<Mark>,
    /// 流しているマクロのキー（[`Self::after_key`] で見る）
    played: Option<Vec<crate::key::KeyInput>>,
    /// `Ctrl-O` のあとに `".` を貼ったか（[`Skip::DotRegisterAfterPutInCtrlO`]）
    dot_put_in_pause: DotPutInPause,
    /// 打つモードで `Ctrl-W` か `Ctrl-U` を打った（マクロの中でも。[`Skip::UndoAfterCut`]）
    cut: bool,
    /// 今の Visual で、前へ進む語の動きか画面の行の動きが失敗した（[`Skip::FailedMotionInVisualThenDot`]）
    visual_motion_failed: bool,
    /// 直前の変更を、行単位の Visual で当てた（`ViW` のように、行単位から文字単位に変えたものは入らない。
    /// [`Skip::WholeLinesFromVisualThenDot`]）
    line_visual_change: bool,
    /// 今の Visual で、打つモードに入るキーの文字を探す `f` `t` `F` `T` が成功した
    /// （[`Skip::CountedBlockInsertAfterFind`]）
    visual_found_enter_key: bool,
    /// 直前のコマンドが、失敗した 1 文字を読むコマンドだった（`.` とマクロで流したものも。
    /// [`Skip::MappingAfterFailedCharCommand`]）
    char_failed: bool,
    /// 流すマクロの中を、写した Vim で見分けた（[`Self::simulate`]。そのマクロのキーを打ったあとに見る）
    simulated: bool,
    /// 写した Vim の中で、さらにマクロを流している深さ
    depth: usize,
    /// 今の打つモードは、矩形の Visual から入った（[`Skip::BlockTypingKey`]）
    block_typing: bool,
    /// 今の打つモードで、矢印のあと文字を打つ前に、そのまま入れるレジスタを入れた（[`Skip::PasteAfterArrowErased`]）
    paste_after_arrow: PasteAfterArrow,
    /// 今の入力の `Ctrl-O` が、打っていた入力を直前の変更として覚え直した（[`Skip::DotInCtrlO`]）
    pause_cut: bool,
    /// `Ctrl-O` のあとのオペレータの前に保っていた列（[`Skip::ColumnAfterOperatorInCtrlO`]）
    paused_operator: Option<usize>,
    /// `Ctrl-O` のあとで元に戻した・やり直した（[`Skip::KeysAfterUndo`]）
    undone_in_pause: bool,
    /// 打つモードで直前に打った文字（`Ctrl-R` で打ったレジスタの中身なら、その最後の文字。
    /// [`Skip::ShiftAfterTypedZero`]）
    last_char: Option<char>,
    /// 今の打つモードで、矢印のほかのキーを打った（[`Skip::EraseAfterMovedStart`]）
    typed_any: bool,
    /// `*` `#` `g*` `g#`（Visual の `*` `#` も）で決めた検索のパターン（[`Skip::StarPatternRegister`]）
    star_pattern: Option<String>,
    /// 今のキーが送る Ex コマンドを打つ前の様子（[`ExSent`]）
    ex_sent: Option<ExSent>,
    /// 今の打つモードで（矢印と `Ctrl-O` のあと）、Neovim が `.` レジスタに打ったまま覚える編集のキーを打った
    /// （[`Skip::EditingKeyInDotRegister`]）
    editing_in_insert: bool,
    /// `.` レジスタを覚えた最後の入力で、[`Self::editing_in_insert`] だった
    editing_in_dot: bool,
    /// 今の打つモードで、入力の始まりが Neovim と違う所へ動いた（[`Skip::EraseAfterMovedStart`]）
    start_moved: bool,
    /// 今の回数付きの入力で、`Ctrl-W` `Ctrl-U` を打った（[`Skip::CountedEraseAfterMovedStart`]）
    erased_in_counted: bool,
    /// 今の回数付きの入力で、`Ctrl-T` `Ctrl-D` を打ったか、入力の始まりが動いた
    /// （[`Skip::CountedEraseAfterMovedStart`]）
    moved_in_counted: bool,
    /// 今の打つモードは、マクロが打つモードのまま終わって続いている（[`Skip::UndoAfterMacroLeftTyping`]）
    macro_left_typing: bool,
    /// パターンがなくて断った `:s` の置換文字列を、Neovim だけが覚えている（[`Skip::SubstituteWithoutPattern`]）
    replacement_without_pattern: bool,
    /// マクロが打つモードのまま終わったあとに、続けて打った（[`Skip::UndoAfterMacroLeftTyping`]）
    typed_after_macro: bool,
    /// 今の打つモードに入ったときの、入力の始まり（[`Skip::EraseAfterMovedStart`]）
    entered_at: usize,
    /// その、Neovim での行の中の位置（`o` `O` で開いた行では行頭）
    entered_column: usize,
    /// 今のキーが送る Ex コマンドは `:m`（中が `m` の `:g` も）。行と一緒に印を動かすので、行を動かした編集に数えない
    /// （[`Skip::JumpAfterMovedLines`]）
    ex_moves_lines: bool,
    /// 今のキーは、打つモードの矢印・Home・End
    arrow_pressed: bool,
    /// 今のキーは、打つモードの BS・`Ctrl-W`・`Ctrl-U`
    erase_pressed: bool,
    /// Visual の選択の頭で、カーソルがタブの上にいた位置（そこから動くか、テキストを変えたら忘れる。
    /// [`Skip::TabAtVisualHead`]）
    tab_head: Option<usize>,
    /// 最後の行まで消したときの、行が消えた最後の選択の端と、消したあとの最後の選択
    /// （[`Skip::SelectionMarkAfterLastLinesDeleted`]）
    deleted_ends: Option<(Vec<SelectionEnd>, LastVisual)>,
    /// 今の Visual は `gv` で選び直した。値は、選び直した選択の行に全角の文字かタブがあるか
    /// （[`Skip::SizedVisualDotOverWideCharacters`]）
    reselected: Option<bool>,
    /// `gv` で選び直した選択に当てた最後の変更の、選択を作り直すコマンドと、選び直した選択の行に全角の文字かタブが
    /// あったか（[`Skip::SizedVisualDotOverWideCharacters`] [`Skip::SizedBlockDotOverShortLines`]）
    sized_change: Option<(Arc<[Queued]>, bool)>,
}

/// Ex コマンドを送る前の様子（[`Watch::before_ex`]。送ったあとに [`Watch::after_ex`] で見分ける）
#[expect(
    clippy::struct_excessive_bools,
    reason = "違ってよい操作ごとの、互いに独立した見分けの印"
)]
struct ExSent {
    /// `:>` `:<` か、中が `>` `<` の `:g`（[`Skip::ShiftCommandColumn`]）
    shifts: bool,
    /// どこかに `>` `<` を含む（`:norm` の中も。[`Skip::ShiftOverTabIndent`]）
    shifts_somewhere: bool,
    /// 2 行以上の範囲付きの `:norm`・行単位の Visual の `@`（[`Skip::NormalRangeFollowsLines`]）
    follows_lines: bool,
    /// 送る前の、上下に動くときに保つ列
    column: DisplayColumn,
    /// 送る前の行の数
    lines: usize,
    /// 送る前のテキストとカーソル（[`Skip::ColumnAfterLastLinesDeleted`]）
    before: (String, usize),
    /// 何も変えなくても Neovim が元に戻す段を作るコマンド（[`keeps_an_undo_step`]）で、送る前のテキスト
    /// （[`Skip::EmptyUndoStep`]）
    undo_step_over: Option<String>,
    /// 送る前のテキストが空（行がない）か、空のテキストの空の行に一致する `:s` か（[`Skip::EmptyText`]）
    empty: EmptyText,
    /// 置換文字列だけを覚える `:s` か（[`Skip::SubstituteWithoutPattern`]）
    substitutes: bool,
    /// 空の行では何も変えない変更（`x` `dw` `0D` `>>`）を、空の行を含む範囲に当てる `:norm`（`:g` の中も）。
    /// Neovim はその行も元に戻す段に入れ、元に戻すとカーソルをそこへ動かすことがある（[`Skip::EmptyUndoStep`]）
    empty_line_change: bool,
}

/// Ex コマンドを送る前のテキストが空か（[`Skip::EmptyText`]）
#[derive(Clone, Copy, PartialEq, Eq)]
enum EmptyText {
    /// 行がある
    Lines,
    /// 空
    Empty,
    /// 空で、コマンドが空の行に一致する `:s`（`:g` の中も）か、置換をくり返す。Neovim は何も変えない置換でも
    /// 空の 1 行があるとみて、改行で終わる行にする
    Substituted,
}

/// 矢印のあと、文字を打つ前に `Ctrl-R -` などで入れたか（[`Skip::PasteAfterArrowErased`]）
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum PasteAfterArrow {
    #[default]
    No,
    /// 矢印を打ち、まだ文字を打っていない
    Arrow,
    /// そのあと、そのまま入れた
    Pasted,
}

/// `Ctrl-O` のあとに `".` を貼ったか（[`Skip::DotRegisterAfterPutInCtrlO`]）
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum DotPutInPause {
    #[default]
    No,
    /// 今の入力で貼った
    Put,
    /// そのあと、同じ入力でもう一度 `Ctrl-O` を打った（Neovim の `".` は zz と違ったまま）
    PausedAgain,
}

impl Watch {
    /// キーを 1 つ打ち、前後を見分ける
    fn press(&mut self, vim: &mut Harness, input: crate::key::KeyInput) {
        // 確定する `/` `?` は、コマンドラインを閉じた Vim で見分ける
        let (closed, command) = match submitted_search(vim, input) {
            Some((closed, command)) => (Some(closed), Some(command)),
            None => (None, completed(vim, input)),
        };
        let mapping = command.as_ref().is_some_and(|command| {
            command.count.is_none()
                && (matches!(command.kind, CommandKind::BlankLines(_))
                    || (input.key == crate::key::Key::Char('Y')
                        && matches!(vim.vim.mode, Mode::Normal)))
                || (matches!(command.kind, CommandKind::Play(_))
                    && matches!(vim.vim.mode, Mode::Visual(_)))
        });
        self.note(
            Skip::MappingAfterFailedCharCommand,
            mapping && self.char_failed,
        );
        self.note(
            Skip::KeysAfterUndo,
            self.undone_in_pause && input.key != crate::key::Key::Escape,
        );
        let visual_insert = matches!(vim.vim.mode, Mode::Visual(visual) if visual.kind != VisualKind::Block)
            && vim.vim.pending().continuation().is_none()
            && input.modifier == crate::key::Modifier::None
            && matches!(input.key, crate::key::Key::Char('A' | 'I'));
        self.note(Skip::VisualInsertOutsideBlock, visual_insert);
        self.note(
            Skip::CommandLineWindow,
            vim.vim.pending().continuation()
                == Some(crate::vim::parse::Continuation::Char(
                    crate::vim::keymap::CharCommand::Record,
                ))
                && input.modifier == crate::key::Modifier::None
                && matches!(input.key, crate::key::Key::Char(':' | '/' | '?')),
        );
        self.before_g_insert(vim, input);
        self.note(
            Skip::OperatorThenExCommand,
            vim.vim.pending().operator().is_some()
                && !matches!(vim.vim.mode, Mode::CommandLine(_) | Mode::Typing(_))
                && input.modifier == crate::key::Modifier::None
                && input.key == crate::key::Key::Char(':'),
        );
        let before = Before::of(closed.as_ref().unwrap_or(vim));
        self.typed(vim, input);
        let replace_erase = self.erase_pressed
            && matches!(&before.mode, Mode::Typing(typing)
                if matches!(typing.kind, crate::vim::state::TypingKind::Replace(_)));
        let replayed_ex = command.as_ref().is_some_and(|command| {
            matches!(command.kind, CommandKind::Play(Replay::Ex))
                && !matches!(vim.vim.mode, Mode::Visual(_))
        });
        let ex = submitted_ex(vim, input).or_else(|| {
            replayed_ex
                .then(|| {
                    vim.vim
                        .memory
                        .last_ex
                        .as_ref()
                        .map(|ex| ex.as_str().to_string())
                })
                .flatten()
        });
        if let Some(command) = &command {
            self.before(closed.as_ref().unwrap_or(vim), command);
        }
        if let Some(ex) = ex {
            self.before_ex(vim, &ex);
        }
        vim.press(input);
        self.after_ex(vim);
        if let Some(command) = &command {
            self.after(vim, command, &before);
        }
        self.note(
            Skip::KeyNotTakenInTyping,
            matches!(before.mode, Mode::Typing(_)) && vim.last == Taken::Passed,
        );
        // 字下げを変えなかった打つモードの `Ctrl-D` と、最後の行の行末で何も消さない `Del` と、Replace モードで何も
        // 消さない BS（矢印のすぐあと・入力の始まりより前）も、Neovim は元に戻す段を作る
        let shift = input.modifier == crate::key::Modifier::Control
            && matches!(input.key, crate::key::Key::Char('d' | 't'));
        let delete = input.key == crate::key::Key::Delete;
        if (shift || delete || replace_erase)
            && matches!(before.mode, Mode::Typing(_))
            && vim.text() == before.text
        {
            self.unchanged_change = true;
        }
        self.after_press(vim, input, &before);
    }

    /// `g` のあとの `I` `i` を打つ前（[`Skip::GInsertInVisual`] [`Skip::OperatorThenLineStartInsert`]）
    fn before_g_insert(&mut self, vim: &Harness, input: crate::key::KeyInput) {
        use crate::key::{Key, Modifier};
        let pending = vim.vim.pending();
        let after_g = input.modifier == Modifier::None
            && pending.continuation()
                == Some(crate::vim::parse::Continuation::Lead(
                    crate::vim::keymap::Lead::G,
                ));
        self.note(
            Skip::GInsertInVisual,
            after_g
                && matches!(vim.vim.mode, Mode::Visual(_))
                && matches!(input.key, Key::Char('I' | 'i')),
        );
        self.note(
            Skip::OperatorThenLineStartInsert,
            after_g && pending.operator().is_some() && input.key == Key::Char('I'),
        );
    }

    /// キーを打ったあと（[`Skip::MarkAfterEnterAtLineStart`] [`Skip::LineUndo`] と [`Self::after_key`]）
    fn after_press(&mut self, vim: &Harness, input: crate::key::KeyInput, before: &Before) {
        use crate::key::{Key, Modifier};
        self.after_key(vim, before);
        self.track_tab_head(vim, before);
        let lines = |text: &str| text.matches('\n').count();
        let enter = input.key == Key::Enter
            || (input.modifier == Modifier::Control && matches!(input.key, Key::Char('j' | 'm')));
        let line_start = before
            .text
            .get(..before.cursor)
            .is_some_and(|head| head.is_empty() || head.ends_with('\n'));
        if matches!(before.mode, Mode::Typing(_))
            && enter
            && line_start
            && lines(&vim.text()) > lines(&before.text)
        {
            let memory = &vim.vim.memory;
            self.shifted_marks.push((
                Skip::MarkAfterEnterAtLineStart,
                memory.marks.clone(),
                memory.last_insert,
            ));
        }
        self.note(
            Skip::LineUndo,
            matches!(before.mode, Mode::Normal)
                && input.modifier == Modifier::None
                && before.idle
                && input.key == Key::Char('U'),
        );
    }

    /// 選択の頭のタブの上にいたカーソルが、ほかの行へ動いたか（[`Skip::TabAtVisualHead`]）
    fn track_tab_head(&mut self, vim: &Harness, before: &Before) {
        let cursor = vim.vim.cursor;
        let text = VimText::new(vim.buffer.text());
        let kept = self
            .tab_head
            .filter(|_| vim.text() == before.text && !matches!(vim.vim.mode, Mode::Typing(_)));
        self.note(
            Skip::TabAtVisualHead,
            !matches!(before.mode, Mode::Visual(_))
                && kept.is_some_and(|at| text.line(at) != text.line(cursor)),
        );
        self.tab_head = if tab_at_visual_head(vim) {
            Some(cursor)
        } else {
            kept.filter(|&at| at == cursor)
        };
    }

    /// Ex コマンド `ex`（頭の `:` は付けない）を送る前（[`Skip::BackwardsExRange`] [`Skip::ShiftCommandColumn`]
    /// [`Skip::NormalRangeFollowsLines`]）
    fn before_ex(&mut self, vim: &Harness, ex: &str) {
        let text = VimText::new(vim.buffer.text());
        let lines = text.last_line() + 1;
        let (range, rest) = split_ex_range(ex);
        let current = text.line(vim.vim.cursor) + 1;
        let memory = &vim.vim.memory;
        let selected = memory.last_visual.as_ref().map(|visual| {
            let last = lines - 1;
            let (anchor, head) = (visual.anchor.line.min(last), visual.head.line.min(last));
            (anchor.min(head) + 1, anchor.max(head) + 1)
        });
        let bounds = ex_range_bounds(range, current, lines, |name| match name {
            '<' => selected.map(|(first, _)| first),
            '>' => selected.map(|(_, last)| last),
            '\'' => memory.marks.context().map(|mark| mark.line + 1),
            letter => memory.marks.letter(letter).map(|mark| mark.line + 1),
        });
        self.note(
            Skip::BackwardsExRange,
            bounds.is_some_and(|(first, last)| first > last),
        );
        self.note(Skip::JoinedExAddresses, joined_addresses(range));
        let name: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        let inner = matches!(name.as_str(), "g" | "global" | "v" | "vglobal")
            .then(|| global_inner_command(&rest[name.len()..]))
            .flatten();
        let repeats = rest.starts_with(['&', '~'])
            || rest.trim() == "s"
            || inner.is_some_and(|inner| inner.starts_with(['&', '~']));
        self.note(
            Skip::SubstituteWithoutPattern,
            repeats && self.replacement_without_pattern,
        );
        self.ex_moves_lines =
            rest.starts_with('m') || inner.is_some_and(|inner| inner.starts_with('m'));
        let shifts = rest.starts_with(['>', '<'])
            || inner.is_some_and(|inner| inner.starts_with(['>', '<']));
        let follows_lines =
            name.starts_with("norm") && bounds.is_some_and(|(first, last)| last > first);
        // 範囲のない `:sort` はテキスト全体を並べる
        let more_than_one_line = match bounds {
            Some((first, last)) => first != last,
            None => range.is_empty() && lines > 1,
        };
        let undo_step = keeps_an_undo_step(rest, more_than_one_line)
            || inner.is_some_and(|inner| keeps_an_undo_step(inner, true));
        self.ex_sent = Some(ExSent {
            shifts,
            shifts_somewhere: ex.contains(['>', '<']),
            follows_lines,
            column: vim.vim.kept_column(&text),
            lines,
            before: (vim.text(), vim.vim.cursor),
            undo_step_over: undo_step.then(|| vim.text()),
            empty: if !vim.text().is_empty() {
                EmptyText::Lines
            } else if substitutes_an_empty_line(rest, inner)
                && (inner.is_none()
                    || global_lines(
                        vim,
                        &rest[name.len()..],
                        name.starts_with('v'),
                        bounds,
                        lines,
                    ) > 0)
            {
                EmptyText::Substituted
            } else {
                EmptyText::Empty
            },
            substitutes: matches!(name.as_str(), "s" | "substitute")
                && rest[name.len()..].starts_with(['/', '#']),
            empty_line_change: changes_empty_lines(vim, rest, inner, bounds, current, lines),
        });
    }

    /// Ex コマンドを送った（か、行単位の Visual の `@` を流した）あと
    fn after_ex(&mut self, vim: &Harness) {
        let Some(sent) = self.ex_sent.take() else {
            return;
        };
        let text = VimText::new(vim.buffer.text());
        self.note(
            Skip::ShiftOverTabIndent,
            sent.shifts_somewhere && shifts_tab_indent(&sent.before.0, &vim.text()),
        );
        self.note(
            Skip::ShiftCommandColumn,
            sent.shifts && vim.vim.kept_column(&text) != sent.column,
        );
        self.note(
            Skip::NormalRangeFollowsLines,
            sent.follows_lines && text.last_line() + 1 != sent.lines,
        );
        self.note(
            Skip::ColumnAfterLastLinesDeleted,
            keeps_column_over_deleted_lines(vim, &sent),
        );
        // パターンがなくて断った `:s` も、Neovim は置換文字列とフラグを覚える
        if sent.substitutes
            && vim
                .messages
                .last()
                .is_some_and(|message| message.starts_with("E35"))
        {
            self.replacement_without_pattern = true;
        }
        if vim.vim.memory.last_substitution.is_some() && sent.substitutes {
            self.replacement_without_pattern = false;
        }
        // 空のテキストに行を足す・書く Ex コマンド（`:t.` `:s/^/x/`）。Neovim は空の 1 行があるとみて、改行で終わる
        // 行にする
        self.note(
            Skip::EmptyText,
            match sent.empty {
                EmptyText::Lines => false,
                EmptyText::Empty => !vim.text().is_empty(),
                EmptyText::Substituted => vim.last != Taken::Failed,
            },
        );
        if sent.empty_line_change && vim.last != Taken::Failed && !self.rewound {
            self.unchanged_change = true;
        }
        if sent
            .undo_step_over
            .is_some_and(|before| before == vim.text())
            && vim.last != Taken::Failed
            && !self.rewound
        {
            self.unchanged_change = true;
        }
    }

    /// マクロの中のコマンドは外から見えないので、写した Vim でマクロのキーを打って見分ける（写しは捨てる）。
    /// マクロは、失敗したキーと `u` `Ctrl-R`（マクロの中では失敗する）で止まる
    fn simulate(&mut self, vim: &Harness, keys: &[crate::key::KeyInput], times: usize) {
        // 写すのは `@q` を打つ前なので、読みかけのキー（`@`）を捨てる
        let mut copy = vim.fork();
        copy.vim.pending = Pending::default();
        // `Ctrl-O` のあとに流すマクロは、入り直すのを後にして流す
        copy.vim.resume = Resume::No;
        self.depth += 1;
        for &input in keys.iter().cycle().take(keys.len() * times) {
            let rewinds = completed(&copy, input).is_some_and(|command| {
                matches!(command.kind, CommandKind::Undo | CommandKind::Redo)
            });
            if rewinds {
                break;
            }
            self.press(&mut copy, input);
            if copy.last != Taken::Done {
                break;
            }
        }
        self.depth -= 1;
    }

    fn note(&mut self, skip: Skip, applies: bool) {
        if applies {
            self.skip = self.skip.or(Some(skip));
        }
    }

    /// キーを打つ前（打つモードのキーも）
    fn typed(&mut self, vim: &Harness, input: crate::key::KeyInput) {
        use crate::key::{Key, Modifier};
        self.arrow_pressed = false;
        self.erase_pressed = false;
        self.ex_moves_lines = false;
        let typing = match &vim.vim.mode {
            Mode::Typing(typing) => typing,
            // コマンドラインで打つキーは、打つモードのキーでもコマンドでもない
            Mode::CommandLine(_) => return self.typed_in_command_line(input),
            _ => return self.typed_outside(vim, input),
        };
        if let Some(skip) = typed_key_skip(input) {
            self.typing_skip = self.typing_skip.or(Some(skip));
        }
        self.typed_after_macro |= self.macro_left_typing && self.depth == 0;
        let small_delete_lines = vim.vim.register('-').is_some_and(|register| {
            register.kind == RegisterKind::Charwise && register.text.contains('\n')
        });
        self.note(
            Skip::SmallDeleteRegisterWithNewline,
            self.after_ctrl_r && input.key == Key::Char('-') && small_delete_lines,
        );
        let plain =
            input.modifier == Modifier::None && matches!(input.key, Key::Char(_) | Key::Escape);
        let control = |ch: char| input.modifier == Modifier::Control && input.key == Key::Char(ch);
        let enter = matches!(input.key, Key::Enter) || control('m') || control('j');
        let arrow = matches!(
            input.key,
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
        );
        let erase = control('w') || control('u') || input.key == Key::Backspace;
        self.track_editing_key(input);
        if self.block_typing {
            self.note(Skip::BlockTypingKey, enter || control('r'));
            self.note(Skip::BlockTypingMove, arrow);
        }
        self.note(
            Skip::ShiftAfterTypedZero,
            control('d') && matches!(self.last_char, Some('0' | '^')),
        );
        self.arrow_pressed = arrow;
        self.erase_pressed = erase;
        self.typed_any |= !arrow && input.key != Key::Escape;
        let at_start = vim.vim.cursor <= typing.start
            || typing.others.iter().any(|caret| caret.at <= caret.start);
        self.note(
            Skip::BlockTypingErasePastStart,
            self.block_typing
                && at_start
                && (erase || (self.typed_any && input.key == Key::Escape)),
        );
        self.note(
            Skip::PasteAfterArrowErased,
            erase && self.paste_after_arrow == PasteAfterArrow::Pasted,
        );
        // 上の 2 つより広いので、あとで見分ける
        self.note(
            Skip::EraseAfterMovedStart,
            (control('w') || control('u')) && self.start_moved,
        );
        let awaiting_register = matches!(
            typing.awaiting,
            crate::vim::state::Awaiting::Register | crate::vim::state::Awaiting::RegisterName
        );
        let pasted = match input.key {
            Key::Char(name) if awaiting_register && input.modifier == Modifier::None => Some(name),
            _ => None,
        };
        // Neovim がそのまま入れるレジスタ（`Ctrl-R Ctrl-O` `Ctrl-P` のあとのものも）
        let literal = self.after_ctrl_r
            && (input.key == Key::Char('-')
                || control('o')
                || control('p')
                || pasted.is_some_and(|name| !typed_by_nvim(vim, name)));
        self.paste_after_arrow = match self.paste_after_arrow {
            _ if arrow => PasteAfterArrow::Arrow,
            PasteAfterArrow::Arrow if literal => PasteAfterArrow::Pasted,
            PasteAfterArrow::Arrow if plain && !self.after_ctrl_r && !control('r') => {
                PasteAfterArrow::No
            }
            state => state,
        };
        self.cut |=
            input.modifier == Modifier::Control && matches!(input.key, Key::Char('w' | 'u'));
        self.typed_counted_or_replaced(vim, typing, input);
        match pasted {
            Some(name) => self.pasted_register(vim, name),
            None => {
                self.last_char = match input.key {
                    Key::Char(ch) if input.modifier == Modifier::None => Some(ch),
                    _ => None,
                };
            }
        }
        self.register_prefix = match input.key {
            Key::Char(ch @ ('r' | 'o' | 'p'))
                if self.after_ctrl_r && input.modifier == Modifier::Control =>
            {
                Some(ch)
            }
            _ => None,
        };
        let control_r = input.modifier == Modifier::Control && input.key == Key::Char('r');
        self.after_ctrl_r = control_r && !self.after_ctrl_r;
    }

    /// コマンドラインでキーを打つ（[`Skip::EscapeOnCommandLineInMacro`]）
    fn typed_in_command_line(&mut self, input: crate::key::KeyInput) {
        self.note(
            Skip::EscapeOnCommandLineInMacro,
            self.depth > 0 && input.key == crate::key::Key::Escape,
        );
    }

    /// 打つモードで、Neovim が `.` レジスタに打ったまま覚える編集のキーを打ったかを覚える。矢印は `.` レジスタを
    /// 区切る（Neovim はそのあとに打ったキーから覚え直す。[`Skip::EditingKeyInDotRegister`]）
    fn track_editing_key(&mut self, input: crate::key::KeyInput) {
        use crate::key::{Key, Modifier};
        let arrow = matches!(
            input.key,
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
        );
        let editing = matches!(input.key, Key::Backspace | Key::Delete | Key::Tab)
            || (input.modifier == Modifier::Control
                && matches!(input.key, Key::Char('h' | 'w' | 'u' | 'd' | 't')));
        self.editing_in_insert = !arrow && (self.editing_in_insert || editing);
    }

    /// 打つモードを抜けたら（`Ctrl-O` も）、`.` レジスタを覚え直す（[`Skip::EditingKeyInDotRegister`]）
    fn track_dot_register(&mut self, vim: &Harness, before: &Before) {
        match (&before.mode, &vim.vim.mode) {
            (Mode::Typing(_), Mode::Typing(_)) => {}
            (Mode::Typing(typing), _) => {
                // 区切ったあとの入力は、何も打っていなければ `.` レジスタを変えない
                let kept = typing.command.is_none() && self.editing_in_dot;
                self.editing_in_dot = std::mem::take(&mut self.editing_in_insert) || kept;
            }
            (_, Mode::Typing(_)) => {
                if !before.paused && self.dot_put_in_pause == DotPutInPause::Put {
                    self.dot_put_in_pause = DotPutInPause::No;
                }
                self.editing_in_insert = false;
                self.erased_in_counted = false;
                self.moved_in_counted = false;
            }
            _ => {}
        }
    }

    /// 打つモードで、`Ctrl-R` のあとのレジスタの名前 `name` を打つ（[`Skip::LinewiseRegister`]
    /// [`Skip::TypedRegister`] [`Skip::RegisterThenDot`]）
    fn pasted_register(&mut self, vim: &Harness, name: char) {
        self.note(
            Skip::EditingKeyInDotRegister,
            name == '.' && self.editing_in_dot,
        );
        self.note(
            Skip::DotRegisterAfterPutInCtrlO,
            name == '.' && self.dot_put_in_pause == DotPutInPause::PausedAgain,
        );
        self.note(
            Skip::StarPatternRegister,
            name == '/' && self.reads_star_pattern(vim),
        );
        let content = pasted_content(vim, name);
        let auto_indented = matches!(&vim.vim.mode, Mode::Typing(typing) if typing.blank.is_some());
        self.note(
            Skip::BlankPastedAfterAutoIndent,
            auto_indented && name == '-' && content.ends_with([' ', '\t']),
        );
        let linewise = vim
            .vim
            .register(name)
            .is_some_and(|register| register.kind == RegisterKind::Linewise);
        self.note(Skip::LinewiseRegister, linewise && !content.is_empty());
        // Neovim が打ったものとして入れる文字（`Ctrl-R a`、`Ctrl-R Ctrl-R a`、`Ctrl-R Ctrl-O a` の順に少ない）
        let typed: &[char] = match (self.register_prefix, name) {
            (None | Some('r'), _) | (_, '.') => &['\n', '\t'],
            _ => &[],
        };
        self.note(
            Skip::TypedRegister,
            typed_by_nvim(vim, name) && content.contains(typed),
        );
        self.last_char = content.chars().last();
        if !content.is_empty() {
            self.pasted.push((name, content));
        }
    }

    /// 打つモードの外で、打つモードのキーを打つ（[`Skip::TypingKeyOutsideTyping`]）
    fn typed_outside(&mut self, vim: &Harness, input: crate::key::KeyInput) {
        use crate::key::{Key, Modifier};
        self.after_ctrl_r = false;
        self.register_prefix = None;
        self.last_char = None;
        let typing_key = matches!(
            input.key,
            Key::Char(' ')
                | Key::Backspace
                | Key::Delete
                | Key::Tab
                | Key::Left
                | Key::Right
                | Key::Up
                | Key::Down
                | Key::Home
                | Key::End
        ) || (input.modifier == Modifier::Control
            && matches!(input.key, Key::Char('w' | 'u' | 't' | 'd' | 'y')));
        self.note(
            Skip::TypingKeyOutsideTyping,
            typing_key && vim.vim.pending().is_idle(),
        );
    }

    /// 回数付きの入力と Replace モードで打つキー（[`Skip::ColumnInCountedInsert`]
    /// [`Skip::CountedEraseAfterMovedStart`]
    /// [`Skip::ReplaceRetypedAfterCtrlO`] [`Skip::ReplaceEraseRepeated`] [`Skip::ReplaceEraseAtLineStart`]
    /// [`Skip::CopiedCharacterRetyped`]）
    fn typed_counted_or_replaced(
        &mut self,
        vim: &Harness,
        typing: &crate::vim::state::Typing,
        input: crate::key::KeyInput,
    ) {
        use crate::key::{Key, Modifier};
        let counted = typing
            .command
            .is_some_and(|command| command.count.is_some_and(|count| count.get() > 1));
        self.note(
            Skip::ColumnInCountedInsert,
            counted
                && (matches!(input.key, Key::Up | Key::Down)
                    || (input.modifier == Modifier::Control && input.key == Key::Char('o'))),
        );
        let replace = matches!(typing.kind, crate::vim::state::TypingKind::Replace(_));
        let pause = input.modifier == Modifier::Control && input.key == Key::Char('o');
        if pause && replace {
            self.typing_skip = self.typing_skip.or(Some(Skip::ReplaceRetypedAfterCtrlO));
        }
        let erase =
            input.modifier == Modifier::Control && matches!(input.key, Key::Char('w' | 'u'));
        let shift =
            input.modifier == Modifier::Control && matches!(input.key, Key::Char('t' | 'd'));
        self.erased_in_counted |= counted && erase;
        self.moved_in_counted |= counted && shift;
        if erase && replace {
            self.typing_skip = self.typing_skip.or(Some(Skip::ReplaceEraseRepeated));
            self.note(Skip::ReplaceEraseRepeated, counted);
            let text = VimText::new(vim.buffer.text());
            let line = text.line(vim.vim.cursor);
            self.note(
                Skip::ReplaceEraseAtLineStart,
                line > 0 && vim.vim.cursor == text.line_range(line).start,
            );
        }
        // 消したあとの BS も、Neovim は置き直した入力の始まりの行の行頭と字下げの中では動くだけ
        if input.key == Key::Backspace
            && replace
            && self.typing_skip == Some(Skip::ReplaceEraseRepeated)
        {
            let text = VimText::new(vim.buffer.text());
            let line = text.line(vim.vim.cursor);
            self.note(
                Skip::ReplaceEraseAtLineStart,
                line > 0 && vim.vim.cursor <= text.indent_end(line),
            );
        }
        let copy = input.modifier == Modifier::Control && input.key == Key::Char('y');
        if copy && typing.awaiting == crate::vim::state::Awaiting::Nothing {
            self.typing_skip = self.typing_skip.or(Some(Skip::CopiedCharacterRetyped));
            self.note(Skip::CopiedCharacterRetyped, counted);
        }
    }

    /// 入力の始まりが Neovim と違う所へ動いたか（[`Skip::EraseAfterMovedStart`]）
    fn track_start(&mut self, vim: &Harness, before: &Before, text: &str) {
        match (&before.mode, &vim.vim.mode) {
            (Mode::Typing(typing), Mode::Typing(_)) => {
                let lines = |text: &str| text.matches('\n').count();
                let line_of = |text: &str, at: usize| text.get(..at).map_or(0, lines);
                if self.arrow_pressed {
                    let same_line =
                        line_of(&before.text, before.cursor) == line_of(text, vim.vim.cursor);
                    // 左へ動いても、入った所より右で同じ行なら、Neovim は入った所の列で止まる
                    let left_after_entry = vim.vim.cursor < before.cursor
                        && vim.vim.cursor > self.entered_at
                        && line_of(text, self.entered_at) == line_of(text, vim.vim.cursor);
                    // ほかの行へ動いても、入った所の列より右なら、Neovim は元の始まりのまま
                    let view = VimText::new(vim.buffer.text());
                    let column = vim.vim.cursor - view.line_range(view.line(vim.vim.cursor)).start;
                    let past_entry = !same_line && column > self.entered_column;
                    // 何か打ったあとは、動かなかった矢印・End でも、zz は入力の始まりを置き直す
                    self.start_moved = (vim.vim.cursor > before.cursor && same_line)
                        || (vim.vim.cursor >= before.cursor && self.typed_any)
                        || left_after_entry
                        || past_entry;
                } else if self.erase_pressed
                    && (lines(text) < lines(&before.text)
                        || (vim.vim.cursor < typing.start && !opens_line(typing)))
                {
                    self.start_moved = true;
                }
            }
            (_, Mode::Typing(entered)) => {
                let view = VimText::new(vim.buffer.text());
                let range = view.line_range(view.line(vim.vim.cursor));
                self.typed_any = false;
                self.entered_at = entered.start;
                self.entered_column = if opens_line(entered) {
                    0
                } else {
                    entered.start.saturating_sub(range.start)
                };
                self.start_moved =
                    before.paused && !range.is_empty() && vim.vim.cursor == range.end;
            }
            _ => {
                self.typed_any = false;
                self.start_moved = false;
            }
        }
    }

    /// 回数付きの入力で、入力の始まりが動いたかを覚える（[`Skip::CountedEraseAfterMovedStart`]）
    fn track_counted(&mut self, vim: &Harness) {
        if let Mode::Typing(typing) = &vim.vim.mode
            && typing
                .command
                .is_some_and(|command| command.count.is_some_and(|count| count.get() > 1))
        {
            self.moved_in_counted |= self.start_moved;
            self.note(
                Skip::CountedEraseAfterMovedStart,
                self.erased_in_counted && self.moved_in_counted,
            );
        }
    }

    /// キーを打ったあと（打つモードのキーも。`before` は打つ前の様子）
    fn after_key(&mut self, vim: &Harness, before: &Before) {
        let text = vim.text();
        self.track_dot_register(vim, before);
        match (&before.mode, &vim.vim.mode) {
            (Mode::Visual(visual), Mode::Typing(_)) => {
                self.block_typing = visual.kind == VisualKind::Block;
            }
            (_, Mode::Typing(_)) => {}
            _ => {
                self.block_typing = false;
                self.paste_after_arrow = PasteAfterArrow::No;
            }
        }
        self.track_start(vim, before, &text);
        self.track_counted(vim);
        let simulated = std::mem::take(&mut self.simulated);
        if let Some(keys) = self.played.take() {
            // マクロの中のキーは見えないので、マクロのキーから見積もる: 印を使うキーと、中の `.` と、中の入力を
            // あとの `.` でくり返すもの
            self.note(
                Skip::JumpAfterMovedLines,
                uses_jumps(&keys) && (!self.moved.is_empty() || moves_lines(&before.text, &text)),
            );
            self.cut |= keys.iter().any(|key| {
                key.modifier == crate::key::Modifier::Control
                    && matches!(key.key, crate::key::Key::Char('w' | 'u'))
            });
            let control_o = |key: &crate::key::KeyInput| {
                key.modifier == crate::key::Modifier::Control
                    && key.key == crate::key::Key::Char('o')
            };
            self.note(
                Skip::ChangeInCtrlOInMacro,
                keys.windows(2).any(|pair| {
                    control_o(&pair[0])
                        && matches!(pair[1].key, crate::key::Key::Char('c' | 's' | 'S' | 'C'))
                }),
            );
            let skip = typed_skip(&keys);
            let dot = keys.iter().any(|key| key.key == crate::key::Key::Char('.'));
            if let (true, Some(skip)) = (dot, skip.or(self.last_change_skip)) {
                self.note(skip, true);
            }
            if vim.vim.memory.last_change != before.last_change {
                self.last_change_skip = skip;
                self.last_change_pasted.clear();
            }
        } else if simulated {
            // 中のキーを打ったときに見分けた
        } else if (vim.vim.memory.last_change != before.last_change && !renoted(vim, before))
            || (matches!(before.mode, Mode::Typing(_))
                && !matches!(vim.vim.mode, Mode::Typing(_))
                && self.typing_skip.is_some())
        {
            // 抜けるときに同じ値を覚え直すこともあるので、抜けたときも見る
            self.last_change_skip = self.typing_skip;
            self.last_change_pasted.clone_from(&self.pasted);
            // 打つモードを抜けて覚え直したときは、打つモードに入ったときの様子のまま
            match &before.mode {
                Mode::Visual(visual) => self.line_visual_change = visual.kind == VisualKind::Line,
                Mode::Typing(_) => {}
                _ => self.line_visual_change = false,
            }
            let from_visual = vim
                .vim
                .memory
                .last_change
                .as_ref()
                .is_some_and(|last| last.visual.is_some());
            if from_visual && self.visual_motion_failed {
                self.last_change_skip = Some(Skip::FailedMotionInVisualThenDot);
            }
        }
        // Visual から打つモードに入ったら、抜けて覚えるときまで持ち越す
        if let (Mode::Visual(visual), Mode::Typing(_)) = (&before.mode, &vim.vim.mode) {
            self.line_visual_change = visual.kind == VisualKind::Line;
        }
        // `gv` で選び直した選択に当てた変更（`.` で覚え直したときも、同じ `gv` の選択のまま）
        if vim.vim.memory.last_change != before.last_change
            && let (
                Some(LastChange {
                    visual: Some(visual),
                    ..
                }),
                Some(wide),
            ) = (&vim.vim.memory.last_change, self.reselected)
        {
            self.sized_change = Some((Arc::clone(visual), wide));
        }
        // `Ctrl-O` のあとは、入り直す入力まで持ち越す
        if !matches!(vim.vim.mode, Mode::Typing(_)) && vim.vim.resume == Resume::No {
            self.typing_skip = None;
            self.pasted.clear();
            self.macro_left_typing = false;
        }
        // 写した Vim でマクロの中を見分けている間は、外の `Ctrl-O` の様子を保つ
        let paused = !matches!(vim.vim.mode, Mode::Typing(_)) && vim.vim.resume != Resume::No;
        if self.depth > 0 {
        } else if matches!(before.mode, Mode::Typing(_)) && paused {
            // 同じ入力の前の `Ctrl-O` で覚え直していたら、それも保つ（`Ctrl-O` で戻った打つモードでは消さない）
            self.pause_cut |= vim.vim.memory.last_change != before.last_change;
        } else if !paused && !matches!(vim.vim.mode, Mode::Typing(_)) {
            self.pause_cut = false;
        }
        self.note(
            Skip::OpenLastLineEmptied,
            !before.text.is_empty() && !before.text.ends_with('\n') && text.ends_with('\n'),
        );
        self.track_lines(vim, before, &text);
    }

    /// 行を動かす編集なら、そのときの印を覚える。最後の行まで消したなら、行が消えた選択の端も覚える
    /// （[`Skip::SelectionMarkAfterLastLinesDeleted`]）
    fn track_lines(&mut self, vim: &Harness, before: &Before, text: &str) {
        if moves_lines(&before.text, text) {
            self.lines_moved(vim);
        }
        if last_lines_deleted(&before.text, text) {
            let last_line = VimText::new(vim.buffer.text()).last_line();
            let ends = before.selection_ends(last_line);
            self.deleted_ends = vim.vim.memory.last_visual.map(|last| (ends, last));
        }
    }

    /// 行を動かす編集のあとに、そのときの印を覚える（[`Skip::JumpAfterMovedLines`]）
    fn lines_moved(&mut self, vim: &Harness) {
        if self.ex_moves_lines {
            return;
        }
        let memory = &vim.vim.memory;
        self.moved.push(memory.marks.context());
        self.jumps_moved |= memory.jumps != JumpList::default();
    }

    /// コマンドを打つ前
    fn before(&mut self, vim: &Harness, command: &Command) {
        self.note(
            Skip::VisualPutOfEmptyRegister,
            visual_put_of_empty_register(vim, command),
        );
        self.before_paused(vim, command);
        if command.kind == CommandKind::Repeat {
            self.before_dot(vim, command);
        }
        if let CommandKind::Play(replay) = command.kind {
            self.before_play(vim, command, replay);
        }
        self.note(
            Skip::EmptyChangeOnEmptyLine,
            empty_change_on_empty_line(vim, command),
        );
        self.note(
            Skip::CountedBlockInsertAfterFind,
            self.visual_found_enter_key
                && matches!(vim.vim.mode, Mode::Visual(_))
                && matches!(command.kind, CommandKind::BlockInsert(_))
                && command.count.is_some_and(|count| count.get() > 1),
        );
        if matches!(command.kind, CommandKind::Undo | CommandKind::Redo) {
            self.note(Skip::UndoAfterCut, self.cut);
            self.note(Skip::UndoAfterMacroLeftTyping, self.typed_after_macro);
            self.rewound = true;
            self.note(Skip::EmptyUndoStep, self.unchanged_change);
        }
        self.before_jumps(vim, command);
        self.before_visual(vim, command);
        if let (Some(skip), CommandKind::Put(_)) = (self.block_taken, command.kind) {
            self.note(skip, true);
        }
        let taken = [
            (
                Skip::BlockToLineEndPut,
                takes_block_to_line_end(vim, command),
            ),
            (
                Skip::BlockWiderThanItsRows,
                block_wider_than_its_rows(vim, command),
            ),
            (
                Skip::BlockTakenOverShortLines,
                block_taken_over_short_lines(vim, command),
            ),
        ]
        .into_iter()
        .find_map(|(skip, applies)| applies.then_some(skip));
        self.block_taken = self.block_taken.or(taken);
        self.note(
            Skip::CaseOperatorAtLineStart,
            case_operator_at_line_start(vim, command),
        );
        self.before_search(vim, command);
        self.note(
            Skip::JoinFromLastLine,
            joins_from_the_last_line(vim, command),
        );
        self.note(
            Skip::WordObjectPastTheLine,
            word_object_past_the_line(vim, command),
        );
        self.note(
            Skip::InnerWordOnEmptyLastLine,
            inner_word_on_empty_last_line(vim, command),
        );
        self.note(
            Skip::QuoteBetweenStrings,
            quote_between_strings(vim, command),
        );
        self.note(
            Skip::BlockOverWideCharacters,
            block_over_wide_characters(vim, command),
        );
        self.note(Skip::EmptyText, put_into_empty_text(vim, command));
        if let CommandKind::Put(_) = command.kind {
            self.before_put(vim, command);
        }
        self.note(
            Skip::NumberPastTheSelectionAfterDollar,
            matches!(command.kind, CommandKind::Increment(_))
                && matches!(vim.vim.mode, Mode::Visual(visual) if visual.kind == VisualKind::Char)
                && vim.vim.column == Some(DisplayColumn::End),
        );
    }

    /// 検索の前（[`Skip::SearchPastTheEndInCtrlO`] [`Skip::StarOnBlockToLineEnd`] [`Skip::EmptyMatchSearch`]）
    fn before_search(&mut self, vim: &Harness, command: &Command) {
        self.note(
            Skip::EmptyMatchSearch,
            uses_last_pattern(command) && last_pattern_matches_empty(vim),
        );
        self.note(
            Skip::SearchPastTheEndInCtrlO,
            search_past_the_end_in_ctrl_o(vim, command),
        );
        self.note(
            Skip::StarOnBlockToLineEnd,
            star_on_block_to_line_end(vim, command),
        );
    }

    /// 貼る前: 読むだけのレジスタ `/` `.` が Neovim と違うか（[`Skip::StarPatternRegister`]
    /// [`Skip::EditingKeyInDotRegister`]）
    fn before_put(&mut self, vim: &Harness, command: &Command) {
        self.note(
            Skip::StarPatternRegister,
            command.register == Some(RegisterName::ReadOnly('/')) && self.reads_star_pattern(vim),
        );
        self.note(
            Skip::EditingKeyInDotRegister,
            command.register == Some(RegisterName::ReadOnly('.')) && self.editing_in_dot,
        );
        let paused = vim.vim.resume != Resume::No;
        let reads_dot = command.register == Some(RegisterName::ReadOnly('.'));
        self.note(
            Skip::DotRegisterAfterPutInCtrlO,
            reads_dot && self.dot_put_in_pause == DotPutInPause::PausedAgain,
        );
        if reads_dot && paused {
            self.dot_put_in_pause = DotPutInPause::Put;
        }
        let past =
            matches!(command.kind, CommandKind::Put(put) if put.cursor == PutCursor::PastText);
        let empty = vim.vim.memory.last_inserted.is_empty();
        self.note(
            Skip::DotRegisterPutBeforeInsert,
            command.register == Some(RegisterName::ReadOnly('.'))
                && ((past && (paused || empty)) || (paused && empty)),
        );
        self.note(
            Skip::DotRegisterWithNewline,
            reads_dot && retypes_differently(vim),
        );
    }

    /// `Ctrl-O` のあとのコマンドを打つ前（[`Skip::LineStartInCtrlOAtLastCharacter`]
    /// [`Skip::ColumnAfterOperatorInCtrlO`]）
    fn before_paused(&mut self, vim: &Harness, command: &Command) {
        let Resume::After { at, .. } = vim.vim.resume else {
            return;
        };
        if self.dot_put_in_pause == DotPutInPause::Put {
            self.dot_put_in_pause = DotPutInPause::PausedAgain;
        }
        let text = VimText::new(vim.buffer.text());
        let line = text.line(vim.vim.cursor);
        let range = text.line_range(line);
        let to = match command.kind {
            CommandKind::Move(Motion::LineStart) => Some(range.start),
            CommandKind::Move(Motion::FirstNonBlank) => Some(text.first_non_blank(line)),
            _ => None,
        };
        self.note(
            Skip::LineStartInCtrlOAtLastCharacter,
            at == Rejoin::LineEnd(line)
                && !range.is_empty()
                && to == Some(text.last_char_start(line)),
        );
        self.undone_in_pause |= matches!(command.kind, CommandKind::Undo | CommandKind::Redo);
        self.note(
            Skip::ChangeInCtrlOInMacro,
            self.depth > 0
                && matches!(
                    command.kind,
                    CommandKind::Operate(Operation {
                        operator: Operator::Change,
                        ..
                    })
                ),
        );
        if matches!(command.kind, CommandKind::Operate(_)) {
            let tab_width = vim.vim.settings.tab_width;
            self.paused_operator = Some(match vim.vim.column {
                Some(DisplayColumn::At(column)) => column,
                Some(DisplayColumn::End) => usize::MAX,
                None => text.display_column(vim.vim.cursor, tab_width),
            });
        }
    }

    /// `.` を打つ前: 直前の変更を打ったときに見分けたものと、`.` で違ってよいもの
    fn before_dot(&mut self, vim: &Harness, command: &Command) {
        if let Some(skip) = self.last_change_skip {
            self.note(skip, true);
        }
        self.note(Skip::DotInCtrlO, self.pause_cut);
        self.note(
            Skip::DotRegisterAfterPutInCtrlO,
            self.dot_put_in_pause == DotPutInPause::PausedAgain,
        );
        let register_changed = self
            .last_change_pasted
            .iter()
            .any(|(name, content)| pasted_content(vim, *name) != *content);
        self.note(Skip::RegisterThenDot, register_changed);
        let Some(last) = &vim.vim.memory.last_change else {
            return;
        };
        let text = VimText::new(vim.buffer.text());
        // 矩形で当てた変更を、全角の文字がある行でくり返す（矩形を選び直す動きが届く所までを、テキストの終わりまでと
        // 見積もる）
        let block = last
            .visual
            .as_deref()
            .is_some_and(|visual| sized_selection(visual).0 == VisualKind::Block);
        self.note(
            Skip::BlockOverWideCharacters,
            block && wide_or_tab(vim, text.line(vim.vim.cursor), text.last_line()),
        );
        let below = text.last_line() - text.line(vim.vim.cursor);
        let past_the_end = last
            .visual
            .iter()
            .flat_map(|commands| commands.iter())
            .any(|item| {
                matches!(
                    item,
                    Queued::Command(Command { kind: CommandKind::Move(Motion::Down), count: Some(count), .. })
                        if count.get() > below
                )
            });
        self.note(Skip::SizedVisualDotPastTheEnd, past_the_end);
        if let (Some((sized, measured_wide)), Some(visual)) = (&self.sized_change, &last.visual)
            && sized == visual
        {
            let (kind, down, right) = sized_selection(sized);
            let after_dollar =
                kind == VisualKind::Line && vim.vim.column == Some(DisplayColumn::End);
            let (first, last_line) = (
                text.line(vim.vim.cursor),
                (text.line(vim.vim.cursor) + down).min(text.last_line()),
            );
            self.note(
                Skip::SizedVisualDotOverWideCharacters,
                kind != VisualKind::Line && (*measured_wide || wide_or_tab(vim, first, last_line)),
            );
            self.note(Skip::SizedLinesDotAfterDollar, after_dollar);
            let tab_width = vim.vim.settings.tab_width;
            let right_edge = text.display_column(vim.vim.cursor, tab_width) + right + 1;
            let short = (first..=last_line)
                .any(|line| text.display_column(text.line_range(line).end, tab_width) < right_edge);
            self.note(
                Skip::SizedBlockDotOverShortLines,
                kind == VisualKind::Block && short,
            );
        }
        let whole_lines = matches!(
            last.command.kind,
            CommandKind::Operate(Operation {
                target: Target::SelectedLines(_),
                ..
            })
        );
        self.note(
            Skip::WholeLinesFromVisualThenDot,
            whole_lines && !self.line_visual_change,
        );
        // すべての行を選び直して貼る `.`（貼ったあとのテキストが、貼ったレジスタの中身だけになる）
        let all_lines_put = reselects_lines(last)
            && matches!(last.command.kind, CommandKind::Put(_))
            && vim
                .register(last.command.register.map_or('"', RegisterName::key))
                .is_some_and(|put| {
                    let mut fork = vim.fork();
                    fork.keys(".");
                    fork.text() == put
                });
        self.note(Skip::EmptyText, all_lines_put);
        let counted_insert = last.command.count.is_some()
            && matches!(
                last.command.kind,
                CommandKind::Insert(_) | CommandKind::BlockInsert(_)
            );
        self.note(
            Skip::CountedVisualDot,
            (command.count.is_some() || counted_insert) && last.visual.is_some(),
        );
        // `.` は、くり返すコマンドを打ったときと同じに見分ける
        let mut repeated = last.command;
        if command.count.is_some() {
            repeated.count = command.count;
        }
        if repeated.kind != CommandKind::Repeat {
            self.before(vim, &repeated);
        }
    }

    /// `@` を打つ前: マクロの中のコマンドを見分ける
    fn before_play(&mut self, vim: &Harness, command: &Command, replay: Replay) {
        let memory = &vim.vim.memory;
        let name = match replay {
            Replay::Macro(name) => Some(name),
            Replay::Last => memory.last_macro,
            Replay::Ex => None,
        };
        let keys = name.and_then(|name| memory.macros.get(&name)).cloned();
        let changes_mode = keys.as_ref().is_some_and(|keys| {
            keys.iter()
                .any(|key| matches!(key.key, crate::key::Key::Char('v' | 'V')))
        });
        self.note(
            Skip::VisualLinePlayAcrossModes,
            changes_mode
                && matches!(vim.vim.mode, Mode::Visual(visual) if visual.kind == VisualKind::Line),
        );
        // 1 回だけ流すものは写した Vim で見分け、ほか（行単位の Visual の `@`・深い入れ子）はキーから見積もる
        let once = !matches!(vim.vim.mode, Mode::Visual(visual) if visual.kind == VisualKind::Line);
        if let Mode::Visual(visual) = vim.vim.mode
            && visual.kind == VisualKind::Line
        {
            let text = VimText::new(vim.buffer.text());
            self.ex_sent = Some(ExSent {
                shifts: false,
                shifts_somewhere: false,
                follows_lines: text.line(visual.anchor) != text.line(vim.vim.cursor),
                column: vim.vim.kept_column(&text),
                lines: text.last_line() + 1,
                before: (vim.text(), vim.vim.cursor),
                undo_step_over: None,
                empty: EmptyText::Lines,
                substitutes: false,
                empty_line_change: false,
            });
        }
        match keys {
            Some(keys) if once && self.depth < 4 => {
                self.simulate(vim, &keys, command.count.map_or(1, Count::get));
                self.simulated = true;
            }
            keys => self.played = keys,
        }
    }

    /// コマンドを打ったあと（`before` は打つ前の様子）
    fn after(&mut self, vim: &Harness, command: &Command, before: &Before) {
        self.after_kinds(vim, command, before);
        let text = vim.text();
        self.note(
            Skip::ShiftOverTabIndent,
            shifts(vim, command) && shifts_tab_indent(&before.text, &text),
        );
        let repeated = command.kind == CommandKind::Repeat
            && before
                .last_change
                .as_ref()
                .is_some_and(|last| reads_char(&last.command));
        // マクロの中は、写した Vim で見分けた最後のコマンドのもの（[`Self::simulate`]）
        let played = matches!(command.kind, CommandKind::Play(_)) && self.char_failed;
        self.char_failed = vim.last == Taken::Failed && (reads_char(command) || repeated || played);
        // `&` は `:s` と同じく、一致した所を同じ文字列に置き換えても段を作る（見つからずに失敗すれば作らない）
        self.note(
            Skip::SubstituteWithoutPattern,
            command.kind == CommandKind::RepeatSubstitute && self.replacement_without_pattern,
        );
        let substituted =
            command.kind == CommandKind::RepeatSubstitute && vim.last != Taken::Failed;
        self.note(Skip::EmptyText, substituted && before.text.is_empty());
        if (changes_text(command) || substituted) && text == before.text && !self.rewound {
            self.unchanged_change = true;
        }
        if vim.last == Taken::Failed
            && let Some(on_failure) = column_on_failure(command)
        {
            self.note(Skip::FailedMotion, kept_column_differs(vim, on_failure));
        }
        self.note(
            Skip::BracketObjectPastTheLine,
            vim.last == Taken::Failed && uses_bracket_object(command, before),
        );
        self.note(
            Skip::EmptyText,
            (before.text.is_empty() || text.is_empty()) && matches!(vim.vim.mode, Mode::Typing(_)),
        );
        let from_visual = matches!(before.mode, Mode::Visual(_)) && command.kind.repeats();
        // 読むだけのレジスタに書くオペレータ（Neovim は、失敗してもくり返すものに覚える）
        let read_only = matches!(command.register, Some(RegisterName::ReadOnly(_)))
            && matches!(command.kind, CommandKind::Operate(operation) if operation.operator != Operator::Yank);
        if (from_visual
            || read_only
            || matches!(
                command.kind,
                CommandKind::Increment(_) | CommandKind::Put(_)
            ))
            && vim.last == Taken::Failed
        {
            self.last_change_skip = Some(Skip::FailedChangeThenDot);
        }
        // マクロが Visual の中で止まったときは、写した Vim で見分けたもの（[`Self::simulate`]）を残す
        if matches!(before.mode, Mode::Normal)
            && matches!(vim.vim.mode, Mode::Visual(_))
            && !matches!(command.kind, CommandKind::Play(_))
        {
            self.visual_motion_failed = false;
            self.visual_found_enter_key = false;
        }
        if command.kind == CommandKind::Reselect
            && vim.last == Taken::Done
            && let Some(visual) = vim.vim.visual()
        {
            let view = VimText::new(vim.buffer.text());
            let (anchor, head) = (view.line(visual.anchor), view.line(vim.vim.cursor));
            self.reselected = Some(wide_or_tab(vim, anchor.min(head), anchor.max(head)));
        } else if !matches!(before.mode, Mode::Visual(_)) && matches!(vim.vim.mode, Mode::Visual(_))
        {
            self.reselected = None;
        }
        let found_enter_key = matches!(
            command.kind,
            CommandKind::Move(Motion::FindChar {
                target: 'a' | 'A' | 'i' | 'I' | 'o' | 'O' | 'r' | 'R',
                ..
            })
        );
        self.visual_found_enter_key |=
            found_enter_key && matches!(vim.vim.mode, Mode::Visual(_)) && vim.last == Taken::Done;
        // Neovim が選び直すキーに残す失敗: 前へ進む語の動き・検索と、失敗しても動いた動き（回数の分は動けなかった
        // `2gk` など）
        let forward_word = matches!(
            command.kind,
            CommandKind::Move(
                Motion::WordForward(_)
                    | Motion::WordEnd(_)
                    | Motion::SearchAgain(_)
                    | Motion::SearchWord { .. }
            )
        );
        // 失敗しても動いたテキストオブジェクトも（最後の 1 行だけの段落で、カーソルを行の頭へ動かす `Vip` など）
        let moved = (matches!(command.kind, CommandKind::Move(_)) || object_of(command).is_some())
            && vim.vim.cursor != before.cursor;
        self.visual_motion_failed |= (forward_word || moved)
            && matches!(vim.vim.mode, Mode::Visual(_))
            && vim.last == Taken::Failed;
        self.track_star_pattern(vim, command, before);
        let in_place = matches!(motion_of(command), Some(Motion::ScreenRowFirstNonBlank))
            && vim.vim.cursor == before.cursor
            && kept_column(vim) != DisplayColumn::At(0);
        self.note(Skip::ScreenLineStartInPlace, in_place);
    }

    /// `Ctrl-O` のあとのオペレータ・`.`・マクロ・行単位の Visual で貼ったあと・行をまたいで消したあと・選択を
    /// テキストオブジェクトで広げたあと（[`Skip::WidenedObjectDetails`] [`Skip::ColumnAfterOperatorInCtrlO`] [`Skip::RegisterThenDot`] [`Skip::UndoAfterMacroLeftTyping`]
    /// [`Skip::JumpAfterMovedLines`] [`Skip::MarkAfterCharwiseJoin`]）
    fn after_kinds(&mut self, vim: &Harness, command: &Command, before: &Before) {
        self.note(
            Skip::FailedMacroInCtrlO,
            before.paused
                && vim.last == Taken::Failed
                && matches!(command.kind, CommandKind::Play(_))
                && macro_has_keys(vim),
        );
        self.note(
            Skip::WidenedObjectDetails,
            widens_in_detail(vim, command, before),
        );
        if matches!(
            command.kind,
            CommandKind::Operate(Operation {
                operator: Operator::Delete | Operator::Change,
                ..
            })
        ) && deleted_into_a_line(&before.text, &vim.text())
        {
            let memory = &vim.vim.memory;
            self.shifted_marks.push((
                Skip::MarkAfterCharwiseJoin,
                memory.marks.clone(),
                memory.last_insert,
            ));
        }
        if let Some(kept) = self.paused_operator.take() {
            let text = VimText::new(vim.buffer.text());
            let line = text.line(vim.vim.cursor);
            let column = text.display_column(vim.vim.cursor, vim.vim.settings.tab_width);
            self.note(
                Skip::ColumnAfterOperatorInCtrlO,
                !text.line_range(line).is_empty()
                    && vim.vim.cursor == text.last_char_start(line)
                    && kept > column,
            );
            self.note(
                Skip::LineEndAfterOperatorInCtrlO,
                deleted_from_line_end(vim, &before.text),
            );
        }
        if command.kind == CommandKind::Repeat {
            self.after_dot(vim);
        }
        if matches!(command.kind, CommandKind::Play(_)) && matches!(vim.vim.mode, Mode::Typing(_)) {
            self.macro_left_typing = true;
        }
        // 行単位の Visual で貼ると、Neovim は行を消してから貼るので、行の数が変わらなくても消した行の印を消す
        if matches!(before.mode, Mode::Visual(visual) if visual.kind == VisualKind::Line)
            && matches!(command.kind, CommandKind::Put(_))
            && vim.text() != before.text
        {
            self.lines_moved(vim);
        }
    }

    /// `.` のあと: くり返す変更でレジスタを書き換えてから読み直した（`C<C-r>"<Esc>.` は `C` が `"` を書き換える。
    /// [`Skip::RegisterThenDot`]）
    fn after_dot(&mut self, vim: &Harness) {
        let rewritten = self
            .last_change_pasted
            .iter()
            .any(|(name, content)| pasted_content(vim, *name) != *content);
        self.note(Skip::RegisterThenDot, rewritten);
    }

    /// `*` `#` `g*` `g#`（Visual の `*` `#`、`.` でくり返した `d*` なども）のあとに、決めたパターンを覚える
    /// （[`Skip::StarPatternRegister`]）
    fn track_star_pattern(&mut self, vim: &Harness, command: &Command, before: &Before) {
        let star = |command: &Command| {
            matches!(motion_of(command), Some(Motion::SearchWord { .. }))
                || matches!(command.kind, CommandKind::SearchSelection(_))
        };
        let repeated = command.kind == CommandKind::Repeat
            && before
                .last_change
                .as_ref()
                .is_some_and(|last| star(&last.command));
        if (star(command) || repeated)
            && let Some(last) = &vim.vim.memory.last_search
        {
            self.star_pattern = Some(last.pattern.source().to_string());
        }
        let whole = |command: &Command| {
            matches!(
                motion_of(command),
                Some(Motion::SearchWord {
                    word: crate::vim::command::WordMatch::Whole,
                    ..
                })
            )
        };
        let repeated_whole = command.kind == CommandKind::Repeat
            && before
                .last_change
                .as_ref()
                .is_some_and(|last| whole(&last.command));
        if (whole(command) || repeated_whole)
            && let Some(last) = &vim.vim.memory.last_search
        {
            self.note(
                Skip::StarInsideLongerWord,
                found_inside_a_word(&before.text, last.pattern.source()),
            );
        }
    }

    /// 直前の検索のパターンが、`*` `#` などで決めたものか（[`Skip::StarPatternRegister`]）
    fn reads_star_pattern(&self, vim: &Harness) -> bool {
        let last = vim.vim.memory.last_search.as_ref();
        last.is_some_and(|last| self.star_pattern.as_deref() == Some(last.pattern.source()))
    }

    /// Visual のコマンドを打つ前（[`Skip::VisualReplaceWithNewline`] [`Skip::LinesPutOverEmptyBlock`]）
    fn before_visual(&mut self, vim: &Harness, command: &Command) {
        self.note(
            Skip::VisualReplaceWithNewline,
            matches!(vim.vim.mode, Mode::Visual(_))
                && command.kind == CommandKind::ReplaceChar('\n'),
        );
        self.note(
            Skip::LinesPutOverEmptyBlock,
            lines_put_over_empty_block(vim, command),
        );
    }

    /// 印・飛ぶ前の位置・ジャンプリストを使うコマンドを打つ前（[`Skip::JumpAfterMovedLines`]
    /// [`Skip::MarkAfterCharwiseJoin`] [`Skip::MarkAfterEnterAtLineStart`]）
    fn before_jumps(&mut self, vim: &Harness, command: &Command) {
        let memory = &vim.vim.memory;
        let context = memory.marks.context();
        self.note(
            Skip::ContextAfterOperatorInPlace,
            used_mark(command) == Some(MarkName::Context)
                && self.operator_jumped
                && self.context_at_operator == context,
        );
        if let CommandKind::Operate(Operation {
            target: Target::Motion(motion),
            ..
        }) = command.kind
            && motion.is_jump()
        {
            self.operator_jumped = true;
            self.context_at_operator = context;
        }
        let shifted = self.shifted_marks.iter().find(|(_, marks, insert)| {
            match (command.kind, used_mark(command)) {
                (CommandKind::Insert(InsertAt::LastInsert), _) => {
                    memory.last_insert.is_some_and(|mark| *insert == Some(mark))
                }
                (_, Some(MarkName::Letter(letter))) => memory
                    .marks
                    .letter(letter)
                    .is_some_and(|mark| marks.letter(letter) == Some(mark)),
                _ => false,
            }
        });
        if let Some(&(skip, _, _)) = shifted {
            self.note(skip, true);
        }
        self.note(
            Skip::JumpAfterMovedLines,
            self.uses_moved_mark(vim, command),
        );
        self.note(
            Skip::SelectionMarkAfterLastLinesDeleted,
            self.deleted_ends.as_ref().is_some_and(|(ends, last)| {
                memory.last_visual == Some(*last)
                    && matches!(used_mark(command), Some(MarkName::LastSelection(end)) if ends.contains(&end))
            }),
        );
    }

    /// コマンドが、行を動かす編集の前から覚えていた飛ぶ前の位置かジャンプリストを使う
    fn uses_moved_mark(&self, vim: &Harness, command: &Command) -> bool {
        match command.kind {
            CommandKind::Jump(_) => self.jumps_moved,
            _ => {
                used_mark(command) == Some(MarkName::Context)
                    && self.moved.contains(&vim.vim.memory.marks.context())
            }
        }
    }
}

/// 打つモードで打ったキーが、そのあとの `.` を Neovim と違ってよいものにするか
fn typed_key_skip(input: crate::key::KeyInput) -> Option<Skip> {
    use crate::key::Key;
    matches!(
        input.key,
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
    )
    .then_some(Skip::ArrowThenDot)
}

/// Neovim 0.13 が `Ctrl-R` で、中身を打ったものとして入れるレジスタ（[`Skip::TypedRegister`]）。名前付き・番号・
/// クリップボードのレジスタと、文字単位の `-` は、そのまま入れる
fn typed_by_nvim(vim: &Harness, name: char) -> bool {
    let literal = name.is_ascii_alphanumeric()
        || matches!(name, '+' | '*')
        || (name == '-'
            && vim
                .vim
                .register('-')
                .is_some_and(|register| register.kind == RegisterKind::Charwise));
    !literal
}

/// zz が `Ctrl-R` で入れるレジスタの中身（[`Skip::RegisterThenDot`]）
fn pasted_content(vim: &Harness, name: char) -> String {
    match name {
        '.' => vim.vim.memory.last_inserted.clone(),
        _ => vim.register(name).unwrap_or_default(),
    }
}

/// 空のテキスト・空の 1 行だけのテキストに貼るか、すべての行を選んだ行単位の Visual で貼る（[`Skip::EmptyText`]）
fn put_into_empty_text(vim: &Harness, command: &Command) -> bool {
    let text = vim.text();
    let visual = matches!(vim.vim.mode, Mode::Visual(_));
    let all_lines = match vim.vim.mode {
        Mode::Visual(visual) if visual.kind == VisualKind::Line => {
            let text = VimText::new(vim.buffer.text());
            let (anchor, head) = (text.line(visual.anchor), text.line(vim.vim.cursor));
            anchor.min(head) == 0 && anchor.max(head) == text.last_line()
        }
        _ => false,
    };
    matches!(command.kind, CommandKind::Put(_))
        && (text.is_empty() || (visual && text == "\n") || all_lines)
}

/// 空のレジスタを Visual で貼る（[`Skip::VisualPutOfEmptyRegister`]）
fn visual_put_of_empty_register(vim: &Harness, command: &Command) -> bool {
    let empty_register = command
        .register
        .map_or(Some('"'), |name| Some(name.key()))
        .is_some_and(|name| vim.register(name).is_none_or(|text| text.is_empty()));
    matches!(command.kind, CommandKind::Put(_))
        && matches!(vim.vim.mode, Mode::Visual(_))
        && empty_register
}

/// 空の行だけを選んだ矩形に、行単位のレジスタを貼る（[`Skip::LinesPutOverEmptyBlock`]）
fn lines_put_over_empty_block(vim: &Harness, command: &Command) -> bool {
    let Mode::Visual(visual) = vim.vim.mode else {
        return false;
    };
    let name = command.register.map_or('"', RegisterName::key);
    let linewise = vim
        .vim
        .register(name)
        .is_some_and(|register| register.kind == RegisterKind::Linewise);
    let text = VimText::new(vim.buffer.text());
    let (anchor, head) = (text.line(visual.anchor), text.line(vim.vim.cursor));
    matches!(command.kind, CommandKind::Put(_))
        && visual.kind == VisualKind::Block
        && linewise
        && (anchor.min(head)..=anchor.max(head)).all(|line| text.line_range(line).is_empty())
}

/// 空の行で、何も消さない `C` `cg_` `ce` `ciw` `ciW`（[`Skip::EmptyChangeOnEmptyLine`]）
fn empty_change_on_empty_line(vim: &Harness, command: &Command) -> bool {
    let empty_line = {
        let text = VimText::new(vim.buffer.text());
        text.line_range(text.line(vim.vim.cursor)).is_empty()
    };
    let empty_change = match command.kind {
        CommandKind::Operate(Operation {
            operator: Operator::Change,
            target,
            ..
        }) => match target {
            Target::Motion(motion) => matches!(
                motion,
                Motion::LineEnd | Motion::LastNonBlank | Motion::WordEnd(_)
            ),
            Target::Object(object) => {
                matches!(object.kind, ObjectKind::Word(_)) && object.scope == Scope::Inner
            }
            _ => false,
        },
        _ => false,
    };
    empty_line && empty_change
}

/// 1 文字を読むコマンド（`f` `t` `F` `T` `r` `m` `'` `` ` ``。オペレータのあとも）
fn reads_char(command: &Command) -> bool {
    let motion = match command.kind {
        CommandKind::ReplaceChar(_) | CommandKind::SetMark(_) => return true,
        CommandKind::Move(motion)
        | CommandKind::Operate(Operation {
            target: Target::Motion(motion),
            ..
        }) => motion,
        _ => return false,
    };
    matches!(motion, Motion::FindChar { .. } | Motion::Mark { .. })
}

/// マクロのキーに、飛ぶ前の位置かジャンプリストを使うキー（`''` など、`Ctrl-O` `Ctrl-I`）があるか
fn uses_jumps(keys: &[crate::key::KeyInput]) -> bool {
    use crate::key::{Key, Modifier};
    let mark = |key: &crate::key::KeyInput| matches!(key.key, Key::Char('\'' | '`'));
    keys.iter().any(|key| {
        key.key == Key::Tab
            || (key.modifier == Modifier::Control && matches!(key.key, Key::Char('o' | 'i')))
    }) || keys.windows(2).any(|pair| mark(&pair[0]) && mark(&pair[1]))
}

/// マクロのキーのうち、そのあとの `.` を Neovim と違ってよいものにする最初のもの（打つモードで打ったかは見ない。
/// `Ctrl-R` は、レジスタの中身が変わったかを見ずに [`Skip::RegisterThenDot`] とする）
fn typed_skip(keys: &[crate::key::KeyInput]) -> Option<Skip> {
    keys.iter().find_map(|&key| {
        let control_r =
            key.modifier == crate::key::Modifier::Control && key.key == crate::key::Key::Char('r');
        typed_key_skip(key).or(control_r.then_some(Skip::RegisterThenDot))
    })
}

/// テキストの後ろの行だけを、最後の行まで消した
fn last_lines_deleted(before: &str, after: &str) -> bool {
    before
        .strip_prefix(after.trim_end_matches('\n'))
        .is_some_and(|deleted| deleted.trim_end_matches('\n').contains('\n'))
}

/// 最後に流したマクロに、キーが入っている（空なら、マクロの中ではなく `@` が失敗する）
fn macro_has_keys(vim: &Harness) -> bool {
    let memory = &vim.vim.memory;
    memory
        .last_macro
        .and_then(|name| memory.macros.get(&name))
        .is_some_and(|keys| !keys.is_empty())
}

/// コマンドが動く先の印
fn used_mark(command: &Command) -> Option<MarkName> {
    match motion_of(command)? {
        Motion::Mark { name, .. } => Some(name),
        _ => None,
    }
}

/// コマンドのモーション（動き・オペレータのモーション）
const fn motion_of(command: &Command) -> Option<Motion> {
    match command.kind {
        CommandKind::Move(motion)
        | CommandKind::Operate(Operation {
            target: Target::Motion(motion),
            ..
        }) => Some(motion),
        _ => None,
    }
}

/// テキストを変えるはずのコマンド（Neovim は何も変えなくても元に戻す段を作ることがある）
const fn changes_text(command: &Command) -> bool {
    match command.kind {
        CommandKind::Operate(operation) => !matches!(operation.operator, Operator::Yank),
        CommandKind::Put(_)
        | CommandKind::ReplaceChar(_)
        | CommandKind::ToggleCaseChar
        | CommandKind::Join(_)
        | CommandKind::Increment(_)
        | CommandKind::BlankLines(_)
        | CommandKind::Repeat
        | CommandKind::Play(_) => true,
        _ => false,
    }
}

/// `.` が直前の変更を覚え直しただけ（回数とレジスタのほかは同じ）。覚え直す前に見分けたことを保つ
fn renoted(vim: &Harness, before: &Before) -> bool {
    let (Some(was), Some(now)) = (&before.last_change, &vim.vim.memory.last_change) else {
        return false;
    };
    !matches!(before.mode, Mode::Typing(_))
        && was.keys == now.keys
        && was.visual == now.visual
        && was.command.kind == now.command.kind
}

/// 行の数が変わった・2 行以上が変わった（Neovim が印を動かす編集。1 行の中の編集では動かさない）
fn moves_lines(before: &str, after: &str) -> bool {
    let before: Vec<&str> = before.split('\n').collect();
    let after: Vec<&str> = after.split('\n').collect();
    let changed = before
        .iter()
        .zip(&after)
        .filter(|(before, after)| before != after)
        .count();
    before.len() != after.len() || changed >= 2
}

/// `o` `O` で開いた行に打っている（入力をまだ区切っていない）
fn opens_line(typing: &crate::vim::state::Typing) -> bool {
    typing
        .command
        .is_some_and(|command| matches!(command.kind, CommandKind::OpenLine(_)))
}

/// 送った Ex コマンドが、カーソルの下の最後の行までを消し、消した最初の行に、保っていた列がある
/// （[`Skip::ColumnAfterLastLinesDeleted`]）
fn keeps_column_over_deleted_lines(vim: &Harness, sent: &ExSent) -> bool {
    let text = VimText::new(vim.buffer.text());
    let (before, cursor) = &sent.before;
    let after = vim.text();
    let deleted = before.strip_prefix(after.as_str()).unwrap_or_default();
    let DisplayColumn::At(column) = sent.column else {
        return false;
    };
    let width: usize = deleted
        .lines()
        .next()
        .map_or(0, unicode_width::UnicodeWidthStr::width);
    *cursor == vim.vim.cursor
        && text.line(*cursor) == text.last_line()
        && vim.vim.kept_column(&text) != sent.column
        && column < width
}

/// `".` を打つモードで打ち直すと、貼るのと違うかもしれない（[`Skip::DotRegisterWithNewline`]）
fn retypes_differently(vim: &Harness) -> bool {
    let inserted = &vim.vim.memory.last_inserted;
    let text = VimText::new(vim.buffer.text());
    let line = text.line(vim.vim.cursor);
    let indented = text.indent_end(line) > text.line_range(line).start;
    let blank = |ch: char| ch == ' ' || ch == '\t';
    let blank_at_break = inserted
        .split('\n')
        .any(|part| part.starts_with(blank) || part.ends_with(blank));
    inserted.contains('\n') && (indented || blank_at_break || vim.vim.visual().is_some())
}

/// コマンドが括弧のテキストオブジェクトを使うか（`.` でくり返した変更と、`.` が Visual の選択を作り直すものも。
/// [`Skip::BracketObjectPastTheLine`]）
fn uses_bracket_object(command: &Command, before: &Before) -> bool {
    let bracket = |command: &Command| {
        object_of(command).is_some_and(|(object, _)| matches!(object.kind, ObjectKind::Bracket(_)))
    };
    let repeated = || {
        before.last_change.as_ref().is_some_and(|last| {
            bracket(&last.command)
                || last
                    .visual
                    .iter()
                    .flat_map(|items| items.iter())
                    .any(|item| matches!(item, Queued::Command(command) if bracket(command)))
        })
    };
    bracket(command) || (command.kind == CommandKind::Repeat && repeated())
}

/// 失敗しても Neovim が保ちたい列を変えるモーションで、変えた先（[`Skip::FailedMotion`]）
#[derive(Debug, Clone, Copy)]
enum OnFailure {
    /// `$` `g_`: 行末
    LineEnd,
    /// `w` `W` `b` `B` `ge` `gE`、行末で打った `Ctrl-O` のあとの `e` `E`、印、検索（`/` `?` `n` `N`）、テキストオブジェクト: カーソルの列
    Cursor,
}

fn column_on_failure(command: &Command) -> Option<OnFailure> {
    if object_of(command).is_some() {
        return Some(OnFailure::Cursor);
    }
    match motion_of(command) {
        Some(Motion::LineEnd | Motion::LastNonBlank) => Some(OnFailure::LineEnd),
        Some(
            Motion::WordForward(_)
            | Motion::WordEnd(_)
            | Motion::WordBackward(_)
            | Motion::WordEndBackward(_)
            | Motion::Mark { .. }
            | Motion::SearchAgain(_),
        ) => Some(OnFailure::Cursor),
        _ => None,
    }
}

/// `j` `k` で保つ列（決めていなければカーソルの列）
fn kept_column(vim: &Harness) -> DisplayColumn {
    vim.vim.kept_column(&VimText::new(vim.buffer.text()))
}

/// 失敗したモーションのあと、zz の保ちたい列が、Neovim の変えた先（[`OnFailure`]）と違うか
fn kept_column_differs(vim: &Harness, on_failure: OnFailure) -> bool {
    match on_failure {
        OnFailure::LineEnd => vim.vim.column != Some(DisplayColumn::End),
        OnFailure::Cursor => {
            let text = VimText::new(vim.buffer.text());
            let line = text.line(vim.vim.cursor);
            let range = text.line_range(line);
            // `Ctrl-O` のあとで行末にいたら、Neovim は最後の文字の列にしてから、行末に入り直す
            let at = if matches!(vim.vim.mode, Mode::Typing(_))
                && !range.is_empty()
                && vim.vim.cursor == range.end
            {
                text.last_char_start(line)
            } else {
                vim.vim.cursor
            };
            let cursor = text.cursor_display_column(at, vim.vim.settings.tab_width);
            kept_column(vim) != DisplayColumn::At(cursor)
        }
    }
}

/// `>` `<`（`.` でくり返すときも）か
fn shifts(vim: &Harness, command: &Command) -> bool {
    let kind = match (command.kind, &vim.vim.memory.last_change) {
        (CommandKind::Repeat, Some(last)) => last.command.kind,
        (kind, _) => kind,
    };
    matches!(
        kind,
        CommandKind::Operate(Operation {
            operator: Operator::Indent | Operator::Outdent,
            ..
        })
    )
}

/// Visual の選択の頭のカーソルが、タブの上にあるか（[`Skip::TabAtVisualHead`]）
fn tab_at_visual_head(vim: &Harness) -> bool {
    let text = VimText::new(vim.buffer.text());
    vim.vim.visual().is_some_and(|visual| {
        vim.vim.cursor < visual.anchor && text.char_at(vim.vim.cursor) == Some('\t')
    })
}

/// `before` を `after` に変えたシフトが、字下げにタブがある行をずらしたか（空白だけの行は、変わらなくても。行の数が
/// 変わっていたら、どの行をずらしたか分からないので、すべての行を見る。[`Skip::ShiftOverTabIndent`]）
fn shifts_tab_indent(before: &str, after: &str) -> bool {
    let same_lines = before.lines().count() == after.lines().count();
    let after = after.lines().map(Some).chain(std::iter::repeat(None));
    before.lines().zip(after).any(|(line, after)| {
        line.trim_start_matches(' ').starts_with('\t')
            && (!same_lines || after != Some(line) || line.trim().is_empty())
    })
}

/// 次のコマンドが、行頭で大文字・小文字のオペレータを動かないモーションで当てる（[`Skip::CaseOperatorAtLineStart`]）
fn case_operator_at_line_start(vim: &Harness, command: &Command) -> bool {
    let CommandKind::Operate(Operation {
        operator,
        target,
        forced,
    }) = command.kind
    else {
        return false;
    };
    let case_operator = matches!(
        operator,
        Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase | Operator::Rot13
    );
    if !case_operator || !matches!(vim.vim.mode, Mode::Normal) {
        return false;
    }
    let text = VimText::new(vim.buffer.text());
    let cursor = vim.vim.cursor;
    let line = text.line(cursor);
    let at_start = text.line_range(line).start == cursor;
    if forced == Some(VisualKind::Char) {
        return at_start || matches!(target, Target::Object(_));
    }
    let count = command.count.map_or(1, Count::get);
    at_start
        && match target {
            Target::Motion(Motion::LineStart | Motion::ScreenRowStart | Motion::Left) => true,
            Target::Motion(Motion::Column) => count <= 1,
            Target::Motion(Motion::FirstNonBlank | Motion::ScreenRowFirstNonBlank) => {
                text.first_non_blank(line) == cursor
            }
            Target::Motion(Motion::LineMiddle) => {
                let tab = vim.vim.settings.tab_width;
                let width = text.display_column(text.line_range(line).end, tab);
                let column = match command.count.map(Count::get) {
                    Some(percent @ 1..=100) => width * percent / 100,
                    _ => width / 2,
                };
                text.display_offset(line, DisplayColumn::At(column), tab) == cursor
            }
            Target::Motion(Motion::Paragraph(Direction::Backward)) => cursor == 0,
            Target::Motion(motion) => search_reach_of(vim, command.count, motion)
                .is_some_and(|reach| reach.to == cursor && reach.kind != Reaching::Lines),
            _ => false,
        }
}

/// `*` `#` が決めたパターン `pattern` が、境目のない（ASCII の語の文字でない文字を含む語の）もので、`text` の中で
/// 前か後ろに語の文字（英数字と `_`）が続く所にも一致するか（[`Skip::StarInsideLongerWord`]）
fn found_inside_a_word(text: &str, pattern: &str) -> bool {
    if pattern.starts_with(r"(?-u:\b)") {
        return false;
    }
    let Ok(regex) = regex::Regex::new(pattern) else {
        return false;
    };
    let word = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    regex.find_iter(text).any(|found| {
        word(text[..found.start()].chars().next_back()) || word(text[found.end()..].chars().next())
    })
}

/// 検索のモーション（`n` `N` `*` `#` `g*` `g#`）が着く所（Normal の行末まで）。ほかのモーションと、見つからない
/// ときは `None`
fn search_reach_of(vim: &Harness, count: Option<Count>, motion: Motion) -> Option<Reach> {
    search_reach_ending(vim, count, motion, CursorEnd::LastChar)
}

/// 検索のモーションが着く所（行末をどこまでにするかは `end`）
fn search_reach_ending(
    vim: &Harness,
    count: Option<Count>,
    motion: Motion,
    end: CursorEnd,
) -> Option<Reach> {
    let text = VimText::new(vim.buffer.text());
    let mut remember = Vec::new();
    match motion {
        Motion::SearchAgain(way) => vim.vim.search_again(way, count, &text, end, &mut remember),
        Motion::SearchWord { direction, word } => {
            vim.vim
                .search_word(direction, word, count, &text, end, &mut remember)
        }
        _ => return None,
    }
    .ok()
}

/// 行末まで伸ばした矩形の Visual で、動く側の端が反対の端より左か同じ列にあるか、反対の端が空の行にあって、
/// `*` `#` を打つ
/// （[`Skip::StarOnBlockToLineEnd`]）
fn star_on_block_to_line_end(vim: &Harness, command: &Command) -> bool {
    let Some(visual) = vim.vim.visual() else {
        return false;
    };
    let text = VimText::new(vim.buffer.text());
    let tab_width = vim.vim.settings.tab_width;
    matches!(command.kind, CommandKind::SearchSelection(_))
        && visual.kind == VisualKind::Block
        && vim.vim.column == Some(DisplayColumn::End)
        && (text.line_range(text.line(visual.anchor)).is_empty()
            || text.display_column(vim.vim.cursor, tab_width)
                <= text.display_column(visual.anchor, tab_width))
}

/// `Ctrl-O` のあとの検索（オペレータのあとも）が、オフセットで最後の行の行末へ出る（[`Skip::SearchPastTheEndInCtrlO`]）
fn search_past_the_end_in_ctrl_o(vim: &Harness, command: &Command) -> bool {
    let text = VimText::new(vim.buffer.text());
    let last = text.line_range(text.last_line());
    vim.vim.paused()
        && !last.is_empty()
        && motion_of(command)
            .and_then(|motion| search_reach_ending(vim, command.count, motion, CursorEnd::Newline))
            .is_some_and(|reach| reach.to == last.end && reach.kind != Reaching::Lines)
}

/// 次のコマンドが、最後の行で 3 行以上をつなごうとする `J` `gJ`（[`Skip::JoinFromLastLine`]）
fn joins_from_the_last_line(vim: &Harness, command: &Command) -> bool {
    let text = VimText::new(vim.buffer.text());
    matches!(command.kind, CommandKind::Join(_))
        && matches!(vim.vim.mode, Mode::Normal)
        && command.count.is_some_and(|count| count.get() >= 3)
        && text.line(vim.vim.cursor) == text.last_line()
}

/// コマンドが選ぶテキストオブジェクトと回数（オペレータのあとか Visual）
fn object_of(command: &Command) -> Option<(TextObject, usize)> {
    let count = command.count.map_or(1, Count::get);
    match command.kind {
        CommandKind::Operate(Operation {
            target: Target::Object(object),
            ..
        })
        | CommandKind::SelectObject(object) => Some((object, count)),
        _ => None,
    }
}

/// 次のコマンドが選ぶテキストオブジェクトと回数・選ぶ所（カーソル）。Visual なら選択が 1 文字のときだけ（広げる
/// ときは選び方が違う）
fn object_at_cursor(vim: &Harness, command: &Command) -> Option<(TextObject, usize, usize)> {
    let (object, count) = object_of(command)?;
    let cursor = vim.vim.cursor;
    match vim.vim.mode {
        Mode::Visual(visual) if visual.anchor != cursor => None,
        _ => Some((object, count, cursor)),
    }
}

/// 当てたコマンドが、1 文字より広い選択を Neovim と違えてよい形で広げた（[`Skip::WidenedObjectDetails`]）
fn widens_in_detail(vim: &Harness, command: &Command, before: &Before) -> bool {
    let (CommandKind::SelectObject(object), Mode::Visual(visual)) = (command.kind, &before.mode)
    else {
        return false;
    };
    if visual.anchor == before.cursor {
        return false;
    }
    let text = VimText::new(vim.buffer.text());
    let lower = visual.anchor.min(before.cursor);
    let upper = visual.anchor.max(before.cursor);
    let failed = vim.last == Taken::Failed;
    let range = text.line_range(text.line(vim.vim.cursor));
    match object.kind {
        ObjectKind::Word(_) => {
            failed || text.next(vim.vim.cursor) >= range.end || vim.vim.cursor == range.start
        }
        ObjectKind::Bracket(pair) => failed || text.char_at(lower) == Some(pair.chars().0),
        ObjectKind::Tag => failed,
        ObjectKind::Quote(_) => {
            text.char_at(upper).is_some_and(|ch| ch.len_utf8() > 1)
                || text.substring(range.clone()).contains('\\')
                || lower == range.start
        }
        ObjectKind::Paragraph | ObjectKind::Line => false,
    }
}

/// 次のコマンドが、行の終わりを越えそうな単語のテキストオブジェクト（[`Skip::WordObjectPastTheLine`]）: カーソル
/// から行末まで空白だけの `aw` `aW` か、回数分を続けると行末に届く（届かずに見つからないのも）
fn word_object_past_the_line(vim: &Harness, command: &Command) -> bool {
    let Some((object, count, cursor)) = object_at_cursor(vim, command) else {
        return false;
    };
    let ObjectKind::Word(kind) = object.kind else {
        return false;
    };
    let text = VimText::new(vim.buffer.text());
    let line_end = text.line_range(text.line(cursor)).end;
    let blank_to_the_end = text
        .substring(cursor.min(line_end)..line_end)
        .trim_matches([' ', '\t'])
        .is_empty();
    if object.scope == Scope::Around && blank_to_the_end {
        return true;
    }
    let Some(mut range) = text.word_object(cursor, object.scope, kind) else {
        return true;
    };
    // 後ろに空白のない行の最後の単語の `aw`: Neovim は次の行の頭まで選ぶ（文字単位なら、消す範囲は同じになる）
    if object.scope == Scope::Around
        && range.end == line_end
        && text.line(cursor) < text.last_line()
    {
        return true;
    }
    if count < 2 {
        return false;
    }
    for _ in 1..count {
        if range.end >= text.line_range(text.line(range.start)).end {
            return true;
        }
        let Some(next) = text.word_object(range.end, object.scope, kind) else {
            return true;
        };
        range.end = next.end;
    }
    false
}

/// 次のコマンドが、行末まで（`$`）の矩形か、オペレータのあとの `Ctrl-V` でテキストを取るかもしれない
/// （[`Skip::BlockToLineEndPut`]）
fn takes_block_to_line_end(vim: &Harness, command: &Command) -> bool {
    match (vim.vim.visual(), command.kind) {
        // 矩形の `D` は、左端から行末まで
        (
            Some(visual),
            CommandKind::Operate(Operation {
                target: Target::SelectedLines(BlockReach::ToLineEnd),
                ..
            }),
        ) => visual.kind == VisualKind::Block,
        (Some(visual), CommandKind::Operate(_) | CommandKind::Put(_)) => {
            visual.kind == VisualKind::Block && vim.vim.column == Some(DisplayColumn::End)
        }
        (
            _,
            CommandKind::Operate(Operation {
                forced: Some(VisualKind::Block),
                ..
            }),
        ) => true,
        _ => false,
    }
}

/// 次のコマンドが、どの行も右端に届かない矩形の選択から取る（[`Skip::BlockWiderThanItsRows`]）
fn block_wider_than_its_rows(vim: &Harness, command: &Command) -> bool {
    let Some(visual) = vim.vim.visual() else {
        return false;
    };
    if visual.kind != VisualKind::Block
        || !matches!(command.kind, CommandKind::Operate(_) | CommandKind::Put(_))
    {
        return false;
    }
    let text = VimText::new(vim.buffer.text());
    let tab_width = vim.vim.settings.tab_width;
    let block = vim.vim.block(&text, visual.anchor, vim.vim.cursor);
    let (left, right) = corner_columns(&text, visual.anchor, vim.vim.cursor, tab_width);
    let widest = block
        .ranges(&text, tab_width)
        .iter()
        .map(|range| {
            text.display_column(range.end, tab_width) - text.display_column(range.start, tab_width)
        })
        .max()
        .unwrap_or(0);
    widest < right + 1 - left
}

/// 次のコマンドが、左端に届かない行がある矩形の選択をレジスタに取る（[`Skip::BlockTakenOverShortLines`]）
fn block_taken_over_short_lines(vim: &Harness, command: &Command) -> bool {
    let Some(visual) = vim.vim.visual() else {
        return false;
    };
    let takes = match command.kind {
        CommandKind::Operate(Operation { operator, .. }) => {
            matches!(
                operator,
                Operator::Yank | Operator::Delete | Operator::Change
            )
        }
        // Visual の `P` は、置き換えた選択をレジスタに入れない
        CommandKind::Put(put) => put.side == PutSide::After || put.cursor == PutCursor::PastText,
        _ => false,
    };
    if visual.kind != VisualKind::Block || !takes {
        return false;
    }
    let text = VimText::new(vim.buffer.text());
    let tab_width = vim.vim.settings.tab_width;
    let block = vim.vim.block(&text, visual.anchor, vim.vim.cursor);
    block
        .lines
        .clone()
        .any(|line| text.display_column(text.line_range(line).end, tab_width) < block.left)
}

/// 次のコマンドが、テキストの最後の空の行の `iw` `iW`（[`Skip::InnerWordOnEmptyLastLine`]）
fn inner_word_on_empty_last_line(vim: &Harness, command: &Command) -> bool {
    let Some((object, _, cursor)) = object_at_cursor(vim, command) else {
        return false;
    };
    let text = VimText::new(vim.buffer.text());
    let line = text.line(cursor);
    matches!(object.kind, ObjectKind::Word(_))
        && object.scope == Scope::Inner
        && line > 0
        && line == text.last_line()
        && text.line_range(line).is_empty()
}

/// 次のコマンドが、2 つの文字列の間の引用符のテキストオブジェクト（[`Skip::QuoteBetweenStrings`]）: カーソルが
/// 引用符の上になく、その前に（行頭から数えて。`\` のあとの引用符は数えない）偶数個の引用符があり、後ろにも
/// 引用符がある
fn quote_between_strings(vim: &Harness, command: &Command) -> bool {
    let Some((object, _, cursor)) = object_at_cursor(vim, command) else {
        return false;
    };
    let ObjectKind::Quote(quote) = object.kind else {
        return false;
    };
    let quote = quote.char();
    let text = VimText::new(vim.buffer.text());
    let line = text.line_range(text.line(cursor));
    let column = cursor - line.start;
    let (mut before, mut after) = (0_usize, 0_usize);
    let mut escaped = false;
    for (index, ch) in text.substring(line).char_indices() {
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

/// 次のコマンドを、全角の文字かタブがある行にかかる矩形で当てる（[`Skip::BlockOverWideCharacters`]）: 矩形の Visual なら
/// 選択の行、オペレータのあとの `Ctrl-V` ならどこまで届くか分からないのでテキスト全体を見る
fn block_over_wide_characters(vim: &Harness, command: &Command) -> bool {
    let text = VimText::new(vim.buffer.text());
    let wide = |first: usize, last: usize| wide_or_tab(vim, first, last);
    match (vim.vim.visual(), command.kind) {
        (Some(visual), _) if visual.kind == VisualKind::Block => {
            block_touches_wide(vim, visual.anchor)
        }
        (
            None,
            CommandKind::Operate(Operation {
                forced: Some(VisualKind::Block),
                ..
            }),
        ) => wide(0, text.last_line()),
        (None, CommandKind::Put(_)) => block_put_inside_wide(vim, command),
        _ => false,
    }
}

/// 角 `anchor` とカーソルの矩形の列に、全角の文字かタブがかかる（[`Skip::BlockOverWideCharacters`]）
fn block_touches_wide(vim: &Harness, anchor: usize) -> bool {
    let text = VimText::new(vim.buffer.text());
    let tab_width = vim.vim.settings.tab_width;
    let (left, right) = corner_columns(&text, anchor, vim.vim.cursor, tab_width);
    let to_line_end = vim.vim.column == Some(DisplayColumn::End);
    let (first, last) = (text.line(anchor), text.line(vim.vim.cursor));
    (first.min(last)..=first.max(last))
        .flat_map(|line| wide_columns(vim, line))
        .any(|(start, end)| end > left && (to_line_end || start <= right))
}

/// 矩形のレジスタを貼る列（カーソルの文字の前か後ろ）が、貼る行のどれかで、全角の文字かタブの途中に当たる
/// （[`Skip::BlockOverWideCharacters`]）
fn block_put_inside_wide(vim: &Harness, command: &Command) -> bool {
    let name = command.register.map_or('"', RegisterName::key);
    let Some(register) = vim.vim.register(name) else {
        return false;
    };
    if register.kind != RegisterKind::Blockwise {
        return false;
    }
    let text = VimText::new(vim.buffer.text());
    let tab_width = vim.vim.settings.tab_width;
    let cursor = vim.vim.cursor;
    let edges = [cursor, text.next(cursor)].map(|at| text.display_column(at, tab_width));
    let first = text.line(cursor);
    let last = (first + register.text.matches('\n').count()).min(text.last_line());
    (first..=last)
        .flat_map(|line| wide_columns(vim, line))
        .any(|(start, end)| edges.iter().any(|&edge| start < edge && edge < end))
}

/// 行 `line` の全角の文字とタブのそれぞれが占める、始めの列と終わりの次の列
fn wide_columns(vim: &Harness, line: usize) -> Vec<(usize, usize)> {
    let text = VimText::new(vim.buffer.text());
    let column = |at: usize| text.display_column(at, vim.vim.settings.tab_width);
    let range = text.line_range(line);
    text.substring(range.clone())
        .char_indices()
        .filter(|&(_, ch)| is_wide_or_tab(ch))
        .map(|(at, ch)| {
            let at = range.start + at;
            (column(at), column(at + ch.len_utf8()))
        })
        .collect()
}

/// 全角の文字かタブ
fn is_wide_or_tab(ch: char) -> bool {
    ch == '\t' || unicode_width::UnicodeWidthChar::width(ch) == Some(2)
}

/// 行 `first` から `last` までに、全角の文字かタブがある（[`Skip::BlockOverWideCharacters`]
/// [`Skip::SizedVisualDotOverWideCharacters`]）
fn wide_or_tab(vim: &Harness, first: usize, last: usize) -> bool {
    let text = VimText::new(vim.buffer.text());
    text.substring(text.line_range(first).start..text.line_range(last).end)
        .chars()
        .any(is_wide_or_tab)
}

/// 変更 `last` の選択を、行単位の Visual から作り直すか
fn reselects_lines(last: &LastChange) -> bool {
    let first = last.visual.as_deref().and_then(<[_]>::first);
    matches!(
        first,
        Some(Queued::Command(command)) if command.kind == CommandKind::Visual(VisualKind::Line)
    )
}

/// 選択を作り直すコマンドの、最後の Visual の種類と、下へ動く行数と、右へ動く文字数
/// （[`Skip::SizedVisualDotOverWideCharacters`] [`Skip::SizedBlockDotOverShortLines`]）
fn sized_selection(items: &[Queued]) -> (VisualKind, usize, usize) {
    let mut kind = VisualKind::Char;
    let (mut down, mut right) = (0, 0);
    for item in items {
        let Queued::Command(command) = item else {
            continue;
        };
        let count = command.count.map_or(1, Count::get);
        match command.kind {
            CommandKind::Visual(visual) => kind = visual,
            CommandKind::Move(Motion::Down) => down += count,
            CommandKind::Move(Motion::Right) => right += count,
            _ => {}
        }
    }
    (kind, down, right)
}

/// Neovim と違えば（違ってよいと決めた操作をしたなら比べない）、両方の結果
fn differs(case: &Case, dir: &Path) -> Option<(Outcome, Option<Outcome>)> {
    compare(case, run_nvim(case, dir)?).ok().flatten()
}

/// zz を動かして Neovim の結果 `expected` と比べる。違えば両方の結果。違ったのが、違ってよいと決めた操作をした
/// 例なら、その見分け（`Err`）
fn compare(case: &Case, expected: Outcome) -> Result<Option<(Outcome, Option<Outcome>)>, Skip> {
    let Some(run) = run_zz(case) else {
        return Ok(Some((expected, None)));
    };
    if run.outcome.matches(&expected, case.eol, run.rewound) {
        return Ok(None);
    }
    match run.skip {
        Some(skip) => Err(skip),
        None => Ok(Some((expected, Some(run.outcome)))),
    }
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
    out.retain(|case| !case.ends_with_an_open_empty_line());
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
    let zz = run_zz(&case).map_or_else(
        || "（落ちた）".to_string(),
        |run| {
            let skip = run.skip.map(|skip| format!(" 比べない: {skip:?}"));
            format!("{:?}{}", run.outcome.marked(), skip.unwrap_or_default())
        },
    );
    println!(
        "keys {keys:?}\n  before {:?}\n  nvim   {vim:?}\n  zz     {zz}",
        case.marked()
    );
}

fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[test]
fn nvim_versions_are_read_as_major_and_minor() {
    assert_eq!(major_minor("0.13.0"), Some((0, 13)));
    assert_eq!(major_minor("0.14.0-dev-12+gabc"), Some((0, 14)));
    assert_eq!(major_minor("1.0.0"), Some((1, 0)));
    assert_eq!(major_minor("x.y"), None);
    assert!(major_minor("0.12.6").is_some_and(|version| version < OLDEST_NVIM));
}

#[test]
fn keys_are_split_like_the_harness_reads_them() {
    assert_eq!(
        key_tokens("<C-v>j<<Esc>] "),
        ["<C-v>", "j", "<", "<Esc>", "]", " "]
    );
    assert_eq!(vim_string("\"ad<CR>"), "\\\"ad\\<CR>");
}

/// [`every_skip_has_a_case`] の表: 見分けと、それに当たる例（テキストとキー）
const SKIP_CASES: &[(Skip, &str, &str)] = &[
    (Skip::FailedMotion, "|a\nbcd\n", "$bj"),
    (
        Skip::ScreenLineStartInPlace,
        "    |abc\nabcdefgh\n",
        "lhg^j",
    ),
    (Skip::CaseOperatorAtLineStart, "|abc\n", "gu0"),
    (Skip::JoinFromLastLine, "a\n|b\n", "3J"),
    (Skip::JumpAfterMovedLines, "a\n|b\n", "ggdd''"),
    (Skip::EmptyUndoStep, "|a\n", "x<<u"),
    (Skip::WordObjectPastTheLine, "|  \nfoo\n", "daw"),
    (Skip::InnerWordOnEmptyLastLine, "ab\n|\n", "diw"),
    (Skip::BracketObjectPastTheLine, "|x\n(a)\n", "di("),
    (Skip::WidenedObjectDetails, "a|b\ncd\n", "viwiwd"),
    (Skip::QuoteBetweenStrings, "\"a\" |b \"c\"\n", "di\""),
    (Skip::BlockOverWideCharacters, "|ab\nテスト\n", "<C-v>jd"),
    (Skip::EmptyText, "|\n", "Vp"),
    (Skip::OpenLastLineEmptied, "a\n|b", "x"),
    (Skip::DotRegisterPutBeforeInsert, "|ab\n", "\".gp"),
    (Skip::DotRegisterWithNewline, "  |ab\n", "A<CR>x<Esc>\".p"),
    (
        Skip::NumberPastTheSelectionAfterDollar,
        "{d}\n  0|x1f\n",
        "vgg$<C-a>",
    ),
    (Skip::BlockToLineEndPut, "|ab\nc\nde\n", "<C-v>jj$yp"),
    (Skip::BlockWiderThanItsRows, "|\nab\n", "<C-v>yjP"),
    (Skip::BlockTakenOverShortLines, "a|b\n\ncd\n", "<C-v>jjyP"),
    (Skip::TypingKeyOutsideTyping, "|ab\n", "<BS>"),
    (Skip::ArrowThenDot, "|ab\n", "ix<Left>y<Esc>."),
    (Skip::RegisterThenDot, "|ab\n", "i<C-r>\"<Esc>lyl."),
    (Skip::WholeLinesFromVisualThenDot, "|ab\ncd\n", "vlX."),
    (Skip::LinewiseRegister, "|ab\n", "\"ayyo<C-r>a<Esc>"),
    (Skip::CountedVisualDot, "|abcdefghijkl\n", "vlx3."),
    (Skip::EmptyChangeOnEmptyLine, "ab\n|\n", "kyljC<C-r>\"<Esc>"),
    (Skip::ColumnInCountedInsert, " \n|\n", "2i  <Up>x<Esc>"),
    (
        Skip::CopiedCharacterRetyped,
        "abc\n|\nxyz\nqrs\n",
        "i<C-y><Esc>jj.",
    ),
    (Skip::FailedChangeThenDot, "|\n", "1] 2<C-a>3."),
    (Skip::ReplaceRetypedAfterCtrlO, "|xxx\n", "R<C-o>lab<Esc>0."),
    (Skip::ReplaceEraseRepeated, "|abcd\n", "Rxy<C-u>z<Esc>."),
    (Skip::ReplaceEraseAtLineStart, "ab|cd\n", "R<CR><C-u>x<Esc>"),
    (Skip::BlockTypingKey, "a|bcd\nabcd\n", "<C-v>jIx<CR>y<Esc>"),
    (
        Skip::BlockTypingMove,
        "a|bcd\nabcd\n",
        "<C-v>jIx<Right>y<Esc>",
    ),
    (
        Skip::BlockTypingErasePastStart,
        "a|bcd\nabcd\n",
        "<C-v>jI<BS>y<Esc>",
    ),
    (Skip::DotInCtrlO, "|abc def\n", "xiy<C-o>.z<Esc>"),
    (
        Skip::FailedMacroInCtrlO,
        "a|bc\n",
        "qq/<CR>qaxy<C-o>@q<C-w><Esc>",
    ),
    (Skip::ColumnAfterOperatorInCtrlO, "a|bc\n", "a<C-o>x<Esc>"),
    (Skip::BlankPastedAfterAutoIndent, "|ab \n", "d$o<C-r>-<Esc>"),
    (Skip::EditingKeyInDotRegister, "a|b\n", "ix<C-w>y<Esc>\".p"),
    (Skip::StarOnBlockToLineEnd, "|abc\n\nx\n", "<C-v>j$*"),
    (Skip::BackwardsExRange, "|ab\n", ":2,$s/a/b/<CR>x"),
    (
        Skip::ColumnAfterLastLinesDeleted,
        "abc|d\n\nabcd\n",
        "j:$d<CR>k",
    ),
    (Skip::ShiftCommandColumn, "  a|bc\n", ":<<CR>"),
    (Skip::ShiftOverTabIndent, "\ta|bc\n", ">>"),
    (Skip::TabAtVisualHead, "\ta|bc\nabcdefgh\n", "v0<Esc>j"),
    (
        Skip::SelectionMarkAfterLastLinesDeleted,
        "ab\ncd|e\n",
        "v<Esc>ddgg`<",
    ),
    (
        Skip::ContextAfterOperatorInPlace,
        "foo\n | b (c)\n",
        "m'd%k''",
    ),
    (
        Skip::NormalRangeFollowsLines,
        "|a\nb\nc\n",
        ":1,2norm dd<CR>",
    ),
    (Skip::EmptyMatchSearch, "|a\nb\n", ":s/^/x/<CR>n"),
    (Skip::OperatorThenLineStartInsert, "  a|b\n", "dgI"),
    (
        Skip::DotRegisterAfterPutInCtrlO,
        "ab|cd efg\n",
        "i1<C-o>\".P<C-o>l<Esc>\".P",
    ),
    (Skip::OperatorThenExCommand, "|a\nb\n", "d:1,2s/a/x/<CR>"),
    (
        Skip::SubstituteWithoutPattern,
        "|ab\n",
        ":s//X/<CR>:g/b/norm l<CR>&",
    ),
    (Skip::StarInsideLongerWord, "foo |ｏ\n  ｆｏｏ\n", "#"),
    (Skip::JoinedExAddresses, "|a\nb\nc\n", ":2$d<CR>"),
    (Skip::CommandLineWindow, "|a\n", "dqq:s<CR>"),
    (Skip::MarkAfterCharwiseJoin, "x1\n |  \n", "gix<Esc>dg#gi"),
    (Skip::MarkAfterEnterAtLineStart, "|a\n", "maI<CR><Esc>'a"),
    (Skip::VisualReplaceWithNewline, "|ab\n", "vr<CR>"),
    (Skip::LineUndo, "a|bc\n", "xU"),
    (
        Skip::LinesPutOverEmptyBlock,
        "\nf|oo\n",
        "VCx<C-w><Esc><C-v>gP",
    ),
    (
        Skip::LineEndAfterOperatorInCtrlO,
        "  |Ra b\n",
        "o<C-o>d/b<CR>x<Esc>",
    ),
    (Skip::StarPatternRegister, "|foo\n", "*\"/P"),
    (Skip::GInsertInVisual, "xa|bcdef\n", "<C-v>lgIx<Esc>"),
    (
        Skip::CountedEraseAfterMovedStart,
        "  |-\n",
        "2a<C-t>a<C-u><Esc>",
    ),
    (
        Skip::UndoAfterMacroLeftTyping,
        "|x\n",
        "qqia<C-o>j<Esc>q@qb<C-o>u",
    ),
    (
        Skip::EscapeOnCommandLineInMacro,
        "|abc\nxyz\n",
        "qq/y<Esc>q@q",
    ),
    (
        Skip::SearchPastTheEndInCtrlO,
        "a|b\n",
        "i<C-o>/a/e+5<CR>X<Esc>",
    ),
    (Skip::SizedLinesDotAfterDollar, "|x1\n\n  \n", "V<Esc>gvd$."),
    (
        Skip::LineStartInCtrlOAtLastCharacter,
        "|a\n",
        "A<C-o>0-<Esc>",
    ),
    (Skip::TypedRegister, "|ab\ncd\n", "vjyo<C-r>\"<Esc>"),
    (Skip::KeysAfterUndo, "a|b\n", "ix<C-o>uy<Esc>"),
    (Skip::ShiftAfterTypedZero, "|ab\n", "I  0<C-d><Esc>"),
    (Skip::EraseAfterMovedStart, "|abc!\n", "ix<End>-<C-w><Esc>"),
    (
        Skip::ChangeInCtrlOInMacro,
        "|ab cd\n",
        "qqix<C-o>cwy<Esc>q0@q",
    ),
    (
        Skip::PasteAfterArrowErased,
        ",| -7",
        "cW<Right><C-r>-  <C-u><Esc>",
    ),
    (Skip::VisualPutOfEmptyRegister, "a|bc\n", "v\"ap"),
    (
        Skip::SizedVisualDotPastTheEnd,
        "ab\ncd\n|ef\n",
        "Vk<Esc>gvd.",
    ),
    (
        Skip::SizedVisualDotOverWideCharacters,
        "|日本\nabcd\n",
        "vl<Esc>gvdj0.",
    ),
    (
        Skip::SizedBlockDotOverShortLines,
        "|ab\nc\n\n",
        "<C-v>lj<Esc>gvdj.",
    ),
    (
        Skip::MappingAfterFailedCharCommand,
        "   | \n",
        "qqlFoq0@q] ",
    ),
    (Skip::FailedMotionInVisualThenDot, "xyz abc|d\n", "vEUu."),
    (Skip::UndoAfterCut, "|x\n", "ifoo<C-w>bar<Esc>u"),
    (Skip::VisualLinePlayAcrossModes, "|a\nb\n", "qqvlqVj@q"),
    (Skip::VisualInsertOutsideBlock, "|ab\n", "vlAx<Esc>"),
    (Skip::KeyNotTakenInTyping, "|ab\n", "ix<C-a><Esc>"),
    (
        Skip::SmallDeleteRegisterWithNewline,
        "a\nb|c\n",
        "\"-d{O<C-r>-<Esc>",
    ),
    (
        Skip::CountedBlockInsertAfterFind,
        "|xoy\n",
        "<C-v>fo3A0<Esc>",
    ),
];

/// 比べない見分けのどれにも、それに当たる例がある（Neovim は要らない）
#[test]
fn every_skip_has_a_case() {
    let cases = SKIP_CASES;
    assert_eq!(
        cases.len(),
        Skip::ALL.len(),
        "変種が増えたら、この表にも足す"
    );
    for &(skip, marked, keys) in cases {
        let case = Case::from_marked(marked, keys);
        let found = run_zz(&case).and_then(|run| run.skip);
        assert_eq!(found, Some(skip), "{marked:?} {keys:?}");
    }
}

/// zz で `marked` に `keys` を打ったとき、比べないと決める見分け
fn skip_of(marked: &str, keys: &str) -> Option<Skip> {
    run_zz(&Case::from_marked(marked, keys)).and_then(|run| run.skip)
}

/// 見つからない検索は、失敗したモーション（Neovim は要らない）
#[test]
fn a_failed_search_is_a_failed_motion() {
    assert_eq!(
        skip_of("|abc\nabcdef\n", "$/zzz<CR>j"),
        Some(Skip::FailedMotion)
    );
}

/// 最後の 1 行だけの段落の `Vip` は、行の頭へ動いて失敗する。動かなければ比べる（Neovim は要らない）
#[test]
fn a_failed_object_that_moves_is_kept_for_dot() {
    assert_eq!(
        skip_of("a|b\n", "Vip~."),
        Some(Skip::FailedMotionInVisualThenDot)
    );
    assert_eq!(skip_of("|ab\n", "Vip~."), None);
}

/// `.` が `vi(` の選択を作り直すときも、括弧の組を探す（Neovim は要らない）
#[test]
fn a_dot_reselecting_a_bracket_object_past_the_line() {
    assert_eq!(
        skip_of("a\n|x (b)\n", "vi(~k."),
        Some(Skip::BracketObjectPastTheLine)
    );
}

/// 矩形を貼るもので置き換えても、左端に届かない行がレジスタに入る（Neovim は要らない）
#[test]
fn a_block_replaced_by_a_put_is_taken_over_short_lines() {
    let skip = Some(Skip::BlockTakenOverShortLines);
    assert_eq!(skip_of("abc\n\nx|b\n", "<C-v>kkgPgP"), skip);
    assert_eq!(skip_of("abc\n\nx|b\n", "<C-v>kkPP"), None);
}

/// 行末で打った `Ctrl-O` のあとの `w` も、失敗したモーション（Neovim は要らない）
#[test]
fn a_failed_word_motion_at_the_line_end_in_ctrl_o() {
    assert_eq!(
        skip_of("ab|cd\n{d\n", "jA<C-o>w<Up>x<Esc>"),
        Some(Skip::FailedMotion)
    );
}

/// 矩形がタブにかからなければ、同じ行の後ろにタブがあっても比べる（Neovim は要らない）
#[test]
fn a_block_beside_a_tab_is_compared() {
    assert_eq!(skip_of("a|b\tc\nabc\td\n", "<C-v>jd"), None);
    assert_eq!(
        skip_of("a|b\tc\nabc\td\n", "<C-v>jld"),
        Some(Skip::BlockOverWideCharacters)
    );
}

/// 矩形のレジスタを、下の行のタブの途中の列に貼る（Neovim は要らない）
#[test]
fn a_block_put_inside_a_tab() {
    assert_eq!(
        skip_of("ab|cd\nabcd\nx\ty\n", "<C-v>jyj0lp"),
        Some(Skip::BlockOverWideCharacters)
    );
}

/// タブで字下げした行をずらさなければ、`>` を比べる（Neovim は要らない）
#[test]
fn a_shift_beside_a_tab_indented_line_is_compared() {
    assert_eq!(skip_of("|ab\n\tcd\n", ">>"), None);
}

/// 選択の頭のタブに乗ってから Visual の中で動くなら比べ、抜けてからほかの行へ動いたら比べない（Neovim は要らない）
#[test]
fn a_tab_at_the_visual_head_matters_only_after_leaving_visual() {
    assert_eq!(skip_of("a\t|bc\nabcdefgh\n", "vhjd"), None);
    assert_eq!(
        skip_of("a\t|bc\nabcdefgh\n", "vh<Esc>j"),
        Some(Skip::TabAtVisualHead)
    );
}

/// 行が残った端の印は比べ、行を消した端の印は比べない（Neovim は要らない）
#[test]
fn a_selection_mark_matters_only_when_its_line_is_left() {
    let text = "ab\n|cd\nef\ngh\n";
    assert_eq!(skip_of(text, "vj<Esc>dGgg`<"), None);
    assert_eq!(
        skip_of(text, "vj<Esc>dGgg`>"),
        Some(Skip::SelectionMarkAfterLastLinesDeleted)
    );
}

/// 空の行から行末まで伸ばした矩形の `*` `#` も比べない（Neovim は要らない）
#[test]
fn a_star_on_a_block_from_an_empty_line_to_the_line_end() {
    assert_eq!(
        skip_of("|\nbar x.]\n\"q\n", "<C-v>3g$3#"),
        Some(Skip::StarOnBlockToLineEnd)
    );
}

/// 字下げのない行に貼る、改行の隣に空白がない `".` は比べる（Neovim は要らない）
#[test]
fn a_dot_register_with_a_plain_newline_is_compared() {
    assert_eq!(skip_of("|ab\n", "ix<CR>y<Esc>\".p"), None);
}

/// 見つからない `n` も、失敗したモーション（Neovim は要らない）
#[test]
fn a_failed_n_is_a_failed_motion() {
    assert_eq!(
        skip_of("|abc\nabcdef\n", "/zzz<CR>$nj"),
        Some(Skip::FailedMotion)
    );
}

/// 行頭で、一巡りしてカーソルの所に着く検索に大文字・小文字のオペレータを当てる（Neovim は要らない）
#[test]
fn a_case_operator_to_a_search_that_comes_back_is_at_line_start() {
    assert_eq!(
        skip_of("abc\n|foo bar\n", "g~/foo<CR>"),
        Some(Skip::CaseOperatorAtLineStart)
    );
}

/// 一巡りしてカーソルの所に着く `g#` も（Neovim は要らない）
#[test]
fn a_case_operator_to_a_star_that_comes_back_is_at_line_start() {
    assert_eq!(
        skip_of("\n|0x1f\n", "g~g#"),
        Some(Skip::CaseOperatorAtLineStart)
    );
}

/// 行頭でも、ほかの所に着く検索は比べる（Neovim は要らない）
#[test]
fn a_case_operator_to_a_search_elsewhere_is_compared() {
    assert_eq!(skip_of("abc\n|foo foo\n", "g~/foo<CR>"), None);
}

/// 行単位の Visual で貼ったあとの `''` は、行の数が変わらなくても動いた印（Neovim は消した行の印を消す。Neovim は
/// 要らない）
#[test]
fn a_linewise_visual_put_moves_the_marks() {
    assert_eq!(
        skip_of("(b| c)\n\n009", "VgP2gg``"),
        Some(Skip::JumpAfterMovedLines)
    );
}

/// 回数付きの `.` で覚え直した変更も、貼ったレジスタを書き換えてからの `.` は比べない（Neovim は要らない）
#[test]
fn a_counted_dot_keeps_the_pasted_registers() {
    assert_eq!(
        skip_of("(b |c)\n", "O<C-r>\"0<Esc>2.v0Tay."),
        Some(Skip::RegisterThenDot)
    );
}

/// Visual で失敗した検索は、選び直すキーに残る失敗（Neovim は要らない）
#[test]
fn a_failed_search_in_visual_is_kept_for_dot() {
    assert_eq!(
        skip_of("    ｆｏ|ｏ\n", "Vilng<C-a>."),
        Some(Skip::FailedMotionInVisualThenDot)
    );
}

/// 行単位の Visual を `iW` で文字単位に変えてから当てた `X` の `.` も比べない（Neovim は要らない）
#[test]
fn whole_lines_from_a_visual_made_characterwise_by_an_object() {
    assert_eq!(
        skip_of("|ab cd\nef gh\nxy\n", "ViwX."),
        Some(Skip::WholeLinesFromVisualThenDot)
    );
}

/// 行単位の Visual の `X` の `.` は比べる（Neovim は要らない）
#[test]
fn whole_lines_from_a_linewise_visual_are_compared() {
    assert_eq!(skip_of("|ab cd\nef gh\nxy\n", "VX."), None);
}

/// 打つモードの最後の行の行末で何も消さない `Del` のあとの `u` は比べない（Neovim は要らない）
#[test]
fn an_empty_delete_in_typing_makes_an_undo_step() {
    assert_eq!(
        skip_of("|abc\n", "xA<Del><Esc>u"),
        Some(Skip::EmptyUndoStep)
    );
}

/// Visual から開いた `:'<,'>` の後ろに打った範囲も、後ろ向きなら比べない（Neovim は入れ替えてよいかを聞く）
#[test]
fn a_range_typed_after_the_selection_marks_can_be_backwards() {
    assert_eq!(
        skip_of("|ab\ncd\n", "v:2,1d<CR>x"),
        Some(Skip::BackwardsExRange)
    );
}

#[test]
fn a_selection_mark_with_a_number_can_make_a_backwards_range() {
    assert_eq!(
        skip_of("|ab\ncd\n", "v:2,$d<CR>x"),
        Some(Skip::BackwardsExRange)
    );
}

/// 同じ文字列に置き換えた `:s` と `&` のあとの `u` は比べない（Neovim は要らない）
#[test]
fn a_substitute_that_changes_nothing_makes_an_undo_step() {
    assert_eq!(skip_of("|ab\n", ":s/a/a/<CR>u"), Some(Skip::EmptyUndoStep));
}

#[test]
fn an_ampersand_that_changes_nothing_makes_an_undo_step() {
    assert_eq!(
        skip_of("|ab\n", ":s/b/x/<CR>:s/a/a/<CR>uu&u"),
        Some(Skip::EmptyUndoStep)
    );
}

/// Replace モードで矢印のすぐあとに打って何も消さない BS のあとの `u` は比べない（Neovim は段を作る）
#[test]
fn a_backspace_after_an_arrow_in_replace_makes_an_undo_step() {
    assert_eq!(
        skip_of("|\n", "pR<Right><BS><Esc>u"),
        Some(Skip::EmptyUndoStep)
    );
}

/// Replace モードで入力の始まりより前に戻るだけの BS のあとの `u` も比べない（Neovim は段を作る）
#[test]
fn a_backspace_before_the_start_in_replace_makes_an_undo_step() {
    assert_eq!(
        skip_of("   | \n", "3R<BS><Esc>2u"),
        Some(Skip::EmptyUndoStep)
    );
}

/// 見つからずに失敗した `:s` のあとの `u` は比べる（Neovim は要らない）
#[test]
fn a_substitute_that_finds_nothing_makes_no_undo_step() {
    assert_eq!(skip_of("|ab\nc\n", "dd:s/x/y/<CR>u"), None);
}

/// 空のテキストでの `:t.` は比べない（Neovim は要らない）
#[test]
fn a_copy_into_an_empty_text() {
    assert_eq!(skip_of("|", ":t.<CR>"), Some(Skip::EmptyText));
}

/// 空のテキストで、何も変えない `:s` を `:v` の中で当てても比べない（Neovim は改行で終わる行にする）
#[test]
fn a_global_substitute_on_an_empty_text() {
    assert_eq!(
        skip_of("|a\n", "dd:v/[()]/s/^//gI<CR>"),
        Some(Skip::EmptyText)
    );
}

/// 空の行に一致しない `:s` は比べる
#[test]
fn a_substitute_without_a_match_on_an_empty_text() {
    assert_eq!(skip_of("|a\n", "dd:s/a/b/<CR>"), None);
}

/// 空の行を含む範囲の `:norm x` のあとの `u` は比べない（Neovim は要らない）
#[test]
fn a_normal_x_over_an_empty_line_makes_an_undo_step() {
    assert_eq!(
        skip_of("'s'\n|\n", ":%norm x<CR>u"),
        Some(Skip::EmptyUndoStep)
    );
}

/// 1 行だけの `:sort` は Neovim も段を作らないので、あとの `u` は比べる（Neovim は要らない）
#[test]
fn a_sort_of_one_line_makes_no_undo_step() {
    assert_eq!(skip_of("|a\nb\n", "x:.sort<CR>u"), None);
}

/// 範囲のない `:sort` はテキスト全体を並べるので、並んでいても段を作る（Neovim は要らない）
#[test]
fn a_sort_without_a_range_makes_an_undo_step() {
    assert_eq!(skip_of("|a\nb\n", "x:sort<CR>u"), Some(Skip::EmptyUndoStep));
}

/// 全角の文字のない行の矩形で当てた変更を、全角の文字のある行で `.` でくり返すのも比べない（Neovim は要らない）
#[test]
fn a_block_change_repeated_over_wide_characters() {
    assert_eq!(
        skip_of("ab 日本\n|\n", "<C-v>rQkw."),
        Some(Skip::BlockOverWideCharacters)
    );
}

/// 同じ入力の前の `Ctrl-O` で覚え直したあと、もう 1 度 `Ctrl-O` で打つ `.` も比べない（Neovim は要らない）
#[test]
fn a_dot_after_a_second_ctrl_o_in_the_same_input() {
    assert_eq!(
        skip_of(" | {d}\n", "cc<C-o>@q<C-o>.<CR><Esc>"),
        Some(Skip::DotInCtrlO)
    );
}

/// 回数付きの入力で、行頭の `Ctrl-W` で改行を消すのも比べない（Neovim は要らない）
#[test]
fn a_counted_erase_of_a_line_break() {
    assert_eq!(
        skip_of("foo.bar\n|  x\n", "2gI<C-w> <Esc>"),
        Some(Skip::CountedEraseAfterMovedStart)
    );
}

/// Replace モードの `Ctrl-W` で行頭まで消したあとの BS も比べない（Neovim は要らない）
#[test]
fn a_backspace_after_an_erase_to_the_line_start_in_replace() {
    assert_eq!(
        skip_of("ab|cdefgh\n", "R<CR>xyz<C-w><BS><Esc>"),
        Some(Skip::ReplaceEraseAtLineStart)
    );
}

/// 回数付きの入力でも、入力の始まりが動かない `Ctrl-W` は比べる（Neovim は要らない）
#[test]
fn a_counted_erase_of_typed_text_is_compared() {
    assert_eq!(skip_of("a|b\n", "2ix<C-w>y<Esc>"), None);
}

/// 重点モード（[`FOCUS`]）は、その筋に当たるキーを必ず作る（Neovim は要らない）
#[test]
fn each_focus_makes_the_keys_of_its_own_thread() {
    let wanted: &[(&str, &[&str])] = &[
        ("undo-redo", &["u", "<C-r>"]),
        ("jumps", &["<C-o>", "<C-i>"]),
        ("block", &["<C-v>"]),
        ("put", &["p", "P"]),
        ("typing", &["<Esc>"]),
        ("repeat", &["."]),
        ("macro", &["@q"]),
        ("search", &["/", "?", "n", "N", "*", "#", "gn", "gN"]),
        ("ex", &[":"]),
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

#[test]
#[ignore = "Neovim が要る（手で動かす）"]
fn against_nvim() {
    let version = nvim_version();
    assert!(version.is_ok(), "{}", version.unwrap_err());
    let dir = std::env::temp_dir().join(format!("zz-next-against-nvim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if let (Ok(marked), Ok(keys)) = (std::env::var("ZZ_VIM_TEXT"), std::env::var("ZZ_VIM_KEYS")) {
        compare_one(&marked.replace("\\n", "\n"), &keys, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let cases: usize = setting("ZZ_VIM_CASES", 500);
    let seed: u64 = setting("ZZ_VIM_SEED", 1);
    let sample = match focus() {
        Some(make) => random_sample(cases, seed, &dir, make),
        None => random_sample(cases, seed, &dir, |rng| case(rng, true)),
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

/// ふだんの `cargo test` で、種を決めた少しの例を Neovim と比べる（Neovim があるときだけ）。作るキーや zz を変えて、
/// 決めていない違いが出たら気づくため。たくさん比べるのは手で動かす [`against_nvim`]。落ちたら、並べた例を
/// `ZZ_VIM_TEXT` `ZZ_VIM_KEYS` で 1 つずつ比べる
#[test]
fn a_sample_of_random_cases_matches_nvim() {
    let Some(dir) = nvim_temp_dir("sample") else {
        return;
    };
    let (cases, seed) = (300, 2);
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
    /// Neovim から結果を受け取れなかった例の説明。比べていないので、食い違いが隠れているかもしれない
    stalled: Vec<String>,
    /// 違ってよいと決めた操作をしたので比べなかった件数（[`Skip::ALL`] の順に、どの変種も）
    skipped: Vec<(Skip, usize)>,
    /// Neovim と違った件数
    failures: usize,
    /// 短くした違う例（40 件まで）の説明
    report: Vec<String>,
}

impl Sample {
    /// どの例も Neovim で動いたこと。動かなかった例は比べていないので、捨てて通さずに落とす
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
    let generated: Vec<Case> = (0..cases).map(|_| make(&mut rng)).collect();
    let expected = run_nvim_all(&generated, dir);
    let mut found: Vec<Case> = Vec::new();
    let mut skipped: Vec<(Skip, usize)> = Skip::ALL.iter().map(|&skip| (skip, 0)).collect();
    let (mut ran, mut failures) = (0, 0);
    let mut stalled = Vec::new();
    let mut count_skip = |skip: Skip| {
        if let Some((_, count)) = skipped.iter_mut().find(|(known, _)| *known == skip) {
            *count += 1;
        }
    };
    for (case, expected) in generated.into_iter().zip(expected) {
        let Some(expected) = expected else {
            // 比べないと決めた例は、Neovim から結果を受け取れなくても比べない（全角の文字にかかる矩形の入力で、
            // Neovim が UTF-8 でないファイルを書くことがある）
            if let Some(skip) = run_zz(&case).and_then(|run| run.skip) {
                count_skip(skip);
                continue;
            }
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
                count_skip(skip);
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
            let zz = zz.map_or_else(
                || "（落ちた）".to_string(),
                |zz| format!("{:?}", zz.marked()),
            );
            Some(format!(
                "keys {:?}\n  before {:?}\n  nvim   {:?}\n  zz     {zz}",
                case.commands.concat(),
                case.marked(),
                vim.marked(),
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
