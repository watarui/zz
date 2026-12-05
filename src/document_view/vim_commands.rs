//! Vim の状態機械に起きたこと（キー・選択の変化・クリップボード）を渡し、返った依頼（[`Command`]）を当てる。
//!
//! effects as data の解釈器。エディタコンポーネントへの選択・置き換え・元に戻す、ほかの機能（コマンドライン・
//! 付帯情報・タブの並び）への頼みに直す。`:` コマンドのうちファイルや外部コマンドを扱うものは `ex_effects`。
//! 読み取り専用のタブでは、テキストを変える操作を通さず（[`Verdict::Block`]）、Vim を操作の前に戻す。

use std::ops::Range;

use gpui_kit::base::input::{Backspace, Enter, IndentInline, Redo, Undo};
use gpui_kit::component::input::EditorState;
use gpui_kit::{Context, Window};
use zz_core::app::document::{Access, Document, DocumentEvent, Verdict};
use zz_core::config::AppConfig;
use zz_core::text::TextSource as _;
use zz_core::vim::{Command, Event, Reaction, Settings, View, Viewport};

use super::command_line::ExUi;
use super::editor::TextChange;
use super::saving::AfterSave;
use super::{DocumentView, ViewEvent, annotations};
use crate::rope_text::RopeText;

/// 設定と付帯情報から Vim の設定を作る（字下げの幅は、このタブで `:set ts` したならその幅）
pub(super) fn vim_settings(config: &AppConfig, document: &Document) -> Settings {
    Settings {
        escape_sequences: config.vim.escape_sequences.clone(),
        escape_timeout_ms: u64::from(config.vim.escape_timeout_ms),
        shift_width: document.tab_width(config),
        clipboard: config.vim.clipboard,
    }
}

/// エディタコンポーネントに見えている行を Vim に渡す形にする（まだ描いていなければ既定の値）。
///
/// エディタコンポーネントの見えている行は、下の端で欠けた行と、余分に描く 1 行も含む。Vim には全部見えている
/// 行だけを渡す（`L` や `Ctrl-Y` が欠けた行へカーソルを置くと、エディタが見える所へスクロールし直す）。
/// 折り返した行は段の数で数えるので、折り返しが多いと実際より多めになる
pub(super) fn viewport(state: &EditorState) -> Viewport {
    match state.visible_row_range() {
        Some(rows) if !rows.is_empty() => {
            let full = super::editor::screen_rows(state).unwrap_or(rows.len());
            let end = rows.end.min(rows.start + full.max(1));
            Viewport {
                page_lines: end - rows.start,
                visible_lines: Some(rows.start..=end - 1),
                scroll_margin: super::editor::scroll_margin(full),
            }
        }
        _ => Viewport::default(),
    }
}

impl DocumentView {
    /// Vim に起きたことを渡し、返った依頼を当てる。Vim が受け取らなかったら false。
    pub(super) fn send(
        &mut self,
        event: Event<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 読み取り専用なら、止めたときに戻せるように操作の前の Vim を取っておく
        let before = (self.document.access() == Access::ReadOnly).then(|| self.vim.clone());
        let reaction = {
            let state = self.state.read(cx);
            let view = View {
                text: &RopeText(state.text()),
                selection: state.selected_range(),
                viewport: viewport(state),
                changes: self
                    .annotations
                    .as_ref()
                    .map_or(&[], annotations::Annotations::changes),
            };
            let mode = self.vim.mode();
            let _span = crate::telemetry::span("vim.key");
            let reaction = self.vim.handle(event, &view);
            log::trace!(
                "vim {event:?} {mode:?} -> {:?} {reaction:?}",
                self.vim.mode()
            );
            reaction
        };
        let Reaction::Handled(commands) = reaction else {
            return false;
        };
        if let Some(before) = before {
            let verdict = self
                .document
                .judge_vim(&commands, before.mode(), self.vim.mode());
            if verdict == Verdict::Block {
                self.vim = before;
                self.notify_edit_blocked();
                // 止めた `:` のコマンドは、コマンドラインを閉じて Normal モードに戻す（戻した Vim はコマンドラインの
                // 中にいる。`:` をパレットに出していると、見えない入力欄にキーが取られたままになる）
                if matches!(event, Event::CommandLineSubmitted(_)) {
                    self.send(Event::CommandLineCancelled, window, cx);
                }
                cx.notify();
                return true;
            }
        }
        let mut commands = commands.into_iter().peekable();
        while let Some(command) = commands.next() {
            // `:wq` `:x`（保存して閉じる）: 閉じるのは保存できてから。保存先を尋ねるなら選んで書き終えてから閉じ、
            // やめたとき・書けなかったときは閉じない（続けて当てると、保存のダイアログと閉じる確認が同時に出て、
            // 確認で閉じると中身を失う）
            if let Command::Write(overwrite) = command
                && commands.next_if_eq(&Command::Close).is_some()
            {
                self.save_then(AfterSave::Close, overwrite, window, cx);
                continue;
            }
            self.apply(command, window, cx);
        }
        self.expect_current_selection(cx);
        // フォーカスを持っていない画面（作ったばかりで、まだ選ばれていないタブなど）は、自分からフォーカスを取らない。
        // 見せるときに `activate` が置く
        if self.is_active(window, cx) {
            self.sync_focus(window, cx);
        }
        self.sync_cursor(cx);
        cx.notify();
        true
    }

    /// Vim の依頼を 1 つ当てる（effects as data の解釈器）
    fn apply(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::MoveCursor(offset) => self.select(offset..offset, cx),
            Command::Select(range) => self.select(range, cx),
            // エディタコンポーネントから複数の選択は読み出せないので、生成・変換のために覚えておく
            Command::SelectBlock(ranges) => {
                self.block.clone_from(&ranges);
                self.select_block(ranges, cx);
            }
            Command::Replace { range, text } => {
                self.change_text(TextChange::Replace { range, text: &text }, window, cx);
            }
            // 打った 1 文字目は、エディタの Backspace で消す（複数のカーソルで打っていれば、どの前からも消える）。
            // そのあと、消したあとの主のカーソルから Normal モードの位置を決め、カーソルを 1 つにする
            Command::EraseTypedEscape => {
                self.change_text(TextChange::Action(&Backspace), window, cx);
                let target = {
                    let state = self.state.read(cx);
                    zz_core::vim::cursor_leaving_insert(&RopeText(state.text()), state.cursor())
                };
                self.select(target..target, cx);
            }
            Command::BreakLine { strip } => self.break_line(strip, window, cx),
            Command::InsertTab { spaces } => self.insert_tab(spaces, window, cx),
            Command::IndentBackspace { start, fill } => {
                self.backspace_in_indent(start, fill, window, cx);
            }
            Command::Undo => self.undo_or_redo(&Undo, window, cx),
            Command::Redo => self.undo_or_redo(&Redo, window, cx),
            Command::OpenCommandLine(prompt) => {
                self.fill_command_line(window, cx);
                if prompt == zz_core::vim::Prompt::Ex && self.ex_ui != ExUi::Bar {
                    self.ex_ui = ExUi::Palette { open: true };
                    let text = self
                        .vim
                        .command_line()
                        .map_or_else(String::new, |(_, text)| text.to_string());
                    cx.emit(ViewEvent::ExPalette(text));
                }
            }
            Command::Notify(notice) => self.notify(&notice),
            Command::CopyToClipboard { text, from } => {
                let text = self.listing_copy(text, &from, cx);
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
            }
            Command::Write(overwrite) => self.write(overwrite, window, cx),
            Command::Close => cx.emit(ViewEvent::CloseRequested),
            Command::Tabs(request) => cx.emit(ViewEvent::Tabs(request)),
            // 表示のスクロールは、エディタコンポーネントがカーソルを見える位置に保つのに任せる
            Command::ScrollLines(lines) => self.scroll_lines(lines, cx),
            Command::ScrollCursorTo(position) => self.scroll_cursor_to(position, cx),
            Command::OpenFindBar => self.send_find(
                zz_core::app::find::FindEvent::Show(zz_core::app::find::Panel::Find),
                window,
                cx,
            ),
            Command::SetOption(option, toggle) => {
                self.send_document(DocumentEvent::SetOption(option, toggle), window, cx);
            }
            // エディタのタブの幅は、付帯情報から `sync_view_options` が合わせる
            Command::SetTabWidth(width) => {
                self.send_document(DocumentEvent::SetTabWidth(width), window, cx);
            }
            Command::SaveAs { name, overwrite } => {
                self.save_as_name(&name, overwrite, window, cx);
            }
            Command::Revert => self.revert(window, cx),
            Command::ShowDirectory => self.show_directory(),
            Command::Insert {
                source,
                at,
                newline_before,
            } => self.insert_from(source, at, newline_before, window, cx),
            Command::RunShell(command) => self.run_shell(command, window, cx),
            Command::Filter { range, command } => self.filter(range, command, window, cx),
            Command::Normal { lines, keys } => self.run_normal(lines, &keys, window, cx),
        }
    }

    /// Insert モードの Enter をエディタに任せ（次の行の字下げはエディタが決める）、改行した行に残った字下げ
    /// （`strip`。改行した位置より前）を消す。カーソルは新しい行のまま。
    ///
    /// 複数のカーソルで打っているときは、どのカーソルにも改行が入る。選択を 1 つにしないよう、そのときは消さない。
    /// テキストの伸びが、主のカーソルに入った改行と字下げ（新しい行の頭からカーソルまで）より長いことで分かる
    fn break_line(&mut self, strip: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.state.read(cx).text().len();
        let enter = Enter {
            secondary: false,
            shift: false,
        };
        self.change_text(TextChange::Action(&enter), window, cx);
        let (grown, cursor, new_line) = {
            let state = self.state.read(cx);
            let text = RopeText(state.text());
            let cursor = state.cursor();
            let new_line = text.line_start(text.line_of(cursor));
            (text.len().saturating_sub(before), cursor, new_line)
        };
        let only_this_cursor = grown == cursor - new_line + 1;
        if !only_this_cursor || new_line <= strip.end {
            return;
        }
        let change = TextChange::Replace {
            range: strip.clone(),
            text: "",
        };
        self.change_text(change, window, cx);
        let target = cursor - strip.len();
        self.select(target..target, cx);
    }

    /// Insert モードの Tab（[`Command::InsertTab`]）。エディタの Tab を当て、テキストの伸びが字下げの幅 1 つ分なら
    /// （カーソルが 1 つなら）、入れた空白を `spaces` 個に減らす
    fn insert_tab(&mut self, spaces: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.state.read(cx).text().len();
        self.change_text(TextChange::Action(&IndentInline), window, cx);
        let (grown, cursor) = {
            let state = self.state.read(cx);
            (state.text().len().saturating_sub(before), state.cursor())
        };
        let width = self.document.tab_width(&self.config).get();
        if grown != width || spaces >= width {
            return;
        }
        let surplus = width - spaces;
        let change = TextChange::Replace {
            range: cursor - surplus..cursor,
            text: "",
        };
        self.change_text(change, window, cx);
        let target = cursor - surplus;
        self.select(target..target, cx);
    }

    /// 字下げの中の Backspace（[`Command::IndentBackspace`]）。エディタの Backspace を当て、テキストが 1 文字だけ
    /// 縮んだなら（カーソルが 1 つなら）、`start` から残りの字下げも消して空白を `fill` 個入れる
    fn backspace_in_indent(
        &mut self,
        start: usize,
        fill: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.state.read(cx).text().len();
        self.change_text(TextChange::Action(&Backspace), window, cx);
        let (shrunk, cursor) = {
            let state = self.state.read(cx);
            (before.saturating_sub(state.text().len()), state.cursor())
        };
        if shrunk != 1 || start > cursor {
            return;
        }
        let spaces = " ".repeat(fill);
        let change = TextChange::Replace {
            range: start..cursor,
            text: &spaces,
        };
        self.change_text(change, window, cx);
        let target = start + fill;
        self.select(target..target, cx);
    }

    /// 今の処理（コピーなど）が終わってからクリップボードを読む
    pub(super) fn read_clipboard_later(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.read_clipboard(window, cx));
        });
    }

    /// OS のクリップボードを読んで Vim に知らせる（ほかでコピーしたものを `p` と `"+p` で貼れるように）。
    /// クリップボードとつながない設定（`vim.clipboard = "never"`）でも、`"+` のために読む（`p` には入れない）。
    /// キーのたびには読まない（Linux ではほかのアプリとのやり取りになる）。ウインドウやタブに戻ったとき・
    /// このタブでコピーしたとき・マウスでボタンを押したあとに読む
    pub(super) fn read_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.vim_enabled() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = text.replace("\r\n", "\n");
        self.send(Event::ClipboardRead(&text), window, cx);
    }
}
