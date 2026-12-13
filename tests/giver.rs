//! 端末の `zz` を渡し役として起こすテスト（2 つのプロセス。macOS と Linux）。
//!
//! テストが偽の受け口（ソケット）を先に開き、本物の `zz` を起こして、届いた 1 行・返事ごとの終了コード・`--wait` が
//! `closed` まで戻らないことを確かめる。渡し役は、ログ・セッション・使用回数に触れる前に終わる（動いている zz の
//! ログを送ってしまわないため）ので、一時の HOME に `logs/`・`session/`・`usage*.toml` ができないことも見る。
//!
//! 利用者の受け口・ログ・セッションには触らない: HOME と XDG の各フォルダ（macOS はデータのフォルダも HOME から
//! 決まる）を一時フォルダへ向け、ほかの環境変数は渡さない（Linux では画面にもつながらない）。渡し役が受け口に
//! つながらないと本物のウインドウが出てしまうので、受け口を必ず先に開き、どの `zz` も期限（[`LIMIT`]）で殺す。
//! 標準入力は端末でないので、端末から離す道には入らない。

#![expect(
    clippy::disallowed_methods,
    reason = "テスト（一時フォルダに受け口を作る）"
)]

use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// 調べる `zz`（このテストと同じビルド）
const ZZ: &str = env!("CARGO_BIN_EXE_zz");

/// どの `zz` も、これを過ぎたら殺す
const LIMIT: Duration = Duration::from_secs(10);

/// 受け口のソケットの名前（`zz` と同じビルドなので、開発のビルドかどうかも同じ）
const SOCKET: &str = if cfg!(debug_assertions) {
    "zz.dev.sock"
} else {
    "zz.sock"
};

/// 一時の HOME と XDG の各フォルダ・今のフォルダ（終わったら消す）。ソケットのパスは macOS で 104 バイトまで
/// なので、短い名前にする
struct Home {
    root: PathBuf,
}

impl Home {
    fn new(name: &str) -> Self {
        let base = if Path::new("/tmp").is_dir() {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        let root = base.join(format!("zzg{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["home", "run", "data", "config", "work"] {
            std::fs::create_dir_all(root.join(dir)).expect("the folder is made");
        }
        Self { root }
    }

    /// 受け口のフォルダ（`zz` の `paths::runtime_dir` と同じ決め方）
    fn socket_dir(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.root
                .join("home")
                .join("Library")
                .join("Application Support")
                .join("zz")
        } else {
            self.root.join("run").join("zz")
        }
    }

    /// 偽の受け口を開く（`zz` を起こす前に）
    fn listen(&self) -> UnixListener {
        let dir = self.socket_dir();
        std::fs::create_dir_all(&dir).expect("the folder is made");
        let listener = UnixListener::bind(dir.join(SOCKET)).expect("the socket is made");
        listener
            .set_nonblocking(true)
            .expect("the listener does not block");
        listener
    }

    /// 今のフォルダ（`zz` が見る形。macOS の `/tmp` は `/private/tmp` へのリンク）
    fn work(&self) -> PathBuf {
        std::fs::canonicalize(self.root.join("work")).expect("the folder exists")
    }

    /// `zz` を起こす（期限で殺す）
    fn zz(&self, arguments: &[&str]) -> Zz {
        let child = Command::new(ZZ)
            .args(arguments)
            .current_dir(self.root.join("work"))
            .env_clear()
            .env("HOME", self.root.join("home"))
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("zz starts");
        Zz {
            child,
            deadline: Instant::now() + LIMIT,
        }
    }

    /// `zz` がログ・セッション・使用回数のどれにも触れていない（セッションは、開発のビルドの名前・持ち主の錠
    /// `session.lock` も拾うよう、名前の頭で見る）
    fn assert_untouched(&self) {
        let mut found = Vec::new();
        let mut pending = vec![self.root.clone()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).expect("the folder is readable") {
                let path = entry.expect("the entry is readable").path();
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default()
                    .to_string();
                if ["logs", "config.toml"].contains(&name.as_str())
                    || name.starts_with("session")
                    || name.starts_with("usage")
                {
                    found.push(path.clone());
                }
                if path.is_dir() {
                    pending.push(path);
                }
            }
        }
        assert_eq!(found, Vec::<PathBuf>::new());
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 起こした `zz`。落ちたテストでも、捨てるときに殺す
struct Zz {
    child: Child,
    deadline: Instant,
}

impl Zz {
    /// 偽の受け口につながるのを待つ（期限まで。先に終わったらそこで止める）
    fn accept(&mut self, listener: &UnixListener) -> UnixStream {
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    // macOS では受けたストリームが受け口の「待たない」を引き継ぐ
                    stream.set_nonblocking(false).expect("the stream blocks");
                    stream
                        .set_read_timeout(Some(LIMIT))
                        .expect("the stream has a timeout");
                    return stream;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    let ended = self.child.try_wait().expect("zz is still known");
                    assert!(ended.is_none(), "zz ended without connecting: {ended:?}");
                    assert!(
                        Instant::now() < self.deadline,
                        "zz did not connect within {LIMIT:?}"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => unreachable!("the listener fails: {error}"),
            }
        }
    }

    /// 終わるのを待つ（期限まで）。終了の状態と、標準エラーに出した文
    fn finish(&mut self) -> (ExitStatus, String) {
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("zz is still known") {
                break status;
            }
            assert!(
                Instant::now() < self.deadline,
                "zz did not end within {LIMIT:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            pipe.read_to_string(&mut stderr)
                .expect("the error output is readable");
        }
        (status, stderr)
    }

    /// まだ動いているか
    fn is_running(&mut self) -> bool {
        self.child.try_wait().expect("zz is still known").is_none()
    }
}

impl Drop for Zz {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 渡し役が書いた 1 行
fn read_line(stream: &UnixStream) -> String {
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .expect("zz writes a line");
    line
}

fn reply(mut stream: &UnixStream, line: &str) {
    stream
        .write_all(line.as_bytes())
        .expect("the reply is written");
}

#[test]
fn the_files_are_handed_to_the_running_zz_and_the_giver_ends() {
    let home = Home::new("give");
    let listener = home.listen();
    let mut zz = home.zz(&["--foreground", "a.txt", "+3", "b.txt", "/x/c.txt:2"]);
    let stream = zz.accept(&listener);
    let work = home.work();
    assert_eq!(
        read_line(&stream),
        format!(
            "zz-handoff 1 nowait name {work}/a.txt line:3 {work}/b.txt name /x/c.txt:2\n",
            work = work.display()
        )
    );
    reply(&stream, "ok\n");
    let (status, stderr) = zz.finish();
    assert_eq!(status.code(), Some(0), "{stderr}");
    assert_eq!(stderr, "");
    home.assert_untouched();
}

/// 引数なしの `zz` は、前に出すだけの頼みを渡す
#[test]
fn without_arguments_the_running_zz_is_only_asked_to_come_forward() {
    let home = Home::new("front");
    let listener = home.listen();
    let mut zz = home.zz(&[]);
    let stream = zz.accept(&listener);
    assert_eq!(read_line(&stream), "zz-handoff 1 nowait\n");
    reply(&stream, "ok\n");
    assert_eq!(zz.finish().0.code(), Some(0));
    home.assert_untouched();
}

/// 断られた・返事がないときは、わけを英語で 1 行出して 1 で終わる
#[test]
fn a_refusal_or_no_answer_ends_with_one() {
    for (answer, said) in [
        (Some("refused\n"), "refused"),
        (Some("what\n"), "did not answer"),
        (None, "did not answer"),
    ] {
        let home = Home::new("refuse");
        let listener = home.listen();
        let mut zz = home.zz(&["a.txt"]);
        let stream = zz.accept(&listener);
        read_line(&stream);
        match answer {
            Some(answer) => reply(&stream, answer),
            None => drop(stream),
        }
        let (status, stderr) = zz.finish();
        assert_eq!(status.code(), Some(1), "{answer:?}");
        assert!(
            stderr.starts_with("zz: ") && stderr.contains(said) && stderr.lines().count() == 1,
            "{stderr}"
        );
        home.assert_untouched();
    }
}

/// `--wait` は、`ok` のあとも `closed` が来るまで戻らない
#[test]
fn wait_returns_only_after_the_tabs_are_closed() {
    let home = Home::new("wait");
    let listener = home.listen();
    let mut zz = home.zz(&["--wait", "a.txt"]);
    let stream = zz.accept(&listener);
    assert_eq!(
        read_line(&stream),
        format!("zz-handoff 1 wait name {}/a.txt\n", home.work().display())
    );
    reply(&stream, "ok\n");
    std::thread::sleep(Duration::from_millis(500));
    assert!(zz.is_running(), "zz waits until the tabs are closed");
    reply(&stream, "closed\n");
    let (status, stderr) = zz.finish();
    assert_eq!(status.code(), Some(0), "{stderr}");
    home.assert_untouched();
}

/// `--wait` で、1 つも開けなかった・閉じる前に zz が落ちたら、1 で終わる
#[test]
fn wait_ends_with_one_when_nothing_opened_or_the_zz_went_away() {
    for (answer, said) in [
        (Some("unopened\n"), "could not open"),
        (None, "quit before"),
    ] {
        let home = Home::new("cut");
        let listener = home.listen();
        let mut zz = home.zz(&["-w", "a.txt"]);
        let stream = zz.accept(&listener);
        read_line(&stream);
        reply(&stream, "ok\n");
        match answer {
            Some(answer) => reply(&stream, answer),
            None => drop(stream),
        }
        let (status, stderr) = zz.finish();
        assert_eq!(status.code(), Some(1), "{answer:?}");
        assert!(stderr.contains(said), "{stderr}");
        home.assert_untouched();
    }
}

/// 待つファイルのない `--wait` は使い方の誤り（受け口にもつながらない）
#[test]
fn wait_without_a_file_is_a_usage_error() {
    let home = Home::new("usage");
    let listener = home.listen();
    let mut zz = home.zz(&["--wait"]);
    let (status, stderr) = zz.finish();
    assert_eq!(status.code(), Some(2));
    assert!(stderr.starts_with("zz: --wait needs a file"), "{stderr}");
    assert!(
        listener
            .accept()
            .is_err_and(|error| error.kind() == ErrorKind::WouldBlock),
        "zz did not connect"
    );
    home.assert_untouched();
}
