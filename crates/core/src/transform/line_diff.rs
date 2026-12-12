//! 行単位の差分（タブの差分ビューアに使う）。
//!
//! 「種類 + 変更前の行番号（Optional）+ 変更後の行番号（Optional）」の struct で表すと、
//! 「変わっていない行なのに行番号がない」のようなありえない値も作れる。ここでは種類ごとに持つものが違う
//! sum type にして、ありえない値を作れないようにした（Make Illegal States Unrepresentable）。
//!
//! 行は文字列を写さず、比べたテキストの中の範囲（UTF-8 のバイトオフセット。行末の改行は含めない）で持つ。
//! どちらのテキストを指すかは種類で決まる（変わっていない行と削除した行は変更前、追加した行は変更後）。
//!
//! 行番号は 1 始まり。行の中の「変わった文字」の範囲は行の先頭からのバイトオフセットで、
//! 書記素（見た目の 1 文字）の境目にそろう。対になる 2 行をセルごとに比べるとき（`Unit::Cell`）は、
//! セルと区切り文字の境目にそろう。
//!
//! 大きなテキストでも**行の差分は必ず最後まで比べる**。Myers の手間は要素数と編集距離の積（最悪は要素数の 2 乗）
//! なので、一度に渡す要素は `LINE_CHUNK` までにして、大きい所は両側に 1 回だけ出る行（アンカー）で区切ってから
//! 比べる（`match_shared`）。時計は読まない: 同じ 2 つのテキストなら、どの機械でも同じ差分になる。
//!
//! 行の中（変わった文字の印）だけは、付けきれないことがある。1 対の手間は比べる単位の数の 2 乗までなので、
//! それを足して `CHARACTER_WORK` を使い切ったら、そこから先の対には印を付けない（[`Precision::Coarse`]）。
//!
//! 最後の改行の有無が違うときは、改行で終わらない側の最後の行を、中身が同じ行とも違う行として比べる（git と同じ考え）。
//! その行は必ず削除か追加になり、すぐ後ろに「最後の改行がない」印（[`Row::NoNewline`]）を置く。
//! 両方とも改行で終わる・両方とも終わらないときは、印を出さない（違いではないので）。

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use similar::{Algorithm, DiffTag, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation as _;

/// 変更の前後に残す、変わっていない行の数
pub(crate) const DEFAULT_CONTEXT: usize = 3;

/// 対になる 2 行の中を比べる上限（比べる単位 = 書記素かセルの数の合計）。長すぎる行は重いので行ごと色を付けるだけにする。
/// セルにも同じ値を使う（比べる手間は単位の数で決まる。ほとんどが変わった 10 万セルの行 1 対で、上限の時刻を使い切らないように）
const CHARACTER_DIFF_LIMIT: usize = 4000;

/// 一度に Myers へ渡す行の数の上限（両側の合計）。Myers の手間は要素数と編集距離の積で、最悪は要素数の 2 乗なので、
/// この数が「1 区切りの最悪の手間」を決める。超える所はアンカーで区切る（`match_shared`）。
/// 全体の手間は「行数 × この数」までなので、小さくすると大きなテキストが速くなり、アンカーのない所の差分の質だけが落ちる
const LINE_CHUNK: usize = 10_000;

/// アンカーを探し直す回数の上限。区切っても大きいままの所で、何度も探し直さないため
/// （探すのは範囲の大きさに比例するので、回数を決めておくと全体の手間が行数に比例する）
const ANCHOR_PASSES: u8 = 8;

/// 行の中を比べる仕事の上限（1 対の手間は「比べる単位の数の 2 乗」までなので、それを足して数える）。
/// 使い切ったら、そこから先の対には文字の印を付けない。速い機械で 1 秒ほど、遅い機械で数秒ほどの仕事量
const CHARACTER_WORK: u64 = 1_000_000_000;

/// 行の中（変わった文字の印）の細かさ。行の差分そのものは、どんな大きさでも最後まで比べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    /// 対になる行の中まで、すべて比べた
    Exact,
    /// 文字の印を付けきれていない対がある。理由は 2 つで、どちらも行の中だけの話:
    /// 1 対が広すぎる（`CHARACTER_DIFF_LIMIT` 超え）か、行の中を比べる仕事（`CHARACTER_WORK`）を使い切った
    Coarse,
}

/// `source` の中の 1 行（範囲が外れていれば空。ここで作る範囲は外れない）
#[must_use]
pub fn line_text<'a>(source: &'a str, line: &Range<usize>) -> &'a str {
    source.get(line.clone()).unwrap_or_default()
}

/// 1 行の差分
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineChange {
    /// 変わっていない行（`line` は変更前のテキストの中。変更後も同じ中身）
    Same {
        old: usize,
        new: usize,
        line: Range<usize>,
    },
    /// 削除した行（`line` は変更前のテキストの中）
    Removed { old: usize, line: Range<usize> },
    /// 追加した行（`line` は変更後のテキストの中）
    Added { new: usize, line: Range<usize> },
}

/// 比べた 2 つのテキストのどちらか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffSide {
    /// 変更前
    Old,
    /// 変更後
    New,
}

impl DiffSide {
    /// もう一方（比べる向きを逆にすると、変更前と変更後が入れ替わる）
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Old => Self::New,
            Self::New => Self::Old,
        }
    }
}

/// `lines` の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDiff {
    pub changes: Vec<LineChange>,
    /// 最後の改行の有無が違うとき、改行で終わらない側。その側の最後の行は、必ず削除か追加になる
    pub missing_newline: Option<DiffSide>,
}

/// 最後の改行の有無が違うとき、改行で終わらない側（空のテキストは行がないので、改行で終わる側と同じに扱う）
fn missing_newline(old: &str, new: &str) -> Option<DiffSide> {
    let open = |text: &str| !text.is_empty() && !text.ends_with('\n');
    match (open(old), open(new)) {
        (true, false) => Some(DiffSide::Old),
        (false, true) => Some(DiffSide::New),
        _ => None,
    }
}

/// 比べるときの行。改行で終わらない最後の行（相手側は改行で終わる）は、どの行とも違うものとして比べる
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Key<'a> {
    Line(&'a str),
    Unterminated,
}

/// 比べる行の並び。`unterminated` なら、最後の行を [`Key::Unterminated`] にする
fn keys<'a>(text: &'a str, lines: &[Range<usize>], unterminated: bool) -> Vec<Key<'a>> {
    let last = lines.len().saturating_sub(1);
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            if unterminated && index == last {
                Key::Unterminated
            } else {
                Key::Line(line_text(text, line))
            }
        })
        .collect()
}

/// 同じ中身の行に同じ番号を振る（変更前の先頭から順に、初めて出た中身に次の番号）。
///
/// 表は、行の数だけ先に取っておく。足りなくなるたびに広げると、そのたびに入れてある行をすべて読み直して
/// 置き直すので、行の多いテキストでは、番号を振る時間のほとんどがそれになる
fn number<'a>(old: &[Key<'a>], new: &[Key<'a>]) -> (Vec<usize>, Vec<usize>) {
    let mut seen: HashMap<Key<'a>, usize> = HashMap::with_capacity(old.len().max(new.len()));
    let mut number = |keys: &[Key<'a>]| -> Vec<usize> {
        keys.iter()
            .map(|key| {
                let next = seen.len();
                *seen.entry(*key).or_insert(next)
            })
            .collect()
    };
    (number(old), number(new))
}

/// 番号を振った行（[`number`]）を比べて、変わった行に印を付ける: 変更前で消えた行（1 つ目）と、変更後で増えた行（2 つ目）。
///
/// 相手側に同じ中身の行がない行は、どう並べても変わった行になる（共通の行にならない）。Myers は変わった行の数に比例して
/// 時間がかかる（`O((N + M) D)`）ので、そういう行を先に除いてから比べ、変わらなかった行の印だけを元の位置で外す
/// （GNU diff が比べる前に行を捨てるのと同じ考え）。除いても変わらない行の数（最長共通部分列の長さ）は同じだが、
/// 同じ長さの並べ方がいくつもあるとき、どれを選ぶかは変わりうる。別のファイルどうしのように、ほとんどの行が違うときに効く
fn changed_lines(old_ids: &[usize], new_ids: &[usize], chunk: usize) -> (Vec<bool>, Vec<bool>) {
    // 番号は 0 から振るので、両側の行の数の和より小さい
    let mut in_old = vec![false; old_ids.len() + new_ids.len()];
    let mut in_new = in_old.clone();
    for &id in old_ids {
        in_old[id] = true;
    }
    for &id in new_ids {
        in_new[id] = true;
    }
    // 相手側にもある行の、元の位置と番号
    let shared = |ids: &[usize], other: &[bool]| -> (Vec<usize>, Vec<usize>) {
        ids.iter().enumerate().filter(|&(_, &id)| other[id]).unzip()
    };
    let (old_at, old_shared) = shared(old_ids, &in_new);
    let (new_at, new_shared) = shared(new_ids, &in_old);
    let mut removed = vec![true; old_ids.len()];
    let mut inserted = vec![true; new_ids.len()];
    match_shared(&old_shared, &new_shared, chunk, &mut |old, new| {
        removed[old_at[old]] = false;
        inserted[new_at[new]] = false;
    });
    (removed, inserted)
}

/// 比べる行の並びで、変わった行に印を付ける（[`changed_lines`]。番号を振ってから比べる）。
///
/// 大きなテキストを少し変えただけのときは、番号を振るのがほとんどの時間になる。このため、先頭と末尾の同じ行を先に
/// 除き、残った真ん中の行にだけ番号を振る。ただし、真ん中のどれかの行と同じ中身の行が、除いた行にあるときは除かない
/// （除いた行にしか相手のない行は、相手側にない行として先に除かれ、比べる並びが変わるので、同じ長さの並べ方のどれを
/// 選ぶかが変わりうる）。そういう行がなければ、除いても除かなくても、比べる並びは真ん中の分しか変わらず、印は同じ
fn changed_keys(old: &[Key<'_>], new: &[Key<'_>], chunk: usize) -> (Vec<bool>, Vec<bool>) {
    let prefix = old
        .iter()
        .zip(new)
        .take_while(|(old, new)| old == new)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let old_middle = &old[prefix..old.len() - suffix];
    let new_middle = &new[prefix..new.len() - suffix];
    // 除く行が真ん中の行より少なければ、確かめる手間の方が大きいので、そのまま番号を振る
    let worth = prefix + suffix > old_middle.len() + new_middle.len();
    if !worth
        || shares_content(
            old_middle,
            new_middle,
            &old[..prefix],
            &old[old.len() - suffix..],
        )
    {
        let (old_ids, new_ids) = number(old, new);
        return changed_lines(&old_ids, &new_ids, chunk);
    }
    let (old_ids, new_ids) = number(old_middle, new_middle);
    let (old_changed, new_changed) = changed_lines(&old_ids, &new_ids, chunk);
    let spread = |changed: Vec<bool>, len: usize| {
        let mut all = vec![false; prefix];
        all.extend(changed);
        all.resize(len, false);
        all
    };
    (
        spread(old_changed, old.len()),
        spread(new_changed, new.len()),
    )
}

/// 真ん中の行（`old_middle` と `new_middle`）のどれかと同じ中身の行が、除いた行（`prefix` と `suffix`）にあるか。
/// 除いた行は多いので、中身を比べる前に長さで振り分ける
fn shares_content(
    old_middle: &[Key<'_>],
    new_middle: &[Key<'_>],
    prefix: &[Key<'_>],
    suffix: &[Key<'_>],
) -> bool {
    // 改行で終わらない最後の行は片側にしかないので、相手のある行にならない
    let middle: HashSet<&str> = old_middle
        .iter()
        .chain(new_middle)
        .filter_map(|key| match key {
            Key::Line(line) => Some(*line),
            Key::Unterminated => None,
        })
        .collect();
    let mut lengths: Vec<usize> = middle.iter().map(|line| line.len()).collect();
    lengths.sort_unstable();
    lengths.dedup();
    prefix.iter().chain(suffix).any(|key| match key {
        Key::Line(line) => lengths.binary_search(&line.len()).is_ok() && middle.contains(line),
        Key::Unterminated => false,
    })
}

/// 相手側にもある行どうしを突き合わせて、変わっていない行の対（`old` と `new` の中の位置）を `same` に渡す。
///
/// 一度に Myers へ渡すのは `LINE_CHUNK` 行までで、大きい所は**両側に 1 回だけ出る行（アンカー）で区切ってから**
/// 比べる（アンカーは必ず対になるので、区切りの中だけを比べればよい。patience diff と同じ考え）。
/// アンカーのない大きい所は真ん中で割る。割っても差分は正しい（変更前に当てれば変更後になる）が、
/// 境目をまたいで動いた行は「削除 + 追加」に見える。
///
/// どの区切りも `LINE_CHUNK` 行までなので、**どんな大きさでも最後まで比べられる**（時計で打ち切らない）。
/// 手間は「行数 × `LINE_CHUNK`」まで。先頭と末尾の同じ行は先に対にするので、
/// 大きなテキストを少し変えただけのときは、行数に比例した手間で終わる
fn match_shared(old: &[usize], new: &[usize], chunk: usize, same: &mut impl FnMut(usize, usize)) {
    // 2 行までは必ず Myers に渡す（1 行ずつに割ることはできないので、ここで止めないと区切りが進まない）
    let chunk = chunk.max(2);
    // まだ比べていない区切り（`old` と `new` の中の範囲と、アンカーを探し直せる残りの回数）
    let mut rest = vec![(0..old.len(), 0..new.len(), ANCHOR_PASSES)];
    while let Some((mut old_range, mut new_range, passes)) = rest.pop() {
        // 先頭と末尾の同じ行は、どう並べても対になるので Myers に渡さない（GNU diff と同じ）。
        // 大きなテキストを少し変えただけのときは、これでほとんどの行が片付き、アンカーを探さずに済む
        while !old_range.is_empty()
            && !new_range.is_empty()
            && old[old_range.start] == new[new_range.start]
        {
            same(old_range.start, new_range.start);
            old_range.start += 1;
            new_range.start += 1;
        }
        while !old_range.is_empty()
            && !new_range.is_empty()
            && old[old_range.end - 1] == new[new_range.end - 1]
        {
            old_range.end -= 1;
            new_range.end -= 1;
            same(old_range.end, new_range.end);
        }
        // 片側が空の所に、対になる行はない（どちらも削除か追加になる）
        if old_range.is_empty() || new_range.is_empty() {
            continue;
        }
        if old_range.len() + new_range.len() <= chunk {
            let (old_part, new_part) = (&old[old_range.clone()], &new[new_range.clone()]);
            for op in capture_diff_slices(Algorithm::Myers, old_part, new_part) {
                let (tag, old_part_range, new_part_range) = op.as_tag_tuple();
                if tag == DiffTag::Equal {
                    for (old, new) in old_part_range.zip(new_part_range) {
                        same(old_range.start + old, new_range.start + new);
                    }
                }
            }
            continue;
        }
        let found = passes.checked_sub(1).and_then(|left| {
            let anchors = anchors_in(old, new, &old_range, &new_range);
            (!anchors.is_empty()).then_some((anchors, left))
        });
        let Some((anchors, left)) = found else {
            // アンカーがない（どの行も、両側のどちらかで 2 回以上出る）。真ん中で割る
            let middle = |range: &Range<usize>| range.start + range.len() / 2;
            let (old_middle, new_middle) = (middle(&old_range), middle(&new_range));
            rest.push((
                old_range.start..old_middle,
                new_range.start..new_middle,
                passes,
            ));
            rest.push((old_middle..old_range.end, new_middle..new_range.end, passes));
            continue;
        };
        // アンカーは対になる。あいだを次の区切りにする
        let mut old_from = old_range.start;
        let mut new_from = new_range.start;
        for (old_at, new_at) in anchors {
            same(old_at, new_at);
            rest.push((old_from..old_at, new_from..new_at, left));
            old_from = old_at + 1;
            new_from = new_at + 1;
        }
        rest.push((old_from..old_range.end, new_from..new_range.end, left));
    }
}

/// 範囲の中で**両側に 1 回だけ出る行**（アンカー）の対を、変更前の位置の順に。
/// 両側で順番が入れ替わっている分は、いちばん長く順番の保てる組だけを残す（[`longest_increasing`]）
fn anchors_in(
    old: &[usize],
    new: &[usize],
    old_range: &Range<usize>,
    new_range: &Range<usize>,
) -> Vec<(usize, usize)> {
    /// 範囲の中で、その行が出た回数と、最後に出た位置
    #[derive(Default)]
    struct Seen {
        old: usize,
        new: usize,
        old_at: usize,
        new_at: usize,
    }
    let mut seen: HashMap<usize, Seen> = HashMap::new();
    for at in old_range.clone() {
        let entry = seen.entry(old[at]).or_default();
        entry.old += 1;
        entry.old_at = at;
    }
    for at in new_range.clone() {
        let entry = seen.entry(new[at]).or_default();
        entry.new += 1;
        entry.new_at = at;
    }
    let mut anchors: Vec<(usize, usize)> = seen
        .values()
        .filter(|seen| seen.old == 1 && seen.new == 1)
        .map(|seen| (seen.old_at, seen.new_at))
        .collect();
    // 表を回る順は決まっていないので、ここで位置の順にそろえる（同じテキストなら同じ差分になるように）
    anchors.sort_unstable();
    longest_increasing(&anchors)
}

/// 変更前の位置の順に並んだ対から、変更後の位置も増えていく最長の並びを選ぶ（最長増加部分列）。
/// 選ばなかった対は、両側で順番が入れ替わっている行（どちらを対にしても、もう一方が動いたことになる）
fn longest_increasing(anchors: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // tails[k] = 長さ k+1 の並びのうち、変更後の位置がいちばん小さい末尾（`anchors` の添字）
    let mut tails: Vec<usize> = Vec::new();
    // previous[i] = i を末尾にしたときの、1 つ前の対（`anchors` の添字）
    let mut previous: Vec<Option<usize>> = Vec::with_capacity(anchors.len());
    for (index, &(_, new_at)) in anchors.iter().enumerate() {
        let length = tails.partition_point(|&tail| anchors[tail].1 < new_at);
        previous.push(length.checked_sub(1).map(|last| tails[last]));
        if length == tails.len() {
            tails.push(index);
        } else {
            tails[length] = index;
        }
    }
    let mut chain = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(index) = at {
        chain.push(anchors[index]);
        at = previous[index];
    }
    chain.reverse();
    chain
}

/// `condense` の 1 行。変わっていない行をまとめて省いたところは [`CondensedLine::Skipped`]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CondensedLine {
    Line(LineChange),
    /// 省いた行数
    Skipped(usize),
}

/// 全行の差分（変わっていない行も含む）。変更のまとまりの中では、削除した行を追加した行より先に並べる。
/// 最後の改行の有無が違えば、改行で終わらない側の最後の行を変更にする
#[must_use]
pub(crate) fn lines(old: &str, new: &str) -> LineDiff {
    lines_up_to(old, new, LINE_CHUNK)
}

/// [`lines`] の中身。一度に Myers へ渡す行の数の上限を `chunk` にする
/// （テストでは小さくして、区切って比べる道を通す）
#[must_use]
fn lines_up_to(old: &str, new: &str, chunk: usize) -> LineDiff {
    let missing_newline = missing_newline(old, new);
    let old_lines = split(old);
    let new_lines = split(new);
    let old_keys = keys(old, &old_lines, missing_newline == Some(DiffSide::Old));
    let new_keys = keys(new, &new_lines, missing_newline == Some(DiffSide::New));
    // 同じ中身の行に同じ番号を振ってから比べる（Myers の内側で文字列を比べず、整数を比べる）
    let (removed, inserted) = changed_keys(&old_keys, &new_keys, chunk);

    let mut changes = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    let mut old_lines = old_lines.into_iter().zip(removed).enumerate().peekable();
    let mut new_lines = new_lines.into_iter().zip(inserted).enumerate().peekable();
    loop {
        if let Some((o, (line, _))) = old_lines.next_if(|(_, (_, removed))| *removed) {
            changes.push(LineChange::Removed { old: o + 1, line });
        } else if let Some((n, (line, _))) = new_lines.next_if(|(_, (_, inserted))| *inserted) {
            changes.push(LineChange::Added { new: n + 1, line });
        } else if let (Some((o, (line, _))), Some((n, _))) = (old_lines.next(), new_lines.next()) {
            changes.push(LineChange::Same {
                old: o + 1,
                new: n + 1,
                line,
            });
        } else {
            break;
        }
    }
    LineDiff {
        changes,
        missing_newline,
    }
}

/// 変更の前後 `context` 行だけを残し、それ以外の変わっていない行は [`CondensedLine::Skipped`] にまとめる。
/// 変更がなければ空。
#[must_use]
pub(crate) fn condense(all: Vec<LineChange>, context: usize) -> Vec<CondensedLine> {
    let changed: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, line)| !matches!(line, LineChange::Same { .. }))
        .map(|(index, _)| index)
        .collect();
    if changed.is_empty() {
        return Vec::new();
    }
    // 変更の前後 context 行に印を付ける。changed は昇順なので、印を付けた終わりから先だけ見ればよい
    let last = all.len() - 1;
    let mut keep = vec![false; all.len()];
    let mut marked_until = 0;
    for index in changed {
        let from = index.saturating_sub(context).max(marked_until);
        let to = index.saturating_add(context).min(last);
        if from <= to {
            keep[from..=to].fill(true);
            marked_until = to + 1;
        }
    }

    let mut result = Vec::new();
    let mut skipped = 0;
    for (line, keep) in all.into_iter().zip(keep) {
        if keep {
            if skipped > 0 {
                result.push(CondensedLine::Skipped(skipped));
            }
            skipped = 0;
            result.push(CondensedLine::Line(line));
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        result.push(CondensedLine::Skipped(skipped));
    }
    result
}

// 左右に並べる（GitHub の Split 表示）

/// 左右の片側の 1 行。`line` は、左（削除した行）なら変更前、右（追加した行）なら変更後のテキストの中
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitHalf {
    /// 1 始まり
    pub number: usize,
    pub line: Range<usize>,
    /// 変わった文字（セルごとに比べたなら、セル）の範囲（行の先頭からのバイトオフセット）。左右で対になる行があるときだけ
    pub changed: Vec<Range<usize>>,
}

impl SplitHalf {
    /// この行の中身。`source` はこの行のある側のテキスト
    #[must_use]
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        line_text(source, &self.line)
    }
}

/// 変更のまとまりの中の 1 行。左右を 2 つの `Option` で持つと両方 `None` も作れるので、
/// 「両方」「左だけ」「右だけ」の 3 つにした。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pair {
    /// 左が削除、右が追加
    Both { left: SplitHalf, right: SplitHalf },
    /// 削除だけ（右は空欄）
    Removed(SplitHalf),
    /// 追加だけ（左は空欄）
    Added(SplitHalf),
}

impl Pair {
    #[must_use]
    pub fn left(&self) -> Option<&SplitHalf> {
        match self {
            Self::Both { left, .. } | Self::Removed(left) => Some(left),
            Self::Added(_) => None,
        }
    }

    #[must_use]
    pub fn right(&self) -> Option<&SplitHalf> {
        match self {
            Self::Both { right, .. } | Self::Added(right) => Some(right),
            Self::Removed(_) => None,
        }
    }

    /// 左右（削除と追加）を入れ替える。変わった所は、消えた字が増えた字になり、増えた字が消えた字になる
    fn reversed(&self) -> Self {
        match self {
            Self::Both { left, right } => Self::Both {
                left: right.clone(),
                right: left.clone(),
            },
            Self::Removed(side) => Self::Added(side.clone()),
            Self::Added(side) => Self::Removed(side.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// 変わっていない行（`line` は変更前のテキストの中）
    Same {
        old: usize,
        new: usize,
        line: Range<usize>,
    },
    Changed(Pair),
    /// 変わっていない行を省いた（行数）
    Skipped(usize),
    /// 最後の改行がない印。その側の最後の行（削除か追加）がある行のすぐ後ろに置く（相手側は空欄）
    NoNewline(DiffSide),
}

/// `side_by_side` の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBySide {
    pub rows: Vec<Row>,
    pub precision: Precision,
}

/// 行の中を比べるのに使える残りの仕事。1 対の手間は「比べる単位の数の 2 乗」までなので、それを足して数える。
/// 使い切ったら、そこから先の対には文字の印を付けない（時計を読まないので、同じテキストならいつも同じ所で尽きる）
pub(crate) struct Work {
    left: u64,
    /// 仕事が足りず、文字の印を付けなかった対があったか
    skipped: bool,
}

impl Work {
    /// `CHARACTER_WORK` から始める
    pub(crate) fn new() -> Self {
        Self {
            left: CHARACTER_WORK,
            skipped: false,
        }
    }

    /// 上限のない仕事（テストで、全部に印を付けたいとき）
    #[cfg(test)]
    pub(crate) fn unlimited() -> Self {
        Self {
            left: u64::MAX,
            skipped: false,
        }
    }

    /// 使い切った仕事（テストで、印を付けない道を通すとき）
    #[cfg(test)]
    pub(crate) fn exhausted() -> Self {
        Self {
            left: 0,
            skipped: false,
        }
    }

    /// 幅が広すぎて（`CHARACTER_DIFF_LIMIT` 超え）印を付けなかったことを覚える
    fn skip(&mut self) {
        self.skipped = true;
    }

    /// `units` 個の単位を比べる仕事を取る。足りなければ取らずに `false`（印を付けなかったことを覚える）
    fn take(&mut self, units: usize) -> bool {
        let units = units as u64;
        let cost = units.saturating_mul(units);
        if cost > self.left {
            self.skipped = true;
            return false;
        }
        self.left -= cost;
        true
    }

    /// 文字の印を付けきれたか
    fn precision(&self) -> Precision {
        if self.skipped {
            Precision::Coarse
        } else {
            Precision::Exact
        }
    }
}

/// 対になる 2 行の中で、変わった所を比べる単位
#[derive(Clone, Copy)]
pub(crate) enum Unit<'a> {
    /// 書記素（見た目の 1 文字）
    Grapheme,
    /// セル（区切り文字で分けた 1 つ）。持つのは、1 行をセルの範囲（行の先頭からのバイトオフセット。
    /// 区切り文字 1 バイトをはさんで並ぶ）に分ける関数。分けられない行（`None`）のある対は、書記素で比べる
    Cell(&'a dyn Fn(&str) -> Option<Vec<Range<usize>>>),
}

/// 変更前を左、変更後を右に並べる。変更のまとまりの中では削除と追加を順に対にし、対の中で変わった所を `unit` ごとに比べる。
/// 最後の改行の有無が違えば、改行で終わらない側の最後の行の後ろに [`Row::NoNewline`] を置く
#[must_use]
pub(crate) fn side_by_side(old: &str, new: &str, context: usize, unit: Unit<'_>) -> SideBySide {
    side_by_side_up_to(old, new, context, unit, LINE_CHUNK, Work::new())
}

/// [`side_by_side`] の中身。行の区切りの大きさと、行の中を比べる仕事を渡す（テストで小さくするため）
#[must_use]
fn side_by_side_up_to(
    old: &str,
    new: &str,
    context: usize,
    unit: Unit<'_>,
    chunk: usize,
    work: Work,
) -> SideBySide {
    let diff = lines_up_to(old, new, chunk);
    let mut pairing = Pairing {
        old,
        new,
        work,
        unit,
        missing_newline: diff.missing_newline,
        rows: Vec::new(),
        removed: Vec::new(),
        added: Vec::new(),
    };
    for entry in condense(diff.changes, context) {
        match entry {
            CondensedLine::Line(LineChange::Removed { old, line }) => {
                pairing.removed.push((old, line));
            }
            CondensedLine::Line(LineChange::Added { new, line }) => pairing.added.push((new, line)),
            CondensedLine::Line(LineChange::Same { old, new, line }) => {
                pairing.flush();
                pairing.rows.push(Row::Same { old, new, line });
            }
            CondensedLine::Skipped(count) => {
                pairing.flush();
                pairing.rows.push(Row::Skipped(count));
            }
        }
    }
    pairing.flush();
    SideBySide {
        precision: pairing.work.precision(),
        rows: pairing.rows,
    }
}

/// 省いた所（[`Row::Skipped`]）を、変わっていない行に戻す。`rows` は [`side_by_side`] の行、`old` はその変更前のテキスト。
/// 結果は、同じ 2 つのテキストを全行（`context` が `usize::MAX`）で並べた行と同じ。
///
/// 差分は取り直さない。省いた行は変更前と変更後で同じ中身なので、変更前のテキストを、すぐ前の行の終わりから
/// 改行で割って読む（行番号は前の行から数える）
#[must_use]
pub(crate) fn expand(rows: &[Row], old: &str) -> Vec<Row> {
    let skipped: usize = rows
        .iter()
        .map(|row| match row {
            Row::Skipped(count) => *count,
            _ => 0,
        })
        .sum();
    let mut expanded = Vec::with_capacity(rows.len().saturating_add(skipped));
    // 次に来る変更前の行（番号と始まり）と、変更後の行の番号
    let (mut old_number, mut new_number, mut start) = (1, 1, 0);
    for row in rows {
        match row {
            Row::Skipped(count) => {
                for _ in 0..*count {
                    let rest = old.get(start..).unwrap_or_default();
                    let end = start + rest.find('\n').unwrap_or(rest.len());
                    expanded.push(Row::Same {
                        old: old_number,
                        new: new_number,
                        line: start..end,
                    });
                    old_number += 1;
                    new_number += 1;
                    start = end + 1;
                }
                continue;
            }
            Row::Same { old, new, line } => {
                (old_number, new_number, start) = (old + 1, new + 1, line.end + 1);
            }
            Row::Changed(pair) => {
                if let Some(left) = pair.left() {
                    (old_number, start) = (left.number + 1, left.line.end + 1);
                }
                if let Some(right) = pair.right() {
                    new_number = right.number + 1;
                }
            }
            Row::NoNewline(_) => {}
        }
        expanded.push(row.clone());
    }
    expanded
}

/// 比べる向きを逆にした行（変更前と変更後を入れ替える）。`rows` は [`side_by_side`]（か [`expand`]）の行で、
/// 結果の行の範囲は、変わらない行なら新しい変更前（今の変更後）のテキストを指す。
///
/// 比べ直さない: 削除と追加・左と右・最後の改行がない印の側を入れ替え、変わらない行の範囲を引き直す。変わらない行と
/// 省いた行は両方のテキストで同じ中身なので、前の行の終わりから変わらない行の始まりまでのバイト数も両方で同じ。
/// そこで変更後のテキストを読まず、行の数に比例する時間で引き直せる。
///
/// 変わらない行の数（最長共通部分列の長さ）は、逆の向きで比べ直したときと同じ。同じ長さの並べ方がいくつもあるときは、
/// 比べ直したときと違う並べ方になりうる（Myers の選び方は左右で対称でない）
#[must_use]
pub(crate) fn reversed(rows: &[Row]) -> Vec<Row> {
    // 次に来る行の始まり（変更前と変更後のテキストの中）
    let (mut old_next, mut new_next) = (0, 0);
    rows.iter()
        .map(|row| match row {
            Row::Same { old, new, line } => {
                let start = new_next + line.start.saturating_sub(old_next);
                let moved = start..start + line.len();
                (old_next, new_next) = (line.end + 1, moved.end + 1);
                Row::Same {
                    old: *new,
                    new: *old,
                    line: moved,
                }
            }
            Row::Changed(pair) => {
                if let Some(left) = pair.left() {
                    old_next = left.line.end + 1;
                }
                if let Some(right) = pair.right() {
                    new_next = right.line.end + 1;
                }
                Row::Changed(pair.reversed())
            }
            Row::Skipped(count) => Row::Skipped(*count),
            Row::NoNewline(version) => Row::NoNewline(version.other()),
        })
        .collect()
}

/// 左右に並べている途中（たまった削除と追加）
struct Pairing<'a> {
    old: &'a str,
    new: &'a str,
    /// 行の中を比べるのに使える残りの仕事
    work: Work,
    unit: Unit<'a>,
    /// 最後の改行がない側（[`LineDiff::missing_newline`]）
    missing_newline: Option<DiffSide>,
    rows: Vec<Row>,
    removed: Vec<(usize, Range<usize>)>,
    added: Vec<(usize, Range<usize>)>,
}

impl Pairing<'_> {
    /// 対の中に、改行で終わらない最後の行があれば、その側。
    /// 改行で終わらないテキストでは、テキストの終わりで終わる行は最後の行だけ
    fn unterminated(&self, pair: &Pair) -> Option<DiffSide> {
        self.missing_newline.filter(|version| match version {
            DiffSide::Old => pair
                .left()
                .is_some_and(|side| side.line.end == self.old.len()),
            DiffSide::New => pair
                .right()
                .is_some_and(|side| side.line.end == self.new.len()),
        })
    }

    /// 対になる 2 行で変わった所。セルごとに比べるのは、両方の行をセルに分けられたときだけ
    fn changes_within(&mut self, old: &str, new: &str) -> CharacterChanges {
        let cells = match self.unit {
            Unit::Grapheme => None,
            Unit::Cell(split) => split(old).zip(split(new)),
        };
        match cells {
            Some((old_cells, new_cells)) => {
                cell_changes(old, new, &old_cells, &new_cells, &mut self.work)
            }
            None => character_changes(old, new, &mut self.work),
        }
    }

    /// たまった削除と追加を、前から順に対にして並べる
    fn flush(&mut self) {
        let side = |(number, line): (usize, Range<usize>)| SplitHalf {
            number,
            line,
            changed: Vec::new(),
        };
        let mut removed = std::mem::take(&mut self.removed).into_iter();
        let mut added = std::mem::take(&mut self.added).into_iter();
        loop {
            let pair = match (removed.next(), added.next()) {
                (Some(left), Some(right)) => {
                    let changes = self.changes_within(
                        line_text(self.old, &left.1),
                        line_text(self.new, &right.1),
                    );
                    Pair::Both {
                        left: SplitHalf {
                            changed: changes.old,
                            ..side(left)
                        },
                        right: SplitHalf {
                            changed: changes.new,
                            ..side(right)
                        },
                    }
                }
                (Some(left), None) => Pair::Removed(side(left)),
                (None, Some(right)) => Pair::Added(side(right)),
                (None, None) => break,
            };
            let unterminated = self.unterminated(&pair);
            self.rows.push(Row::Changed(pair));
            self.rows.extend(unterminated.map(Row::NoNewline));
        }
    }
}

// 上下に並べる（GitHub の Unified 表示）

/// 上下に並べた 1 行（行の範囲の指す側は [`Row`] と同じ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiedLine {
    Same {
        old: usize,
        new: usize,
        line: Range<usize>,
    },
    Removed(SplitHalf),
    Added(SplitHalf),
    Skipped(usize),
    /// 最後の改行がない印（[`Row::NoNewline`]）
    NoNewline(DiffSide),
}

/// 上下に直している途中の変更のまとまり
#[derive(Default)]
struct Hunk<'a> {
    pairs: Vec<&'a Pair>,
    /// 最後の改行がない側（その側の行の後ろに印を置く）
    no_newline: Option<DiffSide>,
}

impl Hunk<'_> {
    /// 削除した行（変更前に改行がなければ、その印）、追加した行（変更後に改行がなければ、その印）の順に出す。
    /// 改行で終わらない最後の行は、その側でまとまりの最後の行なので、印はその側の行のすぐ後ろになる
    fn flush(&mut self, result: &mut Vec<UnifiedLine>) {
        let marker = |version: DiffSide| {
            (self.no_newline == Some(version)).then_some(UnifiedLine::NoNewline(version))
        };
        let removed = self
            .pairs
            .iter()
            .filter_map(|pair| pair.left())
            .map(|side| UnifiedLine::Removed(side.clone()));
        let added = self
            .pairs
            .iter()
            .filter_map(|pair| pair.right())
            .map(|side| UnifiedLine::Added(side.clone()));
        result.extend(
            removed
                .chain(marker(DiffSide::Old))
                .chain(added)
                .chain(marker(DiffSide::New)),
        );
        self.pairs.clear();
        self.no_newline = None;
    }
}

/// 左右の並びを上下に直す。変更のまとまりごとに、削除した行をすべて出してから追加した行を出す。
#[must_use]
pub(crate) fn unified(rows: &[Row]) -> Vec<UnifiedLine> {
    let mut result = Vec::with_capacity(rows.len());
    let mut hunk = Hunk::default();
    for row in rows {
        match row {
            Row::Changed(pair) => hunk.pairs.push(pair),
            Row::NoNewline(version) => hunk.no_newline = Some(*version),
            Row::Same { old, new, line } => {
                hunk.flush(&mut result);
                result.push(UnifiedLine::Same {
                    old: *old,
                    new: *new,
                    line: line.clone(),
                });
            }
            Row::Skipped(count) => {
                hunk.flush(&mut result);
                result.push(UnifiedLine::Skipped(*count));
            }
        }
    }
    hunk.flush(&mut result);
    result
}

/// 追加した行数と削除した行数
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: usize,
    pub removed: usize,
}

#[must_use]
pub(crate) fn counts(rows: &[Row]) -> Counts {
    rows.iter()
        .filter_map(|row| match row {
            Row::Changed(pair) => Some(pair),
            _ => None,
        })
        .fold(Counts::default(), |total, pair| Counts {
            added: total.added + usize::from(pair.right().is_some()),
            removed: total.removed + usize::from(pair.left().is_some()),
        })
}

/// 変更のまとまり（続けて変わった行の集まり）の数。変わっていない行と省いた行で切れ、最後の改行がない印では
/// 切れない（[`unified`] がまとまりを並べ直すときと同じ切り方）
#[must_use]
pub(crate) fn hunks(rows: &[Row]) -> usize {
    let (count, _) = rows
        .iter()
        .fold((0, false), |(count, inside), row| match row {
            Row::Changed(_) => (count + usize::from(!inside), true),
            Row::NoNewline(_) => (count, inside),
            Row::Same { .. } | Row::Skipped(_) => (count, false),
        });
    count
}

/// 対になる 2 行で変わった文字の範囲（バイトオフセット）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterChanges {
    /// 変更前の行で消えた文字
    pub old: Vec<Range<usize>>,
    /// 変更後の行で増えた文字
    pub new: Vec<Range<usize>>,
}

/// 対になる 2 行で、変わった文字の範囲。書記素ごとに比べ、続いている範囲はまとめる。
/// 長すぎる行と、`work` を使い切ってからは比べない（空を返す）。
#[must_use]
pub(crate) fn character_changes(old: &str, new: &str, work: &mut Work) -> CharacterChanges {
    character_changes_up_to(old, new, work, CHARACTER_DIFF_LIMIT)
}

/// [`character_changes`] の中身。比べる書記素の数の合計が `limit` を超える対は比べない
fn character_changes_up_to(
    old: &str,
    new: &str,
    work: &mut Work,
    limit: usize,
) -> CharacterChanges {
    let Some(old_graphemes) = graphemes_up_to(old, limit) else {
        work.skip();
        return CharacterChanges::default();
    };
    let Some(new_graphemes) = graphemes_up_to(new, limit - old_graphemes.len()) else {
        work.skip();
        return CharacterChanges::default();
    };
    if !work.take(old_graphemes.len() + new_graphemes.len()) {
        return CharacterChanges::default();
    }
    let old_texts: Vec<&str> = old_graphemes.iter().map(|&(_, g)| g).collect();
    let new_texts: Vec<&str> = new_graphemes.iter().map(|&(_, g)| g).collect();
    let mut changes = CharacterChanges::default();
    for op in capture_diff_slices(Algorithm::Myers, &old_texts, &new_texts) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if matches!(tag, DiffTag::Delete | DiffTag::Replace) {
            push_merged(
                &mut changes.old,
                byte_range(&old_graphemes, old_range, old.len()),
            );
        }
        if matches!(tag, DiffTag::Insert | DiffTag::Replace) {
            push_merged(
                &mut changes.new,
                byte_range(&new_graphemes, new_range, new.len()),
            );
        }
    }
    changes
}

/// 対になる 2 行で、変わったセルの範囲。`old_cells` と `new_cells` は、それぞれの行をセルに分けた範囲
/// （区切り文字 1 バイトをはさんで並ぶ）。セル（テキストにあるそのまま）を 1 つの単位として比べる。
///
/// - 変わったセルは、セルを丸ごと（続けて変わったセルは、あいだの区切り文字も）
/// - 足したセル・消したセルは、区切り文字ごと（後ろにセルがあれば後ろの区切り文字、行の最後のセルなら前の区切り文字）
///
/// こうすると、範囲を除いた残りは、変更前と変更後で同じになる。空のセルは範囲にしない（塗る所がない）。
/// セルの多すぎる行と、`work` を使い切ってからは比べない（空を返す）。
#[must_use]
pub(crate) fn cell_changes(
    old: &str,
    new: &str,
    old_cells: &[Range<usize>],
    new_cells: &[Range<usize>],
    work: &mut Work,
) -> CharacterChanges {
    let units = old_cells.len() + new_cells.len();
    if units > CHARACTER_DIFF_LIMIT {
        work.skip();
        return CharacterChanges::default();
    }
    if !work.take(units) {
        return CharacterChanges::default();
    }
    let texts = |line, cells: &[Range<usize>]| -> Vec<&str> {
        cells.iter().map(|cell| line_text(line, cell)).collect()
    };
    let (old_texts, new_texts) = (texts(old, old_cells), texts(new, new_cells));
    let mut changes = CharacterChanges::default();
    for op in capture_diff_slices(Algorithm::Myers, &old_texts, &new_texts) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {}
            DiffTag::Delete => push_cells(&mut changes.old, with_separator(old_cells, old_range)),
            DiffTag::Insert => push_cells(&mut changes.new, with_separator(new_cells, new_range)),
            DiffTag::Replace => {
                push_cells(&mut changes.old, span(old_cells, &old_range));
                push_cells(&mut changes.new, span(new_cells, &new_range));
            }
        }
    }
    changes
}

/// 続いたセル（番号の範囲）の、最初のセルの始まりから最後のセルの終わりまで（外側の区切り文字は含めない）
fn span(cells: &[Range<usize>], range: &Range<usize>) -> Option<Range<usize>> {
    let first = cells.get(range.start)?;
    let last = cells.get(range.end.checked_sub(1)?)?;
    Some(first.start..last.end)
}

/// 続いたセルと、その区切り文字 1 つ: 後ろにセルがあれば後ろの区切り文字まで、なければ前の区切り文字から
/// （行のセルがすべてなら、区切り文字はない）
fn with_separator(cells: &[Range<usize>], range: Range<usize>) -> Option<Range<usize>> {
    let cells_only = span(cells, &range)?;
    let previous = range
        .start
        .checked_sub(1)
        .and_then(|index| cells.get(index));
    Some(match (cells.get(range.end), previous) {
        (Some(next), _) => cells_only.start..next.start,
        (None, Some(previous)) => previous.end..cells_only.end,
        (None, None) => cells_only,
    })
}

/// 空でない範囲を足す（前の範囲と続いていればまとめる）
fn push_cells(ranges: &mut Vec<Range<usize>>, range: Option<Range<usize>>) {
    if let Some(range) = range.filter(|range| !range.is_empty()) {
        push_merged(ranges, range);
    }
}

/// 行の書記素と、その始まりのバイトオフセット。`limit` 個を超えるなら `None`。
/// 長い行（1 行が数 MB）で書記素を全部集めないよう、超えたところで集めるのをやめる
fn graphemes_up_to(line: &str, limit: usize) -> Option<Vec<(usize, &str)>> {
    let graphemes: Vec<(usize, &str)> = line
        .grapheme_indices(true)
        .take(limit.saturating_add(1))
        .collect();
    (graphemes.len() <= limit).then_some(graphemes)
}

/// 書記素の番号の範囲を、バイトの範囲にする
fn byte_range(graphemes: &[(usize, &str)], range: Range<usize>, length: usize) -> Range<usize> {
    let offset = |index: usize| graphemes.get(index).map_or(length, |&(offset, _)| offset);
    offset(range.start)..offset(range.end)
}

/// 前の範囲と続いていればまとめる
fn push_merged(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if last.end == range.start => last.end = range.end,
        _ => ranges.push(range),
    }
}

/// 改行で分けた行の範囲（改行は含めない）。末尾の改行の後ろは行にしない。空のテキストは 0 行。
fn split(text: &str) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        lines.push(start..at);
        start = at + 1;
    }
    if start < text.len() {
        lines.push(start..text.len());
    }
    lines
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "範囲が 1 つだけの期待値をそのまま書く"
)]
mod tests;
