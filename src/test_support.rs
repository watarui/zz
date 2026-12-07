//! 画面を出さないテスト（`ui_tests`）が共通に使う補助関数。
//!
//! キーを押す・文字を打つ・アクションを送る・要素を押す・クリップボードを読み書きする・描く、と、
//! 失敗したときに読む状態の要約。
//! 画面ごとの開き方や読み方は、それぞれの `ui_tests` に置く。

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Action, ClipboardItem, ElementId, Entity, VisualTestContext};

use crate::document_view::DocumentView;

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

/// 失敗したときに読む、タブの画面の状態の要約。`assert_eq!(…, "{}", summary(&view, cx))` のように使う
pub fn summary(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::summary)
}
