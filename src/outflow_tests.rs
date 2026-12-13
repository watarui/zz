//! 外へ出す口の見張り: 製品のコード（`src/` と `crates/core/src/` のうち、テストでないもの）から、ディスクへ書く・
//! ほかのプロセスを動かす・OS へ渡す呼び出しを拾い、表（[`OUTFLOWS`]）と突き合わせる（層のテスト・ログの名前の
//! テストと同じく、ソースを読んで確かめる）。
//!
//! 守るもの: 機微なタブ（言語の定義に `sensitive = true`）の中身とパスを手元に残さない決まりが、口を足しても
//! 古くならないこと。表の 1 行は「ファイル・拾う語・数」と、機微なタブの中身とパスがその口を通らないわけ（か、
//! 通るのを止めている所・そのままにするわけ）。口を足す・減らす・動かすと落ちるので、そのとき機微なタブでどう
//! するかを決めて表を直す。セッション・最近開いたファイル・ログに実際に出ないことは、画面を出さないテストと
//! 場面（`sensitive-canary`）が見る。ここは「口が増えたら気づく」だけを受け持つ。クリップボードへ書く所が、書いた
//! ことを期限に知らせているかは、`workspace/clipboard_expiry.rs` の `every_clipboard_write_is_reported` が見る。
//!
//! - 見るのはコードだけ（コメントと文字列は除く）。`#[cfg(test)]` の項目と、`#[cfg(test)]` で宣言したモジュールの
//!   ファイルは見ない（`main.rs` と `lib.rs` から `mod` の宣言をたどる）
//! - 語は識別子の切れ目で数える（`std::fs::write(` も `fs::write` の 1 つ。`fn write_replacing` の定義も 1 つ）。
//!   OS のダイアログは `window.prompt` で数える（`prompt` だけでは、`loss_prompt` や同じ名前の変数と見分けられない）。
//!   確かめの問いは `window.prompt` を呼ぶ口が `prompt.rs` の 1 つだけで、問いを出す所はその口（`prompt::ask`）で数える
//! - `crates/core/src/` には 1 つもないこと（Core はファイルにもプロセスにも触らない）も確かめる
//! - `fs::write` のように `fs::` を付けて数える関数は、`use std::fs::write` で名前だけを取り込むと数えられないので、
//!   そう取り込んでいないことも確かめる（[`bare_fs_writers`]）

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::{code_only, declared_modules, without_test_items};

/// 確かめのダイアログの口のわけ（タブ・ファイルの名前を見出しに出す）
const PROMPT: &str = "確かめの問いに、タブ・ファイルの名前を出す。問いはどちらの OS でも zz のコンポーネントがウインドウの中に描く（OS の窓・ほかのプロセスへ渡さず、残らない。タブの見出しと同じく、画面に出すだけ）";

/// 拾う語: ディスクへ書く・ほかのプロセスを動かす・ほかの zz へ渡す・端末へ出す・OS へ渡す
const WORDS: &[&str] = &[
    // ディスク
    "fs::write",
    "File::create",
    "File::create_new",
    "File::options",
    "OpenOptions",
    "write_replacing",
    "hard_link",
    "fs::copy",
    "fs::rename",
    "symlink",
    "create_dir",
    "create_dir_all",
    "DirBuilder",
    // ほかのプロセス
    "Command::new",
    "UnixStream",
    "UnixListener",
    "TcpStream",
    "set_var",
    // 端末
    "eprintln",
    "println",
    "eprint!",
    "print!",
    "dbg!",
    "io::stdout",
    "io::stderr",
    "panic::set_hook",
    // OS
    "prompt_for_new_path",
    "prompt_for_paths",
    "window.prompt",
    "prompt::ask",
    "cx.prompt",
    "set_menus",
    "show_system_notification",
    "notify_os",
    "start_drag",
    "start_external_drag",
    "add_recent_document",
    "set_window_title",
    "open_url",
    "reveal_path",
    "open_with_system",
    "write_to_clipboard",
];

/// クリップボードへ写す口のわけ（どれも利用者が写すと言ったときだけ。機微なタブからの写しも、今は止めない）
const CLIPBOARD: &str = "利用者が写すと言ったときだけ。機微なタブから写したものは、期限（60 秒）で空にする（workspace/clipboard_expiry.rs）。機微でなければ触らない";

/// 外へ出す口の表: `src/` からのファイル・語・数・機微なタブの中身とパスがそこを通らないわけ（か、止めている所・
/// そのままにするわけ）
const OUTFLOWS: &[(&str, &str, usize, &str)] = &[
    // ディスク: zz のデータのフォルダ
    (
        "host/session/store.rs",
        "File::create",
        1,
        "session.json の一時ファイル。機微なタブはセッションの一覧に入れない（tab_slot の session_tab）",
    ),
    (
        "host/session/store.rs",
        "File::options",
        2,
        "持ち主の錠（session.lock。空で、名前は決まった文字）と、タブの本文のファイル（持ち主のときだけ書く）。一覧に無いタブの本文は書かないので、機微なタブの本文は入らない",
    ),
    (
        "host/session/store.rs",
        "fs::rename",
        4,
        "session.json の置き換えと、session.broken/ への退避（戻せなかった本文 1 つ・読めなかったときのほかの持ち分のフォルダ。フォルダごと、だめなら 1 つずつ）。中身は書いたもののままで、機微なタブの本文は入らない（機微になる前に書いた分は残る）",
    ),
    (
        "host/session/store/cleanup.rs",
        "OpenOptions",
        1,
        "退避したファイル（session.json.broken・session.broken/ の中）の時刻を今にする（中身は書かない）",
    ),
    (
        "host/session.rs",
        "fs::rename",
        1,
        "読めなかった session.json を隣の session.json.broken へ退避（持ち主のときだけ読むので、持ち主のときだけ）。機微なタブは書かないので入らない（機微になる前に書いた分は残る）",
    ),
    (
        "host/recent_store.rs",
        "write_replacing",
        1,
        "最近開いたファイル（パス）と最近使ったコマンド（ID だけ）。機微なタブのパスは足さず、一覧にあれば消す",
    ),
    (
        "host/recording_store.rs",
        "write_replacing",
        2,
        "入力の記録（場面と本文のファイル）。機微なタブが開いている間は始めず、途中で開いたら書かずに捨てる",
    ),
    (
        "host/usage_store.rs",
        "write_replacing",
        1,
        "使用回数。コマンドの ID・Ex の名前・Vim の表の行の名前だけ（Ex の引数は数えない）",
    ),
    (
        "host/usage_store.rs",
        "fs::rename",
        1,
        "読めなかった使用回数のファイルの退避（中身は書いたもののまま）",
    ),
    (
        "logger.rs",
        "File::create",
        1,
        "ログのファイル。機微なタブが開いている間は、ファイルの名前を伏せ、細かさを debug までに下げる",
    ),
    (
        "logger.rs",
        "fs::rename",
        1,
        "ログの世代を送る（中身は変えない）",
    ),
    (
        "instrument.rs",
        "fs::write",
        1,
        "計装の報告（環境変数で頼んだときだけ）。スパンの名前と時間だけ",
    ),
    (
        "host/file.rs",
        "write_replacing",
        1,
        "zz のデータを置き換えて書く関数の定義（中身は呼ぶ所の行のとおり）",
    ),
    (
        "host/file.rs",
        "File::create",
        1,
        "置き換えて書く一時ファイル。中身は置き換える先と同じ（呼ぶ所で機微なものを除いてある）",
    ),
    (
        "host/file.rs",
        "fs::rename",
        1,
        "置き換えて書く一時ファイルを置き換える先へ移す",
    ),
    // ディスク: 利用者のファイル・設定
    (
        "host/file/save.rs",
        "fs::write",
        1,
        "利用者のファイルへの、その場で書く保存。頼まれた先へ本文を書くので、そのまま",
    ),
    (
        "host/file/save.rs",
        "File::options",
        1,
        "利用者のファイルへの、名前を替える保存の一時ファイル（保存先と同じフォルダの `.<名前>.zz-<番号>-<番号>.tmp`）。中身は頼まれた本文で、書き終えたら保存先の名前へ替え、替えずに終わったら消す。機微なタブの保存でも作る（保存先と同じアクセス権で、保存先のフォルダに置く）",
    ),
    (
        "host/file/save.rs",
        "fs::rename",
        1,
        "名前を替える保存の一時ファイルを、保存先の名前へ替える",
    ),
    (
        "host/config_file.rs",
        "File::create_new",
        1,
        "設定ファイルのひな形（なければ作る、あればやめる、を OS に 1 つの操作でさせる。シンボリックリンクも「ある」）。zz が設定ファイルに書くのはここだけ。中身は組み込みのひな形で、文書の中身もパスも入らない",
    ),
    (
        "host/state_store.rs",
        "write_replacing",
        1,
        "状態ファイル。初期設定を済ませた印と、初期設定・テーマの選択で選んだ言語とキーとテーマの名前・初めての起動の最初の値だけ。初期設定は機微なタブの上にも出るが、タブの中身も名前も読まない。文書の中身もパスも入らない",
    ),
    (
        "host/definitions.rs",
        "fs::write",
        1,
        "同梱のテーマを設定のフォルダへ書き出す。文書の中身もパスも入らない",
    ),
    (
        "handoff/listen.rs",
        "File::options",
        1,
        "端末の zz を受ける口の錠のファイル（中身は書かない）",
    ),
    (
        "handoff/listen.rs",
        "DirBuilder",
        2,
        "端末の zz を受ける口のフォルダ（決まった名前。文書の中身もパスも入らない）",
    ),
    // ほかのプロセス
    (
        "external_command.rs",
        "Command::new",
        2,
        "外部コマンド（:!・:r !・フィルタ）。選んだ範囲を標準入力で渡すのは利用者が頼んだことなので、そのまま。ログはコマンドの文も出力も書かない。もう 1 つは止めたコマンドのプロセスグループに送る /bin/sh の kill で、グループの番号だけを渡す",
    ),
    (
        "git.rs",
        "Command::new",
        1,
        "git の状態と HEAD の中身を読む。ファイルの名前が引数に入る（動いている間だけ、ほかのプロセスから見える）。本文は渡さず何も残さないので、そのまま",
    ),
    (
        "handoff.rs",
        "Command::new",
        1,
        "端末から離れた自分を、利用者が打った元の引数で起こす。打ったものを渡すだけなので、そのまま",
    ),
    (
        "login_path.rs",
        "Command::new",
        1,
        "ログインシェルに PATH を聞く。文書の中身もパスも渡さない",
    ),
    (
        "host/zz_command.rs",
        "Command::new",
        1,
        "zz のコマンドを置く（macOS で管理者の権限を osascript に頼む）。文書の中身もパスも渡さない",
    ),
    (
        "palette_view.rs",
        "Command::new",
        1,
        "プロセスでなく、gpui のコマンドパレットの部品を作る",
    ),
    // OS
    (
        "workspace.rs",
        "set_window_title",
        2,
        "ウインドウの題。機微なタブを選んでいる間は zz だけにする",
    ),
    (
        "host.rs",
        "open_with_system",
        1,
        "OS の既定のアプリで開く（頼んだときだけ、パスを OS へ渡す）。そのまま",
    ),
    (
        "host.rs",
        "reveal_path",
        1,
        "ファイルマネージャで見せる（頼んだときだけ、パスを OS へ渡す）。そのまま",
    ),
    (
        "host.rs",
        "write_to_clipboard",
        1,
        "クリップボードを空にする（空のテキストか空の一覧を書くだけ）。機微なタブから写したものを、期限で消すときだけ",
    ),
    (
        "document_view/preview.rs",
        "open_url",
        1,
        "プレビューのリンクを開く（押したときだけ、URL を OS へ渡す）。そのまま",
    ),
    ("workspace.rs", "write_to_clipboard", 1, CLIPBOARD),
    (
        "document_view/vim_effects.rs",
        "write_to_clipboard",
        1,
        CLIPBOARD,
    ),
    (
        "document_view/table/effects.rs",
        "write_to_clipboard",
        1,
        CLIPBOARD,
    ),
    (
        "document_view/preview.rs",
        "write_to_clipboard",
        1,
        CLIPBOARD,
    ),
    (
        "document_view/diff_listing.rs",
        "write_to_clipboard",
        1,
        CLIPBOARD,
    ),
    // ほかの zz とのソケット
    (
        "handoff.rs",
        "UnixStream",
        3,
        "動いている zz へ、端末の zz が開くものを渡す（同じ利用者のフォルダのソケット。開くパスが通るが、どちらの zz もどこにも書かない）",
    ),
    (
        "handoff/listen.rs",
        "UnixStream",
        5,
        "端末の zz から頼みを受け、決まった返事（受けた・断った・閉じた）を返す。パスも本文も返さない",
    ),
    // 端末
    (
        "handoff.rs",
        "io::stderr",
        1,
        "動いている zz へ渡せなかったわけ（決まった文だけ。handoff::Failure::text）",
    ),
    (
        "main.rs",
        "eprintln",
        1,
        "ウインドウを作れなかった誤り（GPUI が返す文だけで、パスも本文も入らない）",
    ),
    (
        "main.rs",
        "io::stdout",
        3,
        "--help・--version・--keys の文（決まった文だけ）",
    ),
    (
        "main.rs",
        "io::stderr",
        1,
        "使い方の誤り（知らない引数・行番号の字。開くファイルを読む前なので、本文は入らない）",
    ),
    (
        "login_path.rs",
        "io::stdout",
        1,
        "端末から動いているかを調べるだけ（書かない）",
    ),
    (
        "logger.rs",
        "eprintln",
        1,
        "panic の場所（ソースのファイルと行）だけ。機微なタブが開いている間は、panic の文を出さない",
    ),
    // OS のダイアログとメニュー
    (
        "document_view/saving.rs",
        "prompt_for_new_path",
        1,
        "保存先のダイアログ（Linux はポータルという別のプロセス）に、始めのフォルダと名前の候補を渡す。機微なタブの候補は決まった名前（Document::suggested_name）",
    ),
    (
        "workspace.rs",
        "prompt_for_paths",
        1,
        "開くファイルを選ぶダイアログ。渡すのは、ファイルを選ぶか・いくつも選ぶかだけ（パスは渡さない）",
    ),
    (
        "prompt.rs",
        "window.prompt",
        1,
        "確かめの問いを出すただ 1 つの口（prompt::ask）。上流に渡し、上流は zz のコンポーネントの窓（prompt::view）に描かせる（OS の窓へは渡さない）。渡すのは呼ぶ所の題・説明と、決まったボタンの名前だけ。ログには書かない",
    ),
    (
        "workspace/close.rs",
        "prompt::ask",
        1,
        "閉じる前の確かめの問いに、タブの名前を出す（ほかの確かめの問いと同じく、zz のコンポーネントがウインドウの中に描くだけ）",
    ),
    ("workspace/huge_line.rs", "prompt::ask", 1, PROMPT),
    (
        "document_view/status_menus.rs",
        "prompt::ask",
        1,
        "文字コードを替えて開き直すかの確かめ（決まった文と文字コードの名前だけ）",
    ),
    (
        "document_view/saving.rs",
        "prompt::ask",
        1,
        "固定長のレコードの形に合わないまま保存するかの確かめ（決まった文と、行の数・最初の行の番号・桁数・文字コードと改行の名前だけ。タブ・ファイル・項目の名前と値は出さないので、機微なタブでも同じ）",
    ),
    (
        "menu_bar.rs",
        "set_menus",
        1,
        "メニューバー（最近使ったファイルの名前を並べる）。機微なファイルは最近使ったファイルに入れない",
    ),
    // 場面を流す道具（scene-player の feature のときだけ。製品には入らない）
    (
        "scene_player.rs",
        "eprintln",
        3,
        "場面を流せなかったわけを出す（場面を流す道具だけ）",
    ),
    (
        "scene_player.rs",
        "fs::write",
        4,
        "場面の結果の文・場面のファイルの写し・時間の表（perf.tsv）・要素のツリーの頭（使っているフォントの名前）を書く（場面を流す道具だけ）。時間の表は場面の再生のときだけ書き、入るのは決まった語・手順の番号・スパンの名前・時間と数だけで、タブやファイルの名前も本文も入らない",
    ),
    (
        "scene_player.rs",
        "OpenOptions",
        2,
        "要素のツリー（elements.tree）に、画像を撮るたびに要素の行を書き足す（場面を流す道具だけ）。要素の値には本文や表のセルの文字が入る（長い値は長さとハッシュだけ）。書くのは結果のフォルダだけで、画像にも同じ本文が描かれている。もう 1 つは、場面の終わりに名前付きパイプを書く側で開いてすぐ閉じる所で、何も書かない",
    ),
    (
        "scene_player.rs",
        "fs::copy",
        1,
        "場面のログを結果のフォルダへ写す（場面を流す道具だけ）",
    ),
    // フォルダを作る（新しいファイルの親のフォルダのほかは、名前は決まった字か、時刻・プロセスの番号。ファイルの名前と
    // 本文は入らない）
    (
        "host/config_file.rs",
        "create_dir_all",
        1,
        "設定ファイルのひな形を書く前に、設定フォルダを作る",
    ),
    (
        "host.rs",
        "create_dir",
        1,
        "フォルダを作る口（Host::create_dir。仕事を I/O ワーカーに渡すだけ）。呼ぶのは設定フォルダの中のフォルダ（テーマ・言語の定義）を開くとき",
    ),
    (
        "host/io_worker.rs",
        "create_dir",
        1,
        "I/O ワーカーのフォルダを作る仕事（FileJob::CreateDir）が呼ぶ file::create_dir",
    ),
    (
        "host/file.rs",
        "create_dir",
        1,
        "Host::create_dir の本物（file::create_dir の定義）",
    ),
    (
        "host/file.rs",
        "create_dir_all",
        1,
        "Host::create_dir の本物（file::create_dir）",
    ),
    (
        "workspace.rs",
        "create_dir",
        1,
        "設定フォルダの中のフォルダ（テーマ・言語の定義）を、開く前に作る",
    ),
    (
        "host/file/save.rs",
        "create_dir",
        1,
        "新しいファイルのタブを保存する書く仕事が、書く前に親のフォルダを作る（file::create_dir）。名前は利用者が書いた保存先のパスそのもので、ファイルを書くのと同じ所にしか作らない（機微なタブでも保存と同じく作る。ログにはフォルダの名前を書かない）",
    ),
    ("logger.rs", "create_dir_all", 1, "ログのフォルダを作る"),
    (
        "host/recent_store.rs",
        "create_dir_all",
        1,
        "最近開いたファイルを書くフォルダを作る",
    ),
    (
        "host/recording_store.rs",
        "create_dir_all",
        1,
        "入力の記録を置くフォルダを作る",
    ),
    (
        "host/recording_store.rs",
        "create_dir",
        1,
        "入力の記録 1 つのフォルダ（名前は記録を始めた日時）。機微なタブを開くと、記録を捨ててフォルダごと消す",
    ),
    (
        "host/session/store.rs",
        "create_dir_all",
        5,
        "データフォルダ・session/・session.broken/ を作る（書き出し・退避・持ち主の錠の前）",
    ),
    (
        "host/session/store.rs",
        "create_dir",
        1,
        "この起動の持ち分のフォルダ（名前はプロセスの番号と時刻と通し番号）。持ち主のときだけ",
    ),
    (
        "host/definitions.rs",
        "create_dir_all",
        1,
        "同梱のテーマを書き出す前に、設定フォルダの中のテーマのフォルダを作る",
    ),
    (
        "host/usage_store.rs",
        "create_dir_all",
        1,
        "使用回数を書くフォルダを作る",
    ),
    (
        "host/state_store.rs",
        "create_dir_all",
        1,
        "状態ファイルを書くフォルダを作る",
    ),
    (
        "scene_player.rs",
        "create_dir_all",
        1,
        "場面の結果のフォルダを作る（場面を流す道具だけ）",
    ),
    // 端末の zz コマンドのリンク
    (
        "host/zz_command.rs",
        "create_dir_all",
        1,
        "端末の zz コマンドのリンクを置くフォルダを作る（利用者が頼んだときだけ）",
    ),
    (
        "host/zz_command.rs",
        "symlink",
        1,
        "端末の zz コマンドのリンク（先は zz の実行ファイル。利用者が頼んだときだけ）",
    ),
    // ほかのプロセス・OS
    (
        "handoff/listen.rs",
        "UnixListener",
        4,
        "動いている zz の受け口（データフォルダの決まった名前のソケット）。受けた頼みには決まった返事だけを返す",
    ),
    (
        "document_view/notices.rs",
        "notify_os",
        1,
        "エラーの知らせを OS の通知にも出す（設定の window.os_notifications が ON のときだけ）。OS の通知の一覧に残るので、機微なタブ（このタブか、ほかのタブ）が開いている間は、知らせの文の代わりに決まった文を出す（Core の app::os_notice が決める）",
    ),
    (
        "host.rs",
        "notify_os",
        2,
        "OS の通知の口の宣言と、本物の環境の中身（渡されたものを OS に渡すだけ。何を渡すかは呼ぶ所で決める）",
    ),
    (
        "host.rs",
        "show_system_notification",
        1,
        "OS の通知（Host::notify_os）。呼ぶのはエラーの知らせ（document_view/notices.rs）だけで、機微なタブが開いている間は決まった文だけを渡す",
    ),
    (
        "logger.rs",
        "panic::set_hook",
        1,
        "落ちたときの場所をログと標準エラーに書く。機微なタブが開いている間は文を書かず、場所だけ（log_panics）",
    ),
];

/// 子のモジュールのファイルを置くフォルダ（`a.rs` なら `a/`、`a/mod.rs`・`main.rs`・`lib.rs` なら同じフォルダ）
fn children_dir(file: &Path) -> PathBuf {
    let parent = file.parent().unwrap_or(Path::new(""));
    match file.file_stem().and_then(|stem| stem.to_str()) {
        Some("mod" | "main" | "lib") | None => parent.to_path_buf(),
        Some(stem) => parent.join(stem),
    }
}

/// テストのコードを除いたコード
fn production_code(file: &Path) -> String {
    without_test_items(&code_only(&fs::read_to_string(file).unwrap()))
}

/// `root`（`main.rs` か `lib.rs`）から `mod` の宣言でたどれる製品のファイルと、そのコード（テストのモジュールは除く）
fn production_files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(file) = pending.pop() {
        let code = production_code(&file);
        let dir = children_dir(&file);
        for child in declared_modules(&code) {
            let flat = dir.join(format!("{child}.rs"));
            pending.push(if flat.is_file() {
                flat
            } else {
                dir.join(&child).join("mod.rs")
            });
        }
        files.push((file, code));
    }
    files.sort();
    files
}

fn is_identifier(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// コードの中の `word` の数（前後が識別子の続きでないもの）
fn count_word(code: &str, word: &str) -> usize {
    code.match_indices(word)
        .filter(|&(at, _)| {
            let before = code[..at].chars().next_back();
            let after = code[at + word.len()..].chars().next();
            !before.is_some_and(is_identifier) && !after.is_some_and(is_identifier)
        })
        .count()
}

/// `use` で `fs` から名前だけを取り込んだ、`fs::` を付けて数える関数（[`WORDS`] の `fs::…`）と `*`。取り込むと
/// `fs::` を付けずに呼べて、数えられない
fn bare_fs_writers(code: &str) -> Vec<String> {
    let writers: Vec<&str> = WORDS
        .iter()
        .filter_map(|word| word.strip_prefix("fs::"))
        .collect();
    let mut found = Vec::new();
    for (at, _) in code.match_indices("use ") {
        if code[..at].chars().next_back().is_some_and(is_identifier) {
            continue;
        }
        let tree = code[at..].split(';').next().unwrap_or_default();
        for (at, _) in tree.match_indices("fs::") {
            if tree[..at].chars().next_back().is_some_and(is_identifier) {
                continue;
            }
            let rest = &tree[at + "fs::".len()..];
            let names = match rest.strip_prefix('{') {
                Some(group) => group.split('}').next().unwrap_or_default(),
                None => rest,
            };
            for name in names.split(',') {
                let name: String = name
                    .trim_start()
                    .chars()
                    .take_while(|&c| is_identifier(c) || c == '*')
                    .collect();
                if name == "*" || writers.contains(&name.as_str()) {
                    found.push(name);
                }
            }
        }
    }
    found
}

/// 製品のファイル（`base` からの相対パス）ごとの、拾う語の数（0 のものは入れない）
fn outflows_in(base: &Path, root: &Path) -> BTreeMap<(String, &'static str), usize> {
    let mut found = BTreeMap::new();
    for (file, code) in production_files(root) {
        let shown = file
            .strip_prefix(base)
            .unwrap_or(&file)
            .to_string_lossy()
            .into_owned();
        for &word in WORDS {
            let count = count_word(&code, word);
            if count > 0 {
                found.insert((shown.clone(), word), count);
            }
        }
    }
    found
}

#[test]
fn every_outflow_in_the_code_is_in_the_table() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = base.join("src");
    assert!(
        production_files(&src.join("main.rs")).len() > 100,
        "製品のファイルをたどれていない"
    );
    let found = outflows_in(&src, &src.join("main.rs"));
    let mut problems = Vec::new();
    for ((file, word), &count) in &found {
        match OUTFLOWS
            .iter()
            .find(|(row_file, row_word, _, _)| row_file == file && row_word == word)
        {
            None => problems.push(format!(
                "表にない: (\"{file}\", \"{word}\", {count}, \"…\")"
            )),
            Some((_, _, expected, _)) if *expected != count => {
                problems.push(format!(
                    "数が違う: {file} の {word} は {count} 個（表は {expected}）"
                ));
            }
            Some(_) => {}
        }
    }
    for (file, word, _, reason) in OUTFLOWS {
        if !found.contains_key(&(file.to_string(), *word)) {
            problems.push(format!(
                "どこにも当たらない行（表から消す）: {file} の {word}"
            ));
        }
        assert!(!reason.trim().is_empty(), "{file} の {word} にわけがない");
    }
    assert!(
        problems.is_empty(),
        "外へ出す口が表（OUTFLOWS）と合わない。口を足したら、機微なタブ（言語の定義に sensitive = true）の\
         中身とパスがそこを通るかを調べ、通さないわけか止める所を決めて表に書く:\n{}",
        problems.join("\n")
    );
}

/// Core（`crates/core/src/`）は、ファイルにもプロセスにも OS にも触らない
#[test]
fn the_core_has_no_outflow() {
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/core/src");
    let files = production_files(&core.join("lib.rs"));
    assert!(files.len() > 50, "Core のファイルをたどれていない");
    let found = outflows_in(&core, &core.join("lib.rs"));
    assert!(found.is_empty(), "Core に外へ出す口がある: {found:?}");
}

/// 語は識別子の切れ目で数え、コメントと文字列とテストのコードは見ない
#[test]
fn words_are_counted_in_production_code_only() {
    let source = r#"
        // std::fs::write(path, "comment")
        let text = "fs::write(in a string)";
        std::fs::write(path, bytes)?;
        fs::write_all(x);
        my_fs::write(x);
        crate::file::write_replacing(&path, bytes)?;
        let answer = window.prompt(level, title, None, &buttons, cx);
        let prompt = self.loss_prompt(&losing);
        let answer = crate::prompt::ask(&prompt.title, None, &choices, window, cx);
        let other = my_prompt::ask(x);
        eprintln!("{message}");
        eprint!("{message}");
        std::fs::create_dir_all(dir)?;
        #[cfg(test)]
        fn helper() { std::fs::write(path, bytes).unwrap(); }
        #[cfg(test)]
        mod tests;
    "#;
    let code = without_test_items(&code_only(source));
    assert_eq!(count_word(&code, "fs::write"), 1);
    assert_eq!(count_word(&code, "write_replacing"), 1);
    assert_eq!(count_word(&code, "window.prompt"), 1);
    // `prompt::ask` は、ほかの名前の続き（`my_prompt::ask`）では数えない
    assert_eq!(count_word(&code, "prompt::ask"), 1);
    assert_eq!(count_word(&code, "eprintln"), 1);
    assert_eq!(count_word(&code, "println"), 0);
    // `print!` は `eprint!` `println!` の中では数えない。`create_dir` は `create_dir_all` の中では数えない
    assert_eq!(count_word(&code, "eprint!"), 1);
    assert_eq!(count_word(&code, "print!"), 0);
    assert_eq!(count_word(&code, "create_dir_all"), 1);
    assert_eq!(count_word(&code, "create_dir"), 0);
    assert_eq!(declared_modules(&code), Vec::<String>::new());
}

/// 製品のコードは、`fs::` を付けて数える関数を、名前だけで取り込まない
#[test]
fn fs_writers_are_not_imported_bare() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let problems: Vec<String> = production_files(&src.join("main.rs"))
        .into_iter()
        .filter_map(|(file, code)| {
            let names = bare_fs_writers(&code);
            (!names.is_empty()).then(|| format!("{}: {names:?}", file.display()))
        })
        .collect();
    assert!(
        problems.is_empty(),
        "fs の関数を名前だけで取り込んでいる（`fs::` を付けて呼ぶ。付けないと外へ出す口の数に入らない）:\n{}",
        problems.join("\n")
    );
}

/// 名前だけの取り込みは、1 つでも、まとめた中でも、別名でも、`*` でも見つける。`fs::` を付けて呼ぶ所と、書かない
/// 名前の取り込みは見ない
#[test]
fn bare_fs_writers_are_found_in_use_trees() {
    let code = code_only(
        r"
        use std::fs::write;
        use std::fs::{self, DirBuilder, File, copy};
        use smol::fs::{rename as move_file};
        use std::fs::*;
        use std::fs::{File, Permissions};
        use my_fs::write;
        fn f() { std::fs::write(path, bytes)?; fs::rename(a, b)?; }
        ",
    );
    assert_eq!(bare_fs_writers(&code), ["write", "copy", "rename", "*"]);
}
