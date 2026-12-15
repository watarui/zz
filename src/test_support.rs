//! 画面を出さないテスト（`ui_tests`）が共通に使う補助関数。
//!
//! キーを押す・文字を打つ・アクションを送る・要素を押す・クリップボードを読み書きする・描く、と、
//! 失敗したときに読む状態の要約、本文のカーソルの上下に見えている段の数（Vim の 'scrolloff'）、
//! ログの行を捕まえる道具（[`capture_log`]）、差分ビューアだけを出す空の画面（[`DiffHolder`]）。
//! 画面ごとの開き方や読み方は、それぞれの `ui_tests` に置く。

use std::cell::RefCell;
use std::sync::Once;

use gpui_kit::base::input::BufferPoint;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Action, App, ClipboardItem, Context, ElementId, Entity, IntoElement, ParentElement as _,
    Render, Styled as _, VisualTestContext, Window, div,
};
use zz_core::config::AppConfig;
use zz_core::text::{RopeText, TextSource as _};

use crate::diff_view::DiffView;
use crate::document_view::DocumentView;

/// 差分ビューアを入れる空の画面（`add_window_view` は裏の仕事まで済ませるので、ウインドウを先に出しておき、
/// あとから差分ビューアを入れる）
pub struct DiffHolder(pub Option<Entity<DiffView>>);

impl Render for DiffHolder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(self.0.clone())
    }
}

/// 本文を文書の画面（`DocumentView`）で開く設定（`[editor] text_pane = false`。ほかは既定）。文書の画面だけの話を
/// 確かめるテストが使う。文書の画面を消すときは、このヘルパーを使うテストも一緒に消す
pub fn document_view_config() -> AppConfig {
    let mut config = AppConfig::default();
    config.editor.text_pane = false;
    config
}

/// アプリのショートカットの修飾キーを付けたキー（macOS は Cmd、Linux は Ctrl。`shortcuts` と同じ）
pub fn primary(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("cmd-{key}")
    } else {
        format!("ctrl-{key}")
    }
}

/// コピー・貼り付け・カットのキー（`c` `v` `x`）。Linux では Ctrl-C / V / X は Vim のキー（Ctrl-V は矩形選択）なので、
/// Cmd を Ctrl 系に割り当て直している環境と同じく Ctrl-Insert / Shift-Insert / Shift-Delete を使う
pub fn clipboard_key(action: &str) -> String {
    if cfg!(target_os = "macos") {
        return primary(action);
    }
    match action {
        "c" => "ctrl-insert",
        "v" => "shift-insert",
        _ => "shift-delete",
    }
    .to_string()
}

/// キーを 1 つ押す（`cmd-d` `ctrl-alt-w` のような GPUI の書き方。アプリのショートカットを送るときに使う）
pub fn press(cx: &mut VisualTestContext, key: &str) {
    cx.update(|window, cx| window.press(key, cx));
    cx.run_until_parked();
}

/// 文字を打つ（変換を確定した文字と同じ道を通る）
pub fn input(cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

/// キーを順に打つ。`<esc>` `<enter>` `<s-tab>` `<c-r>` のように書いたものは 1 つのキー、ほかは文字
pub fn keys(cx: &mut VisualTestContext, keys: &str) {
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        let special = rest
            .strip_prefix('<')
            .and_then(|tail| tail.split_once('>'))
            .filter(|(name, _)| !name.is_empty());
        if let Some((name, tail)) = special {
            let key = match name {
                "esc" => "escape".to_string(),
                "bs" => "backspace".to_string(),
                "del" => "delete".to_string(),
                name => match name.split_once('-') {
                    Some(("s", key)) => format!("shift-{key}"),
                    Some(("c", key)) => format!("ctrl-{key}"),
                    _ => name.to_string(),
                },
            };
            cx.update(|window, cx| window.press(&key, cx));
            rest = tail;
        } else {
            cx.update(|window, cx| window.input(&ch.to_string(), cx));
            rest = &rest[ch.len_utf8()..];
        }
        cx.run_until_parked();
    }
}

/// Action を送る（キー・メニュー・パレットから送るのと同じ）
pub fn act(cx: &mut VisualTestContext, action: impl Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    cx.run_until_parked();
}

/// ID の付いた要素（ボタン・入力欄など）を押す
pub fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
}

/// クリップボードのテキスト
pub fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// クリップボードにテキストを置く
pub fn set_clipboard(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

/// 1 フレーム描く（描くときに決まるもの: ウインドウのタイトル・要素の位置・見えている行）
pub fn render(cx: &mut VisualTestContext) {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

/// 次のフレームの仕事（`on_next_frame`）がなくなるまで、フレームを進める（上限 10 フレーム）。テストのウインドウは
/// 自分ではフレームを進めないので、本物のフレームと同じく、次のフレームの仕事を動かしてから描くのを繰り返す
pub fn settle_frames(cx: &mut VisualTestContext) {
    let settled = (0..10).any(|_| {
        let ran = cx.update(|window, cx| {
            let ran = window.simulate_next_frame(cx);
            window.render_frame(cx);
            ran
        });
        cx.run_until_parked();
        ran == 0
    });
    assert!(settled, "次のフレームの仕事がなくならない");
}

/// 失敗したときに読む、タブの画面の状態の要約。`assert_eq!(…, "{}", summary(&view, cx))` のように使う
pub fn summary(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::summary)
}

/// 捕まえたログの 1 行（[`capture_log`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub level: log::Level,
    /// 行の本文（`<機能>.<出来事> …`。ファイルに書くときの頭の秒・細かさ・出どころは付けない）
    pub text: String,
}

/// `run` を動かす間に、このスレッドで zz が書いたログの行を、書いた順に捕まえて返す
/// （`let lines = capture_log(|| { … });`）。
///
/// - `#[gpui_kit::test]` の中の仕事（`cx.run_until_parked` で流すもの）も、テストと同じスレッドで動くので捕まる
/// - 捕まえるのは zz 自身の行（出どころが `zz` で始まる）の、`trace` までの全部の細かさ
/// - ほかのスレッドで動くテストの行は混ざらない。捕まえていないスレッドでは、行の書式を作らない
///   （受け口の `enabled` が断る。[`crate::logger::shape_at`] も作らない）
/// - 細かさの上限（`log::set_max_level`）はプロセスに 1 つなので、初めて捕まえたときに `trace` にしたままにする。
///   そのあとは、捕まえていないテストでもログのマクロの引数の式は評価される（書式は作らない）。テストの中で
///   `log::set_max_level` を呼ばない（並べて動く、捕まえているテストの行が欠ける。ログの引数を求めさせたいテストは、
///   これで捕まえる）
/// - 利用者の文字（`zz_core::user_text`）は、テストのビルドでは初めから中身を見せている。捕まえた行の伏せた形を
///   確かめるのには使えない（それは場面の `never_log` で見る）
///
/// 製品のログの受け口（[`crate::logger::init`]）はテストでは入れないので、ぶつからない
pub fn capture_log(run: impl FnOnce()) -> Vec<LogLine> {
    INSTALL.call_once(|| {
        assert!(
            log::set_logger(&CAPTURE).is_ok(),
            "テストの中で、ほかのログの受け口がもう入っている"
        );
        log::set_max_level(log::LevelFilter::Trace);
    });
    let capturing = Capturing::start();
    run();
    let lines = CAPTURED.with_borrow_mut(Option::take).unwrap_or_default();
    drop(capturing);
    lines
}

/// テストのログの受け口（[`capture_log`] が初めて呼ばれたときに入れる）
static CAPTURE: CaptureLog = CaptureLog;

/// 受け口を入れるのは 1 度だけ
static INSTALL: Once = Once::new();

thread_local! {
    /// このスレッドで捕まえている間だけ `Some`。行を貯める
    static CAPTURED: RefCell<Option<Vec<LogLine>>> = const { RefCell::new(None) };
}

/// このスレッドで捕まえている間。落とすと捕まえ終える（`run` が落ちても、捕まえたままにしない）
struct Capturing;

impl Capturing {
    fn start() -> Self {
        CAPTURED.with_borrow_mut(|captured| {
            assert!(captured.is_none(), "ログを捕まえている間に、また捕まえた");
            *captured = Some(Vec::new());
        });
        Self
    }
}

impl Drop for Capturing {
    fn drop(&mut self) {
        CAPTURED.set(None);
    }
}

struct CaptureLog;

impl log::Log for CaptureLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("zz") && CAPTURED.with_borrow(Option::is_some)
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // 書式は貯め場所を借りる前に作る（型の Debug がログを書いても、借りたままにならない）
        let line = LogLine {
            level: record.level(),
            text: record.args().to_string(),
        };
        CAPTURED.with_borrow_mut(|captured| {
            if let Some(lines) = captured {
                lines.push(line);
            }
        });
    }

    fn flush(&self) {}
}

/// 本文のカーソルの段の上と下に、全部見えている段の数（[`room_at`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    /// カーソルの段（0 始まりの、折り返しを数えた段）
    pub row: usize,
    pub above: usize,
    pub below: usize,
    /// 一番上に見えている段（欠けていない段）
    pub top: usize,
}

/// 描き直してから、`cursor` が答える位置の段の上と下に、本文の枠（エディタコンポーネントが行を並べる所）に
/// 全部見えている段を数える。その段が見えていなければ落ちる
pub fn room_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    cursor: impl Fn(&DocumentView, &App) -> usize,
) -> Room {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let cursor = cursor(view, cx);
        let state = view.editor().read(cx);
        let bounds = state.text_bounds().expect("the editor has been laid out");
        let line_height = f64::from(f32::from(state.line_height().expect("laid out")));
        let top = -state.scroll_y_f64() / line_height;
        let height = f64::from(f32::from(bounds.size.height)) / line_height;
        // 1 px に満たない端数は、欠けていないとみなす
        let slack = 1.0 / line_height;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "段の番号は小さい正の数"
        )]
        let (first, end) = (
            (top - slack).ceil().max(0.0) as usize,
            (top + height + slack).floor() as usize,
        );
        let text = RopeText(state.text());
        let line = text.line_of(cursor);
        let column = cursor - text.line_start(line);
        let row = state
            .display_map()
            .buffer_pos_to_display_pos(BufferPoint::new(line, column))
            .row;
        assert!(
            first <= row && row < end,
            "カーソルの段 {row} が見えていない（{first}..{end}）"
        );
        Room {
            row,
            above: row - first,
            below: end - 1 - row,
            top: first,
        }
    })
}

#[cfg(test)]
mod tests {
    use log::Level;

    use super::*;

    fn line(level: Level, text: &str) -> LogLine {
        LogLine {
            level,
            text: text.to_string(),
        }
    }

    #[test]
    fn capture_log_keeps_the_lines_of_this_thread_in_order() {
        let lines = capture_log(|| {
            log::debug!("tabs.handled first");
            log::trace!("input.key keystroke=a");
            // ほかのスレッドの行は混ざらない
            std::thread::spawn(|| log::debug!("tabs.handled elsewhere"))
                .join()
                .unwrap();
            log::warn!("history.missed_change");
        });
        assert_eq!(
            lines,
            [
                line(Level::Debug, "tabs.handled first"),
                line(Level::Trace, "input.key keystroke=a"),
                line(Level::Warn, "history.missed_change"),
            ]
        );
        // 捕まえていない間の行は残らない
        log::debug!("tabs.handled after");
        assert_eq!(capture_log(|| {}), []);
    }

    #[test]
    fn a_failing_run_does_not_leave_the_thread_capturing() {
        let failed = std::panic::catch_unwind(|| {
            capture_log(|| std::panic::resume_unwind(Box::new("わざと落とす")))
        });
        assert!(failed.is_err());
        // 捕まえていない間は、受け口が断る（書式を作らない）
        let metadata = log::MetadataBuilder::new()
            .level(Level::Error)
            .target("zz")
            .build();
        assert!(!log::Log::enabled(&CAPTURE, &metadata));
        // また捕まえられる
        let lines = capture_log(|| log::info!("tabs.handled again"));
        assert_eq!(lines, [line(Level::Info, "tabs.handled again")]);
    }
}
