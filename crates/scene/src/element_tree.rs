//! シナリオの画面の要素のツリー（element tree）の書き方と、基準との比べ方（純粋関数）。
//!
//! zz の `scene_player` は、手順 `shot` で画像を撮るたびに、そのフレームで上流の試験の仕組みが覚えていた要素
//! （ID の並び・場所・大きさ・役割・ラベル・値・フォーカスなど）を 1 要素 1 行で、出力のフォルダの [`FILE`] に書く。
//! `cargo xtask shot` は、その中身を OS ごとの基準（`scenes/trees/<OS>/<シナリオ>.tree`）と [`compare`] で比べる。
//!
//! - 要素の場所と大きさは、描画のドライバー（GPU か CPU か）には左右されないが、フォントには左右される。そのため
//!   ファイルの頭に、そのとき使えたフォントを書く（[`FONTS`] の行）。基準とフォントが違えば比べない
//!   （[`Comparison::FontsDiffer`]）
//! - 画像のピクセルは比べない（画像は人と作業エージェントが目で見るために撮る）
//! - 長い値（本文の入力欄の値は本文そのもの）は、長さとハッシュだけを書く（[`LONGEST_SHOWN_VALUE`]）

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// シナリオの出力のフォルダに書くファイルの名前（基準も同じ書き方）
pub const FILE: &str = "elements.tree";

/// 基準を置くフォルダ（シナリオのフォルダからの相対。この下に OS の名前のフォルダを置く）
pub const BASELINE_DIR: &str = "trees";

/// 基準のファイルの拡張子（`<シナリオ>.tree`）
pub const BASELINE_EXTENSION: &str = "tree";

/// フォントの行の頭（ファイルの 1 行目）
pub const FONTS: &str = "fonts: ";

/// 画像 1 枚ぶんの区切りの行の頭（`== 10-typed`。あとは画像のファイル名から `.png` を除いたもの）
pub const SHOT: &str = "== ";

/// 値をそのまま書く長さの上限（文字の数）。超える値は、長さとハッシュだけを書く（本文の入力欄の値は本文そのもので、
/// 1 行が長くなりすぎるため。違えばハッシュが変わるので、比べることはできる）
pub const LONGEST_SHOWN_VALUE: usize = 80;

/// 画面の要素 1 つ（上流の試験の仕組みが、最後に描いたフレームで覚えていたもの）
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// 上に並ぶ要素の ID と、その要素の ID（外から内へ）
    pub path: Vec<String>,
    /// 場所と大きさ（論理ピクセル。左・上・幅・高さ）
    pub bounds: [f32; 4],
    /// ウインドウと親の要素の中に見えているか
    pub visible: bool,
    /// アクセシビリティの役割（`Button` など）
    pub role: Option<String>,
    /// アクセシビリティのラベル
    pub label: Option<String>,
    /// アクセシビリティの説明
    pub description: Option<String>,
    /// 値がないときに出す案内
    pub placeholder: Option<String>,
    /// アクセシビリティの値（本文の入力欄なら本文）
    pub value: Option<String>,
    /// 上流が持っている、あるかないかの性質（持っていないものは並べない）
    pub states: Vec<(State, bool)>,
    /// フォーカス
    pub focus: Focus,
}

/// 要素の、あるかないかの性質（上流のアクセシビリティの情報）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Checked,
    Indeterminate,
    Selected,
    Expanded,
    Disabled,
}

impl State {
    /// ファイルに書く名前
    fn name(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::Indeterminate => "indeterminate",
            Self::Selected => "selected",
            Self::Expanded => "expanded",
            Self::Disabled => "disabled",
        }
    }
}

/// 要素のフォーカス
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// フォーカスを受ける要素と分からない（書かない）
    Unknown,
    /// フォーカスを持っている
    Focused,
    /// フォーカスを受ける要素だが、持っていない
    Unfocused,
    /// フォーカスを受ける要素なのに、上流がフォーカスとの結び付けを見られなかった
    Missed,
}

impl Element {
    /// ファイルに書く 1 行（`status-bar.read-only @972,776.5 20x20 role=Button description="…" focused=false`）
    #[must_use]
    pub fn line(&self) -> String {
        let [left, top, width, height] = self.bounds.map(number);
        let mut line = format!("{} @{left},{top} {width}x{height}", self.path.join("."));
        if !self.visible {
            line.push_str(" hidden");
        }
        if let Some(role) = &self.role {
            let _ = write!(line, " role={role}");
        }
        for (name, text) in [
            ("label", &self.label),
            ("description", &self.description),
            ("placeholder", &self.placeholder),
        ] {
            if let Some(text) = text {
                let _ = write!(line, " {name}={text:?}");
            }
        }
        if let Some(value) = &self.value {
            let _ = write!(line, " value={}", shown_value(value));
        }
        for (state, on) in &self.states {
            let _ = write!(line, " {}={on}", state.name());
        }
        match self.focus {
            Focus::Unknown => {}
            Focus::Focused => line.push_str(" focused=true"),
            Focus::Unfocused => line.push_str(" focused=false"),
            Focus::Missed => line.push_str(" focused=missed"),
        }
        line
    }
}

/// 値を書く形。短ければそのまま（引用符でくくり、改行などは `\n` と書く）、長ければ長さとハッシュ
fn shown_value(value: &str) -> String {
    let chars = value.chars().count();
    if chars <= LONGEST_SHOWN_VALUE {
        format!("{value:?}")
    } else {
        format!("<{chars} chars #{:016x}>", fnv1a(value))
    }
}

/// 文字列の 64 ビットの FNV-1a（標準のハッシュは Rust の版で変わりうるので、基準に書く値には使わない）
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// 長さを書く形（小数第 2 位までで、後ろの 0 と小数点は書かない）
fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}

/// ファイルの頭（フォントの行）
#[must_use]
pub fn header(fonts: &str) -> String {
    format!("{FONTS}{fonts}\n")
}

/// 画像 1 枚ぶん（区切りの行と、要素の行）。要素は上から、同じ高さなら左から、同じ場所なら行の順に並べる
/// （上流が覚えている順は、描いた順や内部の番号で変わりうるため）
#[must_use]
pub fn section(shot: &str, elements: &[Element]) -> String {
    let mut lines: Vec<(f32, f32, String)> = elements
        .iter()
        .map(|element| (element.bounds[1], element.bounds[0], element.line()))
        .collect();
    lines.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut text = format!("{SHOT}{shot}\n");
    for (_, _, line) in lines {
        text.push_str(&line);
        text.push('\n');
    }
    text
}

/// 読んだファイル
#[derive(Debug, PartialEq, Eq)]
struct Tree<'a> {
    /// フォントの行の中身
    fonts: &'a str,
    /// 画像ごとの（名前、要素の行）。書いた順
    shots: Vec<(&'a str, Vec<&'a str>)>,
}

/// ファイルを読む
fn read(text: &str) -> Result<Tree<'_>, String> {
    let mut lines = text.lines();
    let fonts = lines
        .next()
        .and_then(|line| line.strip_prefix(FONTS))
        .ok_or_else(|| format!("the first line is not `{FONTS}…`"))?;
    let mut shots: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in lines {
        if let Some(shot) = line.strip_prefix(SHOT) {
            shots.push((shot, Vec::new()));
        } else if let Some((_, elements)) = shots.last_mut() {
            elements.push(line);
        } else {
            return Err(format!(
                "an element before the first `{SHOT}…` line: {line}"
            ));
        }
    }
    Ok(Tree { fonts, shots })
}

/// ファイルに書いた画像の名前（書いた順）
///
/// # Errors
///
/// ファイルの形でないときは、どこがおかしいかを書いた文
pub fn shots(text: &str) -> Result<Vec<&str>, String> {
    Ok(read(text)?
        .shots
        .into_iter()
        .map(|(shot, _)| shot)
        .collect())
}

/// 基準と比べた結果
#[derive(Debug, PartialEq, Eq)]
pub enum Comparison {
    /// 同じ
    Same,
    /// 基準とフォントが違うので比べなかった（要素の場所と大きさはフォントで変わる）
    FontsDiffer {
        /// 基準のフォントの行の中身
        baseline: String,
        /// 今のフォントの行の中身
        now: String,
    },
    /// 違う（違う所。1 つ以上）
    Differs(Vec<Difference>),
}

/// 基準と違う所 1 つ
#[derive(Debug, PartialEq, Eq)]
pub enum Difference {
    /// 基準にある画像が、今はない
    MissingShot(String),
    /// 今ある画像が、基準にない
    ExtraShot(String),
    /// 同じ画像で、要素の行が違う
    Elements {
        /// 画像の名前
        shot: String,
        /// 基準にあって、今はない行
        missing: Vec<String>,
        /// 今あって、基準にない行
        extra: Vec<String>,
    },
}

/// 基準のファイルの中身と、今のファイルの中身を比べる。画像は名前で対にし、要素の行は並びによらず比べる
/// （並びは場所で決まるので、場所が同じなら行も同じ）
///
/// # Errors
///
/// どちらかがファイルの形でないときは、どちらのどこがおかしいかを書いた文
pub fn compare(baseline: &str, now: &str) -> Result<Comparison, String> {
    let baseline = read(baseline).map_err(|error| format!("the baseline: {error}"))?;
    let now = read(now).map_err(|error| format!("this run: {error}"))?;
    if baseline.fonts != now.fonts {
        return Ok(Comparison::FontsDiffer {
            baseline: baseline.fonts.to_string(),
            now: now.fonts.to_string(),
        });
    }
    let mut differences = Vec::new();
    for (shot, expected) in &baseline.shots {
        match now.shots.iter().find(|(name, _)| name == shot) {
            None => differences.push(Difference::MissingShot((*shot).to_string())),
            Some((_, found)) => {
                let (missing, extra) = line_differences(expected, found);
                if !missing.is_empty() || !extra.is_empty() {
                    differences.push(Difference::Elements {
                        shot: (*shot).to_string(),
                        missing,
                        extra,
                    });
                }
            }
        }
    }
    for (shot, _) in &now.shots {
        if !baseline.shots.iter().any(|(name, _)| name == shot) {
            differences.push(Difference::ExtraShot((*shot).to_string()));
        }
    }
    Ok(if differences.is_empty() {
        Comparison::Same
    } else {
        Comparison::Differs(differences)
    })
}

/// 基準の行 `expected` と今の行 `found` の差（同じ行が何度あってもよい。並びによらない）:
/// （基準にあって今はない行、今あって基準にない行）。どちらも元の並びで返す
fn line_differences(expected: &[&str], found: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut counts: BTreeMap<&str, isize> = BTreeMap::new();
    for line in expected {
        *counts.entry(line).or_default() += 1;
    }
    for line in found {
        *counts.entry(line).or_default() -= 1;
    }
    let mut left = counts.clone();
    let missing = expected
        .iter()
        .filter(|line| take(&mut left, line, 1))
        .map(|line| (*line).to_string())
        .collect();
    let extra = found
        .iter()
        .filter(|line| take(&mut counts, line, -1))
        .map(|line| (*line).to_string())
        .collect();
    (missing, extra)
}

/// 数え残り `counts` の `line` が `sign` の向きに残っていれば 1 つ減らして `true`
fn take(counts: &mut BTreeMap<&str, isize>, line: &str, sign: isize) -> bool {
    match counts.get_mut(line) {
        Some(count) if *count * sign > 0 => {
            *count -= sign;
            true
        }
        _ => false,
    }
}

impl Comparison {
    /// 違う所を人が読む形で（`- ` は基準にあって今はない行、`+ ` は今あって基準にない行）。同じなら空
    #[must_use]
    pub fn report(&self) -> String {
        let mut text = String::new();
        match self {
            Self::Same => {}
            Self::FontsDiffer { baseline, now } => {
                let _ = writeln!(
                    text,
                    "the fonts differ from the baseline's, so the element tree is not compared"
                );
                let _ = writeln!(text, "- {FONTS}{baseline}");
                let _ = writeln!(text, "+ {FONTS}{now}");
            }
            Self::Differs(differences) => {
                for difference in differences {
                    match difference {
                        Difference::MissingShot(shot) => {
                            let _ =
                                writeln!(text, "{shot}: in the baseline, but not taken this time");
                        }
                        Difference::ExtraShot(shot) => {
                            let _ =
                                writeln!(text, "{shot}: taken this time, but not in the baseline");
                        }
                        Difference::Elements {
                            shot,
                            missing,
                            extra,
                        } => {
                            let _ = writeln!(
                                text,
                                "{shot}: {} line(s) only in the baseline, {} line(s) only this time",
                                missing.len(),
                                extra.len()
                            );
                            for line in missing {
                                let _ = writeln!(text, "- {line}");
                            }
                            for line in extra {
                                let _ = writeln!(text, "+ {line}");
                            }
                        }
                    }
                }
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(path: &str, bounds: [f32; 4]) -> Element {
        Element {
            path: path.split('.').map(str::to_string).collect(),
            bounds,
            visible: true,
            role: None,
            label: None,
            description: None,
            placeholder: None,
            value: None,
            states: Vec::new(),
            focus: Focus::Unknown,
        }
    }

    #[test]
    fn a_plain_element_is_its_path_place_and_size() {
        assert_eq!(
            element("status-bar.mode", [0.0, 773.0, 82.0, 27.0]).line(),
            "status-bar.mode @0,773 82x27"
        );
    }

    /// 長さは小数第 2 位までで、後ろの 0 と小数点は書かない（-0 は 0）
    #[test]
    fn lengths_are_written_with_up_to_two_decimals() {
        assert_eq!(
            element("a", [972.0, 776.5, 0.126, -0.001]).line(),
            "a @972,776.5 0.13x0"
        );
    }

    #[test]
    fn every_fact_the_element_has_is_written() {
        let mut button = element("status-bar.read-only", [972.0, 776.5, 20.0, 20.0]);
        button.visible = false;
        button.role = Some("Button".to_string());
        button.label = Some("UTF-8".to_string());
        button.description = Some("Encoding \"for\" saving".to_string());
        button.placeholder = Some("Find".to_string());
        button.value = Some("a\nb".to_string());
        button.states = vec![(State::Selected, true), (State::Disabled, false)];
        button.focus = Focus::Unfocused;
        assert_eq!(
            button.line(),
            "status-bar.read-only @972,776.5 20x20 hidden role=Button label=\"UTF-8\" \
             description=\"Encoding \\\"for\\\" saving\" placeholder=\"Find\" value=\"a\\nb\" \
             selected=true disabled=false focused=false"
        );
    }

    #[test]
    fn the_focus_is_written_only_when_the_element_takes_it() {
        let line = |focus| {
            let mut input = element("input", [0.0, 0.0, 1.0, 1.0]);
            input.focus = focus;
            input.line()
        };
        assert_eq!(line(Focus::Unknown), "input @0,0 1x1");
        assert_eq!(line(Focus::Focused), "input @0,0 1x1 focused=true");
        assert_eq!(line(Focus::Missed), "input @0,0 1x1 focused=missed");
    }

    /// 長い値は、長さとハッシュだけを書く（違う値ならハッシュも違う）
    #[test]
    fn a_long_value_is_written_as_its_length_and_hash() {
        let with_value = |value: String| {
            let mut input = element("input", [0.0, 0.0, 1.0, 1.0]);
            input.value = Some(value);
            input.line()
        };
        let short = "あ".repeat(LONGEST_SHOWN_VALUE);
        assert_eq!(
            with_value(short.clone()),
            format!("input @0,0 1x1 value={short:?}")
        );
        let long = with_value("あ".repeat(LONGEST_SHOWN_VALUE + 1));
        assert!(
            long.starts_with(&format!(
                "input @0,0 1x1 value=<{} chars #",
                LONGEST_SHOWN_VALUE + 1
            )),
            "{long}"
        );
        assert_ne!(
            long,
            with_value(format!("{}い", "あ".repeat(LONGEST_SHOWN_VALUE)))
        );
    }

    /// FNV-1a の決まった値（版や機械で変わらない）
    #[test]
    fn the_hash_is_fnv1a() {
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }

    /// 要素は上から、同じ高さなら左から並べる（渡した順によらない）
    #[test]
    fn a_section_lists_the_elements_from_the_top_left() {
        let elements = [
            element("c", [5.0, 10.0, 1.0, 1.0]),
            element("b", [0.0, 10.0, 1.0, 1.0]),
            element("a", [9.0, 0.0, 1.0, 1.0]),
        ];
        assert_eq!(
            section("10-typed", &elements),
            "== 10-typed\na @9,0 1x1\nb @0,10 1x1\nc @5,10 1x1\n"
        );
    }

    fn tree(fonts: &str, shots: &[(&str, &[Element])]) -> String {
        let mut text = header(fonts);
        for (shot, elements) in shots {
            text.push_str(&section(shot, elements));
        }
        text
    }

    #[test]
    fn the_same_tree_is_the_same() {
        let elements = [element("a", [0.0, 0.0, 1.0, 1.0])];
        let text = tree("mono", &[("01-a", &elements), ("02-b", &[])]);
        assert_eq!(compare(&text, &text), Ok(Comparison::Same));
        assert_eq!(shots(&text), Ok(vec!["01-a", "02-b"]));
    }

    /// 要素が 1 つ消えると、その画像の違いとして、消えた行を出す
    #[test]
    fn a_missing_element_differs() {
        let a = element("a", [0.0, 0.0, 1.0, 1.0]);
        let b = element("b", [0.0, 5.0, 1.0, 1.0]);
        let baseline = tree("mono", &[("01-a", &[a.clone(), b.clone()])]);
        let now = tree("mono", &[("01-a", &[a])]);
        let compared = compare(&baseline, &now).unwrap();
        assert_eq!(
            compared,
            Comparison::Differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                missing: vec![b.line()],
                extra: Vec::new(),
            }])
        );
        assert_eq!(
            compared.report(),
            "01-a: 1 line(s) only in the baseline, 0 line(s) only this time\n- b @0,5 1x1\n"
        );
    }

    /// 動いた要素は、基準の行と今の行の両方を出す。同じ行が 2 つあれば、数で比べる
    #[test]
    fn a_moved_or_duplicated_element_differs() {
        let a = element("a", [0.0, 0.0, 1.0, 1.0]);
        let moved = element("a", [0.0, 1.0, 1.0, 1.0]);
        let baseline = tree("mono", &[("01-a", std::slice::from_ref(&a))]);
        let now = tree("mono", &[("01-a", std::slice::from_ref(&moved))]);
        assert_eq!(
            compare(&baseline, &now),
            Ok(Comparison::Differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                missing: vec![a.line()],
                extra: vec![moved.line()],
            }]))
        );
        let twice = tree("mono", &[("01-a", &[a.clone(), a.clone()])]);
        assert_eq!(
            compare(&baseline, &twice),
            Ok(Comparison::Differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                missing: Vec::new(),
                extra: vec![a.line()],
            }]))
        );
    }

    #[test]
    fn a_missing_or_extra_shot_differs() {
        let baseline = tree("mono", &[("01-a", &[]), ("02-b", &[])]);
        let now = tree("mono", &[("01-a", &[]), ("03-c", &[])]);
        assert_eq!(
            compare(&baseline, &now),
            Ok(Comparison::Differs(vec![
                Difference::MissingShot("02-b".to_string()),
                Difference::ExtraShot("03-c".to_string()),
            ]))
        );
    }

    /// フォントが違えば、要素が違っても比べない
    #[test]
    fn other_fonts_are_not_compared() {
        let baseline = tree(
            "mono -> A",
            &[("01-a", &[element("a", [0.0, 0.0, 1.0, 1.0])])],
        );
        let now = tree("mono -> B", &[("01-a", &[])]);
        assert_eq!(
            compare(&baseline, &now),
            Ok(Comparison::FontsDiffer {
                baseline: "mono -> A".to_string(),
                now: "mono -> B".to_string(),
            })
        );
    }

    #[test]
    fn a_file_without_the_fonts_line_or_with_a_stray_element_is_an_error() {
        assert!(
            compare("== 01-a\n", &header("mono"))
                .unwrap_err()
                .contains("the baseline")
        );
        let stray = format!("{}a @0,0 1x1\n", header("mono"));
        assert!(
            compare(&header("mono"), &stray)
                .unwrap_err()
                .contains("this run")
        );
    }
}
