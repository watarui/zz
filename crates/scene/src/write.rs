//! 場面を TOML の文字列に書く（純粋関数。[`crate::scene::parse`] の逆向き）。
//!
//! 入力の記録が、記録した入力を場面にして書き出すために使う。書いたものを読むと元の場面に戻る（`scenes/` の場面の
//! 全部で確かめる）。手順の間に覚え書き（TOML のコメント）を挟める。
//!
//! `serde` の書き出しに頼らず手で書くのは、コメントを挟むためと、手で書いた場面と同じ並び（頭の欄 →
//! `[[file]]` → `[[syntax]]` → `[[step]]`。既定の値の欄は書かない）にして読みやすくするため。
//!
//! 文字列の書き方:
//! - 1 行の文字列は基本文字列（`"…"`）。`"`・`\`・制御文字（タブ・改行も）は逃がす（`\"`・`\\`・`\n`・`\u0001`）
//! - 改行を含む `config` とファイル・言語の定義ファイルの中身は、書けるならそのまま読めるリテラルの複数行文字列（`'''`）。
//!   `'''` を含む・`'` で終わる・タブと改行のほかの制御文字（CR も）を含むなら、基本文字列で 1 行に書く

use std::fmt::Write as _;

use crate::scene::{
    Button, DEFAULT_AFTER_MS, DEFAULT_LOG_LEVEL, DEFAULT_SIZE, DEFAULT_STARTUP_WAIT_MS,
    DEFAULT_TIMEOUT_SECS, DEFAULT_WAIT_LOG_MS, File, FileContent, Kept, KeyText, Keys, Os, Scene,
    Step, SyntaxFile, Target,
};

/// 書き出す場面の手順の並びの 1 つ: 手順か、覚え書き（読むと捨てる TOML のコメント）
#[derive(Clone, PartialEq)]
pub enum Entry {
    /// 手順
    Step(Step),
    /// 覚え書き（1 行ずつ `# ` で始まるコメントにする。改行で行を分けられる）
    Note(String),
}

/// 手順と覚え書きは、入力の記録では利用者の打った文字を含みうるので、`Debug` は種類と長さだけを出す
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Step(step) => write!(f, "Step({})", step_kind(step)),
            Self::Note(note) => write!(f, "Note(<{} bytes>)", note.len()),
        }
    }
}

/// 書き出す場面: 頭の覚え書き・場面・場面の手順のあとに続ける手順と覚え書き
#[derive(Clone, PartialEq)]
pub struct SceneDraft {
    /// 頭の覚え書き（`about` の前に、コメントで書く）
    pub notes: Vec<String>,
    /// 場面（頭の欄・ファイル・手順）
    pub scene: Scene,
    /// 場面の手順（`scene.steps`）のあとに続ける、手順と覚え書きの並び
    pub entries: Vec<Entry>,
}

/// 書き出す場面は利用者の文字を含みうるので、`Debug` は数だけを出す
impl std::fmt::Debug for SceneDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneDraft")
            .field("notes", &self.notes.len())
            .field("files", &self.scene.files.len())
            .field("steps", &self.scene.steps.len())
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

impl From<Scene> for SceneDraft {
    fn from(scene: Scene) -> Self {
        Self {
            notes: Vec::new(),
            scene,
            entries: Vec::new(),
        }
    }
}

impl SceneDraft {
    /// 書いたものを読み直したときの場面（覚え書きを捨て、`entries` の手順を場面の手順に続ける）
    #[must_use]
    pub fn read_back(&self) -> Scene {
        let mut scene = self.scene.clone();
        scene
            .steps
            .extend(self.entries.iter().filter_map(|entry| match entry {
                Entry::Step(step) => Some(step.clone()),
                Entry::Note(_) => None,
            }));
        scene
    }
}

/// 場面を TOML の文字列にする（覚え書きなら [`SceneDraft`] に入れて渡す）
#[must_use]
pub fn write(draft: &SceneDraft) -> String {
    let mut out = String::new();
    for note in &draft.notes {
        comment(&mut out, note);
    }
    if !draft.notes.is_empty() {
        out.push('\n');
    }
    head(&mut out, &draft.scene);
    for file in &draft.scene.files {
        out.push('\n');
        file_table(&mut out, file);
    }
    for syntax in &draft.scene.syntaxes {
        out.push('\n');
        syntax_table(&mut out, syntax);
    }
    // 覚え書きは、すぐあとの手順に付ける（空の行を挟まない）
    let mut after_note = false;
    let steps = draft.scene.steps.iter().map(Item::Step);
    let entries = draft.entries.iter().map(|entry| match entry {
        Entry::Step(step) => Item::Step(step),
        Entry::Note(note) => Item::Note(note),
    });
    for item in steps.chain(entries) {
        if !after_note {
            out.push('\n');
        }
        match item {
            Item::Step(step) => step_table(&mut out, step),
            Item::Note(note) => comment(&mut out, note),
        }
        after_note = matches!(item, Item::Note(_));
    }
    out
}

/// 書く順に並べた手順と覚え書き（場面の手順と [`Entry`] を 1 つの並びにする）
#[derive(Clone, Copy)]
enum Item<'a> {
    Step(&'a Step),
    Note(&'a str),
}

/// 頭の欄（既定の値のものは書かない）
fn head(out: &mut String, scene: &Scene) {
    line(out, "about", &basic(&scene.about));
    if scene.size != DEFAULT_SIZE {
        line(out, "size", &pair(scene.size));
    }
    if let Some(locale) = &scene.first_run {
        line(out, "first_run", &basic(locale));
    }
    if scene.log_level != DEFAULT_LOG_LEVEL {
        line(out, "log_level", &basic(&scene.log_level));
    }
    if !scene.never_log.is_empty() {
        line(out, "never_log", &strings(&scene.never_log));
    }
    if !scene.never_kept.is_empty() {
        line(out, "never_kept", &strings(&scene.never_kept));
    }
    if !scene.kept.is_empty() {
        let items: Vec<String> = scene.kept.iter().map(kept).collect();
        line(out, "kept", &format!("[{}]", items.join(", ")));
    }
    if scene.os != Os::ALL {
        let names: Vec<String> = scene.os.iter().map(|os| basic(os.name())).collect();
        line(out, "os", &format!("[{}]", names.join(", ")));
    }
    if !scene.allow_overflow.is_empty() {
        line(out, "allow_overflow", &strings(&scene.allow_overflow));
    }
    if !scene.masks.is_empty() {
        let names: Vec<String> = scene.masks.iter().map(|mask| basic(mask.name())).collect();
        line(out, "mask", &format!("[{}]", names.join(", ")));
    }
    if !scene.open.is_empty() {
        line(out, "open", &strings(&scene.open));
    }
    if scene.timeout_secs != DEFAULT_TIMEOUT_SECS {
        line(out, "timeout", &scene.timeout_secs.to_string());
    }
    if scene.startup_wait_ms != DEFAULT_STARTUP_WAIT_MS {
        line(out, "startup_wait", &scene.startup_wait_ms.to_string());
    }
    if let Some(config) = &scene.config {
        line(out, "config", &multiline(config));
    }
}

/// `[[file]]` の表
fn file_table(out: &mut String, file: &File) {
    out.push_str("[[file]]\n");
    line(out, "name", &basic(&file.name));
    match &file.content {
        FileContent::Text(text) => line(out, "text", &multiline(text)),
        FileContent::Source(source) => line(out, "source", &basic(source)),
        FileContent::Fifo => line(out, "fifo", "true"),
    }
    if file.read_only {
        line(out, "read_only", "true");
    }
}

/// `[[syntax]]` の表
fn syntax_table(out: &mut String, syntax: &SyntaxFile) {
    out.push_str("[[syntax]]\n");
    line(out, "name", &basic(&syntax.name));
    line(out, "text", &multiline(&syntax.text));
}

/// `[[step]]` の表（既定の値の欄は書かない）
fn step_table(out: &mut String, step: &Step) {
    out.push_str("[[step]]\n");
    let after = |out: &mut String, after_ms: u64| {
        if after_ms != DEFAULT_AFTER_MS {
            line(out, "after", &after_ms.to_string());
        }
    };
    match step {
        Step::Keys {
            keys,
            repeat,
            after_ms,
        } => {
            keys_lines(out, keys);
            if *repeat != 1 {
                line(out, "repeat", &repeat.to_string());
            }
            after(out, *after_ms);
        }
        Step::Text { text, after_ms } => {
            line(out, "text", &basic(text.as_str()));
            after(out, *after_ms);
        }
        Step::Preedit { text, after_ms } => {
            line(out, "preedit", &basic(text));
            after(out, *after_ms);
        }
        Step::Commit { text, after_ms } => {
            line(out, "commit", &basic(text.as_str()));
            after(out, *after_ms);
        }
        Step::Click {
            target,
            button,
            clicks,
            after_ms,
        } => {
            line(out, "click", &click_target(target));
            if *button != Button::Left {
                line(out, "button", &basic(button_name(*button)));
            }
            if *clicks != 1 {
                line(out, "clicks", &clicks.to_string());
            }
            after(out, *after_ms);
        }
        Step::Drag { from, to, after_ms } => {
            line(out, "drag", &click_target(from));
            line(out, "to", &click_target(to));
            after(out, *after_ms);
        }
        Step::Move { at, after_ms } => {
            line(out, "move", &point(*at));
            after(out, *after_ms);
        }
        Step::Wheel {
            notches,
            axis,
            at,
            after_ms,
        } => {
            line(out, axis.name(), &notches.to_string());
            if let Some(at) = at {
                line(out, "at", &point(*at));
            }
            after(out, *after_ms);
        }
        Step::Window { change, after_ms } => {
            line(out, "window", &basic(change.name()));
            after(out, *after_ms);
        }
        Step::Wait(ms) => line(out, "wait", &ms.to_string()),
        Step::Shot(name) => line(out, "shot", &basic(name)),
        Step::Log(text) => line(out, "log", &basic(text)),
        Step::NoLog(text) => line(out, "no_log", &basic(text)),
        Step::WaitLog {
            text,
            count,
            timeout_ms,
        } => {
            line(out, "wait_log", &basic(text));
            if *count != 1 {
                line(out, "count", &count.to_string());
            }
            if *timeout_ms != DEFAULT_WAIT_LOG_MS {
                line(out, "timeout", &timeout_ms.to_string());
            }
        }
        Step::AllowLog(text) => line(out, "allow_log", &basic(text)),
        Step::Resize { size, after_ms } => {
            line(out, "resize", &pair(*size));
            after(out, *after_ms);
        }
        Step::Copy { from, to, after_ms } => {
            line(out, "copy", &strings(&[from.clone(), to.clone()]));
            after(out, *after_ms);
        }
    }
}

/// 手順 `keys` のキー（どの OS でも同じなら `keys`、OS ごとなら `keys.linux`・`keys.mac`）
fn keys_lines(out: &mut String, keys: &Keys) {
    match keys {
        Keys::Shared(text) => line(out, "keys", &basic(&text.source)),
        Keys::PerOs { linux, mac } => {
            let mut per_os = |os: &str, text: Option<&KeyText>| {
                if let Some(text) = text {
                    line(out, &format!("keys.{os}"), &basic(&text.source));
                }
            };
            per_os("linux", linux.as_ref());
            per_os("mac", mac.as_ref());
        }
    }
}

/// 手順の種類の名前（[`Entry`] の `Debug` に出す。中身は出さない）
fn step_kind(step: &Step) -> &'static str {
    match step {
        Step::Keys { .. } => "keys",
        Step::Text { .. } => "text",
        Step::Preedit { .. } => "preedit",
        Step::Commit { .. } => "commit",
        Step::Click { .. } => "click",
        Step::Drag { .. } => "drag",
        Step::Move { .. } => "move",
        Step::Wheel { axis, .. } => axis.name(),
        Step::Window { .. } => "window",
        Step::Wait(_) => "wait",
        Step::Shot(_) => "shot",
        Step::Log(_) => "log",
        Step::NoLog(_) => "no_log",
        Step::WaitLog { .. } => "wait_log",
        Step::AllowLog(_) => "allow_log",
        Step::Resize { .. } => "resize",
        Step::Copy { .. } => "copy",
    }
}

/// クリックで押す所
fn click_target(target: &Target) -> String {
    match target {
        Target::Named(name) => basic(name),
        Target::Line { line, column: 1 } => format!("{{ on = \"editor\", line = {line} }}"),
        Target::Line { line, column } => {
            format!("{{ on = \"editor\", line = {line}, column = {column} }}")
        }
        Target::Cell(cell) => format!("{{ on = \"table\", cell = {} }}", basic(cell)),
    }
}

/// 場面に書くボタンの名前
fn button_name(button: Button) -> &'static str {
    match button {
        Button::Left => "left",
        Button::Right => "right",
        Button::Middle => "middle",
    }
}

/// `key = value` の 1 行
fn line(out: &mut String, key: &str, value: &str) {
    let _ = writeln!(out, "{key} = {value}");
}

/// 覚え書きを、1 行ずつ `# ` で始まるコメントにする。コメントに書けない制御文字（タブのほか）は `\u{…}` の形の文字にする
fn comment(out: &mut String, note: &str) {
    for text in note.split('\n') {
        out.push('#');
        if !text.is_empty() {
            out.push(' ');
        }
        for ch in text.chars() {
            if ch.is_control() && ch != '\t' {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(ch));
            } else {
                out.push(ch);
            }
        }
        out.push('\n');
    }
}

/// 基本文字列（`"…"`）。`"`・`\`・制御文字を逃がす
fn basic(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// 改行を含むなら、書ける限りリテラルの複数行文字列（`'''`。開きのすぐあとの改行は読むと捨てられる）。
/// 書けなければ基本文字列
fn multiline(text: &str) -> String {
    let literal = text.contains('\n')
        && !text.contains("'''")
        && !text.ends_with('\'')
        && !text
            .chars()
            .any(|ch| ch.is_control() && ch != '\n' && ch != '\t');
    if literal {
        format!("'''\n{text}'''")
    } else {
        basic(text)
    }
}

/// 文字列の並び
fn strings(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|item| basic(item)).collect();
    format!("[{}]", items.join(", "))
}

/// 残っているはずの目印 1 つ（インラインの表）
fn kept(kept: &Kept) -> String {
    format!(
        "{{ mark = {}, files = {} }}",
        basic(&kept.mark),
        strings(&kept.files)
    )
}

/// 幅・高さの組
fn pair([first, second]: [u32; 2]) -> String {
    format!("[{first}, {second}]")
}

/// 座標の組（論理ピクセル）
fn point([x, y]: [f64; 2]) -> String {
    format!("[{}, {}]", float(x), float(y))
}

/// 読み直すと同じ値になる小数の書き方（Rust の `Debug` の書き方は最も短く、読み直すと同じ値になる。
/// `1.0`・`1e300`。無限大と非数は TOML の書き方）
fn float(value: f64) -> String {
    if value.is_nan() {
        "nan".to_string()
    } else if value.is_infinite() {
        if value > 0.0 { "inf" } else { "-inf" }.to_string()
    } else {
        format!("{value:?}")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::scene::{Axis, Mask, Os, TypedText, WindowChange, parse};

    fn scenes_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes")
    }

    /// 書いて読み直すと元の場面（失敗したら書いたものを見せる）
    fn round_trip(scene: &Scene) -> String {
        let written = write(&SceneDraft::from(scene.clone()));
        let read = parse(&written);
        assert!(read.is_ok(), "{written}\n{read:?}");
        assert_eq!(read.unwrap(), *scene, "{written}");
        written
    }

    /// リポジトリの場面の全部で、書いて読み直すと元の場面に戻る
    #[test]
    fn every_scene_in_the_repository_round_trips() {
        let scenes = crate::load_dir(&scenes_dir(), &[]).unwrap();
        assert!(scenes.len() >= 51, "{} scenes", scenes.len());
        for (_, scene) in &scenes {
            round_trip(scene);
        }
    }

    /// 既定の値の欄は書かない（手で書いた場面と同じく短い）
    #[test]
    fn writes_only_what_differs_from_the_defaults() {
        let mut scene = Scene::new("見る所".to_string());
        scene.open = vec!["a.txt".to_string()];
        scene.steps = vec![
            Step::Keys {
                keys: Keys::Shared(KeyText::parse("ihello<Esc>".to_string()).unwrap()),
                repeat: 1,
                after_ms: DEFAULT_AFTER_MS,
            },
            Step::Click {
                target: Target::Line { line: 2, column: 1 },
                button: Button::Left,
                clicks: 1,
                after_ms: 40,
            },
        ];
        assert_eq!(
            round_trip(&scene),
            "about = \"見る所\"\n\
             open = [\"a.txt\"]\n\
             \n\
             [[step]]\n\
             keys = \"ihello<Esc>\"\n\
             \n\
             [[step]]\n\
             click = { on = \"editor\", line = 2 }\n\
             after = 40\n"
        );
    }

    /// 足した 3 つ（ファイルの `source`・手順の `text`・クリックの `column`）も往復する
    #[test]
    fn new_items_round_trip() {
        let mut scene = Scene::new("x".to_string());
        scene.files = vec![File {
            name: "note.md".to_string(),
            content: FileContent::Source("files/note.md".to_string()),
            read_only: true,
        }];
        scene.steps = vec![
            Step::Text {
                text: TypedText::new("日本語\"\\\n'''".to_string()).unwrap(),
                after_ms: 0,
            },
            Step::Click {
                target: Target::Line {
                    line: 3,
                    column: 12,
                },
                button: Button::Right,
                clicks: 1,
                after_ms: DEFAULT_AFTER_MS,
            },
        ];
        let written = round_trip(&scene);
        assert!(
            written.contains("source = \"files/note.md\"\n"),
            "{written}"
        );
        assert!(
            written.contains(
                "click = { on = \"editor\", line = 3, column = 12 }\nbutton = \"right\"\n"
            ),
            "{written}"
        );
    }

    /// 続けて押すクリック・ドラッグ・横のホイール・ウインドウの手順も往復する
    #[test]
    fn mouse_and_window_steps_round_trip() {
        let mut scene = Scene::new("x".to_string());
        scene.steps = vec![
            Step::Click {
                target: Target::Cell("B2".to_string()),
                button: Button::Left,
                clicks: 2,
                after_ms: DEFAULT_AFTER_MS,
            },
            Step::Drag {
                from: Target::Line { line: 1, column: 3 },
                to: Target::Named("tab-strip.2".to_string()),
                after_ms: 40,
            },
            Step::Wheel {
                notches: -2,
                axis: Axis::Sideways,
                at: Some([640.0, 16.5]),
                after_ms: DEFAULT_AFTER_MS,
            },
            Step::Window {
                change: WindowChange::Deactivate,
                after_ms: DEFAULT_AFTER_MS,
            },
            Step::Window {
                change: WindowChange::Activate,
                after_ms: 0,
            },
        ];
        assert_eq!(
            round_trip(&scene),
            "about = \"x\"\n\
             \n\
             [[step]]\n\
             click = { on = \"table\", cell = \"B2\" }\n\
             clicks = 2\n\
             \n\
             [[step]]\n\
             drag = { on = \"editor\", line = 1, column = 3 }\n\
             to = \"tab-strip.2\"\n\
             after = 40\n\
             \n\
             [[step]]\n\
             wheel_sideways = -2\n\
             at = [640.0, 16.5]\n\
             \n\
             [[step]]\n\
             window = \"deactivate\"\n\
             \n\
             [[step]]\n\
             window = \"activate\"\n\
             after = 0\n"
        );
    }

    /// 言語の定義ファイル（`[[syntax]]`）は、ファイルのあと・手順の前に、書いた順で書く
    #[test]
    fn syntax_files_round_trip() {
        let mut scene = Scene::new("x".to_string());
        scene.files = vec![File {
            name: "a.smp".to_string(),
            content: FileContent::Text("01\n".to_string()),
            read_only: false,
        }];
        scene.syntaxes = vec![
            SyntaxFile {
                name: "sample.toml".to_string(),
                text: "name = \"Sample\"\nextensions = [\"smp\"]\n".to_string(),
            },
            SyntaxFile {
                name: "one-line.toml".to_string(),
                text: "name = 'One'".to_string(),
            },
        ];
        scene.steps = vec![Step::Shot("a".to_string())];
        assert_eq!(
            round_trip(&scene),
            "about = \"x\"\n\
             \n\
             [[file]]\n\
             name = \"a.smp\"\n\
             text = '''\n\
             01\n\
             '''\n\
             \n\
             [[syntax]]\n\
             name = \"sample.toml\"\n\
             text = '''\n\
             name = \"Sample\"\n\
             extensions = [\"smp\"]\n\
             '''\n\
             \n\
             [[syntax]]\n\
             name = \"one-line.toml\"\n\
             text = \"name = 'One'\"\n\
             \n\
             [[step]]\n\
             shot = \"a\"\n"
        );
    }

    /// 頭と手順の間の覚え書きは、読むと捨てるコメントになる
    #[test]
    fn notes_become_comments() {
        let mut scene = Scene::new("x".to_string());
        scene.files = vec![File {
            name: "a.txt".to_string(),
            content: FileContent::Text("a\n".to_string()),
            read_only: false,
        }];
        let keys = |source: &str| {
            Entry::Step(Step::Keys {
                keys: Keys::Shared(KeyText::parse(source.to_string()).unwrap()),
                repeat: 1,
                after_ms: 120,
            })
        };
        let draft = SceneDraft {
            notes: vec!["recorded by zz".to_string(), "two\nlines".to_string()],
            scene,
            entries: vec![
                Entry::Note("not recorded: drag".to_string()),
                keys("j"),
                Entry::Note("waited 9000 ms here\u{1}\r".to_string()),
                Entry::Note(String::new()),
                keys("k"),
                Entry::Note("the end".to_string()),
            ],
        };
        let written = write(&draft);
        assert_eq!(
            written,
            "# recorded by zz\n\
             # two\n\
             # lines\n\
             \n\
             about = \"x\"\n\
             \n\
             [[file]]\n\
             name = \"a.txt\"\n\
             text = '''\n\
             a\n\
             '''\n\
             \n\
             # not recorded: drag\n\
             [[step]]\n\
             keys = \"j\"\n\
             after = 120\n\
             \n\
             # waited 9000 ms here\\u{1}\\u{d}\n\
             #\n\
             [[step]]\n\
             keys = \"k\"\n\
             after = 120\n\
             \n\
             # the end\n"
        );
        assert_eq!(parse(&written).unwrap(), draft.read_back());
        assert_eq!(draft.read_back().steps.len(), 2);
    }

    /// 文字列の逃がし: どの文字も、書いて読み直すと同じ文字になる
    #[test]
    fn strings_round_trip_with_escapes() {
        let texts = [
            "",
            "plain",
            "quote \" and backslash \\ and \\\"",
            "tab\there",
            "line\nbreak",
            "crlf\r\nline",
            "lone \r carriage return",
            "control \u{0} \u{1} \u{1f} \u{7f} \u{85} \u{2028}",
            "'''",
            "a'''b\n",
            "ends with quote '\n'",
            "ends with quotes ''\n''",
            "''\n",
            "\n",
            "\n\nleading newlines\n",
            "日本語と絵文字 😀\n",
            "# not a comment\n[[step]]\nkeys = \"x\"\n",
            "\\u0041 stays as written\n",
        ];
        for text in texts {
            let mut scene = Scene::new(text.to_string());
            scene.config = Some(text.to_string());
            scene.never_log = vec![format!("{text}!")];
            scene.never_kept = vec![format!("{text}?")];
            scene.kept = vec![Kept {
                mark: format!("{text}."),
                files: vec![format!("{text},"), "session".to_string()],
            }];
            scene.masks = vec![Mask::Today];
            scene.os = vec![Os::Mac];
            scene.allow_overflow = vec![format!("a{}.b", text.replace('.', ""))];
            scene.open = vec![text.to_string()];
            scene.files = vec![File {
                name: "a.txt".to_string(),
                content: FileContent::Text(text.to_string()),
                read_only: false,
            }];
            scene.syntaxes = vec![SyntaxFile {
                name: "a.toml".to_string(),
                text: text.to_string(),
            }];
            scene.steps = vec![Step::Log(text.to_string()), Step::Shot("a".to_string())];
            if let Some(typed) = TypedText::new(text.to_string()) {
                scene.steps.push(Step::Text {
                    text: typed,
                    after_ms: 1,
                });
            }
            round_trip(&scene);
        }
    }

    #[test]
    fn basic_strings_escape_quotes_backslashes_and_controls() {
        assert_eq!(basic("a\"b\\c"), r#""a\"b\\c""#);
        assert_eq!(basic("\n\t\r"), r#""\n\t\r""#);
        assert_eq!(basic("\u{1}\u{7f}"), r#""\u0001\u007F""#);
        assert_eq!(basic("日本語"), "\"日本語\"");
    }

    #[test]
    fn multiline_strings_are_literal_only_when_they_can_be() {
        assert_eq!(multiline("a\nb\n"), "'''\na\nb\n'''");
        assert_eq!(multiline("one line"), "\"one line\"");
        assert_eq!(multiline("a'''\n"), "\"a'''\\n\"");
        assert_eq!(multiline("a\n'"), "\"a\\n'\"");
        assert_eq!(multiline("a\r\nb"), "\"a\\r\\nb\"");
        assert_eq!(multiline("a\n\u{1}"), "\"a\\n\\u0001\"");
    }

    /// 座標は読み直すと同じ値の小数で書く
    #[test]
    fn points_round_trip() {
        for at in [
            [0.0, -0.0],
            [1.0, 2.5],
            [0.1, 1e300],
            [1e-7, 640.25],
            [-12.75, 1e21],
        ] {
            let mut scene = Scene::new("x".to_string());
            scene.steps = vec![
                Step::Move { at, after_ms: 1 },
                Step::Wheel {
                    notches: -2,
                    axis: Axis::Vertical,
                    at: Some(at),
                    after_ms: DEFAULT_AFTER_MS,
                },
                Step::Wheel {
                    notches: 3,
                    axis: Axis::Vertical,
                    at: None,
                    after_ms: 0,
                },
            ];
            round_trip(&scene);
        }
    }

    /// 手順と覚え書きの `Debug` は種類と長さだけ（利用者の打った文字を出さない）
    #[test]
    fn debug_shows_no_typed_text() {
        let draft = SceneDraft {
            notes: vec!["secret head".to_string()],
            scene: Scene::new("secret about".to_string()),
            entries: vec![
                Entry::Step(Step::Keys {
                    keys: Keys::Shared(KeyText::parse("secret".to_string()).unwrap()),
                    repeat: 1,
                    after_ms: 0,
                }),
                Entry::Note("secret note".to_string()),
            ],
        };
        let shown = format!("{draft:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(
            shown.contains("Step(keys)") && shown.contains("Note(<11 bytes>)"),
            "{shown}"
        );
    }
}
