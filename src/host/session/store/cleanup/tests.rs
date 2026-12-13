//! 古い残りものの片付け: どれを消すかの決まり（時刻を受ける純粋関数）と、データフォルダでの片付け。

use std::fs::{File, FileTimes};
use std::time::UNIX_EPOCH;

use super::*;
use crate::host::session::TEXT_FOLDER;

const DAY: Duration = Duration::from_hours(24);

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_123)
}

/// 最後に変わってから `age` たった候補
fn aged(kind: Kind, age: Duration) -> Leftover {
    Leftover {
        path: PathBuf::from("/data/x"),
        kind,
        times: vec![now() - age],
    }
}

fn kept(name: &str) -> Kind {
    Kind::Kept {
        name: name.to_string(),
    }
}

fn names(names: &[&str]) -> References {
    References::Known(names.iter().map(|name| (*name).to_string()).collect())
}

/// 指されていないものは、最後に変わってから 30 日を超えたら消す（29 日・ちょうど 30 日は残す）
#[test]
fn leftovers_are_removed_after_30_days() {
    let none = names(&[]);
    for kind in [Kind::BrokenIndex, kept("o/1-1.txt")] {
        let expired = |age| aged(kind.clone(), age).expired(&none, now());
        assert!(!expired(DAY * 29), "{kind:?}");
        assert!(!expired(DAY * 30), "{kind:?}");
        assert!(expired(DAY * 30 + Duration::from_secs(1)), "{kind:?}");
        assert!(expired(DAY * 31), "{kind:?}");
    }
}

/// 今の `session.json`（と残っている `session.json.broken`）が指すものは、古くても残す
#[test]
fn referenced_leftovers_are_kept_however_old() {
    let referenced = names(&["o/1-1.txt"]);
    let old = DAY * 365;
    assert!(!aged(kept("o/1-1.txt"), old).expired(&referenced, now()));
    assert!(aged(kept("o/2-1.txt"), old).expired(&referenced, now()));
    // `session.json.broken` そのものは何にも指されない
    assert!(aged(Kind::BrokenIndex, old).expired(&referenced, now()));
}

/// どの本文を指すか分からない（`session.json.broken` から本文の名前を読めなかった）ときは、古くても本文を消さない。
/// `session.json.broken` そのものは古ければ消す（消したあとの片付けでは、ほかの決まりで本文も消える）
#[test]
fn unknown_references_keep_every_text_but_not_the_broken_index() {
    let old = DAY * 365;
    assert!(!aged(kept("o/1-1.txt"), old).expired(&References::Unknown, now()));
    assert!(aged(Kind::BrokenIndex, old).expired(&References::Unknown, now()));
}

/// 時計が戻った（最後に変わった時刻が今より先）ものは古くない
#[test]
fn a_time_in_the_future_is_not_old() {
    let mut leftover = aged(Kind::BrokenIndex, DAY);
    leftover.times = vec![now() + DAY * 365];
    assert!(!leftover.expired(&names(&[]), now()));
}

/// 古さは、時刻の組（更新時刻・名前を付け替えた時刻・入っているフォルダの時刻）のいちばん新しいもので数える。
/// 時刻が 1 つも分からなければ古くない
#[test]
fn the_newest_time_counts() {
    let none = names(&[]);
    let with_times = |times: &[Duration]| Leftover {
        path: PathBuf::from("/data/x"),
        kind: kept("o/1-1.txt"),
        times: times.iter().map(|&age| now() - age).collect(),
    };
    // 古い更新時刻のまま、きのう移した
    assert!(!with_times(&[DAY * 365, DAY]).expired(&none, now()));
    assert!(!with_times(&[DAY, DAY * 365]).expired(&none, now()));
    assert!(with_times(&[DAY * 365, DAY * 31]).expired(&none, now()));
    assert!(!with_times(&[DAY * 365, DAY * 31, DAY * 29]).expired(&none, now()));
    assert!(!with_times(&[]).expired(&none, now()));
}

// MARK: データフォルダで

/// テストごとの空のデータフォルダ
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zz-cleanup-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `now` に、データフォルダ `dir` の古い残りものを片付ける（持ち主の置き場が渡すのと同じ証で）
fn clean_up_at(dir: &Path, now: SystemTime) -> usize {
    clean_up(&Permit::new(dir, Temporaries::RemoveOthers), now)
}

/// ファイルかフォルダ `path` の更新時刻を `at` にする（ctime は今になる）
fn set_modified(path: &Path, at: SystemTime) {
    let file = File::open(path).unwrap();
    file.set_times(FileTimes::new().set_modified(at)).unwrap();
}

/// ファイルかフォルダ `path` の更新時刻を、今から `age` 前にする（ctime は今になる）
fn set_age(path: &Path, age: Duration) {
    set_modified(path, SystemTime::now() - age);
}

/// `path` に `text` を書いて、更新時刻を今から `age` 前にする（ctime は今になる）
fn write_aged(path: &Path, text: &str, age: Duration) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    set_age(path, age);
}

/// 本文のファイル `files` を指す、今の版の `session.json` の中身
fn index_naming(files: &[&str]) -> String {
    let tabs: Vec<String> = files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            format!(
                r#"{{"id":"{:x}","text":{{"file":"{file}","len":1}}}}"#,
                index + 1
            )
        })
        .collect();
    format!(
        r#"{{"version":{},"tabs":[{}]}}"#,
        crate::host::session::VERSION,
        tabs.join(",")
    )
}

/// 片付けるのは、移して残したもののうち、古くて指されていないものだけ。指されているもの・新しいものは残す。
/// 消した `session.json.broken` が指していた本文は、次の片付けで消える。`session/` の下（前の起動の持ち分）には
/// 触らない（書き出しのたびに、持ち主が片付ける）
///
/// ファイルの ctime は作った今なので、片付けの「今」を 31 日先にして古くする。新しいものは、更新時刻を 2 日先にする
#[test]
fn only_old_and_unreferenced_leftovers_are_removed() {
    let dir = temp_dir("old");
    let (year, soon) = (DAY * 365, SystemTime::now() + DAY * 2);
    let later = SystemTime::now() + DAY * 31;
    let texts = dir.join(TEXT_FOLDER);
    let kept = dir.join(BROKEN_FOLDER);
    std::fs::write(dir.join(FILE_NAME), index_naming(&["k/3-1.txt"])).unwrap();
    write_aged(
        &broken_path(&dir.join(FILE_NAME)),
        &index_naming(&["b/2-1.txt"]),
        year,
    );
    // session.broken/ の中身（古い・指されている・新しい・入っているフォルダが新しい）
    write_aged(&kept.join("x/1-1.txt"), "x", year);
    write_aged(&kept.join("x/lock"), "", year);
    write_aged(&kept.join("b/2-1.txt"), "x", year);
    write_aged(&kept.join("k/3-1.txt"), "x", year);
    write_aged(&kept.join("y/1-1.txt"), "x", year);
    set_modified(&kept.join("y/1-1.txt"), soon);
    write_aged(&kept.join("z/1-1.txt"), "x", year);
    set_modified(&kept.join("z"), soon);
    // 前の起動の持ち分（古くて、どれも指さない）
    write_aged(&texts.join("lockless/1-1.txt"), "x", year);
    set_age(&texts.join("lockless"), year);

    assert_eq!(clean_up_at(&dir, SystemTime::now() + DAY * 29), 0);
    assert_eq!(clean_up_at(&dir, later), 3);
    assert!(!broken_path(&dir.join(FILE_NAME)).exists());
    assert!(!kept.join("x").exists(), "空になった持ち分も消す");
    assert!(
        kept.join("b/2-1.txt").exists(),
        "消した session.json.broken が指していた"
    );
    assert!(kept.join("k/3-1.txt").exists(), "今の session.json が指す");
    assert!(kept.join("y/1-1.txt").exists(), "新しい");
    assert!(
        kept.join("z/1-1.txt").exists(),
        "入っているフォルダが新しい"
    );
    assert!(
        texts.join("lockless/1-1.txt").exists(),
        "session/ には触らない"
    );

    // 次の片付けでは、指すものがなくなった本文も消す
    assert_eq!(clean_up_at(&dir, later), 1);
    assert!(!kept.join("b").exists());
    assert!(kept.join("k/3-1.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 古い更新時刻のまま移されたもの（印を付けない前の版の zz・印を付けられないファイルシステム）も、移した直後には
/// 消さない（名前を付け替えた時刻も、最後に変わった時刻として数える）
#[test]
fn what_was_just_moved_with_an_old_time_is_not_removed() {
    let dir = temp_dir("moved");
    let year = DAY * 365;
    // 読めない session.json を移す（更新時刻は古いまま）
    write_aged(&dir.join(FILE_NAME), "{", year);
    std::fs::rename(dir.join(FILE_NAME), broken_path(&dir.join(FILE_NAME))).unwrap();
    // 1 つずつ移した本文
    write_aged(&dir.join("old.txt"), "x", year);
    let kept = dir.join(BROKEN_FOLDER);
    std::fs::create_dir_all(kept.join("o")).unwrap();
    std::fs::rename(dir.join("old.txt"), kept.join("o/1-1.txt")).unwrap();
    // 持ち分ごと移した本文
    write_aged(&dir.join("owner/2-1.txt"), "x", year);
    set_age(&dir.join("owner"), year);
    std::fs::rename(dir.join("owner"), kept.join("p")).unwrap();

    assert_eq!(clean_up_at(&dir, SystemTime::now()), 0);
    assert!(broken_path(&dir.join(FILE_NAME)).exists());
    assert!(kept.join("o/1-1.txt").exists());
    assert!(kept.join("p/2-1.txt").exists());
    // 30 日を超えたあとの片付けで消える。移した `session.json.broken` は JSON でなく、どの本文を指すか分からない
    // ので、先にそれだけを消し、本文は次の片付けで消す
    let later = SystemTime::now() + DAY * 31;
    assert_eq!(clean_up_at(&dir, later), 1);
    assert!(!broken_path(&dir.join(FILE_NAME)).exists());
    assert!(kept.join("o/1-1.txt").exists());
    assert_eq!(clean_up_at(&dir, later), 2);
    assert!(!kept.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `session.broken`・`session`・`session.json.broken` そのものがシンボリックリンクなら、その先には触らない
#[test]
fn symbolic_links_are_not_followed() {
    let dir = temp_dir("links");
    let elsewhere = temp_dir("links-elsewhere");
    write_aged(&elsewhere.join("kept/o/1-1.txt"), "x", DAY);
    write_aged(&elsewhere.join("texts/o/1-1.txt"), "x", DAY);
    write_aged(&elsewhere.join("index"), "{", DAY);
    let link =
        |to: &str, name: &Path| std::os::unix::fs::symlink(elsewhere.join(to), name).unwrap();
    link("kept", &dir.join(BROKEN_FOLDER));
    link("texts", &dir.join(TEXT_FOLDER));
    link("index", &broken_path(&dir.join(FILE_NAME)));
    assert_eq!(clean_up_at(&dir, SystemTime::now() + DAY * 365), 0);
    assert!(elsewhere.join("kept/o/1-1.txt").exists());
    assert!(elsewhere.join("texts/o/1-1.txt").exists());
    assert!(elsewhere.join("index").exists());
    assert!(dir.join(BROKEN_FOLDER).symlink_metadata().is_ok());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&elsewhere);
}

/// `session.json` か `session.json.broken` があるのに読めなければ、どの本文を指すか分からないので、その回は
/// 何も片付けない
#[test]
fn nothing_is_removed_while_an_index_cannot_be_read() {
    let dir = temp_dir("unreadable");
    write_aged(&dir.join(BROKEN_FOLDER).join("o/1-1.txt"), "x", DAY);
    // 読もうとすると失敗する（フォルダ）
    std::fs::create_dir_all(dir.join(FILE_NAME)).unwrap();
    assert_eq!(clean_up_at(&dir, SystemTime::now() + DAY * 365), 0);
    assert!(dir.join(BROKEN_FOLDER).join("o/1-1.txt").exists());
    std::fs::remove_dir(dir.join(FILE_NAME)).unwrap();
    std::fs::create_dir_all(broken_path(&dir.join(FILE_NAME))).unwrap();
    assert_eq!(clean_up_at(&dir, SystemTime::now() + DAY * 365), 0);
    std::fs::remove_dir(broken_path(&dir.join(FILE_NAME))).unwrap();
    assert_eq!(clean_up_at(&dir, SystemTime::now() + DAY * 365), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 書きかけのまま残った `session.json` の一時ファイルの名前を置く（`pid` はプロセスの番号）
fn temporary(dir: &Path, pid: u32, serial: u32) -> PathBuf {
    let path = dir.join(format!("{FILE_NAME}.{pid}.{serial}.tmp"));
    std::fs::write(&path, "{}").unwrap();
    path
}

/// ほかのプロセスの番号（この番号のプロセスが動いていてもいなくても、錠をつかんでいれば終わったものとして扱う）
fn other_pid() -> u32 {
    std::process::id().wrapping_add(1)
}

/// 錠をつかんだ持ち主は、書きかけのまま残った `session.json` の一時ファイルのうち、ほかのプロセスの番号のものを
/// 古さによらず消す。自分の番号のもの・`session.json`・名前の形が違うものは残す
#[test]
fn temporaries_of_other_processes_are_removed() {
    let dir = temp_dir("temporaries");
    std::fs::write(dir.join(FILE_NAME), index_naming(&[])).unwrap();
    let others = [temporary(&dir, other_pid(), 0), temporary(&dir, 1, 7)];
    let own = temporary(&dir, std::process::id(), 2);
    let unlike = [
        dir.join(format!("{FILE_NAME}.abc.0.tmp")),
        dir.join(format!("{FILE_NAME}.1.tmp")),
        dir.join(format!("other.json.{}.0.tmp", other_pid())),
    ];
    for path in &unlike {
        std::fs::write(path, "").unwrap();
    }
    assert_eq!(clean_up_at(&dir, SystemTime::now()), 2);
    for path in &others {
        assert!(!path.exists(), "{path:?}");
    }
    assert!(own.exists());
    assert!(dir.join(FILE_NAME).exists());
    for path in &unlike {
        assert!(path.exists(), "{path:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 守りなしの持ち主（錠を使えない）は、ほかの zz も書いているかもしれないので、一時ファイルを消さない
#[test]
fn an_unlocked_owner_keeps_the_temporaries() {
    let dir = temp_dir("temporaries-unlocked");
    let other = temporary(&dir, other_pid(), 0);
    let permit = Permit::new(&dir, Temporaries::Keep);
    assert_eq!(clean_up(&permit, SystemTime::now()), 0);
    assert!(other.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一時ファイルの名前から、書いたプロセスの番号を読む（形が違えば `None`）
#[test]
fn the_writer_of_a_temporary_is_read_from_its_name() {
    assert_eq!(temporary_writer(&format!("{FILE_NAME}.42.0.tmp")), Some(42));
    assert_eq!(
        temporary_writer(&format!("{FILE_NAME}.42.10.tmp")),
        Some(42)
    );
    assert_eq!(temporary_writer(&format!("{FILE_NAME}.42.x.tmp")), None);
    assert_eq!(temporary_writer(&format!("{FILE_NAME}.42.tmp")), None);
    assert_eq!(temporary_writer(&format!("{FILE_NAME}.42.0")), None);
    assert_eq!(temporary_writer(FILE_NAME), None);
    assert_eq!(temporary_writer("other.json.42.0.tmp"), None);
}

/// 何もないデータフォルダ（初めての起動）でも何もしない
#[test]
fn an_empty_data_folder_has_nothing_to_clean_up() {
    let dir = temp_dir("empty");
    assert_eq!(clean_up_at(&dir, SystemTime::now()), 0);
    assert_eq!(clean_up_at(&dir.join("missing"), SystemTime::now()), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 移して残したファイルは、移したときから数える（古い本文を移しても、すぐには片付けない）
#[test]
fn a_kept_file_counts_from_when_it_was_kept() {
    let dir = temp_dir("mark");
    let path = dir.join("a.txt");
    write_aged(&path, "x", DAY * 365);
    mark_kept(&path);
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert!(SystemTime::now().duration_since(modified).unwrap() < DAY);
    let _ = std::fs::remove_dir_all(&dir);
}
