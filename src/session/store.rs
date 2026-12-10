//! セッションの置き場所: データフォルダの `session.json`（付帯情報と、本文のファイルの名前と長さ）と、本文を
//! 置く `session/` フォルダ。
//!
//! ```text
//! <データフォルダ>/session.lock
//! <データフォルダ>/session.json
//! <データフォルダ>/session/<持ち分>/lock
//! <データフォルダ>/session/<持ち分>/<タブの ID>-<通し番号>.txt
//! ```
//!
//! 読み書きするのは、`session.lock` をつかんだ持ち主だけ（[`Store::claim`]）。ほかの zz が持ち主の置き場は、
//! 読まず、書く・消す・移すを断る。
//!
//! 本文はタブごとのファイルに UTF-8 のまま書く（エディタの本文そのまま。BOM も改行の変換もない）。名前は書くたびに
//! 変え、書いたファイルは書き換えない。書く順は 本文（ディスクまで書き切る）→ `session.json`（別名で書いて
//! ディスクまで書き切ってから置き換え、置き換えた名前も書き切る）→ 要らなくなった本文を消す。どこで止まっても、
//! 残った `session.json` は前の本文か今度の本文のどちらかをそろって指す（書きかけの本文と消し損ねた本文は、
//! どの `session.json` も指さないので、あとで消す）。
//!
//! 同じデータフォルダを使う zz がいくつも動くことがある（Linux では、端末から起動するたびに別のプロセスが同じ
//! セッションを戻す）。互いの本文を消さないよう、プロセスごとに持ち分のフォルダを作り、その `lock` を動いている間
//! つかんでおく。
//! - 書くのは自分の持ち分にだけ。`lock` を使えないファイルシステムでは、`lock` を置かない持ち分にする（ほかの zz
//!   は触らない。起動のときの片付けが古いものとして消さないよう、書き出すたびにフォルダの更新時刻を今にする）
//! - 戻すときは、指された本文を自分の持ち分へハードリンクしてから使う（ほかの zz が元の名前を消しても中身は残る。
//!   リンクできなければ写す）。
//!   リンクする前に消されていたら（ほかの zz が新しいセッションを書いた）、`session.json` を読み直す
//! - 消すのは、自分の持ち分のうち今書いた `session.json` が指さないものと、`lock` をつかめた（持ち主が終わった）
//!   持ち分のうち今書いた `session.json` が指さないものだけ。`lock` のない持ち分（作っている途中かもしれない）には
//!   触らない
//! - `session.json` が読めなかったときは（壊れていた・権限や入出力のエラーで読めなかった）、持ち主の終わった
//!   持ち分を `session.broken/` へ移し、`session.json` を `session.json.broken` へ移す（読めなかった
//!   `session.json` が指していた本文を、次の書き出しで消さず、`session.json` も上書きしない）。
//!   `session.json` を移せなければ本文だけを移して続ける。持ち分を移せなければ、`lock` を消して `lock` のない
//!   持ち分にする
//! - 選ばれたときに壊れていた本文は、1 つずつ `session.broken/<持ち分>/` へ移す（[`Store::keep_text_aside`]。自分の
//!   持ち分のものでなければ写す）
//! - 移して残した `session.json.broken` が今の版なら（前の版の zz が読めずに移した）、それが指す本文も消さない。
//!   消さないのは、`session.json.broken` がほかのものに置き換わるか、片付けで消える（30 日）まで。
//!   `session.json.broken` があるのに読めなければ、どれを指すか分からないので、その書き出しでは持ち主の終わった
//!   持ち分の本文を消さない
//! - 移して残したもの（`session.json.broken`・`session.broken/` の中身）と `lock` のない持ち分は、どの
//!   `session.json` も指さないまま 30 日たったら、起動のときに裏で片付ける（[`cleanup`]）。`session.json` か
//!   `session.json.broken` があるのに読めなければ、その回は何も片付けない

use std::collections::HashSet;
use std::fs::{File, TryLockError};
use std::io::{BufWriter, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use zz_core::app::document::DiskStamp;
use zz_core::app::tabs::TabId;
use zz_core::syntax::Languages;

use super::{
    BROKEN_FOLDER, Broken, FILE_NAME, HEAD_BYTES, HOLDER_LOCK, Holder, Ledger, Session,
    SessionText, TEXT_FOLDER, TextFile, TextRef, Written, broken_path, format_id, keep_broken,
    kept_text_path, read_json, text_names, write_json,
};

/// 持ち分のフォルダの中の、持ち主が動いている間つかんでおくファイル
const LOCK: &str = "lock";

/// 持ち分を作る・戻す本文をリンクするのを試す回数（ほかの zz と重なったら、やり直す）
const ATTEMPTS: usize = 3;

/// 本文を書くときのバッファ（Rope の塊は 1 KiB ほどなので、まとめて書く）
const WRITE_BUFFER: usize = 256 * 1024;

/// データフォルダの `session.json` と `session/`。書いた本文の控えと、このプロセスの持ち分を持つ
pub(super) struct Store {
    /// `session.json`
    index: PathBuf,
    /// `session/`
    folder: PathBuf,
    /// セッションの持ち主がつかむ `session.lock`
    holder_lock: PathBuf,
    /// `session.lock` をどうつかんだか（[`Self::claim`]）
    hold: Hold,
    /// このプロセスの持ち分（初めて要るときに作る）
    owner: Option<Owner>,
    /// 書いた本文の控え
    ledger: Ledger,
    /// 移して残した `session.json.broken` の印と、それが指す本文の名前（印が変わったときだけ読み直す）。
    /// 名前が `None` なら、その印のときに読めなかった（次の書き出しで読み直す）
    kept_index: Option<(DiskStamp, Option<Vec<String>>)>,
    /// ファイルシステムへの頼み（テストは失敗するものに差し替える）
    fs: Fs,
}

/// ファイルシステムへの頼みのうち、テストで失敗させたいもの
#[derive(Clone, Copy)]
struct Fs {
    /// ハードリンクを作る（元、作る名前）
    link: fn(&Path, &Path) -> std::io::Result<()>,
    /// 書いたファイル・名前を変えたフォルダをディスクまで書き切る（`path` はその場所）
    sync: fn(&Path, &File) -> std::io::Result<()>,
    /// 持ち分の `lock`・持ち主の `session.lock` をつかむ（待たない）
    try_lock: fn(&File) -> Result<(), TryLockError>,
    /// 移して残した `session.json.broken` を読む
    read_kept_index: fn(&Path) -> std::io::Result<Vec<u8>>,
}

impl Default for Fs {
    fn default() -> Self {
        Self {
            link: |from, to| std::fs::hard_link(from, to),
            sync: |_, file| {
                if file.metadata()?.is_dir() {
                    file.sync_all()
                } else {
                    file.sync_data()
                }
            },
            try_lock: File::try_lock,
            read_kept_index: |path| std::fs::read(path),
        }
    }
}

/// プロセスの持ち分のフォルダ（`session/<名前>/`）。中の `lock` を動いている間つかんでおく
struct Owner {
    name: String,
    dir: PathBuf,
    /// つかんでいる `lock`（プロセスが終わると放す）。`lock` を使えないファイルシステムでは `None`
    lock: Option<File>,
    /// 最後に使った本文のファイルの通し番号
    serial: u64,
}

/// セッションの錠（`session.lock`）をどうつかんだか
enum Hold {
    /// まだつかもうとしていない（置き場のテスト）。持ち主として読み書きする
    Untried,
    /// このプロセスが持ち主
    Mine {
        /// つかんでいる錠（プロセスが終わると OS が放す）。錠を使えなければ `None`（守りなし）
        _lock: Option<File>,
    },
    /// ほかの zz が持ち主（読まない・書かない・消さない・移さない）
    Others,
}

impl Store {
    /// データフォルダ `data_dir` の置き場所（まだ何も作らない）
    pub(super) fn new(data_dir: &Path) -> Self {
        Self {
            index: data_dir.join(FILE_NAME),
            folder: data_dir.join(TEXT_FOLDER),
            holder_lock: data_dir.join(HOLDER_LOCK),
            hold: Hold::Untried,
            owner: None,
            ledger: Ledger::default(),
            kept_index: None,
            fs: Fs::default(),
        }
    }

    /// セッションの持ち主になる: データフォルダを作り、`session.lock` を開いて（なければ作る）つかむ（待たない）。
    /// つかんだ錠は置き場が持ち続ける。ほかの zz がつかんでいれば [`Holder::Another`]。錠を使えない・錠のファイルを
    /// 置けなければ、守りなしで持ち主になる（[`super::claim`]）。2 度目からは、つかみ直さずに同じ答えを返す
    pub(super) fn claim(&mut self) -> Holder {
        if matches!(self.hold, Hold::Untried) {
            self.hold = match lock_holder(self.fs, &self.holder_lock) {
                Ok(lock) => {
                    log::debug!("session.claimed");
                    Hold::Mine { _lock: Some(lock) }
                }
                Err(TryLockError::WouldBlock) => {
                    log::info!("session.held");
                    Hold::Others
                }
                Err(TryLockError::Error(error)) => {
                    log::warn!("session.lock_failed error={}", crate::logger::value(&error));
                    Hold::Mine { _lock: None }
                }
            };
        }
        match self.hold {
            Hold::Others => Holder::Another,
            Hold::Untried | Hold::Mine { .. } => Holder::This,
        }
    }

    /// 書いてよいか: ほかの zz が持ち主なら `Err`（書かない・消さない・移さない。Shell はそもそも頼まない）
    fn writable(&self) -> std::io::Result<()> {
        match self.hold {
            Hold::Others => Err(std::io::Error::other("another zz is using the session")),
            Hold::Untried | Hold::Mine { .. } => Ok(()),
        }
    }

    /// 保存しておいたセッションを読む。本文は自分の持ち分へリンクして先頭だけを読む（[`super::load`]）。
    /// ほかの zz が持ち主なら何も読まない（読めないときの退避で、持ち主の `session.json` と本文を動かさない）
    pub(super) fn load(&mut self, languages: &Languages) -> Result<Option<Session>, Broken> {
        if self.writable().is_err() {
            return Ok(None);
        }
        let index = self.index.clone();
        self.load_with(languages, || std::fs::read(&index))
    }

    /// [`Self::load`]。`session.json` は `read` で読む（テストは、読むたびに違う中身を渡す）
    fn load_with(
        &mut self,
        languages: &Languages,
        mut read: impl FnMut() -> std::io::Result<Vec<u8>>,
    ) -> Result<Option<Session>, Broken> {
        let mut attempt = 1;
        loop {
            let bytes = match read() {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                // 読めないだけで中身は無事かもしれない: 壊れていたときと同じく、本文と `session.json` を移して
                // 残す（次の書き出しで、前の本文を消さず、`session.json` も上書きしない）。`session.json` を
                // 移せなければ、本文だけを移して続ける
                Err(error) => {
                    log::warn!(
                        "session.read_failed name={FILE_NAME} reason=io error={}",
                        crate::logger::value(&error)
                    );
                    self.keep_texts_aside();
                    return Err(Broken {
                        kept: keep_broken(&self.index),
                        reason: error.to_string(),
                    });
                }
            };
            let session = match read_json(&bytes, &self.folder, languages) {
                Ok(session) => session,
                Err(error) => {
                    // 誤りの文は、誤った所の値（パスや本文）を引くことがあるので trace の行にだけ
                    log::warn!(
                        "session.read_failed name={FILE_NAME} reason={}",
                        error.log_reason()
                    );
                    log::trace!(
                        "session.read_failed name={FILE_NAME} error={}",
                        crate::logger::value(&error)
                    );
                    self.keep_texts_aside();
                    return Err(Broken {
                        kept: keep_broken(&self.index),
                        reason: error.to_string(),
                    });
                }
            };
            let adoption = self.adopt(session);
            if !adoption.missing || attempt >= ATTEMPTS {
                return Ok(Some(adoption.session));
            }
            // 読んでからリンクするまでの間に、ほかの zz が新しいセッションを書いて前の本文を消した
            log::info!("session.read_again reason=saved_text_removed");
            remove_files(&adoption.linked);
            attempt += 1;
        }
    }

    /// 戻すセッションの本文のファイルを自分の持ち分へリンクし、先頭を読む。リンクできなければ（ハードリンクの
    /// ないファイルシステム）写す。持ち分を作れない・写せないなら、元のファイルを指したまま
    fn adopt(&mut self, mut session: Session) -> Adoption {
        let mut owner = match owner(self.fs, &mut self.owner, &self.folder) {
            Ok(owner) => Some(owner),
            Err(error) => {
                log::warn!(
                    "session.texts_folder_failed error={}",
                    crate::logger::value(&error)
                );
                None
            }
        };
        let mut missing = false;
        let mut linked = Vec::new();
        for session_tab in &mut session.tabs {
            let Some(SessionText::File(file)) = &mut session_tab.text else {
                continue;
            };
            match adopt_file(self.fs, owner.as_deref_mut(), session_tab.tab.id, file) {
                Ok(link) => linked.extend(link),
                Err(error) => {
                    log::warn!(
                        "session.text_restore_failed error={}",
                        crate::logger::value(&error)
                    );
                    missing |= error.kind() == std::io::ErrorKind::NotFound;
                }
            }
        }
        // リンクした・写した名前も、次の session.json が指す前にディスクまで書き切る
        if let Some(owner) = owner
            && !linked.is_empty()
        {
            sync_folder(self.fs, &owner.dir);
        }
        Adoption {
            session,
            missing,
            linked,
        }
    }

    /// セッションを書き出す: 本文 → `session.json` → 要らなくなった本文を消す（[`super::persist`]）。
    /// ほかの zz が持ち主なら、何も書かずに `Err`
    pub(super) fn persist(&mut self, session: &Session) -> std::io::Result<()> {
        self.writable()?;
        self.persist_at(session, SystemTime::now())
    }

    /// [`Self::persist`]。`now` は今の時刻（`lock` のない持ち分に付ける。[`Self::mark_in_use`]）
    fn persist_at(&mut self, session: &Session, now: SystemTime) -> std::io::Result<()> {
        let (written, created) = self.write_texts(session)?;
        self.mark_in_use(now);
        if let Err(error) = self.write_index(session, &written) {
            remove_files(&created);
            return Err(error);
        }
        self.finish(written);
        Ok(())
    }

    /// 本文が変わったタブの本文を、自分の持ち分に書く（ディスクまで書き切る）。返すのは本文の参照と、作った
    /// ファイル。書けなければ、作ったファイルを消して失敗を返す。
    ///
    /// 持ち分のフォルダが消えていたら（`lock` のない持ち分が、動いている間に片付けられた）、持ち分と控えを捨てて
    /// 作り直し、メモリーにある本文を全部書き直す（書く途中で消えたときも 1 度だけ。[`Self::forget_lost_owner`]）
    fn write_texts(&mut self, session: &Session) -> std::io::Result<(Written, Vec<PathBuf>)> {
        self.forget_lost_owner(session);
        match self.write_changed_texts(session) {
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && self.forget_lost_owner(session) =>
            {
                self.write_changed_texts(session)
            }
            written => written,
        }
    }

    /// 自分の持ち分のフォルダが消えていたら、持ち分と控えを捨てる（次に書くとき、作り直してメモリーにある本文を
    /// 全部書く）。捨てたら `true`。
    ///
    /// 戻したがまだ選んでいないタブの本文（[`SessionText::File`]。メモリーには先頭しかない）は、消えたフォルダに
    /// あったなら書き直せない。ほかの本文にすり替えず、消えたファイルを指したまま書く（選ばれたとき・次の起動で、
    /// 本文がないと知らせる）。いくつ読めなくなったかを書き残す
    fn forget_lost_owner(&mut self, session: &Session) -> bool {
        let lost = self.owner.as_ref().is_some_and(|owner| is_gone(&owner.dir));
        if lost {
            let missing = session
                .tabs
                .iter()
                .filter_map(|session_tab| match &session_tab.text {
                    Some(SessionText::File(file)) => Some(file),
                    _ => None,
                })
                .filter(|file| is_gone(&file.path))
                .count();
            log::warn!("session.texts_folder_remade missing_texts={missing}");
            self.owner = None;
            self.ledger = Ledger::default();
        }
        lost
    }

    /// `lock` のない自分の持ち分なら、フォルダの更新時刻を `now` にする。起動のときの片付けは、`lock` のない持ち分を
    /// どの `session.json` も指さないまま 30 日変わらなかったら消す（[`cleanup`]）。本文を書かない書き出しが続いても、
    /// 使っている持ち分を古いものとして消させない（消されると、戻したがまだ選んでいないタブの本文はどこにも残らない）。
    /// できなくても続ける
    fn mark_in_use(&self, now: SystemTime) {
        let Some(owner) = self.owner.as_ref().filter(|owner| owner.lock.is_none()) else {
            return;
        };
        if let Err(error) = File::open(&owner.dir).and_then(|dir| dir.set_modified(now)) {
            log::debug!(
                "session.texts_folder_mark_failed error={}",
                crate::logger::value(&error)
            );
        }
    }

    /// [`Self::write_texts`] の 1 回分
    fn write_changed_texts(
        &mut self,
        session: &Session,
    ) -> std::io::Result<(Written, Vec<PathBuf>)> {
        let fs = self.fs;
        let owner = owner(self.fs, &mut self.owner, &self.folder)?;
        let mut created = Vec::new();
        let written = self.ledger.write(session, |id, text| {
            let (path, name) = owner.next_file(id);
            let len = write_text(fs, &path, text)?;
            created.push(path);
            Ok(TextRef::new(name, len))
        });
        match written {
            Ok(written) => {
                if !created.is_empty() {
                    sync_folder(fs, &owner.dir);
                }
                Ok((written, created))
            }
            Err(error) => {
                remove_files(&created);
                Err(error)
            }
        }
    }

    /// `session.json` を置き換える。別名で書いてディスクまで書き切ってから置き換え、置き換えた名前（データ
    /// フォルダ）も書き切る（このあとで前の本文を消すので、止まっても、消した本文を指す `session.json` は残らない）
    fn write_index(&self, session: &Session, written: &Written) -> std::io::Result<()> {
        let dir = self.index.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(dir)?;
        let temporary = temporary_name(&self.index);
        let replaced = File::create(&temporary)
            .and_then(|file| {
                let mut out = BufWriter::new(file);
                write_json(&mut out, session, &written.texts)?;
                let file = out
                    .into_inner()
                    .map_err(std::io::IntoInnerError::into_error)?;
                (self.fs.sync)(&temporary, &file)
            })
            .and_then(|()| std::fs::rename(&temporary, &self.index));
        if replaced.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        replaced?;
        sync_folder(self.fs, dir);
        Ok(())
    }

    /// 書き出しが終わった: 控えを置き換え、どれも指さなくなった本文を消す
    fn finish(&mut self, written: Written) {
        let mut referenced: HashSet<String> = written
            .texts
            .iter()
            .flatten()
            .map(|text| text.file.clone())
            .collect();
        // 移して残した `session.json.broken` が今の版なら、それが指す本文も消さない（前の版の zz は今の版を
        // 読めずに移し、本文を残さずに前の版で書く。移したものを戻せば、そのセッションを読める）
        // あるのに読めなければ、どの本文を指すか分からないので、この書き出しでは持ち主の終わった持ち分を消さない
        // （自分の持ち分は消す。書き出しのたびに増えるので。自分の持ち分を指す `session.json.broken` は、動いている
        // 間にほかの zz が移したものだけ）
        let known = match self.kept_index_names() {
            Some(names) => {
                referenced.extend(names.iter().cloned());
                true
            }
            None => false,
        };
        self.ledger.commit(written);
        self.collect_garbage(&referenced, known);
    }

    /// 移して残した `session.json.broken` が指す本文の名前（なければ空）。あるのに読めなければ `None`。
    /// 印（更新時刻・大きさ・inode）が前と同じなら読み直さない（書き出しのたびに全部を読んで解読しない）
    fn kept_index_names(&mut self) -> Option<&[String]> {
        let path = broken_path(&self.index);
        let Some(stamp) = crate::file::stamp(&path) else {
            self.kept_index = None;
            // ないのか、あるのに調べられないのか
            return matches!(path.try_exists(), Ok(false)).then_some(&[]);
        };
        let failed_before = matches!(&self.kept_index, Some((known, None)) if *known == stamp);
        let read_before = matches!(&self.kept_index, Some((known, Some(_))) if *known == stamp);
        if !read_before {
            let names = match (self.fs.read_kept_index)(&path) {
                Ok(bytes) => Some(text_names(&bytes)),
                Err(error) => {
                    // 続けて読めないときは書き残さない（書き出しのたびに残さない）
                    if !failed_before {
                        // 読めないので、終わった zz の残した本文を片付けない
                        log::warn!(
                            "session.cleanup_skipped reason=broken_unreadable error={}",
                            crate::logger::value(&error)
                        );
                    }
                    None
                }
            };
            self.kept_index = Some((stamp, names));
        }
        self.kept_index
            .as_ref()
            .and_then(|(_, names)| names.as_deref())
    }

    /// 今書いた `session.json` が指さない本文を消す（自分の持ち分と、持ち主の終わった持ち分だけ）。
    /// 持ち主の終わった持ち分が空になったら、`lock` とフォルダも消す。`finished_too` でなければ、持ち主の終わった
    /// 持ち分には触らない
    fn collect_garbage(&self, referenced: &HashSet<String>, finished_too: bool) {
        let own = self.owner.as_ref().map(|owner| owner.name.as_str());
        for (dir, name) in owner_folders(&self.folder) {
            if Some(name.as_str()) == own {
                remove_unreferenced(&dir, &name, referenced);
            } else if finished_too
                && let Some(_lock) = lock_finished(self.fs, &dir)
                && remove_unreferenced(&dir, &name, referenced)
            {
                let _ = std::fs::remove_file(dir.join(LOCK));
                let _ = std::fs::remove_dir(&dir);
            }
        }
    }

    /// 戻せなかった本文のファイル `path` を `session.broken/<持ち分>/<ファイル>` へ移す（[`super::keep_text_aside`]）。
    /// 自分の持ち分のものでなければ（持ち分へリンクも写しもできずに、元の本文を指していた）、移さずに写す（ほかの
    /// zz がまだ使っているかもしれない）。返すのは移した先。ほかの zz が持ち主なら、何もせずに `Err`
    pub(super) fn keep_text_aside(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.writable()?;
        let kept = kept_text_path(path)
            .ok_or_else(|| std::io::Error::other("not a saved text in the data folder"))?;
        let dir = kept.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(dir)?;
        let own = self.owner.as_ref().map(|owner| owner.dir.as_path());
        if path.parent().is_some_and(|from| Some(from) == own) {
            // 印は移す前に付ける（[`move_folder`]）
            cleanup::mark_kept(path);
            std::fs::rename(path, &kept)?;
            // 移す前の名前は、次の書き出しで指さなくなる
            if let Some(from) = path.parent() {
                sync_folder(self.fs, from);
            }
        } else {
            match copy_text(self.fs, path, &kept) {
                // もう写してあった（本文のファイルは書き換えないので、中身は同じ）
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                copied => copied?,
            }
        }
        sync_folder(self.fs, dir);
        Ok(kept)
    }

    /// `session.json` が読めなかった: 持ち主の終わった持ち分を `session.broken/` へ移す（読めなかった
    /// `session.json` が指していたかもしれない本文を、次の書き出しで消さない。移せなければ `lock` のない持ち分にする）
    fn keep_texts_aside(&self) {
        let own = self.owner.as_ref().map(|owner| owner.name.as_str());
        let kept = self.folder.with_file_name(BROKEN_FOLDER);
        for (dir, name) in owner_folders(&self.folder) {
            if Some(name.as_str()) == own {
                continue;
            }
            let Some(_lock) = lock_finished(self.fs, &dir) else {
                continue;
            };
            match move_folder(&dir, &kept.join(&name)) {
                Ok(()) => {
                    log::warn!("session.texts_kept_aside folder={BROKEN_FOLDER}");
                }
                // 移せなければ `lock` を消して、`lock` のない持ち分にする（どの zz の書き出しも消さない。どの
                // `session.json` も指さないまま 30 日たったら片付ける）
                Err(error) => {
                    log::warn!(
                        "session.texts_keep_aside_failed left=unlocked error={}",
                        crate::logger::value(&error)
                    );
                    if let Err(error) = std::fs::remove_file(dir.join(LOCK)) {
                        log::warn!(
                            "session.lock_remove_failed error={}",
                            crate::logger::value(&error)
                        );
                    }
                }
            }
        }
    }
}

/// 持ち分のフォルダ `dir` を `to` へ移す。`to` がもうあれば（戻せなかった本文を 1 つずつ移してあった）、中の本文を
/// 1 つずつ移してから、`lock` とフォルダを消す。移したものは、移した時刻から古さを数える（[`cleanup::mark_kept`]）
fn move_folder(dir: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // 印は移す前に付ける（移したあとに付けると、その間に片付けが古い時刻を見るかもしれない）
    for entry in std::fs::read_dir(dir)?.flatten() {
        cleanup::mark_kept(&entry.path());
    }
    match std::fs::rename(dir, to) {
        Ok(()) => return Ok(()),
        Err(_) if to.is_dir() => {}
        Err(error) => return Err(error),
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name() != LOCK {
            std::fs::rename(entry.path(), to.join(entry.file_name()))?;
        }
    }
    let _ = std::fs::remove_file(dir.join(LOCK));
    std::fs::remove_dir(dir)
}

/// 戻すセッションの本文をリンクした結果
struct Adoption {
    session: Session,
    /// 指された本文のファイルがなかった
    missing: bool,
    /// リンクして作ったファイル
    linked: Vec<PathBuf>,
}

/// このプロセスの持ち分（なければ作る）
fn owner<'a>(
    fs: Fs,
    owner: &'a mut Option<Owner>,
    folder: &Path,
) -> std::io::Result<&'a mut Owner> {
    if owner.is_none() {
        *owner = Some(Owner::create(fs, folder)?);
    }
    owner
        .as_mut()
        .ok_or_else(|| std::io::Error::other("no folder for the saved texts"))
}

impl Owner {
    /// `folder` の下に、ほかと重ならない名前で持ち分を作り、`lock` をつかむ
    fn create(fs: Fs, folder: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let mut failure = std::io::Error::other("cannot make a folder for the saved texts");
        for _ in 0..ATTEMPTS {
            let name = unique_name();
            let dir = folder.join(&name);
            match claim(fs, &dir) {
                Ok(lock) => {
                    return Ok(Self {
                        name,
                        dir,
                        lock,
                        serial: 0,
                    });
                }
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }

    /// 次に書く本文のファイル（場所と、`session.json` に書く名前）。名前は書くたびに変える
    fn next_file(&mut self, id: TabId) -> (PathBuf, String) {
        self.serial += 1;
        let file = format!("{}-{}.txt", format_id(id), self.serial);
        (self.dir.join(&file), format!("{}/{file}", self.name))
    }
}

/// プロセスごとに違う持ち分の名前（プロセスの番号・作った時刻・プロセスの中の通し番号）
fn unique_name() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{nanos:x}-{count}", std::process::id())
}

/// `path` を置き換えるために書く一時ファイルの名前（プロセスの番号と、プロセスの中の通し番号で、ほかと重ならない）
fn temporary_name(path: &Path) -> PathBuf {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{serial}.tmp", std::process::id()));
    path.with_file_name(name)
}

/// 持ち主の錠 `path`（`session.lock`）のフォルダを作り、錠を開いて（なければ空で作る。中身は変えない）つかむ。
/// 受け口の `lock` と同じ口。フォルダを作れない・開けないときも、錠を使えないときと同じ `Error`
fn lock_holder(fs: Fs, path: &Path) -> Result<File, TryLockError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(TryLockError::Error)?;
    }
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(TryLockError::Error)?;
    (fs.try_lock)(&lock)?;
    Ok(lock)
}

/// 持ち分のフォルダ `dir` を作り、`lock` をつかむ。できなければ作ったものを消す
fn claim(fs: Fs, dir: &Path) -> std::io::Result<Option<File>> {
    std::fs::create_dir(dir)?;
    let claimed = lock_new(fs, dir);
    if claimed.is_err() {
        let _ = std::fs::remove_dir_all(dir);
    }
    claimed
}

/// 持ち分の `lock` を作ってつかむ。`lock` を使えないファイルシステム（NFS の一部・FUSE）なら、`lock` を置かずに
/// `None`（ほかの zz は `lock` のない持ち分に触らないので、本文を消されない。終わったあとも片付けられない）
fn lock_new(fs: Fs, dir: &Path) -> std::io::Result<Option<File>> {
    let path = dir.join(LOCK);
    let lock = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    match (fs.try_lock)(&lock) {
        Ok(()) => {}
        Err(std::fs::TryLockError::Error(error)) => {
            log::warn!("session.lock_failed error={}", crate::logger::value(&error));
            drop(lock);
            std::fs::remove_file(&path)?;
            return Ok(None);
        }
        Err(would_block) => return Err(would_block.into()),
    }
    // 作ってからつかむまでの間に、ほかの zz が持ち主の終わった持ち分として消していないか
    if same_file(&lock, &path) {
        Ok(Some(lock))
    } else {
        Err(std::io::Error::other(
            "the folder for the saved texts was removed while making it",
        ))
    }
}

fn same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(held), Ok(named)) => held.dev() == named.dev() && held.ino() == named.ino(),
        _ => false,
    }
}

/// `session/` の下の持ち分のフォルダ（場所と名前）
fn owner_folders(folder: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.path(), entry.file_name().into_string().ok()?)))
        .collect()
}

/// 持ち主の終わった持ち分なら、その `lock` をつかんで返す（動いている・`lock` がない・調べられないなら `None`）
fn lock_finished(fs: Fs, dir: &Path) -> Option<File> {
    let lock = File::open(dir.join(LOCK)).ok()?;
    (fs.try_lock)(&lock).ok()?;
    Some(lock)
}

/// 持ち分 `name` のフォルダ `dir` の本文のうち、`referenced` にないものを消す。`lock` のほかに何も残らなければ `true`
fn remove_unreferenced(dir: &Path, name: &str, referenced: &HashSet<String>) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut emptied = true;
    for entry in entries.flatten() {
        let Ok(file) = entry.file_name().into_string() else {
            emptied = false;
            continue;
        };
        if file == LOCK {
            continue;
        }
        if referenced.contains(&format!("{name}/{file}")) {
            emptied = false;
            continue;
        }
        match std::fs::remove_file(entry.path()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!(
                    "session.text_remove_failed error={}",
                    crate::logger::value(&error)
                );
                emptied = false;
            }
        }
    }
    emptied
}

/// 戻すタブ 1 つの本文のファイルを、持ち分 `owner` へリンクして指し直し、先頭を読む。返すのはリンクしたファイル。
/// 元のファイルがなければ `NotFound`。先頭を読めなければ（読む許しがないなど）、先頭は空のまま指し直した
/// ファイルを指し続ける（選ばれたときにもう 1 度読む。リンクを消すと、指す本文がなくなる）
fn adopt_file(
    fs: Fs,
    owner: Option<&mut Owner>,
    id: TabId,
    file: &mut TextFile,
) -> std::io::Result<Option<PathBuf>> {
    let mut linked = None;
    if let Some(owner) = owner {
        let (path, name) = owner.next_file(id);
        let adopted = match (fs.link)(&file.path, &path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                log::warn!(
                    "session.text_link_failed fallback=copy error={}",
                    crate::logger::value(&error)
                );
                copy_text(fs, &file.path, &path)
            }
            linked => linked,
        };
        match adopted {
            Ok(()) => {
                file.path.clone_from(&path);
                file.reference.file = name;
                linked = Some(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(error),
            // 写せもしなければ、元のファイルを指したまま（ほかの zz が消すかもしれない）
            Err(error) => log::warn!(
                "session.text_copy_failed error={}",
                crate::logger::value(&error)
            ),
        }
    }
    match read_head(&file.path) {
        Ok(head) => file.head = head,
        // 指し直す前の名前がもうない（ほかの zz が消した）
        Err(error) if linked.is_none() && error.kind() == std::io::ErrorKind::NotFound => {
            return Err(error);
        }
        Err(error) => log::warn!(
            "session.text_head_read_failed error={}",
            crate::logger::value(&error)
        ),
    }
    Ok(linked)
}

/// 本文のファイル `from` を新しいファイル `to` に写し、ディスクまで書き切る（ハードリンクできないとき）。
/// 写せなければ写しかけのファイルを消す
fn copy_text(fs: Fs, from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = File::open(from)?;
    let mut copy = File::options().write(true).create_new(true).open(to)?;
    // ファイルからファイルへは、Linux ではカーネルの中で写す（copy_file_range）
    let copied = std::io::copy(&mut source, &mut copy).and_then(|_| (fs.sync)(to, &copy));
    if copied.is_err() {
        let _ = std::fs::remove_file(to);
    }
    copied
}

/// ファイルの先頭（[`HEAD_BYTES`] まで。UTF-8 として読める所まで）
fn read_head(path: &Path) -> std::io::Result<Arc<str>> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(HEAD_BYTES).unwrap_or(u64::MAX);
    File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or_default(),
    };
    Ok(Arc::from(text))
}

/// 本文 1 つを新しいファイル `path` に書き、ディスクまで書き切る。返すのは長さ（バイト）。
/// 書けなければ書きかけのファイルを消す
fn write_text(fs: Fs, path: &Path, text: &SessionText) -> std::io::Result<u64> {
    let file = File::options().write(true).create_new(true).open(path)?;
    let written = write_into(file, text).and_then(|(file, len)| {
        (fs.sync)(path, &file)?;
        Ok(len)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// 本文を `file` に書く。返すのは書き終えたファイルと長さ（バイト）
fn write_into(file: File, text: &SessionText) -> std::io::Result<(File, u64)> {
    let mut out = BufWriter::with_capacity(WRITE_BUFFER, file);
    let len = match text {
        SessionText::Live(live) => {
            for chunk in live.rope.chunks() {
                out.write_all(chunk.as_bytes())?;
            }
            u64::try_from(live.rope.len()).unwrap_or(u64::MAX)
        }
        SessionText::Stored(text) => {
            out.write_all(text.as_bytes())?;
            u64::try_from(text.len()).unwrap_or(u64::MAX)
        }
        // 本文のファイルはふつう書き直さずに指す（[`Ledger`]）。頼まれたら写す
        SessionText::File(source) => std::io::copy(&mut File::open(source.path())?, &mut out)?,
    };
    let file = out
        .into_inner()
        .map_err(std::io::IntoInnerError::into_error)?;
    Ok((file, len))
}

/// フォルダの中の名前の変化（作ったファイル）をディスクまで書き切る。できなくても続ける（本文はもう書き切って
/// あり、できないファイルシステムもある）
fn sync_folder(fs: Fs, dir: &Path) {
    if let Err(error) = File::open(dir).and_then(|file| (fs.sync)(dir, &file)) {
        log::debug!(
            "session.texts_folder_sync_failed error={}",
            crate::logger::value(&error)
        );
    }
}

fn remove_files(paths: &[PathBuf]) {
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}

/// `path` がもうない（調べられないだけなら `false`。リンクはたどらない）
fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

pub(super) mod cleanup;

#[cfg(test)]
mod tests;
