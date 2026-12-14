//! The kitty graphics protocol, for the log graph's images: whether the
//! terminal draws images from Unicode placeholders, and the escapes that
//! send each image the first time a frame shows it.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use mado::ui::graph_image::{self, PLACEHOLDER};
use ratatui::buffer::Buffer;
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, window_size};
use ratatui::style::Color;

use super::base64_encode;

/// A one-pixel image query (kitty answers `_Gi=31;OK`), then DA1, which
/// every terminal answers, so a terminal that ignores the query still
/// ends the wait.
const QUERY: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c";

/// The cell size in pixels when the terminal speaks the kitty graphics
/// protocol, else `None`. Run before the input thread reads the terminal:
/// the answer arrives as input.
pub fn detect() -> Option<(u16, u16)> {
    let cell = cell_size()?;
    enable_raw_mode().ok()?;
    let reply = query();
    let _ = disable_raw_mode();
    supported(&reply?).then_some(cell)
}

/// The terminal's cell size in pixels; `None` when it reports no pixels.
pub fn cell_size() -> Option<(u16, u16)> {
    let size = window_size().ok()?;
    let cell = (
        size.width.checked_div(size.columns)?,
        size.height.checked_div(size.rows)?,
    );
    (cell.0 > 0 && cell.1 > 0).then_some(cell)
}

/// Send `QUERY` and read until the DA1 reply or a second passes.
fn query() -> Option<Vec<u8>> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    tty.write_all(QUERY).ok()?;
    tty.flush().ok()?;
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut reply = Vec::new();
    let mut buf = [0u8; 256];
    while !answered(&reply) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || !readable(&tty, left) {
            break;
        }
        match tty.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => reply.extend_from_slice(&buf[..n]),
        }
    }
    Some(reply)
}

/// Whether `tty` has input within `timeout`.
fn readable(tty: &impl AsRawFd, timeout: Duration) -> bool {
    let mut fd = libc::pollfd {
        fd: tty.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: one valid pollfd, and the count says one.
    unsafe { libc::poll(&mut fd, 1, ms) > 0 }
}

/// Whether `reply` holds DA1's answer, `ESC [ ? <params> c`.
fn answered(reply: &[u8]) -> bool {
    reply.windows(3).enumerate().any(|(i, w)| {
        w == b"\x1b[?"
            && reply[i + 3..]
                .iter()
                .find(|b| !b.is_ascii_digit() && **b != b';')
                == Some(&b'c')
    })
}

fn supported(reply: &[u8]) -> bool {
    let ok = b"\x1b_Gi=31;OK";
    reply.windows(ok.len()).any(|w| w == ok)
}

/// Sends the terminal each image a frame shows, once.
pub struct Transmitter {
    cell: (u16, u16),
    sent: HashSet<u32>,
}

impl Transmitter {
    pub fn new(cell: (u16, u16)) -> Self {
        Transmitter {
            cell,
            sent: HashSet::new(),
        }
    }

    /// The escapes that send the images `buf` shows the terminal does not
    /// have yet, each with its placement for the placeholder cells.
    pub fn frame(&mut self, buf: &Buffer) -> Vec<u8> {
        let mut out = Vec::new();
        for cell in &buf.content {
            if !cell.symbol().starts_with(PLACEHOLDER) {
                continue;
            }
            let Color::Rgb(r, g, b) = cell.fg else {
                continue;
            };
            let id = u32::from_be_bytes([0, r, g, b]);
            if self.sent.contains(&id) {
                continue;
            }
            if let Some(d) = graph_image::drawing(id) {
                let pixels = graph_image::rasterize(&d, self.cell);
                out.extend(transmit(id, &pixels, d.size(self.cell), d.cols()));
                self.sent.insert(id);
            }
        }
        out
    }

    /// Take the cell size `cell`. When it changed, the escapes that delete
    /// every image sent: frames send them again, drawn at the new size.
    pub fn resize(&mut self, cell: (u16, u16)) -> Vec<u8> {
        if cell == self.cell {
            return Vec::new();
        }
        self.cell = cell;
        self.clear()
    }

    /// The escapes that delete every image sent, with their data.
    pub fn clear(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        for id in self.sent.drain() {
            out.extend(format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\").bytes());
        }
        out
    }
}

/// Transmit RGBA `pixels` of `size` as image `id`, in chunks of at most
/// 4096 base64 bytes, then place it virtually over `cols` cells of one
/// row for its placeholders. The terminal fits the image into them.
fn transmit(id: u32, pixels: &[u8], size: (usize, usize), cols: usize) -> Vec<u8> {
    let data = base64_encode(pixels);
    let chunks: Vec<&[u8]> = data.as_bytes().chunks(4096).collect();
    let mut out = Vec::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        let keys = if i == 0 {
            format!("a=t,f=32,s={},v={},i={id},q=2,m={more}", size.0, size.1)
        } else {
            format!("q=2,m={more}")
        };
        out.extend(format!("\x1b_G{keys};").bytes());
        out.extend_from_slice(chunk);
        out.extend(b"\x1b\\");
    }
    out.extend(format!("\x1b_Ga=p,U=1,i={id},c={cols},r=1,q=2\x1b\\").bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mado::ui::graph_image::Drawing;
    use ratatui::layout::Rect;
    use ratatui::text::Line;
    use ratatui::widgets::{Paragraph, Widget};

    #[test]
    fn da1_ends_the_reply_and_ok_means_supported() {
        let kitty = b"\x1b_Gi=31;OK\x1b\\\x1b[?62;22c";
        assert!(answered(kitty) && supported(kitty));
        let tmux = b"\x1b[?1;2c";
        assert!(answered(tmux) && !supported(tmux));
        assert!(!answered(b"\x1b_Gi=31;OK\x1b\\\x1b[?62;2"));
        assert!(!supported(b"\x1b_Gi=31;ENOENT:no\x1b\\\x1b[?62c"));
    }

    fn escapes(bytes: &[u8]) -> Vec<String> {
        String::from_utf8(bytes.to_vec())
            .unwrap()
            .split("\x1b\\")
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches("\x1b_G").to_string())
            .collect()
    }

    #[test]
    fn an_image_goes_in_chunks_of_4096_then_its_placement() {
        // 3100 pixels: 12400 bytes, 16536 in base64, so five chunks.
        let out = escapes(&transmit(7, &[255; 12400], (100, 31), 13));
        let keys: Vec<&str> = out.iter().map(|e| e.split(';').next().unwrap()).collect();
        assert_eq!(
            keys,
            [
                "a=t,f=32,s=100,v=31,i=7,q=2,m=1",
                "q=2,m=1",
                "q=2,m=1",
                "q=2,m=1",
                "q=2,m=0",
                "a=p,U=1,i=7,c=13,r=1,q=2",
            ]
        );
        let data: String = out[..5]
            .iter()
            .map(|e| e.split_once(';').unwrap().1)
            .collect();
        assert_eq!(data, base64_encode(&[255; 12400]));
        assert!(
            out[..4]
                .iter()
                .all(|e| e.split_once(';').unwrap().1.len() == 4096)
        );
    }

    /// A frame showing `d`'s placeholder cells.
    fn frame(d: Drawing) -> Buffer {
        let area = Rect::new(0, 0, 20, 2);
        let mut buf = Buffer::empty(area);
        Paragraph::new(vec![Line::from(graph_image::cells(d)), Line::from("text")])
            .render(area, &mut buf);
        buf
    }

    #[test]
    fn a_frame_sends_each_image_it_shows_once_until_the_cell_size_changes() {
        let d = Drawing::under(2, &[], |_| [0, 0, 0]);
        let buf = frame(d.clone());
        let mut tx = Transmitter::new((4, 8));

        let first = escapes(&tx.frame(&buf));
        // Four cells of 4 by 8 pixels, drawn at twice that.
        assert!(first[0].starts_with("a=t,f=32,s=32,v=16,i="), "{first:?}");
        assert!(first.last().unwrap().ends_with(",c=4,r=1,q=2"), "{first:?}");
        assert_eq!(tx.frame(&buf), b"");
        assert_eq!(tx.resize((4, 8)), b"");

        let deleted = escapes(&tx.resize((8, 16)));
        assert_eq!(deleted.len(), 1);
        assert!(deleted[0].starts_with("a=d,d=I,i="), "{deleted:?}");
        let again = escapes(&tx.frame(&buf));
        assert!(again[0].starts_with("a=t,f=32,s=64,v=32,i="), "{again:?}");
        assert_eq!(escapes(&tx.clear()).len(), 1);
    }
}
