//! The log's commit graph, laid out from each commit's parents: which
//! column (lane) each commit sits in, where merges open lanes and where
//! lanes waiting for the same commit join. Pure: hashes in, cells out.

use std::collections::HashSet;

/// One column of a graph line: its glyph and the character after it, each
/// with a lane colour (an index the builder cycles through the theme's
/// lane roles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub glyph: char,
    pub glyph_lane: usize,
    pub fill: char,
    pub fill_lane: usize,
}

const BLANK: Cell = Cell {
    glyph: ' ',
    glyph_lane: 0,
    fill: ' ',
    fill_lane: 0,
};

/// The graph around one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// A line before the commit where other lanes waiting for it join its
    /// column ("├─╯").
    pub join: Option<Vec<Cell>>,
    /// The commit's own line: `●` in its lane, merges opening lanes beside
    /// it ("●─╮").
    pub node: Vec<Cell>,
    /// The lanes running on below the commit, for lines under it.
    pub below: Vec<Cell>,
}

#[derive(Debug, Clone)]
struct Lane {
    /// The commit this lane runs down to.
    wants: String,
    color: usize,
}

/// Lay out `commits`, newest first, as `(hash, parents)`. A parent that is
/// not listed below its child (cut off by a limit or a filter) opens no
/// lane. A lane opened while no other runs takes the first colour; every
/// other new lane takes the next one, so lanes that run side by side differ.
pub fn layout<'a>(commits: impl IntoIterator<Item = (&'a str, &'a [String])> + Clone) -> Vec<Row> {
    let listed: HashSet<&str> = commits.clone().into_iter().map(|(h, _)| h).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut lanes: Vec<Option<Lane>> = Vec::new();
    let mut next_color = 1;
    let mut rows = Vec::new();
    for (hash, parents) in commits {
        seen.insert(hash);
        let waiting: Vec<usize> = (0..lanes.len())
            .filter(|&i| lanes[i].as_ref().is_some_and(|l| l.wants == hash))
            .collect();
        let col = match waiting.first() {
            Some(&c) => c,
            None => open(&mut lanes, hash, &mut next_color),
        };
        let join = (waiting.len() > 1).then(|| {
            let mut cells = vertical(&lanes);
            for &j in &waiting[1..] {
                let color = lane_color(&lanes, j);
                bridge(
                    &mut cells,
                    &lanes,
                    col,
                    j,
                    if j > col { '╯' } else { '╰' },
                    color,
                );
            }
            let right = waiting[1..].iter().any(|&j| j > col);
            let left = waiting[1..].iter().any(|&j| j < col);
            cells[col].glyph = match (left, right) {
                (true, true) => '┼',
                (true, false) => '┤',
                _ => '├',
            };
            for &j in &waiting[1..] {
                lanes[j] = None;
            }
            cells
        });

        let parents: Vec<&str> = parents
            .iter()
            .map(String::as_str)
            .filter(|p| listed.contains(p) && !seen.contains(p))
            .collect();
        let mut node = vertical(&lanes);
        node[col].glyph = '●';
        match parents.first() {
            Some(first) => {
                lanes[col].as_mut().expect("the commit's lane").wants = first.to_string()
            }
            None => lanes[col] = None,
        }
        for p in parents.iter().skip(1) {
            let at = open(&mut lanes, p, &mut next_color);
            node.resize(lanes.len(), BLANK);
            let color = lane_color(&lanes, at);
            bridge(
                &mut node,
                &lanes,
                col,
                at,
                if at > col { '╮' } else { '╭' },
                color,
            );
        }
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
        rows.push(Row {
            join,
            node,
            below: vertical(&lanes),
        });
    }
    rows
}

/// Put a lane waiting for `wants` in the first free column.
fn open(lanes: &mut Vec<Option<Lane>>, wants: &str, next_color: &mut usize) -> usize {
    let color = if lanes.iter().all(Option::is_none) {
        0
    } else {
        *next_color += 1;
        *next_color - 1
    };
    let lane = Some(Lane {
        wants: wants.to_string(),
        color,
    });
    match lanes.iter().position(Option::is_none) {
        Some(i) => {
            lanes[i] = lane;
            i
        }
        None => {
            lanes.push(lane);
            lanes.len() - 1
        }
    }
}

fn lane_color(lanes: &[Option<Lane>], i: usize) -> usize {
    lanes[i].as_ref().map_or(0, |l| l.color)
}

/// `│` in every running lane.
fn vertical(lanes: &[Option<Lane>]) -> Vec<Cell> {
    lanes
        .iter()
        .map(|l| match l {
            Some(l) => Cell {
                glyph: '│',
                glyph_lane: l.color,
                ..BLANK
            },
            None => BLANK,
        })
        .collect()
}

/// A horizontal line from column `from` to `to`, ending in `end`, in
/// `color`. A running lane it crosses shows `┼`.
fn bridge(
    cells: &mut [Cell],
    lanes: &[Option<Lane>],
    from: usize,
    to: usize,
    end: char,
    color: usize,
) {
    let (lo, hi) = (from.min(to), from.max(to));
    for (k, cell) in cells.iter_mut().enumerate().take(hi).skip(lo) {
        cell.fill = '─';
        cell.fill_lane = color;
        if k != lo {
            cell.glyph = if lanes[k].is_some() && cell.glyph == '│' {
                '┼'
            } else {
                '─'
            };
            cell.glyph_lane = color;
        }
    }
    cells[to].glyph = end;
    cells[to].glyph_lane = color;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(cells: &[Cell]) -> String {
        cells
            .iter()
            .flat_map(|c| [c.glyph, c.fill])
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// The graph as text, one line per join, node and the commit's hash.
    fn graph(log: &[(&str, &[&str])]) -> Vec<String> {
        let owned: Vec<(String, Vec<String>)> = log
            .iter()
            .map(|(h, ps)| (h.to_string(), ps.iter().map(|p| p.to_string()).collect()))
            .collect();
        let rows = layout(owned.iter().map(|(h, ps)| (h.as_str(), ps.as_slice())));
        let mut out = Vec::new();
        for ((hash, _), row) in log.iter().zip(&rows) {
            if let Some(join) = &row.join {
                out.push(draw(join));
            }
            out.push(format!("{} {hash}", draw(&row.node)));
        }
        out
    }

    fn colors(log: &[(&str, &[&str])]) -> Vec<Vec<usize>> {
        let owned: Vec<(String, Vec<String>)> = log
            .iter()
            .map(|(h, ps)| (h.to_string(), ps.iter().map(|p| p.to_string()).collect()))
            .collect();
        layout(owned.iter().map(|(h, ps)| (h.as_str(), ps.as_slice())))
            .iter()
            .map(|r| r.node.iter().map(|c| c.glyph_lane).collect())
            .collect()
    }

    #[test]
    fn a_line_of_commits_stays_in_one_lane() {
        assert_eq!(
            graph(&[("c", &["b"]), ("b", &["a"]), ("a", &[])]),
            ["● c", "● b", "● a"]
        );
    }

    #[test]
    fn a_merge_opens_a_lane_that_joins_at_the_fork() {
        assert_eq!(
            graph(&[
                ("m", &["b", "t2"]),
                ("t2", &["t1"]),
                ("t1", &["a"]),
                ("b", &["a"]),
                ("a", &[]),
            ]),
            ["●─╮ m", "│ ● t2", "│ ● t1", "● │ b", "├─╯", "● a"]
        );
    }

    #[test]
    fn branches_join_where_they_meet() {
        // Two tips (as with --all) on one base.
        assert_eq!(
            graph(&[("x", &["a"]), ("y", &["a"]), ("a", &[])]),
            ["● x", "│ ● y", "├─╯", "● a"]
        );
    }

    #[test]
    fn a_freed_lane_is_reused_with_the_next_colour() {
        let log: &[(&str, &[&str])] = &[
            ("m2", &["c", "s2"]),
            ("s2", &["c"]),
            ("c", &["m1"]),
            ("m1", &["a", "s1"]),
            ("s1", &["a"]),
            ("a", &[]),
        ];
        assert_eq!(
            graph(log),
            [
                "●─╮ m2",
                "│ ● s2",
                "├─╯",
                "● c",
                "●─╮ m1",
                "│ ● s1",
                "├─╯",
                "● a"
            ]
        );
        let c = colors(log);
        // Column 1 is reused: the second side branch gets a new colour.
        assert_eq!(c[1][1], 1);
        assert_eq!(c[4][1], 2);
        assert_eq!(c[0][0], c[5][0], "the main line keeps its colour");
    }

    #[test]
    fn a_parent_outside_the_log_opens_no_lane() {
        // `-n 2` cut the history: b's parent is not listed.
        assert_eq!(graph(&[("c", &["b"]), ("b", &["a"])]), ["● c", "● b"]);
        let rows = layout([("b", &["a".to_string()][..])]);
        assert!(rows[0].below.is_empty());
    }

    #[test]
    fn below_shows_the_lanes_running_past() {
        let owned = [
            ("m".to_string(), vec!["b".to_string(), "t".to_string()]),
            ("t".to_string(), vec!["b".to_string()]),
            ("b".to_string(), vec![]),
        ];
        let rows = layout(owned.iter().map(|(h, ps)| (h.as_str(), ps.as_slice())));
        assert_eq!(draw(&rows[1].below), "│ │");
    }
}
