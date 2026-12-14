//! `wide_symbols = true`: room for symbols the font draws two cells wide.
//!
//! Fonts such as Iosevka and the non-Mono Nerd Fonts draw arrows, shapes and
//! icons across two cells while the terminal advances one, so the glyph's
//! right half covers the next cell. No escape sequence reports how wide a
//! font draws a glyph, so the user says so in config, and this pass opens a
//! blank cell after each such symbol that touches the next character.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// Symbols a font may draw wider than one cell: the ellipsis, Arrows,
/// Miscellaneous Technical, Geometric Shapes through Dingbats, Miscellaneous
/// Symbols and Arrows, and the Private Use Area where Nerd Font icons sit.
/// Box drawing and block elements are left out: fonts draw them to tile.
fn may_draw_wide(c: char) -> bool {
    matches!(
        c as u32,
        0x2026 | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x25A0..=0x27BF | 0x2B00..=0x2BFF | 0xE000..=0xF8FF
    )
}

/// Box Drawing and Block Elements: a symbol may overlap them, as a graph
/// node sits on its line, and no gap is shifted across them.
fn is_line_art(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F)
}

fn first_char(buf: &Buffer, x: u16, y: u16) -> char {
    buf[(x, y)].symbol().chars().next().unwrap_or(' ')
}

/// Opens a blank cell after every wide-drawn symbol in `area` that touches
/// the next character.
pub fn widen(buf: &mut Buffer, area: Rect) {
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right().saturating_sub(1) {
            let next = first_char(buf, x + 1, y);
            if may_draw_wide(first_char(buf, x, y)) && next != ' ' && !is_line_art(next) {
                open_gap(buf, x + 1, y, area.right());
            }
        }
    }
}

/// Shifts the cells from `at` one to the right and blanks `at`. The shift
/// ends in the first run of two blanks, so text keeps its word gaps and a
/// column after such a run stays put; with none before line art or the
/// edge, the last cell before it is dropped.
fn open_gap(buf: &mut Buffer, at: u16, y: u16, right: u16) {
    let stop = (at..right)
        .find(|&x| is_line_art(first_char(buf, x, y)))
        .unwrap_or(right);
    let blank = |x: u16| x == stop || first_char(buf, x, y) == ' ';
    let end = (at..stop)
        .find(|&x| blank(x) && blank(x + 1))
        .unwrap_or(stop - 1);
    for x in (at + 1..=end).rev() {
        buf[(x, y)] = buf[(x - 1, y)].clone();
    }
    // The gap takes the symbol's background, so a chip or the cursor line
    // stays unbroken.
    buf[(at, y)] = buf[(at - 1, y)].clone();
    buf[(at, y)].set_symbol(" ");
}

#[cfg(test)]
mod tests {
    use ratatui::style::{Color, Style};

    use super::*;

    fn widened(line: &str) -> String {
        let width = line.chars().count() as u16;
        let area = Rect::new(0, 0, width, 1);
        let mut buf = Buffer::empty(area);
        buf.set_string(0, 0, line, Style::new());
        widen(&mut buf, area);
        buf.content.iter().map(|c| c.symbol()).collect()
    }

    #[test]
    fn a_symbol_touching_text_gets_a_gap_taken_from_the_blanks_after() {
        assert_eq!(
            widened("Merge origin/main ↑1 ↓2    "),
            "Merge origin/main ↑ 1 ↓ 2  "
        );
        assert_eq!(widened("↓ 3 more · ↑↓ scroll  "), "↓ 3 more · ↑ ↓ scroll ");
        assert_eq!(widened("▰▱  "), "▰ ▱ ");
    }

    #[test]
    fn a_symbol_already_followed_by_a_blank_or_line_art_is_left_alone() {
        assert_eq!(widened("▸ Staged (2)"), "▸ Staged (2)");
        assert_eq!(widened("●─╮ merge"), "●─╮ merge");
    }

    #[test]
    fn a_column_after_two_blanks_stays_put() {
        assert_eq!(widened("a ↑1   right"), "a ↑ 1  right");
    }

    #[test]
    fn with_no_room_the_last_cell_before_line_art_is_dropped() {
        assert_eq!(widened("│↑1 x│ "), "│↑ 1 │ ");
        assert_eq!(widened("…ab"), "… a");
    }

    #[test]
    fn the_gap_keeps_the_symbols_background() {
        let area = Rect::new(0, 0, 4, 1);
        let mut buf = Buffer::empty(area);
        buf.set_string(0, 0, "↑1", Style::new().bg(Color::Blue));
        widen(&mut buf, area);
        assert_eq!(buf[(1, 0)].symbol(), " ");
        assert_eq!(buf[(1, 0)].bg, Color::Blue);
        assert_eq!(buf[(2, 0)].symbol(), "1");
    }
}
