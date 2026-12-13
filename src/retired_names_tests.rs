//! やめた名前が、Core・Shell・場面（`zz-scene`）・`xtask` のコードに戻ってこないことを、ソースを読んで確かめる
//! （層のテストと同じ作り。crate を足しても `crates` の下なら見る）。
//!
//! 見るのは識別子だけ。コメントと文字列は見ない（ソースの読み方は `zz_core::layering` の `code_only`。
//! 文字列は UI の文言のテストで見る）。テストのコードも見る（名前は製品と揃える）。
//!
//! 表（[`RETIRED`]）は「やめた名前 → 今の名前」。名前を変えたら 1 行足す。今の名前をもう一度変えたら、その名前を
//! 今の名前に持つ行も直す（今の名前がコードのどこかにあることもテストで確かめる。機能ごと消えた名前の行は消す）。
//! やめた名前の当て方は 2 つ:
//!
//! - 小文字だけの名前（`grid` `key_hints`）: 小文字の識別子（関数・変数・モジュール）を `_` で切った語の並びに、
//!   その語の並びが続けて出たら当たる（`grid` は `grid_pinned` にも `open_grid` にも当たる）。今の名前の一部として
//!   出たものは当たらない（`number_column_width` は `row_number_column_width` には当たらない）
//! - そのほか（型・定数）: 識別子がそれと同じときだけ当たる（`Grid` は `GridLines` には当たらない）
//!
//! 呼び名そのものをやめたときは、言葉の表（[`RETIRED_WORDS`]）にも足す。こちらはコメントと文字列も見て、
//! 大文字と小文字を区別せずに、どこかに含まれていれば当たる（日本語の呼び名・UI の文言・文書のコメント）。
//!
//! 上流の crate の型が、やめた名前と同じ名前のことがある。その名前を名指しするファイルは 1 つに閉じ、
//! 「ファイルと名前の組」の例外の表（[`UPSTREAM_NAMES`]）に足す（別名 `as` にしても、もとの識別子は残るので
//! 表を通さずには使えない）。例外がもう使われていなければ落ちる（残り物を作らない）。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::code_only;

/// やめた名前と、今の名前
const RETIRED: &[(&str, &str)] = &[
    // キーガイド（もとはキーの案内）。モジュール `vim::hints` → `vim::guide` は、語 `hints` が
    // ほかの意味でも使われているので表に入れない
    ("key_hints", "key_guide"),
    ("KeyHints", "KeyGuide"),
    ("KeyHint", "GuideEntry"),
    ("ContentHint", "GuideContent"),
    ("KEY_HINT_DELAY", "KEY_GUIDE_DELAY"),
    ("Hint", "GuideListing"),
    ("KeyHintBand", "KeyGuideBand"),
    // 表（もとは Grid）
    ("Grid", "Table"),
    ("GridPane", "TablePane"),
    ("GridEvent", "TableEvent"),
    ("GridData", "TableData"),
    ("GridDelegate", "TableDelegate"),
    ("GridAction", "TableCommand"),
    ("GridNote", "TableNote"),
    ("GridOtherKey", "TableUnboundKey"),
    ("GRID_NOTES", "TABLE_NOTES"),
    ("GRID_OTHER_KEYS", "TABLE_UNBOUND_KEYS"),
    ("header_line", "header_row"),
    ("SetCsvHeaderLine", "SetHeaderRow"),
    ("SetHeaderLine", "SetHeaderRow"),
    ("grid", "table"),
    ("pinned_row", "header_row"),
    ("header_rows", "header_row"),
    ("row_len", "row_cell_count"),
    ("raw_line", "raw_row"),
    ("row_lines", "raw_rows"),
    ("render_column_header", "render_column_label"),
    ("column_header_id", "column_label_id"),
    ("HeaderPressed", "RowNumberPressed"),
    ("header_pressed", "select_whole"),
    ("selects_header", "includes_row_number"),
    ("number_column_width", "row_number_column_width"),
    // 表の上の段は列の名前（column label。A, B, … AA）。「列番号」「列の見出し」と呼ばない
    ("render_column_number", "render_column_label"),
    ("column_number_id", "column_label_id"),
    ("COLUMN_HEADER_ID", "COLUMN_LABEL_ID"),
    ("NumberPressed", "ColumnLabelPressed"),
    ("number_pressed", "select_whole"),
    ("selects_number", "includes_column_label"),
    ("column_head", "column_label_text"),
    ("column_heads", "column_labels"),
    ("EditorBlurred", "CellEditorBlurred"),
    ("CellBlurred", "CellEditorBlurred"),
    ("OpenEditor", "OpenCellEditor"),
    ("CloseEditor", "CloseCellEditor"),
    ("ColumnSort", "SortKey"),
    ("SHOWN_CHARS", "CELL_LABEL_CHARS"),
    ("MIN_COLUMN", "MIN_COLUMN_WIDTH"),
    ("MAX_COLUMN", "MAX_COLUMN_WIDTH"),
    ("MAX_FITTED", "MAX_FITTED_WIDTH"),
    ("CellMenuGroup", "TableMenuGroup"),
    ("cell_menu", "table_menu"),
    ("GridKey", "TableMeaning"),
    ("line_values", "row_values"),
    ("kept_rows", "always_displayed_rows"),
    ("Colored", "Text"),
    ("CellMenuPlace", "TableMenuPlace"),
    ("CellMenuState", "TableMenuState"),
    // Core の文書・文字コード・見た目
    ("Buffer", "StringText"),
    ("DecodedDocument", "DecodedFile"),
    ("TextSummary", "SelectionSummary"),
    ("LineEndings", "DefaultLineEndings"),
    ("SyntaxError", "LanguageDefinitionError"),
    ("mark_file_unsaved", "mark_format_changed"),
    ("default_wrap", "default_soft_wrap"),
    ("ShowFind", "OpenFind"),
    ("ShowReplace", "OpenReplace"),
    // Vim とキー
    ("Chord", "VimKey"),
    ("MacroStep", "ReplayStep"),
    ("macro_q", "record_or_stop"),
    ("takes_control", "binds_ctrl"),
    ("OtherKey", "UnboundKey"),
    ("OTHER_KEYS", "UNBOUND_KEYS"),
    ("TableOtherKey", "TableUnboundKey"),
    ("TABLE_OTHER_KEYS", "TABLE_UNBOUND_KEYS"),
    ("is_other_key", "is_unbound_key"),
    ("LineSide", "SplitHalf"),
    ("FindCommand", "FindEffect"),
    ("DocumentCommand", "DocumentEffect"),
    ("TabsCommand", "TabsEffect"),
    ("vim_commands", "vim_effects"),
    ("RunShell", "RunExternal"),
    ("shell_command", "external_command"),
    ("run_shell", "run_external"),
    ("table_request", "table_op"),
    ("SearchQuery", "Pattern"),
    ("SearchError", "PatternError"),
    ("PatternSyntax", "PatternKind"),
    ("MarkKind", "MatchMarkKind"),
    ("CloseSearch", "CloseFind"),
    ("HideFind", "CloseFind"),
    ("hide_find", "close_find"),
    ("ToggleFileFinder", "GoToFile"),
    ("TogglePalette", "ToggleCommandPalette"),
    ("toggle_palette", "toggle_command_palette"),
    ("ToggleThemeSelector", "SelectTheme"),
    ("toggle_theme_picker", "select_theme"),
    ("Purpose", "PaletteScope"),
    ("pickers", "palette_sources"),
    ("palette_host", "palette_control"),
    ("ToggleWrap", "ToggleSoftWrap"),
    ("FilterRows", "OpenFilter"),
    ("ShowFilter", "OpenFilter"),
    ("HideFilter", "ClearFilter"),
    ("ShowSort", "OpenSort"),
    ("HideSort", "CloseSort"),
    // 画面の構成
    ("Pane", "TabContent"),
    ("active_pane", "selected_content"),
    ("all_panes", "all_contents"),
    ("panes_in_order", "contents_in_order"),
    ("hosted", "tab_slot"),
    ("realize", "load_deferred"),
    ("Hosted", "TabSlot"),
    ("host_status_bar", "delegate_status_bar"),
    ("Panes", "DiffBody"),
    ("panes", "slots"),
    ("DocumentId", "TabId"),
    ("is_active", "has_focus"),
    ("active_path", "selected_path"),
    ("active_folder", "selected_folder"),
    ("ViewEvent", "DocumentViewEvent"),
    ("Annotations", "DiffMarks"),
    ("annotations", "diff_listing"),
    ("is_listing", "is_diff_listing"),
    ("Surface", "BodyKind"),
    ("EditorMenuGroup", "BodyMenuGroup"),
    ("EditorMenuState", "BodyMenuState"),
    ("EditorMenuPlace", "BodyMenuPlace"),
    ("editor_menu", "body_menu"),
    ("SavedTab", "SessionTab"),
    ("saved_parts", "session_parts"),
    ("open_saved", "open_from_session"),
    ("into_saved", "session_tab"),
    ("save_session", "persist_session"),
    ("SessionWriter", "SessionPersister"),
    ("session_writer", "session_persister"),
    ("SavedSession", "PersistedSession"),
    ("telemetry", "instrument"),
    ("Messages", "Notices"),
    ("StatusMessages", "StatusNotices"),
    ("status_message", "status_notice"),
    ("show_message", "post_notice"),
    ("notify_message", "show_notice"),
    // 知らせの口は、出来上がった文でなく Shown（ひな形つき）を受ける
    ("post_notice_text", "post_notice"),
    ("show_notice_text", "show_notice"),
    ("clear_message", "clear_notice"),
    ("schedule_message_clear", "schedule_notice_clear"),
    ("notify_edit_blocked", "show_edit_blocked"),
    ("inform", "show_info"),
    ("pending_wrap", "pending_soft_wrap"),
    // 開く・閉じるの動詞と、部品の名前をそろえたもの
    ("toggle_file_finder", "go_to_file"),
    ("show_filter", "open_filter"),
    ("hide_filter", "clear_filter"),
    ("show_sort", "open_sort"),
    ("hide_sort", "close_sort"),
    ("show_find", "open_find"),
    ("SearchMarks", "MatchMarks"),
    ("Machine", "FindBar"),
    // 折り返しを soft wrap と呼ぶもの
    ("finder_candidates", "go_to_file_candidates"),
    ("unified_wrap", "unified_soft_wrap"),
    ("on_toggle_wrap", "on_toggle_soft_wrap"),
    ("unwrapped_for_size", "soft_wrap_off_for_size"),
    // 大きいので折り返さずにいることだけでなく、テキストの重さ（大きさ・長い行）をまとめてログに書く
    ("log_unwrapped_for_size", "log_weight"),
    ("log_soft_wrap_off_for_size", "log_weight"),
    ("Unwrap", "TurnOffSoftWrap"),
    // 大きいので折り返さずにいるかの `unwrapped` → `turns_off_soft_wrap` と、受け口の `unwrap` → `turn_off_soft_wrap`
    // は、語 `unwrapped` `unwrap` がほかの意味（折り返していないタブ・Option）でも使われているので表に入れない
    // 差分のバーの `Wrap` → `SoftWrapButton` は、型の名前 `Wrap` を Vim の `:set wrap` の側（`vim::Wrap`
    // `VimOption::Wrap`）が使うので表に入れない
    // 改名の残り
    ("TableBinding", "TableMeaning"),
    // 型の名前 `Stroke` はどの意味でも使わない。この行は行のつなぎ方の意味のもの。キーの意味の `Stroke` の
    // 行き先は、Vim の割り当てを引くキーが `VimKey`、アプリのショートカットが `ShortcutKey`、場面で送るキーが
    // `SceneKey`（その欄 `KeyText::strokes` は `keys`）。1 打鍵の意味の小文字の `stroke` と `STROKE_GAP_MS` は残す
    ("Stroke", "JoinKind"),
    ("continued_stroke", "continued_join"),
    ("hinted_keys", "guide_keys"),
    ("file_finder", "go_to_file"),
    ("UseRowAsHeader", "UseThisRowAsHeader"),
    ("last_told", "last_notice"),
    // 検索バーを 1 本に（検索だけのバーと置換つきのバーの区別をなくした）
    ("Panel", "BarState"),
    ("find_panel", "find_bar_state"),
    // ファイルに結び付いていない文書のタブを「無題のタブ」と呼ぶ（もとはスクラッチパッド）
    ("Scratch", "Untitled"),
    ("ScratchState", "UntitledState"),
    ("StartupScratch", "StartupUntitled"),
    ("ScratchContent", "UntitledContent"),
    ("scratch", "untitled"),
    ("scratches", "untitled_tabs"),
    ("scratchpad", "untitled_tab"),
    ("scratchpads", "untitled_tabs"),
    // ファイルを読んでタブで開くのは 1 か所（起動の引数も、開く前に尋ねる決まりを通す）
    ("open_argument", "open_or_select"),
    // セッションの書き出しは置き場所（`session::store::Store`）がする
    ("persist_to", "persist"),
    // `Action` は GPUI の Action だけ。表の操作はアプリのコマンドと 1 対 1 なので `Command`（モジュール
    // `table/actions.rs` とメソッド `act` `begin_action` はそのまま）
    ("TableAction", "TableCommand"),
    // メニュー・パレットからのファイルの操作は、表の `TableOp` と同じく `Op`（`Workspace` の GPUI の Action の
    // 受け口 `file_actions` はそのまま。語の並びが違うので `file_action` の行には当たらない）
    ("FileAction", "FileOp"),
    ("file_action", "file_op"),
    // 表表示の Ex コマンドは、索引（`Sheet`）でなく表（`Table`）の言葉で呼ぶ。使用回数のファイルの節も
    // `[sheet_ex]` → `[table_ex]`
    ("SheetCommand", "TableExCommand"),
    ("SheetEx", "TableEx"),
    ("SheetExEntry", "TableExEntry"),
    ("SHEET_EX_COMMANDS", "TABLE_EX_COMMANDS"),
    ("sheet_ex", "table_ex"),
    ("sheet_command", "ex"),
    // 知らせは `message` と呼ばない。テストが知らせの文を読む口は 1 つ
    ("shown_message", "notice_text"),
    // 知らせを `message` と呼んでいたテストの名前も `notice` に直した。語 `message` は i18n の `Message`
    // （画面に出す文のデータ）でも使うので表に入れない
    // `active` は使わない: 選んでいるタブは `selected`（差分のカーソルのある側の画面は `cursor_view`）、
    // エディタコンポーネントが今の行として塗る行と今の選択は `current`、フォーカスは `focused`。
    // 裸の `active` は上流の名前（`is_window_active` `ActiveTheme`）と、ウインドウが手前にあるかのログの欄
    // `window_active=` が使うので表に入れない。`active_line` も上流の `editor_active_line` に当たるので入れない。
    // `active_vim` `active_vim_mode`（Vim のキーで動かしているときの Vim の状態機械）は今の名前として残す
    ("active_view", "selected_view"),
    ("active_summary", "selected_summary"),
    ("active_row", "current_row"),
    // 「止める」を 3 語に分けない: 錠（ファイルの排他）だけを `lock`、操作を止めるのは `block` と呼ぶ
    ("edit_lock", "edit_block"),
    ("guards_edits", "blocks_edits"),
    // `:w` の `!` なしと、何も押し切らない保存（`Overwrite`・`SaveForce`）
    ("Guarded", "Unforced"),
    // 機微なタブがある間のログの切り替え
    ("guard_logs", "switch_logs"),
    ("sensitive_guard", "logs_switched"),
    // 裸の `guard` も使わない（意味ごとの名前は上の行。保存や編集を止めるのは `block`、錠を使えない持ち主は
    // `unlocked`）
    ("guard", "block"),
    ("guarded", "blocked"),
    ("unguarded", "unlocked"),
    // Visual モードの抜け方: Vim のキーで抜ける（Esc と同じく、カーソルを動かす側の端に置く）のは `escape_visual`
    ("exit_visual", "escape_visual"),
    // Vim の外で抜ける（カーソルを動かさず、Visual モードを捨てる）のは `drop_visual`
    ("leave_visual", "drop_visual"),
    // まだ決めていない 1 つ前の `''`（`KeptJumps` の欄 `unsettled` も同じ名前にした。裸の `unsettled` は、
    // クリップボードの期限の状態 `State::Unsettled` とそのテストの補助の関数が使うので表に入れない）
    ("unsettled_jump", "previous_context"),
    // ラベルジャンプの候補（ジャンプリストの「ジャンプ」と分ける）
    ("jump_targets", "label_jump_targets"),
    // 前に改名した型と列挙子（`Prefix` → `Continuation` は、用語の表の照合のツールが別の意味で `Prefix` を
    // 使うので入れない）
    ("FindStop", "CharFindStop"),
    ("Platform", "Primary"),
    ("Prompt", "CommandLineKind"),
    ("Title", "TabName"),
    // パスだけから言語を決めるときに、解いたパスの表も引く（もとは画面のスレッドでシンボリックリンクを解いていた）
    ("detect_path_resolving", "detect_path_with_real_path"),
];

/// やめた名前を、上流の crate の名前として名指ししてよいファイル（根からのパス）と、その名前
const UPSTREAM_NAMES: &[(&str, &str)] = &[];

/// やめた言葉と、今の言葉（コメントと文字列も見る。大文字と小文字は区別しない）
const RETIRED_WORDS: &[(&str, &str)] = &[
    // 単独の「スクラッチ」も使わない（「スクラッチパッド」もこれに当たる）
    ("スクラッチ", "無題のタブ"),
    ("scratchpad", "untitled tab"),
    ("列の見出し", "列の名前"),
    ("column header", "column label"),
    // 文書のことは「文書」、`Document` の値は「付帯情報」、rustdoc のものは「doc コメント」
    ("ドキュメント", "文書"),
    // 1 つのウインドウ（`Workspace`）
    ("ワークスペース", "ウインドウ"),
    // 「`:` のコマンド」もやめたが、表に足すと正しい「`:` のコマンドライン」にも当たるので足さない
    ("`:` コマンド", "Ex コマンド"),
    // `gs` の機能（`LabelJump`）
    ("2 文字で跳ぶ", "ラベルジャンプ"),
    // ラベルジャンプで打つ文字（`gs` のあとに出す）
    ("札", "ラベル"),
];

/// フォルダの下の `.rs` すべて
pub(crate) fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// コードの識別子と、その行（1 から）
fn identifiers(code: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    for (index, line) in code.lines().enumerate() {
        let mut rest = line;
        while let Some(start) = rest.find(|c: char| c.is_alphanumeric() || c == '_') {
            let word = &rest[start..];
            let end = word
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(word.len());
            let identifier = &word[..end];
            // 数のリテラル（`0x1f` `1_000`）は識別子でない
            if !identifier.starts_with(|c: char| c.is_ascii_digit()) {
                found.push((index + 1, identifier));
            }
            rest = &word[end..];
        }
    }
    found
}

/// 語に切った識別子（表の 1 行ごとに切り直さないために、先に作る）
struct Identifier<'a> {
    /// 識別子そのまま
    name: &'a str,
    /// 大文字を含まないか（含む名前は、語の並びでは当てない）
    lowercase: bool,
    /// `_` で切った語
    words: Vec<&'a str>,
}

impl<'a> Identifier<'a> {
    fn new(name: &'a str) -> Self {
        Self {
            name,
            lowercase: lowercase(name),
            words: name.split('_').collect(),
        }
    }
}

/// 当て方に合わせて切っておいた、表の 1 行
struct Retired<'a> {
    /// やめた名前と、今の名前
    name: &'a str,
    current: &'a str,
    /// やめた名前が大文字を含まないか（含まなければ語の並びで当て、含めば同じ名前のときだけ当たる）
    lowercase: bool,
    /// `_` で切った、やめた名前と今の名前の語（大文字を含まない名前のときだけ使う）
    words: Vec<&'a str>,
    current_words: Vec<&'a str>,
}

impl<'a> Retired<'a> {
    fn new(name: &'a str, current: &'a str) -> Self {
        Self {
            name,
            current,
            lowercase: lowercase(name),
            words: name.split('_').collect(),
            current_words: current.split('_').collect(),
        }
    }

    /// 識別子がこのやめた名前に当たるか（当て方はこのファイルの先頭）
    fn matches(&self, identifier: &Identifier<'_>) -> bool {
        if !self.lowercase {
            return identifier.name == self.name;
        }
        if !identifier.lowercase {
            return false;
        }
        let words = &identifier.words;
        // 語の並びの `start` から、名前 `name` が続くか
        let at = |start: usize, name: &[&str]| words.get(start..start + name.len()) == Some(name);
        (0..words.len()).any(|start| {
            // 今の名前の一部として出たもの（`row_number_column_width` の中の `number_column_width`）は除く
            at(start, &self.words)
                && !(0..=start).any(|from| {
                    at(from, &self.current_words)
                        && from + self.current_words.len() >= start + self.words.len()
                })
        })
    }
}

/// 名前が大文字を含まないか
fn lowercase(name: &str) -> bool {
    name.chars().all(|c| !c.is_uppercase())
}

/// 識別子が、やめた名前に当たるか（当て方はこのファイルの先頭）
fn is_retired(identifier: &str, retired: &str, current: &str) -> bool {
    Retired::new(retired, current).matches(&Identifier::new(identifier))
}

/// `crates` の下（Core・場面）と Shell・`xtask` の `.rs` すべて
fn source_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("xtask/src"), &mut files);
    assert!(
        files.len() > 300,
        "ソースをたどれていない（{} 個）",
        files.len()
    );
    files
}

#[test]
fn retired_names_are_not_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = source_files(root);
    // 表は先に語に切っておく。識別子は 30 万を超えるので、1 つごとに切り直すと確保だけで何十秒もかかる
    let table: Vec<Retired<'_>> = RETIRED
        .iter()
        .map(|&(retired, current)| Retired::new(retired, current))
        .collect();
    let mut checked = 0;
    let mut found = Vec::new();
    for file in &files {
        let code = code_only(&fs::read_to_string(file).unwrap());
        let relative = file.strip_prefix(root).unwrap_or(file);
        // 上流の名前の例外も、ファイルごとに 1 回だけ集める
        let upstream = upstream_names(relative);
        for (line, identifier) in identifiers(&code) {
            checked += 1;
            if upstream.contains(identifier) {
                continue;
            }
            let identifier = Identifier::new(identifier);
            for retired in &table {
                if retired.matches(&identifier) {
                    found.push(format!(
                        "{}:{line}: {}（{} → {}）",
                        relative.display(),
                        identifier.name,
                        retired.name,
                        retired.current
                    ));
                }
            }
        }
    }
    assert!(checked > 100_000, "識別子を拾えていない（{checked} 個）");
    assert!(
        found.is_empty(),
        "やめた名前を使っている（今の名前を使う）:\n{}",
        found.join("\n")
    );
}

/// ファイル `file`（根からのパス）で、上流の名前の例外になっている名前
fn upstream_names(file: &Path) -> HashSet<&'static str> {
    UPSTREAM_NAMES
        .iter()
        .filter(|&&(path, _)| Path::new(path) == file)
        .map(|&(_, name)| name)
        .collect()
}

/// 上流の名前の例外は、どれもやめた名前で、今もそのファイルのコードで名指ししている（要らなくなった例外を残さない）
#[test]
fn upstream_names_are_still_needed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut stale = Vec::new();
    for &(path, name) in UPSTREAM_NAMES {
        let retired = RETIRED
            .iter()
            .any(|(retired, current)| is_retired(name, retired, current));
        let code = code_only(&fs::read_to_string(root.join(path)).unwrap_or_default());
        let used = identifiers(&code)
            .into_iter()
            .any(|(_, identifier)| identifier == name);
        if !(retired && used) {
            stale.push(format!("{path}: {name}"));
        }
    }
    assert!(
        stale.is_empty(),
        "使われていない上流の名前の例外がある（表から消す）:\n{}",
        stale.join("\n")
    );
}

/// 名前 `name` が、識別子の集まり `identifiers` の中で使われているか（当て方はやめた名前と同じ。小文字だけの名前は
/// 小文字の識別子の語の並びの中に、そのほかは識別子ごと）
fn is_used(identifiers: &HashSet<String>, name: &str) -> bool {
    if name.chars().any(char::is_uppercase) {
        return identifiers.contains(name);
    }
    let name: Vec<&str> = name.split('_').collect();
    identifiers.iter().any(|identifier| {
        let words: Vec<&str> = identifier.split('_').collect();
        identifier.chars().all(|c| !c.is_uppercase())
            && words.windows(name.len()).any(|window| window == name)
    })
}

/// 表の今の名前は、どれもコードのどこかにある（機能ごと消えた名前・もう一度変えた名前を指す行を残さない）
#[test]
fn retired_names_point_to_names_in_use() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut used = HashSet::new();
    for file in source_files(root) {
        let code = code_only(&fs::read_to_string(&file).unwrap());
        for (_, identifier) in identifiers(&code) {
            used.insert(identifier.to_owned());
        }
    }
    let missing: Vec<String> = RETIRED
        .iter()
        .filter(|(_, current)| !is_used(&used, current))
        .map(|(retired, current)| format!("{retired} → {current}"))
        .collect();
    assert!(
        missing.is_empty(),
        "今の名前がコードにない（行の今の名前を直すか、行を消す）:\n{}",
        missing.join("\n")
    );
}

#[test]
fn retired_words_are_not_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for file in source_files(root) {
        // この表そのものは除く
        if file.ends_with(file!()) {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap().to_lowercase();
        for (index, line) in text.lines().enumerate() {
            for (retired, current) in RETIRED_WORDS {
                if line.contains(&retired.to_lowercase()) {
                    let file = file.strip_prefix(root).unwrap_or(&file).display();
                    found.push(format!("{file}:{}: {retired} → {current}", index + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "やめた言葉を使っている（今の言葉を使う）:\n{}",
        found.join("\n")
    );
}

/// 当て方: 小文字の名前は語の並びで、そのほかは識別子ごと。コメントと文字列は見ない
#[test]
fn retired_names_match_whole_words_in_code() {
    assert!(is_retired("grid", "grid", "table"));
    assert!(is_retired("grid_pinned", "grid", "table"));
    assert!(is_retired("open_grid_now", "grid", "table"));
    assert!(!is_retired("gridline", "grid", "table"));
    assert!(!is_retired("Grid", "grid", "table"));
    assert!(is_retired("show_key_hints", "key_hints", "key_guide"));
    assert!(!is_retired("key_hint", "key_hints", "key_guide"));
    assert!(is_retired("Grid", "Grid", "Table"));
    assert!(!is_retired("GridLines", "Grid", "Table"));
    assert!(!is_retired("TableGrid", "Grid", "Table"));
    // 今の名前がやめた名前を含むとき、今の名前の中に出たものは当たらない
    let (old, new) = ("number_column_width", "row_number_column_width");
    assert!(!is_retired("row_number_column_width", old, new));
    assert!(!is_retired("row_number_column_width_px", old, new));
    assert!(is_retired("number_column_width", old, new));
    assert!(is_retired("max_number_column_width", old, new));

    let code = code_only("let a = 1_000; // Grid\nlet s = \"Grid\";\nfn grid_x() {}\n");
    let names: Vec<(usize, &str)> = identifiers(&code);
    assert_eq!(
        names,
        [
            (1, "let"),
            (1, "a"),
            (2, "let"),
            (2, "s"),
            (3, "fn"),
            (3, "grid_x"),
        ]
    );
}
