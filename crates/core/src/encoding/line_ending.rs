//! 保存時の改行コード。メモリ上は常に LF で持つ。

use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnding {
    Lf,
    Crlf,
    Cr,
}

impl LineEnding {
    pub const ALL: [Self; 3] = [Self::Lf, Self::Crlf, Self::Cr];

    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Cr => "CR",
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// 最初に現れた改行を返す。改行がなければ `None`。
    #[must_use]
    pub fn detect(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let index = bytes.iter().position(|&b| b == b'\n' || b == b'\r')?;
        Some(match (bytes[index], bytes.get(index + 1)) {
            (b'\n', _) => Self::Lf,
            (_, Some(b'\n')) => Self::Crlf,
            _ => Self::Cr,
        })
    }

    /// CRLF と CR を LF にそろえる。CR がなければ写さない（大きいファイルの読み込みで全文を写さないため）
    #[must_use]
    pub fn normalize(text: &str) -> Cow<'_, str> {
        if !text.contains('\r') {
            return Cow::Borrowed(text);
        }
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    }

    /// LF をこの改行コードに置き換える。
    #[must_use]
    pub fn apply(self, text: &str) -> String {
        text.replace('\n', self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_normalizes_line_endings() {
        assert_eq!(LineEnding::detect("abc"), None);
        assert_eq!(LineEnding::detect("a\r\nb\nc"), Some(LineEnding::Crlf));
        assert_eq!(LineEnding::detect("a\rb\r\n"), Some(LineEnding::Cr));
        assert_eq!(LineEnding::detect("a\nb\r\n"), Some(LineEnding::Lf));
        assert_eq!(LineEnding::detect("a\r"), Some(LineEnding::Cr));
        assert_eq!(LineEnding::normalize("a\r\nb\rc\n\r\r\n"), "a\nb\nc\n\n\n");
        assert_eq!(LineEnding::Cr.apply("a\nb\n"), "a\rb\r");
        assert_eq!(LineEnding::Crlf.apply("a\n\nb"), "a\r\n\r\nb");
        assert_eq!(LineEnding::Lf.apply("a\nb"), "a\nb");
    }

    #[test]
    fn normalizing_text_without_cr_does_not_copy() {
        assert!(matches!(
            LineEnding::normalize("a\nb\n"),
            Cow::Borrowed("a\nb\n")
        ));
        assert!(matches!(LineEnding::normalize(""), Cow::Borrowed("")));
        assert!(matches!(LineEnding::normalize("a\r\nb"), Cow::Owned(_)));
    }

    #[test]
    fn display_names() {
        let names: Vec<&str> = LineEnding::ALL.iter().map(|e| e.display_name()).collect();
        assert_eq!(names, ["LF", "CRLF", "CR"]);
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        proptest! {
            /// LF にそろえるのは冪等で、結果に CR は残らない
            #[test]
            fn normalization_is_idempotent(text in "[a\r\nあ]*") {
                let once = LineEnding::normalize(&text);
                prop_assert!(!once.contains('\r'));
                prop_assert_eq!(LineEnding::normalize(&once), once.clone());
            }

            /// LF だけのテキストは、どの改行コードにしてから LF に戻しても元に戻る
            #[test]
            fn line_ending_conversion_round_trips(text in "[a\nあ😀]*") {
                for ending in LineEnding::ALL {
                    let applied = ending.apply(&text);
                    prop_assert_eq!(LineEnding::normalize(&applied), text.as_str());
                }
            }
        }
    }
}
