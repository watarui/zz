//! ステータスバーに一時的に出す知らせ。
//!
//! 知らせは重さ（[`Severity`]）を持ち、誤りは赤く、長めに出す。状態機械が返す知らせ（`…Notice`）は
//! [`Notice`] で文と重さに直す（どの知らせを誤りとして見せるかは、Core の知らせの `is_error` が決める）。
//! 出している知らせと、それを消すタイマーをどうするかは Core の [`StatusNotices`]（sans-IO）が決め、
//! ここはタイマー（GPUI の `Task`）を仕掛けて持つだけ。
//!
//! 知らせはどれも [`Shown`]（見せる文・重さ・ログに書く形）にしてから、口（[`DocumentView::show_notice`]）を通す。
//! 口は、出した知らせをログにも 1 行書く。文には利用者の文字（パス・検索語・ファイルの中身）が入るので、`debug`
//! （エラーは `warn`）の行には文のひな形（[`Logged`]）だけを書き、全文は `trace` の行にだけ書く:
//!
//! ```text
//! notice.shown kind=info template="Saved {}"
//! notice.shown kind=error shape="PatternNotFound(<8 bytes>)"
//! notice.shown kind=error template=unknown site=open_failed
//! notice.shown kind=error text="E486: Pattern not found: foo"      （trace）
//! ```

use std::borrow::Cow;
use std::fmt;

use gpui_kit::{Context, Task};
use zz_core::app::document::DocumentNotice;
use zz_core::app::find::FindNotice;
pub(super) use zz_core::app::status_notice::Severity;
use zz_core::app::status_notice::{StatusNotices, TimerPlan};
use zz_core::i18n::{Message, UiLanguage, translate};
use zz_core::sheet::edit::{Order, Sort};
use zz_core::sheet::sort_query::Sorted;

use super::DocumentView;

/// 状態機械が返す知らせ: 見せる文（今の言語）と重さと、ログに書く形
pub(crate) trait Notice {
    fn text(&self) -> String;
    fn severity(&self) -> Severity;
    /// ログの `debug`・`warn` の行に書く形（文のひな形か、伏せた `Debug` の形。利用者の文字を含まない）
    fn logged(&self) -> Logged;
}

impl Notice for FindNotice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }

    fn logged(&self) -> Logged {
        Logged::of(&self.message())
    }
}

impl Notice for DocumentNotice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }

    fn logged(&self) -> Logged {
        Logged::of(&self.message())
    }
}

/// Vim の知らせ（Vim と同じ英語の文面のまま出す。Vim にはない zz の知らせだけ訳す）
impl Notice for zz_core::vim::Notice {
    fn text(&self) -> String {
        self.message()
            .map_or_else(|| self.to_string(), |message| crate::i18n::render(&message))
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }

    /// Vim の文（`E486: Pattern not found: {}` など）は、ひな形と値に割らず、知らせの `Debug` の形で書く
    /// （利用者の文字の欄は `UserText` なので、伏せた形になる）。Vim にはない zz の知らせはひな形で書く
    fn logged(&self) -> Logged {
        self.message().map_or_else(
            || Logged::Shape(crate::logger::shape(self)),
            |message| Logged::of(&message),
        )
    }
}

impl Notice for zz_core::app::table::Notice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }

    fn logged(&self) -> Logged {
        Logged::of(&self.message())
    }
}

/// 並べ替えバーで並べ替えた知らせ
impl Notice for Sorted {
    fn text(&self) -> String {
        sorted_text(self, crate::i18n::language())
    }

    fn severity(&self) -> Severity {
        Severity::Info
    }

    fn logged(&self) -> Logged {
        Logged::Template(Cow::Borrowed(SORTED))
    }
}

/// 並べ替えた知らせのひな形（鍵をつないだ文を 1 つの値として差し込む）
const SORTED: &str = zz_core::text!("Sorted by {}");

/// 知らせの口（[`DocumentView::show_notice`]）に渡す知らせ: 見せる文（今の言語）・重さ・ログに書く形。
///
/// 文は作るときに今の言語で決める。ログに書く形は、文を作ったものから取る（ひな形・伏せた `Debug` の形・
/// 出来上がった文しか届かない所の名前）。文は利用者の文字を含むので、`Debug` は持たない（ログの行に `{:?}` で
/// 書けないように）
pub(crate) struct Shown {
    text: String,
    severity: Severity,
    logged: Logged,
}

impl Shown {
    /// 文から（重さは呼ぶ側が決める）
    fn new(message: &Message, severity: Severity) -> Self {
        Self {
            text: crate::i18n::render(message),
            severity,
            logged: Logged::of(message),
        }
    }

    /// したことの知らせ
    pub(crate) fn info(message: &Message) -> Self {
        Self::new(message, Severity::Info)
    }

    /// うまくいかなかったことの知らせ
    pub(crate) fn error(message: &Message) -> Self {
        Self::new(message, Severity::Error)
    }

    /// いくつかの文を ` / ` でつないだ 1 つの知らせ（ひな形も ` / ` でつなぐ）
    pub(crate) fn joined(messages: &[Message], severity: Severity) -> Self {
        let text: Vec<String> = messages.iter().map(crate::i18n::render).collect();
        let templates: Vec<&str> = messages.iter().map(Message::template).collect();
        Self {
            text: text.join(JOINER),
            severity,
            logged: Logged::Template(Cow::Owned(templates.join(JOINER))),
        }
    }

    /// 状態機械が返した知らせから
    pub(crate) fn of(notice: &impl Notice) -> Self {
        Self {
            text: notice.text(),
            severity: notice.severity(),
            logged: notice.logged(),
        }
    }

    /// 出来上がった文しか届かない所のエラーの知らせ（ひな形が分からないので、ログには `site` の名前だけを書く）。
    /// 文を作る深い所を [`Message`] で返すように直すまでの仮の口で、使う所はテストの表（`PENDING`）に載せる
    pub(crate) fn opaque(site: &'static str, text: String) -> Self {
        Self {
            text,
            severity: Severity::Error,
            logged: Logged::Opaque(site),
        }
    }

    /// 見せる文
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) const fn severity(&self) -> Severity {
        self.severity
    }

    /// ログの `debug`・`warn` の行に書く形
    pub(crate) const fn logged(&self) -> &Logged {
        &self.logged
    }

    /// ログの `kind=` の値
    pub(crate) const fn kind(&self) -> &'static str {
        match self.severity {
            Severity::Info => "info",
            Severity::Error => "error",
        }
    }
}

impl<N: Notice> From<&N> for Shown {
    fn from(notice: &N) -> Self {
        Self::of(notice)
    }
}

/// つないだ知らせの区切り
const JOINER: &str = " / ";

/// ログの `debug`・`warn` の行に書く、知らせの形（利用者の文字を含まない）。
///
/// 行には、頭に空白を付けた `key=value` の並びとして書く（[`fmt::Display`]。`notice.shown kind=info{}` の `{}`）:
/// ` template="Saved {}"`・` shape="PatternNotFound(<8 bytes>)"`・` template=unknown site=open_failed`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Logged {
    /// 文のひな形（英語の決まった文。つないだ知らせは ` / ` でつないだもの）
    Template(Cow<'static, str>),
    /// ひな形に割らない知らせ（Vim の文）の `Debug` の形。利用者の文字は伏せた形（`trace` のときだけ中身が出る）
    Shape(String),
    /// 出来上がった文しか届かない所（[`Shown::opaque`]）の名前
    Opaque(&'static str),
}

impl Logged {
    fn of(message: &Message) -> Self {
        Self::Template(Cow::Borrowed(message.template()))
    }
}

impl fmt::Display for Logged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Template(template) => write!(f, " template={}", crate::logger::value(template)),
            Self::Shape(shape) => write!(f, " shape={}", crate::logger::value(shape)),
            Self::Opaque(site) => write!(f, " template=unknown site={site}"),
        }
    }
}

/// 並べ替えた鍵の並びを、その言語の文にする: `Sorted by B, then D (Newest First)`。
/// 鍵の数だけ言葉をつなぐので、鍵ごとに訳してからつなぐ。並べ方の言葉はメニューと同じ（[`Sort::label`]）で、
/// 自動の昇順は、ふつうの並べ方なので書かない。言語を引数で受けるのは、どちらの言語の文もテストで確かめるため
fn sorted_text(sorted: &Sorted, language: UiLanguage) -> String {
    let keys: Vec<String> = sorted
        .keys()
        .iter()
        .map(|(name, sort)| {
            if *sort == Sort::from(Order::Ascending) {
                return name.clone();
            }
            let label = translate(language, sort.label());
            zz_core::message!("{} ({})", name, label).render(language)
        })
        .collect();
    let separator = translate(language, zz_core::text!(", then "));
    Message::with(SORTED, vec![keys.join(separator)]).render(language)
}

/// 出している知らせと、それを消すタイマー
#[derive(Default)]
pub(super) struct Notices {
    board: StatusNotices,
    /// 知らせを消すタイマー（捨てると止まる）
    timer: Option<Task<()>>,
}

impl Notices {
    fn show(&mut self, text: String, severity: Severity) {
        self.board.show(text, severity);
    }

    fn clear(&mut self) {
        self.board.clear();
    }

    pub(super) fn text(&self) -> Option<&str> {
        self.board.text()
    }

    pub(super) fn shows_error(&self) -> bool {
        self.board.shows_error()
    }

    /// 出ている知らせを、しばらくしたら消す
    fn schedule_clear(&mut self, cx: &mut Context<DocumentView>) {
        match self.board.plan_timer() {
            TimerPlan::Cancel => self.timer = None,
            TimerPlan::Keep => {}
            TimerPlan::Start { serial, after } => {
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(after).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.notices.board.expire(serial) {
                            cx.notify();
                        }
                    });
                });
                self.timer = Some(task);
            }
        }
    }
}

impl DocumentView {
    /// ステータスバーに知らせを出して描き直す（ウインドウからの知らせ。設定ファイルの問題など）
    pub fn post_notice(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.show_notice(shown);
        cx.notify();
    }

    /// 知らせを出す口（描き直しは呼んだ側が頼む）。状態機械が返した知らせ（`&notice`）もそのまま渡せる。
    ///
    /// 出した知らせをログにも書く: `debug`（エラーは `warn`）の行にはひな形だけ、`trace` の行には全文
    pub(super) fn show_notice(&mut self, shown: impl Into<Shown>) {
        let shown = shown.into();
        match shown.severity() {
            Severity::Info => log::debug!("notice.shown kind=info{}", shown.logged()),
            Severity::Error => log::warn!("notice.shown kind=error{}", shown.logged()),
        }
        log::trace!(
            "notice.shown kind={} text={}",
            shown.kind(),
            crate::logger::value(shown.text())
        );
        self.notices.show(shown.text, shown.severity);
    }

    /// 編集を止めた（読み取り専用のタブ・プレビューの間）と知らせる
    pub(super) fn show_edit_blocked(&mut self) {
        self.show_notice(&self.document.blocked_edit_notice());
    }

    /// 出している知らせの文（ほかのモジュールのテストで確かめる）
    #[cfg(test)]
    pub fn notice_text(&self) -> Option<&str> {
        self.notices.text()
    }

    /// 出ている知らせを消す（次の操作を始めたとき）
    pub(super) fn clear_notice(&mut self) {
        self.notices.clear();
    }

    /// 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）
    pub(super) fn schedule_notice_clear(&mut self, cx: &mut Context<Self>) {
        self.notices.schedule_clear(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_map_to_severity() {
        assert_eq!(FindNotice::NotFound.severity(), Severity::Error);
        assert_eq!(FindNotice::Replaced(2).severity(), Severity::Info);
        assert_eq!(DocumentNotice::EditBlocked.severity(), Severity::Error);
        assert_eq!(DocumentNotice::ReadOnly.severity(), Severity::Info);
        assert_eq!(DocumentNotice::Editable.severity(), Severity::Info);
        assert_eq!(DocumentNotice::TrackedReadOnly.severity(), Severity::Info);
        assert_eq!(DocumentNotice::SlowSoftWrap.severity(), Severity::Info);
        assert_eq!(DocumentNotice::Reloaded.severity(), Severity::Info);
        assert_eq!(
            zz_core::vim::Notice::LinesYanked(3).severity(),
            Severity::Info
        );
        assert_eq!(zz_core::vim::Notice::MarkNotSet.severity(), Severity::Error);
    }

    /// 並べ替えの知らせ: 鍵を大事な順につなぎ、並べ方はメニューと同じ言葉で添える（自動の昇順は添えない）
    #[test]
    fn sorted_notice_joins_the_keys_in_each_language() {
        use zz_core::sheet::sort_query::{SortQuery, describe};
        use zz_core::sheet::{Delimiter, Sheet};

        let text = "Name,Age,Date\nb,30,2026-01-02\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let sorted = |query: &str| {
            let keys = SortQuery::parse(query)
                .resolve(&sheet)
                .ready()
                .expect("keys");
            describe(&keys)
        };
        let all = sorted("B -C:date A:az");
        assert_eq!(
            sorted_text(&all, UiLanguage::En),
            "Sorted by B, then C (Newest First), then A (A to Z)"
        );
        assert_eq!(
            sorted_text(&all, UiLanguage::Ja),
            "並べ替え: B → C（新しい順） → A（A から Z）"
        );
        assert_eq!(
            sorted_text(&sorted("-B A:len"), UiLanguage::En),
            "Sorted by B (Descending), then A (Shortest First)"
        );
        assert_eq!(all.severity(), Severity::Info);
        assert_eq!(all.logged().to_string(), r#" template="Sorted by {}""#);
    }

    /// ログに書く形: 文はひな形だけ（つないだ知らせは ` / ` でつなぐ）、Vim の文は知らせの Debug の形、
    /// 出来上がった文しか届かない所は場所の名前だけ。差し込んだ値はどれにも入らない
    #[test]
    fn logged_forms_carry_templates_shapes_or_sites_but_no_values() {
        let saved = Shown::info(&zz_core::message!("Saved {}", "/home/someone/a.txt"));
        assert_eq!(saved.logged().to_string(), r#" template="Saved {}""#);
        assert_eq!(saved.kind(), "info");

        let joined = Shown::joined(
            &[
                zz_core::message!("Saved {}", "a.txt"),
                zz_core::message!("Cannot save: {}", "denied"),
            ],
            Severity::Error,
        );
        assert_eq!(
            joined.logged().to_string(),
            r#" template="Saved {} / Cannot save: {}""#
        );
        assert_eq!(joined.kind(), "error");

        // テストのビルドは利用者の文字を見せるので、Debug の形に検索語が出る（伏せた形は場面の never_log で見る）
        let not_found = Shown::of(&zz_core::vim::Notice::PatternNotFound("foo".into()));
        assert_eq!(
            not_found.logged(),
            &Logged::Shape(r#"PatternNotFound("foo")"#.to_string())
        );
        assert_eq!(not_found.severity(), Severity::Error);
        let no_comment = Shown::of(&zz_core::vim::Notice::NoLineComment);
        assert_eq!(
            no_comment.logged().to_string(),
            r#" template="This language has no line comment, so gc does nothing""#
        );

        let opaque = Shown::opaque("open_failed", "Cannot open /home/someone/a.txt".into());
        assert_eq!(
            opaque.logged().to_string(),
            " template=unknown site=open_failed"
        );
        assert_eq!(opaque.text(), "Cannot open /home/someone/a.txt");
        assert_eq!(opaque.severity(), Severity::Error);
    }

    /// 出来上がった文しか届かない知らせ（[`Shown::opaque`]）を使う所（ファイルと場所の名前）。
    ///
    /// 増やさない（新しい知らせは `Message` で渡す）。文を作る深い所を `Message` で返すように直して減らしたら、
    /// その行を消す（表が空になったら、表と `Shown::opaque` を消す）
    const PENDING: &[(&str, &str)] = &[
        ("src/workspace.rs", "deferred_failed"),
        ("src/workspace.rs", "deferred_failed"),
        ("src/workspace.rs", "ensure_config"),
        ("src/workspace.rs", "open_failed"),
        ("src/workspace.rs", "restore_problem"),
        ("src/workspace.rs", "startup_problems"),
        ("src/workspace/arguments.rs", "launch_failed"),
        ("src/workspace/compare.rs", "compare_head"),
        ("src/workspace/compare.rs", "compare_old"),
        ("src/workspace/compare.rs", "compare_saved"),
        ("src/workspace/compare.rs", "compare_tab"),
        ("src/workspace/config_watch.rs", "config_problems"),
        ("src/workspace/persist.rs", "session_write_failed"),
    ];

    /// `source` の製品のコードの中の `Shown::opaque("名前"` の名前（コメント・文字列・テストの項目の中は見ない）
    fn opaque_sites(source: &str) -> Vec<String> {
        use zz_core::layering::{code_only, without_test_items};

        const CALL: &str = "Shown::opaque(";
        // コメントと文字列を空白にしても、文字の数は変わらない（名前は元のソースの同じ位置から読む）
        let code: Vec<char> = without_test_items(&code_only(source)).chars().collect();
        let chars: Vec<char> = source.chars().collect();
        assert_eq!(code.len(), chars.len());
        let call: Vec<char> = CALL.chars().collect();
        let mut sites = Vec::new();
        for at in 0..code.len() {
            if !code[at..].starts_with(&call) {
                continue;
            }
            let rest: String = chars[at + call.len()..].iter().collect();
            let name = rest
                .trim_start()
                .strip_prefix('"')
                .and_then(|rest| rest.split_once('"'))
                .map(|(name, _)| name.to_string());
            assert!(
                name.is_some(),
                "{CALL} の最初の引数は、場所の名前の文字列で書く: {rest:.40}"
            );
            sites.extend(name);
        }
        sites
    }

    /// `Shown::opaque` を使う所は、表（[`PENDING`]）と同じ
    #[test]
    fn opaque_notices_are_only_the_pending_ones() {
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        crate::retired_names_tests::rust_files(&root.join("src"), &mut files);
        let mut found: Vec<(String, String)> = Vec::new();
        for file in &files {
            let relative = file
                .strip_prefix(root)
                .unwrap_or(file)
                .to_string_lossy()
                .replace('\\', "/");
            let is_test = relative.contains("/ui_tests/")
                || relative.ends_with("_tests.rs")
                || relative.ends_with("/tests.rs");
            if is_test {
                continue;
            }
            let source = std::fs::read_to_string(file).unwrap();
            for site in opaque_sites(&source) {
                found.push((relative.clone(), site));
            }
        }
        found.sort();
        let mut pending: Vec<(String, String)> = PENDING
            .iter()
            .map(|(file, site)| ((*file).to_string(), (*site).to_string()))
            .collect();
        pending.sort();
        assert_eq!(
            found, pending,
            "Shown::opaque は増やさない（知らせは Message で渡す）。深い所を直して減らしたら PENDING の行を消す"
        );
    }

    /// 読み方: コメント・文字列・テストの項目の中の呼び出しは数えない
    #[test]
    fn opaque_sites_skip_comments_strings_and_tests() {
        let source = r#"
// Shown::opaque("in_comment", text)
fn a() { show(Shown::opaque("real", text)); let s = "Shown::opaque(\"in_string\""; }
fn b() { show(Shown::opaque(
    "split_line",
    text,
)); }
#[cfg(test)]
mod tests { fn c() { Shown::opaque("in_test", text); } }
"#;
        assert_eq!(opaque_sites(source), ["real", "split_line"]);
    }
}
