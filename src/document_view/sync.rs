//! 設定と付帯情報（[`Document`]）を画面に反映する。
//!
//! 付帯情報の状態機械に起きたことを渡し、返った依頼（[`DocumentEffect`]）を当てる。
//! 言語・折り返し・行番号・不可視文字・表表示は、付帯情報と設定から決めてエディタコンポーネントに合わせる。
//! 大きいテキストに折り返しを入れるときだけは、先に知らせを描き、折り返しは次の次のフレームで入れる
//! （[`DocumentView::wrap_after_notice`]）。待つ間にタブが選ばれなくなったら、選ばれたときに知らせを出し直してから
//! 入れる。

use gpui_kit::{App, Context, Window};
use zz_core::app::change_marks::{ChangeMarksEvent, FileKind};
use zz_core::app::document::{
    Document, DocumentEffect, DocumentEvent, DocumentNotice, TextSize, TextWeight,
};
use zz_core::app::records::FieldMasking;
use zz_core::config::{AppConfig, TabWidth};
use zz_core::syntax::Language;
use zz_core::syntax::registry::first_line_head;
use zz_core::text::TextSource as _;

use super::editor::{TextChange, editor_language, indent_guides, plugs_in, tab_size};
use super::{DocumentView, DocumentViewEvent};
use crate::highlight::{self, ColumnColors, FieldTints};
use crate::rope_text::RopeText;

/// エディタコンポーネントに最後に入れた値（変わったときだけ入れ直すための覚え）
pub(super) struct Applied {
    /// 折り返すかどうか
    soft_wrap: bool,
    /// 知らせを描くのを待って、まだ入れていない折り返し（[`DocumentView::wrap_after_notice`]）
    soft_wrap_wait: SoftWrapWait,
    /// インデントの線を出すかどうか（言語で決める）
    indent_guides: bool,
    /// タブの幅（エディタコンポーネントは、同じ幅を入れても描き直す）
    tab_width: TabWidth,
    /// ハイライトに設定している言語（付帯情報の言語。定義を読み直したかを見る）
    language: Language,
    /// エディタコンポーネントに実際に渡した言語の名前（色を付けないタブはプレーンテキストの名前: `editor_language`）
    highlighter: String,
    /// 差し込んだハイライトの、列の色の決め手（配色・設定が変わったら差し込み直す）
    column_colors: ColumnColors,
    /// 差し込んだハイライトの、固定長のレコードの項目の色（配色が変わったら差し込み直す）
    field_tints: FieldTints,
    /// 項目の伏せ字（切り替えたら差し込み直す）
    field_masking: FieldMasking,
    /// 差し込んだハイライトが項目の色を塗るか（色付けを切っても、伏せるなら差し込む）
    tinted: bool,
    /// 読み直した中身（と JSON を置き直したもの）で全文を置き換えた直後に、エディタコンポーネントが新しい全文を
    /// 折り返していたか（古い順。置き換えたあとの見た目は折り返しを切る順によらないので、テストで置き換えの途中を
    /// 確かめる）
    #[cfg(test)]
    reloads: Vec<bool>,
    /// 読み直した中身で全文を置き換えた直後に、エディタコンポーネントに渡してあった言語の名前（古い順。[`Self::reloads`]
    /// と同じく、置き換えの途中を確かめる）
    #[cfg(test)]
    reload_highlighters: Vec<String>,
    /// 読み込み中のタブに読んだ中身を入れた直後に、エディタコンポーネントがその中身を折り返していたか（古い順。
    /// [`Self::reloads`] と同じく、入れる途中を確かめる）
    #[cfg(test)]
    populates: Vec<bool>,
}

/// まだ入れていない折り返しの待ち（[`DocumentView::wrap_after_notice`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoftWrapWait {
    /// 待っていない
    Idle,
    /// 知らせを出して、描くのを待っている（次の次のフレームの頭で入れる）
    Notified,
    /// 待つ間にタブが選ばれなくなった。選ばれたら、知らせを出し直してから入れる（選ばれていないタブで折り返すと、
    /// 知らせを見ないまま、戻ったタブで止まる）
    UntilSelected,
}

impl Applied {
    /// 伏せる項目の字を消すハイライタを、エディタコンポーネントに差し込むよう頼んであるか（zz が最後に頼んだもの。
    /// 上流が本当にそれで描いたかは、外から読めない）。頼んでいなければ、伏せている間は本文の全部を帯で覆う
    pub(super) fn fade_is_plugged(&self) -> bool {
        self.highlighter == highlight::RECORDS_LANGUAGE
            && self.field_masking == FieldMasking::Masked
    }

    /// `editor::new_state` がエディタコンポーネントを作るときに渡した値
    pub(super) fn new(
        config: &AppConfig,
        document: &Document,
        column_colors: ColumnColors,
        field_tints: FieldTints,
    ) -> Self {
        Self {
            soft_wrap: document.soft_wraps(config),
            soft_wrap_wait: SoftWrapWait::Idle,
            indent_guides: indent_guides(document.language()),
            tab_width: document.tab_width(config),
            language: document.language().clone(),
            highlighter: editor_language(document),
            column_colors,
            field_tints,
            field_masking: document.field_masking(),
            tinted: document.highlights(),
            #[cfg(test)]
            reloads: Vec::new(),
            #[cfg(test)]
            reload_highlighters: Vec::new(),
            #[cfg(test)]
            populates: Vec::new(),
        }
    }

    /// インデントの線を出しているか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn indent_guides(&self) -> bool {
        self.indent_guides
    }

    /// ハイライトに設定している言語（テストで確かめる）
    #[cfg(test)]
    pub(super) fn language(&self) -> &Language {
        &self.language
    }

    /// エディタコンポーネントに渡した言語の名前（テストで確かめる）
    #[cfg(test)]
    pub(super) fn highlighter(&self) -> &str {
        &self.highlighter
    }

    /// 差し込んだ列の色（テストで確かめる）
    #[cfg(test)]
    pub(super) fn column_colors(&self) -> &ColumnColors {
        &self.column_colors
    }

    /// 差し込んだ固定長のレコードの項目の色（テストで確かめる）
    #[cfg(test)]
    pub(super) fn field_tints(&self) -> FieldTints {
        self.field_tints
    }

    /// 差し込んだハイライトの、項目の伏せ字（テストで確かめる）
    #[cfg(test)]
    pub(super) fn field_masking(&self) -> FieldMasking {
        self.field_masking
    }

    /// 差し込んだハイライトが項目の色を塗るか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn tinted(&self) -> bool {
        self.tinted
    }

    /// 読み直した中身で置き換えた直後に、エディタコンポーネントが折り返していたか（古い順。テストで確かめる）
    #[cfg(test)]
    pub(super) fn reloads(&self) -> &[bool] {
        &self.reloads
    }

    /// 読み直した中身で置き換えた直後に、エディタコンポーネントに渡してあった言語の名前（古い順。テストで確かめる）
    #[cfg(test)]
    pub(super) fn reload_highlighters(&self) -> &[String] {
        &self.reload_highlighters
    }

    /// 読み直した中身（と JSON を置き直したもの）で置き換えた直後の、エディタコンポーネントの折り返し（折り返して
    /// いれば、段が行より多い）と、渡してあった言語の名前を覚える
    #[cfg(test)]
    pub(super) fn record_reload(&mut self, state: &gpui_kit::component::input::EditorState) {
        self.reloads.push(wraps(state));
        self.reload_highlighters
            .push(state.language_name().to_string());
    }

    /// 読み込み中のタブに読んだ中身を入れた直後に、エディタコンポーネントが折り返していたか（古い順。テストで
    /// 確かめる）
    #[cfg(test)]
    pub(super) fn populates(&self) -> &[bool] {
        &self.populates
    }

    /// 読み込み中のタブに読んだ中身を入れた直後の、エディタコンポーネントの折り返しを覚える
    #[cfg(test)]
    pub(super) fn record_populate(&mut self, state: &gpui_kit::component::input::EditorState) {
        self.populates.push(wraps(state));
    }
}

/// エディタコンポーネントが今の中身を折り返しているか（段が行より多い）
#[cfg(test)]
fn wraps(state: &gpui_kit::component::input::EditorState) -> bool {
    let map = state.display_map();
    map.wrap_row_count() > map.buffer_line_count()
}

#[cfg(test)]
thread_local! {
    /// このスレッドで、設定を読み直して言語を引き直すときに、今のテキストから写したバイト数の合計
    /// （とても長い 1 行を丸ごと写していないかを数える）
    static DETECTION_COPIED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// このスレッドで、エディタコンポーネントのハイライトを入れ直した回数（[`DocumentView::sync_language`] が
    /// 同じ言語・同じ色で作り直していないかを数える）
    static HIGHLIGHTER_REBUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// このスレッドで、設定を読み直して言語を引き直すときに、今のテキストから写したバイト数の合計
#[cfg(test)]
pub(super) fn detection_copied_bytes() -> usize {
    DETECTION_COPIED_BYTES.with(std::cell::Cell::get)
}

/// このスレッドで、エディタコンポーネントのハイライトを入れ直した回数
#[cfg(test)]
pub(super) fn highlighter_rebuilds() -> usize {
    HIGHLIGHTER_REBUILDS.with(std::cell::Cell::get)
}

impl DocumentView {
    /// ファイルの言語を、今の言語の一覧で、パスと今のテキストの 1 行目から引き直す（無題のタブは `None`）。
    /// パスだけで引き直すと、中身（1 行目）で機微な定義に当たるファイルが当たらないため（[`DocumentEvent::Redetected`]）。
    /// 当て方は開くときと同じで、解いたパスの表の解いたパス（リンクの先）でも当てる（読み直した定義に、リンクの先
    /// だけが当たることがあるため。ファイルシステムには触らない。開いたときに付いた守りは下がらない）。
    /// 写すのは、言語の判定が見る 1 行目の頭（[`first_line_head`]）だけ。設定を保存するたびに開いているタブごとに
    /// 呼ぶので、とても長い 1 行のファイルを丸ごと写さない
    pub(super) fn detected_now(&self, cx: &App) -> Option<Language> {
        let path = self.document.path()?;
        let text = RopeText(self.editor.read(cx).text());
        let head = text.slice(first_line_head(&text));
        #[cfg(test)]
        DETECTION_COPIED_BYTES.with(|copied| copied.set(copied.get() + head.len()));
        Some(crate::languages::detect(path, &head))
    }

    /// まだ解いていなかったこのタブのパスを解いた（解いたパスの表に入った。読まずに作ったタブ）: パスと今の 1 行目
    /// から言語を引き直して渡す（[`Self::detected_now`]。解いたパスで機微な定義に当たるなら、今の言語によらずその
    /// 言語にする。決めるのは Core）
    pub fn redetect_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(detected) = self.detected_now(cx) {
            self.send_document(DocumentEvent::Redetected(detected), window, cx);
            self.sync_language(cx);
        }
    }

    /// 設定ファイルが変わった: 折り返し・行番号・タブ幅・Vim の設定を合わせる
    /// （このタブだけ切り替えたもの・`:set ts` で決めたタブの幅は、付帯情報が設定ファイルの値より優先する）
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.machine.set_settings(
            self.document
                .vim_settings(&config, crate::registry::leader(&config)),
        );
        let keymap_switched = self.config.keymap != config.keymap;
        self.config = config;
        if keymap_switched {
            self.keymap_switched(window, cx);
        }
        self.sync_table_settings(cx);
        // 言語の定義ファイルを読み直していれば、同じ名前の新しい定義に差し替えて色を付け直す
        let languages = crate::languages::current();
        if let Some(language) = languages.by_name(self.document.language().name()) {
            self.send_document(DocumentEvent::DefinitionReloaded(language), window, cx);
        }
        // パスと今の 1 行目から言語を引き直して渡す: 機微な定義に当たるようになったなら、今の言語によらずその言語に
        // する（定義を読めない間に開いたタブも機微にする）。当たるかは、言語を選び直せるかにも使う。機微でない言語に
        // 当たるときは、手で選んだ言語を残す（Core が決める）
        if let Some(detected) = self.detected_now(cx) {
            self.send_document(DocumentEvent::Redetected(detected), window, cx);
        }
        // 列の色（`theme.csv_palette`）が変わったかもしれない
        self.sync_language(cx);
        self.sync_view_options(window, cx);
        // 種類ごとの ON / OFF や色が変わったかもしれない
        let view = cx.entity().downgrade();
        self.invisibles.mark(view, &self.config.invisibles, cx);
        // 画面の言語（`[ui] language`）が変わったかもしれない
        self.label_inputs(crate::i18n::t, window, cx);
        cx.notify();
    }

    /// キーの流儀を切り替えた。Vim なら Normal モードから始め、フォーカスとカーソルの形を合わせる
    fn keymap_switched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_vim_to_normal(window, cx);
        // Insert モードのまま Vim なしにしたなら、Insert モードの段の区切りを閉じる
        self.close_typing_step(cx);
        self.cursor.forget();
        self.sync_cursor(cx);
        if self.has_focus(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    /// 付帯情報の状態機械に起きたことを渡し、返った依頼を当てる。
    ///
    /// Event → Effect の行（`document.handled`）を書く。打つたび・動くたびに来るもの（テキストが変わった・カーソルが
    /// 動いた）と、読み込み中のタブに入れる本文の全部を持つもの（読み終えた）は trace だけ、ほかは debug。Event は渡すと無くなるので、形は渡す前に取る（書かない細かさなら作らない。
    /// 読んだ本文の全部を持つ `Loaded` も、形は上限で切れる）
    pub fn send_document(
        &mut self,
        event: DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 読み終えた（`Opened`）は、読んだ本文と、読んだもので作った付帯情報（パスを含む）を持つ。入れたことは、画面が
        // debug の行に数だけ書く
        let quiet = matches!(
            event,
            DocumentEvent::TextChanged(_)
                | DocumentEvent::CursorMoved(_)
                | DocumentEvent::Opened { .. }
        );
        let level = if quiet {
            log::Level::Trace
        } else {
            log::Level::Debug
        };
        let shown = crate::logger::shape_at(level, &event);
        // 保存した・読み直したら、変更箇所の印の比べる相手が変わったかもしれない（場所が変わる前に比べる）
        let base_changed = match &event {
            DocumentEvent::Saved { path, .. } if self.document.path() == Some(path.as_path()) => {
                Some(ChangeMarksEvent::SavedChanged)
            }
            DocumentEvent::Saved { .. } => Some(ChangeMarksEvent::Located(FileKind::File)),
            // 読み込み中のタブに中身を入れた: 保存済みのタブは、比べる相手をエディタのテキストの写しで作るので、仮の
            // 画面の空の中身で作った相手を作り直す
            DocumentEvent::Loaded { .. } | DocumentEvent::Opened { .. } => {
                Some(ChangeMarksEvent::SavedChanged)
            }
            _ => None,
        };
        let effects = self.document.handle(event, &self.config);
        match shown {
            Some(event) if quiet => log::trace!(
                "document.handled {event} -> {}",
                crate::logger::shape(&effects)
            ),
            Some(event) => log::debug!(
                "document.handled {event} -> {}",
                crate::logger::shape(&effects)
            ),
            None => {}
        }
        for effect in effects {
            match effect {
                DocumentEffect::TurnOffSoftWrap => self.turn_off_soft_wrap(window, cx),
                // ファイルを読み直した中身で全体を置き換える（読み取り専用でも通す。Insert モードで打っている途中
                // なら、打った分・あとで打つ分と別の段にする）。Vim は、カーソルが乗って行として覚えた終わりの空の
                // 行を忘れる（開いただけのファイルと同じ）
                DocumentEffect::Reload { text } => {
                    let change = TextChange::Reload { text: &text };
                    self.change_text_outside_vim(change, window, cx);
                    #[cfg(test)]
                    self.applied.record_reload(self.editor.read(cx));
                    self.vim.machine.text_reloaded();
                }
                // 読み込み中のタブに、読んだ中身を入れる（利用者の編集ではないので、元に戻す履歴は入れた中身から始める）
                DocumentEffect::Populate { text } => {
                    self.populate_text(text.into_inner(), window, cx);
                    #[cfg(test)]
                    self.applied.record_populate(self.editor.read(cx));
                }
                DocumentEffect::MoveCursor(offset) => self.select(offset..offset, cx),
                DocumentEffect::CenterCursorLine => {
                    self.scroll_cursor_to(zz_core::vim::ScreenPosition::Center, cx);
                }
                DocumentEffect::ReadAgain { disk, ticket } => {
                    self.read_again(disk, ticket, window, cx);
                }
                // 言語が変わった: エディタコンポーネントのハイライトを合わせる
                DocumentEffect::Highlight => self.sync_language(cx),
                DocumentEffect::Persist => cx.emit(DocumentViewEvent::PersistRequested),
                DocumentEffect::Notify(notice) => self.show_notice(&notice),
                DocumentEffect::WaitForGit { wait } => self.wait_for_git(wait, window, cx),
            }
        }
        if let Some(event) = base_changed {
            self.change_marks.send(event, &self.document, cx);
        }
        // `"%` のファイルの名前（名前を付けて保存したら変わる）
        self.vim.machine.set_settings(
            self.document
                .vim_settings(&self.config, crate::registry::leader(&self.config)),
        );
        self.sync_view_options(window, cx);
        cx.notify();
    }

    /// エディタコンポーネントのハイライトの言語を付帯情報に合わせる（名前を付けて保存したとき・
    /// 定義ファイルを読み直したときなど）。名前が同じでも、差し込む言語の定義が新しくなっていれば差し込み直す。
    /// 列の色の決め手（配色の明るい / 暗い・設定の `theme.csv_palette`）か、固定長のレコードの項目の色（配色）が
    /// 変わったときも、差し込む言語なら差し込み直す。
    ///
    /// Tree-sitter の文法の言語は、エディタコンポーネントに渡す名前（文法の名前）だけで色の付け方が決まる（文法と
    /// その問い合わせは起動のときに登録したまま変わらない）。名前が同じなら、定義を読み直しても（設定ファイルを
    /// 保存した・テーマを選んだ）エディタコンポーネントのハイライトを作り直さない。作り直すと、木ができるまで
    /// （256 KiB を超えるテキストは裏で作る。超えなくても描く前の 2 ms で作り終えなければ同じ）折りたたみの候補が
    /// 空になり、利用者が畳んだ所が消える（候補が戻っても畳んだ状態は戻らない）。全部のタブを解析し直す仕事も増える。
    ///
    /// CSV / TSV・ルール・固定長のレコードの言語にしたときはハイライトを差し込む。エディタコンポーネントの
    /// Tree-sitter のハイライトは外から作り直せないので、差し込んだあとで Tree-sitter の言語にしたときは色が付かない
    /// （開き直すと付く）。
    ///
    /// 色を付けないタブ（`:set nosyntax`・開いたときのテキストが大きい）は、言語にかかわらずプレーンテキストの名前を
    /// 渡す（`editor_language`）。色付けを選び直したら、名前が変わるので入れ直す
    pub(super) fn sync_language(&mut self, cx: &mut Context<Self>) {
        let language = self.document.language();
        let plugs_in = plugs_in(&self.document);
        let name = editor_language(&self.document);
        let colors = ColumnColors::current(&self.config, cx);
        let tints = FieldTints::current(cx);
        let masking = self.document.field_masking();
        let tinted = self.document.highlights();
        // 差し込まない言語では列の色・項目の色を使わないので、色が変わっても作り直さない（差し込むと Tree-sitter の
        // 色が消える）
        let same_colors = !plugs_in
            || (colors == self.applied.column_colors
                && tints == self.applied.field_tints
                && masking == self.applied.field_masking
                && tinted == self.applied.tinted);
        // エディタコンポーネントの言語の名前が変わるか（定義を読み直しただけ・列の色が変わっただけなら同じ名前）
        let renamed = name != self.applied.highlighter;
        // テキストを変えるたびに呼ぶので、何も変わっていなければここで戻る。差し込む言語のハイライトを作り直すと、
        // 行ごとの状態を忘れて、見えている行まで先頭の行から読み直す（900 KiB の CSV の終わりで、1 打鍵あたり
        // 約 3.3 ms が約 5.3 ms になった）
        if language.same_definition(&self.applied.language) && !renamed && same_colors {
            return;
        }
        self.applied.language = language.clone();
        self.applied.highlighter.clone_from(&name);
        if std::mem::replace(&mut self.applied.field_masking, masking) != masking {
            log::debug!("records.masking on={}", masking == FieldMasking::Masked);
        }
        // 言語・定義・伏せ字が変わると、伏せている所が変わる。不可視文字の枠を置き直す
        let view = cx.entity().downgrade();
        self.invisibles.masks_changed(
            self.document.masks_fields(),
            view,
            &self.config.invisibles,
            cx,
        );
        // リストを続けるか（Insert モードの Enter と Tab）は言語で決まる
        self.vim.machine.set_settings(
            self.document
                .vim_settings(&self.config, crate::registry::leader(&self.config)),
        );
        // 差し込まない言語（文法・plain text）で名前が同じなら、エディタコンポーネントの色の付け方は変わらない。
        // 差し込む言語（列の色・ルール・項目の色）は、色やルールが変わったかもしれないので作り直す
        // （折りたたみの候補を作らないので、畳んだ所はない）
        if !renamed && !plugs_in {
            return;
        }
        #[cfg(test)]
        HIGHLIGHTER_REBUILDS.with(|count| count.set(count.get() + 1));
        self.editor.update(cx, |state, cx| {
            if plugs_in {
                state.set_highlighter_factory(
                    highlight::factory(&colors, tints, masking, tinted, language),
                    cx,
                );
            }
            state.set_highlighter(name, cx);
            // 名前が変わったら、前の言語の折りたたみの候補を消す（畳んでいた所も開く）。エディタコンポーネントは、
            // 色付けのない言語（plain text）にすると候補を作り直さず、前の言語の候補（行番号の横の折りたたみの印）を
            // 残す。色付けのある言語なら、次の描画か裏で木ができたときに新しい言語の候補が入る
            if renamed {
                state.apply_highlighter_fold_candidates(Vec::new(), cx);
            }
        });
        if plugs_in {
            self.applied.column_colors = colors;
            self.applied.field_tints = tints;
            self.applied.tinted = tinted;
        }
    }

    /// 読み直しの置き換えの前に、折り返しを切る（[`DocumentEffect::TurnOffSoftWrap`]。エディタコンポーネントは、
    /// 折り返したまま置き換えると、新しい全文をその場で折り返す）。折り返すようになるときは、置き換えたあとで入れる
    /// （`sync_view_options`。先に入れると、今の全文を折り返す）。JSON の置き直しで重くなったときも、置き換えの前に呼ぶ
    pub(super) fn turn_off_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.applied.soft_wrap, false) {
            return;
        }
        self.editor
            .update(cx, |state, cx| state.set_soft_wrap(false, window, cx));
    }

    /// 大きいテキストに折り返しを入れる: 先に知らせを出し、折り返しは知らせを描いたあとで入れる
    /// （エディタコンポーネントは、入れたその場で全文を折り返し、その間は画面が止まる）。
    ///
    /// GPUI の次のフレームの仕事（`Window::on_next_frame`）は、そのフレームを描く前に動く（`on_request_frame` の
    /// 中で、描く前に呼ぶ）。1 回待つだけでは、知らせを描くフレームの頭で折り返して止まるので、2 回待つ（1 回目の
    /// フレームで知らせを描き、2 回目のフレームの頭で折り返す）。画面のスレッドの次の仕事（`defer_in`）は、今の仕事の
    /// 終わりに動き、描くより前なので使えない。
    ///
    /// 待っている間にまた呼ばれたら（カーソルを動かした・読み直したなど）、知らせだけ出し直し、仕事は増やさない。
    /// 入れるときに今の値を読み直すので、待っている間に折り返しを切った・読み直して普通の大きさになった（その場で
    /// 入れてある）なら入れない。タブを閉じて画面がなくなっていれば何もしない。待つ間にタブが選ばれなくなったら
    /// 入れずに、選ばれたときに知らせを出し直してから入れる（[`Self::wrap_when_left`]・[`Self::wrap_when_selected`]）
    fn wrap_after_notice(
        &mut self,
        notice: DocumentNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(&notice);
        cx.notify();
        if std::mem::replace(&mut self.applied.soft_wrap_wait, SoftWrapWait::Notified)
            == SoftWrapWait::Notified
        {
            return;
        }
        let view = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                // 画面がなければ（タブを閉じた）何もしない
                let _ = view.update(cx, |this, cx| this.wrap_now(window, cx));
            });
        });
    }

    /// 待っていた折り返しを、今も折り返すなら入れる（[`Self::wrap_after_notice`]）。待つ間にタブが選ばれなくなって
    /// いたら入れない（選ばれたときに入れる）
    fn wrap_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.applied.soft_wrap_wait != SoftWrapWait::Notified {
            return;
        }
        self.applied.soft_wrap_wait = SoftWrapWait::Idle;
        if self.applied.soft_wrap || !self.document.soft_wraps(&self.config) {
            return;
        }
        self.applied.soft_wrap = true;
        self.editor
            .update(cx, |state, cx| state.set_soft_wrap(true, window, cx));
        cx.notify();
    }

    /// タブを離れた: 折り返しを入れるのを待っていたら、選ばれるまで入れない
    pub(super) fn wrap_when_left(&mut self) {
        if self.applied.soft_wrap_wait == SoftWrapWait::Notified {
            self.applied.soft_wrap_wait = SoftWrapWait::UntilSelected;
        }
    }

    /// タブを選んだ: 離れている間に入れなかった折り返しがあれば、知らせを出し直してから入れる（その間に折り返しを
    /// 切っていたら入れない）
    pub(super) fn wrap_when_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.applied.soft_wrap_wait != SoftWrapWait::UntilSelected {
            return;
        }
        self.applied.soft_wrap_wait = SoftWrapWait::Idle;
        if !self.applied.soft_wrap && self.document.soft_wraps(&self.config) {
            self.wrap_after_notice(DocumentNotice::SlowSoftWrap, window, cx);
        }
    }

    /// タブの画面を作ったとき: テキストが重ければ、切ったものを知らせ（[`Document::opening_notice`]）、ログに書く
    pub(super) fn tell_weight(&mut self, cx: &Context<Self>) {
        self.log_weight(cx);
        if let Some(notice) = self.document.opening_notice(&self.config) {
            self.show_notice(&notice);
        }
    }

    /// 開いたとき・読み直したときのテキストが重ければ、重さと、折り返し・不可視文字・色付けをどうしたかをログに書く
    /// （読み直して重くなったときの知らせは、付帯情報が返して出してある）
    pub(super) fn log_weight(&self, cx: &Context<Self>) {
        let weight = self.document.weight();
        if weight == TextWeight::default() {
            return;
        }
        let bytes = self.editor.read(cx).text().len();
        let on = |shown: bool| if shown { "on" } else { "off" };
        log::info!(
            "document.heavy_text bytes={bytes} size={:?} lines={:?} soft_wrap={} invisibles={} highlighting={}",
            weight.size(),
            weight.lines(),
            on(self.document.soft_wraps(&self.config)),
            on(self.document.shows_invisibles()),
            on(self.document.highlights()),
        );
    }

    /// エディタコンポーネントに行番号を出させるか。差分の一覧では行番号を自分で描くので、エディタコンポーネントの
    /// 行番号は出さない
    pub(super) fn editor_shows_line_numbers(&self) -> bool {
        !self.is_diff_listing() && self.document.shows_line_numbers(&self.config)
    }

    /// 折り返し・行番号・インデントの線・不可視文字・タブの幅・読み取り専用を付帯情報に合わせる
    /// （エディタコンポーネントは、同じ値なら作り直さない。折り返し・インデントの線・タブの幅・スペースとタブの
    /// 記号は、こちらで変わったときに限る）
    pub(super) fn sync_view_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 読み取り専用（git の状態を待っている間も）は、Vim を通らずエディタに直接届く入力（Vim を使わないときや
        // Insert モードの文字・日本語入力・貼り付け）も止める。エディタコンポーネントが止めるのは利用者の編集だけで、Shell の編集
        // （`change_text`。Vim・表・置換・`:r`・読み直し）は通す。それを止めるのは `change_text`（読み直しは通す）。
        // エディタ本体（`render_editor`）も描くたびに同じ値を入れるが、次に描く前に届く入力にも効くよう、ここでも入れる
        let read_only = self.document.editor_read_only();
        let wrap = self.document.soft_wraps(&self.config);
        // 折り返しは、変わったときだけ入れる。エディタコンポーネントは、最初に配置する前に「折り返す」と入れられると、
        // 幅 0 で全文を折り返す（10 MB で 0.3 秒）。作ったときの値は `editor::new_state` が渡してあり、最初の配置で
        // 本当の幅で折り返す。大きいテキストに入れるときは、知らせを描いてから入れる
        // 先に知らせるかは、開いたときの重さでなく今のテキストの大きさで決める（無題のタブに貼ったときも）
        let size = TextSize::of_len(self.editor.read(cx).text().len());
        let wrap_changed =
            match self
                .document
                .soft_wrap_notice(self.applied.soft_wrap, &self.config, size)
            {
                Some(notice) => {
                    self.wrap_after_notice(notice, window, cx);
                    false
                }
                None => std::mem::replace(&mut self.applied.soft_wrap, wrap) != wrap,
            };
        // インデントの線は言語で決まる（言語のメニュー・名前を付けて保存・定義の読み直しで変わる）
        let guides = indent_guides(self.document.language());
        let guides_changed = std::mem::replace(&mut self.applied.indent_guides, guides) != guides;
        let line_numbers = self.editor_shows_line_numbers();
        let invisibles = self.document.shows_invisibles();
        // スペースとタブの記号はエディタコンポーネントに描かせない（行の全部の空白の場所を毎回求めるので、折り返さない
        // 長い行で固まる）。`InvisibleMarks` が見えている所だけに重ねて描く
        // タブの幅は、変わったときだけ入れる（エディタコンポーネントは同じ幅でも描き直す。付帯情報に起きたこと
        // ごとに、カーソルを動かしただけでもここへ来る）
        let tab = self.document.tab_width(&self.config);
        let tab_changed = std::mem::replace(&mut self.applied.tab_width, tab) != tab;
        self.editor.update(cx, |state, cx| {
            if tab_changed {
                state.set_tab_size(tab_size(tab), cx);
            }
            state.set_readonly(read_only, cx);
            if wrap_changed {
                state.set_soft_wrap(wrap, window, cx);
            }
            state.set_line_number(line_numbers, window, cx);
            if guides_changed {
                state.set_indent_guides(guides, window, cx);
            }
        });
        let view = cx.entity().downgrade();
        self.invisibles
            .set_shown(invisibles, view, &self.config.invisibles, cx);
        // 言語を変えて表示が移るとき: プレビューから表へは、プレビューをしまってから表を出す。表からプレビューへは、
        // 表をしまって（テキストに戻して）からプレビューを出す。表が本文の種類を替えなかったら、プレビューは 1 回目で
        // 合っているので、もう 1 度は合わせない（プレビューのままなら、列の色を作り直して比べるのを 2 回しない）
        let shown = std::mem::discriminant(&self.body);
        self.sync_preview(window, cx);
        let before_table = std::mem::discriminant(&self.body);
        self.sync_table(window, cx);
        if std::mem::discriminant(&self.body) != before_table {
            self.sync_preview(window, cx);
        }
        // 帯の場所は、本文の種類が決まってから合わせる（差分の一覧には帯を置かない）
        self.change_marks.place(
            self.config.editor.change_marks,
            &self.body,
            &self.document,
            cx,
        );
        // 案内バーと長さの印も、言語と本文の種類が決まってから。変更箇所の印が帯を取り直したら、長さの印を
        // 上に出し直す
        let change_strip = self.change_marks.has_strip();
        self.records
            .place(self.document.language(), &self.body, change_strip, cx);
        self.close_stale_field_edit(window, cx);
        // 開いたまま伏せ字を切り替えたら、入力欄も合わせる
        self.field_edit
            .sync_masking(super::records::masking_layout(&self.document), window, cx);
        // 表示を替えたら（どの入口からでも、ここを通る）、前の本文のキーガイドを残さない
        if std::mem::discriminant(&self.body) != shown {
            self.body_switched();
        }
    }
}
