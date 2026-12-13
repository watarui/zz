//! 動いている zz に開くファイルを渡す頼み（[`Handoff`]）と、その返事（[`Reply`]）の形（純粋な関数）。
//!
//! 端末の `zz` は、動いている zz があればウインドウを作らずに、開くファイルをソケット越しに渡して終わる
//! （渡し役。Shell の `handoff`）。ここは、渡す 1 行の作り方（[`encode`]）と読み方（[`decode`]）だけを持つ。
//!
//! ```text
//! 渡し役 → zz:  zz-handoff 1 wait|nowait [name|line:N|asis <パス>]...\n
//! zz → 渡し役:  ok | refused          （受けたらすぐ）
//!               closed | unopened     （wait のときだけ。あとで 1 行）
//! ```
//!
//! - JSON にしない（Core に serde がなく、UTF-8 でないパスも運ぶため）。空白で区切った 1 行のテキストで、
//!   `socat` で手で打てる
//! - 頭の `1` は形の版（[`VERSION`]）。形を変えたら上げる。違う版は [`Refusal::OtherVersion`] で断る（古い版を
//!   読む分岐は持たない。古い zz が動いたまま新しい zz を入れた、という場面で要る）
//! - パスはバイト列のまま、`%`・空白・制御文字・0x80 以上を `%XX` にする（改行も UTF-8 でない名前も通る）。
//!   対象は macOS と Linux だけなので、パスのバイト列は `std::os::unix` の口で読み書きする
//! - 位置の読み方は引数と同じ（[`Place`]）: `name` は名前の末尾の `:行:列` を受ける側が候補から選ぶ、
//!   `line:N` は `+N`、`asis` は名前のまま
//!
//! [`decode`] は total function（どんなバイト列にも、頼みか断るわけを返す）。
//!
//! macOS の Finder（`LaunchServices`）が起こした zz は、開くファイルを引数でなく、起動のあとで Apple Event で受ける。
//! 引数にファイルがないので、そのまま渡すと空の頼みを渡して終わり、届くファイルを落とす。そういう起動は、届くのを
//! [`OPENED_FILES_WAIT`] だけ待ってから、届いたファイルを足して渡す（[`Handoff::awaits_opened_files`]・
//! [`Handoff::with_opened_files`]）。

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{Place, Request, Wait};
use crate::user_text::UserPath;

/// 頼みの形の版（行の 2 つ目の語）。形を変えたら上げる
pub const VERSION: u32 = 1;

/// 頼みの行の頭の語
const MAGIC: &[u8] = b"zz-handoff";

/// 引数にファイルがない、`LaunchServices` が起こした起動で、開くファイルが Apple Event で届くのを待つ長さ。macOS は
/// 起動を終える前（GPUI が起動の続きを呼ぶ前）に届けるので、起動を終えてから少し待てば足りる。待つのは、ほかの zz が
/// 受け口の持ち主で、渡す側になったときだけ（自分がウインドウを出すなら、届いたものをそのまま開く）
pub const OPENED_FILES_WAIT: Duration = Duration::from_millis(300);

/// zz を起こしたもの（開くファイルが引数で渡るか、起動のあとで届くか）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launcher {
    /// 端末・スクリプト・テスト・Linux のデスクトップ。開くファイルは引数で渡る
    Arguments,
    /// macOS の Finder・`open` コマンドなど（`LaunchServices`）。開くファイルは、起動のあとで Apple Event で届く
    LaunchServices,
}

impl Launcher {
    /// macOS（`macos`）で、親のプロセスが launchd（`parent_is_launchd`。プロセス番号 1）なら `LaunchServices` が
    /// 起こしたとみなす（Finder や `open` コマンドで起こしたアプリの親は launchd）。端末やテストから起こした `zz` の
    /// 親はシェルやテストのプロセスなので、引数なしでも待たずに渡す
    #[must_use]
    pub const fn of(macos: bool, parent_is_launchd: bool) -> Self {
        if macos && parent_is_launchd {
            Self::LaunchServices
        } else {
            Self::Arguments
        }
    }
}

/// 動いている zz に渡す頼み: 開くファイル（並べた順に開く）と、タブを閉じるまで待つか
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    pub wait: Wait,
    pub files: Vec<HandedFile>,
}

/// 渡すファイル 1 つ。パスは渡し役が絶対パスにしてある（[`Handoff::of`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedFile {
    pub path: UserPath,
    pub place: Place,
}

/// 動いている zz から渡し役への返事（1 行）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// 頼みを受けた（`ok`）
    Accepted,
    /// 頼みを読めない・版が違う（`refused`）
    Refused,
    /// 待っていたタブがどうなったか（`wait` の頼みにだけ、あとで返す）
    Done(WaitOutcome),
}

/// `wait` の頼みの終わり方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    /// 渡したファイルのタブを全部閉じた（ウインドウを閉じた・zz を終了したときも）。`closed`
    Closed,
    /// 渡したファイルを 1 つも開けなかった（理由は zz のウインドウの知らせに出る）。`unopened`
    Unopened,
}

/// 頼みを断るわけ（[`decode`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// 版が違う（古い zz と新しい zz が出会った）
    OtherVersion,
    /// 頼みの形になっていない
    Broken,
}

/// 引数で開くものを、動いている zz に渡すか（[`Handoff::of`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// この頼みを渡す
    Hand(Handoff),
    /// 渡さない: 差分（`--diff`）がある（今のまま別のプロセスで比べる）
    Separate,
    /// 渡せない: 相対パスがあるのに、渡し役の今のフォルダが分からない（消えた）ので、絶対パスにできない
    NoFolder,
}

impl Handoff {
    /// 引数で開くものを、渡す頼みにする。相対パスは `cwd`（渡し役の今のフォルダ）から絶対パスにする
    /// （ファイルには触らない。あるかどうかは受ける側が見る）。`FILE:LINE` は名前に付けたまま渡し、受ける側が
    /// 引数と同じに候補を選ぶ。差分（`--diff`）が 1 つでもあれば渡さない（[`Plan::Separate`]）。今のフォルダが
    /// 分からなければ（`None`）、絶対パスだけなら渡し、相対パスがあれば渡せない（[`Plan::NoFolder`]）
    #[must_use]
    pub fn of(requests: &[Request], wait: Wait, cwd: Option<&Path>) -> Plan {
        let mut files = Vec::with_capacity(requests.len());
        for request in requests {
            match request {
                Request::Open { path, place } => files.push((path, *place)),
                Request::Diff { .. } => return Plan::Separate,
            }
        }
        let files = files
            .into_iter()
            .map(|(path, place)| {
                let path = match cwd {
                    Some(cwd) => cwd.join(path),
                    None if path.as_path().is_absolute() => path.as_path().to_path_buf(),
                    None => return None,
                };
                Some(HandedFile {
                    path: path.into(),
                    place,
                })
            })
            .collect::<Option<Vec<_>>>();
        match files {
            Some(files) => Plan::Hand(Self { wait, files }),
            None => Plan::NoFolder,
        }
    }

    /// 渡す前に、開くファイルが起動のあとで届くのを待つか: 引数にファイルがなく、`LaunchServices` が起こしたとき
    /// （[`OPENED_FILES_WAIT`]）
    #[must_use]
    pub fn awaits_opened_files(&self, launcher: Launcher) -> bool {
        self.files.is_empty() && launcher == Launcher::LaunchServices
    }

    /// 起動のあとで届いた開くファイル（Finder などから渡された、実際にあるファイルのパス）を足す。名前はそのまま使う
    /// （[`Place::AsIs`]。自分がウインドウを出すときに、起動のときに届いたファイルを開くのと同じ）
    #[must_use]
    pub fn with_opened_files(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        self.files.extend(paths.into_iter().map(|path| HandedFile {
            path: path.into(),
            place: Place::AsIs,
        }));
        self
    }

    /// 受ける側で開くもの（引数と同じ道で開く）
    #[must_use]
    pub fn requests(&self) -> Vec<Request> {
        self.files
            .iter()
            .map(|file| Request::Open {
                path: file.path.clone(),
                place: file.place,
            })
            .collect()
    }
}

/// 頼みを 1 行（末尾の改行つき）にする
#[must_use]
pub fn encode(handoff: &Handoff) -> Vec<u8> {
    let mut line = Vec::new();
    line.extend_from_slice(MAGIC);
    line.extend_from_slice(format!(" {VERSION} ").as_bytes());
    line.extend_from_slice(match handoff.wait {
        Wait::No => b"nowait",
        Wait::UntilClosed => b"wait",
    });
    for file in &handoff.files {
        line.push(b' ');
        match file.place {
            Place::FromName => line.extend_from_slice(b"name"),
            Place::Line(number) => line.extend_from_slice(format!("line:{number}").as_bytes()),
            Place::AsIs => line.extend_from_slice(b"asis"),
        }
        line.push(b' ');
        escape(file.path.as_os_str().as_bytes(), &mut line);
    }
    line.push(b'\n');
    line
}

/// 1 行を頼みにする（末尾の改行はあってもなくてもよい）。
///
/// # Errors
/// 頭の語と版のあとが頼みの形でなければ [`Refusal::Broken`]、版が数で [`VERSION`] と違えば
/// [`Refusal::OtherVersion`]（そのあとは読まない。形が違うかもしれない）。
pub fn decode(line: &[u8]) -> Result<Handoff, Refusal> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let mut words = line.split(|&byte| byte == b' ');
    if words.next() != Some(MAGIC) {
        return Err(Refusal::Broken);
    }
    let version = words.next().ok_or(Refusal::Broken)?;
    if version != VERSION.to_string().as_bytes() {
        let is_number = !version.is_empty() && version.iter().all(u8::is_ascii_digit);
        return Err(if is_number {
            Refusal::OtherVersion
        } else {
            Refusal::Broken
        });
    }
    let wait = match words.next() {
        Some(b"nowait") => Wait::No,
        Some(b"wait") => Wait::UntilClosed,
        _ => return Err(Refusal::Broken),
    };
    let mut files = Vec::new();
    while let Some(place) = words.next() {
        let place = decode_place(place).ok_or(Refusal::Broken)?;
        let path = words.next().ok_or(Refusal::Broken)?;
        let path = unescape(path).ok_or(Refusal::Broken)?;
        files.push(HandedFile {
            path: PathBuf::from(OsString::from_vec(path)).into(),
            place,
        });
    }
    Ok(Handoff { wait, files })
}

impl Reply {
    /// 返事の 1 行（末尾の改行つき）
    #[must_use]
    pub fn encode(self) -> &'static [u8] {
        match self {
            Self::Accepted => b"ok\n",
            Self::Refused => b"refused\n",
            Self::Done(WaitOutcome::Closed) => b"closed\n",
            Self::Done(WaitOutcome::Unopened) => b"unopened\n",
        }
    }

    /// 返事の 1 行を読む（末尾の改行はあってもなくてもよい）。知らない返事は `None`
    #[must_use]
    pub fn decode(line: &[u8]) -> Option<Self> {
        match line.strip_suffix(b"\n").unwrap_or(line) {
            b"ok" => Some(Self::Accepted),
            b"refused" => Some(Self::Refused),
            b"closed" => Some(Self::Done(WaitOutcome::Closed)),
            b"unopened" => Some(Self::Done(WaitOutcome::Unopened)),
            _ => None,
        }
    }
}

/// 位置の語（`name`・`line:N`・`asis`）を読む
fn decode_place(word: &[u8]) -> Option<Place> {
    match word {
        b"name" => Some(Place::FromName),
        b"asis" => Some(Place::AsIs),
        _ => {
            let digits = word.strip_prefix(b"line:")?;
            // `+5` も数として読む `parse` に渡す前に、数字だけかを見る
            if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
                return None;
            }
            std::str::from_utf8(digits)
                .ok()?
                .parse()
                .ok()
                .map(Place::Line)
        }
    }
}

/// 16 進の数字（大文字）
const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// パスのバイト列を、空白と改行を含まない語にする: `%`・空白・制御文字・DEL・0x80 以上を `%XX` に
fn escape(bytes: &[u8], out: &mut Vec<u8>) {
    for &byte in bytes {
        if byte == b'%' || byte <= b' ' || byte >= 0x7F {
            out.extend_from_slice(&[
                b'%',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 0x0F)],
            ]);
        } else {
            out.push(byte);
        }
    }
}

/// [`escape`] の逆。`%` のあとに 16 進の数字が 2 つないとき・そのままの制御文字（`\r` など。[`escape`] は
/// 書かない）があるときは `None`。0x80 以上はそのまま読む（手で打った UTF-8 の名前）
fn unescape(word: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(word.len());
    let mut rest = word.iter();
    while let Some(&byte) = rest.next() {
        match byte {
            b'%' => {
                let high = hex_value(*rest.next()?)?;
                let low = hex_value(*rest.next()?)?;
                bytes.push((high << 4) | low);
            }
            0..b' ' | 0x7F => return None,
            _ => bytes.push(byte),
        }
    }
    Some(bytes)
}

/// 16 進の数字 1 つの値（大文字も小文字も）
fn hex_value(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(path: &[u8], place: Place) -> HandedFile {
        HandedFile {
            path: PathBuf::from(OsString::from_vec(path.to_vec())).into(),
            place,
        }
    }

    fn open(path: &str, place: Place) -> Request {
        Request::Open {
            path: PathBuf::from(path).into(),
            place,
        }
    }

    /// 引数にファイルがなく、`LaunchServices` が起こした起動だけ、開くファイルが届くのを待つ
    #[test]
    fn only_a_launch_without_files_by_launch_services_awaits_opened_files() {
        let empty = Handoff {
            wait: Wait::No,
            files: Vec::new(),
        };
        assert!(empty.awaits_opened_files(Launcher::LaunchServices));
        assert!(!empty.awaits_opened_files(Launcher::Arguments));
        let with_file = Handoff {
            wait: Wait::No,
            files: vec![file(b"/w/a.txt", Place::FromName)],
        };
        assert!(!with_file.awaits_opened_files(Launcher::LaunchServices));
    }

    /// macOS で親が launchd なら `LaunchServices`。端末やテストからの起動と Linux は引数で渡る
    #[test]
    fn launch_services_is_macos_started_by_launchd() {
        assert_eq!(Launcher::of(true, true), Launcher::LaunchServices);
        assert_eq!(Launcher::of(true, false), Launcher::Arguments);
        assert_eq!(Launcher::of(false, true), Launcher::Arguments);
        assert_eq!(Launcher::of(false, false), Launcher::Arguments);
    }

    /// 届いたファイルは、名前のまま（`:3` を位置として読まない）頼みの後ろに足す
    #[test]
    fn opened_files_are_added_as_they_are() {
        let handoff = Handoff {
            wait: Wait::No,
            files: Vec::new(),
        }
        .with_opened_files([PathBuf::from("/w/e.txt"), PathBuf::from("/w/f.rs:3")]);
        assert_eq!(
            handoff,
            Handoff {
                wait: Wait::No,
                files: vec![
                    file(b"/w/e.txt", Place::AsIs),
                    file(b"/w/f.rs:3", Place::AsIs)
                ],
            }
        );
        assert_eq!(
            encode(&handoff),
            b"zz-handoff 1 nowait asis /w/e.txt asis /w/f.rs:3\n"
        );
    }

    #[test]
    fn a_handoff_is_one_line_of_words() {
        let handoff = Handoff {
            wait: Wait::No,
            files: vec![
                file(b"/w/a b.txt", Place::FromName),
                file(b"/w/c.rs:3", Place::Line(12)),
                file(b"/w/100%", Place::AsIs),
            ],
        };
        assert_eq!(
            encode(&handoff),
            b"zz-handoff 1 nowait name /w/a%20b.txt line:12 /w/c.rs:3 asis /w/100%25\n"
        );
        let waiting = Handoff {
            wait: Wait::UntilClosed,
            files: Vec::new(),
        };
        assert_eq!(encode(&waiting), b"zz-handoff 1 wait\n");
    }

    /// 改行・制御文字・UTF-8 の文字・UTF-8 でないバイトも、`%XX` にして 1 行に収める
    #[test]
    fn newlines_and_bytes_outside_ascii_are_escaped() {
        let handoff = Handoff {
            wait: Wait::UntilClosed,
            files: vec![file(b"/w/a\nb\tc\x7f\xff\xE3\x81\x82", Place::FromName)],
        };
        let line = encode(&handoff);
        assert_eq!(
            line,
            b"zz-handoff 1 wait name /w/a%0Ab%09c%7F%FF%E3%81%82\n".to_vec()
        );
        assert_eq!(decode(&line), Ok(handoff));
    }

    #[test]
    fn decode_reads_a_line_without_the_newline_and_lowercase_hex() {
        assert_eq!(
            decode(b"zz-handoff 1 nowait line:3 /w/a%2fb%20c"),
            Ok(Handoff {
                wait: Wait::No,
                files: vec![file(b"/w/a/b c", Place::Line(3))],
            })
        );
        // 手で打つ人のために、`%` でない文字はそのまま読む
        assert_eq!(
            decode("zz-handoff 1 nowait name /w/あ".as_bytes()),
            Ok(Handoff {
                wait: Wait::No,
                files: vec![file("/w/あ".as_bytes(), Place::FromName)],
            })
        );
    }

    #[test]
    fn another_version_is_refused_without_reading_the_rest() {
        for line in [
            &b"zz-handoff 2 nowait name /w/a"[..],
            b"zz-handoff 0",
            b"zz-handoff 10 anything at all",
        ] {
            assert_eq!(decode(line), Err(Refusal::OtherVersion), "{line:?}");
        }
    }

    #[test]
    fn a_line_out_of_shape_is_broken() {
        for line in [
            &b""[..],
            b"\n",
            b"zz-handoff",
            b"zz-handoff 1",
            b"zz-handoff x nowait",
            b"zz-handoff +1 nowait",
            b"zz-handoff 1 later",
            b"zz-handoff 1 nowait name",
            b"zz-handoff 1 nowait /w/a",
            b"zz-handoff 1 nowait line: /w/a",
            b"zz-handoff 1 nowait line:+3 /w/a",
            b"zz-handoff 1 nowait line:99999999999999999999999 /w/a",
            b"zz-handoff 1 nowait name /w/a%2",
            b"zz-handoff 1 nowait name /w/a%zz",
            b"zz-handoff  1 nowait",
            b"zz-handoff 1 nowait ",
            b"zz-handoff 1 nowait name /w/a\n\n",
            b"zz-handoff 1 nowait name /w/a\r\n",
            b"hello 1 nowait",
        ] {
            assert_eq!(decode(line), Err(Refusal::Broken), "{line:?}");
        }
    }

    #[test]
    fn the_paths_become_absolute_from_the_folder_of_the_giver() {
        let requests = [
            open("a.txt", Place::FromName),
            open("../b.rs:3", Place::FromName),
            open("/x/c", Place::Line(5)),
        ];
        let handoff = Handoff {
            wait: Wait::UntilClosed,
            files: vec![
                file(b"/w/d/a.txt", Place::FromName),
                file(b"/w/d/../b.rs:3", Place::FromName),
                file(b"/x/c", Place::Line(5)),
            ],
        };
        assert_eq!(
            Handoff::of(&requests, Wait::UntilClosed, Some(Path::new("/w/d"))),
            Plan::Hand(handoff.clone())
        );
        assert_eq!(
            handoff.requests(),
            vec![
                open("/w/d/a.txt", Place::FromName),
                open("/w/d/../b.rs:3", Place::FromName),
                open("/x/c", Place::Line(5)),
            ]
        );
        // 引数なしは、前に出すだけの頼み
        assert_eq!(
            Handoff::of(&[], Wait::No, Some(Path::new("/w"))),
            Plan::Hand(Handoff {
                wait: Wait::No,
                files: Vec::new(),
            })
        );
    }

    /// 今のフォルダが分からなくても（消えた）、絶対パスだけなら渡す
    #[test]
    fn absolute_paths_are_handed_over_without_a_folder() {
        let requests = [open("/x/c", Place::Line(5))];
        assert_eq!(
            Handoff::of(&requests, Wait::No, None),
            Plan::Hand(Handoff {
                wait: Wait::No,
                files: vec![file(b"/x/c", Place::Line(5))],
            })
        );
    }

    /// 今のフォルダが分からないときに相対パスがあれば、解けないので渡さない
    #[test]
    fn relative_paths_without_a_folder_cannot_be_handed_over() {
        let requests = [
            open("/x/c", Place::FromName),
            open("a.txt", Place::FromName),
        ];
        assert_eq!(Handoff::of(&requests, Wait::No, None), Plan::NoFolder);
    }

    /// 今のフォルダが分からなくても、ファイルなし（前に出すだけ）なら渡す
    #[test]
    fn no_files_are_handed_over_without_a_folder() {
        assert_eq!(
            Handoff::of(&[], Wait::UntilClosed, None),
            Plan::Hand(Handoff {
                wait: Wait::UntilClosed,
                files: Vec::new(),
            })
        );
    }

    #[test]
    fn a_diff_is_not_handed_over() {
        let requests = [
            open("a.txt", Place::FromName),
            Request::Diff {
                old: PathBuf::from("o").into(),
                new: PathBuf::from("n").into(),
            },
        ];
        assert_eq!(
            Handoff::of(&requests, Wait::No, Some(Path::new("/w"))),
            Plan::Separate
        );
        assert_eq!(Handoff::of(&requests, Wait::No, None), Plan::Separate);
    }

    #[test]
    fn replies_read_back_and_unknown_replies_are_none() {
        for reply in [
            Reply::Accepted,
            Reply::Refused,
            Reply::Done(WaitOutcome::Closed),
            Reply::Done(WaitOutcome::Unopened),
        ] {
            assert_eq!(Reply::decode(reply.encode()), Some(reply));
            let without_newline = reply.encode().strip_suffix(b"\n");
            assert_eq!(without_newline.and_then(Reply::decode), Some(reply));
        }
        for line in [&b""[..], b"OK", b"ok \n", b"closed\n\n", b"yes"] {
            assert_eq!(Reply::decode(line), None, "{line:?}");
        }
    }

    fn place() -> impl Strategy<Value = Place> {
        prop_oneof![
            Just(Place::FromName),
            Just(Place::AsIs),
            any::<usize>().prop_map(Place::Line),
            (0..10usize).prop_map(Place::Line),
        ]
    }

    fn handoff() -> impl Strategy<Value = Handoff> {
        let path = prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..24),
            // 区切りと `%` の近くを多めに
            proptest::collection::vec(
                prop_oneof![Just(b' '), Just(b'%'), Just(b'\n'), Just(b'/'), Just(b'a')],
                0..8
            ),
        ];
        let files = proptest::collection::vec(
            (path, place()).prop_map(|(path, place)| file(&path, place)),
            0..5,
        );
        let wait = prop_oneof![Just(Wait::No), Just(Wait::UntilClosed)];
        (wait, files).prop_map(|(wait, files)| Handoff { wait, files })
    }

    proptest! {
        /// 作った 1 行を読むと元の頼みに戻る。1 行は改行を 1 つ（末尾に）だけ含む
        #[test]
        fn decode_reverses_encode(handoff in handoff()) {
            let line = encode(&handoff);
            let body = line.strip_suffix(b"\n");
            prop_assert!(body.is_some_and(|body| !body.contains(&b'\n')));
            prop_assert_eq!(decode(&line), Ok(handoff));
        }

        /// どんなバイト列でも落ちない
        #[test]
        fn decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = decode(&bytes);
            let _ = Reply::decode(&bytes);
        }

        /// 正しい行の後ろを切ったり 1 バイト変えたりしても落ちない（頭を残した壊れ方を多めに）
        #[test]
        fn decode_never_panics_on_a_damaged_line(
            handoff in handoff(),
            cut in any::<prop::sample::Index>(),
            at in any::<prop::sample::Index>(),
            byte in any::<u8>(),
        ) {
            let mut line = encode(&handoff);
            line.truncate(cut.index(line.len() + 1));
            if !line.is_empty() {
                let at = at.index(line.len());
                line[at] = byte;
            }
            let _ = decode(&line);
        }
    }
}
