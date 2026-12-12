//! プレビューの画像とリンクの在りか。ネットに出るか・OS に渡すかを決める判断をここに集める
//! （画像を読んで GPUI の画像にするのと、OS にリンクを開いてもらうのは Shell）。
//!
//! - 画像（[`locate_image`]）: ネットの画像は読み込まない。埋め込みの画像（`data:`）は中身を読む。ほかはディスクの
//!   ファイルとして探し、相対パスはファイルのあるフォルダから探す（無題のタブでは探さない）
//! - リンク（[`outside_scheme`]）: `http(s)` と `mailto:` だけを OS に開いてもらう

use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;

/// 画像の在りか
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageLocation {
    /// ネットの画像（`http(s)://`・`//`。読み込まない）
    Web,
    /// 埋め込みの画像（`data:`。中身を読むのは Shell）
    Embedded,
    /// ディスクのファイル（`%20` などを戻し、相対パスはフォルダにつないだもの）
    Path(PathBuf),
}

/// 画像の在りか。`folder` は相対パスを探すフォルダ（ファイルのあるフォルダ）。相対パスで、探すフォルダがない
/// （無題のタブ）なら `None`
#[must_use]
pub fn locate_image(uri: &str, folder: Option<&Path>) -> Option<ImageLocation> {
    if is_web(uri) {
        return Some(ImageLocation::Web);
    }
    if has_scheme(uri, "data:") {
        return Some(ImageLocation::Embedded);
    }
    // Markdown の在りかは URL の書き方なので、`%20` などは戻す
    let decoded =
        percent_decode_str(uri.strip_prefix("file://").unwrap_or(uri)).decode_utf8_lossy();
    let path = Path::new(decoded.as_ref());
    if path.is_absolute() {
        return Some(ImageLocation::Path(path.to_path_buf()));
    }
    folder.map(|folder| ImageLocation::Path(folder.join(path)))
}

/// OS に開いてもらうリンクなら、その scheme の名前（`http(s)` と `mailto:`）。ほかは `None`
#[must_use]
pub fn outside_scheme(url: &str) -> Option<&'static str> {
    let lower = url.trim_start().to_ascii_lowercase();
    [
        ("http", "http://"),
        ("https", "https://"),
        ("mailto", "mailto:"),
    ]
    .into_iter()
    .find(|(_, head)| lower.starts_with(head))
    .map(|(scheme, _)| scheme)
}

/// `scheme`（小文字で `:` まで）で始まる在りかか（大文字小文字は問わない）
fn has_scheme(uri: &str, scheme: &str) -> bool {
    uri.trim_start()
        .get(..scheme.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
}

/// 外（ネット）の在りかか
fn is_web(uri: &str) -> bool {
    let lower = uri.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(location: Option<ImageLocation>) -> Option<PathBuf> {
        match location {
            Some(ImageLocation::Path(path)) => Some(path),
            _ => None,
        }
    }

    #[test]
    fn images_come_from_the_file_folder() {
        let folder = Some(Path::new("/docs"));
        let found = |uri| path(locate_image(uri, folder));
        assert_eq!(found("img/a.png"), Some(PathBuf::from("/docs/img/a.png")));
        assert_eq!(found("/abs/b.png"), Some(PathBuf::from("/abs/b.png")));
        assert_eq!(
            found("file:///abs/c.png"),
            Some(PathBuf::from("/abs/c.png"))
        );
        // 無題のタブでは、相対パスの画像は探さない（絶対パスは探す）
        assert_eq!(locate_image("a.png", None), None);
        assert_eq!(
            path(locate_image("/abs/b.png", None)),
            Some(PathBuf::from("/abs/b.png"))
        );
    }

    #[test]
    fn images_never_come_from_the_web() {
        for web in [
            "https://example.com/a.png",
            "HTTP://x/y.png",
            "//cdn/z.png",
            " https://example.com/a.png",
        ] {
            assert_eq!(
                locate_image(web, Some(Path::new("/docs"))),
                Some(ImageLocation::Web),
                "{web}"
            );
            assert_eq!(locate_image(web, None), Some(ImageLocation::Web), "{web}");
        }
    }

    #[test]
    fn data_urls_are_embedded_images() {
        for uri in [
            "data:image/png;base64,iVBORw0KGgo=",
            "DATA:image/svg+xml,%3Csvg%3E%3C/svg%3E",
            " data:text/plain,x",
        ] {
            assert_eq!(
                locate_image(uri, None),
                Some(ImageLocation::Embedded),
                "{uri}"
            );
        }
    }

    /// 在りかの `%20` などは戻してから探す
    #[test]
    fn percent_escapes_in_image_paths_are_decoded() {
        let folder = Some(Path::new("/docs"));
        assert_eq!(
            path(locate_image("my%20pics/%E7%94%BB%E5%83%8F.png", folder)),
            Some(PathBuf::from("/docs/my pics/画像.png"))
        );
        assert_eq!(
            path(locate_image("file:///a%20b/c.png", folder)),
            Some(PathBuf::from("/a b/c.png"))
        );
    }

    #[test]
    fn only_web_and_mail_links_open_outside() {
        assert_eq!(outside_scheme("https://example.com"), Some("https"));
        assert_eq!(outside_scheme(" HTTP://example.com"), Some("http"));
        assert_eq!(outside_scheme("mailto:someone@example.com"), Some("mailto"));
        assert_eq!(outside_scheme("other.md"), None);
        assert_eq!(outside_scheme("httpx://example.com"), None);
        assert_eq!(outside_scheme("file:///etc/passwd"), None);
        assert_eq!(outside_scheme("javascript:alert(1)"), None);
        assert_eq!(outside_scheme("//cdn/z.png"), None);
    }
}
