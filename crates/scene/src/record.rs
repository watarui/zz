//! 入力の記録の畳み込み（純粋関数）: 記録した入力の列を、場面の手順と覚え書きの列にする。
//!
//! 記録係（zz の Shell）は、打鍵・確定した文字・クリック・ドラッグ・ホイール・ウインドウの大きさの変化・ウインドウが
//! 前から外れた・戻ったことを、始めてからの時刻と一緒に [`RecordedInput`] として貯める。止めた時に [`fold`] で
//! 畳み、[`crate::write`] で場面の TOML にする。
//!
//! 畳み込みの決まり（どれも単体テストがある）:
//!
//! 1. 続けて打ったキーは 1 つの `keys` にまとめる（間が [`FoldRules::merge_gap_ms`] 以下で、同じ種類のキー。
//!    種類は、どの OS でも同じ `keys` に書くものと、`keys.<OS>` に書くもの）
//! 2. 間が長ければ手順を切り、前の手順に `after` を書く。再生器は手順の間を「先立つ時計 + `after`」にする
//!    （先立つ時計は、`keys` と `text` では [`STROKE_GAP_MS`]、ほかは 0）ので、`after = 間 − 先立つ時計`
//!    （間が先立つ時計より短ければ 0。再生では先立つ時計の分だけ間が延びる）
//! 3. [`FoldRules::longest_wait_ms`] を超える間は切り詰め、本当の間を覚え書きに残す
//! 4. Ctrl・Super の付く打鍵は `keys.<記録した OS>` に書く（もう一方の OS で流すと、再生器が止まる。違うキーを黙って
//!    送らない）
//! 5. `keys` に書けない打鍵（[`notation`] が `None`）: 修飾キーなし（Shift は可）で文字を打ったものは、ASCII の印字
//!    できる 1 文字なら US 配列でその文字を打つキー（JIS などの配列で打った記号。物理のキーは変わる）、ASCII でない
//!    文字なら手順 `text`。ほか（Fn・知らないキー・修飾キーと ASCII でない文字の組）→ 覚え書き
//! 6. クリック: 押す所の名前（本文の行と桁・表のセル）に直せた、修飾キーなしのクリックを手順にする。続けて押した
//!    2 回目・3 回目（OS が数えた回数が 1 つ前のクリックの次）は、間によらず 1 つ前のクリックの手順にまとめて
//!    `clicks` を増やす（押す所は 1 回目のもの）。まとめる先がなければ覚え書き。ほかも座標つきの覚え書き
//! 7. ドラッグ: 左ボタンで 1 回押し、押したまま動かして離したもので、押した所と離した所の両方が押す所の名前に
//!    直せたものを手順 `drag` にする。ほかは座標つきの覚え書き
//! 8. ホイール: 同じ向き（縦か横か、と正か負か）に続けて回したもの（間が [`FoldRules::merge_gap_ms`] 以下）を最初の
//!    座標でまとめ、行の数を目盛り（[`WHEEL_LINES`] 行）に直す。ピクセルの単位は行の高さで割る。目盛りに丸めたら
//!    覚え書きに残す（半目盛りに満たなければ手順にせず覚え書きだけ）。続けて変えたウインドウの大きさも、間が短ければ
//!    最後の大きさ 1 つにする
//! 9. ウインドウが前から外れた・戻ったは手順 `window` にする。今の状態と同じにする変化（記録を始めたときは
//!    前にある）は、何も起きていないので落とす
//! 10. 止めるために打った入力（パレットを開いたキーから Enter まで）は落とす（[`Stop::ByInputs`]）
//!
//! 手順にできない入力に出会っても畳み込みは止めず、その場所に覚え書き（`not recorded: …`）を残す。覚え書きの
//! 前後の手順はまとめない（覚え書きの場所を保つ）。時間は覚え書きを素通りする（前の手順の `after` が、次の手順
//! までの間を持つ）。
//!
//! 記録した入力と書き出す手順は利用者の打った文字そのものなので、ここの型の `Debug` は種類と数だけを出す。

use crate::keys::{Modifier, Press, notation};
use crate::scene::{
    Axis, Button, KeyText, Keys, Os, STROKE_GAP_MS, Step, Target, TypedText, WHEEL_LINES,
    WindowChange, check_size, is_readable_target,
};
use crate::write::Entry;

/// 記録した入力 1 つ
#[derive(Clone, PartialEq)]
pub struct RecordedInput {
    /// 記録を始めてからの時刻（ms）
    pub at_ms: u64,
    /// 入力
    pub input: Input,
}

/// 記録した入力は利用者の打った文字を含むので、`Debug` は時刻と種類だけを出す
impl std::fmt::Debug for RecordedInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} at {} ms", self.input, self.at_ms)
    }
}

/// 入力の種類
#[derive(Clone, PartialEq)]
pub enum Input {
    /// 打鍵（GPUI のキーの形。記録係が、US 配列で打った形にそろえて渡す）
    Key(Press),
    /// 日本語入力で確定した文字（本文の入力欄へ。空なら何もしない）
    Text(String),
    /// マウスのクリック（押したまま動かしたドラッグも）
    Click(Click),
    /// マウスのホイール（縦か横）
    Wheel(Wheel),
    /// ウインドウの大きさの変化（論理ピクセル）
    Resize([u32; 2]),
    /// ウインドウが前から外れた・前に戻った
    Window(WindowChange),
    /// 手順にできない入力（覚え書きに書く説明。`focus left the window` など）
    Unplayable(String),
}

/// 入力の種類だけを出す（打った文字・確定した文字・説明は長さだけ）
impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Key(_) => f.write_str("Key"),
            Self::Text(text) => write!(f, "Text(<{} bytes>)", text.len()),
            Self::Click(click) => write!(f, "{click:?}"),
            Self::Wheel(wheel) => write!(f, "{wheel:?}"),
            Self::Resize(size) => write!(f, "Resize({size:?})"),
            Self::Window(change) => write!(f, "Window({change:?})"),
            Self::Unplayable(what) => write!(f, "Unplayable(<{} bytes>)", what.len()),
        }
    }
}

/// マウスのクリック（ボタンを押して離すまで）
#[derive(Debug, Clone, PartialEq)]
pub struct Click {
    /// 押した所（ウインドウの座標。論理ピクセル。手順にできないときの覚え書きに書く）
    pub at: [f64; 2],
    /// 押した所を、場面の押す所の名前（本文の行と桁・表のセル）に直したもの（直せなければ `None`）
    pub target: Option<Target>,
    /// 押したボタン
    pub button: Button,
    /// 続けて押した回数（1 から。2 はダブルクリック）
    pub count: usize,
    /// 押したままにしていた修飾キー
    pub modifiers: Vec<Modifier>,
    /// ボタンを押している間にマウスを動かしたなら、離した所（ドラッグ）。動かさなければ `None`
    pub drag: Option<DragEnd>,
}

/// ドラッグで、ボタンを離した所
#[derive(Debug, Clone, PartialEq)]
pub struct DragEnd {
    /// 離した所（ウインドウの座標。論理ピクセル。手順にできないときの覚え書きに書く）
    pub at: [f64; 2],
    /// 離した所を、場面の押す所の名前に直したもの（直せなければ `None`）
    pub target: Option<Target>,
}

/// マウスのホイールを回した 1 回
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// 回した所（ウインドウの座標。論理ピクセル）
    pub at: [f64; 2],
    /// 回した向き（縦か横か）
    pub axis: Axis,
    /// 回した量
    pub amount: WheelAmount,
}

/// ホイールを回した量（縦は正が下へ、横は正が右へ。場面の `wheel`・`wheel_sideways` と同じ向き。GPUI の
/// `ScrollDelta` とは逆向き）
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelAmount {
    /// 行の単位（マウスのホイール）
    Lines(f64),
    /// ピクセルの単位（トラックパッド）と、そのときの本文の行の高さ（ピクセル）
    Pixels {
        /// 動いたピクセル
        pixels: f64,
        /// 本文の 1 行の高さ
        line_height: f64,
    },
}

/// 畳み込みの決まり
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldRules {
    /// 続けて打ったキー（同じ所で回したホイール）を 1 つの手順にまとめる間の上限（ms）
    pub merge_gap_ms: u64,
    /// 手順の間の上限（ms）。超える間は切り詰め、本当の間を覚え書きに残す
    pub longest_wait_ms: u64,
    /// 記録した OS（Ctrl・Super の付く打鍵を `keys.<OS>` に書く）
    pub os: Os,
}

impl FoldRules {
    /// 既定のまとめる間（ms）。ふつうの速さの打鍵は 1 キーずつの手順に近くなるが、間を `after` に正確に残せる
    pub const DEFAULT_MERGE_GAP_MS: u64 = 150;

    /// 既定の手順の間の上限（ms）
    pub const DEFAULT_LONGEST_WAIT_MS: u64 = 5000;

    /// `os` で記録したときの既定の決まり
    #[must_use]
    pub fn new(os: Os) -> Self {
        Self {
            merge_gap_ms: Self::DEFAULT_MERGE_GAP_MS,
            longest_wait_ms: Self::DEFAULT_LONGEST_WAIT_MS,
            os,
        }
    }
}

/// 記録を止めた所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// 入力で止めた（パレットを開いたキーから、止めるコマンドを選んだ Enter まで）。`from` 番目（0 から）から
    /// あとの入力は手順にせず、記録は `from` 番目の入力の時刻で終わる（`from` が入力の数以上なら、最後の入力の時刻）
    ByInputs {
        /// 止めるための最初の入力の番号
        from: usize,
    },
    /// 入力でなく止めた（印を押した・ウインドウを閉じた・上限に達した。その押下は記録しない）。記録はこの時刻（ms）で
    /// 終わる
    At {
        /// 止めた時刻（記録を始めてからの ms）
        at_ms: u64,
    },
}

/// 畳んだ結果
#[derive(Debug, Clone, PartialEq)]
pub struct Folded {
    /// 手順と覚え書きの並び（[`crate::write::SceneDraft::entries`] に入れる）
    pub entries: Vec<Entry>,
    /// 手順にできなかった入力の数（覚え書きにしたもの。止めた時の知らせとログに出す）
    pub unplayable: usize,
}

impl Folded {
    /// 手順の数
    #[must_use]
    pub fn steps(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Step(_)))
            .count()
    }
}

/// 記録した入力の列を、場面の手順と覚え書きの列に畳む（決まりは [モジュールの説明](self)）
#[must_use]
pub fn fold(inputs: &[RecordedInput], stop: Stop, rules: &FoldRules) -> Folded {
    let (kept, end_ms) = match stop {
        Stop::ByInputs { from } => match inputs.get(from) {
            Some(first) => (&inputs[..from], first.at_ms),
            None => (inputs, inputs.last().map_or(0, |input| input.at_ms)),
        },
        Stop::At { at_ms } => (inputs, at_ms),
    };
    let mut unplayable = 0;
    // 入力を、まとめた手順のもと（Run）と覚え書きの並びにする。ウインドウは前にある状態で始まる
    let mut parts = Vec::new();
    let mut window = WindowChange::Activate;
    for input in kept {
        let body = match &input.input {
            // 今の状態と同じにする変化は、何も起きていないので落とす（決まりの 9）
            Input::Window(change) if *change == window => continue,
            Input::Window(change) => {
                window = *change;
                Ok(Some(Body::Window(*change)))
            }
            input => body_of(input),
        };
        let pushed = match body {
            Ok(Some(body)) => push_body(&mut parts, body, input.at_ms, rules.merge_gap_ms),
            Ok(None) => Ok(()),
            Err(what) => Err(what),
        };
        if let Err(what) = pushed {
            unplayable += 1;
            parts.push(Part::Note(format!("not recorded: {what}")));
        }
    }
    // 手順のもとを手順にする（丸めたホイールの覚え書きは手順の前。半目盛りに満たないホイールは覚え書きだけ）
    let mut placed = Vec::new();
    for part in parts {
        match part {
            Part::Note(note) => placed.push(Placed::Note(note)),
            Part::Run(run) => match step_of(run.body, rules.os) {
                Made::Step { step, lead, note } => {
                    placed.extend(note.map(Placed::Note));
                    placed.push(Placed::Step {
                        step,
                        lead,
                        first_ms: run.first_ms,
                        last_ms: run.last_ms,
                    });
                }
                Made::Unplayable(what) => {
                    unplayable += 1;
                    placed.push(Placed::Note(format!("not recorded: {what}")));
                }
            },
        }
    }
    // 次の手順（なければ止めた時刻）までの間から `after` を決める
    let starts: Vec<Option<u64>> = placed
        .iter()
        .map(|place| match place {
            Placed::Step { first_ms, .. } => Some(*first_ms),
            Placed::Note(_) => None,
        })
        .collect();
    let mut entries = Vec::new();
    for (index, place) in placed.into_iter().enumerate() {
        match place {
            Placed::Note(note) => entries.push(Entry::Note(note)),
            Placed::Step {
                mut step,
                lead,
                last_ms,
                ..
            } => {
                let next_ms = starts[index + 1..]
                    .iter()
                    .find_map(|start| *start)
                    .unwrap_or(end_ms);
                let gap = next_ms.saturating_sub(last_ms);
                let waited = gap.min(rules.longest_wait_ms);
                set_after(&mut step, waited.saturating_sub(lead));
                entries.push(Entry::Step(step));
                if gap > rules.longest_wait_ms {
                    entries.push(Entry::Note(format!(
                        "waited {gap} ms here; the scene waits {} ms",
                        waited.max(lead)
                    )));
                }
            }
        }
    }
    Folded {
        entries,
        unplayable,
    }
}

/// まとめる前の、手順 1 つのもと
#[derive(Clone)]
enum Body {
    /// キー（書き方を並べたもの）。`per_os` なら `keys.<OS>` に書く
    Keys { per_os: bool, written: String },
    /// 文字
    Text(TypedText),
    /// クリック（`clicks` は続けて押した回数）
    Click {
        target: Target,
        button: Button,
        clicks: usize,
    },
    /// 続けて押したクリックの 2 回目から（`clicks` は OS が数えた回数。前のクリックの手順にまとめる。押す所は
    /// 1 回目のものを使うので持たない。`at` はまとめる先がないときの覚え書きに書く）
    MoreClicks {
        button: Button,
        clicks: usize,
        at: [f64; 2],
    },
    /// ドラッグ
    Drag { from: Target, to: Target },
    /// ホイール（行の数。縦は正が下へ、横は正が右へ）
    Wheel {
        at: [f64; 2],
        axis: Axis,
        lines: f64,
    },
    /// ウインドウの大きさ
    Resize([u32; 2]),
    /// ウインドウが前から外れた・戻った
    Window(WindowChange),
}

/// まとめた手順のもとと、その最初と最後の入力の時刻
struct Run {
    body: Body,
    first_ms: u64,
    last_ms: u64,
}

/// 手順のもとか覚え書き
enum Part {
    Run(Run),
    Note(String),
}

/// 手順（`after` はまだ 0）か覚え書き
enum Placed {
    Step {
        step: Step,
        /// 再生器が手順の最後の入力のあと、`after` の前に進める時計（ms）
        lead: u64,
        first_ms: u64,
        last_ms: u64,
    },
    Note(String),
}

/// 手順のもとから作ったもの
enum Made {
    Step {
        step: Step,
        lead: u64,
        /// 手順の前に置く覚え書き（ホイールを目盛りに丸めたこと）
        note: Option<String>,
    },
    /// 手順にできなかった（何をしたかの説明）
    Unplayable(String),
}

/// 入力 1 つを、手順のもと（`Ok(Some)`）・何もしない入力（`Ok(None)`。空の確定）・手順にできない入力（`Err` に
/// 何をしたかの説明）にする
fn body_of(input: &Input) -> Result<Option<Body>, String> {
    match input {
        Input::Key(press) => key_body(press).map(Some),
        Input::Text(text) => Ok(TypedText::new(text.clone()).map(Body::Text)),
        Input::Click(click) => click_body(click).map(Some),
        Input::Wheel(wheel) => wheel_body(wheel).map(Some),
        Input::Resize(size) => match check_size("resize", *size) {
            Ok(()) => Ok(Some(Body::Resize(*size))),
            Err(error) => Err(error),
        },
        Input::Window(change) => Ok(Some(Body::Window(*change))),
        Input::Unplayable(what) => Err(what.clone()),
    }
}

/// 打鍵（決まりの 4・5）
fn key_body(press: &Press) -> Result<Body, String> {
    if let Some(written) = notation(press) {
        return Ok(Body::Keys {
            per_os: is_per_os(press),
            written,
        });
    }
    if let Press::Key(key) = press
        && key
            .modifiers
            .iter()
            .all(|modifier| *modifier == Modifier::Shift)
        && let Some(typed) = &key.key_char
    {
        // US 配列でない配列（JIS など）で打った ASCII の文字は、US 配列でその文字を打つキーとして書く（物理のキーは
        // 変わるが、打たれる文字は同じ）
        if let Some(written) = typed_ascii(typed) {
            return Ok(Body::Keys {
                per_os: false,
                written,
            });
        }
        if !typed.is_ascii()
            && let Some(text) = TypedText::new(typed.clone())
        {
            return Ok(Body::Text(text));
        }
    }
    Err(format!("key {}", press_name(press)))
}

/// 打たれた文字が ASCII の印字できる 1 文字なら、それを打つキーの書き方（`<` は `<lt>`）
fn typed_ascii(typed: &str) -> Option<String> {
    let mut chars = typed.chars();
    match (chars.next(), chars.next()) {
        (Some('<'), None) => Some("<lt>".to_string()),
        (Some(c), None) if c.is_ascii_graphic() => Some(c.to_string()),
        _ => None,
    }
}

/// OS で違うキー（Ctrl・Super が付く。修飾キーだけの打鍵も）か
fn is_per_os(press: &Press) -> bool {
    let os_specific = |modifier: &Modifier| matches!(modifier, Modifier::Control | Modifier::Super);
    match press {
        Press::Key(key) => key.modifiers.iter().any(os_specific),
        Press::ModifierTap(modifier) => os_specific(modifier),
    }
}

/// 覚え書きに書く打鍵の名前（`ctrl-alt-f13`。GPUI の書き方に近い形）
fn press_name(press: &Press) -> String {
    match press {
        Press::ModifierTap(modifier) => format!("{} alone", modifier_name(*modifier)),
        Press::Key(key) => {
            let mut name = String::new();
            for modifier in &key.modifiers {
                name.push_str(modifier_name(*modifier));
                name.push('-');
            }
            name.push_str(&key.key);
            name
        }
    }
}

/// 修飾キーの名前（覚え書き用）
fn modifier_name(modifier: Modifier) -> &'static str {
    match modifier {
        Modifier::Control => "ctrl",
        Modifier::Shift => "shift",
        Modifier::Alt => "alt",
        Modifier::Super => "super",
    }
}

/// ホイールの向きの名前（覚え書き用）
fn wheel_name(axis: Axis) -> &'static str {
    match axis {
        Axis::Vertical => "wheel",
        Axis::Sideways => "wheel sideways",
    }
}

/// ボタンの名前（覚え書き用）
fn button_name(button: Button) -> &'static str {
    match button {
        Button::Left => "left",
        Button::Right => "right",
        Button::Middle => "middle",
    }
}

/// クリックとドラッグ（決まりの 6・7。続けて押した 2 回目からをまとめるのは [`push_body`]）
fn click_body(click: &Click) -> Result<Body, String> {
    if !click.modifiers.is_empty() {
        let names: Vec<&str> = click.modifiers.iter().map(|m| modifier_name(*m)).collect();
        return Err(click_note(click, &format!("with {}", names.join("-"))));
    }
    if let Some(end) = &click.drag {
        return drag_body(click, end);
    }
    if click.count > 1 {
        return Ok(Body::MoreClicks {
            button: click.button,
            clicks: click.count,
            at: click.at,
        });
    }
    match &click.target {
        None => Err(click_note(click, "outside the text")),
        Some(target) if !is_readable_target(target) => {
            Err(click_note(click, "no name for the place"))
        }
        Some(target) => Ok(Body::Click {
            target: target.clone(),
            button: click.button,
            clicks: 1,
        }),
    }
}

/// ドラッグ（決まりの 7）
fn drag_body(click: &Click, end: &DragEnd) -> Result<Body, String> {
    let why = if click.button != Button::Left {
        Some(format!("with the {} button", button_name(click.button)))
    } else if click.count != 1 {
        Some(format!("after {} clicks in a row", click.count))
    } else {
        let named = |target: &Option<Target>| {
            target
                .as_ref()
                .filter(|target| is_readable_target(target))
                .cloned()
        };
        match (named(&click.target), named(&end.target)) {
            (Some(from), Some(to)) => return Ok(Body::Drag { from, to }),
            (None, _) => Some("from no named place".to_string()),
            (Some(_), None) => Some("to no named place".to_string()),
        }
    };
    Err(format!(
        "drag {} from [{:.0}, {:.0}] to [{:.0}, {:.0}] ({})",
        button_name(click.button),
        click.at[0],
        click.at[1],
        end.at[0],
        end.at[1],
        why.unwrap_or_default()
    ))
}

/// 手順にできなかったクリックの覚え書き
fn click_note(click: &Click, why: &str) -> String {
    format!(
        "click {} at [{:.0}, {:.0}] ({why})",
        button_name(click.button),
        click.at[0],
        click.at[1]
    )
}

/// ホイール（決まりの 8。目盛りに直すのはまとめたあと）
fn wheel_body(wheel: &Wheel) -> Result<Body, String> {
    let lines = match wheel.amount {
        WheelAmount::Lines(lines) => lines,
        WheelAmount::Pixels {
            pixels,
            line_height,
        } if line_height > 0.0 => pixels / line_height,
        WheelAmount::Pixels { pixels, .. } => {
            return Err(format!(
                "{} by {pixels} pixels (no line height)",
                wheel_name(wheel.axis)
            ));
        }
    };
    if !lines.is_finite()
        || lines.abs() < f64::EPSILON
        || !wheel.at.iter().all(|side| side.is_finite())
    {
        return Err(format!("{} by {lines} lines", wheel_name(wheel.axis)));
    }
    Ok(Body::Wheel {
        at: wheel.at,
        axis: wheel.axis,
        lines,
    })
}

/// 手順のもとを、前のもとにまとめるか、新しく足す（決まりの 1・6・8。覚え書きのあとはまとめない）。続けて押した
/// クリックの 2 回目からは、間によらず前のクリックにまとめる（OS が続けて押したと数えたもの）。まとめる先がなければ
/// `Err` に覚え書きの文
fn push_body(
    parts: &mut Vec<Part>,
    body: Body,
    at_ms: u64,
    merge_gap_ms: u64,
) -> Result<(), String> {
    if let Body::MoreClicks {
        button,
        clicks,
        at: [x, y],
    } = &body
    {
        return match parts.last_mut() {
            Some(Part::Run(Run {
                body:
                    Body::Click {
                        button: before,
                        clicks: counted,
                        ..
                    },
                last_ms,
                ..
            })) if before == button && *counted + 1 == *clicks => {
                *counted = *clicks;
                *last_ms = at_ms;
                Ok(())
            }
            _ => Err(format!(
                "click {} at [{x:.0}, {y:.0}] ({clicks} clicks in a row without the click before)",
                button_name(*button),
            )),
        };
    }
    if let Some(Part::Run(run)) = parts.last_mut()
        && at_ms.saturating_sub(run.last_ms) <= merge_gap_ms
        && merge(&mut run.body, &body)
    {
        run.last_ms = at_ms;
        return Ok(());
    }
    parts.push(Part::Run(Run {
        body,
        first_ms: at_ms,
        last_ms: at_ms,
    }));
    Ok(())
}

/// `next` を `run` にまとめられればまとめて `true`（同じ種類のキー・同じ向きのホイール・大きさの変化）
fn merge(run: &mut Body, next: &Body) -> bool {
    match (run, next) {
        (
            Body::Keys { per_os, written },
            Body::Keys {
                per_os: next_per_os,
                written: next_written,
            },
        ) if *per_os == *next_per_os => {
            written.push_str(next_written);
            true
        }
        // 回している間にマウスが少し動いても（トラックパッドでは動きやすい）、最初の座標で回したことにする
        (
            Body::Wheel { lines, axis, .. },
            Body::Wheel {
                lines: next_lines,
                axis: next_axis,
                ..
            },
        ) if axis == next_axis && (*lines > 0.0) == (*next_lines > 0.0) => {
            *lines += next_lines;
            true
        }
        // 縁をつかんで動かしている間の大きさは、最後の大きさだけを残す
        (Body::Resize(size), Body::Resize(next_size)) => {
            *size = *next_size;
            true
        }
        _ => false,
    }
}

/// 手順のもとを手順にする（`after` はあとで決める）
fn step_of(body: Body, os: Os) -> Made {
    let made = |step, lead| Made::Step {
        step,
        lead,
        note: None,
    };
    match body {
        Body::Keys { per_os, written } => match KeyText::parse(written) {
            Ok(text) => {
                let keys = match (per_os, os) {
                    (false, _) => Keys::Shared(text),
                    (true, Os::Linux) => Keys::PerOs {
                        linux: Some(text),
                        mac: None,
                    },
                    (true, Os::Mac) => Keys::PerOs {
                        linux: None,
                        mac: Some(text),
                    },
                };
                made(
                    Step::Keys {
                        keys,
                        repeat: 1,
                        after_ms: 0,
                    },
                    STROKE_GAP_MS,
                )
            }
            // 書き方は読み直して確かめたものだけなので、ここへは来ない
            Err(error) => Made::Unplayable(format!("keys ({error})")),
        },
        Body::Text(text) => made(Step::Text { text, after_ms: 0 }, STROKE_GAP_MS),
        Body::Click {
            target,
            button,
            clicks,
        } => made(
            Step::Click {
                target,
                button,
                clicks,
                after_ms: 0,
            },
            0,
        ),
        // まとめる先がなければ、畳むときに覚え書きにしている（[`push_body`]）ので、ここへは来ない
        Body::MoreClicks { button, at, .. } => Made::Unplayable(format!(
            "click {} at [{:.0}, {:.0}] (clicks in a row)",
            button_name(button),
            at[0],
            at[1]
        )),
        Body::Drag { from, to } => made(
            Step::Drag {
                from,
                to,
                after_ms: 0,
            },
            0,
        ),
        Body::Window(change) => made(
            Step::Window {
                change,
                after_ms: 0,
            },
            0,
        ),
        Body::Wheel { at, axis, lines } => wheel_step(at, axis, lines),
        Body::Resize(size) => made(Step::Resize { size, after_ms: 0 }, 0),
    }
}

/// ホイールのもとを、行の数を目盛りに直した手順にする（決まりの 8）
fn wheel_step(at: [f64; 2], axis: Axis, lines: f64) -> Made {
    let turned = lines / f64::from(WHEEL_LINES);
    let rounded = turned.round();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "丸めて i32 に収めてから変える（それを超えて回すことはない）"
    )]
    let notches = rounded.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    if notches == 0 {
        return Made::Unplayable(format!(
            "{} by {turned:.2} notches (less than half a notch)",
            wheel_name(axis)
        ));
    }
    let note = ((turned - rounded).abs() > 1e-9).then(|| {
        let turned_how = match axis {
            Axis::Vertical => "",
            Axis::Sideways => " sideways",
        };
        format!("the wheel turned{turned_how} {turned:.2} notches; the scene turns {notches}")
    });
    Made::Step {
        step: Step::Wheel {
            notches,
            axis,
            at: Some(at),
            after_ms: 0,
        },
        lead: 0,
        note,
    }
}

/// 手順の `after` を書き換える
fn set_after(step: &mut Step, after: u64) {
    match step {
        Step::Keys { after_ms, .. }
        | Step::Text { after_ms, .. }
        | Step::Preedit { after_ms, .. }
        | Step::Commit { after_ms, .. }
        | Step::Click { after_ms, .. }
        | Step::Drag { after_ms, .. }
        | Step::Move { after_ms, .. }
        | Step::Wheel { after_ms, .. }
        | Step::Window { after_ms, .. }
        | Step::Resize { after_ms, .. }
        | Step::Copy { after_ms, .. } => *after_ms = after,
        Step::Wait(_)
        | Step::Shot(_)
        | Step::Log(_)
        | Step::NoLog(_)
        | Step::WaitLog { .. }
        | Step::AllowLog(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{KeyPress, parse};
    use crate::scene::{self, Scene};
    use crate::write::{SceneDraft, write};

    /// 書き方の 1 打鍵目を GPUI の形にする
    fn press(written: &str) -> Press {
        parse(written).unwrap()[0].press()
    }

    /// 時刻と入力の組から、記録した入力の列を作る
    fn inputs(list: Vec<(u64, Input)>) -> Vec<RecordedInput> {
        list.into_iter()
            .map(|(at_ms, input)| RecordedInput { at_ms, input })
            .collect()
    }

    /// 書き方を 1 打鍵ずつの入力にする（`at_ms` から `every_ms` おきに）
    fn typed(written: &str, at_ms: u64, every_ms: u64) -> Vec<(u64, Input)> {
        parse(written)
            .unwrap()
            .iter()
            .zip(0..)
            .map(|(stroke, index)| (at_ms + index * every_ms, Input::Key(stroke.press())))
            .collect()
    }

    fn linux() -> FoldRules {
        FoldRules::new(Os::Linux)
    }

    fn keys_step(written: &str, after_ms: u64) -> Entry {
        Entry::Step(Step::Keys {
            keys: Keys::Shared(KeyText::parse(written.to_string()).unwrap()),
            repeat: 1,
            after_ms,
        })
    }

    fn per_os_step(os: Os, written: &str, after_ms: u64) -> Entry {
        let text = Some(KeyText::parse(written.to_string()).unwrap());
        let keys = match os {
            Os::Linux => Keys::PerOs {
                linux: text,
                mac: None,
            },
            Os::Mac => Keys::PerOs {
                linux: None,
                mac: text,
            },
        };
        Entry::Step(Step::Keys {
            keys,
            repeat: 1,
            after_ms,
        })
    }

    fn text_step(text: &str, after_ms: u64) -> Entry {
        Entry::Step(Step::Text {
            text: TypedText::new(text.to_string()).unwrap(),
            after_ms,
        })
    }

    fn note(text: &str) -> Entry {
        Entry::Note(text.to_string())
    }

    fn click(target: Option<Target>) -> Click {
        Click {
            at: [412.0, 96.4],
            target,
            button: Button::Left,
            count: 1,
            modifiers: Vec::new(),
            drag: None,
        }
    }

    fn on_line(line: usize, column: usize) -> Target {
        Target::Line { line, column }
    }

    fn wheel(at: [f64; 2], amount: WheelAmount) -> Input {
        Input::Wheel(Wheel {
            at,
            axis: Axis::Vertical,
            amount,
        })
    }

    fn sideways(at: [f64; 2], amount: WheelAmount) -> Input {
        Input::Wheel(Wheel {
            at,
            axis: Axis::Sideways,
            amount,
        })
    }

    fn click_step(target: Target, clicks: usize, after_ms: u64) -> Entry {
        Entry::Step(Step::Click {
            target,
            button: Button::Left,
            clicks,
            after_ms,
        })
    }

    fn drag_to(target: Option<Target>) -> DragEnd {
        DragEnd {
            at: [500.0, 120.0],
            target,
        }
    }

    #[test]
    fn an_empty_recording_folds_to_nothing() {
        let folded = fold(&[], Stop::At { at_ms: 1000 }, &linux());
        assert_eq!(folded.entries, Vec::new());
        assert_eq!((folded.steps(), folded.unplayable), (0, 0));
        let folded = fold(&[], Stop::ByInputs { from: 0 }, &linux());
        assert_eq!(folded.entries, Vec::new());
    }

    /// 決まりの 1: 続けて打ったキーは 1 つの手順に。間が長い・種類が違うと分ける
    #[test]
    fn keys_typed_in_a_row_become_one_step() {
        let mut list = typed("dd", 0, 150);
        list.extend(typed("j", 451, 0));
        let folded = fold(&inputs(list), Stop::At { at_ms: 2000 }, &linux());
        assert_eq!(
            folded.entries,
            vec![keys_step("dd", 301 - 30), keys_step("j", 2000 - 451 - 30)]
        );

        // どの OS でも同じキーと、OS ごとのキーはまとめない
        let mut list = typed("a", 0, 0);
        list.extend(typed("<C-o>", 10, 0));
        list.extend(typed("b", 20, 0));
        let folded = fold(&inputs(list), Stop::At { at_ms: 20 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                keys_step("a", 0),
                per_os_step(Os::Linux, "<C-o>", 0),
                keys_step("b", 0)
            ]
        );
    }

    /// 決まりの 2: 手順を切ると、前の手順に `after = 間 − 先立つ時計` を書く（既定の 300 にしない）
    #[test]
    fn a_long_gap_cuts_the_step_and_sets_after() {
        let mut list = typed("i", 0, 0);
        list.push((400, Input::Text("日本語".to_string())));
        list.push((1000, Input::Click(click(Some(on_line(2, 3))))));
        list.extend(typed("<Esc>", 1700, 0));
        let folded = fold(&inputs(list), Stop::At { at_ms: 1710 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                keys_step("i", 400 - 30),
                text_step("日本語", 600 - 30),
                click_step(on_line(2, 3), 1, 700),
                // 先立つ時計より短い間は 0（再生では 30 ms になる）
                keys_step("<Esc>", 0),
            ]
        );
        // 既定の 300 ms と同じ間でなければ、書いた場面に `after` が出る
        let mut draft = SceneDraft::from(Scene::new("recorded".to_string()));
        draft.entries = folded.entries;
        assert!(write(&draft).contains("after = 370\n"));
    }

    /// 決まりの 3: 上限を超える間は切り詰め、本当の間を覚え書きに残す（止めるまでの間も）
    #[test]
    fn gaps_longer_than_the_longest_wait_are_shortened_with_a_note() {
        let mut list = typed("a", 0, 0);
        list.push((60_000, Input::Resize([800, 600])));
        let folded = fold(&inputs(list), Stop::At { at_ms: 70_000 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                keys_step("a", 5000 - 30),
                note("waited 60000 ms here; the scene waits 5000 ms"),
                Entry::Step(Step::Resize {
                    size: [800, 600],
                    after_ms: 5000,
                }),
                note("waited 10000 ms here; the scene waits 5000 ms"),
            ]
        );
        assert_eq!(folded.unplayable, 0);
    }

    /// 決まりの 4: Ctrl・Super の付く打鍵（修飾キーだけの打鍵も）は記録した OS のキーに。Shift・Alt はどの OS でも同じ
    #[test]
    fn shortcuts_go_to_the_recorded_os() {
        for os in [Os::Linux, Os::Mac] {
            let mut list = typed("<C-S-p>", 0, 0);
            list.extend(typed("<D-s><Ctrl>", 1000, 10));
            list.extend(typed("<A-x><S-Tab>G<Shift>", 2000, 10));
            let folded = fold(&inputs(list), Stop::At { at_ms: 3000 }, &FoldRules::new(os));
            assert_eq!(
                folded.entries,
                vec![
                    per_os_step(os, "<C-S-p>", 970),
                    per_os_step(os, "<D-s><Ctrl>", 1000 - 10 - 30),
                    keys_step("<A-x><S-Tab>G<Shift>", 1000 - 30 - 30),
                ]
            );
        }
    }

    /// 決まりの 5: 書けない打鍵は、ASCII の文字を打ったなら US 配列でその文字を打つキー、ASCII でない文字なら
    /// `text`、ほかは覚え書き
    #[test]
    fn keys_that_cannot_be_written() {
        let typed_char = |modifiers: Vec<Modifier>, key: &str, key_char: Option<&str>| {
            Input::Key(Press::Key(KeyPress {
                modifiers,
                key: key.to_string(),
                key_char: key_char.map(str::to_string),
            }))
        };
        let list = vec![
            (0, typed_char(Vec::new(), "é", Some("é"))),
            (1000, typed_char(vec![Modifier::Shift], "é", Some("É"))),
            (2000, typed_char(Vec::new(), "f13", None)),
            (3000, typed_char(vec![Modifier::Control], "é", None)),
            // JIS 配列などで打った記号（US 配列で打った形と違う: Shift と `2` で `"`、Shift と `;` で `+`）
            (4000, typed_char(vec![Modifier::Shift], "2", Some("\""))),
            (4100, typed_char(vec![Modifier::Shift], ";", Some("+"))),
            (4200, typed_char(Vec::new(), "intlbackslash", Some("<"))),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 5000 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                text_step("é", 970),
                text_step("É", 4000 - 1000 - 30),
                note("not recorded: key f13"),
                note("not recorded: key ctrl-é"),
                keys_step("\"+<lt>", 5000 - 4200 - 30),
            ]
        );
        assert_eq!((folded.steps(), folded.unplayable), (3, 2));
    }

    /// 決まりの 6: 押す所に直せた 1 回のクリックだけを手順に。ほかは座標つきの覚え書き
    #[test]
    fn only_plain_clicks_on_a_named_place_become_steps() {
        let cell = Some(Target::Cell("B3".to_string()));
        let list = vec![
            (0, Input::Click(click(Some(on_line(2, 1))))),
            (
                100,
                Input::Click(Click {
                    button: Button::Right,
                    ..click(cell)
                }),
            ),
            (200, Input::Click(click(None))),
            (
                500,
                Input::Click(Click {
                    modifiers: vec![Modifier::Control, Modifier::Shift],
                    ..click(Some(on_line(2, 1)))
                }),
            ),
            (
                600,
                Input::Click(click(Some(Target::Cell("b3".to_string())))),
            ),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 700 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                click_step(on_line(2, 1), 1, 100),
                Entry::Step(Step::Click {
                    target: Target::Cell("B3".to_string()),
                    button: Button::Right,
                    clicks: 1,
                    after_ms: 600,
                }),
                note("not recorded: click left at [412, 96] (outside the text)"),
                note("not recorded: click left at [412, 96] (with ctrl-shift)"),
                note("not recorded: click left at [412, 96] (no name for the place)"),
            ]
        );
        assert_eq!(folded.unplayable, 3);
    }

    /// 決まりの 6: 続けて押した 2 回目・3 回目は、間によらず 1 回目の手順にまとめて `clicks` を増やす（押す所は
    /// 1 回目のもの）。ボタンが違う・まとめる先がない 2 回目は覚え書き
    #[test]
    fn clicks_in_a_row_become_one_step() {
        let list = vec![
            (0, Input::Click(click(Some(on_line(2, 1))))),
            // まとめる間（150 ms）より長くても、OS が続けて押したと数えたものはまとめる
            (
                400,
                Input::Click(Click {
                    count: 2,
                    ..click(Some(on_line(2, 2)))
                }),
            ),
            (
                600,
                Input::Click(Click {
                    count: 3,
                    ..click(None)
                }),
            ),
            (2000, Input::Click(click(Some(on_line(3, 1))))),
            (
                2100,
                Input::Click(Click {
                    count: 2,
                    button: Button::Right,
                    ..click(Some(on_line(3, 1)))
                }),
            ),
            (
                3000,
                Input::Click(Click {
                    count: 2,
                    ..click(Some(on_line(4, 1)))
                }),
            ),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 3500 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                click_step(on_line(2, 1), 3, 2000 - 600),
                click_step(on_line(3, 1), 1, 1500),
                note(
                    "not recorded: click right at [412, 96] (2 clicks in a row without the click before)"
                ),
                note(
                    "not recorded: click left at [412, 96] (2 clicks in a row without the click before)"
                ),
            ]
        );
        assert_eq!(folded.unplayable, 2);
    }

    /// 決まりの 7: 左ボタンで押して動かして離したもので、両端が押す所の名前に直せたものは手順 `drag` に。ほかは
    /// 押した所と離した所の座標つきの覚え書き
    #[test]
    fn drags_between_named_places_become_drag_steps() {
        let cell = |name: &str| Some(Target::Cell(name.to_string()));
        let list = vec![
            (
                0,
                Input::Click(Click {
                    drag: Some(drag_to(Some(on_line(3, 5)))),
                    ..click(Some(on_line(1, 2)))
                }),
            ),
            (
                500,
                Input::Click(Click {
                    drag: Some(drag_to(cell("C4"))),
                    ..click(cell("A1"))
                }),
            ),
            (
                1000,
                Input::Click(Click {
                    drag: Some(drag_to(None)),
                    ..click(Some(on_line(1, 2)))
                }),
            ),
            (
                1100,
                Input::Click(Click {
                    drag: Some(drag_to(Some(on_line(3, 5)))),
                    ..click(None)
                }),
            ),
            (
                1200,
                Input::Click(Click {
                    drag: Some(drag_to(Some(on_line(3, 5)))),
                    button: Button::Right,
                    ..click(Some(on_line(1, 2)))
                }),
            ),
            (
                1300,
                Input::Click(Click {
                    drag: Some(drag_to(Some(on_line(3, 5)))),
                    count: 2,
                    ..click(Some(on_line(1, 2)))
                }),
            ),
            (
                1400,
                Input::Click(Click {
                    drag: Some(drag_to(Some(on_line(3, 5)))),
                    modifiers: vec![Modifier::Alt],
                    ..click(Some(on_line(1, 2)))
                }),
            ),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 1500 }, &linux());
        let drag_step = |from, to, after_ms| Entry::Step(Step::Drag { from, to, after_ms });
        assert_eq!(
            folded.entries,
            vec![
                drag_step(on_line(1, 2), on_line(3, 5), 500),
                drag_step(
                    Target::Cell("A1".to_string()),
                    Target::Cell("C4".to_string()),
                    1000
                ),
                note("not recorded: drag left from [412, 96] to [500, 120] (to no named place)"),
                note("not recorded: drag left from [412, 96] to [500, 120] (from no named place)"),
                note(
                    "not recorded: drag right from [412, 96] to [500, 120] (with the right button)"
                ),
                note(
                    "not recorded: drag left from [412, 96] to [500, 120] (after 2 clicks in a row)"
                ),
                note("not recorded: click left at [412, 96] (with alt)"),
            ]
        );
        assert_eq!(folded.unplayable, 5);
    }

    /// 決まりの 8: 横のホイールは手順 `wheel_sideways` に。縦と横はまとめない（向きが同じ横どうしはまとめる）
    #[test]
    fn sideways_wheels_become_wheel_sideways_steps() {
        let at = [640.0, 20.0];
        let list = vec![
            (0, sideways(at, WheelAmount::Lines(3.0))),
            (50, sideways(at, WheelAmount::Lines(3.0))),
            (100, wheel(at, WheelAmount::Lines(3.0))),
            (150, sideways(at, WheelAmount::Lines(-3.0))),
            // ピクセル: -90 / 20 = -4.5 行 = -1.5 目盛り → -2
            (
                1000,
                sideways(
                    at,
                    WheelAmount::Pixels {
                        pixels: -90.0,
                        line_height: 20.0,
                    },
                ),
            ),
            (2000, sideways(at, WheelAmount::Lines(1.0))),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 2500 }, &linux());
        let wheel_step = |notches, axis, after_ms| {
            Entry::Step(Step::Wheel {
                notches,
                axis,
                at: Some(at),
                after_ms,
            })
        };
        assert_eq!(
            folded.entries,
            vec![
                wheel_step(2, Axis::Sideways, 50),
                wheel_step(1, Axis::Vertical, 50),
                wheel_step(-1, Axis::Sideways, 850),
                note("the wheel turned sideways -1.50 notches; the scene turns -2"),
                wheel_step(-2, Axis::Sideways, 1500),
                note("not recorded: wheel sideways by 0.33 notches (less than half a notch)"),
            ]
        );
        assert_eq!(folded.unplayable, 1);
    }

    /// 決まりの 9: ウインドウが前から外れた・戻ったは手順 `window` に。今の状態と同じにする変化は落とす（記録は
    /// 前にある状態で始まる）
    #[test]
    fn window_changes_become_window_steps() {
        let mut list = vec![
            (0, Input::Window(WindowChange::Activate)),
            (100, Input::Window(WindowChange::Deactivate)),
            (200, Input::Window(WindowChange::Deactivate)),
            (1500, Input::Window(WindowChange::Activate)),
        ];
        list.extend(typed("j", 1600, 0));
        let folded = fold(&inputs(list), Stop::At { at_ms: 2000 }, &linux());
        let window_step = |change, after_ms| Entry::Step(Step::Window { change, after_ms });
        assert_eq!(
            folded.entries,
            vec![
                window_step(WindowChange::Deactivate, 1400),
                window_step(WindowChange::Activate, 100),
                keys_step("j", 400 - 30),
            ]
        );
        assert_eq!((folded.steps(), folded.unplayable), (3, 0));
        let mut draft = SceneDraft::from(Scene::new("recorded".to_string()));
        draft.entries = folded.entries;
        assert!(scene::parse(&write(&draft)).is_ok());
    }

    /// 決まりの 8: ホイールは同じ所・同じ向きでまとめて目盛りに直す。ピクセルは行の高さで割り、丸めたら覚え書き
    #[test]
    fn wheels_become_notches() {
        let at = [640.0, 400.0];
        let list = vec![
            (0, wheel(at, WheelAmount::Lines(3.0))),
            (100, wheel(at, WheelAmount::Lines(3.0))),
            // 向きが変わると分ける
            (200, wheel(at, WheelAmount::Lines(-3.0))),
            // 回している間にマウスが動いても、最初の座標でまとめる
            (300, wheel([10.0, 10.0], WheelAmount::Lines(-3.0))),
            // ピクセル: 100 / 20 = 5 行 = 1.67 目盛り → 2
            (
                1000,
                wheel(
                    at,
                    WheelAmount::Pixels {
                        pixels: 100.0,
                        line_height: 20.0,
                    },
                ),
            ),
            // 半目盛りに満たない
            (2000, wheel(at, WheelAmount::Lines(1.0))),
            (3000, wheel(at, WheelAmount::Lines(0.0))),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 3500 }, &linux());
        let wheel_step = |notches, at, after_ms| {
            Entry::Step(Step::Wheel {
                notches,
                axis: Axis::Vertical,
                at: Some(at),
                after_ms,
            })
        };
        assert_eq!(
            folded.entries,
            vec![
                wheel_step(2, at, 100),
                wheel_step(-2, at, 700),
                note("the wheel turned 1.67 notches; the scene turns 2"),
                wheel_step(2, at, 2500),
                note("not recorded: wheel by 0.33 notches (less than half a notch)"),
                note("not recorded: wheel by 0 lines"),
            ]
        );
        assert_eq!(folded.unplayable, 2);
    }

    /// 続けて変えたウインドウの大きさは、最後の大きさだけを残す（間が長ければ分ける）
    #[test]
    fn resizes_in_a_row_keep_the_last_size() {
        let list = vec![
            (0, Input::Resize([800, 600])),
            (50, Input::Resize([810, 600])),
            (100, Input::Resize([820, 610])),
            (1000, Input::Resize([900, 700])),
        ];
        let folded = fold(&inputs(list), Stop::At { at_ms: 1500 }, &linux());
        let resize = |size, after_ms| Entry::Step(Step::Resize { size, after_ms });
        assert_eq!(
            folded.entries,
            vec![resize([820, 610], 900), resize([900, 700], 500)]
        );
    }

    /// 決まりの 10: 止めるための入力（パレットを開いたキーから Enter まで）は落とし、その最初の入力の時刻で終わる
    #[test]
    fn inputs_that_stop_the_recording_are_dropped() {
        let mut list = typed("x", 0, 0);
        list.extend(typed("<C-S-p>stop<CR>", 2000, 50));
        let list = inputs(list);
        let folded = fold(&list, Stop::ByInputs { from: 1 }, &linux());
        assert_eq!(folded.entries, vec![keys_step("x", 2000 - 30)]);
        // 止めるための入力がない（印を押した）なら、全部が手順になる
        let folded = fold(&list, Stop::ByInputs { from: list.len() }, &linux());
        assert_eq!(folded.steps(), 3);
    }

    /// 手順にできない入力は、その場所に覚え書きを残す。覚え書きをまたいでまとめず、時間は次の手順まで持つ
    #[test]
    fn unplayable_inputs_leave_notes_in_place() {
        let mut list = typed("a", 0, 0);
        list.push((50, Input::Unplayable("focus left the window".to_string())));
        list.extend(typed("b", 100, 0));
        list.push((200, Input::Resize([0, 600])));
        list.push((300, Input::Text(String::new())));
        let folded = fold(&inputs(list), Stop::At { at_ms: 400 }, &linux());
        assert_eq!(
            folded.entries,
            vec![
                keys_step("a", 100 - 30),
                note("not recorded: focus left the window"),
                keys_step("b", 400 - 100 - 30),
                note("not recorded: resize must not be zero: [0, 600]"),
            ]
        );
        assert_eq!(folded.unplayable, 2);
    }

    /// 記録した入力と畳んだ結果の `Debug` に、打った文字が出ない
    #[test]
    fn debug_shows_no_typed_text() {
        let list = inputs(vec![
            (0, Input::Key(press("q"))),
            (10, Input::Text("ひみつ".to_string())),
            (20, Input::Unplayable("ひみつ".to_string())),
        ]);
        let shown = format!(
            "{list:?} {:?}",
            fold(&list, Stop::At { at_ms: 30 }, &linux())
        );
        assert!(!shown.contains("ひみつ") && !shown.contains('q'), "{shown}");
        assert!(shown.contains("Text(<9 bytes>)"), "{shown}");
    }

    /// 畳んだ記録を書いた場面（読みやすさの見本）
    #[test]
    fn a_folded_recording_writes_as_a_scene() {
        let mut list = typed("i", 0, 0);
        list.push((800, Input::Text("日本語".to_string())));
        list.extend(typed("<Esc>:w<CR>", 1500, 100));
        list.push((2400, Input::Click(click(Some(on_line(2, 3))))));
        list.push((3000, wheel([640.0, 400.0], WheelAmount::Lines(-6.0))));
        list.push((3500, Input::Click(click(None))));
        list.extend(typed("<C-s>", 4000, 0));
        list.extend(typed("<C-S-p>stop<CR>", 12_000, 80));
        let list = inputs(list);
        let folded = fold(
            &list,
            Stop::ByInputs {
                from: list.len() - 6,
            },
            &linux(),
        );
        let mut scene = Scene::new("recorded".to_string());
        scene.open = vec!["note.md:1:1".to_string()];
        let mut draft = SceneDraft::from(scene);
        draft.notes = vec!["recorded on linux".to_string()];
        draft.entries = folded.entries;
        assert_eq!(
            write(&draft),
            "# recorded on linux\n\
             \n\
             about = \"recorded\"\n\
             open = [\"note.md:1:1\"]\n\
             \n\
             [[step]]\n\
             keys = \"i\"\n\
             after = 770\n\
             \n\
             [[step]]\n\
             text = \"日本語\"\n\
             after = 670\n\
             \n\
             [[step]]\n\
             keys = \"<Esc>:w<CR>\"\n\
             after = 570\n\
             \n\
             [[step]]\n\
             click = { on = \"editor\", line = 2, column = 3 }\n\
             after = 600\n\
             \n\
             [[step]]\n\
             wheel = -2\n\
             at = [640.0, 400.0]\n\
             after = 1000\n\
             \n\
             # not recorded: click left at [412, 96] (outside the text)\n\
             [[step]]\n\
             keys.linux = \"<C-s>\"\n\
             after = 4970\n\
             \n\
             # waited 8000 ms here; the scene waits 5000 ms\n"
        );
        assert_eq!(scene::parse(&write(&draft)).unwrap(), draft.read_back());
    }

    /// 再生器が場面を流したときの入力（再生器の `act` と同じ時計の進め方: 1 打鍵ごとに [`STROKE_GAP_MS`]、
    /// `text` は入れたあと [`STROKE_GAP_MS`]、ほかは進めず、手順の最後に `after`）
    #[derive(Debug, Clone, PartialEq)]
    enum Played {
        Key(Press),
        Text(String),
        /// ボタンの押下 1 つ（押す所・ボタン・続けて押した何回目か）
        Click(Target, Button, usize),
        Drag(Target, Target),
        /// ホイールの 1 目盛り（縦は正が下へ、横は正が右へ）
        Wheel(i32, Axis),
        Resize([u32; 2]),
        Window(WindowChange),
    }

    impl Played {
        /// 再生器がこの入力のあと、次の手順の前に進める時計
        fn lead(&self) -> u64 {
            match self {
                Self::Key(_) | Self::Text(_) => STROKE_GAP_MS,
                _ => 0,
            }
        }

        /// 1 つの手順にまとめたときに、再生器が続く入力との間に進める時計
        fn inside(&self, next: &Self) -> Option<u64> {
            match (self, next) {
                (Self::Key(_), Self::Key(_)) => Some(STROKE_GAP_MS),
                (Self::Wheel(_, axis), Self::Wheel(_, next_axis)) if axis == next_axis => Some(0),
                _ => None,
            }
        }

        /// `next` が、同じボタンで続けて押した次の押下か（間によらず 1 つの手順にまとめ、時計を進めずに続けて送る）
        fn continues(&self, next: &Self) -> bool {
            matches!(
                (self, next),
                (Self::Click(_, button, count), Self::Click(_, next_button, next_count))
                    if button == next_button && count + 1 == *next_count
            )
        }

        /// Ctrl・Super の付く打鍵か（修飾キーだけの打鍵も。畳み込みの判定を借りずに見る）
        fn is_per_os_key(&self) -> bool {
            let os_specific = [Modifier::Control, Modifier::Super];
            match self {
                Self::Key(Press::Key(key)) => key.modifiers.iter().any(|m| os_specific.contains(m)),
                Self::Key(Press::ModifierTap(modifier)) => os_specific.contains(modifier),
                _ => false,
            }
        }
    }

    /// 場面の手順を `os` で流したときの、入力と時刻の列・終わった時刻・途中で止まったか
    fn replay(steps: &[Step], os: Os) -> (Vec<(u64, Played)>, u64, bool) {
        let mut now = 0;
        let mut played = Vec::new();
        for step in steps {
            match step {
                Step::Keys {
                    keys,
                    repeat,
                    after_ms,
                } => {
                    let Ok(text) = keys.for_os(os) else {
                        return (played, now, true);
                    };
                    for _ in 0..*repeat {
                        for stroke in &text.keys {
                            played.push((now, Played::Key(stroke.press())));
                            now += STROKE_GAP_MS;
                        }
                    }
                    now += after_ms;
                }
                Step::Text { text, after_ms } => {
                    played.push((now, Played::Text(text.as_str().to_string())));
                    now += STROKE_GAP_MS + after_ms;
                }
                Step::Click {
                    target,
                    button,
                    clicks,
                    after_ms,
                } => {
                    for count in 1..=*clicks {
                        played.push((now, Played::Click(target.clone(), *button, count)));
                    }
                    now += after_ms;
                }
                Step::Drag { from, to, after_ms } => {
                    played.push((now, Played::Drag(from.clone(), to.clone())));
                    now += after_ms;
                }
                Step::Wheel {
                    notches,
                    axis,
                    after_ms,
                    ..
                } => {
                    for _ in 0..notches.unsigned_abs() {
                        played.push((now, Played::Wheel(notches.signum(), *axis)));
                    }
                    now += after_ms;
                }
                Step::Resize { size, after_ms } => {
                    played.push((now, Played::Resize(*size)));
                    now += after_ms;
                }
                Step::Window { change, after_ms } => {
                    played.push((now, Played::Window(*change)));
                    now += after_ms;
                }
                Step::Wait(ms) => now += ms,
                // 畳み込みは、ほかの手順を作らない（作れば入力の数が合わずに落ちる）
                _ => {}
            }
        }
        (played, now, false)
    }

    /// 観測した入力から求めた、再生器が送るはずの入力（観測した最初と最後の時刻つき）と、何か送る入力の数・何もしない
    /// 入力の数（行の数がちょうど目盛りになるホイールだけを作る前提）
    struct Expected {
        sent: Vec<(u64, u64, Played)>,
        /// 何か送る入力の数（続けて押したクリックの 2 回目のように、前の手順にまとまるものも数える）
        senders: usize,
        /// 何もしない入力の数（空の確定・今の状態と同じにするウインドウの変化）
        skipped: usize,
    }

    /// 観測したホイールの、再生器が送るはずの目盛り
    #[expect(
        clippy::cast_possible_truncation,
        reason = "作るホイールは、ちょうど数目盛りの量だけ"
    )]
    fn wheel_notches(wheel: &Wheel) -> Vec<Played> {
        let lines = match wheel.amount {
            WheelAmount::Lines(lines) => lines,
            WheelAmount::Pixels {
                pixels,
                line_height,
            } => pixels / line_height,
        };
        let notches = (lines / f64::from(WHEEL_LINES)) as i32;
        (0..notches.unsigned_abs())
            .map(|_| Played::Wheel(notches.signum(), wheel.axis))
            .collect()
    }

    /// 観測した入力のうち、再生器が送るはずのもの（畳み込みを借りずに、決まりから求める）
    fn expected(inputs: &[RecordedInput]) -> Expected {
        let mut out = Expected {
            sent: Vec::new(),
            senders: 0,
            skipped: 0,
        };
        // 続けて変えた大きさ（最後に足した大きさの番号と時刻）。手順にならない入力（空の文字）は素通りする
        let mut resizing: Option<(usize, u64)> = None;
        // 1 つ前に手順のもとになったクリック（押す所・ボタン・押した回数）。覚え書きになる入力があると切れる
        let mut clicking: Option<(Target, Button, usize)> = None;
        let mut window = WindowChange::Activate;
        for input in inputs {
            let at = input.at_ms;
            let sent: Vec<Played> = match &input.input {
                Input::Key(press) if notation(press).is_some() => vec![Played::Key(press.clone())],
                Input::Key(Press::Key(key))
                    if key.modifiers.iter().all(|m| *m == Modifier::Shift) =>
                {
                    match key.key_char.as_deref() {
                        Some(typed) if typed_ascii(typed).is_some() => {
                            let written = typed_ascii(typed).unwrap();
                            vec![Played::Key(press(&written))]
                        }
                        Some(typed) if !typed.is_ascii() => vec![Played::Text(typed.to_string())],
                        _ => Vec::new(),
                    }
                }
                Input::Text(text) if text.is_empty() => {
                    out.skipped += 1;
                    continue;
                }
                Input::Window(change) if *change == window => {
                    out.skipped += 1;
                    continue;
                }
                Input::Window(change) => {
                    window = *change;
                    vec![Played::Window(*change)]
                }
                Input::Text(text) => vec![Played::Text(text.clone())],
                Input::Click(click) if click.modifiers.is_empty() && click.drag.is_none() => {
                    match (&clicking, click.count, &click.target) {
                        (Some((target, button, count)), next, _)
                            if next > 1 && *button == click.button && count + 1 == next =>
                        {
                            let played = Played::Click(target.clone(), *button, next);
                            clicking = Some((target.clone(), *button, next));
                            resizing = None;
                            out.senders += 1;
                            out.sent.push((at, at, played));
                            continue;
                        }
                        (_, 1, Some(target)) => {
                            clicking = Some((target.clone(), click.button, 1));
                            resizing = None;
                            out.senders += 1;
                            out.sent
                                .push((at, at, Played::Click(target.clone(), click.button, 1)));
                            continue;
                        }
                        _ => Vec::new(),
                    }
                }
                Input::Click(Click {
                    target: Some(from),
                    button: Button::Left,
                    count: 1,
                    modifiers,
                    drag:
                        Some(DragEnd {
                            target: Some(to), ..
                        }),
                    ..
                }) if modifiers.is_empty() => vec![Played::Drag(from.clone(), to.clone())],
                Input::Wheel(wheel) => wheel_notches(wheel),
                Input::Resize(size) if check_size("resize", *size).is_ok() => {
                    clicking = None;
                    out.senders += 1;
                    if let Some((index, last)) = resizing
                        && at - last <= FoldRules::DEFAULT_MERGE_GAP_MS
                    {
                        out.sent[index] = (out.sent[index].0, at, Played::Resize(*size));
                        resizing = Some((index, at));
                        continue;
                    }
                    resizing = Some((out.sent.len(), at));
                    out.sent.push((at, at, Played::Resize(*size)));
                    continue;
                }
                _ => Vec::new(),
            };
            resizing = None;
            clicking = None;
            if !sent.is_empty() {
                out.senders += 1;
            }
            out.sent
                .extend(sent.into_iter().map(|played| (at, at, played)));
        }
        out
    }

    mod generated {
        use proptest::prelude::*;

        use super::*;

        /// 打鍵（書けるもの・`text` になるもの・覚え書きになるもの）
        fn key() -> impl Strategy<Value = Input> {
            let written = prop::sample::select(vec![
                "a", "G", ":", "<lt>", "<Esc>", "<CR>", "<Space>", "<Tab>", "<F5>", "<C-o>",
                "<C-S-p>", "<D-s>", "<A-x>", "<Shift>", "<Ctrl>", "<Super>",
            ])
            .prop_map(|written| Input::Key(press(written)));
            let odd = prop::sample::select(vec![
                (vec![], "é", Some("é")),
                (vec![Modifier::Shift], "é", Some("É")),
                (vec![], "f13", None),
                (vec![Modifier::Control], "é", None),
                (vec![Modifier::Shift], "2", Some("\"")),
                (vec![], "intlbackslash", Some("<")),
            ])
            .prop_map(|(modifiers, key, key_char)| {
                Input::Key(Press::Key(KeyPress {
                    modifiers,
                    key: key.to_string(),
                    key_char: key_char.map(str::to_string),
                }))
            });
            prop_oneof![6 => written, 1 => odd]
        }

        /// 打鍵のほかの入力（ホイールはちょうど目盛りになる量だけ）
        fn other() -> impl Strategy<Value = Input> {
            let text = prop::sample::select(vec!["日本語", "a\"b\\c", "改\n行", ""])
                .prop_map(|text| Input::Text(text.to_string()));
            let target = prop_oneof![
                Just(None),
                (1usize..4, 1usize..4)
                    .prop_map(|(line, column)| Some(Target::Line { line, column })),
                Just(Some(Target::Cell("B3".to_string()))),
            ];
            let button = prop::sample::select(vec![Button::Left, Button::Right, Button::Middle]);
            let drag = prop::option::weighted(
                0.2,
                prop_oneof![
                    Just(None),
                    (1usize..4, 1usize..4)
                        .prop_map(|(line, column)| Some(Target::Line { line, column })),
                    Just(Some(Target::Cell("C4".to_string()))),
                ]
                .prop_map(|target| DragEnd {
                    at: [300.0, 80.0],
                    target,
                }),
            );
            let click = (
                target,
                button,
                prop_oneof![3 => Just(1usize), 2 => Just(2usize), 1 => Just(3usize)],
                prop::bool::weighted(0.2),
                drag,
            )
                .prop_map(|(target, button, count, ctrl, drag)| {
                    Input::Click(Click {
                        at: [100.0, 50.0],
                        target,
                        button,
                        count,
                        modifiers: if ctrl {
                            vec![Modifier::Control]
                        } else {
                            Vec::new()
                        },
                        drag,
                    })
                });
            let at = prop::sample::select(vec![[640.0, 400.0], [100.5, 20.25]]);
            let axis = prop::sample::select(vec![Axis::Vertical, Axis::Sideways]);
            let wheel = (at, axis, prop_oneof![-3i32..0, 1i32..4], any::<bool>()).prop_map(
                |(at, axis, notches, pixels)| {
                    let lines = f64::from(notches) * f64::from(WHEEL_LINES);
                    let amount = if pixels {
                        WheelAmount::Pixels {
                            pixels: lines * 20.0,
                            line_height: 20.0,
                        }
                    } else {
                        WheelAmount::Lines(lines)
                    };
                    Input::Wheel(Wheel { at, axis, amount })
                },
            );
            let window =
                prop::sample::select(vec![WindowChange::Deactivate, WindowChange::Activate])
                    .prop_map(Input::Window);
            let resize = prop::sample::select(vec![[800, 600], [1280, 800], [0, 600]])
                .prop_map(Input::Resize);
            let unplayable = Just(Input::Unplayable("focus left the window".to_string()));
            prop_oneof![
                2 => text,
                3 => click,
                2 => wheel,
                1 => resize,
                1 => window,
                1 => unplayable,
            ]
        }

        /// 前の入力からの間（まとめる間の内・外・上限を超えるもの）
        fn gap() -> impl Strategy<Value = u64> {
            prop_oneof![
                3 => 0u64..200,
                2 => 0u64..2000,
                1 => 4000u64..9000,
            ]
        }

        /// 記録した入力の列と止めた所
        fn recording() -> impl Strategy<Value = (Vec<RecordedInput>, Stop)> {
            let one = (gap(), prop_oneof![3 => key(), 2 => other()]);
            (
                prop::collection::vec(one, 0..40),
                any::<bool>(),
                any::<prop::sample::Index>(),
                gap(),
            )
                .prop_map(|(list, by_inputs, from, last_gap)| {
                    let mut now = 1000;
                    let recorded: Vec<RecordedInput> = list
                        .into_iter()
                        .map(|(gap, input)| {
                            now += gap;
                            RecordedInput { at_ms: now, input }
                        })
                        .collect();
                    let stop = if by_inputs {
                        Stop::ByInputs {
                            from: from.index(recorded.len() + 1),
                        }
                    } else {
                        Stop::At {
                            at_ms: now + last_gap,
                        }
                    };
                    (recorded, stop)
                })
        }

        proptest! {
            // 既定の 2 倍（512 例）。既定の件数に掛けるので、`PROPTEST_CASES` で既定を変えると同じ倍率で変わる
            #![proptest_config(ProptestConfig::with_cases(ProptestConfig::default().cases.saturating_mul(2)))]

            /// 畳んで書いて読み直した場面を再生器の時計で流すと、観測した入力が同じ順に同じ中身で届き、間は
            /// 「まとめた手順の中なら再生器の打鍵の間、ほかは上限で切り詰めた本当の間（先立つ時計より短ければ
            /// 先立つ時計）」になる。もう一方の OS で流すと、Ctrl・Super の付く打鍵を送る前に止まる
            #[test]
            fn folded_scenes_replay_the_observed_inputs(
                (recorded, stop) in recording(),
                mac in any::<bool>(),
            ) {
                let os = if mac { Os::Mac } else { Os::Linux };
                let rules = FoldRules::new(os);
                let folded = fold(&recorded, stop, &rules);
                let mut draft = SceneDraft::from(Scene::new("recorded".to_string()));
                draft.entries = folded.entries.clone();
                let scene = scene::parse(&write(&draft)).unwrap();
                prop_assert_eq!(&scene, &draft.read_back());

                let (kept, end_ms) = match stop {
                    Stop::ByInputs { from } if from < recorded.len() => {
                        (&recorded[..from], recorded[from].at_ms)
                    }
                    Stop::ByInputs { .. } => {
                        (&recorded[..], recorded.last().map_or(0, |input| input.at_ms))
                    }
                    Stop::At { at_ms } => (&recorded[..], at_ms),
                };
                let want = expected(kept);
                let (played, finished, stopped) = replay(&scene.steps, os);
                let (senders, skipped, want) = (want.senders, want.skipped, want.sent);
                prop_assert!(!stopped);
                let want_inputs: Vec<&Played> = want.iter().map(|(_, _, input)| input).collect();
                let played_inputs: Vec<&Played> = played.iter().map(|(_, input)| input).collect();
                prop_assert_eq!(want_inputs, played_inputs);

                let longest = rules.longest_wait_ms;
                for (index, pair) in want.windows(2).enumerate() {
                    let ((_, last, input), (next_first, _, next)) = (&pair[0], &pair[1]);
                    let gap = next_first - last;
                    let replayed = played[index + 1].0 - played[index].0;
                    let cut = replayed == gap.min(longest).max(input.lead());
                    let merged = gap <= rules.merge_gap_ms && input.inside(next) == Some(replayed);
                    let continued = input.continues(next) && replayed == 0;
                    prop_assert!(
                        cut || merged || continued,
                        "input {} ({:?}): observed {} ms, replayed {} ms", index, input, gap, replayed
                    );
                }
                if let (Some((_, last, input)), Some((played_at, _))) = (want.last(), played.last()) {
                    prop_assert_eq!(
                        finished - played_at,
                        end_ms.saturating_sub(*last).min(longest).max(input.lead())
                    );
                }

                let other = if mac { Os::Linux } else { Os::Mac };
                let (elsewhere, _, _) = replay(&scene.steps, other);
                prop_assert!(elsewhere.iter().all(|(_, input)| !input.is_per_os_key()));

                prop_assert_eq!(folded.unplayable, kept.len() - skipped - senders);
            }
        }
    }
}
