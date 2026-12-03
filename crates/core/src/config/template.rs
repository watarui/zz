//! 設定ファイルがないときに書くひな形。
//!
//! 今の画面で効くキーだけを、デフォルト値で書く（効かないキーを書くと、変えても何も起きずに迷うため）。
//! ひな形を読むとデフォルト値の設定になることを、テストで確かめる。

/// `config.toml` のひな形
pub const TEMPLATE: &str = r##"# zz の設定。保存するとすぐ反映する。
# 消したキーはデフォルト値になり、不正な値はステータスバーに知らせてデフォルト値のまま動く。

[theme]
appearance = "system"            # 配色: "system"（OS に合わせる）/ "dark" / "light"
preset = "One"                   # テーマ。設定フォルダの themes/ に置いたテーマファイルの名前も使える
# selection = "#3b82f6"          # 選択範囲の色（半透明で重ねる。省略時は青）

[editor]
tab_width = 4                    # タブの幅（1〜16）
soft_wrap = true                 # 折り返す（:set wrap / nowrap でタブごとに変えられる）
line_numbers = true              # 行番号（:set number / nonumber）

[vim]
enabled = true                   # Vim の操作（ステータスバーのモード表示を押しても切り替わる）
mode_colors = true               # モード表示をモードごとの色にする
escape_sequences = ["jk", "kj"]  # Insert モードから抜ける 2 文字（空の配列で使わない）
escape_timeout_ms = 200          # 2 文字目を待つ時間（ミリ秒）

[invisibles]
show = false                     # 不可視文字を出す（:set list / nolist）
tab = true                       # タブ →（スペースとまとめて切り替わる）
space = true                     # 半角スペース ·
full_width_space = true          # 全角スペース（枠で囲む）
control = true                   # 制御文字（枠で囲む）
# color = "#808080"              # 枠の色（省略時は文字色を薄くした色）

[ai]
# Cmd-K（Linux は Ctrl-K）で呼ぶコマンド。ログインシェルで実行し、指示とテキストを標準入力で渡す
command = "claude -p --tools '' --strict-mcp-config --no-session-persistence"
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, parse};

    #[test]
    fn ひな形はデフォルト値になる() {
        let outcome = parse(TEMPLATE).unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config, AppConfig::default());
    }
}
