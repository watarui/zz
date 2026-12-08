//! 画面を出さないテスト（`ui_tests`）が共通に使う補助関数。
//!
//! キーを押す・文字を打つ・アクションを送る・要素を押す・クリップボードを読み書きする・描く、と、
//! 失敗したときに読む状態の要約、本文のカーソルの上下に見えている段の数（Vim の 'scrolloff'）。
//! 画面ごとの開き方や読み方は、それぞれの `ui_tests` に置く。

use gpui_kit::base::input::BufferPoint;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Action, App, ClipboardItem, ElementId, Entity, VisualTestContext};
use zz_core::text::TextSource as _;

use crate::document_view::DocumentView;
use crate::rope_text::RopeText;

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
/// （大きいテキストの折り返しは、知らせを描いてから入れる）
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
