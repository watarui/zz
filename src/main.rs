//! zz の画面（Imperative Shell）。
//!
//! - [`workspace`] — ウインドウ（タイトルバーのタブ）
//! - [`document_view`] — タブ 1 つ分の画面（エディタ・Vim・ステータスバー）
//! - [`actions`] — ウインドウが受ける Action（タブの画面・メニュー・キーの割り当てからも送る）
//! - [`registry`] — コマンドの表（ID・Action・既定のキー・パレットとメニューバーの項目。
//!   キーの割り当て・パレット・メニューバーはここから作る）
//! - [`shortcuts`] — キーの割り当て
//! - [`host`] — ウインドウが外界（ファイル・設定・データフォルダ）に頼むことの入口（テストでは差し替える）。
//!   ファイルの読み書き・セッションの保存と復元・設定ファイルを読むのは、この下の非公開のモジュール
//!
//! `cargo run -- <ファイル>...` で、前回のタブを戻したうえでファイルをタブで開く。
//! 引数の読み方（`--diff` `--help` `パス:行:列` など）は `zz_core::cli`。
//! zz が動いていれば、ウインドウを作らずにファイルをその zz に渡して終わる（[`handoff`]）。

#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "テストは一時フォルダのファイルとソースを読み書きする。製品のコードは、テストでないビルドで確かめる"
    )
)]

mod actions;
mod assets;
mod diff_view;
mod document_view;
mod external_command;
mod git;
mod handoff;
mod highlight;
mod host;
mod i18n;
mod instrument;
mod languages;
#[cfg(test)]
mod layering_tests;
#[cfg(test)]
mod list_keys_tests;
#[cfg(test)]
mod log_names_tests;
mod logger;
mod login_path;
mod menu_bar;
mod menu_parts;
mod open_urls;
#[cfg(test)]
mod outflow_tests;
mod palette_entries;
mod palette_view;
mod paths;
mod prompt;
mod recent_ex_commands;
mod recording;
mod registry;
#[cfg(test)]
mod retired_names_tests;
mod rope_text;
#[cfg(feature = "scene-player")]
mod scene_player;
mod shortcuts;
mod tab_content;
#[cfg(test)]
mod test_support;
mod theme;
mod usage;
mod workspace;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, WindowBounds, WindowDecorations, WindowOptions, px, size};
use smol::channel::Receiver;

use zz_core::app::setup::{self, SetupOrigin};
use zz_core::app::state_file::{SetupMark, StateFile};
use zz_core::cli::handoff::{Handoff, Launcher, OPENED_FILES_WAIT, Plan};
use zz_core::cli::{self, Invocation, Launch, Request, Run};
use zz_core::config::{ConfigEnum, SettingChoices};
use zz_core::i18n::UiLanguage;

use actions::Quit;
use handoff::listen::{Arrival, Claim, Listening};
use host::{Answer, Host as _};
use workspace::{Remembered, Workspace};

/// 使い方の誤りの終了コード（`diff` `grep` などと同じく 2）
const USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    // 場面の再生を頼まれたとき（`cargo xtask shot` が起動する）は、ウインドウを出さずに場面を流して終わる
    #[cfg(feature = "scene-player")]
    if let Some(code) = scene_player::run_if_requested() {
        return code;
    }
    // `--help` `--version` `--keys` と使い方の誤りは、ウインドウもログも作らずに終わる
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    // 書けなくても（`zz --help | head -1` で読み手が先に閉じたなど）落とさない
    match cli::parse(&arguments) {
        Ok(Invocation::Help) => {
            let _ = write!(std::io::stdout(), "{}", cli::USAGE);
        }
        Ok(Invocation::Version) => {
            let _ = writeln!(std::io::stdout(), "zz {}", env!("CARGO_PKG_VERSION"));
        }
        Ok(Invocation::Keys(language)) => print_keys(language),
        Ok(Invocation::Run(run)) => return start(run, &arguments),
        Err(error) => {
            let _ = write!(std::io::stderr(), "zz: {error}\n\n{}", cli::USAGE);
            return ExitCode::from(USAGE_ERROR);
        }
    }
    ExitCode::SUCCESS
}

/// キーの台帳（Markdown）を標準出力に書く。キーは既定の設定のもの（設定ファイルの `[keys]` と `vim.leader` は
/// 読まない。文書に使うので、誰の手元でも同じキーにする）。言語は `language`、なければ設定ファイルの `ui.language`、
/// なければ状態ファイルの言語（どちらも読めなければ既定）。設定ファイルのひな形は書かない
fn print_keys(language: Option<UiLanguage>) {
    let language = language.unwrap_or_else(|| {
        // ウインドウを出さないので、I/O ワーカーの仕事をそのまま待つ
        let host = host::Disk::new();
        let (config, state) =
            smol::block_on(async { (host.read_config().await, host.read_state().await) });
        let (_, written, _) = config.or_defaults();
        written
            .language
            .or(state.choices.language)
            .unwrap_or_default()
    });
    let defaults = zz_core::config::AppConfig::default();
    let markdown = zz_core::app::key_ledger::markdown(
        language,
        &shortcuts::app_command_keys(&defaults.keys.shortcuts),
        &registry::leader(&defaults),
        defaults.vim.label_jump,
    );
    let _ = write!(std::io::stdout(), "{markdown}");
}

/// zz が動いていれば、開くものを渡して終わる（渡し役。ウインドウを作らない。`--wait` なら、渡したファイルの
/// タブを閉じるまで待つ）。動いていなければ、受け口を開いて自分がウインドウを出す（[`run`]。`--wait` は、終わるまで
/// 端末を占めることで待つ）。
///
/// 渡し役は、ログ・計装・設定・セッション・使用回数に触れる前に終わる（ログを始めると、動いている zz のログを
/// 送ってしまう）。受け口を開くのは、ここ（ふつうの起動）だけ。差分ビューアとして呼ばれたとき（`--diff`）は、
/// 今までどおり別のプロセスで比べる（渡さず、受け口も開かず、端末からも離さない）。
///
/// Linux の端末から起動したときは、端末から離れた zz を元の引数 `arguments` で起こし直して、プロンプトを返す
/// （`--foreground` なら離さない）。
///
/// 今のフォルダが消えていて、引数の相対パスを解けなければ、わけを端末に書いて終了コード 1 で終わる（渡さず、
/// ウインドウも出さない）。絶対パスだけなら、今までどおり渡すか、自分がウインドウを出す
///
/// macOS の Finder などが引数なしで起こしたときは、開くファイルが起動のあとで届く（[`Handoff::awaits_opened_files`]）。
/// すぐには渡さず、受け口の持ち主になれるかを先に見る。なれればウインドウを出して届いたものを開き、ほかの zz が
/// 持ち主なら、届くのを待ってから渡す（[`hand_over_opened_files`]）
fn start(
    Run {
        requests,
        wait,
        terminal,
    }: Run,
    arguments: &[OsString],
) -> ExitCode {
    let (sender, arrivals) = smol::channel::unbounded::<Arrival>();
    let plan = match Launch::of(&requests) {
        Launch::Normal => Handoff::of(&requests, wait, std::env::current_dir().ok().as_deref()),
        Launch::DiffOnly | Launch::SessionHeld => Plan::Separate,
    };
    // 今のフォルダが消えていて相対パスを解けなければ、渡さず、ウインドウも出さずに終わる
    let handoff = match plan {
        Plan::Hand(handoff) => Some(handoff),
        Plan::NoFolder => {
            return handoff::finish(handoff::Given::Failed(handoff::Failure::NoFolder));
        }
        Plan::Separate => None,
    };
    let Some((handoff, dir)) = handoff.zip(paths::runtime_dir()) else {
        drop(sender);
        run(requests, Listening::Skipped, arrivals);
        return ExitCode::SUCCESS;
    };
    let launcher = Launcher::of(
        cfg!(target_os = "macos"),
        std::os::unix::process::parent_id() == 1,
    );
    let awaits_opened_files = handoff.awaits_opened_files(launcher);
    if !awaits_opened_files && let Ok(given) = handoff::deliver(&dir, &handoff) {
        return handoff::finish(given);
    }
    // 起こせなければ、離さずに自分がウインドウを出す
    if handoff::detaches(terminal) && handoff::detach(arguments).is_ok() {
        return handoff::finish(handoff::follow(&dir, &handoff));
    }
    let listening = Claim::take(&dir, move |arrival| {
        // 受けるウインドウがもうなければ、受けずに捨てる（`ok` を返さないので、渡し役は返事がないとして 1 で終わる）
        let _ = sender.try_send(arrival);
    });
    // ほかの zz が持ち主: 開くファイルが起動のあとで届くなら、届くのを待ってから渡す
    if matches!(listening, Listening::Held) && awaits_opened_files {
        return hand_over_opened_files(dir, handoff);
    }
    // 同時に起動したほかの zz が持ち主になった: その zz が受け口を開くのを待って渡す
    if matches!(listening, Listening::Held)
        && let Ok(given) = handoff::deliver_within(&dir, &handoff, handoff::RACE_LIMIT)
    {
        return handoff::finish(given);
    }
    run(requests, listening, arrivals);
    ExitCode::SUCCESS
}

/// macOS の Finder などが引数なしで起こした zz が、ほかの zz に渡す側になったとき: ウインドウを出さずに起動を終え、
/// 開くファイルが Apple Event で届くのを [`OPENED_FILES_WAIT`] だけ待ち、届いたファイルを足して渡して終わる（何も
/// 届かなければ空の頼みを渡し、動いている zz を前に出す）。ほかの zz が受け口を開く途中なら、[`handoff::RACE_LIMIT`]
/// まで待つ。渡し役なので、ログは書かない（届いたかは、受けた zz のログの `handoff.received` の `files` で分かる）。
/// 渡せなかったわけは端末に出す（Finder から起こしたときは誰も読まない）
fn hand_over_opened_files(dir: PathBuf, handoff: Handoff) -> ExitCode {
    let (sender, receiver) = smol::channel::unbounded::<Vec<String>>();
    let app = gpui_kit::application();
    app.on_open_urls(move |urls| {
        let _ = sender.try_send(urls);
    });
    app.run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(OPENED_FILES_WAIT).await;
            let opened: Vec<PathBuf> = std::iter::from_fn(|| receiver.try_recv().ok())
                .flatten()
                .filter_map(|url| open_urls::file_path(&url))
                .collect();
            let handoff = handoff.with_opened_files(opened);
            let given = cx
                .background_spawn(async move {
                    handoff::deliver_within(&dir, &handoff, handoff::RACE_LIMIT)
                })
                .await;
            // 終了コードは返せない（GPUI を終えるとプロセスが終わる）。起こした Finder や `open` は読まない
            let _ = handoff::finish(
                given.unwrap_or(handoff::Given::Failed(handoff::Failure::NoAnswer)),
            );
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ExitCode::SUCCESS
}

/// macOS で、入力欄で文字のキーを押し続けたら、アクセント付きの文字の候補を出さずに文字を繰り返す。
///
/// macOS の既定は候補を出して繰り返さない。Normal モード（入力欄にフォーカスがない）では繰り返すので、そのままでは
/// モードで動きが違う。アプリの設定に書くので、このアプリにだけ効く（起動のたびに書く）
#[cfg(target_os = "macos")]
fn repeat_held_keys() {
    use objc2_foundation::{NSString, NSUserDefaults};
    NSUserDefaults::standardUserDefaults()
        .setBool_forKey(false, &NSString::from_str("ApplePressAndHoldEnabled"));
}

/// ウインドウを出す。`requests` は、セッションを戻したあとに開く（戻したタブで開いていれば読み直さない）。
/// 受け口（`listening`）に届いた頼みは `arrivals` から受けて、ウインドウで開く
fn run(requests: Vec<Request>, listening: Listening, arrivals: Receiver<Arrival>) {
    instrument::started();
    logger::init();
    // 受け口を開いた結果は、ログを始めてから書く（終了するときにソケットを消す）
    let mut claim = listening.logged();
    // 設定にフォント名がないときの等幅フォントを、OS に尋ね始めておく（ウインドウを作るまでの間に裏で）
    theme::prefetch_system_font();
    #[cfg(target_os = "macos")]
    repeat_held_keys();

    // Finder の「このアプリで開く」などで渡されたファイル。起動の途中（ウインドウを作る前）にも届くので、ためておいて
    // ウインドウで開く（`Workspace::open_on_launch`。ウインドウを作るまでに届いていたものは、引数と同じに開く）
    let (sender, receiver) = smol::channel::unbounded::<Vec<String>>();
    let app = gpui_kit::application().with_assets(assets::AppAssets);
    app.on_open_urls(move |urls| {
        let _ = sender.try_send(urls);
    });
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        // OS の通知（設定の `window.os_notifications`）に出すアプリの名前。GPUI は、通知を出す前に渡すことを求める
        cx.set_app_identity("zz", "zz");
        highlight::register_grammars();
        // 確かめの問いは、どちらの OS でも zz のコンポーネントで出す（キーと見た目を OS・言語でそろえる）
        prompt::install(cx);
        // 画面のスレッドが長く止まったら、裏のスレッドからログに `perf.stall` の行を書く
        instrument::watchdog::start(cx);
        // 終了するときは Workspace が on_app_quit でセッションを書き出す。メインのウインドウがあれば、Quit は先に
        // Workspace に届く（失うものがあれば確かめる）。最小化したウインドウだけのときなどは直にここへ来るので、
        // ここでもウインドウごとに確かめる
        cx.on_action(|_: &Quit, cx| {
            if Workspace::may_quit(cx) {
                cx.quit();
            }
        });
        // 終わるときに、処理時間の集計をログに残し、受け口のソケットを消す。ログの書き手が書き終えるのを待つのは、
        // 返す Future の中にする。GPUI は、終了の処理（Workspace のセッションの書き出しなど）を全部呼び、ウインドウを
        // 捨ててから Future を実行するので、それらが書いた行まで待てる（待つ上限は `logger` が決める）
        cx.on_app_quit(move |_| {
            instrument::log_report();
            instrument::write_report_json();
            if let Some(claim) = claim.take() {
                claim.release();
            }
            async { log::logger().flush() }
        })
        .detach();
        // メニューは Workspace が作る（最近使ったファイルを載せるため）
        // ウインドウをすべて閉じたら終わる（macOS でも残らない）
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let Startup {
            host,
            config,
            problems,
            launch,
            remembered,
            offer_setup,
        } = Startup::prepare(&requests, FirstRun::Detect, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(640.)), cx)),
            // Linux のデスクトップが zz.desktop とアイコンを結びつけるための名前
            app_id: Some("zz".to_string()),
            // Linux でもタイトルバーは自分で描き（タブを並べる）、デスクトップのタイトルバーを重ねない。
            // 閉じる・最小化・最大化のボタンは gpui-component のタイトルバーが描く。デスクトップが応じなければ今までどおり
            window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                let mut workspace =
                    Workspace::new(config, remembered, launch, &problems, host, window, cx);
                // 比べられなかった差分の引数は端末にも出す（開けなかったファイルは、裏で読み終えてからウインドウで
                // だけ知らせる）
                for failure in workspace.open_on_launch(&requests, receiver, window, cx) {
                    eprintln!("zz: {}", i18n::render(&failure));
                }
                // 初めての起動: 開いたファイルの上に、初期設定の 1 つ目のパレットを出す
                if offer_setup {
                    workspace.start_setup(SetupOrigin::FirstRun, window, cx);
                }
                Workspace::receive_handoffs(arrivals, window, cx);
                workspace
            })
        });
        // 上流の 0.13.0 から、ウインドウが開くのを待つのは非同期（`Task`）。開けたら前面に出し、
        // 開けなかったら知らせて終わる（ウインドウのないまま残らないように）
        cx.spawn(async move |cx| {
            let outcome = opened.await;
            cx.update(|cx| match outcome {
                Ok(_) => cx.activate(true),
                Err(error) => {
                    log::error!("app.window_failed error={}", logger::value(&error));
                    eprintln!("zz: {error}");
                    cx.quit();
                }
            });
        })
        .detach();
    });
}

/// ウインドウを作る前の準備でそろえたもの（[`Startup::prepare`]）
struct Startup {
    host: Arc<dyn host::Host>,
    config: zz_core::config::AppConfig,
    /// 起動のときに知らせること（設定やセッションを読めなかったなど）
    problems: Vec<zz_core::i18n::Message>,
    launch: Launch,
    /// 前の起動から残っているもの（セッション・最近使ったファイルとコマンド）
    remembered: Remembered,
    /// ウインドウを作ったら、初期設定（言語・キー・テーマ）を自動で始めるか（初期設定をまだ済ませていないときだけ）
    offer_setup: bool,
}

/// 初めての起動（状態ファイルに、初期設定を済ませた印がない）を、どう扱うか
enum FirstRun {
    /// 印がなければ初めての起動として扱い、OS の言語を読む（ふつうの起動）
    Detect,
    /// 印がなければ初めての起動として扱い、OS の言語はこの値とする（場面が頼んだとき。流した機械の
    /// 言語で絵が変わらないように）
    #[cfg(feature = "scene-player")]
    Pretend(String),
    /// 初めての起動として扱わない（場面の既定。設定を書いていない場面に、初期設定を出さない）
    #[cfg(feature = "scene-player")]
    Never,
}

impl FirstRun {
    /// 印のない起動を、初めての起動として扱うか
    const fn applies(&self) -> bool {
        match self {
            Self::Detect => true,
            #[cfg(feature = "scene-player")]
            Self::Pretend(_) => true,
            #[cfg(feature = "scene-player")]
            Self::Never => false,
        }
    }

    /// OS の言語（分からなければ `None`）
    fn os_locale(self, host: &dyn host::Host) -> Option<String> {
        match self {
            Self::Detect => host.os_locale(),
            #[cfg(feature = "scene-player")]
            Self::Pretend(locale) => Some(locale),
            #[cfg(feature = "scene-player")]
            Self::Never => None,
        }
    }
}

impl Startup {
    /// キーを割り当て、設定・テーマ・言語の定義・セッションを読む（`gpui_kit::init` と文法の登録のあとに呼ぶ）。
    ///
    /// 設定は、設定ファイルの値に、状態ファイルの値（アプリの中で選んだ言語・キー・テーマ）を重ねたもの（設定ファイルに
    /// 書いてあるキーが勝つ）。初めての起動（状態ファイルに初期設定を済ませた印がない）なら、最初の値（OS の言語が
    /// 日本語なら表示を日本語に・キーは「ふつうのキー」に）を状態ファイルに書いてから重ねる。初期設定を選ばずに
    /// 閉じても、その値で始まる
    fn prepare(requests: &[Request], first_run: FirstRun, cx: &mut App) -> Self {
        shortcuts::bind(cx);
        let host: Arc<dyn host::Host> = Arc::new(host::Disk::new());
        // ここで読み書きするものは I/O ワーカーに頼み、ウインドウを出す前なので、そのまま待つ（止まって困る画面が
        // まだない）。設定ファイルがなければ、ひな形を書いておく（書けなくても動く。あるファイルは書き換えない）
        let created = smol::block_on(host.make_config());
        let Settings {
            config,
            written,
            setup: mark,
            first_run,
            mut problems,
            unusable,
        } = load_settings(host.as_ref(), first_run);
        logger::set_level(config.log.level);
        // 細かさを設定に合わせてから書く
        host::log_loaded(problems.len(), unusable.as_ref());
        i18n::set_language(config.ui.language);
        shortcuts::apply_shortcuts(&config.keys.shortcuts, cx);
        if let Err(message) = created {
            problems.push(message);
        }
        problems.extend(smol::block_on(host.write_bundled_themes()));
        let definitions = smol::block_on(host.read_definitions());
        problems.extend(theme::register_read(definitions.themes, cx));
        // セッションを読む前に（保存した言語の名前を、利用者の定義からも引けるように）
        languages::install(definitions.languages);
        problems.extend(definitions.problems);
        theme::keep_sf_mono(read_sf_mono(host.as_ref()));
        // 持ち主になれたときだけ読む。差分ビューアは錠もつかまない。ほかの zz がセッションを使っていれば、読まずに
        // 知らせてセッションなしで開く（[`host::OpenedSession`]）
        let opened = smol::block_on(host.open_session(Launch::of(requests)));
        problems.extend(opened.problems);
        let launch = opened.launch;
        let remembered = Remembered::read(opened.session, &config, host.as_ref());
        Self {
            host,
            config,
            problems,
            launch,
            remembered,
            offer_setup: first_run && setup::offers(mark, &written, launch),
        }
    }
}

/// 起動のときの設定（[`load_settings`]）
struct Settings {
    /// 効く設定（設定ファイルの値に、状態ファイルの値を重ねたもの）
    config: zz_core::config::AppConfig,
    /// 設定ファイルに書いてあるキー（初期設定を出すか・どの段を尋ねるかに効く）
    written: SettingChoices,
    /// 初期設定を済ませた印
    setup: SetupMark,
    /// 初めての起動として扱ったか（印がなく、[`FirstRun`] が扱うと言った）
    first_run: bool,
    /// 設定ファイルの問題（知らせること）
    problems: Vec<zz_core::i18n::Message>,
    /// 設定ファイルを使えなかったわけ（ログに書く）
    unusable: Option<host::UnusableReason>,
}

/// 設定ファイルを読み、状態ファイルの値（アプリの中で選んだ言語・キー・テーマ）を、設定ファイルに書いていない
/// キーにだけ重ねる。構文の誤りなどで設定ファイルを読めなければ、デフォルト値に重ねて始めて知らせる。
///
/// 初めての起動は「状態ファイルに、初期設定を済ませた印がない」で見分ける（設定ファイルがあるかでは見ない。
/// 設定ファイルを先に置いた人にも、まだ書いていないキーを聞く）。初めての起動なら、重ねる前に最初の値を状態
/// ファイルに入れる（[`seed_state`]）
fn load_settings(host: &dyn host::Host, first_run: FirstRun) -> Settings {
    let loaded = smol::block_on(host.read_config());
    let unusable = loaded.unusable_reason();
    let (mut config, written, problems) = loaded.or_defaults();
    let mut state = smol::block_on(host.read_state());
    let first_run = (state.setup == SetupMark::NotDone && first_run.applies())
        .then(|| first_run.os_locale(host));
    if let Some(os_locale) = &first_run {
        state = seed_state(host, &state, os_locale.as_deref(), &written);
    }
    written.clone().or(&state.choices).apply_to(&mut config);
    Settings {
        config,
        written,
        setup: state.setup,
        first_run: first_run.is_some(),
        problems,
        unusable,
    }
}

/// 初めての起動で、状態ファイルに最初の値を入れる（言語とキー。まだ選んでおらず、設定ファイルにも書いていない
/// ものだけ）。変わったときだけ書く。OS の言語そのものはログに書かず、入れた値だけを書く。書けなくても、この起動は
/// 入れた値で始まる（返す状態ファイル）
fn seed_state(
    host: &dyn host::Host,
    state: &StateFile,
    os_locale: Option<&str>,
    written: &SettingChoices,
) -> StateFile {
    let seeded = state.clone().seeded(setup::seed(os_locale), written);
    if seeded == *state {
        return seeded;
    }
    match smol::block_on(host.write_state(seeded.clone())) {
        Answer::Done(Ok(())) => log::info!(
            "setup.seeded language={} keymap={}",
            seeded.choices.language.map_or("none", config_name),
            seeded.choices.keymap.map_or("none", config_name)
        ),
        Answer::Done(Err(_)) | Answer::Merged => log::warn!("setup.seed_failed reason=io"),
    }
    seeded
}

/// macOS に入っている SF Mono のファイルを読む（テーマを当てるときに登録する。ほかの OS では読まない。読めない
/// ものは除く）
fn read_sf_mono(host: &dyn host::Host) -> Vec<Vec<u8>> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    theme::SF_MONO_FILES
        .iter()
        .filter_map(|path| smol::block_on(host.read_file_head(Path::new(path), u64::MAX)))
        .collect()
}

/// 設定ファイルに書く名前（ログの値）
fn config_name<E: ConfigEnum + PartialEq>(value: E) -> &'static str {
    E::CHOICES
        .iter()
        .find(|(_, choice)| *choice == value)
        .map_or("unknown", |(name, _)| name)
}
