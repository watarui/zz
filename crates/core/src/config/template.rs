//! 設定ファイルがないときに書くひな形。
//!
//! 今の画面で効くキーだけを、デフォルト値で書く（効かないキーを書くと、変えても何も起きずに迷うため）。
//! キーとテーマの 2 つは、行をコメントにして書く。
//! 読むだけで効かないキーは、設定の型にも読み取りにも持たない（古い設定ファイルに残っていれば、ほかの知らないキーと
//! 同じく黙って読まない）。
//! ひな形を読むとデフォルト値の設定になることと、`[keys.leader]` の行が既定の割り当てと過不足なく一致することを、
//! テストで確かめる。

/// `config.toml` のひな形
pub const TEMPLATE: &str = r##"# zz settings. Changes apply as soon as the file is saved.
# A removed key falls back to its default; an invalid value is reported in the status bar and the default is used.
# zz never rewrites this file.

# keymap = "vim"                 # Keys: "vim" / "plain" (no Vim). Also switched by clicking the mode in the status bar

[window]
guide_bar = true                 # Show the guide bar below the text in CSV / TSV and JSON tabs: the column name, or the key path at the cursor
os_notifications = false         # Also show error messages as OS notifications (the status bar shows them too)
text_rendering = "auto"          # How text edges are smoothed: "auto" (the OS default) / "grayscale" / "subpixel" (uses the red, green and blue of each pixel)

[theme]
appearance = "system"            # Color scheme: "system" (follow the OS) / "dark" / "light"
# preset = "zz"                  # Theme: the name of a theme file (*.json / *.jsonc) in themes/ of the settings folder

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
escape_sequences = ["jk", "kj"]  # Two-key sequences that leave Insert mode (empty array to disable)
escape_timeout_ms = 200          # How long to wait for the second key (milliseconds)
clipboard = "always"             # Share yanks and deletes with the OS clipboard ("always" / "yank" for yanks only / "never")
key_guide = true                 # Show the keys you can press next when you pause in the middle of a command (after g, d, " and so on)
open_list_items = true           # In Markdown, o and O on a list item open a new item with its marker (false: only the indent, as in Neovim)
leader = " "                     # The <Leader> key (" " is Space): one character, or "none". The keys after it are in [keys.leader]

[cursor]
blinking = "blink"               # Blinking: "blink" / "solid" (no blinking)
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
" " = "palette.search_everywhere"  # Search Everywhere (files and commands)
"##;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::command::CommandId;
    use crate::config::{AppConfig, KeysConfig, parse};

    #[test]
    fn template_yields_default_values() {
        let outcome = parse(TEMPLATE).unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config, AppConfig::default());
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
