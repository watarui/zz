//! シナリオの画面の要素のツリー（element tree）の書き方と、基準との比べ方（純粋関数）。
//!
//! zz の `scene_player` は、手順 `shot` で画像を撮るたびに、そのフレームで上流の試験の仕組みが覚えていた要素
//! （ID の並び・場所・大きさ・役割・ラベル・値・フォーカスなど）を 1 要素 1 行で、出力のフォルダの [`FILE`] に書く。
//! `cargo xtask shot` は、その中身を基準（`scenes/trees/<シナリオ>.tree`。Linux で devShell のフォントで作り、
//! どの OS も同じものと比べる）と [`compare`] で比べる。
//!
//! - 要素の場所と大きさは、描画のドライバー（GPU か CPU か）には左右されないが、フォントには左右される。そのため
//!   ファイルの頭に、そのとき使えたフォントを書く（[`FONTS`] の行）。基準とフォントが違えば、場所と大きさは比べず、
//!   構造の行（[`structure_line`]。場所と大きさを除いた行で、見えていない要素は入れない）だけを比べる
//!   （[`Places::FontsDiffer`]）
//! - macOS は、基準の構造に macOS の違い（[`MAC_DIR`] のファイル。macOS の構造が基準の構造と違う所だけ）を当てた
//!   ものと、構造だけを比べる（[`Side::Mac`]）。macOS の違いは macOS の `--accept` が書き（[`mac_deviations`]）、
//!   Linux の `--accept` が新しい基準に合わなくなった行を消す（[`drop_stale_deviations`]）。Linux だけにある要素
//!   （[`LINUX_ONLY_ELEMENTS`]）は、macOS では基準の構造から除いてから使うので、macOS の違いに出ない
//! - 画像ごとの区切りの行に、ウインドウの大きさを書く（`== 10-typed 1280x800`）
//! - 画像のピクセルは比べない（画像は人と作業エージェントが目で見るために撮る）
//! - 長い値（本文の入力欄の値は本文そのもの）は、長さとハッシュだけを書く（[`LONGEST_SHOWN_VALUE`]）
//! - 上流がエンティティの番号から作る ID（`input-12884901938`）は、番号が走らせるたびに変わるので、画像 1 枚の中で
//!   並べた順に振り直す（`input-#1`。[`PathPart::Numbered`]）
//! - ラベル・説明・案内・値のうち実行するたびに変わるもの（シナリオの HOME のパス・入力の記録の時刻、シナリオが
//!   頼んだときは今日の日付）は、書く前に決まった文字に置き換える（[`Masks`]）。置き換えたあとも今日の日付か
//!   HOME のフォルダの名前が残っていれば、再生器はシナリオを落とす（[`Masks::apply`]）

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::scene::Mask;

/// シナリオの出力のフォルダに書くファイルの名前（基準も同じ書き方）
pub const FILE: &str = "elements.tree";

/// 基準を置くフォルダ（シナリオのフォルダからの相対）
pub const BASELINE_DIR: &str = "trees";

/// macOS の違いを置くフォルダ（[`BASELINE_DIR`] の下。macOS の構造が基準の構造と違う所だけを、シナリオごとの
/// `<シナリオ>.tree` に書く）
pub const MAC_DIR: &str = "mac";

/// macOS の違いのファイルの、基準の構造にあって macOS にない構造の行の頭
pub const DEVIATION_MISSING: &str = "- ";

/// macOS の違いのファイルの、macOS にだけある構造の行の頭
pub const DEVIATION_EXTRA: &str = "+ ";

/// Linux だけにある要素（macOS にはない要素）の ID の並びの頭。macOS で比べるとき（[`compare`] の [`Side::Mac`]）と、
/// macOS の違いを書くとき・消すとき（[`mac_deviations`]・[`drop_stale_deviations`]）は、基準の構造から、この要素と
/// その下の要素の行を除いてから使う。Linux の基準のほとんどの画像にある要素を macOS の違いに書くと、macOS の違いが
/// その行で埋まり、Linux でその行が変わるたびに macOS のシナリオがまとめて落ちるため
///
/// - 見分け方は、シナリオの `allow_overflow` と同じ（`.` でつないだ ID が、構造の行の ID の並びのどこかに続けて
///   出てくれば当たる。上流が頭に付ける `window-backdrop.root` は書かない）
/// - macOS の今の構造からは除かない（macOS にこの要素が出れば、基準にない行として落ちる）
/// - 製品の「Linux だけ」の所と手で合わせる。`title-bar.bar.app-menu` は、タブの並びの左の ≡ ボタン
///   （`src/workspace/tab_bar.rs` の `render_app_menu_button`）
pub const LINUX_ONLY_ELEMENTS: &[&str] = &["title-bar.bar.app-menu"];

/// 基準のファイルの拡張子（`<シナリオ>.tree`）
pub const BASELINE_EXTENSION: &str = "tree";

/// フォントの行の頭（ファイルの 1 行目）
pub const FONTS: &str = "fonts: ";

/// 画像 1 枚ぶんの区切りの行の頭（`== 10-typed 1280x800`。あとは画像のファイル名から `.png` を除いたものと、
/// ウインドウの大きさ）
pub const SHOT: &str = "== ";

/// 値をそのまま書く長さの上限（文字の数）。超える値は、長さとハッシュだけを書く（本文の入力欄の値は本文そのもので、
/// 1 行が長くなりすぎるため。違えばハッシュが変わるので、比べることはできる）
pub const LONGEST_SHOWN_VALUE: usize = 80;

/// シナリオの HOME（一時フォルダ）のパスを置き換えた文字
pub const MASKED_HOME: &str = "<home>";

/// 入力の記録のフォルダの時刻（`2026-12-11T23-03-34Z`）を置き換えた文字
pub const MASKED_TIME: &str = "<time>";

/// 今日の日付を置き換えた文字（シナリオが [`Mask::Today`] を頼んだときだけ）
pub const MASKED_TODAY: &str = "<today>";

/// 入力の記録のフォルダの時刻の形（`2026-12-11T23-03-34Z`。`9` は数字、ほかはその文字）
const TIME_SHAPE: &[u8] = b"9999-99-99T99-99-99Z";

/// 画面の要素 1 つ（上流の試験の仕組みが、最後に描いたフレームで覚えていたもの）
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// 上に並ぶ要素の ID と、その要素の ID（外から内へ）
    pub path: Vec<PathPart>,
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

/// 要素の ID の並びの 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPart {
    /// 走らせるたびに同じ ID（`status-bar`・`table-cell-4294967296`）。そのまま書く
    Fixed(String),
    /// 上流がエンティティの番号から作る ID（`input-12884901938`）。番号は走らせるたびに変わる（エンティティを
    /// 作る順は、裏の仕事の終わる順で前後する）ので書かず、画像 1 枚の中で並べた順に、名前ごとに 1 から振り直す
    /// （`input-#1`）。同じ番号は、同じ画像の中では同じ振り直しの番号になる（入力欄とその中の要素）
    Numbered {
        /// 名前（`input`。番号だけの ID なら空で、`#1` と書く）
        name: String,
        /// 上流の番号（同じ画像の中で同じ要素かを見分けるためだけに使い、書かない）
        number: u64,
    },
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
    /// 1 行（`status-bar.read-only @972,776.5 20x20 role=Button description="…" focused=false`）。番号を振り直す
    /// ID は、番号を書かずに `input-#` と書く（ファイルには [`section`] が振り直した番号で書く）
    #[must_use]
    pub fn line(&self) -> String {
        self.line_with(&self.path_text(&mut |name, _| numbered_id(name, "")))
    }

    /// ID の並びを `.` でつないだもの。番号を振り直す ID は `numbered(名前, 上流の番号)` で書く
    fn path_text(&self, numbered: &mut impl FnMut(&str, u64) -> String) -> String {
        self.path
            .iter()
            .map(|part| match part {
                PathPart::Fixed(id) => id.clone(),
                PathPart::Numbered { name, number } => numbered(name, *number),
            })
            .collect::<Vec<_>>()
            .join(".")
    }

    /// ID の並びの 1 つずつ（番号を振り直す ID は、番号を書かずに `input-#`）
    fn part_texts(&self) -> Vec<String> {
        self.path
            .iter()
            .map(|part| match part {
                PathPart::Fixed(id) => id.clone(),
                PathPart::Numbered { name, .. } => numbered_id(name, ""),
            })
            .collect()
    }

    /// ID の並びを `path` と書いた 1 行
    fn line_with(&self, path: &str) -> String {
        let [left, top, width, height] = self.bounds.map(number);
        let mut line = format!("{path} @{left},{top} {width}x{height}");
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

/// 番号を振り直した ID の書き方（`input-#1`。名前のない番号だけの ID は `#1`）
fn numbered_id(name: &str, index: impl std::fmt::Display) -> String {
    if name.is_empty() {
        format!("#{index}")
    } else {
        format!("{name}-#{index}")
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

/// 要素のツリーを書くときの置き換え（mask）と、置き換えたあとの見張り。実行するたびに変わる値を、要素のラベル・
/// 説明・案内・値の中で決まった文字に置き換える（ID は、エンティティの番号の振り直しのほかは置き換えない）。
///
/// 置き換える順:
/// 1. シナリオの HOME のパス（[`MASKED_HOME`]）。長いものから（正規化したパスは、元のパスを中に含むことがある）
/// 2. 入力の記録のフォルダの時刻（[`MASKED_TIME`]）。日付を含むので、今日の日付より先
/// 3. シナリオが [`Mask::Today`] を頼んだときだけ、今日の日付（[`MASKED_TODAY`]）
///
/// 値が [`LONGEST_SHOWN_VALUE`] を超えるときの長さとハッシュは、置き換えたあとの値で求める（[`section`] は
/// 置き換えたあとの要素を受け取る）。
///
/// 置き換えたあとも、今日の日付（前後 1 日まで、`2026-12-13` と `20261213` の形）か、HOME のフォルダの名前
/// （`zz-shot-app-…`）が残っていれば、[`Masks::apply`] がそれを返す（再生器はシナリオを落とす）。新しく足した表示が
/// 実行するたびに違う行を出し始めたことを、不安定なテストになる前に見つけるため
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Masks {
    /// HOME のパス（長いものから。空のものはない）
    homes: Vec<String>,
    /// 今日の日付を置き換えるときの、置き換える日付の形（シナリオが頼んでいなければ空）
    today: Vec<String>,
    /// 置き換えたあとも残っていれば返す文字列（同じものは 2 度ない）
    watched: Vec<String>,
}

/// 置き換えたあとも残っていた、実行するたびに変わる値
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// 要素の ID の並び（番号を振り直す ID は `input-#`）
    pub path: String,
    /// どの欄か（`label`・`description`・`placeholder`・`value`）
    pub field: &'static str,
    /// 残っていた文字列
    pub found: String,
}

impl Masks {
    /// `homes` は、シナリオの HOME の絶対パスと、それを正規化したパス（macOS の `/private/var/…`）。
    /// `dates` は、今日と前後 1 日の UTC の日付（`2026-12-13` の形）。現地時刻の日付は、UTC との時差が 1 日より
    /// 小さいので、この中に入る。`requested` は、シナリオの `mask`
    #[must_use]
    pub fn new(homes: &[String], dates: &[String], requested: &[Mask]) -> Self {
        let mut homes: Vec<String> = homes
            .iter()
            .filter(|home| !home.is_empty())
            .cloned()
            .collect();
        homes.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        homes.dedup();
        let date_forms: Vec<String> = dates
            .iter()
            .flat_map(|date| [date.clone(), date.replace('-', "")])
            .collect();
        let today = if requested.contains(&Mask::Today) {
            date_forms.clone()
        } else {
            Vec::new()
        };
        let folders = homes
            .iter()
            .filter_map(|home| home.rsplit('/').find(|part| !part.is_empty()))
            .map(str::to_string);
        let mut watched: Vec<String> = Vec::new();
        for text in date_forms.into_iter().chain(folders) {
            if !watched.contains(&text) {
                watched.push(text);
            }
        }
        Self {
            homes,
            today,
            watched,
        }
    }

    /// 文字列 1 つを置き換える
    fn mask(&self, text: &str) -> String {
        let mut text = text.to_string();
        for home in &self.homes {
            text = text.replace(home.as_str(), MASKED_HOME);
        }
        text = mask_times(&text);
        for date in &self.today {
            text = text.replace(date.as_str(), MASKED_TODAY);
        }
        text
    }

    /// 要素のラベル・説明・案内・値を置き換える。置き換えたあとも見張りの文字列が残っていれば、それを返す
    /// （要素の並び、欄の並びの順）
    pub fn apply(&self, elements: &mut [Element]) -> Vec<Leftover> {
        let mut left = Vec::new();
        for element in elements {
            let path = element.part_texts().join(".");
            for (field, text) in [
                ("label", &mut element.label),
                ("description", &mut element.description),
                ("placeholder", &mut element.placeholder),
                ("value", &mut element.value),
            ] {
                let Some(text) = text else {
                    continue;
                };
                *text = self.mask(text);
                left.extend(
                    self.watched
                        .iter()
                        .filter(|watched| text.contains(watched.as_str()))
                        .map(|watched| Leftover {
                            path: path.clone(),
                            field,
                            found: watched.clone(),
                        }),
                );
            }
        }
        left
    }
}

impl Leftover {
    /// 人が読む形（`status-bar.message value has "2026-12-13"`）
    #[must_use]
    pub fn describe(&self) -> String {
        format!("{} {} has {:?}", self.path, self.field, self.found)
    }
}

/// 並びの確かめで、はみ出し・重なりとみなす長さ（論理ピクセル）。これより多く出た・重なったら合わない
/// （場所は小数第 2 位まで書くので、丸めの分を許す）
pub const LAYOUT_SLACK: f32 = 0.5;

/// はみ出しの決まりで除く、スクロールする一覧の中の要素の見分け方: ID の並びに、名前がこれで終わる ID がある
/// （上流が一覧のスクロールに付ける ID。`gpui_base::ScrollBounce::new("table-scroll-bounce", …)` など）
const SCROLLED_SUFFIX: &str = "-scroll-bounce";

/// はみ出しの決まりで除く、表の列見出しの見分け方: ID の並びに、名前がこれで始まる ID がある（列見出しは表の
/// 横のスクロールで窓の外へ出る）
const TABLE_HEAD_PREFIX: &str = "table-head";

/// 並びの確かめ（基準を持たない決まり）で合わなかったこと 1 つ
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutProblem {
    /// 見えている要素が、窓の外へ [`LAYOUT_SLACK`] より多く出た
    Overflow {
        /// 要素の ID の並び（番号を振り直す ID は `input-#`）
        path: String,
        /// いちばん多く出た向きの、出た長さ
        by: f32,
    },
    /// 同じ親の下の、見えていて役割のある 2 つの要素が、縦横とも [`LAYOUT_SLACK`] より多く重なった
    Overlap {
        /// 1 つ目の要素の ID の並び
        first: String,
        /// 2 つ目の要素の ID の並び
        second: String,
        /// 重なった幅と高さ
        size: [f32; 2],
    },
}

impl LayoutProblem {
    /// 人が読む形（`status-bar.status-right overflows the window by 126 px`）
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Overflow { path, by } => {
                format!("{path} overflows the window by {} px", number(*by))
            }
            Self::Overlap {
                first,
                second,
                size: [width, height],
            } => format!(
                "{first} and {second} overlap by {}x{} px",
                number(*width),
                number(*height)
            ),
        }
    }
}

/// 並びの確かめ: 大きさ `window`（論理ピクセル。幅・高さ）の窓の要素 `elements` が、窓からはみ出していないことと、
/// 同じ親の下の役割のある要素どうしが重なっていないこと。`allow_overflow` はシナリオの `allow_overflow`（はみ出して
/// よい要素の ID の並びの頭。`.` でつないだ ID が、要素の ID の並びのどこかに続けて出てくれば、その要素は除く）。
/// 合わなかったことを、要素の並びの順に返す
///
/// - はみ出しは、見えている要素だけを見る。スクロールする一覧の中の要素（ID の並びに、名前が `-scroll-bounce` で
///   終わる ID か `table-head` で始まる ID があるもの）と、大きさ 0 の要素は除く（一覧の行は窓の端で切れるのがふつう）
/// - 重なりは、見えていて役割のある要素どうしで、親（ID の並びの最後を除いたもの）が同じものだけを見る。役割の
///   ない箱（キーガイド・メニュー・表）は、本文の上に重ねて出すのがふつうなので見ない
#[must_use]
pub fn layout_problems(
    window: [f32; 2],
    elements: &[Element],
    allow_overflow: &[String],
) -> Vec<LayoutProblem> {
    let mut problems = Vec::new();
    for element in elements.iter().filter(|element| element.visible) {
        let parts = element.part_texts();
        let [left, top, width, height] = element.bounds;
        let scrolled = element.path.iter().any(|part| {
            let name = match part {
                PathPart::Fixed(id) => id,
                PathPart::Numbered { name, .. } => name,
            };
            name.ends_with(SCROLLED_SUFFIX) || name.starts_with(TABLE_HEAD_PREFIX)
        });
        let excused = allow_overflow
            .iter()
            .any(|head| is_within(&as_strs(&parts), head));
        if scrolled || excused || width <= 0.0 || height <= 0.0 {
            continue;
        }
        let by = [
            -left,
            -top,
            left + width - window[0],
            top + height - window[1],
        ]
        .into_iter()
        .fold(0.0_f32, f32::max);
        if by > LAYOUT_SLACK {
            problems.push(LayoutProblem::Overflow {
                path: parts.join("."),
                by,
            });
        }
    }
    let roled: Vec<&Element> = elements
        .iter()
        .filter(|element| element.visible && element.role.is_some())
        .collect();
    for (index, first) in roled.iter().enumerate() {
        for second in roled.iter().skip(index + 1) {
            if first.path.split_last().map(|(_, parent)| parent)
                != second.path.split_last().map(|(_, parent)| parent)
            {
                continue;
            }
            let overlap = |start_a: f32, length_a: f32, start_b: f32, length_b: f32| {
                (start_a + length_a).min(start_b + length_b) - start_a.max(start_b)
            };
            let [a_left, a_top, a_width, a_height] = first.bounds;
            let [b_left, b_top, b_width, b_height] = second.bounds;
            let size = [
                overlap(a_left, a_width, b_left, b_width),
                overlap(a_top, a_height, b_top, b_height),
            ];
            if size.iter().all(|length| *length > LAYOUT_SLACK) {
                problems.push(LayoutProblem::Overlap {
                    first: first.part_texts().join("."),
                    second: second.part_texts().join("."),
                    size,
                });
            }
        }
    }
    problems
}

/// ID の並び `parts` の要素が、`head`（`.` でつないだ ID の並びの頭）の要素か、その下の要素か。`head` の ID が
/// `parts` のどこかに続けて出てくれば当たる（シナリオの `allow_overflow` と [`LINUX_ONLY_ELEMENTS`] の見分け方）
fn is_within(parts: &[&str], head: &str) -> bool {
    let head: Vec<&str> = head.split('.').collect();
    parts.windows(head.len()).any(|run| run == head.as_slice())
}

/// 構造の行 `line` の要素が、Linux だけにある要素（[`LINUX_ONLY_ELEMENTS`]）か、その下の要素なら、表のその頭
#[must_use]
pub fn linux_only_head(line: &str) -> Option<&'static str> {
    let path = line.split_once(' ').map_or(line, |(path, _)| path);
    let parts: Vec<&str> = path.split('.').collect();
    LINUX_ONLY_ELEMENTS
        .iter()
        .copied()
        .find(|head| is_within(&parts, head))
}

/// 入力の記録のフォルダの時刻（[`TIME_SHAPE`] の形）を、[`MASKED_TIME`] に置き換える
fn mask_times(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut masked = String::with_capacity(text.len());
    // 写し終えた所と、見ている所（どちらも文字の境目: 時刻の形はどれも ASCII の文字なので、合った所の頭と終わりは
    // 文字の境目）
    let mut copied = 0;
    let mut at = 0;
    while let Some(window) = bytes.get(at..at + TIME_SHAPE.len()) {
        if is_time(window) {
            masked.push_str(text.get(copied..at).unwrap_or_default());
            masked.push_str(MASKED_TIME);
            at += TIME_SHAPE.len();
            copied = at;
        } else {
            at += 1;
        }
    }
    masked.push_str(text.get(copied..).unwrap_or_default());
    masked
}

/// `bytes` が時刻の形（[`TIME_SHAPE`]）か
fn is_time(bytes: &[u8]) -> bool {
    bytes.len() == TIME_SHAPE.len()
        && bytes.iter().zip(TIME_SHAPE).all(|(byte, shape)| {
            if *shape == b'9' {
                byte.is_ascii_digit()
            } else {
                byte == shape
            }
        })
}

/// ファイルの頭（フォントの行）
#[must_use]
pub fn header(fonts: &str) -> String {
    format!("{FONTS}{fonts}\n")
}

/// 画像 1 枚ぶん（区切りの行と、要素の行）。区切りの行は、画像の名前とウインドウの大きさ `size`（論理ピクセル。
/// 幅・高さ）。要素は上から、同じ高さなら左から、同じ場所なら番号を振り直す前の行（[`Element::line`]）の順に並べる
/// （上流が覚えている順は、描いた順や内部の番号で変わりうるため）。番号を振り直す ID には、この並びで初めて出てきた
/// 順に、名前ごとに 1 から番号を振る
#[must_use]
pub fn section(shot: &str, size: [f32; 2], elements: &[Element]) -> String {
    let mut ordered: Vec<(&Element, String)> = elements
        .iter()
        .map(|element| (element, element.line()))
        .collect();
    ordered.sort_by(|(a, a_line), (b, b_line)| {
        a.bounds[1]
            .total_cmp(&b.bounds[1])
            .then(a.bounds[0].total_cmp(&b.bounds[0]))
            .then_with(|| a_line.cmp(b_line))
    });
    // （名前、上流の番号）→ 振り直した番号と、名前ごとに振った数
    let mut given: BTreeMap<(String, u64), usize> = BTreeMap::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut renumber = |name: &str, number: u64| {
        let index = *given.entry((name.to_string(), number)).or_insert_with(|| {
            let count = counts.entry(name.to_string()).or_insert(0);
            *count += 1;
            *count
        });
        numbered_id(name, index)
    };
    let [width, height] = size.map(number);
    let mut text = format!("{SHOT}{shot} {width}x{height}\n");
    for (element, _) in ordered {
        text.push_str(&element.line_with(&element.path_text(&mut renumber)));
        text.push('\n');
    }
    text
}

/// 要素の行を、（場所と大きさを除いた行、場所と大きさ `0,773 82x27`）に分ける。行の形でなければ `None`
fn split_place(line: &str) -> Option<(String, &str)> {
    let (path, after) = line.split_once(" @")?;
    let mut parts = after.splitn(3, ' ');
    let origin = parts.next()?;
    let size = parts.next()?;
    let place = after.get(..origin.len() + 1 + size.len())?;
    Some(match parts.next() {
        Some(rest) => (format!("{path} {rest}"), place),
        None => (path.to_string(), place),
    })
}

/// 要素の行から作る構造の行（場所と大きさを除いたもの）。見えていない要素（` hidden` の行）は構造に入れないので
/// `None`。構造はフォントで変わらないので、どの OS の要素のツリーからも同じ処理で作り、比べられる
#[must_use]
pub fn structure_line(line: &str) -> Option<String> {
    let (structure, _) = split_place(line)?;
    let rest = structure.split_once(' ').map_or("", |(_, rest)| rest);
    (rest != "hidden" && !rest.starts_with("hidden ")).then_some(structure)
}

/// 読んだファイル
#[derive(Debug, PartialEq, Eq)]
struct Tree<'a> {
    /// フォントの行の中身
    fonts: &'a str,
    /// 画像ごとの区切りと要素の行。書いた順
    shots: Vec<Shot<'a>>,
}

/// 読んだファイルの、画像 1 枚ぶん
#[derive(Debug, PartialEq, Eq)]
struct Shot<'a> {
    /// 画像の名前（`10-typed`）
    name: &'a str,
    /// ウインドウの大きさ（`1280x800`）
    size: &'a str,
    /// 要素の行
    elements: Vec<&'a str>,
}

/// ファイルを読む
fn read(text: &str) -> Result<Tree<'_>, String> {
    let mut lines = text.lines();
    let fonts = lines
        .next()
        .and_then(|line| line.strip_prefix(FONTS))
        .ok_or_else(|| format!("the first line is not `{FONTS}…`"))?;
    let mut shots: Vec<Shot> = Vec::new();
    for line in lines {
        if let Some(shot) = line.strip_prefix(SHOT) {
            let (name, size) = shot
                .rsplit_once(' ')
                .filter(|(name, size)| !name.is_empty() && size.contains('x'))
                .ok_or_else(|| {
                    format!("no window size in `{line}` (`{SHOT}<shot> <width>x<height>`)")
                })?;
            shots.push(Shot {
                name,
                size,
                elements: Vec::new(),
            });
        } else if let Some(shot) = shots.last_mut() {
            if split_place(line).is_none() {
                return Err(format!("not an element line: {line}"));
            }
            shot.elements.push(line);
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
        .map(|shot| shot.name)
        .collect())
}

/// 基準と比べた結果
#[derive(Debug, PartialEq, Eq)]
pub struct Comparison {
    /// 場所と大きさを比べたか
    pub places: Places,
    /// 基準と違う所（同じなら空）
    pub differences: Vec<Difference>,
    /// 当てられなかった macOS の違いの行（合わなくなった macOS の違い。`<画像> - <行>` の形）
    pub stale: Vec<String>,
}

/// 場所と大きさを比べたか
#[derive(Debug, PartialEq, Eq)]
pub enum Places {
    /// 比べた（基準とフォントが同じ）
    Compared,
    /// 基準とフォントが違うので、比べなかった（構造だけを比べた。要素の場所と大きさはフォントで変わる）
    FontsDiffer {
        /// 基準のフォントの行の中身
        baseline: String,
        /// 今のフォントの行の中身
        now: String,
    },
    /// macOS なので、比べなかった（構造だけを、macOS の違いを当てた基準の構造と比べた。macOS ではフォントを
    /// 固定できない）
    Mac,
}

/// 基準と違う所 1 つ
#[derive(Debug, PartialEq, Eq)]
pub enum Difference {
    /// 基準にある画像が、今はない
    MissingShot(String),
    /// 今ある画像が、基準にない
    ExtraShot(String),
    /// 同じ画像で、ウインドウの大きさが違う
    WindowSize {
        /// 画像の名前
        shot: String,
        /// 基準の大きさ
        baseline: String,
        /// 今の大きさ
        now: String,
    },
    /// 同じ画像で、要素が違う
    Elements {
        /// 画像の名前
        shot: String,
        /// 場所と大きさを除けば同じで、場所か大きさだけが違う要素（場所と大きさを比べたときだけ）
        moved: Vec<Moved>,
        /// 基準にあって、今はない行（場所と大きさを比べないときは、構造の行）
        missing: Vec<String>,
        /// 今あって、基準にない行（場所と大きさを比べないときは、構造の行）
        extra: Vec<String>,
    },
}

/// 場所か大きさだけが違う要素
#[derive(Debug, PartialEq, Eq)]
pub struct Moved {
    /// 場所と大きさを除いた行
    pub line: String,
    /// 基準の場所と大きさ（`0,773 82x27`）
    pub baseline: String,
    /// 今の場所と大きさ
    pub now: String,
}

/// どの OS の要素のツリーとして比べるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side<'a> {
    /// Linux。基準とフォントが同じなら場所と大きさまで、違えば構造だけを比べる
    Linux,
    /// macOS。構造だけを、基準の構造から Linux だけにある要素（[`LINUX_ONLY_ELEMENTS`]）を除き、macOS の違い
    /// （[`MAC_DIR`] のファイルの中身。なければ `None`）を当てたものと比べる
    Mac(Option<&'a str>),
}

/// 基準のファイルの中身と、今のファイルの中身を、OS `side` の要素のツリーとして比べる。画像は名前で対にし、要素の
/// 行は並びによらず比べる（並びは場所で決まるので、場所が同じなら行も同じ）。Linux で基準とフォントが同じなら、
/// 場所と大きさまで比べ、場所と大きさを除けば同じ行は [`Moved`] にまとめる。それ以外は、構造の行
/// （[`structure_line`]）だけを比べる。macOS では、基準の構造から Linux だけにある要素（[`LINUX_ONLY_ELEMENTS`]）
/// を除き、macOS の違いを当ててから比べ、当てられなかった違いの行は [`Comparison::stale`] に入れる（合否は、当て
/// られた行だけで比べた結果で決める）
///
/// # Errors
///
/// どれかがファイルの形でないときは、どれのどこがおかしいかを書いた文
pub fn compare(baseline: &str, now: &str, side: Side<'_>) -> Result<Comparison, String> {
    let baseline = read(baseline).map_err(|error| format!("the baseline: {error}"))?;
    let now = read(now).map_err(|error| format!("this run: {error}"))?;
    let deviations = match side {
        Side::Mac(Some(text)) => {
            read_deviations(text).map_err(|error| format!("the macOS deviations: {error}"))?
        }
        Side::Linux | Side::Mac(None) => Vec::new(),
    };
    let places = match side {
        Side::Mac(_) => Places::Mac,
        Side::Linux if baseline.fonts == now.fonts => Places::Compared,
        Side::Linux => Places::FontsDiffer {
            baseline: baseline.fonts.to_string(),
            now: now.fonts.to_string(),
        },
    };
    let mut differences = Vec::new();
    let mut stale = stale_shots(&baseline, &deviations);
    for expected in &baseline.shots {
        let Some(found) = now.shots.iter().find(|shot| shot.name == expected.name) else {
            differences.push(Difference::MissingShot(expected.name.to_string()));
            continue;
        };
        if expected.size != found.size {
            differences.push(Difference::WindowSize {
                shot: expected.name.to_string(),
                baseline: expected.size.to_string(),
                now: found.size.to_string(),
            });
        }
        let (moved, missing, extra) = if places == Places::Compared {
            let (missing, extra) = line_differences(&expected.elements, &found.elements);
            pair_moved(missing, extra)
        } else {
            let deviation = deviations.iter().find(|shot| shot.name == expected.name);
            let structure = match side {
                Side::Mac(_) => mac_structure_of(&expected.elements),
                Side::Linux => structure_of(&expected.elements),
            };
            let (structure, left) = deviated(&structure, deviation);
            stale.extend(left);
            let found = structure_of(&found.elements);
            let (missing, extra) = line_differences(&as_strs(&structure), &as_strs(&found));
            (Vec::new(), missing, extra)
        };
        if !moved.is_empty() || !missing.is_empty() || !extra.is_empty() {
            differences.push(Difference::Elements {
                shot: expected.name.to_string(),
                moved,
                missing,
                extra,
            });
        }
    }
    for found in &now.shots {
        if !baseline.shots.iter().any(|shot| shot.name == found.name) {
            differences.push(Difference::ExtraShot(found.name.to_string()));
        }
    }
    Ok(Comparison {
        places,
        differences,
        stale,
    })
}

/// 要素の行の並びの、構造の行（見えていない要素は除く）
fn structure_of(lines: &[&str]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| structure_line(line))
        .collect()
}

/// 基準の要素の行の並びの、macOS で使う構造の行（[`structure_of`] から、Linux だけにある要素とその下の要素の行を
/// 除いたもの。[`LINUX_ONLY_ELEMENTS`]）
fn mac_structure_of(lines: &[&str]) -> Vec<String> {
    structure_of(lines)
        .into_iter()
        .filter(|line| linux_only_head(line).is_none())
        .collect()
}

fn as_strs(lines: &[String]) -> Vec<&str> {
    lines.iter().map(String::as_str).collect()
}

/// 画像 1 枚ぶんの macOS の違い（[`MAC_DIR`] のファイルの、区切りの行のあとの `- `・`+ ` の行）
#[derive(Debug, PartialEq, Eq)]
struct ShotDeviation<'a> {
    /// 画像の名前
    name: &'a str,
    /// 基準の構造にあって、macOS にない構造の行（`- `）
    missing: Vec<&'a str>,
    /// macOS にだけある構造の行（`+ `）
    extra: Vec<&'a str>,
}

/// macOS の違いのファイルを読む（区切りの行は `== <画像の名前>`。ウインドウの大きさは書かない）
fn read_deviations(text: &str) -> Result<Vec<ShotDeviation<'_>>, String> {
    let mut shots: Vec<ShotDeviation> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(SHOT) {
            if name.is_empty() || name.contains(' ') {
                return Err(format!("not a shot line: {line}"));
            }
            shots.push(ShotDeviation {
                name,
                missing: Vec::new(),
                extra: Vec::new(),
            });
            continue;
        }
        let Some(shot) = shots.last_mut() else {
            return Err(format!("a line before the first `{SHOT}…` line: {line}"));
        };
        match (
            line.strip_prefix(DEVIATION_MISSING),
            line.strip_prefix(DEVIATION_EXTRA),
        ) {
            (Some(missing), _) if !missing.is_empty() => shot.missing.push(missing),
            (_, Some(extra)) if !extra.is_empty() => shot.extra.push(extra),
            _ => {
                return Err(format!(
                    "not `{DEVIATION_MISSING}<structure line>` or `{DEVIATION_EXTRA}<structure line>`: {line}"
                ));
            }
        }
    }
    Ok(shots)
}

/// macOS の違いのファイルの中身（違いのない画像は書かない。どの画像にも違いがなければ `None`: ファイルを置かない）
fn write_deviations(shots: &[ShotDeviation<'_>]) -> Option<String> {
    let mut text = String::new();
    for shot in shots {
        if shot.missing.is_empty() && shot.extra.is_empty() {
            continue;
        }
        let _ = writeln!(text, "{SHOT}{}", shot.name);
        for line in &shot.missing {
            let _ = writeln!(text, "{DEVIATION_MISSING}{line}");
        }
        for line in &shot.extra {
            let _ = writeln!(text, "{DEVIATION_EXTRA}{line}");
        }
    }
    (!text.is_empty()).then_some(text)
}

/// 基準の構造 `structure` に macOS の違い `deviation` を当てる:（当てたあとの構造、当てられなかった行）。
/// `- ` の行は、基準の構造に残っていれば 1 つ除き、なければ当てない。`+ ` の行は、基準の構造（当てる前）になければ
/// 足し、あれば当てない（基準が変わって、macOS の違いが古くなった）。当てられなかった行は、`<画像> - <行>` の形
fn deviated(
    structure: &[String],
    deviation: Option<&ShotDeviation<'_>>,
) -> (Vec<String>, Vec<String>) {
    let mut result = structure.to_vec();
    let mut stale = Vec::new();
    let Some(deviation) = deviation else {
        return (result, stale);
    };
    for line in &deviation.missing {
        match result.iter().position(|kept| kept == line) {
            Some(index) => {
                result.remove(index);
            }
            None => stale.push(format!("{} {DEVIATION_MISSING}{line}", deviation.name)),
        }
    }
    for line in &deviation.extra {
        if structure.iter().any(|kept| kept == line) {
            stale.push(format!("{} {DEVIATION_EXTRA}{line}", deviation.name));
        } else {
            result.push((*line).to_string());
        }
    }
    (result, stale)
}

/// 基準にない画像の macOS の違いの行（どれも当てられない。`<画像> - <行>` の形）
fn stale_shots(baseline: &Tree<'_>, deviations: &[ShotDeviation<'_>]) -> Vec<String> {
    deviations
        .iter()
        .filter(|deviation| {
            !baseline
                .shots
                .iter()
                .any(|shot| shot.name == deviation.name)
        })
        .flat_map(|deviation| {
            let missing = deviation
                .missing
                .iter()
                .map(|line| format!("{} {DEVIATION_MISSING}{line}", deviation.name));
            let extra = deviation
                .extra
                .iter()
                .map(|line| format!("{} {DEVIATION_EXTRA}{line}", deviation.name));
            missing.chain(extra).collect::<Vec<_>>()
        })
        .collect()
}

/// macOS の今の要素のツリー `now` の構造が、基準 `baseline` の構造（Linux だけにある要素を除いたもの。
/// [`LINUX_ONLY_ELEMENTS`]）と違う所を、macOS の違いのファイルの中身にする（macOS の `--accept`）:（中身。違いが
/// なければ `None`: ファイルを置かない、違いの行の数）
///
/// # Errors
///
/// どちらかがファイルの形でないとき。画像の名前かウインドウの大きさが基準と違うとき（macOS の違いは要素の行だけを
/// 持つ）。macOS の違いで書き表せない違いがあるとき（基準に 1 つある構造の行が、macOS に 2 つある）
pub fn mac_deviations(baseline: &str, now: &str) -> Result<(Option<String>, usize), String> {
    /// 画像 1 枚ぶんの、基準の構造と、基準の構造にだけある行と、macOS にだけある行
    struct Lines {
        structure: Vec<String>,
        missing: Vec<String>,
        extra: Vec<String>,
    }
    let baseline = read(baseline).map_err(|error| format!("the baseline: {error}"))?;
    let now = read(now).map_err(|error| format!("this run: {error}"))?;
    let names = |tree: &Tree<'_>| -> Vec<String> {
        tree.shots
            .iter()
            .map(|shot| format!("{} {}", shot.name, shot.size))
            .collect()
    };
    if names(&baseline) != names(&now) {
        return Err(format!(
            "the shots or the window sizes differ from the baseline's ({} in the baseline, {} this time); \
             the macOS deviations hold only element lines",
            names(&baseline).join(", "),
            names(&now).join(", ")
        ));
    }
    let lines: Vec<Lines> = baseline
        .shots
        .iter()
        .zip(&now.shots)
        .map(|(expected, found)| {
            let structure = mac_structure_of(&expected.elements);
            let (missing, extra) = line_differences(
                &as_strs(&structure),
                &as_strs(&structure_of(&found.elements)),
            );
            Lines {
                structure,
                missing,
                extra,
            }
        })
        .collect();
    let mut count = 0;
    let mut shots = Vec::new();
    for (expected, lines) in baseline.shots.iter().zip(&lines) {
        let shot = ShotDeviation {
            name: expected.name,
            missing: as_strs(&lines.missing),
            extra: as_strs(&lines.extra),
        };
        let (_, left) = deviated(&lines.structure, Some(&shot));
        if !left.is_empty() {
            return Err(format!(
                "macOS has a structure line more times than the baseline, which the macOS deviations \
                 cannot hold: {}",
                left.join(", ")
            ));
        }
        count += shot.missing.len() + shot.extra.len();
        shots.push(shot);
    }
    Ok((write_deviations(&shots), count))
}

/// 新しい基準 `baseline` の構造（Linux だけにある要素を除いたもの。[`LINUX_ONLY_ELEMENTS`]）に当てられなくなった
/// macOS の違いの行を `deviations` から除く（Linux の `--accept`）:（除いたあとのファイルの中身。行が残らなければ
/// `None`、除いた行）
///
/// # Errors
///
/// どちらかがファイルの形でないときは、どちらのどこがおかしいかを書いた文
pub fn drop_stale_deviations(
    baseline: &str,
    deviations: &str,
) -> Result<(Option<String>, Vec<String>), String> {
    let baseline = read(baseline).map_err(|error| format!("the baseline: {error}"))?;
    let shots =
        read_deviations(deviations).map_err(|error| format!("the macOS deviations: {error}"))?;
    let mut stale = stale_shots(&baseline, &shots);
    let mut kept = Vec::new();
    for expected in &baseline.shots {
        let Some(deviation) = shots.iter().find(|shot| shot.name == expected.name) else {
            continue;
        };
        let structure = mac_structure_of(&expected.elements);
        let (_, left) = deviated(&structure, Some(deviation));
        let applies =
            |sign: &str, line: &str| !left.contains(&format!("{} {sign}{line}", deviation.name));
        kept.push(ShotDeviation {
            name: deviation.name,
            missing: deviation
                .missing
                .iter()
                .copied()
                .filter(|line| applies(DEVIATION_MISSING, line))
                .collect(),
            extra: deviation
                .extra
                .iter()
                .copied()
                .filter(|line| applies(DEVIATION_EXTRA, line))
                .collect(),
        });
        stale.extend(left);
    }
    Ok((write_deviations(&kept), stale))
}

/// macOS の違い `deviations` のうち、基準 `baseline` に当てられない行（`<画像> - <行>` の形。基準のファイルと macOS
/// の違いのファイルが合っていることを、シナリオを実行せずに確かめる）
///
/// # Errors
///
/// どちらかがファイルの形でないときは、どちらのどこがおかしいかを書いた文
pub fn stale_deviations(baseline: &str, deviations: &str) -> Result<Vec<String>, String> {
    drop_stale_deviations(baseline, deviations).map(|(_, stale)| stale)
}

/// 基準にだけある行 `missing` と今だけある行 `extra` のうち、場所と大きさを除けば同じものを、出てきた順に対にして
/// [`Moved`] にする:（対になったもの、残りの基準にだけある行、残りの今だけある行）
fn pair_moved(missing: Vec<String>, extra: Vec<String>) -> (Vec<Moved>, Vec<String>, Vec<String>) {
    let mut extra: Vec<Option<String>> = extra.into_iter().map(Some).collect();
    let mut moved = Vec::new();
    let mut left = Vec::new();
    for line in missing {
        let Some((key, place)) = split_place(&line) else {
            left.push(line);
            continue;
        };
        let found = extra
            .iter_mut()
            .find(|candidate| {
                candidate
                    .as_deref()
                    .and_then(split_place)
                    .is_some_and(|(found, _)| found == key)
            })
            .and_then(Option::take);
        match found {
            Some(found) => {
                let now =
                    split_place(&found).map_or_else(String::new, |(_, place)| place.to_string());
                moved.push(Moved {
                    line: key,
                    baseline: place.to_string(),
                    now,
                });
            }
            None => left.push(line),
        }
    }
    (moved, left, extra.into_iter().flatten().collect())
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
    /// 基準と違う所がないか
    #[must_use]
    pub fn is_same(&self) -> bool {
        self.differences.is_empty()
    }

    /// 人が読む形（`~ ` は場所か大きさだけが違う要素、`- ` は基準にあって今はない行、`+ ` は今あって基準にない行）。
    /// 場所と大きさを比べなかったときは、頭にそのことと 2 つのフォントの行を書く。同じで、場所と大きさも比べたなら空
    #[must_use]
    pub fn report(&self) -> String {
        let mut text = String::new();
        if let Places::FontsDiffer { baseline, now } = &self.places {
            let _ = writeln!(
                text,
                "the fonts differ from the baseline's, so only the structure is compared (not the places and sizes)"
            );
            let _ = writeln!(text, "- {FONTS}{baseline}");
            let _ = writeln!(text, "+ {FONTS}{now}");
        }
        if !self.stale.is_empty() {
            let _ = writeln!(
                text,
                "{} macOS deviation line(s) no longer fit the baseline, so they are not applied",
                self.stale.len()
            );
            for line in &self.stale {
                let _ = writeln!(text, "? {line}");
            }
        }
        for difference in &self.differences {
            match difference {
                Difference::MissingShot(shot) => {
                    let _ = writeln!(text, "{shot}: in the baseline, but not taken this time");
                }
                Difference::ExtraShot(shot) => {
                    let _ = writeln!(text, "{shot}: taken this time, but not in the baseline");
                }
                Difference::WindowSize {
                    shot,
                    baseline,
                    now,
                } => {
                    let _ = writeln!(
                        text,
                        "{shot}: the window is {now} this time, but {baseline} in the baseline"
                    );
                }
                Difference::Elements {
                    shot,
                    moved,
                    missing,
                    extra,
                } => {
                    let _ = writeln!(
                        text,
                        "{shot}: {} element(s) moved or resized, {} line(s) only in the baseline, \
                         {} line(s) only this time",
                        moved.len(),
                        missing.len(),
                        extra.len()
                    );
                    for moved in moved {
                        let _ = writeln!(
                            text,
                            "~ {} @{} -> @{}",
                            moved.line, moved.baseline, moved.now
                        );
                    }
                    for line in missing {
                        let _ = writeln!(text, "- {line}");
                    }
                    for line in extra {
                        let _ = writeln!(text, "+ {line}");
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
            path: path
                .split('.')
                .map(|part| PathPart::Fixed(part.to_string()))
                .collect(),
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

    /// 区切りの行は画像の名前とウインドウの大きさ。要素は上から、同じ高さなら左から並べる（渡した順によらない）
    #[test]
    fn a_section_lists_the_elements_from_the_top_left() {
        let elements = [
            element("c", [5.0, 10.0, 1.0, 1.0]),
            element("b", [0.0, 10.0, 1.0, 1.0]),
            element("a", [9.0, 0.0, 1.0, 1.0]),
        ];
        assert_eq!(
            section("10-typed", [1280.0, 800.5], &elements),
            "== 10-typed 1280x800.5\na @9,0 1x1\nb @0,10 1x1\nc @5,10 1x1\n"
        );
    }

    /// `root.<name>-<number>` と、その下の `<child>`
    fn numbered(name: &str, number: u64, child: Option<&str>, bounds: [f32; 4]) -> Element {
        let mut element = element("root", bounds);
        element.path.push(PathPart::Numbered {
            name: name.to_string(),
            number,
        });
        if let Some(child) = child {
            element.path.push(PathPart::Fixed(child.to_string()));
        }
        element
    }

    /// エンティティの番号から作る ID は、上流の番号によらず、並べた順に名前ごとに 1 から振り直す。同じ番号の
    /// 要素（入力欄とその中）は同じ番号になる
    #[test]
    fn entity_numbers_are_given_again_in_the_order_of_the_section() {
        let shown = |first: u64, second: u64| {
            section(
                "01-a",
                [10.0, 70.0],
                &[
                    numbered("input", second, Some("input-state"), [0.0, 50.0, 9.0, 1.0]),
                    numbered("input", first, None, [0.0, 10.0, 9.0, 1.0]),
                    numbered("input", second, None, [0.0, 50.0, 9.0, 1.0]),
                    numbered("nav-stack", second, None, [0.0, 60.0, 9.0, 1.0]),
                    numbered("input", first, Some("input-state"), [0.0, 10.0, 9.0, 1.0]),
                ],
            )
        };
        let expected = "== 01-a 10x70\n\
                        root.input-#1 @0,10 9x1\n\
                        root.input-#1.input-state @0,10 9x1\n\
                        root.input-#2 @0,50 9x1\n\
                        root.input-#2.input-state @0,50 9x1\n\
                        root.nav-stack-#1 @0,60 9x1\n";
        assert_eq!(shown(12_884_901_938, 107_374_182_405), expected);
        // 走らせるたびに番号が変わっても（大小が入れ替わっても）同じ
        assert_eq!(shown(38_654_705_673, 12_884_901_937), expected);
        assert_eq!(
            numbered("input", 7, None, [0.0; 4]).line(),
            "root.input-# @0,0 0x0"
        );
    }

    const HOME: &str = "/tmp/nix-shell.ab12/zz-shot-app-901-3";

    /// HOME と、それを正規化したパス（元のパスを中に含む）と、今日と前後 1 日
    fn masks(requested: &[Mask]) -> Masks {
        Masks::new(
            &[HOME.to_string(), format!("/private{HOME}")],
            &["2026-12-12", "2026-12-13", "2026-12-14"].map(String::from),
            requested,
        )
    }

    /// ラベル・説明・案内・値を持つ要素
    fn with_texts(path: &str, text: &str) -> Element {
        let mut element = element(path, [0.0, 0.0, 1.0, 1.0]);
        element.label = Some(text.to_string());
        element.description = Some(text.to_string());
        element.placeholder = Some(text.to_string());
        element.value = Some(text.to_string());
        element
    }

    /// HOME のパスは、正規化したもの（元のパスを中に含む）も `<home>` になる。ID は置き換えない
    #[test]
    fn home_paths_are_masked_longest_first() {
        let mut elements = [with_texts(
            "zz-shot-app-901-3",
            &format!("Saved {HOME}/work/a.txt and /private{HOME}/b.txt"),
        )];
        assert_eq!(masks(&[]).apply(&mut elements), []);
        assert_eq!(
            elements[0].line(),
            "zz-shot-app-901-3 @0,0 1x1 label=\"Saved <home>/work/a.txt and <home>/b.txt\" \
             description=\"Saved <home>/work/a.txt and <home>/b.txt\" \
             placeholder=\"Saved <home>/work/a.txt and <home>/b.txt\" \
             value=\"Saved <home>/work/a.txt and <home>/b.txt\""
        );
    }

    /// 入力の記録のフォルダの時刻は、どの日付でも `<time>` になる。形の違うもの（秒がない・`Z` がない）はそのまま
    #[test]
    fn recording_times_are_masked() {
        let mut elements = [with_texts(
            "a",
            "Recorded: 2001-02-03T04-05-06Z, 1999-12-31T23-59-59Zx, 2001-02-03T04-05 2001-02-03T04-05-06",
        )];
        assert_eq!(masks(&[]).apply(&mut elements), []);
        assert_eq!(
            elements[0].label.as_deref(),
            Some("Recorded: <time>, <time>x, 2001-02-03T04-05 2001-02-03T04-05-06")
        );
        // 今日の時刻も、今日の日付より先に時刻として置き換える
        let mut today = [with_texts("a", "あ2026-12-13T00-00-01Zい")];
        assert_eq!(masks(&[Mask::Today]).apply(&mut today), []);
        assert_eq!(today[0].value.as_deref(), Some("あ<time>い"));
    }

    /// 頼まれていなければ、今日の日付（前後 1 日、2 つの形）は置き換えずに、残ったものとして返す
    #[test]
    fn todays_date_is_left_and_reported_unless_requested() {
        let mut elements = [
            with_texts("a", "Counted since 2026-12-13."),
            element("b", [0.0, 5.0, 1.0, 1.0]),
        ];
        elements[1].value = Some("20261214 and 2026-12-12".to_string());
        let left = masks(&[]).apply(&mut elements);
        let described: Vec<String> = left.iter().map(Leftover::describe).collect();
        assert_eq!(
            described,
            [
                "a label has \"2026-12-13\"",
                "a description has \"2026-12-13\"",
                "a placeholder has \"2026-12-13\"",
                "a value has \"2026-12-13\"",
                "b value has \"2026-12-12\"",
                "b value has \"20261214\"",
            ]
        );
        assert_eq!(
            elements[0].value.as_deref(),
            Some("Counted since 2026-12-13.")
        );
        // 前後 1 日より離れた日付は、見張らない
        let mut far = [with_texts("a", "2026-12-15 2026-12-11 20261215")];
        assert_eq!(masks(&[]).apply(&mut far), []);
    }

    /// シナリオが頼めば、今日の日付（前後 1 日、2 つの形）を `<today>` にする
    #[test]
    fn todays_date_is_masked_when_requested() {
        let mut elements = [with_texts("a", "since 2026-12-13, 2026-12-14, 20261212")];
        assert_eq!(masks(&[Mask::Today]).apply(&mut elements), []);
        assert_eq!(
            elements[0].value.as_deref(),
            Some("since <today>, <today>, <today>")
        );
        let mut far = [with_texts("a", "2026-12-15")];
        assert_eq!(masks(&[Mask::Today]).apply(&mut far), []);
        assert_eq!(far[0].value.as_deref(), Some("2026-12-15"));
    }

    /// HOME のパスの形でなく HOME のフォルダの名前だけが出ていれば、残ったものとして返す（番号を振り直す ID は
    /// `input-#` と書く）
    #[test]
    fn the_home_folder_name_is_reported() {
        let mut input = numbered("input", 12_884_901_938, None, [0.0, 0.0, 1.0, 1.0]);
        input.value = Some("~/../zz-shot-app-901-3/a.txt".to_string());
        let left = masks(&[]).apply(std::slice::from_mut(&mut input));
        assert_eq!(
            left.iter().map(Leftover::describe).collect::<Vec<_>>(),
            ["root.input-# value has \"zz-shot-app-901-3\""]
        );
    }

    /// 長い値の長さとハッシュは、置き換えたあとの値で求める（HOME が違っても同じ行になる）
    #[test]
    fn a_long_value_is_hashed_after_masking() {
        let line = |home: &str| {
            let long = format!("{home}/{}", "a".repeat(LONGEST_SHOWN_VALUE));
            let mut elements = [with_texts("a", &long)];
            Masks::new(&[home.to_string()], &[], &[]).apply(&mut elements);
            elements[0].line()
        };
        assert_eq!(
            line("/tmp/x/zz-shot-app-1-2"),
            line("/var/y/zz-shot-app-30-40")
        );
        let masked = format!("<home>/{}", "a".repeat(LONGEST_SHOWN_VALUE));
        assert!(
            line("/tmp/x").contains(&format!(
                "value=<{} chars #{:016x}>",
                masked.chars().count(),
                fnv1a(&masked)
            )),
            "{}",
            line("/tmp/x")
        );
    }

    /// 役割のある要素
    fn roled(path: &str, bounds: [f32; 4]) -> Element {
        let mut element = element(path, bounds);
        element.role = Some("Button".to_string());
        element
    }

    fn described(problems: &[LayoutProblem]) -> Vec<String> {
        problems.iter().map(LayoutProblem::describe).collect()
    }

    /// 窓の外へ 0.5 px より多く出た見えている要素は、いちばん多く出た向きの長さとともに返す
    #[test]
    fn an_element_out_of_the_window_overflows() {
        let elements = [
            element("root.right", [90.0, 0.0, 136.0, 10.0]),
            element("root.left", [-3.0, 0.0, 10.0, 10.0]),
            element("root.bottom", [0.0, 45.0, 10.0, 6.0]),
            element("root.edge", [90.5, 49.5, 10.0, 1.0]),
            element("root.inside", [0.0, 0.0, 100.0, 50.0]),
        ];
        assert_eq!(
            described(&layout_problems([100.0, 50.0], &elements, &[])),
            [
                "root.right overflows the window by 126 px",
                "root.left overflows the window by 3 px",
                "root.bottom overflows the window by 1 px",
            ]
        );
    }

    /// 見えていない要素・大きさ 0 の要素・スクロールする一覧の中の要素・表の列見出しは、はみ出しを見ない
    #[test]
    fn hidden_empty_or_scrolled_elements_do_not_overflow() {
        let mut hidden = element("root.hidden", [200.0, 0.0, 10.0, 10.0]);
        hidden.visible = false;
        let mut numbered_row = numbered(
            "table-scroll-bounce",
            5_000_000_000,
            Some("row"),
            [0.0, 0.0, 1.0, 1.0],
        );
        numbered_row.bounds = [0.0, 40.0, 10.0, 30.0];
        let elements = [
            hidden,
            element("root.controls", [100.0, 16.5, 0.0, 0.0]),
            element("root.table-scroll-bounce.row-9", [0.0, 45.0, 10.0, 20.0]),
            element("root.table-head-3.cell", [95.0, 0.0, 30.0, 10.0]),
            numbered_row,
        ];
        assert_eq!(layout_problems([100.0, 50.0], &elements, &[]), []);
    }

    /// シナリオの `allow_overflow` は、要素の ID の並びのどこかに続けて出てくる ID の並びで、その下の要素も除く
    #[test]
    fn allowed_heads_may_overflow() {
        let elements = [
            element("window.status-bar.status-right", [90.0, 0.0, 30.0, 10.0]),
            element(
                "window.status-bar.status-right.fixed",
                [95.0, 0.0, 30.0, 10.0],
            ),
            element("window.status-bar.status-left", [90.0, 0.0, 30.0, 10.0]),
            element("window.other.status-right", [90.0, 20.0, 30.0, 10.0]),
        ];
        let allowed = ["status-bar.status-right".to_string()];
        assert_eq!(
            described(&layout_problems([100.0, 50.0], &elements, &allowed)),
            [
                "window.status-bar.status-left overflows the window by 20 px",
                "window.other.status-right overflows the window by 20 px",
            ]
        );
    }

    /// 同じ親の下の、見えていて役割のある要素どうしが、縦横とも 0.5 px より多く重なれば返す
    #[test]
    fn roled_siblings_must_not_overlap() {
        let elements = [
            roled("bar.a", [0.0, 0.0, 20.0, 10.0]),
            roled("bar.b", [18.0, 2.0, 20.0, 10.0]),
            // 0.5 px までは重なってよい
            roled("bar.c", [37.5, 0.0, 10.0, 10.0]),
            // 縦にずれていれば重ならない
            roled("bar.d", [0.0, 12.0, 20.0, 10.0]),
        ];
        assert_eq!(
            described(&layout_problems([100.0, 50.0], &elements, &[])),
            ["bar.a and bar.b overlap by 2x8 px"]
        );
    }

    /// 親の違う要素・役割のない要素・見えていない要素は、重なりを見ない
    #[test]
    fn other_parents_plain_or_hidden_elements_may_overlap() {
        let mut hidden = roled("bar.hidden", [0.0, 0.0, 20.0, 10.0]);
        hidden.visible = false;
        let elements = [
            roled("bar.a", [0.0, 0.0, 20.0, 10.0]),
            roled("menu.item", [0.0, 0.0, 20.0, 10.0]),
            roled("bar.a.inner", [0.0, 0.0, 20.0, 10.0]),
            element("bar.box", [0.0, 0.0, 20.0, 10.0]),
            hidden,
        ];
        assert_eq!(layout_problems([100.0, 50.0], &elements, &[]), []);
        // 番号を振り直す ID は、上流の番号で親を見分ける
        let first = numbered("input", 5_000_000_000, Some("x"), [0.0, 0.0, 9.0, 9.0]);
        let second = numbered("input", 6_000_000_000, Some("x"), [0.0, 0.0, 9.0, 9.0]);
        let [mut first, mut second] = [first, second];
        first.role = Some("Button".to_string());
        second.role = Some("Button".to_string());
        assert_eq!(
            layout_problems([100.0, 50.0], &[first.clone(), second], &[]),
            []
        );
        let twin = first.clone();
        assert_eq!(
            described(&layout_problems([100.0, 50.0], &[first, twin], &[])),
            ["root.input-#.x and root.input-#.x overlap by 9x9 px"]
        );
    }

    /// 画像はどれも 100x50 のウインドウ
    fn tree(fonts: &str, shots: &[(&str, &[Element])]) -> String {
        let mut text = header(fonts);
        for (shot, elements) in shots {
            text.push_str(&section(shot, [100.0, 50.0], elements));
        }
        text
    }

    fn same(places: Places) -> Comparison {
        Comparison {
            places,
            differences: Vec::new(),
            stale: Vec::new(),
        }
    }

    fn differs(differences: Vec<Difference>) -> Comparison {
        Comparison {
            places: Places::Compared,
            differences,
            stale: Vec::new(),
        }
    }

    fn other_fonts() -> Places {
        Places::FontsDiffer {
            baseline: "mono -> A".to_string(),
            now: "mono -> B".to_string(),
        }
    }

    #[test]
    fn the_same_tree_is_the_same() {
        let elements = [element("a", [0.0, 0.0, 1.0, 1.0])];
        let text = tree("mono", &[("01-a", &elements), ("02-b", &[])]);
        let compared = compare(&text, &text, Side::Linux).unwrap();
        assert_eq!(compared, same(Places::Compared));
        assert!(compared.is_same());
        assert_eq!(compared.report(), "");
        assert_eq!(shots(&text), Ok(vec!["01-a", "02-b"]));
    }

    /// 要素が 1 つ消えると、その画像の違いとして、消えた行を出す
    #[test]
    fn a_missing_element_differs() {
        let a = element("a", [0.0, 0.0, 1.0, 1.0]);
        let b = element("b", [0.0, 5.0, 1.0, 1.0]);
        let baseline = tree("mono", &[("01-a", &[a.clone(), b.clone()])]);
        let now = tree("mono", &[("01-a", &[a])]);
        let compared = compare(&baseline, &now, Side::Linux).unwrap();
        assert_eq!(
            compared,
            differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: vec![b.line()],
                extra: Vec::new(),
            }])
        );
        assert_eq!(
            compared.report(),
            "01-a: 0 element(s) moved or resized, 1 line(s) only in the baseline, 0 line(s) only this time\n\
             - b @0,5 1x1\n"
        );
    }

    /// 場所か大きさだけが違う要素は、場所と大きさを除いた行と、基準と今の場所と大きさの 1 行にまとめる。同じ行が
    /// 2 つあれば、数で比べる
    #[test]
    fn a_moved_or_duplicated_element_differs() {
        let mut a = element("a", [0.0, 0.0, 1.0, 1.0]);
        a.role = Some("Button".to_string());
        let mut moved = a.clone();
        moved.bounds = [0.0, 1.0, 1.0, 2.0];
        let baseline = tree("mono", &[("01-a", std::slice::from_ref(&a))]);
        let now = tree("mono", &[("01-a", std::slice::from_ref(&moved))]);
        let compared = compare(&baseline, &now, Side::Linux).unwrap();
        assert_eq!(
            compared,
            differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                moved: vec![Moved {
                    line: "a role=Button".to_string(),
                    baseline: "0,0 1x1".to_string(),
                    now: "0,1 1x2".to_string(),
                }],
                missing: Vec::new(),
                extra: Vec::new(),
            }])
        );
        assert!(
            compared
                .report()
                .ends_with("\n~ a role=Button @0,0 1x1 -> @0,1 1x2\n"),
            "{}",
            compared.report()
        );
        let twice = tree("mono", &[("01-a", &[a.clone(), a.clone()])]);
        assert_eq!(
            compare(&baseline, &twice, Side::Linux),
            Ok(differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: Vec::new(),
                extra: vec![a.line()],
            }]))
        );
    }

    /// 場所と大きさを除いても違う行は、対にしない
    #[test]
    fn a_changed_element_is_not_paired_as_moved() {
        let a = element("a", [0.0, 0.0, 1.0, 1.0]);
        let mut focused = element("a", [0.0, 1.0, 1.0, 1.0]);
        focused.focus = Focus::Focused;
        let baseline = tree("mono", &[("01-a", std::slice::from_ref(&a))]);
        let now = tree("mono", &[("01-a", std::slice::from_ref(&focused))]);
        assert_eq!(
            compare(&baseline, &now, Side::Linux),
            Ok(differs(vec![Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: vec![a.line()],
                extra: vec![focused.line()],
            }]))
        );
    }

    #[test]
    fn a_missing_or_extra_shot_differs() {
        let baseline = tree("mono", &[("01-a", &[]), ("02-b", &[])]);
        let now = tree("mono", &[("01-a", &[]), ("03-c", &[])]);
        assert_eq!(
            compare(&baseline, &now, Side::Linux),
            Ok(differs(vec![
                Difference::MissingShot("02-b".to_string()),
                Difference::ExtraShot("03-c".to_string()),
            ]))
        );
    }

    #[test]
    fn another_window_size_differs() {
        let baseline = tree("mono", &[("01-a", &[])]);
        let now = format!("{}{}", header("mono"), section("01-a", [100.0, 60.0], &[]));
        let compared = compare(&baseline, &now, Side::Linux).unwrap();
        assert_eq!(
            compared,
            differs(vec![Difference::WindowSize {
                shot: "01-a".to_string(),
                baseline: "100x50".to_string(),
                now: "100x60".to_string(),
            }])
        );
        assert_eq!(
            compared.report(),
            "01-a: the window is 100x60 this time, but 100x50 in the baseline\n"
        );
    }

    /// 構造の行は、場所と大きさを除いた行。見えていない要素は入れない
    #[test]
    fn a_structure_line_is_the_line_without_the_place() {
        let mut button = element("status-bar.read-only", [972.0, 776.5, 20.0, 20.0]);
        button.role = Some("Button".to_string());
        button.label = Some("a @1,2 3x4 hidden".to_string());
        assert_eq!(
            structure_line(&button.line()).as_deref(),
            Some("status-bar.read-only role=Button label=\"a @1,2 3x4 hidden\"")
        );
        assert_eq!(
            structure_line(&element("a", [0.0, 0.0, 1.0, 1.0]).line()).as_deref(),
            Some("a")
        );
        button.visible = false;
        assert_eq!(structure_line(&button.line()), None);
        let mut hidden = element("a", [0.0, 0.0, 0.0, 0.0]);
        hidden.visible = false;
        assert_eq!(structure_line(&hidden.line()), None);
        assert_eq!(structure_line("not a line"), None);
    }

    /// フォントが違えば、場所と大きさは比べずに構造だけを比べる（動いた要素・見えていない要素の違いは出ない）
    #[test]
    fn other_fonts_compare_only_the_structure() {
        let a = element("a", [0.0, 0.0, 1.0, 1.0]);
        let mut hidden = element("h", [0.0, 0.0, 0.0, 0.0]);
        hidden.visible = false;
        let baseline = tree("mono -> A", &[("01-a", &[a.clone(), hidden])]);
        let moved = element("a", [3.0, 4.0, 5.0, 6.0]);
        let now = tree("mono -> B", &[("01-a", std::slice::from_ref(&moved))]);
        let compared = compare(&baseline, &now, Side::Linux).unwrap();
        assert_eq!(compared, same(other_fonts()));
        assert_eq!(
            compared.report(),
            "the fonts differ from the baseline's, so only the structure is compared (not the places and sizes)\n\
             - fonts: mono -> A\n\
             + fonts: mono -> B\n"
        );
        // 構造が違えば、構造の行で出す
        let mut focused = moved.clone();
        focused.focus = Focus::Focused;
        let now = tree(
            "mono -> B",
            &[("01-a", &[focused, element("b", [0.0, 9.0, 1.0, 1.0])])],
        );
        assert_eq!(
            compare(&baseline, &now, Side::Linux),
            Ok(Comparison {
                places: other_fonts(),
                differences: vec![Difference::Elements {
                    shot: "01-a".to_string(),
                    moved: Vec::new(),
                    missing: vec!["a".to_string()],
                    extra: vec!["a focused=true".to_string(), "b".to_string()],
                }],
                stale: Vec::new(),
            })
        );
    }

    /// 要素のツリー（フォントの行は `fonts`。`shots` は、画像の名前とウインドウの大きさと、その画像の要素の行）
    fn tree_text(fonts: &str, shots: &[(&str, &str)]) -> String {
        let mut text = header(fonts);
        for (shot, lines) in shots {
            let _ = write!(text, "== {shot}\n{lines}");
        }
        text
    }

    /// macOS では、基準の構造に macOS の違いを当ててから、構造だけを比べる
    #[test]
    fn macos_compares_the_structure_with_the_deviations_applied() {
        let baseline = tree_text(
            "A",
            &[
                ("01-a 100x50", "menu @0,0 9x9 role=Button\na @0,9 1x1\n"),
                ("02-b 100x50", "a @0,9 1x1\n"),
            ],
        );
        let now = tree_text(
            "M",
            &[
                ("01-a 100x50", "a @3,3 2x2\nmac @0,2 1x1\n"),
                ("02-b 100x50", "a @0,0 1x1\n"),
            ],
        );
        let deviations = "== 01-a\n- menu role=Button\n+ mac\n";
        assert_eq!(
            compare(&baseline, &now, Side::Mac(Some(deviations))),
            Ok(same(Places::Mac))
        );
        // macOS の違いがなければ、違う所として出す
        let compared = compare(&baseline, &now, Side::Mac(None)).unwrap();
        assert_eq!(
            compared.differences,
            [Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: vec!["menu role=Button".to_string()],
                extra: vec!["mac".to_string()],
            }]
        );
    }

    /// 基準に合わなくなった macOS の違いの行は当てずに `stale` に入れ、合否は当てた行だけで決める
    #[test]
    fn stale_macos_deviations_are_not_applied() {
        let baseline = tree_text("A", &[("01-a 100x50", "a @0,9 1x1\nb @0,0 1x1\n")]);
        let now = tree_text("M", &[("01-a 100x50", "a @0,0 1x1\nb @0,0 1x1\n")]);
        // `- gone` は基準の構造にない。`+ b` はすでに基準の構造にある。`03-c` は基準にない画像
        let deviations = "== 01-a\n- gone\n+ b\n== 03-c\n+ c\n";
        let compared = compare(&baseline, &now, Side::Mac(Some(deviations))).unwrap();
        assert!(compared.is_same(), "{compared:?}");
        assert_eq!(compared.stale, ["03-c + c", "01-a - gone", "01-a + b"]);
        let report = compared.report();
        assert!(
            report.starts_with("3 macOS deviation line(s) no longer fit the baseline"),
            "{report}"
        );
        assert!(report.contains("\n? 01-a - gone\n"), "{report}");
        assert_eq!(
            stale_deviations(&baseline, deviations),
            Ok(vec![
                "03-c + c".to_string(),
                "01-a - gone".to_string(),
                "01-a + b".to_string()
            ])
        );
        // 合う行だけを残す。行が残らなければ `None`（ファイルを消す）
        assert_eq!(
            drop_stale_deviations(&baseline, "== 01-a\n- a\n+ gone\n- gone\n"),
            Ok((
                Some("== 01-a\n- a\n+ gone\n".to_string()),
                vec!["01-a - gone".to_string()]
            ))
        );
        assert_eq!(
            drop_stale_deviations(&baseline, deviations).map(|(kept, _)| kept),
            Ok(None)
        );
    }

    /// macOS の `--accept` は、画像ごとの構造の違いを `- `・`+ ` の行で書き、違いのない画像は書かない
    #[test]
    fn macos_deviations_are_the_structure_differences() {
        let baseline = tree_text(
            "A",
            &[
                (
                    "01-a 100x50",
                    "menu @0,0 9x9 role=Button\na @0,9 1x1\nhid @0,0 0x0 hidden\n",
                ),
                ("02-b 100x50", "a @0,9 1x1\n"),
            ],
        );
        let now = tree_text(
            "M",
            &[
                ("01-a 100x50", "a @3,3 2x2\nmac @0,2 1x1\n"),
                ("02-b 100x50", "a @0,0 1x1\n"),
            ],
        );
        assert_eq!(
            mac_deviations(&baseline, &now),
            Ok((Some("== 01-a\n- menu role=Button\n+ mac\n".to_string()), 2))
        );
        assert_eq!(mac_deviations(&baseline, &baseline), Ok((None, 0)));
    }

    /// 画像の名前かウインドウの大きさが違うとき、基準に 1 つある構造の行が macOS に 2 つあるときは、macOS の違いに
    /// 書けない
    #[test]
    fn macos_deviations_hold_only_element_lines() {
        let baseline = tree_text("A", &[("01-a 100x50", "a @0,9 1x1\n")]);
        for now in [
            tree_text("M", &[("01-b 100x50", "a @0,9 1x1\n")]),
            tree_text("M", &[("01-a 100x60", "a @0,9 1x1\n")]),
            tree_text("M", &[("01-a 100x50", "a @0,9 1x1\n"), ("02-b 100x50", "")]),
        ] {
            let error = mac_deviations(&baseline, &now).unwrap_err();
            assert!(
                error.contains("the shots or the window sizes differ"),
                "{error}"
            );
        }
        let twice = tree_text("M", &[("01-a 100x50", "a @0,9 1x1\na @0,0 1x1\n")]);
        let error = mac_deviations(&baseline, &twice).unwrap_err();
        assert!(error.contains("01-a + a"), "{error}");
    }

    /// Linux だけにある要素（`title-bar.bar.app-menu`）と、その下の要素の基準の行
    const LINUX_ONLY_LINES: &str = "window-backdrop.root.title-bar.bar.app-menu @4,4 24x24 role=Button description=\"Menu\" focused=false\n\
         window-backdrop.root.title-bar.bar.app-menu.icon @8,8 16x16\n";

    /// macOS で比べるときは、基準の構造から Linux だけにある要素とその下の要素の行を除く。Linux では除かない
    #[test]
    fn linux_only_elements_and_their_children_are_left_out_on_macos() {
        let baseline = tree_text(
            "A",
            &[("01-a 100x50", &format!("{LINUX_ONLY_LINES}a @0,9 1x1\n"))],
        );
        let now = tree_text("M", &[("01-a 100x50", "a @0,0 1x1\n")]);
        assert_eq!(
            compare(&baseline, &now, Side::Mac(None)),
            Ok(same(Places::Mac))
        );
        let linux = compare(&baseline, &now, Side::Linux).unwrap();
        assert_eq!(
            linux.differences,
            [Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: vec![
                    "window-backdrop.root.title-bar.bar.app-menu role=Button description=\"Menu\" focused=false"
                        .to_string(),
                    "window-backdrop.root.title-bar.bar.app-menu.icon".to_string(),
                ],
                extra: Vec::new(),
            }]
        );
    }

    /// Linux だけにある要素の表に当たらない要素（親・同じ親の下のほかの要素・名前の頭だけが同じ ID・表の ID の
    /// 並びの一部だけを持つ要素）は、macOS でも基準の構造に残る
    #[test]
    fn elements_outside_the_linux_only_table_are_kept_on_macos() {
        let kept = [
            "window-backdrop.root.title-bar.bar",
            "window-backdrop.root.title-bar.bar.new-tab",
            "window-backdrop.root.title-bar.bar.app-menu-more",
            "window-backdrop.root.status-bar.bar.app-menu",
            "app-menu",
        ];
        let mut lines = String::new();
        for path in kept {
            let _ = writeln!(lines, "{path} @0,0 1x1");
        }
        let baseline = tree_text("A", &[("01-a 100x50", &lines)]);
        let now = tree_text("M", &[("01-a 100x50", "")]);
        let compared = compare(&baseline, &now, Side::Mac(None)).unwrap();
        assert_eq!(
            compared.differences,
            [Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: kept.iter().map(ToString::to_string).collect(),
                extra: Vec::new(),
            }]
        );
        for path in kept {
            assert_eq!(linux_only_head(path), None, "{path}");
        }
        assert_eq!(
            linux_only_head("window-backdrop.root.title-bar.bar.app-menu.icon role=Img"),
            Some("title-bar.bar.app-menu")
        );
    }

    /// macOS の今の構造からは、Linux だけにある要素を除かない（macOS に出れば、基準にない行として落ちる）
    #[test]
    fn a_linux_only_element_shown_on_macos_differs() {
        let baseline = tree_text(
            "A",
            &[("01-a 100x50", &format!("{LINUX_ONLY_LINES}a @0,9 1x1\n"))],
        );
        let compared = compare(&baseline, &baseline, Side::Mac(None)).unwrap();
        assert_eq!(
            compared.differences,
            [Difference::Elements {
                shot: "01-a".to_string(),
                moved: Vec::new(),
                missing: Vec::new(),
                extra: vec![
                    "window-backdrop.root.title-bar.bar.app-menu role=Button description=\"Menu\" focused=false"
                        .to_string(),
                    "window-backdrop.root.title-bar.bar.app-menu.icon".to_string(),
                ],
            }]
        );
    }

    /// macOS の `--accept` は、Linux だけにある要素とその下の要素を macOS の違いに書かない
    #[test]
    fn macos_deviations_leave_out_linux_only_elements() {
        let baseline = tree_text(
            "A",
            &[
                ("01-a 100x50", &format!("{LINUX_ONLY_LINES}a @0,9 1x1\n")),
                ("02-b 100x50", &format!("{LINUX_ONLY_LINES}a @0,9 1x1\n")),
            ],
        );
        let now = tree_text(
            "M",
            &[
                ("01-a 100x50", "a @0,0 1x1\n"),
                ("02-b 100x50", "a @0,0 1x1\nmac @0,2 1x1\n"),
            ],
        );
        assert_eq!(
            mac_deviations(&baseline, &now),
            Ok((Some("== 02-b\n+ mac\n".to_string()), 1))
        );
    }

    /// Linux だけにある要素を消す `- ` の行は、macOS の基準の構造に当てられない（比べるときも、単体テストと Linux の
    /// `--accept` が見る合わなくなった行も同じ）
    #[test]
    fn a_deviation_removing_a_linux_only_element_is_stale() {
        let baseline = tree_text(
            "A",
            &[("01-a 100x50", &format!("{LINUX_ONLY_LINES}a @0,9 1x1\n"))],
        );
        let now = tree_text("M", &[("01-a 100x50", "a @0,0 1x1\n")]);
        let deviations = "== 01-a\n- window-backdrop.root.title-bar.bar.app-menu.icon\n";
        let stale = vec!["01-a - window-backdrop.root.title-bar.bar.app-menu.icon".to_string()];
        let compared = compare(&baseline, &now, Side::Mac(Some(deviations))).unwrap();
        assert!(compared.is_same(), "{compared:?}");
        assert_eq!(compared.stale, stale);
        assert_eq!(stale_deviations(&baseline, deviations), Ok(stale.clone()));
        assert_eq!(
            drop_stale_deviations(&baseline, deviations),
            Ok((None, stale))
        );
    }

    /// macOS の違いのファイルは、区切りの行（画像の名前だけ）のあとに `- `・`+ ` の行だけを置く
    #[test]
    fn a_broken_deviation_file_is_an_error() {
        let baseline = tree_text("A", &[("01-a 100x50", "a @0,9 1x1\n")]);
        for (deviations, expected) in [
            ("- a\n", "a line before the first"),
            ("== 01-a 100x50\n- a\n", "not a shot line"),
            ("== 01-a\na\n", "not `- <structure line>`"),
            ("== 01-a\n- \n", "not `- <structure line>`"),
        ] {
            let error = compare(&baseline, &baseline, Side::Mac(Some(deviations))).unwrap_err();
            assert!(error.starts_with("the macOS deviations: "), "{error}");
            assert!(error.contains(expected), "{deviations:?}: {error}");
        }
    }

    #[test]
    fn a_file_without_the_fonts_line_or_with_a_stray_element_is_an_error() {
        assert!(
            compare("== 01-a 1x1\n", &header("mono"), Side::Linux)
                .unwrap_err()
                .contains("the baseline")
        );
        let stray = format!("{}a @0,0 1x1\n", header("mono"));
        assert!(
            compare(&header("mono"), &stray, Side::Linux)
                .unwrap_err()
                .contains("this run")
        );
    }

    /// 区切りの行にウインドウの大きさのない古い形と、要素の行の形でない行は読まない
    #[test]
    fn a_shot_line_without_the_window_size_or_a_broken_line_is_an_error() {
        let old = format!("{}== 01-a\na @0,0 1x1\n", header("mono"));
        let error = shots(&old).unwrap_err();
        assert!(error.contains("no window size in `== 01-a`"), "{error}");
        let broken = format!("{}== 01-a 1x1\nno place\n", header("mono"));
        let error = shots(&broken).unwrap_err();
        assert!(error.contains("not an element line: no place"), "{error}");
    }
}
