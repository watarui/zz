//! 測ったときの環境の版（カーネル・GPU のドライバ・rustc）を読む。性能の表の頭に残すため。
//!
//! 12-11 の夜、戻り 10 件がすべて環境の違いだった（再起動でカーネルが 6.12.107 → 6.12.121 に上がり、同じ commit
//! でもメモリーが +13 % ずれた）。表の頭には `os`・`build`・`renderer` しか残っておらず、あとから見分けられなかった。
//!
//! 読む所（ファイルを読む・コマンドを起こす）と、読んだ文字列から版を取り出す所を分けてある。取り出す側
//! （[`version_in_first_line`]・[`first_line`]・[`header_value`]）は `&str` を受けるだけなので、テストは実機の
//! ファイルに寄りかからずに書ける。

use std::fs;
use std::process::{Command, Stdio};

/// 表の頭に入れる値の長さの上限（文字）。版の文字列はどれもこれより短く、超えるものは版でないと見る
const MAX_CHARS: usize = 40;

/// Linux のカーネルの版が入っているファイル（`uname -r` と同じ値。コマンドを起こさずに読める）
const KERNEL_RELEASE: &str = "/proc/sys/kernel/osrelease";

/// Linux の NVIDIA のドライバの版が入っているファイル
const NVIDIA_VERSION: &str = "/proc/driver/nvidia/version";

/// 測ったときの環境の版（表の頭に残す）。どれも読めないことがあるので [`Option`]（表では `-`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versions {
    /// カーネルの版（Linux は `uname -r` 相当、macOS は `sw_vers -productVersion` 相当）
    pub kernel: Option<String>,
    /// GPU のドライバの版（取れなければ `None`）
    pub gpu: Option<String>,
    /// ビルドに使った rustc の版
    pub rustc: Option<String>,
}

impl Versions {
    /// 今の機械から読む（読めないものは `None`。どれが失敗しても panic せず、呼ぶ側を止めない）
    pub fn current() -> Self {
        Self {
            kernel: kernel_version(),
            gpu: gpu_version(),
            rustc: rustc_version(),
        }
    }
}

/// カーネルの版。Linux は [`KERNEL_RELEASE`] を読むだけ。macOS にはそのファイルが無いので、代わりに OS の版
/// （`sw_vers -productVersion`）を聞く（ほかの OS では、無駄にコマンドを起こさない）
fn kernel_version() -> Option<String> {
    match fs::read_to_string(KERNEL_RELEASE) {
        Ok(text) => first_line(&text),
        Err(_) if cfg!(target_os = "macos") => {
            first_line(&stdout_of("sw_vers", &["-productVersion"])?)
        }
        Err(_) => None,
    }
}

/// GPU のドライバの版。読めるのは Linux の NVIDIA（[`NVIDIA_VERSION`] の 1 行目）だけで、ほかの機械
/// （Intel・AMD・macOS）ではファイルが無いので `None`
fn gpu_version() -> Option<String> {
    version_in_first_line(&fs::read_to_string(NVIDIA_VERSION).ok()?)
}

/// ビルドに使った rustc の版（`rustc 1.100.1 (20ddd0171 2026-11-25)` の `1.100.1`）。
/// `rustc` が無い・出力が読めなければ `None`
fn rustc_version() -> Option<String> {
    version_in_first_line(&stdout_of("rustc", &["--version"])?)
}

/// コマンドを起こして標準出力を取る（コマンドが無い・終わりが成功でない・UTF-8 でない → `None`）。
/// コマンドの苦情は、測っている最中の画面を汚さないよう捨てる
fn stdout_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

/// 1 行目を、前後の空白を落として、そのまま版とする（カーネルの版のように、機械によって形が違うもの）。
/// 表の頭に入れられない形なら `None`（[`header_value`]）
fn first_line(text: &str) -> Option<String> {
    header_value(text.lines().next()?.trim())
}

/// 1 行目にある、初めの「版らしい並び」。数字で始まり、数字と `.` だけでできて、`.` を 1 つ以上含む語。
///
/// NVRM の行（`… Open Kernel Module for x86_64  595.45.04  Release Build  (nixbld@)`）からも、`rustc --version`
/// の行（`rustc 1.100.1 (20ddd0171 2026-11-25)`）からも、同じ規則で版だけが取れる（`Release Build` のような飾りも、
/// `x86_64` や日付のような「数字と `.` だけ」でない語も落ちる）。何語目かという行の形には寄りかからない。
///
/// 2 行目以降は見ない（[`NVIDIA_VERSION`] の 2 行目には GCC の版があり、GPU の版と取り違えると意味が逆になる）。
/// `1.2.0-nightly` のように飾りが続く版は、この規則では版と見ないので `None` になる（当てて切るより、読めなかった
/// ことが分かるほうがよい。zz の toolchain は `rust-toolchain.toml` で決まった版に留めてあり、今は出てこない）
fn version_in_first_line(text: &str) -> Option<String> {
    let version = text.lines().next()?.split_whitespace().find(|word| {
        word.starts_with(|first: char| first.is_ascii_digit())
            && word.contains('.')
            && word.chars().all(|c| c.is_ascii_digit() || c == '.')
    })?;
    header_value(version)
}

/// 表の頭に入れられる値にする。頭の行は空白区切りの `鍵=値`（`# commit=… date=… os=linux …`）なので、空白・改行・
/// `=` を含む値は行そのものを壊す。
///
/// 含むときは直さずに `None` にする（空白を詰めるなどして形だけ整えると、本当の版でない文字列が本当の版のように
/// 表に残り、あとで表を見比べたときに環境の違いを見落とす。読めなかったと分かる `None` のほうが安全）。
/// [`MAX_CHARS`] を超える長さも、同じわけで切らずに `None`
fn header_value(value: &str) -> Option<String> {
    let breaks_header = |c: char| c.is_whitespace() || c == '=';
    let fits =
        !value.is_empty() && !value.contains(breaks_header) && value.chars().count() <= MAX_CHARS;
    fits.then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// この機械の `/proc/driver/nvidia/version` の 1 行目から、飾りを落として版だけを取る
    #[test]
    fn the_nvidia_version_is_taken_from_the_first_line() {
        let text = "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  595.45.04  \
                    Release Build  (nixbld@)  \n\
                    GCC version:  gcc version 16.2.0 (GCC) \n";
        assert_eq!(version_in_first_line(text).as_deref(), Some("595.45.04"));
    }

    /// `rustc --version` の 1 行から版だけを取る（commit の ID と日付は版と取り違えない）
    #[test]
    fn the_rustc_version_is_taken_from_its_report() {
        assert_eq!(
            version_in_first_line("rustc 1.100.1 (20ddd0171 2026-11-25)\n").as_deref(),
            Some("1.100.1")
        );
        // 飾りが続く版は、当てて切らずに読めなかったことにする
        assert_eq!(
            version_in_first_line("rustc 1.2.0-nightly (20ddd0171 2026-11-25)"),
            None
        );
    }

    /// 版らしい並びが無ければ `None`（panic しない）
    #[test]
    fn a_line_without_a_version_is_not_read() {
        assert_eq!(version_in_first_line(""), None);
        assert_eq!(version_in_first_line("\n"), None);
        assert_eq!(version_in_first_line("\n\n595.45.04\n"), None);
        assert_eq!(version_in_first_line("no version here"), None);
        // 数字と `.` だけでも、`.` が無い・数字で始まらないものは版でない
        assert_eq!(version_in_first_line("version 595"), None);
        assert_eq!(version_in_first_line("..."), None);
        assert_eq!(version_in_first_line("for x86_64 build"), None);
    }

    /// 2 行目に版らしい並びがあっても、1 行目だけを見る
    #[test]
    fn only_the_first_line_is_read() {
        assert_eq!(
            version_in_first_line("NVRM version: 595.45.04\nGCC version: 16.2.0\n").as_deref(),
            Some("595.45.04")
        );
        assert_eq!(version_in_first_line("no version here\n16.2.0\n"), None);
        assert_eq!(
            first_line("6.12.121\n6.12.107\n").as_deref(),
            Some("6.12.121")
        );
    }

    /// カーネルの版は、1 行目を前後の空白だけ落として、そのまま使う（機械によって形が違う）
    #[test]
    fn the_kernel_release_is_the_whole_first_line() {
        assert_eq!(first_line("6.12.121\n").as_deref(), Some("6.12.121"));
        assert_eq!(
            first_line("  6.12.121-zen1  \n").as_deref(),
            Some("6.12.121-zen1")
        );
        // macOS の `sw_vers -productVersion`
        assert_eq!(first_line("26.2\n").as_deref(), Some("26.2"));
        assert_eq!(first_line(""), None);
        assert_eq!(first_line("\n"), None);
        assert_eq!(first_line("   \n"), None);
    }

    /// 表の頭を壊す値（空白・改行・`=`）は、直さずに読めなかったことにする
    #[test]
    fn a_value_that_would_break_the_header_is_refused() {
        assert_eq!(header_value("595.45.04").as_deref(), Some("595.45.04"));
        assert_eq!(header_value("595.45.04 Release Build"), None);
        assert_eq!(header_value("6.12.121\u{a0}zen"), None);
        assert_eq!(header_value("gpu=595.45.04"), None);
        assert_eq!(header_value("595.45.04\tRelease"), None);
        assert_eq!(header_value("595.45.04\n"), None);
        assert_eq!(header_value(""), None);
        // 1 行目をそのまま使う道でも、行の中の空白は残らない（間に空白がある行は断る）
        assert_eq!(first_line("Darwin Kernel Version 26.2\n"), None);
    }

    /// 長すぎる値は、切らずに読めなかったことにする
    #[test]
    fn a_value_longer_than_the_limit_is_refused() {
        let long = "1.".repeat(MAX_CHARS); // 2 * MAX_CHARS 文字
        assert_eq!(version_in_first_line(&long), None);
        assert_eq!(first_line(&long), None);
        // 上限ぴったりは通る
        let at_limit = format!("1.{}", "2".repeat(MAX_CHARS - 2));
        assert_eq!(at_limit.chars().count(), MAX_CHARS);
        assert_eq!(
            version_in_first_line(&at_limit).as_deref(),
            Some(&*at_limit)
        );
        assert_eq!(header_value(&format!("{at_limit}3")), None);
    }

    /// 実機から読んでも panic せず、読めた値はどれも表の頭を壊さない（取れるかは機械によるので、中身は見ない）
    #[test]
    fn reading_this_machine_yields_header_safe_values() {
        let versions = Versions::current();
        for value in [&versions.kernel, &versions.gpu, &versions.rustc]
            .into_iter()
            .flatten()
        {
            assert_eq!(
                header_value(value).as_deref(),
                Some(value.as_str()),
                "{value}"
            );
        }
    }
}
