//! 設定ファイルがないときに書くひな形。
//!
//! 今の画面で効くキーだけを、デフォルト値で書く（効かないキーを書くと、変えても何も起きずに迷うため）。
//! まだ効かないキー: `editor.wrap_at`（エディタが単語の切れ目で折り返す）、`cursor.normal` / `insert` / `visual`（形）。
//! ひな形を読むとデフォルト値の設定になることを、テストで確かめる。

/// `config.toml` のひな形
pub const TEMPLATE: &str = r##"# zz settings. Changes apply as soon as the file is saved.
# A removed key falls back to its default; an invalid value is reported in the status bar and the default is used.

keymap = "vim"                   # Keys: "vim" / "plain" (no Vim). Also switched by clicking the mode in the status bar

[ui]
language = "en"                  # Language of menus and messages: "en" / "ja"

[window]
command_bar = false              # Always show the command palette input in the title bar
tab_style = "full"               # Names of the tabs that are not selected: "full" / "flexible" (shortened to about 16 columns) / "minimal" (about 8). The selected tab always shows its whole name

[theme]
appearance = "system"            # Color scheme: "system" (follow the OS) / "dark" / "light"
preset = "zz"                    # Theme: the name of a theme file (*.json / *.jsonc) in themes/ of the settings folder
# selection = "#3b82f6"          # Selection color (blended translucently; defaults to the theme color)
# background = "#1e1e1e"         # Editor background (defaults to the theme color)
# foreground = "#d4d4d4"         # Editor text
# current_line = "#2c313a"       # Background of the cursor line
# csv_palette = ["#e06c75", "#98c379", "#e5c07b", "#61afef"]  # Column colors for CSV / TSV (overrides "csv.columns" of the theme)

[editor]
# font_family = "'SF Mono', 'PlemolJP Console NF', Menlo, monospace"  # Editor font: the first installed one of the comma-separated candidates (defaults to the editor's monospace font)
font_size = 14.0                 # Font size
line_height = 1.6                # Line height (multiple of the font size)
highlight_current_line = true    # Highlight the background of the cursor line
tab_width = 4                    # Tab width (1-16)
soft_wrap = true                 # Wrap lines (CSV / TSV: csv.soft_wrap; per tab: :set wrap / nowrap)
line_numbers = true              # Line numbers (:set number / nonumber)

[vim]
mode_colors = true              # Color the mode indicator per mode
# Mode indicator colors, per mode (default to the theme: "vim.normal.background" and so on in the theme file).
# The text color is picked to stay readable on it
# normal_color = "#a8c1da"
# insert_color = "#b4c4a6"
# replace_color = "#d8b2ba"
# visual_color = "#d4b8a1"
# visual_line_color = "#d9b4aa"
# visual_block_color = "#d7c9aa"
# command_color = "#d1b3ca"
escape_sequences = ["jk", "kj"]  # Two-key sequences that leave Insert mode (empty array to disable)
escape_timeout_ms = 200          # How long to wait for the second key (milliseconds)
clipboard = "always"             # Share yanks and deletes with the OS clipboard ("always" / "yank" for yanks only / "never")
key_hints = true                 # Show the keys you can press next when you pause in the middle of a command (after g, d, " and so on)

[cursor]
# color = "#ff8800"              # Cursor color (defaults to the theme color)
blinking = "expand"              # Blinking: "blink" / "smooth" (fades) / "phase" / "expand" (shrinks) / "solid" (no blinking)

[invisibles]
show = false                     # Show invisible characters (:set list / nolist)
newline = true                   # Newline ↵
tab = true                       # Tab → (toggled together with spaces)
space = true                     # Space ·
full_width_space = true          # Full-width space (boxed)
control = true                   # Control characters (boxed)
# color = "#808080"              # Box color (defaults to a dimmed text color)

[csv]
table = true                     # Open CSV / TSV as a table (false for colored text; per tab: the language menu or :set table / notable)
soft_wrap = false                # Wrap lines of CSV / TSV (other files: editor.soft_wrap; per tab: :set wrap / nowrap)

[files]
recent = 100                     # How many recent files to remember (1-1000)
read_only_tracked = false        # Open files tracked by git read-only (click the lock in the status bar to edit)

[ai]
# Command run by Cmd-K (Ctrl-K on Linux). Runs with $SHELL -c; the instruction and text are passed on stdin
# The palette's "ai: send chat" uses it too: the whole text of the tab is passed to this command
command = "claude -p --tools '' --strict-mcp-config --no-session-persistence"
# Command for large files (over 500 KB). Runs in an empty folder holding only a copy of the file,
# and the AI reads that file to answer (questions only; no rewriting)
file_command = "claude -p --restricted --tools Read,Grep --allowedTools Read,Grep --strict-mcp-config --no-session-persistence"

[log]
level = "info"                   # Log verbosity (open it with "zz: open log" in the palette): "off" / "error" / "warn" / "info" / "debug" / "trace" (also records typed keys)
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
