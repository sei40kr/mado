//! The log graph as images, for terminals that speak the kitty graphics
//! protocol: one picture per row, drawn from the row's geometry
//! (`ui::graph::Row`), and the Unicode placeholder cells that show it.
//! Each distinct picture is interned under an image id; the binary sends
//! the pixels the first time a frame shows that id. Pure, save for the
//! process-wide intern table.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use super::graph::{Row, Track};

/// Cells per lane.
const LANE_CELLS: usize = 2;

/// Whether placeholders can address every column of a row of `lanes` lanes.
pub fn fits(lanes: usize) -> bool {
    lanes * LANE_CELLS <= DIACRITICS.len()
}

/// A commit's mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Node {
    Dot,
    /// jj's working copy.
    Ring,
    /// jj's immutable revisions.
    Diamond,
    Conflict,
}

pub type Rgb = [u8; 3];

/// A path through the row, in lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Shape {
    /// Top to bottom.
    Pass(usize),
    /// Top to the node.
    Top(usize),
    /// The node to the bottom.
    Bottom(usize),
    /// Down from the top of lane `from`, bending into the node at `to`.
    Join { from: usize, to: usize },
    /// Out of the node at `from`, bending down into lane `to`.
    Fork { from: usize, to: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Stroke {
    shape: Shape,
    rgb: Rgb,
    dashed: bool,
}

/// One row's picture, resolved to colours. Independent of the cell size,
/// and the intern key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Drawing {
    lanes: usize,
    strokes: Vec<Stroke>,
    node: Option<(usize, Node, Rgb)>,
}

impl Drawing {
    /// A commit's row: its lanes and its node.
    pub fn commit(
        lanes: usize,
        row: &Row,
        node: Node,
        node_rgb: Rgb,
        lane_rgb: impl Fn(usize) -> Rgb,
    ) -> Self {
        let stroke = |shape, t: &Track| Stroke {
            shape,
            rgb: lane_rgb(t.color),
            dashed: t.dashed,
        };
        let mut strokes: Vec<Stroke> = row
            .passing
            .iter()
            .map(|t| stroke(Shape::Pass(t.lane), t))
            .collect();
        for t in &row.joins {
            strokes.push(stroke(
                Shape::Join {
                    from: t.lane,
                    to: row.lane,
                },
                t,
            ));
        }
        for t in &row.forks {
            strokes.push(stroke(
                Shape::Fork {
                    from: row.lane,
                    to: t.lane,
                },
                t,
            ));
        }
        let own = |dashed| Track {
            lane: row.lane,
            color: row.color,
            dashed,
        };
        if let Some(dashed) = row.from_above {
            strokes.push(stroke(Shape::Top(row.lane), &own(dashed)));
        }
        if let Some(dashed) = row.to_below {
            strokes.push(stroke(Shape::Bottom(row.lane), &own(dashed)));
        }
        Drawing {
            lanes,
            strokes,
            node: Some((row.lane, node, node_rgb)),
        }
    }

    /// A line under a commit (its details, its description): the lanes
    /// running past.
    pub fn under(lanes: usize, below: &[Track], lane_rgb: impl Fn(usize) -> Rgb) -> Self {
        Drawing {
            lanes,
            strokes: below
                .iter()
                .map(|t| Stroke {
                    shape: Shape::Pass(t.lane),
                    rgb: lane_rgb(t.color),
                    dashed: t.dashed,
                })
                .collect(),
            node: None,
        }
    }

    /// Cells the drawing takes.
    pub fn cols(&self) -> usize {
        self.lanes * LANE_CELLS
    }

    /// The image's width and height in pixels at a cell size of `cell`.
    pub fn size(&self, cell: (u16, u16)) -> (usize, usize) {
        (
            self.cols() * usize::from(cell.0) * SCALE,
            usize::from(cell.1) * SCALE,
        )
    }
}

/// Image pixels to a side of each pixel of the cell size. Terminals report
/// the cell in logical pixels and fit the image into its cells, so a 2x
/// screen shows the image's own pixels and a 1x screen halves it exactly.
const SCALE: usize = 2;

/// Where kitty draws an image: the base of every placeholder cell.
pub const PLACEHOLDER: char = '\u{10EEEE}';

/// Row and column numbers for placeholder cells, copied from kitty's
/// `gen/rowcolumn-diacritics.txt`.
const DIACRITICS: [char; 297] = [
    '\u{0305}',
    '\u{030D}',
    '\u{030E}',
    '\u{0310}',
    '\u{0312}',
    '\u{033D}',
    '\u{033E}',
    '\u{033F}',
    '\u{0346}',
    '\u{034A}',
    '\u{034B}',
    '\u{034C}',
    '\u{0350}',
    '\u{0351}',
    '\u{0352}',
    '\u{0357}',
    '\u{035B}',
    '\u{0363}',
    '\u{0364}',
    '\u{0365}',
    '\u{0366}',
    '\u{0367}',
    '\u{0368}',
    '\u{0369}',
    '\u{036A}',
    '\u{036B}',
    '\u{036C}',
    '\u{036D}',
    '\u{036E}',
    '\u{036F}',
    '\u{0483}',
    '\u{0484}',
    '\u{0485}',
    '\u{0486}',
    '\u{0487}',
    '\u{0592}',
    '\u{0593}',
    '\u{0594}',
    '\u{0595}',
    '\u{0597}',
    '\u{0598}',
    '\u{0599}',
    '\u{059C}',
    '\u{059D}',
    '\u{059E}',
    '\u{059F}',
    '\u{05A0}',
    '\u{05A1}',
    '\u{05A8}',
    '\u{05A9}',
    '\u{05AB}',
    '\u{05AC}',
    '\u{05AF}',
    '\u{05C4}',
    '\u{0610}',
    '\u{0611}',
    '\u{0612}',
    '\u{0613}',
    '\u{0614}',
    '\u{0615}',
    '\u{0616}',
    '\u{0617}',
    '\u{0657}',
    '\u{0658}',
    '\u{0659}',
    '\u{065A}',
    '\u{065B}',
    '\u{065D}',
    '\u{065E}',
    '\u{06D6}',
    '\u{06D7}',
    '\u{06D8}',
    '\u{06D9}',
    '\u{06DA}',
    '\u{06DB}',
    '\u{06DC}',
    '\u{06DF}',
    '\u{06E0}',
    '\u{06E1}',
    '\u{06E2}',
    '\u{06E4}',
    '\u{06E7}',
    '\u{06E8}',
    '\u{06EB}',
    '\u{06EC}',
    '\u{0730}',
    '\u{0732}',
    '\u{0733}',
    '\u{0735}',
    '\u{0736}',
    '\u{073A}',
    '\u{073D}',
    '\u{073F}',
    '\u{0740}',
    '\u{0741}',
    '\u{0743}',
    '\u{0745}',
    '\u{0747}',
    '\u{0749}',
    '\u{074A}',
    '\u{07EB}',
    '\u{07EC}',
    '\u{07ED}',
    '\u{07EE}',
    '\u{07EF}',
    '\u{07F0}',
    '\u{07F1}',
    '\u{07F3}',
    '\u{0816}',
    '\u{0817}',
    '\u{0818}',
    '\u{0819}',
    '\u{081B}',
    '\u{081C}',
    '\u{081D}',
    '\u{081E}',
    '\u{081F}',
    '\u{0820}',
    '\u{0821}',
    '\u{0822}',
    '\u{0823}',
    '\u{0825}',
    '\u{0826}',
    '\u{0827}',
    '\u{0829}',
    '\u{082A}',
    '\u{082B}',
    '\u{082C}',
    '\u{082D}',
    '\u{0951}',
    '\u{0953}',
    '\u{0954}',
    '\u{0F82}',
    '\u{0F83}',
    '\u{0F86}',
    '\u{0F87}',
    '\u{135D}',
    '\u{135E}',
    '\u{135F}',
    '\u{17DD}',
    '\u{193A}',
    '\u{1A17}',
    '\u{1A75}',
    '\u{1A76}',
    '\u{1A77}',
    '\u{1A78}',
    '\u{1A79}',
    '\u{1A7A}',
    '\u{1A7B}',
    '\u{1A7C}',
    '\u{1B6B}',
    '\u{1B6D}',
    '\u{1B6E}',
    '\u{1B6F}',
    '\u{1B70}',
    '\u{1B71}',
    '\u{1B72}',
    '\u{1B73}',
    '\u{1CD0}',
    '\u{1CD1}',
    '\u{1CD2}',
    '\u{1CDA}',
    '\u{1CDB}',
    '\u{1CE0}',
    '\u{1DC0}',
    '\u{1DC1}',
    '\u{1DC3}',
    '\u{1DC4}',
    '\u{1DC5}',
    '\u{1DC6}',
    '\u{1DC7}',
    '\u{1DC8}',
    '\u{1DC9}',
    '\u{1DCB}',
    '\u{1DCC}',
    '\u{1DD1}',
    '\u{1DD2}',
    '\u{1DD3}',
    '\u{1DD4}',
    '\u{1DD5}',
    '\u{1DD6}',
    '\u{1DD7}',
    '\u{1DD8}',
    '\u{1DD9}',
    '\u{1DDA}',
    '\u{1DDB}',
    '\u{1DDC}',
    '\u{1DDD}',
    '\u{1DDE}',
    '\u{1DDF}',
    '\u{1DE0}',
    '\u{1DE1}',
    '\u{1DE2}',
    '\u{1DE3}',
    '\u{1DE4}',
    '\u{1DE5}',
    '\u{1DE6}',
    '\u{1DFE}',
    '\u{20D0}',
    '\u{20D1}',
    '\u{20D4}',
    '\u{20D5}',
    '\u{20D6}',
    '\u{20D7}',
    '\u{20DB}',
    '\u{20DC}',
    '\u{20E1}',
    '\u{20E7}',
    '\u{20E9}',
    '\u{20F0}',
    '\u{2CEF}',
    '\u{2CF0}',
    '\u{2CF1}',
    '\u{2DE0}',
    '\u{2DE1}',
    '\u{2DE2}',
    '\u{2DE3}',
    '\u{2DE4}',
    '\u{2DE5}',
    '\u{2DE6}',
    '\u{2DE7}',
    '\u{2DE8}',
    '\u{2DE9}',
    '\u{2DEA}',
    '\u{2DEB}',
    '\u{2DEC}',
    '\u{2DED}',
    '\u{2DEE}',
    '\u{2DEF}',
    '\u{2DF0}',
    '\u{2DF1}',
    '\u{2DF2}',
    '\u{2DF3}',
    '\u{2DF4}',
    '\u{2DF5}',
    '\u{2DF6}',
    '\u{2DF7}',
    '\u{2DF8}',
    '\u{2DF9}',
    '\u{2DFA}',
    '\u{2DFB}',
    '\u{2DFC}',
    '\u{2DFD}',
    '\u{2DFE}',
    '\u{2DFF}',
    '\u{A66F}',
    '\u{A67C}',
    '\u{A67D}',
    '\u{A6F0}',
    '\u{A6F1}',
    '\u{A8E0}',
    '\u{A8E1}',
    '\u{A8E2}',
    '\u{A8E3}',
    '\u{A8E4}',
    '\u{A8E5}',
    '\u{A8E6}',
    '\u{A8E7}',
    '\u{A8E8}',
    '\u{A8E9}',
    '\u{A8EA}',
    '\u{A8EB}',
    '\u{A8EC}',
    '\u{A8ED}',
    '\u{A8EE}',
    '\u{A8EF}',
    '\u{A8F0}',
    '\u{A8F1}',
    '\u{AAB0}',
    '\u{AAB2}',
    '\u{AAB3}',
    '\u{AAB7}',
    '\u{AAB8}',
    '\u{AABE}',
    '\u{AABF}',
    '\u{AAC1}',
    '\u{FE20}',
    '\u{FE21}',
    '\u{FE22}',
    '\u{FE23}',
    '\u{FE24}',
    '\u{FE25}',
    '\u{FE26}',
    '\u{10A0F}',
    '\u{10A38}',
    '\u{1D185}',
    '\u{1D186}',
    '\u{1D187}',
    '\u{1D188}',
    '\u{1D189}',
    '\u{1D1AA}',
    '\u{1D1AB}',
    '\u{1D1AC}',
    '\u{1D1AD}',
    '\u{1D242}',
    '\u{1D243}',
    '\u{1D244}',
];

#[derive(Default)]
struct Interned {
    ids: HashMap<Drawing, u32>,
    drawings: Vec<Drawing>,
}

/// Every drawing a builder has asked for, by image id (its index + 1).
/// Process-wide, so builders stay plain functions of their inputs.
static INTERNED: LazyLock<Mutex<Interned>> = LazyLock::new(Mutex::default);

/// The marker after a row's picture: a blank column that keeps it off the
/// graph, then `glyph` in the commit's `color`. One span, so the cursor bar
/// skips it with the picture.
pub fn marker(glyph: char, color: Color) -> Span<'static> {
    Span::styled(format!(" {glyph}"), Style::new().fg(color))
}

/// The placeholder cells for `d`, as one span: the terminal draws the
/// image wherever they are. The id rides in the foreground colour, which
/// is an encoding, not a colour a theme could own.
pub fn cells(d: Drawing) -> Span<'static> {
    let cols = d.cols();
    let id = {
        let mut table = INTERNED.lock().expect("the intern table");
        let next = table.drawings.len() as u32 + 1;
        match table.ids.get(&d) {
            Some(&id) => id,
            None => {
                table.ids.insert(d.clone(), next);
                table.drawings.push(d);
                next
            }
        }
    };
    let mut text = String::new();
    for col in DIACRITICS.iter().take(cols) {
        text.extend([PLACEHOLDER, DIACRITICS[0], *col]);
    }
    let [_, r, g, b] = id.to_be_bytes();
    Span::styled(text, Style::new().fg(Color::Rgb(r, g, b)))
}

/// The drawing interned under image `id`.
pub fn drawing(id: u32) -> Option<Drawing> {
    let table = INTERNED.lock().expect("the intern table");
    table.drawings.get((id as usize).checked_sub(1)?).cloned()
}

/// `buf` as `TestBackend` prints it, each placeholder cell shown as `▒`.
#[cfg(test)]
pub(crate) fn screen(buf: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in buf.area.top()..buf.area.bottom() {
        out.push('"');
        for x in buf.area.left()..buf.area.right() {
            let symbol = buf[(x, y)].symbol();
            out.push_str(if symbol.starts_with(PLACEHOLDER) {
                "▒"
            } else {
                symbol
            });
        }
        out.push_str("\"\n");
    }
    out
}

/// RGBA pixels of `d` at a cell size of `cell` (width, height) pixels,
/// `d.size(cell)` of them. Lines run whole pixels wide; nodes and bends are
/// anti-aliased by signed distance.
pub fn rasterize(d: &Drawing, cell: (u16, u16)) -> Vec<u8> {
    let (width, height) = d.size(cell);
    let mut canvas = Canvas::new(width, height);
    let (cw, ch) = (f32::from(cell.0), f32::from(cell.1));
    // The design's sizes are in pixels of a 7.8-pixel-wide cell.
    let unit = cw / 7.8;
    let stroke = (1.6 * unit).round().max(1.0);
    let line = stroke / 2.0;
    // On a pixel's edge for an even stroke, its centre for an odd one, so
    // straight lines cover whole pixels.
    let snap = |at: f32| {
        if stroke % 2.0 == 0.0 {
            at.round()
        } else {
            at.floor() + 0.5
        }
    };
    let lane_w = cw * LANE_CELLS as f32;
    let x = |lane: usize| snap((lane as f32 + 0.5) * lane_w);
    let mid = snap(ch / 2.0);
    // Dashes of 2 in 5.5, a whole even number of them per row, so a dashed
    // lane runs on unbroken into the next row.
    let period = ch / ((ch / (5.5 * unit) / 2.0).round().max(1.0) * 2.0);
    let dash = Dash {
        period,
        on: period * 2.0 / 5.5,
    };
    for s in &d.strokes {
        let points = match s.shape {
            Shape::Pass(l) => vec![(x(l), 0.0), (x(l), ch)],
            Shape::Top(l) => vec![(x(l), 0.0), (x(l), mid)],
            Shape::Bottom(l) => vec![(x(l), mid), (x(l), ch)],
            Shape::Join { from, to } => elbow((x(from), 0.0), (x(to), mid), 6.0 * unit),
            Shape::Fork { from, to } => elbow((x(to), ch), (x(from), mid), 6.0 * unit),
        };
        canvas.paint(s.rgb, |p| {
            let (dist, dir) = to_polyline(&points, p);
            let along = if s.dashed { dash.coverage(p, dir) } else { 1.0 };
            coverage(dist - line) * along
        });
    }
    if let Some((lane, node, rgb)) = d.node {
        let c = (x(lane), mid);
        let r = |p: (f32, f32)| (p.0 - c.0).hypot(p.1 - c.1);
        let size = |design: f32| design * unit;
        let ring = size(5.6);
        match node {
            Node::Dot => canvas.paint(rgb, |p| coverage(r(p) - size(3.6))),
            Node::Conflict => canvas.paint(rgb, |p| coverage(r(p) - size(4.0))),
            Node::Ring => {
                canvas.clear(|p| coverage(r(p) - ring));
                canvas.paint(rgb, |p| coverage((r(p) - ring).abs() - line));
                canvas.paint(rgb, |p| coverage(r(p) - ring * 2.6 / 5.6));
            }
            Node::Diamond => canvas.paint(rgb, |p| {
                let l1 = (p.0 - c.0).abs() + (p.1 - c.1).abs();
                coverage((l1 - size(4.2)) / std::f32::consts::SQRT_2)
            }),
        }
    }
    canvas.into_rgba()
}

/// How much of an image pixel a shape covers, from the signed distance of
/// the pixel's centre to its edge in pixels of the cell (negative inside).
fn coverage(distance: f32) -> f32 {
    (0.5 - distance * SCALE as f32).clamp(0.0, 1.0)
}

/// A path from the end of a vertical run at `v` to the end of a horizontal
/// one at `h`, turning where they meet on a quarter circle of `radius`.
fn elbow(v: (f32, f32), h: (f32, f32), radius: f32) -> Vec<(f32, f32)> {
    let (sx, sy) = ((h.0 - v.0).signum(), (h.1 - v.1).signum());
    let r = radius.min((h.0 - v.0).abs()).min((h.1 - v.1).abs());
    let centre = (v.0 + sx * r, h.1 - sy * r);
    let mut points = vec![v];
    points.extend((0..=8).map(|i| {
        let a = std::f32::consts::FRAC_PI_2 * i as f32 / 8.0;
        (centre.0 - sx * r * a.cos(), centre.1 + sy * r * a.sin())
    }));
    points.push(h);
    points
}

/// The distance from `p` to a polyline, and whether the nearest piece runs
/// more down than across.
fn to_polyline(points: &[(f32, f32)], p: (f32, f32)) -> (f32, bool) {
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len2 = dx * dx + dy * dy;
            let t = if len2 == 0.0 {
                0.0
            } else {
                (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
            };
            let d = (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy);
            (d, dy.abs() >= dx.abs())
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((f32::INFINITY, true))
}

/// A dash pattern laid along the axis a piece runs on, so it lines up
/// across rows.
struct Dash {
    period: f32,
    on: f32,
}

impl Dash {
    fn coverage(&self, p: (f32, f32), vertical: bool) -> f32 {
        let at = (if vertical { p.1 } else { p.0 }).rem_euclid(self.period);
        let outside = if at < self.on {
            -(at.min(self.on - at))
        } else {
            (at - self.on).min(self.period - at)
        };
        coverage(outside)
    }
}

/// Premultiplied RGBA, one pixel per entry.
struct Canvas {
    width: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Canvas {
            width,
            pixels: vec![[0.0; 4]; width * height],
        }
    }

    /// Image pixel `i`'s centre, in pixels of the cell.
    fn centre(&self, i: usize) -> (f32, f32) {
        let s = SCALE as f32;
        (
            ((i % self.width) as f32 + 0.5) / s,
            ((i / self.width) as f32 + 0.5) / s,
        )
    }

    /// Lay `rgb` over the canvas where `cover` says.
    fn paint(&mut self, rgb: Rgb, cover: impl Fn((f32, f32)) -> f32) {
        let src = rgb.map(|c| f32::from(c) / 255.0);
        for i in 0..self.pixels.len() {
            let a = cover(self.centre(i));
            if a > 0.0 {
                let px = &mut self.pixels[i];
                for (c, s) in px.iter_mut().zip(src) {
                    *c = s * a + *c * (1.0 - a);
                }
                px[3] = a + px[3] * (1.0 - a);
            }
        }
    }

    /// Erase what is drawn where `cover` says.
    fn clear(&mut self, cover: impl Fn((f32, f32)) -> f32) {
        for i in 0..self.pixels.len() {
            let keep = 1.0 - cover(self.centre(i));
            self.pixels[i] = self.pixels[i].map(|c| c * keep);
        }
    }

    fn into_rgba(self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|&[r, g, b, a]| {
                let straight = |c: f32| if a > 0.0 { c / a } else { 0.0 };
                [straight(r), straight(g), straight(b), a].map(|c| (c * 255.0).round() as u8)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::graph::{Edge, layout};

    const RED: Rgb = [255, 0, 0];
    const GREEN: Rgb = [0, 255, 0];
    const BLUE: Rgb = [0, 0, 255];

    /// Lane colours 0, 1, 2… as blue, red, green.
    fn lane(i: usize) -> Rgb {
        [BLUE, RED, GREEN][i % 3]
    }

    /// Pixels as letters for their strongest channel: upper case where a
    /// shape covers the whole pixel, lower case where it covers part of it.
    fn ascii(drawings: &[Drawing], cell: (u16, u16)) -> String {
        let mut out = String::new();
        for d in drawings {
            let width = d.size(cell).0;
            for row in rasterize(d, cell).chunks(width * 4) {
                for px in row.chunks(4) {
                    let letter = match px[..3].iter().enumerate().max_by_key(|(_, c)| **c) {
                        Some((0, _)) => 'r',
                        Some((1, _)) => 'g',
                        _ => 'b',
                    };
                    out.push(match px[3] {
                        0 => ' ',
                        255 => letter.to_ascii_uppercase(),
                        _ => letter,
                    });
                }
                out.push('\n');
            }
        }
        out
    }

    fn solid(to: usize) -> Edge {
        Edge { to, dashed: false }
    }

    /// A merge, its side branch and the join: every row of the log, with
    /// the details line under the merge.
    fn merge_log() -> Vec<Drawing> {
        let rows = layout(&[vec![solid(2), solid(1)], vec![solid(2)], vec![]]);
        let mut out = Vec::new();
        for row in &rows {
            out.push(Drawing::commit(2, row, Node::Dot, lane(row.color), lane));
        }
        out.insert(1, Drawing::under(2, &rows[0].below(), lane));
        out
    }

    /// A small cell, whose lines are one pixel wide (two in the image).
    const CELL: (u16, u16) = (4, 8);
    /// The smallest cell whose lines are two pixels wide.
    const EVEN_CELL: (u16, u16) = (8, 16);

    #[test]
    fn rounded_corners() {
        insta::assert_snapshot!(ascii(&merge_log(), CELL));
    }

    #[test]
    fn jj_node_shapes() {
        let rows = layout(&[vec![solid(1)], vec![solid(2)], vec![solid(3)], vec![]]);
        let shapes = [
            (Node::Ring, GREEN),
            (Node::Conflict, RED),
            (Node::Diamond, BLUE),
            (Node::Dot, BLUE),
        ];
        let drawings: Vec<Drawing> = rows
            .iter()
            .zip(shapes)
            .map(|(row, (node, rgb))| Drawing::commit(1, row, node, rgb, lane))
            .collect();
        insta::assert_snapshot!(ascii(&drawings, EVEN_CELL));
    }

    #[test]
    fn a_dashed_lane() {
        let dashed = Edge {
            to: 2,
            dashed: true,
        };
        let rows = layout(&[vec![solid(1), dashed], vec![solid(2)], vec![]]);
        let drawings: Vec<Drawing> = rows
            .iter()
            .map(|row| Drawing::commit(2, row, Node::Dot, lane(row.color), lane))
            .collect();
        insta::assert_snapshot!(ascii(&drawings, CELL));
    }

    #[test]
    fn a_drawing_is_interned_once_and_named_by_its_cells() {
        let d = Drawing::under(1, &[], lane);
        let span = cells(d.clone());
        let again = cells(d.clone());
        assert_eq!(span, again);
        let Some(Color::Rgb(r, g, b)) = span.style.fg else {
            panic!("the id rides in the foreground: {span:?}");
        };
        let id = u32::from_be_bytes([0, r, g, b]);
        assert_eq!(drawing(id), Some(d));
        // Two cells for the lane, each the placeholder with row 0 and its
        // column.
        let chars: Vec<char> = span.content.chars().collect();
        assert_eq!(
            chars,
            [
                PLACEHOLDER,
                DIACRITICS[0],
                DIACRITICS[0],
                PLACEHOLDER,
                DIACRITICS[0],
                DIACRITICS[1],
            ]
        );
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(span.content.as_ref()),
            2
        );
    }

    #[test]
    fn a_lane_covers_whole_pixel_columns_as_wide_as_the_stroke() {
        // round(1.6 / 7.8 of the cell width), at least 1, in the cell's
        // pixels: two image pixels each.
        for (cw, stroke) in [(7, 1), (8, 2), (9, 2), (10, 2)] {
            let pass = Track {
                lane: 1,
                color: 0,
                dashed: false,
            };
            let d = Drawing::under(3, &[pass], lane);
            let cell = (cw, 2 * cw);
            let alpha: Vec<u8> = rasterize(&d, cell).chunks(4).map(|px| px[3]).collect();
            let (w, _) = d.size(cell);
            let first = &alpha[..w];
            assert!(
                first.iter().all(|&a| a == 0 || a == 255),
                "cell {cw}: {first:?}"
            );
            assert_eq!(
                first.iter().filter(|&&a| a == 255).count(),
                2 * stroke,
                "cell {cw}: {first:?}"
            );
            assert!(alpha.chunks(w).all(|row| row == first));
        }
    }

    #[test]
    fn a_row_wider_than_the_diacritics_table_does_not_fit() {
        assert!(fits(148));
        assert!(!fits(149));
    }
}
