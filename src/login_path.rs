//! 外部コマンド（Vim の `:!` など）に渡す環境。
//!
//! 外部コマンドはログインシェルにしない（`$SHELL -c`。Vim / Neovim と同じ）。ログインシェルの設定は、終わるときに
//! 端末のタイトルを変える制御文字などを標準出力に書くことがあり、それが本文や結果に混ざるため。
//!
//! そのかわり macOS で `.app` として起動したとき（標準出力が端末でない）は、`PATH` がログインシェルより短い
//! （Homebrew や `claude` が見つからない）。そのときだけ、起動時に裏のスレッドで 1 回ログインシェルに `PATH` を
//! 出させて覚えておき、外部コマンドに渡す。Linux と、macOS でも端末から起動したときは何もしない
//! （`nix develop` や direnv で整えた環境をそのまま使う）。読み方と補い方は `zz_core::env_path`。

use std::ffi::OsString;
use std::io::{IsTerminal as _, Read as _};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// ログインシェルが `PATH` を出すのを待つ長さ（設定が重い・入力を待つシェルで止まらないように）
const TIMEOUT: Duration = Duration::from_millis(2500);

/// 外部コマンドに渡す環境。複製しても同じ結果を共有する
#[derive(Clone, Default)]
pub struct ChildEnv {
    /// 起動時に取りに行った `PATH`。取りに行かないなら `None`（親の環境のまま）
    path: Option<Arc<Pending>>,
}

/// 裏のスレッドが取りに行っている `PATH`
#[derive(Default)]
struct Pending {
    /// 取り終えたら `Some`（中身は渡す `PATH`）
    value: Mutex<Option<OsString>>,
    ready: Condvar,
}

impl Pending {
    fn set(&self, path: OsString) {
        let mut value = match self.value.lock() {
            Ok(value) => value,
            Err(poisoned) => poisoned.into_inner(),
        };
        *value = Some(path);
        self.ready.notify_all();
    }

    /// 取り終えるまで待つ（裏のスレッドから呼ぶ）
    fn wait(&self) -> OsString {
        let mut value = match self.value.lock() {
            Ok(value) => value,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if let Some(path) = value.as_ref() {
                return path.clone();
            }
            value = match self.ready.wait(value) {
                Ok(value) => value,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }
}

impl ChildEnv {
    /// 本物の環境: macOS で端末から起動していなければ、裏のスレッドでログインシェルの `PATH` を取りに行く
    pub fn detect() -> Self {
        if !cfg!(target_os = "macos") || std::io::stdout().is_terminal() {
            return Self::default();
        }
        let pending = Arc::new(Pending::default());
        let filling = pending.clone();
        let spawned = std::thread::Builder::new()
            .name("login-path".to_string())
            .spawn(move || filling.set(resolve()));
        match spawned {
            Ok(_) => Self {
                path: Some(pending),
            },
            Err(error) => {
                // logger より下の層なので、値は文字列の Debug の形で 1 行に書く
                log::warn!(
                    "login_path.read_failed stage=start error={:?}",
                    error.to_string()
                );
                Self::default()
            }
        }
    }

    /// 取り終えた `PATH` を持つ環境（テスト用）
    #[cfg(test)]
    pub fn with_path(path: &str) -> Self {
        let pending = Arc::new(Pending::default());
        pending.set(OsString::from(path));
        Self {
            path: Some(pending),
        }
    }

    /// 外部コマンドに渡す `PATH`（親の環境のままなら `None`）。取り終えていなければ、画面のスレッドを止めずに待つ
    pub async fn path(&self) -> Option<OsString> {
        let pending = self.path.clone()?;
        Some(smol::unblock(move || pending.wait()).await)
    }
}

/// ログインシェルに `PATH` を出させる。読めなければ、今の `PATH` によく使う場所を足したもの
#[expect(
    clippy::disallowed_methods,
    reason = "ログインシェルの PATH を読むスレッドで、足す場所があるかを調べる（画面のスレッドでは呼ばない）"
)]
fn resolve() -> OsString {
    let started = Instant::now();
    if let Some(path) = login_shell_path() {
        log::info!("login_path.read took={:?}", started.elapsed());
        return OsString::from(path);
    }
    let current = std::env::var("PATH").unwrap_or_default();
    let home = std::env::var("HOME").ok();
    let path = zz_core::env_path::with_fallback(&current, home.as_deref(), |path| {
        std::path::Path::new(path).is_dir()
    });
    // PATH はフォルダの名前（利用者の名前を含む）の並びなので、trace の行にだけ書く
    log::warn!("login_path.read_failed fallback=current_path");
    log::trace!("login_path.resolved path={path:?}");
    OsString::from(path)
}

/// `$SHELL -l -c`（なければ `/bin/zsh`）で `PATH` を目印の間に出させて読む。止まったら [`TIMEOUT`] で打ち切る
fn login_shell_path() -> Option<String> {
    let shell = std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/zsh".into());
    let mut command = Command::new(&shell);
    command
        .arg("-l")
        .arg("-c")
        .arg(zz_core::env_path::print_command())
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(home) = std::env::var_os("HOME") {
        command.current_dir(home);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    // PATH はパイプのバッファより十分に短いので、終わってから読めば足りる
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    zz_core::env_path::extract(&output).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// この機械のログインシェルから読めるか（シェルの設定によるので手で動かす。`/usr/bin/printenv` がある macOS で）
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "この機械のログインシェルの設定による"]
    fn reads_the_login_shell_path() {
        let path = login_shell_path();
        eprintln!("{path:?}");
        assert!(path.is_some_and(|path| path.contains('/')));
    }

    #[test]
    fn default_env_keeps_the_parent_path() {
        assert_eq!(smol::block_on(ChildEnv::default().path()), None);
    }

    #[test]
    fn a_pending_path_is_handed_over_once_it_is_set() {
        let pending = Arc::new(Pending::default());
        let env = ChildEnv {
            path: Some(pending.clone()),
        };
        let setter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            pending.set(OsString::from("/opt/homebrew/bin:/usr/bin"));
        });
        assert_eq!(
            smol::block_on(env.path()),
            Some(OsString::from("/opt/homebrew/bin:/usr/bin"))
        );
        let _ = setter.join();
        // 2 回目以降はすぐ返る（同じ値）
        assert_eq!(
            smol::block_on(env.clone().path()),
            Some(OsString::from("/opt/homebrew/bin:/usr/bin"))
        );
    }
}
