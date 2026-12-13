//! Parsers for the menus' value arguments: the text a picker or prompt
//! returns becomes a value object, and empty text clears the argument.

use std::fmt::Display;
use std::num::NonZeroUsize;

use crate::git::op::KeyId;

/// The merge strategies git ships with.
pub(super) const STRATEGIES: &[&str] = &["resolve", "recursive", "octopus", "ours", "subtree"];
/// The parents a merge is replayed relative to: almost always one of the
/// two sides; an octopus parent is typed.
pub(super) const MAINLINES: &[&str] = &["1", "2"];

/// `None` for empty text, else what `parse` makes of it.
pub(super) fn optional<T, E: Display>(
    text: &str,
    parse: impl FnOnce(&str) -> Result<T, E>,
) -> Result<Option<T>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    parse(text).map(Some).map_err(|e| e.to_string())
}

/// A positive count (a commit limit, a mainline parent).
pub(super) fn count(text: &str) -> Result<Option<NonZeroUsize>, String> {
    optional(text, |t| {
        t.parse::<NonZeroUsize>()
            .map_err(|_| format!("{t} is not a positive number"))
    })
}

/// Free text git takes as one argument, so any text is valid.
pub(super) fn text(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

/// A signing key. Its picker candidates read `KEYID uid`; the key id is
/// the first word.
pub(super) fn key_id(text: &str) -> Result<Option<KeyId>, String> {
    optional(text.split_whitespace().next().unwrap_or(""), KeyId::parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_clears_and_bad_text_is_refused() {
        assert_eq!(key_id(""), Ok(None));
        assert_eq!(count(""), Ok(None));
        assert_eq!(text(""), None);
        assert_eq!(text("fix bug"), Some("fix bug".into()));
        assert_eq!(count("2"), Ok(NonZeroUsize::new(2)));
        assert_eq!(count("0"), Err("0 is not a positive number".into()));
        assert_eq!(
            key_id("ABCD1234 A U Thor <a@example.com>")
                .unwrap()
                .map(|k| k.to_string()),
            Some("ABCD1234".into())
        );
        assert!(key_id("-x").is_err());
    }
}
