//! Text that must not linger in memory: tokens and sign-in codes.
//!
//! A [`Secret`] overwrites its bytes with zeros when it is dropped, so a
//! token that is no longer needed does not stay readable in freed memory
//! (a crash dump, a swapped-out page). Its `Debug` never shows the value,
//! and reading it takes an explicit [`Secret::reveal`], so every place that
//! uses the raw text is easy to find.
//!
//! Copies made inside other crates (`oauth2`, `reqwest`, the keyring
//! backends) are out of reach; see ADR 0010.

use std::fmt;

use zeroize::{Zeroize, Zeroizing};

/// A token or code, wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Wraps `text`. The `String` is moved, not copied, so no unwiped
    /// duplicate is left behind.
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// The secret text. Keep the borrow short and never log it.
    #[must_use]
    pub fn reveal(&self) -> &str {
        self.0.as_str()
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl From<&str> for Secret {
    fn from(text: &str) -> Self {
        Self::new(text.to_owned())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Overwrites a byte buffer that held secret text, then empties it.
pub fn wipe_bytes(bytes: &mut Vec<u8>) {
    bytes.zeroize();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_value() {
        let secret = Secret::from("rt-very-secret");
        assert_eq!(format!("{secret:?}"), "<redacted>");
        assert_eq!(format!("{:?}", Some(secret)), "Some(<redacted>)");
    }

    #[test]
    fn reveal_gives_the_text_back() {
        assert_eq!(Secret::from("abc").reveal(), "abc");
    }

    #[test]
    fn zeroizing_wipes_the_string_in_place() {
        // What `Secret` relies on: zeroize clears the text it owns.
        let mut text = String::from("at-secret");
        text.zeroize();
        assert!(text.is_empty());
    }

    #[test]
    fn wipe_bytes_clears_the_buffer() {
        let mut bytes = b"code=abc".to_vec();
        wipe_bytes(&mut bytes);
        assert!(bytes.is_empty());
    }
}
