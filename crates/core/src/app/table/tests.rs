//! キーやマウスの並びを入れて、テキスト・カーソル・選択を比べる。
//!
//! 画面の代わりをする [`Harness`] が、返った依頼を当てる: 置き換えはテキストに当てて
//! [`TableEvent::TextChanged`] を返し、並べ替えの計算はその場で済ませて [`TableEvent::Sorted`] を返し
//! （`hold_sorts` にしたら、[`Harness::finish_sorts`] まで返さない）、入力欄への文字入力（受け取らなかったキー）は
//! 下書きに入れる。
//! 使った割り当て（[`Table::used`]）は、Shell と同じく `handle` のたびに依頼を当てる前に読んで `uses` に足す。

use std::mem;

use proptest::prelude::*;

use super::*;
use crate::command::CommandId;
use crate::key::{Key, Modifier, VimKey};
use crate::sheet::Delimiter;
use crate::sheet::edit::{Order, SortKeys};
use crate::sheet::filter::Filter;
use crate::vim::keymap::{Binding, Leader, LeaderCommand, VIM};

struct Harness {
    table: Table,
    text: String,
    access: Access,
    /// 絞り込みの条件（空なら絞り込まない）
    filter: String,
    /// 開いている入力欄（中身とカーソルの位置）
    editor: Option<(String, usize)>,
    /// 入力欄の中身をすべて選んでいる（打つと置き換わる）
    selected_all: bool,
    clipboard: Option<String>,
    /// 見出しの行（`None` は見出しなし）
    header_row: Option<usize>,
    /// 置き換える前のテキストと、置き換えた位置
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// 画面に頼んだこと（検索・コマンドライン・知らせ）
    log: Vec<TableEffect>,
    now: u64,
    /// 1 回の返事に置き換えが 2 つ以上あった
    double_replace: bool,
    /// 頼まれた並べ替えの計算を、返さずに持っておく間だけ `Some`（頼まれた順。計算は頼まれたときのテキストで済ませてある）
    held_sorts: Option<Vec<(u64, Option<TextEdit>)>>,
}

impl Harness {
    fn new(text: &str) -> Self {
        Self::with(text, KeyStyle::Vim)
    }

    fn plain(text: &str) -> Self {
        Self::with(text, KeyStyle::Plain)
    }

    fn with(text: &str, keymap: KeyStyle) -> Self {
        let settings = Settings {
            keymap,
            ..Settings::default()
        };
        Self {
            table: Table::new(settings),
            text: text.to_string(),
            access: Access::Editable,
            filter: String::new(),
            editor: None,
            selected_all: false,
            clipboard: None,
            header_row: Some(0),
            undo: Vec::new(),
            redo: Vec::new(),
            log: Vec::new(),
            now: 0,
            double_replace: false,
            held_sorts: None,
        }
    }

    /// これから頼まれる並べ替えの計算を、返さずに持っておく（裏で計算している間を作る）
    fn hold_sorts(&mut self) {
        self.held_sorts = Some(Vec::new());
    }

    /// 持っておいた並べ替えの計算の結果を、頼まれた順に返す（これからの計算は、その場で返す）
    fn finish_sorts(&mut self) {
        for (generation, replacement) in self.held_sorts.take().unwrap_or_default() {
            self.send(TableEvent::Sorted {
                generation,
                replacement,
            });
        }
    }

    /// 見せる行: 絞り込みの条件に合う行と、見出しの行（画面と同じ決め方）
    fn shown(&self, sheet: &Sheet) -> Shown {
        let filter = Filter::parse(&self.filter);
        if filter.is_empty() {
            return Shown::all(sheet.row_count());
        }
        let rows = filter.rows(sheet, &self.text);
        Shown::only(rows.into_iter().chain([0]), sheet.row_count())
    }

    /// 絞り込みの条件を変える
    fn filter(&mut self, query: &str) {
        self.filter = query.to_string();
        self.send(TableEvent::Filtered);
    }

    /// 画面に並ぶ行
    fn displayed(&self) -> Vec<usize> {
        let sheet = self.sheet();
        let shown = self.table.displayed(&self.shown(&sheet));
        shown.within(0..sheet.row_count())
    }

    fn sheet(&self) -> Sheet {
        Sheet::parse(&self.text, Delimiter::Comma)
    }

    /// 起きたことを渡して、返った依頼を当てる。受け取らなかったら false
    fn send(&mut self, event: TableEvent<'_>) -> bool {
        let sheet = self.sheet();
        let (draft, caret) = self.editor.clone().unwrap_or_default();
        let shown = self.shown(&sheet);
        let view = View {
            sheet: &sheet,
            text: &self.text,
            shown: &shown,
            page_rows: 4,
            header_row: self.header_row,
            access: self.access,
            draft: Draft {
                text: &draft,
                caret,
            },
        };
        let reaction = self.table.handle(event, &view);
        let Reaction::Handled(effects) = reaction else {
            return false;
        };
        let replaces = effects
            .iter()
            .filter(|effect| matches!(effect, TableEffect::Replace(_)))
            .count();
        self.double_replace |= replaces > 1;
        for effect in effects {
            self.apply(effect);
        }
        true
    }

    fn apply(&mut self, effect: TableEffect) {
        match effect {
            TableEffect::Replace(replacement) => {
                let before = self.text.clone();
                self.text
                    .replace_range(replacement.range.clone(), &replacement.text);
                self.undo.push((before, replacement.range.start));
                self.redo.clear();
                // エディタのカーソルは、入れた文字列の後ろに来る
                self.send(TableEvent::TextChanged {
                    offset: replacement.range.start + replacement.text.len(),
                });
            }
            TableEffect::OpenCellEditor { text, caret } => {
                let at = match caret {
                    Caret::Start => 0,
                    Caret::End | Caret::SelectAll => text.len(),
                };
                self.selected_all = caret == Caret::SelectAll;
                self.editor = Some((text.into_inner(), at));
            }
            TableEffect::Sort(job) => {
                let replacement = job.run(&self.sheet(), &self.text);
                match &mut self.held_sorts {
                    Some(held) => held.push((job.generation, replacement)),
                    None => {
                        self.send(TableEvent::Sorted {
                            generation: job.generation,
                            replacement,
                        });
                    }
                }
            }
            TableEffect::CloseCellEditor => self.editor = None,
            TableEffect::Copy(text) => self.clipboard = Some(text.into_inner()),
            TableEffect::Undo => {
                if let Some((before, at)) = self.undo.pop() {
                    let current = mem::replace(&mut self.text, before);
                    self.redo.push((current, at));
                    self.send(TableEvent::TextChanged { offset: at });
                }
            }
            TableEffect::Redo => {
                if let Some((after, at)) = self.redo.pop() {
                    let current = mem::replace(&mut self.text, after);
                    self.undo.push((current, at));
                    self.send(TableEvent::TextChanged { offset: at });
                }
            }
            other => self.log.push(other),
        }
    }

    /// キーを 1 秒おきに打つ。`<Esc>` `<S-Tab>` `<C-d>` のように書く
    fn keys(&mut self, keys: &str) {
        self.type_keys(keys, 1000);
    }

    /// キーを続けて打つ（`jk` で抜けるとき）
    fn quick(&mut self, keys: &str) {
        self.type_keys(keys, 10);
    }

    fn type_keys(&mut self, keys: &str, interval: u64) {
        for (key, modifier) in parse(keys) {
            self.now += interval;
            let input = KeyInput {
                key,
                modifier,
                at: Millis(self.now),
            };
            if !self.send(TableEvent::Key(input)) {
                self.type_into_editor(key, modifier);
            }
        }
    }

    /// 受け取らなかったキーを、開いている入力欄に打つ
    fn type_into_editor(&mut self, key: Key, modifier: Modifier) {
        let Some((draft, caret)) = &mut self.editor else {
            return;
        };
        let inserted = match (key, modifier) {
            (Key::Char(ch), Modifier::None) => Some(ch),
            (Key::Enter, Modifier::Shift) => Some('\n'),
            _ => None,
        };
        if let Some(ch) = inserted {
            if mem::take(&mut self.selected_all) {
                draft.clear();
                *caret = 0;
            }
            draft.insert(*caret, ch);
            *caret += ch.len_utf8();
        } else if key == Key::Backspace
            && let Some(ch) = draft[..*caret].chars().next_back()
        {
            *caret -= ch.len_utf8();
            draft.remove(*caret);
        }
    }

    fn cursor(&self) -> (usize, usize) {
        let cursor = self.table.cursor();
        (cursor.row, cursor.column)
    }

    /// 選んでいる範囲（上・左・下・右）
    fn selection(&self) -> Option<(usize, usize, usize, usize)> {
        self.table.selection(&self.sheet()).map(|selection| {
            let rect = selection.rect;
            (rect.top(), rect.left(), rect.bottom(), rect.right())
        })
    }

    fn draft(&self) -> Option<&str> {
        self.editor.as_ref().map(|(draft, _)| draft.as_str())
    }

    fn press(&mut self, row: usize, column: usize) {
        self.send(TableEvent::Pressed {
            pos: CellPos::new(row, column),
            extend: false,
        });
    }

    fn notices(&self) -> Vec<Notice> {
        self.log
            .iter()
            .filter_map(|effect| match effect {
                TableEffect::Notify(notice) => Some(*notice),
                _ => None,
            })
            .collect()
    }
}

/// `<Esc>` `<S-Tab>` `<C-d>` などを含むキーの並びを読む
fn parse(keys: &str) -> Vec<(Key, Modifier)> {
    let mut parsed = Vec::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        let special = rest
            .strip_prefix('<')
            .and_then(|tail| tail.split_once('>'))
            .and_then(|(name, tail)| Some((named(name)?, tail)));
        if let Some((key, tail)) = special {
            parsed.push(key);
            rest = tail;
        } else {
            parsed.push((Key::Char(ch), Modifier::None));
            rest = &rest[ch.len_utf8()..];
        }
    }
    parsed
}

fn named(name: &str) -> Option<(Key, Modifier)> {
    if let Some(rest) = name.strip_prefix("S-") {
        return named(rest).map(|(key, _)| (key, Modifier::Shift));
    }
    if let Some(rest) = name.strip_prefix("C-") {
        let mut chars = rest.chars();
        return match (chars.next(), chars.next()) {
            (Some(ch), None) => Some((Key::Char(ch), Modifier::Control)),
            _ => None,
        };
    }
    let key = match name {
        "Esc" => Key::Escape,
        "Enter" => Key::Enter,
        "Tab" => Key::Tab,
        "BS" => Key::Backspace,
        "Del" => Key::Delete,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        "PgUp" => Key::PageUp,
        "PgDn" => Key::PageDown,
        "F2" => Key::F2,
        _ => return None,
    };
    Some((key, Modifier::None))
}

/// 3 列 4 行の表
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n";

// MARK: Vim のキーで動く

#[test]
fn hjkl_and_arrows_move_and_stop_at_edges() {
    let mut table = Harness::new(TABLE);
    table.keys("jl");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("<Down><Right>");
    assert_eq!(table.cursor(), (2, 2));
    table.keys("lllljjjj");
    assert_eq!(table.cursor(), (3, 2), "右下で止まる");
    table.keys("khh<Up><Left>");
    assert_eq!(table.cursor(), (1, 0));
    table.keys("hhkkkk");
    assert_eq!(table.cursor(), (0, 0), "左上で止まる");
}

#[test]
fn moves_with_count() {
    let mut table = Harness::new(TABLE);
    table.keys("2j2l");
    assert_eq!(table.cursor(), (2, 2));
    table.keys("10k");
    assert_eq!(table.cursor(), (0, 2));
    table.keys("3<Down>");
    assert_eq!(table.cursor(), (3, 2));
}

/// Cmd 付きのキー（アプリのショートカット）は、どちらの流儀でも、セルを書いている途中でも受け取らない
#[test]
fn platform_keys_are_left_to_app_shortcuts() {
    let cmd = |key| {
        TableEvent::Key(KeyInput {
            key,
            modifier: Modifier::Primary,
            at: Millis(0),
        })
    };
    for mut table in [Harness::new(TABLE), Harness::plain(TABLE)] {
        table.keys("<Down><Right>");
        for key in [
            Key::Char('d'),
            Key::Char('j'),
            Key::Left,
            Key::Delete,
            Key::Escape,
        ] {
            assert!(!table.send(cmd(key)), "{key:?}");
        }
        assert_eq!(table.cursor(), (1, 1));
        assert_eq!(table.table.pending_keys(), "");
        assert_eq!(table.text, TABLE);
        table.keys("<F2>");
        assert!(!table.send(cmd(Key::Escape)));
        assert!(table.table.is_editing());
    }
}

#[test]
fn w_and_b_move_to_next_and_previous_cell_across_rows() {
    let mut table = Harness::new(TABLE);
    table.keys("ww");
    assert_eq!(table.cursor(), (0, 2));
    table.keys("w");
    assert_eq!(table.cursor(), (1, 0), "行の終わりからは次の行の先頭");
    table.keys("b");
    assert_eq!(table.cursor(), (0, 2));
    table.keys("<Tab><Tab>");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("<S-Tab>");
    assert_eq!(table.cursor(), (1, 0));
    table.keys("99w");
    assert_eq!(table.cursor(), (3, 2), "最後のセルで止まる");
    table.keys("99b");
    assert_eq!(table.cursor(), (0, 0));
}

/// キーの並びを打ったあとの、目に見えるものすべて（テキスト・カーソル・モード・選択・入力欄・レジスタ・画面への頼み・
/// クリップボード・打ちかけ）。2 行目の真ん中から打つ
fn observe_from_the_middle(keys: &str) -> impl PartialEq + std::fmt::Debug + use<> {
    let mut table = Harness::new(TABLE);
    table.keys("jl");
    table.keys(keys);
    (
        table.text.clone(),
        table.cursor(),
        table.table.mode(),
        table.selection(),
        table.editor.clone(),
        table.table.register.clone(),
        table.log.clone(),
        table.clipboard.clone(),
        table.table.pending_keys(),
    )
}

/// `W` は `w`、`B` は `b`、`e` と `E` は次のセル（`w` と同じ）。セルには単語も WORD もないので、同じ動きにする。
/// 回数・Visual・オペレータのあとも同じ（`dW` `dE` は `dw` `de` と同じく右のセルを切り取り、`dB` は `db` と同じく
/// 受け付けない）
#[test]
fn capital_w_b_and_e_work_like_w_and_b() {
    let uses = [
        "{}",
        "2{}",
        "99{}",
        "v{}",
        "vj{}y",
        "V{}d",
        "d{}",
        "2d{}",
        "d2{}",
        "y{}jp",
        "c{}x<Esc>",
    ];
    for (key, like) in [("W", "w"), ("B", "b"), ("e", "w"), ("E", "w")] {
        for used in uses {
            assert_eq!(
                observe_from_the_middle(&used.replace("{}", key)),
                observe_from_the_middle(&used.replace("{}", like)),
                "{used} の {key}"
            );
        }
    }
    let mut table = Harness::new(TABLE);
    table.keys("WWW");
    assert_eq!(table.cursor(), (1, 0), "行の終わりからは次の行の先頭");
    table.keys("B");
    assert_eq!(table.cursor(), (0, 2));
    table.keys("0eE");
    assert_eq!(table.cursor(), (0, 2));
    table.keys("0dW");
    assert_eq!(table.text, ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    table.keys("j2dE");
    assert_eq!(table.text, ",b,c\n,,f\ng,h,i\nj,k,l\n");
    table.keys("ldB");
    assert_eq!(table.text, ",b,c\n,,f\ng,h,i\nj,k,l\n", "dB は受け付けない");
}

#[test]
fn moves_to_row_start_end_and_first_last_row() {
    let mut table = Harness::new("a,b,c\nd\ng,h,i\n");
    table.keys("$");
    assert_eq!(table.cursor(), (0, 2));
    table.keys("j");
    assert_eq!(table.cursor(), (1, 2), "短い行でも列は保つ");
    table.keys("$");
    assert_eq!(table.cursor(), (1, 0), "その行の最後のセル");
    table.keys("G$");
    assert_eq!(table.cursor(), (2, 2));
    table.keys("0");
    assert_eq!(table.cursor(), (2, 0));
    table.keys("lgg");
    assert_eq!(table.cursor(), (0, 1), "列は保つ");
    table.keys("2G");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("3gg");
    assert_eq!(table.cursor(), (2, 1));
    table.keys("<Home>");
    assert_eq!(table.cursor(), (2, 0));
    table.keys("<End>");
    assert_eq!(table.cursor(), (2, 2));
}

#[test]
fn moves_by_page() {
    // 1 画面は 4 行（1 画面送りは 3 行、半画面は 2 行）
    let text = "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    let mut table = Harness::new(text);
    table.keys("<C-d>");
    assert_eq!(table.cursor(), (2, 0));
    table.keys("<C-f>");
    assert_eq!(table.cursor(), (5, 0));
    table.keys("<PgDn>");
    assert_eq!(table.cursor(), (8, 0));
    table.keys("<C-f>");
    assert_eq!(table.cursor(), (9, 0));
    table.keys("<C-u>");
    assert_eq!(table.cursor(), (7, 0));
    table.keys("<C-b><PgUp>");
    assert_eq!(table.cursor(), (1, 0));
}

// MARK: セルを書く

#[test]
fn i_and_a_edit_from_current_value_and_esc_commits() {
    let mut table = Harness::new(TABLE);
    table.keys("l");
    table.keys("i");
    assert_eq!(table.table.mode(), ModeKind::Insert);
    assert_eq!(table.editor, Some(("b".to_string(), 0)), "i は先頭から");
    table.keys("x<Esc>");
    assert_eq!(table.text, "a,xb,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.table.mode(), ModeKind::Normal);
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.editor, None);
    table.keys("a");
    assert_eq!(table.editor, Some(("xb".to_string(), 2)), "a は末尾から");
    table.keys("y<Esc>");
    assert_eq!(table.text, "a,xby,c\nd,e,f\ng,h,i\nj,k,l\n");
}

#[test]
fn unchanged_value_leaves_text_unchanged() {
    let mut table = Harness::new("\"a\",b\n");
    table.keys("i<Esc>");
    assert_eq!(table.text, "\"a\",b\n", "いらないクォートもそのまま");
    assert_eq!(table.undo, []);
}

#[test]
fn s_and_cc_clear_cell_and_start_editing() {
    for keys in ["s", "S", "cc", "cw", "cl", "C"] {
        let mut table = Harness::new(TABLE);
        table.keys("jl");
        table.keys(keys);
        assert_eq!(table.draft(), Some(""), "{keys}");
        assert_eq!(table.text, TABLE, "{keys}: 確定するまでテキストは変えない");
        table.keys("xyz<Esc>");
        assert_eq!(table.text, "a,b,c\nd,xyz,f\ng,h,i\nj,k,l\n", "{keys}");
        assert_eq!(table.undo.len(), 1, "{keys}: 1 回で元に戻せる");
    }
}

#[test]
fn quotes_values_containing_delimiters_or_newlines() {
    let mut table = Harness::new("a,b\n");
    table.keys("sp,q<Esc>");
    assert_eq!(table.text, "\"p,q\",b\n");
    table.keys("lsl1<S-Enter>l2<Esc>");
    assert_eq!(table.text, "\"p,q\",\"l1\nl2\"\n");
}

#[test]
fn enter_commits_and_continues_in_cell_below() {
    let mut table = Harness::new("1,2\n3,4\n");
    table.keys("sx<Enter>");
    assert_eq!(table.text, "x,2\n3,4\n");
    assert_eq!(table.cursor(), (1, 0));
    assert_eq!(
        table.draft(),
        Some("3"),
        "下のセルを、中身を選んだ状態で開く"
    );
    table.keys("y<Enter>");
    assert_eq!(table.text, "x,2\ny,4\n");
    assert_eq!(table.cursor(), (1, 0));
    assert_eq!(table.editor, None, "最後の行では確定して終わる");
    assert_eq!(table.table.mode(), ModeKind::Normal);
}

#[test]
fn tab_commits_and_continues_in_cell_to_right() {
    let mut table = Harness::new("1,2\n3,4\n");
    table.keys("sa<Tab>b<Tab>c<S-Tab>");
    assert_eq!(table.text, "a,b\nc,4\n", "行の終わりからは次の行の先頭へ");
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.draft(), Some("b"));
    // 変えずに Tab を押しても、次のセルへ進む
    table.keys("<Tab><Tab><Tab>");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("<Tab>");
    assert_eq!(table.editor, None, "最後のセルでは確定して終わる");
    assert_eq!(table.text, "a,b\nc,4\n");
}

#[test]
fn typing_jk_commits_and_exits() {
    let mut table = Harness::new("a,b\n");
    table.keys("a");
    table.quick("xjk");
    assert_eq!(table.text, "ax,b\n", "入力欄に入った j は取り除く");
    assert_eq!(table.table.mode(), ModeKind::Normal);
    // ゆっくり打てば普通の文字
    table.keys("ajk<Esc>");
    assert_eq!(table.text, "axjk,b\n");
}

#[test]
fn x_clears_cell() {
    let mut table = Harness::new(TABLE);
    table.keys("jx");
    assert_eq!(table.text, "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
    table.keys("j2x");
    assert_eq!(table.text, "a,b,c\n,e,f\n,,i\nj,k,l\n");
    table.keys("jlD");
    assert_eq!(table.text, "a,b,c\n,e,f\n,,i\nj,,\n", "D は行の終わりまで");
    assert_eq!(table.cursor(), (3, 1));
    table.keys("gg<Del>");
    assert_eq!(table.text, "a,,c\n,e,f\n,,i\nj,,\n");
    table.keys("l<BS>");
    assert_eq!(table.text, "a,,\n,e,f\n,,i\nj,,\n");
}

#[test]
fn dd_deletes_row_and_p_puts_it() {
    let mut table = Harness::new(TABLE);
    table.keys("jldd");
    assert_eq!(table.text, "a,b,c\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 1), "列は保つ");
    table.keys("p");
    assert_eq!(table.text, "a,b,c\ng,h,i\nd,e,f\nj,k,l\n");
    assert_eq!(table.cursor(), (2, 1), "入れた行へ");
    table.keys("ggP");
    assert_eq!(table.text, "d,e,f\na,b,c\ng,h,i\nd,e,f\nj,k,l\n");
    assert_eq!(table.cursor(), (0, 1));
    table.keys("G2dd");
    assert_eq!(
        table.text, "d,e,f\na,b,c\ng,h,i\nd,e,f\n",
        "最後の行より先は消せない"
    );
    assert_eq!(table.cursor(), (3, 1), "消した行がなくなったら最後の行へ");
}

#[test]
fn deletes_rows_with_count() {
    let mut table = Harness::new(TABLE);
    table.keys("2dd");
    assert_eq!(table.text, "g,h,i\nj,k,l\n");
    table.keys("u");
    assert_eq!(table.text, TABLE);
    table.keys("d3d");
    assert_eq!(table.text, "j,k,l\n");
    assert_eq!(table.notices(), [Notice::FewerRows(3)]);
    table.keys("2p");
    assert_eq!(
        table.text,
        "j,k,l\na,b,c\nd,e,f\ng,h,i\na,b,c\nd,e,f\ng,h,i\n"
    );
}

#[test]
fn deletes_row_range() {
    let delete = |keys: &str| {
        let mut table = Harness::new(TABLE);
        table.keys("j");
        table.keys(keys);
        table.text
    };
    assert_eq!(delete("dj"), "a,b,c\nj,k,l\n");
    assert_eq!(delete("dk"), "g,h,i\nj,k,l\n");
    assert_eq!(delete("dG"), "a,b,c\n");
    assert_eq!(delete("dgg"), "g,h,i\nj,k,l\n");
    assert_eq!(delete("d4G"), "a,b,c\n");
    assert_eq!(delete("d<Esc>d<Esc>"), TABLE, "Esc で取り消す");
    assert_eq!(delete("dz"), TABLE, "知らないキーで取り消す");
}

#[test]
fn yy_yanks_row() {
    let mut table = Harness::new("\"a,1\",b\nc,d\n");
    table.keys("yyjp");
    assert_eq!(
        table.text, "\"a,1\",b\nc,d\n\"a,1\",b\n",
        "クォートもそのまま"
    );
    assert_eq!(table.notices(), []);
    table.keys("gg3Y");
    assert_eq!(table.notices(), [Notice::RowsYanked(3)]);
    table.keys("P");
    assert_eq!(table.notices().last(), Some(&Notice::MoreRows(3)));
    assert_eq!(table.sheet().row_count(), 6);
}

#[test]
fn yanks_cell_and_overwrites_another_cell() {
    let mut table = Harness::new(TABLE);
    table.keys("ylljp");
    assert_eq!(table.text, "a,b,c\nd,a,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 1));
    // 2 つ並べてヤンク
    table.keys("gg0y2ljP");
    assert_eq!(table.text, "a,b,c\na,b,f\ng,h,i\nj,k,l\n");
    // 消したセルも入る
    table.keys("lxjp");
    assert_eq!(table.text, "a,b,c\na,,f\ng,b,i\nj,k,l\n");
}

#[test]
fn o_adds_row_below_and_shift_o_above_then_edits() {
    let mut table = Harness::new("a,b\nc,d\n");
    table.keys("lo");
    assert_eq!(table.text, "a,b\n,\nc,d\n");
    assert_eq!(table.cursor(), (1, 0), "足した行の先頭");
    assert_eq!(table.draft(), Some(""));
    table.keys("x<Tab>y<Esc>");
    assert_eq!(table.text, "a,b\nx,y\nc,d\n");
    table.keys("Oz<Esc>");
    assert_eq!(table.text, "a,b\nz,\nx,y\nc,d\n");
    assert_eq!(table.cursor(), (1, 0));
    table.keys("Go<Esc>");
    assert_eq!(
        table.text, "a,b\nz,\nx,y\nc,d\n,\n",
        "最後の行の下にも足せる"
    );
    assert_eq!(table.cursor(), (4, 0));
}

#[test]
fn adds_row_to_single_column_table() {
    let mut table = Harness::new("a");
    table.keys("ob<Esc>");
    assert_eq!(table.text, "a\nb\n");
    assert_eq!(table.cursor(), (1, 0));
    let mut table = Harness::new("");
    table.keys("ob<Esc>");
    assert_eq!(table.text, "\nb\n");
}

// MARK: 範囲を選ぶ

#[test]
fn v_selects_range_and_yanks() {
    let mut table = Harness::new(TABLE);
    table.keys("lvjl");
    assert_eq!(table.table.mode(), ModeKind::Visual);
    assert_eq!(table.selection(), Some((0, 1, 1, 2)));
    table.keys("y");
    assert_eq!(table.table.mode(), ModeKind::Normal);
    assert_eq!(table.cursor(), (0, 1), "範囲の左上へ");
    table.keys("jjhp");
    assert_eq!(table.text, "a,b,c\nd,e,f\nb,c,i\ne,f,l\n");
}

#[test]
fn clears_selected_range() {
    let mut table = Harness::new(TABLE);
    table.keys("vjld");
    assert_eq!(table.text, ",,c\n,,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.table.mode(), ModeKind::Normal);
    // 消したものは貼れる
    table.keys("Gp");
    assert_eq!(
        table.text, ",,c\n,,f\ng,h,i\na,b,l\nd,e\n",
        "表からはみ出す分は行を足す"
    );
}

#[test]
fn clears_selected_range_and_starts_editing() {
    let mut table = Harness::new(TABLE);
    table.keys("lvjlc");
    assert_eq!(table.text, "a,,\nd,,\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.draft(), Some(""));
    table.keys("x<Esc>");
    assert_eq!(table.text, "a,x,\nd,,\ng,h,i\nj,k,l\n");
}

#[test]
fn pastes_into_selected_range() {
    let mut table = Harness::new(TABLE);
    // 値が 1 つなら、範囲をその値で埋める
    table.keys("yljvjlp");
    assert_eq!(table.text, "a,b,c\na,a,f\na,a,i\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 0));
    // 行をヤンクして、行を選んで貼ると上書きする
    table.keys("ggyyGVp");
    assert_eq!(table.text, "a,b,c\na,a,f\na,a,i\na,b,c\n");
}

/// Visual の `Y` は、選んだ行をコピーする（表の Normal の `Y` と同じく行の単位。セルを選んでいても、かかる行ごと）。
/// カーソルは `V` で選んで `y` したときと同じく、選んだ行の始めへ（列は保つ）
#[test]
fn visual_capital_y_copies_the_selected_rows() {
    let mut table = Harness::new(TABLE);
    table.keys("lvjY");
    assert_eq!(table.table.mode(), ModeKind::Normal);
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.text, TABLE);
    table.keys("Gp");
    assert_eq!(table.text, "a,b,c\nd,e,f\ng,h,i\nj,k,l\na,b,c\nd,e,f\n");
    // 行を選んでも同じ。3 行から知らせる。読み取り専用でもコピーできる
    let mut table = Harness::new(TABLE);
    table.access = Access::ReadOnly;
    table.keys("jVjjY");
    assert_eq!(table.notices(), [Notice::RowsYanked(3)]);
    assert_eq!(table.cursor(), (1, 0));
    table.access = Access::Editable;
    table.keys("ggP");
    assert_eq!(
        table.text,
        "d,e,f\ng,h,i\nj,k,l\na,b,c\nd,e,f\ng,h,i\nj,k,l\n"
    );
}

#[test]
fn shift_v_selects_rows() {
    let mut table = Harness::new(TABLE);
    table.keys("jlVj");
    assert_eq!(table.table.mode(), ModeKind::VisualLine);
    assert_eq!(table.selection(), Some((1, 0, 2, 2)));
    table.keys("d");
    assert_eq!(table.text, "a,b,c\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("ggVjyGp");
    assert_eq!(table.text, "a,b,c\nj,k,l\na,b,c\nj,k,l\n");
}

#[test]
fn switches_selection_kind_and_same_key_cancels() {
    let mut table = Harness::new(TABLE);
    table.keys("vjV");
    assert_eq!(table.table.mode(), ModeKind::VisualLine);
    assert_eq!(table.selection(), Some((0, 0, 1, 2)));
    table.keys("v");
    assert_eq!(table.table.mode(), ModeKind::Visual);
    assert_eq!(table.selection(), Some((0, 0, 1, 0)));
    table.keys("v");
    assert_eq!(table.table.mode(), ModeKind::Normal);
    assert_eq!(table.selection(), None);
    table.keys("<C-v>l<Esc>");
    assert_eq!(table.selection(), None);
    assert_eq!(table.cursor(), (1, 1));
}

#[test]
fn swaps_selection_anchor_and_cursor() {
    let mut table = Harness::new(TABLE);
    table.keys("lvjlo");
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.selection(), Some((0, 1, 1, 2)));
    table.keys("h");
    assert_eq!(table.selection(), Some((0, 0, 1, 2)));
}

#[test]
fn shift_arrows_select_range() {
    let mut table = Harness::new(TABLE);
    table.keys("<S-Right><S-Down>");
    assert_eq!(table.selection(), Some((0, 0, 1, 1)));
    // Vim では、選んだまま動かせる
    table.keys("l");
    assert_eq!(table.selection(), Some((0, 0, 1, 2)));
}

// MARK: 検索・元に戻す・コマンドライン

#[test]
fn requests_undo_redo_and_follows_changed_cell() {
    let mut table = Harness::new(TABLE);
    table.keys("jlsx<Esc>gg0");
    assert_eq!(table.cursor(), (0, 0));
    table.keys("u");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (1, 1));
    table.keys("gg<C-r>");
    assert_eq!(table.text, "a,b,c\nd,x,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 1));
}

#[test]
fn requests_search_and_command_line() {
    let mut table = Harness::new(TABLE);
    table.keys("/nN:");
    assert_eq!(
        table.log,
        [
            TableEffect::Find(FindRequest::Open),
            TableEffect::Find(FindRequest::Next),
            TableEffect::Find(FindRequest::Previous),
            TableEffect::OpenCommandLine,
        ]
    );
}

#[test]
fn shows_pending_keys() {
    let mut table = Harness::new(TABLE);
    table.keys("2d");
    assert_eq!(table.table.pending_keys(), "2d");
    table.keys("3");
    assert_eq!(table.table.pending_keys(), "2d3");
    table.keys("<Esc>");
    assert_eq!(table.table.pending_keys(), "");
    table.keys("5g");
    assert_eq!(table.table.pending_keys(), "5g");
    table.keys("<Esc>\"a2di");
    assert_eq!(
        table.table.pending_keys(),
        "2\"adi",
        "テキストの Vim と同じ書き方"
    );
}

// MARK: 編集できないとき

#[test]
fn read_only_does_not_edit() {
    let mut table = Harness::new(TABLE);
    table.access = Access::ReadOnly;
    table.keys("ixddp<Del>o");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.editor, None);
    assert!(
        table
            .notices()
            .iter()
            .all(|notice| *notice == Notice::ReadOnly)
    );
    assert_eq!(table.notices().len(), 6);
    // 動く・選ぶ・ヤンクはできる
    table.keys("jvly");
    assert_eq!(table.cursor(), (1, 0));
    table.send(TableEvent::Copy);
    assert_eq!(table.clipboard.as_deref(), Some("d"));
}

#[test]
fn unclosed_quote_does_not_edit() {
    let text = "a,\"open\nb,c";
    let mut table = Harness::new(text);
    table.keys("sdd");
    assert_eq!(table.text, text);
    assert_eq!(
        table.notices(),
        [Notice::UnclosedQuote, Notice::UnclosedQuote]
    );
}

/// 読み取り専用では、切り取り・貼り付け・メニューの操作も何もしない
#[test]
fn read_only_ignores_cut_paste_and_menu_actions() {
    let mut table = Harness::new(TABLE);
    table.access = Access::ReadOnly;
    table.send(TableEvent::Cut);
    table.send(TableEvent::Paste("x".into()));
    table.send(TableEvent::Do(TableCommand::DeleteRows));
    assert_eq!(table.text, TABLE);
}

/// 書いているセルをもう一度ダブルクリックしても、書いたものはそのまま
#[test]
fn double_clicking_the_cell_being_edited_keeps_the_draft() {
    let mut table = Harness::new(TABLE);
    table.keys("jlax");
    table.send(TableEvent::DoubleClicked(CellPos::new(1, 1)));
    assert_eq!(table.draft(), Some("ex"));
    assert_eq!(table.text, TABLE);
}

/// 2 行までのヤンク・貼り付けは知らせない（3 行から。Vim の 'report' と同じ）
#[test]
fn two_rows_are_not_reported() {
    let mut table = Harness::new(TABLE);
    table.keys("2yy");
    assert_eq!(table.notices(), []);
    table.keys("yy2p");
    assert_eq!(table.notices(), []);
}

/// `d$` `D` は行末まで、ほかのオペレータのあとの `c` は何もしない
#[test]
fn clears_to_the_end_of_the_row() {
    let mut table = Harness::new("a,b,c\n");
    table.keys("ld$");
    assert_eq!(table.text, "a,,\n");
    let mut table = Harness::new("a,b,c\n");
    table.keys("D");
    assert_eq!(table.text, ",,\n");
    let mut table = Harness::new("a,b,c\n");
    table.keys("dc");
    assert_eq!(table.text, "a,b,c\n");
}

/// Normal の `|` は回数の列へ動く（`5|` は E 列）。回数がなければ A 列、表より右なら右の端の列
#[test]
fn bar_moves_to_the_column_of_the_count() {
    let mut table = Harness::new("a,b,c,d,e,f\n");
    table.keys("5|");
    assert_eq!(table.cursor(), (0, 4));
    table.keys("20|");
    assert_eq!(table.cursor(), (0, 5));
}

/// 回数のない `|` は A 列へ動く
#[test]
fn bar_without_a_count_moves_to_column_a() {
    let mut table = Harness::new("a,b,c,d,e,f\n");
    table.keys("$|");
    assert_eq!(table.cursor(), (0, 0));
}

/// Visual の `|` は、選択の端を回数の列へ動かす
#[test]
fn bar_in_visual_moves_the_end_of_the_selection() {
    let mut table = Harness::new("a,b,c,d,e,f\ng,h,i,j,k,l\n");
    table.keys("lvj4|");
    assert_eq!(table.selection(), Some((0, 1, 1, 3)));
    table.keys("|");
    assert_eq!(table.selection(), Some((0, 0, 1, 1)));
}

/// オペレータのあとの `|` は、テキストと同じく、カーソルと回数の列の間のセルに当てる。右へなら回数の列を、
/// 左へならカーソルのセルを含まない。カーソルは範囲の左の端へ
#[test]
fn bar_after_an_operator_spans_up_to_the_column() {
    let mut table = Harness::new("a,b,c,d,e,f\n");
    table.keys("ld5|");
    assert_eq!(table.text, "a,,,,e,f\n");
    assert_eq!(table.cursor(), (0, 1));
    let mut table = Harness::new("a,b,c,d,e,f\n");
    table.keys("$d3|");
    assert_eq!(table.text, "a,b,,,,f\n");
    assert_eq!(table.cursor(), (0, 2));
    let mut table = Harness::new("a,b,c,d,e,f\ng,h,i,j,k,l\n");
    table.keys("y3|jp");
    assert_eq!(table.text, "a,b,c,d,e,f\na,b,i,j,k,l\n");
}

/// 回数のない `|` をオペレータのあとに打つと A 列まで。カーソルが A 列なら範囲は空で、テキストの Vim と同じく
/// `d` `y` は何もせず、`c` はそのセルを先頭から書き始める
#[test]
fn bar_without_a_count_after_an_operator_reaches_column_a() {
    let mut table = Harness::new("a,b,c\n");
    table.keys("$d|");
    assert_eq!(table.text, ",,c\n");
    assert_eq!(table.cursor(), (0, 0));
    let mut table = Harness::new("a,b,c\n");
    table.keys("d|y|");
    assert_eq!(table.text, "a,b,c\n");
    assert_eq!(table.table.pending_keys(), "");
    assert_eq!(table.editor, None);
    table.keys("c|");
    assert_eq!(table.editor, Some(("a".to_string(), 0)));
    assert_eq!(table.text, "a,b,c\n");
}

/// 設定を変えたら、入力途中のキーは捨てる
#[test]
fn changing_settings_clears_pending_keys() {
    let mut table = Harness::new(TABLE);
    table.keys("d");
    table.table.set_settings(Settings::default());
    table.keys("j");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (1, 0));
}

/// 行の数の知らせは、テキストの Vim の `3 lines yanked` などと同じく、日本語の表示でも英語のまま出す
#[test]
fn notices_read_in_english() {
    assert!(Notice::ReadOnly.is_error());
    assert!(Notice::UnclosedQuote.is_error());
    assert!(!Notice::RowsYanked(3).is_error());
    assert_eq!(Notice::FewerRows(3).to_string(), "3 fewer rows");
    assert_eq!(Reaction::PassThrough.effects(), []);
    assert_eq!(
        Reaction::Handled(vec![TableEffect::CloseCellEditor]).effects(),
        [TableEffect::CloseCellEditor]
    );
}

// MARK: テキストの Vim と同じキーの割り当て（タブ・キーガイド・差し替え）

/// タブの頼みだけを取り出す
fn tab_requests(table: &mut Harness) -> Vec<TabRequest> {
    mem::take(&mut table.log)
        .into_iter()
        .filter_map(|effect| match effect {
            TableEffect::Tabs(request) => Some(request),
            _ => None,
        })
        .collect()
}

/// `gt` は次のタブ（`{N}gt` は N 番目）、`gT` は前のタブ（`{N}gT` は N 個前）を頼む。テキストの Vim と同じ。
/// 表は変わらない。Visual では選択をやめてから頼み（カーソルは動かした先のまま）、オペレータのあとでは効かない
/// （打ちかけを捨てるだけ）
#[test]
fn gt_and_capital_gt_ask_for_the_next_and_previous_tab() {
    let mut table = Harness::new(TABLE);
    table.keys("jlgt");
    assert_eq!(tab_requests(&mut table), [TabRequest::Next]);
    table.keys("gT");
    assert_eq!(tab_requests(&mut table), [TabRequest::Previous]);
    table.keys("3gt");
    assert_eq!(tab_requests(&mut table), [TabRequest::Go(2)]);
    table.keys("2gT");
    assert_eq!(
        tab_requests(&mut table),
        [TabRequest::Previous, TabRequest::Previous]
    );
    assert_eq!(table.cursor(), (1, 1));
    assert_eq!(table.table.pending_keys(), "");
    table.keys("vjgt");
    assert_eq!(tab_requests(&mut table), [TabRequest::Next]);
    assert_eq!(table.table.mode(), ModeKind::Normal);
    assert_eq!(table.selection(), None);
    assert_eq!(table.cursor(), (2, 1));
    table.keys("Vk2gT");
    assert_eq!(
        tab_requests(&mut table),
        [TabRequest::Previous, TabRequest::Previous]
    );
    assert_eq!(table.table.mode(), ModeKind::Normal);
    assert_eq!(table.cursor(), (1, 1));
    table.keys("dgtj");
    assert_eq!(tab_requests(&mut table), []);
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (2, 1));
}

/// `gt` `gT` でない入口（Ctrl-Tab・タブバー・パレットなど）でほかのタブへ移ったら、`gt` と同じく選択をやめる
/// （カーソルは動かした先のまま、打ちかけのキーも捨てる）。どの形の選択でも同じで、表もタブの並びも変えない。
/// Normal では何もしない
#[test]
fn leaving_the_tab_ends_the_selection_as_gt_does() {
    let mut table = Harness::new(TABLE);
    let leave = |table: &mut Harness| {
        assert!(table.send(TableEvent::TabLeft));
        assert_eq!(table.table.mode(), ModeKind::Normal);
        assert_eq!(table.selection(), None);
        assert_eq!(table.table.pending_keys(), "");
        assert_eq!(tab_requests(table), []);
        assert_eq!(table.text, TABLE);
    };
    table.keys("jlvj2");
    assert_eq!(table.table.mode(), ModeKind::Visual);
    assert_eq!(table.table.pending_keys(), "2");
    leave(&mut table);
    assert_eq!(table.cursor(), (2, 1));
    table.keys("Vk");
    assert_eq!(table.table.mode(), ModeKind::VisualLine);
    leave(&mut table);
    assert_eq!(table.cursor(), (1, 1));
    table.send(TableEvent::ColumnPressed {
        column: 2,
        extend: false,
    });
    assert_eq!(table.table.mode(), ModeKind::VisualBlock);
    leave(&mut table);
    assert_eq!(table.cursor(), (1, 2));
    table.send(TableEvent::SelectAll);
    assert_eq!(table.selection(), Some((0, 0, 3, 2)));
    leave(&mut table);
    assert_eq!(table.cursor(), (1, 2));
    // Normal では何もしない（カーソルもそのまま）
    leave(&mut table);
    assert_eq!(table.cursor(), (1, 2));
    // 離れたあとも、そのまま使える（`j` は選択を広げずに動くだけ）
    table.keys("j");
    assert_eq!(table.cursor(), (2, 2));
    assert_eq!(table.selection(), None);
}

/// Vim を使わないときは、タブを離れても選択を残す（テキストで Vim を使わないときと同じ）
#[test]
fn leaving_the_tab_keeps_the_selection_without_vim() {
    let mut table = Harness::plain(TABLE);
    table.keys("<Down><S-Down><S-Right>");
    assert_eq!(table.selection(), Some((1, 0, 2, 1)));
    assert!(table.send(TableEvent::TabLeft));
    assert_eq!(table.selection(), Some((1, 0, 2, 1)));
    assert_eq!(table.cursor(), (2, 1));
}

/// `]b` `[b` は回数分だけ次 / 前のタブ、`]B` `[B` は最後 / 最初のタブ（回数があればその番号のタブ）を頼む。
/// テキストの Vim と同じ。`]` `[` のあとのほかのキー（`]c` `]<Space>`）と、Visual・オペレータのあとでは、`g` のあとと
/// 同じく次のキーごと捨てる
#[test]
fn brackets_ask_for_tabs_as_in_the_text() {
    let mut table = Harness::new(TABLE);
    table.keys("jl]b");
    assert_eq!(tab_requests(&mut table), [TabRequest::Next]);
    table.keys("2]b");
    assert_eq!(
        tab_requests(&mut table),
        [TabRequest::Next, TabRequest::Next]
    );
    table.keys("[b");
    assert_eq!(tab_requests(&mut table), [TabRequest::Previous]);
    table.keys("]B[B3[B");
    assert_eq!(
        tab_requests(&mut table),
        [TabRequest::Last, TabRequest::Go(0), TabRequest::Go(2)]
    );
    assert_eq!(table.table.pending_keys(), "");
    table.keys("]c] [ ");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (1, 1));
    table.keys("v]b");
    assert_eq!(tab_requests(&mut table), []);
    assert_eq!(table.table.mode(), ModeKind::Visual);
    table.keys("<Esc>d]bj");
    assert_eq!(tab_requests(&mut table), []);
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (2, 1));
    table.keys("]");
    assert_eq!(guide_keys(&table), ["b", "B"]);
}

/// `Ctrl-^` は前にいたタブ（回数があればその番号のタブ）を頼む。テキストの Vim と同じ。表のほかの Ctrl のキーと
/// 同じく、Visual でも効く（テキストの Vim は Normal だけ）。オペレータのあとでは、オペレータごと捨てる
#[test]
fn ctrl_caret_asks_for_the_tab_you_came_from() {
    let mut table = Harness::new(TABLE);
    table.keys("jl<C-^>");
    assert_eq!(tab_requests(&mut table), [TabRequest::Alternate]);
    table.keys("3<C-^>");
    assert_eq!(tab_requests(&mut table), [TabRequest::Go(2)]);
    assert_eq!(table.table.pending_keys(), "");
    table.keys("v<C-^>");
    assert_eq!(tab_requests(&mut table), [TabRequest::Alternate]);
    table.keys("<Esc>d<C-^>j");
    assert_eq!(tab_requests(&mut table), []);
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (2, 1));
}

/// `g` のあとの数字は受け付けず、打ちかけ（回数・オペレータも）を捨てる。Vim と同じく `g3` は効かないので、
/// `g3t` は何もしない（回数は `3gt` のように `g` の前に打つ）
#[test]
fn a_digit_after_g_drops_the_pending_keys() {
    let mut table = Harness::new(TABLE);
    table.keys("jlg3t");
    assert_eq!(tab_requests(&mut table), []);
    // `t` は 1 文字待ち（次の 1 文字を捨てる）
    assert_eq!(table.table.pending_keys(), "t");
    table.keys("<Esc>");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("2g0gt");
    assert_eq!(tab_requests(&mut table), [TabRequest::Next]);
    table.keys("dg3j");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (2, 1), "捨てたあとの j は動くだけ");
    table.keys("vg2gg");
    assert_eq!(table.selection(), Some((0, 1, 2, 1)), "g2 を捨てて gg");
    table.keys("<Esc>g3");
    assert_eq!(table.table.pending_keys(), "");
}

/// キーガイドの行のキー（`( ) b` のように空白で区切る）
fn guide_keys(table: &Harness) -> Vec<String> {
    let guide = table.table.key_guide();
    guide.map_or_else(Vec::new, |guide| {
        guide
            .entries
            .iter()
            .map(|entry| entry.keys.to_string())
            .collect()
    })
}

/// `g` のあとのキーガイドは、表で受け付けるキーだけ（本文の Vim の `gu` `gj` などは出さない）
#[test]
fn g_hints_list_only_the_keys_the_table_takes() {
    let cases = [
        ("g", vec!["g", "t", "T"]),
        ("2g", vec!["g", "t", "T"]),
        ("vg", vec!["g", "t", "T"]),
        ("Vg", vec!["g", "t", "T"]),
        ("dg", vec!["g"]),
        ("yg", vec!["g"]),
        ("cg", vec!["g"]),
    ];
    for (keys, listed) in cases {
        let mut table = Harness::new(TABLE);
        table.keys(keys);
        assert_eq!(guide_keys(&table), listed, "{keys}");
    }
    // キーガイドの説明は本文の Vim と同じ文
    let mut table = Harness::new(TABLE);
    table.keys("g");
    let entries = table.table.key_guide().map(|guide| guide.entries);
    let descriptions: Vec<&str> = entries
        .iter()
        .flatten()
        .map(|entry| entry.description)
        .collect();
    assert_eq!(
        descriptions,
        [
            "Go to the first line (with a count, that line)",
            "Next tab",
            "Previous tab"
        ]
    );
}

/// 待っていないとき（回数だけ・書いている途中）と、続くどのキーも表で受けないとき（`z` `Z` `gu`・オペレータの
/// あとの `]` `i` `f` `v`）は、キーガイドを出さない
#[test]
fn hints_are_only_while_waiting() {
    for keys in [
        "", "2", "v", "i", "z", "Z", "gu", ">", "v]", "dz", "d]", "di", "df", "dv",
    ] {
        let mut table = Harness::new(TABLE);
        table.keys(keys);
        assert_eq!(table.table.key_guide(), None, "{keys:?}");
    }
}

/// オペレータ（`d` `y` `c`）のあとも本文と同じくキーガイドを出す。中身は割り当ての表を表の言葉に読み替えたもの:
/// 同じオペレータを重ねるキーが先頭、ほかは表の順で、同じ説明のキーは 1 行にまとめる
#[test]
fn operator_hints_come_from_the_table_reading() {
    let rest = [
        ("l w W e E", "The cell (with a count, more to the right)"),
        ("k", "This row and the previous"),
        ("j", "This row and the next"),
        ("$", "To the end of the row"),
        ("G", "To the last row"),
        ("|", "To the column of the count (not the rightmost cell)"),
        ("g", "More commands follow"),
    ];
    let cases = [
        ("d", ("d", "The whole row")),
        ("2d3", ("d", "The whole row")),
        ("y", ("y", "The whole row")),
        ("c", ("c", "The cell")),
    ];
    for (keys, doubled) in cases {
        let mut table = Harness::new(TABLE);
        table.keys(keys);
        let guide = table.table.key_guide().expect("キーガイド");
        let entries: Vec<(&str, &str)> = guide
            .entries
            .iter()
            .map(|entry| (entry.keys.as_ref(), entry.description))
            .collect();
        assert_eq!(entries, [[doubled].as_slice(), &rest].concat(), "{keys}");
        assert_eq!(guide.note, None, "表で受け付けるキーを出し切る");
    }
}

/// オペレータのあとのキーガイドに出るキーは受け付け、出ない ASCII の 1 文字は受け付けない。数字（回数）と、続きの
/// キーを待っても表で受けるものがないキー（`]` `[` `z`、1 文字待ちの `f` `F` `t` `T` `'` `` ` ``、テキスト
/// オブジェクトの `i` `a`、範囲の形を決める `v` `V`）だけは、受け付けるが出さない。
/// 回数を前に置く形は `3d` で見る（`2d|` は始めのカーソルの列（B）までで範囲が空になり、テキストの Vim と同じく
/// 何も変えないので、受け付けないのと見分けられない）
#[test]
fn operator_hints_match_the_keys_the_table_takes() {
    for prefix in ["d", "3d", "y", "c"] {
        let mut table = Harness::new(TABLE);
        table.keys(prefix);
        let mut listed: Vec<char> = guide_keys(&table)
            .concat()
            .chars()
            .filter(|ch| *ch != ' ')
            .chain('1'..='9')
            .chain(['[', ']', 'z', 'i', 'a', 'v', 'V'])
            .chain(['f', 'F', 't', 'T', '\'', '`'])
            .collect();
        listed.sort_unstable();
        let accepted: String = (' '..='~')
            .filter(|&ch| table_accepts(prefix, ch))
            .collect();
        assert_eq!(accepted, String::from_iter(listed), "{prefix} のあと");
    }
}

/// 基本のキーの一覧（F1・`<Leader>?`）は、表で効くキーを段に分けて並べる（割り当ての表を表の言葉に読み替えて引く）。
/// `<Leader>` の段は設定から。セルを書いている途中は出さない
#[test]
fn the_overview_lists_the_keys_the_table_takes() {
    let table = with_leader(' ');
    let guide = table.table.key_guide_overview().expect("一覧");
    let sections: Vec<Vec<String>> = guide
        .sections
        .iter()
        .map(|section| {
            let keys = section.entries.iter().map(|entry| entry.keys.to_string());
            keys.collect()
        })
        .collect();
    let expected: [&[&str]; 4] = [
        &["h j k l", "w b", "0 $", "gg G", "Ctrl-D Ctrl-U"],
        &["i a", "o O", "d c y", "x", "p P", "u Ctrl-R"],
        &["v V", "/", "n N", ":"],
        &["Space f"],
    ];
    assert_eq!(
        sections,
        expected.map(|keys| keys.iter().map(ToString::to_string).collect::<Vec<_>>())
    );
    let mut table = Harness::new(TABLE);
    table.keys("i");
    assert_eq!(table.table.key_guide_overview(), None);
}

/// 待ち `prefix` のあとで `ch` を打つと受け付けるか。受け付けないとは、打ちかけを捨てるだけで何も変わらないこと
/// （テキスト・カーソル・モード・選択・入力欄・レジスタ・画面への頼み・クリップボードが同じ）。
/// 左上のセルを消して（`p` が貼れ、`u` が戻せるように）、3 行目の真ん中（`2gg` も動くように）から始める
fn table_accepts(prefix: &str, ch: char) -> bool {
    let mut table = Harness::new(TABLE);
    table.keys("xjjl");
    table.keys(prefix);
    let observe = |table: &Harness| {
        (
            table.text.clone(),
            table.cursor(),
            table.table.mode(),
            table.selection(),
            table.editor.clone(),
            table.table.register.clone(),
            table.log.clone(),
            table.clipboard.clone(),
        )
    };
    let before = observe(&table);
    table.keys(&ch.to_string());
    let rejected = table.table.pending_keys().is_empty() && observe(&table) == before;
    !rejected
}

/// キーガイドに出るキーは受け付け、出ない ASCII の 1 文字は受け付けない（本文の Vim のキーガイドのテストと同じ考え方）。
/// 数字も受け付けない（`g` のあとの数字は打ちかけを捨てる。Vim と同じく `g3` は効かない）。Normal の `gu` `gU` `g~`
/// `g?` `gc` は、続くモーションまでまとめて捨てるために待つだけなので、出さない
#[test]
fn g_hints_match_the_keys_the_table_takes() {
    for prefix in ["g", "2g", "vg", "Vg", "dg", "2dg", "yg", "cg"] {
        let mut table = Harness::new(TABLE);
        table.keys(prefix);
        let waits = if matches!(prefix, "g" | "2g") {
            "uU~?c"
        } else {
            ""
        };
        let mut listed: Vec<char> = guide_keys(&table).concat().chars().collect();
        listed.extend(waits.chars());
        listed.sort_unstable();
        let accepted: String = (' '..='~')
            .filter(|&ch| table_accepts(prefix, ch))
            .collect();
        assert_eq!(accepted, String::from_iter(listed), "{prefix} のあと");
    }
}

/// 前置きなしの ASCII の 1 文字のうち、表が受け付けるもの（テキストの割り当てを読み替えた結果と、続きのキーまで
/// まとめて捨てるために待つキー）。読み替えで受け付けるキーが増えたり減ったりしたら、ここで分かる
#[test]
fn keys_the_table_takes_from_the_text_bindings() {
    let cases = [
        (
            "",
            "\"$'/0123456789:<>?@ABCDEFGINOPSTVWYZ[]^`abcdefghijklmnopqrstuvwxyz|",
        ),
        (
            "vk",
            "\"$'/0123456789:?@BCDEFGNOPSTVWXY[]^`abcdefghijklmnopqrstvwxyz|",
        ),
        (
            "Vk",
            "\"$'/0123456789:?@BCDEFGNOPSTVWXY[]^`abcdefghijklmnopqrstvwxyz|",
        ),
        ("d", "$'123456789EFGTVW[]`adefgijkltvwz|"),
        ("y", "$'123456789EFGTVW[]`aefgijkltvwyz|"),
        ("c", "$'123456789EFGTVW[]`acefgijkltvwz|"),
    ];
    for (prefix, taken) in cases {
        let accepted: String = (' '..='~')
            .filter(|&ch| table_accepts(prefix, ch))
            .collect();
        assert_eq!(accepted, taken, "{prefix:?} のあと");
    }
}

/// 読み替えると今の表と違ってしまうので、表の側で動きを保っているキー: 空白は何もしない（テキストでは右へ）、
/// Visual の `R` は何もしない（テキストでは選んだ行全体を書き換える）、Visual の `O` は `o` と同じく両端を入れ替える
/// （テキストの表では矩形だけのキー）
#[test]
fn keys_kept_unlike_the_text_vim() {
    for prefix in ["", "v", "d", "2"] {
        let mut table = Harness::new(TABLE);
        table.keys(prefix);
        let mode = table.table.mode();
        table.keys(" ");
        assert_eq!(table.cursor(), (0, 0), "{prefix:?}");
        assert_eq!(table.table.mode(), mode, "{prefix:?}");
        assert_eq!(table.table.pending_keys(), "", "{prefix:?}");
        assert_eq!(table.text, TABLE);
    }
    let mut table = Harness::new(TABLE);
    table.keys("vjlR");
    assert_eq!(table.selection(), Some((0, 0, 1, 1)));
    assert_eq!(table.text, TABLE);
    assert_eq!(table.editor, None);
    table.keys("<Esc>Gp");
    assert_eq!(table.text, TABLE, "ヤンクしていない");
    let mut table = Harness::new(TABLE);
    table.keys("lvjlO");
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.selection(), Some((0, 1, 1, 2)));
    table.keys("h");
    assert_eq!(table.selection(), Some((0, 0, 1, 2)));
}

/// 表ではマクロを記録できない: Normal でも Visual でも、`q` は次の 1 文字（レジスタ）を待って捨て、記録できないと
/// 知らせる（`qa` の `a` でセルを書き始めない）。待っている間はステータスバーに `q` を出す。捨てたあとのキーは、
/// ふつうに効く
#[test]
fn q_refuses_to_record_a_macro_and_drops_the_register() {
    for prefix in ["", "vj"] {
        let mut table = Harness::new(TABLE);
        table.keys(prefix);
        let mode = table.table.mode();
        let selection = table.selection();
        table.keys("q");
        assert_eq!(table.table.pending_keys(), "q", "{prefix:?}");
        assert_eq!(table.notices(), [], "{prefix:?}");
        table.keys("a");
        assert_eq!(table.notices(), [Notice::NoMacroRecording], "{prefix:?}");
        assert_eq!(table.editor, None, "{prefix:?}");
        assert_eq!(table.table.pending_keys(), "", "{prefix:?}");
        assert_eq!(table.table.mode(), mode, "{prefix:?}");
        assert_eq!(table.selection(), selection, "{prefix:?}");
        assert_eq!(table.text, TABLE, "{prefix:?}");
        table.keys("<Esc>a");
        assert!(table.editor.is_some(), "{prefix:?}");
    }
    // Esc で待つのをやめる（知らせない）
    let mut table = Harness::new(TABLE);
    table.keys("q<Esc>");
    assert_eq!(table.table.pending_keys(), "");
    assert_eq!(table.notices(), []);
    table.keys("a");
    assert!(table.editor.is_some());
}

/// テキストの Vim で次の 1 文字を待つキー `key` を、`prefix` のあとで打つ: 表では受けて、次の 1 文字も捨てる
/// （`ra` `@a` の `a` でセルを書き始めない）。待っている間はステータスバーにそのキーを出し、捨てたときに `told` を
/// 知らせる。モード・カーソル・選択・本文は変えず、捨てたあとのキーはふつうに効く
fn drops_the_next_key(prefix: &str, key: &str, told: &[Notice]) {
    drops_the_next_key_showing(prefix, key, key, told);
}

/// [`drops_the_next_key`] の、待っている間に出す打ちかけが `key` だけでないもの（`df`）
fn drops_the_next_key_showing(prefix: &str, key: &str, shown: &str, told: &[Notice]) {
    let mut table = Harness::new(TABLE);
    table.keys(prefix);
    let mode = table.table.mode();
    let cursor = table.cursor();
    let selection = table.selection();
    table.keys(key);
    assert_eq!(table.table.pending_keys(), shown);
    assert_eq!(table.notices(), []);
    table.keys("a");
    assert_eq!(table.notices(), told);
    assert_eq!(table.editor, None);
    assert_eq!(table.table.pending_keys(), "");
    assert_eq!(table.table.mode(), mode);
    assert_eq!(table.cursor(), cursor);
    assert_eq!(table.selection(), selection);
    assert_eq!(table.text, TABLE);
    table.keys("<Esc>a");
    assert!(table.editor.is_some());
}

/// 表ではマクロを再生できない（`q` と同じく、キーを打ち直す再生がない）ので、`@` は知らせる
#[test]
fn at_drops_the_register_and_says_macros_cannot_be_played() {
    drops_the_next_key("", "@", &[Notice::NoMacroPlaying]);
}

#[test]
fn at_in_visual_drops_the_register_and_says_macros_cannot_be_played() {
    drops_the_next_key("vj", "@", &[Notice::NoMacroPlaying]);
}

/// 表のレジスタは 1 つなので、`"` で選ぶレジスタは使わない（知らせない。続く `y` `p` は表のレジスタを使う）。
/// `"a` の `a` でセルを書き始めない
#[test]
fn a_register_name_does_not_start_editing() {
    let mut table = Harness::new(TABLE);
    table.keys("\"a");
    assert_eq!(table.table.pending_keys(), "\"a");
    assert_eq!(table.editor, None);
    assert_eq!(table.notices(), []);
}

#[test]
fn a_register_name_before_a_put_is_ignored() {
    let mut table = Harness::new(TABLE);
    table.keys("yyj\"ap");
    assert_eq!(table.text, "a,b,c\nd,e,f\na,b,c\ng,h,i\nj,k,l\n");
}

#[test]
fn a_register_name_before_a_yank_is_ignored() {
    let mut table = Harness::new(TABLE);
    table.keys("\"ayyjp");
    assert_eq!(table.text, "a,b,c\nd,e,f\na,b,c\ng,h,i\nj,k,l\n");
}

/// 表には印がないので、`m` `'` `` ` `` の印の名前は捨てる（知らせない）
#[test]
fn m_drops_the_mark() {
    drops_the_next_key("", "m", &[]);
}

#[test]
fn quote_drops_the_mark() {
    drops_the_next_key("", "'", &[]);
}

#[test]
fn backtick_drops_the_mark() {
    drops_the_next_key("", "`", &[]);
}

/// 表ではセルの中の文字を探さない・置き換えないので、`f` `F` `t` `T` `r` の文字は捨てる（知らせない）
#[test]
fn f_drops_the_character() {
    drops_the_next_key("", "f", &[]);
}

#[test]
fn capital_f_drops_the_character() {
    drops_the_next_key("", "F", &[]);
}

#[test]
fn t_drops_the_character() {
    drops_the_next_key("", "t", &[]);
}

#[test]
fn capital_t_drops_the_character() {
    drops_the_next_key("", "T", &[]);
}

#[test]
fn r_drops_the_character() {
    drops_the_next_key("", "r", &[]);
}

#[test]
fn r_in_visual_drops_the_character() {
    drops_the_next_key("vj", "r", &[]);
}

/// オペレータのあとの `f` `'` も、オペレータを捨てて次の 1 文字を捨てる（`dfa` の `a` でセルを書き始めない）
#[test]
fn f_after_an_operator_drops_the_operator_and_the_character() {
    drops_the_next_key_showing("d", "f", "df", &[]);
}

#[test]
fn quote_after_an_operator_drops_the_operator_and_the_mark() {
    drops_the_next_key_showing("y", "'", "y'", &[]);
}

/// 表にないキーは、テキストの Vim と同じ区切りでまとめて受けて、何もしない。`prefix` のあとで `keys` を打っても何も
/// 変わらず、打ちかけも残らない
fn does_nothing(prefix: &str, keys: &str) {
    let mut table = Harness::new(TABLE);
    table.keys(prefix);
    let observe = |table: &Harness| {
        (
            table.text.clone(),
            table.cursor(),
            table.table.mode(),
            table.selection(),
            table.editor.clone(),
            table.table.register.clone(),
            table.log.clone(),
            table.table.pending_keys(),
        )
    };
    let before = observe(&table);
    table.keys(keys);
    assert_eq!(observe(&table), before);
}

#[test]
fn z_and_the_next_key_are_dropped_together() {
    does_nothing("jl", "zo");
}

#[test]
fn an_operator_with_an_inner_object_is_dropped_together() {
    does_nothing("jl", "diw");
}

#[test]
fn a_change_with_an_inner_object_is_dropped_together() {
    does_nothing("jl", "ciw");
}

#[test]
fn an_operator_with_an_outer_object_is_dropped_together() {
    does_nothing("jl", "daw");
}

#[test]
fn an_object_in_visual_is_dropped_together() {
    does_nothing("jlv", "iw");
}

#[test]
fn an_operator_the_table_lacks_is_dropped_with_its_motion() {
    does_nothing("jl", "guw");
}

#[test]
fn an_indent_is_dropped_together() {
    does_nothing("jl", ">>");
}

/// 範囲の形を決める `v` は表にないので、続くモーションごと捨てる
#[test]
fn a_forced_motion_is_dropped_together() {
    does_nothing("jl", "dvj");
}

/// オペレータのあとの Ctrl のキーは、テキストの Vim と同じくオペレータごと捨てる
#[test]
fn ctrl_d_after_an_operator_is_dropped_with_it() {
    does_nothing("jl", "d<C-d>");
}

#[test]
fn ctrl_d_after_g_is_dropped_with_it() {
    does_nothing("jl", "g<C-d>");
}

/// `d` のあとの `Ctrl-R` は、テキストと同じく、オペレータを捨ててやり直す
#[test]
fn ctrl_r_after_an_operator_redoes() {
    let mut table = Harness::new(TABLE);
    table.keys("xud<C-r>");
    assert_eq!(table.text, ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.table.pending_keys(), "");
}

/// Visual の `Ctrl-R` は、Normal と同じくやり直す（テキストの Vim では効かない）
#[test]
fn ctrl_r_in_visual_redoes() {
    let mut table = Harness::new(TABLE);
    table.keys("xuv<C-r>");
    assert_eq!(table.text, ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 表が受けない Ctrl のキー（テキストの `Ctrl-A` や、テキストで別のキーの別名の `Ctrl-N`）は、アプリに任せる
#[test]
fn ctrl_keys_the_table_lacks_are_left_to_app_shortcuts() {
    let mut table = Harness::new(TABLE);
    for ch in ['a', 'c', 'h', 'm', 'n', 'o'] {
        let input = KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at: Millis(0),
        };
        assert!(!table.send(TableEvent::Key(input)), "Ctrl-{ch}");
    }
    assert_eq!(table.cursor(), (0, 0));
}

/// 矢印は、打ちかけのオペレータを取り消してから動く（`dj` にはならない）
#[test]
fn an_arrow_after_an_operator_cancels_it_and_moves() {
    let mut table = Harness::new(TABLE);
    table.keys("d<Down>");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (1, 0));
    assert_eq!(table.table.pending_keys(), "");
}

/// オペレータを取り消した矢印は、オペレータの前の回数を使わない
#[test]
fn an_arrow_ignores_the_count_before_an_operator() {
    let mut table = Harness::new(TABLE);
    table.keys("2d<Down>");
    assert_eq!(table.cursor(), (1, 0));
    assert_eq!(table.text, TABLE);
}

/// オペレータのあとに打った回数だけを使い、前の回数とは掛けない
#[test]
fn an_arrow_takes_only_the_count_after_an_operator() {
    let mut table = Harness::new("a\nb\nc\nd\ne\nf\ng\nh\n");
    table.keys("2d3<Down>");
    assert_eq!(table.cursor(), (3, 0));
    assert_eq!(table.table.pending_keys(), "");
}

#[test]
fn an_arrow_after_a_bracket_takes_the_count() {
    let mut table = Harness::new(TABLE);
    table.keys("2]<Down>");
    assert_eq!(table.cursor(), (2, 0));
}

/// 1 文字待ち（`f`）は、回数ごと捨てる
#[test]
fn an_arrow_after_f_drops_the_count() {
    let mut table = Harness::new(TABLE);
    table.keys("2f<Down>");
    assert_eq!(table.cursor(), (1, 0));
}

/// Backspace は、打ちかけによらず、セルを空にする（テキストの `h` にはならない）
#[test]
fn backspace_after_an_operator_clears_the_cell() {
    let mut table = Harness::new(TABLE);
    table.keys("ld<BS>");
    assert_eq!(table.text, "a,,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// `Y` は行をコピーし、`y$` は行の終わりまでのセルをコピーする
#[test]
fn capital_y_copies_the_row_unlike_y_dollar() {
    let mut table = Harness::new(TABLE);
    table.keys("lYjp");
    assert_eq!(table.text, "a,b,c\nd,e,f\na,b,c\ng,h,i\nj,k,l\n");
    let mut table = Harness::new(TABLE);
    table.keys("ly$jp");
    assert_eq!(table.text, "a,b,c\nd,b,c\ng,h,i\nj,k,l\n");
}

/// `s` は回数によらずセル 1 つを書き直し、`cl` は回数分のセルを書き直す
#[test]
fn s_rewrites_one_cell_unlike_cl() {
    let mut table = Harness::new(TABLE);
    table.keys("2s<Esc>");
    assert_eq!(table.text, ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    let mut table = Harness::new(TABLE);
    table.keys("c2l<Esc>");
    assert_eq!(table.text, ",,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 記録先にできない文字でも、`q` のあとの 1 文字なら知らせる
#[test]
fn q_with_an_invalid_register_is_told_too() {
    let mut table = Harness::new(TABLE);
    table.keys("q1");
    assert_eq!(table.notices(), [Notice::NoMacroRecording]);
    assert_eq!(table.table.pending_keys(), "");
}

/// `<Leader>` を Space にした表（`<Leader>f` でファイルを探す）
fn with_leader(key: char) -> Harness {
    let mut table = Harness::new(TABLE);
    table.table = Table::new(Settings {
        keymap: KeyStyle::Vim,
        vim_keys: Keymap {
            leader: Leader {
                key: Some(VimKey::Char(key)),
                commands: vec![LeaderCommand {
                    key: 'f',
                    command: CommandId::GoToFile,
                    label: "Go to File",
                }],
            },
            ..Keymap::default()
        },
        ..Settings::default()
    });
    table
}

/// 表でも `<Leader>` のあとのキーでアプリのコマンドを呼ぶ（テキストと同じ。Normal・Visual だけ）。
/// Visual は選んだまま、回数は使わない。オペレータのあとの空白は、今までどおり何もしない
#[test]
fn leader_runs_app_commands_in_the_table() {
    let mut table = with_leader(' ');
    table.keys(" ");
    assert_eq!(table.table.pending_keys(), "<Leader>");
    assert_eq!(guide_keys(&table), ["f"]);
    table.keys("f");
    assert_eq!(table.log, [TableEffect::RunApp(CommandId::GoToFile)]);
    assert_eq!(table.table.pending_keys(), "");
    assert_eq!(table.cursor(), (0, 0));

    let mut table = with_leader(' ');
    table.keys("vj f");
    assert_eq!(table.log, [TableEffect::RunApp(CommandId::GoToFile)]);
    assert_eq!(table.selection(), Some((0, 0, 1, 0)));

    let mut table = with_leader(' ');
    table.keys("2 fj");
    assert_eq!(table.log, [TableEffect::RunApp(CommandId::GoToFile)]);
    assert_eq!(table.cursor(), (1, 0), "回数は残らない");

    // 割り当てのないキー・数字は打ちかけごと捨てる
    for keys in [" x", " 3", " <Esc>f<Esc>"] {
        let mut table = with_leader(' ');
        table.keys(keys);
        assert!(table.log.is_empty(), "{keys:?}");
        assert_eq!(table.text, TABLE, "{keys:?}");
        assert_eq!(table.table.pending_keys(), "", "{keys:?}");
    }

    let mut table = with_leader(' ');
    table.keys("d ");
    assert_eq!(table.table.pending_keys(), "");
    assert!(
        table.log.is_empty(),
        "オペレータのあとは <Leader> にならない"
    );
    assert_eq!(table.text, TABLE);
}

/// `<Leader>` を別のキーにしても同じ（表では何もしない `,` でも）
#[test]
fn leader_can_be_another_key_in_the_table() {
    let mut table = with_leader(',');
    table.keys(",");
    assert_eq!(table.table.pending_keys(), "<Leader>");
    table.keys("f");
    assert_eq!(table.log, [TableEffect::RunApp(CommandId::GoToFile)]);
}

/// キーの割り当ての表を差し替えると、表のキーとキーガイドも変わる（`h` `l` と `t` `T` を入れ替えた表）
#[test]
fn swapped_bindings_change_the_table_keys_and_hints() {
    let swap = |ch: char| match ch {
        'h' => 'l',
        'l' => 'h',
        't' => 'T',
        'T' => 't',
        other => other,
    };
    let swapped: Vec<Binding> = VIM
        .iter()
        .map(|binding| match binding.key {
            VimKey::Char(ch) => Binding {
                key: VimKey::Char(swap(ch)),
                ..*binding
            },
            VimKey::Control(_) => *binding,
        })
        .collect();
    let mut table = Harness::new(TABLE);
    table.table.set_settings(Settings {
        vim_keys: Keymap {
            bindings: Box::leak(swapped.into_boxed_slice()),
            ..Keymap::default()
        },
        ..Settings::default()
    });
    table.keys("h");
    assert_eq!(table.cursor(), (0, 1), "h で右へ");
    table.keys("l");
    assert_eq!(table.cursor(), (0, 0), "l で左へ");
    table.keys("g");
    assert_eq!(guide_keys(&table), ["g", "T", "t"]);
    table.keys("T");
    assert_eq!(tab_requests(&mut table), [TabRequest::Next]);
}

// MARK: Vim を使わないとき

/// Vim を使わないときは、`jk` で書き終えない（ただの文字）
#[test]
fn jk_is_plain_text_without_vim() {
    let mut table = Harness::plain(TABLE);
    table.quick("xjk");
    assert_eq!(table.draft(), Some("xjk"));
    assert_eq!(table.text, TABLE);
}

#[test]
fn arrows_move_and_shift_arrows_select() {
    let mut table = Harness::plain(TABLE);
    table.keys("<Down><Right>");
    assert_eq!(table.cursor(), (1, 1));
    table.keys("<S-Right><S-Down>");
    assert_eq!(table.selection(), Some((1, 1, 2, 2)));
    table.keys("<Left>");
    assert_eq!(table.selection(), None, "動くと選択が外れる");
    assert_eq!(table.cursor(), (2, 1));
    table.keys("<S-Up><Esc>");
    assert_eq!(table.selection(), None);
}

#[test]
fn typed_character_starts_editing() {
    let mut table = Harness::plain(TABLE);
    table.keys("x");
    assert_eq!(table.draft(), Some("x"), "中身を置き換える");
    table.keys("y<Enter>");
    assert_eq!(table.text, "xy,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 0), "確定して下へ");
    assert_eq!(table.editor, None, "続けては書かない");
    table.keys("j<Tab>");
    assert_eq!(table.text, "xy,b,c\nj,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 1));
}

#[test]
fn enter_and_f2_edit_from_current_value() {
    let mut table = Harness::plain(TABLE);
    table.keys("<Enter>");
    assert_eq!(table.editor, Some(("a".to_string(), 1)));
    table.keys("x<Enter><F2>");
    assert_eq!(table.text, "ax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.draft(), Some("d"));
}

#[test]
fn esc_discards_draft() {
    let mut table = Harness::plain(TABLE);
    table.keys("xyz<Esc>");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.editor, None);
    assert_eq!(table.cursor(), (0, 0));
    // j や k も普通の文字
    table.quick("jk<Enter>");
    assert_eq!(table.text, "jk,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

#[test]
fn delete_clears_selected_range() {
    let mut table = Harness::plain(TABLE);
    table.keys("<S-Right><S-Down><Del>");
    assert_eq!(table.text, ",,c\n,,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.selection(), None);
}

// MARK: マウス

#[test]
fn click_moves_to_cell_and_drag_selects_range() {
    let mut table = Harness::new(TABLE);
    table.press(1, 1);
    assert_eq!(table.cursor(), (1, 1));
    assert_eq!(table.selection(), None);
    table.send(TableEvent::Dragged(CellPos::new(1, 1)));
    assert_eq!(table.selection(), None, "同じセルの上では選ばない");
    table.send(TableEvent::Dragged(CellPos::new(2, 2)));
    table.send(TableEvent::Dragged(CellPos::new(3, 0)));
    assert_eq!(table.selection(), Some((1, 0, 3, 1)));
    table.press(0, 0);
    assert_eq!(table.selection(), None);
    table.send(TableEvent::Pressed {
        pos: CellPos::new(2, 1),
        extend: true,
    });
    assert_eq!(table.selection(), Some((0, 0, 2, 1)));
    table.send(TableEvent::Pressed {
        pos: CellPos::new(1, 2),
        extend: true,
    });
    assert_eq!(table.selection(), Some((0, 0, 1, 2)), "起点は変わらない");
    table.press(99, 99);
    assert_eq!(table.cursor(), (3, 2), "表の外は端のセル");
}

#[test]
fn clicking_other_cell_while_editing_commits_then_moves() {
    let mut table = Harness::new(TABLE);
    table.keys("sx");
    table.press(2, 2);
    assert_eq!(table.text, "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.cursor(), (2, 2));
    assert_eq!(table.editor, None);
    // 書いているセル（入力欄）を押しても何も起きない
    table.keys("sy");
    table.press(2, 2);
    assert_eq!(table.draft(), Some("y"));
}

#[test]
fn double_click_starts_editing() {
    let mut table = Harness::new(TABLE);
    table.press(1, 1);
    table.send(TableEvent::DoubleClicked(CellPos::new(1, 1)));
    assert_eq!(table.editor, Some(("e".to_string(), 1)));
    // 書いている途中に別のセルをダブルクリックすると、確定してそのセルを書き始める
    table.keys("x");
    table.press(0, 0);
    table.send(TableEvent::DoubleClicked(CellPos::new(0, 0)));
    assert_eq!(table.text, "a,b,c\nd,ex,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.draft(), Some("a"));
}

#[test]
fn clicking_row_number_or_column_label_selects_it() {
    let mut table = Harness::new(TABLE);
    table.press(0, 1);
    table.send(TableEvent::RowPressed {
        row: 1,
        extend: false,
    });
    assert_eq!(table.table.mode(), ModeKind::VisualLine);
    assert_eq!(table.selection(), Some((1, 0, 1, 2)));
    assert_eq!(table.cursor(), (1, 1), "列は保つ");
    table.send(TableEvent::RowDragged(3));
    assert_eq!(table.selection(), Some((1, 0, 3, 2)));
    table.send(TableEvent::RowPressed {
        row: 0,
        extend: true,
    });
    assert_eq!(table.selection(), Some((0, 0, 1, 2)));
    table.send(TableEvent::ColumnPressed {
        column: 2,
        extend: false,
    });
    assert_eq!(table.table.mode(), ModeKind::VisualBlock);
    assert_eq!(table.selection(), Some((0, 2, 3, 2)));
    assert_eq!(table.cursor(), (0, 2), "行は保つ");
    table.send(TableEvent::ColumnPressed {
        column: 1,
        extend: true,
    });
    assert_eq!(table.selection(), Some((0, 1, 3, 2)));
    table.keys("d");
    assert_eq!(table.text, "a\nd\ng\nj\n", "選んだ列を消す");
    assert_eq!(table.cursor(), (0, 0));
}

// MARK: クリップボード

#[test]
fn copy_puts_tab_separated_text_on_clipboard() {
    let mut table = Harness::new("a,\"p,q\"\nc,d\n");
    table.send(TableEvent::Copy);
    assert_eq!(table.clipboard.as_deref(), Some("a"));
    table.keys("vjl");
    table.send(TableEvent::Copy);
    assert_eq!(table.clipboard.as_deref(), Some("a\tp,q\nc\td"));
    assert_eq!(table.table.mode(), ModeKind::Visual, "選んだまま");
}

#[test]
fn cut_copies_and_clears() {
    let mut table = Harness::new(TABLE);
    table.keys("vl");
    table.send(TableEvent::Cut);
    assert_eq!(table.clipboard.as_deref(), Some("a\tb"));
    assert_eq!(table.text, ",,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.selection(), None);
}

#[test]
fn pastes_from_clipboard() {
    let mut table = Harness::new(TABLE);
    table.keys("jl");
    table.send(TableEvent::Paste("1\t2\n3\t4\n".into()));
    assert_eq!(table.text, "a,b,c\nd,1,2\ng,3,4\nj,k,l\n");
    assert_eq!(table.cursor(), (1, 1));
    // カンマでは分けない（1 つの値として、クォートして入れる）
    table.send(TableEvent::Paste("x,y".into()));
    assert_eq!(table.text, "a,b,c\nd,\"x,y\",2\ng,3,4\nj,k,l\n");
    // 値が 1 つなら、選んだ範囲を埋める
    table.keys("gg0vj");
    table.send(TableEvent::Paste("z".into()));
    assert_eq!(table.text, "z,b,c\nz,\"x,y\",2\ng,3,4\nj,k,l\n");
    // 表からはみ出す分は、行と列を足す
    table.keys("G$");
    table.send(TableEvent::Paste("1\t2\n3\t4".into()));
    assert_eq!(table.text, "z,b,c\nz,\"x,y\",2\ng,3,4\nj,k,1,2\n,,3,4\n");
}

#[test]
fn selects_all() {
    let mut table = Harness::new(TABLE);
    table.keys("jl");
    table.send(TableEvent::SelectAll);
    assert_eq!(table.selection(), Some((0, 0, 3, 2)));
    assert_eq!(table.cursor(), (1, 1), "カーソルは動かさない");
    table.send(TableEvent::Copy);
    assert_eq!(
        table.clipboard.as_deref(),
        Some("a\tb\tc\nd\te\tf\ng\th\ti\nj\tk\tl")
    );
    table.keys("<Del>");
    assert_eq!(table.text, ",,\n,,\n,,\n,,\n");
}

// MARK: メニューからの操作

#[test]
fn inserts_and_deletes_rows_and_columns() {
    let mut table = Harness::new("a,b\nc,d\n");
    let act = |table: &mut Harness, action| {
        table.send(TableEvent::Do(action));
        (table.text.clone(), table.cursor())
    };
    assert_eq!(
        act(&mut table, TableCommand::InsertRowBelow),
        ("a,b\n,\nc,d\n".to_string(), (1, 0))
    );
    assert_eq!(
        act(&mut table, TableCommand::InsertRowAbove),
        ("a,b\n,\n,\nc,d\n".to_string(), (1, 0))
    );
    assert_eq!(
        act(&mut table, TableCommand::DeleteRows),
        ("a,b\n,\nc,d\n".to_string(), (1, 0))
    );
    assert_eq!(
        act(&mut table, TableCommand::InsertColumnRight),
        ("a,,b\n,,\nc,,d\n".to_string(), (1, 1))
    );
    assert_eq!(
        act(&mut table, TableCommand::InsertColumnLeft),
        ("a,,,b\n,,,\nc,,,d\n".to_string(), (1, 1))
    );
    assert_eq!(
        act(&mut table, TableCommand::DeleteColumns),
        ("a,,b\n,,\nc,,d\n".to_string(), (1, 1))
    );
    // 選んでいる範囲に当てる
    table.keys("ggVj");
    assert_eq!(
        act(&mut table, TableCommand::DeleteRows),
        ("c,,d\n".to_string(), (0, 1))
    );
    assert_eq!(table.selection(), None);
}

#[test]
fn sorts_rows_by_cursor_column() {
    let mut table = Harness::new("name,n\nb,10\na,9\nc,100\n");
    table.keys("jjl");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Ascending.into())));
    assert_eq!(
        table.text, "name,n\na,9\nb,10\nc,100\n",
        "見出しは動かさない"
    );
    assert_eq!(table.cursor(), (2, 1), "カーソルは同じ場所");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Descending.into())));
    assert_eq!(table.text, "name,n\nc,100\nb,10\na,9\n");
    // 行を選んでいれば、その行だけ（見出しの行も動く。数は文字列より前）
    table.keys("ggVj");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Ascending.into())));
    assert_eq!(table.text, "c,100\nname,n\nb,10\na,9\n");
    assert_eq!(table.selection(), None);
    // 1 回で元に戻せる
    table.keys("u");
    assert_eq!(table.text, "name,n\nc,100\nb,10\na,9\n");
}

// MARK: 表の外で起きたこと

#[test]
fn external_change_closes_selection_and_follows_editor_cursor() {
    let mut table = Harness::new(TABLE);
    table.keys("vj");
    table.text = "a,b\nc,d\n".to_string();
    table.send(TableEvent::TextChanged { offset: 6 });
    assert_eq!(table.selection(), None);
    assert_eq!(table.cursor(), (1, 1));
    table.keys("sx");
    table.text = "a\n".to_string();
    table.send(TableEvent::TextChanged { offset: 0 });
    assert_eq!(table.editor, None, "書きかけは捨てる");
    assert_eq!(table.cursor(), (0, 0));
    assert_eq!(table.table.mode(), ModeKind::Normal);
}

#[test]
fn clamps_cursor_when_table_shrinks() {
    let mut table = Harness::new(TABLE);
    table.keys("G$");
    table.text = "a,b\n".to_string();
    table.keys("h");
    assert_eq!(table.cursor(), (0, 0));
}

#[test]
fn moves_to_cell_at_position_from_search() {
    let mut table = Harness::new(TABLE);
    table.keys("v");
    table.send(TableEvent::Located { offset: 8 });
    assert_eq!(table.cursor(), (1, 1));
    assert_eq!(table.selection(), None);
    table.send(TableEvent::Opened { offset: 20 });
    assert_eq!(table.cursor(), (3, 1));
}

#[test]
fn commits_when_input_loses_focus() {
    let mut table = Harness::new(TABLE);
    table.keys("sx");
    table.send(TableEvent::CellEditorBlurred);
    assert_eq!(table.text, "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(table.editor, None);
    assert_eq!(table.cursor(), (0, 0));
    // 書いていないときは何もしない
    table.send(TableEvent::CellEditorBlurred);
    assert_eq!(table.undo.len(), 1);
}

// MARK: 絞り込み

/// 見出しと 5 行。`tokyo` で絞り込むと 1・3・5 行目が残る
const PEOPLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n";

fn filtered(query: &str) -> Harness {
    let mut table = Harness::new(PEOPLE);
    table.filter(query);
    table
}

#[test]
fn filtered_motion_skips_hidden_rows() {
    let mut table = filtered("tokyo");
    assert_eq!(table.displayed(), [0, 1, 3, 5], "見出しの行は残す");
    table.keys("j");
    assert_eq!(table.cursor(), (1, 0));
    table.keys("j");
    assert_eq!(table.cursor(), (3, 0));
    table.keys("5j");
    assert_eq!(table.cursor(), (5, 0));
    table.keys("gg");
    assert_eq!(table.cursor(), (0, 0));
    table.keys("G");
    assert_eq!(table.cursor(), (5, 0));
    table.keys("k");
    assert_eq!(table.cursor(), (3, 0));
    // 次のセル・前のセルも、見えている行をたどる
    table.keys("ww");
    assert_eq!(table.cursor(), (5, 0));
    table.keys("b");
    assert_eq!(table.cursor(), (3, 1));
    table.keys("<C-b>");
    assert_eq!(table.cursor(), (0, 1));
}

#[test]
fn cursor_hidden_by_filter_moves_to_nearest_shown_row() {
    let mut table = Harness::new(PEOPLE);
    table.press(2, 1);
    table.filter("tokyo");
    assert_eq!(table.cursor(), (3, 1), "下の見える行へ");
    table.filter("osaka");
    assert_eq!(table.cursor(), (2, 1), "下になければ上へ");
    assert_eq!(table.displayed(), [0, 2]);
    // どの行にも合わなければ、見出しの行に置く
    table.filter("nowhere");
    assert_eq!(table.cursor(), (0, 1));
    assert_eq!(table.displayed(), [0]);
    // 条件を消すと、すべての行に戻る
    table.filter("");
    assert_eq!(table.displayed(), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn filtered_delete_removes_only_shown_rows() {
    let mut table = filtered("tokyo");
    table.keys("j2dd");
    assert_eq!(table.text, "name,city\nbob,osaka\ndan,kyoto\neve,tokyo\n");
    assert_eq!(table.cursor(), (3, 0), "消したあとは、近くの見える行へ");
    table.keys("p");
    assert_eq!(
        table.text,
        "name,city\nbob,osaka\ndan,kyoto\neve,tokyo\nann,tokyo\ncid,tokyo\n"
    );
}

#[test]
fn filtered_row_selection_covers_only_shown_rows() {
    let mut table = filtered("tokyo");
    table.keys("jVG");
    assert_eq!(table.selection(), Some((1, 0, 5, 1)));
    table.send(TableEvent::Copy);
    assert_eq!(
        table.clipboard.as_deref(),
        Some("ann\ttokyo\ncid\ttokyo\neve\ttokyo")
    );
    table.keys("d");
    assert_eq!(table.text, "name,city\nbob,osaka\ndan,kyoto\n");
    assert_eq!(table.notices(), [Notice::FewerRows(3)]);
    assert_eq!(table.cursor(), (0, 0));
}

#[test]
fn filtered_cell_selection_clears_only_shown_rows() {
    let mut table = filtered("tokyo");
    table.keys("jlvGd");
    assert_eq!(
        table.text,
        "name,city\nann,\nbob,osaka\ncid,\ndan,kyoto\neve,\n"
    );
    // 1 つの値を選んだ範囲に貼るときも同じ
    let mut table = filtered("tokyo");
    table.keys("jlvG");
    table.send(TableEvent::Paste("x".into()));
    assert_eq!(
        table.text,
        "name,city\nann,x\nbob,osaka\ncid,x\ndan,kyoto\neve,x\n"
    );
}

#[test]
fn filtered_paste_fills_shown_rows_then_appends() {
    let mut table = filtered("tokyo");
    table.press(1, 0);
    table.send(TableEvent::Paste("x\ny\nz\nw".into()));
    assert_eq!(
        table.text,
        "name,city\nx,tokyo\nbob,osaka\ny,tokyo\ndan,kyoto\nz,tokyo\nw\n"
    );
    assert_eq!(table.cursor(), (1, 0));
}

#[test]
fn edited_row_no_longer_matching_stays_until_cursor_leaves() {
    let mut table = filtered("tokyo");
    table.keys("jlsnara<Esc>");
    assert_eq!(
        table.text,
        "name,city\nann,nara\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n"
    );
    assert_eq!(table.cursor(), (1, 1));
    assert_eq!(table.displayed(), [0, 1, 3, 5]);
    table.keys("j");
    assert_eq!(table.cursor(), (3, 1));
    assert_eq!(table.displayed(), [0, 3, 5]);
}

#[test]
fn row_added_while_filtered_stays_until_edit_ends() {
    let mut table = filtered("tokyo");
    table.keys("jo");
    assert_eq!(table.cursor(), (2, 0));
    assert_eq!(table.draft(), Some(""));
    assert_eq!(table.displayed(), [0, 1, 2, 4, 6]);
}

#[test]
fn jumping_to_hidden_row_reveals_it() {
    let mut table = filtered("tokyo");
    let offset = PEOPLE.find("bob").unwrap();
    table.send(TableEvent::Located { offset });
    assert_eq!(table.cursor(), (2, 0));
    assert_eq!(table.displayed(), [0, 1, 2, 3, 5]);
    // 行の番号を指したときも
    table.keys("5G");
    assert_eq!(table.cursor(), (4, 0));
    assert_eq!(table.displayed(), [0, 1, 3, 4, 5]);
}

/// 並べ替えバーの書き方を、表の列に当てて鍵の並びにする
fn sort_keys(table: &Harness, query: &str) -> SortKeys {
    use crate::sheet::sort_query::SortQuery;
    SortQuery::parse(query)
        .resolve(&table.sheet())
        .ready()
        .expect("keys")
}

#[test]
fn sorts_rows_by_several_keys_in_one_edit() {
    let text = "name,city,n\nb,tokyo,2\na,osaka,2\nc,tokyo,10\nd,osaka,1\n";
    let mut table = Harness::new(text);
    table.keys("jjl");
    let keys = sort_keys(&table, "B -C");
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(
        table.text, "name,city,n\na,osaka,2\nd,osaka,1\nc,tokyo,10\nb,tokyo,2\n",
        "見出しは動かさない。city が同じ行は n の大きい順"
    );
    assert_eq!(table.cursor(), (2, 1), "カーソルは同じ場所");
    assert_eq!(
        table.log.last(),
        Some(&TableEffect::NotifySorted(
            crate::sheet::sort_query::describe(&keys)
        )),
        "鍵の並び（B、C の降順）を知らせる"
    );
    // 1 回で元に戻せる
    table.keys("u");
    assert_eq!(table.text, text);
    // 行を選んでいれば、その行だけ
    table.keys("ggjVj");
    let keys = sort_keys(&table, "A");
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(
        table.text,
        "name,city,n\na,osaka,2\nb,tokyo,2\nc,tokyo,10\nd,osaka,1\n"
    );
    assert_eq!(table.selection(), None);
}

/// 並べ替えを元に戻すと、並べ替える前に選んでいたセルへ戻る（変わり始めたセルではない）
#[test]
fn undoing_a_sort_returns_to_the_cell_before_sorting() {
    let text = "name,city\nann,tokyo\nbob,osaka\ncid,kyoto\n";
    let mut table = Harness::new(text);
    table.keys("jl");
    let keys = sort_keys(&table, "B");
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(table.text, "name,city\ncid,kyoto\nbob,osaka\nann,tokyo\n");
    // 並べ替えたあとで動いても
    table.keys("jj");
    table.keys("u");
    assert_eq!(table.text, text);
    assert_eq!(
        table.cursor(),
        (1, 1),
        "ann の city（変わり始めた (1, 0) ではない）"
    );
    // やり直すと、変わったセルへ付いていく（これまでどおり）。もう一度元に戻すと、また同じセル
    table.keys("G0<C-r>");
    assert_eq!(table.cursor(), (1, 0));
    table.keys("u");
    assert_eq!(table.cursor(), (1, 1));
}

/// 同じテキストから何度か編集していたら、元に戻したときは、いちばん新しい編集の前のセルへ戻る。
/// 表で頼んでいない変化は、これまでどおり変わったセルへ付いていく
#[test]
fn undo_returns_to_the_latest_cell_left_from_that_text() {
    let mut table = Harness::new(TABLE);
    table.keys("jldd");
    table.keys("u");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (1, 1), "消した行の頭ではなく、消す前のセル");
    table.keys("jjldd");
    assert_eq!(table.text, "a,b,c\nd,e,f\ng,h,i\n");
    table.keys("ggu");
    assert_eq!(table.text, TABLE);
    assert_eq!(table.cursor(), (3, 2));
    // 表の外で変わった（同じテキストに戻ったのでもない）
    table.text = "a,b,c\nd,e,f\nz,h,i\nj,k,l\n".to_string();
    table.send(TableEvent::TextChanged { offset: 12 });
    assert_eq!(table.cursor(), (2, 0));
}

#[test]
fn sorting_sorted_rows_still_reports_the_keys() {
    let mut table = Harness::new("name,n\na,1\nb,2\n");
    let keys = sort_keys(&table, "B:num");
    let before = table.log.len();
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(table.text, "name,n\na,1\nb,2\n");
    assert_eq!(
        table.log[before..],
        [TableEffect::NotifySorted(
            crate::sheet::sort_query::describe(&keys)
        )],
        "並びが変わらなくても、置き換えずに知らせる"
    );
}

/// 見出しの行が 1 行目でないとき: その行までは動かさない。知らせは列を英字で呼ぶ
#[test]
fn sort_by_keys_keeps_rows_down_to_the_header_row() {
    use crate::sheet::sort_query::{SortQuery, describe};

    let text = "exported,2026\nname,n\nb,2\na,1\n";
    let mut table = Harness::new(text);
    table.header_row = Some(1);
    let keys = SortQuery::parse("A")
        .resolve(&table.sheet())
        .ready()
        .expect("keys");
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(table.text, "exported,2026\nname,n\na,1\nb,2\n");
    let sorted = describe(&keys);
    assert_eq!(sorted.keys().len(), 1);
    assert_eq!(
        sorted.keys()[0].0,
        "A",
        "見出しの名前（name・exported）では呼ばない"
    );
    assert_eq!(table.log.last(), Some(&TableEffect::NotifySorted(sorted)));
}

#[test]
fn read_only_does_not_sort_by_keys() {
    let mut table = Harness::new("name,n\nb,2\na,1\n");
    table.access = Access::ReadOnly;
    let keys = sort_keys(&table, "A");
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(table.text, "name,n\nb,2\na,1\n");
    assert_eq!(table.notices(), [Notice::ReadOnly]);
}

#[test]
fn filtered_sort_by_keys_also_orders_hidden_rows() {
    let mut table = filtered("tokyo");
    let keys = sort_keys(&table, "B -A");
    table.send(TableEvent::SortByKeys(&keys));
    assert_eq!(
        table.text,
        "name,city\ndan,kyoto\nbob,osaka\neve,tokyo\ncid,tokyo\nann,tokyo\n"
    );
}

#[test]
fn filtered_sort_also_reorders_shown_rows() {
    let mut table = filtered("tokyo");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Descending.into())));
    assert_eq!(
        table.text,
        "name,city\neve,tokyo\ndan,kyoto\ncid,tokyo\nbob,osaka\nann,tokyo\n"
    );
    assert_eq!(table.displayed(), [0, 1, 3, 5]);
}

/// 並べ替えは計算を頼み、結果が返るまでテキストを変えない。返ったら、今のカーソルを保って当てる
#[test]
fn sort_applies_when_the_result_returns() {
    let mut table = Harness::new("name,n\nb,2\na,1\nc,3\n");
    table.hold_sorts();
    table.keys("jl");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Ascending.into())));
    assert_eq!(table.text, "name,n\nb,2\na,1\nc,3\n", "返るまでは変えない");
    // 計算している間に動いた先を保つ
    table.keys("j");
    table.finish_sorts();
    assert_eq!(table.text, "name,n\na,1\nb,2\nc,3\n");
    assert_eq!(table.cursor(), (2, 1));
    // 1 回で元に戻せて、並べ替える前のセル（結果を当てたときのセル）へ戻る
    table.keys("ggu");
    assert_eq!(table.text, "name,n\nb,2\na,1\nc,3\n");
    assert_eq!(table.cursor(), (2, 1));
}

/// 計算している間にテキストが変わったら（セルを書いた）、前のテキストで計算した結果は捨てる
#[test]
fn sort_result_for_an_old_text_is_dropped() {
    let mut table = Harness::new("name,n\nb,2\na,1\n");
    table.hold_sorts();
    table.keys("jl");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Ascending.into())));
    table.keys("sx<Esc>");
    assert_eq!(table.text, "name,n\nb,x\na,1\n");
    table.finish_sorts();
    assert_eq!(table.text, "name,n\nb,x\na,1\n", "古い結果を当てない");
    assert!(!table.double_replace);
}

/// 計算している間に別の並べ替えを頼んだら、前に頼んだほうの結果は捨てる
#[test]
fn sort_result_superseded_by_a_later_sort_is_dropped() {
    let mut table = Harness::new("name,n\nb,2\na,1\nc,3\n");
    table.hold_sorts();
    table.keys("jl");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Ascending.into())));
    table.send(TableEvent::Do(TableCommand::Sort(Order::Descending.into())));
    table.finish_sorts();
    assert_eq!(
        table.text, "name,n\nc,3\nb,2\na,1\n",
        "あとに頼んだ降順だけを当てる"
    );
    table.keys("u");
    assert_eq!(table.text, "name,n\nb,2\na,1\nc,3\n", "当てたのは 1 回");
}

/// 計算している間にセルを書き始めていたら、書いた中身を確定する。確定でテキストが変わるなら、結果は捨てる
#[test]
fn sort_result_while_editing_a_cell_commits_the_cell_and_is_dropped() {
    let mut table = Harness::new("name,n\nb,2\na,1\n");
    table.hold_sorts();
    table.keys("jl");
    table.send(TableEvent::Do(TableCommand::Sort(Order::Ascending.into())));
    table.keys("sx");
    table.finish_sorts();
    assert_eq!(table.text, "name,n\nb,x\na,1\n");
    assert!(!table.table.is_editing());
}

/// 並べ替えバーから頼んだら、結果を当てたときに鍵の並びを知らせる（捨てたら知らせない）
#[test]
fn sort_by_keys_reports_the_keys_when_the_result_is_applied() {
    let mut table = Harness::new("name,n\nb,2\na,1\n");
    table.hold_sorts();
    let keys = sort_keys(&table, "A");
    table.send(TableEvent::SortByKeys(&keys));
    assert!(
        !table
            .log
            .iter()
            .any(|effect| matches!(effect, TableEffect::NotifySorted(_))),
        "返るまでは知らせない"
    );
    table.finish_sorts();
    assert_eq!(
        table.log.last(),
        Some(&TableEffect::NotifySorted(
            crate::sheet::sort_query::describe(&keys)
        ))
    );
    // 捨てたときは知らせない
    let before = table.log.len();
    table.hold_sorts();
    table.send(TableEvent::SortByKeys(&keys));
    table.text = "name,n\nz,9\n".to_string();
    table.send(TableEvent::TextChanged { offset: 7 });
    table.finish_sorts();
    assert!(
        !table.log[before..]
            .iter()
            .any(|effect| matches!(effect, TableEffect::NotifySorted(_)))
    );
}

// MARK: 不変条件

fn any_key() -> impl Strategy<Value = (Key, Modifier)> {
    let chars = prop::sample::select(
        "hjklwb0$gGiasxdycpPoOuvV123,\"\n"
            .chars()
            .collect::<Vec<_>>(),
    );
    prop_oneof![
        6 => chars.prop_map(|ch| (Key::Char(ch), Modifier::None)),
        1 => prop::sample::select(vec![
            (Key::Escape, Modifier::None),
            (Key::Enter, Modifier::None),
            (Key::Enter, Modifier::Shift),
            (Key::Tab, Modifier::None),
            (Key::Tab, Modifier::Shift),
            (Key::Delete, Modifier::None),
            (Key::Backspace, Modifier::None),
            (Key::Right, Modifier::Shift),
            (Key::Down, Modifier::Shift),
            (Key::Home, Modifier::None),
            (Key::End, Modifier::None),
            (Key::PageDown, Modifier::None),
            (Key::F2, Modifier::None),
            (Key::Char('d'), Modifier::Control),
            (Key::Char('r'), Modifier::Control),
            (Key::Char('v'), Modifier::Control),
        ]),
    ]
}

proptest! {
    /// どんなキーを打っても、カーソルと選択は表の中にあり、置き換えは 1 回に 1 つまでで、
    /// 閉じたクォートは閉じたまま
    #[test]
    fn any_keys_keep_table_intact(
        text in "[ab,\n]{0,12}",
        vim in any::<bool>(),
        filter in "[ab]?",
        keys in prop::collection::vec(any_key(), 0..40),
    ) {
        let keymap = if vim { KeyStyle::Vim } else { KeyStyle::Plain };
        let mut table = Harness::with(&text, keymap);
        table.filter(&filter);
        for (key, modifier) in keys {
            table.now += 50;
            let input = KeyInput { key, modifier, at: Millis(table.now) };
            if !table.send(TableEvent::Key(input)) {
                table.type_into_editor(key, modifier);
            }
            let sheet = table.sheet();
            let cursor = table.table.cursor();
            prop_assert!(cursor.row < sheet.row_count(), "{:?} {:?}", cursor, table.text);
            prop_assert!(cursor.column < sheet.column_count(), "{:?} {:?}", cursor, table.text);
            prop_assert_eq!(sheet.quotes(), Quotes::Closed);
            prop_assert!(!table.double_replace);
            prop_assert_eq!(table.table.is_editing(), table.editor.is_some());
            prop_assert!(table.table.after.is_none(), "置き換えのあとの用事は残さない");
            prop_assert!(table.table.leaving.is_none(), "置き換える前のセルも待たせない");
            if let Some(selection) = table.table.selection(&sheet) {
                prop_assert!(selection.rect.bottom() < sheet.row_count());
                prop_assert!(selection.rect.right() < sheet.column_count());
            }
        }
    }

    /// 書いた値は、どんな文字でもそのセルの値になる
    #[test]
    fn written_value_becomes_cell_value(value in "[ab,\"\n\t あ]{0,6}", row in 0usize..4, column in 0usize..3) {
        let mut table = Harness::plain(TABLE);
        table.press(row, column);
        table.send(TableEvent::DoubleClicked(CellPos::new(row, column)));
        table.editor = Some((value.clone(), value.len()));
        table.keys("<Tab>");
        let sheet = table.sheet();
        let written = sheet.value(&table.text, CellPos::new(row, column));
        prop_assert_eq!(written.as_ref(), value.as_str());
        prop_assert_eq!((sheet.row_count(), sheet.column_count()), (4, 3));
    }
}

// MARK: ミューテーションテストで見逃していた所

/// 読み取り専用の切り取りは、クリップボードにも入れない
#[test]
fn read_only_cut_does_not_copy() {
    let mut table = Harness::new(TABLE);
    table.access = Access::ReadOnly;
    table.send(TableEvent::Cut);
    assert_eq!(table.clipboard, None);
    assert_eq!(table.text, TABLE);
}

/// セルを書いている途中の切り取りは、表では何もしない（セルを消さず、クリップボードにも入れない）
#[test]
fn cut_while_editing_a_cell_leaves_the_table_alone() {
    let mut table = Harness::new(TABLE);
    table.keys("ax");
    table.send(TableEvent::Cut);
    assert_eq!(table.clipboard, None);
    assert_eq!(table.text, TABLE);
    assert_eq!(table.draft(), Some("ax"));
}

/// 行頭の `d$` は、その行のすべてのセルを空にする
#[test]
fn d_dollar_from_the_first_column_clears_the_whole_row() {
    let mut table = Harness::new("a,b,c\n");
    table.keys("d$");
    assert_eq!(table.text, ",,\n");
}

/// 行を選んでいるときに Shift を押しながらセルを押すと、行の選択の起点ではなく、カーソルからそこまでを選ぶ
#[test]
fn shift_press_after_a_row_selection_extends_from_the_cursor() {
    let mut table = Harness::new(TABLE);
    table.keys("Vj");
    assert_eq!(table.selection(), Some((0, 0, 1, 2)));
    table.send(TableEvent::Pressed {
        pos: CellPos::new(2, 2),
        extend: true,
    });
    assert_eq!(table.table.mode(), ModeKind::Visual);
    assert_eq!(table.selection(), Some((1, 0, 2, 2)));
}

// MARK: 表のコマンド（`:B11`）

/// `:` のあとに打った文字列を表のコマンドとして読み、表に渡す
fn go_to(table: &mut Harness, input: &str) {
    let ex = TableEx::parse(input).expect("表のコマンド");
    table.send(TableEvent::Ex(ex));
}

#[test]
fn goto_moves_to_the_named_cell_and_drops_the_selection() {
    let mut table = Harness::new(TABLE);
    table.keys("vj");
    go_to(&mut table, "C3");
    assert_eq!(table.cursor(), (2, 2));
    assert_eq!(table.selection(), None);
    assert_eq!(table.table.mode(), ModeKind::Normal);
    go_to(&mut table, "A1");
    assert_eq!(table.cursor(), (0, 0));
    assert_eq!(table.notices(), []);
}

/// 表の外のセル（右・下）は、知らせて動かない。知らせは誤りの色で、表の右下のセルを添える
#[test]
fn goto_outside_the_table_notifies_and_stays() {
    let mut table = Harness::new(TABLE);
    table.keys("jl");
    go_to(&mut table, "D1");
    go_to(&mut table, "A5");
    assert_eq!(table.cursor(), (1, 1));
    let last = CellPos::new(3, 2);
    let notices = table.notices();
    assert_eq!(
        notices,
        [
            Notice::NoSuchCell {
                cell: CellPos::new(0, 3),
                last
            },
            Notice::NoSuchCell {
                cell: CellPos::new(4, 0),
                last
            },
        ]
    );
    assert_eq!(
        notices[0].to_string(),
        "No such cell: D1 (the last cell is C4)"
    );
    assert!(notices[0].is_error());
}

/// 行ごとにセルの数が違っても、列の数はいちばん長い行に合わせる（短い行の右の空のセルへも動ける）
#[test]
fn goto_reaches_the_empty_cells_right_of_a_short_row() {
    let mut table = Harness::new("a,b,c\nd\n");
    go_to(&mut table, "C2");
    assert_eq!(table.cursor(), (1, 2));
    assert_eq!(table.notices(), []);
}

/// 絞り込みで隠れた行へも動き、カーソルのある行として見せる（回数つきの `G` と同じ）
#[test]
fn goto_a_hidden_row_shows_it() {
    let mut table = filtered("tokyo");
    go_to(&mut table, "B3");
    assert_eq!(table.cursor(), (2, 1));
    assert_eq!(table.displayed(), [0, 1, 2, 3, 5]);
}

/// 見出しの行（1 行目）のセルも、ほかのセルと同じく名前で指せる
#[test]
fn goto_reaches_the_header_row() {
    let mut table = Harness::new(PEOPLE);
    table.keys("G");
    go_to(&mut table, "B1");
    assert_eq!(table.cursor(), (0, 1));
}

/// テキストを変えないので、読み取り専用のタブでも動く
#[test]
fn goto_works_in_a_read_only_tab() {
    let mut table = Harness::new(TABLE);
    table.access = Access::ReadOnly;
    go_to(&mut table, "B4");
    assert_eq!(table.cursor(), (3, 1));
    assert_eq!(table.notices(), []);
}

/// セルを書いている途中は動かない（表の外で位置が決まったときと同じ）
#[test]
fn goto_while_editing_a_cell_stays() {
    let mut table = Harness::new(TABLE);
    table.keys("ax");
    go_to(&mut table, "C3");
    assert_eq!(table.cursor(), (0, 0));
    assert_eq!(table.draft(), Some("ax"));
}

proptest! {
    /// 表の中のセルならそこへ動き、外のセルなら知らせて動かない（テキストは変えない）
    #[test]
    fn goto_lands_on_the_cell_or_notifies(row in 0usize..8, column in 0usize..6) {
        let mut table = Harness::new(TABLE);
        table.keys("jl");
        let pos = CellPos::new(row, column);
        go_to(&mut table, &pos.to_a1());
        let inside = row < 4 && column < 3;
        prop_assert_eq!(table.cursor(), if inside { (row, column) } else { (1, 1) });
        prop_assert_eq!(table.notices().is_empty(), inside);
        prop_assert_eq!(table.text.as_str(), TABLE);
    }
}
