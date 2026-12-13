//! Vim の Ex コマンドのうち、ファイル・外部コマンドに触れる依頼を当てる。
//!
//! `:sav` `:w ファイル` `:e!` `:pwd` `:r` `:!` `:{範囲}!` `:norm`。外部コマンドは今のファイルのフォルダで、
//! 裏で動かす（待っている間も打てる）。基準のフォルダがあるか・ファイルの中身は I/O ワーカーに頼み、届いてから
//! 続ける。

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui_kit::base::input::RopeExt as _;
use gpui_kit::{App, Context, Window};
use zz_core::app::document::{Verdict, WriteIf, WriteTarget};
use zz_core::i18n::Message;
use zz_core::key::{Key, KeyInput};
use zz_core::message;
use zz_core::transform::command_output::{
    fit_filter_output, inserted_lines, output_preview, still_insertable,
};
use zz_core::user_text::UserText;
use zz_core::vim::{Event, InsertSource, KeptJumps, ModeKind, NormalLines, Overwrite};

use super::DocumentView;
use super::editor::TextChange;
use super::notices::Shown;
use super::saving::AfterSave;
use crate::external_command::CommandFailure;
use crate::host::{HostFuture, ReadAs};
use crate::rope_text::RopeText;

/// 外部コマンドを待っている間にテキストが変わって、結果を当てなかったときの知らせ（英語。対訳表のキー）
const TEXT_CHANGED_WHILE_WAITING: &str =
    zz_core::text!("The text changed while waiting, so the result was not applied");

impl DocumentView {
    /// 相対パス（`:e` `:sav` `:r`）・外部コマンド・保存先を尋ねるダイアログの基準にするフォルダ（今のファイルの
    /// フォルダ。なければ・消えていればホーム、ホームも決まっていなければ `/`）。フォルダがあるかは I/O ワーカーで
    /// 調べるので、決まったら届く（頼んだときのファイルのフォルダで決める）
    pub(crate) fn base_directory(&self) -> HostFuture<PathBuf> {
        let folder = self
            .document
            .path()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let fallback = self.host.home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let Some(folder) = folder else {
            return Box::pin(std::future::ready(fallback));
        };
        let probing = self.host.probe(&folder);
        Box::pin(async move {
            if probing.await.is_folder() {
                folder
            } else {
                fallback
            }
        })
    }

    /// `:e` `:sav` `:r` に書かれた名前をパスにする（[`crate::paths::resolve`]）。相対パスなら、基準のフォルダ
    /// （[`Self::base_directory`]）が届いてから決まる。絶対パス（`~/` も）なら基準のフォルダを調べない（今のファイルの
    /// フォルダのレーンが止まっていても進む）
    pub(crate) fn resolve_name(&self, name: &str) -> HostFuture<PathBuf> {
        let home = self.host.home_dir();
        let named = crate::paths::resolve(name, Path::new(""), home.as_deref());
        if named.is_absolute() {
            return Box::pin(std::future::ready(named));
        }
        let base = self.base_directory();
        Box::pin(async move { base.await.join(named) })
    }

    /// 書かれた名前をパスにし（[`Self::resolve_name`]）、届いたら `then` をする（閉じたタブには何もしない）
    fn with_resolved_name(
        &self,
        name: &str,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resolving = self.resolve_name(name);
        cx.spawn_in(window, async move |this, cx| {
            let path = resolving.await;
            let _ = this.update_in(cx, |this, window, cx| then(this, path, window, cx));
        })
        .detach();
    }

    /// `:sav ファイル` `:sav! ファイル`（名前をパスにしてから続ける）
    pub(super) fn save_as_name(
        &mut self,
        name: &str,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_resolved_name(
            name,
            move |this, path, window, cx| this.save_as_path(path, overwrite, window, cx),
            window,
            cx,
        );
    }

    /// `:sav` の、パスにしたあと
    fn save_as_path(
        &mut self,
        path: PathBuf,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.path() != Some(path.as_path()) && self.refuse_while_busy() {
            return;
        }
        let named = path.clone();
        let then = move |this: &mut Self,
                         target: WriteTarget,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            // 今のファイルと同じ名前（リンクを通しても）は、`:w` と同じ段取りで書く（ほかで書き換えられた・ほかで
            // 作り直されたファイルには、`!` なしで書かない。Neovim も `:w` と同じく止める）
            if target == WriteTarget::OwnFile {
                this.save_then(AfterSave::Stay, overwrite, window, cx);
                return;
            }
            // ほかの名前で、もう何かあるなら `!` なしで書かない（Neovim の E13）: 書く仕事が書く直前に確かめる。
            // 固定長のレコードの形に合わず尋ねるなら、その前にも調べて確かめる（書かないと決まったら尋ねない）。
            // 書けなかったこと・書かなかったことは、書く関数がステータスバーに知らせる（名前は出さない）
            let condition = vacant_unless_forced(overwrite);
            let checked = Some((path.clone(), condition));
            let write = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.write_to(path, condition, overwrite, AfterSave::Stay, window, cx);
            };
            this.confirm_records_then(overwrite, checked, write, window, cx);
        };
        self.with_write_target(&named, then, window, cx);
    }

    /// `:w ファイル` `:w! ファイル`: このタブの名前を変えずに、テキストをそのファイルに書く（Neovim と同じ）。
    /// 今のファイルと同じ名前（リンクを通しても）なら `:w` と同じ。ほかの名前で、もう何かあるなら `!` なしでは
    /// 書かない（Neovim の E13）。読み取り専用のタブでも、ほかのファイルには書く（`:sav` と同じ）。
    /// 無題のタブでは `:sav` と同じく、そのファイルのタブにする（Neovim も、名前のないバッファーに名前を付ける）
    pub(super) fn write_copy_named(
        &mut self,
        name: &str,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.path().is_none() {
            self.save_as_name(name, overwrite, window, cx);
            return;
        }
        self.with_resolved_name(
            name,
            move |this, path, window, cx| this.write_copy_path(path, overwrite, window, cx),
            window,
            cx,
        );
    }

    /// `:w ファイル` の、パスにしたあと
    fn write_copy_path(
        &mut self,
        path: PathBuf,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let named = path.clone();
        let then = move |this: &mut Self,
                         target: WriteTarget,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            if target == WriteTarget::OwnFile {
                this.save_then(AfterSave::Stay, overwrite, window, cx);
                return;
            }
            // もう何かあるかは、書く仕事が書く直前に確かめる（`:sav` と同じ）。書けなかったこと・書かなかったことは、
            // 書く関数がステータスバーに知らせる（名前は出さない）
            let checked = Some((path.clone(), vacant_unless_forced(overwrite)));
            let write = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.write_copy_to(path, overwrite, cx);
            };
            this.confirm_records_then(overwrite, checked, write, window, cx);
        };
        self.with_write_target(&named, then, window, cx);
    }

    /// `:e!`
    pub(super) fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.path().is_none() {
            self.show_notice(Shown::error(&Message::new("The file has not been saved")));
            return;
        }
        self.reopen(self.document.encoding(), window, cx);
    }

    /// `:pwd`（基準のフォルダが届いてから出す）
    pub(super) fn show_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self.base_directory();
        cx.spawn_in(window, async move |this, cx| {
            let directory = directory.await;
            let _ = this.update(cx, |this, cx| {
                let shown = crate::paths::abbreviate(&directory, this.host.home_dir().as_deref());
                this.show_notice(Shown::info(&message!("{}", shown)));
                cx.notify();
            });
        })
        .detach();
    }

    /// `:r ファイル` `:r !コマンド`。ファイルは I/O ワーカーで読み、外部コマンドは裏で動かす。どちらも、届いたときに
    /// 待っている間にテキストが変わっていれば差し込まない
    pub(super) fn insert_from(
        &mut self,
        source: InsertSource,
        at: usize,
        newline_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 待っている間に打った分で差し込む位置がずれていないか、届いてから比べる（Rope の写しは安い）
        let before = self.editor.read(cx).text().clone();
        match source {
            InsertSource::File(name) => {
                let resolving = self.resolve_name(&name);
                let host = self.host.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let path = resolving.await;
                    let read = host.read_file(&path, ReadAs::Detect).await;
                    let _ = this.update_in(cx, |this, window, cx| match read.file {
                        Ok(document) => {
                            this.insert_arrived(
                                &before,
                                &document.text,
                                at,
                                newline_before,
                                window,
                                cx,
                            );
                        }
                        Err(error) => {
                            this.show_notice(Shown::error(&message!(
                                "Cannot read {}: {}",
                                name,
                                error
                            )));
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            InsertSource::External(command) => {
                self.spawn_command(
                    External::Read,
                    command,
                    String::new(),
                    move |this, output, window, cx| {
                        this.insert_arrived(&before, &output, at, newline_before, window, cx);
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// `:r` で届いた中身を行として差し込む。待っている間にテキストが変わって差し込む位置がずれたら（`before` は頼んだ
    /// ときのテキスト）、差し込まずに知らせる
    fn insert_arrived(
        &mut self,
        before: &gpui_kit::base::input::Rope,
        content: &str,
        at: usize,
        newline_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 日本語入力で変換している途中なら、変換中の文字（履歴にまだ入っていない）と入れ替わるので、
        // 待っている間に変わったのと同じく差し込まない
        let editor = self.editor.read(cx);
        let now = RopeText(editor.text());
        if editor.is_composing() || !still_insertable(&RopeText(before), &now, at, newline_before) {
            self.show_notice(Shown::error(&Message::new(TEXT_CHANGED_WHILE_WAITING)));
            cx.notify();
            return;
        }
        // 中身は Vim の外から届く（待っている間に Insert モードで打っているかもしれない）。
        // 待っている間に読み取り専用になっていれば、差し込まない（知らせるのは `admit_edit`）
        let insertion = inserted_lines(content, at, newline_before);
        let typing = self.typing_at(cx);
        let change = TextChange::Replace {
            range: at..at,
            text: &insertion.text,
        };
        if self.change_text_outside_vim(change, window, cx) == Verdict::Allow {
            // カーソルは差し込んだ最初の行へ（Vim と同じ）。打っている途中（Insert・置換モード）なら、
            // 打っている所のまま
            let cursor = typing.map_or(insertion.cursor, |typing| {
                moved_through(typing, &(at..at), insertion.text.len())
            });
            self.select(cursor..cursor, cx);
            cx.notify();
        }
    }

    /// `:!コマンド`
    pub(super) fn run_external(
        &mut self,
        command: UserText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_command(
            External::Run,
            command,
            String::new(),
            |this, output, _, cx| {
                let preview = output_preview(&output).map_or_else(
                    || Message::new("(no output)"),
                    |preview| message!("{}", preview),
                );
                this.show_notice(Shown::info(&preview));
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
        command: UserText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.text_in(&range, cx);
        let had_newline = input.ends_with('\n');
        self.spawn_command(
            External::Filter,
            command,
            input.clone(),
            move |this, output, window, cx| {
                // 待っている間に変わっていたら当てない（日本語入力で変換している途中も、変換中の文字と入れ替わるので
                // 当てない）
                if this.editor.read(cx).is_composing() || this.text_in(&range, cx) != input {
                    this.show_notice(Shown::error(&Message::new(TEXT_CHANGED_WHILE_WAITING)));
                    cx.notify();
                    return;
                }
                let output = fit_filter_output(output, had_newline);
                let typing = this.typing_at(cx);
                if output == input {
                    // 待っている間に読み取り専用になっていれば、ほかの出力のときと同じく何もしない（知らせるのは
                    // `admit_edit`）
                    if this.admit_edit(cx) == Verdict::Block {
                        return;
                    }
                    // 何も変えなくても、Neovim は段を作り、やり直せる段を捨てる（zz は段を作らないが、同じく捨てる）
                    this.drop_redo(cx);
                } else {
                    let change = TextChange::Replace {
                        range: range.clone(),
                        text: &output,
                    };
                    // 出力は Vim の外から届く（待っている間に Insert モードで打っているかもしれない）
                    if this.change_text_outside_vim(change, window, cx) == Verdict::Block {
                        return;
                    }
                }
                // 打っている途中（Insert・置換モード）なら、カーソルは打っている所のまま
                let cursor = typing.map_or(range.start, |typing| {
                    moved_through(typing, &range, output.len())
                });
                this.select(cursor..cursor, cx);
                cx.notify();
            },
            window,
            cx,
        );
    }

    /// Vim の Insert・置換モードで打っている途中なら、そのカーソル（外部コマンドの出力が届いても、カーソルを
    /// 出力の所へ動かさない）
    fn typing_at(&self, cx: &App) -> Option<usize> {
        self.active_vim_mode()
            .is_some_and(ModeKind::types_text)
            .then(|| self.editor.read(cx).cursor())
    }

    /// 範囲の文字列（テキストの外にはみ出す分は切る）
    fn text_in(&self, range: &Range<usize>, cx: &App) -> String {
        let text = self.editor.read(cx).text();
        let end = range.end.min(text.len());
        text.slice(range.start.min(end)..end).to_string()
    }

    /// 外部コマンドを裏で動かし、成功したら `done` を呼ぶ。失敗したらステータスバーに出す。
    /// 動かし始めた・終わったことをログに書く（`external` は使い方。コマンドの文・入力・出力は書かない）
    fn spawn_command(
        &mut self,
        external: External,
        command: UserText,
        input: String,
        done: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::debug!(
            "ex.external_started kind={} input_bytes={}",
            external.name(),
            input.len()
        );
        let started = Instant::now();
        let directory = self.base_directory();
        self.show_notice(Shown::info(&message!("Running: {}", command)));
        cx.notify();
        let host = self.host.clone();
        // 持っておく（`detach` しない）。タブを閉じる・次のコマンドを動かすと捨てられ、プロセスも止まる。
        // 前のコマンドの結果が、あとから当たることもない。作業フォルダが届くまでは動かさない
        self.vim.run(cx.spawn_in(window, async move |this, cx| {
            let directory = directory.await;
            let job = host.run_external_command(&command, input, &directory);
            let result = finished(job.await, started);
            let _ = this.update_in(cx, |this, window, cx| {
                // 終わった。このあとに `.await` はないので、ここで自分を捨てても取り消しにはならない
                this.vim.finished();
                match result {
                    Ok(output) => done(this, output, window, cx),
                    Err(error) => {
                        this.show_notice(Shown::error(&message!(
                            "{}: {}",
                            command.as_str(),
                            error
                        )));
                        cx.notify();
                    }
                }
            });
        }));
    }

    /// `:norm キー`。各行で `{行}G0` のあとにキーを押し、最後に Esc で抜ける（範囲がなければ今のカーソルで押す）。
    /// キーで行が増えたり減ったりするので、その分だけ次の行をずらす（`lines` は昇順）。
    /// 元に戻す履歴では、全部の行の変更を 1 段にする（中の `u` は、それまでのこの段の変更を戻し、そのあとの変更を
    /// 新しい段にする。Neovim と同じ）。キーが失敗したら（モーションが動けない・戻す段がない）、その行の残りのキーは
    /// 押さず、次の行へ進む（Neovim と同じ）。
    ///
    /// キーでコマンドライン（`:` `/` `?`）を開いたら、その行の残りのキーはその入力で、本文には入れない。行のキーが
    /// 終わっても開いていれば取りやめる（Neovim と同じ。キーは 1 行の入力欄で打ったものなので、確定する Enter は
    /// 入らない）。開いたコマンドラインは、入力欄にもパレットにも出さず、フォーカスも移さない（押している間かは
    /// [`zz_core::vim::Vim::pressing_normal`]）。
    ///
    /// `:g` から頼まれたら（`global_jumps`）、押したキーの飛ぶ移動は覚えず、押し終えたら `global_jumps` の `''` と
    /// ジャンプリストに戻す。その `''` は、最初の行の最初のコマンドを打ち終えたときに決める（Neovim と同じ）
    pub(super) fn run_normal(
        &mut self,
        lines: NormalLines,
        keys: &str,
        mut global_jumps: Option<KeptJumps>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = |this: &Self, cx: &Context<Self>| this.editor.read(cx).text().lines_len();
        let mut shift: isize = 0;
        self.begin_history_step(cx);
        // 打つキーは使用回数に数えない（`:norm` そのものは数えた）
        self.vim.uncounted += 1;
        self.vim.machine.normal_keys_started();
        let lines = match lines {
            NormalLines::Cursor => vec![None],
            NormalLines::Starts(lines) => lines.into_iter().map(Some).collect(),
        };
        for line in lines {
            let before = count(self, cx);
            let at = self.vim.now();
            if let Some(line) = line {
                let Some(target) = line.checked_add_signed(shift) else {
                    break;
                };
                if target >= before {
                    break;
                }
                // 行頭へ動く `G` は、飛ぶ移動として覚えない（Neovim は `:norm` の行へカーソルを置くだけ）
                let kept = self.vim.machine.kept_jumps();
                for ch in format!("{}G0", target + 1).chars() {
                    self.send_to_vim(Event::Key(KeyInput::plain(Key::Char(ch), at)), window, cx);
                }
                self.vim.machine.restore_jumps(kept);
            }
            for ch in keys.chars() {
                let handled =
                    self.send_to_vim(Event::Key(KeyInput::plain(Key::Char(ch), at)), window, cx);
                self.settle_global_jump(global_jumps.as_mut(), cx);
                // 開いたコマンドラインには Enter が届かないので、残りのキーは打たずに下で取りやめる
                if (handled && self.vim.failed) || self.vim.machine.command_line().is_some() {
                    break;
                }
                // Insert モードの文字は Vim が受け取らない（ふだんはエディタコンポーネントが入れる）ので、ここで入れる
                if !handled {
                    let selection = self.editor.read(cx).selected_range();
                    let typed = ch.to_string();
                    let change = TextChange::Replace {
                        range: selection,
                        text: &typed,
                    };
                    self.change_text(change, window, cx);
                }
            }
            // コマンドラインは Esc を受け取らない（ふだんは入力欄が受ける）ので、取りやめを渡す
            if self.vim.machine.command_line().is_some() {
                self.send_to_vim(Event::CommandLineCancelled, window, cx);
            }
            self.send_to_vim(Event::Key(KeyInput::plain(Key::Escape, at)), window, cx);
            // 打ちかけ・Insert モードのまま行のキーが終わったら、Esc で最初のコマンドを終える
            self.settle_global_jump(global_jumps.as_mut(), cx);
            // `c)` などで Insert モードを抜けたあとの `''` は、次の行へ動く前のここで決める（Neovim は抜けたときに決める）
            let cursor = self.shown_cursor(cx);
            self.vim
                .machine
                .settle_jump(&RopeText(self.editor.read(cx).text()), cursor);
            let after = count(self, cx);
            shift += isize::try_from(after).unwrap_or(isize::MAX)
                - isize::try_from(before).unwrap_or(isize::MAX);
        }
        if let Some(kept) = global_jumps {
            self.vim.machine.restore_jumps(kept);
        }
        // `Ctrl-O` で打った `:norm` なら、ここで Insert モードへ戻る
        self.send_to_vim(Event::NormalKeysFinished, window, cx);
        self.vim.uncounted -= 1;
        self.commit_history_step(cx);
    }

    /// `:g/pattern/norm` のキーで 1 つのコマンドを打ち終えていたら、押し終えたあとに戻す `''`（`global_jumps`）を
    /// 今のカーソルで決める（決めるのは最初の 1 度だけ。Neovim の `checkpcmark`）
    fn settle_global_jump(&self, global_jumps: Option<&mut KeptJumps>, cx: &App) {
        let Some(kept) = global_jumps else {
            return;
        };
        if self.vim.machine.ended_command() {
            kept.settle(
                &RopeText(self.editor.read(cx).text()),
                self.shown_cursor(cx),
            );
        }
    }
}

/// 外部コマンドの使い方（ログの `ex.external_started kind=`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum External {
    /// `:!コマンド`（出力をステータスバーに出す）
    Run,
    /// `:r !コマンド`（出力を差し込む）
    Read,
    /// `:{範囲}!コマンド`（範囲を入力に渡し、出力で置き換える）
    Filter,
}

impl External {
    const fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Read => "read",
            Self::Filter => "filter",
        }
    }
}

/// 外部コマンドが終わった: 成否・終了コード・かかった時間・出力の大きさをログに書き（成功は debug、失敗は warn。
/// コマンドの文と出力・失敗の文は書かない）、失敗は利用者に見せる文にする
/// `range` を長さ `inserted` の文字列に置き換えたあとの、`offset` の所（範囲の後ろならずらし、範囲の中なら範囲の頭）
fn moved_through(offset: usize, range: &Range<usize>, inserted: usize) -> usize {
    if offset >= range.end {
        offset - range.len() + inserted
    } else {
        offset.min(range.start)
    }
}

fn finished(result: Result<String, CommandFailure>, started: Instant) -> Result<String, String> {
    let ms = started.elapsed().as_millis();
    match result {
        Ok(output) => {
            log::debug!(
                "ex.external_finished ok=true code=0 ms={ms} output_bytes={}",
                output.len()
            );
            Ok(output)
        }
        Err(failure) => {
            log::warn!(
                "ex.external_finished ok=false code={} ms={ms}",
                failure
                    .code
                    .map_or_else(|| "none".to_string(), |code| code.to_string())
            );
            Err(failure.message.into_inner())
        }
    }
}

/// ほかの名前に書くときの、書いてよい条件: `!` がなければ、名前に何もないときだけ書く（Neovim の E13）
const fn vacant_unless_forced(overwrite: Overwrite) -> WriteIf {
    match overwrite {
        Overwrite::Unforced => WriteIf::Vacant,
        Overwrite::Forced => WriteIf::Always,
    }
}
