use proptest::prelude::*;

use super::*;

/// `|` の所（`|` を除いたテキストのオフセット）の経路を、`a › 0 › b` の形の文字列にする
fn path(marked: &str) -> String {
    let offset = marked.find('|').unwrap();
    let text = marked.replacen('|', "", 1);
    shown(&JsonOutline::scan(&text).path_at(offset))
}

fn shown(steps: &[JsonStep]) -> String {
    steps
        .iter()
        .map(|step| match step {
            JsonStep::Key(key) => key.clone(),
            JsonStep::Index(index) => index.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" › ")
}

// オブジェクトと配列

#[test]
fn a_value_in_an_object_has_its_key() {
    assert_eq!(path(r#"{"a": |1}"#), "a");
}

#[test]
fn an_element_of_an_array_has_its_index() {
    assert_eq!(path("[1, |2, 3]"), "1");
}

#[test]
fn nested_values_have_the_whole_path() {
    assert_eq!(
        path(r#"{"servers": [{"name": "a"}, {"name": |"b"}]}"#),
        "servers › 1 › name"
    );
}

#[test]
fn the_brackets_of_a_nested_value_belong_to_it() {
    assert_eq!(path(r#"{"a": |{"b": 1}}"#), "a");
    assert_eq!(path(r#"{"a": {"b": 1|}}"#), "a");
    assert_eq!(path(r"[[1], |[2]]"), "1");
}

// キー・値・空白の上

#[test]
fn on_a_key_the_path_ends_with_that_key() {
    assert_eq!(path(r#"{"a": {"|b": 1}}"#), "a › b");
    assert_eq!(path(r#"{|"a": 1}"#), "a");
}

#[test]
fn between_a_key_and_its_value_the_path_ends_with_that_key() {
    assert_eq!(path(r#"{"a"|: 1}"#), "a");
    assert_eq!(path(r#"{"a":| 1}"#), "a");
}

#[test]
fn on_the_last_character_of_a_value_the_path_ends_with_it() {
    assert_eq!(path(r#"{"a": "xy|z"}"#), "a");
    assert_eq!(path(r#"{"a": 12|3}"#), "a");
}

#[test]
fn right_after_a_value_is_outside_it() {
    assert_eq!(path(r#"{"a": 1|}"#), "");
    assert_eq!(path(r#"{"a": {"b": 1}|}"#), "");
}

#[test]
fn spaces_and_commas_between_members_are_in_the_parent() {
    assert_eq!(path(r#"{"a": 1|, "b": 2}"#), "");
    assert_eq!(path(r#"{"a": 1, | "b": 2}"#), "");
    assert_eq!(path(r#"{"x": {"a": 1,|  "b": 2}}"#), "x");
}

// 根

#[test]
fn the_brackets_of_the_root_have_no_path() {
    assert_eq!(path(r#"|{"a": 1}"#), "");
    assert_eq!(path(r#"{"a": 1|}"#), "");
}

#[test]
fn a_root_scalar_has_no_path() {
    assert_eq!(path("4|2"), "");
}

#[test]
fn outside_the_root_has_no_path() {
    assert_eq!(path(r#"  |  {"a": 1}"#), "");
    assert_eq!(path(r#"{"a": 1}  |"#), "");
}

#[test]
fn an_empty_text_has_no_path() {
    assert_eq!(path("|"), "");
}

#[test]
fn each_root_value_starts_its_own_path() {
    assert_eq!(path("{\"a\": 1}\n{\"b\": |2}\n"), "b");
    assert_eq!(path("[1]\n[3, |4]"), "1");
}

// 壊れた JSON

#[test]
fn before_a_missing_comma_the_path_is_shown() {
    assert_eq!(path(r#"{"a": |1 "b": 2}"#), "a");
}

#[test]
fn after_a_missing_comma_there_is_no_path() {
    assert_eq!(path(r#"{"a": 1 "b": |2}"#), "");
    assert_eq!(path(r#"{"a": 1 |"b": 2}"#), "", "壊れた所の上も");
}

#[test]
fn an_unclosed_value_is_closed_at_the_end_of_the_text() {
    assert_eq!(path(r#"{"a": {"b": |1"#), "a › b");
    assert_eq!(path(r#"{"a": [1, |"#), "");
}

#[test]
fn a_mismatched_bracket_breaks_the_rest() {
    assert_eq!(path(r#"{"a": [1, |2}, "c": 3}"#), "a › 1");
    assert_eq!(path(r#"{"a": [1, 2}, "c": |3}"#), "");
}

#[test]
fn an_unclosed_string_breaks_the_rest() {
    assert_eq!(path("{\"a\": |1, \"b\": \"x\n}"), "a");
    assert_eq!(path("{\"a\": 1, \"b\": \"|x\n}"), "");
    assert_eq!(path("{\"a\": 1, \"b\": \"x\n, \"c\": |2}"), "");
}

#[test]
fn a_missing_value_breaks_the_rest() {
    assert_eq!(path(r#"{"a": , "b": |1}"#), "");
    assert_eq!(path(r#"{"a" "b": |1}"#), "");
}

#[test]
fn a_comma_between_root_values_breaks_the_rest() {
    assert_eq!(path("[1], [|2]"), "");
}

#[test]
fn an_empty_element_breaks_the_rest() {
    assert_eq!(path("[1,, |2]"), "");
}

// JSONC と JSON5

#[test]
fn comments_are_skipped() {
    assert_eq!(path("{// note\n  \"a\": /* x */ |1}"), "a");
    assert_eq!(path("{\"a\": /* { [ \" */ |1}"), "a");
    assert_eq!(path("{\"a\": 1, // ] }\n \"b\": |2}"), "b");
}

#[test]
fn trailing_commas_are_allowed() {
    assert_eq!(path(r#"{"a": [1, 2,], "b": |3,}"#), "b");
}

#[test]
fn unquoted_keys_are_read() {
    assert_eq!(path("{a: {b_c: |1}}"), "a › b_c");
    assert_eq!(path("{$id: |1}"), "$id");
}

#[test]
fn single_quoted_strings_are_read() {
    assert_eq!(path("{'a': 'x', 'b': |'y'}"), "b");
    assert_eq!(path("{'it\\'s': |1}"), "it's");
}

#[test]
fn json5_values_are_read_as_they_are() {
    assert_eq!(path("{a: +Infinity, b: 0x1F, c: |.5}"), "c");
}

#[test]
fn a_comment_ends_an_unquoted_value() {
    assert_eq!(path("{a: 1// c\n, b: |2}"), "b");
}

// 文字列の中

#[test]
fn brackets_inside_strings_are_text() {
    assert_eq!(path(r#"{"x": "[{", "y": |1}"#), "y");
    assert_eq!(path(r#"{"a]": {"k}": |1}}"#), "a] › k}");
}

#[test]
fn escaped_quotes_stay_inside_strings() {
    assert_eq!(path(r#"{"a\"b": {"c": "d\"e", "f": |1}}"#), "a\"b › f");
}

#[test]
fn escapes_in_keys_are_decoded() {
    assert_eq!(path(r#"{"été": |1}"#), "été");
    assert_eq!(path(r#"{"😀": |1}"#), "😀");
    assert_eq!(path(r#"{"a\/b\\c": |1}"#), "a/b\\c");
}

#[test]
fn control_characters_in_keys_become_spaces() {
    assert_eq!(path(r#"{"a\nb\tc": |1}"#), "a b c");
}

#[test]
fn broken_escapes_in_keys_stay_readable() {
    assert_eq!(path(r#"{"\uZZ": |1}"#), "uZZ");
    assert_eq!(path(r#"{"\ud800x": |1}"#), "\u{fffd}x");
}

#[test]
fn keys_and_values_can_be_written_in_any_script() {
    assert_eq!(path(r#"{"名前": {"よみ": "|やまだ"}}"#), "名前 › よみ");
}

// 深さ

#[test]
fn a_deep_nesting_does_not_use_up_the_stack() {
    let depth = 100_000;
    let text = "[".repeat(depth);
    let outline = JsonOutline::scan(&text);
    assert_eq!(outline.path_at(depth - 1).len(), depth - 1);
    assert_eq!(outline.path_at(depth), []);
}

#[test]
fn the_debug_output_does_not_show_keys() {
    let outline = JsonOutline::scan(r#"{"secret": 1}"#);
    assert_eq!(format!("{outline:?}"), "JsonOutline(2 values)");
}

// 性質

proptest! {
    /// どのオフセットでも（文字の途中・テキストの外でも）止まらず、答えを返す
    #[test]
    fn every_offset_has_an_answer(text in r#"[{}\[\]:,"'/*\\ \nab1é]{0,40}"#, offset in 0..48_usize) {
        let outline = JsonOutline::scan(&text);
        let steps = outline.path_at(offset);
        if offset >= text.len() {
            prop_assert!(steps.is_empty());
        }
    }
}

/// 作る JSON の値
#[derive(Debug, Clone)]
enum Node {
    Scalar(&'static str),
    Array(Vec<Node>),
    Object(Vec<(&'static str, Node)>),
}

fn any_node() -> impl Strategy<Value = Node> {
    let leaf = prop::sample::select(vec![
        "1",
        "-2.5e3",
        "true",
        "null",
        "\"s\"",
        "\"a]b{\"",
        "\"q\\\"q\"",
        "'x'",
    ])
    .prop_map(Node::Scalar);
    let key = prop::sample::select(vec!["a", "b", "x:y", "q\"q", "[", "é", "a b"]);
    leaf.prop_recursive(4, 32, 4, move |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..4).prop_map(Node::Array),
            proptest::collection::vec((key.clone(), inner), 0..4).prop_map(Node::Object),
        ]
    })
}

/// `node` を `text` に書き、値ごとに、値の頭のオフセットと、作ったときの経路を `starts` に積む。
/// `gap` は区切りの記号のあとに入れる空白かコメント
fn write(
    node: &Node,
    path: &mut Vec<JsonStep>,
    gap: &str,
    text: &mut String,
    starts: &mut Vec<(usize, Vec<JsonStep>)>,
) {
    starts.push((text.len(), path.clone()));
    match node {
        Node::Scalar(scalar) => text.push_str(scalar),
        Node::Array(items) => {
            text.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                text.push_str(gap);
                path.push(JsonStep::Index(index));
                write(item, path, gap, text, starts);
                path.pop();
            }
            text.push_str(gap);
            text.push(']');
        }
        Node::Object(members) => {
            text.push('{');
            for (index, (key, value)) in members.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                text.push_str(gap);
                text.push('"');
                text.push_str(&key.replace('\\', "\\\\").replace('"', "\\\""));
                text.push('"');
                text.push_str(gap);
                text.push(':');
                text.push_str(gap);
                path.push(JsonStep::Key((*key).to_string()));
                write(value, path, gap, text, starts);
                path.pop();
            }
            text.push_str(gap);
            text.push('}');
        }
    }
}

proptest! {
    /// 作った JSON の値ごとに、値の頭のオフセットの経路が、作ったときの経路と同じ（2 つ目の根の値も）
    #[test]
    fn the_path_at_the_head_of_each_value_is_the_path_it_was_written_at(
        first in any_node(),
        second in any_node(),
        gap in prop::sample::select(vec!["", " ", "\n  ", " /* c */ ", " // c\n"]),
    ) {
        let mut text = String::new();
        let mut starts = Vec::new();
        write(&first, &mut Vec::new(), gap, &mut text, &mut starts);
        text.push('\n');
        write(&second, &mut Vec::new(), gap, &mut text, &mut starts);
        let outline = JsonOutline::scan(&text);
        for (offset, expected) in starts {
            prop_assert_eq!(outline.path_at(offset), expected, "{} at {}", text, offset);
        }
    }
}
