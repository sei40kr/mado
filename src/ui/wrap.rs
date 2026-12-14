//! Diff line wrap: a diff line wider than the buffer either goes on in
//! rows below it or is cut at the edge. Pure: a line in, screen rows out.

use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

/// A diff line's screen rows at `width` columns. Its first
/// `continuation.width()` columns are the gutter, the rest its text. With
/// `wrap`, the text goes on in rows led by `continuation` and indented four
/// columns past the text's own indent. Without it, or with no room to
/// wrap, a line wider than `width` is cut and `cut` takes the last column.
/// Spans keep their styles on every row.
pub fn layout(
    line: &Line<'static>,
    continuation: &Line<'static>,
    width: usize,
    wrap: bool,
    cut: Span<'static>,
) -> Vec<Line<'static>> {
    if line.width() <= width {
        return vec![line.clone()];
    }
    let cells: Vec<(char, Style)> = line
        .spans
        .iter()
        .flat_map(|s| s.content.chars().map(move |c| (c, s.style)))
        .collect();
    let chars: Vec<char> = cells.iter().map(|(c, _)| *c).collect();
    let Some((start, indent, rows)) = wrap
        .then(|| text_rows(&chars, continuation.width(), width))
        .flatten()
    else {
        let (kept, used) = fitting(&chars, width.saturating_sub(1));
        let mut row = spans(&cells[..kept]);
        row.push(Span::raw(" ".repeat(width.saturating_sub(1) - used)));
        row.push(cut);
        return vec![Line::from(row)];
    };
    let text = &cells[start..];
    rows.into_iter()
        .enumerate()
        .map(|(n, r)| {
            let mut row = if n == 0 {
                spans(&cells[..start])
            } else {
                let mut lead = continuation.spans.clone();
                lead.push(Span::raw(" ".repeat(indent)));
                lead
            };
            row.extend(spans(&text[r]));
            Line::from(row)
        })
        .collect()
}

/// How many rows `layout` gives `line` with wrap on.
pub fn row_count(line: &Line<'static>, continuation: &Line<'static>, width: usize) -> usize {
    if line.width() <= width {
        return 1;
    }
    let chars: Vec<char> = line.spans.iter().flat_map(|s| s.content.chars()).collect();
    text_rows(&chars, continuation.width(), width).map_or(1, |(_, _, rows)| rows.len())
}

/// Where the text after a gutter of `col` columns starts, how far its later
/// rows are indented, and its rows at `width`; `None` when `width` leaves
/// the text too little room to wrap.
fn text_rows(
    chars: &[char],
    col: usize,
    width: usize,
) -> Option<(usize, usize, Vec<Range<usize>>)> {
    let first = width.checked_sub(col).filter(|&w| w >= 2)?;
    let (start, _) = fitting(chars, col);
    let text = &chars[start..];
    let lead = text.iter().take_while(|&&c| c == ' ').count();
    let indent = (lead + 4).min(first / 2);
    Some((start, indent, rows(text, first, first - indent)))
}

/// How many of `chars` fit in `cols` columns, and the columns they take.
fn fitting(chars: &[char], cols: usize) -> (usize, usize) {
    let mut used = 0;
    let kept = chars
        .iter()
        .take_while(|c| {
            let w = c.width().unwrap_or(0);
            let fits = used + w <= cols;
            used += if fits { w } else { 0 };
            fits
        })
        .count();
    (kept, used)
}

/// Styled chars as spans, one per run of a style.
fn spans(cells: &[(char, Style)]) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    for &(c, style) in cells {
        match out.last_mut() {
            Some(span) if span.style == style => span.content.to_mut().push(c),
            _ => out.push(Span::styled(c.to_string(), style)),
        }
    }
    out
}

/// Whether a row may end between `a` and `b`: beside whitespace (a later
/// row drops what it starts with), after a separator, after an opening
/// bracket that is not empty, or before the `.` that chains a call onto
/// `)` or `]`. Closing brackets stay with what they close.
fn can_break(a: char, b: char) -> bool {
    a.is_whitespace()
        || b.is_whitespace()
        || ",;".contains(a)
        || ("([{".contains(a) && !")]}".contains(b))
        || (")]".contains(a) && b == '.')
}

/// The rows `text` breaks into, as ranges of its chars: the first row
/// holds `first` columns and each later one `rest`. A row ends at the last
/// break that fits, and inside a word only when none does. A later row
/// leaves out the whitespace it would start with. Always one row at least.
fn rows(text: &[char], first: usize, rest: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut room) = (0, first);
    loop {
        let (mut end, mut used, mut last_break) = (start, 0, None);
        while let Some(&c) = text.get(end) {
            let w = c.width().unwrap_or(0);
            if used + w > room {
                break;
            }
            used += w;
            end += 1;
            if text.get(end).is_some_and(|&next| can_break(c, next)) {
                last_break = Some(end);
            }
        }
        if end == text.len() {
            out.push(start..end);
            return out;
        }
        // A char wider than the row still takes one, so every row advances.
        let cut = last_break.unwrap_or(end.max(start + 1));
        out.push(start..cut);
        start = cut + text[cut..].iter().take_while(|c| c.is_whitespace()).count();
        if start == text.len() {
            return out;
        }
        room = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use crate::ui::diff;

    /// Hunk `lines` from line 1322 (four-digit numbers, so the text starts
    /// at column 14 as on the canvas's `DiffWrap` artboard), each laid out
    /// at `width`.
    fn laid_out(t: &Theme, lines: &[&str], width: usize, wrap: bool) -> Vec<Vec<Line<'static>>> {
        let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let more = diff::continuation(t, 1322, 1322, &lines);
        diff::hunk_lines(t, 1322, 1322, &lines)
            .iter()
            .map(|l| {
                let rows = layout(l, &more, width, wrap, Span::raw("›"));
                let count = if wrap { row_count(l, &more, width) } else { 1 };
                assert_eq!(rows.len(), count, "row_count agrees with layout");
                rows
            })
            .collect()
    }

    fn text(rows: &[Line]) -> Vec<String> {
        rows.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn a_wrapped_line_goes_on_under_its_gutter_rule_with_a_hanging_indent() {
        let t = Theme::default();
        let out = laid_out(
            &t,
            &[
                "     let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);",
                "+   let mut left = vec![mode_pill(t, app.mode())];",
                "     let t = &app.theme;",
            ],
            55,
            true,
        );
        assert_eq!(
            text(&out[0]),
            [
                " 1322 1322 │      let base = Style::new().bg(t.bar_bg)",
                "           │ ↪        .fg(t.bar_fg);",
            ]
        );
        assert_eq!(
            text(&out[1]),
            [
                "      1323 │ +   let mut left = vec![mode_pill(t, ",
                "           │ ↪       app.mode())];",
            ]
        );
        // A line that fits keeps its one row, untouched.
        assert_eq!(text(&out[2]), [" 1323 1324 │      let t = &app.theme;"]);
    }

    #[test]
    fn a_continuation_row_keeps_the_lit_words_it_carries() {
        let t = Theme::preset("tokyo-night").unwrap();
        let out = laid_out(
            &t,
            &[
                "-    call(alpha, beta, gamma_old_value)",
                "+    call(alpha, beta, gamma_new_value)",
            ],
            44,
            true,
        );
        let lit = |row: &Line| -> String {
            row.spans
                .iter()
                .filter(|s| s.style.bg == Some(t.diff_add_word))
                .map(|s| s.content.to_string())
                .collect()
        };
        assert_eq!(text(&out[1])[1], "           │ ↪        gamma_new_value)");
        assert_eq!(lit(&out[1][0]), "");
        assert_eq!(lit(&out[1][1]), "gamma_new_value)");
    }

    #[test]
    fn wrap_off_cuts_the_line_and_marks_the_last_column() {
        let t = Theme::default();
        let out = laid_out(
            &t,
            &["+   let mut left = vec![mode_pill(t, app.mode())];"],
            30,
            false,
        );
        assert_eq!(text(&out[0]), ["      1322 │ +   let mut left›"]);
        // A wide char that would cross the edge leaves a blank before `›`.
        let out = laid_out(&t, &["+日本語のテキスト"], 22, false);
        assert_eq!(text(&out[0]), ["      1322 │ +日本語 ›"]);
        // Too narrow to wrap: cut as with wrap off.
        let out = laid_out(&t, &["+   let mut left"], 15, true);
        assert_eq!(text(&out[0]), ["      1322 │ +›"]);
    }

    /// `text` broken at `first` then `rest` columns, each row as a string.
    fn broken(text: &str, first: usize, rest: usize) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        rows(&chars, first, rest)
            .into_iter()
            .map(|r| chars[r].iter().collect())
            .collect()
    }

    /// The design canvas's `DiffWrap` artboard: 55 columns, text from
    /// column 14 (after `  323  323 │ +`), continuation rows indented four
    /// past the line's own indent.
    fn artboard(text: &str) -> Vec<String> {
        let first = 55 - 14;
        let lead = text.chars().take_while(|c| *c == ' ').count();
        broken(text, first, first - (lead + 4))
    }

    #[test]
    fn the_artboard_lines_break_at_the_last_break_that_fits() {
        assert_eq!(
            artboard("    let base = Style::new().bg(t.bar_bg).fg(t.bar_fg);"),
            ["    let base = Style::new().bg(t.bar_bg)", ".fg(t.bar_fg);"]
        );
        assert_eq!(
            artboard("   let mut left = vec![mode_pill(t, app.mode())];"),
            ["   let mut left = vec![mode_pill(t, ", "app.mode())];"]
        );
        assert_eq!(
            artboard("   left.extend(breadcrumbs(t, &app.panes, app.focused_section()));"),
            [
                "   left.extend(breadcrumbs(t, &app.panes,",
                "app.focused_section()));"
            ]
        );
    }

    #[test]
    fn a_row_ends_beside_whitespace_or_punctuation_never_inside_a_word() {
        assert_eq!(broken("alpha beta gamma", 10, 10), ["alpha beta", "gamma"]);
        assert_eq!(broken("foo.bar(baz)", 9, 9), ["foo.bar(", "baz)"]);
        // `_` joins a word, and so does a field's `.`: no break fits.
        assert_eq!(
            broken("x.focused_section", 12, 12),
            ["x.focused_se", "ction"]
        );
        // A chained call goes on with its `.`; an empty `()` stays whole.
        assert_eq!(broken("a.b().c()", 6, 6), ["a.b()", ".c()"]);
    }

    #[test]
    fn a_word_wider_than_the_row_breaks_at_the_width() {
        assert_eq!(broken("abcdefghij", 4, 3), ["abcd", "efg", "hij"]);
    }

    #[test]
    fn a_later_row_drops_the_whitespace_it_starts_with() {
        assert_eq!(broken("one     two", 4, 8), ["one ", "two"]);
        assert_eq!(broken("trailing   ", 8, 8), ["trailing"]);
    }

    #[test]
    fn wide_chars_count_two_columns_and_never_split() {
        assert_eq!(
            broken("日本語のテキスト", 5, 5),
            ["日本", "語の", "テキ", "スト"]
        );
        // A char wider than the row still advances.
        assert_eq!(broken("日本", 1, 1), ["日", "本"]);
    }

    #[test]
    fn a_line_that_fits_or_is_empty_is_one_row() {
        assert_eq!(broken("short", 10, 6), ["short"]);
        assert_eq!(broken("", 10, 6), [""]);
    }
}
