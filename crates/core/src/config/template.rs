//! 設定ファイルがないときに書くひな形。
//!
//! 今の画面で効くキーだけを、デフォルト値で書く（効かないキーを書くと、変えても何も起きずに迷うため）。
//! アプリの中でも選べる 3 つ（言語・キー・テーマ）は、行をコメントにして書く（値を書くと、書いたキーが勝つので、
//! 初期設定・テーマの選択で選んだ値がいつも負ける）。
//! 読むだけで効かないキーは、設定の型にも読み取りにも持たない（古い設定ファイルに残っていれば、ほかの知らないキーと
//! 同じく黙って読まない）。
//! ひな形を読むとデフォルト値の設定になることと、`[keys.leader]` の行が既定の割り当てと過不足なく一致することを、
//! テストで確かめる。

/// `config.toml` のひな形
pub const TEMPLATE: &str = r##"# zz settings. Changes apply as soon as the file is saved.
# A removed key falls back to its default; an invalid value is reported in the status bar and the default is used.
# zz never rewrites this file. The language, keys and theme chosen in the app (setup, theme selection) are kept in
# a separate state file; a key written here wins over the value chosen in the app.

# keymap = "vim"                 # Keys: "vim" / "plain" (no Vim). Also switched by clicking the mode in the status bar

[ui]
# language = "en"                # UI language (menus and messages): "en" / "ja"

[window]
command_bar = false              # Always show the command palette input below the tab bar
tab_style = "full"               # Names of the tabs that are not selected: "full" / "flexible" (shortened to about 16 columns) / "minimal" (about 8). Every tab, the selected one too, shows up to 40 columns
status_bar_permissions = false   # Show the file permissions (644 and so on; click to change them) in the status bar
guide_bar = true                 # Show the guide bar below the text in CSV / TSV and JSON tabs: the column name, or the key path at the cursor (fixed-width records always show it)
os_notifications = false         # Also show error messages as OS notifications (the status bar shows them too)
text_rendering = "auto"          # How text edges are smoothed: "auto" (the OS default) / "grayscale" / "subpixel" (uses the red, green and blue of each pixel)

[palette]
double_shift = true              # Press Shift twice quickly to open Search Everywhere (false to turn off)

[theme]
appearance = "system"            # Color scheme: "system" (follow the OS) / "dark" / "light"
# preset = "zz"                  # Theme: the name of a theme file (*.json / *.jsonc) in themes/ of the settings folder
# selection = "#3b82f6"          # Selection color (blended translucently; defaults to the theme color)
# background = "#1e1e1e"         # Editor background (defaults to the theme color)
# foreground = "#d4d4d4"         # Editor text
# current_line = "#2c313a"       # Background of the cursor line
# csv_palette = ["#e06c75", "#98c379", "#e5c07b", "#61afef"]  # Column colors for CSV / TSV (overrides "csv.columns" of the theme)

[editor]
# font_family = "'SF Mono', 'PlemolJP Console NF', monospace"  # Editor font: the first installed one of the comma-separated candidates; characters it lacks (Japanese and so on) come from the installed ones after it, in order, then from the OS (defaults to Lilex or IBM Plex Mono if installed, else the system's monospace font: fontconfig's on Linux, SF Mono on macOS)
font_size = 14.0                 # Font size
font_weight = 400                # Font weight (100-900): 400 regular, 500 medium, 700 bold. Uses the nearest weight the font has
line_height = 1.6                # Line height (multiple of the font size)
highlight_current_line = true    # Highlight the background of the cursor line
tab_width = 4                    # Tab width (1-16)
soft_wrap = true                 # Wrap lines (CSV / TSV: csv.soft_wrap; per tab: :set wrap / nowrap). A text over 1 MiB (counted as UTF-8 with LF line breaks, not the size on disk) opens unwrapped unless set per tab
line_numbers = true              # Line numbers (:set number / nonumber)
change_marks = true              # Marks left of the line numbers and on the scrollbar for lines added, modified or removed since HEAD (since the last save for a file not in HEAD). None for a text over 1 MiB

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
# Key guide hint color at the right of the status bar, the same in every mode (defaults to the theme:
# "status_bar.key_guide.background" in the theme file). The text color is picked to stay readable on it
# key_guide_color = "#c3bfb7"
escape_sequences = ["jk", "kj"]  # Two-key sequences that leave Insert mode (empty array to disable)
escape_timeout_ms = 200          # How long to wait for the second key (milliseconds)
clipboard = "always"             # Share yanks and deletes with the OS clipboard ("always" / "yank" for yanks only / "never")
key_guide = true                 # Show the keys you can press next when you pause in the middle of a command (after g, d, " and so on)
label_jump = true                # gs, then the first characters of a place on screen and its label, jumps there
open_list_items = true           # In Markdown, o and O on a list item open a new item with its marker (false: only the indent, as in Neovim)
leader = " "                     # The <Leader> key (" " is Space): one character, or "none". The keys after it are in [keys.leader]

[cursor]
# color = "#ff8800"              # Cursor color (defaults to the theme color)
blinking = "expand"              # Blinking: "blink" / "smooth" (fades) / "phase" / "expand" (shrinks) / "solid" (no blinking)
# The cursor stops blinking a few seconds after it last moved (it stays shown), and blinks again when it moves or you come back to the window or tab

[invisibles]
# Invisible characters are shown in every tab, except a text over 1 MiB; :set list / nolist or the View menu shows or hides them per tab
newline = true                   # Newline ↵
tab = true                       # Tab →
space = true                     # Space ·
full_width_space = true          # Full-width space (boxed)
control = true                   # Control characters (boxed)
# color = "#808080"              # Box color (defaults to a dimmed text color)

[csv]
table = true                     # Open CSV / TSV as a table (false for the text view; per tab: the language menu or :set table / notable)
soft_wrap = false                # Wrap lines of CSV / TSV (other files: editor.soft_wrap; per tab: :set wrap / nowrap). A text over 1 MiB (counted as UTF-8 with LF line breaks, not the size on disk) opens unwrapped unless set per tab

[files]
recent_limit = 100               # How many recent files to remember (1-1000)
read_only_tracked = false        # Open files tracked by git read-only (click the lock in the status bar to edit)
final_newline = "keep"           # When saving a file that does not end with a newline: "keep" / "add" (adds one to the text too; undo removes it)

[log]
level = "info"                   # Log verbosity (open it with "zz: open log" in the palette): "off" / "error" / "warn" / "info" / "debug" / "trace" (also records typed keys)

[usage]
enabled = true                   # Count how many times each command, Ex command and Vim key is used, in a file kept on this computer only (false to stop counting)

[keys.shortcuts]
# Keys of app commands: "command id" = "key" or ["key", ...]. They replace the default keys of the command (an empty array only removes them)
# and win over Vim keys. Quote the id; the ids are in Keys ("zz: show keys" in the palette). Write keys as ctrl-s, cmd-shift-p, alt-enter
# "file.save" = "ctrl-s"
# "edit.select_all" = ["ctrl-a"]

[keys.leader]
# App commands run with <Leader> and one more key in Vim's Normal / Visual mode and in the table: "key" = "command id" ("none" removes a default)
f = "palette.go_to_file"         # Go to File
p = "palette.commands"           # Command palette
"/" = "find.open"                # Find Bar
d = "diff.compare_with_head"     # Compare with the last commit
k = "zz.show_keys"               # Keys
m = "markdown.toggle_preview"    # Markdown Preview
"?" = "key_guide.toggle"         # Key guide
e = "records.edit_field"         # Edit the field under the cursor (fixed-width records)
h = "edit.toggle_field_masking"  # Hide or show the sensitive fields of fixed-width records
" " = "palette.search_everywhere"  # Search Everywhere (files and commands)
"##;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::command::CommandId;
    use crate::config::{AppConfig, KeysConfig, SettingChoices, parse};

    #[test]
    fn template_yields_default_values() {
        let outcome = parse(TEMPLATE).unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config, AppConfig::default());
    }

    /// ひな形は、アプリの中でも選べる 3 つ（言語・キー・テーマ）を書かない（書くと、選んだ値がいつも負ける）
    #[test]
    fn template_leaves_the_choices_of_the_app_unwritten() {
        assert_eq!(parse(TEMPLATE).unwrap().written, SettingChoices::default());
    }

    /// ひな形の `[keys.leader]` に書いた行（コメントでない行）は、既定の割り当て（正本は `keys.rs` の
    /// `DEFAULT_LEADER`。`KeysConfig::default` がそれから作る）とキーもコマンドも過不足なく一致する。
    /// 設定は既定に重ねて読むので、[`template_yields_default_values`] では行の書き漏れに気づかない
    #[test]
    fn template_writes_every_default_leader_key() {
        let root: toml::Table = TEMPLATE.parse().unwrap();
        let leader = root
            .get("keys")
            .and_then(|keys| keys.get("leader"))
            .and_then(toml::Value::as_table)
            .unwrap();
        let written: BTreeMap<char, Option<CommandId>> = leader
            .iter()
            .map(|(typed, id)| {
                let mut chars = typed.chars();
                let key = chars.next().unwrap();
                assert_eq!(chars.next(), None, "{typed:?} は 1 文字");
                (key, id.as_str().and_then(CommandId::parse))
            })
            .collect();
        assert_eq!(written, KeysConfig::default().leader);
    }
}
