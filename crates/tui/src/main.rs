//! zz のターミナル版: 端末の中で 1 つのファイルを Vim のキーで編集する。
//!
//! 作りは Functional Core / Imperative Shell。純粋な所（IO も時計も持たない）は、状態機械の [`app`]・テキストを
//! 持つ [`rope`]・端末のキーを写す [`keys`]・画面の絵を作る [`picture`]。絵を端末のセルに書くのは [`widgets`]。
//! 状態機械の「してほしいこと」を外界（[`host`]）に当てて描くのは [`shell`]、端末の入り切りとイベントを待つ
//! ループは [`terminal`]。層は `layering_tests` が見張る。
//!
//! 知られている所: Kitty のキーボードの拡張の問い合わせにも、端末の属性の問い合わせ（DA1）にも答えない端末では、
//! crossterm が答えを待つ間（数秒）起動が遅れる。

mod app;
mod host;
mod keys;
mod picture;
mod rope;
mod shell;
mod terminal;
mod widgets;

#[cfg(test)]
mod layering_tests;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

/// 引数の誤り（開くファイルが 1 つでない・`-` で始まる引数・空の名前）
#[derive(Debug, PartialEq, Eq)]
struct Usage;

/// 引数（実行ファイルの名前のあと）から、開くファイルを読む。名前はちょうど 1 つで、空でないこと。
///
/// `-` で始まる引数は誤り（受ける選択肢はまだない）。ただし最初の `--` は選択肢の終わりの印で、そのあとは
/// `-` で始まっていても名前として読む
fn file_argument(arguments: impl IntoIterator<Item = OsString>) -> Result<PathBuf, Usage> {
    let mut names = Vec::new();
    let mut options_ended = false;
    for argument in arguments {
        if options_ended {
            names.push(argument);
        } else if argument == "--" {
            options_ended = true;
        } else if argument.as_encoded_bytes().starts_with(b"-") {
            return Err(Usage);
        } else {
            names.push(argument);
        }
    }
    match names.as_slice() {
        [name] if !name.is_empty() => Ok(PathBuf::from(name)),
        _ => Err(Usage),
    }
}

fn main() -> ExitCode {
    let Ok(path) = file_argument(std::env::args_os().skip(1)) else {
        eprintln!("Usage: {} FILE", env!("CARGO_BIN_NAME"));
        return ExitCode::from(2);
    };
    terminal::run(&path)
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    fn arguments(list: &[&str]) -> Result<PathBuf, Usage> {
        file_argument(list.iter().map(OsString::from))
    }

    /// 開くファイルはちょうど 1 つ。なし・2 つ以上は使い方の誤り
    #[test]
    fn exactly_one_file_is_opened() {
        assert_eq!(arguments(&["a.txt"]), Ok(PathBuf::from("a.txt")));
        assert_eq!(
            arguments(&["dir/新しい.txt"]),
            Ok(PathBuf::from("dir/新しい.txt"))
        );
        assert_eq!(arguments(&[]), Err(Usage));
        assert_eq!(arguments(&["a.txt", "b.txt"]), Err(Usage));
        assert_eq!(arguments(&["a.txt", "b.txt", "c.txt"]), Err(Usage));
    }

    /// `-` で始まる引数と空の名前は誤り。最初の `--` のあとは、`-` で始まっていても名前
    #[test]
    fn dashes_end_options_and_empty_names_are_refused() {
        for refused in [
            &["-"][..],
            &["--help"],
            &["-v", "a.txt"],
            &["a.txt", "-v"],
            &[""],
            &["--"],
            &["--", ""],
            &["--", "a.txt", "b.txt"],
            &["a.txt", "--", "b.txt"],
        ] {
            assert_eq!(arguments(refused), Err(Usage), "{refused:?}");
        }
        for (accepted, name) in [
            (&["--", "-a.txt"][..], "-a.txt"),
            (&["--", "a.txt"], "a.txt"),
            (&["--", "--"], "--"),
            (&["a.txt", "--"], "a.txt"),
            (&["--", "-"], "-"),
        ] {
            assert_eq!(arguments(accepted), Ok(PathBuf::from(name)), "{accepted:?}");
        }
    }

    /// UTF-8 でない名前のファイルも開ける
    #[test]
    fn a_file_name_need_not_be_utf8() {
        use std::os::unix::ffi::OsStringExt as _;
        let name = OsString::from_vec(vec![b'a', 0xff, b'.', b't']);
        assert_eq!(file_argument([name.clone()]), Ok(PathBuf::from(name)));
        // `-` で始まるかは、UTF-8 でなくても見る
        let option = OsString::from_vec(vec![b'-', 0xff]);
        assert_eq!(file_argument([option]), Err(Usage));
    }
}
