//! 場面を流したあとのログ（`zz.log`）の確かめ（純粋関数。zz の `scene_player` が場面の終わりに呼ぶ）。
//!
//! - ERROR の行が 1 つでもあれば、場面を落とす。ERROR は「出たら不具合」と言える行だけに使う決まりなので、手順の
//!   確かめが全部通っても見逃さない。panic も、zz の panic の受け口が ERROR の行（`app.panicked`）を書くので、これで落ちる
//! - わざと失敗させる場面と、上流（GPUI）が出す害のない ERROR は、`allow_log` の手順（[`crate::Step::AllowLog`]）で
//!   許す: 1 つ前の手順を始めたとき（最初の手順なら起動したとき）からあとに書かれた行で、その文字列を含むもの
//! - 画面のスレッドが止まり始めた行（[`STALL_STARTED`]）は、場面を落とさずに数える（GPU のない機械の描画では、
//!   製品の不具合でなくても止まりうるため）
//! - 場面の頭の `never_log` の目印を含む行は、どの細かさの行でも 1 つでもあれば場面を落とす（[`leaks`]。
//!   利用者の文字に見立てた目印が、ログに出ていないことの見張り）
//! - 場面の頭の `never_kept` の目印は、場面の終わりにデータフォルダに残っていたファイルの相対パスと中身を見る
//!   （[`kept`]。機微なファイルの名前と本文が、セッション・最近開いたファイル・入力の記録・ログのどこにも
//!   残っていないことの見張り）
//! - 場面の頭の `kept` の目印は、同じファイルの並びで、残っているはずの所に残っているかを見る（[`missing`]。
//!   セッションが書かれていない・見張りが別のフォルダを読んでいると、`never_kept` は素通りするため）

use crate::scene::Kept;

/// ERROR の行の、細かさの欄（zz のログの行の形は `起動からの秒 細かさ 出どころ: 本文`）
const ERROR_LEVEL: &str = "ERROR";

/// 画面のスレッドが止まり始めたときの行の頭（zz の計装の見張りが書く。まだ止まっている・動き出したの行は数えない）
pub const STALL_STARTED: &str = "perf.stall state=started";

/// `result.txt` に止まり始めた回数を書く行の頭（`perf.stall: 2`。`cargo xtask shot` が読んで、全部の場面の分を足す）
pub const STALLS_IN_RESULT: &str = "perf.stall: ";

/// `allow_log` の手順 1 つ: ログの `from_line` 行目（0 から数える）からあとの行で、`text` を含む ERROR の行を許す
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowance {
    /// 1 つ前の手順を始めたときのログの行の数（最初の手順なら 0。それより前に書かれた行は許さない）
    pub from_line: usize,
    /// 許す行が含む文字列
    pub text: String,
}

/// 確かめた結果
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LogCheck<'a> {
    /// 許していない ERROR の行（1 つでもあれば場面は落ちる）
    pub errors: Vec<&'a str>,
    /// `allow_log` で許した ERROR の行
    pub allowed: Vec<&'a str>,
    /// 画面のスレッドが止まり始めた回数
    pub stalls: usize,
}

/// ログ全体を確かめる
#[must_use]
pub fn check<'a>(log: &'a str, allowances: &[Allowance]) -> LogCheck<'a> {
    let mut checked = LogCheck::default();
    for (index, line) in log.lines().enumerate() {
        if line.contains(STALL_STARTED) {
            checked.stalls += 1;
        }
        if !is_error(line) {
            continue;
        }
        let allowed = allowances
            .iter()
            .any(|allowance| index >= allowance.from_line && line.contains(&allowance.text));
        if allowed {
            checked.allowed.push(line);
        } else {
            checked.errors.push(line);
        }
    }
    checked
}

/// `never_log` の目印を含んだ行 1 つ（[`leaks`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leak<'a> {
    /// ログの何行目か（1 から数える）
    pub line: usize,
    /// 行の頭（起動からの秒・細かさ・出どころと、本文の頭の語 = 出来事の名前）。`result.txt` に書くもの。目印のほかの
    /// 文字を写さないよう、本文の 2 つ目の語からあとと、目印からあとは入れない。頭のない行（複数行の本文の続き）は空
    pub head: &'a str,
}

/// ログ全体のうち、`mark` を含む行（場面の頭の `never_log`）
#[must_use]
pub fn leaks<'a>(log: &'a str, mark: &str) -> Vec<Leak<'a>> {
    log.lines()
        .enumerate()
        .filter(|(_, line)| line.contains(mark))
        .map(|(index, line)| Leak {
            line: index + 1,
            head: head_of(line, mark),
        })
        .collect()
}

/// 行の頭（[`Leak::head`]）
fn head_of<'a>(line: &'a str, mark: &str) -> &'a str {
    let Some(colon) = line.find(": ").filter(|_| starts_with_seconds(line)) else {
        return "";
    };
    let body = colon + 2;
    let end = line[body..]
        .find(' ')
        .map_or(line.len(), |space| body + space);
    let end = line.find(mark).map_or(end, |at| end.min(at));
    line[..end].trim_start()
}

/// 場面の終わりにデータフォルダに残っていたファイル 1 つ（[`kept`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFile {
    /// データフォルダからの相対パス
    pub path: String,
    /// 中身。読めなかったら `None`（目印がないと言えないので、目印を含むものとして数える）
    pub bytes: Option<Vec<u8>>,
}

/// 残っていたファイルのうち、相対パスか中身に `mark` を含むもの（読めなかったものも）の相対パス（場面の頭の
/// `never_kept`）
#[must_use]
pub fn kept<'a>(files: &'a [KeptFile], mark: &str) -> Vec<&'a str> {
    files
        .iter()
        .filter(|file| {
            file.path.contains(mark) || file.bytes.as_deref().is_none_or(|bytes| has(bytes, mark))
        })
        .map(|file| file.path.as_str())
        .collect()
}

/// 残っているはずの目印（場面の頭の `kept`）がない、相対パスの頭（そこで始まるファイルのどれの相対パスにも、
/// 読めた中身にも `mark` がない）。読めなかったファイルは、あるとは言えないので数えない
#[must_use]
pub fn missing<'a>(files: &[KeptFile], kept: &'a Kept) -> Vec<&'a str> {
    kept.files
        .iter()
        .filter(|head| {
            !files.iter().any(|file| {
                file.path.starts_with(head.as_str())
                    && (file.path.contains(&kept.mark)
                        || file
                            .bytes
                            .as_deref()
                            .is_some_and(|bytes| has(bytes, &kept.mark)))
            })
        })
        .map(String::as_str)
        .collect()
}

/// `bytes` に `mark` があるか
fn has(bytes: &[u8], mark: &str) -> bool {
    bytes
        .windows(mark.len())
        .any(|window| window == mark.as_bytes())
}

/// ログの行の頭の語が、起動からの秒か（複数行の本文の続きの行は、頭が秒でない）
fn starts_with_seconds(line: &str) -> bool {
    line.split_whitespace()
        .next()
        .is_some_and(|seconds| seconds.parse::<f64>().is_ok())
}

/// ログの今の行の数（手順を始めるときに数え、次の `allow_log` がそこからあとを許す）
#[must_use]
pub fn line_count(log: &str) -> usize {
    log.lines().count()
}

/// ERROR の行か（頭の語が秒で、細かさの欄（2 つ目の語）が ERROR。複数行の本文の続きの行は、頭が秒でないので当たらない）
fn is_error(line: &str) -> bool {
    starts_with_seconds(line) && line.split_whitespace().nth(1) == Some(ERROR_LEVEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
     0.010 INFO  zz::logger: app.started version=0.1.0 os=linux unix_time=1
     0.020 ERROR zz::shortcuts: keys.bind_failed source=default problem=\"x\"
     1.500 WARN  zz::instrument::watchdog: perf.stall state=started ms=2000
     3.000 WARN  zz::instrument::watchdog: perf.stall state=resumed ms=2500
     4.000 ERROR gpui::window: dispatching input for window 3: window not found
     5.000 DEBUG zz::document_view::find_bar: find_bar.closed
     6.000 ERROR zz::logger: app.panicked at=a.rs:1:2
";

    #[test]
    fn every_error_line_fails_unless_allowed() {
        let checked = check(LOG, &[]);
        assert_eq!(checked.errors.len(), 3);
        assert!(checked.errors[0].contains("keys.bind_failed"));
        assert!(checked.errors[2].contains("app.panicked"));
        assert_eq!(checked.allowed, Vec::<&str>::new());
        // 止まり始めだけを数える（動き出したの行は数えない）
        assert_eq!(checked.stalls, 1);
    }

    #[test]
    fn allow_log_allows_matching_lines_written_after_the_step() {
        let allow = |from_line: usize, text: &str| Allowance {
            from_line,
            text: text.to_string(),
        };
        // 1 つ前の手順を始めたときに 4 行あった: 5 行目（index 4）の GPUI の行は許す
        let checked = check(LOG, &[allow(4, "window not found")]);
        assert_eq!(checked.allowed.len(), 1);
        assert!(checked.allowed[0].contains("window not found"));
        assert_eq!(checked.errors.len(), 2);
        // 手順より前に書かれた行は、同じ文字列を含んでいても許さない
        let early = check(LOG, &[allow(5, "window not found")]);
        assert_eq!(early.errors.len(), 3);
        assert_eq!(early.allowed, Vec::<&str>::new());
        // 文字列を含まない行は許さない
        let other = check(LOG, &[allow(0, "no such text")]);
        assert_eq!(other.errors.len(), 3);
    }

    /// 残っていたファイルは、相対パスか中身に目印があれば数える。読めなかったファイルも数える（ないと言えない）
    #[test]
    fn never_kept_finds_the_mark_in_paths_contents_and_unread_files() {
        let file = |path: &str, bytes: Option<&[u8]>| KeptFile {
            path: path.to_string(),
            bytes: bytes.map(<[u8]>::to_vec),
        };
        let files = [
            file("session.json", Some(b"{\"tabs\": []}")),
            file("recent.json", Some(b"[\"/w/ZZSECRETname.txt\"]")),
            file("session/o/2-1.txt", Some(b"\x00before ZZSECRET after\xff")),
            file("recordings/ZZSECRET/scene.toml", Some(b"keys = \"j\"")),
            file("logs/zz.log", None),
            file("usage.toml", Some(b"ZZSECRE")),
        ];
        assert_eq!(
            kept(&files, "ZZSECRET"),
            [
                "recent.json",
                "session/o/2-1.txt",
                "recordings/ZZSECRET/scene.toml",
                "logs/zz.log"
            ]
        );
        assert_eq!(kept(&files[..1], "ZZSECRET"), Vec::<&str>::new());
        assert_eq!(kept(&[], "ZZSECRET"), Vec::<&str>::new());
    }

    /// 残っているはずの目印は、頭ごとに、そこで始まるファイルのどれかの相対パスか読めた中身にあればよい。読めな
    /// かったファイルは、あるとは数えない。ファイルが 1 つもなければ、どの頭も足りない
    #[test]
    fn kept_finds_heads_without_the_mark() {
        let file = |path: &str, bytes: Option<&[u8]>| KeptFile {
            path: path.to_string(),
            bytes: bytes.map(<[u8]>::to_vec),
        };
        let files = [
            file("session.lock", Some(b"")),
            file("session.dev.json", Some(b"{\"path\": \"/w/draft.txt\"}")),
            file("recent.json", None),
            file("recordings/draft.txt/scene.toml", Some(b"")),
        ];
        let expect = |heads: &[&str]| Kept {
            mark: "draft.txt".to_string(),
            files: heads.iter().map(ToString::to_string).collect(),
        };
        let all = expect(&["session", "recent.json", "recordings/", "usage"]);
        assert_eq!(missing(&files, &all), ["recent.json", "usage"]);
        assert_eq!(missing(&files, &expect(&["session"])), Vec::<&str>::new());
        assert_eq!(missing(&[], &expect(&["session"])), ["session"]);
    }

    #[test]
    fn only_the_level_column_makes_an_error_line() {
        // 本文に ERROR と書いてあるだけの行・複数行の本文の続きの行は、ERROR の行ではない
        let log = "\
     0.100 DEBUG zz::x: notice.shown text=\"ERROR in the file\"
     0.200 INFO  zz::instrument: perf.report
name  ERROR  1
";
        assert_eq!(check(log, &[]), LogCheck::default());
        assert_eq!(line_count(log), 3);
        assert_eq!(line_count(""), 0);
    }

    #[test]
    fn never_log_finds_every_line_with_the_mark() {
        let log = "\
     0.010 INFO  zz::file: file.opened name=note.md
     0.020 DEBUG zz::workspace::persist: session.line_endings_reread_failed path=\"/tmp/ZZCANARY-dir/note.md\"
     0.030 TRACE zz::document_view::vim_effects: vim.handled Key(KeyInput { key: Char('Z') }) Insert -> [Insert(\"ZZCANARY typed\")]
     0.040 WARN  gpui::window: ZZCANARY at the head
name  ZZCANARY  1
";
        let found = leaks(log, "ZZCANARY");
        assert_eq!(
            found,
            [
                Leak {
                    line: 2,
                    head: "0.020 DEBUG zz::workspace::persist: session.line_endings_reread_failed"
                },
                Leak {
                    line: 3,
                    head: "0.030 TRACE zz::document_view::vim_effects: vim.handled"
                },
                // 目印より前まで
                Leak {
                    line: 4,
                    head: "0.040 WARN  gpui::window: "
                },
                // 頭のない行（複数行の本文の続き）は、頭を書かない
                Leak { line: 5, head: "" },
            ]
        );
        // 行の頭には、目印のほかの文字（フォルダの名前・打った文字）を入れない
        assert!(found.iter().all(|leak| !leak.head.contains("ZZCANARY")
            && !leak.head.contains("/tmp")
            && !leak.head.contains("typed")));
    }

    #[test]
    fn never_log_passes_a_log_without_the_mark() {
        let log = "     0.010 DEBUG zz::file: file.opened name=note.md\n";
        assert_eq!(leaks(log, "ZZCANARY"), []);
        assert_eq!(leaks("", "ZZCANARY"), []);
        // 大文字と小文字は区別する（目印はそのまま探す）
        assert_eq!(
            leaks("     0.010 DEBUG zz::x: a.b text=zzcanary\n", "ZZCANARY"),
            []
        );
    }
}
