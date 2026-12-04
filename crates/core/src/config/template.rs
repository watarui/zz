//! 設定ファイルがないときに書くひな形。
//!
//! 今の画面で効くキーだけを、デフォルト値で書く（効かないキーを書くと、変えても何も起きずに迷うため）。
//! まだ効かないキー: `editor.wrap_at`（部品が単語の切れ目で折り返す）、`cursor.normal` / `insert` / `visual`（形）。
//! ひな形を読むとデフォルト値の設定になることを、テストで確かめる。

/// `config.toml` のひな形
pub const TEMPLATE: &str = r##"# zz の設定。保存するとすぐ反映する。
# 消したキーはデフォルト値になり、不正な値はステータスバーに知らせてデフォルト値のまま動く。

[window]
command_bar = false              # タイトルバーにコマンドパレットの入力欄を常に出す（false なら小さなアイコンだけ）

[theme]
appearance = "system"            # 配色: "system"（OS に合わせる）/ "dark" / "light"
preset = "One"                   # テーマ。設定フォルダの themes/ に置いたテーマファイルの名前も使える
# selection = "#3b82f6"          # 選択範囲の色（半透明で重ねる。省略時は青）
# background = "#1e1e1e"         # 本文の背景（省略時はテーマの色）
# foreground = "#d4d4d4"         # 本文の文字
# current_line = "#2c313a"       # カーソルのある行の背景
# csv_palette = ["#e06c75", "#98c379", "#e5c07b", "#61afef"]  # CSV / TSV の列の色（開き直すと反映）

[editor]
# font_family = "Menlo"          # 本文のフォント（省略時は部品の既定の等幅フォント）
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
blink = true                     # Insert モードの縦線のカーソルを点滅させる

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

# 自分のコマンド。コマンドパレットに並び、キーも割り当てられる。ログインシェルで実行する。
#   input  = "selection"（選択範囲を標準入力に渡す。選んでいなければファイル全体）/ "none"（何も渡さない）
#   output = "replace"（渡した範囲を置き換える。"none" なら選択範囲かカーソルの位置に入れる）
#            / "insert"（選択範囲の後ろに入れる）/ "clipboard"（コピーする）/ "show"（ステータスバーに出す）
#   key    = "secondary-shift-u" など（secondary は macOS で Cmd、Linux で Ctrl）
# 矩形選択（Ctrl-v）では行ごとに動かし、環境変数 ZZ_INDEX に 1 からの番号を入れる。
# 使うものの # を外す。
#
# [[commands]]
# name = "UUID を入れる"
# run = "uuidgen | tr A-Z a-z"
# input = "none"
#
# [[commands]]
# name = "UUID をコピー"
# run = "uuidgen | tr A-Z a-z"
# input = "none"
# output = "clipboard"
#
# [[commands]]
# name = "今の日時を入れる"
# run = "date +%Y-%m-%dT%H:%M:%S%z"
# input = "none"
#
# [[commands]]
# name = "Unix 時間を入れる"
# run = "date +%s"
# input = "none"
#
# [[commands]]
# name = "連番を入れる（矩形選択で行ごとに）"
# run = "echo $ZZ_INDEX"
# input = "none"
#
# [[commands]]
# name = "JSON を整形"
# run = "jq ."
#
# [[commands]]
# name = "JSON を 1 行に"
# run = "jq -c ."
#
# [[commands]]
# name = "Base64 エンコード"
# run = "base64 | tr -d '\n'"
#
# [[commands]]
# name = "Base64 デコード"
# run = "base64 -d"
#
# [[commands]]
# name = "URL エンコード"
# run = "jq -sRr @uri"
#
# [[commands]]
# name = "文字数を数える"
# run = "wc -m"
# output = "show"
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

    #[test]
    fn コマンドの例は外すとそのまま読める() {
        let mut uncommented = String::from(TEMPLATE);
        let mut examples = 0;
        for line in TEMPLATE.lines() {
            let Some(body) = line.strip_prefix("# ") else {
                continue;
            };
            if body == "[[commands]]" {
                examples += 1;
            }
            // 例より前のコメント（ほかの節のキー）は外さない
            if examples > 0 && (body == "[[commands]]" || body.contains(" = ")) {
                uncommented.push_str(body);
                uncommented.push('\n');
            }
        }
        let outcome = parse(&uncommented).unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config.commands.len(), examples);
        assert!(examples > 0);
    }
}
