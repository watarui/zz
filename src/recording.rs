//! 入力の記録で、記録している間の入力を貯める所（[`Recorder`]。アプリに 1 つの GPUI のグローバル）。
//!
//! 記録係（`workspace::recording`）が、キーの横取り・マウスの見張りから、タブの画面が本文の直の編集（日本語入力の
//! 確定）から [`Recorder::push`] で入力を渡す。ここは入力を写して `Vec` に足すだけで、ファイルもログも触らない（畳み込みと TOML 作りは止めた時か、
//! 入力が途切れた時）。時刻は GPUI の時計で測る（テストでは試験用の時計）。
//!
//! 記録していない間は何も貯めない。キーの横取りとマウスの見張りも登録しない（記録係が、始めた時に登録し、止めた
//! 時に外す）。
//!
//! 貯めるのは利用者の打った文字そのものなので、ここの型は `Debug` を持たない（[`RecordedInput`] の `Debug` は
//! 種類と時刻だけ）。

use std::time::{Duration, Instant};

use gpui_kit::base::input::Rope;
use gpui_kit::{App, Global, Keystroke, Modifiers};
use zz_core::sheet::CellPos;
use zz_scene::keys::{KeyPress, Modifier, Press};
use zz_scene::record::{Click, DragEnd, Input, RecordedInput};
use zz_scene::scene::{Button, Target};

/// 記録している間の入力（アプリに 1 つ）。呼び名は「貯める所」
#[derive(Default)]
pub struct Recorder {
    /// 記録している間だけ `Some`
    capture: Option<Capture>,
}

impl Global for Recorder {}

/// 記録している間の入力
struct Capture {
    /// 始めた時刻
    started: Instant,
    /// 記録した入力（古い順）
    inputs: Vec<RecordedInput>,
    /// 最後に打鍵を貯めた時刻（本文の直の編集が、打鍵で説明がつくかを見る。[`Recorder::key_explains`]）
    last_key: Option<Instant>,
    /// 日本語入力で変換を始める前の本文（変換の途中で覚え、確定した時に比べる。[`Recorder::composing_from`]）
    composing_from: Option<Rope>,
    /// 最後にパレットを開いた入力の番号（止めるために打った入力を落とす所。[`Recorder::palette_opened`]）
    palette_mark: Option<usize>,
}

/// 記録している間の数（[`Recorder::status`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// 貯めた入力の数
    pub inputs: usize,
    /// 始めてからの時間（ms）
    pub elapsed_ms: u64,
    /// 最後の入力からの時間（ms。入力がなければ始めてからの時間）
    pub idle_ms: u64,
}

/// 止めた時に取り出したもの
pub struct Taken {
    /// 記録した入力
    pub inputs: Vec<RecordedInput>,
    /// 最後にパレットを開いた所（パレットから止めたなら、ここから後ろは止めるための入力）
    pub palette_mark: Option<usize>,
    /// 始めてから止めるまでの時間（ms）
    pub ended_ms: u64,
}

/// 打鍵を貯めてから、本文の直の編集をその打鍵で説明がつくとみなす間（同じ打鍵を配る間に起きる編集は、これより
/// ずっと短い間に来る）
const KEY_EXPLAINS: Duration = Duration::from_millis(50);

/// ボタンを押したまま、これより遠く（論理ピクセル）へ動いたらドラッグとみなす
const DRAG_SLOP: f64 = 3.0;

/// パレットを開いた入力とみなす、最後の入力からの間（ms）
const OPENED_BY_LAST_MS: u64 = 100;

#[cfg(test)]
thread_local! {
    /// 貯める所に入力を渡した回数（キーの横取り・マウスの見張り。記録していない間は登録しない、をテストで確かめる）
    pub static INTERCEPTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Recorder {
    /// 記録しているか
    pub fn is_recording(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|recorder| recorder.capture.is_some())
    }

    /// 記録を始める（前に貯めたものは捨てる）
    pub fn start(cx: &mut App) {
        let started = cx.background_executor().now();
        cx.default_global::<Self>().capture = Some(Capture {
            started,
            inputs: Vec::new(),
            palette_mark: None,
            last_key: None,
            composing_from: None,
        });
    }

    /// 記録している間なら、入力を今の時刻で足す
    pub fn push(input: Input, cx: &mut App) {
        #[cfg(test)]
        INTERCEPTED.with(|count| count.set(count.get() + 1));
        let now = cx.background_executor().now();
        if let Some(Some(capture)) = capture_mut(cx) {
            let at_ms = millis(now.saturating_duration_since(capture.started));
            capture.inputs.push(RecordedInput { at_ms, input });
        }
    }

    /// キーの横取りから: 打鍵を、場面のキーの形にそろえて足す（[`key_input`]）
    pub fn push_keystroke(keystroke: &Keystroke, cx: &mut App) {
        let now = cx.background_executor().now();
        if let Some(Some(capture)) = capture_mut(cx) {
            capture.last_key = Some(now);
        }
        Self::push(key_input(keystroke), cx);
    }

    /// マウスの見張りから: ボタンを押したままマウスが動いた。最後の入力のクリックの押した所から [`DRAG_SLOP`] より
    /// 離れたら、ドラッグがあったことにする（ボタンを押している間の動きは、このクリック 1 つにまとめる）。ドラッグの
    /// 終わりの所は、動くたびに今の所にし、押す所の名前は忘れる（表のセルがあとで直す。[`Recorder::dragged_over_cell`]）
    pub fn dragged_to(at: [f64; 2], cx: &mut App) {
        let Some(click) = last_click(cx) else {
            return;
        };
        match &mut click.drag {
            Some(end) => {
                end.at = at;
                end.target = None;
            }
            None if (at[0] - click.at[0]).hypot(at[1] - click.at[1]) > DRAG_SLOP => {
                click.drag = Some(DragEnd { at, target: None });
            }
            None => {}
        }
    }

    /// 表のセルの上での、左ボタンを押したままの動きから（マウスの見張りが捕まえる段で動きを見たあとに呼ばれる）:
    /// 最後の入力が左ボタンのドラッグなら、終わりの押す所をそのセルにする
    pub fn dragged_over_cell(pos: CellPos, cx: &mut App) {
        if let Some(click) = last_click(cx)
            && click.button == Button::Left
            && let Some(end) = &mut click.drag
        {
            end.target = Some(Target::Cell(pos.to_a1()));
        }
    }

    /// マウスの見張りから: ボタンを離した。最後の入力がドラッグなら、終わりの所を離した所にする。離した所を押す所の
    /// 名前（本文の行と桁）に直せたら、それにする（直せなければ、表のセルが直した名前を残す）
    pub fn released(at: [f64; 2], target: Option<Target>, cx: &mut App) {
        if let Some(click) = last_click(cx)
            && let Some(end) = &mut click.drag
        {
            end.at = at;
            if target.is_some() {
                end.target = target;
            }
        }
    }

    /// 表のセルの押下から（マウスの見張りが捕まえる段で足したクリックのあとに呼ばれる）: 最後の入力が、押す所に
    /// 直せていない左ボタンのクリックなら、押す所をそのセル（`B3` の形）にする
    pub fn clicked_cell(pos: CellPos, cx: &mut App) {
        if let Some(click) = last_click(cx)
            && click.target.is_none()
            && click.button == Button::Left
        {
            click.target = Some(Target::Cell(pos.to_a1()));
        }
    }

    /// 本文の直の編集（エディタコンポーネントが自分で書いた編集）が、打鍵で説明がつくか: 最後に打鍵を貯めてから
    /// [`KEY_EXPLAINS`] の内なら、その打鍵が打った文字か、その打鍵の働き（貼り付けなど）とみなす。日本語入力の
    /// 変換と確定のキーは GPUI に配られない（日本語入力が先に受ける）ので、確定の編集は説明がつかない
    pub fn key_explains(cx: &App) -> bool {
        let now = cx.background_executor().now();
        cx.try_global::<Self>()
            .and_then(|recorder| recorder.capture.as_ref())
            .and_then(|capture| capture.last_key)
            .is_some_and(|at| now.saturating_duration_since(at) <= KEY_EXPLAINS)
    }

    /// 変換の途中の直の編集から: 変換を始める前の本文 `before` を覚える（もう覚えていれば何もしない）
    pub fn composing_from(before: &Rope, cx: &mut App) {
        if let Some(Some(capture)) = capture_mut(cx)
            && capture.composing_from.is_none()
        {
            capture.composing_from = Some(before.clone());
        }
    }

    /// 変換を始める前の本文を取り出す（変換していなければ `None`）
    pub fn take_composing_from(cx: &mut App) -> Option<Rope> {
        capture_mut(cx)?.as_mut()?.composing_from.take()
    }

    /// `REC` の印の押下から: 捕まえる段で足した、その押下のクリックを落とす（印の押下は記録しない）
    pub fn forget_last_click(cx: &mut App) {
        if let Some(Some(capture)) = capture_mut(cx)
            && matches!(
                capture.inputs.last(),
                Some(RecordedInput {
                    input: Input::Click(_),
                    ..
                })
            )
        {
            capture.inputs.pop();
        }
    }

    /// パレットを開いた（パレットから止めたときは、開いた入力から後ろを落とす）。キーで開いたときは、開いたキーが
    /// 開くより前に足されている（キーの横取りは、割り当てを引く前に呼ばれる）ので、最後の入力から落とす。
    /// `<Leader>` で開いたとき（タブの画面の横取りが先に開く）は、最後の入力が `<Leader>` のキーなので、それも落ちる。
    /// メニューから開いたときのように最後の入力が古ければ（[`OPENED_BY_LAST_MS`] より前）、何も落とさない
    pub fn palette_opened(cx: &mut App) {
        let now = cx.background_executor().now();
        if let Some(Some(capture)) = capture_mut(cx) {
            let now_ms = millis(now.saturating_duration_since(capture.started));
            let len = capture.inputs.len();
            capture.palette_mark = Some(match capture.inputs.last() {
                Some(last) if now_ms.saturating_sub(last.at_ms) <= OPENED_BY_LAST_MS => len - 1,
                _ => len,
            });
        }
    }

    /// 今の数（記録していなければ `None`）: 貯めた入力の数・始めてからの時間・最後の入力からの時間（ms）
    pub fn status(cx: &App) -> Option<Status> {
        let now = cx.background_executor().now();
        let capture = cx.try_global::<Self>()?.capture.as_ref()?;
        let elapsed_ms = millis(now.saturating_duration_since(capture.started));
        Some(Status {
            inputs: capture.inputs.len(),
            elapsed_ms,
            idle_ms: elapsed_ms.saturating_sub(capture.inputs.last().map_or(0, |last| last.at_ms)),
        })
    }

    /// 貯めた入力の写し（途中の書き出し用。記録は続ける）
    pub fn copy(cx: &App) -> Option<Taken> {
        let status = Self::status(cx)?;
        let capture = cx.try_global::<Self>()?.capture.as_ref()?;
        Some(Taken {
            inputs: capture.inputs.clone(),
            palette_mark: None,
            ended_ms: status.elapsed_ms,
        })
    }

    /// 記録を止めて、貯めた入力を取り出す（記録していなければ `None`）
    pub fn stop(cx: &mut App) -> Option<Taken> {
        let now = cx.background_executor().now();
        let capture = capture_mut(cx).and_then(Option::take)?;
        Some(Taken {
            ended_ms: millis(now.saturating_duration_since(capture.started)),
            inputs: capture.inputs,
            palette_mark: capture.palette_mark,
        })
    }
}

/// 記録している間の入力（記録していなければ `None`）
/// 記録している間なら、最後の入力がクリックのとき、そのクリック
fn last_click(cx: &mut App) -> Option<&mut Click> {
    match capture_mut(cx)?.as_mut()?.inputs.last_mut() {
        Some(RecordedInput {
            input: Input::Click(click),
            ..
        }) => Some(click),
        _ => None,
    }
}

fn capture_mut(cx: &mut App) -> Option<&mut Option<Capture>> {
    if cx.has_global::<Recorder>() {
        Some(&mut cx.global_mut::<Recorder>().capture)
    } else {
        None
    }
}

/// 経った時間を ms にする
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// GPUI の打鍵を、場面のキーの形にそろえる。修飾キーは場面の順（Ctrl・Shift・Alt・Super）。名前のあるキー
/// （`space`・`enter` など）と、Ctrl・Alt・Super の付く打鍵は、打たれる文字を持たない形にする（GPUI は打鍵に
/// 打たれる文字を足すことがあるが、場面の再生器が送る形は持たない）。Fn の付く打鍵は手順にできない
#[must_use]
pub fn key_input(keystroke: &Keystroke) -> Input {
    let held = keystroke.modifiers;
    if held.function {
        return Input::Unplayable(format!("key fn-{}", keystroke.key));
    }
    let tap = match keystroke.key.as_str() {
        "shift" => Some(Modifier::Shift),
        "control" => Some(Modifier::Control),
        "alt" => Some(Modifier::Alt),
        "platform" => Some(Modifier::Super),
        "function" => return Input::Unplayable("key fn alone".to_string()),
        _ => None,
    };
    if let Some(modifier) = tap
        && !held.modified()
    {
        return Input::Key(Press::ModifierTap(modifier));
    }
    let modifiers = held_modifiers(held);
    let shortcut = held.control || held.alt || held.platform;
    let named = keystroke.key.chars().nth(1).is_some();
    let key_char = if shortcut || named {
        None
    } else {
        keystroke.key_char.clone()
    };
    Input::Key(Press::Key(KeyPress {
        modifiers,
        key: keystroke.key.clone(),
        key_char,
    }))
}

/// 押したままの修飾キー（場面の順: Ctrl・Shift・Alt・Super。Fn は入れない）
#[must_use]
pub fn held_modifiers(held: Modifiers) -> Vec<Modifier> {
    [
        (held.control, Modifier::Control),
        (held.shift, Modifier::Shift),
        (held.alt, Modifier::Alt),
        (held.platform, Modifier::Super),
    ]
    .into_iter()
    .filter_map(|(on, modifier)| on.then_some(modifier))
    .collect()
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;
    use zz_scene::keys::notation;

    use super::*;

    fn keystroke(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.to_string(),
            key_char: key_char.map(str::to_string),
        }
    }

    fn written(input: &Input) -> Option<String> {
        match input {
            Input::Key(press) => notation(press),
            _ => None,
        }
    }

    /// GPUI が足す打たれる文字（`space` の ` `、Ctrl の付く打鍵の文字）を落とすと、場面のキーの書き方にできる
    #[test]
    fn keystrokes_become_scene_keys() {
        let none = Modifiers::default();
        let shift = Modifiers::shift();
        let control = Modifiers::control();
        let control_shift = Modifiers {
            control: true,
            shift: true,
            ..Modifiers::default()
        };
        let cases = [
            (keystroke("a", Some("a"), none), "a"),
            (keystroke("g", Some("G"), shift), "G"),
            (keystroke("space", Some(" "), none), "<Space>"),
            (keystroke("enter", Some("\n"), none), "<CR>"),
            (keystroke("escape", None, none), "<Esc>"),
            (keystroke("tab", Some("\t"), shift), "<S-Tab>"),
            (keystroke("s", Some("s"), control), "<C-s>"),
            (keystroke("p", Some("P"), control_shift), "<C-S-p>"),
            (keystroke("shift", None, none), "<Shift>"),
            (keystroke("platform", None, none), "<Super>"),
        ];
        for (keystroke, want) in cases {
            assert_eq!(
                written(&key_input(&keystroke)).as_deref(),
                Some(want),
                "{keystroke:?}"
            );
        }
    }

    /// Fn の付く打鍵は手順にできない
    #[test]
    fn function_keys_are_unplayable() {
        let function = Modifiers {
            function: true,
            ..Modifiers::default()
        };
        assert!(matches!(
            key_input(&keystroke("up", None, function)),
            Input::Unplayable(_)
        ));
    }
}
