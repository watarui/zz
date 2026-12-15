//! 渡し役と受け口を、本物のソケットでつなぐテスト（一時フォルダ。利用者の受け口には触らない。macOS と Linux）。

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use zz_core::cli::Place;
use zz_core::cli::handoff::HandedFile;
use zz_core::layering::{code_only, paths, without_test_items};

use super::listen::{Answer, Arrival, Claim, Listening};
use super::*;

/// 受けた頼みが届くのを待つ時間の上限
const ARRIVAL: Duration = Duration::from_secs(10);

/// 一時の受け口のフォルダ（終わったら消す）。ソケットのパスは macOS で 104 バイトまでなので、短い名前にする
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let base = if Path::new("/tmp").is_dir() {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        let dir = base.join(format!("zzh{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// ウインドウが受けた頼みと、その返事の口
type Taken = (Handoff, Answer);

/// 受け口を開き、ウインドウと同じく届いた頼みを受けて（`ok` を返して）、受けた頼みを受け取る口と一緒に返す
fn listen(dir: &Path) -> (Claim, mpsc::Receiver<Taken>) {
    let (sender, receiver) = mpsc::channel();
    let listening = Claim::take(dir, move |arrival: Arrival| {
        if let Some(taken) = arrival.accept() {
            let _ = sender.send(taken);
        }
    });
    let Listening::Open(claim) = listening else {
        unreachable!("the folder is free to listen in: {}", dir.display());
    };
    (claim, receiver)
}

fn handoff(wait: Wait, names: &[&str]) -> Handoff {
    Handoff {
        wait,
        files: names
            .iter()
            .map(|name| HandedFile {
                path: PathBuf::from(name).into(),
                place: Place::FromName,
            })
            .collect(),
    }
}

/// 受け口に 1 行書いて、返事の 1 行を読む（渡し役を通さない）
fn send_raw(dir: &Path, line: &[u8]) -> String {
    let mut stream = UnixStream::connect(dir.join(SOCKET)).expect("the listener is open");
    stream.write_all(line).expect("the line is written");
    let mut reply = String::new();
    BufReader::new(&stream)
        .read_line(&mut reply)
        .expect("a reply comes");
    reply
}

#[test]
fn a_handoff_reaches_the_listener_and_the_giver_ends() {
    let folder = Folder::new("give");
    let (claim, arrivals) = listen(&folder.0);
    let sent = handoff(Wait::No, &["/w/a b.txt", "/w/c.rs:3"]);
    assert_eq!(deliver(&folder.0, &sent), Ok(Given::Done));
    let (received, _) = arrivals.recv_timeout(ARRIVAL).expect("the handoff arrives");
    assert_eq!(received, sent);
    // 引数なしの `zz` は、前に出すだけの頼み
    let empty = handoff(Wait::No, &[]);
    assert_eq!(deliver(&folder.0, &empty), Ok(Given::Done));
    let (received, _) = arrivals.recv_timeout(ARRIVAL).expect("the handoff arrives");
    assert_eq!(received, empty);
    claim.release();
    assert!(!folder.0.join(SOCKET).exists());
}

/// 届いた頼みを受けるウインドウがなければ（終了の途中で、頼みを受けずに捨てる）、`ok` を返さない。渡し役は
/// 返事がないとして、終了コード 1 で終わる
#[test]
fn a_handoff_no_window_takes_is_not_answered_ok() {
    let folder = Folder::new("gone");
    let Listening::Open(_claim) = Claim::take(&folder.0, drop) else {
        unreachable!("the folder is free to listen in");
    };
    for wait in [Wait::No, Wait::UntilClosed] {
        assert_eq!(
            deliver(&folder.0, &handoff(wait, &["/w/a"])),
            Ok(Given::Failed(Failure::NoAnswer)),
            "{wait:?}"
        );
    }
}

/// 受け口がなければ渡さない（ソケットのファイルが残っていても、つながらない）
#[test]
fn without_a_listener_nothing_is_delivered() {
    let folder = Folder::new("none");
    let sent = handoff(Wait::No, &["/w/a"]);
    assert_eq!(deliver(&folder.0, &sent), Err(NoListener));
    std::fs::create_dir_all(&folder.0).expect("the folder is made");
    drop(UnixListener::bind(folder.0.join(SOCKET)).expect("a socket is made"));
    assert!(folder.0.join(SOCKET).exists());
    assert_eq!(deliver_after_close(&folder.0, &sent), Err(NoListener));
}

/// 受け口のソケットを閉じた直後に渡す（[`deliver`]）。返事がないと答えたら、2 秒まで、10 ms ごとに渡し直す。
///
/// ソケットは、開いた記述子が全部閉じるまで受け口のまま残る。同じプロセスのほかのテストのスレッドが子プロセスを
/// 作ると、子は、作られたときに開いていた記述子を、exec するまで持つ（close-on-exec を付けた記述子も、exec までは
/// 閉じない）。その間に受け口を閉じても、渡し役はつながる。だれも受けないので、子が exec して記述子を閉じると切れて、
/// 渡し役は返事がないとして終わる（[`ACCEPT_LIMIT`] までは待たない）。本番の受け口は、プロセスが終わるまで閉じず、
/// 終了するときはソケットのファイルを先に消す
fn deliver_after_close(dir: &Path, handoff: &Handoff) -> Result<Given, NoListener> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let given = deliver(dir, handoff);
        if given != Ok(Given::Failed(Failure::NoAnswer)) || Instant::now() >= deadline {
            return given;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `wait` の頼みは、返事の 1 行（`closed` / `unopened`）まで戻らない。返事の口を捨てたら、切れたとして 1
#[test]
fn a_waiting_giver_returns_with_the_answer() {
    let folder = Folder::new("wait");
    let (_claim, arrivals) = listen(&folder.0);
    for (outcome, expected) in [
        (Some(WaitOutcome::Closed), Given::Done),
        (
            Some(WaitOutcome::Unopened),
            Given::Failed(Failure::Unopened),
        ),
        (None, Given::Failed(Failure::Cut)),
    ] {
        let dir = folder.0.clone();
        let giver =
            std::thread::spawn(move || deliver(&dir, &handoff(Wait::UntilClosed, &["/w/a"])));
        let (received, answer) = arrivals.recv_timeout(ARRIVAL).expect("the handoff arrives");
        assert_eq!(received.wait, Wait::UntilClosed);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!giver.is_finished(), "the giver waits for {outcome:?}");
        match outcome {
            Some(outcome) => answer.send(outcome),
            None => drop(answer),
        }
        assert_eq!(giver.join().expect("the giver ends"), Ok(expected));
    }
}

/// 受け口が `ok` のすぐあとに返事を書いて切っても（開けないファイルの `unopened` など）、渡し役は返事を読む。
/// macOS は、相手が切ったソケットの期限を変えようとすると `EINVAL` を返す（読むのはできる）
#[test]
fn an_answer_right_after_ok_is_read_even_if_the_listener_hangs_up() {
    let folder = Folder::new("quick");
    let Listening::Open(_claim) = Claim::take(&folder.0, |arrival: Arrival| {
        if let Some((_, answer)) = arrival.accept() {
            answer.send(WaitOutcome::Unopened);
        }
    }) else {
        unreachable!("the folder is free to listen in");
    };
    for _ in 0..50 {
        assert_eq!(
            deliver(&folder.0, &handoff(Wait::UntilClosed, &["/w/a"])),
            Ok(Given::Failed(Failure::Unopened))
        );
    }
}

/// 版の違う頼み・壊れた行は `refused` を返して切り、受け口は次の頼みを待ち続ける
#[test]
fn another_version_and_broken_lines_are_refused_and_the_listener_goes_on() {
    let folder = Folder::new("refuse");
    let (_claim, arrivals) = listen(&folder.0);
    assert_eq!(send_raw(&folder.0, b"zz-handoff 2 nowait\n"), "refused\n");
    assert_eq!(send_raw(&folder.0, b"hello\n"), "refused\n");
    assert_eq!(
        send_raw(&folder.0, b"zz-handoff 1 nowait name /w/a%zz\n"),
        "refused\n"
    );
    // 1 行が長すぎる
    let mut long = b"zz-handoff 1 nowait name /".to_vec();
    long.resize(listen::LINE_LIMIT + 10, b'a');
    long.push(b'\n');
    assert_eq!(send_raw(&folder.0, &long), "refused\n");
    // 何も書かずに黙っている相手は、待つ時間を過ぎたら断る
    let silent = UnixStream::connect(folder.0.join(SOCKET)).expect("the listener is open");
    let mut reply = String::new();
    BufReader::new(&silent)
        .read_line(&mut reply)
        .expect("a reply comes");
    assert_eq!(reply, "refused\n");
    // つないですぐ切る相手も断って、次を待つ
    drop(UnixStream::connect(folder.0.join(SOCKET)).expect("the listener is open"));
    assert_eq!(
        send_raw(&folder.0, b"zz-handoff 1 nowait name /w/a\n"),
        "ok\n"
    );
    let (received, _) = arrivals.recv_timeout(ARRIVAL).expect("the handoff arrives");
    assert_eq!(received, handoff(Wait::No, &["/w/a"]));
    assert!(arrivals.try_recv().is_err(), "nothing else arrived");
}

#[test]
fn the_giver_reports_a_refusal() {
    let folder = Folder::new("old");
    std::fs::create_dir_all(&folder.0).expect("the folder is made");
    // 違う版の zz の受け口（何を受けても断る）
    let listener = UnixListener::bind(folder.0.join(SOCKET)).expect("a socket is made");
    let old = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("the giver connects");
        let mut line = Vec::new();
        BufReader::new(&stream)
            .read_until(b'\n', &mut line)
            .expect("a line comes");
        (&stream)
            .write_all(b"refused\n")
            .expect("the reply is written");
        line
    });
    let sent = handoff(Wait::UntilClosed, &["/w/a"]);
    assert_eq!(
        deliver(&folder.0, &sent),
        Ok(Given::Failed(Failure::Refused))
    );
    assert_eq!(
        old.join().expect("the listener ends"),
        handoff::encode(&sent)
    );
}

/// 前の持ち主が落ちて残したソケットの上に、次の持ち主が開き直す
#[test]
fn a_stale_socket_is_replaced() {
    let folder = Folder::new("stale");
    std::fs::create_dir_all(&folder.0).expect("the folder is made");
    drop(UnixListener::bind(folder.0.join(SOCKET)).expect("a socket is made"));
    let (_claim, arrivals) = listen(&folder.0);
    assert_eq!(
        deliver(&folder.0, &handoff(Wait::No, &["/w/a"])),
        Ok(Given::Done)
    );
    assert!(arrivals.recv_timeout(ARRIVAL).is_ok());
}

/// `lock` を取り合って負けたほうは開かない（持ち主の受け口はそのまま）。負けたほうは持ち主に渡し直す
#[test]
fn the_loser_of_the_lock_does_not_listen() {
    let folder = Folder::new("race");
    let (_claim, arrivals) = listen(&folder.0);
    let second = Claim::take(&folder.0, |_| {
        unreachable!("the second listener receives nothing")
    });
    assert!(matches!(second, Listening::Held));
    let sent = handoff(Wait::No, &["/w/a"]);
    assert_eq!(
        deliver_within(&folder.0, &sent, RACE_LIMIT),
        Ok(Given::Done)
    );
    assert_eq!(
        arrivals.recv_timeout(ARRIVAL).map(|(received, _)| received),
        Ok(sent)
    );
}

/// 受け口が開くまで待って渡す（同時に起動して負けたとき・離した子が開くまで）。開かなければあきらめる
#[test]
fn deliver_within_waits_for_the_listener_to_open() {
    let folder = Folder::new("late");
    let sent = handoff(Wait::No, &["/w/a"]);
    assert_eq!(
        deliver_within(&folder.0, &sent, Duration::from_millis(100)),
        Err(NoListener)
    );
    let dir = folder.0.clone();
    let opener = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        listen(&dir)
    });
    assert_eq!(
        deliver_within(&folder.0, &sent, Duration::from_secs(10)),
        Ok(Given::Done)
    );
    let (_claim, arrivals) = opener.join().expect("the listener opens");
    assert!(arrivals.recv_timeout(ARRIVAL).is_ok());
}

/// 端末から離した zz を起こしたあと: 待たない頼みはつながずに終わる。`wait` の頼みは、その zz が受け口を開くのを
/// 待って渡し直し、閉じた返事で終わる
#[test]
fn after_detaching_only_a_wait_is_handed_again() {
    let folder = Folder::new("follow");
    assert_eq!(
        follow(&folder.0, &handoff(Wait::No, &["/w/a"])),
        Given::Done
    );
    let dir = folder.0.clone();
    let opener = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let (claim, arrivals) = listen(&dir);
        let (received, answer) = arrivals.recv_timeout(ARRIVAL).expect("the wait arrives");
        answer.send(WaitOutcome::Closed);
        (claim, received)
    });
    let sent = handoff(Wait::UntilClosed, &["/w/a"]);
    assert_eq!(follow(&folder.0, &sent), Given::Done);
    let (_claim, received) = opener.join().expect("the listener opens");
    assert_eq!(received, sent);
}

/// 受け口のフォルダは本人だけが入れ、ソケットは本人だけがつなげる
#[test]
fn the_socket_is_only_for_its_owner() {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = Folder::new("mode");
    let (_claim, _arrivals) = listen(&folder.0);
    let mode = |path: &Path| {
        std::fs::metadata(path)
            .expect("it exists")
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode(&folder.0), 0o700);
    assert_eq!(mode(&folder.0.join(SOCKET)), 0o600);
}

/// 受けると `ok` を書き、`wait` の頼みの返事はそのあとに 1 行書く。`ok` を書けなければ、受けない（開かない）
#[test]
fn accepting_writes_ok_before_the_answer() {
    let (sender, replies) = mpsc::channel();
    let answer = Answer::new(move |reply| {
        let _ = sender.send(reply);
        Ok(())
    });
    let sent = handoff(Wait::UntilClosed, &["/w/a"]);
    let (received, answer) = Arrival::new(sent.clone(), answer)
        .accept()
        .expect("the ok is written");
    assert_eq!(received, sent);
    answer.send(WaitOutcome::Closed);
    assert_eq!(
        replies.try_iter().collect::<Vec<_>>(),
        [Reply::Accepted, Reply::Done(WaitOutcome::Closed)]
    );
    let unwritable = Answer::new(|_| Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)));
    assert!(Arrival::new(sent, unwritable).accept().is_none());
}

/// 渡し役（このファイル）は、ログ・GPUI・smol を使わず、使う crate のモジュールは `paths` と Core の `cli` だけ
#[test]
fn the_giver_uses_only_std_the_cli_and_paths() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/handoff.rs");
    let source = std::fs::read_to_string(&file).expect("the giver's source is readable");
    let code = without_test_items(&code_only(&source));
    let mut found = Vec::new();
    for path in paths(&code) {
        let segments: Vec<&str> = path.segments.iter().map(String::as_str).collect();
        let allowed = match segments.as_slice() {
            ["gpui_kit" | "gpui" | "smol" | "log", ..] => false,
            ["crate", module, ..] => *module == "paths",
            ["zz_core", module, ..] => *module == "cli",
            _ => true,
        };
        if !allowed {
            found.push(format!("{}: {}", path.line, segments.join("::")));
        }
    }
    assert_eq!(found, Vec::<String>::new());
    for word in ["log::", "logger", "instrument", "gpui", "smol"] {
        assert!(!code.contains(word), "{word}");
    }
}
