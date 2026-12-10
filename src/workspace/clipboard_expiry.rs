//! 機微なタブから写したクリップボードを、あとで消す（Core の [`ClipboardExpiry`] をつなぐ）。
//!
//! 見張る口は 2 種だけ:
//!
//! - zz が自分で書く所は、書いたことを知らせる（タブの画面は [`DocumentViewEvent::ClipboardWritten`]、差分のタブは
//!   それを中継し、パスを写すは `Workspace` の中で直に）。知らせの漏れは、このファイルのテストがソースを読んで見張る
//! - エディタコンポーネントや入力欄（検索バー・パレット・セルの入力欄）が書く所は、ウインドウの根で Copy と Cut の
//!   アクションを捕捉の段で見る（止めない。書くのはフォーカスのある所）。書くかどうかも分からない（選んでいなければ
//!   書かずに通す。読むだけのタブの Cut・プレビューの Cut も書かない）ので、書く前に読んだ印を一緒に渡し
//!   （[`Writing::Maybe`]）、少しあとに読んだ印が同じなら書かなかったとみなす
//!
//! どちらも、写した元のタブ（分からなければ選んでいるタブ）が機微なときだけ状態機械に渡す（読むのもそのときだけ）。
//! 中身は覚えない: 状態機械が頼んだ時に読み、その起動だけの鍵で求めたハッシュ（印）にして渡す。読んで比べてから
//! 消すまでは、1 つの関数（[`ClipboardWatch::step`]）の中で間を空けずに行う。
//!
//! ログに書く行（debug。わけは状態機械が返したもの。中身・長さ・印は書かない）:
//! `clipboard.expiry_set after_ms=60000`・
//! `clipboard.expiry_cleared reason=expired|quitting|quitting_out_of_reach elapsed_s=…`・
//! `clipboard.expiry_dropped reason=replaced|no_text|not_written elapsed_s=…`・
//! `clipboard.expiry_waiting reason=out_of_reach elapsed_s=…`・`clipboard.expiry_clear_failed elapsed_s=…`。
//! `elapsed_s` は、最後に機微なタブで写してからの秒（書かなかった Copy・Cut も数える。書かなかったと分かって前の
//! 期限へ戻っても、数え直さない）。
//!
//! [`DocumentViewEvent::ClipboardWritten`]: crate::document_view::DocumentViewEvent::ClipboardWritten

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher as _;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{Copy, Cut};
use gpui_kit::{App, Context, Div, InteractiveElement as _, Task};
use zz_core::app::clipboard_expiry::{
    ClearCause, ClipboardExpiry, ClipboardExpiryEffect, ClipboardExpiryEvent, ClipboardExpiryLog,
    ClipboardMark, ClipboardSeen, DropCause, EXPIRY, Writing,
};
use zz_core::app::tabs::TabId;
use zz_core::message;

use super::Workspace;
use crate::host::Host;

/// クリップボードの期限（ウインドウに 1 つ。タブを閉じても続く）
#[derive(Default)]
pub(super) struct ClipboardWatch {
    expiry: ClipboardExpiry,
    /// 頼まれたタイマー（頼み直すと、前のものは捨てる）
    timer: Option<Task<()>>,
    /// 最後に機微なタブで写した時刻（GPUI の時計。ログの経過の秒）
    written_at: Option<Instant>,
    /// 状態機械に渡す時刻の起点（GPUI の時計。初めて鳴った時）
    origin: Option<Instant>,
}

/// 状態機械に渡すこと。クリップボードを読んで渡すもの（鳴った・終了する）は、[`ClipboardWatch::step`] の中で読む
#[derive(Debug, Clone, Copy)]
enum Input {
    /// zz が書いた
    Written,
    /// エディタコンポーネントや入力欄が、書くかもしれない（書く前の中身を、ここで読む）
    MayWrite,
    Fired(u64),
    Activated,
    Quitting,
}

impl ClipboardWatch {
    /// 状態機械に渡し、クリップボードを消す・ログに書くまでを当てる。読んで渡すものは、ここで読んでから渡し、
    /// 消すならそのまま消す（読んで比べてから消すまでの間を空けない）。タイマーと知らせはウインドウの文脈が
    /// 要るので、当てずに返す
    fn step(&mut self, input: Input, host: &dyn Host, cx: &mut App) -> Vec<ClipboardExpiryEffect> {
        let event = match input {
            Input::Written => ClipboardExpiryEvent::Written(Writing::Sure),
            Input::MayWrite => ClipboardExpiryEvent::Written(Writing::Maybe {
                before: seen(host, cx).mark,
            }),
            Input::Fired(serial) => {
                let now = cx.background_executor().now();
                ClipboardExpiryEvent::TimerFired {
                    serial,
                    seen: seen(host, cx),
                    now: now.saturating_duration_since(*self.origin.get_or_insert(now)),
                }
            }
            Input::Activated => ClipboardExpiryEvent::Activated,
            Input::Quitting => ClipboardExpiryEvent::Quitting {
                seen: seen(host, cx),
            },
        };
        let mut later = Vec::new();
        for effect in self.expiry.handle(event) {
            match effect {
                ClipboardExpiryEffect::Clear => host.clear_clipboard(cx),
                ClipboardExpiryEffect::Log(what) => {
                    let now = cx.background_executor().now();
                    let elapsed = self
                        .written_at
                        .map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
                    log_expiry(what, elapsed);
                }
                ClipboardExpiryEffect::StartTimer { .. } | ClipboardExpiryEffect::NotifyCleared => {
                    later.push(effect);
                }
            }
        }
        later
    }
}

impl Workspace {
    /// zz がタブ `from`（`None` なら選んでいるタブ）から、クリップボードへ書いた。機微なタブ・機微な差分のタブ
    /// なら、期限を付ける（付け直す）
    pub(super) fn clipboard_written(&mut self, from: Option<TabId>, cx: &mut Context<Self>) {
        self.clipboard_copied(from, Input::Written, cx);
    }

    /// 写した元が機微なときだけ、状態機械に渡す（クリップボードを読むのも、そのときだけ）
    fn clipboard_copied(&mut self, from: Option<TabId>, input: Input, cx: &mut Context<Self>) {
        let tab = from.unwrap_or_else(|| self.tabs.selected());
        if self.is_sensitive_tab(tab, cx) {
            self.clipboard.written_at = Some(cx.background_executor().now());
            self.send_clipboard_expiry(input, cx);
        }
    }

    /// ウインドウが前に来た（期限を過ぎて待っていれば、少し待って読み直す）
    pub(super) fn clipboard_activated(&mut self, cx: &mut Context<Self>) {
        self.send_clipboard_expiry(Input::Activated, cx);
    }

    /// 終了する（ウインドウを閉じる・アプリを終える）。zz が写した中身なら、読んで比べてすぐ消す。期限を付けた
    /// ものがなければ読まない（Linux で読むのは、ほかのアプリとのやり取りになる）
    pub(super) fn clipboard_quitting(&mut self, cx: &mut App) {
        self.clipboard.timer = None;
        if self.clipboard.expiry.is_idle() {
            return;
        }
        // 終了の道では、タイマーも知らせも頼まれない（状態機械のテストが留める）。頼まれても当てる先はない
        self.clipboard.step(Input::Quitting, &*self.host, cx);
    }

    /// エディタコンポーネントや入力欄がクリップボードへ書くかもしれない Copy・Cut を、根で捕捉の段で見る（止めない。
    /// 捕捉の段は書く所より先に来るので、書く前の中身を読める）
    pub(super) fn clipboard_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.capture_action(cx.listener(|this, _: &Copy, _, cx| {
            this.clipboard_copied(None, Input::MayWrite, cx);
        }))
        .capture_action(cx.listener(|this, _: &Cut, _, cx| {
            this.clipboard_copied(None, Input::MayWrite, cx);
        }))
    }

    /// 状態機械に渡し、返ったタイマーと知らせを当てる（消す・ログは [`ClipboardWatch::step`] が当てる）
    fn send_clipboard_expiry(&mut self, input: Input, cx: &mut Context<Self>) {
        for effect in self.clipboard.step(input, &*self.host, cx) {
            match effect {
                ClipboardExpiryEffect::StartTimer { serial, after } => {
                    self.clipboard.timer = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(after).await;
                        let _ = this.update(cx, |this, cx| {
                            this.send_clipboard_expiry(Input::Fired(serial), cx);
                        });
                    }));
                }
                ClipboardExpiryEffect::NotifyCleared => {
                    self.show_info(&message!("Clipboard cleared"), cx);
                }
                ClipboardExpiryEffect::Clear | ClipboardExpiryEffect::Log(_) => {}
            }
        }
    }
}

/// クリップボードを読んで印にする（読んだテキストは、この関数の外へ出さない）
fn seen(host: &dyn Host, cx: &App) -> ClipboardSeen {
    ClipboardSeen {
        mark: host.read_clipboard(cx).as_deref().map(mark_of),
        reach: host.clipboard_reach(cx),
    }
}

/// テキストの印（その起動だけの鍵で求めたハッシュ）
fn mark_of(text: &str) -> ClipboardMark {
    static KEY: OnceLock<RandomState> = OnceLock::new();
    ClipboardMark::from_hash(KEY.get_or_init(RandomState::new).hash_one(text))
}

/// 状態機械が返したわけを、ログの行にする
fn log_expiry(what: ClipboardExpiryLog, elapsed: Duration) {
    let elapsed_s = elapsed.as_secs();
    match what {
        ClipboardExpiryLog::Set => {
            log::debug!("clipboard.expiry_set after_ms={}", EXPIRY.as_millis());
        }
        ClipboardExpiryLog::Cleared(cause) => {
            let reason = match cause {
                ClearCause::Expired => "expired",
                ClearCause::Quitting => "quitting",
                ClearCause::QuittingOutOfReach => "quitting_out_of_reach",
            };
            log::debug!("clipboard.expiry_cleared reason={reason} elapsed_s={elapsed_s}");
        }
        ClipboardExpiryLog::Dropped(cause) => {
            let reason = match cause {
                DropCause::Replaced => "replaced",
                DropCause::NoText => "no_text",
                DropCause::NotWritten => "not_written",
            };
            log::debug!("clipboard.expiry_dropped reason={reason} elapsed_s={elapsed_s}");
        }
        ClipboardExpiryLog::Waiting => {
            log::debug!("clipboard.expiry_waiting reason=out_of_reach elapsed_s={elapsed_s}");
        }
        ClipboardExpiryLog::ClearFailed => {
            log::debug!("clipboard.expiry_clear_failed elapsed_s={elapsed_s}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use zz_core::layering::code_only;

    use crate::retired_names_tests::rust_files;

    /// 書いたことの知らせ: タブの画面・差分のタブ・表の頼み（`ClipboardWritten`）か、`Workspace` の中で直に
    /// （`clipboard_written(`）
    const REPORTS: [&str; 2] = ["ClipboardWritten", "clipboard_written("];

    /// 書いた行のあと、知らせを探す行の数
    const WITHIN: usize = 3;

    /// 書いてよい所（知らせない）: 外界の口（空にする）と、テストの道具
    fn exempt(path: &Path) -> bool {
        path == Path::new("src/host.rs")
            || path.starts_with("src/host")
            || path.ends_with("test_support.rs")
            || path.components().any(|part| part.as_os_str() == "ui_tests")
            || path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with("_tests.rs"))
    }

    /// `src/` の、クリップボードへ書く所（`write_to_clipboard(`）: ファイル・行（1 から）・知らせているか
    fn writes() -> Vec<(PathBuf, usize, bool)> {
        let mut files = Vec::new();
        rust_files(Path::new("src"), &mut files);
        let mut found = Vec::new();
        for path in files.into_iter().filter(|path| !exempt(path)) {
            let code = code_only(&fs::read_to_string(&path).unwrap());
            let lines: Vec<&str> = code.lines().collect();
            for (index, line) in lines.iter().enumerate() {
                if line.contains("write_to_clipboard(") {
                    let reported = lines[index + 1..]
                        .iter()
                        .take(WITHIN)
                        .any(|next| REPORTS.iter().any(|report| next.contains(report)));
                    found.push((path.clone(), index + 1, reported));
                }
            }
        }
        found
    }

    /// ほかのクリップボードへ書く語（Linux の primary selection・macOS の検索用のペーストボード）。期限で消す
    /// 道がないので、0 のままであること
    const OTHER_BOARDS: [&str; 2] = ["write_to_primary", "write_to_find_pasteboard"];

    /// zz がクリップボードへ書く所は、どれも書いた直後に書いたことを知らせる（機微なタブから写したものの期限に
    /// 漏れを作らない）。新しく書く所を足したら、知らせも足す。
    ///
    /// 見ていないこと:
    /// - 知らせは「書いた行のあと {WITHIN} 行の内にある」ことだけを見る。同じ枝の中か、書いたときに必ず通るかは
    ///   見ない（書く前の `return` や、別の枝の知らせでも通る）
    /// - `src/host*` は除く（外界の口。空にするだけ）。そこに写す口を足しても落ちない
    /// - 上流のクレート（エディタコンポーネント・入力欄）の中で書く所は読まない。根で Copy・Cut のアクションを見る
    ///   ことに頼るので、上流が別のアクションや別の道（右クリックのメニュー・ドラッグ）で書くようになっても落ちない
    #[test]
    fn every_clipboard_write_is_reported() {
        let writes = writes();
        let unreported: Vec<_> = writes.iter().filter(|(_, _, reported)| !reported).collect();
        assert!(
            unreported.is_empty(),
            "クリップボードへ書いたあと {WITHIN} 行の内に {REPORTS:?} がない: {unreported:?}"
        );
        // 拾えていること（Vim のヤンク・表のコピー・プレビューのコピー・差分の一覧のコピー・パスを写す）
        assert_eq!(writes.len(), 5, "{writes:?}");
        let mut files = Vec::new();
        rust_files(Path::new("src"), &mut files);
        // こちらは `src/host*` も見る
        let others: Vec<_> = files
            .iter()
            .filter(|path| {
                let code = code_only(&fs::read_to_string(path).unwrap());
                OTHER_BOARDS.iter().any(|word| code.contains(word))
            })
            .collect();
        assert!(others.is_empty(), "{OTHER_BOARDS:?}: {others:?}");
    }
}
