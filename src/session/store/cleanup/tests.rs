//! 古い残りものの片付け: どれを消すかの決まり（時刻を受ける純粋関数）と、データフォルダでの片付け。

use std::fs::{File, FileTimes};
use std::time::UNIX_EPOCH;

use super::*;

const DAY: Duration = Duration::from_hours(24);

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_123)
}

/// 最後に変わってから `age` たった候補
fn aged(kind: Kind, age: Duration) -> Leftover {
    Leftover {
        path: PathBuf::from("/data/x"),
        kind,
        modified: now() - age,
    }
}

fn kept(name: &str) -> Kind {
    Kind::Kept {
        name: name.to_string(),
    }
}

fn owner(names: &[&str], locked: bool) -> Kind {
    Kind::Owner {
        names: names.iter().map(|name| (*name).to_string()).collect(),
        locked,
    }
}

fn names(names: &[&str]) -> HashSet<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

/// 指されていないものは、最後に変わってから 30 日を超えたら消す（29 日・ちょうど 30 日は残す）
#[test]
fn leftovers_are_removed_after_30_days() {
    let none = HashSet::new();
    for kind in [
        Kind::BrokenIndex,
        kept("o/1-1.txt"),
        owner(&["o/1-1.txt", "o/2-1.txt"], false),
        owner(&[], false),
    ] {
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
    // 持ち分は、中のどれか 1 つでも指されていれば残す
    assert!(!aged(owner(&["o/2-1.txt", "o/1-1.txt"], false), old).expired(&referenced, now()));
    assert!(aged(owner(&["p/1-1.txt"], false), old).expired(&referenced, now()));
    // `session.json.broken` そのものは何にも指されない
    assert!(aged(Kind::BrokenIndex, old).expired(&referenced, now()));
}

/// `lock` のある持ち分には触らない（動いているかもしれない。終わったものは書き出しのたびに片付ける）
#[test]
fn owners_with_a_lock_are_not_touched() {
    let leftover = aged(owner(&["o/1-1.txt"], true), DAY * 365);
    assert!(!leftover.expired(&HashSet::new(), now()));
}

/// 時計が戻った（最後に変わった時刻が今より先）ものは古くない
#[test]
fn a_time_in_the_future_is_not_old() {
    let mut leftover = aged(Kind::BrokenIndex, DAY);
    leftover.modified = now() + DAY * 365;
    assert!(!leftover.expired(&HashSet::new(), now()));
}

// MARK: データフォルダで

/// テストごとの空のデータフォルダ
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zz-cleanup-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// ファイルかフォルダ `path` の最後に変わった時刻を、今から `age` 前にする
fn set_age(path: &Path, age: Duration) {
    let file = File::open(path).unwrap();
    file.set_times(FileTimes::new().set_modified(SystemTime::now() - age))
        .unwrap();
}

/// `path` に `text` を書いて、最後に変わった時刻を今から `age` 前にする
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
        crate::session::VERSION,
        tabs.join(",")
    )
}

/// 片付けるのは、古くて指されていないものだけ。指されているもの・新しいもの・`lock` のある持ち分は残す。
/// 消した `session.json.broken` が指していた本文は、次の片付けで消える
#[test]
fn only_old_and_unreferenced_leftovers_are_removed() {
    let dir = temp_dir("old");
    let (old, recent) = (DAY * 31, DAY * 29);
    let texts = dir.join(TEXT_FOLDER);
    let kept = dir.join(BROKEN_FOLDER);
    std::fs::write(
        dir.join(FILE_NAME),
        index_naming(&["named/1-1.txt", "k/3-1.txt"]),
    )
    .unwrap();
    write_aged(
        &broken_path(&dir.join(FILE_NAME)),
        &index_naming(&["b/2-1.txt"]),
        old,
    );
    // session.broken/ の中身
    write_aged(&kept.join("x/1-1.txt"), "x", old);
    write_aged(&kept.join("x/lock"), "", old);
    write_aged(&kept.join("b/2-1.txt"), "x", old);
    write_aged(&kept.join("k/3-1.txt"), "x", old);
    write_aged(&kept.join("y/1-1.txt"), "x", recent);
    // lock のない持ち分（古い・指されている・中だけ古い）と、lock のある持ち分
    write_aged(&texts.join("lockless/1-1.txt"), "x", old);
    set_age(&texts.join("lockless"), old);
    write_aged(&texts.join("named/1-1.txt"), "x", old);
    set_age(&texts.join("named"), old);
    write_aged(&texts.join("fresh/1-1.txt"), "x", old);
    write_aged(&texts.join("locked/1-1.txt"), "x", old);
    write_aged(&texts.join("locked/lock"), "", old);
    set_age(&texts.join("locked"), old);

    assert_eq!(clean_up(&dir, SystemTime::now()), 4);
    assert!(!broken_path(&dir.join(FILE_NAME)).exists());
    assert!(!kept.join("x").exists(), "空になった持ち分も消す");
    assert!(
        kept.join("b/2-1.txt").exists(),
        "消した session.json.broken が指していた"
    );
    assert!(kept.join("k/3-1.txt").exists(), "今の session.json が指す");
    assert!(kept.join("y/1-1.txt").exists(), "新しい");
    assert!(!texts.join("lockless").exists());
    assert!(texts.join("named/1-1.txt").exists());
    assert!(texts.join("fresh/1-1.txt").exists(), "フォルダは新しい");
    assert!(texts.join("locked/1-1.txt").exists());

    // 次の片付けでは、指すものがなくなった本文も消す
    assert_eq!(clean_up(&dir, SystemTime::now()), 1);
    assert!(!kept.join("b").exists());
    assert!(kept.join("k/3-1.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 何もないデータフォルダ（初めての起動）でも何もしない
#[test]
fn an_empty_data_folder_has_nothing_to_clean_up() {
    let dir = temp_dir("empty");
    assert_eq!(clean_up(&dir, SystemTime::now()), 0);
    assert_eq!(clean_up(&dir.join("missing"), SystemTime::now()), 0);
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
