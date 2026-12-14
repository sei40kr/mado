//! The log's commit graph, laid out from each commit's parents: which
//! column (lane) each commit sits in, where merges open lanes and where
//! lanes waiting for the same commit join. Pure: parent indices in,
//! geometry out; the text graph is drawn from the geometry.

/// An edge from a commit to one of its parents, by the parent's index in
/// the list (newest first). `dashed`: jj's indirect edge (elided revisions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub to: usize,
    pub dashed: bool,
}

/// A lane running through part of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Track {
    pub lane: usize,
    /// An index the builder cycles through the theme's lane roles.
    pub color: usize,
    pub dashed: bool,
}

/// The graph around one commit, as geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The node's column.
    pub lane: usize,
    /// The node's lane colour.
    pub color: usize,
    /// A lane runs down into the node; `Some(dashed)`.
    pub from_above: Option<bool>,
    /// The node's lane runs on to its first parent; `Some(dashed)`.
    pub to_below: Option<bool>,
    /// Lanes crossing the whole row.
    pub passing: Vec<Track>,
    /// Lanes from the top that end in the node, beside its own.
    pub joins: Vec<Track>,
    /// Lanes the node opens to its other parents, leaving at the bottom.
    pub forks: Vec<Track>,
}

impl Row {
    /// The lanes under the node: passing, forks and its own.
    pub fn below(&self) -> Vec<Track> {
        let mut tracks = [self.passing.as_slice(), &self.forks].concat();
        tracks.extend(self.to_below.map(|dashed| self.own(dashed)));
        tracks
    }

    /// The lanes over the node: passing, joins and its own.
    pub fn above(&self) -> Vec<Track> {
        let mut tracks = [self.passing.as_slice(), &self.joins].concat();
        tracks.extend(self.from_above.map(|dashed| self.own(dashed)));
        tracks
    }

    /// The lanes the row spans, the node's included.
    pub fn lanes(&self) -> usize {
        width(&self.above())
            .max(width(&self.below()))
            .max(self.lane + 1)
    }

    fn own(&self, dashed: bool) -> Track {
        Track {
            lane: self.lane,
            color: self.color,
            dashed,
        }
    }

    /// The row as text: a join line before the commit when lanes join it,
    /// the commit's own line, and the lanes running on below it.
    pub fn text(&self) -> TextRow {
        let above = self.above();
        let col = self.lane;
        let join = (!self.joins.is_empty()).then(|| {
            let mut cells = vertical(&above, width(&above));
            for j in &self.joins {
                let end = if j.lane > col { '╯' } else { '╰' };
                bridge(&mut cells, col, j.lane, end, j.color);
            }
            let right = self.joins.iter().any(|j| j.lane > col);
            let left = self.joins.iter().any(|j| j.lane < col);
            cells[col].glyph = match (left, right) {
                (true, true) => '┼',
                (true, false) => '┤',
                _ => '├',
            };
            cells
        });
        let mut node = vertical(&self.passing, width(&above).max(col + 1));
        node[col] = Cell {
            glyph: '●',
            glyph_lane: self.color,
            ..BLANK
        };
        for f in &self.forks {
            node.resize(node.len().max(f.lane + 1), BLANK);
            let end = if f.lane > col { '╮' } else { '╭' };
            bridge(&mut node, col, f.lane, end, f.color);
        }
        let below = self.below();
        TextRow {
            join,
            node,
            below: vertical(&below, width(&below)),
        }
    }
}

/// One column of a graph line: its glyph and the character after it, each
/// with a lane colour.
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

/// The text graph around one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRow {
    /// A line before the commit where other lanes waiting for it join its
    /// column ("├─╯").
    pub join: Option<Vec<Cell>>,
    /// The commit's own line: `●` in its lane, merges opening lanes beside
    /// it ("●─╮").
    pub node: Vec<Cell>,
    /// The lanes running on below the commit, for lines under it.
    pub below: Vec<Cell>,
}

struct Lane {
    /// The commit this lane runs down to, by index.
    wants: usize,
    color: usize,
    dashed: bool,
}

/// Lay out commits, newest first, from each one's parents. An edge to a
/// commit not below its child (cut off by a limit or a filter) opens no
/// lane. A lane opened while no other runs takes the first colour; every
/// other new lane takes the next one, so lanes that run side by side differ.
pub fn layout(parents: &[Vec<Edge>]) -> Vec<Row> {
    let mut lanes: Vec<Option<Lane>> = Vec::new();
    let mut next_color = 1;
    let mut rows = Vec::with_capacity(parents.len());
    for (i, edges) in parents.iter().enumerate() {
        let waiting: Vec<usize> = (0..lanes.len())
            .filter(|&l| lanes[l].as_ref().is_some_and(|l| l.wants == i))
            .collect();
        let passing = (0..lanes.len())
            .filter(|l| lanes[*l].is_some() && !waiting.contains(l))
            .map(|l| track(&lanes, l))
            .collect();
        let joins = waiting.iter().skip(1).map(|&l| track(&lanes, l)).collect();
        let from_above = waiting.first().map(|&l| track(&lanes, l).dashed);
        let col = match waiting.first() {
            Some(&c) => c,
            None => open(&mut lanes, i, false, &mut next_color),
        };
        for &j in waiting.iter().skip(1) {
            lanes[j] = None;
        }
        let color = track(&lanes, col).color;
        let edges: Vec<Edge> = edges.iter().copied().filter(|e| e.to > i).collect();
        lanes[col] = edges.first().map(|e| Lane {
            wants: e.to,
            color,
            dashed: e.dashed,
        });
        let forks = edges
            .iter()
            .skip(1)
            .map(|e| {
                let at = open(&mut lanes, e.to, e.dashed, &mut next_color);
                track(&lanes, at)
            })
            .collect();
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
        rows.push(Row {
            lane: col,
            color,
            from_above,
            to_below: edges.first().map(|e| e.dashed),
            passing,
            joins,
            forks,
        });
    }
    rows
}

fn track(lanes: &[Option<Lane>], i: usize) -> Track {
    let lane = lanes[i].as_ref().expect("a running lane");
    Track {
        lane: i,
        color: lane.color,
        dashed: lane.dashed,
    }
}

/// Put a lane waiting for `wants` in the first free column.
fn open(
    lanes: &mut Vec<Option<Lane>>,
    wants: usize,
    dashed: bool,
    next_color: &mut usize,
) -> usize {
    let color = if lanes.iter().all(Option::is_none) {
        0
    } else {
        *next_color += 1;
        *next_color - 1
    };
    let lane = Some(Lane {
        wants,
        color,
        dashed,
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

/// The columns `tracks` span.
fn width(tracks: &[Track]) -> usize {
    tracks.iter().map(|t| t.lane + 1).max().unwrap_or(0)
}

/// `│` in every lane of `tracks`, over `width` columns.
fn vertical(tracks: &[Track], width: usize) -> Vec<Cell> {
    let mut cells = vec![BLANK; width];
    for t in tracks {
        cells[t.lane] = Cell {
            glyph: '│',
            glyph_lane: t.color,
            ..BLANK
        };
    }
    cells
}

/// A horizontal line from column `from` to `to`, ending in `end`, in
/// `color`. A running lane it crosses shows `┼`.
fn bridge(cells: &mut [Cell], from: usize, to: usize, end: char, color: usize) {
    let (lo, hi) = (from.min(to), from.max(to));
    for (k, cell) in cells.iter_mut().enumerate().take(hi).skip(lo) {
        cell.fill = '─';
        cell.fill_lane = color;
        if k != lo {
            cell.glyph = if cell.glyph == '│' { '┼' } else { '─' };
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

    /// `(hash, parents)` as parent indices; an unlisted parent is dropped.
    fn edges(log: &[(&str, &[&str])]) -> Vec<Vec<Edge>> {
        log.iter()
            .map(|(_, ps)| {
                ps.iter()
                    .filter_map(|p| log.iter().position(|(h, _)| h == p))
                    .map(|to| Edge { to, dashed: false })
                    .collect()
            })
            .collect()
    }

    fn text(log: &[(&str, &[&str])]) -> Vec<TextRow> {
        layout(&edges(log)).iter().map(Row::text).collect()
    }

    /// The graph as text, one line per join, node and the commit's hash.
    fn graph(log: &[(&str, &[&str])]) -> Vec<String> {
        let mut out = Vec::new();
        for ((hash, _), row) in log.iter().zip(text(log)) {
            if let Some(join) = &row.join {
                out.push(draw(join));
            }
            out.push(format!("{} {hash}", draw(&row.node)));
        }
        out
    }

    fn colors(log: &[(&str, &[&str])]) -> Vec<Vec<usize>> {
        text(log)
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
        let rows = text(&[("b", &["a"])]);
        assert!(rows[0].below.is_empty());
    }

    #[test]
    fn below_shows_the_lanes_running_past() {
        let rows = text(&[("m", &["b", "t"]), ("t", &["b"]), ("b", &[])]);
        assert_eq!(draw(&rows[1].below), "│ │");
    }

    #[test]
    fn a_dashed_edge_stays_dashed_down_its_lane_and_into_the_join() {
        let dashed = |to| Edge { to, dashed: true };
        let solid = |to| Edge { to, dashed: false };
        // m forks a dashed lane to a; b runs solid beside it.
        let rows = layout(&[vec![solid(1), dashed(2)], vec![solid(2)], vec![]]);
        assert!(rows[0].forks[0].dashed);
        assert!(rows[1].passing[0].dashed);
        assert_eq!(rows[1].from_above, Some(false));
        assert!(rows[2].joins[0].dashed);
        assert_eq!(rows[2].from_above, Some(false));
        assert_eq!(rows[2].to_below, None);
    }
}
