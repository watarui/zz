//! 外部コマンドに渡す `PATH` を組み立てる。
//!
//! macOS で `.app` として（Finder や Dock から）起動すると、ログインシェルの設定（Homebrew など）を通らないので
//! `PATH` が短い。Shell は起動時に 1 回だけログインシェルに `PATH` を出させ、外部コマンド（`:!` と AI）に渡す。
//! ここはその出力の読み方と、読めなかったときの補い方（どちらも純粋な関数）。

/// ログインシェルに出させるときの目印（シェルの設定が前後に何かを書いても、間だけを読む）
pub const BEGIN: &str = "__ZZ_PATH_BEGIN__";
pub const END: &str = "__ZZ_PATH_END__";

/// ログインシェルに渡すコマンド（目印の間に `PATH` を出す）
#[must_use]
pub fn print_command() -> String {
    format!("printf '{BEGIN}'; /usr/bin/printenv PATH; printf '{END}'")
}

/// 出力から目印の間の `PATH` を取り出す。目印がない・空なら `None`
#[must_use]
pub fn extract(output: &str) -> Option<&str> {
    let (_, rest) = output.split_once(BEGIN)?;
    let (path, _) = rest.split_once(END)?;
    let path = path.trim();
    (!path.is_empty()).then_some(path)
}

/// 読めなかったときの補い: 今の `PATH` の後ろに、よく使う場所のうち、あって（`exists`）まだ入っていないものを足す
#[must_use]
pub fn with_fallback(current: &str, home: Option<&str>, exists: impl Fn(&str) -> bool) -> String {
    let mut entries: Vec<String> = current
        .split(':')
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect();
    let mut candidates: Vec<String> = ["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"]
        .map(str::to_string)
        .to_vec();
    if let Some(home) = home.filter(|home| !home.is_empty()) {
        let home = home.trim_end_matches('/');
        candidates.push(format!("{home}/.local/bin"));
        candidates.push(format!("{home}/.cargo/bin"));
    }
    for candidate in candidates {
        if !entries.contains(&candidate) && exists(&candidate) {
            entries.push(candidate);
        }
    }
    entries.join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_path_between_the_marks() {
        let output = format!("motd\n{BEGIN}/opt/homebrew/bin:/usr/bin\n{END}\x1b]0;\x07");
        assert_eq!(extract(&output), Some("/opt/homebrew/bin:/usr/bin"));
    }

    #[test]
    fn missing_marks_or_an_empty_path_give_nothing() {
        assert_eq!(extract("/usr/bin"), None);
        assert_eq!(extract(&format!("{BEGIN}/usr/bin")), None);
        assert_eq!(extract(&format!("{BEGIN}\n{END}")), None);
        assert_eq!(extract(&format!("{END}/usr/bin{BEGIN}")), None);
    }

    #[test]
    fn the_command_prints_the_marks() {
        let command = print_command();
        assert!(command.starts_with(&format!("printf '{BEGIN}'")));
        assert!(command.ends_with(&format!("printf '{END}'")));
    }

    #[test]
    fn fallback_appends_existing_places_that_are_missing() {
        let exists = |path: &str| path != "/opt/homebrew/sbin";
        assert_eq!(
            with_fallback("/usr/bin:/usr/local/bin", Some("/Users/a/"), exists),
            "/usr/bin:/usr/local/bin:/opt/homebrew/bin:/Users/a/.local/bin:/Users/a/.cargo/bin"
        );
    }

    #[test]
    fn fallback_without_home_or_places_keeps_the_path() {
        assert_eq!(
            with_fallback("/usr/bin::/bin", None, |_| false),
            "/usr/bin:/bin"
        );
        assert_eq!(
            with_fallback("", Some(""), |_| true),
            "/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin"
        );
    }
}
