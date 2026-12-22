//! キーガイド: 続きのキーを待ったまま少し間が空いたら、次に打てるキーと短い説明を、本文の下の端の帯に並べる。
//! F1 と `<Leader>?`（[`ToggleKeyGuide`]）では、待ちがなくてもすぐに、今の本文（テキスト・表・プレビュー）の基本の
//! キーの一覧を同じ帯に出す。
//!
//! 何を並べるか・どれだけ間を空けるかは Core（`vim::guide` と、表・プレビューのもの）が決める。ここは、待ちが
//! 変わったらタイマーを掛け直し、切れたら帯を出すだけ。待ちを変える所が多い（キー・マウス・フォーカス・設定）ので、
//! 描くときに見比べる。
//!
//! 基本のキーの一覧は、もう一度 F1・`<Leader>?` か Esc で閉じる。ほかのキーを打つと、閉じてそのキーはそのまま効く。
//!
//! 帯は本文に重ねて描く（本文を動かさない）。カーソルの行を隠さないよう、カーソルが本文の下半分にあるときは上の端に
//! 出し、帯の高さは本文から 1 行を除いた半分までにする（収まらない所は帯の中でスクロールする）。

use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, KeystrokeEvent,
    ParentElement as _, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Task,
    TestSupportExt as _, Window, div, px, relative,
};
use zz_core::command::CommandId;
use zz_core::config::KeyStyle;
use zz_core::vim::guide::{self, KeyGuide};
use zz_core::vim::keymap::Lead;

use super::TextTab;
use super::preview::Body;
use crate::actions::ToggleKeyGuide;
use crate::theme::MonoFallbacks as _;

/// キーガイドの帯（テストで位置を読む）
pub(super) const BAND_ID: &str = "key-guide";

/// キーガイドの 1 項目（キーと説明）の幅。帯の幅に入るだけ横に並べ、入らなければ次の段へ送る
const ENTRY_WIDTH: f32 = 264.;
/// キーの欄の幅（これより長いキーの並びは、キーの分だけ広げる）
const KEYS_WIDTH: f32 = 52.;

/// キーを読んでいる本文
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    Text,
    Table,
    Preview,
}

/// 続きのキーの待ち（どの本文の、どの打ちかけか）。同じ前置きが続いても（`d` のあとの回数）、打ちかけのキーが
/// 変わるので、間を数え直す
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wait {
    reader: Reader,
    lead: Option<Lead>,
    keys: String,
}

/// 帯に出しているもの
#[derive(Default)]
enum Shown {
    #[default]
    Nothing,
    /// 続きのキーを待っていて、間が空くのを待っている（タイマーは捨てると止まる）
    Soon { wait: Wait, _timer: Task<()> },
    /// 続きのキー
    Next(Wait),
    /// 基本のキーの一覧
    Overview(Reader),
}

/// キーガイドの出し方の状態
#[derive(Default)]
pub(super) struct KeyGuideBand {
    shown: Shown,
    /// 帯の中のスクロール（出すものが変わるたびに頭へ戻す）
    scroll: ScrollHandle,
    reopening: Reopening,
}

/// 基本のキーの一覧を開くコマンドの受け方
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Reopening {
    #[default]
    Allowed,
    /// 一覧を `<Leader>` のキーで閉じて、そのあとのキーを待っている。そのキーが一覧を開くコマンドなら、閉じたままに
    /// する（`<Leader>?` でも閉じられるように）
    ClosedByLeader,
}

impl KeyGuideBand {
    fn show(&mut self, shown: Shown) {
        self.shown = shown;
        self.scroll = ScrollHandle::default();
    }
}

impl TextTab {
    /// ほかのどこよりも先に受け取ったキーを処理する。処理した（アプリに渡さない）なら true。基本のキーの一覧を
    /// 出していれば閉じ、Esc なら閉じるだけにする。一覧を開く / 閉じるキーと修飾キーだけの打鍵では閉じない（前の
    /// ものは、アプリのコマンドが閉じる）
    pub(super) fn take_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        if keystroke.is_modifier_key() || !self.on_body(window, cx) {
            return self.handle_key(event, window, cx);
        }
        let toggles = window
            .bindings_for_action(&ToggleKeyGuide)
            .iter()
            .any(|binding| {
                binding.match_keystrokes(std::slice::from_ref(keystroke)) == Some(false)
            });
        let closes = matches!(self.key_guide.shown, Shown::Overview(_)) && !toggles;
        if closes {
            self.close_overview("key", cx);
            if keystroke.key == "escape" && !keystroke.modifiers.modified() {
                return true;
            }
        }
        let handled = self.handle_key(event, window, cx);
        let waits_after_leader = self
            .guide_wait(window, cx)
            .is_some_and(|wait| wait.lead == Some(Lead::Leader));
        self.key_guide.reopening = if closes && waits_after_leader {
            Reopening::ClosedByLeader
        } else {
            Reopening::Allowed
        };
        handled
    }

    /// `<Leader>` のあとのキーで呼ぶ `command` を、呼ばずに捨てるか（[`Reopening::ClosedByLeader`]）
    pub(super) fn keeps_overview_closed(&self, command: CommandId) -> bool {
        command == CommandId::ToggleKeyGuide
            && self.key_guide.reopening == Reopening::ClosedByLeader
    }

    /// 基本のキーの一覧を開く / 閉じるコマンド（F1・`<Leader>?`・Help のメニュー）。キーを読んでいる本文がなければ
    /// （Vim を切っている・本文にフォーカスがない・セルを書いている）開かない
    pub(super) fn toggle_key_guide(
        &mut self,
        _: &ToggleKeyGuide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.key_guide.shown, Shown::Overview(_)) {
            self.close_overview("command", cx);
        } else if let Some(reader) = self.reader(window, cx) {
            log::debug!("key_guide.overview_opened reader={reader:?}");
            self.key_guide.show(Shown::Overview(reader));
            cx.notify();
        } else {
            log::debug!("key_guide.overview_unavailable");
        }
    }

    fn close_overview(&mut self, by: &str, cx: &mut Context<Self>) {
        log::debug!("key_guide.overview_closed by={by}");
        self.key_guide.show(Shown::Nothing);
        cx.notify();
    }

    /// 間を数え直す（タブに戻ってきたとき。描かれていない間に切れたタイマーで、戻ったとたんに帯を出さない）
    pub(super) fn restart_key_guide(&mut self) {
        self.key_guide = KeyGuideBand::default();
    }

    /// 今キーを読んでいる本文。プレビューのキーは、Vim を切っていても同じ
    fn reader(&self, window: &Window, cx: &App) -> Option<Reader> {
        if !self.on_body(window, cx) {
            return None;
        }
        let reader = match &self.body {
            Body::Preview(_) => return Some(Reader::Preview),
            Body::Table(table) if table.pane().read(cx).is_editing() => return None,
            Body::Table(_) => Reader::Table,
            Body::Text => Reader::Text,
        };
        (self.editor.key_style() == KeyStyle::Vim).then_some(reader)
    }

    /// キーガイドを出す相手になる待ち
    fn guide_wait(&self, window: &Window, cx: &App) -> Option<Wait> {
        let reader = self.reader(window, cx)?;
        self.next_keys(reader, cx)?;
        let (lead, keys) = match &self.body {
            Body::Text => {
                let vim = self.editor.vim()?;
                (vim.pending().lead(), vim.pending_keys())
            }
            Body::Table(table) => {
                let pane = table.pane().read(cx);
                (pane.lead(), pane.pending_keys())
            }
            Body::Preview(pane) => (pane.read(cx).keys().lead(), String::new()),
        };
        Some(Wait { reader, lead, keys })
    }

    /// 続きのキー（待っていなければ `None`）
    fn next_keys(&self, reader: Reader, cx: &App) -> Option<KeyGuide> {
        match (reader, &self.body) {
            (Reader::Text, _) => self.editor.key_guide(),
            (_, Body::Table(table)) => table.pane().read(cx).key_guide(),
            (_, Body::Preview(pane)) => pane
                .read(cx)
                .keys()
                .key_guide(&crate::registry::leader(&self.config)),
            (Reader::Table | Reader::Preview, Body::Text) => None,
        }
    }

    /// 待ちとフォーカスに合わせる: 待ちが変わったら、帯を消してタイマーを掛け直す。基本のキーの一覧は、キーを読む
    /// 本文が変わったら（フォーカスが移った・表やプレビューに替えた・Vim を切った）閉じる
    fn sync_key_guide(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Shown::Overview(reader) = self.key_guide.shown {
            if self.reader(window, cx) == Some(reader) {
                return;
            }
            log::debug!("key_guide.overview_closed by=reader_changed");
            self.key_guide.show(Shown::Nothing);
        }
        let wait = self.guide_wait(window, cx);
        let shown = match &self.key_guide.shown {
            Shown::Soon { wait, .. } | Shown::Next(wait) => Some(wait),
            Shown::Nothing | Shown::Overview(_) => None,
        };
        if shown == wait.as_ref() {
            return;
        }
        self.key_guide.show(match wait {
            None => Shown::Nothing,
            Some(wait) => {
                let delay = guide::delay(wait.lead);
                let timer = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Shown::Soon { wait, .. } = &this.key_guide.shown {
                            this.key_guide.shown = Shown::Next(wait.clone());
                            cx.notify();
                        }
                    });
                });
                Shown::Soon {
                    wait,
                    _timer: timer,
                }
            }
        });
    }

    /// 帯に出すキーガイド（出していなければ `None`）
    pub(super) fn shown_key_guide(&self, cx: &App) -> Option<KeyGuide> {
        match (&self.key_guide.shown, &self.body) {
            (Shown::Nothing | Shown::Soon { .. }, _) => None,
            (Shown::Next(wait), _) => self.next_keys(wait.reader, cx),
            (Shown::Overview(_), Body::Text) => Some(self.editor.key_overview()),
            (Shown::Overview(_), Body::Table(table)) => table.pane().read(cx).key_guide_overview(),
            (Shown::Overview(_), Body::Preview(_)) => {
                Some(zz_core::app::preview::key_guide_overview())
            }
        }
    }

    /// 本文の場所 `body` に、キーガイドの帯を重ねる（出していなければ、そのまま重ねる枠だけ）
    pub(super) fn with_key_guide(
        &mut self,
        body: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.sync_key_guide(window, cx);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
            .children(self.render_key_guide(window, cx))
    }

    fn render_key_guide(&self, window: &Window, cx: &App) -> Option<Div> {
        let guide = self.shown_key_guide(cx)?;
        let row = match &self.body {
            Body::Text => self.text_view.pane().read(cx).cursor_row(),
            Body::Table(table) => table.pane().read(cx).cursor_row(cx),
            // プレビューにはカーソルがない
            Body::Preview(_) => None,
        };
        // カーソルの行の真ん中が下半分にあれば、上の端に出す（帯は半分より 1 行の半分だけ低いので、どちらの端でも
        // カーソルの行にかからない）
        let on_top = row
            .as_ref()
            .is_some_and(|(row, height)| (row.start + row.end) / 2. > *height / 2.);
        let line = row.map_or_else(|| window.line_height(), |(row, _)| row.end - row.start);
        let theme = cx.theme();
        let contents = guide
            .contents
            .into_iter()
            .map(|content| entry(content.key.to_string(), content.text, cx));
        let more = (guide.more > 0).then(|| entry("…".into(), format!("{} more", guide.more), cx));
        let entries = guide.entries.into_iter().map(|one| listed(&one, cx));
        let sections = guide.sections.into_iter().flat_map(|section| {
            // 見出しは帯の幅いっぱいの 1 段にして、その段の項目を続けて並べる
            let title = div()
                .w_full()
                .pt_0p5()
                .text_color(theme.foreground)
                .font_weight(FontWeight::SEMIBOLD)
                .child(section.title);
            let entries = section.entries.into_iter().map(|one| listed(&one, cx));
            std::iter::once(title).chain(entries).collect::<Vec<_>>()
        });
        let band = div()
            .id(BAND_ID)
            .w_full()
            .max_h(relative(0.5))
            .overflow_y_scroll()
            .track_scroll(&self.key_guide.scroll)
            // 帯の上のマウス（ホイールも）は下の本文へ通さない
            .occlude()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_0p5()
            .text_xs()
            .text_color(theme.muted_foreground)
            .bg(theme.status_bar)
            .border_color(theme.border)
            .map(|band| {
                if on_top {
                    band.border_b_1()
                } else {
                    band.border_t_1()
                }
            })
            .children(contents)
            .children(more)
            .children(entries)
            .children(sections)
            .children(guide.note.map(|note| div().w_full().child(note)))
            .test_support();
        // 帯を端に寄せる枠。帯と反対の側を 1 行空ける。枠は何も受けないので、帯の外の本文はマウスで触れる
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .map(|frame| {
                    if on_top {
                        frame.justify_start().pb(line)
                    } else {
                        frame.justify_end().pt(line)
                    }
                })
                .child(band),
        )
    }
}

fn listed(one: &guide::GuideEntry, cx: &App) -> Div {
    entry(one.keys.to_string(), one.description.to_string(), cx)
}

/// 1 項目: キーと説明
fn entry(keys: String, description: String, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .w(px(ENTRY_WIDTH))
        .max_w_full()
        .gap_2()
        .child(
            div()
                .min_w(px(KEYS_WIDTH))
                .flex_none()
                .font_family(theme.mono_font_family.clone())
                .font_weight(crate::theme::mono_font_weight(cx))
                .mono_fallbacks(cx)
                .text_color(theme.foreground)
                .child(keys),
        )
        .child(div().min_w_0().truncate().child(description))
}
