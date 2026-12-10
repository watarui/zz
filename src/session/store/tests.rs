//! 置き場所の確かめ: 本文をタブごとのファイルに置く形・変わっていない本文を書き直さないこと・途中で止まっても前か
//! 今度のセッションがそろって残ること・版 5 を読むこと・本文のファイルがない／壊れているときの読み方・いくつも
//! 動いている zz が互いの本文を消さないこと。
//!
//! 別の zz（プロセス）は、別の [`Store`] で表す（錠は開いたファイルごとにつかむので、同じプロセスの中でも別の
//! 持ち主になる）。読み書きするのは持ち主と決まった置き場だけなので、次の zz は前の置き場を捨ててから
//! [`claimed`] で作る（zz が終わったことは、その [`Store`] を捨てて表す。錠を放す）。持ち主を動かしたまま書いた
//! ものを確かめるときは、置き場を通さずに [`read_back`] で読む。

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

/// 持ち主と決まった置き場（そのデータフォルダの持ち主の置き場が、ほかに残っていないこと）
fn claimed(dir: &Path) -> Store {
    let mut store = Store::new(dir);
    assert_eq!(
        store.claim(),
        Holder::This,
        "前の持ち主の置き場が残っている"
    );
    store
}

/// 次の zz として読む（前の持ち主の置き場は捨ててあること。読んだ zz はそのまま動いている）
fn restore(dir: &Path) -> (Store, Session) {
    let mut store = claimed(dir);
    let session = store.load(&languages()).unwrap().expect("a session");
    (store, session)
}

/// 書いた `session.json` を、次の起動が読むのと同じ道（[`read_json`]・[`read_heads`]）で読む。持ち主の置き場を
/// 動かしたまま、書いたものを確かめる（置き場を通さないので、錠にも触らない。読めるセッションだけ）
fn read_back(dir: &Path) -> Session {
    let bytes = std::fs::read(dir.join(FILE_NAME)).unwrap();
    let mut session = read_json(&bytes, &dir.join(TEXT_FOLDER), &languages()).unwrap();
    read_heads(&mut session);
    session
}

/// `now` に、データフォルダ `dir` の古い残りものを片付ける（持ち主の置き場が渡す証で）
fn clean_up(dir: &Path, now: SystemTime) -> usize {
    cleanup::clean_up(&cleanup::Permit::new(dir), now)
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
    let mut store = claimed(&dir);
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
    let back = read_back(&dir);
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
    let again = read_back(&dir);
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
    drop(store);
    let (mut other, back) = restore(&dir);
    let before = named_texts(&dir);
    other.persist(&back).unwrap();
    assert_eq!(named_texts(&dir).len(), before.len());
    assert!(texts(&back).iter().all(Result::is_ok), "{:?}", texts(&back));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 版が同じでも長さが違えば書き直す（版の知らせが遅れたときの備え）。画面が違えば世代が同じでも書き直す
#[test]
fn a_text_with_another_length_or_view_is_written_again() {
    let dir = temp_dir("length");
    let mut store = claimed(&dir);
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
    let back = read_back(&dir);
    assert_eq!(texts(&back), [Ok("ab".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- 途中で止まっても、前か今度のセッションがそろって残る ----

/// 本文を書いたあと `session.json` を書く前に止まったら、前のセッション（前の本文）がそのまま戻る
#[test]
fn a_stop_after_writing_texts_leaves_the_previous_session() {
    let dir = temp_dir("stop-texts");
    let mut store = claimed(&dir);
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
    let _ = store.write_changed_texts(&next).unwrap();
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
    let mut store = claimed(&dir);
    store
        .persist(&session(vec![untitled(1, live("old", 1, 0))]))
        .unwrap();
    let old = text_files(&dir);
    let next = session(vec![untitled(1, live("new", 1, 1))]);
    let (written, _) = store.write_changed_texts(&next).unwrap();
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
    let mut store = claimed(&dir);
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
    let back = read_back(&dir);
    assert_eq!(texts(&back), [Ok("old".to_string())]);
    // 次はまた書く（控えは失敗した書き出しで変わらない）
    store.persist(&next).unwrap();
    let back = read_back(&dir);
    assert_eq!(texts(&back), [Ok("new".to_string()), Ok("two".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` を書けなければ書き出しは失敗し、今度書いた本文は消す。次の書き出しでまた書く
#[test]
fn a_failed_index_write_removes_the_new_texts() {
    let dir = temp_dir("fail-index");
    let mut store = claimed(&dir);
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
    let back = read_back(&dir);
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
    let mut store = claimed(&dir);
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
    let mut store = claimed(&dir);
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
        .filter(|name| name != HOLDER_LOCK)
        .collect();
    assert_eq!(left.len(), 2, "一時ファイルが残った: {left:?}");
    let back = read_back(&dir);
    assert_eq!(texts(&back), [Ok("old".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- 本文のファイルがない・壊れている ----

/// 指された本文のファイルがなければ、そのタブだけ読めない本文として戻す（ほかのタブは戻る）
#[test]
fn a_missing_text_is_reported_only_for_its_tab() {
    let dir = temp_dir("missing");
    let mut store = claimed(&dir);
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
    drop(store);
    let (_next, back) = restore(&dir);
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
    std::fs::remove_dir_all(dir).unwrap();
}

/// 本文のファイルが書いたときより短い・UTF-8 でなければ、壊れた本文として読めた所までを返す
#[test]
fn a_damaged_text_is_read_as_far_as_possible() {
    let dir = temp_dir("damaged");
    let mut store = claimed(&dir);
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
    drop(store);
    let (_next, back) = restore(&dir);
    let read = |index: usize| match &back.tabs[index].text {
        Some(SessionText::File(file)) => Some(read_text(file)),
        _ => None,
    };
    assert!(matches!(read(0), Some(Err(TextProblem::Damaged(text))) if text == "truncated"));
    assert!(
        matches!(read(1), Some(Err(TextProblem::Damaged(text))) if text == "bad \u{fffd}\u{fffd} bytes")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻したタブの本文は先頭だけを読んでおく（字の途中で切らない）。長さは書いたときの値
#[test]
fn only_the_head_of_a_restored_text_is_read() {
    let dir = temp_dir("head");
    let text = format!("a{}", "あ".repeat(HEAD_BYTES));
    let mut store = claimed(&dir);
    store
        .persist(&session(vec![untitled(
            1,
            SessionText::from(text.as_str()),
        )]))
        .unwrap();
    drop(store);
    let (_next, back) = restore(&dir);
    let restored = back.tabs[0].text.as_ref().unwrap();
    let head = restored.head();
    assert!(head.len() <= HEAD_BYTES && head.len() > HEAD_BYTES - 3);
    assert!(text.starts_with(head.as_ref()));
    assert!(!restored.head_is_whole());
    assert_eq!(restored.len(), u64::try_from(text.len()).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻すときは、指された本文の先頭をその場で読むだけ（前の起動のフォルダのファイルを指したまま。リンクも写しも
/// せず、自分のフォルダも作らない）
#[test]
fn a_restored_text_is_read_where_it_is() {
    let dir = temp_dir("read-in-place");
    let mut writer = claimed(&dir);
    writer
        .persist(&session(vec![untitled(1, live("here", 1, 0))]))
        .unwrap();
    let written = text_files(&dir);
    let path = dir.join(TEXT_FOLDER).join(&written[0]);
    drop(writer);
    let (reader, back) = restore(&dir);
    assert!(
        matches!(
            &back.tabs[0].text,
            Some(SessionText::File(file)) if file.path == path && file.head.as_ref() == "here"
        ),
        "{:?}",
        back.tabs[0].text
    );
    assert_eq!(text_files(&dir), written, "リンクも写しも作らない");
    assert_eq!(owner_folders(&dir.join(TEXT_FOLDER)).len(), 1);
    assert!(reader.owner.is_none(), "自分のフォルダを作らない");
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
        let mut store = claimed(&dir);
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
        let mut store = claimed(&dir);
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

/// 錠を使えない（ファイルシステムが錠を持たない・錠のファイルを開けないなど）
fn unusable_lock(_: &File) -> Result<(), std::fs::TryLockError> {
    Err(std::fs::TryLockError::Error(std::io::Error::from(
        std::io::ErrorKind::Unsupported,
    )))
}

/// 錠を使えなかった置き場（守りなしの持ち主）
fn unlocked(dir: &Path) -> Store {
    let mut store = Store::new(dir);
    store.fs.try_lock = unusable_lock;
    assert_eq!(store.claim(), Holder::This);
    store
}

/// 錠を使えないファイルシステムでは、守りなしで持ち主になる（warn の行を 1 つ書く。2 つ目の zz も持ち主になる）。
/// 錠のファイルを置けないときも同じ。守りなしの持ち主は、自分のほかの持ち分を片付けない（同じデータフォルダで、
/// ほかの zz も持ち主として書いているかもしれない）: 2 つが書き出し合っても、互いの本文も、どれも指さない前の
/// 起動の持ち分も残る
#[test]
fn a_store_claims_the_session_where_locks_cannot_be_used() {
    let dir = temp_dir("holder-without-locks");
    let earlier = dir.join(TEXT_FOLDER).join("earlier");
    std::fs::create_dir_all(&earlier).unwrap();
    std::fs::write(earlier.join("1-1.txt"), "earlier").unwrap();
    let mut first = Store::new(&dir);
    first.fs.try_lock = unusable_lock;
    let lines = crate::test_support::capture_log(|| assert_eq!(first.claim(), Holder::This));
    let failed: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("session.lock_failed"))
        .collect();
    assert_eq!(failed.len(), 1, "{lines:#?}");
    assert_eq!(failed[0].level, log::Level::Warn);
    let mut second = unlocked(&dir);
    first
        .persist(&session(vec![untitled(1, live("first", 1, 0))]))
        .unwrap();
    second
        .persist(&session(vec![untitled(2, live("second", 2, 0))]))
        .unwrap();
    let seconds = named_texts(&dir).remove(0);
    first
        .persist(&session(vec![untitled(1, live("first!", 1, 1))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join(TEXT_FOLDER).join(&seconds)).unwrap(),
        "second",
        "{:?}",
        text_files(&dir)
    );
    assert_eq!(
        std::fs::read_to_string(earlier.join("1-1.txt")).unwrap(),
        "earlier"
    );
    drop((first, second));
    let (_third, back) = restore(&dir);
    assert_eq!(texts(&back), [Ok("first!".to_string())]);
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

/// 守りなしの持ち主は、`session.json` が読めなくても、ほかの持ち分を `session.broken/` へ移さない（ほかの zz も
/// 持ち主として書いているかもしれない。移すと、その zz の書き出しが失敗する）。その起動の間は片付けもしない
#[test]
fn a_store_without_the_lock_does_not_move_other_folders_aside() {
    let dir = temp_dir("unlocked-keep-aside");
    let other = dir.join(TEXT_FOLDER).join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("1-1.txt"), "other").unwrap();
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    let mut store = unlocked(&dir);
    assert!(store.load(&languages()).is_err());
    assert!(!dir.join(BROKEN_FOLDER).join("other").exists());
    store
        .persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(other.join("1-1.txt")).unwrap(),
        "other"
    );
    drop(store);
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
    // 古い残りものの片付けも、持ち主だけが始められる
    assert!(other.cleanup_permit().is_none());
    assert!(holder.cleanup_permit().is_some());
    drop(holder);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 持ち主と決まる前の置き場（`claim` を呼んでいない。差分ビューアとして呼ばれた zz の置き場はこのまま）も、
/// 読まず、書く・消す・移すを断る（持ち主がいなくても。決まる前に触ると、持ち主の本文を消しうる）
#[test]
fn a_store_that_has_not_claimed_the_session_does_not_touch_it() {
    let dir = temp_dir("untried");
    let mut holder = claimed(&dir);
    holder
        .persist(&session(vec![untitled(1, live("kept", 1, 0))]))
        .unwrap();
    let written = named_texts(&dir);
    let text = dir.join(TEXT_FOLDER).join(&written[0]);
    let index = std::fs::read(dir.join(FILE_NAME)).unwrap();
    drop(holder);
    let mut untried = Store::new(&dir);
    assert!(
        untried
            .persist(&session(vec![untitled(2, live("diff", 2, 0))]))
            .is_err()
    );
    assert_eq!(std::fs::read(dir.join(FILE_NAME)).unwrap(), index);
    assert_eq!(text_files(&dir), written);
    assert!(untried.keep_text_aside(&text).is_err());
    assert!(text.exists());
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    assert!(matches!(untried.load(&languages()), Ok(None)));
    assert_eq!(std::fs::read(dir.join(FILE_NAME)).unwrap(), b"{");
    assert!(!broken_path(&dir.join(FILE_NAME)).exists());
    assert!(!dir.join(BROKEN_FOLDER).exists());
    assert_eq!(text_files(&dir), written);
    // 古い残りものの片付けも始められない。持ち主と決まれば始められる
    assert!(untried.cleanup_permit().is_none());
    assert_eq!(untried.claim(), Holder::This);
    assert!(untried.cleanup_permit().is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- いくつも動いている zz ----

/// 前の版の zz（`session.lock` を見ず、持ち分の `lock` を動いている間つかむ版）が同じデータフォルダで動いて
/// いたら、その持ち分（`lock` をつかめないフォルダ）の本文は、書き出しの片付けでも、`session.json` が読めない
/// ときの退避でも、消さない・移さない。退避で飛ばした起動の間は、その zz が終わっても片付けない（読めなかった
/// `session.json` が指していたかもしれない）。次の起動では、前の起動の残りと同じに片付ける
#[test]
fn texts_of_an_older_running_zz_are_kept() {
    let dir = temp_dir("older-running");
    let older = dir.join(TEXT_FOLDER).join("older");
    std::fs::create_dir_all(&older).unwrap();
    std::fs::write(older.join("1-1.txt"), "older").unwrap();
    let lock = File::create(older.join(LOCK)).unwrap();
    lock.try_lock().unwrap();
    let mut store = claimed(&dir);
    store
        .persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    store
        .persist(&session(vec![untitled(2, live("newer", 2, 1))]))
        .unwrap();
    assert!(older.join("1-1.txt").exists());
    drop(store);
    // session.json が読めない: 退避でも移さない
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    let mut next = claimed(&dir);
    assert!(next.load(&languages()).is_err());
    next.persist(&session(vec![untitled(3, live("third", 3, 0))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(older.join("1-1.txt")).unwrap(),
        "older"
    );
    assert!(!dir.join(BROKEN_FOLDER).join("older").exists());
    // 前の版の zz が終わっても、この起動の間は片付けない
    drop(lock);
    next.persist(&session(vec![untitled(3, live("third!", 3, 1))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(older.join("1-1.txt")).unwrap(),
        "older"
    );
    drop(next);
    // 次の起動では片付ける
    let (mut last, back) = restore(&dir);
    last.persist(&back).unwrap();
    assert!(!older.exists(), "{:?}", text_files(&dir));
    drop(last);
    std::fs::remove_dir_all(dir).unwrap();
}

/// ファイルの読み書きの許しを変える
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// 前の版の zz の `lock` があるのに開けない持ち分は、動いているかもしれないので、書き出しの片付けで触らない
#[test]
fn a_folder_whose_older_lock_cannot_be_opened_is_kept() {
    let dir = temp_dir("older-unopenable");
    let older = dir.join(TEXT_FOLDER).join("older");
    std::fs::create_dir_all(&older).unwrap();
    std::fs::write(older.join("1-1.txt"), "older").unwrap();
    std::fs::write(older.join(LOCK), "").unwrap();
    set_mode(&older.join(LOCK), 0o000);
    let mut store = claimed(&dir);
    store
        .persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    set_mode(&older.join(LOCK), 0o644);
    assert_eq!(
        std::fs::read_to_string(older.join("1-1.txt")).unwrap(),
        "older"
    );
    assert!(older.join(LOCK).exists());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻すときに本文の先頭を読めなくても（読む許しがないなど）、そのファイルを指したままにする（次の書き出しで
/// 指す本文がなくならない・その本文を消さない）
#[test]
fn a_text_whose_head_cannot_be_read_stays_named() {
    let dir = temp_dir("head-unreadable");
    let mut writer = claimed(&dir);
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
    drop(reader);
    let (_third, again) = restore(&dir);
    assert_eq!(texts(&again), [Ok("kept".to_string())]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 前の起動の本文は、戻したタブが指している間は残し（まだ選んでいないタブの本文は、そのファイルにしかない）、
/// 指さなくなったら、そのあとの書き出しで消す（空になったフォルダも）
#[test]
fn texts_of_a_finished_zz_are_kept_while_named_and_then_removed() {
    let dir = temp_dir("finished");
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![untitled(1, live("done", 1, 0))]))
        .unwrap();
    let finished_name = finished.owner.as_ref().unwrap().name.clone();
    drop(finished);
    let (mut next, back) = restore(&dir);
    next.persist(&back).unwrap();
    assert!(
        dir.join(TEXT_FOLDER).join(&finished_name).exists(),
        "{:?}",
        text_files(&dir)
    );
    assert_eq!(text_files(&dir), named_texts(&dir));
    assert_eq!(texts(&back), [Ok("done".to_string())]);
    next.persist(&session(vec![untitled(1, live("changed", 1, 1))]))
        .unwrap();
    assert!(
        !dir.join(TEXT_FOLDER).join(&finished_name).exists(),
        "{:?}",
        text_files(&dir)
    );
    assert_eq!(text_files(&dir), named_texts(&dir));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 前の版の zz が残した持ち分（持ち分ごとの `lock` のあるもの・ないもの・`lock` だけのもの・空のもの。どの持ち主も
/// 終わっている）は、最初の書き出しで、今の `session.json` が指さないファイルが消え（前の版の `lock` も）、空になった
/// フォルダも消える。指している本文は残る。自分の持ち分には `lock` を置かない
#[test]
fn leftovers_of_earlier_runs_are_removed_unless_named() {
    let dir = temp_dir("earlier-runs");
    let mut earlier = claimed(&dir);
    earlier
        .persist(&session(vec![untitled(1, live("named", 1, 0))]))
        .unwrap();
    drop(earlier);
    let named = named_texts(&dir).remove(0);
    let texts_dir = dir.join(TEXT_FOLDER);
    let earlier_dir = texts_dir.join(named.split('/').next().unwrap());
    // 前の版の形にする: 持ち分ごとの `lock` と、どれも指さない本文
    std::fs::write(earlier_dir.join(LOCK), "").unwrap();
    std::fs::write(earlier_dir.join("9-1.txt"), "stray").unwrap();
    let old_folders: [(&str, &[&str]); 4] = [
        ("locked", &["1-1.txt", LOCK]),
        ("lockless", &["1-1.txt"]),
        ("only-lock", &[LOCK]),
        ("empty", &[]),
    ];
    for (folder, files) in old_folders {
        std::fs::create_dir_all(texts_dir.join(folder)).unwrap();
        for file in files {
            std::fs::write(texts_dir.join(folder).join(file), "old").unwrap();
        }
    }
    let (mut next, back) = restore(&dir);
    next.persist(&back).unwrap();
    let own = next.owner.as_ref().unwrap().dir.clone();
    for (folder, _) in old_folders {
        assert!(!texts_dir.join(folder).exists(), "{folder}");
    }
    assert!(!earlier_dir.join("9-1.txt").exists());
    assert!(!earlier_dir.join(LOCK).exists(), "前の版の lock も消す");
    assert!(!own.join(LOCK).exists(), "自分の持ち分に lock を置かない");
    assert_eq!(text_files(&dir), [named]);
    assert_eq!(
        owner_folders(&texts_dir).len(),
        2,
        "前の起動の持ち分と自分の持ち分"
    );
    assert_eq!(texts(&read_back(&dir)), [Ok("named".to_string())]);
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` が読めなければ、前の起動の持ち分を `session.broken/` へ移す（次の書き出しで消さない）。
/// 前の版の zz の持ち分（持ち主の終わった `lock` のあるもの）も、`lock` ごと移す
#[test]
fn texts_of_an_unreadable_session_are_kept_aside() {
    let dir = temp_dir("broken-texts");
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let name = named_texts(&dir).remove(0);
    drop(finished);
    let older = dir.join(TEXT_FOLDER).join("older");
    std::fs::create_dir_all(&older).unwrap();
    std::fs::write(older.join("1-1.txt"), "older").unwrap();
    std::fs::write(older.join(LOCK), "").unwrap();
    std::fs::write(dir.join(FILE_NAME), "{\"version\":6,\"tabs\":[").unwrap();
    let mut store = claimed(&dir);
    assert!(store.load(&languages()).is_err());
    assert!(!older.exists(), "{:?}", text_files(&dir));
    store
        .persist(&session(vec![untitled(1, live("new", 1, 0))]))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join(BROKEN_FOLDER).join(name)).unwrap(),
        "precious"
    );
    let kept = dir.join(BROKEN_FOLDER).join("older");
    assert_eq!(
        std::fs::read_to_string(kept.join("1-1.txt")).unwrap(),
        "older"
    );
    assert!(kept.join(LOCK).exists());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 戻せなかった本文は 1 つずつ `session.broken/<持ち分>/<ファイル>` へ移せる。そのあとで同じ持ち分を
/// `session.broken/` へ移すときは、中身を合わせる（先に移したものも、あとの本文も残る）
#[test]
fn a_damaged_text_is_kept_aside_alone_and_then_with_its_folder() {
    let dir = temp_dir("kept-alone");
    let mut finished = claimed(&dir);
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
    assert!(claimed(&dir).load(&languages()).is_err());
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
    let mut first = claimed(&dir);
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
    let again = read_back(&dir);
    assert_eq!(texts(&again), [Ok("precious".to_string())]);
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 書き出しのたびに `session.json` は 1 つの持ち分の本文だけを指し、指す本文はどれもある
#[test]
fn the_index_names_only_existing_texts_after_each_write() {
    let dir = temp_dir("existing");
    let mut store = claimed(&dir);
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
    let year_ago = std::time::SystemTime::now() - std::time::Duration::from_hours(365 * 24);
    let age = |path: &Path| {
        let times = std::fs::FileTimes::new().set_modified(year_ago);
        File::open(path).unwrap().set_times(times).unwrap();
    };
    // 1 つずつ移した本文のある持ち分（あとで中身を合わせて移す）
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![
            untitled(1, live("one", 1, 0)),
            untitled(2, live("two", 2, 0)),
        ]))
        .unwrap();
    let mut names = named_texts(&dir);
    for name in &names {
        age(&dir.join(TEXT_FOLDER).join(name));
    }
    finished
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&names[0]))
        .unwrap();
    drop(finished);
    // フォルダごと移す持ち分: 次の zz が、前のタブを戻したままタブを足して書く（前の持ち分も指し続ける）
    let (mut other, back) = restore(&dir);
    let mut tabs = back.tabs;
    tabs.push(untitled(3, live("three", 3, 0)));
    other.persist(&session(tabs)).unwrap();
    let three = named_texts(&dir)
        .into_iter()
        .find(|name| name.ends_with("/3-1.txt"))
        .unwrap();
    age(&dir.join(TEXT_FOLDER).join(&three));
    names.push(three);
    drop(other);
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    age(&dir.join(FILE_NAME));
    assert!(claimed(&dir).load(&languages()).is_err());
    assert_eq!(clean_up(&dir, std::time::SystemTime::now()), 0);
    for name in &names {
        assert!(dir.join(BROKEN_FOLDER).join(name).exists(), "{name}");
    }
    assert!(broken_path(&dir.join(FILE_NAME)).exists());
    // 30 日を超えたあとの片付けでは消える
    let later =
        std::time::SystemTime::now() + cleanup::KEEP_FOR + std::time::Duration::from_mins(1);
    assert!(clean_up(&dir, later) > 0);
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
    let mut first = claimed(&dir);
    first
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    drop(first);
    let kept = broken_path(&dir.join(FILE_NAME));
    std::fs::rename(dir.join(FILE_NAME), &kept).unwrap();
    let mut store = claimed(&dir);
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

/// 戻せなかった本文は、前の起動の持ち分のものも（戻したタブは、前の起動の持ち分の本文を指す）、自分の持ち分の
/// ものも、写さずに `session.broken/<持ち分>/` へ移す（持ち主は 1 つなので、ほかに使っている zz はいない）
#[test]
fn a_damaged_text_of_a_previous_run_is_moved_aside() {
    let dir = temp_dir("kept-copy");
    let mut earlier = claimed(&dir);
    earlier
        .persist(&session(vec![untitled(1, live("one", 1, 0))]))
        .unwrap();
    let theirs = named_texts(&dir).remove(0);
    drop(earlier);
    let (mut ours, back) = restore(&dir);
    let mut tabs = back.tabs;
    tabs.push(untitled(2, live("two", 2, 0)));
    ours.persist(&session(tabs)).unwrap();
    let own = named_texts(&dir)
        .into_iter()
        .find(|name| *name != theirs)
        .unwrap();
    let kept = ours
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&theirs))
        .unwrap();
    assert_eq!(kept, dir.join(BROKEN_FOLDER).join(&theirs));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "one");
    assert!(
        !dir.join(TEXT_FOLDER).join(&theirs).exists(),
        "写さずに移す"
    );
    let kept = ours
        .keep_text_aside(&dir.join(TEXT_FOLDER).join(&own))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "two");
    assert!(!dir.join(TEXT_FOLDER).join(&own).exists());
    drop(ours);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 前の版の zz が動いている持ち分（`lock` をつかめない）の本文は、壊れていても移さずに断る（その zz の
/// `session.json` がまだ指しているかもしれない。本文はそのまま残る）。その zz が終われば移す
#[test]
fn a_damaged_text_of_an_older_running_zz_is_not_moved() {
    let dir = temp_dir("older-damaged");
    let older = dir.join(TEXT_FOLDER).join("older");
    std::fs::create_dir_all(&older).unwrap();
    std::fs::write(older.join("1-1.txt"), "older").unwrap();
    let lock = File::create(older.join(LOCK)).unwrap();
    lock.try_lock().unwrap();
    let store = claimed(&dir);
    assert!(store.keep_text_aside(&older.join("1-1.txt")).is_err());
    assert_eq!(
        std::fs::read_to_string(older.join("1-1.txt")).unwrap(),
        "older"
    );
    assert!(!dir.join(BROKEN_FOLDER).join("older").exists());
    // 前の版の zz が終わった
    drop(lock);
    let kept = store.keep_text_aside(&older.join("1-1.txt")).unwrap();
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "older");
    assert!(!older.join("1-1.txt").exists());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 動いている間に自分の持ち分のフォルダが外から消えたら（手で消した・古い版の zz の片付け）、持ち分と控えを
/// 作り直して全部の本文を書き直す（本文の変わらない書き出しが、消えたファイルを指したまま `session.json` だけを
/// 置き換えると、終了したときにメモリーにあった本文がどこにも残らない）
#[test]
fn a_lost_owner_folder_is_made_again() {
    let dir = temp_dir("lost-owner");
    let mut store = claimed(&dir);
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
    assert_eq!(
        texts(&read_back(&dir)),
        [Ok("one".to_string()), Ok("two!".to_string())]
    );
    // どの本文も変わっていないとき
    std::fs::remove_dir_all(owner_dir(&dir)).unwrap();
    store.persist(&changed).unwrap();
    assert_eq!(
        texts(&read_back(&dir)),
        [Ok("one".to_string()), Ok("two!".to_string())]
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` が読めなかったときに `session/` を読めなければ（どの持ち分を移すべきか分からない）、その起動の
/// 間は、自分のほかの持ち分を片付けない
#[test]
fn texts_are_not_removed_when_the_texts_folder_cannot_be_listed() {
    let dir = temp_dir("unlistable-texts");
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    drop(finished);
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    set_mode(&dir.join(TEXT_FOLDER), 0o000);
    let mut next = claimed(&dir);
    assert!(next.load(&languages()).is_err());
    set_mode(&dir.join(TEXT_FOLDER), 0o755);
    next.persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&precious).unwrap(), "precious");
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `session.json` を読めなかった（ないのではない。権限・入出力のエラー）ときも、壊れていたときと同じく、前の起動の
/// 持ち分を `session.broken/` へ移し、`session.json` を `session.json.broken` へ移して残す（次の書き出しで
/// 前の本文を消さず、`session.json` も上書きしない）
#[test]
fn texts_are_kept_aside_when_the_index_cannot_be_read() {
    let dir = temp_dir("unreadable-index");
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let name = named_texts(&dir).remove(0);
    let index = std::fs::read(dir.join(FILE_NAME)).unwrap();
    drop(finished);
    let mut next = claimed(&dir);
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
/// 前の起動の持ち分の本文を消さない（自分の持ち分は消す）。読めるようになったら、また片付ける
#[test]
fn texts_are_not_removed_while_a_kept_index_cannot_be_read() {
    let dir = temp_dir("unreadable-kept-index");
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    // session.json.broken が指さないもの
    let stray = precious.with_file_name("9-1.txt");
    std::fs::write(&stray, "stray").unwrap();
    drop(finished);
    std::fs::rename(dir.join(FILE_NAME), broken_path(&dir.join(FILE_NAME))).unwrap();
    let mut next = claimed(&dir);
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

/// `session.json` が読めなかったときに持ち分を `session.broken/` へ移せなければ、その起動の間は、自分のほかの
/// 持ち分を片付けない（読めなかった `session.json` が指していたかもしれない本文を、その起動の書き出しで消さない）。
/// 次の起動では、ほかの前の起動の残りと同じに、指さなければ最初の書き出しで消える
#[test]
fn texts_that_cannot_be_kept_aside_are_not_removed() {
    let dir = temp_dir("unmovable-owner");
    let mut finished = claimed(&dir);
    finished
        .persist(&session(vec![untitled(1, live("precious", 1, 0))]))
        .unwrap();
    let precious = dir.join(TEXT_FOLDER).join(&named_texts(&dir)[0]);
    drop(finished);
    // session.broken がフォルダでないので、移せない
    std::fs::write(dir.join(BROKEN_FOLDER), "not a folder").unwrap();
    std::fs::write(dir.join(FILE_NAME), "{").unwrap();
    let mut next = claimed(&dir);
    assert!(next.load(&languages()).is_err());
    next.persist(&session(vec![untitled(2, live("new", 2, 0))]))
        .unwrap();
    next.persist(&session(vec![untitled(2, live("newer", 2, 1))]))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&precious).unwrap(), "precious");
    drop(next);
    std::fs::remove_dir_all(dir).unwrap();
}
