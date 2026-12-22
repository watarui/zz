//! 行の字下げを 1 段ずらす（`>` `<`）

use crate::config::TabWidth;

/// 字下げをずらす向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    /// 1 段深くする（`>`）
    Indent,
    /// 1 段浅くする（`<`）
    Outdent,
}

/// 1 行を 1 段字下げする / 戻す。タブで字下げした行はタブ 1 つ、ほかは空白 `width` 個。空の行には足さない。
/// 字下げしてから戻すと元に戻る
#[must_use]
pub fn shift_line(content: &str, shift: Shift, width: TabWidth) -> String {
    let width = width.get();
    match (shift, content.strip_prefix('\t')) {
        (Shift::Indent, _) if content.is_empty() => String::new(),
        (Shift::Indent, Some(_)) => format!("\t{content}"),
        (Shift::Indent, None) => format!("{}{content}", " ".repeat(width)),
        (Shift::Outdent, Some(rest)) => rest.to_string(),
        (Shift::Outdent, None) => {
            let spaces = content
                .bytes()
                .take(width)
                .take_while(|&b| b == b' ')
                .count();
            content[spaces..].to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn indent_adds_spaces_or_one_tab_but_not_to_empty_lines() {
        let indent = |content| shift_line(content, Shift::Indent, TabWidth::DEFAULT);
        assert_eq!(indent("a"), "    a");
        assert_eq!(indent("\ta"), "\t\ta");
        assert_eq!(indent(""), "");
    }

    #[test]
    fn outdent_removes_up_to_width_spaces_or_one_tab() {
        let outdent = |content| shift_line(content, Shift::Outdent, TabWidth::DEFAULT);
        assert_eq!(outdent("      a"), "  a");
        assert_eq!(outdent("  a"), "a");
        assert_eq!(outdent("\t\ta"), "\ta");
        assert_eq!(outdent("a"), "a");
    }

    proptest! {
        /// 字下げしてから戻すと元の行に戻る
        #[test]
        fn outdent_undoes_indent(content in "[ \ta-zあ]{0,12}", width in 1usize..=16) {
            let width = TabWidth::new(width).unwrap();
            let indented = shift_line(&content, Shift::Indent, width);
            prop_assert_eq!(shift_line(&indented, Shift::Outdent, width), content);
        }
    }
}
