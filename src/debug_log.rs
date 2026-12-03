//! 不具合を調べるための記録。
//!
//! 環境変数 `ZZ_LOG` を付けて起動したときだけ、データフォルダの `debug.log` に追記する
//! （`ZZ_LOG=1 zz`。macOS は `~/Library/Application Support/zz/debug.log`）。
//! 打ったキーも残るので、ふだんは書かない。

use std::fs::File;
use std::io::Write as _;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

struct Log {
    file: Mutex<File>,
    started: Instant,
}

fn log() -> Option<&'static Log> {
    static LOG: OnceLock<Option<Log>> = OnceLock::new();
    LOG.get_or_init(|| {
        std::env::var_os("ZZ_LOG")?;
        let dir = crate::paths::data_dir()?;
        std::fs::create_dir_all(&dir).ok()?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("debug.log"))
            .ok()?;
        Some(Log {
            file: Mutex::new(file),
            started: Instant::now(),
        })
    })
    .as_ref()
}

/// 記録を取っているか（重い文字列を作る前に確かめる）
pub fn enabled() -> bool {
    log().is_some()
}

/// 1 行書く（起動からのミリ秒を付ける）。記録を取っていなければ何もしない
pub fn write(line: std::fmt::Arguments<'_>) {
    let Some(log) = log() else {
        return;
    };
    let elapsed = log.started.elapsed().as_millis();
    if let Ok(mut file) = log.file.lock() {
        let _ = writeln!(file, "{elapsed:>8} {line}");
    }
}

/// `debug_log!("key {key:?}")` のように書く
macro_rules! debug_log {
    ($($arg:tt)*) => {
        if $crate::debug_log::enabled() {
            $crate::debug_log::write(format_args!($($arg)*));
        }
    };
}
pub(crate) use debug_log;
