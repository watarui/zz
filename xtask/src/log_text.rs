//! 場面の `log`・`wait_log` で探す文字列と、zz の `src/` が書くログの書式を突き合わせる（テストだけが使う）。
//!
//! 場面は zz のログの文言に頼るので、`src/` で文言を変えて場面を直し忘れると、手元で流したときに初めて分かる
//! （CI では場面を流さない）。CI で分かるよう、`src/` の `log::trace!` 〜 `log::error!` の最初の
//! 文字列（書式）を読み、場面の文字列がどれかの書式から出る行の一部になりうるかを調べる（[`can_contain`]）。
//!
//! 見るのは書式のメッセージだけ。ログの行の頭（時刻・細かさ・モジュールの名前）や、上流の crate が書く行で待つ
//! 場面は、ここでは落ちる（そういう場面を足すなら、ここを広げる）

use std::fs;
use std::path::Path;

/// 書式の 1 文字か、`{…}`（何にでも合う。`debug` は `{…:?}`、型の Debug の形）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    Char(char),
    Any { debug: bool },
}

/// ログを書くマクロ（この直後の最初の文字列を書式として読む）
const MACROS: [&str; 5] = [
    "log::trace!(",
    "log::debug!(",
    "log::info!(",
    "log::warn!(",
    "log::error!(",
];

/// `dir` の下の `.rs` を全部読み、ログの書式を集める
pub fn log_formats(dir: &Path) -> Vec<Vec<Piece>> {
    let mut formats = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).unwrap();
                formats.extend(formats_in(&source).iter().map(|format| pieces(format)));
            }
        }
    }
    formats
}

/// ソースの中の、ログのマクロのあとの最初の文字列（書式）。`target:` などで始まるものは読まない
fn formats_in(source: &str) -> Vec<String> {
    let mut formats = Vec::new();
    for name in MACROS {
        let mut rest = source;
        while let Some(at) = rest.find(name) {
            rest = &rest[at + name.len()..];
            if let Some(format) = string_literal(rest.trim_start()) {
                formats.push(format);
            }
        }
    }
    formats
}

/// `text` の頭の文字列リテラル（`"…"`。エスケープを解く。行末の `\` は、次の行の頭の空白ごと飛ばす）。
/// 頭が `"` でなければ `None`
fn string_literal(text: &str) -> Option<String> {
    let mut chars = text.strip_prefix('"')?.chars().peekable();
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                '\n' => while chars.next_if(|ch| ch.is_whitespace()).is_some() {},
                other => value.push(other),
            },
            ch => value.push(ch),
        }
    }
    None
}

/// 書式を、文字と `{…}` の並びにする（`{{` `}}` は文字の `{` `}`）
pub fn pieces(format: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.next_if_eq(&'{').is_some() => pieces.push(Piece::Char('{')),
            '}' if chars.next_if_eq(&'}').is_some() => pieces.push(Piece::Char('}')),
            '{' => {
                let mut inside = String::new();
                while let Some(ch) = chars.next().filter(|&ch| ch != '}') {
                    inside.push(ch);
                }
                let debug = inside.ends_with(":?") || inside.ends_with(":#?");
                pieces.push(Piece::Any { debug });
            }
            ch => pieces.push(Piece::Char(ch)),
        }
    }
    pieces
}

/// `text` が、書式 `format` から出るどれかの行の一部（続いた部分）になりうるか。
///
/// `{…}` は何にでも合うので、それだけでは何でも通ってしまう（`cannot read {}: {error}` は `: ` を含む文字列すべてに
/// 合う）。そこで、次のどちらかのときだけ「なりうる」とする:
///
/// - 書式の文字（`{…}` でない所）に合う文字が、`text` の 4 割以上ある（文言の固定の部分が主なもの）。4 割は
///   今の場面から決めた目安: いちばん少ない `key guide: overview opened by a click on the status bar` が 4 割 4 分
///   （`{…}` の値が長い）、`… button was pressed` を `… button was clicked` に変えたものは 3 割
/// - `text` が書式の頭から始まり、最初の `{…}` までの文字を全部含み、その `{…}` が型の Debug の形（`{…:?}`）。
///   trace の行（`vim {event:?} …`）の Debug の形で待つ場面のため。Debug の形の中身は調べない
pub fn can_contain(format: &[Piece], text: &str) -> bool {
    let length = text.chars().count();
    let literal = most_literal(format, text);
    literal.is_some_and(|literal| literal > 0 && literal * 5 >= length * 2)
        || starts_with_debug_value(format, text)
}

/// `text` を `format` のどこかの続いた部分に合わせたとき、書式の文字に合う文字の数のいちばん多いもの
/// （合わせられなければ `None`）
fn most_literal(format: &[Piece], text: &str) -> Option<usize> {
    // 書式の何文字目まで合わせたか → そこまでに書式の文字に合った数のいちばん多いもの
    let mut best: Vec<Option<usize>> = vec![Some(0); format.len() + 1];
    close(format, &mut best);
    for ch in text.chars() {
        let mut next = vec![None; format.len() + 1];
        for (at, piece) in format.iter().enumerate() {
            let Some(count) = best[at] else {
                continue;
            };
            match *piece {
                Piece::Char(expected) if expected == ch => raise(&mut next[at + 1], count + 1),
                Piece::Char(_) => {}
                Piece::Any { .. } => raise(&mut next[at], count),
            }
        }
        close(format, &mut next);
        best = next;
    }
    best.into_iter().flatten().max()
}

/// `{…}` は空にも合うので、その先へも同じ数で進める
fn close(format: &[Piece], best: &mut [Option<usize>]) {
    for at in 0..format.len() {
        if let (Piece::Any { .. }, Some(count)) = (format[at], best[at]) {
            raise(&mut best[at + 1], count);
        }
    }
}

fn raise(slot: &mut Option<usize>, count: usize) {
    if slot.is_none_or(|old| old < count) {
        *slot = Some(count);
    }
}

/// `text` が書式の頭の文字を全部含んで始まり、そのすぐあとが Debug の形の `{…:?}` か
fn starts_with_debug_value(format: &[Piece], text: &str) -> bool {
    let Some(first_any) = format
        .iter()
        .position(|piece| matches!(piece, Piece::Any { .. }))
    else {
        return false;
    };
    let head: String = format[..first_any]
        .iter()
        .filter_map(|piece| match piece {
            Piece::Char(ch) => Some(*ch),
            Piece::Any { .. } => None,
        })
        .collect();
    !head.is_empty() && format[first_any] == Piece::Any { debug: true } && text.starts_with(&head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_scene::Step;

    /// 場面がログで探す文字列は、zz の `src/` のどれかのログの書式から出うること（`src/` の文言を変えて場面を
    /// 直し忘れたら、流さなくても CI で分かる）。アプリの中で流す場面も、OS 越しに流す場面も見る
    #[test]
    fn every_logged_text_in_the_scenes_can_come_from_src() {
        let formats = log_formats(&crate::root().join("src"));
        assert!(formats.len() > 20, "ログの書式を読めていない");
        let scenes_dir = crate::root().join("scenes");
        let mut scenes = zz_scene::load_dir(&scenes_dir, &[]).unwrap();
        scenes.extend(zz_scene::load_dir(&scenes_dir.join(zz_scene::OS_SCENES_DIR), &[]).unwrap());
        let mut checked = 0;
        for (name, scene) in &scenes {
            for step in &scene.steps {
                let (Step::Log(text) | Step::WaitLog { text, .. }) = step else {
                    continue;
                };
                assert!(
                    formats.iter().any(|format| can_contain(format, text)),
                    "{name}: {text:?} は src/ のどのログの書式からも出ない"
                );
                checked += 1;
            }
        }
        assert_ne!(checked, 0);
    }

    #[test]
    fn reads_the_format_after_the_log_macros() {
        let source = r#"
            log::debug!("find bar: match {} of {} selected at {}", a, b, c);
            log::info!(
                "not saved: {} was \"changed\" \
                 elsewhere",
                path
            );
            log::warn!(target: "x", "skipped");
            log::error!("{{literal}} {value:?}");
        "#;
        let mut formats = formats_in(source);
        formats.sort();
        assert_eq!(
            formats,
            [
                "find bar: match {} of {} selected at {}",
                "not saved: {} was \"changed\" elsewhere",
                "{{literal}} {value:?}",
            ]
        );
        assert_eq!(
            pieces("{{a}} {b:?}c{}"),
            [
                Piece::Char('{'),
                Piece::Char('a'),
                Piece::Char('}'),
                Piece::Char(' '),
                Piece::Any { debug: true },
                Piece::Char('c'),
                Piece::Any { debug: false },
            ]
        );
    }

    #[test]
    fn matches_a_part_of_a_line_the_format_can_write() {
        let format = pieces("find bar: the {button} button was pressed ({outcome})");
        assert!(can_contain(
            &format,
            "find bar: the replace-all button was pressed (done)"
        ));
        assert!(can_contain(&format, "the apply button was pressed"));
        assert!(can_contain(
            &format,
            "find bar: the apply button was pressed (refused, the tab is read only)"
        ));
        // 文言の固定の部分を変えたら合わない
        assert!(!can_contain(
            &format,
            "find bar: the replace-all button was clicked (done)"
        ));
        assert!(!can_contain(&format, "find bar: The apply button"));
        // `{…}` だけに合うもの、`{…}` が多くを占めるものは合わない
        assert!(!can_contain(&pieces("{message}"), "anything"));
        let read = pieces("cannot read {}: {error}");
        assert!(!can_contain(&read, "find bar: the button was clicked"));
        assert!(can_contain(&read, "cannot read a.txt: denied"));
        let saved = pieces("not saved: {} was changed elsewhere since it was read (read {:?})");
        assert!(can_contain(&saved, "sample.txt was changed elsewhere"));
    }

    #[test]
    fn a_debug_value_after_the_head_of_the_format_is_not_checked() {
        let format = pieces("vim {event:?} {mode:?} -> {:?}");
        assert!(can_contain(
            &format,
            "vim Key(KeyInput { key: Char('G'), modifier: None"
        ));
        assert!(!can_contain(&format, "vi Key(KeyInput { key: Char('G')"));
        // Debug の形でない `{…}` の中身は、半分より多くを占めれば合わない
        let display = pieces("open {} as {}");
        assert!(!can_contain(&display, "open a-very-long-file-name.txt"));
    }
}
