//! 端末から zz を開く `zz` コマンドを入れる（パレットの「シェルコマンドを入れる」。外界の層）。
//!
//! - macOS: `/usr/local/bin/zz`（[`MACOS_LINK`]。既定で `PATH` にある）に、この実行ファイル（`current_exe` の
//!   リンクをたどった本物のパス。[`link_target`]）へのシンボリックリンクを置く。同じ先へのリンクがもうあれば
//!   何もしない。別の先へのリンクは置き換える。リンクでないもの（ふつうのファイル・フォルダ）があれば上書きしない。
//!   zz の権限で書けなければ（`/usr/local/bin` は管理者のもの）、`osascript` で OS の管理者のパスワードのダイアログを
//!   出して置く（パスワードは OS のダイアログが受け、zz は触らない）
//! - Linux: 何もしない。`zz` コマンドはパッケージが入れている（Nix の `bin/zz` は包みのスクリプトで、実行ファイルへ
//!   直に張ったリンクでは動かない）
//!
//! OS で分かれる所は `#[cfg]` でなく `cfg!` の実行時の分かれ目にする（どちらの枝も、どちらの OS でもコンパイルし、
//! テストする）。置く所とリンクの先は引数に取る（[`place_link`]）ので、一時フォルダで確かめられる。`osascript` を
//! 呼ぶ所（[`run_as_administrator`]）だけは自動のテストにしない（渡す文は [`administrator_script`] で確かめる）。
//! `zz` コマンドを「シェルコマンド」と呼ぶのは UI の名前だけ（コードの `shell` は外部コマンドの古い名前なので使わない）。

use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use zz_core::i18n::Message;
use zz_core::message;

/// macOS で `zz` コマンドを置く所（既定で `PATH` にある）
pub const MACOS_LINK: &str = "/usr/local/bin/zz";

/// `zz` コマンドを入れた結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// リンクを置いた（別の先へのリンクを置き換えたときも）。置いた所
    Linked(PathBuf),
    /// 同じ先へのリンクがもうあった（何もしない）。その所
    Already(PathBuf),
    /// パッケージが入れている（Linux。何もしない）
    ByPackage,
}

/// zz の権限でリンクを置けなかったわけ（[`place_link`]）
#[derive(Debug)]
enum Unplaced {
    /// リンクでないもの（ふつうのファイル・フォルダ）がある。上書きしない
    Occupied,
    /// 書く権限がない（管理者の権限で置き直す）
    Denied,
    /// ほかの失敗
    Failed(io::Error),
}

impl From<io::Error> for Unplaced {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::PermissionDenied {
            Self::Denied
        } else {
            Self::Failed(error)
        }
    }
}

/// `zz` コマンドを入れる。管理者のパスワードのダイアログに答えるまで戻らないので、裏のスレッドで呼ぶ。
/// うまくいかなければ知らせる文
pub fn install() -> Result<Installed, Message> {
    if !cfg!(target_os = "macos") {
        return Ok(Installed::ByPackage);
    }
    let target = std::env::current_exe()
        .and_then(|executable| link_target(&executable))
        .map_err(|error| cannot_install(&error))?;
    install_link(Path::new(MACOS_LINK), &target)
}

/// 実行ファイルのパス（`current_exe`）から、リンクの先にするパス: リンクをたどった本物のパス。macOS の
/// `current_exe` は、リンク越しに起動するとリンクのパスを返す（たどらない）。そのまま先にすると、`/usr/local/bin/zz`
/// から起動した zz で入れ直したとき、リンクが自分自身を指して `zz` コマンドが壊れる
fn link_target(executable: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(executable)
}

/// `link` に `target` へのリンクを置く。zz の権限で書けなければ、管理者の権限で置く
fn install_link(link: &Path, target: &Path) -> Result<Installed, Message> {
    match place_link(link, target) {
        Ok(installed) => Ok(installed),
        Err(Unplaced::Denied) => {
            run_as_administrator(link, target).map_err(|reason| cannot_install(&reason))?;
            Ok(Installed::Linked(link.to_path_buf()))
        }
        Err(Unplaced::Occupied) => Err(cannot_install(&format!(
            "{}: {}",
            link.display(),
            io::ErrorKind::AlreadyExists
        ))),
        Err(Unplaced::Failed(error)) => {
            Err(cannot_install(&format!("{}: {error}", link.display())))
        }
    }
}

/// 入れられなかったことの知らせ（`reason` は OS の文。英語のまま）
fn cannot_install(reason: &impl Display) -> Message {
    message!("Cannot install the zz command: {}", reason)
}

/// `link` に `target` へのシンボリックリンクを、zz の権限で置く（管理者の権限は求めない）。同じ先へのリンクが
/// もうあれば何もしない。別の先へのリンク（先がないものも）は置き換える。リンクでないものがあれば上書きしない。
/// `link` の親のフォルダがなければ作る
fn place_link(link: &Path, target: &Path) -> Result<Installed, Unplaced> {
    match std::fs::symlink_metadata(link) {
        Ok(found) if found.file_type().is_symlink() => {
            if std::fs::read_link(link)? == target {
                return Ok(Installed::Already(link.to_path_buf()));
            }
            std::fs::remove_file(link)?;
        }
        Ok(_) => return Err(Unplaced::Occupied),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = link.parent() {
                std::fs::create_dir_all(parent)?;
            }
        }
        Err(error) => return Err(error.into()),
    }
    std::os::unix::fs::symlink(target, link)?;
    Ok(Installed::Linked(link.to_path_buf()))
}

/// 管理者の権限でリンクを置く: `osascript` が OS の管理者のパスワードのダイアログを出し、答えたら置く（macOS だけ。
/// 自動のテストはしない）。うまくいかなければわけ（`osascript` の標準エラー。ダイアログを取り消したときも）
fn run_as_administrator(link: &Path, target: &Path) -> Result<(), String> {
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(administrator_script(link, target))
        .output()
        .map_err(|error| format!("osascript: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    match stderr.trim() {
        "" => Err(format!("osascript: {}", output.status)),
        reason => Err(reason.to_string()),
    }
}

/// 管理者の権限で置くときに `osascript -e` に渡す `AppleScript`。[`link_commands`] を `AppleScript` の文字列に入れる
/// （`\` と `"` と改行・復帰・タブを逃がす。逃がさない改行は残さない）
fn administrator_script(link: &Path, target: &Path) -> String {
    let mut quoted = String::new();
    for c in link_commands(link, target).chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other => quoted.push(other),
        }
    }
    format!("do shell script \"{quoted}\" with administrator privileges")
}

/// 管理者の権限で `/bin/sh` に走らせる行: 親のフォルダを作り、リンクを置く（あれば置き換える。リンクがフォルダを
/// 指していても、その中に作らない `-n`）。パスはどれも単引用符で囲む（空白・引用符・`$`・改行を含んでも、
/// 1 つの引数のまま。コマンドを差し込めない）
fn link_commands(link: &Path, target: &Path) -> String {
    let parent = link.parent().unwrap_or(Path::new("/"));
    format!(
        "mkdir -p -- {} && ln -sfn -- {} {}",
        quoted_for_sh(parent),
        quoted_for_sh(target),
        quoted_for_sh(link)
    )
}

/// `/bin/sh` の単引用符で囲む（中の `'` は `'\''`）。macOS のパスは UTF-8 なので、文字列にして失うものはない
fn quoted_for_sh(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{
        Installed, Unplaced, administrator_script, install, install_link, link_commands,
        link_target, place_link,
    };

    /// テストごとの空のフォルダ
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("zz-command-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// リンクがなければ置く。もう一度置こうとすると、同じ先なので何もしない
    #[test]
    fn places_a_link_once() {
        let dir = temp_dir("place");
        let (link, target) = (dir.join("zz"), dir.join("zz.app/zz"));
        assert!(matches!(place_link(&link, &target), Ok(Installed::Linked(at)) if at == link));
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert!(matches!(place_link(&link, &target), Ok(Installed::Already(at)) if at == link));
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 別の先へのリンク（先がないもの）は、今の先へのリンクに置き換える
    #[test]
    fn replaces_a_link_to_another_target() {
        let dir = temp_dir("replace");
        let (link, target) = (dir.join("zz"), dir.join("new/zz"));
        std::os::unix::fs::symlink(dir.join("old/zz"), &link).unwrap();
        assert!(matches!(
            place_link(&link, &target),
            Ok(Installed::Linked(_))
        ));
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// リンクでないもの（ふつうのファイル・フォルダ）は上書きせず、入れられないと知らせる
    #[test]
    fn does_not_overwrite_a_file_or_a_folder() {
        let dir = temp_dir("occupied");
        let target = dir.join("zz.app/zz");
        let file = dir.join("zz");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        assert!(matches!(
            place_link(&file, &target),
            Err(Unplaced::Occupied)
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "#!/bin/sh\n");
        let refused = install_link(&file, &target).unwrap_err();
        assert_eq!(refused.template(), "Cannot install the zz command: {}");
        let text = refused.to_string();
        assert!(text.contains(&*file.to_string_lossy()), "{text}");
        let folder = dir.join("bin");
        std::fs::create_dir(&folder).unwrap();
        assert!(matches!(
            place_link(&folder, &target),
            Err(Unplaced::Occupied)
        ));
        assert!(folder.is_dir());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 置く所の親のフォルダがなければ作る（macOS の `/usr/local/bin` は、ないことがある）
    #[test]
    fn creates_the_missing_folder() {
        let dir = temp_dir("parent");
        let (link, target) = (dir.join("usr/local/bin/zz"), dir.join("zz.app/zz"));
        assert!(matches!(install_link(&link, &target), Ok(Installed::Linked(at)) if at == link));
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert!(matches!(
            install_link(&link, &target),
            Ok(Installed::Already(_))
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 書けないフォルダ（置く所・作る親のフォルダ）では、管理者の権限で置き直すことになる。root で動かしていて
    /// 書けてしまうときは確かめない
    #[test]
    fn unwritable_folders_need_the_administrator() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = temp_dir("denied");
        let locked = dir.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let target = dir.join("zz.app/zz");
        if std::fs::write(locked.join("probe"), "").is_err() {
            assert!(matches!(
                place_link(&locked.join("zz"), &target),
                Err(Unplaced::Denied)
            ));
            assert!(matches!(
                place_link(&locked.join("bin/zz"), &target),
                Err(Unplaced::Denied)
            ));
            assert!(!locked.join("zz").exists() && !locked.join("bin").exists());
        }
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// リンク越しに起動した zz（macOS の `current_exe` はリンクのパスを返す）で入れ直しても、リンクの先は本物の
    /// 実行ファイルのまま。もうあるリンクと同じ先なので何もせず、自分を指すリンクを作らない
    #[test]
    fn launching_through_the_link_keeps_the_real_target() {
        let dir = temp_dir("through");
        let real = dir.join("zz.app/Contents/MacOS/zz");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "").unwrap();
        let link = dir.join("bin/zz");
        let first = link_target(&real).unwrap();
        assert!(matches!(
            install_link(&link, &first),
            Ok(Installed::Linked(_))
        ));
        let through_link = link_target(&link).unwrap();
        assert_eq!(through_link, std::fs::canonicalize(&real).unwrap());
        assert!(matches!(
            install_link(&link, &through_link),
            Ok(Installed::Already(_))
        ));
        assert_eq!(std::fs::read_link(&link).unwrap(), first);
        assert!(std::fs::metadata(&link).is_ok(), "リンクをたどれる");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Linux では何もしない（パッケージが入れている）。macOS では本物の `/usr/local/bin` に触るので呼ばない
    #[test]
    fn linux_leaves_the_command_to_the_package() {
        if !cfg!(target_os = "macos") {
            assert_eq!(install(), Ok(Installed::ByPackage));
        }
    }

    /// `AppleScript` の文字列を読む（`do shell script "…" with administrator privileges` の `…`）。逃がしていない
    /// `"` で文字列が終わってしまうなら `None`
    fn applescript_string(script: &str) -> Option<String> {
        let body = script
            .strip_prefix("do shell script \"")?
            .strip_suffix("\" with administrator privileges")?;
        let mut text = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return None,
                '\\' => text.push(match chars.next()? {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                }),
                other => text.push(other),
            }
        }
        Some(text)
    }

    /// ふつうのパスは単引用符で囲むだけ
    #[test]
    fn administrator_script_quotes_plain_paths() {
        let script = administrator_script(
            Path::new("/usr/local/bin/zz"),
            Path::new("/Applications/zz.app/Contents/MacOS/zz"),
        );
        assert_eq!(
            script,
            "do shell script \"mkdir -p -- '/usr/local/bin' && ln -sfn -- \
             '/Applications/zz.app/Contents/MacOS/zz' '/usr/local/bin/zz'\" \
             with administrator privileges"
        );
    }

    /// 空白・引用符・`\`・`$( )`・`;`・改行・タブを含むパスでも、`AppleScript` の文字列は壊れず（逃がしていない `"` と
    /// 改行がない）、中身は `/bin/sh` の行そのまま
    #[test]
    fn administrator_script_keeps_awkward_paths_whole() {
        let link = Path::new("/Users/a b/it's \"zz\"\\;$(touch x)\n\t/zz");
        let target = Path::new("/Apps/z'z.app/`id`/zz");
        let script = administrator_script(link, target);
        assert!(!script.contains('\n') && !script.contains('\t'), "{script}");
        assert_eq!(
            applescript_string(&script).as_deref(),
            Some(link_commands(link, target).as_str())
        );
    }

    /// `/bin/sh` の行を本当に走らせると、引用符・`$( )`・`;`・改行を含むパスでもそのパスにリンクができ、差し込んだ
    /// コマンドは走らない（親のフォルダも作る。あるリンクは置き換える）
    #[test]
    fn link_commands_cannot_be_injected() {
        let dir = temp_dir("sh");
        let folder = dir.join("it's \"a\" $(touch injected); touch injected\nb\\c");
        let link = folder.join("zz");
        let target = dir.join("z'z.app/`touch injected`/zz");
        for _ in 0..2 {
            let status = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(link_commands(&link, &target))
                .current_dir(&dir)
                .status()
                .unwrap();
            assert!(status.success());
            assert_eq!(std::fs::read_link(&link).unwrap(), target);
        }
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [folder.file_name().unwrap().to_string_lossy()]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
