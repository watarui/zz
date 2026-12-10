//! 置き場所の確かめ: 本文をタブごとのファイルに置く形・変わっていない本文を書き直さないこと・途中で止まっても前か
//! 今度のセッションがそろって残ること・版 5 を読むこと・本文のファイルがない／壊れているときの読み方・いくつも
//! 動いている zz が互いの本文を消さないこと。
//!
//! 別の zz（プロセス）は、別の [`Store`] で表す（持ち分の `lock` は開いたファイルごとにつかむので、同じプロセスの
//! 中でも別の持ち主になる）。zz が終わったことは、その [`Store`] を捨てて表す（`lock` を放す）。

use std::sync::Arc;

use gpui_kit::base::input::Rope;
use zz_core::app::document::{Document, Location};
use zz_core::app::tabs::{Pin, Tab};

use super::*;
use crate::session::{SessionTab, TextProblem, TextVersion, read_text};

/// テストごとの空のデータフォルダ
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zz-store-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn languages() -> Languages {
    Languages::builtin()
}

/// 画面の本文（画面 `view` の世代 `generation`）
fn live(text: &str, view: u64, generation: u64) -> SessionText {
    SessionText::live(Rope::from(text), TextVersion { view, generation })
}

/// 無題のタブ
fn untitled(id: u128, text: SessionText) -> SessionTab {
    SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot: Document::untitled().snapshot(),
        text: Some(text),
        cursor: 0,
    }
}

fn session(tabs: Vec<SessionTab>) -> Session {
    Session {
        tabs,
        selected: None,
    }
}

/// 別の zz として読む（読んだ zz はそのまま動いている）
fn restore(dir: &Path) -> (Store, Session) {
    let mut store = Store::new(dir);
    let session = store.load(&languages()).unwrap().expect("a session");
    (store, session)
}

/// 本文（ファイルにあるものは読む。読めなければ `Err` の中身を文字にしたもの）
fn texts(session: &Session) -> Vec<Result<String, String>> {
    session
        .tabs
        .iter()
        .map(|session_tab| match session_tab.text.as_ref() {
            Some(SessionText::File(file)) => read_text(file)
                .map(|text| text.to_string())
                .map_err(|problem| format!("{problem:?}")),
            Some(text) => Ok(text.loaded().unwrap().to_string()),
            None => Err("no text".to_string()),
        })
        .collect()
}

/// `session/` の下の本文のファイル（`lock` を除く。`<持ち分>/<ファイル>` の名前の順）
fn text_files(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for (owner_dir, owner) in owner_folders(&dir.join(TEXT_FOLDER)) {
        for entry in std::fs::read_dir(owner_dir).unwrap().flatten() {
            let file = entry.file_name().into_string().unwrap();
            if file != LOCK {
                names.push(format!("{owner}/{file}"));
            }
        }
    }
    names.sort();
    names
}

/// `session.json` が指す本文のファイルの名前
fn named_texts(dir: &Path) -> Vec<String> {
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(FILE_NAME)).unwrap()).unwrap();
    let mut names: Vec<String> = json["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tab| Some(tab["text"]["file"].as_str()?.to_string()))
        .collect();
    names.sort();
    names
}

// ---- 形 ----

/// 本文はタブごとのファイルに UTF-8 のまま置き、`session.json` には名前と長さだけを書く
#[test]
fn the_text_is_kept_in_its_own_file_and_the_index_names_it() {
    let dir = temp_dir("form");
    let text = "memo \"quoted\"\r\nあ😀\n";
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(0xab, live(text, 1, 0))]))
        .unwrap();
    let json = std::fs::read_to_string(dir.join(FILE_NAME)).unwrap();
    assert!(
        !json.contains("memo"),
        "本文を session.json に書いた: {json}"
    );
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["version"], 6);
    let file = value["tabs"][0]["text"]["file"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(value["tabs"][0]["text"]["len"], text.len());
    let (owner, name) = file.split_once('/').unwrap();
    assert_eq!(name, "ab-1.txt");
    assert_eq!(
        std::fs::read(dir.join(TEXT_FOLDER).join(owner).join(name)).unwrap(),
        text.as_bytes()
    );
    assert_eq!(text_files(&dir), [file]);
    let (_other, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok(text.to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 前の版（5。本文を session.json の中に持っていた）のセッションも読め、次に書くと今の形になる
#[test]
fn a_session_of_version_5_is_read_and_written_in_the_current_form() {
    let dir = temp_dir("version-5");
    let json = r#"{"version":5,"selected":"2","tabs":[
        {"id":"1","pinned":false,"path":null,"text":"first \"memo\"\n","cursor":3,"language":"Plain Text",
         "encoding":"Utf8","line_ending":"Lf","cell_line_ending":"Lf","cell_delimiter":"None",
         "mixed_line_endings":false,"unsaved":false,"read_only":false,"soft_wrap":null,"line_numbers":null,
         "invisibles":null,"table":null,"preview":null,"header_row":null,"frozen_columns":null,
         "tab_width":null,"disk":null},
        {"id":"2","pinned":true,"path":"/w/a.txt","text":null,"cursor":0,"language":"Plain Text",
         "encoding":"ShiftJis","line_ending":"Crlf","cell_line_ending":"Crlf","cell_delimiter":"None",
         "mixed_line_endings":false,"unsaved":false,"read_only":false,"soft_wrap":null,"line_numbers":null,
         "invisibles":null,"table":null,"preview":null,"header_row":null,"frozen_columns":null,
         "tab_width":null,"disk":null}]}"#;
    std::fs::write(dir.join(FILE_NAME), json).unwrap();
    let (mut store, back) = restore(&dir);
    assert_eq!(back.selected, Some(TabId::new(2)));
    assert_eq!(back.tabs.len(), 2);
    assert_eq!(
        back.tabs[0].text,
        Some(SessionText::from("first \"memo\"\n"))
    );
    assert_eq!(back.tabs[0].cursor, 3);
    assert_eq!(back.tabs[1].text, None);
    assert_eq!(back.tabs[1].tab.pin, Pin::Pinned);
    assert_eq!(
        back.tabs[1].snapshot.location,
        Location::File(PathBuf::from("/w/a.txt"))
    );
    store.persist(&back).unwrap();
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(FILE_NAME)).unwrap()).unwrap();
    assert_eq!(written["version"], 6);
    let (_other, again) = restore(&dir);
    assert_eq!(texts(&again)[0], Ok("first \"memo\"\n".to_string()));
    assert_eq!(again.tabs[1].text, None);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- 変わっていない本文は書き直さない ----

/// ほかのタブで打っても、変わっていないタブの本文は書き直さず、前のファイルを指す（画面の本文は版で、読んだ本文は
/// 同じ `Arc` かで、戻したタブの本文はファイルを指したまま）
#[test]
fn unchanged_texts_are_not_written_again() {
    let dir = temp_dir("unchanged");
    std::fs::write(
        dir.join(FILE_NAME),
        r#"{"version":5,"tabs":[{"id":"3","text":"from version 5"}]}"#,
    )
    .unwrap();
    let (mut store, restored) = restore(&dir);
    let stored = restored.tabs[0].clone();
    let large = live("large\n", 1, 7);
    store
        .persist(&session(vec![
            untitled(1, large.clone()),
            untitled(2, live("m", 2, 0)),
            stored.clone(),
        ]))
        .unwrap();
    let first = named_texts(&dir);
    assert_eq!(first.len(), 3);
    store
        .persist(&session(vec![
            untitled(1, large.clone()),
            untitled(2, live("mx", 2, 1)),
            stored.clone(),
        ]))
        .unwrap();
    let second = named_texts(&dir);
    let changed: Vec<&String> = second.iter().filter(|name| !first.contains(name)).collect();
    assert_eq!(changed.len(), 1, "{first:?} → {second:?}");
    assert!(changed[0].ends_with("/2-4.txt"), "{changed:?}");
    // 前のファイルは消え、指しているものだけが残る
    assert_eq!(text_files(&dir), second);
    // 戻したタブ（ファイルを指す）は書かずにそのファイルを指す
    let (mut other, back) = restore(&dir);
    let before = named_texts(&dir);
    other.persist(&back).unwrap();
    assert_eq!(named_texts(&dir).len(), before.len());
    assert!(texts(&back).iter().all(Result::is_ok), "{:?}", texts(&back));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 版が同じでも長さが違えば書き直す（版の知らせが遅れたときの備え）。画面が違えば世代が同じでも書き直す
#[test]
fn a_text_with_another_length_or_view_is_written_again() {
    let dir = temp_dir("length");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(1, live("a", 1, 3))]))
        .unwrap();
    let first = named_texts(&dir);
    store
        .persist(&session(vec![untitled(1, live("ab", 1, 3))]))
        .unwrap();
    let second = named_texts(&dir);
    assert_ne!(first, second);
    store
        .persist(&session(vec![untitled(1, live("ab", 9, 3))]))
        .unwrap();
    assert_ne!(named_texts(&dir), second);
    let (_other, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("ab".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- 途中で止まっても、前か今度のセッションがそろって残る ----

/// 本文を書いたあと `session.json` を書く前に止まったら、前のセッション（前の本文）がそのまま戻る
#[test]
fn a_stop_after_writing_texts_leaves_the_previous_session() {
    let dir = temp_dir("stop-texts");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![
            untitled(1, live("old one", 1, 0)),
            untitled(2, live("old two", 2, 0)),
        ]))
        .unwrap();
    let next = session(vec![
        untitled(1, live("new one", 1, 1)),
        untitled(2, live("new two", 2, 1)),
    ]);
    let _ = store.write_texts(&next).unwrap();
    drop(store);
    let (_other, back) = restore(&dir);
    assert_eq!(
        texts(&back),
        [Ok("old one".to_string()), Ok("old two".to_string())]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` を書いたあと、前の本文を消す前に止まったら、今度のセッションが戻る（前の本文は次に消す）
#[test]
fn a_stop_before_removing_old_texts_leaves_the_new_session() {
    let dir = temp_dir("stop-index");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let old = text_files(&dir);
    let next = session(vec![untitled(1, live("new", 1, 1))]);
    let (written, _) = store.write_texts(&next).unwrap();
    store.write_index(&next, &written).unwrap();
    drop(store);
    assert!(
        old.iter().all(|name| text_files(&dir).contains(name)),
        "前の本文を消した"
    );
    let (mut other, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("new".to_string())]);
    other.persist(&back).unwrap();
    assert_eq!(text_files(&dir), named_texts(&dir), "要らない本文が残った");
    std::fs::remove_dir_all(dir).unwrap();
}

/// 本文を書けなければ書き出しは失敗し、`session.json` は前のまま（書きかけの本文も残さない）
#[test]
fn a_failed_text_write_leaves_the_previous_session() {
    let dir = temp_dir("fail-text");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let before = text_files(&dir);
    // 次に書く名前（1 つ目のタブは書けるが、2 つ目の名前にフォルダがあって書けない）
    let owner = store.owner.as_ref().unwrap();
    std::fs::create_dir(owner.dir.join("2-3.txt")).unwrap();
    let next = session(vec![
        untitled(1, live("new", 1, 1)),
        untitled(2, live("two", 2, 0)),
    ]);
    assert!(store.persist(&next).is_err());
    std::fs::remove_dir(store.owner.as_ref().unwrap().dir.join("2-3.txt")).unwrap();
    assert_eq!(text_files(&dir), before, "書きかけの本文を残した");
    let (_other, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("old".to_string())]);
    // 次はまた書く（控えは失敗した書き出しで変わらない）
    store.persist(&next).unwrap();
    let (_another, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("new".to_string()), Ok("two".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` を書けなければ書き出しは失敗し、今度書いた本文は消す。次の書き出しでまた書く
#[test]
fn a_failed_index_write_removes_the_new_texts() {
    let dir = temp_dir("fail-index");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let before = text_files(&dir);
    // session.json を置き換えられないよう、その名前をフォルダにする
    std::fs::rename(dir.join(FILE_NAME), dir.join("kept.json")).unwrap();
    std::fs::create_dir(dir.join(FILE_NAME)).unwrap();
    let next = session(vec![untitled(1, live("new", 1, 1))]);
    assert!(store.persist(&next).is_err());
    assert_eq!(text_files(&dir), before);
    std::fs::remove_dir(dir.join(FILE_NAME)).unwrap();
    std::fs::rename(dir.join("kept.json"), dir.join(FILE_NAME)).unwrap();
    store.persist(&next).unwrap();
    let (_other, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("new".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

thread_local! {
    /// ディスクまで書き切ったファイル・フォルダ（[`record_sync`] を使うテストの中で、書き切った順）
    static SYNCED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 書き切ったものを [`SYNCED`] に残してから書き切る
fn record_sync(path: &Path, file: &File) -> std::io::Result<()> {
    SYNCED.with_borrow_mut(|synced| synced.push(path.to_path_buf()));
    (Fs::default().sync)(path, file)
}

/// `session.json` を置き換える一時ファイルか
fn is_temporary_index(path: &Path) -> bool {
    let named = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(&format!("{FILE_NAME}.")));
    named && path.extension().is_some_and(|extension| extension == "tmp")
}

/// `session.json` は、別名で書いたものをディスクまで書き切ってから置き換え、置き換えた名前（データフォルダ）も
/// 書き切る（そのあとで前の本文を消す）
#[test]
fn the_index_reaches_the_disk_before_old_texts_are_removed() {
    let dir = temp_dir("index-synced");
    let mut store = Store::new(&dir);
    store.fs.sync = record_sync;
    store
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let owner_dir = store.owner.as_ref().unwrap().dir.clone();
    let synced = SYNCED.with_borrow_mut(std::mem::take);
    assert_eq!(synced.len(), 4, "{synced:?}");
    assert_eq!(synced[0].parent(), Some(owner_dir.as_path()), "{synced:?}");
    assert_eq!(synced[1], owner_dir, "{synced:?}");
    assert!(is_temporary_index(&synced[2]), "{synced:?}");
    assert_eq!(synced[3], dir, "{synced:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` をディスクまで書き切れなければ、置き換えずに書き出しは失敗する（前のセッションと本文が残る）
#[test]
fn an_index_that_cannot_reach_the_disk_leaves_the_previous_session() {
    let dir = temp_dir("index-not-synced");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let before = text_files(&dir);
    store.fs.sync = |path, file| {
        if is_temporary_index(path) {
            Err(std::io::Error::other("cannot sync"))
        } else {
            (Fs::default().sync)(path, file)
        }
    };
    assert!(
        store
            .persist(&session(vec![untitled(1, live("new", 1, 1))]))
            .is_err()
    );
    assert_eq!(text_files(&dir), before);
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(left.len(), 2, "一時ファイルが残った: {left:?}");
    let (_other, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("old".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- 本文のファイルがない・壊れている ----

/// 指された本文のファイルがなければ、そのタブだけ読めない本文として戻す（ほかのタブは戻る）
#[test]
fn a_missing_text_is_reported_only_for_its_tab() {
    let dir = temp_dir("missing");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![
            untitled(1, live("gone", 1, 0)),
            untitled(2, live("kept", 2, 0)),
        ]))
        .unwrap();
    let gone = named_texts(&dir)
        .into_iter()
        .find(|name| name.contains("/1-"))
        .unwrap();
    std::fs::remove_file(dir.join(TEXT_FOLDER).join(gone)).unwrap();
    let (_other, back) = restore(&dir);
    let texts = texts(&back);
    assert!(
        texts[0]
            .as_ref()
            .is_err_and(|error| error.contains("NotFound")),
        "{texts:?}"
    );
    assert_eq!(texts[1], Ok("kept".to_string()));
    assert!(
        !back.tabs[0].text.as_ref().unwrap().is_empty(),
        "長さは残した値"
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 本文のファイルが書いたときより短い・UTF-8 でなければ、壊れた本文として読めた所までを返す
#[test]
fn a_damaged_text_is_read_as_far_as_possible() {
    let dir = temp_dir("damaged");
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![
            untitled(1, live("truncated text", 1, 0)),
            untitled(2, live("bad bytes", 2, 0)),
        ]))
        .unwrap();
    let names = named_texts(&dir);
    let path = |tab: &str| {
        let name = names.iter().find(|name| name.contains(tab)).unwrap();
        dir.join(TEXT_FOLDER).join(name)
    };
    std::fs::write(path("/1-"), "truncated").unwrap();
    std::fs::write(path("/2-"), b"bad \xff\xfe bytes").unwrap();
    let (_other, back) = restore(&dir);
    let read = |index: usize| match &back.tabs[index].text {
        Some(SessionText::File(file)) => Some(read_text(file)),
        _ => None,
    };
    assert!(matches!(read(0), Some(Err(TextProblem::Damaged(text))) if text == "truncated"));
    assert!(
        matches!(read(1), Some(Err(TextProblem::Damaged(text))) if text == "bad \u{fffd}\u{fffd} bytes")
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻したタブの本文は先頭だけを読んでおく（字の途中で切らない）。長さは書いたときの値
#[test]
fn only_the_head_of_a_restored_text_is_read() {
    let dir = temp_dir("head");
    let text = format!("a{}", "あ".repeat(HEAD_BYTES));
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(
            1,
            SessionText::from(text.as_str()),
        )]))
        .unwrap();
    let (_other, back) = restore(&dir);
    let restored = back.tabs[0].text.as_ref().unwrap();
    let head = restored.head();
    assert!(head.len() <= HEAD_BYTES && head.len() > HEAD_BYTES - 3);
    assert!(text.starts_with(head.as_ref()));
    assert!(!restored.head_is_whole());
    assert_eq!(restored.len(), u64::try_from(text.len()).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 今の版で `tabs` がない・本文のファイルの名前が空か `<持ち分>/<ファイル>` の形でない（手で書き換えてフォルダの
/// 外を指すなど）・本文を持つタブの ID が読めない `session.json` は、読めないものとして退避する（タブや本文を
/// 黙って落とすと、次の書き出しでその本文を消してしまう）
#[test]
fn a_session_without_tabs_or_with_a_bad_text_name_is_unreadable() {
    let cases = [
        r#"{"version":6}"#,
        r#"{"version":6,"tabs":[{"id":"1","text":{}}]}"#,
        r#"{"version":6,"tabs":[{"id":"1","text":{"file":"","len":1}}]}"#,
        r#"{"version":6,"tabs":[{"id":"1","text":{"file":"../secret.txt","len":6}}]}"#,
        r#"{"version":6,"tabs":[{"id":"1","text":{"file":"/etc/hostname","len":1}}]}"#,
        r#"{"version":6,"tabs":[{"text":{"file":"a/1-1.txt","len":1}}]}"#,
    ];
    for (index, json) in cases.iter().enumerate() {
        let dir = temp_dir(&format!("bad-shape-{index}"));
        std::fs::write(dir.join(FILE_NAME), json).unwrap();
        let mut store = Store::new(&dir);
        assert!(store.load(&languages()).is_err(), "{json}");
        assert!(broken_path(&dir.join(FILE_NAME)).exists(), "{json}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// 読めない `session.json` の `warn` の行は、わけの種類（JSON の誤りなら行・列、版なら書いてあった版の数）だけで、
/// 誤りの文が引く値（書いてあった ID・本文のファイルの名前・パス）を書かない。全文は `trace` の行にだけ出る
#[test]
fn an_unreadable_session_logs_the_reason_without_the_values() {
    let cases = [
        (
            r#"{"version":6,"tabs":[{"id":"secret-id","path":7}]}"#,
            "reason=data line=1 column=47",
        ),
        (
            r#"{"version":6,"tabs":[{"id":"1","text":{"file":"../secret.txt","len":6}}]}"#,
            "reason=bad_text_entry",
        ),
        (r#"{"version":99,"secret":1}"#, "reason=version found=99"),
    ];
    for (index, (json, reason)) in cases.into_iter().enumerate() {
        let expected = format!("session.read_failed name={FILE_NAME} {reason}");
        let dir = temp_dir(&format!("log-reason-{index}"));
        std::fs::write(dir.join(FILE_NAME), json).unwrap();
        let mut store = Store::new(&dir);
        let lines = crate::test_support::capture_log(|| {
            assert!(store.load(&languages()).is_err(), "{json}");
        });
        let read_failed: Vec<_> = lines
            .iter()
            .filter(|line| line.text.starts_with("session.read_failed"))
            .collect();
        assert_eq!(read_failed[0].level, log::Level::Warn, "{json}");
        assert_eq!(read_failed[0].text, expected, "{json}");
        assert_eq!(read_failed[1].level, log::Level::Trace, "{json}");
        assert_eq!(read_failed.len(), 2, "{read_failed:#?}");
        let leaks: Vec<_> = lines
            .iter()
            .filter(|line| line.level != log::Level::Trace && line.text.contains("secret"))
            .collect();
        assert!(leaks.is_empty(), "{leaks:#?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

// ---- セッションの持ち主 ----

/// `session.lock` をつかめるのは 1 つの置き場（zz）だけ。2 つ目はほかの zz を持ち主と答え、1 つ目が終わっても
/// 答えを変えない（途中で持ち主に上がらない）。1 つ目が終わったあとの次の zz は持ち主になる
#[test]
fn only_one_store_claims_the_session() {
    let dir = temp_dir("holder");
    let mut first = Store::new(&dir);
    assert_eq!(first.claim(), Holder::This);
    assert_eq!(first.claim(), Holder::This);
    let mut second = Store::new(&dir);
    assert_eq!(second.claim(), Holder::Another);
    drop(first);
    assert_eq!(second.claim(), Holder::Another);
    let mut third = Store::new(&dir);
    assert_eq!(third.claim(), Holder::This);
    // 錠のファイルは空のまま残す（消すと、つかんでいる zz と次の zz が別のファイルをつかむ）
    assert_eq!(std::fs::read(dir.join(HOLDER_LOCK)).unwrap(), b"");
    std::fs::remove_dir_all(dir).unwrap();
}

/// 錠を使えないファイルシステムでは、守りなしで持ち主になる（warn の行を 1 つ書く。2 つ目の zz も持ち主になる）。
/// 錠のファイルを置けないときも同じ
#[test]
fn a_store_claims_the_session_where_locks_cannot_be_used() {
    let dir = temp_dir("holder-without-locks");
    let unusable: fn(&File) -> Result<(), std::fs::TryLockError> = |_| {
        Err(std::fs::TryLockError::Error(std::io::Error::from(
            std::io::ErrorKind::Unsupported,
        )))
    };
    let mut first = Store::new(&dir);
    first.fs.try_lock = unusable;
    let lines = crate::test_support::capture_log(|| assert_eq!(first.claim(), Holder::This));
    let failed: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("session.lock_failed"))
        .collect();
    assert_eq!(failed.len(), 1, "{lines:#?}");
    assert_eq!(failed[0].level, log::Level::Warn);
    let mut second = Store::new(&dir);
    second.fs.try_lock = unusable;
    assert_eq!(second.claim(), Holder::This);
    first
        .persist(&session(vec![untitled(1, live("first", 1, 0))]))
        .unwrap();
    let (_third, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("first".to_string())]);
    // データフォルダがファイルで、錠のファイルを置けない
    let file = dir.join("not-a-folder");
    std::fs::write(&file, "").unwrap();
    let lines = crate::test_support::capture_log(|| {
        assert_eq!(Store::new(&file).claim(), Holder::This);
    });
    assert!(
        lines
            .iter()
            .any(|line| line.text.starts_with("session.lock_failed")),
        "{lines:#?}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 持ち主でない置き場は、`session.json` と本文のフォルダに書かず、消さず、移さない: 書き出しは失敗し、壊れた本文を
/// 移すのも断り、読むときも何も読まない（読めない `session.json` を移しもしない）
#[test]
fn a_store_that_is_not_the_holder_does_not_write() {
    let dir = temp_dir("not-holder");
    let mut holder = Store::new(&dir);
    assert_eq!(holder.claim(), Holder::This);
    let mut other = Store::new(&dir);
    assert_eq!(other.claim(), Holder::Another);
    assert!(
        other
            .persist(&session(vec![untitled(1, live("other", 1, 0))]))
            .is_err()
    );
    assert!(!dir.join(FILE_NAME).exists());
    assert!(!dir.join(TEXT_FOLDER).exists());
    // 持ち主の本文
    holder
        .persist(&session(vec![untitled(2, live("mine", 2, 0))]))
        .unwrap();
    let written = named_texts(&dir);
    let text = dir.join(TEXT_FOLDER).join(&written[0]);
    assert!(other.keep_text_aside(&text).is_err());
    assert!(text.exists());
    assert!(!dir.join(BROKEN_FOLDER).exists());
    assert!(
        other
            .persist(&session(vec![untitled(1, live("other", 1, 1))]))
            .is_err()
    );
    assert_eq!(text_files(&dir), written);
    // 読めない session.json も、持ち主でなければ読まず、移さない
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    assert!(matches!(other.load(&languages()), Ok(None)));
    assert_eq!(std::fs::read(dir.join(FILE_NAME)).unwrap(), b"{");
    assert!(!broken_path(&dir.join(FILE_NAME)).exists());
    assert_eq!(text_files(&dir), written);
    drop(holder);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- いくつも動いている zz ----

/// 動いているほかの zz の本文は消さない。互いに書き合っても、どちらの書いたセッションも読める
#[test]
fn texts_of_another_running_zz_are_kept() {
    let dir = temp_dir("running");
    let mut first = Store::new(&dir);
    first
        .persist(&session(vec![untitled(1, live("first", 1, 0))]))
        .unwrap();
    let first_files = text_files(&dir);
    let mut second = Store::new(&dir);
    second
        .persist(&session(vec![untitled(2, live("second", 5, 0))]))
        .unwrap();
    assert!(
        first_files
            .iter()
            .all(|name| text_files(&dir).contains(name))
    );
    let second_files = named_texts(&dir);
    first
        .persist(&session(vec![untitled(1, live("first", 1, 0))]))
        .unwrap();
    assert!(
        second_files
            .iter()
            .all(|name| text_files(&dir).contains(name))
    );
    let (_third, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("first".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻した本文は、書いた zz が先へ進んで元の名前を消しても読める（自分の持ち分にリンクしてある）
#[test]
fn a_restored_text_survives_its_writer_moving_on() {
    let dir = temp_dir("moving-on");
    let mut writer = Store::new(&dir);
    writer
        .persist(&session(vec![untitled(1, live("before", 1, 0))]))
        .unwrap();
    let (mut reader, restored) = restore(&dir);
    writer
        .persist(&session(vec![untitled(1, live("after", 1, 1))]))
        .unwrap();
    assert_eq!(texts(&restored), [Ok("before".to_string())]);
    // 読んだ zz が書いても、戻した本文を指したまま読める
    reader.persist(&restored).unwrap();
    let (_third, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("before".to_string())]);
    drop(writer);
    std::fs::remove_dir_all(dir).unwrap();
}

/// ハードリンクできなければ（できないファイルシステム）、戻す本文を自分の持ち分へ写して指す（書いた zz が先へ
/// 進んで元の名前を消しても読める）
#[test]
fn a_text_that_cannot_be_linked_is_copied() {
    let dir = temp_dir("not-linked");
    let mut writer = Store::new(&dir);
    writer
        .persist(&session(vec![untitled(1, live("before", 1, 0))]))
        .unwrap();
    let mut reader = Store::new(&dir);
    reader.fs.link = |_, _| Err(std::io::Error::from(std::io::ErrorKind::Unsupported));
    let restored = reader.load(&languages()).unwrap().unwrap();
    writer
        .persist(&session(vec![untitled(1, live("after", 1, 1))]))
        .unwrap();
    assert_eq!(texts(&restored), [Ok("before".to_string())]);
    reader.persist(&restored).unwrap();
    let (_third, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("before".to_string())]);
    drop(writer);
    std::fs::remove_dir_all(dir).unwrap();
}

/// ファイルの読み書きの許しを変える
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// 戻すときに本文の先頭を読めなくても（読む許しがないなど）、リンクした本文を指したままにする（次の書き出しで
/// 指す本文がなくならない・元の本文を消さない）
#[test]
fn a_text_whose_head_cannot_be_read_stays_named() {
    let dir = temp_dir("head-unreadable");
    let mut writer = Store::new(&dir);
    writer
        .persist(&session(vec![untitled(1, live("kept", 1, 0))]))
        .unwrap();
    drop(writer);
    let name = named_texts(&dir).remove(0);
    set_mode(&dir.join(TEXT_FOLDER).join(&name), 0o000);
    let (mut reader, back) = restore(&dir);
    reader.persist(&back).unwrap();
    let named = named_texts(&dir);
    for name in &named {
        let path = dir.join(TEXT_FOLDER).join(name);
        assert!(path.exists(), "指す本文がない: {name}");
        set_mode(&path, 0o644);
    }
    let (_third, again) = restore(&dir);
    assert_eq!(texts(&again), [Ok("kept".to_string())]);
    drop(reader);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 終わった zz の持ち分は、どの本文も指さなくなったら消す（フォルダも）
#[test]
fn texts_of_a_finished_zz_are_removed() {
    let dir = temp_dir("finished");
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![untitled(1, live("done", 1, 0))]))
        .unwrap();
    let finished_name = finished.owner.as_ref().unwrap().name.clone();
    drop(finished);
    let (mut next, back) = restore(&dir);
    next.persist(&back).unwrap();
    assert!(
        !dir.join(TEXT_FOLDER).join(&finished_name).exists(),
        "{:?}",
        text_files(&dir)
    );
    assert_eq!(text_files(&dir), named_texts(&dir));
    assert_eq!(texts(&back), [Ok("done".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `lock` をつかめないファイルシステム（NFS の一部・FUSE）でも書き出せる。その持ち分は `lock` を置かない
/// （ほかの zz は `lock` のない持ち分に触らないので、その本文を消さない）
#[test]
fn texts_are_written_where_locks_cannot_be_used() {
    let dir = temp_dir("no-locking");
    let mut lockless = Store::new(&dir);
    lockless.fs.try_lock = |_| {
        Err(std::fs::TryLockError::Error(std::io::Error::from(
            std::io::ErrorKind::Unsupported,
        )))
    };
    lockless
        .persist(&session(vec![untitled(1, live("lockless", 1, 0))]))
        .unwrap();
    let owner_dir = lockless.owner.as_ref().unwrap().dir.clone();
    assert!(!owner_dir.join(LOCK).exists());
    let written = text_files(&dir);
    let (_reader, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("lockless".to_string())]);
    drop(lockless);
    let mut other = Store::new(&dir);
    other
        .persist(&session(vec![untitled(2, live("other", 2, 0))]))
        .unwrap();
    let left = text_files(&dir);
    assert!(written.iter().all(|name| left.contains(name)), "{left:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// `lock` のない持ち分（ほかの zz が作っている途中かもしれない）には触らない
#[test]
fn a_folder_without_a_lock_is_left_alone() {
    let dir = temp_dir("no-lock");
    let starting = dir.join(TEXT_FOLDER).join("starting");
    std::fs::create_dir_all(&starting).unwrap();
    std::fs::write(starting.join("1-1.txt"), "x").unwrap();
    let mut store = Store::new(&dir);
    store
        .persist(&session(vec![untitled(1, live("a", 1, 0))]))
        .unwrap();
    assert!(starting.join("1-1.txt").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 読んでからリンクするまでの間に、ほかの zz が新しいセッションを書いて前の本文を消していたら、読み直して
/// 新しいセッションを戻す
#[test]
fn a_session_changed_while_restoring_is_read_again() {
    let dir = temp_dir("changed-while-restoring");
    let mut writer = Store::new(&dir);
    writer
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let stale = std::fs::read(dir.join(FILE_NAME)).unwrap();
    writer
        .persist(&session(vec![untitled(1, live("new", 1, 1))]))
        .unwrap();
    let index = dir.join(FILE_NAME);
    let mut reads = 0;
    let mut reader = Store::new(&dir);
    let back = reader
        .load_with(&languages(), || {
            reads += 1;
            if reads == 1 {
                Ok(stale.clone())
            } else {
                std::fs::read(&index)
            }
        })
        .unwrap()
        .unwrap();
    assert_eq!(reads, 2);
    assert_eq!(texts(&back), [Ok("new".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` が読めなければ、持ち主の終わった持ち分を `session.broken/` へ移す（次の書き出しで消さない）
#[test]
fn texts_of_an_unreadable_session_are_kept_aside() {
    let dir = temp_dir("broken-texts");
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let name = named_texts(&dir).remove(0);
    drop(finished);
    std::fs::write(dir.join(FILE_NAME), "{\"version\":6,\"tabs\":[").unwrap();
    let mut store = Store::new(&dir);
    assert!(store.load(&languages()).is_err());
    store
        .persist(&session(vec![untitled(1, live("new", 1, 0))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join(BROKEN_FOLDER).join(name)).unwrap(),
        "precious"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻せなかった本文は 1 つずつ `session.broken/<持ち分>/<ファイル>` へ移せる。そのあとで同じ持ち分を
/// `session.broken/` へ移すときは、中身を合わせる（先に移したものも、あとの本文も残る）
#[test]
fn a_damaged_text_is_kept_aside_alone_and_then_with_its_folder() {
    let dir = temp_dir("kept-alone");
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![
            untitled(1, live("one", 1, 0)),
            untitled(2, live("two", 2, 0)),
        ]))
        .unwrap();
    let names = named_texts(&dir);
    let kept = finished
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&names[0]))
        .unwrap();
    drop(finished);
    assert_eq!(kept, dir.join(BROKEN_FOLDER).join(&names[0]));
    assert!(!dir.join(TEXT_FOLDER).join(&names[0]).exists());
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    assert!(Store::new(&dir).load(&languages()).is_err());
    for (name, text) in names.iter().zip(["one", "two"]) {
        let kept = dir.join(BROKEN_FOLDER).join(name);
        assert_eq!(std::fs::read_to_string(kept).unwrap(), text);
    }
    assert_eq!(text_files(&dir), Vec::<String>::new());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 前の版の zz が今の版の `session.json` を読めずに `session.json.broken` へ移し、版 5 で書いても、移した
/// `session.json` が指す本文は消さない（移したものを戻せば、そのセッションを読める）
#[test]
fn texts_named_by_a_session_kept_by_an_older_zz_are_not_removed() {
    let dir = temp_dir("kept-by-older");
    let mut first = Store::new(&dir);
    first
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    drop(first);
    // 前の版の zz: 読めない session.json を移し、版 5 で書く
    let kept = broken_path(&dir.join(FILE_NAME));
    std::fs::rename(dir.join(FILE_NAME), &kept).unwrap();
    let older = r#"{"version":5,"tabs":[{"id":"2","text":"older"}]}"#;
    std::fs::write(dir.join(FILE_NAME), older).unwrap();
    let (mut next, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("older".to_string())]);
    next.persist(&back).unwrap();
    std::fs::rename(&kept, dir.join(FILE_NAME)).unwrap();
    let (_third, again) = restore(&dir);
    assert_eq!(texts(&again), [Ok("precious".to_string())]);
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 書き出しのたびに `session.json` は 1 つの持ち分の本文だけを指し、指す本文はどれもある
#[test]
fn the_index_names_only_existing_texts_after_each_write() {
    let dir = temp_dir("existing");
    let mut store = Store::new(&dir);
    let big = SessionText::Stored(Arc::from("big".repeat(1000)));
    for generation in 0..5 {
        store
            .persist(&session(vec![
                untitled(1, big.clone()),
                untitled(
                    2,
                    live(
                        &"x".repeat(usize::try_from(generation).unwrap()),
                        2,
                        generation,
                    ),
                ),
            ]))
            .unwrap();
        let named = named_texts(&dir);
        assert!(named.iter().all(|name| text_files(&dir).contains(name)));
        assert_eq!(text_files(&dir), named);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// 移して残したもの（1 つずつ移した本文・持ち分ごと移した本文・`session.json.broken`）は、移した時刻から古さを
/// 数える。古い本文や長く使わなかったセッションを移しても、すぐあとの片付けでは消えない
#[test]
fn what_is_kept_aside_is_not_cleaned_up_right_away() {
    let dir = temp_dir("kept-fresh");
    // 1 つずつ移した本文のある持ち分（あとで中身を合わせて移す）と、フォルダごと移す持ち分
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![
            untitled(1, live("one", 1, 0)),
            untitled(2, live("two", 2, 0)),
        ]))
        .unwrap();
    let mut names = named_texts(&dir);
    let mut other = Store::new(&dir);
    other
        .persist(&session(vec![untitled(3, live("three", 3, 0))]))
        .unwrap();
    names.extend(named_texts(&dir));
    let year_ago = std::time::SystemTime::now() - std::time::Duration::from_hours(365 * 24);
    let age = |path: &Path| {
        let times = std::fs::FileTimes::new().set_modified(year_ago);
        File::open(path).unwrap().set_times(times).unwrap();
    };
    for name in &names {
        age(&dir.join(TEXT_FOLDER).join(name));
    }
    finished
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&names[0]))
        .unwrap();
    drop((finished, other));
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    age(&dir.join(FILE_NAME));
    assert!(Store::new(&dir).load(&languages()).is_err());
    assert_eq!(cleanup::clean_up(&dir, std::time::SystemTime::now()), 0);
    for name in &names {
        assert!(dir.join(BROKEN_FOLDER).join(name).exists(), "{name}");
    }
    assert!(broken_path(&dir.join(FILE_NAME)).exists());
    // 30 日を超えたあとの片付けでは消える
    let later =
        std::time::SystemTime::now() + cleanup::KEEP_FOR + std::time::Duration::from_mins(1);
    assert!(cleanup::clean_up(&dir, later) > 0);
    assert!(!dir.join(BROKEN_FOLDER).exists());
    assert!(!broken_path(&dir.join(FILE_NAME)).exists());
    std::fs::remove_dir_all(dir).unwrap();
}

thread_local! {
    /// [`record_kept_index_read`] で `session.json.broken` を読んだ回数
    static KEPT_INDEX_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 読んだ回数を [`KEPT_INDEX_READS`] に数えてから読む
fn record_kept_index_read(path: &Path) -> std::io::Result<Vec<u8>> {
    KEPT_INDEX_READS.set(KEPT_INDEX_READS.get() + 1);
    std::fs::read(path)
}

/// 移して残した `session.json.broken` は、変わっていなければ書き出しのたびに読み直さない（指す本文は覚えておく）。
/// 置き換わったら読み直し、なくなったら読まない
#[test]
fn a_kept_index_is_read_again_only_when_it_changes() {
    let dir = temp_dir("kept-index-reads");
    let mut first = Store::new(&dir);
    first
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    drop(first);
    let kept = broken_path(&dir.join(FILE_NAME));
    std::fs::rename(dir.join(FILE_NAME), &kept).unwrap();
    let mut store = Store::new(&dir);
    store.fs.read_kept_index = record_kept_index_read;
    KEPT_INDEX_READS.set(0);
    let mut generation = 0;
    let mut persist = |store: &mut Store| {
        generation += 1;
        store
            .persist(&session(vec![untitled(2, live("x", 2, generation))]))
            .unwrap();
    };
    for _ in 0..3 {
        persist(&mut store);
    }
    assert_eq!(KEPT_INDEX_READS.get(), 1);
    assert!(precious.exists(), "覚えておいた名前の本文は消さない");
    // 別の中身に置き換わった（何も指さない）: 読み直し、指さなくなった本文を消す
    let replacement = dir.join("replacement");
    std::fs::write(&replacement, r#"{"version":6,"tabs":[]}"#).unwrap();
    std::fs::rename(&replacement, &kept).unwrap();
    persist(&mut store);
    assert_eq!(KEPT_INDEX_READS.get(), 2);
    assert!(!precious.exists());
    persist(&mut store);
    assert_eq!(KEPT_INDEX_READS.get(), 2);
    // なくなった
    std::fs::remove_file(&kept).unwrap();
    persist(&mut store);
    assert_eq!(KEPT_INDEX_READS.get(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻せなかった本文が自分の持ち分のものでなければ（持ち分へリンクも写しもできずに、元の本文を指していた）、
/// 移さずに写す（ほかの zz がまだ使っているかもしれない）。自分の持ち分のものは移す
#[test]
fn a_damaged_text_of_another_owner_is_copied_aside() {
    let dir = temp_dir("kept-copy");
    let mut running = Store::new(&dir);
    running
        .persist(&session(vec![untitled(1, live("one", 1, 0))]))
        .unwrap();
    let theirs = named_texts(&dir).remove(0);
    let mut ours = Store::new(&dir);
    ours.persist(&session(vec![untitled(2, live("two", 2, 0))]))
        .unwrap();
    let own = named_texts(&dir).remove(0);
    let kept = ours
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&theirs))
        .unwrap();
    assert_eq!(kept, dir.join(BROKEN_FOLDER).join(&theirs));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "one");
    assert_eq!(
        std::fs::read_to_string(dir.join(TEXT_FOLDER).join(&theirs)).unwrap(),
        "one",
        "ほかの zz の本文は残す"
    );
    // もう写してあれば、それを返す
    assert_eq!(
        ours.keep_text_aside(&dir.join(TEXT_FOLDER).join(&theirs))
            .unwrap(),
        kept
    );
    let kept = ours
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&own))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "two");
    assert!(!dir.join(TEXT_FOLDER).join(&own).exists());
    drop((running, ours));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 動いている間に持ち分のフォルダが消えたら（`lock` のない持ち分が片付けられた）、持ち分と控えを作り直して全部の
/// 本文を書き直す（書き出しが失敗し続けず、変わっていない本文も消えたフォルダを指さない）
#[test]
fn a_lost_owner_folder_is_made_again() {
    let dir = temp_dir("lost-owner");
    let mut store = Store::new(&dir);
    let owner_dir = |dir: &Path| {
        let name = named_texts(dir).remove(0);
        dir.join(TEXT_FOLDER).join(name.split('/').next().unwrap())
    };
    store
        .persist(&session(vec![
            untitled(1, live("one", 1, 0)),
            untitled(2, live("two", 2, 0)),
        ]))
        .unwrap();
    // 本文が変わったタブがあるとき
    std::fs::remove_dir_all(owner_dir(&dir)).unwrap();
    let changed = session(vec![
        untitled(1, live("one", 1, 0)),
        untitled(2, live("two!", 2, 1)),
    ]);
    store.persist(&changed).unwrap();
    let (next, back) = restore(&dir);
    assert_eq!(
        texts(&back),
        [Ok("one".to_string()), Ok("two!".to_string())]
    );
    drop(next);
    // どの本文も変わっていないとき
    std::fs::remove_dir_all(owner_dir(&dir)).unwrap();
    store.persist(&changed).unwrap();
    let (next, back) = restore(&dir);
    assert_eq!(
        texts(&back),
        [Ok("one".to_string()), Ok("two!".to_string())]
    );
    drop((next, store));
    std::fs::remove_dir_all(dir).unwrap();
}

/// `lock` を使えないファイルシステム（つかもうとすると失敗する）
fn no_locking(_: &File) -> Result<(), std::fs::TryLockError> {
    Err(std::fs::TryLockError::Error(std::io::Error::from(
        std::io::ErrorKind::Unsupported,
    )))
}

/// `lock` のない持ち分の持ち主は、書き出すたびにフォルダの更新時刻を今にする。本文を書かない書き出し（戻したが
/// まだ選んでいないタブの本文はファイルを指すだけ）が続いても、ほかの zz が `session.json` を書いたあとの起動の
/// ときの片付けで、使っている持ち分を消させない（消されると、まだ選んでいないタブの本文はどこにも残らない）。
/// 書き出さないまま 30 日を超えたら、今までどおり片付ける
#[test]
fn a_lockless_owner_in_use_is_not_cleaned_up() {
    let dir = temp_dir("lockless-in-use");
    let day = std::time::Duration::from_hours(24);
    let start = SystemTime::now();
    let mut writer = Store::new(&dir);
    writer
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    drop(writer);
    let mut lockless = Store::new(&dir);
    lockless.fs.try_lock = no_locking;
    let back = lockless.load(&languages()).unwrap().expect("a session");
    assert!(matches!(back.tabs[0].text, Some(SessionText::File(_))));
    lockless.persist_at(&back, start).unwrap();
    let owner_dir = lockless.owner.as_ref().unwrap().dir.clone();
    assert!(!owner_dir.join(LOCK).exists());
    // 20 日後にも書き出す（本文は変わっていない）。そのあとで、ほかの zz が自分の本文だけを指す session.json を書く
    lockless.persist_at(&back, start + day * 20).unwrap();
    let mut other = Store::new(&dir);
    other
        .persist(&session(vec![untitled(2, live("other", 2, 0))]))
        .unwrap();
    assert_eq!(cleanup::clean_up(&dir, start + day * 31), 0);
    assert_eq!(texts(&back), [Ok("precious".to_string())]);
    // 書き出さないまま、最後の書き出しから 30 日を超えた
    assert_eq!(cleanup::clean_up(&dir, start + day * 51), 1);
    assert!(!owner_dir.exists());
    drop(other);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 持ち分のフォルダが片付けで消えたら（`lock` のない持ち主が、書き出さないまま 30 日を超えた）、戻したがまだ選んで
/// いないタブの本文は、もうどこにもない（メモリーには先頭しかない）。ほかの本文にすり替えず、消えたファイルを
/// 指したまま書く（選ばれたとき・次の起動で、本文がないと知らせる）。いくつ失ったかを warn の行に書く（本文も
/// フォルダの名前も書かない）。ほかのタブの本文は、作り直した持ち分に書き直す
#[test]
fn a_restored_text_lost_with_its_owner_folder_is_reported_missing() {
    let dir = temp_dir("lost-restored-text");
    let mut writer = Store::new(&dir);
    writer
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    drop(writer);
    let mut lockless = Store::new(&dir);
    lockless.fs.try_lock = no_locking;
    let mut back = lockless.load(&languages()).unwrap().expect("a session");
    back.tabs.push(untitled(2, live("typed", 2, 0)));
    lockless.persist(&back).unwrap();
    let owner_dir = lockless.owner.as_ref().unwrap().dir.clone();
    let mut other = Store::new(&dir);
    other
        .persist(&session(vec![untitled(3, live("other", 3, 0))]))
        .unwrap();
    let later = SystemTime::now() + cleanup::KEEP_FOR + std::time::Duration::from_mins(1);
    assert_eq!(cleanup::clean_up(&dir, later), 1);
    assert!(!owner_dir.exists());
    let lines = crate::test_support::capture_log(|| lockless.persist(&back).unwrap());
    let remade: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("session.texts_folder_remade"))
        .collect();
    assert_eq!(remade.len(), 1, "{lines:#?}");
    assert_eq!(remade[0].level, log::Level::Warn);
    assert_eq!(
        remade[0].text,
        "session.texts_folder_remade missing_texts=1"
    );
    let owner_name = owner_dir.file_name().unwrap().to_str().unwrap();
    let leaks: Vec<_> = lines
        .iter()
        .filter(|line| line.text.contains("precious") || line.text.contains(owner_name))
        .collect();
    assert!(leaks.is_empty(), "{leaks:#?}");
    let (_reader, again) = restore(&dir);
    let texts = texts(&again);
    assert!(
        texts[0]
            .as_ref()
            .is_err_and(|error| error.contains("NotFound")),
        "{texts:?}"
    );
    assert_eq!(texts[1], Ok("typed".to_string()));
    drop((lockless, other));
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` を読めなかった（ないのではない。権限・入出力のエラー）ときも、壊れていたときと同じく、持ち主の
/// 終わった持ち分を `session.broken/` へ移し、`session.json` を `session.json.broken` へ移して残す（次の書き出しで
/// 前の本文を消さず、`session.json` も上書きしない）
#[test]
fn texts_are_kept_aside_when_the_index_cannot_be_read() {
    let dir = temp_dir("unreadable-index");
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let name = named_texts(&dir).remove(0);
    let index = std::fs::read(dir.join(FILE_NAME)).unwrap();
    drop(finished);
    let mut next = Store::new(&dir);
    let broken = next
        .load_with(&languages(), || {
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        })
        .unwrap_err();
    assert_eq!(broken.kept, Some(broken_path(&dir.join(FILE_NAME))));
    assert_eq!(
        std::fs::read(broken_path(&dir.join(FILE_NAME))).unwrap(),
        index
    );
    next.persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join(BROKEN_FOLDER).join(&name)).unwrap(),
        "precious"
    );
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 移して残した `session.json.broken` があるのに読めなければ、どの本文を指すか分からないので、その書き出しでは
/// 持ち主の終わった持ち分の本文を消さない（自分の持ち分は消す）。読めるようになったら、また片付ける
#[test]
fn texts_are_not_removed_while_a_kept_index_cannot_be_read() {
    let dir = temp_dir("unreadable-kept-index");
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    // session.json.broken が指さないもの
    let stray = precious.with_file_name("9-1.txt");
    std::fs::write(&stray, "stray").unwrap();
    drop(finished);
    std::fs::rename(dir.join(FILE_NAME), broken_path(&dir.join(FILE_NAME))).unwrap();
    let mut next = Store::new(&dir);
    next.fs.read_kept_index = |_| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    next.persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    next.persist(&session(vec![untitled(2, live("newer", 2, 1))]))
        .unwrap();
    assert!(precious.exists());
    assert!(stray.exists());
    assert_eq!(text_files(&dir).len(), 3, "{:?}", text_files(&dir));
    next.fs.read_kept_index = |path| std::fs::read(path);
    next.persist(&session(vec![untitled(2, live("newest", 2, 2))]))
        .unwrap();
    assert!(precious.exists(), "session.json.broken が指す");
    assert!(!stray.exists());
    assert_eq!(text_files(&dir).len(), 2, "{:?}", text_files(&dir));
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` が読めなかったときに持ち分を `session.broken/` へ移せなければ、`lock` のない持ち分にして、
/// どの zz の書き出しでも消さない
#[test]
fn texts_that_cannot_be_kept_aside_are_not_removed() {
    let dir = temp_dir("unmovable-owner");
    let mut finished = Store::new(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    drop(finished);
    // session.broken がフォルダでないので、移せない
    std::fs::write(dir.join(BROKEN_FOLDER), "not a folder").unwrap();
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    let mut next = Store::new(&dir);
    assert!(next.load(&languages()).is_err());
    assert!(!precious.with_file_name(LOCK).exists());
    next.persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    drop(next);
    // 次の起動でも消さない
    let mut last = Store::new(&dir);
    assert!(last.load(&languages()).unwrap().is_some());
    last.persist(&session(vec![untitled(3, live("newer", 3, 0))]))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&precious).unwrap(), "precious");
    drop(last);
    std::fs::remove_dir_all(dir).unwrap();
}
