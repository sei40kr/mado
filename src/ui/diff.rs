//! A diff drawn the same way in every backend: hunk lines behind an
//! old/new line-number gutter with the changed words lit, a path with its
//! basename emphasised, and the diffstat bar. Pure: lines in, lines out.

use std::ops::Range;

use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use similar::{ChangeTag, TextDiff};
use unicode_width::UnicodeWidthStr;

use crate::theme::Theme;

/// Below this share of unchanged characters a pair of lines is a rewrite,
/// and lighting its words would light nearly all of them.
const MIN_SIMILARITY: f32 = 0.4;

/// Character ranges of a line's text.
pub type Ranges = Vec<Range<usize>>;

/// The character ranges a removed line (`old`) and its added replacement
/// (`new`) differ in, word by word. `None` when they share too little for
/// the highlight to help.
pub fn word_changes(old: &str, new: &str) -> Option<(Ranges, Ranges)> {
    let diff = TextDiff::from_words(old, new);
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    let (mut o, mut n, mut same) = (0usize, 0usize, 0usize);
    for change in diff.iter_all_changes() {
        let len = change.value().chars().count();
        match change.tag() {
            ChangeTag::Equal => {
                o += len;
                n += len;
                same += len;
            }
            ChangeTag::Delete => {
                push_range(&mut removed, o..o + len);
                o += len;
            }
            ChangeTag::Insert => {
                push_range(&mut added, n..n + len);
                n += len;
            }
        }
    }
    let longest = o.max(n).max(1);
    (same as f32 / longest as f32 >= MIN_SIMILARITY).then_some((removed, added))
}

/// Append `r`, merging it into the last range when they touch.
fn push_range(ranges: &mut Vec<Range<usize>>, r: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if last.end == r.start => last.end = r.end,
        _ => ranges.push(r),
    }
}

/// The hunk's `@@ -a,b +c,d @@` header, its function context in bold.
pub fn hunk_header(t: &Theme, header: &str) -> Line<'static> {
    let style = Style::new().fg(t.hunk_header).bg(t.hunk_header_bg);
    let (range, context) = match header.match_indices("@@").nth(1) {
        Some((i, _)) => header.split_at(i + 2),
        None => (header, ""),
    };
    Line::from(vec![
        Span::styled(range.to_string(), style),
        Span::styled(context.to_string(), style.bold()),
    ])
    .style(Style::new().bg(t.hunk_header_bg))
}

/// One line per hunk line, in order (staging a line maps the body index
/// back to it): the old and new line numbers, a `│`, the sign and the
/// text. Added and removed lines carry their background across the gutter;
/// a removed line followed by its replacement lights the words that
/// changed.
pub fn hunk_lines(
    t: &Theme,
    old_start: u32,
    new_start: u32,
    lines: &[String],
) -> Vec<Line<'static>> {
    let words = paired_words(lines);
    let w = number_width(old_start, new_start, lines.len());
    let (mut old, mut new) = (old_start as usize, new_start as usize);
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let (sign, text) = l.split_at(l.chars().next().map_or(0, char::len_utf8));
            let blank = " ".repeat(w);
            let (numbers, line_bg, word_bg, sign_fg) = match sign {
                "+" => {
                    new += 1;
                    (
                        format!(" {blank} {:>w$} │", new - 1),
                        Some(t.diff_add_bg),
                        t.diff_add_word,
                        t.diff_add,
                    )
                }
                "-" => {
                    old += 1;
                    (
                        format!(" {:>w$} {blank} │", old - 1),
                        Some(t.diff_remove_bg),
                        t.diff_remove_word,
                        t.diff_remove,
                    )
                }
                "\\" => {
                    return Line::from(Span::styled(
                        format!(" {blank} {blank}   {l}"),
                        Style::new().dim(),
                    ));
                }
                _ => {
                    old += 1;
                    new += 1;
                    (
                        format!(" {:>w$} {:>w$} │", old - 1, new - 1),
                        None,
                        t.diff_add_word,
                        t.line_number,
                    )
                }
            };
            let bg = |s: Style| match line_bg {
                Some(bg) => s.bg(bg),
                None => s,
            };
            let mut spans = vec![
                Span::styled(numbers, bg(Style::new().fg(t.line_number))),
                Span::styled(format!(" {sign}"), bg(Style::new().fg(sign_fg))),
            ];
            spans.extend(lit(
                text,
                words[i].as_deref().unwrap_or(&[]),
                bg(Style::new()),
                word_bg,
            ));
            Line::from(spans).style(bg(Style::new()))
        })
        .collect()
}

/// What leads a row that continues a hunk line past the right edge: the
/// gutter `hunk_lines` gives the same hunk, with the numbers left blank and
/// `↪` in the sign column.
pub fn continuation(t: &Theme, old_start: u32, new_start: u32, lines: &[String]) -> Line<'static> {
    let blank = " ".repeat(number_width(old_start, new_start, lines.len()));
    Line::from(Span::styled(
        format!(" {blank} {blank} │ ↪"),
        Style::new().fg(t.line_number),
    ))
}

/// The columns of each line-number column of a hunk of `len` lines.
fn number_width(old_start: u32, new_start: u32, len: usize) -> usize {
    let last = old_start.max(new_start) as usize + len;
    digits(last).max(3)
}

fn digits(n: usize) -> usize {
    n.to_string().len()
}

/// For each hunk line, the character ranges of its text to light: a run of
/// removed lines directly followed by a run of added ones pairs them up in
/// order.
fn paired_words(lines: &[String]) -> Vec<Option<Ranges>> {
    let mut out = vec![None; lines.len()];
    let sign = |i: usize| lines.get(i).and_then(|l| l.chars().next());
    let mut i = 0;
    while i < lines.len() {
        let removed = (i..).take_while(|&j| sign(j) == Some('-')).count();
        let added = (i + removed..)
            .take_while(|&j| sign(j) == Some('+'))
            .count();
        for k in 0..removed.min(added) {
            let (o, n) = (i + k, i + removed + k);
            if let Some((r, a)) = word_changes(&lines[o][1..], &lines[n][1..]) {
                out[o] = Some(r);
                out[n] = Some(a);
            }
        }
        i += (removed + added).max(1);
    }
    out
}

/// `text` as spans, the chars in `ranges` on `word_bg`.
fn lit(
    text: &str,
    ranges: &[Range<usize>],
    base: Style,
    word_bg: ratatui::style::Color,
) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut at = 0usize;
    let chars: Vec<char> = text.chars().collect();
    for r in ranges {
        let (start, end) = (r.start.min(chars.len()), r.end.min(chars.len()));
        if start > at {
            spans.push(Span::styled(
                chars[at..start].iter().collect::<String>(),
                base,
            ));
        }
        if end > start {
            spans.push(Span::styled(
                chars[start..end].iter().collect::<String>(),
                base.bg(word_bg),
            ));
        }
        at = end.max(at);
    }
    if at < chars.len() || spans.is_empty() {
        spans.push(Span::styled(
            chars[at.min(chars.len())..].iter().collect::<String>(),
            base,
        ));
    }
    spans
}

/// How many lines a hunk adds and removes.
pub fn count(lines: &[String]) -> (usize, usize) {
    lines
        .iter()
        .fold((0, 0), |(a, r), l| match l.as_bytes().first() {
            Some(b'+') => (a + 1, r),
            Some(b'-') => (a, r + 1),
            _ => (a, r),
        })
}

/// `path  +a −r`: a file and the lines it adds and removes, a side with
/// nothing left out; how a confirmation lists a file it would lose.
pub fn file_stat(path: &str, (added, removed): (usize, usize)) -> String {
    let mut out = path.to_string();
    if added > 0 {
        out.push_str(&format!("  +{added}"));
    }
    if removed > 0 {
        out.push_str(if added > 0 { " " } else { "  " });
        out.push_str(&format!("−{removed}"));
    }
    out
}

/// A path as its dimmed directory and its emphasised basename.
pub fn path_spans(path: &str) -> Vec<Span<'static>> {
    let (dir, base) = match path.trim_end_matches('/').rfind('/') {
        Some(i) => path.split_at(i + 1),
        None => ("", path),
    };
    let mut spans = Vec::new();
    if !dir.is_empty() {
        spans.push(Span::styled(dir.to_string(), Style::new().dim()));
    }
    spans.push(Span::styled(
        base.to_string(),
        Style::new().add_modifier(Modifier::BOLD),
    ));
    spans
}

/// Cells in the diffstat bar.
pub const BAR: usize = 8;

/// The diffstat for a right margin: `+a −r`, padded to `num_width`
/// columns, then a bar of `BAR` cells whose filled part is the file's share
/// of `most` (the largest change in the list), green for what it adds and
/// red for what it removes.
pub fn stat(
    t: &Theme,
    added: usize,
    removed: usize,
    most: usize,
    num_width: usize,
) -> Line<'static> {
    let mut nums = Vec::new();
    if added > 0 {
        nums.push(Span::styled(
            format!("+{added}"),
            Style::new().fg(t.diff_add),
        ));
    }
    if removed > 0 {
        if !nums.is_empty() {
            nums.push(Span::raw(" "));
        }
        nums.push(Span::styled(
            format!("−{removed}"),
            Style::new().fg(t.diff_remove),
        ));
    }
    let used: usize = nums.iter().map(|s| s.content.width()).sum();
    nums.push(Span::raw(" ".repeat(num_width.saturating_sub(used) + 2)));
    let total = added + removed;
    let filled = if total == 0 {
        0
    } else {
        (total * BAR).div_ceil(most.max(total)).clamp(1, BAR)
    };
    let plus = (filled * added + total / 2).checked_div(total).unwrap_or(0);
    let plus = if added > 0 {
        plus.max(1).min(filled)
    } else {
        0
    };
    nums.push(Span::styled("▰".repeat(plus), Style::new().fg(t.diff_add)));
    nums.push(Span::styled(
        "▰".repeat(filled - plus),
        Style::new().fg(t.diff_remove),
    ));
    nums.push(Span::styled("▱".repeat(BAR - filled), Style::new().dim()));
    Line::from(nums)
}

/// The width `stat` needs for the numbers of an `(added, removed)` list.
pub fn stat_width(counts: impl IntoIterator<Item = (usize, usize)>) -> usize {
    counts
        .into_iter()
        .map(|(a, r)| {
            let a = if a > 0 { digits(a) + 1 } else { 0 };
            let r = if r > 0 { digits(r) + 1 } else { 0 };
            a + r + usize::from(a > 0 && r > 0)
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(ls: &[&str]) -> Vec<String> {
        ls.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn word_changes_light_only_what_changed() {
        let (r, a) = word_changes("let left = vec![x];", "let mut left = vec![x];").unwrap();
        assert!(r.is_empty());
        assert_eq!(a, vec![4..8]);
        let (r, a) = word_changes("a = old b", "a = new b").unwrap();
        assert_eq!(r, vec![4..7]);
        assert_eq!(a, vec![4..7]);
    }

    #[test]
    fn word_changes_skip_a_rewrite() {
        assert_eq!(
            word_changes("completely different", "nothing alike here"),
            None
        );
    }

    #[test]
    fn hunk_lines_number_both_sides_and_keep_one_line_each() {
        // Distinct backgrounds, to tell the lit words apart.
        let t = Theme::preset("tokyo-night").unwrap();
        let out = hunk_lines(
            &t,
            9,
            9,
            &lines(&[
                " ctx",
                "-old line",
                "+new line",
                "+more",
                "\\ No newline at end of file",
            ]),
        );
        let text: Vec<String> = out.iter().map(|l| l.to_string()).collect();
        assert_eq!(
            text,
            vec![
                "   9   9 │  ctx",
                "  10     │ -old line",
                "      10 │ +new line",
                "      11 │ +more",
                "           \\ No newline at end of file",
            ]
        );
        // "old" and "new" are lit on their lines; "more" has no pair.
        let lit_text = |l: &Line| -> String {
            l.spans
                .iter()
                .filter(|s| {
                    s.style.bg == Some(t.diff_add_word) || s.style.bg == Some(t.diff_remove_word)
                })
                .map(|s| s.content.to_string())
                .collect()
        };
        assert_eq!(lit_text(&out[1]), "old");
        assert_eq!(lit_text(&out[2]), "new");
        assert_eq!(lit_text(&out[3]), "");
    }

    #[test]
    fn a_continuation_is_as_wide_as_the_gutter_before_the_text() {
        let t = Theme::default();
        // 998 + 2 lines reach four digits.
        let hunk = lines(&[" ctx", "+new"]);
        let out = hunk_lines(&t, 998, 998, &hunk);
        let more = continuation(&t, 998, 998, &hunk);
        for (line, text) in out.iter().zip(["ctx", "new"]) {
            let line = line.to_string();
            assert_eq!(more.width(), line[..line.find(text).unwrap()].width());
        }
        assert!(more.to_string().ends_with(" │ ↪"));
    }

    #[test]
    fn path_spans_dim_the_directory() {
        let spans = path_spans("src/ui/render.rs");
        assert_eq!(spans[0].content, "src/ui/");
        assert_eq!(spans[1].content, "render.rs");
        assert_eq!(path_spans("Cargo.toml").len(), 1);
        assert_eq!(path_spans("docs/shots/")[0].content, "docs/");
    }

    #[test]
    fn stat_bars_scale_to_the_largest_change() {
        let t = Theme::default();
        let w = stat_width([(9, 3), (142, 0)]);
        assert_eq!(w, 5);
        assert_eq!(stat(&t, 9, 3, 142, w).to_string(), "+9 −3  ▰▱▱▱▱▱▱▱");
        assert_eq!(stat(&t, 142, 0, 142, w).to_string(), "+142   ▰▰▰▰▰▰▰▰");
        assert_eq!(stat(&t, 0, 40, 40, w).to_string(), "−40    ▰▰▰▰▰▰▰▰");
        assert_eq!(count(&lines(&[" a", "+b", "-c", "+d"])), (2, 1));
    }
}
