//! 使った割り当て（[`crate::vim::Vim::used`]）: どのキーを打つと、表のどの行が入るか。
//!
//! Harness は Shell と同じく、`handle` のたびに依頼を当てる前に読んで `uses` に足す。ここでは鍵
//! （[`VimUse::usage_name`]）の文字列で比べる。`marked` の `|` はカーソル。

use super::Harness;
use crate::command::CommandId;
use crate::key::{Key, Modifier};
use crate::pattern::Direction;
use crate::vim::keymap::{self, Bound, Lead, Leader, LeaderCommand, Operator, Place, VimKey};
use crate::vim::{Settings, UsePlace, VimEffect, VimUse};

const TEXT: &str = "abc def\nghi |jkl\nmno pqr\nstu\n";

/// 下ごしらえの `setup` を打ってから `keys` を打ったときに入った鍵（下ごしらえの分は除く）
fn after(setup: &str, keys: &str) -> Vec<String> {
    after_in(Harness::new(TEXT), setup, keys)
}

fn after_in(mut vim: Harness, setup: &str, keys: &str) -> Vec<String> {
    vim.keys(setup);
    vim.uses.clear();
    vim.keys(keys);
    vim.uses.iter().map(VimUse::usage_name).collect()
}

/// `keys` を打ったときに入った鍵
fn used(keys: &str) -> Vec<String> {
    after("", keys)
}

/// 設計の表のとおり: 回数は数えない。オペレータのあとのキーはオペレータのあとの場所で数える（`dd` の 2 つ目の
/// `d` も `d` の行）。テキストオブジェクトの中身（`iw` の `w`）は表の行でない。前置き（`gg` の 1 つ目の `g`）も数える
#[test]
fn keys_name_the_rows_they_ran() {
    assert_eq!(used("3dd"), ["N d", "O d"]);
    assert_eq!(used("dw"), ["N d", "O w"]);
    assert_eq!(used("diw"), ["N d", "O i"]);
    assert_eq!(used("gg"), ["N g", "N gg"]);
    assert_eq!(used("vjd"), ["N v", "V j", "V d"]);
    assert_eq!(used("2fe"), ["N f"]);
    assert_eq!(used("\"ayy"), ["N \"", "N y", "O y"]);
    assert_eq!(used("g<C-a>"), ["N g", "N Ctrl-A"]);
    assert_eq!(used("vg<C-a>"), ["N v", "V g", "V g Ctrl-A"]);
    assert_eq!(used(":"), ["N :"]);
}

/// 1 回の `handle` で入るのは高々 1 つ（キー 1 つで行を 1 つ引く）。どのキーも、入ったものの数は表の行の数
#[test]
fn one_key_names_one_row_at_most() {
    let mut vim = Harness::new(TEXT);
    for (keys, rows) in [
        ("3", 0),
        ("d", 1),
        ("2", 0),
        ("i", 1),
        ("w", 0),
        ("u", 1),
        ("g", 1),
        ("g", 1),
    ] {
        let before = vim.uses.len();
        vim.keys(keys);
        assert_eq!(vim.uses.len() - before, rows, "{keys:?}");
    }
}

/// 再生の中（`.`・マクロ・`:g` の中・回数付きの打ち直し・置いたカーソルで繰り返す変更）で走ったものは入らない。
/// `@a` の `@` そのものは入る
#[test]
fn replays_name_only_the_key_that_started_them() {
    assert_eq!(after("dd", "."), Vec::<String>::new());
    assert_eq!(after("dd", "3."), Vec::<String>::new());
    assert_eq!(after("qaddq", "@a"), ["N @"]);
    assert_eq!(after("qaddq@a", "@@"), ["N @"]);
    assert_eq!(after("Qj", "x"), ["N x"]);
    assert_eq!(after("qaddq", "Vj@a"), ["N V", "V j", "V @"]);
    assert_eq!(after(":s/a/b/<CR>", "@:"), ["N @"]);
    assert_eq!(after(":s/a/b/<CR>", "&"), ["N &"]);
    // 回数付きの置換モードの打ち直し（`3R` の Esc で打ち直す）
    assert_eq!(used("3Rxy<Esc>"), ["N R"]);
    // `".p` は最後に入力したものを打ち直す
    assert_eq!(after("ixy<Esc>", "\".p"), ["N \"", "N p"]);
}

/// `marked` で `:` を開き、`input` を確定したときに入ったもの（`:` のキーの分は除く）
fn ex(marked: &str, input: &str) -> Vec<VimUse> {
    let mut vim = Harness::new(marked);
    vim.keys(":");
    vim.uses.clear();
    vim.command_line(input);
    vim.uses
}

/// `:g` は `g` だけ（中で行ごとに動かすコマンドは入らない）。`:g!` は `:v` と同じ
#[test]
fn global_names_only_itself() {
    let global = |input: &str| ex("a\nb\na\n", input);
    assert_eq!(global("g/a/d"), [VimUse::Ex("g")]);
    assert_eq!(global("g/a/s/a/x/"), [VimUse::Ex("g")]);
    assert_eq!(global("g/a/m0"), [VimUse::Ex("g")]);
    assert_eq!(global("g/a/norm x"), [VimUse::Ex("g")]);
    assert_eq!(global("v/a/d"), [VimUse::Ex("v")]);
    assert_eq!(global("g!/a/d"), [VimUse::Ex("v")]);
}

/// Ex コマンドは確定して読めたときに、一覧の行の見せる名前で入る。読めない入力と空の `:` は入らない
#[test]
fn ex_commands_name_their_row_once_read() {
    assert_eq!(ex(TEXT, "w"), [VimUse::Ex("w")]);
    assert_eq!(ex(TEXT, "3,4d"), [VimUse::Ex("d")]);
    assert_eq!(ex(TEXT, "%s/a/b/"), [VimUse::Ex("s")]);
    assert_eq!(ex(TEXT, "set nowrap"), [VimUse::Ex("set wrap")]);
    assert_eq!(ex(TEXT, "bd"), [VimUse::Ex("bd")]);
    assert_eq!(ex(TEXT, "nosuchcommand"), []);
    assert_eq!(ex(TEXT, "99,100d"), []);
    assert_eq!(ex(TEXT, ""), []);
    // `:` を開いて Enter（コマンドラインを開いた `:` のキーと、確定した Ex コマンド）。Visual から開いても同じ
    assert_eq!(used(":w<CR>"), ["N :", "w"]);
    assert_eq!(used("vj:d<CR>"), ["N v", "V j", "V :", "d"]);
    // 回数を付けて開いても同じ（回数は数えず、入れておいた範囲 `.,.+1` も数えない）
    assert_eq!(used("2:d<CR>"), ["N :", "d"]);
}

/// 同じオペレータを重ねた 2 つ目のキー（`guu` の `u`）は、そのオペレータの行をオペレータのあとの場所で数える
/// （`gugu` は 2 つ目の `gu` を表で引く）
#[test]
fn doubled_operators_name_the_operator_after_an_operator() {
    assert_eq!(used("guu"), ["N g", "N gu", "O gu"]);
    assert_eq!(used("gUU"), ["N g", "N gU", "O gU"]);
    assert_eq!(used("g~~"), ["N g", "N g~", "O g~"]);
    assert_eq!(used("g??"), ["N g", "N g?", "O g?"]);
    assert_eq!(used("gqq"), ["N g", "N gq", "O gq"]);
    assert_eq!(used("gugu"), ["N g", "N gu", "O g", "O gu"]);
    assert_eq!(used(">>"), ["N >", "O >"]);
    let commented = Harness::with_settings(
        TEXT,
        Settings {
            line_comment: Some("//".to_string()),
            ..Settings::default()
        },
    );
    assert_eq!(after_in(commented, "", "gcc"), ["N g", "N gc", "O gc"]);
}

/// 表の外のキーは数えない: 回数・Esc・`.`、引く前に表のキーに読み替える矢印・Enter・Backspace（`h` `j` `k` `l`
/// `+` として引いても数えない。`g` のあとも）、Shift と矢印（中で打つ `v` も数えない）。
/// `PageDown` / `PageUp` は入口で `Ctrl-F` / `Ctrl-B` に読み替え、状態も同じなので、その行に数える
#[test]
fn keys_outside_the_table_name_nothing() {
    for keys in [
        "3",
        "<Esc>",
        "<Down>",
        "<Up>",
        "<Left>",
        "<Right>",
        "<CR>",
        "<BS>",
        "<S-Right>",
        "<S-Down>",
        "<Tab>",
    ] {
        assert_eq!(used(keys), Vec::<String>::new(), "{keys:?}");
    }
    assert_eq!(used("g<Down>"), ["N g"]);
    assert_eq!(used("d<Down>"), ["N d"]);
    assert_eq!(used("v<S-Right>"), ["N v"]);
    let mut vim = Harness::new(TEXT);
    vim.press((Key::PageDown, Modifier::None), 10);
    vim.press((Key::PageUp, Modifier::None), 10);
    let names: Vec<String> = vim.uses.iter().map(VimUse::usage_name).collect();
    assert_eq!(names, ["N Ctrl-F", "N Ctrl-B"]);
}

/// 矩形の Visual で表より先に受けるキー（`I` `A` と、表の行の `O` `p`）は、表の行を実行しないので数えない
#[test]
fn block_only_keys_name_nothing() {
    assert_eq!(after("<C-v>j", "Ix<Esc>"), Vec::<String>::new());
    assert_eq!(after("<C-v>j", "O"), Vec::<String>::new());
    assert_eq!(after("yl<C-v>j", "p"), Vec::<String>::new());
    // 矩形でない Visual の `O` `p` は表の行
    assert_eq!(after("vj", "O"), ["V O"]);
}

/// `<Leader>` とそのあとのキーは表の行でないので数えない（アプリのコマンドは Shell が数える）
#[test]
fn leader_keys_name_nothing() {
    let settings = Settings {
        leader: Leader {
            key: Some(VimKey::Char(' ')),
            commands: vec![LeaderCommand {
                key: 'f',
                command: CommandId::GoToFile,
                label: "Go to File",
            }],
        },
        ..Settings::default()
    };
    let mut vim = Harness::with_settings(TEXT, settings);
    vim.keys(" f");
    assert_eq!(vim.uses, []);
    assert!(vim.others.contains(&VimEffect::RunApp(CommandId::GoToFile)));
    // オペレータのあとの Space は表の行（右へ）
    vim.keys("d ");
    let names: Vec<String> = vim.uses.iter().map(VimUse::usage_name).collect();
    assert_eq!(names, ["N d", "O Space"]);
}

/// 行の前置きを打つキー
fn lead_keys(lead: Option<Lead>) -> &'static str {
    match lead {
        None => "",
        Some(Lead::G) => "g",
        Some(Lead::Z) => "Z",
        Some(Lead::Scroll) => "z",
        Some(Lead::Bracket(Direction::Forward)) => "]",
        Some(Lead::Bracket(Direction::Backward)) => "[",
        Some(Lead::Leader) => unreachable!("<Leader> のあとの行は表にない"),
    }
}

/// 表のどの行も、効く場所で打てばその行（前置き・キー・打った場所）が入る。場所に入るキーは、Normal は無し、
/// Visual は `v`、オペレータのあとは `d`（オペレータの行は、同じオペレータを重ねたときだけ効くので、そのオペレータ）
#[test]
fn every_row_names_itself_where_it_is_placed() {
    let mut wrong = Vec::new();
    for binding in keymap::VIM {
        let operator = match binding.bound {
            Bound::Operator(operator) => operator,
            _ => Operator::Delete,
        };
        let places = [
            (Place::Normal, ""),
            (Place::Visual, "v"),
            (Place::AfterOperator(operator), operator.key()),
        ];
        for (place, keys) in places {
            if !binding.places.contains(place) {
                continue;
            }
            let mut vim = Harness::new(TEXT);
            vim.keys(&format!("{keys}{}", lead_keys(binding.lead)));
            vim.uses.clear();
            let (key, modifier) = match binding.chord {
                VimKey::Char(ch) => (Key::Char(ch), Modifier::None),
                VimKey::Control(ch) => (Key::Char(ch), Modifier::Control),
            };
            vim.press((key, modifier), 10);
            let expected = VimUse::Key {
                lead: binding.lead,
                chord: binding.chord,
                place: UsePlace::of(place),
            };
            if vim.uses != [expected] {
                wrong.push((
                    keymap::key_name(binding.lead, binding.chord),
                    place,
                    vim.uses,
                ));
            }
        }
    }
    assert_eq!(wrong, [], "入ったものが違う行（キー・場所・入ったもの）");
}

/// 鍵は「場所の字・空白・表のキーの書き方」で、表の行と場所の組ごとに違う（ほかの組と重ならない）
#[test]
fn usage_names_are_distinct_for_each_row_and_place() {
    let mut names = std::collections::BTreeSet::new();
    let mut count = 0;
    for binding in keymap::VIM {
        let places = [
            Place::Normal,
            Place::Visual,
            Place::AfterOperator(Operator::Delete),
        ];
        for place in places
            .into_iter()
            .filter(|&place| binding.places.contains(place))
        {
            let used = VimUse::Key {
                lead: binding.lead,
                chord: binding.chord,
                place: UsePlace::of(place),
            };
            names.insert(used.usage_name());
            count += 1;
        }
    }
    assert_eq!(names.len(), count);
    let key = |lead, chord, place| VimUse::Key { lead, chord, place }.usage_name();
    assert_eq!(key(None, VimKey::Char('d'), UsePlace::Normal), "N d");
    assert_eq!(key(None, VimKey::Char('w'), UsePlace::Operator), "O w");
    assert_eq!(
        key(Some(Lead::G), VimKey::Control('a'), UsePlace::Visual),
        "V g Ctrl-A"
    );
    assert_eq!(key(None, VimKey::Char(' '), UsePlace::Operator), "O Space");
    assert_eq!(VimUse::Ex("set wrap").usage_name(), "set wrap");
}
