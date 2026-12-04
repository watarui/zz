//! Finder などから「このアプリで開く」で渡されたファイル（`file://` の URL）。

use std::path::PathBuf;

/// `file:///Users/a/b%20c.txt` をパスにする。`file://` でないものや、壊れた `%` があれば `None`
pub fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // `file://localhost/...` も受け付ける
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = percent_decode(rest.as_bytes())?;
    let text = String::from_utf8(bytes).ok()?;
    Some(PathBuf::from(text))
}

fn percent_decode(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((&byte, tail)) = rest.split_first() {
        if byte == b'%' {
            let [high, low, tail @ ..] = tail else {
                return None;
            };
            let hex = |b: u8| char::from(b).to_digit(16);
            let value = hex(*high)? * 16 + hex(*low)?;
            out.push(u8::try_from(value).ok()?);
            rest = tail;
        } else {
            out.push(byte);
            rest = tail;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_url_to_path() {
        assert_eq!(
            file_path("file:///tmp/a%20b.txt"),
            Some(PathBuf::from("/tmp/a b.txt"))
        );
        assert_eq!(
            file_path("file:///tmp/%E3%81%82.csv"),
            Some(PathBuf::from("/tmp/あ.csv"))
        );
        assert_eq!(
            file_path("file://localhost/tmp/x"),
            Some(PathBuf::from("/tmp/x"))
        );
    }

    #[test]
    fn ignores_non_file_or_malformed_urls() {
        assert_eq!(file_path("https://example.com/a"), None);
        assert_eq!(file_path("file:///tmp/%2"), None);
        assert_eq!(file_path("file:///tmp/%zz"), None);
        assert_eq!(file_path("file://host/tmp/x"), None);
    }
}
