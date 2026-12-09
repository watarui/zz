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

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Styled as _, Subscription, Task, TestSupportExt as _, Window, div, px,
};
use zz_core::config::{ConfigEnum as _, KeyStyle, non_default};
use zz_core::i18n::Message;
use zz_core::message;
use zz_scene::record::{FoldRules, Stop, fold};
use zz_scene::scene::{File, FileContent, Os, Scene};
use zz_scene::write::{SceneDraft, write};

use super::Workspace;
use crate::document_view::{MAX_BODY_BYTES, Refusal};
use crate::host::Host;
use crate::recording::{Recorder, Taken};
use crate::recording_store::{BodyFile, RecordingFiles, folder_name};

/// 記録した OS（Ctrl・Super の付く打鍵を、この OS のキーとして書く）
const OS: Os = if cfg!(target_os = "macos") {
    Os::Mac
} else {
    Os::Linux
};

/// 場面の頭に、いつも書く覚え書き: 流し直しても同じにならないもの
const NOT_REPLAYED: &str = "not replayed: other tabs and files, the output of external commands, \
the clipboard, file dialogs, the menu bar (macOS), focus moving in and out, changes made outside zz, \
the time and random numbers, Vim registers, search history, marks and undo history, the scroll \
position and the selection, and an encoding chosen by hand";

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
    /// キーの横取り（落とすと外れる）
    _keys: Subscription,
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
        };
        Self::new(refusal.reason(), message)
    }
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
        let viewport = window.viewport_size();
        scene.size = [viewport.width, viewport.height].map(|side| {
            // 場面の大きさは 1〜4096 の整数
            let side = side.as_f32().round().clamp(1.0, 4096.0);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "1〜4096 に収めてから変える"
            )]
            let side = side as u32;
            side
        });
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
        self.recording = Some(Recording {
            draft,
            folder,
            written: Arc::default(),
            copied_inputs: 0,
            _keys: keys,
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
    if written.done > version {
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
}
