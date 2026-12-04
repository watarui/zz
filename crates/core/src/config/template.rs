//! 設定ファイルがないときに書くひな形。
//!
//! 今の画面で効くキーだけを、デフォルト値で書く（効かないキーを書くと、変えても何も起きずに迷うため）。
//! まだ効かないキー: `editor.wrap_at`（エディタが単語の切れ目で折り返す）、`cursor.normal` / `insert` / `visual`（形）。
//! ひな形を読むとデフォルト値の設定になることを、テストで確かめる。

/// `config.toml` のひな形
pub const TEMPLATE: &str = r##"# zz の設定。保存するとすぐ反映する。
# 消したキーはデフォルト値になり、不正な値はステータスバーに知らせてデフォルト値のまま動く。

[ui]
language = "en"                  # メニューや知らせの言語: "en" / "ja"

[window]
command_bar = false              # タイトルバーにコマンドパレットの入力欄を常に出す

[theme]
appearance = "system"            # 配色: "system"（OS に合わせる）/ "dark" / "light"
preset = "zz"                    # テーマ。設定フォルダの themes/ に置いたテーマファイル（*.json / *.jsonc）の名前
# selection = "#3b82f6"          # 選択範囲の色（半透明で重ねる。省略時はテーマの色）
# background = "#1e1e1e"         # 本文の背景（省略時はテーマの色）
# foreground = "#d4d4d4"         # 本文の文字
# current_line = "#2c313a"       # カーソルのある行の背景
# csv_palette = ["#e06c75", "#98c379", "#e5c07b", "#61afef"]  # CSV / TSV の列の色（開き直すと反映）

[editor]
# font_family = "'SF Mono', 'PlemolJP Console NF', Menlo, monospace"  # 本文のフォント。カンマで区切った候補のうち、入っている最初のもの（省略時はエディタの既定の等幅フォント）
font_size = 14.0                 # 文字の大きさ
line_height = 1.6                # 行の高さ（文字の大きさの何倍か）
highlight_current_line = true    # カーソルのある行の背景に色を付ける
tab_width = 4                    # タブの幅（1〜16）
soft_wrap = true                 # 折り返す（:set wrap / nowrap でタブごとに変えられる）
line_numbers = true              # 行番号（:set number / nonumber）

[vim]
enabled = true                   # Vim の操作（ステータスバーのモード表示を押しても切り替わる）
mode_colors = true               # モード表示をモードごとの色にする
escape_sequences = ["jk", "kj"]  # Insert モードから抜ける 2 文字（空の配列で使わない）
escape_timeout_ms = 200          # 2 文字目を待つ時間（ミリ秒）
clipboard = "always"             # ヤンク・削除を OS のクリップボードと共有する（"always" / "yank" はヤンクだけ / "never"）

[cursor]
# color = "#ff8800"              # カーソルの色（省略時はテーマの色）
blinking = "expand"              # 点滅: "blink" / "smooth"（薄くなる）/ "phase" / "expand"（縮む）/ "solid"（点滅しない）

[invisibles]
show = false                     # 不可視文字を出す（:set list / nolist）
newline = true                   # 改行 ↵
tab = true                       # タブ →（スペースとまとめて切り替わる）
space = true                     # 半角スペース ·
full_width_space = true          # 全角スペース（枠で囲む）
control = true                   # 制御文字（枠で囲む）
# color = "#808080"              # 枠の色（省略時は文字色を薄くした色）

[csv]
table = true                     # CSV / TSV を表で開く（false なら色分けしたテキスト。言語のメニューや :set table / notable でタブごとに変えられる）

[files]
recent = 100                     # 最近使ったファイルを覚えておく数（1〜1000）

[ai]
# Cmd-K（Linux は Ctrl-K）で呼ぶコマンド。ログインシェルで実行し、指示とテキストを標準入力で渡す
command = "claude -p --tools '' --strict-mcp-config --no-session-persistence"
# 大きなファイル（500 KB を超えるもの）に使うコマンド。写しだけを置いた空のフォルダで実行し、
# AI にそのファイルを読んで調べてもらう（質問に答えるだけで、書き換えはしない）
file_command = "claude -p --restricted --tools Read,Grep --allowedTools Read,Grep --strict-mcp-config --no-session-persistence"

[log]
level = "info"                   # ログ（パレットの "zz: open log" で開く）の細かさ: "off" / "error" / "warn" / "info" / "debug" / "trace"（打ったキーも残る）
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, parse};

    #[test]
    fn template_yields_default_values() {
        let outcome = parse(TEMPLATE).unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config, AppConfig::default());
    }
}
