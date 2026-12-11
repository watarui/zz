//! ターミナル版の状態機械（[`App`]）: 起きたこと（[`Input`]）を受けて状態を変え、解釈器にしてほしいこと
//! （[`Effect`]）を返す。IO も時計も持たない（時刻は引数の [`Millis`]）。
//!
//! 編集は Core の画面のないエディタ（[`HeadlessEditor`]）と画面の写し（[`Screen`]）に、保存していない変更・保存を
//! 通すか・末尾の改行は Core の付帯情報（[`Document`]）に任せる。ここに置くのは、ターミナル版の画面の決め
//! （どの依頼を受けるか・知らせをいつ消すか・閉じる前の問い）だけ。画面に出すもの（知らせ・問い・カーソル）は
//! [`Effect`] にせず、絵（`picture`）がここの状態を読む。
//!
//! 保存は 2 段: [`Effect::Save`] を受けた解釈器が、ディスクの今の印を取って [`App::save_plan`] に尋ね、返った
//! バイト列を書き、結果を [`Input::Saved`] か [`Input::SaveFailed`] で渡す（GUI の保存と同じ順）。別の名前で
//! 保存する（`:sav`。[`Effect::SaveAs`]）ときは、その名前にもう何かあるかを調べて [`App::save_as_plan`] に尋ねる。

use std::path::{Path, PathBuf};

use unicode_segmentation::UnicodeSegmentation as _;
use zz_core::app::document::{
    Changes, CloseCheck, DiskStamp, Document, DocumentEffect, DocumentEvent, DocumentNotice,
    SaveForce, SaveVerdict, Verdict, WriteTarget,
};
use zz_core::app::status_notice::{Severity, StatusNotices, TimerPlan};
use zz_core::config::{AppConfig, TabWidth};
use zz_core::encoding::{
    DecodedFile, EncodeError, OriginalBytes, SaveBytes, SaveLineEndings, TextEncoding, encode_with,
};
use zz_core::i18n::{Message, UiLanguage};
use zz_core::key::{Key, KeyInput, Millis, Modifier};
use zz_core::syntax::Languages;
use zz_core::text::TextSource;
use zz_core::text::history::{EmptyLastLine, Revision};
use zz_core::transform::lists::Lists;
use zz_core::user_text::UserText;
use zz_core::vim::keymap::{self, Leader};
use zz_core::vim::{
    CommandLineKind, Event, GraphemeWrap, HeadlessEditor, ModeKind, Notice, Overwrite, Screen,
    Settings, TabRequest, VimEffect,
};
use zz_core::{message, text};

use crate::keys::{AppKey, Typed};
use crate::rope::RopeText;

/// できない依頼・キーの知らせ（どれも同じ 1 文。黙って別のことをしない）
const NOT_AVAILABLE: &str = text!("Not available in the terminal version yet");

/// 保存していない変更があるのに閉じるときの問い（`y` で捨てて終わる。ほかのキーでやめる）
const DISCARD_QUESTION: &str = text!("Discard unsaved changes? (y/n)");

/// ターミナル版に起きたこと（端末のイベントを `keys` で写したもの・時刻・IO の結果）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// キー
    Typed(Typed),
    /// ブラケットペーストで貼った文字列（改行は Core が LF にそろえる）
    Pasted(String),
    /// 端末の大きさが変わった
    Resized { columns: u16, rows: u16 },
    /// 時刻が来た（[`App::next_deadline`] の時刻を過ぎた）
    Woke,
    /// [`App::save_plan`] のバイト列を書けた。`disk` は書いたあとのディスクの印
    Saved { disk: Option<DiskStamp> },
    /// [`App::save_plan`] のバイト列を書けなかった。`error` は理由の文、`disk` は失敗したあとのディスクの印
    /// （途中まで書いて変わっていれば、変わったあとの印）
    SaveFailed {
        error: String,
        disk: Option<DiskStamp>,
    },
}

/// 解釈器（`shell`）にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// 今のテキストを保存する（ディスクの今の印を取って [`App::save_plan`] に尋ねる）。`force` は何を押し切るか
    Save { force: SaveForce, then: AfterSave },
    /// 今のテキストを別の名前で保存する（`:sav`。[`App::save_as_path`] でパスにし、もうあるかとディスクの今の印を
    /// 調べて [`App::save_as_plan`] に尋ねる）
    SaveAs {
        name: UserText,
        overwrite: Overwrite,
    },
    /// 書かずに終わってよい（`:x` `ZZ` で、保存していない変更がない）。ディスクの今の印を取って
    /// [`App::exit_plan`] に尋ねる
    Exit,
    /// 終わる
    Quit,
}

/// 保存できたあとにすること（`:wq` `:x` は終わる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterSave {
    Stay,
    Quit,
}

/// 保存の段取り（[`App::save_plan`] の答え）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveStep {
    /// `bytes` を `path` に書き、結果を [`Input::Saved`] か [`Input::SaveFailed`] で渡す
    Write { path: PathBuf, bytes: Vec<u8> },
    /// 書かない（止めたなら知らせはもう出した）。代わりにすること
    Skip(Vec<Effect>),
}

/// 開いたファイル（解釈器が読んだもの）
#[derive(Debug)]
pub struct Opened {
    /// 絶対パス
    pub path: PathBuf,
    /// 読んで判別した中身（ないファイルなら空）
    pub decoded: DecodedFile,
    /// 読む前に取ったディスクの印（読む前になかったなら、読んだあとに取ったもの。ないファイルなら `None`）
    pub disk: Option<DiskStamp>,
    /// ないファイルだった（保存で作る）
    pub new_file: bool,
}

/// 書いている保存（[`App::save_plan`] から、書いた結果が届くまで）
#[derive(Debug)]
struct Saving {
    path: PathBuf,
    then: AfterSave,
    /// 書く中身に、末尾の改行を足したか（書けたら本文にも足す）
    final_newline: bool,
    /// 書いた中身（改行は LF のまま）と、その改行コード
    written: String,
    line_endings: SaveLineEndings,
    encoding: TextEncoding,
    /// 書くときに渡したバイト列の計画（標準の符号に書き換えた字の数を、保存の知らせに添える）
    bytes: SaveBytes,
    /// 書くバイト列から作った、次の「もと」の符号の記録（書けたら付帯情報に渡す。書けなければ捨てる）
    original_bytes: Option<OriginalBytes>,
}

/// ターミナル版の状態
pub struct App {
    editor: HeadlessEditor<RopeText>,
    screen: Screen,
    document: Document,
    /// 設定（まだ設定ファイルを読まないので既定のまま）
    config: AppConfig,
    languages: Languages,
    /// 端末の大きさ（列・段）
    columns: usize,
    rows: usize,
    notices: StatusNotices,
    /// 知らせを消すタイマー（知らせの番号・消す時刻）
    notice_timer: Option<(u64, Millis)>,
    /// 保存していない変更を捨てて終わるかを尋ねている
    asking: bool,
    saving: Option<Saving>,
    /// 付帯情報に知らせたテキストの版
    noted: Revision,
    /// 開いたときディスクになかった名前で、まだ書けていない。Core は印を持たないファイルを比べないので、ここで
    /// 見る: その名前にほかでファイルができていたら、ほかで書き換えられたのと同じく `!` なしでは上書きしない
    new_file: bool,
    /// 開いているファイルへの書き込みが途中で失敗したあとの、ディスクの印（書きかけで変わったもの）。保存の前の今の
    /// 印がこれと同じなら、覚えている印と違っても自分の書きかけなので、ほかで書き換えられたとしない（Core の
    /// 覚えている印は、書けたときだけ変わる）
    leftover: Option<DiskStamp>,
    /// 終わったあと（端末を戻したあと）に標準エラーに出す 1 行。終わると画面のステータスバーは見えないので、
    /// 終わるときの知らせはここに置く
    farewell: Option<String>,
}

impl App {
    /// 開いたファイルで始める（`columns` × `rows` の端末）。カーソルは頭、Normal モード
    #[must_use]
    pub fn open(opened: Opened, columns: u16, rows: u16) -> Self {
        let Opened {
            path,
            decoded,
            disk,
            new_file,
        } = opened;
        let config = AppConfig::default();
        let languages = Languages::builtin();
        let language = languages.detect(&path.to_string_lossy(), decoded.text.as_str());
        let mut document = Document::from_file(path, &decoded, language, disk);
        // git の状態は読まない（読み取り専用にするかの決めを待たせない）
        let effects = document.handle(DocumentEvent::GitRead(None), &config);
        let text = RopeText::from(decoded.text.as_str());
        let editor = HeadlessEditor::new(text, 0, settings(&config, &document));
        let (columns, rows) = (usize::from(columns), usize::from(rows));
        let screen = Screen::new(body_rows(rows), wrap(columns, document.tab_width(&config)));
        let noted = editor.revision();
        let mut app = Self {
            editor,
            screen,
            document,
            config,
            languages,
            columns,
            rows,
            notices: StatusNotices::default(),
            notice_timer: None,
            asking: false,
            saving: None,
            noted,
            new_file,
            leftover: None,
            farewell: None,
        };
        app.document_effects(effects);
        let handled = app.editor.handle_on(&mut app.screen, Event::Activated);
        app.apply(handled.requests, &mut Vec::new());
        // 読んだテキストが改行で終わるかを覚える（空にしてから打ち直したら、保存で改行を戻す）
        app.document.note_text(app.editor.text());
        if new_file {
            app.say(&Message::new(text!("New file")), Severity::Info);
        }
        app
    }

    /// 起きたことを受ける。`now` は今の時刻
    pub fn handle(&mut self, input: Input, now: Millis) -> Vec<Effect> {
        let mut effects = Vec::new();
        match input {
            Input::Typed(typed) => self.typed(typed, &mut effects),
            Input::Pasted(text) => self.pasted(&text, &mut effects),
            Input::Resized { columns, rows } => {
                (self.columns, self.rows) = (usize::from(columns), usize::from(rows));
                self.resize_screen();
            }
            Input::Woke => {
                if let Some((serial, at)) = self.notice_timer
                    && now >= at
                {
                    self.notices.expire(serial);
                }
            }
            Input::Saved { disk } => self.saved(disk, &mut effects),
            Input::SaveFailed { error, disk } => {
                if let Some(saving) = self.saving.take()
                    && self.document.path() == Some(saving.path.as_path())
                {
                    self.leftover = disk;
                }
                self.say(&message!("Cannot save: {}", error), Severity::Error);
            }
        }
        self.note_text();
        self.keep_cursor_on_screen();
        self.plan_timer(now);
        effects
    }

    /// 次に [`Input::Woke`] を渡してほしい時刻（知らせを消す時刻）。待つものがなければ `None`
    #[must_use]
    pub fn next_deadline(&self) -> Option<Millis> {
        self.notice_timer.map(|(_, at)| at)
    }

    /// 保存の段取り（[`Effect::Save`] を受けた解釈器が、ディスクの今の印 `now` を取って尋ねる）。
    ///
    /// 読み取り専用・ほかで書き換えられた（新しいファイルとして開いた名前に、ほかでファイルができたときも。`force`
    /// で押し切らないとき）なら書かずに知らせる。`:wq` `:x` で書けないが
    /// 保存していない変更もないなら、書かずに終わる（GUI と同じ）。書くなら、元に戻す段を切ってから、末尾の改行
    /// （設定）と改行コード・文字コードを当てたバイト列を返す（本文に改行を足すのは書けたあと）
    pub fn save_plan(
        &mut self,
        force: SaveForce,
        then: AfterSave,
        now: Option<DiskStamp>,
    ) -> SaveStep {
        self.note_text();
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return SaveStep::Skip(Vec::new());
        };
        let mut verdict = self.document.judge_save(force, now);
        let own_leftover = now.is_some() && now == self.leftover;
        if own_leftover && verdict == SaveVerdict::ChangedElsewhere {
            verdict = SaveVerdict::Write;
        }
        if self.new_file
            && !own_leftover
            && now.is_some()
            && force == SaveForce::Guarded
            && verdict == SaveVerdict::Write
        {
            verdict = SaveVerdict::ChangedElsewhere;
        }
        if then == AfterSave::Quit && self.document.changes() == Changes::Saved && !verdict.writes()
        {
            return SaveStep::Skip(vec![Effect::Quit]);
        }
        match verdict {
            SaveVerdict::ReadOnly => self.notify_document(DocumentNotice::SaveBlocked),
            SaveVerdict::ChangedElsewhere => {
                self.notify_document(DocumentNotice::ChangedOnDisk(self.config.keymap));
            }
            SaveVerdict::Write | SaveVerdict::WriteOverOtherChanges => {
                return self.write_plan(path, then);
            }
        }
        SaveStep::Skip(Vec::new())
    }

    /// `:sav` に書かれた名前のパス（GUI と同じ: `~/` と `~` はホームフォルダ `home`、相対パスは開いている
    /// ファイルのフォルダから）
    #[must_use]
    pub fn save_as_path(&self, name: &str, home: Option<&Path>) -> PathBuf {
        let path = match (name.strip_prefix("~/"), home) {
            (Some(rest), Some(home)) => home.join(rest),
            (None, Some(home)) if name == "~" => home.to_path_buf(),
            _ => PathBuf::from(name),
        };
        if path.is_absolute() {
            return path;
        }
        match self.document.path().and_then(Path::parent) {
            Some(folder) => folder.join(path),
            None => path,
        }
    }

    /// 別の名前で保存する段取り（[`Effect::SaveAs`] を受けた解釈器が、`path` にもう何かあるか `exists` と、
    /// ディスクの今の印 `now` を調べて尋ねる）。
    ///
    /// 今のファイルと同じ名前は、`:w` と同じ段取り（[`Self::save_plan`]。ほかで書き換えられた・ほかでできたファイル
    /// には `!` なしで書かない。Neovim・GUI と同じ）。ほかの名前で、もう何かあるなら `!` なしでは書かない（Neovim の
    /// E13。GUI と同じ知らせ）。読み取り専用のファイルへの上書きは止める（GUI と同じ）。書けたら、その名前の
    /// ファイルを編集する
    pub fn save_as_plan(
        &mut self,
        path: PathBuf,
        overwrite: Overwrite,
        exists: bool,
        now: Option<DiskStamp>,
    ) -> SaveStep {
        self.note_text();
        if self.document.path() == Some(path.as_path()) {
            return self.save_plan(SaveForce::from(overwrite), AfterSave::Stay, now);
        }
        if exists && overwrite == Overwrite::Guarded {
            self.notify_document(DocumentNotice::FileExists);
            return SaveStep::Skip(Vec::new());
        }
        if self.document.judge_write(WriteTarget::OtherFile, overwrite) == Verdict::Block {
            self.notify_document(DocumentNotice::SaveBlocked);
            return SaveStep::Skip(Vec::new());
        }
        self.write_plan(path, AfterSave::Stay)
    }

    /// 書くバイト列（[`Self::save_plan`] と [`Self::save_as_plan`] で、書くと決めたあと）。元に戻す段を切ってから、
    /// 末尾の改行（設定）と改行コード・文字コードを当てる。文字コードで表せない字があれば知らせて書かない
    fn write_plan(&mut self, path: PathBuf, then: AfterSave) -> SaveStep {
        // 保存の前と後の打鍵を、元に戻す 1 段にまとめない
        let _ = self.editor.seal();
        let mut written = self.editor.text().whole().into_owned();
        let counts_trailing_line = self.editor.vim().empty_last_line() == EmptyLastLine::Counted;
        let final_newline =
            self.document
                .adds_final_newline(&written, counts_trailing_line, &self.config);
        if final_newline {
            written.push('\n');
        }
        let encoding = self.document.encoding();
        let line_endings = self.document.save_line_endings(&written);
        // 変えていない行は、読んだとき・保存したときのバイト列のまま書く（GUI と同じ Core の関数を通る）
        let plan = self.document.save_bytes(&written);
        match encode_with(&written, encoding, &line_endings, &plan) {
            Ok(bytes) => {
                let bytes = bytes.into_owned();
                // 書くバイト列から次の「もと」の記録を作る（書いたあとに符号化し直さない）
                let original_bytes = self.document.after_save_bytes(&bytes, &written, &plan);
                self.saving = Some(Saving {
                    path: path.clone(),
                    then,
                    final_newline,
                    written,
                    line_endings,
                    encoding,
                    bytes: plan,
                    original_bytes,
                });
                SaveStep::Write { path, bytes }
            }
            Err(EncodeError::Unrepresentable {
                character,
                encoding,
                ..
            }) => {
                let message = message!(
                    "\"{}\" cannot be represented in {}",
                    character,
                    encoding.display_name()
                );
                self.say(&message, Severity::Error);
                SaveStep::Skip(Vec::new())
            }
        }
    }

    /// 開いているファイルの絶対パス
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.document.path()
    }

    /// テキスト
    #[must_use]
    pub fn text(&self) -> &RopeText {
        self.editor.text()
    }

    /// 本文の画面の写し
    #[must_use]
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// 描くカーソル（テキストの中のバイト）
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.editor.shown_cursor()
    }

    /// 端末の大きさ（列・段）
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        (self.columns, self.rows)
    }

    /// 本文の下にステータスバーの段があるか（高さ 2 以上）
    #[must_use]
    pub fn shows_status_bar(&self) -> bool {
        self.rows >= 2
    }

    #[must_use]
    pub fn mode(&self) -> ModeKind {
        self.editor.mode()
    }

    /// 開いているコマンドライン（種類と打っている文字列）
    #[must_use]
    pub fn command_line(&self) -> Option<(CommandLineKind, &str)> {
        self.editor.vim().command_line()
    }

    /// 打ちかけのキー
    #[must_use]
    pub fn pending_keys(&self) -> String {
        self.editor.vim().pending_keys()
    }

    /// 記録しているマクロのレジスタ
    #[must_use]
    pub fn recording_macro(&self) -> Option<char> {
        self.editor.vim().recording_macro()
    }

    /// Vim の `Q` で置いたカーソル（昇順のバイト）
    #[must_use]
    pub fn placed_cursors(&self) -> &[usize] {
        self.editor.vim().placed_cursors()
    }

    /// 出ている知らせの文と、誤りか
    #[must_use]
    pub fn notice(&self) -> Option<(&str, bool)> {
        self.notices
            .text()
            .map(|text| (text, self.notices.shows_error()))
    }

    /// 尋ねている問いの文（今の言語）
    #[must_use]
    pub fn question(&self) -> Option<String> {
        self.asking
            .then(|| Message::new(DISCARD_QUESTION).render(self.language()))
    }

    /// ファイルの名前（フォルダを除く）
    #[must_use]
    pub fn file_name(&self) -> String {
        self.document
            .path()
            .and_then(Path::file_name)
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }

    /// 保存していない変更があるか
    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        self.document.changes() == Changes::Unsaved
    }

    /// カーソルの行と列（どちらも 1 始まり。列は行頭からの書記素の数）
    #[must_use]
    pub fn position(&self) -> (usize, usize) {
        let text = self.editor.text();
        let cursor = self.cursor().min(text.len());
        let line = text.line_of(cursor);
        let before = text.slice(text.line_start(line)..cursor);
        (line + 1, before.graphemes(true).count() + 1)
    }

    /// 画面に出す言葉の言語
    fn language(&self) -> UiLanguage {
        self.config.ui.language
    }

    /// キーを受ける（閉じる前の問いが出ていれば、問いが受ける）
    fn typed(&mut self, typed: Typed, effects: &mut Vec<Effect>) {
        if std::mem::take(&mut self.asking) {
            let yes = matches!(
                typed,
                Typed::Editor(KeyInput {
                    key: Key::Char('y'),
                    modifier: Modifier::None,
                    ..
                })
            );
            if yes {
                effects.push(Effect::Quit);
            }
            return;
        }
        self.notices.clear();
        match typed {
            Typed::App(AppKey::KeyGuide) => self.not_available(),
            Typed::Editor(input) => {
                let pressed = self.editor.press_on(&mut self.screen, input);
                self.apply(pressed.requests, effects);
            }
        }
    }

    /// 貼り付けを受ける（問いが出ていれば、問いを閉じて捨てる）
    fn pasted(&mut self, text: &str, effects: &mut Vec<Effect>) {
        if std::mem::take(&mut self.asking) {
            return;
        }
        self.notices.clear();
        let pasted = self.editor.paste_on(&mut self.screen, text);
        self.apply(pasted.requests, effects);
    }

    /// エディタが当てなかった依頼を当てる（全部の変種を並べる。依頼が増えたらコンパイルで気づく）
    fn apply(&mut self, requests: Vec<VimEffect>, effects: &mut Vec<Effect>) {
        for request in requests {
            match request {
                // 画面のないエディタが当てる（スクロールは画面に当てる）ので来ない
                VimEffect::MoveCursor(_)
                | VimEffect::Select(_)
                | VimEffect::SelectBlock(_)
                | VimEffect::Replace { .. }
                | VimEffect::EraseTypedEscape
                | VimEffect::BreakLine { .. }
                | VimEffect::InsertTab { .. }
                | VimEffect::IndentBackspace { .. }
                | VimEffect::Undo
                | VimEffect::Redo
                | VimEffect::DropRedo
                | VimEffect::CursorBeforeChange(_)
                | VimEffect::ScrollLines(_)
                | VimEffect::ScrollCursorTo(_)
                // OS のクリップボードにはまだ書かない（Vim のレジスタには入っている）
                | VimEffect::CopyToClipboard { .. } => {}
                // 打っている文字列は絵が読む
                VimEffect::OpenCommandLine(_) => self.notices.clear(),
                VimEffect::Notify(notice) => self.notify(&notice),
                VimEffect::Write(overwrite) | VimEffect::Tabs(TabRequest::WriteAll(overwrite)) => {
                    effects.push(Effect::Save {
                        force: SaveForce::from(overwrite),
                        then: AfterSave::Stay,
                    });
                }
                VimEffect::SaveAs { name, overwrite } => {
                    effects.push(Effect::SaveAs { name, overwrite });
                }
                VimEffect::Close | VimEffect::Tabs(TabRequest::CloseAll) => self.close(effects),
                // `:q!` `ZQ` `:qa!`: 保存していない変更を捨てて、尋ねずに終わる
                VimEffect::Discard | VimEffect::Tabs(TabRequest::DiscardAll) => {
                    effects.push(Effect::Quit);
                }
                VimEffect::Exit(overwrite) => self.exit(overwrite, effects),
                VimEffect::SetTabWidth(width) => self.set_tab_width(width),
                VimEffect::ShowDirectory => {
                    let directory = self
                        .document
                        .path()
                        .and_then(Path::parent)
                        .map_or_else(String::new, |folder| folder.display().to_string());
                    self.notices.show(directory, Severity::Info);
                }
                VimEffect::Tabs(_)
                | VimEffect::SetOption(..)
                | VimEffect::Revert
                | VimEffect::InsertLines { .. }
                | VimEffect::RunExternal(_)
                | VimEffect::FilterThroughExternal { .. }
                | VimEffect::RunNormal { .. }
                | VimEffect::RunApp(_) => self.not_available(),
            }
        }
    }

    /// `:x` `ZZ`: 終わっても失うものがなければ書かずに終わり、あれば書けてから終わる（`:wq` はいつも書く。GUI と同じ）
    fn exit(&mut self, overwrite: Overwrite, effects: &mut Vec<Effect>) {
        self.note_text();
        match self.document.close_check(self.editor.text()) {
            CloseCheck::Close => effects.push(Effect::Exit),
            CloseCheck::Confirm(_) => effects.push(Effect::Save {
                force: SaveForce::from(overwrite),
                then: AfterSave::Quit,
            }),
        }
    }

    /// `:x` `ZZ` で保存していない変更がないときの終わり方。`now` はディスクの今の印。読んだ・保存したことのある
    /// ファイルがほかで消えていたら、作り直さずに終わり、そのことを終わったあとに知らせる（[`Self::farewell`]。
    /// Neovim の E211 と同じ考え）
    pub fn exit_plan(&mut self, now: Option<DiskStamp>) -> Vec<Effect> {
        if self.document.file_gone(now) {
            let message = DocumentNotice::ClosedFileGone.message();
            self.farewell = Some(message.render(self.language()));
        }
        vec![Effect::Quit]
    }

    /// 終わったあとに標準エラーに出す 1 行（[`Self::exit_plan`]）
    #[must_use]
    pub fn farewell(&self) -> Option<&str> {
        self.farewell.as_deref()
    }

    /// 閉じる（`:q` など）。同じキーで保存を頼んでいたら、保存できてから終わる。保存していない変更があれば尋ねる
    fn close(&mut self, effects: &mut Vec<Effect>) {
        if let Some(Effect::Save { then, .. }) = effects.last_mut() {
            *then = AfterSave::Quit;
            return;
        }
        self.note_text();
        match self.document.close_check(self.editor.text()) {
            CloseCheck::Close => effects.push(Effect::Quit),
            CloseCheck::Confirm(_) => self.asking = true,
        }
    }

    /// 書けた: 末尾の改行を本文にも足し、保存した版を付帯情報に渡して、書いたファイルの名前を知らせる
    fn saved(&mut self, disk: Option<DiskStamp>, effects: &mut Vec<Effect>) {
        let Some(saving) = self.saving.take() else {
            return;
        };
        if saving.final_newline {
            self.editor.append_final_newline();
            self.note_text();
        }
        let revision = self.editor.seal();
        // 書けたので、次からは書いたときの印と比べる
        self.new_file = false;
        self.leftover = None;
        let original_line_endings = self
            .document
            .after_save(&saving.written, &saving.line_endings);
        // 記録は、書く前に「書くバイト列そのまま」から作ってある
        let original_bytes = saving.original_bytes;
        let standardized = saving.bytes.standardized();
        let detected = self.languages.detect_path(&saving.path.to_string_lossy());
        let document_effects = self.document.handle(
            DocumentEvent::Saved {
                path: saving.path.into(),
                revision,
                encoding: saving.encoding,
                original_line_endings,
                original_bytes,
                detected,
                disk,
            },
            &self.config,
        );
        self.document_effects(document_effects);
        // 文は GUI と同じ。狭い端末で切れないよう、フォルダは出さず名前だけにする
        self.say(
            &saved_notice(&self.file_name(), standardized),
            Severity::Info,
        );
        if saving.then == AfterSave::Quit {
            effects.push(Effect::Quit);
        }
    }

    /// `:set ts`: 付帯情報に覚え、Vim の字下げの幅と画面のタブの幅を替える
    fn set_tab_width(&mut self, width: TabWidth) {
        let effects = self
            .document
            .handle(DocumentEvent::SetTabWidth(width), &self.config);
        self.document_effects(effects);
        self.editor
            .set_settings(settings(&self.config, &self.document));
        self.resize_screen();
    }

    /// 画面の大きさ・タブの幅を今のものにし、カーソルを見せる
    fn resize_screen(&mut self) {
        let wrap = wrap(self.columns, self.document.tab_width(&self.config));
        self.screen.resize(body_rows(self.rows), wrap);
        let cursor = self.cursor();
        self.screen.reveal(self.editor.text(), cursor);
    }

    /// テキストが変わっていたら、付帯情報に知らせる
    fn note_text(&mut self) {
        let revision = self.editor.revision();
        if revision == self.noted {
            return;
        }
        self.noted = revision;
        self.document.note_text(self.editor.text());
        let effects = self
            .document
            .handle(DocumentEvent::TextChanged(revision), &self.config);
        self.document_effects(effects);
    }

    /// 一番下の段をちょうど埋めた行の終わりにカーソルがあれば（絵の `Cursor::BelowTheBottom` になる所）、1 段
    /// スクロールして次の段の頭に見せる（Neovim と同じ）。高さ 1 の本文ではスクロールしない（カーソルの段を
    /// 消さない。絵がその段の最後の列に置く）
    fn keep_cursor_on_screen(&mut self) {
        let rows = self.screen.rows();
        let columns = self.screen.wrap().columns;
        let text = self.editor.text();
        let below = self
            .screen
            .cell_of(text, self.editor.shown_cursor())
            .is_some_and(|(row, column)| row + 1 == rows && column >= columns);
        if below && rows >= 2 {
            self.screen.scroll_by(text, 1);
        }
    }

    /// 知らせを消す時刻を、今の知らせに合わせる
    fn plan_timer(&mut self, now: Millis) {
        match self.notices.plan_timer() {
            TimerPlan::Cancel => self.notice_timer = None,
            TimerPlan::Keep => {}
            TimerPlan::Start { serial, after } => {
                let after = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
                self.notice_timer = Some((serial, Millis(now.0.saturating_add(after))));
            }
        }
    }

    /// 付帯情報の依頼を当てる（全部の変種を並べる）
    fn document_effects(&mut self, effects: Vec<DocumentEffect>) {
        for effect in effects {
            match effect {
                DocumentEffect::Notify(notice) => self.notify_document(notice),
                // 色はまだ付けない。セッションは書かない
                DocumentEffect::Highlight
                | DocumentEffect::Persist
                // 読み直し（`Loaded`・`Returned`）を渡さないので来ない
                | DocumentEffect::TurnOffSoftWrap
                | DocumentEffect::Reload { .. }
                | DocumentEffect::MoveCursor(_)
                | DocumentEffect::CenterCursorLine
                | DocumentEffect::ReadAgain { .. } => {}
            }
        }
    }

    /// Vim の知らせを出す（Vim にない知らせは今の言語に、Vim の知らせは Vim と同じ英語の文面）
    fn notify(&mut self, notice: &Notice) {
        let text = notice.message().map_or_else(
            || notice.to_string(),
            |message| message.render(self.language()),
        );
        self.notices
            .show(text, Severity::of_error(notice.is_error()));
    }

    fn notify_document(&mut self, notice: DocumentNotice) {
        self.say(&notice.message(), Severity::of_error(notice.is_error()));
    }

    fn not_available(&mut self) {
        self.say(&Message::new(NOT_AVAILABLE), Severity::Error);
    }

    fn say(&mut self, message: &Message, severity: Severity) {
        let text = message.render(self.language());
        self.notices.show(text, severity);
    }
}

/// 保存できたことの知らせ（文は GUI と同じ）。標準の符号に書き換えた字があれば、その数を添える（利用者が直して
/// いないバイトが変わるのはそこだけ。何も書き換えていなければ、今までどおり名前だけ）
fn saved_notice(name: &str, standardized: usize) -> Message {
    if standardized == 0 {
        return message!("Saved {}", name);
    }
    message!(
        "Saved {} ({} characters written in the standard code)",
        name,
        standardized
    )
}

/// 本文の段の数（高さ 2 以上なら、一番下の段はステータスバー）
fn body_rows(rows: usize) -> usize {
    if rows >= 2 { rows - 1 } else { rows }
}

/// 本文の折り返し（列数は 1 以上）
fn wrap(columns: usize, tab_width: TabWidth) -> GraphemeWrap {
    GraphemeWrap {
        columns: columns.max(1),
        tab_width: tab_width.get(),
    }
}

/// 設定と付帯情報から Vim の設定を作る（GUI の `vim_settings` と同じ形。`<Leader>` の表はまだ持たず、2 文字で
/// 跳ぶ `gs` は札を描く所がないので割り当てから外す）
fn settings(config: &AppConfig, document: &Document) -> Settings {
    Settings {
        escape_sequences: config.vim.escape_sequences.clone(),
        escape_timeout_ms: u64::from(config.vim.escape_timeout_ms),
        shift_width: document.tab_width(config),
        clipboard: config.vim.clipboard,
        bindings: keymap::without_label_jump(),
        leader: Leader::default(),
        lists: document.language().lists(),
        open_lists: if config.vim.open_list_items {
            document.language().lists()
        } else {
            Lists::Off
        },
        file_name: document.path().map(|path| path.display().to_string()),
        line_comment: document.language().line_comment().map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use zz_core::encoding::{KeptCounts, decode};

    use super::*;

    /// ディスクの印（`n` が違えば、ほかで書き換えた）
    fn stamp(n: u64) -> DiskStamp {
        DiskStamp {
            modified: UNIX_EPOCH + Duration::from_secs(n),
            len: 4,
            inode: None,
        }
    }

    /// `/a.txt` に `content` を読んで開いた、40 × 5 の端末の状態機械
    fn opened(content: &str) -> App {
        let opened = Opened {
            path: PathBuf::from("/a.txt"),
            decoded: decode(content.as_bytes()).unwrap(),
            disk: Some(stamp(1)),
            new_file: false,
        };
        App::open(opened, 40, 5)
    }

    /// `/a.txt` に `bytes` を（文字コードを判別して）読んで開いた、40 × 5 の端末の状態機械
    fn opened_bytes(bytes: &[u8]) -> App {
        let opened = Opened {
            path: PathBuf::from("/a.txt"),
            decoded: decode(bytes).expect("読める"),
            disk: Some(stamp(1)),
            new_file: false,
        };
        App::open(opened, 40, 5)
    }

    /// キーを 1 つずつ渡し、返った「してほしいこと」を並べる（`\n` は Enter、`\x1b` は Esc）
    fn typed(app: &mut App, keys: &str) -> Vec<Effect> {
        let mut effects = Vec::new();
        for (at, ch) in (1..).zip(keys.chars()) {
            let key = match ch {
                '\n' => Key::Enter,
                '\x1b' => Key::Escape,
                ch => Key::Char(ch),
            };
            let input = Input::Typed(Typed::Editor(KeyInput::plain(key, Millis(at * 1000))));
            effects.extend(app.handle(input, Millis(at * 1000)));
        }
        effects
    }

    const fn save(force: SaveForce, then: AfterSave) -> Effect {
        Effect::Save { force, then }
    }

    /// 保存と終わりの依頼: 同じキーの `:w` と `:q` は「保存できてから終わる」1 つにまとめ、変更がなければ `:q` で
    /// すぐ終わる。保存していない変更があれば、終わらずに尋ねる
    #[test]
    fn writing_and_closing_become_effects() {
        use AfterSave::{Quit, Stay};
        use SaveForce::{Forced, Guarded};
        let rows: &[(&str, &[Effect], bool)] = &[
            (":w\n", &[save(Guarded, Stay)], false),
            (":w!\n", &[save(Forced, Stay)], false),
            (":wa\n", &[save(Guarded, Stay)], false),
            (":wq\n", &[save(Guarded, Quit)], false),
            (":wq!\n", &[save(Forced, Quit)], false),
            // `ZZ` `:x` は、変更がなければ書かずに終わる（変更して戻したときも。`:wq` は書く。GUI と同じ）。
            // ファイルがほかで消えていないかを見てから（`exit_plan`）
            ("ZZ", &[Effect::Exit], false),
            (":x\n", &[Effect::Exit], false),
            (":x!\n", &[Effect::Exit], false),
            ("xu:x\n", &[Effect::Exit], false),
            ("x:x!\n", &[save(Forced, Quit)], false),
            (":q\n", &[Effect::Quit], false),
            (":qa\n", &[Effect::Quit], false),
            (":q!\n", &[Effect::Quit], false),
            ("x:q\n", &[], true),
            // `:q!` `ZQ` `:qa!` は尋ねずに捨てて終わる
            ("x:q!\n", &[Effect::Quit], false),
            ("xZQ", &[Effect::Quit], false),
            ("x:qa!\n", &[Effect::Quit], false),
            ("xZZ", &[save(Guarded, Quit)], false),
            ("x:x\n", &[save(Guarded, Quit)], false),
            // 問いには `y` だけが答える
            ("x:q\ny", &[Effect::Quit], false),
            ("x:q\nn", &[], false),
            ("x:q\n\x1b", &[], false),
            ("x:q\nY", &[], false),
        ];
        for &(keys, expected, asking) in rows {
            let mut app = opened("one\n");
            assert_eq!(typed(&mut app, keys), expected, "{keys:?}");
            assert_eq!(app.question().is_some(), asking, "{keys:?}");
        }
    }

    /// 保存の段取り: 書くバイト列・ほかで書き換えられたときの止め方・押し切り・書かずに終わる
    #[test]
    fn save_plans_follow_the_document() {
        use AfterSave::{Quit, Stay};
        use SaveForce::{Forced, Guarded};
        let write = |bytes: &str| SaveStep::Write {
            path: PathBuf::from("/a.txt"),
            bytes: bytes.as_bytes().to_vec(),
        };
        // (キー, 押し切り, あと, ディスクの今の印, 段取り)
        let rows = [
            ("x", Guarded, Stay, Some(stamp(1)), write("ne\n")),
            ("", Guarded, Stay, Some(stamp(1)), write("one\n")),
            // 消えたファイルは書いて作り直す
            ("x", Guarded, Stay, None, write("ne\n")),
            // ほかで書き換えられた: 止める・押し切る
            (
                "x",
                Guarded,
                Stay,
                Some(stamp(2)),
                SaveStep::Skip(Vec::new()),
            ),
            ("x", Forced, Stay, Some(stamp(2)), write("ne\n")),
            (
                "x",
                Guarded,
                Quit,
                Some(stamp(2)),
                SaveStep::Skip(Vec::new()),
            ),
            // 書くものがなく書けないなら、書かずに終わる
            (
                "",
                Guarded,
                Quit,
                Some(stamp(2)),
                SaveStep::Skip(vec![Effect::Quit]),
            ),
        ];
        for (keys, force, then, now, expected) in rows {
            let mut app = opened("one\n");
            typed(&mut app, keys);
            assert_eq!(
                app.save_plan(force, then, now),
                expected,
                "{keys:?} {force:?} {then:?} {now:?}"
            );
        }
    }

    /// 書けたら変更ありが消え、`:wq` なら終わる。書けなければ知らせて、変更ありのまま終わらない
    #[test]
    fn saving_follows_the_result_of_writing() {
        let mut app = opened("one\n");
        typed(&mut app, "x");
        assert!(app.has_unsaved_changes());
        app.save_plan(SaveForce::Guarded, AfterSave::Quit, Some(stamp(1)));
        assert_eq!(
            app.handle(
                Input::Saved {
                    disk: Some(stamp(2))
                },
                Millis(9_000)
            ),
            [Effect::Quit]
        );
        assert!(!app.has_unsaved_changes());
        // フォルダは出さず、名前だけ
        assert_eq!(app.notice(), Some(("Saved a.txt", false)));
        // 書いたあとの印と比べる（自分の書き込みを、ほかの書き換えと見誤らない）
        typed(&mut app, "x");
        assert!(matches!(
            app.save_plan(SaveForce::Guarded, AfterSave::Stay, Some(stamp(2))),
            SaveStep::Write { .. }
        ));

        let mut app = opened("one\n");
        typed(&mut app, "x");
        app.save_plan(SaveForce::Guarded, AfterSave::Quit, Some(stamp(1)));
        let failed = Input::SaveFailed {
            error: "disk full".to_owned(),
            disk: Some(stamp(2)),
        };
        assert_eq!(app.handle(failed, Millis(9_000)), []);
        assert!(app.has_unsaved_changes());
        assert_eq!(app.notice(), Some(("Cannot save: disk full", true)));
        // 段取りのない結果が届いても何もしない
        assert_eq!(
            app.handle(
                Input::Saved {
                    disk: Some(stamp(3))
                },
                Millis(9_500)
            ),
            []
        );
        assert!(app.has_unsaved_changes());
    }

    /// 変えていない行は、読んだときのバイト列のまま書く（GUI と同じ Core の関数を通る）
    #[test]
    fn saving_keeps_the_original_bytes_of_the_lines_that_did_not_change() {
        // 1 行目は 13 区の「≒」（8790）。標準の書き方は 81E0
        let mut app = opened_bytes(&[0x87, 0x90, b'\n', b'a', b'b', b'c', b'\n']);
        assert_eq!(app.document.encoding(), TextEncoding::ShiftJis);
        // 2 行目の頭の 1 字を消す（1 行目は触らない）
        typed(&mut app, "jx");
        let written = match app.save_plan(SaveForce::Guarded, AfterSave::Stay, Some(stamp(1))) {
            SaveStep::Write { bytes, .. } => Some(bytes),
            SaveStep::Skip(_) => None,
        };
        assert_eq!(written, Some(vec![0x87, 0x90, b'\n', b'b', b'c', b'\n']));
    }

    /// 保存したあとの記録は、**いま書いたバイト列そのまま**から作る（符号化し直さない）。だからもう 1 度保存しても、
    /// 触っていない 1 行目は読んだときの符号（8790）で書く
    #[test]
    fn the_record_after_saving_comes_from_the_written_bytes() {
        let mut app = opened_bytes(&[0x87, 0x90, b'\n', b'a', b'b', b'c', b'\n']);
        typed(&mut app, "jx");
        let SaveStep::Write { bytes, .. } =
            app.save_plan(SaveForce::Guarded, AfterSave::Stay, Some(stamp(1)))
        else {
            unreachable!("書く段取りになる");
        };
        assert_eq!(bytes, vec![0x87, 0x90, b'\n', b'b', b'c', b'\n']);
        app.handle(
            Input::Saved {
                disk: Some(stamp(2)),
            },
            Millis(2_000),
        );
        // 記録は、書いたバイト列を読み直して作ったものと同じ（ディスクにあるものそのまま）
        let read = decode(&bytes).expect("読める");
        assert_eq!(
            app.document.kept_bytes(),
            read.original_bytes.as_ref().map(OriginalBytes::counts)
        );
        assert_eq!(
            app.document.kept_bytes(),
            Some(KeptCounts {
                lines: 0,
                bytes: 0,
                codes: 1
            })
        );
        // もう 1 度書き換えて保存: 1 行目は触っていないので 8790 のまま
        typed(&mut app, "x");
        let SaveStep::Write { bytes, .. } =
            app.save_plan(SaveForce::Guarded, AfterSave::Stay, Some(stamp(2)))
        else {
            unreachable!("書く段取りになる");
        };
        assert_eq!(bytes, vec![0x87, 0x90, b'\n', b'c', b'\n']);
    }

    /// 知らせは、出した時刻から決まった時間で消える（誤りは長め）
    #[test]
    fn notices_have_deadlines() {
        let mut app = opened("one\n");
        assert_eq!(app.next_deadline(), None);
        typed(&mut app, ":e b\n");
        assert_eq!(app.notice().map(|(_, error)| error), Some(true));
        // 最後のキーは 5 秒。誤りは 8 秒出す
        assert_eq!(app.next_deadline(), Some(Millis(13_000)));
        app.handle(Input::Woke, Millis(12_999));
        assert!(app.notice().is_some());
        app.handle(Input::Woke, Millis(13_000));
        assert_eq!(app.notice(), None);
        assert_eq!(app.next_deadline(), None);
    }

    /// 大きさ: 本文はステータスバーの 1 段を除いた高さ（高さ 1 なら本文だけ）。列数は 1 以上
    #[test]
    fn the_body_leaves_a_row_for_the_status_bar() {
        let rows = [
            ((40, 5), (40, 4), true),
            ((40, 2), (40, 1), true),
            ((40, 1), (40, 1), false),
            ((0, 0), (1, 1), false),
        ];
        for ((columns, height), (body_columns, body_rows), status) in rows {
            let mut app = opened("one\n");
            app.handle(
                Input::Resized {
                    columns,
                    rows: height,
                },
                Millis(0),
            );
            assert_eq!(app.screen().wrap().columns, body_columns);
            assert_eq!(app.screen().rows(), body_rows);
            assert_eq!(app.shows_status_bar(), status);
        }
    }

    /// `:set ts` はタブの幅を、Vim の字下げと画面の折り返しの両方で替える
    #[test]
    fn tab_width_changes_reach_the_screen() {
        let mut app = opened("\tx\n");
        assert_eq!(app.screen().wrap().tab_width, 4);
        typed(&mut app, ":set ts=8\n");
        assert_eq!(app.screen().wrap().tab_width, 8);
        assert_eq!(app.screen().cell_of(app.text(), 1), Some((0, 8)));
        typed(&mut app, ">>");
        assert_eq!(app.text().whole(), "\t\tx\n");
    }

    /// 行と列（列は書記素の数）
    #[test]
    fn the_position_counts_graphemes() {
        let mut app = opened("ab\ne\u{301}あx\n");
        typed(&mut app, "j$");
        assert_eq!(app.position(), (2, 3));
    }
}
