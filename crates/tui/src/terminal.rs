//! いちばん外の薄い層のうち、端末の後始末の所: 端末を生のモードと代わりの画面にし、終わるときに戻す。
//!
//! 戻すのは番人（[`Guard`]）を落としたとき。パニックのときは、パニックの知らせを出す前にフックで戻す（戻さずに
//! 出すと、知らせが代わりの画面に出て消えるか、生のモードで崩れる）。フックのあと巻き戻りで番人も落ちるので、
//! 戻すのは 1 度だけにする（代わりの画面を出る印を 2 度送ると、端末によってはカーソルが動いて知らせを消す）

use std::io;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::Show;
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

/// 端末を戻す必要があるか（生のモードにしてから、まだ戻していない）
static ENTERED: AtomicBool = AtomicBool::new(false);

/// パニックのときに端末を戻すフック（足すのは 1 度だけ）
static PANIC_HOOK: Once = Once::new();

/// 端末を編集の画面にしている間の番人。落とすと（パニックの巻き戻りでも）端末を戻す
#[derive(Debug)]
#[must_use = "落とすと端末を戻す"]
pub struct Guard {
    _private: (),
}

impl Guard {
    /// 生のモードにして代わりの画面に入る。途中で失敗したら、そこまでにしたことを戻して誤りを返す
    pub fn enter() -> io::Result<Self> {
        PANIC_HOOK.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore();
                previous(info);
            }));
        });
        enable_raw_mode()?;
        ENTERED.store(true, Ordering::SeqCst);
        // ここから先で失敗しても、番人が落ちて戻す
        let guard = Self { _private: () };
        execute!(io::stdout(), EnterAlternateScreen)?;
        Ok(guard)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        restore();
    }
}

/// 端末を戻す（入っていない・もう戻したなら何もしない）。生のモードを先に戻す（出る印より影響が大きい）。
/// カーソルも見せる（描く間に隠したまま終わらない）。戻せなくても続ける（終わる所なので、ほかにできることがない）
fn restore() {
    if ENTERED.swap(false, Ordering::SeqCst) {
        disable_raw_mode().ok();
        execute!(io::stdout(), LeaveAlternateScreen, Show).ok();
    }
}
