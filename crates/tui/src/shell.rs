//! 解釈器（[`Shell`]）: 端末のイベントを写して状態機械（[`App`]）に渡し、返った「してほしいこと」（[`Effect`]）を
//! 外界（[`Host`]）に当て、画面の絵を端末に描く。
//!
//! 端末そのもの（生のモード・イベントを待つ・時計）は持たない（`terminal` が持つ）。描く先は ratatui の
//! [`Terminal`] で、テストは `TestBackend` で描く。

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::path::Path;

use crossterm::event::Event;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Position;
use zz_core::encoding::decode;
use zz_core::key::Millis;

use crate::app::{App, Effect, Input, Opened, SaveStep};
use crate::host::Host;
use crate::keys::{self, Keyboard};
use crate::picture::{self, Cursor};

/// 開けなかったわけ（標準エラーに出して終わる）
#[derive(Debug)]
pub enum OpenError {
    /// 読めない（ないファイルは新しいファイルとして開くので、ここに来ない）
    Read(io::Error),
    /// 対応しているどの文字コードとしても読めない
    UnknownEncoding,
    /// ふつうのファイルでない（フォルダ・FIFO・デバイスなど。読むと止まる・読み終わらないものがある）
    NotRegularFile,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => write!(f, "{error}"),
            Self::UnknownEncoding => f.write_str("Unknown encoding"),
            Self::NotRegularFile => f.write_str("Not a regular file"),
        }
    }
}

/// 続けるか、終わるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Quit,
}

/// 解釈器
pub struct Shell<H: Host> {
    host: H,
    app: App,
    /// 端末がキーをどう届けるか
    keyboard: Keyboard,
}

impl<H: Host> Shell<H> {
    /// `path` のファイルを読んで、`columns` × `rows` の端末で開く。ないファイルは、空の新しいファイルとして開く
    /// （保存で作る）。読めない・ふつうのファイルでない（読む前に断る）・文字コードが分からないなら誤り
    pub fn open(host: H, path: &Path, columns: u16, rows: u16) -> Result<Self, OpenError> {
        let path = host.absolute(path);
        if host.is_special(&path) {
            return Err(OpenError::NotRegularFile);
        }
        // 印は読む前に取る（読んでいる間の書き換えを、あとで見落とさない）
        let disk = host.disk_stamp(&path);
        let (bytes, new_file) = match host.read_file(&path) {
            Ok(bytes) => (bytes, false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), true),
            Err(error) => return Err(OpenError::Read(error)),
        };
        let decoded = decode(bytes).map_err(|_| OpenError::UnknownEncoding)?;
        let disk = match (new_file, disk) {
            (true, _) => None,
            (false, Some(disk)) => Some(disk),
            // 印を取ったあと、読むまでの間にできたファイル。読んだあとで取り直す（印がないままだと、Core は
            // ほかの書き換えを比べない）
            (false, None) => host.disk_stamp(&path),
        };
        let opened = Opened {
            path,
            decoded,
            disk,
            new_file,
        };
        Ok(Self {
            host,
            app: App::open(opened, columns, rows),
            keyboard: Keyboard::Legacy,
        })
    }

    /// 端末がキーをどう届けるかを替える（Kitty の拡張を積めたら）
    pub fn use_keyboard(&mut self, keyboard: Keyboard) {
        self.keyboard = keyboard;
    }

    /// 端末のイベントを 1 つ受ける。`now` は受けた時刻
    pub fn event(&mut self, event: Event, now: Millis) -> Flow {
        match event {
            Event::Key(key) => {
                for typed in keys::typed(key, now, self.keyboard) {
                    if self.input(Input::Typed(typed), now) == Flow::Quit {
                        return Flow::Quit;
                    }
                }
                Flow::Continue
            }
            Event::Paste(text) => self.input(Input::Pasted(text), now),
            Event::Resize(columns, rows) => self.input(Input::Resized { columns, rows }, now),
            // マウスは取らない。フォーカスはまだ使わない
            Event::FocusGained | Event::FocusLost | Event::Mouse(_) => Flow::Continue,
        }
    }

    /// 時刻が来た（[`Self::next_deadline`] を過ぎた）
    pub fn wake(&mut self, now: Millis) -> Flow {
        self.input(Input::Woke, now)
    }

    /// 保存していない変更があれば、そのファイルのパス（`:sav` のあとは新しい名前。シグナルで終わるとき、捨てたことを
    /// 伝える）
    #[must_use]
    pub fn unsaved_file(&self) -> Option<&Path> {
        self.app
            .has_unsaved_changes()
            .then(|| self.app.path())
            .flatten()
    }

    /// 終わったあと（端末を戻したあと）に標準エラーに出す 1 行
    #[must_use]
    pub fn farewell(&self) -> Option<&str> {
        self.app.farewell()
    }

    /// 次に [`Self::wake`] を呼んでほしい時刻
    #[must_use]
    pub fn next_deadline(&self) -> Option<Millis> {
        self.app.next_deadline()
    }

    /// 画面の絵を端末に描く。本物のカーソルは絵の置く所（見えていなければ隠す）。大きさが変わった知らせが届く前に
    /// 端末が小さくなっていたら、はみ出す所は描かず、カーソルも端末の外に置かない（隠す）
    pub fn draw<B: Backend>(&self, terminal: &mut Terminal<B>) -> Result<(), B::Error> {
        let picture = picture::of(&self.app);
        let cursor = picture.cursor.and_then(|cursor| {
            let (Cursor::At { row, column } | Cursor::BelowTheBottom { row, column }) = cursor;
            Some(Position::new(
                u16::try_from(column).ok()?,
                u16::try_from(row).ok()?,
            ))
        });
        terminal.draw(|frame| {
            frame.render_widget(&picture, frame.area());
            if let Some(cursor) = cursor
                && frame.area().contains(cursor)
            {
                frame.set_cursor_position(cursor);
            }
        })?;
        Ok(())
    }

    /// 状態機械に渡し、返った「してほしいこと」を順に当てる（当てて起きたことも渡す）
    fn input(&mut self, input: Input, now: Millis) -> Flow {
        let mut effects: VecDeque<Effect> = self.app.handle(input, now).into();
        while let Some(effect) = effects.pop_front() {
            match effect {
                Effect::Quit => return Flow::Quit,
                Effect::Exit => {
                    let disk = self.app.path().and_then(|path| self.host.disk_stamp(path));
                    effects.extend(self.app.exit_plan(disk));
                }
                Effect::Save { force, then } => {
                    let disk = self.app.path().and_then(|path| self.host.disk_stamp(path));
                    let step = self.app.save_plan(force, then, disk);
                    effects.extend(self.write(step, now));
                }
                Effect::SaveAs { name, overwrite } => {
                    let home = self.host.home_dir();
                    let path = self.app.save_as_path(name.as_str(), home.as_deref());
                    let exists = self.host.exists(&path);
                    let disk = self.host.disk_stamp(&path);
                    let step = self.app.save_as_plan(path, overwrite, exists, disk);
                    effects.extend(self.write(step, now));
                }
            }
        }
        Flow::Continue
    }

    /// 保存の段取りどおりに書き、結果を状態機械に渡す。返すのは、続けてしてほしいこと
    fn write(&mut self, step: SaveStep, now: Millis) -> Vec<Effect> {
        match step {
            SaveStep::Write { path, bytes } => {
                let result = match self.host.write_file(&path, &bytes) {
                    Ok(()) => Input::Saved {
                        disk: self.host.disk_stamp(&path),
                    },
                    Err(error) => Input::SaveFailed {
                        error: error.to_string(),
                        disk: self.host.disk_stamp(&path),
                    },
                };
                self.app.handle(result, now)
            }
            SaveStep::Skip(instead) => instead,
        }
    }
}

#[cfg(test)]
impl<H: Host> Shell<H> {
    /// 外界（テストがファイルを見る・書き換える）
    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
}
