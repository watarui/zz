//! zz の画面（Imperative Shell）。
//!
//! - [`workspace`] — ウインドウ（タイトルバーのタブ）
//! - [`document_view`] — タブ 1 つ分の画面（エディタ・Vim・ステータスバー）
//! - [`actions`] — ウインドウが受ける Action（タブの画面・メニュー・キーの割り当てからも送る）
//! - [`mod@file`] — ファイルの読み書き
//! - [`session`] — タブの並びと無題のタブの保存・復元
//! - [`config_file`] — 設定ファイルを読む
//! - [`registry`] — コマンドの表（ID・Action・既定のキー・パレットとメニューバーの項目。
//!   キーの割り当て・パレット・メニューバーはここから作る）
//! - [`shortcuts`] — キーの割り当て
//! - [`host`] — ウインドウが外界（ファイル・設定・データフォルダ）に頼むことの入口（テストでは差し替える）
//!
//! `cargo run -- <ファイル>...` で、前回のタブを戻したうえでファイルをタブで開く。
//! 引数の読み方（`--diff` `--help` `パス:行:列` など）は `zz_core::cli`。
//! zz が動いていれば、ウインドウを作らずにファイルをその zz に渡して終わる（[`handoff`]）。

mod actions;
mod assets;
mod config_file;
mod diff_toolbar;
mod diff_view;
mod document_view;
mod external_command;
mod file;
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
mod open_urls;
mod palette_entries;
mod palette_view;
mod paths;
mod recent_store;
mod recording;
mod recording_store;
mod registry;
#[cfg(test)]
mod retired_names_tests;
mod rope_text;
#[cfg(feature = "scene-player")]
mod scene_player;
mod session;
mod shortcuts;
mod tab_content;
#[cfg(test)]
mod test_support;
mod theme;
mod usage;
mod usage_store;
mod workspace;
mod zz_command;

use std::ffi::OsString;
use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, WindowBounds, WindowDecorations, WindowOptions, px, size};
use smol::channel::Receiver;

use zz_core::cli::handoff::Handoff;
use zz_core::cli::{self, Invocation, Launch, Request, Run};
use zz_core::i18n::UiLanguage;

use actions::Quit;
use handoff::listen::{Arrival, Claim, Listening};
use workspace::Workspace;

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
/// 読まない。文書に使うので、誰の手元でも同じキーにする）。言語は `language`、なければ設定ファイルの `ui.language`
/// （読めなければ既定）。設定ファイルのひな形は書かない
fn print_keys(language: Option<UiLanguage>) {
    let language = language.unwrap_or_else(|| config_file::load().or_defaults().0.ui.language);
    let defaults = zz_core::config::AppConfig::default();
    let markdown = zz_core::app::key_ledger::markdown(
        language,
        &shortcuts::app_command_keys(&defaults.keys.shortcuts),
        &registry::leader(&defaults),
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
/// （`--foreground` なら離さない）
fn start(
    Run {
        requests,
        wait,
        terminal,
    }: Run,
    arguments: &[OsString],
) -> ExitCode {
    let (sender, arrivals) = smol::channel::unbounded::<Arrival>();
    let handed = (Launch::of(&requests) == Launch::Normal)
        .then(paths::runtime_dir)
        .flatten()
        .zip(std::env::current_dir().ok())
        .and_then(|(dir, cwd)| Some((Handoff::of(&requests, wait, &cwd)?, dir)));
    let Some((handoff, dir)) = handed else {
        drop(sender);
        run(requests, Listening::Skipped, arrivals);
        return ExitCode::SUCCESS;
    };
    if let Ok(given) = handoff::deliver(&dir, &handoff) {
        return handoff::finish(given);
    }
    // 起こせなければ、離さずに自分がウインドウを出す
    if handoff::detaches(terminal) && handoff::detach(arguments).is_ok() {
        return handoff::finish(handoff::follow(&dir, &handoff));
    }
    let listening = Claim::take(&dir, move |arrival| {
        // 受けるウインドウがもうなければ捨てる（`wait` の渡し役には切れたと見える）
        let _ = sender.try_send(arrival);
    });
    // 同時に起動したほかの zz が持ち主になった: その zz が受け口を開くのを待って渡す
    if matches!(listening, Listening::Held)
        && let Ok(given) = handoff::deliver_within(&dir, &handoff, handoff::RACE_LIMIT)
    {
        return handoff::finish(given);
    }
    run(requests, listening, arrivals);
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
        highlight::register_grammars();
        // 画面のスレッドが長く止まったら、裏のスレッドからログに `perf.stall` の行を書く
        instrument::watchdog::start(cx);
        // 終了するときは Workspace が on_app_quit でセッションを書き出す。ウインドウがあれば、Quit は先に
        // Workspace に届く（差分ビューアとして呼ばれたウインドウは、失うものがあれば確かめる）
        cx.on_action(|_: &Quit, cx| cx.quit());
        // 終わるときに、処理時間の集計をログに残し、受け口のソケットを消す
        cx.on_app_quit(move |_| {
            instrument::log_report();
            instrument::write_report_json();
            if let Some(claim) = claim.take() {
                claim.release();
            }
            log::logger().flush();
            async {}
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
            session,
        } = Startup::prepare(&requests, cx);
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
                    Workspace::new(config, session, launch, &problems, host, window, cx);
                // 読めないファイルは知らせて飛ばす
                for failure in workspace.open_on_launch(&requests, receiver, window, cx) {
                    eprintln!("zz: {}", i18n::render(&failure));
                }
                Workspace::receive_handoffs(arrivals, window, cx);
                workspace
            })
        });
        if let Err(error) = opened {
            log::error!("app.window_failed error={}", logger::value(&error));
            eprintln!("zz: {error}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}

/// ウインドウを作る前の準備でそろえたもの（[`Startup::prepare`]）
struct Startup {
    host: Arc<dyn host::Host>,
    config: zz_core::config::AppConfig,
    /// 起動のときに知らせること（設定やセッションを読めなかったなど）
    problems: Vec<zz_core::i18n::Message>,
    launch: Launch,
    session: Option<session::Session>,
}

impl Startup {
    /// キーを割り当て、設定・テーマ・言語の定義・セッションを読む（`gpui_kit::init` と文法の登録のあとに呼ぶ）
    fn prepare(requests: &[Request], cx: &mut App) -> Self {
        shortcuts::bind(cx);
        let host: Arc<dyn host::Host> = Arc::new(host::Disk::new());
        // 初めて起動したときは、設定ファイルのひな形を書いておく（書けなくても動く）
        let created = host.ensure_config();
        // 構文の誤りなどで読めなければ、デフォルト値で始めて知らせる
        let loaded = host.load_config();
        let unusable = loaded.unusable_reason();
        let (config, mut problems) = loaded.or_defaults();
        logger::set_level(config.log.level);
        // 細かさを設定に合わせてから書く
        config_file::log_loaded(problems.len(), unusable.as_ref());
        i18n::set_language(config.ui.language);
        shortcuts::apply_shortcuts(&config.keys.shortcuts, cx);
        if let Err(message) = created {
            problems.push(message);
        }
        problems.extend(theme::install_bundled());
        problems.extend(theme::load(cx));
        // セッションを読む前に（保存した言語の名前を、利用者の定義からも引けるように）
        problems.extend(languages::load());
        // 読めなかったセッションは、別の名前で残したことを知らせて空で始める
        // 差分ビューアとして呼ばれたときは、セッションを読まない（[`Launch::DiffOnly`]）。ほかの zz がセッションを
        // 使っていれば、読まずに知らせる（[`Launch::SessionHeld`]。このウインドウのタブは残さない）
        let (launch, session) = match Launch::of(requests) {
            Launch::Normal => match session::claim() {
                session::Holder::This => (
                    Launch::Normal,
                    session::load().unwrap_or_else(|broken| {
                        problems.push(broken.message());
                        None
                    }),
                ),
                session::Holder::Another => {
                    problems.push(zz_core::i18n::Message::new(
                        "Another zz is using the session, so the tabs in this window will not be kept.",
                    ));
                    (Launch::SessionHeld, None)
                }
            },
            launch @ (Launch::DiffOnly | Launch::SessionHeld) => (launch, None),
        };
        Self {
            host,
            config,
            problems,
            launch,
            session,
        }
    }
}
