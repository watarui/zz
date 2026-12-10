//! コマンドラインの引数の読み方（純粋な関数）。
//!
//! - [`parse`] — 引数の並びを「やること」（[`Invocation`]）にする。使い方の誤りは [`UsageError`]
//! - [`candidates`] — `パス:行:列` の読み方の候補（どれが実際にあるファイルかは Shell が見て選ぶ）
//! - [`offset_at`] — 行・列（1 始まり）をテキストのオフセットにする（範囲の外は端に丸める）
//! - [`Launch::startup_untitled`] — 引数を開き終えたあとに、起動のときにあった空の無題のタブを閉じるか
//!
//! ファイルがあるかどうかはここでは見ない。どんな引数を渡しても落ちない（total function）。
//!
//! 動いている zz に開くファイルを渡す頼みの形は [`handoff`]。

pub mod handoff;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::i18n::UiLanguage;
use crate::text::{TextSource, floor_char_boundary, line_end};
use crate::user_text::UserPath;

/// `--help` で出す使い方
pub const USAGE: &str = "\
Usage: zz [OPTIONS] [FILE]...
       zz --diff OLD NEW

Arguments:
  FILE              Open the file in a tab
  FILE:LINE[:COL]   Open the file with the cursor at the line (and column).
                    A file that is really named FILE:LINE is opened as it is
  +LINE FILE        Open the file with the cursor at the line

Options:
      --diff OLD NEW   Compare two files in a diff tab. The window shows only
                       the diff: the tabs of the last session are not restored
                       (and the session is left untouched)
  -w, --wait           Wait until the tabs of the files are closed
                       (git config --global core.editor 'zz --wait')
      --foreground     Stay attached to the terminal (Linux)
      --keys [ja|en]   Print the list of the default keys as Markdown and exit.
                       In the language of the settings, or in the one given
  -h, --help           Print this help and exit
  -V, --version        Print the version and exit
  --                   Treat every following argument as a file

Use as a git difftool:
  git config --global difftool.zz.cmd 'zz --diff \"$LOCAL\" \"$REMOTE\"'
  git difftool --tool=zz
";

/// 起動のしかた
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    /// 使い方を出して終わる
    Help,
    /// 版を出して終わる
    Version,
    /// キーの台帳（Markdown）を出して終わる。言語を書いたらその言語（設定ファイルは読まない）、なければ設定の言語
    Keys(Option<UiLanguage>),
    /// ウインドウを出して（zz が動いていれば、その zz に渡して）、順に開く（空なら何も開かない）
    Run(Run),
}

/// ウインドウで開くものと、端末の `zz` の振る舞い
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub requests: Vec<Request>,
    /// 開いたファイルのタブを閉じるまで待つか（`-w` `--wait`）
    pub wait: Wait,
    /// 端末から離れるか（`--foreground`）
    pub terminal: Terminal,
}

/// 端末から起動した zz が、端末から離れるか（Linux で、動いている zz がいなくて自分がアプリになるとき）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    /// 離れて、すぐプロンプトを返す（既定）
    Detach,
    /// 離れずに、終わるまで端末を占める（`--foreground`）
    Foreground,
}

/// ウインドウで開くもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// ファイルをタブで開く
    Open { path: UserPath, place: Place },
    /// 2 つのファイルを比べた差分のタブを開く（`old` が変更前、`new` が変更後）
    Diff { old: UserPath, new: UserPath },
}

/// 起動の種類（前回のセッションをどう扱うか）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// 前回のタブを戻し、変わったら書き出す
    Normal,
    /// 差分ビューアとして呼ばれた（`--diff` が 1 つでもある）: セッションを戻さず、書き出しもしない。
    /// ふつうに起動している zz と同時に動くので、そのセッションと無題のタブを上書きしないため
    DiffOnly,
    /// ふつうに起動したが、ほかの zz がセッションを使っている（持ち主でない）: セッションを戻さず、書き出しも
    /// しない（このウインドウのタブは残らない）。[`Launch::of`] は返さない（決めるのは Shell の起動の準備）
    SessionHeld,
}

impl Launch {
    /// 引数から決める起動の種類（[`Launch::Normal`] か [`Launch::DiffOnly`]）
    #[must_use]
    pub fn of(requests: &[Request]) -> Self {
        if requests
            .iter()
            .any(|request| matches!(request, Request::Diff { .. }))
        {
            Self::DiffOnly
        } else {
            Self::Normal
        }
    }

    /// セッションを持つか（前回のタブを戻し、変わったら書き出す）。ふつうの起動だけ
    #[must_use]
    pub const fn keeps_session(self) -> bool {
        matches!(self, Self::Normal)
    }

    /// 引数を開き終えたあとに、起動のときにあった無題のタブ（戻すタブがなくて作ったもの・セッションから
    /// 戻したもの。どちらも同じに扱う）をどうするか。
    ///
    /// 引数で開けたものがあり、無題のタブの中身が空で、ピン留めしていなければ閉じる（開いたタブと、
    /// 中身のあるタブだけにする）。開けたものがなければ閉じない（タブを 0 にしない。引数なしの起動もここ）。
    /// ピン留めしたタブは、`Cmd-W` やまとめて閉じるときと同じく閉じない。
    /// 差分ビューアとして呼ばれて知らせることがあれば、閉じずに選んで、そこで知らせる（差分のタブには
    /// 知らせを出す場所がない。ふつうの起動では、開いた文書のタブで知らせる。差分ビューアはセッションを
    /// 戻さないので、ここに来るのは作った無題のタブだけ）。ほかの zz がセッションを使っている起動は、ふつうの
    /// 起動と同じ
    #[must_use]
    pub fn startup_untitled(self, after: AfterArguments) -> StartupUntitled {
        match self {
            Self::DiffOnly if after.notices => StartupUntitled::Select,
            _ if after.opened && after.untitled == UntitledState::Empty => StartupUntitled::Close,
            _ => StartupUntitled::Keep,
        }
    }
}

/// 引数を開き終えたときの、起動のときにあった無題のタブ 1 つの様子（[`Launch::startup_untitled`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterArguments {
    /// 引数で開けたものが 1 つでもあるか（開いていたタブを選んだだけでもよい。なければ閉じない）
    pub opened: bool,
    /// 知らせること（開けなかったもの・起動のときの問題）があるか
    pub notices: bool,
    pub untitled: UntitledState,
}

/// 起動のときにあった無題のタブの中身とピン留め（閉じるかに効く組み合わせだけ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UntitledState {
    /// 中身が空（0 文字）で、ピン留めしていない
    Empty,
    /// 中身がある（空白だけでも）。ピン留めしていない
    Written,
    /// ピン留めしている（中身によらず閉じない）
    Pinned,
}

/// 起動のときにあった無題のタブをどうするか（[`Launch::startup_untitled`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupUntitled {
    /// 閉じる
    Close,
    /// 残して選ぶ（そこで知らせる）
    Select,
    /// そのまま残す
    Keep,
}

/// 渡したファイルのタブを閉じるまで、端末の `zz` が待つか（`-w` `--wait`。`git` のエディタとして使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// 待たない（渡したら終わる）
    No,
    /// 渡したファイルのタブを全部閉じるまで待つ（ウインドウを閉じた・zz を終了したときも閉じたとみなす）
    UntilClosed,
}

/// 開いたファイルのどこにカーソルを置くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// 名前の末尾の `:行` `:行:列` を位置として読んでよい（[`candidates`]）
    FromName,
    /// `+行` で指定した行の先頭（1 始まり）。名前はそのまま使う
    Line(usize),
    /// 位置を付けず、名前はそのまま使う（Finder などから渡された、実際にあるファイルのパス）
    AsIs,
}

/// 行と列（どちらも 1 始まり。0 は 1 として扱う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// 使い方の誤り（起動する前に分かるもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    /// 知らない `-` で始まる引数
    UnknownOption(String),
    /// `--diff` のあとにファイルが 2 つない
    DiffNeedsTwoFiles,
    /// `+行` のあとにファイルがない
    LineNeedsFile(String),
    /// `--wait` で開くファイルがない
    WaitNeedsFile,
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownOption(option) => write!(f, "unknown option '{option}'"),
            Self::DiffNeedsTwoFiles => write!(f, "--diff needs two files: --diff OLD NEW"),
            Self::LineNeedsFile(line) => write!(f, "'{line}' needs a file after it"),
            Self::WaitNeedsFile => write!(f, "--wait needs a file to wait for"),
        }
    }
}

/// 引数（プログラムの名前を除いたもの）を読む。
///
/// - `--help` `-h` / `--version` `-V` / `--keys` は、どこにあっても（`--` より前なら）それだけを行う。先にあるほうが勝つ
/// - `--keys` のすぐ後ろの `ja` `en` は言語（ほかのものは見ない）
/// - `--diff` は続く 2 つをそのままファイルの名前として読む（`-` で始まっていても）
/// - `-w` `--wait` は待つ、`--foreground` は端末から離れない（どこにあってもよい。`--diff` があれば、差分ビューアは
///   今までどおり別のプロセスで終わるまで動くので、どちらも効かない）
/// - `+数字` は次のファイルの行。数字でない `+…` はファイルの名前
/// - `--` のあとはすべてファイルの名前。`-` 1 文字もファイルの名前として読む
/// - `-psn_` で始まるもの（古い macOS が Finder からの起動で足す）は無視する
///
/// # Errors
/// 知らない `-` で始まる引数、`--diff` のファイルが足りない、`+行` のあとにファイルがない、`--wait` で開くものが
/// ないとき。
pub fn parse(arguments: &[OsString]) -> Result<Invocation, UsageError> {
    let mut requests = Vec::new();
    let mut wait = Wait::No;
    let mut terminal = Terminal::Detach;
    // `+行` を読んで、まだファイルに当てていないもの（行と、元の書き方）
    let mut line: Option<(usize, String)> = None;
    let mut rest = arguments.iter();
    let mut options = true;
    while let Some(argument) = rest.next() {
        let text = argument.to_str().unwrap_or_default();
        // 古い macOS は、Finder から起動したアプリに `-psn_0_12345`（プロセスの通し番号）を足す。
        // 利用者が書いたものではないので、知らないオプションの誤りにせず黙って捨てる
        if options && text.starts_with("-psn_") {
            continue;
        }
        let is_option = options && text.len() > 1 && text.starts_with('-');
        if is_option || text == "--" && options {
            if let Some((_, written)) = line.take() {
                return Err(UsageError::LineNeedsFile(written));
            }
            match text {
                "--" => options = false,
                "-h" | "--help" => return Ok(Invocation::Help),
                "-V" | "--version" => return Ok(Invocation::Version),
                "-w" | "--wait" => wait = Wait::UntilClosed,
                "--foreground" => terminal = Terminal::Foreground,
                "--keys" => {
                    let language = rest.next().and_then(|next| match next.to_str() {
                        Some("ja") => Some(UiLanguage::Ja),
                        Some("en") => Some(UiLanguage::En),
                        _ => None,
                    });
                    return Ok(Invocation::Keys(language));
                }
                "--diff" => {
                    let (Some(old), Some(new)) = (rest.next(), rest.next()) else {
                        return Err(UsageError::DiffNeedsTwoFiles);
                    };
                    requests.push(Request::Diff {
                        old: PathBuf::from(old).into(),
                        new: PathBuf::from(new).into(),
                    });
                }
                _ => return Err(UsageError::UnknownOption(text.to_string())),
            }
            continue;
        }
        if options
            && line.is_none()
            && let Some(number) = text.strip_prefix('+').and_then(number)
        {
            line = Some((number, text.to_string()));
            continue;
        }
        let place = line
            .take()
            .map_or(Place::FromName, |(line, _)| Place::Line(line));
        requests.push(Request::Open {
            path: PathBuf::from(argument).into(),
            place,
        });
    }
    if let Some((_, written)) = line {
        return Err(UsageError::LineNeedsFile(written));
    }
    if wait == Wait::UntilClosed && requests.is_empty() {
        return Err(UsageError::WaitNeedsFile);
    }
    Ok(Invocation::Run(Run {
        requests,
        wait,
        terminal,
    }))
}

/// 数字だけの並びを数にする（空や数字でないものは `None`。大きすぎる数は最大の数に丸める）
fn number(digits: &str) -> Option<usize> {
    let all_digits = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    all_digits.then(|| digits.parse().unwrap_or(usize::MAX))
}

/// 引数の名前の読み方の候補を、優先する順に返す。Shell は、実際にあるファイルを指す最初の候補を使う
/// （どれもなければ最初の候補 = 名前そのもの）。
///
/// 1. 名前そのもの（`a:1` という名前のファイルがあるなら、それを開く）
/// 2. 末尾が `:行:列` なら、それを取った名前と位置
/// 3. 末尾が `:行` なら、それを取った名前と行の先頭
///
/// UTF-8 でない名前は、名前そのものだけを返す。
#[must_use]
pub fn candidates(path: &Path) -> Vec<(PathBuf, Option<Position>)> {
    let mut found = vec![(path.to_path_buf(), None)];
    let Some(text) = path.to_str() else {
        return found;
    };
    let Some((before, last)) = split_number(text) else {
        return found;
    };
    if let Some((name, line)) = split_number(before) {
        let position = Position { line, column: last };
        found.push((PathBuf::from(name), Some(position)));
    }
    let position = Position {
        line: last,
        column: 1,
    };
    found.push((PathBuf::from(before), Some(position)));
    found
}

/// 末尾の `:数字` を切り離す（前が空なら `None`）。言語の定義に当てるときも同じ読み方をする
/// （[`crate::syntax`] の機微な定義。無いファイルを `名前:行` で渡すと、名前そのままで開こうとするため）
pub(crate) fn split_number(text: &str) -> Option<(&str, usize)> {
    let (before, digits) = text.rsplit_once(':')?;
    let number = number(digits)?;
    (!before.is_empty()).then_some((before, number))
}

/// 行・列（1 始まり）のオフセット。列は文字で数える。
/// ない行は最後の行に、行の長さを超える列は行の終わりに丸める（0 は 1 として扱う）
#[must_use]
pub fn offset_at<T: TextSource + ?Sized>(text: &T, position: Position) -> usize {
    let line = position
        .line
        .saturating_sub(1)
        .min(text.line_count().saturating_sub(1));
    let start = text.line_start(line);
    let end = line_end(text, line).max(start);
    let skip = position.column.saturating_sub(1);
    if skip == 0 {
        return start;
    }
    // 行の長さ（バイト）を超える列は、行を読まずに行の終わり（とても長い 1 行を写さないため）
    if skip >= end - start {
        return end;
    }
    // 1 文字は多くて 4 バイトなので、行の先頭から「列 × 4」バイトだけ読めば足りる
    // （とても長い 1 行の全体を取り出さない）
    let limit = start.saturating_add(skip.saturating_mul(4)).min(end);
    let head = text.slice(start..floor_char_boundary(text, limit));
    let within = head
        .char_indices()
        .nth(skip)
        .map_or(head.len(), |(at, _)| at);
    start + within
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::text::StringText;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn open(path: &str) -> Request {
        Request::Open {
            path: PathBuf::from(path).into(),
            place: Place::FromName,
        }
    }

    fn open_at(path: &str, line: usize) -> Request {
        Request::Open {
            path: PathBuf::from(path).into(),
            place: Place::Line(line),
        }
    }

    fn diff(old: &str, new: &str) -> Request {
        Request::Diff {
            old: PathBuf::from(old).into(),
            new: PathBuf::from(new).into(),
        }
    }

    fn run(requests: Vec<Request>) -> Invocation {
        Invocation::Run(Run {
            requests,
            wait: Wait::No,
            terminal: Terminal::Detach,
        })
    }

    // ---- parse ----

    #[test]
    fn no_arguments_opens_nothing() {
        assert_eq!(parse(&[]), Ok(run(vec![])));
    }

    #[test]
    fn plain_arguments_are_files_in_order() {
        assert_eq!(
            parse(&args(&["a.txt", "dir/b.rs:3"])),
            Ok(run(vec![open("a.txt"), open("dir/b.rs:3")]))
        );
    }

    #[test]
    fn help_and_version_are_recognized_in_both_spellings() {
        for flag in ["-h", "--help"] {
            assert_eq!(parse(&args(&[flag])), Ok(Invocation::Help));
        }
        for flag in ["-V", "--version"] {
            assert_eq!(parse(&args(&[flag])), Ok(Invocation::Version));
        }
    }

    #[test]
    fn keys_prints_the_key_list_wherever_it_is() {
        assert_eq!(parse(&args(&["--keys"])), Ok(Invocation::Keys(None)));
        assert_eq!(
            parse(&args(&["a.txt", "--keys"])),
            Ok(Invocation::Keys(None))
        );
        assert_eq!(
            parse(&args(&["--keys", "--help"])),
            Ok(Invocation::Keys(None))
        );
        assert_eq!(
            parse(&args(&["--keys", "a.txt"])),
            Ok(Invocation::Keys(None))
        );
        assert_eq!(parse(&args(&["-h", "--keys"])), Ok(Invocation::Help));
        // `--` のあとはファイルの名前
        assert_eq!(
            parse(&args(&["--", "--keys"])),
            Ok(run(vec![open("--keys")]))
        );
    }

    #[test]
    fn keys_takes_the_language_right_after_it() {
        assert_eq!(
            parse(&args(&["--keys", "ja"])),
            Ok(Invocation::Keys(Some(UiLanguage::Ja)))
        );
        assert_eq!(
            parse(&args(&["a.txt", "--keys", "en"])),
            Ok(Invocation::Keys(Some(UiLanguage::En)))
        );
        // すぐ後ろでなければ、ファイルの名前と同じく見ない
        assert_eq!(parse(&args(&["ja", "--keys"])), Ok(Invocation::Keys(None)));
        assert_eq!(parse(&args(&["--keys", "fr"])), Ok(Invocation::Keys(None)));
    }

    #[test]
    fn the_first_of_help_and_version_wins_even_after_files() {
        assert_eq!(
            parse(&args(&["a.txt", "--help", "--version"])),
            Ok(Invocation::Help)
        );
        assert_eq!(
            parse(&args(&["-V", "-h", "a.txt"])),
            Ok(Invocation::Version)
        );
    }

    #[test]
    fn diff_takes_the_next_two_arguments_as_old_and_new() {
        assert_eq!(
            parse(&args(&["--diff", "old.txt", "new.txt"])),
            Ok(run(vec![diff("old.txt", "new.txt")]))
        );
        // ほかのファイルと混ぜても、何回書いてもよい
        assert_eq!(
            parse(&args(&["a", "--diff", "b", "c", "d", "--diff", "e", "f"])),
            Ok(run(vec![
                open("a"),
                diff("b", "c"),
                open("d"),
                diff("e", "f")
            ]))
        );
    }

    #[test]
    fn diff_reads_its_two_files_literally() {
        assert_eq!(
            parse(&args(&["--diff", "-a", "--help"])),
            Ok(run(vec![diff("-a", "--help")]))
        );
        assert_eq!(
            parse(&args(&["--diff", "+3", "b:2"])),
            Ok(run(vec![diff("+3", "b:2")]))
        );
    }

    #[test]
    fn diff_without_two_files_is_a_usage_error() {
        for list in [&["--diff"][..], &["--diff", "only"], &["a", "--diff", "b"]] {
            assert_eq!(parse(&args(list)), Err(UsageError::DiffNeedsTwoFiles));
        }
    }

    #[test]
    fn an_unknown_option_is_a_usage_error() {
        for option in ["-x", "--nope", "--diff=a", "-hV"] {
            assert_eq!(
                parse(&args(&["a.txt", option])),
                Err(UsageError::UnknownOption(option.to_string()))
            );
        }
    }

    /// 古い macOS が Finder からの起動で足す `-psn_…` は、知らないオプションの誤りにせず無視する
    #[test]
    fn the_process_serial_number_argument_is_ignored() {
        assert_eq!(parse(&args(&["-psn_0_123456"])), Ok(run(vec![])));
        assert_eq!(
            parse(&args(&["-psn_0_123456", "a.txt"])),
            Ok(run(vec![open("a.txt")]))
        );
        // `--` のあとはファイルの名前
        assert_eq!(
            parse(&args(&["--", "-psn_0_1"])),
            Ok(run(vec![open("-psn_0_1")]))
        );
    }

    #[test]
    fn everything_after_a_double_dash_is_a_file() {
        assert_eq!(
            parse(&args(&["--", "--help", "-x", "--diff", "+3", "--"])),
            Ok(run(vec![
                open("--help"),
                open("-x"),
                open("--diff"),
                open("+3"),
                open("--")
            ]))
        );
    }

    #[test]
    fn a_single_dash_is_a_file_name() {
        assert_eq!(parse(&args(&["-"])), Ok(run(vec![open("-")])));
    }

    #[test]
    fn plus_line_applies_to_the_next_file_only() {
        assert_eq!(
            parse(&args(&["+12", "a.txt", "b.txt"])),
            Ok(run(vec![open_at("a.txt", 12), open("b.txt")]))
        );
        // 行を指定したら、名前はそのまま（`:3` を位置として読まない）
        assert_eq!(
            parse(&args(&["+12", "a.txt:3"])),
            Ok(run(vec![open_at("a.txt:3", 12)]))
        );
        // `+行` のすぐあとの `+数字` はファイルの名前
        assert_eq!(parse(&args(&["+1", "+2"])), Ok(run(vec![open_at("+2", 1)])));
        // `+行` と次のファイルの間に `--` ははさめない
        assert_eq!(
            parse(&args(&["+1", "--", "a"])),
            Err(UsageError::LineNeedsFile("+1".to_string()))
        );
    }

    #[test]
    fn plus_without_digits_is_a_file_name() {
        assert_eq!(
            parse(&args(&["+", "+x", "+1a"])),
            Ok(run(vec![open("+"), open("+x"), open("+1a")]))
        );
    }

    #[test]
    fn plus_line_without_a_file_is_a_usage_error() {
        let error = Err(UsageError::LineNeedsFile("+5".to_string()));
        assert_eq!(parse(&args(&["+5"])), error);
        assert_eq!(parse(&args(&["a", "+5"])), error);
        assert_eq!(parse(&args(&["+5", "--diff", "a", "b"])), error);
    }

    #[test]
    fn a_huge_line_number_saturates() {
        assert_eq!(
            parse(&args(&["+99999999999999999999999999", "a"])),
            Ok(run(vec![open_at("a", usize::MAX)]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_argument_is_a_file_name() {
        use std::os::unix::ffi::OsStringExt as _;
        let name = OsString::from_vec(vec![b'-', 0xff, b':', b'1']);
        assert_eq!(
            parse(std::slice::from_ref(&name)),
            Ok(run(vec![Request::Open {
                path: PathBuf::from(&name).into(),
                place: Place::FromName
            }]))
        );
        assert_eq!(
            candidates(Path::new(&name)),
            vec![(PathBuf::from(&name), None)]
        );
    }

    #[test]
    fn wait_and_foreground_are_recognized_anywhere_before_a_double_dash() {
        let waiting = |requests, terminal| {
            Ok(Invocation::Run(Run {
                requests,
                wait: Wait::UntilClosed,
                terminal,
            }))
        };
        for flag in ["-w", "--wait"] {
            assert_eq!(
                parse(&args(&[flag, "a.txt"])),
                waiting(vec![open("a.txt")], Terminal::Detach)
            );
            assert_eq!(
                parse(&args(&["a.txt", flag, "+2", "b"])),
                waiting(vec![open("a.txt"), open_at("b", 2)], Terminal::Detach)
            );
        }
        assert_eq!(
            parse(&args(&["--foreground", "a.txt", "--wait"])),
            waiting(vec![open("a.txt")], Terminal::Foreground)
        );
        assert_eq!(
            parse(&args(&["--foreground"])),
            Ok(Invocation::Run(Run {
                requests: vec![],
                wait: Wait::No,
                terminal: Terminal::Foreground,
            }))
        );
        // `--` のあとはファイルの名前
        assert_eq!(
            parse(&args(&["a", "--", "--wait", "-w", "--foreground"])),
            Ok(run(vec![
                open("a"),
                open("--wait"),
                open("-w"),
                open("--foreground")
            ]))
        );
        // 差分と一緒に書いてもよい（差分ビューアは終わるまで動くので、効かない）
        assert_eq!(
            parse(&args(&["--wait", "--diff", "a", "b"])),
            waiting(vec![diff("a", "b")], Terminal::Detach)
        );
        // `--help` は勝つ
        assert_eq!(parse(&args(&["--wait", "--help"])), Ok(Invocation::Help));
    }

    #[test]
    fn wait_without_a_file_is_a_usage_error() {
        for list in [&["--wait"][..], &["-w", "--foreground"]] {
            assert_eq!(
                parse(&args(list)),
                Err(UsageError::WaitNeedsFile),
                "{list:?}"
            );
        }
        // `+行` のあとにファイルがないほうを先に言う
        assert_eq!(
            parse(&args(&["-w", "+3"])),
            Err(UsageError::LineNeedsFile("+3".to_string()))
        );
    }

    #[test]
    fn usage_errors_read_as_sentences() {
        assert_eq!(
            UsageError::UnknownOption("-x".to_string()).to_string(),
            "unknown option '-x'"
        );
        assert_eq!(
            UsageError::DiffNeedsTwoFiles.to_string(),
            "--diff needs two files: --diff OLD NEW"
        );
        assert_eq!(
            UsageError::LineNeedsFile("+5".to_string()).to_string(),
            "'+5' needs a file after it"
        );
        assert_eq!(
            UsageError::WaitNeedsFile.to_string(),
            "--wait needs a file to wait for"
        );
    }

    #[test]
    fn usage_mentions_every_option() {
        for word in [
            "--diff",
            "--help",
            "-h",
            "--version",
            "-V",
            "--keys",
            "[ja|en]",
            "--",
            "+LINE",
            "-w",
            "--wait",
            "--foreground",
            "core.editor",
        ] {
            assert!(USAGE.contains(word), "{word}");
        }
    }

    #[test]
    fn a_launch_with_any_diff_is_diff_only() {
        let launch = |list: &[&str]| match parse(&args(list)) {
            Ok(Invocation::Run(run)) => Some(Launch::of(&run.requests)),
            _ => None,
        };
        assert_eq!(launch(&[]), Some(Launch::Normal));
        assert_eq!(launch(&["a", "+3", "b:2"]), Some(Launch::Normal));
        assert_eq!(launch(&["--", "--diff", "a", "b"]), Some(Launch::Normal));
        assert_eq!(launch(&["--diff", "a", "b"]), Some(Launch::DiffOnly));
        assert_eq!(launch(&["c", "--diff", "a", "b"]), Some(Launch::DiffOnly));
    }

    /// 前回のタブを戻して書き出すのは、ふつうの起動だけ（差分ビューアと、ほかの zz がセッションを使っている起動は
    /// セッションを持たない）
    #[test]
    fn only_a_normal_launch_keeps_the_session() {
        for (launch, keeps) in [
            (Launch::Normal, true),
            (Launch::DiffOnly, false),
            (Launch::SessionHeld, false),
        ] {
            assert_eq!(launch.keeps_session(), keeps, "{launch:?}");
        }
    }

    /// 閉じてよい様子: 引数で開けたものがあり、知らせることはなく、中身が空で、ピン留めしていない
    const CLOSABLE: AfterArguments = AfterArguments {
        opened: true,
        notices: false,
        untitled: UntitledState::Empty,
    };

    /// 起動のときにあった無題のタブ（作ったもの・戻したもの）は、引数で開けたものがあり、中身が空で、
    /// ピン留めしていなければ閉じる。ふつうの起動では、知らせることがあっても閉じる（開いたタブで知らせる）
    #[test]
    fn a_startup_untitled_tab_is_closed_when_an_argument_opened_and_it_is_empty_and_unpinned() {
        use Launch::{DiffOnly, Normal};
        use StartupUntitled::{Close, Keep, Select};
        for notices in [false, true] {
            let after = AfterArguments {
                notices,
                ..CLOSABLE
            };
            assert_eq!(Normal.startup_untitled(after), Close);
            // 何も開けなかった
            let not_opened = AfterArguments {
                opened: false,
                ..after
            };
            assert_eq!(Normal.startup_untitled(not_opened), Keep);
            // 中身がある・ピン留めしている
            for untitled in [UntitledState::Written, UntitledState::Pinned] {
                let kept = AfterArguments { untitled, ..after };
                assert_eq!(Normal.startup_untitled(kept), Keep, "{untitled:?}");
            }
        }
        // 差分ビューアは、知らせることがあれば選んでそこで知らせる（差分のタブには出す場所がない）
        assert_eq!(DiffOnly.startup_untitled(CLOSABLE), Close);
        let notices = AfterArguments {
            notices: true,
            ..CLOSABLE
        };
        assert_eq!(DiffOnly.startup_untitled(notices), Select);
        let nothing_opened = AfterArguments {
            opened: false,
            ..notices
        };
        assert_eq!(DiffOnly.startup_untitled(nothing_opened), Select);
        let quiet_and_nothing_opened = AfterArguments {
            notices: false,
            ..nothing_opened
        };
        assert_eq!(DiffOnly.startup_untitled(quiet_and_nothing_opened), Keep);
    }

    /// どの組み合わせでも、何も開けなかったとき（全部閉じるとタブが 0 になりうる）・中身があるとき・ピン留めして
    /// いるときは閉じない。ふつうの起動（ほかの zz がセッションを使っている起動も同じ）では、それ以外なら必ず閉じ、
    /// 選ぶことはない
    #[test]
    fn a_startup_untitled_tab_is_never_closed_without_an_opened_argument_or_with_text_or_a_pin() {
        let states = [
            UntitledState::Empty,
            UntitledState::Written,
            UntitledState::Pinned,
        ];
        for (launch, untitled) in [Launch::Normal, Launch::DiffOnly, Launch::SessionHeld]
            .into_iter()
            .flat_map(|launch| states.map(|untitled| (launch, untitled)))
        {
            for bits in 0..4u8 {
                let (opened, notices) = (bits & 1 != 0, bits & 2 != 0);
                let after = AfterArguments {
                    opened,
                    notices,
                    untitled,
                };
                let closable = opened && untitled == UntitledState::Empty;
                let decided = launch.startup_untitled(after);
                if !closable {
                    assert_ne!(decided, StartupUntitled::Close, "{launch:?} {after:?}");
                }
                if launch != Launch::DiffOnly {
                    assert_eq!(
                        decided == StartupUntitled::Close,
                        closable,
                        "{launch:?} {after:?}"
                    );
                    assert_ne!(decided, StartupUntitled::Select, "{launch:?} {after:?}");
                }
            }
        }
    }

    // ---- candidates ----

    fn at(path: &str, line: usize, column: usize) -> (PathBuf, Option<Position>) {
        (PathBuf::from(path), Some(Position { line, column }))
    }

    fn name(path: &str) -> (PathBuf, Option<Position>) {
        (PathBuf::from(path), None)
    }

    #[test]
    fn a_plain_name_has_only_itself() {
        for path in ["a.txt", "dir/a", "a:", "a:b", "a:1x", ":3", "a:-1", "a:+1"] {
            assert_eq!(candidates(Path::new(path)), vec![name(path)], "{path}");
        }
    }

    #[test]
    fn a_line_suffix_adds_the_name_without_it() {
        assert_eq!(
            candidates(Path::new("src/a.rs:12")),
            vec![name("src/a.rs:12"), at("src/a.rs", 12, 1)]
        );
    }

    #[test]
    fn a_line_and_column_suffix_is_tried_before_a_line_only_suffix() {
        assert_eq!(
            candidates(Path::new("a.rs:12:5")),
            vec![name("a.rs:12:5"), at("a.rs", 12, 5), at("a.rs:12", 5, 1)]
        );
    }

    #[test]
    fn only_the_last_two_numbers_are_a_position() {
        assert_eq!(
            candidates(Path::new("a:1:2:3")),
            vec![name("a:1:2:3"), at("a:1", 2, 3), at("a:1:2", 3, 1)]
        );
        // 名前が空になる切り方はしない
        assert_eq!(
            candidates(Path::new(":1:2")),
            vec![name(":1:2"), at(":1", 2, 1)]
        );
    }

    // ---- offset_at ----

    fn offset(text: &str, line: usize, column: usize) -> usize {
        offset_at(&StringText::new(text), Position { line, column })
    }

    #[test]
    fn line_and_column_are_one_based() {
        let text = "ab\ncde\nf";
        assert_eq!(offset(text, 1, 1), 0);
        assert_eq!(offset(text, 2, 1), 3);
        assert_eq!(offset(text, 2, 3), 5);
        assert_eq!(offset(text, 3, 1), 7);
    }

    #[test]
    fn zero_is_treated_as_one() {
        assert_eq!(offset("ab\ncd", 0, 0), 0);
        assert_eq!(offset("ab\ncd", 2, 0), 3);
    }

    #[test]
    fn a_line_past_the_end_is_the_last_line() {
        assert_eq!(offset("ab\ncd", 9, 1), 3);
        assert_eq!(offset("ab\ncd", usize::MAX, 2), 4);
        // 改行で終わるテキストの最後の行は空の行
        assert_eq!(offset("ab\n", 9, 1), 3);
        assert_eq!(offset("", 9, 9), 0);
    }

    #[test]
    fn a_column_past_the_end_is_the_end_of_the_line() {
        assert_eq!(offset("ab\ncd", 1, 9), 2);
        assert_eq!(offset("ab\ncd", 2, usize::MAX), 5);
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        // 「あ」は 3 バイト
        assert_eq!(offset("あいう\n", 1, 2), 3);
        assert_eq!(offset("あいう\n", 1, 3), 6);
        assert_eq!(offset("あいう\n", 1, 4), 9);
        assert_eq!(offset("あいう\n", 1, 5), 9);
    }

    /// 行の全体を取り出したかと、範囲で写したバイトの数を数えるテキスト
    /// （範囲の読み出しと文字の境界は、中の [`StringText`] にそのまま尋ねる）
    struct LineReads {
        buffer: StringText,
        lines: std::cell::Cell<usize>,
        sliced: std::cell::Cell<usize>,
    }

    impl LineReads {
        fn new(text: String) -> Self {
            Self {
                buffer: StringText::new(text),
                lines: std::cell::Cell::new(0),
                sliced: std::cell::Cell::new(0),
            }
        }
    }

    impl TextSource for LineReads {
        fn len(&self) -> usize {
            self.buffer.len()
        }
        fn line_count(&self) -> usize {
            self.buffer.line_count()
        }
        fn line_start(&self, line: usize) -> usize {
            self.buffer.line_start(line)
        }
        fn line_of(&self, offset: usize) -> usize {
            self.buffer.line_of(offset)
        }
        fn line(&self, line: usize) -> std::borrow::Cow<'_, str> {
            self.lines.set(self.lines.get() + 1);
            self.buffer.line(line)
        }
        fn slice(&self, range: std::ops::Range<usize>) -> String {
            self.sliced.set(self.sliced.get() + range.len());
            self.buffer.slice(range)
        }
        fn is_char_boundary(&self, offset: usize) -> bool {
            self.buffer.is_char_boundary(offset)
        }
    }

    /// とても長い 1 行でも、列までの文字だけを読む（行の全体を取り出さない）
    #[test]
    fn offset_at_reads_only_up_to_the_column() {
        let text = LineReads::new(format!("first\n{}\n", "あ".repeat(100_000)));
        let position = Position { line: 2, column: 5 };
        assert_eq!(offset_at(&text, position), 6 + 4 * 3);
        assert_eq!(text.lines.get(), 0);
        assert!(text.sliced.get() <= 4 * 4);
    }

    /// 行の長さ（バイト）以上の列は、2 行目より後ろでも、行を 1 バイトも写さずに行の終わり
    #[test]
    fn offset_at_reads_nothing_for_a_column_past_the_bytes_of_the_line() {
        let text = LineReads::new(format!("first\n{}\n", "a".repeat(1000)));
        // 列 1001 は、飛ばす文字が行の長さ（1000 バイト）ちょうど
        let position = Position {
            line: 2,
            column: 1001,
        };
        assert_eq!(offset_at(&text, position), 6 + 1000);
        assert_eq!(text.lines.get(), 0);
        assert_eq!(text.sliced.get(), 0);
    }

    proptest! {
        /// どんな引数でも落ちず、開くものの数は引数の数を超えない
        #[test]
        fn parse_never_panics(list in proptest::collection::vec(argument(), 0..8)) {
            let arguments: Vec<OsString> = list.iter().map(OsString::from).collect();
            if let Ok(Invocation::Run(run)) = parse(&arguments) {
                prop_assert!(run.requests.len() <= arguments.len());
            }
        }

        /// `--` のあとは、どんな引数もそのままファイルの名前になる
        #[test]
        fn after_a_double_dash_every_argument_is_opened_as_named(
            list in proptest::collection::vec(argument(), 0..8),
        ) {
            let mut arguments = vec![OsString::from("--")];
            arguments.extend(list.iter().map(OsString::from));
            let expected: Vec<Request> = list.iter().map(|path| open(path)).collect();
            prop_assert_eq!(parse(&arguments), Ok(run(expected)));
        }

        /// 候補の最初は名前そのもの。ほかの候補は、名前を短くしたものと位置
        #[test]
        fn candidates_start_with_the_name_itself(path in argument()) {
            let found = candidates(Path::new(&path));
            prop_assert_eq!(found.first(), Some(&(PathBuf::from(&path), None)));
            for (shorter, position) in found.iter().skip(1) {
                prop_assert!(position.is_some());
                let shorter = shorter.to_str().unwrap_or_default();
                prop_assert!(!shorter.is_empty() && shorter.len() < path.len());
                prop_assert!(path.starts_with(shorter));
            }
        }

        /// どんな位置でも、返すのはテキストの中の文字の境界で、丸めた行の中にある
        #[test]
        fn offset_at_stays_on_a_char_boundary_of_the_line(
            text in "[aあ\u{1F600}\n]{0,24}",
            line in prop_oneof![0..8usize, Just(usize::MAX)],
            column in prop_oneof![0..12usize, Just(usize::MAX)],
        ) {
            let buffer = StringText::new(text.as_str());
            let offset = offset_at(&buffer, Position { line, column });
            prop_assert!(text.is_char_boundary(offset));
            let expected_line = line.saturating_sub(1).min(buffer.line_count() - 1);
            prop_assert_eq!(buffer.line_of(offset), expected_line);
            // 列を文字で数えたものと合う
            let before = &text[buffer.line_start(expected_line)..offset];
            let length = buffer.line(expected_line).chars().count();
            prop_assert_eq!(before.chars().count(), column.saturating_sub(1).min(length));
        }
    }

    /// 引数らしい文字の並び（記号・数字・`:`・`+`・`-` を多めに）
    fn argument() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("--diff".to_string()),
            Just("--".to_string()),
            Just("--help".to_string()),
            Just("-V".to_string()),
            Just("--keys".to_string()),
            Just("--wait".to_string()),
            Just("--foreground".to_string()),
            Just("ja".to_string()),
            "[-+:a0-9./ あ]{0,8}",
            any::<String>(),
        ]
    }
}
