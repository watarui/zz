//! 版の取り出しと、`Info.plist` への差し込み（純粋関数）。

/// `Info.plist` のひな形で、版を入れる場所に書いておく文字列
pub const VERSION_PLACEHOLDER: &str = "__VERSION__";

/// `Cargo.toml` の `[package]` の `version = "…"` を読む。
///
/// TOML の解析器は使わない（依存を増やさない）。`[package]` の節の中の、最初の `version` の行だけを見る
pub fn package_version(manifest: &str) -> Option<String> {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[package]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| {
            let value = line
                .strip_prefix("version")?
                .trim_start()
                .strip_prefix('=')?;
            let version = value.trim().strip_prefix('"')?.split('"').next()?;
            (!version.is_empty()).then(|| version.to_string())
        })
}

/// ひな形の版の場所に `version` を入れる
pub fn with_version(template: &str, version: &str) -> String {
    template.replace(VERSION_PLACEHOLDER, version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version_from_package_section_only() {
        let manifest = "[workspace]\nversion = \"9.9.9\"\n\n[package]\nname = \"zz\"\nversion = \"0.2.1\"\n\n[dependencies]\nversion = \"1\"\n";
        assert_eq!(package_version(manifest), Some("0.2.1".to_string()));
    }

    #[test]
    fn missing_or_empty_version_is_none() {
        assert_eq!(package_version("[package]\nname = \"zz\"\n"), None);
        assert_eq!(package_version("[package]\nversion = \"\"\n"), None);
        assert_eq!(package_version("[dependencies]\nversion = \"1\"\n"), None);
        // 版を workspace から継ぐ書き方は読まない（zz は使っていない）
        assert_eq!(
            package_version("[package]\nversion.workspace = true\n"),
            None
        );
    }

    #[test]
    fn repository_manifest_and_plist_agree_with_this_module() {
        let manifest = include_str!("../../Cargo.toml");
        let version = package_version(manifest).unwrap();
        let template = include_str!("../../bundle/Info.plist");
        // 版は 2 か所（表示用とビルド番号）に入る
        assert_eq!(template.matches(VERSION_PLACEHOLDER).count(), 2);
        let plist = with_version(template, &version);
        assert!(!plist.contains(VERSION_PLACEHOLDER));
        assert_eq!(
            plist
                .matches(&format!("<string>{version}</string>"))
                .count(),
            2
        );
    }
}
