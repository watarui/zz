//! 入力の記録（`zz: record a scene` / `zz: stop recording`）: 始める・止める・キーの横取り・`REC` の印・知らせ。
//!
//! 始める時は、断るわけを見て（[`Workspace::begin_recording`]）、選んでいるタブの本文・設定の既定と違う所・
//! ウインドウの大きさを場面の頭に写し、記録のフォルダを作って書く。そのあとキーの横取りを登録して、入力を貯める所
//! （[`Recorder`]）に渡す。記録していない間は、横取りもマウスの見張りも登録しない（費用 0）。
//!
//! 止める時は、貯めた入力を畳んで（`zz_scene::record::fold`）場面の `scene.toml` を書き直す。パレットから止めた
//! ときは、パレットを開いたキーから後ろ（止めるために打ったもの）を落とす。印を押して止めたときは、その押下を
//! 記録しない。
//!
//! 記録している間は見張りが、上限（10 分か入力 5000 個）に達したら止めて知らせ、入力が 1 秒途切れたら途中の
//! 場面を裏で書き直す（落ちても、そこまでの場面が残る）。ウインドウを閉じる時・終了する時も止めて書き出す
//! （[`Workspace::stop_recording_on_exit`]）。
//!
//! ログには数と記録のフォルダの名前（日時）だけを書く。打った文字・本文・パスは、どの細かさにも書かない。
//!
//! 機微なタブ（言語の定義に `sensitive = true`）が 1 つでも開いている間は始めない（選んでいるタブが機微でなくても。
//! 記録は全部のタブのキーを拾うので）。記録の途中で機微なタブが開いたら、記録を捨てて知らせる
//! （[`Workspace::discard_recording`]。そのタブを開くために打ったキー（パス）が、もう入っているかもしれないので、
//! 書いたフォルダも消す）。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{
    App, AppContext as _, Context, DispatchPhase, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    ScrollDelta, ScrollEvent, Styled as _, Subscription, Task, TestSupportExt as _, Window, canvas,
    div, px,
};
use zz_core::config::{ConfigEnum as _, KeyStyle, non_default};
use zz_core::i18n::Message;
use zz_core::message;
use zz_scene::record::{Click, FoldRules, Input, Stop, Wheel, WheelAmount, fold};
use zz_scene::scene::{Axis, Button, File, FileContent, Os, Scene, Target, WindowChange};
use zz_scene::write::{SceneDraft, write};

use super::Workspace;
use crate::document_view::{MAX_BODY_BYTES, Refusal};
use crate::host::Host;
use crate::recording::{Recorder, Taken, held_modifiers};
use crate::recording_store::{BodyFile, RecordingFiles, folder_name};

/// 記録した OS（Ctrl・Super の付く打鍵を、この OS のキーとして書く）
const OS: Os = if cfg!(target_os = "macos") {
    Os::Mac
} else {
    Os::Linux
};

/// 場面の頭に、いつも書く覚え書き: 流し直しても同じにならないもの
const NOT_REPLAYED: &str = "not replayed: other tabs and files, the output of external commands, \
the clipboard, file dialogs, the menu bar (macOS), changes made outside zz, the time and random \
numbers, Vim registers, search history, marks and undo history, the scroll position and the \
selection, and an encoding chosen by hand";

/// 記録している間の、記録係の持ち物（呼び名は「入力の記録係」）
pub(super) struct Recording {
    /// 場面の頭（手順はまだない。止めた時と途中の書き出しで、畳んだ手順を足して書く）
    draft: SceneDraft,
    /// 記録のフォルダ（始めた時に作った）
    folder: PathBuf,
    /// 書き出しの順（[`Written`]）
    written: Arc<Mutex<Written>>,
    /// 最後に途中の書き出しを頼んだときの入力の数
    copied_inputs: usize,
    /// 最後に記録したウインドウの大きさ（動かしただけでは記録しない）
    size: [u32; 2],
    /// キーの横取り（落とすと外れる）
    _keys: Subscription,
    /// ウインドウの大きさの見張り（落とすと外れる）
    _bounds: Subscription,
    /// ウインドウが前から外れた・戻ったことの見張り（落とすと外れる）
    _activation: Subscription,
    /// 上限と途中の書き出しを見る見張り（落とすと止まる）
    _watching: Task<()>,
}

/// 書き出した場面の版。途中の書き出し（裏のスレッド）が、止めた時の書き出しより後に届いても、古い場面で
/// 上書きしないよう、版の大きいものだけを書く
#[derive(Default)]
struct Written {
    /// 次に頼む版
    next: u64,
    /// 書いた版
    done: u64,
    /// 記録を捨てた（[`Workspace::discard_recording`]）。裏で待っている書き出しも、もう書かない
    discarded: bool,
}

/// どこから止めたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StopBy {
    /// パレットのコマンド（パレットを開いたキーから後ろを落とす）
    Palette,
    /// `REC` の印を押した・ウインドウを閉じた・終了した（その押下は記録していない）
    Mark,
    /// 上限（[`LONGEST_RECORDING`] か [`MOST_INPUTS`]）に達した
    Limit,
}

/// 記録の長さの上限。超えたら止めて知らせる（記録のファイルが際限なく大きくならないように）
const LONGEST_RECORDING: Duration = Duration::from_mins(10);

/// 入力の数の上限
const MOST_INPUTS: usize = 5000;

/// 入力が途切れてから、途中の場面を書き直すまでの間（落ちても、そこまでの場面が残る）
const IDLE_BEFORE_WRITE: Duration = Duration::from_secs(1);

/// 見張りが上限と途中の書き出しを見る間隔
const WATCH_INTERVAL: Duration = Duration::from_millis(250);

/// ウインドウが前から外れた・戻ったら貯める（前にあれば戻った）
fn record_activation(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let change = if window.is_window_active() {
        WindowChange::Activate
    } else {
        WindowChange::Deactivate
    };
    Recorder::push(Input::Window(change), cx);
}

/// 記録を始めないわけ（ログの `reason=` と、利用者に見せる文）
struct Refused {
    reason: &'static str,
    message: Message,
}

impl Refused {
    fn new(reason: &'static str, message: Message) -> Self {
        Self { reason, message }
    }
}

impl From<Refusal> for Refused {
    fn from(refusal: Refusal) -> Self {
        let message = match refusal {
            Refusal::Disposable => Message::new("Cannot record a scene in this tab"),
            Refusal::Preview => Message::new("Cannot record a scene in the preview"),
            Refusal::TableByHand => {
                Message::new("Cannot record a scene in a table view switched by hand")
            }
            Refusal::TooLarge => message!(
                "The text is too large to record a scene (over {} MB)",
                MAX_BODY_BYTES / 1024 / 1024
            ),
            Refusal::Unencodable => {
                Message::new("Cannot record a scene: the text cannot be written in its encoding")
            }
            Refusal::Sensitive => sensitive_refusal(),
        };
        Self::new(refusal.reason(), message)
    }
}

/// 機微なタブが開いている間は記録しない、と知らせる文
fn sensitive_refusal() -> Message {
    Message::new("Cannot record a scene while a sensitive tab is open")
}

impl Workspace {
    /// 記録を始める（`zz: record a scene`）。始められなければ知らせて断る
    pub(super) fn record_scene(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(refused) = self.begin_recording(window, cx) {
            log::debug!("recording.refused reason={}", refused.reason);
            self.show_error(&refused.message, cx);
        }
    }

    /// 断るわけを見て、始めの状態を写し、記録のフォルダを作って、キーの横取りを登録する
    fn begin_recording(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        if self.recording.is_some() || Recorder::is_recording(cx) {
            return Err(Refused::new(
                "recording",
                Message::new("Already recording a scene"),
            ));
        }
        // 選んでいるタブが機微でなくても断る（記録は全部のタブのキーを拾う）
        if self.has_sensitive_tab(cx) {
            return Err(Refused::new(
                Refusal::Sensitive.reason(),
                sensitive_refusal(),
            ));
        }
        let Some(view) = self.selected_document().cloned() else {
            return Err(Refused::new(
                "diff",
                Message::new("Cannot record a scene in a diff tab"),
            ));
        };
        let tab = view.read(cx).starting_tab(cx)?;
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let name = folder_name(seconds);
        let mut scene = Scene::new(format!("recorded with zz ({name})"));
        let scene_size = viewport_size(window);
        scene.size = scene_size;
        let mut notes = vec![
            format!(
                "recorded by zz {} on {}",
                env!("CARGO_PKG_VERSION"),
                OS.name()
            ),
            "this scene holds what was typed and the text of the file: read it before you give \
             it to anyone"
                .to_string(),
        ];
        notes.extend(tab.notes);
        match self.recorded_config() {
            Ok(config) => scene.config = config,
            Err(note) => notes.push(note),
        }
        notes.push(NOT_REPLAYED.to_string());
        let body = tab.bytes.map(|bytes| BodyFile {
            name: tab.name.clone(),
            bytes,
        });
        if body.is_some() {
            scene.files.push(File {
                name: tab.name.clone(),
                content: FileContent::Source(tab.name.clone()),
                read_only: false,
            });
            scene.open = vec![format!("{}:{}:{}", tab.name, tab.line, tab.column)];
        }
        let draft = SceneDraft {
            notes,
            scene,
            entries: Vec::new(),
        };
        let files = RecordingFiles {
            name,
            scene: write(&draft),
            body,
        };
        let folder = match self.host.save_recording(&files) {
            Ok(folder) => folder,
            Err(error) => {
                log::warn!("recording.save_failed error={:?}", error.kind());
                return Err(Refused::new(
                    "save_failed",
                    message!("Cannot save the recording: {}", error),
                ));
            }
        };
        Recorder::start(cx);
        let keys = cx.intercept_keystrokes(|event, _, cx| {
            Recorder::push_keystroke(&event.keystroke, cx);
        });
        let watching = Self::spawn_recording_watch(cx);
        let bounds = cx.observe_window_bounds(window, Self::record_resize);
        let activation = cx.observe_window_activation(window, record_activation);
        self.recording = Some(Recording {
            draft,
            folder,
            written: Arc::default(),
            copied_inputs: 0,
            size: scene_size,
            _keys: keys,
            _bounds: bounds,
            _activation: activation,
            _watching: watching,
        });
        log::info!("recording.started");
        self.show_info(
            &Message::new("Recording input. Everything you type until you stop is kept in a file"),
            cx,
        );
        cx.notify();
        Ok(())
    }

    /// 場面の `config` に写す設定: 設定ファイルの既定と違う所（実行中に切り替えたキーの流儀も）。全部が既定なら
    /// `None`。読めない設定ファイルなら写さず、覚え書きにする文を `Err` で返す
    fn recorded_config(&self) -> Result<Option<String>, String> {
        let text = self
            .host
            .config_text()
            .map_err(|error| {
                format!(
                    "the config file could not be read ({:?}): the scene uses the default settings",
                    error.kind()
                )
            })?
            .unwrap_or_default();
        let keymap = self.keymap.and_then(|style| {
            KeyStyle::CHOICES
                .iter()
                .find(|(_, choice)| *choice == style)
                .map(|(name, _)| *name)
        });
        let overrides: Vec<(&str, &str)> =
            keymap.map(|name| ("keymap", name)).into_iter().collect();
        let left = non_default(&text, &overrides).map_err(|_| {
            "the config file is broken: the scene uses the default settings".to_string()
        })?;
        Ok((!left.is_empty()).then_some(left))
    }

    /// 記録を止めて場面を書き出す（`zz: stop recording`・`REC` の印・上限）。記録していなければ知らせるだけ
    pub(super) fn stop_recording(&mut self, by: StopBy, cx: &mut Context<Self>) {
        match self.finish_recording(by, cx) {
            None => self.show_info(&Message::new("Not recording a scene"), cx),
            Some(Ok((steps, folder))) => {
                let shown = self.shown_path(&folder);
                let message = if by == StopBy::Limit {
                    message!(
                        "Recording stopped at the limit ({} minutes or {} inputs). Recorded {} steps: {}",
                        LONGEST_RECORDING.as_secs() / 60,
                        MOST_INPUTS,
                        steps,
                        shown
                    )
                } else {
                    message!("Recorded {} steps: {}", steps, shown)
                };
                self.show_info(&message, cx);
            }
            Some(Err(error)) => {
                self.show_error(&message!("Cannot save the recording: {}", error), cx);
            }
        }
        cx.notify();
    }

    /// 記録を止めて捨てる（機微なタブが開いた。`Workspace::review_sensitive`）。記録していなければ何もしない。
    ///
    /// それまでの入力には、機微なタブを開くために打ったキー（パス）が入っているかもしれないので、場面を書かず、
    /// 始めた時に書いたフォルダ（本文と始めの場面・途中の書き出し）も中のファイルごと消して、そう知らせる。
    /// 裏で待っている途中の書き出しも、あとから書かない（[`Written::discarded`]）。ログには入力の数だけを書く
    pub(super) fn discard_recording(&mut self, cx: &mut Context<Self>) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        let inputs = Recorder::stop(cx).map_or(0, |taken| taken.inputs.len());
        let removed = {
            // 裏の書き出しが書いている間は待ち、消したあとに来たものは書かせない
            let mut written = recording
                .written
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            written.discarded = true;
            self.host.remove_recording(&recording.folder)
        };
        match removed {
            Ok(()) => {
                log::info!("recording.discarded reason=sensitive_tab inputs={inputs}");
                self.show_info(
                    &Message::new("Recording discarded because a sensitive tab was opened"),
                    cx,
                );
            }
            Err(error) => {
                log::warn!(
                    "recording.discard_failed reason=sensitive_tab inputs={inputs} error={:?}",
                    error.kind()
                );
                self.show_error(&message!("Cannot delete the recording: {}", error), cx);
            }
        }
        cx.notify();
    }

    /// ウインドウを閉じる時・終了する時: 記録していれば止めて書き出す（知らせる先はもうない）
    pub(super) fn stop_recording_on_exit(&mut self, cx: &mut App) {
        let _ = self.finish_recording(StopBy::Mark, cx);
    }

    /// 記録を止めて、畳んだ場面を書き直す（記録していなければ `None`）。書けたら手順の数とフォルダ
    fn finish_recording(
        &mut self,
        by: StopBy,
        cx: &mut App,
    ) -> Option<std::io::Result<(usize, PathBuf)>> {
        let recording = self.recording.take()?;
        let taken = Recorder::stop(cx)?;
        let stop = match (by, taken.palette_mark) {
            (StopBy::Palette, Some(from)) => Stop::ByInputs { from },
            _ => Stop::At {
                at_ms: taken.ended_ms,
            },
        };
        let (scene, steps, unplayable) = folded_scene(&recording.draft, &taken, stop);
        log::info!(
            "recording.stopped inputs={} steps={steps} unplayable={unplayable}",
            taken.inputs.len()
        );
        let version = next_version(&recording.written);
        let written = write_version(
            self.host.as_ref(),
            &recording.folder,
            &scene,
            &recording.written,
            version,
        );
        Some(match written {
            Ok(()) => {
                log::info!(
                    "recording.saved folder={} steps={steps} unplayable={unplayable}",
                    folder_label(&recording.folder)
                );
                Ok((steps, recording.folder))
            }
            Err(error) => {
                log::warn!("recording.save_failed error={:?}", error.kind());
                Err(error)
            }
        })
    }

    /// 根のいちばん前の子に置く、マウスの押下・ドラッグ・離す・ホイールを捕まえる段で見る要素（何も描かない。
    /// 場所も取らない）。記録している間だけ置く（置かなければ何も登録しない）
    pub(super) fn render_recording_mouse(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.recording.as_ref()?;
        let workspace = cx.entity().downgrade();
        Some(
            canvas(
                |_, _, _| {},
                move |_, (), window, _| {
                    let scrolled = workspace.clone();
                    let released = workspace.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ =
                                workspace.update(cx, |this, cx| this.record_mouse_down(event, cx));
                        }
                    });
                    window.on_mouse_event(|event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.pressed_button.is_some() {
                            Recorder::dragged_to(window_point(event.position), cx);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = released.update(cx, |this, cx| this.record_mouse_up(event, cx));
                        }
                    });
                    window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = scrolled.update(cx, |this, cx| this.record_wheel(event, cx));
                        }
                    });
                },
            )
            .absolute(),
        )
    }

    /// マウスのボタンの押下を貯める。押した所が選んでいるタブの本文なら行と桁に直す（表のセルは、セルの押下が
    /// あとで直す。[`Recorder::clicked_cell`]）。パレットを開いている間は、下の本文に当たっても直さない
    fn record_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let button = match event.button {
            MouseButton::Left => Button::Left,
            MouseButton::Right => Button::Right,
            MouseButton::Middle => Button::Middle,
            MouseButton::Navigate(_) => {
                Recorder::push(
                    Input::Unplayable("click with a side button".to_string()),
                    cx,
                );
                return;
            }
        };
        let click = Click {
            at: window_point(event.position),
            target: self.text_target(event.position, cx),
            button,
            count: event.click_count,
            modifiers: held_modifiers(event.modifiers),
            drag: None,
        };
        Recorder::push(Input::Click(click), cx);
    }

    /// マウスのボタンを離した所を、ドラッグの終わりとして貯める（ドラッグでなければ何もしない）
    fn record_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let target = self.text_target(event.position, cx);
        Recorder::released(window_point(event.position), target, cx);
    }

    /// 押した所・離した所が選んでいるタブの本文なら、その行と桁。パレットを開いている間は、下の本文に当たっても
    /// 直さない
    fn text_target(&self, position: Point<Pixels>, cx: &App) -> Option<Target> {
        if self.palette.is_some() {
            return None;
        }
        self.selected_document()
            .and_then(|view| view.read(cx).line_target(position, cx))
    }

    /// ホイールを貯める。向きは場面に合わせて逆にする（GPUI は上へ・左へ回すと正、場面は下へ・右へが正）。
    /// トラックパッドのピクセルの量は、選んでいるタブの本文の行の高さとともに渡す（行に直して丸めるのは畳み込み。
    /// 横も同じ行の高さで割る。GPUI が行の量を横のピクセルに直すときも行の高さを掛ける）。縦と横を一度に回した
    /// ものは、縦・横の 2 つの入力にする
    fn record_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let (x, y, line_height) = match event.delta {
            ScrollDelta::Lines(delta) => (delta.x, delta.y, None),
            ScrollDelta::Pixels(delta) => (
                delta.x.as_f32(),
                delta.y.as_f32(),
                Some(
                    self.selected_document()
                        .and_then(|view| view.read(cx).body_line_height(cx))
                        .unwrap_or(0.0),
                ),
            ),
        };
        let at = window_point(event.position);
        let mut push = |axis, turned: f32| {
            let amount = match line_height {
                None => WheelAmount::Lines(-f64::from(turned)),
                Some(line_height) => WheelAmount::Pixels {
                    pixels: -f64::from(turned),
                    line_height,
                },
            };
            Recorder::push(Input::Wheel(Wheel { at, axis, amount }), cx);
        };
        // どちらも 0 のものは縦として貯める（畳み込みが覚え書きにする）
        if y != 0.0 || x == 0.0 {
            push(Axis::Vertical, y);
        }
        if x != 0.0 {
            push(Axis::Sideways, x);
        }
    }

    /// ウインドウの大きさが変わったら貯める（動かしただけ・同じ大きさなら貯めない）
    fn record_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = viewport_size(window);
        if let Some(recording) = &mut self.recording
            && recording.size != size
        {
            recording.size = size;
            Recorder::push(Input::Resize(size), cx);
        }
    }

    /// 見張りを動かし始める（[`WATCH_INTERVAL`] ごとに [`Workspace::watch_recording`]）
    fn spawn_recording_watch(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH_INTERVAL).await;
                if this.update(cx, Self::watch_recording).is_err() {
                    break;
                }
            }
        })
    }

    /// 見張り: 上限に達したら止め、入力が途切れたら途中の場面を裏で書き直す
    fn watch_recording(&mut self, cx: &mut Context<Self>) {
        let (Some(recording), Some(status)) = (&mut self.recording, Recorder::status(cx)) else {
            return;
        };
        if status.inputs >= MOST_INPUTS
            || status.elapsed_ms >= u64::try_from(LONGEST_RECORDING.as_millis()).unwrap_or(u64::MAX)
        {
            self.stop_recording(StopBy::Limit, cx);
            return;
        }
        let idle = u64::try_from(IDLE_BEFORE_WRITE.as_millis()).unwrap_or(u64::MAX);
        if status.inputs == recording.copied_inputs || status.idle_ms < idle {
            return;
        }
        let Some(taken) = Recorder::copy(cx) else {
            return;
        };
        recording.copied_inputs = status.inputs;
        let (scene, steps, _) = folded_scene(
            &recording.draft,
            &taken,
            Stop::At {
                at_ms: taken.ended_ms,
            },
        );
        let version = next_version(&recording.written);
        let (host, folder, written) = (
            self.host.clone(),
            recording.folder.clone(),
            recording.written.clone(),
        );
        cx.background_spawn(async move {
            match write_version(host.as_ref(), &folder, &scene, &written, version) {
                Ok(()) => log::debug!("recording.written steps={steps}"),
                Err(error) => log::warn!("recording.save_failed error={:?}", error.kind()),
            }
        })
        .detach();
    }

    /// 知らせに出すパス（ホームフォルダは `~`）
    fn shown_path(&self, path: &Path) -> String {
        self.host
            .home_dir()
            .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
            .map_or_else(
                || path.display().to_string(),
                |inside| format!("~/{}", inside.display()),
            )
    }

    /// 記録している間、ステータスバーの真ん中に出す `REC` の印（押すと止まる。どのタブでも見える）
    pub(super) fn render_recording_mark(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.recording.as_ref()?;
        let theme = cx.theme();
        let mark = div()
            .id("recording-mark")
            .px_2()
            .rounded_md()
            .bg(theme.danger)
            .text_color(theme.danger_foreground)
            .text_xs()
            .cursor_pointer()
            .child("● REC")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    Recorder::forget_last_click(cx);
                    this.stop_recording(StopBy::Mark, cx);
                }),
            )
            .test_support();
        Some(
            h_flex()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(28.))
                .justify_center()
                .items_center()
                .child(mark),
        )
    }
}

/// ウインドウの中の大きさ（場面の `size` と同じ、1〜4096 の整数の論理ピクセル）
fn viewport_size(window: &Window) -> [u32; 2] {
    let viewport = window.viewport_size();
    [viewport.width, viewport.height].map(|side| {
        let side = side.as_f32().round().clamp(1.0, 4096.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "1〜4096 に収めてから変える"
        )]
        let side = side as u32;
        side
    })
}

/// ウインドウの座標（論理ピクセル）
fn window_point(position: Point<Pixels>) -> [f64; 2] {
    [position.x, position.y].map(|side| f64::from(side.as_f32()))
}

/// 貯めた入力を畳んで、場面の TOML と手順の数・手順にできなかった入力の数にする
fn folded_scene(draft: &SceneDraft, taken: &Taken, stop: Stop) -> (String, usize, usize) {
    let folded = fold(&taken.inputs, stop, &FoldRules::new(OS));
    let (steps, unplayable) = (folded.steps(), folded.unplayable);
    let mut draft = draft.clone();
    // 場面全体の上限に、記録した時間を足す（手順の間は記録した間に近いので）
    draft.scene.timeout_secs += taken.ended_ms.div_ceil(1000);
    draft.entries = folded.entries;
    (write(&draft), steps, unplayable)
}

/// 次に書き出す版
fn next_version(written: &Mutex<Written>) -> u64 {
    let mut written = written.lock().unwrap_or_else(PoisonError::into_inner);
    written.next += 1;
    written.next
}

/// 版 `version` の場面を書く。もっと新しい版をもう書いていれば書かない
fn write_version(
    host: &dyn Host,
    folder: &Path,
    scene: &str,
    written: &Mutex<Written>,
    version: u64,
) -> std::io::Result<()> {
    let mut written = written.lock().unwrap_or_else(PoisonError::into_inner);
    if written.discarded || written.done > version {
        return Ok(());
    }
    host.rewrite_recording(folder, scene)?;
    written.done = version;
    Ok(())
}

/// ログに書く記録のフォルダの名前（日時だけ。利用者の名前を含むフォルダは書かない）
fn folder_label(folder: &Path) -> String {
    folder
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::{Written, next_version, write_version};
    use crate::host::Host as _;
    use crate::host::memory::MemoryHost;
    use crate::recording_store::RecordingFiles;

    /// 裏の書き出しが、あとから頼んだ書き出しより遅れて届いても、古い場面で上書きしない
    #[test]
    fn an_older_scene_does_not_overwrite_a_newer_one() {
        let host = MemoryHost::default();
        let folder = host
            .save_recording(&RecordingFiles {
                name: "2026-12-10T04-08-33Z".to_string(),
                scene: "head".to_string(),
                body: None,
            })
            .unwrap();
        let written = Mutex::new(Written::default());
        let older = next_version(&written);
        let newer = next_version(&written);
        write_version(&host, &folder, "newer", &written, newer).unwrap();
        write_version(&host, &folder, "older", &written, older).unwrap();
        let saved = &host.recordings()[0];
        assert_eq!((saved.scene.as_str(), saved.rewrites), ("newer", 1));
    }

    /// 記録を捨てたあとに届いた裏の書き出しは、書かない（消したフォルダを作り直さない）
    #[test]
    fn a_discarded_recording_is_not_written_again() {
        let host = MemoryHost::default();
        let folder = host
            .save_recording(&RecordingFiles {
                name: "2026-12-10T04-08-33Z".to_string(),
                scene: "head".to_string(),
                body: None,
            })
            .unwrap();
        let written = Mutex::new(Written::default());
        let version = next_version(&written);
        written.lock().unwrap().discarded = true;
        write_version(&host, &folder, "late", &written, version).unwrap();
        assert_eq!(host.recordings()[0].rewrites, 0);
    }
}
