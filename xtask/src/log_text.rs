//! 場面の `log`・`no_log`・`wait_log` で探す文字列の頭の語（`<機能>.<出来事>`）が、zz の `src/` のログの出来事の
//! 名前とそのまま一致するかを確かめる（テストだけが使う）。
//!
//! 場面は zz のログの行に頼るので、`src/` で出来事の名前を変えて場面を直し忘れると、シナリオテストを実行したときに
//! 初めて分かる（シナリオテストを実行する CI は main への push ごとにだけ動き、プルリクエストでは実行しない）。
//! ふつうのテストの CI で先に分かるよう、`src/` の `log::trace!` 〜 `log::error!` の最初の文字列（書式）の頭の語を集め、場面の文字列の頭の語
//! （最初の空白まで）がそのどれかと同じかを調べる。`no_log` は、ない名前だといつも通ってしまうので、なおさら。
//!
//! 書式がどれも `<機能>.<出来事>` で始まることは、zz の名前のテスト（`log_names_tests`）が確かめる。
//! 頭の語のあとの値（`count=3`）は調べない（値は書式の `{…}` から出るので、場面ごとに違う）。
//! 場面の頭の `never_log`（ログに出てはならない目印の文字）と `never_kept`（データフォルダに残ってはならない目印の
//! 文字）と `kept`（データフォルダに残っているはずの目印）は手順でなく、出来事の名前でもないので調べない。
//!
//! 頭の語が出来事の名前でなくても通す文字列が 1 つだけある: 依存の crate の行を伏せた形（`<出どころ>: <hidden>`。
//! 機微なタブが開いている間に zz のロガーが書く）。出どころは依存のモジュールのパスで、`src/` にはないので、名前の
//! 表では確かめられない。伏せた形そのもので、しかも「あること」を見る手順（`log`・`wait_log`）のときだけ通す
//! （`no_log` は、出どころを書き間違えるといつも通ってしまうので通さない）。ロガーがその形で書いていることも見る

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// ログを書くマクロ（この直後の最初の文字列を書式として読む）
const MACROS: [&str; 5] = [
    "log::trace!(",
    "log::debug!(",
    "log::info!(",
    "log::warn!(",
    "log::error!(",
];

/// `dir` の下の `.rs` を全部読み、ログの出来事の名前（書式の頭の語）を集める
pub fn event_names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).unwrap();
                names.extend(
                    formats_in(&source)
                        .iter()
                        .map(|format| head(format))
                        .filter(|head| is_event_name(head))
                        .map(str::to_string),
                );
            }
        }
    }
    names
}

/// ソースの中の、ログのマクロのあとの最初の文字列（書式）。`target:` などで始まるものは読まない
fn formats_in(source: &str) -> Vec<String> {
    let mut formats = Vec::new();
    for name in MACROS {
        let mut rest = source;
        while let Some(at) = rest.find(name) {
            rest = &rest[at + name.len()..];
            if let Some(format) = string_literal(rest.trim_start()) {
                formats.push(format);
            }
        }
    }
    formats
}

/// `text` の頭の文字列リテラル（`"…"`。エスケープを解く。行末の `\` は、次の行の頭の空白ごと飛ばす）。
/// 頭が `"` でなければ `None`
fn string_literal(text: &str) -> Option<String> {
    let mut chars = text.strip_prefix('"')?.chars().peekable();
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                '\n' => while chars.next_if(|ch| ch.is_whitespace()).is_some() {},
                other => value.push(other),
            },
            ch => value.push(ch),
        }
    }
    None
}

/// 行・書式の頭の語（最初の空白か改行まで。`find_bar.opened focus=search` → `find_bar.opened`）
pub fn head(text: &str) -> &str {
    text.split([' ', '\n']).next().unwrap_or_default()
}

/// 出来事の名前の形（`<機能>.<出来事>`。どちらも英小文字・数字・`_`）か。名前の形でない書式の頭（`{}` や文の頭の語）は
/// 集めない（集めると、場面の文字列が同じ文の頭で始まるだけで通ってしまう）
fn is_event_name(head: &str) -> bool {
    let word = |word: &str| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    head.split_once('.')
        .is_some_and(|(feature, event)| word(feature) && word(event))
}

/// 依存の crate の行を伏せたときに、出どころのあとに書く文（zz のロガーの書式と同じ）
const HIDDEN_TAIL: &str = ": <hidden>";

/// 依存の crate の行を伏せた形（`<出どころ>: <hidden>`）か。出どころは、モジュールのパスの形（`a::b`。区切りの間は
/// 英数字と `_`）だけを受ける。あとに文が続く形は受けない（依存の文に頼る場面は、依存の版が上がると黙って外れる）
fn is_hidden_dependency_line(text: &str) -> bool {
    let segment = |segment: &str| {
        !segment.is_empty()
            && segment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    text.strip_suffix(HIDDEN_TAIL)
        .is_some_and(|target| target.contains("::") && target.split("::").all(segment))
}

/// 場面の手順が探す文字列として通るか。頭の語が出来事の名前（`names`）にあれば通る。なければ、依存の crate の行を
/// 伏せた形で、しかも「あること」を見る手順のときだけ通る（`absent` は「ないこと」を見る手順 = `no_log`）
fn passes(text: &str, absent: bool, names: &BTreeSet<String>) -> bool {
    names.contains(head(text)) || (!absent && is_hidden_dependency_line(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_scene::Step;

    /// 場面がログで探す文字列の頭の語は、zz の `src/` のログの出来事の名前のどれかとそのまま同じであること
    /// （`src/` の名前を変えて場面を直し忘れたら、流さなくても CI で分かる。`no_log` は、ない名前だといつも通って
    /// しまうので、なおさら）
    #[test]
    fn every_logged_text_in_the_scenes_names_an_event_in_src() {
        let names = event_names(&crate::root().join("src"));
        assert!(names.len() > 50, "ログの出来事の名前を読めていない");
        // 時間を測る場面（`scenes/perf/`。フォルダの直下だけを読むので、分けて読む）も見る
        let mut scenes = zz_scene::load_dir(&crate::root().join("scenes"), &[]).unwrap();
        scenes.extend(zz_scene::load_dir(&crate::root().join("scenes/perf"), &[]).unwrap());
        let mut checked = 0;
        let mut hidden = 0;
        let mut problems = Vec::new();
        for (name, scene) in &scenes {
            for step in &scene.steps {
                let (Step::Log(text) | Step::NoLog(text) | Step::WaitLog { text, .. }) = step
                else {
                    continue;
                };
                if !passes(text, matches!(step, Step::NoLog(_)), &names) {
                    problems.push(format!(
                        "{name}: {text:?} の頭の語 {:?} は、src/ のログの出来事の名前にない",
                        head(text)
                    ));
                }
                hidden += usize::from(is_hidden_dependency_line(text));
                checked += 1;
            }
        }
        assert_ne!(checked, 0);
        assert!(
            problems.is_empty(),
            "場面の文字列が、ログの出来事の名前（`<機能>.<出来事>`）で始まらない（{} 件）:\n{}",
            problems.len(),
            problems.join("\n")
        );
        // 伏せた形を探す場面があるなら、ロガーが今もその形で書いていること（書式を変えて場面を直し忘れたら分かる）
        if hidden > 0 {
            let logger = fs::read_to_string(crate::root().join("src/logger.rs")).unwrap();
            assert!(
                logger.contains(&format!("{{target}}{HIDDEN_TAIL}")),
                "src/logger.rs が、依存の crate の行を `<出どころ>{HIDDEN_TAIL}` の形で書いていない"
            );
        }
    }

    #[test]
    fn a_hidden_dependency_line_passes_only_where_it_must_appear() {
        let names = BTreeSet::from(["find_bar.opened".to_string()]);
        let hidden = "some_crate::text::markdown: <hidden>";
        // 出来事の名前は、どの手順でも通る
        assert!(passes("find_bar.opened focus=search", false, &names));
        assert!(passes("find_bar.opened", true, &names));
        assert!(!passes("find_bar.closed", false, &names));
        // 伏せた形は、あることを見る手順でだけ通る
        assert!(passes(hidden, false, &names));
        assert!(!passes(hidden, true, &names));
        for not_hidden in [
            // 文が続く（依存の文そのもの）
            "some_crate::text::markdown: unsupported tag",
            "some_crate::text::markdown: <hidden> more",
            // 出どころがモジュールのパスの形でない
            "find_bar.missing: <hidden>",
            "some_crate: <hidden>",
            "some_crate::: <hidden>",
            "::markdown: <hidden>",
            "some crate::markdown: <hidden>",
            ": <hidden>",
            "<hidden>",
        ] {
            assert!(!is_hidden_dependency_line(not_hidden), "{not_hidden}");
            assert!(!passes(not_hidden, false, &names), "{not_hidden}");
        }
    }

    #[test]
    fn reads_the_head_of_the_format_after_the_log_macros() {
        let source = r#"
            log::debug!("find_bar.match_selected current={} total={} at={}", a, b, c);
            log::info!(
                "file.save_refused name={} \
                 read={}",
                path
            );
            log::warn!(target: "x", "skipped");
            log::info!("perf.report\n{}", report());
            log::trace!("vim.handled {event:?}");
        "#;
        let mut formats = formats_in(source);
        formats.sort();
        assert_eq!(
            formats,
            [
                "file.save_refused name={} read={}",
                "find_bar.match_selected current={} total={} at={}",
                "perf.report\n{}",
                "vim.handled {event:?}",
            ]
        );
        let heads: Vec<&str> = formats.iter().map(|format| head(format)).collect();
        assert_eq!(
            heads,
            [
                "file.save_refused",
                "find_bar.match_selected",
                "perf.report",
                "vim.handled",
            ]
        );
        // 場面の文字列の頭の語
        assert_eq!(head("find_bar.opened focus=search"), "find_bar.opened");
        assert_eq!(head("find_bar.closed"), "find_bar.closed");
        // 古い形の文字列は、頭の語が名前の形にならない
        assert_eq!(head("find bar: closed"), "find");
        assert!(is_event_name("find_bar.closed"));
        for not_a_name in [
            "find",
            "{}",
            "table:",
            "find_bar.",
            ".closed",
            "find bar.closed",
            "Find.closed",
        ] {
            assert!(!is_event_name(not_a_name), "{not_a_name}");
        }
    }
}
