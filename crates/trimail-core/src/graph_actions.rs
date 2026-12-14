//! Sends queued actions to Microsoft Graph (ADR 0009, ADR 0011).
//!
//! [`GraphActions`] is the real [`ActionSender`]: one Graph request per
//! action, never a delete. "Delete" is a move to Deleted Items, done by the
//! queue as a plain [`Action::Move`].
//!
//! Every request asks Graph for immutable ids (`Prefer: IdType=...`), so a
//! moved message keeps its id and the inverse move of an undo still finds
//! it. The sync asks for the same ids.
//!
//! A 401 is reported as [`SendError::Unavailable`] with status 401: the
//! action stays queued, and the caller renews the token and drains again.

use serde_json::json;

use crate::delta::GRAPH_ORIGIN;
use crate::queue::{Action, ActionSender, SendError};
use crate::secret::Secret;
use crate::throttle::{self, Failure};

/// `Prefer` value that makes Graph return ids that survive a move.
pub const IMMUTABLE_IDS: &str = r#"IdType="ImmutableId""#;

/// Longest message or folder id accepted.
const MAX_ID: usize = 512;

/// Whether `id` looks like a Graph id or a well-known folder name:
/// base64 characters only, so it can never change the request path.
#[must_use]
pub fn is_graph_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'+' | b'/'))
}

/// `id` escaped for a URL path segment (`+`, `/` and `=` are escaped).
pub(crate) fn path_segment(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for c in id.chars() {
        match c {
            '+' => out.push_str("%2B"),
            '/' => out.push_str("%2F"),
            '=' => out.push_str("%3D"),
            other => out.push(other),
        }
    }
    out
}

/// One Graph request: method, path under `v1.0/me/`, JSON body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `POST` or `PATCH`.
    pub method: &'static str,
    /// Path after `v1.0/me/`.
    pub path: String,
    /// JSON body.
    pub body: serde_json::Value,
}

/// The Graph request that performs `action`, or `None` when an id is not
/// acceptable (the action is then refused without any network call).
#[must_use]
pub fn request_for(action: &Action) -> Option<Request> {
    let id = action.message_id();
    if !is_graph_id(id) {
        return None;
    }
    let message = format!("messages/{}", path_segment(id));
    match action {
        Action::Move { to, .. } => is_graph_id(to).then(|| Request {
            method: "POST",
            path: format!("{message}/move"),
            body: json!({ "destinationId": to }),
        }),
        Action::SetRead { read, .. } => Some(Request {
            method: "PATCH",
            path: message,
            body: json!({ "isRead": read }),
        }),
        Action::SetFlag { flagged, .. } => Some(Request {
            method: "PATCH",
            path: message,
            body: json!({
                "flag": { "flagStatus": if *flagged { "flagged" } else { "notFlagged" } }
            }),
        }),
    }
}

/// Sends actions to Microsoft Graph with a bearer token.
pub struct GraphActions {
    http: reqwest::Client,
    access_token: Secret,
    base: String,
}

impl std::fmt::Debug for GraphActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphActions")
            .field("access_token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl GraphActions {
    /// A sender that uses `http` (expected from [`crate::auth::http_client`],
    /// which follows no redirect) and `access_token`.
    #[must_use]
    pub fn new(http: reqwest::Client, access_token: Secret) -> Self {
        Self {
            http,
            access_token,
            base: format!("{GRAPH_ORIGIN}v1.0/me/"),
        }
    }

    /// Same as [`Self::new`], aimed at a local test server.
    #[cfg(test)]
    fn with_base(http: reqwest::Client, access_token: Secret, base: String) -> Self {
        Self {
            http,
            access_token,
            base,
        }
    }
}

impl ActionSender for GraphActions {
    async fn send(&self, action: &Action) -> Result<(), Failure<SendError>> {
        let Some(request) = request_for(action) else {
            return Err(Failure::Fatal(SendError::Rejected { status: 400 }));
        };
        let url = format!("{}{}", self.base, request.path);
        let builder = match request.method {
            "PATCH" => self.http.patch(&url),
            _ => self.http.post(&url),
        };
        // A request that did not complete is retried like a throttled one:
        // a move or a state change is safe to replay.
        let resp = builder
            .bearer_auth(self.access_token.reveal())
            .header(reqwest::header::ACCEPT, "application/json")
            .header("Prefer", IMMUTABLE_IDS)
            .json(&request.body)
            .send()
            .await
            .map_err(|_| Failure::Throttled { retry_after: None })?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(throttle::parse_retry_after);
        // The answer body (the moved message) is not needed: dropped unread.
        drop(resp);
        classify(status, retry_after)
    }
}

impl GraphActions {
    /// Creates a top-level folder named `name` and returns its id.
    ///
    /// Creating a folder destroys nothing. A 409 means a folder with that
    /// name already exists: the caller looks it up instead.
    ///
    /// # Errors
    ///
    /// The same classification as [`ActionSender::send`]; a name that is
    /// empty, too long or holds control characters is refused (400) before
    /// any request.
    pub async fn create_folder(&self, name: &str) -> Result<String, Failure<SendError>> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 255 || name.chars().any(char::is_control) {
            return Err(Failure::Fatal(SendError::Rejected { status: 400 }));
        }
        let resp = self
            .http
            .post(format!("{}mailFolders", self.base))
            .bearer_auth(self.access_token.reveal())
            .header(reqwest::header::ACCEPT, "application/json")
            .header("Prefer", IMMUTABLE_IDS)
            .json(&json!({ "displayName": name }))
            .send()
            .await
            .map_err(|_| Failure::Throttled { retry_after: None })?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(throttle::parse_retry_after);
        classify(status, retry_after)?;
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_ANSWER as u64)
        {
            return Err(Failure::Fatal(SendError::Unavailable {
                status: Some(status),
            }));
        }
        let body = resp
            .bytes()
            .await
            .map_err(|_| Failure::Throttled { retry_after: None })?;
        if body.len() > MAX_ANSWER {
            return Err(Failure::Fatal(SendError::Unavailable {
                status: Some(status),
            }));
        }
        serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("id")
                    .and_then(|id| id.as_str())
                    .map(str::to_owned)
            })
            .filter(|id| is_graph_id(id))
            .ok_or(Failure::Fatal(SendError::Unavailable {
                status: Some(status),
            }))
    }
}

/// A message as Thierry reads it in the app: plain text only, so no
/// script, remote image or tracking pixel can run (ADR 0003).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MessageText {
    /// Subject line.
    pub subject: String,
    /// Sender address.
    pub from: String,
    /// Sender name.
    pub from_name: String,
    /// Recipient addresses.
    pub to: Vec<String>,
    /// `receivedDateTime`.
    pub received: String,
    /// Body, converted to text by Outlook, cut at [`MAX_BODY_CHARS`].
    pub body: String,
}

/// Longest body shown, in characters.
pub const MAX_BODY_CHARS: usize = 200_000;

/// Largest answer read when opening a message.
const MAX_MESSAGE: usize = 4 * 1024 * 1024;

impl GraphActions {
    /// Reads one message as plain text. Reading does not mark it as read.
    ///
    /// # Errors
    ///
    /// The same classification as [`ActionSender::send`].
    pub async fn read_text(&self, id: &str) -> Result<MessageText, Failure<SendError>> {
        if !is_graph_id(id) {
            return Err(Failure::Fatal(SendError::Rejected { status: 400 }));
        }
        let url = format!(
            "{}messages/{}?$select=subject,from,toRecipients,receivedDateTime,body",
            self.base,
            path_segment(id)
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(self.access_token.reveal())
            .header(reqwest::header::ACCEPT, "application/json")
            .header(
                "Prefer",
                format!(r#"outlook.body-content-type="text", {IMMUTABLE_IDS}"#),
            )
            .send()
            .await
            .map_err(|_| Failure::Throttled { retry_after: None })?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(throttle::parse_retry_after);
        classify(status, retry_after)?;
        let too_big = || {
            Failure::Fatal(SendError::Unavailable {
                status: Some(status),
            })
        };
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_MESSAGE as u64)
        {
            return Err(too_big());
        }
        let body = resp
            .bytes()
            .await
            .map_err(|_| Failure::Throttled { retry_after: None })?;
        if body.len() > MAX_MESSAGE {
            return Err(too_big());
        }
        let value: serde_json::Value = serde_json::from_slice(&body).map_err(|_| too_big())?;
        Ok(parse_message_text(&value))
    }
}

fn parse_message_text(value: &serde_json::Value) -> MessageText {
    let text = |pointer: &str| {
        value
            .pointer(pointer)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let to = value
        .get("toRecipients")
        .and_then(serde_json::Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|r| r.pointer("/emailAddress/address").and_then(|a| a.as_str()))
                .take(50)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    MessageText {
        subject: text("/subject"),
        from: text("/from/emailAddress/address"),
        from_name: text("/from/emailAddress/name"),
        to,
        received: text("/receivedDateTime"),
        body: text("/body/content").chars().take(MAX_BODY_CHARS).collect(),
    }
}

/// Largest answer read when creating a folder.
const MAX_ANSWER: usize = 64 * 1024;

/// Turns an HTTP status into success, a retry, or a refusal.
fn classify(
    status: u16,
    retry_after: Option<std::time::Duration>,
) -> Result<(), Failure<SendError>> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    if throttle::is_retryable(status) {
        return Err(Failure::Throttled { retry_after });
    }
    match status {
        400 | 403 | 404 | 409 | 410 => Err(Failure::Fatal(SendError::Rejected { status })),
        other => Err(Failure::Fatal(SendError::Unavailable {
            status: Some(other),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(id: &str, to: &str) -> Action {
        Action::Move {
            id: id.to_owned(),
            from: "inbox".to_owned(),
            to: to.to_owned(),
        }
    }

    #[test]
    fn move_is_a_post_to_move() {
        let request = request_for(&mv("AAk+b/c=", "archive"));
        assert_eq!(
            request,
            Some(Request {
                method: "POST",
                path: "messages/AAk%2Bb%2Fc%3D/move".to_owned(),
                body: json!({ "destinationId": "archive" }),
            })
        );
    }

    #[test]
    fn read_and_flag_are_patches() {
        let read = request_for(&Action::SetRead {
            id: "A1".to_owned(),
            read: true,
            was: false,
        });
        assert_eq!(
            read.map(|r| (r.method, r.body)),
            Some(("PATCH", json!({ "isRead": true })))
        );
        let flag = request_for(&Action::SetFlag {
            id: "A1".to_owned(),
            flagged: false,
            was: true,
        });
        assert_eq!(
            flag.map(|r| r.body),
            Some(json!({ "flag": { "flagStatus": "notFlagged" } }))
        );
    }

    #[test]
    fn odd_ids_are_refused() {
        assert_eq!(request_for(&mv("../me", "inbox")), None);
        assert_eq!(request_for(&mv("A1", "in box")), None);
        assert_eq!(request_for(&mv("A1?x=1", "inbox")), None);
        assert_eq!(request_for(&mv("", "inbox")), None);
        assert_eq!(request_for(&mv(&"a".repeat(MAX_ID + 1), "inbox")), None);
    }

    #[test]
    fn message_text_is_parsed() {
        let value = json!({
            "subject": "Hi",
            "from": { "emailAddress": { "address": "a@b.be", "name": "A" } },
            "toRecipients": [{ "emailAddress": { "address": "me@x.be" } }],
            "receivedDateTime": "2026-12-01T10:00:00Z",
            "body": { "contentType": "text", "content": "Hello" }
        });
        let text = parse_message_text(&value);
        assert_eq!(text.subject, "Hi");
        assert_eq!(text.from_name, "A");
        assert_eq!(text.to, vec!["me@x.be".to_owned()]);
        assert_eq!(text.body, "Hello");
        assert_eq!(parse_message_text(&json!({})).body, "");
    }

    #[test]
    fn statuses_are_classified() {
        assert!(classify(200, None).is_ok());
        assert!(classify(201, None).is_ok());
        assert!(matches!(
            classify(429, None),
            Err(Failure::Throttled { .. })
        ));
        assert!(matches!(
            classify(404, None),
            Err(Failure::Fatal(SendError::Rejected { status: 404 }))
        ));
        assert!(matches!(
            classify(401, None),
            Err(Failure::Fatal(SendError::Unavailable { status: Some(401) }))
        ));
    }

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Answers one request with `status` and returns the raw request seen.
    async fn serve_once(
        status: &'static str,
    ) -> std::io::Result<(String, tokio::task::JoinHandle<std::io::Result<String>>)> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}/v1.0/me/", listener.local_addr()?);
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await?;
            let mut request = Vec::new();
            let mut buf = [0_u8; 1024];
            loop {
                let read = stream.read(&mut buf).await?;
                if read == 0 {
                    break;
                }
                request.extend_from_slice(buf.get(..read).unwrap_or_default());
                let text = String::from_utf8_lossy(&request);
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ").map(str::to_owned))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            let answer =
                format!("HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
            stream.write_all(answer.as_bytes()).await?;
            stream.shutdown().await?;
            Ok(String::from_utf8_lossy(&request).into_owned())
        });
        Ok((base, handle))
    }

    fn local(base: String) -> Result<GraphActions, reqwest::Error> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(GraphActions::with_base(http, Secret::from("s3cr3t"), base))
    }

    #[tokio::test]
    async fn move_reaches_graph_with_immutable_ids() -> TestResult {
        let (base, served) = serve_once("201 Created").await?;
        let sender = local(base)?;
        assert!(sender.send(&mv("A1", "archive")).await.is_ok());
        let seen = served.await??;
        let lower = seen.to_ascii_lowercase();
        assert!(seen.starts_with("POST /v1.0/me/messages/A1/move "));
        assert!(lower.contains("authorization: bearer s3cr3t"));
        assert!(lower.contains(r#"prefer: idtype="immutableid""#));
        assert!(seen.contains(r#"{"destinationId":"archive"}"#));
        assert!(!format!("{sender:?}").contains("s3cr3t"));
        Ok(())
    }

    #[tokio::test]
    async fn gone_message_is_rejected() -> TestResult {
        let (base, served) = serve_once("404 Not Found").await?;
        let sender = local(base)?;
        let outcome = sender
            .send(&Action::SetRead {
                id: "A1".to_owned(),
                read: true,
                was: false,
            })
            .await;
        assert!(matches!(
            outcome,
            Err(Failure::Fatal(SendError::Rejected { status: 404 }))
        ));
        assert!(served.await??.starts_with("PATCH /v1.0/me/messages/A1 "));
        Ok(())
    }
}
