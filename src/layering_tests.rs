//! Shell のモジュールの層（依存の向き）を、ソースを読んで確かめる（Core の `layering_tests` と同じ考え方）。
//!
//! 層は下から順に [`LAYERS`] に並べる。どのモジュールも、自分より下の層のモジュールだけを
//! `crate::…` で使ってよい（同じ層のモジュールどうしも使わない）。これで依存に輪ができない。
//! `main.rs` は crate の根なので、どれを使ってもよい（ここでは見ない）。
//!
//! 見るのは製品のコードだけ。テストのコード（`#[cfg(test)]` を付けたモジュール・関数など）は、画面を組み立てるために
//! 上の層（キーの割り当てなど）を使うので見ない。ソースの読み方は Core と同じもの（`zz_core::layering`）。
//! モジュールのファイルは `mod name;` の宣言をたどって集める（テストのモジュールの宣言はたどらない）。
//!
//! モジュールの中（`document_view` の 40 ファイルあまりと `workspace`）の向きと、表（`table_pane`）とタブの画面の
//! 間は、層ではなく 5 つの決まりで見る（「モジュールの中の向き」の節）。`impl DocumentView` のメソッドを `self` 越しに呼び合うことは、ソースのパスに
//! 出ないので見えない。見るのは `super::` `crate::document_view::` などで型・関数・定数を名指しした所だけ。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use zz_core::layering::{
    CodePath, code_only, crate_references, declared_modules, paths, without_test_items,
};

/// モジュールの層（下から順）
const LAYERS: &[&[&str]] = &[
    // 土台（ほかのモジュールを使わない）: Action の定義・同梱の資産・ログインシェルの PATH・
    // 開くよう頼まれた URL・フォルダの場所・Rope を読む型・計装・
    // 最近実行した Ex コマンドを貯める所・右クリックメニューの項目の並べ方・差分の一覧の色
    &[
        "actions",
        "assets",
        "diff_colors",
        "instrument",
        "login_path",
        "menu_parts",
        "open_urls",
        "paths",
        "recent_ex_commands",
        "rope_text",
    ],
    // ログ（フォルダの場所だけを使う。外界の層もログに書くパスの形を使うので、その下に置く）
    &["logger"],
    // コマンドの表（Action と、タブの画面のキーの文脈の名前だけを使う。タブの画面からも読めるよう、その下に置く）
    &["registry"],
    // キーの振り分け（GPUI のキーを Core のキーに直し、Vim・アプリのどちらへ回すかを決める）・本文の右クリック
    // メニュー（文書の画面とテキストのタブが共に使う）。どちらもコマンドの表を使う。表示の切り替えの Action を
    // 付帯情報へのイベントにするもの（文書の画面とテキストのタブが共に使う。Action だけを使う）。検索・置換バー
    // （文書の画面とテキストのタブが共に使う。Action・ログ・計装・Rope の全文の写しを使う）
    &["body_menu", "find_bar", "key_route", "view_toggles"],
    // 外界の層（git・外部コマンド・端末の `zz` との受け渡し）・定義の読み込み（言語・テーマ）
    &["external_command", "git", "handoff", "languages", "theme"],
    // 色分け。確かめの問い（タブの画面とウインドウが問いを出す）。ステータスバーの部品（文書の画面とテキストの
    // タブが共に使う。モードの色・言語の一覧を使う）。ステータスバーの git の表示（文書の画面とテキストのタブが
    // 共に使う。Action とフォルダの場所を使う）
    &["git_menu", "highlight", "prompt", "status_parts"],
    // 本文の画面（Core の描くものの列を描く。色分けを使う）・Markdown のプレビュー（文書の画面とテキストのタブが
    // 共に使う。色分け・キーの振り分け・検索バーを使う）・CSV / TSV の表（タブの画面が本文の場所に出す。コマンドの表・
    // 右クリックメニューの項目・検索バーの一致の色・色分けを使う）
    &["preview_pane", "table_pane", "text_pane"],
    // 外界への入口（Host）。ファイルシステムに触る層（ファイル・セッション・設定ファイル・最近使ったもの・`zz`
    // コマンド）は、この下の非公開のモジュール
    &["host"],
    // `:` のパレットで決めたことを当てる順序（文書の画面とテキストのタブが共に使う。表と、最近実行した Ex コマンドを
    // 貯める所を使う）・ステータスバーに一時的に出す知らせ（文書の画面とテキストのタブが共に使う。OS の通知を外界への
    // 入口に頼む）
    &["ex_palette", "notices"],
    // タブ 1 つ分の画面（上流のエディタコンポーネントで描く文書と、本文の画面で描くテキストのタブと、テキストのタブを
    // 読み込んでいる間の読み込み中の表示。互いに使わない）
    &["document_view", "loading_view", "text_tab"],
    // タブの画面を使うもの: 差分のタブ（タブの画面を並べる）
    &["diff_view"],
    // タブの入れ物・コマンドの表から作るもの（キーの割り当て・パレットの項目・メニューバー）
    &["menu_bar", "palette_entries", "shortcuts", "tab_content"],
    // パレット（項目を受け取って並べる）
    &["palette_view"],
    // ウインドウ
    &["workspace"],
    // 画面を出さないウインドウで場面を流すもの（ウインドウを作る。`scene-player` の feature のときだけ）
    &["scene_player"],
];

fn layer_of(module: &str) -> Option<usize> {
    LAYERS.iter().position(|layer| layer.contains(&module))
}

/// テストのコードを除いたコード
fn production_code(file: &Path) -> String {
    without_test_items(&code_only(&fs::read_to_string(file).unwrap()))
}

/// 子のモジュールのファイルを置くフォルダ（`a.rs` なら `a/`、`a/mod.rs` なら `a/`）
fn children_dir(file: &Path) -> PathBuf {
    let parent = file.parent().unwrap_or(Path::new(""));
    match file.file_stem().and_then(|stem| stem.to_str()) {
        Some("mod" | "main") | None => parent.to_path_buf(),
        Some(stem) => parent.join(stem),
    }
}

/// モジュールの製品のファイル（`name.rs` と、そこから `mod` の宣言でたどれるもの。テストのモジュールは除く）
fn files_of(src: &Path, module: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![src.join(format!("{module}.rs"))];
    while let Some(file) = pending.pop() {
        let dir = children_dir(&file);
        for child in declared_modules(&production_code(&file)) {
            let flat = dir.join(format!("{child}.rs"));
            pending.push(if flat.is_file() {
                flat
            } else {
                dir.join(&child).join("mod.rs")
            });
        }
        files.push(file);
    }
    files.sort();
    files
}

/// `main.rs` で宣言した製品のモジュール（テストのモジュールは除く）
fn production_modules(src: &Path) -> Vec<String> {
    let mut modules = declared_modules(&production_code(&src.join("main.rs")));
    modules.sort();
    modules
}

#[test]
fn every_module_has_exactly_one_layer() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut layered: Vec<String> = LAYERS
        .iter()
        .flat_map(|layer| layer.iter().map(|&module| module.to_string()))
        .collect();
    layered.sort();
    assert_eq!(
        layered,
        production_modules(&src),
        "main.rs のモジュールを LAYERS のどこか 1 か所に置く（テストのモジュールは置かない）"
    );
}

#[test]
fn modules_use_only_lower_layers() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut violations = Vec::new();
    let mut checked = 0;
    let mut files = 0;
    for (own, layer) in LAYERS.iter().enumerate() {
        for &module in *layer {
            for file in files_of(&src, module) {
                files += 1;
                for (line, used) in crate_references(&production_code(&file)) {
                    checked += 1;
                    if used == module || layer_of(&used).is_some_and(|layer| layer < own) {
                        continue;
                    }
                    let file = file.strip_prefix(&src).unwrap_or(&file).display();
                    violations.push(format!("{file}:{line}: {module} → {used}"));
                }
            }
        }
    }
    assert!(
        files > 80,
        "モジュールのファイルをたどれていない（{files} 個）"
    );
    assert!(checked > 200, "参照を拾えていない（{checked} 件）");
    assert!(
        violations.is_empty(),
        "下の層のモジュールだけを使う（層は LAYERS）:\n{}",
        violations.join("\n")
    );
}

/// 外界の層のうち、外界への入口（`host`）を通してだけ使うもの。層の決まりだけでは、`host` より上の層からも使えてしまう
const BEHIND_HOST: &[&str] = &["git"];

#[test]
fn only_the_host_uses_modules_behind_it() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut violations = Vec::new();
    let mut seen = BTreeSet::new();
    for module in production_modules(&src) {
        for file in files_of(&src, &module) {
            for (line, used) in crate_references(&production_code(&file)) {
                if !BEHIND_HOST.contains(&used.as_str()) || module == used {
                    continue;
                }
                seen.insert(module.clone());
                if module != "host" {
                    let file = file.strip_prefix(&src).unwrap_or(&file).display();
                    violations.push(format!("{file}:{line}: {module} → {used}"));
                }
            }
        }
    }
    assert!(
        seen.contains("host"),
        "host が使っていることを拾えていない: {seen:?}"
    );
    assert!(
        violations.is_empty(),
        "{BEHIND_HOST:?} は host を通して使う:\n{}",
        violations.join("\n")
    );
}

/// 宣言をたどると、テストのモジュール（`ui_tests` など）のファイルは入らず、入れ子のモジュールは入る
#[test]
fn module_files_follow_declarations_but_not_tests() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files: Vec<String> = files_of(&src, "document_view")
        .iter()
        .map(|file| file.strip_prefix(&src).unwrap().display().to_string())
        .collect();
    assert!(files.contains(&"document_view/preview/find_bar.rs".to_string()));
    assert!(
        files.iter().all(|file| !file.contains("ui_tests")),
        "{files:?}"
    );
}

// MARK: モジュールの中の向き
//
// `main.rs` の直下のモジュールの中（`document_view` の `table.rs` など）どうしの向きと、表とタブの画面の間の決まり:
//
// 1. 輪がない: どのモジュールでも、子のモジュールどうしの参照に輪がない（子の中のファイルはまとめて 1 つに数え、
//    親のファイルは数えない。親は子の型を持ち、子は親の型（`DocumentView` など）に `impl` を書くので、親と子は
//    互いに使う）
// 2. 土台は使われるだけ: `BASES` は、同じモジュールの中で親のファイルのほかを使わない
// 3. 表の殻は 1 枚: 表が頼むこと（`Outcome`・`TablePaneEffect`）は表（`table_pane`）の外に見せず、当てる解釈器は
//    持ち主によらない 1 つだけ（見える範囲でコンパイラが守る）。`document_view` の中で、表の持ち主の約束
//    （`TABLE_CONTRACT`）を名指しするのは `table.rs` だけ
// 4. 表の中身は外を知らない: 表（`table_pane`）は、表を出すタブの画面（`TABLE_OWNERS`）を使わない（例外はない）
// 5. タブの画面に `impl` を書くファイルは増やさない: `document_view` の中で `DocumentView` に `impl` を書くのは、
//    `VIEW_IMPLS` のファイルだけ（新しい機能は自分の型を持つ）

/// 土台（ほかの子に使われるだけのもの）。`document_view` の `editor`（テキストを変える唯一の入口とエディタの用意）・
/// `notices`（知らせ）・`shared_text`（全文の写し）と、`workspace` の
/// `tab_slot`（タブの持ち方）
const BASES: &[(&str, &[&str])] = &[
    ("document_view", &["editor", "notices", "shared_text"]),
    ("workspace", &["tab_slot"]),
];

/// 表（`table_pane`）の持ち主の約束。`document_view` の中で名指しする（実装する）のは、タブの画面の側の受け口
/// （`table.rs`）だけ
const TABLE_CONTRACT: &[&str] = &["TableOwner"];

/// 表を出すタブの画面のモジュール。表はこれらを使わない（表の中身が持ち主によらないように）
const TABLE_OWNERS: &[&str] = &["document_view", "text_tab"];

/// `document_view` の中で、タブの画面（`DocumentView`）に `impl` を書いてよいファイル（`""` は親の `document_view.rs`、
/// 入れ子は `preview/find_bar` の形）。今書いているものを並べた。増やさない（足すなら、その行に理由を書く）
const VIEW_IMPLS: &[&str] = &[
    "",
    "command_line",
    "cursor",
    "diff_listing",
    "edit_history",
    "editor",
    "ex_effects",
    "external_change",
    "find_bar",
    "focus",
    "git_menu",
    "match_marks",
    "multi_cursor",
    "notices",
    "preview",
    "preview/find_bar",
    "saving",
    "scene_points",
    "selection",
    "selection_summary",
    "status_bar",
    "status_menus",
    "sync",
    "table",
    "vim_effects",
    "vim_input",
];

/// モジュールの中の 1 つ（`document_view` の中の `preview/find_bar.rs` なら `["preview", "find_bar"]`。親のファイルは `[]`）
type Inner = Vec<String>;

/// 1 つのモジュール（`main.rs` の直下）の中のファイルと、そこに書いたパス
struct Tree {
    module: &'static str,
    files: BTreeMap<Inner, (String, Vec<CodePath>)>,
}

/// モジュールの中の参照: `from` の `at`（ファイルと行）が、`to` の `item` を使う
struct Use {
    from: Inner,
    to: Inner,
    item: Option<String>,
    at: String,
}

impl Use {
    fn describe(&self) -> String {
        let name = |inner: &Inner| {
            if inner.is_empty() {
                "（親）".to_string()
            } else {
                inner.join("/")
            }
        };
        let item = self
            .item
            .as_deref()
            .map_or_default(|item| format!(" の {item}"));
        format!(
            "{}: {} → {}{item}",
            self.at,
            name(&self.from),
            name(&self.to)
        )
    }
}

/// `src` から見たファイル（`document_view/preview/find_bar.rs` など）の、モジュールの中の位置
fn inner_of(relative: &Path) -> Inner {
    let mut inner: Inner = relative
        .with_extension("")
        .iter()
        .skip(1)
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    if inner.last().is_some_and(|last| last == "mod") {
        inner.pop();
    }
    inner
}

impl Tree {
    fn read(src: &Path, module: &'static str) -> Self {
        let files = files_of(src, module)
            .into_iter()
            .map(|file| {
                let relative = file.strip_prefix(src).unwrap_or(&file);
                let read = paths(&production_code(&file));
                (inner_of(relative), (relative.display().to_string(), read))
            })
            .collect();
        Self { module, files }
    }

    fn has_child(&self, module: &[String], name: &str) -> bool {
        let mut child = module.to_vec();
        child.push(name.to_string());
        self.files.contains_key(&child)
    }

    /// `from` に書いたパスが指す、この中のモジュールと名前（外を指すなら `None`）。名前がモジュールの `use` で
    /// 子から持ち込んだもの（`pub use` で出し直したものも）なら、持ち込んだ元のモジュールにする（`follow`）
    fn resolve(
        &self,
        from: &[String],
        segments: &[String],
        follow: bool,
    ) -> Option<(Inner, Option<String>)> {
        let (mut module, rest) = match segments.first()?.as_str() {
            "crate" if segments.get(1).is_some_and(|name| name == self.module) => {
                (Vec::new(), segments.get(2..)?)
            }
            "super" => {
                let ups = segments.iter().take_while(|name| *name == "super").count();
                (
                    from.get(..from.len().checked_sub(ups)?)?.to_vec(),
                    &segments[ups..],
                )
            }
            "self" => (from.to_vec(), &segments[1..]),
            head if self.has_child(from, head) => (from.to_vec(), segments),
            _ => return None,
        };
        for name in rest {
            if self.has_child(&module, name) {
                module.push(name.clone());
                continue;
            }
            let imported = if follow {
                self.imported(&module, name)
            } else {
                None
            };
            return Some((imported.unwrap_or(module), Some(name.clone())));
        }
        Some((module, None))
    }

    /// `module` が子のモジュールから `use` で持ち込んだ名前なら、その子
    fn imported(&self, module: &[String], name: &str) -> Option<Inner> {
        let (_, paths) = self.files.get(module)?;
        paths
            .iter()
            .filter(|path| {
                path.alias
                    .as_ref()
                    .or(path.segments.last())
                    .is_some_and(|bound| bound == name)
            })
            .find_map(|path| match self.resolve(module, &path.segments, false)? {
                (to, Some(_)) if to.len() > module.len() => Some(to),
                _ => None,
            })
    }

    /// この中の参照（自分の中を指すものは除く）
    fn uses(&self) -> Vec<Use> {
        let mut uses = Vec::new();
        for (from, (file, paths)) in &self.files {
            for path in paths {
                let Some((to, item)) = self.resolve(from, &path.segments, true) else {
                    continue;
                };
                if to != *from {
                    uses.push(Use {
                        from: from.clone(),
                        to,
                        item,
                        at: format!("{file}:{}", path.line),
                    });
                }
            }
        }
        uses
    }
}

/// `parent` の子どうしの輪（輪になる子の名前の組。子の中のファイルは子にまとめ、`parent` のファイルは数えない）
fn cycles_under(parent: &[String], uses: &[Use]) -> Vec<BTreeSet<String>> {
    let child_of = |inner: &Inner| {
        (inner.len() > parent.len() && inner.starts_with(parent))
            .then(|| inner[parent.len()].clone())
    };
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for used in uses {
        if let (Some(from), Some(to)) = (child_of(&used.from), child_of(&used.to))
            && from != to
        {
            edges.entry(from).or_default().insert(to);
        }
    }
    let reach = |start: &String| {
        let mut seen = BTreeSet::new();
        let mut pending = vec![start.clone()];
        while let Some(next) = pending.pop() {
            for to in edges.get(&next).into_iter().flatten() {
                if seen.insert(to.clone()) {
                    pending.push(to.clone());
                }
            }
        }
        seen
    };
    let mut cycles: Vec<BTreeSet<String>> = Vec::new();
    for start in edges.keys() {
        let mutual: BTreeSet<String> = reach(start)
            .into_iter()
            .filter(|other| reach(other).contains(start))
            .collect();
        if !mutual.is_empty() && !cycles.contains(&mutual) {
            cycles.push(mutual);
        }
    }
    cycles
}

fn tree(module: &'static str) -> Tree {
    Tree::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), module)
}

/// 決まり 1（子のモジュールを持つ、すべてのモジュール）
#[test]
fn modules_have_no_cycles_inside() {
    let trees: Vec<Tree> = LAYERS
        .iter()
        .flat_map(|layer| layer.iter())
        .map(|&module| tree(module))
        .filter(|tree| tree.files.len() > 1)
        .collect();
    let names: Vec<&str> = trees.iter().map(|tree| tree.module).collect();
    assert!(
        ["document_view", "workspace"]
            .iter()
            .all(|module| names.contains(module)),
        "{names:?}"
    );
    let mut found = Vec::new();
    for tree in &trees {
        let uses = tree.uses();
        for parent in tree.files.keys() {
            for cycle in cycles_under(parent, &uses) {
                let within = |inner: &Inner| {
                    inner.len() > parent.len()
                        && inner.starts_with(parent)
                        && cycle.contains(&inner[parent.len()])
                };
                let edges: Vec<String> = uses
                    .iter()
                    .filter(|used| within(&used.from) && within(&used.to))
                    .filter(|used| used.from[parent.len()] != used.to[parent.len()])
                    .map(Use::describe)
                    .collect();
                let mut place = vec![tree.module.to_string()];
                place.extend(parent.iter().cloned());
                let members: Vec<&str> = cycle.iter().map(String::as_str).collect();
                found.push(format!(
                    "{} の中: {}\n  {}",
                    place.join("/"),
                    members.join("・"),
                    edges.join("\n  ")
                ));
            }
        }
    }
    assert!(
        found.is_empty(),
        "子のモジュールどうしに輪がある:\n{}",
        found.join("\n")
    );
}

/// 決まり 2
#[test]
fn bases_use_nothing_but_their_parent() {
    let mut found = Vec::new();
    for &(module, bases) in BASES {
        let tree = tree(module);
        for &base in bases {
            assert!(
                tree.files.contains_key(&vec![base.to_string()]),
                "{module}/{base} がない"
            );
        }
        found.extend(
            tree.uses()
                .iter()
                .filter(|used| {
                    used.from
                        .first()
                        .is_some_and(|from| bases.contains(&from.as_str()))
                })
                .filter(|used| !used.to.is_empty() && used.to.first() != used.from.first())
                .map(Use::describe),
        );
    }
    assert!(
        found.is_empty(),
        "土台は親のほかを使わない:\n{}",
        found.join("\n")
    );
}

/// 決まり 3
#[test]
fn only_the_table_file_uses_the_table_contract() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut users = BTreeSet::new();
    for file in files_of(&src, "document_view") {
        let relative = file.strip_prefix(&src).unwrap_or(&file);
        let names_contract = paths(&production_code(&file)).iter().any(|path| {
            path.segments.iter().any(|segment| segment == "table_pane")
                && path
                    .segments
                    .last()
                    .is_some_and(|last| TABLE_CONTRACT.contains(&last.as_str()))
        });
        if names_contract {
            users.insert(inner_of(relative).join("/"));
        }
    }
    assert_eq!(users, BTreeSet::from(["table".to_string()]));
}

/// 決まり 4
#[test]
fn the_table_pane_does_not_use_its_owners() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = files_of(&src, "table_pane");
    assert!(
        files.len() > 10,
        "表のファイルをたどれていない（{} 個）",
        files.len()
    );
    let found: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let relative = file
                .strip_prefix(&src)
                .unwrap_or(file)
                .display()
                .to_string();
            crate_references(&production_code(file))
                .into_iter()
                .filter(|(_, used)| TABLE_OWNERS.contains(&used.as_str()))
                .map(move |(line, used)| format!("{relative}:{line}: table_pane → {used}"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "表はタブの画面を使わない:\n{}",
        found.join("\n")
    );
}

/// `impl` の頭（`impl` のあとから `{` の手前まで）が実装する型の名前。`impl<T> A for B<T>` なら `B`、`impl a::B` なら
/// `B`（`for` があればそのあと。頭の型引数と `where` からあとは読まない）
fn implemented_type(header: &str) -> Option<&str> {
    let mut rest = header.trim_start();
    if rest.starts_with('<') {
        let mut depth = 0usize;
        let end = rest.char_indices().find_map(|(at, letter)| {
            match letter {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(at + 1)
        })?;
        rest = &rest[end..];
    }
    let words: Vec<&str> = rest
        .split_whitespace()
        .take_while(|&word| word != "where")
        .collect();
    let target = words
        .iter()
        .rposition(|&word| word == "for")
        .map_or(&words[..], |at| &words[at + 1..]);
    let ty = target
        .iter()
        .map(|word| word.trim_start_matches('&'))
        .find(|word| !word.is_empty() && *word != "mut" && !word.starts_with('\''))?;
    ty.split('<').next()?.rsplit("::").next()
}

/// `code`（[`production_code`] を通したもの）で、`ty` に `impl` を書いた所の行（1 始まり）。行頭（字下げのあと）の
/// `impl` から最初の `{` までを頭として読む（頭が行をまたいでもよい）。コメントと文字列は除いてあるので拾わない
fn impl_lines(code: &str, ty: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut start = 0;
    for (index, line) in code.split_inclusive('\n').enumerate() {
        let trimmed = line.trim_start();
        let at = start + (line.len() - trimmed.len());
        start += line.len();
        let Some(after) = trimmed.strip_prefix("impl") else {
            continue;
        };
        if !after.starts_with(|letter: char| letter.is_whitespace() || letter == '<') {
            continue;
        }
        let header = code[at + "impl".len()..].split('{').next().unwrap();
        if implemented_type(header) == Some(ty) {
            found.push(index + 1);
        }
    }
    found
}

/// 決まり 5。`impl DocumentView` を書いたファイルどうしは、メソッドを `self` 越しに呼び合って 1 つの輪になっている。
/// この輪はほどかないが、新しい機能は入れない: 新しい機能は自分のモジュールに自分の型を持ち、`DocumentView` の
/// フィールドを 1 つ足すだけにする（手本は `invisibles.rs` の `InvisibleMarks`）
#[test]
fn only_the_listed_files_write_impls_for_the_tab_view() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = BTreeSet::new();
    let mut writers = BTreeSet::new();
    let mut strays = Vec::new();
    for file in files_of(&src, "document_view") {
        let relative = file.strip_prefix(&src).unwrap_or(&file);
        let name = inner_of(relative).join("/");
        for line in impl_lines(&production_code(&file), "DocumentView") {
            writers.insert(name.clone());
            if !VIEW_IMPLS.contains(&name.as_str()) {
                strays.push(format!("{}:{line}", relative.display()));
            }
        }
        files.insert(name);
    }
    let mut problems = Vec::new();
    if !strays.is_empty() {
        problems.push(format!(
            "VIEW_IMPLS にないファイルが `DocumentView` に `impl` を書いている:\n  {}\n\
             新しい機能は自分のモジュールに自分の型を持ち、`DocumentView` のフィールドを 1 つ足す\
             （手本は `invisibles.rs` の `InvisibleMarks`）。`impl DocumentView` は書かない。\
             どうしても要るなら、VIEW_IMPLS に足して理由をコメントに書く",
            strays.join("\n  ")
        ));
    }
    let missing: Vec<&str> = VIEW_IMPLS
        .iter()
        .copied()
        .filter(|name| !files.contains(*name))
        .collect();
    if !missing.is_empty() {
        problems.push(format!(
            "VIEW_IMPLS のファイルが `document_view` の中にない。名前を直すか、表から消す: {missing:?}"
        ));
    }
    let stale: Vec<&str> = VIEW_IMPLS
        .iter()
        .copied()
        .filter(|name| files.contains(*name) && !writers.contains(*name))
        .collect();
    if !stale.is_empty() {
        problems.push(format!(
            "VIEW_IMPLS のファイルが、もう `DocumentView` に `impl` を書いていない。表から消す: {stale:?}"
        ));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

// ---- ファイルシステムに触ってよい所 ----

/// ファイルシステムに触る関数（`.clippy.toml` の `disallowed-methods`）を呼んでよいファイルと、そのわけ。
/// ここに載せたファイルだけが `expect(clippy::disallowed_methods, …)` を書ける。許す所を増やすときは、ここにも
/// 足して、わけを書く（画面のスレッドでファイルシステムに触らないため）
const FILESYSTEM_ALLOWED: &[(&str, &str)] = &[
    // テストのビルドだけ許す（crate の根の `cfg_attr(test, …)`。製品のコードはテストでないビルドで確かめる）
    (
        "src/main.rs",
        "テストは一時フォルダのファイルとソースを読み書きする",
    ),
    (
        "crates/core/src/lib.rs",
        "テストは Neovim の一時ファイルとソースを読み書きする",
    ),
    ("tests/giver.rs", "結合テスト（一時フォルダに受け口を作る）"),
    // I/O 層（`host` の下の非公開のモジュール。モジュールの頭で許す）
    (
        "src/host/file.rs",
        "利用者のファイルを読み書きする（下の save.rs・attributes.rs も）",
    ),
    (
        "src/host/session.rs",
        "セッションのファイルを読み書きする（下の store.rs なども）",
    ),
    (
        "src/host/config_file.rs",
        "設定ファイルを読む・ひな形を書く",
    ),
    (
        "src/host/definitions.rs",
        "テーマと言語の定義のフォルダを読む・同梱のテーマを書き出す",
    ),
    (
        "src/host/recent_store.rs",
        "最近使ったファイルとコマンドを読み書きする",
    ),
    ("src/host/zz_command.rs", "端末の zz コマンドのリンクを置く"),
    (
        "src/handoff/listen.rs",
        "起動と終了のときに、受け口のソケットと錠のファイルを作る・消す",
    ),
    (
        "src/scene_player.rs",
        "シナリオの再生（feature `scene-player` のときだけ）",
    ),
    // 一部の関数だけが触るファイル（その関数で許す）
    (
        "src/logger.rs",
        "ログの書き手のスレッドで、ログのファイルを開いて回す",
    ),
    (
        "src/instrument.rs",
        "終了のときに集計の JSON を書く（シナリオと計測のときだけ）",
    ),
    (
        "src/login_path.rs",
        "ログインシェルの PATH を読むスレッドで、足す場所があるかを調べる",
    ),
    // 開発のツール（crate の根で許す）
    ("crates/scene/src/lib.rs", "シナリオのファイルを読む"),
    ("xtask/src/main.rs", "配布物を作る・シナリオを実行する"),
];

/// `rustix::fs` を名指ししてよい所（ファイルの拡張属性と、書けるかの問い合わせ。clippy の表に全部は書けない）
const RUSTIX_FS_ALLOWED: &str = "src/host/file";

/// フォルダの下の `.rs` すべて
pub(crate) fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// 調べるソース（Shell・Core・シナリオ・xtask・結合テスト）。リポジトリの根からのパスと、コードだけにした中身
fn workspace_sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "crates", "xtask/src", "tests"] {
        rust_files(&root.join(dir), &mut files);
    }
    assert!(
        files.len() > 300,
        "ソースをたどれていない（{} 個）",
        files.len()
    );
    files
        .iter()
        .map(|file| {
            let relative = file
                .strip_prefix(root)
                .unwrap_or(file)
                .display()
                .to_string();
            (relative, code_only(&fs::read_to_string(file).unwrap()))
        })
        .collect()
}

/// ファイルシステムに触ることを許す属性を書いているか（`cfg_attr` の中や、折り返した形も見る）
fn allows_filesystem(code: &str) -> bool {
    let packed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    packed.contains("expect(clippy::disallowed_methods")
}

#[test]
fn only_listed_files_may_touch_the_filesystem() {
    let sources = workspace_sources();
    let listed: BTreeSet<&str> = FILESYSTEM_ALLOWED.iter().map(|(file, _)| *file).collect();
    let writers: BTreeSet<&str> = sources
        .iter()
        .filter(|(_, code)| allows_filesystem(code))
        .map(|(file, _)| file.as_str())
        .collect();
    let strays: Vec<&&str> = writers.difference(&listed).collect();
    assert!(
        strays.is_empty(),
        "FILESYSTEM_ALLOWED にないファイルが、ファイルシステムに触ることを許している: {strays:?}\n\
         画面のスレッドではファイルシステムに触らない。ファイルの仕事は外界への入口（host）に頼む。\
         I/O 層に置くべきものなら、表に足してわけを書く"
    );
    let stale: Vec<&&str> = listed.difference(&writers).collect();
    assert!(
        stale.is_empty(),
        "FILESYSTEM_ALLOWED のファイルが、もう許していない（ないファイルも）。表から消す: {stale:?}"
    );
}

#[test]
fn only_the_file_layer_names_rustix_fs() {
    let strays: Vec<String> = workspace_sources()
        .into_iter()
        .filter(|(file, code)| !file.starts_with(RUSTIX_FS_ALLOWED) && code.contains("rustix::fs"))
        .map(|(file, _)| file)
        .collect();
    assert!(
        strays.is_empty(),
        "`rustix::fs` を名指ししてよいのは {RUSTIX_FS_ALLOWED} とその下だけ: {strays:?}"
    );
}

/// 折り返した属性も、`cfg_attr` の中の属性も、許す属性として見る。コメントの中のものは見ない
#[test]
fn filesystem_allowances_are_found_in_any_layout() {
    assert!(allows_filesystem(&code_only(
        "#![expect(clippy::disallowed_methods, reason = \"a\")]"
    )));
    assert!(allows_filesystem(&code_only(
        "#![cfg_attr(\n    test,\n    expect(\n        clippy::disallowed_methods,\n        reason = \"a\"\n    )\n)]"
    )));
    assert!(allows_filesystem(&code_only(
        "#[expect(\n    clippy::disallowed_methods,\n    reason = \"a\"\n)]\nfn f() {}"
    )));
    assert!(!allows_filesystem(&code_only(
        "// #[expect(clippy::disallowed_methods)]\n/// `expect(clippy::disallowed_methods`\nfn f() {}"
    )));
}
