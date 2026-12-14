//! A pane = the view half of one buffer: a section tree plus cursor,
//! viewport and fold state. Navigation, scrolling and refresh-survival are
//! shared by all buffer kinds of every backend; what a buffer shows and how
//! it reloads lives in the backend's buffer, which owns a `Pane`.

use crate::ui::command::{FoldCmd, NavCmd};
use crate::ui::section::{FlatLine, Section, SectionId, flatten};

#[derive(Debug, Clone)]
pub struct Pane<V> {
    pub root: Section<V>,
    pub flat: Vec<FlatLine>,
    /// Cursor as an index into `flat`.
    pub cursor: usize,
    /// First visible flat line.
    pub top: usize,
    /// Memoized `find_matches` result for the query; dropped whenever `flat`
    /// is rebuilt.
    search_cache: Option<(String, Vec<usize>)>,
}

/// Where the cursor was, expressed in section identities so it can be
/// restored after the tree is rebuilt.
#[derive(Debug, Clone, Default)]
struct CursorMemo {
    /// Section id chain from the cursor's section up to (not including) root.
    id_chain: Vec<SectionId>,
    was_heading: bool,
    body_idx: Option<usize>,
    flat_idx: usize,
}

impl<V> Pane<V> {
    pub fn new(root: Section<V>) -> Self {
        let flat = flatten(&root);
        Self {
            root,
            flat,
            cursor: 0,
            top: 0,
            search_cache: None,
        }
    }

    pub fn line_count(&self) -> usize {
        self.flat.len()
    }

    pub fn current(&self) -> Option<&FlatLine> {
        self.flat.get(self.cursor)
    }

    /// The section under the cursor (root when on header lines).
    pub fn section_at_cursor(&self) -> Option<&Section<V>> {
        self.root.at_path(&self.current()?.path)
    }

    /// The value of the section under the cursor (the root's when empty).
    pub fn value_at_cursor(&self) -> V
    where
        V: Clone + Default,
    {
        self.section_at_cursor()
            .map(|s| s.value.clone())
            .unwrap_or_default()
    }

    /// The status bar's breadcrumbs: the crumb of each section enclosing
    /// point, outermost first.
    pub fn crumbs(&self) -> Vec<String> {
        let Some(cur) = self.current() else {
            return Vec::new();
        };
        let mut node = &self.root;
        let mut out = Vec::new();
        for &i in &cur.path {
            let Some(child) = node.children.get(i) else {
                break;
            };
            node = child;
            out.extend(node.crumb.clone());
        }
        out
    }

    /// Put the cursor on the first section heading whose value satisfies
    /// `pred`; false (cursor unmoved) when none does.
    pub fn seek(&mut self, pred: impl Fn(&V) -> bool) -> bool {
        let found = self.flat.iter().position(|f| {
            f.is_heading && self.root.at_path(&f.path).is_some_and(|s| pred(&s.value))
        });
        if let Some(i) = found {
            self.cursor = i;
        }
        found.is_some()
    }

    // ---- navigation ------------------------------------------------------

    /// Route a grouped navigation command. `height` sizes the page motions.
    pub fn navigate(&mut self, nav: NavCmd, height: usize) {
        let half = (height / 2) as isize;
        match nav {
            NavCmd::MoveDown => self.move_cursor(1),
            NavCmd::MoveUp => self.move_cursor(-1),
            NavCmd::HalfPageDown => self.move_cursor(half),
            NavCmd::HalfPageUp => self.move_cursor(-half),
            NavCmd::PageDown => self.move_cursor(height as isize),
            NavCmd::PageUp => self.move_cursor(-(height as isize)),
            NavCmd::GotoTop => self.goto_top(),
            NavCmd::GotoBottom => self.goto_bottom(),
            NavCmd::NextSection => self.next_section(),
            NavCmd::PrevSection => self.prev_section(),
            NavCmd::ParentSection => self.parent_section(),
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        let max = self.flat.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(max);
    }

    pub fn goto_top(&mut self) {
        self.cursor = 0;
    }

    pub fn goto_bottom(&mut self) {
        self.cursor = self.flat.len().saturating_sub(1);
    }

    /// Whether the flat line at `i` is a foldable section heading — leaf rows
    /// (log revisions, operations) are headings too, but section jumps skip
    /// them and stop only on collapsible sections.
    fn is_foldable_heading(&self, i: usize) -> bool {
        let f = &self.flat[i];
        f.is_heading && self.root.at_path(&f.path).is_some_and(|s| s.is_foldable())
    }

    /// Jump to the next visible foldable section heading.
    pub fn next_section(&mut self) {
        if let Some(i) = (self.cursor + 1..self.flat.len()).find(|&i| self.is_foldable_heading(i)) {
            self.cursor = i;
        }
    }

    pub fn prev_section(&mut self) {
        if let Some(i) = (0..self.cursor)
            .rev()
            .find(|&i| self.is_foldable_heading(i))
        {
            self.cursor = i;
        }
    }

    /// Jump to the heading of the parent section (or own heading when inside
    /// a section's body).
    pub fn parent_section(&mut self) {
        let Some(cur) = self.current() else { return };
        let target: Vec<usize> = if cur.is_heading {
            if cur.path.is_empty() {
                return;
            }
            cur.path[..cur.path.len() - 1].to_vec()
        } else {
            cur.path.clone()
        };
        if target.is_empty() {
            self.cursor = 0;
            return;
        }
        if let Some(i) = self
            .flat
            .iter()
            .position(|f| f.is_heading && f.path == target)
        {
            self.cursor = i;
        }
    }

    // ---- folding ---------------------------------------------------------

    /// Route a grouped fold command (vim's `z` family).
    pub fn fold(&mut self, cmd: FoldCmd) {
        match cmd {
            FoldCmd::Toggle => self.toggle_at_cursor(),
            FoldCmd::ToggleRec => self.toggle_rec_at_cursor(),
            FoldCmd::Open => self.set_fold_at_cursor(false, false),
            FoldCmd::OpenRec => self.set_fold_at_cursor(false, true),
            FoldCmd::Close => self.close_at_cursor(),
            FoldCmd::CloseRec => self.set_fold_at_cursor(true, true),
            FoldCmd::OpenAll => self.fold_all(false),
            FoldCmd::CloseAll => self.fold_all(true),
            FoldCmd::OpenLevel => self.open_one_level(),
            FoldCmd::CloseLevel => self.close_one_level(),
        }
    }

    pub fn toggle_at_cursor(&mut self) {
        let Some(cur) = self.current() else { return };
        let path = cur.path.clone();
        let Some(sec) = self.root.at_path_mut(&path) else {
            return;
        };
        if !sec.is_foldable() {
            return;
        }
        sec.collapsed = !sec.collapsed;
        let id = sec.id;
        self.reflatten(Some(id));
    }

    /// `zA`: toggle the section at point, applying the new state to all of
    /// its descendants as well.
    fn toggle_rec_at_cursor(&mut self) {
        let Some(cur) = self.current() else { return };
        let path = cur.path.clone();
        let Some(sec) = self.root.at_path_mut(&path) else {
            return;
        };
        if !sec.is_foldable() {
            return;
        }
        let collapsed = !sec.collapsed;
        set_collapsed_rec(sec, collapsed);
        let id = sec.id;
        self.reflatten(Some(id));
    }

    /// `zo`/`zO`/`zC`: set the collapse state of the section at point
    /// (recursively for the capital variants). Closing parks the cursor on
    /// the section's heading.
    fn set_fold_at_cursor(&mut self, collapsed: bool, recursive: bool) {
        let Some(cur) = self.current() else { return };
        let path = cur.path.clone();
        let Some(sec) = self.root.at_path_mut(&path) else {
            return;
        };
        if !sec.is_foldable() {
            return;
        }
        if recursive {
            set_collapsed_rec(sec, collapsed);
        } else {
            sec.collapsed = collapsed;
        }
        let focus = collapsed.then_some(sec.id);
        self.reflatten(focus);
    }

    /// `zc`: close the nearest enclosing open section — the one at point,
    /// or its parent when point is already on a closed heading (vim's
    /// repeated-`zc` behavior).
    fn close_at_cursor(&mut self) {
        let Some(cur) = self.current() else { return };
        let mut path = cur.path.clone();
        while !path.is_empty() {
            let Some(sec) = self.root.at_path_mut(&path) else {
                return;
            };
            if sec.is_foldable() && !sec.collapsed {
                sec.collapsed = true;
                let id = sec.id;
                self.reflatten(Some(id));
                return;
            }
            path.pop();
        }
    }

    /// `zR`/`zM`: open or close every foldable section in the buffer.
    fn fold_all(&mut self, collapsed: bool) {
        for child in &mut self.root.children {
            set_collapsed_rec(child, collapsed);
        }
        self.reflatten(None);
    }

    /// `zr`: open every closed section at the shallowest depth that still
    /// has one visible.
    fn open_one_level(&mut self) {
        let Some(depth) = min_closed_depth(&self.root, 0) else {
            return;
        };
        set_collapsed_at_depth(&mut self.root, 0, depth, false);
        self.reflatten(None);
    }

    /// `zm`: close every section at the deepest depth that still has an
    /// open one visible.
    fn close_one_level(&mut self) {
        let depth = max_open_depth(&self.root, 0);
        if depth == 0 {
            return;
        }
        set_collapsed_at_depth(&mut self.root, 0, depth, true);
        self.reflatten(None);
    }

    /// Rebuild `flat` after collapse flags changed. With `focus`, park the
    /// cursor on that section's heading; otherwise restore it by identity
    /// (falling back to the nearest visible ancestor's heading).
    fn reflatten(&mut self, focus: Option<SectionId>) {
        let memo = self.memoize_cursor();
        self.flat = flatten(&self.root);
        self.search_cache = None;
        if let Some(id) = focus
            && let Some(i) = self
                .flat
                .iter()
                .position(|f| f.is_heading && f.section_id == id)
        {
            self.cursor = i;
            return;
        }
        self.restore_cursor(memo);
    }

    // ---- search ----------------------------------------------------------

    /// Flat indices of lines containing `query`. Smart-case: an all-lowercase
    /// query matches case-insensitively, any uppercase makes it sensitive.
    pub fn find_matches(&self, query: &str) -> Vec<usize> {
        if query.is_empty() {
            return Vec::new();
        }
        let sensitive = query.chars().any(char::is_uppercase);
        let needle = if sensitive {
            query.to_string()
        } else {
            query.to_lowercase()
        };
        self.flat
            .iter()
            .enumerate()
            .filter(|(_, fl)| {
                let text = fl.line.to_string();
                if sensitive {
                    text.contains(&needle)
                } else {
                    text.to_lowercase().contains(&needle)
                }
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// `find_matches`, memoized on the query. The status bar asks for the
    /// match count on every redraw and incremental search re-runs on every
    /// keystroke; neither may rescan a large buffer when nothing changed.
    pub fn matches_cached(&mut self, query: &str) -> &[usize] {
        let stale = self.search_cache.as_ref().is_none_or(|(q, _)| q != query);
        if stale {
            self.search_cache = Some((query.to_string(), self.find_matches(query)));
        }
        &self.search_cache.as_ref().unwrap().1
    }

    // ---- viewport --------------------------------------------------------

    /// Clamp the viewport so the line at point stays whole on screen with
    /// `scrolloff` rows around it. `rows` gives the screen rows a line
    /// takes (a wrapped diff line takes several); `height` counts rows.
    pub fn follow(&mut self, height: usize, scrolloff: usize, rows: impl Fn(&FlatLine) -> usize) {
        if height == 0 {
            return;
        }
        if self.flat.is_empty() {
            self.top = 0;
            return;
        }
        let rows = |i: usize| self.flat.get(i).map_or(1, &rows);
        let margin = scrolloff.min(height.saturating_sub(1) / 2);
        // The first top that still shows the cursor's line and `below`
        // rows after it; the cursor itself when even that is too tall.
        let lowest = |below: usize| {
            let (mut top, mut used) = (self.cursor, rows(self.cursor) + below);
            while top > 0 && used + rows(top - 1) <= height {
                top -= 1;
                used += rows(top);
            }
            top
        };
        let (low, whole) = (lowest(margin), lowest(0));
        // The last top that keeps `margin` rows above the cursor.
        let (mut high, mut above) = (self.cursor, 0);
        while high > 0 && above < margin {
            high -= 1;
            above += rows(high);
        }
        // The first top that leaves no blank rows under the last line.
        let (mut end, mut used) = (self.flat.len(), 0);
        while end > 0 && used + rows(end - 1) <= height {
            end -= 1;
            used += rows(end);
        }
        self.top = self.top.clamp(low.min(high), high).min(end).max(whole);
    }

    // ---- refresh ---------------------------------------------------------

    /// Replace the tree, preserving fold state and cursor position by
    /// section identity (falling back to ancestors, then the raw line index).
    pub fn replace_tree(&mut self, mut root: Section<V>) {
        let memo = self.memoize_cursor();
        root.inherit_collapse(&self.root);
        self.root = root;
        self.flat = flatten(&self.root);
        self.search_cache = None;
        self.restore_cursor(memo);
    }

    fn memoize_cursor(&self) -> CursorMemo {
        let Some(cur) = self.current() else {
            return CursorMemo::default();
        };
        // Build the id chain from the cursor's section up through ancestors.
        let mut id_chain = Vec::new();
        let mut path = cur.path.clone();
        loop {
            if let Some(sec) = self.root.at_path(&path) {
                id_chain.push(sec.id);
            }
            if path.is_empty() {
                break;
            }
            path.pop();
        }
        CursorMemo {
            id_chain,
            was_heading: cur.is_heading,
            body_idx: cur.body_idx,
            flat_idx: self.cursor,
        }
    }

    fn restore_cursor(&mut self, memo: CursorMemo) {
        for (n, id) in memo.id_chain.iter().enumerate() {
            let exact = n == 0;
            // Prefer the same body line for an exact match, else the heading.
            if exact
                && !memo.was_heading
                && let Some(i) = self.flat.iter().position(|f| {
                    f.section_id == *id && f.body_idx == memo.body_idx && !f.is_heading
                })
            {
                self.cursor = i;
                return;
            }
            if let Some(i) = self
                .flat
                .iter()
                .position(|f| f.section_id == *id && f.is_heading)
            {
                self.cursor = i;
                return;
            }
        }
        self.cursor = memo.flat_idx.min(self.flat.len().saturating_sub(1));
    }
}

/// Set the collapse state of `s` and every descendant (foldable ones only —
/// the flag is meaningless on leaves).
fn set_collapsed_rec<V>(s: &mut Section<V>, collapsed: bool) {
    if s.is_foldable() {
        s.collapsed = collapsed;
    }
    for c in &mut s.children {
        set_collapsed_rec(c, collapsed);
    }
}

/// Deepest depth (root children = 1) with an open foldable section that is
/// not hidden inside a collapsed ancestor. 0 when everything is folded.
fn max_open_depth<V>(s: &Section<V>, depth: usize) -> usize {
    let mut best = 0;
    for c in &s.children {
        if c.collapsed {
            continue;
        }
        if c.is_foldable() {
            best = best.max(depth + 1);
        }
        best = best.max(max_open_depth(c, depth + 1));
    }
    best
}

/// Shallowest depth with a closed section whose heading is visible (no
/// collapsed ancestor). `None` when every visible section is open.
fn min_closed_depth<V>(s: &Section<V>, depth: usize) -> Option<usize> {
    let mut best: Option<usize> = None;
    for c in &s.children {
        let d = if c.collapsed && c.is_foldable() {
            Some(depth + 1)
        } else if c.collapsed {
            None
        } else {
            min_closed_depth(c, depth + 1)
        };
        best = match (best, d) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    best
}

/// Set the collapse state of every foldable section at exactly `target`
/// depth (root children = 1), visible or not — matching how vim's
/// `foldlevel` applies uniformly across the buffer.
fn set_collapsed_at_depth<V>(s: &mut Section<V>, depth: usize, target: usize, collapsed: bool) {
    for c in &mut s.children {
        if depth + 1 == target {
            if c.is_foldable() {
                c.collapsed = collapsed;
            }
        } else {
            set_collapsed_at_depth(c, depth + 1, target, collapsed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_with(names: &[(&str, usize)]) -> Section<()> {
        let mut root = Section::root();
        for (name, body_lines) in names {
            let mut s = Section::new(0, &format!("s:{name}"), (), name.to_string().into());
            for i in 0..*body_lines {
                s.push_body(format!("{name}.{i}").into());
            }
            root.children.push(s);
        }
        root
    }

    #[test]
    fn cursor_survives_refresh_by_identity() {
        // flat: A A.0 A.1 <sp> B B.0
        let mut pane = Pane::new(root_with(&[("A", 2), ("B", 1)]));
        pane.cursor = 5; // B.0
        pane.replace_tree(root_with(&[("X", 3), ("A", 2), ("B", 1)]));
        let cur = pane.current().unwrap();
        assert!(!cur.is_heading);
        assert_eq!(cur.line.to_string(), "B.0");
    }

    #[test]
    fn seek_lands_on_the_first_matching_heading() {
        let mut root = Section::<&str>::root();
        for (key, value) in [("1", "a"), ("2", "b"), ("3", "b")] {
            let mut s = Section::new(0, key, value, key.to_string().into());
            s.push_body("body".to_string().into());
            root.children.push(s);
        }
        let mut pane = Pane::new(root);
        assert!(pane.seek(|v| *v == "b"));
        assert_eq!(pane.current().unwrap().line.to_string(), "2");
        assert!(!pane.seek(|v| *v == "c"));
        assert_eq!(pane.current().unwrap().line.to_string(), "2");
    }

    #[test]
    fn cursor_falls_back_to_surviving_ancestor_or_index() {
        let mut pane = Pane::new(root_with(&[("A", 1), ("B", 1)]));
        pane.cursor = 4; // B.0
        pane.replace_tree(root_with(&[("A", 1)]));
        // "B" vanished; cursor clamps to a valid line.
        assert!(pane.cursor < pane.line_count());
    }

    #[test]
    fn follow_keeps_cursor_within_margin() {
        let mut pane = Pane::new(root_with(&[("A", 30)]));
        pane.cursor = 25;
        pane.follow(10, 3, |_| 1);
        assert!(pane.top <= 25 - 3 && 25 < pane.top + 10);
        pane.cursor = 2;
        pane.follow(10, 3, |_| 1);
        assert_eq!(pane.top, 0);
    }

    /// `follow` before lines could take several rows.
    fn follow_one_row_each(
        top: usize,
        cursor: usize,
        len: usize,
        height: usize,
        so: usize,
    ) -> usize {
        let margin = so.min(height.saturating_sub(1) / 2);
        let low = cursor.saturating_add(margin + 1).saturating_sub(height);
        let high = cursor.saturating_sub(margin);
        top.clamp(low.min(high), high)
            .min(len.saturating_sub(height.min(len)))
    }

    #[test]
    fn follow_with_one_row_a_line_scrolls_as_before() {
        for len in [1, 2, 5, 12] {
            let mut pane = Pane::new(root_with(&[("A", len - 1)]));
            for (cursor, top, height, so) in (0..len).flat_map(|c| {
                (0..len).flat_map(move |t| {
                    (1..8).flat_map(move |h| (0..5).map(move |so| (c, t, h, so)))
                })
            }) {
                pane.cursor = cursor;
                pane.top = top;
                pane.follow(height, so, |_| 1);
                assert_eq!(
                    pane.top,
                    follow_one_row_each(top, cursor, len, height, so),
                    "cursor {cursor} top {top} height {height} scrolloff {so}"
                );
            }
        }
    }

    #[test]
    fn follow_shows_a_tall_line_at_point_whole() {
        // flat: A A.0 .. A.19, where A.8 takes three rows.
        let mut pane = Pane::new(root_with(&[("A", 20)]));
        let rows = |f: &FlatLine| if f.line.to_string() == "A.8" { 3 } else { 1 };
        pane.cursor = 9; // A.8
        pane.follow(6, 1, rows);
        // A.6 and A.7, A.8's three rows, then A.9 as the margin below.
        assert_eq!(pane.top, 7);
        // Taller than the screen: its first rows show.
        pane.follow(2, 1, rows);
        assert_eq!(pane.top, 9);
        // The margin above counts rows: A.8's three cover two.
        pane.cursor = 10; // A.9
        pane.top = 10;
        pane.follow(6, 2, rows);
        assert_eq!(pane.top, 9);
    }

    #[test]
    fn toggle_moves_cursor_to_heading_and_back() {
        let mut pane = Pane::new(root_with(&[("A", 3)]));
        pane.cursor = 2; // A.1
        pane.toggle_at_cursor();
        assert_eq!(pane.line_count(), 1);
        assert!(pane.current().unwrap().is_heading);
        pane.toggle_at_cursor();
        assert_eq!(pane.line_count(), 4);
    }

    /// root ── A (body a0) ── B (body b0, b1)
    ///      └── C (body c0)
    /// flat when fully open: A a0 B b0 b1 <sp> C c0
    fn nested_root() -> Section<()> {
        let mut root = Section::root();
        let mut a = Section::new(0, "s:A", (), "A".into());
        a.push_body("a0".into());
        let mut b = Section::new(a.id, "s:B", (), "B".into());
        b.push_body("b0".into());
        b.push_body("b1".into());
        a.children.push(b);
        root.children.push(a);
        let mut c = Section::new(0, "s:C", (), "C".into());
        c.push_body("c0".into());
        root.children.push(c);
        root
    }

    #[test]
    fn fold_close_walks_up_to_the_enclosing_open_section() {
        let mut pane = Pane::new(nested_root());
        pane.cursor = 3; // b0
        pane.fold(FoldCmd::Close); // closes B, cursor on its heading
        assert_eq!(pane.current().unwrap().line.to_string(), "B");
        pane.fold(FoldCmd::Close); // B already closed → closes A
        assert_eq!(pane.current().unwrap().line.to_string(), "A");
        assert_eq!(pane.line_count(), 4); // A <sp> C c0
    }

    #[test]
    fn fold_open_is_shallow_and_open_rec_is_deep() {
        let mut pane = Pane::new(nested_root());
        pane.fold(FoldCmd::CloseRec); // A and B closed
        assert_eq!(pane.line_count(), 4); // A <sp> C c0
        pane.fold(FoldCmd::Open); // reopens A only; B stays closed
        assert_eq!(pane.line_count(), 6); // A a0 B <sp> C c0
        pane.fold(FoldCmd::CloseRec);
        pane.fold(FoldCmd::OpenRec); // reopens A and B
        assert_eq!(pane.line_count(), 8);
    }

    #[test]
    fn fold_toggle_rec_round_trips() {
        let mut pane = Pane::new(nested_root());
        pane.fold(FoldCmd::ToggleRec);
        assert_eq!(pane.line_count(), 4); // A <sp> C c0
        assert_eq!(pane.current().unwrap().line.to_string(), "A");
        pane.fold(FoldCmd::ToggleRec);
        assert_eq!(pane.line_count(), 8);
    }

    #[test]
    fn fold_close_all_parks_cursor_on_visible_ancestor() {
        let mut pane = Pane::new(nested_root());
        pane.cursor = 4; // b1
        pane.fold(FoldCmd::CloseAll);
        assert_eq!(pane.line_count(), 3); // A <sp> C
        assert_eq!(pane.current().unwrap().line.to_string(), "A");
        pane.fold(FoldCmd::OpenAll);
        assert_eq!(pane.line_count(), 8);
    }

    #[test]
    fn fold_levels_step_one_depth_at_a_time() {
        let mut pane = Pane::new(nested_root());
        pane.fold(FoldCmd::CloseLevel); // deepest open level: B (depth 2)
        assert_eq!(pane.line_count(), 6); // A a0 B <sp> C c0
        pane.fold(FoldCmd::CloseLevel); // depth 1: A and C
        assert_eq!(pane.line_count(), 3); // A <sp> C
        pane.fold(FoldCmd::CloseLevel); // nothing open — no-op
        assert_eq!(pane.line_count(), 3);
        pane.fold(FoldCmd::OpenLevel); // depth 1 reopens, B stays closed
        assert_eq!(pane.line_count(), 6);
        pane.fold(FoldCmd::OpenLevel); // depth 2: B
        assert_eq!(pane.line_count(), 8);
    }

    #[test]
    fn find_matches_is_smart_case() {
        let pane = Pane::new(root_with(&[("Alpha", 2)]));
        // flat: "Alpha" "Alpha.0" "Alpha.1"
        assert_eq!(pane.find_matches("alpha"), vec![0, 1, 2]); // insensitive
        assert_eq!(pane.find_matches("Alpha"), vec![0, 1, 2]); // sensitive, matches
        assert_eq!(pane.find_matches("ALPHA"), Vec::<usize>::new()); // sensitive, no match
        assert_eq!(pane.find_matches(".1"), vec![2]);
        assert_eq!(pane.find_matches(""), Vec::<usize>::new());
    }

    #[test]
    fn section_navigation() {
        let mut pane = Pane::new(root_with(&[("A", 2), ("Leaf", 0), ("B", 2)]));
        // flat: A A.0 A.1 <sp> Leaf <sp> B B.0 B.1
        // "Leaf" has no body/children, so it is not foldable and section jumps
        // skip it (matching how revision/operation leaf rows are skipped).
        pane.next_section();
        assert_eq!(pane.current().unwrap().line.to_string(), "B");
        pane.prev_section();
        assert_eq!(pane.current().unwrap().line.to_string(), "A");
        pane.cursor = 2; // A.1
        pane.parent_section();
        assert_eq!(pane.current().unwrap().line.to_string(), "A");
    }
}
