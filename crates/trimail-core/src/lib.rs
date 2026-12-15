//! TriMail core library.
//!
//! This root module holds the Microsoft identity settings and the validation
//! of the client ID. Sign-in lives in [`auth`] and [`loopback`], token
//! storage in [`store`], the account list in [`accounts`]. The local cache
//! lives in [`cache`] (on disk in [`sqlite_cache`]), Graph delta parsing in
//! [`delta`] and the sync loop in [`sync`], the action queue in [`queue`]
//! (sent to Graph by [`graph_actions`]) and the throttling policy in
//! [`throttle`].

use std::fmt;

pub mod accounts;
pub mod analysis;
pub mod auth;
pub mod backup;
pub mod cache;
pub mod delta;
pub mod folders;
pub mod graph_actions;
pub mod jwt;
pub mod loopback;
pub mod mail_view;
pub mod queue;
pub mod secret;
pub mod service;
pub mod sqlite_cache;
pub mod store;
pub mod sync;
pub mod throttle;

/// Environment variable that holds the Entra application (client) ID.
pub const CLIENT_ID_ENV: &str = "TRIMAIL_CLIENT_ID";

/// Authority for personal Microsoft accounts (Hotmail, Outlook.com, Live).
pub const AUTHORITY: &str = "https://login.microsoftonline.com/consumers";

/// Delegated scopes requested at first sign-in.
///
/// Kept to the minimum the product needs today: `openid` to get a stable
/// account identifier (`oid`/`sub`, never the e-mail address), a refresh
/// token, and read/write access to mail and folders.
///
/// Inbox rules need [`RULES_SCOPE`], which is requested later through
/// incremental consent, only once rule management exists (see ADR 0004).
pub const SCOPES: [&str; 3] = [
    "openid",
    "offline_access",
    "https://graph.microsoft.com/Mail.ReadWrite",
];

/// Scope needed to manage inbox rules, requested only when rules are used.
///
/// It is not part of [`SCOPES`]: a token that can create rules can also set
/// up a forwarding rule, which outlives the token itself.
pub const RULES_SCOPE: &str = "https://graph.microsoft.com/MailboxSettings.ReadWrite";

/// Scopes joined with spaces, as the OAuth 2.0 `scope` parameter expects.
#[must_use]
pub fn scope_param() -> String {
    SCOPES.join(" ")
}

/// An Entra application (client) ID, validated as a GUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientId(String);

impl ClientId {
    /// Parses a client ID in the canonical GUID form
    /// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` (hex digits, any case).
    ///
    /// Surrounding whitespace is ignored; the stored value is lowercase.
    ///
    /// # Errors
    ///
    /// Returns [`ClientIdError`] when the value is empty or not a GUID.
    pub fn parse(raw: &str) -> Result<Self, ClientIdError> {
        let value = raw.trim();
        if value.is_empty() {
            return Err(ClientIdError::Empty);
        }
        if !is_guid(value) {
            return Err(ClientIdError::NotAGuid);
        }
        Ok(Self(value.to_ascii_lowercase()))
    }

    /// The client ID as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a client ID was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientIdError {
    /// The variable is missing or blank.
    Empty,
    /// The value is not a GUID.
    NotAGuid,
}

impl fmt::Display for ClientIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "{CLIENT_ID_ENV} is not set"),
            Self::NotAGuid => write!(
                f,
                "{CLIENT_ID_ENV} must be a GUID like 00000000-0000-0000-0000-000000000000"
            ),
        }
    }
}

impl std::error::Error for ClientIdError {}

fn is_guid(value: &str) -> bool {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == GROUPS.len()
        && parts
            .iter()
            .zip(GROUPS)
            .all(|(part, len)| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_param_joins_with_spaces() {
        assert_eq!(
            scope_param(),
            "openid offline_access https://graph.microsoft.com/Mail.ReadWrite"
        );
    }

    #[test]
    fn rules_scope_is_not_requested_up_front() {
        assert!(!SCOPES.contains(&RULES_SCOPE));
    }

    #[test]
    fn authority_targets_personal_accounts_only() {
        assert!(AUTHORITY.ends_with("/consumers"));
    }

    #[test]
    fn parses_valid_guid_and_lowercases_it() {
        let id = ClientId::parse("  1B2C3D4E-5F60-7182-93A4-B5C6D7E8F901\n");
        assert_eq!(
            id.as_ref().map(ClientId::as_str),
            Ok("1b2c3d4e-5f60-7182-93a4-b5c6d7e8f901")
        );
    }

    #[test]
    fn rejects_blank_value() {
        assert_eq!(ClientId::parse("   "), Err(ClientIdError::Empty));
    }

    #[test]
    fn rejects_values_that_are_not_guids() {
        for raw in [
            "not-a-guid",
            "1b2c3d4e5f6071829 3a4b5c6d7e8f901",
            "1b2c3d4e-5f60-7182-93a4-b5c6d7e8f90", // last group too short
            "1b2c3d4e-5f60-7182-93a4-b5c6d7e8f901-", // trailing dash
            "1b2c3d4g-5f60-7182-93a4-b5c6d7e8f901", // non-hex digit
            "{1b2c3d4e-5f60-7182-93a4-b5c6d7e8f901}", // braces
        ] {
            assert_eq!(ClientId::parse(raw), Err(ClientIdError::NotAGuid), "{raw}");
        }
    }
}
