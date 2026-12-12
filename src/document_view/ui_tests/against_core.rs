//! Shell と Core の差分テスト。
//!
//! 同じテキストに同じキーの並びを、本物のエディタコンポーネント（見えないウインドウの [`DocumentView`]）と、
//! Core の [`Harness`]（画面のないエディタを、テストの書き方で包んだもの）の両方に入れ、テキスト・カーソル・モード・
//! 置いたカーソル（`Q`）が同じかを確かめる。Vim の状態機械は共通なので、食い違えば Shell の解釈器（`vim_effects` など）が依頼を
//! そのとおりに当てていない（取りこぼし・当て方の違い）。
//!
//! 作るキーは、画面の大きさに関わらず、両方で同じになるはずのものだけ（`H` `M` `L`・画面送りは、画面の側が決めるので
//! 入れない。Insert で打つ文字に `j` `k` を入れない（`jk` で抜ける））。元に戻す・やり直すは、Harness も Shell と同じ
//! 履歴と段のまとまり（`EditHistory`・`UndoGroups`）で戻すので入れる（段・戻したテキスト・カーソルを比べる）。
//! `<Leader>` は使わない設定で流す（アプリのコマンドは Vim の外のこと。Space は割り当ての表のとおり右へ動く）。
//!
//! ```sh
//! ZZ_CORE_CASES=500 ZZ_CORE_SEED=7 cargo test -p zz against_core -- --nocapture
//! ```

use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use zz_core::vim::harness::Harness;
use zz_core::vim::{Event, ModeKind};

use super::{DocumentView, keys, mode, open, text_cursor};
use crate::test_support::summary;

/// 乱数（xorshift64*）。依存を増やさず、種で同じ例を作り直せる
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap_or(0)
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// テキストの行（コードらしいもの・字下げ・括弧・引用符・全角）
const LINES: &[&str] = &[
    "fn main() {",
    "    let x = (a, b);",
    "    foo(bar[1], \"baz\");",
    "}",
    "",
    "alpha beta gamma",
    "    indented line",
    "x = 1 + 2 // sum",
    "あいう えお かき",
    "\tif (a) { b }",
    "word, other; last.",
    "0x1f -3 42",
];

/// 1 つの操作（終わったら Normal モードに戻る）。`<…>` は 1 つのキー（`test_support::keys` と同じ書き方）
const COMMANDS: &[&str] = &[
    // 移動
    "h",
    "l",
    "j",
    "k",
    "w",
    "b",
    "e",
    "W",
    "B",
    "E",
    "ge",
    "0",
    "^",
    "$",
    "g_",
    "gg",
    "G",
    "2w",
    "3l",
    "f(",
    "t)",
    "F\"",
    ";",
    ",",
    "%",
    "{",
    "}",
    "(",
    ")",
    "2)",
    "+",
    "-",
    "|",
    "*",
    "#",
    "n",
    "N",
    "/a<enter>",
    "?b<enter>",
    // 編集
    "x",
    "X",
    "2x",
    "dd",
    "2dd",
    "D",
    "Cnew<esc>",
    "dw",
    "cwab<esc>",
    "ciwxy<esc>",
    "ci(z<esc>",
    "di\"",
    "da(",
    "daw",
    "dap",
    "das",
    "d2is",
    "cisab<esc>",
    "y)P",
    "yyp",
    "yyP",
    "yiwP",
    "yw$p",
    "p",
    "P",
    "J",
    "gJ",
    ">>",
    "<<",
    "~",
    "rZ",
    "r表",
    "iab<esc>",
    "aXY<esc>",
    "Afoo<esc>",
    "I# <esc>",
    "onew<esc>",
    "Oup<esc>",
    "sQ<esc>",
    "Sline<esc>",
    // 置換モード
    "Rxy<esc>",
    "2Rab<esc>",
    "Rx<bs><bs>y<esc>",
    "Ra<enter>b<esc>",
    "R<tab>z<esc>",
    "Rxyz<c-w><esc>",
    "Rab<c-u>c<esc>",
    "Rあ<enter><bs><esc>",
    "ccre<esc>",
    ".",
    "xp",
    "ddp",
    "gUiw",
    "g~w",
    "guu",
    "<c-x>",
    "3<c-x>",
    "ma",
    "`a",
    "d`a",
    "'a",
    // 元に戻す・やり直す（Insert・置換モードの段の切れ目も）
    "u",
    "u",
    "<c-r>",
    "2u",
    "uu<c-r>",
    "ab<c-w>cd<esc>",
    "ix<c-o>xy<esc>",
    // Visual
    "vlld",
    "vey",
    "veyP",
    "Vjd",
    "Vy",
    "Vjp",
    "v$y",
    "viwU",
    "vj>",
    "<c-v>jx",
    "<c-v>jlIab<esc>",
    "<c-v>j$Aq<esc>",
    "vipd",
    "vasasd",
    "v)y",
    // Ex
    ":s/a/b/g<enter>",
    ":s/[a-z]+/\\u&/g<enter>",
    ":%s/(a)(l)/\\U\\2\\E\\1/<enter>",
    ":2d<enter>",
    ":%s/ /_/g<enter>",
    ":1,2j<enter>",
    ":m0<enter>",
    ":t.<enter>",
    ":g/a/d<enter>",
    ":%sort<enter>",
    // 置いたカーソル（このあとの変更は、置いたカーソルのそれぞれでも繰り返す。Shell が知らせた編集に追従する）
    "Q",
    "jQ",
    "VjQ",
    "<c-l>",
    "gQ",
    "]C",
];

/// 1 つの例の始まり
struct Start {
    text: String,
    /// バイトオフセット
    cursor: usize,
    /// OS のクリップボード（ウインドウはテストの間ずっと同じクリップボードを使うので、例ごとに入れ直す）
    clipboard: &'static str,
}

/// クリップボードに入れておくもの（文字単位・行単位・複数行）
const CLIPBOARDS: &[&str] = &["clip", "line\n", "a\nb"];

/// テキスト（行を 1〜5 つ）と、カーソルの位置とクリップボード
fn start(rng: &mut Rng) -> Start {
    let count = 1 + rng.below(5);
    let lines: Vec<&str> = (0..count).map(|_| rng.pick(LINES)).collect();
    let text = lines.join("\n") + "\n";
    // Normal モードで置ける所（文字の上。改行の上は空の行だけ）
    let boundaries: Vec<usize> = text
        .char_indices()
        .filter(|&(at, ch)| ch != '\n' || at == 0 || text[..at].ends_with('\n'))
        .map(|(at, _)| at)
        .filter(|&at| at < text.len() - 1 || text.len() == 1)
        .collect();
    let cursor = boundaries[rng.below(boundaries.len())];
    let clipboard = rng.pick(CLIPBOARDS);
    Start {
        text,
        cursor,
        clipboard,
    }
}

/// 比べる様子（テキスト・カーソル・モード・置いたカーソル）
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    text: String,
    cursor: usize,
    mode: ModeKind,
    placed: Vec<usize>,
}

/// Core の側: Harness に打つ。Harness の書き方（`<Esc>` `<CR>` `<C-x>`）に直して送る
fn core(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    start: &Start,
    commands: &[&str],
) -> Outcome {
    let settings = view.read_with(cx, |view, _| {
        view.document
            .vim_settings(&view.config, crate::registry::leader(&view.config))
    });
    let mut marked = start.text.clone();
    marked.insert(start.cursor, '|');
    let mut harness = Harness::with_settings(&marked, settings);
    // タブを開いたときに Shell が OS のクリップボードを読むのと同じ
    harness.handle(Event::ClipboardRead(start.clipboard.into()));
    for command in commands {
        harness.keys(
            &command
                .replace("<esc>", "<Esc>")
                .replace("<enter>", "<CR>")
                .replace("<bs>", "<BS>")
                .replace("<tab>", "<Tab>")
                .replace("<c-", "<C-"),
        );
    }
    Outcome {
        text: harness.text().as_str().to_string(),
        cursor: harness.selection().start,
        mode: harness.mode(),
        placed: harness.vim().placed_cursors().to_vec(),
    }
}

/// Shell の側: 見えないウインドウのタブに打ち、終わったらそのウインドウを閉じる。最後の様子と、比べに使う Core の
/// 結果を返す
fn compare(
    cx: &mut TestAppContext,
    start: &Start,
    commands: &[&str],
) -> (Outcome, Outcome, String) {
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(start.clipboard.to_string())));
    let (view, cx) = open(cx, "a.txt", &start.text, |config| config.vim.leader = None);
    // カーソルを置く（Vim の外から動かしたのと同じ。Vim は選択の変化として受け取る）
    cx.update(|_, cx| view.update(cx, |view, cx| view.select(start.cursor..start.cursor, cx)));
    cx.run_until_parked();
    let expected = core(&view, cx, start, commands);
    for command in commands {
        keys(cx, command);
    }
    let shell = Outcome {
        text: view.read_with(cx, DocumentView::text).to_string(),
        cursor: text_cursor(&view, cx),
        mode: mode(&view, cx),
        placed: view.read_with(cx, |view, _| view.vim.machine.placed_cursors().to_vec()),
    };
    let summary = summary(&view, cx);
    // この件のウインドウを閉じる。閉じずにためると、次の件で配色を当てるたびに、たまったウインドウのどれにも
    // 知らせが届き、件数の 2 乗で遅くなる。`cx.quit()` は使わない（この `cx` 自身がその中で解放される）。
    // ウインドウを取り除いても `cx` はテストの終わりまで残り、`run_until_parked` はウインドウに触らない
    drop(view);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    (shell, expected, summary)
}

/// 食い違う最初の操作までに縮め、そこから前の操作を 1 つずつ外して、食い違いが残る最小の並びにする
fn shrink<'a>(cx: &mut TestAppContext, start: &Start, commands: &[&'a str]) -> Vec<&'a str> {
    let differs = |cx: &mut TestAppContext, commands: &[&str]| {
        let (shell, core, _) = compare(cx, start, commands);
        shell != core
    };
    let mut commands: Vec<&str> = commands.to_vec();
    if let Some(first) = (1..=commands.len()).find(|&end| differs(cx, &commands[..end])) {
        commands.truncate(first);
    }
    let mut at = 0;
    while at + 1 < commands.len() {
        let mut fewer = commands.clone();
        fewer.remove(at);
        if differs(cx, &fewer) {
            commands = fewer;
        } else {
            at += 1;
        }
    }
    commands
}

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[gpui_kit::test]
fn shell_applies_vim_effects_like_the_core(cx: &mut TestAppContext) {
    let cases = setting("ZZ_CORE_CASES", 40);
    let mut rng = Rng(setting("ZZ_CORE_SEED", 1).max(1));
    for case in 0..cases {
        let start = start(&mut rng);
        let length = 1 + rng.below(6);
        let commands: Vec<&str> = (0..length).map(|_| rng.pick(COMMANDS)).collect();
        let (shell, core, _) = compare(cx, &start, &commands);
        if shell != core {
            let commands = shrink(cx, &start, &commands);
            let (shell, core, summary) = compare(cx, &start, &commands);
            let mut marked = start.text.clone();
            marked.insert(start.cursor, '|');
            assert!(
                shell == core,
                "case {case}: Shell と Core が食い違う\n  text  {marked:?}\n  keys  {:?}\n  shell {shell:?}\n  core  {core:?}\n  {summary}",
                commands.concat()
            );
        }
    }
}
