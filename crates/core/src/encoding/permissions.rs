//! ファイルのアクセス権（`0o644` など）
//!
//! アクセス権は [`FileMode`] で持つ。ファイルの種類のビット（`0o100000` など）は作るときに落とし、
//! 権限と特殊ビット（setuid / setgid / sticky）の 12 ビットだけを持つ。

use std::fmt;

/// ファイルのアクセス権（下位 12 ビット）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileMode(u32);

impl FileMode {
    /// よく使う値（ステータスバーのメニューに出す）
    pub const PRESETS: [Self; 4] = [Self(0o644), Self(0o600), Self(0o755), Self(0o700)];

    /// `stat` の `st_mode` などから作る。ファイルの種類のビットは捨てる（total function）
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & 0o7777)
    }

    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// 入力された 3〜4 桁の 8 進数（`644` `0755`、前後の空白は無視）。不正なら `None`。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        let valid =
            (3..=4).contains(&trimmed.len()) && trimmed.bytes().all(|b| (b'0'..=b'7').contains(&b));
        valid
            .then(|| u32::from_str_radix(trimmed, 8).ok())
            .flatten()
            .map(Self::from_bits)
    }

    /// `644` のような 8 進数の表記（特殊ビットがあれば 4 桁）。[`FileMode::parse`] で読み戻せる
    #[must_use]
    pub fn octal(self) -> String {
        // 最小の桁数が 3 なので、特殊ビットがあればそのまま 4 桁になる
        format!("{:03o}", self.0)
    }

    /// `-rw-r--r--` のような表記
    #[must_use]
    pub fn symbolic(self) -> String {
        // (読み, 書き, 実行, 特殊ビット, 特殊ビットの文字) を所有者・グループ・その他の順に
        let classes = [
            (0o400, 0o200, 0o100, 0o4000, 's'),
            (0o040, 0o020, 0o010, 0o2000, 's'),
            (0o004, 0o002, 0o001, 0o1000, 't'),
        ];
        let bit = |mask: u32, c: char| if self.0 & mask == 0 { '-' } else { c };
        std::iter::once('-')
            .chain(classes.into_iter().flat_map(|(r, w, x, special, mark)| {
                let execute = match (self.0 & x != 0, self.0 & special != 0) {
                    (true, true) => mark,
                    (false, true) => mark.to_ascii_uppercase(),
                    (true, false) => 'x',
                    (false, false) => '-',
                };
                [bit(r, 'r'), bit(w, 'w'), execute]
            }))
            .collect()
    }

    /// 誰かが実行できるか
    #[must_use]
    pub const fn is_executable(self) -> bool {
        self.0 & 0o111 != 0
    }

    /// 実行できるなら実行権をすべて外し、できないなら読める人に実行権を付ける
    /// （`644` ⇄ `755`、`600` ⇄ `700`）
    #[must_use]
    pub const fn toggling_executable(self) -> Self {
        if self.is_executable() {
            Self(self.0 & !0o111)
        } else {
            // 読み取りのビット（0o444）を 2 つ右にずらすと、同じ人の実行のビットになる
            Self(self.0 | (self.0 & 0o444) >> 2)
        }
    }
}

impl fmt::Display for FileMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.octal())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn mode(bits: u32) -> FileMode {
        FileMode::from_bits(bits)
    }

    #[test]
    fn formats_octal_and_symbolic() {
        assert_eq!(mode(0o644).octal(), "644");
        assert_eq!(mode(0o600).octal(), "600");
        assert_eq!(mode(0o7).octal(), "007");
        assert_eq!(mode(0o4755).octal(), "4755");
        assert_eq!(mode(0o777).octal(), "777");
        assert_eq!(mode(0o1000).to_string(), "1000");
        assert_eq!(mode(0o644).bits(), 0o644);
        assert_eq!(
            mode(0o100_644).octal(),
            "644",
            "ファイルの種類のビットは無視する"
        );
        assert_eq!(mode(0o644).symbolic(), "-rw-r--r--");
        assert_eq!(mode(0o755).symbolic(), "-rwxr-xr-x");
        assert_eq!(mode(0o600).symbolic(), "-rw-------");
        assert_eq!(mode(0o4755).symbolic(), "-rwsr-xr-x");
        assert_eq!(mode(0o1644).symbolic(), "-rw-r--r-T");
    }

    #[test]
    fn parses_input() {
        assert_eq!(FileMode::parse("644"), Some(mode(0o644)));
        assert_eq!(FileMode::parse(" 0755 "), Some(mode(0o755)));
        assert_eq!(FileMode::parse("2755"), Some(mode(0o2755)));
        assert_eq!(FileMode::parse("648"), None);
        assert_eq!(FileMode::parse("64"), None);
        assert_eq!(FileMode::parse("rwx"), None);
    }

    #[test]
    fn toggles_executable() {
        assert_eq!(mode(0o644).toggling_executable(), mode(0o755));
        assert_eq!(mode(0o600).toggling_executable(), mode(0o700));
        assert_eq!(mode(0o755).toggling_executable(), mode(0o644));
        assert_eq!(mode(0o700).toggling_executable(), mode(0o600));
        assert_eq!(
            mode(0o744).toggling_executable(),
            mode(0o644),
            "一部でも実行できるなら外す"
        );
        assert!(!mode(0o644).is_executable());
        assert!(mode(0o744).is_executable());
    }

    proptest! {
        /// 8 進数の表記は読み戻すと同じ値になる
        #[test]
        fn octal_form_parses_back(bits in 0u32..0o10000) {
            prop_assert_eq!(FileMode::parse(&mode(bits).octal()), Some(mode(bits)));
        }

        /// 実行権のない状態からは、2 回切り替えると元に戻る
        #[test]
        fn toggling_executable_twice_restores_original(bits in 0u32..0o10000) {
            let start = mode(bits & !0o111);
            prop_assert_eq!(start.toggling_executable().toggling_executable(), start);
        }

        /// 記号の表記はいつも 10 文字
        #[test]
        fn symbolic_form_is_ten_chars(bits: u32) {
            prop_assert_eq!(mode(bits).symbolic().chars().count(), 10);
        }
    }
}
