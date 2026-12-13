//! 固定長のレコードの項目の入力欄（`<Leader>e`・パレットの `Edit Record Field`）。
//!
//! 開けるか・確定で何に置き換えるか・いつ閉じるかは `zz-core`（`app::field_edit`）、バーの右の文は
//! `document_view::field_edit` のテストで確かめている。ここでは画面とのつなぎ込み（バーが入力欄になる・Enter で
//! 本文の項目だけを置き換えて元に戻す 1 段になる・入らない値では閉じない・Esc とフォーカスが外れたら閉じる・本文や
//! 言語が変わったら閉じる・知らせとログ）を確かめる。言語の一覧（プロセスで 1 つ）は替えず、作り話の定義から作った
//! 言語を、そのタブにだけ渡す。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Bounds, Entity, EntityInputHandler as _, Pixels, TestAppContext, VisualTestContext,
};
use zz_core::app::document::DocumentEvent;
use zz_core::app::field_edit::FieldRoom;
use zz_core::encoding::TextEncoding;
use zz_core::syntax::{Language, LanguageDefinition, Languages};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::FocusPlace;
use super::super::field_edit::{INPUT_ID, NAME_ID, ROOM_ID};
use super::super::guide_bar::{GUIDE_BAR_ID, GUIDE_LEFT_ID};
use super::{message, mode, open, text, text_cursor, without_vim};
use crate::actions::{EditRecordField, OpenFind, ToggleReadOnly};
use crate::test_support::{act, capture_log, keys, press, primary, summary};

/// 作り話の固定長のレコードの定義（幅 12。種類は 1 つ。`Amount` は右寄せで `0` で埋める）
const DEFINITION: &str = r#"
name = "Sample Records"
extensions = ["smp"]

[records]
width = 12
encoding = "Shift_JIS"

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 2 },
  { name = "Amount", at = 6, len = 4, align = "right", pad = "0" },
  { name = "Name", at = 10, len = 3 },
]
"#;

/// 作り話の 4 行（3 行目の `Name` にはタブがあり、4 行目は短い）
const TEXT: &str = "02AA 0012abc\n02BB 0034def\n02CC 0056a\tc\n02D\n";

/// 1 行目の `Amount`（6 桁目）
const AMOUNT: &str = "6|";

/// 作り話の定義の言語（言語の一覧には入れない。呼ぶたびに別の定義になる）
fn records(definition: &str) -> Language {
    let mut languages = Languages::builtin();
    languages.add(LanguageDefinition::parse(definition).unwrap());
    languages.by_name("Sample Records").unwrap()
}

fn set_language(view: &Entity<DocumentView>, language: Language, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
}

/// プレーンテキストで開いたタブを、作り話のレコードの言語にする
fn open_records(
    cx: &mut TestAppContext,
    configure: impl FnOnce(&mut zz_core::config::AppConfig),
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, configure);
    set_language(&view, records(DEFINITION), cx);
    (view, cx)
}

/// ウインドウのタブの画面を作り話のレコードの言語にし、カーソルを 1 行目の `Amount` へ動かす（画面を持たない
/// 読み取り専用の入口の表が使う）
pub(super) fn on_sample_field(cx: &mut VisualTestContext) {
    let view = cx
        .update(|window, _| window.root::<DocumentView>())
        .flatten()
        .expect("the window shows a tab");
    set_language(&view, records(DEFINITION), cx);
    keys(cx, AMOUNT);
}

/// 入力欄を開いているか
fn is_open(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.field_edit.is_open())
}

/// 入力欄の値
fn value(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.field_edit.value(cx))
}

/// 入力欄の値が、開いている項目に入るか
fn room(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<FieldRoom> {
    view.read_with(cx, |view, cx| {
        let layout = view.document.language().records()?;
        view.field_edit
            .room(layout, &view.document.code_widths(), cx)
    })
}

/// 入力欄にフォーカスがあるか
fn input_focused(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).field_edit.has_focus(window, cx))
}

/// フォーカスの置き場所にフォーカスがあるか
fn holder_focused(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).focus.holder.is_focused(window))
}

/// 描いて、`id` の要素の場所（描いていなければ `None`）
fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Option<Bounds<Pixels>> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|element| element.bounds())
    })
}

/// 入力欄を開いている間のバーの左と右の文と、右を注意の色にするか
fn bar_text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, String, bool) {
    view.read_with(cx, |view, cx| {
        let layout = view.document.language().records();
        let shown = view
            .field_edit
            .bar_text(layout, &view.document.code_widths(), cx)
            .expect("the input is open");
        (shown.name, shown.room, shown.warns)
    })
}

/// `<Leader>e` で開き、値が `0012` の `12` になる（埋める字を除いた値）。打って Enter で、本文の項目だけが
/// `0125` になる（行の長さは同じ）。入力欄は閉じて空になり、フォーカスは置き場所へ、カーソルは項目の頭へ戻る。
/// `u` 1 回で元の値に戻る
#[gpui_kit::test]
fn leader_e_edits_the_field_keeping_the_columns(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    assert!(is_open(&view, cx), "{}", summary(&view, cx));
    assert_eq!(value(&view, cx), "12");
    assert!(input_focused(&view, cx));
    assert_eq!(room(&view, cx), Some(FieldRoom::Fits { rest: 2 }));
    keys(cx, "5<enter>");
    assert_eq!(
        text(&view, cx),
        TEXT.replacen("0012", "0125", 1),
        "{}",
        summary(&view, cx)
    );
    assert!(!is_open(&view, cx));
    assert_eq!(value(&view, cx), "", "閉じたら値を残さない");
    assert!(holder_focused(&view, cx));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text_cursor(&view, cx), 5, "項目の頭");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, "u");
    assert_eq!(text(&view, cx), TEXT);
}

/// 開いている間は、本文の下の案内バーが入力欄になる（左に項目、まん中に入力欄、右に残りの桁）。バーの高さと
/// 場所は変わらない。閉じると案内のバーに戻る
#[gpui_kit::test]
fn the_records_bar_becomes_the_input(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    let closed = bounds(cx, GUIDE_BAR_ID).expect("the guide bar");
    assert!(bounds(cx, GUIDE_LEFT_ID).is_some());
    keys(cx, "<space>e");
    assert_eq!(
        bounds(cx, GUIDE_BAR_ID),
        Some(closed),
        "バーは同じ場所と高さ"
    );
    assert_eq!(bounds(cx, GUIDE_LEFT_ID), None, "案内は入力欄に差し替わる");
    let input = bounds(cx, INPUT_ID).expect("the input");
    assert!(closed.contains(&input.center()), "{closed:?} {input:?}");
    for id in [NAME_ID, ROOM_ID] {
        let part = bounds(cx, id).expect("the parts of the bar");
        assert!(closed.contains(&part.center()), "{id}: {closed:?} {part:?}");
    }
    let name = "Detail › Amount · cols 6–9 (4)".to_string();
    assert_eq!(
        bar_text(&view, cx),
        (name.clone(), "2 left".to_string(), false)
    );
    keys(cx, "345");
    assert_eq!(bar_text(&view, cx), (name, "1 over".to_string(), true));
    keys(cx, "<esc>");
    assert!(!is_open(&view, cx));
    assert_eq!(bounds(cx, INPUT_ID), None);
    assert_eq!(bounds(cx, GUIDE_BAR_ID), Some(closed));
    assert!(bounds(cx, GUIDE_LEFT_ID).is_some());
}

/// 項目に入らない値（長すぎる・`Shift_JIS` で書けない字）は打てるが、Enter を押しても本文は変わらず、開いたまま。
/// 1 字消して入るようにすれば確定できる
#[gpui_kit::test]
fn a_value_that_does_not_fit_cannot_be_committed(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    keys(cx, "345<enter>");
    assert_eq!(room(&view, cx), Some(FieldRoom::TooLong { over: 1 }));
    assert_eq!(text(&view, cx), TEXT);
    assert!(is_open(&view, cx));
    assert!(input_focused(&view, cx));
    keys(cx, "<bs><bs><bs>€<enter>");
    assert_eq!(
        room(&view, cx),
        Some(FieldRoom::Unencodable {
            character: '€',
            encoding: TextEncoding::ShiftJis,
        })
    );
    assert_eq!(text(&view, cx), TEXT);
    assert!(is_open(&view, cx));
    keys(cx, "<bs>9<enter>");
    assert_eq!(text(&view, cx), TEXT.replacen("0012", "0129", 1));
    assert!(!is_open(&view, cx));
}

/// Esc でも `Ctrl-[` でも、何も変えずに閉じる。フォーカスは置き場所へ戻る
#[gpui_kit::test]
fn escape_and_ctrl_bracket_close_without_changes(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    for close in ["<esc>", "<c-[>"] {
        keys(cx, "<space>e");
        assert!(is_open(&view, cx));
        keys(cx, "99");
        keys(cx, close);
        assert!(!is_open(&view, cx), "{close}");
        assert_eq!(text(&view, cx), TEXT, "{close}");
        assert!(holder_focused(&view, cx), "{close}");
        assert_eq!(mode(&view, cx), ModeKind::Normal);
    }
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// 何も打たずに Enter なら、本文に触れずに閉じる（保存していない変更にならず、元に戻す段も増えない）
#[gpui_kit::test]
fn enter_without_changes_leaves_the_text_untouched(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, "jxk");
    keys(cx, AMOUNT);
    keys(cx, "<space>e<enter>");
    assert!(!is_open(&view, cx));
    keys(cx, "u");
    assert_eq!(text(&view, cx), TEXT, "u 1 回で x の前に戻る");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// 開いている間に本文が（入力欄の外から）変わったら、閉じて知らせる（覚えている行が古くなる）
#[gpui_kit::test]
fn a_change_of_the_text_closes_the_input(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    keys(cx, "7");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.rewrite_text(|text| text.replacen("02BB", "02XY", 1), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!is_open(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Field edit cancelled: the text changed".to_string(), false)
    );
    assert_eq!(text(&view, cx), TEXT.replacen("02BB", "02XY", 1));
    assert!(holder_focused(&view, cx));
}

/// 開いている間に言語をプレーンテキストにする・定義を読み直したら閉じる（項目の桁が変わりうる）。同じ定義のままなら
/// 閉じない
#[gpui_kit::test]
fn a_change_of_the_language_closes_the_input(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let language = records(DEFINITION);
    set_language(&view, language.clone(), cx);
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    set_language(&view, language, cx);
    assert!(is_open(&view, cx), "同じ定義なら開いたまま");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let reloaded = records(DEFINITION);
            view.send_document(DocumentEvent::DefinitionReloaded(reloaded), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!is_open(&view, cx), "読み直した定義では閉じる");
    keys(cx, "<space>e");
    assert!(is_open(&view, cx));
    set_language(&view, Languages::builtin().plain(), cx);
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), TEXT);
}

/// 本文を押してフォーカスが外れたら、何も変えずに閉じる（フォーカスは押した所のまま）
#[gpui_kit::test]
fn clicking_the_body_closes_the_input(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    keys(cx, "9");
    let body = view.read_with(cx, |view, cx| view.editor.read(cx).input_bounds());
    cx.simulate_click(body.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), TEXT);
    assert_eq!(value(&view, cx), "");
}

/// ウインドウがほかのアプリの後ろへ回っても閉じない。戻ると、打ちかけの値のままフォーカスが入力欄にあり、続けて
/// 打って確定できる
#[gpui_kit::test]
fn leaving_the_window_keeps_the_input_and_its_value(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e<bs>");
    cx.deactivate_window();
    assert!(is_open(&view, cx));
    assert_eq!(value(&view, cx), "1");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(is_open(&view, cx));
    assert!(input_focused(&view, cx));
    keys(cx, "5<enter>");
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), TEXT.replacen("0012", "0015", 1));
}

/// Insert モードで打っている途中に開いて確定すると、確定は打った分とも、あとで打つ分とも別の元に戻す段になる
/// （確定のあとは Insert モードのまま、カーソルは項目の頭）
#[gpui_kit::test]
fn committing_while_typing_is_its_own_undo_step(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    // 1 行目の `Name` の `a` を `Z` に打ち直す（行の長さはそのまま）
    keys(cx, "11|i<bs>Z");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    let typed = TEXT.replacen("abc", "Zbc", 1);
    assert_eq!(text(&view, cx), typed);
    act(cx, EditRecordField);
    assert!(is_open(&view, cx), "{}", summary(&view, cx));
    assert_eq!(value(&view, cx), "Zbc");
    keys(cx, "<bs><bs><bs>q<enter>");
    let committed = TEXT.replacen("abc", "q  ", 1);
    assert_eq!(text(&view, cx), committed, "{}", summary(&view, cx));
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    keys(cx, "y<esc>");
    assert_eq!(text(&view, cx), TEXT.replacen("abc", "yq  ", 1));
    keys(cx, "u");
    assert_eq!(text(&view, cx), committed, "u 1 回目は確定のあとに打った分");
    keys(cx, "u");
    assert_eq!(text(&view, cx), typed, "u 2 回目は確定");
    keys(cx, "u");
    assert_eq!(text(&view, cx), TEXT, "u 3 回目は確定の前に打った分");
}

/// 入力欄で日本語入力の確定前の文字があれば、タブは変換中と答える（Shift の 2 度押しなどを、変換中は受けない）
#[gpui_kit::test]
fn composing_in_the_input_counts_as_composing(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    let composing =
        |cx: &mut VisualTestContext| cx.update(|window, cx| view.read(cx).is_composing(window, cx));
    assert!(!composing(cx));
    let input = view.read_with(cx, |view, _| view.field_edit.input().clone());
    cx.update(|window, cx| {
        input.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "あ", None, window, cx);
        });
    });
    cx.run_until_parked();
    assert!(composing(cx));
    cx.update(|window, cx| {
        input.update(cx, |state, cx| {
            state.replace_text_in_range(None, "亜", window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!composing(cx));
    assert_eq!(value(&view, cx), "12亜");
}

/// 日本語入力の確定前の文字も、入力欄の値として桁を数える（バーの右の文に入る）。数字の項目（`Amount`。4 桁）に
/// `12` と変換途中の「あ」（`Shift_JIS` で 2 桁）があれば残り 0、もう 1 字の変換途中の「い」で 2 桁はみ出し、注意の色に
/// なる。確定する前から注意の色が出るのが今の動き
#[gpui_kit::test]
fn composing_text_counts_toward_the_room(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    let room = |cx: &mut VisualTestContext| {
        let (_, room, warns) = bar_text(&view, cx);
        (room, warns)
    };
    assert_eq!(room(cx), ("2 left".to_string(), false));
    let input = view.read_with(cx, |view, _| view.field_edit.input().clone());
    let compose = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            input.update(cx, |state, cx| {
                state.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
        cx.run_until_parked();
    };
    compose("あ", cx);
    assert!(cx.update(|window, cx| view.read(cx).is_composing(window, cx)));
    assert_eq!(room(cx), ("0 left".to_string(), false));
    compose("あい", cx);
    assert_eq!(room(cx), ("2 over".to_string(), true));
}

/// 開いている間に検索バーを開くと、入力欄は閉じ、フォーカスは検索バーに残る（閉じた入力欄が本文へ取り戻さない）
#[gpui_kit::test]
fn opening_the_find_bar_closes_the_input_and_leaves_the_focus_there(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    act(cx, OpenFind);
    assert!(!is_open(&view, cx));
    let place = cx.update(|window, cx| view.read(cx).focus_place(window, cx));
    assert_eq!(place, FocusPlace::FindInput, "{}", summary(&view, cx));
    assert_eq!(text(&view, cx), TEXT);
}

/// `x` のあとに項目を確定しても、`.` が繰り返すのは `x`（項目の確定は Vim の変更ではない）
#[gpui_kit::test]
fn dot_repeats_the_last_vim_change_not_the_field_edit(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, "jx");
    keys(cx, "k");
    keys(cx, AMOUNT);
    keys(cx, "<space>e5<enter>");
    keys(cx, "j0.");
    assert_eq!(
        text(&view, cx),
        "02AA 0125abc\nBB 0034def\n02CC 0056a\tc\n02D\n",
        "{}",
        summary(&view, cx)
    );
}

/// Visual モードで開いて確定すると、Normal モードに戻り、カーソルは項目の頭
#[gpui_kit::test]
fn committing_from_visual_mode_returns_to_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, "v5l");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    keys(cx, "<space>e");
    assert_eq!(value(&view, cx), "12");
    keys(cx, "3<enter>");
    assert_eq!(text(&view, cx), TEXT.replacen("0012", "0123", 1));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text_cursor(&view, cx), 5);
}

/// Vim を使わないとき: コマンド（パレット）から開いて確定し、元に戻すのキー 1 回で戻る。フォーカスはエディタへ
#[gpui_kit::test]
fn without_vim_the_command_opens_it_and_undo_restores(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, without_vim);
    cx.update(|_, cx| view.update(cx, |view, cx| view.restore_cursor(6, cx)));
    act(cx, EditRecordField);
    assert!(is_open(&view, cx));
    assert!(input_focused(&view, cx));
    keys(cx, "<bs><bs>77<enter>");
    assert_eq!(text(&view, cx), TEXT.replacen("0012", "0077", 1));
    let on_editor = cx.update(|window, cx| {
        use gpui_kit::Focusable as _;
        view.read(cx)
            .editor
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    });
    assert!(on_editor, "{}", summary(&view, cx));
    press(cx, &primary("z"));
    assert_eq!(text(&view, cx), TEXT);
}

/// 開けない所では開かずに、それぞれのわけを知らせ、決まった語でログに書く
#[gpui_kit::test]
fn places_that_cannot_be_edited_say_why(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    let cases = [
        ("5|", "No field here", "not_on_field"),
        (
            "3j3|",
            "Cannot edit the field: the line is too short",
            "line_too_short",
        ),
        (
            "2j10|",
            "Cannot edit the field here: it has a control character",
            "control_character",
        ),
    ];
    for (motion, notice, reason) in cases {
        keys(cx, "gg");
        keys(cx, motion);
        let lines = capture_log(|| keys(cx, "<space>e"));
        assert!(!is_open(&view, cx), "{motion}");
        assert_eq!(message(&view, cx), (notice.to_string(), false), "{motion}");
        let refused: Vec<String> = lines
            .into_iter()
            .filter(|line| line.text.starts_with("records.field_edit_refused"))
            .map(|line| line.text)
            .collect();
        assert_eq!(
            refused,
            [format!("records.field_edit_refused reason={reason}")],
            "{motion}"
        );
    }
    assert_eq!(text(&view, cx), TEXT);
}

/// レコードの言語でないタブでは、そう知らせる（読み取り専用でも、読み取り専用とは言わない）
#[gpui_kit::test]
fn a_tab_that_is_not_records_says_so(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    act(cx, ToggleReadOnly);
    keys(cx, "<space>e");
    assert!(!is_open(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Not a fixed-width records tab".to_string(), false)
    );
}

/// 読み取り専用のタブでは開かずに、読み取り専用だと知らせる
#[gpui_kit::test]
fn a_read_only_tab_does_not_open_it(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    act(cx, ToggleReadOnly);
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    assert!(!is_open(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
}

/// ログは決まった語だけ: 開いた・確定した・閉じたわけを書き、項目と種類の名前・値（前の値も打った値も）は書かない。
/// 機微な言語のタブでも同じで、題にも値は出ず、セッションには残さない
#[gpui_kit::test]
fn the_log_names_no_field_and_no_value(cx: &mut TestAppContext) {
    let sensitive = DEFINITION.replace(
        "extensions = [\"smp\"]",
        "extensions = [\"smp\"]\nsensitive = true",
    );
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    set_language(&view, records(&sensitive), cx);
    assert!(view.read_with(cx, |view, _| view.is_sensitive()));
    keys(cx, AMOUNT);
    let lines = capture_log(|| {
        keys(cx, "<space>e");
        keys(cx, "<bs><bs>43210<enter>");
        keys(cx, "<bs><bs><bs>8<enter>");
        keys(cx, "<space>e<esc>");
    });
    assert_eq!(text(&view, cx), TEXT.replacen("0012", "0438", 1));
    let field_lines: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("records.field_edit"))
        .collect();
    assert_eq!(
        field_lines,
        [
            "records.field_edit_opened",
            "records.field_edit_committed",
            "records.field_edit_closed reason=submitted",
            "records.field_edit_opened",
            "records.field_edit_closed reason=cancelled",
        ]
    );
    for line in &lines {
        for secret in ["Amount", "Detail", "0012", "432", "438"] {
            assert!(!line.text.contains(secret), "{secret}: {}", line.text);
        }
    }
    let title = view.read_with(cx, DocumentView::title);
    assert!(!title.contains("438"), "{title}");
    assert!(!view.read_with(cx, |view, _| view.keeps_in_session()));
    assert_eq!(value(&view, cx), "");
}

/// 開いている間に `<Leader>e`（パレット）をもう一度送っても、開き直さずに入力欄へフォーカスを戻す（打った値は残る）
#[gpui_kit::test]
fn opening_again_keeps_the_typed_value(cx: &mut TestAppContext) {
    let (view, cx) = open_records(cx, |_| {});
    keys(cx, AMOUNT);
    keys(cx, "<space>e");
    keys(cx, "3");
    act(cx, EditRecordField);
    assert!(is_open(&view, cx));
    assert_eq!(value(&view, cx), "123");
    assert!(input_focused(&view, cx));
}
