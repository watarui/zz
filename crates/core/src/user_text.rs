//! 利用者の文字（本文・検索語・置換語・Ex の引数・クリップボード・パレットの入力）とパスを包む型。
//!
//! ログには利用者の文字を出さない。Event と Effect の欄をこの型にしておけば、それを含む型の
//! `derive(Debug)` の出力は、何もしなくても中身を伏せた形になる（[`UserText`] は `<3 bytes>`、[`UserPath`] は
//! `<path a.txt>`）。Event と Effect の欄に裸の `String` やパスを足すと、見張りのテスト
//! （`user_text_fields_tests`）が落ちる。
//!
//! 中身を見せるのは、[`reveal`] で切り替えたときだけ（ログが `trace` のとき）。テストのビルドでは初めから見せる
//! （`assert_eq!` が落ちたときの表示は `Debug` を使うので、伏せたままだと違いが読めない）。見せる形は、包む前の
//! `str` と `Path` の `Debug` と 1 文字も変わらない。伏せている間にパスのファイルの名前まで伏せる（`<path>`）のは、
//! [`conceal_names`] で切り替えたときだけ（機微なタブが開いている間）。
//!
//! どちらの型も [`fmt::Display`] を持たない。中身を文に入れる所は `as_str()` と書き、目に見えるようにする
//! （`{}` で書くとコンパイルが通らない）。書き換える口（`DerefMut`）も持たない。`String` で組み立ててから包む。

use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// 中身を見せるか（[`reveal`]）。
///
/// プロセスに 1 つのグローバルは増やさない決まりだが、これだけは置く。`Debug` の口（[`fmt::Debug::fmt`]）は
/// 決まっていて、見せるかどうかを引数で渡せないため。効くのは `Debug` の表示だけで、Core の計算の結果は変わらない。
/// 初めの値は、テストのビルド（Core の `cfg(test)` と、Shell のテストが使う `test-support` の機能）で「見せる」、
/// 製品と場面のビルドで「伏せる」
static REVEALED: AtomicBool = AtomicBool::new(cfg!(any(test, feature = "test-support")));

/// 中身を見せる（`true`）か伏せる（`false`）かを切り替える。Shell のログの細かさを決める所だけが呼ぶ
/// （`trace` のときだけ見せる）。テストは呼ばない（並べて動くほかのテストの表示まで変わる）
pub fn reveal(on: bool) {
    REVEALED.store(on, Ordering::Relaxed);
}

/// 中身を見せているか（[`reveal`]）
#[must_use]
pub fn is_revealed() -> bool {
    REVEALED.load(Ordering::Relaxed)
}

/// 伏せたパスで、ファイルの名前も伏せるか（[`conceal_names`]）。[`REVEALED`] と同じわけで、グローバルに置く。
/// 初めの値はどのビルドでも「伏せない」
static NAMES_CONCEALED: AtomicBool = AtomicBool::new(false);

/// 伏せたパスで、ファイルの名前も伏せる（`true`）か出す（`false`）かを切り替える。Shell のログが、機微なタブが
/// 開いている間だけ伏せる。見せている（[`reveal`]）ときは効かない。テストは呼ばない（[`reveal`] と同じわけ）
pub fn conceal_names(on: bool) {
    NAMES_CONCEALED.store(on, Ordering::Relaxed);
}

/// ファイルの名前も伏せているか（[`conceal_names`]）
#[must_use]
pub fn names_are_concealed() -> bool {
    NAMES_CONCEALED.load(Ordering::Relaxed)
}

/// 利用者の文字。`Debug` は、ふだんは中身を出さず長さ（バイト）だけを出す（`<3 bytes>`）。
///
/// `T` は中身の持ち方: 持つなら `String`（既定）、借りるなら `&str`（打つたびに作る `Copy` の Event が、
/// 写さずに渡すため）
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserText<T = String>(T);

impl<T: AsRef<str>> UserText<T> {
    #[must_use]
    pub const fn new(text: T) -> Self {
        Self(text)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }

    #[must_use]
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: AsRef<str>> Deref for UserText<T> {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl<T: AsRef<str>> AsRef<str> for UserText<T> {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl<T: AsRef<str>> fmt::Debug for UserText<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_text(f, self.as_str(), is_revealed())
    }
}

impl From<String> for UserText<String> {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for UserText<String> {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}

impl<'a> From<&'a str> for UserText<&'a str> {
    fn from(text: &'a str) -> Self {
        Self(text)
    }
}

impl<T: AsRef<str>> PartialEq<str> for UserText<T> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl<T: AsRef<str>> PartialEq<&str> for UserText<T> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl<T: AsRef<str>> PartialEq<String> for UserText<T> {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other
    }
}

/// 利用者のパス。`Debug` は、ふだんはファイルの名前だけを出す（`<path a.txt>`。フォルダの名前には利用者の名前が
/// 入りうるので出さない。`info` 以上のログと同じ扱い）
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserPath(PathBuf);

impl UserPath {
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    #[must_use]
    pub fn into_inner(self) -> PathBuf {
        self.0
    }
}

impl Deref for UserPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for UserPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<PathBuf> for UserPath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl fmt::Debug for UserPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_path(
            f,
            &self.0,
            PathShape::of(is_revealed(), names_are_concealed()),
        )
    }
}

/// [`UserPath`] の `Debug` の形（見せるか・名前を出すかの 2 つの切り替えから決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathShape {
    /// `Path` の `Debug` のまま（見せるとき）
    Whole,
    /// ファイルの名前だけ（`<path a.txt>`。ふだん）
    NameOnly,
    /// 名前も出さない（`<path>`。機微なタブが開いている間）
    Nothing,
}

impl PathShape {
    /// 見せるか（[`reveal`]）と、名前も伏せるか（[`conceal_names`]）から決める。見せるなら名前の切り替えは効かない
    const fn of(revealed: bool, names_concealed: bool) -> Self {
        match (revealed, names_concealed) {
            (true, _) => Self::Whole,
            (false, false) => Self::NameOnly,
            (false, true) => Self::Nothing,
        }
    }
}

/// [`UserText`] の `Debug`。見せるなら `str` の `Debug` のまま、伏せるなら長さ（バイト。数えるのは O(1)）だけ
fn write_text(f: &mut fmt::Formatter<'_>, text: &str, revealed: bool) -> fmt::Result {
    if revealed {
        fmt::Debug::fmt(text, f)
    } else {
        write!(f, "<{} bytes>", text.len())
    }
}

/// [`UserPath`] の `Debug`。見せるなら `Path` の `Debug` のまま、伏せるならファイルの名前だけ（名前のないパスは
/// `<path>`）、名前も伏せるなら `<path>`
fn write_path(f: &mut fmt::Formatter<'_>, path: &Path, shape: PathShape) -> fmt::Result {
    match (shape, path.file_name()) {
        (PathShape::Whole, _) => fmt::Debug::fmt(path, f),
        (PathShape::NameOnly, Some(name)) => write!(f, "<path {}>", name.to_string_lossy()),
        (PathShape::NameOnly, None) | (PathShape::Nothing, _) => f.write_str("<path>"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 切り替え（[`REVEALED`]）を通さずに、見せる・伏せるの形を作る
    struct Shown<'a>(&'a str, bool);

    impl fmt::Debug for Shown<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write_text(f, self.0, self.1)
        }
    }

    struct ShownPath<'a>(&'a Path, PathShape);

    impl fmt::Debug for ShownPath<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write_path(f, self.0, self.1)
        }
    }

    /// 伏せた形は長さ（バイト）だけで、中身の文字はどれも出ない
    #[test]
    fn hidden_text_shows_only_its_length_in_bytes() {
        assert_eq!(format!("{:?}", Shown("foo", false)), "<3 bytes>");
        assert_eq!(format!("{:?}", Shown("", false)), "<0 bytes>");
        assert_eq!(format!("{:?}", Shown("あ\n", false)), "<4 bytes>");
        assert_eq!(format!("{:#?}", Shown("secret", false)), "<6 bytes>");
    }

    /// 見せる形は `str` の `Debug` と 1 文字も変わらない（引用符・逃がし・書式の指定も）
    #[test]
    fn revealed_text_reads_as_str_debug() {
        for text in ["foo", "", "a\"b\\c\n\t", "あ😀", "\u{7f}\u{301}"] {
            assert_eq!(format!("{:?}", Shown(text, true)), format!("{text:?}"));
            assert_eq!(format!("{:#?}", Shown(text, true)), format!("{text:#?}"));
            assert_eq!(
                format!("{:>12?}", Shown(text, true)),
                format!("{text:>12?}")
            );
        }
    }

    /// 伏せたパスはファイルの名前だけ（フォルダの名前は出さない）
    #[test]
    fn hidden_path_shows_only_its_file_name() {
        let shown = |path: &str| format!("{:?}", ShownPath(Path::new(path), PathShape::NameOnly));
        assert_eq!(shown("/home/someone/notes/a.txt"), "<path a.txt>");
        assert_eq!(shown("b c.md"), "<path b c.md>");
        assert_eq!(shown("/"), "<path>");
        assert_eq!(shown(""), "<path>");
    }

    #[test]
    fn revealed_path_reads_as_path_debug() {
        for path in ["/home/someone/a.txt", "", "x\"y"] {
            let path = Path::new(path);
            assert_eq!(
                format!("{:?}", ShownPath(path, PathShape::Whole)),
                format!("{path:?}")
            );
        }
    }

    /// 名前も伏せた形は、ファイルの名前もフォルダの名前も出さない。名前を伏せるのは、見せていないときだけ
    #[test]
    fn a_concealed_path_shows_no_name() {
        for path in ["/home/someone/data.zzsecret", "data.zzsecret", "/", ""] {
            assert_eq!(
                format!("{:?}", ShownPath(Path::new(path), PathShape::Nothing)),
                "<path>"
            );
        }
        assert_eq!(PathShape::of(true, true), PathShape::Whole);
        assert_eq!(PathShape::of(true, false), PathShape::Whole);
        assert_eq!(PathShape::of(false, false), PathShape::NameOnly);
        assert_eq!(PathShape::of(false, true), PathShape::Nothing);
        // テストのビルドでは、名前を伏せる切り替えは初めから切
        assert!(!names_are_concealed());
    }

    /// テストのビルドでは初めから見せる。包んだ欄を持つ型の `derive(Debug)` は、包む前と同じ表示になる
    /// （テストの期待値と、落ちたときの `assert_eq!` の表示が変わらない）
    #[test]
    fn tests_see_the_same_debug_as_before_wrapping() {
        #[derive(Debug)]
        #[expect(dead_code, reason = "Debug の表示だけを比べる")]
        enum Wrapped<'a> {
            Owned { text: UserText },
            Borrowed(UserText<&'a str>),
            Path(UserPath),
        }
        #[derive(Debug)]
        #[expect(dead_code, reason = "Debug の表示だけを比べる")]
        enum Bare<'a> {
            Owned { text: String },
            Borrowed(&'a str),
            Path(PathBuf),
        }
        assert!(is_revealed());
        assert_eq!(
            format!("{:?}", Wrapped::Owned { text: "a\n".into() }),
            format!("{:?}", Bare::Owned { text: "a\n".into() })
        );
        assert_eq!(
            format!("{:?}", Wrapped::Borrowed("b".into())),
            format!("{:?}", Bare::Borrowed("b"))
        );
        assert_eq!(
            format!("{:?}", Wrapped::Path(PathBuf::from("/x/c.txt").into())),
            format!("{:?}", Bare::Path(PathBuf::from("/x/c.txt")))
        );
    }

    /// 読む口と比べる口は中身の `str` のまま
    #[test]
    fn reads_and_compares_as_str() {
        let owned: UserText = "abc".into();
        let borrowed: UserText<&str> = UserText::new("abc");
        assert_eq!(owned.as_str(), "abc");
        assert_eq!(owned.len(), 3);
        let string = String::from("abc");
        assert_eq!(owned, "abc");
        assert_eq!(owned, *"abc");
        assert_eq!(owned, string);
        assert_eq!(borrowed, "abc");
        assert_eq!(owned.clone().into_inner(), "abc");
        assert_eq!(
            UserText::from(String::from("x")),
            UserText::<String>::from("x")
        );
        let path = UserPath::from(PathBuf::from("/x/a.txt"));
        assert_eq!(path.file_name(), Some(std::ffi::OsStr::new("a.txt")));
        assert_eq!(path.as_path(), Path::new("/x/a.txt"));
        assert_eq!(path.into_inner(), PathBuf::from("/x/a.txt"));
    }
}
