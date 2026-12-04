//! Vim の `:` で開くパレット。
//!
//! コマンドパレットと同じ場所に開き（入力欄に `:` は入れない）、候補を次の順に並べる。
//! 1. 打った Ex コマンドをそのまま実行（何か打っていて、一覧の行とそのまま同じでないとき）
//! 2. Vim の `:` コマンドの一覧（[`ex_catalog`]。打ったコマンド名で絞り込む）
//! 3. ふつうのコマンド（コマンドパレットの項目。打った文字を含むもの）
//!
//! 開いている間、Vim はコマンドラインの状態のまま待つ（`'<,'>` の範囲を保つため）。
//! 決めたら Vim に渡して実行し、閉じたら Vim のコマンドラインも閉じる。

use gpui_kit::component::{ActiveTheme as _, command::CommandItem, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, IntoElement as _, ParentElement as _, Styled as _, Window, div,
};
use zz_core::vim::ex_catalog::{self, ExEntry};

use super::{CommandState, Palette, PaletteKind, Workspace};
use crate::document_view::DocumentView;
use crate::palette;

/// 開いている `:` のパレット
pub(super) struct Ex {
    /// `:` を押したタブ（実行・取り消しを渡す先）
    view: Entity<DocumentView>,
    entries: Vec<palette::Entry>,
}

impl Ex {
    /// Vim のコマンドラインを閉じる（実行せずにパレットを閉じたとき）
    pub(super) fn cancel(&self, window: &mut Window, cx: &mut Context<Workspace>) {
        self.view
            .update(cx, |view, cx| view.cancel_ex_palette(window, cx));
    }
}

/// 並べる候補
enum Item<'a> {
    /// 打ったものをそのまま実行
    Run(String),
    Catalog(&'static ExEntry),
    Entry(&'a palette::Entry),
}

/// 選んだ候補ですること
enum Chosen {
    /// Vim に渡して実行する
    Submit(String),
    /// 入力欄に入れて、続けて引数を打ってもらう
    Fill(&'static str),
    /// ふつうのコマンド（何番目の項目か）
    Entry(usize),
}

/// 入力欄の文字（先頭の `:` を除く）から候補を並べる
fn items<'a>(text: &str, entries: &'a [palette::Entry]) -> Vec<Item<'a>> {
    let mut items = Vec::new();
    let catalog = ex_catalog::matching(text);
    // 一覧にそのまま一致するものがあれば、打ったものを実行する行は要らない（一覧の行を選べばよい）
    let listed = catalog.iter().any(|entry| {
        entry.argument.is_none()
            && (entry.command == text.trim() || entry.aliases.contains(&text.trim()))
    });
    if !text.trim().is_empty() && !listed {
        items.push(Item::Run(text.trim().to_string()));
    }
    items.extend(catalog.into_iter().map(Item::Catalog));
    let needle = text.trim().to_lowercase();
    items.extend(
        entries
            .iter()
            .filter(|entry| {
                needle.is_empty()
                    || entry.english.to_lowercase().contains(&needle)
                    || entry
                        .search_terms()
                        .any(|term| term.to_lowercase().contains(&needle))
            })
            .map(Item::Entry),
    );
    items
}

/// 入力欄の文字（癖で `:` を打っても同じに扱う）
fn ex_text(state: &Entity<CommandState>, cx: &gpui_kit::App) -> String {
    let query = state.read(cx).query(cx);
    query.strip_prefix(':').unwrap_or(&query).to_string()
}

impl Workspace {
    /// `:` のパレットを開く。`text` は Vim が入れた最初の文字（Visual からなら `'<,'>`）
    pub(super) fn open_ex_palette(
        &mut self,
        view: Entity<DocumentView>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        }
        let entries = palette::entries(&self.other_documents(cx), self.recent.paths());
        self.open_palette(
            |_| false,
            |_, _, _| PaletteKind::Ex(Ex { view, entries }),
            window,
            cx,
        );
        if let Some(palette) = &self.palette {
            let query = text.to_string();
            palette
                .state
                .update(cx, |state, cx| state.set_query(query, window, cx));
        }
    }

    /// 選んだ候補を実行する
    pub(super) fn run_ex(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Palette {
            state,
            kind: PaletteKind::Ex(ex),
        }) = &self.palette
        else {
            return;
        };
        let text = ex_text(state, cx);
        let chosen = match items(&text, &ex.entries).get(row) {
            Some(Item::Run(text)) => Chosen::Submit(text.clone()),
            Some(Item::Catalog(entry)) => match entry.argument {
                Some(argument) => Chosen::Fill(argument),
                None => Chosen::Submit(entry.command.to_string()),
            },
            Some(Item::Entry(entry)) => {
                let index = ex
                    .entries
                    .iter()
                    .position(|known| std::ptr::eq(known, *entry))
                    .unwrap_or(usize::MAX);
                Chosen::Entry(index)
            }
            None => return,
        };
        match chosen {
            // 引数を打つもの: 名前を入力欄に入れて、パレットは開いたまま
            Chosen::Fill(argument) => {
                let state = state.clone();
                state.update(cx, |state, cx| {
                    state.set_query(argument.to_string(), window, cx);
                });
            }
            Chosen::Submit(text) => {
                // 取り出してから閉じる（閉じるときに Vim のコマンドラインを取り消さないように）
                let Some(Palette {
                    kind: PaletteKind::Ex(ex),
                    ..
                }) = self.palette.take()
                else {
                    return;
                };
                self.close_palette(window, cx);
                ex.view
                    .update(cx, |view, cx| view.submit_ex_palette(&text, window, cx));
            }
            Chosen::Entry(index) => {
                // ふつうのコマンド: Vim のコマンドラインは取り消して（閉じるときに取り消される）から実行する
                let Some(Palette {
                    kind: PaletteKind::Ex(ex),
                    ..
                }) = self.close_palette(window, cx)
                else {
                    return;
                };
                if let Some(entry) = ex.entries.into_iter().nth(index) {
                    self.run_entry(entry, window, cx);
                }
            }
        }
    }

    pub(super) fn ex_list(
        state: &Entity<CommandState>,
        ex: &Ex,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let text = ex_text(state, cx);
        let rows = items(&text, &ex.entries).into_iter().map(|item| {
            let (title, detail) = match item {
                Item::Run(text) => (format!(":{text}"), String::new()),
                Item::Catalog(entry) => {
                    (format!(":{}", entry.command), entry.description.to_string())
                }
                Item::Entry(entry) => (entry.english.clone(), entry.label.clone()),
            };
            CommandItem::new().label(title.clone()).child(move |_, _| {
                h_flex()
                    .w_full()
                    .gap_4()
                    .justify_between()
                    .child(div().flex_shrink_0().child(title.clone()))
                    .child(
                        v_flex().min_w_0().child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(detail.clone()),
                        ),
                    )
            })
        });
        // 打つたびに候補を作り直す（部品の絞り込みは使わない）
        let refresh = cx.entity().downgrade();
        Self::palette_command(state, cx)
            .items(rows)
            .filterable(false)
            .placeholder("Vim のコマンド（w  %s/前/後/g  ls）")
            .on_query(move |_, _, cx| {
                let _ = refresh.update(cx, |_, cx| cx.notify());
            })
            .into_any_element()
    }
}
