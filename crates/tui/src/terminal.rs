//! いちばん外の薄い層: 端末を編集の画面にし（生のモード・代わりの画面・ブラケットペースト・Kitty の拡張）、
//! イベントを待って解釈器に渡し、終わるときに戻す。時計（`Instant` → `Millis`）もここが持つ。
//!
//! 戻すのは番人（[`Guard`]）を落としたとき。パニックのときは、パニックの知らせを出す前にフックで戻す（戻さずに
//! 出すと、知らせが代わりの画面に出て消えるか、生のモードで崩れる）。フックのあと巻き戻りで番人も落ちるので、
//! 戻すのは 1 度だけにする（代わりの画面を出る印を 2 度送ると、端末によってはカーソルが動いて知らせを消す）。
//!
//! `SIGHUP`・`SIGINT`・`SIGTERM` は印を立てるだけにして、ループが印を見て抜け、番人が戻す（生のモードでは
//! Ctrl-C はキーとして届くので、`SIGINT` が来るのはほかのプロセスから送られたとき）。印はイベントを待つ合間にも
//! 見る（待つのは長くても [`SIGNAL_CHECK`] まで）。イベントを読む口が誤りを返したら（端末が閉じた）、ループを
//! 抜ける。
//!
//! 端末が閉じたとき（`SIGHUP` が届き、端末を読むと終わりか誤りが返る）、crossterm は読む口の中で読み続けて
//! 戻ってこない。印を立てるだけでは終われないので、見張りのスレッドが、印が立ってから [`STUCK_AFTER`] 経っても
//! ループが抜けていなければ、端末を戻して（閉じた端末なら届かない）終わる

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use crossterm::cursor::Show;
use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    supports_keyboard_enhancement,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use zz_core::key::Millis;

use crate::host::OsHost;
use crate::keys::Keyboard;
use crate::shell::{Flow, Shell};

/// 端末を戻す必要があるか（生のモードにしてから、まだ戻していない）
static ENTERED: AtomicBool = AtomicBool::new(false);

/// Kitty の拡張を積んだか（戻すときに降ろす）
static ENHANCED: AtomicBool = AtomicBool::new(false);

/// パニックのときに端末を戻すフック（足すのは 1 度だけ）
static PANIC_HOOK: Once = Once::new();

/// イベントを待つ長さの上限（シグナルの印を見る間隔）
const SIGNAL_CHECK: Duration = Duration::from_millis(250);

/// シグナルの印が立ってから、ループが抜けるのを待つ長さ（過ぎたら見張りが終わらせる）
const STUCK_AFTER: Duration = Duration::from_secs(1);

/// 受けて終わるシグナル
const SIGNALS: [i32; 3] = [SIGHUP, SIGINT, SIGTERM];

/// 開いたファイルを編集して、終わったら終了コードを返す（開けない・端末を編集の画面にできないなら 1。
/// シグナルで終わったら 128 + シグナルの番号）
pub fn run(path: &Path) -> ExitCode {
    let (columns, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let shell = match Shell::open(OsHost, path, columns, rows) {
        Ok(shell) => shell,
        Err(error) => {
            eprintln!("{}: {}: {error}", env!("CARGO_BIN_NAME"), path.display());
            return ExitCode::FAILURE;
        }
    };
    // 端末を編集の画面にする前に受け始める（受ける前のシグナルは、端末を戻さずに終わらせる）
    let caught = Arc::new(AtomicUsize::new(0));
    let ending = catch_signals(&caught).and_then(|()| {
        let guard = Guard::enter()?;
        let ending = edit(shell, &guard, &caught);
        drop(guard);
        ending
    });
    match ending {
        Ok(Ending::Quit { farewell }) => {
            if let Some(line) = farewell {
                eprintln!("{}: {line}", env!("CARGO_BIN_NAME"));
            }
            ExitCode::SUCCESS
        }
        Ok(Ending::Signal { signal, discarded }) => {
            if let Some(file) = discarded {
                eprintln!("{}", discarded_line(&file));
            }
            ExitCode::from(128_u8.saturating_add(signal))
        }
        Err(error) => {
            eprintln!("{}: {error}", env!("CARGO_BIN_NAME"));
            ExitCode::FAILURE
        }
    }
}

/// どう終わったか
enum Ending {
    /// 利用者が終えた（終わったあとに標準エラーに出す 1 行）
    Quit { farewell: Option<String> },
    /// シグナルを受けた（番号と、保存していない変更を捨てたファイル）
    Signal {
        signal: u8,
        discarded: Option<PathBuf>,
    },
}

/// 利用者が終えた
fn quit(shell: &Shell<OsHost>) -> Ending {
    Ending::Quit {
        farewell: shell.farewell().map(str::to_owned),
    }
}

/// シグナルで終わって、保存していない変更を捨てたことを伝える 1 行（端末を戻したあと標準エラーに出す。退避の
/// ファイルは作らない）
fn discarded_line(path: &Path) -> String {
    format!(
        "{}: {}: unsaved changes were discarded",
        env!("CARGO_BIN_NAME"),
        path.display()
    )
}

/// 終わるシグナル（[`SIGNALS`]）を受けたら、`caught` にその番号を入れる（終わらずに、ループが見て抜ける）。
/// ループが抜けてこないときの見張りも始める
fn catch_signals(caught: &Arc<AtomicUsize>) -> io::Result<()> {
    for signal in SIGNALS {
        let number = usize::try_from(signal).unwrap_or_default();
        signal_hook::flag::register_usize(signal, Arc::clone(caught), number)?;
    }
    let caught = Arc::clone(caught);
    std::thread::Builder::new()
        .name("signal-watch".to_owned())
        .spawn(move || watch_stuck_loop(&caught))?;
    Ok(())
}

/// シグナルの印が立ってから [`STUCK_AFTER`] 経っても終わっていなければ（ループが crossterm の読む口から戻って
/// こない）、端末を戻して 128 + シグナルの番号で終わる。ループが抜ければ、そのまま終わるのでここには来ない
fn watch_stuck_loop(caught: &AtomicUsize) {
    loop {
        std::thread::sleep(SIGNAL_CHECK);
        let signal = caught.load(Ordering::SeqCst);
        if signal != 0 {
            std::thread::sleep(STUCK_AFTER);
            restore();
            std::process::exit(128_i32.saturating_add(i32::try_from(signal).unwrap_or(0)));
        }
    }
}

/// イベントを待って解釈器に渡すループ。描き直すのは、何か起きたときだけ。`caught` は受けたシグナルの番号
fn edit(mut shell: Shell<OsHost>, guard: &Guard, caught: &AtomicUsize) -> io::Result<Ending> {
    shell.use_keyboard(guard.keyboard);
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let start = Instant::now();
    let clock = || Millis(u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX));
    let mut changed = true;
    loop {
        if changed {
            shell.draw(&mut terminal)?;
            changed = false;
        }
        let signal = caught.load(Ordering::SeqCst);
        if signal != 0 {
            return Ok(Ending::Signal {
                signal: u8::try_from(signal).unwrap_or(u8::MAX),
                discarded: shell.unsaved_file().map(Path::to_path_buf),
            });
        }
        let now = clock();
        let wait = match shell.next_deadline() {
            Some(deadline) if deadline <= now => {
                changed = true;
                if shell.wake(now) == Flow::Quit {
                    return Ok(quit(&shell));
                }
                continue;
            }
            Some(deadline) => Duration::from_millis(deadline.0 - now.0).min(SIGNAL_CHECK),
            None => SIGNAL_CHECK,
        };
        if crossterm::event::poll(wait)? {
            let event = crossterm::event::read()?;
            changed = true;
            if shell.event(event, clock()) == Flow::Quit {
                return Ok(quit(&shell));
            }
        }
    }
}

/// 端末を編集の画面にしている間の番人。落とすと（パニックの巻き戻りでも）端末を戻す
#[derive(Debug)]
#[must_use = "落とすと端末を戻す"]
pub struct Guard {
    /// 端末がキーをどう届けるか（Kitty の拡張を積めたか）
    keyboard: Keyboard,
}

impl Guard {
    /// 生のモードにして代わりの画面に入り、ブラケットペーストを入れる。端末が Kitty の拡張に答えれば、キーを
    /// 区別する段だけ積む。途中で失敗したら、そこまでにしたことを戻して誤りを返す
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
        let mut guard = Self {
            keyboard: Keyboard::Legacy,
        };
        execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        // 拡張は画面ごとに積むので、代わりの画面に入ってから積む（答えない端末は待ってから拡張なしで続ける）
        if supports_keyboard_enhancement().unwrap_or(false) {
            ENHANCED.store(true, Ordering::SeqCst);
            execute!(
                io::stdout(),
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )?;
            guard.keyboard = Keyboard::Enhanced;
        }
        Ok(guard)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        restore();
    }
}

/// 端末を戻す（入っていない・もう戻したなら何もしない）。生のモードを先に戻す（出る印より影響が大きい）。
/// 積んだ拡張は代わりの画面を出る前に降ろす。カーソルも見せる（描く間に隠したまま終わらない）。戻せなくても
/// 続ける（終わる所なので、ほかにできることがない）
fn restore() {
    if ENTERED.swap(false, Ordering::SeqCst) {
        disable_raw_mode().ok();
        if ENHANCED.swap(false, Ordering::SeqCst) {
            execute!(io::stdout(), PopKeyboardEnhancementFlags).ok();
        }
        execute!(
            io::stdout(),
            DisableBracketedPaste,
            LeaveAlternateScreen,
            Show
        )
        .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 端末が閉じたとき・`kill -HUP` でも、ふつうに終えるのと同じく端末を戻す
    #[test]
    fn hangups_end_the_editor_like_other_ending_signals() {
        assert_eq!(SIGNALS, [SIGHUP, SIGINT, SIGTERM]);
    }

    /// シグナルで終わって保存していない変更を捨てたら、標準エラーにそう出す
    #[test]
    fn discarding_unsaved_changes_is_told() {
        assert_eq!(
            discarded_line(Path::new("notes/a.txt")),
            "zz-tui: notes/a.txt: unsaved changes were discarded"
        );
    }
}
