//! セッションの置き場所: データフォルダの `session.json`（付帯情報と、本文のファイルの名前と長さ）と、本文を
//! 置く `session/` フォルダ。
//!
//! ```text
//! <データフォルダ>/session.lock
//! <データフォルダ>/session.json
//! <データフォルダ>/session/<持ち分>/<タブの ID>-<通し番号>.txt
//! ```
//!
//! 読み書きするのは、`session.lock` をつかんだ持ち主だけ（[`Store::claim`]）。持ち主と決まる前の置き場と、ほかの
//! zz が持ち主の置き場は、読まず、書く・消す・移す・片付けるを断る（片付けは、持ち主の置き場が渡す証がないと
//! 始められない。[`Store::cleanup_permit`]）。
//!
//! 本文はタブごとのファイルに UTF-8 のまま書く（エディタの本文そのまま。BOM も改行の変換もない）。名前は書くたびに
//! 変え、書いたファイルは書き換えない。書く順は 本文（ディスクまで書き切る）→ `session.json`（別名で書いて
//! ディスクまで書き切ってから置き換え、置き換えた名前も書き切る）→ 要らなくなった本文を消す。どこで止まっても、
//! 残った `session.json` は前の本文か今度の本文のどちらかをそろって指す（書きかけの本文と消し損ねた本文は、
//! どの `session.json` も指さないので、あとで消す）。
//!
//! 持ち主は 1 つなので、本文は起動ごとに作るフォルダ（持ち分）に書き、ほかの持ち分は前の起動の残り。
//! - 書くのは自分の持ち分にだけ（初めて書くときに作る。動いている間に外から消えたら、作り直して全部書く）
//! - 戻すときは、指された本文の先頭だけをその場で読む（前の起動の持ち分を指したまま。書き出す `session.json` が
//!   指し続ける間は消さない）
//! - 消すのは、`session/` の下の全部の持ち分のうち、今書いた `session.json` が指さないもの。空になった前の起動の
//!   持ち分は、フォルダも消す（前の版の zz が置いた持ち分の `lock` も、指さないファイルとして消える）。ただし、
//!   前の版の zz（`session.lock` を見ず、持ち分の `lock` を動いている間つかむ）が動いている持ち分（`lock` を
//!   つかめない）には触らない
//! - 守りなしの持ち主（`session.lock` を使えなかった。ほかの zz も持ち主として書いているかもしれない）は、自分の
//!   ほかの持ち分に触らない（消さない・移さない）。前の起動の残りは、錠を使える起動まで残る
//! - `session.json` が読めなかったときは（壊れていた・権限や入出力のエラーで読めなかった）、自分のほかの持ち分を
//!   `session.broken/` へ移し、`session.json` を `session.json.broken` へ移す（読めなかった `session.json` が
//!   指していた本文を、次の書き出しで消さず、`session.json` も上書きしない）。`session.json` を移せなければ本文
//!   だけを移して続ける。移さずに残した持ち分があれば（移せなかった・`session/` を読めなかった・前の版の zz が
//!   動いていた・守りなし）、その起動の間は、自分のほかの持ち分を片付けない（次の起動の書き出しでは、指さなければ
//!   消える）
//! - 選ばれたときに壊れていた本文は、1 つずつ `session.broken/<持ち分>/` へ移す（[`Store::keep_text_aside`]）
//! - 移して残した `session.json.broken` が今の版なら（前の版の zz が読めずに移した）、それが指す本文も消さない。
//!   消さないのは、`session.json.broken` がほかのものに置き換わるか、片付けで消える（30 日）まで。
//!   `session.json.broken` があるのに読めなければ、どれを指すか分からないので、その書き出しでは自分のほかの
//!   持ち分の本文を消さない
//! - 移して残したもの（`session.json.broken`・`session.broken/` の中身）は、どの `session.json` も指さないまま
//!   30 日たったら、起動のときに裏で片付ける（[`cleanup`]）。`session.json` か `session.json.broken` があるのに
//!   読めなければ、その回は何も片付けない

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
    SessionText, TEXT_FOLDER, TextRef, Written, broken_path, format_id, keep_broken,
    kept_text_path, read_json, text_names, write_json,
};

/// 前の版の zz が持ち分のフォルダに置いて、動いている間つかんでいたファイル（今の版は置かない。前の版の zz が
/// 動いている持ち分には触らないために見る。[`older_lock`]）
const LOCK: &str = "lock";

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
    /// 書き出しのあとで、自分のほかの持ち分（前の起動の残り）を片付けるか
    leftovers: Leftovers,
    /// ファイルシステムへの頼み（テストは失敗するものに差し替える）
    fs: Fs,
}

/// 自分のほかの持ち分（前の起動の残り）を、書き出しのあとで片付けるか
enum Leftovers {
    /// 片付ける（今書いた `session.json` が指さない本文を消す）
    Collect,
    /// この起動の間は片付けない: `session.json` が読めなかったときに、`session.broken/` へ移せなかった持ち分が
    /// ある（読めなかった `session.json` が指していたかもしれない）
    Spare,
}

/// ファイルシステムへの頼みのうち、テストで失敗させたいもの
#[derive(Clone, Copy)]
struct Fs {
    /// 書いたファイル・名前を変えたフォルダをディスクまで書き切る（`path` はその場所）
    sync: fn(&Path, &File) -> std::io::Result<()>,
    /// 持ち主の `session.lock`・前の版の zz の持ち分の `lock` をつかむ（待たない）
    try_lock: fn(&File) -> Result<(), TryLockError>,
    /// 移して残した `session.json.broken` を読む
    read_kept_index: fn(&Path) -> std::io::Result<Vec<u8>>,
}

impl Default for Fs {
    fn default() -> Self {
        Self {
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

/// この起動の持ち分のフォルダ（`session/<名前>/`）
struct Owner {
    name: String,
    dir: PathBuf,
    /// 最後に使った本文のファイルの通し番号
    serial: u64,
}

/// 前の版の zz が持ち分に置いた `lock`（その zz は `session.lock` を見ず、動いている間これをつかむ）
enum OlderLock {
    /// `lock` がない（今の版の持ち分・前の版が錠を使えずに置かなかった・作っている途中で止まった）
    Absent,
    /// `lock` があり、つかめた（前の版の zz は終わっている）。触る間つかんでおく
    Released { _lock: File },
    /// 前の版の zz が動いているかもしれない（つかめない・開けない）。触らない
    InUse,
}

/// セッションの錠（`session.lock`）をどうつかんだか
enum Hold {
    /// まだつかもうとしていない（[`Store::claim`] の前。差分ビューアとして呼ばれた zz の置き場はこのまま）。
    /// 持ち主と決まっていないので、読まない・書かない・消さない・移さない・片付けない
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
            leftovers: Leftovers::Collect,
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

    /// 読み書きしてよいか: このプロセスが持ち主のときだけ。持ち主と決まっていない・ほかの zz が持ち主なら `Err`
    /// （読まない・書かない・消さない・移さない・片付けない。Shell はそもそも頼まない）
    fn writable(&self) -> std::io::Result<()> {
        match self.hold {
            Hold::Mine { .. } => Ok(()),
            Hold::Untried => Err(std::io::Error::other(
                "the holder of the session is not decided yet",
            )),
            Hold::Others => Err(std::io::Error::other("another zz is using the session")),
        }
    }

    /// 錠を実際につかんでいる持ち主か。守りなしの持ち主（錠を使えない・錠のファイルを開けない・つかむのが
    /// `WouldBlock` 以外で失敗した）なら `false`: 同じデータフォルダで、ほかの zz も持ち主として書いているかも
    /// しれないので、自分のほかの持ち分には触らない（片付けない・移さない）
    fn holds_lock(&self) -> bool {
        matches!(self.hold, Hold::Mine { _lock: Some(_) })
    }

    /// 古い残りものを片付けてよいか: 持ち主なら、片付けの証を渡す（[`cleanup::clean_up`] は証がないと始められない。
    /// 呼ぶ側の順を間違えても、持ち主でない zz は片付けない）。持ち主と決まっていない・ほかの zz が持ち主なら `None`
    pub(super) fn cleanup_permit(&self) -> Option<cleanup::Permit> {
        self.writable().ok()?;
        Some(cleanup::Permit::new(self.index.parent()?))
    }

    /// 保存しておいたセッションを読む。本文は、指されたファイルの先頭だけをその場で読む（[`super::load`]）。
    /// 持ち主でなければ何も読まない（読めないときの退避で、持ち主の `session.json` と本文を動かさない）
    pub(super) fn load(&mut self, languages: &Languages) -> Result<Option<Session>, Broken> {
        if self.writable().is_err() {
            return Ok(None);
        }
        let index = self.index.clone();
        self.load_with(languages, || std::fs::read(&index))
    }

    /// [`Self::load`]。`session.json` は `read` で読む（テストは、読めないときを渡す）
    fn load_with(
        &mut self,
        languages: &Languages,
        read: impl FnOnce() -> std::io::Result<Vec<u8>>,
    ) -> Result<Option<Session>, Broken> {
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
        let mut session = match read_json(&bytes, &self.folder, languages) {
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
        read_heads(&mut session);
        Ok(Some(session))
    }

    /// セッションを書き出す: 本文 → `session.json` → 要らなくなった本文を消す（[`super::persist`]）。
    /// 持ち主でなければ、何も書かずに `Err`
    pub(super) fn persist(&mut self, session: &Session) -> std::io::Result<()> {
        self.writable()?;
        self.forget_lost_owner();
        let (written, created) = self.write_changed_texts(session)?;
        if let Err(error) = self.write_index(session, &written) {
            remove_files(&created);
            return Err(error);
        }
        self.finish(written);
        Ok(())
    }

    /// 自分の持ち分のフォルダが、動いている間に外から消えていたら（手で消した・前の版の zz の片付け）、持ち分と
    /// 控えを捨てる（このあと作り直して、メモリーにある本文を全部書く）。捨てずに書くと、本文の変わらない
    /// 書き出しは、消えたファイルを指したまま `session.json` だけを置き換えるので、終了するとメモリーにあった本文が
    /// どこにも残らない。戻したがまだ選んでいないタブの本文は、前の起動の持ち分にあるので変わらない
    fn forget_lost_owner(&mut self) {
        if self.owner.as_ref().is_some_and(|owner| is_gone(&owner.dir)) {
            log::warn!("session.texts_folder_remade");
            self.owner = None;
            self.ledger = Ledger::default();
        }
    }

    /// 本文が変わったタブの本文を、自分の持ち分に書く（ディスクまで書き切る）。返すのは本文の参照と、作った
    /// ファイル。書けなければ、作ったファイルを消して失敗を返す（書き出しは失敗し、前の `session.json` が残る）
    fn write_changed_texts(
        &mut self,
        session: &Session,
    ) -> std::io::Result<(Written, Vec<PathBuf>)> {
        let fs = self.fs;
        let owner = owner(&mut self.owner, &self.folder)?;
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
        // あるのに読めなければ、どの本文を指すか分からないので、この書き出しでは自分のほかの持ち分を消さない
        // （自分の持ち分は消す。書き出しのたびに増えるので。自分の持ち分を指す `session.json.broken` は、動いている
        // 間にほかの zz が移したものだけ）
        let known = match self.kept_index_names() {
            Some(names) => {
                referenced.extend(names.iter().cloned());
                true
            }
            None => false,
        };
        let others_too = known && self.holds_lock() && matches!(self.leftovers, Leftovers::Collect);
        self.ledger.commit(written);
        self.collect_garbage(&referenced, others_too);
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
                        // 読めないので、前の起動の残した本文を片付けない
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

    /// 今書いた `session.json` が指さない本文を消す。自分の持ち分は、いつも。自分のほかの持ち分（前の起動の残り）は
    /// `others_too` のときだけで、前の版の zz が動いている持ち分には触らない（[`older_lock`]）。空になったほかの
    /// 持ち分は、フォルダも消す（前の版の `lock` も、指さないファイルとして消える）
    fn collect_garbage(&self, referenced: &HashSet<String>, others_too: bool) {
        let own = self.owner.as_ref().map(|owner| owner.name.as_str());
        for (dir, name) in owner_folders(&self.folder) {
            if Some(name.as_str()) == own {
                remove_unreferenced(&dir, &name, referenced);
                continue;
            }
            if !others_too {
                continue;
            }
            // 消す間、前の版の `lock` をつかんでおく
            let older = older_lock(self.fs, &dir);
            if !matches!(older, OlderLock::InUse) && remove_unreferenced(&dir, &name, referenced) {
                let _ = std::fs::remove_dir(&dir);
            }
        }
    }

    /// 戻せなかった本文のファイル `path` を `session.broken/<持ち分>/<ファイル>` へ移す（[`super::keep_text_aside`]）。
    /// 前の起動の持ち分のものも移す（戻したタブの本文はそこにある。持ち主は 1 つなので、ほかに使っている zz は
    /// いない）。前の版の zz が動いている持ち分のものは、移さずに `Err`（その zz がまだ指しているかもしれない）。
    /// 返すのは移した先。持ち主でなければ、何もせずに `Err`
    pub(super) fn keep_text_aside(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.writable()?;
        let kept = kept_text_path(path)
            .ok_or_else(|| std::io::Error::other("not a saved text in the data folder"))?;
        let from = path.parent().unwrap_or_else(|| Path::new("."));
        // 移す間、前の版の `lock` をつかんでおく
        let older = older_lock(self.fs, from);
        if matches!(older, OlderLock::InUse) {
            return Err(std::io::Error::other(
                "an older zz may still be using the saved text",
            ));
        }
        let dir = kept.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(dir)?;
        // 印は移す前に付ける（[`move_folder`]）
        cleanup::mark_kept(path);
        std::fs::rename(path, &kept)?;
        // 移す前の名前は、次の書き出しで指さなくなる
        sync_folder(self.fs, from);
        sync_folder(self.fs, dir);
        drop(older);
        Ok(kept)
    }

    /// `session.json` が読めなかった: 自分のほかの持ち分を `session.broken/` へ移す（読めなかった `session.json` が
    /// 指していたかもしれない本文を、次の書き出しで消さない）。
    ///
    /// 移さずに残したものがあれば、この起動の間は、自分のほかの持ち分を片付けない（[`Leftovers::Spare`]）:
    /// 移せなかった・`session/` を読めなかった・前の版の zz が動いていて飛ばした（その zz がこの起動の間に
    /// 終われば、次の書き出しで片付いてしまう）・守りなしの持ち主なので何も移さなかった（ほかの zz も持ち主として
    /// 書いているかもしれない。移すと、その zz の書き出しが失敗する）
    fn keep_texts_aside(&mut self) {
        if !self.holds_lock() {
            log::warn!("session.texts_keep_aside_skipped reason=unlocked");
            self.leftovers = Leftovers::Spare;
            return;
        }
        let own = self.owner.as_ref().map(|owner| owner.name.as_str());
        let kept = self.folder.with_file_name(BROKEN_FOLDER);
        let folders = match read_owner_folders(&self.folder) {
            Ok(folders) => folders,
            Err(error) => {
                log::warn!(
                    "session.texts_keep_aside_failed error={}",
                    crate::logger::value(&error)
                );
                self.leftovers = Leftovers::Spare;
                return;
            }
        };
        let mut failed = false;
        for (dir, name) in folders {
            if Some(name.as_str()) == own {
                continue;
            }
            // 移す間、前の版の `lock` をつかんでおく
            let older = older_lock(self.fs, &dir);
            if matches!(older, OlderLock::InUse) {
                failed = true;
                continue;
            }
            match move_folder(&dir, &kept.join(&name)) {
                Ok(()) => {
                    log::warn!("session.texts_kept_aside folder={BROKEN_FOLDER}");
                }
                Err(error) => {
                    log::warn!(
                        "session.texts_keep_aside_failed error={}",
                        crate::logger::value(&error)
                    );
                    failed = true;
                }
            }
        }
        if failed {
            self.leftovers = Leftovers::Spare;
        }
    }
}

/// 持ち分のフォルダ `dir` を `to` へ移す（前の版の `lock` も一緒に）。`to` がもうあれば（戻せなかった本文を 1 つずつ
/// 移してあった）、中身を 1 つずつ移してから、フォルダを消す。移したものは、移した時刻から古さを数える
/// （[`cleanup::mark_kept`]）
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
        std::fs::rename(entry.path(), to.join(entry.file_name()))?;
    }
    std::fs::remove_dir(dir)
}

/// この起動の持ち分（なければ作る）
fn owner<'a>(owner: &'a mut Option<Owner>, folder: &Path) -> std::io::Result<&'a mut Owner> {
    if owner.is_none() {
        *owner = Some(Owner::create(folder)?);
    }
    owner
        .as_mut()
        .ok_or_else(|| std::io::Error::other("no folder for the saved texts"))
}

impl Owner {
    /// `folder` の下に、ほかと重ならない名前で持ち分のフォルダを作る（もうあれば失敗。書き出しも失敗する）
    fn create(folder: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let name = unique_name();
        let dir = folder.join(&name);
        std::fs::create_dir(&dir)?;
        Ok(Self {
            name,
            dir,
            serial: 0,
        })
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

/// `session/` の下の持ち分のフォルダ（場所と名前）。読めなければ空（片付けは何もしない）
fn owner_folders(folder: &Path) -> Vec<(PathBuf, String)> {
    read_owner_folders(folder).unwrap_or_default()
}

/// [`owner_folders`]。`folder` がなければ空。読めない・中の 1 つでも調べられなければ `Err`（どれを見落としたか
/// 分からない）。名前が UTF-8 でないフォルダは入れない（どの `session.json` も指さないので、移さず消さない）
fn read_owner_folders(folder: &Path) -> std::io::Result<Vec<(PathBuf, String)>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut folders = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            folders.push((entry.path(), name));
        }
    }
    Ok(folders)
}

/// 持ち分のフォルダ `dir` の、前の版の zz の `lock`（[`OlderLock`]）。あればつかんでみる（待たない）。
/// 開けない・つかめないなら、動いているかもしれないので [`OlderLock::InUse`]。
///
/// 開くのは持ち分の中の `lock` だけで、持ち主の `session.lock` は開かない（錠を `fcntl` で真似るファイルシステムでは、
/// 同じプロセスで開いて閉じると、つかんでいる錠が放れる）
fn older_lock(fs: Fs, dir: &Path) -> OlderLock {
    let lock = match File::open(dir.join(LOCK)) {
        Ok(lock) => lock,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return OlderLock::Absent,
        Err(_) => return OlderLock::InUse,
    };
    match (fs.try_lock)(&lock) {
        Ok(()) => OlderLock::Released { _lock: lock },
        Err(_) => OlderLock::InUse,
    }
}

/// 持ち分 `name` のフォルダ `dir` のファイルのうち、`referenced` にないものを消す（前の版の `lock` も）。何も残らなければ
/// `true`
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

/// 戻すセッションの本文のファイルの先頭を、その場で読む（前の起動のフォルダを指したまま。全文は選ばれたときに
/// 読む）。読めなければ（ない・読む許しがない）先頭は空のまま、そのファイルを指し続ける（選ばれたときに、もう
/// 1 度読んで知らせる。指すのをやめると、次の書き出しでその本文を消してしまう）
fn read_heads(session: &mut Session) {
    for session_tab in &mut session.tabs {
        let Some(SessionText::File(file)) = &mut session_tab.text else {
            continue;
        };
        match read_head(&file.path) {
            Ok(head) => file.head = head,
            Err(error) => log::warn!(
                "session.text_head_read_failed error={}",
                crate::logger::value(&error)
            ),
        }
    }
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
