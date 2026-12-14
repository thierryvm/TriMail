//! Minimal reading of the ID token returned by the Microsoft identity
//! platform.
//!
//! TriMail only needs one thing from the ID token: a stable, opaque account
//! identifier (`oid`, or `sub` as a fallback) to key the refresh token in the
//! system keyring. The e-mail address, name and every other claim are ignored
//! on purpose.
//!
//! The signature is **not** verified. The token comes straight from the token
//! endpoint over TLS (rustls, certificate checks on), in answer to a request
//! TriMail made itself, which is the case the OpenID Connect spec allows
//! (Core 1.0, section 3.1.3.7, item 6). Audience, issuer and expiry are still
//! checked so that a token meant for another app is never accepted.

use serde::Deserialize;

use crate::ClientId;

/// Issuer of ID tokens for personal Microsoft accounts (the fixed
/// "consumers" tenant).
pub const CONSUMERS_ISSUER: &str =
    "https://login.microsoftonline.com/9188040d-6c67-4c5b-b112-36a304b66dad/v2.0";

/// Largest ID token TriMail accepts, in bytes.
const MAX_TOKEN_LEN: usize = 16 * 1024;

/// Clock skew tolerated on the `exp` claim, in seconds.
const CLOCK_SKEW_SECS: u64 = 300;

/// Longest account identifier accepted.
const MAX_ACCOUNT_ID_LEN: usize = 128;

/// Why an ID token was rejected. Variants never carry token content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdTokenError {
    /// Not a well-formed JWT, or its payload is not the expected JSON.
    #[error("the ID token is malformed")]
    Malformed,
    /// The token was issued for another application.
    #[error("the ID token was issued for another application")]
    Audience,
    /// The token was not issued by the personal accounts tenant.
    #[error("the ID token was not issued for a personal Microsoft account")]
    Issuer,
    /// The token has expired.
    #[error("the ID token has expired")]
    Expired,
    /// Neither `oid` nor `sub` holds a usable identifier.
    #[error("the ID token holds no usable account identifier")]
    NoAccountId,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, value: &str) -> bool {
        match self {
            Self::One(aud) => aud.eq_ignore_ascii_case(value),
            Self::Many(list) => list.iter().any(|aud| aud.eq_ignore_ascii_case(value)),
        }
    }
}

#[derive(Deserialize)]
struct Claims {
    aud: Audience,
    iss: String,
    exp: u64,
    #[serde(default)]
    oid: Option<String>,
    #[serde(default)]
    sub: Option<String>,
}

/// Extracts the stable account identifier from an ID token.
///
/// `now_unix` is the current time in seconds since the Unix epoch; it is a
/// parameter so tests stay deterministic.
///
/// # Errors
///
/// Returns [`IdTokenError`] when the token is malformed, meant for another
/// application or tenant, expired, or holds no usable identifier.
pub fn account_id_from_id_token(
    token: &str,
    client_id: &ClientId,
    now_unix: u64,
) -> Result<String, IdTokenError> {
    if token.len() > MAX_TOKEN_LEN {
        return Err(IdTokenError::Malformed);
    }
    let mut parts = token.split('.');
    let (Some(_header), Some(payload), Some(_signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(IdTokenError::Malformed);
    };
    let bytes = base64url_decode(payload).ok_or(IdTokenError::Malformed)?;
    let claims: Claims = serde_json::from_slice(&bytes).map_err(|_| IdTokenError::Malformed)?;

    if !claims.aud.contains(client_id.as_str()) {
        return Err(IdTokenError::Audience);
    }
    if claims.iss != CONSUMERS_ISSUER {
        return Err(IdTokenError::Issuer);
    }
    if claims.exp.saturating_add(CLOCK_SKEW_SECS) < now_unix {
        return Err(IdTokenError::Expired);
    }

    [claims.oid, claims.sub]
        .into_iter()
        .flatten()
        .find(|id| is_valid_account_id(id))
        .ok_or(IdTokenError::NoAccountId)
}

/// An account identifier is short and made of URL-safe characters only, so
/// it can be used safely in a keyring entry name and a file.
#[must_use]
pub fn is_valid_account_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ACCOUNT_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Decodes unpadded base64url (RFC 4648, section 5), as used in JWTs.
///
/// Rejects padding, the standard alphabet's `+` and `/`, impossible lengths
/// and non-canonical trailing bits.
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some(u32::from(byte - b'A')),
            b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    }

    let bytes = input.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in bytes {
        buffer = ((buffer << 6) | value(byte)?) & 0xFFFF;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            // Truncation is the point: keep the low 8 bits.
            out.push(((buffer >> bits) & 0xFF) as u8);
        }
    }
    // Leftover bits must be zero for the encoding to be canonical.
    if buffer & ((1 << bits) - 1) != 0 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const CLIENT: &str = "1b2c3d4e-5f60-7182-93a4-b5c6d7e8f901";
    const NOW: u64 = 1_800_000_000;

    fn encode(data: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                chunk.get(1).copied().unwrap_or(0),
                chunk.get(2).copied().unwrap_or(0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            let chars = chunk.len() + 1;
            for i in 0..chars {
                let idx = (n >> (18 - 6 * i)) & 63;
                out.push(char::from(ALPHABET[idx as usize]));
            }
        }
        out
    }

    fn token(payload: &serde_json::Value) -> String {
        format!(
            "{}.{}.sig",
            encode(br#"{"alg":"RS256"}"#),
            encode(payload.to_string().as_bytes())
        )
    }

    fn client() -> ClientId {
        ClientId::parse(CLIENT).unwrap()
    }

    fn claims() -> serde_json::Value {
        serde_json::json!({
            "aud": CLIENT,
            "iss": CONSUMERS_ISSUER,
            "exp": NOW + 3600,
            "oid": "00000000-0000-0000-abcd-0123456789ab",
            "sub": "AAAAAAAAAAAAAAAAAAAAAPXyz",
            "email": "someone@example.com"
        })
    }

    #[test]
    fn decodes_known_values() {
        assert_eq!(base64url_decode("aGVsbG8").as_deref(), Some(&b"hello"[..]));
        assert_eq!(base64url_decode("").as_deref(), Some(&b""[..]));
        assert_eq!(base64url_decode("-_8").as_deref(), Some(&[0xfb, 0xff][..]));
    }

    #[test]
    fn rejects_invalid_base64url() {
        for bad in ["aGVsbG8=", "a+b/", "a", "aGVsbG9", "aGVsbG!"] {
            assert_eq!(base64url_decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn round_trips_arbitrary_bytes() {
        let data: Vec<u8> = (0..=255).collect();
        for len in 0..data.len() {
            let slice = &data[..len];
            assert_eq!(base64url_decode(&encode(slice)).as_deref(), Some(slice));
        }
    }

    #[test]
    fn extracts_oid_first() {
        let id = account_id_from_id_token(&token(&claims()), &client(), NOW);
        assert_eq!(id.as_deref(), Ok("00000000-0000-0000-abcd-0123456789ab"));
    }

    #[test]
    fn falls_back_to_sub() {
        let mut c = claims();
        c.as_object_mut().unwrap().remove("oid");
        let id = account_id_from_id_token(&token(&c), &client(), NOW);
        assert_eq!(id.as_deref(), Ok("AAAAAAAAAAAAAAAAAAAAAPXyz"));
    }

    #[test]
    fn accepts_audience_list() {
        let mut c = claims();
        c["aud"] = serde_json::json!(["other", CLIENT]);
        assert!(account_id_from_id_token(&token(&c), &client(), NOW).is_ok());
    }

    #[test]
    fn rejects_wrong_audience() {
        let mut c = claims();
        c["aud"] = serde_json::json!("ffffffff-ffff-ffff-ffff-ffffffffffff");
        assert_eq!(
            account_id_from_id_token(&token(&c), &client(), NOW),
            Err(IdTokenError::Audience)
        );
    }

    #[test]
    fn rejects_wrong_issuer() {
        let mut c = claims();
        c["iss"] = serde_json::json!("https://login.microsoftonline.com/other/v2.0");
        assert_eq!(
            account_id_from_id_token(&token(&c), &client(), NOW),
            Err(IdTokenError::Issuer)
        );
    }

    #[test]
    fn rejects_expired_token_beyond_skew() {
        let mut c = claims();
        c["exp"] = serde_json::json!(NOW - CLOCK_SKEW_SECS - 1);
        assert_eq!(
            account_id_from_id_token(&token(&c), &client(), NOW),
            Err(IdTokenError::Expired)
        );
        c["exp"] = serde_json::json!(NOW - CLOCK_SKEW_SECS);
        assert!(account_id_from_id_token(&token(&c), &client(), NOW).is_ok());
    }

    #[test]
    fn rejects_unsafe_identifiers() {
        let mut c = claims();
        c["oid"] = serde_json::json!("../etc/passwd");
        c["sub"] = serde_json::json!("a b");
        assert_eq!(
            account_id_from_id_token(&token(&c), &client(), NOW),
            Err(IdTokenError::NoAccountId)
        );
    }

    #[test]
    fn rejects_malformed_tokens() {
        for bad in ["", "a.b", "a.b.c.d", "a.!!!.c", "a.e30.c"] {
            assert_eq!(
                account_id_from_id_token(bad, &client(), NOW),
                Err(IdTokenError::Malformed),
                "{bad}"
            );
        }
        let huge = "a".repeat(MAX_TOKEN_LEN + 1);
        assert_eq!(
            account_id_from_id_token(&huge, &client(), NOW),
            Err(IdTokenError::Malformed)
        );
    }
}
