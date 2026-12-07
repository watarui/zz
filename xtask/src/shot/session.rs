//! 1 場面ぶんの一時フォルダと、画面のない sway・zz のプロセス。
//!
//! 利用者の設定・ログ・画面に触らないよう、子のプロセスには一時フォルダの `HOME`・`XDG_*` を渡し、
//! 利用者の画面へつなぐ環境変数（`WAYLAND_DISPLAY`・`DISPLAY`・セッションの D-Bus など）は消す。
//!
//! 後始末（sway と zz を残さない）:
//! - ふつうに終わる・失敗する・パニックする: [`Session`] を落とすときに、zz と sway を PID で止める（TERM のあと KILL）
//! - Ctrl-C: 子も同じプロセスグループにいるので、端末からの SIGINT が sway と zz にも届く
//! - xtask が KILL された: sway は `timeout --foreground`（場面の上限 + 余裕）の下で動かすので、上限で止まる。
//!   sway が止まると、つなぐ先を失った zz も終わる

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// 子のプロセスから消す、利用者の画面やセッションにつながる環境変数
const UNSET_ENV: &[&str] = &[
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "XAUTHORITY",
    "SWAYSOCK",
    "I3SOCK",
    "DBUS_SESSION_BUS_ADDRESS",
    "ZZ_LOG",
    "ZZ_SPANS_JSON",
];

/// sway のソケットを待つ上限
const SOCKET_WAIT: Duration = Duration::from_secs(10);

/// TERM を送ってから止まるのを待つ上限（過ぎたら KILL）
const STOP_WAIT: Duration = Duration::from_secs(5);

/// 場面の上限に足す、sway の寿命の余裕（秒）
const LIFETIME_MARGIN_SECS: u64 = 30;

/// 一時フォルダの中の場所
pub struct Dirs {
    /// 一時フォルダの根（終わったら消す）
    pub root: PathBuf,
    /// `XDG_RUNTIME_DIR`（sway のソケット）
    pub runtime: PathBuf,
    /// `HOME`
    pub home: PathBuf,
    /// 作業フォルダ（`$HOME/work`。場面のファイルを作り、zz をここで起動する）
    pub work: PathBuf,
    /// `XDG_CONFIG_HOME`
    pub config: PathBuf,
    /// `XDG_DATA_HOME`（zz のログは `zz/logs/zz.log`）
    pub data: PathBuf,
}

impl Dirs {
    /// `root` の下に作る（前の残りがあれば消してから）
    pub fn create(root: PathBuf) -> Result<Self, String> {
        remove_dir(&root)?;
        let dirs = Self {
            runtime: root.join("run"),
            home: root.join("home"),
            work: root.join("home").join("work"),
            config: root.join("config"),
            data: root.join("data"),
            root,
        };
        for dir in [&dirs.runtime, &dirs.work, &dirs.config, &dirs.data] {
            fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        }
        // Wayland の決まり: XDG_RUNTIME_DIR は本人だけが読み書きできること
        set_mode(&dirs.runtime, 0o700)?;
        Ok(dirs)
    }

    /// zz のログ
    pub fn zz_log(&self) -> PathBuf {
        self.data.join("zz").join("logs").join("zz.log")
    }

    /// 子のプロセスに渡す環境（一時フォルダを指す）
    pub fn apply_env(&self, command: &mut Command) {
        for name in UNSET_ENV {
            command.env_remove(name);
        }
        command
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("XDG_DATA_HOME", &self.data)
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CACHE_HOME", self.root.join("cache"));
    }
}

/// 動いている sway と zz
pub struct Session {
    sway: Option<Child>,
    zz: Option<Child>,
    /// sway の Wayland のソケット
    pub wayland_socket: PathBuf,
    /// sway の IPC のソケット（swaymsg）
    pub ipc_socket: PathBuf,
}

impl Session {
    /// 画面のない sway を起動し、ソケットができるまで待つ。sway の出力は `log` に書く
    pub fn start_sway(
        dirs: &Dirs,
        sway_config: &str,
        lifetime_secs: u64,
        log: &Path,
    ) -> Result<Self, String> {
        let config_path = dirs.root.join("sway.conf");
        fs::write(&config_path, sway_config)
            .map_err(|error| format!("{}: {error}", config_path.display()))?;
        let log_file =
            fs::File::create(log).map_err(|error| format!("{}: {error}", log.display()))?;
        let mut command = Command::new("timeout");
        command
            .args(["--foreground", "--kill-after=3"])
            .arg((lifetime_secs + LIFETIME_MARGIN_SECS).to_string())
            .args(["sway", "--config"])
            .arg(&config_path)
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .current_dir(&dirs.home)
            .stdin(Stdio::null())
            .stdout(log_file.try_clone().map_err(|error| error.to_string())?)
            .stderr(log_file);
        dirs.apply_env(&mut command);
        let sway = command
            .spawn()
            .map_err(|error| format!("sway: {error} (run inside `nix develop`)"))?;
        let mut session = Self {
            sway: Some(sway),
            zz: None,
            wayland_socket: PathBuf::new(),
            ipc_socket: PathBuf::new(),
        };
        let started = Instant::now();
        loop {
            if let Some(status) = session
                .sway
                .as_mut()
                .and_then(|sway| sway.try_wait().ok().flatten())
            {
                return Err(format!(
                    "sway exited at startup ({status}); see {}",
                    log.display()
                ));
            }
            // `wayland-1` と `wayland-1.lock`、`sway-ipc.<uid>.<pid>.sock`
            if let (Some(wayland), Some(ipc)) = (
                find_in(&dirs.runtime, |name| {
                    name.starts_with("wayland-") && has_extension(name, None)
                }),
                find_in(&dirs.runtime, |name| {
                    name.starts_with("sway-ipc.") && has_extension(name, Some("sock"))
                }),
            ) {
                session.wayland_socket = wayland;
                session.ipc_socket = ipc;
                return Ok(session);
            }
            if started.elapsed() > SOCKET_WAIT {
                return Err(format!(
                    "sway did not open its sockets; see {}",
                    log.display()
                ));
            }
            sleep(Duration::from_millis(50));
        }
    }

    /// zz を起動する（作業フォルダで。出力は `log` に書く）
    pub fn start_zz(
        &mut self,
        dirs: &Dirs,
        binary: &Path,
        args: &[String],
        log_level: &str,
        log: &Path,
    ) -> Result<(), String> {
        let log_file =
            fs::File::create(log).map_err(|error| format!("{}: {error}", log.display()))?;
        let socket_name = self
            .wayland_socket
            .file_name()
            .ok_or("no wayland socket")?
            .to_owned();
        let mut command = Command::new(binary);
        command
            .args(args)
            .current_dir(&dirs.work)
            .stdin(Stdio::null())
            .stdout(log_file.try_clone().map_err(|error| error.to_string())?)
            .stderr(log_file);
        dirs.apply_env(&mut command);
        command
            .env("WAYLAND_DISPLAY", socket_name)
            .env("ZZ_LOG", log_level);
        self.zz = Some(
            command
                .spawn()
                .map_err(|error| format!("{}: {error}", binary.display()))?,
        );
        Ok(())
    }

    /// zz がもう終わっていれば、その終わり方
    pub fn zz_exited(&mut self) -> Option<String> {
        let zz = self.zz.as_mut()?;
        zz.try_wait()
            .ok()
            .flatten()
            .map(|status| status.to_string())
    }

    /// `swaymsg` に命令を送り、出力を返す
    pub fn swaymsg(&self, args: &[&str]) -> Result<String, String> {
        let output = Command::new("swaymsg")
            .arg("--socket")
            .arg(&self.ipc_socket)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("swaymsg: {error}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            Ok(stdout)
        } else {
            Err(format!(
                "swaymsg {}: {}{}",
                args.join(" "),
                stdout.trim(),
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    /// zz と sway を止める（zz から。PID に TERM を送り、止まらなければ KILL）
    pub fn stop(&mut self) {
        if let Some(zz) = self.zz.take() {
            stop_child(zz);
        }
        if let Some(sway) = self.sway.take() {
            stop_child(sway);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 子のプロセスを PID で止める。`timeout` の下の sway は、`timeout` が TERM を sway へ渡し、
/// 止まらなければ `--kill-after` で KILL する
fn stop_child(mut child: Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    let _ = Command::new("kill")
        .args(["-s", "TERM", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let started = Instant::now();
    while started.elapsed() < STOP_WAIT {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// フォルダの中で、名前が `matches` に合う最初のもの
fn find_in(dir: &Path, matches: impl Fn(&str) -> bool) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .find(|entry| entry.file_name().to_str().is_some_and(&matches))
        .map(|entry| entry.path())
}

/// ファイル名の拡張子が `extension` か（`None` なら拡張子がないこと）
fn has_extension(name: &str, extension: Option<&str>) -> bool {
    Path::new(name).extension().and_then(|found| found.to_str()) == extension
}

/// 権限を変える
pub fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// フォルダを消す（なければ何もしない。読み取り専用のファイルも、フォルダに書ければ消せる）
pub fn remove_dir(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}
