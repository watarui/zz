//! 場面のテスト: 記憶だけの外界（`MemoryHost`）と ratatui の `TestBackend` の端末で、解釈器にキーを打ち、
//! 画面（文字）・カーソル・ファイルのバイト列を見る。
//!
//! キーは Vim の書き方で並べる（`ihello<Esc>:w<CR>`）。読むのは `<Esc>` `<CR>` `<BS>` `<Tab>` `<Up>` `<Down>`
//! `<Left>` `<Right>` `<F1>` `<lt>` と `<C-x>` だけ。1 つ打つごとに時計を 1 秒進める（`jk` で抜けない）。

mod scenes;

use std::path::{Path, PathBuf};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use zz_core::key::Millis;
use zz_core::vim::grapheme_width;

use crate::host::MemoryHost;
use crate::shell::{Flow, Shell};

/// 1 つ打つごとに進める時計（ミリ秒）
const KEY_INTERVAL: u64 = 1000;

/// 場面: 解釈器と端末と時計
pub struct Stage {
    shell: Shell<MemoryHost>,
    terminal: Terminal<TestBackend>,
    /// 今の時刻（ミリ秒）
    now: u64,
    /// 開いたファイル
    path: PathBuf,
    /// 終わったか
    quit: bool,
}

impl Stage {
    /// `name` に `content` を置いて、`columns` × `rows` の端末で開く
    pub fn open(name: &str, content: &str, columns: u16, rows: u16) -> Self {
        let host = MemoryHost::default().with_file(name, content);
        Self::open_in(host, name, columns, rows)
    }

    /// `host` の `name` を、`columns` × `rows` の端末で開く
    pub fn open_in(host: MemoryHost, name: &str, columns: u16, rows: u16) -> Self {
        let shell = Shell::open(host, Path::new(name), columns, rows).expect("開ける");
        let terminal = Terminal::new(TestBackend::new(columns, rows)).expect("端末を作れる");
        Self {
            shell,
            terminal,
            now: 0,
            path: PathBuf::from(name),
            quit: false,
        }
    }

    /// キーを順に打つ（終わったら、あとのキーは打たない）
    pub fn keys(&mut self, keys: &str) -> &mut Self {
        for key in parse_keys(keys) {
            self.event(Event::Key(key));
        }
        self
    }

    /// ブラケットペーストで貼る
    pub fn paste(&mut self, text: &str) -> &mut Self {
        self.event(Event::Paste(text.to_owned()));
        self
    }

    /// 端末の大きさを変える
    pub fn resize(&mut self, columns: u16, rows: u16) -> &mut Self {
        self.terminal.backend_mut().resize(columns, rows);
        self.event(Event::Resize(columns, rows));
        self
    }

    /// 端末の大きさだけを変え、知らせ（`Resize` のイベント）はまだ渡さない
    pub fn shrink_unnoticed(&mut self, columns: u16, rows: u16) -> &mut Self {
        self.terminal.backend_mut().resize(columns, rows);
        self
    }

    /// 時計を `ms` 進め、決めた時刻を過ぎていたら起こす
    pub fn advance(&mut self, ms: u64) -> &mut Self {
        self.now += ms;
        let now = Millis(self.now);
        if !self.quit && self.shell.next_deadline().is_some_and(|at| at <= now) {
            self.quit = self.shell.wake(now) == Flow::Quit;
        }
        self
    }

    /// 終わったか
    pub fn quit(&self) -> bool {
        self.quit
    }

    /// 描いた画面（段ごとの文字。幅の広い字が覆うセルは数えない。右の空白は落とす）
    pub fn screen(&mut self) -> Vec<String> {
        self.draw();
        let buffer = self.terminal.backend().buffer();
        let area = buffer.area;
        (area.top()..area.bottom())
            .map(|y| {
                let mut line = String::new();
                let mut covered = 0;
                for x in area.left()..area.right() {
                    let symbol = buffer[(x, y)].symbol();
                    if covered > 0 {
                        covered -= 1;
                        continue;
                    }
                    line.push_str(symbol);
                    covered = grapheme_width(symbol, 0, 1).saturating_sub(1);
                }
                line.trim_end().to_owned()
            })
            .collect()
    }

    /// 描いた画面の本物のカーソルの位置（列・段）。隠していれば `None`
    pub fn cursor(&mut self) -> Option<(u16, u16)> {
        self.draw();
        let backend = self.terminal.backend();
        let position = backend.cursor_position();
        backend.cursor_visible().then_some((position.x, position.y))
    }

    /// 開いたファイルの中身
    pub fn file(&self) -> Option<&[u8]> {
        self.shell.host().file(&self.path)
    }

    /// 終わったあとに標準エラーに出す 1 行
    pub fn farewell(&self) -> Option<&str> {
        self.shell.farewell()
    }

    /// 保存していない変更があれば、そのファイルのパス
    pub fn unsaved_file(&self) -> Option<&Path> {
        self.shell.unsaved_file()
    }

    /// 外界の `name` のファイルの中身
    pub fn file_at(&self, name: &str) -> Option<&[u8]> {
        self.shell.host().file(name)
    }

    /// 外界（ほかのプログラムがファイルを書き換える・書けなくする）
    pub fn host_mut(&mut self) -> &mut MemoryHost {
        self.shell.host_mut()
    }

    fn event(&mut self, event: Event) {
        if self.quit {
            return;
        }
        self.now += KEY_INTERVAL;
        self.quit = self.shell.event(event, Millis(self.now)) == Flow::Quit;
    }

    fn draw(&mut self) {
        self.shell.draw(&mut self.terminal).expect("描ける");
    }
}

/// Vim の書き方のキーを、端末のキーのイベントにする（拡張のない端末が送る形）
fn parse_keys(keys: &str) -> Vec<KeyEvent> {
    let mut events = Vec::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        if ch == '<'
            && let Some(end) = rest.find('>')
            && let Some(event) = named_key(&rest[1..end])
        {
            events.push(event);
            rest = &rest[end + 1..];
            continue;
        }
        let modifiers = if ch.is_uppercase() {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        };
        events.push(KeyEvent::new(KeyCode::Char(ch), modifiers));
        rest = &rest[ch.len_utf8()..];
    }
    events
}

/// `<…>` の中の名前のキー
fn named_key(name: &str) -> Option<KeyEvent> {
    let plain = |code| Some(KeyEvent::new(code, KeyModifiers::NONE));
    match name {
        "Esc" => plain(KeyCode::Esc),
        "CR" => plain(KeyCode::Enter),
        "BS" => plain(KeyCode::Backspace),
        "Tab" => plain(KeyCode::Tab),
        "Up" => plain(KeyCode::Up),
        "Down" => plain(KeyCode::Down),
        "Left" => plain(KeyCode::Left),
        "Right" => plain(KeyCode::Right),
        "F1" => plain(KeyCode::F(1)),
        "lt" => plain(KeyCode::Char('<')),
        _ => {
            let letter = name.strip_prefix("C-")?;
            let mut chars = letter.chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else {
                return None;
            };
            Some(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL))
        }
    }
}
