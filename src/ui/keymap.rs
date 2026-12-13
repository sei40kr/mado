//! Key-sequence trie with Emacs-style key notation ("C-d", "P p", "S-TAB").
//! Lookup layering (transient > buffer-local > global) lives in `Keymaps`.
//! Generic over the backend's command enum `C` and buffer kind `K`; each
//! backend builds its own default keymaps.

use std::collections::HashMap;
use std::hash::Hash;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::ui::command::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyPress {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

impl KeyPress {
    pub const fn new(code: KeyCode, mods: KeyModifiers) -> Self {
        Self { code, mods }
    }
}

/// Canonicalize a terminal key event so that lookup is stable across
/// terminals: SHIFT is implied by the character itself, Ctrl chars are
/// lowercased, and Shift-Tab becomes `BackTab`.
pub fn normalize(ev: &KeyEvent) -> KeyPress {
    let mut mods = ev.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    let code = match ev.code {
        KeyCode::Char(c) => {
            mods.remove(KeyModifiers::SHIFT);
            if mods.contains(KeyModifiers::CONTROL) {
                KeyCode::Char(c.to_ascii_lowercase())
            } else {
                KeyCode::Char(c)
            }
        }
        KeyCode::BackTab => {
            mods.remove(KeyModifiers::SHIFT);
            KeyCode::BackTab
        }
        other => other,
    };
    KeyPress::new(code, mods)
}

/// Parse `"C-x u"`-style notation into a key sequence.
pub fn parse_keys(spec: &str) -> Result<Vec<KeyPress>, String> {
    spec.split_whitespace().map(parse_one).collect()
}

fn parse_one(tok: &str) -> Result<KeyPress, String> {
    let mut mods = KeyModifiers::NONE;
    let mut rest = tok;
    loop {
        if let Some(r) = rest.strip_prefix("C-") {
            mods |= KeyModifiers::CONTROL;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("M-") {
            mods |= KeyModifiers::ALT;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("S-") {
            mods |= KeyModifiers::SHIFT;
            rest = r;
        } else {
            break;
        }
        if rest.is_empty() {
            return Err(format!("invalid key: {tok:?}"));
        }
    }
    let code = match rest {
        "TAB" => {
            if mods.contains(KeyModifiers::SHIFT) {
                mods.remove(KeyModifiers::SHIFT);
                KeyCode::BackTab
            } else {
                KeyCode::Tab
            }
        }
        "RET" | "ENTER" => KeyCode::Enter,
        "SPC" | "SPACE" => KeyCode::Char(' '),
        "ESC" => KeyCode::Esc,
        "BACKSPACE" => KeyCode::Backspace,
        "DEL" | "DELETE" => KeyCode::Delete,
        "UP" => KeyCode::Up,
        "DOWN" => KeyCode::Down,
        "LEFT" => KeyCode::Left,
        "RIGHT" => KeyCode::Right,
        "HOME" => KeyCode::Home,
        "END" => KeyCode::End,
        "PGUP" => KeyCode::PageUp,
        "PGDN" => KeyCode::PageDown,
        s => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => KeyCode::Char(c),
                _ => return Err(format!("invalid key: {tok:?}")),
            }
        }
    };
    Ok(KeyPress::new(code, mods))
}

/// Render a key press back into notation (for help and the pending display).
pub fn format_key(kp: &KeyPress) -> String {
    let mut s = String::new();
    if kp.mods.contains(KeyModifiers::CONTROL) {
        s.push_str("C-");
    }
    if kp.mods.contains(KeyModifiers::ALT) {
        s.push_str("M-");
    }
    if kp.mods.contains(KeyModifiers::SHIFT) {
        s.push_str("S-");
    }
    match kp.code {
        KeyCode::Char(' ') => s.push_str("SPC"),
        KeyCode::Char(c) => s.push(c),
        KeyCode::Tab => s.push_str("TAB"),
        KeyCode::BackTab => s.push_str("S-TAB"),
        KeyCode::Enter => s.push_str("RET"),
        KeyCode::Esc => s.push_str("ESC"),
        KeyCode::Backspace => s.push_str("BACKSPACE"),
        KeyCode::Delete => s.push_str("DEL"),
        KeyCode::Up => s.push_str("UP"),
        KeyCode::Down => s.push_str("DOWN"),
        KeyCode::Left => s.push_str("LEFT"),
        KeyCode::Right => s.push_str("RIGHT"),
        KeyCode::Home => s.push_str("HOME"),
        KeyCode::End => s.push_str("END"),
        KeyCode::PageUp => s.push_str("PGUP"),
        KeyCode::PageDown => s.push_str("PGDN"),
        other => s.push_str(&format!("{other:?}")),
    }
    s
}

pub fn format_keys(seq: &[KeyPress]) -> String {
    seq.iter().map(format_key).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
enum Entry<C> {
    Command(C),
    Prefix(Keymap<C>),
}

#[derive(Debug, Clone)]
pub struct Keymap<C> {
    map: HashMap<KeyPress, Entry<C>>,
}

// Derived `Default` would demand `C: Default`.
impl<C> Default for Keymap<C> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup<C> {
    Command(C),
    /// The sequence so far is a strict prefix of at least one binding.
    Pending,
    Unbound,
}

impl<C: Command> Keymap<C> {
    /// Bind a sequence, replacing any conflicting binding underneath it.
    pub fn bind(&mut self, spec: &str, cmd: C) {
        let seq = parse_keys(spec).unwrap_or_else(|e| panic!("bad default binding: {e}"));
        self.insert(&seq, cmd);
    }

    pub fn insert(&mut self, seq: &[KeyPress], cmd: C) {
        match seq {
            [] => {}
            [k] => {
                self.map.insert(*k, Entry::Command(cmd));
            }
            [k, rest @ ..] => {
                let entry = self
                    .map
                    .entry(*k)
                    .and_modify(|e| {
                        if matches!(e, Entry::Command(_)) {
                            *e = Entry::Prefix(Keymap::default());
                        }
                    })
                    .or_insert_with(|| Entry::Prefix(Keymap::default()));
                if let Entry::Prefix(sub) = entry {
                    sub.insert(rest, cmd);
                }
            }
        }
    }

    pub fn lookup(&self, seq: &[KeyPress]) -> Lookup<C> {
        match seq {
            [] => Lookup::Pending,
            [k, rest @ ..] => match self.map.get(k) {
                Some(Entry::Command(c)) if rest.is_empty() => Lookup::Command(*c),
                Some(Entry::Prefix(sub)) => sub.lookup(rest),
                _ => Lookup::Unbound,
            },
        }
    }

    /// Continuations available after `prefix` — feeds the which-key popup.
    pub fn candidates(&self, prefix: &[KeyPress]) -> Vec<(String, String)> {
        let mut node = self;
        for k in prefix {
            match node.map.get(k) {
                Some(Entry::Prefix(sub)) => node = sub,
                _ => return Vec::new(),
            }
        }
        let mut out: Vec<(String, String)> = node
            .map
            .iter()
            .map(|(k, e)| {
                let label = match e {
                    Entry::Command(c) => c.name().to_string(),
                    Entry::Prefix(_) => "+prefix".to_string(),
                };
                (format_key(k), label)
            })
            .collect();
        out.sort();
        out
    }

    /// All (sequence, command) pairs — feeds the help buffer.
    pub fn bindings(&self) -> Vec<(String, C)> {
        let mut out = Vec::new();
        self.collect(&mut Vec::new(), &mut out);
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The shortest key sequence bound to `cmd`, for hints.
    pub fn keys_for(&self, cmd: C) -> Option<String> {
        self.bindings()
            .into_iter()
            .filter(|(_, c)| *c == cmd)
            .map(|(keys, _)| keys)
            .min_by_key(String::len)
    }

    fn collect(&self, prefix: &mut Vec<KeyPress>, out: &mut Vec<(String, C)>) {
        for (k, e) in &self.map {
            prefix.push(*k);
            match e {
                Entry::Command(c) => out.push((format_keys(prefix), *c)),
                Entry::Prefix(sub) => sub.collect(prefix, out),
            }
            prefix.pop();
        }
    }
}

/// Layered keymaps: buffer-local (keyed by the backend's buffer kind `K`)
/// shadows global.
#[derive(Debug, Clone)]
pub struct Keymaps<K, C> {
    pub global: Keymap<C>,
    pub local: HashMap<K, Keymap<C>>,
}

impl<K: Eq + Hash, C: Command> Keymaps<K, C> {
    pub fn lookup(&self, kind: K, seq: &[KeyPress]) -> Lookup<C> {
        let local = self
            .local
            .get(&kind)
            .map(|m| m.lookup(seq))
            .unwrap_or(Lookup::Unbound);
        match (local, self.global.lookup(seq)) {
            (Lookup::Command(c), _) => Lookup::Command(c),
            (Lookup::Pending, _) | (_, Lookup::Pending) => Lookup::Pending,
            (_, g) => g,
        }
    }

    pub fn candidates(&self, kind: K, prefix: &[KeyPress]) -> Vec<(String, String)> {
        let mut out = self
            .local
            .get(&kind)
            .map(|m| m.candidates(prefix))
            .unwrap_or_default();
        for cand in self.global.candidates(prefix) {
            if !out.iter().any(|(k, _)| *k == cand.0) {
                out.push(cand);
            }
        }
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::command::{CommandInfo, Shared, ci};

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Cmd {
        Shared(Shared),
        Push,
    }

    const REFRESH: Cmd = Cmd::Shared(Shared::Refresh);

    impl From<Shared> for Cmd {
        fn from(cmd: Shared) -> Self {
            Cmd::Shared(cmd)
        }
    }

    impl Command for Cmd {
        const OWN: &'static [CommandInfo<Self>] = &[ci(Cmd::Push, "push", "")];

        fn shared(self) -> Option<Shared> {
            match self {
                Cmd::Shared(cmd) => Some(cmd),
                Cmd::Push => None,
            }
        }
    }

    #[test]
    fn parse_and_format_roundtrip() {
        for spec in ["C-d", "P p", "S-TAB", "RET", "M-x", "SPC", "$", "?"] {
            let seq = parse_keys(spec).unwrap();
            assert_eq!(format_keys(&seq), spec, "roundtrip of {spec:?}");
        }
    }

    #[test]
    fn sequence_lookup() {
        let mut km = Keymap::default();
        km.bind("P p", Cmd::Push);
        km.bind("g", REFRESH);
        let p = parse_keys("P").unwrap();
        assert_eq!(km.lookup(&p), Lookup::Pending);
        let pp = parse_keys("P p").unwrap();
        assert_eq!(km.lookup(&pp), Lookup::Command(Cmd::Push));
        let px = parse_keys("P x").unwrap();
        assert_eq!(km.lookup(&px), Lookup::Unbound);
        assert_eq!(
            km.candidates(&p),
            vec![("p".to_string(), "push".to_string())]
        );
    }

    #[test]
    fn rebinding_a_prefix_replaces_it() {
        let mut km = Keymap::default();
        km.bind("P", REFRESH);
        km.bind("P p", Cmd::Push);
        assert_eq!(
            km.lookup(&parse_keys("P p").unwrap()),
            Lookup::Command(Cmd::Push)
        );
    }

    #[test]
    fn buffer_local_shadows_global_only_in_its_buffer() {
        let mut global = Keymap::default();
        global.bind("r", Cmd::Push);
        let mut local = Keymap::default();
        local.bind("r", REFRESH);
        let kms = Keymaps {
            global,
            local: HashMap::from([(1, local)]),
        };
        let r = parse_keys("r").unwrap();
        assert_eq!(kms.lookup(1, &r), Lookup::Command(REFRESH));
        assert_eq!(kms.lookup(2, &r), Lookup::Command(Cmd::Push));
    }

    #[test]
    fn normalize_strips_shift_from_chars() {
        let ev = KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT);
        let kp = normalize(&ev);
        assert_eq!(kp, KeyPress::new(KeyCode::Char('P'), KeyModifiers::NONE));
    }
}
