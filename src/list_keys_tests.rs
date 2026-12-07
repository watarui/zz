//! 一覧（コマンドパレットなど）のキーを、見えないウインドウで確かめる

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window,
    test::TestWindowExt as _,
};

struct Palette {
    state: Entity<CommandState>,
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Command::new(&self.state).items(
            ["one", "two", "three"]
                .into_iter()
                .map(|label| CommandItem::new().label(label)),
        )
    }
}

#[gpui_kit::test]
fn ctrl_n_and_ctrl_p_move_list_selection(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
    });
    let (palette, cx) = cx.add_window_view(|window, cx| Palette {
        state: cx.new(|cx| CommandState::new(window, cx)),
    });
    cx.update(|window, _| window.activate_window());
    let state = cx.update(|_, cx| palette.read(cx).state.clone());
    cx.update(|window, cx| {
        window.render_frame(cx);
        state.update(cx, |state, cx| state.focus(window, cx));
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let selected = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| state.read(cx).selected_index().map(|index| index.row))
    };
    let first = selected(cx);
    cx.update(|window, cx| window.press("ctrl-n", cx));
    cx.run_until_parked();
    let next = selected(cx);
    assert_ne!(first, next, "ctrl-n で次へ");
    cx.update(|window, cx| window.press("ctrl-p", cx));
    cx.run_until_parked();
    assert_eq!(selected(cx), first, "ctrl-p で前へ");
}
