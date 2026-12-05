//! AI（`claude -p` など）に渡す指示文と、返ってきた結果の読み取り。
//!
//! どちらも純粋関数。プロセスを起動して標準入力に渡す・標準出力を読むのは画面側（Imperative Shell）の仕事。

use super::is_horizontal_space;

/// AI に渡すテキストがどこか。`bool` でなく sum type で表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// 選択範囲
    Selection,
    /// ファイル全体
    WholeDocument,
}

/// 指示文の材料
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request<'a> {
    /// 利用者の指示（前後の空白は除いて渡す）
    pub instruction: &'a str,
    /// 対象のテキスト
    pub input: &'a str,
    pub file_name: Option<&'a str>,
    /// 形式の表示名（`CSV` など）。プレーンテキストなら `None`。
    /// 言語の種類は syntax 側の担当なので、ここでは表示名だけを受け取る
    pub format: Option<&'a str>,
    pub scope: Scope,
}

/// AI の返答
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// 書き換えた後のテキスト（差分を見てから適用する）
    Edit(String),
    /// 質問への答え（テキストは変えない）
    Answer(String),
}

/// 標準入力に渡す文章
#[must_use]
pub(crate) fn build(request: &Request) -> String {
    let scope = match request.scope {
        Scope::Selection => "（選択範囲）",
        Scope::WholeDocument => "（ファイル全体）",
    };
    let header = [
        format!(
            "あなたはテキストエディタに組み込まれたアシスタントです。<input> はユーザーが開いているテキスト{scope}です。"
        ),
        "指示がテキストの書き換え（追加・削除・整形・変換など）を求めているなら、書き換えた後の <input> の内容全体を <edit> と </edit> で囲んで出力してください。".to_string(),
        "指示が質問・確認・集計など、答えを知りたいだけなら、テキストは書き換えずに答えを <answer> と </answer> で囲んで出力してください。答えは日本語で簡潔に。".to_string(),
        "どちらの場合も、タグの外には何も書かないでください。<edit> の中には説明やコードフェンス（```）を付けないでください。".to_string(),
        String::new(),
        format!("指示: {}", request.instruction.trim()),
    ];
    let file_name = request.file_name.map(|name| format!("ファイル名: {name}"));
    let format = request.format.map(|format| format!("形式: {format}"));
    let body = [
        String::new(),
        "<input>".to_string(),
        request.input.to_string(),
        "</input>".to_string(),
    ];
    header
        .into_iter()
        .chain(file_name)
        .chain(format)
        .chain(body)
        .collect::<Vec<_>>()
        .join("\n")
}

/// 大きなテキストを、作業フォルダに置いたファイル（`file_name`）として渡すときの指示文。
///
/// テキストは渡さず、そのファイルだけを読んで答えてもらう。書き換えは頼まない（結果を全文で返せないため）
#[must_use]
pub(crate) fn build_for_file(instruction: &str, file_name: &str, format: Option<&str>) -> String {
    let format = format.map(|format| format!("形式: {format}"));
    [
        format!(
            "あなたはテキストエディタに組み込まれたアシスタントです。ユーザーが開いているテキスト（ファイル全体）は大きいので、作業フォルダの ./{file_name} に置きました。"
        ),
        format!(
            "必ず ./{file_name} だけを読んで調べてください。ほかのファイルやフォルダは見ないでください。ほかの場所にある同じ名前のファイルは、ユーザーが開いているものと中身が違います。"
        ),
        "指示に答えだけを返してください。答えは日本語で簡潔に、<answer> と </answer> で囲んで出力してください。タグの外には何も書かないでください。".to_string(),
        "テキストの書き換えはできません。書き換えを求められたら、できない理由を <answer> の中で短く伝えてください。".to_string(),
        String::new(),
        format!("指示: {}", instruction.trim()),
        format!("ファイル: ./{file_name}"),
    ]
    .into_iter()
    .chain(format)
    .collect::<Vec<_>>()
    .join("\n")
}

/// 作業フォルダに置くファイルの名前。開いているファイルの名前（パスの区切りは除く）、なければ `input.txt`
#[must_use]
pub(crate) fn work_file_name(file_name: Option<&str>) -> String {
    file_name
        .and_then(|name| name.rsplit(['/', '\\']).next())
        .map(|name| name.trim_start_matches('.'))
        .filter(|name| !name.trim().is_empty())
        .map_or_else(|| "input.txt".to_string(), str::to_string)
}

/// `<edit>` か `<answer>` を読む。どちらのタグもなければ書き換えとして扱う（total function）。
#[must_use]
pub(crate) fn parse(output: &str, original: &str) -> Response {
    // 先に出てくるタグで決める（書き換えた本文に <answer> が含まれていても取り違えない）
    let answer_first = match (output.find("<answer>"), output.find("<edit>")) {
        (Some(answer), Some(edit)) => answer < edit,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if answer_first && let Some(answer) = enclosed(output, "answer") {
        return Response::Answer(answer.trim().to_string());
    }
    Response::Edit(clean(enclosed(output, "edit").unwrap_or(output), original))
}

/// `<tag>` と最後の `</tag>` の間（タグの直後・直前の改行 1 つは除く）
fn enclosed<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text.rfind(&close)?;
    let inner = text.get(start..end)?;
    let inner = inner.strip_prefix('\n').unwrap_or(inner);
    Some(inner.strip_suffix('\n').unwrap_or(inner))
}

/// コードフェンスで囲まれていたら外し、末尾の改行を元のテキストに合わせる
#[must_use]
pub(crate) fn clean(output: &str, original: &str) -> String {
    let is_blank = |line: &&str| line.chars().all(is_horizontal_space);
    let lines: Vec<&str> = output.split('\n').collect();
    let first = lines.iter().position(|line| !is_blank(line));
    let last = lines.iter().rposition(|line| !is_blank(line));
    let mut lines: &[&str] = match (first, last) {
        (Some(first), Some(last)) => &lines[first..=last],
        _ => &[],
    };
    if let [open, inner @ .., close] = lines
        && open.starts_with("```")
        && close.trim_matches(is_horizontal_space) == "```"
    {
        lines = inner;
    }
    // <input> タグごと返してきたときも外す
    if let ["<input>", inner @ .., "</input>"] = lines {
        lines = inner;
    }
    let mut text = lines.join("\n");
    if original.ends_with('\n') {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AiConfig, AppConfig, parse as parse_config};
    use proptest::prelude::*;

    #[test]
    fn builds_prompt() {
        let prompt = build(&Request {
            instruction: " 合計して ",
            input: "a,1\n",
            file_name: Some("x.csv"),
            format: Some("CSV"),
            scope: Scope::Selection,
        });
        assert!(prompt.contains("指示: 合計して\n"));
        assert!(prompt.contains("ファイル名: x.csv"));
        assert!(prompt.contains("形式: CSV"));
        assert!(prompt.contains("テキスト（選択範囲）です。"));
        assert!(prompt.ends_with("<input>\na,1\n\n</input>"));
    }

    #[test]
    fn builds_prompt_for_whole_file_without_name_or_format() {
        let prompt = build(&Request {
            instruction: "整えて",
            input: "x",
            file_name: None,
            format: None,
            scope: Scope::WholeDocument,
        });
        assert!(prompt.contains("テキスト（ファイル全体）です。"));
        assert!(!prompt.contains("ファイル名:"));
        assert!(!prompt.contains("形式:"));
        assert!(prompt.ends_with("指示: 整えて\n\n<input>\nx\n</input>"));
    }

    #[test]
    fn cleans_up_output() {
        assert_eq!(clean("```csv\na,1\nb,2\n```\n", "x\n"), "a,1\nb,2\n");
        assert_eq!(clean("\na,1\n\n", "x"), "a,1");
        assert_eq!(clean("<input>\nv\n</input>", "x"), "v");
        assert_eq!(clean(" \n\t\n", "x"), "");
    }

    #[test]
    fn distinguishes_edit_from_answer() {
        assert_eq!(
            parse("<answer>\n6 日です。\n</answer>\n", "x\n"),
            Response::Answer("6 日です。".to_string())
        );
        assert_eq!(
            parse("<edit>\na,1\nb,2\n</edit>", "x\n"),
            Response::Edit("a,1\nb,2\n".to_string())
        );
        assert_eq!(
            parse("<edit>\n```\nv\n```\n</edit>", "x"),
            Response::Edit("v".to_string())
        );
        assert_eq!(
            parse("a,1\n", "x\n"),
            Response::Edit("a,1\n".to_string()),
            "タグがなければ書き換え"
        );
        assert_eq!(
            parse("<edit>\n<answer> を含む本文\n</edit>", "x"),
            Response::Edit("<answer> を含む本文".to_string()),
            "本文に開きタグだけあっても書き換え"
        );
        assert_eq!(
            parse("<edit>\n<answer>a</answer>\n</edit>", "x"),
            Response::Edit("<answer>a</answer>".to_string())
        );
    }

    #[test]
    fn close_tag_before_open_tag_is_not_enclosure() {
        assert_eq!(
            parse("</answer><answer>", "x"),
            Response::Edit("</answer><answer>".to_string())
        );
    }

    /// AI の設定（`[ai] command`）の既定値
    #[test]
    fn ai_command_config() {
        assert_eq!(
            AppConfig::default().ai.command.as_str(),
            AiConfig::DEFAULT_COMMAND
        );
        assert!(AiConfig::DEFAULT_COMMAND.contains("--tools ''"));
        let outcome = parse_config("[ai]\ncommand = \"claude -p --model haiku\"").unwrap();
        assert_eq!(
            outcome.config.ai.command.as_str(),
            "claude -p --model haiku"
        );
        let invalid = parse_config("[ai]\ncommand = \" \"").unwrap();
        assert_eq!(
            invalid.config.ai.command.as_str(),
            AiConfig::DEFAULT_COMMAND
        );
        let keys: Vec<&str> = invalid.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, ["ai.command"]);
    }

    /// 空白だけでもフェンスでもタグでもない行
    fn body() -> impl Strategy<Value = String> {
        prop::collection::vec("[a-zあ,][a-zあ, ]{0,5}", 1..6).prop_map(|lines| lines.join("\n"))
    }

    proptest! {
        /// <edit> で囲んでもフェンスで囲んでも、本文が取り出せ、末尾の改行は元のテキストに合わせる
        #[test]
        fn extracts_edit_body(body in body(), newline: bool) {
            let original = if newline { "x\n" } else { "x" };
            let expected = if newline { format!("{body}\n") } else { body.clone() };
            prop_assert_eq!(parse(&format!("<edit>\n{body}\n</edit>"), original), Response::Edit(expected.clone()));
            prop_assert_eq!(parse(&format!("<edit>\n```\n{body}\n```\n</edit>\n"), original), Response::Edit(expected.clone()));
            prop_assert_eq!(parse(&format!("\n{body}\n\n"), original), Response::Edit(expected));
        }

        #[test]
        fn extracts_answer_body(body in body()) {
            prop_assert_eq!(
                parse(&format!("<answer>\n {body} \n</answer>"), "x"),
                Response::Answer(body.trim().to_string())
            );
        }
    }

    /// 両方のタグがあるときは、先に出てくるほうで決める
    #[test]
    fn the_tag_that_comes_first_decides() {
        assert_eq!(
            parse(
                "<answer>\n6 日です。\n</answer>\n<edit>\na,1\n</edit>",
                "x\n"
            ),
            Response::Answer("6 日です。".to_string())
        );
        assert_eq!(
            parse("<edit>\na,<answer>1</answer>\n</edit>", "x\n"),
            Response::Edit("a,<answer>1</answer>\n".to_string())
        );
    }
}
