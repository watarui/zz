//! Vim の `:` コマンドのうち、ファイル・外部コマンドに触れる依頼を当てる。
//!
//! `:sav` `:e!` `:pwd` `:r` `:!` `:{範囲}!` `:norm`。外部コマンドは今のファイルのフォルダで、
//! 裏で動かす（待っている間も打てる）。

use std::ops::Range;
use std::path::PathBuf;

use gpui_kit::base::input::{Rope, RopeExt as _};
use gpui_kit::{App, Context, Window};
use zz_core::app::document::Verdict;
use zz_core::text::first_difference;
use zz_core::transform::command_output::{fit_filter_output, inserted_lines};
use zz_core::vim::{Event, InsertSource, Key, KeyInput, Overwrite};

use super::DocumentView;
use super::editor::TextChange;
use super::messages::Severity;
use crate::i18n::{t, tf};
use crate::rope_text::RopeText;

/// `:!` の出力をステータスバーに出すときの長さの上限（文字）
const OUTPUT_PREVIEW: usize = 200;

/// 外部コマンドを待っている間にテキストが変わって、結果を当てなかったときの知らせ（英語。対訳表のキー）
const TEXT_CHANGED_WHILE_WAITING: &str =
    zz_core::text!("The text changed while waiting, so the result was not applied");

/// `:r !` の出力を、待っている間に変わったテキスト（`now`）の `at` に、まだ行として差し込めるか。
///
/// 差し込む位置より前が変わっていなければ、`at` は同じ行の境目を指したまま。最後の行（改行で終わらない）の
/// 後ろに差し込むとき（`newline_before`）は、その行の後ろに文字が足されていないことも要る（行の途中に入れない）
fn still_insertable(before: &Rope, now: &Rope, at: usize, newline_before: bool) -> bool {
    let unchanged_before =
        first_difference(&RopeText(before), &RopeText(now)).is_none_or(|changed| changed >= at);
    let at_line_end = !newline_before || at == now.len() || now.char_at(at) == Some('\n');
    unchanged_before && at_line_end
}

/// 外部コマンドの出力を、ステータスバーに出す 1 行にする（改行は ⏎ にし、長ければ切る）
fn output_preview(output: &str) -> String {
    let flat = output.trim_end().replace('\n', " ⏎ ");
    if flat.chars().count() > OUTPUT_PREVIEW {
        let mut short: String = flat.chars().take(OUTPUT_PREVIEW).collect();
        short.push('…');
        short
    } else if flat.is_empty() {
        t("(no output)").to_string()
    } else {
        flat
    }
}

impl DocumentView {
    /// 相対パス・外部コマンド・保存先を尋ねるダイアログの基準にするフォルダ（今のファイルのフォルダ。
    /// なければ・消えていればホーム、ホームも決まっていなければ `/`）
    pub(super) fn base_directory(&self) -> PathBuf {
        self.document
            .path()
            .and_then(std::path::Path::parent)
            .filter(|folder| self.host.is_dir(folder))
            .map(std::path::Path::to_path_buf)
            .or_else(|| self.host.home_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    /// `:sav ファイル` `:sav! ファイル`
    pub(super) fn save_as_name(
        &mut self,
        name: &str,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = crate::paths::resolve(name, Some(&self.base_directory()));
        // 書けなかったことは、書く関数がステータスバーに知らせる
        let _saved = self.write_to(path, overwrite, window, cx);
    }

    /// `:e!`
    pub(super) fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.path().is_none() {
            self.notify_message(t("The file has not been saved"), Severity::Error);
            return;
        }
        self.reopen(self.document.encoding(), window, cx);
    }

    /// `:pwd`
    pub(super) fn show_directory(&mut self) {
        let directory =
            crate::paths::abbreviate(&self.base_directory(), self.host.home_dir().as_deref());
        self.notify_message(directory, Severity::Info);
    }

    /// `:r ファイル` `:r !コマンド`
    pub(super) fn insert_from(
        &mut self,
        source: InsertSource,
        at: usize,
        newline_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self.base_directory();
        match source {
            InsertSource::File(name) => {
                let path = crate::paths::resolve(&name, Some(&directory));
                match self.host.load_file(&path) {
                    Ok((_, document)) => {
                        self.insert_lines_at(&document.text, at, newline_before, window, cx);
                    }
                    Err(error) => {
                        self.notify_message(
                            tf!("Cannot read {}: {}", name, error),
                            Severity::Error,
                        );
                    }
                }
            }
            InsertSource::Shell(command) => {
                // 待っている間に打った分で差し込む位置がずれていないか、終わってから比べる（Rope の写しは安い）
                let before = self.state.read(cx).text().clone();
                self.spawn_command(
                    command,
                    String::new(),
                    move |this, output, window, cx| {
                        let now = this.state.read(cx).text();
                        if !still_insertable(&before, now, at, newline_before) {
                            this.notify_message(t(TEXT_CHANGED_WHILE_WAITING), Severity::Error);
                            cx.notify();
                            return;
                        }
                        this.insert_lines_at(&output, at, newline_before, window, cx);
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// 読んだもの・出力を行として差し込む
    fn insert_lines_at(
        &mut self,
        content: &str,
        at: usize,
        newline_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let insertion = inserted_lines(content, at, newline_before);
        let change = TextChange::Replace {
            range: at..at,
            text: &insertion.text,
        };
        // 待っている間に読み取り専用になっていれば、差し込まない（知らせるのは `change_text`）
        if self.change_text(change, window, cx) == Verdict::Block {
            return;
        }
        // カーソルは差し込んだ最初の行へ（Vim と同じ）
        self.select(insertion.cursor..insertion.cursor, cx);
        cx.notify();
    }

    /// `:!コマンド`
    pub(super) fn run_shell(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_command(
            command,
            String::new(),
            |this, output, _, cx| {
                this.notify_message(output_preview(&output), Severity::Info);
                cx.notify();
            },
            window,
            cx,
        );
    }

    /// `:{範囲}!コマンド`
    pub(super) fn filter(
        &mut self,
        range: Range<usize>,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.text_in(&range, cx);
        let had_newline = input.ends_with('\n');
        self.spawn_command(
            command,
            input.clone(),
            move |this, output, window, cx| {
                // 待っている間に変わっていたら当てない
                if this.text_in(&range, cx) != input {
                    this.notify_message(t(TEXT_CHANGED_WHILE_WAITING), Severity::Error);
                    cx.notify();
                    return;
                }
                let output = fit_filter_output(output, had_newline);
                let change = TextChange::Replace {
                    range: range.clone(),
                    text: &output,
                };
                if this.change_text(change, window, cx) == Verdict::Block {
                    return;
                }
                this.select(range.start..range.start, cx);
                cx.notify();
            },
            window,
            cx,
        );
    }

    /// 範囲の文字列（テキストの外にはみ出す分は切る）
    fn text_in(&self, range: &Range<usize>, cx: &App) -> String {
        let text = self.state.read(cx).text();
        let end = range.end.min(text.len());
        text.slice(range.start.min(end)..end).to_string()
    }

    /// 外部コマンドを裏で動かし、成功したら `done` を呼ぶ。失敗したらステータスバーに出す
    fn spawn_command(
        &mut self,
        command: String,
        input: String,
        done: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self.base_directory();
        self.notify_message(tf!("Running: {}", command), Severity::Info);
        cx.notify();
        let job = self.host.run_command(&command, input, &directory);
        // 持っておく（`detach` しない）。タブを閉じる・次のコマンドを動かすと捨てられ、プロセスも止まる。
        // 前のコマンドの結果が、あとから当たることもない
        self.running_command = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // 終わった。このあとに `.await` はないので、ここで自分を捨てても取り消しにはならない
                this.running_command = None;
                match result {
                    Ok(output) => done(this, output, window, cx),
                    Err(error) => {
                        this.notify_message(format!("{command}: {error}"), Severity::Error);
                        cx.notify();
                    }
                }
            });
        }));
    }

    /// `:norm キー`。各行で `{行}G0` のあとにキーを押し、最後に Esc で抜ける。
    /// キーで行が増えたり減ったりするので、その分だけ次の行をずらす（`lines` は昇順）
    pub(super) fn run_normal(
        &mut self,
        lines: Vec<usize>,
        keys: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = |this: &Self, cx: &Context<Self>| this.state.read(cx).text().lines_len();
        let mut shift: isize = 0;
        for line in lines {
            let Some(target) = line.checked_add_signed(shift) else {
                break;
            };
            if target >= count(self, cx) {
                break;
            }
            let before = count(self, cx);
            let at = self.now();
            let position = format!("{}G0", target + 1);
            for ch in position.chars().chain(keys.chars()) {
                let handled = self.send(Event::Key(KeyInput::plain(Key::Char(ch), at)), window, cx);
                // Insert モードの文字は Vim が受け取らない（ふだんはエディタコンポーネントが入れる）ので、ここで入れる
                if !handled {
                    let selection = self.state.read(cx).selected_range();
                    let typed = ch.to_string();
                    let change = TextChange::Replace {
                        range: selection,
                        text: &typed,
                    };
                    self.change_text(change, window, cx);
                }
            }
            self.send(Event::Key(KeyInput::plain(Key::Escape, at)), window, cx);
            let after = count(self, cx);
            shift += isize::try_from(after).unwrap_or(isize::MAX)
                - isize::try_from(before).unwrap_or(isize::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_preview_puts_the_lines_on_one_line() {
        assert_eq!(output_preview("a.txt\nb.txt\n"), "a.txt ⏎ b.txt");
    }

    #[test]
    fn output_preview_cuts_long_output_with_an_ellipsis() {
        let preview = output_preview(&"あ".repeat(OUTPUT_PREVIEW + 1));
        assert_eq!(preview.chars().count(), OUTPUT_PREVIEW + 1);
        assert!(preview.ends_with('…'));
        let exact = "x".repeat(OUTPUT_PREVIEW);
        assert_eq!(output_preview(&exact), exact);
    }

    #[test]
    fn output_preview_of_blank_output_says_there_was_none() {
        assert_eq!(output_preview(""), "(no output)");
        assert_eq!(output_preview("\n\n"), "(no output)");
    }

    /// `one\ntwo\n` の 2 行目の頭（4）に差し込むよう頼んだあとで変わったテキスト
    fn insertable_at_line_start(now: &str) -> bool {
        still_insertable(&Rope::from("one\ntwo\n"), &Rope::from(now), 4, false)
    }

    #[test]
    fn changes_after_the_insertion_point_keep_it() {
        assert!(insertable_at_line_start("one\ntwo\n"));
        assert!(insertable_at_line_start("one\nwo\n"));
        assert!(insertable_at_line_start("one\ntwo\nthree\n"));
        assert!(insertable_at_line_start("one\n"));
    }

    #[test]
    fn changes_before_the_insertion_point_lose_it() {
        assert!(!insertable_at_line_start("ne\ntwo\n"));
        assert!(!insertable_at_line_start("zero\none\ntwo\n"));
        // 行をつないだ（差し込む行の境目がなくなった）
        assert!(!insertable_at_line_start("one two\n"));
        assert!(!insertable_at_line_start(""));
    }

    #[test]
    fn inserting_after_the_last_line_needs_nothing_added_to_that_line() {
        let insertable =
            |now: &str| still_insertable(&Rope::from("one"), &Rope::from(now), 3, true);
        assert!(insertable("one"));
        // 改行と次の行を足しただけなら、その前（`one` の後ろ）に差し込める
        assert!(insertable("one\nmore"));
        assert!(!insertable("onex"));
        assert!(!insertable("on"));
    }
}
