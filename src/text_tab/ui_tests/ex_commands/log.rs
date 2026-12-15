//! Ex コマンドとキーのログの行（文書の画面と同じ名前と細かさ）: `:` の確定は Event → Effect の行（`ex.handled`）と
//! 走った一覧の行の名前（`ex.ran`）を debug に、キーと `/` `?` の確定は `vim.handled` を trace にだけ書く。

use crate::test_support::{LogLine, capture_log, keys};

use super::open;

/// 捕まえた行のうち、細かさが `level` で `head` で始まる行の本文
fn logged<'a>(lines: &'a [LogLine], level: log::Level, head: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.level == level && line.text.starts_with(head))
        .map(|line| line.text.as_str())
        .collect()
}

/// `:` で確定したコマンドは、Event → Effect の行（`ex.handled`）と走った一覧の行の名前（`ex.ran`）を debug に
/// 1 行ずつ書く（確定を `vim.handled` には書かない）。キーを打つだけなら、debug には `ex.` の行も `vim.handled` も
/// 書かず、`vim.handled` を trace にだけ書く
#[gpui_kit::test]
fn a_submitted_ex_command_is_logged_at_debug_and_keys_only_at_trace(
    cx: &mut gpui_kit::TestAppContext,
) {
    use log::Level::{Debug, Trace};

    let (host, _tab, cx) = open(cx, "abc\n");
    let typed = capture_log(|| keys(cx, "x"));
    assert_eq!(logged(&typed, Debug, "ex."), Vec::<&str>::new());
    assert_eq!(logged(&typed, Debug, "vim.handled"), Vec::<&str>::new());
    assert_eq!(
        logged(&typed, Trace, "vim.handled Key(").len(),
        1,
        "{typed:#?}"
    );
    let written = capture_log(|| keys(cx, ":w<enter>"));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(
        logged(&written, Debug, "ex."),
        [
            "ex.handled CommandLineSubmitted(\"w\") -> [MoveCursor(0), Write(Unforced)]",
            "ex.ran name=w",
        ]
    );
    assert_eq!(logged(&written, Debug, "vim.handled"), Vec::<&str>::new());
    assert_eq!(
        logged(&written, Trace, "vim.handled CommandLineSubmitted("),
        Vec::<&str>::new()
    );
    // `:` を打ったキーは trace に（打った文字は `:` のパレットの入力欄が受ける）
    assert!(
        !logged(&written, Trace, "vim.handled Key(").is_empty(),
        "{written:#?}"
    );
}

/// `/` `?` の確定は検索で、Ex コマンドではない: `ex.` の行を書かず、`vim.handled` を trace にだけ書く
#[gpui_kit::test]
fn a_submitted_search_is_not_logged_as_an_ex_command(cx: &mut gpui_kit::TestAppContext) {
    use log::Level::{Debug, Trace};

    let (_, _tab, cx) = open(cx, "abc\nfoo\n");
    let searched = capture_log(|| keys(cx, "/foo<enter>?abc<enter>"));
    assert_eq!(logged(&searched, Debug, "ex."), Vec::<&str>::new());
    assert_eq!(logged(&searched, Debug, "vim.handled"), Vec::<&str>::new());
    let submitted = logged(&searched, Trace, "vim.handled CommandLineSubmitted(");
    assert_eq!(submitted.len(), 2, "{searched:#?}");
    assert!(submitted[0].starts_with("vim.handled CommandLineSubmitted(\"foo\") "));
    assert!(submitted[1].starts_with("vim.handled CommandLineSubmitted(\"abc\") "));
}

/// `ex.ran` は打って確定したコマンドの 1 行だけ: `:g` の中で走るコマンド・`:norm` が打つキー・マクロで再生した
/// コマンドは書かない。名前に空白のある一覧の行は `"…"` で書く
#[gpui_kit::test]
fn ex_ran_names_only_the_submitted_command(cx: &mut gpui_kit::TestAppContext) {
    use log::Level::Debug;

    let (_, tab, cx) = open(cx, "a\nb\nc\n");
    let text = |cx: &mut gpui_kit::VisualTestContext| tab.read_with(cx, |tab, _| tab.text());
    let global = capture_log(|| keys(cx, ":g/[ab]/norm A;<enter>"));
    assert_eq!(text(cx), "a;\nb;\nc\n");
    assert_eq!(logged(&global, Debug, "ex.ran"), ["ex.ran name=g"]);
    let normal = capture_log(|| keys(cx, ":%norm A!<enter>"));
    assert_eq!(text(cx), "a;!\nb;!\nc!\n");
    assert_eq!(logged(&normal, Debug, "ex.ran"), ["ex.ran name=norm"]);
    keys(cx, "ggqq:s/!/?/<enter>jq");
    let replayed = capture_log(|| keys(cx, "@q"));
    assert_eq!(text(cx), "a;?\nb;?\nc!\n");
    assert_eq!(logged(&replayed, Debug, "ex."), Vec::<&str>::new());
    let set = capture_log(|| keys(cx, ":set nowrap<enter>"));
    assert_eq!(logged(&set, Debug, "ex.ran"), ["ex.ran name=\"set wrap\""]);
}
