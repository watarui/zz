//! 差分ビューアの状態（比べる 2 つのテキスト・並べ方・どこまで出すか）。
//!
//! 計算は [`crate::transform::line_diff`]。ここは表示の切り替えを持ち、切り替えたら行を作り直す。
//! 行はテキストと切り替えだけで決まるので、作り直した結果を持っておく（描くたびに計算しない）。
//! 入力は切り替えだけで、外にしてほしいことはないので、`Command` は返さない。

use crate::transform::line_diff::{self, Counts, Row, UnifiedLine};

/// 並べ方（GitHub と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// 上下に（削除した行の下に追加した行）
    Unified,
    /// 左右に（左が変更前、右が変更後）
    Split,
}

/// どこまで出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// 変更の前後の数行だけ（それ以外はまとめて省く）
    Changes,
    /// 全行
    All,
}

/// 比べる向き。画面では名前の並び（左・右）は変えず、矢印の向きで示す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// 左が変更前、右が変更後（`左 → 右`）
    LeftToRight,
    /// 右が変更前、左が変更後（`左 ← 右`）
    RightToLeft,
}

/// 比べるテキストの片方
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// タブなどに出す名前
    pub title: String,
    pub text: String,
}

/// 描く行。並べ方ごとに行の形が違うので sum type にした
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lines {
    Unified(Vec<UnifiedLine>),
    Split(Vec<Row>),
}

impl Lines {
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Unified(lines) => lines.len(),
            Self::Split(rows) => rows.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone)]
pub struct Diff {
    old: Side,
    new: Side,
    direction: Direction,
    layout: Layout,
    scope: Scope,
    lines: Lines,
    counts: Counts,
}

impl Diff {
    /// `old`（変更前）と `new`（変更後）を比べる。最初は上下に、変更箇所だけを出す
    #[must_use]
    pub fn new(old: Side, new: Side) -> Self {
        Self::build(
            old,
            new,
            Direction::LeftToRight,
            Layout::Unified,
            Scope::Changes,
        )
    }

    fn build(old: Side, new: Side, direction: Direction, layout: Layout, scope: Scope) -> Self {
        let context = match scope {
            Scope::Changes => line_diff::DEFAULT_CONTEXT,
            Scope::All => usize::MAX,
        };
        let rows = line_diff::side_by_side(&old.text, &new.text, context);
        let counts = line_diff::counts(&rows);
        let lines = match layout {
            Layout::Unified => Lines::Unified(line_diff::unified(&rows)),
            Layout::Split => Lines::Split(rows),
        };
        Self {
            old,
            new,
            direction,
            layout,
            scope,
            lines,
            counts,
        }
    }

    /// 並べ方を切り替える
    pub fn toggle_layout(&mut self) {
        let layout = match self.layout {
            Layout::Unified => Layout::Split,
            Layout::Split => Layout::Unified,
        };
        self.rebuild(layout, self.scope);
    }

    /// 変更箇所だけ / 全行を切り替える
    pub fn toggle_scope(&mut self) {
        let scope = match self.scope {
            Scope::Changes => Scope::All,
            Scope::All => Scope::Changes,
        };
        self.rebuild(self.layout, scope);
    }

    /// 比べる向きを逆にする（変更前と変更後を入れ替える）
    pub fn reverse(&mut self) {
        let old = std::mem::replace(&mut self.old, empty());
        let new = std::mem::replace(&mut self.new, empty());
        let direction = match self.direction {
            Direction::LeftToRight => Direction::RightToLeft,
            Direction::RightToLeft => Direction::LeftToRight,
        };
        *self = Self::build(new, old, direction, self.layout, self.scope);
    }

    fn rebuild(&mut self, layout: Layout, scope: Scope) {
        let old = std::mem::replace(&mut self.old, empty());
        let new = std::mem::replace(&mut self.new, empty());
        *self = Self::build(old, new, self.direction, layout, scope);
    }

    #[must_use]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// 画面の左（上）に名前を出す側。向きを逆にしても変わらない
    #[must_use]
    pub fn left(&self) -> &Side {
        match self.direction {
            Direction::LeftToRight => &self.old,
            Direction::RightToLeft => &self.new,
        }
    }

    /// 画面の右（下）に名前を出す側
    #[must_use]
    pub fn right(&self) -> &Side {
        match self.direction {
            Direction::LeftToRight => &self.new,
            Direction::RightToLeft => &self.old,
        }
    }

    #[must_use]
    pub fn old(&self) -> &Side {
        &self.old
    }

    #[must_use]
    pub fn new_side(&self) -> &Side {
        &self.new
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        self.layout
    }

    #[must_use]
    pub fn scope(&self) -> Scope {
        self.scope
    }

    #[must_use]
    pub fn lines(&self) -> &Lines {
        &self.lines
    }

    /// 追加・削除した行数
    #[must_use]
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// 同じ中身か
    #[must_use]
    pub fn is_identical(&self) -> bool {
        self.old.text == self.new.text
    }

    /// タブの名前（`左 ↔ 右`。向きを逆にしても変わらない）
    #[must_use]
    pub fn title(&self) -> String {
        format!("{} ↔ {}", self.left().title, self.right().title)
    }
}

fn empty() -> Side {
    Side {
        title: String::new(),
        text: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(title: &str, text: &str) -> Side {
        Side {
            title: title.to_string(),
            text: text.to_string(),
        }
    }

    fn diff(old: &str, new: &str) -> Diff {
        Diff::new(side("前", old), side("後", new))
    }

    #[test]
    fn 最初は上下に変更箇所だけ() {
        let diff = diff("a\nb\n", "a\nc\n");
        assert_eq!(diff.layout(), Layout::Unified);
        assert_eq!(diff.scope(), Scope::Changes);
        assert_eq!(
            diff.counts(),
            Counts {
                added: 1,
                removed: 1
            }
        );
        assert_eq!(diff.title(), "前 ↔ 後");
        assert!(matches!(diff.lines(), Lines::Unified(_)));
    }

    #[test]
    fn 並べ方を切り替えても行数の数え方は変わらない() {
        let mut diff = diff("a\nb\n", "a\nc\nd\n");
        let counts = diff.counts();
        diff.toggle_layout();
        assert_eq!(diff.layout(), Layout::Split);
        assert!(matches!(diff.lines(), Lines::Split(_)));
        assert_eq!(diff.counts(), counts);
        assert_eq!(diff.old().text, "a\nb\n");
        diff.toggle_layout();
        assert_eq!(diff.layout(), Layout::Unified);
    }

    #[test]
    fn 全行にすると省いた行がなくなる() {
        let old = (1..=20).fold(String::new(), |mut text, n| {
            text.push_str(&n.to_string());
            text.push('\n');
            text
        });
        let new = old.replace("10\n", "ten\n");
        let mut diff = diff(&old, &new);
        let skipped = |diff: &Diff| match diff.lines() {
            Lines::Unified(lines) => lines
                .iter()
                .filter(|line| matches!(line, UnifiedLine::Skipped(_)))
                .count(),
            Lines::Split(_) => 0,
        };
        assert_eq!(skipped(&diff), 2);
        diff.toggle_scope();
        assert_eq!(diff.scope(), Scope::All);
        assert_eq!(skipped(&diff), 0);
        // 20 行のうち 1 行が変わった: 19 行 + 削除 1 + 追加 1
        assert_eq!(diff.lines().len(), 21);
    }

    #[test]
    fn 向きを逆にすると変更前と変更後が入れ替わり名前の並びは変わらない() {
        let mut diff = diff("a\n", "a\nb\n");
        assert_eq!(diff.direction(), Direction::LeftToRight);
        assert_eq!((diff.counts().added, diff.counts().removed), (1, 0));
        diff.reverse();
        assert_eq!(diff.direction(), Direction::RightToLeft);
        assert_eq!((diff.counts().added, diff.counts().removed), (0, 1));
        assert_eq!(diff.old().title, "後");
        assert_eq!(
            (diff.left().title.as_str(), diff.right().title.as_str()),
            ("前", "後")
        );
        assert_eq!(diff.title(), "前 ↔ 後");
        // もう一度逆にすると元に戻る
        diff.reverse();
        assert_eq!(diff.direction(), Direction::LeftToRight);
        assert_eq!((diff.counts().added, diff.counts().removed), (1, 0));
    }

    #[test]
    fn 同じなら行がない() {
        let diff = diff("a\n", "a\n");
        assert!(diff.is_identical());
        assert!(diff.lines().is_empty());
    }
}
