//! Color scheme. Every color the UI uses is a named role on `Theme`, so the
//! whole look is overridable from `[colors]` in config.toml. Values accept
//! ratatui's color syntax: names ("red", "lightblue"), hex ("#3a3a3a"), and
//! 256-color indexes ("42").

use std::str::FromStr;

use ratatui::style::Color;

use crate::ui::graph_image::Rgb;

// One theme per file: each `<name>.rs` here exposes `pub(super) fn build() ->
// Theme` and gets one row in `PRESETS` below.
mod tokyo_night;

macro_rules! theme {
    ($($field:ident: $default:expr => $key:literal),+ $(,)?) => {
        #[derive(Debug, Clone)]
        pub struct Theme {
            $(pub $field: Color,)+
            /// The symbols drawn with the colours; `ascii = true` swaps them.
            pub glyphs: Glyphs,
            /// Draw the log graph as images rather than text.
            pub graph_image: bool,
        }

        impl Default for Theme {
            fn default() -> Self {
                Self { $($field: $default,)+ glyphs: Glyphs::UNICODE, graph_image: false }
            }
        }

        impl Theme {
            /// Override one role by its config key. `Err` for an unknown key
            /// or an unparsable color, with a message for the warning list.
            pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
                let color = Color::from_str(value)
                    .map_err(|_| format!("colors: invalid color {value:?} for {key:?}"))?;
                match key {
                    $($key => self.$field = color,)+
                    _ => return Err(format!("colors: unknown key {key:?}")),
                }
                Ok(())
            }
        }
    };
}

theme! {
    // Sections
    section_heading: Color::Cyan     => "section-heading",   // group titles
    header_bg:       Color::Blue     => "header-bg",         // log header bar background
    header_fg:       Color::White    => "header-fg",         // log header bar text
    change_id:       Color::Magenta  => "change-id",         // change id prefix
    commit_id:       Color::Blue     => "commit-id",         // commit id prefix
    id_rest:         Color::Reset    => "id-rest",           // rest of an id after its prefix (dimmed)
    bookmark:        Color::Magenta  => "bookmark",          // bookmark names in log
    tag:             Color::Yellow   => "tag",
    working_copy:    Color::Green    => "working-copy",      // the "@" marker / row
    graph:           Color::Reset    => "graph",             // log graph edges (dimmed)
    conflict:        Color::Red      => "conflict",
    empty_marker:    Color::Green    => "empty-marker",      // "(empty)" tag
    no_description:  Color::Yellow   => "no-description",    // "(no description set)"
    immutable:       Color::LightCyan => "immutable",        // ◆ nodes
    root:            Color::Green    => "root",              // "root()" label
    file_status:     Color::Blue     => "file-status",       // "modified" prefix
    log_author:      Color::Blue     => "log-author",        // log margin author
    log_date:        Color::Gray     => "log-date",          // log margin date
    op_id:           Color::Yellow   => "op-id",             // operation ids
    hash:            Color::Yellow   => "hash",              // git commit / stash ids
    branch:          Color::Cyan     => "branch",            // git local branch / HEAD
    branch_remote:   Color::Green    => "branch-remote",     // git remote-tracking branch
    upstream:        Color::Green    => "upstream",          // git upstream in the status header
    repo_state:      Color::Red      => "repo-state",        // "merging" etc.
    untracked:       Color::Magenta  => "untracked",
    todo_action:     Color::Magenta  => "todo-action",       // rebase todo verbs
    gutter_section:  Color::Blue     => "gutter-section",    // the ▎ beside the section at point
    chip_branch_bg:  Color::Reset    => "chip-branch-bg",    // text: branch
    chip_remote_bg:  Color::Reset    => "chip-remote-bg",    // text: branch-remote
    chip_tag_bg:     Color::Reset    => "chip-tag-bg",       // text: tag
    chip_bookmark_bg: Color::Reset   => "chip-bookmark-bg",  // text: bookmark
    graph_lane_1:    Color::Blue     => "graph-lane-1",      // git log lanes, cycling
    graph_lane_2:    Color::Magenta  => "graph-lane-2",
    graph_lane_3:    Color::LightRed => "graph-lane-3",
    graph_lane_4:    Color::Green    => "graph-lane-4",
    graph_lane_5:    Color::Yellow   => "graph-lane-5",
    graph_lane_6:    Color::Cyan     => "graph-lane-6",
    // Diffs
    line_number:     Color::DarkGray => "line-number",       // the hunk's old/new line gutter
    diff_add_word:   Color::Reset    => "diff-add-word",     // bg of the words an added line changed
    diff_remove_word: Color::Reset   => "diff-remove-word",  // the same for a removed line
    hunk_header:     Color::Cyan     => "hunk-header",
    hunk_header_bg:  Color::Reset    => "hunk-header-bg",
    diff_add:        Color::Green    => "diff-add",
    diff_add_bg:     Color::Reset    => "diff-add-bg",
    diff_remove:     Color::Red      => "diff-remove",
    diff_remove_bg:  Color::Reset    => "diff-remove-bg",
    diff_cut:        Color::LightRed => "diff-cut",          // the › on a diff line cut at the edge (bold)
    // Chrome
    cursor_bg:       Color::DarkGray => "cursor-bg",
    search_match_bg: Color::Magenta  => "search-match-bg",   // bg of matched text
    search_match_fg: Color::LightCyan => "search-match-fg",  // fg of matched text
    search_current_bg: Color::LightRed => "search-current-bg", // the match at point; also the scroll track's marks
    search_current_fg: Color::Black  => "search-current-fg",
    scroll_thumb:    Color::Gray     => "scroll-thumb",      // ┃ the viewport on the scroll track
    scroll_track:    Color::DarkGray => "scroll-track",      // │ the rest of the buffer
    sheet_bg:        Color::Reset    => "sheet-bg",          // bottom sheets and the search line
    bar_bg:          Color::Black    => "bar-bg",
    bar_fg:          Color::Gray     => "bar-fg",
    message:         Color::Cyan     => "message",
    warning:         Color::Yellow   => "warning",           // busy indicator
    error:           Color::Red      => "error",             // also the confirm dialog's title and border
    success:         Color::Green    => "success",
    pill_git:        Color::Blue     => "mode-pill-git",     // bottom-bar pill, top-bar segment and sheet rule, git
    pill_jj:         Color::Magenta  => "mode-pill-jj",      // the same for jj
    pill_fg:         Color::Black    => "mode-pill-fg",      // text on a pill or a filled chip
    badge_bg:        Color::DarkGray => "badge-bg",          // "colocated", the inactive backend segment
    badge_fg:        Color::Gray     => "badge-fg",
    band_bg:         Color::Reset    => "band-bg",           // the git backend's warning band (text: warning)
    toast_success_bg: Color::Reset   => "toast-success-bg",  // text and border: success
    toast_error_bg:  Color::Reset    => "toast-error-bg",    // text and border: error
    toast_warning_bg: Color::Reset   => "toast-warning-bg",  // text and border: warning
    toast_info_bg:   Color::Reset    => "toast-info-bg",     // text and border: message
    // Menus (transient / which-key / help)
    key:             Color::Yellow   => "key",
    input_prompt:    Color::Yellow   => "input-prompt",       // minibuffer "> "
    picker_match:    Color::Cyan     => "picker-match",       // fuzzy-matched chars
    picker_marker:   Color::Yellow   => "picker-marker",      // "▸" on the selection
    picker_selected_bg: Color::DarkGray => "picker-selected-bg",
    picker_selected_fg: Color::Reset    => "picker-selected-fg",
    picker_count:    Color::DarkGray => "picker-count",       // "12/45" hint
    menu_title:      Color::Magenta  => "menu-title",
    command:         Color::Cyan     => "command",           // command names in help
    transient_argument: Color::Green => "transient-argument", // enabled switches / values
    help_border:     Color::Cyan     => "help-border",
}

// ---------------------------------------------------------------------------
// Built-in presets
//
// A preset is a named `Theme` constructor living in its own file. `theme =
// "<name>"` in config.toml picks the base theme; `[colors]` overrides still
// layer on top. Adding one is two edits: a new `src/theme/<name>.rs` exposing
// `pub(super) fn build() -> Theme`, and a row in `PRESETS`.
// ---------------------------------------------------------------------------

impl Theme {
    /// The colour of log graph lane colour `i`: the lane roles in turn.
    pub fn graph_lane(&self, i: usize) -> Color {
        [
            self.graph_lane_1,
            self.graph_lane_2,
            self.graph_lane_3,
            self.graph_lane_4,
            self.graph_lane_5,
            self.graph_lane_6,
        ][i % 6]
    }

    /// The built-in preset for `name`, or `None` if there is no such preset.
    pub fn preset(name: &str) -> Option<Theme> {
        PRESETS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, build)| build())
    }
}

/// A built-in preset: its config name and a constructor for the full theme.
pub type Preset = (&'static str, fn() -> Theme);

/// Every built-in preset. The single source of truth for `Theme::preset` and
/// for enumerating names in warnings/help.
pub const PRESETS: &[Preset] = &[("tokyo-night", tokyo_night::build)];

/// Comma-separated preset names, for warning messages.
pub fn preset_names() -> String {
    PRESETS
        .iter()
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The symbols the UI draws beside text. Every one is from the Box Drawing
/// or Geometric Shapes blocks; `ascii = true` in config.toml swaps in
/// plain ASCII for terminals without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyphs {
    pub fold_open: char,
    pub fold_closed: char,
    /// A switch that is on, and a commit in the git log graph.
    pub on: char,
    pub off: char,
    /// Marks the section at point.
    pub gutter: char,
}

impl Glyphs {
    pub const UNICODE: Glyphs = Glyphs {
        fold_open: '▾',
        fold_closed: '▸',
        on: '●',
        off: '○',
        gutter: '▎',
    };
    pub const ASCII: Glyphs = Glyphs {
        fold_open: 'v',
        fold_closed: '>',
        on: '*',
        off: 'o',
        gutter: '|',
    };
}

/// The pixels a colour paints, for images.
///
/// shortcut: named and indexed colours map through xterm's default palette,
/// not the terminal's own (it is not queried); query it with OSC 4 if a
/// theme's named lane colours look off in the image graph.
pub fn to_rgb(color: Color) -> Rgb {
    const ANSI: [Rgb; 16] = [
        [0, 0, 0],
        [205, 0, 0],
        [0, 205, 0],
        [205, 205, 0],
        [0, 0, 238],
        [205, 0, 205],
        [0, 205, 205],
        [229, 229, 229],
        [127, 127, 127],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [92, 92, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    let index = match color {
        Color::Rgb(r, g, b) => return [r, g, b],
        Color::Indexed(i) => i,
        Color::Reset | Color::Gray => 7,
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
    };
    match index {
        0..16 => ANSI[usize::from(index)],
        16..232 => {
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            let n = index - 16;
            [level(n / 36), level(n / 6 % 6), level(n % 6)]
        }
        _ => [8 + 10 * (index - 232); 3],
    }
}

/// `0xRRGGBB` literal to a truecolor `Color`. Keeps the per-theme palette
/// tables readable; shared by every file in this module.
pub(super) const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_accepts_names_hex_and_indexed() {
        let mut t = Theme::default();
        t.set("diff-add", "blue").unwrap();
        assert_eq!(t.diff_add, Color::Blue);
        t.set("cursor-bg", "#3a3a3a").unwrap();
        assert_eq!(t.cursor_bg, Color::Rgb(0x3a, 0x3a, 0x3a));
        t.set("key", "42").unwrap();
        assert_eq!(t.key, Color::Indexed(42));
    }

    #[test]
    fn set_rejects_unknown_key_and_bad_color() {
        let mut t = Theme::default();
        assert!(t.set("no-such-role", "red").is_err());
        assert!(t.set("diff-add", "not-a-color").is_err());
    }

    #[test]
    fn preset_resolves_known_and_rejects_unknown() {
        let t = Theme::preset("tokyo-night").expect("tokyo-night preset exists");
        assert_eq!(t.diff_add_bg, Color::Rgb(0x1c, 0x2f, 0x36));
        assert!(Theme::preset("no-such-theme").is_none());
        assert!(preset_names().contains("tokyo-night"));
    }

    #[test]
    fn colours_resolve_to_pixels_through_the_xterm_palette() {
        assert_eq!(to_rgb(Color::Rgb(1, 2, 3)), [1, 2, 3]);
        assert_eq!(to_rgb(Color::Blue), [0, 0, 238]);
        assert_eq!(to_rgb(Color::Indexed(12)), [92, 92, 255]);
        assert_eq!(to_rgb(Color::Indexed(16)), [0, 0, 0]);
        assert_eq!(to_rgb(Color::Indexed(196)), [255, 0, 0]);
        assert_eq!(to_rgb(Color::Indexed(110)), [135, 175, 215]);
        assert_eq!(to_rgb(Color::Indexed(232)), [8, 8, 8]);
        assert_eq!(to_rgb(Color::Indexed(255)), [238, 238, 238]);
    }

    #[test]
    fn colors_override_layers_on_top_of_a_preset() {
        // A `[colors]` entry must still win over the chosen preset.
        let mut t = Theme::preset("tokyo-night").unwrap();
        t.set("diff-add", "#010203").unwrap();
        assert_eq!(t.diff_add, Color::Rgb(1, 2, 3));
    }
}
