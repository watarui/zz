//! 保存・読み込みに使う文字コード

/// 保存・読み込みに使う文字コード。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Windows の CP932 相当（機種依存文字を含む）
    ShiftJis,
    EucJp,
}

impl TextEncoding {
    pub const ALL: [Self; 6] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::ShiftJis,
        Self::EucJp,
    ];

    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 (BOM)",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::ShiftJis => "Shift_JIS",
            Self::EucJp => "EUC-JP",
        }
    }

    /// 先頭に付ける BOM。
    #[must_use]
    pub fn byte_order_mark(self) -> &'static [u8] {
        match self {
            Self::Utf8Bom => &[0xEF, 0xBB, 0xBF],
            Self::Utf16Le => &[0xFF, 0xFE],
            Self::Utf16Be => &[0xFE, 0xFF],
            Self::Utf8 | Self::ShiftJis | Self::EucJp => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// メニューやステータスバーで見分けられるよう、名前はすべて違う
    #[test]
    fn display_names_are_distinct() {
        let mut names: Vec<&str> = TextEncoding::ALL.map(TextEncoding::display_name).to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TextEncoding::ALL.len());
    }

    /// BOM を付けるのは、名前に BOM が付くものと UTF-16 だけ
    #[test]
    fn only_bom_and_utf16_encodings_write_a_byte_order_mark() {
        for encoding in TextEncoding::ALL {
            let name = encoding.display_name();
            let expected = name.contains("BOM") || name.starts_with("UTF-16");
            assert_eq!(!encoding.byte_order_mark().is_empty(), expected, "{name}");
        }
    }
}
