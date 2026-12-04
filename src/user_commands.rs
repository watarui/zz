//! 利用者が設定に書いたコマンド（`[[commands]]`）のアクションとキーの割り当て。
//!
//! コマンドは設定の何番目かで指す（[`RunCommand`]）。設定を読み直すたびに、前に割り当てたキーを外して
//! 割り当て直す（ほかの割り当ては残す）。

use gpui_kit::{App, KeyBinding, KeyBindingContextPredicate};
use zz_core::config::UserCommand;

/// 設定の `index` 番目（0 始まり）のコマンドを動かす
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct RunCommand {
    pub index: usize,
}

/// コマンドのキーを割り当て直す。読めないキーは飛ばし、知らせる文を返す
pub fn bind_keys(commands: &[UserCommand], cx: &mut App) -> Vec<String> {
    let kept: Vec<KeyBinding> = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|binding| {
            binding
                .action()
                .as_any()
                .downcast_ref::<RunCommand>()
                .is_none()
        })
        .cloned()
        .collect();
    let mut problems = Vec::new();
    let mut bindings = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let Some(key) = &command.key else {
            continue;
        };
        for keys in variants(key.as_str()) {
            // エディタ部品（文脈 `Input`）にフォーカスがあっても届くよう、その文脈にも割り当てる
            for context in [None, Some("Input")] {
                let predicate = context
                    .and_then(|context| KeyBindingContextPredicate::parse(context).ok())
                    .map(Into::into);
                let loaded = KeyBinding::load(
                    &keys,
                    Box::new(RunCommand { index }),
                    predicate,
                    false,
                    None,
                    cx,
                );
                if let Ok(binding) = loaded {
                    bindings.push(binding);
                } else {
                    let message = format!("{}: キー \"{key}\" を読めません", command.name);
                    if !problems.contains(&message) {
                        problems.push(message);
                    }
                }
            }
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(kept);
    cx.bind_keys(bindings);
    problems
}

/// 割り当てるキーの書き方。Linux では `secondary`（Ctrl）に加えて Super（Cmd キー）でも受ける
/// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）。
/// あとに割り当てたほうがパレットの表示に使われるので、Super を先にする
fn variants(key: &str) -> Vec<String> {
    let mut keys = Vec::new();
    if cfg!(target_os = "linux") && key.contains("secondary-") {
        keys.push(key.replace("secondary-", "super-"));
    }
    keys.push(key.to_string());
    keys
}
