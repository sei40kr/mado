//! Parsers for the menus' value arguments: the text a picker or prompt
//! returns becomes a value object, and empty text clears the argument.

use std::fmt::Display;

use crate::git::op::KeyId;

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
        assert_eq!(
            key_id("ABCD1234 A U Thor <a@example.com>")
                .unwrap()
                .map(|k| k.to_string()),
            Some("ABCD1234".into())
        );
        assert!(key_id("-x").is_err());
    }
}
