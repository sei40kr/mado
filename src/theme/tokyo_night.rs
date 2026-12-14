//! Tokyo Night, ported from the doom-emacs theme (github.com/doomemacs/themes).

use ratatui::style::Color;

use super::{Glyphs, Theme, rgb};

pub(super) fn build() -> Theme {
    let base0 = rgb(0x414868);
    let base1 = rgb(0x51587a);
    let base8 = rgb(0xc0caf5);
    let fg = rgb(0xa9b1d6);
    let bg = rgb(0x1a1b26);
    let hl_line = rgb(0x292e42);
    let red = rgb(0xf7768e);
    let orange = rgb(0xff9e64);
    let green = rgb(0x73daca);
    let dark_green = rgb(0x9ece6a);
    let yellow = rgb(0xe0af68);
    let blue = rgb(0x7aa2f7);
    let cyan = rgb(0xb4f9f8);
    let bright_cyan = rgb(0xbffaf9);
    let dark_cyan = rgb(0x7dcfff);
    let dark_blue = rgb(0x565f89);
    let magenta = rgb(0xbb9af7);

    Theme {
        // Sections
        section_heading: blue,
        header_bg: dark_blue,
        header_fg: base8,
        change_id: magenta,
        commit_id: blue,
        id_rest: fg,
        bookmark: magenta,
        tag: yellow,
        working_copy: green,
        graph: fg,
        conflict: red,
        empty_marker: green,
        no_description: yellow,
        immutable: bright_cyan,
        root: green,
        file_status: fg,
        log_author: orange,
        log_date: blue,
        op_id: blue,
        hash: base1,
        branch: cyan,
        branch_remote: green,
        upstream: green,
        repo_state: red,
        untracked: magenta,
        todo_action: magenta,
        gutter_section: blue,
        chip_branch_bg: rgb(0x1f3a45),
        chip_remote_bg: rgb(0x1d3834),
        chip_tag_bg: rgb(0x3b3122),
        chip_bookmark_bg: rgb(0x2e2944),
        graph_lane_1: blue,
        graph_lane_2: magenta,
        graph_lane_3: orange,
        graph_lane_4: green,
        graph_lane_5: yellow,
        graph_lane_6: dark_cyan,
        // Diffs
        line_number: rgb(0x737aa2),
        diff_add_word: rgb(0x2c5552),
        diff_remove_word: rgb(0x6a2b3c),
        hunk_header: rgb(0x9aa5ce),
        hunk_header_bg: rgb(0x20233a),
        diff_add: rgb(0x5caea2),
        diff_add_bg: rgb(0x1c2f36),
        diff_remove: rgb(0xc65e72),
        diff_remove_bg: rgb(0x33212d),
        diff_cut: orange,
        // Chrome
        cursor_bg: hl_line,
        search_match_bg: rgb(0x3d5a66),
        search_match_fg: base8,
        search_current_bg: orange,
        search_current_fg: bg,
        scroll_thumb: base0,
        scroll_track: hl_line,
        sheet_bg: rgb(0x16161e),
        bar_bg: rgb(0x161720),
        bar_fg: fg,
        message: dark_cyan,
        warning: yellow,
        error: red,
        success: green,
        pill_git: blue,
        pill_jj: magenta,
        pill_fg: bg,
        badge_bg: hl_line,
        badge_fg: rgb(0x9aa5ce),
        band_bg: rgb(0x2e2a1f),
        toast_success_bg: rgb(0x1d3834),
        toast_error_bg: rgb(0x3a2230),
        toast_warning_bg: rgb(0x2e2a1f),
        toast_info_bg: rgb(0x1f3a45),
        // Menus (transient / which-key / help)
        key: yellow,
        input_prompt: yellow,
        picker_match: cyan,
        picker_marker: yellow,
        picker_selected_bg: rgb(0x2f3550),
        picker_selected_fg: Color::Reset,
        picker_count: base1,
        menu_title: magenta,
        command: blue,
        transient_argument: dark_green,
        help_border: dark_cyan,
        glyphs: Glyphs::UNICODE,
        graph_image: false,
    }
}
