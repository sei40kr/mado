//! Each revision's parents, traced from the graph `jj log` draws, so the
//! log can lay its own graph out (see `ui::graph`). Pure.

use std::collections::HashSet;

use super::types::LogRow;
use crate::ui::graph::Edge;

/// The glyphs a curved or square graph is drawn with, besides its nodes.
const LINES: &str = " │─├┤┬┴┼╭╮╰╯┌┐└┘~";

/// One line of the character grid.
struct GridLine {
    cells: Vec<char>,
    /// The revision drawn here: its column and its index among the
    /// revisions.
    node: Option<(usize, usize)>,
    /// A "~  (elided revisions)" line: its `~` stands for revisions left
    /// out, not for the end of an edge.
    elided: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Dir {
    Down,
    Left,
    Right,
}

/// One entry per `LogRow::Rev`: its parents, by index among the revisions,
/// in the order jj draws them (straight down first). An edge through
/// "(elided revisions)" is dashed; an edge ending in a bare `~` leaves the
/// log and is dropped. `None` when the graph holds a glyph other than the
/// curved or square style's (the ascii styles), so the log keeps jj's text.
pub fn edges(rows: &[LogRow]) -> Option<Vec<Vec<Edge>>> {
    let mut grid = Vec::new();
    let mut nodes = Vec::new();
    for row in rows {
        match row {
            LogRow::Rev(e) => {
                let cells: Vec<char> = e.graph.chars().collect();
                let col = cells.iter().position(|&c| !LINES.contains(c))?;
                if cells[col + 1..].iter().any(|&c| !LINES.contains(c)) {
                    return None;
                }
                nodes.push(grid.len());
                grid.push(GridLine {
                    cells,
                    node: Some((col, nodes.len() - 1)),
                    elided: false,
                });
                for (graph, _) in &e.body {
                    grid.push(GridLine {
                        cells: lines_only(graph)?,
                        node: None,
                        elided: false,
                    });
                }
            }
            LogRow::Graph(line) => {
                let split = line
                    .find(|c: char| !LINES.contains(c) && !"|/\\".contains(c))
                    .unwrap_or(line.len());
                let (graph, text) = line.split_at(split);
                grid.push(GridLine {
                    cells: lines_only(graph)?,
                    node: None,
                    elided: !text.is_empty(),
                });
            }
        }
    }
    Some(
        nodes
            .iter()
            .map(|&at| {
                let (col, _) = grid[at].node.expect("a node line");
                trace(&grid, at + 1, col)
            })
            .collect(),
    )
}

fn lines_only(graph: &str) -> Option<Vec<char>> {
    graph
        .chars()
        .all(|c| LINES.contains(c))
        .then(|| graph.chars().collect())
}

/// The revisions reached from the top of `(line, col)`, going down and
/// sideways along the lines but never up.
fn trace(grid: &[GridLine], line: usize, col: usize) -> Vec<Edge> {
    let mut out: Vec<Edge> = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![(line, col, Dir::Down, false)];
    while let Some((line, col, dir, dashed)) = stack.pop() {
        let Some(row) = grid.get(line) else {
            continue;
        };
        if !seen.insert((line, col, dir)) {
            continue;
        }
        if let Some((at, rev)) = row.node
            && at == col
        {
            if dir == Dir::Down && out.iter().all(|e| e.to != rev) {
                out.push(Edge { to: rev, dashed });
            }
            continue;
        }
        let glyph = row.cells.get(col).copied().unwrap_or(' ');
        let (up, down, left, right) = arms(glyph);
        let exits: &[Dir] = match (dir, glyph) {
            (Dir::Down, '~') if row.elided => &[Dir::Down],
            // A vertical line inside a horizontal run is a crossing.
            (Dir::Left | Dir::Right, '│' | '┼') => &[dir],
            (Dir::Down, '┼') => &[Dir::Down],
            (Dir::Down, _) if !up => &[],
            (Dir::Right, _) if !left => &[],
            (Dir::Left, _) if !right => &[],
            (Dir::Down, _) => match (down, left, right) {
                (true, false, true) => &[Dir::Down, Dir::Right],
                (true, true, false) => &[Dir::Down, Dir::Left],
                (true, _, _) => &[Dir::Down],
                (false, true, true) => &[Dir::Left, Dir::Right],
                (false, true, false) => &[Dir::Left],
                (false, false, true) => &[Dir::Right],
                (false, false, false) => &[],
            },
            (Dir::Right, _) => match (down, right) {
                (true, true) => &[Dir::Down, Dir::Right],
                (true, false) => &[Dir::Down],
                (false, true) => &[Dir::Right],
                (false, false) => &[],
            },
            (Dir::Left, _) => match (down, left) {
                (true, true) => &[Dir::Down, Dir::Left],
                (true, false) => &[Dir::Down],
                (false, true) => &[Dir::Left],
                (false, false) => &[],
            },
        };
        let dashed = dashed || glyph == '~';
        // Pushed last first, so the way down is followed before the sides.
        for &exit in exits.iter().rev() {
            stack.push(match exit {
                Dir::Down => (line + 1, col, exit, dashed),
                Dir::Left if col > 0 => (line, col - 1, exit, dashed),
                Dir::Left => continue,
                Dir::Right => (line, col + 1, exit, dashed),
            });
        }
    }
    out
}

/// Which sides a glyph's lines reach: up, down, left, right.
fn arms(glyph: char) -> (bool, bool, bool, bool) {
    match glyph {
        '│' => (true, true, false, false),
        '─' => (false, false, true, true),
        '├' => (true, true, false, true),
        '┤' => (true, true, true, false),
        '┬' => (false, true, true, true),
        '┴' => (true, false, true, true),
        '┼' => (true, true, true, true),
        '╭' | '┌' => (false, true, false, true),
        '╮' | '┐' => (false, true, true, false),
        '╰' | '└' => (true, false, false, true),
        '╯' | '┘' => (true, false, true, false),
        _ => (false, false, false, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jj::parse::parse_log_rows;

    /// `jj log -T description` output as the rows mado's template yields:
    /// a line with a node is a revision named by its description ("root"
    /// for the root, which has none).
    fn rows(fixture: &str) -> Vec<LogRow> {
        let text: String = fixture
            .lines()
            .map(|line| {
                let node = line.find(|c: char| !LINES.contains(c));
                match node {
                    Some(at) if line[at..].starts_with(['@', '○', '◆', '×']) => {
                        let after = at + line[at..].chars().next().unwrap().len_utf8();
                        let text = line[after..]
                            .find(|c| !LINES.contains(c))
                            .map_or(line.len(), |i| after + i);
                        let (graph, name) = line.split_at(text);
                        let name = if name.is_empty() { "root" } else { name };
                        format!("{graph}\0{name}\0{name}\0\0\0{name}\0\0\0\0\0\0\n")
                    }
                    _ => format!("{line}\n"),
                }
            })
            .collect();
        parse_log_rows(&text)
    }

    /// Each revision with its parents by name, `~` marking a dashed edge.
    fn parents(fixture: &str) -> Vec<String> {
        let rows = rows(fixture);
        let names: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                LogRow::Rev(e) => Some(e.subject.as_str()),
                LogRow::Graph(_) => None,
            })
            .collect();
        edges(&rows)
            .expect("a curved graph")
            .iter()
            .zip(&names)
            .map(|(edges, name)| {
                let to: Vec<String> = edges
                    .iter()
                    .map(|e| format!("{}{}", if e.dashed { "~" } else { "" }, names[e.to]))
                    .collect();
                format!("{name}: {}", to.join(" "))
            })
            .collect()
    }

    #[test]
    fn every_revision_reaches_its_parents_through_joins_and_crossings() {
        let all = "\
@      octo
├─┬─╮
│ │ ○  top
│ │ ○    merge
│ │ ├─╮
│ │ │ ○  side2
│ │ │ ○  side1
│ │ ○ │  a3
│ ○ │ │  third
○ │ │ │  other
├─│─╯ │
○ │   │  a2
├─│───╯
○ │  a1
├─╯
○  root1
◆
";
        assert_eq!(
            parents(all),
            [
                "octo: other third top",
                "top: merge",
                "merge: a3 side2",
                "side2: side1",
                "side1: a1",
                "a3: a2",
                "third: root1",
                "other: a2",
                "a2: a1",
                "a1: root1",
                "root1: root",
                "root: ",
            ]
        );
    }

    #[test]
    fn an_edge_through_elided_revisions_is_dashed() {
        let elided = "\
@      octo
├─┬─╮
│ │ ○  top
│ │ ○    merge
│ │ ├─╮
│ │ │ ○  side2
│ │ │ ~  (elided revisions)
│ │ ○ │  a3
│ │ ~ │  (elided revisions)
│ │ ├─╯
│ ○ │  third
○ │ │  other
~ │ │  (elided revisions)
├─│─╯
○ │  a1
├─╯
○  root1
◆
";
        assert_eq!(
            parents(elided),
            [
                "octo: other third top",
                "top: merge",
                "merge: a3 side2",
                "side2: ~a1",
                "a3: ~a1",
                "third: root1",
                "other: ~a1",
                "a1: root1",
                "root1: root",
                "root: ",
            ]
        );
    }

    #[test]
    fn an_edge_ending_in_a_bare_tilde_leaves_the_log() {
        let cut = "\
○  third
│
~

○  other
~  (elided revisions)
│ ○  top
│ ~  (elided revisions)
├─╯
○  a1
│
~
";
        assert_eq!(parents(cut), ["third: ", "other: ~a1", "top: ~a1", "a1: "]);
    }

    #[test]
    fn a_description_line_is_part_of_the_graph() {
        let mut rows = rows("○    merge\n│ │\n│ ○  side\n○ │  base\n");
        // The merge's second description line sits beside its fork.
        if let LogRow::Rev(e) = &mut rows[0] {
            e.body.push(("├─╮  ".into(), "more".into()));
        }
        let to: Vec<usize> = edges(&rows).unwrap()[0].iter().map(|e| e.to).collect();
        assert_eq!(to, [2, 1]);
    }

    #[test]
    fn an_ascii_graph_is_not_traced() {
        assert_eq!(edges(&rows("@  a\n|\no  b\n")), None);
        assert_eq!(edges(&rows("@    a\n|\\\n| o  b\n|/\no  c\n")), None);
    }
}
