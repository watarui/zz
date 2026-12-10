//! zz のターミナル版: 端末の中で 1 つのファイルを Vim のキーで編集する。
//!
//! 作りは Functional Core / Imperative Shell。純粋な所（IO も時計も持たない）は、テキストを持つ [`rope`] と、
//! 端末のキーを写す [`keys`]。外界は [`host`] 越しに触る。層は `layering_tests` が見張る。

mod host;
mod keys;
mod rope;

#[cfg(test)]
mod layering_tests;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

/// 引数の誤り（開くファイルが 1 つでない）
#[derive(Debug, PartialEq, Eq)]
struct Usage;

/// 引数（実行ファイルの名前のあと）から、開くファイルを読む。ちょうど 1 つでなければ誤り
fn file_argument(arguments: impl IntoIterator<Item = OsString>) -> Result<PathBuf, Usage> {
    let mut arguments = arguments.into_iter();
    match (arguments.next(), arguments.next()) {
        (Some(file), None) => Ok(PathBuf::from(file)),
        _ => Err(Usage),
    }
}

fn main() -> ExitCode {
    if file_argument(std::env::args_os().skip(1)).is_err() {
        eprintln!("Usage: {} FILE", env!("CARGO_BIN_NAME"));
        return ExitCode::from(2);
    }
    // 端末の画面は、まだつないでいない
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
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

    /// UTF-8 でない名前のファイルも開ける
    #[test]
    fn a_file_name_need_not_be_utf8() {
        use std::os::unix::ffi::OsStringExt as _;
        let name = OsString::from_vec(vec![b'a', 0xff, b'.', b't']);
        assert_eq!(file_argument([name.clone()]), Ok(PathBuf::from(name)));
    }
}
